// SPDX-FileCopyrightText: 2026 AiWithYou
// SPDX-License-Identifier: MPL-2.0

//! Built-in stacks of ordinary, empty raster layers. No template image or new file type.
use super::*;
use efude_canvas::Layer;
use macros::Step;

#[derive(Clone, Copy, Default, Deserialize, Serialize, PartialEq, Eq)]
pub(super) enum LayerSet {
    #[default]
    Single,
    Color,
    Manga,
    Background,
    Light,
}

const SETS: [LayerSet; 4] = [
    LayerSet::Color,
    LayerSet::Manga,
    LayerSet::Background,
    LayerSet::Light,
];

#[derive(Clone, Copy)]
struct Spec {
    ja: &'static str,
    en: &'static str,
    blend: BlendMode,
    opacity: f32,
}

const fn normal(ja: &'static str, en: &'static str) -> Spec {
    Spec {
        ja,
        en,
        blend: BlendMode::Normal,
        opacity: 1.,
    }
}

const SHADOWS: Spec = Spec {
    blend: BlendMode::Multiply,
    opacity: 0.4,
    ..normal("影", "Shadows")
};
const LIGHT: Spec = Spec {
    blend: BlendMode::Screen,
    opacity: 0.6,
    ..normal("光", "Light")
};

impl Spec {
    fn name(self, en: bool) -> &'static str {
        if en { self.en } else { self.ja }
    }

    fn layer(self, id: u64, en: bool, doc: &Document) -> Layer {
        let mut layer = Layer::new(id, self.name(en), doc.width, doc.height);
        layer.blend = self.blend;
        layer.opacity = self.opacity;
        layer
    }
}

impl LayerSet {
    fn name(self, en: bool) -> &'static str {
        let (ja, english) = match self {
            Self::Single => ("1枚", "Single layer"),
            Self::Color => ("カラーイラスト", "Color illustration"),
            Self::Manga => ("漫画", "Manga"),
            Self::Background => ("背景", "Background"),
            Self::Light => ("影と光", "Shadows and light"),
        };
        if en { english } else { ja }
    }

    /// Bottom to top, then the index of the layer ready to draw on.
    fn stack(self) -> (&'static [Spec], usize) {
        const COLOR: &[Spec] = &[
            normal("下塗り", "Flats"),
            SHADOWS,
            LIGHT,
            normal("線画", "Line art"),
        ];
        const MANGA: &[Spec] = &[
            normal("ベタ", "Solid black"),
            normal("主線", "Ink"),
            normal("ホワイト", "White ink"),
        ];
        const BACKGROUND: &[Spec] = &[
            normal("遠景", "Distance"),
            normal("中景", "Middle ground"),
            normal("近景", "Foreground"),
        ];
        match self {
            Self::Single => (&[], 0),
            Self::Color => (COLOR, 3),
            Self::Manga => (MANGA, 1),
            Self::Background => (BACKGROUND, 0),
            Self::Light => (&[SHADOWS, LIGHT], 0),
        }
    }

    fn description(self, en: bool) -> String {
        let (layers, active) = self.stack();
        layers
            .iter()
            .enumerate()
            .rev()
            .map(|(i, spec)| {
                let mut line = spec.name(en).to_owned();
                if i == active {
                    line.push_str(if en { " (active)" } else { "（選択中）" });
                }
                if spec.blend != BlendMode::Normal {
                    let name = blend_mode_name(spec.blend, en);
                    line.push_str(&format!(" · {name} {:.0}%", spec.opacity * 100.));
                }
                line
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub(super) fn picker(&mut self, ui: &mut egui::Ui, en: bool) {
        egui::ComboBox::from_id_salt("initial_layer_set")
            .selected_text(self.name(en))
            .width(172.)
            .show_ui(ui, |ui| {
                ui.selectable_value(self, Self::Single, Self::Single.name(en));
                for set in SETS {
                    ui.selectable_value(self, set, set.name(en))
                        .on_hover_text_at_pointer(set.description(en));
                }
            });
        if *self != Self::Single {
            ui.end_row();
            ui.label(if en {
                "Top to bottom"
            } else {
                "重ね順（上から）"
            });
            ui.label(egui::RichText::new(self.description(en)).size(13.));
        }
    }
}

impl EfudeApp {
    pub(super) fn apply_initial_layer_set(&mut self) {
        self.new_layer_set = self.layer_set_input;
        let (specs, active) = self.new_layer_set.stack();
        if specs.is_empty() {
            return;
        }
        self.doc.layers = specs
            .iter()
            .enumerate()
            .map(|(i, spec)| spec.layer(i as u64 + 1, self.language_english, &self.doc))
            .collect();
        self.selected_layer = active;
    }

    pub(super) fn layer_set_menu(&mut self, ui: &mut egui::Ui) {
        let en = self.language_english;
        ui.collapsing(
            self.text("レイヤーセットを追加", "Add layer set"),
            |ui| {
                for set in SETS {
                    if ui
                        .button(set.name(en))
                        .on_hover_text_at_pointer(set.description(en))
                        .clicked()
                    {
                        self.add_layer_set(set);
                        ui.close_menu();
                    }
                }
            },
        );
    }

    pub(super) fn add_layer_set(&mut self, set: LayerSet) {
        let (specs, active) = set.stack();
        if specs.is_empty() || !self.can_add_layers(specs.len()) {
            return;
        }
        self.finish_pending_canvas_gesture();
        self.commit_pending_guide_edit();
        if self.history.is_active()
            || self.filter_pending
            || self.filter_dialog.is_some()
            || self.transform_session.is_some()
            || self.studio.crop.is_some()
            || self.paste_preview.is_some()
        {
            self.status = self
                .text(
                    "編集中の操作を確定してください",
                    "Finish the current edit first",
                )
                .into();
            return;
        }
        let record = self
            .macro_recording
            .as_ref()
            .is_some_and(|r| r.document_id == self.history.document_id());
        if record {
            let steps = specs
                .iter()
                .map(|s| {
                    2 + usize::from(s.blend != BlendMode::Normal) + usize::from(s.opacity != 1.)
                })
                .sum::<usize>();
            if self
                .macro_recording
                .as_ref()
                .is_some_and(|r| r.steps.len() + steps > macros::MAX_STEPS)
            {
                self.status = self
                    .text("マクロは200手順までです", "Macro limit reached (200 steps)")
                    .into();
                return;
            }
        }
        self.cancel_studio_session();
        self.studio.last_brush_point = None;
        let previous = self.doc.layers[self.selected_layer].id;
        let previous_mask = self.editing_mask;
        let first = self.selected_layer + 1;
        let ids = self.next_layer_ids(specs.len());
        self.history.begin();
        for (spec, &id) in specs.iter().zip(&ids) {
            let source = self.doc.layers[self.selected_layer].id;
            self.insert_layer_above_selected(spec.layer(id, self.language_english, &self.doc));
            if record {
                self.record_macro_creation(Step::NewRaster, source, &[id]);
                if spec.blend != BlendMode::Normal {
                    self.record_macro_step(Step::SetBlend { mode: spec.blend }, id);
                }
                if spec.opacity != 1. {
                    self.record_macro_step(
                        Step::SetOpacity {
                            value: spec.opacity,
                        },
                        id,
                    );
                }
            }
        }
        self.selected_layer = first + active;
        self.history
            .set_next_label(self.text("レイヤーセットを追加", "Add layer set"));
        self.history
            .commit_layer_creation(previous, previous_mask, ids[active]);
        if record {
            // Name the active layer last so replay also ends on that layer.
            for i in (0..ids.len()).filter(|&i| i != active).chain([active]) {
                let name = specs[i].name(self.language_english).into();
                self.record_macro_step(Step::SetName { name }, ids[i]);
            }
        }
    }
}

// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 Hakoniwa
//! Window layout: menu bar, tool rail on the left, and a docking workspace
//! (canvas, layers, brushes, colour, ...) whose panels can be dragged,
//! split, stacked as tabs or floated. `default_workspace` is the initial
//! layout, and the one "Reset Layout" restores.

use super::*;
use egui_dock::{DockArea, DockState, NodeIndex};
use std::hash::{Hash, Hasher};

/// Accent colour of selected tabs, tools and presets.
pub(crate) const ACCENT: Color32 = Color32::from_rgb(118, 100, 230);
const PANEL: Color32 = Color32::from_rgb(29, 30, 35);
const PANEL_DARK: Color32 = Color32::from_rgb(22, 23, 27);
/// Secondary text (hints, status) that must stay readable on the panels.
pub(crate) const MUTED_TEXT: Color32 = Color32::from_rgb(200, 202, 216);
pub(crate) const CANVAS_BACKGROUND: Color32 = Color32::from_rgb(40, 41, 47);
const RAIL_WIDTH: f32 = 46.0;
const PREVIEW_SIZE: [usize; 2] = [144, 44];

/// A panel of the workspace.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub(crate) enum Pane {
    Canvas,
    Layers,
    Brushes,
    Color,
    Navigator,
    CanvasSettings,
    History,
    /// Properties of the current tool.
    Tool,
}

impl Pane {
    /// Panels the user can open and close from the View menu.
    pub(crate) const OPTIONAL: [Pane; 7] = [
        Pane::Layers,
        Pane::Brushes,
        Pane::Color,
        Pane::Tool,
        Pane::History,
        Pane::Navigator,
        Pane::CanvasSettings,
    ];

    fn title(self, english: bool) -> &'static str {
        match (self, english) {
            (Pane::History, false) => "履歴",
            (Pane::History, true) => "History",
            (Pane::Canvas, false) => "キャンバス",
            (Pane::Canvas, true) => "Canvas",
            (Pane::Layers, false) => "レイヤー",
            (Pane::Layers, true) => "Layers",
            (Pane::Brushes, false) => "ブラシ",
            (Pane::Brushes, true) => "Brush",
            (Pane::Color, false) => "カラー",
            (Pane::Color, true) => "Color",
            (Pane::Navigator, false) => "ナビゲーター",
            (Pane::Navigator, true) => "Navigator",
            (Pane::CanvasSettings, false) => "用紙",
            (Pane::CanvasSettings, true) => "Canvas Size",
            (Pane::Tool, false) => "ツール",
            (Pane::Tool, true) => "Tool",
        }
    }
}

/// Bumped when the default layout changes enough that saved layouts
/// should be replaced once.
pub(crate) const LAYOUT_VERSION: u32 = 3;

/// Brush selection and adjustments flank the canvas opposite color and layers.
pub(crate) fn default_workspace() -> DockState<Pane> {
    let mut state = DockState::new(vec![Pane::Brushes]);
    let surface = state.main_surface_mut();
    let [brushes, center] = surface.split_right(NodeIndex::root(), 0.20, vec![Pane::Canvas]);
    let [_, color] = surface.split_right(center, 0.72, vec![Pane::Color]);
    surface.split_below(brushes, 0.69, vec![Pane::Tool]);
    surface.split_below(color, 0.56, vec![Pane::Layers]);
    state
}

/// What the right-click menu of a brush preset asked for.
#[derive(Clone, Copy)]
enum PresetAction {
    Settings(usize),
    Rename(usize),
    Duplicate(usize),
    Export(usize),
    Delete(usize),
}

/// Draws the workspace panels.
struct PaneViewer<'a> {
    app: &'a mut EfudeApp,
    ctx: &'a egui::Context,
}

impl egui_dock::TabViewer for PaneViewer<'_> {
    type Tab = Pane;

    fn title(&mut self, tab: &mut Pane) -> egui::WidgetText {
        tab.title(self.app.language_english).into()
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Pane) {
        let (app, ctx) = (&mut *self.app, self.ctx);
        if *tab == Pane::Canvas {
            app.canvas_pane(ui, ctx);
            return;
        }
        // Sliders shrink with narrow panels so their values stay in view.
        ui.spacing_mut().slider_width = (ui.available_width() - 130.0).clamp(60.0, 200.0);
        egui::Frame::NONE
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| match tab {
                Pane::Brushes => app.brush_tab(ui, ctx),
                Pane::Layers => app.layers_ui(ui, ctx),
                Pane::Color => {
                    egui::ScrollArea::vertical()
                        .id_salt("pane_color")
                        .auto_shrink([false, false])
                        .show(ui, |ui| app.color_ui(ui, ctx));
                }
                Pane::History => app.history_panel(ui),
                Pane::Navigator => app.navigator_ui(ui, ctx),
                Pane::Tool => {
                    let title = if brush_tool_slot(app.tool).is_some() {
                        brush_label(&app.brushes[app.selected_brush].name, app.language_english)
                    } else {
                        tool_name(app.tool, app.language_english)
                    };
                    ui.add(egui::Label::new(egui::RichText::new(title).strong()).truncate());
                    egui::ScrollArea::vertical()
                        .id_salt("pane_tool")
                        .auto_shrink([false, false])
                        .show(ui, |ui| app.tool_options_contents(ui, ctx));
                }
                Pane::CanvasSettings => {
                    egui::ScrollArea::vertical()
                        .id_salt("pane_canvas_settings")
                        .auto_shrink([false, false])
                        .show(ui, |ui| app.canvas_ui(ui, ctx));
                }
                Pane::Canvas => {}
            });
    }

    fn closeable(&mut self, tab: &mut Pane) -> bool {
        *tab != Pane::Canvas
    }

    fn allowed_in_windows(&self, tab: &mut Pane) -> bool {
        *tab != Pane::Canvas
    }

    fn scroll_bars(&self, _tab: &Pane) -> [bool; 2] {
        [false, false]
    }
}

fn dock_style(ctx: &egui::Context) -> egui_dock::Style {
    let mut style = egui_dock::Style::from_egui(ctx.style().as_ref());
    style.tab_bar.bg_fill = PANEL_DARK;
    style.tab_bar.hline_color = Color32::from_rgb(46, 47, 56);
    style.tab_bar.height = 30.0;
    style.separator.width = 3.0;
    style.separator.color_idle = PANEL_DARK;
    style.separator.color_hovered = ACCENT.gamma_multiply(0.7);
    style.separator.color_dragged = ACCENT;
    style.tab.tab_body.bg_fill = PANEL;
    style.tab.tab_body.inner_margin = egui::Margin::ZERO;
    style.tab.tab_body.stroke = Stroke::NONE;
    for interaction in [&mut style.tab.active, &mut style.tab.focused] {
        interaction.bg_fill = PANEL;
        interaction.text_color = Color32::WHITE;
        interaction.outline_color = ACCENT;
    }
    style.tab.hovered.text_color = Color32::from_rgb(235, 235, 242);
    style.tab.inactive.text_color = Color32::from_rgb(196, 198, 212);
    style.tab.inactive.bg_fill = PANEL_DARK;
    style.tab.hline_below_active_tab_name = true;
    style.overlay.selection_color = ACCENT.gamma_multiply(0.4);
    style
}

pub(crate) struct BrushPreview {
    signature: u64,
    texture: egui::TextureHandle,
}

/// Dark theme with rounded widgets and a violet accent.
pub(crate) fn apply_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = PANEL;
    visuals.window_fill = PANEL;
    visuals.extreme_bg_color = PANEL_DARK;
    visuals.faint_bg_color = Color32::from_rgb(34, 35, 41);
    visuals.selection.bg_fill = ACCENT;
    visuals.selection.stroke = Stroke::new(1.0, Color32::WHITE);
    visuals.hyperlink_color = Color32::from_rgb(160, 150, 255);
    visuals.window_corner_radius = 10.into();
    visuals.menu_corner_radius = 8.into();
    let widgets = &mut visuals.widgets;
    for (state, fill) in [
        (&mut widgets.noninteractive, PANEL),
        (&mut widgets.inactive, Color32::from_rgb(44, 45, 53)),
        (&mut widgets.hovered, Color32::from_rgb(56, 57, 68)),
        (&mut widgets.active, Color32::from_rgb(70, 66, 110)),
        (&mut widgets.open, Color32::from_rgb(52, 53, 63)),
    ] {
        state.corner_radius = 6.into();
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
    }
    widgets.noninteractive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(46, 47, 55));
    // Text: bright enough to read on the dark panels at small sizes.
    widgets.noninteractive.fg_stroke = Stroke::new(1.0, Color32::from_rgb(240, 240, 246));
    widgets.inactive.fg_stroke = Stroke::new(1.0, Color32::from_rgb(246, 246, 250));
    widgets.hovered.fg_stroke = Stroke::new(1.5, Color32::WHITE);
    widgets.active.fg_stroke = Stroke::new(1.5, Color32::WHITE);
    widgets.open.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    // Always dark, whatever the OS theme: with a light Windows theme egui
    // would otherwise switch to its light style and draw dark text on these
    // dark panels.
    ctx.options_mut(|options| {
        options.theme_preference = egui::ThemePreference::Dark;
        options.fallback_theme = egui::Theme::Dark;
    });
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        ctx.set_visuals_of(theme, visuals.clone());
    }
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = Vec2::new(8.0, 6.0);
        style.spacing.button_padding = Vec2::new(8.0, 4.0);
        style.spacing.slider_width = 150.0;
    });
}

/// Tools on the rail, in groups separated by a gap.
const TOOL_GROUPS: &[&[(Tool, &str, &str)]] = &[
    &[
        (Tool::Brush, "ブラシ", "Brush"),
        (Tool::Eraser, "消しゴム", "Eraser"),
        (Tool::Blur, "ぼかし", "Blur"),
        (Tool::Smudge, "指先", "Smudge"),
        (Tool::Gradient, "グラデーション", "Gradient"),
        (Tool::Shape, "図形", "Shape"),
        (Tool::Crop, "切り抜き", "Crop"),
        (Tool::Fill, "塗りつぶし", "Fill"),
        (Tool::Eyedropper, "スポイト", "Eyedropper"),
    ],
    &[
        (Tool::Move, "移動", "Move"),
        (Tool::VectorEdit, "制御点", "Control Points"),
        (Tool::Pan, "手のひら", "Pan"),
    ],
    &[
        (Tool::RectangleSelect, "矩形選択", "Rectangle Select"),
        (Tool::EllipseSelect, "楕円選択", "Ellipse Select"),
        (Tool::LassoSelect, "投げ縄", "Lasso"),
        (Tool::PolygonSelect, "多角形選択", "Polygon Select"),
        (Tool::MagicWand, "自動選択", "Magic Wand"),
        (Tool::ColorRange, "色域選択", "Color Range"),
        (Tool::SelectionBrush, "選択範囲ペン", "Selection Brush"),
        (Tool::QuickMask, "クイックマスク", "Quick Mask"),
    ],
    &[
        (Tool::Line, "直線定規", "Line Ruler"),
        (Tool::EllipseRuler, "楕円定規", "Ellipse Ruler"),
        (Tool::BezierRuler, "ベジェ曲線定規", "Bezier Ruler"),
        (Tool::PerspectiveRuler, "透視定規", "Perspective Ruler"),
    ],
    &[
        (Tool::PanelSplit, "コマ分割", "Split Panel"),
        (Tool::Balloon, "フキダシ", "Balloon"),
        (Tool::Text, "テキスト", "Text"),
    ],
];

pub(super) fn tool_name(tool: Tool, english: bool) -> &'static str {
    TOOL_GROUPS
        .iter()
        .flat_map(|group| group.iter())
        .find(|(candidate, _, _)| *candidate == tool)
        .map_or(
            "",
            |(_, japanese, english_name)| {
                if english { english_name } else { japanese }
            },
        )
}

/// Exposes a normalized value in percent, including direct numeric entry.
pub(super) fn percentage_slider<'a>(
    value: &'a mut f32,
    minimum: f64,
    label: &str,
) -> egui::Slider<'a> {
    egui::Slider::from_get_set(minimum..=100., move |input| {
        if let Some(percent) = input {
            *value = (percent / 100.) as f32;
        }
        f64::from(*value) * 100.
    })
    .suffix("%")
    .max_decimals(1)
    .custom_formatter(|percent, _| format!("{percent:.1}").trim_end_matches(".0").to_owned())
    .text(label)
}

/// Display name of a built-in brush in the UI language.
pub(crate) fn brush_label(name: &str, english: bool) -> &str {
    if !english {
        return name;
    }
    match name {
        "線画ペン" => "Liner",
        "粒子鉛筆" => "Grain Pencil",
        "平塗り筆" => "Flat Brush",
        "にじみ水彩" => "Wet Watercolor",
        "境界ぼかし" => "Edge Blur",
        "指先伸ばし" => "Smudge",
        "二値ペン" => "Pixel Pen",
        "ペン" => "Pen",
        "鉛筆" => "Pencil",
        "筆" => "Brush",
        "水彩" => "Watercolor",
        "色混ぜ" => "Blender",
        "エアブラシ" => "Airbrush",
        "ぼかし" => "Blur",
        "指先" => "Smudge",
        "消しゴム" => "Eraser",
        custom => custom,
    }
}

/// Stop at an unreadable entry; retrying it cannot advance the history cursor.
pub(super) fn walk_history(mut current: usize, target: usize, mut step: impl FnMut(bool) -> usize) {
    while current != target {
        let next = step(current > target);
        if next == current {
            break;
        }
        current = next;
    }
}

impl EfudeApp {
    fn canvas_pane(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.document_tabs_ui(ui);
        self.canvas_view(ui, ctx);
        self.zoom_indicator(ui);
    }

    /// Lays out everything: menu bar, tool rail and the workspace.
    pub(crate) fn layout_ui(&mut self, ctx: &egui::Context) {
        self.menu_bar(ctx);
        if let Some((_, _, _, reason)) = self.pending_merge {
            use efude_canvas::MergeAppearanceReason::*;
            let message = match reason {
                AncestorOpacityOrMask => self.text(
                    "親フォルダーの不透明度・マスクにより外観が変わる場合があります。結合しますか？",
                    "Parent folder opacity or masks may change the result. Merge?",
                ),
                BackgroundBlend => self.text(
                    "背景に依存する合成設定により外観が変わる場合があります。結合しますか？",
                    "Blending with the background may change the result. Merge?",
                ),
                TranslucentClipBase => self.text(
                    "クリッピング下地が半透明のため外観が変わる場合があります。結合しますか？",
                    "The clipping base is translucent. Merging may change the result. Merge?",
                ),
            };
            let modal = egui::Modal::new(egui::Id::new("confirm-merge")).show(ctx, |ui| {
                ui.label(message);
                ui.horizontal(|ui| {
                    if ui.button(self.text("キャンセル", "Cancel")).clicked() {
                        self.pending_merge = None;
                    }
                    if ui.button(self.text("結合", "Merge")).clicked() {
                        self.resolve_merge_confirmation(true);
                    }
                });
            });
            if modal.should_close() {
                self.pending_merge = None;
            }
        }
        if self.confirm_layer_clear {
            let modal =
                egui::Modal::new(egui::Id::new("confirm-delete-all-layers")).show(ctx, |ui| {
                    ui.label(self.text(
                        "すべてのレイヤーを削除しますか？",
                        "Delete every layer in this document?",
                    ));
                    ui.horizontal(|ui| {
                        if ui.button(self.text("キャンセル", "Cancel")).clicked() {
                            self.confirm_layer_clear = false;
                        }
                        if ui.button(self.text("削除", "Delete")).clicked() {
                            self.clear_all_layers();
                            self.confirm_layer_clear = false;
                        }
                    });
                });
            if modal.should_close() {
                self.confirm_layer_clear = false;
            }
        }
        if !self.panels_hidden && self.show_tools_panel {
            egui::SidePanel::left("tool_rail")
                .exact_width(RAIL_WIDTH)
                .resizable(false)
                .frame(
                    egui::Frame::NONE
                        .fill(PANEL_DARK)
                        .inner_margin(egui::Margin::symmetric(5, 8)),
                )
                .show(ctx, |ui| self.tool_rail(ui));
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(PANEL_DARK))
            .show(ctx, |ui| {
                if self.panels_hidden {
                    self.canvas_pane(ui, ctx);
                    return;
                }
                if self.workspace.find_tab(&Pane::Canvas).is_none() {
                    self.workspace = default_workspace();
                }
                let mut workspace =
                    std::mem::replace(&mut self.workspace, DockState::new(Vec::new()));
                DockArea::new(&mut workspace)
                    .id(egui::Id::new("efude-workspace"))
                    .style(dock_style(ctx))
                    .show_leaf_close_all_buttons(false)
                    .show_leaf_collapse_buttons(false)
                    .show_inside(ui, &mut PaneViewer { app: self, ctx });
                self.workspace = workspace;
            });
        if self.show_new_document {
            self.new_document_window(ctx);
        }
        self.brush_delete_window(ctx);
        self.brush_rename_window(ctx);
        self.comic_windows(ctx);
        self.close_tab_window(ctx);
        self.balloon_window(ctx);
        self.brush_settings_window(ctx);
        self.view_options_window(ctx);
        self.filter_window(ctx);
        self.busy_overlay(ctx);
        self.book_window(ctx);
        if self.show_settings {
            let mut open = true;
            egui::Window::new(self.text("環境設定", "Preferences"))
                .open(&mut open)
                .default_width(360.0)
                .vscroll(true)
                .show(ctx, |ui| self.settings_ui(ui, ctx));
            self.show_settings = open;
        }
    }

    /// Brings the tool properties panel to the front (opening it if it
    /// was closed).
    pub(crate) fn show_tool_pane(&mut self) {
        self.panels_hidden = false;
        match self.workspace.find_tab(&Pane::Tool) {
            Some(location) => {
                self.workspace.set_active_tab(location);
            }
            None => self.toggle_pane(Pane::Tool),
        }
    }

    /// Only the properties of the current tool.
    fn tool_options_contents(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if self.studio_options(ui) {
            return;
        }
        if self.tool == Tool::VectorEdit {
            self.vector_edit_options(ui);
            return;
        }
        if matches!(
            self.tool,
            Tool::Brush | Tool::Eraser | Tool::Blur | Tool::Smudge
        ) {
            if self.tool == Tool::Eraser
                && self
                    .doc
                    .layers
                    .get(self.selected_layer)
                    .is_some_and(|layer| layer.is_vector())
            {
                let label = self.text(
                    "ベクター: 触れた線をまるごと消す",
                    "Vector: erase whole lines it touches",
                );
                ui.checkbox(&mut self.vector_erase_whole, label);
                ui.add_space(4.0);
            }
            self.tool_brush_properties(ui);
            return;
        }
        self.tool_options_ui(ui, ctx);
        if matches!(
            self.tool,
            Tool::Move
                | Tool::RectangleSelect
                | Tool::EllipseSelect
                | Tool::LassoSelect
                | Tool::PolygonSelect
                | Tool::MagicWand
                | Tool::ColorRange
        ) {
            ui.add_space(6.0);
            egui::CollapsingHeader::new(self.text("変形", "Transform"))
                .default_open(self.tool == Tool::Move)
                .show(ui, |ui| self.transform_ui(ui, ctx));
        }
    }

    /// Quick adjustments for the active preset.
    fn tool_brush_properties(&mut self, ui: &mut egui::Ui) {
        let english = self.language_english;
        let narrow = ui.available_width() < 212.;
        let stacked = ui.clip_rect().height() >= 194.;
        let label_width = if stacked {
            0.
        } else if narrow {
            42.
        } else {
            96.
        };
        ui.spacing_mut().item_spacing.x = 4.;
        ui.spacing_mut().slider_width = (ui.available_width() - label_width - 68.).clamp(28., 230.);
        let row = |ui: &mut egui::Ui, label: &str, short: &str, slider: egui::Slider<'_>| {
            if stacked {
                let title = ui.label(label);
                ui.add(slider).labelled_by(title.id);
                return;
            }
            ui.horizontal(|ui| {
                let x = ui.cursor().left();
                let title = ui
                    .label(if narrow { short } else { label })
                    .on_hover_text(label);
                ui.add_space((x + label_width - ui.cursor().left()).max(0.));
                ui.add(slider).labelled_by(title.id);
            });
        };
        row(
            ui,
            if english { "Size" } else { "サイズ" },
            if english { "Size" } else { "太さ" },
            egui::Slider::new(&mut self.size, 1.0..=MAX_BRUSH_SIZE)
                .logarithmic(true)
                .custom_formatter(|value, decimals| {
                    egui::emath::format_with_decimals_in_range(value, 0..=*decimals.end())
                })
                .suffix(" px"),
        );
        let brush = &mut self.brushes[self.selected_brush];
        brush.size = self.size;
        row(
            ui,
            if english {
                "Brush opacity"
            } else {
                "ブラシ不透明度"
            },
            if english { "Alpha" } else { "濃度" },
            percentage_slider(&mut brush.opacity, 1., ""),
        );
        row(
            ui,
            if english {
                "Stabilization"
            } else {
                "手ブレ補正"
            },
            if english { "Stab." } else { "補正" },
            egui::Slider::new(&mut brush.stabilization, 0..=15),
        );
    }

    /// View, grid, symmetry and sub view settings (from the View menu).
    fn view_options_window(&mut self, ctx: &egui::Context) {
        if !self.show_view_options {
            return;
        }
        let mut open = true;
        egui::Window::new(self.text("表示・グリッド・対称定規", "View, Grid and Symmetry"))
            .id(egui::Id::new("view-options"))
            .open(&mut open)
            .default_width(300.0)
            .vscroll(true)
            .show(ctx, |ui| {
                self.view_ui(ui, ctx);
                egui::CollapsingHeader::new(self.text(
                    "資料ビュー（別枠の画像）",
                    "Reference view (floating image)",
                ))
                .show(ui, |ui| self.subview_ui(ui, ctx));
            });
        self.show_view_options = open;
    }

    /// Opens `pane` if it is closed, or closes it.
    fn toggle_pane(&mut self, pane: Pane) {
        if let Some(location) = self.workspace.find_tab(&pane) {
            self.workspace.remove_tab(location);
            return;
        }
        // Open it next to another side panel, or to the right of the canvas.
        let neighbour = Pane::OPTIONAL
            .iter()
            .find_map(|other| self.workspace.find_tab(other));
        match neighbour {
            Some((surface, node, _)) => {
                self.workspace.set_focused_node_and_surface((surface, node));
                self.workspace.push_to_focused_leaf(pane);
            }
            None => {
                self.workspace
                    .main_surface_mut()
                    .split_right(NodeIndex::root(), 0.75, vec![pane]);
            }
        }
    }

    fn menu_bar(&mut self, ctx: &egui::Context) {
        if self.logo.is_none()
            && let Ok(decoded) = image::load_from_memory(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../assets/Efude_sub.png"
            )))
        {
            let rgba = decoded.to_rgba8();
            let size = [rgba.width() as usize, rgba.height() as usize];
            self.logo = Some(ctx.load_texture(
                "efude-logo",
                egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()),
                egui::TextureOptions::LINEAR,
            ));
        }
        egui::TopBottomPanel::top("menu_bar")
            .frame(
                egui::Frame::NONE
                    .fill(PANEL_DARK)
                    .inner_margin(egui::Margin::symmetric(8, 4)),
            )
            .show(ctx, |ui| {
                egui::menu::bar(ui, |ui| {
                    if let Some(logo) = &self.logo {
                        ui.image((logo.id(), Vec2::splat(22.0)));
                    }
                    ui.label(egui::RichText::new("Efude").strong().size(15.0));
                    ui.add_space(6.0);
                    ui.menu_button(self.text("ファイル", "File"), |ui| {
                        ui.set_min_width(180.0);
                        self.file_menu_ui(ui, ctx);
                        close_menu_on_click(ui);
                    });
                    ui.menu_button(self.text("編集", "Edit"), |ui| {
                        ui.set_min_width(160.0);
                        self.undo_redo_ui(ui, ctx);
                        self.geometry_menu(ui);
                        if ui
                            .button(self.text("塗り残し・消し忘れチェック…", "Finishing check…"))
                            .clicked()
                        {
                            self.open_finishing_check();
                        }
                        ui.separator();
                        let item = |text: &str, keys: &str| {
                            egui::Button::new(text.to_owned()).shortcut_text(keys.to_owned())
                        };
                        if ui
                            .add(item(self.text("コピー", "Copy"), "Ctrl+C"))
                            .clicked()
                        {
                            self.copy_selection(false);
                        }
                        if ui
                            .add(item(self.text("切り取り", "Cut"), "Ctrl+X"))
                            .clicked()
                        {
                            self.copy_selection(true);
                        }
                        if ui
                            .add_enabled(
                                !self.editing_mask,
                                item(self.text("貼り付け", "Paste"), "Ctrl+V"),
                            )
                            .clicked()
                        {
                            self.paste_clipboard(ctx);
                        }
                        if ui
                            .button(self.text("消去（Delete）", "Delete (Del)"))
                            .clicked()
                        {
                            self.delete_selected_pixels();
                        }
                        ui.separator();
                        if ui
                            .add(item(self.text("すべてを選択", "Select All"), "Ctrl+A"))
                            .clicked()
                        {
                            self.select_all();
                        }
                        if ui
                            .add(item(self.text("選択解除", "Deselect"), "Ctrl+D"))
                            .clicked()
                        {
                            self.change_selection(|selection, _, _| selection.clear());
                        }
                        if ui
                            .add(item(
                                self.text("選択範囲を反転", "Invert Selection"),
                                "Ctrl+Shift+I",
                            ))
                            .clicked()
                        {
                            self.change_selection(|selection, width, height| {
                                selection.invert(width, height)
                            });
                        }
                        close_menu_on_click(ui);
                    });
                    ui.menu_button(self.text("レイヤー", "Layer"), |ui| self.layer_menu(ui));
                    ui.menu_button(self.text("記録", "Record"), |ui| {
                        self.timelapse_menu_ui(ui, ctx);
                        ui.separator();
                        self.macro_menu_ui(ui);
                    });
                    let tool_label = format!(
                        "{}: {}",
                        self.text("ツール", "Tool"),
                        tool_name(self.tool, self.language_english)
                    );
                    if ui
                        .button(tool_label)
                        .on_hover_text(self.text("ツールの設定を表示", "Show tool options"))
                        .clicked()
                    {
                        self.show_tool_pane();
                    }
                    ui.menu_button(self.text("漫画", "Manga"), |ui| self.comic_menu(ui));
                    ui.menu_button(self.text("フィルター", "Filter"), |ui| {
                        ui.set_min_width(240.0);
                        ui.add_enabled_ui(!self.editing_mask, |ui| self.filter_menu(ui, ctx));
                    });
                    ui.menu_button(self.text("表示", "View"), |ui| {
                        ui.set_min_width(200.0);
                        let panels = if self.panels_hidden {
                            self.text("パネルを表示", "Show panels")
                        } else {
                            self.text("パネルを隠す", "Hide panels")
                        };
                        if ui
                            .add(egui::Button::new(panels).shortcut_text("Tab"))
                            .clicked()
                        {
                            self.panels_hidden = !self.panels_hidden;
                            ui.close_menu();
                        }
                        let tools = self.text("ツールバー", "Tool Bar");
                        if ui.checkbox(&mut self.show_tools_panel, tools).changed() {
                            self.panels_hidden = false;
                        }
                        if ui
                            .button(
                                self.text("表示・グリッド・対称定規…", "View, Grid and Symmetry…"),
                            )
                            .clicked()
                        {
                            self.show_view_options = true;
                            ui.close_menu();
                        }
                        ui.menu_button(self.text("下絵ガイド", "Tracing guide"), |ui| {
                            self.guide_menu_ui(ui, ctx);
                        });
                        ui.separator();
                        ui.label(
                            egui::RichText::new(self.text("パネル", "Panels"))
                                .color(MUTED_TEXT)
                                .small(),
                        );
                        for pane in Pane::OPTIONAL {
                            let mut open = self.workspace.find_tab(&pane).is_some();
                            if ui
                                .checkbox(&mut open, pane.title(self.language_english))
                                .clicked()
                            {
                                self.panels_hidden = false;
                                self.toggle_pane(pane);
                            }
                        }
                        if ui
                            .button(self.text("レイアウトを初期状態に戻す", "Reset Layout"))
                            .clicked()
                        {
                            self.panels_hidden = false;
                            self.workspace = default_workspace();
                            ui.close_menu();
                        }
                    });
                    ui.menu_button(self.text("ヘルプ", "Help"), |ui| {
                        ui.set_min_width(160.0);
                        if ui.button(self.text("ヘルプを表示", "Show Help")).clicked() {
                            self.show_help = true;
                            ui.close_menu();
                        }
                        ui.separator();
                        ui.label(
                            egui::RichText::new(self.text("言語", "Language"))
                                .color(MUTED_TEXT)
                                .small(),
                        );
                        ui.selectable_value(&mut self.language_english, false, "日本語");
                        ui.selectable_value(&mut self.language_english, true, "English");
                    });
                    // Quick undo/redo, then status on the right.
                    ui.add_space(8.0);
                    let undo = ui
                        .add_enabled_ui(self.history.can_undo(), |ui| icon_button(ui, false))
                        .inner
                        .on_hover_text(self.text("元に戻す", "Undo"));
                    if undo.clicked() {
                        self.undo();
                    }
                    let redo = ui
                        .add_enabled_ui(self.history.can_redo(), |ui| icon_button(ui, true))
                        .inner
                        .on_hover_text(self.text("やり直し", "Redo"));
                    if redo.clicked() {
                        self.redo();
                    }
                    self.history_buttons = [undo.rect, redo.rect];
                    if self.transparent_color {
                        ui.colored_label(
                            Color32::from_rgb(110, 220, 230),
                            self.text("透明色", "Transparent"),
                        )
                        .on_hover_text("Shift+X");
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.history.is_dirty() {
                            ui.colored_label(
                                Color32::from_rgb(240, 200, 90),
                                self.text("● 未保存", "● Unsaved"),
                            );
                        }
                        ui.add(
                            egui::Label::new(egui::RichText::new(&self.status).color(MUTED_TEXT))
                                .truncate(),
                        );
                        if let Some(label) = self.timelapse_status() {
                            ui.colored_label(Color32::from_rgb(245, 95, 95), label);
                        }
                        if let Some(label) = self.macro_status() {
                            ui.colored_label(Color32::from_rgb(245, 150, 90), label);
                        }
                    });
                });
            });
    }

    pub(super) fn go_to_history_step(&mut self, target: usize) {
        let current = self.history.undo_len();
        let target = target.min(current + self.history.redo_len());
        walk_history(current, target, |undo| {
            if undo {
                self.undo();
            } else {
                self.redo();
            }
            self.history.undo_len()
        });
    }
    fn history_panel(&mut self, ui: &mut egui::Ui) {
        let current = self.history.undo_len();
        let names = std::iter::once(self.text("開始", "Start").to_owned())
            .chain(self.history.undo_labels())
            .chain(self.history.redo_labels());
        egui::ScrollArea::vertical().show(ui, |ui| {
            for (i, name) in names.enumerate() {
                if ui
                    .selectable_label(
                        i == current,
                        localized_history_name(&name, self.language_english),
                    )
                    .clicked()
                {
                    self.go_to_history_step(i);
                }
            }
        });
    }
    pub(crate) fn undo(&mut self) {
        self.cancel_studio_session();
        self.finish_pending_canvas_gesture();
        self.commit_pending_guide_edit();
        let selected = self.doc.layers.get(self.selected_layer).map(|l| l.id);
        self.history.undo_document(&mut self.doc);
        self.after_history_step(selected);
    }

    pub(crate) fn redo(&mut self) {
        self.cancel_studio_session();
        self.finish_pending_canvas_gesture();
        self.commit_pending_guide_edit();
        let selected = self.doc.layers.get(self.selected_layer).map(|l| l.id);
        self.history.redo_document(&mut self.doc);
        self.after_history_step(selected);
    }

    fn after_history_step(&mut self, selected: Option<u64>) {
        let remaining = selected.and_then(|id| self.layer_index(id));
        let focus = self.history.take_layer_focus(remaining.and(selected));
        if let Some((id, mask)) = focus
            && let Some(index) = self.layer_index(id)
        {
            self.selected_layer = index;
            self.editing_mask = mask;
        } else if let Some(index) = remaining {
            self.selected_layer = index;
        } else {
            self.selected_layer = self
                .selected_layer
                .min(self.doc.layers.len().saturating_sub(1));
            self.editing_mask = false;
        }
        self.apply_selection_history_update();
        self.sync_mask_edit_mode();
        self.canvas_width_input = self.doc.width;
        self.canvas_height_input = self.doc.height;
        self.canvas_dpi_input = self.doc.dpi;
    }

    fn tool_rail(&mut self, ui: &mut egui::Ui) {
        let english = self.language_english;
        // Shrink the buttons on short windows so every tool stays in view
        // (the rail still scrolls below the smallest size).
        let tools: usize = TOOL_GROUPS.iter().map(|group| group.len()).sum();
        let separators = (TOOL_GROUPS.len() - 1) as f32 * 9.0;
        let gap = if ui.available_height() < 840. { 2. } else { 4. };
        let button = ((ui.available_height() - separators) / tools as f32 - gap).clamp(22., 34.);
        egui::ScrollArea::vertical()
            .id_salt("tool_rail_scroll")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing.y = gap;
                    for (index, group) in TOOL_GROUPS.iter().enumerate() {
                        if index > 0 {
                            ui.add_space(4.0);
                            let (rect, _) =
                                ui.allocate_exact_size(Vec2::new(24.0, 1.0), egui::Sense::hover());
                            ui.painter().rect_filled(rect, 0.0, Color32::from_gray(58));
                            ui.add_space(4.0);
                        }
                        for &(tool, japanese, english_name) in group.iter() {
                            let (rect, response) =
                                ui.allocate_exact_size(Vec2::splat(button), egui::Sense::click());
                            let selected = self.tool == tool;
                            let painter = ui.painter();
                            if selected {
                                painter.rect_filled(rect, 8.0, ACCENT);
                            } else if response.hovered() {
                                painter.rect_filled(rect, 8.0, Color32::from_rgb(48, 49, 58));
                            }
                            let color = if selected {
                                Color32::WHITE
                            } else {
                                Color32::from_rgb(222, 222, 234)
                            };
                            crate::icons::paint_tool_icon(
                                painter,
                                rect.shrink(button * 0.235),
                                tool,
                                color,
                            );
                            let response = response.on_hover_text(if english {
                                english_name
                            } else {
                                japanese
                            });
                            if response.clicked() {
                                if self.tool == Tool::PolygonSelect || tool == Tool::PolygonSelect {
                                    self.selection_points.clear();
                                }
                                self.tool = tool;
                                // The tool's own properties come to the front.
                                self.show_tool_pane();
                            }
                        }
                    }
                });
            });
    }

    pub(crate) fn brush_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let narrow = ui.available_width() < 212.;
        ui.spacing_mut().item_spacing = Vec2::new(4., 4.);
        ui.spacing_mut().button_padding.x = 5.;
        ui.horizontal(|ui| {
            let settings = self.text("ブラシの詳細設定…", "Brush Settings…");
            if ui
                .button(if narrow {
                    self.text("設定…", "Edit…")
                } else {
                    settings
                })
                .on_hover_text(settings)
                .clicked()
            {
                self.show_brush_settings = true;
            }
            let hint = self.text("ブラシを検索", "Search brushes");
            ui.add(
                egui::TextEdit::singleline(&mut self.brush_search)
                    .desired_width((ui.available_width() - 10.).clamp(32., 220.))
                    .hint_text(hint),
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().button_padding.x = if narrow { 3. } else { 6. };
            for (index, (ja, en, hint)) in [
                ("全て", "All", self.text("すべてのブラシ", "All brushes")),
                ("線", "Pen", self.text("ペン・鉛筆", "Pen / pencil")),
                (
                    "塗り",
                    "Paint",
                    self.text("塗り・水彩", "Paint / watercolor"),
                ),
                (
                    "加工",
                    "Edit",
                    self.text("消しゴム・ぼかし・指先", "Eraser / blur / smudge"),
                ),
            ]
            .into_iter()
            .enumerate()
            {
                ui.selectable_value(
                    &mut self.brush_category,
                    index,
                    if self.language_english { en } else { ja },
                )
                .on_hover_text(hint);
            }
        });
        egui::ScrollArea::vertical()
            .id_salt("dock_brush")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                self.brush_presets_ui(ui, ctx);
                ui.add_space(4.0);
                egui::CollapsingHeader::new(self.text(
                    "読み書き・入力ログ・比較",
                    "Import, Export, Input Logs and Comparison",
                ))
                .default_open(false)
                .show(ui, |ui| self.brush_io_ui(ui, ctx));
            });
    }

    fn brush_presets_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let mut action = None;
        // Presets flow down in columns as wide as the panel allows (each
        // column reads as its own list).
        let query = self.brush_search.to_lowercase();
        let indices: Vec<_> = self
            .brushes
            .iter()
            .enumerate()
            .filter(|(_, b)| {
                let cat = match b.kind {
                    BrushKind::Eraser | BrushKind::Blur | BrushKind::Smudge => 3,
                    BrushKind::Pen | BrushKind::Pencil => 1,
                    _ => 2,
                };
                (self.brush_category == 0 || self.brush_category == cat)
                    && (query.is_empty()
                        || b.name.to_lowercase().contains(&query)
                        || brush_label(&b.name, true).to_lowercase().contains(&query))
            })
            .map(|(i, _)| i)
            .collect();
        let count = indices.len();
        let spacing = 8.0;
        if count == 0 {
            ui.label(self.text("一致するブラシがありません", "No matching brushes"));
            return;
        }
        let fit = ((ui.available_width() + spacing) / (174.0 + spacing))
            .floor()
            .clamp(1.0, 6.0) as usize;
        let rows = count.div_ceil(fit);
        let columns = count.div_ceil(rows);
        let width = (ui.available_width() - spacing * (columns - 1) as f32) / columns as f32;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = spacing;
            for column in 0..columns {
                ui.vertical(|ui| {
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing.y = 2.;
                    for row in 0..rows {
                        let index = column * rows + row;
                        if index < count {
                            self.brush_preset_cell(ui, ctx, indices[index], width, &mut action);
                        }
                    }
                });
            }
        });
        if let Some(action) = action {
            self.apply_preset_action(action);
        }
    }

    /// One brush preset: its sample stroke and name, with a context menu.
    fn brush_preset_cell(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        index: usize,
        width: f32,
        action: &mut Option<PresetAction>,
    ) {
        let english = self.language_english;
        let row_height = if !self.drawing_display.brush_samples {
            22.
        } else if width < 170. {
            26.
        } else {
            32.
        };
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(width, row_height), egui::Sense::click());
        if !ui.is_rect_visible(rect) && !response.context_menu_opened() {
            return;
        }
        let selected = index == self.selected_brush;
        let painter = ui.painter();
        if selected {
            painter.rect_filled(rect, 8.0, ACCENT.gamma_multiply(0.28));
            painter.rect_stroke(
                rect,
                8.0,
                Stroke::new(1.5, ACCENT),
                egui::StrokeKind::Inside,
            );
        } else if response.hovered() {
            painter.rect_filled(rect, 8.0, Color32::from_rgb(40, 41, 50));
        }
        let mut text_x = rect.left() + 8.;
        if self.drawing_display.brush_samples {
            let aspect = PREVIEW_SIZE[0] as f32 / PREVIEW_SIZE[1] as f32;
            let preview_width = (width * 0.37).clamp(36.0, (row_height - 2.) * aspect);
            let preview_height = preview_width / aspect;
            let preview = Rect::from_min_size(
                Pos2::new(text_x, rect.center().y - preview_height / 2.),
                Vec2::new(preview_width, preview_height),
            );
            painter.image(
                self.brush_preview(index, ctx),
                preview,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
            text_x = preview.right() + 8.;
        }
        let name = brush_label(&self.brushes[index].name, english);
        let color = if selected {
            Color32::WHITE
        } else {
            Color32::from_rgb(226, 226, 236)
        };
        let mut job = egui::text::LayoutJob::simple_singleline(
            name.to_owned(),
            egui::FontId::proportional(14.),
            color,
        );
        job.wrap =
            egui::text::TextWrapping::truncate_at_width((rect.right() - 4. - text_x).max(0.));
        let galley = painter.layout_job(job);
        let pos = Pos2::new(text_x, rect.center().y - galley.size().y * 0.5);
        painter
            .with_clip_rect(painter.clip_rect().intersect(rect))
            .galley(pos, galley, color);
        let response = response.on_hover_text(name);
        if response.clicked() {
            self.select_brush_preset(index);
        }
        let can_delete = self.brushes.len() > 1;
        response.context_menu(|ui| {
            ui.set_min_width(150.0);
            if ui
                .button(if english { "Duplicate" } else { "複製" })
                .clicked()
            {
                *action = Some(PresetAction::Duplicate(index));
                ui.close_menu();
            }
            if ui
                .button(if english {
                    "Settings…"
                } else {
                    "詳細設定…"
                })
                .clicked()
            {
                *action = Some(PresetAction::Settings(index));
                ui.close_menu();
            }
            if ui
                .button(if english {
                    "Rename…"
                } else {
                    "名前を変更…"
                })
                .clicked()
            {
                *action = Some(PresetAction::Rename(index));
                ui.close_menu();
            }
            if ui
                .button(if english {
                    "Export…"
                } else {
                    "書き出し…"
                })
                .clicked()
            {
                *action = Some(PresetAction::Export(index));
                ui.close_menu();
            }
            ui.separator();
            if ui
                .add_enabled(
                    can_delete,
                    egui::Button::new(
                        egui::RichText::new(if english { "Delete" } else { "削除" })
                            .color(Color32::from_rgb(255, 140, 130)),
                    ),
                )
                .clicked()
            {
                *action = Some(PresetAction::Delete(index));
                ui.close_menu();
            }
        });
    }

    fn apply_preset_action(&mut self, action: PresetAction) {
        let english = self.language_english;
        match action {
            PresetAction::Rename(index) => {
                let name = brush_label(&self.brushes[index].name, english).to_owned();
                self.brush_rename = Some((index, name));
                return;
            }
            PresetAction::Settings(index) => {
                self.select_brush_preset(index);
                self.show_brush_settings = true;
            }
            PresetAction::Duplicate(index) => {
                let mut copy = self.brushes[index].clone();
                copy.name = format!(
                    "{} {}",
                    brush_label(&copy.name, english),
                    if english { "copy" } else { "コピー" }
                );
                self.brushes.insert(index + 1, copy);
                for slot in self.tool_brushes.iter_mut().flatten() {
                    if *slot > index {
                        *slot += 1;
                    }
                }
                self.select_brush_preset(index + 1);
            }
            PresetAction::Export(index) => {
                let name = brush_label(&self.brushes[index].name, english).to_owned();
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Efude Brush", &["efudebrush"])
                    .set_file_name(format!("{name}.efudebrush"))
                    .save_file()
                {
                    self.status = match efude_brush::save_bundle(&path, &self.brushes[index]) {
                        Ok(()) => self.text("ブラシを書き出しました", "Brush exported").into(),
                        Err(error) => error.to_string(),
                    };
                }
            }
            PresetAction::Delete(index) => {
                // Confirmed in `brush_delete_window`.
                self.pending_brush_delete = Some(index);
                return;
            }
        }
        // Indices shifted: previews are re-rendered on demand.
        self.brush_previews.clear();
    }

    /// Renames a brush preset.
    fn brush_rename_window(&mut self, ctx: &egui::Context) {
        let Some((index, mut name)) = self.brush_rename.take() else {
            return;
        };
        if index >= self.brushes.len() {
            return;
        }
        let mut done = None;
        egui::Window::new(self.text("ブラシの名前", "Brush Name"))
            .id(egui::Id::new("brush-rename"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                let field = ui.add(egui::TextEdit::singleline(&mut name).desired_width(220.0));
                if !field.has_focus() && !field.lost_focus() {
                    field.request_focus();
                }
                let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.horizontal(|ui| {
                    if ui.button("OK").clicked() || entered {
                        done = Some(true);
                    }
                    if ui.button(self.text("キャンセル", "Cancel")).clicked()
                        || ui.input(|i| i.key_pressed(egui::Key::Escape))
                    {
                        done = Some(false);
                    }
                });
            });
        match done {
            Some(true) => {
                let name = name.trim();
                if !name.is_empty() {
                    self.brushes[index].name = name.chars().take(64).collect();
                    self.brush_previews.remove(&index);
                }
            }
            Some(false) => {}
            None => self.brush_rename = Some((index, name)),
        }
    }

    /// Asks before deleting a brush preset.
    fn brush_delete_window(&mut self, ctx: &egui::Context) {
        let Some(index) = self.pending_brush_delete else {
            return;
        };
        if index >= self.brushes.len() || self.brushes.len() <= 1 {
            self.pending_brush_delete = None;
            return;
        }
        let english = self.language_english;
        let name = brush_label(&self.brushes[index].name, english).to_owned();
        let mut decision = None;
        egui::Window::new(if english {
            "Delete Brush"
        } else {
            "ブラシの削除"
        })
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            ui.label(if english {
                format!("Delete the brush \"{name}\"?")
            } else {
                format!("ブラシ「{name}」を削除しますか？")
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(if english { "Delete" } else { "削除" })
                                .color(Color32::WHITE),
                        )
                        .fill(Color32::from_rgb(190, 60, 60)),
                    )
                    .clicked()
                {
                    decision = Some(true);
                }
                if ui
                    .button(if english { "Cancel" } else { "キャンセル" })
                    .clicked()
                {
                    decision = Some(false);
                }
            });
        });
        match decision {
            Some(true) => {
                self.pending_brush_delete = None;
                self.brushes.remove(index);
                // Remembered brushes after the deleted one move up.
                for slot in &mut self.tool_brushes {
                    *slot = match *slot {
                        Some(i) if i == index => None,
                        Some(i) if i > index => Some(i - 1),
                        other => other,
                    };
                }
                if self.selected_brush >= index && self.selected_brush > 0 {
                    self.selected_brush -= 1;
                }
                self.selected_brush = self.selected_brush.min(self.brushes.len() - 1);
                self.size = self.brushes[self.selected_brush].size;
                self.brush_previews.clear();
            }
            Some(false) => self.pending_brush_delete = None,
            None => {}
        }
    }

    /// Texture of a sample stroke painted with brush `index`, re-rendered
    /// only when the brush changes.
    fn brush_preview(&mut self, index: usize, ctx: &egui::Context) -> egui::TextureId {
        let signature = brush_signature(&self.brushes[index]);
        if let Some(preview) = self.brush_previews.get(&index)
            && preview.signature == signature
        {
            return preview.texture.id();
        }
        let pixels = render_brush_preview(&self.brushes[index]);
        let image = egui::ColorImage::from_rgba_unmultiplied(PREVIEW_SIZE, &pixels);
        let texture = match self.brush_previews.remove(&index) {
            Some(mut preview) => {
                preview.texture.set(image, egui::TextureOptions::LINEAR);
                preview.texture
            }
            None => ctx.load_texture(
                format!("brush-preview-{index}"),
                image,
                egui::TextureOptions::LINEAR,
            ),
        };
        let id = texture.id();
        self.brush_previews
            .insert(index, BrushPreview { signature, texture });
        id
    }
}

fn localized_history_name(name: &str, english: bool) -> &str {
    for (ja, en) in [
        ("編集", "Edit"),
        ("描画", "Paint"),
        ("消しゴム", "Erase"),
        ("ぼかし", "Blur"),
        ("指先", "Smudge"),
        ("塗りつぶし", "Fill"),
        ("図形", "Shape"),
        ("切り抜き", "Crop"),
        ("グラデーション", "Gradient"),
        ("自由変形", "Free transform"),
        ("メッシュ変形", "Mesh transform"),
        ("フィルター", "Filter"),
        ("レイヤー結合", "Merge layers"),
        ("レイヤーをすべて削除", "Delete all layers"),
        ("レイヤーを追加", "Add layer"),
        ("レイヤーセットを追加", "Add layer set"),
        ("レイヤーを削除", "Delete layer"),
        ("レイヤーを移動", "Move layer"),
        ("キャンバスを編集", "Edit canvas"),
        ("レイヤー属性", "Layer properties"),
        ("レイヤーマスク", "Layer mask"),
        ("ベクター編集", "Edit vector"),
        ("選択範囲", "Selection"),
        ("文書設定", "Document settings"),
        ("下絵", "Tracing guide"),
    ] {
        if name == ja || name == en {
            return if english { en } else { ja };
        }
    }
    name
}
fn icon_button(ui: &mut egui::Ui, redo: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(26.0, 22.0), egui::Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, 5.0, Color32::from_rgb(48, 49, 58));
    }
    crate::icons::paint_history_icon(
        ui.painter(),
        Rect::from_center_size(rect.center(), Vec2::splat(14.0)),
        redo,
        Color32::from_rgb(210, 210, 222),
    );
    response
}

/// Closes the open menu when one of its buttons was clicked.
fn close_menu_on_click(ui: &mut egui::Ui) {
    if ui.input(|input| input.pointer.any_click()) && ui.ui_contains_pointer() {
        ui.close_menu();
    }
}

/// Everything that changes how a brush's preview looks.
fn brush_signature(brush: &Brush) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    brush.name.hash(&mut hasher);
    std::mem::discriminant(&brush.kind).hash(&mut hasher);
    for source in [
        brush.size_source,
        brush.opacity_source,
        brush.concentration_source,
        brush.mix_source,
        brush.dilution_source,
    ] {
        std::mem::discriminant(&source).hash(&mut hasher);
    }
    std::mem::discriminant(&brush.bleed).hash(&mut hasher);
    std::mem::discriminant(&brush.mix.sample_range).hash(&mut hasher);
    brush.antialias.hash(&mut hasher);
    [
        brush.wet_edge_on,
        brush.settle,
        brush.grain_fixed,
        brush.grain_random_rotation,
        brush.grain_invert,
        brush.grain_binary,
        brush.follow_stroke_direction,
    ]
    .hash(&mut hasher);
    for value in [
        brush.speed_size,
        brush.speed_opacity,
        brush.hue_jitter,
        brush.saturation_jitter,
        brush.brightness_jitter,
        brush.size,
        brush.opacity,
        brush.spacing,
        brush.hardness,
        brush.grain,
        brush.grain_scale,
        brush.tip_aspect,
        brush.tip_rotation,
        brush.scatter,
        brush.size_min,
        brush.opacity_min,
        brush.concentration_min,
        brush.mix_min,
        brush.dilution_min,
        brush.pressure_curve,
        brush.pressure_curve_x1,
        brush.pressure_curve_y1,
        brush.pressure_curve_x2,
        brush.pressure_curve_y2,
        brush.mix.blend,
        brush.mix.dilution,
        brush.mix.persistence,
        brush.mix.charge,
        brush.wet_edge,
        brush.wet_edge_width,
    ] {
        value.to_bits().hash(&mut hasher);
    }
    for texture in [&brush.tip, &brush.grain_tip] {
        texture
            .as_ref()
            .map(|t| (t.width, t.height, t.coverage.len()))
            .hash(&mut hasher);
    }
    hasher.finish()
}

/// Paints an S-shaped sample stroke with pressure rising and falling, the
/// way the brush would paint it. Brushes that only act on existing paint
/// (eraser, blur, smudge, blender) cross a two-color swatch and carry its edge onto clear paper.
fn render_brush_preview(brush: &Brush) -> Vec<u8> {
    use efude_brush::engine::{self, DabStyle, DabTarget, StrokeRaster};
    let [width, height] = PREVIEW_SIZE;
    let mut doc = Document::new(width as u32, height as u32);
    let blender = brush.mix.blend > 0.0 && (brush.mix.dilution >= 0.7 || brush.mix.charge == 0.);
    let acts_on_paint = matches!(
        brush.kind,
        BrushKind::Eraser | BrushKind::Blur | BrushKind::Smudge
    ) || blender;
    if acts_on_paint {
        for y in 4..height - 4 {
            for x in width / 8..width * 3 / 4 {
                let color = if x < width / 2 {
                    [173, 106, 117, 255]
                } else {
                    [83, 120, 161, 255]
                };
                doc.layers[0].pixels.set_pixel(x as u32, y as u32, color);
            }
        }
    }
    let diameter = if acts_on_paint {
        brush.size.clamp(16., 32.)
    } else {
        (brush.size * 0.55).clamp(5., 22.)
    };
    let style = DabStyle {
        brush,
        kind: brush.kind,
        eraser: matches!(brush.kind, BrushKind::Eraser),
        color: [232, 232, 232, 255],
        size: diameter,
    };
    let mut history = History::default();
    history.begin();
    let mut raster = StrokeRaster::new([0.88; 3], brush.mix.charge, glam::Vec2::new(12.0, 22.0));
    let step = (diameter * brush.spacing).clamp(0.3, 4.0);
    let (x0, x1) = (14.0f32, width as f32 - 14.0);
    let steps = ((x1 - x0) / step).ceil() as usize;
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let wave = (t * std::f32::consts::TAU).sin();
        // Work the blender back and forth across the seam. The smudge sample
        // instead continues in one direction off the swatch, pulling a tail.
        let (x, y) = if blender {
            (
                width as f32 * (0.5 - 0.18 * (t * 3. * std::f32::consts::PI).cos()),
                height as f32 * (0.22 + 0.56 * t),
            )
        } else {
            (x0 + (x1 - x0) * t, height as f32 * (0.5 - wave * 0.18))
        };
        let pressure = brush.map_pressure((t * std::f32::consts::PI).sin().max(0.0).powf(0.8));
        let point = InkPoint::new(x, y, pressure, (i * 4) as u64);
        let dynamics = engine::dynamics(brush, &point, raster.last_dab, 1.0);
        let mut target = DabTarget {
            doc: &mut doc,
            layer: 0,
            selection: None,
            history: &mut history,
        };
        raster.stamp(&mut target, style, &dynamics, point);
        raster.finish_dab(style, point);
    }
    let mut target = DabTarget {
        doc: &mut doc,
        layer: 0,
        selection: None,
        history: &mut history,
    };
    raster.finish_stroke(&mut target, brush);
    doc.layers[0].pixels.to_dense()
}

#[cfg(test)]
mod preview_tests {
    use super::*;

    #[test]
    fn lightweight_brush_sample_tracks_dynamics_and_grain_changes() {
        let mut brush = crate::default_presets().remove(0);
        for change in [
            |b: &mut Brush| b.speed_size += 0.3,
            |b: &mut Brush| b.speed_opacity += 0.2,
            |b: &mut Brush| b.grain_binary = !b.grain_binary,
            |b: &mut Brush| b.grain_invert = !b.grain_invert,
            |b: &mut Brush| b.antialias ^= 1,
            |b: &mut Brush| b.grain_fixed = !b.grain_fixed,
        ] {
            let before = brush_signature(&brush);
            change(&mut brush);
            assert_ne!(before, brush_signature(&brush));
        }
    }

    #[test]
    fn paint_workflow_samples_show_each_brush_on_a_quiet_ground() {
        let mut effects: Vec<Vec<u8>> = Vec::new();
        for brush in crate::default_presets() {
            let pixels = render_brush_preview(&brush);
            assert!(pixels.chunks_exact(4).any(|p| p[3] > 32), "{}", brush.name);
            let mut dry = brush.clone();
            dry.opacity = 0.;
            let ground = render_brush_preview(&dry);
            if matches!(
                brush.name.as_str(),
                "消しゴム" | "境界ぼかし" | "指先伸ばし" | "色混ぜ"
            ) {
                assert!(
                    ground.chunks_exact(4).any(|p| p[0] > p[2]),
                    "{}",
                    brush.name
                );
                assert!(
                    ground.chunks_exact(4).any(|p| p[0] < p[2]),
                    "{}",
                    brush.name
                );
                for other in &effects {
                    let differing = pixels
                        .chunks_exact(4)
                        .zip(other.chunks_exact(4))
                        .filter(|(a, b)| a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > 12))
                        .count();
                    assert!(differing > 20, "{}: {differing}", brush.name);
                }
                effects.push(pixels.clone());
            }
            let changed = pixels
                .chunks_exact(4)
                .zip(ground.chunks_exact(4))
                .filter(|(a, b)| a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > 8))
                .count();
            assert!(changed > 20, "{} changed {changed} pixels", brush.name);
        }
        assert_eq!(effects.len(), 4);
    }
}

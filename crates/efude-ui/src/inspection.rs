// SPDX-FileCopyrightText: 2026 AiWithYou
// SPDX-License-Identifier: MPL-2.0
use super::*;
use efude_canvas::inspection::{self, CANDIDATES_PER_KIND, Kind, Options, Report};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};

struct Job {
    cancel: Arc<AtomicBool>,
    receiver: mpsc::Receiver<Result<Report, String>>,
    document_id: u64,
    state_token: u64,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// Keep stable report indices across filters, including ignored matches.
/// Both the overlay and the virtualized list use the same bounded slice.
#[derive(Default)]
struct Review {
    report: Report,
    kind: Option<Kind>,
    ignored: std::collections::HashSet<usize>,
    visible: Vec<usize>,
    current: Option<usize>,
}

fn kind_name(kind: Kind, en: bool) -> &'static str {
    match (kind, en) {
        (Kind::Hole, false) => "透明穴",
        (Kind::Speck, false) => "孤立点",
        (Kind::Outside, false) => "範囲外",
        (Kind::Hole, true) => "Holes",
        (Kind::Speck, true) => "Specks",
        (Kind::Outside, true) => "Outside",
    }
}

impl Review {
    fn new(report: Report) -> Self {
        let mut review = Self {
            report,
            ..Self::default()
        };
        review.refresh();
        review
    }

    fn refresh(&mut self) {
        self.visible.clear();
        self.visible.extend(
            self.report
                .candidates
                .iter()
                .enumerate()
                .filter(|(_, c)| self.kind.is_none_or(|k| c.kind == k))
                .take(CANDIDATES_PER_KIND)
                .map(|(index, _)| index)
                .filter(|index| !self.ignored.contains(index)),
        );
        // Keep an ignored row as a navigation anchor until the kind changes.
        self.current = self.current.filter(|&i| {
            self.kind
                .is_none_or(|kind| self.report.candidates[i].kind == kind)
        });
    }

    fn position(&self) -> Option<usize> {
        self.current
            .and_then(|i| self.visible.binary_search(&i).ok())
    }

    fn step(&mut self, forward: bool) -> Option<[u32; 4]> {
        let len = self.visible.len();
        if len == 0 {
            return None;
        }
        let position = match (self.current, forward) {
            (None, true) => 0,
            (None, false) => len - 1,
            (Some(i), true) => self.visible.partition_point(|&v| v <= i) % len,
            (Some(i), false) => (self.visible.partition_point(|&v| v < i) + len - 1) % len,
        };
        let index = self.visible[position];
        self.current = Some(index);
        Some(self.report.candidates[index].bounds)
    }

    fn ui(&mut self, ui: &mut egui::Ui, en: bool) -> Option<[u32; 4]> {
        let [holes, specks, outside] = self.report.counts;
        ui.label(if en {
            format!("Holes {holes} · Specks {specks} · Outside {outside}")
        } else {
            format!("透明穴 {holes} · 孤立点 {specks} · 範囲外 {outside}")
        });
        let hidden = self.report.hidden_layers;
        if hidden > 0 {
            ui.label(if en {
                format!("{hidden} hidden or zero-opacity layers were excluded.")
            } else {
                format!("非表示・不透明度0の{hidden}レイヤーは検出に含まれていません。")
            });
        }
        if self.report.candidates.is_empty() {
            return None;
        }
        let mut focus = None;
        let mut reset_scroll = false;
        ui.horizontal_wrapped(|ui| {
            let before = self.kind;
            ui.selectable_value(&mut self.kind, None, if en { "All" } else { "すべて" });
            for kind in [Kind::Hole, Kind::Speck, Kind::Outside] {
                ui.selectable_value(&mut self.kind, Some(kind), kind_name(kind, en));
            }
            if self.kind != before {
                self.current = None;
                self.refresh();
                reset_scroll = true;
            }
        });
        if holes + specks + outside > CANDIDATES_PER_KIND {
            ui.small(if en {
                "First 500 matches per view. Choose a kind to review it separately."
            } else {
                "各表示は先頭500件まで。種類ごとに絞り込めます。"
            });
        }
        ui.horizontal_wrapped(|ui| {
            for (forward, label) in [
                (false, if en { "Previous" } else { "前へ" }),
                (true, if en { "Next" } else { "次へ" }),
            ] {
                if ui
                    .add_enabled(!self.visible.is_empty(), egui::Button::new(label))
                    .clicked()
                {
                    focus = self.step(forward);
                }
            }
            ui.label(format!(
                "{} / {}",
                self.position().map_or(0, |i| i + 1),
                self.visible.len()
            ));
            if !self.ignored.is_empty()
                && ui
                    .small_button(if en {
                        "Reset ignored"
                    } else {
                        "対象外を戻す"
                    })
                    .clicked()
            {
                self.ignored.clear();
                self.refresh();
            }
        });
        let row_height = ui.spacing().interact_size.y;
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt("check_results")
            .max_height(168.);
        if reset_scroll {
            scroll = scroll.vertical_scroll_offset(0.);
        } else if focus.is_some()
            && let Some(pos) = self.position()
        {
            scroll = scroll.vertical_scroll_offset(
                pos.saturating_sub(2) as f32 * (row_height + ui.spacing().item_spacing.y),
            );
        }
        let mut ignore = None;
        scroll.show_rows(ui, row_height, self.visible.len(), |ui, rows| {
            for row in rows {
                let i = self.visible[row];
                let candidate = &self.report.candidates[i];
                ui.horizontal(|ui| {
                    let label = format!(
                        "{} · {} px² · ({}, {})",
                        kind_name(candidate.kind, en),
                        candidate.area,
                        candidate.bounds[0],
                        candidate.bounds[1]
                    );
                    if ui
                        .selectable_label(self.current == Some(i), label)
                        .clicked()
                    {
                        self.current = Some(i);
                        focus = Some(candidate.bounds);
                    }
                    if ui
                        .small_button(if en { "Ignore" } else { "対象外" })
                        .clicked()
                    {
                        ignore = Some(i);
                    }
                });
            }
        });
        if let Some(i) = ignore {
            self.ignored.insert(i);
            self.refresh();
        }
        focus
    }
}

#[derive(Default)]
pub(crate) struct State {
    pub open: bool,
    document_id: u64,
    state_token: u64,
    layers: Vec<u64>,
    options: Options,
    region: u8,
    custom: [u32; 4],
    job: Option<Job>,
    review: Option<Review>,
    original_view: Option<(Vec2, f32)>,
    message: String,
    overlay: bool,
}

impl EfudeApp {
    fn use_selected_check_layers(&mut self) {
        let layer = &self.doc.layers[self.selected_layer];
        self.inspection.layers = if layer.kind == LayerKind::Raster {
            vec![layer.id]
        } else {
            let ids = efude_canvas::subtree_ids(&self.doc.layers, layer.id);
            self.doc
                .layers
                .iter()
                .filter(|l| l.kind == LayerKind::Raster && ids.contains(&l.id))
                .map(|l| l.id)
                .collect()
        };
    }

    pub(crate) fn open_finishing_check(&mut self) {
        let id = self.history.document_id();
        if self.inspection.document_id != id {
            self.inspection = State::default();
            self.inspection.document_id = id;
            self.use_selected_check_layers();
            self.inspection.custom = [0, 0, self.doc.width, self.doc.height];
            self.inspection.region = u8::from(self.comic_doc().is_some());
            self.inspection.overlay = true;
        }
        self.inspection.open = true;
    }

    pub(crate) fn finishing_check_dialog(&mut self, ctx: &egui::Context) {
        if !self.inspection.open {
            return;
        }
        let doc_id = self.history.document_id();
        let token = self.history.state_token();
        if self.inspection.document_id != doc_id {
            self.open_finishing_check();
        }
        if self.inspection.state_token != token {
            self.inspection.state_token = token;
            self.inspection.layers.retain(|id| {
                self.doc
                    .layers
                    .iter()
                    .any(|l| l.id == *id && l.kind == LayerKind::Raster)
            });
            if self.inspection.review.take().is_some() {
                self.inspection.message = self
                    .text(
                        "編集されたため、もう一度チェックしてください",
                        "Artwork changed. Check again.",
                    )
                    .into();
            }
        }
        if let Some(job) = &self.inspection.job {
            if job.document_id != doc_id || job.state_token != token {
                self.inspection.job = None;
                self.inspection.message = self
                    .text(
                        "編集されたためチェックを中止しました",
                        "Check cancelled because the artwork changed.",
                    )
                    .into();
            } else {
                match job.receiver.try_recv() {
                    Ok(result) => {
                        self.inspection.job = None;
                        match result {
                            Ok(report) => self.inspection.review = Some(Review::new(report)),
                            Err(message) => self.inspection.message = message,
                        }
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.inspection.job = None;
                        self.inspection.message = self
                            .text("チェックが中断されました", "Check interrupted.")
                            .into();
                    }
                    Err(mpsc::TryRecvError::Empty) => {}
                }
            }
        }
        let en = self.language_english;
        let trim = self
            .comic_doc()
            .map(|c| c.page.geometry())
            .filter(|g| g.canvas_width == self.doc.width && g.canvas_height == self.doc.height)
            .map(|g| {
                [
                    g.trim[0].x.floor() as u32,
                    g.trim[0].y.floor() as u32,
                    g.trim[1].x.ceil() as u32,
                    g.trim[1].y.ceil() as u32,
                ]
            });
        let mut open = true;
        let mut changed = false;
        let mut start = false;
        let mut focus = None;
        let mut restore = false;
        egui::Window::new(if en {
            "Finishing check"
        } else {
            "塗り残し・消し忘れチェック"
        })
        .open(&mut open)
        .default_pos(egui::pos2(12., self.canvas_viewport.0.top().max(48.)))
        .default_width(345.0)
        .vscroll(true)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .button(if en {
                        "Use selected layer"
                    } else {
                        "選択中に合わせる"
                    })
                    .clicked()
                {
                    self.use_selected_check_layers();
                    changed = true;
                }
                let n = self.inspection.layers.len();
                ui.label(if en {
                    format!("Layers: {n}")
                } else {
                    format!("対象 {n} 枚")
                });
            });
            ui.collapsing(
                if en {
                    "Layers to check"
                } else {
                    "対象レイヤー"
                },
                |ui| {
                    ui.label(if en {
                        "Exclude an opaque background to detect transparent holes."
                    } else {
                        "透明穴を調べるときは、不透明な背景を対象から外してください。"
                    });
                    let layers = self
                        .doc
                        .layers
                        .iter()
                        .rev()
                        .filter(|l| l.kind == LayerKind::Raster);
                    let count = layers.clone().count();
                    egui::ScrollArea::vertical()
                        .id_salt("check_layers")
                        .max_height(140.0)
                        .show_rows(ui, ui.spacing().interact_size.y, count, |ui, rows| {
                            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                            for layer in layers.skip(rows.start).take(rows.len()) {
                                let mut checked = self.inspection.layers.contains(&layer.id);
                                if ui
                                    .checkbox(&mut checked, &layer.name)
                                    .on_hover_text(&layer.name)
                                    .changed()
                                {
                                    self.inspection.layers.retain(|id| *id != layer.id);
                                    if checked {
                                        self.inspection.layers.push(layer.id);
                                    }
                                    changed = true;
                                }
                            }
                        });
                },
            );
            ui.horizontal(|ui| {
                ui.label(if en {
                    "Maximum hole area"
                } else {
                    "透明穴の最大面積"
                });
                changed |= ui
                    .add(
                        egui::DragValue::new(&mut self.inspection.options.hole_area)
                            .range(0..=10_000)
                            .suffix(" px²"),
                    )
                    .changed();
            });
            ui.horizontal(|ui| {
                ui.label(if en {
                    "Maximum speck area"
                } else {
                    "孤立点の最大面積"
                });
                changed |= ui
                    .add(
                        egui::DragValue::new(&mut self.inspection.options.speck_area)
                            .range(0..=10_000)
                            .suffix(" px²"),
                    )
                    .changed();
            });
            ui.horizontal(|ui| {
                ui.label(if en {
                    "Alpha threshold"
                } else {
                    "透明とみなすアルファ"
                });
                changed |= ui
                    .add(
                        egui::DragValue::new(&mut self.inspection.options.alpha_threshold)
                            .range(0..=254),
                    )
                    .changed();
            });
            ui.horizontal(|ui| {
                ui.label(if en {
                    "Finishing area"
                } else {
                    "仕上がり範囲"
                });
                changed |= ui
                    .selectable_value(
                        &mut self.inspection.region,
                        0,
                        if en { "Canvas" } else { "キャンバス" },
                    )
                    .changed();
                if trim.is_some() {
                    changed |= ui
                        .selectable_value(
                            &mut self.inspection.region,
                            1,
                            if en { "Trim" } else { "漫画の仕上がり" },
                        )
                        .changed();
                }
                changed |= ui
                    .selectable_value(
                        &mut self.inspection.region,
                        2,
                        if en { "Custom" } else { "指定" },
                    )
                    .changed();
            });
            if self.inspection.region == 2 {
                ui.horizontal(|ui| {
                    for (i, name) in ["X₁", "Y₁", "X₂", "Y₂"].into_iter().enumerate() {
                        ui.label(name);
                        changed |= ui
                            .add(egui::DragValue::new(&mut self.inspection.custom[i]).range(
                                0..=if i % 2 == 0 {
                                    self.doc.width
                                } else {
                                    self.doc.height
                                },
                            ))
                            .changed();
                    }
                });
            }
            if self.inspection.region == 1 {
                ui.label(if en {
                    "Bleed beyond the trim can be intentional."
                } else {
                    "仕上がり外の塗り足しは、意図した描画の場合もあります。"
                });
            }
            ui.horizontal(|ui| {
                start = ui
                    .add_enabled(
                        self.inspection.job.is_none()
                            && !self.inspection.layers.is_empty()
                            && self.active.is_empty()
                            && !self.history.is_active(),
                        egui::Button::new(if en { "Check" } else { "チェック" }),
                    )
                    .clicked();
                if self.inspection.job.is_some() {
                    ui.spinner();
                    if ui.button(if en { "Cancel" } else { "中止" }).clicked() {
                        self.inspection.job = None;
                    }
                }
                ui.checkbox(
                    &mut self.inspection.overlay,
                    if en { "Highlight" } else { "候補を強調" },
                );
                restore = ui
                    .add_enabled(
                        self.inspection.original_view.is_some(),
                        egui::Button::new(if en { "Restore view" } else { "元の表示" }),
                    )
                    .clicked();
            });
            if !self.inspection.message.is_empty() {
                ui.label(&self.inspection.message);
            }
            if let Some(review) = &mut self.inspection.review {
                focus = review.ui(ui, en);
            }
        });
        self.inspection.open = open;
        if changed || !open {
            self.inspection.review = None;
            self.inspection.job = None;
            self.inspection.message.clear();
        }
        if !open {
            self.inspection.original_view = None;
            return;
        }
        if restore && let Some((center, zoom)) = self.inspection.original_view.take() {
            self.navigator_center = center;
            self.zoom = zoom;
        }
        if let Some(b) = focus {
            self.inspection
                .original_view
                .get_or_insert((self.navigator_center, self.zoom));
            self.navigator_center =
                Vec2::new((b[0] + b[2]) as f32 * 0.5, (b[1] + b[3]) as f32 * 0.5);
            self.zoom = (220.0
                / ((b[2] - b[0]).max(b[3] - b[1]).max(16) as f32
                    * self.canvas_viewport.1.max(0.001)))
            .clamp(0.01, 64.0);
        }
        if start {
            self.inspection.options.finishing_bounds = match self.inspection.region {
                1 => trim,
                2 => Some(self.inspection.custom),
                _ => None,
            };
            let options = self.inspection.options.clone();
            let snapshot = inspection::Snapshot::new(&self.doc, &self.inspection.layers);
            let cancel = Arc::new(AtomicBool::new(false));
            let flag = cancel.clone();
            let (sender, receiver) = mpsc::channel();
            let repaint = ctx.clone();
            match std::thread::Builder::new()
                .name("efude-finishing-check".into())
                .spawn(move || {
                    let result = snapshot.inspect(&options, &flag);
                    let _ = sender.send(result);
                    repaint.request_repaint();
                }) {
                Ok(_) => {
                    self.inspection.job = Some(Job {
                        cancel,
                        receiver,
                        document_id: doc_id,
                        state_token: token,
                    });
                    self.inspection.review = None;
                    self.inspection.message.clear();
                }
                Err(error) => self.inspection.message = error.to_string(),
            }
        }
    }

    pub(crate) fn paint_finishing_check(
        &self,
        painter: &egui::Painter,
        to_screen: &impl Fn(Vec2) -> Pos2,
    ) {
        if !self.inspection.open
            || !self.inspection.overlay
            || self.inspection.document_id != self.history.document_id()
            || self.inspection.state_token != self.history.state_token()
            || !self.active.is_empty()
            || self.history.is_active()
        {
            return;
        }
        let Some(review) = &self.inspection.review else {
            return;
        };
        for &i in &review.visible {
            let candidate = &review.report.candidates[i];
            let b = candidate.bounds;
            let color = match candidate.kind {
                Kind::Hole => Color32::from_rgb(0, 210, 255),
                Kind::Speck => Color32::from_rgb(255, 80, 190),
                Kind::Outside => Color32::from_rgb(255, 170, 30),
            };
            let points = [
                Vec2::new(b[0] as f32, b[1] as f32),
                Vec2::new(b[2] as f32, b[1] as f32),
                Vec2::new(b[2] as f32, b[3] as f32),
                Vec2::new(b[0] as f32, b[3] as f32),
            ]
            .map(to_screen);
            if !painter
                .clip_rect()
                .intersects(egui::Rect::from_points(&points).expand(10.))
            {
                continue;
            }
            for j in 0..4 {
                painter.line_segment([points[j], points[(j + 1) % 4]], Stroke::new(2.0, color));
            }
            let center = to_screen(Vec2::new(
                (b[0] + b[2]) as f32 * 0.5,
                (b[1] + b[3]) as f32 * 0.5,
            ));
            painter.circle_stroke(center, 5.0, Stroke::new(1.5, color));
            if review.current == Some(i) {
                painter.circle_stroke(center, 9.0, Stroke::new(2.0, color));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use efude_canvas::inspection::Candidate;

    #[test]
    fn lightweight_review_has_separate_limits_and_stable_ignored_entries() {
        let mut report = Report::default();
        for kind in [Kind::Speck, Kind::Hole] {
            for x in 0..CANDIDATES_PER_KIND as u32 {
                report.candidates.push(Candidate {
                    kind,
                    area: 1,
                    bounds: [x, 0, x + 1, 1],
                });
            }
        }
        let mut r = Review::new(report);
        assert_eq!(r.visible.len(), CANDIDATES_PER_KIND);
        assert!(
            r.visible
                .iter()
                .all(|&i| r.report.candidates[i].kind == Kind::Speck)
        );
        r.ignored.extend(r.visible.iter().copied());
        r.refresh();
        assert!(r.step(true).is_none());
        r.kind = Some(Kind::Hole);
        r.refresh();
        assert_eq!(r.visible.len(), CANDIDATES_PER_KIND);
        assert_eq!(r.step(false), Some([499, 0, 500, 1]));
        assert_eq!(r.step(true), Some([0, 0, 1, 1]));
        r.kind = Some(Kind::Speck);
        r.refresh();
        assert!(r.visible.is_empty());
        assert!(r.current.is_none());
        r.ignored.clear();
        r.refresh();
        assert_eq!(r.step(true), Some([0, 0, 1, 1]));
    }

    #[test]
    fn lightweight_ignore_keeps_a_place_in_the_list_in_both_directions() {
        for (forward, expected) in [(true, 3), (false, 1)] {
            let report = Report {
                candidates: (0..5)
                    .map(|x| Candidate {
                        kind: Kind::Speck,
                        area: 1,
                        bounds: [x, 0, x + 1, 1],
                    })
                    .collect(),
                ..Default::default()
            };
            let mut r = Review::new(report);
            r.current = Some(2);
            r.ignored.insert(2);
            r.refresh();
            assert_eq!(r.position(), None);
            assert_eq!(r.step(forward).unwrap()[0], expected);
        }
    }

    #[test]
    fn lightweight_abandoned_checks_signal_the_worker_to_stop() {
        let flag = Arc::new(AtomicBool::new(false));
        let (_sender, receiver) = mpsc::channel();
        let job = Job {
            cancel: flag.clone(),
            receiver,
            document_id: 1,
            state_token: 2,
        };
        let mut state = State {
            job: Some(job),
            ..Default::default()
        };
        assert!(!flag.load(Ordering::Relaxed));
        state.job = None;
        assert!(flag.load(Ordering::Relaxed));
    }
}

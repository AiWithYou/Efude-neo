// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 Hakoniwa
//! The canvas view: drawing, input on the canvas and overlays.

use super::*;
use std::sync::Arc;

type VisibleRange = (std::ops::Range<usize>, std::ops::Range<usize>);
type OutlineRuns = Arc<Vec<(Vec2, Vec2)>>;

#[derive(Clone, PartialEq, Eq)]
struct OutlineKey {
    document_id: u64,
    selection_revision: u64,
    size: (usize, usize),
    visible: VisibleRange,
    step: usize,
}

#[derive(Clone)]
struct CachedOutline {
    key: OutlineKey,
    runs: OutlineRuns,
}

fn outline_cache_id() -> egui::Id {
    egui::Id::new("efude-selection-outline")
}

impl GpuCanvasSurface {
    /// wgpu 24 passes the texture's storage usage to single-mip DX12 views,
    /// even when their descriptor restricts usage. An sRGB UAV loses the
    /// device. Only sample sRGB across multiple mips, and let the first full
    /// composite write every tile (including empty ones) instead of clearing.
    fn new_dx12(
        state: &eframe::egui_wgpu::RenderState,
        width: u32,
        height: u32,
    ) -> Result<Self, wgpu::Error> {
        let device = &state.device;
        let levels = canvas_mip_levels(width, height);
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("efude-dx12-canvas"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: levels.max(2),
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[wgpu::TextureFormat::Rgba8UnormSrgb],
        });
        let storage_view = texture.create_view(&wgpu::TextureViewDescriptor {
            mip_level_count: Some(1),
            usage: Some(wgpu::TextureUsages::STORAGE_BINDING),
            ..Default::default()
        });
        let sample_view = texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(wgpu::TextureFormat::Rgba8UnormSrgb),
            usage: Some(wgpu::TextureUsages::TEXTURE_BINDING),
            ..Default::default()
        });
        let mut renderer = state.renderer.write();
        let texture_id = renderer.register_native_texture_with_sampler_options(
            device,
            &sample_view,
            wgpu::SamplerDescriptor {
                mag_filter: wgpu::FilterMode::Nearest,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::FilterMode::Linear,
                // The extra level on small canvases is only for view creation.
                lod_max_clamp: (levels - 1) as f32,
                ..Default::default()
            },
        );
        if let Some(error) = pollster::block_on(device.pop_error_scope()) {
            renderer.free_texture(&texture_id);
            return Err(error);
        }
        Ok(Self {
            texture,
            storage_view,
            texture_id,
            width,
            height,
        })
    }
}

impl EfudeApp {
    fn outline_runs(&self, ctx: &egui::Context, visible: VisibleRange, step: usize) -> OutlineRuns {
        let key = OutlineKey {
            document_id: self.history.document_id(),
            selection_revision: self.history.selection_revision(),
            size: (self.doc.width as usize, self.doc.height as usize),
            visible,
            step,
        };
        // Selection brush, shape and move gestures can mutate the mask in
        // place before the resulting change reaches history.
        let live = self.selection_before_gesture.is_some();
        if !live
            && let Some(cached) = ctx.data(|d| d.get_temp::<CachedOutline>(outline_cache_id()))
            && cached.key == key
        {
            return cached.runs;
        }
        let runs = Arc::new(selection_outline(
            &self.selection.mask,
            key.size,
            key.visible.clone(),
            step,
        ));
        if !live {
            ctx.data_mut(|d| {
                d.insert_temp(
                    outline_cache_id(),
                    CachedOutline {
                        key,
                        runs: runs.clone(),
                    },
                )
            });
        }
        runs
    }

    fn canvas_contains_screen_position(&self, pos: Pos2, rect: Rect, scale: f32) -> bool {
        let point = self.document_position_unsnapped(pos, rect, scale);
        (0.0..=self.doc.width as f32).contains(&point.x)
            && (0.0..=self.doc.height as f32).contains(&point.y)
    }

    // Pixel tools address the cell under the pointer. Snapping and rounding
    // are for geometric points and would select a neighbouring cell.
    fn pixel_at_pointer(&self, pos: Pos2, rect: Rect, scale: f32) -> Option<(u32, u32)> {
        let p = self.document_position_unsnapped(pos, rect, scale);
        ((0.0..self.doc.width as f32).contains(&p.x)
            && (0.0..self.doc.height as f32).contains(&p.y))
        .then_some((p.x as u32, p.y as u32))
    }

    fn start_window_samples(&mut self, ctx: &egui::Context, origin: Pos2, rect: Rect, scale: f32) {
        self.stroke_started_at = Some(std::time::Instant::now());
        self.window_samples_started = false;
        self.stroke_window_origin = Some(origin)
            .filter(|origin| self.canvas_contains_screen_position(*origin, rect, scale))
            .map(|origin| {
                let point = self.document_position(origin, rect, scale);
                let pressure = Self::pressure_at(ctx, origin).clamp(0.0, 1.0);
                let time_ms = ctx
                    .input(|input| (input.time * 1000.0) as u64)
                    .saturating_sub(1);
                (origin, InkPoint::new(point.x, point.y, pressure, time_ms))
            });
    }

    fn uses_contact_strokes(&self) -> bool {
        matches!(
            self.tool,
            Tool::Brush
                | Tool::Blur
                | Tool::Smudge
                | Tool::Eraser
                | Tool::SelectionBrush
                | Tool::QuickMask
        )
    }

    pub(crate) fn capture_coalesced_window_contacts_before_ui(&mut self, ctx: &egui::Context) {
        if self.canvas_input_handled
            || self.reserves_canvas_pointer(ctx)
            || !self.uses_contact_strokes()
            || self.paste_preview.is_some()
            || self.selection_start.is_some()
            || self.stroke_builder.is_some()
            || !self.active.is_empty()
            || !self.frame_pen_packets.is_empty()
            || !ctx.input(|input| input.focused)
        {
            return;
        }
        let Some((rect, scale)) = self.canvas_screen else {
            return;
        };
        let events = ctx.input(|input| input.events.clone());
        let presses = events
            .iter()
            .filter(|event| {
                matches!(
                    event,
                    egui::Event::PointerButton {
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        ..
                    }
                )
            })
            .count();
        let first_press = events.iter().position(|event| {
            matches!(
                event,
                egui::Event::PointerButton {
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    ..
                }
            )
        });
        let last_release = events.iter().rposition(|event| {
            matches!(
                event,
                egui::Event::PointerButton {
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    ..
                }
            )
        });
        let completed_contact = first_press
            .zip(last_release)
            .is_some_and(|(press, release)| press < release);
        if presses >= 2 || completed_contact {
            // A contact may finish before egui can allocate a drag. Keep
            // their ordered presses, samples and releases through the same
            // gesture functions used for an already captured stroke.
            self.sync_tool_change();
            self.continue_window_contacts(ctx, &events, rect, scale);
        }
    }

    fn begin_sampled_canvas_gesture(
        &mut self,
        ctx: &egui::Context,
        pos: Pos2,
        origin: Pos2,
        rect: Rect,
        scale: f32,
        modifiers: egui::Modifiers,
    ) {
        let q = self.document_position(pos, rect, scale);
        self.selection_start = Some((q.x.round() as i32, q.y.round() as i32));
        if matches!(self.tool, Tool::SelectionBrush | Tool::QuickMask) {
            self.begin_selection_operation(modifiers);
            if self.selection_erase {
                self.selection_combine_mode = SelectionCombineMode::Subtract;
            }
            self.selection.active = false;
            self.selection.mask.clear();
            self.stroke_builder = None;
            self.provisional = None;
        } else {
            self.reset_stroke_buffers();
            self.begin_grain(glam::Vec2::new(q.x, q.y));
            if matches!(
                self.tool,
                Tool::Brush | Tool::Blur | Tool::Smudge | Tool::Eraser
            ) {
                self.begin_brush_stroke();
            } else {
                self.stroke_builder = None;
                self.provisional = None;
            }
            self.history.begin();
            self.raster.previous_mix_color = [
                self.color[0] as f32 / 255.,
                self.color[1] as f32 / 255.,
                self.color[2] as f32 / 255.,
            ];
            self.raster.remaining_charge = self.brushes[self.selected_brush].mix.charge;
        }
        self.active.clear();
        self.stabilized_cursor = None;
        self.raster.last_dab = None;
        self.input_diagnostics = InputDiagnostics::default();
        self.start_window_samples(ctx, origin, rect, scale);
        if modifiers.shift
            && matches!(self.tool, Tool::Brush | Tool::Eraser)
            && let Some((layer, previous)) = self.studio.last_brush_point
            && layer == self.doc.layers[self.selected_layer].id
        {
            let time = ctx.input(|i| (i.time * 1000.) as u64);
            self.push_live_sample(
                InkPoint::new(previous.x, previous.y, 1., time.saturating_sub(1)),
                None,
                ctx,
            );
        }
        self.canvas_gesture_interrupted = false;
    }

    fn canvas_accepts_contact(
        &self,
        ctx: &egui::Context,
        pos: Pos2,
        rect: Rect,
        scale: f32,
    ) -> bool {
        self.canvas_viewport.0.contains(pos)
            && !self.hud_bounds().contains(pos)
            && self.canvas_contains_screen_position(pos, rect, scale)
            && self.canvas_input_layer.is_some()
            && self.canvas_input_layer == ctx.layer_id_at(pos)
    }

    pub(crate) fn process_native_contacts_before_ui(&mut self, ctx: &egui::Context) {
        use efude_input::PenInputEvent;
        let events = std::mem::take(&mut self.frame_pen_events);
        let Some((rect, scale)) = self.canvas_screen else {
            for event in events {
                if let PenInputEvent::Start(packet) | PenInputEvent::Sample(packet) = event {
                    self.frame_pen_packets.push(packet);
                }
            }
            return;
        };
        if self.reserves_canvas_pointer(ctx)
            || !self.uses_contact_strokes()
            || self.paste_preview.is_some()
            || !ctx.input(|input| input.focused)
        {
            for event in events {
                if let PenInputEvent::Start(packet) | PenInputEvent::Sample(packet) = event {
                    self.frame_pen_packets.push(packet);
                }
            }
            return;
        }
        for event in events {
            match event {
                PenInputEvent::Start(packet) => {
                    let captured = self.selection_start.is_some()
                        || self.stroke_builder.is_some()
                        || !self.active.is_empty();
                    if captured
                        && (self.native_contact_active || self.input_diagnostics.tablet_samples > 0)
                    {
                        self.finish_canvas_gesture(false);
                    }
                    let pos = Pos2::new(packet.x, packet.y);
                    if self.selection_start.is_none() {
                        if !self.canvas_accepts_contact(ctx, pos, rect, scale) {
                            self.native_contact_active = false;
                            continue;
                        }
                        self.sync_tool_change();
                        self.begin_sampled_canvas_gesture(
                            ctx,
                            pos,
                            pos,
                            rect,
                            scale,
                            ctx.input(|input| input.modifiers),
                        );
                    }
                    self.native_contact_active = true;
                    self.canvas_input_handled = true;
                    self.sample_native_packet(ctx, packet, rect, scale);
                }
                PenInputEvent::Sample(packet) => {
                    if self.native_contact_active || self.selection_start.is_some() {
                        self.native_contact_active = true;
                        self.canvas_input_handled = true;
                        self.sample_native_packet(ctx, packet, rect, scale);
                    } else {
                        // Drivers without an unambiguous tip button retain the
                        // existing window capture path; do not infer pen-up.
                        self.frame_pen_packets.push(packet);
                    }
                }
                PenInputEvent::End(_) => {
                    if self.native_contact_active {
                        self.frame_native_ends += 1;
                        self.canvas_input_handled = true;
                        self.finish_canvas_gesture(false);
                        self.canvas_gesture_interrupted = true;
                    }
                    self.native_contact_active = false;
                }
            }
        }
        if self.native_contact_active {
            self.flush_provisional();
        } else if self.frame_native_ends > 0 && self.selection_start.is_none() {
            // After the native contact's promoted release, a mouse can start
            // another stroke in this same frame. egui retains only one drag
            // response, so capture that later press through the existing path.
            let events = ctx.input(|input| input.events.clone());
            let release_index = events
                .iter()
                .enumerate()
                .filter_map(|(index, event)| {
                    matches!(
                        event,
                        egui::Event::PointerButton {
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            ..
                        }
                    )
                    .then_some(index)
                })
                .nth(self.frame_native_ends - 1);
            if let Some(index) = release_index {
                self.continue_window_contacts(ctx, &events[index + 1..], rect, scale);
            }
        }
    }

    fn sample_native_packet(
        &mut self,
        ctx: &egui::Context,
        packet: efude_input::PenPacket,
        rect: Rect,
        scale: f32,
    ) -> bool {
        let screen = Pos2::new(packet.x, packet.y);
        if !self.canvas_contains_screen_position(screen, rect, scale) {
            self.input_diagnostics.outside_canvas += 1;
            return false;
        }
        self.input_diagnostics.tablet_samples += 1;
        self.input_diagnostics.record_pressure(packet.pressure);
        self.tablet_seen = true;
        let point = self.document_position(screen, rect, scale);
        let mut sample = InkPoint::new(
            point.x,
            point.y,
            packet.pressure.clamp(0.0, 1.0),
            packet.time_ms,
        );
        sample.tilt = glam::Vec2::new(packet.tilt_x, packet.tilt_y);
        sample.rotation = packet.rotation;
        if matches!(self.tool, Tool::Line | Tool::EllipseRuler) {
            self.active.push(sample);
        } else if self.tool == Tool::PerspectiveRuler {
            self.gesture_end = Some((point.x.round() as i32, point.y.round() as i32));
        } else {
            self.push_live_sample(sample, Some(packet.received_at), ctx);
        }
        true
    }

    pub(crate) fn finish_released_canvas_gesture_before_ui(&mut self, ctx: &egui::Context) {
        if self.canvas_gesture_interrupted
            || self.paste_preview.is_some()
            || !ctx.input(|input| input.focused)
            || self.tool != self.last_tool
            || !matches!(
                self.tool,
                Tool::Brush
                    | Tool::Blur
                    | Tool::Smudge
                    | Tool::Eraser
                    | Tool::SelectionBrush
                    | Tool::QuickMask
                    | Tool::Move
                    | Tool::RectangleSelect
                    | Tool::EllipseSelect
            )
            || (self.selection_start.is_none()
                && self.stroke_builder.is_none()
                && self.active.is_empty())
        {
            return;
        }
        let events = ctx.input(|input| input.events.clone());
        let release = events
            .iter()
            .enumerate()
            .filter_map(|(index, event)| match event {
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    ..
                } => Some((index, *pos)),
                _ => None,
            })
            // Native End has already committed these contacts. Their promoted
            // window releases must not finish a later contact in this frame.
            .nth(self.frame_native_ends);
        if let (Some((release_index, pos)), Some((rect, scale))) = (release, self.canvas_screen) {
            if matches!(
                self.tool,
                Tool::Move | Tool::RectangleSelect | Tool::EllipseSelect
            ) {
                let q = self.document_position(pos, rect, scale);
                let xy = (q.x.round() as i32, q.y.round() as i32);
                self.gesture_end = Some(xy);
                if self.tool == Tool::Move {
                    self.continue_move(xy);
                } else if let Some(start) = self.selection_start {
                    if self.tool == Tool::EllipseSelect {
                        self.selection
                            .ellipse(self.doc.width, self.doc.height, start, xy);
                    } else {
                        self.selection
                            .rectangle(self.doc.width, self.doc.height, start, xy);
                    }
                }
            } else {
                self.sample_stroke_at(ctx, pos, rect, scale, true);
            }
            self.finish_canvas_gesture(false);
            self.canvas_gesture_interrupted = true;
            if self.uses_contact_strokes() && !self.canvas_input_handled {
                self.continue_window_contacts(ctx, &events[release_index + 1..], rect, scale);
            }
        }
    }

    fn continue_window_contacts(
        &mut self,
        ctx: &egui::Context,
        events: &[egui::Event],
        rect: Rect,
        scale: f32,
    ) {
        for event in events {
            match event {
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers,
                } => {
                    if !self.canvas_accepts_contact(ctx, *pos, rect, scale) {
                        break;
                    }
                    self.begin_sampled_canvas_gesture(ctx, *pos, *pos, rect, scale, *modifiers);
                    self.canvas_input_handled = true;
                    self.sample_stroke_at(ctx, *pos, rect, scale, false);
                }
                egui::Event::PointerMoved(pos) if self.selection_start.is_some() => {
                    self.sample_stroke_at(ctx, *pos, rect, scale, false);
                }
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    ..
                } if self.selection_start.is_some() => {
                    self.sample_stroke_at(ctx, *pos, rect, scale, true);
                    self.finish_canvas_gesture(false);
                    self.canvas_gesture_interrupted = true;
                }
                _ => {}
            }
        }
    }

    fn sample_stroke_at(
        &mut self,
        ctx: &egui::Context,
        pos: Pos2,
        rect: Rect,
        scale: f32,
        ending: bool,
    ) {
        let q = self.document_position(pos, rect, scale);
        let xy = (q.x.round() as i32, q.y.round() as i32);
        self.gesture_end = Some(xy);
        let local = InkPoint::new(q.x, q.y, 1.0, 0).position;
        let packets = std::mem::take(&mut self.frame_pen_packets);
        let mut used_native = false;
        for packet in packets {
            used_native |= self.sample_native_packet(ctx, packet, rect, scale);
        }
        // Once tablet packets have arrived in this stroke, a
        // frame without packets just means none were due;
        // a window sample here would inject full pressure.
        if used_native {
            self.tablet_seen = true;
        }
        // With a tablet in use, its packets can arrive a frame
        // after the press: wait briefly instead of taking the
        // window's pressure-less sample (full pressure).
        let waiting_for_tablet = !ending
            && (self.use_windows_ink || self.use_wintab)
            && self.tablet_seen
            && self
                .stroke_started_at
                .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(150));
        if !used_native && self.input_diagnostics.tablet_samples == 0 && waiting_for_tablet {
            ctx.request_repaint();
        } else if !used_native && self.input_diagnostics.tablet_samples == 0 {
            // Window samples: start where the pointer went down
            // (a slow frame can deliver the press and the first
            // moves together).
            if !self.window_samples_started {
                self.window_samples_started = true;
                if matches!(
                    self.tool,
                    Tool::Brush
                        | Tool::Blur
                        | Tool::Smudge
                        | Tool::Eraser
                        | Tool::SelectionBrush
                        | Tool::QuickMask
                ) && let Some((origin, start)) = self.stroke_window_origin
                    && origin.distance(pos) > 0.5
                {
                    self.push_live_sample(start, None, ctx);
                }
            }
            self.input_diagnostics.window_fallbacks += 1;
            let pressure = Self::pressure_at(ctx, pos).clamp(0.0, 1.0);
            self.input_diagnostics.record_pressure(pressure);
            let time_ms = ctx.input(|input| (input.time * 1000.0) as u64);
            let sample = InkPoint::new(local.x, local.y, pressure, time_ms);
            if matches!(self.tool, Tool::Line | Tool::EllipseRuler) {
                self.active.push(sample);
            } else if self.tool == Tool::PerspectiveRuler {
                self.gesture_end = Some((xy.0, xy.1));
            } else {
                self.push_live_sample(sample, None, ctx);
            }
        }
        self.flush_provisional();
    }

    /// Completes a gesture on its document before pen-up or a tab switch.
    pub(crate) fn finish_canvas_gesture(&mut self, canvas_clicked: bool) {
        self.native_contact_active = false;
        if matches!(self.tool, Tool::Balloon | Tool::Text) {
            self.balloon_drag_stop(canvas_clicked);
        }
        if self.tool == Tool::VectorEdit {
            self.vector_edit_release();
        }
        if self.tool == Tool::PanelSplit
            && let (Some(start), Some(end)) = (
                self.comic_ui.split_start.take(),
                self.comic_ui.split_end.take(),
            )
            && (end - start).length() > 4.0
        {
            self.status = self
                .text(
                    "コマの上を横切るように線を引いてください",
                    "Drag a line across a panel",
                )
                .into();
            self.split_panel(comic::to_glam(start), comic::to_glam(end));
        }
        if matches!(
            self.tool,
            Tool::Brush | Tool::Blur | Tool::Smudge | Tool::Eraser
        ) {
            self.finish_stroke()
        }
        if matches!(self.tool, Tool::SelectionBrush | Tool::QuickMask) {
            self.active.clear();
            self.stabilized_cursor = None;
            self.raster.last_dab = None;
            self.finish_selection_operation();
        }
        if matches!(
            self.tool,
            Tool::Line | Tool::EllipseRuler | Tool::PerspectiveRuler
        ) && canvas_clicked
        {
            // A click (setting a vanishing point, say) draws nothing.
            self.active.clear();
            self.history.rollback_active(&mut self.doc);
            self.rollback_vector_stroke();
            self.vector_live = None;
            self.history.commit();
        } else if matches!(
            self.tool,
            Tool::Line | Tool::EllipseRuler | Tool::PerspectiveRuler
        ) {
            let start = if self.tool == Tool::PerspectiveRuler {
                self.perspective_points
                    .get(self.perspective_selected)
                    .copied()
                    .or(self.selection_start)
            } else {
                self.selection_start
            };
            // Only the ruler's own shape is drawn, not the pointer path.
            self.active.clear();
            if let (Some((x0, y0)), Some((x1, y1))) = (start, self.gesture_end) {
                let n = 128usize;
                for i in 0..=n {
                    let t = i as f32 / n as f32;
                    let (x, y) = if matches!(self.tool, Tool::Line | Tool::PerspectiveRuler) {
                        (
                            x0 as f32 + (x1 - x0) as f32 * t,
                            y0 as f32 + (y1 - y0) as f32 * t,
                        )
                    } else {
                        let cx = (x0 + x1) as f32 / 2.;
                        let cy = (y0 + y1) as f32 / 2.;
                        let rx = (x1 - x0).abs() as f32 / 2.;
                        let ry = (y1 - y0).abs() as f32 / 2.;
                        let a = std::f32::consts::TAU * t;
                        (cx + rx * a.cos(), cy + ry * a.sin())
                    };
                    let p = InkPoint::new(x, y, 1., i as u64);
                    self.active.push(p);
                    self.dab(p);
                }
            }
            self.finish_stroke();
        }
        if matches!(self.tool, Tool::LassoSelect) {
            self.selection
                .polygon(self.doc.width, self.doc.height, &self.selection_points);
            self.selection_points.clear();
        }
        if matches!(
            self.tool,
            Tool::RectangleSelect | Tool::EllipseSelect | Tool::LassoSelect
        ) {
            self.apply_selection_symmetry();
            self.finish_selection_operation();
        }
        if matches!(self.tool, Tool::Move) {
            self.finish_vector_move();
            self.move_origin = None;
            if let Some((before_active, before)) = self.selection_before_gesture.take() {
                self.history.record_selection_change(
                    before_active,
                    before,
                    self.selection.active,
                    self.selection.mask.clone(),
                );
            }
            self.history.commit();
        }
        self.selection_start = None;
        self.pan_start = None;
        self.gesture_end = None
    }

    fn rotation_key_down(&self, input: &egui::InputState) -> bool {
        input.key_down(egui::Key::R)
            && !self
                .tool_bindings()
                .iter()
                .any(|(key, _)| *key == egui::Key::R)
    }
    fn reserves_canvas_pointer(&self, ctx: &egui::Context) -> bool {
        self.transform_session.is_some()
            || self.studio.size_drag.is_some()
            || self.studio.rotate_drag.is_some()
            || self.studio.sampled_from.is_some()
            || ctx.input(|i| self.rotation_key_down(i) || i.modifiers.alt && !i.modifiers.shift)
    }
    fn canvas_navigation(
        &mut self,
        response: &egui::Response,
        painter: &egui::Painter,
        rect: Rect,
        scale: f32,
        to_screen: &impl Fn(Vec2) -> Pos2,
    ) -> bool {
        let ctx = &response.ctx;
        let primary = egui::PointerButton::Primary;
        let (mods, r, origin, down) = ctx.input(|i| {
            (
                i.modifiers,
                self.rotation_key_down(i),
                i.pointer.press_origin(),
                i.pointer.primary_down(),
            )
        });
        let hover = ctx.pointer_hover_pos().filter(|p| {
            response.hovered()
                && self.canvas_contains_screen_position(*p, rect, scale)
                && !self.hud_bounds().contains(*p)
        });
        let pos = response.interact_pointer_pos().or(hover);
        if response.drag_started_by(primary)
            && origin.is_some_and(|p| self.hud_bounds().contains(p))
        {
            return true;
        }
        if self.transform_session.is_some() {
            return false;
        }
        if response.drag_started_by(primary)
            && let Some(start) = origin
        {
            if r {
                self.studio.rotate_drag =
                    Some(((start - rect.center()).angle(), self.view_rotation));
            } else if mods.ctrl && mods.alt && self.uses_contact_strokes() {
                self.studio.size_drag = Some((start, self.size));
            }
        }
        if let Some((angle, base)) = self.studio.rotate_drag {
            if let Some(p) = pos {
                let raw = base + ((p - rect.center()).angle() - angle).to_degrees();
                self.view_rotation = if mods.shift {
                    (raw / 15.).round() * 15.
                } else {
                    raw
                };
                painter.text(
                    p,
                    egui::Align2::LEFT_BOTTOM,
                    format!("{:.0}°", self.view_rotation),
                    egui::FontId::monospace(14.),
                    Color32::WHITE,
                );
            }
            if !down {
                self.studio.rotate_drag = None;
            }
            return true;
        }
        if let Some((start, size)) = self.studio.size_drag {
            if let Some(p) = pos {
                self.size = (size * ((p.x - start.x) / 80.).exp()).clamp(1., MAX_BRUSH_SIZE);
                self.brushes[self.selected_brush].size = self.size;
            }
            let radius = (self.size * scale * 0.5).max(1.);
            painter.circle_stroke(start, radius, Stroke::new(3., Color32::BLACK));
            painter.circle_stroke(start, radius, Stroke::new(1., Color32::WHITE));
            painter.text(
                start + Vec2::new(8., 8.),
                egui::Align2::LEFT_TOP,
                format!("{:.1} px", self.size),
                egui::FontId::monospace(13.),
                Color32::WHITE,
            );
            if !down {
                self.studio.size_drag = None;
            }
            return true;
        }
        if mods.alt
            && !mods.ctrl
            && !mods.command
            && !mods.shift
            && self.studio.drag.is_none()
            && self.selection_start.is_none()
            && matches!(
                self.tool,
                Tool::Brush | Tool::Eraser | Tool::Fill | Tool::Gradient | Tool::Shape
            )
        {
            if let Some(p) = hover.or_else(|| response.dragged_by(primary).then_some(pos).flatten())
                && let Some((x, y)) = self.pixel_at_pointer(p, rect, scale)
                && let Some(sample) = self.sample_eyedropper(x as i32, y as i32)
            {
                let before = *self.studio.sampled_from.get_or_insert(self.color);
                for (half, color) in [(0, before), (1, sample)] {
                    let path = (0..=32)
                        .map(|i| {
                            p + Vec2::angled((half as f32 + i as f32 / 32.) * std::f32::consts::PI)
                                * 19.
                        })
                        .collect();
                    painter.add(egui::Shape::line(
                        path,
                        Stroke::new(6., color_panel::swatch_color(color)),
                    ));
                }
                if response.dragged_by(primary)
                    || response.drag_started_by(primary)
                    || response.drag_stopped_by(primary)
                {
                    self.color = sample;
                    self.transparent_color = false;
                }
            }
            return true;
        }
        self.studio.sampled_from = None;
        if let Some(p) = hover
            && self.uses_contact_strokes()
        {
            let brush = &self.brushes[self.selected_brush];
            let aspect = brush.tip_aspect.clamp(0.1, 10.);
            let radius = (self.size * scale * 0.5).max(1.5) / scale;
            let rotate = egui::emath::Rot2::from_angle(brush.tip_rotation.to_radians());
            let center = self.document_position_unsnapped(p, rect, scale);
            let points: Vec<_> = (0..48)
                .map(|i| {
                    to_screen(
                        center
                            + rotate
                                * (Vec2::angled(i as f32 * std::f32::consts::TAU / 48.)
                                    * Vec2::new(aspect, 1. / aspect)
                                    * radius),
                    )
                })
                .collect();
            painter.add(egui::Shape::closed_line(
                points.clone(),
                Stroke::new(3., Color32::BLACK),
            ));
            painter.add(egui::Shape::closed_line(
                points,
                Stroke::new(1., Color32::WHITE),
            ));
            for v in [Vec2::new(2., 0.), Vec2::new(0., 2.)] {
                painter.line_segment([p - v, p + v], Stroke::new(1., Color32::WHITE));
            }
        }
        false
    }

    /// Both panes display the same upright, mipmapped composite. Whichever
    /// pane is drawn first must refresh it, including on same-size tab swaps.
    pub(super) fn gpu_canvas_texture(&mut self) -> Option<egui::TextureId> {
        if self.gpu_canvas_disabled || self.gpu_dab_pipeline.is_none() {
            return None;
        }
        let (width, height) = (self.doc.width, self.doc.height);
        let needs_surface = self
            .gpu_canvas_surface
            .as_ref()
            .is_none_or(|surface| surface.width != width || surface.height != height);
        if needs_surface
            && let Some(state) = &self.gpu_render_state
            && state.adapter.get_info().backend == wgpu::Backend::Dx12
        {
            if let Some(old) = self.gpu_canvas_surface.take() {
                state.renderer.write().free_texture(&old.texture_id);
            }
            // A single pixel cannot have a second mip. Use the CPU preview
            // for this document without disabling GPU display for the next.
            if width.max(height) == 1 {
                return None;
            }
            match GpuCanvasSurface::new_dx12(state, width, height) {
                Ok(surface) => self.gpu_canvas_surface = Some(surface),
                Err(error) => {
                    eprintln!("efude: DX12 canvas surface: {error}");
                    self.disable_gpu_canvas();
                    self.canvas_texture_dirty = true;
                    return None;
                }
            }
        }
        let full_refresh = self.canvas_texture_dirty || needs_surface;
        if (full_refresh || !self.dirty_canvas_tiles.is_empty())
            && !self.update_gpu_canvas_surface(full_refresh)
        {
            return None;
        }
        self.gpu_canvas_surface
            .as_ref()
            .map(|surface| surface.texture_id)
    }

    /// Draws the canvas into `ui` and handles pointer input on it.
    pub(crate) fn canvas_view(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.painter().rect_filled(
            ui.available_rect_before_wrap(),
            0.0,
            layout::CANVAS_BACKGROUND,
        );
        let available = ui.available_size();
        let (response, painter) = ui.allocate_painter(available, egui::Sense::drag());
        // 100% is one document pixel per physical screen pixel.
        let pixels_per_point = ctx.pixels_per_point();
        let (fit, mut scale) = display::view_scale(
            available,
            (self.doc.width, self.doc.height),
            self.zoom,
            pixels_per_point,
        );
        let ca = self.view_rotation.to_radians().cos();
        let sa = self.view_rotation.to_radians().sin();
        let document_center = Vec2::new(self.doc.width as f32 / 2.0, self.doc.height as f32 / 2.0);
        let (flip_x, flip_y) = (self.flip_x, self.flip_y);
        // Document vector -> screen direction (flip, then rotate).
        let to_view = move |mut v: Vec2| {
            if flip_x {
                v.x = -v.x;
            }
            if flip_y {
                v.y = -v.y;
            }
            Vec2::new(v.x * ca - v.y * sa, v.x * sa + v.y * ca)
        };
        // The navigator centre sits at the middle of the view, whatever the
        // rotation.
        self.canvas_viewport = (response.rect, fit, pixels_per_point);
        self.canvas_input_layer = Some(response.layer_id);
        let upright = self.view_rotation.rem_euclid(360.0) == 0.0;
        let raw_canvas_rect = |scale: f32, navigator_center: Vec2| {
            Rect::from_center_size(
                response.rect.center() + to_view(document_center - navigator_center) * scale,
                Vec2::new(self.doc.width as f32, self.doc.height as f32) * scale,
            )
        };
        let canvas_rect = |scale: f32, navigator_center: Vec2| {
            let rect = raw_canvas_rect(scale, navigator_center);
            // Align enlarged pixels to the physical grid. Below one
            // physical pixel, rounding the origin moves a stationary
            // wheel anchor by many document pixels.
            if upright && scale * pixels_per_point >= 1.0 {
                display::snap_to_pixels(rect, pixels_per_point)
            } else {
                rect
            }
        };
        let mut rect = canvas_rect(scale, self.navigator_center);
        if response.hovered() {
            let scroll = ctx.input(|input| input.smooth_scroll_delta.y);
            if scroll.abs() > 0.01
                && let Some(pointer) = ctx.input(|input| input.pointer.hover_pos())
            {
                // Keep the document point under the pointer in place.
                // Measured without the pixel-grid snap so repeated steps
                // do not accumulate its sub-pixel offset.
                let anchor = self.document_position_unsnapped(
                    pointer,
                    raw_canvas_rect(scale, self.navigator_center),
                    scale,
                );
                self.zoom = (self.zoom * (scroll * 0.002).exp()).clamp(0.01, 64.0);
                scale = fit * self.zoom;
                self.navigator_center =
                    anchor - self.screen_delta_to_document(pointer - response.rect.center(), scale);
                rect = canvas_rect(scale, self.navigator_center);
            }
        }
        // The canvas senses drags only (so a stroke starts the moment the
        // pen touches down); a click is a drag that ended without moving.
        let canvas_clicked = response.drag_stopped_by(egui::PointerButton::Primary)
            && ctx.input(|input| input.pointer.primary_clicked());
        // Middle-button drag pans the view with any tool.
        if response.dragged_by(egui::PointerButton::Middle) {
            self.navigator_center -= self.screen_delta_to_document(response.drag_delta(), scale);
        }
        // Screen pixels per document pixel, for speed dynamics.
        self.view_scale = scale;
        self.canvas_screen = Some((rect, scale));
        let to_screen =
            |position: Vec2| rect.center() + to_view(position - document_center) * scale;
        let stride = (1.5 / scale.max(0.05)).ceil().clamp(2.0, 64.0) as usize;
        let visible_radius_x = (ca.abs() * available.x + sa.abs() * available.y) * 0.5 / scale;
        let visible_radius_y = (sa.abs() * available.x + ca.abs() * available.y) * 0.5 / scale;
        let visible_x = ((self.navigator_center.x - visible_radius_x)
            .floor()
            .max(0.0) as usize)
            ..((self.navigator_center.x + visible_radius_x)
                .ceil()
                .min(self.doc.width as f32) as usize);
        let visible_y = ((self.navigator_center.y - visible_radius_y)
            .floor()
            .max(0.0) as usize)
            ..((self.navigator_center.y + visible_radius_y)
                .ceil()
                .min(self.doc.height as f32) as usize);
        self.absorb_history_tile_changes();
        // The composite is always stored upright; rotation and flips are
        // applied when it is drawn (see `canvas_quad`).
        let viewport_texture = self.needs_viewport_texture(ctx);
        let visible_region = if viewport_texture {
            self.preview_region(
                rect,
                painter.clip_rect(),
                scale,
                ctx.pixels_per_point(),
                self.max_texture_side(ctx),
            )
        } else {
            None
        };
        if self.canvas_region != visible_region {
            self.canvas_texture_dirty = true;
        }
        self.canvas_region = visible_region;
        let gpu_texture = if viewport_texture {
            None
        } else {
            self.gpu_canvas_texture()
        };
        if viewport_texture {
            if let Some(region) = visible_region
                && (self.canvas_texture_dirty
                    || !self.dirty_canvas_tiles.is_empty()
                    || self.canvas_texture.is_none())
            {
                let image = self.display_region(region);
                if let Some(texture) = &mut self.canvas_texture {
                    texture.set(image, display::CANVAS_TEXTURE);
                } else {
                    self.canvas_texture =
                        Some(ctx.load_texture("canvas-viewport", image, display::CANVAS_TEXTURE));
                }
                self.canvas_texture_dirty = false;
                self.dirty_canvas_tiles.clear();
            }
        } else if gpu_texture.is_none()
            && (self.canvas_texture_dirty || self.canvas_texture.is_none())
        {
            let pixels = efude_canvas::composite_display(&self.doc, self.display_checker());
            let image = egui::ColorImage::from_rgba_unmultiplied(
                [self.doc.width as usize, self.doc.height as usize],
                &pixels,
            );
            self.cpu_mips.update_block(
                &pixels,
                self.doc.width,
                self.doc.height,
                0,
                0,
                (self.doc.width, self.doc.height),
            );
            if let Some(tex) = &mut self.canvas_texture {
                tex.set(image, display::CANVAS_TEXTURE);
            } else {
                self.canvas_texture =
                    Some(ctx.load_texture("canvas", image, display::CANVAS_TEXTURE));
            }
            self.dirty_canvas_tiles.clear();
            self.canvas_texture_dirty = false;
        } else if gpu_texture.is_none() && !self.dirty_canvas_tiles.is_empty() {
            let mut tiles = self.dirty_canvas_tiles.drain().collect::<Vec<_>>();
            tiles.sort_unstable();
            let updates = tiles
                .into_iter()
                .filter_map(|(tile_x, tile_y)| {
                    efude_canvas::composite_tile_display(
                        &self.doc,
                        tile_x,
                        tile_y,
                        self.display_checker(),
                    )
                    .map(|(tile_width, tile_height, pixels)| {
                        (tile_x, tile_y, tile_width, tile_height, pixels)
                    })
                })
                .collect::<Vec<_>>();
            for (tile_x, tile_y, tile_width, tile_height, pixels) in &updates {
                self.cpu_mips.update_block(
                    pixels,
                    *tile_width,
                    *tile_height,
                    tile_x * efude_canvas::TILE_SIZE,
                    tile_y * efude_canvas::TILE_SIZE,
                    (self.doc.width, self.doc.height),
                );
            }
            if let Some(texture) = &mut self.canvas_texture {
                for (tile_x, tile_y, tile_width, tile_height, pixels) in updates {
                    let image = egui::ColorImage::from_rgba_unmultiplied(
                        [tile_width as usize, tile_height as usize],
                        &pixels,
                    );
                    texture.set_partial(
                        [
                            (tile_x * efude_canvas::TILE_SIZE) as usize,
                            (tile_y * efude_canvas::TILE_SIZE) as usize,
                        ],
                        image,
                        display::CANVAS_TEXTURE,
                    );
                }
            }
        }
        // Paper and picture as a quad through the view transform, so
        // rotation and flips turn the whole canvas.
        let (doc_w, doc_h) = (self.doc.width as f32, self.doc.height as f32);
        let corners = [
            to_screen(Vec2::ZERO),
            to_screen(Vec2::new(doc_w, 0.0)),
            to_screen(Vec2::new(doc_w, doc_h)),
            to_screen(Vec2::new(0.0, doc_h)),
        ];
        painter.add(canvas_quad(
            egui::TextureId::default(),
            corners,
            Color32::WHITE,
        ));
        let reduced = if gpu_texture.is_some() || viewport_texture {
            None
        } else {
            self.cpu_mips.texture_for(ctx, scale * pixels_per_point)
        };
        let picture = gpu_texture
            .or(reduced)
            .or_else(|| self.canvas_texture.as_ref().map(|t| t.id()));
        if let Some(texture) = picture {
            if let Some(region) = visible_region {
                let r = region.rect;
                let corners = [
                    r.left_top(),
                    r.right_top(),
                    r.right_bottom(),
                    r.left_bottom(),
                ]
                .map(|p| to_screen(p.to_vec2()));
                painter.add(canvas_quad(texture, corners, Color32::WHITE));
            } else if !viewport_texture {
                painter.add(canvas_quad(texture, corners, Color32::WHITE));
            }
        }
        if let Some((paste_w, paste_h, _, position)) = &self.paste_preview
            && let Some(texture) = &self.paste_texture
        {
            let (w, h) = (*paste_w as f32, *paste_h as f32);
            let paste_corners = [
                to_screen(*position),
                to_screen(*position + Vec2::new(w, 0.0)),
                to_screen(*position + Vec2::new(w, h)),
                to_screen(*position + Vec2::new(0.0, h)),
            ];
            painter.add(canvas_quad(texture.id(), paste_corners, Color32::WHITE));
            painter.add(egui::Shape::closed_line(
                paste_corners.to_vec(),
                Stroke::new(1.5, Color32::YELLOW),
            ));
            ui.painter().text(
                response.rect.left_top() + Vec2::splat(12.0),
                egui::Align2::LEFT_TOP,
                self.text(
                    "貼り付け位置をドラッグし、クリックで確定 / Escで取消",
                    "Drag to position, click to place / Esc to cancel",
                ),
                egui::FontId::proportional(14.0),
                Color32::YELLOW,
            );
        }
        if let Some(reference) = &self.reference_image {
            let max_side = (available.x.min(available.y) * 0.28).clamp(96.0, 240.0);
            let aspect = self.reference_size.x / self.reference_size.y.max(1.0);
            let base = if aspect >= 1.0 {
                Vec2::new(max_side, max_side / aspect)
            } else {
                Vec2::new(max_side * aspect, max_side)
            };
            let size = (base * self.reference_zoom).min(available * 0.8);
            let default_position = Pos2::new(
                response.rect.right() - size.x - 18.0,
                response.rect.top() + 18.0,
            );
            let position = *self.reference_position.get_or_insert(default_position);
            let reference_rect = Rect::from_min_size(position, size);
            painter.rect_filled(reference_rect.expand(4.0), 3.0, Color32::from_gray(35));
            painter.image(
                reference.id(),
                reference_rect,
                egui::Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::from_white_alpha((self.reference_opacity * 255.0) as u8),
            );
            painter.rect_stroke(
                reference_rect,
                2.0,
                Stroke::new(1.0, Color32::from_gray(210)),
                egui::StrokeKind::Inside,
            );
            let move_response = ui.interact(
                reference_rect,
                egui::Id::new("reference-image-drag"),
                egui::Sense::drag(),
            );
            if move_response.dragged() {
                self.reference_position = Some(position + move_response.drag_delta());
            }
        }
        if matches!(
            self.tool,
            Tool::Brush
                | Tool::Blur
                | Tool::Smudge
                | Tool::Eraser
                | Tool::SelectionBrush
                | Tool::QuickMask
        ) && !self.active.is_empty()
            && self.drawing_display.stabilizer_guide
            && let Some(stabilized) = self.stabilized_cursor
        {
            let latest = self.active.last().unwrap().position;
            let raw = to_screen(Vec2::new(latest.x, latest.y));
            let filtered = to_screen(stabilized);
            if raw.distance(filtered) > 2.0 {
                let guide = Stroke::new(1.5, Color32::from_rgb(40, 225, 240));
                painter.line_segment([raw, filtered], guide);
                painter.circle_filled(filtered, 3.0, Color32::from_rgb(40, 225, 240));
                painter.circle_stroke(raw, 5.0, guide);
            }
        }
        if matches!(
            self.tool,
            Tool::Brush
                | Tool::Blur
                | Tool::Smudge
                | Tool::Eraser
                | Tool::SelectionBrush
                | Tool::QuickMask
        ) && !self.active.is_empty()
            && let (Some(latest), Some(predicted)) =
                (self.active.last(), self.preview_cursor_estimate)
        {
            let from = to_screen(Vec2::new(latest.position.x, latest.position.y));
            let position = Vec2::new(predicted.position.x, predicted.position.y);
            let to = to_screen(position);
            let tint = match self.tool {
                Tool::Eraser => Color32::from_gray(230),
                Tool::SelectionBrush => Color32::from_rgb(60, 160, 255),
                Tool::QuickMask => Color32::from_rgb(250, 80, 90),
                _ => color_panel::swatch_color(self.color),
            };
            painter.line_segment(
                [from, to],
                Stroke::new(
                    1.5,
                    Color32::from_rgba_unmultiplied(tint.r(), tint.g(), tint.b(), 110),
                ),
            );
            let radius = (self.size * predicted.pressure * scale * 0.5).clamp(1.0, 96.0);
            painter.circle_filled(
                to,
                radius,
                Color32::from_rgba_unmultiplied(tint.r(), tint.g(), tint.b(), 45),
            );
            painter.circle_stroke(
                to,
                radius,
                Stroke::new(
                    1.0,
                    Color32::from_rgba_unmultiplied(tint.r(), tint.g(), tint.b(), 190),
                ),
            );
        }
        if self.symmetry_x || self.symmetry_y || self.symmetry_count > 1 {
            let center = to_screen(self.symmetry_center);
            let edge = self.doc.width.max(self.doc.height) as f32 * 1.5;
            let guide = Stroke::new(1.0, Color32::from_rgba_unmultiplied(55, 210, 230, 180));
            if self.symmetry_x {
                let a = to_screen(self.symmetry_center + Vec2::new(0.0, -edge));
                let b = to_screen(self.symmetry_center + Vec2::new(0.0, edge));
                painter.line_segment([a, b], guide);
            }
            if self.symmetry_y {
                let a = to_screen(self.symmetry_center + Vec2::new(-edge, 0.0));
                let b = to_screen(self.symmetry_center + Vec2::new(edge, 0.0));
                painter.line_segment([a, b], guide);
            }
            if self.symmetry_count > 1 {
                for i in 0..self.symmetry_count.min(32) {
                    let angle = std::f32::consts::TAU * i as f32 / self.symmetry_count as f32;
                    let direction = Vec2::new(angle.cos(), angle.sin());
                    painter.line_segment(
                        [center, to_screen(self.symmetry_center + direction * edge)],
                        guide,
                    );
                }
            }
            painter.circle_stroke(
                center,
                5.0,
                Stroke::new(1.5, Color32::from_rgb(55, 210, 230)),
            );
        }
        if self.tool == Tool::PerspectiveRuler {
            for (index, &(x, y)) in self.perspective_points.iter().enumerate() {
                let point = to_screen(Vec2::new(x as f32, y as f32));
                let selected = index == self.perspective_selected;
                let color = if selected {
                    Color32::from_rgb(255, 190, 65)
                } else {
                    Color32::from_rgb(80, 210, 235)
                };
                let stroke = Stroke::new(if selected { 2.0 } else { 1.25 }, color);
                painter.line_segment(
                    [point - Vec2::new(9.0, 0.0), point + Vec2::new(9.0, 0.0)],
                    stroke,
                );
                painter.line_segment(
                    [point - Vec2::new(0.0, 9.0), point + Vec2::new(0.0, 9.0)],
                    stroke,
                );
                painter.circle_filled(point, if selected { 4.0 } else { 3.0 }, color);
                painter.text(
                    point + Vec2::new(8.0, -10.0),
                    egui::Align2::LEFT_BOTTOM,
                    (index + 1).to_string(),
                    egui::FontId::proportional(12.0),
                    color,
                );
            }
        }
        if let Some(end) = self.gesture_end {
            let start = if self.tool == Tool::PerspectiveRuler {
                self.perspective_points
                    .get(self.perspective_selected)
                    .copied()
                    .or(self.selection_start)
            } else {
                self.selection_start
            };
            if let Some((x0, y0)) = start
                && matches!(
                    self.tool,
                    Tool::Line | Tool::EllipseRuler | Tool::PerspectiveRuler
                )
            {
                let preview = Stroke::new(1.5, Color32::from_rgba_unmultiplied(255, 220, 130, 210));
                let point_at = |t: f32| {
                    if self.tool == Tool::EllipseRuler {
                        let cx = (x0 + end.0) as f32 * 0.5;
                        let cy = (y0 + end.1) as f32 * 0.5;
                        let rx = (end.0 - x0).abs() as f32 * 0.5;
                        let ry = (end.1 - y0).abs() as f32 * 0.5;
                        let angle = std::f32::consts::TAU * t;
                        Vec2::new(cx + rx * angle.cos(), cy + ry * angle.sin())
                    } else {
                        Vec2::new(
                            x0 as f32 + (end.0 - x0) as f32 * t,
                            y0 as f32 + (end.1 - y0) as f32 * t,
                        )
                    }
                };
                let segments = if self.tool == Tool::EllipseRuler {
                    64
                } else {
                    1
                };
                let mut previous = to_screen(point_at(0.0));
                for step in 1..=segments {
                    let next = to_screen(point_at(step as f32 / segments as f32));
                    painter.line_segment([previous, next], preview);
                    previous = next;
                }
            }
        }
        if self.tool == Tool::BezierRuler && !self.bezier_points.is_empty() {
            let screen_points: Vec<_> = self
                .bezier_points
                .iter()
                .map(|point| to_screen(*point))
                .collect();
            for (index, point) in screen_points.iter().enumerate() {
                painter.circle_filled(*point, 4.0, Color32::from_rgb(255, 188, 60));
                if index > 0 {
                    painter.line_segment(
                        [screen_points[index - 1], *point],
                        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 188, 60, 150)),
                    );
                }
            }
            if screen_points.len() == 4 {
                let mut previous = screen_points[0];
                for step in 1..=64 {
                    let t = step as f32 / 64.0;
                    let u = 1.0 - t;
                    let next = screen_points[0].to_vec2() * (u * u * u)
                        + screen_points[1].to_vec2() * (3.0 * u * u * t)
                        + screen_points[2].to_vec2() * (3.0 * u * t * t)
                        + screen_points[3].to_vec2() * (t * t * t);
                    let next = Pos2::new(next.x, next.y);
                    painter.line_segment(
                        [previous, next],
                        Stroke::new(1.5, Color32::from_rgb(255, 220, 130)),
                    );
                    previous = next;
                }
            }
        }
        if self.tool == Tool::QuickMask && self.selection.active {
            for y in visible_y.clone().step_by(stride) {
                for x in visible_x.clone().step_by(stride) {
                    let selected = self.selection.mask[y * self.doc.width as usize + x];
                    let alpha = ((255 - selected) as f32 * 0.30).round() as u8;
                    if alpha > 0 {
                        let center = to_screen(Vec2::new(x as f32, y as f32));
                        painter.rect_filled(
                            Rect::from_center_size(
                                center,
                                Vec2::splat((stride as f32 * scale).max(1.0)),
                            ),
                            0.0,
                            Color32::from_rgba_unmultiplied(220, 30, 45, alpha),
                        );
                    }
                }
            }
        }
        let canvas_border = Stroke::new(1.0, Color32::from_gray(170));
        let corners = [
            to_screen(Vec2::ZERO),
            to_screen(Vec2::new(self.doc.width as f32, 0.0)),
            to_screen(Vec2::new(self.doc.width as f32, self.doc.height as f32)),
            to_screen(Vec2::new(0.0, self.doc.height as f32)),
        ];
        for index in 0..4 {
            painter.line_segment([corners[index], corners[(index + 1) % 4]], canvas_border);
        }
        if self.show_grid {
            let spacing = self.grid_size.max(1) as usize;
            let first_x = visible_x.start.div_ceil(spacing) * spacing;
            for x in (first_x..visible_x.end).step_by(spacing) {
                painter.line_segment(
                    [
                        to_screen(Vec2::new(x as f32, 0.0)),
                        to_screen(Vec2::new(x as f32, self.doc.height as f32)),
                    ],
                    Stroke::new(0.5, Color32::from_rgba_unmultiplied(40, 80, 120, 90)),
                );
            }
            let first_y = visible_y.start.div_ceil(spacing) * spacing;
            for y in (first_y..visible_y.end).step_by(spacing) {
                painter.line_segment(
                    [
                        to_screen(Vec2::new(0.0, y as f32)),
                        to_screen(Vec2::new(self.doc.width as f32, y as f32)),
                    ],
                    Stroke::new(0.5, Color32::from_rgba_unmultiplied(40, 80, 120, 90)),
                );
            }
        }
        if self.selection.active {
            // Marching ants: the outline in black and white dashes that
            // crawl, visible on any colour.
            let step = (1.0 / scale.max(0.02)).ceil().clamp(1.0, 64.0) as usize;
            let runs = self.outline_runs(ctx, (visible_x, visible_y), step);
            let phase = if self.drawing_display.animate_selection {
                ctx.request_repaint_after(std::time::Duration::from_millis(120));
                (ctx.input(|input| input.time) as f32 * 12.0) % 8.0
            } else {
                0.
            };
            let white = Stroke::new(1.0, Color32::WHITE);
            let black = Stroke::new(1.0, Color32::from_gray(10));
            let mut shapes = Vec::with_capacity(runs.len() * 3);
            for &(a, b) in runs.iter() {
                let path = [to_screen(a), to_screen(b)];
                shapes.push(egui::Shape::line_segment(path, white));
                let along = (a.x + a.y) * scale;
                shapes.extend(egui::Shape::dashed_line_with_offset(
                    &path,
                    black,
                    &[4.0],
                    &[4.0],
                    (along + phase).rem_euclid(8.0),
                ));
            }
            painter.extend(shapes);
        } else {
            ctx.data_mut(|d| d.remove::<CachedOutline>(outline_cache_id()));
        }
        self.paint_comic_overlay(&painter, &to_screen);
        self.paint_finishing_check(&painter, &to_screen);
        self.paint_balloon_overlay(&painter, &to_screen);
        self.paint_vector_overlay(&painter, &to_screen);
        if self.tool == Tool::PolygonSelect {
            let mut path: Vec<_> = self
                .selection_points
                .iter()
                .map(|&(x, y)| to_screen(Vec2::new(x as f32, y as f32)))
                .collect();
            if !path.is_empty()
                && response.hovered()
                && let Some(pos) = ctx.pointer_hover_pos()
            {
                path.push(pos);
            }
            if path.len() > 1 {
                painter.add(egui::Shape::line(path, Stroke::new(1.5, Color32::WHITE)));
            }
        }
        if !ctx.input(|input| input.focused) {
            self.studio.size_drag = None;
            self.studio.rotate_drag = None;
            self.studio.sampled_from = None;
            return;
        }
        if self.canvas_input_handled {
            return;
        }
        // A held pointer belongs to the document where it went down.
        // Consume its release too; only a new press may edit this document.
        if self.canvas_gesture_interrupted
            && !response.drag_started_by(egui::PointerButton::Primary)
        {
            self.canvas_gesture_interrupted = ctx.input(|input| input.pointer.primary_down());
            return;
        }
        self.canvas_gesture_interrupted = false;
        if self.paste_preview.is_none()
            && (self.canvas_navigation(&response, &painter, rect, scale, &to_screen)
                || self.geometry_canvas(&response, &painter, rect, scale, &to_screen))
        {
            return;
        }
        if response.drag_started_by(egui::PointerButton::Primary)
            && self.paste_preview.is_none()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let q = self.document_position(pos, rect, scale);
            let xy = (q.x.round() as i32, q.y.round() as i32);
            self.selection_start = Some(xy);
            if matches!(
                self.tool,
                Tool::RectangleSelect | Tool::EllipseSelect | Tool::LassoSelect
            ) {
                self.begin_selection_operation(ctx.input(|input| input.modifiers));
            }
            match self.tool {
                Tool::Pan => self.pan_start = Some(self.navigator_center),
                Tool::PanelSplit => {
                    self.comic_ui.split_start = Some(q);
                    self.comic_ui.split_end = Some(q);
                }
                Tool::VectorEdit => {
                    let q = self.document_position_unsnapped(pos, rect, scale);
                    self.vector_edit_press(q, scale);
                }
                Tool::Balloon | Tool::Text => {
                    let q = self.document_position_unsnapped(pos, rect, scale);
                    let modifiers = ctx.input(|input| input.modifiers);
                    self.balloon_drag_start(q, scale, modifiers);
                }
                Tool::Brush
                | Tool::Blur
                | Tool::Smudge
                | Tool::Eraser
                | Tool::Line
                | Tool::EllipseRuler
                | Tool::PerspectiveRuler
                | Tool::SelectionBrush
                | Tool::QuickMask => {
                    let (origin, modifiers) = ctx.input(|input| {
                        (input.pointer.press_origin().unwrap_or(pos), input.modifiers)
                    });
                    self.begin_sampled_canvas_gesture(ctx, pos, origin, rect, scale, modifiers);
                }
                Tool::Move => {
                    self.history.begin();
                    self.selection_before_gesture =
                        Some((self.selection.active, self.selection.mask.clone()));
                    self.begin_move(xy);
                }
                Tool::Fill | Tool::Eyedropper => {
                    if let Some((x, y)) = self.pixel_at_pointer(pos, rect, scale) {
                        if self.tool == Tool::Fill {
                            self.fill_at(x, y);
                        } else if let Some(sample) = self.sample_eyedropper(x as i32, y as i32) {
                            self.color = sample;
                            self.transparent_color = false;
                        }
                    }
                }
                Tool::LassoSelect => {
                    self.selection_points.clear();
                    self.selection_points.push(xy);
                }
                _ => {}
            }
        }
        // The release frame counts too, so the last stretch of a stroke
        // drawn in that frame is not lost.
        if (response.dragged_by(egui::PointerButton::Primary)
            || response.drag_started_by(egui::PointerButton::Primary)
            || response.drag_stopped_by(egui::PointerButton::Primary))
            && self.paste_preview.is_none()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let q = self.document_position(pos, rect, scale);
            let xy = (q.x.round() as i32, q.y.round() as i32);
            self.gesture_end = Some(xy);
            match self.tool {
                Tool::Brush
                | Tool::Blur
                | Tool::Smudge
                | Tool::Eraser
                | Tool::SelectionBrush
                | Tool::QuickMask
                | Tool::Line
                | Tool::EllipseRuler
                | Tool::PerspectiveRuler => {
                    self.sample_stroke_at(
                        ctx,
                        pos,
                        rect,
                        scale,
                        response.drag_stopped_by(egui::PointerButton::Primary),
                    );
                }
                Tool::RectangleSelect => {
                    if let Some(a) = self.selection_start {
                        self.selection
                            .rectangle(self.doc.width, self.doc.height, a, xy);
                    }
                }
                Tool::EllipseSelect => {
                    if let Some(a) = self.selection_start {
                        self.selection
                            .ellipse(self.doc.width, self.doc.height, a, xy);
                    }
                }
                Tool::LassoSelect
                    if self
                        .selection_points
                        .last()
                        .is_none_or(|p| (p.0 - xy.0).abs() + (p.1 - xy.1).abs() > 3) =>
                {
                    self.selection_points.push(xy);
                }
                Tool::Move => self.continue_move(xy),
                Tool::VectorEdit if !response.drag_started_by(egui::PointerButton::Primary) => {
                    let q = self.document_position_unsnapped(pos, rect, scale);
                    self.vector_edit_drag(q);
                }
                Tool::Balloon | Tool::Text => {
                    let q = self.document_position_unsnapped(pos, rect, scale);
                    self.balloon_drag(q);
                }
                Tool::PanelSplit => {
                    if let Some(start) = self.comic_ui.split_start {
                        let shift = ctx.input(|input| input.modifiers.shift);
                        self.comic_ui.split_end = Some(comic::snap_split(start, q, shift));
                    }
                }
                Tool::Pan => {
                    if let Some(center) = self.pan_start {
                        // Measured from where the drag began, so the
                        // view follows the pointer exactly, on or off
                        // the picture.
                        if let Some(origin) = ctx.input(|input| input.pointer.press_origin()) {
                            self.navigator_center =
                                center - self.screen_delta_to_document(pos - origin, scale);
                        }
                    }
                }
                _ => {}
            }
        }
        if response.drag_stopped_by(egui::PointerButton::Primary) && self.paste_preview.is_none() {
            self.finish_canvas_gesture(canvas_clicked);
        }
        if response.dragged_by(egui::PointerButton::Primary)
            && let (Some(pointer), Some((paste_w, paste_h, _, _))) =
                (response.interact_pointer_pos(), self.paste_preview.as_ref())
        {
            let next_position = self.canvas_position(pointer, rect, scale)
                - Vec2::new(*paste_w as f32 / 2.0, *paste_h as f32 / 2.0);
            if let Some((_, _, _, position)) = &mut self.paste_preview {
                *position = next_position;
            }
        }
        if canvas_clicked && self.paste_preview.is_some() {
            self.commit_paste_preview();
            self.canvas_texture_dirty = true;
        } else if canvas_clicked
            && self.paste_preview.is_none()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let q = self.canvas_position(pos, rect, scale);
            if self.tool == Tool::BezierRuler {
                self.bezier_points.push(q);
                if self.bezier_points.len() == 4 {
                    let points = [
                        self.bezier_points[0],
                        self.bezier_points[1],
                        self.bezier_points[2],
                        self.bezier_points[3],
                    ];
                    self.bezier_points.clear();
                    self.draw_bezier_ruler(points);
                }
            } else if self.tool == Tool::PerspectiveRuler && self.setting_vanishing_point {
                if self.perspective_points.len() < 3 {
                    self.perspective_points
                        .push((q.x.round() as i32, q.y.round() as i32));
                }
                self.setting_vanishing_point = false;
                self.status = format!(
                    "透視点を設定しました（{}点）",
                    self.perspective_points.len()
                );
            } else if self.tool == Tool::PolygonSelect {
                let point = (q.x.round() as i32, q.y.round() as i32);
                if self.selection_points.is_empty() {
                    self.begin_selection_operation(ctx.input(|input| input.modifiers));
                }
                if self.selection_points.last().copied() != Some(point) {
                    self.selection_points.push(point);
                }
            } else if matches!(self.tool, Tool::MagicWand | Tool::ColorRange)
                && let Some((x, y)) = self.pixel_at_pointer(pos, rect, scale)
            {
                self.begin_selection_operation(ctx.input(|input| input.modifiers));
                let pixels = self.selection_reference_pixels();
                if self.tool == Tool::MagicWand {
                    self.selection.contiguous_color_pixels(
                        &pixels,
                        self.doc.width,
                        self.doc.height,
                        x,
                        y,
                        self.selection_tolerance,
                    );
                } else {
                    let index = ((y * self.doc.width + x) * 4) as usize;
                    let color = pixels
                        .get(index..index + 4)
                        .and_then(|rgba| rgba.try_into().ok())
                        .unwrap_or([0; 4]);
                    self.selection.color_range_pixels(
                        &pixels,
                        self.doc.width,
                        self.doc.height,
                        color,
                        self.selection_tolerance,
                    );
                }
                self.apply_selection_symmetry();
                self.finish_selection_operation();
            }
        }
        if response.hovered() {
            ctx.set_cursor_icon(egui::CursorIcon::Crosshair)
        }
    }
}

/// A textured quad from document corners (top-left, top-right,
/// bottom-right, bottom-left) already mapped to the screen. The default
/// texture id gives a plain fill.
pub(super) fn canvas_quad(
    texture: egui::TextureId,
    corners: [Pos2; 4],
    tint: Color32,
) -> egui::Shape {
    let mut mesh = egui::Mesh::with_texture(texture);
    let uvs = [
        Pos2::new(0.0, 0.0),
        Pos2::new(1.0, 0.0),
        Pos2::new(1.0, 1.0),
        Pos2::new(0.0, 1.0),
    ];
    for (corner, uv) in corners.into_iter().zip(uvs) {
        mesh.vertices.push(egui::epaint::Vertex {
            pos: corner,
            uv: if texture == egui::TextureId::default() {
                egui::epaint::WHITE_UV
            } else {
                uv
            },
            color: tint,
        });
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    egui::Shape::mesh(mesh)
}

/// Outline of the selected area on a grid of `step` pixels within the
/// visible range, as straight runs (document coordinates).
pub(crate) fn selection_outline(
    mask: &[u8],
    (width, height): (usize, usize),
    (visible_x, visible_y): VisibleRange,
    step: usize,
) -> Vec<(Vec2, Vec2)> {
    let step = step.max(1);
    let on = |x: isize, y: isize| {
        x >= 0
            && y >= 0
            && (x as usize) < width
            && (y as usize) < height
            && mask
                .get(y as usize * width + x as usize)
                .copied()
                .unwrap_or(0)
                != 0
    };
    let s = step as isize;
    let x_start = (visible_x.start / step * step) as isize;
    let y_start = (visible_y.start / step * step) as isize;
    let (x_end, y_end) = (visible_x.end as isize, visible_y.end as isize);
    let clamp_x = |x: isize| (x.min(width as isize)) as f32;
    let clamp_y = |y: isize| (y.min(height as isize)) as f32;
    let mut runs = Vec::new();
    // Horizontal edges: above and below each selected cell.
    let mut y = y_start;
    while y < y_end {
        for (line, neighbour) in [(y, y - s), (y + s, y + s)] {
            let mut open: Option<isize> = None;
            let mut x = x_start;
            loop {
                let edge = x < x_end && on(x, y) && !on(x, neighbour);
                match (edge, open) {
                    (true, None) => open = Some(x),
                    (false, Some(from)) => {
                        runs.push((
                            Vec2::new(from as f32, clamp_y(line)),
                            Vec2::new(clamp_x(x), clamp_y(line)),
                        ));
                        open = None;
                    }
                    _ => {}
                }
                if x >= x_end {
                    break;
                }
                x += s;
            }
        }
        y += s;
    }
    // Vertical edges: left and right of each selected cell.
    let mut x = x_start;
    while x < x_end {
        for (line, neighbour) in [(x, x - s), (x + s, x + s)] {
            let mut open: Option<isize> = None;
            let mut y = y_start;
            loop {
                let edge = y < y_end && on(x, y) && !on(neighbour, y);
                match (edge, open) {
                    (true, None) => open = Some(y),
                    (false, Some(from)) => {
                        runs.push((
                            Vec2::new(clamp_x(line), from as f32),
                            Vec2::new(clamp_x(line), clamp_y(y)),
                        ));
                        open = None;
                    }
                    _ => {}
                }
                if y >= y_end {
                    break;
                }
                y += s;
            }
        }
        x += s;
    }
    runs
}

#[cfg(test)]
mod outline_tests {
    use super::*;

    #[test]
    fn cached_runs_follow_view_geometry_and_document_but_not_animation() {
        let ctx = egui::Context::default();
        let mut app = EfudeApp::default();
        app.doc = Document::new(12, 8);
        app.selection.rectangle(12, 8, (1, 1), (5, 5));
        let full = (0..12, 0..8);
        let first = app.outline_runs(&ctx, full.clone(), 1);
        app.drawing_display.animate_selection = !app.drawing_display.animate_selection;
        assert!(Arc::ptr_eq(
            &first,
            &app.outline_runs(&ctx, full.clone(), 1)
        ));
        for (view, step) in [((3..12, 0..8), 1), ((0..12, 3..8), 1), (full.clone(), 2)] {
            let before = app.outline_runs(&ctx, full.clone(), 1);
            let changed = app.outline_runs(&ctx, view.clone(), step);
            assert!(!Arc::ptr_eq(&before, &changed));
            assert_eq!(
                *changed,
                selection_outline(&app.selection.mask, (12, 8), view, step)
            );
        }
        let before = app.outline_runs(&ctx, full.clone(), 1);
        app.history = History::default();
        let other_tab = app.outline_runs(&ctx, full.clone(), 1);
        assert!(!Arc::ptr_eq(&before, &other_tab));
        app.doc.width = 13;
        assert!(!Arc::ptr_eq(&other_tab, &app.outline_runs(&ctx, full, 1)));
    }

    #[test]
    fn live_edits_and_selection_only_undo_redo_invalidate_runs() {
        let ctx = egui::Context::default();
        let mut app = EfudeApp::default();
        app.doc = Document::new(8, 8);
        app.selection.rectangle(8, 8, (1, 1), (2, 2));
        let outline = |app: &EfudeApp| app.outline_runs(&ctx, (0..8, 0..8), 1);
        let initial = outline(&app);
        let token = app.history.state_token();
        app.begin_selection_operation(egui::Modifiers::NONE);
        app.selection.mask[0] = 255;
        let live = outline(&app);
        assert_ne!(initial, live);
        app.selection.mask[7] = 255;
        assert_ne!(live, outline(&app));
        app.finish_selection_operation();
        let committed = outline(&app);
        assert_ne!(initial, committed);
        assert!(Arc::ptr_eq(&committed, &outline(&app)));
        app.undo();
        assert_eq!(initial, outline(&app));
        app.redo();
        assert_eq!(committed, outline(&app));
        assert_eq!(app.history.state_token(), token);
    }
}

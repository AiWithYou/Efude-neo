// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 Hakoniwa
//! Behaviour of every tool, driven through the real UI with synthetic mouse
//! and keyboard input (one `update_ui` per frame, as eframe would call it).

use super::*;
use efude_canvas::ToneSettings;

#[derive(Default)]
struct SettingsStorage(std::collections::HashMap<String, String>);

impl eframe::Storage for SettingsStorage {
    fn get_string(&self, key: &str) -> Option<String> {
        self.0.get(key).cloned()
    }

    fn set_string(&mut self, key: &str, value: String) {
        self.0.insert(key.into(), value);
    }

    fn flush(&mut self) {}
}

fn restore_settings(storage: &SettingsStorage) -> EfudeApp {
    let mut cc = eframe::CreationContext::_new_kittest(egui::Context::default());
    cc.storage = Some(storage);
    EfudeApp::from_creation_context(&cc)
}

#[test]
fn lightweight_new_canvas_starts_with_the_selected_layer_set() {
    let mut h = Harness::new(56, 36);
    h.app.canvas_width_input = 512;
    h.app.canvas_height_input = 384;
    ctrl_key(&mut h, egui::Key::N, false);
    h.frames(3);
    h.click_label("1枚");
    h.click_label("カラーイラスト");
    assert!(
        h.label_rect("線画（選択中）\n光 · スクリーン 60%\n影 · 乗算 40%\n下塗り")
            .is_some()
    );
    h.click_label("作成");
    let layers = &h.app.doc.layers;
    assert_eq!(
        layers.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(),
        ["下塗り", "影", "光", "線画"]
    );
    assert_eq!(layers[1].blend, BlendMode::Multiply);
    assert_eq!(layers[1].opacity, 0.4);
    assert_eq!(layers[2].blend, BlendMode::Screen);
    assert_eq!(layers[2].opacity, 0.6);
    assert!(
        layers
            .iter()
            .all(|layer| !layer.pixels.has_allocated_tiles())
    );
    assert_eq!(h.app.selected_layer, 3);
    assert!(!h.app.history.is_dirty());
    assert!(!h.app.history.can_undo());
    let mut storage = SettingsStorage::default();
    eframe::App::save(&mut h.app, &mut storage);
    h.app = restore_settings(&storage);
    h.app.show_new_document = true;
    h.frames(3);
    assert!(h.label_rect("カラーイラスト").is_some());
    h.click_label("カラーイラスト");
    h.click_label("影と光");
    h.click_label("キャンセル");
    assert!(h.app.layer_set_input == layer_sets::LayerSet::Color);
    assert!(h.app.new_layer_set == layer_sets::LayerSet::Color);
    // Internal callers such as manga page creation still start with one layer.
    assert!(h.app.new_document());
    assert_eq!(h.app.doc.layers.len(), 1);
}

#[test]
fn lightweight_layer_sets_round_trip_as_ordinary_layers_in_native_and_psd_files() {
    let directory = tempfile::tempdir().unwrap();
    let native = directory.path().join("layers.efude");
    let psd = directory.path().join("layers.psd");
    let mut app = EfudeApp::default();
    for set in [
        layer_sets::LayerSet::Color,
        layer_sets::LayerSet::Manga,
        layer_sets::LayerSet::Background,
        layer_sets::LayerSet::Light,
    ] {
        app.doc = Document::new(31, 21);
        app.layer_set_input = set;
        app.apply_initial_layer_set();
        app.doc.layers[app.selected_layer]
            .pixels
            .set_pixel(12, 10, [60, 20, 80, 220]);
        let doc = app.document_snapshot();
        efude_io::save(&native, &doc).unwrap();
        efude_io::export_psd(&psd, &doc).unwrap();
        for loaded in [
            efude_io::load(&native).unwrap(),
            efude_io::import_psd(&psd).unwrap(),
        ] {
            assert_eq!(loaded.layers.len(), doc.layers.len());
            for (a, b) in loaded.layers.iter().zip(&doc.layers) {
                assert_eq!((&a.name, a.blend, a.opacity), (&b.name, b.blend, b.opacity));
                assert_eq!(a.pixels.pixel(12, 10), b.pixels.pixel(12, 10));
            }
        }
    }
}

#[test]
fn lightweight_add_layer_set_preserves_work_and_undo_is_atomic() {
    let mut h = Harness::new(56, 36);
    h.app.language_english = true;
    let mut folder = efude_canvas::Layer::new(99, "Group", 56, 36);
    folder.kind = LayerKind::Folder;
    h.app.doc.layers[0].parent_id = Some(folder.id);
    h.app.doc.layers[0]
        .pixels
        .set_pixel(15, 8, [10, 20, 30, 200]);
    h.app.doc.layers.push(folder);
    h.frames(3);
    let before = efude_canvas::composite_transparent(&h.app.doc);
    h.click_label("Layer");
    // The standard Japanese Windows font has no U+23F5 submenu glyph.
    assert!(h.label_rect("⏵").is_none());
    h.click_label("Add layer set");
    h.click_label("Shadows and light");
    assert_eq!(h.app.selected_layer, 1);
    assert_eq!(h.app.doc.layers[1].name, "Shadows");
    assert_eq!(h.app.doc.layers[2].name, "Light");
    assert!(
        h.app.doc.layers[1..=2]
            .iter()
            .all(|l| l.parent_id == Some(99))
    );
    assert_eq!(efude_canvas::composite_transparent(&h.app.doc), before);
    assert_eq!(h.app.history.undo_len(), 1);
    h.app.undo();
    assert_eq!(h.app.doc.layers.len(), 2);
    assert_eq!(h.app.selected_layer, 0);
    assert_eq!(efude_canvas::composite_transparent(&h.app.doc), before);
    h.app.redo();
    assert_eq!(h.app.doc.layers.len(), 4);
    assert_eq!(h.app.selected_layer, 1);
    assert_eq!(h.app.doc.layers[1].blend, BlendMode::Multiply);
    assert_eq!(h.app.doc.layers[2].blend, BlendMode::Screen);
}

#[test]
fn lightweight_undo_layer_set_restores_mask_and_respects_explicit_selection() {
    let mut h = Harness::new(12, 12);
    h.app.doc.layers[0].mask = Some(efude_canvas::TilePixels::new(12, 12));
    h.app.editing_mask = true;
    h.app
        .doc
        .layers
        .push(efude_canvas::Layer::new(55, "Other", 12, 12));
    h.app.add_layer_set(layer_sets::LayerSet::Manga);
    assert_eq!(h.app.selected_layer, 2);
    assert!(!h.app.editing_mask);
    // Even if we select a different member of the set before undoing it.
    h.app.select_layer(3);
    h.app.undo();
    assert_eq!(h.app.selected_layer, 0);
    assert!(h.app.editing_mask);
    assert!(!h.app.history.is_dirty());
    h.app.redo();
    assert_eq!(h.app.selected_layer, 2);
    assert!(!h.app.editing_mask);
    h.app.select_layer(4);
    for _ in 0..2 {
        h.app.undo();
        assert_eq!(h.app.doc.layers[h.app.selected_layer].id, 55);
        h.app.redo();
        assert_eq!(h.app.doc.layers[h.app.selected_layer].id, 55);
    }
}

#[test]
fn lightweight_tab_respects_text_input_and_preserves_document_navigation() {
    let mut h = Harness::new(240, 180);
    h.app.add_raster_layer();
    let first_id = h.app.history.document_id();
    h.app.canvas_width_input = 320;
    h.app.canvas_height_input = 180;
    assert!(h.app.new_document());
    let second_id = h.app.history.document_id();
    assert_ne!(first_id, second_id);
    h.frames(4);
    h.click_label("表示");
    h.click_label("パネルを隠す");
    assert!(h.app.panels_hidden);
    ctrl_key(&mut h, egui::Key::Tab, false);
    assert_eq!(h.app.history.document_id(), first_id);
    assert!(h.app.panels_hidden);
    h.key(egui::Key::Tab, false);
    ctrl_key(&mut h, egui::Key::Tab, true);
    h.key(egui::Key::Tab, false);
    assert_eq!(h.app.history.document_id(), second_id);
    let mut storage = SettingsStorage::default();
    eframe::App::save(&mut h.app, &mut storage);
    assert!(!restore_settings(&storage).panels_hidden);
    h.frames(3);
    h.click_label("表示");
    h.click_label("パネルを表示");
    assert!(!h.app.panels_hidden);
    h.app.show_new_document = true;
    h.frames(3);
    h.click_label("320");
    assert!(h.ctx.wants_keyboard_input());
    h.key(egui::Key::Tab, true);
    h.key(egui::Key::Tab, false);
    assert!(!h.app.panels_hidden);
}

#[test]
fn lightweight_view_keys_leave_an_active_stroke_alone() {
    let mut h = Harness::new(240, 180);
    h.move_to(h.screen(v(40., 50.)));
    h.button(true, egui::PointerButton::Primary);
    h.key(egui::Key::Tab, true);
    h.key(egui::Key::Tab, false);
    h.frame_modified(
        vec![egui::Event::Key {
            key: egui::Key::X,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::SHIFT,
        }],
        egui::Modifiers::SHIFT,
    );
    h.key(egui::Key::X, false);
    assert!(!h.app.panels_hidden);
    assert!(!h.app.transparent_color);
    h.move_to(h.screen(v(120., 50.)));
    h.button(false, egui::PointerButton::Primary);
    assert!(h.app.history.can_undo());
    assert!(h.pixel(80, 50)[3] > 0);
}

#[test]
fn lightweight_tab_gives_the_canvas_room_without_changing_the_workspace() {
    let mut h = Harness::new(800, 480);
    let width = h.app.canvas_viewport.0.width();
    let layout = serde_json::to_string(&h.app.workspace).unwrap();
    h.key(egui::Key::Tab, true);
    h.frames(2);
    assert!(h.app.canvas_viewport.0.width() > width + 300.);
    assert!(h.label_rect("ブラシの詳細設定…").is_none());
    assert!(h.label_rect("ファイル").is_some());
    assert_eq!(serde_json::to_string(&h.app.workspace).unwrap(), layout);
    h.key(egui::Key::Tab, true);
    h.frames(2);
    assert!(h.app.canvas_viewport.0.width() > width + 300.);
    h.key(egui::Key::Tab, false);
    h.drag(&[v(120., 140.), v(480., 300.)]);
    assert!(h.app.history.can_undo());
    h.key(egui::Key::Tab, true);
    h.key(egui::Key::Tab, false);
    h.frames(2);
    assert_eq!(h.app.canvas_viewport.0.width(), width);
    assert!(h.label_rect("ブラシの詳細設定…").is_some());
}

#[test]
fn lightweight_shift_x_toggles_eraser_without_switching_brush_or_swapping_colors() {
    use egui::{Event, Key, Modifiers};
    let mut h = Harness::new(128, 80);
    h.app.color = [10, 20, 30, 175];
    h.app.secondary_color = [200, 210, 220, 230];
    h.fill_rect(0, 0, 128, 80, [255; 4]);
    let brush = h.app.selected_brush;
    let toggle = |h: &mut Harness| {
        h.frame_modified(
            vec![Event::Key {
                key: Key::X,
                physical_key: Some(Key::X),
                pressed: true,
                repeat: false,
                modifiers: Modifiers::SHIFT,
            }],
            Modifiers::SHIFT,
        );
        h.key(Key::X, false);
    };
    toggle(&mut h);
    assert!(h.app.transparent_color);
    h.drag(&[v(12., 40.), v(112., 40.)]);
    assert!(h.pixel(64, 40)[3] < 255);
    toggle(&mut h);
    assert!(!h.app.transparent_color);
    assert_eq!(h.app.selected_brush, brush);
    assert_eq!(h.app.color, [10, 20, 30, 175]);
    assert_eq!(h.app.secondary_color, [200, 210, 220, 230]);
}

#[test]
fn lightweight_compact_brush_list_releases_previews_and_keeps_preset_selection() {
    let mut h = Harness::new(120, 80);
    assert!(!h.app.brush_previews.is_empty());
    h.app.show_settings = true;
    h.frames(3);
    h.click_label("描画中の表示");
    h.frames(15);
    h.click_label("ブラシの見本を表示");
    h.click_label("選択範囲の破線を動かす");
    h.click_label("手ブレ補正のガイドを表示");
    h.app.show_settings = false;
    h.frames(3);
    assert!(h.app.brush_previews.is_empty());
    h.click_label("粒子鉛筆");
    assert_eq!(h.app.brushes[h.app.selected_brush].name, "粒子鉛筆");
    let mut storage = SettingsStorage::default();
    eframe::App::save(&mut h.app, &mut storage);
    h.app = restore_settings(&storage);
    h.frames(3);
    assert!(h.app.brush_previews.is_empty());
    h.app.show_settings = true;
    h.frames(3);
    h.click_label("ブラシの見本を表示");
    h.frames(3);
    assert!(!h.app.brush_previews.is_empty());
}

#[test]
fn lightweight_display_options_only_change_rendering_and_idle_repaint() {
    let mut h = Harness::new(128, 80);
    let mut storage = SettingsStorage::default();
    assert!(h.app.drawing_display.stabilizer_guide);
    assert!(h.app.drawing_display.animate_selection);
    let repaint_delay = |h: &mut Harness| {
        h.frames(18);
        h.time += 1. / 60.;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SCREEN)),
            time: Some(h.time),
            ..Default::default()
        };
        h.ctx.run(input, |ctx| h.app.update_ui(ctx)).viewport_output[&egui::ViewportId::ROOT]
            .repaint_delay
    };
    h.app.selection = Selection {
        active: true,
        mask: vec![255; 128 * 80],
    };
    let animating = repaint_delay(&mut h);
    h.app.drawing_display.animate_selection = false;
    h.app.drawing_display.stabilizer_guide = false;
    let still = repaint_delay(&mut h);
    assert!(
        animating <= std::time::Duration::from_millis(120),
        "{animating:?}"
    );
    assert!(still > std::time::Duration::from_millis(120), "{still:?}");
    eframe::App::save(&mut h.app, &mut storage);
    let restored = restore_settings(&storage).drawing_display;
    assert!(!restored.stabilizer_guide);
    assert!(!restored.animate_selection);
    assert!(restored.brush_samples);
    let mut normal = Harness::new(128, 80);
    normal.app.selection = h.app.selection.clone();
    // Mouse samples are timestamped in whole milliseconds and feed the stabilizer.
    normal.time = h.time;
    normal.app.grain_seed = h.app.grain_seed;
    for harness in [&mut h, &mut normal] {
        harness.app.brushes[0].stabilization = 15;
        harness.app.brushes[0].pull_distance = 30.;
        harness.drag(&[v(10., 30.), v(32., 48.), v(60., 32.), v(118., 40.)]);
        assert!(harness.app.history.can_undo());
    }
    assert!(h.app.doc.layers[0].pixels.to_dense() == normal.app.doc.layers[0].pixels.to_dense());
    assert_eq!(h.app.selection.mask, normal.app.selection.mask);
}

#[test]
fn lightweight_shift_x_ignores_repeat_and_is_independent_of_the_x_tool_binding() {
    use egui::{Event, Key, Modifiers};
    let mut h = Harness::new(128, 80);
    h.app.shortcuts.crop_tool = "x".into();
    let key = |h: &mut Harness, modifiers| {
        h.frame_modified(
            vec![Event::Key {
                key: Key::X,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
            modifiers,
        )
    };
    let old_tool = h.app.tool;
    key(&mut h, Modifiers::SHIFT);
    key(&mut h, Modifiers::SHIFT);
    h.key(Key::X, false);
    assert!(h.app.transparent_color);
    assert_eq!(h.app.tool, old_tool);
    key(&mut h, Modifiers::ALT | Modifiers::SHIFT);
    h.key(Key::X, false);
    assert!(h.app.transparent_color);
    key(&mut h, Modifiers::NONE);
    assert_eq!(h.app.tool, Tool::Crop);
    assert!(h.app.transparent_color);
}

#[test]
fn settings_restore_the_full_supported_canvas_zoom_range() {
    let mut app = EfudeApp::default();
    let mut storage = SettingsStorage::default();
    for zoom in [0.01, 0.05, 0.1, 1.0, 4.0, 8.0, 64.0] {
        app.zoom = zoom;
        eframe::App::save(&mut app, &mut storage);
        let restored = restore_settings(&storage);
        assert_eq!(restored.zoom, zoom, "saved canvas zoom {zoom}");
    }
}

#[test]
fn imported_image_thumbnail_ignores_rgb_of_transparent_pixels() {
    let file = tempfile::Builder::new().suffix(".png").tempfile().unwrap();
    let source = image::RgbaImage::from_raw(2, 1, vec![255, 0, 0, 255, 0, 0, 255, 0]).unwrap();
    source
        .save_with_format(file.path(), image::ImageFormat::Png)
        .unwrap();
    let (width, height, pixels) = decode_limited_image(file.path(), 1, 1).unwrap();
    assert_eq!((width, height), (1, 1));
    assert_eq!(
        pixels,
        [255, 0, 0, 128],
        "transparent blue must not tint visible red"
    );
    let (_, _, original) = decode_limited_image(file.path(), 2, 1).unwrap();
    assert_eq!(
        original,
        source.into_raw(),
        "unscaled import keeps its pixels"
    );
    // Exercise the actual reference/guide import limits with a small, thin PNG.
    for limit in [2048, 4096] {
        let source = image::RgbaImage::from_fn(limit * 2, 1, |x, _| {
            if x.is_multiple_of(2) {
                image::Rgba([255, 0, 0, 255])
            } else {
                image::Rgba([0, 0, 255, 0])
            }
        });
        source
            .save_with_format(file.path(), image::ImageFormat::Png)
            .unwrap();
        let (width, height, pixels) = decode_limited_image(file.path(), limit, limit).unwrap();
        assert_eq!((width, height), (limit, 1));
        assert!(
            pixels
                .chunks_exact(4)
                .all(|pixel| pixel == [255, 0, 0, 128])
        );
    }
}

#[test]
fn imported_image_thumbnail_weights_partial_and_low_alpha() {
    let file = tempfile::Builder::new().suffix(".png").tempfile().unwrap();
    for (pixels, expected) in [
        (vec![255, 0, 0, 128, 0, 0, 255, 64], [170, 0, 85, 96]),
        (vec![7, 39, 200, 1, 255, 0, 0, 0], [7, 39, 200, 1]),
        (vec![5, 7, 11, 0, 20, 30, 40, 0], [0, 0, 0, 0]),
    ] {
        image::RgbaImage::from_raw(2, 1, pixels)
            .unwrap()
            .save_with_format(file.path(), image::ImageFormat::Png)
            .unwrap();
        let (width, height, pixels) = decode_limited_image(file.path(), 1, 1).unwrap();
        assert_eq!((width, height), (1, 1));
        assert_eq!(pixels, expected);
    }
}

#[test]
fn imported_image_thumbnail_keeps_native_16bit_alpha_precision() {
    let file = tempfile::Builder::new().suffix(".png").tempfile().unwrap();
    let source = image::ImageBuffer::<image::Rgba<u16>, Vec<u16>>::from_raw(
        2,
        1,
        vec![65535, 0, 0, 32768, 0, 0, 65535, 32895],
    )
    .unwrap();
    source
        .save_with_format(file.path(), image::ImageFormat::Png)
        .unwrap();
    assert_eq!(
        decode_limited_image(file.path(), 1, 1).unwrap().2,
        [127, 0, 128, 128]
    );
    assert_eq!(
        decode_limited_image(file.path(), 2, 1).unwrap().2,
        image::DynamicImage::ImageRgba16(source)
            .to_rgba8()
            .into_raw()
    );
    let source = image::ImageBuffer::<image::LumaA<u16>, Vec<u16>>::from_raw(
        2,
        1,
        vec![65535, 32768, 0, 32895],
    )
    .unwrap();
    source
        .save_with_format(file.path(), image::ImageFormat::Png)
        .unwrap();
    assert_eq!(
        decode_limited_image(file.path(), 1, 1).unwrap().2,
        [127, 127, 127, 128]
    );
    let source =
        image::ImageBuffer::<image::LumaA<u8>, Vec<u8>>::from_raw(2, 1, vec![255, 128, 0, 64])
            .unwrap();
    source
        .save_with_format(file.path(), image::ImageFormat::Png)
        .unwrap();
    assert_eq!(
        decode_limited_image(file.path(), 1, 1).unwrap().2,
        [170, 170, 170, 96]
    );
    let source = image::ImageBuffer::<image::Rgba<u16>, Vec<u16>>::from_raw(
        2,
        1,
        vec![127, 257, 65535, 65535, 384, 512, 32700, 65535],
    )
    .unwrap();
    source
        .save_with_format(file.path(), image::ImageFormat::Png)
        .unwrap();
    let expected = image::DynamicImage::ImageRgba16(source)
        .thumbnail(1, 1)
        .to_rgba8();
    assert_eq!(
        decode_limited_image(file.path(), 1, 1).unwrap().2,
        expected.into_raw()
    );
}

#[test]
fn imported_image_thumbnail_keeps_opaque_sampling_and_dimensions() {
    let file = tempfile::Builder::new().suffix(".png").tempfile().unwrap();
    let source = image::RgbaImage::from_fn(7, 3, |x, y| {
        image::Rgba([
            (x * 37 + y * 61) as u8,
            (x * 73 + y * 19) as u8,
            (x * 11 + y * 29) as u8,
            255,
        ])
    });
    source
        .save_with_format(file.path(), image::ImageFormat::Png)
        .unwrap();
    for (max_width, max_height) in [(4, 4), (2, 1), (1, 5)] {
        let expected = image::DynamicImage::ImageRgba8(source.clone())
            .thumbnail(max_width, max_height)
            .to_rgba8();
        let (width, height, pixels) =
            decode_limited_image(file.path(), max_width, max_height).unwrap();
        assert_eq!((width, height), expected.dimensions());
        assert_eq!(pixels, expected.into_raw());
    }
    let source = image::RgbaImage::from_fn(7, 3, |_, _| image::Rgba([23, 99, 177, 128]));
    source
        .save_with_format(file.path(), image::ImageFormat::Png)
        .unwrap();
    for (max_width, max_height) in [(4, 4), (2, 1), (1, 5)] {
        let expected = image::DynamicImage::ImageRgba8(source.clone())
            .thumbnail(max_width, max_height)
            .to_rgba8();
        let (width, height, pixels) =
            decode_limited_image(file.path(), max_width, max_height).unwrap();
        assert_eq!((width, height), expected.dimensions());
        assert!(
            pixels
                .chunks_exact(4)
                .all(|pixel| pixel == [23, 99, 177, 128])
        );
    }
}

#[test]
fn imported_image_thumbnail_matches_integer_thumbnail_sampling() {
    for (width, height) in [(7, 3), (3, 7), (9, 2), (2, 9), (1, 7), (7, 1), (7, 7)] {
        let rgba8 =
            image::DynamicImage::ImageRgba8(image::RgbaImage::from_fn(width, height, |x, y| {
                image::Rgba([
                    (x * 37 + y * 61) as u8,
                    (x * 73 + y * 19) as u8,
                    (x * 11 + y * 29) as u8,
                    (x * 51 + y * 83) as u8,
                ])
            }));
        let rgba16 =
            image::DynamicImage::ImageRgba16(image::ImageBuffer::from_fn(width, height, |x, y| {
                image::Rgba([
                    (x * 9137 + y * 3979) as u16,
                    (x * 2113 + y * 7379) as u16,
                    (x * 10001 + y * 2709) as u16,
                    (x * 17201 + y * 9913) as u16,
                ])
            }));
        let gray8 =
            image::DynamicImage::ImageLumaA8(image::ImageBuffer::from_fn(width, height, |x, y| {
                image::LumaA([(x * 73 + y * 19) as u8, (x * 51 + y * 83) as u8])
            }));
        let gray16 = image::DynamicImage::ImageLumaA16(image::ImageBuffer::from_fn(
            width,
            height,
            |x, y| image::LumaA([(x * 9137 + y * 3979) as u16, (x * 17201 + y * 9913) as u16]),
        ));
        for source in [rgba8, rgba16, gray8, gray16] {
            for (max_width, max_height) in [(4, 4), (2, 1), (1, 2)] {
                let actual = thumbnail_imported_image(&source, max_width, max_height);
                let reference = image::imageops::thumbnail(
                    &PremultipliedImport(&source),
                    actual.width(),
                    actual.height(),
                );
                let expected: Vec<u8> = reference
                    .pixels()
                    .flat_map(|pixel| {
                        let alpha = (pixel[3] as f64 * 255.0 / (65535.0 * 65535.0)).round() as u8;
                        if alpha == 0 {
                            [0, 0, 0, 0]
                        } else {
                            [
                                (pixel[0] as f64 * 255.0 / pixel[3] as f64).round() as u8,
                                (pixel[1] as f64 * 255.0 / pixel[3] as f64).round() as u8,
                                (pixel[2] as f64 * 255.0 / pixel[3] as f64).round() as u8,
                                alpha,
                            ]
                        }
                    })
                    .collect();
                assert_eq!(
                    actual.into_raw(),
                    expected,
                    "integer sample mismatch: {width}x{height} into {max_width}x{max_height}"
                );
            }
        }
    }
}

#[test]
fn imported_image_thumbnail_avoids_opaque_16bit_accumulator_overflow() {
    let file = tempfile::Builder::new().suffix(".png").tempfile().unwrap();
    let source = image::ImageBuffer::<image::Rgba<u16>, Vec<u16>>::from_pixel(
        257,
        256,
        image::Rgba([u16::MAX; 4]),
    );
    source
        .save_with_format(file.path(), image::ImageFormat::Png)
        .unwrap();
    let (width, height, pixels) = decode_limited_image(file.path(), 1, 1).unwrap();
    assert_eq!((width, height), (1, 1));
    assert_eq!(pixels, [255; 4]);
    let sources = [
        image::DynamicImage::ImageRgba16(image::ImageBuffer::from_fn(257, 256, |x, y| {
            image::Rgba([
                (x * 127 + y * 271) as u16,
                (x * 37 + y * 193) as u16,
                (x * 313 + y * 101) as u16,
                u16::MAX,
            ])
        })),
        image::DynamicImage::ImageRgb16(image::ImageBuffer::from_fn(257, 256, |x, y| {
            image::Rgb([
                (x * 127 + y * 271) as u16,
                (x * 37 + y * 193) as u16,
                (x * 313 + y * 101) as u16,
            ])
        })),
        image::DynamicImage::ImageLumaA16(image::ImageBuffer::from_fn(257, 256, |x, y| {
            image::LumaA([(x * 127 + y * 271) as u16, u16::MAX])
        })),
        image::DynamicImage::ImageLuma16(image::ImageBuffer::from_fn(257, 256, |x, y| {
            image::Luma([(x * 127 + y * 271) as u16])
        })),
    ];
    for source in sources {
        let native = source.to_rgba16();
        let samples = u64::from(source.width()) * u64::from(source.height());
        let mut sum = [0u64; 4];
        for pixel in native.pixels() {
            for channel in 0..4 {
                sum[channel] += u64::from(pixel[channel]);
            }
        }
        let expected = sum.map(|value| (((value + samples / 2) / samples + 128) / 257) as u8);
        source
            .save_with_format(file.path(), image::ImageFormat::Png)
            .unwrap();
        assert_eq!(decode_limited_image(file.path(), 1, 1).unwrap().2, expected);
    }
}

#[test]
fn imported_image_thumbnail_accumulator_bounds_include_rounding() {
    assert!(!thumbnail_block_overflows(65_536, 65_535));
    assert!(thumbnail_block_overflows(65_537, 65_535));
    assert!(!thumbnail_block_overflows(16_810_048, 255));
    assert!(thumbnail_block_overflows(16_810_049, 255));
    assert!(thumbnail_block_overflows(100_000_000, 255));
    let source = image::DynamicImage::ImageRgba16(image::ImageBuffer::from_pixel(
        256,
        256,
        image::Rgba([u16::MAX; 4]),
    ));
    assert!(!thumbnail_accumulator_overflows(&source, 1, 1));
    let source = image::DynamicImage::ImageRgb16(image::ImageBuffer::from_pixel(
        257,
        256,
        image::Rgb([u16::MAX; 3]),
    ));
    assert!(thumbnail_accumulator_overflows(&source, 1, 1));
    assert!(!thumbnail_accumulator_overflows(&source, 2, 1));
    let source = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        257,
        256,
        image::Rgba([u8::MAX; 4]),
    ));
    assert!(!thumbnail_accumulator_overflows(&source, 1, 1));
    let ratio = 17.0 / 3.0;
    assert_eq!(
        (0..3)
            .map(|i| thumbnail_axis_range(i, 17, ratio))
            .collect::<Vec<_>>(),
        [(0, 6), (6, 12), (12, 17)]
    );
}

#[test]
fn nonfinite_saved_settings_leave_the_canvas_and_tools_usable() {
    let mut app = EfudeApp::default();
    let mut storage = SettingsStorage::default();
    eframe::App::save(&mut app, &mut storage);
    let mut settings: PersistedSettings = eframe::get_value(&storage, "settings").unwrap();
    settings.zoom = f32::NAN;
    settings.view_rotation = f32::NAN;
    settings.size = f32::NAN;
    settings.intermediate_mix = f32::NAN;
    settings.tools_panel_width = f32::NAN;
    settings.layers_panel_width = f32::NAN;
    settings.symmetry_center = [f32::NAN, f32::INFINITY];
    settings.pressure_curve_points = [f32::NAN, 0.2, 0.8, f32::NEG_INFINITY];
    settings.tone_curve = [0.0, f32::NAN, 0.5, f32::INFINITY, 1.0];
    eframe::set_value(&mut storage, "settings", &settings);
    let restored = restore_settings(&storage);
    assert!(
        restored.zoom.is_finite(),
        "saved NaN makes the canvas invisible"
    );
    assert!(restored.view_rotation.is_finite());
    assert!(restored.size.is_finite());
    assert!(restored.intermediate_mix.is_finite());
    assert!(restored.tools_panel_width.is_finite());
    assert!(restored.layers_panel_width.is_finite());
    assert!(restored.symmetry_center.is_finite());
    assert!(restored.pressure_curve_points.iter().all(|v| v.is_finite()));
    assert!(restored.tone_curve.iter().all(|v| v.is_finite()));
    assert_eq!(restored.pressure_curve_points[1..3], [0.2, 0.8]);
    let mut h = Harness::new(1200, 900);
    h.app = restored;
    h.frames(3);
    h.click(v(600.0, 450.0));
    assert!(h.pixel(600, 450)[3] > 0, "the restored pen must paint");
    h.app.undo();
    h.frames(1);
    assert_eq!(h.pixel(600, 450)[3], 0);
}

const SCREEN: Vec2 = Vec2::new(1280.0, 820.0);

pub(super) struct Harness {
    pub(super) app: EfudeApp,
    ctx: egui::Context,
    time: f64,
    pointer: Pos2,
    shapes: Vec<egui::epaint::ClippedShape>,
}

impl Harness {
    pub(super) fn new(width: u32, height: u32) -> Self {
        let mut app = EfudeApp::default();
        app.doc = Document::new(width, height);
        app.navigator_center = Vec2::new(width as f32 / 2.0, height as f32 / 2.0);
        app.use_windows_ink = false;
        app.use_wintab = false;
        app.selected_layer = 0;
        app.color = [0, 0, 0, 255];
        let ctx = egui::Context::default();
        layout::apply_theme(&ctx);
        let mut harness = Self {
            app,
            ctx,
            time: 0.0,
            pointer: Pos2::new(5.0, 5.0),
            shapes: Vec::new(),
        };
        harness.frames(3);
        harness
    }

    fn frame_with(&mut self, events: Vec<egui::Event>) {
        self.frame_modified(events, egui::Modifiers::NONE);
    }
    fn frame_modified(&mut self, events: Vec<egui::Event>, modifiers: egui::Modifiers) {
        self.time += 1.0 / 60.0;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SCREEN)),
            time: Some(self.time),
            events,
            modifiers,
            ..Default::default()
        };
        let app = &mut self.app;
        self.shapes = self.ctx.run(input, |ctx| app.update_ui(ctx)).shapes;
    }

    pub(super) fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.frame_with(Vec::new());
        }
    }

    /// Screen position of document point `p` (as drawn last frame).
    fn screen(&self, p: Vec2) -> Pos2 {
        let (rect, scale) = self.app.canvas_screen.expect("canvas drawn");
        let center = Vec2::new(self.app.doc.width as f32, self.app.doc.height as f32) / 2.0;
        let mut d = p - center;
        if self.app.flip_x {
            d.x = -d.x;
        }
        if self.app.flip_y {
            d.y = -d.y;
        }
        let (sa, ca) = self.app.view_rotation.to_radians().sin_cos();
        rect.center() + Vec2::new(d.x * ca - d.y * sa, d.x * sa + d.y * ca) * scale
    }

    fn move_to(&mut self, pos: Pos2) {
        self.pointer = pos;
        self.frame_with(vec![egui::Event::PointerMoved(pos)]);
    }

    fn button(&mut self, pressed: bool, button: egui::PointerButton) {
        self.frame_with(vec![egui::Event::PointerButton {
            pos: self.pointer,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }]);
    }

    /// Drags along screen points with the given button.
    fn drag_screen(&mut self, path: &[Pos2], button: egui::PointerButton) {
        self.move_to(path[0]);
        self.button(true, button);
        for &p in &path[1..] {
            self.move_to(p);
        }
        self.button(false, button);
        self.frames(3);
    }

    /// Drags along document points (straight segments, sampled finely).
    fn drag(&mut self, points: &[Vec2]) {
        let mut path = Vec::new();
        for pair in points.windows(2) {
            for i in 0..12 {
                path.push(self.screen(pair[0] + (pair[1] - pair[0]) * (i as f32 / 12.0)));
            }
        }
        path.push(self.screen(*points.last().unwrap()));
        self.drag_screen(&path, egui::PointerButton::Primary);
    }

    fn click(&mut self, p: Vec2) {
        let pos = self.screen(p);
        self.click_screen(pos);
    }

    fn click_screen(&mut self, pos: Pos2) {
        self.move_to(pos);
        self.button(true, egui::PointerButton::Primary);
        self.button(false, egui::PointerButton::Primary);
        self.frames(2);
    }

    fn label_rect(&self, label: &str) -> Option<Rect> {
        self.label_rects(label).next()
    }

    fn label_rects<'a>(&'a self, label: &'a str) -> impl DoubleEndedIterator<Item = Rect> + 'a {
        fn find(shape: &egui::epaint::Shape, label: &str) -> Option<Rect> {
            match shape {
                egui::epaint::Shape::Text(text) if text.galley.job.text == label => {
                    Some(text.galley.rect.translate(text.pos.to_vec2()))
                }
                egui::epaint::Shape::Vec(shapes) => {
                    shapes.iter().find_map(|shape| find(shape, label))
                }
                _ => None,
            }
        }
        self.shapes
            .iter()
            .filter_map(move |shape| find(&shape.shape, label))
    }

    pub(super) fn click_label(&mut self, label: &str) {
        let rect = self
            .label_rect(label)
            .unwrap_or_else(|| panic!("Label not rendered: {label}"));
        assert!(
            Rect::from_min_size(Pos2::ZERO, SCREEN).contains(rect.center()),
            "Label outside viewport: {label}"
        );
        self.click_screen(rect.center());
    }

    fn key(&mut self, key: egui::Key, pressed: bool) {
        self.frame_with(vec![egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
    }

    fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        self.app.doc.layers[self.app.selected_layer]
            .pixels
            .pixel(x, y)
    }

    fn fill_rect(&mut self, x0: u32, y0: u32, x1: u32, y1: u32, color: [u8; 4]) {
        for y in y0..y1 {
            for x in x0..x1 {
                self.app.doc.layers[0].pixels.set_pixel(x, y, color);
            }
        }
        self.app.canvas_texture_dirty = true;
        self.frames(1);
    }

    fn selected(&self, x: u32, y: u32) -> bool {
        self.app.selection.active
            && self.app.selection.mask[(y * self.app.doc.width + x) as usize] > 127
    }

    fn use_tool(&mut self, tool: Tool) {
        self.app.tool = tool;
        self.frames(1);
    }
}

fn v(x: f32, y: f32) -> Vec2 {
    Vec2::new(x, y)
}

#[test]
fn imported_large_finite_brush_can_draw_an_undoable_vector_dab() {
    let mut app = EfudeApp::default();
    app.doc = Document::new(16, 16);
    app.add_vector_layer();
    app.history = Default::default();
    let mut brush = efude_brush::defaults().remove(0);
    brush.size = 3.0e38;
    let imported = efude_brush::set_from_bytes(&efude_brush::set_bytes(&[brush]).unwrap()).unwrap();
    // Applying a set while the brush pane is hidden does not pass through
    // the size slider before the next canvas input.
    app.replace_brushes(imported);
    assert_eq!(app.size, 3.0e38);
    app.history.begin();
    app.vector_dabs(&[InkPoint::new(8.0, 8.0, 1.0, 0)]);
    app.finish_vector_stroke();
    app.history.commit();
    let layer = app.selected_layer;
    let pixels = app.doc.layers[layer].pixels.to_dense();
    assert!(pixels.chunks_exact(4).all(|pixel| pixel[3] > 0));
    assert_eq!(app.doc.layers[layer].vector.as_ref().unwrap().len(), 1);
    app.undo();
    assert!(app.doc.layers[layer].vector.as_ref().unwrap().is_empty());
    assert!(!app.doc.layers[layer].pixels.has_allocated_tiles());
    app.redo();
    assert_eq!(app.doc.layers[layer].pixels.to_dense(), pixels);
    assert_eq!(app.doc.layers[layer].vector.as_ref().unwrap().len(), 1);
}

#[test]
fn imported_large_brush_with_tilt_dynamics_keeps_vector_documents_loadable() {
    let mut app = EfudeApp::default();
    app.doc = Document::new(16, 16);
    app.add_vector_layer();
    app.history = Default::default();
    let mut brush = efude_brush::defaults().remove(0);
    brush.size = 3.0e38;
    brush.tilt_size = 1.0;
    let imported = efude_brush::set_from_bytes(&efude_brush::set_bytes(&[brush]).unwrap()).unwrap();
    app.replace_brushes(imported);
    let mut point = InkPoint::new(8.0, 8.0, 1.0, 0);
    point.tilt = glam::Vec2::new(1.0, 0.0);
    app.history.begin();
    app.vector_dabs(&[point]);
    app.finish_vector_stroke();
    app.history.commit();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("tilted.efude");
    efude_io::save(&path, &app.doc).expect("the drawn document must save");
    let restored = efude_io::load(&path).expect("a successfully saved document must reopen");
    let layer = app.selected_layer;
    assert_eq!(restored.layers[layer].vector, app.doc.layers[layer].vector);
    assert_eq!(
        restored.layers[layer].pixels.to_dense(),
        app.doc.layers[layer].pixels.to_dense()
    );
    assert!(
        restored.layers[layer]
            .pixels
            .to_dense()
            .chunks_exact(4)
            .all(|p| p[3] > 0)
    );
    app.undo();
    assert!(app.doc.layers[layer].vector.as_ref().unwrap().is_empty());
    app.redo();
    assert_eq!(app.doc.layers[layer].vector, restored.layers[layer].vector);
}

#[test]
fn tracing_guide_is_displayed_under_paint_without_entering_artwork() {
    let mut app = EfudeApp::default();
    app.doc = Document::new(4, 4);
    app.doc.guide =
        efude_canvas::GuideImage::fit_to_canvas(4, 4, [255, 0, 255, 255].repeat(16), &app.doc);
    app.doc.layers[0].pixels.set_pixel(1, 1, [0, 0, 0, 255]);
    let (width, height, gpu_layers) = app.prepare_gpu_composite_tile(0, 0).unwrap();
    assert_eq!((width, height, gpu_layers.len()), (4, 4, 2));
    assert_eq!(&gpu_layers[0].pixels[0..4], &[255, 0, 255, 255]);
    assert_eq!(
        &gpu_layers[1].pixels[(256 + 1) * 4..(256 + 1) * 4 + 4],
        &[0, 0, 0, 255]
    );
    assert_eq!(
        &efude_canvas::composite(&app.doc)[0..4],
        &[255, 255, 255, 255]
    );
    assert_eq!(
        &efude_canvas::composite_display(&app.doc, 0)[0..4],
        &[255, 128, 255, 255]
    );
}

#[test]
fn gpu_display_does_not_use_the_tracing_guide_as_a_clipping_base() {
    let mut app = EfudeApp::default();
    app.doc = Document::new(4, 1);
    app.doc.guide =
        efude_canvas::GuideImage::fit_to_canvas(4, 1, [255, 0, 255, 255].repeat(4), &app.doc);
    for (x, alpha) in [0, 128, 255, 128].into_iter().enumerate() {
        app.doc.layers[0]
            .pixels
            .set_pixel(x as u32, 0, [0, 0, 0, alpha]);
    }
    let mut clipped = efude_canvas::Layer::new(2, "clipped", 4, 1);
    clipped.clipping = true;
    clipped.pixels.fill_shared([255, 0, 0, 255]);
    app.doc.layers.push(clipped);
    assert_four_pixel_gpu_display_matches_cpu(&app);
}

#[test]
fn gpu_dodge_and_burn_keep_black_and_white_backdrops() {
    for (blend, source, destination) in [
        (BlendMode::ColorDodge, [255, 255, 255, 255], [0, 0, 0, 255]),
        (BlendMode::ColorBurn, [0, 0, 0, 255], [255, 255, 255, 255]),
    ] {
        let mut app = EfudeApp::default();
        app.doc = Document::new(4, 1);
        app.doc.layers[0].pixels.fill_shared(destination);
        let mut layer = efude_canvas::Layer::new(2, "blend", 4, 1);
        layer.blend = blend;
        layer.pixels.fill_shared(source);
        app.doc.layers.push(layer);
        for linear in [false, true] {
            app.doc.layers[1].linear_blend = linear;
            assert_four_pixel_gpu_display_matches_cpu(&app);
        }
    }
}

#[test]
fn gpu_blend_modes_match_cpu_with_translucent_pixels() {
    let mut app = EfudeApp::default();
    app.doc = Document::new(4, 1);
    for (x, pixel) in [
        [0, 230, 200, 64],
        [255, 16, 90, 128],
        [60, 120, 230, 255],
        [100, 80, 50, 0],
    ]
    .into_iter()
    .enumerate()
    {
        app.doc.layers[0].pixels.set_pixel(x as u32, 0, pixel);
    }
    app.doc.layers[0].opacity = 0.7;
    let mut top = efude_canvas::Layer::new(2, "blend", 4, 1);
    top.opacity = 0.63;
    for (x, pixel) in [
        [255, 0, 140, 32],
        [0, 255, 190, 128],
        [200, 40, 0, 230],
        [30, 70, 210, 0],
    ]
    .into_iter()
    .enumerate()
    {
        top.pixels.set_pixel(x as u32, 0, pixel);
    }
    app.doc.layers.push(top);
    for blend in [
        BlendMode::Normal,
        BlendMode::Multiply,
        BlendMode::Screen,
        BlendMode::Overlay,
        BlendMode::Darken,
        BlendMode::Lighten,
        BlendMode::ColorDodge,
        BlendMode::ColorBurn,
        BlendMode::HardLight,
        BlendMode::SoftLight,
        BlendMode::Difference,
        BlendMode::Exclusion,
        BlendMode::Add,
        BlendMode::Subtract,
    ] {
        app.doc.layers[1].blend = blend;
        for linear in [false, true] {
            app.doc.layers[1].linear_blend = linear;
            eprintln!("blend={blend:?}, linear={linear}");
            assert_four_pixel_gpu_display_matches_cpu(&app);
        }
    }
}

fn assert_four_pixel_gpu_display_matches_cpu(app: &EfudeApp) {
    use std::sync::{Mutex, OnceLock};

    struct DisplayGpu {
        device: wgpu::Device,
        queue: wgpu::Queue,
        pipeline: efude_gpu::GpuDabPipeline,
    }
    // Exercise the same adapter across modes. Serialize submit/readback, and
    // keep each comparison's inputs, output texture and mapped buffer private.
    static GPU: OnceLock<Option<Mutex<DisplayGpu>>> = OnceLock::new();
    let Some(gpu) = GPU.get_or_init(|| {
        let instance = wgpu::Instance::default();
        let adapter =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))?;
        eprintln!("GPU display comparison: {}", adapter.get_info().name);
        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                required_limits:
                    wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
                ..Default::default()
            },
            None,
        ))
        .unwrap();
        let pipeline = efude_gpu::GpuDabPipeline::new(&device, &queue).unwrap();
        Some(Mutex::new(DisplayGpu {
            device,
            queue,
            pipeline,
        }))
    }) else {
        eprintln!("no GPU adapter; skipping display comparison");
        return;
    };
    let (_, _, layers) = app.prepare_gpu_composite_tile(0, 0).unwrap();
    let expected = efude_canvas::composite_display(&app.doc, 0);
    let gpu = gpu.lock().unwrap_or_else(|err| err.into_inner());
    let DisplayGpu {
        device,
        queue,
        pipeline,
    } = &*gpu;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: 4,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    pipeline
        .composite_tile_into(
            &layers,
            4,
            1,
            &texture.create_view(&Default::default()),
            [0, 0],
            0,
        )
        .unwrap();
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 256,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(256),
                rows_per_image: None,
            },
        },
        wgpu::Extent3d {
            width: 4,
            height: 1,
            depth_or_array_layers: 1,
        },
    );
    queue.submit(Some(encoder.finish()));
    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            sender.send(result).unwrap()
        });
    device.poll(wgpu::Maintain::Wait);
    receiver.recv().unwrap().unwrap();
    let actual = buffer.slice(..).get_mapped_range();
    assert!(
        actual[..16]
            .iter()
            .zip(&expected)
            .all(|(a, b)| a.abs_diff(*b) <= 1),
        "GPU={:?}, CPU={expected:?}",
        &actual[..16]
    );
}

#[test]
fn finishing_check_ui_reports_candidates_then_invalidates_after_an_edit() {
    let mut h = Harness::new(32, 32);
    h.fill_rect(4, 4, 20, 20, [30, 40, 50, 255]);
    h.app.doc.layers[0].pixels.set_pixel(10, 10, [0; 4]);
    h.app.doc.layers[0]
        .pixels
        .set_pixel(27, 27, [30, 40, 50, 255]);
    let before = h.app.doc.layers[0].pixels.to_dense();
    let token = h.app.history.state_token();
    h.app.open_finishing_check();
    h.frames(3);
    h.click_label("チェック");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while h.label_rect("透明穴 1 · 孤立点 1 · 範囲外 0").is_none()
        && std::time::Instant::now() < deadline
    {
        h.frames(1);
        std::thread::yield_now();
    }
    assert!(h.label_rect("透明穴 1 · 孤立点 1 · 範囲外 0").is_some());
    assert_eq!(h.app.doc.layers[0].pixels.to_dense(), before);
    assert_eq!(h.app.history.state_token(), token);
    h.app.add_raster_layer();
    h.frames(3);
    assert!(
        h.label_rect("編集されたため、もう一度チェックしてください")
            .is_some()
    );
    assert!(h.label_rect("透明穴 1 · 孤立点 1 · 範囲外 0").is_none());
}

#[test]
fn finishing_check_browses_one_kind_skips_ignored_and_restores_the_view() {
    let mut h = Harness::new(128, 96);
    h.fill_rect(12, 12, 60, 60, [255; 4]);
    let pixels = &mut h.app.doc.layers[0].pixels;
    pixels.set_pixel(30, 30, [0; 4]);
    pixels.set_pixel(10, 10, [255; 4]);
    pixels.set_pixel(100, 80, [255; 4]);
    h.app.zoom = 1.4;
    h.app.navigator_center = v(41., 29.);
    let token = h.app.history.state_token();
    h.app.open_finishing_check();
    h.frames(3);
    h.click_label("チェック");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while h.label_rect("透明穴 1 · 孤立点 2 · 範囲外 0").is_none()
        && std::time::Instant::now() < deadline
    {
        h.frames(1);
        std::thread::yield_now();
    }
    h.frames(3);
    h.click_label("孤立点");
    h.click_label("次へ");
    assert_eq!(h.app.navigator_center, v(10.5, 10.5));
    h.click_label("前へ");
    assert_eq!(h.app.navigator_center, v(100.5, 80.5));
    h.click_label("対象外");
    h.click_label("次へ");
    assert_eq!(h.app.navigator_center, v(100.5, 80.5));
    h.click_label("対象外を戻す");
    h.click_label("透明穴");
    h.click_label("次へ");
    assert_eq!(h.app.navigator_center, v(30.5, 30.5));
    assert!(h.label_rect("孤立点 · 1 px² · (10, 10)").is_none());
    h.click_label("元の表示");
    assert_eq!(h.app.navigator_center, v(41., 29.));
    assert_eq!(h.app.zoom, 1.4);
    assert_eq!(h.app.history.state_token(), token);
    assert!(!h.app.history.can_undo());
}

#[test]
fn finishing_check_layer_list_matches_panel_order_and_limits_long_names_to_one_row() {
    let mut h = Harness::new(8, 8);
    h.app.panels_hidden = true;
    for id in 2..=200 {
        h.app
            .doc
            .layers
            .push(efude_canvas::Layer::new(id, format!("Layer {id}"), 8, 8));
    }
    let long = "背景のとても長いレイヤー名".repeat(24);
    h.app.doc.layers[199].name = long.clone();
    h.app.open_finishing_check();
    h.frames(3);
    h.click_label("対象レイヤー");
    h.frames(16);
    let first = h.label_rect(&long).expect("top layer first");
    let second = h
        .label_rect("Layer 199")
        .expect("second layer still visible");
    assert!(first.top() < second.top() && second.top() - first.top() < 40.);
    assert!(first.width() < 350.);
    h.click_label("Layer 199");
    assert!(h.label_rect("対象 2 枚").is_some());
    assert!(!h.app.history.is_dirty());
}

#[test]
fn finishing_check_can_target_the_new_selection_without_a_tab_switch() {
    let mut h = Harness::new(80, 60);
    h.app.doc.layers[0].pixels.set_pixel(13, 17, [255; 4]);
    h.app.add_raster_layer();
    h.app.open_finishing_check();
    h.frames(3);
    h.app.select_layer(0);
    h.frames(2);
    h.click_label("選択中に合わせる");
    h.click_label("チェック");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while h.label_rect("孤立点 · 1 px² · (13, 17)").is_none()
        && std::time::Instant::now() < deadline
    {
        h.frames(1);
        std::thread::yield_now();
    }
    assert!(h.label_rect("孤立点 · 1 px² · (13, 17)").is_some());
}

#[test]
fn lightweight_tab_switch_discards_previous_check_and_view() {
    let mut h = Harness::new(128, 96);
    h.app.add_raster_layer();
    h.app.doc.layers[1].pixels.set_pixel(10, 14, [255; 4]);
    h.app.open_finishing_check();
    h.frames(3);
    h.click_label("チェック");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while h.label_rect("孤立点 · 1 px² · (10, 14)").is_none()
        && std::time::Instant::now() < deadline
    {
        h.frames(1);
        std::thread::yield_now();
    }
    h.frames(3);
    h.click_label("次へ");
    assert_eq!(h.app.navigator_center, v(10.5, 14.5));
    h.app.canvas_width_input = 360;
    h.app.canvas_height_input = 120;
    assert!(h.app.new_document());
    h.frames(3);
    assert!(h.label_rect("孤立点 · 1 px² · (10, 14)").is_none());
    h.click_label("元の表示");
    assert_eq!(h.app.navigator_center, v(180., 60.));
    assert_eq!(h.app.zoom, 1.);
    h.app.switch_tab(0);
    h.frames(3);
    assert!(h.label_rect("孤立点 · 1 px² · (10, 14)").is_none());
}

#[test]
fn brush_import_ui_stages_then_applies_a_reviewed_append() {
    let mut h = Harness::new(32, 32);
    let before = h.app.brushes.clone();
    let mut brush = before[0].clone();
    brush.name = "Imported preset".into();
    brush.size += 7.0;
    h.app
        .stage_brush_import(vec![brush.clone()], "Test brush set".into());
    h.frames(3);
    assert_eq!(h.app.brushes, before);
    h.click_label("この内容で取り込む");
    assert_eq!(h.app.brushes.len(), before.len() + 1);
    assert_eq!(h.app.brushes.last(), Some(&brush));
    h.app.undo_brush_import();
    assert_eq!(h.app.brushes, before);
}

#[test]
fn macro_ui_checks_target_runs_and_saves_edited_steps() {
    let directory = tempfile::tempdir().unwrap();
    let mut h = Harness::new(32, 32);
    let definition = macros::Definition {
        version: 2,
        name: "UI target test".into(),
        steps: vec![macros::Command {
            id: 7,
            target: macros::Target::Start,
            step: macros::Step::SetName {
                name: "Macro layer".into(),
            },
        }],
    };
    let path = directory.path().join("test.efmacro.json");
    std::fs::write(&path, serde_json::to_vec(&definition).unwrap()).unwrap();
    h.app.saved_macros = vec![macros::Saved {
        path: path.clone(),
        definition,
    }];
    h.frames(3);
    h.click_label("記録");
    h.click_label("マクロを実行");
    h.click_label("UI target test");
    assert!(h.app.macro_run.is_some());
    h.click_label("実行");
    assert_eq!(h.app.doc.layers[0].name, "Macro layer");
    h.app.history.undo_document(&mut h.app.doc);
    assert_ne!(h.app.doc.layers[0].name, "Macro layer");
    h.frames(2);
    h.click_label("記録");
    h.click_label("マクロの手順を編集…");
    h.click_label("UI target test");
    h.click_label("手順を追加");
    h.click_label("保存");
    let edited: macros::Definition = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(edited.steps.len(), 2);
    assert_eq!(edited.steps[0].id, 7);
    assert_eq!(edited.steps[1].id, 8);
}

#[test]
fn guide_only_edits_do_not_add_timelapse_frames() {
    let directory = tempfile::tempdir().unwrap();
    let mut app = EfudeApp::default();
    app.doc = Document::new(64, 64);
    app.doc.guide = efude_canvas::GuideImage::fit_to_canvas(
        64,
        64,
        [255, 0, 255, 255].repeat(64 * 64),
        &app.doc,
    );
    let session =
        efude_io::timelapse::create_session(directory.path(), &app.doc, false, 720).unwrap();
    let id = app.history.document_id();
    app.timelapse_sessions.insert(
        id,
        timelapse::Recording {
            session: session.clone(),
            next_index: 1,
            frames_written: 0,
            last_content_revision: app.history.content_revision(),
            last_capture: std::time::Instant::now() - std::time::Duration::from_secs(2),
            recording: true,
            paused: false,
        },
    );
    let ctx = egui::Context::default();
    app.capture_timelapse_frame(&ctx, true, true);
    assert_eq!(app.timelapse_sessions[&id].next_index, 2);
    let mut guide = app.doc.guide.clone().unwrap();
    guide.opacity = 1.0;
    app.history.set_guide(&mut app.doc, Some(guide));
    app.timelapse_sessions.get_mut(&id).unwrap().last_capture -= std::time::Duration::from_secs(2);
    app.capture_timelapse_frame(&ctx, false, true);
    assert_eq!(app.timelapse_sessions[&id].next_index, 2);
    app.history.begin();
    app.history
        .record_pixel(&app.doc.layers[0], (4 * 64 + 4) * 4);
    app.doc.layers[0].pixels.set_pixel(4, 4, [0, 0, 0, 255]);
    app.history.commit();
    app.timelapse_sessions.get_mut(&id).unwrap().last_capture = std::time::Instant::now();
    app.capture_timelapse_frame(&ctx, false, true);
    assert_eq!(app.timelapse_sessions[&id].next_index, 3);
    drop(app); // The recording worker flushes its accepted frames on shutdown.
    assert_eq!(efude_io::timelapse::frame_paths(&session).unwrap().len(), 2);
    for path in efude_io::timelapse::frame_paths(&session).unwrap() {
        let pixel = image::open(path).unwrap().to_rgb8().get_pixel(32, 32).0;
        assert!(
            pixel.iter().all(|channel| *channel > 245),
            "guide leaked: {pixel:?}"
        );
    }
}

#[test]
fn brush_paints_along_the_drag() {
    let mut h = Harness::new(400, 300);
    h.use_tool(Tool::Brush);
    h.app.selected_brush = 0;
    h.app.size = 8.0;
    h.drag(&[v(60.0, 150.0), v(340.0, 150.0)]);
    for x in [80, 200, 320] {
        assert!(h.pixel(x, 150)[3] > 150, "x {x}: {:?}", h.pixel(x, 150));
    }
    assert_eq!(h.pixel(200, 100)[3], 0);
}

#[test]
fn eraser_removes_paint() {
    let mut h = Harness::new(400, 300);
    h.fill_rect(0, 0, 400, 300, [200, 30, 30, 255]);
    h.use_tool(Tool::Eraser);
    h.app.size = 16.0;
    h.drag(&[v(60.0, 150.0), v(340.0, 150.0)]);
    assert!(h.pixel(200, 150)[3] < 40, "{:?}", h.pixel(200, 150));
    assert_eq!(h.pixel(200, 60)[3], 255);
}

#[test]
fn blur_softens_an_edge() {
    let mut h = Harness::new(400, 300);
    h.fill_rect(0, 0, 200, 300, [220, 30, 30, 255]);
    h.fill_rect(200, 0, 400, 300, [30, 30, 220, 255]);
    h.use_tool(Tool::Blur);
    h.app.size = 30.0;
    h.drag(&[v(200.0, 60.0), v(200.0, 240.0)]);
    let p = h.pixel(198, 150);
    assert!(p[2] > 60 && p[0] < 210, "{p:?}");
}

#[test]
fn smudge_drags_colour() {
    let mut h = Harness::new(400, 300);
    h.fill_rect(0, 0, 400, 300, [240, 240, 240, 255]);
    h.fill_rect(0, 0, 150, 300, [220, 30, 30, 255]);
    h.use_tool(Tool::Smudge);
    h.app.size = 24.0;
    h.drag(&[v(100.0, 150.0), v(260.0, 150.0)]);
    let p = h.pixel(170, 150);
    assert!(p[1] < 220, "no red dragged: {p:?}");
}

#[test]
fn fill_fills_the_clicked_region_only() {
    let mut h = Harness::new(400, 300);
    h.fill_rect(198, 0, 202, 300, [0, 0, 0, 255]);
    h.use_tool(Tool::Fill);
    h.app.color = [20, 160, 60, 255];
    h.click(v(100.0, 100.0));
    assert_eq!(h.pixel(100, 100), [20, 160, 60, 255]);
    assert_eq!(h.pixel(300, 100)[3], 0);
}

#[test]
fn paint_precision_point_tools_target_the_pixel_under_the_cursor() {
    for tool in [
        Tool::Eyedropper,
        Tool::Fill,
        Tool::MagicWand,
        Tool::ColorRange,
    ] {
        let mut h = Harness::new(40, 32);
        h.app.show_grid = true;
        h.app.grid_snap = true;
        h.app.grid_size = 8;
        h.app.flip_x = true;
        h.app.view_rotation = 15.;
        let ink = [240, 100, 20, 255];
        h.fill_rect(21, 15, 22, 16, ink);
        h.use_tool(tool);
        h.click(v(21.85, 15.75));
        match tool {
            Tool::Eyedropper => assert_eq!(h.app.color, ink),
            Tool::Fill => {
                assert_eq!(h.pixel(21, 15), [0, 0, 0, 255]);
                assert_eq!(h.pixel(22, 16), [0; 4]);
                h.app.undo();
                assert_eq!(h.pixel(21, 15), ink);
            }
            _ => {
                assert!(h.selected(21, 15));
                assert!(!h.selected(22, 16));
            }
        }
    }
}

#[test]
fn paint_precision_fill_ignores_margins_and_reaches_the_last_pixel() {
    let mut h = Harness::new(64, 24);
    h.app.zoom = 0.6;
    h.use_tool(Tool::Fill);
    for p in [v(-1., 12.), v(32., -0.1), v(64.1, 12.), v(32., 24.1)] {
        h.click(p);
        assert_eq!(h.app.history.undo_len(), 0, "outside paper: {p:?}");
    }
    h.click(v(63.9, 23.9));
    assert_eq!(h.pixel(63, 23), [0, 0, 0, 255]);
    assert_eq!(h.app.history.undo_len(), 1);
}

#[test]
fn paint_precision_hsv_matches_srgb_and_keeps_hue_in_shadows() {
    let mut h = Harness::new(100, 80);
    h.app.color[3] = 93;
    h.app.set_picker_hsv(0., 0., 0.5);
    assert_eq!(h.app.color, [128, 128, 128, 93]);
    h.app.set_picker_hsv(30. / 360., 1., 1.);
    assert_eq!(h.app.color, [255, 128, 0, 93]);
    h.app.set_picker_hsv(0.37, 0.75, 0.01);
    h.frames(6);
    assert_eq!(h.app.picker_hsv.h, 0.37);
    assert_eq!(h.app.picker_hsv.s, 0.75);
}

#[test]
fn paint_precision_compact_workspace_keeps_the_first_layer_and_brush_controls_visible() {
    let mut h = Harness::new(64, 48);
    EfudeApp::install_system_font(&h.ctx);
    for english in [false, true] {
        h.app.language_english = english;
        for size in [v(900., 600.), SCREEN] {
            for _ in 0..4 {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                    ..Default::default()
                };
                h.shapes = h.ctx.run(input, |ctx| h.app.update_ui(ctx)).shapes;
            }
            let row = h.app.layer_rows[0].1;
            assert!(
                row.bottom() <= size.y - 6. && row.right() <= size.x,
                "{size:?}, english={english}: {row:?}"
            );
            let value = h.label_rect("5").expect("stabilization value");
            assert!(value.bottom() < size.y, "{size:?}: {value:?}");
            if size == SCREEN {
                let palette = h
                    .label_rect(if english { "Palette" } else { "パレット" })
                    .unwrap();
                assert!(palette.bottom() + 26. < size.y * 0.56, "{palette:?}");
            }
        }
    }
}

#[test]
fn eyedropper_picks_the_clicked_colour() {
    let mut h = Harness::new(400, 300);
    h.fill_rect(80, 80, 120, 120, [10, 200, 90, 255]);
    h.use_tool(Tool::Eyedropper);
    h.app.eyedropper_radius = 0;
    h.click(v(100.0, 100.0));
    assert_eq!(h.app.color, [10, 200, 90, 255]);
}

#[test]
fn move_translates_the_layer() {
    let mut h = Harness::new(400, 300);
    h.fill_rect(90, 90, 110, 110, [0, 0, 255, 255]);
    h.use_tool(Tool::Move);
    h.drag(&[v(100.0, 100.0), v(150.0, 130.0)]);
    assert_eq!(h.pixel(150, 130)[3], 255, "block did not arrive");
    assert_eq!(h.pixel(95, 95)[3], 0, "block did not leave");
}

#[test]
fn pan_moves_the_view_even_off_the_picture() {
    let mut h = Harness::new(400, 300);
    h.use_tool(Tool::Pan);
    let (rect, scale) = h.app.canvas_screen.unwrap();
    // Start below the picture, on the empty canvas area.
    let start = Pos2::new(rect.center().x, rect.bottom() + 20.0);
    let before = h.app.navigator_center;
    let path: Vec<Pos2> = (0..=10)
        .map(|i| start + Vec2::new(8.0 * i as f32, -6.0 * i as f32))
        .collect();
    h.drag_screen(&path, egui::PointerButton::Primary);
    let moved = before - h.app.navigator_center;
    assert!(
        (moved - Vec2::new(80.0, -60.0) / scale).length() < 1.5,
        "{moved:?}"
    );
}

#[test]
fn middle_button_pans_with_any_tool() {
    let mut h = Harness::new(400, 300);
    h.use_tool(Tool::Brush);
    let (rect, _) = h.app.canvas_screen.unwrap();
    let before = h.app.navigator_center;
    let path: Vec<Pos2> = (0..=10)
        .map(|i| rect.center() + Vec2::new(6.0 * i as f32, 0.0))
        .collect();
    h.drag_screen(&path, egui::PointerButton::Middle);
    assert!((before - h.app.navigator_center).x > 20.0);
    assert!(
        h.app.doc.layers[0].pixels.tile_keys().is_empty(),
        "middle drag painted"
    );
}

#[test]
fn rectangle_and_ellipse_select() {
    let mut h = Harness::new(400, 300);
    h.use_tool(Tool::RectangleSelect);
    h.drag(&[v(100.0, 100.0), v(200.0, 180.0)]);
    assert!(h.selected(150, 140) && !h.selected(250, 140) && !h.selected(150, 60));
    h.use_tool(Tool::EllipseSelect);
    h.drag(&[v(100.0, 100.0), v(300.0, 200.0)]);
    assert!(h.selected(200, 150) && !h.selected(105, 105));
}

#[test]
fn lasso_and_polygon_select() {
    let mut h = Harness::new(400, 300);
    h.use_tool(Tool::LassoSelect);
    h.drag(&[
        v(100.0, 100.0),
        v(300.0, 100.0),
        v(200.0, 250.0),
        v(100.0, 100.0),
    ]);
    assert!(h.selected(200, 150) && !h.selected(120, 230));
    h.app.change_selection(|selection, _, _| selection.clear());
    h.use_tool(Tool::PolygonSelect);
    for p in [
        v(50.0, 50.0),
        v(150.0, 50.0),
        v(150.0, 150.0),
        v(50.0, 150.0),
    ] {
        h.click(p);
    }
    h.key(egui::Key::Enter, true);
    h.key(egui::Key::Enter, false);
    assert!(h.selected(100, 100), "polygon not selected");
    assert!(!h.selected(250, 100));
}

#[test]
fn magic_wand_and_color_range() {
    let mut h = Harness::new(400, 300);
    h.fill_rect(50, 50, 120, 120, [200, 0, 0, 255]);
    h.fill_rect(250, 50, 320, 120, [200, 0, 0, 255]);
    h.use_tool(Tool::MagicWand);
    h.click(v(80.0, 80.0));
    assert!(h.selected(80, 80) && !h.selected(280, 80) && !h.selected(180, 80));
    h.use_tool(Tool::ColorRange);
    h.click(v(80.0, 80.0));
    assert!(h.selected(80, 80) && h.selected(280, 80) && !h.selected(180, 80));
}

#[test]
fn selection_brush_paints_selection() {
    let mut h = Harness::new(400, 300);
    h.use_tool(Tool::SelectionBrush);
    h.app.size = 20.0;
    h.drag(&[v(60.0, 150.0), v(340.0, 150.0)]);
    assert!(h.selected(200, 150) && !h.selected(200, 60));
}

#[test]
fn rulers_draw_straight_lines_ellipses_and_curves() {
    let mut h = Harness::new(400, 300);
    h.app.brushes[0].stabilization = 15;
    h.app.brushes[0].pull_distance = 40.;
    h.app.size = 6.0;
    h.use_tool(Tool::Line);
    // A wobbly drag still gives a straight line from start to end.
    h.drag(&[v(50.0, 50.0), v(120.0, 90.0), v(350.0, 50.0)]);
    assert!(h.pixel(200, 50)[3] > 100, "line missing");
    assert_eq!(h.pixel(120, 90)[3], 0, "line followed the pointer");
    h.use_tool(Tool::EllipseRuler);
    h.drag(&[v(100.0, 150.0), v(300.0, 250.0)]);
    assert!(
        h.pixel(200, 150)[3] > 100 || h.pixel(200, 151)[3] > 100,
        "ellipse top missing"
    );
    assert_eq!(h.pixel(200, 200)[3], 0, "ellipse filled");
    h.use_tool(Tool::BezierRuler);
    for p in [
        v(20.0, 280.0),
        v(20.0, 200.0),
        v(380.0, 200.0),
        v(380.0, 280.0),
    ] {
        h.click(p);
    }
    let painted: u32 = (0..300).map(|y| h.pixel(200, y)[3] as u32).sum();
    assert!(painted > 200, "bezier curve missing");
    assert!(h.app.stroke_log.strokes.is_empty());
}

#[test]
fn perspective_ruler_uses_the_vanishing_point() {
    let mut h = Harness::new(400, 300);
    h.app.size = 6.0;
    h.use_tool(Tool::PerspectiveRuler);
    h.app.setting_vanishing_point = true;
    h.click(v(200.0, 20.0));
    assert_eq!(h.app.perspective_points, vec![(200, 20)]);
    assert_eq!(h.pixel(200, 20)[3], 0, "setting the point painted a dot");
    h.drag(&[v(200.0, 280.0), v(200.0, 200.0)]);
    assert!(
        h.pixel(200, 100)[3] > 100,
        "line to vanishing point missing"
    );
    assert!(h.app.stroke_log.strokes.is_empty());
}

#[test]
fn tool_keys_tap_to_switch_and_hold_to_borrow() {
    let mut h = Harness::new(400, 300);
    h.use_tool(Tool::Brush);
    // Tap: switch for good.
    h.key(egui::Key::Num3, true);
    h.key(egui::Key::Num3, false);
    h.frames(2);
    assert!(h.app.tool == Tool::Fill);
    h.key(egui::Key::Num1, true);
    h.key(egui::Key::Num1, false);
    assert!(h.app.tool == Tool::Brush);
    // Hold Space: hand while held, then back.
    h.key(egui::Key::Space, true);
    assert!(h.app.tool == Tool::Pan);
    h.key(egui::Key::Space, false);
    h.frames(2);
    assert!(h.app.tool == Tool::Brush);
}

#[test]
fn undo_and_redo_buttons_work() {
    let mut h = Harness::new(400, 300);
    h.use_tool(Tool::Brush);
    h.app.size = 8.0;
    h.drag(&[v(60.0, 150.0), v(340.0, 150.0)]);
    assert!(h.pixel(200, 150)[3] > 150);
    let [undo, redo] = h.app.history_buttons;
    h.click_screen(undo.center());
    assert_eq!(h.pixel(200, 150)[3], 0, "undo button did nothing");
    h.click_screen(redo.center());
    assert!(h.pixel(200, 150)[3] > 150, "redo button did nothing");
}

#[test]
fn layer_mask_inversion_preserves_sparse_tiles_and_history() {
    let (width, height) = (513, 257);
    let mut h = Harness::new(width, height);
    h.app.language_english = true;
    // Give the layer controls a full-height pane so the mask buttons are visible.
    h.app.workspace = egui_dock::DockState::new(vec![layout::Pane::Canvas]);
    h.app.workspace.main_surface_mut().split_right(
        egui_dock::NodeIndex::root(),
        0.6,
        vec![layout::Pane::Layers],
    );
    h.frames(2);
    h.click_label("+ Layer Mask");
    assert!(
        h.app.doc.layers[0]
            .mask
            .as_ref()
            .unwrap()
            .tile_keys()
            .is_empty(),
        "a new mask starts as sparse white tiles"
    );
    let values = |h: &Harness| {
        let mask = h.app.doc.layers[0].mask.as_ref().unwrap();
        (0..height)
            .flat_map(|y| (0..width).map(move |x| mask.pixel_or_tile_default(x, y, [255; 4])[0]))
            .collect::<Vec<_>>()
    };
    let white = vec![255; (width * height) as usize];
    let black = vec![0; (width * height) as usize];
    assert!(values(&h) == white, "mask should be entirely white");
    h.click_label("Invert Mask");
    assert!(values(&h) == black, "every sparse tile must become black");
    h.click_label("Invert Mask");
    assert!(values(&h) == white, "inverting twice restores the mask");
    h.app.undo();
    assert!(values(&h) == black, "mask should be entirely black");
    h.app.redo();
    assert!(values(&h) == white, "mask should be entirely white");

    // Return to the sparse new mask before drawing into two of its tiles.
    h.app.undo();
    h.app.undo();
    assert!(
        h.app.doc.layers[0]
            .mask
            .as_ref()
            .unwrap()
            .tile_keys()
            .is_empty()
    );
    // A real mask stroke leaves partial coverage in an allocated tile,
    // while the other tiles keep their original white values.
    h.app.editing_mask = true;
    h.use_tool(Tool::Brush);
    h.app.size = 12.0;
    h.drag(&[v(245.0, 100.0), v(270.0, 100.0)]);
    let painted = values(&h);
    assert!(painted.iter().any(|&value| value < 255));
    assert!(painted.iter().any(|&value| value > 0 && value < 255));
    let inverted = painted.iter().map(|&value| 255 - value).collect::<Vec<_>>();
    h.click_label("Invert Mask");
    assert!(
        values(&h) == inverted,
        "inverted coverage must match exactly"
    );
    h.click_label("Invert Mask");
    assert!(
        values(&h) == painted,
        "painted coverage must be restored exactly"
    );
    h.app.undo();
    assert!(
        values(&h) == inverted,
        "inverted coverage must match exactly"
    );
    h.app.redo();
    assert!(
        values(&h) == painted,
        "painted coverage must be restored exactly"
    );
}

#[test]
fn new_document_replaces_the_picture() {
    let mut h = Harness::new(400, 300);
    h.fill_rect(0, 0, 400, 300, [200, 30, 30, 255]);
    h.app.canvas_width_input = 640;
    h.app.canvas_height_input = 480;
    h.app.history = History::default();
    assert!(h.app.new_document());
    h.frames(2);
    assert_eq!((h.app.doc.width, h.app.doc.height), (640, 480));
    assert!(h.app.doc.layers[0].pixels.tile_keys().is_empty());
}

#[test]
fn every_edit_can_be_undone() {
    let mut h = Harness::new(400, 300);
    h.app.size = 8.0;
    // Brush.
    h.use_tool(Tool::Brush);
    h.drag(&[v(60.0, 150.0), v(340.0, 150.0)]);
    h.app.undo();
    h.frames(1);
    assert_eq!(h.pixel(200, 150)[3], 0, "brush undo");
    // Fill.
    h.use_tool(Tool::Fill);
    h.click(v(100.0, 100.0));
    assert_eq!(h.pixel(100, 100)[3], 255);
    h.app.undo();
    h.frames(1);
    assert_eq!(h.pixel(100, 100)[3], 0, "fill undo");
    // Line ruler.
    h.use_tool(Tool::Line);
    h.drag(&[v(50.0, 50.0), v(350.0, 50.0)]);
    assert!(h.pixel(200, 50)[3] > 100);
    h.app.undo();
    h.frames(1);
    assert_eq!(h.pixel(200, 50)[3], 0, "line undo");
    // Move.
    h.fill_rect(90, 90, 110, 110, [0, 0, 255, 255]);
    h.app.history = History::default();
    h.use_tool(Tool::Move);
    h.drag(&[v(100.0, 100.0), v(150.0, 130.0)]);
    h.app.undo();
    h.frames(1);
    assert_eq!(h.pixel(100, 100)[3], 255, "move undo");
    assert_eq!(h.pixel(150, 130)[3], 0, "move undo");
}

#[test]
fn selection_limits_painting() {
    let mut h = Harness::new(400, 300);
    h.use_tool(Tool::RectangleSelect);
    h.drag(&[v(100.0, 100.0), v(200.0, 200.0)]);
    h.use_tool(Tool::Brush);
    h.app.size = 10.0;
    h.drag(&[v(40.0, 150.0), v(360.0, 150.0)]);
    assert!(h.pixel(150, 150)[3] > 150, "inside not painted");
    assert_eq!(h.pixel(300, 150)[3], 0, "painted outside the selection");
}

#[test]
fn holding_the_eraser_key_erases_then_returns() {
    let mut h = Harness::new(400, 300);
    h.fill_rect(0, 0, 400, 300, [200, 30, 30, 255]);
    h.use_tool(Tool::Brush);
    h.app.size = 16.0;
    h.key(egui::Key::E, true);
    assert!(h.app.tool == Tool::Eraser);
    h.drag(&[v(60.0, 150.0), v(340.0, 150.0)]);
    h.key(egui::Key::E, false);
    h.frames(2);
    assert!(h.app.tool == Tool::Brush, "did not return to the brush");
    assert!(h.pixel(200, 150)[3] < 40, "did not erase");
}

#[test]
fn move_with_a_selection_moves_only_the_selection() {
    let mut h = Harness::new(400, 300);
    h.fill_rect(50, 50, 100, 100, [0, 0, 255, 255]);
    h.fill_rect(250, 50, 300, 100, [0, 200, 0, 255]);
    h.use_tool(Tool::RectangleSelect);
    h.drag(&[v(40.0, 40.0), v(110.0, 110.0)]);
    h.use_tool(Tool::Move);
    h.drag(&[v(75.0, 75.0), v(75.0, 175.0)]);
    assert_eq!(h.pixel(75, 175)[2], 255, "selection did not move");
    assert_eq!(h.pixel(75, 75)[3], 0, "selection left a copy");
    assert_eq!(
        h.pixel(275, 75),
        [0, 200, 0, 255],
        "unselected pixels moved"
    );
}

#[test]
fn copy_and_paste_places_a_copy_where_clicked() {
    let mut h = Harness::new(400, 300);
    h.fill_rect(50, 50, 100, 100, [0, 0, 255, 255]);
    h.use_tool(Tool::RectangleSelect);
    h.drag(&[v(50.0, 50.0), v(99.0, 99.0)]);
    h.app.copy_selection(false);
    let ctx = h.ctx.clone();
    h.app.paste_clipboard(&ctx);
    assert!(h.app.paste_preview.is_some());
    h.drag(&[v(200.0, 150.0), v(300.0, 200.0)]);
    h.click(v(300.0, 200.0));
    assert!(h.app.paste_preview.is_none(), "paste was not committed");
    assert_eq!(h.pixel(75, 75)[2], 255, "original lost");
    let copied: u32 = (0..300)
        .flat_map(|y| (150..400).map(move |x| (x, y)))
        .filter(|&(x, y)| h.pixel(x, y)[2] == 255)
        .count() as u32;
    assert!(copied > 1500, "copy not placed ({copied} px)");
}

#[test]
fn symmetry_mirrors_strokes() {
    let mut h = Harness::new(400, 300);
    h.app.symmetry_x = true;
    h.app.symmetry_center = Vec2::new(199.5, 149.5);
    h.use_tool(Tool::Brush);
    h.app.size = 8.0;
    h.drag(&[v(50.0, 100.0), v(150.0, 100.0)]);
    assert!(h.pixel(100, 100)[3] > 150 && h.pixel(299, 100)[3] > 150);
}

#[test]
fn locked_layers_are_not_painted() {
    let mut h = Harness::new(400, 300);
    h.app.doc.layers[0].locked = true;
    h.use_tool(Tool::Brush);
    h.app.size = 8.0;
    h.drag(&[v(60.0, 150.0), v(340.0, 150.0)]);
    assert_eq!(h.pixel(200, 150)[3], 0);
    h.use_tool(Tool::Fill);
    h.click(v(100.0, 100.0));
    assert_eq!(h.pixel(100, 100)[3], 0);
}

#[test]
fn wheel_zoom_keeps_the_point_under_the_pointer() {
    let mut h = Harness::new(400, 300);
    let target = v(100.0, 80.0);
    let pos = h.screen(target);
    h.move_to(pos);
    for _ in 0..6 {
        h.frame_with(vec![egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: Vec2::new(0.0, 60.0),
            modifiers: egui::Modifiers::NONE,
        }]);
    }
    h.frames(20);
    assert!(h.app.zoom > 1.2, "no zoom: {}", h.app.zoom);
    assert!(
        (h.screen(target) - pos).length() < 3.0,
        "point drifted {:?} {:?}",
        h.screen(target),
        pos
    );
}

#[test]
fn stays_dark_with_a_light_os_theme() {
    let mut h = Harness::new(100, 100);
    for _ in 0..3 {
        h.time += 0.1;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SCREEN)),
            system_theme: Some(egui::Theme::Light),
            time: Some(h.time),
            ..Default::default()
        };
        let app = &mut h.app;
        let _ = h.ctx.run(input, |ctx| app.update_ui(ctx));
    }
    let style = h.ctx.style();
    assert!(style.visuals.dark_mode);
    assert!(style.visuals.text_color().r() > 220);
}

#[test]
fn delete_key_clears_the_selection_and_escape_cancels_points() {
    let mut h = Harness::new(400, 300);
    h.fill_rect(0, 0, 400, 300, [200, 30, 30, 255]);
    h.app.history = History::default();
    h.use_tool(Tool::RectangleSelect);
    h.drag(&[v(100.0, 100.0), v(200.0, 200.0)]);
    h.key(egui::Key::Delete, true);
    h.key(egui::Key::Delete, false);
    assert_eq!(h.pixel(150, 150)[3], 0, "selection not cleared");
    assert_eq!(h.pixel(300, 150)[3], 255, "cleared outside the selection");
    h.app.undo();
    assert_eq!(h.pixel(150, 150)[3], 255, "delete not undoable");
    h.use_tool(Tool::PolygonSelect);
    h.click(v(50.0, 50.0));
    h.click(v(150.0, 50.0));
    h.key(egui::Key::Escape, true);
    h.key(egui::Key::Escape, false);
    assert!(h.app.selection_points.is_empty());
}

#[test]
fn quick_mask_paints_a_selection() {
    let mut h = Harness::new(400, 300);
    h.use_tool(Tool::QuickMask);
    h.app.size = 20.0;
    h.drag(&[v(60.0, 150.0), v(340.0, 150.0)]);
    assert!(h.selected(200, 150) && !h.selected(200, 60));
}

#[test]
fn rotated_view_turns_the_canvas_and_input_follows() {
    let mut h = Harness::new(400, 300);
    h.app.view_rotation = 90.0;
    h.frames(2);
    // The long side of the picture is now vertical on screen.
    let (top_left, top_right) = (h.screen(v(0.0, 0.0)), h.screen(v(400.0, 0.0)));
    assert!((top_right.x - top_left.x).abs() < 1.0 && (top_right.y - top_left.y).abs() > 100.0);
    // A horizontal drag on screen paints a vertical line in the picture.
    h.use_tool(Tool::Brush);
    h.app.size = 8.0;
    let (rect, _) = h.app.canvas_screen.unwrap();
    let path: Vec<Pos2> = (0..=30)
        .map(|i| rect.center() + Vec2::new(-80.0 + 160.0 * i as f32 / 30.0, 0.0))
        .collect();
    h.drag_screen(&path, egui::PointerButton::Primary);
    let column: u32 = (0..300).map(|y| h.pixel(200, y)[3] as u32).sum();
    let row: u32 = (0..400).map(|x| h.pixel(x, 150)[3] as u32).sum();
    assert!(column > row * 3, "column {column} row {row}");
    // Panning follows the pointer on the rotated view.
    h.use_tool(Tool::Pan);
    let grip = v(100.0, 100.0);
    let start = h.screen(grip);
    let path: Vec<Pos2> = (0..=10)
        .map(|i| start + Vec2::new(6.0 * i as f32, 3.0 * i as f32))
        .collect();
    h.drag_screen(&path, egui::PointerButton::Primary);
    assert!((h.screen(grip) - (start + Vec2::new(60.0, 30.0))).length() < 2.0);
}

#[test]
fn flipped_view_mirrors_the_canvas() {
    let mut h = Harness::new(400, 300);
    h.app.flip_x = true;
    h.frames(2);
    assert!(h.screen(v(0.0, 0.0)).x > h.screen(v(400.0, 0.0)).x);
    h.use_tool(Tool::Brush);
    h.app.size = 8.0;
    h.drag(&[v(50.0, 60.0), v(150.0, 60.0)]);
    assert!(h.pixel(100, 60)[3] > 150 && h.pixel(300, 60)[3] == 0);
}

// ---- Manga ----------------------------------------------------------------

/// A small manga page (100 dpi) so the tests stay fast.
fn manga_harness() -> Harness {
    let mut h = Harness::new(200, 200);
    let spec = efude_comic::PageSpec {
        trim_mm: [100.0, 140.0],
        bleed_mm: 3.0,
        inner_margins_mm: [15.0, 15.0, 12.0, 10.0],
        dpi: 100.0,
        binding: efude_comic::Binding::Right,
        right_page: false,
    };
    h.app.history = History::default();
    assert!(h.app.new_comic_document(&spec));
    h.frames(3);
    h
}

fn composite_alpha(h: &Harness, x: u32, y: u32) -> [u8; 4] {
    let pixels = efude_canvas::composite(&h.app.doc);
    let i = ((y * h.app.doc.width + x) * 4) as usize;
    [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
}

#[test]
fn manga_page_panels_split_by_dragging_and_undo() {
    let mut h = manga_harness();
    let comic = h.app.comic_doc().expect("comic data stored");
    let g = comic.page.geometry();
    assert_eq!(
        (h.app.doc.width, h.app.doc.height),
        (g.canvas_width, g.canvas_height)
    );
    h.app.create_panel(None);
    h.frames(2);
    assert_eq!(h.app.comic_doc().unwrap().layout.panels.len(), 1);
    let [min, max] = g.inner;
    let mid = (min + max) * 0.5;
    // Split with the tool: a level drag across the panel.
    h.use_tool(Tool::PanelSplit);
    h.drag(&[v(min.x - 20.0, mid.y), v(max.x + 20.0, mid.y + 1.0)]);
    let comic = h.app.comic_doc().unwrap();
    assert_eq!(comic.layout.panels.len(), 2, "{}", h.app.status);
    // The gap between the rows is the vertical gutter.
    let bottom_of_top = comic.layout.panels[0]
        .polygon
        .iter()
        .map(|p| p.y)
        .fold(f32::MIN, f32::max);
    let top_of_bottom = comic.layout.panels[1]
        .polygon
        .iter()
        .map(|p| p.y)
        .fold(f32::MAX, f32::min);
    assert!((top_of_bottom - bottom_of_top - comic.layout.gutter_vertical).abs() < 1.5);
    // Drawing in the first panel is clipped at its edge.
    let first = &comic.layout.panels[0];
    let drawing = h
        .app
        .doc
        .layers
        .iter()
        .position(|l| l.parent_id == Some(first.folder_id) && !l.locked)
        .unwrap();
    h.app.selected_layer = drawing;
    h.use_tool(Tool::Brush);
    h.app.size = 6.0;
    h.drag(&[v(mid.x - 30.0, mid.y - 60.0), v(mid.x - 30.0, mid.y + 60.0)]);
    let above = composite_alpha(&h, (mid.x - 30.0) as u32, (mid.y - 40.0) as u32);
    let gap = composite_alpha(&h, (mid.x - 30.0) as u32, mid.y as u32);
    assert!(above[0] < 80, "stroke inside the panel: {above:?}");
    assert!(gap[0] > 200, "stroke must not show in the gutter: {gap:?}");
    // The border is drawn inside the panel edge.
    let edge = composite_alpha(&h, (min.x + 1.0) as u32, (min.y + 20.0) as u32);
    assert!(edge[0] < 80, "border: {edge:?}");
    // Undo the stroke and the split.
    let [undo, _] = h.app.history_buttons;
    h.click_screen(undo.center());
    h.click_screen(undo.center());
    assert_eq!(h.app.comic_doc().unwrap().layout.panels.len(), 1);
    let folder = h
        .app
        .doc
        .layers
        .iter()
        .find(|l| l.id == first.folder_id)
        .unwrap();
    let mask = folder.mask.as_ref().unwrap();
    assert_eq!(
        mask.pixel((mid.x - 30.0) as u32, mid.y as u32)[0],
        255,
        "undo restores the panel shape"
    );
}

#[test]
fn manga_grid_split_reads_from_the_binding() {
    let mut h = manga_harness();
    h.app.create_panel(None);
    assert!(h.app.grid_split_panel(2, 2));
    let comic = h.app.comic_doc().unwrap();
    assert_eq!(comic.layout.panels.len(), 4);
    // Right-bound: the panel kept by the split (read first) is top right.
    let centre = |i: usize| {
        let p = &comic.layout.panels[i].polygon;
        p.iter().fold(glam::Vec2::ZERO, |a, &b| a + b) / p.len() as f32
    };
    assert!(centre(0).x > centre(1).x && centre(0).y < centre(2).y);
    // Folders: one per panel, each with a drawing and a locked border layer.
    let folders = h
        .app
        .doc
        .layers
        .iter()
        .filter(|l| l.kind == LayerKind::Folder)
        .count();
    assert_eq!(folders, 4);
}

#[test]
fn manga_tone_shows_dots_and_lines_leave_the_centre_clear() {
    let mut h = manga_harness();
    h.app.create_panel(None);
    let [min, max] = h.app.comic_doc().unwrap().page.geometry().inner;
    let settings = ToneSettings {
        lines_per_inch: 20.0,
        ..ToneSettings::default()
    };
    h.app.tone_fill(settings, 0.4);
    h.frames(2);
    assert!(h.app.doc.layers[h.app.selected_layer].tone.is_some());
    let pixels = efude_canvas::composite(&h.app.doc);
    let w = h.app.doc.width;
    let (mut dark, mut light) = (0, 0);
    for y in (min.y as u32 + 10)..(min.y as u32 + 60) {
        for x in (min.x as u32 + 10)..(min.x as u32 + 60) {
            let r = pixels[((y * w + x) * 4) as usize];
            if r < 60 {
                dark += 1;
            } else if r > 200 {
                light += 1;
            }
        }
    }
    assert!(
        dark > 300 && light > 300,
        "halftone: {dark} dark, {light} light"
    );
    // Outside the panel there is no tone.
    let outside = composite_alpha(&h, 3, 3);
    assert!(outside[0] > 240);

    // Focus lines on their own layer.
    h.app.open_effect_dialog(comic::EffectKind::Focus);
    h.app.comic_ui.focus.length_jitter = 0.0;
    h.app.draw_effect_lines(comic::EffectKind::Focus);
    let layer = &h.app.doc.layers[h.app.selected_layer];
    assert!(layer.name.contains("集中線"));
    let centre = (min + max) * 0.5;
    assert_eq!(layer.pixels.pixel(centre.x as u32, centre.y as u32)[3], 0);
    let edge: u32 = (min.x as u32..max.x as u32)
        .map(|x| layer.pixels.pixel(x, min.y as u32 + 3)[3] as u32)
        .sum();
    assert!(edge > 255 * 10, "lines reach the edge: {edge}");
    // Redrawing replaces the lines instead of adding a layer.
    let layers = h.app.doc.layers.len();
    h.app.comic_ui.focus.seed += 1;
    h.app.draw_effect_lines(comic::EffectKind::Focus);
    assert_eq!(h.app.doc.layers.len(), layers);
}

#[test]
fn manga_menu_opens_page_setup() {
    let mut h = Harness::new(200, 200);
    h.app.comic_ui.setup_open = true;
    h.frames(2);
    assert!(h.app.comic_ui.setup_open);
    // Without a manga page the split tool does nothing and says why.
    h.use_tool(Tool::PanelSplit);
    h.drag(&[v(20.0, 100.0), v(180.0, 100.0)]);
    assert!(h.app.comic_doc().is_none());
}

/// Frame times of large strokes on a B5 350 dpi page (run with
/// `cargo test --release -p efude-ui perf_ -- --ignored --nocapture`).
#[test]
#[ignore]
fn perf_large_strokes() {
    let mut h = Harness::new(2598, 3661);
    // Something to mix with: a coloured band under the strokes.
    for y in 1400..2300 {
        for x in 0..2598 {
            let c = if (x / 200) % 2 == 0 {
                [200, 40, 40, 255]
            } else {
                [40, 60, 210, 255]
            };
            h.app.doc.layers[0].pixels.set_pixel(x, y, c);
        }
    }
    let only = std::env::var("EFUDE_PERF_ONLY").ok();
    let cases = [
        ("pen", Tool::Brush, 0usize),
        ("watercolor", Tool::Brush, 3),
        ("airbrush", Tool::Brush, 4),
        ("blender", Tool::Brush, 8),
        ("blur", Tool::Blur, 5),
        ("smudge", Tool::Smudge, 6),
    ];
    for (name, tool, brush) in cases {
        if only.as_deref().is_some_and(|o| !name.contains(o)) {
            continue;
        }
        h.use_tool(tool);
        h.app.selected_brush = brush;
        for size in [40.0, 150.0] {
            h.app.size = size;
            let path: Vec<Pos2> = (0..40)
                .map(|i| {
                    h.screen(v(
                        300.0 + i as f32 * 30.0,
                        1800.0 + (i as f32 * 0.2).sin() * 300.0,
                    ))
                })
                .collect();
            h.move_to(path[0]);
            h.button(true, egui::PointerButton::Primary);
            let start = std::time::Instant::now();
            let mut worst = std::time::Duration::ZERO;
            for &p in &path[1..] {
                let t = std::time::Instant::now();
                h.move_to(p);
                worst = worst.max(t.elapsed());
            }
            let total = start.elapsed();
            h.button(false, egui::PointerButton::Primary);
            eprintln!(
                "{name} size {size}: {:.1} ms/frame avg, worst {:.1} ms",
                total.as_secs_f64() * 1000.0 / (path.len() - 1) as f64,
                worst.as_secs_f64() * 1000.0
            );
        }
    }
}

#[test]
fn new_canvases_open_in_tabs() {
    let mut h = Harness::new(400, 300);
    h.use_tool(Tool::Brush);
    h.app.size = 8.0;
    h.drag(&[v(60.0, 150.0), v(340.0, 150.0)]);
    assert!(h.pixel(200, 150)[3] > 150);
    // A new canvas opens next to the painted one.
    h.app.canvas_width_input = 640;
    h.app.canvas_height_input = 480;
    assert!(h.app.new_document());
    h.frames(3);
    assert_eq!(h.app.tabs.slots.len(), 2);
    assert_eq!((h.app.doc.width, h.app.doc.height), (640, 480));
    assert_eq!(h.pixel(200, 150)[3], 0);
    h.drag(&[v(100.0, 100.0), v(500.0, 100.0)]);
    assert!(h.pixel(300, 100)[3] > 150);
    // Back to the first tab: its picture, size and undo history.
    h.app.switch_tab(0);
    h.frames(3);
    assert_eq!((h.app.doc.width, h.app.doc.height), (400, 300));
    assert!(h.pixel(200, 150)[3] > 150);
    let [undo, _] = h.app.history_buttons;
    h.click_screen(undo.center());
    assert_eq!(h.pixel(200, 150)[3], 0, "undo works per tab");
    h.app.switch_tab(1);
    h.frames(2);
    assert!(h.pixel(300, 100)[3] > 150, "second tab kept its stroke");
    // Undo restored the first tab to its initial state; only the second has changes.
    h.app.tabs.confirm_close = None;
    assert_eq!(h.app.dirty_tabs(), vec![1]);
    h.app.close_tab_now(1);
    h.frames(2);
    assert_eq!(h.app.tabs.slots.len(), 1);
    assert_eq!((h.app.doc.width, h.app.doc.height), (400, 300));
    // An untouched canvas is reused instead of piling up tabs.
    h.app.close_tab_now(0);
    h.frames(1);
    assert!(h.app.new_document());
    assert_eq!(h.app.tabs.slots.len(), 1);
}

#[test]
fn automatic_backup_covers_parked_and_active_tabs() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = Harness::new(96, 64);
    h.app.doc_path = Some(dir.path().join("first.efude"));
    h.app.history.begin();
    h.app.history.record_pixel(&h.app.doc.layers[0], 0);
    h.app.doc.layers[0]
        .pixels
        .set_pixel(0, 0, [10, 20, 30, 255]);
    h.app.history.commit();
    h.app.canvas_width_input = 96;
    h.app.canvas_height_input = 64;
    assert!(h.app.new_document());
    h.app.doc_path = Some(dir.path().join("second.efude"));
    h.app.history.begin();
    h.app.history.record_pixel(&h.app.doc.layers[0], 0);
    h.app.doc.layers[0]
        .pixels
        .set_pixel(0, 0, [40, 50, 60, 255]);
    h.app.history.commit();

    assert_eq!(h.app.queue_dirty_tab_backups(&h.ctx).unwrap(), 2);
    drop(h); // The I/O worker completes queued saves before it stops.

    let backup_dir = dir.path().join(".efude-backups");
    let mut backups = std::fs::read_dir(&backup_dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect::<Vec<_>>();
    backups.sort();
    assert_eq!(backups.len(), 2);
    let first = backups.iter().find(|path| {
        path.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("first.")
    });
    let second = backups.iter().find(|path| {
        path.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("second.")
    });
    assert_eq!(
        efude_io::load(first.unwrap()).unwrap().layers[0]
            .pixels
            .pixel(0, 0),
        [10, 20, 30, 255]
    );
    assert_eq!(
        efude_io::load(second.unwrap()).unwrap().layers[0]
            .pixels
            .pixel(0, 0),
        [40, 50, 60, 255]
    );
}

#[test]
fn balloons_are_drawn_moved_and_undone() {
    let mut h = Harness::new(600, 500);
    h.use_tool(Tool::Balloon);
    h.drag(&[v(150.0, 150.0), v(350.0, 300.0)]);
    let balloons = h.app.balloons();
    assert_eq!(balloons.len(), 1, "{}", h.app.status);
    let b = balloons[0].clone();
    assert!((b.center - glam::Vec2::new(250.0, 225.0)).length() < 3.0);
    let layer = h
        .app
        .doc
        .layers
        .iter()
        .position(|l| l.id == b.layer_id)
        .unwrap();
    let pixel = |h: &Harness, x, y| h.app.doc.layers[layer].pixels.pixel(x, y);
    assert_eq!(pixel(&h, 250, 225), [255, 255, 255, 255], "white fill");
    assert!(
        pixel(&h, 250, 151)[3] > 200 && pixel(&h, 250, 151)[0] < 80,
        "outline"
    );
    // Text goes in through the editor.
    let mut edited = b.clone();
    edited.text = "テスト".into();
    edited.style.vertical = true;
    h.app.update_balloon_for_test(edited);
    h.frames(2);
    // Drag the balloon to the right.
    h.drag(&[v(250.0, 225.0), v(330.0, 225.0)]);
    let moved = h.app.balloons()[0].clone();
    assert!((moved.center.x - 330.0).abs() < 3.0, "{:?}", moved.center);
    assert_eq!(pixel(&h, 190, 225)[3], 0, "old place cleared");
    assert_eq!(pixel(&h, 330, 225)[3], 255);
    // Undo the move.
    let [undo, _] = h.app.history_buttons;
    h.click_screen(undo.center());
    assert!((h.app.balloons()[0].center.x - 250.0).abs() < 3.0);
    assert_eq!(pixel(&h, 250, 225)[3], 255);
    // Plain text with the text tool.
    h.use_tool(Tool::Text);
    h.click(v(80.0, 420.0));
    assert_eq!(h.app.balloons().len(), 2);
    assert_eq!(h.app.balloons()[1].shape, efude_comic::BalloonShape::None);
}

#[test]
fn books_create_pages_and_export_for_print() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = Harness::new(200, 200);
    let spec = efude_comic::PageSpec {
        trim_mm: [100.0, 140.0],
        bleed_mm: 3.0,
        inner_margins_mm: [15.0, 15.0, 12.0, 10.0],
        dpi: 100.0,
        binding: efude_comic::Binding::Right,
        right_page: false,
    };
    h.app
        .create_book(dir.path(), "テスト", 3, spec.clone())
        .unwrap();
    let book_path = dir.path().join("テスト.efudebook");
    assert!(book_path.exists());
    for n in 1..=3 {
        assert!(dir.path().join(format!("{n:03}.efude")).exists());
    }
    // Pages alternate sides: the binding margin moves.
    let page2 = efude_io::load(&dir.path().join("002.efude")).unwrap();
    let comic: comic::ComicDoc = serde_json::from_str(&page2.metadata["comic"]).unwrap();
    assert!(comic.page.right_page);
    // Mark page 1 so the export can be checked.
    let mut page1 = efude_io::load(&dir.path().join("001.efude")).unwrap();
    for y in 100..140 {
        for x in 100..140 {
            page1.layers[0].pixels.set_pixel(x, y, [0, 0, 0, 255]);
        }
    }
    efude_io::save(&dir.path().join("001.efude"), &page1).unwrap();
    let out = dir.path().join("out");
    let options = efude_comic::ExportOptions {
        area: efude_comic::book::ExportArea::Trim,
        color: efude_comic::book::ExportColor::Monochrome,
        threshold: 128,
        spreads: false,
    };
    book::export_for_test(&book_path, &out, options).unwrap();
    let first = image::open(out.join("001.png")).unwrap().to_rgba8();
    let g = spec.geometry();
    assert_eq!(
        first.width(),
        (g.trim[1].x.round() - g.trim[0].x.round()) as u32
    );
    let trim_x = g.trim[0].x.round() as u32;
    let trim_y = g.trim[0].y.round() as u32;
    assert_eq!(
        first.get_pixel(120 - trim_x, 120 - trim_y).0,
        [0, 0, 0, 255]
    );
    // Only black and white, and a page number somewhere in the bottom margin.
    assert!(first.pixels().all(|p| p.0[0] == 0 || p.0[0] == 255));
    let bottom = (g.inner[1].y.round() as u32 - trim_y)..first.height();
    let ink = bottom
        .flat_map(|y| (0..first.width()).map(move |x| (x, y)))
        .filter(|&(x, y)| first.get_pixel(x, y).0[0] == 0)
        .count();
    if !efude_comic::text::system_fonts().is_empty() {
        assert!(ink > 5, "page number drawn");
    }
    // Spreads: page 1 alone, then pages 2–3 side by side.
    let options = efude_comic::ExportOptions {
        spreads: true,
        area: efude_comic::book::ExportArea::WithMarks,
        ..options
    };
    book::export_for_test(&book_path, &out, options).unwrap();
    let spread = image::open(out.join("spread_002.png")).unwrap();
    let single = image::open(out.join("spread_001.png")).unwrap();
    assert_eq!(spread.width(), single.width());
    assert!(spread.width() > 2 * g.canvas_width);
}

#[test]
fn grain_images_paint_black_and_skip_white_and_transparent() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("grain.png");
    let mut image = image::RgbaImage::new(3, 1);
    image.put_pixel(0, 0, image::Rgba([0, 0, 0, 255]));
    image.put_pixel(1, 0, image::Rgba([255, 255, 255, 255]));
    image.put_pixel(2, 0, image::Rgba([0, 0, 0, 0]));
    image.save(&path).unwrap();
    let grain = load_grain_texture(&path).unwrap();
    assert_eq!(grain.coverage, vec![255, 0, 0]);
}

#[test]
fn grain_templates_load_and_tile() {
    for index in 0..GRAIN_TEMPLATES.len() {
        let grain = grain_template(index).expect("template decodes");
        assert_eq!((grain.width, grain.height), (512, 512));
        // Seamless: opposite edges are close to each other.
        let at = |x: u32, y: u32| grain.coverage[(y * 512 + x) as usize] as i32;
        let seam: i32 = (0..512).map(|y| (at(0, y) - at(511, y)).abs()).sum::<i32>() / 512;
        let inner: i32 = (0..512)
            .map(|y| (at(255, y) - at(256, y)).abs())
            .sum::<i32>()
            / 512;
        assert!(
            seam <= inner * 3 + 12,
            "template {index}: seam {seam}, inner {inner}"
        );
    }
}

#[test]
fn each_brush_tool_keeps_its_own_brush_and_settings() {
    let mut h = Harness::new(400, 300);
    h.use_tool(Tool::Brush);
    let pen = h.app.selected_brush;
    assert!(!matches!(
        h.app.brushes[pen].kind,
        BrushKind::Eraser | BrushKind::Blur | BrushKind::Smudge
    ));
    h.app.size = 12.0;
    h.frames(1);
    h.use_tool(Tool::Eraser);
    let eraser = h.app.selected_brush;
    assert!(matches!(h.app.brushes[eraser].kind, BrushKind::Eraser));
    // Eraser settings do not touch the pen.
    h.app.size = 40.0;
    h.app.brushes[eraser].antialias = 0;
    h.frames(1);
    h.use_tool(Tool::Brush);
    assert_eq!(h.app.selected_brush, pen);
    assert_eq!(h.app.size, 12.0);
    assert_eq!(h.app.brushes[pen].antialias, 2);
    h.use_tool(Tool::Eraser);
    assert_eq!(h.app.selected_brush, eraser);
    assert_eq!(h.app.size, 40.0);
    // Picking an eraser preset while the pen is active switches tools.
    h.use_tool(Tool::Brush);
    h.app.select_brush_preset(eraser);
    h.frames(1);
    assert_eq!(h.app.tool, Tool::Eraser);
    assert_eq!(h.app.selected_brush, eraser);
}

#[test]
fn the_eraser_ignores_pressure_by_default() {
    let brushes = efude_brush::defaults();
    let eraser = brushes
        .iter()
        .find(|brush| matches!(brush.kind, BrushKind::Eraser))
        .unwrap();
    assert_eq!(eraser.opacity_source, DynamicSource::None);
}

#[test]
fn selecting_a_tool_on_the_rail_opens_its_properties() {
    let mut h = Harness::new(400, 300);
    // Start with the tool panel closed.
    let location = h.app.workspace.find_tab(&layout::Pane::Tool).unwrap();
    h.app.workspace.remove_tab(location);
    h.frames(1);
    // The rail's buttons are the first column of icons; find the eraser's.
    let mut opened = false;
    for y in (40..800).step_by(6) {
        h.click_screen(Pos2::new(20.0, y as f32));
        if h.app.tool == Tool::Eraser {
            opened = h.app.workspace.find_tab(&layout::Pane::Tool).is_some();
            break;
        }
    }
    assert!(opened, "tool {:?}", h.app.tool);
}

#[test]
fn settling_is_a_brush_setting() {
    let mut h = Harness::new(400, 300);
    h.use_tool(Tool::Brush);
    let pen = h.app.selected_brush;
    h.app.brushes[pen].settle = false;
    h.app.size = 10.0;
    h.drag(&[v(60.0, 150.0), v(340.0, 150.0)]);
    assert!(h.app.pending_provisional.is_empty());
    assert!(h.pixel(200, 150)[3] > 150);
    h.use_tool(Tool::Eraser);
    assert!(h.app.brushes[h.app.selected_brush].settle);
}

#[test]
fn moving_a_selection_over_paint_neither_drags_nor_erases_it() {
    let mut h = Harness::new(400, 300);
    // A red square, a green bar in the way, and the move passes over it.
    h.fill_rect(40, 120, 80, 160, [220, 20, 20, 255]);
    h.fill_rect(150, 100, 170, 180, [0, 200, 0, 255]);
    h.use_tool(Tool::RectangleSelect);
    h.drag(&[v(35.0, 115.0), v(85.0, 165.0)]);
    h.use_tool(Tool::Move);
    h.drag(&[v(60.0, 140.0), v(160.0, 140.0), v(300.0, 140.0)]);
    // The green bar is where it was, whole.
    for y in [105, 140, 175] {
        assert_eq!(h.pixel(160, y), [0, 200, 0, 255], "bar at y {y}");
    }
    // The red square arrived without green in it, and left nothing behind.
    assert_eq!(h.pixel(280, 140), [220, 20, 20, 255]);
    assert_eq!(h.pixel(60, 140)[3], 0);
    // One undo restores the start.
    h.app.history.undo_document(&mut h.app.doc);
    h.frames(1);
    assert_eq!(h.pixel(60, 140), [220, 20, 20, 255]);
    assert_eq!(h.pixel(280, 140)[3], 0);
}

#[test]
fn selection_outline_is_four_runs_around_a_rectangle() {
    let (w, h) = (10usize, 10usize);
    let mut mask = vec![0u8; w * h];
    for y in 3..7 {
        for x in 2..6 {
            mask[y * w + x] = 255;
        }
    }
    let mut runs = crate::canvas_view::selection_outline(&mask, (w, h), (0..w, 0..h), 1);
    runs.sort_by(|a, b| {
        (a.0.x, a.0.y, a.1.x)
            .partial_cmp(&(b.0.x, b.0.y, b.1.x))
            .unwrap()
    });
    let expected = vec![
        (v(2.0, 3.0), v(2.0, 7.0)),
        (v(2.0, 3.0), v(6.0, 3.0)),
        (v(2.0, 7.0), v(6.0, 7.0)),
        (v(6.0, 3.0), v(6.0, 7.0)),
    ];
    assert_eq!(runs, expected);
    // A whole-canvas selection is outlined along the canvas border.
    let all = vec![255u8; w * h];
    let runs = crate::canvas_view::selection_outline(&all, (w, h), (0..w, 0..h), 3);
    assert_eq!(runs.len(), 4, "{runs:?}");
    assert!(
        runs.iter()
            .all(|(a, b)| a.x.max(b.x) <= 10.0 && a.y.max(b.y) <= 10.0)
    );
}

fn ctrl_key(h: &mut Harness, key: egui::Key, shift: bool) {
    let modifiers = if shift {
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT
    } else {
        egui::Modifiers::COMMAND
    };
    h.frame_with(vec![egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers,
    }]);
}

#[test]
fn closing_a_tab_during_a_stroke_checks_its_unsaved_changes() {
    let mut h = Harness::new(120, 80);
    h.use_tool(Tool::Brush);
    h.move_to(h.screen(v(20.0, 40.0)));
    h.button(true, egui::PointerButton::Primary);
    h.move_to(h.screen(v(55.0, 40.0)));
    assert!(h.app.history.is_active());
    ctrl_key(&mut h, egui::Key::W, false);
    assert_eq!(h.app.tabs.confirm_close, Some(0));
    assert!(!h.app.history.is_active());
    assert!(h.app.history.is_dirty());
    assert!(h.app.history.can_undo());
    assert!(h.app.doc.layers[0].pixels.pixel(35, 40)[3] > 0);
}

#[test]
fn undo_during_a_stroke_finishes_it_and_pen_up_does_not_repaint() {
    let mut h = Harness::new(120, 80);
    h.use_tool(Tool::Brush);
    h.drag(&[v(20.0, 20.0), v(55.0, 20.0)]);
    let before = h.app.doc.layers[0].pixels.to_dense();
    let before_token = h.app.history.state_token();
    h.move_to(h.screen(v(20.0, 50.0)));
    h.button(true, egui::PointerButton::Primary);
    for x in [25.0, 35.0, 45.0, 55.0] {
        h.move_to(h.screen(v(x, 50.0)));
    }
    assert!(h.app.history.is_active());
    ctrl_key(&mut h, egui::Key::Z, false);
    assert!(!h.app.history.is_active());
    assert!(h.app.stroke_builder.is_none());
    assert_eq!(h.app.doc.layers[0].pixels.to_dense(), before);
    assert_eq!(h.app.history.state_token(), before_token);
    assert!(h.app.history.can_redo());

    h.key(egui::Key::Z, false);
    h.move_to(h.screen(v(90.0, 50.0)));
    h.button(false, egui::PointerButton::Primary);
    h.frames(2);
    assert_eq!(h.app.doc.layers[0].pixels.to_dense(), before);
    assert_eq!(h.app.history.state_token(), before_token);

    ctrl_key(&mut h, egui::Key::Z, true);
    let finished = h.app.doc.layers[0].pixels.to_dense();
    let finished_token = h.app.history.state_token();
    assert!(h.pixel(35, 50)[3] > 0);
    assert_eq!(h.pixel(90, 50)[3], 0);
    for _ in 0..3 {
        ctrl_key(&mut h, egui::Key::Z, false);
        assert_eq!(h.app.doc.layers[0].pixels.to_dense(), before);
        assert_eq!(h.app.history.state_token(), before_token);
        ctrl_key(&mut h, egui::Key::Z, true);
        assert_eq!(h.app.doc.layers[0].pixels.to_dense(), finished);
        assert_eq!(h.app.history.state_token(), finished_token);
    }
    h.drag(&[v(20.0, 70.0), v(55.0, 70.0)]);
    assert!(h.pixel(35, 70)[3] > 0, "a new gesture still works");
}

#[test]
fn redo_during_a_stroke_finishes_the_new_branch_before_redo() {
    let mut h = Harness::new(120, 80);
    h.use_tool(Tool::Brush);
    h.drag(&[v(20.0, 20.0), v(55.0, 20.0)]);
    let before = h.app.doc.layers[0].pixels.to_dense();
    h.drag(&[v(20.0, 40.0), v(55.0, 40.0)]);
    ctrl_key(&mut h, egui::Key::Z, false);
    h.key(egui::Key::Z, false);
    assert!(h.app.history.can_redo());

    h.move_to(h.screen(v(20.0, 60.0)));
    h.button(true, egui::PointerButton::Primary);
    for x in [25.0, 35.0, 45.0, 55.0] {
        h.move_to(h.screen(v(x, 60.0)));
    }
    assert!(h.app.history.is_active());
    ctrl_key(&mut h, egui::Key::Z, true);
    assert!(!h.app.history.is_active());
    assert!(h.app.stroke_builder.is_none());
    assert!(!h.app.history.can_redo());
    assert!(h.pixel(35, 60)[3] > 0);
    assert_eq!(h.pixel(35, 40)[3], 0, "old redo branch was discarded");
    let finished = h.app.doc.layers[0].pixels.to_dense();
    h.key(egui::Key::Z, false);
    h.move_to(h.screen(v(90.0, 60.0)));
    h.button(false, egui::PointerButton::Primary);
    assert_eq!(h.app.doc.layers[0].pixels.to_dense(), finished);
    ctrl_key(&mut h, egui::Key::Z, false);
    assert_eq!(h.app.doc.layers[0].pixels.to_dense(), before);
    ctrl_key(&mut h, egui::Key::Z, true);
    assert_eq!(h.app.doc.layers[0].pixels.to_dense(), finished);
}

#[test]
fn saving_during_a_stroke_preserves_the_saved_state_after_undo() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("held-stroke.efude");
    let mut h = Harness::new(120, 80);
    h.app.doc_path = Some(path.clone());
    h.use_tool(Tool::Brush);
    h.move_to(h.screen(v(20.0, 40.0)));
    h.button(true, egui::PointerButton::Primary);
    for x in [25.0, 35.0, 45.0, 55.0] {
        h.move_to(h.screen(v(x, 40.0)));
    }
    assert!(h.app.history.is_active());
    assert!(h.app.request_native_save(&h.ctx).unwrap());
    h.button(false, egui::PointerButton::Primary);
    let finished = h.app.doc.layers[0].pixels.to_dense();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while h.app.io_task_sender.busy.get() > 0 && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(5));
        h.frames(1);
    }
    assert_eq!(h.app.io_task_sender.busy.get(), 0);
    let saved = efude_io::load(&path).unwrap();
    assert!(saved.layers[0].pixels.pixel(35, 40)[3] > 0);
    ctrl_key(&mut h, egui::Key::Z, false);
    assert!(
        h.app.history.is_dirty(),
        "undo differs from the saved stroke"
    );
    assert_eq!(saved.layers[0].pixels.to_dense(), finished);
    assert!(!h.app.doc.layers[0].pixels.has_allocated_tiles());
    ctrl_key(&mut h, egui::Key::Z, true);
    assert!(!h.app.history.is_dirty());
    assert_eq!(h.app.doc.layers[0].pixels.to_dense(), finished);
}

#[test]
fn image_import_during_a_stroke_keeps_separate_undo_steps() {
    let mut h = Harness::new(120, 80);
    h.use_tool(Tool::Brush);
    h.move_to(h.screen(v(20.0, 40.0)));
    h.button(true, egui::PointerButton::Primary);
    for x in [25.0, 35.0, 45.0, 55.0] {
        h.move_to(h.screen(v(x, 40.0)));
    }
    assert!(h.app.history.is_active());
    let (sender, receiver) = std::sync::mpsc::channel();
    h.app.io_receiver = receiver;
    sender
        .send(IoCompletion::ImageLoaded {
            document_id: h.app.history.document_id(),
            path: "imported.png".into(),
            width: 2,
            height: 2,
            rgba: [80, 90, 100, 255].repeat(4),
        })
        .unwrap();
    h.frames(1);
    assert_eq!(h.app.doc.layers.len(), 2);
    assert_eq!(h.app.selected_layer, 1);
    assert!(!h.app.history.is_active());
    assert!(h.app.stroke_builder.is_none());
    let stroke = h.app.doc.layers[0].pixels.to_dense();
    let imported = h.app.doc.layers[1].pixels.to_dense();
    h.move_to(h.screen(v(90.0, 40.0)));
    h.button(false, egui::PointerButton::Primary);
    assert_eq!(h.app.doc.layers[0].pixels.to_dense(), stroke);
    assert_eq!(h.app.doc.layers[1].pixels.to_dense(), imported);
    ctrl_key(&mut h, egui::Key::Z, false);
    assert_eq!(h.app.doc.layers.len(), 1);
    assert_eq!(h.app.doc.layers[0].pixels.to_dense(), stroke);
    assert!(h.app.history.can_undo(), "stroke remains a separate step");
    ctrl_key(&mut h, egui::Key::Z, false);
    assert!(!h.app.doc.layers[0].pixels.has_allocated_tiles());
    assert!(!h.app.history.is_dirty());
    ctrl_key(&mut h, egui::Key::Z, true);
    ctrl_key(&mut h, egui::Key::Z, true);
    assert_eq!(h.app.doc.layers[0].pixels.to_dense(), stroke);
    assert_eq!(h.app.doc.layers[1].pixels.to_dense(), imported);
}

#[test]
fn clicking_a_ruler_without_drawing_closes_its_history_transaction() {
    for tool in [Tool::Line, Tool::EllipseRuler, Tool::PerspectiveRuler] {
        let mut h = Harness::new(120, 80);
        h.use_tool(tool);
        h.click(v(40.0, 40.0));
        assert!(
            !h.app.history.is_active(),
            "click left history active for {tool:?}"
        );
        assert!(!h.app.history.is_dirty());
        assert!(!h.app.history.can_undo());
        assert!(!h.app.doc.layers[0].pixels.has_allocated_tiles());
    }
}

#[test]
fn switching_tabs_during_a_stroke_finishes_it_without_painting_the_other_document() {
    let mut h = Harness::new(120, 80);
    h.app.doc_path = Some("first.efude".into());
    h.app.open_document_tab();
    h.app.replace_document(Document::new(120, 80), None);
    h.app.switch_tab(0);
    h.frames(2);
    h.use_tool(Tool::Brush);
    h.move_to(h.screen(v(20.0, 40.0)));
    h.button(true, egui::PointerButton::Primary);
    for x in [25.0, 35.0, 45.0, 55.0] {
        h.move_to(h.screen(v(x, 40.0)));
    }
    assert!(h.app.history.is_active());
    ctrl_key(&mut h, egui::Key::Tab, false);
    assert_eq!(h.app.tabs.active, 1);
    h.key(egui::Key::Tab, false);
    h.move_to(h.screen(v(80.0, 40.0)));
    h.button(false, egui::PointerButton::Primary);
    h.frames(2);
    assert!(!h.app.doc.layers[0].pixels.has_allocated_tiles());
    assert!(!h.app.history.can_undo());
    h.app.switch_tab(0);
    assert_eq!(h.app.tabs.active, 0);
    assert!(!h.app.history.is_active());
    assert!(h.app.history.is_dirty());
    assert!(h.app.history.can_undo());
    assert!(h.app.doc.layers[0].pixels.pixel(35, 40)[3] > 0);
    h.app.history.undo_document(&mut h.app.doc);
    for y in 0..80 {
        for x in 0..120 {
            assert_eq!(h.app.doc.layers[0].pixels.pixel(x, y)[3], 0);
        }
    }
    // A fresh press immediately after the switch must not be suppressed.
    h.pointer = h.screen(v(20.0, 20.0));
    h.frame_with(vec![
        egui::Event::PointerMoved(h.pointer),
        egui::Event::PointerButton {
            pos: h.pointer,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
    ]);
    h.move_to(h.screen(v(60.0, 20.0)));
    h.button(false, egui::PointerButton::Primary);
    assert!(!h.app.history.is_active());
    assert!(h.app.doc.layers[0].pixels.pixel(35, 20)[3] > 0);
}

#[test]
fn common_shortcuts_select_copy_paste_and_undo() {
    let mut h = Harness::new(200, 100);
    h.fill_rect(10, 10, 40, 40, [0, 0, 255, 255]);
    ctrl_key(&mut h, egui::Key::A, false);
    assert!(h.app.selection.active);
    assert!(h.selected(150, 90));
    ctrl_key(&mut h, egui::Key::D, false);
    assert!(!h.app.selection.active);
    // Ctrl+C / Ctrl+V arrive as copy and paste events.
    h.use_tool(Tool::RectangleSelect);
    h.drag(&[v(5.0, 5.0), v(45.0, 45.0)]);
    ctrl_key(&mut h, egui::Key::I, true);
    assert!(!h.selected(20, 20) && h.selected(150, 90), "inverted");
    ctrl_key(&mut h, egui::Key::I, true);
    h.frame_with(vec![egui::Event::Copy]);
    assert!(h.app.clipboard.is_some(), "copied");
    h.frame_with(vec![egui::Event::Paste(String::new())]);
    assert!(h.app.paste_preview.is_some(), "pasting");
    h.app.paste_preview = None;
    // Undo and redo, also Ctrl+Shift+Z.
    h.frame_with(vec![egui::Event::Cut]);
    h.frames(1);
    assert_eq!(h.pixel(20, 20)[3], 0, "cut");
    ctrl_key(&mut h, egui::Key::Z, false);
    assert_eq!(h.pixel(20, 20)[3], 255, "undone");
    ctrl_key(&mut h, egui::Key::Z, true);
    assert_eq!(h.pixel(20, 20)[3], 0, "redone");
    // New layer, duplicate layer.
    let layers = h.app.doc.layers.len();
    ctrl_key(&mut h, egui::Key::N, true);
    assert_eq!(h.app.doc.layers.len(), layers + 1);
    ctrl_key(&mut h, egui::Key::J, false);
    assert_eq!(h.app.doc.layers.len(), layers + 2);
    ctrl_key(&mut h, egui::Key::N, false);
    assert!(h.app.show_new_document);
}

#[test]
fn oversized_paste_crops_by_its_position_and_is_undoable() {
    let mut source = vec![0; 9 * 7 * 4];
    for y in 0..7 {
        for x in 0..9 {
            let i = (y * 9 + x) * 4;
            source[i..i + 4].copy_from_slice(&[x as u8 + 1, y as u8 + 1, 120, 255]);
        }
    }
    for (ox, oy) in [(-2, -2), (-6, -4), (3, 2), (7, 1), (-20, -20)] {
        let mut app = EfudeApp::default();
        app.doc = Document::new(5, 4);
        app.paste_preview = Some((9, 7, source.clone(), Vec2::new(ox as f32, oy as f32)));
        app.commit_paste_preview();
        for y in 0..4i32 {
            for x in 0..5i32 {
                let (sx, sy) = (x - ox, y - oy);
                let expected = if (0..9).contains(&sx) && (0..7).contains(&sy) {
                    [sx as u8 + 1, sy as u8 + 1, 120, 255]
                } else {
                    [0; 4]
                };
                assert_eq!(
                    app.doc.layers[0].pixels.pixel(x as u32, y as u32),
                    expected,
                    "paste at ({ox},{oy}), destination ({x},{y})"
                );
            }
        }
        let painted = app.doc.layers[0].pixels.clone();
        app.undo();
        assert!(!app.doc.layers[0].pixels.has_allocated_tiles());
        app.redo();
        for y in 0..4 {
            for x in 0..5 {
                assert_eq!(app.doc.layers[0].pixels.pixel(x, y), painted.pixel(x, y));
            }
        }
    }
}

#[test]
fn refusing_a_paste_preserves_it_for_retry() {
    let mut app = EfudeApp::default();
    app.doc = Document::new(2, 2);
    app.doc.layers[0].locked = true;
    app.paste_preview = Some((2, 2, [80, 90, 100, 255].repeat(4), Vec2::ZERO));
    app.commit_paste_preview();
    assert!(app.paste_preview.is_some());
    assert!(!app.status.is_empty());
    assert!(!app.history.can_undo());
    app.doc.layers[0].locked = false;
    app.commit_paste_preview();
    assert!(app.paste_preview.is_none());
    assert_eq!(app.doc.layers[0].pixels.pixel(1, 1), [80, 90, 100, 255]);
    app.undo();
    assert_eq!(app.doc.layers[0].pixels.pixel(1, 1), [0; 4]);
}

#[test]
fn switching_to_vector_layer_during_paste_preserves_preview_for_retry() {
    let mut h = Harness::new(8, 8);
    h.app.add_vector_layer();
    let vector_index = h.app.selected_layer;
    h.app.select_layer(0);
    h.app.paste_preview = Some((2, 2, [80, 90, 100, 255].repeat(4), Vec2::ZERO));
    let before = h.app.history.state_token();
    h.app.select_layer(vector_index);
    h.key(egui::Key::Enter, true);
    h.key(egui::Key::Enter, false);
    assert!(
        h.app.paste_preview.is_some(),
        "keep the image available to retry"
    );
    assert!(!h.app.doc.layers[vector_index].pixels.has_allocated_tiles());
    assert_eq!(
        h.app.doc.layers[vector_index]
            .vector
            .as_ref()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(h.app.history.state_token(), before);

    h.app.select_layer(0);
    h.key(egui::Key::Enter, true);
    h.key(egui::Key::Enter, false);
    assert!(h.app.paste_preview.is_none());
    assert_eq!(h.pixel(1, 1), [80, 90, 100, 255]);
    h.app.undo();
    assert_eq!(h.pixel(1, 1), [0; 4]);
    h.app.redo();
    assert_eq!(h.pixel(1, 1), [80, 90, 100, 255]);
}

#[test]
fn fill_respects_soft_selection_coverage_and_undo_redo() {
    for (original, transparent, expected) in [
        (
            [0; 4],
            false,
            [
                [20, 100, 220, 255],
                [20, 100, 220, 128],
                [20, 100, 220, 64],
                [0; 4],
            ],
        ),
        (
            [220, 100, 20, 255],
            false,
            [
                [20, 100, 220, 255],
                [120, 100, 120, 255],
                [170, 100, 70, 255],
                [220, 100, 20, 255],
            ],
        ),
        (
            [220, 100, 20, 255],
            true,
            [
                [0; 4],
                [220, 100, 20, 127],
                [220, 100, 20, 191],
                [220, 100, 20, 255],
            ],
        ),
        (
            [200, 100, 0, 128],
            false,
            [
                [20, 100, 220, 255],
                [80, 100, 147, 192],
                [128, 100, 88, 160],
                [200, 100, 0, 128],
            ],
        ),
        (
            [200, 100, 0, 128],
            true,
            [
                [0; 4],
                [200, 100, 0, 64],
                [200, 100, 0, 96],
                [200, 100, 0, 128],
            ],
        ),
    ] {
        let mut app = EfudeApp::default();
        app.doc = Document::new(4, 1);
        for x in 0..4 {
            app.doc.layers[0].pixels.set_pixel(x, 0, original);
        }
        app.selection = Selection {
            active: true,
            mask: vec![255, 128, 64, 0],
        };
        app.color = [20, 100, 220, 255];
        app.transparent_color = transparent;
        app.fill_at(0, 0);
        for (x, pixel) in expected.iter().enumerate() {
            assert_eq!(app.doc.layers[0].pixels.pixel(x as u32, 0), *pixel);
        }
        app.undo();
        for x in 0..4 {
            assert_eq!(app.doc.layers[0].pixels.pixel(x, 0), original);
        }
        app.redo();
        for (x, pixel) in expected.iter().enumerate() {
            assert_eq!(app.doc.layers[0].pixels.pixel(x as u32, 0), *pixel);
        }
    }
}

#[test]
fn ctrl_plus_and_minus_zoom_the_canvas_on_any_layout() {
    let mut h = Harness::new(200, 100);
    let start = h.app.zoom;
    ctrl_key(&mut h, egui::Key::Plus, true);
    assert!(h.app.zoom > start);
    // Japanese keyboards: Ctrl and the ";+" key.
    let before = h.app.zoom;
    ctrl_key(&mut h, egui::Key::Semicolon, false);
    assert!(h.app.zoom > before);
    let before = h.app.zoom;
    ctrl_key(&mut h, egui::Key::Minus, false);
    assert!(h.app.zoom < before);
    ctrl_key(&mut h, egui::Key::Num0, false);
    assert_eq!(h.app.zoom, 1.0);
}

#[test]
fn delete_all_layers_leaves_one_empty_layer_and_undoes_in_one_step() {
    let mut h = Harness::new(200, 100);
    h.fill_rect(10, 10, 40, 40, [0, 0, 255, 255]);
    h.app.add_raster_layer();
    h.app.add_raster_layer();
    let layers = h.app.doc.layers.len();
    h.app.clear_all_layers();
    h.frames(1);
    assert_eq!(h.app.doc.layers.len(), 1);
    assert_eq!(h.app.selected_layer, 0);
    assert_eq!(h.pixel(20, 20)[3], 0);
    h.app.undo();
    h.frames(1);
    assert_eq!(h.app.doc.layers.len(), layers);
    assert_eq!(h.app.doc.layers[0].pixels.pixel(20, 20)[3], 255);
}

#[test]
fn paint_workflow_starts_with_the_shipped_toolkit() {
    let app = restore_settings(&SettingsStorage::default());
    let shipped = efude_brush::set_from_bytes(crate::DEFAULT_PRESETS).unwrap();
    let names = [
        "線画ペン",
        "粒子鉛筆",
        "平塗り筆",
        "にじみ水彩",
        "エアブラシ",
        "境界ぼかし",
        "指先伸ばし",
        "消しゴム",
        "色混ぜ",
        "二値ペン",
    ];
    let english = [
        "Liner",
        "Grain Pencil",
        "Flat Brush",
        "Wet Watercolor",
        "Airbrush",
        "Edge Blur",
        "Smudge",
        "Eraser",
        "Blender",
        "Pixel Pen",
    ];
    assert_eq!(
        shipped.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(),
        names
    );
    assert_eq!(
        app.brushes
            .iter()
            .map(|b| layout::brush_label(&b.name, true))
            .collect::<Vec<_>>(),
        english
    );
    assert_eq!(app.size, shipped[0].size);
}

#[test]
fn paint_workflow_tool_panel_has_quick_controls_and_one_settings_entry_in_brush() {
    let mut h = Harness::new(200, 100);
    h.app.language_english = true;
    h.app.size = 15.;
    h.app.brushes[h.app.selected_brush].opacity = 0.4;
    h.frames(2);
    assert!(h.label_rect("Size").is_some());
    assert!(h.label_rect("Brush opacity").is_some());
    assert!(h.label_rect("40%").is_some());
    assert!(h.label_rect("15 px").is_some());
    assert!(h.label_rect("Liner").is_some());
    assert!(h.label_rect("Rename").is_none());
    assert_eq!(h.label_rects("Brush Settings…").count(), 1);
    for brush in &h.app.brushes {
        let name = layout::brush_label(&brush.name, true);
        assert!(
            h.shapes.iter().any(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.job.text == name => {
                    shape
                        .clip_rect
                        .contains_rect(text.galley.rect.translate(text.pos.to_vec2()))
                }
                _ => false,
            }),
            "preset outside visible area: {name}"
        );
    }
    assert_ne!(
        h.app.workspace.find_tab(&layout::Pane::Brushes).unwrap().1,
        h.app.workspace.find_tab(&layout::Pane::Layers).unwrap().1
    );
    assert!(h.label_rect("Color opacity").is_some());
    h.app.language_english = false;
    h.frames(2);
    assert!(h.label_rect("ブラシ不透明度").is_some());
    assert!(h.label_rect("描画色の不透明度").is_some());
    h.app.language_english = true;
    h.frames(2);
    h.click_label("40%");
    h.frame_with(vec![egui::Event::Text("0".into())]);
    h.key(egui::Key::Enter, true);
    h.key(egui::Key::Enter, false);
    assert_eq!(h.app.brushes[h.app.selected_brush].opacity, 0.01);
    h.click_label("Brush Settings…");
    assert!(h.app.show_brush_settings);
}

#[test]
fn paint_workflow_preset_columns_fill_wide_panes_and_elide_long_names() {
    let mut h = Harness::new(200, 100);
    EfudeApp::install_system_font(&h.ctx);
    h.app.language_english = true;
    h.app.workspace = egui_dock::DockState::new(vec![layout::Pane::Brushes, layout::Pane::Canvas]);
    // Six columns fit the pane, but ten presets fill five columns of two.
    let name = "A preset name much longer than the available space for its label";
    h.app.brushes[8].name = name.into();
    h.frames(3);
    let last_column = h.label_rect(name).unwrap();
    assert!(last_column.left() > SCREEN.x * 0.8);
    let galley = h
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(text) if text.galley.job.text == name => Some(&text.galley),
            _ => None,
        })
        .unwrap();
    assert_eq!(galley.rows.len(), 1);
    assert!(
        galley.elided,
        "galley width {}, wrapping {:?}",
        galley.size().x,
        galley.job.wrap
    );
    assert_eq!(galley.rows[0].glyphs.last().unwrap().chr, '…');
}

#[test]
fn paint_workflow_replaces_the_previous_workspace_when_restoring_settings() {
    let mut app = EfudeApp::default();
    app.workspace = egui_dock::DockState::new(vec![
        layout::Pane::Canvas,
        layout::Pane::Layers,
        layout::Pane::Brushes,
    ]);
    let mut storage = SettingsStorage::default();
    eframe::App::save(&mut app, &mut storage);
    let mut settings: PersistedSettings = eframe::get_value(&storage, "settings").unwrap();
    settings.layout_version = 2;
    eframe::set_value(&mut storage, "settings", &settings);
    let restored = restore_settings(&storage);
    let expected = layout::default_workspace();
    for pane in [
        layout::Pane::Canvas,
        layout::Pane::Brushes,
        layout::Pane::Tool,
        layout::Pane::Color,
        layout::Pane::Layers,
    ] {
        assert_eq!(restored.workspace.find_tab(&pane), expected.find_tab(&pane));
    }
}

#[test]
fn paint_workflow_an_empty_palette_stays_empty_after_restart() {
    let mut app = EfudeApp::default();
    app.palette.clear();
    let mut storage = SettingsStorage::default();
    eframe::App::save(&mut app, &mut storage);
    assert!(restore_settings(&storage).palette.is_empty());
}

#[test]
fn paint_workflow_color_panel_groups_swatches_and_preserves_alpha_at_rest() {
    let mut h = Harness::new(200, 100);
    h.app.language_english = true;
    h.app.color[3] = 128;
    h.app.remember_color();
    h.app.workspace = egui_dock::DockState::new(vec![layout::Pane::Canvas, layout::Pane::Color]);
    let color = h.app.workspace.find_tab(&layout::Pane::Color).unwrap();
    h.app.workspace.set_active_tab(color);
    h.frames(3);
    assert!(h.label_rect("Color opacity").is_some());
    assert!(h.label_rect("50%").is_some());
    assert_eq!(h.app.color[3], 128);
    assert!(h.label_rect("Color values").is_some());
    assert!(h.label_rect("HSV").is_none());
    assert!(h.label_rect("Recent colors").is_some());
    assert!(h.label_rect("Palette").is_some());
    assert!(h.label_rect("Intermediate Color").is_some());
    assert!(h.label_rect("Set as Current Color").is_none());
    h.app.color[3] = 193;
    h.frames(2);
    h.click_label("76%");
    h.frame_with(vec![egui::Event::Text("50".into())]);
    h.key(egui::Key::Enter, true);
    h.key(egui::Key::Enter, false);
    h.frames(2);
    assert_eq!(h.app.color[3], 128);
    h.click_label("50%");
    h.frame_with(vec![egui::Event::Text("25".into())]);
    h.key(egui::Key::Enter, true);
    h.key(egui::Key::Enter, false);
    assert_eq!(h.app.color[3], 64);
    h.click_label("Color values");
    h.frames(12);
    assert!(h.label_rect("HSV").is_some());
    h.click_label("Intermediate Color");
    h.frames(12);
    h.click_label("Set as Current Color");
    assert_eq!(h.app.color, [128, 128, 128, 160]);
}

#[test]
fn presets_can_be_renamed_one_by_one() {
    let mut h = Harness::new(200, 100);
    h.app.brush_rename = Some((1, "Gペン".into()));
    h.frames(1);
    // Confirm with Enter.
    h.frame_with(vec![egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: Some(egui::Key::Enter),
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    h.frames(1);
    assert!(h.app.brush_rename.is_none());
    assert_eq!(h.app.brushes[1].name, "Gペン");
    assert_eq!(h.app.brushes[0].name, "線画ペン");
}

#[test]
fn filter_windows_preview_and_apply_on_the_worker() {
    let mut h = Harness::new(120, 80);
    h.fill_rect(0, 0, 60, 80, [0, 0, 0, 255]);
    h.fill_rect(60, 0, 120, 80, [255, 255, 255, 255]);
    h.app.filter_dialog = Some(crate::filters_ui::FilterDialog::open(
        crate::filters_ui::FilterKind::Blur,
    ));
    h.frames(2);
    assert!(
        h.app.filter_dialog.as_ref().unwrap().has_preview(),
        "preview made"
    );
    // Apply, then wait for the worker.
    let operation = h
        .app
        .filter_operation_for_tests(crate::filters_ui::FilterKind::Blur);
    h.app.queue_filter(operation, &h.ctx.clone());
    assert!(h.app.io_task_sender.busy.get() > 0);
    for _ in 0..500 {
        h.frames(1);
        if !h.app.filter_pending {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!h.app.filter_pending);
    assert_eq!(h.app.io_task_sender.busy.get(), 0);
    let edge = h.pixel(59, 40)[0];
    assert!(edge > 20 && edge < 235, "blurred edge {edge}");
    h.app.undo();
    h.frames(1);
    assert_eq!(h.pixel(59, 40)[0], 0);
}

#[test]
fn filtering_soft_selection_preserves_unassociated_color_and_history() {
    let mut h = Harness::new(2, 1);
    h.app.doc.layers[0]
        .pixels
        .set_pixel(0, 0, [200, 80, 40, 255]);
    h.app.selection = Selection {
        active: true,
        mask: vec![0, 128],
    };
    h.app.queue_filter(
        FilterOperation::Image(efude_canvas::filters::Filter::Mosaic { size: 2 }),
        &h.ctx.clone(),
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while h.app.filter_pending && std::time::Instant::now() < deadline {
        h.frames(1);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!h.app.filter_pending);
    assert_eq!(h.pixel(0, 0), [200, 80, 40, 255]);
    assert_eq!(
        h.pixel(1, 0),
        [200, 80, 40, 64],
        "feathering must not darken RGB"
    );
    h.app.undo();
    assert_eq!(h.pixel(0, 0), [200, 80, 40, 255]);
    assert_eq!(h.pixel(1, 0), [0; 4]);
    h.app.redo();
    assert_eq!(h.pixel(1, 0), [200, 80, 40, 64]);
}

#[test]
fn the_loading_animation_decodes() {
    assert!(crate::filters_ui::loading_animation_frames() > 100);
}

#[test]
fn zoom_levels_show_pixels_at_that_size() {
    let mut h = Harness::new(400, 300);
    for level in [10.0, 12.5, 50.0, 100.0, 300.0, 500.0] {
        h.app.set_zoom_percent(level);
        h.frames(1);
        let (_, scale) = h.app.canvas_screen.unwrap();
        let physical = scale * h.ctx.pixels_per_point() * 100.0;
        assert!((physical - level).abs() < 0.01, "{level}: {physical}");
        assert!((h.app.zoom_percent() - level).abs() < 0.01);
    }
}

#[test]
fn vector_layers_keep_lines_that_can_be_erased_moved_and_undone() {
    let mut h = Harness::new(400, 300);
    h.app.add_vector_layer();
    h.frames(1);
    assert!(h.app.doc.layers[h.app.selected_layer].is_vector());
    h.use_tool(Tool::Brush);
    h.app.selected_brush = 0;
    h.app.size = 8.0;
    h.drag(&[v(60.0, 150.0), v(340.0, 150.0)]);
    let strokes = |h: &Harness| {
        h.app.doc.layers[h.app.selected_layer]
            .vector
            .clone()
            .unwrap()
    };
    assert_eq!(strokes(&h).len(), 1);
    for x in [80, 200, 320] {
        assert!(h.pixel(x, 150)[3] > 200, "x {x}: {:?}", h.pixel(x, 150));
    }
    // The pixels are exactly the drawing of the kept line.
    let mut redrawn = h.app.doc.layers[h.app.selected_layer].clone();
    efude_canvas::vector::render_all(&mut redrawn, 400, 300, None);
    assert_eq!(
        redrawn.pixels.to_dense(),
        h.app.doc.layers[h.app.selected_layer].pixels.to_dense()
    );
    // The eraser cuts the line in two.
    h.use_tool(Tool::Eraser);
    h.app.size = 20.0;
    h.drag(&[v(200.0, 100.0), v(200.0, 200.0)]);
    assert_eq!(strokes(&h).len(), 2);
    assert_eq!(h.pixel(200, 150)[3], 0);
    assert!(h.pixel(100, 150)[3] > 200);
    // Whole-line erasing removes a line it touches.
    h.app.vector_erase_whole = true;
    h.drag(&[v(100.0, 130.0), v(100.0, 170.0)]);
    assert_eq!(strokes(&h).len(), 1);
    assert_eq!(h.pixel(100, 150)[3], 0);
    assert!(h.pixel(300, 150)[3] > 200);
    // Moving moves the line itself.
    h.use_tool(Tool::Move);
    h.drag(&[v(300.0, 150.0), v(300.0, 200.0)]);
    assert!(strokes(&h)[0].points.iter().all(|p| p.y > 190.0));
    assert!(h.pixel(300, 200)[3] > 200);
    assert_eq!(h.pixel(300, 150)[3], 0);
    // Raster-only tools leave it alone.
    h.use_tool(Tool::Fill);
    h.click(v(20.0, 20.0));
    assert_eq!(h.pixel(20, 20)[3], 0);
    // Undo walks back through the move and both erasures.
    for _ in 0..3 {
        h.app.undo();
    }
    h.frames(1);
    assert_eq!(strokes(&h).len(), 1);
    assert!(h.pixel(200, 150)[3] > 200);
    // Rasterizing keeps the picture and drops the lines.
    let index = h.app.selected_layer;
    h.app.rasterize_layer(index);
    assert!(!h.app.doc.layers[index].is_vector());
    assert!(h.pixel(200, 150)[3] > 200);
    h.app.undo();
    assert!(h.app.doc.layers[index].is_vector());
}

#[test]
fn rulers_draw_vector_lines() {
    let mut h = Harness::new(400, 300);
    h.app.add_vector_layer();
    h.use_tool(Tool::Line);
    h.app.size = 6.0;
    h.drag(&[v(50.0, 50.0), v(350.0, 250.0)]);
    let layer = &h.app.doc.layers[h.app.selected_layer];
    assert_eq!(layer.vector.as_ref().unwrap().len(), 1);
    assert!(h.pixel(200, 150)[3] > 200);
}

#[test]
fn narrow_selection_cuts_between_sparse_vector_points_and_undo_restores_them() {
    use efude_canvas::vector::{self, VectorPoint, VectorStroke};

    {
        let mut h = Harness::new(400, 300);
        h.app.add_vector_layer();
        let index = h.app.selected_layer;
        let original = VectorStroke::fitted(
            vec![
                VectorPoint {
                    x: 20.0,
                    y: 150.0,
                    width: 4.0,
                },
                VectorPoint {
                    x: 380.0,
                    y: 150.0,
                    width: 4.0,
                },
            ],
            [20, 40, 200, 255],
            1.0,
        );
        // Stored samples alone must not decide whether the path is selected.
        let mut original = original;
        original.points = vec![original.points[0], *original.points.last().unwrap()];
        h.app.doc.layers[index].vector = Some(vec![original.clone()]);
        vector::render_all(&mut h.app.doc.layers[index], 400, 300, None);
        let before = h.app.doc.layers[index].pixels.to_dense();
        h.app.selection.active = true;
        h.app.selection.mask = vec![0; 400 * 300];
        for y in 140..160 {
            for x in 195..205 {
                h.app.selection.mask[y * 400 + x] = 255;
            }
        }
        let selection = h.app.selection.mask.clone();
        h.app.delete_selected_pixels();
        let after = h.app.doc.layers[index].pixels.to_dense();
        let parts = h.app.doc.layers[index].vector.clone().unwrap();
        assert_eq!(parts.len(), 2);
        assert_eq!(h.pixel(200, 150)[3], 0);
        assert_eq!(h.pixel(100, 150), [20, 40, 200, 255]);
        assert_eq!(h.pixel(300, 150), [20, 40, 200, 255]);
        assert_eq!(h.app.selection.mask, selection);
        let mut redrawn = h.app.doc.layers[index].clone();
        vector::render_all(&mut redrawn, 400, 300, None);
        assert_eq!(after, redrawn.pixels.to_dense());
        h.app.undo();
        assert_eq!(
            h.app.doc.layers[index].vector.as_ref().unwrap(),
            &[original]
        );
        assert_eq!(h.app.doc.layers[index].pixels.to_dense(), before);
        h.app.redo();
        assert_eq!(h.app.doc.layers[index].vector.as_ref().unwrap(), &parts);
        assert_eq!(h.app.doc.layers[index].pixels.to_dense(), after);
        assert_eq!(h.app.selection.mask, selection);
    }
}

#[test]
fn vector_selection_miss_keeps_curve_pixels_and_history_unchanged() {
    use efude_canvas::vector::{self, VectorPoint, VectorStroke};

    let mut h = Harness::new(400, 300);
    h.app.add_vector_layer();
    let index = h.app.selected_layer;
    let original = VectorStroke::fitted(
        vec![
            VectorPoint {
                x: 20.0,
                y: 150.0,
                width: 4.0,
            },
            VectorPoint {
                x: 200.0,
                y: 100.0,
                width: 5.0,
            },
            VectorPoint {
                x: 380.0,
                y: 150.0,
                width: 4.0,
            },
        ],
        [20, 40, 200, 255],
        0.6,
    );
    h.app.doc.layers[index].vector = Some(vec![original.clone()]);
    vector::render_all(&mut h.app.doc.layers[index], 400, 300, None);
    let pixels = h.app.doc.layers[index].pixels.to_dense();
    h.app.history.mark_saved(h.app.history.state_token());
    let token = h.app.history.state_token();
    h.app.selection.active = true;
    h.app.selection.mask = vec![0; 400 * 300];
    h.app.selection.mask[20 * 400 + 200] = 255;
    h.app.delete_selected_pixels();
    assert_eq!(
        h.app.doc.layers[index].vector.as_ref().unwrap(),
        &[original]
    );
    assert_eq!(h.app.doc.layers[index].pixels.to_dense(), pixels);
    assert_eq!(h.app.history.state_token(), token);
    assert!(!h.app.history.is_dirty());
}

#[test]
fn dragging_a_layer_onto_a_folder_puts_it_inside_and_the_picture_follows() {
    let mut h = Harness::new(200, 100);
    // Bottom to top: layer 1 (blue), folder, layer 3 (red).
    h.fill_rect(0, 0, 200, 100, [0, 0, 255, 255]);
    h.app.doc.layers.push({
        let mut folder = efude_canvas::Layer::new(2, "folder", 200, 100);
        folder.kind = LayerKind::Folder;
        folder
    });
    h.app.doc.layers.push({
        let mut top = efude_canvas::Layer::new(3, "top", 200, 100);
        for y in 0..100 {
            for x in 0..200 {
                top.pixels.set_pixel(x, y, [255, 0, 0, 255]);
            }
        }
        top
    });
    // Show the Layers tab.
    if let Some(tab) = h.app.workspace.find_tab(&layout::Pane::Layers) {
        h.app.workspace.set_active_tab(tab);
    }
    h.frames(2);
    let row = |h: &Harness, id: u64| {
        h.app
            .layer_rows
            .iter()
            .find(|(row_id, _)| *row_id == id)
            .map(|(_, rect)| *rect)
            .expect("row drawn")
    };
    // Drag the bottom layer onto the middle of the folder row.
    let from = row(&h, 1).center();
    let to = row(&h, 2).center();
    let path = (0..=10)
        .map(|i| from + (to - from) * (i as f32 / 10.0))
        .collect::<Vec<_>>();
    h.drag_screen(&path, egui::PointerButton::Primary);
    let ids = h.app.doc.layers.iter().map(|l| l.id).collect::<Vec<_>>();
    assert_eq!(ids, vec![1, 2, 3]);
    assert_eq!(h.app.doc.layers[0].parent_id, Some(2));
    // Hide the folder: its contents disappear, the top layer stays.
    h.app.doc.layers[1].visible = false;
    h.app.doc.layers[2].visible = false;
    assert_eq!(efude_canvas::composite_transparent(&h.app.doc)[3], 0);
    h.app.doc.layers[1].visible = true;
    h.app.doc.layers[2].visible = true;
    // Drag it above the top layer: out of the folder, now on top.
    h.frames(1);
    let from = row(&h, 1).center();
    let top = row(&h, 3);
    let to = Pos2::new(top.center().x, top.top() + 3.0);
    let path = (0..=10)
        .map(|i| from + (to - from) * (i as f32 / 10.0))
        .collect::<Vec<_>>();
    h.drag_screen(&path, egui::PointerButton::Primary);
    let ids = h.app.doc.layers.iter().map(|l| l.id).collect::<Vec<_>>();
    assert_eq!(ids, vec![2, 3, 1]);
    assert_eq!(h.app.doc.layers[2].parent_id, None);
    assert_eq!(&efude_canvas::composite(&h.app.doc)[..4], &[0, 0, 255, 255]);
    h.app.undo();
    h.frames(1);
    let ids = h.app.doc.layers.iter().map(|l| l.id).collect::<Vec<_>>();
    assert_eq!(ids, vec![1, 2, 3]);
}

#[test]
fn new_child_layers_stack_inside_their_folder() {
    let mut h = Harness::new(100, 100);
    h.app.doc.layers.push({
        let mut folder = efude_canvas::Layer::new(2, "folder", 100, 100);
        folder.kind = LayerKind::Folder;
        folder
    });
    h.app
        .doc
        .layers
        .push(efude_canvas::Layer::new(3, "top", 100, 100));
    // A child added last would sit above "top" in the stack; it is put
    // inside the folder, directly below it.
    let mut child = efude_canvas::Layer::new(4, "child", 100, 100);
    child.parent_id = Some(2);
    h.app.history.insert_layer(&mut h.app.doc.layers, 3, child);
    h.app.selected_layer = 3;
    h.frames(1);
    let ids = h.app.doc.layers.iter().map(|l| l.id).collect::<Vec<_>>();
    assert_eq!(ids, vec![1, 4, 2, 3]);
    assert_eq!(h.app.doc.layers[h.app.selected_layer].id, 4);
    h.app.undo();
    h.frames(1);
    let ids = h.app.doc.layers.iter().map(|l| l.id).collect::<Vec<_>>();
    assert_eq!(ids, vec![1, 2, 3]);
}

#[test]
fn the_transparent_colour_erases_with_brushes_and_fills() {
    let mut h = Harness::new(400, 300);
    h.fill_rect(0, 0, 400, 300, [200, 30, 30, 255]);
    h.app.transparent_color = true;
    h.use_tool(Tool::Brush);
    h.app.selected_brush = 0;
    h.app.size = 16.0;
    h.drag(&[v(60.0, 150.0), v(340.0, 150.0)]);
    assert!(h.pixel(200, 150)[3] < 40, "{:?}", h.pixel(200, 150));
    assert_eq!(h.pixel(200, 60)[3], 255);
    // A fill clears the region it floods.
    h.use_tool(Tool::Fill);
    h.click(v(200.0, 40.0));
    assert_eq!(h.pixel(200, 40)[3], 0);
    // Picking a colour ends it.
    h.fill_rect(0, 0, 400, 300, [10, 200, 90, 255]);
    h.use_tool(Tool::Eyedropper);
    h.click(v(100.0, 100.0));
    assert!(!h.app.transparent_color);
}

#[test]
fn transparent_parts_show_a_checkerboard_on_screen_only() {
    let doc = Document::new(640, 640);
    let size = efude_canvas::checker_size(640, 640);
    let shown = efude_canvas::composite_display(&doc, size);
    let at = |x: u32, y: u32| shown[((y * 640 + x) * 4) as usize];
    assert_eq!(at(0, 0), 255);
    assert_eq!(at(size, 0), efude_canvas::CHECKER_GREY);
    assert_eq!(at(size, size), 255);
    // Tiles agree with the whole picture, and exports stay white.
    let (_, _, tile) = efude_canvas::composite_tile_display(&doc, 1, 0, size).unwrap();
    assert_eq!(tile[0], at(256, 0));
    assert!(efude_canvas::composite(&doc).iter().all(|&v| v == 255));
}

#[test]
fn control_points_of_vector_lines_can_be_dragged() {
    let mut h = Harness::new(400, 300);
    h.app.add_vector_layer();
    h.use_tool(Tool::Line);
    h.app.size = 6.0;
    h.drag(&[v(50.0, 150.0), v(350.0, 150.0)]);
    let line = |h: &Harness| {
        h.app.doc.layers[h.app.selected_layer]
            .vector
            .clone()
            .unwrap()[0]
            .clone()
    };
    // A drawn line is kept as a curve: a straight one has two anchors.
    assert_eq!(line(&h).anchors.len(), 2);
    let end = line(&h).anchors[1];
    h.use_tool(Tool::VectorEdit);
    // Select the line, then drag its end anchor down.
    h.click(v(200.0, 150.0));
    assert_eq!(h.app.vector_edit.stroke, Some(0));
    h.drag(&[v(end.x, end.y), v(end.x, end.y + 80.0)]);
    let moved = line(&h);
    assert!(
        (moved.anchors[1].y - (end.y + 80.0)).abs() < 1.5,
        "{:?}",
        moved.anchors[1]
    );
    assert!(h.pixel(end.x as u32 - 2, end.y as u32 + 79)[3] > 150);
    assert_eq!(h.pixel(end.x as u32 - 2, end.y as u32)[3], 0);
    // Dragging a handle bends the line between the anchors.
    let start = moved.anchors[0];
    let handle = v(start.x + start.out_x, start.y + start.out_y);
    h.drag(&[handle, handle + v(0.0, -120.0)]);
    let bent = line(&h);
    let top = bent.points.iter().map(|p| p.y).fold(f32::MAX, f32::min);
    assert!(top < 140.0, "the curve did not bend: {top}");
    // Dragging the line itself moves all of it.
    let mid = bent.points[bent.points.len() / 2];
    h.drag(&[v(mid.x, mid.y), v(mid.x - 20.0, mid.y)]);
    assert!((line(&h).anchors[0].x - (start.x - 20.0)).abs() < 1.5);
    // Each drag is one Undo step.
    for _ in 0..3 {
        h.app.undo();
    }
    h.frames(1);
    assert_eq!(line(&h).anchors, vec![line(&h).anchors[0], end]);
    assert!(h.pixel(200, 150)[3] > 150);
    // Delete removes the selected line.
    h.click(v(200.0, 150.0));
    h.key(egui::Key::Delete, true);
    h.key(egui::Key::Delete, false);
    assert!(
        h.app.doc.layers[h.app.selected_layer]
            .vector
            .as_ref()
            .unwrap()
            .is_empty()
    );
    assert_eq!(h.pixel(200, 150)[3], 0);
}

fn check_low_zoom_wheel_keeps_a_held_pointer_stationary(initial_zoom: f32) {
    let mut h = Harness::new(400, 300);
    h.app.zoom = initial_zoom;
    h.app.brushes[h.app.selected_brush].settle = false;
    h.frames(3);
    let target = v(100.0, 80.0);
    let pointer = h.screen(target);
    h.move_to(pointer);
    h.button(true, egui::PointerButton::Primary);
    let first = h.app.active.last().expect("stroke started").position;
    let first = v(first.x, first.y);
    let samples = h.app.active.len();
    let mut worst_drift = 0.0_f32;
    let mut worst_point = first;
    for frame in 0..26 {
        let events = if frame < 6 {
            vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: Vec2::new(0.0, 60.0),
                modifiers: egui::Modifiers::NONE,
            }]
        } else {
            Vec::new()
        };
        h.frame_with(events);
        let (rect, scale) = h.app.canvas_screen.unwrap();
        let point = h.app.document_position_unsnapped(pointer, rect, scale);
        let drift = (point - first).length();
        if drift > worst_drift {
            worst_drift = drift;
            worst_point = point;
        }
    }
    assert!(
        worst_drift < 0.1,
        "zoom {initial_zoom}: stationary pointer moved from {first:?} to {worst_point:?} ({worst_drift} document pixels), stroke samples {samples} -> {}",
        h.app.active.len()
    );
    assert_eq!(h.app.active.len(), samples, "wheel injected stroke samples");
    h.button(false, egui::PointerButton::Primary);
    h.frames(2);
    let painted = h.app.doc.layers[0].pixels.to_dense();
    let mut control = Harness::new(400, 300);
    control.app.zoom = initial_zoom;
    control.app.brushes[control.app.selected_brush].settle = false;
    control.frames(3);
    control.click(target);
    assert!(
        painted == control.app.doc.layers[0].pixels.to_dense(),
        "stationary wheel stroke must paint the same dab as a click"
    );
    h.app.undo();
    assert!(
        h.app.doc.layers[0]
            .pixels
            .to_dense()
            .chunks_exact(4)
            .all(|p| p[3] == 0),
        "the wheel stroke must remain a single Undo step"
    );
    h.app.redo();
    assert!(painted == h.app.doc.layers[0].pixels.to_dense());
}

#[test]
fn wheel_at_one_percent_keeps_a_held_pointer_stationary() {
    check_low_zoom_wheel_keeps_a_held_pointer_stationary(0.01);
}

#[test]
fn wheel_at_five_percent_keeps_a_held_pointer_stationary() {
    check_low_zoom_wheel_keeps_a_held_pointer_stationary(0.05);
}

#[test]
fn wheel_at_ten_percent_keeps_a_held_pointer_stationary() {
    check_low_zoom_wheel_keeps_a_held_pointer_stationary(0.1);
}

#[test]
fn a_held_stroke_can_continue_after_low_zoom_wheel() {
    let mut h = Harness::new(400, 300);
    h.app.zoom = 0.05;
    h.app.brushes[h.app.selected_brush].settle = false;
    h.frames(3);
    let start = v(100.0, 80.0);
    h.move_to(h.screen(start));
    h.button(true, egui::PointerButton::Primary);
    for _ in 0..6 {
        h.frame_with(vec![egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: Vec2::new(0.0, 60.0),
            modifiers: egui::Modifiers::NONE,
        }]);
    }
    h.frames(20);
    assert_eq!(h.app.active.len(), 1);
    let end = v(140.0, 100.0);
    h.move_to(h.screen(end));
    let last = h.app.active.last().expect("stroke continues").position;
    assert!((v(last.x, last.y) - end).length() < 0.1);
    assert!(
        h.app.active.len() > 1,
        "wheel must not finish the held stroke"
    );
    h.button(false, egui::PointerButton::Primary);
    h.frames(2);
    assert!(
        h.pixel(120, 90)[3] > 0,
        "the continued line was not painted"
    );
    let painted = h.app.doc.layers[0].pixels.to_dense();
    h.app.undo();
    assert!(
        h.app.doc.layers[0]
            .pixels
            .to_dense()
            .chunks_exact(4)
            .all(|p| p[3] == 0)
    );
    h.app.redo();
    assert!(painted == h.app.doc.layers[0].pixels.to_dense());
}

fn masked_move_mask_values(doc: &Document) -> Vec<u8> {
    let mask = doc.layers[0].mask.as_ref().unwrap();
    (0..doc.height)
        .flat_map(|y| (0..doc.width).map(move |x| mask.pixel_or_tile_default(x, y, [255; 4])[0]))
        .collect()
}

fn masked_move_roundtrip(doc: &Document) -> Document {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("masked-move.efude");
    efude_io::save(&path, doc).unwrap();
    let reopened = efude_io::load(&path).unwrap();
    assert_eq!(
        reopened.layers[0].pixels.to_dense(),
        doc.layers[0].pixels.to_dense()
    );
    assert_eq!(
        masked_move_mask_values(&reopened),
        masked_move_mask_values(doc)
    );
    assert_eq!(
        efude_canvas::composite_transparent(&reopened),
        efude_canvas::composite_transparent(doc)
    );
    reopened
}

#[test]
fn masked_move_api_does_not_reveal_hidden_source() {
    let mut doc = Document::new(2, 1);
    doc.layers[0].pixels.set_pixel(0, 0, [255, 0, 0, 255]);
    let mut mask = efude_canvas::TilePixels::new(2, 1);
    mask.ensure_tile_filled(0, 0, [255; 4]);
    mask.set_pixel(0, 0, [0; 4]);
    doc.layers[0].mask = Some(mask);
    doc = masked_move_roundtrip(&doc);
    let before = efude_canvas::composite_transparent(&doc);
    assert!(before.chunks_exact(4).all(|pixel| pixel[3] == 0));
    let mut selection = Selection {
        mask: vec![128, 0],
        active: true,
    };
    let mut history = History::default();
    history.begin();
    history.record_all_layer_tiles(&doc.layers[0], 2, 1);
    history.record_all_mask_tiles(&doc.layers[0], 2, 1);
    efude_canvas::translate_selection(&mut doc.layers[0], &mut selection, 2, 1, 1, 0);
    history.commit();
    let moved_pixels = doc.layers[0].pixels.to_dense();
    let moved_mask = masked_move_mask_values(&doc);
    let after = efude_canvas::composite_transparent(&doc);
    masked_move_roundtrip(&doc);
    history.undo(&mut doc.layers[0]);
    assert_eq!(efude_canvas::composite_transparent(&doc), before);
    assert_eq!(masked_move_mask_values(&doc), vec![0, 255]);
    history.redo(&mut doc.layers[0]);
    assert_eq!(doc.layers[0].pixels.to_dense(), moved_pixels);
    assert_eq!(masked_move_mask_values(&doc), moved_mask);
    assert!(
        after.chunks_exact(4).all(|pixel| pixel[3] == 0),
        "Move revealed masked pixels"
    );
}

#[test]
fn masked_move_masked_source_keeps_unselected_destination() {
    let mut doc = Document::new(2, 1);
    doc.layers[0].pixels.set_pixel(0, 0, [255, 0, 0, 255]);
    doc.layers[0].pixels.set_pixel(1, 0, [0, 0, 255, 255]);
    let mut mask = efude_canvas::TilePixels::new(2, 1);
    mask.ensure_tile_filled(0, 0, [255; 4]);
    mask.set_pixel(0, 0, [0; 4]);
    doc.layers[0].mask = Some(mask);
    let before = efude_canvas::composite_transparent(&doc);
    let mut selection = Selection {
        mask: vec![255, 0],
        active: true,
    };
    efude_canvas::translate_selection(&mut doc.layers[0], &mut selection, 2, 1, 1, 0);
    let after = efude_canvas::composite_transparent(&doc);
    assert_eq!(
        &after[4..8],
        &before[4..8],
        "Move hid an unselected destination pixel"
    );
}

#[test]
fn masked_move_white_mask_and_hard_black_selection_controls() {
    for coverage in [1, 64, 128, 254, 255] {
        let mut plain = Document::new(2, 1);
        plain.layers[0].pixels.set_pixel(0, 0, [255, 0, 0, 200]);
        plain.layers[0].pixels.set_pixel(1, 0, [0, 0, 255, 150]);
        let mut masked = plain.clone();
        masked.layers[0].mask = Some(efude_canvas::TilePixels::new(2, 1));
        let mut selection = Selection {
            mask: vec![coverage, 0],
            active: true,
        };
        let mut plain_selection = Selection {
            mask: selection.mask.clone(),
            active: selection.active,
        };
        efude_canvas::translate_selection(&mut plain.layers[0], &mut plain_selection, 2, 1, 1, 0);
        efude_canvas::translate_selection(&mut masked.layers[0], &mut selection, 2, 1, 1, 0);
        assert_eq!(
            masked.layers[0].pixels.to_dense(),
            plain.layers[0].pixels.to_dense()
        );
        assert_eq!(
            efude_canvas::composite_transparent(&masked),
            efude_canvas::composite_transparent(&plain)
        );
        assert!(
            !masked.layers[0]
                .mask
                .as_ref()
                .unwrap()
                .has_allocated_tiles()
        );
        masked_move_roundtrip(&masked);
    }
    let mut hidden = Document::new(2, 1);
    hidden.layers[0].pixels.set_pixel(0, 0, [255, 0, 0, 255]);
    let mut mask = efude_canvas::TilePixels::new(2, 1);
    mask.ensure_tile_filled(0, 0, [0; 4]);
    hidden.layers[0].mask = Some(mask);
    let mut selection = Selection {
        mask: vec![255, 0],
        active: true,
    };
    efude_canvas::translate_selection(&mut hidden.layers[0], &mut selection, 2, 1, 1, 0);
    assert!(
        efude_canvas::composite_transparent(&hidden)
            .chunks_exact(4)
            .all(|pixel| pixel[3] == 0)
    );
    assert_eq!(masked_move_mask_values(&hidden), vec![255, 0]);
    masked_move_roundtrip(&hidden);
}

#[test]
fn masked_move_real_feather_and_move_do_not_reveal_hidden_pixels() {
    for layer_coverage in [0, 128] {
        let mut h = Harness::new(16, 16);
        h.app.language_english = true;
        h.app.zoom = 8.0;
        h.app.workspace = egui_dock::DockState::new(vec![layout::Pane::Canvas]);
        h.app.workspace.main_surface_mut().split_right(
            egui_dock::NodeIndex::root(),
            0.6,
            vec![layout::Pane::Tool],
        );
        h.fill_rect(0, 0, 16, 16, [255, 0, 0, 255]);
        let mut mask = efude_canvas::TilePixels::new(16, 16);
        mask.ensure_tile_filled(0, 0, [layer_coverage; 4]);
        h.app.doc.layers[0].mask = Some(mask);
        h.app.canvas_texture_dirty = true;
        h.use_tool(Tool::RectangleSelect);
        h.drag(&[v(4.0, 4.0), v(6.0, 6.0)]);
        assert_eq!(h.app.selection.mask[4 * 16 + 4], 255);
        h.app.selection_feather_radius = 1;
        h.frames(2);
        h.click_label("Feather Selection");
        let selected = h.app.selection.mask.clone();
        let coverage = selected[4 * 16 + 4];
        assert!(coverage > 0 && coverage < 255);
        assert!(
            efude_canvas::composite_transparent(&h.app.doc)
                .chunks_exact(4)
                .all(|pixel| pixel[3] == layer_coverage)
        );
        let before = masked_move_roundtrip(&h.app.doc);
        let mut expected = before.clone();
        let mut expected_selection = Selection {
            mask: h.app.selection.mask.clone(),
            active: h.app.selection.active,
        };
        efude_canvas::translate_selection(
            &mut expected.layers[0],
            &mut expected_selection,
            16,
            16,
            4,
            0,
        );
        h.use_tool(Tool::Move);
        h.drag(&[v(5.0, 5.0), v(9.0, 5.0)]);
        assert!(h.app.move_origin.is_none());
        assert!(!h.app.history.is_active());
        assert_eq!(
            h.app.doc.layers[0].pixels.to_dense(),
            expected.layers[0].pixels.to_dense()
        );
        assert_eq!(
            masked_move_mask_values(&h.app.doc),
            masked_move_mask_values(&expected)
        );
        assert_eq!(h.app.selection.mask, expected_selection.mask);
        let rendered = efude_canvas::composite_transparent(&h.app.doc);
        let max_alpha = rendered
            .chunks_exact(4)
            .map(|pixel| pixel[3])
            .max()
            .unwrap();
        let remaining_alpha = ((255 - u16::from(coverage)) * u16::from(layer_coverage) + 127) / 255;
        assert_eq!(rendered[(4 * 16 + 4) * 4 + 3], remaining_alpha as u8);
        let moved_alpha = f32::from(coverage) / 255.0 * f32::from(layer_coverage) / 255.0;
        let base_alpha = f32::from(layer_coverage) / 255.0;
        let expected_destination_alpha =
            ((moved_alpha + base_alpha * (1.0 - moved_alpha)) * 255.0).round() as i32;
        assert!(
            (i32::from(rendered[(4 * 16 + 8) * 4 + 3]) - expected_destination_alpha).abs() <= 1
        );
        let moved = masked_move_roundtrip(&h.app.doc);
        h.app.undo();
        assert_eq!(
            h.app.doc.layers[0].pixels.to_dense(),
            before.layers[0].pixels.to_dense()
        );
        assert_eq!(
            masked_move_mask_values(&h.app.doc),
            masked_move_mask_values(&before)
        );
        assert_eq!(h.app.selection.mask, selected);
        assert!(
            efude_canvas::composite_transparent(&h.app.doc)
                .chunks_exact(4)
                .all(|pixel| pixel[3] == layer_coverage)
        );
        h.app.redo();
        assert_eq!(
            h.app.doc.layers[0].pixels.to_dense(),
            moved.layers[0].pixels.to_dense()
        );
        assert_eq!(
            masked_move_mask_values(&h.app.doc),
            masked_move_mask_values(&moved)
        );
        assert_eq!(h.app.selection.mask, expected_selection.mask);
        if layer_coverage == 0 {
            assert_eq!(
                max_alpha, 0,
                "UI Move revealed pixels hidden by the layer mask"
            );
        }
    }
}

#[test]
fn masked_transform_real_feather_apply_does_not_reveal_hidden_pixels() {
    let mut h = Harness::new(16, 16);
    h.app.language_english = true;
    h.app.zoom = 8.0;
    h.app.workspace = egui_dock::DockState::new(vec![layout::Pane::Canvas]);
    h.app.workspace.main_surface_mut().split_right(
        egui_dock::NodeIndex::root(),
        0.6,
        vec![layout::Pane::Tool],
    );
    h.fill_rect(0, 0, 16, 16, [255, 0, 0, 255]);
    let mut mask = efude_canvas::TilePixels::new(16, 16);
    mask.ensure_tile_filled(0, 0, [0; 4]);
    h.app.doc.layers[0].mask = Some(mask);
    h.app.canvas_texture_dirty = true;
    h.use_tool(Tool::RectangleSelect);
    h.drag(&[v(4.0, 4.0), v(6.0, 6.0)]);
    h.app.selection_feather_radius = 1;
    h.frames(2);
    h.click_label("Feather Selection");
    let selected = h.app.selection.mask.clone();
    assert_eq!(selected[4 * 16 + 4], 204);
    let before = masked_move_roundtrip(&h.app.doc);
    assert!(
        efude_canvas::composite_transparent(&before)
            .chunks_exact(4)
            .all(|pixel| pixel[3] == 0)
    );
    let mut expected = before.clone();
    let mut expected_selection = Selection {
        mask: selected.clone(),
        active: true,
    };
    let mut expected_history = History::default();
    expected_history.begin();
    efude_canvas::transform_selection(
        &mut expected.layers[0],
        &mut expected_selection,
        16,
        16,
        3.0,
        1.0,
        0.0,
        &mut expected_history,
    );
    expected_history.commit();
    h.use_tool(Tool::Move);
    h.app.transform_scale_x = 3.0;
    h.app.transform_scale_y = 1.0;
    h.app.transform_angle = 0.0;
    h.frames(2);
    if h.label_rect("Apply Transform").is_none() {
        h.click_label("Transform");
    }
    h.click_label("Apply Transform");
    assert!(!h.app.history.is_active());
    assert_eq!(
        h.app.doc.layers[0].pixels.to_dense(),
        expected.layers[0].pixels.to_dense()
    );
    assert_eq!(
        masked_move_mask_values(&h.app.doc),
        masked_move_mask_values(&expected)
    );
    assert_eq!(h.app.selection.mask, expected_selection.mask);
    let after = efude_canvas::composite_transparent(&h.app.doc);
    let max_alpha = after.chunks_exact(4).map(|pixel| pixel[3]).max().unwrap();
    let transformed = masked_move_roundtrip(&h.app.doc);
    h.app.undo();
    assert_eq!(
        h.app.doc.layers[0].pixels.to_dense(),
        before.layers[0].pixels.to_dense()
    );
    assert_eq!(
        masked_move_mask_values(&h.app.doc),
        masked_move_mask_values(&before)
    );
    assert_eq!(h.app.selection.mask, selected);
    assert!(
        efude_canvas::composite_transparent(&h.app.doc)
            .chunks_exact(4)
            .all(|pixel| pixel[3] == 0)
    );
    h.app.redo();
    assert_eq!(
        h.app.doc.layers[0].pixels.to_dense(),
        transformed.layers[0].pixels.to_dense()
    );
    assert_eq!(
        masked_move_mask_values(&h.app.doc),
        masked_move_mask_values(&transformed)
    );
    assert_eq!(h.app.selection.mask, expected_selection.mask);
    assert_eq!(
        max_alpha, 0,
        "Transform revealed pixels hidden by the layer mask"
    );
}

#[test]
fn masked_mesh_apply_preserves_visible_pixels_native_file_and_one_undo() {
    let mut h = Harness::new(4, 1);
    h.app.doc.layers[0].pixels.set_pixel(0, 0, [255, 0, 0, 255]);
    h.app.doc.layers[0].pixels.set_pixel(1, 0, [0, 0, 255, 255]);
    let mut mask = efude_canvas::TilePixels::new(4, 1);
    mask.ensure_tile_filled(0, 0, [255; 4]);
    mask.set_pixel(0, 0, [0; 4]);
    h.app.doc.layers[0].mask = Some(mask);
    h.app.doc = masked_move_roundtrip(&h.app.doc);
    h.app.selection = Selection {
        mask: vec![128, 0, 0, 0],
        active: true,
    };
    let before = h.app.doc.clone();
    let selected = h.app.selection.mask.clone();
    h.app.mesh_offsets = [[1.0, 0.0]; 16];
    // This is the command used by the tool panel's Apply Mesh Transform button.
    h.app.apply_mesh_warp();
    assert!(!h.app.history.is_active());
    assert_eq!(h.app.mesh_offsets, [[0.0; 2]; 16]);
    assert_eq!(h.app.selection.mask, [0, 128, 0, 0]);
    let warped = masked_move_roundtrip(&h.app.doc);
    h.app.undo();
    assert_eq!(
        h.app.doc.layers[0].pixels.to_dense(),
        before.layers[0].pixels.to_dense()
    );
    assert_eq!(
        masked_move_mask_values(&h.app.doc),
        masked_move_mask_values(&before)
    );
    assert_eq!(h.app.selection.mask, selected);
    h.app.redo();
    assert_eq!(
        h.app.doc.layers[0].pixels.to_dense(),
        warped.layers[0].pixels.to_dense()
    );
    assert_eq!(
        masked_move_mask_values(&h.app.doc),
        masked_move_mask_values(&warped)
    );
    assert_eq!(h.app.selection.mask, [0, 128, 0, 0]);
    let visible = efude_canvas::composite_transparent(&warped);
    assert_eq!(&visible[0..4], &[0, 0, 0, 0], "hidden source stays hidden");
    assert_eq!(
        &visible[4..8],
        &[0, 0, 255, 255],
        "hidden red must not hide or tint blue"
    );
}

#[test]
fn stage3_default_shortcuts_are_distinct() {
    let app = EfudeApp::default();
    assert!(app.conflicting_tool_keys().is_empty());
    assert_eq!(app.shortcuts.magic_wand_tool, "M");
    assert_eq!(app.shortcuts.quick_mask_tool, "K");
    assert_eq!(app.shortcuts.gradient_tool, "F");
    assert_eq!(app.shortcuts.shape_tool, "S");
    assert_eq!(app.shortcuts.crop_tool, "C");
}
#[test]
fn stage3_black_accepts_saturation_and_value_after_hue_change() {
    let mut app = EfudeApp::default();
    app.color = [0, 0, 0, 255];
    app.set_picker_hsv(0.5, 0.0, 0.0);
    app.set_picker_hsv(app.picker_hsv.h, 1.0, 1.0);
    assert_eq!(app.color, [0, 255, 255, 255]);
}
#[test]
fn stage3_hex_rejects_unicode_and_partial_input() {
    for text in ["aa", "é00000", "#12345g", "１２３４５６"] {
        assert!(color_panel::parse_hex(text).is_none());
    }
    assert_eq!(color_panel::parse_hex("#1234aB"), Some([18, 52, 171]));
}
#[test]
fn stage3_history_navigation_restores_layer_stack() {
    let mut app = EfudeApp::default();
    let count = app.doc.layers.len();
    app.add_raster_layer();
    app.add_raster_layer();
    app.go_to_history_step(0);
    assert_eq!(app.doc.layers.len(), count);
    app.go_to_history_step(2);
    assert_eq!(app.doc.layers.len(), count + 2);
}
#[test]
fn stage3_color_history_is_recent_unique_and_bounded() {
    let mut app = EfudeApp::default();
    for red in 0..18 {
        app.color = [red, 10, 20, 255];
        app.remember_color();
    }
    app.color = [5, 10, 20, 255];
    app.remember_color();
    assert_eq!(app.recent_colors.len(), 16);
    assert_eq!(app.recent_colors[0], app.color);
    assert_eq!(
        app.recent_colors
            .iter()
            .filter(|c| **c == app.color)
            .count(),
        1
    );
}

#[test]
fn stage3_selected_alpha_and_merge_restore_pixels() {
    let mut app = EfudeApp::default();
    app.doc = Document::new(8, 8);
    app.add_raster_layer();
    app.doc.layers[1].pixels.set_pixel(2, 3, [100, 50, 30, 128]);
    app.select_layer_alpha();
    assert_eq!(app.selection.mask[26], 128);
    app.merge_selected(false);
    assert_eq!(app.doc.layers.len(), 1);
    app.undo();
    assert_eq!(app.doc.layers.len(), 2);
}
#[test]
fn stage3_crop_restores_canvas_and_selection_on_undo() {
    let mut app = EfudeApp::default();
    app.doc = Document::new(12, 10);
    app.selection.rectangle(12, 10, (1, 1), (4, 6));
    let mask = app.selection.mask.clone();
    app.apply_crop([1, 1, 4, 6]);
    assert_eq!((app.doc.width, app.doc.height), (4, 6));
    assert!(!app.selection.active);
    app.undo();
    assert_eq!((app.doc.width, app.doc.height), (12, 10));
    assert_eq!(app.selection.mask, mask);
}
#[test]
fn stage3_transform_cancel_preserves_document_and_history() {
    let mut app = EfudeApp::default();
    app.doc = Document::new(12, 10);
    app.doc.layers[0].pixels.set_pixel(2, 3, [20, 30, 40, 255]);
    app.start_transform(true);
    assert!(app.transform_session.is_some());
    app.mesh_offsets[5] = [2., 3.];
    app.cancel_studio_session();
    assert_eq!(app.doc.layers[0].pixels.pixel(2, 3), [20, 30, 40, 255]);
    assert_eq!(app.history.undo_len(), 0);
}
#[test]
fn stage3_new_filters_have_distinct_operations() {
    use filters_ui::FilterKind::*;
    let app = EfudeApp::default();
    let ops: std::collections::HashSet<_> = [
        Invert,
        LuminanceToOpacity,
        Posterize,
        Threshold,
        ColorBalance,
        GradientMap,
        Outline,
    ]
    .map(|kind| format!("{:?}", app.filter_operation_for_tests(kind)))
    .into_iter()
    .collect();
    assert_eq!(ops.len(), 7);
}

#[test]
fn stage3_geometry_tools_commit_from_the_canvas() {
    for (tool, label) in [(Tool::Gradient, "グラデーション"), (Tool::Shape, "図形")] {
        let mut h = Harness::new(48, 32);
        h.app.switch_tool(tool);
        h.drag(&[v(8., 8.), v(36., 24.)]);
        assert!(h.pixel(16, 14)[3] > 0, "{tool:?}");
        assert_eq!(h.app.history.undo_labels(), [label]);
        h.app.undo();
        assert_eq!(h.pixel(16, 14)[3], 0);
    }
}
#[test]
fn stage3_free_transform_moves_pixels_and_undo_restores_source() {
    let mut h = Harness::new(64, 48);
    h.app.doc.layers[0]
        .pixels
        .set_pixel(32, 24, [120, 20, 10, 255]);
    h.app.start_transform(false);
    h.drag(&[v(32., 24.), v(40., 28.)]);
    assert_eq!(h.pixel(32, 24)[3], 255);
    h.app.commit_transform();
    assert_eq!(h.pixel(40, 28)[3], 255);
    assert_eq!(h.pixel(32, 24)[3], 0);
    h.app.undo();
    assert_eq!(h.pixel(32, 24)[3], 255);
}
#[test]
fn stage3_tab_switch_cancels_mesh_session() {
    let mut h = Harness::new(48, 32);
    h.app.add_raster_layer();
    h.app.open_document_tab();
    h.app.start_transform(true);
    assert!(h.app.transform_session.is_some());
    h.app.switch_tab(0);
    assert!(h.app.transform_session.is_none());
}
#[test]
fn stage3_canvas_brush_preserves_locked_alpha() {
    let mut h = Harness::new(48, 32);
    h.app.doc.layers[0]
        .pixels
        .set_pixel(24, 16, [240, 220, 210, 130]);
    h.app.doc.layers[0].alpha_lock = true;
    h.drag(&[v(12., 16.), v(36., 16.)]);
    assert_eq!(h.pixel(18, 16)[3], 0);
    assert_eq!(h.pixel(24, 16)[3], 130);
    assert_ne!(h.pixel(24, 16)[0], 240);
}

fn modified_drag(h: &mut Harness, a: Vec2, b: Vec2, mods: egui::Modifiers) {
    let a = h.screen(a);
    let b = h.screen(b);
    h.frame_modified(vec![egui::Event::PointerMoved(a)], mods);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        pressed,
        button: egui::PointerButton::Primary,
        modifiers: mods,
    };
    h.frame_modified(vec![button(a, true)], mods);
    h.frame_modified(vec![egui::Event::PointerMoved(b)], mods);
    h.frame_modified(vec![button(b, false)], mods);
    h.frames(2);
}
#[test]
fn stage3_alt_samples_and_ctrl_alt_resizes_without_painting() {
    let mut h = Harness::new(64, 48);
    let pos = v(32.1, 24.1);
    h.app.doc.layers[0]
        .pixels
        .set_pixel(32, 24, [240, 100, 20, 255]);
    h.app.eyedropper_radius = 0;
    modified_drag(&mut h, pos, pos, egui::Modifiers::ALT);
    assert_eq!(h.app.color, [240, 100, 20, 255]);
    assert_eq!(h.app.tool, Tool::Brush);
    let size = h.app.size;
    modified_drag(
        &mut h,
        pos,
        pos + v(10., 0.),
        egui::Modifiers::ALT | egui::Modifiers::CTRL,
    );
    assert!(h.app.size > size);
    assert_eq!(h.app.history.undo_len(), 0);
}
#[test]
fn stage3_shift_connects_to_the_last_stroke_in_one_step() {
    let mut h = Harness::new(64, 48);
    h.app.size = 2.;
    h.click(v(12., 24.));
    modified_drag(&mut h, v(48., 24.), v(48., 24.), egui::Modifiers::SHIFT);
    assert!(h.pixel(30, 24)[3] > 0);
    assert_eq!(h.app.history.undo_len(), 2);
    h.app.undo();
    assert_eq!(h.pixel(30, 24)[3], 0);
}
#[test]
fn stage3_crop_drag_waits_for_enter_and_escape_discards_frame() {
    let mut h = Harness::new(64, 48);
    h.use_tool(Tool::Crop);
    h.drag(&[v(8., 10.), v(36., 34.)]);
    h.key(egui::Key::Escape, true);
    h.key(egui::Key::Escape, false);
    h.key(egui::Key::Enter, true);
    h.key(egui::Key::Enter, false);
    assert_eq!(h.app.history.undo_len(), 0);
    h.drag(&[v(8., 10.), v(36., 34.)]);
    h.key(egui::Key::Enter, true);
    h.key(egui::Key::Enter, false);
    assert_eq!((h.app.doc.width, h.app.doc.height), (28, 24));
    assert_eq!(h.app.history.undo_len(), 1);
}
#[test]
fn stage3_mesh_handle_preview_and_commit_share_fixed_grid() {
    let mut h = Harness::new(49, 49);
    h.app.doc.layers[0].pixels.set_pixel(16, 16, [255; 4]);
    h.app.start_transform(true);
    h.drag(&[v(16.5, 16.5), v(21.5, 19.5)]);
    assert_eq!(h.app.history.undo_len(), 0);
    assert_eq!(h.app.mesh_offsets[5].map(f32::round), [5., 3.]);
    h.key(egui::Key::Enter, true);
    h.key(egui::Key::Enter, false);
    assert_eq!(h.app.history.undo_len(), 1);
    assert_ne!(h.pixel(16, 16)[3], 255);
    h.app.undo();
    assert_eq!(h.pixel(16, 16), [255; 4]);
}
#[test]
fn stage3_folder_merge_is_one_reversible_edit() {
    let mut h = Harness::new(32, 24);
    h.app.doc.layers[0].kind = LayerKind::Folder;
    let mut child = efude_canvas::Layer::new(2, "child", 32, 24);
    child.parent_id = Some(h.app.doc.layers[0].id);
    child.pixels.set_pixel(8, 8, [255; 4]);
    h.app.doc.layers.push(child);
    h.app.merge_selected(true);
    assert_eq!(h.app.doc.layers.len(), 1);
    assert_eq!(h.pixel(8, 8), [255; 4]);
    h.app.undo();
    assert_eq!(h.app.doc.layers.len(), 2);
}

#[test]
fn stage3_sv_click_from_black_changes_the_actual_brush_color() {
    let mut h = Harness::new(64, 48);
    h.app.color = [0, 0, 0, 255];
    h.frames(2);
    let tex = h.app.sv_texture.as_ref().unwrap().1.id();
    let square = h
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Mesh(mesh) if mesh.texture_id == tex => Some(mesh.calc_bounds()),
            _ => None,
        })
        .expect("SV square is painted");
    h.click_screen(square.center());
    let [r, g, b, _] = h.app.color;
    assert!(r > 0 && (r != g || g != b));
}
#[test]
fn stage3_color_keys_and_new_tool_bindings_work_in_the_workspace() {
    let mut h = Harness::new(48, 32);
    h.app.color = [255, 0, 0, 255];
    h.app.secondary_color = [0, 0, 255, 255];
    h.app.transparent_color = true;
    for (key, tool) in [
        (egui::Key::M, Tool::MagicWand),
        (egui::Key::K, Tool::QuickMask),
        (egui::Key::F, Tool::Gradient),
        (egui::Key::S, Tool::Shape),
        (egui::Key::C, Tool::Crop),
        (egui::Key::G, Tool::SelectionBrush),
    ] {
        h.key(key, true);
        h.key(key, false);
        assert_eq!(h.app.tool, tool);
    }
    h.key(egui::Key::X, true);
    h.key(egui::Key::X, false);
    assert_eq!(h.app.color, [0, 0, 255, 255]);
    assert!(!h.app.transparent_color);
    h.key(egui::Key::D, true);
    h.key(egui::Key::D, false);
    assert_eq!(
        (h.app.color, h.app.secondary_color),
        ([0, 0, 0, 255], [255; 4])
    );
    h.key(egui::Key::H, true);
    h.key(egui::Key::H, false);
    assert!(h.app.flip_x);
}

#[test]
fn stage3_blur_uses_existing_paint_without_adding_a_foreground_swatch() {
    let mut h = Harness::new(48, 32);
    h.fill_rect(5, 3, 24, 29, [220, 100, 20, 255]);
    h.use_tool(Tool::Blur);
    h.app.color = [0, 255, 0, 255];
    h.drag(&[v(20., 16.), v(32., 16.)]);
    assert!(h.app.history.can_undo());
    assert!(h.app.recent_colors.is_empty());
}

#[test]
fn stage5_alpha_lock_guards_pixel_edits() {
    let mut app = EfudeApp::default();
    app.doc = Document::new(3, 1);
    for (x, a) in [0, 128, 255].into_iter().enumerate() {
        app.doc.layers[0]
            .pixels
            .set_pixel(x as u32, 0, [0, 0, 0, a]);
    }
    app.doc.layers[0].alpha_lock = true;
    let alpha = |app: &EfudeApp| {
        (0..3)
            .map(|x| app.doc.layers[0].pixels.pixel(x, 0)[3])
            .collect::<Vec<_>>()
    };
    app.paste_preview = Some((3, 1, vec![255; 12], Vec2::ZERO));
    app.commit_paste_preview();
    assert_eq!(alpha(&app), [0, 128, 255]);
    app.delete_selected_pixels();
    app.copy_selection(true);
    assert_eq!(alpha(&app), [0, 128, 255]);
    for x in 0..3 {
        app.fill_at(x, 0);
    }
    assert_eq!(alpha(&app), [0, 128, 255]);
    app.start_transform(false);
    assert!(app.transform_session.is_none());
    app.begin_move((0, 0));
    assert!(app.move_origin.is_none());
}
#[test]
fn stage5_mask_edit_guards_transform_filter_and_paste() {
    let mut app = EfudeApp::default();
    app.doc = Document::new(1, 1);
    app.doc.layers[0].mask = Some(efude_canvas::TilePixels::new(1, 1));
    app.editing_mask = true;
    app.start_transform(false);
    assert!(app.transform_session.is_none());
    app.apply_auto_levels(&egui::Context::default());
    assert!(!app.filter_pending);
    app.paste_preview = Some((1, 1, vec![255; 4], Vec2::ZERO));
    app.commit_paste_preview();
    assert_eq!(app.doc.layers[0].pixels.pixel(0, 0), [0; 4]);
}
#[test]
fn stage5_folder_selection_uses_visible_child_alpha() {
    let mut app = EfudeApp::default();
    app.doc = Document::new(2, 1);
    app.select_layer_alpha();
    assert!(!app.selection.active);
    app.doc.layers[0].kind = LayerKind::Folder;
    app.select_layer_alpha();
    assert!(!app.selection.active);
    let mut l = efude_canvas::Layer::new(2, "child", 2, 1);
    l.parent_id = Some(1);
    l.pixels.set_pixel(1, 0, [0, 0, 0, 128]);
    app.doc.layers.push(l);
    app.select_layer_alpha();
    assert_eq!(app.selection.mask, [0, 128]);
}
#[test]
fn stage5_history_follows_mask_layer_by_id() {
    let mut app = EfudeApp::default();
    app.doc = Document::new(1, 1);
    app.add_raster_layer();
    for l in &mut app.doc.layers {
        l.mask = Some(efude_canvas::TilePixels::new(1, 1));
    }
    app.history.move_layer(&mut app.doc.layers, 1, 0);
    app.selected_layer = 0;
    app.editing_mask = true;
    let id = app.doc.layers[0].id;
    app.undo();
    assert_eq!(app.doc.layers[app.selected_layer].id, id);
    assert!(app.editing_mask);
}
#[test]
fn stage5_clear_history_and_english_psd_labels() {
    let mut app = EfudeApp::default();
    app.language_english = false;
    app.clear_all_layers();
    assert_eq!(
        app.history.undo_labels().into_iter().last().unwrap(),
        "レイヤーをすべて削除"
    );
    app.language_english = true;
    app.doc.layers[0].pixels.set_pixel(0, 0, [255; 4]);
    app.merge_visible(true);
    assert!(app.doc.layers.last().unwrap().name.is_ascii());
    for w in [
        "透明ピクセルのロック設定はPSDに保存されません",
        "レイヤーカラーを画素に焼き込みました",
    ] {
        assert!(localize_io_warning(w, true).is_ascii());
    }
}

#[test]
fn stage5_shortcuts_ignore_repeat_modifiers_and_respect_user_binding() {
    use egui::{Event, Key, Modifiers};
    let mut h = Harness::new(8, 8);
    h.app.add_raster_layer();
    for (key, modifiers, repeat) in [
        (Key::H, Modifiers::NONE, true),
        (Key::H, Modifiers::SHIFT, false),
        (Key::X, Modifiers::NONE, true),
        (Key::E, Modifiers::COMMAND, true),
        (Key::E, Modifiers::COMMAND | Modifiers::SHIFT, false),
    ] {
        if repeat {
            // egui derives the repeat flag from its held-key set. Seed that set
            // on a frame with a different chord, so no fixed action fires.
            h.frame_modified(
                vec![Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::ALT,
                }],
                Modifiers::ALT,
            );
        }
        let before = h.app.color;
        h.frame_modified(
            vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat,
                modifiers,
            }],
            modifiers,
        );
        assert!(!h.app.flip_x);
        assert_eq!(h.app.color, before);
        assert_eq!(h.app.doc.layers.len(), 2);
        h.key(key, false);
    }
    let dir = tempfile::tempdir().unwrap();
    h.app.doc_path = Some(dir.path().join("binding.efude"));
    h.app.shortcuts.save = "E".into();
    h.frame_modified(
        vec![Event::Key {
            key: Key::E,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        }],
        Modifiers::COMMAND,
    );
    assert_eq!(h.app.doc.layers.len(), 2);
}

#[test]
fn stage5_parent_opacity_requires_confirmation() {
    let mut app = EfudeApp::default();
    app.doc = Document::new(1, 1);
    app.doc.layers[0].kind = LayerKind::Folder;
    app.doc.layers[0].opacity = 0.5;
    for id in [2, 3] {
        let mut l = efude_canvas::Layer::new(id, "child", 1, 1);
        l.parent_id = Some(1);
        l.pixels.set_pixel(0, 0, [255; 4]);
        app.doc.layers.push(l);
    }
    app.selected_layer = 2;
    app.merge_selected(false);
    assert_eq!(efude_canvas::composite_transparent(&app.doc)[3], 192);
    assert_eq!(app.doc.layers.len(), 3);
    assert!(matches!(
        app.pending_merge,
        Some((
            _,
            _,
            _,
            efude_canvas::MergeAppearanceReason::AncestorOpacityOrMask
        ))
    ));
    app.resolve_merge_confirmation(false);
    assert_eq!(app.history.undo_len(), 0);
    app.merge_selected(false);
    app.resolve_merge_confirmation(true);
    assert_eq!(app.doc.layers.len(), 2);
    app.undo();
    assert_eq!(efude_canvas::composite_transparent(&app.doc)[3], 192);
}

#[test]
fn stage5_filter_lock_covers_transparent_and_partial_alpha() {
    for filter in [
        efude_canvas::filters::Filter::LuminanceToOpacity,
        efude_canvas::filters::Filter::Outline {
            width: 1,
            outside_only: true,
            color: [0, 0, 0, 255],
        },
    ] {
        let mut l = efude_canvas::Layer::new(1, "ink", 3, 1);
        l.alpha_lock = true;
        for (x, a) in [0, 128, 255].into_iter().enumerate() {
            l.pixels.set_pixel(x as u32, 0, [180, 70, 80, a]);
        }
        run_filter(&mut l, 3, 1, FilterOperation::Image(filter), (0, 0));
        assert_eq!(l.pixels.pixel(0, 0), [0; 4]);
        assert_eq!(l.pixels.pixel(1, 0)[3], 128);
        assert_eq!(l.pixels.pixel(2, 0)[3], 255);
    }
}

#[test]
fn stage5_drawing_color_retains_straight_rgb_at_zero_alpha() {
    let mut app = EfudeApp::default();
    app.color = [255, 0, 0, 128];
    app.remember_color();
    app.palette.push(app.color);
    app.color = *app.palette.last().unwrap();
    assert_eq!(app.color, [255, 0, 0, 128]);
    app.color[3] = 0;
    app.set_picker_hsv(0., 1., 1.);
    app.color[3] = 255;
    assert_eq!(app.color, [255, 0, 0, 255]);
}
#[test]
fn stage5_cancelled_save_preserves_pending_transform() {
    let mut app = EfudeApp::default();
    app.start_transform(false);
    assert!(
        !app.save_to_chosen_path(None, &egui::Context::default())
            .unwrap()
    );
    assert!(app.transform_session.is_some());
    app.cancel_studio_session();
    app.studio.crop = Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(4.)));
    assert!(
        !app.save_to_chosen_path(None, &egui::Context::default())
            .unwrap()
    );
    assert!(app.studio.crop.is_some());
}

#[test]
fn stage5_large_document_previews_stay_within_view_and_device_budget() {
    let mut app = EfudeApp::default();
    app.doc = Document::new(20000, 20000);
    app.doc.layers[0].pixels.set_pixel(10000, 10000, [255; 4]);
    let ctx = egui::Context::default();
    let _ = ctx.run(Default::default(), |ctx| {
        let area = Rect::from_min_size(Pos2::ZERO, Vec2::splat(256.));
        let region = app
            .preview_region(
                area,
                area,
                0.01,
                ctx.pixels_per_point(),
                app.max_texture_side(ctx).min(2048),
            )
            .unwrap();
        for tool in [Tool::Shape, Tool::Gradient] {
            app.tool = tool;
            app.studio.drag = Some((Vec2::splat(200.), Vec2::splat(19000.)));
            app.preview_drawing(ctx, region, format!("{tool:?}"));
            assert!(
                app.studio
                    .preview
                    .as_ref()
                    .unwrap()
                    .1
                    .size()
                    .iter()
                    .all(|&v| v <= 256)
            );
        }
        for mesh in [false, true] {
            app.start_transform(mesh);
            app.transform_scale_x = 2.;
            app.mesh_offsets[5] = [100., 50.];
            app.preview_transform(ctx, region, format!("mesh {mesh}"));
            assert!(
                app.studio
                    .preview
                    .as_ref()
                    .unwrap()
                    .1
                    .size()
                    .iter()
                    .all(|&v| v <= 256)
            );
        }
    });
}

#[test]
fn stage5_text_entry_owns_enter_during_paste() {
    let mut h = Harness::new(32, 32);
    h.app.start_paste_preview(&h.ctx, 1, 1, vec![255; 4]);
    let text_id = egui::Id::new("paste-focus");
    let mut text = String::new();
    let _ = h.ctx.run(Default::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add(egui::TextEdit::singleline(&mut text).id(text_id))
                .request_focus();
        });
    });
    assert!(h.ctx.wants_keyboard_input());
    h.key(egui::Key::Enter, true);
    assert!(h.app.paste_preview.is_some());
    assert_eq!(h.app.history.undo_len(), 0);
}
#[test]
fn stage5_brush_and_shape_use_same_straight_color() {
    let mut h = Harness::new(32, 32);
    h.app.color = [255, 0, 0, 128];
    h.click(v(8., 8.));
    let ink = h.pixel(8, 8);
    assert_eq!(&ink[..3], &[255, 0, 0]);
    assert!(ink[3] > 0);
    h.use_tool(Tool::Shape);
    h.drag(&[v(18., 18.), v(28., 28.)]);
    assert_eq!(h.pixel(23, 23), [255, 0, 0, 128]);
}

#[test]
fn stage5_history_jump_stops_after_first_stationary_step() {
    let mut attempts = 0;
    layout::walk_history(7, 0, |_| {
        attempts += 1;
        assert!(attempts <= 1);
        7
    });
    assert_eq!(attempts, 1);
}
#[test]
fn stage5_merge_drops_deleted_reference_ids() {
    let mut app = EfudeApp::default();
    app.doc = Document::new(1, 1);
    app.add_raster_layer();
    let id = app.doc.layers[app.selected_layer].id;
    app.fill_reference_layer = id;
    app.selection_reference_layer = id;
    app.comic_ui.effect_layer = Some(id);
    app.merge_selected(false);
    assert_eq!(app.doc.layers.len(), 1);
    assert_eq!(
        (
            app.fill_reference_layer,
            app.selection_reference_layer,
            app.comic_ui.effect_layer
        ),
        (0, 0, None)
    );
}

#[test]
fn stage7_fixed_key_yields_to_one_configured_tool() {
    let mut h = Harness::new(16, 16);
    h.app.shortcuts.gradient_tool = "H".into();
    h.key(egui::Key::H, true);
    assert_eq!(h.app.tool, Tool::Gradient);
    assert!(!h.app.flip_x);
    h.key(egui::Key::H, false);
    h.app.shortcuts.brush_tool = "H".into();
    h.app.tool = Tool::Fill;
    h.key(egui::Key::H, true);
    assert_eq!(h.app.tool, Tool::Fill);
    assert!(!h.app.flip_x);
}

#[test]
fn stage7_rendering_swatches_preserves_transparent_rgb() {
    let mut app = EfudeApp::default();
    app.color = [255, 31, 77, 0];
    app.secondary_color = [45, 90, 180, 0];
    let ctx = egui::Context::default();
    for _ in 0..3 {
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.color_ui(ui, ctx));
        });
        assert_eq!(app.color, [255, 31, 77, 0]);
        assert_eq!(app.secondary_color, [45, 90, 180, 0]);
    }
    app.color[3] = 255;
    assert_eq!(app.color, [255, 31, 77, 255]);
}

#[test]
fn stage7_invalid_vector_scale_preserves_preview_and_history() {
    let mut h = Harness::new(32, 32);
    h.app.add_vector_layer();
    h.app.vector_dabs(&[InkPoint::new(5., 8., 1., 0)]);
    h.app.finish_vector_stroke();
    let index = h.app.selected_layer;
    h.app.selection.rectangle(32, 32, (1, 1), (16, 16));
    let before = h.app.doc.layers[index].vector.clone();
    let pixels = h.app.doc.layers[index].pixels.to_dense();
    let mask = h.app.selection.mask.clone();
    let token = h.app.history.state_token();
    for (x, y) in [(0., 1.), (1., 0.), (1e-8, 1.), (1., f32::NAN)] {
        h.app.language_english = x != 0.;
        h.app.start_transform(false);
        h.app.transform_scale_x = x;
        h.app.transform_scale_y = y;
        let page = shape_gradient::PreviewRegion::new(
            Rect::from_min_size(Pos2::ZERO, Vec2::splat(32.)),
            1.,
            32,
        );
        let expected = efude_canvas::composite_display(&h.app.doc, h.app.display_checker());
        let output = h.ctx.run(Default::default(), |ctx| {
            h.app.preview_transform(ctx, page, format!("scale {x} {y}"))
        });
        let texture = h.app.studio.preview.as_ref().unwrap().1.id();
        let delta = output
            .textures_delta
            .set
            .iter()
            .find(|(id, _)| *id == texture)
            .unwrap();
        let egui::ImageData::Color(image) = &delta.1.image else {
            panic!("expected composite preview")
        };
        assert_eq!(
            image.pixels,
            egui::ColorImage::from_rgba_unmultiplied([32, 32], &expected).pixels
        );
        assert_eq!(h.app.doc.layers[index].vector, before);
        h.app.commit_transform();
        assert_eq!(h.app.doc.layers[index].vector, before);
        assert_eq!(h.app.doc.layers[index].pixels.to_dense(), pixels);
        assert_eq!(h.app.selection.mask, mask);
        assert_eq!(h.app.history.state_token(), token);
        assert!(h.app.status.contains('0'));
    }
}

#[test]
fn stage7_oversize_canvas_and_navigator_bound_all_uploads() {
    check_oversize_tools(30_000, 8);
}

#[test]
fn tall_canvas_previews_and_commits_all_four_tools() {
    check_oversize_tools(8, 30_000);
}

fn check_oversize_tools(w: u32, h: u32) {
    let mut app = EfudeApp::default();
    app.doc = Document::new(w, h);
    app.navigator_center = v(w as f32 / 2., h as f32 / 2.);
    app.doc.layers[0].pixels.set_pixel(w / 2, h / 2, [255; 4]);
    let ctx = egui::Context::default();
    app.workspace = egui_dock::DockState::new(vec![layout::Pane::Canvas]);
    app.zoom = 64.;
    let frame = |app: &mut EfudeApp, events: Vec<egui::Event>| {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SCREEN)),
            max_texture_side: Some(8192),
            events,
            ..Default::default()
        };
        let output = ctx.run(input, |ctx| {
            app.update_ui(ctx);
            egui::Window::new("Navigator test")
                .default_pos(Pos2::new(20., 20.))
                .default_width(160.)
                .show(ctx, |ui| {
                    ctx.memory_mut(|m| m.set_everything_is_visible(true));
                    app.navigator_ui(ui, ctx);
                    ctx.memory_mut(|m| m.set_everything_is_visible(false));
                });
        });
        for (_, delta) in output.textures_delta.set {
            assert!(delta.image.size().iter().all(|&side| side <= 8192));
        }
        assert!(
            app.navigator_texture
                .as_ref()
                .is_some_and(|t| t.size()[0] <= 1280)
        );
    };
    for _ in 0..3 {
        frame(&mut app, vec![]);
    }
    let region = app.canvas_region.unwrap();
    assert!(region.rect.size().max_elem() < 30_000. && region.size.iter().all(|&n| n <= 1280));
    let (rect, scale) = app.canvas_screen.unwrap();
    let delta = if w > h {
        v(20., 2. * scale)
    } else {
        v(2. * scale, 20.)
    };
    let a = rect.center() - delta;
    let b = rect.center() + delta;
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        pressed,
        button: egui::PointerButton::Primary,
        modifiers: egui::Modifiers::NONE,
    };
    for tool in [Tool::Shape, Tool::Gradient] {
        app.tool = tool;
        let token = app.history.state_token();
        frame(&mut app, vec![egui::Event::PointerMoved(a)]);
        frame(&mut app, vec![button(a, true)]);
        frame(&mut app, vec![egui::Event::PointerMoved(b)]);
        assert!(app.studio.preview.is_some(), "{tool:?}");
        frame(&mut app, vec![button(b, false)]);
        assert_ne!(app.history.state_token(), token);
    }
    for mesh in [false, true] {
        let x = w as i32 / 2;
        let y = h as i32 / 2;
        app.selection
            .rectangle(w, h, (x - 30, y - 30), (x + 30, y + 30));
        let token = app.history.state_token();
        app.start_transform(mesh);
        app.transform_scale_x = -1.;
        app.mesh_offsets[5] = [2., 1.];
        frame(&mut app, vec![]);
        assert!(app.studio.preview.is_some());
        app.commit_transform();
        assert_ne!(app.history.state_token(), token, "mesh={mesh}");
        frame(&mut app, vec![]);
    }
}

#[test]
fn stage7_tall_navigator_fits_the_visible_panel() {
    let mut app = EfudeApp::default();
    app.doc = Document::new(8, 30_000);
    let ctx = egui::Context::default();
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SCREEN)),
        max_texture_side: Some(8192),
        ..Default::default()
    };
    let output = ctx.run(input, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            ctx.memory_mut(|m| m.set_everything_is_visible(true));
            app.navigator_ui(ui, ctx);
        });
    });
    let texture = app.navigator_texture.as_ref().unwrap();
    assert!(texture.size()[1] <= SCREEN.y as usize);
    let image = output
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Mesh(m) if m.texture_id == texture.id() => Some(m.calc_bounds()),
            _ => None,
        })
        .unwrap();
    assert!(
        image.height() <= SCREEN.y + 0.01,
        "navigator height {}",
        image.height()
    );
}

#[test]
fn upper_clip_merge_can_be_cancelled_then_confirmed() {
    let mut h = Harness::new(1, 1);
    h.app.doc.layers[0].pixels.set_pixel(0, 0, [0, 0, 0, 128]);
    for _ in 0..2 {
        h.app.add_raster_layer();
        let layer = &mut h.app.doc.layers[h.app.selected_layer];
        layer.clipping = true;
        layer.pixels.set_pixel(0, 0, [255; 4]);
    }
    h.app.selected_layer = 1;
    h.app.language_english = true;
    let before = efude_canvas::composite_transparent(&h.app.doc);
    assert_eq!(before[3], 224);
    h.app.merge_selected(false);
    assert!(h.app.pending_merge.is_some());
    h.frames(3);
    h.click_label("Cancel");
    assert!(h.app.pending_merge.is_none());
    assert_eq!(efude_canvas::composite_transparent(&h.app.doc), before);
    h.app.merge_selected(false);
    h.frames(3);
    h.click_label("Merge");
    assert_eq!(h.app.doc.layers.len(), 2);
    assert_eq!(efude_canvas::composite_transparent(&h.app.doc)[3], 239);
}

#[test]
fn oversize_paste_keeps_both_ends_at_original_resolution() {
    for (w, h) in [(30_000, 8), (8, 30_000)] {
        let mut app = EfudeApp::default();
        app.doc = Document::new(w, h);
        app.workspace = egui_dock::DockState::new(vec![layout::Pane::Canvas]);
        let mut pixels = vec![0; (w * h * 4) as usize];
        pixels[..4].copy_from_slice(&[7, 8, 9, 255]);
        let last = pixels.len() - 4;
        pixels[last..].copy_from_slice(&[150, 40, 70, 255]);
        let mut clipboard = Some(pixels);
        let ctx = egui::Context::default();
        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SCREEN)),
                max_texture_side: Some(8192),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                if let Some(pixels) = clipboard.take() {
                    app.start_paste_preview(ctx, w, h, pixels);
                }
                app.update_ui(ctx);
            });
        }
        assert!(
            app.paste_texture
                .as_ref()
                .unwrap()
                .size()
                .iter()
                .all(|&n| (1..=8192).contains(&n))
        );
        app.commit_paste_preview();
        assert_eq!(app.doc.layers[0].pixels.pixel(0, 0), [7, 8, 9, 255]);
        assert_eq!(
            app.doc.layers[0].pixels.pixel(w - 1, h - 1),
            [150, 40, 70, 255]
        );
    }
}

#[test]
fn single_pixel_mesh_drag_selects_each_nearest_grid_point() {
    let mut h = Harness::new(32, 32);
    h.app.selection.rectangle(32, 32, (12, 14), (12, 14));
    h.app.zoom = 1.;
    for i in 0..16 {
        h.app.start_transform(true);
        h.frames(2);
        let point = v(12.5 + (i % 4) as f32 / 3., 14.5 + (i / 4) as f32 / 3.);
        h.drag(&[point, point + v(4., 3.)]);
        assert_eq!(h.app.mesh_offsets[i].map(f32::round), [4., 3.], "point {i}");
    }
}

#[test]
fn layer_merge_checks_only_run_for_open_menus() {
    let mut h = Harness::new(8, 8);
    h.app.doc.layers[0].pixels.set_pixel(2, 2, [255; 4]);
    h.app.add_raster_layer();
    h.app.doc.layers[1].pixels.set_pixel(2, 2, [255; 4]);
    h.app.add_raster_layer();
    h.app.doc.layers[2].clipping = true;
    h.app.doc.layers[2].pixels.set_pixel(2, 2, [255; 4]);
    h.app.language_english = true;
    let tab = h.app.workspace.find_tab(&layout::Pane::Layers).unwrap();
    h.app.workspace.set_active_tab(tab);
    layer_panel::MERGE_CHECKS.set(0);
    h.frames(3);
    assert_eq!(layer_panel::MERGE_CHECKS.get(), 0);
    let id = h.app.doc.layers[2].id;
    let row = h
        .app
        .layer_rows
        .iter()
        .find(|(layer, _)| *layer == id)
        .unwrap()
        .1;
    h.move_to(row.center());
    h.button(true, egui::PointerButton::Secondary);
    h.button(false, egui::PointerButton::Secondary);
    h.frames(2);
    assert!(layer_panel::MERGE_CHECKS.get() > 0);
    h.click_label("Merge down");
    assert_eq!(h.app.doc.layers.len(), 2);
}

#[test]
fn swatch_popup_restores_foreground_and_background_rgb() {
    for background in [false, true] {
        let mut h = Harness::new(8, 8);
        h.app.workspace =
            egui_dock::DockState::new(vec![layout::Pane::Canvas, layout::Pane::Color]);
        let color = h.app.workspace.find_tab(&layout::Pane::Color).unwrap();
        h.app.workspace.set_active_tab(color);
        h.app.language_english = true;
        h.app.color = [255, 31, 77, 0];
        h.app.secondary_color = [45, 90, 180, 0];
        h.frames(3);
        let swap = h.label_rect("⇄").unwrap();
        let pos = swap.left_center()
            + if background {
                v(-20., 9.)
            } else {
                v(-45., -6.)
            };
        h.click_screen(pos);
        assert!(h.label_rect("Opacity").is_some(), "swatch opacity slider");
        // The popup paints after the matching value in the panel below it.
        let popup_value = h.label_rects("0%").next_back().unwrap();
        h.click_screen(popup_value.center());
        h.frame_with(vec![egui::Event::Text("100".into())]);
        h.key(egui::Key::Enter, true);
        h.key(egui::Key::Enter, false);
        if background {
            assert_eq!(h.app.secondary_color, [45, 90, 180, 255]);
            assert_eq!(h.app.color, [255, 31, 77, 0]);
        } else {
            assert_eq!(h.app.color, [255, 31, 77, 255]);
            assert_eq!(h.app.secondary_color, [45, 90, 180, 0]);
        }
    }
}

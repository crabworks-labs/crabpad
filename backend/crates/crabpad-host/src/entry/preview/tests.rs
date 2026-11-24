use super::*;

#[test]
fn preview_timer_wait_contract_sleeps_when_idle_and_bounds_due_work() {
    assert_eq!(preview_timer_wait("-1"), None);
    assert_eq!(preview_timer_wait(""), None);
    assert_eq!(preview_timer_wait("NaN"), None);
    assert_eq!(preview_timer_wait("Infinity"), None);
    assert_eq!(preview_timer_wait("0"), Some(std::time::Duration::from_millis(1)));
    assert_eq!(preview_timer_wait("0.5"), Some(std::time::Duration::from_millis(1)));
    assert_eq!(preview_timer_wait("300"), Some(std::time::Duration::from_millis(300)));
}

#[test]
fn product_preview_css_transition_uses_same_timed_snapshot_and_idle_deadline() {
    use std::time::{Duration, Instant};
    let mut preview = VlineWindowApp::new(None);
    let mut app = VlineApp::from_source("globalThis.VLINE={mount(){return ''},take(){return ''},timerWaitMs(){return '-1'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}", None, None);
    app.tree_mut().replay(&crate::vline::parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fposition\x1fabsolute\x1ey\x1f2\x1fwidth\x1f20px\x1ey\x1f2\x1fheight\x1f20px\x1ey\x1f2\x1ftransition\x1fwidth 100ms linear"));
    let mut font = FontSystem::new();
    let start = Instant::now();
    settle_vline_scaled_at(&mut app, &mut font, 200.0, 100.0, 1.0, Some(start)).unwrap();
    app.tree_mut().replay(&crate::vline::parse_ops("y\x1f2\x1fwidth\x1f60px"));
    for (ms, width) in [(0, 20.0), (50, 40.0), (100, 60.0)] {
        let now = start + Duration::from_millis(ms);
        let (tree, layout) = settle_vline_scaled_at(&mut app, &mut font, 200.0, 100.0, 1.0, Some(now)).unwrap();
        assert_eq!(layout.rects[&2].w, width, "product preview elapsed={ms}");
        assert_eq!(layout.hit_test_deep(&tree, width - 1.0, 10.0), Some(2));
    }
    assert_eq!(app.css_deadline(), None);
    app.tree_mut().replay(&crate::vline::parse_ops("y\x1f2\x1fwidth\x1f20px"));
    settle_vline_scaled_at(&mut app, &mut font, 200.0, 100.0, 1.0, Some(start + Duration::from_millis(110))).unwrap();
    preview.app = Some(app);
    assert!(preview.css_animation_due(start + Duration::from_millis(150)));
    preview.set_animation_visible(false);
    assert!(!preview.css_animation_due(start + Duration::from_secs(60)));
    assert_eq!(preview.app.as_ref().unwrap().css_deadline(), None);
}

#[test]
fn product_preview_animation_deadline_is_independent_of_vue_timer_ops() {
    use crate::render::image::{Asset, ImageContext, ImageFrame};
    use std::sync::Arc;
    use std::time::{Duration, Instant};
    let mut preview = VlineWindowApp::new(None);
    let mut app = VlineApp::from_source("globalThis.VLINE={mount(){return ''},take(){return ''},timerWaitMs(){return '-1'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}", None, None);
    app.tree_mut().images = ImageContext::default();
    let context = app.tree().images.clone();
    context.note("animated");
    let request = context.take_requests().pop().unwrap();
    context.complete(&request, Ok(Asset::Animated { w: 1, h: 1, natural: [1, 1], plays: Some(1),
        frames: [[255, 0, 0, 255], [0, 255, 0, 255]].into_iter().map(|color| ImageFrame { rgba: Arc::from(color), duration_ms: 30 }).collect() }));
    preview.app = Some(app);
    let now = Instant::now();
    context.present_at(&["animated"], Some(now));
    assert!(!preview.image_animation_due(now));
    assert!(preview.image_animation_due(now + Duration::from_millis(30)));
    context.present_at(&["animated"], Some(now + Duration::from_millis(60)));
    assert!(!preview.image_animation_due(now + Duration::from_secs(5)));
    preview.set_animation_visible(false);
    assert_eq!(context.animation_deadline(), None);
}

#[test]
fn component_names_preserve_existing_aliases() {
    for (input, expected) in [
        (" scaffold ", "ScaffoldApp"), ("ScaffoldApp", "ScaffoldApp"),
        ("ABOUT", "AboutDialog"), ("message-box", "MessageBox"),
        ("recovery-banner", "RecoveryBanner"), ("icon", "FileIcon"),
    ] {
        assert_eq!(normalize_vline_component(input), Some(expected));
    }
    assert_eq!(normalize_vline_component("missing"), None);
}

#[test]
fn feedback_uses_only_the_settled_snapshot() {
    let mut calls = 0;
    let snapshot = settle_vline_rounds(6, || {
        calls += 1;
        Ok((calls, if calls < 3 { 2 } else { 0 }))
    }).unwrap();
    assert_eq!(snapshot, 3);
    assert_eq!(calls, 3);
}

#[test]
fn exhausted_feedback_cannot_return_a_stale_snapshot() {
    let result = settle_vline_rounds(6, || Ok(("stale", 1)));
    assert!(result.unwrap_err().contains("rounds=6 last_ops=1 expected=0"));
    let failed = settle_vline_rounds::<()>(6, || Err("layout failed".into()));
    assert_eq!(failed.unwrap_err(), "layout failed");
}

#[test]
fn layout_geometry_records_reject_duplicate_or_invisible_ids() {
    let mut tree = crate::vline::Tree::product();
    tree.replay(&crate::vline::parse_ops(
        "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ep\x1f2\x1fdata-layout-id\x1fbox\x1ey\x1f2\x1fwidth\x1f40px\x1ey\x1f2\x1fheight\x1f20px\x1ei\x1f2\x1f1\x1f-"
    ));
    let layout = VLayout::build(&tree, 200.0, 100.0).unwrap();
    let rects = layout_geometry_records(&tree, &layout, 2.0).unwrap();
    assert_eq!(rects[0]["physical"], serde_json::json!([0.0, 0.0, 40.0, 20.0]));
    assert_eq!(rects[0]["css"], serde_json::json!([0.0, 0.0, 20.0, 10.0]));
    tree.replay(&crate::vline::parse_ops(
        "c\x1f3\x1fdiv\x1ep\x1f3\x1fdata-layout-id\x1fbox\x1ei\x1f3\x1f1\x1f-"
    ));
    assert!(layout_geometry_records(&tree, &layout, 2.0).unwrap_err().contains("duplicate"));
    tree.replay(&crate::vline::parse_ops("r\x1f3\x1ey\x1f2\x1fdisplay\x1fnone"));
    let hidden = VLayout::build(&tree, 200.0, 100.0).unwrap();
    assert!(layout_geometry_records(&tree, &hidden, 2.0).unwrap_err().contains("rect"));
}

#[test]
fn layout_request_requires_valid_dimensions_and_source_identity() {
    for dpi in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert!(validate_layout_request(960, 360, dpi, "case", "run", &"a".repeat(64)).is_err());
    }
    for (w, h) in [(0, 360), (960, 0), (20000, 360)] {
        assert!(validate_layout_request(w, h, 1.0, "case", "run", &"a".repeat(64)).is_err());
    }
    assert!(validate_layout_request(960, 360, 1.5, "case", "run", &"a".repeat(64)).is_ok());
    assert!(validate_layout_request(960, 360, 1.0, "", "run", &"a".repeat(64)).is_err());
    assert!(validate_layout_request(960, 360, 1.0, "case", "run", "not-a-hash").is_err());
}

#[test]
fn layout_source_seal_rejects_missing_invalid_and_stale_bundle() {
    let a = "a".repeat(64);
    let b = "b".repeat(64);
    assert!(validate_layout_source_seal(&b, &b, Some(&b)).is_ok());
    for missing in [None, Some("")] {
        assert!(validate_layout_source_seal(&b, &b, missing).unwrap_err().contains("missing"));
    }
    for invalid in ["not-a-hash".to_string(), "A".repeat(64), "g".repeat(64)] {
        assert!(validate_layout_source_seal(&b, &b, Some(&invalid)).unwrap_err().contains("invalid"));
    }
    for (request, embedded, bundle) in [(&b, &b, &a), (&a, &b, &a), (&b, &a, &b)] {
        let error = validate_layout_source_seal(request, embedded, Some(bundle)).unwrap_err();
        assert!(error.contains("mismatch") && error.contains(request.as_str())
            && error.contains(embedded.as_str()) && error.contains(bundle.as_str()), "{error}");
    }
}

#[test]
fn preview_asset_names_reject_aliases_and_traversal() {
    for name in ["ui-bundle.cjs", "fonts/OFL.txt", "fonts/NotoSansSC-Regular.ttf"] {
        assert!(preview_relative_path(name), "{name}");
    }
    for name in ["", "../ui-bundle.cjs", "/ui-bundle.cjs", "fonts//OFL.txt", "fonts/./OFL.txt",
        "fonts\\OFL.txt", "C:/ui-bundle.cjs", "NUL.txt", "fonts/com1.ttf", "fonts/file.", "fonts/name ", "a\nb"] {
        assert!(!preview_relative_path(name), "invalid path accepted: {name:?}");
    }
    assert!(preview_build_id("revision+2026-11-08T00-00-00-000Z"));
    for id in ["", "bad id", "bad/id", "+leading", "id\n"] { assert!(!preview_build_id(id), "{id:?}"); }
    assert!(PreviewAssets::load(std::path::Path::new(".")).is_err());
}

#[test]
fn preview_snapshot_uses_verified_bytes_after_disk_changes() {
    std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
        let root = std::env::temp_dir().join(format!("preview-snapshot-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(root.join("fonts")).unwrap();
        let bundle = find_ui_bundle();
        std::fs::copy(&bundle, root.join("ui-bundle.cjs")).unwrap();
        std::fs::copy(bundle.parent().unwrap().join("build-id.txt"), root.join("build-id.txt")).unwrap();
        for name in ["NotoSansSC-Regular.ttf", "NotoSansSC-Bold.ttf", "OFL.txt"] {
            std::fs::copy(crate::paths::workspace_root().join("assets/fonts").join(name), root.join("fonts").join(name)).unwrap();
        }
        let id = std::fs::read_to_string(root.join("build-id.txt")).unwrap();
        crate::asset_manifest::write_manifest(&root, id.trim(), "test").unwrap();
        let assets = PreviewAssets::load(&root).unwrap();
        std::fs::write(root.join("ui-bundle.cjs"), "throw new Error('disk-copy-must-not-be-executed');").unwrap();
        std::fs::write(root.join("fonts/NotoSansSC-Regular.ttf"), "not-a-font").unwrap();
        assert!(PreviewAssets::load(&root).unwrap_err().contains("ui-bundle.cjs"));
        let app = VlineApp::from_source(&assets.bundle, Some("ScaffoldApp"), None);
        let diag: serde_json::Value = serde_json::from_str(&app.diag()).unwrap();
        assert_eq!(diag["error"], "", "{diag}");
        assert_eq!(diag["component"], "ScaffoldApp");
        assert_eq!(scaffold_text(app.tree(), "scaffold-count"), "Count: 0");
        let mut font = FontSystem::new();
        assert_eq!(assets.load_fonts(&mut font).unwrap(), 2);
        app.unmount();
        std::fs::remove_dir_all(root).unwrap();
    }).unwrap().join().unwrap();
}

#[test]
fn no_feedback_is_one_pass() {
    let mut calls = 0;
    let snapshot = settle_vline_rounds(1, || { calls += 1; Ok((7, 0)) }).unwrap();
    assert_eq!((snapshot, calls), (7, 1));
}

#[test]
fn scaffold_card_contains_real_component_content_at_all_dpis() {
    std::thread::Builder::new().stack_size(16 * 1024 * 1024).spawn(|| {
        let mut font = FontSystem::new();
        load_bundled_fonts(&mut font);
        for dpi in [1.0, 1.5, 2.0] {
            let mut app = new_preview_scene(Some("ScaffoldApp"), None);
            let snapshot = settle_vline_scaled(&mut app, &mut font, 960.0, 640.0, dpi).unwrap();
            scaffold_tap_class(&mut app, &snapshot, "scaffold-open").unwrap();
            let snapshot = settle_vline_scaled(&mut app, &mut font, 960.0, 640.0, dpi).unwrap();
            let card = scaffold_rect(&snapshot, "scaffold-dialog").expect("real Card box");
            assert!((card.w - 360.0 * dpi).abs() <= 1.0, "dpi={dpi} card={card:?}");
            for class in ["scaffold-dialog-title", "scaffold-dialog-description", "scaffold-close"] {
                let child = scaffold_rect(&snapshot, class).expect("real content box");
                assert!(scaffold_contains(card, child), "dpi={dpi} class={class} card={card:?} child={child:?}");
            }
            let diag: serde_json::Value = serde_json::from_str(&app.diag()).unwrap();
            assert_eq!(diag["error"], "", "{diag}");
            assert_eq!(diag["warn"], "", "{diag}");
            app.unmount();
        }
    }).unwrap().join().unwrap();
}

#[test]
fn message_icon_color_probe_rejects_dark_missing_and_invalid_regions() {
    use crate::vline::AbsRect;
    let sample = AbsRect { x: 0.0, y: 0.0, w: 20.0, h: 20.0 };
    let solid = [99, 226, 183, 255].repeat(400);
    let (matched, black, total) = scaffold_color_pixels(&solid, 20, 20, sample, [99, 226, 183]).unwrap();
    assert!(!scaffold_icon_color_ok(matched, black, total, 100), "solid background must not stand in for an SVG glyph");
    let rect = AbsRect { x: 1.0, y: 1.0, w: 2.0, h: 2.0 };
    let mut pixels = [72, 72, 78, 255].repeat(16);
    assert_eq!(scaffold_color_pixels(&pixels, 4, 4, rect, [99, 226, 183]), Some((0, 0, 4)));
    pixels[(1 * 4 + 1) * 4..(1 * 4 + 1) * 4 + 4].copy_from_slice(&[0, 0, 0, 255]);
    assert_eq!(scaffold_color_pixels(&pixels, 4, 4, rect, [99, 226, 183]), Some((0, 1, 4)));
    for expected in [[99, 226, 183], [167, 167, 170]] {
        pixels[(1 * 4 + 1) * 4..(1 * 4 + 1) * 4 + 4].copy_from_slice(&[expected[0], expected[1], expected[2], 255]);
        assert_eq!(scaffold_color_pixels(&pixels, 4, 4, rect, expected), Some((1, 0, 4)));
    }
    for bad in [AbsRect { x: -0.1, ..rect }, AbsRect { x: 3.0, ..rect },
        AbsRect { w: 0.0, ..rect }, AbsRect { h: f32::NAN, ..rect }] {
        assert_eq!(scaffold_color_pixels(&pixels, 4, 4, bad, [99, 226, 183]), None);
    }
    assert_eq!(scaffold_color_pixels(&pixels[..60], 4, 4, rect, [99, 226, 183]), None);
}

#[test]
fn message_geometry_rejects_overflow_and_clipped_content() {
    use crate::vline::AbsRect;
    let message = AbsRect { x: 724.0, y: 12.0, w: 224.0, h: 42.0 };
    let text = AbsRect { x: 774.0, y: 22.0, w: 128.0, h: 22.0 };
    let close = AbsRect { x: 912.0, y: 25.0, w: 16.0, h: 16.0 };
    assert!(scaffold_message_geometry(Some(message), Some(text), Some(close), 960, 640));
    for invalid in [AbsRect { h: 800.0, ..message }, AbsRect { h: f32::INFINITY, ..message }] {
        assert!(!scaffold_message_geometry(Some(invalid), Some(text), Some(close), 960, 640), "message outside viewport: {invalid:?}");
    }
    for invalid in [AbsRect { w: 220.0, ..text }, AbsRect { y: 48.0, ..text }, AbsRect { x: f32::NAN, ..text }] {
        assert!(!scaffold_message_geometry(Some(message), Some(invalid), Some(close), 960, 640), "clipped content: {invalid:?}");
    }
    assert!(!scaffold_message_geometry(Some(message), Some(text), Some(AbsRect { x: 944.0, ..close }), 960, 640));
    assert!(!scaffold_message_geometry(Some(message), None, Some(close), 960, 640));
}

#[test]
fn scaffold_enclosure_rejects_overflow_and_nonfinite_boxes() {
    use crate::vline::AbsRect;
    let card = AbsRect { x: 300.0, y: 226.0, w: 360.0, h: 188.0 };
    let child = AbsRect { x: 325.0, y: 332.0, w: 310.0, h: 34.0 };
    assert!(scaffold_contains(card, child));
    assert!(!scaffold_contains(AbsRect { y: 309.0, h: 22.0, ..card }, child), "old narrow-card counterexample");
    for outside in [
        AbsRect { x: 298.0, ..child }, AbsRect { y: 224.0, ..child },
        AbsRect { x: 352.0, ..child }, AbsRect { y: 382.0, ..child },
        AbsRect { x: f32::NAN, ..child }, AbsRect { w: f32::INFINITY, ..child },
        AbsRect { w: 0.0, ..child },
    ] {
        assert!(!scaffold_contains(card, outside), "outside={outside:?}");
    }
}

#[test]
fn dismissal_does_not_accept_a_retained_backdrop_without_a_rect() {
    let mut tree = crate::vline::Tree::product();
    tree.replay(&crate::vline::parse_ops(
        "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ep\x1f2\x1fclass\x1fscaffold-backdrop\x1ei\x1f2\x1f1\x1f-"
    ));
    let mut layout = VLayout::build(&tree, 960.0, 640.0).expect("retained backdrop layout");
    layout.rects.clear();
    layout.content_rects.clear();
    layout.text_rects.clear();
    layout.cursors.clear();
    layout.frame_ctx = Default::default();
    assert!(!scaffold_overlay_gone(&(tree.clone(), layout.clone())));
    tree.replay(&crate::vline::parse_ops("r\x1f2"));
    assert!(scaffold_overlay_gone(&(tree, layout)));
}

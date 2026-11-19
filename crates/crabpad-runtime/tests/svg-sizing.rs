//! SVG automatic dimensions must follow the resolved axis, not viewBox pixels.
//! These fixtures use ordinary CSS and an independent width/height ratio oracle.

use cosmic_text::FontSystem;
use crabpad_runtime::render::{Renderer, Scene, SceneDraw};
use crabpad_runtime::vline::{Tree, VLayout, parse_ops, paint::{paint, PaintOp}, sheet::ThemeKind};

fn fixture(view: [f32; 2], declarations: &[(&str, &str)], parent: [f32; 2], dpi: f32) -> (Tree, VLayout) {
    let mut tree = Tree::new();
    tree.replay(&parse_ops(concat!(
        "c\x1f1\x1fROOT\x1ey\x1f1\x1fwidth\x1f200px\x1ey\x1f1\x1fheight\x1f180px\x1e",
        "c\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fposition\x1fabsolute\x1e",
        "y\x1f2\x1fleft\x1f20px\x1ey\x1f2\x1ftop\x1f20px\x1ey\x1f2\x1fdisplay\x1fflex\x1e",
        "y\x1f2\x1falign-items\x1fcenter\x1ey\x1f2\x1fjustify-content\x1fcenter\x1e",
        "c\x1f3\x1fsvg\x1ei\x1f3\x1f2\x1f-\x1ep\x1f3\x1fonClick\x1f1\x1e",
        "y\x1f3\x1fflex-shrink\x1f0\x1ey\x1f3\x1ftransform\x1fscale(1)"
    )));
    tree.replay(&parse_ops(&format!(
        "y\x1f2\x1fwidth\x1f{}px\x1ey\x1f2\x1fheight\x1f{}px\x1ep\x1f3\x1fviewBox\x1f0 0 {} {}",
        parent[0], parent[1], view[0], view[1]
    )));
    for &(property, value) in declarations {
        tree.replay(&parse_ops(&format!("y\x1f3\x1f{property}\x1f{value}")));
    }
    tree.resolve_native_styles_scaled(ThemeKind::Light, 200.0, 180.0, dpi);
    let layout = VLayout::build(&tree, 200.0 * dpi, 180.0 * dpi).expect("SVG fixture layout");
    (tree, layout)
}

fn expect_size(layout: &VLayout, expected: [f32; 2], dpi: f32, label: &str) {
    let sizes: serde_json::Value = serde_json::from_str(&layout.rects_json_at(200.0 * dpi, 180.0 * dpi, dpi)).unwrap();
    let raw = &sizes["sizes"]["3"];
    let parent = &sizes["sizes"]["2"];
    for axis in 0..2 {
        let actual = raw[axis].as_f64().unwrap() as f32;
        assert!((actual - expected[axis]).abs() <= 0.01,
            "{label} dpi={dpi} axis={axis} used={actual} expected={} frame={}x{}",
            expected[axis], layout.viewport.0, layout.viewport.1);
    }
    // Pixel bounds snap the two absolute endpoints, not the length in isolation.
    let origin = [0, 1].map(|axis| (20.0 + (parent[axis].as_f64().unwrap() as f32 - expected[axis]) / 2.0) * dpi);
    let snap = |value: f32| (value + 0.5).floor();
    let snapped = [0, 1].map(|axis| snap(origin[axis] + expected[axis] * dpi) - snap(origin[axis]));
    let actual = layout.rects[&3];
    assert_eq!([actual.w, actual.h], snapped,
        "{label} dpi={dpi} raw_origin={origin:?} raw_size={expected:?}");
}

#[test]
fn svg_percent_axis_uses_viewbox_ratio_for_auto_axis_after_parent_resize() {
    for dpi in [1.0, 1.5, 2.0] {
        for view in [[100.0, 100.0], [64.0, 64.0], [80.0, 40.0]] {
            for width in [14.0, 28.0] {
                let (_, layout) = fixture(view, &[("width", "100%")], [width, 80.0], dpi);
                expect_size(&layout, [width, width * view[1] / view[0]], dpi, "percentage width with automatic height");
                let (_, layout) = fixture(view, &[("height", "50%")], [120.0, width * 2.0], dpi);
                expect_size(&layout, [width * view[0] / view[1], width], dpi, "percentage height with automatic width");
            }
        }
    }
}

#[test]
fn svg_inline_single_axis_overrides_fallback_and_explicit_axes_stay_author_owned() {
    for dpi in [1.0, 1.5, 2.0] {
        for (declarations, expected) in [
            (vec![("width", "28px")], [28.0, 14.0]),
            (vec![("height", "14px")], [28.0, 14.0]),
            (vec![("width", "28px"), ("height", "auto")], [28.0, 14.0]),
            (vec![("width", "28px"), ("height", "9px")], [28.0, 9.0]),
            (vec![], [80.0, 40.0]),
        ] {
            let (_, layout) = fixture([80.0, 40.0], &declarations, [120.0, 120.0], dpi);
            expect_size(&layout, expected, dpi, &format!("inline SVG dimensions {declarations:?}"));
        }
    }
}

fn render(tree: &Tree, layout: &VLayout) -> (u32, u32, Vec<u8>) {
    let mut font = FontSystem::new();
    let painted = paint(tree, layout, &mut font);
    assert!(painted.texts.is_empty() && painted.images.is_empty());
    let mut renderer = Renderer::new_offscreen(layout.viewport.0 as u32, layout.viewport.1 as u32);
    renderer.set_clear([0.0; 4]);
    let mut scene = Scene::new(&mut font);
    scene.set_background(&painted.quads);
    scene.set_shadows(&painted.shadows);
    renderer.upload(&mut scene);
    renderer.set_draw_order(painted.order.iter().map(|op| match *op {
        PaintOp::Quad(i) => SceneDraw::Quad(i), PaintOp::Shadow(i) => SceneDraw::Shadow(i),
        PaintOp::PushOpacity(a) => SceneDraw::PushOpacity(a), PaintOp::PopOpacity => SceneDraw::PopOpacity,
        PaintOp::Clip(c) => SceneDraw::Clip(c),
        PaintOp::PushTransform(m) => SceneDraw::PushTransform(m), PaintOp::PopTransform => SceneDraw::PopTransform,
        PaintOp::PushRoundedClip(c) => SceneDraw::PushRoundedClip(c), PaintOp::PopRoundedClip => SceneDraw::PopRoundedClip,
        _ => unreachable!("SVG sizing fixture has no text or image"),
    }).collect());
    renderer.ensure_offscreen();
    renderer.draw(renderer.offscreen_view());
    renderer.poll_wait();
    renderer.read_offscreen()
}

#[test]
fn svg_scaled_viewbox_pixels_and_hit_area_do_not_spill_below_the_icon_box() {
    for dpi in [1.0, 1.5, 2.0] {
        let (mut tree, _) = fixture([100.0, 100.0], &[("width", "100%")], [14.0, 14.0], dpi);
        tree.replay(&parse_ops("p\x1f3\x1finnerHTML\x1f<rect width=\"100\" height=\"100\" fill=\"red\"/>"));
        tree.resolve_native_styles_scaled(ThemeKind::Light, 200.0, 180.0, dpi);
        let layout = VLayout::build(&tree, 200.0 * dpi, 180.0 * dpi).unwrap();
        let frame = render(&tree, &layout);
        for (point, expected, hit) in [
            ([26.0, 26.0], [255, 0, 0, 255], Some(3)),
            ([26.0, 60.0], [0; 4], None),
        ] {
            let at = (((point[1] * dpi) as u32 * frame.0 + (point[0] * dpi) as u32) * 4) as usize;
            let actual = &frame.2[at..at + 4];
            assert_eq!(actual, expected, "SVG pixels dpi={dpi} point={point:?} frame={}x{}", frame.0, frame.1);
            assert_eq!(layout.hit_test(&tree, point[0] * dpi, point[1] * dpi), hit,
                "SVG hit box dpi={dpi} point={point:?}");
        }
    }
}

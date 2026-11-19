use cosmic_text::{FontSystem, SwashCache};
use crabpad_runtime::render::{Renderer, Scene, SceneDraw};
use crabpad_runtime::vline::{Tree, VLayout, parse_ops, paint::{paint, to_line_spec, PaintOp}, sheet::ThemeKind};

fn frame(nodes: &[(u32, u32, &str)], dpi: f32) -> (u32, Vec<u8>) {
    let mut tree = Tree::new();
    tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ey\x1f1\x1fdisplay\x1fblock"));
    for &(id, parent, css) in nodes {
        tree.replay(&parse_ops(&format!("c\x1f{id}\x1fdiv\x1ei\x1f{id}\x1f{parent}\x1f-")));
        for declaration in css.split(';').filter(|value| !value.is_empty()) {
            let (key, value) = declaration.split_once(':').unwrap();
            tree.replay(&parse_ops(&format!("y\x1f{id}\x1f{key}\x1f{value}")));
        }
    }
    tree.resolve_native_styles_scaled(ThemeKind::Light, 160.0, 120.0, dpi);
    let mut font = FontSystem::new();
    let layout = VLayout::build_with_font(&tree, 160.0 * dpi, 120.0 * dpi, Some(&mut font)).unwrap();
    let painted = paint(&tree, &layout, &mut font);
    let mut renderer = Renderer::new_offscreen((160.0 * dpi) as u32, (120.0 * dpi) as u32);
    renderer.set_clear([0.0; 4]);
    let mut scene = Scene::new(&mut font);
    scene.set_background(&painted.quads);
    scene.set_shadows(&painted.shadows);
    let lines: Vec<_> = painted.texts.iter().map(to_line_spec).collect();
    scene.set_lines(&renderer.queue, &mut font, &mut SwashCache::new(), &mut renderer.atlas, &lines);
    renderer.upload(&mut scene);
    renderer.set_draw_order(painted.order.iter().map(|op| match *op {
        PaintOp::Quad(i) => SceneDraw::Quad(i), PaintOp::Shadow(i) => SceneDraw::Shadow(i),
        PaintOp::Text(i) => SceneDraw::Text(i), PaintOp::Image(i) => SceneDraw::Image(i),
        PaintOp::Clip(clip) => SceneDraw::Clip(clip),
        PaintOp::PushTransform(matrix) => SceneDraw::PushTransform(matrix), PaintOp::PopTransform => SceneDraw::PopTransform,
        PaintOp::PushRoundedClip(clip) => SceneDraw::PushRoundedClip(clip), PaintOp::PopRoundedClip => SceneDraw::PopRoundedClip,
        PaintOp::PushOpacity(alpha) => SceneDraw::PushOpacity(alpha), PaintOp::PopOpacity => SceneDraw::PopOpacity,
    }).collect());
    renderer.ensure_offscreen();
    renderer.draw(renderer.offscreen_view());
    renderer.poll_wait();
    let (width, _, pixels) = renderer.read_offscreen();
    (width, pixels)
}

fn expect(frame: &(u32, Vec<u8>), dpi: f32, point: (f32, f32), expected: [u8; 4], label: &str) {
    let offset = ((point.1 * dpi) as usize * frame.0 as usize + (point.0 * dpi) as usize) * 4;
    let actual = &frame.1[offset..offset + 4];
    assert!(actual.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 1),
        "{label}: dpi={dpi} point={point:?} actual={actual:?} expected={expected:?} frame={}x{}", frame.0, frame.1.len() / 4 / frame.0 as usize);
}

#[test]
fn opacity_overlapping_opaque_children_are_composited_before_group_alpha() {
    for dpi in [1.0, 1.5, 2.0] {
        let image = frame(&[
            (2, 1, "position:absolute;left:20px;top:20px;width:100px;height:60px;opacity:0.5"),
            (3, 2, "position:absolute;left:0;top:0;width:60px;height:60px;background:#ff0000"),
            (4, 2, "position:absolute;left:30px;top:0;width:60px;height:60px;background:#0000ff"),
        ], dpi);
        expect(&image, dpi, (30.0, 40.0), [128, 0, 0, 128], "single child");
        expect(&image, dpi, (60.0, 40.0), [0, 0, 128, 128], "overlap must not apply group alpha twice");
        expect(&image, dpi, (100.0, 40.0), [0, 0, 128, 128], "second child only");
    }
}

#[test]
fn opacity_parent_background_and_raised_children_share_one_layer() {
    for dpi in [1.0, 1.5, 2.0] {
        let image = frame(&[
            (2, 1, "position:absolute;left:20px;top:20px;width:100px;height:60px;opacity:0.5;background:#ff0000"),
            (3, 2, "position:absolute;left:20px;top:10px;width:40px;height:40px;z-index:10;background:#0000ff"),
        ], dpi);
        expect(&image, dpi, (25.0, 40.0), [128, 0, 0, 128], "parent background");
        expect(&image, dpi, (60.0, 40.0), [0, 0, 128, 128], "raised child confined in parent opacity");
    }
}

#[test]
fn opacity_nested_groups_preserve_inner_source_over_then_outer_alpha() {
    for dpi in [1.0, 1.5, 2.0] {
        let image = frame(&[
            (2, 1, "position:absolute;left:20px;top:20px;width:100px;height:60px;opacity:0.5"),
            (3, 2, "position:absolute;left:0;top:0;width:80px;height:60px;background:#ff0000"),
            (4, 2, "position:absolute;left:20px;top:0;width:60px;height:60px;opacity:0.5"),
            (5, 4, "position:absolute;left:0;top:0;width:60px;height:60px;background:#0000ff"),
        ], dpi);
        expect(&image, dpi, (60.0, 40.0), [64, 0, 64, 128], "nested group source-over");
    }
}

#[test]
fn opacity_group_bounds_include_overflow_and_shadow_but_respect_ancestor_clip() {
    for dpi in [1.0, 1.5, 2.0] {
        let image = frame(&[
            (2, 1, "position:absolute;left:10px;top:10px;width:100px;height:80px;overflow:hidden"),
            (3, 2, "position:absolute;left:10px;top:10px;width:20px;height:20px;opacity:0.5;background:#ff0000;box-shadow:0 0 0 8px #00ff00"),
            (4, 3, "position:absolute;left:30px;top:0;width:80px;height:40px;background:#0000ff"),
        ], dpi);
        expect(&image, dpi, (15.0, 30.0), [0, 128, 0, 128], "shadow outside owner remains in layer");
        expect(&image, dpi, (80.0, 30.0), [0, 0, 128, 128], "overflow child remains in layer");
        expect(&image, dpi, (115.0, 30.0), [0; 4], "ancestor clip bounds layer");
    }
}

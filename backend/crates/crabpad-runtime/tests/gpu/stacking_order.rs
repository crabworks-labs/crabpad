use crabpad_runtime::render::{Renderer, Scene, SceneDraw};
use crabpad_runtime::vline::{parse_ops, Tree, VLayout, paint::{paint, PaintOp, creates_stacking_context}, sheet::ThemeKind};
use cosmic_text::FontSystem;

fn fixture(context: &str, dpi: f32) -> (Tree, VLayout) {
    let mut tree = Tree::new();
    tree.replay(&parse_ops(concat!(
        "c\x1f1\x1fROOT\x1ey\x1f1\x1fwidth\x1f80px\x1ey\x1f1\x1fheight\x1f60px\x1ey\x1f1\x1fbackground\x1fwhite\x1e",
        "c\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fposition\x1fabsolute\x1ey\x1f2\x1fleft\x1f0\x1ey\x1f2\x1ftop\x1f0\x1ey\x1f2\x1fwidth\x1f50px\x1ey\x1f2\x1fheight\x1f40px\x1ey\x1f2\x1fbackground\x1fblue\x1ep\x1f2\x1fonClick\x1f1\x1e",
        "c\x1f4\x1fdiv\x1ei\x1f4\x1f2\x1f-\x1ey\x1f4\x1fposition\x1fabsolute\x1ey\x1f4\x1fleft\x1f0\x1ey\x1f4\x1ftop\x1f0\x1ey\x1f4\x1fwidth\x1f60px\x1ey\x1f4\x1fheight\x1f40px\x1ey\x1f4\x1fz-index\x1f-1\x1ey\x1f4\x1fbackground\x1fred\x1ep\x1f4\x1fonClick\x1f1\x1e",
        "c\x1f3\x1fdiv\x1ei\x1f3\x1f1\x1f-\x1ey\x1f3\x1fposition\x1fabsolute\x1ey\x1f3\x1fleft\x1f30px\x1ey\x1f3\x1ftop\x1f0\x1ey\x1f3\x1fwidth\x1f30px\x1ey\x1f3\x1fheight\x1f40px\x1ey\x1f3\x1fbackground\x1f#00ff00\x1ep\x1f3\x1fonClick\x1f1\x1e",
        "c\x1f5\x1fdiv\x1ei\x1f5\x1f1\x1f-\x1ey\x1f5\x1fposition\x1fabsolute\x1ey\x1f5\x1fleft\x1f45px\x1ey\x1f5\x1ftop\x1f0\x1ey\x1f5\x1fwidth\x1f10px\x1ey\x1f5\x1fheight\x1f20px\x1ey\x1f5\x1fz-index\x1f2\x1ey\x1f5\x1fbackground\x1fyellow\x1ep\x1f5\x1fonClick\x1f1"
    )));
    if !context.is_empty() {
        tree.replay(&parse_ops(&format!("y\x1f2\x1ftransform\x1f{context}")));
    }
    tree.resolve_native_styles_scaled(ThemeKind::Light, 80.0, 60.0, dpi);
    let layout = VLayout::build(&tree, 80.0 * dpi, 60.0 * dpi).unwrap();
    (tree, layout)
}

#[test]
fn transform_none_does_not_create_a_stacking_context_but_identity_translate_does() {
    for (transform, expected) in [("", false), ("none", false), ("translate(0px)", true)] {
        let (tree, _) = fixture(transform, 1.0);
        assert_eq!(creates_stacking_context(tree.get(2).unwrap()), expected, "transform={transform:?}");
    }
}

#[test]
fn negative_context_paints_below_ordinary_flow_but_above_its_own_frame_background() {
    let mut failures = Vec::new();
    for dpi in [1.0, 1.5, 2.0] {
        for (context, covered, target) in [("", [0, 0, 255, 255], 2), ("none", [0, 0, 255, 255], 2), ("translate(0px)", [255, 0, 0, 255], 4)] {
            let (tree, layout) = fixture(context, dpi);
            let mut font = FontSystem::new();
            let painted = paint(&tree, &layout, &mut font);
            assert!(painted.texts.is_empty() && painted.images.is_empty());
            let mut renderer = Renderer::new_offscreen((80.0 * dpi) as u32, (60.0 * dpi) as u32);
            let mut scene = Scene::new(&mut font);
            scene.set_background(&painted.quads);
            scene.set_shadows(&painted.shadows);
            renderer.upload(&mut scene);
            renderer.set_draw_order(painted.order.iter().map(|op| match *op {
                PaintOp::Quad(i) => SceneDraw::Quad(i),
                PaintOp::Shadow(i) => SceneDraw::Shadow(i),
                PaintOp::PushOpacity(a) => SceneDraw::PushOpacity(a),
                PaintOp::PopOpacity => SceneDraw::PopOpacity,
                PaintOp::PushTransform(matrix) => SceneDraw::PushTransform(matrix), PaintOp::PopTransform => SceneDraw::PopTransform,
                PaintOp::PushRoundedClip(clip) => SceneDraw::PushRoundedClip(clip), PaintOp::PopRoundedClip => SceneDraw::PopRoundedClip,
                PaintOp::Clip(c) => SceneDraw::Clip(c),
                _ => unreachable!(),
            }).collect());
            renderer.ensure_offscreen();
            renderer.draw(renderer.offscreen_view());
            renderer.poll_wait();
            let (w, h, pixels) = renderer.read_offscreen();
            for (x, y, color, id) in [(10.0, 10.0, covered, target), (35.0, 10.0, [0,255,0,255], 3), (50.0, 10.0, [255,255,0,255], 5)] {
                let offset = (((y * dpi) as u32 * w + (x * dpi) as u32) * 4) as usize;
                let actual = &pixels[offset..offset + 4];
                let click = layout.hit_test(&tree, x * dpi, y * dpi);
                let deep = layout.hit_test_deep(&tree, x * dpi, y * dpi);
                if actual != color || click != Some(id) || deep != Some(id) {
                    failures.push(format!("context={context:?} dpi={dpi} point=({x},{y}) actual={actual:?} expected={color:?} click={click:?} deep={deep:?} expected_id={id} frame={w}x{h}"));
                }
            }
        }
    }
    assert!(failures.is_empty(), "negative stacking/paint/hit failures: {failures:#?}");
}

#[test]
fn negative_contexts_remain_ordered_clipped_and_inside_parent_opacity() {
    let mut failures = Vec::new();
    for dpi in [1.0, 1.5, 2.0] {
        let (mut tree, _) = fixture("translate(0px)", dpi);
        tree.replay(&parse_ops(concat!(
            "r\x1f3\x1er\x1f5\x1ey\x1f2\x1fopacity\x1f0.5\x1ey\x1f2\x1foverflow\x1fhidden\x1e",
            "y\x1f4\x1fleft\x1f20px\x1ey\x1f4\x1fwidth\x1f40px\x1e",
            "c\x1f6\x1fdiv\x1ei\x1f6\x1f2\x1f-\x1ey\x1f6\x1fposition\x1fabsolute\x1ey\x1f6\x1fleft\x1f0\x1ey\x1f6\x1ftop\x1f0\x1ey\x1f6\x1fwidth\x1f40px\x1ey\x1f6\x1fheight\x1f40px\x1ey\x1f6\x1fz-index\x1f-2\x1ey\x1f6\x1fbackground\x1f#00ff00\x1ep\x1f6\x1fonClick\x1f1"
        )));
        tree.resolve_native_styles_scaled(ThemeKind::Light, 80.0, 60.0, dpi);
        let layout = VLayout::build(&tree, 80.0 * dpi, 60.0 * dpi).unwrap();
        let mut font = FontSystem::new();
        let painted = paint(&tree, &layout, &mut font);
        let mut renderer = Renderer::new_offscreen((80.0 * dpi) as u32, (60.0 * dpi) as u32);
        let mut scene = Scene::new(&mut font);
        scene.set_background(&painted.quads);
        scene.set_shadows(&painted.shadows);
        renderer.upload(&mut scene);
        renderer.set_draw_order(painted.order.iter().map(|op| match *op {
            PaintOp::Quad(i) => SceneDraw::Quad(i), PaintOp::Shadow(i) => SceneDraw::Shadow(i),
            PaintOp::PushOpacity(a) => SceneDraw::PushOpacity(a), PaintOp::PopOpacity => SceneDraw::PopOpacity,
                PaintOp::PushTransform(matrix) => SceneDraw::PushTransform(matrix), PaintOp::PopTransform => SceneDraw::PopTransform,
                PaintOp::PushRoundedClip(clip) => SceneDraw::PushRoundedClip(clip), PaintOp::PopRoundedClip => SceneDraw::PopRoundedClip,
            PaintOp::Clip(c) => SceneDraw::Clip(c), _ => unreachable!(),
        }).collect());
        renderer.ensure_offscreen(); renderer.draw(renderer.offscreen_view()); renderer.poll_wait();
        let (w, h, pixels) = renderer.read_offscreen();
        for (x, color, id) in [(10.0, [127,255,127,255], Some(6)), (30.0, [255,127,127,255], Some(4)), (55.0, [255;4], None)] {
            let offset = (((10.0 * dpi) as u32 * w + (x * dpi) as u32) * 4) as usize;
            let actual = &pixels[offset..offset + 4];
            let click = layout.hit_test(&tree, x * dpi, 10.0 * dpi);
            if !actual.iter().zip(color).all(|(&a,b)| a.abs_diff(b) <= 1) || click != id {
                failures.push(format!("nested negative dpi={dpi} x={x} actual={actual:?} expected={color:?} click={click:?} expected_id={id:?} frame={w}x{h}"));
            }
        }
    }
    assert!(failures.is_empty(), "negative opacity/clip/order failures: {failures:#?}");
}

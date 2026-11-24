use crabpad_runtime::vline::{Tree, VLayout, parse_ops, sheet::ThemeKind, paint::paint};

fn fixture(outline: &str, dpi: f32) -> (Tree, VLayout, crabpad_runtime::vline::Painted) {
    let mut tree = Tree::new();
    tree.replay(&parse_ops(concat!(
        "c\x1f1\x1fROOT\x1e",
        "c\x1f2\x1fbutton\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fwidth\x1f100px\x1ey\x1f2\x1fheight\x1f60px\x1ey\x1f2\x1fmargin\x1f20px\x1ey\x1f2\x1fcolor\x1f#e02040\x1ep\x1f2\x1fonClick\x1f-\x1e",
        "c\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-\x1ey\x1f3\x1fwidth\x1f20px\x1ey\x1f3\x1fheight\x1f20px\x1ey\x1f3\x1fbackground\x1f#00ff00"
    )));
    tree.replay(&parse_ops(outline));
    tree.resolve_native_styles_scaled(ThemeKind::Light, 240.0, 180.0, dpi);
    let mut font = cosmic_text::FontSystem::new();
    let layout = VLayout::build_with_font(&tree, 240.0 * dpi, 180.0 * dpi, Some(&mut font)).unwrap();
    let painted = paint(&tree, &layout, &mut font);
    (tree, layout, painted)
}

#[test]
fn outline_is_a_non_layout_non_hit_ring_at_every_dpi() {
    for dpi in [1.0, 1.5, 2.0] {
        let (_, plain, _) = fixture("", dpi);
        let (tree, layout, painted) = fixture("y\x1f2\x1foutline\x1f3px solid #e02040\x1ey\x1f2\x1foutline-offset\x1f4px", dpi);
        assert_eq!(layout.rects[&2], plain.rects[&2], "outline cannot change border box dpi={dpi}");
        assert_eq!(layout.rects[&3], plain.rects[&3], "outline cannot move contents dpi={dpi}");
        let rect = layout.rects[&2];
        let ring = painted.quads.iter().find(|quad| quad.uv[0] == -4.0 && quad.color[0] > 0.8).expect("solid outline must emit a real hollow ring");
        assert_eq!(ring.rect, [rect.x - 7.0 * dpi, rect.y - 7.0 * dpi, rect.w + 14.0 * dpi, rect.h + 14.0 * dpi]);
        assert_eq!(ring.uv[2], 3.0 * dpi);
        assert_ne!(layout.hit_test(&tree, rect.x - 5.0 * dpi, rect.y + 10.0 * dpi), Some(2), "outline ink must not enlarge hit area");
    }
}

#[test]
fn outline_current_color_negative_offset_and_hidden_cleanup_share_paint_state() {
    let (_, layout, painted) = fixture("y\x1f2\x1foutline\x1f2px solid\x1ey\x1f2\x1foutline-offset\x1f-2px\x1ey\x1f2\x1fopacity\x1f0.5", 1.0);
    let rect = layout.rects[&2];
    let ring = painted.quads.iter().find(|quad| quad.uv[0] == -4.0).expect("currentColor outline");
    assert_eq!(ring.rect, [rect.x, rect.y, rect.w, rect.h]);
    assert!((ring.color[0] - 224.0 / 255.0).abs() < 0.001);
    assert_eq!(ring.color[3], 1.0, "outline stays opaque inside the opacity group");
    use crabpad_runtime::{render::{Renderer, Scene, SceneDraw}, vline::paint::PaintOp};
    let mut renderer = Renderer::new_offscreen(240, 180);
    renderer.set_clear([0.0; 4]);
    let mut scene = Scene::new(&mut cosmic_text::FontSystem::new());
    scene.set_background(&painted.quads);
    scene.set_shadows(&painted.shadows);
    renderer.upload(&mut scene);
    renderer.set_draw_order(painted.order.iter().filter_map(|op| match *op {
        PaintOp::Quad(i) => Some(SceneDraw::Quad(i)),
        PaintOp::Shadow(i) => Some(SceneDraw::Shadow(i)),
        PaintOp::PushOpacity(alpha) => Some(SceneDraw::PushOpacity(alpha)),
        PaintOp::PopOpacity => Some(SceneDraw::PopOpacity),
        PaintOp::Clip(clip) => Some(SceneDraw::Clip(clip)),
        PaintOp::PushTransform(matrix) => Some(SceneDraw::PushTransform(matrix)), PaintOp::PopTransform => Some(SceneDraw::PopTransform),
        PaintOp::PushRoundedClip(clip) => Some(SceneDraw::PushRoundedClip(clip)), PaintOp::PopRoundedClip => Some(SceneDraw::PopRoundedClip),
        _ => None,
    }).collect());
    renderer.ensure_offscreen(); renderer.draw(renderer.offscreen_view()); renderer.poll_wait();
    let (width, _, pixels) = renderer.read_offscreen();
    let at = ((rect.y as usize + 30) * width as usize + rect.x as usize) * 4;
    assert_eq!(&pixels[at..at + 4], &[112, 16, 32, 128], "group opacity applies to final currentColor outline pixels once");
    for suffix in ["y\x1f2\x1foutline\x1fnone", "y\x1f2\x1fvisibility\x1fhidden", "y\x1f2\x1foutline-style\x1fnone"] {
        let (_, _, hidden) = fixture(&format!("y\x1f2\x1foutline\x1f2px solid #e02040\x1e{suffix}"), 1.0);
        assert!(!hidden.quads.iter().any(|quad| quad.uv[0] == -4.0), "hidden/none removes outline: {suffix}");
    }
}

#[test]
fn outline_gpu_ring_is_hollow_clipped_by_ancestors_but_not_own_overflow() {
    use crabpad_runtime::{render::{Renderer, Scene, SceneDraw}, vline::paint::PaintOp};
    let mut tree = Tree::new();
    tree.replay(&parse_ops(concat!(
        "c\x1f1\x1fROOT\x1e",
        "c\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fwidth\x1f80px\x1ey\x1f2\x1fheight\x1f70px\x1ey\x1f2\x1fmargin\x1f20px\x1ey\x1f2\x1foverflow\x1fhidden\x1e",
        "c\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-\x1ey\x1f3\x1fwidth\x1f60px\x1ey\x1f3\x1fheight\x1f40px\x1ey\x1f3\x1fmargin-left\x1f30px\x1ey\x1f3\x1fmargin-top\x1f15px\x1ey\x1f3\x1foverflow\x1fhidden\x1ey\x1f3\x1foutline\x1f3px solid #e02040\x1ey\x1f3\x1foutline-offset\x1f4px"
    )));
    tree.resolve_native_styles(ThemeKind::Light, 140.0, 120.0);
    let mut font = cosmic_text::FontSystem::new();
    let layout = VLayout::build_with_font(&tree, 140.0, 120.0, Some(&mut font)).unwrap();
    let painted = paint(&tree, &layout, &mut font);
    let parent = layout.rects[&2];
    let child = layout.rects[&3];
    let mut renderer = Renderer::new_offscreen(140, 120);
    renderer.set_clear([1.0; 4]);
    let mut scene = Scene::new(&mut font);
    scene.set_background(&painted.quads);
    scene.set_shadows(&painted.shadows);
    renderer.upload(&mut scene);
    renderer.set_draw_order(painted.order.iter().filter_map(|op| match *op {
        PaintOp::Quad(i) => Some(SceneDraw::Quad(i)), PaintOp::Shadow(i) => Some(SceneDraw::Shadow(i)),
        PaintOp::PushOpacity(alpha) => Some(SceneDraw::PushOpacity(alpha)), PaintOp::PopOpacity => Some(SceneDraw::PopOpacity),
        PaintOp::Clip(clip) => Some(SceneDraw::Clip(clip)),
        PaintOp::PushTransform(matrix) => Some(SceneDraw::PushTransform(matrix)), PaintOp::PopTransform => Some(SceneDraw::PopTransform),
        PaintOp::PushRoundedClip(clip) => Some(SceneDraw::PushRoundedClip(clip)), PaintOp::PopRoundedClip => Some(SceneDraw::PopRoundedClip), _ => None,
    }).collect());
    renderer.ensure_offscreen(); renderer.draw(renderer.offscreen_view()); renderer.poll_wait();
    let (w, _, bytes) = renderer.read_offscreen();
    let pixel = |x: f32, y: f32| { let i = (y as usize * w as usize + x as usize) * 4; &bytes[i..i + 4] };
    assert_eq!(pixel(child.x - 6.0, child.y + 10.0), [224, 32, 64, 255], "own overflow must not clip its outline");
    assert_eq!(pixel(child.x - 2.0, child.y + 10.0), [255, 255, 255, 255], "positive offset preserves transparent gap");
    assert_eq!(pixel(child.x + 10.0, child.y + 10.0), [255, 255, 255, 255], "hollow outline never fills the box");
    assert_eq!(pixel(parent.x + parent.w + 6.0, child.y - 6.0), [255, 255, 255, 255], "ancestor overflow still clips the outline");
}

#[test]
fn outline_inline_variables_and_calc_reach_the_same_resolver_as_other_styles() {
    let (_, _, painted) = fixture(concat!(
        "y\x1f2\x1f--ring\x1f#e02040\x1e",
        "y\x1f2\x1foutline\x1f2px solid var(--ring)\x1e",
        "y\x1f2\x1foutline-offset\x1fcalc(1px + 3px)"
    ), 1.0);
    let ring = painted.quads.iter().find(|quad| quad.uv[0] == -4.0).expect("var outline must survive raw op ingestion");
    assert_eq!(ring.uv[2], 2.0);
    assert_eq!(ring.rect, [14.0, 14.0, 112.0, 72.0]);
    assert!((ring.color[0] - 224.0 / 255.0).abs() < 0.001);
}

#[test]
fn outline_longhands_follow_declaration_order_without_partial_invalid_updates() {
    let (_, _, painted) = fixture(concat!(
        "y\x1f2\x1foutline\x1f5px solid #ff0000\x1e",
        "y\x1f2\x1foutline-width\x1f2px\x1e",
        "y\x1f2\x1foutline-color\x1f#0000ff\x1e",
        "y\x1f2\x1foutline\x1f-2px solid #ff0000"
    ), 1.0);
    let ring = painted.quads.iter().find(|quad| quad.uv[0] == -4.0).expect("last valid outline must survive invalid shorthand");
    assert_eq!(ring.uv[2], 2.0);
    assert_eq!(ring.color, [0.0, 0.0, 1.0, 1.0]);
    let mut style = crabpad_runtime::vline::style::Style::default();
    assert!(!style.apply("outline-style", "dashed"), "unsupported outline styles must not pretend to be drawn");
    assert!(!style.apply("outline-offset", "10%"), "percent offset is not a supported CSS length");
    assert!(!style.apply("outline", "inherit"), "explicit inheritance is not silently claimed as implemented");
}

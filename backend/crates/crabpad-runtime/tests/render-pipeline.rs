use crabpad_runtime::render::{QuadInstance, Renderer, Scene, SceneDraw};
use std::sync::{Mutex, MutexGuard};

static GPU_TEST_LOCK: Mutex<()> = Mutex::new(());

fn gpu_test_guard() -> MutexGuard<'static, ()> {
    GPU_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[test]
fn independent_gpu_draws_every_pixel_without_product_roots() {
    let _gpu = gpu_test_guard();
    let mut renderer = Renderer::new_offscreen(12, 8);
    let mut font = cosmic_text::FontSystem::new();
    let mut scene = Scene::new(&mut font);
    scene.set_background(&[QuadInstance::solid(0.0, 0.0, 12.0, 8.0, [0.2, 0.6, 0.8, 1.0])]);
    renderer.upload(&mut scene);
    renderer.set_draw_order(vec![SceneDraw::Quad(0)]);
    renderer.ensure_offscreen();
    renderer.draw(renderer.offscreen_view());
    renderer.poll_wait();
    let (w, h, pixels) = renderer.read_offscreen();
    assert_eq!((w, h), (12, 8));
    assert_eq!(pixels.len(), 12 * 8 * 4);
    for (index, pixel) in pixels.chunks_exact(4).enumerate() {
        assert_eq!(pixel, [51, 153, 204, 255], "independent runtime pixel {index}");
    }
    assert!(crabpad_runtime::render::image::current_roots().data_root.is_none());
    assert!(crabpad_runtime::render::image::current_roots().exe_dir.is_none());
    println!("runtime-render: PASS independent/GPU/all-pixels/no-inferred-product-roots");
}

use crabpad_runtime::vline::{parse_ops, Tree, VLayout, paint::{paint, to_line_spec, PaintOp, Painted}, sheet::ThemeKind};

const SHADOW_VIEW: (f32, f32) = (180.0, 140.0);

fn shadow_fixture(font: &mut cosmic_text::FontSystem, style: &str, dpi: f32) -> (Tree, VLayout, Painted) {
    let mut tree = Tree::new();
    tree.replay(&parse_ops(concat!(
        "c\x1f1\x1fROOT\x1e",
        "c\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1e",
        "y\x1f2\x1fposition\x1fabsolute\x1ey\x1f2\x1fleft\x1f40px\x1ey\x1f2\x1ftop\x1f30px\x1e",
        "y\x1f2\x1fwidth\x1f80px\x1ey\x1f2\x1fheight\x1f60px"
    )));
    for declaration in style.split(';').filter(|part| !part.is_empty()) {
        let (name, value) = declaration.split_once(':').expect("fixture CSS declaration");
        tree.replay(&parse_ops(&format!("y\x1f2\x1f{name}\x1f{value}")));
    }
    tree.resolve_native_styles_scaled(ThemeKind::Light, SHADOW_VIEW.0, SHADOW_VIEW.1, dpi);
    let layout = VLayout::build_with_font(&tree, SHADOW_VIEW.0 * dpi, SHADOW_VIEW.1 * dpi, Some(font)).unwrap();
    let painted = paint(&tree, &layout, font);
    (tree, layout, painted)
}

fn shadow_pixels(painted: &Painted, font: &mut cosmic_text::FontSystem, dpi: f32, clear: [f32; 4]) -> (u32, u32, Vec<u8>) {
    assert!(painted.images.is_empty(), "shadow fixture has no image assets");
    let mut renderer = Renderer::new_offscreen((SHADOW_VIEW.0 * dpi) as u32, (SHADOW_VIEW.1 * dpi) as u32);
    renderer.set_clear(clear);
    let mut scene = Scene::new(font);
    let mut swash = cosmic_text::SwashCache::new();
    scene.set_background(&painted.quads);
    scene.set_shadows(&painted.shadows);
    let lines: Vec<_> = painted.texts.iter().map(to_line_spec).collect();
    scene.set_lines(&renderer.queue, font, &mut swash, &mut renderer.atlas, &lines);
    renderer.upload(&mut scene);
    renderer.set_draw_order(painted.order.iter().map(|op| match *op {
        PaintOp::Quad(index) => SceneDraw::Quad(index),
        PaintOp::Shadow(index) => SceneDraw::Shadow(index),
        PaintOp::PushOpacity(alpha) => SceneDraw::PushOpacity(alpha),
        PaintOp::PopOpacity => SceneDraw::PopOpacity,
        PaintOp::PushTransform(matrix) => SceneDraw::PushTransform(matrix),
        PaintOp::PopTransform => SceneDraw::PopTransform,
        PaintOp::PushRoundedClip(clip) => SceneDraw::PushRoundedClip(clip), PaintOp::PopRoundedClip => SceneDraw::PopRoundedClip,
        PaintOp::Text(index) => SceneDraw::Text(index),
        PaintOp::Image(index) => SceneDraw::Image(index),
        PaintOp::Clip(clip) => SceneDraw::Clip(clip),
    }).collect());
    renderer.ensure_offscreen();
    renderer.draw(renderer.offscreen_view());
    renderer.poll_wait();
    renderer.read_offscreen()
}

fn shadow_sample(frame: &(u32, u32, Vec<u8>), dpi: f32, point: (f32, f32)) -> [u8; 4] {
    let (x, y) = ((point.0 * dpi) as usize, (point.1 * dpi) as usize);
    let offset = (y * frame.0 as usize + x) * 4;
    frame.2[offset..offset + 4].try_into().unwrap()
}

fn shadow_expect(failures: &mut Vec<String>, name: &str, frame: &(u32, u32, Vec<u8>), dpi: f32,
    point: (f32, f32), expected: [u8; 4]) {
    let actual = shadow_sample(frame, dpi, point);
    let ok = actual.iter().zip(expected).all(|(got, want)| got.abs_diff(want) <= 1);
    println!("shadow-shape: {name} {} dpi={dpi} logical={point:?} actual={actual:?} expected={expected:?} tolerance=1 frame={}x{}",
        if ok { "PASS" } else { "FAIL" }, frame.0, frame.1);
    if !ok { failures.push(format!("{name} dpi={dpi} actual={actual:?} expected={expected:?}")); }
}

#[test]
fn shadow_shape_outer_transparent_owner_has_unshifted_rounded_knockout_gpu() {
    let _gpu = gpu_test_guard();
    let mut font = cosmic_text::FontSystem::new();
    let mut failures = Vec::new();
    for dpi in [1.0, 1.5, 2.0] {
        let (_, layout, painted) = shadow_fixture(&mut font,
            "background:transparent;border-radius:12px;box-shadow:12px 8px 0 6px rgba(255,0,0,0.75)", dpi);
        println!("shadow-shape: outer owner={:?} dpi={dpi}", layout.rects[&2]);
        let frame = shadow_pixels(&painted, &mut font, dpi, [0.0; 4]);
        for (name, point, expected) in [
            ("transparent deep interior", (75.0, 60.0), [0; 4]),
            ("original left strip not shifted with caster", (48.0, 60.0), [0; 4]),
            ("outside original but inside translated owner", (126.0, 64.0), [191, 0, 0, 191]),
            ("rounded corner outside original shape", (119.0, 89.0), [191, 0, 0, 191]),
            ("beyond caster remains transparent", (150.0, 110.0), [0; 4]),
        ] { shadow_expect(&mut failures, name, &frame, dpi, point, expected); }
    }
    assert!(failures.is_empty(), "outer knockout GPU failures: {failures:?}");
}

#[test]
fn shadow_shape_inset_paints_padding_after_background_before_border_gpu() {
    let _gpu = gpu_test_guard();
    let mut font = cosmic_text::FontSystem::new();
    let mut failures = Vec::new();
    for dpi in [1.0, 1.5, 2.0] {
        let (_, layout, painted) = shadow_fixture(&mut font,
            "background:#ffffff;border:4px solid #0000ff;padding:10px;box-shadow:inset 8px 6px 0 3px #ff0000", dpi);
        println!("shadow-shape: inset owner={:?} content={:?} dpi={dpi}", layout.rects[&2], layout.content_rect(2));
        let frame = shadow_pixels(&painted, &mut font, dpi, [0.0; 4]);
        for (name, point, expected) in [
            ("inset left padding visible over opaque body", (46.0, 60.0), [255, 0, 0, 255]),
            ("inset top padding visible", (80.0, 36.0), [255, 0, 0, 255]),
            ("inset open hole preserves background", (80.0, 60.0), [255; 4]),
            ("inset never paints border", (42.0, 60.0), [0, 0, 255, 255]),
            ("inset never paints outside owner", (36.0, 60.0), [0; 4]),
        ] { shadow_expect(&mut failures, name, &frame, dpi, point, expected); }
    }
    assert!(failures.is_empty(), "inset GPU failures: {failures:?}");
}

#[test]
fn shadow_shape_inset_signed_spread_and_collapse_gpu() {
    let _gpu = gpu_test_guard();
    let mut font = cosmic_text::FontSystem::new();
    let mut failures = Vec::new();
    for dpi in [1.0, 1.5, 2.0] {
        for (spread, near_hole, center) in [
            (3, [255, 0, 0, 255], [255; 4]),
            (-3, [255; 4], [255; 4]),
            (100, [255, 0, 0, 255], [255, 0, 0, 255]),
        ] {
            let (_, _, painted) = shadow_fixture(&mut font, &format!(
                "background:#ffffff;border:4px solid #0000ff;box-shadow:inset 8px 0 0 {spread}px #ff0000"), dpi);
            let frame = shadow_pixels(&painted, &mut font, dpi, [0.0; 4]);
            shadow_expect(&mut failures, &format!("inset spread={spread} hole boundary"), &frame, dpi, (50.0, 60.0), near_hole);
            shadow_expect(&mut failures, &format!("inset spread={spread} hole center"), &frame, dpi, (80.0, 60.0), center);
            shadow_expect(&mut failures, "collapsed or expanded hole cannot cross border", &frame, dpi, (42.0, 60.0), [0, 0, 255, 255]);
        }
    }
    assert!(failures.is_empty(), "inset signed spread/collapse GPU failures: {failures:?}");
}

#[test]
fn shadow_shape_interleaved_layers_keep_first_on_top_gpu() {
    let _gpu = gpu_test_guard();
    let mut font = cosmic_text::FontSystem::new();
    let mut failures = Vec::new();
    for dpi in [1.0, 1.5, 2.0] {
        let (_, layout, painted) = shadow_fixture(&mut font, concat!(
            "background:#ffffff;border:4px solid #0000ff;box-shadow:",
            "inset 8px 0 0 3px rgba(255,0,0,0.5), 12px 8px 0 6px rgba(255,0,0,0.5), ",
            "inset 8px 0 0 3px #00ff00, 12px 8px 0 6px #0000ff"), dpi);
        let owner = layout.rects[&2];
        let frame = shadow_pixels(&painted, &mut font, dpi, [0.0; 4]);
        shadow_expect(&mut failures, "first outer over second outer", &frame, dpi,
            ((owner.x + owner.w) / dpi + 8.0, 60.0), [128, 0, 127, 255]);
        shadow_expect(&mut failures, "first inset over second inset", &frame, dpi, (46.0, 60.0), [128, 127, 0, 255]);
        shadow_expect(&mut failures, "outer remains behind opaque background", &frame, dpi, (80.0, 60.0), [255; 4]);
        shadow_expect(&mut failures, "border remains above shadows", &frame, dpi, (42.0, 60.0), [0, 0, 255, 255]);
    }
    assert!(failures.is_empty(), "layer order GPU failures: {failures:?}");
}

#[test]
fn shadow_shape_blur_has_continuous_falloff_and_keeps_owner_masks_gpu() {
    let _gpu = gpu_test_guard();
    let mut font = cosmic_text::FontSystem::new();
    let mut failures = Vec::new();
    for dpi in [1.0, 1.5, 2.0] {
        let (_, _, outer) = shadow_fixture(&mut font,
            "background:transparent;box-shadow:10px 0 12px 0 #ff0000", dpi);
        let frame = shadow_pixels(&outer, &mut font, dpi, [0.0; 4]);
        shadow_expect(&mut failures, "blur cannot fill owner", &frame, dpi, (70.0, 60.0), [0; 4]);
        shadow_expect(&mut failures, "blur past finite support", &frame, dpi, (145.0, 60.0), [0; 4]);
        let near = shadow_sample(&frame, dpi, (132.0, 60.0))[3];
        let far = shadow_sample(&frame, dpi, (138.0, 60.0))[3];
        assert!(0 < far && far < near && near < 255, "outer falloff dpi={dpi} near={near} far={far}");
        let (_, _, inset) = shadow_fixture(&mut font,
            "background:transparent;border:4px solid #0000ff;box-shadow:inset 10px 0 12px 0 #ff0000", dpi);
        let frame = shadow_pixels(&inset, &mut font, dpi, [0.0; 4]);
        shadow_expect(&mut failures, "inset blur cannot escape owner", &frame, dpi, (36.0, 60.0), [0; 4]);
        shadow_expect(&mut failures, "inset blur keeps border", &frame, dpi, (42.0, 60.0), [0, 0, 255, 255]);
        shadow_expect(&mut failures, "inset hole center clear", &frame, dpi, (80.0, 60.0), [0; 4]);
        let near = shadow_sample(&frame, dpi, (56.0, 60.0))[3];
        let far = shadow_sample(&frame, dpi, (62.0, 60.0))[3];
        assert!(0 < far && far < near && near < 255, "inset falloff dpi={dpi} near={near} far={far}");
    }
    assert!(failures.is_empty(), "blur mask failures: {failures:?}");
}

#[test]
fn shadow_shape_zero_radius_stays_square_after_spread_gpu() {
    let _gpu = gpu_test_guard();
    let mut font = cosmic_text::FontSystem::new();
    let mut failures = Vec::new();
    for dpi in [1.0, 1.5, 2.0] {
        let (_, _, outer) = shadow_fixture(&mut font,
            "background:transparent;box-shadow:0 0 0 10px #00ff00", dpi);
        let outer_frame = shadow_pixels(&outer, &mut font, dpi, [0.0; 4]);
        shadow_expect(&mut failures, "square outer corner", &outer_frame, dpi, (31.5, 21.5), [0, 255, 0, 255]);
        shadow_expect(&mut failures, "square owner hole", &outer_frame, dpi, (45.0, 35.0), [0; 4]);
        if outer.shadows[0].params[0] != 0.0 { failures.push(format!("outer square radius={} dpi={dpi}", outer.shadows[0].params[0])); }

        for (style, hole_point) in [
            ("background:transparent;box-shadow:inset 12px 12px 0 -10px #ff0000", (43.5, 33.5)),
            ("background:transparent;border:4px solid #0000ff;border-radius:4px;box-shadow:inset 12px 12px 0 -10px #ff0000", (47.5, 37.5)),
        ] {
            let (_, _, inset) = shadow_fixture(&mut font, style, dpi);
            let frame = shadow_pixels(&inset, &mut font, dpi, [0.0; 4]);
            shadow_expect(&mut failures, "square expanded inset hole", &frame, dpi, hole_point, [0; 4]);
            if inset.shadows[0].params[0] != 0.0 { failures.push(format!("inset square radius={} dpi={dpi} style={style}", inset.shadows[0].params[0])); }
        }
        let (_, _, rounded) = shadow_fixture(&mut font,
            "background:transparent;border-radius:12px;box-shadow:0 0 0 10px #00ff00", dpi);
        assert_eq!(rounded.shadows[0].params[0], 22.0 * dpi, "nonzero outer radius keeps its existing spread rule");
        let (_, _, rounded_inset) = shadow_fixture(&mut font,
            "background:transparent;border-radius:12px;box-shadow:inset 12px 12px 0 -10px #ff0000", dpi);
        assert_eq!(rounded_inset.shadows[0].params[0], 22.0 * dpi, "nonzero inset radius keeps its existing spread rule");
    }
    assert!(failures.is_empty(), "square shadow shape failures: {failures:?}");
}

#[test]
fn shadow_shape_ancestor_clip_own_overflow_hidden_and_alpha_gpu() {
    let _gpu = gpu_test_guard();
    let mut font = cosmic_text::FontSystem::new();
    let mut failures = Vec::new();
    for dpi in [1.0, 1.5, 2.0] {
        let (mut tree, _, _) = shadow_fixture(&mut font,
            "overflow:hidden;background:transparent;box-shadow:0 0 0 12px #ff0000", dpi);
        tree.replay(&parse_ops(concat!(
            "y\x1f1\x1fwidth\x1f125px\x1ey\x1f1\x1fheight\x1f140px\x1ey\x1f1\x1foverflow\x1fhidden\x1e",
            "y\x1f1\x1fopacity\x1f0.5\x1ey\x1f2\x1fopacity\x1f0.5"
        )));
        tree.resolve_native_styles_scaled(ThemeKind::Light, SHADOW_VIEW.0, SHADOW_VIEW.1, dpi);
        let layout = VLayout::build_with_font(&tree, SHADOW_VIEW.0 * dpi, SHADOW_VIEW.1 * dpi, Some(&mut font)).unwrap();
        let painted = paint(&tree, &layout, &mut font);
        let frame = shadow_pixels(&painted, &mut font, dpi, [0.0; 4]);
        shadow_expect(&mut failures, "own overflow must not crop shadow; ancestor alpha once", &frame, dpi, (35.0, 60.0), [64, 0, 0, 64]);
        shadow_expect(&mut failures, "shadow inside ancestor clip visible", &frame, dpi, (123.0, 60.0), [64, 0, 0, 64]);
        shadow_expect(&mut failures, "ancestor clips outer ink", &frame, dpi, (129.0, 60.0), [0; 4]);
        for guard in ["visibility:hidden", "opacity:0", "display:none"] {
            let (_, _, hidden) = shadow_fixture(&mut font, &format!(
                "box-shadow:0 0 8px 12px #ff0000,inset 0 0 8px 100px #00ff00;{guard}"), dpi);
            let frame = shadow_pixels(&hidden, &mut font, dpi, [0.0; 4]);
            assert!(frame.2.iter().all(|value| *value == 0), "{guard} must emit no shadow ink dpi={dpi}");
        }
    }
    assert!(failures.is_empty(), "clip/alpha GPU failures: {failures:?}");
}

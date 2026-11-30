use cosmic_text::{FontSystem, SwashCache};
use crabpad_runtime::render::{ImageSpec, Renderer, Scene, SceneDraw, image::{decode, Format, CAPS}};
use crabpad_runtime::vline::{parse_ops, Tree, VLayout, paint::{paint, PaintOp}, sheet::ThemeKind};
use std::sync::{Mutex, MutexGuard};

static GPU_TEST_LOCK: Mutex<()> = Mutex::new(());

fn gpu_test_guard() -> MutexGuard<'static, ()> {
    GPU_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn image_tree(svg: &str, extra: &str, dpi: f32) -> (Tree, VLayout) {
    let source = format!("data:image/svg+xml,{svg}");
    let mut tree = Tree::new();
    tree.replay(&parse_ops(&format!(concat!(
        "c\x1f1\x1fROOT\x1e",
        "c\x1f2\x1fimg\x1ei\x1f2\x1f1\x1f-\x1ep\x1f2\x1fsrc\x1f{}\x1e",
        "y\x1f2\x1fposition\x1fabsolute\x1ey\x1f2\x1fleft\x1f20px\x1ey\x1f2\x1ftop\x1f20px\x1e",
        "y\x1f2\x1fwidth\x1f60px\x1ey\x1f2\x1fheight\x1f40px"
    ), source)));
    tree.replay(&parse_ops(extra));
    tree.resolve_native_styles_scaled(ThemeKind::Light, 160.0, 140.0, dpi);
    assert_eq!(tree.images.load_pending_sync(), 1, "real image request must be decoded");
    assert!(tree.images.error(&source).is_none(), "SVG decode error: {:?}", tree.images.error(&source));
    tree.resolve_native_styles_scaled(ThemeKind::Light, 160.0, 140.0, dpi);
    let layout = VLayout::build(&tree, 160.0 * dpi, 140.0 * dpi).unwrap();
    (tree, layout)
}

fn render(tree: &Tree, layout: &VLayout) -> (u32, u32, Vec<u8>) {
    let _gpu = gpu_test_guard();
    let mut font = FontSystem::new();
    let painted = paint(tree, layout, &mut font);
    let mut renderer = Renderer::new_offscreen(layout.viewport.0 as u32, layout.viewport.1 as u32);
    renderer.set_clear([0.0; 4]);
    let mut scene = Scene::new(&mut font);
    scene.set_background(&painted.quads);
    scene.set_shadows(&painted.shadows);
    let lines = painted.texts.iter().map(crabpad_runtime::vline::paint::to_line_spec).collect::<Vec<_>>();
    scene.set_lines(&renderer.queue, &mut font, &mut SwashCache::new(), &mut renderer.atlas, &lines);
    let assets = painted.images.iter().map(|image| tree.images.asset(&image.src)).collect::<Vec<_>>();
    let keys = painted.images.iter().map(|image| tree.images.cache_key(&image.src)).collect::<Vec<_>>();
    let images = painted.images.iter().zip(&assets).zip(&keys).map(|((image, asset), key)| ImageSpec {
        key, rect: image.rect, alpha: image.alpha, asset: asset.as_deref(),
    }).collect::<Vec<_>>();
    scene.set_images(&renderer.queue, &mut renderer.images, &images);
    renderer.upload(&mut scene);
    renderer.set_draw_order(painted.order.iter().map(|op| match *op {
        PaintOp::Quad(i) => SceneDraw::Quad(i), PaintOp::Shadow(i) => SceneDraw::Shadow(i),
        PaintOp::Text(i) => SceneDraw::Text(i), PaintOp::Image(i) => SceneDraw::Image(i),
        PaintOp::Clip(clip) => SceneDraw::Clip(clip),
        PaintOp::PushOpacity(alpha) => SceneDraw::PushOpacity(alpha), PaintOp::PopOpacity => SceneDraw::PopOpacity,
        PaintOp::PushTransform(matrix) => SceneDraw::PushTransform(matrix), PaintOp::PopTransform => SceneDraw::PopTransform,
        PaintOp::PushRoundedClip(clip) => SceneDraw::PushRoundedClip(clip), PaintOp::PopRoundedClip => SceneDraw::PopRoundedClip,
    }).collect());
    renderer.ensure_offscreen(); renderer.draw(renderer.offscreen_view()); renderer.poll_wait();
    renderer.read_offscreen()
}

fn expect_pixel(frame: &(u32, u32, Vec<u8>), dpi: f32, point: [f32; 2], expected: [u8; 4], label: &str) {
    let index = (((point[1] * dpi) as u32 * frame.0 + (point[0] * dpi) as u32) * 4) as usize;
    let actual = &frame.2[index..index + 4];
    assert!(actual.iter().zip(expected).all(|(&a, b)| a.abs_diff(b) <= 1),
        "{label} dpi={dpi} point={point:?} actual={actual:?} expected={expected:?} frame={}x{}", frame.0, frame.1);
}

#[test]
fn external_svg_pixels_preserve_root_paint_and_composite_internal_groups() {
    let svg = concat!(
        "<svg viewBox='0 0 60 40' fill='blue' opacity='0.5'>",
        "<g opacity='0.5'><rect x='0' y='0' width='40' height='40' fill='red'/>",
        "<rect x='20' y='0' width='40' height='40'/></g></svg>"
    );
    for dpi in [1.0, 1.5, 2.0] {
        let (tree, layout) = image_tree(svg, "y\x1f2\x1fopacity\x1f0.5", dpi);
        let frame = render(&tree, &layout);
        expect_pixel(&frame, dpi, [25.0, 35.0], [32, 0, 0, 32], "red-only/root and element alpha");
        expect_pixel(&frame, dpi, [50.0, 35.0], [0, 0, 32, 32], "opaque blue covers red before group alpha");
        expect_pixel(&frame, dpi, [75.0, 35.0], [0, 0, 32, 32], "root fill inherited by shape");
        expect_pixel(&frame, dpi, [90.0, 35.0], [0; 4], "outside image");
    }
}

#[test]
fn external_svg_has_its_own_color_scope_and_content_box() {
    for dpi in [1.0, 1.5, 2.0] {
        for (root, expected) in [("", [0, 0, 0, 255]), ("color='#00ff00' style='fill:currentColor'", [0, 255, 0, 255])] {
            let svg = format!("<svg viewBox='0 0 40 20' {root}><rect width='40' height='20' fill='currentColor'/></svg>");
            let (tree, layout) = image_tree(&svg, concat!(
                "y\x1f1\x1fcolor\x1fred\x1ey\x1f2\x1fcolor\x1fred\x1ey\x1f2\x1ffill\x1fred\x1e",
                "y\x1f2\x1fbox-sizing\x1fborder-box\x1ey\x1f2\x1fpadding\x1f4px\x1ey\x1f2\x1fborder\x1f1px solid blue"
            ), dpi);
            let frame = render(&tree, &layout);
            expect_pixel(&frame, dpi, [40.0, 40.0], expected, "external image cannot inherit host color");
            expect_pixel(&frame, dpi, [22.0, 40.0], [0; 4], "image cannot fill element padding");
            expect_pixel(&frame, dpi, [20.0, 40.0], [0, 0, 255, 255], "CSS border stays outside image");
        }
    }
}

#[test]
fn external_svg_natural_size_and_viewport_aspect_ratio_are_distinct() {
    let svg = "<svg width='80' height='40' viewBox='10 20 20 20'><rect x='10' y='20' width='20' height='20' fill='red'/></svg>";
    let asset = decode(svg.as_bytes(), Format::Svg, CAPS).unwrap();
    assert_eq!(asset.dims(), (80, 40), "viewBox maps coordinates, not declared intrinsic dimensions");
    for dpi in [1.0, 1.5, 2.0] {
        let (tree, layout) = image_tree(svg, "y\x1f2\x1fwidth\x1fauto\x1ey\x1f2\x1fheight\x1fauto", dpi);
        assert_eq!([layout.rects[&2].w, layout.rects[&2].h], [80.0 * dpi, 40.0 * dpi]);
        let frame = render(&tree, &layout);
        expect_pixel(&frame, dpi, [25.0, 40.0], [0; 4], "default xMidYMid meet left letterbox");
        expect_pixel(&frame, dpi, [50.0, 40.0], [255, 0, 0, 255], "viewBox offset mapped into center");
        expect_pixel(&frame, dpi, [95.0, 40.0], [0; 4], "default xMidYMid meet right letterbox");
    }
}

#[test]
fn external_svg_uses_the_same_transform_and_ancestor_clip_as_other_paint() {
    let svg = "<svg viewBox='0 0 60 40' preserveAspectRatio='none'><rect x='-20' y='-20' width='100' height='80' fill='red'/></svg>";
    for dpi in [1.0, 1.5, 2.0] {
        let (tree, layout) = image_tree(svg, concat!(
            "y\x1f2\x1fleft\x1f60px\x1ey\x1f2\x1ftransform\x1frotate(90deg)\x1ey\x1f2\x1ftransform-origin\x1f0 0\x1e",
            "y\x1f1\x1fwidth\x1f55px\x1ey\x1f1\x1fheight\x1f65px\x1ey\x1f1\x1foverflow\x1fhidden"
        ), dpi);
        let frame = render(&tree, &layout);
        expect_pixel(&frame, dpi, [40.0, 40.0], [255, 0, 0, 255], "rotated external SVG");
        expect_pixel(&frame, dpi, [58.0, 40.0], [0; 4], "parent rectangular clipping");
        expect_pixel(&frame, dpi, [40.0, 75.0], [0; 4], "parent bottom clipping");
        expect_pixel(&frame, dpi, [12.0, 40.0], [0; 4], "SVG viewport cannot overflow the image");
    }
}

#[test]
fn external_svg_rejects_unsupported_or_unbounded_input_instead_of_silent_blank() {
    for (label, svg) in [
        ("unsupported gradient", "<svg><defs><linearGradient id='paint'/></defs><rect fill='url(#paint)' width='20' height='20'/></svg>".to_string()),
        ("active content", "<svg><script>notExecuted()</script><rect width='20' height='20'/></svg>".to_string()),
        ("external reference", "<svg><use href='https://example.invalid/icon.svg'/></svg>".to_string()),
        ("nonfinite viewBox", "<svg viewBox='0 0 inf 20'><rect width='20' height='20'/></svg>".to_string()),
        ("nonfinite geometry", "<svg><rect width='inf' height='20'/></svg>".to_string()),
        ("missing close", "<svg><g><rect width='20' height='20'/></svg>".to_string()),
        ("too many elements", format!("<svg>{}</svg>", "<rect width='1' height='1'/>".repeat(129))),
        ("too much nesting", format!("<svg>{}<rect width='1' height='1'/>{}</svg>", "<g>".repeat(10), "</g>".repeat(10))),
    ] {
        let result = decode(svg.as_bytes(), Format::Svg, CAPS);
        assert!(result.is_err(), "{label}: decoded as success instead of reporting unsupported/malformed SVG");
        assert!(result.unwrap_err().contains("SVG"), "{label}: diagnostic must identify the format");
    }
    assert!(decode(b"<svg/>", Format::Svg, CAPS).is_ok(), "a genuinely empty SVG is valid");
}

#[test]
fn external_svg_aspect_none_slice_and_alignment_have_distinct_pixels() {
    for dpi in [1.0, 1.5, 2.0] {
        for (aspect, left, middle, right) in [
            ("none", [255, 0, 0, 255], [0, 0, 255, 255], [0, 0, 255, 255]),
            ("xMinYMin meet", [255, 0, 0, 255], [0, 0, 255, 255], [0; 4]),
            ("xMaxYMax meet", [0; 4], [255, 0, 0, 255], [0, 0, 255, 255]),
            ("xMidYMid slice", [255, 0, 0, 255], [0, 0, 255, 255], [0, 0, 255, 255]),
        ] {
            let svg = format!("<svg viewBox='0 0 40 40' preserveAspectRatio='{aspect}'><rect width='20' height='40' fill='red'/><rect x='20' width='20' height='40' fill='blue'/></svg>");
            let (tree, layout) = image_tree(&svg, "", dpi);
            let frame = render(&tree, &layout);
            for (x, expected) in [(25.0, left), (51.0, middle), (75.0, right)] {
                expect_pixel(&frame, dpi, [x, 40.0], expected, aspect);
            }
        }
    }
}

#[test]
fn external_svg_resolved_hidden_styles_and_metadata_do_not_paint_or_leak() {
    for hide in ["display='none'", "style='--shown:none;display:var(--shown)'", "opacity='0'"] {
        let svg = format!("<svg viewBox='0 0 60 40'><title>Native > SVG</title><desc>Fixture</desc><g {hide}><rect width='60' height='40' fill='red'/></g><rect x='40' width='20' height='40' fill='blue'/></svg>");
        let (tree, layout) = image_tree(&svg, "", 1.0);
        let frame = render(&tree, &layout);
        expect_pixel(&frame, 1.0, [30.0, 40.0], [0; 4], hide);
        expect_pixel(&frame, 1.0, [70.0, 40.0], [0, 0, 255, 255], "following shape remains visible");
    }
}

#[test]
fn external_svg_parser_refuses_nonfinite_paint_and_silently_ignored_path_syntax() {
    let mut failures = Vec::new();
    for (label, svg) in [
        ("nan color", "<svg><rect width='20' height='20' fill='rgba(NaN,0,0,1)'/></svg>"),
        ("nan alpha", "<svg><rect width='20' height='20' style='fill:rgba(255,0,0,NaN)'/></svg>"),
        ("path punctuation", "<svg><path d='M0!0 L20 0L20 20Z'/></svg>"),
        ("nested shape", "<svg><rect width='20' height='20'><rect width='10' height='10'/></rect></svg>"),
        ("viewBox attribute duplicate", "<svg viewBox='0 0 20 20' viewBox='0 0 30 30'/>"),
        ("DOCTYPE", "<!DOCTYPE svg><svg/>"),
        ("unquoted attribute", "<svg><rect width=20 height='20'/></svg>"),
        ("unmatched root", "<svg><rect/></svg></svg>"),
    ] {
        if decode(svg.as_bytes(), Format::Svg, CAPS).is_ok() { failures.push(label); }
    }
    assert!(failures.is_empty(), "unsupported SVG inputs reported success: {failures:?}");
}

#[test]
fn external_svg_caps_and_parsed_geometry_are_accounted_in_image_store() {
    let svg = "<svg viewBox='0 0 60 40'><circle cx='20' cy='20' r='18' fill='red'/></svg>";
    let asset = decode(svg.as_bytes(), Format::Svg, CAPS).unwrap();
    assert!(asset.bytes() >= 48 * std::mem::size_of::<(f32, f32)>(), "flattened geometry cannot be free in the cache budget");
    for caps in [crabpad_runtime::render::image::Caps { max_edge: 30, max_pixels: 12_000_000 },
        crabpad_runtime::render::image::Caps { max_edge: 4096, max_pixels: 1000 }] {
        assert!(decode(svg.as_bytes(), Format::Svg, caps).is_err(), "SVG natural dimensions obey decode caps");
    }
    let context = crabpad_runtime::render::image::ImageContext::default();
    context.note("fixture.svg");
    let request = context.take_requests().pop().unwrap();
    let bytes = asset.bytes();
    assert!(context.complete(&request, Ok(asset)));
    assert_eq!(context.used_bytes(), bytes);
    context.invalidate();
    assert_eq!(context.used_bytes(), 0);
    assert!(context.asset("fixture.svg").is_none());
}

#[test]
fn unloaded_image_slots_cannot_reindex_a_later_ready_raster() {
    let source = "ready-raster";
    let mut tree = Tree::new();
    tree.images.note(source);
    let request = tree.images.take_requests().pop().unwrap();
    assert!(tree.images.complete(&request, Ok(crabpad_runtime::render::image::Asset::Raster {
        w: 1, h: 1, rgba: std::sync::Arc::from([0, 0, 255, 255]),
    })));
    tree.replay(&parse_ops(concat!(
        "c\x1f1\x1fROOT\x1e",
        "c\x1f2\x1fimg\x1ei\x1f2\x1f1\x1f-\x1ep\x1f2\x1fsrc\x1fnot-loaded\x1e",
        "y\x1f2\x1fposition\x1fabsolute\x1ey\x1f2\x1fleft\x1f20px\x1ey\x1f2\x1ftop\x1f20px\x1ey\x1f2\x1fwidth\x1f20px\x1ey\x1f2\x1fheight\x1f20px\x1ey\x1f2\x1fopacity\x1f0.25\x1e",
        "c\x1f3\x1fimg\x1ei\x1f3\x1f1\x1f-\x1ep\x1f3\x1fsrc\x1fready-raster\x1e",
        "y\x1f3\x1fposition\x1fabsolute\x1ey\x1f3\x1fleft\x1f70px\x1ey\x1f3\x1ftop\x1f20px\x1ey\x1f3\x1fwidth\x1f20px\x1ey\x1f3\x1fheight\x1f20px"
    )));
    tree.resolve_native_styles_scaled(ThemeKind::Light, 160.0, 140.0, 1.0);
    let layout = VLayout::build(&tree, 160.0, 140.0).unwrap();
    let frame = render(&tree, &layout);
    expect_pixel(&frame, 1.0, [30.0, 30.0], [0; 4], "not yet loaded image stays empty");
    expect_pixel(&frame, 1.0, [80.0, 30.0], [0, 0, 255, 255], "ready raster retains its own order and alpha");
}

#[test]
fn external_svg_rounded_ancestor_cannot_clip_a_following_raster() {
    let svg = "<svg viewBox='0 0 60 60'><rect width='60' height='60' fill='red'/></svg>";
    for dpi in [1.0, 1.5, 2.0] {
        let (mut tree, _) = image_tree(svg, concat!(
            "c\x1f4\x1fdiv\x1ei\x1f4\x1f1\x1f-\x1e",
            "y\x1f4\x1fposition\x1fabsolute\x1ey\x1f4\x1fleft\x1f20px\x1ey\x1f4\x1ftop\x1f20px\x1ey\x1f4\x1fwidth\x1f60px\x1ey\x1f4\x1fheight\x1f60px\x1ey\x1f4\x1fborder-radius\x1f20px\x1ey\x1f4\x1foverflow\x1fhidden\x1e",
            "r\x1f2\x1ei\x1f2\x1f4\x1f-\x1ey\x1f2\x1fleft\x1f0\x1ey\x1f2\x1ftop\x1f0\x1ey\x1f2\x1fheight\x1f60px\x1ey\x1f2\x1fz-index\x1f1"
        ), dpi);
        tree.images.note("green");
        let request = tree.images.take_requests().into_iter().find(|r| r.src() == "green").unwrap();
        tree.images.complete(&request, Ok(crabpad_runtime::render::image::Asset::Raster {
            w: 1, h: 1, rgba: std::sync::Arc::from([0, 255, 0, 255]),
        }));
        tree.replay(&parse_ops(concat!(
            "c\x1f3\x1fimg\x1ei\x1f3\x1f1\x1f-\x1ep\x1f3\x1fsrc\x1fgreen\x1e",
            "y\x1f3\x1fposition\x1fabsolute\x1ey\x1f3\x1fleft\x1f100px\x1ey\x1f3\x1ftop\x1f20px\x1ey\x1f3\x1fwidth\x1f20px\x1ey\x1f3\x1fheight\x1f20px\x1ey\x1f3\x1fz-index\x1f2"
        )));
        tree.resolve_native_styles_scaled(ThemeKind::Light, 160.0, 140.0, dpi);
        let layout = VLayout::build(&tree, 160.0 * dpi, 140.0 * dpi).unwrap();
        let frame = render(&tree, &layout);
        expect_pixel(&frame, dpi, [21.0, 21.0], [0; 4], "ancestor rounded corner");
        expect_pixel(&frame, dpi, [50.0, 50.0], [255, 0, 0, 255], "SVG inside ancestor curve");
        expect_pixel(&frame, dpi, [110.0, 30.0], [0, 255, 0, 255], "following raster unaffected by SVG mask");
    }
}

use cosmic_text::{FontSystem, SwashCache};
use crabpad_runtime::render::{ImageSpec, Renderer, Scene, SceneDraw, image::Asset};
use crabpad_runtime::vline::{parse_ops, Tree, VLayout, paint::{paint, PaintOp}, sheet::ThemeKind};
use std::sync::Arc;

fn fixture(fit: &str, position: &str, extra: &str, dpi: f32) -> (Tree, VLayout) {
    let mut tree = Tree::new();
    tree.images.note("swatch");
    let request = tree.images.take_requests().pop().unwrap();
    let rgba = (0..32).flat_map(|i| if i % 8 < 4 { [255, 0, 0, 255] } else { [0, 0, 255, 255] }).collect::<Vec<_>>();
    tree.images.complete(&request, Ok(Asset::Raster { w: 8, h: 4, rgba: Arc::from(rgba) }));
    tree.replay(&parse_ops(concat!(
        "c\x1f1\x1fROOT\x1e",
        "c\x1f2\x1fimg\x1ei\x1f2\x1f1\x1f-\x1ep\x1f2\x1fsrc\x1fswatch\x1ep\x1f2\x1fonClick\x1f1\x1e",
        "y\x1f2\x1fposition\x1fabsolute\x1ey\x1f2\x1fleft\x1f20px\x1ey\x1f2\x1ftop\x1f20px\x1ey\x1f2\x1fwidth\x1f60px\x1ey\x1f2\x1fheight\x1f60px"
    )));
    tree.replay(&parse_ops(&format!("y\x1f2\x1fobject-fit\x1f{fit}\x1ey\x1f2\x1fobject-position\x1f{position}\x1e{extra}")));
    tree.resolve_native_styles_scaled(ThemeKind::Light, 180.0, 140.0, dpi);
    let layout = VLayout::build(&tree, 180.0 * dpi, 140.0 * dpi).unwrap();
    (tree, layout)
}

fn render(tree: &Tree, layout: &VLayout) -> (u32, u32, Vec<u8>) {
    let mut font = FontSystem::new();
    let painted = paint(tree, layout, &mut font);
    let mut renderer = Renderer::new_offscreen(layout.viewport.0 as u32, layout.viewport.1 as u32);
    renderer.set_clear([0.0; 4]);
    let mut scene = Scene::new(&mut font);
    scene.set_background(&painted.quads); scene.set_shadows(&painted.shadows);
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
        PaintOp::PushOpacity(a) => SceneDraw::PushOpacity(a), PaintOp::PopOpacity => SceneDraw::PopOpacity,
        PaintOp::PushTransform(m) => SceneDraw::PushTransform(m), PaintOp::PopTransform => SceneDraw::PopTransform,
        PaintOp::PushRoundedClip(c) => SceneDraw::PushRoundedClip(c), PaintOp::PopRoundedClip => SceneDraw::PopRoundedClip,
    }).collect());
    renderer.ensure_offscreen(); renderer.draw(renderer.offscreen_view()); renderer.poll_wait();
    renderer.read_offscreen()
}

fn pixel(frame: &(u32, u32, Vec<u8>), dpi: f32, x: f32, y: f32) -> [u8; 4] {
    let index = (((y * dpi) as u32 * frame.0 + (x * dpi) as u32) * 4) as usize;
    frame.2[index..index + 4].try_into().unwrap()
}

#[test]
fn object_fit_all_modes_use_natural_ratio_but_do_not_change_layout_or_hit_box() {
    let mut failures = Vec::new();
    for dpi in [1.0, 1.5, 2.0] {
        for (fit, rect) in [
            ("fill", [20.0, 20.0, 60.0, 60.0]), ("contain", [20.0, 35.0, 60.0, 30.0]),
            ("cover", [-10.0, 20.0, 120.0, 60.0]), ("none", [46.0, 48.0, 8.0, 4.0]),
            ("scale-down", [46.0, 48.0, 8.0, 4.0]),
        ] {
            let (tree, layout) = fixture(fit, "center", "", dpi);
            let painted = paint(&tree, &layout, &mut FontSystem::new());
            assert_eq!([layout.rects[&2].w, layout.rects[&2].h], [60.0 * dpi; 2], "fit cannot participate in layout");
            let actual = painted.images[0].rect;
            if !actual.iter().zip(rect).all(|(&a, b)| (a - b * dpi).abs() < 0.01) {
                failures.push(format!("fit={fit} dpi={dpi} image={actual:?} expected={rect:?}"));
            }
            assert_eq!(layout.hit_test(&tree, 25.0 * dpi, 25.0 * dpi), Some(2), "letterboxing does not shrink the element's hit area");
        }
    }
    assert!(failures.is_empty(), "object-fit failures: {failures:#?}");
}

#[test]
fn object_position_keywords_percent_lengths_and_edge_offsets_use_free_space() {
    let mut failures = Vec::new();
    for dpi in [1.0, 1.5, 2.0] {
        for (position, origin) in [
            ("left top", [20.0, 20.0]), ("bottom right", [72.0, 76.0]),
            ("25% 75%", [33.0, 62.0]), ("4px 6px", [24.0, 26.0]),
            ("right 4px bottom 6px", [68.0, 70.0]),
            ("top 4px right", [72.0, 24.0]),
            ("calc(100% - 4px) calc(50% + 2px)", [68.0, 50.0]),
            ("bottom", [46.0, 76.0]),
        ] {
            let (tree, layout) = fixture("none", position, "", dpi);
            let painted = paint(&tree, &layout, &mut FontSystem::new());
            let actual = painted.images[0].rect;
            if !actual[..2].iter().zip(origin).all(|(&a, b)| (a - b * dpi).abs() < 0.01) {
                failures.push(format!("position={position} dpi={dpi} image={actual:?} expected_origin={origin:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "object-position failures: {failures:#?}");
}

#[test]
fn object_cover_crops_pixels_to_content_box_and_restores_following_background() {
    for dpi in [1.0, 1.5, 2.0] {
        let (tree, layout) = fixture("cover", "center", concat!(
            "c\x1f3\x1fdiv\x1ei\x1f3\x1f1\x1f-\x1ey\x1f3\x1fposition\x1fabsolute\x1ey\x1f3\x1fleft\x1f120px\x1ey\x1f3\x1ftop\x1f20px\x1ey\x1f3\x1fwidth\x1f20px\x1ey\x1f3\x1fheight\x1f20px\x1ey\x1f3\x1fbackground\x1flime"
        ), dpi);
        let frame = render(&tree, &layout);
        for (x, y, expected) in [(10.0, 40.0, [0; 4]), (30.0, 40.0, [255, 0, 0, 255]),
            (70.0, 40.0, [0, 0, 255, 255]), (90.0, 40.0, [0; 4]), (130.0, 30.0, [0, 255, 0, 255])] {
            assert_eq!(pixel(&frame, dpi, x, y), expected, "cover clip dpi={dpi} point={x},{y}");
        }
        let (tree, layout) = fixture("contain", "center", "", dpi);
        let frame = render(&tree, &layout);
        assert_eq!(pixel(&frame, dpi, 30.0, 25.0), [0; 4], "contain letterbox dpi={dpi}");
        assert_eq!(pixel(&frame, dpi, 30.0, 40.0), [255, 0, 0, 255]);
    }
}

#[test]
fn replaced_image_own_radius_clips_even_when_overflow_is_visible() {
    for dpi in [1.0, 1.5, 2.0] {
        let (tree, layout) = fixture("fill", "center", "y\x1f2\x1fborder-radius\x1f20px\x1ey\x1f2\x1foverflow\x1fvisible", dpi);
        let frame = render(&tree, &layout);
        assert_eq!(pixel(&frame, dpi, 21.0, 21.0), [0; 4], "replaced content obeys its own curve dpi={dpi}");
        assert_eq!(pixel(&frame, dpi, 30.0, 50.0), [255, 0, 0, 255]);
        assert_eq!(layout.hit_test(&tree, 21.0 * dpi, 21.0 * dpi), None, "paint and hit agree at the clipped corner");
    }
}

#[test]
fn object_properties_reset_and_inherit_at_computed_dpi_without_inheriting_fit_by_default() {
    for dpi in [1.0, 1.5, 2.0] {
        let (tree, layout) = fixture("contain", "right bottom", "y\x1f2\x1fobject-fit\x1funset\x1ey\x1f2\x1fobject-position\x1finitial", dpi);
        let painted = paint(&tree, &layout, &mut FontSystem::new());
        assert_eq!(painted.images[0].rect, [20.0 * dpi, 20.0 * dpi, 60.0 * dpi, 60.0 * dpi]);
        let (tree, layout) = fixture("inherit", "inherit", "y\x1f1\x1fobject-fit\x1fnone\x1ey\x1f1\x1fobject-position\x1f4px 6px", dpi);
        let painted = paint(&tree, &layout, &mut FontSystem::new());
        assert_eq!(painted.images[0].rect, [24.0 * dpi, 26.0 * dpi, 8.0 * dpi, 4.0 * dpi], "computed inherited lengths must not be DPI scaled twice");
    }
}

#[test]
fn image_downsampling_keeps_the_original_intrinsic_size_for_layout_and_none() {
    use crabpad_runtime::render::image::fit_asset;
    for dpi in [1.0, 1.5, 2.0] {
        let (mut tree, _) = fixture("none", "left top", "", dpi);
        tree.images.invalidate();
        tree.images.note("swatch");
        let request = tree.images.take_requests().pop().unwrap();
        let original = Asset::Raster { w: 8, h: 4, rgba: Arc::from([255, 0, 0, 255].repeat(32)) };
        let fitted = fit_asset(original, 4);
        assert_eq!(fitted.dims(), (4, 2), "GPU raster stays bounded");
        assert_eq!(fitted.bytes(), 4 * 2 * 4);
        tree.images.complete(&request, Ok(fitted));
        assert_eq!(tree.images.intrinsic("swatch"), Some((8, 4)), "atlas reduction must not change CSS natural size");
        tree.replay(&parse_ops("y\x1f2\x1fwidth\x1fauto\x1ey\x1f2\x1fheight\x1fauto"));
        tree.resolve_native_styles_scaled(ThemeKind::Light, 180.0, 140.0, dpi);
        let layout = VLayout::build(&tree, 180.0 * dpi, 140.0 * dpi).unwrap();
        let painted = paint(&tree, &layout, &mut FontSystem::new());
        assert_eq!(painted.images[0].rect, [20.0 * dpi, 20.0 * dpi, 8.0 * dpi, 4.0 * dpi]);
        let frame = render(&tree, &layout);
        assert_eq!(pixel(&frame, dpi, 26.0, 22.0), [255, 0, 0, 255]);
    }
}

#[test]
fn object_position_inherits_by_default_while_fit_does_not() {
    for dpi in [1.0, 1.5, 2.0] {
        for declaration in ["", "y\x1f2\x1fobject-position\x1funset"] {
            let (mut tree, _) = fixture("fill", "center", "", dpi);
            tree.replay(&parse_ops("y\x1f2\x1fobject-position\x1f"));
            tree.replay(&parse_ops(concat!(
                "y\x1f1\x1fobject-fit\x1fnone\x1ey\x1f1\x1fobject-position\x1f4px 6px"
            )));
            tree.replay(&parse_ops(declaration));
            tree.resolve_native_styles_scaled(ThemeKind::Light, 180.0, 140.0, dpi);
            let layout = VLayout::build(&tree, 180.0 * dpi, 140.0 * dpi).unwrap();
            let painted = paint(&tree, &layout, &mut FontSystem::new());
            assert_eq!(painted.images[0].rect, [24.0 * dpi, 26.0 * dpi, 60.0 * dpi, 60.0 * dpi], "only object-position inherits: declaration={declaration:?}");
        }
    }
}

#[test]
fn image_content_corner_remains_clipped_inside_padding_and_overflow_mask() {
    for overflow in ["hidden", "visible"] {
        let (tree, layout) = fixture("fill", "center", &format!(
            "y\x1f2\x1fborder-radius\x1f20px\x1ey\x1f2\x1fpadding\x1f4px\x1ey\x1f2\x1fborder\x1f2px solid lime\x1ey\x1f2\x1foverflow\x1f{overflow}"
        ), 1.0);
        let frame = render(&tree, &layout);
        assert_eq!(pixel(&frame, 1.0, 27.0, 28.0), [0; 4], "content curve is not the padding curve: {overflow}");
        assert_eq!(pixel(&frame, 1.0, 30.0, 50.0), [255, 0, 0, 255]);
    }
}

#[test]
fn object_scale_down_can_shrink_and_invalid_position_keeps_prior_value() {
    for dpi in [1.0, 1.5, 2.0] {
        let (tree, layout) = fixture("scale-down", "center", "y\x1f2\x1fwidth\x1f4px\x1ey\x1f2\x1fheight\x1f4px", dpi);
        let painted = paint(&tree, &layout, &mut FontSystem::new());
        assert_eq!(painted.images[0].rect, [20.0 * dpi, 21.0 * dpi, 4.0 * dpi, 2.0 * dpi]);
    }
    let mut style = crabpad_runtime::vline::style::Style::default();
    assert!(style.apply("object-position", "right 4px bottom 6px"));
    let before = style.clone();
    for invalid in ["left right", "10", "NaNpx 0", "left 4px right 5px", "center 2px bottom", "calc(50% * 2) 0"] {
        assert!(!style.apply("object-position", invalid), "invalid position accepted: {invalid}");
        assert_eq!(style, before, "invalid position must not discard a valid declaration");
    }
}

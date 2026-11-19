use cosmic_text::{FontSystem, SwashCache};
use crabpad_runtime::render::{Renderer, Scene, SceneDraw};
use crabpad_runtime::vline::{Tree, VLayout, parse_ops, paint::{paint, to_line_spec, PaintOp}, sheet::ThemeKind};

fn render(tree: &Tree, layout: &VLayout, font: &mut FontSystem, decorations: bool) -> (u32, u32, Vec<u8>) {
    let painted = paint(tree, layout, font);
    let mut renderer = Renderer::new_offscreen(layout.viewport.0 as u32, layout.viewport.1 as u32);
    renderer.set_clear([1.0; 4]);
    let mut scene = Scene::new(font);
    scene.set_background(&painted.quads);
    scene.set_shadows(&painted.shadows);
    let lines: Vec<_> = painted.texts.iter().map(to_line_spec).collect();
    scene.set_lines(&renderer.queue, font, &mut SwashCache::new(), &mut renderer.atlas, &lines);
    renderer.upload(&mut scene);
    renderer.set_draw_order(painted.order.iter().filter_map(|op| match *op {
        PaintOp::Quad(i) => decorations.then_some(SceneDraw::Quad(i)), PaintOp::Shadow(i) => Some(SceneDraw::Shadow(i)),
        PaintOp::Text(i) => Some(SceneDraw::Text(i)), PaintOp::Image(i) => Some(SceneDraw::Image(i)),
        PaintOp::Clip(c) => Some(SceneDraw::Clip(c)), PaintOp::PushOpacity(a) => Some(SceneDraw::PushOpacity(a)),
        PaintOp::PopOpacity => Some(SceneDraw::PopOpacity), PaintOp::PushTransform(m) => Some(SceneDraw::PushTransform(m)),
        PaintOp::PopTransform => Some(SceneDraw::PopTransform), PaintOp::PushRoundedClip(c) => Some(SceneDraw::PushRoundedClip(c)),
        PaintOp::PopRoundedClip => Some(SceneDraw::PopRoundedClip),
    }).collect());
    renderer.ensure_offscreen();
    renderer.draw(renderer.offscreen_view());
    renderer.poll_wait();
    renderer.read_offscreen()
}

#[test]
fn decoration_gpu_is_clipped_composited_and_has_a_same_consumer_negative_control() {
    for dpi in [1.0, 1.5, 2.0] {
        let mut tree = Tree::new();
        tree.replay(&parse_ops(concat!(
            "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1e",
            "y\x1f2\x1fposition\x1fabsolute\x1ey\x1f2\x1fleft\x1f20px\x1ey\x1f2\x1ftop\x1f20px\x1e",
            "y\x1f2\x1fwidth\x1f50px\x1ey\x1f2\x1fheight\x1f70px\x1ey\x1f2\x1foverflow\x1fhidden\x1ey\x1f2\x1fopacity\x1f0.5\x1e",
            "c\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-\x1ey\x1f3\x1fdisplay\x1fblock\x1ey\x1f3\x1fmargin-left\x1f10px\x1e",
            "y\x1f3\x1fwidth\x1f160px\x1ey\x1f3\x1ffont-size\x1f20px\x1ey\x1f3\x1fline-height\x1f32px\x1e",
            "y\x1f3\x1fwhite-space\x1fpre\x1ey\x1f3\x1fcolor\x1ftransparent\x1e",
            "y\x1f3\x1ftext-decoration\x1funderline 4px solid red\x1ey\x1f3\x1ftext-underline-offset\x1f4px\x1es\x1f3\x1fABCDABCD",
        )));
        tree.resolve_native_styles_scaled(ThemeKind::Light, 220.0, 150.0, dpi);
        let mut font = FontSystem::new();
        let layout = VLayout::build_with_font(&tree, 220.0*dpi, 150.0*dpi, Some(&mut font)).unwrap();
        let painted = paint(&tree, &layout, &mut font);
        let underline = painted.quads.iter().find(|quad| quad.color == [1.0, 0.0, 0.0, 1.0]).unwrap();
        let (width, height, pixels) = render(&tree, &layout, &mut font, true);
        let y = (underline.rect[1] + underline.rect[3] * 0.5).floor() as usize;
        let inside = (y * width as usize + (40.0*dpi) as usize) * 4;
        let outside = (y * width as usize + (80.0*dpi) as usize) * 4;
        assert_eq!(pixels[inside], 255);
        assert!(pixels[inside+1].abs_diff(128) <= 1 && pixels[inside+2].abs_diff(128) <= 1,
            "underline is multiplied once by group alpha: dpi={dpi}, pixel={:?}, frame={width}x{height}", &pixels[inside..inside+4]);
        assert_eq!(&pixels[outside..outside+4], &[255; 4], "ancestor clip applies to decoration ink");
        let stripped = render(&tree, &layout, &mut font, false);
        assert_eq!(&stripped.2[inside..inside+4], &[255; 4], "dropping real decoration draw ops must fail the positive pixel oracle");
        assert_ne!(pixels, stripped.2, "same-consumer negative control is not inert");
        tree.replay(&parse_ops("y\x1f3\x1ftext-decoration\x1fnone"));
        tree.resolve_native_styles_scaled(ThemeKind::Light, 220.0, 150.0, dpi);
        let without = render(&tree, &layout, &mut font, true);
        assert_eq!(&without.2[inside..inside+4], &[255; 4], "removing the author declaration changes actual GPU output");
        if let Some(directory) = std::env::var_os("CRABPAD_TEXT_EVIDENCE") {
            let directory = std::path::PathBuf::from(directory);
            let allowed = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp").canonicalize().unwrap();
            let directory = directory.canonicalize().unwrap();
            assert!(directory.starts_with(allowed), "test evidence belongs under target/tmp");
            let file = std::fs::OpenOptions::new().write(true).create_new(true)
                .open(directory.join(format!("text-decoration-dpi-{dpi}.png"))).unwrap();
            let mut encoder = png::Encoder::new(file, width, height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.write_header().unwrap().write_image_data(&pixels).unwrap();
        }
    }
}

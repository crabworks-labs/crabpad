use crabpad_runtime::render::{Renderer, Scene, SceneDraw};
use crabpad_runtime::vline::{parse_ops, Tree, VLayout, paint::{paint, PaintOp}, sheet::ThemeKind};
use cosmic_text::FontSystem;

fn tree(markup: bool, extra: &str) -> Tree {
    let mut tree = Tree::new();
    tree.replay(&parse_ops(concat!(
        "c\x1f1\x1fROOT\x1e",
        "c\x1f2\x1fsvg\x1ei\x1f2\x1f1\x1f-\x1e",
        "y\x1f2\x1fposition\x1fabsolute\x1ey\x1f2\x1fleft\x1f0\x1ey\x1f2\x1ftop\x1f0\x1e",
        "p\x1f2\x1fwidth\x1f60\x1ep\x1f2\x1fheight\x1f40\x1ep\x1f2\x1fviewBox\x1f0 0 60 40"
    )));
    if markup {
        tree.replay(&parse_ops("p\x1f2\x1finnerHTML\x1f<g opacity=\"0.5\"><rect x=\"4\" y=\"4\" width=\"30\" height=\"24\" fill=\"red\"/><rect x=\"16\" y=\"4\" width=\"30\" height=\"24\" fill=\"blue\"/></g>"));
    } else {
        tree.replay(&parse_ops(concat!(
            "c\x1f3\x1fg\x1ei\x1f3\x1f2\x1f-\x1ep\x1f3\x1fopacity\x1f0.5\x1e",
            "c\x1f4\x1frect\x1ei\x1f4\x1f3\x1f-\x1ep\x1f4\x1fx\x1f4\x1ep\x1f4\x1fy\x1f4\x1ep\x1f4\x1fwidth\x1f30\x1ep\x1f4\x1fheight\x1f24\x1ep\x1f4\x1ffill\x1fred\x1e",
            "c\x1f5\x1frect\x1ei\x1f5\x1f3\x1f-\x1ep\x1f5\x1fx\x1f16\x1ep\x1f5\x1fy\x1f4\x1ep\x1f5\x1fwidth\x1f30\x1ep\x1f5\x1fheight\x1f24\x1ep\x1f5\x1ffill\x1fblue"
        )));
    }
    tree.replay(&parse_ops(extra));
    tree
}

fn render(mut tree: Tree, dpi: f32) -> (u32, u32, Vec<u8>) {
    let mut font = FontSystem::new();
    tree.resolve_native_styles_scaled(ThemeKind::Light, 80.0, 60.0, dpi);
    let layout = VLayout::build_with_font(&tree, 80.0 * dpi, 60.0 * dpi, Some(&mut font)).unwrap();
    let painted = paint(&tree, &layout, &mut font);
    let mut depth = 0usize;
    for op in &painted.order {
        match op {
            PaintOp::PushOpacity(_) => depth += 1,
            PaintOp::PopOpacity => depth = depth.checked_sub(1).expect("SVG cannot close a caller's group"),
            PaintOp::Quad(index) => assert!(*index < painted.quads.len()),
            _ => {},
        }
    }
    assert_eq!(depth, 0, "SVG must close groups even when parsing stops early");
    assert!(painted.images.is_empty() && painted.texts.is_empty());
    let mut renderer = Renderer::new_offscreen((80.0 * dpi) as u32, (60.0 * dpi) as u32);
    renderer.set_clear([0.0; 4]);
    let mut scene = Scene::new(&mut font);
    scene.set_background(&painted.quads);
    scene.set_shadows(&painted.shadows);
    renderer.upload(&mut scene);
    renderer.set_draw_order(painted.order.iter().map(|op| match *op {
        PaintOp::Quad(i) => SceneDraw::Quad(i),
        PaintOp::Shadow(i) => SceneDraw::Shadow(i),
        PaintOp::PushOpacity(alpha) => SceneDraw::PushOpacity(alpha),
        PaintOp::PopOpacity => SceneDraw::PopOpacity,
        PaintOp::Clip(clip) => SceneDraw::Clip(clip),
        PaintOp::PushTransform(matrix) => SceneDraw::PushTransform(matrix), PaintOp::PopTransform => SceneDraw::PopTransform,
        PaintOp::PushRoundedClip(clip) => SceneDraw::PushRoundedClip(clip), PaintOp::PopRoundedClip => SceneDraw::PopRoundedClip,
        _ => unreachable!("SVG fixture has no text or image"),
    }).collect());
    renderer.ensure_offscreen();
    renderer.draw(renderer.offscreen_view());
    renderer.poll_wait();
    renderer.read_offscreen()
}

fn check_group(markup: bool) {
    let mut failures = Vec::new();
    for dpi in [1.0, 1.5, 2.0] {
        let (width, height, pixels) = render(tree(markup, ""), dpi);
        for (name, x, y, expected) in [
            ("red-only", 8.0, 12.0, [128, 0, 0, 128]),
            ("overlap opaque blue", 24.0, 12.0, [0, 0, 128, 128]),
            ("blue-only", 42.0, 12.0, [0, 0, 128, 128]),
            ("outside", 50.0, 12.0, [0, 0, 0, 0]),
        ] {
            let offset = (((y * dpi) as u32 * width + (x * dpi) as u32) * 4) as usize;
            let actual = &pixels[offset..offset + 4];
            let ok = actual.iter().zip(expected).all(|(&a, b)| a.abs_diff(b) <= 1);
            println!("svg-group {} {name} markup={markup} dpi={dpi} actual={actual:?} expected={expected:?} frame={width}x{height}", if ok { "PASS" } else { "FAIL" });
            if !ok { failures.push((name, dpi, actual.to_vec())); }
        }
    }
    assert!(failures.is_empty(), "SVG internal group failures: {failures:?}");
}

#[test]
fn svg_dom_group_opacity_composes_overlapping_shapes_once() { check_group(false); }

#[test]
fn svg_markup_group_opacity_composes_overlapping_shapes_once() { check_group(true); }

fn expect_pixel(frame: &(u32, u32, Vec<u8>), dpi: f32, point: (f32, f32), expected: [u8; 4], label: &str) {
    let offset = (((point.1 * dpi) as u32 * frame.0 + (point.0 * dpi) as u32) * 4) as usize;
    let actual = &frame.2[offset..offset + 4];
    assert!(actual.iter().zip(expected).all(|(&a, b)| a.abs_diff(b) <= 1),
        "{label} dpi={dpi} point={point:?} actual={actual:?} expected={expected:?} frame={}x{}", frame.0, frame.1);
}

#[test]
fn svg_groups_keep_root_alpha_clipping_and_zero_subtrees() {
    for markup in [false, true] {
        for dpi in [1.0, 1.5, 2.0] {
            let extra = "y\x1f1\x1fopacity\x1f0.5\x1ey\x1f2\x1fopacity\x1f0.5\x1ey\x1f1\x1fwidth\x1f28px\x1ey\x1f1\x1fheight\x1f40px\x1ey\x1f1\x1foverflow\x1fhidden";
            let frame = render(tree(markup, extra), dpi);
            expect_pixel(&frame, dpi, (24.0, 12.0), [0, 0, 32, 32], "HTML/root/internal alpha exactly once");
            expect_pixel(&frame, dpi, (42.0, 12.0), [0; 4], "ancestor clips SVG group");
            let mut empty = tree(markup, "");
            if markup {
                empty.replay(&parse_ops("p\x1f2\x1finnerHTML\x1f<g opacity=\"0\"><rect width=\"60\" height=\"40\" fill=\"red\"/></g>"));
            } else { empty.replay(&parse_ops("p\x1f3\x1fopacity\x1f0")); }
            assert!(render(empty, dpi).2.iter().all(|&value| value == 0), "opacity0 subtree must be empty markup={markup}");
        }
    }
}

#[test]
fn svg_nested_group_opacity_does_not_leak_to_siblings() {
    for markup in [false, true] {
        for dpi in [1.0, 1.5, 2.0] {
            let mut t = tree(markup, "");
            if markup {
                t.replay(&parse_ops(concat!(
                    "p\x1f2\x1finnerHTML\x1f<g opacity=\"0.5\"><rect x=\"4\" y=\"4\" width=\"30\" height=\"24\" fill=\"red\"/>",
                    "<g opacity=\"0.5\"><rect x=\"16\" y=\"4\" width=\"30\" height=\"24\" fill=\"blue\"/></g></g>",
                    "<rect x=\"50\" y=\"4\" width=\"8\" height=\"24\" fill=\"#00ff00\"/>"
                )));
            } else {
                t.replay(&parse_ops(concat!(
                    "c\x1f6\x1fg\x1ei\x1f6\x1f3\x1f-\x1ep\x1f6\x1fopacity\x1f0.5\x1er\x1f5\x1ei\x1f5\x1f6\x1f-\x1e",
                    "c\x1f7\x1frect\x1ei\x1f7\x1f2\x1f-\x1ep\x1f7\x1fx\x1f50\x1ep\x1f7\x1fy\x1f4\x1ep\x1f7\x1fwidth\x1f8\x1ep\x1f7\x1fheight\x1f24\x1ep\x1f7\x1ffill\x1f#00ff00"
                )));
            }
            if !markup {
                assert!(!t.get(3).unwrap().children.contains(&5), "node move must detach from its old parent");
                assert_eq!(t.get(5).unwrap().parent, Some(6));
            }
            let frame = render(t, dpi);
            expect_pixel(&frame, dpi, (24.0, 12.0), [64, 0, 64, 128], "nested blend inside parent");
            expect_pixel(&frame, dpi, (42.0, 12.0), [0, 0, 64, 64], "nested blue outside red");
            expect_pixel(&frame, dpi, (54.0, 12.0), [0, 255, 0, 255], "following sibling remains opaque");
        }
    }
}

#[test]
fn svg_shape_opacity_wraps_fill_and_stroke_together() {
    for markup in [false, true] {
        for dpi in [1.0, 1.5, 2.0] {
            let mut t = tree(markup, "");
            if markup {
                t.replay(&parse_ops("p\x1f2\x1finnerHTML\x1f<rect x=\"4\" y=\"4\" width=\"30\" height=\"24\" fill=\"red\" stroke=\"blue\" stroke-width=\"8\" opacity=\"0.5\"/>"));
            } else {
                t.replay(&parse_ops("r\x1f5\x1ep\x1f3\x1fopacity\x1f1\x1ep\x1f4\x1fopacity\x1f0.5\x1ep\x1f4\x1fstroke\x1fblue\x1ep\x1f4\x1fstroke-width\x1f8"));
            }
            let frame = render(t, dpi);
            expect_pixel(&frame, dpi, (6.0, 12.0), [0, 0, 128, 128], "opaque stroke covers fill before shape opacity");
            expect_pixel(&frame, dpi, (16.0, 12.0), [128, 0, 0, 128], "shape fill center");
        }
    }
}

#[test]
fn svg_markup_stopping_at_limits_or_missing_close_keeps_groups_balanced() {
    let rect = "<rect x=\"4\" y=\"4\" width=\"30\" height=\"24\" fill=\"red\"/>";
    for markup in [
        format!("<g opacity=\"0.5\">{rect}"),
        format!("<g opacity=\"0.5\">{rect}</wrong>"),
        format!("<g opacity=\"0.5\">{rect}{}", "<g>".repeat(140)),
        format!("{}{}{}", "<g opacity=\"0.5\">".repeat(12), rect, "</g>".repeat(12)),
    ] {
        let mut t = tree(true, "");
        t.replay(&parse_ops(&format!("p\x1f2\x1finnerHTML\x1f{markup}")));
        let _ = render(t, 1.0);
    }
}

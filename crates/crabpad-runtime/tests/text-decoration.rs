use cosmic_text::FontSystem;
use crabpad_runtime::vline::{Tree, VLayout, parse_ops, sheet::ThemeKind, paint::paint};

#[test]
fn text_decorations_use_shaped_run_width_and_do_not_change_layout() {
    for dpi in [1.0,1.5,2.0] {
        let mut tree = Tree::new();
        tree.replay(&parse_ops(concat!(
            "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1e",
            "y\x1f2\x1fdisplay\x1fblock\x1ey\x1f2\x1fwidth\x1f160px\x1ey\x1f2\x1ffont-size\x1f20px\x1ey\x1f2\x1fline-height\x1f28px\x1e",
            "y\x1f2\x1fcolor\x1f#000000\x1ey\x1f2\x1ftext-decoration\x1funderline line-through overline 2px solid #ff0000\x1e",
            "y\x1f2\x1ftext-underline-offset\x1f3px\x1es\x1f2\x1fABCD",
        )));
        tree.resolve_native_styles_scaled(ThemeKind::Light,400.0,300.0,dpi);
        let mut font=FontSystem::new();
        let layout=VLayout::build_with_font(&tree,400.0*dpi,300.0*dpi,Some(&mut font)).unwrap();
        let rect=layout.rects[&2];
        let painted=paint(&tree,&layout,&mut font);
        let lines:Vec<_>=painted.quads.iter().filter(|quad|quad.color==[1.0,0.0,0.0,1.0]&&quad.rect[3]<=4.0).collect();
        assert_eq!(lines.len(),3,"three declared decorations are drawn at dpi={dpi}");
        assert!(lines.iter().all(|quad|(quad.rect[3]-2.0*dpi).abs()<0.001));
        let glyphs=&painted.texts[0].shaped.as_ref().unwrap().glyphs;
        let width=glyphs.iter().map(|glyph|glyph.x+glyph.w).fold(0.0,f32::max);
        assert!(lines.iter().all(|quad|(quad.rect[2]-width).abs()<0.01),"decoration width follows shaping, not the block width");
        assert!(lines.iter().all(|quad|quad.rect[0]>=rect.x&&quad.rect[0]+quad.rect[2]<=rect.x+rect.w));
        tree.replay(&parse_ops("y\x1f2\x1ftext-decoration\x1fnone"));
        tree.resolve_native_styles_scaled(ThemeKind::Light,400.0,300.0,dpi);
        let none=VLayout::build_with_font(&tree,400.0*dpi,300.0*dpi,Some(&mut font)).unwrap();
        assert_eq!(none.rects[&2],rect,"text decoration reserves no layout space");
        assert!(!paint(&tree,&none,&mut font).quads.iter().any(|quad|quad.color==[1.0,0.0,0.0,1.0]));
    }
}

#[test]
fn decoration_longhands_support_currentcolor_lengths_and_reject_invalid_values_atomically() {
    use crabpad_runtime::vline::Style;
    let mut style = Style::default();
    assert!(style.apply("text-decoration", "underline double 0.1em currentColor"));
    assert!(style.apply("text-decoration-line", "overline line-through"));
    assert!(style.apply("text-decoration-color", "#008800"));
    assert!(style.apply("text-decoration-thickness", "15%"));
    assert!(style.apply("text-underline-offset", "-0.2em"));
    for (property, value) in [
        ("text-decoration", "underline none"),
        ("text-decoration", "underline underline"),
        ("text-decoration", "underline 2px 3px"),
        ("text-decoration", "underline solid dotted"),
        ("text-decoration-line", "blink"),
        ("text-decoration-style", "unknown"),
        ("text-decoration-thickness", "-2px"),
        ("text-decoration-thickness", "NaNpx"),
        ("text-underline-offset", "infinitepx"),
        ("text-decoration-color", "not-a-color"),
    ] {
        let before = style.clone();
        assert!(!style.apply(property, value), "invalid decoration must be rejected: {property}:{value}");
        assert_eq!(style, before, "invalid decoration cannot erase valid declarations");
    }
}

#[test]
fn ancestor_line_keeps_its_color_and_offset_while_descendant_adds_an_independent_line() {
    for dpi in [1.0, 1.5, 2.0] {
        let mut tree = Tree::new();
        tree.replay(&parse_ops(concat!(
            "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1e",
            "y\x1f2\x1fcolor\x1f#008800\x1ey\x1f2\x1ffont-size\x1f20px\x1ey\x1f2\x1ftext-decoration\x1funderline 2px\x1ey\x1f2\x1ftext-underline-offset\x1f3px\x1e",
            "c\x1f3\x1fspan\x1ei\x1f3\x1f2\x1f-\x1ey\x1f3\x1fdisplay\x1fblock\x1ey\x1f3\x1fcolor\x1f#ff0000\x1e",
            "y\x1f3\x1ftext-decoration\x1fline-through 1px\x1es\x1f3\x1fABCD",
        )));
        tree.resolve_native_styles_scaled(ThemeKind::Light, 400.0, 300.0, dpi);
        let mut font = FontSystem::new();
        let layout = VLayout::build_with_font(&tree, 400.0 * dpi, 300.0 * dpi, Some(&mut font)).unwrap();
        let painted = paint(&tree, &layout, &mut font);
        let underline = painted.quads.iter().find(|quad| quad.color == [0.0, 136.0/255.0, 0.0, 1.0]).expect("ancestor keeps green currentColor");
        let strike = painted.quads.iter().find(|quad| quad.color == [1.0, 0.0, 0.0, 1.0]).expect("child uses its own red currentColor");
        assert!((underline.rect[3] - 2.0 * dpi).abs() < 0.001);
        assert!((strike.rect[3] - dpi).abs() < 0.001);
        let draw = painted.texts.iter().find(|draw| draw.text == "ABCD").unwrap();
        let baseline = draw.origin[1] + draw.shaped.as_ref().unwrap().baseline;
        assert!((underline.rect[1] - (baseline + 3.0 * dpi)).abs() < 0.01,
            "explicit underline offset scales once and propagates with the line");
        assert!(strike.rect[1] < baseline, "line-through stays above the baseline");
    }
}

#[test]
fn decoration_patterns_draw_distinct_bounded_geometry_and_scale_with_the_text() {
    for dpi in [1.0, 1.5, 2.0] {
        for (style, minimum) in [("solid", 1), ("double", 2), ("dotted", 4), ("dashed", 3), ("wavy", 8)] {
            let mut tree = Tree::new();
            tree.replay(&parse_ops(&format!(concat!(
                "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1e",
                "y\x1f2\x1fdisplay\x1fblock\x1ey\x1f2\x1fwidth\x1f160px\x1ey\x1f2\x1ffont-size\x1f20px\x1ey\x1f2\x1fline-height\x1f32px\x1e",
                "y\x1f2\x1ftext-decoration\x1funderline 2px {} #ff0000\x1es\x1f2\x1fABCD"), style)));
            tree.resolve_native_styles_scaled(ThemeKind::Light, 400.0, 300.0, dpi);
            let mut font = FontSystem::new();
            let layout = VLayout::build_with_font(&tree, 400.0*dpi, 300.0*dpi, Some(&mut font)).unwrap();
            let painted = paint(&tree, &layout, &mut font);
            let lines: Vec<_> = painted.quads.iter().filter(|quad| quad.color == [1.0, 0.0, 0.0, 1.0]).collect();
            assert!(lines.len() >= minimum && lines.len() <= 4096, "{style} has real, bounded pattern geometry: dpi={dpi}, quads={}", lines.len());
            assert!(lines.iter().all(|quad| quad.rect.iter().all(|value| value.is_finite()) && quad.rect[2] > 0.0 && quad.rect[3] > 0.0));
            if style == "double" {
                assert_eq!(lines.len(), 2);
                assert!(lines[1].rect[1] >= lines[0].rect[1] + lines[0].rect[3] + dpi, "double has a visible gap");
            }
            if style == "dotted" { assert!(lines.iter().all(|quad| quad.uv[0] == -1.0 && quad.uv[1] > 0.0), "dots are round, not dashed rectangles"); }
            if style == "wavy" {
                let min = lines.iter().map(|quad| quad.rect[1]).fold(f32::INFINITY, f32::min);
                let max = lines.iter().map(|quad| quad.rect[1]).fold(f32::NEG_INFINITY, f32::max);
                assert!(max - min > dpi, "wavy must not become a straight underline");
            }
        }
    }
}

#[test]
fn input_decorates_its_shaped_value_without_borrowing_ancestor_decoration() {
    for dpi in [1.0, 1.5, 2.0] {
        let mut tree = Tree::new();
        tree.replay(&parse_ops(concat!(
            "c\x1f1\x1fROOT\x1ey\x1f1\x1ftext-decoration\x1funderline 2px #008800\x1e",
            "c\x1f2\x1finput\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fwidth\x1f160px\x1ey\x1f2\x1fheight\x1f40px\x1e",
            "y\x1f2\x1ffont-size\x1f20px\x1ey\x1f2\x1fletter-spacing\x1f3px\x1ey\x1f2\x1ftext-decoration\x1fline-through 2px #ff0000\x1e",
            "p\x1f2\x1f__inputValue\x1fABCD",
        )));
        tree.resolve_native_styles_scaled(ThemeKind::Light, 400.0, 300.0, dpi);
        let mut font = FontSystem::new();
        let layout = VLayout::build_with_font(&tree, 400.0*dpi, 300.0*dpi, Some(&mut font)).unwrap();
        let painted = paint(&tree, &layout, &mut font);
        let strike = painted.quads.iter().find(|quad| quad.color == [1.0, 0.0, 0.0, 1.0])
            .expect("input's own decoration is painted");
        let draw = &painted.texts[0];
        let run = draw.shaped.as_ref().unwrap();
        let width = run.glyphs.iter().map(|glyph| glyph.x + glyph.w).fold(0.0, f32::max);
        assert!((strike.rect[0] - draw.origin[0]).abs() < 0.001);
        assert!((strike.rect[2] - width).abs() < 0.001, "input decoration uses its tracked shape");
        assert!((strike.rect[3] - 2.0*dpi).abs() < 0.001);
        assert!(!painted.quads.iter().any(|quad| quad.color == [0.0, 136.0/255.0, 0.0, 1.0]),
            "a replaced control does not borrow ancestor decoration");
    }
}

#[test]
fn inherited_em_decoration_lengths_are_computed_once_before_descendant_font_changes() {
    use crabpad_runtime::vline::style::DecorationLength;
    for dpi in [1.0, 1.5, 2.0] {
        let mut tree = Tree::new();
        tree.replay(&parse_ops(concat!(
            "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1e",
            "y\x1f2\x1ffont-size\x1f20px\x1ey\x1f2\x1ftext-decoration\x1funderline 0.1em #008800\x1ey\x1f2\x1ftext-underline-offset\x1f0.2em\x1e",
            "c\x1f3\x1fspan\x1ei\x1f3\x1f2\x1f-\x1ey\x1f3\x1fdisplay\x1fblock\x1ey\x1f3\x1ffont-size\x1f40px\x1e",
            "y\x1f3\x1ftext-decoration\x1fline-through #ff0000\x1ey\x1f3\x1ftext-decoration-thickness\x1finherit\x1es\x1f3\x1fABCD",
        )));
        tree.resolve_native_styles_scaled(ThemeKind::Light, 400.0, 300.0, dpi);
        assert_eq!(tree.get(3).unwrap().style.underline_offset, Some(DecorationLength::Px(4.0*dpi)),
            "inherited em offset must not be recomputed against the larger child font");
        assert_eq!(tree.get(3).unwrap().style.text_decoration.thickness, DecorationLength::Px(2.0*dpi),
            "explicit inherit takes the computed parent thickness");
        let mut font = FontSystem::new();
        let layout = VLayout::build_with_font(&tree, 400.0*dpi, 300.0*dpi, Some(&mut font)).unwrap();
        let painted = paint(&tree, &layout, &mut font);
        assert!(painted.quads.iter().filter(|quad| quad.color[0] == 1.0).all(|quad| (quad.rect[3]-2.0*dpi).abs() < 0.001));
    }
}

#[test]
fn decoration_gpu_follows_group_opacity_ancestor_clip_and_shared_transform() {
    use cosmic_text::SwashCache;
    use crabpad_runtime::render::{Renderer, Scene, SceneDraw};
    use crabpad_runtime::vline::paint::{PaintOp, to_line_spec};
    for dpi in [1.0, 1.5, 2.0] {
        let mut tree = Tree::new();
        tree.replay(&parse_ops(concat!(
            "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1e",
            "y\x1f2\x1fposition\x1fabsolute\x1ey\x1f2\x1fleft\x1f20px\x1ey\x1f2\x1ftop\x1f20px\x1ey\x1f2\x1fwidth\x1f48px\x1ey\x1f2\x1fheight\x1f60px\x1ey\x1f2\x1foverflow\x1fhidden\x1ey\x1f2\x1fopacity\x1f0.5\x1e",
            "c\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-\x1ey\x1f3\x1fdisplay\x1fblock\x1ey\x1f3\x1fwidth\x1f120px\x1ey\x1f3\x1fheight\x1f48px\x1e",
            "y\x1f3\x1ffont-size\x1f20px\x1ey\x1f3\x1fline-height\x1f28px\x1ey\x1f3\x1fwhite-space\x1fnowrap\x1ey\x1f3\x1fcolor\x1f#000000\x1e",
            "y\x1f3\x1ftransform\x1fscale(1.2)\x1ey\x1f3\x1ftransform-origin\x1f0 0\x1ey\x1f3\x1ftext-decoration\x1funderline 2px solid #ff0000\x1ey\x1f3\x1ftext-underline-offset\x1f3px\x1es\x1f3\x1fABCD",
        )));
        tree.resolve_native_styles_scaled(ThemeKind::Light, 200.0, 140.0, dpi);
        let mut font = FontSystem::new();
        let layout = VLayout::build_with_font(&tree, 200.0*dpi, 140.0*dpi, Some(&mut font)).unwrap();
        let painted = paint(&tree, &layout, &mut font);
        let line = painted.quads.iter().find(|quad| quad.color == [1.0, 0.0, 0.0, 1.0]).unwrap();
        let transform = layout.transform(3);
        let sample = transform.point([line.rect[0]+5.0*dpi, line.rect[1]+line.rect[3]*0.5]);
        let parent = layout.rects[&2];
        assert!(parent.contains(sample[0], sample[1]), "sample stays inside ancestor clip");
        let mut renderer = Renderer::new_offscreen((200.0*dpi) as u32, (140.0*dpi) as u32);
        renderer.set_clear([1.0; 4]);
        let mut scene = Scene::new(&mut font);
        let mut swash = SwashCache::new();
        scene.set_background(&painted.quads);
        let lines: Vec<_> = painted.texts.iter().map(to_line_spec).collect();
        scene.set_lines(&renderer.queue, &mut font, &mut swash, &mut renderer.atlas, &lines);
        renderer.upload(&mut scene);
        renderer.set_draw_order(painted.order.iter().filter_map(|op| match *op {
            PaintOp::Quad(index) => Some(SceneDraw::Quad(index)), PaintOp::Text(index) => Some(SceneDraw::Text(index)),
            PaintOp::PushOpacity(alpha) => Some(SceneDraw::PushOpacity(alpha)), PaintOp::PopOpacity => Some(SceneDraw::PopOpacity),
            PaintOp::Clip(clip) => Some(SceneDraw::Clip(clip)), PaintOp::PushTransform(matrix) => Some(SceneDraw::PushTransform(matrix)),
            PaintOp::PopTransform => Some(SceneDraw::PopTransform), PaintOp::PushRoundedClip(clip) => Some(SceneDraw::PushRoundedClip(clip)),
            PaintOp::PopRoundedClip => Some(SceneDraw::PopRoundedClip), _ => None,
        }).collect());
        renderer.ensure_offscreen();
        renderer.draw(renderer.offscreen_view());
        renderer.poll_wait();
        let (width, _, pixels) = renderer.read_offscreen();
        let offset = ((sample[1].floor() as u32*width+sample[0].floor() as u32)*4) as usize;
        let pixel = &pixels[offset..offset+4];
        assert!(pixel[0] >= 253 && pixel[1].abs_diff(128) <= 2 && pixel[2].abs_diff(128) <= 2,
            "decoration shares transform and one group-opacity composition: dpi={dpi} sample={sample:?} pixel={pixel:?}");
        for (index, pixel) in pixels.chunks_exact(4).enumerate() {
            let x = (index % width as usize) as f32+0.5;
            let y = (index / width as usize) as f32+0.5;
            if !parent.contains(x, y) { assert_eq!(pixel, [255,255,255,255], "decorated ink escaped ancestor: dpi={dpi} x={x} y={y}"); }
        }
    }
}

#[test]
fn ancestor_decoration_propagates_to_text_descendants_even_when_child_declares_none() {
    let mut tree=Tree::new();
    tree.replay(&parse_ops(concat!(
        "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1ftext-decoration\x1funderline\x1e",
        "c\x1f3\x1fspan\x1ei\x1f3\x1f2\x1f-\x1ey\x1f3\x1fdisplay\x1fblock\x1ey\x1f3\x1ftext-decoration\x1fnone\x1ey\x1f3\x1fcolor\x1f#ff0000\x1es\x1f3\x1fChild",
    )));
    tree.resolve_native_styles_scaled(ThemeKind::Light,400.0,300.0,1.0);
    let mut font=FontSystem::new();
    let layout=VLayout::build_with_font(&tree,400.0,300.0,Some(&mut font)).unwrap();
    let painted=paint(&tree,&layout,&mut font);
    assert!(painted.quads.iter().any(|quad|quad.rect[3]<=3.0&&quad.rect[2]>10.0),"ancestor underline is propagated, not erased by child none");
}

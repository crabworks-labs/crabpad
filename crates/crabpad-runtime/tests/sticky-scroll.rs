use crabpad_runtime::vline::{Tree, VLayout, parse_ops, sheet::ThemeKind};
use std::collections::HashMap;

fn fixture(dpi: f32, inset: &str) -> (Tree, VLayout) {
    let mut tree = Tree::new();
    tree.replay(&parse_ops(concat!(
        "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1e",
        "y\x1f2\x1fposition\x1fabsolute\x1ey\x1f2\x1fleft\x1f20px\x1ey\x1f2\x1ftop\x1f20px\x1e",
        "y\x1f2\x1fwidth\x1f200px\x1ey\x1f2\x1fheight\x1f100px\x1ey\x1f2\x1foverflow-y\x1fauto\x1e",
        "c\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-\x1ey\x1f3\x1fdisplay\x1fblock\x1ey\x1f3\x1fheight\x1f220px\x1e",
        "c\x1f4\x1fdiv\x1ei\x1f4\x1f3\x1f-\x1ey\x1f4\x1fheight\x1f20px\x1e",
        "c\x1f5\x1fbutton\x1ei\x1f5\x1f3\x1f-\x1ey\x1f5\x1fdisplay\x1fblock\x1ey\x1f5\x1fposition\x1fsticky\x1e",
        "y\x1f5\x1fwidth\x1f100px\x1ey\x1f5\x1fheight\x1f30px\x1ey\x1f5\x1fbackground\x1f#ff0000\x1ep\x1f5\x1fonClick\x1f1\x1e",
        "c\x1f6\x1fbutton\x1ei\x1f6\x1f5\x1f-\x1ey\x1f6\x1fwidth\x1f10px\x1ey\x1f6\x1fheight\x1f10px\x1ep\x1f6\x1fonClick\x1f1",
    )));
    tree.replay(&parse_ops(&format!("y\x1f5\x1ftop\x1f{inset}")));
    tree.resolve_native_styles_scaled(ThemeKind::Light, 400.0, 300.0, dpi);
    let layout = VLayout::build(&tree, 400.0*dpi, 300.0*dpi).unwrap();
    (tree, layout)
}

#[test]
fn sticky_top_remains_in_flow_then_tracks_the_scrollport_and_stops_at_its_parent_end() {
    for dpi in [1.0, 1.5, 2.0] {
        let (tree, original) = fixture(dpi, "5px");
        assert_eq!(original.rects[&5].y, 40.0*dpi, "sticky inset is not a relative flow displacement");
        for (scroll, expected) in [(0.0, 40.0), (10.0, 30.0), (40.0, 25.0), (140.0, 25.0)] {
            let mut layout = original.clone();
            let mut offsets = HashMap::from([(2, scroll*dpi)]);
            layout.apply_scroll(&tree, &mut offsets);
            assert_eq!(layout.rects[&5].y, expected*dpi, "sticky dpi={dpi} scroll={scroll}");
            assert_eq!(layout.rects[&6].y, layout.rects[&5].y, "sticky descendants follow the presented box");
            assert_eq!(layout.visual_rect(5), layout.rects.get(&5).copied());
        }
    }
}

#[test]
fn sticky_stops_at_the_containing_parent_end_even_when_the_scrollport_continues() {
    for dpi in [1.0, 1.5, 2.0] {
        let (mut tree, _) = fixture(dpi, "5px");
        tree.replay(&parse_ops("c\x1f7\x1fdiv\x1ei\x1f7\x1f2\x1f-\x1ey\x1f7\x1fheight\x1f200px"));
        tree.resolve_native_styles_scaled(ThemeKind::Light, 400.0, 300.0, dpi);
        let mut layout = VLayout::build(&tree, 400.0*dpi, 300.0*dpi).unwrap();
        let mut offsets = HashMap::from([(2, 210.0*dpi)]);
        layout.apply_scroll(&tree, &mut offsets);
        assert_eq!(offsets[&2], 210.0*dpi, "footer provides real scroll range");
        assert_eq!(layout.rects[&5].y, 0.0, "parent bottom, not the view top, is the limiting edge");
        assert_eq!(layout.rects[&5].y + layout.rects[&5].h,
            layout.content_rect(3).unwrap().y + layout.content_rect(3).unwrap().h);
    }
}

#[test]
fn sticky_bottom_only_and_auto_insets_keep_their_distinct_flow_contracts() {
    for dpi in [1.0, 1.5, 2.0] {
        let (mut tree, _) = fixture(dpi, "auto");
        tree.replay(&parse_ops("y\x1f4\x1fheight\x1f120px\x1ey\x1f5\x1fbottom\x1f5px"));
        tree.resolve_native_styles_scaled(ThemeKind::Light, 400.0, 300.0, dpi);
        let original = VLayout::build(&tree, 400.0*dpi, 300.0*dpi).unwrap();
        assert_eq!(original.rects[&5].y, 85.0*dpi, "bottom sticky can constrain the initial frame");
        let mut layout = original.clone();
        layout.apply_scroll(&tree, &mut HashMap::from([(2, 80.0*dpi)]));
        assert_eq!(layout.rects[&5].y, 60.0*dpi, "reapply from normal flow, not the prior sticky displacement");
        tree.replay(&parse_ops("y\x1f5\x1fbottom\x1fauto"));
        tree.resolve_native_styles_scaled(ThemeKind::Light, 400.0, 300.0, dpi);
        let mut layout = VLayout::build(&tree, 400.0*dpi, 300.0*dpi).unwrap();
        layout.apply_scroll(&tree, &mut HashMap::from([(2, 80.0*dpi)]));
        assert_eq!(layout.rects[&5].y, 60.0*dpi, "all-auto sticky behaves as a normal-flow box");
    }
}

#[test]
fn sticky_horizontal_uses_the_same_axis_contract_and_does_not_change_scroll_extent() {
    for dpi in [1.0, 1.5, 2.0] {
        let (mut tree, _) = fixture(dpi, "auto");
        tree.replay(&parse_ops(concat!(
            "y\x1f2\x1fwidth\x1f100px\x1ey\x1f2\x1foverflow-x\x1fauto\x1e",
            "y\x1f3\x1fwidth\x1f300px\x1ey\x1f5\x1fwidth\x1f30px\x1ey\x1f5\x1fleft\x1f5px",
        )));
        tree.resolve_native_styles_scaled(ThemeKind::Light, 400.0, 300.0, dpi);
        let mut layout = VLayout::build(&tree, 400.0*dpi, 300.0*dpi).unwrap();
        let ranges = layout.apply_scroll_x(&tree, &mut HashMap::from([(2, 70.0*dpi)]));
        assert_eq!(layout.rects[&5].x, 25.0*dpi);
        assert_eq!(layout.rects[&6].x, 25.0*dpi);
        assert_eq!(ranges[&2].content_h, 300.0*dpi, "sticky displacement does not become extra scroll content");
    }
}

#[test]
fn sticky_nested_scrollports_and_affine_boxes_share_paint_hit_and_css_geometry() {
    use crabpad_runtime::vline::paint::{paint, PaintOp};
    for dpi in [1.0, 1.5, 2.0] {
        let (mut tree, _) = fixture(dpi, "calc(10% - 2px)");
        tree.replay(&parse_ops(concat!(
            "y\x1f5\x1ftransform\x1fscale(1.2)\x1ey\x1f5\x1ftransform-origin\x1f0 0\x1e",
            "c\x1f7\x1fdiv\x1ei\x1f7\x1f3\x1f-\x1ey\x1f7\x1fwidth\x1f120px\x1ey\x1f7\x1fheight\x1f60px\x1ey\x1f7\x1foverflow-y\x1fauto\x1e",
            "c\x1f8\x1fdiv\x1ei\x1f8\x1f7\x1f-\x1ey\x1f8\x1fdisplay\x1fblock\x1ey\x1f8\x1fheight\x1f160px\x1e",
            "c\x1f9\x1fbutton\x1ei\x1f9\x1f8\x1f-\x1ey\x1f9\x1fwidth\x1f50px\x1ey\x1f9\x1fheight\x1f20px\x1ey\x1f9\x1fposition\x1fsticky\x1ey\x1f9\x1ftop\x1f4px\x1ep\x1f9\x1fonClick\x1f1",
        )));
        tree.resolve_native_styles_scaled(ThemeKind::Light, 400.0, 300.0, dpi);
        let mut font = cosmic_text::FontSystem::new();
        let mut layout = VLayout::build_with_font(&tree, 400.0*dpi, 300.0*dpi, Some(&mut font)).unwrap();
        let mut offsets = HashMap::from([(2, 40.0*dpi), (7, 30.0*dpi)]);
        layout.apply_scroll(&tree, &mut offsets);
        assert_eq!(layout.rects[&5].y, 28.0*dpi, "calc inset uses the 100px outer scrollport");
        assert_eq!(layout.rects[&9].y, layout.content_rect(7).unwrap().y+4.0*dpi,
            "nested sticky binds to the nearest 60px scrollport");
        let rect = layout.rects[&5];
        let point = layout.transform(5).point([rect.x+60.0*dpi, rect.y+15.0*dpi]);
        assert_eq!(layout.hit_test_deep(&tree, point[0], point[1]), Some(5));
        let visual = layout.visual_rect(5).unwrap();
        let feedback: serde_json::Value = serde_json::from_str(&layout.rects_json_at(400.0*dpi, 300.0*dpi, dpi)).unwrap();
        assert!((feedback["rects"]["5"][1].as_f64().unwrap() - (visual.y/dpi) as f64).abs() < 0.01);
        let painted = paint(&tree, &layout, &mut font);
        assert!(painted.quads.iter().any(|quad| quad.color == [1.0,0.0,0.0,1.0] && quad.rect[1] == rect.y));
        assert!(painted.order.iter().any(|op| matches!(op, PaintOp::PushTransform(_))), "paint consumes the sticky box's same affine snapshot");
    }
}

#[test]
fn sticky_gpu_tracks_scroll_without_clipping_or_changing_the_normal_flow_neighbors() {
    use crabpad_runtime::render::{Renderer, Scene, SceneDraw};
    use crabpad_runtime::vline::paint::{paint, PaintOp};
    for dpi in [1.0, 1.5, 2.0] {
        let (mut tree, _) = fixture(dpi, "5px");
        tree.replay(&parse_ops(concat!(
            "c\x1f7\x1fbutton\x1ei\x1f7\x1f3\x1f-\x1ey\x1f7\x1fdisplay\x1fblock\x1ey\x1f7\x1fwidth\x1f100px\x1ey\x1f7\x1fheight\x1f30px\x1ey\x1f7\x1fbackground\x1f#0000ff\x1ep\x1f7\x1fonClick\x1f1",
        )));
        tree.resolve_native_styles_scaled(ThemeKind::Light, 400.0, 300.0, dpi);
        let mut font = cosmic_text::FontSystem::new();
        let mut layout = VLayout::build_with_font(&tree, 400.0*dpi, 300.0*dpi, Some(&mut font)).unwrap();
        let neighbor_y = layout.rects[&7].y;
        layout.apply_scroll(&tree, &mut HashMap::from([(2, 40.0*dpi)]));
        assert_eq!(layout.rects[&7].y, neighbor_y-40.0*dpi, "sticky is only a presented translation, not reflow");
        let sticky = layout.rects[&5];
        let point = [sticky.x+80.0*dpi, sticky.y+15.0*dpi];
        assert_eq!(layout.hit_test_deep(&tree, point[0], point[1]), Some(5), "positioned sticky is painted above ordinary in-flow siblings");
        let painted = paint(&tree, &layout, &mut font);
        let mut renderer = Renderer::new_offscreen((400.0*dpi) as u32, (300.0*dpi) as u32);
        renderer.set_clear([1.0; 4]);
        let mut scene = Scene::new(&mut font);
        scene.set_background(&painted.quads);
        renderer.upload(&mut scene);
        renderer.set_draw_order(painted.order.iter().filter_map(|op| match *op {
            PaintOp::Quad(index) => Some(SceneDraw::Quad(index)), PaintOp::Clip(clip) => Some(SceneDraw::Clip(clip)),
            PaintOp::PushTransform(matrix) => Some(SceneDraw::PushTransform(matrix)), PaintOp::PopTransform => Some(SceneDraw::PopTransform),
            PaintOp::PushOpacity(alpha) => Some(SceneDraw::PushOpacity(alpha)), PaintOp::PopOpacity => Some(SceneDraw::PopOpacity),
            _ => None,
        }).collect());
        renderer.ensure_offscreen(); renderer.draw(renderer.offscreen_view()); renderer.poll_wait();
        let (width, _, pixels) = renderer.read_offscreen();
        let pixel = |x:f32, y:f32| { let at = ((y.floor() as u32*width+x.floor() as u32)*4) as usize; &pixels[at..at+4] };
        assert_eq!(pixel(point[0], point[1]), [255,0,0,255], "paint and hit use the same positioned order");
        assert_eq!(pixel(sticky.x+80.0*dpi, sticky.y+2.0*dpi), [255,0,0,255], "sticky top is really painted at the scrollport constraint");
        assert_eq!(pixel(21.0*dpi, 18.0*dpi), [255,255,255,255], "ancestor clip rejects ink above the scrollport");
    }
}

#[test]
fn sticky_percentage_inset_uses_the_scrollport_not_the_tall_containing_content() {
    for dpi in [1.0, 1.5, 2.0] {
        let (tree, mut layout) = fixture(dpi, "10%");
        layout.apply_scroll(&tree, &mut HashMap::from([(2, 50.0*dpi)]));
        assert_eq!(layout.rects[&5].y, 30.0*dpi, "10% of the 100px scrollport is 10px, dpi={dpi}");
    }
}

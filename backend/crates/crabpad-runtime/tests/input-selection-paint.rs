use crabpad_runtime::vline::{Tree, VLayout, parse_ops, paint::{paint_with_form, FormPaint}};

#[test]
fn selected_input_range_is_painted_before_text_within_content() {
    let mut tree = Tree::new();
    tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1finput\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fwidth\x1f180px\x1ey\x1f2\x1fheight\x1f40px\x1ep\x1f2\x1f__selectionStart\x1f1\x1ep\x1f2\x1f__selectionEnd\x1f4"));
    let mut font = cosmic_text::FontSystem::new();
    let layout = VLayout::build_with_font(&tree, 300.0, 120.0, Some(&mut font)).unwrap();
    let form = FormPaint { id: 2, text: "a你b", caret: 4, preedit: "", caret_on: true };
    let painted = paint_with_form(&tree, &layout, &mut font, Some(&form));
    let selections: Vec<_> = painted.quads.iter().filter(|quad| quad.color[2] > 0.8 && quad.color[0] < 0.3 && quad.color[3] < 0.6 && quad.rect[2] > 2.0).collect();
    assert_eq!(selections.len(), 1, "selection must produce a distinct highlight quad");
    assert!(selections[0].rect[0] >= 0.0 && selections[0].rect[0] + selections[0].rect[2] <= 180.0);
}

#[test]
fn textarea_caret_and_selection_follow_the_second_line() {
    let mut tree = Tree::new();
    tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1ftextarea\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fwidth\x1f180px\x1ey\x1f2\x1fheight\x1f80px\x1ey\x1f2\x1ffont-size\x1f16px\x1ey\x1f2\x1fline-height\x1f20px\x1ep\x1f2\x1f__selectionStart\x1f1\x1ep\x1f2\x1f__selectionEnd\x1f5"));
    let mut font = cosmic_text::FontSystem::new();
    let layout = VLayout::build_with_font(&tree, 300.0, 120.0, Some(&mut font)).unwrap();
    let form = FormPaint { id: 2, text: "ab\ncd", caret: 5, preedit: "", caret_on: true };
    let painted = paint_with_form(&tree, &layout, &mut font, Some(&form));
    let selections: Vec<_> = painted.quads.iter().filter(|quad| quad.color[2] > 0.8 && quad.color[0] < 0.3 && quad.color[3] < 0.6 && quad.rect[2] > 2.0).collect();
    assert_eq!(selections.len(), 2, "a range crossing a newline must paint both selected visual rows");
    assert!((selections[1].rect[1] - selections[0].rect[1] - 20.0).abs() < 0.1);
    let caret = painted.quads.iter().find(|quad| quad.rect[2] == 2.0 && quad.color[3] >= 0.9).unwrap();
    assert!((caret.rect[1] - 20.0).abs() < 0.1, "caret must be on row two, not vertically centered across the textarea: {:?}", caret.rect);
    assert!(painted.texts.iter().any(|text| text.text == "ab"));
    assert!(painted.texts.iter().any(|text| text.text == "cd"));
}

#[test]
fn textarea_paint_preserves_the_host_scroll_when_the_caret_moves_up() {
    let mut tree = Tree::new();
    tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1ftextarea\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fwidth\x1f180px\x1ey\x1f2\x1fheight\x1f40px\x1ey\x1f2\x1ffont-size\x1f16px\x1ey\x1f2\x1fline-height\x1f20px\x1ep\x1f2\x1f__inputScrollX\x1f0\x1ep\x1f2\x1f__inputScrollY\x1f20"));
    let mut font = cosmic_text::FontSystem::new();
    let layout = VLayout::build_with_font(&tree, 300.0, 120.0, Some(&mut font)).unwrap();
    let form = FormPaint { id: 2, text: "ab\ncd\nef", caret: 3, preedit: "", caret_on: true };
    let painted = paint_with_form(&tree, &layout, &mut font, Some(&form));
    let second = painted.texts.iter().find(|text| text.text == "cd").unwrap();
    assert!((second.origin[1] - 0.0).abs() < 0.1, "paint must keep row two at the visible top: {:?}", second.origin);
    let caret = painted.quads.iter().find(|quad| quad.rect[2] == 2.0 && quad.color[3] >= 0.9).unwrap();
    assert!((caret.rect[1] - second.origin[1]).abs() < 0.1);
}

#[test]
fn composition_replaces_the_selected_presentation_without_changing_committed_text() {
    let mut tree = Tree::new();
    tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1finput\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fwidth\x1f180px\x1ey\x1f2\x1fheight\x1f40px\x1ep\x1f2\x1f__selectionStart\x1f1\x1ep\x1f2\x1f__selectionEnd\x1f3\x1ep\x1f2\x1f__preeditCaret\x1f1"));
    let mut font = cosmic_text::FontSystem::new();
    let layout = VLayout::build_with_font(&tree, 300.0, 120.0, Some(&mut font)).unwrap();
    let form = FormPaint { id: 2, text: "abcd", caret: 3, preedit: "XY", caret_on: true };
    let painted = paint_with_form(&tree, &layout, &mut font, Some(&form));
    assert!(painted.texts.iter().any(|text| text.text == "aXYd"), "preedit replaces the visible selection, not an overlapping second text draw: {:?}", painted.texts);
    assert_eq!(form.text, "abcd", "preedit does not alter committed input");
    assert!(!painted.texts.iter().any(|text| text.text == "abcd" || text.text == "XY"));
}

fn assert_wrapped_rtl_scene_matches_geometry(text: &str) {
    use crabpad_runtime::{input::TextGeometry, render::{Renderer, Scene, SceneDraw}, vline::paint::{PaintOp, to_line_spec}};
    use cosmic_text::{Attrs, Buffer, Color, FontSystem, Metrics, Shaping, SwashCache, Wrap};
    use std::collections::BTreeSet;

    let mut font = FontSystem::new();
    let mut tree = Tree::new();
    tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1ftextarea\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fwidth\x1f80px\x1ey\x1f2\x1fheight\x1f240px\x1ey\x1f2\x1ffont-size\x1f16px\x1ey\x1f2\x1fline-height\x1f20px\x1ey\x1f2\x1fcolor\x1f#000000"));
    let layout = VLayout::build_with_font(&tree, 160.0, 260.0, Some(&mut font)).unwrap();
    let content = layout.content_rect(2).unwrap();
    assert_eq!([content.x, content.y, content.w, content.h], [0.0, 0.0, 80.0, 240.0]);
    let geometry = TextGeometry::new(&mut font, text, [content.x, content.y, content.w, content.h], 16.0, 20.0, false, &[], true, Some(text.len()));
    assert_eq!(geometry.scroll(), [0.0; 2]);
    assert!(geometry.lines().len() > 1, "fixture must wrap: {text:?}");
    let caret = geometry.caret(text.len());
    assert_eq!(geometry.hit(caret[0], caret[1] + 10.0), text.len());
    let form = FormPaint { id: 2, text, caret: text.len(), preedit: "", caret_on: true };
    let painted = paint_with_form(&tree, &layout, &mut font, Some(&form));
    let painted_caret = painted.quads.iter().find(|quad| quad.rect[2] == 2.0 && quad.color[3] >= 0.9).unwrap();
    assert_eq!(&painted_caret.rect[..2], &caret);

    // Cosmic's own full-paragraph draw is the oracle, not a copy of the product renderer.
    let mut paragraph = Buffer::new(&mut font, Metrics::new(16.0, 20.0));
    paragraph.set_wrap(Wrap::WordOrGlyph);
    paragraph.set_size(Some(content.w), None);
    paragraph.set_text(text, &Attrs::new(), Shaping::Advanced, None);
    paragraph.shape_until_scroll(&mut font, false);
    let mut expected = BTreeSet::new();
    let mut swash = SwashCache::new();
    paragraph.draw(&mut font, &mut swash, Color::rgb(0, 0, 0), |x, y, w, h, color| {
        if color.a() == 0 { return; }
        for py in y..y + h as i32 {
            for px in x..x + w as i32 {
                if (0..80).contains(&px) && (0..240).contains(&py) { expected.insert((px, py)); }
            }
        }
    });
    assert!(expected.iter().any(|&(_, y)| y >= 20), "oracle must draw the wrapped RTL rows");

    let mut renderer = Renderer::new_offscreen(160, 260);
    renderer.set_clear([1.0; 4]);
    let mut scene = Scene::new(&mut font);
    let specs = painted.texts.iter().map(to_line_spec).collect::<Vec<_>>();
    scene.set_lines(&renderer.queue, &mut font, &mut swash, &mut renderer.atlas, &specs);
    renderer.upload(&mut scene);
    // Isolate the actual text silhouette; adornment positions are asserted above.
    renderer.set_draw_order(painted.order.iter().filter_map(|op| match *op {
        PaintOp::Text(index) => Some(SceneDraw::Text(index)),
        PaintOp::PushOpacity(alpha) => Some(SceneDraw::PushOpacity(alpha)),
        PaintOp::PopOpacity => Some(SceneDraw::PopOpacity),
        PaintOp::Clip(clip) => Some(SceneDraw::Clip(clip)),
        PaintOp::PushTransform(matrix) => Some(SceneDraw::PushTransform(matrix)), PaintOp::PopTransform => Some(SceneDraw::PopTransform),
        PaintOp::PushRoundedClip(clip) => Some(SceneDraw::PushRoundedClip(clip)), PaintOp::PopRoundedClip => Some(SceneDraw::PopRoundedClip),
        _ => None,
    }).collect());
    renderer.ensure_offscreen();
    renderer.draw(renderer.offscreen_view());
    renderer.poll_wait();
    let (width, _, pixels) = renderer.read_offscreen();
    let actual = pixels.chunks_exact(4).enumerate().filter(|(_, pixel)| pixel[0] < 255)
        .map(|(index, _)| ((index % width as usize) as i32, (index / width as usize) as i32)).collect::<BTreeSet<_>>();
    let mismatches = actual.symmetric_difference(&expected).count();
    println!("geometry/paint/Scene text={text:?} rows={:?} caret={caret:?} expected_ink={} actual_ink={} mismatches={mismatches}",
        geometry.lines().iter().map(|row| (&row.text, row.origin)).collect::<Vec<_>>(), expected.len(), actual.len());
    assert_eq!(mismatches, 0, "painted glyphs must retain the full paragraph's shape and visual positions, including wrapped RTL-only rows");
}

#[test]
fn wrapped_hebrew_paint_keeps_the_paragraph_shape_in_scene() {
    assert_wrapped_rtl_scene_matches_geometry("start אבגדהוזחט יכלמנסעפצ קרשתאבגד");
}

#[test]
fn wrapped_arabic_paint_keeps_the_paragraph_shape_in_scene() {
    assert_wrapped_rtl_scene_matches_geometry("start العربية العربية العربية العربية");
}

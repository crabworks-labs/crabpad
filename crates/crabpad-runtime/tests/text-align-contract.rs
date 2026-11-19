use crabpad_runtime::vline::{Tree, VLayout, parse_ops, sheet::ThemeKind, paint::paint};

fn layout_text(ops: &str) -> (Tree, VLayout, crabpad_runtime::vline::Painted) {
    let mut tree = Tree::new();
    tree.replay(&parse_ops(ops));
    tree.resolve_native_styles(ThemeKind::Light, 320.0, 160.0);
    let mut font = cosmic_text::FontSystem::new();
    let layout = VLayout::build_with_font(&tree, 320.0, 160.0, Some(&mut font)).unwrap();
    let painted = paint(&tree, &layout, &mut font);
    (tree, layout, painted)
}

#[test]
fn native_table_cell_aligns_text_inside_its_assigned_column() {
    let (_, layout, painted) = layout_text(concat!(
        "c\x1f1\x1fROOT\x1e",
        "c\x1f2\x1ftd\x1ei\x1f2\x1f1\x1f-\x1es\x1f2\x1f12\x1ey\x1f2\x1fwidth\x1f120px\x1ey\x1f2\x1fheight\x1f40px\x1ey\x1f2\x1fpadding\x1f4px\x1ey\x1f2\x1ffont-size\x1f16px\x1ey\x1f2\x1ftext-align\x1fright"
    ));
    let text = painted.texts.iter().find(|draw| draw.text == "12").unwrap();
    let content = layout.content_rect(2).unwrap();
    assert!(text.origin[0] > content.x + 80.0, "table cell must align within the column, not a shrink-wrapped anonymous flex item: origin={:?} content={content:?}", text.origin);
}

#[test]
fn text_align_inherits_to_text_children_and_explicit_left_overrides_it() {
    let (tree, layout, painted) = layout_text(concat!(
        "c\x1f1\x1fROOT\x1e",
        "c\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fwidth\x1f160px\x1ey\x1f2\x1ftext-align\x1fright\x1e",
        "c\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-\x1es\x1f3\x1f12\x1ey\x1f3\x1fheight\x1f30px\x1e",
        "c\x1f4\x1fdiv\x1ei\x1f4\x1f2\x1f-\x1es\x1f4\x1f34\x1ey\x1f4\x1fheight\x1f30px\x1ey\x1f4\x1ftext-align\x1fleft"
    ));
    assert_eq!(tree.get(3).unwrap().style.text_align, Some(crabpad_runtime::vline::style::TextAlign::Right));
    let inherited = painted.texts.iter().find(|draw| draw.text == "12").unwrap();
    let overridden = painted.texts.iter().find(|draw| draw.text == "34").unwrap();
    assert!(inherited.origin[0] > layout.content_rect(3).unwrap().x + 100.0);
    assert_eq!(overridden.origin[0], layout.content_rect(4).unwrap().x);
}

#[test]
fn explicit_flex_still_positions_its_text_item_by_flex_not_text_align() {
    let (_, layout, painted) = layout_text(concat!(
        "c\x1f1\x1fROOT\x1e",
        "c\x1f2\x1ftd\x1ei\x1f2\x1f1\x1f-\x1es\x1f2\x1f12\x1ey\x1f2\x1fdisplay\x1fflex\x1ey\x1f2\x1fwidth\x1f120px\x1ey\x1f2\x1fheight\x1f40px\x1ey\x1f2\x1ftext-align\x1fright"
    ));
    let text = painted.texts.iter().find(|draw| draw.text == "12").unwrap();
    assert!((text.origin[0] - layout.content_rect(2).unwrap().x).abs() < 1.0, "explicit flex keeps CSS flex placement");
}

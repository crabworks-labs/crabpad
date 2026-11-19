use crabpad_runtime::vline::{Tree, VLayout, parse_ops, sheet::ThemeKind};
use std::collections::HashMap;

fn fixture(dpi: f32, transform: &str) -> (Tree, VLayout) {
    let mut tree = Tree::new();
    tree.replay(&parse_ops(concat!(
        "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1e",
        "y\x1f2\x1fposition\x1fabsolute\x1ey\x1f2\x1fleft\x1f20px\x1ey\x1f2\x1ftop\x1f20px\x1e",
        "y\x1f2\x1fwidth\x1f100px\x1ey\x1f2\x1fheight\x1f100px\x1ey\x1f2\x1foverflow\x1fauto\x1e",
        "c\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-\x1ey\x1f3\x1fwidth\x1f300px\x1ey\x1f3\x1fheight\x1f300px\x1ey\x1f3\x1fflex-shrink\x1f0\x1e",
        "c\x1f4\x1fbutton\x1ei\x1f4\x1f2\x1f-\x1ey\x1f4\x1fposition\x1ffixed\x1ey\x1f4\x1fleft\x1f60px\x1ey\x1f4\x1ftop\x1f60px\x1e",
        "y\x1f4\x1fwidth\x1f20px\x1ey\x1f4\x1fheight\x1f20px\x1ep\x1f4\x1fonClick\x1f1\x1e",
        "c\x1f5\x1fbutton\x1ei\x1f5\x1f4\x1f-\x1ey\x1f5\x1fwidth\x1f10px\x1ey\x1f5\x1fheight\x1f10px\x1ep\x1f5\x1fonClick\x1f1",
    )));
    if !transform.is_empty() { tree.replay(&parse_ops(&format!("y\x1f2\x1ftransform\x1f{transform}"))); }
    tree.resolve_native_styles_scaled(ThemeKind::Light, 400.0, 300.0, dpi);
    let layout = VLayout::build(&tree, 400.0*dpi, 300.0*dpi).unwrap();
    (tree, layout)
}

#[test]
fn viewport_fixed_and_its_descendants_do_not_move_with_ancestor_scroll_on_either_axis() {
    for dpi in [1.0, 1.5, 2.0] {
        let (tree, mut layout) = fixture(dpi, "");
        let fixed = layout.rects[&4];
        let child = layout.rects[&5];
        let mut y = HashMap::from([(2, 30.0*dpi)]);
        let mut x = HashMap::from([(2, 40.0*dpi)]);
        layout.apply_scroll(&tree, &mut y);
        layout.apply_scroll_x(&tree, &mut x);
        assert_eq!(layout.rects[&4], fixed, "viewport-fixed is independent of scrolling ancestors: dpi={dpi}");
        assert_eq!(layout.rects[&5], child, "fixed descendants retain the same coordinate scope");
        assert_eq!(layout.content_rect(4).unwrap().x, fixed.x);
        assert_eq!(layout.visual_rect(4), Some(fixed));
    }
}

#[test]
fn transformed_fixed_remains_in_the_containing_scroller_and_consumes_scroll_once() {
    for dpi in [1.0, 1.5, 2.0] {
        let (tree, mut layout) = fixture(dpi, "translateX(1px)");
        let before = layout.rects[&4];
        let child = layout.rects[&5];
        layout.apply_scroll(&tree, &mut HashMap::from([(2, 30.0*dpi)]));
        layout.apply_scroll_x(&tree, &mut HashMap::from([(2, 40.0*dpi)]));
        assert_eq!(layout.rects[&4].x, before.x - 40.0*dpi);
        assert_eq!(layout.rects[&4].y, before.y - 30.0*dpi);
        assert_eq!(layout.rects[&5].x, child.x - 40.0*dpi);
        assert_eq!(layout.rects[&5].y, child.y - 30.0*dpi);
    }
}

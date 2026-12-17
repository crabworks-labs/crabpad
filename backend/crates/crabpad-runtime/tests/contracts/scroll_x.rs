use crabpad_runtime::vline::{Tree, VLayout, parse_ops};
use std::collections::HashMap;

#[test]
fn horizontal_scroll_moves_content_and_hit_coordinates_together() {
    let mut tree = Tree::new();
    tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fwidth\x1f100px\x1ey\x1f2\x1fheight\x1f50px\x1ey\x1f2\x1foverflowX\x1fauto\x1ec\x1f3\x1fbutton\x1ei\x1f3\x1f2\x1f-\x1ey\x1f3\x1fwidth\x1f300px\x1ey\x1f3\x1fheight\x1f30px\x1ey\x1f3\x1fflexShrink\x1f0\x1ep\x1f3\x1fonClick\x1f-"));
    let mut layout = VLayout::build(&tree, 400.0, 200.0).unwrap();
    let before = layout.rects[&3];
    let mut x = HashMap::from([(2, 70.0)]);
    let ranges = layout.apply_scroll_x(&tree, &mut x);
    assert!(ranges[&2].content_h >= 300.0);
    assert_eq!(layout.rects[&3].x, before.x - 70.0);
    assert_eq!(layout.hit_test(&tree, 50.0, 15.0), Some(3));
    assert_eq!(layout.hit_test(&tree, 150.0, 15.0), None);
}

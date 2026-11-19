use crabpad_runtime::vline::{Tree, VLayout, parse_ops, sheet::ThemeKind, paint::paint};

#[test]
fn hidden_visibility_keeps_layout_but_not_own_pixels_or_hit_target() {
    let mut tree = Tree::new();
    tree.replay(&parse_ops(concat!(
        "c\x1f1\x1fROOT\x1e",
        "c\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fwidth\x1f100px\x1ey\x1f2\x1fheight\x1f80px\x1ey\x1f2\x1fbackground\x1f#ff0000\x1ey\x1f2\x1fvisibility\x1fhidden\x1e",
        "c\x1f3\x1fbutton\x1ei\x1f3\x1f2\x1f-\x1ey\x1f3\x1fwidth\x1f40px\x1ey\x1f3\x1fheight\x1f30px\x1ey\x1f3\x1fbackground\x1f#00ff00\x1e",
        "c\x1f4\x1fbutton\x1ei\x1f4\x1f2\x1f-\x1ey\x1f4\x1fposition\x1fabsolute\x1ey\x1f4\x1fleft\x1f50px\x1ey\x1f4\x1ftop\x1f0px\x1ey\x1f4\x1fwidth\x1f40px\x1ey\x1f4\x1fheight\x1f30px\x1ey\x1f4\x1fbackground\x1f#0000ff\x1ey\x1f4\x1fvisibility\x1fvisible\x1ep\x1f4\x1fonClick\x1f-"
    )));
    tree.resolve_native_styles(ThemeKind::Light, 200.0, 120.0);
    let mut font = cosmic_text::FontSystem::new();
    let layout = VLayout::build_with_font(&tree, 200.0, 120.0, Some(&mut font)).unwrap();
    assert_eq!(layout.rects[&2].h, 80.0, "visibility:hidden retains its box");
    assert!(layout.rects.contains_key(&3));
    let painted = paint(&tree, &layout, &mut font);
    assert!(!painted.quads.iter().any(|q| q.color == [1.0, 0.0, 0.0, 1.0]), "hidden parent's pixels must be absent");
    assert!(!painted.quads.iter().any(|q| q.color == [0.0, 1.0, 0.0, 1.0]), "visibility inherits to descendants");
    assert!(painted.quads.iter().any(|q| q.color == [0.0, 0.0, 1.0, 1.0]), "visible descendant can opt back in");
    assert_ne!(layout.hit_test_deep(&tree, 10.0, 10.0), Some(3));
    assert_eq!(layout.hit_test(&tree, 60.0, 10.0), Some(4));
}

#[test]
fn svg_visibility_inherits_but_visible_shapes_can_opt_back_in() {
    for markup in [false, true] {
        let mut tree = Tree::new();
        tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1fsvg\x1ei\x1f2\x1f1\x1f-\x1ep\x1f2\x1fviewBox\x1f0 0 100 40\x1ey\x1f2\x1fwidth\x1f100px\x1ey\x1f2\x1fheight\x1f40px\x1ey\x1f2\x1fvisibility\x1fhidden"));
        if markup {
            tree.replay(&parse_ops("p\x1f2\x1finnerHTML\x1f<rect width='40' height='30' fill='#ff0000'/><rect x='50' width='40' height='30' fill='#0000ff' visibility='visible'/>"));
        } else {
            tree.replay(&parse_ops(concat!(
                "c\x1f3\x1frect\x1ei\x1f3\x1f2\x1f-\x1ep\x1f3\x1fwidth\x1f40\x1ep\x1f3\x1fheight\x1f30\x1ep\x1f3\x1ffill\x1f#ff0000\x1e",
                "c\x1f4\x1frect\x1ei\x1f4\x1f2\x1f-\x1ep\x1f4\x1fx\x1f50\x1ep\x1f4\x1fwidth\x1f40\x1ep\x1f4\x1fheight\x1f30\x1ep\x1f4\x1ffill\x1f#0000ff\x1ep\x1f4\x1fvisibility\x1fvisible"
            )));
        }
        tree.resolve_native_styles(ThemeKind::Light, 200.0, 120.0);
        let mut font = cosmic_text::FontSystem::new();
        let layout = VLayout::build_with_font(&tree, 200.0, 120.0, Some(&mut font)).unwrap();
        let painted = paint(&tree, &layout, &mut font);
        assert!(!painted.quads.iter().any(|q| q.color == [1.0, 0.0, 0.0, 1.0]), "hidden SVG shape must not paint; markup={markup}");
        assert!(painted.quads.iter().any(|q| q.color == [0.0, 0.0, 1.0, 1.0]), "visible SVG shape must paint below hidden root; markup={markup}");
    }
}

#[test]
fn hidden_attribute_and_input_type_hidden_do_not_allocate_layout_boxes() {
    let mut tree = Tree::new();
    tree.replay(&parse_ops(concat!(
        "c\x1f1\x1fROOT\x1e",
        "c\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ep\x1f2\x1fhidden\x1ftrue\x1ey\x1f2\x1fwidth\x1f100px\x1ey\x1f2\x1fheight\x1f80px\x1e",
        "c\x1f3\x1fbutton\x1ei\x1f3\x1f2\x1f-\x1e",
        "c\x1f4\x1finput\x1ei\x1f4\x1f1\x1f-\x1ep\x1f4\x1ftype\x1fhidden\x1ey\x1f4\x1fwidth\x1f100px\x1ey\x1f4\x1fheight\x1f30px"
    )));
    tree.resolve_native_styles(ThemeKind::Light, 200.0, 120.0);
    let layout = VLayout::build(&tree, 200.0, 120.0).unwrap();
    for id in [2, 3, 4] { assert!(!layout.rects.contains_key(&id), "hidden {id} must not allocate a box"); }
}

use crabpad_runtime::render::image::{Asset, ImageContext};
use crabpad_runtime::vline::{StyleSet, Tree, VLayout, parse_ops, sheet::ThemeKind, style::Dim};
use std::sync::Arc;

const TREE: &str = "c\u{1f}1\u{1f}ROOT\u{1e}c\u{1f}2\u{1f}div\u{1e}p\u{1f}2\u{1f}class\u{1f}card\u{1e}i\u{1f}2\u{1f}1\u{1f}-";

#[test]
fn independent_trees_consume_only_their_own_styles() {
    let mut first = Tree::with_resources(StyleSet::new("", "", "1000\t,,,card,,,\twidth\t80px\theight\t20px", ""), ImageContext::default());
    let mut second = Tree::with_resources(StyleSet::new("", "", "1000\t,,,card,,,\twidth\t120px\theight\t30px", ""), ImageContext::default());
    first.replay(&parse_ops(TREE));
    second.replay(&parse_ops(TREE));
    first.resolve_native_styles(ThemeKind::Light, 300.0, 200.0);
    second.resolve_native_styles(ThemeKind::Light, 300.0, 200.0);
    assert_eq!(first.get(2).unwrap().style.width, Some(Dim::Px(80.0)));
    assert_eq!(second.get(2).unwrap().style.width, Some(Dim::Px(120.0)));
    assert_eq!(VLayout::build(&first, 300.0, 200.0).unwrap().rects[&2].w, 80.0);
    first.styles = StyleSet::default();
    first.resolve_native_styles(ThemeKind::Light, 300.0, 200.0);
    assert_eq!(first.get(2).unwrap().style.width, None, "removed author CSS cannot leak from prior resolution");
    assert_eq!(second.get(2).unwrap().style.width, Some(Dim::Px(120.0)));
}

#[test]
fn default_tree_does_not_inherit_product_skin() {
    let mut tree = Tree::new();
    tree.replay(&parse_ops(&TREE.replace("card", "titlebar")));
    tree.resolve_native_styles(ThemeKind::Dark, 300.0, 200.0);
    assert_eq!(tree.get(1).unwrap().style.background, None);
    assert_eq!(tree.get(2).unwrap().style.height, None);
}

#[test]
fn image_intrinsic_size_is_local_to_the_runtime_snapshot() {
    let source = "c\u{1f}1\u{1f}ROOT\u{1e}c\u{1f}2\u{1f}img\u{1e}p\u{1f}2\u{1f}src\u{1f}same.png\u{1e}i\u{1f}2\u{1f}1\u{1f}-";
    let mut first = Tree::new();
    let mut second = Tree::new();
    first.replay(&parse_ops(source));
    second.replay(&parse_ops(source));
    first.resolve_native_styles(ThemeKind::Light, 300.0, 200.0);
    second.resolve_native_styles(ThemeKind::Light, 300.0, 200.0);
    let request = first.images.take_requests().pop().unwrap();
    assert!(first.images.complete(&request, Ok(Asset::Raster { w: 8, h: 4, rgba: Arc::from(vec![0u8; 128]) })));
    let mut snapshot = first.clone();
    snapshot.resolve_native_styles(ThemeKind::Light, 300.0, 200.0);
    second.resolve_native_styles(ThemeKind::Light, 300.0, 200.0);
    assert_eq!(snapshot.get(2).unwrap().style.width, Some(Dim::Px(8.0)));
    assert_eq!(second.get(2).unwrap().style.width, None);
    assert!(!second.images.complete(&request, Err("cross-runtime".into())));
}

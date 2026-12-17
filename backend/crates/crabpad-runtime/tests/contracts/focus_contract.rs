use crabpad_runtime::input::{focusable, tab_order};
use crabpad_runtime::vline::{Tree, StyleSet, parse_ops, sheet::ThemeKind};

fn tree(ops: &str) -> Tree {
    let mut tree = Tree::new();
    tree.replay(&parse_ops(ops));
    tree.resolve_native_styles(ThemeKind::Light, 600.0, 400.0);
    tree
}

#[test]
fn tab_order_skips_noninteractive_hidden_disabled_and_negative_targets() {
    let tree = tree(concat!(
        "c\x1f1\x1fROOT\x1e",
        "c\x1f2\x1finput\x1ei\x1f2\x1f1\x1f-\x1e",
        "c\x1f3\x1fa\x1ei\x1f3\x1f1\x1f-\x1e",
        "c\x1f4\x1fbutton\x1ei\x1f4\x1f1\x1f-\x1ep\x1f4\x1ftabindex\x1f-1\x1e",
        "c\x1f5\x1finput\x1ei\x1f5\x1f1\x1f-\x1ep\x1f5\x1ftype\x1fhidden\x1e",
        "c\x1f6\x1fdiv\x1ei\x1f6\x1f1\x1f-\x1ep\x1f6\x1fhidden\x1ftrue\x1e",
        "c\x1f7\x1finput\x1ei\x1f7\x1f6\x1f-\x1e",
        "c\x1f8\x1fbutton\x1ei\x1f8\x1f1\x1f-\x1ep\x1f8\x1fdisabled\x1ftrue\x1e",
        "c\x1f9\x1fa\x1ei\x1f9\x1f1\x1f-\x1ep\x1f9\x1fhref\x1f#panel\x1e",
        "c\x1f10\x1fdiv\x1ei\x1f10\x1f1\x1f-\x1ep\x1f10\x1ftabindex\x1f0"
    ));
    assert_eq!(tab_order(&tree), [2, 9, 10]);
    assert!(focusable(&tree, 4), "negative tabindex remains programmatically focusable");
    assert!(!focusable(&tree, 3), "href-less anchor is not natively focusable");
    assert!(!focusable(&tree, 7), "hidden ancestor suppresses focus");
}

#[test]
fn positive_tabindex_is_stable_before_zero_even_at_max_integer() {
    let tree = tree(concat!(
        "c\x1f1\x1fROOT\x1e",
        "c\x1f2\x1fbutton\x1ei\x1f2\x1f1\x1f-\x1e",
        "c\x1f3\x1fbutton\x1ei\x1f3\x1f1\x1f-\x1ep\x1f3\x1ftabIndex\x1f2147483647\x1e",
        "c\x1f4\x1fbutton\x1ei\x1f4\x1f1\x1f-\x1ep\x1f4\x1ftabindex\x1f1\x1e",
        "c\x1f5\x1fbutton\x1ei\x1f5\x1f1\x1f-\x1ep\x1f5\x1ftabindex\x1f1"
    ));
    assert_eq!(tab_order(&tree), [4, 5, 3, 2]);
}

#[test]
fn focusability_uses_resolved_visibility_with_visible_child_override() {
    let mut tree = tree(concat!(
        "c\x1f1\x1fROOT\x1e",
        "c\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ep\x1f2\x1fclass\x1fhidden\x1e",
        "c\x1f3\x1fbutton\x1ei\x1f3\x1f2\x1f-\x1e",
        "c\x1f4\x1fbutton\x1ei\x1f4\x1f2\x1f-\x1ep\x1f4\x1fclass\x1fshown\x1e",
        "c\x1f5\x1fbutton"
    ));
    tree.styles = StyleSet::new("", "", "1000\t,,,hidden,,,\tvisibility\thidden\n1000\t,,,shown,,,\tvisibility\tvisible\n", "");
    tree.resolve_native_styles(ThemeKind::Light, 600.0, 400.0);
    assert_eq!(tab_order(&tree), [4]);
    assert!(!focusable(&tree, 3));
    assert!(focusable(&tree, 4));
    assert!(!focusable(&tree, 5), "detached nodes cannot become the active element");
}

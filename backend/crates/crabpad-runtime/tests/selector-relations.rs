use crabpad_runtime::vline::{Tree, StyleSet, parse_ops, sheet::ThemeKind};

fn fixture(table: &str) -> Tree {
    let mut tree = Tree::new();
    tree.replay(&parse_ops(concat!(
        "c\x1f1\x1fROOT\x1ec\x1f2\x1fsection\x1ei\x1f2\x1f1\x1f-\x1ep\x1f2\x1fclass\x1fdeck\x1e",
        "c\x1f3\x1finput\x1ei\x1f3\x1f2\x1f-\x1ep\x1f3\x1fclass\x1fsource\x1ep\x1f3\x1fchecked\x1ftrue\x1e",
        "t\x1f4\x1f\x1ei\x1f4\x1f2\x1f-\x1em\x1f5\x1ei\x1f5\x1f2\x1f-\x1e",
        "c\x1f6\x1fdiv\x1ei\x1f6\x1f2\x1f-\x1ep\x1f6\x1fclass\x1ftarget\x1e",
        "c\x1f7\x1fdiv\x1ei\x1f7\x1f2\x1f-\x1ep\x1f7\x1fclass\x1fmiddle\x1e",
        "c\x1f8\x1fdiv\x1ei\x1f8\x1f2\x1f-\x1ep\x1f8\x1fclass\x1ftarget\x1e",
        "c\x1f9\x1fspan\x1ei\x1f9\x1f8\x1f-\x1ep\x1f9\x1fclass\x1fleaf",
    )));
    tree.styles = StyleSet::new("", "", table, "");
    tree
}
fn resolve(tree: &mut Tree) { tree.resolve_native_styles_scaled(ThemeKind::Light, 400.0, 300.0, 1.0); }

#[test]
fn adjacent_and_general_siblings_match_elements_and_keep_the_parent_scope() {
    let mut tree = fixture(concat!(
        "2000\t,,,source,,,|a,,,target,,,\tbackground\tred\n",
        "2000\t,,,source,,,|s,,,target,,,\tcolor\tblue\n",
        "4000\t,,,deck,,,|c,,,source,,,|s,,,target,,,|c,,,leaf,,,\tbackground\tgreen\n",
    ));
    resolve(&mut tree);
    assert_eq!(tree.get(6).unwrap().style.background, Some([1.0, 0.0, 0.0, 1.0]), "text/comment anchors do not count as siblings");
    assert_eq!(tree.get(8).unwrap().style.background, None, "adjacent sibling does not skip intervening elements");
    for id in [6, 8] { assert_eq!(tree.get(id).unwrap().style.color, Some([0.0, 0.0, 1.0, 1.0])); }
    assert_eq!(tree.get(9).unwrap().style.background, Some([0.0, 128.0/255.0, 0.0, 1.0]), "sibling and child chains compose");
    tree.replay(&parse_ops("r\x1f7\x1ei\x1f7\x1f2\x1f6"));
    resolve(&mut tree);
    assert_eq!(tree.get(6).unwrap().style.background, None, "a keyed sibling reorder invalidates adjacency");
    tree.replay(&parse_ops("p\x1f3\x1fclass\x1fother"));
    resolve(&mut tree);
    assert_ne!(tree.get(8).unwrap().style.color, Some([0.0, 0.0, 1.0, 1.0]), "current class values, not prior sibling keys, own matching");
}

#[test]
fn chained_adjacent_selectors_and_checked_sibling_state_follow_current_props() {
    let mut tree = fixture(concat!(
        "3000\t,,,source,:checked,,|a,,,target,,,\tbackground\tred\n",
        "4000\t,,,source,,,|a,,,target,,,|a,,,middle,,,|a,,,target,,,\tcolor\tblue\n",
    ));
    resolve(&mut tree);
    assert_eq!(tree.get(6).unwrap().style.background, Some([1.0,0.0,0.0,1.0]));
    assert_eq!(tree.get(8).unwrap().style.color, Some([0.0,0.0,1.0,1.0]));
    tree.replay(&parse_ops("p\x1f3\x1fchecked\x1ffalse"));
    resolve(&mut tree);
    assert_eq!(tree.get(6).unwrap().style.background, None, "unchecked source cannot keep a checked sibling rule");
}

#[test]
fn functional_pseudos_match_bounded_compound_lists_without_inverting_unknown_syntax() {
    let mut tree = fixture(concat!(
        "2000\t,,,:is(.other%2C.target),,,\tbackground\tred\n",
        "0\t,,,:where(.other%2C.target),,,\tcolor\tblue\n",
        "2000\t,,,target,:not(.middle%2C.source),,\toutline\t1px solid green\n",
        "1000\t,,,,not(.missing>span),,\tbackground\tyellow\n",
    ).replace(",:is", ",,:is").replace(",:where", ",,:where").replace(",not", ",:not").as_str());
    resolve(&mut tree);
    for id in [6, 8] {
        assert_eq!(tree.get(id).unwrap().style.background, Some([1.0,0.0,0.0,1.0]), "functional class list");
        assert_eq!(tree.get(id).unwrap().style.color, Some([0.0,0.0,1.0,1.0]));
        assert_eq!(tree.get(id).unwrap().style.outline.width, 1.0);
    }
    assert_ne!(tree.get(7).unwrap().style.background, Some([1.0,1.0,0.0,1.0]), "unsupported negation arguments cannot broaden a selector");
}

#[test]
fn nth_child_counts_elements_including_hidden_nodes_and_recomputes_after_reorder() {
    let mut tree = fixture(concat!(
        "1000\t,,,,nth-child(2n+1),,\tcolor\tred\n",
        "1000\t,,,,nth-last-child(1),,\tbackground\tblue\n",
        "1000\t,,,,empty,,\toutline\t1px solid green\n",
    ).replace(",nth", ",:nth").replace(",empty", ",:empty").as_str());
    resolve(&mut tree);
    assert_eq!(tree.get(3).unwrap().style.color, Some([1.0,0.0,0.0,1.0]));
    assert_eq!(tree.get(7).unwrap().style.color, Some([1.0,0.0,0.0,1.0]));
    assert_eq!(tree.get(8).unwrap().style.background, Some([0.0,0.0,1.0,1.0]));
    assert_eq!(tree.get(6).unwrap().style.outline.width, 1.0);
    assert_eq!(tree.get(8).unwrap().style.outline.width, 3.0, "an element child prevents :empty");
    tree.replay(&parse_ops("y\x1f6\x1fdisplay\x1fnone\x1er\x1f8\x1ei\x1f8\x1f2\x1f3"));
    resolve(&mut tree);
    assert_eq!(tree.get(8).unwrap().style.color, Some([1.0,0.0,0.0,1.0]), "hidden element remains in nth counting");
    assert_eq!(tree.get(7).unwrap().style.background, Some([0.0,0.0,1.0,1.0]));
}

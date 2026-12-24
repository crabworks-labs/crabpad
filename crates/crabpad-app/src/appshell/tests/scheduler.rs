use super::*;
use crate::input::{next_char_boundary, prev_char_boundary};

#[test]
fn hover_chain_diff_keeps_shared_ancestors() {
    assert_eq!(hover_chain_events(&[1, 2, 3], &[1, 2, 3]), vec![]);
    assert_eq!(hover_chain_events(&[1, 2, 4], &[1, 2, 5]), vec![(4, "mouseleave"), (5, "mouseenter")]);
    assert_eq!(
        hover_chain_events(&[1, 2, 3], &[1, 2, 3, 7]),
        vec![(7, "mouseenter")],
        "进入子节点只派发新增层"
    );
    assert_eq!(
        hover_chain_events(&[1, 2, 3, 7], &[1, 2]),
        vec![(7, "mouseleave"), (3, "mouseleave")],
        "离开从叶到根"
    );
}

#[test]
fn hover_path_is_root_first() {
    let mut tree = crate::vline::product_tree();
    tree.replay(&crate::vline::tree::parse_ops(
        "c\x1f1\x1fROOT\x1ec\x1f2\x1fnav\x1ei\x1f2\x1f1\x1f-\x1ec\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-",
    ));
    assert_eq!(hover_path(&tree, 3), vec![1, 2, 3]);
    assert_eq!(hover_path(&tree, 1), vec![1]);
}

#[test]
fn shot_caret_belongs_to_the_focused_input_not_svg() {
    use crate::render::QuadInstance;
    use crate::vline::paint::{Painted, PaintOp};
    let unrelated = QuadInstance::solid(32.2, 20.0, 2.0, 1.0, [0.0; 4]);
    let caret = QuadInstance::solid(910.0, 140.0, 2.0, 30.0, [1.0; 4]);
    let mut painted = Painted { quads: vec![unrelated, caret], order: vec![PaintOp::Quad(0), PaintOp::Quad(1)], ..Painted::default() };
    let ranges = vec![(1, 0, 1), (7, 1, 2)];
    assert_eq!(shot_form_caret(&painted, &ranges, 7), Some(caret.rect), "outside SVG width=2 must not be read as input caret");
    assert_eq!(shot_form_caret(&painted, &ranges, 8), None, "missing input range must fail closed");
    painted.order.pop();
    assert_eq!(shot_form_caret(&painted, &vec![(7, 0, 1)], 7), None, "scanline is not a caret");
    painted.order = vec![PaintOp::Quad(1), PaintOp::Quad(1)];
    assert_eq!(shot_form_caret(&painted, &vec![(7, 0, 2)], 7), None, "ambiguous caret evidence must not select the first candidate");
}

#[test]
fn form_caret_boundaries_are_utf8_safe() {
    let s = "a中🙂b";
    assert_eq!(prev_char_boundary(s, 0), 0);
    assert_eq!(prev_char_boundary(s, 1), 0);
    assert_eq!(prev_char_boundary(s, 4), 1);
    assert_eq!(prev_char_boundary(s, 8), 4);
    assert_eq!(prev_char_boundary(s, s.len()), 8);
    assert_eq!(next_char_boundary(s, 0), 1);
    assert_eq!(next_char_boundary(s, 1), 4);
    assert_eq!(next_char_boundary(s, 4), 8);
    assert_eq!(next_char_boundary(s, s.len()), s.len());
    assert_eq!(prev_char_boundary(s, 999), 8);
    assert_eq!(next_char_boundary(s, 999), s.len());
}

#[test]
fn browser_key_names_match_dom_keyboard_event() {
    assert_eq!(HostKey::named_key(HostNamedKey::Enter, "Enter", "Enter").key, "Enter");
    assert_eq!(HostKey::named_key(HostNamedKey::Backspace, "Backspace", "Backspace").key, "Backspace");
    assert_eq!(HostKey::named_key(HostNamedKey::ArrowLeft, "ArrowLeft", "ArrowLeft").key, "ArrowLeft");
    assert_eq!(HostKey::char_key("a", "KeyA").key, "a");
}

#[test]
fn plugin_language_table_from_manifests() {
    let reg = crate::plugins::PluginRegistry::load_at(
        Some(crate::paths::workspace_root().join("ui/public/plugins")),
        None,
        |_| true,
    );
    assert_eq!(reg.lang_for_ext("rs"), Some("rust"));
    assert_eq!(reg.lang_for_ext("MD"), Some("markdown"));
    assert_eq!(reg.lang_for_ext("yml"), Some("yaml"));
    assert_eq!(reg.lang_for_ext("toml"), Some("ini"), "旧内置映射的 toml→ini 已数据化");
    assert_eq!(reg.lang_for_ext("exe"), None);
    assert_eq!(reg.lang_display_for_ext("rs"), Some("Rust"));
    assert_eq!(reg.lang_display_for_ext("ps1"), Some("PowerShell"));
    assert!(reg.monarch_json_for_ext("rs").is_some());
    assert!(reg.monarch_json_for_ext("svg").is_some());
}

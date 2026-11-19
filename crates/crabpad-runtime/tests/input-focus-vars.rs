//! NInput 焦点态变量的最小复现：上游 `.n-input__state-border` 基础色是透明
//! （`border-color:#0000`），聚焦色由更高优先级的 focus 规则盖上来。任何一条
//! 塌了，聚焦描边都会停在透明。

use crabpad_runtime::vline::{StyleSet, Tree, sheet::ThemeKind};

const RULES: &str = concat!(
    "2000\t,,,n-input,,,|d,,,n-input__state-border,,,\tborder\tvar(--n-border)\ttransition\tbox-shadow .3s var(--n-bezier)\n",
    "2000\t,,,n-input,,,|d,,,n-input__state-border,,,\tborder-color\t#0000\tz-index\t1\n",
    "3000\t,,,n-input n-input--focus,:not(.n-input--disabled),,|d,,,n-input__state-border,,,\tborder\tvar(--n-border-focus)\tbox-shadow\tvar(--n-box-shadow-focus)\n",
);

fn focused_tree(focus: bool) -> Tree {
    let mut tree = Tree::new();
    let class = if focus { "n-input n-input--focus" } else { "n-input" };
    tree.replay(&crabpad_runtime::vline::parse_ops(&format!(
        "c\x1f1\x1fROOT\x1e\
         c\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ep\x1f2\x1fclass\x1f{class}\x1e\
         y\x1f2\x1f--n-border\x1f1px solid rgb(224, 224, 230)\x1e\
         y\x1f2\x1f--n-border-focus\x1f1px solid #36ad6a\x1e\
         y\x1f2\x1f--n-box-shadow-focus\x1f0 0 0 2px rgba(24, 160, 88, 0.2)\x1e\
         c\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-\x1ep\x1f3\x1fclass\x1fn-input__state-border\x1e"
    )));
    tree
}

#[test]
fn focused_state_border_takes_the_higher_specificity_focus_rule() {
    let mut tree = focused_tree(true);
    let node2 = tree.get(2).unwrap();
    eprintln!("debug: node2 tag={:?} class={:?} inline={:?}", node2.tag, node2.prop("class"), node2.inline_style);
    let node3 = tree.get(3).unwrap();
    eprintln!("debug: node3 tag={:?} class={:?} parent={:?}", node3.tag, node3.prop("class"), node3.parent);
    let mut styles = StyleSet::new("", RULES, "", "");
    std::mem::swap(&mut tree.styles, &mut styles);
    let changed = tree.resolve_native_styles_scaled(ThemeKind::Light, 960.0, 640.0, 1.0);
    eprintln!("debug: resolve changed={changed}");
    let state = tree.get(3).expect("state-border node");
    eprintln!("debug: state border_color={:?} width={}", state.style.border_color, state.style.border_width);
    assert_eq!(state.style.border_color, Some([54.0 / 255.0, 173.0 / 255.0, 106.0 / 255.0, 1.0]),
        "focus rule (specificity 3000) must override the transparent base border-color: {:?}",
        state.style.border_color);
    assert_eq!(state.style.border_width, 1.0, "focus shorthand width");
}

#[test]
fn unfocused_state_border_stays_transparent_per_upstream() {
    let mut tree = focused_tree(false);
    let mut styles = StyleSet::new("", RULES, "", "");
    std::mem::swap(&mut tree.styles, &mut styles);
    tree.resolve_native_styles_scaled(ThemeKind::Light, 960.0, 640.0, 1.0);
    let state = tree.get(3).expect("state-border node");
    assert_eq!(state.style.border_color, Some([0.0, 0.0, 0.0, 0.0]),
        "upstream base keeps the state border transparent: {:?}", state.style.border_color);
}

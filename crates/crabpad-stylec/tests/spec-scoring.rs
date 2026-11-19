//! CSS specificity 计分合同：属性选择器与类同权（b 桶）、伪类与类同权、
//! 伪元素按元素（c 桶）。`.inputs-notes[data-v]`（作者）与
//! `.n-input.n-input--textarea`（组件）都必须是 (0,2,0)——否则组件库的
//! `width:100%` 会压过作者同权的 scoped 宽度（浏览器里平手由源序决，作者后到胜）。

use crabpad_stylec::css::parse_selector;
use crabpad_stylec::table::spec_of;

#[test]
fn attributes_and_pseudo_classes_score_like_classes() {
    assert_eq!(spec_of(&parse_selector(".a.b")), 2_000, "two classes");
    assert_eq!(spec_of(&parse_selector(".c[data-v-x]")), 2_000,
        "class + attribute must tie with two classes");
    assert_eq!(spec_of(&parse_selector("d:hover")), 1_001, "tag + pseudo-class");
    assert_eq!(spec_of(&parse_selector(".e::placeholder")), 1_001,
        "pseudo-element scores in the element bucket");
    assert_eq!(spec_of(&parse_selector(".f:not(.g)")), 2_000,
        ":not takes its argument's class weight");
    assert_eq!(spec_of(&parse_selector("ul > li:first-child")), 1_002,
        "two tags + pseudo-class");
}

#[test]
fn author_attribute_rule_ties_with_component_class_rule() {
    // 级联平手由源序决定（components 表在 author 之前 → 作者后到胜）；
    // 这里锁两侧 spec 相等，平手成立。
    let component = parse_selector(".n-input.n-input--textarea");
    let author = parse_selector(".inputs-notes[data-v-x]");
    assert_eq!(spec_of(&component), spec_of(&author),
        "component class-class and author class-attr must score identically");
}

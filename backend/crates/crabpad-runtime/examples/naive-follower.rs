//! 真实组件规则表的浮层命中合同；消费共享运行时，不经过产品宿主。
use crabpad_runtime::vline::{cssrules::{Key, StyleSheet}, style::{PointerEvents, Style}};
use std::collections::HashMap;

fn main() {
    let source = std::fs::read_to_string(std::env::args().nth(1).expect("table path")).unwrap();
    let sheet = StyleSheet::parse(&source);
    let container = Key::new("div", &["v-binder-follower-container"]);
    let content = Key::new("div", &["v-binder-follower-content"]);
    let panel = Key::new("section", &[]);
    let path = [container.clone(), content.clone(), panel.clone()];
    let mut style = Style::default();
    style.pointer_events = Some(PointerEvents::None);
    let count = sheet.apply_path(&HashMap::new(), &path, &mut style);
    println!("naive-follower: declarations={count} pointer_events={:?} expected=Some(Auto)", style.pointer_events);
    assert_eq!(style.pointer_events, Some(PointerEvents::Auto), "真实表的 > * 必须恢复浮层子元素命中");
    for outside in [
        vec![container.clone(), panel.clone()],
        vec![content.clone(), panel.clone()],
        vec![panel.clone()],
        vec![container.clone(), content.clone(), panel.clone(), Key::new("span", &[])],
        vec![container, content],
    ] {
        let mut untouched = Style::default();
        untouched.pointer_events = Some(PointerEvents::None);
        sheet.apply_path(&HashMap::new(), &outside, &mut untouched);
        assert_eq!(untouched.pointer_events, Some(PointerEvents::None), "不能越出 GLUE 子树");
    }
    let bad = StyleSheet::parse("2000\t,,,v-binder-follower-container,,,|,,,v-binder-follower-content,,,|c,,,,,,\tpointer-events\tall\n");
    assert!(bad.is_empty(), "旧空 compound 仍必须拒绝，不能放宽消费器");
    println!("naive-follower: PASS actual table + subtree guards + empty compound rejected");
}

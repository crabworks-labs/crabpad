use crabpad_runtime::input::{PointerKind, PointerTracker};
use crabpad_runtime::vline::{StyleSet, Tree, parse_ops};
use crabpad_runtime::vline::cssrules::{Key, StyleSheet};
use crabpad_runtime::vline::sheet::ThemeKind;
use crabpad_runtime::vline::style::{Style, parse_color};
use crabpad_runtime::vline::tree::{Op, PointerState};
use std::time::Instant;

#[test]
fn active_marker_matches_an_ordinary_authored_rule_only_while_present() {
    let sheet = StyleSheet::parse("20\t,,,press-target,:active,,\tbackground\t#123456\n");
    let mut key = Key::new("button", &["press-target"]);
    for unrelated in [None, Some(":hover"), Some(":focus")] {
        key.attrs = unrelated.into_iter().map(str::to_string).collect();
        let mut style = Style::default();
        assert_eq!(sheet.apply_path(&Default::default(), &[key.clone()], &mut style), 0,
            "hover/focus must not imply primary activation: {unrelated:?}");
        assert_eq!(style.background, None);
    }
    key.attrs = vec![":active".into()];
    let mut style = Style::default();
    assert_eq!(sheet.apply_path(&Default::default(), &[key.clone()], &mut style), 1,
        "the runtime active marker must enable an ordinary authored :active rule");
    assert_eq!(style.background, parse_color("#123456"));
    key.attrs.clear();
    let mut released = Style::default();
    assert_eq!(sheet.apply_path(&Default::default(), &[key], &mut released), 0);
    assert_eq!(released.background, None, "removing the marker must remove activation");
}

#[test]
fn active_marker_composes_with_disabled_negation() {
    let sheet = StyleSheet::parse("30\t,,,press-target,:active :not(:disabled),,\tbackground\t#123456\n");
    let mut key = Key::new("button", &["press-target"]);
    key.attrs = vec![":active".into(), ":disabled".into()];
    let mut disabled = Style::default();
    assert_eq!(sheet.apply_path(&Default::default(), &[key.clone()], &mut disabled), 0);
    key.attrs.retain(|marker| marker != ":disabled");
    let mut enabled = Style::default();
    assert_eq!(sheet.apply_path(&Default::default(), &[key], &mut enabled), 1,
        ":not(:disabled) must allow an enabled active control");
    assert_eq!(enabled.background, parse_color("#123456"));
}

#[test]
fn active_marker_supports_ancestor_selectors_without_activating_the_child() {
    let sheet = StyleSheet::parse(concat!(
        "30\t,,,press-surface,:active,,|c,,,label,,,\tbackground\t#123456\n",
        "20\t,,,label,:active,,\tcolor\t#654321\n",
    ));
    assert_eq!(sheet.len(), 2, "both fixture selectors must parse before testing active matching");
    let mut ancestor = Key::new("div", &["press-surface"]);
    ancestor.attrs.push(":active".into());
    let child = Key::new("span", &["label"]);
    let mut style = Style::default();
    assert_eq!(sheet.apply_path(&Default::default(), &[ancestor, child], &mut style), 1,
        "an active ancestor selector matches without inventing child activation");
    assert_eq!(style.background, parse_color("#123456"));
    assert_eq!(style.color, None);
}

fn active_tree() -> Tree {
    let mut tree = Tree::new();
    tree.styles = StyleSet::new("", "", concat!(
        "10\t,,,surface,,,\tbackground\t#111111\n",
        "10\t,,,control,,,\tbackground\t#222222\n",
        "10\t,,,label,,,\tbackground\t#333333\n",
        "20\t,,,surface,:active,,\tbackground\t#123456\n",
        "20\t,,,control,:active,,\tbackground\t#123456\n",
        "20\t,,,label,:active,,\tbackground\t#123456\n",
        "20\t,,,control,:hover,,\topacity\t0.5\n",
        "20\t,,,control,:focus,,\tcolor\t#654321\n",
        "20\t,,,surface,:focus-within,,\topacity\t0.75\n",
    ), "");
    for (id, tag, class, parent) in [(1, "ROOT", "surface", None), (2, "div", "surface", Some(1)),
        (3, "button", "control", Some(2)), (4, "button", "control", Some(2)), (5, "span", "label", Some(3))] {
        tree.apply(&Op::Create { id, tag: tag.into() });
        tree.apply(&Op::PatchProp { id, key: "class".into(), value: Some(class.into()) });
        if let Some(parent) = parent { tree.apply(&Op::Insert { child: id, parent, anchor: None }); }
    }
    tree
}

fn resolve(tree: &mut Tree, pointer: PointerState) {
    tree.resolve_native_styles_scaled_vars_state(ThemeKind::Light, 300.0, 120.0, 1.0, &Default::default(), pointer);
}

fn assert_background(tree: &Tree, id: u32, color: &str) {
    assert_eq!(tree.get(id).unwrap().style.background, parse_color(color), "node {id}: expected {color}");
}

#[test]
fn active_tree_tracks_the_held_target_and_ancestors_independently_of_hover_and_focus() {
    let mut tree = active_tree();
    let mut tracker = PointerTracker::default();
    tracker.press(Some(3), 0, 1);
    tracker.move_to(&tree, Some(4), (110.0, 10.0));
    resolve(&mut tree, PointerState { active: tracker.pressed(), hover: tracker.hover(), focus: Some(4) });
    for id in [1, 2, 3] { assert_background(&tree, id, "#123456"); }
    assert_background(&tree, 4, "#222222");
    assert_background(&tree, 5, "#333333");
    assert_eq!(tree.get(4).unwrap().style.opacity, Some(0.5));
    assert_eq!(tree.get(4).unwrap().style.color, parse_color("#654321"));
    assert_eq!(tree.get(2).unwrap().style.opacity, Some(0.75));
    tracker.release(&tree, Some(4), 0, 0, Instant::now());
    resolve(&mut tree, PointerState { active: tracker.pressed(), hover: tracker.hover(), focus: Some(4) });
    for id in [1, 2] { assert_background(&tree, id, "#111111"); }
    for id in [3, 4] { assert_background(&tree, id, "#222222"); }
    assert_eq!(tree.get(4).unwrap().style.opacity, Some(0.5));
    assert_eq!(tree.get(4).unwrap().style.color, parse_color("#654321"));
}

#[test]
fn active_tree_clears_after_shared_tracker_cancel_and_target_removal() {
    for remove in [false, true] {
        let mut tree = active_tree();
        let mut tracker = PointerTracker::default();
        tracker.press(Some(3), 0, 1);
        resolve(&mut tree, PointerState { active: tracker.pressed(), ..Default::default() });
        assert_background(&tree, 2, "#123456");
        let events = if remove {
            tree.replay(&parse_ops("r\x1f3"));
            tracker.reconcile(&tree)
        } else { tracker.cancel() };
        assert!(events.iter().any(|event| event.kind == PointerKind::Cancel));
        assert_eq!(tracker.pressed(), None);
        resolve(&mut tree, PointerState { active: tracker.pressed(), ..Default::default() });
        for id in [1, 2] { assert_background(&tree, id, "#111111"); }
        assert_background(&tree, 4, "#222222");
        if !remove { assert_background(&tree, 3, "#222222"); }
    }
}

#[test]
fn active_tree_ignores_a_disconnected_press_without_marking_its_old_ancestors() {
    let mut tree = active_tree();
    let pointer = PointerState { active: Some(3), ..Default::default() };
    resolve(&mut tree, pointer);
    assert_background(&tree, 2, "#123456");
    // A stale arena parent alone does not make a node document-connected.
    tree.nodes[2].as_mut().unwrap().children.retain(|id| *id != 3);
    assert!(!PointerTracker::connected(&tree, 3));
    resolve(&mut tree, pointer);
    for id in [1, 2] { assert_background(&tree, id, "#111111"); }
    assert_background(&tree, 4, "#222222");
    for id in [0, 99] {
        resolve(&mut tree, PointerState { active: Some(id), ..Default::default() });
        assert_background(&tree, 2, "#111111");
    }
}

#[test]
fn active_tree_reuses_disabled_negation_without_losing_other_state_markers() {
    let mut tree = active_tree();
    tree.styles = StyleSet::new("", "", concat!(
        "10\t,,,control,,,\tbackground\t#222222\n",
        "30\t,,,control,:active :not(:disabled),,\tbackground\t#123456\n",
        "20\t,,,control,:hover,,\topacity\t0.5\n",
        "20\t,,,control,:focus,,\tcolor\t#654321\n",
    ), "");
    let pointer = PointerState { active: Some(3), hover: Some(3), focus: Some(3) };
    resolve(&mut tree, pointer);
    assert_background(&tree, 3, "#123456");
    tree.apply(&Op::PatchProp { id: 3, key: "disabled".into(), value: Some("true".into()) });
    resolve(&mut tree, pointer);
    assert_background(&tree, 3, "#222222");
    assert_eq!(tree.get(3).unwrap().style.opacity, Some(0.5));
    assert_eq!(tree.get(3).unwrap().style.color, parse_color("#654321"));
    tree.apply(&Op::PatchProp { id: 3, key: "disabled".into(), value: None });
    resolve(&mut tree, pointer);
    assert_background(&tree, 3, "#123456");
}

#[test]
fn active_tree_does_not_promote_hover_or_focus_when_no_primary_press_exists() {
    let mut tree = active_tree();
    let mut tracker = PointerTracker::default();
    tracker.move_to(&tree, Some(3), (10.0, 10.0));
    for button in [1, 2] {
        tracker.press(Some(3), button, if button == 2 { 2 } else { 4 });
        resolve(&mut tree, PointerState { active: tracker.pressed(), hover: tracker.hover(), focus: Some(3) });
        for id in [1, 2] { assert_background(&tree, id, "#111111"); }
        assert_background(&tree, 3, "#222222");
        assert_eq!(tree.get(3).unwrap().style.color, parse_color("#654321"));
        tracker.release(&tree, Some(3), button, 0, Instant::now());
    }
}

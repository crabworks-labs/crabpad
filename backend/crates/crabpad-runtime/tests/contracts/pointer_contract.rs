use crabpad_runtime::input::{PointerTracker, PointerKind};
use crabpad_runtime::vline::{Tree, parse_ops};
use std::time::{Duration, Instant};

fn tree() -> Tree {
    let mut tree = Tree::new();
    tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ec\x1f3\x1fbutton\x1ei\x1f3\x1f2\x1f-\x1ec\x1f4\x1fbutton\x1ei\x1f4\x1f2\x1f-"));
    tree
}

#[test]
fn mouse_hover_transitions_have_real_related_targets_and_shared_ancestors_are_not_reentered() {
    let tree = tree();
    let mut pointer = PointerTracker::default();
    let first = pointer.move_to(&tree, Some(3), (10.0, 10.0));
    assert!(first.iter().any(|event| event.kind == PointerKind::Enter && event.target == 3));
    let events = pointer.move_to(&tree, Some(4), (30.0, 10.0));
    let leave = events.iter().find(|event| event.kind == PointerKind::Leave).unwrap();
    assert_eq!(leave.target, 3);
    assert_eq!(leave.related, Some(4));
    let enter = events.iter().find(|event| event.kind == PointerKind::Enter).unwrap();
    assert_eq!(enter.target, 4);
    assert_eq!(enter.related, Some(3));
    assert!(!events.iter().any(|event| matches!(event.kind, PointerKind::Enter | PointerKind::Leave) && event.target <= 2));
    assert_eq!(pointer.hover(), Some(4));
}

#[test]
fn capture_routes_moves_and_release_outside_target_then_resets_to_real_hit() {
    let tree = tree();
    let mut pointer = PointerTracker::default();
    pointer.move_to(&tree, Some(3), (10.0, 10.0));
    pointer.press(Some(3), 0, 1);
    let capture = pointer.capture(&tree, 3).expect("mouse down allows capture");
    assert_eq!(capture.kind, PointerKind::GotCapture);
    assert_eq!(pointer.target(Some(4)), Some(3));
    assert_eq!(pointer.move_to(&tree, Some(4), (30.0, 10.0)).last().unwrap().target, 3);
    let released = pointer.release(&tree, Some(4), 0, 0, Instant::now());
    assert!(released.iter().any(|event| event.kind == PointerKind::Up && event.target == 3));
    assert!(released.iter().any(|event| event.kind == PointerKind::LostCapture && event.target == 3));
    assert_eq!(pointer.target(Some(4)), Some(4));
}

#[test]
fn detached_capture_cancels_once_and_idle_capture_is_rejected() {
    let mut tree = tree();
    let mut pointer = PointerTracker::default();
    assert!(pointer.capture(&tree, 3).is_none());
    pointer.press(Some(3), 0, 1);
    pointer.capture(&tree, 3).unwrap();
    tree.replay(&parse_ops("r\x1f3"));
    let events = pointer.reconcile(&tree);
    assert_eq!(events.iter().filter(|event| event.kind == PointerKind::Cancel).count(), 1);
    assert_eq!(events.iter().filter(|event| event.kind == PointerKind::LostCapture).count(), 1);
    assert!(pointer.reconcile(&tree).is_empty());
}

#[test]
fn double_click_requires_same_target_close_position_and_bounded_time() {
    let tree = tree();
    let mut pointer = PointerTracker::default();
    let now = Instant::now();
    for (index, elapsed, x) in [(1, 0, 10.0), (2, 150, 11.0), (1, 900, 11.0), (1, 1000, 50.0)] {
        pointer.move_to(&tree, Some(3), (x, 10.0));
        pointer.press(Some(3), 0, 1);
        let events = pointer.release(&tree, Some(3), 0, 0, now + Duration::from_millis(elapsed));
        let click = events.iter().find(|event| event.kind == PointerKind::Click).unwrap();
        assert_eq!(click.detail, index);
        assert_eq!(events.iter().any(|event| event.kind == PointerKind::DoubleClick), index == 2);
    }
}

#[test]
fn capture_cannot_silently_overwrite_an_existing_owner() {
    let tree = tree();
    let mut pointer = PointerTracker::default();
    pointer.press(Some(3), 0, 1);
    pointer.capture(&tree, 3).unwrap();
    assert!(pointer.capture(&tree, 4).is_none(), "single-event capture cannot transfer without first reporting lostcapture");
    assert_eq!(pointer.captured(), Some(3));
}

#[test]
fn cancellation_clears_hover_and_reentering_dispatches_a_new_boundary() {
    let tree = tree();
    let mut pointer = PointerTracker::default();
    pointer.move_to(&tree, Some(3), (10.0, 10.0));
    pointer.press(Some(3), 0, 1);
    let events = pointer.cancel();
    assert!(events.iter().any(|event| event.kind == PointerKind::Leave && event.target == 3));
    assert_eq!(pointer.hover(), None, "focus loss must clear hover as well as capture and pressed state");
    assert!(pointer.move_to(&tree, Some(3), (10.0, 10.0)).iter().any(|event| event.kind == PointerKind::Enter));
    pointer.cancel();
    assert!(pointer.cancel().is_empty(), "cancel cleanup must be idempotent");
}

#[test]
fn reconciliation_checks_pressed_and_captured_nodes_independently() {
    let mut tree = tree();
    let mut pointer = PointerTracker::default();
    pointer.press(Some(3), 0, 1);
    pointer.capture(&tree, 4).unwrap();
    tree.replay(&parse_ops("r\x1f3"));
    let events = pointer.reconcile(&tree);
    assert!(events.iter().any(|event| event.kind == PointerKind::Cancel && event.target == 4), "valid capture must not hide a detached press owner");
    assert_eq!(pointer.captured(), None);
    assert!(!pointer.release(&tree, Some(4), 0, 0, Instant::now()).iter().any(|event| event.kind == PointerKind::Click));
}

#[test]
fn press_and_release_detail_match_the_click_count() {
    let tree = tree();
    let mut pointer = PointerTracker::default();
    pointer.move_to(&tree, Some(3), (10.0, 10.0));
    for count in 1..=2 {
        let down = pointer.press(Some(3), 0, 1).unwrap();
        assert_eq!(down.detail, count, "mousedown detail is the pending click count");
        let events = pointer.release(&tree, Some(3), 0, 0, Instant::now());
        assert_eq!(events.iter().find(|event| event.kind == PointerKind::Up).unwrap().detail, count);
        assert_eq!(events.iter().find(|event| event.kind == PointerKind::Click).unwrap().detail, count);
    }
}

#[test]
fn canceled_or_outside_release_does_not_seed_a_later_double_click() {
    let tree = tree();
    let mut pointer = PointerTracker::default();
    pointer.move_to(&tree, Some(3), (10.0, 10.0));
    pointer.press(Some(3), 0, 1);
    pointer.release(&tree, Some(3), 0, 0, Instant::now());
    pointer.press(Some(3), 0, 1);
    pointer.release(&tree, Some(4), 0, 0, Instant::now());
    pointer.press(Some(3), 0, 1);
    let events = pointer.release(&tree, Some(3), 0, 0, Instant::now());
    assert_eq!(events.iter().find(|event| event.kind == PointerKind::Click).unwrap().detail, 1,
        "an interrupted click sequence must not become a double click on the old target");
}

#[test]
fn right_press_cancel_and_primary_release_while_chorded_clear_pressed_state() {
    let tree = tree();
    let mut pointer = PointerTracker::default();
    pointer.press(Some(3), 2, 2);
    assert!(pointer.cancel().iter().any(|event| event.kind == PointerKind::Cancel && event.target == 3));
    pointer.press(Some(3), 0, 1);
    pointer.press(Some(3), 2, 3);
    pointer.release(&tree, None, 0, 2, Instant::now());
    assert_eq!(pointer.pressed(), None, "a primary release outside clears :active even if another mouse button remains down");
}

#[test]
fn release_without_matching_press_does_not_synthesize_click_and_right_button_is_context_only() {
    let tree = tree();
    let mut pointer = PointerTracker::default();
    pointer.press(Some(3), 0, 1);
    assert!(!pointer.release(&tree, Some(4), 0, 0, Instant::now()).iter().any(|event| event.kind == PointerKind::Click));
    pointer.press(Some(3), 2, 2);
    let events = pointer.release(&tree, Some(3), 2, 0, Instant::now());
    assert!(events.iter().any(|event| event.kind == PointerKind::ContextMenu));
    assert!(!events.iter().any(|event| matches!(event.kind, PointerKind::Click | PointerKind::DoubleClick)));
}

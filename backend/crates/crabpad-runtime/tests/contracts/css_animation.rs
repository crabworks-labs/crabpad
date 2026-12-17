use crabpad_runtime::vline::Style;
use crabpad_runtime::vline::animation::{Direction, FillMode, PlayState, AnimationTimeline, TransitionTimeline};

use std::collections::HashMap;
use std::time::{Duration, Instant};
use crabpad_runtime::vline::{Tree, parse_ops, sheet::ThemeKind, tree::PointerState};

const SPIN: &str = "@spin\t0\topacity\t0\n@spin\t10000\topacity\t1\n";

fn sample(tree: &Tree, transitions: &mut TransitionTimeline, animations: &mut AnimationTimeline, now: Instant) -> Tree {
    let mut frame = tree.clone();
    frame.resolve_native_styles_scaled_vars_state_at(ThemeKind::Light, 400.0, 200.0, 1.0,
        &HashMap::new(), PointerState::default(), transitions, animations, now);
    frame
}

fn animated(css: &str, table: &str) -> Tree {
    let mut tree = Tree::new();
    tree.styles = crabpad_runtime::vline::cssrules::StyleSet::new("", "", table, "");
    tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-"));
    tree.replay(&parse_ops(&format!("y\x1f2\x1fanimation\x1f{css}")));
    tree
}

fn close(actual: f32, expected: f32) {
    assert!((actual - expected).abs() < 0.0001, "actual={actual} expected={expected}");
}
fn close_reason(actual: f32, expected: f32, reason: &'static str) {
    assert!((actual - expected).abs() < 0.0001, "{reason}: actual={actual} expected={expected}");
}
fn opacity(tree: &Tree) -> f32 { tree.get(2).unwrap().style.opacity.unwrap_or(1.0) }

#[test]
fn keyframe_sampling_follows_iterations_direction_and_fill() {
    for (css, checks) in [
        // (time, expected) pairs; fill none after end returns to base opacity 1.
        // A mount sample at t=0 establishes the animation start, as a real frame would.
        ("spin 100ms linear 2", &[(0, 0.0), (50, 0.5), (100, 0.0), (150, 0.5), (200, 1.0), (300, 1.0)][..]),
        ("spin 100ms linear 2 alternate", &[(0, 0.0), (50, 0.5), (100, 1.0), (150, 0.5), (200, 1.0)][..]),
        ("spin 100ms linear 1 forwards", &[(0, 0.0), (100, 1.0), (300, 1.0)][..]),
        ("spin 100ms linear 1 backwards 50ms", &[(25, 0.0), (50, 0.0), (125, 0.75), (150, 1.0)][..]),
        ("spin 100ms linear 1 50ms", &[(25, 1.0), (50, 0.0), (150, 1.0)][..]),
        ("spin 100ms linear 1 reverse", &[(25, 0.75), (50, 0.5), (75, 0.25)][..]),
    ] {
        let tree = animated(css, SPIN);
        let mut transitions = TransitionTimeline::default();
        let mut animations = AnimationTimeline::default();
        let start = Instant::now();
        sample(&tree, &mut transitions, &mut animations, start);
        for &(ms, expected) in checks {
            close(opacity(&sample(&tree, &mut transitions, &mut animations, start + Duration::from_millis(ms))), expected);
        }
    }
}

#[test]
fn keyframe_end_state_matches_fill_mode_and_iteration_boundaries_use_direction_parity() {
    let tree = animated("spin 100ms linear 2 alternate-reverse both", SPIN);
    let mut transitions = TransitionTimeline::default();
    let mut animations = AnimationTimeline::default();
    let start = Instant::now();
    close(opacity(&sample(&tree, &mut transitions, &mut animations, start)), 1.0);
    close(opacity(&sample(&tree, &mut transitions, &mut animations, start + Duration::from_millis(50))), 0.5);
    close(opacity(&sample(&tree, &mut transitions, &mut animations, start + Duration::from_millis(100))), 0.0);
    close(opacity(&sample(&tree, &mut transitions, &mut animations, start + Duration::from_millis(150))), 0.5);
    close(opacity(&sample(&tree, &mut transitions, &mut animations, start + Duration::from_millis(200))), 1.0);
    assert_eq!(animations.deadline(), None, "ended both-fill holds the final state without a wakeup");
    close(opacity(&sample(&tree, &mut transitions, &mut animations, start + Duration::from_secs(60))), 1.0);
}

#[test]
fn animation_events_fire_start_iteration_end_and_cancel_with_active_elapsed() {
    let mut tree = animated("spin 100ms linear 2", SPIN);
    let mut transitions = TransitionTimeline::default();
    let mut animations = AnimationTimeline::default();
    let start = Instant::now();
    sample(&tree, &mut transitions, &mut animations, start);
    assert_eq!(events(&mut animations), [(2, "animationstart", "spin".to_string(), 0)]);
    sample(&tree, &mut transitions, &mut animations, start + Duration::from_millis(50));
    assert!(events(&mut animations).is_empty());
    sample(&tree, &mut transitions, &mut animations, start + Duration::from_millis(100));
    assert_eq!(events(&mut animations), [(2, "animationiteration", "spin".to_string(), 100)]);
    tree.replay(&parse_ops("r\x1f2"));
    sample(&tree, &mut transitions, &mut animations, start + Duration::from_millis(150));
    assert_eq!(events(&mut animations), [(2, "animationcancel", "spin".to_string(), 150)]);
    assert_eq!(animations.deadline(), None);
}

#[test]
fn animation_events_name_changes_cancel_and_reseed_without_restarting_the_same_name() {
    let table = format!("{SPIN}@other\t0\topacity\t0\n@other\t10000\topacity\t1\n");
    let mut tree = animated("spin 100ms linear", &table);
    let mut transitions = TransitionTimeline::default();
    let mut animations = AnimationTimeline::default();
    let start = Instant::now();
    sample(&tree, &mut transitions, &mut animations, start);
    events(&mut animations);
    sample(&tree, &mut transitions, &mut animations, start + Duration::from_millis(40));
    events(&mut animations);
    tree.replay(&parse_ops("y\x1f2\x1fanimation\x1fother 100ms linear"));
    sample(&tree, &mut transitions, &mut animations, start + Duration::from_millis(60));
    assert_eq!(events(&mut animations), [(2, "animationcancel", "spin".to_string(), 60), (2, "animationstart", "other".to_string(), 0)]);
    sample(&tree, &mut transitions, &mut animations, start + Duration::from_millis(80));
    assert!(events(&mut animations).is_empty(), "same-name ordinals never restart on ordinary frames");
}

#[test]
fn paused_play_state_freezes_sampling_and_resumes_without_counting_the_pause() {
    let mut tree = animated("spin 100ms linear paused", SPIN);
    let mut transitions = TransitionTimeline::default();
    let mut animations = AnimationTimeline::default();
    let start = Instant::now();
    close(opacity(&sample(&tree, &mut transitions, &mut animations, start)), 0.0);
    close(opacity(&sample(&tree, &mut transitions, &mut animations, start + Duration::from_millis(80))), 0.0);
    tree.replay(&parse_ops("y\x1f2\x1fanimation-play-state\x1frunning"));
    close(opacity(&sample(&tree, &mut transitions, &mut animations, start + Duration::from_millis(80))), 0.0);
    close(opacity(&sample(&tree, &mut transitions, &mut animations, start + Duration::from_millis(130))), 0.5);
    close(opacity(&sample(&tree, &mut transitions, &mut animations, start + Duration::from_millis(180))), 1.0);
}

#[test]
fn later_animations_override_earlier_and_missing_endpoints_use_base_values() {
    let table = "@spin\t0\topacity\t0\n@spin\t10000\topacity\t1\n@fade\t0\topacity\t0.25\n@fade\t10000\topacity\t0.75\n";
    let tree = animated("spin 100ms linear, fade 100ms linear", table);
    let mut transitions = TransitionTimeline::default();
    let mut animations = AnimationTimeline::default();
    let start = Instant::now();
    sample(&tree, &mut transitions, &mut animations, start);
    close_reason(opacity(&sample(&tree, &mut transitions, &mut animations, start + Duration::from_millis(25))), 0.375,
        "the last ordinal wins for a conflicting property");
    let single = animated("half 100ms linear", "@half\t5000\topacity\t0.2\n");
    let mut animations = AnimationTimeline::default();
    sample(&single, &mut transitions, &mut animations, start);
    close_reason(opacity(&sample(&single, &mut transitions, &mut animations, start + Duration::from_millis(50))), 0.2, "missing 0% interpolates from the base value");
    close_reason(opacity(&sample(&single, &mut transitions, &mut animations, start + Duration::from_millis(100))), 1.0, "missing 100% interpolates to the base value");
}

#[test]
fn animation_name_none_and_unknown_names_never_run_or_reseed() {
    let mut tree = animated("none 100ms linear", SPIN);
    let mut transitions = TransitionTimeline::default();
    let mut animations = AnimationTimeline::default();
    let start = Instant::now();
    close(opacity(&sample(&tree, &mut transitions, &mut animations, start + Duration::from_millis(50))), 1.0);
    assert!(events(&mut animations).is_empty());
    tree.replay(&parse_ops("y\x1f2\x1fanimation\x1fmissing 100ms linear"));
    close(opacity(&sample(&tree, &mut transitions, &mut animations, start + Duration::from_millis(60))), 1.0);
    assert!(events(&mut animations).is_empty());
    tree.replay(&parse_ops("y\x1f2\x1fanimation\x1fspin 100ms linear"));
    // The animation starts when the declaration first takes effect, so this
    // frame is its t=0 (opacity 0), and half-way is reached one half later.
    close(opacity(&sample(&tree, &mut transitions, &mut animations, start + Duration::from_millis(60))), 0.0);
    close(opacity(&sample(&tree, &mut transitions, &mut animations, start + Duration::from_millis(110))), 0.5);
}

fn events(animations: &mut AnimationTimeline) -> Vec<(u32, &'static str, String, u64)> {
    animations.take_events().into_iter().map(|event| (event.id, event.kind, event.animation_name,
        (event.elapsed_time * 1000.0).round() as u64)).collect()
}


#[test]
fn animation_shorthand_classifies_times_numbers_keywords_and_names() {
    let mut style = Style::default();
    assert!(style.apply("animation", "spin 2s linear -50ms 3 reverse forwards paused, pulse .4s ease-in 2 alternate both running"));
    let a = &style.animation;
    assert_eq!(a.names, ["spin", "pulse"]);
    assert_eq!(a.durations_ms, [2000.0, 400.0]);
    assert_eq!(a.delays_ms, [-50.0, 0.0]);
    assert_eq!(a.easings, [crabpad_runtime::vline::animation::Easing::parse("linear").unwrap(),
        crabpad_runtime::vline::animation::Easing::parse("ease-in").unwrap()]);
    assert_eq!(a.iterations, [3.0, 2.0]);
    assert_eq!(a.directions, [Direction::Reverse, Direction::Alternate]);
    assert_eq!(a.fill_modes, [FillMode::Forwards, FillMode::Both]);
    assert_eq!(a.play_states, [PlayState::Paused, PlayState::Running]);
    assert_ne!(style, Style::default(), "animation declarations must retain state");
}

#[test]
fn animation_zero_count_infinite_and_iteration_bounds_hold() {
    let mut style = Style::default();
    assert!(style.apply("animation", "spin 0 1s, pulse infinite"));
    let a = &style.animation;
    assert_eq!(a.durations_ms, [1000.0, 0.0]);
    assert_eq!(a.iterations, [0.0, f64::INFINITY]);
    assert!(style.apply("animation", "spin 86400s"));
    assert!(style.apply("animation-iteration-count", "1000000"));
    let good = style.clone();
    for (key, value) in [("animation", "spin 86400.001s"), ("animation", "spin 1000000s"), ("animation", "spin 1s -86400.001s"),
        ("animation-iteration-count", "1000001"), ("animation-iteration-count", "-1"),
        ("animation-iteration-count", "NaN"), ("animation-iteration-count", "Infinity"),
        ("animation", "spin 1s junk"), ("animation", "spin 1s ease linear"),
        ("animation", "spin spin"), ("animation-name", "inherit,none"), ("animation-name", "1bad"),
        ("animation-direction", "junk"), ("animation-fill-mode", "junk"), ("animation-play-state", "junk"),
        ("animation-duration", "1"), ("animation-delay", "NaNs"), ("animation", "opacity -1s")] {
        assert!(!style.apply(key, value), "invalid accepted: {key}: {value}");
        assert_eq!(style, good, "invalid declaration must not clobber: {key}: {value}");
    }
    assert!(style.apply("animation", "none"));
    assert_eq!(style.animation.names, ["none"]);
    assert!(style.apply("animation-name", "none"));
    assert_eq!(style.animation.names, ["none"]);
    assert!(style.apply("animation-name", "spin, pulse"));
    assert_eq!(style.animation.names, ["spin", "pulse"]);
}

#[test]
fn animation_longhands_lists_cycle_and_css_wide_keywords_reset() {
    let mut style = Style::default();
    for (key, value) in [("animation-name", "a, b, c"), ("animation-duration", "1s, 2s"),
        ("animation-delay", "-10ms, 5ms, 0s"), ("animation-timing-function", "linear, steps(2, jump-none)"),
        ("animation-iteration-count", "2, infinite, 0"), ("animation-direction", "reverse, alternate, alternate-reverse"),
        ("animation-fill-mode", "forwards, backwards, both"), ("animation-play-state", "paused, running, running")] {
        assert!(style.apply(key, value), "{key}");
    }
    assert_eq!(style.animation.names, ["a", "b", "c"]);
    assert_eq!(style.animation.durations_ms, [1000.0, 2000.0], "lists stay as declared; cycling happens at use");
    assert_eq!(style.animation.iterations, [2.0, f64::INFINITY, 0.0]);
    assert!(style.apply("animation-play-state", "inherit"));
    assert!(style.apply("animation", "initial"));
    assert_eq!(style.animation, Style::default().animation, "initial resets all longhands");
    let mut timing = Style::default();
    timing.apply("animation", "spin 250ms linear -100ms");
    let physical = timing.clone();
    assert_eq!(physical, timing, "DPI never scales animation times");
}

#[test]
fn animation_timing_is_not_scaled_by_dpi_and_inline_removal_keeps_the_shorthand() {
    let mut style = Style::default();
    assert!(style.apply("animation", "spin 1s ease"));
    assert!(style.apply("animation-name", "unset"));
    assert_eq!(style.animation.names, Style::default().animation.names);
    assert_eq!(style.animation.durations_ms, [1000.0], "unset on one longhand keeps the others");
}

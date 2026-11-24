use std::time::{Duration, Instant};
use crabpad_runtime::vline::{Tree, StyleSet, parse_ops, sheet::ThemeKind};
use crabpad_runtime::vline::animation::{AnimationTimeline, TransitionTimeline};

const FRAMES: &str = "@pulse\t0\topacity\t0\n@pulse\t10000\topacity\t1\n@other\t0\topacity\t0\n@other\t10000\topacity\t1\n";

struct Fixture {
    tree: Tree,
    transitions: TransitionTimeline,
    animations: AnimationTimeline,
    start: Instant,
}
impl Fixture {
    fn new(css: &str) -> Self {
        let mut tree = Tree::new();
        tree.styles = StyleSet::new("", "", FRAMES, "");
        tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fopacity\x1f0.6"));
        tree.replay(&parse_ops(&format!("y\x1f2\x1fanimation\x1f{css}")));
        Self { tree, transitions: Default::default(), animations: Default::default(), start: Instant::now() }
    }
    fn patch(&mut self, key: &str, value: &str) { self.tree.replay(&parse_ops(&format!("y\x1f2\x1f{key}\x1f{value}"))); }
    fn frame(&mut self, ms: u64) -> f32 {
        let mut tree = self.tree.clone();
        tree.resolve_native_styles_scaled_vars_state_at(ThemeKind::Light, 300.0, 200.0, 1.0,
            &Default::default(), Default::default(), &mut self.transitions, &mut self.animations,
            self.start + Duration::from_millis(ms));
        tree.get(2).unwrap().style.opacity.unwrap_or(1.0)
    }
    fn events(&mut self) -> Vec<(String, &'static str, u64)> {
        self.animations.take_events().into_iter().map(|event| (event.animation_name, event.kind,
            (event.elapsed_time * 1000.0).round() as u64)).collect()
    }
}
fn close(actual: f32, expected: f32) { assert!((actual - expected).abs() < 0.0001, "actual={actual} expected={expected}"); }

#[test]
fn positive_delay_schedules_the_start_without_running_frames_early() {
    let mut f = Fixture::new("pulse 100ms linear 50ms");
    close(f.frame(0), 0.6);
    assert_eq!(f.animations.deadline(), Some(f.start + Duration::from_millis(50)));
    assert!(f.events().is_empty());
    close(f.frame(49), 0.6);
    assert!(f.events().is_empty());
    close(f.frame(50), 0.0);
    assert_eq!(f.events(), [("pulse".into(), "animationstart", 0)]);
    close(f.frame(100), 0.5);
    close(f.frame(150), 0.6);
    assert_eq!(f.events(), [("pulse".into(), "animationend", 100)]);
    assert_eq!(f.animations.deadline(), None);
}

#[test]
fn zero_duration_still_waits_for_its_positive_delay() {
    let mut f = Fixture::new("pulse 0ms linear 50ms forwards");
    close(f.frame(0), 0.6);
    assert!(f.events().is_empty());
    assert_eq!(f.animations.deadline(), Some(f.start + Duration::from_millis(50)));
    close(f.frame(49), 0.6);
    close(f.frame(50), 1.0);
    assert_eq!(f.events(), [("pulse".into(), "animationstart", 0), ("pulse".into(), "animationend", 0)]);
    assert_eq!(f.animations.deadline(), None);
}

#[test]
fn display_none_ancestor_cancels_descendant_animation_and_reappearance_reseeds() {
    let mut f = Fixture::new("pulse 100ms linear infinite");
    f.frame(0); f.events(); f.frame(40);
    f.tree.replay(&parse_ops("y\x1f1\x1fdisplay\x1fnone"));
    f.frame(40);
    assert_eq!(f.events(), [("pulse".into(), "animationcancel", 40)]);
    assert_eq!(f.animations.deadline(), None);
    f.frame(80);
    assert!(f.events().is_empty());
    f.tree.replay(&parse_ops("y\x1f1\x1fdisplay\x1fblock"));
    close(f.frame(90), 0.0);
    assert_eq!(f.events(), [("pulse".into(), "animationstart", 0)]);
    close(f.frame(140), 0.5);
}

#[test]
fn forwards_fill_stops_at_the_fractional_iteration_position() {
    for (css, end, expected) in [("pulse 100ms linear 2.5 forwards", 250, 0.5),
        ("pulse 100ms linear 2.25 reverse forwards", 225, 0.75),
        ("pulse 100ms linear 1.25 alternate forwards", 125, 0.75),
        ("pulse 100ms linear 1.25 alternate-reverse forwards", 125, 0.25)] {
        let mut f = Fixture::new(css);
        f.frame(0);
        close(f.frame(end), expected);
        close(f.frame(end + 100), expected);
        assert_eq!(f.animations.deadline(), None);
    }
}

#[test]
fn iteration_elapsed_time_is_cumulative_and_late_start_uses_the_initial_negative_delay() {
    let mut f = Fixture::new("pulse 100ms linear 3 -25ms");
    f.frame(0);
    assert_eq!(f.events(), [("pulse".into(), "animationstart", 25)]);
    f.frame(75);
    assert_eq!(f.events(), [("pulse".into(), "animationiteration", 100)]);
    f.frame(175);
    assert_eq!(f.events(), [("pulse".into(), "animationiteration", 200)]);
    f.frame(275);
    assert_eq!(f.events(), [("pulse".into(), "animationend", 300)]);
    let mut delayed = Fixture::new("pulse 100ms linear 50ms");
    delayed.frame(0);
    delayed.frame(80);
    assert_eq!(delayed.events(), [("pulse".into(), "animationstart", 0)], "scheduler lateness is not a negative delay");
}

#[test]
fn parameter_updates_preserve_start_time_but_apply_the_new_timing() {
    let mut f = Fixture::new("pulse 100ms linear forwards");
    f.frame(0); f.events(); close(f.frame(50), 0.5);
    f.patch("animation-duration", "200ms");
    close(f.frame(50), 0.25);
    assert!(f.events().is_empty(), "same animation identity is updated, not restarted");
    f.patch("animation-direction", "reverse");
    close(f.frame(50), 0.75);
    f.patch("animation-delay", "25ms");
    close(f.frame(50), 0.875);
    f.patch("animation-iteration-count", "0.5");
    close(f.frame(125), 0.5);
    assert_eq!(f.animations.deadline(), None);
}

#[test]
fn unused_name_slots_cannot_reseed_a_later_ordinal_each_frame() {
    let mut f = Fixture::new("missing 100ms linear, pulse 100ms linear");
    close(f.frame(0), 0.0);
    assert_eq!(f.events(), [("pulse".into(), "animationstart", 0)]);
    close(f.frame(50), 0.5);
    assert!(f.events().is_empty());
    close(f.frame(100), 0.6);
    assert_eq!(f.events(), [("pulse".into(), "animationend", 100)]);
}

#[test]
fn reordered_names_keep_existing_animation_time_and_repeated_names_match_from_the_end() {
    let mut f = Fixture::new("pulse 100ms linear, other 200ms linear");
    f.frame(0); f.events(); f.frame(50);
    f.patch("animation", "other 200ms linear, pulse 100ms linear");
    close(f.frame(50), 0.5);
    assert!(f.events().is_empty(), "reordering names must not emit cancel/start");
    let mut repeated = Fixture::new("pulse 100ms linear");
    repeated.frame(0); repeated.events(); repeated.frame(50);
    repeated.patch("animation", "pulse 100ms linear, pulse 100ms linear");
    close(repeated.frame(50), 0.5, );
    assert_eq!(repeated.events(), [("pulse".into(), "animationstart", 0)], "only the new unmatched ordinal starts");
}

#[test]
fn invalid_animation_longhand_cannot_reset_a_previous_valid_inline_animation() {
    let mut f = Fixture::new("pulse 100ms linear");
    f.frame(0);
    f.patch("animation", "pulse -1s");
    close(f.frame(50), 0.5);
    let mut style = crabpad_runtime::vline::Style::default();
    assert!(!style.apply("animation-not-real", "pulse 1s"));
}

#[test]
fn shortening_and_extending_delay_reenters_event_phases_without_resetting_playback() {
    let mut f = Fixture::new("pulse 100ms linear 20ms");
    f.frame(0); f.frame(40); f.events();
    f.patch("animation-delay", "80ms");
    close(f.frame(40), 0.6);
    close(f.frame(80), 0.0);
    assert_eq!(f.events(), [("pulse".into(), "animationstart", 0)]);
    f.patch("animation-delay", "-100ms");
    close(f.frame(80), 0.6);
    assert_eq!(f.events(), [("pulse".into(), "animationend", 100)]);
}

#[test]
fn css_names_are_case_sensitive_and_none_is_an_independent_list_slot() {
    let mut f = Fixture::new("Pulse 100ms linear");
    close(f.frame(0), 0.6);
    assert!(f.events().is_empty(), "Pulse cannot resolve lowercase pulse");
    f.patch("animation", "none 100ms, pulse 100ms linear");
    close(f.frame(0), 0.0);
    close(f.frame(50), 0.5);
    let mut style = crabpad_runtime::vline::Style::default();
    assert!(style.apply("animation-name", "none, Pulse, _pulse, -pulse"));
    assert_eq!(style.animation.names, ["none", "Pulse", "_pulse", "-pulse"]);
    assert!(style.apply("animation", "Pulse 0 1s"));
    assert_eq!(style.animation.durations_ms, [1000.0]);
    assert_eq!(style.animation.iterations, [0.0], "unitless zero is an iteration count, not CSS time");
}

#[test]
fn global_visibility_pause_and_css_pause_do_not_count_hidden_time_twice() {
    let mut f = Fixture::new("pulse 100ms linear paused");
    close(f.frame(0), 0.0);
    for visible in [false] {
        f.transitions.set_visible(visible, f.start + Duration::from_millis(20));
        f.animations.set_visible(visible, f.start + Duration::from_millis(20));
    }
    close(f.frame(500), 0.0);
    f.transitions.set_visible(true, f.start + Duration::from_millis(520));
    f.animations.set_visible(true, f.start + Duration::from_millis(520));
    f.patch("animation-play-state", "running");
    close(f.frame(520), 0.0);
    close(f.frame(570), 0.5);
}

#[test]
fn frame_skips_deliver_iteration_boundaries_in_order_and_do_not_repeat_them() {
    let mut f = Fixture::new("pulse 100ms linear 4");
    f.frame(0); f.events();
    f.frame(350);
    assert_eq!(f.events(), [("pulse".into(), "animationiteration", 100),
        ("pulse".into(), "animationiteration", 200), ("pulse".into(), "animationiteration", 300)]);
    f.frame(350);
    assert!(f.events().is_empty());
    f.frame(400);
    assert_eq!(f.events(), [("pulse".into(), "animationend", 400)]);
}

#[test]
fn explicit_definition_boundaries_replace_instead_of_merging_and_empty_rules_clear() {
    for (table, expected) in [("@keyframes\tpulse\n@pulse\t0\topacity\t0\n@pulse\t10000\topacity\t1\n@keyframes\tpulse\n@pulse\t10000\topacity\t.2\n", 0.4),
        ("@keyframes\tpulse\n@pulse\t10000\topacity\t1\n@keyframes\tpulse\n", 0.6)] {
        let mut f = Fixture::new("pulse 100ms linear");
        f.tree.styles = StyleSet::new("", "", table, "");
        f.frame(0);
        close(f.frame(50), expected);
    }
}

#[test]
fn malformed_keyframe_stop_rows_do_not_turn_invalid_values_into_default_animation_values() {
    let mut f = Fixture::new("pulse 100ms linear");
    f.tree.styles = StyleSet::new("", "", "@pulse\t0\topacity\tgarbage\n@pulse\t10000\topacity\t1\n", "");
    close(f.frame(0), 0.6);
    close(f.frame(50), 0.8);
}

#[test]
fn each_keyframe_segment_uses_its_own_declared_easing() {
    let mut f = Fixture::new("pulse 100ms linear");
    f.tree.styles = StyleSet::new("", "", "@pulse\t0\topacity\t0\tanimation-timing-function\tsteps(1, end)\n@pulse\t5000\topacity\t.5\tanimation-timing-function\tlinear\n@pulse\t10000\topacity\t1\n", "");
    f.frame(0);
    close(f.frame(25), 0.0);
    close(f.frame(50), 0.5);
    close(f.frame(75), 0.75);
}

#[test]
fn keyframe_variables_are_resolved_per_element_and_updates_do_not_restart_playback() {
    let mut f = Fixture::new("pulse 100ms linear forwards");
    f.tree.styles = StyleSet::new("", "", "@pulse\t0\topacity\tvar(--alpha, .8)\n@pulse\t10000\topacity\t0\n", "");
    f.tree.replay(&parse_ops("y\x1f1\x1f--alpha\x1f.6\x1ec\x1f3\x1fdiv\x1ei\x1f3\x1f1\x1f-\x1ey\x1f3\x1fanimation\x1fpulse 100ms linear forwards\x1ey\x1f3\x1f--alpha\x1f.2"));
    close(f.frame(0), 0.6);
    f.events();
    let mut tree = f.tree.clone();
    tree.resolve_native_styles_scaled_vars_state_at(ThemeKind::Light, 300.0, 200.0, 1.0,
        &Default::default(), Default::default(), &mut f.transitions, &mut f.animations,
        f.start + Duration::from_millis(50));
    close(tree.get(2).unwrap().style.opacity.unwrap(), 0.3);
    close(tree.get(3).unwrap().style.opacity.unwrap(), 0.1);
    assert!(f.events().is_empty(), "per-element evaluation must not reseed either instance");
    f.patch("--alpha", ".4");
    close(f.frame(50), 0.2);
    assert!(f.events().is_empty(), "variable updates resample the existing playback position");
    f.patch("--alpha", "");
    close(f.frame(50), 0.3, );
    f.tree.replay(&parse_ops("y\x1f1\x1f--alpha\x1f"));
    close(f.frame(50), 0.4);
    assert!(f.events().is_empty());
}

#[test]
fn missing_keyframe_variables_preserve_underlying_values_instead_of_defaulting() {
    let mut f = Fixture::new("pulse 100ms linear");
    f.tree.styles = StyleSet::new("", "", "@pulse\t0\topacity\tvar(--missing)\n@pulse\t10000\topacity\t0\n", "");
    close(f.frame(0), 0.6);
    close(f.frame(50), 0.3);
    f.patch("--missing", ".2");
    close(f.frame(50), 0.1);
}

#[test]
fn keyframe_easing_variables_use_the_same_instance_environment_as_values() {
    let mut f = Fixture::new("pulse 100ms linear");
    f.tree.styles = StyleSet::new("", "", "@pulse\t0\topacity\t0\tanimation-timing-function\tvar(--curve, linear)\n@pulse\t10000\topacity\t1\n", "");
    f.patch("--curve", "steps(1, end)");
    close(f.frame(0), 0.0);
    close(f.frame(50), 0.0);
    f.patch("--curve", "linear");
    close(f.frame(50), 0.5);
}

use crabpad_runtime::vline::{Style, Tree, parse_ops, sheet::ThemeKind};
use crabpad_runtime::vline::animation::Easing;

#[test]
fn easing_samples_use_curve_x_inversion_and_correct_step_jumps() {
    let close = |actual: f64, expected: f64| assert!((actual - expected).abs() < 0.00001, "actual={actual} expected={expected}");
    close(Easing::parse("linear").unwrap().value(0.25), 0.25);
    close(Easing::parse("ease").unwrap().value(0.5), 0.8024033876);
    close(Easing::parse("ease-in-out").unwrap().value(0.5), 0.5);
    close(Easing::parse("cubic-bezier(.5,0,.5,1)").unwrap().value(0.5), 0.5);
    assert!(Easing::parse("cubic-bezier(.25,2,.75,2)").unwrap().value(0.5) > 1.0, "legal y overshoot cannot be clamped like x");
    for (name, t, expected) in [("steps(4, end)", 0.249, 0.0), ("steps(4, end)", 0.25, 0.25),
        ("steps(4, start)", 0.0, 0.25), ("steps(4, start)", 1.0, 1.0),
        ("steps(4, jump-none)", 0.5, 2.0 / 3.0), ("steps(4, jump-both)", 0.5, 0.6),
        ("step-start", 0.0, 1.0), ("step-end", 0.9, 0.0), ("step-end", 1.0, 1.0)] {
        close(Easing::parse(name).unwrap().value(t), expected);
    }
}

#[test]
fn transition_shorthand_is_real_style_state_not_a_recognized_noop() {
    let mut style = Style::default();
    assert!(style.apply("transition", "opacity 200ms linear 50ms, background-color .4s ease-out"));
    assert_ne!(style, Style::default(), "transition declarations must retain timing and property state");
    let first = style.clone();
    assert!(style.apply("transition", "opacity 900ms steps(3, end)"));
    assert_ne!(style, first, "different timing cannot collapse to the same state");
    assert!(style.apply("transition", "initial"));
    assert_eq!(style, Style::default(), "initial resets all shorthand components");
}

#[test]
fn transition_longhands_parse_lists_and_bad_values_preserve_last_valid_declaration() {
    let mut style = Style::default();
    for (key, value) in [("transition-property", "opacity, color"), ("transition-duration", "200ms, .5s"),
        ("transition-delay", "-50ms, 10ms"), ("transition-timing-function", "cubic-bezier(.2,-.5,.7,1.2), steps(4, jump-none)")] {
        let before = style.clone();
        assert!(style.apply(key, value), "missing {key}");
        assert_ne!(style, before, "{key} must affect computed state");
    }
    let good = style.clone();
    for (key, value) in [("transition", "opacity -1s"), ("transition", "opacity 1s, none"),
        ("transition-duration", "1"), ("transition-duration", "NaNs"), ("transition-duration", "-1ms"),
        ("transition-delay", "Infinityms"), ("transition-property", "opacity,,color"),
        ("transition-timing-function", "cubic-bezier(2,0,.5,1)"), ("transition-timing-function", "steps(0)"),
        ("transition-timing-function", "steps(1, jump-none)"), ("transition", "opacity 1s linear junk"),
        ("transition", "opacity 1s ease ease-in"), ("transition", "opacity 1s 2s 3s")] {
        assert!(!style.apply(key, value), "invalid declaration accepted: {key}: {value}");
        assert_eq!(style, good, "invalid declaration must not clobber previous transition: {key}: {value}");
    }
}

#[test]
fn transition_timing_is_not_scaled_by_dpi_and_none_clears_every_component() {
    let mut logical = Style::default();
    logical.apply("transition", "opacity 250ms linear -100ms");
    let mut physical = logical.clone();
    physical.scale_all(2.0);
    assert_eq!(physical, logical, "DPI only scales CSS lengths, never times or easing");
    assert!(physical.apply("transition", "none"));
    assert_ne!(physical, logical, "none must disable the previous transition set");
}

#[test]
fn transition_explicit_inheritance_is_per_longhand_and_never_implicit() {
    let mut tree = Tree::new();
    tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ec\x1f3\x1fdiv\x1ei\x1f3\x1f1\x1f-\x1ec\x1f4\x1fdiv\x1ei\x1f4\x1f1\x1f-"));
    tree.replay(&parse_ops("y\x1f1\x1ftransition\x1fopacity .5s linear -50ms, color .8s ease-in 10ms\x1ey\x1f2\x1ftransition\x1finherit\x1ey\x1f3\x1ftransition-duration\x1finherit"));
    tree.resolve_native_styles_scaled(ThemeKind::Light, 300.0, 200.0, 2.0);
    let parent = &tree.get(1).unwrap().style.transition;
    assert_eq!(&tree.get(2).unwrap().style.transition, parent);
    let partial = &tree.get(3).unwrap().style.transition;
    assert_eq!(partial.durations_ms, [500.0, 800.0]);
    assert_eq!(partial.properties, ["all"]);
    assert_eq!(partial.delays_ms, [0.0]);
    assert_eq!(tree.get(4).unwrap().style.transition, Style::default().transition);
    tree.replay(&parse_ops("y\x1f2\x1ftransition-delay\x1funset\x1ey\x1f1\x1ftransition-duration\x1f.9s"));
    tree.resolve_native_styles(ThemeKind::Light, 300.0, 200.0);
    assert_eq!(tree.get(2).unwrap().style.transition.durations_ms, [900.0]);
    assert_eq!(tree.get(2).unwrap().style.transition.delays_ms, [0.0]);
    assert_eq!(tree.get(3).unwrap().style.transition.durations_ms, [900.0]);
}

#[test]
fn invalid_inline_transition_keeps_last_valid_declaration_after_resolve() {
    let mut tree = Tree::new();
    tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1ftransition\x1fopacity 100ms linear"));
    tree.resolve_native_styles(ThemeKind::Light, 300.0, 200.0);
    let previous = tree.get(2).unwrap().style.transition.clone();
    tree.replay(&parse_ops("y\x1f2\x1ftransition\x1fopacity -100ms"));
    tree.resolve_native_styles(ThemeKind::Light, 300.0, 200.0);
    assert_eq!(tree.get(2).unwrap().style.transition, previous, "invalid inline shorthand must not erase a valid declaration");
    tree.replay(&parse_ops("y\x1f2\x1ftransition-duration\x1f200ms\x1ey\x1f2\x1ftransition-duration\x1f2px"));
    tree.resolve_native_styles(ThemeKind::Light, 300.0, 200.0);
    assert_eq!(tree.get(2).unwrap().style.transition.durations_ms, [200.0]);
    tree.replay(&parse_ops("y\x1f2\x1ftransition-duration\x1f-"));
    tree.resolve_native_styles(ThemeKind::Light, 300.0, 200.0);
    assert_eq!(tree.get(2).unwrap().style.transition, previous, "removing a longhand still exposes the shorthand");
}

#[test]
fn none_in_single_transition_keeps_timing_but_cannot_mix_with_other_properties() {
    let mut style = Style::default();
    assert!(style.apply("transition", "none 100ms linear -20ms"));
    assert_eq!(style.transition.properties, ["none"]);
    assert_eq!(style.transition.durations_ms, [100.0]);
    assert_eq!(style.transition.delays_ms, [-20.0]);
    let good = style.clone();
    for value in ["none 100ms, opacity 100ms", "opacity 100ms, none 100ms"] {
        assert!(!style.apply("transition", value));
        assert_eq!(style, good);
    }
}

#[test]
fn transition_limits_accept_the_boundary_and_reject_oversize_without_clobbering() {
    let mut style = Style::default();
    let valid = vec!["opacity 86400s linear -86400s"; 32].join(",");
    assert!(style.apply("transition", &valid));
    assert_eq!(style.transition.properties.len(), 32);
    let good = style.clone();
    for value in [vec!["opacity 1s"; 33].join(","), "opacity 86400.001s".into(),
        "opacity 1s -86400.001s".into(), format!("{} 1s", "x".repeat(8192))] {
        assert!(!style.apply("transition", &value), "accepted oversized declaration of {} bytes", value.len());
        assert_eq!(style, good);
    }
    assert!(style.apply("transition-property", &"x".repeat(8192)));
    let good = style.clone();
    assert!(!style.apply("transition-property", &"x".repeat(8193)));
    assert_eq!(style, good);
}

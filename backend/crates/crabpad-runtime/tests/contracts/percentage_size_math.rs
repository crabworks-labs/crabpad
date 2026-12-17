use crabpad_runtime::vline::{Tree, VLayout, parse_ops, sheet::ThemeKind};

#[test]
fn min_max_clamp_percentage_sizes_use_the_real_containing_content_box_and_reflow() {
    for dpi in [1.0, 1.5, 2.0] {
        for (parent, expected_min, expected_max, expected_clamp) in [(200.0, 100.0, 100.0, 100.0), (400.0, 120.0, 200.0, 160.0)] {
            let mut tree = Tree::new();
            tree.replay(&parse_ops(concat!(
                "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1e",
                "y\x1f2\x1fdisplay\x1fblock\x1ey\x1f2\x1fheight\x1f220px\x1e",
                "c\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-\x1ey\x1f3\x1fwidth\x1fmin(120px, 50%)\x1ey\x1f3\x1fheight\x1f20px\x1e",
                "c\x1f4\x1fdiv\x1ei\x1f4\x1f2\x1f-\x1ey\x1f4\x1fwidth\x1fmax(80px, 50%)\x1ey\x1f4\x1fheight\x1f20px\x1e",
                "c\x1f5\x1fdiv\x1ei\x1f5\x1f2\x1f-\x1ey\x1f5\x1fwidth\x1fclamp(60px, 50%, 160px)\x1ey\x1f5\x1fheight\x1f20px",
            )));
            tree.replay(&parse_ops(&format!("y\x1f2\x1fwidth\x1f{parent}px")));
            tree.resolve_native_styles_scaled(ThemeKind::Light, 800.0, 400.0, dpi);
            let layout = VLayout::build(&tree, 800.0*dpi, 400.0*dpi).unwrap();
            for (id, expected) in [(3, expected_min), (4, expected_max), (5, expected_clamp)] {
                assert!((layout.rects[&id].w - expected*dpi).abs() <= 1.0,
                    "percentage math must use parent, not viewport: id={id} dpi={dpi} parent={parent} actual={:?} expected={}", layout.rects[&id], expected*dpi);
            }
        }
    }
}

#[test]
fn percentage_math_min_max_constraints_and_author_stylesheet_use_the_same_container() {
    for dpi in [1.0, 1.5, 2.0] {
        let mut tree = Tree::new();
        tree.styles = crabpad_runtime::vline::cssrules::StyleSet::new("", "",
            "1000\t,,,target,,,\twidth\tmin(150px, 50%)\theight\tclamp(30px, 50%, 80px)\n", "");
        tree.replay(&parse_ops(concat!(
            "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fwidth\x1f200px\x1ey\x1f2\x1fheight\x1f100px\x1ey\x1f2\x1fdisplay\x1fblock\x1e",
            "c\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-\x1ep\x1f3\x1fclass\x1ftarget\x1e",
            "c\x1f4\x1fdiv\x1ei\x1f4\x1f2\x1f-\x1ey\x1f4\x1fwidth\x1f10px\x1ey\x1f4\x1fheight\x1f20px\x1ey\x1f4\x1fmin-width\x1fmax(40px, 50%)\x1e",
            "c\x1f5\x1fdiv\x1ei\x1f5\x1f2\x1f-\x1ey\x1f5\x1fwidth\x1f190px\x1ey\x1f5\x1fheight\x1f20px\x1ey\x1f5\x1fmax-width\x1fmin(150px, 50%)",
        )));
        tree.resolve_native_styles_scaled(ThemeKind::Light, 800.0, 400.0, dpi);
        let layout = VLayout::build(&tree, 800.0*dpi, 400.0*dpi).unwrap();
        assert_eq!(layout.rects[&3].w, 100.0*dpi, "stylesheet percentage expression is not dropped or reduced using the viewport");
        assert_eq!(layout.rects[&3].h, 50.0*dpi, "height uses the 100px containing content height");
        assert_eq!(layout.rects[&4].w, 100.0*dpi, "minimum width math participates in layout constraints");
        assert_eq!(layout.rects[&5].w, 100.0*dpi, "maximum width math participates in layout constraints");
    }
}

#[test]
fn invalid_and_oversized_math_preserves_the_previous_valid_size() {
    use crabpad_runtime::vline::Style;
    let mut style = Style::default();
    assert!(style.apply("width", "min(150px, 50%)"));
    for value in ["min()", "min(1fr, 50%)", "clamp(10px, 20px)", "max(NaNpx, 50%)", "min(40px, calc(100% / 2))"] {
        let before = style.clone();
        assert!(!style.apply("width", value), "invalid size expression must fail: {value}");
        assert_eq!(style, before, "invalid math cannot discard the previous valid width");
    }
    let deeply_nested = format!("{}10px{}", "min(".repeat(20), ", 20px)".repeat(20));
    let before = style.clone();
    assert!(!style.apply("width", &deeply_nested), "math recursion is bounded");
    assert_eq!(style, before);
}

#[test]
fn math_size_transitions_sample_before_layout_and_keep_expression_targets() {
    use crabpad_runtime::vline::animation::{AnimationTimeline, TransitionTimeline};
    use std::time::{Duration, Instant};
    for dpi in [1.0, 1.5, 2.0] {
        let mut tree = Tree::new();
        tree.replay(&parse_ops(concat!(
            "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fwidth\x1f200px\x1ey\x1f2\x1fheight\x1f100px\x1e",
            "c\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-\x1ey\x1f3\x1fwidth\x1fmin(160px, 20%)\x1ey\x1f3\x1fheight\x1f20px\x1ey\x1f3\x1ftransition\x1fwidth 100ms linear",
        )));
        let mut transitions = TransitionTimeline::default();
        let mut animations = AnimationTimeline::default();
        let start = Instant::now();
        let mut frame = tree.clone();
        frame.resolve_native_styles_scaled_vars_state_at(ThemeKind::Light, 800.0, 400.0, dpi, &Default::default(), Default::default(),
            &mut transitions, &mut animations, start);
        tree.replay(&parse_ops("y\x1f3\x1fwidth\x1fmin(160px, 80%)"));
        for (ms, expected) in [(0, 40.0), (50, 100.0), (100, 160.0)] {
            let mut frame = tree.clone();
            frame.resolve_native_styles_scaled_vars_state_at(ThemeKind::Light, 800.0, 400.0, dpi, &Default::default(), Default::default(),
                &mut transitions, &mut animations, start + Duration::from_millis(ms));
            let layout = VLayout::build(&frame, 800.0*dpi, 400.0*dpi).unwrap();
            assert_eq!(layout.rects[&3].w, expected*dpi, "math transition dpi={dpi} ms={ms}");
        }
        assert_eq!(transitions.deadline(), None);
        assert_eq!(tree.get(3).unwrap().inline_style.iter().find(|(key, _)| key == "width").unwrap().1, "min(160px, 80%)");
    }
}

#[test]
fn math_motion_mixes_used_endpoint_lengths_across_a_min_branch_change() {
    use crabpad_runtime::vline::animation::{AnimationTimeline, TransitionTimeline};
    use std::time::{Duration, Instant};
    for dpi in [1.0, 1.5, 2.0] {
        let mut tree = Tree::new();
        tree.replay(&parse_ops(concat!(
            "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fwidth\x1f400px\x1ey\x1f2\x1fheight\x1f100px\x1e",
            "c\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-\x1ey\x1f3\x1fwidth\x1fmin(160px, 20%)\x1ey\x1f3\x1fheight\x1f20px\x1ey\x1f3\x1ftransition\x1fwidth 100ms linear",
        )));
        let mut transitions = TransitionTimeline::default();
        let mut animations = AnimationTimeline::default();
        let start = Instant::now();
        let mut frame = tree.clone();
        frame.resolve_native_styles_scaled_vars_state_at(ThemeKind::Light, 800.0, 400.0, dpi,
            &Default::default(), Default::default(), &mut transitions, &mut animations, start);
        tree.replay(&parse_ops("y\x1f3\x1fwidth\x1fmin(160px, 80%)"));
        for (ms, expected) in [(0, 80.0), (50, 120.0), (100, 160.0)] {
            let mut frame = tree.clone();
            frame.resolve_native_styles_scaled_vars_state_at(ThemeKind::Light, 800.0, 400.0, dpi,
                &Default::default(), Default::default(), &mut transitions, &mut animations,
                start + Duration::from_millis(ms));
            let layout = VLayout::build(&frame, 800.0*dpi, 400.0*dpi).unwrap();
            assert_eq!(layout.rects[&3].w, expected*dpi,
                "mix the used lengths 80→160, not min(160px, mixed percentage): dpi={dpi} ms={ms}");
        }
    }
}

#[test]
fn math_keyframes_and_numeric_endpoints_use_the_same_deferred_axis() {
    use crabpad_runtime::vline::animation::{AnimationTimeline, TransitionTimeline};
    use std::time::{Duration, Instant};
    for dpi in [1.0, 1.5, 2.0] {
        let mut tree = Tree::new();
        tree.styles = crabpad_runtime::vline::cssrules::StyleSet::new("", "",
            "@keyframes\tresize\n@resize\t0\twidth\t40px\n@resize\t10000\twidth\tmin(160px, 80%)\n", "");
        tree.replay(&parse_ops(concat!(
            "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fwidth\x1f200px\x1ey\x1f2\x1fheight\x1f100px\x1e",
            "c\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-\x1ey\x1f3\x1fheight\x1f20px\x1ey\x1f3\x1fanimation\x1fresize 100ms linear forwards",
        )));
        let mut transitions = TransitionTimeline::default();
        let mut animations = AnimationTimeline::default();
        let start = Instant::now();
        for (ms, expected) in [(0, 40.0), (50, 100.0), (100, 160.0)] {
            let mut frame = tree.clone();
            frame.resolve_native_styles_scaled_vars_state_at(ThemeKind::Light, 800.0, 400.0, dpi,
                &Default::default(), Default::default(), &mut transitions, &mut animations,
                start + Duration::from_millis(ms));
            let layout = VLayout::build(&frame, 800.0*dpi, 400.0*dpi).unwrap();
            assert_eq!(layout.rects[&3].w, expected*dpi, "keyframe numeric/math mix dpi={dpi} ms={ms}");
        }
        assert_eq!(animations.deadline(), None);
    }
}

#[test]
fn positioned_size_math_skips_static_ancestors_and_uses_viewport_for_fixed() {
    for dpi in [1.0, 1.5, 2.0] {
        let mut tree = Tree::new();
        tree.replay(&parse_ops(concat!(
            "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fposition\x1frelative\x1ey\x1f2\x1fwidth\x1f300px\x1ey\x1f2\x1fheight\x1f150px\x1e",
            "c\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-\x1ey\x1f3\x1fwidth\x1f100px\x1ey\x1f3\x1fheight\x1f40px\x1e",
            "c\x1f4\x1fdiv\x1ei\x1f4\x1f3\x1f-\x1ey\x1f4\x1fposition\x1fabsolute\x1ey\x1f4\x1fleft\x1f0\x1ey\x1f4\x1fwidth\x1fmin(200px, 50%)\x1ey\x1f4\x1fheight\x1f20px\x1e",
            "c\x1f5\x1fdiv\x1ei\x1f5\x1f3\x1f-\x1ey\x1f5\x1fposition\x1ffixed\x1ey\x1f5\x1fleft\x1f0\x1ey\x1f5\x1fwidth\x1fmin(500px, 50%)\x1ey\x1f5\x1fheight\x1f20px",
        )));
        tree.resolve_native_styles_scaled(ThemeKind::Light, 800.0, 400.0, dpi);
        let layout = VLayout::build(&tree, 800.0*dpi, 400.0*dpi).unwrap();
        assert_eq!(layout.rects[&4].w, 150.0*dpi, "absolute math uses the positioned 300px ancestor");
        assert_eq!(layout.rects[&5].w, 400.0*dpi, "untransformed fixed math uses the 800px viewport");
    }
}

#[test]
fn calc_minimum_and_maximum_sizes_do_not_silently_become_auto() {
    for dpi in [1.0, 1.5, 2.0] {
        let mut tree = Tree::new();
        tree.replay(&parse_ops(concat!(
            "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fdisplay\x1fblock\x1ey\x1f2\x1fwidth\x1f200px\x1ey\x1f2\x1fheight\x1f100px\x1e",
            "c\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-\x1ey\x1f3\x1fwidth\x1f10px\x1ey\x1f3\x1fheight\x1f20px\x1ey\x1f3\x1fmin-width\x1fcalc(50% + 10px)\x1e",
            "c\x1f4\x1fdiv\x1ei\x1f4\x1f2\x1f-\x1ey\x1f4\x1fwidth\x1f190px\x1ey\x1f4\x1fheight\x1f20px\x1ey\x1f4\x1fmax-width\x1fcalc(50% - 10px)",
        )));
        tree.resolve_native_styles_scaled(ThemeKind::Light, 800.0, 400.0, dpi);
        let layout = VLayout::build(&tree, 800.0*dpi, 400.0*dpi).unwrap();
        assert_eq!(layout.rects[&3].w, 110.0*dpi);
        assert_eq!(layout.rects[&4].w, 90.0*dpi);
    }
}

#[test]
fn nested_percentage_math_supports_affine_calc_and_minimum_wins_when_clamp_bounds_cross() {
    for dpi in [1.0, 1.5, 2.0] {
        let mut tree = Tree::new();
        tree.replay(&parse_ops(concat!(
            "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fwidth\x1f200px\x1ey\x1f2\x1fheight\x1f200px\x1ey\x1f2\x1fdisplay\x1fblock\x1e",
            "c\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-\x1ey\x1f3\x1fwidth\x1fmin(calc(100% - 20px), max(80px, 50%))\x1ey\x1f3\x1fheight\x1f20px\x1e",
            "c\x1f4\x1fdiv\x1ei\x1f4\x1f2\x1f-\x1ey\x1f4\x1fwidth\x1fclamp(150px, 50%, 100px)\x1ey\x1f4\x1fheight\x1f20px",
        )));
        tree.resolve_native_styles_scaled(ThemeKind::Light, 800.0, 400.0, dpi);
        let layout = VLayout::build(&tree, 800.0*dpi, 400.0*dpi).unwrap();
        assert_eq!(layout.rects[&3].w, 100.0*dpi, "nested expression is resolved against 200px content");
        assert_eq!(layout.rects[&4].w, 150.0*dpi, "CSS clamp minimum wins when min exceeds max");
    }
}

#[test]
fn css_wide_size_keywords_replace_math_and_inherit_computed_parent_values() {
    use crabpad_runtime::vline::{Style, style::Dim};
    for property in ["width", "height", "min-width", "min-height", "max-width", "max-height"] {
        for reset in ["initial", "unset"] {
            let mut style = Style::default();
            assert!(style.apply(property, "min(160px, 80%)"));
            assert!(style.apply(property, reset));
            let mut expected = Style::default();
            assert!(expected.apply(property, reset));
            assert_eq!(style, expected, "{property}:{reset} must discard the old math");
            let value = match property { "width" => style.width, "height" => style.height,
                "min-width" => style.min_width, "min-height" => style.min_height,
                "max-width" => style.max_width, _ => style.max_height };
            assert!(value.is_none_or(|value| value == Dim::Auto), "{property}:{reset} returns to its initial dimension");
        }
    }
    for dpi in [1.0, 1.5, 2.0] {
        let mut tree = Tree::new();
        tree.replay(&parse_ops(concat!(
            "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fdisplay\x1fblock\x1ey\x1f2\x1fwidth\x1f300px\x1ey\x1f2\x1fheight\x1f100px\x1e",
            "c\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-\x1ey\x1f3\x1fwidth\x1fmin(160px, 80%)\x1ey\x1f3\x1fwidth\x1finherit\x1ey\x1f3\x1fheight\x1f20px",
        )));
        tree.resolve_native_styles_scaled(ThemeKind::Light, 800.0, 400.0, dpi);
        let layout = VLayout::build(&tree, 800.0*dpi, 400.0*dpi).unwrap();
        assert_eq!(layout.rects[&3].w, 300.0*dpi, "inherit consumes the parent's computed length exactly once");
        tree.replay(&parse_ops("y\x1f3\x1fwidth\x1finitial"));
        tree.resolve_native_styles_scaled(ThemeKind::Light, 800.0, 400.0, dpi);
        let layout = VLayout::build(&tree, 800.0*dpi, 400.0*dpi).unwrap();
        assert_eq!(layout.rects[&3].w, 300.0*dpi, "block auto fills its parent after a math declaration is reset");
    }
}

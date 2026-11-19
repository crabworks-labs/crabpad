use std::collections::HashMap;
use std::time::{Duration, Instant};
use crabpad_runtime::vline::{Tree, Style, parse_ops, sheet::ThemeKind, tree::PointerState};
use crabpad_runtime::vline::animation::TransitionTimeline;

#[test]
fn dimensional_longhands_preserve_units_mirrors_and_nonnegative_bounds() {
    let mut tree = page("all 100ms linear");
    let cases = [("height", "20px", "60px"), ("min-width", "10px", "30px"),
        ("min-height", "10px", "30px"), ("max-width", "80px", "160px"), ("max-height", "100px", "300px"),
        ("padding", "0px", "20px"), ("gap", "0px", "40px"), ("flex-basis", "20%", "60%"),
        ("flex-grow", "0", "2"), ("flex-shrink", "1", "3"), ("border-width", "1px", "5px"),
        ("border-color", "#ff0000", "#0000ff"), ("border-radius", "0px", "10px"),
        ("outline", "2px solid #ff0000", "6px solid #0000ff"), ("outline-offset", "0px", "4px"),
        ("left", "calc(10% + 10px)", "calc(30% + 30px)"), ("top", "10px", "30px"),
        ("line-height", "20px", "40px")];
    for (property, from, _) in cases { set(&mut tree, 2, property, from); }
    let mut timeline = TransitionTimeline::default();
    let start = Instant::now();
    frame(&tree, &mut timeline, start);
    for (property, _, to) in cases { set(&mut tree, 2, property, to); }
    frame(&tree, &mut timeline, start);
    let current = frame(&tree, &mut timeline, start + Duration::from_millis(50));
    let s = &current.get(2).unwrap().style;
    use crabpad_runtime::vline::style::{Dim, Insets, CalcInset, LineHeight};
    for (actual, expected) in [(s.height, Dim::Px(40.0)), (s.min_width, Dim::Px(20.0)),
        (s.min_height, Dim::Px(20.0)), (s.max_width, Dim::Px(120.0)), (s.max_height, Dim::Px(200.0)),
        (s.flex_basis, Dim::Percent(0.4)), (s.inset[0], Dim::Px(20.0))] { assert_eq!(actual, Some(expected)); }
    assert_eq!([s.flex_grow, s.flex_shrink], [Some(1.0), Some(2.0)]);
    for edge in 0..4 { assert_eq!(s.padding_value(edge), Dim::Px(10.0)); }
    assert_eq!(s.padding, Insets::all(10.0), "legacy paint mirror cannot remain at target padding");
    assert_eq!([s.gap_value(0), s.gap_value(1)], [Dim::Px(20.0); 2]);
    assert_eq!(s.gap, [20.0; 2]);
    assert_eq!(s.effective_border(), Insets::all(3.0));
    assert_eq!(s.border_color, Some([0.5, 0.0, 0.5, 1.0]));
    assert_eq!(s.border_radius, 5.0);
    assert_eq!([s.outline.width, s.outline.offset], [4.0, 2.0]);
    assert_eq!(s.outline.color, Some([0.5, 0.0, 0.5, 1.0]));
    assert_eq!(s.inset_calc[3], Some(CalcInset { percent: 0.2, px: 20.0 }));
    assert_eq!(s.line_height, Some(LineHeight::Px(30.0)));
    frame(&tree, &mut timeline, start + Duration::from_millis(100));
    assert_eq!(timeline.deadline(), None);
}

#[test]
fn shadow_lists_interpolate_matching_inset_and_pad_missing_layers_with_transparency() {
    let mut tree = page("box-shadow 100ms linear");
    set(&mut tree, 2, "box-shadow", "0px 2px 4px -2px rgba(255,0,0,.4)");
    let mut timeline = TransitionTimeline::default();
    let start = Instant::now();
    frame(&tree, &mut timeline, start);
    set(&mut tree, 2, "box-shadow", "10px 6px 12px 2px rgba(0,0,255,.8), inset 2px 4px 6px 0px rgba(0,255,0,.8)");
    frame(&tree, &mut timeline, start);
    let current = frame(&tree, &mut timeline, start + Duration::from_millis(50));
    let shadows = &current.get(2).unwrap().style.box_shadow;
    assert_eq!(shadows.len(), 2);
    assert_eq!([shadows[0].x, shadows[0].y, shadows[0].blur, shadows[0].spread], [5.0, 4.0, 8.0, 0.0]);
    close(shadows[0].color[0], 1.0 / 3.0); close(shadows[0].color[2], 2.0 / 3.0); close(shadows[0].color[3], 0.6);
    assert!(shadows[1].inset);
    assert_eq!([shadows[1].x, shadows[1].y, shadows[1].blur, shadows[1].spread], [1.0, 2.0, 3.0, 0.0]);
    assert_eq!(shadows[1].color, [0.0, 1.0, 0.0, 0.4]);
    set(&mut tree, 2, "box-shadow", "inset 0px 0px 2px #000000");
    let current = frame(&tree, &mut timeline, start + Duration::from_millis(50));
    assert_eq!(current.get(2).unwrap().style.box_shadow.len(), 1);
    assert_eq!(timeline.deadline(), None, "mismatched inset is discrete; it must not invent a geometry morph");
}

#[test]
fn inherited_font_animation_recomputes_em_lengths_before_layout() {
    let mut tree = page("font-size 100ms linear");
    tree.replay(&parse_ops("c\x1f3\x1fspan\x1ei\x1f3\x1f2\x1f-\x1ec\x1f4\x1fspan\x1ei\x1f4\x1f2\x1f-"));
    for (id, key, value) in [(2, "font-size", "10px"), (2, "width", "2em"),
        (3, "width", "3em"), (4, "font-size", "30px"), (4, "width", "2em")] { set(&mut tree, id, key, value); }
    let mut timeline = TransitionTimeline::default();
    let start = Instant::now();
    frame(&tree, &mut timeline, start);
    set(&mut tree, 2, "font-size", "20px");
    frame(&tree, &mut timeline, start);
    let current = frame(&tree, &mut timeline, start + Duration::from_millis(50));
    for (id, size, width) in [(2, 15.0, 30.0), (3, 15.0, 45.0), (4, 30.0, 60.0)] {
        let style = &current.get(id).unwrap().style;
        assert_eq!(style.font_size, Some(size), "font id={id}");
        assert_eq!(style.width, Some(crabpad_runtime::vline::style::Dim::Px(width)), "em width id={id}");
    }
}

#[test]
fn dpi_changes_rescale_running_lengths_without_becoming_new_targets() {
    let mut tree = page("width 100ms linear");
    set(&mut tree, 2, "width", "100px");
    let mut timeline = TransitionTimeline::default();
    let start = Instant::now();
    frame(&tree, &mut timeline, start);
    set(&mut tree, 2, "width", "200px");
    frame(&tree, &mut timeline, start);
    for (ms, dpi, width) in [(25, 1.5, 187.5), (50, 2.0, 300.0), (100, 1.0, 200.0)] {
        let mut current = tree.clone();
        current.resolve_native_styles_scaled_vars_state_at(ThemeKind::Light, 400.0, 200.0, dpi,
            &HashMap::new(), PointerState::default(), &mut timeline, &mut crabpad_runtime::vline::animation::AnimationTimeline::default(), start + Duration::from_millis(ms));
        assert_eq!(current.get(2).unwrap().style.width, Some(crabpad_runtime::vline::style::Dim::Px(width)));
    }
    assert_eq!(timeline.deadline(), None);
}

#[test]
fn transition_timing_lists_repeat_for_longhands_and_shorthands() {
    let mut tree = page("none");
    for (key, value) in [("transition-property", "width, margin, opacity"), ("transition-duration", "100ms, 200ms"),
        ("transition-timing-function", "linear"), ("width", "100px"), ("margin-left", "0px")] { set(&mut tree, 2, key, value); }
    let mut timeline = TransitionTimeline::default();
    let start = Instant::now();
    frame(&tree, &mut timeline, start);
    for (key, value) in [("width", "200px"), ("margin-left", "100px"), ("opacity", "1")] { set(&mut tree, 2, key, value); }
    frame(&tree, &mut timeline, start);
    let current = frame(&tree, &mut timeline, start + Duration::from_millis(50));
    let style = &current.get(2).unwrap().style;
    assert_eq!(style.width, Some(crabpad_runtime::vline::style::Dim::Px(150.0)));
    assert_eq!(style.margin_value(3), crabpad_runtime::vline::style::Dim::Px(25.0));
    close(opacity(&current), 0.5);
}

fn set(tree: &mut Tree, id: u32, key: &str, value: &str) {
    tree.replay(&parse_ops(&format!("y\x1f{id}\x1f{key}\x1f{value}")));
}

fn page(transition: &str) -> Tree {
    let mut tree = Tree::new();
    tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-"));
    set(&mut tree, 2, "transition", transition);
    set(&mut tree, 2, "opacity", "0");
    tree
}

fn frame(tree: &Tree, timeline: &mut TransitionTimeline, now: Instant) -> Tree {
    let mut frame = tree.clone();
    frame.resolve_native_styles_scaled_vars_state_at(ThemeKind::Light, 400.0, 200.0, 1.0,
        &HashMap::new(), PointerState::default(), timeline, &mut crabpad_runtime::vline::animation::AnimationTimeline::default(), now);
    frame
}

fn close(actual: f32, expected: f32) {
    assert!((actual - expected).abs() < 0.0001, "actual={actual} expected={expected}");
}

fn opacity(tree: &Tree) -> f32 { tree.get(2).unwrap().style.opacity.unwrap_or(1.0) }

fn events(timeline: &mut TransitionTimeline) -> Vec<(u32, &'static str, &'static str, u64)> {
    timeline.take_events().into_iter().map(|event| (event.id, event.kind, event.property_name,
        (event.elapsed_time * 1000.0).round() as u64)).collect()
}

#[test]
fn transition_events_have_ordered_phases_and_elapsed_time_excludes_positive_delay() {
    let mut tree = page("opacity 100ms linear 40ms");
    let mut timeline = TransitionTimeline::default();
    let start = Instant::now();
    frame(&tree, &mut timeline, start);
    assert!(events(&mut timeline).is_empty());
    set(&mut tree, 2, "opacity", "1");
    frame(&tree, &mut timeline, start);
    assert_eq!(events(&mut timeline), [(2, "transitionrun", "opacity", 0)]);
    frame(&tree, &mut timeline, start + Duration::from_millis(39));
    assert!(events(&mut timeline).is_empty());
    frame(&tree, &mut timeline, start + Duration::from_millis(40));
    assert_eq!(events(&mut timeline), [(2, "transitionstart", "opacity", 0)]);
    frame(&tree, &mut timeline, start + Duration::from_millis(90));
    assert!(events(&mut timeline).is_empty(), "animation frames are not DOM lifecycle events");
    frame(&tree, &mut timeline, start + Duration::from_millis(140));
    assert_eq!(events(&mut timeline), [(2, "transitionend", "opacity", 100)]);
    frame(&tree, &mut timeline, start + Duration::from_secs(10));
    assert!(events(&mut timeline).is_empty(), "end fires exactly once");
}

#[test]
fn transition_negative_delay_cancellation_and_reversal_report_active_elapsed() {
    let mut tree = page("opacity 200ms linear -40ms");
    let mut timeline = TransitionTimeline::default();
    let start = Instant::now();
    frame(&tree, &mut timeline, start);
    set(&mut tree, 2, "opacity", "1");
    frame(&tree, &mut timeline, start);
    assert_eq!(events(&mut timeline), [(2, "transitionrun", "opacity", 40), (2, "transitionstart", "opacity", 40)]);
    let reverse = start + Duration::from_millis(60);
    set(&mut tree, 2, "opacity", "0");
    frame(&tree, &mut timeline, reverse);
    assert_eq!(events(&mut timeline), [(2, "transitioncancel", "opacity", 100),
        (2, "transitionrun", "opacity", 20), (2, "transitionstart", "opacity", 20)]);
    set(&mut tree, 2, "transition-property", "none");
    frame(&tree, &mut timeline, reverse + Duration::from_millis(10));
    assert_eq!(events(&mut timeline), [(2, "transitioncancel", "opacity", 30)]);
    assert_eq!(timeline.deadline(), None);
}

#[test]
fn skipping_over_delay_emits_start_then_end_but_combined_zero_never_runs() {
    for (css, expected) in [("opacity 100ms linear 40ms", 100), ("opacity 0s linear 40ms", 0)] {
        let mut tree = page(css);
        let mut timeline = TransitionTimeline::default();
        let start = Instant::now();
        frame(&tree, &mut timeline, start);
        set(&mut tree, 2, "opacity", "1");
        frame(&tree, &mut timeline, start);
        events(&mut timeline);
        frame(&tree, &mut timeline, start + Duration::from_secs(60));
        assert_eq!(events(&mut timeline), [(2, "transitionstart", "opacity", 0), (2, "transitionend", "opacity", expected)]);
    }
    for css in ["opacity 100ms linear -100ms", "opacity 100ms linear -200ms", "opacity 0s"] {
        let mut tree = page(css);
        let mut timeline = TransitionTimeline::default();
        let start = Instant::now();
        frame(&tree, &mut timeline, start);
        set(&mut tree, 2, "opacity", "1");
        close(opacity(&frame(&tree, &mut timeline, start)), 1.0);
        assert!(events(&mut timeline).is_empty(), "combined duration <= 0: {css}");
        assert_eq!(timeline.deadline(), None);
    }
}

#[test]
fn removal_and_display_none_cancel_during_delay_without_start_or_end() {
    for remove in [false, true] {
        let mut tree = page("opacity 100ms linear 40ms");
        let mut timeline = TransitionTimeline::default();
        let start = Instant::now();
        frame(&tree, &mut timeline, start);
        set(&mut tree, 2, "opacity", "1");
        frame(&tree, &mut timeline, start);
        events(&mut timeline);
        if remove { tree.replay(&parse_ops("r\x1f2")); } else { set(&mut tree, 1, "display", "none"); }
        frame(&tree, &mut timeline, start + Duration::from_millis(10));
        assert_eq!(events(&mut timeline), [(2, "transitioncancel", "opacity", 0)], "remove={remove}");
        frame(&tree, &mut timeline, start + Duration::from_secs(60));
        assert!(events(&mut timeline).is_empty());
    }
}

#[test]
fn hidden_window_pauses_css_time_and_resume_does_not_replay_missed_frames() {
    let mut tree = page("opacity 100ms linear");
    let mut timeline = TransitionTimeline::default();
    let start = Instant::now();
    frame(&tree, &mut timeline, start);
    set(&mut tree, 2, "opacity", "1");
    frame(&tree, &mut timeline, start);
    events(&mut timeline);
    let hidden = start + Duration::from_millis(25);
    timeline.set_visible(false, hidden);
    assert_eq!(timeline.deadline(), None, "hidden window must disarm the CSS wakeup");
    let resumed = start + Duration::from_secs(60);
    timeline.set_visible(true, resumed);
    close(opacity(&frame(&tree, &mut timeline, resumed)), 0.25);
    assert!(events(&mut timeline).is_empty());
    close(opacity(&frame(&tree, &mut timeline, resumed + Duration::from_millis(75))), 1.0);
    assert_eq!(events(&mut timeline), [(2, "transitionend", "opacity", 100)]);
    assert_eq!(timeline.deadline(), None);
}

#[test]
fn transition_has_a_real_midpoint_without_rewriting_author_state() {
    let mut tree = page("opacity 100ms linear");
    let mut timeline = TransitionTimeline::default();
    let start = Instant::now();
    close(opacity(&frame(&tree, &mut timeline, start)), 0.0);
    assert!(timeline.deadline().is_none(), "initial mount must not animate from defaults");
    set(&mut tree, 2, "opacity", "1");
    let original = tree.get(2).unwrap().inline_style.clone();
    close(opacity(&frame(&tree, &mut timeline, start)), 0.0);
    assert!(timeline.deadline().is_some_and(|at| at > start && at <= start + Duration::from_millis(17)));
    close(opacity(&frame(&tree, &mut timeline, start + Duration::from_millis(50))), 0.5);
    close(opacity(&frame(&tree, &mut timeline, start + Duration::from_millis(100))), 1.0);
    assert!(timeline.deadline().is_none(), "finished animation must return to event-driven idle");
    close(opacity(&frame(&tree, &mut timeline, start + Duration::from_secs(10))), 1.0);
    assert_eq!(tree.get(2).unwrap().inline_style, original);
    close(tree.get(2).unwrap().style.opacity.unwrap(), 1.0);
}

#[test]
fn repeated_targets_do_not_restart_and_reversal_starts_at_current_value() {
    let mut tree = page("opacity 200ms linear");
    let mut timeline = TransitionTimeline::default();
    let start = Instant::now();
    frame(&tree, &mut timeline, start);
    set(&mut tree, 2, "opacity", "1");
    frame(&tree, &mut timeline, start);
    let at = start + Duration::from_millis(50);
    close(opacity(&frame(&tree, &mut timeline, at)), 0.25);
    set(&mut tree, 2, "opacity", "1");
    close(opacity(&frame(&tree, &mut timeline, at)), 0.25);
    close(opacity(&frame(&tree, &mut timeline, at + Duration::from_millis(25))), 0.375);
    // Retarget without sampling at 100ms first; the old animation is sampled now.
    set(&mut tree, 2, "opacity", "0");
    let reverse = start + Duration::from_millis(100);
    close(opacity(&frame(&tree, &mut timeline, reverse)), 0.5);
    close(opacity(&frame(&tree, &mut timeline, reverse + Duration::from_millis(50))), 0.25);
    close(opacity(&frame(&tree, &mut timeline, reverse + Duration::from_millis(100))), 0.0);
    assert!(timeline.deadline().is_none(), "reverse duration is shortened, not restarted at full duration");
}

#[test]
fn delays_and_zero_duration_obey_the_combined_duration() {
    for (css, delay, middle, end) in [("opacity 100ms linear 40ms", 40, 90, 140),
        ("opacity 100ms linear -40ms", 0, 10, 60)] {
        let mut tree = page(css);
        let mut timeline = TransitionTimeline::default();
        let start = Instant::now();
        frame(&tree, &mut timeline, start);
        set(&mut tree, 2, "opacity", "1");
        close(opacity(&frame(&tree, &mut timeline, start)), if delay == 0 { 0.4 } else { 0.0 });
        if delay > 0 {
            assert_eq!(timeline.deadline(), Some(start + Duration::from_millis(delay)));
            close(opacity(&frame(&tree, &mut timeline, start + Duration::from_millis(39))), 0.0);
        }
        close(opacity(&frame(&tree, &mut timeline, start + Duration::from_millis(middle))), 0.5);
        close(opacity(&frame(&tree, &mut timeline, start + Duration::from_millis(end))), 1.0);
        assert_eq!(timeline.deadline(), None);
    }
    let mut tree = page("opacity 0s 50ms");
    let mut timeline = TransitionTimeline::default();
    let start = Instant::now();
    frame(&tree, &mut timeline, start);
    set(&mut tree, 2, "opacity", "1");
    close(opacity(&frame(&tree, &mut timeline, start)), 0.0);
    close(opacity(&frame(&tree, &mut timeline, start + Duration::from_millis(50))), 1.0);
    assert_eq!(timeline.deadline(), None);
}

#[test]
fn last_matching_property_wins_and_timing_lists_cycle_without_restarting() {
    let mut tree = page("all 1s linear, opacity 200ms linear");
    set(&mut tree, 2, "background-color", "#000000");
    let mut timeline = TransitionTimeline::default();
    let start = Instant::now();
    frame(&tree, &mut timeline, start);
    set(&mut tree, 2, "opacity", "1");
    set(&mut tree, 2, "background-color", "#ffffff");
    frame(&tree, &mut timeline, start);
    set(&mut tree, 2, "transition-duration", "10s");
    let current = frame(&tree, &mut timeline, start + Duration::from_millis(100));
    close(opacity(&current), 0.5);
    close(current.get(2).unwrap().style.background.unwrap()[0], 0.1);
    // Removing the property cancels the running opacity even if its target stayed the same.
    set(&mut tree, 2, "transition-property", "background-color");
    close(opacity(&frame(&tree, &mut timeline, start + Duration::from_millis(100))), 1.0);
}

#[test]
fn inherited_animated_color_reaches_descendants_without_overriding_explicit_color() {
    let mut tree = page("color 100ms linear");
    tree.replay(&parse_ops("c\x1f3\x1fspan\x1ei\x1f3\x1f2\x1f-\x1ec\x1f4\x1fspan\x1ei\x1f4\x1f2\x1f-\x1et\x1f5\x1ftext\x1ei\x1f5\x1f3\x1f-"));
    set(&mut tree, 2, "color", "#ff0000");
    set(&mut tree, 4, "color", "#00ff00");
    let mut timeline = TransitionTimeline::default();
    let start = Instant::now();
    frame(&tree, &mut timeline, start);
    set(&mut tree, 2, "color", "#0000ff");
    frame(&tree, &mut timeline, start);
    let current = frame(&tree, &mut timeline, start + Duration::from_millis(50));
    for id in [2, 3, 5] {
        assert_eq!(current.get(id).unwrap().style.color, Some([0.5, 0.0, 0.5, 1.0]), "inheritance id={id}");
    }
    assert_eq!(current.get(4).unwrap().style.color, Some([0.0, 1.0, 0.0, 1.0]));
}

#[test]
fn transparent_colors_interpolate_premultiplied_and_dimensions_stay_typed() {
    let mut tree = page("background-color 100ms linear, width 100ms linear, margin-left 100ms linear");
    set(&mut tree, 2, "background-color", "rgba(255,0,0,0)");
    set(&mut tree, 2, "width", "100px");
    set(&mut tree, 2, "margin-left", "10%");
    let mut timeline = TransitionTimeline::default();
    let start = Instant::now();
    frame(&tree, &mut timeline, start);
    set(&mut tree, 2, "background-color", "rgba(0,0,255,1)");
    set(&mut tree, 2, "width", "200px");
    set(&mut tree, 2, "margin-left", "30%");
    frame(&tree, &mut timeline, start);
    let current = frame(&tree, &mut timeline, start + Duration::from_millis(50));
    let style = &current.get(2).unwrap().style;
    assert_eq!(style.background, Some([0.0, 0.0, 1.0, 0.5]));
    assert_eq!(style.width, Some(crabpad_runtime::vline::style::Dim::Px(150.0)));
    match style.margin_value(3) { crabpad_runtime::vline::style::Dim::Percent(value) => close(value, 0.2), _ => panic!("percentage lost") }
    set(&mut tree, 2, "width", "auto");
    let current = frame(&tree, &mut timeline, start + Duration::from_millis(50));
    assert_eq!(current.get(2).unwrap().style.width, Some(crabpad_runtime::vline::style::Dim::Auto), "auto is not fabricated numeric interpolation");
}

#[test]
fn removing_nodes_or_display_none_cancels_and_instances_are_isolated() {
    let mut tree = page("opacity 100ms linear");
    let mut first = TransitionTimeline::default();
    let mut second = TransitionTimeline::default();
    let start = Instant::now();
    frame(&tree, &mut first, start);
    frame(&tree, &mut second, start);
    set(&mut tree, 2, "opacity", "1");
    frame(&tree, &mut first, start);
    assert!(first.deadline().is_some());
    assert!(second.deadline().is_none());
    set(&mut tree, 1, "display", "none");
    frame(&tree, &mut first, start + Duration::from_millis(10));
    assert!(first.deadline().is_none(), "hidden ancestor must cancel the whole descendant animation");
    set(&mut tree, 1, "display", "flex");
    close(opacity(&frame(&tree, &mut first, start + Duration::from_millis(20))), 1.0);
    set(&mut tree, 2, "opacity", "0");
    frame(&tree, &mut first, start + Duration::from_millis(30));
    assert!(first.deadline().is_some());
    tree.replay(&parse_ops("r\x1f2"));
    frame(&tree, &mut first, start + Duration::from_millis(40));
    assert!(first.deadline().is_none());
    assert_eq!(Style::default().transition.durations_ms, [0.0]);
}

use std::time::{Duration, Instant};
use crabpad_runtime::vline::{Tree, parse_ops, sheet::ThemeKind, animation::TransitionTimeline,
    transform::{Affine, Transform, TransformOrigin}};

fn close(actual: &[f32], expected: &[f32]) {
    assert_eq!(actual.len(), expected.len());
    assert!(actual.iter().zip(expected).all(|(a, b)| (*a - *b).abs() < 0.0002), "actual={actual:?} expected={expected:?}");
}
fn transform(css: &str) -> Transform { Transform::parse(css).unwrap().unwrap_or_default() }
fn mixed(a: &str, b: &str, t: f64, size: [f32; 2]) -> Affine {
    transform(a).interpolate(&transform(b), t).expect("interpolable transform").resolve(size).unwrap()
}

#[test]
fn matching_rotation_functions_keep_turns_and_do_not_shrink_at_the_midpoint() {
    close(&mixed("rotate(0deg)", "rotate(180deg)", 0.5, [100.0, 80.0]).0, &[0.0, 1.0, -1.0, 0.0, 0.0, 0.0]);
    close(&mixed("rotate(0deg)", "rotate(720deg)", 0.25, [100.0, 80.0]).0, &[-1.0, 0.0, 0.0, -1.0, 0.0, 0.0]);
    close(&mixed("none", "rotate(360deg)", 0.5, [100.0, 80.0]).point([10.0, 0.0]), &[-10.0, 0.0]);
    close(&mixed("rotate(350deg)", "rotate(10deg)", 0.5, [100.0, 80.0]).point([10.0, 0.0]), &[-10.0, 0.0]);
}

#[test]
fn matching_functions_pad_identities_and_keep_percentage_lengths_until_layout() {
    close(&mixed("translateX(10px)", "translateY(50%)", 0.5, [200.0, 80.0]).point([0.0, 0.0]), &[5.0, 20.0]);
    close(&mixed("scale(1)", "scale(3) rotate(180deg)", 0.5, [100.0, 80.0]).point([10.0, 0.0]), &[0.0, 20.0]);
    close(&mixed("translate(10px,20px) scaleX(1)", "translate(50%,0) scaleY(3)", 0.5, [200.0, 80.0]).point([10.0, 5.0]), &[65.0, 20.0]);
    let mut value = transform("translate(10px,0)").interpolate(&transform("translate(50%,0)"), 0.5).unwrap();
    close(&value.resolve([100.0, 80.0]).unwrap().point([0.0, 0.0]), &[30.0, 0.0]);
    close(&value.resolve([200.0, 80.0]).unwrap().point([0.0, 0.0]), &[55.0, 0.0]);
    value.scale_lengths(2.0);
    close(&value.resolve([400.0, 160.0]).unwrap().point([0.0, 0.0]), &[110.0, 0.0]);
    close(&mixed("skewX(0deg)", "skewX(60deg)", 0.5, [100.0, 80.0]).point([0.0, 1.0]), &[30.0_f32.to_radians().tan(), 1.0]);
}

#[test]
fn matrix_interpolation_decomposes_rotation_and_uses_shortest_rotation_path() {
    close(&mixed("matrix(1,0,0,1,10,20)", "matrix(-1,0,0,-1,30,60)", 0.5, [100.0, 80.0]).0,
        &[0.0, 1.0, -1.0, 0.0, 20.0, 40.0]);
    let a = transform("rotate(170deg)").resolve([0.0; 2]).unwrap();
    let b = transform("rotate(-170deg)").resolve([0.0; 2]).unwrap();
    close(&a.interpolate(b, 0.5).unwrap().point([10.0, 0.0]), &[-10.0, 0.0]);
    let a = Affine([-1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    let b = Affine([1.0, 0.0, 0.0, -1.0, 0.0, 0.0]);
    let middle = a.interpolate(b, 0.5).unwrap();
    assert!(middle.inverse().is_some(), "equivalent flipped axes must not interpolate through zero scale");
    close(&middle.point([10.0, 0.0]).map(f32::abs), &[0.0, 10.0]);
    for value in [Affine([2.0, 1.0, 0.5, 3.0, 7.0, -4.0]), Affine([-2.0, 1.0, 0.5, 3.0, 7.0, -4.0]),
        Affine([2.0, 1.0, 1.5, -3.0, 7.0, -4.0])] {
        close(&value.interpolate(value, 0.5).unwrap().0, &value.0);
        close(&value.interpolate(Affine::IDENTITY, 0.0).unwrap().0, &value.0);
        close(&Affine::IDENTITY.interpolate(value, 1.0).unwrap().0, &value.0);
    }
    assert!(Affine([0.0, 0.0, 0.0, 1.0, 0.0, 0.0]).interpolate(Affine::IDENTITY, 0.5).is_none());
}

#[test]
fn mismatched_suffixes_preserve_the_matching_prefix_and_use_the_current_reference_box() {
    // The leading 360-degree rotate is numeric, not lost in matrix conversion.
    close(&mixed("rotate(0deg) scale(1) translateX(20px)", "rotate(360deg) translateX(10px) scale(2)", 0.5, [100.0, 80.0])
        .point([10.0, 0.0]), &[-30.0, 0.0]);
    let value = transform("scale(1) translateX(10%)").interpolate(&transform("translateX(30%) scale(2)"), 0.5).unwrap();
    close(&value.resolve([100.0, 80.0]).unwrap().point([10.0, 0.0]), &[35.0, 0.0]);
    close(&value.resolve([200.0, 80.0]).unwrap().point([10.0, 0.0]), &[55.0, 0.0]);
}

#[test]
fn transform_origin_interpolates_pixel_percentage_pairs_and_scales_once() {
    let a = TransformOrigin::parse("left top").unwrap();
    let b = TransformOrigin::parse("20px 100%").unwrap();
    let mut middle = a.interpolate(b, 0.5).unwrap();
    close(&middle.resolve([100.0, 80.0]), &[10.0, 40.0]);
    middle.scale_lengths(1.5);
    close(&middle.resolve([150.0, 120.0]), &[15.0, 60.0]);
}

#[test]
fn repeated_matrix_suffix_interruptions_have_a_checked_bound() {
    let a = transform("rotate(20deg) scale(2) translateX(10%)");
    let b = transform("translateX(30%) skewX(20deg)");
    let mut current = a.clone();
    let mut stopped = false;
    for round in 0..40 {
        let next = current.interpolate(if round % 2 == 0 { &b } else { &a }, 0.4);
        match next {
            Some(value) => { assert!(value.resolve([100.0, 80.0]).is_some()); current = value; },
            None => { stopped = true; break; }
        }
    }
    assert!(stopped, "nested interpolation cannot grow without a bounded fallback");
    assert!(a.interpolate(&b, f64::NAN).is_none());
    assert!(a.interpolate(&b, f64::INFINITY).is_none());
    let singular = mixed("scale(1)", "scale(-1)", 0.5, [100.0, 80.0]);
    assert!(singular.inverse().is_none(), "a true zero-scale midpoint stays nonrenderable");
}

#[test]
fn css_transform_transition_resolves_midpoint_and_returns_to_none_without_leaving_a_context() {
    let mut tree = Tree::new();
    tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1ftransition\x1ftransform 100ms linear, transform-origin 100ms linear\x1ey\x1f2\x1ftransform-origin\x1f0 0"));
    let mut timeline = TransitionTimeline::default();
    let start = Instant::now();
    let frame = |tree: &Tree, timeline: &mut TransitionTimeline, time| {
        let mut result = tree.clone();
        result.resolve_native_styles_scaled_vars_state_at(ThemeKind::Light, 400.0, 200.0, 2.0, &Default::default(), Default::default(), timeline, &mut crabpad_runtime::vline::animation::AnimationTimeline::default(), time);
        result
    };
    frame(&tree, &mut timeline, start);
    tree.replay(&parse_ops("y\x1f2\x1ftransform\x1ftranslateX(20px) rotate(180deg)\x1ey\x1f2\x1ftransform-origin\x1f20px 100%"));
    frame(&tree, &mut timeline, start);
    let current = frame(&tree, &mut timeline, start + Duration::from_millis(50));
    let style = &current.get(2).unwrap().style;
    close(&style.transform.as_ref().unwrap().resolve([200.0, 160.0]).unwrap().point([20.0, 0.0]), &[20.0, 20.0]);
    close(&style.transform_origin.resolve([200.0, 160.0]), &[20.0, 80.0]);
    tree.replay(&parse_ops("y\x1f2\x1ftransform\x1fnone"));
    frame(&tree, &mut timeline, start + Duration::from_millis(50));
    let current = frame(&tree, &mut timeline, start + Duration::from_millis(100));
    assert!(current.get(2).unwrap().style.transform.is_none());
}

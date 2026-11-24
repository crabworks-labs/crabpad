use super::*;

#[test]
fn message_midpoint_selection_requires_all_original_channels_to_have_started() {
    let mut tree = Tree::new();
    tree.replay(&crabpad_runtime::vline::parse_ops(concat!(
        "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1e",
        "p\x1f2\x1fclass\x1fn-message-wrapper fade-in-height-expand-transition-enter-to\x1ey\x1f2\x1fwidth\x1f100px\x1ey\x1f2\x1fheight\x1f40px\x1e",
        "y\x1f2\x1fopacity\x1f0.5"
    )));
    let layout = VLayout::build(&tree, 960.0, 640.0).unwrap();
    let mut frame = NativeFrame { tree, layout, feedback: json!({ "frames": { "2": { "transitions": [
        { "name": "max-height", "remainingMs": 160.0 },
        { "name": "opacity", "remainingMs": 300.0 },
        { "name": "transform", "remainingMs": 300.0 }
    ] } } }), sampled_at: Instant::now() };
    assert!(!midpoint_owner_painted(&frame, 2), "max-height midpoint is not an opacity/scale midpoint before those channels start");
    frame.feedback["frames"]["2"]["transitions"][1]["remainingMs"] = json!(150.0);
    frame.feedback["frames"]["2"]["transitions"][2]["remainingMs"] = json!(150.0);
    assert!(midpoint_owner_painted(&frame, 2));
    frame.tree.replay(&crabpad_runtime::vline::parse_ops("y\x1f2\x1fopacity\x1f0"));
    assert!(!midpoint_owner_painted(&frame, 2), "zero-alpha clear pixels cannot be message evidence");
}

#[test]
fn message_midpoint_missing_channels_fail_before_sampling_stall() {
    for (missing, reason) in [("transform", "message original scale transition"),
        ("opacity", "message original opacity transition")] {
        let mut tree = Tree::new();
        tree.replay(&crabpad_runtime::vline::parse_ops(concat!(
            "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1e",
            "p\x1f2\x1fclass\x1fn-message-wrapper fade-in-height-expand-transition-enter-to\x1ey\x1f2\x1fwidth\x1f100px\x1ey\x1f2\x1fheight\x1f40px\x1e",
            "y\x1f2\x1fopacity\x1f0.5"
        )));
        let layout = VLayout::build(&tree, 960.0, 640.0).unwrap();
        let transitions = ["max-height", "opacity", "transform"].into_iter()
            .filter(|&name| name != missing).map(|name| json!({ "name": name, "remainingMs": 150.0 }))
            .collect::<Vec<_>>();
        let frame = NativeFrame { tree, layout, feedback: json!({ "frames": { "2": { "transitions": transitions } } }), sampled_at: Instant::now() };
        let rejected = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| midpoint_owner_painted(&frame, 2)))
            .expect_err("missing motion must fail at the channel, not wait for a sampler stall");
        let message = rejected.downcast_ref::<String>().map(String::as_str)
            .or_else(|| rejected.downcast_ref::<&str>().copied()).unwrap();
        assert!(message.contains(reason), "missing={missing} actual={message} expected={reason}");
    }
}

#[test]
fn message_midpoint_waits_for_leave_to_and_consumed_layout_before_checking_missing_motion() {
    let mut tree = Tree::new();
    tree.replay(&crabpad_runtime::vline::parse_ops(concat!(
        "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1e",
        "p\x1f2\x1fclass\x1fn-message-wrapper fade-in-height-expand-transition-leave-from fade-in-height-expand-transition-leave-active\x1e",
        "p\x1f2\x1f__nativeTransitionPhase\x1fleave\x1ey\x1f2\x1fopacity\x1f1"
    )));
    let layout = VLayout::build(&tree, 960.0, 640.0).unwrap();
    let mut frame = NativeFrame { tree, layout, sampled_at: Instant::now(), feedback: json!({ "frames": { "2": { "transitions": [
        { "name": "max-height", "remainingMs": 160.0 }, { "name": "transform", "remainingMs": 120.0 }
    ] } } }) };
    assert!(!midpoint_owner_painted(&frame, 2), "leave-from at alpha=1 is not the consumed target phase");
    frame.tree.replay(&crabpad_runtime::vline::parse_ops(concat!(
        "p\x1f2\x1fclass\x1fn-message-wrapper fade-in-height-expand-transition-leave-to fade-in-height-expand-transition-leave-active\x1e",
        "p\x1f2\x1f__nativeLayoutPending\x1ffade"
    )));
    assert!(!midpoint_owner_painted(&frame, 2), "pending target geometry cannot validate missing channels yet");
    frame.tree.replay(&crabpad_runtime::vline::parse_ops("p\x1f2\x1f__nativeLayoutPending\x1f-"));
    frame.feedback["frames"]["2"]["transitions"].as_array_mut().unwrap().push(json!({ "name": "opacity", "remainingMs": 120.0 }));
    assert!(midpoint_owner_painted(&frame, 2));
}

#[test]
fn message_expired_midpoint_only_rearms_when_the_sample_clock_proves_the_stall() {
    let at = Instant::now();
    let previous = Some((at, Some(249.0)));
    assert!(midpoint_sampler_stalled(previous, at + Duration::from_millis(400), None),
        "a completed motion across a 400ms sampler gap must not become an unavailable-channel failure");
    assert!(!midpoint_sampler_stalled(previous, at + Duration::from_millis(20), None),
        "a channel disappearing before its recorded deadline is not a sampler stall");
    assert!(!midpoint_sampler_stalled(None, at, None), "a missing initial channel is not a stall");
    assert!(midpoint_sampler_stalled(previous, at + Duration::from_millis(170), Some(79.0)));
    assert!(!midpoint_sampler_stalled(previous, at + Duration::from_millis(20), Some(79.0)),
        "consumption faster than the actual frame clock must fail");
}

#[test]
fn stacked_shadow_underlay_invalidates_the_old_flat_background_alpha_oracle() {
    for dpi in [1.0, 1.5, 2.0] {
        let mut tree = Tree::new();
        tree.replay(&crabpad_runtime::vline::parse_ops(concat!(
            "c\x1f1\x1fROOT\x1ey\x1f1\x1fwidth\x1f960px\x1ey\x1f1\x1fheight\x1f640px\x1ey\x1f1\x1fbackground\x1f#f0f4f8\x1e",
            "c\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ep\x1f2\x1fclass\x1fn-message-wrapper\x1ey\x1f2\x1fopacity\x1f0.5\x1e",
            "c\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-\x1ep\x1f3\x1fclass\x1fn-message\x1ey\x1f3\x1fposition\x1fabsolute\x1e",
            "y\x1f3\x1fleft\x1f100px\x1ey\x1f3\x1ftop\x1f20px\x1ey\x1f3\x1fwidth\x1f120px\x1ey\x1f3\x1fheight\x1f42px\x1ey\x1f3\x1fbackground\x1fwhite\x1e",
            "c\x1f4\x1fdiv\x1ei\x1f4\x1f1\x1f-\x1ep\x1f4\x1fclass\x1fn-message-wrapper\x1ey\x1f4\x1fopacity\x1f0.5\x1e",
            "c\x1f5\x1fdiv\x1ei\x1f5\x1f4\x1f-\x1ep\x1f5\x1fclass\x1fn-message\x1ey\x1f5\x1fposition\x1fabsolute\x1e",
            "y\x1f5\x1fleft\x1f100px\x1ey\x1f5\x1ftop\x1f40px\x1ey\x1f5\x1fwidth\x1f120px\x1ey\x1f5\x1fheight\x1f42px\x1ey\x1f5\x1fbackground\x1fwhite\x1e",
            "y\x1f5\x1fbox-shadow\x1f0 -20px 0 black"
        )));
        tree.resolve_native_styles_scaled(ThemeKind::Light, 960.0, 640.0, dpi);
        let layout = VLayout::build(&tree, 960.0 * dpi, 640.0 * dpi).unwrap();
        let frame = NativeFrame { tree, layout, feedback: json!({}), sampled_at: Instant::now() };
        let mut font = FontSystem::new();
        let mut renderer = Renderer::new_offscreen((960.0 * dpi) as u32, (640.0 * dpi) as u32);
        let pixels = native_draw(&mut renderer, &mut font, &frame);
        let point = [160.0 * dpi, 26.0 * dpi];
        let actual = sample(&pixels, (960.0 * dpi) as u32, point);
        let old_expected = [247.5, 249.5, 251.5];
        assert!(actual.iter().zip(old_expected).any(|(&value, expected)| (value as f32 - expected).abs() > 3.0),
            "flat underlay negative must reproduce actual sibling shadow coverage: actual={actual:?} dpi={dpi}");
        let (top, underlay) = native_alpha_reference(&mut renderer, &mut font, &frame);
        assert_eq!(top, 5, "alpha oracle must follow actual paint order, not arena id guesses");
        let point = [160.0 * dpi, 46.0 * dpi];
        let actual = sample(&pixels, (960.0 * dpi) as u32, point);
        let below = sample(&underlay, (960.0 * dpi) as u32, point);
        for channel in 0..3 {
            let expected = 255.0 * 0.5 + below[channel] as f32 * 0.5;
            assert!((actual[channel] as f32 - expected).abs() <= 3.0,
                "same-frame underlay alpha: actual={actual:?} below={below:?} expected={expected} dpi={dpi}");
        }
    }
}

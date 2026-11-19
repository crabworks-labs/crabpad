use cosmic_text::{Attrs, Buffer, FontSystem, Metrics, Shaping, Wrap};
use crabpad_runtime::vline::{Tree, VLayout, parse_ops, sheet::ThemeKind, paint::paint};

fn fixture(spacing: &str) -> Tree {
    let mut tree = Tree::new();
    tree.replay(&parse_ops(&format!(concat!(
        "c\x1f1\x1fROOT\x1ey\x1f1\x1fdisplay\x1fflex\x1ey\x1f1\x1falign-items\x1fflex-start\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1e",
        "y\x1f2\x1fdisplay\x1fblock\x1ey\x1f2\x1ffont-size\x1f20px\x1ey\x1f2\x1fline-height\x1f28px\x1e",
        "y\x1f2\x1ffont-family\x1fmonospace\x1ey\x1f2\x1fwhite-space\x1fpre\x1ey\x1f2\x1fletter-spacing\x1f{}\x1e",
        "s\x1f2\x1fABCD"), spacing)));
    tree
}

#[test]
fn letter_spacing_uses_the_same_shape_advances_for_layout_and_paint_at_every_dpi() {
    for dpi in [1.0, 1.5, 2.0] {
        let mut font = FontSystem::new();
        let mut tree = fixture("3px");
        tree.resolve_native_styles_scaled(ThemeKind::Light, 400.0, 300.0, dpi);
        let layout = VLayout::build_with_font(&tree, 400.0 * dpi, 300.0 * dpi, Some(&mut font)).unwrap();
        let painted = paint(&tree, &layout, &mut font);
        let actual = painted.texts.iter().find(|draw| draw.text == "ABCD").unwrap().shaped.as_ref().unwrap();
        let mut buffer = Buffer::new(&mut font, Metrics::new(20.0 * dpi, 28.0 * dpi));
        buffer.set_wrap(Wrap::None);
        buffer.set_text("ABCD", &Attrs::new().family(cosmic_text::Family::Monospace).letter_spacing(3.0/20.0), Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut font, false);
        let expected = buffer.layout_runs().next().unwrap();
        assert_eq!(actual.glyphs.len(), expected.glyphs.len());
        for (actual, expected) in actual.glyphs.iter().zip(expected.glyphs) {
            assert!((actual.x - expected.x).abs() < 0.001 && (actual.w - expected.w).abs() < 0.001,
                "letter spacing shape mismatch dpi={dpi}: actual={actual:?} expected={expected:?}");
        }
        assert!((layout.rects[&2].w - (expected.line_w.ceil() + 1.0)).abs() <= 1.0, "layout uses the same tracked line width: dpi={dpi} actual={} expected={}", layout.rects[&2].w, expected.line_w.ceil() + 1.0);
    }
}

#[test]
fn letter_spacing_transitions_sample_before_layout_and_do_not_mutate_declarations() {
    use std::time::{Duration, Instant};
    use crabpad_runtime::vline::animation::{TransitionTimeline, AnimationTimeline};
    let mut tree = fixture("0px");
    tree.replay(&parse_ops("y\x1f2\x1ftransition\x1fletter-spacing 100ms linear"));
    let mut transitions = TransitionTimeline::default();
    let mut animations = AnimationTimeline::default();
    let start = Instant::now();
    tree.resolve_native_styles_scaled_vars_state_at(ThemeKind::Light, 400.0, 300.0, 1.0, &Default::default(), Default::default(), &mut transitions, &mut animations, start);
    tree.replay(&parse_ops("y\x1f2\x1fletter-spacing\x1f4px"));
    let mut first = tree.clone();
    first.resolve_native_styles_scaled_vars_state_at(ThemeKind::Light, 400.0, 300.0, 1.0, &Default::default(), Default::default(), &mut transitions, &mut animations, start);
    let mut middle = tree.clone();
    middle.resolve_native_styles_scaled_vars_state_at(ThemeKind::Light, 400.0, 300.0, 2.0, &Default::default(), Default::default(), &mut transitions, &mut animations, start + Duration::from_millis(50));
    assert_eq!(middle.get(2).unwrap().style.letter_spacing, Some(4.0), "2px logical midpoint becomes 4 physical px");
    assert_eq!(tree.get(2).unwrap().inline_style.iter().find(|(key,_)| key=="letter-spacing").unwrap().1, "4px");
}

#[test]
fn signed_letter_spacing_transitions_keep_negative_advances_and_finish_idle() {
    use std::time::{Duration, Instant};
    use crabpad_runtime::vline::animation::{TransitionTimeline, AnimationTimeline};
    for dpi in [1.0, 1.5, 2.0] {
        let mut tree = fixture("0px");
        tree.replay(&parse_ops("y\x1f2\x1ftransition\x1fletter-spacing 100ms linear"));
        let mut transitions = TransitionTimeline::default();
        let mut animations = AnimationTimeline::default();
        let start = Instant::now();
        let mut frame = tree.clone();
        frame.resolve_native_styles_scaled_vars_state_at(ThemeKind::Light, 400.0, 300.0, dpi,
            &Default::default(), Default::default(), &mut transitions, &mut animations, start);
        tree.replay(&parse_ops("y\x1f2\x1fletter-spacing\x1f-4px"));
        for (ms, expected) in [(0, 0.0), (50, -2.0), (100, -4.0)] {
            let mut frame = tree.clone();
            frame.resolve_native_styles_scaled_vars_state_at(ThemeKind::Light, 400.0, 300.0, dpi,
                &Default::default(), Default::default(), &mut transitions, &mut animations,
                start + Duration::from_millis(ms));
            assert_eq!(frame.get(2).unwrap().style.letter_spacing, Some(expected * dpi),
                "negative tracking is not clamped: dpi={dpi} ms={ms}");
        }
        assert_eq!(transitions.deadline(), None, "finished tracking returns to idle");
        let events = transitions.take_events();
        assert_eq!(events.iter().map(|event| (event.kind, event.property_name)).collect::<Vec<_>>(),
            [("transitionrun", "letter-spacing"), ("transitionstart", "letter-spacing"), ("transitionend", "letter-spacing")]);
    }
}

#[test]
fn keyframes_animate_letter_spacing_and_share_the_presented_layout_shape() {
    use std::time::{Duration, Instant};
    use crabpad_runtime::vline::animation::{TransitionTimeline, AnimationTimeline};
    for dpi in [1.0, 1.5, 2.0] {
        let mut tree = fixture("0px");
        tree.styles = crabpad_runtime::vline::cssrules::StyleSet::new("", "",
            "@track\t0\tletter-spacing\t-2px\n@track\t10000\tletter-spacing\t4px\n", "");
        tree.replay(&parse_ops("y\x1f2\x1fanimation\x1ftrack 100ms linear forwards"));
        let mut transitions = TransitionTimeline::default();
        let mut animations = AnimationTimeline::default();
        let start = Instant::now();
        let mut font = FontSystem::new();
        for (ms, expected) in [(0, -2.0), (50, 1.0), (100, 4.0)] {
            let mut frame = tree.clone();
            frame.resolve_native_styles_scaled_vars_state_at(ThemeKind::Light, 400.0, 300.0, dpi,
                &Default::default(), Default::default(), &mut transitions, &mut animations,
                start + Duration::from_millis(ms));
            assert_eq!(frame.get(2).unwrap().style.letter_spacing, Some(expected * dpi),
                "keyframe tracking: dpi={dpi} ms={ms}");
            let layout = VLayout::build_with_font(&frame, 400.0 * dpi, 300.0 * dpi, Some(&mut font)).unwrap();
            let painted = paint(&frame, &layout, &mut font);
            let run = painted.texts[0].shaped.as_ref().unwrap();
            let width = run.glyphs.iter().map(|glyph| glyph.x + glyph.w).fold(0.0, f32::max);
            assert!((layout.rects[&2].w - (width.ceil() + 1.0)).abs() <= 1.0,
                "layout and paint sample the same keyframe tracking: dpi={dpi} ms={ms}");
        }
        assert_eq!(animations.deadline(), None, "forwards fill holds without perpetual frames");
        assert_eq!(tree.get(2).unwrap().inline_style.iter().find(|(key, _)| key == "letter-spacing").unwrap().1, "0px");
    }
}

#[test]
fn tracked_input_caret_hit_selection_and_paint_share_the_same_glyph_geometry() {
    use crabpad_runtime::input::TextGeometry;
    use crabpad_runtime::vline::paint::{paint_with_form, FormPaint};
    let mut tree = fixture("3px");
    tree.replay(&parse_ops("c\x1f3\x1finput\x1ei\x1f3\x1f1\x1f-\x1ey\x1f3\x1fwidth\x1f180px\x1ey\x1f3\x1fheight\x1f40px\x1ey\x1f3\x1ffont-size\x1f20px\x1ey\x1f3\x1fletter-spacing\x1f3px\x1ep\x1f3\x1f__selectionStart\x1f0\x1ep\x1f3\x1f__selectionEnd\x1f2"));
    let mut font = FontSystem::new();
    tree.resolve_native_styles_scaled(ThemeKind::Light, 400.0, 300.0, 1.0);
    let layout = VLayout::build_with_font(&tree, 400.0, 300.0, Some(&mut font)).unwrap();
    let content = layout.content_rect(3).unwrap();
    let geometry = TextGeometry::with_tracking(&mut font, "ABCD", [content.x, content.y, content.w, content.h],
        20.0, tree.text_line_height(3), false, &[], false, Some(2), cosmic_text::Affinity::After, 3.0);
    let caret = geometry.caret(2);
    assert_eq!(geometry.hit(caret[0], caret[1] + 10.0), 2);
    let form = FormPaint { id:3, text:"ABCD", caret:2, preedit:"", caret_on:true };
    let painted = paint_with_form(&tree, &layout, &mut font, Some(&form));
    let caret_quad = painted.quads.iter().find(|quad| quad.rect[2] == 2.0 && quad.rect[3] > 2.0 && quad.rect[1] == caret[1]).unwrap();
    assert_eq!(caret_quad.rect[0], caret[0], "tracked caret is not separately measured without letter spacing");
}

#[test]
fn em_tracking_resolves_against_final_font_size_and_invalid_values_preserve_the_previous_value() {
    for dpi in [1.0, 1.5, 2.0] {
        let mut tree = fixture("0.15em");
        tree.resolve_native_styles_scaled(ThemeKind::Light, 400.0, 300.0, dpi);
        assert!((tree.get(2).unwrap().style.letter_spacing.unwrap_or(0.0) - 3.0*dpi).abs() < 0.001,
            "em tracking resolves to 3 CSS px using the final 20px font, dpi={dpi}");
        tree.replay(&parse_ops("y\x1f2\x1ffont-size\x1f30px"));
        tree.resolve_native_styles_scaled(ThemeKind::Light, 400.0, 300.0, dpi);
        assert!((tree.get(2).unwrap().style.letter_spacing.unwrap_or(0.0) - 4.5*dpi).abs() < 0.001);
    }
    let mut style = crabpad_runtime::vline::Style::default();
    assert!(style.apply("letter-spacing", "3px"));
    for value in ["NaNem", "infem", "65537px", "-65537em", "3%", "2", "inherit extra"] {
        let before = style.clone();
        assert!(!style.apply("letter-spacing", value), "invalid tracking must not be accepted: {value}");
        assert_eq!(style, before, "invalid tracking preserves earlier valid state");
    }
}

#[test]
fn negative_and_inherited_spacing_change_glyph_positions_without_rewriting_source_text() {
    let mut font = FontSystem::new();
    let mut tree = fixture("-1px");
    tree.replay(&parse_ops("c\x1f3\x1fspan\x1ei\x1f3\x1f2\x1f-\x1ey\x1f3\x1fdisplay\x1fblock\x1es\x1f3\x1fEFGH"));
    tree.resolve_native_styles_scaled(ThemeKind::Light, 400.0, 300.0, 1.0);
    let layout = VLayout::build_with_font(&tree, 400.0, 300.0, Some(&mut font)).unwrap();
    let tracked = paint(&tree, &layout, &mut font);
    let before = tracked.texts.iter().find(|draw| draw.text == "EFGH").unwrap().shaped.as_ref().unwrap().glyphs[1].x;
    tree.replay(&parse_ops("y\x1f3\x1fletter-spacing\x1fnormal"));
    tree.resolve_native_styles_scaled(ThemeKind::Light, 400.0, 300.0, 1.0);
    let layout = VLayout::build_with_font(&tree, 400.0, 300.0, Some(&mut font)).unwrap();
    let normal = paint(&tree, &layout, &mut font);
    let after = normal.texts.iter().find(|draw| draw.text == "EFGH").unwrap().shaped.as_ref().unwrap().glyphs[1].x;
    assert!(after > before + 0.5, "explicit normal resets inherited negative spacing");
    assert_eq!(tree.get(3).unwrap().text, "EFGH");
}

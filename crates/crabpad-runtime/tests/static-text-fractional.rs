//! Fractional normal-wrap regression: raw layout constraints and snapped paint
//! edges are different authorities. All widths come from the installed shaper's
//! measured advances; no browser pixel widths or +1px fit tolerance are assumed.

use std::path::Path;
use cosmic_text::{Align, Attrs, Buffer, Ellipsize, EllipsizeHeightLimit, Family,
    FontSystem, Metrics, Shaping, Wrap, fontdb};
use crabpad_runtime::vline::{Painted, Tree, VLayout, parse_ops, paint::paint,
    sheet::ThemeKind, style::Dim};

const FAMILY: &str = "Noto Sans SC";

fn fonts() -> FontSystem {
    let mut db = fontdb::Database::new();
    let root = std::env::var_os("CRABPAD_TEST_FONT_DIR").map(std::path::PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts"));
    db.load_font_file(root.join("NotoSansSC-Regular.ttf")).expect("required bundled font");
    assert!(db.faces().any(|face| face.families.iter().any(|(name, _)| name == FAMILY)));
    FontSystem::new_with_locale_and_db("en-US".into(), db)
}

fn reference(font: &mut FontSystem, text: &str, width: Option<f32>, dpi: f32,
    wrap: Wrap, ellipsis: bool) -> Buffer {
    let mut buffer = Buffer::new(font, Metrics::new(16.0 * dpi, 24.0 * dpi));
    buffer.set_wrap(wrap);
    buffer.set_size(width, None);
    buffer.set_ellipsize(if ellipsis { Ellipsize::End(EllipsizeHeightLimit::Lines(1)) } else { Ellipsize::None });
    buffer.set_text(text, &Attrs::new().family(Family::Name(FAMILY)), Shaping::Advanced, Some(Align::Left));
    buffer.shape_until_scroll(font, false);
    buffer
}

fn boundary_text(font: &mut FontSystem, dpi: f32) -> (String, f32) {
    let words = ["alpha", "beta", "gamma", "delta", "epsilon", "theta", "boundary", "text", "wrap", "tail"];
    for first in words {
        for second in words {
            let text = format!("{first} {second}");
            let full = reference(font, &text, None, dpi, Wrap::None, false);
            let run = full.layout_runs().next().unwrap();
            assert!(run.glyphs.iter().all(|glyph| glyph.glyph_id != 0), "missing font glyph is not a valid probe");
            // Stay well away from float noise and the half-pixel tie. This filter
            // selects a fixture, never widens a production/test acceptance bound.
            if (0.1..0.4).contains(&run.line_w.fract()) {
                return (text, run.line_w);
            }
        }
    }
    panic!("font-derived fractional boundary fixture unavailable at dpi={dpi}");
}

fn sample(font: &mut FontSystem, text: &str, raw_width: f32, phase: f32,
    dpi: f32, nowrap: bool) -> (VLayout, Painted, f32) {
    let mut tree = Tree::new();
    tree.replay(&parse_ops(&format!(concat!(
        "c\x1f1\x1fROOT\x1ey\x1f1\x1fdisplay\x1fblock\x1e",
        "y\x1f1\x1ffont-family\x1f{family}\x1ey\x1f1\x1ffont-size\x1f16px\x1e",
        "y\x1f1\x1fline-height\x1f24px\x1ey\x1f1\x1ftext-align\x1fleft\x1e",
        "c\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1es\x1f2\x1f{text}\x1e",
        "y\x1f2\x1fdisplay\x1fblock\x1ey\x1f2\x1fbox-sizing\x1fcontent-box\x1e",
        "y\x1f2\x1fposition\x1fabsolute\x1ey\x1f2\x1fleft\x1f{left}px\x1e",
        "y\x1f2\x1ftop\x1f{top}px\x1ey\x1f2\x1fwidth\x1f{width}px\x1e",
        "y\x1f2\x1fpadding\x1f0\x1ey\x1f2\x1fborder\x1f0\x1e",
        "y\x1f2\x1fwhite-space\x1f{whitespace}\x1e",
        "y\x1f2\x1foverflow\x1f{overflow}\x1ey\x1f2\x1ftext-overflow\x1fellipsis"
    ), family = FAMILY, text = text, left = (24.0 + phase) / dpi, top = 24.0 / dpi,
        width = raw_width / dpi, whitespace = if nowrap { "nowrap" } else { "normal" },
        overflow = if nowrap { "hidden" } else { "visible" })));
    tree.resolve_native_styles_scaled(ThemeKind::Light, 400.0, 180.0, dpi);
    let Some(Dim::Px(resolved_width)) = tree.get(2).unwrap().style.width else { panic!("explicit width must resolve") };
    assert!((resolved_width - raw_width).abs() < 0.0001, "fixture CSS round trip must preserve its raw width");
    let layout = VLayout::build_with_font(&tree, 400.0 * dpi, 180.0 * dpi, Some(font)).unwrap();
    let painted = paint(&tree, &layout, font);
    (layout, painted, resolved_width)
}

fn matches_reference(painted: &Painted, expected: &Buffer, origin: [f32; 2]) -> bool {
    let runs: Vec<_> = expected.layout_runs().filter(|run| !run.glyphs.is_empty()).collect();
    if painted.texts.len() != runs.len() { return false; }
    painted.texts.iter().zip(runs).all(|(draw, run)| {
        let Some(shaped) = &draw.shaped else { return false };
        draw.origin == [origin[0], origin[1] + run.line_top]
            && (shaped.baseline - (run.line_y - run.line_top)).abs() < 0.001
            && shaped.glyphs.len() == run.glyphs.len()
            && shaped.glyphs.iter().zip(run.glyphs).all(|(a, b)| {
                (a.start, a.end, a.font_id, a.glyph_id, a.level) == (b.start, b.end, b.font_id, b.glyph_id, b.level)
                    && (a.x - b.x).abs() < 0.001 && (a.y - b.y).abs() < 0.001
                    && (a.w - b.w).abs() < 0.001
                    && (a.x_offset - b.x_offset).abs() < 0.001
                    && (a.y_offset - b.y_offset).abs() < 0.001
            })
    })
}

fn full_glyph_coverage(painted: &Painted, text: &str) -> bool {
    text.char_indices().filter(|(_, ch)| *ch != ' ').all(|(start, ch)| {
        painted.texts.iter().filter_map(|draw| draw.shaped.as_ref()).flat_map(|run| &run.glyphs)
            .any(|glyph| glyph.start <= start && glyph.end >= start + ch.len_utf8())
    })
}

#[test]
fn normal_line_breaks_follow_raw_width_in_both_pixel_rounding_phases() {
    let mut font = fonts();
    let mut failures = Vec::new();
    for dpi in [1.0, 1.5, 2.0] {
        let (text, width) = boundary_text(&mut font, dpi);
        let base = width.floor();
        // D+ fits the complete line before snapping; D- must wrap. Both remain
        // between base and base+0.5 so phase alone changes final pixel width.
        let plus = width + (base + 0.5 - width) / 2.0;
        let minus = width - (width - base) / 2.0;
        for (case, raw_width, rows) in [("D+", plus, 1), ("D-", minus, 2)] {
            for (phase_name, phase) in [("down", 0.0), ("up", (1.0 - raw_width.fract()) / 2.0)] {
                let (layout, painted, resolved_width) = sample(&mut font, &text, raw_width, phase, dpi, false);
                let content = layout.content_rect(2).unwrap();
                let snap = |v: f32| (v + 0.5).floor();
                let snapped = snap(24.0 + phase + resolved_width) - snap(24.0 + phase);
                assert_eq!(content.w, snapped, "real Taffy edge rounding must match the phase fixture");
                assert_eq!(snapped, base + if phase_name == "up" { 1.0 } else { 0.0 });
                let oracle = reference(&mut font, &text, Some(resolved_width), dpi, Wrap::Word, false);
                assert_eq!(oracle.layout_runs().count(), rows, "raw-width reference must distinguish D+/D-");
                let height_ok = content.h == rows as f32 * 24.0 * dpi;
                let coverage = full_glyph_coverage(&painted, &text);
                let shape_ok = matches_reference(&painted, &oracle, [content.x, content.y]);
                let glyph_rows: Vec<_> = painted.texts.iter().map(|draw| (draw.origin,
                    draw.shaped.as_ref().map(|run| run.glyphs.iter().map(|glyph| (glyph.start, glyph.end)).collect::<Vec<_>>()))).collect();
                println!("normal {case}/{phase_name} dpi={dpi} text={text:?} natural={width:.6} raw={resolved_width:.6} phase={phase:.6} snapped={} measured_h={} expected_rows={rows} painted_rows={} full_glyph_coverage={coverage} shape_match={shape_ok} glyph_rows={glyph_rows:?}",
                    content.w, content.h, painted.texts.len());
                if !height_ok || !coverage || !shape_ok {
                    failures.push(format!("{case}/{phase_name} dpi={dpi}: height={height_ok} full_glyph_coverage={coverage} shape={shape_ok}"));
                }
            }
        }
    }
    assert!(failures.is_empty(), "normal measure/paint fractional-width disagreement:\n{}", failures.join("\n"));
}

#[test]
fn normal_wrap_width_is_fresh_after_author_updates_and_scroll_translation() {
    let mut font = fonts();
    let mut failures = Vec::new();
    for dpi in [1.0, 1.5, 2.0] {
        let (text, natural) = boundary_text(&mut font, dpi);
        let floor = natural.floor();
        let plus = natural + (floor + 0.5 - natural) / 2.0;
        let minus = natural - (natural - floor) / 2.0;
        let mut tree = Tree::new();
        tree.replay(&parse_ops(&format!(concat!(
            "c\x1f1\x1fROOT\x1ey\x1f1\x1fdisplay\x1fblock\x1e",
            "y\x1f1\x1ffont-family\x1f{family}\x1ey\x1f1\x1ffont-size\x1f16px\x1e",
            "y\x1f1\x1fline-height\x1f24px\x1ey\x1f1\x1ftext-align\x1fleft\x1e",
            "c\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1e",
            "y\x1f2\x1fdisplay\x1fblock\x1ey\x1f2\x1fposition\x1fabsolute\x1e",
            "y\x1f2\x1fleft\x1f16px\x1ey\x1f2\x1ftop\x1f16px\x1e",
            "y\x1f2\x1fheight\x1f48px\x1ey\x1f2\x1foverflow-y\x1fauto\x1e",
            "c\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-\x1es\x1f3\x1f{text}\x1e",
            "y\x1f3\x1fdisplay\x1fblock\x1ey\x1f3\x1fbox-sizing\x1fborder-box\x1e",
            "y\x1f3\x1fwidth\x1f100%\x1ey\x1f3\x1fpadding\x1f2px 3.25px\x1e",
            "y\x1f3\x1fborder\x1f1.25px solid #000\x1ey\x1f3\x1fwhite-space\x1fnormal\x1e",
            "c\x1f4\x1fdiv\x1ei\x1f4\x1f2\x1f-\x1e",
            "y\x1f4\x1fdisplay\x1fblock\x1ey\x1f4\x1fheight\x1f160px"
        ), family = FAMILY, text = text)));
        // Re-resolve/rebuild is the runtime geometry contract after author/HMR
        // updates. This does not claim to test the filesystem watcher itself.
        for (revision, requested) in [plus, minus, plus].into_iter().enumerate() {
            tree.replay(&parse_ops(&format!("y\x1f2\x1fwidth\x1f{}px", requested / dpi + 9.0)));
            tree.resolve_native_styles_scaled(ThemeKind::Light, 400.0, 240.0, dpi);
            let Some(Dim::Px(parent_width)) = tree.get(2).unwrap().style.width else { panic!("parent width") };
            let style = &tree.get(3).unwrap().style;
            let border = style.effective_border();
            let raw_width = parent_width - border.left - border.right - style.padding.left - style.padding.right;
            assert!((raw_width - requested).abs() < 0.0001);
            let oracle = reference(&mut font, &text, Some(raw_width), dpi, Wrap::Word, false);
            assert_eq!(oracle.layout_runs().count(), if revision == 1 { 2 } else { 1 });
            let mut layout = VLayout::build_with_font(&tree, 400.0 * dpi, 240.0 * dpi, Some(&mut font)).unwrap();
            let content = layout.content_rect(3).unwrap();
            let before = paint(&tree, &layout, &mut font);
            let before_ok = full_glyph_coverage(&before, &text)
                && matches_reference(&before, &oracle, [content.x, content.y]);
            let mut offsets = std::collections::HashMap::from([(2, 11.0 * dpi)]);
            layout.apply_scroll(&tree, &mut offsets);
            assert_eq!(offsets[&2], 11.0 * dpi, "fixture must actually scroll");
            let moved = layout.content_rect(3).unwrap();
            assert_eq!(moved.x, content.x);
            assert_eq!(moved.y, content.y - offsets[&2]);
            assert_eq!((moved.w, moved.h), (content.w, content.h));
            let after = paint(&tree, &layout, &mut font);
            let after_ok = full_glyph_coverage(&after, &text)
                && matches_reference(&after, &oracle, [moved.x, moved.y]);
            println!("author-update revision={revision} dpi={dpi} raw={raw_width:.6} snapped={} height={} scroll={} before_shape={before_ok} after_shape={after_ok}",
                content.w, content.h, offsets[&2]);
            if !before_ok || !after_ok {
                failures.push(format!("revision={revision} dpi={dpi} before={before_ok} after={after_ok}"));
            }
        }
    }
    assert!(failures.is_empty(), "raw text width must be snapshot-local and invariant under scrolling:\n{}", failures.join("\n"));
}

#[test]
fn nowrap_ellipsis_still_uses_the_exact_snapped_content_width() {
    let mut font = fonts();
    for dpi in [1.0, 1.5, 2.0] {
        let (text, width) = boundary_text(&mut font, dpi);
        let base = width.floor();
        for raw_width in [width + (base + 0.5 - width) / 2.0, width - (width - base) / 2.0] {
            for phase in [0.0, (1.0 - raw_width.fract()) / 2.0] {
                let (layout, painted, resolved_width) = sample(&mut font, &text, raw_width, phase, dpi, true);
                let content = layout.content_rect(2).unwrap();
                let overflow = content.w < width;
                let oracle = reference(&mut font, &text, Some(content.w), dpi, Wrap::None, overflow);
                let synthetic = painted.texts.iter().filter_map(|draw| draw.shaped.as_ref()).flat_map(|run| &run.glyphs)
                    .any(|glyph| glyph.start == glyph.end && glyph.glyph_id != 0);
                println!("ellipsis dpi={dpi} natural={width:.6} raw={resolved_width:.6} phase={phase:.6} snapped={} synthetic={synthetic} expected={overflow}", content.w);
                assert_eq!(content.h, 24.0 * dpi, "nowrap remains a single measured row");
                assert_eq!(synthetic, overflow, "normal-width consistency must not introduce a +1px ellipsis tolerance");
                assert!(matches_reference(&painted, &oracle, [content.x, content.y]), "ellipsis glyph geometry stays constrained to exact painted content width");
            }
        }
    }
}

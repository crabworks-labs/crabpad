//! Static-text contracts for explicitly block-displayed elements owning their text.
//! No inline formatting or editable-control behavior is implied.

use std::{collections::BTreeSet, path::Path};
use cosmic_text::{Align, Attrs, Buffer, Color, Ellipsize, EllipsizeHeightLimit, Family,
    FontSystem, LayoutGlyph, Metrics, Shaping, SwashCache, Weight, Wrap, fontdb};
use crabpad_runtime::{render::{Renderer, Scene, SceneDraw}, vline::{AbsRect, Painted,
    StyleSet, Tree, VLayout, parse_ops, paint::{PaintOp, paint, to_line_spec},
    sheet::ThemeKind, style::{TextOverflowKind, WhiteSpaceKind}}};

const FAMILY: &str = "Noto Sans SC";
const VIEW: (f32, f32) = (480.0, 320.0);
const WORDS: &str = "alpha beta gamma delta epsilon zeta theta";

fn fonts() -> FontSystem {
    let mut db = fontdb::Database::new();
    let root = std::env::var_os("CRABPAD_TEST_FONT_DIR").map(std::path::PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts"));
    for name in ["NotoSansSC-Regular.ttf", "NotoSansSC-Bold.ttf"] {
        db.load_font_file(root.join(name)).expect("required bundled static-text font");
    }
    // Existing OS fonts supply Arabic/Hebrew/emoji, not downloaded fixtures. Missing
    // required faces/glyphs are failures, never skipped or accepted as tofu parity.
    #[cfg(windows)]
    {
        let windows = std::env::var_os("WINDIR").unwrap_or_else(|| "C:/Windows".into());
        for name in ["segoeui.ttf", "seguiemj.ttf", "seguisym.ttf"] {
            db.load_font_file(Path::new(&windows).join("Fonts").join(name))
                .expect("required installed Unicode test font");
        }
    }
    #[cfg(not(windows))]
    db.load_system_fonts();
    assert!(db.faces().any(|face| face.families.iter().any(|(name, _)| name == FAMILY)),
        "bundled family must be known, not an unnamed fallback");
    FontSystem::new_with_locale_and_db("en-US".into(), db)
}

fn declarations(tree: &mut Tree, id: u32, css: &str) {
    for declaration in css.split(';') {
        if let Some((key, value)) = declaration.split_once(':') {
            tree.replay(&parse_ops(&format!("y\x1f{id}\x1f{}\x1f{}", key.trim(), value.trim())));
        }
    }
}

fn element(tree: &mut Tree, id: u32, parent: u32, text: &str, css: &str) {
    tree.replay(&parse_ops(&format!("c\x1f{id}\x1fdiv\x1ei\x1f{id}\x1f{parent}\x1f-\x1es\x1f{id}\x1f{text}")));
    declarations(tree, id, &format!("display:block;box-sizing:content-box;min-width:0;margin:0;padding:0;border:0;{css}"));
}

fn tree() -> Tree {
    let mut tree = Tree::new();
    tree.replay(&parse_ops("c\x1f1\x1fROOT"));
    declarations(&mut tree, 1, &format!("display:block;font-family:'{FAMILY}';font-size:16px;line-height:24px;color:#000;text-align:left"));
    tree
}

fn compose(tree: &mut Tree, font: &mut FontSystem, dpi: f32) -> (VLayout, Painted) {
    tree.resolve_native_styles_scaled(ThemeKind::Light, VIEW.0, VIEW.1, dpi);
    let layout = VLayout::build_with_font(tree, VIEW.0 * dpi, VIEW.1 * dpi, Some(font)).expect("real runtime layout");
    let painted = paint(tree, &layout, font);
    (layout, painted)
}

fn sample(font: &mut FontSystem, text: &str, css: &str, dpi: f32) -> (Tree, VLayout, Painted) {
    let mut tree = tree();
    element(&mut tree, 2, 1, text, css);
    let (layout, painted) = compose(&mut tree, font, dpi);
    (tree, layout, painted)
}

fn reference(font: &mut FontSystem, text: &str, width: Option<f32>, dpi: f32, wrap: Wrap, ellipsis: bool) -> Buffer {
    let mut buffer = Buffer::new(font, Metrics::new(16.0 * dpi, 24.0 * dpi));
    buffer.set_wrap(wrap);
    buffer.set_size(width, None);
    buffer.set_ellipsize(if ellipsis { Ellipsize::End(EllipsizeHeightLimit::Lines(1)) } else { Ellipsize::None });
    buffer.set_text(text, &Attrs::new().family(Family::Name(FAMILY)).weight(Weight::NORMAL), Shaping::Advanced, Some(Align::Left));
    buffer.shape_until_scroll(font, false);
    buffer
}

fn synthetic(painted: &Painted) -> Vec<&LayoutGlyph> {
    painted.texts.iter().filter_map(|draw| draw.shaped.as_ref())
        .flat_map(|run| &run.glyphs).filter(|glyph| glyph.start == glyph.end && glyph.glyph_id != 0).collect()
}

fn assert_shape(painted: &Painted, expected: &Buffer, content: AbsRect, context: &str) {
    let runs: Vec<_> = expected.layout_runs().filter(|run| !run.glyphs.is_empty()).collect();
    assert_eq!(painted.texts.len(), runs.len(), "{context}: visual row count");
    for (draw, run) in painted.texts.iter().zip(runs) {
        let actual = draw.shaped.as_ref().expect("static block must preserve already-shaped glyphs");
        assert_eq!(actual.glyphs.len(), run.glyphs.len(), "{context}: glyph count");
        assert_eq!(draw.origin, [content.x, content.y + run.line_top], "{context}: line origin");
        assert_eq!(actual.baseline, run.line_y - run.line_top, "{context}: relative baseline");
        for (actual, expected) in actual.glyphs.iter().zip(run.glyphs) {
            assert_eq!((actual.start, actual.end, actual.font_id, actual.glyph_id, actual.level),
                (expected.start, expected.end, expected.font_id, expected.glyph_id, expected.level),
                "{context}: source cluster/font/glyph/bidi identity");
            for (name, actual, expected) in [("x", actual.x, expected.x), ("y", actual.y, expected.y),
                ("advance", actual.w, expected.w), ("x_offset", actual.x_offset, expected.x_offset),
                ("y_offset", actual.y_offset, expected.y_offset)] {
                assert!(actual.is_finite() && (actual - expected).abs() < 0.001,
                    "{context}: {name} actual={actual} expected={expected}");
            }
        }
    }
}

#[test]
fn normal_and_nowrap_share_css_only_whitespace_normalization() {
    let mut font = fonts();
    let raw = " \talpha\r\n\u{c} beta  你 e\u{301} \u{a0}\u{a0}x\u{202f}y\u{2003}z \t";
    let normalized = "alpha beta 你 e\u{301} \u{a0}\u{a0}x\u{202f}y\u{2003}z";
    for dpi in [1.0, 1.5, 2.0] {
        for mode in ["normal", "nowrap"] {
            let css = format!("width:420px;white-space:{mode}");
            let (tree, layout, painted) = sample(&mut font, raw, &css, dpi);
            let (_, clean_layout, _) = sample(&mut font, normalized, &css, dpi);
            println!("normalization mode={mode} dpi={dpi} source={raw:?} draws={:?} content={:?}",
                painted.texts.iter().map(|draw| &draw.text).collect::<Vec<_>>(), layout.content_rect(2));
            assert_eq!(tree.get(2).unwrap().text, raw, "presentation must not mutate source text");
            assert_eq!(painted.texts.len(), 1, "CSS newlines/tabs/form-feed collapse instead of creating paragraphs");
            assert_eq!(painted.texts[0].text, normalized, "NBSP/NNBSP/em space survive; only CSS collapsible whitespace is removed");
            assert_eq!(layout.rects[&2], clean_layout.rects[&2], "measurement normalizes exactly the same text as paint");
        }
    }
}

#[test]
fn bounded_auto_height_normal_wraps_and_nowrap_stays_one_line() {
    let mut font = fonts();
    let raw = "alpha  beta\tgamma\r\ndelta\u{c}epsilon zeta theta";
    for dpi in [1.0, 1.5, 2.0] {
        for (mode, wrap) in [("nowrap", Wrap::None), ("normal", Wrap::Word)] {
            let (_, layout, painted) = sample(&mut font, raw, &format!("width:94px;white-space:{mode}"), dpi);
            let content = layout.content_rect(2).unwrap();
            let oracle = reference(&mut font, WORDS, Some(content.w), dpi, wrap, false);
            let rows = oracle.layout_runs().count();
            assert_eq!(rows == 1, mode == "nowrap", "reference must distinguish wrap modes");
            println!("bounded mode={mode} dpi={dpi} expected_rows={rows} content={content:?} actual_rows={}", painted.texts.len());
            assert_eq!(content.h, rows as f32 * 24.0 * dpi, "mode={mode} dpi={dpi}: full normalized measurement");
            assert_shape(&painted, &oracle, content, &format!("mode={mode} dpi={dpi}"));
        }
    }
}

#[test]
fn preserved_whitespace_modes_shape_full_source_and_reserve_blank_lines() {
    let mut font = fonts();
    let raw = "  Alpha  Beta\r\nSecond\tline\n\nLast line";
    let preserved = "  Alpha  Beta\nSecond\tline\n\nLast line";
    let collapsed = "Alpha Beta\nSecond line\n\nLast line";
    for dpi in [1.0,1.5,2.0] {
        for (mode, expected, wrap) in [("pre",preserved,Wrap::None),("pre-wrap",preserved,Wrap::Word),("pre-line",collapsed,Wrap::Word)] {
            let (tree, layout, painted) = sample(&mut font, raw, &format!("width:420px;white-space:{mode}"), dpi);
            let content = layout.content_rect(2).unwrap();
            let oracle = reference(&mut font, expected, Some(content.w), dpi, wrap, false);
            assert_eq!(tree.get(2).unwrap().text, raw, "{mode}: raw source is not rewritten");
            assert_eq!(content.h, 4.0*24.0*dpi, "{mode}: blank line consumes its line box");
            assert_shape(&painted, &oracle, content, &format!("preserved whitespace mode={mode} dpi={dpi}"));
        }
    }
}

#[test]
fn pre_wrap_wraps_words_without_emergency_splitting_and_pre_keeps_its_line() {
    let mut font = fonts();
    for dpi in [1.0,1.5,2.0] {
        for (mode, wrap) in [("pre",Wrap::None),("pre-wrap",Wrap::Word)] {
            let (_, layout, painted) = sample(&mut font, "alpha beta gamma delta", &format!("width:94px;white-space:{mode}"), dpi);
            let content = layout.content_rect(2).unwrap();
            let oracle = reference(&mut font, "alpha beta gamma delta", Some(content.w), dpi, wrap, false);
            assert_eq!(content.h, oracle.layout_runs().count() as f32*24.0*dpi, "{mode}: measurement follows its actual wrapping");
            assert_shape(&painted, &oracle, content, &format!("pre wrapping mode={mode} dpi={dpi}"));
        }
        let (_, layout, painted) = sample(&mut font, "antidisestablishmentarianism", "width:94px;white-space:pre-wrap", dpi);
        let content = layout.content_rect(2).unwrap();
        let oracle = reference(&mut font, "antidisestablishmentarianism", Some(content.w), dpi, Wrap::Word, false);
        assert_eq!(content.h,24.0*dpi,"pre-wrap does not insert emergency breaks without overflow-wrap");
        assert_shape(&painted, &oracle, content, "pre-wrap long word");
    }
}

#[test]
fn sole_preserved_text_child_uses_full_shaped_lines_and_keeps_dom_identity() {
    let mut font = fonts();
    let text = "  Alpha  Beta\nSecond line\n\nLast line";
    for dpi in [1.0,1.5,2.0] {
        for tag in ["pre","div"] {
            let mut tree = tree();
            tree.replay(&parse_ops(&format!("c\x1f2\x1f{tag}\x1ei\x1f2\x1f1\x1f-\x1et\x1f3\x1f{text}\x1ei\x1f3\x1f2\x1f-")));
            declarations(&mut tree,2,"width:420px;white-space:pre-wrap");
            let (layout, painted) = compose(&mut tree,&mut font,dpi);
            let content = layout.content_rect(3).unwrap();
            let oracle = reference(&mut font,text,Some(content.w),dpi,Wrap::Word,false);
            assert_eq!(tree.get(3).unwrap().text,text,"raw text-child value is unchanged");
            assert_eq!(tree.get(3).unwrap().parent,Some(2),"Vue text anchor identity survives");
            assert_eq!(content.h,4.0*24.0*dpi,"blank text line reserves its place");
            assert_shape(&painted,&oracle,content,&format!("sole pre-wrap text parent={tag} dpi={dpi}"));
            tree.replay(&parse_ops("c\x1f4\x1fspan\x1ei\x1f4\x1f2\x1f-\x1es\x1f4\x1fmixed"));
            let (_, mixed) = compose(&mut tree,&mut font,dpi);
            assert!(mixed.texts.iter().all(|draw| draw.shaped.is_none()),"mixed inline children are not silently promoted into a single-owner contract");
        }
    }
}

#[test]
fn normal_preserves_unbreakable_words_and_nbsp_instead_of_emergency_wrapping() {
    let mut font = fonts();
    for dpi in [1.0, 1.5, 2.0] {
        for text in ["antidisestablishmentarianism", "alpha\u{a0}beta\u{a0}gamma\u{a0}delta", "alpha\u{202f}beta\u{202f}gamma\u{202f}delta"] {
            let (_, layout, painted) = sample(&mut font, text, "width:94px;white-space:normal;overflow:visible", dpi);
            let content = layout.content_rect(2).unwrap();
            let oracle = reference(&mut font, text, Some(content.w), dpi, Wrap::Word, false);
            assert_eq!(oracle.layout_runs().count(), 1, "unbreakable reference {text:?}");
            let natural = oracle.layout_runs().next().unwrap().line_w;
            assert!(natural > content.w, "reference must actually overflow: {natural} <= {}", content.w);
            println!("unbreakable text={text:?} dpi={dpi} natural={natural} content={content:?} rows={}", painted.texts.len());
            assert_eq!(content.h, 24.0 * dpi, "CSS normal does not emergency-break this word");
            assert_shape(&painted, &oracle, content, text);
        }
        let (_, layout, painted) = sample(&mut font, "alpha beta gamma delta", "width:94px;white-space:normal", dpi);
        assert!(layout.rects[&2].h > 24.0 * dpi && painted.texts.len() > 1, "ordinary-space positive control wraps");
    }
}

#[test]
fn whitespace_inherits_with_explicit_normal_and_independent_sibling_controls() {
    let mut font = fonts();
    for dpi in [1.0, 1.5, 2.0] {
        let mut tree = tree();
        element(&mut tree, 2, 1, "", "width:94px;white-space:nowrap");
        element(&mut tree, 3, 2, WORDS, "width:94px");
        element(&mut tree, 4, 2, WORDS, "width:94px;white-space:normal");
        element(&mut tree, 5, 1, WORDS, "width:94px");
        let (layout, _) = compose(&mut tree, &mut font, dpi);
        assert_eq!(tree.get(3).unwrap().style.white_space, Some(WhiteSpaceKind::NoWrap), "inherit parent nowrap");
        assert_eq!(tree.get(4).unwrap().style.white_space, Some(WhiteSpaceKind::Normal), "explicit normal wins");
        assert_ne!(tree.get(5).unwrap().style.white_space, Some(WhiteSpaceKind::NoWrap), "sibling must not inherit another subtree");
        assert_eq!(layout.rects[&3].h, 24.0 * dpi);
        assert!(layout.rects[&4].h > layout.rects[&3].h);
        assert_eq!(layout.rects[&4].h, layout.rects[&5].h);
    }
}

#[test]
fn inherit_and_unset_clear_lower_priority_whitespace_declarations() {
    let mut font = fonts();
    for reset in ["inherit", "unset"] {
        let mut tree = tree();
        tree.styles = StyleSet::new("", "", "10\t,,,reset,,,\twhite-space\tnormal\n", "");
        assert_eq!(tree.styles.author.len(), 1, "reset selector must actually parse");
        element(&mut tree, 2, 1, "", "width:94px;white-space:nowrap");
        element(&mut tree, 3, 2, WORDS, &format!("width:94px;white-space:{reset}"));
        tree.replay(&parse_ops("p\x1f3\x1fclass\x1freset"));
        let mut control = tree.clone();
        control.nodes[3].as_mut().unwrap().inline_style.retain(|(name, _)| name != "white-space");
        let (control_layout, _) = compose(&mut control, &mut font, 1.0);
        assert_eq!(control.get(3).unwrap().style.white_space, Some(WhiteSpaceKind::Normal), "lower-priority declaration must be real");
        assert!(control_layout.rects[&3].h > 24.0, "normal control actually wraps");
        let (layout, painted) = compose(&mut tree, &mut font, 1.0);
        assert_eq!(tree.get(3).unwrap().style.white_space, Some(WhiteSpaceKind::NoWrap), "{reset} must clear the stylesheet's normal before inheritance");
        assert_eq!(layout.rects[&3].h, 24.0, "{reset}: behavior, not just parsed field");
        assert_eq!(painted.texts.len(), 1);
    }
}

#[test]
fn text_overflow_is_not_implicitly_inherited_to_block_owned_text() {
    let mut font = fonts();
    let mut tree = tree();
    element(&mut tree, 2, 1, "", "width:94px;text-overflow:ellipsis;white-space:nowrap");
    element(&mut tree, 3, 2, WORDS, "width:94px;overflow:hidden");
    let (layout, painted) = compose(&mut tree, &mut font, 1.0);
    assert_ne!(tree.get(3).unwrap().style.text_overflow, Some(TextOverflowKind::Ellipsis));
    assert!(synthetic(&painted).is_empty(), "parent's ellipsis cannot migrate to child owner");
    let content = layout.content_rect(3).unwrap();
    let oracle = reference(&mut font, WORDS, Some(content.w), 1.0, Wrap::None, false);
    assert_shape(&painted, &oracle, content, "non-inherited ellipsis");
}

#[test]
fn ellipsis_keeps_synthetic_glyphs_without_changing_full_text_layout() {
    let mut font = fonts();
    for dpi in [1.0, 1.5, 2.0] {
        let (_, clip_layout, _) = sample(&mut font, WORDS, "width:94px;white-space:nowrap;overflow:hidden;text-overflow:clip", dpi);
        let (_, layout, painted) = sample(&mut font, WORDS, "width:94px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis", dpi);
        assert_eq!(layout.rects, clip_layout.rects, "ellipsis never participates in measurement");
        assert_eq!(layout.content_rects, clip_layout.content_rects);
        let glyphs = synthetic(&painted);
        println!("ellipsis dpi={dpi} content={:?} synthetic={:?}", layout.content_rect(2),
            glyphs.iter().map(|glyph| (glyph.start, glyph.end, glyph.glyph_id, glyph.x, glyph.w)).collect::<Vec<_>>());
        assert!(!glyphs.is_empty(), "must emit actual synthetic shaped glyphs, not a shortened string");
        assert!(glyphs.iter().all(|glyph| WORDS.is_char_boundary(glyph.start)));
        let content = layout.content_rect(2).unwrap();
        let oracle = reference(&mut font, WORDS, Some(content.w), dpi, Wrap::None, true);
        assert_shape(&painted, &oracle, content, "ellipsis");
        // Auto-width/intrinsic control: adding ellipsis cannot shrink a fitting owner.
        let (_, plain, _) = sample(&mut font, WORDS, "position:absolute;white-space:nowrap;overflow:hidden;text-overflow:clip", dpi);
        let (_, elided, _) = sample(&mut font, WORDS, "position:absolute;white-space:nowrap;overflow:hidden;text-overflow:ellipsis", dpi);
        assert_eq!(plain.rects, elided.rects, "intrinsic owner dimensions must remain full-text dimensions");
        assert!(elided.content_rect(2).unwrap().w > content.w);
    }
}

#[test]
fn fitting_empty_visible_clip_and_other_overflow_modes_do_not_add_ellipsis() {
    let mut font = fonts();
    for dpi in [1.0, 1.5, 2.0] {
        let fit = "中文测试";
        let oracle = reference(&mut font, fit, None, dpi, Wrap::None, false);
        let fit_width = oracle.layout_runs().next().unwrap().line_w;
        for (text, css) in [
            (fit, format!("width:{}px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis", fit_width / dpi)),
            ("", "width:94px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis".into()),
            (" \t\r\n\u{c} ", "width:94px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis".into()),
            (WORDS, "width:94px;white-space:nowrap;overflow:visible;text-overflow:ellipsis".into()),
            (WORDS, "width:94px;white-space:nowrap;overflow:hidden;text-overflow:clip".into()),
            (WORDS, "width:94px;white-space:normal;overflow:hidden;text-overflow:ellipsis".into()),
            (WORDS, "width:94px;white-space:nowrap;overflow:clip;text-overflow:ellipsis".into()),
            (WORDS, "width:94px;white-space:nowrap;overflow:auto;text-overflow:ellipsis".into()),
            (WORDS, "width:94px;white-space:nowrap;overflow:scroll;text-overflow:ellipsis".into()),
            (WORDS, "width:94px;white-space:nowrap;overflow-x:visible;overflow-y:hidden;text-overflow:ellipsis".into()),
        ] {
            let (_, layout, painted) = sample(&mut font, text, &css, dpi);
            assert!(synthetic(&painted).is_empty(), "negative ellipsis control dpi={dpi} text={text:?} css={css}");
            if text == fit {
                assert!((layout.content_rect(2).unwrap().w - fit_width).abs() < 0.001, "fixture must exactly fit, not approximately fit");
                assert_shape(&painted, &reference(&mut font, fit, Some(fit_width), dpi, Wrap::None, false), layout.content_rect(2).unwrap(), "exact fit");
            }
            if text.is_empty() || text.starts_with(' ') {
                assert!(painted.texts.is_empty(), "empty/collapsed-empty emits neither text nor ellipsis");
                assert_eq!(layout.content_rect(2).unwrap().h, 0.0);
            }
        }
    }
}

#[test]
fn ellipsis_does_not_borrow_the_legacy_one_pixel_wrap_tolerance() {
    let mut font = fonts();
    for dpi in [1.0, 1.5, 2.0] {
        let text = "boundaryText";
        let oracle = reference(&mut font, text, None, dpi, Wrap::None, false);
        let natural = oracle.layout_runs().next().unwrap().line_w;
        let width = natural.floor();
        assert!(natural > width && natural - width < 1.0, "fixture needs subpixel overflow, got {natural}");
        let (_, layout, painted) = sample(&mut font, text, &format!("width:{}px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis", width / dpi), dpi);
        assert_eq!(layout.content_rect(2).unwrap().w, width);
        assert!(!synthetic(&painted).is_empty(), "actual overflow {natural}>{width} must not be hidden by +1px shaping slack dpi={dpi}");
    }
}

fn render(painted: &Painted, font: &mut FontSystem, dpi: f32, decorations: bool) -> (u32, Vec<u8>) {
    let mut renderer = Renderer::new_offscreen((VIEW.0 * dpi) as u32, (VIEW.1 * dpi) as u32);
    renderer.set_clear([1.0; 4]);
    let mut scene = Scene::new(font);
    let mut swash = SwashCache::new();
    scene.set_background(&painted.quads);
    scene.set_shadows(if decorations { &painted.shadows } else { &[] });
    let lines: Vec<_> = painted.texts.iter().map(to_line_spec).collect();
    scene.set_lines(&renderer.queue, font, &mut swash, &mut renderer.atlas, &lines);
    renderer.upload(&mut scene);
    renderer.set_draw_order(painted.order.iter().filter_map(|op| match *op {
        PaintOp::Quad(index) if decorations => Some(SceneDraw::Quad(index)),
        PaintOp::Shadow(index) if decorations => Some(SceneDraw::Shadow(index)),
        PaintOp::PushOpacity(alpha) => Some(SceneDraw::PushOpacity(alpha)),
        PaintOp::PopOpacity => Some(SceneDraw::PopOpacity),
        PaintOp::Text(index) => Some(SceneDraw::Text(index)),
        PaintOp::Clip(clip) => Some(SceneDraw::Clip(clip)),
        PaintOp::PushTransform(matrix) => Some(SceneDraw::PushTransform(matrix)), PaintOp::PopTransform => Some(SceneDraw::PopTransform),
        PaintOp::PushRoundedClip(clip) => Some(SceneDraw::PushRoundedClip(clip)), PaintOp::PopRoundedClip => Some(SceneDraw::PopRoundedClip),
        _ => None,
    }).collect());
    renderer.ensure_offscreen();
    renderer.draw(renderer.offscreen_view());
    renderer.poll_wait();
    let (width, _, pixels) = renderer.read_offscreen();
    (width, pixels)
}

fn ink(width: u32, pixels: &[u8]) -> BTreeSet<(i32, i32)> {
    pixels.chunks_exact(4).enumerate().filter(|(_, pixel)| pixel[..3].iter().any(|value| *value < 255))
        .map(|(index, _)| ((index % width as usize) as i32, (index / width as usize) as i32)).collect()
}

#[test]
fn ellipsis_gpu_pixels_match_cosmic_and_remain_bounded_even_below_one_glyph() {
    let mut font = fonts();
    for dpi in [1.0, 1.5, 2.0] {
        for width in [94.0, 1.0, 0.0] {
            let (_, layout, painted) = sample(&mut font, WORDS,
                &format!("width:{width}px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;padding:6px;border:2px solid #00f;margin:12px"), dpi);
            let content = layout.content_rect(2).unwrap();
            let (w, pixels) = render(&painted, &mut font, dpi, false);
            let actual = ink(w, &pixels);
            assert!(actual.iter().all(|&(x, y)| (x as f32) >= content.x && (x as f32) < content.x + content.w
                && (y as f32) >= layout.rects[&2].y && (y as f32) < layout.rects[&2].y + layout.rects[&2].h),
                "text escaped assigned bounds width={width} dpi={dpi} content={content:?}");
            if width == 0.0 {
                assert!(actual.is_empty() && painted.texts.is_empty(), "zero content width must never draw a partial ellipsis in padding");
                continue;
            }
            let mut oracle = reference(&mut font, WORDS, Some(content.w), dpi, Wrap::None, true);
            let mut expected = BTreeSet::new();
            oracle.draw(&mut font, &mut SwashCache::new(), Color::rgb(0, 0, 0), |x, y, width, height, color| {
                if color.a() == 0 { return; }
                for y in y..y + height as i32 {
                    for x in x..x + width as i32 {
                        let (x, y) = (x + content.x as i32, y + content.y as i32);
                        if x >= content.x as i32 && (x as f32) < content.x + content.w { expected.insert((x, y)); }
                    }
                }
            });
            let mismatch = actual.symmetric_difference(&expected).count();
            println!("GPU dpi={dpi} width={width} content={content:?} expected_ink={} actual_ink={} mismatch={mismatch}", expected.len(), actual.len());
            assert_eq!(mismatch, 0, "real Scene must rasterize synthetic glyphs, including clipped glyph fragments");
            if width == 94.0 {
                assert!(!expected.is_empty());
                let mut stripped = painted.clone();
                for draw in &mut stripped.texts {
                    if let Some(run) = &mut draw.shaped { run.glyphs.retain(|glyph| glyph.start != glyph.end); }
                }
                let (w, without) = render(&stripped, &mut font, dpi, false);
                assert_ne!(actual, ink(w, &without), "removing synthetic glyphs must visibly change GPU pixels");
            }
        }
    }
}

#[test]
fn own_text_clip_restores_ancestor_and_sibling_scopes_without_clipping_decorations() {
    let mut font = fonts();
    for dpi in [1.0, 1.5, 2.0] {
        let mut tree = tree();
        element(&mut tree, 2, 1, "", "position:absolute;left:30px;top:30px;width:150px;height:100px;padding:8px;border:3px solid #00f;overflow:hidden");
        element(&mut tree, 3, 2, WORDS, "width:110px;height:24px;margin-left:60px;padding:6px;border:2px solid #00f;box-shadow:0 0 4px #000;background:#00ff00;color:#ff0000;white-space:nowrap;overflow:hidden;text-overflow:ellipsis");
        element(&mut tree, 4, 2, "sibling", "position:absolute;left:8px;top:70px;width:200px;height:24px;color:#0000ff;white-space:nowrap");
        element(&mut tree, 5, 1, "outside", "position:absolute;left:10px;top:200px;width:150px;height:24px;color:#000000;white-space:nowrap");
        let (layout, painted) = compose(&mut tree, &mut font, dpi);
        let parent = layout.rects[&2];
        let own = layout.rects[&3];
        let content = layout.content_rect(3).unwrap();
        let ancestor = [parent.x + 3.0 * dpi, parent.y + 3.0 * dpi, parent.w - 6.0 * dpi, parent.h - 6.0 * dpi];
        let mut active_clip = None;
        let mut seen = [false; 5];
        for op in &painted.order {
            match *op {
                PaintOp::Clip(clip) => active_clip = clip,
                PaintOp::Text(index) => {
                    let text = &painted.texts[index];
                    if text.color == [1.0, 0.0, 0.0, 1.0] {
                        let expected = [content.x, own.y + 2.0 * dpi,
                            (ancestor[0] + ancestor[2] - content.x).min(content.w), own.h - 4.0 * dpi];
                        assert_eq!(active_clip, Some(expected), "own text gets content-inline/padding-block intersected with ancestor clip");
                        seen[0] = true;
                    } else if text.text == "sibling" {
                        assert_eq!(active_clip, Some(ancestor), "later sibling must not retain previous owner's text clip");
                        seen[1] = true;
                    } else if text.text == "outside" {
                        assert_eq!(active_clip, None, "ancestor clip is restored after subtree");
                        seen[2] = true;
                    }
                }
                PaintOp::Quad(index) => {
                    let quad = &painted.quads[index];
                    if quad.color == [0.0, 1.0, 0.0, 1.0] {
                        assert_eq!(active_clip, Some(ancestor), "own background is not clipped to content");
                        seen[3] = true;
                    }
                }
                PaintOp::Shadow(index) => {
                    assert!(index < painted.shadows.len());
                    assert_eq!(active_clip, Some(ancestor), "own shadow is only ancestor-clipped");
                    seen[4] = true;
                }
                _ => {}
            }
        }
        assert!(seen.into_iter().all(|value| value), "all independent paint-scope controls must execute: {seen:?}");
        let (w, pixels) = render(&painted, &mut font, dpi, true);
        let pixel = |x: f32, y: f32| { let i = (y as usize * w as usize + x as usize) * 4; &pixels[i..i + 4] };
        assert_eq!(pixel(own.x + 3.0 * dpi, own.y + 3.0 * dpi), [0, 255, 0, 255], "background remains visible inside padding outside own text clip");
        assert_eq!(pixel(own.x, own.y + 8.0 * dpi), [0, 0, 255, 255], "own border remains visible");
        assert!(pixel(own.x - 2.0 * dpi, own.y + 8.0 * dpi)[0] < 255, "own shadow remains visible beyond border");
        let red: Vec<_> = pixels.chunks_exact(4).enumerate().filter(|(_, p)| p[0] > 150 && p[1] < 100 && p[2] < 100).collect();
        assert!(!red.is_empty(), "red owner text must actually render");
        assert!(red.iter().all(|(index, _)| {
            let x = (*index % w as usize) as f32;
            x >= content.x && x < (content.x + content.w).min(ancestor[0] + ancestor[2])
        }), "red text must be bounded by both owner and ancestor");
    }
}

#[test]
fn unicode_shaping_preserves_clusters_fonts_and_rtl_geometry_at_every_dpi() {
    let mut font = fonts();
    for dpi in [1.0, 1.5, 2.0] {
        for text in ["中文边界测试中文边界测试", "e\u{301} cafe\u{301} e\u{301} cafe\u{301} e\u{301}",
            "👩‍👩‍👧‍👦 🙂 👩‍👩‍👧‍👦 🙂", "אבגדהוזחט יכלמנסעפצ קרשתאבגד", "العربية العربية العربية العربية", "start אבגדהוזחט 中文 e\u{301} 🙂 end"] {
            let full = reference(&mut font, text, None, dpi, Wrap::None, false);
            assert!(full.layout_runs().flat_map(|run| run.glyphs).all(|glyph| glyph.glyph_id != 0), "missing required glyph is not parity: {text:?}");
            for (width, ellipsis) in [(94.0, true), (420.0, false)] {
                let (_, layout, painted) = sample(&mut font, text, &format!("width:{width}px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis"), dpi);
                let content = layout.content_rect(2).unwrap();
                let oracle = reference(&mut font, text, Some(content.w), dpi, Wrap::None, ellipsis);
                assert_shape(&painted, &oracle, content, &format!("unicode dpi={dpi} text={text:?}"));
                assert!(painted.texts.iter().flat_map(|draw| &draw.shaped.as_ref().unwrap().glyphs)
                    .all(|glyph| text.is_char_boundary(glyph.start) && text.is_char_boundary(glyph.end)), "no byte truncation");
                assert_eq!(!synthetic(&painted).is_empty(), ellipsis, "unicode fixture must distinguish overflowing and fitting cases");
            }
        }
    }
}

#[test]
fn anonymous_flex_grid_and_text_children_remain_on_their_existing_path() {
    let mut font = fonts();
    for display in ["flex", "grid"] {
        let (_, plain, before) = sample(&mut font, WORDS, &format!("display:{display};width:94px"), 1.0);
        let (_, layout, painted) = sample(&mut font, WORDS, &format!("display:{display};width:94px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis"), 1.0);
        assert_eq!(layout.text_rects, plain.text_rects, "anonymous {display} geometry is outside this slice");
        assert_eq!(painted.texts.iter().map(|draw| (&draw.text, draw.origin)).collect::<Vec<_>>(),
            before.texts.iter().map(|draw| (&draw.text, draw.origin)).collect::<Vec<_>>());
        assert!(painted.texts.iter().all(|draw| draw.shaped.is_none()), "no accidental anonymous-text migration");
    }
    let mut tree = tree();
    element(&mut tree, 2, 1, "", "width:94px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis");
    tree.replay(&parse_ops(&format!("t\x1f3\x1f{WORDS}\x1ei\x1f3\x1f2\x1f-")));
    let (_, painted) = compose(&mut tree, &mut font, 1.0);
    assert_ne!(tree.get(3).unwrap().style.text_overflow, Some(TextOverflowKind::Ellipsis));
    assert!(painted.texts.iter().all(|draw| draw.shaped.is_none()), "text-child line ownership not silently inferred from its parent");
}

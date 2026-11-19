use crabpad_runtime::vline::{Tree, VLayout, Style, parse_ops, paint::{paint, PaintOp}, sheet::ThemeKind};
use cosmic_text::FontSystem;

fn fixture() -> Tree {
    let mut tree = Tree::new();
    tree.replay(&parse_ops(concat!(
        "c\x1f1\x1fROOT\x1ey\x1f1\x1fuser-select\x1fnone\x1e",
        "c\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1es\x1f2\x1fSelectable text\x1e",
        "y\x1f2\x1fdisplay\x1fblock\x1ey\x1f2\x1fwidth\x1f200px\x1ey\x1f2\x1fheight\x1f32px\x1e",
        "y\x1f2\x1ffont-size\x1f16px\x1ey\x1f2\x1fline-height\x1f24px\x1e",
        "p\x1f2\x1f__documentSelectionStart\x1f0\x1ep\x1f2\x1f__documentSelectionEnd\x1f10"
    )));
    tree
}

fn selections(painted: &crabpad_runtime::vline::paint::Painted) -> Vec<usize> {
    painted.quads.iter().enumerate().filter(|(_, quad)| quad.color[2] > 0.8
        && quad.color[0] < 0.3 && quad.color[3] < 0.6 && quad.rect[2] > 2.0).map(|(index, _)| index).collect()
}

#[test]
fn user_select_text_overrides_ancestor_none_and_paints_before_glyphs_at_each_dpi() {
    for dpi in [1.0, 1.5, 2.0] {
        let mut tree = fixture();
        tree.replay(&parse_ops("y\x1f2\x1fuser-select\x1ftext"));
        tree.resolve_native_styles_scaled(ThemeKind::Light, 260.0, 100.0, dpi);
        let mut font = FontSystem::new();
        let layout = VLayout::build_with_font(&tree, 260.0*dpi, 100.0*dpi, Some(&mut font)).unwrap();
        let painted = paint(&tree, &layout, &mut font);
        let highlights = selections(&painted);
        assert_eq!(highlights.len(), 1, "explicit text selection must reach paint dpi={dpi}");
        let first_text = painted.order.iter().position(|op| matches!(op, PaintOp::Text(_))).unwrap();
        let highlight = painted.order.iter().position(|op| *op == PaintOp::Quad(highlights[0])).unwrap();
        assert!(highlight < first_text, "selection is behind text, not an opaque overlay");
        assert!(painted.quads[highlights[0]].rect[2] > 50.0*dpi);
        assert!(painted.quads[highlights[0]].rect[2] < 200.0*dpi);
        tree.replay(&parse_ops("y\x1f2\x1fuser-select\x1fnone"));
        tree.resolve_native_styles_scaled(ThemeKind::Light, 260.0, 100.0, dpi);
        let layout = VLayout::build_with_font(&tree, 260.0*dpi, 100.0*dpi, Some(&mut font)).unwrap();
        assert!(selections(&paint(&tree, &layout, &mut font)).is_empty(), "none removes the actual highlight, not just a diagnostic name");
    }
}

#[test]
fn user_select_rejects_unknown_values_and_initial_unset_restore_auto_used_none() {
    for value in ["contain", "unknown", "", "text none"] {
        assert!(!Style::default().apply("user-select", value), "{value:?} cannot be recognized without a consumer");
    }
    for keyword in ["initial", "unset", "inherit", "auto"] {
        let mut tree = fixture();
        tree.replay(&parse_ops(&format!("y\x1f2\x1fuser-select\x1ftext\x1ey\x1f2\x1fuser-select\x1f{keyword}")));
        tree.resolve_native_styles(ThemeKind::Light, 260.0, 100.0);
        let mut font = FontSystem::new();
        let layout = VLayout::build_with_font(&tree, 260.0, 100.0, Some(&mut font)).unwrap();
        assert!(selections(&paint(&tree, &layout, &mut font)).is_empty(), "auto used value under none at {keyword}");
    }
}

#[test]
fn user_select_diagnostics_do_not_certify_contain_or_invalid_values() {
    for property in ["user-select", "-webkit-user-select"] {
        for value in ["auto", "text", "none", "all"] {
            assert_eq!(crabpad_runtime::vline::diagnostics::declaration_capability(property, value).0,
                "bounded", "actual bounded consumer: {property}: {value}");
        }
        assert_eq!(crabpad_runtime::vline::diagnostics::declaration_capability(property, "unknown").0, "invalid");
        assert_eq!(crabpad_runtime::vline::diagnostics::declaration_capability(property, "contain").0, "unsupported");
    }
}

#[test]
fn static_selection_hit_geometry_uses_the_painted_whitespace_alignment_and_fractional_wrap() {
    use crabpad_runtime::vline::paint::static_text_geometry;
    for dpi in [1.0, 1.5, 2.0] {
        for (white_space, source, expected) in [
            ("normal", "  A\t你   e\u{301}Z  ", "A 你 e\u{301}Z"),
            ("pre-wrap", "A😀\n你 e\u{301}Z", "A😀\n你 e\u{301}Z"),
            ("pre-line", "A😀\n   你 e\u{301}Z", "A😀\n你 e\u{301}Z"),
        ] {
            let mut tree = fixture();
            tree.replay(&parse_ops(&format!("s\x1f2\x1f{source}\x1ey\x1f2\x1fuser-select\x1ftext\x1ey\x1f2\x1fwhite-space\x1f{white_space}\x1ey\x1f2\x1ftext-align\x1fcenter\x1ey\x1f2\x1fheight\x1f100px\x1ey\x1f2\x1fwidth\x1f150.25px")));
            tree.resolve_native_styles_scaled(ThemeKind::Light, 260.0, 180.0, dpi);
            let mut font = FontSystem::new();
            let layout = VLayout::build_with_font(&tree, 260.0*dpi, 180.0*dpi, Some(&mut font)).unwrap();
            let geometry = static_text_geometry(&tree, &layout, 2, &mut font).unwrap();
            assert_eq!(geometry.text(), expected, "selection copies the same collapsed/preserved text that paint consumes");
            let end = geometry.point(expected.len());
            assert_eq!(geometry.hit(end[0] + 0.1*dpi, end[1] + 6.0*dpi), expected.len(),
                "selection hit tracks the displayed aligned row dpi={dpi} mode={white_space}");
            let mut input = crabpad_runtime::input::TextInput::new(expected.into());
            input.select(0, expected.len());
            assert_eq!(input.selected_text(), expected);
            let painted = paint(&tree, &layout, &mut font);
            assert!(painted.texts.iter().all(|draw| !draw.text.contains('\t')),
                "selection and paint cannot use different whitespace expansion");
            assert_eq!(tree.get(2).unwrap().text, source, "the author's original text is not overwritten by selection normalization");
        }
    }
}

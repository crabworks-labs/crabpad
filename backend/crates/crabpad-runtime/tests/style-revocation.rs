use cosmic_text::FontSystem;
use crabpad_runtime::vline::{Tree, VLayout, StyleSet, parse_ops, sheet::ThemeKind, paint::paint};

fn page() -> Tree {
    let mut tree = Tree::new();
    tree.replay(&parse_ops(concat!(
        "c\x1f1\x1fROOT\x1ec\x1f2\x1fbutton\x1ei\x1f2\x1f1\x1f-\x1e",
        "p\x1f2\x1fclass\x1fcard\x1ey\x1f2\x1fdisplay\x1fblock\x1ey\x1f2\x1fwidth\x1f120px\x1ey\x1f2\x1fheight\x1f60px\x1e",
        "y\x1f2\x1ffont-size\x1f20px\x1ey\x1f2\x1fline-height\x1f28px\x1es\x1f2\x1fAuthor text",
    )));
    tree
}

fn resolve(tree: &mut Tree, dpi: f32) -> (VLayout, crabpad_runtime::vline::Painted) {
    tree.resolve_native_styles_scaled(ThemeKind::Light, 300.0, 180.0, dpi);
    let mut font = FontSystem::new();
    let layout = VLayout::build_with_font(tree, 300.0*dpi, 180.0*dpi, Some(&mut font)).unwrap();
    let painted = paint(tree, &layout, &mut font);
    (layout, painted)
}

#[test]
fn rejected_inline_values_preserve_the_accepted_declaration_before_and_after_resolve() {
    for (key, valid, invalid) in [
        ("letter-spacing", "3px", "NaNpx"), ("border-top-color", "red", "not-a-color"),
        ("border-top-left-radius", "20px", "-3px"), ("text-decoration", "underline red", "unknown-line"),
        ("visibility", "hidden", "unknown-visibility"), ("width", "90px", "50bananas"),
        ("transform", "translateX(10px)", "matrix(1,0,0,1,NaN,0)"),
    ] {
        let mut tree = page();
        tree.replay(&parse_ops(&format!("y\x1f2\x1f{key}\x1f{valid}")));
        let before = resolve(&mut tree, 1.5);
        let style = tree.get(2).unwrap().style.clone();
        tree.replay(&parse_ops(&format!("y\x1f2\x1f{key}\x1f{invalid}")));
        assert_eq!(tree.get(2).unwrap().inline_style.iter().find(|(name,_)|name==key).unwrap().1, valid,
            "rejected inline syntax is not a replacement author target: {key}: {invalid}");
        let after = resolve(&mut tree, 1.5);
        assert_eq!(tree.get(2).unwrap().style, style, "last accepted style survives a rejected value: {key}");
        assert_eq!(before.0.rects, after.0.rects, "invalid declaration cannot alter geometry");
        assert_eq!(before.1.quads, after.1.quads, "invalid declaration cannot alter painted geometry");
    }
}

#[test]
fn removing_inline_declarations_restores_sheet_values_and_unsets_pending_em_and_math() {
    for dpi in [1.0,1.5,2.0] {
        let mut tree = page();
        tree.styles = StyleSet::new("", "", concat!(
            "1000\t,,,card,,,\twidth\t80px\tletter-spacing\t1px\tborder\t2px solid blue\tborder-top-left-radius\t0\ttext-decoration\tnone\tvisibility\tvisible\n",
        ), "");
        for (key,value) in [("width","min(180px, 60%)"),("letter-spacing","0.2em"),
            ("border-top-color","red"),("border-top-left-radius","1em"),
            ("text-decoration","underline red"),("visibility","hidden")] {
            tree.replay(&parse_ops(&format!("y\x1f2\x1f{key}\x1f{value}")));
        }
        resolve(&mut tree,dpi);
        for key in ["width","letter-spacing","border-top-color","border-top-left-radius","text-decoration","visibility"] {
            tree.replay(&parse_ops(&format!("y\x1f2\x1f{key}\x1f-")));
        }
        let (layout,painted) = resolve(&mut tree,dpi);
        let style = &tree.get(2).unwrap().style;
        assert_eq!(style.width,Some(crabpad_runtime::vline::style::Dim::Px(80.0*dpi)));
        assert_eq!(style.letter_spacing,Some(dpi));
        assert_eq!(style.effective_border_colors(),[Some([0.0,0.0,1.0,1.0]);4]);
        assert_eq!(style.text_decoration.lines,0);
        assert_eq!(style.visibility,Some(crabpad_runtime::vline::style::VisibilityKind::Visible));
        assert_eq!(layout.hit_test(&tree,1.0*dpi,1.0*dpi),None,"button has no event handler");
        assert!(painted.texts.iter().any(|text|text.text=="Author text"));
        assert!(!tree.get(2).unwrap().inline_style.iter().any(|(key,_)|key=="letter-spacing"));
    }
}

#[test]
fn revoked_variable_expression_uses_css_invalid_computed_value_not_last_inline_value() {
    let mut tree = page();
    tree.styles = StyleSet::new("", "", "1000\t,,,card,,,\tcolor\tblue\tletter-spacing\t1px\n", "");
    tree.replay(&parse_ops("y\x1f2\x1f--ink\x1fred\x1ey\x1f2\x1fcolor\x1fvar(--ink)"));
    resolve(&mut tree,1.0);
    assert_eq!(tree.get(2).unwrap().style.color,Some([1.0,0.0,0.0,1.0]));
    tree.replay(&parse_ops("y\x1f2\x1f--ink\x1f-"));
    resolve(&mut tree,1.0);
    assert_ne!(tree.get(2).unwrap().style.color,Some([1.0,0.0,0.0,1.0]),"revoked variable cannot keep the old evaluated red");
    assert_ne!(tree.get(2).unwrap().style.color,Some([0.0,0.0,1.0,1.0]),"invalid computed inline color does not resurrect a lower cascade declaration");
}

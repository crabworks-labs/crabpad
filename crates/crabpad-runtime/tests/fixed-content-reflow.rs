use crabpad_runtime::vline::{Tree, VLayout, parse_ops, sheet::ThemeKind};

#[test]
fn bottom_fixed_scrollable_stack_reanchors_after_its_auto_width_wraps_content() {
    for dpi in [1.0, 1.5, 2.0] {
        let mut tree = Tree::new();
        tree.replay(&parse_ops(concat!(
            "c\x1f1\x1fROOT\x1ec\x1f2\x1fmain\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fheight\x1f900px\x1e",
            "c\x1f3\x1fdiv\x1ei\x1f3\x1f1\x1f-\x1ey\x1f3\x1fposition\x1ffixed\x1ey\x1f3\x1fright\x1f0\x1ey\x1f3\x1fbottom\x1f0\x1e",
            "y\x1f3\x1fdisplay\x1fflex\x1ey\x1f3\x1fflex-direction\x1fcolumn\x1ey\x1f3\x1falign-items\x1fflex-end\x1e",
            "c\x1f4\x1fdiv\x1ei\x1f4\x1f3\x1f-\x1ey\x1f4\x1fwidth\x1fauto\x1ey\x1f4\x1fheight\x1ffit-content\x1ey\x1f4\x1fmax-height\x1f760px\x1e",
            "c\x1f5\x1fdiv\x1ei\x1f5\x1f4\x1f-\x1ey\x1f5\x1fwidth\x1f100%\x1ey\x1f5\x1fheight\x1ffit-content\x1ey\x1f5\x1fmax-height\x1f760px\x1ey\x1f5\x1foverflow\x1fscroll\x1e",
            "c\x1f6\x1fdiv\x1ei\x1f6\x1f5\x1f-\x1ey\x1f6\x1fmin-width\x1f100%\x1ey\x1f6\x1fpadding\x1f12px 0\x1e",
            "c\x1f7\x1fdiv\x1ei\x1f7\x1f6\x1f-\x1ey\x1f7\x1fwidth\x1f365px\x1ey\x1f7\x1fpadding\x1f20px 24px\x1ey\x1f7\x1fbox-sizing\x1fborder-box\x1ey\x1f7\x1fmargin\x1f12px 16px 0 28px\x1e",
            "c\x1f8\x1fdiv\x1ei\x1f8\x1f7\x1f-\x1ey\x1f8\x1fwidth\x1fcalc(100% - 40px)\x1ey\x1f8\x1fmargin-left\x1f40px\x1e",
            "t\x1f9\x1fNative notification body. Close or activate its action.\x1ei\x1f9\x1f8\x1f-\x1e",
            "c\x1f10\x1fbutton\x1ei\x1f10\x1f8\x1f-\x1ey\x1f10\x1fheight\x1f34px\x1ey\x1f10\x1fwidth\x1f112px\x1ey\x1f10\x1fmargin-top\x1f12px\x1e",
            "c\x1f11\x1fdiv\x1ei\x1f11\x1f6\x1f-\x1ey\x1f11\x1fwidth\x1f365px\x1ey\x1f11\x1fheight\x1f160px\x1ey\x1f11\x1fmargin\x1f12px 16px 0 28px"
        )));
        tree.resolve_native_styles_scaled(ThemeKind::Light, 960.0, 760.0, dpi);
        let mut font = cosmic_text::FontSystem::new();
        let layout = VLayout::build_with_font(&tree, 960.0 * dpi, 760.0 * dpi, Some(&mut font)).unwrap();
        for id in [3, 4, 5, 6, 7, 11] {
            let rect = layout.rects[&id];
            assert!(rect.y >= -1.0 && rect.y + rect.h <= 760.0 * dpi + 1.0,
                "bottom fixed stack must fit after content width/height resolution: id={id} dpi={dpi} rect={rect:?}");
        }
    }
}

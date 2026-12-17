use crabpad_runtime::{scroll::ScrollState, vline::{Tree, VLayout, parse_ops}};
use serde_json::json;

fn fixture() -> Tree {
    let mut tree = Tree::new();
    tree.replay(&parse_ops(concat!(
        "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1e",
        "y\x1f2\x1fwidth\x1f120px\x1ey\x1f2\x1fheight\x1f80px\x1ey\x1f2\x1foverflow\x1fauto\x1e",
        "c\x1f3\x1fbutton\x1ei\x1f3\x1f2\x1f-\x1ey\x1f3\x1fwidth\x1f280px\x1ey\x1f3\x1fheight\x1f500px\x1e",
        "y\x1f3\x1fflexShrink\x1f0\x1ep\x1f3\x1fonClick\x1f-",
    )));
    tree
}

#[test]
fn scroll_frame_feedback_reports_authoritative_offsets_and_content_extents_in_css_pixels() {
    for dpi in [1.0, 1.5, 2.0] {
        let mut tree = fixture();
        tree.resolve_native_styles_scaled_vars_state(crabpad_runtime::vline::sheet::ThemeKind::Light,
            400.0, 300.0, dpi, &Default::default(), Default::default());
        let mut layout = VLayout::build(&tree, 400.0*dpi, 300.0*dpi).unwrap();
        let before = layout.rects[&3];
        let mut scroll = ScrollState::default();
        scroll.x.insert(2, 30.0*dpi);
        scroll.y.insert(2, 40.0*dpi);
        scroll.apply(&tree, &mut layout);
        assert_eq!(layout.rects[&3].x, before.x-30.0*dpi);
        assert_eq!(layout.rects[&3].y, before.y-40.0*dpi);
        let feedback: serde_json::Value = serde_json::from_str(&layout.rects_json_at(400.0*dpi,300.0*dpi,dpi)).unwrap();
        assert_eq!(feedback["scrolls"]["2"], json!([30.0,40.0,280.0,500.0]), "same scroll snapshot must drive DOM geometry: dpi={dpi}");
    }
}

#[test]
fn scroll_requests_merge_axes_then_clamp_once_against_the_resolved_frame() {
    let mut tree = fixture();
    let mut scroll = ScrollState::default();
    scroll.y.insert(2, 10.0);
    tree.apply(&crabpad_runtime::vline::tree::Op::PatchProp { id:2, key:"__scrollRequest".into(), value:Some(r#"{"left":30,"top":900}"#.into()) });
    let mut layout = VLayout::build(&tree, 400.0, 300.0).unwrap();
    scroll.apply_requested(&mut tree, &mut layout, 2.0).unwrap();
    assert_eq!(scroll.x[&2], 60.0);
    assert_eq!(scroll.y[&2], 420.0, "request is clamped to current content, not trusted as geometry");
    assert!(tree.get(2).unwrap().prop("__scrollRequest").is_none());
    tree.apply(&crabpad_runtime::vline::tree::Op::PatchProp { id:2, key:"__scrollRequest".into(), value:Some(r#"{"left":-20}"#.into()) });
    let mut layout = VLayout::build(&tree, 400.0, 300.0).unwrap();
    scroll.apply_requested(&mut tree, &mut layout, 1.0).unwrap();
    assert_eq!(scroll.x[&2], 0.0);
    assert_eq!(scroll.y[&2], 420.0, "omitted axis retains its host value");
    tree.replay(&parse_ops("r\x1f2"));
    let mut layout = VLayout::build(&tree, 400.0, 300.0).unwrap();
    scroll.apply_requested(&mut tree, &mut layout, 1.0).unwrap();
    assert!(scroll.x.is_empty() && scroll.y.is_empty(), "unmount releases scroll offsets");
}

#[test]
fn invalid_scroll_requests_fail_without_partially_updating_host_offsets() {
    for invalid in [r#"{"left":30,"top":"bad"}"#, r#"{"top":1,"height":2}"#, "{}", "null"] {
        let mut tree = fixture();
        let mut scroll = ScrollState::default();
        scroll.x.insert(2, 10.0);
        tree.apply(&crabpad_runtime::vline::tree::Op::PatchProp { id:2, key:"__scrollRequest".into(), value:Some(invalid.into()) });
        let mut layout = VLayout::build(&tree, 400.0, 300.0).unwrap();
        assert!(scroll.apply_requested(&mut tree, &mut layout, 1.0).is_err(), "must reject {invalid}");
        assert_eq!(scroll.x[&2], 10.0);
        assert!(!scroll.y.contains_key(&2));
    }
}

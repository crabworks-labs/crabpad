use super::{VlineApp, VLayout};
use cosmic_text::FontSystem;

#[test]
fn native_dialog_and_buttons_have_stable_geometry() {
    // 使用当前 MessageBox/AppButton 真源（经单一 app.cjs overlay 装载），不能让已退役手写兜底代替组件。
    std::thread::Builder::new().stack_size(16 * 1024 * 1024).spawn(|| {
        let bundle = crate::appshell::bundle_candidates("app.cjs")
            .into_iter()
            .find(|p| p.is_file())
            .unwrap_or_else(|| crate::paths::target_dir().join("bundles/app.cjs"));
        assert!(bundle.is_file(), "missing app.cjs; run crabpad-sdk build first");
        let mut app = VlineApp::new_overlay(&bundle, "dialog", r#"{"kind":"confirm"}"#);
        let _ = app.call_str("ask", r#"{"tag":"geom","message":"此操作不可撤销，确认继续？","danger":true}"#);
        app.sync();
        let mut font = FontSystem::new();
        let mut settled = None;
        for _ in 0..6 {
            let mut tree = app.tree().clone();
            tree.resolve_native_styles(crate::vline::sheet::ThemeKind::Dark, 960.0, 560.0);
            let layout = VLayout::build_with_font(&tree, 960.0, 560.0, Some(&mut font)).expect("native layout");
            if app.set_rects(&layout.rects_json(960.0, 560.0)) == 0 {
                settled = Some((tree, layout));
                break;
            }
        }
        let (tree, layout) = settled.expect("MessageBox geometry failed to converge in six rounds");
        let diag: serde_json::Value = serde_json::from_str(&app.diag()).expect("scene diagnostic");
        assert_eq!(diag["error"], "", "{diag}");
        assert_eq!(diag["warn"], "", "{diag}");
        let overlay = layout.rects[&tree.find_by_class("msgbox-overlay").unwrap()];
        let dialog = layout.rects[&tree.find_by_class("msgbox").unwrap()];
        let title_id = tree.nodes.iter().enumerate().find_map(|(id, node)| {
            node.as_ref().filter(|n| n.tag == "h2").map(|_| id as u32)
        }).unwrap();
        let title = layout.rects[&title_id];
        let cancel_id = tree.clickable_by_text("取消").unwrap();
        let danger_id = tree.clickable_by_text("确定").unwrap();
        let buttons = tree.node_ids_with_class("n-button");
        assert!(buttons.contains(&cancel_id) && buttons.contains(&danger_id));
        let cancel = layout.rects[&cancel_id];
        let danger = layout.rects[&danger_id];
        assert_eq!((overlay.w, overlay.h), (960.0, 560.0));
        assert!((dialog.w - 400.0).abs() < 1.0 && (dialog.x - 280.0).abs() < 1.0, "{dialog:?}");
        assert!((dialog.y - 78.4).abs() < 1.0 && dialog.h > 110.0, "{dialog:?}");
        assert!(title.w > 20.0 && title.h >= 15.0, "text intrinsic size {title:?}");
        assert!(cancel.w > 35.0 && cancel.h >= 26.0 && danger.x > cancel.x + cancel.w, "{cancel:?} {danger:?}");
        assert_eq!(layout.hit_test(&tree, danger.x + danger.w / 2.0, danger.y + danger.h / 2.0), Some(danger_id));
    }).unwrap().join().unwrap();
}

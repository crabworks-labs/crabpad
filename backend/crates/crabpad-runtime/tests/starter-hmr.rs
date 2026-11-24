//! 真实生成包的模板热更新；Node 测试先生成两代快照，再显式驱动本测试。
use crabpad_runtime::package::PackageSnapshot;
use crabpad_runtime::render::image::{ImageContext, Roots};
use crabpad_runtime::vline::{StyleSet, Tree, VlineApp, VlineHost};

#[test]
#[ignore = "requires two generated package snapshots; driven by starter-dev.test.cjs"]
fn template_patch_preserves_component_state_and_updates_static_children() {
    let first_root = std::path::PathBuf::from(std::env::var_os("CRABPAD_HMR_FIRST").expect("first generation"));
    let second_root = std::path::PathBuf::from(std::env::var_os("CRABPAD_HMR_SECOND").expect("second generation"));
    let first = PackageSnapshot::load(&first_root).unwrap();
    let second = PackageSnapshot::load(&second_root).unwrap();
    std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(move || {
        let images = ImageContext::new(Roots::default());
        let tree = Tree::with_resources(StyleSet::new("", &first.component_styles, &first.author_styles, ""), images);
        let mut app = VlineApp::mounted(VlineHost::from_source(&first.bundle, None, None), tree);
        let button = app.tree().nodes.iter().enumerate().find_map(|(id, node)| node.as_ref().filter(|node| node.tag == "button").map(|_| id as u32)).unwrap();
        app.tap(button, "click", 0.0, 0.0);
        assert!(app.tree().nodes.iter().flatten().any(|node| node.text.contains("Count: 1")));
        let info: serde_json::Value = serde_json::from_slice(&second.files["dev.json"]).unwrap();
        app.call_str("devPatch", &info["patches"].to_string());
        assert!(app.tree().nodes.iter().flatten().any(|node| node.text.contains("Updated count: 1")), "template patch must keep ref state: {}", app.diag());
        assert!(app.tree().nodes.iter().flatten().any(|node| node.text == "Updated native title"), "static heading must update even when the dynamic child list is unchanged");
        assert!(!app.tree().nodes.iter().flatten().any(|node| node.text == "Native Vue"), "old static text must not survive an accepted template update");
        app.tap(button, "click", 0.0, 0.0);
        assert!(app.tree().nodes.iter().flatten().any(|node| node.text.contains("Updated count: 2")), "reactive updates must continue after hot replacement");
        app.unmount();
    }).unwrap().join().unwrap();
}

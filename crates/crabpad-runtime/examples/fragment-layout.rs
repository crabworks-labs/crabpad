use crabpad_runtime::vline::{parse_ops, Tree, VLayout, host::VlineHost, sheet::ThemeKind, tree::Kind};

fn check(tree: &Tree, names: &[&str], ids: &mut std::collections::HashMap<String, u32>) {
    let grid = tree.nodes.iter().enumerate().find_map(|(id, node)| {
        node.as_ref().filter(|node| node.prop("class") == Some("fragment-grid")).map(|_| id as u32)
    }).expect("real Vue grid");
    let anchors: Vec<_> = tree.get(grid).unwrap().children.iter().copied().filter(|id| {
        tree.get(*id).is_some_and(|node| node.kind == Kind::Text && node.text.is_empty())
    }).collect();
    assert_eq!(anchors.len(), 2, "Vue Fragment keeps both empty text anchors in the DOM tree");
    for dpi in [1.0, 1.5, 2.0] {
        let mut resolved = tree.clone();
        resolved.resolve_native_styles_scaled(ThemeKind::Light, 200.0, 160.0, dpi);
        let layout = VLayout::build(&resolved, 200.0 * dpi, 160.0 * dpi).expect("grid layout");
        let parent = layout.rects[&grid];
        for (index, name) in names.iter().enumerate() {
            let id = resolved.nodes.iter().enumerate().find_map(|(id, node)| {
                node.as_ref().filter(|node| node.prop("data-item") == Some(*name)).map(|_| id as u32)
            }).expect("keyed item");
            let rect = layout.rects[&id];
            let expected = ((index % 3) as f32 * 50.0 * dpi, (index / 3) as f32 * 30.0 * dpi);
            let actual = (rect.x - parent.x, rect.y - parent.y);
            assert_eq!(actual, expected, "item={name} dpi={dpi}, anchors must not consume grid cells");
            if let Some(previous) = ids.insert(name.to_string(), id) {
                assert_eq!(previous, id, "keyed reorder retains the actual Vue node");
            }
        }
        assert!(anchors.iter().all(|id| !layout.rects.contains_key(id)), "DOM anchors must not acquire layout boxes");
        let expected_height = if names.is_empty() { 0.0 } else { ((names.len() - 1) / 3) as f32 * 30.0 + 20.0 };
        assert_eq!(parent.h, expected_height * dpi, "no phantom grid rows");
    }
}

fn run(bundle: &std::path::Path) {
    let host = VlineHost::new(bundle);
    let mut tree = Tree::new();
    tree.replay(&parse_ops(&host.take()));
    let mut ids = std::collections::HashMap::new();
    check(&tree, &["a", "b", "c", "d", "e"], &mut ids);
    host.call_str_ret("reorder", "[\"e\",\"c\",\"a\"]");
    tree.replay(&parse_ops(&host.take()));
    check(&tree, &["e", "c", "a"], &mut ids);
    host.call_str_ret("reorder", "[]");
    tree.replay(&parse_ops(&host.take()));
    check(&tree, &[], &mut ids);
    ids.clear();
    host.call_str_ret("reorder", "[\"b\",\"a\"]");
    tree.replay(&parse_ops(&host.take()));
    check(&tree, &["b", "a"], &mut ids);
    let diag = host.diag();
    let value: serde_json::Value = serde_json::from_str(&diag).expect("host diagnostics");
    assert!(value["error"].as_str().unwrap_or("").is_empty(), "{diag}");
    host.unmount();
    println!("fragment-layout: PASS real-Vue/QuickJS/anchors/grid/reorder/remove/reinsert/DPI1,1.5,2");
}

fn main() {
    let bundle = std::path::PathBuf::from(std::env::args().nth(1).expect("bundle path"));
    std::thread::Builder::new().stack_size(32 * 1024 * 1024)
        .spawn(move || run(&bundle)).unwrap().join().unwrap();
}

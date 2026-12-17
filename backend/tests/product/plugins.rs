use crabpad::{paths, plugins::{PluginRegistry, SYSTEM_PLUGIN_IDS, is_valid_plugin_id}};

/// 随包系统插件与「不可卸载」名单必须一致（新增/改名插件时锁死漂移）
#[test]
fn system_plugin_ids_match_bundled_plugins() {
    let root = paths::workspace_root().join("ui/public/plugins");
    let mut bundled: Vec<String> = std::fs::read_dir(&root)
        .expect("ui/public/plugins 缺失")
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|id| is_valid_plugin_id(id))
        .collect();
    bundled.sort();
    let mut expected: Vec<String> = SYSTEM_PLUGIN_IDS.iter().map(|s| s.to_string()).collect();
    expected.sort();
    assert_eq!(bundled, expected, "系统插件目录与 SYSTEM_PLUGIN_IDS 不一致");
}

/// 系统插件清单必须全部通过校验（防「打包了但装载报错」）
#[test]
fn shipped_plugins_validate() {
    let root = paths::workspace_root().join("ui/public/plugins");
    let reg = PluginRegistry::load_at(Some(root), None, |_| true);
    let (entries, _) = reg.list_payload(|_| true);
    assert!(!entries.is_empty());
    for e in entries {
        assert!(e["error"].is_null(), "{}: {:?}", e["id"], e["error"]);
    }
}

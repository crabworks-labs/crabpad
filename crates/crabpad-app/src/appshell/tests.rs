use super::*;

mod animation;
mod audio;
mod documents;
mod layers;
mod logs;
mod meeting;
mod migration;
mod native_model;
mod runtime_review;
mod scheduler;
mod services;
mod settings;
mod workspace;

static BG_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn bridge_cmds(app: &mut AppShell, raw: &str) -> Vec<String> {
    let _guard = BG_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut out = match app.bridge_command(raw) {
        BridgeOutcome::Reply(s) => vec![s],
        BridgeOutcome::Replies(v) => v,
        BridgeOutcome::Silent => Vec::new(),
        // 单测进程没有事件循环，spawn_bg 走同步兜底并把回包放进 outbox。
        BridgeOutcome::Deferred => drain_bg_outbox(),
    };
    // 与 pump_bridge 同序：设置确认之后才发起自动迁移；未发起时不捞其他回包。
    if app.flush_auto_migrate() {
        out.append(&mut drain_bg_outbox());
    }
    out
}

fn bridge_cmd(app: &mut AppShell, raw: &str) -> Option<String> {
    bridge_cmds(app, raw).into_iter().next()
}

fn assert_action_ok(replies: &[String], action: &str) {
    let hit = replies
        .iter()
        .filter_map(|r| serde_json::from_str::<serde_json::Value>(r).ok())
        .find(|v| {
            v["t"].as_str() == Some("meetingActionResult")
                && v["action"].as_str() == Some(action)
        })
        .unwrap_or_else(|| panic!("回包里没有 {action} 的 meetingActionResult: {replies:?}"));
    assert_eq!(hit["ok"], true, "{action} 应成功: {hit}");
}

fn r4_root(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("crabpad-r4-{tag}-{}", std::process::id()));
    std::fs::remove_dir_all(&d).ok();
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn r4_app(root: &Path) -> Box<AppShell> {
    AppShell::new(None).with_store(AppStore::at(Some(root.to_path_buf())))
}

/// 当前构建产出的单入口 app.cjs（与运行时同一候选顺序：显式目录 → exe 旁 → current.txt → target/bundles）。
fn app_bundle() -> PathBuf {
    bundle_candidates("app.cjs")
        .into_iter()
        .find(|path| path.is_file())
        .unwrap_or_else(|| crate::paths::target_dir().join("bundles/app.cjs"))
}

fn assert_app_bundle(path: &Path) {
    assert!(path.is_file(), "{} 缺失（先跑 crabpad-sdk build 生成单一 app.cjs 入口）", path.display());
}

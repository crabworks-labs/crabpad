use super::*;

fn plant_mig_session(root: &Path, project: &str, date: &str, id: &str, body: &str) {
    let s = crate::meeting::MeetingSession::new(
        id.to_string(),
        project.to_string(),
        format!("议题-{id}"),
        vec!["张三".into()],
        1_760_000_000,
    );
    let dir = crate::meeting::session_dir(root, project, date, id);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("meeting.json"), s.to_json().to_string()).unwrap();
    std::fs::write(dir.join("notes.md"), body).unwrap();
}

#[test]
fn bridge_meeting_settings_set_auto_migrates_default_root_into_new_path() {
    let root = r4_root("mig-bridge");
    let default_root = root.join("meetings");
    plant_mig_session(&default_root, "甲项目", "20261001", "20261001-090000", "旧笔记一");
    plant_mig_session(&default_root, "乙项目", "20261002", "20261002-100000", "旧笔记二");
    let new_root = root.join("新存储");
    std::fs::create_dir_all(&new_root).unwrap();

    let mut app = r4_app(&root);
    let replies = bridge_cmds(
        &mut app,
        &format!(r#"{{"t":"meetingSettingsSet","patch":{{"storageDir":{}}}}}"#,
            serde_json::json!(new_root.to_string_lossy())),
    );
    let migrate_at = replies
        .iter()
        .position(|r| {
            serde_json::from_str::<serde_json::Value>(r)
                .map(|v| v["t"] == "meetingStorageMigrateResult")
                .unwrap_or(false)
        })
        .expect("改存储根后必须自动产出迁移回包（A.25）");
    let settings_at = replies
        .iter()
        .position(|r| {
            serde_json::from_str::<serde_json::Value>(r)
                .map(|v| v["t"] == "meetingSettingsResult")
                .unwrap_or(false)
        })
        .expect("设置广播回包");
    assert!(settings_at < migrate_at, "设置回包必须先于迁移回包：{replies:?}");
    for (i, r) in replies.iter().enumerate() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(r) else { continue; };
        let is_settings_packet = v["t"] == "meetingSettingsResult"
            || (v["t"] == "meetingActionResult" && v["action"] == "settingsSet");
        if is_settings_packet {
            assert!(
                i < migrate_at,
                "第 {i} 条设置回包排到了迁移结果之后（顺序契约违约）：{replies:?}"
            );
        }
    }

    let reply = replies[migrate_at].clone();
    assert!(
        apply_storage_migrate(&mut app, &reply).is_some(),
        "回包应被识别为迁移结果并改写历史: {reply}"
    );
    let v: serde_json::Value = serde_json::from_str(&reply).unwrap();
    assert_eq!(v["t"], "meetingStorageMigrateResult");
    assert_eq!(v["ok"], true, "回包: {reply}");
    assert_eq!(v["retryable"], false);
    let srcs = v["sources"].as_array().expect("sources 数组");
    assert!(srcs.iter().any(|s| s["source"].as_str()
        .map(|p| p.ends_with("meetings"))
        .unwrap_or(false)), "缺省数据根 meetings 应在源集合里: {reply}");
    let default_src = srcs
        .iter()
        .find(|s| s["source"].as_str().map(|p| p.ends_with("meetings")).unwrap_or(false))
        .expect("缺省源记录");
    for key in ["copied", "verified", "deleted"] {
        assert!(
            default_src[key].is_boolean(),
            "{key} 必须是 boolean（前端校验器硬要求），实际 = {}；回包: {reply}",
            default_src[key]
        );
    }
    assert!(default_src["error"].is_null(), "无失败源 error 必须是 null");
    assert_eq!(default_src["copied"], true, "该源确有会议被搬 → copied=true");
    assert_eq!(default_src["deleted"], true, "源侧已清空 → deleted=true");

    let moved = crate::meeting::find_sessions(&new_root, false);
    assert_eq!(moved.len(), 2, "两个会议都应自动搬到新根");
    assert_eq!(
        std::fs::read_to_string(
            crate::meeting::session_dir(&new_root, "甲项目", "20261001", "20261001-090000")
                .join("notes.md")
        )
        .unwrap(),
        "旧笔记一",
        "内容必须逐字搬过去"
    );
    assert_eq!(crate::meeting::find_sessions(&default_root, false).len(), 0, "旧根不应再残留会议");
    assert_eq!(app.store.editor()["meetingStorageHistory"], json!([]), "迁移成功后历史源应清空");

    let again = bridge_cmd(&mut app, r#"{"t":"meetingStorageMigrate"}"#).unwrap();
    let _ = apply_storage_migrate(&mut app, &again);
    let av: serde_json::Value = serde_json::from_str(&again).unwrap();
    assert_eq!(av["ok"], true, "二次迁移无源可迁仍是成功: {again}");
    assert_eq!(crate::meeting::find_sessions(&new_root, false).len(), 2, "二次迁移不得影响已搬完的会议");
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn bridge_meeting_storage_migrate_refuses_while_meeting_active() {
    let root = r4_root("mig-active");
    let default_root = root.join("meetings");
    plant_mig_session(&default_root, "甲项目", "20261001", "20261001-090000", "进行中");
    let new_root = root.join("新存储");
    std::fs::create_dir_all(&new_root).unwrap();

    let mut app = r4_app(&root);
    let (dir, session) = crate::meeting::find_session_by_id(&default_root, "20261001-090000").unwrap();
    assert!(session.phase.is_active(), "用例前提：会话必须处于进行中");
    app.meeting = Some(session);
    let replies = bridge_cmds(
        &mut app,
        &format!(r#"{{"t":"meetingSettingsSet","patch":{{"storageDir":{}}}}}"#,
            serde_json::json!(new_root.to_string_lossy())),
    );
    assert!(
        !replies.iter().any(|r| r.contains("meetingStorageMigrateResult")),
        "进行中会议期间不得自动迁移: {replies:?}"
    );
    assert!(crate::meeting::find_sessions(&new_root, false).is_empty(), "进行中会议不得迁移");
    assert!(dir.join("meeting.json").is_file(), "源会话必须原样保留");
    assert_eq!(
        app.store.editor()["meetingStorageHistory"],
        json!([default_root.to_string_lossy()]),
        "进行中被跳过的旧根必须留在历史里（结束会议后可重试）"
    );
    let reply = bridge_cmd(&mut app, r#"{"t":"meetingStorageMigrate"}"#).unwrap();
    let v: serde_json::Value = serde_json::from_str(&reply).unwrap();
    assert_eq!(v["ok"], false);
    assert_eq!(v["retryable"], true, "拒绝后可重试");
    assert!(crate::meeting::find_sessions(&new_root, false).is_empty(), "进行中会议不得迁移");
    assert!(dir.join("meeting.json").is_file(), "源会话必须原样保留");
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn bridge_meeting_storage_migrate_keeps_failed_source_in_history() {
    let root = r4_root("mig-fail");
    let default_root = root.join("meetings");
    plant_mig_session(&default_root, "甲项目", "20261001", "20261001-090000", "旧笔记");
    let new_root = root.join("新存储");
    plant_mig_session(&new_root, "甲项目", "20261001", "20261001-090000", "目标侧已有内容");

    let mut app = r4_app(&root);
    bridge_cmd(
        &mut app,
        &format!(r#"{{"t":"meetingSettingsSet","patch":{{"storageDir":{}}}}}"#,
            serde_json::json!(new_root.to_string_lossy())),
    )
    .unwrap();
    let reply = bridge_cmd(&mut app, r#"{"t":"meetingStorageMigrate"}"#).unwrap();
    assert!(apply_storage_migrate(&mut app, &reply).is_some(), "应识别为迁移结果: {reply}");
    let v: serde_json::Value = serde_json::from_str(&reply).unwrap();
    assert_eq!(v["ok"], false, "有失败源 → ok=false: {reply}");
    assert_eq!(v["retryable"], true);
    let hist = app.store.editor()["meetingStorageHistory"].clone();
    let list = hist.as_array().expect("历史必须是数组");
    assert!(
        list.iter().any(|p| p.as_str().map(|s| s.ends_with("meetings")).unwrap_or(false)),
        "失败源必须留在历史里以便重试，实际 = {hist}"
    );
    assert_eq!(
        std::fs::read_to_string(
            crate::meeting::session_dir(&default_root, "甲项目", "20261001", "20261001-090000")
                .join("notes.md")
        )
        .unwrap(),
        "旧笔记",
        "冲突时源原样保留"
    );
    assert_eq!(
        std::fs::read_to_string(
            crate::meeting::session_dir(&new_root, "甲项目", "20261001", "20261001-090000")
                .join("notes.md")
        )
        .unwrap(),
        "目标侧已有内容",
        "冲突时目标不被覆盖"
    );
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn apply_storage_migrate_keeps_unmentioned_and_failed_sources() {
    let root = r4_root("mig-union");
    let mut app = r4_app(&root);
    let mut editor = app.store.editor();
    editor["meetingStorageHistory"] = json!(["C:/历史根甲", "C:/历史根乙"]);
    app.store.set_editor(&editor);

    let a = json!({
        "t": "meetingStorageMigrateResult", "ok": false, "retryable": true,
        "sources": [{
            "source": "C:/历史根甲", "copied": true, "verified": false,
            "deleted": false, "error": "会议目录缺少 meeting.json（未做任何搬迁）"
        }]
    })
    .to_string();
    assert!(apply_storage_migrate(&mut app, &a).is_some());
    assert_eq!(
        app.store.editor()["meetingStorageHistory"],
        json!(["C:/历史根甲", "C:/历史根乙"]),
        "失败源保留、未提及的旧源不得被抹掉"
    );
    let b = json!({
        "t": "meetingStorageMigrateResult", "ok": true, "retryable": false,
        "sources": [{
            "source": "C:/历史根乙", "copied": true, "verified": true,
            "deleted": true, "error": null
        }]
    })
    .to_string();
    assert!(apply_storage_migrate(&mut app, &b).is_some());
    assert_eq!(app.store.editor()["meetingStorageHistory"], json!(["C:/历史根甲"]), "只有搬干净且源侧已清空的源才摘除");

    let mut app2 = r4_app(&root);
    let mut editor2 = app2.store.editor();
    editor2["meetingStorageHistory"] = json!(["C:/历史根甲", "C:/历史根乙"]);
    app2.store.set_editor(&editor2);
    assert!(apply_storage_migrate(&mut app2, &b).is_some());
    assert_eq!(app2.store.editor()["meetingStorageHistory"], json!(["C:/历史根甲"]), "B 先到：只摘乙");
    assert!(apply_storage_migrate(&mut app2, &a).is_some());
    assert_eq!(app2.store.editor()["meetingStorageHistory"], json!(["C:/历史根甲"]), "A 后到不得把甲重复登记或抹掉其余源");

    let mut app3 = r4_app(&root);
    let mut editor3 = app3.store.editor();
    editor3["meetingStorageHistory"] = json!(["C:/历史根丙"]);
    app3.store.set_editor(&editor3);
    for sources in [
        json!([{"source":"C:/历史根丙","copied":true,"verified":true,"error":null}]),
        json!([{"source":"C:/历史根丙","copied":true,"verified":true,"deleted":"true","error":null}]),
        json!([{"source":"C:/历史根丙","copied":true,"verified":true,"deleted":null,"error":null}]),
    ] {
        let msg = json!({
            "t":"meetingStorageMigrateResult", "ok": true, "retryable": false,
            "sources": sources
        })
        .to_string();
        assert!(apply_storage_migrate(&mut app3, &msg).is_some());
        assert_eq!(
            app3.store.editor()["meetingStorageHistory"],
            json!(["C:/历史根丙"]),
            "deleted 非 true 时必须保留（不能误摘）: {msg}"
        );
    }

    let mut app4 = AppShell::new(None);
    let mut editor4 = app4.store.editor();
    editor4["meetingStorageHistory"] = json!(["C:/历史根丁"]);
    app4.store.set_editor(&editor4);
    let clean = json!({
        "t":"meetingStorageMigrateResult", "ok": true, "retryable": false,
        "sources": [{"source":"C:/历史根丁","copied":true,"verified":true,"deleted":true,"error":null}]
    })
    .to_string();
    assert!(apply_storage_migrate(&mut app4, &clean).is_some());
    assert_eq!(app4.store.editor()["meetingStorageHistory"], json!([]), "无数据根时干净源仍应被摘除（只是不能误伤其它源）");
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn meeting_storage_migrate_refuses_when_busy() {
    let root = r4_root("mig-busy");
    let default_root = root.join("meetings");
    plant_mig_session(&default_root, "甲项目", "20261001", "20261001-090000", "旧笔记");
    let new_root = root.join("新存储");
    let mut app = r4_app(&root);
    bridge_cmds(
        &mut app,
        &format!(r#"{{"t":"meetingSettingsSet","patch":{{"storageDir":{}}}}}"#,
            serde_json::json!(new_root.to_string_lossy())),
    );
    MEETING_MIGRATE_BUSY.store(true, std::sync::atomic::Ordering::SeqCst);
    let replies = bridge_cmds(&mut app, r#"{"t":"meetingStorageMigrate"}"#);
    MEETING_MIGRATE_BUSY.store(false, std::sync::atomic::Ordering::SeqCst);
    let refusal = replies
        .iter()
        .filter_map(|r| serde_json::from_str::<serde_json::Value>(r).ok())
        .find(|v| v["t"].as_str() == Some("meetingStorageMigrateResult"))
        .unwrap_or_else(|| panic!("应回一条拒绝包: {replies:?}"));
    assert_eq!(refusal["ok"], false, "忙时必须拒绝");
    assert_eq!(refusal["retryable"], true, "忙时视为可重试");
    assert!(refusal["sources"].as_array().unwrap().is_empty());
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn flush_auto_migrate_keeps_pending_when_busy() {
    let _serial = BG_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let root = r4_root("mig-pending-busy");
    let default_root = root.join("meetings");
    plant_mig_session(&default_root, "甲项目", "20261001", "20261001-090000", "旧笔记");
    let new_root = root.join("新存储");
    let mut app = r4_app(&root);
    app.pending_auto_migrate = Some(new_root.clone());
    MEETING_MIGRATE_BUSY.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(!app.flush_auto_migrate(), "忙位命中时不得声称已发起");
    assert_eq!(
        app.pending_auto_migrate.as_deref(),
        Some(new_root.as_path()),
        "忙位拒绝时自动迁移必须排队（静默丢弃会让用户看到「改了路径什么都没发生」）"
    );
    assert!(crate::meeting::find_sessions(&new_root, false).is_empty(), "忙位拒绝时不得迁移");
    assert!(drain_bg_outbox().is_empty(), "自动路径的拒绝包无人投递，不得残留到 outbox 里冒充迁移结果");
    MEETING_MIGRATE_BUSY.store(false, std::sync::atomic::Ordering::SeqCst);
    assert!(app.flush_auto_migrate(), "忙位释放后应真的发起");
    assert!(app.pending_auto_migrate.is_none(), "发起后 pending 必须清空");
    assert_eq!(crate::meeting::find_sessions(&new_root, false).len(), 1, "忙位释放后旧根会议应真的迁到新根");
    let leftover = drain_bg_outbox();
    assert_eq!(leftover.len(), 1, "应恰有一条迁移回包: {leftover:?}");
    assert!(leftover[0].contains("meetingStorageMigrateResult"), "残留回包应是迁移结果: {leftover:?}");
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn flush_auto_migrate_keeps_pending_while_meeting_active() {
    let root = r4_root("mig-pending");
    let default_root = root.join("meetings");
    plant_mig_session(&default_root, "甲项目", "20261001", "20261001-090000", "旧笔记");
    let new_root = root.join("新存储");
    let mut app = r4_app(&root);
    let (_, session) = crate::meeting::find_session_by_id(&default_root, "20261001-090000").expect("会话应存在");
    app.meeting = Some(session);
    app.pending_auto_migrate = Some(new_root.clone());
    assert!(!app.flush_auto_migrate(), "进行中会议必须挡下");
    assert_eq!(app.pending_auto_migrate.as_deref(), Some(new_root.as_path()), "被挡下的自动迁移必须留在 pending，不能静默丢弃");
    assert!(crate::meeting::find_sessions(&new_root, false).is_empty(), "被挡下时不得迁移");
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn apply_storage_migrate_ignores_other_messages() {
    let root = r4_root("mig-ignore");
    let mut app = r4_app(&root);
    let mut editor = app.store.editor();
    editor["meetingStorageHistory"] = json!(["C:/保留的旧根"]);
    app.store.set_editor(&editor);
    assert!(apply_storage_migrate(&mut app, r#"{"t":"linesRead","path":"x"}"#).is_none());
    assert!(apply_storage_migrate(&mut app, "不是 JSON").is_none());
    assert_eq!(app.store.editor()["meetingStorageHistory"], json!(["C:/保留的旧根"]), "非迁移消息不得改写历史");
    std::fs::remove_dir_all(&root).ok();
}

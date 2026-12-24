use super::*;

#[test]
fn bridge_meeting_config_round_trip_and_persistence() {
    let root = r4_root("meeting-config");
    {
        let mut app = r4_app(&root);
        let get: serde_json::Value = serde_json::from_str(
            &bridge_cmd(&mut app, r#"{"t":"meetingSettingsGet"}"#).unwrap(),
        )
        .unwrap();
        assert_eq!(get["t"], "meetingSettingsResult");
        assert_eq!(get["settings"]["asrFormat"], "openai-audio");
        let replies = bridge_cmds(
            &mut app,
            &serde_json::json!({
                "t":"meetingSettingsSet",
                "patch": {"asrLang":"zh", "translateLang":"en", "local":{"port":19001}}
            }).to_string(),
        );
        assert_eq!(replies.len(), 2, "先广播完整设置，再回受理结果");
        let broadcast: serde_json::Value = serde_json::from_str(&replies[0]).unwrap();
        assert_eq!(broadcast["t"], "meetingSettingsResult");
        assert_eq!(broadcast["settings"]["asrLang"], "zh");
        assert_eq!(replies[1].contains("\"action\":\"settingsSet\""), true);
        let profiles = bridge_cmds(&mut app, r#"{"t":"meetingProfilesGet"}"#);
        assert_eq!(profiles.len(), 1);
        let save = serde_json::json!({
            "t":"meetingProfileSave", "name":" 王建国 ",
            "organization":"XX局", "title":"局长", "contact":"138"
        });
        let replies = bridge_cmds(&mut app, &save.to_string());
        assert_eq!(replies.len(), 2);
        let b: serde_json::Value = serde_json::from_str(&replies[0]).unwrap();
        assert_eq!(b["t"], "meetingProfilesResult");
        assert_eq!(b["profiles"][0]["name"], "王建国");
        let del = serde_json::json!({"t":"meetingProfileDelete", "name":"王建国"});
        let replies = bridge_cmds(&mut app, &del.to_string());
        assert_eq!(replies.len(), 2);
        assert_eq!(serde_json::from_str::<serde_json::Value>(&replies[0]).unwrap()["profiles"].as_array().unwrap().len(), 0);
    }
    let mut app2 = r4_app(&root);
    let settings = bridge_cmd(&mut app2, r#"{"t":"meetingSettingsGet"}"#).unwrap();
    let v: serde_json::Value = serde_json::from_str(&settings).unwrap();
    assert_eq!(v["settings"]["asrLang"], "zh");
    assert_eq!(v["settings"]["local"]["port"], 19001);
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn bridge_meeting_profiles_failed_write_preserves_state() {
    let root = r4_root("meeting-profile-write-failure");
    let mut app = r4_app(&root);
    let save = json!({
        "t":"meetingProfileSave", "name":"王建国",
        "organization":"XX局", "title":"局长", "contact":"138"
    });
    let saved = bridge_cmds(&mut app, &save.to_string());
    assert_eq!(serde_json::from_str::<serde_json::Value>(saved.last().unwrap()).unwrap()["ok"], true);
    let before = app.meeting_profiles();
    let disk_before = std::fs::read(root.join("settings.json")).unwrap();
    let blocker = root.join("settings.tmp-write");
    std::fs::create_dir(&blocker).unwrap();
    for command in [
        json!({"t":"meetingProfileSave", "name":"李四", "organization":"", "title":"", "contact":""}),
        json!({"t":"meetingProfileDelete", "name":"王建国"}),
    ] {
        let replies = bridge_cmds(&mut app, &command.to_string());
        assert_eq!(replies.len(), 1, "失败仅回动作结果，不广播未保存数据: {replies:?}");
        let reply: serde_json::Value = serde_json::from_str(&replies[0]).unwrap();
        assert_eq!(reply["t"], "meetingActionResult");
        assert_eq!(reply["ok"], false);
        assert_eq!(reply["error"], "参会人档案写入失败");
        assert_eq!(app.meeting_profiles(), before, "失败不得更改内存档案");
        assert_eq!(std::fs::read(root.join("settings.json")).unwrap(), disk_before);
    }
    std::fs::remove_dir(&blocker).unwrap();
    let mut reopened = r4_app(&root);
    assert_eq!(reopened.meeting_profiles(), before, "重启读回与失败前相同");
    let deleted = bridge_cmds(&mut reopened, r#"{"t":"meetingProfileDelete","name":"王建国"}"#);
    assert_eq!(deleted.len(), 2, "恢复写权限后可以正常删除并广播");
    assert!(r4_app(&root).meeting_profiles().as_array().unwrap().is_empty());
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn bridge_meeting_config_without_storage_reports_honest_results() {
    let mut app = AppShell::new(None).with_store(AppStore::in_memory());
    let replies = bridge_cmds(&mut app, r#"{"t":"meetingSettingsSet","patch":{"asrLang":"zh"}}"#);
    assert_eq!(replies.len(), 2);
    let broadcast: serde_json::Value = serde_json::from_str(&replies[0]).unwrap();
    let action: serde_json::Value = serde_json::from_str(&replies[1]).unwrap();
    assert_eq!(broadcast["settings"]["asrLang"], "zh");
    assert_eq!(action["ok"], false);
    assert_eq!(action["error"], "设置已生效但落盘失败（重启后可能丢失）");
    for command in [
        json!({"t":"meetingProfileSave", "name":"甲", "organization":"", "title":"", "contact":""}),
        json!({"t":"meetingProfileDelete", "name":"甲"}),
    ] {
        let replies = bridge_cmds(&mut app, &command.to_string());
        assert_eq!(replies.len(), 1);
        let reply: serde_json::Value = serde_json::from_str(&replies[0]).unwrap();
        assert_eq!(reply["ok"], false);
        assert_eq!(reply["error"], "参会人档案库不可用");
        assert!(app.meeting_profiles().as_array().unwrap().is_empty());
    }
}

#[test]
fn bridge_meeting_storage_settings_share_authority_and_history() {
    let root = r4_root("meeting-config-storage");
    let custom = root.join("custom-meetings");
    let custom_text = custom.to_string_lossy().into_owned();
    let default = root.join("meetings");
    let mut app = r4_app(&root);
    let changed = bridge_cmds(&mut app, &json!({
        "t":"meetingSettingsSet", "patch":{"storageDir":custom_text}
    }).to_string());
    assert_action_ok(&changed, "settingsSet");
    assert_eq!(app.meeting_root().as_deref(), Some(custom.as_path()));
    assert_eq!(app.store.editor()["meetingStorageHistory"], json!([default.to_string_lossy()]));
    bridge_cmds(&mut app, r#"{"t":"settingsPut","editor":{"meetingStorageDir":""}}"#);
    assert_eq!(app.meeting_settings_doc()["storageDir"], "");
    assert_eq!(app.meeting_root().as_deref(), Some(default.as_path()));
    assert_eq!(app.store.editor()["meetingStorageHistory"], json!([
        default.to_string_lossy(), custom.to_string_lossy()
    ]));
    let reopened = r4_app(&root);
    assert_eq!(reopened.meeting_settings_doc()["storageDir"], "");
    assert_eq!(reopened.meeting_root().as_deref(), Some(default.as_path()));
    assert!(!custom.exists(), "源根无会议时自动迁移不产生目标目录");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn bridge_meeting_config_survives_stale_editor_snapshot() {
    let root = r4_root("meeting-config-stale-snapshot");
    let custom = root.join("new-meetings");
    let stale_root = root.join("old-meetings");
    let mut app = r4_app(&root);
    let snapshot = app.effective_settings();
    bridge_cmds(&mut app, &json!({
        "t":"meetingSettingsSet", "patch":{
            "asrLang":"zh", "llmModel":"new-model", "storageDir":custom.to_string_lossy()
        }
    }).to_string());
    bridge_cmds(&mut app, r#"{"t":"meetingProfileSave","name":"甲","organization":"新单位","title":"","contact":""}"#);
    let settings_before = app.meeting_settings_doc();
    let profiles_before = app.meeting_profiles();
    let history_before = app.store.editor()["meetingStorageHistory"].clone();
    for stale_mirror in [String::new(), stale_root.to_string_lossy().into_owned()] {
        let mut stale = snapshot.clone();
        stale["theme"] = json!("green");
        stale["meeting"] = json!({"asrLang":"en", "llmModel":"stale"});
        stale["meetingStorageDir"] = json!(stale_mirror);
        stale["meetingProfiles"] = json!([]);
        stale["meetingStorageHistory"] = json!([]);
        bridge_cmds(&mut app, &json!({"t":"settingsPut", "editor":stale}).to_string());
        assert_eq!(app.meeting_settings_doc(), settings_before, "旧镜像不能回滚会议配置");
        assert_eq!(app.meeting_root().as_deref(), Some(custom.as_path()));
        assert_eq!(app.meeting_profiles(), profiles_before);
        assert_eq!(app.store.editor()["meetingStorageHistory"], history_before);
        assert_eq!(app.effective_settings()["theme"], "green");
    }
    let reopened = r4_app(&root);
    assert_eq!(reopened.meeting_settings_doc(), settings_before);
    assert_eq!(reopened.meeting_root().as_deref(), Some(custom.as_path()));
    assert_eq!(reopened.meeting_profiles(), profiles_before);
    assert_eq!(reopened.store.editor()["meetingStorageHistory"], history_before);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn bridge_meeting_storage_ui_two_packet_sequence_preserves_authority() {
    let root = r4_root("meeting-config-storage-ui-sequence");
    let default = root.join("meetings");
    let first = root.join("first-meetings");
    let second = root.join("second-meetings");
    let mut app = r4_app(&root);
    bridge_cmds(&mut app, &json!({
        "t":"meetingSettingsSet", "patch":{"storageDir":first.to_string_lossy()}
    }).to_string());
    let mut snapshot = app.effective_settings();
    for (new_root, expected_root) in [
        (second.to_string_lossy().into_owned(), second.as_path()),
        (String::new(), default.as_path()),
    ] {
        let before = app.meeting_root();
        snapshot["meetingStorageDir"] = json!(new_root);
        bridge_cmds(&mut app, &json!({"t":"settingsPut", "editor":snapshot}).to_string());
        assert_eq!(app.meeting_root(), before, "全量镜像不能抢先改独立配置");
        let replies = bridge_cmds(&mut app, &json!({
            "t":"meetingSettingsSet", "patch":{"storageDir":new_root}
        }).to_string());
        assert_action_ok(&replies, "settingsSet");
        assert_eq!(app.meeting_root().as_deref(), Some(expected_root));
        assert_eq!(app.meeting_settings_doc()["storageDir"], new_root);
    }
    let history = json!([
        default.to_string_lossy(), first.to_string_lossy(), second.to_string_lossy()
    ]);
    assert_eq!(app.store.editor()["meetingStorageHistory"], history);
    let reopened = r4_app(&root);
    assert_eq!(reopened.meeting_root().as_deref(), Some(default.as_path()));
    assert_eq!(reopened.store.editor()["meetingStorageHistory"], history);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn bridge_meeting_storage_history_retains_all_unmigrated_roots() {
    let root = r4_root("meeting-config-storage-history");
    let default = root.join("meetings");
    let custom: Vec<PathBuf> = (0..19).map(|i| root.join(format!("meeting-root-{i}"))).collect();
    let mut app = r4_app(&root);
    for next in &custom {
        let replies = bridge_cmds(&mut app, &json!({
            "t":"meetingSettingsSet", "patch":{"storageDir":next.to_string_lossy()}
        }).to_string());
        assert_action_ok(&replies, "settingsSet");
    }
    let expected: Vec<String> = std::iter::once(&default)
        .chain(custom.iter().take(custom.len() - 1))
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    assert_eq!(expected.len(), 19);
    assert_eq!(app.store.editor()["meetingStorageHistory"], json!(expected));
    let reopened = r4_app(&root);
    assert_eq!(reopened.store.editor()["meetingStorageHistory"], json!(expected));
    assert_eq!(reopened.meeting_root().as_ref(), custom.last());
    assert!(custom.iter().all(|p| !p.exists()), "空源根自动迁移不产生目标目录");
    for h in &expected {
        let result = json!({
            "t":"meetingStorageMigrateResult", "ok": true, "retryable": false,
            "sources":[{"source":h, "copied":false, "verified":true,
                        "deleted":true, "error":null}]
        })
        .to_string();
        assert!(apply_storage_migrate(&mut app, &result).is_some());
    }
    assert_eq!(
        app.store.editor()["meetingStorageHistory"],
        json!([]),
        "空源根迁移干净后历史应被清空（生产终态）"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn bridge_meeting_config_validates_wire_inputs() {
    let root = r4_root("meeting-config-wire");
    let mut app = r4_app(&root);
    for command in [
        json!({"t":"meetingSettingsSet"}),
        json!({"t":"meetingSettingsSet","patch":[]}),
        json!({"t":"meetingProfileSave","name":"甲"}),
        json!({"t":"meetingProfileSave","name":"甲","organization":null,"title":"","contact":""}),
        json!({"t":"meetingProfileDelete","name":1}),
    ] {
        assert!(bridge_cmds(&mut app, &command.to_string()).is_empty(), "{command}");
    }
    assert!(!root.join("settings.json").exists(), "非法载荷不落盘");
    let replies = bridge_cmds(&mut app, r#"{"t":"meetingProfileSave","name":"  ","organization":"","title":"","contact":""}"#);
    assert_eq!(replies.len(), 1);
    let reply: serde_json::Value = serde_json::from_str(&replies[0]).unwrap();
    assert_eq!(reply["error"], "姓名不能为空");
    assert_eq!(reply["ok"], false);
    std::fs::remove_dir_all(&root).unwrap();
}

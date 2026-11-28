use super::*;
use serde_json::Value;
use std::fs;

fn replies(app: &mut AppShell, cmd: Value) -> Vec<Value> {
    bridge_cmds(app, &cmd.to_string()).iter().map(|s| serde_json::from_str(s).unwrap()).collect()
}

fn draft(app: &mut AppShell, project: &str) -> (String, PathBuf) {
    let v = &replies(app, json!({"t":"meetingCreateDraft","project":project,"title":"周会","participants":[]}))[0];
    assert_eq!(v["ok"], true, "{v}");
    (v["meetingId"].as_str().unwrap().into(), PathBuf::from(v["dir"].as_str().unwrap()))
}

#[test]
fn review_meeting_b5_persistence_failure_keeps_phase_and_allows_retry() {
    let root = r4_root("review-phase");
    let mut app = r4_app(&root);
    let (id, dir) = draft(&mut app, "甲");
    replies(&mut app, json!({"t":"meetingStartDraft","meetingId":id}));
    for (command, before, after) in [
        ("meetingPause", "recording", "paused"),
        ("meetingResume", "paused", "recording"),
        ("meetingStop", "recording", "done"),
    ] {
        let disk = fs::read(dir.join("meeting.json")).unwrap();
        let snapshot = app.meeting.as_ref().unwrap().to_json();
        let seq = app.meeting_seq;
        fs::create_dir(dir.join("meeting.tmp")).unwrap(); // 原子写临时文件失败，不依赖 ACL。
        let result = replies(&mut app, json!({"t":command}));
        assert_eq!(result.len(), 1, "不得发布未落盘的状态: {result:?}");
        assert_eq!(result[0]["ok"], false);
        assert_eq!(result[0]["state"], before, "写失败后回包不能声称已变更: {result:?}");
        assert_eq!(app.meeting.as_ref().unwrap().to_json(), snapshot);
        assert_eq!(app.meeting_seq, seq);
        assert_eq!(fs::read(dir.join("meeting.json")).unwrap(), disk);
        fs::remove_dir(dir.join("meeting.tmp")).unwrap();
        let committed = replies(&mut app, json!({"t":command}));
        assert_eq!(committed.last().unwrap()["ok"], true, "{committed:?}");
        assert_eq!(crate::meeting::load_session(&dir).unwrap().phase.as_str(), after);
        if command == "meetingStop" {
            assert_eq!(committed[0]["payload"]["state"], "stopping");
            assert_eq!(committed[1]["payload"]["state"], "done");
        }
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn review_meeting_b6_moved_open_draft_keeps_writing_at_destination() {
    let root = r4_root("review-open-moved");
    let mut app = r4_app(&root);
    let (id, old) = draft(&mut app, "甲");
    let dest = root.join("location-b");
    let moved = dest.join(old.strip_prefix(root.join("meetings")).unwrap());
    let result = replies(&mut app, json!({"t":"meetingSettingsSet","patch":{"storageDir":dest}}));
    let receipt = result.iter().find(|v| v["t"] == "meetingStorageMigrateResult").unwrap();
    assert_eq!(receipt["ok"], true, "{receipt}");
    let wire: Value = serde_json::from_str(&apply_storage_migrate(&mut app, &receipt.to_string()).unwrap()).unwrap();
    assert_eq!(wire.as_object().unwrap().len(), 4, "后台目的地不得扩展前端协议");
    assert!(moved.join("meeting.json").is_file());
    assert!(!old.exists());
    let note = replies(&mut app, json!({"t":"meetingNotes","text":"迁移后的笔记"}));
    assert_eq!(note[0]["ok"], true);
    assert_eq!(crate::meeting::load_notes(&moved), "迁移后的笔记");
    assert!(!old.exists(), "原目录不能被打开中的会话重新创建");
    let reopened = replies(&mut app, json!({"t":"meetingOpen","id":id}));
    assert_eq!(reopened.last().unwrap()["notes"], "迁移后的笔记");
    fs::remove_dir_all(root).unwrap();
}

fn check_root_write_failure(legacy: bool) {
    let root = r4_root(if legacy { "review-editor-settings" } else { "review-meeting-settings" });
    let mut app = r4_app(&root);
    let (id, old) = draft(&mut app, "迁移");
    assert!(app.store.persist_checked());
    let bytes = fs::read(root.join("settings.json")).unwrap();
    let before = app.meeting_root();
    let dest = root.join("location-b");
    fs::create_dir(root.join("settings.tmp-write")).unwrap();
    let cmd = if legacy { json!({"t":"settingsPut","editor":{"meetingStorageDir":dest}}) }
              else { json!({"t":"meetingSettingsSet","patch":{"storageDir":dest}}) };
    let result = replies(&mut app, cmd.clone());
    assert!(!result.iter().any(|v| v["t"] == "meetingStorageMigrateResult"), "设置失败不许发起搬迁: {result:?}");
    assert_eq!(app.meeting_root(), before);
    assert!(app.pending_auto_migrate.is_none());
    assert!(old.join("meeting.json").is_file());
    assert!(!dest.exists());
    assert_eq!(fs::read(root.join("settings.json")).unwrap(), bytes);
    assert_eq!(r4_app(&root).meeting_root(), before);
    if legacy {
        let loaded = result.iter().find(|v| v["t"] == "settingsLoaded").unwrap();
        assert_ne!(loaded["editor"]["meetingStorageDir"], json!(dest));
    } else {
        assert!(result.iter().any(|v| v["action"] == "settingsSet" && v["ok"] == false));
        assert!(!result.iter().any(|v| v["settings"]["storageDir"] == json!(dest)));
    }
    fs::remove_dir(root.join("settings.tmp-write")).unwrap();
    let success = replies(&mut app, cmd);
    assert_eq!(success.last().unwrap()["t"], "meetingStorageMigrateResult");
    assert!(crate::meeting::find_session_by_id(&dest, &id).is_some());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn review_meeting_b7_failed_meeting_settings_do_not_move_source() { check_root_write_failure(false); }

#[test]
fn review_meeting_b7_failed_editor_settings_do_not_move_source() { check_root_write_failure(true); }

#[test]
fn review_meeting_b8_detached_job_finishes_without_touching_next_session_or_lease() {
    use crate::meeting::asr;
    // 真实控制器是进程单例：只在独立的测试进程装载，避免污染其它会议测试。
    let test = "appshell::tests::meeting::review::review_meeting_b8_detached_job_finishes_without_touching_next_session_or_lease";
    if std::env::var_os("CRABPAD_REVIEW_ASR_CHILD").is_none() {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", test, "--nocapture"]).env("CRABPAD_REVIEW_ASR_CHILD","1").output().unwrap();
        assert!(out.status.success() && String::from_utf8_lossy(&out.stdout).contains("1 passed"),
            "{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        return;
    }
    let root = r4_root("review-asr-ownership");
    let mut app = r4_app(&root);
    let (id, dir) = draft(&mut app, "甲");
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    asr::init(std::sync::Arc::new(move |msg| { let _ = tx.send(msg); })).unwrap();
    let controller = asr::controller().unwrap();
    let job = |name: &str, owner: &str, dir: &Path| asr::RetryJob {
        job_id: name.into(), meeting_id: owner.into(), dir: dir.into(), seq: 1,
        package_id: asr::assets::DEFAULT_PACKAGE_ID.into(), use_itn: true,
        language: "zh".into(), start_sample: None, end_sample: None,
    };
    controller.start_retry(job("job-a", &id, &dir)).unwrap(); // 缺切片：worker 不需要音频设备或模型。
    let terminal = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    let t: Value = serde_json::from_str(&terminal).unwrap();
    assert_eq!(t["stage"], "failed");
    // 显式不同 id，避免以同一秒分别在两个项目建会所产生的时间戳碰撞。
    let b = crate::meeting::MeetingSession::create_draft("session-b".into(), "乙".into(), "B".into(), vec![], 1);
    let dir_b = root.join("meetings/乙/20260101/session-b");
    crate::meeting::save_session_atomic(&dir_b, &b).unwrap();
    assert_eq!(replies(&mut app, json!({"t":"meetingOpen","id":"session-b"})).last().unwrap()["ok"],true);
    let b_before = fs::read(dir_b.join("meeting.json")).unwrap();
    let seq = app.meeting_seq;
    let seg = asr::seg_msg(&id,"job-a",1,1,"","","甲的转写",0,1,0,16000,true,"zh","zh");
    assert!(apply_meeting_asr(&mut app,&seg).is_none());
    assert!(apply_meeting_asr(&mut app,&terminal).is_none());
    assert!(!controller.is_busy(), "非活动会议的终态也必须释放自己的租约");
    let saved = crate::meeting::load_session(&dir).unwrap();
    assert_eq!(saved.transcripts[0].text, "甲的转写");
    assert_eq!(saved.asr_job.as_ref().unwrap().stage, "failed");
    assert_eq!(fs::read(dir_b.join("meeting.json")).unwrap(), b_before);
    assert_eq!(app.meeting_seq, seq, "不能推送 A 的事件或推进 B 的水位");
    controller.start_retry(job("job-b","session-b",&dir_b)).unwrap();
    let terminal_b = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    let stale = asr::state_msg("session-b","older-job",1,"done",(1,1,1,0,0),None,"old",json!({"kind":"retry"}));
    assert!(apply_meeting_asr(&mut app,&stale).is_none(), "同一会议的旧终态也不得消费新租约");
    assert_eq!(controller.current_job_id().as_deref(),Some("job-b"));
    assert!(apply_meeting_asr(&mut app,&terminal_b).is_some());
    assert!(!controller.is_busy());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn review_meeting_b9_portable_switch_survives_restart_from_distinct_roots() {
    let test = "appshell::tests::meeting::review::review_meeting_b9_portable_switch_survives_restart_from_distinct_roots";
    let Some(root) = std::env::var_os("CRABPAD_REVIEW_PORTABLE_CHILD").map(PathBuf::from) else {
        let root = r4_root("review-portable-switch");
        let exe = root.join("install/portable-test.exe");
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
        let out = std::process::Command::new(exe).args(["--exact",test,"--nocapture"])
            .env("CRABPAD_REVIEW_PORTABLE_CHILD",&root).env("APPDATA",root.join("roaming"))
            .env_remove("CRABPAD_DATA_ROOT").output().unwrap();
        fs::remove_dir_all(root).unwrap();
        assert!(out.status.success() && String::from_utf8_lossy(&out.stdout).contains("1 passed"),
            "{}\n{}", String::from_utf8_lossy(&out.stdout),String::from_utf8_lossy(&out.stderr));
        return;
    };
    let install = root.join("install");
    let user = root.join("roaming").join(crate::appstore::APPDATA_FOLDER);
    assert_eq!(crate::appstore::exe_dir().as_deref(),Some(install.as_path()));
    assert_eq!(crate::appstore::data_root().as_deref(),Some(user.as_path()));
    let mut app = AppShell::new(None).with_store(AppStore::load());
    app.store.set_editor(&json!({"theme":"green"}));
    assert!(app.store.persist_checked());
    let result = replies(&mut app,json!({"t":"portableSet","enabled":true}));
    assert!(result[0].get("error").is_none(), "{result:?}");
    assert!(crate::appstore::is_portable(), "启动判定必须认出真正 exe 旁的 marker");
    let mut restarted = AppShell::new(None).with_store(AppStore::load());
    assert_eq!(restarted.store.root(),Some(install.join("Data").as_path()));
    assert_eq!(restarted.store.editor()["theme"],"green");
    restarted.store.set_editor(&json!({"theme":"dark"}));
    assert!(restarted.store.persist_checked());
    let result = replies(&mut restarted,json!({"t":"portableSet","enabled":false}));
    assert!(result[0].get("error").is_none(), "{result:?}");
    assert!(!crate::appstore::is_portable());
    assert_eq!(AppStore::load().root(),Some(user.as_path()));
    assert_eq!(AppStore::load().editor()["theme"],"dark");
    assert!(!user.join("Data").exists());
}

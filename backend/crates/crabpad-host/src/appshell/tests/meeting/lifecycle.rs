use super::*;

#[test]
fn bridge_meeting_session_lifecycle_end_to_end() {
    let dir = std::env::temp_dir().join(format!(
        "crabpad-ash-meeting-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let mut app = AppShell::new(None).with_store(AppStore::at(Some(dir.clone())));

    let v: serde_json::Value =
        serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingModeOn"}"#).unwrap()).unwrap();
    assert_eq!(v["t"], "meetingActionResult");
    assert_eq!(v["action"], "modeOn");
    assert_eq!(v["ok"], true);
    assert_eq!(v["state"], "idle");
    assert_eq!(v["seconds"], 0);
    assert!(v.get("error").is_none(), "成功包不带 error 键");

    let create = r#"{"t":"meetingCreateDraft","project":"研发部","title":"周会","participants":[{"name":"张三","organization":"研发部","title":"经理","contact":"138"}]}"#;
    let v: serde_json::Value = serde_json::from_str(&bridge_cmd(&mut app, create).unwrap()).unwrap();
    assert_eq!(v["t"], "meetingCreateResult");
    assert_eq!(v["ok"], true);
    assert_eq!(v["phase"], "draft");
    let id = v["meetingId"].as_str().unwrap().to_string();
    let session_dir = PathBuf::from(v["dir"].as_str().unwrap());
    assert!(session_dir.is_dir());
    assert_eq!(session_dir.file_name().unwrap().to_string_lossy(), id);
    assert_eq!(
        session_dir.parent().unwrap().file_name().unwrap().to_string_lossy().len(),
        8,
        "日期层为 8 位"
    );
    assert_eq!(
        session_dir.parent().unwrap().parent().unwrap().file_name().unwrap().to_string_lossy(),
        "研发部"
    );
    assert_eq!(session_dir.parent().unwrap().parent().unwrap().parent().unwrap().file_name().unwrap().to_string_lossy(), "meetings");
    let disk = crate::meeting::load_session(&session_dir).unwrap();
    assert_eq!(disk.phase, crate::meeting::Phase::Draft);
    assert_eq!(disk.participants.len(), 1);

    let v: serde_json::Value =
        serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingStatus"}"#).unwrap()).unwrap();
    assert_eq!(v["t"], "meetingStatusResult");
    assert_eq!(v["state"], "draft");
    assert_eq!(v["seconds"], 0);
    assert_eq!(v["chunksDone"], 0);
    assert_eq!(v["localEngine"]["bundled"], false);
    assert_eq!(v["localEngine"]["running"], false);
    assert_eq!(v["llmConfigured"], false);
    assert_eq!(v["participants"][0]["name"], "张三");

    let v: serde_json::Value = serde_json::from_str(
        &bridge_cmd(&mut app, r#"{"t":"meetingNotes","text":"要点一"}"#).unwrap(),
    )
    .unwrap();
    assert_eq!(v["action"], "notes");
    assert_eq!(v["ok"], true);
    assert_eq!(crate::meeting::load_notes(&session_dir), "要点一");

    let patch = format!(
        r#"{{"t":"meetingUpdateParticipants","meetingId":"{id}","participants":[{{"name":"李四","organization":"","title":"","contact":""}}]}}"#
    );
    let v: serde_json::Value = serde_json::from_str(&bridge_cmd(&mut app, &patch).unwrap()).unwrap();
    assert_eq!(v["action"], "updateParticipants");
    assert_eq!(v["ok"], true);
    assert_eq!(crate::meeting::load_session(&session_dir).unwrap().participants[0].name, "李四");

    let v: serde_json::Value =
        serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingPause"}"#).unwrap()).unwrap();
    assert_eq!(v["ok"], false);
    assert_eq!(v["state"], "draft");
    assert_eq!(v["error"], "状态机拒绝 pause 于 draft 阶段");

    let start = format!(r#"{{"t":"meetingStartDraft","meetingId":"{id}"}}"#);
    let msgs = bridge_cmds(&mut app, &start);
    assert_eq!(msgs.len(), 3, "stateChanged + error 事件 + 动作回包：{msgs:?}");
    let ev0: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
    assert_eq!(ev0["t"], "meetingEvent");
    assert_eq!(ev0["kind"], "stateChanged");
    assert_eq!(ev0["payload"]["state"], "recording");
    assert_eq!(ev0["payload"]["meetingId"], id);
    assert_eq!(ev0["seq"], 1);
    let ev1: serde_json::Value = serde_json::from_str(&msgs[1]).unwrap();
    assert_eq!(ev1["kind"], "error");
    // 无 chrome 的单测路径保持录音组件缺席线形；活窗口走 WASAPI。
    assert!(ev1["payload"]["error"].as_str().unwrap().contains("录音组件"));
    let act: serde_json::Value = serde_json::from_str(&msgs[2]).unwrap();
    assert_eq!(act["action"], "start");
    assert_eq!(act["ok"], false);
    assert_eq!(act["state"], "recording", "阶段不回退（老架构同）");
    assert_eq!(crate::meeting::load_session(&session_dir).unwrap().phase, crate::meeting::Phase::Recording);

    let v: serde_json::Value =
        serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingRecordOn"}"#).unwrap()).unwrap();
    assert_eq!(v["action"], "recordOn");
    assert_eq!(v["ok"], false);
    assert!(v["error"].as_str().unwrap().contains("引擎不可用"), "实际: {:?}", v["error"]);
    let v: serde_json::Value =
        serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingRecordOff"}"#).unwrap()).unwrap();
    assert_eq!(v["action"], "recordOff");
    assert_eq!(v["ok"], true);

    let msgs = bridge_cmds(&mut app, r#"{"t":"meetingPause"}"#);
    let ev: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
    assert_eq!(ev["kind"], "stateChanged");
    assert_eq!(ev["payload"]["state"], "paused");
    let v: serde_json::Value = serde_json::from_str(msgs.last().unwrap()).unwrap();
    assert_eq!(v["t"], "meetingActionResult");
    assert_eq!(v["ok"], true);
    assert_eq!(v["state"], "paused");
    let msgs = bridge_cmds(&mut app, r#"{"t":"meetingResume"}"#);
    let v: serde_json::Value = serde_json::from_str(msgs.last().unwrap()).unwrap();
    assert_eq!(v["state"], "recording");
    let msgs = bridge_cmds(&mut app, r#"{"t":"meetingStop"}"#);
    let states: Vec<String> = msgs
        .iter()
        .filter_map(|m| serde_json::from_str::<serde_json::Value>(m).ok())
        .filter(|v| v["t"] == "meetingEvent")
        .map(|v| v["payload"]["state"].as_str().unwrap_or("").to_string())
        .collect();
    assert_eq!(states, vec!["stopping".to_string(), "done".to_string()]);
    let last: serde_json::Value = serde_json::from_str(msgs.last().unwrap()).unwrap();
    assert_eq!(last["t"], "meetingActionResult");
    assert_eq!(last["action"], "stop");
    assert_eq!(last["state"], "done");
    assert_eq!(last["ok"], true);
    assert!(crate::meeting::load_session(&session_dir).unwrap().ended_unix.is_some());

    let v: serde_json::Value =
        serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingRename","title":"季度复盘"}"#).unwrap())
            .unwrap();
    assert_eq!(v["action"], "rename");
    assert_eq!(v["ok"], true);
    let renamed = session_dir.parent().unwrap().join("季度复盘");
    assert!(renamed.is_dir(), "目录已改名");
    assert!(!session_dir.exists());
    assert_eq!(crate::meeting::load_session(&renamed).unwrap().phase, crate::meeting::Phase::Done);
    let v: serde_json::Value =
        serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingRename","title":"季度复盘"}"#).unwrap())
            .unwrap();
    assert_eq!(v["ok"], true);

    let v: serde_json::Value =
        serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingList"}"#).unwrap()).unwrap();
    assert_eq!(v["t"], "meetingListResult");
    assert_eq!(v["sessions"].as_array().unwrap().len(), 1);
    let row = &v["sessions"][0];
    assert_eq!(row["id"], id);
    assert_eq!(row["title"], "周会", "rename 改目录名不改 meeting.json title（老架构同）");
    assert_eq!(row["phase"], "done");
    assert_eq!(row["hasMinutes"], false);
    assert_eq!(row["draft"], false);
    assert!(row["recordings"].as_array().unwrap().is_empty());
    assert!(row["createdAt"].as_i64().unwrap() > 0);

    let open = format!(r#"{{"t":"meetingOpen","id":"{id}"}}"#);
    let msgs = bridge_cmds(&mut app, &open);
    assert_eq!(msgs.len(), 2, "stateChanged + openResult：{msgs:?}");
    let ev: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
    assert_eq!(ev["kind"], "stateChanged");
    assert_eq!(ev["payload"]["state"], "done");
    let op: serde_json::Value = serde_json::from_str(&msgs[1]).unwrap();
    assert_eq!(op["t"], "meetingOpenResult");
    assert_eq!(op["ok"], true);
    assert_eq!(op["meetingId"], id);
    assert_eq!(op["phase"], "done");
    assert_eq!(op["notes"], "要点一");
    assert!(op["minutes"].is_null(), "无纪要 = null（前端协议已归一缺省键）");
    assert_eq!(op["participants"][0]["name"], "李四");
    assert!(op["seconds"].as_i64().unwrap() >= 0);

    std::fs::remove_dir_all(&dir).ok();
}

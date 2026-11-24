use super::*;

#[test]
fn bridge_meeting_rejects_malformed_inbound_silently() {
    let dir = std::env::temp_dir().join(format!(
        "crabpad-ash-meeting-neg-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let mut app = AppShell::new(None).with_store(AppStore::at(Some(dir.clone())));

    assert!(bridge_cmds(&mut app, r#"{"t":"meetingCreateDraft","project":"p"}"#).is_empty());
    assert!(bridge_cmds(&mut app, r#"{"t":"meetingCreateDraft","project":"p","title":"   ","participants":[]}"#).is_empty());
    let long_title = "x".repeat(crate::meeting::MEETING_TITLE_MAX + 1);
    assert!(bridge_cmds(
        &mut app,
        &format!(r#"{{"t":"meetingCreateDraft","project":"p","title":"{long_title}","participants":[]}}"#)
    )
    .is_empty());
    assert!(bridge_cmds(
        &mut app,
        r#"{"t":"meetingCreateDraft","project":"p","title":"x","participants":["legacy"]}"#
    )
    .is_empty());
    assert!(bridge_cmds(&mut app, r#"{"t":"meetingStartDraft","meetingId":"  "}"#).is_empty());
    assert!(bridge_cmds(&mut app, r#"{"t":"meetingStartDraft","meetingId":"a..b"}"#).is_empty());
    assert!(bridge_cmds(&mut app, r#"{"t":"meetingStartDraft","meetingId":"a\\b"}"#).is_empty());
    assert!(bridge_cmds(&mut app, r#"{"t":"meetingStartDraft"}"#).is_empty());
    assert!(bridge_cmds(&mut app, r#"{"t":"meetingNotes"}"#).is_empty());
    assert!(bridge_cmds(&mut app, r#"{"t":"meetingOpen","id":"  "}"#).is_empty());
    let v: serde_json::Value =
        serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingOpen","id":"nope"}"#).unwrap())
            .unwrap();
    assert_eq!(v["t"], "meetingOpenResult");
    assert_eq!(v["ok"], false);
    assert_eq!(v["error"], "会话不存在");
    let v: serde_json::Value =
        serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingPause"}"#).unwrap()).unwrap();
    assert_eq!(v["ok"], false);
    assert_eq!(v["state"], "idle");
    assert_eq!(v["seconds"], 0);
    assert_eq!(v["error"], "无进行中的会议");
    let v: serde_json::Value =
        serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingNotes","text":"x"}"#).unwrap())
            .unwrap();
    assert_eq!(v["error"], "无进行中的会议");
    let v: serde_json::Value =
        serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingRecordOn"}"#).unwrap()).unwrap();
    assert_eq!(v["error"], "仅进行中的会议可开录音");

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn bridge_meeting_a22_rejects_malformed_inbound_silently() {
    let dir = std::env::temp_dir().join(format!(
        "crabpad-ash-meeting-a22neg-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let mut app = AppShell::new(None).with_store(AppStore::at(Some(dir.clone())));

    assert!(bridge_cmds(&mut app, r#"{"t":"meetingUpdateTranscript","speaker":"a","text":"b"}"#).is_empty());
    assert!(bridge_cmds(&mut app, r#"{"t":"meetingUpdateTranscript","seq":1,"text":"b"}"#).is_empty());
    assert!(bridge_cmds(&mut app, r#"{"t":"meetingUpdateTranscript","seq":1,"speaker":"a"}"#).is_empty());
    assert!(bridge_cmds(&mut app, r#"{"t":"meetingUpdateTranscript","seq":4294967296,"speaker":"a","text":"b"}"#).is_empty());
    assert!(bridge_cmds(&mut app, r#"{"t":"meetingUpdateTranscript","seq":"1","speaker":"a","text":"b"}"#).is_empty());
    assert!(bridge_cmds(&mut app, r#"{"t":"meetingArchive"}"#).is_empty());
    assert!(bridge_cmds(&mut app, r#"{"t":"meetingArchive","id":123}"#).is_empty());
    for odd in [r#"{"t":"meetingArchive","id":"  "}"#, r#"{"t":"meetingArchive","id":"a..b"}"#] {
        let v: serde_json::Value =
            serde_json::from_str(&bridge_cmd(&mut app, odd).unwrap()).unwrap();
        assert_eq!(v["action"], "archive", "{odd}");
        assert_eq!(v["ok"], false, "{odd}");
        assert_eq!(v["error"], "会话不存在或已结束", "{odd}");
    }
    assert!(bridge_cmds(&mut app, r#"{"t":"meetingReveal"}"#).is_empty());
    assert!(bridge_cmds(&mut app, r#"{"t":"meetingSearch","mode":"lexical"}"#).is_empty());
    assert!(bridge_cmds(&mut app, r#"{"t":"meetingSearch","query":"x"}"#).is_empty());
    assert!(bridge_cmds(&mut app, r#"{"t":"meetingSearch","query":"x","mode":"vector"}"#).is_empty());
    assert!(bridge_cmds(&mut app, r#"{"t":"meetingRetrySeg","seq":1}"#).is_empty());
    assert!(bridge_cmds(&mut app, r#"{"t":"meetingRetrySeg","meetingId":"m"}"#).is_empty());
    assert!(bridge_cmds(&mut app, r#"{"t":"meetingTranslateSeg","seq":1}"#).is_empty());
    assert!(bridge_cmds(&mut app, r#"{"t":"meetingTranslateSeg","meetingId":"m"}"#).is_empty());
    assert!(bridge_cmds(&mut app, r#"{"t":"meetingSummarize"}"#).is_empty());
    assert!(bridge_cmds(&mut app, r#"{"t":"meetingSummarize","text":"x","participants":"王五"}"#).is_empty());
    assert!(bridge_cmds(&mut app, r#"{"t":"meetingSummarize","text":"x","participants":[1,2]}"#).is_empty());
    let v: serde_json::Value = serde_json::from_str(
        &bridge_cmd(&mut app, r#"{"t":"meetingUpdateTranscript","seq":1,"speaker":"a","text":"b"}"#).unwrap(),
    )
    .unwrap();
    assert_eq!(v["error"], "无进行中的会议");
    let v: serde_json::Value =
        serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingAudioMerge"}"#).unwrap()).unwrap();
    assert_eq!(v["error"], "无打开的会议");
    assert!(bridge_cmds(
        &mut app,
        &format!(
            r#"{{"t":"meetingRetrySeg","meetingId":"{}","seq":1}}"#,
            "x".repeat(200)
        )
    )
    .is_empty());
    assert!(bridge_cmds(&mut app, r#"{"t":"meetingRetrySeg","meetingId":"a..b","seq":1}"#).is_empty());
    let v: serde_json::Value = serde_json::from_str(
        &bridge_cmd(&mut app, r#"{"t":"meetingRetrySeg","meetingId":"m1","seq":1}"#).unwrap(),
    )
    .unwrap();
    assert_eq!(v["error"], "无打开的会议");
    let v: serde_json::Value = serde_json::from_str(
        &bridge_cmd(&mut app, r#"{"t":"meetingTranslateSeg","meetingId":"m","seq":1}"#).unwrap(),
    )
    .unwrap();
    assert_eq!(v["error"], "未开启翻译（会议设置 → 纪要生成 → 译文语言）");
    let v: serde_json::Value =
        serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingReveal","name":"x.md"}"#).unwrap()).unwrap();
    assert_eq!(v["error"], "无进行中的会议");

    std::fs::remove_dir_all(&dir).ok();
}

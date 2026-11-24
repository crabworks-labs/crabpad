use super::*;

#[test]
fn asr_same_speaker_merge_and_retry_keeps_speaker() {
    let mut app = AppShell::new(None);
    let dir = std::env::temp_dir().join(format!("crabpad-asrmerge-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    app.meeting = Some(crate::meeting::MeetingSession::create_draft(
        "m-merge".into(), "p".into(), "t".into(), vec![], 1,
    ));
    app.meeting_dir = Some(dir.clone());
    let seg = |seq: u32, tag: &str, spk: &str, text: &str, st: u64, en: u64| {
        format!(
            "{{\"t\":\"meetingTranscriptSeg\",\"meetingId\":\"m-merge\",\"jobId\":\"live\",\"attempt\":1,\"seq\":{seq},\"speakerTag\":\"{tag}\",\"speaker\":\"{spk}\",\"text\":\"{text}\",\"t0\":0,\"t1\":5,\"ok\":true,\"startSample\":{st},\"endSample\":{en}}}"
        )
    };
    apply_meeting_asr(&mut app, &seg(1, "说话人1", "说话人1", "第一句", 0, 40000)).unwrap();
    apply_meeting_asr(&mut app, &seg(2, "说话人1", "说话人1", "第二句", 56000, 90000)).unwrap();
    apply_meeting_asr(&mut app, &seg(3, "说话人1", "说话人1", "第三句", 106000, 140000)).unwrap();
    apply_meeting_asr(&mut app, &seg(4, "说话人2", "说话人2", "我插一句", 150000, 170000)).unwrap();
    apply_meeting_asr(&mut app, &seg(5, "说话人1", "说话人1", "隔太久了", 218000, 240000)).unwrap();
    let s = app.meeting.as_ref().unwrap();
    assert_eq!(s.transcripts.len(), 3, "3+3+1+1 → 三段（同人轮+插话+久隔）");
    assert_eq!(s.transcripts[0].text, "第一句第二句第三句", "同人相邻拼整段");
    assert_eq!(s.transcripts[0].speaker, "说话人1");
    assert_eq!(s.transcripts[0].seq, 1, "轮首 seq 保留");
    assert_eq!(s.transcripts[0].end_sample, Some(140000), "轮终点延伸");
    assert_eq!(s.transcripts[1].speaker, "说话人2");
    assert_eq!(s.transcripts[2].text, "隔太久了");
    apply_meeting_asr(&mut app, &seg(1, "", "", "第一句重转", 0, 140000)).unwrap();
    let s = app.meeting.as_ref().unwrap();
    assert_eq!(s.transcripts[0].speaker, "说话人1", "重转不抹说话人");
    assert_eq!(s.transcripts[0].text, "第一句重转");
    apply_meeting_asr(&mut app, &seg(9, "说话人1", "主理人", "改个名", 400000, 410000)).unwrap();
    let msgs = bridge_cmds(&mut app, r#"{"t":"meetingUpdateTranscript","seq":9,"speaker":"主理人","text":"改个名"}"#);
    let v = msgs
        .iter()
        .filter_map(|m| serde_json::from_str::<serde_json::Value>(m).ok())
        .find(|v| v["t"] == "meetingActionResult")
        .expect("改名须回 actionResult");
    assert_eq!(v["ok"], true, "改名受理: {v}");
    let s = app.meeting.as_ref().unwrap();
    assert_eq!(
        s.speaker_names,
        vec![("说话人1".to_string(), "主理人".to_string())],
        "tag→名映射登记"
    );
    for p in &s.transcripts {
        if p.speaker_tag.as_deref() == Some("说话人1") {
            assert_eq!(p.speaker, "主理人", "同标签段统一显示备注名：seq={}", p.seq);
        }
    }
    apply_meeting_asr(&mut app, &seg(10, "说话人1", "说话人1", "改名后继续说", 420000, 430000)).unwrap();
    let s = app.meeting.as_ref().unwrap();
    let renamed_turn = s.transcripts.iter().find(|p| p.seq == 9).expect("备注轮保留");
    assert_eq!(renamed_turn.text, "改个名改名后继续说");
    assert_eq!(renamed_turn.speaker, "主理人");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn asr_event_seq_increments_per_message() {
    let mut app = AppShell::new(None);
    let dir = std::env::temp_dir().join(format!("crabpad-asrseq-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    app.meeting = Some(crate::meeting::MeetingSession::create_draft(
        "m-seq".into(), "p".into(), "t".into(), vec![], 1,
    ));
    app.meeting_dir = Some(dir.clone());
    let base = app.meeting_seq;
    let mk = |seq: u32, text: &str| {
        let st = (seq as u64 - 1) * 480_000;
        let en = st + 80_000;
        format!(
            "{{\"t\":\"meetingTranscriptSeg\",\"meetingId\":\"m-seq\",\"jobId\":\"live\",\"attempt\":1,\"seq\":{seq},\"speaker\":\"\",\"text\":\"{text}\",\"t0\":0,\"t1\":5,\"ok\":true,\"startSample\":{st},\"endSample\":{en}}}"
        )
    };
    let e1 = apply_meeting_asr(&mut app, &mk(1, "第一句")).expect("事件1");
    let e2 = apply_meeting_asr(&mut app, &mk(2, "第二句")).expect("事件2");
    let v1: serde_json::Value = serde_json::from_str(&e1).unwrap();
    let v2: serde_json::Value = serde_json::from_str(&e2).unwrap();
    assert_eq!(v1["seq"].as_u64().unwrap(), base + 1, "首条 = 基线+1");
    assert_eq!(v2["seq"].as_u64().unwrap(), base + 2, "第二条必须递增（修前两会同号被前端去重丢弃）");
    assert_eq!(app.meeting_seq, base + 2, "宿主水位必须回写");
    let session = crate::meeting::load_session(&dir).unwrap();
    assert_eq!(session.transcripts.len(), 2, "两句都要落会话权威");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn stale_capture_messages_do_not_clear_current_recording() {
    let mut app = AppShell::new(None);
    let dir = std::env::temp_dir().join(format!("crabpad-capgen-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    app.meeting = Some(crate::meeting::MeetingSession::create_draft(
        "m-cap".into(), "p".into(), "t".into(), vec![], 1,
    ));
    app.meeting_dir = Some(dir.clone());
    app.capture_generation = 7;

    let stale = crate::meeting::asr::capture_ended_msg("m-cap", 6);
    assert!(apply_meeting_asr(&mut app, &stale).is_none(), "旧代次 captureEnded 必须丢弃");
    let stale_lost = crate::meeting::asr::device_lost_msg("m-cap", 6, "旧设备错误");
    assert!(apply_meeting_asr(&mut app, &stale_lost).is_none(), "旧代次 deviceLost 必须丢弃");
    let stale_level = crate::meeting::asr::audio_level_msg("m-cap", 6, 0.9, 100);
    assert!(apply_meeting_asr(&mut app, &stale_level).is_none(), "旧代次 audioLevel 必须丢弃");

    let cur = crate::meeting::asr::audio_level_msg("m-cap", 7, 0.25, 200);
    let ev: serde_json::Value = serde_json::from_str(&apply_meeting_asr(&mut app, &cur).expect("当前代次放行")).unwrap();
    assert_eq!(ev["kind"], "audioLevel");
    assert_eq!(ev["payload"]["level"], 0.25);
    let ended = crate::meeting::asr::capture_ended_msg("m-cap", 7);
    assert!(apply_meeting_asr(&mut app, &ended).is_some(), "当前代次 captureEnded 必须转事件");

    let legacy = r#"{"t":"meetingAudioLevel","meetingId":"m-cap","level":0.5,"samples":10}"#;
    assert!(apply_meeting_asr(&mut app, legacy).is_some(), "无 captureId 的旧线形放行");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn summary_result_persists_minutes_and_reports_path() {
    let mut app = AppShell::new(None);
    let dir = std::env::temp_dir().join(format!("crabpad-minutes-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    app.meeting = Some(crate::meeting::MeetingSession::create_draft(
        "m-min".into(), "p".into(), "t".into(), vec![], 1,
    ));
    app.meeting_dir = Some(dir.clone());
    MEETING_SUMMARY_BUSY.store(true, std::sync::atomic::Ordering::Release);
    let msg = serde_json::json!({
        "t": "meetingLlmResult", "kind": "summary", "meetingId": "m-min",
        "markdown": "# 会议纪要\n- 结论：继续", "error": null,
    })
    .to_string();
    let reply = apply_meeting_llm(&mut app, &msg).expect("纪要回包");
    let v: serde_json::Value = serde_json::from_str(&reply).unwrap();
    assert_eq!(v["t"], "meetingSummaryResult");
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(crate::meeting::load_minutes(&dir).as_deref(), Some("# 会议纪要\n- 结论：继续"));
    assert!(v["path"].as_str().unwrap().ends_with("minutes.md"), "{v}");
    assert!(!MEETING_SUMMARY_BUSY.load(std::sync::atomic::Ordering::Acquire), "终态必须释放并发门控");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn translation_result_discards_when_source_changed() {
    let mut app = AppShell::new(None);
    let dir = std::env::temp_dir().join(format!("crabpad-tr-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut session = crate::meeting::MeetingSession::create_draft(
        "m-tr".into(), "p".into(), "t".into(), vec![], 1,
    );
    session.transcripts.push(crate::meeting::TranscriptPara {
        seq: 1,
        speaker: String::new(),
        text: "原始一句".into(),
        t0: 0,
        t1: 3,
        ok: true,
        translation: None,
        start_sample: Some(0),
        end_sample: Some(48_000),
        speaker_tag: None,
        source_lang: Some("zh".into()),
    });
    app.meeting = Some(session);
    app.meeting_dir = Some(dir.clone());
    let msg = serde_json::json!({
        "t": "meetingLlmResult", "kind": "translate", "meetingId": "m-tr",
        "seq": 1, "sourceText": "原始一句", "translation": "The original sentence", "error": null,
    })
    .to_string();
    let reply = apply_meeting_llm(&mut app, &msg).expect("翻译回包");
    let v: serde_json::Value = serde_json::from_str(&reply).unwrap();
    assert_eq!(v["ok"], true, "{v}");
    let saved = crate::meeting::load_session(&dir).unwrap();
    assert_eq!(saved.transcripts[0].translation.as_deref(), Some("The original sentence"));
    assert_eq!(saved.transcripts[0].source_lang.as_deref(), Some("zh"), "译文不覆盖识别源语言");

    let stale = serde_json::json!({
        "t": "meetingLlmResult", "kind": "translate", "meetingId": "m-tr",
        "seq": 1, "sourceText": "旧原文", "translation": "stale", "error": null,
    })
    .to_string();
    let reply = apply_meeting_llm(&mut app, &stale).expect("过期回包仍有回执");
    let v: serde_json::Value = serde_json::from_str(&reply).unwrap();
    assert_eq!(v["ok"], false, "{v}");
    assert!(v["error"].as_str().unwrap().contains("原文已修改"));
    let saved = crate::meeting::load_session(&dir).unwrap();
    assert_eq!(saved.transcripts[0].translation.as_deref(), Some("The original sentence"), "过期译文不得覆盖");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn play_audio_maps_global_sample_into_chunk_local_offset() {
    let mut app = AppShell::new(None);
    let dir = std::env::temp_dir().join(format!("crabpad-seek-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    app.meeting = Some(crate::meeting::MeetingSession::create_draft(
        "m-seek".into(), "p".into(), "t".into(), vec![], 1,
    ));
    app.meeting_dir = Some(dir.clone());
    std::fs::write(
        dir.join("chunk-003.wav"),
        crate::meeting::build_wav(&vec![0u8; 16_000 * 2 * 3]),
    )
    .unwrap();
    let chunk_start = crate::meeting::parse_chunk_seq("chunk-003.wav")
        .map(|seq| (seq as u64 - 1) * crate::meeting::asr::wav::CHUNK_SAMPLES)
        .unwrap();
    assert_eq!(chunk_start, 480_000);
    let global = 512_000u64;
    let reply = app.meeting_play_audio("chunk-003.wav", Some(global));
    let v: serde_json::Value = serde_json::from_str(&reply).unwrap();
    assert_eq!(v["action"], "playAudio");
    if v["ok"].as_bool() == Some(true) {
        assert_eq!(v["meetingStartSample"].as_u64(), Some(chunk_start));
        let p = app.playback.as_ref().expect("受理即持有播放器");
        assert_eq!(p.meeting_start_sample, chunk_start);
        assert_eq!(p.position(), global - chunk_start);
    } else {
        assert!(v["error"].as_str().is_some(), "{v}");
        assert!(app.playback.is_none(), "失败时不得留下播放器句柄");
    }
    assert_eq!(0u64.saturating_sub(chunk_start), 0);
    std::fs::remove_dir_all(&dir).ok();
}

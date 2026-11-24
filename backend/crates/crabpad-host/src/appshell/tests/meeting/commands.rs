use super::*;

#[test]
fn bridge_meeting_a22_commands_end_to_end() {
    let dir = std::env::temp_dir().join(format!(
        "crabpad-ash-meeting-a22-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let mut app = AppShell::new(None).with_store(AppStore::at(Some(dir.clone())));

    let create = r#"{"t":"meetingCreateDraft","project":"研发部","title":"周会","participants":[{"name":"张三","organization":"研发部","title":"经理","contact":"138"}]}"#;
    let v: serde_json::Value = serde_json::from_str(&bridge_cmd(&mut app, create).unwrap()).unwrap();
    let id = v["meetingId"].as_str().unwrap().to_string();
    let session_dir = PathBuf::from(v["dir"].as_str().unwrap());
    let start = format!(r#"{{"t":"meetingStartDraft","meetingId":"{id}"}}"#);
    bridge_cmds(&mut app, &start);
    assert_eq!(
        crate::meeting::load_session(&session_dir).unwrap().phase,
        crate::meeting::Phase::Recording
    );

    {
        let mut s = crate::meeting::load_session(&session_dir).unwrap();
        s.transcripts.push(crate::meeting::TranscriptPara {
            seq: 1,
            speaker: "张三".into(),
            text: "讨论了缓存穿透的优化方案".into(),
            t0: 65,
            t1: 70,
            ok: true,
            translation: None,
            start_sample: None,
            end_sample: None,
            speaker_tag: None,
            source_lang: None,
        });
        s.transcripts.push(crate::meeting::TranscriptPara {
            seq: 2,
            speaker: "?".into(),
            text: String::new(),
            t0: 70,
            t1: 80,
            ok: false,
            translation: Some("stale".into()),
            start_sample: None,
            end_sample: None,
            speaker_tag: None,
            source_lang: None,
        });
        crate::meeting::save_session_atomic(&session_dir, &s).unwrap();
        crate::meeting::save_notes(&session_dir, "[01:05] ● 缓存命中率需提升").unwrap();
    }

    let arch = format!(r#"{{"t":"meetingArchive","id":"{id}"}}"#);
    let msgs = bridge_cmds(&mut app, &arch);
    assert_eq!(msgs.len(), 2, "stateChanged + actionResult：{msgs:?}");
    let ev: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
    assert_eq!(ev["kind"], "stateChanged");
    assert_eq!(ev["payload"]["state"], "cancelled");
    assert_eq!(ev["payload"]["meetingId"], id);
    let v: serde_json::Value = serde_json::from_str(msgs.last().unwrap()).unwrap();
    assert_eq!(v["t"], "meetingActionResult");
    assert_eq!(v["action"], "archive");
    assert_eq!(v["ok"], true);
    let archived = crate::meeting::load_session(&session_dir).unwrap();
    assert_eq!(archived.phase, crate::meeting::Phase::Cancelled);
    assert!(archived.ended_unix.is_some(), "归档同时落结束时刻");
    let v: serde_json::Value = serde_json::from_str(&bridge_cmd(&mut app, &arch).unwrap()).unwrap();
    assert_eq!(v["ok"], false);
    assert_eq!(v["error"], "会话不存在或已结束");
    let v: serde_json::Value =
        serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingArchive","id":"nope"}"#).unwrap()).unwrap();
    assert_eq!(v["error"], "会话不存在或已结束");

    let open = format!(r#"{{"t":"meetingOpen","id":"{id}"}}"#);
    let msgs = bridge_cmds(&mut app, &open);
    let op: serde_json::Value = serde_json::from_str(msgs.last().unwrap()).unwrap();
    assert_eq!(op["ok"], true);
    assert_eq!(op["phase"], "cancelled");
    assert_eq!(op["transcripts"].as_array().unwrap().len(), 2);
    assert_eq!(op["notes"], "[01:05] ● 缓存命中率需提升");

    let upd = r#"{"t":"meetingUpdateTranscript","seq":2,"speaker":"李四","text":"补充：缓存改造列入下季度"}"#;
    let msgs = bridge_cmds(&mut app, upd);
    assert_eq!(msgs.len(), 2, "事件 + 动作回包：{msgs:?}");
    let ev: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
    assert_eq!(ev["kind"], "transcript");
    assert_eq!(ev["payload"]["seq"], 2);
    assert_eq!(ev["payload"]["speaker"], "李四");
    assert_eq!(ev["payload"]["ok"], true, "人工修正后失败占位转正");
    assert!(ev["payload"]["translation"].is_null(), "正文改写清空旧译文");
    let v: serde_json::Value = serde_json::from_str(msgs.last().unwrap()).unwrap();
    assert_eq!(v["action"], "updateTranscript");
    assert_eq!(v["ok"], true);
    let on_disk = crate::meeting::load_session(&session_dir).unwrap();
    assert_eq!(on_disk.transcripts[1].text, "补充：缓存改造列入下季度");
    assert!(on_disk.transcripts[1].ok);
    let v: serde_json::Value = serde_json::from_str(
        &bridge_cmd(&mut app, r#"{"t":"meetingUpdateTranscript","seq":99,"speaker":"a","text":"b"}"#).unwrap(),
    )
    .unwrap();
    assert_eq!(v["ok"], false);
    assert_eq!(v["error"], "转写段不存在");

    // reveal 成功会打开资源管理器；这里保留原来的守卫与失败分支。
    let v: serde_json::Value = serde_json::from_str(
        &bridge_cmd(&mut app, r#"{"t":"meetingReveal","name":"a/b.md"}"#).unwrap(),
    )
    .unwrap();
    assert_eq!(v["action"], "reveal");
    assert_eq!(v["error"], "非法文件名");
    for bad in [r#"{"t":"meetingReveal","name":"..\\x.md"}"#, r#"{"t":"meetingReveal","name":"nope.md"}"#] {
        let v: serde_json::Value = serde_json::from_str(&bridge_cmd(&mut app, bad).unwrap()).unwrap();
        assert_eq!(v["ok"], false, "{bad}");
    }
    let v: serde_json::Value =
        serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingReveal","name":"nope.md"}"#).unwrap()).unwrap();
    assert_eq!(v["error"], "文件不存在或越出会话目录");

    let v: serde_json::Value =
        serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingAudioMerge"}"#).unwrap()).unwrap();
    assert_eq!(v["t"], "meetingAudioMergeResult");
    assert_eq!(v["meetingId"], id);
    assert_eq!(v["ok"], false);
    assert!(v["error"].as_str().unwrap().contains("无录音切片"), "实际: {}", v["error"]);
    std::fs::write(
        session_dir.join("chunk-001.wav"),
        crate::meeting::build_wav(&vec![1u8; 3200]),
    )
    .unwrap();
    std::fs::write(
        session_dir.join("chunk-002.wav"),
        crate::meeting::build_wav(&vec![2u8; 3200]),
    )
    .unwrap();
    let v: serde_json::Value =
        serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingAudioMerge"}"#).unwrap()).unwrap();
    assert_eq!(v["ok"], true);
    assert!(v.get("error").is_none());
    let full = session_dir.join(crate::meeting::FULL_RECORDING_NAME);
    assert!(full.is_file(), "合并产物落会话目录");
    assert_eq!(
        crate::meeting::wav_duration_ms(&std::fs::read(&full).unwrap()),
        Some(200)
    );

    let v: serde_json::Value = serde_json::from_str(
        &bridge_cmd(&mut app, r#"{"t":"meetingSearch","query":"缓存","mode":"lexical"}"#).unwrap(),
    )
    .unwrap();
    assert_eq!(v["t"], "meetingSearchResult");
    assert_eq!(v["query"], "缓存");
    assert_eq!(v["mode"], "lexical");
    assert_eq!(v["degraded"], false);
    let kinds: Vec<String> = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["kind"].as_str().unwrap_or("").to_string())
        .collect();
    assert!(kinds.contains(&"notes".to_string()), "{kinds:?}");
    assert!(kinds.contains(&"transcript".to_string()), "{kinds:?}");
    let v: serde_json::Value = serde_json::from_str(
        &bridge_cmd(&mut app, r#"{"t":"meetingSearch","query":"缓存","mode":"semantic"}"#).unwrap(),
    )
    .unwrap();
    assert_eq!(v["degraded"], true);
    assert_eq!(v["items"].as_array().unwrap().len(), 0);
    assert!(v["error"].as_str().unwrap().contains("CapabilityUnavailable"));
    let v: serde_json::Value = serde_json::from_str(
        &bridge_cmd(&mut app, r#"{"t":"meetingSearch","query":"缓存","mode":"hybrid","limit":1}"#).unwrap(),
    )
    .unwrap();
    assert_eq!(v["degraded"], true, "hybrid 语义部分未启用 → 按 lexical 执行并标降级");
    assert_eq!(v["items"].as_array().unwrap().len(), 1, "limit 生效");
    assert!(v["error"].as_str().unwrap().contains("hybrid"));

    let v: serde_json::Value = serde_json::from_str(
        &bridge_cmd(&mut app, &format!(r#"{{"t":"meetingRetrySeg","meetingId":"{id}","seq":1}}"#)).unwrap(),
    )
    .unwrap();
    assert_eq!(v["action"], "retrySeg");
    assert_eq!(v["ok"], false);
    assert_eq!(v["error"], "该段已转写成功");
    let v: serde_json::Value = serde_json::from_str(
        &bridge_cmd(&mut app, &format!(r#"{{"t":"meetingRetrySeg","meetingId":"{id}","seq":999}}"#)).unwrap(),
    )
    .unwrap();
    assert_eq!(v["error"], "音频切片不存在，无法重转");
    std::fs::write(
        session_dir.join("chunk-003.wav"),
        crate::meeting::build_wav(&vec![3u8; 3200]),
    )
    .unwrap();
    {
        let mut s = crate::meeting::load_session(&session_dir).unwrap();
        s.transcripts.push(crate::meeting::TranscriptPara {
            seq: 3,
            speaker: "?".into(),
            text: String::new(),
            t0: 80,
            t1: 90,
            ok: false,
            translation: None,
            start_sample: None,
            end_sample: None,
            speaker_tag: None,
            source_lang: None,
        });
        crate::meeting::save_session_atomic(&session_dir, &s).unwrap();
    }
    bridge_cmds(&mut app, &open);
    let v: serde_json::Value = serde_json::from_str(
        &bridge_cmd(&mut app, &format!(r#"{{"t":"meetingRetrySeg","meetingId":"{id}","seq":3}}"#)).unwrap(),
    )
    .unwrap();
    assert_eq!(v["ok"], false);
    assert_eq!(v["error"], "本地转写引擎不可用");
    let v: serde_json::Value = serde_json::from_str(
        &bridge_cmd(&mut app, &format!(r#"{{"t":"meetingRetrySeg","meetingId":"other","seq":3}}"#)).unwrap(),
    )
    .unwrap();
    assert_eq!(v["error"], "打开的会议已变化");

    let v: serde_json::Value = serde_json::from_str(
        &bridge_cmd(&mut app, &format!(r#"{{"t":"meetingTranslateSeg","meetingId":"{id}","seq":1}}"#)).unwrap(),
    )
    .unwrap();
    assert_eq!(v["action"], "translateSeg");
    assert_eq!(v["ok"], false);
    assert_eq!(v["error"], "未开启翻译（会议设置 → 纪要生成 → 译文语言）");

    let sum = r#"{"t":"meetingSummarize","text":"要点一\n要点二","title":"季度复盘","participants":["王五","赵六"]}"#;
    let v: serde_json::Value = serde_json::from_str(&bridge_cmd(&mut app, sum).unwrap()).unwrap();
    assert_eq!(v["t"], "meetingSummaryResult");
    assert_eq!(v["meetingId"], id);
    assert_eq!(v["ok"], false);
    assert!(v["error"].as_str().unwrap().contains("LLM 未配置"));
    assert!(v.get("markdown").is_none() && v.get("path").is_none());
    let after = crate::meeting::load_session(&session_dir).unwrap();
    assert_eq!(after.title, "季度复盘", "标题覆盖落盘（老架构同）");
    assert_eq!(
        after.participants.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
        vec!["王五", "赵六"],
        "参会人按名单整体替换"
    );
    assert_eq!(crate::meeting::load_notes(&session_dir), "要点一\n要点二");
    app.meeting = None;
    app.meeting_dir = None;
    let v: serde_json::Value = serde_json::from_str(&bridge_cmd(&mut app, sum).unwrap()).unwrap();
    assert_eq!(v["t"], "meetingActionResult");
    assert_eq!(v["action"], "summarize");
    assert_eq!(v["error"], "无进行中的会议");

    std::fs::remove_dir_all(&dir).ok();
}

use crate::*;
use crate::migration::seam;
use crate::storage::atomic_write;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

fn tmp_dir(tag: &str) -> PathBuf {
    let mut p = std::env::temp_dir();
    let uniq = format!(
        "crabpad-meeting-{}-{}-{}",
        tag,
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    p.push(uniq);
    std::fs::create_dir_all(&p).unwrap();
    p
}

#[test]
fn sanitize_component_replaces_truncates_and_falls_back() {
    assert_eq!(sanitize_component("研发:部/周会*"), "研发_部_周会_");
    assert_eq!(sanitize_component("  "), DEFAULT_PROJECT);
    assert_eq!(sanitize_component("."), DEFAULT_PROJECT);
    assert_eq!(sanitize_component(".."), DEFAULT_PROJECT);
    assert_eq!(sanitize_component("尾部点. "), "尾部点");
    assert_eq!(sanitize_component(&"甲".repeat(80)).chars().count(), 64);
}

#[test]
fn session_dir_is_three_levels_and_empty_id_has_no_trailing_separator() {
    let root = PathBuf::from(r"D:\data");
    let parent = session_dir(&root, "项目A", "20261015", "");
    assert_eq!(parent, root.join("项目A").join("20261015"));
    // 空 id 分支：不得产生尾随分隔符（老 P0「三级树被吞」回归锁）
    assert!(parent.parent().unwrap().ends_with("项目A"));
    assert_eq!(parent.file_name().unwrap(), "20261015");
    let full = session_dir(&root, "项目A", "20261015", "20261015-093000");
    assert_eq!(full.parent().unwrap(), parent);
    assert_eq!(full.file_name().unwrap(), "20261015-093000");
}

#[test]
fn allocate_session_dir_dedupes_collisions() {
    let root = tmp_dir("alloc");
    let (d1, id1) = allocate_session_dir(&root, "P", "20261015", "20261015-093000").unwrap();
    assert_eq!(id1, "20261015-093000");
    assert!(d1.is_dir());
    let (d2, id2) = allocate_session_dir(&root, "P", "20261015", "20261015-093000").unwrap();
    assert_eq!(id2, "20261015-093000-2");
    assert_ne!(d1, d2);
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn state_machine_legal_and_illegal_transitions() {
    let mut s = MeetingSession::create_draft("id".into(), "P".into(), "T".into(), vec![], 100);
    assert_eq!(s.phase, Phase::Draft);
    assert_eq!(s.elapsed_secs(500), 0, "草稿不计时");
    assert!(s.start_draft(200));
    assert_eq!(s.phase, Phase::Recording);
    assert_eq!(s.elapsed_secs(500), 300);
    assert!(matches!(advance(&mut s, MeetingEv::Pause, 300), MeetingOut::StateChanged(Phase::Paused)));
    // 暂停于 t=300、查询 t=500：200 秒暂停段整体剔除（500-200-0-200）
    assert_eq!(s.elapsed_secs(500), 100, "暂停期间不计时");
    assert!(matches!(advance(&mut s, MeetingEv::Resume, 400), MeetingOut::StateChanged(Phase::Recording)));
    assert_eq!(s.elapsed_secs(700), 400);
    assert!(matches!(advance(&mut s, MeetingEv::Stop, 700), MeetingOut::StateChanged(Phase::Stopping)));
    assert!(matches!(advance(&mut s, MeetingEv::Finish, 700), MeetingOut::StateChanged(Phase::Done)));
    assert_eq!(s.ended_unix, Some(700));
    // 非法转移：会话不动 + Error
    let before = s.phase;
    assert!(matches!(advance(&mut s, MeetingEv::Pause, 800), MeetingOut::Error(_)));
    assert_eq!(s.phase, before);
    // Cancel 仅活跃阶段可入
    assert!(matches!(advance(&mut s, MeetingEv::Cancel, 900), MeetingOut::Error(_)));
}

#[test]
fn cancel_from_paused_closes_out_current_pause_segment() {
    let mut s = MeetingSession::create_draft("id".into(), "P".into(), "T".into(), vec![], 0);
    s.start_draft(0);
    advance(&mut s, MeetingEv::Pause, 10);
    assert!(matches!(advance(&mut s, MeetingEv::Cancel, 30), MeetingOut::StateChanged(Phase::Cancelled)));
    assert_eq!(s.paused_total_secs, 20);
    assert_eq!(s.paused_at_unix, None);
    assert_eq!(s.phase, Phase::Cancelled);
}

#[test]
fn session_json_round_trip_and_legacy_fallback() {
    let mut s = MeetingSession::create_draft(
        "20261015-093000".into(),
        "项目A".into(),
        "周会".into(),
        vec![Participant {
            name: "张三".into(),
            organization: "研发部".into(),
            title: "经理".into(),
            contact: "138".into(),
        }],
        100,
    );
    s.transcripts.push(TranscriptPara {
        seq: 1,
        speaker: "张三".into(),
        text: "你好".into(),
        t0: 5,
        t1: 9,
        ok: true,
        translation: Some("hello".into()),
        start_sample: None,
        end_sample: None,
        speaker_tag: None,
        source_lang: None,
    });
    let back = MeetingSession::from_json(&s.to_json()).unwrap();
    assert_eq!(back.title, "周会");
    assert_eq!(back.phase, Phase::Draft);
    assert_eq!(back.participants[0].organization, "研发部");
    assert_eq!(back.transcripts[0].translation.as_deref(), Some("hello"));
    assert_eq!(back.transcripts[0].t1, 9);
    // 旧文件无 createdAt：回退 startedUnix 作创建时刻
    let old = MeetingSession::from_json(&json!({ "id": "x", "startedUnix": 77 })).unwrap();
    assert_eq!(old.created_at, 77);
    assert_eq!(old.phase, Phase::Idle, "未知 phase 回 Idle");
    // 最小必需字段缺失 → None（调用方按无会话处理）
    assert!(MeetingSession::from_json(&json!({})).is_none());
    assert!(MeetingSession::from_json(&json!({ "id": "y" })).is_none());
}

#[test]
fn save_load_notes_and_sessions_scan_round_trip() {
    let root = tmp_dir("scan");
    let (dir, id) = allocate_session_dir(&root, "项目A", "20261015", "20261015-093000").unwrap();
    let s = MeetingSession::create_draft(id.clone(), "项目A".into(), "周会".into(), vec![], 100);
    save_session_atomic(&dir, &s).unwrap();
    save_notes(&dir, "要点 1").unwrap();
    assert_eq!(load_notes(&dir), "要点 1");
    assert!(load_minutes(&dir).is_none());

    let found = find_session_by_id(&root, &id).expect("按 id 定位");
    assert_eq!(found.1.title, "周会");

    let all = find_sessions(&root, false);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].1.id, id);
    assert!(find_sessions(&root, true).is_empty(), "draft 非活跃");

    // recordings：本构建不产切片 → 恒空；顺手钉死命名解析口径
    assert!(recordings(&dir).is_empty());
    std::fs::write(dir.join(chunk_name(1)), b"RIFF").unwrap();
    std::fs::write(dir.join("recording-full.wav"), b"x").unwrap();
    assert_eq!(recordings(&dir), vec!["chunk-001.wav".to_string()]);
    assert_eq!(parse_chunk_seq("chunk-012.wav"), Some(12));
    assert_eq!(parse_chunk_seq("recording-full.wav"), None);
    assert_eq!(parse_chunk_seq("chunk-.wav"), None);
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn prepare_start_draft_guards_and_rename_target_semantics() {
    let s = MeetingSession::create_draft("id1".into(), "P".into(), "T".into(), vec![], 1);
    assert_eq!(prepare_start_draft(None, "id1", 5).unwrap_err(), "无打开的会议");
    assert_eq!(prepare_start_draft(Some(&s), "id2", 5).unwrap_err(), "会议标识不匹配");
    let started = prepare_start_draft(Some(&s), "id1", 5).unwrap();
    assert_eq!(started.phase, Phase::Recording);
    assert_eq!(started.started_unix, 5);
    assert_eq!(prepare_start_draft(Some(&started), "id1", 9).unwrap_err(), "仅草稿会议可启动");

    // rename：空标题/同名幂等 None；非法字符消毒；冲突追加 -2
    assert_eq!(rename_target("cur", "   ", &|_| false), None);
    assert_eq!(rename_target("周会", "周会", &|_| false), None);
    assert_eq!(rename_target("cur", "研发/周会", &|_| false).as_deref(), Some("研发_周会"));
    assert_eq!(
        rename_target("cur", "周会", &|n: &str| n == "周会").as_deref(),
        Some("周会-2")
    );
    assert_eq!(
        rename_target("cur", "周会", &|n: &str| n == "周会" || n == "周会-2").as_deref(),
        Some("周会-3")
    );
}

#[test]
fn outbound_shapes_match_frontend_protocol_contract() {
    // meetingCreateResult：成功键全在场（null 合法）；失败只有 ok:false + error
    let ok: Value = serde_json::from_str(&out_create_result(Some("m1"), Some(r"D:\x"), Some("draft"), None)).unwrap();
    assert_eq!(ok["t"], "meetingCreateResult");
    assert_eq!(ok["ok"], true);
    assert_eq!(ok["meetingId"], "m1");
    assert_eq!(ok["phase"], "draft");
    let ok_null: Value = serde_json::from_str(&out_create_result(None, None, None, Some("存储根不可用"))).unwrap();
    assert_eq!(ok_null["ok"], false);
    assert_eq!(ok_null["error"], "存储根不可用");
    assert!(ok_null.get("meetingId").is_none(), "失败包不带快照键");

    // meetingActionResult：state/seconds 必在场（前端 isMeetingPhase + 非负数硬校验）
    let act: Value = serde_json::from_str(&out_action_result("modeOn", "idle", 0, None)).unwrap();
    assert_eq!(act["action"], "modeOn");
    assert_eq!(act["state"], "idle");
    assert_eq!(act["seconds"], 0);
    assert!(act.get("error").is_none(), "成功包不带 error 键");
    // **关键老架构语义**：`outbound_meeting_action_result` 的线形 `ok` 由
    // `error.is_some()` 推导，而不是由调用方传的 ok 决定——`meeting_reply_action
    // ("start", true, Some(err))`（录音启动失败）真实上线是 `ok:false` + error。
    // 移植时保持逐字一致：error 在场 ⇒ ok:false（否则两端口径分叉）。
    let act_err: Value = serde_json::from_str(&out_action_result("start", "recording", 3, Some("录音启动失败"))).unwrap();
    assert_eq!(act_err["ok"], false, "error 在场 ⇒ 线形 ok:false（老架构同语义）");
    assert_eq!(act_err["error"], "录音启动失败");
    assert_eq!(act_err["seconds"], 3);
    assert_eq!(act_err["state"], "recording", "失败包仍带当前阶段供前端对账");

    // meetingStatusResult：必需键齐备 + localEngine/llmConfigured 如实
    let st: Value = serde_json::from_str(&out_status_result(
        "idle", 0, 0, 0, None, &json!([]), &json!([]), 0, &json!([]), &local_engine_status(), false,
    )).unwrap();
    assert_eq!(st["t"], "meetingStatusResult");
    assert!(st["lastTranscript"].is_null());
    assert_eq!(st["localEngine"]["bundled"], false);
    assert_eq!(st["localEngine"]["running"], false);
    assert_eq!(st["llmConfigured"], false);
    assert_eq!(st["transcripts"], json!([]));

    // meetingListResult / meetingOpenResult / meetingEvent
    let li: Value = serde_json::from_str(&out_list_result(&json!([{ "id": "m1" }]))).unwrap();
    assert_eq!(li["sessions"][0]["id"], "m1");
    let op: Value = serde_json::from_str(&out_open_result(
        "m1", r"D:\x", "done", 9, "n", None, &json!([]), &json!([]), 5, &json!([]), None,
    )).unwrap();
    assert_eq!(op["ok"], true);
    assert!(op["minutes"].is_null(), "无纪要 = null（前端协议已归一为缺省键）");
    let op_err: Value = serde_json::from_str(&out_open_result(
        "", "", "", 0, "", None, &json!([]), &json!([]), 0, &json!([]), Some("会话不存在"),
    )).unwrap();
    assert_eq!(op_err["ok"], false);
    assert_eq!(op_err["error"], "会话不存在");
    assert!(op_err.get("meetingId").is_none());
    let ev: Value = serde_json::from_str(&out_event(1, "stateChanged", json!({"state":"recording"}))).unwrap();
    assert_eq!(ev["seq"], 1);
    assert_eq!(ev["kind"], "stateChanged");
    assert_eq!(ev["payload"]["state"], "recording");
}

#[test]
fn parse_participants_rejects_strings_and_overlong_fields() {
    assert_eq!(parse_participants(None).unwrap_err(), "participants 须为数组");
    assert_eq!(
        parse_participants(Some(&json!(["legacy"]))).unwrap_err(),
        "participant 须为对象"
    );
    assert_eq!(
        parse_participants(Some(&json!([{ "name": "  " }]))).unwrap_err(),
        "participant.name 不能为空"
    );
    assert_eq!(
        parse_participants(Some(&json!([{ "name": "n", "contact": "x".repeat(257) }]))).unwrap_err(),
        "participant.contact 过长"
    );
    let too_many: Vec<Value> = (0..MEETING_PARTICIPANTS_MAX + 1)
        .map(|i| json!({ "name": format!("n{i}") }))
        .collect();
    assert_eq!(parse_participants(Some(&json!(too_many))).unwrap_err(), "participants 过多");
    let ok = parse_participants(Some(&json!([
        { "name": " 张三 ", "organization": "研发部", "title": "经理", "contact": "138" }
    ])))
    .unwrap();
    assert_eq!(ok[0].name, "张三", "字段 trim");
    assert_eq!(ok[0].organization, "研发部");
}

/* ---------- A.22：段改写 / WAV / 合并 / 检索 ---------- */

#[test]
fn update_transcript_marks_ok_and_clears_stale_translation() {
    let mut s = MeetingSession::create_draft(
        "m-1".into(),
        "p".into(),
        "t".into(),
        Vec::new(),
        10,
    );
    s.transcripts.push(TranscriptPara {
        seq: 2,
        speaker: "?".into(),
        text: "旧文".into(),
        t0: 0,
        t1: 3,
        ok: false,
        translation: Some("old-en".into()),
        start_sample: None,
        end_sample: None,
        speaker_tag: None,
        source_lang: None,
    });
    assert!(update_transcript(&mut s, 2, "张三", "新文"), "命中即改写");
    let p = &s.transcripts[0];
    assert_eq!(p.speaker, "张三");
    assert_eq!(p.text, "新文");
    assert!(p.ok, "人工修正后失败占位转正");
    assert!(p.translation.is_none(), "正文改写后旧译文失效清空");
    assert!(!update_transcript(&mut s, 99, "x", "y"), "未命中返回 false");
}

#[test]
fn wav_build_parse_round_trip_and_malformed_rejected() {
    let pcm = vec![0u8; 3200]; // 100ms @16k/16bit/mono
    let wav = build_wav(&pcm);
    assert_eq!(wav.len(), 44 + 3200);
    assert_eq!(&wav[0..4], b"RIFF");
    assert_eq!(&wav[8..12], b"WAVE");
    assert_eq!(wav_duration_ms(&wav), Some(100));
    // 畸形的三种形态：过短 / 无 data 块 / 声明长度超过实际载荷
    assert_eq!(wav_duration_ms(&wav[..40]), None);
    let mut no_data = wav.clone();
    no_data[36..40].copy_from_slice(b"junk");
    assert_eq!(wav_duration_ms(&no_data), None);
    let mut over = wav.clone();
    over[40..44].copy_from_slice(&9999u32.to_le_bytes());
    assert_eq!(wav_duration_ms(&over), None);
    assert_eq!(wav_duration_ms(&build_wav(&[])), None, "零载荷不予判时");
}

#[test]
fn merge_full_recording_concatenates_caches_and_rejects_bad_dirs() {
    let dir = tmp_dir("merge");
    std::fs::create_dir_all(&dir).unwrap();
    // 空目录 → Err（老文案「会话目录无录音切片」）
    let err = merge_full_recording(&dir).unwrap_err();
    assert!(err.contains("无录音切片"), "实际: {err}");
    // 两片（乱序落盘）→ 按 seq 有序拼接 + 规范头重写
    std::fs::write(dir.join("chunk-002.wav"), build_wav(&vec![2u8; 3200])).unwrap();
    std::fs::write(dir.join("chunk-001.wav"), build_wav(&vec![1u8; 3200])).unwrap();
    let out = merge_full_recording(&dir).unwrap();
    assert_eq!(out.file_name().unwrap().to_string_lossy(), FULL_RECORDING_NAME);
    let merged = std::fs::read(&out).unwrap();
    assert_eq!(merged.len(), 44 + 6400);
    assert_eq!(wav_duration_ms(&merged), Some(200), "100ms + 100ms");
    assert_eq!(&merged[44..3244], &vec![1u8; 3200][..], "chunk-001 在前（按 seq 排序）");
    assert_eq!(&merged[3244..], &vec![2u8; 3200][..]);
    // 切片集合未变 → 复用缓存（mtime 不变）
    let first = std::fs::metadata(&out).unwrap().modified().unwrap();
    assert_eq!(merge_full_recording(&dir).unwrap(), out);
    assert_eq!(std::fs::metadata(&out).unwrap().modified().unwrap(), first);
    // 补片后总量变化 → 重建
    std::fs::write(dir.join("chunk-003.wav"), build_wav(&vec![3u8; 3200])).unwrap();
    let merged = std::fs::read(merge_full_recording(&dir).unwrap()).unwrap();
    assert_eq!(wav_duration_ms(&merged), Some(300));
    // 畸形切片头 → Err（不静默跳过，防时长错位）
    std::fs::write(dir.join("chunk-004.wav"), vec![0u8; 100]).unwrap();
    let err = merge_full_recording(&dir).unwrap_err();
    assert!(err.contains("头"), "实际: {err}");
    // 合并产物名不匹配切片命名 → 不污染切片账目
    assert!(parse_chunk_seq(FULL_RECORDING_NAME).is_none());
    assert_eq!(recordings(&dir).len(), 4);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn search_sessions_matches_all_kinds_with_project_filter_and_limit() {
    let root = tmp_dir("search");
    let project = "研发部";
    let (dir_a, _) = allocate_session_dir(&root, project, "20260101", "20260101-100000").unwrap();
    let mut a = MeetingSession::create_draft(
        "20260101-100000".into(),
        project.into(),
        "周会".into(),
        Vec::new(),
        100,
    );
    a.transcripts.push(TranscriptPara {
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
    save_session_atomic(&dir_a, &a).unwrap();
    save_notes(&dir_a, "[01:05] ● 缓存命中率需提升\n无关行").unwrap();
    std::fs::write(dir_a.join("minutes.md"), "# 纪要\n缓存改造列入下季度").unwrap();

    // 四类命中来源：元数据 / 笔记 / 纪要 / 转写段
    let hits = search_sessions(&root, "缓存", None, 50);
    let kinds: Vec<&str> = hits.iter().map(|i| i.kind.as_str()).collect();
    assert!(kinds.contains(&"notes"), "笔记命中: {kinds:?}");
    assert!(kinds.contains(&"minutes"), "纪要命中: {kinds:?}");
    assert!(kinds.contains(&"transcript"), "转写段命中: {kinds:?}");
    let notes = hits.iter().find(|i| i.kind == "notes").unwrap();
    assert_eq!(notes.t0, Some(65), "笔记时间窗取 [MM:SS] 标记");
    assert_eq!(notes.snippet, "[01:05] ● 缓存命中率需提升");
    let tr = hits.iter().find(|i| i.kind == "transcript").unwrap();
    assert_eq!((tr.t0, tr.t1), (Some(65), Some(70)), "转写段直接取 t0/t1");
    assert_eq!(tr.meeting_id, "20260101-100000");

    // 标题命中 → kind='meeting' 且时间窗为 null
    let title_hits = search_sessions(&root, "周会", None, 50);
    assert_eq!(title_hits.len(), 1);
    assert_eq!(title_hits[0].kind, "meeting");
    assert!(title_hits[0].t0.is_none() && title_hits[0].t1.is_none());

    // 项目过滤：不匹配 → 空；匹配 → 命中
    assert!(search_sessions(&root, "缓存", Some("市场部"), 50).is_empty());
    assert!(!search_sessions(&root, "缓存", Some(project), 50).is_empty());
    // limit 截断 + 空查询不命中 + 大小写不敏感
    assert_eq!(search_sessions(&root, "缓存", None, 1).len(), 1);
    assert!(search_sessions(&root, "   ", None, 50).is_empty());
    assert!(!search_sessions(&root, "缓存", None, 50).is_empty());
    // 出站线形逐键（前端 MeetingSearchItem 校验：t0/t1 允许 null，其余必填）
    let v: Value = serde_json::from_str(&out_search_result(
        "缓存",
        "lexical",
        &json!(hits.iter().map(SearchItem::to_json).collect::<Vec<_>>()),
        false,
        None,
    ))
    .unwrap();
    assert_eq!(v["t"], "meetingSearchResult");
    assert_eq!(v["query"], "缓存");
    assert_eq!(v["mode"], "lexical");
    assert_eq!(v["degraded"], false);
    assert!(v.get("error").is_none(), "未降级不带 error 键");
    for item in v["items"].as_array().unwrap() {
        assert!(item["meetingId"].as_str().unwrap().len() > 0);
        assert!(item["project"].is_string());
        assert!(item["title"].is_string());
        assert!(item["kind"].is_string());
        assert!(item["snippet"].is_string());
        assert!(item["createdAt"].as_i64().unwrap() >= 0);
        assert!(item["t0"].is_null() || item["t0"].as_i64().is_some());
        assert!(item["dir"].is_string());
    }
    // semantic 降级形态（无向量索引，不伪造结果）
    let deg: Value = serde_json::from_str(&out_search_result(
        "缓存",
        "semantic",
        &json!([]),
        true,
        Some("CapabilityUnavailable: 语义检索未启用（无向量索引）"),
    ))
    .unwrap();
    assert_eq!(deg["degraded"], true);
    assert!(deg["error"].as_str().unwrap().contains("CapabilityUnavailable"));
    assert_eq!(deg["items"].as_array().unwrap().len(), 0);
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn a22_outbound_shapes_match_frontend_contract() {
    // meetingAudioMergeResult：meetingId 恒在；成功不带 error、失败 ok:false
    let ok: Value = serde_json::from_str(&out_audio_merge_result("m1", None)).unwrap();
    assert_eq!(ok["t"], "meetingAudioMergeResult");
    assert_eq!(ok["meetingId"], "m1");
    assert_eq!(ok["ok"], true);
    assert!(ok.get("error").is_none());
    let bad: Value = serde_json::from_str(&out_audio_merge_result("m1", Some("录音合并失败: x"))).unwrap();
    assert_eq!(bad["ok"], false);
    assert_eq!(bad["error"], "录音合并失败: x");
    // meetingSummaryResult：失败时 markdown/path 省略（前端按 undefined 容忍）
    let s_ok: Value =
        serde_json::from_str(&out_summary_result("m1", Some("# 纪要"), Some("C:\\x\\minutes.md"), None))
            .unwrap();
    assert_eq!(s_ok["ok"], true);
    assert_eq!(s_ok["markdown"], "# 纪要");
    assert_eq!(s_ok["path"], "C:\\x\\minutes.md");
    let s_bad: Value = serde_json::from_str(&out_summary_result("m1", None, None, Some("LLM 未配置"))).unwrap();
    assert_eq!(s_bad["ok"], false);
    assert_eq!(s_bad["error"], "LLM 未配置");
    assert!(s_bad.get("markdown").is_none() && s_bad.get("path").is_none());
    // meetingStorageMigrateResult：三键俱在 + sources 五项
    let mig: Value = serde_json::from_str(&out_storage_migrate_result(
        true,
        false,
        &json!([{ "source": "C:\\old", "copied": true, "verified": true, "deleted": true, "error": null }]),
    ))
    .unwrap();
    assert_eq!(mig["t"], "meetingStorageMigrateResult");
    assert_eq!(mig["ok"], true);
    assert_eq!(mig["retryable"], false);
    let src = &mig["sources"][0];
    for key in ["source", "copied", "verified", "deleted", "error"] {
        assert!(src.get(key).is_some(), "缺键 {key}");
    }
    assert!(src["error"].is_null(), "成功源 error 为 null（前端校验要求 null 或 string）");
}

/* ---------- A.23：会议设置 / 参会人档案（配置面） ---------- */

#[test]
fn a23_settings_doc_defaults_and_storage_mirror() {
    // 空 editor → 完整缺省（含 local 子树）
    let doc = meeting_settings_doc(&json!({}));
    assert_eq!(doc["asrFormat"], "openai-audio");
    assert_eq!(doc["asrModel"], "whisper-1");
    assert_eq!(doc["asrLang"], "zh");
    assert_eq!(doc["translateLang"], "off");
    assert_eq!(doc["minutesNormalize"], true);
    assert_eq!(doc["local"]["enabled"], true);
    assert_eq!(doc["local"]["port"], 18930);
    assert_eq!(doc["local"]["engine"], "sherpa");
    assert_eq!(doc["local"]["modelType"], "sense-voice");
    assert_eq!(doc["local"]["itn"], true);
    assert_eq!(doc["storageDir"], "");
    // 镜像键（meeting_root 读点）优先于 meeting.storageDir，两键冲突以镜像为准
    let doc = meeting_settings_doc(&json!({
        "meetingStorageDir": "D:\\会议",
        "meeting": { "storageDir": "C:\\旧", "asrModel": "custom", "local": { "port": 19000 } },
    }));
    assert_eq!(doc["storageDir"], "D:\\会议");
    assert_eq!(doc["asrModel"], "custom");
    assert_eq!(doc["local"]["port"], 19000);
    assert_eq!(doc["local"]["engine"], "sherpa", "local 缺键回缺省（本构建只有内嵌 sherpa）");
    // 镜像键空白 → 回落 meeting.storageDir
    let doc = meeting_settings_doc(&json!({
        "meetingStorageDir": "   ",
        "meeting": { "storageDir": "C:\\旧" },
    }));
    assert_eq!(doc["storageDir"], "C:\\旧");
}

/* ---------- ASR 设置迁移 / 引擎模式判定（设计 §5.1，2026-10-24） ---------- */

#[test]
fn asr_model_package_id_doc_default_and_merge_whitelist() {
    // doc 缺省 = 默认包 + schemaVersion 2
    let doc = meeting_settings_doc(&json!({}));
    assert_eq!(doc["local"]["modelPackageId"], "sensevoice-small");
    assert_eq!(doc["local"]["schemaVersion"], 2);
    // 合法包 id 写入
    let next = merge_meeting_settings(&doc, &json!({
        "local": { "modelPackageId": "asr-dialect-wu-01" },
    }));
    assert_eq!(next["local"]["modelPackageId"], "asr-dialect-wu-01");
    // 非法包 id（大写/超长/空）保持现值
    let keep = merge_meeting_settings(&next, &json!({
        "local": { "modelPackageId": "Bad_ID" },
    }));
    assert_eq!(keep["local"]["modelPackageId"], "asr-dialect-wu-01");
    let long = merge_meeting_settings(&next, &json!({
        "local": { "modelPackageId": "a".repeat(65) },
    }));
    assert_eq!(long["local"]["modelPackageId"], "asr-dialect-wu-01");
}

#[test]
fn asr_local_asr_mode_engine_choice_migration_rules() {
    // 无 local 子树（新用户）→ 内嵌 sherpa + 默认包
    let m = local_asr_mode(&json!({}));
    assert!(matches!(m, LocalAsrMode::Sherpa { ref package_id, use_itn: true } if package_id == "sensevoice-small"));
    // 有 local 但未显式 engine → sherpa（旧投影缺省不算显式 whisper）
    let m = local_asr_mode(&json!({ "meeting": { "local": { "itn": false } } }));
    assert!(matches!(m, LocalAsrMode::Sherpa { use_itn: false, .. }));
    // 显式 sherpa + 自定义包
    let m = local_asr_mode(&json!({
        "meeting": { "local": { "engine": "sherpa", "modelPackageId": "asr-dialect-wu" } },
    }));
    assert!(matches!(m, LocalAsrMode::Sherpa { ref package_id, .. } if package_id == "asr-dialect-wu"));
    // 显式 whisper → 旧后端不可用（不静默切包）
    let m = local_asr_mode(&json!({ "meeting": { "local": { "engine": "whisper" } } }));
    assert!(matches!(m, LocalAsrMode::Unavailable(r) if r.contains("whisper")));
    // 显式 fire-red/qwen 档 → 不可用
    let m = local_asr_mode(&json!({
        "meeting": { "local": { "engine": "sherpa", "modelType": "qwen3-asr" } },
    }));
    assert!(matches!(m, LocalAsrMode::Unavailable(_)));
    // enabled=false → 关闭
    let m = local_asr_mode(&json!({ "meeting": { "local": { "enabled": false } } }));
    assert!(matches!(m, LocalAsrMode::Unavailable(_)));
    // 非法包 id 回缺省
    let m = local_asr_mode(&json!({
        "meeting": { "local": { "engine": "sherpa", "modelPackageId": "BAD" } },
    }));
    assert!(matches!(m, LocalAsrMode::Sherpa { ref package_id, .. } if package_id == "sensevoice-small"));
}

#[test]
fn asr_session_json_tolerates_new_and_legacy_fields() {
    // 新字段 round-trip
    let mut s = MeetingSession::create_draft("m".into(), "p".into(), "t".into(), vec![], 1);
    s.audio_source = Some(asr::AudioSource {
        format: "wav-pcm16-16k-mono".into(),
        sample_rate: 16000,
        total_samples: 480_000,
        sha256: "abc".into(),
        chunk_seconds: 15,
        chunk_count: 2,
        chunks: vec![(1, 0, 240_000), (2, 240_000, 240_000)],
    });
    s.asr_job = Some(asr::AsrJobMeta {
        id: "asr-1-1".into(),
        kind: "import".into(),
        attempt: 1,
        package_id: "sensevoice-small".into(),
        model_sha: "c71f".into(),
        stage: "transcribing".into(),
        processed: 1,
        total: 2,
        succeeded: 1,
        failed: 0,
        no_speech: 0,
        error: None,
    });
    let back = MeetingSession::from_json(&s.to_json()).unwrap();
    assert_eq!(back.audio_source.as_ref().unwrap().chunk_count, 2);
    assert_eq!(back.asr_job.as_ref().unwrap().stage, "transcribing");
    // 旧数据（无新键）兼容读取
    let legacy = MeetingSession::from_json(&json!({ "id": "old", "startedUnix": 5 })).unwrap();
    assert!(legacy.audio_source.is_none());
    assert!(legacy.asr_job.is_none());
}

#[test]
fn a23_merge_settings_whitelist_caps_and_invalid_keeps_current() {
    let current = meeting_settings_doc(&json!({}));
    // 合法 patch：字符串 trim、白名单值、布尔、local 子树
    let next = merge_meeting_settings(
        &current,
        &json!({
            "asrUrl": "  http://asr.local/v1  ",
            "asrFormat": "whisper-cpp",
            "asrLang": "zh",
            "translateLang": "en",
            "minutesNormalize": false,
            "speaker": true,
            "local": {
                "enabled": false, "engine": "sherpa", "modelType": "qwen3-asr",
                "port": 19000, "hotwords": "贾维斯", "itn": false,
            },
        }),
    );
    assert_eq!(next["asrUrl"], "http://asr.local/v1", "字符串 trim");
    assert_eq!(next["asrFormat"], "whisper-cpp");
    assert_eq!(next["asrLang"], "zh");
    assert_eq!(next["translateLang"], "en");
    assert_eq!(next["minutesNormalize"], false);
    assert_eq!(next["speaker"], true);
    assert_eq!(next["local"]["enabled"], false);
    assert_eq!(next["local"]["engine"], "sherpa");
    assert_eq!(next["local"]["modelType"], "qwen3-asr");
    assert_eq!(next["local"]["port"], 19000);
    assert_eq!(next["local"]["hotwords"], "贾维斯");
    assert_eq!(next["local"]["itn"], false);
    // 上限：asrModel 128 / hotwords 512 / 姓名等见档案测试
    let long = merge_meeting_settings(&next, &json!({
        "asrModel": "x".repeat(200),
        "local": { "hotwords": "热".repeat(600), "exe": "p".repeat(2000) },
    }));
    assert_eq!(long["asrModel"].as_str().unwrap().chars().count(), 128);
    assert_eq!(long["local"]["hotwords"].as_str().unwrap().chars().count(), 512);
    assert_eq!(long["local"]["exe"].as_str().unwrap().chars().count(), 1024);
    // 白名单非法 / 端口越界 / 类型不符 → 保持现值（不是清空）
    let keep = merge_meeting_settings(&long, &json!({
        "asrFormat": "paraformer", "asrLang": "ja", "translateLang": "fr",
        "speaker": "yes", "minutesNormalize": 1,
        "local": { "engine": "onnx", "modelType": "large", "port": 0, "enabled": "no" },
    }));
    assert_eq!(keep["asrFormat"], "whisper-cpp");
    assert_eq!(keep["asrLang"], "zh");
    assert_eq!(keep["translateLang"], "en");
    assert_eq!(keep["speaker"], true);
    assert_eq!(keep["minutesNormalize"], false);
    assert_eq!(keep["local"]["engine"], "sherpa");
    assert_eq!(keep["local"]["modelType"], "qwen3-asr");
    assert_eq!(keep["local"]["port"], 19000);
    assert_eq!(keep["local"]["enabled"], false);
    // 未知键丢弃；storageDir 不 trim（目录名尾随空格合法）
    let trimmed = merge_meeting_settings(&keep, &json!({
        "unknownKey": 1, "storageDir": "  D:\\会议  ",
    }));
    assert!(trimmed.get("unknownKey").is_none());
    assert_eq!(trimmed["storageDir"], "  D:\\会议  ");
    // 非对象入参不 panic（老实现此处 unwrap 会炸）
    let noop = merge_meeting_settings(&json!("bad"), &json!({ "asrModel": "m" }));
    assert_eq!(noop["asrModel"], "m");
}

#[test]
fn a23_profiles_normalize_dedupe_and_reject() {
    let editor = json!({ "meetingProfiles": [
        { "name": " 王建国 ", "organization": "XX局", "title": "局长", "contact": "138" },
        { "name": "王建国", "organization": "重复条目", "title": "", "contact": "" },
        { "name": "  ", "organization": "空名丢弃" },
        "非法字符串条目",
        7,
    ]});
    let profiles = profiles_json(&editor);
    let list = profiles.as_array().unwrap();
    assert_eq!(list.len(), 1, "空名/非对象/重名全部丢弃");
    assert_eq!(list[0]["name"], "王建国");
    assert_eq!(list[0]["organization"], "XX局", "首个为准");
    // 非数组 / 缺键 → 空数组
    assert_eq!(profiles_json(&json!({})).as_array().unwrap().len(), 0);
    assert_eq!(
        profiles_json(&json!({ "meetingProfiles": "x" })).as_array().unwrap().len(),
        0
    );
}

#[test]
fn a23_profiles_keep_every_valid_entry_beyond_512() {
    // 老配置库查询无 LIMIT；读取不能静默截断并在下次保存时丢失尾部档案。
    let items: Vec<Value> = (0..514).map(|i| json!({
        "name":format!("成员{i:04}"), "organization":"单位", "title":"", "contact":""
    })).collect();
    let base = profiles_json(&json!({"meetingProfiles":items}));
    assert_eq!(base.as_array().unwrap().len(), 514);
    let next = upsert_profile(&base, &sanitize_profile_fields("新增", "", "", "").unwrap());
    let normalized = profiles_json(&json!({"meetingProfiles":next}));
    assert_eq!(normalized.as_array().unwrap().len(), 515);
    assert!(normalized.as_array().unwrap().iter().any(|p| p["name"] == "成员0513"));
    assert!(normalized.as_array().unwrap().iter().any(|p| p["name"] == "新增"));
}

#[test]
fn a23_storage_mirror_empty_means_reset() {
    let mut editor = json!({"meeting":{"storageDir":"D:/legacy-root"}});
    assert_eq!(meeting_settings_doc(&editor)["storageDir"], "D:/legacy-root");
    editor["meetingStorageDir"] = json!("");
    assert_eq!(meeting_settings_doc(&editor)["storageDir"], "", "显式空镜像不能回退旧自定义目录");
}

#[test]
fn a23_profile_upsert_and_remove() {
    let base = profiles_json(&json!({ "meetingProfiles": [
        { "name": "王建国", "organization": "XX局", "title": "局长", "contact": "" },
        { "name": "李红", "organization": "YY局", "title": "处长", "contact": "" },
    ]}));
    let p = sanitize_profile_fields("李红", "ZZ局", "副局长", "139").unwrap();
    let next = upsert_profile(&base, &p);
    let list = next.as_array().unwrap();
    assert_eq!(list.len(), 2, "同名更新不增加重复条目");
    assert_eq!(list[0]["name"], "李红", "最近更新优先，与旧 profiles_list 一致");
    assert_eq!(list[0]["organization"], "ZZ局");
    let added = upsert_profile(&next, &sanitize_profile_fields("新人", "", "", "").unwrap());
    assert_eq!(added.as_array().unwrap().len(), 3);
    assert_eq!(added[0]["name"], "新人", "新建也按最近更新优先");
    // 清洗：空名拒绝、姓名 64 上限
    assert!(sanitize_profile_fields("   ", "", "", "").is_none());
    let long = sanitize_profile_fields(&"名".repeat(80), "", "", "").unwrap();
    assert_eq!(long.name.chars().count(), 64);
    // 删除：命中 true，再删同名 false
    let (rest, found) = remove_profile(&added, "李红");
    assert!(found);
    assert_eq!(rest.as_array().unwrap().len(), 2);
    let (_, missing) = remove_profile(&rest, "李红");
    assert!(!missing);
}

#[test]
fn a23_outbound_shapes_match_frontend_contract() {
    let doc = meeting_settings_doc(&json!({}));
    let v: Value = serde_json::from_str(&out_settings_result(&doc)).unwrap();
    assert_eq!(v["t"], "meetingSettingsResult");
    assert_eq!(v["settings"]["asrFormat"], "openai-audio");
    assert!(v["settings"]["local"].is_object());
    let p: Value = serde_json::from_str(&out_profiles_result(&json!([]))).unwrap();
    assert_eq!(p["t"], "meetingProfilesResult");
    assert!(p["profiles"].is_array());
}

#[test]
fn a23_storage_path_key_normalizes_separators_and_case() {
    assert_eq!(storage_path_key(Path::new("D:/会议/")), "d:\\会议");
    assert_eq!(storage_path_key(Path::new("d:\\会议")), "d:\\会议");
    assert_ne!(
        storage_path_key(Path::new("D:\\会议")),
        storage_path_key(Path::new("D:\\会议2"))
    );
}

/* ---------- A.24：会议存储根迁移（meetingStorageMigrate） ---------- */

/// 在一棵存储根下真实落一个会议（三级树 + meeting.json + 附件），返回会话目录
fn plant_session(root: &Path, project: &str, date: &str, id: &str, body: &str) -> PathBuf {
    let s = MeetingSession::new(
        id.to_string(),
        project.to_string(),
        format!("议题-{id}"),
        vec!["张三".into()],
        1_760_000_000,
    );
    let dir = session_dir(root, project, date, id);
    std::fs::create_dir_all(&dir).unwrap();
    atomic_write(&dir.join("meeting.json"), s.to_json().to_string().as_bytes()).unwrap();
    std::fs::write(dir.join("notes.md"), body.as_bytes()).unwrap();
    std::fs::create_dir_all(dir.join("audio")).unwrap();
    std::fs::write(dir.join("audio").join("chunk-001.wav"), body.as_bytes()).unwrap();
    dir
}

fn tmp_root(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "crabpad-mig-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::remove_dir_all(&d).ok();
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// 主干：旧根下全部会议搬到新根，文件逐字节一致、旧根清空、meetingId 不变
#[test]
fn a24_migrate_moves_all_sessions_and_clears_source() {
    let base = tmp_root("move");
    let old = base.join("old-meetings");
    let new = base.join("new-meetings");
    plant_session(&old, "甲项目", "20261001", "20261001-090000", "旧稿A");
    plant_session(&old, "甲项目", "20261002", "20261002-100000", "旧稿B");
    plant_session(&old, "默认会议", "20261003", "20261003-110000", "旧稿C");

    let report = summarize_migration(&migrate_meeting_sources(&[old.clone()], &new));

    assert_eq!(report.sessions_moved, 3, "三个会议都应搬过去");
    assert_eq!(report.sessions_skipped, 0);
    assert!(report.errors.is_empty(), "不应有错误: {:?}", report.errors);

    // 新根：三级树与内容完整
    let moved = find_sessions(&new, false);
    assert_eq!(moved.len(), 3, "新根应有三个会话");
    let (dir, sess) = find_session_by_id(&new, "20261001-090000").expect("meetingId 必须保留");
    assert_eq!(sess.project, "甲项目");
    assert_eq!(
        std::fs::read_to_string(dir.join("notes.md")).unwrap(),
        "旧稿A",
        "笔记内容必须逐字搬过去"
    );
    assert!(
        dir.join("audio").join("chunk-001.wav").is_file(),
        "音频切片这类子目录文件也必须搬"
    );

    // 旧根：会议目录已清空（用户语义：旧路径的会议都迁走）
    assert_eq!(
        find_sessions(&old, false).len(),
        0,
        "旧根不应再残留会议"
    );

    std::fs::remove_dir_all(&base).ok();
}

/// 新根已有同一会议（meetingId 相同且内容一致）→ 视为已迁移，不重复搬、不报错
#[test]
fn a24_migrate_skips_identical_duplicate_instead_of_colliding() {
    let base = tmp_root("dup");
    let old = base.join("old");
    let new = base.join("new");
    plant_session(&old, "甲项目", "20261001", "20261001-090000", "同一份");
    plant_session(&new, "甲项目", "20261001", "20261001-090000", "同一份");

    let report = summarize_migration(&migrate_meeting_sources(&[old.clone()], &new));

    assert_eq!(report.sessions_skipped, 1, "内容一致的重复会议应跳过");
    assert_eq!(report.sessions_moved, 0);
    assert!(report.errors.is_empty(), "重复但一致不算错误: {:?}", report.errors);
    assert_eq!(find_sessions(&new, false).len(), 1, "不应产生重复目录");
    assert_eq!(find_sessions(&old, false).len(), 0, "源侧副本仍应清理");

    std::fs::remove_dir_all(&base).ok();
}

/// 新根已有同一 meetingId 但内容不同 → 拒绝，不能静默覆盖用户数据
#[test]
fn a24_migrate_refuses_conflicting_same_id() {
    let base = tmp_root("conflict");
    let old = base.join("old");
    let new = base.join("new");
    plant_session(&old, "甲项目", "20261001", "20261001-090000", "源版本");
    plant_session(&new, "甲项目", "20261001", "20261001-090000", "目标版本不同");

    let report = summarize_migration(&migrate_meeting_sources(&[old.clone()], &new));

    assert_eq!(report.sessions_moved, 0);
    assert!(
        report.errors.iter().any(|e| e.contains("冲突")),
        "同 id 不同内容必须报冲突: {:?}",
        report.errors
    );
    assert_eq!(
        std::fs::read_to_string(
            session_dir(&new, "甲项目", "20261001", "20261001-090000").join("notes.md")
        )
        .unwrap(),
        "目标版本不同",
        "冲突时绝不能覆盖目标已有数据"
    );

    std::fs::remove_dir_all(&base).ok();
}

/// 源与目标相同/嵌套 → 拒绝（否则会自搬自己把数据搅碎）
#[test]
fn a24_migrate_refuses_overlapping_roots() {
    let base = tmp_root("overlap");
    let root = base.join("meetings");
    plant_session(&root, "甲项目", "20261001", "20261001-090000", "x");

    let same = summarize_migration(&migrate_meeting_sources(&[root.clone()], &root));
    assert!(
        same.errors.iter().any(|e| e.contains("嵌套") || e.contains("相同")),
        "同根必须拒绝: {:?}",
        same.errors
    );

    let nested = summarize_migration(&migrate_meeting_sources(&[root.clone()], &root.join("sub")));
    assert!(
        nested.errors.iter().any(|e| e.contains("嵌套") || e.contains("相同")),
        "目标在源内必须拒绝: {:?}",
        nested.errors
    );
    assert_eq!(find_sessions(&root, false).len(), 1, "拒绝后源数据原封不动");

    std::fs::remove_dir_all(&base).ok();
}

/// 源根不存在 = 无事可做，不报错（首次设置存储路径的常见情形）
#[test]
fn a24_migrate_missing_source_is_not_an_error() {
    let base = tmp_root("missing");
    let ghost = base.join("never-existed");
    let new = base.join("new");

    let report = summarize_migration(&migrate_meeting_sources(&[ghost.clone()], &new));

    assert!(report.errors.is_empty(), "源不存在不算错: {:?}", report.errors);
    assert_eq!(report.sessions_moved, 0);

    std::fs::remove_dir_all(&base).ok();
}

/// 无效会议目录（缺 meeting.json）→ 报错且源数据不被破坏
#[test]
fn a24_migrate_reports_invalid_session_without_destroying_source() {
    let base = tmp_root("invalid");
    let old = base.join("old");
    let new = base.join("new");
    let broken = old.join("甲项目").join("20261001").join("20261001-090000");
    std::fs::create_dir_all(&broken).unwrap();
    std::fs::write(broken.join("notes.md"), "没有 meeting.json").unwrap();

    let report = summarize_migration(&migrate_meeting_sources(&[old.clone()], &new));

    assert!(
        report.errors.iter().any(|e| e.contains("meeting.json")),
        "缺 meeting.json 应明确报错: {:?}",
        report.errors
    );
    assert!(
        broken.join("notes.md").is_file(),
        "报错时源文件必须仍在（不能搬一半丢数据）"
    );

    std::fs::remove_dir_all(&base).ok();
}

/// 多源根 + 去重 + 空源目录：历史根里的会议都并到当前根
#[test]
fn a24_migrate_multiple_sources_dedupes_and_tolerates_empty() {
    let base = tmp_root("multi");
    let a = base.join("a");
    let b = base.join("b");
    let empty = base.join("empty");
    let new = base.join("new");
    plant_session(&a, "甲", "20261001", "20261001-090000", "A1");
    plant_session(&b, "乙", "20261005", "20261005-090000", "B1");
    std::fs::create_dir_all(&empty).unwrap();

    // 重复传入 a 两次：同根只处理一次
    let report = summarize_migration(&migrate_meeting_sources(&[a.clone(), a.clone(), b.clone(), empty.clone()], &new));

    assert_eq!(report.sessions_moved, 2, "两个源各一个会议");
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert_eq!(find_sessions(&new, false).len(), 2);
    assert_eq!(find_sessions(&a, false).len(), 0);
    assert_eq!(find_sessions(&b, false).len(), 0);

    std::fs::remove_dir_all(&base).ok();
}

/// 存储路径键：用于判定「旧根 == 新根」时大小写/分隔符不敏感
#[test]
fn a24_storage_path_key_used_for_root_identity() {
    assert_eq!(
        storage_path_key(Path::new("D:\\Meetings\\")),
        storage_path_key(Path::new("d:/meetings")),
        "同一目录的不同写法必须归一（否则会把根自己搬给自己）"
    );
}

/// 提交阶段中途失败 → 已搬的会议全部回滚，源侧一个不丢（数据安全底线）
#[test]
fn a24_migrate_rolls_back_committed_sessions_on_late_failure() {
    let base = tmp_root("rollback");
    let old = base.join("old");
    let new = base.join("new");
    plant_session(&old, "甲", "20261001", "20261001-090000", "A1");
    plant_session(&old, "甲", "20261002", "20261002-090000", "A2");
    // 事先把 A2 的目标父目录占成**文件**：校验阶段（只看会话目录本身）放行，
    // 提交阶段在 A2 落位时失败 → 触发回滚
    std::fs::create_dir_all(new.join("甲")).unwrap();
    std::fs::write(new.join("甲").join("20261002"), b"blocker").unwrap();

    let rep = migrate_one_source(&old, &new);

    assert!(!rep.errors.is_empty(), "必须有失败报告");
    assert_eq!(rep.sessions_moved, 0, "失败时不报成功");
    // 源侧两个会议都还在、内容原样
    assert_eq!(find_sessions(&old, false).len(), 2, "源会议一个都不能少");
    assert_eq!(
        std::fs::read_to_string(
            session_dir(&old, "甲", "20261001", "20261001-090000").join("notes.md")
        )
        .unwrap(),
        "A1"
    );
    assert_eq!(
        std::fs::read_to_string(
            session_dir(&old, "甲", "20261002", "20261002-090000").join("notes.md")
        )
        .unwrap(),
        "A2"
    );
    // 目标侧不得留下半截会议
    assert_eq!(find_sessions(&new, false).len(), 0, "回滚后目标不应残留会议");

    std::fs::remove_dir_all(&base).ok();
}

/// 会话目录里含符号链接/重解析点 → 拒绝整个源（防遍历环与越界写出）
#[test]
fn a24_migrate_rejects_symlinks_inside_session() {
    let base = tmp_root("symlink");
    let old = base.join("old");
    let new = base.join("new");
    let dir = plant_session(&old, "甲", "20261001", "20261001-090000", "S");
    let outside = base.join("outside.txt");
    std::fs::write(&outside, b"secret").unwrap();
    let link = dir.join("escape.txt");
    #[cfg(windows)]
    let linked = std::os::windows::fs::symlink_file(&outside, &link).is_ok();
    #[cfg(unix)]
    let linked = std::os::unix::fs::symlink(&outside, &link).is_ok();
    if !linked {
        // 无建链权限（未开开发者模式）时该路径无法构造，明确跳过而非假通过
        eprintln!("SKIP: 当前环境无法创建符号链接，本用例未执行");
        std::fs::remove_dir_all(&base).ok();
        return;
    }

    let rep = migrate_one_source(&old, &new);

    assert!(
        rep.errors.iter().any(|e| e.contains("符号链接")),
        "符号链接必须被拒绝: {:?}",
        rep.errors
    );
    assert_eq!(find_sessions(&old, false).len(), 1, "源会议原样保留");
    assert_eq!(find_sessions(&new, false).len(), 0, "不得搬到目标");

    std::fs::remove_dir_all(&base).ok();
}

/// 回包 `sources` 每个字段的 JSON 类型必须与前端协议镜像一致
/// （`ui/src/bridge/protocol/meeting.ts` 的 `meetingStorageMigrateResult` 校验器
/// 要求 `copied`/`verified`/`deleted` 是 **boolean**、`error` 是 null 或 string）。
/// 出数字/缺键会让前端**整包丢弃** → UI 永远停在「迁移中」，历史根也不会刷新。
#[test]
fn a24_migrate_result_sources_types_match_frontend_contract() {
    let base = tmp_root("wiretypes");
    let old = base.join("old");
    let new = base.join("new");
    plant_session(&old, "甲", "20261001", "20261001-090000", "W");

    let outcomes = migrate_meeting_sources(&[old.clone()], &new);
    let pairs: Vec<(String, MigrationReport)> = outcomes
        .iter()
        .map(|o| (o.source.clone(), o.report.clone()))
        .collect();
    let total = summarize_migration(&outcomes);
    let value = total.to_sources_json(&pairs);
    let src = &value[0];
    for key in ["copied", "verified", "deleted"] {
        assert!(
            src.get(key).map(serde_json::Value::is_boolean).unwrap_or(false),
            "{key} 必须是 boolean（前端校验器硬要求），实际 = {}",
            src.get(key).cloned().unwrap_or(serde_json::Value::Null)
        );
    }
    assert_eq!(src["source"], old.to_string_lossy().as_ref());
    assert!(src["error"].is_null(), "成功源 error 必须是 null");
    assert_eq!(src["copied"], true, "源里确有会议被搬走 → copied=true");
    assert_eq!(src["verified"], true);
    assert_eq!(src["deleted"], true);

    // 失败源：三个布尔位仍须是布尔（不得因失败改成数字或字符串）
    let dst_blocked = base.join("blocked");
    let src2 = base.join("src2");
    plant_session(&src2, "乙", "20261002", "20261002-090000", "X");
    std::fs::create_dir_all(&dst_blocked).unwrap();
    std::fs::write(dst_blocked.join("乙"), b"blocker").unwrap();
    let outcomes2 = migrate_meeting_sources(&[src2.clone()], &dst_blocked);
    let pairs2: Vec<(String, MigrationReport)> = outcomes2
        .iter()
        .map(|o| (o.source.clone(), o.report.clone()))
        .collect();
    let total2 = summarize_migration(&outcomes2);
    let value2 = total2.to_sources_json(&pairs2);
    let src_ok = &value2[0];
    for key in ["copied", "verified", "deleted"] {
        assert!(
            src_ok.get(key).map(serde_json::Value::is_boolean).unwrap_or(false),
            "失败源的 {key} 也必须是 boolean"
        );
    }
    assert_eq!(src_ok["copied"], false, "失败源没搬成 → copied=false");
    assert_eq!(src_ok["verified"], false);
    assert_eq!(src_ok["deleted"], false);
    assert!(
        src_ok["error"].is_string(),
        "失败源 error 必须是字符串（前端只接受 null|string）"
    );

    // 源不存在：老语义 = copied=false / verified=true / deleted=true（无事可做但不算失败）
    let ghost = base.join("ghost");
    let outcomes3 = migrate_meeting_sources(&[ghost.clone()], &base.join("new3"));
    let pairs3: Vec<(String, MigrationReport)> = outcomes3
        .iter()
        .map(|o| (o.source.clone(), o.report.clone()))
        .collect();
    let total3 = summarize_migration(&outcomes3);
    let value3 = total3.to_sources_json(&pairs3);
    assert_eq!(value3[0]["copied"], false);
    assert_eq!(value3[0]["verified"], true);
    assert_eq!(value3[0]["deleted"], true);

    std::fs::remove_dir_all(&base).ok();
}

/// 源根里与会话无关的文件/目录：不搬、不删（迁移只搬会议）
#[test]
fn a24_migrate_leaves_non_session_entries_alone() {
    let base = tmp_root("nonsession");
    let old = base.join("old");
    let new = base.join("new");
    plant_session(&old, "甲", "20261001", "20261001-090000", "M");
    std::fs::write(old.join("README.txt"), "根级杂项".as_bytes()).unwrap();
    std::fs::create_dir_all(old.join("其它")).unwrap();
    std::fs::write(old.join("其它").join("x.bin"), "非会议目录".as_bytes()).unwrap();

    let rep = migrate_one_source(&old, &new);

    assert_eq!(rep.sessions_moved, 1);
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    assert!(old.join("README.txt").is_file(), "根级非会议文件必须保留");
    assert!(
        old.join("其它").join("x.bin").is_file(),
        "非会议目录必须保留（它不是会议树的一部分）"
    );
    assert_eq!(find_sessions(&new, false).len(), 1);

    std::fs::remove_dir_all(&base).ok();
}

/// P1 数据安全：跨卷复制中途失败 → 目标侧**不得留半截会议目录**，且重试能成功。
/// 若不清理残片，下一轮校验阶段会把残目录判成「meetingId 内容冲突」，
/// 该会议就永久迁不过去（只能手工删目标目录）。
#[test]
fn a24_migrate_cleans_partial_copy_and_retry_succeeds() {
    let base = tmp_root("partial");
    let old = base.join("old");
    let new = base.join("new");
    let src_dir = plant_session(&old, "甲", "20261001", "20261001-090000", "P1");
    let dst_dir = session_dir(&new, "甲", "20261001", "20261001-090000");

    // 强制跨卷分支，并让第一个会话在复制到第 1 个文件之后失败
    seam::arm(1);
    let rep = migrate_one_source(&old, &new);
    seam::reset();

    assert!(!rep.errors.is_empty(), "注入失败必须如实报错：{:?}", rep.errors);
    assert_eq!(rep.sessions_moved, 0, "失败时不得报成功");
    // 源侧一个文件都不能少
    assert_eq!(find_sessions(&old, false).len(), 1, "源会议必须原样保留");
    assert_eq!(
        std::fs::read_to_string(src_dir.join("notes.md")).unwrap(),
        "P1"
    );
    // 目标侧不得残留半截会议目录（否则下一轮会被判成内容冲突而永久卡死）
    assert!(
        !dst_dir.exists(),
        "跨卷复制失败后必须清掉半截目标目录: {}",
        dst_dir.to_string_lossy()
    );
    assert_eq!(find_sessions(&new, false).len(), 0);

    // 重试（不再注入失败）：必须能真的迁过去
    let rep2 = migrate_one_source(&old, &new);
    assert!(rep2.errors.is_empty(), "重试不得再报错：{:?}", rep2.errors);
    assert_eq!(rep2.sessions_moved, 1, "重试必须成功搬走");
    assert_eq!(
        std::fs::read_to_string(dst_dir.join("notes.md")).unwrap(),
        "P1"
    );
    assert_eq!(find_sessions(&old, false).len(), 0, "重试成功后源应清空");

    std::fs::remove_dir_all(&base).ok();
}

/// 跨卷分支的正常路径（不注入失败）：内容逐字节到达、源清空、报告一致
#[test]
fn a24_migrate_cross_volume_copy_path_moves_content() {
    let base = tmp_root("xvol");
    let old = base.join("old");
    let new = base.join("new");
    plant_session(&old, "乙", "20261005", "20261005-080000", "跨卷正文");
    plant_session(&old, "乙", "20261006", "20261006-090000", "跨卷正文二");

    seam::arm(usize::MAX); // 强制跨卷分支但不注入失败
    let rep = migrate_one_source(&old, &new);
    seam::reset();

    assert!(rep.errors.is_empty(), "{:?}", rep.errors);
    assert_eq!(rep.sessions_moved, 2);
    assert_eq!(
        std::fs::read_to_string(
            session_dir(&new, "乙", "20261005", "20261005-080000").join("notes.md")
        )
        .unwrap(),
        "跨卷正文"
    );
    assert_eq!(
        std::fs::read_to_string(
            session_dir(&new, "乙", "20261006", "20261006-090000")
                .join("audio")
                .join("chunk-001.wav")
        )
        .unwrap(),
        "跨卷正文二"
    );
    assert_eq!(find_sessions(&old, false).len(), 0, "跨卷成功后源应清空");

    std::fs::remove_dir_all(&base).ok();
}

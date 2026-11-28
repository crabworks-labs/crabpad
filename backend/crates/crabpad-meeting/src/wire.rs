use serde_json::{json, Value};

/* ---------- 出站线形（与老 `bridge.rs` 逐字对齐） ---------- */

/// meetingCreateResult：成功带 meetingId/dir/phase；失败 ok:false + error
pub fn out_create_result(
    meeting_id: Option<&str>,
    dir: Option<&str>,
    phase: Option<&str>,
    error: Option<&str>,
) -> String {
    match error {
        Some(e) => json!({ "t": "meetingCreateResult", "ok": false, "error": e }),
        None => json!({
            "t": "meetingCreateResult", "ok": true,
            "meetingId": meeting_id, "dir": dir, "phase": phase,
        }),
    }
    .to_string()
}

/// meetingActionResult（pause/resume/stop/cancel/notes/recordOn/Off/rename/modeOn/Off
/// 共用）：state/seconds 随包携带（前端据此对账本地计时）
pub fn out_action_result(action: &str, state: &str, seconds: i64, error: Option<&str>) -> String {
    match error {
        Some(e) => json!({
            "t": "meetingActionResult", "action": action, "ok": false,
            "state": state, "seconds": seconds, "error": e,
        }),
        None => json!({
            "t": "meetingActionResult", "action": action, "ok": true,
            "state": state, "seconds": seconds,
        }),
    }
    .to_string()
}

/// meetingStatusResult（事件丢失兜底轮询的对账源）
#[allow(clippy::too_many_arguments)]
pub fn out_status_result(
    state: &str,
    seconds: i64,
    chunks_done: u32,
    chunks_total: u32,
    last_transcript: Option<&str>,
    transcripts: &Value,
    participants: &Value,
    created_at: i64,
    recordings: &Value,
    local_engine: &Value,
    llm_ready: bool,
) -> String {
    json!({
        "t": "meetingStatusResult", "state": state, "seconds": seconds,
        "chunksDone": chunks_done, "chunksTotal": chunks_total,
        "lastTranscript": last_transcript,
        "transcripts": transcripts,
        "participants": participants, "createdAt": created_at, "recordings": recordings,
        "localEngine": local_engine,
        "llmConfigured": llm_ready,
    })
    .to_string()
}

pub fn out_list_result(sessions: &Value) -> String {
    json!({ "t": "meetingListResult", "sessions": sessions }).to_string()
}

/// 打开会话结果：成功带会话快照（转写/笔记/纪要全文一次下发）；失败 error。
/// `minutes` 缺纪要时序列化为 `null`（与老宿主同形；前端协议已放宽 null 合法）
#[allow(clippy::too_many_arguments)]
pub fn out_open_result(
    meeting_id: &str,
    dir: &str,
    phase: &str,
    seconds: i64,
    notes: &str,
    minutes: Option<&str>,
    transcripts: &Value,
    participants: &Value,
    created_at: i64,
    recordings: &Value,
    error: Option<&str>,
) -> String {
    match error {
        Some(e) => json!({ "t": "meetingOpenResult", "ok": false, "error": e }),
        None => json!({
            "t": "meetingOpenResult", "ok": true,
            "meetingId": meeting_id, "dir": dir, "phase": phase, "seconds": seconds,
            "notes": notes, "minutes": minutes, "transcripts": transcripts,
            "participants": participants, "createdAt": created_at, "recordings": recordings,
        }),
    }
    .to_string()
}

/// 宿主事件推送（单向）：seq 会话内单调递增防乱序
pub fn out_event(seq: u64, kind: &str, payload: Value) -> String {
    json!({ "t": "meetingEvent", "seq": seq, "kind": kind, "payload": payload }).to_string()
}

/// 本构建的本地转写引擎状态（无音频/ASR 栈 → 恒未就绪，如实上报）
pub fn local_engine_status() -> Value {
    json!({ "bundled": false, "running": false })
}

/// 出站：meetingSettingsResult（Get 回包与 Set 广播同形状；老
/// `outbound_meeting_settings_result` 逐字镜像）
pub fn out_settings_result(settings: &Value) -> String {
    json!({ "t": "meetingSettingsResult", "settings": settings }).to_string()
}

/// 出站：meetingProfilesResult（profiles = `[{name,organization,title,contact}]`）
pub fn out_profiles_result(profiles: &Value) -> String {
    json!({ "t": "meetingProfilesResult", "profiles": profiles }).to_string()
}

/// 完整录音合并回包（meetingId 恒在；`ok:false` 时带 `error`）
pub fn out_audio_merge_result(meeting_id: &str, error: Option<&str>) -> String {
    match error {
        Some(e) => json!({
            "t": "meetingAudioMergeResult", "meetingId": meeting_id, "ok": false, "error": e,
        })
        .to_string(),
        None => json!({
            "t": "meetingAudioMergeResult", "meetingId": meeting_id, "ok": true,
        })
        .to_string(),
    }
}

/// 纪要生成回包（老 `outbound_meeting_summary_result`；失败时 markdown/path 省略）
pub fn out_summary_result(
    meeting_id: &str,
    markdown: Option<&str>,
    path: Option<&str>,
    error: Option<&str>,
) -> String {
    let mut v = json!({ "t": "meetingSummaryResult", "meetingId": meeting_id, "ok": error.is_none() });
    let obj = v.as_object_mut().expect("object");
    if let Some(m) = markdown {
        obj.insert("markdown".into(), json!(m));
    }
    if let Some(p) = path {
        obj.insert("path".into(), json!(p));
    }
    if let Some(e) = error {
        obj.insert("error".into(), json!(e));
    }
    v.to_string()
}

/// 存储迁移回包（老 `outbound_meeting_storage_migrate_result` 同形）
pub fn out_storage_migrate_result(ok: bool, retryable: bool, sources: &Value) -> String {
    storage_migrate_result(ok, retryable, sources).to_string()
}

pub fn storage_migrate_result(ok: bool, retryable: bool, sources: &Value) -> Value {
    json!({
        "t": "meetingStorageMigrateResult", "ok": ok, "retryable": retryable, "sources": sources,
    })
}

/// 检索回包（老 `outbound_meeting_search_result` 同形；`degraded` 表示宿主检索不可用/
/// 已降级，`error` 携带降级原因或失败信息）
pub fn out_search_result(
    query: &str,
    mode: &str,
    items: &Value,
    degraded: bool,
    error: Option<&str>,
) -> String {
    let mut v = json!({
        "t": "meetingSearchResult", "query": query, "mode": mode,
        "items": items, "degraded": degraded,
    });
    if let Some(e) = error {
        v.as_object_mut().expect("object").insert("error".into(), json!(e));
    }
    v.to_string()
}

//! 后台增量在 UI 线程合入权威会话，保留会话、采集和回放代次围栏。
use super::*;

pub(in crate::appshell) fn apply_meeting_llm(app: &mut AppShell, msg: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(msg).ok()?;
    let kind = v.get("kind")?.as_str()?;
    if kind == "summary" { MEETING_SUMMARY_BUSY.store(false, std::sync::atomic::Ordering::Release); }
    let meeting_id = v.get("meetingId")?.as_str()?;
    if app.meeting.as_ref().map(|s| s.id.as_str()) != Some(meeting_id) {
        return Some(if kind == "summary" {
            crate::meeting::out_summary_result(meeting_id, None, None, Some("打开的会议已变化"))
        } else { app.meeting_action("translateSeg", false, Some("打开的会议已变化")) });
    }
    let error = v.get("error").and_then(serde_json::Value::as_str);
    if let Some(e) = error {
        return Some(if kind == "summary" { crate::meeting::out_summary_result(meeting_id, None, None, Some(e)) }
            else { app.meeting_action("translateSeg", false, Some(e)) });
    }
    if kind == "summary" {
        let markdown = v.get("markdown")?.as_str()?;
        let Some(dir) = app.meeting_dir.clone() else {
            return Some(crate::meeting::out_summary_result(meeting_id, None, None, Some("无进行中的会议")));
        };
        if let Err(e) = crate::meeting::save_minutes(&dir, markdown) {
            return Some(crate::meeting::out_summary_result(meeting_id, None, None, Some(&e)));
        }
        let path = dir.join("minutes.md").to_string_lossy().into_owned();
        return Some(crate::meeting::out_summary_result(meeting_id, Some(markdown), Some(&path), None));
    }
    let seq = v.get("seq")?.as_u64()? as u32;
    let expected = v.get("sourceText")?.as_str()?;
    let translated = v.get("translation")?.as_str()?.to_string();
    let updated = app.meeting.as_ref().and_then(|s| {
        let mut next = s.clone();
        let p = next.transcripts.iter_mut().find(|p| p.seq == seq)?;
        if p.text != expected { return None; }
        p.translation = Some(translated);
        Some(next)
    });
    let Some(updated) = updated else { return Some(app.meeting_action("translateSeg", false, Some("原文已修改，本次译文已丢弃"))); };
    if let Err(e) = app.meeting_save_with(&updated) { return Some(app.meeting_action("translateSeg", false, Some(&e))); }
    app.meeting = Some(updated);
    let event = app.meeting_event("transcript", app.meeting.as_ref()?.transcripts.iter().find(|p| p.seq == seq)?.to_json());
    if let Some(chrome) = app.chrome.as_mut() { chrome.push_host(&event); }
    Some(app.meeting_action("translateSeg", true, None))
}

fn is_current_capture(app: &AppShell, v: &serde_json::Value) -> bool {
    match v.get("captureId").and_then(serde_json::Value::as_u64) {
        None => true, Some(id) => id == app.capture_generation,
    }
}

pub(in crate::appshell) fn is_asr_internal(msg: &str) -> bool {
    msg.contains("\"t\":\"meetingTranscriptionState\"")
        || msg.contains("\"t\":\"meetingTranscriptSeg\"")
        || msg.contains("\"t\":\"meetingChunkWritten\"")
        || msg.contains("\"t\":\"meetingCaptureDeviceLost\"")
        || msg.contains("\"t\":\"meetingPlaybackFinished\"")
        || msg.contains("\"t\":\"meetingPlaybackPosition\"")
        || msg.contains("\"t\":\"meetingCaptureEnded\"")
        || msg.contains("\"t\":\"meetingCaptureStarted\"")
        || msg.contains("\"t\":\"meetingAudioLevel\"")
}

/// 租约指向提交时的目录，而非当前 UI。旧任务不得释放新租约，后台会话不推进 UI 事件序号。
fn apply_transcription(app: &mut AppShell, v: &serde_json::Value) -> Option<String> {
    use crate::meeting::{apply_asr_delta, load_session, save_session_atomic};
    let id = v["meetingId"].as_str()?;
    let job = v["jobId"].as_str()?;
    let owner = if job == "live" { None } else {
        let controller = crate::meeting::asr::controller()?;
        Some((controller, controller.job_dir(id, job)?))
    };
    let current = app.meeting.as_ref().is_some_and(|s| s.id == id)
        && owner.as_ref().is_none_or(|(_, dir)| app.meeting_dir.as_ref() == Some(dir));
    let event = if current {
        app.meeting.as_mut().and_then(|s| {
            let delta = apply_asr_delta(s, v)?;
            if delta.changed {
                if let Some(dir) = app.meeting_dir.as_deref() {
                    if let Err(e) = save_session_atomic(dir, s) { eprintln!("会议转写落盘失败（保留内存态）: {e}"); }
                }
            }
            Some(delta)
        })
    } else {
        if let Some((_, dir)) = &owner {
            let saved = load_session(dir).and_then(|mut s| {
                if s.id != id { return Err("作业目录的会议标识已变化".into()); }
                if apply_asr_delta(&mut s, v).is_some_and(|delta| delta.changed) { save_session_atomic(dir, &s)?; }
                Ok(())
            });
            if let Err(e) = saved { eprintln!("后台会议 {id} 转写落盘失败: {e}"); }
        }
        None
    };
    if let Some((controller, _)) = owner {
        if v["t"] == crate::meeting::asr::MSG_STATE && v["stage"].as_str().is_some_and(crate::meeting::asr::AsrJobMeta::is_terminal_stage) {
            controller.finish_job(id, job);
        }
    }
    event.map(|delta| app.meeting_event(delta.kind, delta.payload))
}

pub(in crate::appshell) fn apply_meeting_asr(app: &mut AppShell, msg: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(msg).ok()?;
    let t = v["t"].as_str()?;
    if matches!(t, crate::meeting::asr::MSG_STATE | crate::meeting::asr::MSG_SEG) {
        return apply_transcription(app, &v);
    }
    if app.meeting.as_ref().map(|s| s.id.as_str()) != v["meetingId"].as_str() || v["meetingId"].as_str().is_none() { return None; }
    if t == crate::meeting::asr::MSG_CHUNK {
        let chunk_seq = v.get("seq").and_then(serde_json::Value::as_u64)? as u32;
        if let Some(s) = app.meeting.as_mut() {
            s.chunk_seq = s.chunk_seq.max(chunk_seq);
            s.chunks_total = s.chunks_total.max(chunk_seq);
        }
        if let Err(e) = app.meeting_save() {
            if std::env::var("CRABPAD_DIAG_BRIDGE").is_ok() { println!("diag-asr: 会话落盘失败（保留内存态）: {e}"); }
        }
        None
    } else if t == crate::meeting::asr::MSG_CAPTURE_ENDED {
        if !is_current_capture(app, &v) { return None; }
        app.recording = None;
        app.meeting_seq += 1;
        let seq = app.meeting_seq;
        Some(crate::meeting::out_event(seq, "captureEnded", serde_json::json!({})))
    } else if t == crate::meeting::asr::MSG_CAPTURE_STARTED {
        if !is_current_capture(app, &v) { return None; }
        app.meeting_seq += 1;
        let seq = app.meeting_seq;
        Some(crate::meeting::out_event(seq, "captureStarted", serde_json::json!({})))
    } else if t == crate::meeting::asr::MSG_AUDIO_LEVEL {
        if !is_current_capture(app, &v) { return None; }
        app.meeting_seq += 1;
        let seq = app.meeting_seq;
        Some(crate::meeting::out_event(seq, "audioLevel", serde_json::json!({
            "level": v.get("level").and_then(serde_json::Value::as_f64).unwrap_or(0.0),
            "samples": v.get("samples").and_then(serde_json::Value::as_u64).unwrap_or(0),
        })))
    } else if t == crate::meeting::asr::MSG_DEVICE_LOST {
        if !is_current_capture(app, &v) { return None; }
        app.recording = None;
        let err = v.get("error").and_then(serde_json::Value::as_str).unwrap_or("录音设备不可用").to_string();
        app.meeting_seq += 1;
        let seq = app.meeting_seq;
        Some(crate::meeting::out_event(seq, "error", serde_json::json!({ "error": err })))
    } else if t == crate::meeting::asr::MSG_PLAYBACK_FINISHED {
        let id = v.get("playbackId").and_then(serde_json::Value::as_u64).unwrap_or(0);
        if app.playback.as_ref().map(|p| p.id) != Some(id) { return None; }
        app.playback = None;
        app.meeting_seq += 1;
        let seq = app.meeting_seq;
        let name = v.get("name").and_then(serde_json::Value::as_str).unwrap_or("");
        let error = v.get("error").and_then(serde_json::Value::as_str);
        Some(crate::meeting::out_event(seq, "playbackFinished", serde_json::json!({ "name": name, "playbackId": id, "error": error })))
    } else if t == crate::meeting::asr::MSG_PLAYBACK_POSITION {
        let id = v.get("playbackId").and_then(serde_json::Value::as_u64).unwrap_or(0);
        let Some(p) = app.playback.as_ref().filter(|p| p.id == id) else { return None };
        let position = p.meeting_start_sample + v.get("positionSample").and_then(serde_json::Value::as_u64).unwrap_or(0);
        let total = v.get("totalSamples").and_then(serde_json::Value::as_u64).unwrap_or(0);
        app.meeting_seq += 1;
        let seq = app.meeting_seq;
        Some(crate::meeting::out_event(seq, "playbackPosition", serde_json::json!({ "playbackId": id, "positionSample": position, "totalSamples": total })))
    } else { None }
}

pub(in crate::appshell) fn apply_storage_migrate(app: &mut AppShell, msg: &str) -> Option<String> {
    let mut v: serde_json::Value = serde_json::from_str(msg).ok()?;
    if v["t"].as_str() != Some("meetingStorageMigrateResult") { return None; }
    let destination = v.as_object_mut()?.remove("_migrationTarget").and_then(|p| p.as_str().map(PathBuf::from));
    let key = |p: &str| crate::meeting::storage_path_key(Path::new(p));
    let mut history: Vec<String> = app.store.editor()["meetingStorageHistory"].as_array()
        .map(|arr| arr.iter().filter_map(|s| s.as_str().map(str::to_string)).filter(|s| !s.trim().is_empty()).collect())
        .unwrap_or_default();
    let target_key = AppShell::meeting_root_for(&app.store, &app.store.editor()).map(|p| crate::meeting::storage_path_key(&p)).unwrap_or_default();
    if !target_key.is_empty() { history.retain(|h| key(h) != target_key); }
    let sources = v["sources"].as_array().cloned().unwrap_or_default();
    // 并集语义：只摘掉本轮确实清空的源，未出现在本轮结果里的旧源仍保留。
    for s in &sources {
        let Some(src) = s["source"].as_str() else { continue; };
        let k = key(src);
        if let (Some(target), Some(dir), Some(open)) = (destination.as_deref(), app.meeting_dir.as_deref(), app.meeting.as_ref()) {
            // 只跟随当前项目/日期/实际目录名（可能已改名），不按全根搜索时间戳 id。
            if let Some(root) = dir.ancestors().nth(3).filter(|p| crate::meeting::storage_path_key(p) == k) {
                if !dir.exists() {
                    if let Ok(relative) = dir.strip_prefix(root) {
                        let moved = target.join(relative);
                        if crate::meeting::load_session(&moved).is_ok_and(|m| m.id == open.id && m.created_at == open.created_at) {
                            app.meeting_dir = Some(moved);
                        }
                    }
                }
            }
        }
        if k.is_empty() || k == target_key { continue; }
        let clean = s["error"].is_null() && s["deleted"] == serde_json::Value::Bool(true);
        if clean { history.retain(|h| key(h) != k); }
        else if !history.iter().any(|h| key(h) == k) { history.push(src.to_string()); }
    }
    let mut editor = app.store.editor();
    if !editor.is_object() { editor = serde_json::json!({}); }
    editor["meetingStorageHistory"] = serde_json::json!(history);
    app.store.set_editor(&editor);
    let _ = app.store.persist_checked();
    Some(v.to_string())
}

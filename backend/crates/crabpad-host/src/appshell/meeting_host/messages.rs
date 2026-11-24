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

pub(in crate::appshell) fn apply_meeting_asr(app: &mut AppShell, msg: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(msg).ok()?;
    let meeting_id = v.get("meetingId").and_then(serde_json::Value::as_str)?.to_string();
    let kind = v.get("kind").and_then(serde_json::Value::as_str).unwrap_or("import").to_string();
    if app.meeting.as_ref().map(|s| s.id.as_str()) != Some(meeting_id.as_str()) { return None; }
    let t = v.get("t").and_then(serde_json::Value::as_str)?.to_string();
    let stage = v.get("stage").and_then(serde_json::Value::as_str).unwrap_or("unknown").to_string();
    let terminal = crate::meeting::asr::AsrJobMeta::is_terminal_stage(&stage);
    if t == crate::meeting::asr::MSG_STATE {
        let processed = v.get("processed").and_then(serde_json::Value::as_u64).unwrap_or(0) as u32;
        let total = v.get("total").and_then(serde_json::Value::as_u64).unwrap_or(0) as u32;
        let succeeded = v.get("succeeded").and_then(serde_json::Value::as_u64).unwrap_or(0) as u32;
        let failed = v.get("failed").and_then(serde_json::Value::as_u64).unwrap_or(0) as u32;
        let no_speech = v.get("noSpeech").and_then(serde_json::Value::as_u64).unwrap_or(0) as u32;
        let attempt = v.get("attempt").and_then(serde_json::Value::as_u64).unwrap_or(1) as u32;
        let package_id = v.get("packageId").and_then(serde_json::Value::as_str)
            .unwrap_or(crate::meeting::asr::assets::DEFAULT_PACKAGE_ID).to_string();
        if let Some(s) = app.meeting.as_mut() {
            let prev = s.asr_job.clone();
            let mut job = crate::meeting::asr::AsrJobMeta {
                id: v.get("jobId").and_then(serde_json::Value::as_str).unwrap_or("").to_string(),
                kind: kind.clone(), attempt,
                model_sha: prev.as_ref().map(|p| p.model_sha.clone()).unwrap_or_default(),
                package_id, stage: stage.clone(),
                // retry 计数不能覆盖 import 趟的进度。
                processed: if kind == "import" { processed } else { prev.as_ref().map(|p| p.processed).unwrap_or(0) },
                total: if kind == "import" { total } else { prev.as_ref().map(|p| p.total).unwrap_or(0) },
                succeeded: if kind == "import" { succeeded } else { prev.as_ref().map(|p| p.succeeded).unwrap_or(0) },
                failed: if kind == "import" { failed } else { prev.as_ref().map(|p| p.failed).unwrap_or(0) },
                no_speech: if kind == "import" { no_speech } else { prev.as_ref().map(|p| p.no_speech).unwrap_or(0) },
                error: v.get("error").and_then(serde_json::Value::as_str).map(str::to_string),
            };
            if let Some(model_sha) = v.get("modelSha").and_then(serde_json::Value::as_str) { job.model_sha = model_sha.to_string(); }
            s.asr_job = Some(job);
            if kind == "import" {
                if stage == "imported" {
                    if let Some(audio) = v.get("audioSource").filter(|x| !x.is_null()).and_then(crate::meeting::asr::AudioSource::from_json) {
                        s.chunks_total = audio.chunk_count;
                        s.chunk_seq = audio.chunk_count;
                        s.audio_source = Some(audio);
                    }
                    if s.phase == crate::meeting::Phase::Draft {
                        s.phase = crate::meeting::Phase::Done;
                        s.started_unix = s.started_unix.max(s.created_at);
                        s.ended_unix = Some(crate::meeting::now_unix());
                    }
                } else if stage == "transcribing" || terminal {
                    s.chunks_done = processed;
                    s.chunks_total = total.max(processed);
                }
            }
        }
        if let Err(e) = app.meeting_save() {
            if std::env::var("CRABPAD_DIAG_BRIDGE").is_ok() { println!("diag-asr: 会话落盘失败（保留内存态）: {e}"); }
        }
        if terminal { if let Some(c) = crate::meeting::asr::controller() { c.release_lease(); } }
        app.meeting_seq += 1;
        let seq = app.meeting_seq;
        Some(crate::meeting::out_event(seq, "transcriptionState", v))
    } else if t == crate::meeting::asr::MSG_SEG {
        let seq = v.get("seq").and_then(serde_json::Value::as_u64)? as u32;
        let text = v.get("text").and_then(serde_json::Value::as_str).unwrap_or("").to_string();
        let ok = v.get("ok").and_then(serde_json::Value::as_bool).unwrap_or(false);
        let speaker_tag = v.get("speakerTag").and_then(serde_json::Value::as_str).unwrap_or("").to_string();
        let speaker_in = v.get("speaker").and_then(serde_json::Value::as_str).unwrap_or("").to_string();
        let mut para = crate::meeting::TranscriptPara {
            seq, speaker: String::new(), text: text.clone(),
            t0: v.get("t0").and_then(serde_json::Value::as_i64).unwrap_or(0),
            t1: v.get("t1").and_then(serde_json::Value::as_i64).unwrap_or(0), ok, translation: None,
            start_sample: v.get("startSample").and_then(serde_json::Value::as_u64),
            end_sample: v.get("endSample").and_then(serde_json::Value::as_u64),
            speaker_tag: if speaker_tag.is_empty() { None } else { Some(speaker_tag.clone()) },
            source_lang: v.get("sourceLang").and_then(serde_json::Value::as_str).filter(|s| !s.is_empty()).map(str::to_string),
        };
        let start_in = v.get("startSample").and_then(serde_json::Value::as_u64);
        let end_in = v.get("endSample").and_then(serde_json::Value::as_u64);
        // 空的成功段只清 UI 占位，不给历史留下虚构空卡。
        if !(ok && text.is_empty()) {
            if let Some(s) = app.meeting.as_mut() {
                let merge_target = {
                    let last = s.transcripts.last();
                    match (last, start_in, end_in) {
                        (Some(last), Some(st), Some(_en)) if ok && last.ok => {
                            let gap_ok = last.end_sample.map(|le| st.saturating_sub(le) <= 32_000).unwrap_or(false);
                            let same_speaker = if !speaker_tag.is_empty() { last.speaker_tag.as_deref() == Some(speaker_tag.as_str()) }
                                else if speaker_in.is_empty() { last.speaker_tag.is_none() && last.speaker.is_empty() }
                                else { last.speaker_tag.is_none() && last.speaker == speaker_in };
                            gap_ok && same_speaker
                        }
                        _ => false,
                    }
                };
                if merge_target {
                    let last = s.transcripts.last_mut().expect("上面已判 Some");
                    para.speaker_tag = last.speaker_tag.clone();
                    if last.text.chars().last().map(|c| c.is_ascii_alphanumeric()).unwrap_or(false)
                        && text.chars().next().map(|c| c.is_ascii_alphanumeric()).unwrap_or(false)
                    { last.text.push(' '); }
                    last.text.push_str(&text);
                    if let Some(e) = end_in {
                        last.end_sample = Some(e);
                        last.t1 = ((e + crate::meeting::SAMPLE_RATE as u64 - 1) / crate::meeting::SAMPLE_RATE as u64) as i64;
                    }
                    para = last.clone();
                } else {
                    match s.transcripts.iter_mut().find(|p| p.seq == seq) {
                        Some(slot) => {
                            if para.speaker_tag.is_none() { para.speaker_tag = slot.speaker_tag.clone(); }
                            let keep_speaker = speaker_in.is_empty() && !slot.speaker.is_empty();
                            let speaker_final = if keep_speaker { slot.speaker.clone() } else { speaker_in.clone() };
                            para.speaker = speaker_final;
                            *slot = para.clone();
                        }
                        None => {
                            let mapped = if !speaker_tag.is_empty() {
                                s.speaker_names.iter().find(|(t, _)| *t == speaker_tag).map(|(_, n)| n.clone())
                            } else { None };
                            para.speaker = mapped.unwrap_or(speaker_in.clone());
                            s.transcripts.push(para.clone());
                        }
                    }
                    s.transcripts.sort_unstable_by_key(|p| p.seq);
                }
                if ok { s.last_transcript = Some(text); }
            }
            if let Err(e) = app.meeting_save() {
                if std::env::var("CRABPAD_DIAG_BRIDGE").is_ok() { println!("diag-asr: 会话落盘失败（保留内存态）: {e}"); }
            }
        }
        app.meeting_seq += 1;
        let seq = app.meeting_seq;
        Some(crate::meeting::out_event(seq, "transcript", para.to_json()))
    } else if t == crate::meeting::asr::MSG_CHUNK {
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

pub(in crate::appshell) fn apply_storage_migrate(app: &mut AppShell, msg: &str) -> bool {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(msg) else { return false; };
    if v["t"].as_str() != Some("meetingStorageMigrateResult") { return false; }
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
    true
}

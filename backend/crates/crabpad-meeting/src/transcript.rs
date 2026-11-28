use crate::MeetingSession;

/// 按 seq 改写转写段（老 `meeting::update_transcript` 逐字移植）：命中即改说话人/
/// 正文并把 `ok` 置 true（失败占位段经人工修正即转正）；正文被人工改写后旧译文
/// 失效 → 清空 `translation` 待重新翻译。未命中返回 false（调用方回「转写段不存在」）
pub fn update_transcript(s: &mut MeetingSession, seq: u32, speaker: &str, text: &str) -> bool {
    for p in &mut s.transcripts {
        if p.seq == seq {
            p.speaker = speaker.to_string();
            p.text = text.to_string();
            p.ok = true;
            p.translation = None;
            return true;
        }
    }
    false
}

/// 一条 worker 增量只作用于指定会话。打开与后台会话复用同一段落合并、作业计数和代次语义。
pub struct AsrDelta {
    pub kind: &'static str,
    pub payload: serde_json::Value,
    pub changed: bool,
}

pub fn apply_asr_delta(s: &mut MeetingSession, v: &serde_json::Value) -> Option<AsrDelta> {
    let t = v["t"].as_str()?;
    if t == crate::asr::MSG_STATE {
        let kind = v["kind"].as_str().unwrap_or("import").to_string();
        let stage = v["stage"].as_str()?.to_string();
        let terminal = crate::asr::AsrJobMeta::is_terminal_stage(&stage);
        let processed = v.get("processed").and_then(serde_json::Value::as_u64).unwrap_or(0) as u32;
        let total = v.get("total").and_then(serde_json::Value::as_u64).unwrap_or(0) as u32;
        let succeeded = v.get("succeeded").and_then(serde_json::Value::as_u64).unwrap_or(0) as u32;
        let failed = v.get("failed").and_then(serde_json::Value::as_u64).unwrap_or(0) as u32;
        let no_speech = v.get("noSpeech").and_then(serde_json::Value::as_u64).unwrap_or(0) as u32;
        let attempt = v.get("attempt").and_then(serde_json::Value::as_u64).unwrap_or(1) as u32;
        let package_id = v.get("packageId").and_then(serde_json::Value::as_str)
            .unwrap_or(crate::asr::assets::DEFAULT_PACKAGE_ID).to_string();
        let prev = s.asr_job.clone();
        let mut job = crate::asr::AsrJobMeta {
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
                if let Some(audio) = v.get("audioSource").filter(|x| !x.is_null()).and_then(crate::asr::AudioSource::from_json) {
                    s.chunks_total = audio.chunk_count;
                    s.chunk_seq = audio.chunk_count;
                    s.audio_source = Some(audio);
                }
                if s.phase == crate::Phase::Draft {
                    s.phase = crate::Phase::Done;
                    s.started_unix = s.started_unix.max(s.created_at);
                    s.ended_unix = Some(crate::now_unix());
                }
            } else if stage == "transcribing" || terminal {
                s.chunks_done = processed;
                s.chunks_total = total.max(processed);
            }
        }
        Some(AsrDelta { kind: "transcriptionState", payload: v.clone(), changed: true })
    } else if t == crate::asr::MSG_SEG {
        let seq = v.get("seq").and_then(serde_json::Value::as_u64)? as u32;
        let text = v.get("text").and_then(serde_json::Value::as_str).unwrap_or("").to_string();
        let ok = v.get("ok").and_then(serde_json::Value::as_bool).unwrap_or(false);
        let speaker_tag = v.get("speakerTag").and_then(serde_json::Value::as_str).unwrap_or("").to_string();
        let speaker_in = v.get("speaker").and_then(serde_json::Value::as_str).unwrap_or("").to_string();
        let mut para = crate::TranscriptPara {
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
        // 空的成功段只消除 UI 占位，不产生持久化段落。
        let changed = !(ok && text.is_empty());
        if changed {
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
                    last.t1 = ((e + crate::SAMPLE_RATE as u64 - 1) / crate::SAMPLE_RATE as u64) as i64;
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
        Some(AsrDelta { kind: "transcript", payload: para.to_json(), changed })
    } else { None }
}

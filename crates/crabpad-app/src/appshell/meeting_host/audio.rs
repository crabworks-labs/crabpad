//! 实时采集、离线转写和回放接线。音频线程只投递增量，会话写权留在 UI 线程。
use super::*;

impl AppShell {
    pub(in crate::appshell) fn start_recording_locked(&mut self) -> Result<(), String> {
        if self.recording.is_some() { return Ok(()); }
        let Some(dir) = self.meeting_dir.clone() else { return Err("会话目录缺失".into()); };
        let Some(session) = self.meeting.as_ref() else { return Err("无打开的会议".into()); };
        let (package_id, use_itn) = match crate::meeting::local_asr_mode(&self.store.editor()) {
            crate::meeting::LocalAsrMode::Sherpa { package_id, use_itn } => (package_id, use_itn),
            crate::meeting::LocalAsrMode::Unavailable(reason) => return Err(reason.to_string()),
        };
        let Some(c) = crate::meeting::asr::controller() else { return Err("本地转写引擎不可用".into()); };
        let root = crate::meeting::asr::assets::resolve_root().ok();
        let presence = crate::meeting::asr::assets::check_presence(root.as_deref());
        if !presence.bundled() {
            return Err(format!("本地语音识别资产缺失：{}", presence.missing(root.as_deref())));
        }
        let Some(tx) = c.raw_sender() else { return Err("本地转写引擎不可用".into()); };
        self.capture_generation += 1;
        let start_sample = crate::meeting::recorded_samples(&dir, session.chunk_seq);
        let recorder = crate::meeting::asr::capture::start_recorder(
            session.id.clone(), dir, session.chunk_seq + 1, package_id, use_itn,
            crate::meeting::local_asr_language(&self.store.editor()), start_sample, self.capture_generation,
            session.transcripts.iter().map(|p| p.seq).max().unwrap_or(0) + 1,
            std::sync::Arc::new(|msg: String| post_to_ui(msg)), tx,
        )?;
        self.recording = Some(recorder);
        Ok(())
    }

    pub(in crate::appshell) fn stop_recording(&mut self) {
        if let Some(r) = self.recording.take() { r.stop(); }
    }

    pub(in crate::appshell) fn local_engine_status_value(&self) -> serde_json::Value {
        match crate::meeting::asr::controller() {
            Some(c) => {
                let st = c.engine_status();
                serde_json::json!({
                    "bundled": st.bundled, "running": st.running,
                    "kind": "sherpa", "modelType": "sense-voice", "stage": st.stage,
                    "packageId": st.package_id, "missing": st.missing, "recording": self.recording.is_some(),
                })
            }
            None => serde_json::json!({ "bundled": false, "running": false, "kind": "sherpa", "modelType": "sense-voice" }),
        }
    }

    pub(in crate::appshell) fn meeting_record_on(&mut self) -> String {
        let phase = self.meeting.as_ref().map(|s| s.phase).unwrap_or(crate::meeting::Phase::Idle);
        if phase != crate::meeting::Phase::Recording {
            return self.meeting_action("recordOn", false, Some("仅进行中的会议可开录音"));
        }
        if self.meeting_dir.is_none() { return self.meeting_action("recordOn", false, Some("会话目录缺失")); }
        match self.start_recording_locked() {
            Ok(()) => self.meeting_action("recordOn", true, None),
            Err(e) => self.meeting_action("recordOn", false, Some(&e)),
        }
    }

    pub(in crate::appshell) fn meeting_record_off(&mut self) -> String {
        self.stop_recording();
        self.meeting_action("recordOff", true, None)
    }

    pub(in crate::appshell) fn meeting_audio_merge(&self) -> String {
        let (Some(dir), Some(s)) = (self.meeting_dir.as_ref(), self.meeting.as_ref()) else {
            return crate::meeting::out_audio_merge_result("", Some("无打开的会议"));
        };
        if MEETING_MERGE_BUSY.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return crate::meeting::out_audio_merge_result(&s.id, Some("正在合并录音，请稍候"));
        }
        let reply = match crate::meeting::merge_full_recording(dir) {
            Ok(_) => crate::meeting::out_audio_merge_result(&s.id, None),
            Err(e) => crate::meeting::out_audio_merge_result(&s.id, Some(&format!("录音合并失败: {e}"))),
        };
        MEETING_MERGE_BUSY.store(false, std::sync::atomic::Ordering::SeqCst);
        reply
    }

    pub(in crate::appshell) fn meeting_retry_seg(&self, meeting_id: &str, seq: u32) -> String {
        let Some(dir) = self.meeting_dir.clone() else { return self.meeting_action("retrySeg", false, Some("无打开的会议")); };
        if !dir.join(crate::meeting::chunk_name(seq)).is_file() {
            return self.meeting_action("retrySeg", false, Some("音频切片不存在，无法重转"));
        }
        let Some(cur) = self.meeting.as_ref() else { return self.meeting_action("retrySeg", false, Some("无打开的会议")); };
        if cur.id != meeting_id { return self.meeting_action("retrySeg", false, Some("打开的会议已变化")); }
        if cur.transcripts.iter().any(|p| p.seq == seq && p.ok) {
            return self.meeting_action("retrySeg", false, Some("该段已转写成功"));
        }
        let (package_id, use_itn) = match crate::meeting::local_asr_mode(&self.store.editor()) {
            crate::meeting::LocalAsrMode::Sherpa { package_id, use_itn } => (package_id, use_itn),
            crate::meeting::LocalAsrMode::Unavailable(reason) => return self.meeting_action("retrySeg", false, Some(reason)),
        };
        let Some(c) = crate::meeting::asr::controller() else { return self.meeting_action("retrySeg", false, Some("本地转写引擎不可用")); };
        if c.is_busy() { return self.meeting_action("retrySeg", false, Some("已有转写任务进行中")); }
        let root = crate::meeting::asr::assets::resolve_root().ok();
        let presence = crate::meeting::asr::assets::check_presence(root.as_deref());
        if !presence.bundled() {
            return self.meeting_action("retrySeg", false, Some(&format!("本地语音识别资产缺失：{}", presence.missing(root.as_deref()))));
        }
        let range = cur.transcripts.iter().find(|p| p.seq == seq).and_then(|p| p.start_sample.zip(p.end_sample));
        let job = crate::meeting::asr::RetryJob {
            job_id: crate::meeting::asr::new_job_id("asr-retry"), meeting_id: meeting_id.to_string(), dir, seq,
            package_id, use_itn, language: crate::meeting::local_asr_language(&self.store.editor()),
            start_sample: range.map(|r| r.0), end_sample: range.map(|r| r.1),
        };
        match c.start_retry(job) {
            Ok(()) => self.meeting_action("retrySeg", true, None),
            Err(e) => self.meeting_action("retrySeg", false, Some(&e)),
        }
    }

    pub(in crate::appshell) fn meeting_import_audio(&mut self, resume: bool) -> BridgeOutcome {
        let (package_id, use_itn) = match crate::meeting::local_asr_mode(&self.store.editor()) {
            crate::meeting::LocalAsrMode::Sherpa { package_id, use_itn } => (package_id, use_itn),
            crate::meeting::LocalAsrMode::Unavailable(reason) => return BridgeOutcome::Reply(self.meeting_action("importAudio", false, Some(reason))),
        };
        let Some(c) = crate::meeting::asr::controller() else {
            return BridgeOutcome::Reply(self.meeting_action("importAudio", false, Some("本地转写引擎不可用")));
        };
        if resume {
            let (Some(dir), Some(s)) = (self.meeting_dir.clone(), self.meeting.as_ref()) else {
                return BridgeOutcome::Reply(self.meeting_action("importAudio", false, Some("无打开的会议")));
            };
            let Some(job_meta) = s.asr_job.as_ref() else {
                return BridgeOutcome::Reply(self.meeting_action("importAudio", false, Some("无可恢复的转写任务")));
            };
            if crate::meeting::asr::AsrJobMeta::is_terminal_stage(&job_meta.stage) {
                return BridgeOutcome::Reply(self.meeting_action("importAudio", false, Some("无可恢复的转写任务（已终态）")));
            }
            let job = crate::meeting::asr::ImportJob {
                job_id: job_meta.id.clone(), meeting_id: s.id.clone(), dir, src_path: PathBuf::new(),
                package_id: job_meta.package_id.clone(), use_itn,
                language: crate::meeting::local_asr_language(&self.store.editor()), resume: true,
            };
            return match c.start_import(job) {
                Ok(()) => BridgeOutcome::Reply(self.meeting_action("importAudio", true, None)),
                Err(e) => BridgeOutcome::Reply(self.meeting_action("importAudio", false, Some(&e))),
            };
        }
        if c.is_busy() { return BridgeOutcome::Reply(self.meeting_action("importAudio", false, Some("已有转写任务进行中"))); }
        if self.meeting.as_ref().map(|s| s.phase.is_active()).unwrap_or(false) {
            return BridgeOutcome::Reply(self.meeting_action("importAudio", false, Some("已有进行中的会议，请先结束或取消")));
        }
        let Some(src) = appio::open_wav_dialog() else {
            return BridgeOutcome::Reply(self.meeting_action("importAudio", false, Some("已取消选择录音文件")));
        };
        let stem = src.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let title: String = stem.chars().take(crate::meeting::MEETING_TITLE_MAX).collect();
        let create = self.meeting_create_draft("", &title, Vec::new());
        let Ok(cv) = serde_json::from_str::<serde_json::Value>(&create) else { return BridgeOutcome::Reply(create); };
        let Some(meeting_id) = cv.get("meetingId").and_then(serde_json::Value::as_str).map(str::to_string) else {
            return BridgeOutcome::Reply(create);
        };
        let Some(dir) = self.meeting_dir.clone() else {
            return BridgeOutcome::Reply(self.meeting_action("importAudio", false, Some("会话目录缺失")));
        };
        let job = crate::meeting::asr::ImportJob {
            job_id: crate::meeting::asr::new_job_id("asr"), meeting_id, dir, src_path: src, package_id, use_itn,
            language: crate::meeting::local_asr_language(&self.store.editor()), resume: false,
        };
        match c.start_import(job) {
            Ok(()) => BridgeOutcome::Reply(self.meeting_action("importAudio", true, None)),
            Err(e) => BridgeOutcome::Reply(self.meeting_action("importAudio", false, Some(&e))),
        }
    }

    pub(in crate::appshell) fn meeting_transcription_cancel(&self, job_id: &str) -> String {
        let Some(c) = crate::meeting::asr::controller() else {
            return self.meeting_action("transcriptionCancel", false, Some("本地转写引擎不可用"));
        };
        let target = if job_id.is_empty() { c.current_job_id() }
            else if c.current_job_id().as_deref() == Some(job_id) { Some(job_id.to_string()) }
            else { None };
        let Some(target) = target else {
            return self.meeting_action("transcriptionCancel", false, Some("无进行中的转写任务"));
        };
        if c.cancel(&target) { self.meeting_action("transcriptionCancel", true, None) }
        else { self.meeting_action("transcriptionCancel", false, Some("无进行中的转写任务")) }
    }

    pub(in crate::appshell) fn meeting_play_audio(&mut self, name: &str, seek_sample: Option<u64>) -> String {
        let file_ready = self.meeting_dir.as_ref().map(|d| d.join(name).is_file()).unwrap_or(false);
        let ok_name = file_ready && (name == crate::meeting::FULL_RECORDING_NAME || crate::meeting::parse_chunk_seq(name).is_some());
        if !ok_name {
            let hint = if name == crate::meeting::FULL_RECORDING_NAME { "完整录音尚未合并（会议详情先点合并，或切片为空）" }
                else { "音频切片不存在" };
            return self.meeting_action("playAudio", false, Some(hint));
        }
        let Some(dir) = self.meeting_dir.clone() else { return self.meeting_action("playAudio", false, Some("无打开的会议")); };
        let meeting_id = self.meeting.as_ref().map(|s| s.id.clone()).unwrap_or_default();
        self.stop_playback();
        let chunk_start = crate::meeting::parse_chunk_seq(name).map(|seq| (seq as u64 - 1) * crate::meeting::asr::wav::CHUNK_SAMPLES).unwrap_or(0);
        self.playback_generation += 1;
        let id = self.playback_generation;
        let local_start = seek_sample.map(|sample| sample.saturating_sub(chunk_start)).unwrap_or(0);
        let player = crate::meeting::asr::playback::start_playback(meeting_id, name.to_string(), dir.join(name),
            std::sync::Arc::new(|msg: String| post_to_ui(msg)), id, chunk_start, local_start);
        match player {
            Ok(p) => {
                self.playback = Some(p);
                let mut reply: serde_json::Value = serde_json::from_str(&self.meeting_action("playAudio", true, None)).expect("动作回包 JSON");
                reply["name"] = serde_json::json!(name);
                reply["playbackId"] = serde_json::json!(id);
                reply["meetingStartSample"] = serde_json::json!(chunk_start);
                reply.to_string()
            }
            Err(e) => self.meeting_action("playAudio", false, Some(&e)),
        }
    }

    pub(in crate::appshell) fn meeting_seek_audio(&mut self, sample: u64) -> String {
        if let Some(p) = self.playback.as_ref() { p.seek(sample.saturating_sub(p.meeting_start_sample)); }
        else { return self.meeting_action("seekAudio", false, Some("当前没有正在播放的录音")); }
        self.meeting_action("seekAudio", true, None)
    }

    pub(in crate::appshell) fn meeting_stop_audio(&mut self) -> String {
        self.stop_playback();
        self.meeting_action("stopAudio", true, None)
    }

    pub(in crate::appshell) fn stop_playback(&mut self) {
        if let Some(p) = self.playback.take() { p.stop(); }
    }
}

//! 会话生命周期和快照发布；业务状态机与磁盘格式由会议 crate 提供。
use super::*;

impl AppShell {
    pub(in crate::appshell) fn meeting_action(&self, action: &str, ok: bool, error: Option<&str>) -> String {
        match self.meeting.as_ref() {
            Some(s) => crate::meeting::out_action_result(action, s.phase.as_str(),
                s.elapsed_secs(crate::meeting::now_unix()), if ok { error } else { error.or(Some("操作失败")) }),
            None => crate::meeting::out_action_result(action, "idle", 0, error),
        }
    }

    pub(in crate::appshell) fn meeting_event(&mut self, kind: &str, payload: serde_json::Value) -> String {
        self.meeting_seq += 1;
        crate::meeting::out_event(self.meeting_seq, kind, payload)
    }

    pub(in crate::appshell) fn meeting_save_with(&self, session: &crate::meeting::MeetingSession) -> Result<(), String> {
        match self.meeting_dir.as_deref() {
            Some(dir) => crate::meeting::save_session_atomic(dir, session), None => Ok(()),
        }
    }

    pub(in crate::appshell) fn meeting_save(&self) -> Result<(), String> {
        match (self.meeting_dir.as_deref(), self.meeting.as_ref()) {
            (Some(dir), Some(s)) => crate::meeting::save_session_atomic(dir, s), _ => Ok(()),
        }
    }

    pub(in crate::appshell) fn meeting_create_draft(&mut self, project: &str, title: &str,
        participants: Vec<crate::meeting::Participant>) -> String
    {
        if self.meeting.as_ref().map(|s| s.phase.is_active()).unwrap_or(false) {
            return crate::meeting::out_create_result(None, None, None, Some("已有进行中的会议，请先结束或取消"));
        }
        let Some(root) = self.meeting_root() else {
            return crate::meeting::out_create_result(None, None, None, Some("存储根不可用"));
        };
        let (y, m, d, hh, mm, ss) = crate::meeting::local_now_parts();
        let base_id = crate::meeting::stamp_str(y, m, d, hh, mm, ss);
        let date = crate::meeting::date_str(y, m, d);
        let (dir, id) = match crate::meeting::allocate_session_dir(&root, project, &date, &base_id) {
            Ok(v) => v, Err(e) => return crate::meeting::out_create_result(None, None, None, Some(&e)),
        };
        let session = crate::meeting::MeetingSession::create_draft(id.clone(),
            crate::meeting::sanitize_component(project), title.to_string(), participants, crate::meeting::now_unix());
        if let Err(e) = crate::meeting::save_session_atomic(&dir, &session) {
            let _ = std::fs::remove_dir(&dir);
            return crate::meeting::out_create_result(None, None, None, Some(&e));
        }
        self.meeting_seq = 0;
        self.meeting = Some(session);
        self.meeting_dir = Some(dir.clone());
        crate::meeting::out_create_result(Some(&id), Some(dir.to_string_lossy().as_ref()), Some("draft"), None)
    }

    pub(in crate::appshell) fn meeting_start_draft(&mut self, meeting_id: &str) -> BridgeOutcome {
        let Some(dir) = self.meeting_dir.clone() else {
            return BridgeOutcome::Reply(self.meeting_action("start", false, Some("会话目录缺失")));
        };
        let updated = match crate::meeting::prepare_start_draft(self.meeting.as_ref(), meeting_id, crate::meeting::now_unix()) {
            Ok(u) => u, Err(e) => return BridgeOutcome::Reply(self.meeting_action("start", false, Some(&e))),
        };
        if let Err(e) = crate::meeting::save_session_atomic(&dir, &updated) {
            return BridgeOutcome::Reply(self.meeting_action("start", false, Some(&e)));
        }
        if self.meeting.as_ref().map(|s| s.id.as_str()) != Some(meeting_id) {
            return BridgeOutcome::Reply(self.meeting_action("start", false, Some("打开的会议已变化")));
        }
        self.meeting = Some(updated);
        let mut out = vec![self.meeting_event("stateChanged", serde_json::json!({"state":"recording","meetingId":meeting_id}))];
        // 采集失败不回退已发布的 recording 阶段；无 chrome 的测试路径保留同形错误。
        if self.chrome.is_some() {
            match self.start_recording_locked() {
                Ok(()) => {}
                Err(e) => {
                    out.push(self.meeting_event("error", serde_json::json!({ "error": e })));
                    out.push(self.meeting_action("start", true, Some(&e)));
                    return BridgeOutcome::Replies(out);
                }
            }
        } else {
            out.push(self.meeting_event("error", serde_json::json!({ "error": MEETING_NO_AUDIO })));
            out.push(self.meeting_action("start", true, Some(MEETING_NO_AUDIO)));
        }
        BridgeOutcome::Replies(out)
    }

    pub(in crate::appshell) fn meeting_update_participants(&mut self, meeting_id: &str,
        participants: Vec<crate::meeting::Participant>) -> String
    {
        let Some(dir) = self.meeting_dir.clone() else {
            return self.meeting_action("updateParticipants", false, Some("会话目录缺失"));
        };
        let updated = match self.meeting.as_ref() {
            None => return self.meeting_action("updateParticipants", false, Some("无打开的会议")),
            Some(current) => {
                if current.id != meeting_id {
                    return self.meeting_action("updateParticipants", false, Some("会议标识不匹配"));
                }
                let mut u = current.clone();
                u.participants = participants;
                u
            }
        };
        if let Err(e) = crate::meeting::save_session_atomic(&dir, &updated) {
            return self.meeting_action("updateParticipants", false, Some(&e));
        }
        if self.meeting.as_ref().map(|s| s.id.as_str()) != Some(meeting_id) {
            return self.meeting_action("updateParticipants", false, Some("打开的会议已变化"));
        }
        self.meeting = Some(updated);
        self.meeting_action("updateParticipants", true, None)
    }

    pub(in crate::appshell) fn meeting_ev(&mut self, ev: crate::meeting::MeetingEv, action: &str) -> BridgeOutcome {
        let now = crate::meeting::now_unix();
        let Some(session) = self.meeting.as_mut() else {
            return BridgeOutcome::Reply(self.meeting_action(action, false, Some("无进行中的会议")));
        };
        match crate::meeting::advance(session, ev, now) {
            crate::meeting::MeetingOut::Error(e) => BridgeOutcome::Reply(self.meeting_action(action, false, Some(&e))),
            crate::meeting::MeetingOut::StateChanged(phase) => {
                if let Err(e) = self.meeting_save() {
                    return BridgeOutcome::Reply(self.meeting_action(action, false, Some(&e)));
                }
                match phase {
                    crate::meeting::Phase::Paused => { if let Some(r) = self.recording.as_ref() { r.pause(); } }
                    crate::meeting::Phase::Recording => { if let Some(r) = self.recording.as_ref() { r.resume(); } }
                    crate::meeting::Phase::Stopping | crate::meeting::Phase::Cancelled => self.stop_recording(),
                    _ => {}
                }
                let mut out = vec![self.meeting_event("stateChanged", serde_json::json!({ "state": phase.as_str() }))];
                if phase == crate::meeting::Phase::Stopping {
                    let finished = match self.meeting.as_mut() {
                        Some(s) => crate::meeting::advance(s, crate::meeting::MeetingEv::Finish, now),
                        None => crate::meeting::MeetingOut::Error("无会话".into()),
                    };
                    if let crate::meeting::MeetingOut::StateChanged(done) = finished {
                        if let Err(e) = self.meeting_save() {
                            return BridgeOutcome::Reply(self.meeting_action(action, false, Some(&e)));
                        }
                        out.push(self.meeting_event("stateChanged", serde_json::json!({ "state": done.as_str() })));
                    }
                }
                out.push(self.meeting_action(action, true, None));
                BridgeOutcome::Replies(out)
            }
        }
    }

    pub(in crate::appshell) fn meeting_status_reply(&self) -> String {
        match self.meeting.as_ref() {
            Some(s) => {
                let transcripts: Vec<serde_json::Value> = s.transcripts.iter().map(crate::meeting::TranscriptPara::to_json).collect();
                let participants: Vec<serde_json::Value> = s.participants.iter().map(crate::meeting::Participant::to_json).collect();
                let recordings = self.meeting_dir.as_deref().map(crate::meeting::recordings).unwrap_or_default();
                crate::meeting::out_status_result(s.phase.as_str(), s.elapsed_secs(crate::meeting::now_unix()),
                    s.chunks_done, s.chunks_total, s.last_transcript.as_deref(), &serde_json::json!(transcripts),
                    &serde_json::json!(participants), s.created_at, &serde_json::json!(recordings),
                    &self.local_engine_status_value(), crate::meeting::llm::configured(&self.meeting_llm_config()))
            }
            None => crate::meeting::out_status_result("idle", 0, 0, 0, None, &serde_json::json!([]), &serde_json::json!([]),
                0, &serde_json::json!([]), &self.local_engine_status_value(), crate::meeting::llm::configured(&self.meeting_llm_config())),
        }
    }

    pub(in crate::appshell) fn meeting_notes(&self, text: &str) -> String {
        match self.meeting_dir.as_deref() {
            Some(dir) => match crate::meeting::save_notes(dir, text) {
                Ok(()) => self.meeting_action("notes", true, None), Err(e) => self.meeting_action("notes", false, Some(&e)),
            },
            None => self.meeting_action("notes", false, Some("无进行中的会议")),
        }
    }

    pub(in crate::appshell) fn meeting_list_reply(&self) -> String {
        let Some(root) = self.meeting_root() else { return crate::meeting::out_list_result(&serde_json::json!([])); };
        let sessions: Vec<serde_json::Value> = crate::meeting::find_sessions(&root, false).iter().map(|(dir, s)| {
            serde_json::json!({
                "id": s.id, "phase": s.phase.as_str(), "title": s.title, "project": s.project,
                "startedUnix": s.started_unix, "endedUnix": s.ended_unix, "chunksDone": s.chunks_done,
                "chunksTotal": s.chunks_total, "participants": s.participants.iter().map(crate::meeting::Participant::to_json).collect::<Vec<_>>(),
                "recordings": crate::meeting::recordings(dir), "hasMinutes": dir.join("minutes.md").is_file(),
                "dir": dir.to_string_lossy(), "draft": s.phase == crate::meeting::Phase::Draft, "createdAt": s.created_at,
            })
        }).collect();
        crate::meeting::out_list_result(&serde_json::json!(sessions))
    }

    pub(in crate::appshell) fn meeting_open(&mut self, id: &str) -> BridgeOutcome {
        self.stop_playback();
        let fail = |error: &str| crate::meeting::out_open_result("", "", "", 0, "", None,
            &serde_json::json!([]), &serde_json::json!([]), 0, &serde_json::json!([]), Some(error));
        if self.meeting.as_ref().map(|s| s.phase.is_active()).unwrap_or(false) {
            return BridgeOutcome::Reply(fail("已有进行中的会议，请先结束或退出"));
        }
        let Some(root) = self.meeting_root() else { return BridgeOutcome::Reply(fail("存储根不可用")); };
        let Some((dir, mut s)) = crate::meeting::find_session_by_id(&root, id) else { return BridgeOutcome::Reply(fail("会话不存在")); };
        let seconds = s.elapsed_secs(s.ended_unix.unwrap_or_else(crate::meeting::now_unix));
        let transcripts: Vec<serde_json::Value> = s.transcripts.iter().map(crate::meeting::TranscriptPara::to_json).collect();
        let notes = crate::meeting::load_notes(&dir);
        let minutes = crate::meeting::load_minutes(&dir);
        let recordings = crate::meeting::recordings(&dir);
        if s.phase.is_active() {
            s.chunk_seq = recordings.iter().filter_map(|n| crate::meeting::parse_chunk_seq(n)).max().unwrap_or(0);
        }
        let _ = crate::meeting::save_session_atomic(&dir, &s);
        let phase = s.phase.as_str().to_string();
        let participants: Vec<serde_json::Value> = s.participants.iter().map(crate::meeting::Participant::to_json).collect();
        let created_at = s.created_at;
        self.meeting = Some(s);
        self.meeting_dir = Some(dir.clone());
        let event = self.meeting_event("stateChanged", serde_json::json!({ "state": phase }));
        BridgeOutcome::Replies(vec![event, crate::meeting::out_open_result(id, &dir.to_string_lossy(), &phase,
            seconds, &notes, minutes.as_deref(), &serde_json::json!(transcripts), &serde_json::json!(participants),
            created_at, &serde_json::json!(recordings), None)])
    }

    pub(in crate::appshell) fn meeting_rename(&mut self, title: &str) -> String {
        if crate::meeting::asr::controller().map(|c| c.is_busy()).unwrap_or(false) {
            return self.meeting_action("rename", false, Some("转写进行中，请稍后再改名"));
        }
        let Some(dir) = self.meeting_dir.clone() else { return self.meeting_action("rename", false, Some("无打开的会议")); };
        let Some(parent) = dir.parent().map(Path::to_path_buf) else { return self.meeting_action("rename", false, Some("会话目录异常")); };
        let current = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let Some(target) = crate::meeting::rename_target(&current, title, &|n: &str| parent.join(n).exists()) else {
            return self.meeting_action("rename", true, None);
        };
        match std::fs::rename(&dir, parent.join(&target)) {
            Ok(()) => {
                let new_dir = parent.join(&target);
                self.meeting_dir = Some(new_dir.clone());
                if let Some(s) = self.meeting.as_ref() {
                    if let Err(e) = crate::meeting::save_session_atomic(&new_dir, s) {
                        return self.meeting_action("rename", false, Some(&e));
                    }
                }
                self.meeting_action("rename", true, None)
            }
            Err(e) => self.meeting_action("rename", false, Some(&format!("重命名失败: {e}"))),
        }
    }

    pub(in crate::appshell) fn meeting_update_transcript(&mut self, seq: u32, speaker: &str, text: &str) -> BridgeOutcome {
        let Some(dir) = self.meeting_dir.clone() else {
            return BridgeOutcome::Reply(self.meeting_action("updateTranscript", false, Some("无进行中的会议")));
        };
        let updated = match self.meeting.as_ref() {
            None => return BridgeOutcome::Reply(self.meeting_action("updateTranscript", false, Some("无进行中的会议"))),
            Some(current) => {
                let mut u = current.clone();
                if !crate::meeting::update_transcript(&mut u, seq, speaker, text) {
                    return BridgeOutcome::Reply(self.meeting_action("updateTranscript", false, Some("转写段不存在")));
                }
                if let (Some(tag), Some(name)) = (
                    u.transcripts.iter().find(|p| p.seq == seq).and_then(|p| p.speaker_tag.clone()),
                    u.transcripts.iter().find(|p| p.seq == seq).map(|p| p.speaker.clone()),
                ) {
                    if !name.is_empty() {
                        if let Some(entry) = u.speaker_names.iter_mut().find(|(t, _)| *t == tag) { entry.1 = name.clone(); }
                        else { u.speaker_names.push((tag.clone(), name.clone())); }
                        let display = u.speaker_names.iter().find(|(t, _)| *t == tag).map(|(_, n)| n.clone());
                        if let Some(display) = display {
                            for p in u.transcripts.iter_mut() {
                                if p.speaker_tag.as_deref() == Some(tag.as_str()) { p.speaker = display.clone(); }
                            }
                        }
                    }
                }
                u
            }
        };
        if let Err(e) = crate::meeting::save_session_atomic(&dir, &updated) {
            return BridgeOutcome::Reply(self.meeting_action("updateTranscript", false, Some(&e)));
        }
        if self.meeting.as_ref().map(|s| s.id.as_str()) != Some(updated.id.as_str()) {
            return BridgeOutcome::Reply(self.meeting_action("updateTranscript", false, Some("打开的会议已变化")));
        }
        self.meeting = Some(updated);
        let payload = match self.meeting.as_ref().and_then(|s| s.transcripts.iter().find(|p| p.seq == seq)) {
            Some(p) => p.to_json(), None => serde_json::json!({}),
        };
        let event = self.meeting_event("transcript", payload);
        BridgeOutcome::Replies(vec![event, self.meeting_action("updateTranscript", true, None)])
    }

    pub(in crate::appshell) fn meeting_archive(&mut self, id: &str) -> BridgeOutcome {
        let Some(root) = self.meeting_root() else {
            return BridgeOutcome::Reply(self.meeting_action("archive", false, Some("存储根不可用")));
        };
        let Some((dir, mut s)) = crate::meeting::find_session_by_id(&root, id) else {
            return BridgeOutcome::Reply(self.meeting_action("archive", false, Some("会话不存在或已结束")));
        };
        if s.phase != crate::meeting::Phase::Draft && !s.phase.is_active() {
            return BridgeOutcome::Reply(self.meeting_action("archive", false, Some("会话不存在或已结束")));
        }
        let is_current = self.meeting.as_ref().map(|m| m.id.as_str()) == Some(id);
        if is_current { if let Ok(latest) = crate::meeting::load_session(&dir) { s = latest; } }
        s.phase = crate::meeting::Phase::Cancelled;
        s.ended_unix = Some(crate::meeting::now_unix());
        if let Err(e) = crate::meeting::save_session_atomic(&dir, &s) {
            return BridgeOutcome::Reply(self.meeting_action("archive", false, Some(&e)));
        }
        let mut out = Vec::new();
        if is_current {
            self.meeting = Some(s);
            self.meeting_dir = Some(dir);
            out.push(self.meeting_event("stateChanged", serde_json::json!({"state":"cancelled","meetingId":id})));
        }
        out.push(self.meeting_action("archive", true, None));
        BridgeOutcome::Replies(out)
    }

    pub(in crate::appshell) fn meeting_reveal(&self, name: &str) -> String {
        if name.is_empty() || name.contains('\\') || name.contains('/') || name.contains("..") {
            return self.meeting_action("reveal", false, Some("非法文件名"));
        }
        let Some(dir) = self.meeting_dir.clone() else { return self.meeting_action("reveal", false, Some("无进行中的会议")); };
        let dir_canon = match std::fs::canonicalize(&dir) {
            Ok(p) => p, Err(e) => return self.meeting_action("reveal", false, Some(&format!("会话目录不可解析: {e}"))),
        };
        let path = dir_canon.join(name);
        match std::fs::canonicalize(&path) {
            Ok(p) if p.parent() == Some(dir_canon.as_path()) && p.is_file() => {
                appio::reveal_in_explorer(&p.to_string_lossy());
                self.meeting_action("reveal", true, None)
            }
            _ => self.meeting_action("reveal", false, Some("文件不存在或越出会话目录")),
        }
    }

    pub(in crate::appshell) fn meeting_search(&self, query: &str, mode: &str, project: Option<&str>, limit: Option<u64>) -> String {
        if mode == "semantic" {
            return crate::meeting::out_search_result(query, mode, &serde_json::json!([]), true,
                Some("CapabilityUnavailable: 语义检索未启用（无向量索引）"));
        }
        let limit = limit.unwrap_or(50).clamp(1, 200) as usize;
        let Some(root) = self.meeting_root() else {
            return crate::meeting::out_search_result(query, mode, &serde_json::json!([]), true, Some("存储根不可用，已降级本地检索"));
        };
        let items: Vec<serde_json::Value> = crate::meeting::search_sessions(&root, query, project, limit).iter().map(crate::meeting::SearchItem::to_json).collect();
        let degraded_note = if mode == "hybrid" { Some("hybrid 语义部分未启用，已按 lexical 执行") } else { None };
        crate::meeting::out_search_result(query, mode, &serde_json::json!(items), degraded_note.is_some(), degraded_note)
    }

    pub(in crate::appshell) fn tick_meeting_clock(&mut self) -> usize {
        if self.chrome.is_none() { return 0; }
        let active = self.meeting.as_ref().map(|s| s.phase.is_active()).unwrap_or(false);
        if !active { self.meeting_clock_last = 0; self.meeting_clock_ticks = 0; return 0; }
        let now = crate::meeting::now_unix();
        if now == self.meeting_clock_last { return 0; }
        self.meeting_clock_last = now;
        self.meeting_clock_ticks += 1;
        let seconds = self.meeting.as_ref().map(|s| s.elapsed_secs(now)).unwrap_or(0);
        let ev = self.meeting_event("elapsed", serde_json::json!({ "seconds": seconds }));
        let mut out = vec![ev];
        if self.meeting_clock_ticks % 5 == 0 { out.push(self.meeting_status_reply()); }
        if let Some(chrome) = self.chrome.as_mut() { for m in &out { chrome.push_host(m); } }
        out.len()
    }
}

//! 翻译、纪要生成的后台调用与会话围栏；受理和完成回包严格分开。
use super::*;

impl AppShell {
    pub(in crate::appshell) fn meeting_llm_config(&self) -> crate::meeting::llm::LlmConfig {
        let doc = self.meeting_settings_doc();
        crate::meeting::llm::LlmConfig {
            url: doc.get("llmUrl").and_then(serde_json::Value::as_str).unwrap_or("").to_string(),
            key: doc.get("llmKey").and_then(serde_json::Value::as_str).unwrap_or("").to_string(),
            model: doc.get("llmModel").and_then(serde_json::Value::as_str).unwrap_or("").to_string(),
        }
    }

    pub(in crate::appshell) fn meeting_translate_seg(&mut self, meeting_id: &str, seq: u32) -> BridgeOutcome {
        let target = self.meeting_translate_lang().unwrap_or_else(|| "off".to_string());
        if target != "zh" && target != "en" {
            return BridgeOutcome::Reply(self.meeting_action("translateSeg", false, Some("未开启翻译（会议设置 → 纪要生成 → 译文语言）")));
        }
        let Some(_dir) = self.meeting_dir.clone() else {
            return BridgeOutcome::Reply(self.meeting_action("translateSeg", false, Some("无打开的会议")));
        };
        let Some(cur) = self.meeting.as_ref() else {
            return BridgeOutcome::Reply(self.meeting_action("translateSeg", false, Some("无打开的会议")));
        };
        if cur.id != meeting_id {
            return BridgeOutcome::Reply(self.meeting_action("translateSeg", false, Some("打开的会议已变化")));
        }
        let Some(p) = cur.transcripts.iter().find(|p| p.seq == seq) else {
            return BridgeOutcome::Reply(self.meeting_action("translateSeg", false, Some("转写段不存在")));
        };
        if !p.ok { return BridgeOutcome::Reply(self.meeting_action("translateSeg", false, Some("该段转写失败，请先重试转写"))); }
        if p.text.trim().is_empty() { return BridgeOutcome::Reply(self.meeting_action("translateSeg", false, Some("该段无正文可翻译"))); }
        let cfg = self.meeting_llm_config();
        if !crate::meeting::llm::configured(&cfg) {
            return BridgeOutcome::Reply(self.meeting_action("translateSeg", false, Some(MEETING_NO_LLM)));
        }
        let text = p.text.clone();
        let event_id = meeting_id.to_string();
        // 同步兜底仍入 outbox，故两个路径都返回 Deferred，不能让前端 busy 永久卡住。
        spawn_bg("meeting-translate", move || {
            let result = crate::meeting::llm::translate(&cfg, &text, &target);
            let (translation, error) = match result { Ok(t) => (Some(t), None), Err(e) => (None, Some(e)) };
            serde_json::json!({"t":"meetingLlmResult","kind":"translate","meetingId":event_id,"seq":seq,"sourceText":text,"translation":translation,"error":error}).to_string()
        });
        BridgeOutcome::Deferred
    }

    fn meeting_translate_lang(&self) -> Option<String> {
        crate::meeting::meeting_settings_doc(&self.store.editor()).get("translateLang")
            .and_then(serde_json::Value::as_str).map(str::to_string)
    }

    pub(in crate::appshell) fn meeting_summarize(&mut self, notes: &str, title: Option<&str>,
        participants: Option<Vec<String>>) -> BridgeOutcome
    {
        if MEETING_SUMMARY_BUSY.swap(true, std::sync::atomic::Ordering::AcqRel) {
            return BridgeOutcome::Reply(self.meeting_action("summarize", false, Some("纪要正在生成，请等待完成")));
        }
        let result = (|| -> Result<(PathBuf, crate::meeting::MeetingSession), String> {
            let dir = self.meeting_dir.clone().ok_or("无进行中的会议")?;
            let current = self.meeting.as_ref().ok_or("无进行中的会议")?;
            let mut snapshot = current.clone();
            if let Some(title) = title { snapshot.title = title.to_string(); }
            if let Some(names) = participants {
                snapshot.participants = names.into_iter().map(|name| crate::meeting::Participant {
                    name, organization: String::new(), title: String::new(), contact: String::new(),
                }).collect();
            }
            crate::meeting::save_notes(&dir, notes)?;
            crate::meeting::save_session_atomic(&dir, &snapshot)?;
            Ok((dir, snapshot))
        })();
        let (_dir, session) = match result {
            Ok(pair) => pair,
            Err(e) => {
                MEETING_SUMMARY_BUSY.store(false, std::sync::atomic::Ordering::Release);
                return BridgeOutcome::Reply(self.meeting_action("summarize", false, Some(&e)));
            }
        };
        self.meeting = Some(session.clone());
        let cfg = self.meeting_llm_config();
        if !crate::meeting::llm::configured(&cfg) {
            MEETING_SUMMARY_BUSY.store(false, std::sync::atomic::Ordering::Release);
            return BridgeOutcome::Reply(crate::meeting::out_summary_result(&session.id, None, None, Some(MEETING_NO_LLM)));
        }
        let normalize = self.meeting_settings_doc().get("minutesNormalize").and_then(serde_json::Value::as_bool).unwrap_or(true);
        let prompt = crate::meeting::llm::minutes_prompt(&session, notes, normalize);
        let notes = notes.to_string();
        let event_id = session.id.clone();
        spawn_bg("meeting-summarize", move || {
            let body = match crate::meeting::llm::summarize(&cfg, &prompt) {
                Ok(llm_text) => {
                    let complete = crate::meeting::llm::complete_minutes(&session, &notes, &llm_text);
                    (Some(complete), None)
                }
                Err(e) => (None, Some(e)),
            };
            serde_json::json!({ "t": "meetingLlmResult", "kind": "summary", "meetingId": event_id,
                "markdown": body.0, "error": body.1 }).to_string()
        });
        BridgeOutcome::Deferred
    }
}

//! 存储根、配置发布和自动迁移。迁移只在设置确认投递后启动。
use super::*;

impl AppShell {
    fn meeting_migrate_sources(&self, target: &Path) -> Vec<PathBuf> {
        let target_key = crate::meeting::storage_path_key(target);
        let mut out: Vec<PathBuf> = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        let push = |p: PathBuf, out: &mut Vec<PathBuf>, seen: &mut Vec<String>| {
            let key = crate::meeting::storage_path_key(&p);
            if key.is_empty() || key == target_key || seen.contains(&key) { return; }
            seen.push(key);
            out.push(p);
        };
        if let Some(root) = self.store.root() {
            push(root.join("meetings"), &mut out, &mut seen);
        }
        if let Some(list) = self.store.editor().get("meetingStorageHistory").and_then(serde_json::Value::as_array) {
            for item in list {
                if let Some(s) = item.as_str().filter(|s| !s.trim().is_empty()) {
                    push(PathBuf::from(s), &mut out, &mut seen);
                }
            }
        }
        out
    }

    pub(in crate::appshell) fn meeting_storage_migrate(&mut self, target: &Path) -> (BridgeOutcome, bool) {
        if crate::meeting::asr::controller().is_some_and(|c| c.is_busy())
            || MEETING_MIGRATE_BUSY.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return (BridgeOutcome::Reply(crate::meeting::out_storage_migrate_result(false, true, &serde_json::json!([]))), false);
        }
        let sources = self.meeting_migrate_sources(target);
        let target = target.to_path_buf();
        // 同步测试兜底也把结果入 outbox；RAII 在工作完成或展开时释放忙位。
        let _ = spawn_bg("meeting-storage-migrate", move || {
            let _busy = MigrateBusyGuard;
            let outcomes = crate::meeting::migrate_meeting_sources(&sources, &target);
            let total = crate::meeting::summarize_migration(&outcomes);
            let sources_json: Vec<(String, crate::meeting::MigrationReport)> = outcomes.iter()
                .map(|o| (o.source.clone(), o.report.clone())).collect();
            let retryable = total.retryable();
            let mut receipt = crate::meeting::storage_migrate_result(!retryable, retryable, &total.to_sources_json(&sources_json));
            // 内部收据必须钉住这轮实际目的地；应用设置可能在回包前已换到下一根。
            // deliver_bg 在交给 UI 前消费并摘掉这个字段。
            receipt["_migrationTarget"] = json!(target.to_string_lossy());
            receipt.to_string()
        });
        (BridgeOutcome::Deferred, true)
    }

    pub(in crate::appshell) fn queue_auto_migrate(&mut self, target: Option<PathBuf>) {
        let Some(target) = target else { return };
        if self.meeting.as_ref().map(|s| s.phase.is_active()).unwrap_or(false) { return; }
        self.pending_auto_migrate = Some(target);
    }

    pub(in crate::appshell) fn flush_auto_migrate(&mut self) -> bool {
        let Some(target) = self.pending_auto_migrate.take() else { return false; };
        if self.meeting.as_ref().map(|s| s.phase.is_active()).unwrap_or(false)
            || crate::meeting::asr::controller().map(|c| c.is_busy()).unwrap_or(false)
        {
            self.pending_auto_migrate = Some(target);
            if std::env::var("CRABPAD_DIAG_BRIDGE").is_ok() {
                println!("diag-bg: 会议进行中，存储根迁移暂缓（旧根已留在历史里，会议结束后再试）");
            }
            return false;
        }
        // 自动路径没人投递忙位拒绝包；没有真正启动时必须保留目标。
        let (_outcome, started) = self.meeting_storage_migrate(&target);
        if !started {
            self.pending_auto_migrate = Some(target);
            if std::env::var("CRABPAD_DIAG_BRIDGE").is_ok() {
                println!("diag-bg: 上一次存储迁移仍在跑，本次自动迁移排队等待（旧根已留在历史里）");
            }
            return false;
        }
        true
    }

    pub(in crate::appshell) fn meeting_root(&self) -> Option<PathBuf> {
        Self::meeting_root_for(&self.store, &self.store.editor())
    }

    pub(in crate::appshell) fn meeting_root_for(store: &AppStore, editor: &serde_json::Value) -> Option<PathBuf> {
        let settings = crate::meeting::meeting_settings_doc(editor);
        let custom = settings.get("storageDir").and_then(serde_json::Value::as_str)
            .map(str::trim).filter(|p| !p.is_empty()).map(PathBuf::from);
        custom.or_else(|| store.root().map(|r| r.join("meetings")))
    }

    pub(in crate::appshell) fn meeting_root_key(&self) -> Option<String> {
        self.meeting_root().map(|p| crate::meeting::storage_path_key(&p))
    }

    pub(in crate::appshell) fn meeting_settings_doc(&self) -> serde_json::Value {
        crate::meeting::meeting_settings_doc(&self.store.editor())
    }

    pub(in crate::appshell) fn persist_meeting_settings(&mut self, doc: &serde_json::Value) -> Result<(bool, Option<PathBuf>), &'static str> {
        let mut editor = self.store.editor();
        if !editor.is_object() { editor = serde_json::json!({}); }
        editor["meeting"] = doc.clone();
        let storage = doc.get("storageDir").and_then(serde_json::Value::as_str).unwrap_or("");
        editor["meetingStorageDir"] = serde_json::json!(storage);
        self.publish_settings_at_root(editor)
    }

    /// 两个设置入口共用同一提交点。无盘时允许普通显示/引擎设置只在内存生效，
    /// 但绝不发布无法在重启时找回的存储根，也不交出迁移目标。
    pub(in crate::appshell) fn publish_settings_at_root(&mut self, mut editor: serde_json::Value)
        -> Result<(bool, Option<PathBuf>), &'static str>
    {
        let new = Self::meeting_root_for(&self.store, &editor);
        let changed = new.as_deref().map(crate::meeting::storage_path_key) != self.meeting_root_key();
        self.record_meeting_root_change(&mut editor);
        let mut candidate = self.store.clone();
        candidate.set_editor(&editor);
        let persisted = candidate.persist_checked();
        if changed && !persisted { return Err("设置写入失败，会议存储根未更改，未发起迁移"); }
        self.store = candidate;
        Ok((persisted, if changed { new } else { None }))
    }

    pub(in crate::appshell) fn meeting_profiles(&self) -> serde_json::Value {
        crate::meeting::profiles_json(&self.store.editor())
    }

    pub(in crate::appshell) fn persist_meeting_profiles(&mut self, profiles: serde_json::Value) -> bool {
        let mut editor = self.store.editor();
        if !editor.is_object() { editor = serde_json::json!({}); }
        editor["meetingProfiles"] = profiles;
        let mut candidate = self.store.clone();
        candidate.set_editor(&editor);
        if !candidate.persist_checked() { return false; }
        self.store = candidate;
        true
    }

    pub(in crate::appshell) fn record_meeting_root_change(&self, next_editor: &mut serde_json::Value) {
        let old_root = Self::meeting_root_for(&self.store, &self.store.editor());
        let new_root = Self::meeting_root_for(&self.store, next_editor);
        let (Some(old), Some(new)) = (old_root.as_deref(), new_root.as_deref()) else { return; };
        let old_key = crate::meeting::storage_path_key(old);
        if old_key == crate::meeting::storage_path_key(new) { return; }
        let mut history: Vec<String> = next_editor.get("meetingStorageHistory").and_then(serde_json::Value::as_array)
            .map(|arr| arr.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
        if !history.iter().any(|existing| crate::meeting::storage_path_key(Path::new(existing)) == old_key) {
            history.push(old.to_string_lossy().into_owned());
        }
        next_editor["meetingStorageHistory"] = serde_json::json!(history);
    }
}

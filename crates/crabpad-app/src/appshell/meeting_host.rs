//! 会议域与窗口会话的接线；会话、录音、回放和回包序号由 AppShell 唯一持有。
use super::*;

mod audio;
mod llm;
mod messages;
mod session;
mod storage;

pub(super) use messages::{apply_meeting_asr, apply_meeting_llm, apply_storage_migrate, is_asr_internal};

pub(super) const MEETING_NO_AUDIO: &str = "本构建未包含录音组件（新架构无音频采集栈）";
pub(super) const MEETING_NO_LLM: &str = crate::meeting::llm::NO_LLM;

pub(super) static MEETING_MERGE_BUSY: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
pub(super) static MEETING_SUMMARY_BUSY: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
pub(super) static MEETING_MIGRATE_BUSY: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

struct MigrateBusyGuard;

impl Drop for MigrateBusyGuard {
    fn drop(&mut self) {
        MEETING_MIGRATE_BUSY.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

pub(super) fn meeting_inbound_id(v: &serde_json::Value) -> Option<String> {
    let id = v.get("meetingId").and_then(serde_json::Value::as_str)?.trim();
    if id.is_empty()
        || id.chars().count() > crate::meeting::MEETING_ID_MAX
        || id.contains(['/', '\\'])
        || id.contains("..")
    {
        return None;
    }
    Some(id.to_string())
}

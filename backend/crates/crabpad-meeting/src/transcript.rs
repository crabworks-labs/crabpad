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

//! 会议纪要宿主管线（M1 骨架，设计规格 docs/superpowers/specs/2026-09-09-meeting-minutes-design.md）。
//! 职责：状态机（idle → recording ⇄ paused → stopping → done / cancelled）、
//! 会话目录构建（<存储根>\<项目名|"默认会议">\<yyyymmdd>\<yyyymmdd-HHMMSS>\）、
//! meeting.json / notes.md 原子读写。纯函数可测，时间显式注入。
//! WASAPI 采集 / ASR 转写 / LLM 总结为 M2+ 范围；meetingRecordOn/Off 在 M1 仅作
//! 开关预留（桥层回 ok，不建采集线程）。

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

/// 无项目名时会话归入的目录名（设计 v1.1：项目/日期目录树的回退层）
pub(crate) const DEFAULT_PROJECT: &str = "默认会议";

/// 会话阶段（与前端 meeting store / protocol.ts 字符串严格镜像）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    /// 无会话（meetingStart 起点态；M1 生产路径经 from_str 产出，M2 起全链路消费）
    #[allow(dead_code)]
    Idle,
    /// 会议进行中（M2 起含录音采集；纯手工记录亦用此态）
    Recording,
    /// 暂停（计时冻结；M2 起含采集暂停）
    Paused,
    /// 已请求结束，等待转写收尾（M2 起转写队列跑完才 Finish；M1 立即 Finish）
    Stopping,
    /// 正常结束
    Done,
    /// 用户取消（目录保留，数据不删）
    Cancelled,
}

impl Phase {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Phase::Idle => "idle",
            Phase::Recording => "recording",
            Phase::Paused => "paused",
            Phase::Stopping => "stopping",
            Phase::Done => "done",
            Phase::Cancelled => "cancelled",
        }
    }

    /// 落盘/恢复解析（未知值回 Idle，调用方视为无会话）
    #[allow(dead_code)] // M4 崩溃恢复接线（load_session 消费）后移除
    pub(crate) fn from_str(s: &str) -> Phase {
        match s {
            "recording" => Phase::Recording,
            "paused" => Phase::Paused,
            "stopping" => Phase::Stopping,
            "done" => Phase::Done,
            "cancelled" => Phase::Cancelled,
            _ => Phase::Idle,
        }
    }

    pub(crate) fn is_active(self) -> bool {
        matches!(self, Phase::Recording | Phase::Paused | Phase::Stopping)
    }
}

/// 状态机输入事件（桥命令的宿主侧抽象）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MeetingEv {
    /// M1 建会不经状态机（flow_meeting_start 直构 Recording）；M2 统一走 advance
    #[allow(dead_code)]
    Start,
    Pause,
    Resume,
    Stop,
    /// Stopping → Done（M2 起由转写队列跑完触发；M1 Stop 后宿主立即续发）
    Finish,
    Cancel,
}

/// 状态机输出（宿主据此回包/推事件）
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum MeetingOut {
    /// 非法转移（调用方回 meetingActionResult { ok:false, error }）
    Error(String),
    /// 阶段变更（推 meetingEvent kind=stateChanged）
    StateChanged(Phase),
}

#[derive(Clone, Debug)]
pub(crate) struct MeetingSession {
    /// 会话 id = 目录名 = yyyymmdd-HHMMSS（本地时间，建会瞬间）
    pub id: String,
    /// 所属项目（已消毒目录名；空 = 默认会议）
    pub project: String,
    pub title: String,
    pub participants: Vec<String>,
    pub phase: Phase,
    /// 建会时刻（UNIX 秒；计时起点）
    pub started_unix: i64,
    pub ended_unix: Option<i64>,
    /// 暂停累计秒（elapsed = now - started - paused_total - 当前暂停段）
    pub paused_total_secs: i64,
    /// 当前暂停起点（None = 不在暂停中）
    pub paused_at_unix: Option<i64>,
    /// 音频切片进度（M1 恒 0；M2 接采集线程后驱动）
    pub chunks_done: u32,
    pub chunks_total: u32,
    /// 最近一段转写文本（meetingStatus 增量对账用；M1 占位）
    pub last_transcript: Option<String>,
}

impl MeetingSession {
    /// 新会话（phase=Recording；elapsed 由此刻起算）
    pub(crate) fn new(
        id: String,
        project: String,
        title: String,
        participants: Vec<String>,
        started_unix: i64,
    ) -> MeetingSession {
        MeetingSession {
            id,
            project,
            title,
            participants,
            phase: Phase::Recording,
            started_unix,
            ended_unix: None,
            paused_total_secs: 0,
            paused_at_unix: None,
            chunks_done: 0,
            chunks_total: 0,
            last_transcript: None,
        }
    }

    /// 会议已计时秒数（暂停段剔除；未开始/已结束按端点收敛）
    pub(crate) fn elapsed_secs(&self, now_unix: i64) -> i64 {
        let cur_pause = self.paused_at_unix.map_or(0, |at| (now_unix - at).max(0));
        (now_unix - self.started_unix - self.paused_total_secs - cur_pause).max(0)
    }

    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "project": self.project,
            "title": self.title,
            "participants": self.participants,
            "phase": self.phase.as_str(),
            "startedUnix": self.started_unix,
            "endedUnix": self.ended_unix,
            "pausedTotalSecs": self.paused_total_secs,
            "pausedAtUnix": self.paused_at_unix,
            "chunksDone": self.chunks_done,
            "chunksTotal": self.chunks_total,
            "lastTranscript": self.last_transcript,
        })
    }

    #[allow(dead_code)] // M4 崩溃恢复接线（load_session 消费）后移除
    fn from_json(v: &Value) -> Option<MeetingSession> {
        let str_at = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        Some(MeetingSession {
            id: str_at("id")?,
            project: str_at("project").unwrap_or_default(),
            title: str_at("title").unwrap_or_default(),
            participants: v
                .get("participants")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
                .unwrap_or_default(),
            phase: Phase::from_str(str_at("phase").as_deref().unwrap_or("idle")),
            started_unix: v.get("startedUnix").and_then(Value::as_i64)?,
            ended_unix: v.get("endedUnix").and_then(Value::as_i64),
            paused_total_secs: v.get("pausedTotalSecs").and_then(Value::as_i64).unwrap_or(0),
            paused_at_unix: v.get("pausedAtUnix").and_then(Value::as_i64),
            chunks_done: v.get("chunksDone").and_then(Value::as_u64).unwrap_or(0) as u32,
            chunks_total: v.get("chunksTotal").and_then(Value::as_u64).unwrap_or(0) as u32,
            last_transcript: str_at("lastTranscript"),
        })
    }
}

/// 状态机转移（纯函数）：合法转移改写会话并回 StateChanged，否则 Error（会话不动）
pub(crate) fn advance(s: &mut MeetingSession, ev: MeetingEv, now_unix: i64) -> MeetingOut {
    match (ev, s.phase) {
        (MeetingEv::Start, Phase::Idle) => {
            s.started_unix = now_unix;
            s.phase = Phase::Recording;
            MeetingOut::StateChanged(Phase::Recording)
        }
        (MeetingEv::Pause, Phase::Recording) => {
            s.paused_at_unix = Some(now_unix);
            s.phase = Phase::Paused;
            MeetingOut::StateChanged(Phase::Paused)
        }
        (MeetingEv::Resume, Phase::Paused) => {
            if let Some(at) = s.paused_at_unix.take() {
                s.paused_total_secs += (now_unix - at).max(0);
            }
            s.phase = Phase::Recording;
            MeetingOut::StateChanged(Phase::Recording)
        }
        (MeetingEv::Stop, Phase::Recording) | (MeetingEv::Stop, Phase::Paused) => {
            if let Some(at) = s.paused_at_unix.take() {
                s.paused_total_secs += (now_unix - at).max(0);
            }
            s.phase = Phase::Stopping;
            MeetingOut::StateChanged(Phase::Stopping)
        }
        (MeetingEv::Finish, Phase::Stopping) => {
            s.ended_unix = Some(now_unix);
            s.phase = Phase::Done;
            MeetingOut::StateChanged(Phase::Done)
        }
        (MeetingEv::Cancel, p) if p.is_active() => {
            if let Some(at) = s.paused_at_unix.take() {
                s.paused_total_secs += (now_unix - at).max(0);
            }
            s.ended_unix = Some(now_unix);
            s.phase = Phase::Cancelled;
            MeetingOut::StateChanged(Phase::Cancelled)
        }
        (ev, p) => MeetingOut::Error(format!(
            "状态机拒绝 {} 于 {} 阶段",
            ev_name(ev),
            p.as_str()
        )),
    }
}

fn ev_name(ev: MeetingEv) -> &'static str {
    match ev {
        MeetingEv::Start => "start",
        MeetingEv::Pause => "pause",
        MeetingEv::Resume => "resume",
        MeetingEv::Stop => "stop",
        MeetingEv::Finish => "finish",
        MeetingEv::Cancel => "cancel",
    }
}

/// 音频切片文件名：chunk-001.wav（三位零填充，>999 自然进位不截断）
#[allow(dead_code)] // M2 采集线程接线（切片落盘消费）后移除
pub(crate) fn chunk_name(index: u32) -> String {
    format!("chunk-{index:03}.wav")
}

/// 目录名消毒：Windows 非法字符 `\/:*?"<>|` 与控制符替换为下划线、去首尾空白，
/// 截断 64 字符（字符级，防多字节截半）；空/纯非法 → 默认项目名。
/// 另挡 `.`/`..`（相对路径语义）与保留名收尾的句点空格
pub(crate) fn sanitize_component(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' if c.is_ascii_graphic() || c == ' ' => '_',
            c if (c as u32) < 0x20 => '_',
            c => c,
        })
        .collect();
    let mut out: String = cleaned.trim().chars().take(64).collect();
    out = out.trim_end_matches(['.', ' ']).to_string();
    if out.is_empty() || out == "." || out == ".." {
        return DEFAULT_PROJECT.to_string();
    }
    out
}

/// 会话目录构建（设计 v1.1 存储树）：
/// `<存储根>\<项目名|"默认会议">\<yyyymmdd>\<yyyymmdd-HHMMSS>\`
pub(crate) fn session_dir(root: &Path, project: &str, date: &str, id: &str) -> PathBuf {
    let proj = sanitize_component(project);
    root.join(proj).join(date).join(id)
}

/// 本地日期 yyyymmdd（纯函数：调用方从 local_now_parts 取值）
pub(crate) fn date_str(y: u16, m: u16, d: u16) -> String {
    format!("{y:04}{m:02}{d:02}")
}

/// 会话 id 形状 yyyymmdd-HHMMSS（与目录名同源）
pub(crate) fn stamp_str(y: u16, m: u16, d: u16, hh: u16, mm: u16, ss: u16) -> String {
    format!("{}-{hh:02}{mm:02}{ss:02}", date_str(y, m, d))
}

/// 本地当前时刻分解（GetLocalTime，已是本地时区）。失败字段全 0（调用方兜底）
pub(crate) fn local_now_parts() -> (u16, u16, u16, u16, u16, u16) {
    let mut st: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut st) };
    (st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond)
}

/// UNIX 秒（时钟回拨等异常回 0，elapsed 侧已 clamp）
pub(crate) fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// 原子写：同目录临时文件 + rename（Windows rename 覆盖已存在文件，
/// 与 backup 落盘同风格；防写一半崩溃留下半截 JSON/notes）
fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).map_err(|e| format!("写临时文件失败: {e}"))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("替换目标失败: {e}"))?;
    Ok(())
}

/// 会话落盘（meeting.json，每次状态变更/段落完成即写）
pub(crate) fn save_session_atomic(dir: &Path, s: &MeetingSession) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("创建会话目录失败: {e}"))?;
    atomic_write(&dir.join("meeting.json"), s.to_json().to_string().as_bytes())
}

/// 会话恢复（崩溃恢复源；文件缺失/解析失败一律 Err，调用方按无会话处理）
#[allow(dead_code)] // M4 崩溃恢复（启动检测未完结会话）接线后移除
pub(crate) fn load_session(dir: &Path) -> Result<MeetingSession, String> {
    let raw = std::fs::read_to_string(dir.join("meeting.json"))
        .map_err(|e| format!("读取 meeting.json 失败: {e}"))?;
    let v: Value = serde_json::from_str(&raw).map_err(|e| format!("meeting.json 解析失败: {e}"))?;
    MeetingSession::from_json(&v).ok_or_else(|| "meeting.json 字段缺失".to_string())
}

/// 手工记录落盘（notes.md，自包含可独立打开；meetingNotes 节流触发）
pub(crate) fn save_notes(dir: &Path, text: &str) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("创建会话目录失败: {e}"))?;
    atomic_write(&dir.join("notes.md"), text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session_at(start: i64) -> MeetingSession {
        MeetingSession::new(
            "20260909-101000".into(),
            "演示项目".into(),
            "周会".into(),
            vec!["张三".into()],
            start,
        )
    }

    /* ---------- 命名与目录 ---------- */

    #[test]
    fn chunk_name_pads_to_three() {
        assert_eq!(chunk_name(1), "chunk-001.wav");
        assert_eq!(chunk_name(42), "chunk-042.wav");
        assert_eq!(chunk_name(999), "chunk-999.wav");
        assert_eq!(chunk_name(1000), "chunk-1000.wav", "超位自然进位不截断");
    }

    #[test]
    fn sanitize_component_replaces_illegal_chars() {
        assert_eq!(sanitize_component("a/b\\c:d*e?f\"g<h>i|j"), "a_b_c_d_e_f_g_h_i_j");
        // 控制符同样替换；首尾空白去除
        assert_eq!(sanitize_component("  项目\u{0007}名  "), "项目_名");
        // 纯非法字符 → 全下划线（仍是合法目录名，不回退）
        assert_eq!(sanitize_component("///"), "___");
    }

    #[test]
    fn sanitize_component_empty_and_relative_fall_back() {
        assert_eq!(sanitize_component(""), DEFAULT_PROJECT);
        assert_eq!(sanitize_component("."), DEFAULT_PROJECT);
        assert_eq!(sanitize_component(".."), DEFAULT_PROJECT);
        // 结尾句点/空格清理后为空 → 回退
        assert_eq!(sanitize_component(" . "), DEFAULT_PROJECT);
    }

    #[test]
    fn sanitize_component_truncates_to_64_chars() {
        let long = "长".repeat(80);
        assert_eq!(sanitize_component(&long).chars().count(), 64);
    }

    #[test]
    fn session_dir_layout_with_project() {
        let dir = session_dir(Path::new(r"D:\meetings"), "智慧党建", "20260909", "20260909-101000");
        assert_eq!(
            dir,
            PathBuf::from(r"D:\meetings").join("智慧党建").join("20260909").join("20260909-101000")
        );
    }

    #[test]
    fn session_dir_empty_project_uses_default() {
        let dir = session_dir(Path::new(r"D:\meetings"), "", "20260909", "20260909-101000");
        assert_eq!(
            dir,
            PathBuf::from(r"D:\meetings").join(DEFAULT_PROJECT).join("20260909").join("20260909-101000")
        );
        // 非法字符项目名消毒后入树
        let dir2 = session_dir(Path::new(r"D:\m"), "a:b", "20260909", "20260909-101000");
        assert_eq!(dir2, PathBuf::from(r"D:\m").join("a_b").join("20260909").join("20260909-101000"));
    }

    #[test]
    fn date_and_stamp_shapes() {
        assert_eq!(date_str(2026, 9, 9), "20260909");
        assert_eq!(stamp_str(2026, 9, 9, 10, 0, 5), "20260909-100005");
    }

    /* ---------- 状态机 ---------- */

    #[test]
    fn start_from_idle_ok() {
        let mut s = MeetingSession {
            phase: Phase::Idle,
            ..session_at(0)
        };
        s.phase = Phase::Idle;
        assert_eq!(advance(&mut s, MeetingEv::Start, 100), MeetingOut::StateChanged(Phase::Recording));
        assert_eq!(s.phase, Phase::Recording);
        assert_eq!(s.started_unix, 100);
    }

    #[test]
    fn start_twice_rejected() {
        let mut s = session_at(0);
        assert!(matches!(advance(&mut s, MeetingEv::Start, 10), MeetingOut::Error(_)));
        assert_eq!(s.phase, Phase::Recording, "非法转移不改变状态");
    }

    #[test]
    fn pause_only_when_recording() {
        let mut s = session_at(100);
        assert_eq!(advance(&mut s, MeetingEv::Pause, 160), MeetingOut::StateChanged(Phase::Paused));
        assert_eq!(s.paused_at_unix, Some(160));
        // idle/paused 下再 pause 拒绝
        let mut idle = MeetingSession { phase: Phase::Idle, ..session_at(0) };
        assert!(matches!(advance(&mut idle, MeetingEv::Pause, 10), MeetingOut::Error(_)));
        assert!(matches!(advance(&mut s, MeetingEv::Pause, 200), MeetingOut::Error(_)));
    }

    #[test]
    fn resume_accumulates_paused_secs() {
        let mut s = session_at(100);
        advance(&mut s, MeetingEv::Pause, 160);
        assert_eq!(advance(&mut s, MeetingEv::Resume, 220), MeetingOut::StateChanged(Phase::Recording));
        assert_eq!(s.paused_total_secs, 60);
        assert_eq!(s.paused_at_unix, None);
        assert_eq!(s.elapsed_secs(300), 140, "elapsed 剔除暂停段");
    }

    #[test]
    fn elapsed_freezes_while_paused_and_clamps() {
        let mut s = session_at(100);
        advance(&mut s, MeetingEv::Pause, 160);
        assert_eq!(s.elapsed_secs(200), 60, "暂停中计时冻结在暂停起点");
        assert_eq!(s.elapsed_secs(150), 50, "now < paused_at 时钟异常收敛");
        assert_eq!(s.elapsed_secs(50), 0, "now < started 收敛为 0");
    }

    #[test]
    fn stop_then_finish_done() {
        let mut s = session_at(100);
        assert_eq!(advance(&mut s, MeetingEv::Stop, 200), MeetingOut::StateChanged(Phase::Stopping));
        assert_eq!(advance(&mut s, MeetingEv::Finish, 210), MeetingOut::StateChanged(Phase::Done));
        assert_eq!(s.ended_unix, Some(210));
        // done 后一切转移拒绝
        assert!(matches!(advance(&mut s, MeetingEv::Start, 300), MeetingOut::Error(_)));
    }

    #[test]
    fn stop_from_paused_ok_and_finishes_pause_segment() {
        let mut s = session_at(100);
        advance(&mut s, MeetingEv::Pause, 150);
        assert_eq!(advance(&mut s, MeetingEv::Stop, 260), MeetingOut::StateChanged(Phase::Stopping));
        assert_eq!(s.paused_total_secs, 110, "暂停中结束：末段暂停计入累计");
        assert_eq!(s.elapsed_secs(300), 90);
    }

    #[test]
    fn cancel_from_active_phases_ok() {
        for phase in [Phase::Recording, Phase::Paused, Phase::Stopping] {
            let mut s = MeetingSession { phase, ..session_at(100) };
            assert_eq!(advance(&mut s, MeetingEv::Cancel, 200), MeetingOut::StateChanged(Phase::Cancelled));
            assert_eq!(s.phase, Phase::Cancelled);
            assert_eq!(s.ended_unix, Some(200));
        }
        let mut idle = MeetingSession { phase: Phase::Idle, ..session_at(0) };
        assert!(matches!(advance(&mut idle, MeetingEv::Cancel, 10), MeetingOut::Error(_)));
    }

    /* ---------- 落盘与恢复 ---------- */

    #[test]
    fn session_json_roundtrip() {
        let mut s = session_at(100);
        advance(&mut s, MeetingEv::Pause, 150);
        let v = s.to_json();
        let back = MeetingSession::from_json(&v).unwrap();
        assert_eq!(back.id, s.id);
        assert_eq!(back.phase, Phase::Paused);
        assert_eq!(back.paused_at_unix, Some(150));
        assert_eq!(back.participants, vec!["张三".to_string()]);
    }

    #[test]
    fn session_json_corrupt_returns_none() {
        assert!(MeetingSession::from_json(&json!({})).is_none(), "缺 id/startedUnix 拒绝");
        // 未知 phase 回 Idle（调用方按无会话处理）
        let v = json!({ "id": "x", "startedUnix": 1, "phase": "bogus" });
        assert_eq!(MeetingSession::from_json(&v).unwrap().phase, Phase::Idle);
    }

    #[test]
    fn save_load_session_roundtrip_atomic() {
        let dir = std::env::temp_dir().join(format!("crabpad_meeting_ses_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut s = session_at(100);
        advance(&mut s, MeetingEv::Pause, 150);
        save_session_atomic(&dir, &s).unwrap();
        // 原子性：不留 .tmp 残留
        assert!(!dir.join("meeting.json.tmp").exists());
        let back = load_session(&dir).unwrap();
        assert_eq!(back.id, s.id);
        assert_eq!(back.phase, Phase::Paused);
        // 覆盖写（第二次保存替换旧内容）
        advance(&mut s, MeetingEv::Resume, 200);
        save_session_atomic(&dir, &s).unwrap();
        assert_eq!(load_session(&dir).unwrap().phase, Phase::Recording);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_session_missing_or_corrupt_errs() {
        let dir = std::env::temp_dir().join(format!("crabpad_meeting_miss_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(load_session(&dir).is_err());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("meeting.json"), "{broken").unwrap();
        assert!(load_session(&dir).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_notes_roundtrip_and_overwrite() {
        let dir = std::env::temp_dir().join(format!("crabpad_meeting_notes_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        save_notes(&dir, "# 周会\n- [00:10] ● 要点").unwrap();
        assert!(!dir.join("notes.md.tmp").exists());
        assert_eq!(
            std::fs::read_to_string(dir.join("notes.md")).unwrap(),
            "# 周会\n- [00:10] ● 要点"
        );
        save_notes(&dir, "覆盖内容").unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("notes.md")).unwrap(), "覆盖内容");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

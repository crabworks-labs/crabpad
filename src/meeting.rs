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

/// 转写段落（meeting.json transcripts 数组元素；与前端 TranscriptSegment 镜像）
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TranscriptPara {
    /// 段序号（会话内递增，前端列表 key / 去重）
    pub seq: u32,
    /// 说话人（M2 云端分离不启用则空串；M3 确认整理可改名）
    pub speaker: String,
    pub text: String,
    /// 段起始/结束秒（相对会议计时，来自切片时间窗）
    pub t0: i64,
    pub t1: i64,
    /// 识别成功（false = 重试后仍失败，前端显示「识别失败」可手动重转）
    pub ok: bool,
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
    /// 音频切片进度（M2 采集管线驱动）
    pub chunks_done: u32,
    pub chunks_total: u32,
    /// 已落盘切片数（chunk-NNN.wav 序号基准）
    pub chunk_seq: u32,
    /// 转写段落数组（逐段追加；崩溃恢复源的一部分）
    pub transcripts: Vec<TranscriptPara>,
    /// 最近一段转写文本（meetingStatus 增量对账用）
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
            chunk_seq: 0,
            transcripts: Vec::new(),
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
            "chunkSeq": self.chunk_seq,
            "transcripts": self.transcripts.iter().map(|p| json!({
                "seq": p.seq, "speaker": p.speaker, "text": p.text,
                "t0": p.t0, "t1": p.t1, "ok": p.ok,
            })).collect::<Vec<_>>(),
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
            chunk_seq: v.get("chunkSeq").and_then(Value::as_u64).unwrap_or(0) as u32,
            transcripts: v
                .get("transcripts")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|p| {
                            Some(TranscriptPara {
                                seq: p.get("seq").and_then(Value::as_u64)? as u32,
                                speaker: p.get("speaker").and_then(Value::as_str).unwrap_or("").to_string(),
                                text: p.get("text").and_then(Value::as_str)?.to_string(),
                                t0: p.get("t0").and_then(Value::as_i64)?,
                                t1: p.get("t1").and_then(Value::as_i64).unwrap_or(0),
                                ok: p.get("ok").and_then(Value::as_bool).unwrap_or(false),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default(),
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

/* ---------- 音频切片（P7-M2，设计 §2 ②） ---------- */

/// 采集格式常量（16kHz / 16bit / 单声道，WASAPI AUTOCONVERTPCM 目标格式）
pub(crate) const SAMPLE_RATE: u32 = 16_000;
/// 最短切片时长（秒，静音点未到也至少积累这么久）
pub(crate) const CHUNK_MIN_SECS: u32 = 30;
/// 强制切片时长（秒，持续说话不无限增长）
pub(crate) const CHUNK_MAX_SECS: u32 = 60;
/// 静音判定 RMS 阈值（i16 满幅 32768 的 ~1%，室内底噪之下、气声之上）
pub(crate) const SILENCE_RMS: f64 = 350.0;
/// 扫描窗口：1024 样本 ≈ 64ms（静音对齐粒度）
const WINDOW: usize = 1024;

/// 切片器产出：一段完整 PCM（i16 单声道）+ 会议计时起止秒
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ChunkOut {
    pub samples: Vec<i16>,
    pub t0: i64,
    pub t1: i64,
}

/// PCM 切片器：喂样本流，静音点对齐产出 30~60s 切片（纯函数，无 IO）。
/// 策略：64ms 窗扫 RMS——满 MIN 且遇静音窗 → 在窗起点切；满 MAX → 在窗终点强切；
/// 切片须含可听内容（自上次切片后出现过 ≥ 阈值窗口），纯静音缓冲在满 MIN 后
/// 静默排空（不发 ASR、不产生空段落，缓冲不随长时间静音无限增长）；
/// flush 把不足一片的余量整体产出（停止录音/最小化退出时收尾）。
#[derive(Debug)]
pub(crate) struct PcmChunker {
    buf: Vec<i16>,
    /// buf[0] 的绝对秒（已消费样本推算）
    start_secs: i64,
    /// 已消费（切出）总样本数
    consumed: u64,
    /// 自上次切片以来 buf 中出现过可听窗口（纯静音段不成片）
    audible: bool,
}

impl PcmChunker {
    pub(crate) fn new() -> PcmChunker {
        PcmChunker { buf: Vec::new(), start_secs: 0, consumed: 0, audible: false }
    }

    /// 喂入样本；积累出一个完整切片时返回（一次 feed 至多产出一片，余量续存）
    pub(crate) fn feed(&mut self, samples: &[i16]) -> Option<ChunkOut> {
        self.buf.extend_from_slice(samples);
        self.scan()
    }

    /// 停止录音/收尾：把剩余不足一片的 PCM 整体产出
    pub(crate) fn flush(&mut self) -> Option<ChunkOut> {
        if self.buf.is_empty() {
            return None;
        }
        let n = self.buf.len();
        let samples = self.buf.drain(..n).collect::<Vec<_>>();
        Some(self.take(n, samples))
    }

    fn scan(&mut self) -> Option<ChunkOut> {
        let min = CHUNK_MIN_SECS as usize;
        let max = CHUNK_MAX_SECS as usize;
        let mut pos = 0usize;
        while pos + WINDOW <= self.buf.len() {
            let window_end = pos + WINDOW;
            let elapsed = (self.consumed as usize + window_end) / SAMPLE_RATE as usize;
            let loud = rms(&self.buf[pos..window_end]) >= SILENCE_RMS;
            if loud {
                self.audible = true;
            } else if elapsed >= min {
                if self.audible {
                    // 静音点对齐：可听内容已满 MIN，在静音窗起点成片
                    let samples = self.buf.drain(..pos).collect::<Vec<_>>();
                    return Some(self.take(pos, samples));
                }
                // 纯静音（不成片）：静默排空到静音窗终点，缓冲不无限增长
                self.buf.drain(..window_end);
                self.consumed += window_end as u64;
                self.start_secs = (self.consumed / SAMPLE_RATE as u64) as i64;
                pos = 0;
                continue;
            }
            if elapsed >= max {
                let samples = self.buf.drain(..window_end).collect::<Vec<_>>();
                return Some(self.take(window_end, samples));
            }
            pos = window_end;
        }
        None
    }

    fn take(&mut self, n: usize, samples: Vec<i16>) -> ChunkOut {
        let t0 = self.start_secs;
        self.consumed += n as u64;
        self.start_secs = (self.consumed / SAMPLE_RATE as u64) as i64;
        self.audible = false;
        ChunkOut { samples, t0, t1: self.start_secs }
    }
}

/// 窗口 RMS（i16 → f64 均方根）
fn rms(samples: &[i16]) -> f64 {
    let sum: f64 = samples.iter().map(|&s| (s as f64) * (s as f64)).sum();
    (sum / samples.len().max(1) as f64).sqrt()
}

/// PCM（16k/16bit/mono i16 LE）→ WAV 文件字节（44 字节标准头，ASR 上传直接用）
pub(crate) fn build_wav(pcm: &[u8]) -> Vec<u8> {
    let byte_rate = SAMPLE_RATE * 2; // mono 16bit
    let mut out = Vec::with_capacity(44 + pcm.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(pcm);
    out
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

    /* ---------- P7-M2：转写段落 / 切片器 / WAV ---------- */

    fn seg(seq: u32) -> TranscriptPara {
        TranscriptPara { seq, speaker: "张三".into(), text: format!("第{seq}段"), t0: seq as i64 * 30, t1: seq as i64 * 30 + 30, ok: true }
    }

    #[test]
    fn transcripts_roundtrip_via_session_json() {
        let mut s = session_at(100);
        s.transcripts = vec![seg(1), TranscriptPara { ok: false, text: "识别失败段".into(), speaker: String::new(), ..seg(2) }];
        let back = MeetingSession::from_json(&s.to_json()).unwrap();
        assert_eq!(back.transcripts.len(), 2);
        assert_eq!(back.transcripts[0].text, "第1段");
        assert!(back.transcripts[1].speaker.is_empty());
        assert!(!back.transcripts[1].ok, "失败标记往返保留");
        // 旧版 meeting.json（无 transcripts 键）容忍为空
        let legacy = json!({ "id": "x", "startedUnix": 1 });
        assert!(MeetingSession::from_json(&legacy).unwrap().transcripts.is_empty());
    }

    fn loud(n: usize) -> Vec<i16> {
        (0..n).map(|i| if (i / 1024) % 2 == 0 { 8000 } else { -8000 }).collect()
    }
    fn silence(n: usize) -> Vec<i16> {
        vec![0i16; n]
    }

    #[test]
    fn chunker_silence_aligned_cut_after_min() {
        let sr = SAMPLE_RATE as usize;
        let mut c = PcmChunker::new();
        // 31s 说话 + 1s 静音：满 MIN 后遇静音窗 → 切出 ~31s
        let mut all = loud(31 * sr);
        all.extend_from_slice(&silence(sr));
        let chunk = c.feed(&all).expect("满 MIN + 静音应产出切片");
        assert!(chunk.t1 >= CHUNK_MIN_SECS as i64, "切片应达到最短时长");
        assert!(chunk.t1 <= (CHUNK_MIN_SECS + 2) as i64, "静音对齐不显著超时");
        assert_eq!(chunk.t0, 0);
        // 余量（剩余静音）不产出
        assert!(c.feed(&[]).is_none());
    }

    #[test]
    fn chunker_force_cut_at_max_when_continuous_speech() {
        let sr = SAMPLE_RATE as usize;
        let mut c = PcmChunker::new();
        // 65s 持续说话：MAX 强切
        let chunk = c.feed(&loud(65 * sr)).expect("持续说话应在 MAX 处强切");
        assert!((chunk.t1 - chunk.t0) >= CHUNK_MAX_SECS as i64, "强切时长达 MAX");
        // 剩余 5s 说话在 flush 产出
        let rest = c.flush().expect("flush 产出余量");
        assert_eq!(rest.t0, chunk.t1, "时间轴连续");
        assert_eq!(rest.t1, 65, "收尾到秒");
    }

    #[test]
    fn chunker_short_flush_keeps_partial() {
        let mut c = PcmChunker::new();
        assert!(c.feed(&loud(5 * SAMPLE_RATE as usize)).is_none(), "未满 MIN 不产出");
        let partial = c.flush().expect("flush 产出未满片余量");
        assert_eq!(partial.t0, 0);
        assert_eq!(partial.t1, 5);
        // 空会话 flush 无产出
        let mut empty = PcmChunker::new();
        assert!(empty.flush().is_none());
    }

    #[test]
    fn wav_header_standard_layout() {
        let pcm = [0x01u8, 0x02, 0x03, 0x04];
        let wav = build_wav(&pcm);
        assert_eq!(wav.len(), 44 + 4);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[12..16], b"fmt ");
        // PCM / mono / 16k / 字节率 32000 / 块对齐 2 / 16bit
        assert_eq!(u16::from_le_bytes([wav[20], wav[21]]), 1);
        assert_eq!(u16::from_le_bytes([wav[22], wav[23]]), 1);
        assert_eq!(u32::from_le_bytes([wav[24], wav[25], wav[26], wav[27]]), SAMPLE_RATE);
        assert_eq!(u32::from_le_bytes([wav[28], wav[29], wav[30], wav[31]]), SAMPLE_RATE * 2);
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(u32::from_le_bytes([wav[40], wav[41], wav[42], wav[43]]), 4);
    }
}

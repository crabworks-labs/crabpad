//! 会议纪要宿主管线（M1 骨架，设计规格 docs/superpowers/specs/2026-09-09-meeting-minutes-design.md）。
//! 职责：状态机（idle → recording ⇄ paused → stopping → done / cancelled）、
//! 会话目录构建（<存储根>\<项目名|"默认会议">\<yyyymmdd>\<yyyymmdd-HHMMSS>\）、
//! meeting.json / notes.md 原子读写。纯函数可测，时间显式注入。
//! WASAPI 采集 / ASR 转写 / LLM 总结为 M2+ 范围；meetingRecordOn/Off 在 M1 仅作
//! 开关预留（桥层回 ok，不建采集线程）。

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

/// 无项目名时会话归入的目录名（设计 v1.1：项目/日期目录树的回退层）
pub(crate) const DEFAULT_PROJECT: &str = "默认会议";

/// 会话阶段（与前端 meeting store / protocol.ts 字符串严格镜像）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    /// 尚未开始的草稿会议；不启动计时、录音或 ASR。
    Draft,
    /// 无会话（旧格式兼容）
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
            Phase::Draft => "draft",
            Phase::Idle => "idle",
            Phase::Recording => "recording",
            Phase::Paused => "paused",
            Phase::Stopping => "stopping",
            Phase::Done => "done",
            Phase::Cancelled => "cancelled",
        }
    }

    /// 落盘/恢复解析（未知值回 Idle，调用方视为无会话）
    pub(crate) fn from_str(s: &str) -> Phase {
        match s {
            "draft" => Phase::Draft,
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
    /// LLM 译文（会议详情段级「翻译」产物；None = 未翻译。旧文件无此键 = None）
    pub translation: Option<String>,
}

impl TranscriptPara {
    /// 序列化单点：meeting.json transcripts / status·open 回包 / transcript 事件载荷同形状
    pub(crate) fn to_json(&self) -> Value {
        let mut v = json!({
            "seq": self.seq, "speaker": self.speaker, "text": self.text,
            "t0": self.t0, "t1": self.t1, "ok": self.ok,
        });
        if let Some(t) = self.translation.as_deref() {
            v["translation"] = Value::String(t.to_string());
        }
        v
    }
}

/// 崩溃恢复重转判定（纯函数）：该 seq 尚无段落，或仅有失败占位段（ok=false）——
/// 失败段此前被当作已完成、恢复后永不重转（P1 修复）；手动补记后 ok=true 不再重转
pub(crate) fn transcript_needs_retranscribe(s: &MeetingSession, seq: u32) -> bool {
    !s.transcripts.iter().any(|p| p.seq == seq && p.ok)
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Participant {
    pub name: String,
    pub organization: String,
    pub title: String,
    pub contact: String,
}

pub(crate) fn participant(name: String) -> Participant {
    Participant {
        name,
        organization: String::new(),
        title: String::new(),
        contact: String::new(),
    }
}

impl Participant {
    fn from_json(v: &Value) -> Option<Self> {
        if let Some(name) = v.as_str() {
            return Some(Self {
                name: name.to_string(),
                organization: String::new(),
                title: String::new(),
                contact: String::new(),
            });
        }
        Some(Self {
            name: v.get("name")?.as_str()?.to_string(),
            organization: v
                .get("organization")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            title: v
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            contact: v
                .get("contact")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        })
    }
    pub(crate) fn to_json(&self) -> Value {
        json!({"name": self.name, "organization": self.organization, "title": self.title, "contact": self.contact})
    }
}

#[derive(Clone, Debug)]
pub(crate) struct MeetingSession {
    /// 会话 id = 目录名 = yyyymmdd-HHMMSS（本地时间，建会瞬间）
    pub id: String,
    /// 所属项目（已消毒目录名；空 = 默认会议）
    pub project: String,
    pub title: String,
    pub participants: Vec<Participant>,
    pub phase: Phase,
    /// 会话创建时刻（UNIX 秒）；草稿启动后保持不变。
    pub created_at: i64,
    /// 会议实际开始时刻（UNIX 秒；计时起点）。旧文件缺 createdAt 时同时作为创建时刻。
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
            participants: participants
                .into_iter()
                .map(|name| Participant {
                    name,
                    organization: String::new(),
                    title: String::new(),
                    contact: String::new(),
                })
                .collect(),
            phase: Phase::Recording,
            created_at: started_unix,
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

    pub(crate) fn create_draft(
        id: String,
        project: String,
        title: String,
        participants: Vec<Participant>,
        started_unix: i64,
    ) -> MeetingSession {
        let mut s = Self::new(id, project, title, Vec::new(), started_unix);
        s.participants = participants;
        s.phase = Phase::Draft;
        s
    }

    pub(crate) fn start_draft(&mut self, now_unix: i64) -> bool {
        if self.phase != Phase::Draft {
            return false;
        }
        self.started_unix = now_unix;
        self.phase = Phase::Recording;
        true
    }
    /// 会议已计时秒数（暂停段剔除；未开始/已结束按端点收敛）
    pub(crate) fn elapsed_secs(&self, now_unix: i64) -> i64 {
        if self.phase == Phase::Draft {
            return 0;
        }
        let cur_pause = self.paused_at_unix.map_or(0, |at| (now_unix - at).max(0));
        (now_unix - self.started_unix - self.paused_total_secs - cur_pause).max(0)
    }

    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "project": self.project,
            "title": self.title,
            "participants": self.participants.iter().map(Participant::to_json).collect::<Vec<_>>(),
            "phase": self.phase.as_str(),
            "createdAt": self.created_at,
            "startedUnix": self.started_unix,
            "endedUnix": self.ended_unix,
            "pausedTotalSecs": self.paused_total_secs,
            "pausedAtUnix": self.paused_at_unix,
            "chunksDone": self.chunks_done,
            "chunksTotal": self.chunks_total,
            "chunkSeq": self.chunk_seq,
            "transcripts": self.transcripts.iter().map(TranscriptPara::to_json).collect::<Vec<_>>(),
            "lastTranscript": self.last_transcript,
        })
    }

    fn from_json(v: &Value) -> Option<MeetingSession> {
        let str_at = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        Some(MeetingSession {
            id: str_at("id")?,
            project: str_at("project").unwrap_or_default(),
            title: str_at("title").unwrap_or_default(),
            participants: v
                .get("participants")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Participant::from_json).collect())
                .unwrap_or_default(),
            phase: Phase::from_str(str_at("phase").as_deref().unwrap_or("idle")),
            created_at: v
                .get("createdAt")
                .and_then(Value::as_i64)
                .or_else(|| v.get("startedUnix").and_then(Value::as_i64))?,
            started_unix: v.get("startedUnix").and_then(Value::as_i64)?,
            ended_unix: v.get("endedUnix").and_then(Value::as_i64),
            paused_total_secs: v
                .get("pausedTotalSecs")
                .and_then(Value::as_i64)
                .unwrap_or(0),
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
                                speaker: p
                                    .get("speaker")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_string(),
                                text: p.get("text").and_then(Value::as_str)?.to_string(),
                                t0: p.get("t0").and_then(Value::as_i64)?,
                                t1: p.get("t1").and_then(Value::as_i64).unwrap_or(0),
                                ok: p.get("ok").and_then(Value::as_bool).unwrap_or(false),
                                translation: p
                                    .get("translation")
                                    .and_then(Value::as_str)
                                    .map(str::to_string),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default(),
            last_transcript: str_at("lastTranscript"),
        })
    }
}

pub(crate) fn can_start_recording_pipeline(phase: Phase) -> bool {
    phase == Phase::Recording
}

/// 状态机转移（纯函数）：合法转移改写会话并回 StateChanged，否则 Error（会话不动）
pub(crate) fn advance(s: &mut MeetingSession, ev: MeetingEv, now_unix: i64) -> MeetingOut {
    match (ev, s.phase) {
        (MeetingEv::Start, Phase::Idle) | (MeetingEv::Start, Phase::Draft) => {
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
        (ev, p) => MeetingOut::Error(format!("状态机拒绝 {} 于 {} 阶段", ev_name(ev), p.as_str())),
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
pub(crate) fn chunk_name(index: u32) -> String {
    format!("chunk-{index:03}.wav")
}

/// 切片文件名 → 序号（崩溃恢复重转用）；严格匹配自身产出的 chunk-NNN.wav 命名
pub(crate) fn parse_chunk_seq(name: &str) -> Option<u32> {
    let rest = name.strip_prefix("chunk-")?.strip_suffix(".wav")?;
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    rest.parse::<u32>().ok()
}

/// 完整录音合并文件名（会议详情「总录音回放」；回放通道保留名——
/// parse_chunk_seq 不匹配，不污染 meeting_recordings 枚举与切片进度账目）
pub(crate) const FULL_RECORDING_NAME: &str = "recording-full.wav";
/// 合并 PCM 载荷上限（16k/16bit/mono ≈ 2.3 小时）：防异常目录撑爆内存
const FULL_RECORDING_MAX_PCM: u64 = 256 * 1024 * 1024;

/// 会话目录切片合并为完整录音：按序号拼接各 chunk-NNN.wav 的 PCM 载荷，
/// 重写 44 字节规范头（16k/16bit/mono 同构，纯数据拼接无重采样）。已存在且
/// 载荷总量一致直接复用缓存（续录补片后总量变化自动重建）；无切片/切片头
/// 畸形/超限 → Err。合并产物落在会话目录内，随目录整体迁移/删除。
pub(crate) fn merge_full_recording(dir: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
    let mut chunks: Vec<(u32, std::path::PathBuf)> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            parse_chunk_seq(&name).map(|seq| (seq, e.path()))
        })
        .collect();
    if chunks.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "会话目录无录音切片",
        ));
    }
    chunks.sort_unstable_by_key(|(seq, _)| *seq);

    // 先按文件大小累计载荷总量（缓存复用判定 + 超限早退），再读内容拼接
    let mut total_pcm: u64 = 0;
    for (_, path) in &chunks {
        let len = std::fs::metadata(path)?.len();
        if len < 44 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "切片文件头不完整",
            ));
        }
        total_pcm += len - 44;
        if total_pcm > FULL_RECORDING_MAX_PCM {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "录音过大，不予合并",
            ));
        }
    }
    let out = dir.join(FULL_RECORDING_NAME);
    if let Ok(meta) = std::fs::metadata(&out) {
        if meta.len() == 44 + total_pcm {
            return Ok(out); // 切片集合未变：复用已合并产物
        }
    }

    let mut pcm = Vec::with_capacity(total_pcm as usize);
    for (i, (_, path)) in chunks.iter().enumerate() {
        let bytes = std::fs::read(path)?;
        // 每片都须是本宿主 build_wav 产物的规范 44 字节头（畸形即拒，不静默跳过——
        // 拼进去的时长错位比整体失败更难排查）
        if bytes.len() < 44 || wav_duration_ms(&bytes).is_none() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("切片 {} 头异常", chunks[i].0),
            ));
        }
        pcm.extend_from_slice(&bytes[44..]);
    }
    // tmp + rename 原子替换（并发合并由调用方 busy 门控，不在此竞态兜底）
    let tmp = dir.join(format!("{FULL_RECORDING_NAME}.tmp"));
    std::fs::write(&tmp, build_wav(&pcm))?;
    std::fs::rename(&tmp, &out)?;
    Ok(out)
}

/// 目录名消毒：Windows 非法字符 `\/:*?"<>|` 与控制符替换为下划线、去首尾空白，
/// 截断 64 字符（字符级，防多字节截半）；空/纯非法 → 默认项目名。
/// 另挡 `.`/`..`（相对路径语义）与保留名收尾的句点空格
pub(crate) fn sanitize_component(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|'
                if c.is_ascii_graphic() || c == ' ' =>
            {
                '_'
            }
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
/// id 为空 = 返回场次父目录本身。不得用 `join("")` 拼——空段会产生尾随分隔符，
/// `parent()` 把日期层当文件名剥掉（回归教训：会话目录落成两级、列表/恢复扫描全空）
pub(crate) fn session_dir(root: &Path, project: &str, date: &str, id: &str) -> PathBuf {
    let proj = sanitize_component(project);
    let dir = root.join(proj).join(date);
    if id.is_empty() {
        dir
    } else {
        dir.join(id)
    }
}

/// Allocate a session directory exclusively. `create_dir` is the authoritative
/// race-free allocation; collisions advance through stable numeric suffixes.
pub(crate) fn allocate_session_dir(
    root: &Path,
    project: &str,
    date: &str,
    id: &str,
) -> Result<(PathBuf, String), String> {
    let parent = session_dir(root, project, date, "");
    std::fs::create_dir_all(&parent).map_err(|e| format!("创建会议日期目录失败: {e}"))?;
    for n in 1..1000u32 {
        let candidate_id = if n == 1 {
            id.to_string()
        } else {
            format!("{id}-{n}")
        };
        let candidate = parent.join(&candidate_id);
        match std::fs::create_dir(&candidate) {
            Ok(()) => return Ok((candidate, candidate_id)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("创建会话目录失败: {e}")),
        }
    }
    Err("无法分配唯一会议目录".into())
}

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
    (
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond,
    )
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
    atomic_write(
        &dir.join("meeting.json"),
        s.to_json().to_string().as_bytes(),
    )
}

/// 会话恢复（崩溃恢复源；文件缺失/解析失败一律 Err，调用方按无会话处理）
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

/// 纪要落盘（minutes.md，M3；LLM 成功或兜底模板产物，覆盖式重生成）
pub(crate) fn save_minutes(dir: &Path, markdown: &str) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("创建会话目录失败: {e}"))?;
    atomic_write(&dir.join("minutes.md"), markdown.as_bytes())
}

/* ---------- 音频切片（P7-M2，设计 §2 ②） ---------- */

/// 采集格式常量（16kHz / 16bit / 单声道，WASAPI AUTOCONVERTPCM 目标格式）
pub(crate) const SAMPLE_RATE: u32 = 16_000;
/// 最短切片时长（秒，静音点未到也至少积累这么久）。P7-M6 准流式：
/// 30→15s（配合 60→30s 强切）把首字延迟从 ~35-70s 压到 ~20-35s——旧节奏
/// 配整段解码引擎观感「转写不出字」；base 量化模型 CPU 解 15s 片 2~5s 可跟上实时
pub(crate) const CHUNK_MIN_SECS: u32 = 15;
/// 强制切片时长（秒，持续说话不无限增长）
pub(crate) const CHUNK_MAX_SECS: u32 = 30;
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
    /// 会议时间轴锚点（开麦时的全局 elapsed 秒；t0/t1 = anchor + 流内相对秒。
    /// 恢复会话续录从 0 重计会与崩溃前段落区间重叠）
    anchor: i64,
    /// buf[0] 的流内相对秒（已消费样本推算）
    start_secs: i64,
    /// 已消费（切出）总样本数
    consumed: u64,
    /// 自上次切片以来 buf 中出现过可听窗口（纯静音段不成片）
    audible: bool,
}

impl PcmChunker {
    /// 以会议计时锚点启动（恢复会话续录：新切片时间轴接续全局 elapsed）
    pub(crate) fn with_start_secs(secs: i64) -> PcmChunker {
        PcmChunker {
            buf: Vec::new(),
            anchor: secs.max(0),
            start_secs: 0,
            consumed: 0,
            audible: false,
        }
    }

    /// 喂入样本；积累出一个完整切片时返回（一次 feed 至多产出一片，余量续存）
    pub(crate) fn feed(&mut self, samples: &[i16]) -> Option<ChunkOut> {
        self.buf.extend_from_slice(samples);
        self.scan()
    }

    /// 停止录音/收尾：把剩余不足一片的 PCM 整体产出。
    /// 纯静音余量不成片静默丢弃（30s 切片后的静音残尾每次 flush 都会产生，
    /// 无 audible 判定会吐出成串 64ms~数秒的碎渣片——回归：772 片洪泛挂起 UI）。
    /// 先扫一遍余量补置 audible：scan() 产出即返回，切走前段后 buf 剩余的
    /// loud 窗本轮未扫，直接 flush 会误判纯静音丢弃说话尾巴。
    pub(crate) fn flush(&mut self) -> Option<ChunkOut> {
        if !self.buf.is_empty() {
            let buf_len = self.buf.len();
            for pos in (0..buf_len / WINDOW * WINDOW).step_by(WINDOW) {
                if rms(&self.buf[pos..pos + WINDOW]) >= SILENCE_RMS {
                    self.audible = true;
                    break;
                }
            }
        }
        if self.buf.is_empty() || !self.audible {
            self.buf.clear();
            return None;
        }
        let n = self.buf.len();
        let samples = self.buf.drain(..n).collect::<Vec<_>>();
        Some(self.take(n, samples))
    }

    fn scan(&mut self) -> Option<ChunkOut> {
        let min = CHUNK_MIN_SECS * SAMPLE_RATE as u32;
        let max = CHUNK_MAX_SECS * SAMPLE_RATE as u32;
        let mut pos = 0usize;
        while pos + WINDOW <= self.buf.len() {
            let window_end = pos + WINDOW;
            // 切片时长按本片 buf 内积累量计（buf[0] 恒为本片起点：静音排空随时
            // 丢弃前段、成片随时切走前段）。禁止用全局 consumed 判 MIN/MAX——
            // 排空只前移窗口，全局秒数早已满 MIN，会把 64ms 碎余量切成片
            // （回归教训：一次 3 分钟会议产出 772 个 0.1s 碎片，事件洪泛挂起 UI）
            let slice_len = pos + WINDOW;
            let loud = rms(&self.buf[pos..window_end]) >= SILENCE_RMS;
            if loud {
                self.audible = true;
            } else if slice_len >= min as usize {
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
            if slice_len >= max as usize {
                let samples = self.buf.drain(..window_end).collect::<Vec<_>>();
                return Some(self.take(window_end, samples));
            }
            pos = window_end;
        }
        None
    }

    fn take(&mut self, n: usize, samples: Vec<i16>) -> ChunkOut {
        let t0 = self.anchor + self.start_secs;
        self.consumed += n as u64;
        self.start_secs = (self.consumed / SAMPLE_RATE as u64) as i64;
        self.audible = false;
        ChunkOut {
            samples,
            t0,
            t1: self.anchor + self.start_secs,
        }
    }
}

/// 窗口 RMS（i16 → f64 均方根）
pub(crate) fn rms(samples: &[i16]) -> f64 {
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

/* ---------- 纪要产出（P7-M3，设计 §6） ---------- */

/// 转写原文纯文本（附录 B / LLM 双源输入）：`> [MM:SS] 说话人: 内容` 逐行
pub(crate) fn transcript_plain(s: &MeetingSession) -> String {
    let mut out = String::new();
    for p in &s.transcripts {
        if p.text.is_empty() {
            continue;
        }
        let speaker = if p.speaker.is_empty() {
            "?"
        } else {
            &p.speaker
        };
        out.push_str(&format!(
            "> [{}] {}: {}
",
            format_mmss(p.t0),
            speaker,
            p.text
        ));
    }
    if out.is_empty() {
        out.push_str(
            "（本次会议无转写内容）
",
        );
    }
    out
}

/// 参会人顿号串（纪要头信息用）
fn participants_line(s: &MeetingSession) -> String {
    if s.participants.is_empty() {
        "（未填写）".to_string()
    } else {
        s.participants
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>()
            .join("、")
    }
}

/// 会议时间行：id（yyyymmdd-HHMMSS）拆日期时间 + 时长；畸形 id（崩溃恢复脏数据）
/// 不按字节切片 panic——回退原样展示，仅丢时长
fn time_line(s: &MeetingSession) -> String {
    let secs = s.elapsed_secs(s.ended_unix.unwrap_or_else(now_unix));
    let (h, r) = (secs / 3600, secs % 3600);
    let dur = if h > 0 {
        format!("{h}小时{:02}分", r / 60)
    } else {
        format!("{}分", r / 60)
    };
    let b = s.id.as_bytes();
    let valid = s.id.len() == 15
        && b[8] == b'-'
        && s.id[..8].bytes().all(|c| c.is_ascii_digit())
        && s.id[9..].bytes().all(|c| c.is_ascii_digit());
    if !valid {
        return format!("{}（时长 {}）", s.id, dur);
    }
    format!(
        "{}-{}-{} {}:{}:{}（时长 {}）",
        &s.id[0..4],
        &s.id[4..6],
        &s.id[6..8],
        &s.id[9..11],
        &s.id[11..13],
        &s.id[13..15],
        dur
    )
}

/// 纪要标题行（主题缺省 = 项目名 + 会议）
pub(crate) fn minutes_title(s: &MeetingSession) -> String {
    if s.title.trim().is_empty() {
        format!("{}会议", s.project)
    } else {
        s.title.trim().to_string()
    }
}

/// LLM 双源合并 prompt（设计 §6：正文优先手工记录——人工判断更准、已是结构化要点，
/// 转写用于补充遗漏与引述；两附录分列，Granola 模式：笔记为纲、转写为证）
/// 超长材料截断（纯函数）：保留头 2/3 + 尾 1/3，中段以省略标注替代——
/// 数小时会议全量转写拼入单条消息会超模型上下文直接 4xx（P1 修复）
pub(crate) fn clamp_prompt_text(input: &str, max_chars: usize) -> String {
    let total = input.chars().count();
    if total <= max_chars {
        return input.to_string();
    }
    let head = max_chars * 2 / 3;
    let tail = max_chars - head;
    let head_s: String = input.chars().take(head).collect();
    let tail_s: String = input.chars().skip(total - tail).collect();
    format!(
        "{head_s}

……（中间省略约 {} 字，完整原文见会话目录 meeting.json / notes.md）……

{tail_s}",
        total - max_chars
    )
}

/// minutes_prompt 的可注入形态（normalize 供单测对照）
pub(crate) fn minutes_prompt_with(s: &MeetingSession, notes: &str, normalize: bool) -> String {
    let notes = clamp_prompt_text(notes, 20_000);
    let transcript = clamp_prompt_text(&transcript_plain(s), 60_000);
    let normalize_rule = if normalize {
        "（语言规范：转写中若含方言表达或外语内容，正文一律转写为规范普通话书面语；外语内容翻译为中文；人名、机构名、专有名词与 [MM:SS] 时间戳原样保留。附录 B 仍放转写原文）
"
    } else {
        ""
    };
    format!(
        "你是专业的会议纪要整理助手。请把下面两份原始材料整理成结构化会议纪要，严格按以下 Markdown 结构输出（不要输出结构之外的说明）：

# 会议标题
- 时间：（会议时间与时长）
- 参会人：……
## 一、议题与讨论
（按议题聚合：正文优先采纳【手工记录】——人工判断更准、已是结构化要点，用【转写原文】的引述补充细节，关键结论标注说话人与 [MM:SS] 时间戳）
## 二、会议结论
（逐条列出明确结论；没有则写「本次会议未形成明确结论」）
## 三、待办事项
（Markdown 表格：| 事项 | 责任人 | 期限 |；没有待办写「无」）
## 附录 A：手工记录原文
（原样放入手工记录）
## 附录 B：转写原文
（原样放入转写）

{}【会议信息】
主题：{}
项目：{}
参会人：{}

【手工记录】
{}

【转写原文】
{}",
        normalize_rule,
        minutes_title(s),
        s.project,
        participants_line(s),
        if notes.trim().is_empty() { "（手工记录为空）" } else { notes.trim() },
        transcript,
    )
}

/// 段级翻译 prompt（纯函数）：只输出译文，保留人名/数字/专名
pub(crate) fn translate_prompt(text: &str, target_lang: &str) -> String {
    let target = if target_lang == "en" { "英文" } else { "简体中文" };
    format!(
        "你是会议转写翻译助手。请把下面的会议发言转写文本翻译成{target}，只输出译文本身，不要任何解释、引号或前后缀；保留人名、数字与专有名词；口语语序可适当理顺：

{}",
        clamp_prompt_text(text, 8_000)
    )
}

/// LLM 产出规范化（M3）：强约束结构补全——缺失的结论/待办/双附录段按模板补占位，
/// 附录 A/B 以会话真实材料覆盖重建（LLM 丢页/篡改附录时保住原文献真），正文取 LLM 输出。
/// 头部元信息（标题/时间/参会人）按会话权威值重建，仅保留 LLM 正文。
pub(crate) fn complete_minutes(s: &MeetingSession, notes: &str, llm: &str) -> String {
    // 附录 A/B（含变体空格）从 LLM 输出中摘除——原文由本函数重建；
    // 顶部 H1 标题同样摘除（头部由会话权威重建，防双 H1）
    let mut body = String::new();
    for line in llm.lines() {
        let t = line.trim();
        if t.starts_with("## 附录") || (t.starts_with("## ") && t.contains("附录")) {
            break;
        }
        if t.starts_with("# ") && body.trim().is_empty() {
            continue;
        }
        body.push_str(line);
        body.push('\n');
    }
    // LLM 若未输出任何小节标题，视为纯正文，置于议题区之后；正文为空（未配置/空响应）
    // 时议题区引手工记录原文，保证结构可用
    let body_trim = body.trim();
    let (body_final, has_sections) = if body_trim.is_empty() {
        (notes.trim(), false)
    } else {
        (body_trim, llm.contains("## "))
    };
    let sections = if has_sections {
        body_trim.to_string()
    } else {
        format!("## 一、议题与讨论\n\n{body_final}\n")
    };
    let mut out = String::new();
    out.push_str(&format!(
        "# {}\n- 时间：{}\n- 地点：（未记录）\n- 参会人：{}\n- 记录人：（未记录）\n\n",
        minutes_title(s),
        time_line(s),
        participants_line(s),
    ));
    out.push_str(sections.trim_end());
    out.push('\n');
    if !out.contains("## 二、会议结论") {
        out.push_str("\n## 二、会议结论\n\n（本次会议未形成明确结论）\n");
    }
    if !out.contains("## 三、待办事项") {
        out.push_str("\n## 三、待办事项\n\n| 事项 | 责任人 | 期限 |\n|---|---|---|\n| 无 | | |\n");
    }
    out.push_str("\n## 附录 A：手工记录原文\n\n");
    if notes.trim().is_empty() {
        out.push_str("（本次会议无手工记录）\n");
    } else {
        out.push_str(notes.trim());
        out.push('\n');
    }
    out.push_str("\n## 附录 B：转写原文\n\n");
    out.push_str(&transcript_plain(s));
    out
}

/// 转写段确认整理（设计 §1 Otter 对标）：按 seq 改说话人/文本；人工确认后
/// ok 置 true（失败占位段修正后不再挂失败徽标）；seq 未命中返回 false
pub(crate) fn update_transcript(
    s: &mut MeetingSession,
    seq: u32,
    speaker: &str,
    text: &str,
) -> bool {
    for p in &mut s.transcripts {
        if p.seq == seq {
            p.speaker = speaker.to_string();
            p.text = text.to_string();
            p.ok = true;
            // 正文被人工改写后旧译文失效，清空待重新翻译
            p.translation = None;
            return true;
        }
    }
    false
}

/// 秒 → [MM:SS]（≥1h 进 H:MM:SS；与前端 formatMMSS 同形）
pub(crate) fn format_mmss(total: i64) -> String {
    let secs = total.max(0);
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let ss = secs % 60;
    if h > 0 {
        format!("{h}:{:02}:{:02}", m, ss)
    } else {
        format!("{:02}:{:02}", m, ss)
    }
}

/* ---------- 崩溃恢复（P7-M4，设计 §7） ---------- */

/// 扫描上限（未完结会话数）：多根聚合排序后统一截断。
const RECOVERY_SCAN_MAX_SESSIONS: usize = 64;

/// WAV 时长毫秒（崩溃恢复重转用）：仅认本宿主 build_wav 产物的规范 44 字节头
/// （16k/16bit/mono = 32000 B/s）；畸形/截断返回 None（调用方跳过该切片）
pub(crate) fn wav_duration_ms(bytes: &[u8]) -> Option<i64> {
    if bytes.len() < 44 || &bytes[36..40] != b"data" {
        return None;
    }
    let data = u32::from_le_bytes([bytes[40], bytes[41], bytes[42], bytes[43]]) as i64;
    if data <= 0 || data as usize > bytes.len() - 44 {
        return None;
    }
    Some(data * 1000 / 32000)
}

/// Exact authoritative-file lookup used by commands that address one meeting.
/// Unlike recovery discovery, this deliberately has no 16-session result cap.
pub(crate) fn find_session_by_id(root: &Path, id: &str) -> Option<(PathBuf, MeetingSession)> {
    let projects = std::fs::read_dir(root).ok()?;
    for project in projects.flatten().filter(dir_without_reparse) {
        let Ok(dates) = std::fs::read_dir(project.path()) else {
            continue;
        };
        for date in dates.flatten().filter(dir_without_reparse) {
            let Ok(sessions) = std::fs::read_dir(date.path()) else {
                continue;
            };
            for dir in sessions.flatten().filter(dir_without_reparse) {
                let Ok(session) = load_session(&dir.path()) else {
                    continue;
                };
                if session.id == id {
                    return Some((dir.path(), session));
                }
            }
        }
    }
    None
}

pub(crate) fn prepare_start_draft(
    current: Option<&MeetingSession>,
    meeting_id: &str,
    now_unix: i64,
) -> Result<MeetingSession, String> {
    let current = current.ok_or_else(|| "无打开的会议".to_string())?;
    if current.id != meeting_id {
        return Err("会议标识不匹配".to_string());
    }
    let mut updated = current.clone();
    if !updated.start_draft(now_unix) {
        return Err("仅草稿会议可启动".to_string());
    }
    Ok(updated)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ArchiveDisposition {
    Current,
    Detached,
}

/// A different opened meeting proves the target cannot own this process's
/// single capture/ASR pipeline; no opened meeting means it is crash residue.
pub(crate) fn archive_disposition(
    current: Option<&MeetingSession>,
    target: &MeetingSession,
) -> Result<ArchiveDisposition, String> {
    if target.phase != Phase::Draft && !target.phase.is_active() {
        return Err("会话不存在或已结束".to_string());
    }
    Ok(
        if current.map(|s| s.id.as_str()) == Some(target.id.as_str()) {
            ArchiveDisposition::Current
        } else {
            ArchiveDisposition::Detached
        },
    )
}

/// 会话扫描（会议历史列表，M4 后迭代）：only_active=false 时返回全部阶段会话
/// （done/cancelled 也在列，供「查看纪要/回放」），排序同为最新优先
pub(crate) fn find_sessions(root: &Path, only_active: bool) -> Vec<(PathBuf, MeetingSession)> {
    let mut out: Vec<(PathBuf, MeetingSession)> = Vec::new();
    let Ok(projects) = std::fs::read_dir(root) else {
        return out;
    };
    let mut projects: Vec<_> = projects
        .flatten()
        .filter(|e| dir_without_reparse(e))
        .map(|e| e.path())
        .collect();
    projects.sort_unstable();
    for project in projects {
        let Ok(dates) = std::fs::read_dir(&project) else {
            continue;
        };
        let mut dates: Vec<_> = dates
            .flatten()
            .filter(|e| dir_without_reparse(e))
            .map(|e| e.path())
            .collect();
        dates.sort_unstable();
        for date in dates.into_iter().rev() {
            let Ok(sessions) = std::fs::read_dir(&date) else {
                continue;
            };
            let mut sessions: Vec<_> = sessions
                .flatten()
                .filter(|e| dir_without_reparse(e))
                .map(|e| e.path())
                .collect();
            sessions.sort_unstable();
            for session in sessions.into_iter().rev() {
                let Ok(s) = load_session(&session) else {
                    continue;
                };
                if !only_active || s.phase.is_active() {
                    out.push((session, s));
                }
            }
        }
    }
    out.sort_by(|a, b| b.1.id.cmp(&a.1.id));
    out
}

pub(crate) fn find_sessions_in_roots(
    roots: &[PathBuf],
    only_active: bool,
) -> Result<Vec<(PathBuf, MeetingSession)>, String> {
    let mut ordered = roots.to_vec();
    ordered.sort_by_key(|root| normalized_path_key(root));
    ordered.dedup_by(|a, b| normalized_path_key(a) == normalized_path_key(b));
    let mut by_id =
        std::collections::BTreeMap::<String, (PathBuf, MeetingSession, Vec<MigrationFile>)>::new();
    for root in ordered {
        for (dir, session) in find_sessions(&root, only_active) {
            let files = collect_session_files(&dir, &root)?;
            if let Some((existing_dir, _, existing_files)) = by_id.get(&session.id) {
                if !same_manifest(existing_dir, existing_files, &dir, &files)? {
                    return Err(format!("多存储根存在冲突的 meetingId: {}", session.id));
                }
            } else {
                by_id.insert(session.id.clone(), (dir, session, files));
            }
        }
    }
    let mut out: Vec<_> = by_id
        .into_values()
        .map(|(dir, session, _)| (dir, session))
        .collect();
    out.sort_by(|a, b| {
        b.1.created_at
            .cmp(&a.1.created_at)
            .then_with(|| b.1.id.cmp(&a.1.id))
    });
    if only_active {
        out.truncate(RECOVERY_SCAN_MAX_SESSIONS);
    }
    Ok(out)
}

pub(crate) fn find_session_by_id_in_roots(
    roots: &[PathBuf],
    id: &str,
) -> Result<Option<(PathBuf, MeetingSession)>, String> {
    let mut ordered = roots.to_vec();
    ordered.sort_by_key(|root| normalized_path_key(root));
    ordered.dedup_by(|a, b| normalized_path_key(a) == normalized_path_key(b));
    let mut found: Option<(PathBuf, MeetingSession, Vec<MigrationFile>)> = None;
    for root in ordered {
        let Some((dir, session)) = find_session_by_id(&root, id) else {
            continue;
        };
        let files = collect_session_files(&dir, &root)?;
        if let Some((prior_dir, _, prior_files)) = &found {
            if !same_manifest(prior_dir, prior_files, &dir, &files)? {
                return Err(format!("多存储根存在冲突的 meetingId: {id}"));
            }
        } else {
            found = Some((dir, session, files));
        }
    }
    Ok(found.map(|(dir, session, _)| (dir, session)))
}

/// 会话目录重命名目标（M4 后迭代：主题 → 文件夹名，用户需求）。
/// 标题消毒（复用 sanitize_component）；空/与现名相同 → None（无需重命名）；
/// 目标已存在（同层冲突）→ 追加 -2/-3… 直到空闲（exists 回调注入便于测试）。
/// 返回 (新目录名, 是否需要改名)。
pub(crate) fn rename_target(
    current_name: &str,
    title: &str,
    exists: &dyn Fn(&str) -> bool,
) -> Option<String> {
    if title.trim().is_empty() {
        return None; // sanitize_component 对空串回退「默认会议」，重命名须先拦截
    }
    let clean = sanitize_component(title);
    if clean == current_name {
        return None;
    }
    if !exists(&clean) {
        return Some(clean);
    }
    for n in 2..1000 {
        let cand = format!("{clean}-{n}");
        if !exists(&cand) {
            return Some(cand);
        }
    }
    None
}

/// 目录且非符号链接/reparse point（Windows 目录 reparse 逐项遍历有环回与越界风险）
fn dir_without_reparse(entry: &std::fs::DirEntry) -> bool {
    entry
        .file_type()
        .map(|t| t.is_dir() && !t.is_symlink())
        .unwrap_or(false)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MigrationSourceResult {
    pub source: PathBuf,
    pub copied: bool,
    pub verified: bool,
    pub deleted: bool,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct MigrationReport {
    pub sources: Vec<MigrationSourceResult>,
}

#[derive(Clone)]
struct MigrationFile {
    relative: PathBuf,
    size: u64,
    hash: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MigrationStep {
    Copy,
    Commit,
    Rollback,
    Delete,
}

#[derive(Clone)]
struct PlannedSession {
    source: PathBuf,
    relative: PathBuf,
    files: Vec<MigrationFile>,
    commit: bool,
}

/// Safely moves only strict `<project>/<date>/<meeting>/...` meeting trees.
/// A source is preflighted and staged completely before any target path changes.
pub(crate) fn migrate_meeting_roots(sources: &[PathBuf], target: &Path) -> MigrationReport {
    migrate_meeting_roots_with_hook(sources, target, &mut |_, _| Ok(()))
}

fn migrate_meeting_roots_with_hook(
    sources: &[PathBuf],
    target: &Path,
    hook: &mut dyn FnMut(MigrationStep, usize) -> Result<(), String>,
) -> MigrationReport {
    let mut report = MigrationReport::default();
    let mut seen = Vec::<String>::new();
    for source in sources {
        let key = normalized_path_key(source);
        if seen.iter().any(|item| item == &key) {
            continue;
        }
        seen.push(key);
        let mut result = MigrationSourceResult {
            source: source.clone(),
            copied: false,
            verified: false,
            deleted: false,
            error: None,
        };
        match migrate_one_root(source, target, report.sources.len(), hook) {
            Ok((copied, deleted)) => {
                result.copied = copied;
                result.verified = true;
                result.deleted = deleted;
            }
            Err(error) => result.error = Some(error),
        }
        report.sources.push(result);
    }
    report
}

fn normalized_path_key(path: &Path) -> String {
    crate::settings::storage_path_key(path)
}

fn roots_overlap(source: &Path, target: &Path) -> bool {
    let source = normalized_path_key(source);
    let target = normalized_path_key(target);
    source == target
        || target.strip_prefix(&(source.clone() + "\\")).is_some()
        || source.strip_prefix(&(target.clone() + "\\")).is_some()
}

fn migration_tombstone(source: &Path) -> Result<PathBuf, String> {
    let name = source
        .file_name()
        .ok_or_else(|| "迁移源缺少目录名".to_string())?
        .to_string_lossy();
    Ok(source.with_file_name(format!(".crabpad-migrated-{name}")))
}

fn migrate_one_root(
    source: &Path,
    target: &Path,
    ordinal: usize,
    hook: &mut dyn FnMut(MigrationStep, usize) -> Result<(), String>,
) -> Result<(bool, bool), String> {
    if roots_overlap(source, target) {
        return Err("源与目标相同或嵌套，拒绝迁移".into());
    }
    let tombstone = migration_tombstone(source)?;
    if !source.exists() && tombstone.exists() {
        std::fs::rename(&tombstone, source).map_err(|e| {
            format!(
                "严重：迁移源缺失且 tombstone 无法恢复 ({} -> {}): {e}",
                tombstone.display(),
                source.display()
            )
        })?;
    }
    if !source.exists() {
        return Ok((false, true));
    }
    reject_reparse_path(source)?;
    if target.exists() {
        reject_reparse_path(target)?;
    }

    let source_sessions = collect_meeting_sessions(source)?;
    if source_sessions.is_empty() {
        return Ok((false, remove_empty_root(source)?));
    }
    let mut target_by_id =
        std::collections::BTreeMap::<String, (PathBuf, Vec<MigrationFile>)>::new();
    if target.exists() {
        for session in collect_meeting_sessions(target)? {
            let loaded = load_session(&session)?;
            let files = collect_session_files(&session, target)?;
            if let Some((prior, prior_files)) = target_by_id.get(&loaded.id) {
                if !same_manifest(prior, prior_files, &session, &files)? {
                    return Err(format!("目标存在冲突的重复 meetingId: {}", loaded.id));
                }
            } else {
                target_by_id.insert(loaded.id, (session, files));
            }
        }
    }

    let mut source_by_id = std::collections::BTreeMap::<String, PlannedSession>::new();
    for session in source_sessions {
        let loaded = load_session(&session)?;
        let relative = session
            .strip_prefix(source)
            .map_err(|_| "会议目录越界".to_string())?
            .to_path_buf();
        let files = collect_session_files(&session, source)?;
        if let Some(prior) = source_by_id.get(&loaded.id) {
            if !same_manifest(&prior.source, &prior.files, &session, &files)? {
                return Err(format!("源存在冲突的重复 meetingId: {}", loaded.id));
            }
            continue;
        }
        let commit = if let Some((existing, existing_files)) = target_by_id.get(&loaded.id) {
            if !same_manifest(existing, existing_files, &session, &files)? {
                return Err(format!("meetingId 内容冲突: {}", loaded.id));
            }
            false
        } else {
            let destination = target.join(&relative);
            if destination.exists() {
                return Err(format!(
                    "不同 meetingId 不得覆盖目标目录: {}",
                    destination.display()
                ));
            }
            true
        };
        source_by_id.insert(
            loaded.id,
            PlannedSession {
                source: session,
                relative,
                files,
                commit,
            },
        );
    }
    let plans: Vec<_> = source_by_id.into_values().collect();
    let parent = target
        .parent()
        .ok_or_else(|| "迁移目标缺少父目录".to_string())?;
    std::fs::create_dir_all(parent).map_err(|e| format!("创建迁移目标父目录失败: {e}"))?;
    let stage = parent.join(format!(".crabpad-migrate-{}-{ordinal}", std::process::id()));
    if stage.exists() {
        std::fs::remove_dir_all(&stage).map_err(|e| format!("清理迁移临时目录失败: {e}"))?;
    }
    std::fs::create_dir(&stage).map_err(|e| format!("创建迁移临时目录失败: {e}"))?;
    let staged = (|| {
        for (index, plan) in plans.iter().enumerate() {
            hook(MigrationStep::Copy, index)?;
            if plan.commit {
                copy_files(&plan.source, &stage.join(&plan.relative), &plan.files)?;
                verify_files(&stage.join(&plan.relative), &plan.files)?;
            }
        }
        Ok::<(), String>(())
    })();
    if let Err(error) = staged {
        let _ = std::fs::remove_dir_all(&stage);
        return Err(error);
    }

    std::fs::create_dir_all(target).map_err(|e| format!("创建迁移目标失败: {e}"))?;
    reject_reparse_path(target)?;
    let mut committed = Vec::<PathBuf>::new();
    for (index, plan) in plans.iter().enumerate() {
        if !plan.commit {
            continue;
        }
        let destination = target.join(&plan.relative);
        let result = (|| {
            hook(MigrationStep::Commit, index)?;
            if let Some(parent) = destination.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("创建目标层级失败: {e}"))?;
            }
            std::fs::rename(stage.join(&plan.relative), &destination)
                .map_err(|e| format!("提交迁移会议失败: {e}"))?;
            verify_files(&destination, &plan.files)
        })();
        if let Err(error) = result {
            let rollback = rollback_commits(&committed, target, &stage, hook);
            match rollback {
                Ok(()) => {
                    let _ = std::fs::remove_dir_all(&stage);
                    return Err(error);
                }
                Err(rollback_error) => {
                    return Err(format!(
                        "{error}; 回滚迁移提交失败，保留 staging 供恢复: {rollback_error}"
                    ));
                }
            }
        }
        committed.push(plan.relative.clone());
    }
    let _ = std::fs::remove_dir_all(&stage);

    if tombstone.exists() {
        return Err(format!(
            "检测到未恢复的迁移 tombstone，拒绝覆盖: {}",
            tombstone.display()
        ));
    }
    std::fs::rename(source, &tombstone).map_err(|e| format!("删除源前原子移交失败: {e}"))?;
    if let Err(error) = hook(MigrationStep::Delete, 0) {
        return match std::fs::rename(&tombstone, source) {
            Ok(()) => Err(error),
            Err(restore) => Err(format!(
                "严重：{error}; tombstone 恢复源失败 ({} -> {}): {restore}",
                tombstone.display(),
                source.display()
            )),
        };
    }
    if let Err(error) = std::fs::remove_dir_all(&tombstone) {
        return match std::fs::rename(&tombstone, source) {
            Ok(()) => Err(format!("删除迁移源失败，已恢复原 source: {error}")),
            Err(restore) => Err(format!(
                "严重：删除迁移源失败且 tombstone 恢复失败 ({} -> {}): {error}; {restore}",
                tombstone.display(),
                source.display()
            )),
        };
    }
    Ok((true, true))
}

pub(crate) fn sessions_have_same_manifest(a: &Path, b: &Path) -> Result<bool, String> {
    let a_files = collect_session_files(a, a)?;
    let b_files = collect_session_files(b, b)?;
    same_manifest(a, &a_files, b, &b_files)
}

fn same_manifest(
    a_root: &Path,
    a: &[MigrationFile],
    b_root: &Path,
    b: &[MigrationFile],
) -> Result<bool, String> {
    if a.len() != b.len() {
        return Ok(false);
    }
    let mut aa = a.to_vec();
    let mut bb = b.to_vec();
    aa.sort_by(|x, y| x.relative.cmp(&y.relative));
    bb.sort_by(|x, y| x.relative.cmp(&y.relative));
    if !aa
        .iter()
        .zip(&bb)
        .all(|(x, y)| x.relative == y.relative && x.size == y.size && x.hash == y.hash)
    {
        return Ok(false);
    }
    verify_files(a_root, &aa)?;
    verify_files(b_root, &bb)?;
    Ok(true)
}

fn rollback_commits(
    committed: &[PathBuf],
    target: &Path,
    stage: &Path,
    hook: &mut dyn FnMut(MigrationStep, usize) -> Result<(), String>,
) -> Result<(), String> {
    let mut errors = Vec::new();
    for (index, relative) in committed.iter().enumerate().rev() {
        if let Err(error) = hook(MigrationStep::Rollback, index) {
            errors.push(error);
            continue;
        }
        let from = target.join(relative);
        let to = stage.join(relative);
        if let Some(parent) = to.parent() {
            if let Err(error) = std::fs::create_dir_all(parent) {
                errors.push(format!("创建回滚目录失败 ({}): {error}", parent.display()));
                continue;
            }
        }
        if let Err(error) = std::fs::rename(&from, &to) {
            errors.push(format!("回滚会议失败 ({}): {error}", from.display()));
            continue;
        }
        remove_empty_parents(target.join(relative).parent(), target);
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}

fn remove_empty_root(source: &Path) -> Result<bool, String> {
    match std::fs::remove_dir(source) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::DirectoryNotEmpty => Ok(false),
        Err(e) => Err(format!("删除空源目录失败: {e}")),
    }
}

fn collect_meeting_sessions(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    for project in read_real_dirs(root)? {
        for date in read_real_dirs(&project)? {
            for session in read_real_dirs(&date)? {
                let loaded = load_session(&session)
                    .map_err(|e| format!("无效会议目录 ({}): {e}", session.display()))?;
                if loaded.id.trim().is_empty() {
                    return Err(format!("会议 meetingId 为空 ({})", session.display()));
                }
                out.push(session);
            }
        }
    }
    Ok(out)
}

fn read_real_dirs(path: &Path) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(path)
        .map_err(|e| format!("读取会议目录失败 ({}): {e}", path.display()))?
    {
        let entry = entry.map_err(|e| format!("读取会议目录项失败: {e}"))?;
        let ty = entry
            .file_type()
            .map_err(|e| format!("读取目录项类型失败: {e}"))?;
        if ty.is_symlink() {
            return Err(format!(
                "会议树包含 symlink/reparse: {}",
                entry.path().display()
            ));
        }
        if ty.is_dir() {
            reject_reparse_path(&entry.path())?;
            out.push(entry.path());
        } else if entry.file_name() != "history.sqlite3" {
            return Err(format!(
                "会议树层级包含非目录项: {}",
                entry.path().display()
            ));
        }
    }
    Ok(out)
}

fn collect_session_files(session: &Path, root: &Path) -> Result<Vec<MigrationFile>, String> {
    if !session.starts_with(root) {
        return Err("会议目录越界".into());
    }
    let mut files = Vec::new();
    collect_files_recursive(session, session, &mut files)?;
    if !files
        .iter()
        .any(|f| f.relative == Path::new("meeting.json"))
    {
        return Err(format!("会议目录缺少 meeting.json: {}", session.display()));
    }
    Ok(files)
}

fn collect_files_recursive(
    base: &Path,
    dir: &Path,
    out: &mut Vec<MigrationFile>,
) -> Result<(), String> {
    for entry in std::fs::read_dir(dir).map_err(|e| format!("读取会议文件失败: {e}"))? {
        let entry = entry.map_err(|e| format!("读取会议文件项失败: {e}"))?;
        let ty = entry
            .file_type()
            .map_err(|e| format!("读取会议文件类型失败: {e}"))?;
        if ty.is_symlink() {
            return Err(format!(
                "会议目录包含 symlink/reparse: {}",
                entry.path().display()
            ));
        }
        if ty.is_dir() {
            reject_reparse_path(&entry.path())?;
            collect_files_recursive(base, &entry.path(), out)?;
        } else if ty.is_file() {
            let bytes =
                std::fs::read(entry.path()).map_err(|e| format!("读取迁移源文件失败: {e}"))?;
            out.push(MigrationFile {
                relative: entry
                    .path()
                    .strip_prefix(base)
                    .map_err(|_| "会议文件越界".to_string())?
                    .to_path_buf(),
                size: bytes.len() as u64,
                hash: fnv1a(&bytes),
            });
        } else {
            return Err(format!(
                "会议目录包含不支持的文件类型: {}",
                entry.path().display()
            ));
        }
    }
    Ok(())
}

fn copy_files(source: &Path, destination: &Path, files: &[MigrationFile]) -> Result<(), String> {
    for file in files {
        let from = source.join(&file.relative);
        let to = destination.join(&file.relative);
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("创建迁移目录失败: {e}"))?;
        }
        std::fs::copy(&from, &to)
            .map_err(|e| format!("复制会议文件失败 ({}): {e}", from.display()))?;
    }
    Ok(())
}

fn verify_files(root: &Path, files: &[MigrationFile]) -> Result<(), String> {
    for file in files {
        let path = root.join(&file.relative);
        let bytes = std::fs::read(&path)
            .map_err(|e| format!("校验迁移文件失败 ({}): {e}", path.display()))?;
        if bytes.len() as u64 != file.size || fnv1a(&bytes) != file.hash {
            return Err(format!("迁移文件大小/hash 校验失败: {}", path.display()));
        }
    }
    Ok(())
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |hash, byte| {
        (hash ^ *byte as u64).wrapping_mul(0x100000001b3)
    })
}

fn remove_empty_parents(mut current: Option<&Path>, stop: &Path) {
    while let Some(path) = current {
        if path == stop {
            break;
        }
        if std::fs::remove_dir(path).is_err() {
            break;
        }
        current = path.parent();
    }
}

fn reject_reparse_path(path: &Path) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(path)
        .map_err(|e| format!("读取路径属性失败 ({}): {e}", path.display()))?;
    if meta.file_type().is_symlink() {
        return Err(format!("拒绝 symlink/reparse 路径: {}", path.display()));
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(format!("拒绝 symlink/reparse 路径: {}", path.display()));
        }
    }
    if !meta.is_dir() {
        return Err(format!("路径不是目录: {}", path.display()));
    }
    Ok(())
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

    #[test]
    fn participant_profiles_read_legacy_and_object_arrays() {
        let legacy = json!({ "id": "x", "startedUnix": 1, "participants": ["张三", 42] });
        let old = MeetingSession::from_json(&legacy).unwrap();
        assert_eq!(
            old.participants[0],
            Participant {
                name: "张三".into(),
                organization: "".into(),
                title: "".into(),
                contact: "".into()
            }
        );
        let modern = json!({ "id": "x", "startedUnix": 1, "participants": [{ "name": "李四", "organization": "单位", "title": "经理", "contact": "tel" }] });
        let parsed = MeetingSession::from_json(&modern).unwrap();
        assert_eq!(parsed.participants[0].organization, "单位");
        assert_eq!(parsed.to_json()["participants"][0]["contact"], "tel");
    }

    #[test]
    fn draft_start_preserves_creation_time_and_sets_start_time() {
        let mut s = MeetingSession::create_draft("id".into(), "P".into(), "T".into(), vec![], 100);
        assert_eq!(s.phase, Phase::Draft);
        assert_eq!(s.created_at, 100);
        assert_eq!(s.elapsed_secs(200), 0);
        assert!(s.start_draft(200));
        assert_eq!(s.phase, Phase::Recording);
        assert_eq!(s.created_at, 100);
        assert_eq!(s.started_unix, 200);
        assert!(!s.start_draft(300));
    }

    #[test]
    fn legacy_session_creation_time_falls_back_to_started_time() {
        let old = MeetingSession::from_json(&json!({ "id": "old", "startedUnix": 77 })).unwrap();
        assert_eq!(old.created_at, 77);
        let modern =
            MeetingSession::from_json(&json!({ "id": "new", "createdAt": 55, "startedUnix": 77 }))
                .unwrap();
        assert_eq!(modern.created_at, 55);
        assert_eq!(modern.to_json()["createdAt"], 55);
    }

    #[test]
    fn draft_rejects_non_start_transitions_and_recording_pipeline() {
        for ev in [
            MeetingEv::Pause,
            MeetingEv::Resume,
            MeetingEv::Stop,
            MeetingEv::Cancel,
        ] {
            let mut s =
                MeetingSession::create_draft("id".into(), "P".into(), "T".into(), vec![], 100);
            assert!(matches!(advance(&mut s, ev, 200), MeetingOut::Error(_)));
            assert_eq!(s.phase, Phase::Draft);
        }
        assert!(!can_start_recording_pipeline(Phase::Draft));
        assert!(can_start_recording_pipeline(Phase::Recording));
        for phase in [
            Phase::Idle,
            Phase::Paused,
            Phase::Stopping,
            Phase::Done,
            Phase::Cancelled,
        ] {
            assert!(!can_start_recording_pipeline(phase));
        }
    }

    #[test]
    fn same_second_session_directory_gets_stable_suffix_without_overwrite() {
        let root = std::env::temp_dir().join(format!(
            "crabpad_meeting_same_second_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let (first, first_id) =
            allocate_session_dir(&root, "P", "20260911", "20260911-120000").unwrap();
        std::fs::write(first.join("owner"), "first").unwrap();
        let (second, second_id) =
            allocate_session_dir(&root, "P", "20260911", "20260911-120000").unwrap();
        let (third, third_id) =
            allocate_session_dir(&root, "P", "20260911", "20260911-120000").unwrap();
        assert_eq!(first.file_name().unwrap().to_string_lossy(), first_id);
        assert_eq!(second.file_name().unwrap().to_string_lossy(), second_id);
        assert_eq!(third.file_name().unwrap().to_string_lossy(), third_id);
        assert_eq!(second_id, "20260911-120000-2");
        assert_eq!(third_id, "20260911-120000-3");
        assert_eq!(
            std::fs::read_to_string(first.join("owner")).unwrap(),
            "first"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    /// 回归：allocate 必须落三级树 项目\日期\场次（曾因 join("")+parent() 把日期层
    /// 当文件名剥掉，会话落两级、列表与崩溃恢复扫描全空）
    #[test]
    fn allocate_session_dir_lands_three_level_layout() {
        let root = std::env::temp_dir().join(format!(
            "crabpad_meeting_layout_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let (dir, id) = allocate_session_dir(&root, "P", "20260911", "20260911-120000").unwrap();
        assert_eq!(id, "20260911-120000");
        assert_eq!(
            dir,
            root.join("P").join("20260911").join("20260911-120000")
        );
        assert!(dir.is_dir());
        // 空父目录语义：session_dir(.., "") 即日期目录本身（不含尾随空段）
        assert_eq!(
            session_dir(&root, "P", "20260911", ""),
            root.join("P").join("20260911")
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn concurrent_session_directory_allocation_is_exclusive() {
        use std::collections::HashSet;
        use std::sync::{Arc, Barrier};

        let root =
            std::env::temp_dir().join(format!("crabpad_meeting_concurrent_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let barrier = Arc::new(Barrier::new(8));
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let root = root.clone();
                let barrier = Arc::clone(&barrier);
                std::thread::spawn(move || {
                    barrier.wait();
                    allocate_session_dir(&root, "P", "20260911", "20260911-120000").unwrap()
                })
            })
            .collect();
        let allocated: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        let ids: HashSet<_> = allocated.iter().map(|(_, id)| id.clone()).collect();
        assert_eq!(ids.len(), 8);
        assert!(allocated.iter().all(|(dir, _)| dir.is_dir()));
        let _ = std::fs::remove_dir_all(root);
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
        assert_eq!(
            sanitize_component("a/b\\c:d*e?f\"g<h>i|j"),
            "a_b_c_d_e_f_g_h_i_j"
        );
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
        let dir = session_dir(
            Path::new(r"D:\meetings"),
            "智慧党建",
            "20260909",
            "20260909-101000",
        );
        assert_eq!(
            dir,
            PathBuf::from(r"D:\meetings")
                .join("智慧党建")
                .join("20260909")
                .join("20260909-101000")
        );
    }

    #[test]
    fn session_dir_empty_project_uses_default() {
        let dir = session_dir(Path::new(r"D:\meetings"), "", "20260909", "20260909-101000");
        assert_eq!(
            dir,
            PathBuf::from(r"D:\meetings")
                .join(DEFAULT_PROJECT)
                .join("20260909")
                .join("20260909-101000")
        );
        // 非法字符项目名消毒后入树
        let dir2 = session_dir(Path::new(r"D:\m"), "a:b", "20260909", "20260909-101000");
        assert_eq!(
            dir2,
            PathBuf::from(r"D:\m")
                .join("a_b")
                .join("20260909")
                .join("20260909-101000")
        );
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
        assert_eq!(
            advance(&mut s, MeetingEv::Start, 100),
            MeetingOut::StateChanged(Phase::Recording)
        );
        assert_eq!(s.phase, Phase::Recording);
        assert_eq!(s.started_unix, 100);
    }

    #[test]
    fn start_twice_rejected() {
        let mut s = session_at(0);
        assert!(matches!(
            advance(&mut s, MeetingEv::Start, 10),
            MeetingOut::Error(_)
        ));
        assert_eq!(s.phase, Phase::Recording, "非法转移不改变状态");
    }

    #[test]
    fn pause_only_when_recording() {
        let mut s = session_at(100);
        assert_eq!(
            advance(&mut s, MeetingEv::Pause, 160),
            MeetingOut::StateChanged(Phase::Paused)
        );
        assert_eq!(s.paused_at_unix, Some(160));
        // idle/paused 下再 pause 拒绝
        let mut idle = MeetingSession {
            phase: Phase::Idle,
            ..session_at(0)
        };
        assert!(matches!(
            advance(&mut idle, MeetingEv::Pause, 10),
            MeetingOut::Error(_)
        ));
        assert!(matches!(
            advance(&mut s, MeetingEv::Pause, 200),
            MeetingOut::Error(_)
        ));
    }

    #[test]
    fn resume_accumulates_paused_secs() {
        let mut s = session_at(100);
        advance(&mut s, MeetingEv::Pause, 160);
        assert_eq!(
            advance(&mut s, MeetingEv::Resume, 220),
            MeetingOut::StateChanged(Phase::Recording)
        );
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
        assert_eq!(
            advance(&mut s, MeetingEv::Stop, 200),
            MeetingOut::StateChanged(Phase::Stopping)
        );
        assert_eq!(
            advance(&mut s, MeetingEv::Finish, 210),
            MeetingOut::StateChanged(Phase::Done)
        );
        assert_eq!(s.ended_unix, Some(210));
        // done 后一切转移拒绝
        assert!(matches!(
            advance(&mut s, MeetingEv::Start, 300),
            MeetingOut::Error(_)
        ));
    }

    #[test]
    fn stop_from_paused_ok_and_finishes_pause_segment() {
        let mut s = session_at(100);
        advance(&mut s, MeetingEv::Pause, 150);
        assert_eq!(
            advance(&mut s, MeetingEv::Stop, 260),
            MeetingOut::StateChanged(Phase::Stopping)
        );
        assert_eq!(s.paused_total_secs, 110, "暂停中结束：末段暂停计入累计");
        assert_eq!(s.elapsed_secs(300), 90);
    }

    #[test]
    fn cancel_from_active_phases_ok() {
        for phase in [Phase::Recording, Phase::Paused, Phase::Stopping] {
            let mut s = MeetingSession {
                phase,
                ..session_at(100)
            };
            assert_eq!(
                advance(&mut s, MeetingEv::Cancel, 200),
                MeetingOut::StateChanged(Phase::Cancelled)
            );
            assert_eq!(s.phase, Phase::Cancelled);
            assert_eq!(s.ended_unix, Some(200));
        }
        let mut idle = MeetingSession {
            phase: Phase::Idle,
            ..session_at(0)
        };
        assert!(matches!(
            advance(&mut idle, MeetingEv::Cancel, 10),
            MeetingOut::Error(_)
        ));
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
        assert_eq!(back.participants[0].name, "张三");
    }

    #[test]
    fn session_json_corrupt_returns_none() {
        assert!(
            MeetingSession::from_json(&json!({})).is_none(),
            "缺 id/startedUnix 拒绝"
        );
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
        let dir =
            std::env::temp_dir().join(format!("crabpad_meeting_notes_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        save_notes(&dir, "# 周会\n- [00:10] ● 要点").unwrap();
        assert!(!dir.join("notes.md.tmp").exists());
        assert_eq!(
            std::fs::read_to_string(dir.join("notes.md")).unwrap(),
            "# 周会\n- [00:10] ● 要点"
        );
        save_notes(&dir, "覆盖内容").unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("notes.md")).unwrap(),
            "覆盖内容"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /* ---------- P7-M2：转写段落 / 切片器 / WAV ---------- */

    fn seg(seq: u32) -> TranscriptPara {
        TranscriptPara {
            seq,
            speaker: "张三".into(),
            text: format!("第{seq}段"),
            t0: seq as i64 * 30,
            t1: seq as i64 * 30 + 30,
            ok: true,
            translation: None,
        }
    }

    #[test]
    fn transcripts_roundtrip_via_session_json() {
        let mut s = session_at(100);
        s.transcripts = vec![
            seg(1),
            TranscriptPara {
                ok: false,
                text: "识别失败段".into(),
                speaker: String::new(),
                ..seg(2)
            },
        ];
        let back = MeetingSession::from_json(&s.to_json()).unwrap();
        assert_eq!(back.transcripts.len(), 2);
        assert_eq!(back.transcripts[0].text, "第1段");
        assert!(back.transcripts[1].speaker.is_empty());
        assert!(!back.transcripts[1].ok, "失败标记往返保留");
        // 旧版 meeting.json（无 transcripts 键）容忍为空
        let legacy = json!({ "id": "x", "startedUnix": 1 });
        assert!(
            MeetingSession::from_json(&legacy)
                .unwrap()
                .transcripts
                .is_empty()
        );
    }

    fn loud(n: usize) -> Vec<i16> {
        (0..n)
            .map(|i| if (i / 1024) % 2 == 0 { 8000 } else { -8000 })
            .collect()
    }
    fn silence(n: usize) -> Vec<i16> {
        vec![0i16; n]
    }

    #[test]
    fn chunker_silence_aligned_cut_after_min() {
        let sr = SAMPLE_RATE as usize;
        let mut c = PcmChunker::with_start_secs(0);
        // MIN+1s 说话 + 1s 静音：满 MIN 后遇静音窗 → 切出 ~(MIN+1)s
        let mut all = loud((CHUNK_MIN_SECS as usize + 1) * sr);
        all.extend_from_slice(&silence(sr));
        let chunk = c.feed(&all).expect("满 MIN + 静音应产出切片");
        assert!(chunk.t1 >= CHUNK_MIN_SECS as i64, "切片应达到最短时长");
        assert!(
            chunk.t1 <= (CHUNK_MIN_SECS + 2) as i64,
            "静音对齐不显著超时"
        );
        assert_eq!(chunk.t0, 0);
        // 余量（剩余静音）不产出
        assert!(c.feed(&[]).is_none());
    }

    #[test]
    fn chunker_start_secs_anchors_recovered_timeline() {
        // 回归：恢复会话续录时切片时间轴须接续会议计时（开麦时 elapsed），
        // 从 0 重计会与崩溃前段落区间重叠（真机：seg t0=30 与历史段 dupe）
        let sr = SAMPLE_RATE as usize;
        let mut c = PcmChunker::with_start_secs(168);
        let mut all = loud((CHUNK_MIN_SECS as usize + 1) * sr);
        all.extend_from_slice(&silence(sr));
        let chunk = c.feed(&all).expect("锚点启动后同样应产出切片");
        assert_eq!(chunk.t0, 168, "首片 t0 = 开麦锚点");
        assert!(
            chunk.t1 >= 168 + CHUNK_MIN_SECS as i64,
            "t1 = 锚点 + 本片时长"
        );
    }

    #[test]
    fn chunker_force_cut_at_max_when_continuous_speech() {
        let sr = SAMPLE_RATE as usize;
        let mut c = PcmChunker::with_start_secs(0);
        // 65s 持续说话：MAX 强切
        let chunk = c.feed(&loud(65 * sr)).expect("持续说话应在 MAX 处强切");
        assert!(
            (chunk.t1 - chunk.t0) >= CHUNK_MAX_SECS as i64,
            "强切时长达 MAX"
        );
        // 剩余 5s 说话在 flush 产出
        let rest = c.flush().expect("flush 产出余量");
        assert_eq!(rest.t0, chunk.t1, "时间轴连续");
        assert_eq!(rest.t1, 65, "收尾到秒");
    }

    #[test]
    fn chunker_short_flush_keeps_partial() {
        let mut c = PcmChunker::with_start_secs(0);
        assert!(
            c.feed(&loud(5 * SAMPLE_RATE as usize)).is_none(),
            "未满 MIN 不产出"
        );
        let partial = c.flush().expect("flush 产出未满片余量");
        assert_eq!(partial.t0, 0);
        assert_eq!(partial.t1, 5);
        // 空会话 flush 无产出
        let mut empty = PcmChunker::with_start_secs(0);
        assert!(empty.flush().is_none());
    }

    /// 回归：全局 consumed 已满 MIN 后，buf 内只剩短余量（前段被排空/切走）时
    /// 不得成片——旧逻辑用全局 elapsed 判 MIN，噪声/静音交替把 64~128ms 碎余量
    /// 切成片（一次 3 分钟会议产出 772 个碎渣片段，事件洪泛挂起 UI）
    #[test]
    fn chunker_no_fragment_after_silence_drain_passed_min() {
        let sr = SAMPLE_RATE as usize;
        let win = 1024usize;
        let mut c = PcmChunker::with_start_secs(0);
        // 前 MIN+1s 说话（短于 MAX，保证首片走静音对齐而非强切）→ 全局 consumed
        // 过 MIN；随后长静音把 buf 排空（模拟：说话段已切成片产出，静音段排空后残尾）
        let mut all = loud((CHUNK_MIN_SECS as usize + 1) * sr);
        all.extend_from_slice(&silence(60 * sr));
        let first = c.feed(&all).expect("MIN+1s 说话 + 静音应产出第一片");
        assert!(first.t1 >= CHUNK_MIN_SECS as i64);
        // 之后仅剩尾静音（2 窗余量）反复空喂，不得产出任何碎片
        for _ in 0..100 {
            assert!(c.feed(&silence(2 * win)).is_none(), "静音余量不得产出碎渣片");
        }
        // flush 也只允许在确有余量时产出一次纯静音尾巴——此处 buf 已排空
        assert!(c.flush().is_none(), "排空后 flush 无产出");
    }

    /// 噪声（略高于阈值）/静音窗交替喂入：feed 产出的片必须满 MIN（不得出现
    /// 亚秒碎片洪泛）；flush 收尾段为合法一次性产出（含语音即可，长度不限——
    /// 短录音场景依赖它），但纯静音尾巴不得产出
    #[test]
    fn chunker_alternating_noise_never_makes_fragments() {
        let _sr = SAMPLE_RATE as usize;
        let win = 1024usize;
        let mut c = PcmChunker::with_start_secs(0);
        let mut pieces: Vec<ChunkOut> = Vec::new();
        let mut flushed: Option<ChunkOut> = None;
        // 120 秒：每秒 16 窗 = 8 loud + 8 静音 交替（RMS 阈值边界抖动的极端模式）
        for _ in 0..120 {
            for k in 0..16 {
                let win_samples = if k % 2 == 0 { loud(win) } else { silence(win) };
                while let Some(chunk) = c.feed(&win_samples) {
                    pieces.push(chunk);
                }
            }
        }
        if let Some(rest) = c.flush() {
            flushed = Some(rest);
        }
        for chunk in &pieces {
            let secs = chunk.t1 - chunk.t0;
            assert!(
                secs >= CHUNK_MIN_SECS as i64 - 1,
                "feed 产出碎片时长 {secs}s < MIN（碎渣回归）"
            );
        }
        // flush 收尾：含 loud 窗（语音尾巴）才产出
        if let Some(rest) = flushed {
            assert!(
                rest.samples.chunks_exact(1024).any(|w| rms(w) >= SILENCE_RMS)
                    || rms(&rest.samples) >= SILENCE_RMS,
                "flush 只应产出含语音的收尾段"
            );
        }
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
        assert_eq!(
            u32::from_le_bytes([wav[24], wav[25], wav[26], wav[27]]),
            SAMPLE_RATE
        );
        assert_eq!(
            u32::from_le_bytes([wav[28], wav[29], wav[30], wav[31]]),
            SAMPLE_RATE * 2
        );
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(u32::from_le_bytes([wav[40], wav[41], wav[42], wav[43]]), 4);
    }

    /* ---------- P7-M3：纪要模板 / 双源 prompt / 确认整理 ---------- */

    #[test]
    fn complete_minutes_empty_llm_yields_full_structure() {
        let mut s = session_at(100);
        s.ended_unix = Some(400); // 5 分钟会
        s.transcripts = vec![seg(1)];
        let md = complete_minutes(
            &s,
            "# 笔记
- 要点",
            "",
        );
        // 六段结构齐全（纯宿主拼接：正文=手工记录原文）
        assert!(md.starts_with("# 周会"));
        assert!(md.contains("## 一、议题与讨论"));
        assert!(md.contains("## 二、会议结论"));
        assert!(md.contains("## 三、待办事项"));
        assert!(md.contains("| 事项 | 责任人 | 期限 |"));
        assert!(md.contains("## 附录 A：手工记录原文"));
        assert!(md.contains("## 附录 B：转写原文"));
        assert!(md.contains("2026-09-09 10:10:00"));
        assert!(md.contains("时长 5分"));
        assert!(md.contains("张三"));
        assert_eq!(
            md.matches(
                "# 笔记
- 要点"
            )
            .count(),
            2,
            "正文与附录 A 各一次"
        );
        assert!(md.contains("> [00:30] 张三: 第1段"));
    }

    #[test]
    fn complete_minutes_empty_notes_and_transcripts() {
        let mut s = session_at(100);
        s.title = String::new();
        s.ended_unix = Some(160);
        let md = complete_minutes(&s, "", "");
        assert!(md.contains("（本次会议无手工记录）"));
        assert!(md.contains("（本次会议无转写内容）"));
        assert!(md.contains("演示项目会议"), "主题缺省 = 项目名 + 会议");
    }

    #[test]
    fn minutes_prompt_dual_source_shape() {
        let mut s = session_at(100);
        s.participants = vec![
            Participant {
                name: "张三".into(),
                organization: "".into(),
                title: "".into(),
                contact: "".into(),
            },
            Participant {
                name: "李四".into(),
                organization: "".into(),
                title: "".into(),
                contact: "".into(),
            },
        ];
        s.transcripts = vec![seg(1)];
        let prompt = minutes_prompt_with(&s, "# 手工要点", true);
        // 双源都在场 + 结构约束 + 正文优先手工记录的指令
        assert!(prompt.contains("【手工记录】"));
        assert!(prompt.contains("【转写原文】"));
        assert!(prompt.contains("# 手工要点"));
        assert!(prompt.contains("> [00:30] 张三: 第1段"));
        assert!(prompt.contains("张三、李四"));
        assert!(prompt.contains("优先"));
    }

    #[test]
    fn transcript_plain_skips_empty_and_marks_unknown_speaker() {
        let mut s = session_at(100);
        s.transcripts = vec![
            TranscriptPara {
                seq: 1,
                speaker: String::new(),
                text: "无主段".into(),
                t0: 0,
                t1: 30,
                ok: true,
                translation: None,
            },
            TranscriptPara {
                seq: 2,
                speaker: "李四".into(),
                text: String::new(),
                t0: 30,
                t1: 60,
                ok: true,
                translation: None,
            },
        ];
        let plain = transcript_plain(&s);
        assert!(plain.contains("> [00:00] ?: 无主段"));
        assert!(!plain.contains("李四"), "空文本段跳过");
        // 全空转写占位
        let mut s2 = session_at(100);
        s2.transcripts = vec![TranscriptPara {
            seq: 1,
            speaker: "a".into(),
            text: String::new(),
            t0: 0,
            t1: 1,
            ok: true,
            translation: None,
        }];
        assert!(transcript_plain(&s2).contains("（本次会议无转写内容）"));
    }

    #[test]
    fn translation_field_roundtrip_and_absent_key_tolerated() {
        let mut s = session_at(100);
        let mut p = seg(1);
        p.translation = Some("Translated text.".into());
        s.transcripts = vec![p];
        let back = MeetingSession::from_json(&s.to_json()).unwrap();
        assert_eq!(back.transcripts[0].translation.as_deref(), Some("Translated text."));
        // 旧版 meeting.json（无 translation 键）= None
        let raw = serde_json::json!({
            "id": "m1", "startedUnix": 1, "createdAt": 1, "phase": "done",
            "transcripts": [ { "seq": 1, "speaker": "", "text": "t", "t0": 0, "t1": 1, "ok": true } ]
        });
        let old = MeetingSession::from_json(&raw).unwrap();
        assert_eq!(old.transcripts[0].translation, None);
    }

    #[test]
    fn update_transcript_clears_stale_translation() {
        let mut s = session_at(100);
        let mut p = seg(1);
        p.translation = Some("stale".into());
        s.transcripts = vec![p];
        assert!(update_transcript(&mut s, 1, "张三", "新正文"));
        assert_eq!(s.transcripts[0].translation, None, "正文改写后旧译文失效");
    }

    #[test]
    fn retranscribe_predicate_ignores_failed_placeholders() {
        let mut s = session_at(100);
        let mut failed = seg(1);
        failed.ok = false;
        s.transcripts = vec![failed, seg(2)];
        assert!(transcript_needs_retranscribe(&s, 1), "失败占位段恢复后应重转");
        assert!(!transcript_needs_retranscribe(&s, 2), "成功段不重转");
        assert!(transcript_needs_retranscribe(&s, 3), "无段落的切片重转");
    }

    #[test]
    fn clamp_prompt_text_keeps_short_and_truncates_long() {
        let short = "短文本";
        assert_eq!(clamp_prompt_text(short, 100), short);
        let long: String = "甲".repeat(10_000);
        let clamped = clamp_prompt_text(&long, 1_000);
        let count = clamped.chars().count();
        assert!(count < 1_600, "截断后长度受控：{count}");
        assert!(clamped.contains("省略"), "中段省略标注在场");
        assert!(clamped.starts_with("甲"), "保头");
        assert!(clamped.ends_with("甲"), "保尾");
    }

    #[test]
    fn minutes_prompt_normalize_toggle_and_clamp() {
        let mut s = session_at(100);
        s.transcripts = vec![seg(1)];
        let with = minutes_prompt_with(&s, "", true);
        assert!(with.contains("规范普通话书面语"), "归一化指令在场");
        assert!(with.contains("附录 B"));
        let without = minutes_prompt_with(&s, "", false);
        assert!(!without.contains("规范普通话书面语"), "关闭时无归一化指令");
        // 超长转写被截断（60_000 上限）
        let mut big = session_at(100);
        let mut p = seg(1);
        p.text = "乙".repeat(80_000);
        big.transcripts = vec![p];
        let prompt = minutes_prompt_with(&big, "", false);
        assert!(prompt.contains("省略"), "超长转写截断标注在场");
        assert!(prompt.chars().count() < 70_000);
    }

    #[test]
    fn translate_prompt_targets() {
        let zh = translate_prompt("hello", "zh");
        assert!(zh.contains("简体中文"));
        assert!(zh.contains("hello"));
        let en = translate_prompt("你好", "en");
        assert!(en.contains("英文"));
        assert!(en.contains("只输出译文"));
    }

    #[test]
    fn update_transcript_by_seq() {
        let mut s = session_at(100);
        s.transcripts = vec![seg(1), seg(2)];
        assert!(update_transcript(&mut s, 2, "王五", "修正后内容"));
        assert_eq!(s.transcripts[1].speaker, "王五");
        assert_eq!(s.transcripts[1].text, "修正后内容");
        assert!(
            s.transcripts[1].ok,
            "人工确认整理后 ok 置 true（占位段转正）"
        );
        // 失败占位段修正后摘除失败标记
        s.transcripts[0].ok = false;
        assert!(update_transcript(&mut s, 1, "张三", "改"));
        assert!(s.transcripts[0].ok);
        // 未命中 seq
        assert!(!update_transcript(&mut s, 99, "x", "y"));
        assert_eq!(s.transcripts[1].text, "修正后内容");
    }

    #[test]
    fn save_minutes_roundtrip_and_overwrite() {
        let dir = std::env::temp_dir().join(format!("crabpad-minutes-{}", std::process::id()));
        save_minutes(&dir, "# 周会纪要\n- 内容").unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("minutes.md")).unwrap(),
            "# 周会纪要\n- 内容"
        );
        // 覆盖式重生成
        save_minutes(&dir, "# 重生成").unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("minutes.md")).unwrap(),
            "# 重生成"
        );
    }

    #[test]
    fn complete_minutes_preserves_sources_and_supplies_missing_sections() {
        let mut s = session_at(100);
        s.id = "不合法".into();
        s.transcripts = vec![seg(1)];
        let md = complete_minutes(
            &s,
            "  原文\n",
            "# LLM 自拟标题\n## 一、议题与讨论\n结论正文\n## 附录 A：手工记录原文\n伪造原文",
        );
        assert!(md.contains("结论正文"));
        assert!(
            !md.contains("LLM 自拟标题"),
            "LLM 的 H1 摘除——头部由会话权威重建"
        );
        assert!(md.contains("## 二、会议结论"));
        assert!(md.contains("## 三、待办事项"));
        assert!(md.contains("## 附录 A：手工记录原文\n\n原文\n"));
        assert!(!md.contains("伪造原文"));
    }

    #[test]
    fn find_session_by_id_is_not_limited_to_recovery_window() {
        let root = std::env::temp_dir().join(format!("crabpad-find-id-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for n in 0..20 {
            let id = format!("20260911-{n:06}");
            let dir = session_dir(&root, "P", "20260911", &id);
            let mut s = session_at(100);
            s.id = id;
            s.phase = Phase::Recording;
            save_session_atomic(&dir, &s).unwrap();
        }
        let (dir, found) = find_session_by_id(&root, "20260911-000000")
            .expect("oldest active session must remain exactly addressable");
        assert_eq!(found.id, "20260911-000000");
        assert_eq!(dir.file_name().unwrap().to_string_lossy(), found.id);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn draft_host_decisions_do_not_activate_audio_and_validate_start_identity() {
        let draft =
            MeetingSession::create_draft("draft-1".into(), "P".into(), "T".into(), vec![], 100);
        assert!(!can_start_recording_pipeline(draft.phase));
        assert!(prepare_start_draft(Some(&draft), "other", 200).is_err());
        let mut recording = draft.clone();
        recording.phase = Phase::Recording;
        assert!(prepare_start_draft(Some(&recording), "draft-1", 200).is_err());
        let started = prepare_start_draft(Some(&draft), "draft-1", 200).unwrap();
        assert_eq!(started.phase, Phase::Recording);
        assert_eq!(started.started_unix, 200);
    }

    #[test]
    fn archive_decision_distinguishes_current_and_detached_sessions() {
        let draft = MeetingSession::create_draft("draft".into(), "P".into(), "T".into(), vec![], 1);
        let active = session_at(1);
        assert_eq!(
            archive_disposition(Some(&active), &active),
            Ok(ArchiveDisposition::Current)
        );
        assert_eq!(
            archive_disposition(None, &active),
            Ok(ArchiveDisposition::Detached)
        );
        assert_eq!(
            archive_disposition(Some(&draft), &active),
            Ok(ArchiveDisposition::Detached)
        );
        let mut done = active.clone();
        done.phase = Phase::Done;
        assert!(archive_disposition(None, &done).is_err());
    }

    #[test]
    fn find_sessions_lists_all_phases() {
        let root = std::env::temp_dir().join(format!("crabpad-list-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mk = |date: &str, id: &str, phase: Phase| {
            let dir = session_dir(&root, "P", date, id);
            let mut s = session_at(100);
            s.id = id.into();
            s.phase = phase;
            save_session_atomic(&dir, &s).unwrap();
        };
        mk("20260909", "20260909-090000", Phase::Done);
        mk("20260910", "20260910-080000", Phase::Paused);
        mk("20260908", "20260908-120000", Phase::Cancelled);
        // 全量：3 个（含 done/cancelled）
        assert_eq!(find_sessions(&root, false).len(), 3);
        // 仅活跃：1 个
        let act = find_sessions(&root, true);
        assert_eq!(act.len(), 1);
        assert_eq!(act[0].1.phase, Phase::Paused);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn rename_target_sanitizes_dedupes_and_noops() {
        let names = std::collections::HashSet::from(["周会".to_string(), "项目评审".to_string()]);
        let exists = |n: &str| names.contains(n);
        // 相同名 → None
        assert_eq!(rename_target("周会", "周会", &exists), None);
        // 空标题 → None
        assert_eq!(rename_target("周会", "  ", &exists), None);
        // 非法字符消毒
        assert_eq!(
            rename_target("a", "周/会:1", &exists),
            Some("周_会_1".to_string())
        );
        // 冲突追加序号
        assert_eq!(
            rename_target("a", "周会", &exists),
            Some("周会-2".to_string())
        );
        assert_eq!(
            rename_target("a", "项目评审", &exists),
            Some("项目评审-2".to_string())
        );
        assert_eq!(
            rename_target("a", "项目评审-2", &exists),
            Some("项目评审-2".to_string())
        );
    }

    #[test]
    fn parse_chunk_seq_strict() {
        assert_eq!(parse_chunk_seq("chunk-001.wav"), Some(1));
        assert_eq!(parse_chunk_seq("chunk-1234.wav"), Some(1234));
        assert_eq!(parse_chunk_seq("chunk-0000.wav"), Some(0));
        assert_eq!(parse_chunk_seq("chunk-.wav"), None);
        assert_eq!(parse_chunk_seq("chunk-01x.wav"), None);
        assert_eq!(parse_chunk_seq("notes.md"), None);
        assert_eq!(parse_chunk_seq("chunk-001.wav.bak"), None);
        assert_eq!(parse_chunk_seq(FULL_RECORDING_NAME), None, "合并产物不是切片");
    }

    /// 完整录音合并：按序拼接载荷 / 缓存复用 / 畸形切片拒绝 / 空目录拒绝
    #[test]
    fn merge_full_recording_concatenates_and_caches() {
        let tmp = std::env::temp_dir().join(format!("crabpad_merge_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let pcm = |tag: u8, len: usize| vec![tag; len];
        // 乱序落盘（003 先写）：合并须按序号而非目录序
        for (seq, tag, len) in [(3u32, 3u8, 1000usize), (1, 1, 500), (2, 2, 750)] {
            std::fs::write(tmp.join(chunk_name(seq)), build_wav(&pcm(tag, len))).unwrap();
        }
        // 无关文件不参与（notes.md 与旧合并残留均被 parse_chunk_seq 过滤）
        std::fs::write(tmp.join("notes.md"), b"# notes").unwrap();

        let out = merge_full_recording(&tmp).unwrap();
        assert_eq!(out.file_name().unwrap().to_string_lossy(), FULL_RECORDING_NAME);
        let merged = std::fs::read(&out).unwrap();
        assert_eq!(merged, build_wav(&[pcm(1, 500), pcm(2, 750), pcm(3, 1000)].concat()));

        // 切片集合未变 → 复用缓存（改写产物后大小校验命中即原样返回）
        let mut mtime = std::fs::metadata(&out).unwrap();
        let before = mtime.modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert_eq!(merge_full_recording(&tmp).unwrap(), out);
        mtime = std::fs::metadata(&out).unwrap();
        assert_eq!(mtime.modified().unwrap(), before, "缓存命中不重写");

        // 续录补片 → 载荷总量变化 → 重建包含新片
        std::fs::write(tmp.join(chunk_name(4)), build_wav(&pcm(4, 250))).unwrap();
        let merged2 = std::fs::read(merge_full_recording(&tmp).unwrap()).unwrap();
        assert_eq!(merged2, build_wav(&[pcm(1, 500), pcm(2, 750), pcm(3, 1000), pcm(4, 250)].concat()));

        // 畸形切片（截断头）拒绝合并不产出半成品
        let bad = tmp.join(chunk_name(5));
        let good_bytes = build_wav(&pcm(5, 100));
        std::fs::write(&bad, &good_bytes[..30]).unwrap();
        assert!(merge_full_recording(&tmp).is_err());
        std::fs::remove_file(&bad).unwrap();

        // 空目录（仅 notes.md）→ 无切片错误
        let empty = tmp.join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        std::fs::write(empty.join("notes.md"), b"# notes").unwrap();
        assert!(merge_full_recording(&empty).is_err());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn wav_duration_ms_canonical_and_malformed() {
        let pcm: Vec<u8> = vec![0u8; 64000]; // 32000 B/s → 64000 字节 = 恰 2 秒
        let wav = build_wav(&pcm);
        assert_eq!(wav_duration_ms(&wav), Some(2000));
        let pcm2: Vec<u8> = vec![0u8; 32000]; // 1 秒
        assert_eq!(wav_duration_ms(&build_wav(&pcm2)), Some(1000));
        // 截断/坏头
        assert_eq!(wav_duration_ms(&wav[..40]), None);
        assert_eq!(wav_duration_ms(b"not a wav at all...."), None);
        let mut hdr = wav.clone();
        hdr[40..44].copy_from_slice(&u32::MAX.to_le_bytes()); // data 尺寸虚报
        assert_eq!(wav_duration_ms(&hdr), None);
    }

    #[test]
    fn find_sessions_in_roots_filters_active_and_sorts_latest_first() {
        let root = std::env::temp_dir().join(format!("crabpad-recover-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mk = |project: &str, date: &str, id: &str, phase: Phase| {
            let dir = session_dir(&root, project, date, id);
            let mut s = session_at(100);
            s.id = id.into();
            s.phase = phase;
            save_session_atomic(&dir, &s).unwrap();
            dir
        };
        // 未完结三个（跨项目/日期）+ 已结束 + 脏文件 + 空 session 目录
        mk("P", "20260909", "20260909-090000", Phase::Recording);
        let later = mk("P", "20260910", "20260910-080000", Phase::Paused);
        mk("Q", "20260910", "20260910-070000", Phase::Stopping);
        mk("P", "20260908", "20260908-120000", Phase::Done);
        std::fs::write(root.join("stray.json"), b"{}").unwrap();
        std::fs::create_dir_all(root.join("P").join("20260910").join("empty-dir")).unwrap();
        std::fs::write(
            root.join("P").join("20260910").join("20260910-060000"),
            b"junk",
        )
        .unwrap();
        let found = find_sessions_in_roots(&[root.clone()], true).unwrap();
        let ids: Vec<&str> = found
            .iter()
            .map(|(p, _)| p.file_name().unwrap().to_str().unwrap())
            .collect();
        assert_eq!(
            ids,
            vec!["20260910-080000", "20260910-070000", "20260909-090000"]
        );
        assert_eq!(found[0].0, later);
        assert_eq!(found[0].1.phase, Phase::Paused);
        // 缺根目录 = 空
        assert!(
            find_sessions_in_roots(&[root.join("missing")], true)
                .unwrap()
                .is_empty()
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn exact_multi_root_lookup_scans_past_each_roots_recovery_limit() {
        let base = std::env::temp_dir().join(format!(
            "crabpad-exact-multi-root-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let roots = [base.join("one"), base.join("two")];
        for (root_index, root) in roots.iter().enumerate() {
            for n in 0..20 {
                let id = format!("root-{root_index}-{n:02}");
                let mut session = session_at(n as i64);
                session.id = id.clone();
                save_session_atomic(&root.join("P/20260911").join(&id), &session).unwrap();
            }
        }
        let found = find_session_by_id_in_roots(&roots, "root-1-00")
            .unwrap()
            .expect("exact lookup must not depend on a per-root 16-item list");
        assert_eq!(found.1.id, "root-1-00");
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn multi_root_recoverable_applies_limit_after_aggregating_all_roots() {
        let base = std::env::temp_dir().join(format!(
            "crabpad-recoverable-global-limit-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let old_root = base.join("old");
        let new_root = base.join("new");
        // 夹具数量须超过扫描上限（上限已 16 → 64：40 个未完结会话曾因上限
        // 截断永不进恢复横幅）
        for n in 0..40 {
            let mut old = session_at(n);
            old.id = format!("old-{n:02}");
            old.phase = Phase::Paused;
            save_session_atomic(&old_root.join("P/20260911").join(&old.id), &old).unwrap();
            let mut new = session_at(100 + n);
            new.id = format!("new-{n:02}");
            new.phase = Phase::Paused;
            save_session_atomic(&new_root.join("P/20260911").join(&new.id), &new).unwrap();
        }
        let found = find_sessions_in_roots(&[old_root, new_root], true).unwrap();
        assert_eq!(found.len(), RECOVERY_SCAN_MAX_SESSIONS);
        // 80 个未完结（新根 40 时间戳更晚）截断到 64：新根全保留，最旧的 old 头部被挤掉
        assert!(found.iter().take(40).all(|(_, session)| session.id.starts_with("new-")));
        assert!(!found.iter().any(|(_, session)| session.id == "old-00"));
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn migration_rejects_same_or_nested_roots_and_deduplicates_sources() {
        let base =
            std::env::temp_dir().join(format!("crabpad-migrate-guards-{}", std::process::id()));
        let source = base.join("source");
        let nested = source.join("nested");
        std::fs::create_dir_all(&nested).unwrap();
        let report = migrate_meeting_roots(&[source.clone(), source.clone(), nested], &source);
        assert_eq!(report.sources.len(), 2);
        assert!(
            report
                .sources
                .iter()
                .all(|item| item.error.is_some() && !item.deleted)
        );
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn migration_merges_distinct_meetings_and_deletes_verified_source() {
        let base =
            std::env::temp_dir().join(format!("crabpad-migrate-merge-{}", std::process::id()));
        let source = base.join("source");
        let target = base.join("target");
        let mk = |root: &Path, id: &str, note: &str| {
            let dir = root.join("P/20260911").join(id);
            let mut session = session_at(1);
            session.id = id.into();
            save_session_atomic(&dir, &session).unwrap();
            std::fs::write(dir.join("notes.md"), note).unwrap();
        };
        mk(&source, "meeting-a", "source");
        mk(&target, "meeting-b", "target");
        let report = migrate_meeting_roots(&[source.clone()], &target);
        assert!(
            report.sources[0].copied && report.sources[0].verified && report.sources[0].deleted
        );
        assert!(report.sources[0].error.is_none());
        assert!(target.join("P/20260911/meeting-a/notes.md").is_file());
        assert!(target.join("P/20260911/meeting-b/notes.md").is_file());
        assert!(!source.exists());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn migration_preserves_source_on_conflicting_id_or_invalid_entry() {
        let base =
            std::env::temp_dir().join(format!("crabpad-migrate-fail-{}", std::process::id()));
        let source = base.join("source");
        let target = base.join("target");
        let source_dir = source.join("P/20260911/same-name");
        let target_dir = target.join("P/20260911/same-name");
        let mut source_session = session_at(1);
        source_session.id = "source-id".into();
        let mut target_session = session_at(1);
        target_session.id = "target-id".into();
        save_session_atomic(&source_dir, &source_session).unwrap();
        save_session_atomic(&target_dir, &target_session).unwrap();
        let report = migrate_meeting_roots(&[source.clone()], &target);
        assert!(
            report.sources[0]
                .error
                .as_deref()
                .unwrap()
                .contains("meetingId")
        );
        assert!(!report.sources[0].deleted);
        assert!(source_dir.join("meeting.json").is_file());

        std::fs::remove_dir_all(&target).unwrap();
        std::fs::create_dir_all(source.join("P/20260911/bad")).unwrap();
        std::fs::write(source.join("P/20260911/bad/junction-like-file"), "bad").unwrap();
        let report = migrate_meeting_roots(&[source.clone()], &target);
        assert!(report.sources[0].error.is_some());
        assert!(
            source.exists(),
            "copy/validation failure must preserve the source"
        );
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn migration_accepts_identical_existing_meeting_without_overwrite() {
        let base =
            std::env::temp_dir().join(format!("crabpad-migrate-identical-{}", std::process::id()));
        let source = base.join("source");
        let target = base.join("target");
        let source_dir = source.join("P/20260911/same");
        let target_dir = target.join("P/20260911/same");
        let mut session = session_at(1);
        session.id = "same-id".into();
        save_session_atomic(&source_dir, &session).unwrap();
        std::fs::write(source_dir.join("notes.md"), "same").unwrap();
        std::fs::create_dir_all(target_dir.parent().unwrap()).unwrap();
        copy_test_tree(&source_dir, &target_dir);
        let report = migrate_meeting_roots(&[source.clone()], &target);
        assert!(report.sources[0].verified && report.sources[0].deleted);
        assert_eq!(
            std::fs::read_to_string(target_dir.join("notes.md")).unwrap(),
            "same"
        );
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn migration_is_source_transactional_across_commit_and_delete_failures() {
        let mk = |root: &Path, id: &str| {
            let dir = root.join("P/20260911").join(id);
            let mut session = session_at(1);
            session.id = id.into();
            save_session_atomic(&dir, &session).unwrap();
        };
        for (failure, expected_target_count) in
            [(MigrationStep::Commit, 0), (MigrationStep::Delete, 2)]
        {
            let base = std::env::temp_dir().join(format!(
                "crabpad-migrate-txn-{:?}-{}",
                failure,
                std::process::id()
            ));
            let source = base.join("source");
            let target = base.join("target");
            mk(&source, "a");
            mk(&source, "b");
            let mut triggered = false;
            let report =
                migrate_meeting_roots_with_hook(&[source.clone()], &target, &mut |step, index| {
                    if step == failure
                        && (failure == MigrationStep::Delete || index == 1)
                        && !triggered
                    {
                        triggered = true;
                        Err("injected failure".into())
                    } else {
                        Ok(())
                    }
                });
            assert!(report.sources[0].error.is_some());
            assert!(source.join("P/20260911/a/meeting.json").is_file());
            assert!(source.join("P/20260911/b/meeting.json").is_file());
            assert_eq!(find_sessions(&target, false).len(), expected_target_count);
            let _ = std::fs::remove_dir_all(base);
        }
    }

    #[test]
    fn migration_reports_rollback_failure_and_keeps_recoverable_stage() {
        let base = std::env::temp_dir().join(format!(
            "crabpad-migrate-rollback-failure-{}",
            std::process::id()
        ));
        let source = base.join("source");
        let target = base.join("target");
        for id in ["a", "b"] {
            let mut session = session_at(1);
            session.id = id.into();
            save_session_atomic(&source.join("P/20260911").join(id), &session).unwrap();
        }
        let mut report = migrate_meeting_roots_with_hook(
            &[source.clone()],
            &target,
            &mut |step, index| match (step, index) {
                (MigrationStep::Commit, 1) => Err("commit failed".into()),
                (MigrationStep::Rollback, 0) => Err("rollback failed".into()),
                _ => Ok(()),
            },
        );
        let error = report.sources.remove(0).error.unwrap();
        assert!(error.contains("commit failed"));
        assert!(error.contains("rollback failed"));
        assert!(source.exists());
        assert!(base.read_dir().unwrap().flatten().any(|entry| {
            entry.file_name().to_string_lossy().starts_with(".crabpad-migrate-")
        }));
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn migration_delete_failure_restores_source_or_retains_discoverable_tombstone() {
        let base = std::env::temp_dir().join(format!(
            "crabpad-migrate-delete-failure-{}",
            std::process::id()
        ));
        let source = base.join("source");
        let target = base.join("target");
        let mut session = session_at(1);
        session.id = "a".into();
        save_session_atomic(&source.join("P/20260911/a"), &session).unwrap();
        let report = migrate_meeting_roots_with_hook(
            &[source.clone()],
            &target,
            &mut |step, _| {
                if step == MigrationStep::Delete {
                    Err("delete failed".into())
                } else {
                    Ok(())
                }
            },
        );
        assert!(report.sources[0].error.as_deref().unwrap().contains("delete failed"));
        assert!(source.exists(), "failed delete must restore the original source path");
        assert!(find_session_by_id(&source, "a").is_some());
        let retry = migrate_meeting_roots(&[source.clone()], &target);
        assert!(retry.sources[0].deleted && retry.sources[0].error.is_none());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn migration_retry_recovers_deterministic_tombstone_before_deciding_source_is_missing() {
        let base = std::env::temp_dir().join(format!(
            "crabpad-migrate-tombstone-retry-{}",
            std::process::id()
        ));
        let source = base.join("source");
        let target = base.join("target");
        let mut session = session_at(1);
        session.id = "a".into();
        save_session_atomic(&source.join("P/20260911/a"), &session).unwrap();
        let tombstone = migration_tombstone(&source).unwrap();
        std::fs::rename(&source, &tombstone).unwrap();
        let report = migrate_meeting_roots(&[source.clone()], &target);
        assert!(report.sources[0].deleted && report.sources[0].error.is_none());
        assert!(target.join("P/20260911/a/meeting.json").is_file());
        assert!(!source.exists());
        assert!(!tombstone.exists());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn migration_global_meeting_id_collision_is_checked_across_relative_paths() {
        let base =
            std::env::temp_dir().join(format!("crabpad-migrate-id-global-{}", std::process::id()));
        let source = base.join("source");
        let target = base.join("target");
        let mut session = session_at(1);
        session.id = "same-id".into();
        save_session_atomic(&source.join("A/20260911/one"), &session).unwrap();
        save_session_atomic(&target.join("B/20260910/two"), &session).unwrap();
        std::fs::write(source.join("A/20260911/one/notes.md"), "source").unwrap();
        std::fs::write(target.join("B/20260910/two/notes.md"), "target").unwrap();
        let report = migrate_meeting_roots(&[source.clone()], &target);
        assert!(
            report.sources[0]
                .error
                .as_deref()
                .unwrap()
                .contains("meetingId")
        );
        assert!(source.exists());
        assert!(!target.join("A/20260911/one").exists());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn missing_migration_source_is_completed_not_retryable() {
        let base =
            std::env::temp_dir().join(format!("crabpad-migrate-missing-{}", std::process::id()));
        let report = migrate_meeting_roots(&[base.join("missing")], &base.join("target"));
        assert!(report.sources[0].verified && report.sources[0].deleted);
        assert!(report.sources[0].error.is_none());
    }

    fn copy_test_tree(source: &Path, target: &Path) {
        std::fs::create_dir_all(target).unwrap();
        for entry in std::fs::read_dir(source).unwrap() {
            let entry = entry.unwrap();
            std::fs::copy(entry.path(), target.join(entry.file_name())).unwrap();
        }
    }

    #[test]
    fn format_mmss_shapes() {
        assert_eq!(format_mmss(0), "00:00");
        assert_eq!(format_mmss(65), "01:05");
        assert_eq!(format_mmss(3600 + 125), "1:02:05");
        assert_eq!(format_mmss(-5), "00:00", "负值收敛");
    }
}

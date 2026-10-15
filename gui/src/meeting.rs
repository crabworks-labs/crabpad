//! 会议纪要（A.21）：会话模型 / 存储树 / 状态机 / 出站线形。
//!
//! 老架构 `src/meeting.rs`（123KB）+ `src/meeting_host.rs`（184KB）总体量含
//! WASAPI 采集、切片器、ASR 管线（whisper-server 子进程 / sherpa CLI / 云端
//! HTTP）、LLM 总结与翻译、SQLite FTS 检索索引。新架构（零 WebView2、零
//! 音频栈）本轮按「先骨架后管线」移植其中**与音频/ASR/LLM/DB 无关的纯 Rust
//! 切片**：会话模型 + 三级存储树 + 状态机 + 会话落盘/恢复 + 历史扫描 +
//! 目录重命名 + 出站线形。老架构同名函数语义逐条对齐（含 error 文案），
//! 便于两端契约单测独立通过。
//!
//! 有意为「无音频栈」构建保留的差异（均在台账 §1.4 登记）：
//! - `recordings()` 恒空（本构建不产生 `chunk-NNN.wav`）；
//! - `localEngine { bundled:false, running:false }`（无本地引擎可探测）；
//! - `llmConfigured:false`（无 LLM 客户端）；
//! - 录音/ASR/LLM 入站命令走**如实失败回包**（老架构录音启动失败的同一条
//!   失败路径线形），不静默丢包、不让前端悬挂等待。

use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// 空/非法项目名回退值（老 `meeting::DEFAULT_PROJECT`）
pub const DEFAULT_PROJECT: &str = "默认会议";

// 与老 `bridge.rs` 白名单同口径的长度闸（超限 = 丢包，前端不感知）
pub const MEETING_ID_MAX: usize = 128;
pub const MEETING_TITLE_MAX: usize = 256;
pub const MEETING_PROJECT_MAX: usize = 128;
pub const MEETING_PARTICIPANTS_MAX: usize = 128;
pub const PARTICIPANT_FIELD_MAX: usize = 256;

/* ---------- 本地时刻（GetLocalTime，零新增 windows-sys feature） ---------- */

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLocalTime(out: *mut SystemTime);
}

/// UNIX 秒（时钟回拨等异常回 0；elapsed 侧已 clamp）
pub fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// 本地当前时刻分解（已是本地时区）。失败字段全 0（调用方兜底）
pub fn local_now_parts() -> (u16, u16, u16, u16, u16, u16) {
    let mut st = SystemTime::default();
    unsafe { GetLocalTime(&mut st) };
    (
        st.year, st.month, st.day, st.hour, st.minute, st.second,
    )
}

pub fn date_str(y: u16, m: u16, d: u16) -> String {
    format!("{y:04}{m:02}{d:02}")
}

/// 会话 id 形状 yyyymmdd-HHMMSS（与目录名同源）
pub fn stamp_str(y: u16, m: u16, d: u16, hh: u16, mm: u16, ss: u16) -> String {
    format!("{}-{hh:02}{mm:02}{ss:02}", date_str(y, m, d))
}

/* ---------- 状态机 ---------- */

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Draft,
    Idle,
    Recording,
    Paused,
    Stopping,
    Done,
    Cancelled,
}

impl Phase {
    pub fn as_str(self) -> &'static str {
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
    pub fn from_str(s: &str) -> Phase {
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

    pub fn is_active(self) -> bool {
        matches!(self, Phase::Recording | Phase::Paused | Phase::Stopping)
    }
}

/// 状态机输入事件（桥命令的宿主侧抽象）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeetingEv {
    Start,
    Pause,
    Resume,
    Stop,
    /// Stopping → Done（老架构 M1 由 Stop 链立即续发；本构建同理）
    Finish,
    Cancel,
}

/// 状态机输出（宿主据此回包/推事件）
#[derive(Clone, Debug, PartialEq)]
pub enum MeetingOut {
    Error(String),
    StateChanged(Phase),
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

/// 状态机转移（纯函数）：合法转移改写会话并回 StateChanged，否则 Error（会话不动）
pub fn advance(s: &mut MeetingSession, ev: MeetingEv, now_unix: i64) -> MeetingOut {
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

/* ---------- 参会人 ---------- */

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Participant {
    pub name: String,
    pub organization: String,
    pub title: String,
    pub contact: String,
}

impl Participant {
    pub fn from_json(v: &Value) -> Option<Self> {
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
            title: v.get("title").and_then(Value::as_str).unwrap_or("").to_string(),
            contact: v
                .get("contact")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        })
    }

    pub fn to_json(&self) -> Value {
        json!({
            "name": self.name, "organization": self.organization,
            "title": self.title, "contact": self.contact,
        })
    }
}

/// 入站参会人数组解析（**必须为对象数组**，与老 `bridge.rs::parse_participants`
/// 同口径：字符串条目 = 非法整条丢包——老架构有回归单测钉死此语义）
pub fn parse_participants(v: Option<&Value>) -> Result<Vec<Participant>, String> {
    let Some(array) = v.and_then(Value::as_array) else {
        return Err("participants 须为数组".into());
    };
    if array.len() > MEETING_PARTICIPANTS_MAX {
        return Err("participants 过多".into());
    }
    array
        .iter()
        .map(|item| {
            let object = item.as_object().ok_or_else(|| "participant 须为对象".to_string())?;
            let field = |name: &str| -> Result<String, String> {
                let value = object.get(name).and_then(Value::as_str).unwrap_or("").trim();
                if value.chars().count() > PARTICIPANT_FIELD_MAX {
                    return Err(format!("participant.{name} 过长"));
                }
                Ok(value.to_string())
            };
            let name = field("name")?;
            if name.is_empty() {
                return Err("participant.name 不能为空".into());
            }
            Ok(Participant {
                name,
                organization: field("organization")?,
                title: field("title")?,
                contact: field("contact")?,
            })
        })
        .collect()
}

/* ---------- 转写段 ---------- */

/// 转写段落（meeting.json transcripts 数组元素；与前端 TranscriptSegment 镜像）
#[derive(Clone, Debug, PartialEq)]
pub struct TranscriptPara {
    pub seq: u32,
    pub speaker: String,
    pub text: String,
    pub t0: i64,
    pub t1: i64,
    pub ok: bool,
    pub translation: Option<String>,
}

impl TranscriptPara {
    /// 序列化单点：meeting.json / status / open 回包 / transcript 事件同形状
    pub fn to_json(&self) -> Value {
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

/* ---------- 会话 ---------- */

#[derive(Clone, Debug)]
pub struct MeetingSession {
    /// 会话 id = 目录名 = yyyymmdd-HHMMSS（本地时间，建会瞬间）
    pub id: String,
    /// 所属项目（已消毒目录名；空 = 默认会议）
    pub project: String,
    pub title: String,
    pub participants: Vec<Participant>,
    pub phase: Phase,
    /// 会话创建时刻（UNIX 秒）；草稿启动后保持不变
    pub created_at: i64,
    /// 会议实际开始时刻（计时起点）
    pub started_unix: i64,
    pub ended_unix: Option<i64>,
    /// 暂停累计秒（elapsed = now - started - paused_total - 当前暂停段）
    pub paused_total_secs: i64,
    pub paused_at_unix: Option<i64>,
    pub chunks_done: u32,
    pub chunks_total: u32,
    /// 已落盘切片数（chunk-NNN.wav 序号基准）
    pub chunk_seq: u32,
    pub transcripts: Vec<TranscriptPara>,
    pub last_transcript: Option<String>,
}

impl MeetingSession {
    /// 新会话（phase=Recording；elapsed 由此刻起算）
    pub fn new(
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

    /// 建草稿会（不启动计时；meetingCreateDraft 专用）
    pub fn create_draft(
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

    /// 草稿 → 录音（仅 draft 可启动）
    pub fn start_draft(&mut self, now_unix: i64) -> bool {
        if self.phase != Phase::Draft {
            return false;
        }
        self.started_unix = now_unix;
        self.phase = Phase::Recording;
        true
    }

    /// 会议已计时秒数（暂停段剔除；未开始/已结束按端点收敛）
    pub fn elapsed_secs(&self, now_unix: i64) -> i64 {
        if self.phase == Phase::Draft {
            return 0;
        }
        let cur_pause = self.paused_at_unix.map_or(0, |at| (now_unix - at).max(0));
        (now_unix - self.started_unix - self.paused_total_secs - cur_pause).max(0)
    }

    pub fn to_json(&self) -> Value {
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

    pub fn from_json(v: &Value) -> Option<MeetingSession> {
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

/* ---------- 存储树 ---------- */

/// 目录名消毒：Windows 非法字符与控制符替下划线、去首尾空白、截断 64 字符
/// （字符级，防多字节截半）；空/纯非法 → 默认项目名；另挡 `.`/`..`
pub fn sanitize_component(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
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

/// 会话目录构建：`<存储根>\<项目|"默认会议">\<yyyymmdd>\<yyyymmdd-HHMMSS>\`
/// id 为空 = 返回场次父目录本身。**不得用 `join("")`** 拼——空段会产生尾随
/// 分隔符，`parent()` 把日期层当文件名剥掉（老架构 P0 回归教训）
pub fn session_dir(root: &Path, project: &str, date: &str, id: &str) -> PathBuf {
    let proj = sanitize_component(project);
    let dir = root.join(proj).join(date);
    if id.is_empty() {
        dir
    } else {
        dir.join(id)
    }
}

/// 独占分配会话目录：`create_dir` 是权威的免竞态分配；冲突按稳定数字后缀推进
pub fn allocate_session_dir(
    root: &Path,
    project: &str,
    date: &str,
    id: &str,
) -> Result<(PathBuf, String), String> {
    let parent = session_dir(root, project, date, "");
    std::fs::create_dir_all(&parent).map_err(|e| format!("创建会议日期目录失败: {e}"))?;
    for n in 1..1000u32 {
        let candidate_id = if n == 1 { id.to_string() } else { format!("{id}-{n}") };
        let candidate = parent.join(&candidate_id);
        match std::fs::create_dir(&candidate) {
            Ok(()) => return Ok((candidate, candidate_id)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("创建会话目录失败: {e}")),
        }
    }
    Err("无法分配唯一会议目录".into())
}

/// 会话目录重命名目标（主题 → 文件夹名）：空标题/同名 → None（幂等）；
/// 同层冲突追加 -2/-3… 直到空闲（exists 回调注入便于测试）
pub fn rename_target(
    current_name: &str,
    title: &str,
    exists: &dyn Fn(&str) -> bool,
) -> Option<String> {
    if title.trim().is_empty() {
        return None;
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

/// 目录且非符号链接/reparse point（Windows 目录 reparse 逐项遍历有环回风险）
fn dir_without_reparse(entry: &std::fs::DirEntry) -> bool {
    entry
        .file_type()
        .map(|t| t.is_dir() && !t.is_symlink())
        .unwrap_or(false)
}

/* ---------- 落盘 / 恢复 ---------- */

/// 原子写：同目录临时文件 + rename（防写一半崩溃留下半截 JSON/notes）
fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).map_err(|e| format!("写临时文件失败: {e}"))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("替换目标失败: {e}"))?;
    Ok(())
}

/// 会话落盘（meeting.json，每次状态变更/段落完成即写）
pub fn save_session_atomic(dir: &Path, s: &MeetingSession) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("创建会话目录失败: {e}"))?;
    atomic_write(&dir.join("meeting.json"), s.to_json().to_string().as_bytes())
}

/// 会话恢复（崩溃恢复源；缺失/解析失败一律 Err，调用方按无会话处理）
pub fn load_session(dir: &Path) -> Result<MeetingSession, String> {
    let raw = std::fs::read_to_string(dir.join("meeting.json"))
        .map_err(|e| format!("读取 meeting.json 失败: {e}"))?;
    let v: Value = serde_json::from_str(&raw).map_err(|e| format!("meeting.json 解析失败: {e}"))?;
    MeetingSession::from_json(&v).ok_or_else(|| "meeting.json 字段缺失".to_string())
}

/// 手工记录落盘（notes.md，自包含可独立打开）
pub fn save_notes(dir: &Path, text: &str) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("创建会话目录失败: {e}"))?;
    atomic_write(&dir.join("notes.md"), text.as_bytes())
}

pub fn load_notes(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("notes.md")).unwrap_or_default()
}

pub fn load_minutes(dir: &Path) -> Option<String> {
    std::fs::read_to_string(dir.join("minutes.md")).ok()
}

/* ---------- 切片账目 / 查询 ---------- */

/// 音频切片文件名：chunk-001.wav（三位零填充，>999 自然进位不截断）
pub fn chunk_name(index: u32) -> String {
    format!("chunk-{index:03}.wav")
}

/// 切片文件名 → 序号（严格匹配自身产出的命名）
pub fn parse_chunk_seq(name: &str) -> Option<u32> {
    let rest = name.strip_prefix("chunk-")?.strip_suffix(".wav")?;
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    rest.parse::<u32>().ok()
}

/// 会话目录切片枚举（按序号升序）。本构建不产切片 → 恒空（如实）
pub fn recordings(dir: &Path) -> Vec<String> {
    let mut found: Vec<(u32, String)> = std::fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            parse_chunk_seq(&name).map(|seq| (seq, name))
        })
        .collect();
    found.sort_unstable_by_key(|(seq, _)| *seq);
    found.into_iter().map(|(_, name)| name).collect()
}

/// 权威文件按 id 查找（无老架构多根与 16 条上限——新架构单根）
pub fn find_session_by_id(root: &Path, id: &str) -> Option<(PathBuf, MeetingSession)> {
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

/// 会话扫描（历史列表）：最新优先；only_active=false 时含全部阶段
pub fn find_sessions(root: &Path, only_active: bool) -> Vec<(PathBuf, MeetingSession)> {
    let mut out: Vec<(PathBuf, MeetingSession)> = Vec::new();
    let Ok(projects) = std::fs::read_dir(root) else {
        return out;
    };
    let mut projects: Vec<_> = projects
        .flatten()
        .filter(dir_without_reparse)
        .map(|e| e.path())
        .collect();
    projects.sort_unstable();
    for project in projects {
        let Ok(dates) = std::fs::read_dir(&project) else {
            continue;
        };
        let mut dates: Vec<_> = dates
            .flatten()
            .filter(dir_without_reparse)
            .map(|e| e.path())
            .collect();
        dates.sort_unstable();
        for date in dates.into_iter().rev() {
            let Ok(sessions) = std::fs::read_dir(&date) else {
                continue;
            };
            let mut sessions: Vec<_> = sessions
                .flatten()
                .filter(dir_without_reparse)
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

/// 草稿启动前置（仅草稿可启动；id 不匹配即拒）
pub fn prepare_start_draft(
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

/* ---------- 出站线形（与老 `bridge.rs` 逐字对齐） ---------- */

/// meetingCreateResult：成功带 meetingId/dir/phase；失败 ok:false + error
pub fn out_create_result(
    meeting_id: Option<&str>,
    dir: Option<&str>,
    phase: Option<&str>,
    error: Option<&str>,
) -> String {
    match error {
        Some(e) => json!({ "t": "meetingCreateResult", "ok": false, "error": e }),
        None => json!({
            "t": "meetingCreateResult", "ok": true,
            "meetingId": meeting_id, "dir": dir, "phase": phase,
        }),
    }
    .to_string()
}

/// meetingActionResult（pause/resume/stop/cancel/notes/recordOn/Off/rename/modeOn/Off
/// 共用）：state/seconds 随包携带（前端据此对账本地计时）
pub fn out_action_result(action: &str, state: &str, seconds: i64, error: Option<&str>) -> String {
    match error {
        Some(e) => json!({
            "t": "meetingActionResult", "action": action, "ok": false,
            "state": state, "seconds": seconds, "error": e,
        }),
        None => json!({
            "t": "meetingActionResult", "action": action, "ok": true,
            "state": state, "seconds": seconds,
        }),
    }
    .to_string()
}

/// meetingStatusResult（事件丢失兜底轮询的对账源）
#[allow(clippy::too_many_arguments)]
pub fn out_status_result(
    state: &str,
    seconds: i64,
    chunks_done: u32,
    chunks_total: u32,
    last_transcript: Option<&str>,
    transcripts: &Value,
    participants: &Value,
    created_at: i64,
    recordings: &Value,
    local_engine: &Value,
    llm_ready: bool,
) -> String {
    json!({
        "t": "meetingStatusResult", "state": state, "seconds": seconds,
        "chunksDone": chunks_done, "chunksTotal": chunks_total,
        "lastTranscript": last_transcript,
        "transcripts": transcripts,
        "participants": participants, "createdAt": created_at, "recordings": recordings,
        "localEngine": local_engine,
        "llmConfigured": llm_ready,
    })
    .to_string()
}

pub fn out_list_result(sessions: &Value) -> String {
    json!({ "t": "meetingListResult", "sessions": sessions }).to_string()
}

/// 打开会话结果：成功带会话快照（转写/笔记/纪要全文一次下发）；失败 error。
/// `minutes` 缺纪要时序列化为 `null`（与老宿主同形；前端协议已放宽 null 合法）
#[allow(clippy::too_many_arguments)]
pub fn out_open_result(
    meeting_id: &str,
    dir: &str,
    phase: &str,
    seconds: i64,
    notes: &str,
    minutes: Option<&str>,
    transcripts: &Value,
    participants: &Value,
    created_at: i64,
    recordings: &Value,
    error: Option<&str>,
) -> String {
    match error {
        Some(e) => json!({ "t": "meetingOpenResult", "ok": false, "error": e }),
        None => json!({
            "t": "meetingOpenResult", "ok": true,
            "meetingId": meeting_id, "dir": dir, "phase": phase, "seconds": seconds,
            "notes": notes, "minutes": minutes, "transcripts": transcripts,
            "participants": participants, "createdAt": created_at, "recordings": recordings,
        }),
    }
    .to_string()
}

/// 宿主事件推送（单向）：seq 会话内单调递增防乱序
pub fn out_event(seq: u64, kind: &str, payload: Value) -> String {
    json!({ "t": "meetingEvent", "seq": seq, "kind": kind, "payload": payload }).to_string()
}

/// 本构建的本地转写引擎状态（无音频/ASR 栈 → 恒未就绪，如实上报）
pub fn local_engine_status() -> Value {
    json!({ "bundled": false, "running": false })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tmp_dir(tag: &str) -> PathBuf {
        let mut p = std::env::temp_dir();
        let uniq = format!(
            "crabpad-meeting-{}-{}-{}",
            tag,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        );
        p.push(uniq);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn sanitize_component_replaces_truncates_and_falls_back() {
        assert_eq!(sanitize_component("研发:部/周会*"), "研发_部_周会_");
        assert_eq!(sanitize_component("  "), DEFAULT_PROJECT);
        assert_eq!(sanitize_component("."), DEFAULT_PROJECT);
        assert_eq!(sanitize_component(".."), DEFAULT_PROJECT);
        assert_eq!(sanitize_component("尾部点. "), "尾部点");
        assert_eq!(sanitize_component(&"甲".repeat(80)).chars().count(), 64);
    }

    #[test]
    fn session_dir_is_three_levels_and_empty_id_has_no_trailing_separator() {
        let root = PathBuf::from(r"D:\data");
        let parent = session_dir(&root, "项目A", "20261015", "");
        assert_eq!(parent, root.join("项目A").join("20261015"));
        // 空 id 分支：不得产生尾随分隔符（老 P0「三级树被吞」回归锁）
        assert!(parent.parent().unwrap().ends_with("项目A"));
        assert_eq!(parent.file_name().unwrap(), "20261015");
        let full = session_dir(&root, "项目A", "20261015", "20261015-093000");
        assert_eq!(full.parent().unwrap(), parent);
        assert_eq!(full.file_name().unwrap(), "20261015-093000");
    }

    #[test]
    fn allocate_session_dir_dedupes_collisions() {
        let root = tmp_dir("alloc");
        let (d1, id1) = allocate_session_dir(&root, "P", "20261015", "20261015-093000").unwrap();
        assert_eq!(id1, "20261015-093000");
        assert!(d1.is_dir());
        let (d2, id2) = allocate_session_dir(&root, "P", "20261015", "20261015-093000").unwrap();
        assert_eq!(id2, "20261015-093000-2");
        assert_ne!(d1, d2);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn state_machine_legal_and_illegal_transitions() {
        let mut s = MeetingSession::create_draft("id".into(), "P".into(), "T".into(), vec![], 100);
        assert_eq!(s.phase, Phase::Draft);
        assert_eq!(s.elapsed_secs(500), 0, "草稿不计时");
        assert!(s.start_draft(200));
        assert_eq!(s.phase, Phase::Recording);
        assert_eq!(s.elapsed_secs(500), 300);
        assert!(matches!(advance(&mut s, MeetingEv::Pause, 300), MeetingOut::StateChanged(Phase::Paused)));
        // 暂停于 t=300、查询 t=500：200 秒暂停段整体剔除（500-200-0-200）
        assert_eq!(s.elapsed_secs(500), 100, "暂停期间不计时");
        assert!(matches!(advance(&mut s, MeetingEv::Resume, 400), MeetingOut::StateChanged(Phase::Recording)));
        assert_eq!(s.elapsed_secs(700), 400);
        assert!(matches!(advance(&mut s, MeetingEv::Stop, 700), MeetingOut::StateChanged(Phase::Stopping)));
        assert!(matches!(advance(&mut s, MeetingEv::Finish, 700), MeetingOut::StateChanged(Phase::Done)));
        assert_eq!(s.ended_unix, Some(700));
        // 非法转移：会话不动 + Error
        let before = s.phase;
        assert!(matches!(advance(&mut s, MeetingEv::Pause, 800), MeetingOut::Error(_)));
        assert_eq!(s.phase, before);
        // Cancel 仅活跃阶段可入
        assert!(matches!(advance(&mut s, MeetingEv::Cancel, 900), MeetingOut::Error(_)));
    }

    #[test]
    fn cancel_from_paused_closes_out_current_pause_segment() {
        let mut s = MeetingSession::create_draft("id".into(), "P".into(), "T".into(), vec![], 0);
        s.start_draft(0);
        advance(&mut s, MeetingEv::Pause, 10);
        assert!(matches!(advance(&mut s, MeetingEv::Cancel, 30), MeetingOut::StateChanged(Phase::Cancelled)));
        assert_eq!(s.paused_total_secs, 20);
        assert_eq!(s.paused_at_unix, None);
        assert_eq!(s.phase, Phase::Cancelled);
    }

    #[test]
    fn session_json_round_trip_and_legacy_fallback() {
        let mut s = MeetingSession::create_draft(
            "20261015-093000".into(),
            "项目A".into(),
            "周会".into(),
            vec![Participant {
                name: "张三".into(),
                organization: "研发部".into(),
                title: "经理".into(),
                contact: "138".into(),
            }],
            100,
        );
        s.transcripts.push(TranscriptPara {
            seq: 1,
            speaker: "张三".into(),
            text: "你好".into(),
            t0: 5,
            t1: 9,
            ok: true,
            translation: Some("hello".into()),
        });
        let back = MeetingSession::from_json(&s.to_json()).unwrap();
        assert_eq!(back.title, "周会");
        assert_eq!(back.phase, Phase::Draft);
        assert_eq!(back.participants[0].organization, "研发部");
        assert_eq!(back.transcripts[0].translation.as_deref(), Some("hello"));
        assert_eq!(back.transcripts[0].t1, 9);
        // 旧文件无 createdAt：回退 startedUnix 作创建时刻
        let old = MeetingSession::from_json(&json!({ "id": "x", "startedUnix": 77 })).unwrap();
        assert_eq!(old.created_at, 77);
        assert_eq!(old.phase, Phase::Idle, "未知 phase 回 Idle");
        // 最小必需字段缺失 → None（调用方按无会话处理）
        assert!(MeetingSession::from_json(&json!({})).is_none());
        assert!(MeetingSession::from_json(&json!({ "id": "y" })).is_none());
    }

    #[test]
    fn save_load_notes_and_sessions_scan_round_trip() {
        let root = tmp_dir("scan");
        let (dir, id) = allocate_session_dir(&root, "项目A", "20261015", "20261015-093000").unwrap();
        let s = MeetingSession::create_draft(id.clone(), "项目A".into(), "周会".into(), vec![], 100);
        save_session_atomic(&dir, &s).unwrap();
        save_notes(&dir, "要点 1").unwrap();
        assert_eq!(load_notes(&dir), "要点 1");
        assert!(load_minutes(&dir).is_none());

        let found = find_session_by_id(&root, &id).expect("按 id 定位");
        assert_eq!(found.1.title, "周会");

        let all = find_sessions(&root, false);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].1.id, id);
        assert!(find_sessions(&root, true).is_empty(), "draft 非活跃");

        // recordings：本构建不产切片 → 恒空；顺手钉死命名解析口径
        assert!(recordings(&dir).is_empty());
        std::fs::write(dir.join(chunk_name(1)), b"RIFF").unwrap();
        std::fs::write(dir.join("recording-full.wav"), b"x").unwrap();
        assert_eq!(recordings(&dir), vec!["chunk-001.wav".to_string()]);
        assert_eq!(parse_chunk_seq("chunk-012.wav"), Some(12));
        assert_eq!(parse_chunk_seq("recording-full.wav"), None);
        assert_eq!(parse_chunk_seq("chunk-.wav"), None);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn prepare_start_draft_guards_and_rename_target_semantics() {
        let s = MeetingSession::create_draft("id1".into(), "P".into(), "T".into(), vec![], 1);
        assert_eq!(prepare_start_draft(None, "id1", 5).unwrap_err(), "无打开的会议");
        assert_eq!(prepare_start_draft(Some(&s), "id2", 5).unwrap_err(), "会议标识不匹配");
        let started = prepare_start_draft(Some(&s), "id1", 5).unwrap();
        assert_eq!(started.phase, Phase::Recording);
        assert_eq!(started.started_unix, 5);
        assert_eq!(prepare_start_draft(Some(&started), "id1", 9).unwrap_err(), "仅草稿会议可启动");

        // rename：空标题/同名幂等 None；非法字符消毒；冲突追加 -2
        assert_eq!(rename_target("cur", "   ", &|_| false), None);
        assert_eq!(rename_target("周会", "周会", &|_| false), None);
        assert_eq!(rename_target("cur", "研发/周会", &|_| false).as_deref(), Some("研发_周会"));
        assert_eq!(
            rename_target("cur", "周会", &|n: &str| n == "周会").as_deref(),
            Some("周会-2")
        );
        assert_eq!(
            rename_target("cur", "周会", &|n: &str| n == "周会" || n == "周会-2").as_deref(),
            Some("周会-3")
        );
    }

    #[test]
    fn outbound_shapes_match_frontend_protocol_contract() {
        // meetingCreateResult：成功键全在场（null 合法）；失败只有 ok:false + error
        let ok: Value = serde_json::from_str(&out_create_result(Some("m1"), Some(r"D:\x"), Some("draft"), None)).unwrap();
        assert_eq!(ok["t"], "meetingCreateResult");
        assert_eq!(ok["ok"], true);
        assert_eq!(ok["meetingId"], "m1");
        assert_eq!(ok["phase"], "draft");
        let ok_null: Value = serde_json::from_str(&out_create_result(None, None, None, Some("存储根不可用"))).unwrap();
        assert_eq!(ok_null["ok"], false);
        assert_eq!(ok_null["error"], "存储根不可用");
        assert!(ok_null.get("meetingId").is_none(), "失败包不带快照键");

        // meetingActionResult：state/seconds 必在场（前端 isMeetingPhase + 非负数硬校验）
        let act: Value = serde_json::from_str(&out_action_result("modeOn", "idle", 0, None)).unwrap();
        assert_eq!(act["action"], "modeOn");
        assert_eq!(act["state"], "idle");
        assert_eq!(act["seconds"], 0);
        assert!(act.get("error").is_none(), "成功包不带 error 键");
        // **关键老架构语义**：`outbound_meeting_action_result` 的线形 `ok` 由
        // `error.is_some()` 推导，而不是由调用方传的 ok 决定——`meeting_reply_action
        // ("start", true, Some(err))`（录音启动失败）真实上线是 `ok:false` + error。
        // 移植时保持逐字一致：error 在场 ⇒ ok:false（否则两端口径分叉）。
        let act_err: Value = serde_json::from_str(&out_action_result("start", "recording", 3, Some("录音启动失败"))).unwrap();
        assert_eq!(act_err["ok"], false, "error 在场 ⇒ 线形 ok:false（老架构同语义）");
        assert_eq!(act_err["error"], "录音启动失败");
        assert_eq!(act_err["seconds"], 3);
        assert_eq!(act_err["state"], "recording", "失败包仍带当前阶段供前端对账");

        // meetingStatusResult：必需键齐备 + localEngine/llmConfigured 如实
        let st: Value = serde_json::from_str(&out_status_result(
            "idle", 0, 0, 0, None, &json!([]), &json!([]), 0, &json!([]), &local_engine_status(), false,
        )).unwrap();
        assert_eq!(st["t"], "meetingStatusResult");
        assert!(st["lastTranscript"].is_null());
        assert_eq!(st["localEngine"]["bundled"], false);
        assert_eq!(st["localEngine"]["running"], false);
        assert_eq!(st["llmConfigured"], false);
        assert_eq!(st["transcripts"], json!([]));

        // meetingListResult / meetingOpenResult / meetingEvent
        let li: Value = serde_json::from_str(&out_list_result(&json!([{ "id": "m1" }]))).unwrap();
        assert_eq!(li["sessions"][0]["id"], "m1");
        let op: Value = serde_json::from_str(&out_open_result(
            "m1", r"D:\x", "done", 9, "n", None, &json!([]), &json!([]), 5, &json!([]), None,
        )).unwrap();
        assert_eq!(op["ok"], true);
        assert!(op["minutes"].is_null(), "无纪要 = null（前端协议已归一为缺省键）");
        let op_err: Value = serde_json::from_str(&out_open_result(
            "", "", "", 0, "", None, &json!([]), &json!([]), 0, &json!([]), Some("会话不存在"),
        )).unwrap();
        assert_eq!(op_err["ok"], false);
        assert_eq!(op_err["error"], "会话不存在");
        assert!(op_err.get("meetingId").is_none());
        let ev: Value = serde_json::from_str(&out_event(1, "stateChanged", json!({"state":"recording"}))).unwrap();
        assert_eq!(ev["seq"], 1);
        assert_eq!(ev["kind"], "stateChanged");
        assert_eq!(ev["payload"]["state"], "recording");
    }

    #[test]
    fn parse_participants_rejects_strings_and_overlong_fields() {
        assert_eq!(parse_participants(None).unwrap_err(), "participants 须为数组");
        assert_eq!(
            parse_participants(Some(&json!(["legacy"]))).unwrap_err(),
            "participant 须为对象"
        );
        assert_eq!(
            parse_participants(Some(&json!([{ "name": "  " }]))).unwrap_err(),
            "participant.name 不能为空"
        );
        assert_eq!(
            parse_participants(Some(&json!([{ "name": "n", "contact": "x".repeat(257) }]))).unwrap_err(),
            "participant.contact 过长"
        );
        let too_many: Vec<Value> = (0..MEETING_PARTICIPANTS_MAX + 1)
            .map(|i| json!({ "name": format!("n{i}") }))
            .collect();
        assert_eq!(parse_participants(Some(&json!(too_many))).unwrap_err(), "participants 过多");
        let ok = parse_participants(Some(&json!([
            { "name": " 张三 ", "organization": "研发部", "title": "经理", "contact": "138" }
        ])))
        .unwrap();
        assert_eq!(ok[0].name, "张三", "字段 trim");
        assert_eq!(ok[0].organization, "研发部");
    }
}

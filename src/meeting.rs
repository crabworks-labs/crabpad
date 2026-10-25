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

pub mod asr;
pub mod llm;

/// 续录坐标以真实 WAV 尾片长度为准，不能用「片数 × 15 秒」虚增静音。
pub fn recorded_samples(dir: &Path, chunk_seq: u32) -> u64 {
    if chunk_seq == 0 { return 0; }
    let tail = dir.join(chunk_name(chunk_seq));
    std::fs::File::open(tail).ok()
        .and_then(|mut f| asr::wav::parse(&mut f).ok())
        .map(|info| (chunk_seq as u64 - 1) * asr::wav::CHUNK_SAMPLES + info.total_samples())
        .unwrap_or(chunk_seq as u64 * asr::wav::CHUNK_SAMPLES)
}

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
    /// 精确音频定位（样本索引；ASR 段落携带，人工段缺省 None）
    pub start_sample: Option<u64>,
    pub end_sample: Option<u64>,
    /// 声纹标签（引擎自动「说话人N」；与 speaker 显示名分离——用户备注改名
    /// 时记录 tag→名映射，同标签后续/既有段落统一显示自定义名）
    pub speaker_tag: Option<String>,
    /// 识别器报告的原文语言，与 LLM 译文严格分开。
    pub source_lang: Option<String>,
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
        if let Some(s) = self.start_sample {
            v["startSample"] = json!(s);
        }
        if let Some(e) = self.end_sample {
            v["endSample"] = json!(e);
        }
        if let Some(t) = self.speaker_tag.as_deref() {
            v["speakerTag"] = json!(t);
        }
        if let Some(t) = self.source_lang.as_deref() {
            v["sourceLang"] = json!(t);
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
    /// 声纹标签 → 用户备注名映射（同标签既有/后续段落统一显示；会话级权威）
    pub speaker_names: Vec<(String, String)>,
    /// 导入音频来源账目（asr::AudioSource；录音导入的会议才有，旧数据 None）
    pub audio_source: Option<asr::AudioSource>,
    /// ASR 作业账目（asr::AsrJobMeta；stage 终态判定见 is_terminal_stage）
    pub asr_job: Option<asr::AsrJobMeta>,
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
            speaker_names: Vec::new(),
            audio_source: None,
            asr_job: None,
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
            "speakerNames": self.speaker_names.iter()
                .map(|(t, n)| json!({"tag": t, "name": n})).collect::<Vec<_>>(),
            "audioSource": self.audio_source.as_ref().map(asr::AudioSource::to_json),
            "asr": self.asr_job.as_ref().map(asr::AsrJobMeta::to_json),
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
                                start_sample: p
                                    .get("startSample")
                                    .and_then(Value::as_u64),
                                end_sample: p
                                    .get("endSample")
                                    .and_then(Value::as_u64),
                                speaker_tag: p
                                    .get("speakerTag")
                                    .and_then(Value::as_str)
                                    .map(str::to_string),
                                source_lang: p
                                    .get("sourceLang")
                                    .and_then(Value::as_str)
                                    .map(str::to_string),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default(),
            last_transcript: str_at("lastTranscript"),
            speaker_names: v
                .get("speakerNames")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|e| {
                            Some((
                                e.get("tag")?.as_str()?.to_string(),
                                e.get("name")?.as_str()?.to_string(),
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default(),
            audio_source: v
                .get("audioSource")
                .filter(|x| !x.is_null())
                .and_then(asr::AudioSource::from_json),
            asr_job: v
                .get("asr")
                .filter(|x| !x.is_null())
                .and_then(asr::AsrJobMeta::from_json),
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

/// 目录名重命名目标（主题 → 文件夹名）：空标题/同名 → None（幂等）；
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

/// 纪要落盘（minutes.md；与 notes.md 同为自包含可独立打开的文件）
pub fn save_minutes(dir: &Path, text: &str) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("创建会话目录失败: {e}"))?;
    atomic_write(&dir.join("minutes.md"), text.as_bytes())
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

/* ---------- A.23：会议设置 / 参会人档案（配置面，settings.json JSON 子树） ---------- */

/// 会议设置字符串字段白名单与长度上限（老 `meeting_host::merge_meeting_settings`
/// 的 STR_KEYS 逐字镜像；`storageDir` 例外——不做 trim，目录名尾随空格合法）
const SETTINGS_STR_KEYS: [(&str, usize); 8] = [
    ("asrUrl", 2048),
    ("asrKey", 512),
    ("asrModel", 128),
    ("llmUrl", 2048),
    ("llmKey", 512),
    ("llmModel", 128),
    ("storageDir", 1024),
    ("asrFormat", 32),
];

/// 存储路径比较键（老 `settings::storage_path_key` 移植）：分隔符归一、去尾分隔符、
/// 大小写不敏感。空串 = 无效路径（调用方按「与任何根都不相等」处理）
pub fn storage_path_key(path: &Path) -> String {
    path.to_string_lossy()
        .trim()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

/// 会议设置完整子树：缺省值 ⊕ `editor.meeting`。有效镜像 `meetingStorageDir`
/// 优先；显式空串恢复默认目录，缺镜像或仅空白时兼容子树 storageDir。
/// 运行时存储根也读取本函数，避免设置面板与实际写入目录各认一个权威。
pub fn meeting_settings_doc(editor: &Value) -> Value {
    let empty = json!({});
    let m = editor.get("meeting").unwrap_or(&empty);
    let local = m.get("local").unwrap_or(&empty);
    let storage_dir = editor
        .get("meetingStorageDir")
        .and_then(Value::as_str)
        .filter(|s| s.is_empty() || !s.trim().is_empty())
        .or_else(|| m.get("storageDir").and_then(Value::as_str))
        .unwrap_or("");
    json!({
        "asrUrl": m.get("asrUrl").and_then(Value::as_str).unwrap_or(""),
        "asrKey": m.get("asrKey").and_then(Value::as_str).unwrap_or(""),
        "asrFormat": m.get("asrFormat").and_then(Value::as_str).unwrap_or("openai-audio"),
        "asrModel": m.get("asrModel").and_then(Value::as_str).unwrap_or("whisper-1"),
        "llmUrl": m.get("llmUrl").and_then(Value::as_str).unwrap_or(""),
        "llmKey": m.get("llmKey").and_then(Value::as_str).unwrap_or(""),
        "llmModel": m.get("llmModel").and_then(Value::as_str).unwrap_or(""),
        "speaker": m.get("speaker").and_then(Value::as_bool).unwrap_or(false),
        "storageDir": storage_dir,
        "asrLang": m.get("asrLang").and_then(Value::as_str).unwrap_or("zh"),
        "translateLang": m.get("translateLang").and_then(Value::as_str).unwrap_or("off"),
        "minutesNormalize": m.get("minutesNormalize").and_then(Value::as_bool).unwrap_or(true),
        "local": {
            "enabled": local.get("enabled").and_then(Value::as_bool).unwrap_or(true),
            "exe": local.get("exe").and_then(Value::as_str).unwrap_or(""),
            "model": local.get("model").and_then(Value::as_str).unwrap_or(""),
            "port": local.get("port").and_then(Value::as_u64).unwrap_or(18930),
            "engine": local.get("engine").and_then(Value::as_str).unwrap_or("sherpa"),
            "modelType": local.get("modelType").and_then(Value::as_str).unwrap_or("sense-voice"),
            "hotwords": local.get("hotwords").and_then(Value::as_str).unwrap_or(""),
            "itn": local.get("itn").and_then(Value::as_bool).unwrap_or(true),
            "modelPackageId": local
                .get("modelPackageId")
                .and_then(Value::as_str)
                .unwrap_or(asr::assets::DEFAULT_PACKAGE_ID),
            "schemaVersion": 2,
        },
    })
}

/// meetingSettingsSet 白名单清洗 + 浅合并（老 `merge_meeting_settings` 逐字移植）：
/// 字符串超长截断、`asrFormat`/`asrLang`/`translateLang`/`local.engine`/
/// `local.modelType` 白名单（非法保持现值）、端口 1..=65535、布尔仅认 bool、
/// 未知键丢弃。返回合并后的完整子树（入参非对象时按空子树兜底，不 panic）
pub fn merge_meeting_settings(current: &Value, patch: &Value) -> Value {
    let mut next = if current.is_object() {
        current.clone()
    } else {
        json!({})
    };
    for (key, cap) in SETTINGS_STR_KEYS {
        if let Some(v) = patch.get(key).and_then(Value::as_str) {
            let mut value: String = v.chars().take(cap).collect();
            if key == "asrFormat" && value != "openai-audio" && value != "whisper-cpp" {
                continue; // 非法格式保持现值
            }
            if key != "storageDir" {
                value = value.trim().to_string();
            }
            next[key] = Value::String(value);
        }
    }
    if let Some(v) = patch.get("speaker").and_then(Value::as_bool) {
        next["speaker"] = Value::Bool(v);
    }
    if let Some(v) = patch.get("asrLang").and_then(Value::as_str) {
        if matches!(v, "auto" | "zh" | "en") {
            next["asrLang"] = Value::String(v.to_string());
        } // 非法值保持现值（缺省 auto）
    }
    if let Some(v) = patch.get("translateLang").and_then(Value::as_str) {
        if matches!(v, "off" | "zh" | "en") {
            next["translateLang"] = Value::String(v.to_string());
        } // 非法值保持现值（缺省 off）
    }
    if let Some(v) = patch.get("minutesNormalize").and_then(Value::as_bool) {
        next["minutesNormalize"] = Value::Bool(v);
    }
    if let Some(local) = patch.get("local").filter(|v| v.is_object()) {
        let entry = next
            .as_object_mut()
            .expect("上面已保证对象")
            .entry("local")
            .or_insert_with(|| json!({}));
        if !entry.is_object() {
            *entry = json!({});
        }
        if let Some(v) = local.get("enabled").and_then(Value::as_bool) {
            entry["enabled"] = Value::Bool(v);
        }
        for key in ["exe", "model"] {
            if let Some(v) = local.get(key).and_then(Value::as_str) {
                entry[key] = Value::String(v.chars().take(1024).collect());
            }
        }
        if let Some(v) = local.get("engine").and_then(Value::as_str) {
            if v == "whisper" || v == "sherpa" {
                entry["engine"] = Value::String(v.to_string());
            } // 非法值保持现值（缺省 whisper）
        }
        if let Some(v) = local.get("modelType").and_then(Value::as_str) {
            if matches!(v, "sense-voice" | "fire-red-ctc" | "qwen3-asr") {
                entry["modelType"] = Value::String(v.to_string());
            } // 非法值保持现值（缺省 sense-voice）
        }
        if let Some(v) = local.get("hotwords").and_then(Value::as_str) {
            entry["hotwords"] = Value::String(v.chars().take(512).collect::<String>());
        }
        if let Some(v) = local.get("itn").and_then(Value::as_bool) {
            entry["itn"] = Value::Bool(v);
        }
        if let Some(v) = local.get("modelPackageId").and_then(Value::as_str) {
            let t = v.trim();
            if asr::assets::valid_package_id(t) {
                entry["modelPackageId"] = Value::String(t.to_string());
            } // 非法包 id 保持现值（对齐 engine/modelType 白名单语义）
        }
        if let Some(v) = local.get("port").and_then(Value::as_u64) {
            if (1..=65535).contains(&v) {
                entry["port"] = Value::Number(v.into());
            }
        }
    }
    next
}

/// 本地 ASR 引擎模式判定（设计 §5.1 迁移规则；读**原始** JSON 而非 doc 投影——
/// 「用户显式选了 whisper」与「旧投影函数填出的缺省值」必须区分）：
/// - 无 local 子树 / 未显式配置 engine → 内嵌 sherpa（新用户缺省，延迟装载）；
/// - 显式 engine="sherpa" → 按配置包 id；
/// - 显式 engine="whisper" / modelType≠sense-voice / enabled=false → 如实不可用
///   （旧后端未在此构建启用；不静默切包、不开子进程、不回退云端）。
pub enum LocalAsrMode {
    Sherpa { package_id: String, use_itn: bool },
    Unavailable(&'static str),
}

/// 本地识别语言：中文会议默认可钉住 zh，混合语种再选 auto。
pub fn local_asr_language(editor: &Value) -> String {
    editor.get("meeting")
        .and_then(|m| m.get("asrLang"))
        .and_then(Value::as_str)
        .filter(|lang| matches!(*lang, "zh" | "en" | "auto"))
        .unwrap_or("zh")
        .to_string()
}

pub fn local_asr_mode(editor: &Value) -> LocalAsrMode {
    let empty = json!({});
    let m = editor.get("meeting").unwrap_or(&empty);
    let Some(local) = m.get("local").filter(|v| v.is_object()) else {
        return LocalAsrMode::Sherpa {
            package_id: asr::assets::DEFAULT_PACKAGE_ID.to_string(),
            use_itn: true,
        };
    };
    if local.get("enabled").and_then(Value::as_bool).unwrap_or(true) == false {
        return LocalAsrMode::Unavailable("本地语音识别已在会议设置中关闭");
    }
    match local.get("engine").and_then(Value::as_str) {
        None | Some("sherpa") => {}
        Some("whisper") => {
            return LocalAsrMode::Unavailable("旧 whisper 后端未在此构建启用（本地转写使用内嵌 sherpa-onnx 引擎）")
        }
        Some(_) => return LocalAsrMode::Unavailable("本地引擎配置无法识别"),
    }
    match local.get("modelType").and_then(Value::as_str) {
        None | Some("sense-voice") => {}
        Some(_) => return LocalAsrMode::Unavailable("当前构建仅支持 sense-voice 模型档"),
    }
    let package_id = local
        .get("modelPackageId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| asr::assets::valid_package_id(s))
        .unwrap_or(asr::assets::DEFAULT_PACKAGE_ID)
        .to_string();
    LocalAsrMode::Sherpa {
        package_id,
        use_itn: local.get("itn").and_then(Value::as_bool).unwrap_or(true),
    }
}

/// 参会人档案字段清洗（老 `sanitize_profile_fields` 移植）：trim + 长度上限
/// （姓名 64、其余 128）；姓名必非空，否则 None
pub fn sanitize_profile_fields(
    name: &str,
    organization: &str,
    title: &str,
    contact: &str,
) -> Option<Participant> {
    let cap = |s: &str, n: usize| s.trim().chars().take(n).collect::<String>();
    let name = cap(name, 64);
    if name.is_empty() {
        return None;
    }
    Some(Participant {
        name,
        organization: cap(organization, 128),
        title: cap(title, 128),
        contact: cap(contact, 128),
    })
}

/// `editor.meetingProfiles` → 规范化档案数组（前端 `MeetingProfilePayload` 镜像）：
/// 非法条目静默丢弃、按名去重（首个为准）；不设截断上限，避免后续写回丢失档案。
pub fn profiles_json(editor: &Value) -> Value {
    let mut out: Vec<Value> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let Some(list) = editor.get("meetingProfiles").and_then(Value::as_array) else {
        return Value::Array(out);
    };
    for item in list {
        // 会话参会人允许兼容旧字符串；档案库只接纳具名字段对象。
        if !item.is_object() {
            continue;
        }
        let Some(raw) = Participant::from_json(item) else {
            continue;
        };
        let Some(p) =
            sanitize_profile_fields(&raw.name, &raw.organization, &raw.title, &raw.contact)
        else {
            continue;
        };
        if !seen.insert(p.name.clone()) {
            continue;
        }
        out.push(p.to_json());
    }
    Value::Array(out)
}

/// 档案 upsert（按名唯一；最近更新在前，与旧 profiles_list 的 updated_unix DESC 同义）。
pub fn upsert_profile(profiles: &Value, p: &Participant) -> Value {
    let mut list = profiles.as_array().cloned().unwrap_or_default();
    list.retain(|item| item.get("name").and_then(Value::as_str) != Some(p.name.as_str()));
    list.insert(0, p.to_json());
    Value::Array(list)
}

/// 档案删除（按名精确匹配）：返回 (新数组, 是否命中)
pub fn remove_profile(profiles: &Value, name: &str) -> (Value, bool) {
    let mut list = profiles.as_array().cloned().unwrap_or_default();
    let before = list.len();
    list.retain(|item| item.get("name").and_then(Value::as_str) != Some(name));
    let deleted = list.len() != before;
    (Value::Array(list), deleted)
}

/// 出站：meetingSettingsResult（Get 回包与 Set 广播同形状；老
/// `outbound_meeting_settings_result` 逐字镜像）
pub fn out_settings_result(settings: &Value) -> String {
    json!({ "t": "meetingSettingsResult", "settings": settings }).to_string()
}

/// 出站：meetingProfilesResult（profiles = `[{name,organization,title,contact}]`）
pub fn out_profiles_result(profiles: &Value) -> String {
    json!({ "t": "meetingProfilesResult", "profiles": profiles }).to_string()
}

/* ---------- A.22：转写段改写 / 录音合并 / 词法检索（非音频依赖切面） ---------- */

/// 采样率（采集管线与 WAV 头同源；本构建无采集，常量仅用于切片合并/解析）
pub const SAMPLE_RATE: u32 = 16_000;
/// 完整录音合并产物名（回放通道保留名——`parse_chunk_seq` 不匹配，故不污染切片账目）
pub const FULL_RECORDING_NAME: &str = "recording-full.wav";
/// 合并 PCM 载荷上限（16k/16bit/mono ≈ 2.3 小时）：防异常目录撑爆内存
const FULL_RECORDING_MAX_PCM: u64 = 256 * 1024 * 1024;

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

/// 规范 44 字节 WAV 头（16k/16bit/mono 单声道 PCM）
pub fn build_wav(pcm: &[u8]) -> Vec<u8> {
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

/// 从 WAV 字节解析时长（毫秒）：须有规范 `data` 块且声明长度不超过实际载荷
/// （畸形头返回 None —— 合并路径据此拒绝，不静默拼入错位时长）
pub fn wav_duration_ms(bytes: &[u8]) -> Option<i64> {
    if bytes.len() < 44 || &bytes[36..40] != b"data" {
        return None;
    }
    let data = u32::from_le_bytes([bytes[40], bytes[41], bytes[42], bytes[43]]) as i64;
    if data <= 0 || data as usize > bytes.len() - 44 {
        return None;
    }
    Some(data * 1000 / (SAMPLE_RATE as i64 * 2))
}

/// 会话目录切片合并为完整录音（老 `merge_full_recording` 逐字移植）：按序号拼接各
/// `chunk-NNN.wav` 的 PCM 载荷并重写规范头（同构纯拼接，无重采样）。已存在且载荷
/// 总量一致直接复用（续录补片后总量变化自动重建）；无切片/切片头畸形/超限 → Err。
/// 错误文案沿用 io::Error 的 Display（调用方前缀「录音合并失败: 」）
pub fn merge_full_recording(dir: &Path) -> Result<PathBuf, String> {
    let io = |kind: std::io::ErrorKind, msg: &str| std::io::Error::new(kind, msg).to_string();
    let entries = std::fs::read_dir(dir).map_err(|e| e.to_string())?;
    let mut chunks: Vec<(u32, PathBuf)> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            parse_chunk_seq(&name).map(|seq| (seq, e.path()))
        })
        .collect();
    if chunks.is_empty() {
        return Err(io(std::io::ErrorKind::NotFound, "会话目录无录音切片"));
    }
    chunks.sort_unstable_by_key(|(seq, _)| *seq);

    // 先按文件大小累计载荷总量（缓存复用判定 + 超限早退），再读内容拼接
    let mut total_pcm: u64 = 0;
    for (_, path) in &chunks {
        let len = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
        if len < 44 {
            return Err(io(std::io::ErrorKind::InvalidData, "切片文件头不完整"));
        }
        total_pcm += len - 44;
        if total_pcm > FULL_RECORDING_MAX_PCM {
            return Err(io(std::io::ErrorKind::InvalidData, "录音过大，不予合并"));
        }
    }
    let out = dir.join(FULL_RECORDING_NAME);
    if let Ok(meta) = std::fs::metadata(&out) {
        if meta.len() == 44 + total_pcm {
            return Ok(out); // 切片集合未变：复用已合并产物
        }
    }

    let mut pcm = Vec::with_capacity(total_pcm as usize);
    for (seq, path) in &chunks {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        // 每片都须是规范 44 字节头产物（畸形即拒——拼进去的时长错位比整体失败更难排查）
        if bytes.len() < 44 || wav_duration_ms(&bytes).is_none() {
            return Err(io(
                std::io::ErrorKind::InvalidData,
                &format!("切片 {seq} 头异常"),
            ));
        }
        pcm.extend_from_slice(&bytes[44..]);
    }
    let tmp = dir.join(format!("{FULL_RECORDING_NAME}.tmp"));
    std::fs::write(&tmp, build_wav(&pcm)).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &out).map_err(|e| e.to_string())?;
    Ok(out)
}

/// 完整录音合并回包（meetingId 恒在；`ok:false` 时带 `error`）
pub fn out_audio_merge_result(meeting_id: &str, error: Option<&str>) -> String {
    match error {
        Some(e) => json!({
            "t": "meetingAudioMergeResult", "meetingId": meeting_id, "ok": false, "error": e,
        })
        .to_string(),
        None => json!({
            "t": "meetingAudioMergeResult", "meetingId": meeting_id, "ok": true,
        })
        .to_string(),
    }
}

/// 纪要生成回包（老 `outbound_meeting_summary_result`；失败时 markdown/path 省略）
pub fn out_summary_result(
    meeting_id: &str,
    markdown: Option<&str>,
    path: Option<&str>,
    error: Option<&str>,
) -> String {
    let mut v = json!({ "t": "meetingSummaryResult", "meetingId": meeting_id, "ok": error.is_none() });
    let obj = v.as_object_mut().expect("object");
    if let Some(m) = markdown {
        obj.insert("markdown".into(), json!(m));
    }
    if let Some(p) = path {
        obj.insert("path".into(), json!(p));
    }
    if let Some(e) = error {
        obj.insert("error".into(), json!(e));
    }
    v.to_string()
}

/// 存储迁移回包（老 `outbound_meeting_storage_migrate_result` 同形）
pub fn out_storage_migrate_result(ok: bool, retryable: bool, sources: &Value) -> String {
    json!({
        "t": "meetingStorageMigrateResult", "ok": ok, "retryable": retryable, "sources": sources,
    })
    .to_string()
}

/// 检索回包（老 `outbound_meeting_search_result` 同形；`degraded` 表示宿主检索不可用/
/// 已降级，`error` 携带降级原因或失败信息）
pub fn out_search_result(
    query: &str,
    mode: &str,
    items: &Value,
    degraded: bool,
    error: Option<&str>,
) -> String {
    let mut v = json!({
        "t": "meetingSearchResult", "query": query, "mode": mode,
        "items": items, "degraded": degraded,
    });
    if let Some(e) = error {
        v.as_object_mut().expect("object").insert("error".into(), json!(e));
    }
    v.to_string()
}

/// 检索命中条目（与前端 `MeetingSearchItem` 逐键对齐）
pub struct SearchItem {
    pub meeting_id: String,
    pub project: String,
    pub title: String,
    pub kind: String,
    pub snippet: String,
    pub created_at: i64,
    pub t0: Option<i64>,
    pub t1: Option<i64>,
    pub dir: String,
}

impl SearchItem {
    pub fn to_json(&self) -> Value {
        json!({
            "meetingId": self.meeting_id, "project": self.project, "title": self.title,
            "kind": self.kind, "snippet": self.snippet, "createdAt": self.created_at,
            "t0": self.t0, "t1": self.t1, "dir": self.dir,
        })
    }
}

/// 摘录片段：截到 `MAX` 字符（字符级，防多字节截半）并压掉换行/多余空白
fn snippet_of(line: &str) -> String {
    const MAX: usize = 160;
    let flat: String = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= MAX {
        return flat;
    }
    flat.chars().take(MAX).collect::<String>() + "…"
}

/// `[MM:SS]` / `[H:MM:SS]` 时间标记 → 秒（笔记要点时间窗用；无标记 → None）
fn parse_mmss_marker(line: &str) -> Option<i64> {
    let start = line.find('[')?;
    let end = line[start..].find(']')? + start;
    let body = &line[start + 1..end];
    let mut parts = body.split(':');
    let (h, m, s) = match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(a), Some(b), None, None) => (0i64, a, b),
        (Some(a), Some(b), Some(c), None) => (a.parse().ok()?, b, c),
        _ => return None,
    };
    let (m, s) = (m.parse::<i64>().ok()?, s.parse::<i64>().ok()?);
    if !(0..60).contains(&m) || !(0..60).contains(&s) {
        return None;
    }
    Some(h * 3600 + m * 60 + s)
}

/// 会议检索（词法面）：新架构零 SQLite，故以**纯 Rust 目录扫描 + 逐文件词法匹配**
/// 等价老架构 FTS 索引的可见语义——命中来源 `kind` 与老 FTS 文档 kind 同名
/// （`meeting` 元数据 / `notes` 笔记 / `minutes` 纪要 / `transcript` 转写段），
/// 笔记时间窗取同行或最近前置 `[MM:SS]` 标记，转写段直接取 `t0/t1`。
/// 结果按会话最新优先（`find_sessions` 序），单会话内 元数据→笔记→纪要→转写 排序。
pub fn search_sessions(
    root: &Path,
    query: &str,
    project: Option<&str>,
    limit: usize,
) -> Vec<SearchItem> {
    let needle = query.trim().to_lowercase();
    let mut out: Vec<SearchItem> = Vec::new();
    if needle.is_empty() {
        return out;
    }
    for (dir, s) in find_sessions(root, false) {
        if out.len() >= limit {
            break;
        }
        if let Some(p) = project {
            if !p.is_empty() && s.project != p {
                continue;
            }
        }
        let dir_str = dir.to_string_lossy().into_owned();
        let mut push = |kind: &str, snippet: String, t0: Option<i64>, t1: Option<i64>| {
            out.push(SearchItem {
                meeting_id: s.id.clone(),
                project: s.project.clone(),
                title: s.title.clone(),
                kind: kind.to_string(),
                snippet,
                created_at: s.created_at,
                t0,
                t1,
                dir: dir_str.clone(),
            });
        };
        // ① 元数据（标题/项目）：本地回退扫描的主要命中类，时间窗为 null
        if s.title.to_lowercase().contains(&needle)
            || s.project.to_lowercase().contains(&needle)
        {
            push("meeting", snippet_of(&format!("{} · {}", s.project, s.title)), None, None);
        }
        // ② 笔记 / 纪要：按行匹配，片段取命中行；笔记记录最近一次时间标记作为窗起
        for (file, kind) in [("notes.md", "notes"), ("minutes.md", "minutes")] {
            let Ok(text) = std::fs::read_to_string(dir.join(file)) else {
                continue;
            };
            let mut last_marker: Option<i64> = None;
            for line in text.lines() {
                if let Some(secs) = parse_mmss_marker(line) {
                    last_marker = Some(secs);
                }
                if !line.to_lowercase().contains(&needle) {
                    continue;
                }
                let t0 = parse_mmss_marker(line).or(last_marker);
                push(kind, snippet_of(line), t0, t0);
            }
        }
        // ③ 转写段：整段匹配，时间窗取该段 t0/t1
        for p in &s.transcripts {
            if p.text.to_lowercase().contains(&needle) {
                push("transcript", snippet_of(&p.text), Some(p.t0), Some(p.t1));
            }
        }
    }
    out.truncate(limit);
    out
}

/* ---------- A.24：会议存储根迁移（旧路径全部会议 → 新路径） ---------- */

/// 迁移报告（用户语义：旧路径下的**全部会议**搬到新路径）
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MigrationReport {
    /// 真正整体搬入新根的会议数
    pub sessions_moved: usize,
    /// 新根已有同一 meetingId 且内容一致 → 视为已迁移（源侧清理）
    pub sessions_skipped: usize,
    /// 失败原因（非空 = 有会议没迁过去，源侧保持原样、可重试）
    pub errors: Vec<String>,
    /// 该源是否确有会议需要处理（老 `MigrationSourceResult::copied` 同义：
    /// 源不存在/空源 = false，源里确有会议 = true，不论是否真的发生了复制）
    pub copied: bool,
    /// 该源是否被完整处理（无失败）——老 `verified` 同义
    pub verified: bool,
    /// 该源的会议是否已从源侧清理干净（老 `deleted` 同义；与会话无关的
    /// 根级杂项按设计保留，不影响该位）
    pub deleted: bool,
}

impl MigrationReport {
    fn err(&mut self, msg: String) {
        if !self.errors.iter().any(|e| e == &msg) {
            self.errors.push(msg);
        }
    }

    /// 收口三个布尔位（老 `migrate_one_root` 的 `(copied, deleted)` + `verified`
    /// 语义；**类型必须是 boolean**，前端 `meetingStorageMigrateResult` 校验器硬要求）
    ///
    /// - `copied` = 该源确有会议需要处理（源不存在/空源 = false，老语义）
    /// - `verified` = 该源无失败
    /// - `deleted` = 该源的会议已全部清干净（不看与会话无关的根级杂项）
    fn finish(mut self, sessions_left: usize) -> Self {
        if self.errors.is_empty() {
            self.copied = self.sessions_moved + self.sessions_skipped > 0;
            self.verified = true;
            self.deleted = sessions_left == 0;
        } else {
            self.copied = self.sessions_moved > 0;
            self.verified = false;
            self.deleted = false;
        }
        self
    }

    /// 有失败 = 调用方应让 migrate 可重试（老 `retryable` 语义）
    pub fn retryable(&self) -> bool {
        !self.errors.is_empty()
    }

    /// 老线形 `sources: [{source, copied, verified, deleted, error}]`（每源一条真值）
    pub fn to_sources_json(&self, sources: &[(String, MigrationReport)]) -> Value {
        let _ = self;
        Value::Array(
            sources
                .iter()
                .map(|(src, rep)| {
                    let ok = rep.errors.is_empty();
                    json!({
                        "source": src,
                        // 三个位均为 boolean：前端 `meetingStorageMigrateResult` 校验器
                        // 对 `typeof x !== 'boolean'` 直接**弃整包**（UI 会永远停在
                        // 「迁移中」、历史不刷新）——曾因这里出数字而整条命令不可见。
                        "copied": rep.copied,
                        "verified": rep.verified,
                        "deleted": rep.deleted,
                        "error": if ok { Value::Null } else { json!(rep.errors.join("；")) },
                    })
                })
                .collect(),
        )
    }
}

/// 一次「源根」的处理结果（供回包如实给出每源状态）
pub struct MigrationSourceOutcome {
    pub source: String,
    pub report: MigrationReport,
}

/// 相对路径逐段校验：空段 / `.` / `..` / 绝对路径 / 盘符一律拒绝（防越界写出）
fn safe_rel_path(rel: &Path) -> Result<(), String> {
    if rel.as_os_str().is_empty() || rel.is_absolute() {
        return Err("非法相对路径".into());
    }
    for c in rel.components() {
        match c {
            std::path::Component::Normal(_) => {}
            _ => return Err(format!("非法路径段: {rel:?}")),
        }
    }
    Ok(())
}

/// 递归收集目录下全部文件（相对路径，正序；不跟随符号链接/reparse）
fn collect_rel_files(root: &Path) -> Result<Vec<PathBuf>, String> {
    fn walk(base: &Path, cur: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
        let rd = std::fs::read_dir(cur).map_err(|e| format!("读取目录失败 {cur:?}: {e}"))?;
        for entry in rd {
            let entry = entry.map_err(|e| format!("读取目录项失败: {e}"))?;
            let ft = entry
                .file_type()
                .map_err(|e| format!("读取文件类型失败: {e}"))?;
            if ft.is_symlink() {
                return Err(format!(
                    "拒绝迁移符号链接/重解析点: {}",
                    entry.path().to_string_lossy()
                ));
            }
            let path = entry.path();
            if ft.is_dir() {
                walk(base, &path, out)?;
            } else if ft.is_file() {
                let rel = path
                    .strip_prefix(base)
                    .map_err(|_| "内部错误：相对路径解析失败".to_string())?
                    .to_path_buf();
                safe_rel_path(&rel)?;
                out.push(rel);
            } else {
                return Err(format!(
                    "拒绝迁移非常规文件（设备/管道等）: {}",
                    path.to_string_lossy()
                ));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(root, root, &mut out)?;
    out.sort();
    Ok(out)
}

/// 逐文件比对（相对路径集合 + 长度 + 逐字节内容）。真做内容比对：
/// 只比长度会让「同长不同内容」被误判为已迁移而删源
fn same_tree(a: &Path, b: &Path) -> Result<bool, String> {
    let fa = collect_rel_files(a)?;
    let fb = collect_rel_files(b)?;
    if fa != fb {
        return Ok(false);
    }
    for rel in fa {
        let ba = std::fs::read(a.join(&rel)).map_err(|e| format!("读取失败 {rel:?}: {e}"))?;
        let bb = std::fs::read(b.join(&rel)).map_err(|e| format!("读取失败 {rel:?}: {e}"))?;
        if ba != bb {
            return Ok(false);
        }
    }
    Ok(true)
}

/// 测试用接缝：强制走跨卷「复制 → 校验」分支，并可注入中途复制失败。
/// 生产构建里该模块不存在（`#[cfg(test)]`），行为与直接 `rename` 完全一致。
/// 用 thread_local 而非全局静态：迁移在调用线程同步执行，各测试线程互不干扰。
#[cfg(test)]
mod seam {
    use std::cell::Cell;

    thread_local! {
        static FORCE_COPY: Cell<bool> = const { Cell::new(false) };
        /// 允许成功复制多少个文件后失败（`usize::MAX` = 不注入）
        static FAIL_AFTER: Cell<usize> = const { Cell::new(usize::MAX) };
    }

    pub fn forced() -> bool {
        FORCE_COPY.with(|c| c.get())
    }

    pub fn should_fail(done: usize) -> bool {
        FAIL_AFTER.with(|c| done >= c.get())
    }

    pub fn arm(fail_after: usize) {
        FORCE_COPY.with(|c| c.set(true));
        FAIL_AFTER.with(|c| c.set(fail_after));
    }

    pub fn reset() {
        FORCE_COPY.with(|c| c.set(false));
        FAIL_AFTER.with(|c| c.set(usize::MAX));
    }
}

/// 一对一会话搬迁的落账（失败时按逆序回滚已搬项）
struct MigrateTxn {
    /// (搬运后的目标路径, 源路径)
    moved: Vec<(PathBuf, PathBuf)>,
    /// (created_dir, created_by_txn)
    created: Vec<(PathBuf, bool)>,
}

impl MigrateTxn {
    fn new() -> Self {
        Self { moved: Vec::new(), created: Vec::new() }
    }

    /// 目标父目录缺失时创建并记账（回滚时按反序删除空目录）
    fn ensure_parent(&mut self, parent: &Path) -> Result<(), String> {
        if parent.is_dir() {
            return Ok(());
        }
        if let Some(gp) = parent.parent() {
            self.ensure_parent(gp)?;
        }
        std::fs::create_dir(parent)
            .map_err(|e| format!("创建目标目录失败 {parent:?}: {e}"))?;
        self.created.push((parent.to_path_buf(), true));
        Ok(())
    }

    /// 目标父目录的每一级（用于成功后清理空日期/项目目录）
    fn prune_empty_parents(&self, upto: &Path) {
        let mut cur = upto.parent();
        while let Some(p) = cur {
            if p.as_os_str().is_empty() {
                break;
            }
            if std::fs::remove_dir(p).is_err() {
                break
            }
            cur = p.parent();
        }
    }

    fn commit(&mut self, from: &Path, to: &Path) -> Result<(), String> {
        if let Some(parent) = to.parent() {
            self.ensure_parent(parent)?;
        }
        // Windows 同卷 rename 是原子的；跨卷走「复制 → 校验 → 删源」
        #[cfg(test)]
        let rename_out = if seam::forced() {
            Err(std::io::Error::other("seam: 强制跨卷分支"))
        } else {
            std::fs::rename(from, to)
        };
        #[cfg(not(test))]
        let rename_out = std::fs::rename(from, to);
        let renamed = match rename_out {
            Ok(()) => true,
            Err(rename_err) => {
                // 复制分支：目标目录可能本次新建，必须在**动第一个文件之前**整体记账，
                // 否则中途失败会留下半截会议目录（下一轮校验会把它判成内容冲突而永久卡死）
                self.created.push((to.to_path_buf(), true));
                if let Err(e) = self.copy_tree(from, to) {
                    // 本次复制已成的残片必须就地清掉，源侧一个文件都不少
                    let _ = std::fs::remove_dir_all(to);
                    return Err(format!("{e}（同卷改名也失败: {rename_err}）"));
                }
                false
            }
        };
        if !renamed && !same_tree(from, to)? {
            let _ = std::fs::remove_dir_all(to);
            return Err("跨卷复制后内容校验失败".into());
        }
        self.moved.push((to.to_path_buf(), from.to_path_buf()));
        Ok(())
    }

    /// 跨卷复制整棵会话目录（逐文件 copy，保留相对结构）
    fn copy_tree(&mut self, from: &Path, to: &Path) -> Result<(), String> {
        let files = collect_rel_files(from)?;
        if let Some(p) = to.parent() {
            self.ensure_parent(p)?;
        }
        // `_done` 只在测试接缝里用（生产构建不注入失败），下划线前缀避免 unused 告警
        for (_done, rel) in files.iter().enumerate() {
            #[cfg(test)]
            if seam::forced() && seam::should_fail(_done) {
                return Err(format!("注入的复制失败（第 {} 个文件）: {rel:?}", _done + 1));
            }
            let dst = to.join(rel);
            if let Some(p) = dst.parent() {
                self.ensure_parent(p)?;
            }
            std::fs::copy(from.join(rel), &dst)
                .map_err(|e| format!("复制失败 {rel:?}: {e}"))?;
        }
        Ok(())
    }

    fn rollback(&mut self) {
        for (to, from) in self.moved.drain(..).rev() {
            if let Some(p) = from.parent() {
                let _ = std::fs::create_dir_all(p);
            }
            if std::fs::rename(&to, &from).is_err() {
                // 跨卷回退：复制回源后删目标副本
                if let Ok(files) = collect_rel_files(&to) {
                    for rel in files {
                        if let Some(p) = from.join(&rel).parent() {
                            let _ = std::fs::create_dir_all(p);
                        }
                        let _ = std::fs::copy(to.join(&rel), from.join(&rel));
                    }
                }
                let _ = std::fs::remove_dir_all(&to);
            }
        }
        for (dir, _) in self.created.drain(..).rev() {
            let _ = std::fs::remove_dir(&dir);
        }
    }
}

/// 一个源根下的会话清单（严格三级树；非会话项不参与迁移）
struct FoundSession {
    dir: PathBuf,
    project: String,
    date: String,
    id: String,
}

/// 扫描源根的会话：严格 `<项目>/<yyyymmdd>/<id>/meeting.json`。
/// 任一候选目录缺 meeting.json 即报错（**源整体保持原样**，不搬半截）
fn scan_source_sessions(source: &Path) -> Result<Vec<FoundSession>, String> {
    let mut out = Vec::new();
    let projects = std::fs::read_dir(source)
        .map_err(|e| format!("读取源根失败 {source:?}: {e}"))?;
    for project in projects.flatten().filter(dir_without_reparse) {
        let project_name = project.file_name().to_string_lossy().into_owned();
        let Ok(dates) = std::fs::read_dir(project.path()) else {
            continue;
        };
        for date in dates.flatten().filter(dir_without_reparse) {
            let date_name = date.file_name().to_string_lossy().into_owned();
            let Ok(sessions) = std::fs::read_dir(date.path()) else {
                continue;
            };
            for session in sessions.flatten().filter(dir_without_reparse) {
                let dir = session.path();
                let id = session.file_name().to_string_lossy().into_owned();
                if id.is_empty() {
                    return Err(format!("会话目录名为空: {}", dir.to_string_lossy()));
                }
                if !dir.join("meeting.json").is_file() {
                    return Err(format!(
                        "会议目录缺少 meeting.json（未做任何搬迁）: {}",
                        dir.to_string_lossy()
                    ));
                }
                // 与 find_sessions 同口径：解析失败即视为非会话，不误搬
                if load_session(&dir).is_err() {
                    continue;
                }
                out.push(FoundSession {
                    dir,
                    project: project_name.clone(),
                    date: date_name.clone(),
                    id,
                });
            }
        }
    }
    out.sort_by(|a, b| a.dir.cmp(&b.dir));
    Ok(out)
}

/// 单个源根 → 目标根：先全部校验，再逐会话原子搬入；失败整体回滚
pub fn migrate_one_source(source: &Path, target: &Path) -> MigrationReport {
    let rep = migrate_one_source_raw(source, target);
    // `deleted` = 源侧已无残留会议（与会话无关的根级杂项按设计保留，不计入）
    let left = if source.exists() {
        find_sessions(source, false).len()
    } else {
        0
    };
    rep.finish(left)
}

fn migrate_one_source_raw(source: &Path, target: &Path) -> MigrationReport {
    let mut rep = MigrationReport::default();
    if !source.exists() {
        return rep; // 源不存在 = 无事可做（首次设置存储路径的常见情形）
    }
    let ks = storage_path_key(source);
    let kt = storage_path_key(target);
    if ks == kt {
        rep.err(format!("源目录与目标目录相同，拒绝迁移: {}", source.to_string_lossy()));
        return rep;
    }
    if kt.starts_with(&ks) || ks.starts_with(&kt) {
        rep.err(format!(
            "源目录与目标目录存在嵌套关系，拒绝迁移: {} -> {}",
            source.to_string_lossy(),
            target.to_string_lossy()
        ));
        return rep;
    }
    let sessions = match scan_source_sessions(source) {
        Ok(v) => v,
        Err(e) => {
            rep.err(e);
            return rep;
        }
    };
    if sessions.is_empty() {
        return rep;
    }

    // ① 校验阶段：全部会话先判冲突，无冲突才动文件
    let mut plan: Vec<(FoundSession, PathBuf, bool)> = Vec::new();
    for s in sessions {
        let dst = session_dir(target, &s.project, &s.date, &s.id);
        match std::fs::symlink_metadata(&dst) {
            Ok(_) => {
                if !dst.is_dir() {
                    rep.err(format!("目标路径已存在且不是目录，拒绝覆盖: {}", dst.to_string_lossy()));
                    return rep;
                }
                match same_tree(&s.dir, &dst) {
                    Ok(true) => plan.push((s, dst, true)),
                    Ok(false) => {
                        rep.err(format!(
                            "meetingId 内容冲突，拒绝覆盖目标已有会议: {}",
                            s.id
                        ));
                        return rep;
                    }
                    Err(e) => {
                        rep.err(e);
                        return rep;
                    }
                }
            }
            Err(_) => plan.push((s, dst, false)),
        }
    }

    // ② 提交阶段：逐会话原子搬入，任一步失败整体回滚
    let mut txn = MigrateTxn::new();
    let mut moved = 0usize;
    let mut skipped = 0usize;
    for (s, dst, exists) in &plan {
        if *exists {
            skipped += 1;
            continue;
        }
        match txn.commit(&s.dir, dst) {
            Ok(()) => moved += 1,
            Err(e) => {
                txn.rollback();
                let mut r = MigrationReport::default();
                r.err(format!("迁移会议 {} 失败（已回滚）: {e}", s.id));
                return r;
            }
        }
    }
    rep.sessions_moved = moved;
    rep.sessions_skipped = skipped;

    // ③ 源侧清理：会话已确认到达目标（内容一致）才删源；否则留源报错
    let mut removed_any = false;
    for (s, dst, _) in &plan {
        if !s.dir.exists() {
            continue;
        }
        match same_tree(&s.dir, dst) {
            Ok(true) => match std::fs::remove_dir_all(&s.dir) {
                Ok(()) => removed_any = true,
                Err(e) => rep.err(format!(
                    "源会议已复制但删除源目录失败（可重试）: {}: {e}",
                    s.dir.to_string_lossy()
                )),
            },
            _ => rep.err(format!(
                "源会议与目标内容不一致，保留源以便重试: {}",
                s.dir.to_string_lossy()
            )),
        }
    }
    // 空的项目/日期/源目录一并收掉（只删空目录，绝不删非空目录）
    for (s, _, _) in &plan {
        txn.prune_empty_parents(&s.dir);
    }
    if removed_any && rep.errors.is_empty() {
        txn.prune_empty_parents(source);
    } else if rep.errors.is_empty() {
        let _ = std::fs::remove_dir(source);
    }
    rep
}

/// 迁移入口（多源根去重；老 `migrate_meeting_roots` 同名移植）。
/// 返回每源真实结果，调用方按 `sessions_moved/skipped/errors` 出回包与写历史根。
pub fn migrate_meeting_sources(sources: &[PathBuf], target: &Path) -> Vec<MigrationSourceOutcome> {
    let mut seen: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for s in sources {
        let key = storage_path_key(s);
        if key.is_empty() || seen.contains(&key) {
            continue;
        }
        seen.push(key);
        let report = migrate_one_source(s, target);
        out.push(MigrationSourceOutcome {
            source: s.to_string_lossy().into_owned(),
            report,
        });
    }
    out
}

/// 汇总（回包 ok/retryable 与总数）
pub fn summarize_migration(outcomes: &[MigrationSourceOutcome]) -> MigrationReport {
    let mut total = MigrationReport::default();
    // verified/deleted 是「全部源都满足」的合取，初值必须为 true（空集合 = 真）
    total.verified = true;
    total.deleted = true;
    for o in outcomes {
        total.sessions_moved += o.report.sessions_moved;
        total.sessions_skipped += o.report.sessions_skipped;
        total.copied |= o.report.copied;
        total.verified &= o.report.verified;
        total.deleted &= o.report.deleted;
        for e in &o.report.errors {
            total.err(e.clone());
        }
    }
    total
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
            start_sample: None,
            end_sample: None,
            speaker_tag: None,
            source_lang: None,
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

    /* ---------- A.22：段改写 / WAV / 合并 / 检索 ---------- */

    #[test]
    fn update_transcript_marks_ok_and_clears_stale_translation() {
        let mut s = MeetingSession::create_draft(
            "m-1".into(),
            "p".into(),
            "t".into(),
            Vec::new(),
            10,
        );
        s.transcripts.push(TranscriptPara {
            seq: 2,
            speaker: "?".into(),
            text: "旧文".into(),
            t0: 0,
            t1: 3,
            ok: false,
            translation: Some("old-en".into()),
            start_sample: None,
            end_sample: None,
            speaker_tag: None,
            source_lang: None,
        });
        assert!(update_transcript(&mut s, 2, "张三", "新文"), "命中即改写");
        let p = &s.transcripts[0];
        assert_eq!(p.speaker, "张三");
        assert_eq!(p.text, "新文");
        assert!(p.ok, "人工修正后失败占位转正");
        assert!(p.translation.is_none(), "正文改写后旧译文失效清空");
        assert!(!update_transcript(&mut s, 99, "x", "y"), "未命中返回 false");
    }

    #[test]
    fn wav_build_parse_round_trip_and_malformed_rejected() {
        let pcm = vec![0u8; 3200]; // 100ms @16k/16bit/mono
        let wav = build_wav(&pcm);
        assert_eq!(wav.len(), 44 + 3200);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(wav_duration_ms(&wav), Some(100));
        // 畸形的三种形态：过短 / 无 data 块 / 声明长度超过实际载荷
        assert_eq!(wav_duration_ms(&wav[..40]), None);
        let mut no_data = wav.clone();
        no_data[36..40].copy_from_slice(b"junk");
        assert_eq!(wav_duration_ms(&no_data), None);
        let mut over = wav.clone();
        over[40..44].copy_from_slice(&9999u32.to_le_bytes());
        assert_eq!(wav_duration_ms(&over), None);
        assert_eq!(wav_duration_ms(&build_wav(&[])), None, "零载荷不予判时");
    }

    #[test]
    fn merge_full_recording_concatenates_caches_and_rejects_bad_dirs() {
        let dir = tmp_dir("merge");
        std::fs::create_dir_all(&dir).unwrap();
        // 空目录 → Err（老文案「会话目录无录音切片」）
        let err = merge_full_recording(&dir).unwrap_err();
        assert!(err.contains("无录音切片"), "实际: {err}");
        // 两片（乱序落盘）→ 按 seq 有序拼接 + 规范头重写
        std::fs::write(dir.join("chunk-002.wav"), build_wav(&vec![2u8; 3200])).unwrap();
        std::fs::write(dir.join("chunk-001.wav"), build_wav(&vec![1u8; 3200])).unwrap();
        let out = merge_full_recording(&dir).unwrap();
        assert_eq!(out.file_name().unwrap().to_string_lossy(), FULL_RECORDING_NAME);
        let merged = std::fs::read(&out).unwrap();
        assert_eq!(merged.len(), 44 + 6400);
        assert_eq!(wav_duration_ms(&merged), Some(200), "100ms + 100ms");
        assert_eq!(&merged[44..3244], &vec![1u8; 3200][..], "chunk-001 在前（按 seq 排序）");
        assert_eq!(&merged[3244..], &vec![2u8; 3200][..]);
        // 切片集合未变 → 复用缓存（mtime 不变）
        let first = std::fs::metadata(&out).unwrap().modified().unwrap();
        assert_eq!(merge_full_recording(&dir).unwrap(), out);
        assert_eq!(std::fs::metadata(&out).unwrap().modified().unwrap(), first);
        // 补片后总量变化 → 重建
        std::fs::write(dir.join("chunk-003.wav"), build_wav(&vec![3u8; 3200])).unwrap();
        let merged = std::fs::read(merge_full_recording(&dir).unwrap()).unwrap();
        assert_eq!(wav_duration_ms(&merged), Some(300));
        // 畸形切片头 → Err（不静默跳过，防时长错位）
        std::fs::write(dir.join("chunk-004.wav"), vec![0u8; 100]).unwrap();
        let err = merge_full_recording(&dir).unwrap_err();
        assert!(err.contains("头"), "实际: {err}");
        // 合并产物名不匹配切片命名 → 不污染切片账目
        assert!(parse_chunk_seq(FULL_RECORDING_NAME).is_none());
        assert_eq!(recordings(&dir).len(), 4);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn search_sessions_matches_all_kinds_with_project_filter_and_limit() {
        let root = tmp_dir("search");
        let project = "研发部";
        let (dir_a, _) = allocate_session_dir(&root, project, "20260101", "20260101-100000").unwrap();
        let mut a = MeetingSession::create_draft(
            "20260101-100000".into(),
            project.into(),
            "周会".into(),
            Vec::new(),
            100,
        );
        a.transcripts.push(TranscriptPara {
            seq: 1,
            speaker: "张三".into(),
            text: "讨论了缓存穿透的优化方案".into(),
            t0: 65,
            t1: 70,
            ok: true,
            translation: None,
            start_sample: None,
            end_sample: None,
            speaker_tag: None,
            source_lang: None,
        });
        save_session_atomic(&dir_a, &a).unwrap();
        save_notes(&dir_a, "[01:05] ● 缓存命中率需提升\n无关行").unwrap();
        std::fs::write(dir_a.join("minutes.md"), "# 纪要\n缓存改造列入下季度").unwrap();

        // 四类命中来源：元数据 / 笔记 / 纪要 / 转写段
        let hits = search_sessions(&root, "缓存", None, 50);
        let kinds: Vec<&str> = hits.iter().map(|i| i.kind.as_str()).collect();
        assert!(kinds.contains(&"notes"), "笔记命中: {kinds:?}");
        assert!(kinds.contains(&"minutes"), "纪要命中: {kinds:?}");
        assert!(kinds.contains(&"transcript"), "转写段命中: {kinds:?}");
        let notes = hits.iter().find(|i| i.kind == "notes").unwrap();
        assert_eq!(notes.t0, Some(65), "笔记时间窗取 [MM:SS] 标记");
        assert_eq!(notes.snippet, "[01:05] ● 缓存命中率需提升");
        let tr = hits.iter().find(|i| i.kind == "transcript").unwrap();
        assert_eq!((tr.t0, tr.t1), (Some(65), Some(70)), "转写段直接取 t0/t1");
        assert_eq!(tr.meeting_id, "20260101-100000");

        // 标题命中 → kind='meeting' 且时间窗为 null
        let title_hits = search_sessions(&root, "周会", None, 50);
        assert_eq!(title_hits.len(), 1);
        assert_eq!(title_hits[0].kind, "meeting");
        assert!(title_hits[0].t0.is_none() && title_hits[0].t1.is_none());

        // 项目过滤：不匹配 → 空；匹配 → 命中
        assert!(search_sessions(&root, "缓存", Some("市场部"), 50).is_empty());
        assert!(!search_sessions(&root, "缓存", Some(project), 50).is_empty());
        // limit 截断 + 空查询不命中 + 大小写不敏感
        assert_eq!(search_sessions(&root, "缓存", None, 1).len(), 1);
        assert!(search_sessions(&root, "   ", None, 50).is_empty());
        assert!(!search_sessions(&root, "缓存", None, 50).is_empty());
        // 出站线形逐键（前端 MeetingSearchItem 校验：t0/t1 允许 null，其余必填）
        let v: Value = serde_json::from_str(&out_search_result(
            "缓存",
            "lexical",
            &json!(hits.iter().map(SearchItem::to_json).collect::<Vec<_>>()),
            false,
            None,
        ))
        .unwrap();
        assert_eq!(v["t"], "meetingSearchResult");
        assert_eq!(v["query"], "缓存");
        assert_eq!(v["mode"], "lexical");
        assert_eq!(v["degraded"], false);
        assert!(v.get("error").is_none(), "未降级不带 error 键");
        for item in v["items"].as_array().unwrap() {
            assert!(item["meetingId"].as_str().unwrap().len() > 0);
            assert!(item["project"].is_string());
            assert!(item["title"].is_string());
            assert!(item["kind"].is_string());
            assert!(item["snippet"].is_string());
            assert!(item["createdAt"].as_i64().unwrap() >= 0);
            assert!(item["t0"].is_null() || item["t0"].as_i64().is_some());
            assert!(item["dir"].is_string());
        }
        // semantic 降级形态（无向量索引，不伪造结果）
        let deg: Value = serde_json::from_str(&out_search_result(
            "缓存",
            "semantic",
            &json!([]),
            true,
            Some("CapabilityUnavailable: 语义检索未启用（无向量索引）"),
        ))
        .unwrap();
        assert_eq!(deg["degraded"], true);
        assert!(deg["error"].as_str().unwrap().contains("CapabilityUnavailable"));
        assert_eq!(deg["items"].as_array().unwrap().len(), 0);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a22_outbound_shapes_match_frontend_contract() {
        // meetingAudioMergeResult：meetingId 恒在；成功不带 error、失败 ok:false
        let ok: Value = serde_json::from_str(&out_audio_merge_result("m1", None)).unwrap();
        assert_eq!(ok["t"], "meetingAudioMergeResult");
        assert_eq!(ok["meetingId"], "m1");
        assert_eq!(ok["ok"], true);
        assert!(ok.get("error").is_none());
        let bad: Value = serde_json::from_str(&out_audio_merge_result("m1", Some("录音合并失败: x"))).unwrap();
        assert_eq!(bad["ok"], false);
        assert_eq!(bad["error"], "录音合并失败: x");
        // meetingSummaryResult：失败时 markdown/path 省略（前端按 undefined 容忍）
        let s_ok: Value =
            serde_json::from_str(&out_summary_result("m1", Some("# 纪要"), Some("C:\\x\\minutes.md"), None))
                .unwrap();
        assert_eq!(s_ok["ok"], true);
        assert_eq!(s_ok["markdown"], "# 纪要");
        assert_eq!(s_ok["path"], "C:\\x\\minutes.md");
        let s_bad: Value = serde_json::from_str(&out_summary_result("m1", None, None, Some("LLM 未配置"))).unwrap();
        assert_eq!(s_bad["ok"], false);
        assert_eq!(s_bad["error"], "LLM 未配置");
        assert!(s_bad.get("markdown").is_none() && s_bad.get("path").is_none());
        // meetingStorageMigrateResult：三键俱在 + sources 五项
        let mig: Value = serde_json::from_str(&out_storage_migrate_result(
            true,
            false,
            &json!([{ "source": "C:\\old", "copied": true, "verified": true, "deleted": true, "error": null }]),
        ))
        .unwrap();
        assert_eq!(mig["t"], "meetingStorageMigrateResult");
        assert_eq!(mig["ok"], true);
        assert_eq!(mig["retryable"], false);
        let src = &mig["sources"][0];
        for key in ["source", "copied", "verified", "deleted", "error"] {
            assert!(src.get(key).is_some(), "缺键 {key}");
        }
        assert!(src["error"].is_null(), "成功源 error 为 null（前端校验要求 null 或 string）");
    }

    /* ---------- A.23：会议设置 / 参会人档案（配置面） ---------- */

    #[test]
    fn a23_settings_doc_defaults_and_storage_mirror() {
        // 空 editor → 完整缺省（含 local 子树）
        let doc = meeting_settings_doc(&json!({}));
        assert_eq!(doc["asrFormat"], "openai-audio");
        assert_eq!(doc["asrModel"], "whisper-1");
        assert_eq!(doc["asrLang"], "zh");
        assert_eq!(doc["translateLang"], "off");
        assert_eq!(doc["minutesNormalize"], true);
        assert_eq!(doc["local"]["enabled"], true);
        assert_eq!(doc["local"]["port"], 18930);
        assert_eq!(doc["local"]["engine"], "sherpa");
        assert_eq!(doc["local"]["modelType"], "sense-voice");
        assert_eq!(doc["local"]["itn"], true);
        assert_eq!(doc["storageDir"], "");
        // 镜像键（meeting_root 读点）优先于 meeting.storageDir，两键冲突以镜像为准
        let doc = meeting_settings_doc(&json!({
            "meetingStorageDir": "D:\\会议",
            "meeting": { "storageDir": "C:\\旧", "asrModel": "custom", "local": { "port": 19000 } },
        }));
        assert_eq!(doc["storageDir"], "D:\\会议");
        assert_eq!(doc["asrModel"], "custom");
        assert_eq!(doc["local"]["port"], 19000);
        assert_eq!(doc["local"]["engine"], "sherpa", "local 缺键回缺省（本构建只有内嵌 sherpa）");
        // 镜像键空白 → 回落 meeting.storageDir
        let doc = meeting_settings_doc(&json!({
            "meetingStorageDir": "   ",
            "meeting": { "storageDir": "C:\\旧" },
        }));
        assert_eq!(doc["storageDir"], "C:\\旧");
    }

    /* ---------- ASR 设置迁移 / 引擎模式判定（设计 §5.1，2026-10-24） ---------- */

    #[test]
    fn asr_model_package_id_doc_default_and_merge_whitelist() {
        // doc 缺省 = 默认包 + schemaVersion 2
        let doc = meeting_settings_doc(&json!({}));
        assert_eq!(doc["local"]["modelPackageId"], "sensevoice-small");
        assert_eq!(doc["local"]["schemaVersion"], 2);
        // 合法包 id 写入
        let next = merge_meeting_settings(&doc, &json!({
            "local": { "modelPackageId": "asr-dialect-wu-01" },
        }));
        assert_eq!(next["local"]["modelPackageId"], "asr-dialect-wu-01");
        // 非法包 id（大写/超长/空）保持现值
        let keep = merge_meeting_settings(&next, &json!({
            "local": { "modelPackageId": "Bad_ID" },
        }));
        assert_eq!(keep["local"]["modelPackageId"], "asr-dialect-wu-01");
        let long = merge_meeting_settings(&next, &json!({
            "local": { "modelPackageId": "a".repeat(65) },
        }));
        assert_eq!(long["local"]["modelPackageId"], "asr-dialect-wu-01");
    }

    #[test]
    fn asr_local_asr_mode_engine_choice_migration_rules() {
        // 无 local 子树（新用户）→ 内嵌 sherpa + 默认包
        let m = local_asr_mode(&json!({}));
        assert!(matches!(m, LocalAsrMode::Sherpa { ref package_id, use_itn: true } if package_id == "sensevoice-small"));
        // 有 local 但未显式 engine → sherpa（旧投影缺省不算显式 whisper）
        let m = local_asr_mode(&json!({ "meeting": { "local": { "itn": false } } }));
        assert!(matches!(m, LocalAsrMode::Sherpa { use_itn: false, .. }));
        // 显式 sherpa + 自定义包
        let m = local_asr_mode(&json!({
            "meeting": { "local": { "engine": "sherpa", "modelPackageId": "asr-dialect-wu" } },
        }));
        assert!(matches!(m, LocalAsrMode::Sherpa { ref package_id, .. } if package_id == "asr-dialect-wu"));
        // 显式 whisper → 旧后端不可用（不静默切包）
        let m = local_asr_mode(&json!({ "meeting": { "local": { "engine": "whisper" } } }));
        assert!(matches!(m, LocalAsrMode::Unavailable(r) if r.contains("whisper")));
        // 显式 fire-red/qwen 档 → 不可用
        let m = local_asr_mode(&json!({
            "meeting": { "local": { "engine": "sherpa", "modelType": "qwen3-asr" } },
        }));
        assert!(matches!(m, LocalAsrMode::Unavailable(_)));
        // enabled=false → 关闭
        let m = local_asr_mode(&json!({ "meeting": { "local": { "enabled": false } } }));
        assert!(matches!(m, LocalAsrMode::Unavailable(_)));
        // 非法包 id 回缺省
        let m = local_asr_mode(&json!({
            "meeting": { "local": { "engine": "sherpa", "modelPackageId": "BAD" } },
        }));
        assert!(matches!(m, LocalAsrMode::Sherpa { ref package_id, .. } if package_id == "sensevoice-small"));
    }

    #[test]
    fn asr_session_json_tolerates_new_and_legacy_fields() {
        // 新字段 round-trip
        let mut s = MeetingSession::create_draft("m".into(), "p".into(), "t".into(), vec![], 1);
        s.audio_source = Some(asr::AudioSource {
            format: "wav-pcm16-16k-mono".into(),
            sample_rate: 16000,
            total_samples: 480_000,
            sha256: "abc".into(),
            chunk_seconds: 15,
            chunk_count: 2,
            chunks: vec![(1, 0, 240_000), (2, 240_000, 240_000)],
        });
        s.asr_job = Some(asr::AsrJobMeta {
            id: "asr-1-1".into(),
            kind: "import".into(),
            attempt: 1,
            package_id: "sensevoice-small".into(),
            model_sha: "c71f".into(),
            stage: "transcribing".into(),
            processed: 1,
            total: 2,
            succeeded: 1,
            failed: 0,
            no_speech: 0,
            error: None,
        });
        let back = MeetingSession::from_json(&s.to_json()).unwrap();
        assert_eq!(back.audio_source.as_ref().unwrap().chunk_count, 2);
        assert_eq!(back.asr_job.as_ref().unwrap().stage, "transcribing");
        // 旧数据（无新键）兼容读取
        let legacy = MeetingSession::from_json(&json!({ "id": "old", "startedUnix": 5 })).unwrap();
        assert!(legacy.audio_source.is_none());
        assert!(legacy.asr_job.is_none());
    }

    fn a23_merge_settings_whitelist_caps_and_invalid_keeps_current() {
        let current = meeting_settings_doc(&json!({}));
        // 合法 patch：字符串 trim、白名单值、布尔、local 子树
        let next = merge_meeting_settings(
            &current,
            &json!({
                "asrUrl": "  http://asr.local/v1  ",
                "asrFormat": "whisper-cpp",
                "asrLang": "zh",
                "translateLang": "en",
                "minutesNormalize": false,
                "speaker": true,
                "local": {
                    "enabled": false, "engine": "sherpa", "modelType": "qwen3-asr",
                    "port": 19000, "hotwords": "贾维斯", "itn": false,
                },
            }),
        );
        assert_eq!(next["asrUrl"], "http://asr.local/v1", "字符串 trim");
        assert_eq!(next["asrFormat"], "whisper-cpp");
        assert_eq!(next["asrLang"], "zh");
        assert_eq!(next["translateLang"], "en");
        assert_eq!(next["minutesNormalize"], false);
        assert_eq!(next["speaker"], true);
        assert_eq!(next["local"]["enabled"], false);
        assert_eq!(next["local"]["engine"], "sherpa");
        assert_eq!(next["local"]["modelType"], "qwen3-asr");
        assert_eq!(next["local"]["port"], 19000);
        assert_eq!(next["local"]["hotwords"], "贾维斯");
        assert_eq!(next["local"]["itn"], false);
        // 上限：asrModel 128 / hotwords 512 / 姓名等见档案测试
        let long = merge_meeting_settings(&next, &json!({
            "asrModel": "x".repeat(200),
            "local": { "hotwords": "热".repeat(600), "exe": "p".repeat(2000) },
        }));
        assert_eq!(long["asrModel"].as_str().unwrap().chars().count(), 128);
        assert_eq!(long["local"]["hotwords"].as_str().unwrap().chars().count(), 512);
        assert_eq!(long["local"]["exe"].as_str().unwrap().chars().count(), 1024);
        // 白名单非法 / 端口越界 / 类型不符 → 保持现值（不是清空）
        let keep = merge_meeting_settings(&long, &json!({
            "asrFormat": "paraformer", "asrLang": "ja", "translateLang": "fr",
            "speaker": "yes", "minutesNormalize": 1,
            "local": { "engine": "onnx", "modelType": "large", "port": 0, "enabled": "no" },
        }));
        assert_eq!(keep["asrFormat"], "whisper-cpp");
        assert_eq!(keep["asrLang"], "zh");
        assert_eq!(keep["translateLang"], "en");
        assert_eq!(keep["speaker"], true);
        assert_eq!(keep["minutesNormalize"], false);
        assert_eq!(keep["local"]["engine"], "sherpa");
        assert_eq!(keep["local"]["modelType"], "qwen3-asr");
        assert_eq!(keep["local"]["port"], 19000);
        assert_eq!(keep["local"]["enabled"], false);
        // 未知键丢弃；storageDir 不 trim（目录名尾随空格合法）
        let trimmed = merge_meeting_settings(&keep, &json!({
            "unknownKey": 1, "storageDir": "  D:\\会议  ",
        }));
        assert!(trimmed.get("unknownKey").is_none());
        assert_eq!(trimmed["storageDir"], "  D:\\会议  ");
        // 非对象入参不 panic（老实现此处 unwrap 会炸）
        let noop = merge_meeting_settings(&json!("bad"), &json!({ "asrModel": "m" }));
        assert_eq!(noop["asrModel"], "m");
    }

    #[test]
    fn a23_profiles_normalize_dedupe_and_reject() {
        let editor = json!({ "meetingProfiles": [
            { "name": " 王建国 ", "organization": "XX局", "title": "局长", "contact": "138" },
            { "name": "王建国", "organization": "重复条目", "title": "", "contact": "" },
            { "name": "  ", "organization": "空名丢弃" },
            "非法字符串条目",
            7,
        ]});
        let profiles = profiles_json(&editor);
        let list = profiles.as_array().unwrap();
        assert_eq!(list.len(), 1, "空名/非对象/重名全部丢弃");
        assert_eq!(list[0]["name"], "王建国");
        assert_eq!(list[0]["organization"], "XX局", "首个为准");
        // 非数组 / 缺键 → 空数组
        assert_eq!(profiles_json(&json!({})).as_array().unwrap().len(), 0);
        assert_eq!(
            profiles_json(&json!({ "meetingProfiles": "x" })).as_array().unwrap().len(),
            0
        );
    }

    #[test]
    fn a23_profiles_keep_every_valid_entry_beyond_512() {
        // 老配置库查询无 LIMIT；读取不能静默截断并在下次保存时丢失尾部档案。
        let items: Vec<Value> = (0..514).map(|i| json!({
            "name":format!("成员{i:04}"), "organization":"单位", "title":"", "contact":""
        })).collect();
        let base = profiles_json(&json!({"meetingProfiles":items}));
        assert_eq!(base.as_array().unwrap().len(), 514);
        let next = upsert_profile(&base, &sanitize_profile_fields("新增", "", "", "").unwrap());
        let normalized = profiles_json(&json!({"meetingProfiles":next}));
        assert_eq!(normalized.as_array().unwrap().len(), 515);
        assert!(normalized.as_array().unwrap().iter().any(|p| p["name"] == "成员0513"));
        assert!(normalized.as_array().unwrap().iter().any(|p| p["name"] == "新增"));
    }

    #[test]
    fn a23_storage_mirror_empty_means_reset() {
        let mut editor = json!({"meeting":{"storageDir":"D:/legacy-root"}});
        assert_eq!(meeting_settings_doc(&editor)["storageDir"], "D:/legacy-root");
        editor["meetingStorageDir"] = json!("");
        assert_eq!(meeting_settings_doc(&editor)["storageDir"], "", "显式空镜像不能回退旧自定义目录");
    }

    #[test]
    fn a23_profile_upsert_and_remove() {
        let base = profiles_json(&json!({ "meetingProfiles": [
            { "name": "王建国", "organization": "XX局", "title": "局长", "contact": "" },
            { "name": "李红", "organization": "YY局", "title": "处长", "contact": "" },
        ]}));
        let p = sanitize_profile_fields("李红", "ZZ局", "副局长", "139").unwrap();
        let next = upsert_profile(&base, &p);
        let list = next.as_array().unwrap();
        assert_eq!(list.len(), 2, "同名更新不增加重复条目");
        assert_eq!(list[0]["name"], "李红", "最近更新优先，与旧 profiles_list 一致");
        assert_eq!(list[0]["organization"], "ZZ局");
        let added = upsert_profile(&next, &sanitize_profile_fields("新人", "", "", "").unwrap());
        assert_eq!(added.as_array().unwrap().len(), 3);
        assert_eq!(added[0]["name"], "新人", "新建也按最近更新优先");
        // 清洗：空名拒绝、姓名 64 上限
        assert!(sanitize_profile_fields("   ", "", "", "").is_none());
        let long = sanitize_profile_fields(&"名".repeat(80), "", "", "").unwrap();
        assert_eq!(long.name.chars().count(), 64);
        // 删除：命中 true，再删同名 false
        let (rest, found) = remove_profile(&added, "李红");
        assert!(found);
        assert_eq!(rest.as_array().unwrap().len(), 2);
        let (_, missing) = remove_profile(&rest, "李红");
        assert!(!missing);
    }

    #[test]
    fn a23_outbound_shapes_match_frontend_contract() {
        let doc = meeting_settings_doc(&json!({}));
        let v: Value = serde_json::from_str(&out_settings_result(&doc)).unwrap();
        assert_eq!(v["t"], "meetingSettingsResult");
        assert_eq!(v["settings"]["asrFormat"], "openai-audio");
        assert!(v["settings"]["local"].is_object());
        let p: Value = serde_json::from_str(&out_profiles_result(&json!([]))).unwrap();
        assert_eq!(p["t"], "meetingProfilesResult");
        assert!(p["profiles"].is_array());
    }

    #[test]
    fn a23_storage_path_key_normalizes_separators_and_case() {
        assert_eq!(storage_path_key(Path::new("D:/会议/")), "d:\\会议");
        assert_eq!(storage_path_key(Path::new("d:\\会议")), "d:\\会议");
        assert_ne!(
            storage_path_key(Path::new("D:\\会议")),
            storage_path_key(Path::new("D:\\会议2"))
        );
    }

    /* ---------- A.24：会议存储根迁移（meetingStorageMigrate） ---------- */

    /// 在一棵存储根下真实落一个会议（三级树 + meeting.json + 附件），返回会话目录
    fn plant_session(root: &Path, project: &str, date: &str, id: &str, body: &str) -> PathBuf {
        let s = MeetingSession::new(
            id.to_string(),
            project.to_string(),
            format!("议题-{id}"),
            vec!["张三".into()],
            1_760_000_000,
        );
        let dir = session_dir(root, project, date, id);
        std::fs::create_dir_all(&dir).unwrap();
        atomic_write(&dir.join("meeting.json"), s.to_json().to_string().as_bytes()).unwrap();
        std::fs::write(dir.join("notes.md"), body.as_bytes()).unwrap();
        std::fs::create_dir_all(dir.join("audio")).unwrap();
        std::fs::write(dir.join("audio").join("chunk-001.wav"), body.as_bytes()).unwrap();
        dir
    }

    fn tmp_root(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "crabpad-mig-{tag}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::remove_dir_all(&d).ok();
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// 主干：旧根下全部会议搬到新根，文件逐字节一致、旧根清空、meetingId 不变
    #[test]
    fn a24_migrate_moves_all_sessions_and_clears_source() {
        let base = tmp_root("move");
        let old = base.join("old-meetings");
        let new = base.join("new-meetings");
        plant_session(&old, "甲项目", "20261001", "20261001-090000", "旧稿A");
        plant_session(&old, "甲项目", "20261002", "20261002-100000", "旧稿B");
        plant_session(&old, "默认会议", "20261003", "20261003-110000", "旧稿C");

        let report = summarize_migration(&migrate_meeting_sources(&[old.clone()], &new));

        assert_eq!(report.sessions_moved, 3, "三个会议都应搬过去");
        assert_eq!(report.sessions_skipped, 0);
        assert!(report.errors.is_empty(), "不应有错误: {:?}", report.errors);

        // 新根：三级树与内容完整
        let moved = find_sessions(&new, false);
        assert_eq!(moved.len(), 3, "新根应有三个会话");
        let (dir, sess) = find_session_by_id(&new, "20261001-090000").expect("meetingId 必须保留");
        assert_eq!(sess.project, "甲项目");
        assert_eq!(
            std::fs::read_to_string(dir.join("notes.md")).unwrap(),
            "旧稿A",
            "笔记内容必须逐字搬过去"
        );
        assert!(
            dir.join("audio").join("chunk-001.wav").is_file(),
            "音频切片这类子目录文件也必须搬"
        );

        // 旧根：会议目录已清空（用户语义：旧路径的会议都迁走）
        assert_eq!(
            find_sessions(&old, false).len(),
            0,
            "旧根不应再残留会议"
        );

        std::fs::remove_dir_all(&base).ok();
    }

    /// 新根已有同一会议（meetingId 相同且内容一致）→ 视为已迁移，不重复搬、不报错
    #[test]
    fn a24_migrate_skips_identical_duplicate_instead_of_colliding() {
        let base = tmp_root("dup");
        let old = base.join("old");
        let new = base.join("new");
        plant_session(&old, "甲项目", "20261001", "20261001-090000", "同一份");
        plant_session(&new, "甲项目", "20261001", "20261001-090000", "同一份");

        let report = summarize_migration(&migrate_meeting_sources(&[old.clone()], &new));

        assert_eq!(report.sessions_skipped, 1, "内容一致的重复会议应跳过");
        assert_eq!(report.sessions_moved, 0);
        assert!(report.errors.is_empty(), "重复但一致不算错误: {:?}", report.errors);
        assert_eq!(find_sessions(&new, false).len(), 1, "不应产生重复目录");
        assert_eq!(find_sessions(&old, false).len(), 0, "源侧副本仍应清理");

        std::fs::remove_dir_all(&base).ok();
    }

    /// 新根已有同一 meetingId 但内容不同 → 拒绝，不能静默覆盖用户数据
    #[test]
    fn a24_migrate_refuses_conflicting_same_id() {
        let base = tmp_root("conflict");
        let old = base.join("old");
        let new = base.join("new");
        plant_session(&old, "甲项目", "20261001", "20261001-090000", "源版本");
        plant_session(&new, "甲项目", "20261001", "20261001-090000", "目标版本不同");

        let report = summarize_migration(&migrate_meeting_sources(&[old.clone()], &new));

        assert_eq!(report.sessions_moved, 0);
        assert!(
            report.errors.iter().any(|e| e.contains("冲突")),
            "同 id 不同内容必须报冲突: {:?}",
            report.errors
        );
        assert_eq!(
            std::fs::read_to_string(
                session_dir(&new, "甲项目", "20261001", "20261001-090000").join("notes.md")
            )
            .unwrap(),
            "目标版本不同",
            "冲突时绝不能覆盖目标已有数据"
        );

        std::fs::remove_dir_all(&base).ok();
    }

    /// 源与目标相同/嵌套 → 拒绝（否则会自搬自己把数据搅碎）
    #[test]
    fn a24_migrate_refuses_overlapping_roots() {
        let base = tmp_root("overlap");
        let root = base.join("meetings");
        plant_session(&root, "甲项目", "20261001", "20261001-090000", "x");

        let same = summarize_migration(&migrate_meeting_sources(&[root.clone()], &root));
        assert!(
            same.errors.iter().any(|e| e.contains("嵌套") || e.contains("相同")),
            "同根必须拒绝: {:?}",
            same.errors
        );

        let nested = summarize_migration(&migrate_meeting_sources(&[root.clone()], &root.join("sub")));
        assert!(
            nested.errors.iter().any(|e| e.contains("嵌套") || e.contains("相同")),
            "目标在源内必须拒绝: {:?}",
            nested.errors
        );
        assert_eq!(find_sessions(&root, false).len(), 1, "拒绝后源数据原封不动");

        std::fs::remove_dir_all(&base).ok();
    }

    /// 源根不存在 = 无事可做，不报错（首次设置存储路径的常见情形）
    #[test]
    fn a24_migrate_missing_source_is_not_an_error() {
        let base = tmp_root("missing");
        let ghost = base.join("never-existed");
        let new = base.join("new");

        let report = summarize_migration(&migrate_meeting_sources(&[ghost.clone()], &new));

        assert!(report.errors.is_empty(), "源不存在不算错: {:?}", report.errors);
        assert_eq!(report.sessions_moved, 0);

        std::fs::remove_dir_all(&base).ok();
    }

    /// 无效会议目录（缺 meeting.json）→ 报错且源数据不被破坏
    #[test]
    fn a24_migrate_reports_invalid_session_without_destroying_source() {
        let base = tmp_root("invalid");
        let old = base.join("old");
        let new = base.join("new");
        let broken = old.join("甲项目").join("20261001").join("20261001-090000");
        std::fs::create_dir_all(&broken).unwrap();
        std::fs::write(broken.join("notes.md"), "没有 meeting.json").unwrap();

        let report = summarize_migration(&migrate_meeting_sources(&[old.clone()], &new));

        assert!(
            report.errors.iter().any(|e| e.contains("meeting.json")),
            "缺 meeting.json 应明确报错: {:?}",
            report.errors
        );
        assert!(
            broken.join("notes.md").is_file(),
            "报错时源文件必须仍在（不能搬一半丢数据）"
        );

        std::fs::remove_dir_all(&base).ok();
    }

    /// 多源根 + 去重 + 空源目录：历史根里的会议都并到当前根
    #[test]
    fn a24_migrate_multiple_sources_dedupes_and_tolerates_empty() {
        let base = tmp_root("multi");
        let a = base.join("a");
        let b = base.join("b");
        let empty = base.join("empty");
        let new = base.join("new");
        plant_session(&a, "甲", "20261001", "20261001-090000", "A1");
        plant_session(&b, "乙", "20261005", "20261005-090000", "B1");
        std::fs::create_dir_all(&empty).unwrap();

        // 重复传入 a 两次：同根只处理一次
        let report = summarize_migration(&migrate_meeting_sources(&[a.clone(), a.clone(), b.clone(), empty.clone()], &new));

        assert_eq!(report.sessions_moved, 2, "两个源各一个会议");
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!(find_sessions(&new, false).len(), 2);
        assert_eq!(find_sessions(&a, false).len(), 0);
        assert_eq!(find_sessions(&b, false).len(), 0);

        std::fs::remove_dir_all(&base).ok();
    }

    /// 存储路径键：用于判定「旧根 == 新根」时大小写/分隔符不敏感
    #[test]
    fn a24_storage_path_key_used_for_root_identity() {
        assert_eq!(
            storage_path_key(Path::new("D:\\Meetings\\")),
            storage_path_key(Path::new("d:/meetings")),
            "同一目录的不同写法必须归一（否则会把根自己搬给自己）"
        );
    }

    /// 提交阶段中途失败 → 已搬的会议全部回滚，源侧一个不丢（数据安全底线）
    #[test]
    fn a24_migrate_rolls_back_committed_sessions_on_late_failure() {
        let base = tmp_root("rollback");
        let old = base.join("old");
        let new = base.join("new");
        plant_session(&old, "甲", "20261001", "20261001-090000", "A1");
        plant_session(&old, "甲", "20261002", "20261002-090000", "A2");
        // 事先把 A2 的目标父目录占成**文件**：校验阶段（只看会话目录本身）放行，
        // 提交阶段在 A2 落位时失败 → 触发回滚
        std::fs::create_dir_all(new.join("甲")).unwrap();
        std::fs::write(new.join("甲").join("20261002"), b"blocker").unwrap();

        let rep = migrate_one_source(&old, &new);

        assert!(!rep.errors.is_empty(), "必须有失败报告");
        assert_eq!(rep.sessions_moved, 0, "失败时不报成功");
        // 源侧两个会议都还在、内容原样
        assert_eq!(find_sessions(&old, false).len(), 2, "源会议一个都不能少");
        assert_eq!(
            std::fs::read_to_string(
                session_dir(&old, "甲", "20261001", "20261001-090000").join("notes.md")
            )
            .unwrap(),
            "A1"
        );
        assert_eq!(
            std::fs::read_to_string(
                session_dir(&old, "甲", "20261002", "20261002-090000").join("notes.md")
            )
            .unwrap(),
            "A2"
        );
        // 目标侧不得留下半截会议
        assert_eq!(find_sessions(&new, false).len(), 0, "回滚后目标不应残留会议");

        std::fs::remove_dir_all(&base).ok();
    }

    /// 会话目录里含符号链接/重解析点 → 拒绝整个源（防遍历环与越界写出）
    #[test]
    fn a24_migrate_rejects_symlinks_inside_session() {
        let base = tmp_root("symlink");
        let old = base.join("old");
        let new = base.join("new");
        let dir = plant_session(&old, "甲", "20261001", "20261001-090000", "S");
        let outside = base.join("outside.txt");
        std::fs::write(&outside, b"secret").unwrap();
        let link = dir.join("escape.txt");
        #[cfg(windows)]
        let linked = std::os::windows::fs::symlink_file(&outside, &link).is_ok();
        #[cfg(unix)]
        let linked = std::os::unix::fs::symlink(&outside, &link).is_ok();
        if !linked {
            // 无建链权限（未开开发者模式）时该路径无法构造，明确跳过而非假通过
            eprintln!("SKIP: 当前环境无法创建符号链接，本用例未执行");
            std::fs::remove_dir_all(&base).ok();
            return;
        }

        let rep = migrate_one_source(&old, &new);

        assert!(
            rep.errors.iter().any(|e| e.contains("符号链接")),
            "符号链接必须被拒绝: {:?}",
            rep.errors
        );
        assert_eq!(find_sessions(&old, false).len(), 1, "源会议原样保留");
        assert_eq!(find_sessions(&new, false).len(), 0, "不得搬到目标");

        std::fs::remove_dir_all(&base).ok();
    }

    /// 回包 `sources` 每个字段的 JSON 类型必须与前端协议镜像一致
    /// （`ui/src/bridge/protocol/meeting.ts` 的 `meetingStorageMigrateResult` 校验器
    /// 要求 `copied`/`verified`/`deleted` 是 **boolean**、`error` 是 null 或 string）。
    /// 出数字/缺键会让前端**整包丢弃** → UI 永远停在「迁移中」，历史根也不会刷新。
    #[test]
    fn a24_migrate_result_sources_types_match_frontend_contract() {
        let base = tmp_root("wiretypes");
        let old = base.join("old");
        let new = base.join("new");
        plant_session(&old, "甲", "20261001", "20261001-090000", "W");

        let outcomes = migrate_meeting_sources(&[old.clone()], &new);
        let pairs: Vec<(String, MigrationReport)> = outcomes
            .iter()
            .map(|o| (o.source.clone(), o.report.clone()))
            .collect();
        let total = summarize_migration(&outcomes);
        let value = total.to_sources_json(&pairs);
        let src = &value[0];
        for key in ["copied", "verified", "deleted"] {
            assert!(
                src.get(key).map(serde_json::Value::is_boolean).unwrap_or(false),
                "{key} 必须是 boolean（前端校验器硬要求），实际 = {}",
                src.get(key).cloned().unwrap_or(serde_json::Value::Null)
            );
        }
        assert_eq!(src["source"], old.to_string_lossy().as_ref());
        assert!(src["error"].is_null(), "成功源 error 必须是 null");
        assert_eq!(src["copied"], true, "源里确有会议被搬走 → copied=true");
        assert_eq!(src["verified"], true);
        assert_eq!(src["deleted"], true);

        // 失败源：三个布尔位仍须是布尔（不得因失败改成数字或字符串）
        let dst_blocked = base.join("blocked");
        let src2 = base.join("src2");
        plant_session(&src2, "乙", "20261002", "20261002-090000", "X");
        std::fs::create_dir_all(&dst_blocked).unwrap();
        std::fs::write(dst_blocked.join("乙"), b"blocker").unwrap();
        let outcomes2 = migrate_meeting_sources(&[src2.clone()], &dst_blocked);
        let pairs2: Vec<(String, MigrationReport)> = outcomes2
            .iter()
            .map(|o| (o.source.clone(), o.report.clone()))
            .collect();
        let total2 = summarize_migration(&outcomes2);
        let value2 = total2.to_sources_json(&pairs2);
        let src_ok = &value2[0];
        for key in ["copied", "verified", "deleted"] {
            assert!(
                src_ok.get(key).map(serde_json::Value::is_boolean).unwrap_or(false),
                "失败源的 {key} 也必须是 boolean"
            );
        }
        assert_eq!(src_ok["copied"], false, "失败源没搬成 → copied=false");
        assert_eq!(src_ok["verified"], false);
        assert_eq!(src_ok["deleted"], false);
        assert!(
            src_ok["error"].is_string(),
            "失败源 error 必须是字符串（前端只接受 null|string）"
        );

        // 源不存在：老语义 = copied=false / verified=true / deleted=true（无事可做但不算失败）
        let ghost = base.join("ghost");
        let outcomes3 = migrate_meeting_sources(&[ghost.clone()], &base.join("new3"));
        let pairs3: Vec<(String, MigrationReport)> = outcomes3
            .iter()
            .map(|o| (o.source.clone(), o.report.clone()))
            .collect();
        let total3 = summarize_migration(&outcomes3);
        let value3 = total3.to_sources_json(&pairs3);
        assert_eq!(value3[0]["copied"], false);
        assert_eq!(value3[0]["verified"], true);
        assert_eq!(value3[0]["deleted"], true);

        std::fs::remove_dir_all(&base).ok();
    }

    /// 源根里与会话无关的文件/目录：不搬、不删（迁移只搬会议）
    #[test]
    fn a24_migrate_leaves_non_session_entries_alone() {
        let base = tmp_root("nonsession");
        let old = base.join("old");
        let new = base.join("new");
        plant_session(&old, "甲", "20261001", "20261001-090000", "M");
        std::fs::write(old.join("README.txt"), "根级杂项".as_bytes()).unwrap();
        std::fs::create_dir_all(old.join("其它")).unwrap();
        std::fs::write(old.join("其它").join("x.bin"), "非会议目录".as_bytes()).unwrap();

        let rep = migrate_one_source(&old, &new);

        assert_eq!(rep.sessions_moved, 1);
        assert!(rep.errors.is_empty(), "{:?}", rep.errors);
        assert!(old.join("README.txt").is_file(), "根级非会议文件必须保留");
        assert!(
            old.join("其它").join("x.bin").is_file(),
            "非会议目录必须保留（它不是会议树的一部分）"
        );
        assert_eq!(find_sessions(&new, false).len(), 1);

        std::fs::remove_dir_all(&base).ok();
    }

    /// P1 数据安全：跨卷复制中途失败 → 目标侧**不得留半截会议目录**，且重试能成功。
    /// 若不清理残片，下一轮校验阶段会把残目录判成「meetingId 内容冲突」，
    /// 该会议就永久迁不过去（只能手工删目标目录）。
    #[test]
    fn a24_migrate_cleans_partial_copy_and_retry_succeeds() {
        let base = tmp_root("partial");
        let old = base.join("old");
        let new = base.join("new");
        let src_dir = plant_session(&old, "甲", "20261001", "20261001-090000", "P1");
        let dst_dir = session_dir(&new, "甲", "20261001", "20261001-090000");

        // 强制跨卷分支，并让第一个会话在复制到第 1 个文件之后失败
        seam::arm(1);
        let rep = migrate_one_source(&old, &new);
        seam::reset();

        assert!(!rep.errors.is_empty(), "注入失败必须如实报错：{:?}", rep.errors);
        assert_eq!(rep.sessions_moved, 0, "失败时不得报成功");
        // 源侧一个文件都不能少
        assert_eq!(find_sessions(&old, false).len(), 1, "源会议必须原样保留");
        assert_eq!(
            std::fs::read_to_string(src_dir.join("notes.md")).unwrap(),
            "P1"
        );
        // 目标侧不得残留半截会议目录（否则下一轮会被判成内容冲突而永久卡死）
        assert!(
            !dst_dir.exists(),
            "跨卷复制失败后必须清掉半截目标目录: {}",
            dst_dir.to_string_lossy()
        );
        assert_eq!(find_sessions(&new, false).len(), 0);

        // 重试（不再注入失败）：必须能真的迁过去
        let rep2 = migrate_one_source(&old, &new);
        assert!(rep2.errors.is_empty(), "重试不得再报错：{:?}", rep2.errors);
        assert_eq!(rep2.sessions_moved, 1, "重试必须成功搬走");
        assert_eq!(
            std::fs::read_to_string(dst_dir.join("notes.md")).unwrap(),
            "P1"
        );
        assert_eq!(find_sessions(&old, false).len(), 0, "重试成功后源应清空");

        std::fs::remove_dir_all(&base).ok();
    }

    /// 跨卷分支的正常路径（不注入失败）：内容逐字节到达、源清空、报告一致
    #[test]
    fn a24_migrate_cross_volume_copy_path_moves_content() {
        let base = tmp_root("xvol");
        let old = base.join("old");
        let new = base.join("new");
        plant_session(&old, "乙", "20261005", "20261005-080000", "跨卷正文");
        plant_session(&old, "乙", "20261006", "20261006-090000", "跨卷正文二");

        seam::arm(usize::MAX); // 强制跨卷分支但不注入失败
        let rep = migrate_one_source(&old, &new);
        seam::reset();

        assert!(rep.errors.is_empty(), "{:?}", rep.errors);
        assert_eq!(rep.sessions_moved, 2);
        assert_eq!(
            std::fs::read_to_string(
                session_dir(&new, "乙", "20261005", "20261005-080000").join("notes.md")
            )
            .unwrap(),
            "跨卷正文"
        );
        assert_eq!(
            std::fs::read_to_string(
                session_dir(&new, "乙", "20261006", "20261006-090000")
                    .join("audio")
                    .join("chunk-001.wav")
            )
            .unwrap(),
            "跨卷正文二"
        );
        assert_eq!(find_sessions(&old, false).len(), 0, "跨卷成功后源应清空");

        std::fs::remove_dir_all(&base).ok();
    }
}

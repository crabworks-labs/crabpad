use crate::{asr, Phase};
use serde_json::{json, Value};

/// 空/非法项目名回退值（老 `meeting::DEFAULT_PROJECT`）
pub const DEFAULT_PROJECT: &str = "默认会议";

// 与老 `bridge.rs` 白名单同口径的长度闸（超限 = 丢包，前端不感知）
pub const MEETING_ID_MAX: usize = 128;
pub const MEETING_TITLE_MAX: usize = 256;
pub const MEETING_PROJECT_MAX: usize = 128;
pub const MEETING_PARTICIPANTS_MAX: usize = 128;
pub const PARTICIPANT_FIELD_MAX: usize = 256;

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

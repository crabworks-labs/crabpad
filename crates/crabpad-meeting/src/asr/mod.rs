//! 本地 ASR 域（设计 `2026-10-23-local-asr-sensevoice-design.md` §3/§4）：
//! Rust 进程内 sherpa-onnx C API × SenseVoice-Small int8 × silero VAD，
//! 单引擎单实例、方言包同构扩展。**无 exe 子进程、无本地服务、无网络**。
//!
//! 模块边界：
//! - [`wav`]  严格 WAV 解析 + 15 秒连续切片（有界内存、原始样本索引）
//! - [`assets`] 资产根解析 / 运行库与模型包校验（完整路径对账，不 basename 串包）
//! - [`ffi`]  v1.13.8 头文件逐字段绑定 + 平台动态加载器（零新增 crate）
//! - [`worker`] 单 worker 线程：懒装载 / 任务调度 / 取消 / 闲置 60s 释放
//!
//! 事件通道：worker → `post_to_ui` 同序投递内部消息（`meetingTranscriptionState`
//! / `meetingTranscriptSeg`），UI 线程（`deliver_bg` 宿主侧前处理）据此改写
//! meeting.json 并转译为 `meetingEvent` 推给前端——worker **只产增量**，
//! 永不整份覆盖会话快照（设计 §4.4）。

pub mod assets;
pub mod capture;
pub mod playback;
pub mod ffi;
pub mod wav;
pub mod worker;

use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};

/// 内部事件类型（worker/采集线程 → UI 线程；UI 侧转译为 meetingEvent 后推 JS）
pub const MSG_STATE: &str = "meetingTranscriptionState";
pub const MSG_SEG: &str = "meetingTranscriptSeg";
pub const MSG_CHUNK: &str = "meetingChunkWritten";
pub const MSG_DEVICE_LOST: &str = "meetingCaptureDeviceLost";
pub const MSG_PLAYBACK_FINISHED: &str = "meetingPlaybackFinished";
pub const MSG_PLAYBACK_POSITION: &str = "meetingPlaybackPosition";
pub const MSG_CAPTURE_ENDED: &str = "meetingCaptureEnded";
pub const MSG_CAPTURE_STARTED: &str = "meetingCaptureStarted";
pub const MSG_AUDIO_LEVEL: &str = "meetingAudioLevel";

/* ---------- 会话元数据（meeting.json 新增子树；旧数据缺键兼容读取） ---------- */

/// 导入音频的来源账目（设计 §4.2 `audioSource`）
#[derive(Clone, Debug, PartialEq)]
pub struct AudioSource {
    /// 归一化副本格式（本构建固定 wav-pcm16-16k-mono）
    pub format: String,
    pub sample_rate: u32,
    pub total_samples: u64,
    /// 完整录音 PCM 载荷 sha256（与 recording-full.wav 载荷一致）
    pub sha256: String,
    pub chunk_seconds: u32,
    pub chunk_count: u32,
    /// 各切片样本边界（前端时间轴/回放定位用；sha 详见 import.json 暂存清单）
    pub chunks: Vec<(u32, u64, u64)>, // (seq, startSample, samples)
}

impl AudioSource {
    pub fn to_json(&self) -> Value {
        json!({
            "format": self.format, "sampleRate": self.sample_rate,
            "totalSamples": self.total_samples, "sha256": self.sha256,
            "chunkSeconds": self.chunk_seconds, "chunkCount": self.chunk_count,
            "chunks": self.chunks.iter()
                .map(|(seq, s, n)| json!({"seq": seq, "startSample": s, "samples": n}))
                .collect::<Vec<_>>(),
        })
    }

    pub fn from_json(v: &Value) -> Option<AudioSource> {
        Some(AudioSource {
            format: v.get("format")?.as_str()?.to_string(),
            sample_rate: v.get("sampleRate")?.as_u64()? as u32,
            total_samples: v.get("totalSamples")?.as_u64()?,
            sha256: v.get("sha256")?.as_str()?.to_string(),
            chunk_seconds: v.get("chunkSeconds").and_then(Value::as_u64).unwrap_or(15) as u32,
            chunk_count: v.get("chunkCount").and_then(Value::as_u64).unwrap_or(0) as u32,
            chunks: v
                .get("chunks")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|c| {
                            Some((
                                c.get("seq")?.as_u64()? as u32,
                                c.get("startSample")?.as_u64()?,
                                c.get("samples")?.as_u64()?,
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default(),
        })
    }
}

/// ASR 作业账目（设计 §4.2 `asr`；`ok` 语义不变——人工确认也置 ok，勿当置信度）
#[derive(Clone, Debug, PartialEq)]
pub struct AsrJobMeta {
    pub id: String,
    /// 作业种类：import = 导入转写；retry = 单片重转（不推进 import 计数）
    pub kind: String,
    pub attempt: u32,
    pub package_id: String,
    /// 模型文件 sha256 前 16 位（对账用；全文在包 checksums.json）
    pub model_sha: String,
    pub stage: String,
    pub processed: u32,
    pub total: u32,
    pub succeeded: u32,
    pub failed: u32,
    pub no_speech: u32,
    pub error: Option<String>,
}

impl AsrJobMeta {
    pub fn to_json(&self) -> Value {
        let mut v = json!({
            "id": self.id, "kind": self.kind, "attempt": self.attempt,
            "packageId": self.package_id, "modelSha": self.model_sha,
            "stage": self.stage, "processed": self.processed, "total": self.total,
            "succeeded": self.succeeded, "failed": self.failed, "noSpeech": self.no_speech,
        });
        if let Some(e) = self.error.as_deref() {
            v["error"] = json!(e);
        }
        v
    }

    pub fn from_json(v: &Value) -> Option<AsrJobMeta> {
        Some(AsrJobMeta {
            id: v.get("id")?.as_str()?.to_string(),
            kind: v
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("import")
                .to_string(),
            attempt: v.get("attempt").and_then(Value::as_u64).unwrap_or(1) as u32,
            package_id: v
                .get("packageId")
                .and_then(Value::as_str)
                .unwrap_or(assets::DEFAULT_PACKAGE_ID)
                .to_string(),
            model_sha: v
                .get("modelSha")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            stage: v
                .get("stage")
                .and_then(Value::as_str)
                .unwrap_or("unknown")
                .to_string(),
            processed: v.get("processed").and_then(Value::as_u64).unwrap_or(0) as u32,
            total: v.get("total").and_then(Value::as_u64).unwrap_or(0) as u32,
            succeeded: v.get("succeeded").and_then(Value::as_u64).unwrap_or(0) as u32,
            failed: v.get("failed").and_then(Value::as_u64).unwrap_or(0) as u32,
            no_speech: v.get("noSpeech").and_then(Value::as_u64).unwrap_or(0) as u32,
            error: v.get("error").and_then(Value::as_str).map(str::to_string),
        })
    }

    /// 终态判定（设计 §4.4：唯一终态集；Cancelling/进行中皆非终态）
    pub fn is_terminal_stage(stage: &str) -> bool {
        matches!(
            stage,
            "done" | "partialFailure" | "noSpeech" | "failed" | "cancelled" | "interrupted"
        )
    }
}

/* ---------- 任务与控制器 ---------- */

/// 导入转写任务（worker 消费；UI 线程只读字段做守卫）
#[derive(Clone, Debug)]
pub struct ImportJob {
    pub job_id: String,
    pub meeting_id: String,
    pub dir: PathBuf,
    /// 外部来源 WAV（resume=true 时忽略）
    pub src_path: PathBuf,
    pub package_id: String,
    pub use_itn: bool,
    pub language: String,
    /// true = 恢复既有作业（不选文件、不重建；校验通过后继续未完成片段）
    pub resume: bool,
}

/// 单段重转任务（seq = 转写段序号；样本区间在场 = 句级段精确重转，
/// 缺省 = 旧 15s 切片模型整片重转）
#[derive(Clone, Debug)]
pub struct RetryJob {
    pub job_id: String,
    pub meeting_id: String,
    pub dir: PathBuf,
    pub seq: u32,
    pub package_id: String,
    pub use_itn: bool,
    pub language: String,
    /// 会议样本坐标 [start, end)（句级段；跨切片由 worker 拼取）
    pub start_sample: Option<u64>,
    pub end_sample: Option<u64>,
}

/// 实时 PCM 批次（采集线程 → worker 实时循环，约 125ms 一批；微信式句级转写）
#[derive(Clone, Debug)]
pub struct LivePcm {
    pub meeting_id: String,
    pub package_id: String,
    pub use_itn: bool,
    pub language: String,
    /// 采集代次，宿主启动录音时分配；不依赖样本位置猜会话边界。
    pub capture_id: u64,
    /// 本次采集启动时已存在的最大转写段号；后续段号从此递增。
    pub next_seq: u32,
    /// 本批首个样本在会议录音中的绝对索引，由采集层提供。
    pub start_sample: u64,
    pub samples: Vec<i16>,
    /// true = 会议停止：flush VAD、解码余量、发最后一段后结束实时态
    pub flush: bool,
}

pub enum Request {
    Import(ImportJob),
    Retry(RetryJob),
    /// 实时转写批次（绕租约——采集自动作业；worker 单线程与用户作业串行）
    Live(LivePcm),
    Cancel { job_id: String },
    /// 进程退出前把 worker 收尾（当前 C 调用返回后释放实例再退出线程）
    Shutdown,
}

/// 引擎/作业状态（meetingStatusResult.localEngine 的宿主权威；bundled 只做
/// stat 级在场检查，完整哈希校验在装载时——状态轮询不做 228MB 哈希）
#[derive(Clone, Debug, PartialEq)]
pub struct EngineStatus {
    pub bundled: bool,
    pub running: bool,
    pub stage: Option<String>,
    pub package_id: Option<String>,
    /// bundled=false 时的人话缺件清单（含资产根）
    pub missing: Option<String>,
}

#[derive(Default)]
pub(crate) struct StatusShared {
    running: bool,
    stage: Option<String>,
    package_id: Option<String>,
}

/// 当前作业租约（取消位 + 身份）；worker 与控制器共享
#[derive(Clone)]
pub(crate) struct JobLease {
    job_id: String,
    meeting_id: String,
    dir: PathBuf,
    cancel: Arc<AtomicBool>,
}

/// ASR 控制器：UI 线程入口（接受/取消/状态）；全局单例（见 [`init`]）
pub struct Controller {
    tx: mpsc::Sender<Request>,
    lease: Arc<Mutex<Option<JobLease>>>,
    status: Arc<Mutex<StatusShared>>,
}

static CONTROLLER: OnceLock<Controller> = OnceLock::new();
/// 作业号发生器（jobId 唯一性；时间戳 + 序号）
static JOB_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn new_job_id(prefix: &str) -> String {
    let n = JOB_SEQ.fetch_add(1, Ordering::Relaxed) + 1;
    format!("{prefix}-{}-{n}", crate::now_unix())
}

/// 初始化全局控制器并启动 worker 线程。`emit` = UI 投递回调
/// （appshell::post_to_ui；单 worker 线程顺序调用，天然保序）。
/// 重复初始化返回 Err（进程内引擎只有一份）。
pub fn init(emit: Arc<dyn Fn(String) + Send + Sync>) -> Result<(), String> {
    let (tx, rx) = mpsc::channel::<Request>();
    let lease = Arc::new(Mutex::new(None::<JobLease>));
    let status = Arc::new(Mutex::new(StatusShared::default()));
    let spawn = std::thread::Builder::new()
        .name("asr-worker".into())
        .spawn({
            let lease = lease.clone();
            let status = status.clone();
            move || worker::run(rx, emit, lease, status)
        });
    if spawn.is_err() {
        return Err("ASR worker 线程启动失败".into());
    }
    CONTROLLER
        .set(Controller { tx, lease, status })
        .map_err(|_| "ASR 控制器重复初始化".to_string())
}

/// 全局控制器（未初始化 = None；UI 守卫据此报「引擎不可用」）
pub fn controller() -> Option<&'static Controller> {
    CONTROLLER.get()
}

impl Controller {
    fn lease_is(&self, job_id: &str) -> bool {
        self.lease
            .lock()
            .map(|g| g.as_ref().map(|l| l.job_id == job_id).unwrap_or(false))
            .unwrap_or(false)
    }

    /// 是否有作业在途（rename/迁移守卫用）
    pub fn is_busy(&self) -> bool {
        self.lease.lock().map(|g| g.is_some()).unwrap_or(false)
    }

    /// 在途作业 id（取消与幂等判定）
    pub fn current_job_id(&self) -> Option<String> {
        self.lease.lock().ok().and_then(|g| g.as_ref().map(|l| l.job_id.clone()))
    }

    fn set_lease(&self, lease: Option<JobLease>) {
        if let Ok(mut g) = self.lease.lock() {
            *g = lease;
        }
    }

    /// 接受导入任务。忙 = Err("已有转写任务进行中")。
    pub fn start_import(&self, mut job: ImportJob) -> Result<(), String> {
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut g = self.lease.lock().map_err(|_| "ASR 状态锁中毒")?;
            if g.is_some() {
                return Err("已有转写任务进行中".into());
            }
            *g = Some(JobLease {
                job_id: job.job_id.clone(),
                meeting_id: job.meeting_id.clone(),
                dir: job.dir.clone(),
                cancel: cancel.clone(),
            });
        }
        job.package_id = sanitize_package_ref(&job.package_id);
        if self.tx.send(Request::Import(job)).is_err() {
            self.set_lease(None);
            return Err("ASR worker 已退出".into());
        }
        Ok(())
    }

    /// 接受单片重转（与导入互斥——同一引擎实例串行）。
    pub fn start_retry(&self, mut job: RetryJob) -> Result<(), String> {
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut g = self.lease.lock().map_err(|_| "ASR 状态锁中毒")?;
            if g.is_some() {
                return Err("已有转写任务进行中".into());
            }
            *g = Some(JobLease {
                job_id: job.job_id.clone(),
                meeting_id: job.meeting_id.clone(),
                dir: job.dir.clone(),
                cancel: cancel.clone(),
            });
        }
        job.package_id = sanitize_package_ref(&job.package_id);
        if self.tx.send(Request::Retry(job)).is_err() {
            self.set_lease(None);
            return Err("ASR worker 已退出".into());
        }
        Ok(())
    }

    /// 请求取消当前作业（幂等；worker 在片/段边界响应，正在执行的单次 C 调用
    /// 返回后才释放——设计 §3.5：不 TerminateThread、不提前 Destroy）
    pub fn cancel(&self, job_id: &str) -> bool {
        if !self.lease_is(job_id) {
            return false;
        }
        if let Some(lease) = self.lease.lock().ok().and_then(|g| g.clone()) {
            if lease.job_id == job_id {
                lease.cancel.store(true, Ordering::SeqCst);
                return true;
            }
        }
        false
    }

    /// 作业提交时捕获的权威目录；UI 切换会话、同时间戳的另一项目都不改变它。
    pub fn job_dir(&self, meeting_id: &str, job_id: &str) -> Option<PathBuf> {
        let guard = self.lease.lock().ok()?;
        guard.as_ref().filter(|l| l.meeting_id == meeting_id && l.job_id == job_id).map(|l| l.dir.clone())
    }

    /// 检查与释放在同一把锁内；迟到终态及不持租约的 live 作业不能释放后来任务。
    pub fn finish_job(&self, meeting_id: &str, job_id: &str) {
        if let Ok(mut guard) = self.lease.lock() {
            if guard.as_ref().is_some_and(|l| l.meeting_id == meeting_id && l.job_id == job_id) {
                *guard = None;
            }
        }
    }

    /// worker 队列直入队通道（实时采集片专用：绕租约——采集片是自动作业，
    /// 用户级 import/retry 仍走 start_* 的租约门控；worker 单线程天然串行）
    pub fn raw_sender(&self) -> Option<std::sync::mpsc::Sender<Request>> {
        self.tx.clone().into()
    }

    /// 状态快照（meetingStatusReply 用；presence 走 stat 级检查）
    pub fn engine_status(&self) -> EngineStatus {
        let (running, stage, package_id) = {
            let g = self.status.lock().ok();
            match g {
                Some(s) => (s.running, s.stage.clone(), s.package_id.clone()),
                None => (false, None, None),
            }
        };
        let root = assets::resolve_root().ok();
        let presence = assets::check_presence(root.as_deref());
        EngineStatus {
            bundled: presence.bundled(),
            running,
            stage,
            package_id,
            missing: if presence.bundled() {
                None
            } else {
                Some(presence.missing(root.as_deref()))
            },
        }
    }
}

/// 包引用消毒（控制器入口统一做一次；worker 侧不再信外部字符串）
fn sanitize_package_ref(id: &str) -> String {
    let t = id.trim();
    if assets::valid_package_id(t) {
        t.to_string()
    } else {
        assets::DEFAULT_PACKAGE_ID.to_string()
    }
}

/// 供 UI 线程构造内部消息 → JS 转译（事件序号由宿主 meeting_event 生成）
/// 附加载荷：`imported` 态携带 audioSource（UI 线程落 meeting.json 用）、
/// `loading` 态携带 modelSha（作业对账用）；其余态传 `json!({})`
pub fn state_msg(
    meeting_id: &str,
    job_id: &str,
    attempt: u32,
    stage: &str,
    counts: (u32, u32, u32, u32, u32),
    error: Option<&str>,
    package_id: &str,
    extra: Value,
) -> String {
    let (processed, total, succeeded, failed, no_speech) = counts;
    let mut v = json!({
        "t": MSG_STATE,
        "meetingId": meeting_id, "jobId": job_id, "attempt": attempt,
        "stage": stage, "processed": processed, "total": total,
        "succeeded": succeeded, "failed": failed, "noSpeech": no_speech,
        "packageId": package_id,
    });
    if let Some(e) = error {
        v["error"] = json!(e);
    }
    if let (Some(obj), Some(extra_obj)) = (v.as_object_mut(), extra.as_object()) {
        for (k, val) in extra_obj {
            obj.insert(k.clone(), val.clone());
        }
    }
    v.to_string()
}

/// 采集线程：一片切片落盘通知（UI 线程据此更新 chunk_seq/chunks_total 权威账目
/// 并转 chunkDone 事件——前端既有 pending 占位卡语义直接复用）
pub fn chunk_written_msg(meeting_id: &str, seq: u32, samples: u64) -> String {
    json!({
        "t": MSG_CHUNK,
        "meetingId": meeting_id, "seq": seq, "samples": samples,
    })
    .to_string()
}

/// 采集线程：设备丢失/初始化失败（UI 线程转 meetingEvent error；会议不悬挂）
pub fn device_lost_msg(meeting_id: &str, capture_id: u64, error: &str) -> String {
    json!({
        "t": MSG_DEVICE_LOST,
        "meetingId": meeting_id, "captureId": capture_id, "error": error,
    })
    .to_string()
}

/// 采集线程终态（老架构 CaptureEvent::Ended 同语义）：线程退出必发一次
/// （UI 侧仅消费不转事件——录音状态由 localEngine.recording 对账）
pub fn capture_started_msg(meeting_id: &str, capture_id: u64) -> String {
    json!({"t": MSG_CAPTURE_STARTED, "meetingId": meeting_id, "captureId": capture_id}).to_string()
}

pub fn audio_level_msg(meeting_id: &str, capture_id: u64, level: f32, samples: u64) -> String {
    json!({"t": MSG_AUDIO_LEVEL, "meetingId": meeting_id, "captureId": capture_id, "level": level, "samples": samples}).to_string()
}

pub fn capture_ended_msg(meeting_id: &str, capture_id: u64) -> String {
    json!({
        "t": MSG_CAPTURE_ENDED,
        "meetingId": meeting_id, "captureId": capture_id,
    })
    .to_string()
}

/// 回放线程：一段音频播完/停止/失败（UI 复位播放按钮态）
pub fn playback_finished_msg(meeting_id: &str, name: &str, id: u64, error: Option<&str>) -> String {
    json!({
        "t": MSG_PLAYBACK_FINISHED,
        "meetingId": meeting_id, "name": name, "playbackId": id, "error": error,
    })
    .to_string()
}

pub fn playback_position_msg(
    meeting_id: &str,
    name: &str,
    id: u64,
    position: u64,
    total: u64,
) -> String {
    json!({
        "t": MSG_PLAYBACK_POSITION, "meetingId": meeting_id, "name": name,
        "playbackId": id, "positionSample": position, "totalSamples": total,
    })
    .to_string()
}

#[allow(clippy::too_many_arguments)]
pub fn seg_msg(
    meeting_id: &str,
    job_id: &str,
    attempt: u32,
    seq: u32,
    speaker_tag: &str,
    speaker: &str,
    text: &str,
    t0: i64,
    t1: i64,
    start_sample: u64,
    end_sample: u64,
    ok: bool,
    source_lang: &str,
    language_hint: &str,
) -> String {
    json!({
        "t": MSG_SEG,
        "meetingId": meeting_id, "jobId": job_id, "attempt": attempt,
        "seq": seq, "speakerTag": speaker_tag, "speaker": speaker, "text": text,
        "t0": t0, "t1": t1, "ok": ok,
        "startSample": start_sample, "endSample": end_sample,
        "sourceLang": source_lang, "languageHint": language_hint,
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meta_round_trip_and_terminal_stages() {
        let m = AsrJobMeta {
            id: "asr-1-1".into(),
            kind: "import".into(),
            attempt: 2,
            package_id: "sensevoice-small".into(),
            model_sha: "c71f0ce00bec95b0".into(),
            stage: "transcribing".into(),
            processed: 3,
            total: 9,
            succeeded: 2,
            failed: 1,
            no_speech: 0,
            error: None,
        };
        let back = AsrJobMeta::from_json(&m.to_json()).unwrap();
        assert_eq!(back, m);
        // 旧数据缺 kind/error 容忍
        let legacy = AsrJobMeta::from_json(&json!({"id":"x","stage":"done"})).unwrap();
        assert_eq!(legacy.kind, "import");
        assert_eq!(legacy.attempt, 1);
        assert!(legacy.error.is_none());
        for s in ["done", "partialFailure", "noSpeech", "failed", "cancelled", "interrupted"] {
            assert!(AsrJobMeta::is_terminal_stage(s), "{s} 应为终态");
        }
        for s in ["transcribing", "loading", "importing", "cancelling", "validating", "unknown"] {
            assert!(!AsrJobMeta::is_terminal_stage(s), "{s} 不应为终态");
        }
    }

    #[test]
    fn audio_source_round_trip() {
        let a = AudioSource {
            format: "wav-pcm16-16k-mono".into(),
            sample_rate: 16000,
            total_samples: 480_000,
            sha256: "abc".into(),
            chunk_seconds: 15,
            chunk_count: 2,
            chunks: vec![(1, 0, 240_000), (2, 240_000, 240_000)],
        };
        let back = AudioSource::from_json(&a.to_json()).unwrap();
        assert_eq!(back, a);
    }

    #[test]
    fn state_and_seg_msg_shapes() {
        let s = state_msg("m1", "j1", 1, "transcribing", (3, 9, 2, 1, 0), None, "sensevoice-small", json!({}));
        let v: Value = serde_json::from_str(&s).unwrap();
        assert_eq!(v["t"], MSG_STATE);
        assert_eq!(v["processed"], 3);
        assert!(v.get("error").is_none(), "成功态不带 error 键");
        let s = state_msg("m1", "j1", 1, "failed", (0, 0, 0, 0, 0), Some("boom"), "sensevoice-small", json!({}));
        let v: Value = serde_json::from_str(&s).unwrap();
        assert_eq!(v["error"], "boom");
        let g = seg_msg("m1", "j1", 1, 2, "说话人1", "主理人", "你好", 15, 30, 240_000, 480_000, true, "zh", "zh");
        let v: Value = serde_json::from_str(&g).unwrap();
        assert_eq!(v["t"], MSG_SEG);
        assert_eq!(v["startSample"], 240_000);
        assert_eq!(v["t1"], 30);
    }
}

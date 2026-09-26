//! 会议域宿主编排（2026-09-14 自 main.rs 域拆分）：会议纪要状态机编排 + 会话落盘 +
//! 会议配置库（meeting.sqlite3 权威）+ 录音/切片/ASR 转写管线 + 本地引擎管理。
//! main.rs 只留窗口壳/启动/dispatch/文件 IO/设置 flow；新会议域代码一律进本文件
//! （AGENTS.md 硬性约定 9）。回包纪律：后台线程一律 post_to_ui，不直触 WebHost COM。

use crate::{SETTINGS, bridge, db, http, meeting, meeting_asr_local, meeting_audio, post_to_ui, settings, webhost};

/// 会议会话（M1 单活动会话；UI 线程独占，meeting.rs 状态机驱动）
static MEETING: std::sync::Mutex<Option<meeting::MeetingSession>> = std::sync::Mutex::new(None);
/// Serializes file-authoritative meeting mutations while leaving MEETING free during I/O.
static MEETING_PERSIST: std::sync::Mutex<()> = std::sync::Mutex::new(());
/// SQLite meeting history index; unavailable means file-backed scanning remains authoritative.
pub(crate) static MEETING_DB: std::sync::Mutex<Option<db::DbStore>> = std::sync::Mutex::new(None);
/// 会议域配置库（P7-M6）：`<数据根>\meeting.sqlite3`，承载会议设置 + 参会人档案等
/// **权威数据**。与 MEETING_DB（history.sqlite3，可重建派生索引）分库——索引损坏
/// 重建/存储迁移不得波及配置。不可用 = 降级读 settings.json 旧路径（零功能损失）。
static MEETING_CONFIG_DB: std::sync::Mutex<Option<db::DbStore>> = std::sync::Mutex::new(None);
/// 会议设置子树内存权威（meeting_settings 表单键 `meeting` 的 JSON 镜像；
/// meetingSettingsSet 直改缓存+落库，宿主各读点零锁开销）。None = 库不可用，走降级。
static MEETING_SETTINGS: std::sync::Mutex<Option<serde_json::Value>> =
    std::sync::Mutex::new(None);
/// 当前会话目录（meetingNotes 落盘与状态查询定位；None = 无会话）
static MEETING_DIR: std::sync::Mutex<Option<std::path::PathBuf>> = std::sync::Mutex::new(None);
/// 会议事件序号（meetingEvent seq，会话内单调递增防乱序；建会归零）
static MEETING_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// 会议录音采集句柄（None = 未开录音；M2 meetingRecordOn/Off 驱动）
static MEETING_AUDIO: std::sync::Mutex<Option<meeting_audio::CaptureHandle>> =
    std::sync::Mutex::new(None);

#[derive(Clone)]
struct MeetingPipelineToken {
    generation: u64,
    cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl MeetingPipelineToken {
    fn new(generation: u64) -> Self {
        Self {
            generation,
            cancelled: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }

    fn cancel(&self) {
        self.cancelled
            .store(true, std::sync::atomic::Ordering::Release);
    }

    fn allows(&self, generation: u64) -> bool {
        self.generation == generation && !self.cancelled.load(std::sync::atomic::Ordering::Acquire)
    }
}

fn pipeline_commit_guard<'a>(
    persist: &'a std::sync::Mutex<()>,
    token: &MeetingPipelineToken,
) -> Option<std::sync::MutexGuard<'a, ()>> {
    let guard = persist.lock().unwrap();
    token.allows(token.generation).then_some(guard)
}

#[cfg(test)]
fn pipeline_commit(
    persist: &std::sync::Mutex<()>,
    token: &MeetingPipelineToken,
    commit: impl FnOnce(),
) -> bool {
    let _guard = persist.lock().unwrap();
    if !token.allows(token.generation) {
        return false;
    }
    commit();
    true
}

fn archive_commit(
    persist: &std::sync::Mutex<()>,
    tokens: &[MeetingPipelineToken],
    commit: impl FnOnce(),
) {
    for token in tokens {
        token.cancel();
    }
    let _guard = persist.lock().unwrap();
    commit();
}

struct PipelineSender<T> {
    inner: std::sync::Arc<std::sync::Mutex<Option<std::sync::mpsc::Sender<T>>>>,
}

impl<T> Clone for PipelineSender<T> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

impl<T> PipelineSender<T> {
    fn new(sender: std::sync::mpsc::Sender<T>) -> Self {
        Self {
            inner: std::sync::Arc::new(std::sync::Mutex::new(Some(sender))),
        }
    }

    fn send(&self, value: T) -> Result<(), std::sync::mpsc::SendError<T>> {
        let guard = self.inner.lock().unwrap();
        match guard.as_ref() {
            Some(sender) => sender.send(value),
            None => Err(std::sync::mpsc::SendError(value)),
        }
    }

    fn close(&self) {
        self.inner.lock().unwrap().take();
    }
}

#[derive(Clone, Copy, Debug)]
enum CapturePipelineExit {
    Ended,
    DeviceLost,
    CaptureDisconnected,
}

fn close_sender_for_capture_exit<T>(_exit: CapturePipelineExit, sender: &PipelineSender<T>) {
    sender.close();
}

fn close_sender_for_asr_only<T>(sender: &PipelineSender<T>) {
    sender.close();
}

struct MeetingPipeline {
    meeting_id: String,
    token: MeetingPipelineToken,
    asr_sender: PipelineSender<AsrJob>,
    pipeline_join: Option<std::thread::JoinHandle<()>>,
    asr_join: Option<std::thread::JoinHandle<()>>,
}

static MEETING_PIPELINE_GENERATION: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);
static MEETING_PIPELINES: std::sync::Mutex<Vec<MeetingPipeline>> =
    std::sync::Mutex::new(Vec::new());
/// ASR 切片任务（队列载荷：路径 + 时间窗，时间窗由切片时刻精确携带）
struct AsrJob {
    path: String,
    seq: u32,
    t0: i64,
    t1: i64,
}

/// 待转写切片数（Stopping 后是否需要转写收尾的判定依据）
static MEETING_ASR_PENDING: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// 本地语音转文字子进程（whisper.cpp server；打开会议模式自动拉起、关闭自动结束）
pub(crate) static MEETING_LOCAL_ASR: std::sync::Mutex<Option<std::process::Child>> =
    std::sync::Mutex::new(None);
/// 本地引擎激活位（whisper=子进程 spawn 成功；sherpa=引擎解析成功即置位——
/// 按切片调 CLI 无常驻进程）。None = 本地引擎未激活（走云端/未配置）
static MEETING_LOCAL_ASR_KIND: std::sync::Mutex<Option<LocalAsrKind>> =
    std::sync::Mutex::new(None);
/// 在线 ASR 失败（额度耗尽/网络不可达）后切本地引擎的回退位（用户确认语义：
/// 配置了在线就不启动本地；在线失败才提醒并切本地，置位后本会话内持续用本地）
static MEETING_ASR_FALLBACK: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
/// 会话内钉死的本地 ASR 路由（activate_local_engine 成功置位 / modeOff 清除）：
/// 防会中改设置（engine/modelType/hotwords/itn）导致同会话中途换模型、输出风格漂移
static MEETING_ACTIVE_ROUTE: std::sync::Mutex<Option<AsrRoute>> = std::sync::Mutex::new(None);
/// 暂停恢复残音丢弃（毫秒）：Pause 不排空采集缓冲，恢复后先丢弃 200ms 旧 PCM，
/// 防跨暂停语句粘连与时间轴漂移（Resume 置位，管线线程消费清零）
static MEETING_RESUME_DISCARD_MS: std::sync::atomic::AtomicI64 =
    std::sync::atomic::AtomicI64::new(0);
/// 落盘失败被暂存的转写段（磁盘满等瞬时故障）：随下一次成功落盘一并补写，不丢段
/// （此前 finalize 落盘失败仅发事件，段落内存/磁盘双丢且 ASR 任务已消费）
static MEETING_LOST_PARAS: std::sync::Mutex<Vec<meeting::TranscriptPara>> =
    std::sync::Mutex::new(Vec::new());
/// 段级翻译 busy 门控（LLM 调用进行中防重复提交）
static MEETING_TRANSLATE_BUSY: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
/// 本轮成功落盘后待推送 transcript 事件的补写段落（finalize 内部编排用）
static MEETING_LOST_PARAS_NOTIFY: std::sync::Mutex<Vec<meeting::TranscriptPara>> =
    std::sync::Mutex::new(Vec::new());

/// 当前会话目录下的音频切片资源（webhost handlers 回放通道消费；None = 拒绝）。
/// 除切片外放行合并产物 recording-full.wav（会议详情「总录音回放」，上限放宽到
/// 512MB——16k/16bit/mono 下 ≈4.5 小时，正常会议远达不到）
pub(crate) fn meeting_audio_asset(name: &str) -> Option<(Vec<u8>, &'static str)> {
    if name.contains("..") || name.contains('\\') || name.contains('/') {
        return None;
    }
    let is_full = name == crate::meeting::FULL_RECORDING_NAME;
    if !is_full && crate::meeting::parse_chunk_seq(name).is_none() {
        return None;
    }
    let dir = MEETING_DIR.lock().unwrap().clone()?;
    let path = dir.join(name);
    let meta = std::fs::metadata(&path).ok()?;
    let cap = if is_full {
        512 * 1024 * 1024
    } else {
        64 * 1024 * 1024
    };
    if !meta.is_file() || meta.len() > cap {
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    Some((bytes, "audio/wav"))
}

pub(crate) fn effective_meeting_root(editor: &serde_json::Value, data_root: Option<&std::path::Path>) -> Option<std::path::PathBuf> {
    editor
        .get("meetingStorageDir")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| data_root.map(|root| root.join("meetings")))
}

pub(crate) fn prepare_portable_meeting_settings(
    settings: &mut settings::Settings,
    enabled: bool,
    target: &std::path::Path,
    old_roots: &[std::path::PathBuf],
) {
    settings.cache.portable = enabled;
    settings.editor["meetingStorageDir"] =
        serde_json::Value::String(target.to_string_lossy().into_owned());
    for root in old_roots {
        let path = root.to_string_lossy();
        settings::record_meeting_storage_paths(settings, [path.as_ref()]);
    }
}

pub(crate) fn finish_portable_meeting_settings(
    settings: &mut settings::Settings,
    failed: &[std::path::PathBuf],
) {
    settings.meeting_storage_history.clear();
    for root in failed {
        let path = root.to_string_lossy();
        settings::record_meeting_storage_paths(settings, [path.as_ref()]);
    }
}

// ---------- 会议纪要（M1，meeting.rs 状态机 + 会话落盘编排） ----------

/// 会议存储根：editor.meetingStorageDir（设置→存储 自定义，非空生效）>
/// data_root\meetings（缺省）。零宿主 settings 结构改动（editor 子树原样透传）
fn meeting_storage_root() -> Option<std::path::PathBuf> {
    // 权威序：会议设置库（meeting_settings.meeting.storageDir）> settings.json 旧路径
    // （配置库不可用时降级）> 数据根\meetings 缺省
    let db_custom = meeting_setting_str_or_legacy("storageDir", "");
    let db_custom = db_custom.trim();
    if !db_custom.is_empty() {
        return Some(std::path::PathBuf::from(db_custom));
    }
    let custom = SETTINGS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|s| {
            s.editor
                .get("meetingStorageDir")
                .and_then(serde_json::Value::as_str)
        })
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(std::path::PathBuf::from);
    custom.or_else(|| settings::data_root().map(|r| r.join("meetings")))
}

/// 会议配置库根目录。运行态 = settings::data_root()；测试态强制走覆盖/进程级
/// 临时目录——单测不得触碰真实 %APPDATA%\CrabPad（回归：meeting_open 自锁死测试
/// 因配置库落真实数据根而「会话不存在」，且测试运行会向用户数据根播种文件）。
#[cfg(not(test))]
fn meeting_config_data_root() -> Option<std::path::PathBuf> {
    settings::data_root()
}

#[cfg(test)]
static MEETING_CONFIG_ROOT_OVERRIDE: std::sync::Mutex<Option<std::path::PathBuf>> =
    std::sync::Mutex::new(None);

/// 串行化触及配置库覆盖位/缓存的测试（override 是进程级单点，并行测试互踩
/// 会令 ensure 命中他人临时目录——症状为 doc 读出空值/存储根漂移）
#[cfg(test)]
static MEETING_CONFIG_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
fn meeting_config_data_root() -> Option<std::path::PathBuf> {
    MEETING_CONFIG_ROOT_OVERRIDE
        .lock()
        .unwrap()
        .clone()
        .or_else(|| {
            Some(
                std::env::temp_dir()
                    .join(format!("crabpad-test-meeting-cfg-{}", std::process::id())),
            )
        })
}

/// 会议配置库懒打开（配置根\meeting.sqlite3）+ 设置缓存装载/播种（幂等）。
/// 首次打开且库中无 `meeting` 键 = 一次性迁移：从 settings.json editor.meeting 子树
/// + meetingStorageDir 播种写回 DB（老升级路径；此后 DB 权威，settings.json 不再读）。
/// 打开/播种失败仅落 diag，返回 false——各读点降级 settings.json 旧路径。
fn ensure_meeting_config_db() -> bool {
    if MEETING_SETTINGS.lock().unwrap().is_some() {
        return true;
    }
    let Some(root) = meeting_config_data_root() else {
        return false;
    };
    let db_path = root.join("meeting.sqlite3");
    let store = match db::DbStore::open(&db_path) {
        Ok(store) => store,
        Err(error) => {
            webhost::diag(&format!("meeting config db unavailable, legacy settings.json fallback: {error}"));
            return false;
        }
    };
    let doc = match store.settings_get("meeting") {
        Ok(Some(json)) => serde_json::from_str::<serde_json::Value>(&json)
            .ok()
            .filter(|v| v.is_object()),
        Ok(None) => None,
        Err(error) => {
            // 读失败 ≠ 空库：此时播种会用 settings.json 旧值覆盖 DB 现值（用户在
            // 库里改过、settings.json 未同步的配置被一次瞬时 IO 错误回滚）。
            // 降级本会话走 legacy 读（零功能损失），绝不写库
            webhost::diag(&format!("meeting config db read failed, legacy fallback without seeding: {error}"));
            return false;
        }
    };
    let doc = match doc {
        Some(doc) => Some(doc),
        None => seed_meeting_settings(&store),
    };
    match doc {
        Some(doc) => {
            // 句柄登记到全局（settingsSet 落库 / 参会人档案读写都经 MEETING_CONFIG_DB）
            *MEETING_CONFIG_DB.lock().unwrap() = Some(store);
            *MEETING_SETTINGS.lock().unwrap() = Some(doc);
            true
        }
        None => false,
    }
}

/// 从 settings.json 播种会议设置并写回配置库（一次性迁移；写失败也返回播种值——
/// 本会话内缓存仍可用，重启后重播种，settings.json 值未变则幂等）
fn seed_meeting_settings(store: &db::DbStore) -> Option<serde_json::Value> {
    let doc = legacy_meeting_settings_doc();
    let json = serde_json::to_string(&doc).ok()?;
    match store.settings_put("meeting", &json) {
        Ok(()) => {
            webhost::diag("meeting settings migrated settings.json -> meeting.sqlite3");
            Some(doc)
        }
        Err(error) => {
            webhost::diag(&format!("meeting settings migration write failed: {error}"));
            Some(doc)
        }
    }
}

/// settings.json 旧路径的会议设置子树（播种源/降级读；缺字段以缺省值兜底）
fn legacy_meeting_settings_doc() -> serde_json::Value {
    let guard = SETTINGS.lock().unwrap();
    let m = guard
        .as_ref()
        .and_then(|s| s.editor.get("meeting"))
        .cloned()
        .unwrap_or(serde_json::json!({}));
    let local = m.get("local").cloned().unwrap_or(serde_json::json!({}));
    let storage_dir = guard
        .as_ref()
        .and_then(|s| s.editor.get("meetingStorageDir"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_string();
    serde_json::json!({
        "asrUrl": m.get("asrUrl").and_then(serde_json::Value::as_str).unwrap_or(""),
        "asrKey": m.get("asrKey").and_then(serde_json::Value::as_str).unwrap_or(""),
        "asrFormat": m.get("asrFormat").and_then(serde_json::Value::as_str).unwrap_or("openai-audio"),
        "asrModel": m.get("asrModel").and_then(serde_json::Value::as_str).unwrap_or("whisper-1"),
        "llmUrl": m.get("llmUrl").and_then(serde_json::Value::as_str).unwrap_or(""),
        "llmKey": m.get("llmKey").and_then(serde_json::Value::as_str).unwrap_or(""),
        "llmModel": m.get("llmModel").and_then(serde_json::Value::as_str).unwrap_or(""),
        "speaker": m.get("speaker").and_then(serde_json::Value::as_bool).unwrap_or(false),
        "storageDir": storage_dir,
        "asrLang": m.get("asrLang").and_then(serde_json::Value::as_str).unwrap_or("auto"),
        "translateLang": m.get("translateLang").and_then(serde_json::Value::as_str).unwrap_or("off"),
        "minutesNormalize": m.get("minutesNormalize").and_then(serde_json::Value::as_bool).unwrap_or(true),
        "local": {
            "enabled": local.get("enabled").and_then(serde_json::Value::as_bool).unwrap_or(true),
            "exe": local.get("exe").and_then(serde_json::Value::as_str).unwrap_or(""),
            "model": local.get("model").and_then(serde_json::Value::as_str).unwrap_or(""),
            "port": local.get("port").and_then(serde_json::Value::as_u64).unwrap_or(18930),
            "engine": local.get("engine").and_then(serde_json::Value::as_str).unwrap_or("whisper"),
            "modelType": local.get("modelType").and_then(serde_json::Value::as_str).unwrap_or("sense-voice"),
            "hotwords": local.get("hotwords").and_then(serde_json::Value::as_str).unwrap_or(""),
            "itn": local.get("itn").and_then(serde_json::Value::as_bool).unwrap_or(true),
        },
    })
}

/// 会议设置权威值（缓存优先；缓存未建 = 配置库不可用，降级 settings.json 现读）
fn meeting_settings_doc() -> serde_json::Value {
    if ensure_meeting_config_db() {
        if let Some(doc) = MEETING_SETTINGS.lock().unwrap().as_ref() {
            return doc.clone();
        }
    }
    legacy_meeting_settings_doc()
}

/// 会议设置字符串字段（缺省回退）
fn meeting_setting_str(doc: &serde_json::Value, key: &str, default: &str) -> String {
    doc.get(key)
        .and_then(serde_json::Value::as_str)
        .unwrap_or(default)
        .to_string()
}

/// 无参便利版（存储根读点用）
fn meeting_setting_str_or_legacy(key: &str, default: &str) -> String {
    meeting_setting_str(&meeting_settings_doc(), key, default)
}

/// meetingSettingsSet 白名单清洗 + 浅合并（纯函数，单测覆盖）。
/// 字符串字段超长截断、asrFormat 白名单、端口 1..=65535、布尔字段仅认 bool；
/// 未知键丢弃。返回合并后的完整子树。
fn merge_meeting_settings(current: &serde_json::Value, patch: &serde_json::Value) -> serde_json::Value {
    const STR_KEYS: [(&str, usize); 8] = [
        ("asrUrl", 2048),
        ("asrKey", 512),
        ("asrModel", 128),
        ("llmUrl", 2048),
        ("llmKey", 512),
        ("llmModel", 128),
        ("storageDir", 1024),
        ("asrFormat", 32),
    ];
    let mut next = current.clone();
    for (key, cap) in STR_KEYS {
        if let Some(v) = patch.get(key).and_then(serde_json::Value::as_str) {
            let mut value: String = v.chars().take(cap).collect();
            if key == "asrFormat" && value != "openai-audio" && value != "whisper-cpp" {
                continue; // 非法格式保持现值
            }
            if key != "storageDir" {
                value = value.trim().to_string();
            }
            next[key] = serde_json::Value::String(value);
        }
    }
    if let Some(v) = patch.get("speaker").and_then(serde_json::Value::as_bool) {
        next["speaker"] = serde_json::Value::Bool(v);
    }
    if let Some(v) = patch.get("asrLang").and_then(serde_json::Value::as_str) {
        if matches!(v, "auto" | "zh" | "en") {
            next["asrLang"] = serde_json::Value::String(v.to_string());
        } // 非法值保持现值（缺省 auto）
    }
    if let Some(v) = patch.get("translateLang").and_then(serde_json::Value::as_str) {
        if matches!(v, "off" | "zh" | "en") {
            next["translateLang"] = serde_json::Value::String(v.to_string());
        } // 非法值保持现值（缺省 off）
    }
    if let Some(v) = patch.get("minutesNormalize").and_then(serde_json::Value::as_bool) {
        next["minutesNormalize"] = serde_json::Value::Bool(v);
    }
    if let Some(local) = patch.get("local").filter(|v| v.is_object()) {
        let entry = next
            .as_object_mut()
            .unwrap()
            .entry("local")
            .or_insert_with(|| serde_json::json!({}));
        if let Some(v) = local.get("enabled").and_then(serde_json::Value::as_bool) {
            entry["enabled"] = serde_json::Value::Bool(v);
        }
        for key in ["exe", "model"] {
            if let Some(v) = local.get(key).and_then(serde_json::Value::as_str) {
                entry[key] = serde_json::Value::String(v.chars().take(1024).collect());
            }
        }
        if let Some(v) = local.get("engine").and_then(serde_json::Value::as_str) {
            if v == "whisper" || v == "sherpa" {
                entry["engine"] = serde_json::Value::String(v.to_string());
            } // 非法值保持现值（缺省 whisper）
        }
        if let Some(v) = local.get("modelType").and_then(serde_json::Value::as_str) {
            if matches!(v, "sense-voice" | "fire-red-ctc" | "qwen3-asr") {
                entry["modelType"] = serde_json::Value::String(v.to_string());
            } // 非法值保持现值（缺省 sense-voice）
        }
        if let Some(v) = local.get("hotwords").and_then(serde_json::Value::as_str) {
            entry["hotwords"] =
                serde_json::Value::String(v.chars().take(512).collect::<String>());
        }
        if let Some(v) = local.get("itn").and_then(serde_json::Value::as_bool) {
            entry["itn"] = serde_json::Value::Bool(v);
        }
        if let Some(v) = local.get("port").and_then(serde_json::Value::as_u64) {
            if (1..=65535).contains(&v) {
                entry["port"] = serde_json::Value::Number(v.into());
            }
        }
    }
    next
}

/// 持久化会议设置（缓存 + 配置库；库失败 = 缓存仍生效，重启后重播种丢失改动——
/// 落 diag 提醒）。返回是否成功落库。
fn persist_meeting_settings(doc: serde_json::Value) -> bool {
    let json = match serde_json::to_string(&doc) {
        Ok(json) => json,
        Err(_) => return false,
    };
    let ok = MEETING_CONFIG_DB
        .lock()
        .unwrap()
        .as_ref()
        .map(|store| store.settings_put("meeting", &json).is_ok())
        .unwrap_or(false);
    *MEETING_SETTINGS.lock().unwrap() = Some(doc);
    if !ok {
        webhost::diag("meeting settings persist failed (cache-only, will re-seed on restart)");
    }
    ok
}

/// 参会人档案字段清洗（长度上限；姓名必非空）
fn sanitize_profile_fields(
    name: &str,
    organization: &str,
    title: &str,
    contact: &str,
) -> Option<(String, String, String, String)> {
    let cap = |s: &str, n: usize| s.trim().chars().take(n).collect::<String>();
    let name = cap(name, 64);
    if name.is_empty() {
        return None;
    }
    Some((name, cap(organization, 128), cap(title, 128), cap(contact, 128)))
}

pub(crate) fn meeting_storage_roots() -> Vec<std::path::PathBuf> {
    let mut roots = Vec::new();
    if let Some(current) = meeting_storage_root() {
        roots.push(current);
    }
    if let Some(default) = settings::data_root().map(|root| root.join("meetings")) {
        if !roots
            .iter()
            .any(|root| settings::storage_path_key(root) == settings::storage_path_key(&default))
        {
            roots.push(default);
        }
    }
    if let Some(settings) = SETTINGS.lock().unwrap().as_ref() {
        for path in &settings.meeting_storage_history {
            let candidate = std::path::PathBuf::from(path);
            if candidate.is_dir()
                && !roots.iter().any(|root| {
                    settings::storage_path_key(root) == settings::storage_path_key(&candidate)
                })
            {
                roots.push(candidate);
            }
        }
    }
    roots
}

/// 推送会议事件（seq 会话内单调递增；经 post_to_ui 走 WM_APP 派发，
/// 与 M2 后台转写线程的推送通道同源）
fn meeting_push_event(kind: &str, payload: serde_json::Value) {
    let seq = MEETING_SEQ.fetch_add(1, std::sync::atomic::Ordering::AcqRel) + 1;
    post_to_ui(bridge::outbound_meeting_event(seq, kind, payload));
}

/// 会话动作统一回包：state/seconds 取当前会话快照（前端据此对账本地计时）
fn meeting_reply_action(action: &str, ok: bool, error: Option<&str>) -> String {
    let guard = MEETING.lock().unwrap();
    match guard.as_ref() {
        Some(s) => bridge::outbound_meeting_action_result(
            action,
            s.phase.as_str(),
            s.elapsed_secs(meeting::now_unix()),
            if ok {
                error
            } else {
                error.or(Some("操作失败"))
            },
        ),
        None => bridge::outbound_meeting_action_result(action, "idle", 0, error),
    }
}

fn sync_meeting_index(dir: &std::path::Path, session: &meeting::MeetingSession) {
    if let Some(store) = MEETING_DB.lock().unwrap().as_ref() {
        if let Err(error) = store.sync_session(dir, session) {
            webhost::diag(&format!("meeting db incremental sync failed: {error}"));
        }
    }
}

/// SQLite 是可重建的派生加速层（事实源 = 会话文件）。损坏判定：仅限 SQLite
/// 报「磁盘镜像损坏/非数据库文件」；版本高于当前（user_version 更高）视为
/// 前瞻兼容场景，保留文件不销毁（与 DbStore::open 的迁移保护语义一致）。
fn is_db_corruption_error(error: &str) -> bool {
    error.contains("malformed") || error.contains("not a database")
}

/// 索引损坏自动重建兜底：删库文件（含 WAL/SHM 旁支）→ 重新打开 → 全量重建。
/// 任何一步失败即放弃（返回 None），宿主退回文件扫描，不影响会话数据。
/// `stale` 为仍持旧连接的 store（如有）——先释放再删文件（Windows 句柄占用
/// 会阻止/延迟删除）。
fn reset_meeting_db(
    db_path: &std::path::Path,
    roots: &[std::path::PathBuf],
    stale: Option<db::DbStore>,
) -> Option<db::DbStore> {
    drop(stale);
    webhost::diag(&format!("meeting db reset: removing {}", db_path.display()));
    for path in [
        db_path.to_path_buf(),
        db_path.with_extension("sqlite3-wal"),
        db_path.with_extension("sqlite3-shm"),
    ] {
        let _ = std::fs::remove_file(&path);
    }
    match db::DbStore::open(db_path) {
        Ok(store) => match store.rebuild_from_roots(roots) {
            Ok(_) => Some(store),
            Err(error) => {
                webhost::diag(&format!("meeting db rebuild after reset failed: {error}"));
                None
            }
        },
        Err(error) => {
            webhost::diag(&format!("meeting db reopen after reset failed: {error}"));
            None
        }
    }
}

/// 打开会议索引库并保证可用：FTS 完整性校验失败 → 重建；打开即损坏（malformed/
/// not a database）→ 删库重建；其余打开失败（版本前瞻/占用等）→ 保留现场放弃。
/// 失败返回 None，宿主各路径退回原文件扫描（find_sessions_in_roots），零功能损失。
pub(crate) fn open_meeting_db(
    db_path: &std::path::Path,
    roots: &[std::path::PathBuf],
) -> Option<db::DbStore> {
    match db::DbStore::open(db_path) {
        Ok(store) => {
            if let Err(error) = store.check_fts_integrity() {
                webhost::diag(&format!("meeting db fts integrity failed; rebuilding: {error}"));
                if store.rebuild_from_roots(roots).is_err() {
                    return reset_meeting_db(db_path, roots, Some(store));
                }
                // 内层 rebuild_from_roots 即全量重建，启动语义已满足，无需再重建一次
                return Some(store);
            }
            match store.rebuild_from_roots(roots) {
                Ok(_) => Some(store),
                Err(error) => {
                    webhost::diag(&format!("meeting db rebuild failed: {error}"));
                    None
                }
            }
        }
        Err(error) => {
            if is_db_corruption_error(&error) {
                return reset_meeting_db(db_path, roots, None);
            }
            webhost::diag(&format!("meeting db unavailable, using file scan: {error}"));
            None
        }
    }
}

/// 懒确保索引库可用（检索路径用；启动期已尝试一次，此处兜底打开失败/缺失场景）
fn ensure_meeting_db() -> bool {
    if MEETING_DB.lock().unwrap().is_some() {
        return true;
    }
    let roots = meeting_storage_roots();
    let Some(root) = roots.first() else {
        return false;
    };
    let db_path = root.join("history.sqlite3");
    match open_meeting_db(&db_path, &roots) {
        Some(store) => {
            *MEETING_DB.lock().unwrap() = Some(store);
            true
        }
        None => false,
    }
}

/// 创建草稿：文件为事实源；SQLite 仅作可降级派生索引。草稿不启动任何录音/ASR 管线。
pub(crate) fn flow_meeting_create_draft(
    project: &str,
    title: &str,
    participants: Vec<meeting::Participant>,
) -> String {
    if MEETING
        .lock()
        .unwrap()
        .as_ref()
        .map(|s| s.phase.is_active())
        .unwrap_or(false)
    {
        return bridge::outbound_meeting_create_result(
            None,
            None,
            None,
            Some("已有进行中的会议，请先结束或取消"),
        );
    }
    let Some(root) = meeting_storage_root() else {
        return bridge::outbound_meeting_create_result(None, None, None, Some("存储根不可用"));
    };
    let (y, m, d, hh, mm, ss) = meeting::local_now_parts();
    let base_id = meeting::stamp_str(y, m, d, hh, mm, ss);
    let date = meeting::date_str(y, m, d);
    let (dir, id) = match meeting::allocate_session_dir(&root, project, &date, &base_id) {
        Ok(value) => value,
        Err(error) => {
            return bridge::outbound_meeting_create_result(None, None, None, Some(&error));
        }
    };
    let session = meeting::MeetingSession::create_draft(
        id.clone(),
        meeting::sanitize_component(project),
        title.to_string(),
        participants,
        meeting::now_unix(),
    );
    if let Err(error) = meeting::save_session_atomic(&dir, &session) {
        let _ = std::fs::remove_dir(&dir);
        return bridge::outbound_meeting_create_result(None, None, None, Some(&error));
    }
    sync_meeting_index(&dir, &session);
    MEETING_SEQ.store(0, std::sync::atomic::Ordering::Release);
    *MEETING.lock().unwrap() = Some(session);
    *MEETING_DIR.lock().unwrap() = Some(dir.clone());
    bridge::outbound_meeting_create_result(
        Some(&id),
        Some(dir.to_string_lossy().as_ref()),
        Some("draft"),
        None,
    )
}

fn record_start_failure(error: &str) -> (String, serde_json::Value) {
    (error.to_string(), serde_json::json!({ "error": error }))
}

pub(crate) fn flow_meeting_start_draft(meeting_id: &str) -> String {
    let Some(dir) = MEETING_DIR.lock().unwrap().clone() else {
        return meeting_reply_action("start", false, Some("会话目录缺失"));
    };
    let updated = {
        let guard = MEETING.lock().unwrap();
        match meeting::prepare_start_draft(guard.as_ref(), meeting_id, meeting::now_unix()) {
            Ok(updated) => updated,
            Err(error) => return meeting_reply_action("start", false, Some(&error)),
        }
    };
    // File is authoritative: persist before publishing the in-memory transition.
    if let Err(error) = meeting::save_session_atomic(&dir, &updated) {
        return meeting_reply_action("start", false, Some(&error));
    }
    {
        let mut guard = MEETING.lock().unwrap();
        if guard.as_ref().map(|s| s.id.as_str()) != Some(meeting_id) {
            return meeting_reply_action("start", false, Some("打开的会议已变化"));
        }
        *guard = Some(updated.clone());
    }
    sync_meeting_index(&dir, &updated);
    meeting_push_event(
        "stateChanged",
        serde_json::json!({"state":"recording","meetingId":meeting_id}),
    );
    // 只有 draft -> recording 成功后才允许进入现有采集/ASR 管线。
    let record = flow_meeting_record_on();
    let record_value: serde_json::Value = serde_json::from_str(&record).unwrap_or_default();
    if record_value.get("ok").and_then(serde_json::Value::as_bool) == Some(false) {
        let error = record_value
            .get("error")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("录音启动失败");
        let (reply_error, event_error) = record_start_failure(error);
        webhost::diag(&reply_error);
        meeting_push_event("error", event_error);
        return meeting_reply_action("start", true, Some(&reply_error));
    }
    meeting_reply_action("start", true, None)
}

pub(crate) fn flow_meeting_update_participants(
    meeting_id: &str,
    participants: Vec<meeting::Participant>,
) -> String {
    let Some(dir) = MEETING_DIR.lock().unwrap().clone() else {
        return meeting_reply_action("updateParticipants", false, Some("会话目录缺失"));
    };
    let updated = {
        let guard = MEETING.lock().unwrap();
        let Some(current) = guard.as_ref() else {
            return meeting_reply_action("updateParticipants", false, Some("无打开的会议"));
        };
        if current.id != meeting_id {
            return meeting_reply_action("updateParticipants", false, Some("会议标识不匹配"));
        }
        let mut updated = current.clone();
        updated.participants = participants;
        updated
    };
    if let Err(error) = meeting::save_session_atomic(&dir, &updated) {
        return meeting_reply_action("updateParticipants", false, Some(&error));
    }
    {
        let mut guard = MEETING.lock().unwrap();
        if guard.as_ref().map(|s| s.id.as_str()) != Some(meeting_id) {
            return meeting_reply_action("updateParticipants", false, Some("打开的会议已变化"));
        }
        *guard = Some(updated.clone());
    }
    sync_meeting_index(&dir, &updated);
    meeting_reply_action("updateParticipants", true, None)
}

/// pause/resume/stop/cancel 共用：状态机转移 → meeting.json 落盘 → stateChanged 事件。
/// M1 无转写队列，Stop 后立即 Finish 转 done（M2 起由转写收尾驱动）
pub(crate) fn flow_meeting_ev(ev: meeting::MeetingEv, action: &str) -> String {
    let now = meeting::now_unix();
    let outcome = match MEETING.lock().unwrap().as_mut() {
        Some(s) => meeting::advance(s, ev, now),
        None => return meeting_reply_action(action, false, Some("无进行中的会议")),
    };
    match outcome {
        meeting::MeetingOut::StateChanged(phase) => {
            let dir = MEETING_DIR.lock().unwrap().clone();
            let session = MEETING.lock().unwrap().clone();
            if let (Some(dir), Some(s)) = (dir.as_deref(), session.as_ref()) {
                if let Err(e) = meeting::save_session_atomic(dir, s) {
                    return meeting_reply_action(action, false, Some(&e));
                }
                sync_meeting_index(dir, s);
            }
            meeting_push_event(
                "stateChanged",
                serde_json::json!({ "state": phase.as_str() }),
            );
            // 同步采集线程暂停/恢复（切片时间轴按样本计，暂停期无 PCM 自然停摆）
            let audio = MEETING_AUDIO.lock().unwrap();
            if let Some(h) = audio.as_ref() {
                if action == "pause" {
                    h.pause();
                } else if action == "resume" {
                    h.resume();
                    // Pause 不排空采集缓冲：恢复后丢弃 200ms 暂停前残音，
                    // 防跨暂停语句粘连（管线线程消费置位）
                    MEETING_RESUME_DISCARD_MS.store(200, std::sync::atomic::Ordering::Release);
                }
            }
            drop(audio);
            // 设备丢失后「继续」（P1 修复）：采集句柄已随 DeviceLost 置 None，
            // 此前只把状态机推回 Recording——UI 显示录音中却零数据落盘。
            // 这里直接重启录音管线（recordOn 同链路）；重启失败回退暂停态并明示
            if action == "resume" && MEETING_AUDIO.lock().unwrap().is_none() {
                let _ = flow_meeting_record_on();
                if MEETING_AUDIO.lock().unwrap().is_none() {
                    let now = meeting::now_unix();
                    let reverted = {
                        let mut g = MEETING.lock().unwrap();
                        matches!(
                            g.as_mut()
                                .map(|s| meeting::advance(s, meeting::MeetingEv::Pause, now))
                                .unwrap_or(meeting::MeetingOut::Error("无会话".into())),
                            meeting::MeetingOut::StateChanged(_)
                        )
                    };
                    if reverted {
                        let dir = MEETING_DIR.lock().unwrap().clone();
                        let session = MEETING.lock().unwrap().clone();
                        if let (Some(dir), Some(s)) = (dir, session) {
                            let _ = meeting::save_session_atomic(&dir, &s);
                        }
                        meeting_push_event(
                            "stateChanged",
                            serde_json::json!({ "state": meeting::Phase::Paused.as_str() }),
                        );
                    }
                    meeting_push_event(
                        "error",
                        serde_json::json!({ "error": "麦克风恢复失败：采集设备不可用，会议已回到暂停状态" }),
                    );
                }
            }
            // 结束会议的收尾（设计 §2：停止录音后转写继续后台跑完，不丢段）：
            // 录音在开 → 停采集并关闭切片队列，Finish 由 ASR worker 排空后触发；
            // 纯手工记录（无录音且队列空）→ 立即 Finish（M1 行为）
            if phase == meeting::Phase::Stopping && ev == meeting::MeetingEv::Stop {
                let audio = MEETING_AUDIO.lock().unwrap().is_some();
                if audio || MEETING_ASR_PENDING.load(std::sync::atomic::Ordering::Acquire) > 0 {
                    stop_meeting_audio();
                } else {
                    finish_meeting_now();
                }
            }
            // 取消会议（P0 修复）：与 Stop 同样停采集+关队列，并取消管线令牌——
            // 否则采集线程继续跑（切片被 Cancelled 检查静默丢弃、麦克风常开），
            // 残留句柄还会让下一场会议 recordOn 幂等命中 → 显示录音中却全程空录
            if phase == meeting::Phase::Cancelled && ev == meeting::MeetingEv::Cancel {
                let meeting_id = MEETING.lock().unwrap().as_ref().map(|s| s.id.clone());
                if let Some(id) = meeting_id {
                    let pipelines = take_meeting_pipelines(Some(&id));
                    cancel_pipelines(&pipelines);
                    reap_pipelines_async(None, pipelines);
                }
                stop_meeting_audio();
            }
            meeting_reply_action(action, true, None)
        }
        meeting::MeetingOut::Error(e) => meeting_reply_action(action, false, Some(&e)),
    }
}

/// 正常停止采集；capture pipeline 收到 Ended 后 flush，并显式关闭自己的 ASR 输入。
fn stop_meeting_audio() {
    let handle = MEETING_AUDIO.lock().unwrap().take();
    if let Some(h) = handle {
        h.stop();
    }
}

fn take_meeting_pipelines(target: Option<&str>) -> Vec<MeetingPipeline> {
    let mut selected = Vec::new();
    let mut pipelines = MEETING_PIPELINES.lock().unwrap();
    let mut index = 0;
    while index < pipelines.len() {
        let matches = target
            .map(|id| pipelines[index].meeting_id == id)
            .unwrap_or(index + 1 == pipelines.len());
        if matches {
            selected.push(pipelines.remove(index));
            if target.is_none() {
                break;
            }
        } else {
            index += 1;
        }
    }
    selected
}

fn cancel_pipelines(pipelines: &[MeetingPipeline]) {
    for pipeline in pipelines {
        pipeline.token.cancel();
        pipeline.asr_sender.close();
    }
}

fn join_pipelines(pipelines: Vec<MeetingPipeline>) {
    for mut pipeline in pipelines {
        if let Some(join) = pipeline.pipeline_join.take() {
            let _ = join.join();
        }
        if let Some(join) = pipeline.asr_join.take() {
            let _ = join.join();
        }
    }
}

/// 归档路径不在 UI 消息线程等待 HTTP/重试；取消令牌先封死提交边界，join 交 reaper。
fn reap_pipelines_async(
    capture: Option<meeting_audio::CaptureHandle>,
    pipelines: Vec<MeetingPipeline>,
) {
    if capture.is_none() && pipelines.is_empty() {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("meeting-pipeline-reaper".into())
        .spawn(move || {
            if let Some(handle) = capture {
                handle.stop();
            }
            join_pipelines(pipelines);
        });
}

/// 启动失败时尚无 HTTP job，可同步回收，避免短命管线残留。
fn cancel_latest_pipeline_blocking() {
    let pipelines = take_meeting_pipelines(None);
    cancel_pipelines(&pipelines);
    join_pipelines(pipelines);
}

/// 恢复重转 / 单段重转共用：ASR-only 管线（worker + 队列）入队
fn enqueue_asr_jobs(meeting_id: &str, jobs: Vec<AsrJob>) {
    if jobs.is_empty() {
        return;
    }
    let pending = jobs.len() as u32;
    let id = meeting_id.to_string();
    let generation =
        MEETING_PIPELINE_GENERATION.fetch_add(1, std::sync::atomic::Ordering::AcqRel) + 1;
    let token = MeetingPipelineToken::new(generation);
    let (asr_tx, asr_rx) = std::sync::mpsc::channel::<AsrJob>();
    let asr_sender = PipelineSender::new(asr_tx);
    let asr_join = spawn_asr_worker(asr_rx, token.clone(), id.clone());
    MEETING_PIPELINES.lock().unwrap().push(MeetingPipeline {
        meeting_id: id,
        token,
        asr_sender: asr_sender.clone(),
        pipeline_join: None,
        asr_join: Some(asr_join),
    });
    MEETING_ASR_PENDING.fetch_add(pending, std::sync::atomic::Ordering::AcqRel);
    for job in jobs {
        let _ = asr_sender.send(job);
    }
    close_sender_for_asr_only(&asr_sender);
}

/// 单段重转（会议详情失败段「重试」按钮）：同 seq 重新入队，finalize 按 seq
/// upsert 替换失败段（协议此前无 per-seq 重转命令，失败只能手改文本）
pub(crate) fn flow_meeting_retry_seg(meeting_id: &str, seq: u32) -> String {
    let dir = MEETING_DIR.lock().unwrap().clone();
    let Some(dir) = dir else {
        return meeting_reply_action("retrySeg", false, Some("无打开的会议"));
    };
    let path = dir.join(meeting::chunk_name(seq));
    if !path.is_file() {
        return meeting_reply_action("retrySeg", false, Some("音频切片不存在，无法重转"));
    }
    let (t0, t1, blocked) = {
        let g = MEETING.lock().unwrap();
        let Some(cur) = g.as_ref() else {
            return meeting_reply_action("retrySeg", false, Some("无打开的会议"));
        };
        if cur.id != meeting_id {
            return meeting_reply_action("retrySeg", false, Some("打开的会议已变化"));
        }
        match cur.transcripts.iter().find(|p| p.seq == seq) {
            Some(p) if p.ok => (p.t0, p.t1, true),
            Some(p) => (p.t0, p.t1, false),
            None => (0, 0, false),
        }
    };
    if blocked {
        return meeting_reply_action("retrySeg", false, Some("该段已转写成功"));
    }
    enqueue_asr_jobs(
        meeting_id,
        vec![AsrJob {
            path: path.to_string_lossy().into_owned(),
            seq,
            t0,
            t1,
        }],
    );
    meeting_reply_action("retrySeg", true, None)
}

/// 段级翻译（会议详情「译」按钮）：LLM 短超时（60s）→ 译文落 para.translation
/// → transcript 事件对账 + actionResult 收口按钮 busy。译文随 meeting.json 持久化
pub(crate) fn flow_meeting_translate_seg(meeting_id: &str, seq: u32) -> String {
    use std::sync::atomic::Ordering;
    if MEETING_TRANSLATE_BUSY.swap(true, Ordering::AcqRel) {
        return meeting_reply_action("translateSeg", false, Some("已有译文在生成中，请稍候"));
    }
    let result = (|| -> Result<String, String> {
        let target = meeting_setting_str(&meeting_settings_doc(), "translateLang", "off");
        if target != "zh" && target != "en" {
            return Err("未开启翻译（会议设置 → 纪要生成 → 译文语言）".to_string());
        }
        let dir = MEETING_DIR
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| "无打开的会议".to_string())?;
        let text = {
            let g = MEETING.lock().unwrap();
            let cur = g.as_ref().ok_or_else(|| "无打开的会议".to_string())?;
            if cur.id != meeting_id {
                return Err("打开的会议已变化".to_string());
            }
            let p = cur
                .transcripts
                .iter()
                .find(|p| p.seq == seq)
                .ok_or_else(|| "转写段不存在".to_string())?;
            if !p.ok {
                return Err("该段转写失败，请先重试转写".to_string());
            }
            if p.text.trim().is_empty() {
                return Err("该段无正文可翻译".to_string());
            }
            p.text.clone()
        };
        let cfg = meeting_llm_cfg();
        let prompt = meeting::translate_prompt(&text, &target);
        let translated = http::llm_translate(&cfg, &prompt)?;
        let updated = {
            let g = MEETING.lock().unwrap();
            let cur = g.as_ref().ok_or_else(|| "无打开的会议".to_string())?;
            if cur.id != meeting_id {
                return Err("打开的会议已变化".to_string());
            }
            let mut u = cur.clone();
            let slot = u
                .transcripts
                .iter_mut()
                .find(|p| p.seq == seq)
                .ok_or_else(|| "转写段不存在".to_string())?;
            slot.translation = Some(translated.clone());
            u
        };
        meeting::save_session_atomic(&dir, &updated)?;
        {
            let mut g = MEETING.lock().unwrap();
            if g.as_ref().map(|s| s.id.as_str()) == Some(meeting_id) {
                *g = Some(updated.clone());
            }
        }
        sync_meeting_index(&dir, &updated);
        if let Some(p) = updated.transcripts.iter().find(|p| p.seq == seq) {
            meeting_push_event("transcript", p.to_json());
        }
        Ok(translated)
    })();
    MEETING_TRANSLATE_BUSY.store(false, Ordering::Release);
    meeting_reply_action("translateSeg", result.is_ok(), result.err().as_deref())
}

/// LLM 是否已配置（状态回包 llmConfigured：前端据此置灰翻译按钮并给引导提示）
fn meeting_llm_ready() -> bool {
    let cfg = meeting_llm_cfg();
    !cfg.url.trim().is_empty() && !cfg.model.trim().is_empty()
}

/// Stopping → Finish（无待转写时的直落路径）
fn finish_meeting_now() {
    let now = meeting::now_unix();
    let done = match MEETING.lock().unwrap().as_mut() {
        Some(s) => match meeting::advance(s, meeting::MeetingEv::Finish, now) {
            meeting::MeetingOut::StateChanged(p) => Some(p),
            meeting::MeetingOut::Error(_) => None, // 已 done/cancelled 幂等
        },
        None => None,
    };
    if let Some(p) = done {
        let dir = MEETING_DIR.lock().unwrap().clone();
        let session = MEETING.lock().unwrap().clone();
        if let (Some(dir), Some(s)) = (dir, session) {
            let _ = meeting::save_session_atomic(&dir, &s);
        }
        meeting_push_event("stateChanged", serde_json::json!({ "state": p.as_str() }));
    }
}

fn meeting_recordings(dir: &std::path::Path) -> Vec<String> {
    let mut recordings: Vec<(u32, String)> = std::fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            meeting::parse_chunk_seq(&name).map(|seq| (seq, name))
        })
        .collect();
    recordings.sort_unstable_by_key(|(seq, _)| *seq);
    recordings.into_iter().map(|(_, name)| name).collect()
}

/// meetingStatus：事件丢失兜底轮询的对账源（state/seconds/切片进度/转写段全量——
/// 恢复/重连后前端以本回包为权威同步 transcripts）
/// 本地引擎状态（localEngine）：bundled 按当前引擎 kind 探测；running =
/// whisper 子进程存活（sherpa 按片调 CLI 无常驻进程，恒 false）；kind 回传
/// 供前端区分引擎（缺省 whisper 容旧前端）
fn local_engine_status_json() -> serde_json::Value {
    let cfg = meeting_local_asr_cfg();
    let kind = MEETING_LOCAL_ASR_KIND
        .lock()
        .unwrap()
        .unwrap_or(cfg.engine);
    let running = matches!(kind, LocalAsrKind::Whisper) && whisper_child_alive();
    serde_json::json!({
        "bundled": bundled_asr_present(kind, cfg.sherpa_model),
        "running": running,
        "kind": kind.as_str(),
        "modelType": cfg.sherpa_model.as_str(),
    })
}

/// meetingStatus：事件丢失兜底轮询的对账源（state/seconds/切片进度/转写段全量——
/// 恢复/重连后前端以本回包为权威同步 transcripts）
pub(crate) fn flow_meeting_status() -> String {
    use serde_json::Value;
    let guard = MEETING.lock().unwrap();
    match guard.as_ref() {
        Some(s) => {
            let transcripts: Vec<Value> = s
                .transcripts
                .iter()
                .map(meeting::TranscriptPara::to_json)
                .collect();
            let participants=serde_json::json!(s.participants.iter().map(meeting::Participant::to_json).collect::<Vec<_>>());
            let recordings = MEETING_DIR
                .lock()
                .unwrap()
                .as_ref()
                .map(|dir| meeting_recordings(dir))
                .unwrap_or_default();
            let local_engine = local_engine_status_json();
            bridge::outbound_meeting_status_result(
                s.phase.as_str(),
                s.elapsed_secs(meeting::now_unix()),
                s.chunks_done,
                s.chunks_total,
                s.last_transcript.as_deref(),
                &serde_json::json!(transcripts),
                &participants,
                s.created_at,
                &serde_json::json!(recordings),
                &local_engine,
                meeting_llm_ready(),
            )
        }
        None => {
            let local_engine = local_engine_status_json();
            bridge::outbound_meeting_status_result(
                "idle",
                0,
                0,
                0,
                None,
                &serde_json::json!([]),
                &serde_json::json!([]),
                0,
                &serde_json::json!([]),
                &local_engine,
                meeting_llm_ready(),
            )
        }
    }
}

/// meetingNotes：手工记录镜像落盘（notes.md 原子写；前端 2s 节流）。
/// 结束后仍受理（工作台保留期可继续编辑），仅要求会话目录存在
pub(crate) fn flow_meeting_notes(text: &str) -> String {
    let dir = MEETING_DIR.lock().unwrap().clone();
    match dir {
        Some(dir) => match meeting::save_notes(&dir, text) {
            Ok(()) => meeting_reply_action("notes", true, None),
            Err(e) => meeting_reply_action("notes", false, Some(&e)),
        },
        None => meeting_reply_action("notes", false, Some("无进行中的会议")),
    }
}

/// ASR 转写路由（每切片重读设计：在线失败回退后下一片立即走本地）。
/// Cloud/LocalWhisper 经 HTTP（openai-audio 模板 / whisper-cpp 模板 /inference）；
/// LocalSherpa 按片 spawn sherpa-onnx-offline.exe 解析 stdout（无 C++ HTTP
/// server 可用，设计规格 §2/§4）
#[derive(Clone)]
enum AsrRoute {
    Cloud(http::AsrConfig),
    LocalWhisper { port: u16 },
    LocalSherpa {
        exe: std::path::PathBuf,
        paths: crate::meeting_asr_local::SherpaModelPaths,
        hotwords: String,
        itn: bool,
    },
}

/// 识别语言 → whisper spawn -l 实参（"zh"/"en" 钉死；其余 = auto）
fn whisper_lang_arg() -> String {
    let lang = meeting_setting_str(&meeting_settings_doc(), "asrLang", "auto");
    match lang.as_str() {
        "zh" | "en" => lang,
        _ => "auto".to_string(),
    }
}

/// whisper 子进程存活检查：死亡则回收句柄（此前死亡句柄被幂等判定复用，
/// 后续切片 3 连败全落占位段），返回是否存活
fn whisper_child_alive() -> bool {
    let mut guard = MEETING_LOCAL_ASR.lock().unwrap();
    if let Some(child) = guard.as_mut() {
        if matches!(child.try_wait(), Ok(None)) {
            return true;
        }
    }
    if guard.is_some() {
        if let Some(mut c) = guard.take() {
            let _ = c.wait();
        }
        webhost::diag("meeting: local whisper child exited (reaped)");
    }
    false
}

/// whisper.cpp 本地子进程固定请求配置（127.0.0.1 + /inference 模板）
fn whisper_local_asr_config(port: u16) -> http::AsrConfig {
    http::AsrConfig {
        url: format!("http://127.0.0.1:{port}"),
        key: String::new(),
        format: "whisper-cpp".to_string(),
        model: String::new(),
        // whisper-cpp 模板不带 per-request 语言：钉死语种经 spawn -l 生效
        language: String::new(),
    }
}

/// 解析当前可用的本地引擎路由（读设置 + 候选目录探测；本地引擎激活中优先
/// 用激活 kind，避免会话中改设置导致中途换引擎）
fn resolve_local_asr_route() -> Option<AsrRoute> {
    let cfg = meeting_local_asr_cfg();
    let kind = MEETING_LOCAL_ASR_KIND
        .lock()
        .unwrap()
        .unwrap_or(cfg.engine);
    let base_dirs = local_asr_base_dirs(settings::exe_dir().as_deref());
    let engine = resolve_local_asr(
        cfg.enabled,
        kind,
        cfg.sherpa_model,
        &cfg.exe,
        &cfg.model,
        &base_dirs,
        cfg.port,
    )?;
    Some(match engine.kind {
        LocalAsrKind::Whisper => AsrRoute::LocalWhisper { port: engine.port },
        LocalAsrKind::Sherpa => AsrRoute::LocalSherpa {
            exe: engine.exe.clone(),
            paths: meeting_asr_route_paths(&engine),
            hotwords: cfg.hotwords,
            itn: cfg.itn,
        },
    })
}

/// LocalAsrEngine → sherpa 模型旗标路径组（按档位摆放字段）
fn meeting_asr_route_paths(
    e: &LocalAsrEngine,
) -> crate::meeting_asr_local::SherpaModelPaths {
    use crate::meeting_asr_local::{SherpaModelKind, SherpaModelPaths};
    let kind = e.sherpa_model.unwrap_or(SherpaModelKind::SenseVoice);
    match kind {
        SherpaModelKind::SenseVoice | SherpaModelKind::FireRedCtc => SherpaModelPaths {
            kind,
            model: e.model.to_string_lossy().into_owned(),
            tokens: e
                .tokens
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            ..Default::default()
        },
        SherpaModelKind::Qwen3Asr => SherpaModelPaths {
            kind,
            model: String::new(),
            tokens: e
                .tokens
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            encoder: e.model.to_string_lossy().into_owned(),
            decoder: e
                .decoder
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            conv_frontend: e
                .conv_frontend
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
        },
    }
}

/// editor.meeting 子树 → ASR 路由（密钥仅进请求，不进日志）。
/// 本地引擎激活（kind 置位/在线失败回退位）优先；在线未配置且本地可用也走
/// 本地（首次开启且未配云端的场景）
fn meeting_asr_route() -> AsrRoute {
    // 会话内钉死路由优先：激活后设置变更（engine/modelType/hotwords/itn）不影响
    // 本会话后续切片，换引擎自下次 modeOn 生效
    if let Some(pinned) = MEETING_ACTIVE_ROUTE.lock().unwrap().as_ref() {
        return pinned.clone();
    }
    let local_active = MEETING_LOCAL_ASR_KIND.lock().unwrap().is_some()
        || MEETING_ASR_FALLBACK.load(std::sync::atomic::Ordering::Acquire);
    if local_active {
        if let Some(route) = resolve_local_asr_route() {
            return route;
        }
    }
    let m = meeting_settings_doc();
    let cloud = http::AsrConfig {
        url: meeting_setting_str(&m, "asrUrl", ""),
        key: meeting_setting_str(&m, "asrKey", ""),
        format: {
            let f = meeting_setting_str(&m, "asrFormat", "openai-audio");
            if f.is_empty() { "openai-audio".to_string() } else { f }
        },
        model: meeting_setting_str(&m, "asrModel", ""),
        language: meeting_setting_str(&m, "asrLang", "auto"),
    };
    if cloud.url.trim().is_empty() {
        if let Some(route) = resolve_local_asr_route() {
            return route;
        }
    }
    AsrRoute::Cloud(cloud)
}

/// meetingRecordOn：启动 WASAPI 采集 + 切片管线 + ASR worker（已在录 → 幂等 ok）
pub(crate) fn flow_meeting_record_on() -> String {
    let phase = MEETING
        .lock()
        .unwrap()
        .as_ref()
        .map(|s| s.phase)
        .unwrap_or(meeting::Phase::Idle);
    if !meeting::can_start_recording_pipeline(phase) {
        return meeting_reply_action("recordOn", false, Some("仅进行中的会议可开录音"));
    }
    if MEETING_AUDIO.lock().unwrap().is_some() {
        return meeting_reply_action("recordOn", true, None); // 幂等
    }
    if MEETING_DIR.lock().unwrap().is_none() {
        return meeting_reply_action("recordOn", false, Some("会话目录缺失"));
    };
    let meeting_id = MEETING.lock().unwrap().as_ref().unwrap().id.clone();
    // 开麦时的会议计时秒（恢复续录的新切片时间轴锚点）
    let t0_anchor = MEETING
        .lock()
        .unwrap()
        .as_ref()
        .map(|s| s.elapsed_secs(meeting::now_unix()))
        .unwrap_or(0);
    let generation =
        MEETING_PIPELINE_GENERATION.fetch_add(1, std::sync::atomic::Ordering::AcqRel) + 1;
    let token = MeetingPipelineToken::new(generation);
    // ASR 切片队列 + worker（转写与录音解耦：停止录音后排空队列才 Finish）
    let (asr_tx, asr_rx) = std::sync::mpsc::channel::<AsrJob>();
    let asr_sender = PipelineSender::new(asr_tx);
    let asr_join = spawn_asr_worker(asr_rx, token.clone(), meeting_id.clone());
    // 采集事件管线（PCM → 切片 → 落盘 → 入队）
    let (ev_tx, ev_rx) = std::sync::mpsc::channel::<meeting_audio::CaptureEvent>();
    let pipeline_join = spawn_capture_pipeline(
        ev_rx,
        asr_sender.clone(),
        token.clone(),
        meeting_id.clone(),
        t0_anchor,
    );
    MEETING_PIPELINES.lock().unwrap().push(MeetingPipeline {
        meeting_id,
        token,
        asr_sender,
        pipeline_join: Some(pipeline_join),
        asr_join: Some(asr_join),
    });
    match meeting_audio::start_capture(ev_tx) {
        Ok(handle) => {
            *MEETING_AUDIO.lock().unwrap() = Some(handle);
            meeting_reply_action("recordOn", true, None)
        }
        Err(e) => {
            // 采集线程都没起来：取消并等待刚建的空管线退出。
            cancel_latest_pipeline_blocking();
            meeting_reply_action("recordOn", false, Some(&e))
        }
    }
}

/// meetingRecordOff：停采集（收尾短切片入队），队列由 worker 排空；未在录幂等 ok
pub(crate) fn flow_meeting_record_off() -> String {
    let handle = MEETING_AUDIO.lock().unwrap().take();
    if handle.is_none() {
        return meeting_reply_action("recordOff", true, None); // 幂等
    }
    handle.unwrap().stop();
    meeting_reply_action("recordOff", true, None)
}

/// meetingUpdateTranscript（M3 确认整理，设计 §1 Otter 对标）：按 seq 改说话人/文本
/// （失败占位段修正后 ok 置 true 摘除失败标记）→ meeting.json 落盘 → 回 actionResult
pub(crate) fn flow_meeting_update_transcript(seq: u32, speaker: &str, text: &str) -> String {
    let dir = MEETING_DIR.lock().unwrap().clone();
    let result = match dir {
        Some(d) => {
            let updated = {
                let guard = MEETING.lock().unwrap();
                let Some(current) = guard.as_ref() else {
                    return meeting_reply_action("updateTranscript", false, Some("无进行中的会议"));
                };
                let mut updated = current.clone();
                if !meeting::update_transcript(&mut updated, seq, speaker, text) {
                    return meeting_reply_action("updateTranscript", false, Some("转写段不存在"));
                }
                updated
            };
            if let Err(error) = meeting::save_session_atomic(&d, &updated) {
                Err(error)
            } else {
                {
                    let mut guard = MEETING.lock().unwrap();
                    if guard.as_ref().map(|s| s.id.as_str()) != Some(updated.id.as_str()) {
                        return meeting_reply_action(
                            "updateTranscript",
                            false,
                            Some("打开的会议已变化"),
                        );
                    }
                    *guard = Some(updated.clone());
                }
                sync_meeting_index(&d, &updated);
                if let Some(p) = updated.transcripts.iter().find(|p| p.seq == seq) {
                    meeting_push_event("transcript", p.to_json());
                }
                Ok(())
            }
        }
        None => Err("无进行中的会议".to_string()),
    };
    meeting_reply_action("updateTranscript", result.is_ok(), result.err().as_deref())
}

/// editor.meeting 子树 → LLM 配置（llmUrl/llmKey/llmModel；密钥仅进请求，不进日志）
fn meeting_llm_cfg() -> http::LlmConfig {
    let m = meeting_settings_doc();
    http::LlmConfig {
        url: meeting_setting_str(&m, "llmUrl", ""),
        key: meeting_setting_str(&m, "llmKey", ""),
        model: meeting_setting_str(&m, "llmModel", ""),
    }
}

static MEETING_SUMMARY_BUSY: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub(crate) fn flow_meeting_summarize(
    notes: &str,
    title: Option<String>,
    participants: Option<Vec<String>>,
) -> String {
    use std::sync::atomic::Ordering;
    if MEETING_SUMMARY_BUSY.swap(true, Ordering::AcqRel) {
        return meeting_reply_action("summarize", false, Some("纪要正在生成，请等待完成"));
    }
    let dir = MEETING_DIR.lock().unwrap().clone();
    let prepared = (|| {
        let dir = dir.ok_or("无进行中的会议")?;
        let mut guard = MEETING.lock().unwrap();
        let current = guard.as_mut().ok_or("无进行中的会议")?;
        let mut snapshot = current.clone();
        if let Some(title) = title {
            snapshot.title = title;
        }
        if let Some(participants) = participants {
            snapshot.participants = participants.into_iter().map(meeting::participant).collect();
        }
        meeting::save_notes(&dir, notes)?;
        meeting::save_session_atomic(&dir, &snapshot)?;
        *current = snapshot.clone();
        Ok::<_, String>((dir, snapshot))
    })();
    let (dir, session) = match prepared {
        Ok(pair) => pair,
        Err(e) => {
            MEETING_SUMMARY_BUSY.store(false, Ordering::Release);
            return meeting_reply_action("summarize", false, Some(&e));
        }
    };
    let normalize = meeting_settings_doc()
        .get("minutesNormalize")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(true);
    let prompt = meeting::minutes_prompt_with(&session, notes, normalize);
    let notes = notes.to_string();
    let cfg = meeting_llm_cfg();
    let spawned = std::thread::Builder::new()
        .name("meeting-llm".into())
        .spawn(move || {
            let result = http::llm_summarize(&cfg, &prompt).and_then(|body| {
                let markdown = meeting::complete_minutes(&session, &notes, &body);
                meeting::save_minutes(&dir, &markdown)?;
                Ok(markdown)
            });
            let path = dir.join("minutes.md").to_string_lossy().into_owned();
            let reply = match result {
                Ok(markdown) => bridge::outbound_meeting_summary_result(
                    &session.id,
                    Some(&markdown),
                    Some(&path),
                    None,
                ),
                Err(e) => {
                    bridge::outbound_meeting_summary_result(&session.id, None, None, Some(&e))
                }
            };
            post_to_ui(reply);
            MEETING_SUMMARY_BUSY.store(false, Ordering::Release);
        });
    if let Err(e) = spawned {
        MEETING_SUMMARY_BUSY.store(false, Ordering::Release);
        return meeting_reply_action("summarize", false, Some(&format!("无法启动纪要任务: {e}")));
    }
    meeting_reply_action("summarize", true, None)
}

/// 会议存储根迁移统一入口（存储迁移/便携切换共用）：先置空 MEETING_DB 释放
/// 源根 history.sqlite3 打开连接——Windows 下未关闭句柄会阻止源目录重命名/删除——
/// 再执行迁移。迁移后 MEETING_DB 保持 None，由调用方决定重开时机。
pub(crate) fn migrate_meeting_roots_releasing_db(
    sources: &[std::path::PathBuf],
    target: &std::path::Path,
) -> meeting::MigrationReport {
    *MEETING_DB.lock().unwrap() = None;
    meeting::migrate_meeting_roots(sources, target)
}

pub(crate) fn flow_meeting_storage_migrate() -> String {
    let Some(target) = meeting_storage_root() else {
        return bridge::outbound_meeting_storage_migrate_result(&meeting::MigrationReport {
            sources: vec![meeting::MigrationSourceResult {
                source: std::path::PathBuf::new(),
                copied: false,
                verified: false,
                deleted: false,
                error: Some("存储根不可用".into()),
            }],
        });
    };
    let default = settings::data_root().map(|root| root.join("meetings"));
    let sources = {
        let guard = SETTINGS.lock().unwrap();
        let mut paths: Vec<std::path::PathBuf> = guard
            .as_ref()
            .map(|s| {
                s.meeting_storage_history
                    .iter()
                    .map(std::path::PathBuf::from)
                    .collect()
            })
            .unwrap_or_default();
        if let Some(path) = default {
            paths.insert(0, path);
        }
        paths
            .into_iter()
            .filter(|path| {
                settings::storage_path_key(path) != settings::storage_path_key(&target)
            })
            .collect::<Vec<_>>()
    };
    let report = migrate_meeting_roots_releasing_db(&sources, &target);
    let mut rebuild_error = None;
    match db::DbStore::open(&target.join("history.sqlite3")) {
        Ok(store) => match store.rebuild_from_roots(&meeting_storage_roots()) {
            Ok(_) => *MEETING_DB.lock().unwrap() = Some(store),
            Err(error) => rebuild_error = Some(format!("SQLite 索引重建失败: {error}")),
        },
        Err(error) => rebuild_error = Some(format!("SQLite 索引打开失败: {error}")),
    }
    let mut report = report;
    if let Some(error) = rebuild_error {
        webhost::diag(&error);
        report.sources.push(meeting::MigrationSourceResult {
            source: target.clone(),
            copied: false,
            verified: false,
            deleted: false,
            error: Some(error),
        });
    }
    if let Some(settings) = SETTINGS.lock().unwrap().as_mut() {
        let failed: Vec<String> = report
            .sources
            .iter()
            .filter(|item| item.error.is_some() || !item.deleted)
            .filter(|item| item.source != target)
            .map(|item| item.source.to_string_lossy().into_owned())
            .collect();
        settings.meeting_storage_history.clear();
        settings::record_meeting_storage_paths(settings, failed.iter().map(String::as_str));
        settings::save(settings);
    }
    bridge::outbound_meeting_storage_migrate_result(&report)
}

/// meetingSearch（Task 7）：lexical → 宿主 FTS 全文检索；semantic → 能力未启用
/// 显式降级（不伪造向量结果）；hybrid → 按 lexical 执行并标 degraded（语义部分未启用）。
/// 回包统一形状 meetingSearchResult；索引库缺失/损坏时先尝试自动重建，仍失败则
/// degraded=true 交由前端既有本地扫描路径承接（400ms 回退与宿主回包由前端对账）。
pub(crate) fn flow_meeting_search(
    query: &str,
    mode: bridge::MeetingSearchMode,
    project: Option<String>,
    limit: Option<u32>,
) -> String {
    if mode == bridge::MeetingSearchMode::Semantic {
        return bridge::outbound_meeting_search_result(
            query,
            mode,
            &serde_json::json!([]),
            true,
            Some("CapabilityUnavailable: 语义检索未启用（无向量索引）"),
        );
    }
    let limit = limit.unwrap_or(50).clamp(1, 200) as usize;
    let filters = db::SearchFilters {
        project,
        created_from: None,
        created_to: None,
    };
    let degraded_note = if mode == bridge::MeetingSearchMode::Hybrid {
        Some("hybrid 语义部分未启用，已按 lexical 执行")
    } else {
        None
    };
    let search = || -> Result<Vec<db::SearchItem>, String> {
        MEETING_DB
            .lock()
            .unwrap()
            .as_ref()
            .ok_or_else(|| "会议索引库不可用".to_string())?
            .search_lexical(query, &filters, limit)
    };
    let items = match search() {
        Ok(items) => items,
        Err(first) => {
            // 检索失败 → 索引可能损坏：自动重建后重试一次；仍失败则显式降级
            webhost::diag(&format!("meeting search failed, rebuilding index: {first}"));
            if !ensure_meeting_db() {
                return bridge::outbound_meeting_search_result(
                    query,
                    mode,
                    &serde_json::json!([]),
                    true,
                    Some("会议索引库不可用，已降级本地检索"),
                );
            }
            let roots = meeting_storage_roots();
            if let Some(store) = MEETING_DB.lock().unwrap().as_ref() {
                if let Err(error) = store.rebuild_from_roots(&roots) {
                    webhost::diag(&format!("meeting db search-path rebuild failed: {error}"));
                }
            }
            match search() {
                Ok(items) => items,
                Err(error) => {
                    webhost::diag(&format!("meeting search failed after rebuild: {error}"));
                    return bridge::outbound_meeting_search_result(
                        query,
                        mode,
                        &serde_json::json!([]),
                        true,
                        Some("会议索引检索失败，已降级本地检索"),
                    );
                }
            }
        }
    };
    let items_json: Vec<serde_json::Value> = items
        .iter()
        .map(|item| {
            serde_json::json!({
                "meetingId": item.meeting_id, "project": item.project,
                "title": item.title, "kind": item.kind, "snippet": item.snippet,
                "createdAt": item.created_at, "t0": item.t0, "t1": item.t1,
                "dir": item.dir,
            })
        })
        .collect();
    bridge::outbound_meeting_search_result(
        query,
        mode,
        &serde_json::json!(items_json),
        degraded_note.is_some(),
        degraded_note,
    )
}

/// 会议历史列表（M4 后迭代）：全阶段会话按最新优先（含 done/cancelled 供查看/回放）。
/// **不做 FTS 全量重建**——索引是检索加速层（启动重建+增量 sync 维护），列表回包
/// 只依赖文件扫描；曾在此对 MEETING_DB 做 DROP/重建虚表（AppHang 根因：后台 list
/// 线程长持 DB 写锁，UI 线程 createDraft 的 sync_meeting_index 同步等锁成环）
pub(crate) fn flow_meeting_list() -> String {
    use serde_json::Value;
    let roots = meeting_storage_roots();
    let found = match meeting::find_sessions_in_roots(&roots, false) {
        Ok(found) => found,
        Err(error) => {
            webhost::diag(&format!("meeting multi-root list conflict: {error}"));
            Vec::new()
        }
    };
    // 增量对账索引（短写锁，逐会话 upsert；损坏由检索路径自愈重建）
    if let Some(store) = MEETING_DB.lock().unwrap().as_ref() {
        for (dir, s) in &found {
            if let Err(error) = store.sync_session(dir, s) {
                webhost::diag(&format!("meeting db incremental sync failed: {error}"));
            }
        }
    }
    let sessions: Vec<Value> = found.iter()
        .map(|(dir, s)| {
            serde_json::json!({
                "id": s.id, "phase": s.phase.as_str(), "title": s.title,
                "project": s.project, "startedUnix": s.started_unix,
                "endedUnix": s.ended_unix,
                "chunksDone": s.chunks_done, "chunksTotal": s.chunks_total,
                "participants": s.participants.iter().map(meeting::Participant::to_json).collect::<Vec<_>>(),
                "recordings": meeting_recordings(dir),
                "hasMinutes": dir.join("minutes.md").is_file(),
                "dir": dir.to_string_lossy(),
                "draft": s.phase == meeting::Phase::Draft, "createdAt": s.created_at,
            })
        })
        .collect();
    bridge::outbound_meeting_list_result(&serde_json::json!(sessions))
}

/// meetingOpen（历史进入/恢复）：载入会话 + 转写/笔记/纪要快照一次下发。
/// 已有活跃会话时拒绝（防列表误入第二会话挂起管线）；done/cancelled 可随时重进
pub(crate) fn flow_meeting_open(id: &str) -> String {
    use serde_json::Value;
    if MEETING
        .lock()
        .unwrap()
        .as_ref()
        .map(|s| s.phase.is_active())
        .unwrap_or(false)
    {
        return bridge::outbound_meeting_open_result(
            "",
            "",
            "",
            0,
            "",
            None,
            &serde_json::json!([]),
            &serde_json::json!([]),
            0,
            &serde_json::json!([]),
            Some("已有进行中的会议，请先结束或退出"),
        );
    }
    let roots = meeting_storage_roots();
    if roots.is_empty() {
        return bridge::outbound_meeting_open_result(
            "",
            "",
            "",
            0,
            "",
            None,
            &serde_json::json!([]),
            &serde_json::json!([]),
            0,
            &serde_json::json!([]),
            Some("存储根不可用"),
        );
    };
    let found = match meeting::find_session_by_id_in_roots(&roots, id) {
        Ok(found) => found,
        Err(error) => {
            return bridge::outbound_meeting_open_result(
                "",
                "",
                "",
                0,
                "",
                None,
                &serde_json::json!([]),
                &serde_json::json!([]),
                0,
                &serde_json::json!([]),
                Some(&error),
            );
        }
    };
    let Some((dir, mut s)) = found else {
        return bridge::outbound_meeting_open_result(
            "",
            "",
            "",
            0,
            "",
            None,
            &serde_json::json!([]),
            &serde_json::json!([]),
            0,
            &serde_json::json!([]),
            Some("会话不存在"),
        );
    };
    let seconds = s.elapsed_secs(s.ended_unix.unwrap_or_else(meeting::now_unix));
    let transcripts: Vec<Value> = s
        .transcripts
        .iter()
        .map(meeting::TranscriptPara::to_json)
        .collect();
    let notes = std::fs::read_to_string(dir.join("notes.md")).unwrap_or_default();
    let minutes = std::fs::read_to_string(dir.join("minutes.md")).ok();
    let recordings = meeting_recordings(&dir);
    // 未完结会话：未完成切片（chunk-NNN.wav 无对应 transcript 段）按 WAV 时长
    // 累计秒级时间窗重转入队；已结束会话不重转（历史查看语义）
    let mut jobs: Vec<AsrJob> = Vec::new();
    if s.phase.is_active() {
        // 时间轴锚定（P1 修复）：从既有段落的最晚 t1 起算，而非 0——先录后开麦
        // 的会话恢复重转后段标签整体前移、与崩溃前段落重叠（续录 anchor 修复
        // 不覆盖恢复重转路径）
        let mut t0: i64 = s.transcripts.iter().map(|p| p.t1).max().unwrap_or(0);
        let mut max_seq: u32 = 0;
        if let Ok(entries) = std::fs::read_dir(&dir) {
            let mut wavs: Vec<(u32, std::path::PathBuf)> = entries
                .flatten()
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    meeting::parse_chunk_seq(&name).map(|seq| (seq, e.path()))
                })
                .collect();
            wavs.sort_unstable_by_key(|(seq, _)| *seq);
            for (seq, path) in wavs {
                max_seq = max_seq.max(seq);
                // 失败占位段（ok=false）同样重转（此前 any(seq==) 把失败段当
                // 已完成，恢复后永不重试）
                let done = !meeting::transcript_needs_retranscribe(&s, seq);
                let dur = std::fs::read(&path)
                    .ok()
                    .and_then(|bytes| meeting::wav_duration_ms(&bytes))
                    .unwrap_or(0);
                let dur_secs = dur / 1000; // wav_duration_ms 为毫秒；时间窗用秒
                if !done {
                    jobs.push(AsrJob {
                        path: path.to_string_lossy().into_owned(),
                        seq,
                        t0,
                        t1: t0 + dur_secs,
                    });
                }
                t0 += dur_secs;
            }
        }
        s.chunk_seq = max_seq;
    }
    let _ = meeting::save_session_atomic(&dir, &s);
    *MEETING.lock().unwrap() = Some(s);
    *MEETING_DIR.lock().unwrap() = Some(dir.clone());
    if !jobs.is_empty() {
        let meeting_id = MEETING.lock().unwrap().as_ref().unwrap().id.clone();
        enqueue_asr_jobs(&meeting_id, jobs);
    }
    meeting_push_event(
        "stateChanged",
        serde_json::json!({ "state": MEETING.lock().unwrap().as_ref().map(|s| s.phase.as_str()).unwrap_or("idle") }),
    );
    // 单次取锁快照再序列化：std Mutex 不可重入，若在同一实参列表里多次
    // MEETING.lock()，首个 guard 会存活到整条语句结束 → 第二次 lock 自锁死
    // （P0：meetingOpen 永不回包、工作台打不开，且 MEETING 被长期占用拖垮后续操作）
    let (phase, participants, created_at) = {
        let guard = MEETING.lock().unwrap();
        match guard.as_ref() {
            Some(s) => (
                s.phase.as_str().to_string(),
                s.participants
                    .iter()
                    .map(meeting::Participant::to_json)
                    .collect::<Vec<_>>(),
                s.created_at,
            ),
            None => ("idle".to_string(), Vec::new(), 0),
        }
    };
    bridge::outbound_meeting_open_result(
        id,
        &dir.to_string_lossy(),
        &phase,
        seconds,
        &notes,
        minutes.as_deref(),
        &serde_json::json!(transcripts),
        &serde_json::json!(participants),
        created_at,
        &serde_json::json!(recordings),
        None,
    )
}

/// meetingRename（用户需求：主题 → 会话文件夹名）：消毒 + 同层冲突去重，
/// 活跃会话亦可改名（切片/落盘均经 MEETING_DIR 动态取目录，无悬垂句柄窗口）；
/// 无会话拒绝。改名后 meeting.json 随目录迁移，事件通知前端对账路径
pub(crate) fn flow_meeting_rename(title: &str) -> String {
    let dir = MEETING_DIR.lock().unwrap().clone();
    let Some(dir) = dir else {
        return meeting_reply_action("rename", false, Some("无打开的会议"));
    };
    let parent = match dir.parent() {
        Some(p) => p.to_path_buf(),
        None => return meeting_reply_action("rename", false, Some("会话目录异常")),
    };
    let current = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let Some(target) = meeting::rename_target(&current, title, &|n: &str| parent.join(n).exists())
    else {
        return meeting_reply_action("rename", true, None); // 空标题/同名：无需改名，幂等 ok
    };
    match std::fs::rename(&dir, parent.join(&target)) {
        Ok(()) => {
            let new_dir = parent.join(&target);
            *MEETING_DIR.lock().unwrap() = Some(new_dir.clone());
            let persist_error = {
                let guard = MEETING.lock().unwrap();
                guard.as_ref().and_then(|s| {
                    let result = meeting::save_session_atomic(&new_dir, s).err();
                    if result.is_none() {
                        if let Some(store) = MEETING_DB.lock().unwrap().as_ref() {
                            if let Err(error) = store.update_session_path(&s.id, &new_dir) {
                                webhost::diag(&format!("meeting db rename sync failed: {error}"));
                            }
                        }
                    }
                    result
                })
            };
            match persist_error {
                Some(error) => meeting_reply_action("rename", false, Some(&error)),
                None => meeting_reply_action("rename", true, None),
            }
        }
        Err(e) => meeting_reply_action("rename", false, Some(&format!("重命名失败: {e}"))),
    }
}

/// editor.meeting.local 子树（本地 ASR：whisper.cpp server 子进程方案——零新增
/// crate、低配 CPU 可跑 tiny/base 量化模型；仅会议模式期间驻留）。
/// enabled 缺省 true（内置引擎随安装包分发后开箱即用；显式 false = 用户关闭走云端）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LocalAsrKind {
    Whisper,
    Sherpa,
}

impl LocalAsrKind {
    /// 设置值 → 引擎类型（缺省/非法 = whisper，兼容旧配置零感知）
    fn from_setting(value: &str) -> Self {
        match value {
            "sherpa" => LocalAsrKind::Sherpa,
            _ => LocalAsrKind::Whisper,
        }
    }

    fn as_str(&self) -> &'static str {
        match self {
            LocalAsrKind::Whisper => "whisper",
            LocalAsrKind::Sherpa => "sherpa",
        }
    }
}

struct MeetingLocalAsrCfg {
    enabled: bool,
    engine: LocalAsrKind,
    /// sherpa 识别模型档位（仅 engine=sherpa 时生效）
    sherpa_model: crate::meeting_asr_local::SherpaModelKind,
    /// qwen3-asr 热词（逗号分隔；空 = 不启用）
    hotwords: String,
    /// SenseVoice 数字规范 ITN 开关（local.itn，缺省开）
    itn: bool,
    exe: String,
    model: String,
    port: u16,
}

fn meeting_local_asr_cfg() -> MeetingLocalAsrCfg {
    let m = meeting_settings_doc();
    let local = m.get("local").cloned().unwrap_or(serde_json::json!({}));
    let enabled = local
        .get("enabled")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(true);
    let engine = local
        .get("engine")
        .and_then(serde_json::Value::as_str)
        .map(LocalAsrKind::from_setting)
        .unwrap_or(LocalAsrKind::Whisper);
    let sherpa_model = local
        .get("modelType")
        .and_then(serde_json::Value::as_str)
        .map(crate::meeting_asr_local::SherpaModelKind::from_setting)
        .unwrap_or(crate::meeting_asr_local::SherpaModelKind::SenseVoice);
    let hotwords = local
        .get("hotwords")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_string();
    let exe = local
        .get("exe")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_string();
    let model = local
        .get("model")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_string();
    // 0 = 缺省端口（此前 legacy 路径 .min(65535) 放行 0：spawn 绑随机端口而请求
    // 打 127.0.0.1:0 全败；白名单路径反而正确——两路统一钳位）
    let port = local
        .get("port")
        .and_then(serde_json::Value::as_u64)
        .filter(|p| (1..=65535).contains(p))
        .unwrap_or(18930) as u16;
    let itn = local
        .get("itn")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(true);
    MeetingLocalAsrCfg {
        enabled,
        engine,
        sherpa_model,
        hotwords,
        itn,
        exe,
        model,
        port,
    }
}

/// 参会人档案 → JSON 数组（前端 MeetingProfilePayload 镜像）；库不可用 = 空数组
fn meeting_profiles_json() -> serde_json::Value {
    serde_json::Value::Array(
        MEETING_CONFIG_DB
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|store| store.profiles_list().ok())
            .unwrap_or_default()
            .into_iter()
            .map(|p| meeting::Participant::from(p).to_json())
            .collect(),
    )
}

pub(crate) fn flow_meeting_settings_get() -> String {
    bridge::outbound_meeting_settings_result(&meeting_settings_doc())
}

/// meetingSettingsSet：白名单清洗 + 浅合并 → 缓存 + 配置库 → 广播全量 → 受理回包。
/// 广播先于回包入 post_to_ui 队列（前端以广播为准更新 store）
pub(crate) fn flow_meeting_settings_set(patch: &serde_json::Value) -> String {
    let next = merge_meeting_settings(&meeting_settings_doc(), patch);
    let persisted = persist_meeting_settings(next.clone());
    // 识别语言变更即时生效：whisper 常驻进程热重启（新 -l 随新进程生效）
    if patch.get("asrLang").is_some() || patch.get("local").is_some() {
        restart_whisper_if_running();
    }
    post_to_ui(bridge::outbound_meeting_settings_result(&next));
    if persisted {
        meeting_reply_action("settingsSet", true, None)
    } else {
        meeting_reply_action("settingsSet", false, Some("设置已生效但落库失败（重启后可能丢失）"))
    }
}

pub(crate) fn flow_meeting_profiles_get() -> String {
    bridge::outbound_meeting_profiles_result(&meeting_profiles_json())
}

/// 参会人档案 upsert（按名唯一）；成功后广播全量（列表页/编辑处实时对账）
pub(crate) fn flow_meeting_profile_save(name: &str, organization: &str, title: &str, contact: &str) -> String {
    let Some((name, organization, title, contact)) =
        sanitize_profile_fields(name, organization, title, contact)
    else {
        return meeting_reply_action("profileSave", false, Some("姓名不能为空"));
    };
    if !ensure_meeting_config_db() {
        return meeting_reply_action("profileSave", false, Some("参会人档案库不可用"));
    }
    let saved = MEETING_CONFIG_DB
        .lock()
        .unwrap()
        .as_ref()
        .map(|store| store.profile_upsert(&name, &organization, &title, &contact).is_ok())
        .unwrap_or(false);
    if !saved {
        return meeting_reply_action("profileSave", false, Some("参会人档案写入失败"));
    }
    post_to_ui(bridge::outbound_meeting_profiles_result(&meeting_profiles_json()));
    meeting_reply_action("profileSave", true, None)
}

pub(crate) fn flow_meeting_profile_delete(name: &str) -> String {
    if !ensure_meeting_config_db() {
        return meeting_reply_action("profileDelete", false, Some("参会人档案库不可用"));
    }
    let deleted = MEETING_CONFIG_DB
        .lock()
        .unwrap()
        .as_ref()
        .map(|store| store.profile_delete(name).unwrap_or(false))
        .unwrap_or(false);
    if deleted {
        post_to_ui(bridge::outbound_meeting_profiles_result(&meeting_profiles_json()));
        meeting_reply_action("profileDelete", true, None)
    } else {
        meeting_reply_action("profileDelete", false, Some("档案不存在"))
    }
}

/// 内置引擎是否随包就绪：候选目录（exe 同目录 > 仓库 assets 回退，与
/// resolve_local_asr 同一解析）按当前引擎 kind 探测——whisper 查
/// asr\whisper\whisper-server.exe；sherpa 查 asr\sherpa\{sherpa-onnx-offline.exe,
/// model.int8.onnx}。设置面板「引擎状态」行据此显示 运行中/已就绪/未找到
fn bundled_asr_present(
    kind: LocalAsrKind,
    sherpa_model: crate::meeting_asr_local::SherpaModelKind,
) -> bool {
    // 与 resolve_local_asr 同一解析（此前探测不认嵌套解压布局：引擎实际可用
    // 设置面板却显示「未找到」）；手填路径传空 = 只探随包候选
    let base_dirs = local_asr_base_dirs(settings::exe_dir().as_deref());
    resolve_local_asr(true, kind, sherpa_model, "", "", &base_dirs, 18930).is_some()
}

/// sherpa-onnx 模型定位（纯目录约定，供 resolve 与状态探测共用）：
/// 扁平 model.int8.onnx（prepare-asr 落盘布局）> sherpa 根与一层子目录内的
/// *.int8.onnx（排序取首，容忍用户解压出发行包子目录的布局）；tokens.txt
/// 与模型同目录约定
fn find_sherpa_model_in_dir(dir: &std::path::Path) -> Option<std::path::PathBuf> {
    let flat = dir.join("model.int8.onnx");
    if flat.is_file() {
        return Some(flat);
    }
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            // 一层子目录（发行包解压布局，目录名任意）：进目录找模型文件
            let inner = std::fs::read_dir(&path).ok().and_then(|rd| {
                rd.flatten()
                    .map(|e| e.path())
                    .find(|p| {
                        p.is_file()
                            && p.file_name()
                                .map(|n| n.to_string_lossy().ends_with(".int8.onnx"))
                                .unwrap_or(false)
                    })
            });
            if let Some(inner) = inner {
                candidates.push(inner);
            }
        } else if path.is_file()
            && path
                .file_name()
                .map(|n| n.to_string_lossy().ends_with(".int8.onnx"))
                .unwrap_or(false)
        {
            candidates.push(path);
        }
    }
    candidates.sort();
    candidates.into_iter().next()
}

/// 本地 ASR 引擎候选基目录（按序查找 <base>\asr\whisper）：
/// exe 同目录（安装包分发布局 {app}\asr\whisper）优先；回退仓库
/// assets\asr\whisper（prepare-asr.ps1 下载缓存）——开发构建 exe 在
/// target\release，exe 同目录没有引擎，缺此回退时未配云端将永远不启动本地转写
/// （真机暴露：识别失败「ASR 未配置」，diag: no usable engine, cloud not configured）
/// 解析优先级（resolve_local_asr）：手填路径 > 候选目录逐个查 > 无；手填路径
/// 失效继续尝试候选（升级安装后旧绝对路径失效不致整体不可用）；模型取
/// ggml-base-q5_1.bin，缺失回退目录内首个 ggml-*.bin（用户换档零配置）
fn local_asr_base_dirs(exe_dir: Option<&std::path::Path>) -> Vec<std::path::PathBuf> {
    let mut dirs = Vec::new();
    if let Some(base) = exe_dir {
        dirs.push(base.to_path_buf());
    }
    let repo = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets");
    if !dirs.contains(&repo) {
        dirs.push(repo);
    }
    dirs
}

/// 本地 ASR 引擎解析结果（kind 分派转写通道；sherpa 档位细节见 sherpa_model）
pub(crate) struct LocalAsrEngine {
    kind: LocalAsrKind,
    exe: std::path::PathBuf,
    port: u16,
    /// whisper: ggml bin；sense-voice/fire-red: onnx；qwen3: encoder.onnx
    model: std::path::PathBuf,
    /// sense-voice/fire-red: tokens.txt；qwen3: tokenizer 目录
    tokens: Option<std::path::PathBuf>,
    /// qwen3: decoder.int8.onnx
    decoder: Option<std::path::PathBuf>,
    /// qwen3: conv_frontend.onnx
    conv_frontend: Option<std::path::PathBuf>,
    /// sherpa 档位（engine=whisper 时 None）
    sherpa_model: Option<crate::meeting_asr_local::SherpaModelKind>,
}

pub(crate) fn resolve_local_asr(
    enabled: bool,
    kind: LocalAsrKind,
    sherpa_model: crate::meeting_asr_local::SherpaModelKind,
    manual_exe: &str,
    manual_model: &str,
    base_dirs: &[std::path::PathBuf],
    port: u16,
) -> Option<LocalAsrEngine> {
    if !enabled {
        return None;
    }
    // 手填路径优先：两者齐全且存在即采纳；失效继续查随包候选（升级安装后
    // 旧绝对路径失效不致整体不可用）。sherpa 手填语义：model = 主模型
    // （sense-voice/fire-red 的 onnx / qwen3 的 encoder），decoder/conv_frontend/
    // tokenizer(或 tokens.txt) 从 model 同目录解析
    if !manual_exe.is_empty() && !manual_model.is_empty() {
        let exe = std::path::PathBuf::from(manual_exe);
        let model = std::path::PathBuf::from(manual_model);
        if exe.is_file() && model.is_file() {
            let engine = match kind {
                LocalAsrKind::Whisper => LocalAsrEngine {
                    kind,
                    exe,
                    port,
                    model,
                    tokens: None,
                    decoder: None,
                    conv_frontend: None,
                    sherpa_model: None,
                },
                LocalAsrKind::Sherpa => {
                    resolve_sherpa_model_files(sherpa_model, &model).map(
                        |(tokens, decoder, conv_frontend)| LocalAsrEngine {
                            kind,
                            exe,
                            port,
                            model,
                            tokens,
                            decoder,
                            conv_frontend,
                            sherpa_model: Some(sherpa_model),
                        },
                    )?
                }
            };
            return Some(engine);
        }
    }
    for base in base_dirs {
        let dir = base.join("asr").join(match kind {
            LocalAsrKind::Whisper => "whisper",
            LocalAsrKind::Sherpa => "sherpa",
        });
        let exe = dir.join(match kind {
            LocalAsrKind::Whisper => "whisper-server.exe",
            LocalAsrKind::Sherpa => "sherpa-onnx-offline.exe",
        });
        if !exe.is_file() {
            continue;
        }
        let engine = match kind {
            LocalAsrKind::Whisper => {
                let Some(model) = find_whisper_model(&dir) else { continue };
                LocalAsrEngine {
                    kind,
                    exe,
                    port,
                    model,
                    tokens: None,
                    decoder: None,
                    conv_frontend: None,
                    sherpa_model: None,
                }
            }
            LocalAsrKind::Sherpa => {
                // 档位目录约定：sense-voice 根（历史布局），fire-red-ctc/qwen3-asr
                // 各自子目录（模型同名易混淆，不做跨档位回退）
                let model_dir = match sherpa_model {
                    crate::meeting_asr_local::SherpaModelKind::SenseVoice => dir.clone(),
                    crate::meeting_asr_local::SherpaModelKind::FireRedCtc => dir.join("fire-red"),
                    crate::meeting_asr_local::SherpaModelKind::Qwen3Asr => dir.join("qwen3-asr"),
                };
                let (model, tokens, decoder, conv_frontend) = match sherpa_model {
                    crate::meeting_asr_local::SherpaModelKind::SenseVoice => {
                        let model = find_sherpa_model_in_dir(&model_dir)?;
                        let tokens = find_sherpa_tokens(&model, &exe)?;
                        (model, Some(tokens), None, None)
                    }
                    crate::meeting_asr_local::SherpaModelKind::FireRedCtc => {
                        let model = find_sherpa_model_in_dir(&model_dir)?;
                        let tokens = model_dir.join("tokens.txt");
                        if !tokens.is_file() {
                            continue;
                        }
                        (model, Some(tokens), None, None)
                    }
                    crate::meeting_asr_local::SherpaModelKind::Qwen3Asr => {
                        let (encoder, tokens, decoder, conv) =
                            find_sherpa_qwen3(&model_dir)?;
                        (encoder, Some(tokens), Some(decoder), Some(conv))
                    }
                };
                LocalAsrEngine {
                    kind,
                    exe,
                    port,
                    model,
                    tokens,
                    decoder,
                    conv_frontend,
                    sherpa_model: Some(sherpa_model),
                }
            }
        };
        return Some(engine);
    }
    None
}

/// qwen3-asr 组件解析：encoder/decoder/conv_frontend onnx + tokenizer 目录，
/// 全部在位才算可用（任一缺失 = 该候选不可用，查下一候选）
fn find_sherpa_qwen3(
    dir: &std::path::Path,
) -> Option<(
    std::path::PathBuf,
    std::path::PathBuf,
    std::path::PathBuf,
    std::path::PathBuf,
)> {
    let encoder = [dir.join("encoder.int8.onnx"), dir.join("encoder.onnx")]
        .into_iter()
        .find(|p| p.is_file())?;
    let decoder = [dir.join("decoder.int8.onnx"), dir.join("decoder.onnx")]
        .into_iter()
        .find(|p| p.is_file())?;
    let conv = dir.join("conv_frontend.onnx");
    if !conv.is_file() {
        return None;
    }
    let tokenizer = dir.join("tokenizer");
    if !tokenizer.is_dir() {
        return None;
    }
    Some((encoder, tokenizer, decoder, conv))
}

/// sherpa 手填 model 路径时的辅助文件解析（与 model 同目录约定）
fn resolve_sherpa_model_files(
    sherpa_model: crate::meeting_asr_local::SherpaModelKind,
    model: &std::path::Path,
) -> Option<(
    Option<std::path::PathBuf>,
    Option<std::path::PathBuf>,
    Option<std::path::PathBuf>,
)> {
    let parent = model.parent()?;
    match sherpa_model {
        crate::meeting_asr_local::SherpaModelKind::Qwen3Asr => {
            let tokenizer = parent.join("tokenizer");
            if !tokenizer.is_dir() {
                return None;
            }
            let decoder = [parent.join("decoder.int8.onnx"), parent.join("decoder.onnx")]
                .into_iter()
                .find(|p| p.is_file())?;
            let conv = parent.join("conv_frontend.onnx");
            conv.is_file().then_some((Some(tokenizer), Some(decoder), Some(conv)))
        }
        _ => {
            let tokens = parent.join("tokens.txt");
            tokens.is_file().then_some((Some(tokens), None, None))
        }
    }
}

/// whisper.cpp 模型：ggml-base-q5_1.bin 优先，缺失回退目录内首个 ggml-*.bin
///（用户换档零配置）
fn find_whisper_model(dir: &std::path::Path) -> Option<std::path::PathBuf> {
    let preferred = dir.join("ggml-base-q5_1.bin");
    if preferred.is_file() {
        return Some(preferred);
    }
    let mut bins: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .map(|n| {
                    let n = n.to_string_lossy();
                    n.starts_with("ggml-") && n.ends_with(".bin")
                })
                .unwrap_or(false)
        })
        .collect();
    bins.sort();
    bins.into_iter().next()
}

/// sherpa-onnx 词表定位：模型同目录 tokens.txt > exe 同目录
fn find_sherpa_tokens(
    model: &std::path::Path,
    exe: &std::path::Path,
) -> Option<std::path::PathBuf> {
    if let Some(parent) = model.parent() {
        let t = parent.join("tokens.txt");
        if t.is_file() {
            return Some(t);
        }
    }
    let t = exe.parent()?.join("tokens.txt");
    t.is_file().then_some(t)
}

/// 内置引擎就绪探测（仅诊断）：server 监听即 TCP 可连（模型加载完成后才 listen），
/// 探测结果只落 diag，不阻塞会议模式、不影响转写重试链（首切片 ≥30s 到达，余量充足）
fn spawn_local_asr_probe(port: u16) {
    let _ = std::thread::Builder::new()
        .name("asr-probe".into())
        .spawn(move || {
            let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
            for _ in 0..40 {
                if std::net::TcpStream::connect_timeout(
                    &addr,
                    std::time::Duration::from_millis(500),
                )
                .is_ok()
                {
                    webhost::diag(&format!("meeting: local ASR ready on 127.0.0.1:{port}"));
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
            webhost::diag(&format!("meeting: local ASR not ready after 20s (port {port})"));
        });
}

/// meetingModeOn：激活本地 ASR（用户确认语义：配置了在线 ASR 就不启动
/// 本地——在线失败才提醒并切本地；未配在线且引擎可用即激活备用）。
/// whisper = spawn 常驻子进程；sherpa = 引擎解析成功即置激活位（按片调
/// CLI 无常驻进程，无 probe）
pub(crate) fn flow_meeting_mode_on() -> String {
    // 新会话模式开启：清除上一会话的在线失败回退位与本地引擎激活位
    MEETING_ASR_FALLBACK.store(false, std::sync::atomic::Ordering::Release);
    *MEETING_LOCAL_ASR_KIND.lock().unwrap() = None;
    if !meeting_asr_cfg_online_configured() {
        return match activate_local_engine() {
            Ok(Some(_)) => meeting_reply_action("modeOn", true, None),
            Ok(None) => {
                webhost::diag("meeting: local ASR on but no usable engine (manual paths missing / bundle absent), cloud not configured");
                meeting_reply_action("modeOn", true, None)
            }
            Err(e) => meeting_reply_action("modeOn", false, Some(&e)),
        };
    }
    webhost::diag("meeting: cloud ASR configured, local engine not started (fallback on demand)");
    meeting_reply_action("modeOn", true, None)
}

/// 在线 ASR 是否已配置（地址非空即视为配置）
fn meeting_asr_cfg_online_configured() -> bool {
    !meeting_setting_str(&meeting_settings_doc(), "asrUrl", "")
        .trim()
        .is_empty()
}

/// 拉起 whisper.cpp 本地子进程（spawn+登记+就绪探测+diag；modeOn 与在线失败
/// 回退共用）。成功置本地激活位，失败不置位
fn spawn_whisper_child(
    exe_path: &std::path::Path,
    model_path: &std::path::Path,
    port: u16,
    lang: &str,
) -> bool {
    use std::os::windows::process::CommandExt;
    // 端口占用预检（P1 修复）：孤儿 whisper-server 占住端口时新进程会静默退出
    // （bind 失败即退），此后所有切片 3 连败全落失败段且无诊断分流
    if std::net::TcpListener::bind(("127.0.0.1", port)).is_err() {
        webhost::diag(&format!(
            "meeting: local ASR port {port} occupied (orphan server?), spawn aborted"
        ));
        return false;
    }
    // 语言钉死：默认 en 会把中文语音按英文解码（真机冒烟实证）；短切片逐片 auto
    // 误检的防护 = 设置 asrLang 显式指定
    match std::process::Command::new(exe_path)
        .args([
            "-m",
            &model_path.to_string_lossy(),
            "-l",
            lang,
            "--host",
            "127.0.0.1",
            "--port",
            &port.to_string(),
        ])
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW：后台驻留不弹控制台
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        Ok(c) => {
            *MEETING_LOCAL_ASR.lock().unwrap() = Some(c);
            *MEETING_LOCAL_ASR_KIND.lock().unwrap() = Some(LocalAsrKind::Whisper);
            webhost::diag(&format!(
                "meeting: local ASR spawned port={port} model={} lang={lang}",
                model_path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
            ));
            spawn_local_asr_probe(port);
            true
        }
        Err(e) => {
            webhost::diag(&format!("meeting: local ASR spawn failed: {e}"));
            false
        }
    }
}

/// 解析并激活本地引擎（modeOn 与在线失败回退共用单点）：
/// Ok(Some(route)) = 已激活（whisper 常驻 server 在跑 / sherpa 按片 CLI 置位）；
/// Ok(None) = 无可用引擎；Err = 引擎在但 spawn 失败（两侧均已 diag 留痕）
fn activate_local_engine() -> Result<Option<AsrRoute>, String> {
    let cfg = meeting_local_asr_cfg();
    let base_dirs = local_asr_base_dirs(settings::exe_dir().as_deref());
    let Some(engine) = resolve_local_asr(
        cfg.enabled,
        cfg.engine,
        cfg.sherpa_model,
        &cfg.exe,
        &cfg.model,
        &base_dirs,
        cfg.port,
    ) else {
        return Ok(None);
    };
    match engine.kind {
        LocalAsrKind::Whisper => {
            // 幂等：常驻进程存活直接复用（modeOn 重入/回退重复触发）；死亡句柄
            // 由 whisper_child_alive 顺带回收后重 spawn（此前复用死句柄全落失败段）
            if whisper_child_alive()
                || spawn_whisper_child(&engine.exe, &engine.model, engine.port, &whisper_lang_arg())
            {
                let route = AsrRoute::LocalWhisper { port: engine.port };
                *MEETING_ACTIVE_ROUTE.lock().unwrap() = Some(route.clone());
                Ok(Some(route))
            } else {
                Err("本地转写进程启动失败（详见 diag 日志）".to_string())
            }
        }
        LocalAsrKind::Sherpa => {
            *MEETING_LOCAL_ASR_KIND.lock().unwrap() = Some(LocalAsrKind::Sherpa);
            webhost::diag(&format!(
                "meeting: local ASR (sherpa-onnx) ready exe={} model={} (per-chunk CLI, no daemon)",
                engine.exe.display(),
                engine.model.display()
            ));
            let route = AsrRoute::LocalSherpa {
                exe: engine.exe.clone(),
                paths: meeting_asr_route_paths(&engine),
                hotwords: cfg.hotwords,
                itn: cfg.itn,
            };
            *MEETING_ACTIVE_ROUTE.lock().unwrap() = Some(route.clone());
            Ok(Some(route))
        }
    }
}

/// meetingModeOff：结束本地 ASR（清激活位 + 结束 whisper 子进程；幂等；
/// 退出会议模式/应用收尾共用）
pub(crate) fn flow_meeting_mode_off() -> String {
    *MEETING_LOCAL_ASR_KIND.lock().unwrap() = None;
    *MEETING_ACTIVE_ROUTE.lock().unwrap() = None;
    if let Some(mut child) = MEETING_LOCAL_ASR.lock().unwrap().take() {
        let _ = child.kill();
        let _ = child.wait();
    }
    meeting_reply_action("modeOff", true, None)
}

/// 设置变更后 whisper 热重启（识别语言 asrLang 立即生效）：常驻子进程在跑才重启，
/// 新 -l 随新进程生效；sherpa 无常驻进程无需处理
fn restart_whisper_if_running() {
    if !matches!(
        MEETING_LOCAL_ASR_KIND.lock().unwrap().as_ref(),
        Some(LocalAsrKind::Whisper)
    ) {
        return;
    }
    let child = MEETING_LOCAL_ASR.lock().unwrap().take();
    if let Some(mut c) = child {
        let _ = c.kill();
        let _ = c.wait();
        webhost::diag("meeting: whisper restarted for asrLang change");
        if let Err(e) = activate_local_engine() {
            webhost::diag(&format!("meeting: whisper restart failed: {e}"));
        }
    }
}

/// meetingArchive：未完结会话直接落 cancelled（数据/目录保留），不载入不重转
pub(crate) fn flow_meeting_archive(id: &str) -> String {
    let roots = meeting_storage_roots();
    if roots.is_empty() {
        return meeting_reply_action("archive", false, Some("存储根不可用"));
    }
    let found = match meeting::find_session_by_id_in_roots(&roots, id) {
        Ok(found) => found,
        Err(error) => return meeting_reply_action("archive", false, Some(&error)),
    };
    let Some((dir, mut s)) = found else {
        return meeting_reply_action("archive", false, Some("会话不存在或已结束"));
    };
    let disposition = {
        let guard = MEETING.lock().unwrap();
        match meeting::archive_disposition(guard.as_ref(), &s) {
            Ok(value) => value,
            Err(error) => return meeting_reply_action("archive", false, Some(&error)),
        }
    };
    // Current pipeline ownership is removed first. Cancellation happens before taking the
    // persistence boundary; workers already waiting there will wake, re-check, and exit.
    let pipelines = if disposition == meeting::ArchiveDisposition::Current {
        take_meeting_pipelines(Some(id))
    } else {
        Vec::new()
    };
    let tokens: Vec<_> = pipelines
        .iter()
        .map(|pipeline| pipeline.token.clone())
        .collect();
    let mut archive_error = None;
    archive_commit(&MEETING_PERSIST, &tokens, || {
        if disposition == meeting::ArchiveDisposition::Current {
            match meeting::load_session(&dir) {
                Ok(latest) => s = latest,
                Err(error) => {
                    archive_error = Some(error);
                    return;
                }
            }
        }
        s.phase = meeting::Phase::Cancelled;
        s.ended_unix = Some(meeting::now_unix());
        if let Err(error) = meeting::save_session_atomic(&dir, &s) {
            archive_error = Some(error);
            return;
        }
        if disposition == meeting::ArchiveDisposition::Current {
            *MEETING.lock().unwrap() = Some(s.clone());
            *MEETING_DIR.lock().unwrap() = Some(dir.clone());
        }
        // Keep file, SQLite, and memory publication in the same serialized commit.
        sync_meeting_index(&dir, &s);
        if disposition == meeting::ArchiveDisposition::Current {
            meeting_push_event(
                "stateChanged",
                serde_json::json!({"state":"cancelled","meetingId":id}),
            );
        }
    });
    if disposition == meeting::ArchiveDisposition::Current {
        let capture = MEETING_AUDIO.lock().unwrap().take();
        reap_pipelines_async(capture, pipelines);
    }
    match archive_error {
        Some(error) => meeting_reply_action("archive", false, Some(&error)),
        None => meeting_reply_action("archive", true, None),
    }
}

/// meetingReveal（M4）：资源管理器定位会话产物。name 仅认纯文件名（无分隔符），
/// 解析后二次校验仍位于会话目录内（防符号链接/相对路径逃逸），文件须已存在
pub(crate) fn flow_meeting_reveal(name: &str) -> String {
    if name.is_empty() || name.contains('\\') || name.contains('/') || name.contains("..") {
        return meeting_reply_action("reveal", false, Some("非法文件名"));
    }
    let Some(dir) = MEETING_DIR.lock().unwrap().clone() else {
        return meeting_reply_action("reveal", false, Some("无进行中的会议"));
    };
    let dir_canon = match std::fs::canonicalize(&dir) {
        Ok(p) => p,
        Err(e) => {
            return meeting_reply_action("reveal", false, Some(&format!("会话目录不可解析: {e}")));
        }
    };
    let path = dir_canon.join(name);
    match std::fs::canonicalize(&path) {
        Ok(p) if p.parent() == Some(dir_canon.as_path()) && p.is_file() => {
            crate::ffi::reveal_in_explorer(&path.to_string_lossy());
            meeting_reply_action("reveal", true, None)
        }
        _ => meeting_reply_action("reveal", false, Some("文件不存在或越出会话目录")),
    }
}

/// 完整录音合并并发门控（同一会话同时只跑一个合并线程；回包提示等待）
static MEETING_AUDIO_MERGE_BUSY: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// meetingAudioMerge（会议详情「总录音回放」）：合并当前会话全部切片为
/// recording-full.wav。IO 型（读全部切片 + 写盘），后台线程执行（UI 线程只渲染
/// 约定）；MEETING_DIR/MEETING 只取快照即放锁，合并期间不持锁（与 M5 自锁教训同源）。
pub(crate) fn flow_meeting_audio_merge() -> String {
    let snapshot: Option<(std::path::PathBuf, String)> = {
        let dir_guard = MEETING_DIR.lock().unwrap();
        let sess_guard = MEETING.lock().unwrap();
        match (dir_guard.as_ref(), sess_guard.as_ref()) {
            (Some(dir), Some(s)) => Some((dir.clone(), s.id.clone())),
            _ => None,
        }
    };
    let Some((dir, meeting_id)) = snapshot else {
        return bridge::outbound_meeting_audio_merge_result("", Some("无打开的会议"));
    };
    if MEETING_AUDIO_MERGE_BUSY.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return bridge::outbound_meeting_audio_merge_result(&meeting_id, Some("正在合并录音，请稍候"));
    }
    let reply = match meeting::merge_full_recording(&dir) {
        Ok(_) => bridge::outbound_meeting_audio_merge_result(&meeting_id, None),
        Err(e) => bridge::outbound_meeting_audio_merge_result(
            &meeting_id,
            Some(&format!("录音合并失败: {e}")),
        ),
    };
    MEETING_AUDIO_MERGE_BUSY.store(false, std::sync::atomic::Ordering::SeqCst);
    reply
}

/// 采集事件管线线程：PCM → 切片器（静音对齐 30~60s）→ chunk-NNN.wav 落盘 → 入 ASR 队列。
/// t0_anchor = 开麦时的会议计时秒：切片时间轴接续全局 elapsed（恢复会话续录时
/// 新片区间不与崩溃前段落重叠，从 0 重计会产出 dupe 时间段）
fn spawn_capture_pipeline(
    ev_rx: std::sync::mpsc::Receiver<meeting_audio::CaptureEvent>,
    asr_tx: PipelineSender<AsrJob>,
    token: MeetingPipelineToken,
    meeting_id: String,
    t0_anchor: i64,
) -> std::thread::JoinHandle<()> {
    std::thread::Builder::new()
        .name("meeting-pipeline".into())
        .spawn(move || {
            let mut chunker = meeting::PcmChunker::with_start_secs(t0_anchor);
            let mut exit = CapturePipelineExit::CaptureDisconnected;
            // 麦克风音量条（P7-M6）：250ms 窗聚合 RMS → audioLevel 事件。
            // 静音不重发（上次已静音且本次仍静音跳过），采集断流 UI 立现平线可察
            let mut last_level_emit = std::time::Instant::now();
            let mut last_level_positive = false;
            for ev in ev_rx {
                match ev {
                    meeting_audio::CaptureEvent::Pcm(samples) => {
                        let level = (meeting::rms(&samples) / 3000.0).min(1.0);
                        if last_level_emit.elapsed() >= std::time::Duration::from_millis(250)
                            && (level > 0.005 || last_level_positive)
                        {
                            last_level_emit = std::time::Instant::now();
                            last_level_positive = level > 0.005;
                            meeting_push_event(
                                "audioLevel",
                                serde_json::json!({
                                    "level": (level * 1000.0).round() / 1000.0
                                }),
                            );
                        }
                        // feed 一次至多产出一片；余量续存 → 空喂至尽
                        let mut rest = &samples[..];
                        loop {
                            match chunker.feed(rest) {
                                Some(chunk) => write_chunk(chunk, &asr_tx, &token, &meeting_id),
                                None => break,
                            }
                            rest = &[];
                        }
                    }
                    meeting_audio::CaptureEvent::DeviceLost(msg) => {
                        handle_device_lost(&msg, &token, &meeting_id);
                        exit = CapturePipelineExit::DeviceLost;
                        break;
                    }
                    meeting_audio::CaptureEvent::Ended => {
                        exit = CapturePipelineExit::Ended;
                        break;
                    }
                }
            }
            // 停止录音/收尾：不足一片的余量也产出（短录音亦有转写机会）
            if let Some(chunk) = chunker.flush() {
                write_chunk(chunk, &asr_tx, &token, &meeting_id);
            }
            close_sender_for_capture_exit(exit, &asr_tx);
        })
        .expect("管线线程启动失败")
}

/// 切片落盘 + 会话账目（chunks_total/chunk_seq）+ chunkDone 事件 + 入 ASR 队列。
/// 目录每片现取 MEETING_DIR——主题重命名目录后新片直落新路径（无悬垂句柄）
fn write_chunk(
    chunk: meeting::ChunkOut,
    asr_tx: &PipelineSender<AsrJob>,
    token: &MeetingPipelineToken,
    meeting_id: &str,
) {
    let Some(_persist) = pipeline_commit_guard(&MEETING_PERSIST, token) else {
        return;
    };
    let Some(dir) = MEETING_DIR.lock().unwrap().clone() else {
        return;
    };
    let (idx, updated, t0, t1) = {
        let g = MEETING.lock().unwrap();
        let Some(current) = g.as_ref() else { return };
        if current.id != meeting_id || current.phase == meeting::Phase::Cancelled {
            return;
        }
        let mut updated = current.clone();
        updated.chunk_seq += 1;
        updated.chunks_total += 1;
        (updated.chunk_seq, updated, chunk.t0, chunk.t1)
    };
    let name = meeting::chunk_name(idx);
    let pcm: Vec<u8> = chunk.samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    let path = dir.join(&name);
    if let Err(e) = std::fs::write(&path, meeting::build_wav(&pcm)) {
        meeting_push_event(
            "error",
            serde_json::json!({ "error": format!("切片写盘失败: {e}") }),
        );
        return;
    }
    if let Err(e) = meeting::save_session_atomic(&dir, &updated) {
        meeting_push_event("error", serde_json::json!({ "error": e }));
        return;
    }
    {
        let mut g = MEETING.lock().unwrap();
        let Some(current) = g.as_ref() else { return };
        if current.id != updated.id || current.chunk_seq + 1 != updated.chunk_seq {
            meeting_push_event(
                "error",
                serde_json::json!({ "error": "切片状态已变化，停止提交" }),
            );
            return;
        }
        *g = Some(updated.clone());
    }
    // meeting.json is authoritative; index failure is diagnostic-only.
    sync_meeting_index(&dir, &updated);
    meeting_push_event(
        "chunkDone",
        serde_json::json!({ "seq": idx, "name": name, "t0": t0, "t1": t1 }),
    );
    MEETING_ASR_PENDING.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    let job = AsrJob {
        path: path.to_string_lossy().into_owned(),
        seq: idx,
        t0,
        t1,
    };
    if asr_tx.send(job).is_err() {
        // 队列已关（停止会议竞态）：账目回退，避免 Stopping 判定悬挂
        MEETING_ASR_PENDING.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
    }
}

/// 设备丢失（拔麦克风，设计 §7）：录音中 → 状态机转 paused + error 事件，设备恢复后手动继续
fn handle_device_lost(msg: &str, token: &MeetingPipelineToken, meeting_id: &str) {
    let Some(_persist) = pipeline_commit_guard(&MEETING_PERSIST, token) else {
        return;
    };
    let now = meeting::now_unix();
    let paused = match MEETING.lock().unwrap().as_mut() {
        Some(s) if s.id == meeting_id && s.phase == meeting::Phase::Recording => {
            match meeting::advance(s, meeting::MeetingEv::Pause, now) {
                meeting::MeetingOut::StateChanged(p) => Some(p),
                meeting::MeetingOut::Error(_) => None,
            }
        }
        _ => None,
    };
    if let Some(p) = paused {
        let dir = MEETING_DIR.lock().unwrap().clone();
        let session = MEETING.lock().unwrap().clone();
        if let (Some(dir), Some(s)) = (dir, session) {
            let _ = meeting::save_session_atomic(&dir, &s);
        }
        meeting_push_event("stateChanged", serde_json::json!({ "state": p.as_str() }));
    }
    *MEETING_AUDIO.lock().unwrap() = None; // 采集线程已随 Ended 退出
    meeting_push_event("error", serde_json::json!({ "error": msg }));
}

fn finish_meeting_pipeline(token: &MeetingPipelineToken, meeting_id: &str) {
    let Some(_persist) = pipeline_commit_guard(&MEETING_PERSIST, token) else {
        return;
    };
    if !MEETING
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|s| s.id == meeting_id && s.phase == meeting::Phase::Stopping)
    {
        return;
    }
    // 恢复型 ASR-only 管线与续录新管线并存时共享 MEETING_ASR_PENDING：
    // 只校验 phase 会让先排空的一方把仍在转写的会话提前置 done
    if MEETING_ASR_PENDING.load(std::sync::atomic::Ordering::Acquire) > 0 {
        return; // 另一管线仍在途，由最后排空的 worker 触发 Finish
    }
    finish_meeting_now();
}

/// ASR worker 线程：切片逐个转写（失败重试 2 次 → 标记失败段落），队列排空且
/// 会话处于 stopping 时触发 Finish（设计 §2：转写收尾后转 done）
fn spawn_asr_worker(
    rx: std::sync::mpsc::Receiver<AsrJob>,
    token: MeetingPipelineToken,
    meeting_id: String,
) -> std::thread::JoinHandle<()> {
    std::thread::Builder::new()
        .name("meeting-asr".into())
        .spawn(move || {
            // 引擎级故障熔断：连续 3 片三次重试全败（引擎损坏/端口被占/路径失效
            // 等不可自愈故障）→ 余下队列直接落失败占位，不再逐片 360s 拖死 Finish
            // （sherpa 单片最坏 3 次 × 120s 超时）
            let mut consecutive_failures: u32 = 0;
            for job in rx {
                if !token.allows(token.generation) {
                    MEETING_ASR_PENDING.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
                    continue;
                }
                if consecutive_failures >= 3 {
                    finalize_chunk(
                        &job,
                        Err("引擎连续失败，已跳过本切片（详见 diag 日志）".to_string()),
                        &token,
                        &meeting_id,
                    );
                    MEETING_ASR_PENDING.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
                    continue;
                }
                // 每任务重读路由：在线失败回退（MEETING_ASR_FALLBACK 置位/本地
                // 引擎激活）后，后续切片立即走本地引擎，无需重启会话
                let route = meeting_asr_route();
                let mut text = transcribe_with_retry(&route, &job.path);
                // 本地 whisper 子进程死亡（崩溃/OOM）→ 重拉引擎后本切片再试一次
                // （此前死亡句柄被幂等复用，后续切片全部失败）
                if text.is_err() && matches!(route, AsrRoute::LocalWhisper { .. }) {
                    if !whisper_child_alive() {
                        if let Ok(Some(fresh)) = activate_local_engine() {
                            webhost::diag("meeting: local whisper respawned mid-session");
                            text = transcribe_with_retry(&fresh, &job.path);
                        }
                    }
                }
                // 在线配置 + 三次全败 → 提醒用户并切本地引擎重转本切片（一次性）
                if text.is_err() && matches!(route, AsrRoute::Cloud(_)) {
                    if try_fallback_to_local(&job, &token, &meeting_id) {
                        MEETING_ASR_PENDING.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
                        continue;
                    }
                }
                match &text {
                    Ok(_) => consecutive_failures = 0,
                    Err(_) => consecutive_failures += 1,
                }
                finalize_chunk(&job, text, &token, &meeting_id);
                MEETING_ASR_PENDING.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
            }
            // 队列排空：stopping → 转写收尾完成 → done；同样受归档提交边界保护。
            finish_meeting_pipeline(&token, &meeting_id);
        })
        .expect("ASR 线程启动失败")
}

/// 在线 ASR 三次全败后的本地回退（worker 线程调用）：
/// 解析本地引擎 → 置回退位 → whisper spawn 子进程 / sherpa 置激活位（按片 CLI
/// 无常驻进程）→ 提醒事件 → 重转当前切片。
/// 本地引擎不可用/本地已激活（自身故障，不回环）返回 false
fn try_fallback_to_local(
    job: &AsrJob,
    token: &MeetingPipelineToken,
    meeting_id: &str,
) -> bool {
    use std::sync::atomic::Ordering;
    if MEETING_LOCAL_ASR_KIND.lock().unwrap().is_some() {
        return false; // 本地已激活却全败：本地引擎自身故障，不回环
    }
    let route = match activate_local_engine() {
        Ok(Some(route)) => route,
        Ok(None) => {
            webhost::diag("meeting: cloud ASR failed but no local engine available");
            return false;
        }
        Err(_) => return false, // 引擎在但 spawn 失败（spawn_whisper_child 已 diag）
    };
    MEETING_ASR_FALLBACK.store(true, Ordering::Release);
    webhost::diag("meeting: cloud ASR failed, switching to local engine for this session");
    meeting_push_event(
        "asrFallback",
        serde_json::json!({
            "message": "在线语音转写失败（额度或网络），已切换到本地引擎继续转写"
        }),
    );
    // 当前切片立即按本地路由重转（whisper 就绪探测只落 diag；转写重试链有 3 次余量）
    let text = transcribe_with_retry(&route, &job.path);
    finalize_chunk(job, text, token, meeting_id);
    true
}

/// 单切片转写：共 3 次尝试（首次 + 重试 2 次，设计 §7），间隔 500ms 退避
fn transcribe_with_retry(route: &AsrRoute, path: &str) -> Result<String, String> {
    let mut last_err = String::new();
    for attempt in 0..3 {
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
        match transcribe_once(route, path) {
            Ok(text) => return Ok(text),
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

fn transcribe_once(route: &AsrRoute, path: &str) -> Result<String, String> {
    match route {
        AsrRoute::Cloud(cfg) => transcribe_http(cfg, path),
        AsrRoute::LocalWhisper { port } => {
            transcribe_http(&whisper_local_asr_config(*port), path)
        }
        AsrRoute::LocalSherpa { exe, paths, hotwords, itn } => {
            sherpa_transcribe(exe, paths, hotwords, *itn, path)
        }
    }
}

/// HTTP 通道转写（云端 openai-audio / 本地 whisper-cpp 共用）
fn transcribe_http(cfg: &http::AsrConfig, path: &str) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("读取切片失败: {e}"))?;
    let name = std::path::Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "chunk.wav".to_string());
    http::asr_transcribe(cfg, &bytes, &name)
}

/// sherpa-onnx 按切片转写：spawn sherpa-onnx-offline.exe（CREATE_NO_WINDOW，
/// stdout 收 JSON、stderr 收诊断）→ 120s 超时守卫 → stdout 解析。
/// stdout/stderr 各起读线程 drain（先读后等）：CLI 单行 JSON 可超管道缓冲，
/// 等 wait 再读会互卡死锁；stderr 是字节流（含 GBK 路径回显）必须 lossy 读，
/// read_to_string 会因非 UTF-8 失败丢光诊断。
/// **路径 ASCII 约束（真机冒烟实证）**：sherpa-onnx CLI 按 UTF-8 解释 argv 路径，
/// CRT 给的是 ANSI（GBK）字节——中文目录报 "does not exist"。故 WAV 非 ASCII
/// 时先复制到 ASCII 临时目录；模型各路径取 8.3 短路径（恒 ASCII，卷禁用 8.3
/// 则显式报错）。CLI 直接读 WAV 不经内存中转
fn sherpa_transcribe(
    exe: &std::path::Path,
    paths: &crate::meeting_asr_local::SherpaModelPaths,
    hotwords: &str,
    itn: bool,
    wav_path: &str,
) -> Result<String, String> {
    use std::io::Read;
    use std::os::windows::process::CommandExt;
    use std::process::Stdio;
    // 全部模型路径过 ASCII 安全化（短路径优先，卷禁 8.3 时报错走重试链）
    let mut safe = paths.clone();
    for (src, dst) in [
        (&paths.model, &mut safe.model),
        (&paths.tokens, &mut safe.tokens),
        (&paths.encoder, &mut safe.encoder),
        (&paths.decoder, &mut safe.decoder),
        (&paths.conv_frontend, &mut safe.conv_frontend),
    ] {
        if src.is_empty() {
            continue;
        }
        *dst = to_ascii_safe_path(std::path::Path::new(src))?
            .to_string_lossy()
            .into_owned();
    }
    // WAV：ASCII 直接用；否则复制到 ASCII 暂存目录（切片 ≤4.6MB，代价可忽略）
    let wav_src = std::path::Path::new(wav_path);
    let (wav_arg, staged_wav) = if wav_src.to_string_lossy().is_ascii() {
        (wav_src.to_path_buf(), None)
    } else {
        let staging = ascii_staging_dir(exe)?;
        let dst = staging.join(format!(
            "chunk-{}-{}.wav",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::copy(wav_src, &dst).map_err(|e| format!("切片暂存复制失败: {e}"))?;
        (dst.clone(), Some(dst))
    };
    let args = meeting_asr_local::sherpa_args(&safe, &wav_arg.to_string_lossy(), hotwords, itn);
    let mut child = std::process::Command::new(exe)
        .args(&args)
        .creation_flags(0x0800_0000)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("本地引擎启动失败: {e}"))?;
    let Some(stdout_pipe) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("本地引擎 stdout 管道不可用".to_string());
    };
    let stdout_reader = std::thread::Builder::new()
        .name("sherpa-stdout".into())
        .spawn(move || {
            let mut raw = Vec::new();
            let mut pipe = stdout_pipe;
            let _ = pipe.read_to_end(&mut raw);
            String::from_utf8_lossy(&raw).into_owned()
        })
        .map_err(|e| {
            let _ = child.kill();
            let _ = child.wait();
            format!("stdout 读线程启动失败: {e}")
        })?;
    let Some(stderr_pipe) = child.stderr.take() else {
        // 早退必须杀子进程：否则每次重试残留一个活的 sherpa-onnx-offline 进程
        let _ = child.kill();
        let _ = child.wait();
        return Err("本地引擎 stderr 管道不可用".to_string());
    };
    let stderr_reader = std::thread::Builder::new()
        .name("sherpa-stderr".into())
        .spawn(move || {
            let mut raw = Vec::new();
            let mut pipe = stderr_pipe;
            let _ = pipe.read_to_end(&mut raw);
            // stderr 回显含 GBK 编码路径（CLI ANSI argv），必须 lossy 否则丢诊断
            String::from_utf8_lossy(&raw).into_owned()
        })
        .map_err(|e| format!("stderr 读线程启动失败: {e}"))?;
    // 超时守卫：CPU 繁忙时单片推理可能明显慢于 RTF 名义值，卡死则杀进程报错重试
    const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_st)) => break,
            Ok(None) => {
                if start.elapsed() > TIMEOUT {
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Err(e) => return Err(format!("本地引擎等待失败: {e}")),
        }
    }
    let stdout = stdout_reader.join().unwrap_or_default();
    let stderr_tail: String = stderr_reader
        .join()
        .unwrap_or_default()
        .lines()
        .last()
        .unwrap_or_default()
        .chars()
        .take(300)
        .collect();
    let code = child.try_wait().ok().flatten().and_then(|st| st.code());
    // 暂存副本用完即弃（成功失败都清；失败时 err 信息里已带 CLI 回显路径）
    if let Some(staged) = &staged_wav {
        let _ = std::fs::remove_file(staged);
    }
    if stdout.trim().is_empty() {
        webhost::diag(&format!(
            "meeting: sherpa CLI no stdout (code={code:?}) stderr_tail={stderr_tail}"
        ));
        return Err(format!(
            "本地引擎无输出（退出码 {code:?}）{}",
            if stderr_tail.is_empty() { String::new() } else { format!(" {stderr_tail}") }
        ));
    }
    match meeting_asr_local::parse_sherpa_stdout(&stdout) {
        Some(r) => Ok(r.text),
        None => {
            webhost::diag(&format!(
                "meeting: sherpa CLI unparseable stdout (code={code:?}): {}",
                stdout.chars().take(300).collect::<String>()
            ));
            Err("本地引擎输出解析失败".to_string())
        }
    }
}

/// 路径 ASCII 安全化（sherpa-onnx CLI 按 UTF-8 解释 ANSI argv 的兜底）：
/// 已 ASCII 原样返回；否则取 8.3 短路径（短名恒 ASCII）——卷禁用 8.3 时
/// GetShortPathNameW 返回原路径，显式报错给重试链落占位段
fn to_ascii_safe_path(p: &std::path::Path) -> Result<std::path::PathBuf, String> {
    let s = p.to_string_lossy();
    if s.is_ascii() {
        return Ok(p.to_path_buf());
    }
    use windows_sys::Win32::Storage::FileSystem::GetShortPathNameW;
    let wide: Vec<u16> = s.encode_utf16().chain(std::iter::once(0)).collect();
    let need = unsafe { GetShortPathNameW(wide.as_ptr(), std::ptr::null_mut(), 0) };
    if need == 0 {
        return Err(format!("路径取 8.3 短名失败（sherpa CLI 要求 ASCII 路径）：{s}"));
    }
    let mut out = vec![0u16; need as usize];
    let got = unsafe { GetShortPathNameW(wide.as_ptr(), out.as_mut_ptr(), need) };
    if got == 0 {
        return Err(format!("路径取 8.3 短名失败（sherpa CLI 要求 ASCII 路径）：{s}"));
    }
    let short = String::from_utf16_lossy(&out[..got as usize]);
    if short.is_ascii() {
        Ok(std::path::PathBuf::from(short))
    } else {
        Err(format!("路径无法 ASCII 化（sherpa CLI 要求 ASCII 路径）：{s}"))
    }
}

/// sherpa WAV 暂存目录：首个可创建且纯 ASCII 的候选（用户 TEMP > 引擎同目录 >
/// ProgramData）——中文用户名/中文安装路径下 %TEMP% 也可能非 ASCII，逐候选回退
fn ascii_staging_dir(exe: &std::path::Path) -> Result<std::path::PathBuf, String> {
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if let Some(t) = std::env::var_os("TEMP") {
        candidates.push(std::path::PathBuf::from(&t).join("crabpad-sherpa"));
    }
    if let Some(parent) = exe.parent() {
        candidates.push(parent.to_path_buf());
    }
    candidates.push(std::path::PathBuf::from(r"C:\ProgramData\CrabPad\tmp"));
    for c in candidates {
        if !c.to_string_lossy().is_ascii() {
            continue;
        }
        if std::fs::create_dir_all(&c).is_ok() {
            return Ok(c);
        }
    }
    Err("无可用 ASCII 暂存目录（sherpa CLI 要求 ASCII 路径）".to_string())
}

/// 转写结果落会话（transcripts 追加 + chunks_done + lastTranscript + transcript 事件；
/// 失败段落 ok=false 保留占位，M3 确认整理可手动重转）
fn finalize_chunk(
    job: &AsrJob,
    result: Result<String, String>,
    token: &MeetingPipelineToken,
    meeting_id: &str,
) {
    let Some(_persist) = pipeline_commit_guard(&MEETING_PERSIST, token) else {
        return;
    };
    // 目录现取 MEETING_DIR（主题重命名后落新路径）
    let Some(dir) = MEETING_DIR.lock().unwrap().clone() else {
        return;
    };
    let (seq, t0, t1) = (job.seq, job.t0, job.t1);
    let (speaker, text, ok) = match &result {
        Ok(t) => (String::new(), t.clone(), true),
        Err(e) => {
            // 技术错误串只进 diag（此前直接拼进转写正文渲染给用户）
            webhost::diag(&format!("meeting: chunk {seq} transcribe failed: {e}"));
            (String::new(), "（本段转写失败，可点重试或手动补记）".to_string(), false)
        }
    };
    let para = meeting::TranscriptPara {
        seq,
        speaker,
        text,
        t0,
        t1,
        ok,
        translation: None,
    };
    let updated = {
        let g = MEETING.lock().unwrap();
        let Some(current) = g.as_ref() else { return };
        if current.id != meeting_id || current.phase == meeting::Phase::Cancelled {
            return;
        }
        let mut updated = current.clone();
        // 单段重试（meetingRetrySeg）/恢复重转：同 seq 替换既有（失败）段落，
        // 不重复计数；新 seq 追加并推进账目
        let existed = updated.transcripts.iter().any(|p| p.seq == seq);
        if existed {
            if let Some(slot) = updated.transcripts.iter_mut().find(|p| p.seq == seq) {
                *slot = para.clone();
            }
        } else {
            updated.chunks_done += 1;
            updated.transcripts.push(para.clone());
        }
        if ok {
            updated.last_transcript = Some(para.text.clone());
        }
        // 此前落盘失败被暂存的段落随本次一并补写（磁盘恢复后自动补齐不丢段）
        let lost: Vec<meeting::TranscriptPara> =
            std::mem::take(&mut *MEETING_LOST_PARAS.lock().unwrap());
        if !lost.is_empty() {
            webhost::diag(&format!("meeting: flushing {} lost paras", lost.len()));
            updated.chunks_done += lost.len() as u32;
            updated.transcripts.extend(lost.iter().cloned());
            MEETING_LOST_PARAS_NOTIFY.lock().unwrap().extend(lost);
        }
        updated
    };
    if let Err(e) = meeting::save_session_atomic(&dir, &updated) {
        // 落盘仍失败：段落进暂存队列（此前仅发事件，段落内存/磁盘双丢）
        let mut pending = vec![para];
        pending.extend(MEETING_LOST_PARAS.lock().unwrap().drain(..));
        *MEETING_LOST_PARAS.lock().unwrap() = pending;
        meeting_push_event(
            "error",
            serde_json::json!({ "error": format!("{e}（转写段已暂存，落盘恢复后自动补齐）") }),
        );
        return;
    }
    {
        let mut g = MEETING.lock().unwrap();
        if g.as_ref().map(|s| s.id.as_str()) != Some(updated.id.as_str()) {
            return;
        }
        *g = Some(updated.clone());
    }
    // meeting.json is authoritative; index failure is diagnostic-only.
    sync_meeting_index(&dir, &updated);
    // 补写的暂存段落也推送事件（UI 对账）
    for p in MEETING_LOST_PARAS_NOTIFY.lock().unwrap().drain(..) {
        meeting_push_event("transcript", p.to_json());
    }
    meeting_push_event("transcript", para.to_json());
}


/// HostAction 会议域分派（2026-09-14 自 main.rs dispatch 域拆分）：main() 的 match
/// 兜底臂转入本函数。回包纪律不变：轻量同步动作经 webhost::with_instance 直发
/// （UI 线程），耗时 IO 一律后台线程 + post_to_ui（UI 线程只渲染约定）。
/// 兜底臂：非会议域变体不应到达（main.rs 已显式匹配），diag 留痕后忽略——
/// 与桥「未知 t 忽略」语义一致；新增非会议变体漏接时以此日志为排查线索。
pub(crate) fn dispatch_action(action: bridge::HostAction) {
    match action {
        bridge::HostAction::MeetingCreateDraft {
            project,
            title,
            participants,
        } => {
            let _ = std::thread::Builder::new()
                .name("meeting-create".into())
                .spawn(move || {
                    let reply =
                        flow_meeting_create_draft(&project, &title, participants);
                    post_to_ui(reply);
                });
        }
        bridge::HostAction::MeetingStartDraft { meeting_id } => {
            let _ = std::thread::Builder::new()
                .name("meeting-start-draft".into())
                .spawn(move || {
                    let reply = flow_meeting_start_draft(&meeting_id);
                    post_to_ui(reply);
                });
        }
        bridge::HostAction::MeetingUpdateParticipants {
            meeting_id,
            participants,
        } => {
            let reply = flow_meeting_update_participants(&meeting_id, participants);
            webhost::with_instance(|wv| wv.post_json(&reply));
        }
        bridge::HostAction::MeetingPause => {
            let reply = flow_meeting_ev(meeting::MeetingEv::Pause, "pause");
            webhost::with_instance(|wv| wv.post_json(&reply));
        }
        bridge::HostAction::MeetingResume => {
            let reply = flow_meeting_ev(meeting::MeetingEv::Resume, "resume");
            webhost::with_instance(|wv| wv.post_json(&reply));
        }
        bridge::HostAction::MeetingStop => {
            // Stop 链 join 采集线程（收尾切片 flush），后台化防消息泵卡顿
            let _ = std::thread::Builder::new()
                .name("meeting-stop".into())
                .spawn(|| {
                    let reply = flow_meeting_ev(meeting::MeetingEv::Stop, "stop");
                    post_to_ui(reply);
                });
        }
        bridge::HostAction::MeetingCancel => {
            // Cancel 现同样停采集+取消管线（P0 修复），join 链路同 Stop 后台化
            let _ = std::thread::Builder::new()
                .name("meeting-cancel".into())
                .spawn(|| {
                    let reply = flow_meeting_ev(meeting::MeetingEv::Cancel, "cancel");
                    post_to_ui(reply);
                });
        }
        bridge::HostAction::MeetingStatus => {
            // 轮询对账含 recordings 目录枚举 + bundled 引擎文件探测：
            // IO 型，后台化（UI 线程只渲染约定）
            let _ = std::thread::Builder::new()
                .name("meeting-status".into())
                .spawn(|| {
                    let reply = flow_meeting_status();
                    post_to_ui(reply);
                });
        }
        bridge::HostAction::MeetingNotes { text } => {
            let reply = flow_meeting_notes(&text);
            webhost::with_instance(|wv| wv.post_json(&reply));
        }
        bridge::HostAction::MeetingRecordOn => {
            // 开麦/重启管线（设备丢失恢复复用同一链路）：WASAPI 初始化毫秒~十毫秒级，
            // 与其余会议命令同约定后台化
            let _ = std::thread::Builder::new()
                .name("meeting-record-on".into())
                .spawn(|| {
                    let reply = flow_meeting_record_on();
                    post_to_ui(reply);
                });
        }
        bridge::HostAction::MeetingRecordOff => {
            // 停采集 join 采集线程（收尾短切片），后台化
            let _ = std::thread::Builder::new()
                .name("meeting-record-off".into())
                .spawn(|| {
                    let reply = flow_meeting_record_off();
                    post_to_ui(reply);
                });
        }
        bridge::HostAction::MeetingTranslateSeg { meeting_id, seq } => {
            // LLM 调用最长 60s：绝不可占 UI 线程
            let _ = std::thread::Builder::new()
                .name("meeting-translate".into())
                .spawn(move || {
                    let reply = flow_meeting_translate_seg(&meeting_id, seq);
                    post_to_ui(reply);
                });
        }
        bridge::HostAction::MeetingRetrySeg { meeting_id, seq } => {
            let _ = std::thread::Builder::new()
                .name("meeting-retry-seg".into())
                .spawn(move || {
                    let reply = flow_meeting_retry_seg(&meeting_id, seq);
                    post_to_ui(reply);
                });
        }
        bridge::HostAction::MeetingUpdateTranscript { seq, speaker, text } => {
            let reply = flow_meeting_update_transcript(seq, &speaker, &text);
            webhost::with_instance(|wv| wv.post_json(&reply));
        }
        bridge::HostAction::MeetingSummarize {
            text,
            title,
            participants,
        } => {
            let reply = flow_meeting_summarize(&text, title, participants);
            webhost::with_instance(|wv| wv.post_json(&reply));
        }
        bridge::HostAction::MeetingList => {
            // 列表 = 多根文件扫描 + 索引增量对账（短写锁逐会话 upsert，不再
            // DROP/重建虚表）：UI 线程只渲染，业务逻辑一律后台线程执行，回包
            // 经 post_to_ui 队列回 UI（AppHang 回归：后台长持 DB 写锁 → UI 线程
            // 建会同步等锁成环，拖死消息泵）
            let _ = std::thread::Builder::new()
                .name("meeting-list".into())
                .spawn(|| {
                    let reply = flow_meeting_list();
                    post_to_ui(reply);
                });
        }
        bridge::HostAction::MeetingOpen { id } => {
            // 打开会话 = 定位目录 + 载入全量转写/纪要 + 可能重转入队，同上后台化
            let _ = std::thread::Builder::new()
                .name("meeting-open".into())
                .spawn(move || {
                    let reply = flow_meeting_open(&id);
                    post_to_ui(reply);
                });
        }
        bridge::HostAction::MeetingRename { title } => {
            let reply = flow_meeting_rename(&title);
            webhost::with_instance(|wv| wv.post_json(&reply));
        }
        bridge::HostAction::MeetingModeOn => {
            let reply = flow_meeting_mode_on();
            webhost::with_instance(|wv| wv.post_json(&reply));
        }
        bridge::HostAction::MeetingModeOff => {
            let reply = flow_meeting_mode_off();
            webhost::with_instance(|wv| wv.post_json(&reply));
        }
        bridge::HostAction::MeetingArchive { id } => {
            // 归档 = 多根定位 + 落盘 + 索引同步，后台化（与 list/open 同约定）
            let _ = std::thread::Builder::new()
                .name("meeting-archive".into())
                .spawn(move || {
                    let reply = flow_meeting_archive(&id);
                    post_to_ui(reply);
                });
        }
        bridge::HostAction::MeetingStorageMigrate => {
            // 存储迁移 = 跨根目录复制（潜在 GB 级），绝不可在 UI 线程同步跑
            let _ = std::thread::Builder::new()
                .name("meeting-migrate".into())
                .spawn(|| {
                    let reply = flow_meeting_storage_migrate();
                    post_to_ui(reply);
                });
        }
        bridge::HostAction::MeetingReveal { name } => {
            let reply = flow_meeting_reveal(&name);
            webhost::with_instance(|wv| wv.post_json(&reply));
        }
        bridge::HostAction::MeetingAudioMerge => {
            // 完整录音合并 = 读全部切片 + 写盘（潜在百 MB 级 IO），后台化
            let _ = std::thread::Builder::new()
                .name("meeting-audio-merge".into())
                .spawn(|| {
                    let reply = flow_meeting_audio_merge();
                    post_to_ui(reply);
                });
        }
        bridge::HostAction::MeetingSearch {
            query,
            mode,
            project,
            limit,
        } => {
            // FTS 查询 + 本地回退扫描：IO 型，后台化（UI 线程只渲染约定）
            let _ = std::thread::Builder::new()
                .name("meeting-search".into())
                .spawn(move || {
                    let reply = flow_meeting_search(&query, mode, project, limit);
                    post_to_ui(reply);
                });
        }
        bridge::HostAction::MeetingSettingsGet => {
            // 配置库 IO：后台化（UI 线程只渲染约定）
            let _ = std::thread::Builder::new()
                .name("meeting-settings".into())
                .spawn(|| {
                    post_to_ui(flow_meeting_settings_get());
                });
        }
        bridge::HostAction::MeetingSettingsSet { patch } => {
            let _ = std::thread::Builder::new()
                .name("meeting-settings".into())
                .spawn(move || {
                    post_to_ui(flow_meeting_settings_set(&patch));
                });
        }
        bridge::HostAction::MeetingProfilesGet => {
            let _ = std::thread::Builder::new()
                .name("meeting-profiles".into())
                .spawn(|| {
                    post_to_ui(flow_meeting_profiles_get());
                });
        }
        bridge::HostAction::MeetingProfileSave {
            name,
            organization,
            title,
            contact,
        } => {
            let _ = std::thread::Builder::new()
                .name("meeting-profiles".into())
                .spawn(move || {
                    post_to_ui(flow_meeting_profile_save(
                        &name, &organization, &title, &contact,
                    ));
                });
        }
        bridge::HostAction::MeetingProfileDelete { name } => {
            let _ = std::thread::Builder::new()
                .name("meeting-profiles".into())
                .spawn(move || {
                    post_to_ui(flow_meeting_profile_delete(&name));
                });
        }
        other => {
            let _ = &other; // 非会议域变体（main.rs 漏接排查线索）
            webhost::diag("meeting_host::dispatch_action: 非会议变体落入兜底（忽略）");
        }
    }
}
#[cfg(test)]
mod tests {
    #![allow(unused_imports)]
    use super::*;
    use crate::settings::Settings;

    fn bundled_dir(dir: &std::path::Path, model: Option<&str>) -> std::path::PathBuf {
        let whisper = dir.join("asr").join("whisper");
        std::fs::create_dir_all(&whisper).unwrap();
        std::fs::write(whisper.join("whisper-server.exe"), b"exe").unwrap();
        if let Some(m) = model {
            std::fs::write(whisper.join(m), b"model").unwrap();
        }
        whisper
    }

    /// whisper 引擎解析包装（既有用例断言元组形状，降低本轮签名迁移噪音）
    fn resolve_whisper(
        enabled: bool,
        exe: &str,
        model: &str,
        dirs: &[std::path::PathBuf],
        port: u16,
    ) -> Option<(std::path::PathBuf, std::path::PathBuf, u16)> {
        resolve_local_asr(
            enabled,
            super::LocalAsrKind::Whisper,
            crate::meeting_asr_local::SherpaModelKind::SenseVoice,
            exe,
            model,
            dirs,
            port,
        )
            .map(|e| (e.exe, e.model, e.port))
    }

    #[test]
    fn resolve_local_asr_disabled_returns_none() {
        let base = std::env::temp_dir().join("crabpad-resolve-disabled");
        let _ = std::fs::remove_dir_all(&base);
        bundled_dir(&base, Some("ggml-base-q5_1.bin"));
        assert!(resolve_whisper(false, "", "", &[base.clone()], 18930).is_none());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_local_asr_bundled_preferred_model() {
        let base = std::env::temp_dir().join("crabpad-resolve-bundled");
        let _ = std::fs::remove_dir_all(&base);
        let whisper = bundled_dir(&base, Some("ggml-base-q5_1.bin"));
        let (exe, model, port) = resolve_whisper(true, "", "", &[base.clone()], 18930).unwrap();
        assert_eq!(exe, whisper.join("whisper-server.exe"));
        assert_eq!(model, whisper.join("ggml-base-q5_1.bin"));
        assert_eq!(port, 18930);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_local_asr_bundled_falls_back_to_first_ggml_bin() {
        let base = std::env::temp_dir().join("crabpad-resolve-fallback");
        let _ = std::fs::remove_dir_all(&base);
        let whisper = bundled_dir(&base, None);
        std::fs::write(whisper.join("ggml-small-q5_1.bin"), b"m").unwrap();
        let (_, model, _) = resolve_whisper(true, "", "", &[base.clone()], 18930).unwrap();
        assert_eq!(model, whisper.join("ggml-small-q5_1.bin"));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_local_asr_no_bundled_and_no_manual_is_none() {
        let base = std::env::temp_dir().join("crabpad-resolve-empty");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        assert!(resolve_whisper(true, "", "", &[base.clone()], 18930).is_none());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_local_asr_manual_paths_win_when_valid() {
        let base = std::env::temp_dir().join("crabpad-resolve-manual");
        let _ = std::fs::remove_dir_all(&base);
        bundled_dir(&base, Some("ggml-base-q5_1.bin"));
        let manual_exe = base.join("custom.exe");
        let manual_model = base.join("custom.bin");
        std::fs::write(&manual_exe, b"e").unwrap();
        std::fs::write(&manual_model, b"m").unwrap();
        let (exe, model, _) = resolve_whisper(
            true,
            manual_exe.to_str().unwrap(),
            manual_model.to_str().unwrap(),
            &[base.clone()],
            18930,
        )
        .unwrap();
        assert_eq!(exe, manual_exe);
        assert_eq!(model, manual_model);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_local_asr_stale_manual_paths_fall_back_to_bundled() {
        let base = std::env::temp_dir().join("crabpad-resolve-stale");
        let _ = std::fs::remove_dir_all(&base);
        let whisper = bundled_dir(&base, Some("ggml-base-q5_1.bin"));
        // 手填路径指向不存在的文件（升级安装后旧绝对路径失效）→ 回退内置引擎
        let (exe, model, _) = resolve_whisper(
            true,
            "D:/gone/whisper.exe",
            "D:/gone/model.bin",
            &[base.clone()],
            18930,
        )
        .unwrap();
        assert_eq!(exe, whisper.join("whisper-server.exe"));
        assert_eq!(model, whisper.join("ggml-base-q5_1.bin"));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_local_asr_none_base_dir_without_manual_is_none() {
        assert!(resolve_whisper(true, "", "", &[], 18930).is_none());
    }

    #[test]
    fn resolve_local_asr_falls_back_to_second_candidate_dir() {
        // 回归（真机暴露）：开发构建 exe 在 target\release，同目录无引擎；
        // 候选列表第二项 = 仓库 assets\asr\whisper——首候选落空必须继续查下一项，
        // 否则未配云端时本地转写永不启动（报「ASR 未配置」）
        let empty = std::env::temp_dir().join("crabpad-resolve-cand-empty");
        let repo = std::env::temp_dir().join("crabpad-resolve-cand-repo");
        let _ = (std::fs::remove_dir_all(&empty), std::fs::remove_dir_all(&repo));
        std::fs::create_dir_all(&empty).unwrap();
        let whisper = bundled_dir(&repo, Some("ggml-base-q5_1.bin"));
        let found = resolve_whisper(true, "", "", &[empty.clone(), repo.clone()], 18930).unwrap();
        assert_eq!(found.0, whisper.join("whisper-server.exe"));
        assert_eq!(found.1, whisper.join("ggml-base-q5_1.bin"));
        // 首候选命中时不再看后续
        let from_first = resolve_whisper(true, "", "", &[repo.clone(), empty.clone()], 18930).unwrap();
        assert_eq!(from_first.0, whisper.join("whisper-server.exe"));
        let _ = (std::fs::remove_dir_all(&empty), std::fs::remove_dir_all(&repo));
    }

    /// 搭一个临时 sherpa 引擎目录：asr\sherpa\{sherpa-onnx-offline.exe, 模型, 词表}
    fn bundled_sherpa_dir(dir: &std::path::Path, layout: SherpaLayout) -> std::path::PathBuf {
        let sherpa = dir.join("asr").join("sherpa");
        std::fs::create_dir_all(&sherpa).unwrap();
        std::fs::write(sherpa.join("sherpa-onnx-offline.exe"), b"exe").unwrap();
        match layout {
            SherpaLayout::Flat => {
                std::fs::write(sherpa.join("model.int8.onnx"), b"m").unwrap();
                std::fs::write(sherpa.join("tokens.txt"), b"t").unwrap();
            }
            SherpaLayout::Nested => {
                // 用户自行解压出发行包子目录的布局（一层内 *.int8.onnx 命中）
                let sub = sherpa.join("sherpa-onnx-sense-voice-2024-07-17");
                std::fs::create_dir_all(&sub).unwrap();
                std::fs::write(sub.join("model.int8.onnx"), b"m").unwrap();
                std::fs::write(sub.join("tokens.txt"), b"t").unwrap();
            }
            SherpaLayout::NoModel => {}
            SherpaLayout::NoTokens => {
                std::fs::write(sherpa.join("model.int8.onnx"), b"m").unwrap();
            }
        }
        sherpa
    }
    enum SherpaLayout {
        Flat,
        Nested,
        NoModel,
        NoTokens,
    }

    fn resolve_sherpa(
        exe: &str,
        model: &str,
        dirs: &[std::path::PathBuf],
    ) -> Option<super::LocalAsrEngine> {
        resolve_local_asr(
            true,
            super::LocalAsrKind::Sherpa,
            super::meeting_asr_local::SherpaModelKind::SenseVoice,
            exe,
            model,
            dirs,
            18930,
        )
    }

    #[test]
    fn resolve_local_asr_sherpa_flat_layout() {
        let base = std::env::temp_dir().join("crabpad-resolve-sherpa-flat");
        let _ = std::fs::remove_dir_all(&base);
        let sherpa = bundled_sherpa_dir(&base, SherpaLayout::Flat);
        let e = resolve_sherpa("", "", &[base.clone()]).unwrap();
        assert_eq!(e.kind, super::LocalAsrKind::Sherpa);
        assert_eq!(e.exe, sherpa.join("sherpa-onnx-offline.exe"));
        assert_eq!(e.model, sherpa.join("model.int8.onnx"));
        assert_eq!(e.tokens, Some(sherpa.join("tokens.txt")));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_local_asr_sherpa_nested_layout_and_tokens_next_to_model() {
        let base = std::env::temp_dir().join("crabpad-resolve-sherpa-nested");
        let _ = std::fs::remove_dir_all(&base);
        let sherpa = bundled_sherpa_dir(&base, SherpaLayout::Nested);
        let e = resolve_sherpa("", "", &[base.clone()]).unwrap();
        let sub = sherpa.join("sherpa-onnx-sense-voice-2024-07-17");
        assert_eq!(e.model, sub.join("model.int8.onnx"));
        assert_eq!(e.tokens, Some(sub.join("tokens.txt")), "词表跟模型同目录");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_local_asr_sherpa_missing_model_or_tokens_is_none() {
        // 引擎在但无模型 / 有模型无词表 → 均不可用（查下一候选直至 None）
        let base = std::env::temp_dir().join("crabpad-resolve-sherpa-nomodel");
        let _ = std::fs::remove_dir_all(&base);
        bundled_sherpa_dir(&base, SherpaLayout::NoModel);
        assert!(resolve_sherpa("", "", &[base.clone()]).is_none());
        let _ = std::fs::remove_dir_all(&base);
        let base = std::env::temp_dir().join("crabpad-resolve-sherpa-notokens");
        let _ = std::fs::remove_dir_all(&base);
        bundled_sherpa_dir(&base, SherpaLayout::NoTokens);
        assert!(resolve_sherpa("", "", &[base.clone()]).is_none());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_local_asr_sherpa_fire_red_subdir() {
        let base = std::env::temp_dir().join("crabpad-resolve-firered");
        let _ = std::fs::remove_dir_all(&base);
        let sherpa = bundled_sherpa_dir(&base, SherpaLayout::Flat);
        // fire-red 档位只认 asr\sherpaire-red\ 子目录（与 sense-voice 同名防混）
        let fire = sherpa.join("fire-red");
        std::fs::create_dir_all(&fire).unwrap();
        std::fs::write(fire.join("model.int8.onnx"), b"m").unwrap();
        std::fs::write(fire.join("tokens.txt"), b"t").unwrap();
        let e = resolve_local_asr(
            true,
            super::LocalAsrKind::Sherpa,
            super::meeting_asr_local::SherpaModelKind::FireRedCtc,
            "",
            "",
            &[base.clone()],
            18930,
        )
        .unwrap();
        assert_eq!(e.model, fire.join("model.int8.onnx"));
        assert_eq!(e.tokens, Some(fire.join("tokens.txt")));
        assert_eq!(e.decoder, None);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_local_asr_sherpa_qwen3_requires_full_components() {
        let base = std::env::temp_dir().join("crabpad-resolve-qwen3");
        let _ = std::fs::remove_dir_all(&base);
        let sherpa = bundled_sherpa_dir(&base, SherpaLayout::Flat);
        let q = sherpa.join("qwen3-asr");
        std::fs::create_dir_all(&q).unwrap();
        // 组件不全（缺 tokenizer 目录）→ 不可用
        std::fs::write(q.join("encoder.int8.onnx"), b"e").unwrap();
        std::fs::write(q.join("decoder.int8.onnx"), b"d").unwrap();
        std::fs::write(q.join("conv_frontend.onnx"), b"c").unwrap();
        assert!(resolve_local_asr(
            true,
            super::LocalAsrKind::Sherpa,
            super::meeting_asr_local::SherpaModelKind::Qwen3Asr,
            "",
            "",
            &[base.clone()],
            18930,
        )
        .is_none());
        // 补齐 tokenizer 目录 → 全组件解析
        let tok = q.join("tokenizer");
        std::fs::create_dir_all(&tok).unwrap();
        std::fs::write(tok.join("vocab.json"), b"v").unwrap();
        let e = resolve_local_asr(
            true,
            super::LocalAsrKind::Sherpa,
            super::meeting_asr_local::SherpaModelKind::Qwen3Asr,
            "",
            "",
            &[base.clone()],
            18930,
        )
        .unwrap();
        assert_eq!(e.model, q.join("encoder.int8.onnx"));
        assert_eq!(e.tokens, Some(tok.clone()));
        assert_eq!(e.decoder, Some(q.join("decoder.int8.onnx")));
        assert_eq!(e.conv_frontend, Some(q.join("conv_frontend.onnx")));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_local_asr_kind_default_is_whisper() {
        assert_eq!(super::LocalAsrKind::from_setting(""), super::LocalAsrKind::Whisper);
        assert_eq!(super::LocalAsrKind::from_setting("bogus"), super::LocalAsrKind::Whisper);
        assert_eq!(super::LocalAsrKind::from_setting("sherpa"), super::LocalAsrKind::Sherpa);
        assert_eq!(super::LocalAsrKind::Whisper.as_str(), "whisper");
        assert_eq!(super::LocalAsrKind::Sherpa.as_str(), "sherpa");
    }

    #[test]
    fn merge_meeting_settings_whitelist_caps_and_format_guard() {
        let current = super::legacy_meeting_settings_doc();
        let patch = serde_json::json!({
            "asrUrl": "  https://api.example.com/v1  ",
            "asrKey": "sk-123",
            "asrFormat": "bogus",
            "speaker": true,
            "storageDir": "D:/meeting-records",
            "unknownKey": "dropped",
            "local": { "enabled": false, "port": 20000, "exe": "D:/x/whisper-server.exe", "model": "ggml-x.bin", "engine": "sherpa" }
        });
        let next = super::merge_meeting_settings(&current, &patch);
        assert_eq!(next["asrUrl"], "https://api.example.com/v1", "字符串字段须去首尾空白");
        assert_eq!(next["asrKey"], "sk-123");
        assert_eq!(next["asrFormat"], "openai-audio", "非法 asrFormat 保持现值");
        assert_eq!(next["speaker"], true);
        assert_eq!(next["storageDir"], "D:/meeting-records");
        assert!(next.get("unknownKey").is_none());
        assert_eq!(next["local"]["enabled"], false);
        assert_eq!(next["local"]["port"], 20000);
        assert_eq!(next["local"]["engine"], "sherpa");
        // 引擎白名单：非法值保持现值（显式给定现值 whisper，不触全局配置缓存——
        // 该缓存走配置库根 override 全局位，并行测试互踩会污染本断言的数据源）
        let next = super::merge_meeting_settings(
            &serde_json::json!({ "local": { "engine": "whisper" } }),
            &serde_json::json!({ "local": { "engine": "bogus" } }),
        );
        assert_eq!(next["local"]["engine"], "whisper", "非法 engine 不得写入");
        // 端口越界拒绝；长度上限截断
        let next = super::merge_meeting_settings(
            &current,
            &serde_json::json!({ "local": { "port": 99999 }, "asrUrl": "x".repeat(3000) }),
        );
        assert_ne!(next["local"]["port"], 99999);
        assert_eq!(next["asrUrl"].as_str().unwrap().chars().count(), 2048);
    }

    #[test]
    fn sanitize_profile_fields_rejects_blank_name_and_caps_length() {
        assert!(super::sanitize_profile_fields("  ", "", "", "").is_none());
        let (name, org, title, contact) =
            super::sanitize_profile_fields(" 张三 ", " A局 ", " 科长 ", " 138 ").unwrap();
        assert_eq!((name.as_str(), org.as_str(), title.as_str(), contact.as_str()),
            ("张三", "A局", "科长", "138"));
        let long = "长".repeat(200);
        let (name, ..) = super::sanitize_profile_fields(&long, &long, &long, &long).unwrap();
        assert_eq!(name.chars().count(), 64);
    }

    #[test]
    fn meeting_config_db_seed_is_idempotent_and_storage_root_prefers_db_doc() {
        let _guard = super::MEETING_CONFIG_TEST_LOCK.lock().unwrap();
        let base = std::env::temp_dir().join(format!(
            "crabpad-cfg-seed-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&base);
        *super::MEETING_CONFIG_ROOT_OVERRIDE.lock().unwrap() = Some(base.clone());
        // 入口清缓存：其他测试可能已预热 MEETING_SETTINGS（override 读不设防），
        // 不清则 ensure 命中陈旧缓存、读不到本测试播种的 DB 权威值
        *super::MEETING_SETTINGS.lock().unwrap() = None;
        *super::MEETING_CONFIG_DB.lock().unwrap() = None;
        // 预置「老库已播种」场景：DB 已有权威值（asrUrl 不同于 settings.json 假设值）
        let store = crate::db::DbStore::open(&base.join("meeting.sqlite3")).unwrap();
        let doc = super::legacy_meeting_settings_doc();
        let doc = super::merge_meeting_settings(
            &doc,
            &serde_json::json!({ "asrUrl": "https://db/v1", "storageDir": "D:/db-meetings" }),
        );
        store
            .settings_put("meeting", &serde_json::to_string(&doc).unwrap())
            .unwrap();
        drop(store);
        // 装载：读取 DB 权威值，而非重新播种
        assert!(super::ensure_meeting_config_db());
        let loaded = super::meeting_settings_doc();
        assert_eq!(loaded["asrUrl"], "https://db/v1");
        assert_eq!(loaded["storageDir"], "D:/db-meetings");
        assert_eq!(
            super::meeting_storage_root().unwrap(),
            std::path::PathBuf::from("D:/db-meetings"),
            "存储根权威序：配置库 storageDir > settings.json"
        );
        // DB doc storageDir 清空 → settings.json 旧路径回退（缺省 = 数据根\meetings 或 None）
        super::persist_meeting_settings(super::merge_meeting_settings(
            &super::meeting_settings_doc(),
            &serde_json::json!({ "storageDir": "" }),
        ));
        let root = super::meeting_storage_root();
        assert_ne!(root, Some(std::path::PathBuf::from("D:/db-meetings")));
        *super::MEETING_SETTINGS.lock().unwrap() = None;
        *super::MEETING_CONFIG_DB.lock().unwrap() = None;
        *super::MEETING_CONFIG_ROOT_OVERRIDE.lock().unwrap() = None;
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn local_asr_base_dirs_orders_and_dedupes() {
        let repo = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets");
        // 无 exe 目录：仅仓库 assets 一项（开发构建兜底不缺席）
        assert_eq!(super::local_asr_base_dirs(None), vec![repo.clone()]);
        // 常规 exe 目录：exe 同目录优先，仓库 assets 垫底
        let exe = std::env::temp_dir().join("crabpad-base-dirs-exe");
        let dirs = super::local_asr_base_dirs(Some(&exe));
        assert_eq!(dirs, vec![exe.clone(), repo.clone()]);
        // exe_dir 恰为仓库 assets 目录（理论边界）：去重不重入列
        assert_eq!(super::local_asr_base_dirs(Some(&repo)), vec![repo]);
    }

    #[test]
    fn portable_switch_preserves_old_roots_until_meeting_migration_succeeds() {
        let mut settings = Settings::default();
        settings.editor = serde_json::json!({"meetingStorageDir":"D:/old-custom"});
        let old_roots = vec![
            std::path::PathBuf::from("D:/old-custom"),
            std::path::PathBuf::from("D:/old-default/meetings"),
        ];
        let target = std::path::Path::new("E:/CrabPad/Data/meetings");
        super::prepare_portable_meeting_settings(&mut settings, true, target, &old_roots);
        assert_eq!(settings.editor["meetingStorageDir"], target.to_string_lossy().as_ref());
        assert_eq!(settings.meeting_storage_history.len(), 2);
        super::finish_portable_meeting_settings(&mut settings, &[]);
        assert!(settings.meeting_storage_history.is_empty());
        super::prepare_portable_meeting_settings(&mut settings, true, target, &old_roots);
        assert_eq!(settings.meeting_storage_history.len(), 2, "same-value retry is idempotent");
    }

    #[test]
    fn meeting_open_replies_without_self_deadlock() {
        // 回归（P0）：flow_meeting_open 成功路径曾在同一实参列表中多次 MEETING.lock()。
        // std Mutex 不可重入，首个 guard 存活到整条语句结束 → 第二次 lock 自锁死：
        // meeting-open 线程永久挂起、工作台打不开，且 MEETING 被长期占用拖垮后续会议操作。
        // 本测试在独立线程跑成功路径并限时收包——加回重复取锁即超时失败。
        let base = std::env::temp_dir().join(format!(
            "crabpad-open-deadlock-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("meetings");
        let dir = crate::meeting::session_dir(&root, "P", "20260911", "20260911-101000");
        let mut session = crate::meeting::MeetingSession::new(
            "20260911-101000".into(),
            "P".into(),
            "周会".into(),
            vec!["张三".into()],
            1,
        );
        session.chunks_total = 1;
        session.chunks_done = 1;
        crate::meeting::save_session_atomic(&dir, &session).unwrap();

        // 配置锁最先拿：SETTINGS 互换、配置库根 override、缓存清理全部纳入临界区——
        // 锁外触碰共享态会被并行测试（如配置播种测试）读到中间态
        let _cfg_guard = super::MEETING_CONFIG_TEST_LOCK.lock().unwrap();
        let previous = {
            let mut guard = super::SETTINGS.lock().unwrap();
            let previous = guard.clone();
            let mut cfg = guard.take().unwrap_or_default();
            cfg.editor = serde_json::json!({ "meetingStorageDir": root.to_string_lossy() });
            *guard = Some(cfg);
            previous
        };
        let previous_session = super::MEETING.lock().unwrap().take();
        let previous_dir = super::MEETING_DIR.lock().unwrap().take();
        // 会议配置库测试隔离：存储根读取优先走配置库 doc——不隔离会用其他并行
        // 测试留下的缓存/真实临时目录 doc，本测试对 SETTINGS 的编辑将被无视
        let cfg_base = base.join("cfg");
        *super::MEETING_CONFIG_ROOT_OVERRIDE.lock().unwrap() = Some(cfg_base.clone());
        *super::MEETING_SETTINGS.lock().unwrap() = None;
        *super::MEETING_CONFIG_DB.lock().unwrap() = None;

        let reply = std::sync::Arc::new(std::sync::Mutex::new(None::<String>));
        let slot = reply.clone();
        let join = std::thread::spawn(move || {
            let value = super::flow_meeting_open("20260911-101000");
            *slot.lock().unwrap() = Some(value);
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while reply.lock().unwrap().is_none() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let finished = reply.lock().unwrap().is_some();
        if !finished {
            // 自锁死：worker 永久持有 MEETING——detach（绝不 join），且**不得**再碰
            // MEETING（否则测试收尾自身也阻塞）；SETTINGS/MEETING_DIR 与死锁无关，
            // 但为保持测试内不悬挂，直接以断言失败收场（进程退出即回收 detach 线程）。
            std::mem::forget(join);
            *super::SETTINGS.lock().unwrap() = previous;
            panic!("flow_meeting_open 未在限时内回包：疑再次自锁死（重复 MEETING.lock）");
        }
        join.join().unwrap();
        *super::MEETING.lock().unwrap() = previous_session;
        *super::MEETING_DIR.lock().unwrap() = previous_dir;
        *super::SETTINGS.lock().unwrap() = previous;
        *super::MEETING_CONFIG_ROOT_OVERRIDE.lock().unwrap() = None;
        *super::MEETING_SETTINGS.lock().unwrap() = None;
        *super::MEETING_CONFIG_DB.lock().unwrap() = None;
        let _ = std::fs::remove_dir_all(&base);

        let reply = reply.lock().unwrap().clone().unwrap();
        assert!(reply.contains("\"ok\":true"), "open 回包应为成功: {reply}");
        assert!(reply.contains("20260911-101000"), "open 回包应携带会话元数据: {reply}");
    }

    #[test]
    fn meeting_migration_deletes_source_root_despite_globally_open_db_connection() {
        let base = std::env::temp_dir().join(format!(
            "crabpad-migrate-db-release-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let source = base.join("source");
        let target = base.join("target");
        let dir = source.join("P/20260911/20260911-101000");
        let session = crate::meeting::MeetingSession::new(
            "20260911-101000".into(),
            "P".into(),
            "周会".into(),
            vec!["张三".into()],
            1,
        );
        crate::meeting::save_session_atomic(&dir, &session).unwrap();
        std::fs::write(dir.join("notes.md"), "要点").unwrap();

        // 模拟启动期：全局 MEETING_DB 持有指向源根内 history.sqlite3 的打开连接。
        // 回归点：迁移入口必须先置空 MEETING_DB 释放连接——Windows 下未关闭句柄
        // 会阻止源目录重命名/删除，漏释放则源根残留、迁移报错。
        let store = crate::db::DbStore::open(&source.join("history.sqlite3")).unwrap();
        *super::MEETING_DB.lock().unwrap() = Some(store);
        let report = super::migrate_meeting_roots_releasing_db(&[source.clone()], &target);
        assert_eq!(report.sources.len(), 1);
        assert_eq!(report.sources[0].error, None, "迁移不应因打开连接失败");
        assert!(report.sources[0].copied);
        assert!(report.sources[0].deleted);
        assert!(!source.exists(), "持打开连接时源根仍必须被删除");
        assert!(super::MEETING_DB.lock().unwrap().is_none(), "迁移后连接保持释放");
        *super::MEETING_DB.lock().unwrap() = None;
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn archive_boundary_blocks_waiting_chunk_and_finalize_commits() {
        #[derive(Default)]
        struct State {
            file_phase: &'static str,
            db_phase: &'static str,
            memory_phase: &'static str,
            events: Vec<&'static str>,
        }

        let persist = std::sync::Arc::new(std::sync::Mutex::new(()));
        let token = super::MeetingPipelineToken::new(7);
        let state = std::sync::Arc::new(std::sync::Mutex::new(State::default()));
        let boundary = persist.lock().unwrap();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let mut workers = Vec::new();
        for event in ["chunkDone", "transcript", "done", "error"] {
            let persist = persist.clone();
            let token = token.clone();
            let state = state.clone();
            let ready_tx = ready_tx.clone();
            workers.push(std::thread::spawn(move || {
                ready_tx.send(()).unwrap();
                super::pipeline_commit(&persist, &token, || {
                    let mut state = state.lock().unwrap();
                    state.file_phase = "recording";
                    state.db_phase = "recording";
                    state.memory_phase = "recording";
                    state.events.push(event);
                });
            }));
        }
        for _ in 0..4 {
            ready_rx.recv().unwrap();
        }

        let archive = {
            let persist = persist.clone();
            let token = token.clone();
            let state = state.clone();
            std::thread::spawn(move || {
                super::archive_commit(&persist, &[token], || {
                    let mut state = state.lock().unwrap();
                    state.file_phase = "cancelled";
                    state.db_phase = "cancelled";
                    state.memory_phase = "cancelled";
                    state.events.push("cancelled");
                });
            })
        };
        while token.allows(token.generation) {
            std::thread::yield_now();
        }
        drop(boundary);
        archive.join().unwrap();
        for worker in workers {
            worker.join().unwrap();
        }

        let state = state.lock().unwrap();
        assert_eq!(state.file_phase, "cancelled");
        assert_eq!(state.db_phase, "cancelled");
        assert_eq!(state.memory_phase, "cancelled");
        assert_eq!(state.events, vec!["cancelled"]);
    }

    #[test]
    fn pipeline_sender_closes_for_capture_end_device_lost_and_asr_only() {
        for exit in [
            super::CapturePipelineExit::Ended,
            super::CapturePipelineExit::DeviceLost,
            super::CapturePipelineExit::CaptureDisconnected,
        ] {
            let (tx, rx) = std::sync::mpsc::channel::<u8>();
            let sender = super::PipelineSender::new(tx);
            super::close_sender_for_capture_exit(exit, &sender);
            assert!(
                rx.recv().is_err(),
                "capture exit {exit:?} must close ASR input"
            );
        }

        let (tx, rx) = std::sync::mpsc::channel::<u8>();
        let sender = super::PipelineSender::new(tx);
        sender.send(1).unwrap();
        super::close_sender_for_asr_only(&sender);
        assert_eq!(rx.recv().unwrap(), 1);
        assert!(
            rx.recv().is_err(),
            "ASR-only recovery must close after enqueue"
        );
    }

    #[test]
    fn pipeline_cancellation_token_invalidates_only_its_generation() {
        let first = super::MeetingPipelineToken::new(41);
        let second = super::MeetingPipelineToken::new(42);
        assert!(first.allows(41));
        assert!(second.allows(42));
        first.cancel();
        assert!(!first.allows(41));
        assert!(
            second.allows(42),
            "cancelling residue must not stop current pipeline"
        );
        assert!(
            !second.allows(41),
            "a generation cannot write another meeting"
        );
    }

    #[test]
    fn record_on_failure_is_reported_on_reply_and_event_channels() {
        let (reply_error, event_error) = super::record_start_failure("麦克风不可用");
        assert_eq!(reply_error, "麦克风不可用");
        assert_eq!(event_error, serde_json::json!({ "error": "麦克风不可用" }));
    }

    #[test]
    fn draft_only_does_not_allow_recording_pipeline() {
        assert!(!crate::meeting::can_start_recording_pipeline(
            crate::meeting::Phase::Draft
        ));
        assert!(crate::meeting::can_start_recording_pipeline(
            crate::meeting::Phase::Recording
        ));
    }

    #[test]
    fn meeting_recordings_are_sorted_and_ignore_unrelated_files() {
        let dir = std::env::temp_dir().join(format!("crabpad_recordings_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("chunk-010.wav"), b"x").unwrap();
        std::fs::write(dir.join("chunk-002.wav"), b"x").unwrap();
        std::fs::write(dir.join("notes.md"), b"x").unwrap();
        // 合并产物不是切片： recordings 枚举/切片账目不受「总录音回放」影响
        std::fs::write(dir.join(crate::meeting::FULL_RECORDING_NAME), b"x").unwrap();
        assert_eq!(
            super::meeting_recordings(&dir),
            vec!["chunk-002.wav", "chunk-010.wav"]
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}

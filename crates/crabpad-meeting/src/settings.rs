use crate::asr;
use serde_json::{json, Value};
use std::path::Path;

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

//! 同步 HTTP 封装（P7-M2，设计规格 §3.1）：ureq 直连（rustls），ASR/LLM 共用。
//! - post_json：JSON POST（M3 LLM 双源总结用，M2 先落骨架）
//! - post_multipart：multipart/form-data 上传（openai-audio /audio/transcriptions）
//! - asr_transcribe：ASR 适配层——settings meeting.asrFormat 分派请求模板；
//!   openai-audio 首期实现，其余枚举留扩展位。密钥仅进请求头，不进日志。
//! - llm_summarize：LLM 适配层（M3）——openai 兼容 /chat/completions 首期直连；
//!   deepseek/qwen/doubao 等均兼容该协议，格式枚举分派留扩展位。
//!
//! 纯函数（multipart 构造/URL 拼接/响应文本提取）可测；网络函数失败一律
//! Err(String)（含 HTTP 状态码 + 响应体截断），由调用方决定重试与落盘。

use serde_json::Value;

/// ASR 请求配置（editor.meeting 子树镜像，main.rs 装配）
#[derive(Clone, Debug, Default)]
pub(crate) struct AsrConfig {
    /// 服务根地址（如 https://api.example.com/v1；尾部斜杠容忍）
    pub url: String,
    /// API 密钥（Bearer 头；仅进请求，不进日志）
    pub key: String,
    /// 请求模板枚举（首期 openai-audio）
    pub format: String,
    /// openai-audio 模型名（缺省 whisper-1）
    pub model: String,
    /// 识别语言（"auto"/"" = 自动检测；"zh"/"en" 显式钉死——短切片逐片 auto
    /// 误检的防护，设置 asrLang 贯通云端与本地 whisper spawn -l）
    pub language: String,
}

/// 单次请求超时（60s 音频切片的转写余量）
const TIMEOUT_SECS: u64 = 120;
/// LLM 纪要生成超时（长会议双源 prompt 生成慢，独立于 ASR）
const LLM_TIMEOUT_SECS: u64 = 240;

/// LLM 请求配置（editor.meeting 子树 llm* 字段镜像，main.rs 装配）
#[derive(Clone, Debug, Default)]
pub(crate) struct LlmConfig {
    /// 服务根地址（如 https://api.example.com/v1；尾部斜杠容忍）
    pub url: String,
    /// API 密钥（Bearer 头；仅进请求，不进日志）
    pub key: String,
    /// 模型名（LLM 无业界缺省值，必须显式填写）
    pub model: String,
}

/// JSON POST（LLM 专用：240s 超时）→ 解析 JSON 响应
pub(crate) fn post_json(url: &str, key: &str, body: &Value) -> Result<Value, String> {
    post_json_with_timeout(url, key, body, LLM_TIMEOUT_SECS)
}

/// JSON POST（自定义超时：段级翻译等交互式调用用短超时，不占 240s 总结预算）
pub(crate) fn post_json_with_timeout(
    url: &str,
    key: &str,
    body: &Value,
    timeout_secs: u64,
) -> Result<Value, String> {
    let agent = ureq::AgentBuilder::new()
        .timeout(std::time::Duration::from_secs(timeout_secs))
        .build();
    let resp = agent
        .post(url)
        .set("Authorization", &format!("Bearer {key}"))
        .set("Content-Type", "application/json")
        .send_string(&body.to_string())
        .map_err(http_err_msg)?;
    resp.into_json::<Value>().map_err(|e| format!("响应 JSON 解析失败: {e}"))
}

/// multipart/form-data 上传 → 解析 JSON 响应（body 由 build_multipart 构造）
pub(crate) fn post_multipart(
    url: &str,
    key: &str,
    boundary: &str,
    body: Vec<u8>,
) -> Result<Value, String> {
    let agent = ureq::AgentBuilder::new()
        .timeout(std::time::Duration::from_secs(TIMEOUT_SECS))
        .build();
    let resp = agent
        .post(url)
        .set("Authorization", &format!("Bearer {key}"))
        .set("Content-Type", &format!("multipart/form-data; boundary={boundary}"))
        .send(body.as_slice())
        .map_err(http_err_msg)?;
    resp.into_json::<Value>().map_err(|e| format!("响应 JSON 解析失败: {e}"))
}

/// ureq 错误 → 用户可读信息（仅 HTTP 状态；服务错误体和 URL 可能回显密钥，不向 UI/落盘传播）
fn http_err_msg(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(code, _) => format!("HTTP {code}（请检查服务地址、模型与授权）"),
        ureq::Error::Transport(_) => "网络请求失败（请检查连接、证书与服务地址）".to_string(),
    }
}

/// multipart/form-data 请求体构造（RFC 7578）：普通字段在前、文件字段殿后（无结尾 CRLF
/// 由本函数补齐终止行）。boundary 须保证不出现在载荷中（调用方用 random_boundary）
pub(crate) fn build_multipart(
    boundary: &str,
    fields: &[(&str, &str)],
    file_field: &str,
    file_name: &str,
    file_bytes: &[u8],
) -> Vec<u8> {
    let mut body = Vec::new();
    for (name, value) in fields {
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        body.extend_from_slice(format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n").as_bytes());
        body.extend_from_slice(value.as_bytes());
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(
        format!(
            "Content-Disposition: form-data; name=\"{file_field}\"; filename=\"{file_name}\"\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(b"Content-Type: application/octet-stream\r\n\r\n");
    body.extend_from_slice(file_bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

/// 随机 boundary（hex 24 位；crypto 非安全场景，进程内熵足够防撞）
pub(crate) fn random_boundary() -> String {
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let v = (t ^ ((std::process::id() as u128) << 96)) & ((1u128 << 96) - 1);
    format!("crabpad{v:024x}")
}

/// ASR 服务地址拼接：根地址 + /audio/transcriptions（尾部斜杠容忍）
pub(crate) fn asr_endpoint(root: &str) -> String {
    let root = root.trim_end_matches('/');
    format!("{root}/audio/transcriptions")
}

/// openai-audio multipart 普通字段（纯函数）：language 非 auto/空时显式携带
pub(crate) fn openai_multipart_fields(model: &str, language: &str) -> Vec<(String, String)> {
    let mut fields = vec![("model".to_string(), model.to_string())];
    let lang = language.trim();
    if !lang.is_empty() && lang != "auto" {
        fields.push(("language".to_string(), lang.to_string()));
    }
    fields
}

/// ASR 转写（适配层，设计 §3.3）：按 asrFormat 分派请求模板。
/// 成功返回转写全文（openai-audio 取 resp.text）；失败 Err（调用方重试/标记段落）。
/// 云端说话人分离（speaker 开关）为厂商方言，openai-audio 无标准参数——响应若带
/// segments[].speaker 也不作拆分，整段返回，M3 确认整理阶段可改名。
pub(crate) fn asr_transcribe(cfg: &AsrConfig, wav: &[u8], file_name: &str) -> Result<String, String> {
    if cfg.url.trim().is_empty() {
        return Err("ASR 未配置（设置 → 会议纪要，填写服务地址与密钥）".to_string());
    }
    match cfg.format.as_str() {
        "openai-audio" => {
            let model = if cfg.model.trim().is_empty() { "whisper-1" } else { cfg.model.trim() };
            let fields = openai_multipart_fields(model, &cfg.language);
            let refs: Vec<(&str, &str)> = fields.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
            let boundary = random_boundary();
            let body = build_multipart(&boundary, &refs, "file", file_name, wav);
            let resp = post_multipart(&asr_endpoint(&cfg.url), &cfg.key, &boundary, body)?;
            Ok(resp
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_string())
        }
        "whisper-cpp" => {
            // whisper.cpp server /inference（本地引擎）：multipart file + json 响应
            let boundary = random_boundary();
            let body = build_multipart(&boundary, &[], "file", file_name, wav);
            let resp = post_multipart(
                &format!("{}/inference", cfg.url.trim().trim_end_matches('/')),
                &cfg.key,
                &boundary,
                body,
            )?;
            Ok(resp
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_string())
        }
        other => Err(format!("不支持的 asrFormat: {other}")),
    }
}

/// LLM 服务地址拼接：根地址 + /chat/completions（尾部斜杠容忍）
pub(crate) fn llm_endpoint(root: &str) -> String {
    let root = root.trim_end_matches('/');
    format!("{root}/chat/completions")
}

/// chat/completions 请求体构造（纯函数）：单 user 消息携带完整 prompt
pub(crate) fn build_chat_body(model: &str, prompt: &str) -> Value {
    serde_json::json!({
        "model": model,
        "messages": [ { "role": "user", "content": prompt } ],
    })
}

/// LLM 纪要生成（适配层，设计 §6）：未配置（url/model 任一为空）直接拒绝不发请求；
/// 成功返回生成全文（choices[0].message.content，trimmed）；失败 Err（调用方重试）。
pub(crate) fn llm_summarize(cfg: &LlmConfig, prompt: &str) -> Result<String, String> {
    if cfg.url.trim().is_empty() || cfg.model.trim().is_empty() {
        return Err("LLM 未配置（设置 → 会议纪要，填写服务地址与模型名）".to_string());
    }
    let resp = post_json(&llm_endpoint(cfg.url.trim()), &cfg.key, &build_chat_body(cfg.model.trim(), prompt))?;
    extract_summary(&resp)
}

/// LLM 段级翻译（适配层）：未配置直接拒绝；60s 短超时（交互式按钮，不等总结预算）
pub(crate) fn llm_translate(cfg: &LlmConfig, prompt: &str) -> Result<String, String> {
    if cfg.url.trim().is_empty() || cfg.model.trim().is_empty() {
        return Err("LLM 未配置（设置 → 会议纪要，填写服务地址与模型名）".to_string());
    }
    let resp = post_json_with_timeout(
        &llm_endpoint(cfg.url.trim()),
        &cfg.key,
        &build_chat_body(cfg.model.trim(), prompt),
        60,
    )?;
    extract_summary(&resp)
}

fn extract_summary(resp: &Value) -> Result<String, String> {
    resp.get("choices")
        .and_then(|c| c.get(0))
        .and_then(|c| c.get("message"))
        .and_then(|m| m.get("content"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .ok_or_else(|| "响应缺少 choices[0].message.content".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whisper_cpp_unconfigured_rejects_without_request() {
        let cfg = AsrConfig {
            url: String::new(),
            key: String::new(),
            format: "whisper-cpp".to_string(),
            model: String::new(),
            language: String::new(),
        };
        let err = asr_transcribe(&cfg, b"x", "a.wav").unwrap_err();
        assert!(err.contains("ASR 未配置"), "空 url 走统一未配置拒绝");
    }

    #[test]
    fn empty_summary_is_rejected() {
        assert!(extract_summary(&serde_json::json!({"choices":[{"message":{"content":"  "}}]})).is_err());
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let worker = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0; 8192];
            stream.read(&mut buf).unwrap();
            let body = r#"{"choices":[{"message":{"content":"   "}}]}"#;
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).unwrap();
        });
        let cfg = LlmConfig { url, key: String::new(), model: "mock".into() };
        assert!(llm_summarize(&cfg, "synthetic").is_err());
        worker.join().unwrap();
    }

    #[test]
    fn multipart_exact_bytes() {
        let body = build_multipart(
            "BND",
            &[("model", "whisper-1")],
            "file",
            "chunk-001.wav",
            &[0x01, 0x02, 0x03],
        );
        let text = String::from_utf8(body).unwrap();
        assert_eq!(
            text,
            "--BND\r\n\
             Content-Disposition: form-data; name=\"model\"\r\n\r\n\
             whisper-1\r\n\
             --BND\r\n\
             Content-Disposition: form-data; name=\"file\"; filename=\"chunk-001.wav\"\r\n\
             Content-Type: application/octet-stream\r\n\r\n\
             \u{1}\u{2}\u{3}\r\n\
             --BND--\r\n"
        );
    }

    #[test]
    fn multipart_multiple_fields_order_kept() {
        let body = build_multipart(
            "B",
            &[("a", "1"), ("b", "2")],
            "f",
            "x.bin",
            &[],
        );
        let text = String::from_utf8(body).unwrap();
        assert!(text.contains("name=\"a\"\r\n\r\n1\r\n"));
        assert!(text.contains("name=\"b\"\r\n\r\n2\r\n"));
        // 普通字段在前、文件字段殿后
        let file_pos = text.find("filename=").unwrap();
        assert!(text.find("name=\"b\"").unwrap() < file_pos);
    }

    #[test]
    fn random_boundary_shape_and_uniqueness() {
        let a = random_boundary();
        let b = random_boundary();
        assert!(a.starts_with("crabpad"));
        assert_eq!(a.len(), 7 + 24);
        assert_ne!(a, b, "连续两次生成不重复");
    }

    #[test]
    fn asr_endpoint_trailing_slash_tolerant() {
        assert_eq!(asr_endpoint("https://api.x.com/v1"), "https://api.x.com/v1/audio/transcriptions");
        assert_eq!(asr_endpoint("https://api.x.com/v1/"), "https://api.x.com/v1/audio/transcriptions");
    }

    #[test]
    fn asr_transcribe_requires_config() {
        let cfg = AsrConfig::default();
        assert!(asr_transcribe(&cfg, b"x", "a.wav").is_err(), "未配置直接拒绝，不发网络请求");
        assert!(asr_transcribe(&cfg, b"x", "a.wav").unwrap_err().contains("ASR 未配置"));
    }

    #[test]
    fn asr_transcribe_rejects_unknown_format() {
        let cfg = AsrConfig {
            url: "https://api.x.com/v1".into(),
            key: "k".into(),
            format: "paraformer".into(),
            model: String::new(),
            language: String::new(),
        };
        // paraformer 留扩展位：配置齐全也不发请求，格式分派直接拒绝
        assert!(asr_transcribe(&cfg, b"x", "a.wav").unwrap_err().contains("不支持"));
    }

    #[test]
    fn openai_language_field_only_when_pinned() {
        // auto/空 = 不携带 language（服务端自动检测）；zh/en 显式钉死
        assert_eq!(
            openai_multipart_fields("whisper-1", "auto"),
            vec![("model".to_string(), "whisper-1".to_string())]
        );
        assert_eq!(
            openai_multipart_fields("whisper-1", ""),
            vec![("model".to_string(), "whisper-1".to_string())]
        );
        assert_eq!(
            openai_multipart_fields("whisper-1", "zh"),
            vec![
                ("model".to_string(), "whisper-1".to_string()),
                ("language".to_string(), "zh".to_string())
            ]
        );
    }

    /* ---------- P7-M3：LLM 适配层 ---------- */

    #[test]
    fn llm_endpoint_trailing_slash_tolerant() {
        assert_eq!(llm_endpoint("https://api.x.com/v1"), "https://api.x.com/v1/chat/completions");
        assert_eq!(llm_endpoint("https://api.x.com/v1/"), "https://api.x.com/v1/chat/completions");
    }

    #[test]
    fn chat_body_single_user_message() {
        let body = build_chat_body("deepseek-chat", "整理这份纪要");
        assert_eq!(body["model"], "deepseek-chat");
        assert_eq!(body["messages"].as_array().unwrap().len(), 1);
        assert_eq!(body["messages"][0]["role"], "user");
        assert_eq!(body["messages"][0]["content"], "整理这份纪要");
    }

    #[test]
    fn llm_summarize_requires_config() {
        // url 与 model 任一为空 → 拒绝，不发网络请求
        let empty = LlmConfig::default();
        assert!(llm_summarize(&empty, "p").is_err());
        assert!(llm_summarize(&empty, "p").unwrap_err().contains("LLM 未配置"));
        let no_model = LlmConfig { url: "https://api.x.com/v1".into(), ..Default::default() };
        assert!(llm_summarize(&no_model, "p").unwrap_err().contains("LLM 未配置"));
        let no_url = LlmConfig { model: "gpt-4o".into(), ..Default::default() };
        assert!(llm_summarize(&no_url, "p").unwrap_err().contains("LLM 未配置"));
    }

    #[test]
    fn llm_content_extraction_shape() {
        // 响应形状缺失 → 明确错误（不发真实网络，仅验证提取逻辑的载荷形状）
        let missing = serde_json::json!({ "choices": [ { "message": {} } ] });
        assert!(missing.get("choices").and_then(|c| c.get(0)).and_then(|c| c.get("message"))
            .and_then(|m| m.get("content")).and_then(Value::as_str).is_none());
    }
}

//! 会议 LLM 客户端：OpenAI 兼容 /chat/completions，Windows 系统 WinHTTP。
//! 只在用户明确请求翻译/纪要时联网；密钥只写请求头，不进错误与日志。

use serde_json::{json, Value};
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;

#[derive(Clone, Debug, Default)]
pub struct LlmConfig {
    pub url: String,
    pub key: String,
    pub model: String,
}

pub const NO_LLM: &str = "LLM 未配置（设置 → 会议纪要，填写服务地址与模型名）";

fn mmss(seconds: i64) -> String {
    let s = seconds.max(0);
    format!("{:02}:{:02}", s / 60, s % 60)
}

pub fn configured(cfg: &LlmConfig) -> bool {
    !cfg.url.trim().is_empty() && !cfg.model.trim().is_empty()
}

pub fn endpoint(root: &str) -> String {
    format!("{}/chat/completions", root.trim_end_matches('/'))
}

pub fn clamp_prompt_text(input: &str, max_chars: usize) -> String {
    let total = input.chars().count();
    if total <= max_chars { return input.to_string(); }
    let head = max_chars * 2 / 3;
    let tail = max_chars - head;
    let a: String = input.chars().take(head).collect();
    let b: String = input.chars().skip(total - tail).collect();
    format!("{a}\n\n……（中间省略约 {} 字，完整原文见会话目录）……\n\n{b}", total - max_chars)
}

pub fn translate_prompt(text: &str, target: &str) -> String {
    let target = if target == "en" { "英文" } else { "简体中文" };
    format!("你是会议转写翻译助手。请把下面的会议发言转写文本翻译成{target}，只输出译文本身，不要任何解释、引号或前后缀；保留人名、数字与专有名词；口语语序可适当理顺：\n\n{}", clamp_prompt_text(text, 8_000))
}

pub fn transcript_plain(s: &crate::meeting::MeetingSession) -> String {
    let mut out = String::new();
    for p in &s.transcripts {
        if p.text.is_empty() { continue; }
        out.push_str(&format!("> [{}] {}: {}\n", mmss(p.t0), if p.speaker.is_empty() { "?" } else { &p.speaker }, p.text));
    }
    if out.is_empty() { out.push_str("（本次会议无转写内容）\n"); }
    out
}

pub fn minutes_prompt(s: &crate::meeting::MeetingSession, notes: &str, normalize: bool) -> String {
    let notes = clamp_prompt_text(notes, 20_000);
    let transcript = clamp_prompt_text(&transcript_plain(s), 60_000);
    let people = if s.participants.is_empty() { "（未填写）".into() } else { s.participants.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join("、") };
    let title = if s.title.trim().is_empty() { format!("{}会议", s.project) } else { s.title.trim().into() };
    let rule = if normalize { "（语言规范：方言或外语整理为规范普通话书面语；人名、机构名、专有名词与时间戳原样保留。附录 B 仍放转写原文）\n" } else { "" };
    format!("你是专业的会议纪要整理助手。请把下面两份原始材料整理成结构化会议纪要，严格按以下 Markdown 结构输出（不要输出结构之外的说明）：\n\n# 会议标题\n- 时间：（会议时间与时长）\n- 参会人：……\n## 一、议题与讨论\n（正文优先采纳手工记录，转写用于补充；关键结论标注说话人与时间戳）\n## 二、会议结论\n（没有明确结论须如实写明）\n## 三、待办事项\n（Markdown 表格：事项、责任人、期限）\n## 附录 A：手工记录原文\n## 附录 B：转写原文\n\n{rule}【会议信息】\n主题：{title}\n项目：{}\n参会人：{people}\n\n【手工记录】\n{}\n\n【转写原文】\n{transcript}", s.project, if notes.trim().is_empty() { "（手工记录为空）" } else { notes.trim() })
}

pub fn complete_minutes(s: &crate::meeting::MeetingSession, notes: &str, llm: &str) -> String {
    let mut body = String::new();
    for line in llm.lines() {
        if line.trim_start().starts_with("## 附录") { break; }
        if line.starts_with("# ") && body.trim().is_empty() { continue; }
        body.push_str(line); body.push('\n');
    }
    let body = body.trim();
    let title = if s.title.trim().is_empty() { format!("{}会议", s.project) } else { s.title.trim().into() };
    let people = if s.participants.is_empty() { "（未填写）".into() } else { s.participants.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join("、") };
    let notes = if notes.trim().is_empty() { "（本次会议无手工记录）" } else { notes.trim() };
    format!("# {title}\n- 会议：{}\n- 参会人：{people}\n\n{}\n\n## 附录 A：手工记录原文\n\n{notes}\n\n## 附录 B：转写原文\n\n{}", s.id, if body.is_empty() { "（本次未生成有效纪要正文）" } else { body }, transcript_plain(s))
}

pub fn extract_text(resp: &Value) -> Result<String, String> {
    resp.pointer("/choices/0/message/content").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).ok_or_else(|| "响应缺少 choices[0].message.content".into())
}

#[link(name = "winhttp")]
unsafe extern "system" {
    fn WinHttpOpen(agent: *const u16, access: u32, proxy: *const u16, bypass: *const u16, flags: u32) -> *mut c_void;
    fn WinHttpConnect(session: *mut c_void, host: *const u16, port: u16, reserved: u32) -> *mut c_void;
    fn WinHttpOpenRequest(connect: *mut c_void, verb: *const u16, path: *const u16, version: *const u16, referer: *const u16, types: *const *const u16, flags: u32) -> *mut c_void;
    fn WinHttpSetTimeouts(handle: *mut c_void, resolve: i32, connect: i32, send: i32, receive: i32) -> i32;
    fn WinHttpSendRequest(request: *mut c_void, headers: *const u16, header_len: u32, data: *const c_void, data_len: u32, total_len: u32, context: usize) -> i32;
    fn WinHttpReceiveResponse(request: *mut c_void, reserved: *mut c_void) -> i32;
    fn WinHttpQueryHeaders(request: *mut c_void, info: u32, name: *const u16, buffer: *mut c_void, len: *mut u32, index: *mut u32) -> i32;
    fn WinHttpReadData(request: *mut c_void, buffer: *mut c_void, len: u32, read: *mut u32) -> i32;
    fn WinHttpCloseHandle(handle: *mut c_void) -> i32;
}
const HTTPS: u32 = 0x0080_0000;
const STATUS_CODE: u32 = 19;
const WINHTTP_HEADER_NAME_BY_INDEX: *const u16 = std::ptr::null();
struct HttpHandle(*mut c_void);
impl Drop for HttpHandle { fn drop(&mut self) { unsafe { WinHttpCloseHandle(self.0); } } }

fn wide(s: &str) -> Vec<u16> { std::ffi::OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect() }
fn win32_error(op: &str) -> String { format!("{op}失败（Win32 error {}）", std::io::Error::last_os_error().raw_os_error().unwrap_or(0)) }

fn post_json(endpoint: &str, cfg: &LlmConfig, body: &Value, timeout_ms: i32) -> Result<Value, String> {
    // 生产路径只认 https：会议内容不得经明文链路外发
    let parsed = parse_endpoint(endpoint, false)?;
    send(parsed, cfg, body, timeout_ms, false)
}

/// 端点解析（scheme/host/port/path）。`allow_loopback_http` 只由测试入口置真，
/// 且仍限定 loopback —— 不为测试放宽生产约束。
fn parse_endpoint(endpoint: &str, allow_loopback_http: bool) -> Result<(bool, String, u16, String), String> {
    let (secure, rest) = if let Some(rest) = endpoint.strip_prefix("https://") {
        (true, rest)
    } else if let Some(rest) = endpoint.strip_prefix("http://") {
        (false, rest)
    } else {
        return Err("LLM 服务地址必须使用 https://（明文 HTTP 不发送会议内容）".into());
    };
    let (authority, path) = rest
        .split_once('/')
        .map(|(a, p)| (a, format!("/{p}")))
        .unwrap_or((rest, "/".into()));
    if authority.is_empty() || authority.contains('@') {
        return Err("LLM 服务地址无效".into());
    }
    let (host, port) = authority
        .rsplit_once(':')
        .and_then(|(h, p)| p.parse::<u16>().ok().map(|n| (h, n)))
        .unwrap_or((authority, if secure { 443 } else { 80 }));
    if host.is_empty() {
        return Err("LLM 服务地址无效".into());
    }
    if !secure {
        let loopback = host.eq_ignore_ascii_case("localhost")
            || host == "127.0.0.1"
            || host == "::1";
        if !(allow_loopback_http && loopback) {
            return Err("LLM 服务地址必须使用 https://（明文 HTTP 不发送会议内容）".into());
        }
    }
    Ok((secure, host.to_string(), port, path))
}

fn send(
    (secure, host, port, path): (bool, String, u16, String),
    cfg: &LlmConfig,
    body: &Value,
    timeout_ms: i32,
    no_proxy: bool,
) -> Result<Value, String> {
    let access = if no_proxy { 1 } else { 0 }; // 0=DEFAULT_PROXY 1=NO_PROXY
    let agent = HttpHandle(unsafe { WinHttpOpen(wide("CrabPad/1.0").as_ptr(), access, std::ptr::null(), std::ptr::null(), 0) });
    if agent.0.is_null() { return Err(win32_error("创建网络会话")); }
    let connect = HttpHandle(unsafe { WinHttpConnect(agent.0, wide(&host).as_ptr(), port, 0) });
    if connect.0.is_null() { return Err(win32_error("连接 LLM 服务")); }
    let flags = if secure { HTTPS } else { 0 };
    let request = HttpHandle(unsafe { WinHttpOpenRequest(connect.0, wide("POST").as_ptr(), wide(&path).as_ptr(), std::ptr::null(), std::ptr::null(), std::ptr::null(), flags) });
    if request.0.is_null() { return Err(win32_error("创建 LLM 请求")); }
    unsafe { WinHttpSetTimeouts(request.0, timeout_ms, timeout_ms, timeout_ms, timeout_ms); }
    let auth = if cfg.key.is_empty() { String::new() } else { format!("Authorization: Bearer {}\r\n", cfg.key) };
    let headers = wide(&format!("Content-Type: application/json; charset=utf-8\r\n{auth}"));
    let payload = body.to_string();
    let ok = unsafe { WinHttpSendRequest(request.0, headers.as_ptr(), u32::MAX, payload.as_ptr().cast(), payload.len() as u32, payload.len() as u32, 0) };
    if ok == 0 { return Err(win32_error("发送 LLM 请求")); }
    if unsafe { WinHttpReceiveResponse(request.0, std::ptr::null_mut()) } == 0 { return Err(win32_error("接收 LLM 响应")); }
    let mut status = [0u16; 16];
    let mut len = (status.len() * 2) as u32;
    if unsafe { WinHttpQueryHeaders(request.0, STATUS_CODE, WINHTTP_HEADER_NAME_BY_INDEX, status.as_mut_ptr().cast(), &mut len, std::ptr::null_mut()) } == 0 { return Err(win32_error("读取 LLM 状态码")); }
    let status = String::from_utf16_lossy(&status).trim_matches('\0').parse::<u16>().unwrap_or(0);
    let mut bytes = Vec::new();
    loop {
        let mut buf = [0u8; 16 * 1024];
        let mut read = 0u32;
        if unsafe { WinHttpReadData(request.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut read) } == 0 { return Err(win32_error("读取 LLM 响应")); }
        if read == 0 { break; }
        bytes.extend_from_slice(&buf[..read as usize]);
        if bytes.len() > 8 * 1024 * 1024 { return Err("LLM 响应超过 8MiB 上限".into()); }
    }
    if !(200..300).contains(&status) { return Err(format!("LLM HTTP {status}（请检查服务地址、模型与授权）")); }
    serde_json::from_slice(&bytes).map_err(|e| format!("LLM 响应 JSON 解析失败: {e}"))
}

/// 测试专用入口：允许 loopback 明文 HTTP（生产入口仍只认 https）。
#[cfg(test)]
pub(crate) fn post_for_test(
    endpoint: &str,
    cfg: &LlmConfig,
    body: &Value,
    timeout_ms: i32,
) -> Result<Value, String> {
    let parsed = parse_endpoint(endpoint, true)?;
    send(parsed, cfg, body, timeout_ms, true)
}

pub fn translate(cfg: &LlmConfig, text: &str, target: &str) -> Result<String, String> {
    if !configured(cfg) { return Err(NO_LLM.into()); }
    let body = json!({"model": cfg.model.trim(), "messages": [{"role": "user", "content": translate_prompt(text, target)}]});
    extract_text(&post_json(&endpoint(cfg.url.trim()), cfg, &body, 60_000)?)
}

pub fn summarize(cfg: &LlmConfig, prompt: &str) -> Result<String, String> {
    if !configured(cfg) { return Err(NO_LLM.into()); }
    let body = json!({"model": cfg.model.trim(), "messages": [{"role": "user", "content": prompt}]});
    extract_text(&post_json(&endpoint(cfg.url.trim()), cfg, &body, 240_000)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn endpoint_and_translation_prompt_keep_source_separate() {
        assert_eq!(endpoint("https://example.test/v1/"), "https://example.test/v1/chat/completions");
        let prompt = translate_prompt("你好", "en");
        assert!(prompt.contains("英文") && prompt.contains("你好"));
        assert!(!configured(&LlmConfig::default()));
    }
    #[test]
    fn extract_requires_nonempty_content() {
        assert_eq!(extract_text(&json!({"choices": [{"message": {"content": " Hello "}}]})).unwrap(), "Hello");
        assert!(extract_text(&json!({"choices": []})).is_err());
    }

    /// 生产端点只认 https；明文 HTTP 仅 loopback 且仅测试入口放行。
    /// 这条锁防「为了跑测试把生产约束放宽」——那会让会议内容经明文外发。
    #[test]
    fn plaintext_http_is_refused_outside_loopback_tests() {
        assert!(parse_endpoint("http://example.test/v1", false).is_err());
        assert!(parse_endpoint("http://127.0.0.1:9/v1", false).is_err());
        assert!(parse_endpoint("http://localhost:9/v1", true).is_ok());
        assert!(parse_endpoint("http://127.0.0.1:9/v1", true).is_ok());
        // loopback 白名单不放行任意内网主机（10.x 同样会泄露会议内容）
        assert!(parse_endpoint("http://10.0.0.5:9/v1", true).is_err());
        assert!(parse_endpoint("ftp://example.test/v1", true).is_err());
        let (secure, host, port, path) = parse_endpoint("https://api.example.test/v1", false).unwrap();
        assert!(secure);
        assert_eq!((host.as_str(), port, path.as_str()), ("api.example.test", 443, "/v1"));
        let (secure, _, port, _) = parse_endpoint("https://api.example.test:8443/v1", false).unwrap();
        assert!(secure);
        assert_eq!(port, 8443);
    }

    /// 真起一个 loopback HTTP 服务收请求：验证成功解析、Authorization 头可用、
    /// HTTP 错误归因只带状态码（不回显响应体）。会议内容不离开本机。
    #[test]
    fn loopback_server_round_trip_and_http_error() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        fn serve_once(
            status: &'static str,
            body: &'static str,
            auth_seen: std::sync::Arc<std::sync::Mutex<String>>,
        ) -> std::net::SocketAddr {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            std::thread::spawn(move || {
                if let Ok((mut sock, _)) = listener.accept() {
                    let mut buf = [0u8; 8192];
                    let n = sock.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                    let auth = req
                        .lines()
                        .find(|l| l.to_ascii_lowercase().starts_with("authorization:"))
                        .unwrap_or("")
                        .to_string();
                    *auth_seen.lock().unwrap() = auth;
                    let resp = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = sock.write_all(resp.as_bytes());
                }
            });
            addr
        }

        let seen = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let addr = serve_once(
            "200 OK",
            r#"{"choices":[{"message":{"content":"The quick brown fox"}}]}"#,
            seen.clone(),
        );
        let cfg = LlmConfig {
            url: format!("http://{addr}/v1"),
            key: "test-key-not-real".into(),
            model: "m".into(),
        };
        let body = json!({"model": "m", "messages": [{"role": "user", "content": translate_prompt("敏捷的棕色狐狸", "en")}]});
        let out = post_for_test(&endpoint(&cfg.url), &cfg, &body, 5_000).expect("loopback 请求");
        assert_eq!(extract_text(&out).unwrap(), "The quick brown fox");
        assert!(seen.lock().unwrap().to_ascii_lowercase().contains("bearer test-key-not-real"));

        let seen2 = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let addr2 = serve_once("401 Unauthorized", r#"{"error":"bad key"}"#, seen2);
        let cfg2 = LlmConfig { url: format!("http://{addr2}/v1"), key: "k".into(), model: "m".into() };
        let err = post_for_test(&endpoint(&cfg2.url), &cfg2, &body, 5_000).unwrap_err();
        assert!(err.contains("401"), "{err}");
        assert!(!err.contains("bad key"), "错误信息不得回显响应体: {err}");
    }
}

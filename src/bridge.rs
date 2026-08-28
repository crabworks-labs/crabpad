//! 桥协议：JS ↔ Rust 的 postMessage JSON 消息（规格 §4）。
//! P0 子集：ready/windowMin/windowMax/windowClose/windowDrag/shellOpen/echo。
//! 白名单语义：未知 t / 非法载荷一律 Err，由调用方忽略。

use serde_json::Value;

pub(crate) enum Inbound {
    Ready,
    WindowMin,
    WindowMax,
    WindowClose,
    WindowDrag,
    ShellOpen { url: String },
    Echo { text: String },
}

pub(crate) enum HostAction {
    None,
    Init,
    WindowMin,
    WindowMax,
    WindowClose,
    WindowDrag,
    ShellOpen(String),
    EchoReply(String),
}

/// 仅 http/https（防 md 注入/脚本协议跳转）
pub(crate) fn is_safe_url(u: &str) -> bool {
    u.starts_with("http://") || u.starts_with("https://")
}

pub(crate) fn parse_inbound(raw: &str) -> Result<Inbound, String> {
    let v: Value = serde_json::from_str(raw).map_err(|e| format!("JSON 解析失败: {e}"))?;
    let t = v
        .get("t")
        .and_then(Value::as_str)
        .ok_or_else(|| "缺少 t 字段".to_string())?;
    match t {
        "ready" => Ok(Inbound::Ready),
        "windowMin" => Ok(Inbound::WindowMin),
        "windowMax" => Ok(Inbound::WindowMax),
        "windowClose" => Ok(Inbound::WindowClose),
        "windowDrag" => Ok(Inbound::WindowDrag),
        "shellOpen" => {
            let url = v
                .get("url")
                .and_then(Value::as_str)
                .ok_or_else(|| "shellOpen 缺少 url".to_string())?;
            if !is_safe_url(url) {
                return Err(format!("不安全的 url: {url}"));
            }
            Ok(Inbound::ShellOpen { url: url.to_string() })
        }
        "echo" => {
            let text = v
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| "echo 缺少 text".to_string())?;
            Ok(Inbound::Echo { text: text.to_string() })
        }
        other => Err(format!("未知消息类型: {other}")),
    }
}

pub(crate) fn handle(msg: Inbound) -> HostAction {
    match msg {
        Inbound::Ready => HostAction::Init,
        Inbound::WindowMin => HostAction::WindowMin,
        Inbound::WindowMax => HostAction::WindowMax,
        Inbound::WindowClose => HostAction::WindowClose,
        Inbound::WindowDrag => HostAction::WindowDrag,
        Inbound::ShellOpen { url } => {
            if is_safe_url(&url) {
                HostAction::ShellOpen(url)
            } else {
                HostAction::None
            }
        }
        Inbound::Echo { text } => HostAction::EchoReply(text),
    }
}

pub(crate) fn outbound_init() -> String {
    r#"{"t":"init","ok":true}"#.to_string()
}

pub(crate) fn outbound_echo_reply(text: &str) -> String {
    serde_json::json!({ "t": "echoReply", "text": text }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_p0_types() {
        assert!(matches!(parse_inbound(r#"{"t":"ready"}"#).unwrap(), Inbound::Ready));
        assert!(matches!(parse_inbound(r#"{"t":"windowMin"}"#).unwrap(), Inbound::WindowMin));
        assert!(matches!(parse_inbound(r#"{"t":"windowDrag"}"#).unwrap(), Inbound::WindowDrag));
        match parse_inbound(r#"{"t":"echo","text":"你好"}"#).unwrap() {
            Inbound::Echo { text } => assert_eq!(text, "你好"),
            _ => panic!("echo 解析错误"),
        }
        match parse_inbound(r#"{"t":"shellOpen","url":"https://a.com"}"#).unwrap() {
            Inbound::ShellOpen { url } => assert_eq!(url, "https://a.com"),
            _ => panic!("shellOpen 解析错误"),
        }
    }

    #[test]
    fn rejects_unknown_and_malformed() {
        assert!(parse_inbound(r#"{"t":"hack"}"#).is_err());
        assert!(parse_inbound("not json").is_err());
        assert!(parse_inbound(r#"{}"#).is_err());
        assert!(parse_inbound(r#"{"t":"echo"}"#).is_err()); // 缺 text
    }

    #[test]
    fn rejects_unsafe_urls() {
        assert!(parse_inbound(r#"{"t":"shellOpen","url":"javascript:alert(1)"}"#).is_err());
        assert!(parse_inbound(r#"{"t":"shellOpen","url":"file:///C:/x"}"#).is_err());
        assert!(parse_inbound(r#"{"t":"shellOpen","url":"http://ok.com"}"#).is_ok());
    }

    #[test]
    fn handle_maps_to_actions() {
        assert!(matches!(handle(Inbound::Ready), HostAction::Init));
        assert!(matches!(handle(Inbound::WindowClose), HostAction::WindowClose));
        assert!(matches!(handle(Inbound::Echo { text: "x".into() }), HostAction::EchoReply(t) if t == "x"));
    }

    #[test]
    fn outbound_json_shapes() {
        assert_eq!(outbound_init(), r#"{"t":"init","ok":true}"#);
        assert_eq!(
            outbound_echo_reply("hi"),
            r#"{"t":"echoReply","text":"hi"}"#
        );
    }
}

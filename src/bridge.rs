//! 桥协议：JS ↔ Rust 的 postMessage JSON 消息（规格 §4，P1 扩展）。
//! P0 子集：ready/windowMin/windowMax/windowClose/windowDrag/shellOpen/echo。
//! P1 新增：fileOpen/fileSave/fileSaveAs/settingsGet/settingsPut/recentFiles。
//! P2 新增：sessionSave（会话快照落盘）/ sessionRestore（启动期会话下发）。
//! 白名单语义：未知 t / 非法载荷一律 Err，由调用方忽略。
//! 【镜像契约】本文件消息表必须与 ui/src/bridge/protocol.ts 保持一致。

use serde_json::Value;

pub(crate) enum Inbound {
    Ready,
    WindowMin,
    WindowMax,
    WindowClose,
    WindowDrag,
    ShellOpen { url: String },
    Echo { text: String },
    /// 打开文件；None = 宿主弹系统对话框
    FileOpen { path: Option<String> },
    /// 保存到既有路径（encoding 省略 = UTF-8 无 BOM）
    FileSave { path: String, text: String, encoding: Option<String> },
    /// 另存为（弹对话框）
    FileSaveAs { text: String, encoding: Option<String> },
    /// 请求 editor 设置子树
    SettingsGet,
    /// 更新 editor 设置子树（合并落盘）
    SettingsPut { editor: Value },
    /// 请求最近文件列表
    RecentFiles,
    /// 会话快照落盘（tabs 数组原样持久化，宿主侧再规整/限幅）
    SessionSave { tabs: Value, active: i64 },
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
    FileOpen(Option<String>),
    FileSave { path: String, text: String, encoding: Option<String> },
    FileSaveAs { text: String, encoding: Option<String> },
    SettingsGet,
    SettingsPut(Value),
    RecentFiles,
    SessionSave { tabs: Value, active: i64 },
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
        "fileOpen" => Ok(Inbound::FileOpen {
            path: v.get("path").and_then(Value::as_str).map(str::to_string),
        }),
        "fileSave" => {
            let path = v
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| "fileSave 缺少 path".to_string())?;
            let text = v
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| "fileSave 缺少 text".to_string())?;
            Ok(Inbound::FileSave {
                path: path.to_string(),
                text: text.to_string(),
                encoding: v.get("encoding").and_then(Value::as_str).map(str::to_string),
            })
        }
        "fileSaveAs" => {
            let text = v
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| "fileSaveAs 缺少 text".to_string())?;
            Ok(Inbound::FileSaveAs {
                text: text.to_string(),
                encoding: v.get("encoding").and_then(Value::as_str).map(str::to_string),
            })
        }
        "settingsGet" => Ok(Inbound::SettingsGet),
        "settingsPut" => {
            let editor = v
                .get("editor")
                .cloned()
                .ok_or_else(|| "settingsPut 缺少 editor".to_string())?;
            Ok(Inbound::SettingsPut { editor })
        }
        "recentFiles" => Ok(Inbound::RecentFiles),
        "sessionSave" => {
            let tabs = v
                .get("tabs")
                .and_then(Value::as_array)
                .ok_or_else(|| "sessionSave 缺少 tabs 数组".to_string())?;
            Ok(Inbound::SessionSave {
                tabs: Value::Array(tabs.clone()),
                active: v.get("active").and_then(Value::as_i64).unwrap_or(0),
            })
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
        Inbound::FileOpen { path } => HostAction::FileOpen(path),
        Inbound::FileSave { path, text, encoding } => {
            HostAction::FileSave { path, text, encoding }
        }
        Inbound::FileSaveAs { text, encoding } => HostAction::FileSaveAs { text, encoding },
        Inbound::SettingsGet => HostAction::SettingsGet,
        Inbound::SettingsPut { editor } => HostAction::SettingsPut(editor),
        Inbound::RecentFiles => HostAction::RecentFiles,
        Inbound::SessionSave { tabs, active } => HostAction::SessionSave { tabs, active },
    }
}

pub(crate) fn outbound_init() -> String {
    r#"{"t":"init","ok":true}"#.to_string()
}

pub(crate) fn outbound_echo_reply(text: &str) -> String {
    serde_json::json!({ "t": "echoReply", "text": text }).to_string()
}

/// 文件打开成功（text/encoding/format 供 Monaco 建模）
pub(crate) fn outbound_file_opened(path: &str, text: &str, encoding: &str, format: &str) -> String {
    serde_json::json!({ "t": "fileOpened", "path": path, "text": text, "encoding": encoding, "format": format }).to_string()
}

/// 文件打开取消（对话框被关掉）
pub(crate) fn outbound_file_open_cancelled() -> String {
    r#"{"t":"fileOpenCancelled"}"#.to_string()
}

/// 文件保存成功
pub(crate) fn outbound_file_saved(path: &str) -> String {
    serde_json::json!({ "t": "fileSaved", "path": path }).to_string()
}

/// 文件 IO 错误（op: "open" | "save" | "saveAs"）
pub(crate) fn outbound_file_io_error(op: &str, error: &str) -> String {
    serde_json::json!({ "t": "fileIOError", "op": op, "error": error }).to_string()
}

/// 设置加载（editor 子树）
pub(crate) fn outbound_settings_loaded(editor: &Value) -> String {
    serde_json::json!({ "t": "settingsLoaded", "editor": editor }).to_string()
}

/// 最近文件列表
pub(crate) fn outbound_recent_files(files: &[String]) -> String {
    serde_json::json!({ "t": "recentFiles", "files": files }).to_string()
}

/// 会话恢复（启动期紧随 init 下发；null = 无可恢复会话，前端不必等待）
pub(crate) fn outbound_session_restore(session: Option<&Value>) -> String {
    serde_json::json!({ "t": "sessionRestore", "session": session }).to_string()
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

    #[test]
    fn parses_p1_file_messages() {
        // fileOpen 无 path（宿主弹对话框）
        assert!(matches!(parse_inbound(r#"{"t":"fileOpen"}"#).unwrap(), Inbound::FileOpen { path: None }));
        // fileOpen 带 path
        match parse_inbound(r#"{"t":"fileOpen","path":"C:/a.md"}"#).unwrap() {
            Inbound::FileOpen { path: Some(p) } => assert_eq!(p, "C:/a.md"),
            _ => panic!("fileOpen 解析错误"),
        }
        // fileSave 完整 + 可选 encoding
        match parse_inbound(r#"{"t":"fileSave","path":"C:/a.md","text":"x"}"#).unwrap() {
            Inbound::FileSave { path, text, encoding } => {
                assert_eq!(path, "C:/a.md");
                assert_eq!(text, "x");
                assert!(encoding.is_none());
            }
            _ => panic!("fileSave 解析错误"),
        }
        assert!(matches!(
            parse_inbound(r#"{"t":"fileSave","path":"C:/a","text":"x","encoding":"GBK"}"#).unwrap(),
            Inbound::FileSave { encoding: Some(ref e), .. } if e == "GBK"
        ));
        // fileSave 缺字段拒绝
        assert!(parse_inbound(r#"{"t":"fileSave","path":"C:/a"}"#).is_err());
        assert!(parse_inbound(r#"{"t":"fileSaveAs"}"#).is_err());
    }

    #[test]
    fn parses_p1_settings_and_recent() {
        assert!(matches!(parse_inbound(r#"{"t":"settingsGet"}"#).unwrap(), Inbound::SettingsGet));
        match parse_inbound(r#"{"t":"settingsPut","editor":{"fontSize":14}}"#).unwrap() {
            Inbound::SettingsPut { editor } => assert_eq!(editor["fontSize"], 14),
            _ => panic!("settingsPut 解析错误"),
        }
        assert!(parse_inbound(r#"{"t":"settingsPut"}"#).is_err());
        assert!(matches!(parse_inbound(r#"{"t":"recentFiles"}"#).unwrap(), Inbound::RecentFiles));
    }

    #[test]
    fn parses_p2_session_save() {
        // 完整载荷：已保存标签 + 未保存标签（path=null）
        match parse_inbound(
            r#"{"t":"sessionSave","tabs":[{"path":"C:/a.md","text":"内容","encoding":"UTF-8","format":"Markdown","dirty":true},{"path":null,"text":"草稿","encoding":"GBK","format":"纯文本","dirty":true}],"active":1}"#,
        ).unwrap() {
            Inbound::SessionSave { tabs, active } => {
                assert_eq!(active, 1);
                assert_eq!(tabs.as_array().map(Vec::len), Some(2));
                assert_eq!(tabs[0]["path"], "C:/a.md");
                assert_eq!(tabs[1]["path"], Value::Null);
            }
            _ => panic!("sessionSave 解析错误"),
        }
        // active 缺省回 0；tabs 缺失/非数组拒绝
        match parse_inbound(r#"{"t":"sessionSave","tabs":[]}"#).unwrap() {
            Inbound::SessionSave { tabs, active } => {
                assert_eq!(active, 0);
                assert!(tabs.as_array().unwrap().is_empty());
            }
            _ => panic!("sessionSave 解析错误"),
        }
        assert!(parse_inbound(r#"{"t":"sessionSave"}"#).is_err());
        assert!(parse_inbound(r#"{"t":"sessionSave","tabs":"x","active":0}"#).is_err());
    }

    #[test]
    fn outbound_p2_session_restore_shape() {
        // null 会话：session 字段为 null（前端据此跳过等待）
        let v: Value = serde_json::from_str(&outbound_session_restore(None)).unwrap();
        assert_eq!(v["t"], "sessionRestore");
        assert!(v["session"].is_null());
        // 有会话：原样透传
        let s = serde_json::json!({
            "tabs": [{ "path": "C:/a.md", "text": "x", "encoding": "UTF-8", "format": "Markdown", "dirty": true }],
            "active": 0,
        });
        let v: Value = serde_json::from_str(&outbound_session_restore(Some(&s))).unwrap();
        assert_eq!(v["session"]["tabs"][0]["path"], "C:/a.md");
        assert_eq!(v["session"]["active"], 0);
    }

    #[test]
    fn outbound_p1_shapes() {
        // serde_json 的 json! 输出键序不稳定，一律解析回 Value 比较
        let opened = outbound_file_opened("C:/a.md", "内容", "UTF-8", "markdown");
        let v: Value = serde_json::from_str(&opened).unwrap();
        assert_eq!(v["t"], "fileOpened");
        assert_eq!(v["encoding"], "UTF-8");
        assert_eq!(v["format"], "markdown");

        let v: Value = serde_json::from_str(&outbound_file_open_cancelled()).unwrap();
        assert_eq!(v["t"], "fileOpenCancelled");

        let v: Value = serde_json::from_str(&outbound_file_saved("C:/a.md")).unwrap();
        assert_eq!(v["t"], "fileSaved");
        assert_eq!(v["path"], "C:/a.md");

        let v: Value = serde_json::from_str(&outbound_file_io_error("save", "拒绝访问")).unwrap();
        assert_eq!(v["t"], "fileIOError");
        assert_eq!(v["op"], "save");
        assert_eq!(v["error"], "拒绝访问");

        let v: Value = serde_json::from_str(&outbound_recent_files(&["a.md".into(), "b.json".into()])).unwrap();
        assert_eq!(v["files"].as_array().map(Vec::len), Some(2));

        let v: Value = serde_json::from_str(&outbound_settings_loaded(&serde_json::json!({"fontSize": 14}))).unwrap();
        assert_eq!(v["editor"]["fontSize"], 14);
    }
}

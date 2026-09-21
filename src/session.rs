//! 会话持久化：session.json 位于 settings::data_root()（便携 = exe\Data\，否则
//! %APPDATA%\CrabPad\；P2 Task 3 建，P3 Task 7 走共享数据根）。
//! 标签快照（path/text/encoding/format/dirty）+ 激活索引；崩溃/退出后由
//! sessionRestore 下发前端重建标签。落盘时机全部由前端触发（定时 tick + 退出前），
//! 宿主仅在启动 init 后读取下发；WM_DESTROY 不自动保存。

use std::path::PathBuf;

use serde_json::{json, Value};

/// 单标签文本字节上限：超过则丢弃文本仅保留条目（防 session 文件膨胀），记 diag
const MAX_TAB_TEXT_BYTES: usize = 2 * 1024 * 1024;

/// 会话文件路径：data_root()\session.json
fn session_path() -> Option<PathBuf> {
    crate::settings::data_root().map(|root| root.join("session.json"))
}

/// 单标签规整：字段缺省补默认；文本超 2MB 置空且 dirty=false（恢复后回读磁盘）
fn normalize_tab(tab: &Value, index: usize) -> Value {
    let text = tab.get("text").and_then(Value::as_str).unwrap_or("");
    let oversize = text.len() > MAX_TAB_TEXT_BYTES;
    if oversize {
        crate::webhost::diag(&format!("session: 标签{index} 文本超 2MB，快照丢弃文本"));
    }
    json!({
        "path": tab.get("path").filter(|p| p.is_string()).cloned().unwrap_or(Value::Null),
        "text": if oversize { "" } else { text },
        "encoding": tab.get("encoding").and_then(Value::as_str).unwrap_or("UTF-8"),
        "format": tab.get("format").and_then(Value::as_str).unwrap_or("纯文本"),
        "dirty": if oversize { false } else { tab.get("dirty").and_then(Value::as_bool).unwrap_or(false) },
        "bom": tab.get("bom").and_then(Value::as_bool).unwrap_or(false),
    })
}

/// 落盘（目录不存在自动创建）；tabs 非数组时不写文件（防坏载荷覆盖好快照）
pub(crate) fn save(session: &Value) {
    let Some(path) = session_path() else { return };
    let tabs = session
        .get("tabs")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().enumerate().map(|(i, t)| normalize_tab(t, i)).collect::<Vec<_>>());
    let Some(tabs) = tabs else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let active = session.get("active").and_then(Value::as_i64).unwrap_or(0);
    let _ = std::fs::write(&path, json!({ "tabs": tabs, "active": active }).to_string());
}

/// 读取：文件缺失/损坏/tabs 非数组或为空 → None（前端收到 null 即不等待恢复）
pub(crate) fn load() -> Option<Value> {
    let raw = std::fs::read_to_string(session_path()?).ok()?;
    let v: Value = serde_json::from_str(&raw).ok()?;
    let tabs = v.get("tabs")?.as_array()?;
    if tabs.is_empty() {
        return None;
    }
    Some(v)
}

/// 清除会话文件（预留「清空会话」入口，P2 后续任务接线）
#[allow(dead_code)]
pub(crate) fn clear() {
    if let Some(p) = session_path() {
        let _ = std::fs::remove_file(p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::APPDATA_ENV_LOCK;

    /// 临时重定向 APPDATA 的固定脚手架（settings/session 测试共用锁串行）
    fn with_temp_appdata() -> (std::path::PathBuf, Option<std::ffi::OsString>) {
        let dir = std::env::temp_dir().join(format!("crabpad_session_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let old = std::env::var_os("APPDATA");
        unsafe { std::env::set_var("APPDATA", &dir) };
        (dir, old)
    }

    fn restore_appdata(dir: &std::path::PathBuf, old: Option<std::ffi::OsString>) {
        match old {
            Some(v) => unsafe { std::env::set_var("APPDATA", v) },
            None => unsafe { std::env::remove_var("APPDATA") },
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// 落盘→读取往返：已保存标签、未保存标签（path=null）、active 索引
    #[test]
    fn save_load_roundtrip() {
        let _env = APPDATA_ENV_LOCK.lock().unwrap();
        let (dir, old) = with_temp_appdata();
        save(&json!({
            "tabs": [
                { "path": "C:/a.md", "text": "内容", "encoding": "UTF-8", "format": "Markdown", "dirty": true },
                { "path": null, "text": "草稿", "encoding": "GBK", "format": "纯文本", "dirty": true },
            ],
            "active": 1,
        }));
        let v = load().expect("session 应可加载");
        assert_eq!(v["active"], 1);
        assert_eq!(v["tabs"][0]["path"], "C:/a.md");
        assert_eq!(v["tabs"][0]["text"], "内容");
        assert_eq!(v["tabs"][1]["path"], Value::Null);
        assert_eq!(v["tabs"][1]["dirty"], true);
        clear();
        assert!(load().is_none());
        restore_appdata(&dir, old);
    }

    /// bom 位往返：显式 true/false 原样保留；缺省（旧快照）归 false
    #[test]
    fn bom_flag_roundtrip_and_default() {
        let _env = APPDATA_ENV_LOCK.lock().unwrap();
        let (dir, old) = with_temp_appdata();
        save(&json!({
            "tabs": [
                { "path": "C:/on.md", "text": "a", "encoding": "UTF-8", "format": "Markdown", "dirty": false, "bom": true },
                { "path": "C:/off.md", "text": "b", "encoding": "UTF-8", "format": "Markdown", "dirty": false, "bom": false },
                { "path": "C:/old.md", "text": "c", "encoding": "UTF-8", "format": "Markdown", "dirty": false },
            ],
            "active": 0,
        }));
        let v = load().unwrap();
        assert_eq!(v["tabs"][0]["bom"], true);
        assert_eq!(v["tabs"][1]["bom"], false);
        assert_eq!(v["tabs"][2]["bom"], false, "旧快照缺 bom 键应归 false");
        restore_appdata(&dir, old);
    }

    /// 超大文本：条目保留但 text 置空、dirty 归 false
    #[test]
    fn oversize_text_dropped() {
        let _env = APPDATA_ENV_LOCK.lock().unwrap();
        let (dir, old) = with_temp_appdata();
        let big = "x".repeat(MAX_TAB_TEXT_BYTES + 1);
        save(&json!({
            "tabs": [{ "path": "C:/big.log", "text": big, "encoding": "UTF-8", "format": "纯文本", "dirty": true }],
            "active": 0,
        }));
        let v = load().unwrap();
        assert_eq!(v["tabs"][0]["text"], "");
        assert_eq!(v["tabs"][0]["dirty"], false);
        assert_eq!(v["tabs"][0]["path"], "C:/big.log");
        restore_appdata(&dir, old);
    }

    /// 缺失/损坏/空 tabs → None；tabs 非数组的载荷不落盘（旧快照不被覆盖）
    #[test]
    fn missing_corrupt_or_empty_returns_none() {
        let _env = APPDATA_ENV_LOCK.lock().unwrap();
        let (dir, old) = with_temp_appdata();
        assert!(load().is_none());
        std::fs::create_dir_all(dir.join("CrabPad")).unwrap();
        std::fs::write(dir.join("CrabPad").join("session.json"), "{broken").unwrap();
        assert!(load().is_none());
        std::fs::write(dir.join("CrabPad").join("session.json"), r#"{"tabs":[],"active":0}"#).unwrap();
        assert!(load().is_none());
        save(&json!({ "tabs": [{ "path": "C:/a.md", "text": "x", "encoding": "UTF-8", "format": "Markdown", "dirty": false }], "active": 0 }));
        save(&json!({ "tabs": "bad", "active": 0 }));
        let v = load().expect("坏载荷不得覆盖既有快照");
        assert_eq!(v["tabs"][0]["path"], "C:/a.md");
        restore_appdata(&dir, old);
    }
}

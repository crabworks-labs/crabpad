//! 设置持久化：%APPDATA%\CrabPad\settings.json。
//! 窗口几何（还原态矩形）/ 最近文件（≤10）/ editor 子树（前端自定义，原样透传）。

use std::path::PathBuf;

use serde_json::{json, Value};

/// 还原态窗口矩形（屏幕坐标；GetWindowPlacement 语义）
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WindowGeom {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub maximized: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Settings {
    /// None = 无记录（首次启动用默认位置）
    pub window: Option<WindowGeom>,
    pub recent: Vec<String>,
    /// 前端 editor 设置子树（fontSize/lineHeight 等），键值由前端定义
    pub editor: Value,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            window: None,
            recent: Vec::new(),
            editor: json!({ "fontSize": 14, "lineHeight": 1.0 }),
        }
    }
}

/// 设置文件路径：%APPDATA%\CrabPad\settings.json
pub(crate) fn settings_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|base| {
        PathBuf::from(base).join("CrabPad").join("settings.json")
    })
}

/// 加载：文件缺失/损坏/字段非法一律回默认值（设置损坏不阻断启动）
pub(crate) fn load() -> Settings {
    let Some(path) = settings_path() else { return Settings::default() };
    let Ok(raw) = std::fs::read_to_string(&path) else { return Settings::default() };
    let Ok(v) = serde_json::from_str::<Value>(&raw) else { return Settings::default() };
    let mut s = Settings::default();
    if let Some(w) = v.get("window").filter(|w| w.is_object()) {
        let g = |k: &str| w.get(k).and_then(Value::as_i64).and_then(|n| i32::try_from(n).ok());
        if let (Some(x), Some(y), Some(ww), Some(hh)) = (g("x"), g("y"), g("w"), g("h")) {
            if ww >= 300 && hh >= 200 {
                s.window = Some(WindowGeom {
                    x,
                    y,
                    w: ww,
                    h: hh,
                    maximized: w.get("maximized").and_then(Value::as_bool).unwrap_or(false),
                });
            }
        }
    }
    if let Some(arr) = v.get("recent").and_then(Value::as_array) {
        s.recent = arr
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect();
        s.recent.truncate(10);
    }
    if let Some(ed) = v.get("editor").filter(|e| e.is_object()) {
        s.editor = ed.clone();
    }
    s
}

/// 保存（目录不存在自动创建）
pub(crate) fn save(s: &Settings) {
    let Some(path) = settings_path() else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let v = json!({
        "window": s.window.map(|g| json!({
            "x": g.x, "y": g.y, "w": g.w, "h": g.h, "maximized": g.maximized,
        })),
        "recent": s.recent,
        "editor": s.editor,
    });
    let _ = std::fs::write(&path, v.to_string());
}

/// 最近文件更新：置顶去重截断 10
pub(crate) fn push_recent(s: &mut Settings, path: &str) {
    s.recent.retain(|p| !p.eq_ignore_ascii_case(path));
    s.recent.insert(0, path.to_string());
    s.recent.truncate(10);
}

/// APPDATA 环境变量互斥锁：settings/session 测试均临时改写进程级 APPDATA（测试默认
/// 多线程并行），跨模块共用此锁串行防互踩
#[cfg(test)]
pub(crate) static APPDATA_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_when_file_missing_or_corrupt() {
        let _env = APPDATA_ENV_LOCK.lock().unwrap();
        // 重定向到空临时目录使设置文件必缺失：load() 回默认值。
        // （原实现读真实 %APPDATA%——机器上跑过 CrabPad 后 recent 非空，环境依赖假失败）
        let dir = std::env::temp_dir().join(format!("crabpad_settings_default_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let old = std::env::var_os("APPDATA");
        unsafe { std::env::set_var("APPDATA", &dir) };
        let s = load();
        assert_eq!(s.recent.len(), 0);
        assert!(s.editor.get("fontSize").is_some());
        match old {
            Some(v) => unsafe { std::env::set_var("APPDATA", v) },
            None => unsafe { std::env::remove_var("APPDATA") },
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn push_recent_dedup_truncate() {
        let mut s = Settings::default();
        for i in 0..12 {
            push_recent(&mut s, &format!("f{i}.txt"));
        }
        assert_eq!(s.recent.len(), 10);
        assert_eq!(s.recent[0], "f11.txt");
        // 重复打开置顶去重
        push_recent(&mut s, "f5.txt");
        assert_eq!(s.recent[0], "f5.txt");
        assert_eq!(s.recent.len(), 10);
        assert!(!s.recent[1..].contains(&"f5.txt".to_string()));
    }

    /// 序列化→反序列化往返（经真实临时文件）
    #[test]
    fn save_load_roundtrip_via_file() {
        let _env = APPDATA_ENV_LOCK.lock().unwrap();
        let dir = std::env::temp_dir().join(format!("crabpad_settings_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // 临时替换 APPDATA：进程环境变量（测试内串行安全；edition 2024 set_var 为 unsafe）
        let old = std::env::var_os("APPDATA");
        unsafe { std::env::set_var("APPDATA", &dir) };
        let mut s = Settings {
            window: Some(WindowGeom { x: 10, y: 20, w: 800, h: 600, maximized: true }),
            recent: vec!["a.md".into()],
            editor: json!({ "fontSize": 16 }),
        };
        push_recent(&mut s, "b.sql");
        save(&s);
        let loaded = load();
        assert_eq!(loaded.window, s.window);
        assert_eq!(loaded.recent, vec!["b.sql".to_string(), "a.md".to_string()]);
        assert_eq!(loaded.editor["fontSize"], 16);
        // 非法 window 尺寸被拒绝回 None
        std::fs::write(
            dir.join("CrabPad").join("settings.json"),
            r#"{"window":{"x":0,"y":0,"w":10,"h":10},"recent":[],"editor":{}}"#,
        ).unwrap();
        assert!(load().window.is_none());
        // 损坏 JSON 回默认
        std::fs::write(dir.join("CrabPad").join("settings.json"), "{broken").unwrap();
        assert_eq!(load().recent.len(), 0);
        match old {
            Some(v) => unsafe { std::env::set_var("APPDATA", v) },
            None => unsafe { std::env::remove_var("APPDATA") },
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

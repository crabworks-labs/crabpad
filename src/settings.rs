//! 设置持久化：settings.json 位于 settings::data_root()（便携模式 = exe\Data\，
//! 否则 %APPDATA%\CrabPad\）。
//! 窗口几何（还原态矩形）/ 最近文件（≤10）/ editor 子树（前端自定义，原样透传）
//! / cache 子树（P3 Task 7：UDF 自定义 + 便携 + 计划清理标记）。

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// 便携模式标记文件名：exe 同级 Data\ 下存在该文件 → 便携（设置/会话/备份/UDF 全入 Data\）
pub(crate) const PORTABLE_MARKER: &str = "portable.marker";

/// 还原态窗口矩形（屏幕坐标；GetWindowPlacement 语义）
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WindowGeom {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub maximized: bool,
}

/// 缓存子树（P3 Task 7）。portable 为上次切换的落盘记录；
/// 运行期权威判定以 portable.marker 为准（is_portable/data_root）。
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct CacheSettings {
    /// None = 默认 %LOCALAPPDATA%\CrabPad\Cache；Some = 自定义绝对目录（内核自建 EB* 子目录直存其下）
    pub udf_path: Option<String>,
    pub portable: bool,
    /// 计划下次启动清理 UDF 内容（cacheClean 置位；启动早期执行后自动复位）
    pub clean_on_exit: bool,
}

/// 最近工作区记录（P4 后迭代 工作区别名）：alias = None 未设别名（显示文件夹名）
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WorkspaceRecord {
    pub path: String,
    pub alias: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct Settings {
    /// None = 无记录（首次启动用默认位置）
    pub window: Option<WindowGeom>,
    pub recent: Vec<String>,
    /// 最近工作区（文件夹工作区历史；菜单「最近的工作区」消费；含显示别名）
    pub recent_workspaces: Vec<WorkspaceRecord>,
    /// 前端 editor 设置子树（fontSize/lineHeight 等），键值由前端定义
    pub editor: Value,
    pub cache: CacheSettings,
    /// 插件子树（P-A）：形状 {"enabled": {"<pluginId>": bool}}，键值前端/宿主共用；
    /// 宿主持写权（pluginSetEnabled）；enabled 缺省 = true（装了即启用）
    pub plugins: Value,
    /// Previously active/default meeting roots retained until safe migration succeeds.
    pub meeting_storage_history: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            window: None,
            recent: Vec::new(),
            recent_workspaces: Vec::new(),
            editor: json!({ "fontSize": 14, "lineHeight": 1.0 }),
            cache: CacheSettings::default(),
            plugins: json!({ "enabled": {} }),
            meeting_storage_history: Vec::new(),
        }
    }
}

/// exe 所在目录（None = 定位失败，便携判定降级为非便携）
pub(crate) fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
}

/// 宿主数据根目录判定（纯函数版，便于测试）：exe 目录下有 Data\portable.marker → 便携根；
/// 否则 %APPDATA%\CrabPad（无 APPDATA → None，调用方静默跳过落盘）
fn data_root_at(exe_dir: Option<&Path>) -> Option<PathBuf> {
    if let Some(exe) = exe_dir {
        let data = exe.join("Data");
        if data.join(PORTABLE_MARKER).is_file() {
            return Some(data);
        }
    }
    std::env::var_os("APPDATA").map(|base| PathBuf::from(base).join("CrabPad"))
}

/// 宿主数据根目录：settings.json / session.json / backup\ / 便携 UDF 均在此之下
pub(crate) fn data_root() -> Option<PathBuf> {
    data_root_at(exe_dir().as_deref())
}

/// 便携模式当前生效判定（权威 = marker 文件，非 settings.cache.portable 记录值）
pub(crate) fn is_portable() -> bool {
    exe_dir()
        .map(|e| e.join("Data").join(PORTABLE_MARKER).is_file())
        .unwrap_or(false)
}

/// 当前生效的 WebHost 用户数据目录（优先级：便携 > 自定义 > 默认）
pub(crate) fn active_udf(s: &Settings) -> Option<PathBuf> {
    if is_portable() {
        return exe_dir().map(|e| e.join("Data").join("Cache"));
    }
    if let Some(p) = s.cache.udf_path.as_deref() {
        return Some(PathBuf::from(p));
    }
    std::env::var_os("LOCALAPPDATA").map(|base| PathBuf::from(base).join("CrabPad").join("Cache"))
}

pub(crate) fn portable_destination(enabled: bool) -> Result<PathBuf, String> {
    if enabled {
        Ok(exe_dir()
            .ok_or_else(|| "无法定位程序目录".to_string())?
            .join("Data"))
    } else {
        std::env::var_os("APPDATA")
            .map(|base| PathBuf::from(base).join("CrabPad"))
            .ok_or_else(|| "无 APPDATA 环境，无法迁回".to_string())
    }
}

/// 便携模式切换（真实路径）：迁移 settings.json / session.json / backup\，维护 marker
pub(crate) fn set_portable(enabled: bool) -> Result<(), String> {
    let exe = exe_dir().ok_or_else(|| "无法定位程序目录".to_string())?;
    let appdata = std::env::var_os("APPDATA").map(|base| PathBuf::from(base).join("CrabPad"));
    set_portable_at(&exe, appdata.as_deref(), enabled)
}

/// set_portable 的可测核心（显式注入 exe 目录与 %APPDATA% 根）。
/// 关停时不删除 Data\（内含运行期仍在使用的 WebHost UDF，重启后自然弃用）
fn set_portable_at(
    exe_dir: &Path,
    appdata_root: Option<&Path>,
    enabled: bool,
) -> Result<(), String> {
    let data = exe_dir.join("Data");
    let marker = data.join(PORTABLE_MARKER);
    if enabled {
        if marker.is_file() {
            return Ok(()); // 已是便携，幂等
        }
        std::fs::create_dir_all(&data)
            .map_err(|e| format!("创建 Data 目录失败（程序目录可能无写入权限）: {e}"))?;
        if let Some(src) = appdata_root.filter(|p| p.is_dir()) {
            migrate_data(src, &data)?;
        }
        std::fs::write(&marker, b"CrabPad portable")
            .map_err(|e| format!("写入便携标记失败: {e}"))?;
        Ok(())
    } else {
        if !marker.is_file() {
            return Ok(()); // 本就非便携，幂等
        }
        let dst = appdata_root.ok_or_else(|| "无 APPDATA 环境，无法迁回".to_string())?;
        std::fs::create_dir_all(dst).map_err(|e| format!("创建设置目录失败: {e}"))?;
        migrate_data(&data, dst)?;
        let _ = std::fs::remove_file(&marker);
        Ok(())
    }
}

/// 迁移宿主数据（settings.json / session.json / backup\）：源存在才复制，目标同名覆盖
fn migrate_data(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| format!("创建迁移目标失败: {e}"))?;
    for name in ["settings.json", "session.json"] {
        let src = from.join(name);
        if src.is_file() {
            std::fs::copy(&src, to.join(name)).map_err(|e| format!("迁移 {name} 失败: {e}"))?;
        }
    }
    let src_backup = from.join("backup");
    if src_backup.is_dir() {
        copy_dir(&src_backup, &to.join("backup")).map_err(|e| format!("迁移备份目录失败: {e}"))?;
    }
    let src_plugins = from.join("plugins");
    if src_plugins.is_dir() {
        copy_dir(&src_plugins, &to.join("plugins"))
            .map_err(|e| format!("迁移插件目录失败: {e}"))?;
    }
    let src_meetings = from.join("meetings");
    rewrite_portable_meeting_history(
        &to.join("settings.json"),
        &src_meetings,
        &to.join("meetings"),
    )?;
    Ok(())
}

fn rewrite_portable_meeting_history(
    path: &Path,
    old_default: &Path,
    new_default: &Path,
) -> Result<(), String> {
    if !path.is_file() {
        return Ok(());
    }
    let raw = std::fs::read_to_string(path).map_err(|e| format!("读取迁移设置失败: {e}"))?;
    let mut value: Value =
        serde_json::from_str(&raw).map_err(|e| format!("解析迁移设置失败: {e}"))?;
    let old_key = old_default.to_string_lossy();
    let new_path = new_default.to_string_lossy().into_owned();
    if let Some(array) = value
        .get_mut("meetingStorageHistory")
        .and_then(Value::as_array_mut)
    {
        for item in array.iter_mut() {
            if item
                .as_str()
                .map(|s| s.eq_ignore_ascii_case(&old_key))
                .unwrap_or(false)
            {
                *item = Value::String(new_path.clone());
            }
        }
    }
    std::fs::write(path, value.to_string()).map_err(|e| format!("写入迁移设置失败: {e}"))
}

fn copy_dir(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let target = dst.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// 设置文件路径：data_root()\settings.json
pub(crate) fn settings_path() -> Option<PathBuf> {
    data_root().map(|root| root.join("settings.json"))
}

/// 加载：文件缺失/损坏/字段非法一律回默认值（设置损坏不阻断启动）。
/// 容忍 UTF-8 BOM：记事本等编辑器手改 settings.json 可能写入 BOM，
/// serde_json 不接受前导 BOM——缺失此处理 = 解析失败回默认值，
/// 退出保存时再把默认值写回，用户全部设置（含最近文件）静默丢失。
pub(crate) fn load() -> Settings {
    let Some(path) = settings_path() else {
        return Settings::default();
    };
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return Settings::default();
    };
    let raw = raw.strip_prefix('\u{FEFF}').unwrap_or(raw.as_str());
    let Ok(v) = serde_json::from_str::<Value>(raw) else {
        return Settings::default();
    };
    let mut s = Settings::default();
    if let Some(w) = v.get("window").filter(|w| w.is_object()) {
        let g = |k: &str| {
            w.get(k)
                .and_then(Value::as_i64)
                .and_then(|n| i32::try_from(n).ok())
        };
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
    if let Some(arr) = v.get("recentWorkspaces").and_then(Value::as_array) {
        s.recent_workspaces = arr
            .iter()
            .filter_map(|e| match e {
                // 旧格式：纯字符串（无别名）
                Value::String(p) => Some(WorkspaceRecord {
                    path: p.clone(),
                    alias: None,
                }),
                // 新格式：{"path": "...", "alias": "..."}（alias 可省略）
                Value::Object(o) => {
                    let path = o.get("path").and_then(Value::as_str).map(str::to_string)?;
                    let alias = o.get("alias").and_then(Value::as_str).map(str::to_string);
                    Some(WorkspaceRecord { path, alias })
                }
                _ => None,
            })
            .collect();
        s.recent_workspaces.truncate(10);
    }
    if let Some(ed) = v.get("editor").filter(|e| e.is_object()) {
        s.editor = ed.clone();
    }
    if let Some(c) = v.get("cache").filter(|c| c.is_object()) {
        s.cache.udf_path = c.get("udfPath").and_then(Value::as_str).map(str::to_string);
        s.cache.portable = c.get("portable").and_then(Value::as_bool).unwrap_or(false);
        s.cache.clean_on_exit = c
            .get("cleanOnExit")
            .and_then(Value::as_bool)
            .unwrap_or(false);
    }
    if let Some(p) = v.get("plugins").filter(|p| p.is_object()) {
        s.plugins = p.clone();
    }
    if let Some(paths) = v.get("meetingStorageHistory").and_then(Value::as_array) {
        record_meeting_storage_paths(&mut s, paths.iter().filter_map(Value::as_str));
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
        "recentWorkspaces": s
            .recent_workspaces
            .iter()
            .map(|r| match &r.alias {
                Some(a) => json!({ "path": r.path, "alias": a }),
                None => json!({ "path": r.path }),
            })
            .collect::<Vec<_>>(),
        "editor": s.editor,
        "cache": {
            "udfPath": s.cache.udf_path,
            "portable": s.cache.portable,
            "cleanOnExit": s.cache.clean_on_exit,
        },
        "plugins": s.plugins,
        "meetingStorageHistory": s.meeting_storage_history,
    });
    let _ = std::fs::write(&path, v.to_string());
}

/// 最近文件更新：置顶去重截断 10
pub(crate) fn push_recent(s: &mut Settings, path: &str) {
    s.recent.retain(|p| !p.eq_ignore_ascii_case(path));
    s.recent.insert(0, path.to_string());
    s.recent.truncate(10);
}

/// 最近工作区更新：置顶去重截断 10（重复打开保留已有别名）
pub(crate) fn push_recent_workspace(s: &mut Settings, path: &str) {
    if let Some(pos) = s
        .recent_workspaces
        .iter()
        .position(|r| r.path.eq_ignore_ascii_case(path))
    {
        let mut rec = s.recent_workspaces.remove(pos);
        // 重开时路径以本次大小写为准（与旧实现 retain+insert 语义一致），别名保留
        rec.path = path.to_string();
        s.recent_workspaces.insert(0, rec);
    } else {
        s.recent_workspaces.insert(
            0,
            WorkspaceRecord {
                path: path.to_string(),
                alias: None,
            },
        );
    }
    s.recent_workspaces.truncate(10);
}

/// 最近工作区移除：大小写不敏感；仅删记录，不影响当前工作区
pub(crate) fn remove_recent_workspace(s: &mut Settings, path: &str) {
    s.recent_workspaces
        .retain(|r| !r.path.eq_ignore_ascii_case(path));
}

/// 工作区别名设置（P4 后迭代）：trim 后空串 = 清除；>64 字符拒绝；路径大小写不敏感
/// 匹配（未在最近列表 = 无操作返回 false）
pub(crate) fn set_workspace_alias(s: &mut Settings, path: &str, alias: &str) -> bool {
    let trimmed = alias.trim();
    if trimmed.chars().count() > 64 {
        return false;
    }
    let alias_opt = if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    };
    for r in s.recent_workspaces.iter_mut() {
        if r.path.eq_ignore_ascii_case(path) {
            r.alias = alias_opt;
            return true;
        }
    }
    false
}

pub(crate) fn normalize_storage_path(path: &str) -> Option<PathBuf> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let raw = PathBuf::from(trimmed.replace('/', "\\"));
    let absolute = if raw.is_absolute() {
        raw
    } else {
        std::env::current_dir().ok()?.join(raw)
    };
    let mut lexical = PathBuf::new();
    for component in absolute.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                lexical.pop();
            }
            other => lexical.push(other.as_os_str()),
        }
    }
    Some(std::fs::canonicalize(&lexical).unwrap_or(lexical))
}

pub(crate) fn storage_path_key(path: &Path) -> String {
    let normalized =
        normalize_storage_path(&path.to_string_lossy()).unwrap_or_else(|| path.to_path_buf());
    normalized
        .to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

pub(crate) fn record_meeting_storage_paths<'a>(
    settings: &mut Settings,
    paths: impl IntoIterator<Item = &'a str>,
) {
    for path in paths {
        let Some(path) = normalize_storage_path(path) else {
            continue;
        };
        let key = storage_path_key(&path);
        if settings.meeting_storage_history.iter().any(|existing| {
            normalize_storage_path(existing)
                .map(|value| storage_path_key(&value) == key)
                .unwrap_or(false)
        }) {
            continue;
        }
        settings
            .meeting_storage_history
            .push(path.to_string_lossy().into_owned());
    }
}

/// 插件启用状态读取（P-A）：enabled 表缺项/形状损坏一律 true（装了即启用）
pub(crate) fn plugin_enabled(s: &Settings, id: &str) -> bool {
    s.plugins
        .get("enabled")
        .and_then(|e| e.get(id))
        .and_then(Value::as_bool)
        .unwrap_or(true)
}

/// 插件启用状态写入（P-A）：enabled 非对象（脏数据）时重建为空表再写入
pub(crate) fn set_plugin_enabled(s: &mut Settings, id: &str, enabled: bool) {
    let mut obj = s
        .plugins
        .get("enabled")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    obj.insert(id.to_string(), Value::Bool(enabled));
    s.plugins = json!({ "enabled": obj });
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
        let dir =
            std::env::temp_dir().join(format!("crabpad_settings_default_{}", std::process::id()));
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

    #[test]
    fn push_recent_workspace_dedup_truncate() {
        let mut s = Settings::default();
        for i in 0..11 {
            push_recent_workspace(&mut s, &format!("D:\\ws{i}"));
        }
        assert_eq!(s.recent_workspaces.len(), 10);
        assert_eq!(s.recent_workspaces[0].path, "D:\\ws10");
        // 重复打开置顶去重（Windows 路径不区分大小写），且保留已有别名
        assert!(set_workspace_alias(&mut s, "D:\\ws5", "测试别名"));
        push_recent_workspace(&mut s, "d:\\ws5");
        assert_eq!(s.recent_workspaces[0].path, "d:\\ws5");
        assert_eq!(s.recent_workspaces[0].alias.as_deref(), Some("测试别名"));
        assert_eq!(s.recent_workspaces.len(), 10);
        assert!(
            !s.recent_workspaces[1..]
                .iter()
                .any(|r| r.path.eq_ignore_ascii_case("D:\\ws5"))
        );
    }

    #[test]
    fn remove_recent_workspace_case_insensitive() {
        let mut s = Settings::default();
        push_recent_workspace(&mut s, "D:\\a");
        push_recent_workspace(&mut s, "D:\\b");
        push_recent_workspace(&mut s, "D:\\c");
        // 大小写不敏感移除中间条目
        remove_recent_workspace(&mut s, "d:\\B");
        let paths: Vec<String> = s.recent_workspaces.iter().map(|r| r.path.clone()).collect();
        assert_eq!(paths, vec!["D:\\c".to_string(), "D:\\a".to_string()]);
        // 移除不存在的路径：无变化
        remove_recent_workspace(&mut s, "D:\\nope");
        assert_eq!(s.recent_workspaces.len(), 2);
        // 清空
        remove_recent_workspace(&mut s, "D:\\a");
        remove_recent_workspace(&mut s, "D:\\c");
        assert!(s.recent_workspaces.is_empty());
    }

    /// plugins 子树：缺省 true（装了即启用）；set 后落盘往返 + 形状损坏自愈
    #[test]
    fn plugins_subtree_roundtrip() {
        let _env = APPDATA_ENV_LOCK.lock().unwrap();
        let dir =
            std::env::temp_dir().join(format!("crabpad_settings_plugins_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let old = std::env::var_os("APPDATA");
        unsafe { std::env::set_var("APPDATA", &dir) };
        let path = settings_path().expect("APPDATA 已设置，路径可得");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        // 无 plugins 键 → 缺省 true + 默认子树形状
        std::fs::write(&path, r#"{"editor":{}}"#).unwrap();
        let mut s = load();
        assert!(plugin_enabled(&s, "any-plugin"));
        // 禁用 → 落盘 → 读回 false；未记录插件仍 true
        set_plugin_enabled(&mut s, "p-a", false);
        assert!(!plugin_enabled(&s, "p-a"));
        save(&s);
        let loaded = load();
        assert!(!plugin_enabled(&loaded, "p-a"));
        assert!(plugin_enabled(&loaded, "p-b"));
        // enabled 非对象（历史脏数据）→ 自愈：读取按缺省 true，再写回重建形状
        std::fs::write(&path, r#"{"plugins":{"enabled":"bogus"}}"#).unwrap();
        let mut s2 = load();
        assert!(plugin_enabled(&s2, "p-a"));
        set_plugin_enabled(&mut s2, "p-c", false);
        save(&s2);
        let loaded2 = load();
        assert!(!plugin_enabled(&loaded2, "p-c"));
        assert!(plugin_enabled(&loaded2, "p-a"));
        match old {
            Some(v) => unsafe { std::env::set_var("APPDATA", v) },
            None => unsafe { std::env::remove_var("APPDATA") },
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// recentWorkspaces 子树容错：非数组忽略；旧格式（字符串数组）/新格式（记录数组）
    /// 双兼容读取；save/load 往返 + 别名保留
    #[test]
    fn recent_workspaces_subtree_roundtrip() {
        let _env = APPDATA_ENV_LOCK.lock().unwrap();
        let dir =
            std::env::temp_dir().join(format!("crabpad_settings_wsws_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let old = std::env::var_os("APPDATA");
        unsafe { std::env::set_var("APPDATA", &dir) };
        let path = settings_path().expect("APPDATA 已设置，路径可得");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        // 非数组 → 忽略（保持默认空）
        std::fs::write(&path, r#"{"recentWorkspaces":"bogus"}"#).unwrap();
        assert_eq!(load().recent_workspaces.len(), 0);
        // 旧格式（字符串数组）：非字符串元素过滤，alias 全 None
        std::fs::write(
            &path,
            r#"{"recentWorkspaces":["D:\\a","D:\\b",42,"D:\\c"]}"#,
        )
        .unwrap();
        let loaded = load();
        let paths: Vec<String> = loaded
            .recent_workspaces
            .iter()
            .map(|r| r.path.clone())
            .collect();
        assert_eq!(
            paths,
            vec![
                "D:\\a".to_string(),
                "D:\\b".to_string(),
                "D:\\c".to_string()
            ]
        );
        assert!(loaded.recent_workspaces.iter().all(|r| r.alias.is_none()));
        // 新格式（记录数组）：path/alias 读取，非法元素过滤
        std::fs::write(
            &path,
            r#"{"recentWorkspaces":[{"path":"D:\\x","alias":"别名X"},{"path":"D:\\y"},42,{"alias":"缺path"}]}"#,
        )
        .unwrap();
        let loaded = load();
        assert_eq!(loaded.recent_workspaces.len(), 2);
        assert_eq!(loaded.recent_workspaces[0].path, "D:\\x");
        assert_eq!(loaded.recent_workspaces[0].alias.as_deref(), Some("别名X"));
        assert_eq!(loaded.recent_workspaces[1].path, "D:\\y");
        assert!(loaded.recent_workspaces[1].alias.is_none());
        // push + save 往返（新格式落盘，别名保留）
        let mut s = loaded;
        push_recent_workspace(&mut s, "D:\\d");
        save(&s);
        let reloaded = load();
        assert_eq!(reloaded.recent_workspaces[0].path, "D:\\d");
        assert_eq!(reloaded.recent_workspaces[1].path, "D:\\x");
        assert_eq!(
            reloaded.recent_workspaces[1].alias.as_deref(),
            Some("别名X")
        );
        match old {
            Some(v) => unsafe { std::env::set_var("APPDATA", v) },
            None => unsafe { std::env::remove_var("APPDATA") },
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// BOM 容错：带 UTF-8 BOM 的 settings.json（记事本等编辑器产物）须正常加载，
    /// 而非静默回默认值导致退出保存时覆盖用户设置
    #[test]
    fn load_tolerates_utf8_bom() {
        let _env = APPDATA_ENV_LOCK.lock().unwrap();
        let dir = std::env::temp_dir().join(format!("crabpad_settings_bom_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let old = std::env::var_os("APPDATA");
        unsafe { std::env::set_var("APPDATA", &dir) };
        // \u{FEFF} 前导 BOM + 有效 JSON（经 settings_path 定位真实数据根）
        let path = settings_path().expect("APPDATA 已设置，路径可得");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            "\u{FEFF}{\"editor\":{\"fontSize\":18},\"recent\":[\"x.md\"]}",
        )
        .unwrap();
        let loaded = load();
        assert_eq!(
            loaded.editor["fontSize"], 18,
            "BOM 文件应正常解析而非回默认值"
        );
        assert_eq!(loaded.recent, vec!["x.md".to_string()]);
        match old {
            Some(v) => unsafe { std::env::set_var("APPDATA", v) },
            None => unsafe { std::env::remove_var("APPDATA") },
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 序列化→反序列化往返（经真实临时文件）
    #[test]
    fn save_load_roundtrip_via_file() {
        let _env = APPDATA_ENV_LOCK.lock().unwrap();
        let dir =
            std::env::temp_dir().join(format!("crabpad_settings_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // 临时替换 APPDATA：进程环境变量（测试内串行安全；edition 2024 set_var 为 unsafe）
        let old = std::env::var_os("APPDATA");
        unsafe { std::env::set_var("APPDATA", &dir) };
        let mut s = Settings {
            window: Some(WindowGeom {
                x: 10,
                y: 20,
                w: 800,
                h: 600,
                maximized: true,
            }),
            recent: vec!["a.md".into()],
            recent_workspaces: Vec::new(),
            editor: json!({ "fontSize": 16 }),
            cache: CacheSettings::default(),
            plugins: json!({ "enabled": {} }),
            meeting_storage_history: Vec::new(),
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
        )
        .unwrap();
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

    /// cache 子树往返：udfPath/portable/cleanOnExit 落盘 → 读回一致；缺省回默认
    #[test]
    fn cache_subtree_roundtrip() {
        let _env = APPDATA_ENV_LOCK.lock().unwrap();
        let dir =
            std::env::temp_dir().join(format!("crabpad_settings_cache_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let old = std::env::var_os("APPDATA");
        unsafe { std::env::set_var("APPDATA", &dir) };
        let mut s = Settings::default();
        s.cache = CacheSettings {
            udf_path: Some("D:\\CrabPadCache".into()),
            portable: true,
            clean_on_exit: true,
        };
        save(&s);
        let loaded = load();
        assert_eq!(loaded.cache, s.cache);
        // 旧版文件（无 cache 键）→ 回默认，且不阻断其余字段
        std::fs::write(
            dir.join("CrabPad").join("settings.json"),
            r#"{"recent":["a.md"],"editor":{"fontSize":16}}"#,
        )
        .unwrap();
        let loaded = load();
        assert_eq!(loaded.cache, CacheSettings::default());
        assert_eq!(loaded.recent, vec!["a.md".to_string()]);
        assert_eq!(loaded.editor["fontSize"], 16);
        match old {
            Some(v) => unsafe { std::env::set_var("APPDATA", v) },
            None => unsafe { std::env::remove_var("APPDATA") },
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// data_root 判定：无 marker 回 %APPDATA%\CrabPad；exe\Data\portable.marker 存在 → 便携根
    #[test]
    fn data_root_portable_marker_detection() {
        let _env = APPDATA_ENV_LOCK.lock().unwrap();
        let appdata =
            std::env::temp_dir().join(format!("crabpad_dataroot_app_{}", std::process::id()));
        let exe = std::env::temp_dir().join(format!("crabpad_dataroot_exe_{}", std::process::id()));
        for d in [&appdata, &exe] {
            let _ = std::fs::remove_dir_all(d);
            std::fs::create_dir_all(d).unwrap();
        }
        let old = std::env::var_os("APPDATA");
        unsafe { std::env::set_var("APPDATA", &appdata) };
        // 无 marker：回 %APPDATA%\CrabPad（不受 exe 目录影响）
        assert_eq!(data_root_at(Some(&exe)), Some(appdata.join("CrabPad")));
        assert_eq!(data_root_at(None), Some(appdata.join("CrabPad")));
        // 建 marker：exe\Data 即根
        std::fs::create_dir_all(exe.join("Data")).unwrap();
        std::fs::write(exe.join("Data").join(PORTABLE_MARKER), b"x").unwrap();
        assert_eq!(data_root_at(Some(&exe)), Some(exe.join("Data")));
        // marker 摘除后还原
        std::fs::remove_file(exe.join("Data").join(PORTABLE_MARKER)).unwrap();
        assert_eq!(data_root_at(Some(&exe)), Some(appdata.join("CrabPad")));
        match old {
            Some(v) => unsafe { std::env::set_var("APPDATA", v) },
            None => unsafe { std::env::remove_var("APPDATA") },
        }
        let _ = std::fs::remove_dir_all(&appdata);
        let _ = std::fs::remove_dir_all(&exe);
    }

    /// 便携启停迁移：开启 = 建 Data + marker + 迁入 settings/session/backup；
    /// 关闭 = 迁回 %APPDATA% 根 + 摘 marker（Data 保留）
    #[test]
    fn set_portable_migrates_files() {
        let _env = APPDATA_ENV_LOCK.lock().unwrap();
        let base = std::env::temp_dir().join(format!("crabpad_portable_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let exe = base.join("exe");
        let app_root = base.join("appdata").join("CrabPad");
        let app2_root = base.join("appdata2").join("CrabPad");
        std::fs::create_dir_all(&exe).unwrap();
        std::fs::create_dir_all(app_root.join("backup")).unwrap();
        std::fs::write(app_root.join("settings.json"), r#"{"recent":["a"]}"#).unwrap();
        std::fs::write(app_root.join("session.json"), r#"{"tabs":[],"active":0}"#).unwrap();
        std::fs::write(app_root.join("backup").join("x.bak"), "bak").unwrap();
        std::fs::create_dir_all(app_root.join("plugins").join("p-x")).unwrap();
        std::fs::write(
            app_root.join("plugins").join("p-x").join("plugin.json"),
            "{}",
        )
        .unwrap();

        set_portable_at(&exe, Some(&app_root), true).unwrap();
        assert!(exe.join("Data").join(PORTABLE_MARKER).is_file());
        assert_eq!(
            std::fs::read_to_string(exe.join("Data").join("settings.json")).unwrap(),
            r#"{"recent":["a"]}"#
        );
        assert!(exe.join("Data").join("session.json").is_file());
        assert!(exe.join("Data").join("backup").join("x.bak").is_file());
        assert!(
            exe.join("Data")
                .join("plugins")
                .join("p-x")
                .join("plugin.json")
                .is_file()
        );
        // 幂等：重复开启不再迁移
        set_portable_at(&exe, Some(&app_root), true).unwrap();

        set_portable_at(&exe, Some(&app2_root), false).unwrap();
        assert!(
            !exe.join("Data").join(PORTABLE_MARKER).is_file(),
            "marker 应摘除"
        );
        assert!(
            exe.join("Data").join("settings.json").is_file(),
            "Data 目录本身保留"
        );
        assert_eq!(
            std::fs::read_to_string(app2_root.join("settings.json")).unwrap(),
            r#"{"recent":["a"]}"#
        );
        assert!(app2_root.join("backup").join("x.bak").is_file());
        assert!(
            app2_root
                .join("plugins")
                .join("p-x")
                .join("plugin.json")
                .is_file()
        );
        // 本就非便携时关闭幂等
        set_portable_at(&exe, Some(&app2_root), false).unwrap();

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn meeting_storage_history_roundtrips_and_normalizes_duplicates() {
        let _env = APPDATA_ENV_LOCK.lock().unwrap();
        let base = std::env::temp_dir().join(format!(
            "crabpad_settings_meeting_history_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let old = std::env::var_os("APPDATA");
        unsafe { std::env::set_var("APPDATA", &base) };
        let mut s = Settings::default();
        record_meeting_storage_paths(
            &mut s,
            [
                r"D:\OldDefault\meetings",
                r"D:\Custom\team\..\meetings\",
                r"d:/custom/./meetings",
                "  ",
            ],
        );
        assert_eq!(
            s.meeting_storage_history,
            vec![r"D:\OldDefault\meetings", r"D:\Custom\meetings"]
        );
        save(&s);
        assert_eq!(load().meeting_storage_history, s.meeting_storage_history);
        match old {
            Some(v) => unsafe { std::env::set_var("APPDATA", v) },
            None => unsafe { std::env::remove_var("APPDATA") },
        }
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn portable_data_migration_rewrites_default_meeting_history_without_blind_copy() {
        let base =
            std::env::temp_dir().join(format!("crabpad_portable_meetings_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let from = base.join("app");
        let to = base.join("Data");
        std::fs::create_dir_all(from.join("meetings/P/20260911/m1")).unwrap();
        std::fs::write(from.join("meetings/P/20260911/m1/meeting.json"), "{}").unwrap();
        std::fs::write(
            from.join("settings.json"),
            json!({"meetingStorageHistory":[from.join("meetings").to_string_lossy()]}).to_string(),
        )
        .unwrap();
        migrate_data(&from, &to).unwrap();
        assert!(
            !to.join("meetings/P/20260911/m1/meeting.json").exists(),
            "meeting migration is orchestrated by main with transactional validation"
        );
        let saved: Value =
            serde_json::from_str(&std::fs::read_to_string(to.join("settings.json")).unwrap())
                .unwrap();
        assert_eq!(
            saved["meetingStorageHistory"][0],
            to.join("meetings").to_string_lossy().as_ref()
        );
        let _ = std::fs::remove_dir_all(base);
    }

    /// set_workspace_alias：设置/清除/trim/长度上限/路径未在列表
    #[test]
    fn set_workspace_alias_set_clear_and_guards() {
        let mut s = Settings::default();
        push_recent_workspace(&mut s, "D:\\proj\\te");
        // 设置：trim 后非空
        assert!(set_workspace_alias(&mut s, "D:\\proj\\te", "  工作区甲  "));
        assert_eq!(s.recent_workspaces[0].alias.as_deref(), Some("工作区甲"));
        // 大小写不敏感定位
        assert!(set_workspace_alias(&mut s, "d:\\PROJ\\TE", "乙"));
        assert_eq!(s.recent_workspaces[0].alias.as_deref(), Some("乙"));
        // 空串/纯空白 = 清除
        assert!(set_workspace_alias(&mut s, "D:\\proj\\te", "   "));
        assert!(s.recent_workspaces[0].alias.is_none());
        // 超长（>64 字符）拒绝：不改原值
        assert!(set_workspace_alias(&mut s, "D:\\proj\\te", "丙"));
        let long = "长".repeat(65);
        assert!(!set_workspace_alias(&mut s, "D:\\proj\\te", &long));
        assert_eq!(s.recent_workspaces[0].alias.as_deref(), Some("丙"));
        // 恰 64 字符可设
        let ok64 = "a".repeat(64);
        assert!(set_workspace_alias(&mut s, "D:\\proj\\te", &ok64));
        // 路径未在最近列表：无操作
        assert!(!set_workspace_alias(&mut s, "D:\\nope", "x"));
    }
}

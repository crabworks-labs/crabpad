//! 应用数据根与持久化（R4）：settings.json / session.json / backup\ / 最近工作区
//! / 最近文件 / 工作区别名。
//!
//! 对齐老架构（src/settings.rs + src/session.rs + src/backup.rs）的**存储语义**，
//! 但按 V 线职责划分收口到单模块：数据根判定 / 落盘 / 读回 / 备份生命周期。
//! 业务命令处理留在 appshell（桥白名单 + 回包线形）。
//!
//! 数据根判定（老架构 data_root_at 同口径，**便携 marker 文件是唯一权威**）：
//!   exe 同目录 `Data\portable.marker` 存在 → `<exe>\Data`
//!   否则 → `%APPDATA%\CrabPadVline`
//! 无 APPDATA → None（调用方静默跳过落盘，绝不 panic）。
//!
//! 纯函数化：所有落盘入口都收 `Option<&Path>` 根参数，单测注入临时目录，
//! 永不污染真实 %APPDATA%（老架构 APPDATA_ENV_LOCK 串行化那套教训不必重演）。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

/// 便携模式标记文件名（exe 同级 Data\ 下存在该文件 → 全部数据入 Data\）
pub const PORTABLE_MARKER: &str = "portable.marker";

/// 单标签会话文本上限（超限丢文本仅留条目，防 session.json 膨胀）
/// —— 与老架构 src/session.rs MAX_TAB_TEXT_BYTES 同值
pub const MAX_TAB_TEXT_BYTES: usize = 2 * 1024 * 1024;

/// 最近工作区条数上限（老架构 truncate(10)）
pub const MAX_RECENT_WORKSPACES: usize = 10;

// ---------- 数据根 ----------

/// 非便携（安装版）落盘目录名，`%APPDATA%\` 与 `%LOCALAPPDATA%\` 下同名。
///
/// 热修 §6.2 改判：原设计是「与老架构同源便于对比」，但两边用的是**同一组文件名**
/// （`settings.json` / `session.json`）——预览版一启动就把用户在用的老版设置和会话
/// 快照覆盖了，是用户数据面的破坏性副作用。隔离根的代价（对比时各配一次设置）远小于
/// 覆盖真实数据的代价，故 V 线用独立目录名。
pub const APPDATA_FOLDER: &str = "CrabPadVline";

/// exe 所在目录（std::env::current_exe 已足够——本 crate 其余处同口径，
/// 不为取一个目录名引入新的 windows-sys feature）
pub fn exe_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.parent().map(Path::to_path_buf)
}

/// 数据根判定（纯函数版，便于测试）：便携 marker 存在 → `<exe>\Data`；
/// 否则 `appdata\CrabPadVline`；两者皆无 → None。
pub fn data_root_at(exe_dir: Option<&Path>, appdata: Option<&Path>) -> Option<PathBuf> {
    if let Some(exe) = exe_dir {
        let data = exe.join("Data");
        if data.join(PORTABLE_MARKER).is_file() {
            return Some(data);
        }
    }
    appdata.map(|base| base.join(APPDATA_FOLDER))
}

/// 当前生效数据根。
///
/// `CRABPAD_DATA_ROOT` 环境变量可覆盖（老架构 MEETING_CONFIG_ROOT_OVERRIDE 同模式）：
/// 冒烟沙箱 / 单测需要完全隔离的真实落盘时，避免污染用户 %APPDATA%\CrabPadVline。
pub fn data_root() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("CRABPAD_DATA_ROOT") {
        let p = PathBuf::from(dir);
        if !p.as_os_str().is_empty() {
            return Some(p);
        }
    }
    let appdata = std::env::var_os("APPDATA").map(PathBuf::from);
    data_root_at(exe_dir().as_deref(), appdata.as_deref())
}

/// 便携模式当前生效判定（权威 = marker 文件，非 settings 记录值）
pub fn is_portable() -> bool {
    std::env::var_os("CRABPAD_DATA_ROOT").is_none()
        && exe_dir()
            .map(|e| e.join("Data").join(PORTABLE_MARKER).is_file())
            .unwrap_or(false)
}

// ---------- 树读写小工具（原子写：tmp + rename） ----------

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp-write");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

fn read_json(path: &Path) -> Option<Value> {
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str::<Value>(&raw).ok()
}

// ---------- AppStore：settings.json 单文档 ----------

/// settings.json 文档宿主（editor 子树 / 最近文件 / 最近工作区 + 别名）。
/// 老架构把三者都放在 settings.json 顶层（window/recent/recentWorkspaces/editor/
/// cache），此处沿用同文件同键名——**同一份设置文件两个架构可互读**。
#[derive(Clone, Debug)]
pub struct AppStore {
    root: Option<PathBuf>,
    doc: Value,
}

impl AppStore {
    /// 指定根加载（测试注入用）；None 根 = 只读空文档，落盘静默跳过
    pub fn at(root: Option<PathBuf>) -> Self {
        let doc = root
            .as_deref()
            .and_then(|r| read_json(&r.join("settings.json")))
            .filter(Value::is_object)
            .unwrap_or_else(|| json!({}));
        Self { root, doc }
    }

    /// 真实数据根加载
    pub fn load() -> Self {
        Self::at(data_root())
    }

    /// 无根（纯内存）实例：绝不触盘——单测与隔离场景用
    pub fn in_memory() -> Self {
        Self::at(None)
    }

    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    /// editor 子树（前端 EditorSettings；宿主权威）
    pub fn editor(&self) -> Value {
        self.doc
            .get("editor")
            .cloned()
            .unwrap_or_else(|| json!({}))
    }

    pub fn set_editor(&mut self, v: &Value) {
        if v.is_object() {
            self.doc["editor"] = v.clone();
        }
    }

    fn save(&self) -> bool {
        let Some(root) = self.root.as_deref() else { return false };
        write_atomic(&root.join("settings.json"), self.doc.to_string().as_bytes()).is_ok()
    }

    /// 落盘（显式入口——settingsPut 每次改后调用）
    pub fn persist(&self) {
        let _ = self.save();
    }

    /// 落盘并回报结果（A.23 会议设置/档案面要如实上报「已生效但写入失败」；
    /// 无根内存实例恒 false）
    pub fn persist_checked(&self) -> bool {
        self.save()
    }

    // ----- 最近文件 -----

    pub fn recent_files(&self) -> Vec<String> {
        self.doc
            .get("recent")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// 最近文件置顶去重截断 ≤10（老架构 push_recent 同语义）
    pub fn push_recent_file(&mut self, path: &str) {
        let mut list = self.recent_files();
        list.retain(|p| !p.eq_ignore_ascii_case(path));
        list.insert(0, path.to_string());
        list.truncate(10);
        self.doc["recent"] = json!(list);
    }

    // ----- 最近工作区 -----

    /// (path, alias) 列表，顺序即置顶顺序
    pub fn recent_workspaces(&self) -> Vec<(String, Option<String>)> {
        let Some(arr) = self.doc.get("recentWorkspaces").and_then(Value::as_array) else {
            return Vec::new();
        };
        arr.iter()
            .filter_map(|v| match v {
                // 旧格式（纯字符串数组）与新格式（记录数组）双读——老架构兼容口径
                Value::String(p) => Some((p.clone(), None)),
                Value::Object(o) => {
                    let path = o.get("path")?.as_str()?.to_string();
                    let alias = o
                        .get("alias")
                        .and_then(Value::as_str)
                        .filter(|a| !a.is_empty())
                        .map(str::to_string);
                    Some((path, alias))
                }
                _ => None,
            })
            .take(MAX_RECENT_WORKSPACES)
            .collect()
    }

    fn store_recent_workspaces(&mut self, list: &[(String, Option<String>)]) {
        let arr: Vec<Value> = list
            .iter()
            .map(|(p, a)| match a {
                Some(alias) => json!({ "path": p, "alias": alias }),
                None => json!({ "path": p }),
            })
            .collect();
        self.doc["recentWorkspaces"] = json!(arr);
    }

    /// 置顶去重截断 10（重复打开保留已有别名，路径大小写以本次为准）
    pub fn push_recent_workspace(&mut self, path: &str) {
        let mut list = self.recent_workspaces();
        let mut rec = match list
            .iter()
            .position(|(p, _)| p.eq_ignore_ascii_case(path))
        {
            Some(i) => list.remove(i),
            None => (path.to_string(), None),
        };
        rec.0 = path.to_string();
        list.insert(0, rec);
        list.truncate(MAX_RECENT_WORKSPACES);
        self.store_recent_workspaces(&list);
    }

    /// 移除记录（大小写不敏感；仅删记录，不影响当前工作区）
    pub fn remove_recent_workspace(&mut self, path: &str) {
        let list: Vec<_> = self
            .recent_workspaces()
            .into_iter()
            .filter(|(p, _)| !p.eq_ignore_ascii_case(path))
            .collect();
        self.store_recent_workspaces(&list);
    }

    /// 别名设置：trim 后空串 = 清除；>64 字符拒绝；未在列表 = 无操作（返回 false）
    pub fn set_workspace_alias(&mut self, path: &str, alias: &str) -> bool {
        let trimmed = alias.trim();
        if trimmed.chars().count() > 64 {
            return false;
        }
        let mut list = self.recent_workspaces();
        let mut hit = false;
        for (p, a) in list.iter_mut() {
            if p.eq_ignore_ascii_case(path) {
                *a = if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.to_string())
                };
                hit = true;
                break;
            }
        }
        if hit {
            self.store_recent_workspaces(&list);
        }
        hit
    }

    /// recentWorkspacesList 回包（老架构线形：paths + 可选 aliases 映射）
    pub fn recent_workspaces_reply(&self) -> String {
        let list = self.recent_workspaces();
        let paths: Vec<&str> = list.iter().map(|(p, _)| p.as_str()).collect();
        let aliases: serde_json::Map<String, Value> = list
            .iter()
            .filter_map(|(p, a)| a.as_ref().map(|a| (p.clone(), Value::String(a.clone()))))
            .collect();
        let mut out = json!({ "t": "recentWorkspacesList", "paths": paths });
        if !aliases.is_empty() {
            out["aliases"] = Value::Object(aliases);
        }
        out.to_string()
    }

    // ----- 缓存与便携（A.20：对齐老架构 settings.rs::cache + cache.rs） -----

    /// settings.json 中的 `cache.udfPath`（自定义缓存路径；未设置时返回 None）
    pub fn cache_udf_path(&self) -> Option<String> {
        self.doc
            .get("cache")
            .and_then(|c| c.get("udfPath"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    }

    fn ensure_cache_obj(&mut self) -> &mut serde_json::Map<String, Value> {
        if !self.doc.get("cache").is_some_and(Value::is_object) {
            self.doc["cache"] = json!({
                "udfPath": Value::Null,
                "portable": false,
                "cleanOnExit": false,
            });
        }
        self.doc["cache"].as_object_mut().unwrap()
    }

    /// 写入 `cache.udfPath`（重启生效）
    pub fn set_cache_udf_path(&mut self, path: Option<&str>) {
        let obj = self.ensure_cache_obj();
        obj.insert(
            "udfPath".to_string(),
            match path {
                Some(p) => Value::String(p.to_string()),
                None => Value::Null,
            },
        );
    }

    /// 读取 `cache.cleanOnExit`
    pub fn cache_clean_on_exit(&self) -> bool {
        self.doc
            .get("cache")
            .and_then(|c| c.get("cleanOnExit"))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    /// 写入 `cache.cleanOnExit`
    pub fn set_cache_clean_on_exit(&mut self, flag: bool) {
        let obj = self.ensure_cache_obj();
        obj.insert("cleanOnExit".to_string(), Value::Bool(flag));
    }

    /// 当前期望的缓存目录（优先级：便携 `Data\Cache` > 自定义 `udfPath` > `<root>\Cache` > `%LOCALAPPDATA%\CrabPadVline\Cache`）
    pub fn active_udf(&self) -> Option<PathBuf> {
        if is_portable() {
            return exe_dir().map(|e| e.join("Data").join("Cache"));
        }
        if let Some(p) = self.cache_udf_path() {
            return Some(PathBuf::from(p));
        }
        if let Some(r) = self.root.as_deref() {
            return Some(r.join("Cache"));
        }
        std::env::var_os("LOCALAPPDATA").map(|base| PathBuf::from(base).join(APPDATA_FOLDER).join("Cache"))
    }

    // ----- 插件启用状态（A.20：对齐老架构 settings.rs::plugin_enabled / set_plugin_enabled） -----

    /// 插件启用状态读取：`plugins.enabled[id]` 缺项或形状损坏一律返回 true（装了即启用）
    pub fn plugin_enabled(&self, id: &str) -> bool {
        self.doc
            .get("plugins")
            .and_then(|p| p.get("enabled"))
            .and_then(|e| e.get(id))
            .and_then(Value::as_bool)
            .unwrap_or(true)
    }

    /// 插件启用状态写入：维护 `plugins.enabled[id] = enabled`
    pub fn set_plugin_enabled(&mut self, id: &str, enabled: bool) {
        let mut obj = self
            .doc
            .get("plugins")
            .and_then(|p| p.get("enabled"))
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        obj.insert(id.to_string(), Value::Bool(enabled));
        self.doc["plugins"] = json!({ "enabled": obj });
    }
}

/// 递归统计目录体积（字节；对齐老架构 `src/cache.rs::dir_size_capped`）。
/// 文件数超 `max_files` 返回 `None`（调用方回 `-1` 表示未知）；目录不存在返回 `Some(0)`。
pub fn dir_size_capped(dir: &Path, max_files: usize) -> Option<u64> {
    let mut stack = vec![dir.to_path_buf()];
    let mut files = 0usize;
    let mut total = 0u64;
    while let Some(cur) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&cur) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_dir() {
                stack.push(entry.path());
            } else {
                files += 1;
                if files > max_files {
                    return None;
                }
                total += meta.len();
            }
        }
    }
    Some(total)
}

/// 目录可写探测：建目录 + 写探测文件 + 删除（对齐老架构 `src/cache.rs::probe_writable`）
pub fn probe_writable(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("无法创建目录: {e}"))?;
    let probe = dir.join(".crabpad-probe");
    std::fs::write(&probe, b"probe").map_err(|e| format!("目录不可写: {e}"))?;
    let _ = std::fs::remove_file(&probe);
    Ok(())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let target = dst.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn migrate_data_between(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| format!("创建迁移目标失败: {e}"))?;
    for name in ["settings.json", "session.json"] {
        let src = from.join(name);
        if src.is_file() {
            std::fs::copy(&src, to.join(name)).map_err(|e| format!("迁移 {name} 失败: {e}"))?;
        }
    }
    let src_backup = from.join("backup");
    if src_backup.is_dir() {
        copy_dir_recursive(&src_backup, &to.join("backup"))
            .map_err(|e| format!("迁移备份目录失败: {e}"))?;
    }
    let src_plugins = from.join("plugins");
    if src_plugins.is_dir() {
        copy_dir_recursive(&src_plugins, &to.join("plugins"))
            .map_err(|e| format!("迁移插件目录失败: {e}"))?;
    }
    Ok(())
}

/// 便携模式切换核心（显式注入 `exe_dir` 与 `appdata_root`，对齐老架构 `settings::set_portable_at`）：
/// 迁移 `settings.json` / `session.json` / `backup\` / `plugins\`，维护 `Data\portable.marker`。
pub fn set_portable_at(
    exe_dir: &Path,
    appdata_root: Option<&Path>,
    enabled: bool,
) -> Result<(), String> {
    let data = exe_dir.join("Data");
    let marker = data.join(PORTABLE_MARKER);
    if enabled {
        if marker.is_file() {
            return Ok(());
        }
        std::fs::create_dir_all(&data)
            .map_err(|e| format!("创建 Data 目录失败（程序目录可能无写入权限）: {e}"))?;
        if let Some(src) = appdata_root.filter(|p| p.is_dir()) {
            migrate_data_between(src, &data)?;
        }
        std::fs::write(&marker, b"CrabPad portable")
            .map_err(|e| format!("写入便携标记失败: {e}"))?;
        Ok(())
    } else {
        if !marker.is_file() {
            return Ok(());
        }
        let dst = appdata_root.ok_or_else(|| "无 APPDATA 环境，无法迁回".to_string())?;
        std::fs::create_dir_all(dst).map_err(|e| format!("创建设置目录失败: {e}"))?;
        migrate_data_between(&data, dst)?;
        let _ = std::fs::remove_file(&marker);
        Ok(())
    }
}

/// 便携模式切换（真实路径；若设置了 `CRABPAD_DATA_ROOT` 沙箱覆盖，则在该沙箱下模拟 exe/appdata 双目录以免污染宿主环境）
pub fn set_portable(enabled: bool) -> Result<(), String> {
    if let Some(override_root) = std::env::var_os("CRABPAD_DATA_ROOT") {
        let base = PathBuf::from(override_root);
        if !base.as_os_str().is_empty() {
            return set_portable_at(&base, Some(&base), enabled);
        }
    }
    let exe = exe_dir().ok_or_else(|| "无法定位程序目录".to_string())?;
    let appdata = std::env::var_os("APPDATA").map(|base| PathBuf::from(base).join(APPDATA_FOLDER));
    set_portable_at(&exe, appdata.as_deref(), enabled)
}

/// 插件 id 合法形：`^[a-z0-9][a-z0-9-]*$`，长度 ≤ 64（对齐老架构 `plugins::is_valid_plugin_id`）
pub fn is_valid_plugin_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars()
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// 16 个系统内置插件 id（P6：可禁用不可卸载）
pub const SYSTEM_PLUGIN_IDS: &[&str] = &[
    "crabpad-lang-config",
    "crabpad-lang-cpp",
    "crabpad-lang-csharp",
    "crabpad-lang-go",
    "crabpad-lang-java",
    "crabpad-lang-json",
    "crabpad-lang-lua",
    "crabpad-lang-markdown",
    "crabpad-lang-php",
    "crabpad-lang-python",
    "crabpad-lang-rust",
    "crabpad-lang-shell",
    "crabpad-lang-sql",
    "crabpad-lang-svg",
    "crabpad-lang-web",
    "crabpad-lang-xml",
];

pub fn is_system_plugin_id(id: &str) -> bool {
    SYSTEM_PLUGIN_IDS.contains(&id)
}

/// 卸载磁盘插件（对齐老架构 `plugins::remove`）：校验 id、拒系统内置插件、删除 `<plugins_root>\<id>` 目录
pub fn remove_plugin_dir(plugins_root: &Path, id: &str) -> Result<(), String> {
    if !is_valid_plugin_id(id) {
        return Err(format!("非法插件 id: {id}"));
    }
    if is_system_plugin_id(id) {
        return Err("系统内置插件不可卸载".into());
    }
    let dir = plugins_root.join(id);
    if !dir.is_dir() {
        return Err("插件目录不存在".into());
    }
    std::fs::remove_dir_all(&dir).map_err(|e| format!("删除失败（目录可能被占用）: {e}"))
}

// ---------- 会话快照 ----------

/// 单标签规整：字段缺省补默认；文本超 2MB 置空且 dirty=false
pub fn normalize_session_tab(tab: &Value) -> Value {
    let text = tab.get("text").and_then(Value::as_str).unwrap_or("");
    let oversize = text.len() > MAX_TAB_TEXT_BYTES;
    json!({
        "path": tab.get("path").filter(|p| p.is_string()).cloned().unwrap_or(Value::Null),
        "text": if oversize { "" } else { text },
        "encoding": tab.get("encoding").and_then(Value::as_str).unwrap_or("UTF-8"),
        "format": tab.get("format").and_then(Value::as_str).unwrap_or("纯文本"),
        "dirty": if oversize { false } else { tab.get("dirty").and_then(Value::as_bool).unwrap_or(false) },
        "bom": tab.get("bom").and_then(Value::as_bool).unwrap_or(false),
    })
}

/// 会话落盘：tabs 非数组时**不写文件**（防坏载荷覆盖好快照）
pub fn save_session(root: Option<&Path>, session: &Value) {
    let Some(root) = root else { return };
    let Some(arr) = session.get("tabs").and_then(Value::as_array) else {
        return;
    };
    let tabs: Vec<Value> = arr.iter().map(normalize_session_tab).collect();
    let active = session.get("active").and_then(Value::as_i64).unwrap_or(0);
    let doc = json!({ "tabs": tabs, "active": active });
    let _ = write_atomic(&root.join("session.json"), doc.to_string().as_bytes());
}

/// 会话读回：缺失/损坏/tabs 非数组或为空 → None（前端收到 null 即不等待恢复）
pub fn load_session(root: Option<&Path>) -> Option<Value> {
    let v = read_json(&root?.join("session.json"))?;
    let tabs = v.get("tabs")?.as_array()?;
    if tabs.is_empty() {
        return None;
    }
    Some(v)
}

// ---------- 崩溃备份 ----------

/// FNV-1a 32 位（备份文件名去重后缀；无需密码学强度）
pub fn fnv1a(bytes: &[u8]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for &b in bytes {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// 备份文件名：全路径净化（Windows 禁用字符 → '_'，截断 64 字符）+ '-' + 8 位 hex + .bak
pub fn backup_name(full_path: &str) -> String {
    let sanitized: String = full_path
        .chars()
        .map(|c| match c {
            ':' | '\\' | '/' | '<' | '>' | '"' | '|' | '?' | '*' => '_',
            _ => c,
        })
        .collect();
    let prefix: String = sanitized.chars().take(64).collect();
    format!("{prefix}-{:08x}.bak", fnv1a(full_path.as_bytes()))
}

fn backup_dir(root: Option<&Path>) -> Option<PathBuf> {
    root.map(|r| r.join("backup"))
}

fn index_path(dir: &Path) -> PathBuf {
    dir.join("index.json")
}

fn load_index(dir: &Path) -> BTreeMap<String, String> {
    let Some(Value::Object(map)) = read_json(&index_path(dir)) else {
        return BTreeMap::new();
    };
    map.into_iter()
        .filter_map(|(k, v)| v.as_str().map(|s| (k, s.to_string())))
        .collect()
}

fn save_index(dir: &Path, index: &BTreeMap<String, String>) {
    let map: serde_json::Map<String, Value> = index
        .iter()
        .map(|(k, v)| (k.clone(), Value::String(v.clone())))
        .collect();
    let _ = write_atomic(&index_path(dir), Value::Object(map).to_string().as_bytes());
}

/// 写入一条备份（UTF-8 无 BOM——备份是恢复工件而非往返文件）并登记 index
pub fn write_backup(root: Option<&Path>, full_path: &str, text: &str) {
    let Some(dir) = backup_dir(root) else { return };
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let name = backup_name(full_path);
    if std::fs::write(dir.join(&name), text.as_bytes()).is_err() {
        return;
    }
    let mut index = load_index(&dir);
    index.insert(name, full_path.to_string());
    save_index(&dir, &index);
}

/// 读回备份文本（确定性命名定位，无需 index；不存在/读失败 → Err）
pub fn read_backup(root: Option<&Path>, full_path: &str) -> Result<String, String> {
    let dir = backup_dir(root).ok_or("无数据根目录，备份不可用")?;
    std::fs::read_to_string(dir.join(backup_name(full_path)))
        .map_err(|_| "未找到该文件的备份".to_string())
}

/// 启动检测：枚举 index 中「原文件存在且 bak 不比它旧」的条目；返回 (原路径, bak 名) 按路径排序
///
/// 「更新」判据用 `>=` 而非 `>`：NTFS 时间戳精度约 1ms，保存前连续写原文件与 bak
/// 极易落在同一刻度（实测 177/200 相等）。备份目录中残留 bak 本身就意味着它写于
/// 原文件最近一次落盘之后——`clear_for` 会在保存成功时删除 bak，故相等必须计为候选，
/// 否则崩溃恢复会静默漏报用户的未保存草稿。
pub fn list_recoverable(root: Option<&Path>) -> Vec<(String, String)> {
    let Some(dir) = backup_dir(root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (name, original) in load_index(&dir) {
        let (Ok(bak_meta), Ok(file_meta)) =
            (std::fs::metadata(dir.join(&name)), std::fs::metadata(&original))
        else {
            continue;
        };
        let (Ok(bt), Ok(ft)) = (bak_meta.modified(), file_meta.modified()) else {
            continue;
        };
        if bt >= ft {
            out.push((original, name));
        }
    }
    out.sort();
    out
}

/// 删除指定路径的备份（该文件保存成功后调用——文件已比 bak 新，备份使命完成）
pub fn clear_for(root: Option<&Path>, full_path: &str) {
    let Some(dir) = backup_dir(root) else { return };
    let name = backup_name(full_path);
    let _ = std::fs::remove_file(dir.join(&name));
    let mut index = load_index(&dir);
    if index.remove(&name).is_some() {
        save_index(&dir, &index);
    }
}

/// 清空备份目录（正常退出 / 横幅「忽略并清除」）：*.bak + index.json
pub fn clear_all(root: Option<&Path>) {
    let Some(dir) = backup_dir(root) else { return };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        let ours = p.extension().map(|x| x == "bak").unwrap_or(false)
            || p.file_name().map(|n| n == "index.json").unwrap_or(false);
        if ours {
            let _ = std::fs::remove_file(p);
        }
    }
}

// ---------- 工作区目录列举 ----------

/// 目录条目（workspaceEntries 回包单元）
pub struct DirEntryInfo {
    pub name: String,
    pub dir: bool,
    pub size: u64,
}

/// 列一层目录（老架构 host::list_dir 同语义：目录优先 + 大小写不敏感名序）
pub fn list_dir(path: &str) -> Result<Vec<DirEntryInfo>, String> {
    let rd = std::fs::read_dir(path).map_err(|e| format!("无法读取目录: {e}"))?;
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let Ok(ft) = entry.file_type() else { continue };
        let dir = ft.is_dir();
        let name = entry.file_name().to_string_lossy().into_owned();
        let size = if dir {
            0
        } else {
            entry.metadata().map(|m| m.len()).unwrap_or(0)
        };
        out.push(DirEntryInfo { name, dir, size });
    }
    out.sort_by(|a, b| match (a.dir, b.dir) {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
    });
    Ok(out)
}

/// workspaceEntries 回包（成功无 error 键；失败 entries 空 + error）
pub fn workspace_entries_reply(path: &str) -> String {
    match list_dir(path) {
        Ok(entries) => {
            let arr: Vec<Value> = entries
                .iter()
                .map(|e| json!({ "name": e.name, "dir": e.dir, "size": e.size }))
                .collect();
            json!({ "t": "workspaceEntries", "path": path, "entries": arr }).to_string()
        }
        Err(e) => json!({
            "t": "workspaceEntries",
            "path": path,
            "entries": [],
            "error": e,
        })
        .to_string(),
    }
}

/// recoveryCandidates 回包（无候选返回 None——老架构「无候选不下发」）
pub fn recovery_candidates_reply(root: Option<&Path>) -> Option<String> {
    let cands = list_recoverable(root);
    if cands.is_empty() {
        return None;
    }
    let files: Vec<Value> = cands
        .iter()
        .map(|(path, bak)| json!({ "path": path, "bak": bak }))
        .collect();
    Some(json!({ "t": "recoveryCandidates", "files": files }).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    fn temp_root(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("crabpad_r4_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn set_mtime(path: &Path, t: SystemTime) {
        let f = std::fs::File::options().write(true).open(path).unwrap();
        f.set_times(std::fs::FileTimes::new().set_modified(t)).unwrap();
    }

    /// 数据根判定：marker 存在走便携根；否则走 %APPDATA%\CrabPadVline；皆无 → None
    #[test]
    fn data_root_portable_marker_is_authority() {
        let exe = temp_root("dataroot_exe");
        let appdata = temp_root("dataroot_appdata");
        assert_eq!(
            data_root_at(Some(&exe), Some(&appdata)),
            Some(appdata.join(APPDATA_FOLDER)),
            "无 marker 应走 APPDATA"
        );
        std::fs::create_dir_all(exe.join("Data")).unwrap();
        std::fs::write(exe.join("Data").join(PORTABLE_MARKER), "1").unwrap();
        assert_eq!(
            data_root_at(Some(&exe), Some(&appdata)),
            Some(exe.join("Data")),
            "marker 存在应走便携根"
        );
        assert_eq!(data_root_at(Some(&exe), None), Some(exe.join("Data")));
        assert_eq!(data_root_at(None, None), None, "无根应 None 而非 panic");
        let _ = std::fs::remove_dir_all(&exe);
        let _ = std::fs::remove_dir_all(&appdata);
    }

    /// 最近工作区：置顶去重截断 10、重开保留别名以本次大小写为准、大小写不敏感移除
    #[test]
    fn recent_workspaces_dedup_alias_remove() {
        let root = temp_root("ws_recent");
        let mut st = AppStore::at(Some(root.clone()));
        for i in 0..12 {
            st.push_recent_workspace(&format!("D:\\ws{i}"));
        }
        assert_eq!(st.recent_workspaces().len(), MAX_RECENT_WORKSPACES);
        assert_eq!(st.recent_workspaces()[0].0, "D:\\ws11");

        assert!(st.set_workspace_alias("d:\\ws5", "  测试别名  "), "别名应设置成功");
        assert_eq!(
            st.recent_workspaces()
                .iter()
                .find(|(p, _)| p.eq_ignore_ascii_case("d:\\ws5"))
                .and_then(|(_, a)| a.clone())
                .as_deref(),
            Some("测试别名"),
            "别名应 trim 后保存"
        );
        st.push_recent_workspace("d:\\WS5");
        assert_eq!(st.recent_workspaces()[0].0, "d:\\WS5", "重开路径以本次大小写为准");
        assert_eq!(
            st.recent_workspaces()[0].1.as_deref(),
            Some("测试别名"),
            "重开应保留别名"
        );
        assert_eq!(st.recent_workspaces().len(), MAX_RECENT_WORKSPACES);

        // 空别名 = 清除；超 64 字符拒绝；未在列表无操作
        assert!(st.set_workspace_alias("d:\\ws5", "   "));
        assert_eq!(st.recent_workspaces()[0].1, None, "空别名应清除");
        assert!(!st.set_workspace_alias("d:\\ws5", &"字".repeat(65)), "超长应拒绝");
        assert!(!st.set_workspace_alias("D:\\never", "x"), "未在列表应返回 false");

        st.remove_recent_workspace("D:\\WS10");
        assert!(
            !st.recent_workspaces()
                .iter()
                .any(|(p, _)| p.eq_ignore_ascii_case("d:\\ws10")),
            "移除应大小写不敏感"
        );

        // 落盘往返 + 回包线形
        st.persist();
        let re = AppStore::at(Some(root.clone()));
        assert_eq!(re.recent_workspaces()[0].0, "d:\\WS5");
        let v: Value = serde_json::from_str(&re.recent_workspaces_reply()).unwrap();
        assert_eq!(v["t"], "recentWorkspacesList");
        assert!(v["paths"].as_array().unwrap().len() >= 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 旧格式（字符串数组）兼容读取：alias 全 None
    #[test]
    fn recent_workspaces_legacy_shape_and_editor_roundtrip() {
        let root = temp_root("ws_legacy");
        std::fs::write(
            root.join("settings.json"),
            r#"{"recentWorkspaces":["D:\\a","D:\\b",42,"D:\\c"],"editor":{"theme":"green"}}"#,
        )
        .unwrap();
        let st = AppStore::at(Some(root.clone()));
        let list = st.recent_workspaces();
        assert_eq!(list.len(), 3, "非字符串项应跳过");
        assert!(list.iter().all(|(_, a)| a.is_none()));
        assert_eq!(st.editor()["theme"], "green");

        let mut st = AppStore::at(Some(root.clone()));
        st.set_editor(&json!({"theme": "dark", "fontSize": 15}));
        st.persist();
        let re = AppStore::at(Some(root.clone()));
        assert_eq!(re.editor()["theme"], "dark");
        assert_eq!(re.editor()["fontSize"], 15);
        // 非对象 editor 不写（防坏载荷）
        st.set_editor(&json!("bogus"));
        assert_eq!(st.editor()["theme"], "dark");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 会话往返：规整默认值 / BOM 位 / 超 2MB 丢文本置脏 false / 坏载荷不覆盖 / 空表 None
    #[test]
    fn session_roundtrip_and_guards() {
        let root = temp_root("session");
        assert!(load_session(Some(&root)).is_none(), "无文件应 None");

        // 坏载荷（tabs 非数组）不写文件
        save_session(Some(&root), &json!({"tabs": "x", "active": 0}));
        assert!(!root.join("session.json").exists(), "坏载荷不应落盘");

        // 空表 → 落盘但读回 None（前端不等待恢复）
        save_session(Some(&root), &json!({"tabs": [], "active": 0}));
        assert!(load_session(Some(&root)).is_none());

        let big = "x".repeat(MAX_TAB_TEXT_BYTES + 1);
        save_session(
            Some(&root),
            &json!({
                "tabs": [
                    {"path": "C:/a.md", "text": "内容", "encoding": "GBK", "format": "Markdown", "dirty": true, "bom": true},
                    {"path": null, "text": big, "dirty": true},
                ],
                "active": 1,
            }),
        );
        let v = load_session(Some(&root)).expect("应读回");
        let tabs = v["tabs"].as_array().unwrap();
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs[0]["bom"], true, "BOM 位应往返");
        assert_eq!(tabs[0]["encoding"], "GBK");
        assert_eq!(tabs[1]["text"], "", "超 2MB 应丢文本");
        assert_eq!(tabs[1]["dirty"], false, "超 2MB 应置 dirty=false");
        assert_eq!(tabs[1]["path"], Value::Null, "缺省 path 应补 null");
        assert_eq!(v["active"], 1);

        // 无根：静默跳过，绝不 panic
        save_session(None, &json!({"tabs": [{"text": "x"}], "active": 0}));
        assert!(load_session(None).is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 备份全周期：FNV 向量 / 命名形状 / 往返 / 候选 mtime 判据 / 单清 / 全清
    #[test]
    fn backup_lifecycle() {
        assert_eq!(fnv1a(b""), 0x811c_9dc5);
        assert_eq!(fnv1a(b"a"), 0xe40c_292c);
        assert_eq!(fnv1a(b"foobar"), 0xbf9c_f968);

        let n = backup_name("C:\\Users\\蟹\\a.md");
        assert!(!n.contains(':') && !n.contains('\\') && !n.contains('/'), "禁用字符应净化: {n}");
        assert!(n.ends_with(".bak"));
        let hash = n.trim_end_matches(".bak").rsplit('-').next().unwrap();
        assert_eq!(hash.len(), 8);
        assert!(hash.bytes().all(|b| b.is_ascii_hexdigit()));
        let long1 = "C:\\".to_string() + &"x".repeat(300) + "1.md";
        let long2 = "C:\\".to_string() + &"x".repeat(300) + "2.md";
        assert!(backup_name(&long1).len() < 100);
        assert_ne!(backup_name(&long1), backup_name(&long2), "截断后仍需可区分");

        let root = temp_root("backup");
        let src = temp_root("backup_src");
        let a = src.join("a.md");
        std::fs::write(&a, "old").unwrap();
        set_mtime(&a, SystemTime::now() - Duration::from_secs(10));

        write_backup(Some(&root), &a.to_string_lossy(), "recovered text");
        assert_eq!(
            read_backup(Some(&root), &a.to_string_lossy()).unwrap(),
            "recovered text"
        );
        let cands = list_recoverable(Some(&root));
        assert_eq!(cands.len(), 1, "bak 新于文件应候选");
        let reply: Value =
            serde_json::from_str(&recovery_candidates_reply(Some(&root)).unwrap()).unwrap();
        assert_eq!(reply["t"], "recoveryCandidates");
        assert_eq!(reply["files"][0]["path"], a.to_string_lossy().as_ref());

        set_mtime(&a, SystemTime::now() + Duration::from_secs(10));
        assert!(list_recoverable(Some(&root)).is_empty(), "文件更新不应候选");
        std::fs::remove_file(&a).unwrap();
        assert!(list_recoverable(Some(&root)).is_empty(), "原文件缺失应跳过");
        assert!(
            recovery_candidates_reply(Some(&root)).is_none(),
            "无候选不下发"
        );

        std::fs::write(&a, "v2").unwrap();
        set_mtime(&a, SystemTime::now() - Duration::from_secs(10));
        write_backup(Some(&root), &a.to_string_lossy(), "v3");
        assert_eq!(list_recoverable(Some(&root)).len(), 1);
        clear_for(Some(&root), &a.to_string_lossy());
        assert!(list_recoverable(Some(&root)).is_empty());
        assert!(read_backup(Some(&root), &a.to_string_lossy()).is_err());

        write_backup(Some(&root), &a.to_string_lossy(), "v4");
        clear_all(Some(&root));
        assert!(list_recoverable(Some(&root)).is_empty());
        assert!(!root.join("backup").join("index.json").exists(), "index 应一并清除");

        // 无根静默
        write_backup(None, "C:/x", "y");
        clear_all(None);
        assert!(read_backup(None, "C:/x").is_err());

        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&src);
    }

    /// A.24 P0 回归：备份「更新」判据不能只靠 `bak.mtime > file.mtime`。
    ///
    /// 复现：NTFS 时间戳精度约 1ms，同一毫秒内「写原文件 → 写 bak」可得**完全相等**
    /// 的 mtime（实测 177/200 相等）。此时 `bt > ft` 为假 → `list_recoverable` 返回空
    /// → 崩溃恢复候选漏报，用户的未保存草稿静默丢失。备份目录里存在 bak 本身就说明
    /// 它写于原文件最近一次落盘之后（`clear_for` 会在保存成功时删除 bak），故相等应
    /// 计为候选；只有 bak 明确更旧才排除。
    #[test]
    fn recoverable_equal_mtime_still_counts_as_candidate() {
        let root = temp_root("bkmt_root");
        let src = temp_root("bkmt_src");
        let a = src.join("same-ms.md");
        std::fs::write(&a, "disk-old").unwrap();

        write_backup(Some(&root), &a.to_string_lossy(), "draft-same-ms");

        // 确定性构造竞态终态：把 bak 的 mtime 拨到与原文件**完全相等**。
        // 真实路径是「同一毫秒内两次写入」（实测 177/200 相等），此处显式钉死，
        // 避免用例自身受本机时钟精度左右而在 CI 上偶发跳过。
        let ft = std::fs::metadata(&a).unwrap().modified().unwrap();
        let dir = root.join("backup");
        let bak = dir.join(backup_name(&a.to_string_lossy()));
        set_mtime(&bak, ft);
        let bt = std::fs::metadata(&bak).unwrap().modified().unwrap();
        assert_eq!(bt, ft, "前置条件：两侧 mtime 必须相等才具复现意义");

        assert_eq!(
            list_recoverable(Some(&root)).len(),
            1,
            "bak 与文件 mtime 相等时仍应报候选（否则崩溃恢复漏报草稿）"
        );
        assert!(
            recovery_candidates_reply(Some(&root)).is_some(),
            "相等时也应下发 recoveryCandidates"
        );

        // 反向不可放宽：bak 明确更旧 → 仍应排除（文件已比备份新）
        set_mtime(&a, SystemTime::now() + Duration::from_secs(10));
        assert!(
            list_recoverable(Some(&root)).is_empty(),
            "bak 更旧时不应候选"
        );

        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&src);
    }

    /// 目录列举：目录优先 + 大小写不敏感名序；失败回 error 且 entries 空
    #[test]
    fn list_dir_sorts_and_reports_errors() {
        let root = temp_root("listdir");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::create_dir_all(root.join("Alpha")).unwrap();
        std::fs::write(root.join("b.txt"), "b").unwrap();
        std::fs::write(root.join("A.md"), "#a").unwrap();

        let entries = list_dir(&root.to_string_lossy()).unwrap();
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["Alpha", "sub", "A.md", "b.txt"], "目录优先再名序");
        assert!(entries[0].dir);
        assert_eq!(entries[3].size, 1);
        assert_eq!(entries[0].size, 0, "目录 size 恒 0");

        let v: Value =
            serde_json::from_str(&workspace_entries_reply(&root.to_string_lossy())).unwrap();
        assert_eq!(v["t"], "workspaceEntries");
        assert_eq!(v["entries"].as_array().unwrap().len(), 4);
        assert!(v.get("error").is_none(), "成功回包不应带 error 键");

        let missing = root.join("nope");
        let v: Value =
            serde_json::from_str(&workspace_entries_reply(&missing.to_string_lossy())).unwrap();
        assert_eq!(v["entries"].as_array().unwrap().len(), 0);
        assert!(v["error"].as_str().unwrap().contains("无法读取目录"));

        let _ = std::fs::remove_dir_all(&root);
    }

    /// 最近文件置顶去重截断
    #[test]
    fn recent_files_dedup_truncate() {
        let root = temp_root("recent_files");
        let mut st = AppStore::at(Some(root.clone()));
        for i in 0..12 {
            st.push_recent_file(&format!("C:\\f{i}.txt"));
        }
        assert_eq!(st.recent_files().len(), 10);
        assert_eq!(st.recent_files()[0], "C:\\f11.txt");
        st.push_recent_file("c:\\F5.TXT");
        assert_eq!(st.recent_files()[0], "c:\\F5.TXT", "大小写不敏感去重");
        assert_eq!(
            st.recent_files()
                .iter()
                .filter(|p| p.eq_ignore_ascii_case("c:\\f5.txt"))
                .count(),
            1
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn cache_portable_and_plugin_store_helpers() {
        let root = temp_root("cache_plugin");
        let mut st = AppStore::at(Some(root.clone()));

        // cache udfPath & cleanOnExit
        assert_eq!(st.cache_udf_path(), None);
        assert!(!st.cache_clean_on_exit());
        let udf_dir = root.join("custom_udf");
        assert!(probe_writable(&udf_dir).is_ok());
        st.set_cache_udf_path(Some(&udf_dir.to_string_lossy()));
        st.set_cache_clean_on_exit(true);
        st.persist();

        let re = AppStore::at(Some(root.clone()));
        assert_eq!(
            re.cache_udf_path().as_deref(),
            Some(udf_dir.to_string_lossy().as_ref())
        );
        assert!(re.cache_clean_on_exit());

        // dir_size_capped
        std::fs::write(udf_dir.join("a.bin"), vec![0u8; 64]).unwrap();
        assert_eq!(dir_size_capped(&udf_dir, 10), Some(64));
        assert_eq!(dir_size_capped(&udf_dir, 0), None);

        // plugin_enabled & remove_plugin_dir
        assert!(st.plugin_enabled("crabpad-lang-json"));
        st.set_plugin_enabled("crabpad-lang-json", false);
        assert!(!st.plugin_enabled("crabpad-lang-json"));
        assert!(is_valid_plugin_id("crabpad-lang-toml"));
        assert!(!is_valid_plugin_id("../bad"));
        assert!(remove_plugin_dir(&root.join("plugins"), "crabpad-lang-json").is_err());

        let user_plg = root.join("plugins").join("my-plugin");
        std::fs::create_dir_all(&user_plg).unwrap();
        std::fs::write(user_plg.join("plugin.json"), "{}").unwrap();
        assert!(remove_plugin_dir(&root.join("plugins"), "my-plugin").is_ok());
        assert!(!user_plg.exists());

        // set_portable_at roundtrip
        let exe = temp_root("portable_exe");
        let appdata = temp_root("portable_appdata");
        std::fs::write(appdata.join("settings.json"), r#"{"editor":{"fontSize":16}}"#).unwrap();
        set_portable_at(&exe, Some(&appdata), true).unwrap();
        assert!(exe.join("Data").join(PORTABLE_MARKER).is_file());
        assert!(exe.join("Data").join("settings.json").is_file());

        let dst_appdata = temp_root("portable_appdata_dst");
        set_portable_at(&exe, Some(&dst_appdata), false).unwrap();
        assert!(!exe.join("Data").join(PORTABLE_MARKER).exists());
        assert!(dst_appdata.join("settings.json").is_file());

        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&exe);
        let _ = std::fs::remove_dir_all(&appdata);
        let _ = std::fs::remove_dir_all(&dst_appdata);
    }
}
//! 插件域（P-A 原生线）：系统插件 `plugins\<id>\` + 用户插件 `<data_root>\plugins\<id>\`
//! 的发现/清单校验/语言映射/资源读取。
//!
//! 与老架构（`release/webview2:src/plugins.rs`）的差异：系统插件不再内嵌 ASSETS，
//! 改为安装目录 `plugins\`（开发态回退仓库 `ui/public/plugins`）——随包资产走磁盘
//! 解析是融合后的打包约定。校验规则、清单形状与「系统插件不可卸载」语义逐条保留。
//!
//! 完全信任模型：插件代码会被执行（等同用户安装的程序），这里只做形状/路径安全
//! 校验与资源目录约束，不做权限裁决。插件资源 URL 一律 `https://app.local/plugins/<id>/<rel>`，
//! 解析后必须仍落在该插件目录内（canonicalize 前缀校验，符号链接也不越界）。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

/// 插件 API 契约版本（`engines.crabpad` 的比较基准）。
///
/// **不是** crate 的 semver：老架构拿 `CARGO_PKG_VERSION` 比，是因为那边版本恰好
/// 是 1.0.0；本工程 package 版本仍是 0.1.0，若照抄会把全部系统插件判成不兼容。
/// 插件清单里的 `^1.0` 描述的是「宿主插件 API」代际，故单独定常量。
pub(crate) const PLUGIN_API_VERSION: &str = "1.0";

/// 插件资源读取上限（main.js / 主题 JSON / 预览资源都远小于此）
const MAX_ASSET_BYTES: u64 = 8 * 1024 * 1024;

/// 单清单贡献数量上限（防滥用；与老架构同值）
const MAX_LANGUAGES: usize = 32;
const MAX_FILE_ICONS: usize = 128;
const MAX_COMMANDS: usize = 128;
const MAX_PREVIEWERS: usize = 16;
const MAX_THEMES: usize = 16;

#[derive(Clone, Debug)]
pub(crate) struct PluginEntry {
    pub id: String,
    pub dir: PathBuf,
    /// 清单原文（前端二次解析；校验失败时保留可解析的部分，解析失败为 Null）
    pub manifest: Value,
    pub error: Option<String>,
    pub system: bool,
}

/// 语言注册表：与前端 `registry.ts::mergeStaticContributions` 同语义。
/// ext → 语言 id 先到先得；语言 id 的显示名先到先得；monarch 按语言 id 取
/// 「首个声明了 monarch 的插件」（`svg` 插件只声明扩展名、`xml` 插件提供高亮）。
#[derive(Default)]
struct LangMaps {
    ext_lang: HashMap<String, String>,
    lang_name: HashMap<String, String>,
    lang_monarch: HashMap<String, Option<PathBuf>>,
}

pub(crate) struct PluginRegistry {
    user_root: Option<PathBuf>,
    entries: Vec<PluginEntry>,
    lang: LangMaps,
}

impl PluginRegistry {
    /// 产品入口：系统插件根按 exe 同级 `plugins\` → 仓库 `ui/public/plugins` 解析；
    /// 用户插件根 = 数据根下 `plugins\`。`is_enabled` 在装载期决定语言映射，
    /// 与前端「启用/禁用重启生效」语义一致（pluginList 的 enabled 标记另行实时取）。
    pub fn load(data_root: Option<&Path>, is_enabled: impl Fn(&str) -> bool) -> Self {
        Self::load_at(
            system_root_at(crate::appstore::exe_dir().as_deref()),
            data_root.map(|r| r.join("plugins")),
            is_enabled,
        )
    }

    /// 可注入根的装载（测试/工具用）；system 条目在前，各自按 id 字典序。
    pub fn load_at(
        system_root: Option<PathBuf>,
        user_root: Option<PathBuf>,
        is_enabled: impl Fn(&str) -> bool,
    ) -> Self {
        let mut entries: Vec<PluginEntry> = Vec::new();
        if let Some(root) = &system_root {
            entries.extend(scan(root, true));
        }
        if let Some(root) = &user_root {
            for e in scan(root, false) {
                // 用户插件不得顶替系统插件（同 id 以系统为准），避免重复装载
                if entries.iter().any(|s| s.id == e.id) {
                    continue;
                }
                entries.push(e);
            }
        }
        let mut lang = LangMaps::default();
        for e in &entries {
            if e.error.is_some() || !is_enabled(&e.id) {
                continue;
            }
            register_languages(e, &mut lang);
        }
        Self { user_root, entries, lang }
    }

    #[cfg(test)]
    pub fn entries(&self) -> &[PluginEntry] {
        &self.entries
    }

    /// pluginList 回包载荷：每项含 id/name/version/description/error/enabled/system/manifest。
    /// pluginsDir 恒为「用户插件目录」（即使尚不存在——管理面板据此指引用户放置插件）。
    pub fn list_payload(&self, is_enabled: impl Fn(&str) -> bool) -> (Vec<Value>, Option<String>) {
        let items = self
            .entries
            .iter()
            .map(|e| {
                json!({
                    "id": e.id,
                    "name": str_field(&e.manifest, "name").unwrap_or(""),
                    "version": str_field(&e.manifest, "version").unwrap_or(""),
                    "description": str_field(&e.manifest, "description").unwrap_or(""),
                    "error": e.error,
                    "enabled": is_enabled(&e.id),
                    "system": e.system,
                    "manifest": e.manifest,
                })
            })
            .collect();
        (items, self.user_root.as_ref().and_then(|r| r.to_str().map(str::to_string)))
    }

    /// 扩展名（可带点/任意大小写）→ 插件语言 id
    pub fn lang_for_ext(&self, ext: &str) -> Option<&str> {
        let key = norm_ext_key(ext)?;
        self.lang.ext_lang.get(&key).map(String::as_str)
    }

    /// 扩展名 → 语言显示名（aliases[0] ?? 语言 id）
    pub fn lang_display_for_ext(&self, ext: &str) -> Option<&str> {
        let lang = self.lang_for_ext(ext)?;
        self.lang.lang_name.get(lang).map(String::as_str)
    }

    /// 扩展名 → monarch JSON 内容；无高亮贡献或文件不可读为 None（不致命）
    pub fn monarch_json_for_ext(&self, ext: &str) -> Option<String> {
        let lang = self.lang_for_ext(ext)?;
        let path = self.lang.lang_monarch.get(lang)?.as_ref()?;
        std::fs::read_to_string(path).ok()
    }

    /// 插件资源读取（`https://app.local/plugins/<id>/<rel>`）：
    /// 供 QuickJS 侧 `<script src>` 与 `fetch` 使用。返回 None = 不可读/越界/文件过大。
    pub fn read_asset(&self, url: &str) -> Option<String> {
        let (id, rel) = parse_asset_url(url)?;
        let entry = self.entries.iter().find(|e| e.id == id)?;
        if entry.error.is_some() {
            return None;
        }
        let dir = std::fs::canonicalize(&entry.dir).ok()?;
        let rel = rel.replace('/', std::path::MAIN_SEPARATOR_STR);
        let path = std::fs::canonicalize(dir.join(rel)).ok()?;
        if !path.starts_with(&dir) || !path.is_file() {
            return None;
        }
        let len = std::fs::metadata(&path).ok()?.len();
        if len > MAX_ASSET_BYTES {
            return None;
        }
        std::fs::read_to_string(&path).ok()
    }
}

/// 系统插件根：安装目录 `plugins\` 优先（打包布局），开发态回退仓库资源目录。
pub(crate) fn system_root_at(exe_dir: Option<&Path>) -> Option<PathBuf> {
    if let Some(dir) = exe_dir {
        let packaged = dir.join("plugins");
        if packaged.is_dir() {
            return Some(packaged);
        }
    }
    let dev = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui/public/plugins");
    dev.is_dir().then_some(dev)
}

/// 资源 URL → (插件 id, 安全相对路径)。只认 app.local 虚拟主机下的 plugins/。
fn parse_asset_url(url: &str) -> Option<(String, String)> {
    let rest = url
        .strip_prefix("https://app.local/")
        .or_else(|| url.strip_prefix("http://app.local/"))
        .unwrap_or(url);
    let rest = rest.split(['?', '#']).next().unwrap_or(rest);
    let rest = rest.strip_prefix("plugins/")?;
    let (id, rel) = rest.split_once('/')?;
    if !crate::appstore::is_valid_plugin_id(id) || !is_safe_rel(rel) {
        return None;
    }
    Some((id.to_string(), rel.to_string()))
}

fn norm_ext_key(ext: &str) -> Option<String> {
    let e = ext.trim().to_ascii_lowercase();
    let e = e.trim_start_matches('.');
    (!e.is_empty()).then(|| e.to_string())
}

/// 插件清单扫描（目录名非法直接忽略——不给启用/卸载入口，与老架构一致）
fn scan(root: &Path, system: bool) -> Vec<PluginEntry> {
    let Ok(rd) = std::fs::read_dir(root) else { return Vec::new() };
    let mut out: Vec<PluginEntry> = Vec::new();
    for entry in rd.flatten() {
        let id = entry.file_name().to_string_lossy().into_owned();
        if !crate::appstore::is_valid_plugin_id(&id) || !entry.path().is_dir() {
            continue;
        }
        let raw = match std::fs::read_to_string(entry.path().join("plugin.json")) {
            Ok(r) => r,
            Err(_) => {
                out.push(PluginEntry {
                    id,
                    dir: entry.path(),
                    manifest: Value::Null,
                    error: Some("plugin.json 缺失或不可读".into()),
                    system,
                });
                continue;
            }
        };
        let (manifest, error) = match serde_json::from_str::<Value>(&raw) {
            Ok(v) => match validate_manifest(&id, &v) {
                Ok(()) => (v, None),
                Err(e) => (v, Some(e)),
            },
            Err(e) => (Value::Null, Some(format!("plugin.json 解析失败: {e}"))),
        };
        out.push(PluginEntry { id, dir: entry.path(), manifest, error, system });
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// 启用插件的语言贡献合并（ext 先到先得；monarch 允许「后到的插件补上」）
fn register_languages(entry: &PluginEntry, maps: &mut LangMaps) {
    let Some(langs) = entry.manifest.get("contributes").and_then(|c| c.get("languages")).and_then(Value::as_array) else {
        return;
    };
    for lang in langs {
        let Some(id) = str_field(lang, "id") else { continue };
        let display = lang
            .get("aliases")
            .and_then(Value::as_array)
            .and_then(|a| a.iter().find_map(Value::as_str))
            .filter(|s| !s.is_empty())
            .unwrap_or(id);
        maps.lang_name.entry(id.to_string()).or_insert_with(|| display.to_string());
        if let Some(exts) = lang.get("extensions").and_then(Value::as_array) {
            for ext in exts.iter().filter_map(Value::as_str) {
                if let Some(key) = norm_ext_key(ext) {
                    maps.ext_lang.entry(key).or_insert_with(|| id.to_string());
                }
            }
        }
        let monarch = str_field(lang, "monarch").map(|rel| entry.dir.join(rel));
        let slot = maps.lang_monarch.entry(id.to_string()).or_insert(None);
        if slot.is_none() && monarch.is_some() {
            *slot = monarch;
        }
    }
}

fn str_field<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

/// 插件 id 合法形（目录名/清单 id/资源 URL 首段共用）——与 appstore 同源
fn is_valid_lang_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// 清单内相对路径：非空、≤200、不以 / 开头、无反斜杠、无 ".."、无冒号、无百分号
/// （拒绝 Windows 盘符/UNC 形态与百分号编码的目录穿越）。
fn is_safe_rel(p: &str) -> bool {
    !p.is_empty()
        && p.len() <= 200
        && !p.starts_with('/')
        && !p.contains('\\')
        && !p.contains("..")
        && !p.contains(':')
        && !p.contains('%')
}

fn is_safe_color(s: &str) -> bool {
    let b = s.as_bytes();
    (b.len() == 7 || b.len() == 4) && b[0] == b'#' && b[1..].iter().all(|c| c.is_ascii_hexdigit())
}

/// engines.crabpad 兼容：仅支持 `^x.y`（同主版本且次版本 ≥）与 `>=x.y`
fn engines_ok(spec: &str) -> bool {
    let cur: Vec<u64> = PLUGIN_API_VERSION.split('.').filter_map(|p| p.parse().ok()).collect();
    let (cmaj, cmin) = (cur.first().copied().unwrap_or(0), cur.get(1).copied().unwrap_or(0));
    let spec_min = |s: &str| -> Option<(u64, u64)> {
        let parts: Vec<u64> = s.split('.').filter_map(|p| p.parse().ok()).collect();
        Some((parts.first().copied()?, parts.get(1).copied().unwrap_or(0)))
    };
    if let Some(r) = spec.strip_prefix('^') {
        matches!(spec_min(r), Some((mj, mn)) if cmaj == mj && cmin >= mn)
    } else if let Some(r) = spec.strip_prefix(">=") {
        matches!(spec_min(r), Some((mj, mn)) if cmaj > mj || (cmaj == mj && cmin >= mn))
    } else {
        false
    }
}

/// 清单校验（目录名 + 清单形状 + engines 兼容 + 引用路径安全）。
/// 规则与老架构逐条一致；新增插件只需满足这里即可被装载。
fn validate_manifest(dir: &str, manifest: &Value) -> Result<(), String> {
    let Some(obj) = manifest.as_object() else {
        return Err("plugin.json 须为对象".into());
    };
    let id = str_field(manifest, "id").ok_or("缺少 id")?;
    if !crate::appstore::is_valid_plugin_id(id) {
        return Err(format!("id 非法: {id}"));
    }
    if id != dir {
        return Err(format!("id 与目录名不一致: {id} != {dir}"));
    }
    let name = str_field(manifest, "name").ok_or("缺少 name")?;
    if name.is_empty() || name.chars().count() > 64 {
        return Err("name 须为 1-64 字符".into());
    }
    if let Some(nk) = str_field(manifest, "nameKey") {
        if nk.is_empty() || nk.len() > 64 {
            return Err("nameKey 须为 1-64 字符".into());
        }
    }
    let version = str_field(manifest, "version").ok_or("缺少 version")?;
    if version.is_empty() || version.len() > 32 {
        return Err("version 须为 1-32 字符".into());
    }
    if let Some(d) = str_field(manifest, "description") {
        if d.chars().count() > 256 {
            return Err("description 超 256 字符".into());
        }
    }
    if let Some(a) = str_field(manifest, "author") {
        if a.len() > 64 {
            return Err("author 超 64 字符".into());
        }
    }
    let engines = str_field(manifest.get("engines").unwrap_or(&Value::Null), "crabpad")
        .ok_or("缺少 engines.crabpad")?;
    if !engines_ok(engines) {
        return Err(format!("engines 不兼容（当前 {PLUGIN_API_VERSION}）: {engines}"));
    }
    match manifest.get("entry") {
        None | Some(Value::Null) => {}
        Some(Value::String(entry)) => {
            if !is_safe_rel(entry) {
                return Err(format!("entry 路径非法: {entry}"));
            }
        }
        Some(_) => return Err("entry 须为相对路径字符串或 null".into()),
    }
    if !obj.contains_key("contributes") {
        return Ok(()); // 无贡献合法（纯空插件）
    }
    let Some(c) = manifest.get("contributes").and_then(Value::as_object) else {
        return Err("contributes 须为对象".into());
    };
    let mut command_ids: Vec<&str> = Vec::new();
    if let Some(cmds) = c.get("commands") {
        let cmds = cmds.as_array().ok_or("commands 须为数组")?;
        if cmds.len() > MAX_COMMANDS {
            return Err("commands 超上限".into());
        }
        for cmd in cmds {
            let cid = str_field(cmd, "id").ok_or("command 缺少 id")?;
            if cid.is_empty()
                || cid.len() > 128
                || !cid.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '.' || ch == '_' || ch == '-')
            {
                return Err(format!("command id 非法: {cid}"));
            }
            let title = str_field(cmd, "title").ok_or("command 缺少 title")?;
            if title.is_empty() || title.chars().count() > 64 {
                return Err("command title 须为 1-64 字符".into());
            }
            match str_field(cmd, "menu").unwrap_or("") {
                "" | "format" | "edit" | "view" | "context" => {}
                other => return Err(format!("command menu 非法: {other}")),
            }
            if let Some(k) = str_field(cmd, "key") {
                if k.len() > 64 {
                    return Err("command key 超 64 字符".into());
                }
            }
            if let Some(l) = str_field(cmd, "lang") {
                if !is_valid_lang_id(l) || l.is_empty() {
                    return Err(format!("command lang 非法: {l}"));
                }
            }
            if let Some(tk) = str_field(cmd, "titleKey") {
                if tk.is_empty() || tk.len() > 64 {
                    return Err("command titleKey 须为 1-64 字符".into());
                }
            }
            command_ids.push(cid);
        }
    }
    if let Some(langs) = c.get("languages") {
        let langs = langs.as_array().ok_or("languages 须为数组")?;
        if langs.len() > MAX_LANGUAGES {
            return Err("languages 超上限".into());
        }
        for lang in langs {
            let lid = str_field(lang, "id").ok_or("language 缺少 id")?;
            if !is_valid_lang_id(lid) {
                return Err(format!("language id 非法: {lid}"));
            }
            let exts = lang.get("extensions").and_then(Value::as_array).ok_or("language 缺少 extensions")?;
            if exts.is_empty() {
                return Err("language extensions 不能为空".into());
            }
            for e in exts {
                let s = e.as_str().ok_or("extension 须为字符串")?;
                let norm = s.trim().to_ascii_lowercase();
                let norm = if norm.starts_with('.') { norm } else { format!(".{norm}") };
                if norm.len() < 2 || norm.len() > 16 || !norm[1..].chars().all(|ch| ch.is_ascii_alphanumeric()) {
                    return Err(format!("extension 非法: {s}"));
                }
            }
            if let Some(al) = lang.get("aliases").and_then(Value::as_array) {
                if al.len() > 8
                    || al.iter().any(|a| a.as_str().is_none_or(|s| s.is_empty() || s.chars().count() > 64))
                {
                    return Err("aliases 非法".into());
                }
            }
            if let Some(m) = str_field(lang, "monarch") {
                if !is_safe_rel(m) {
                    return Err(format!("monarch 路径非法: {m}"));
                }
            }
            if let Some(fm) = str_field(lang, "formatMonaco") {
                if !matches!(fm, "always" | "selection") {
                    return Err(format!("formatMonaco 非法: {fm}"));
                }
            }
            if let Some(fc) = str_field(lang, "formatCommand") {
                if fc.is_empty() || !command_ids.contains(&fc) {
                    return Err(format!("formatCommand 未在同一清单 commands 声明: {fc}"));
                }
            }
        }
    }
    if let Some(icons) = c.get("fileIcons") {
        let icons = icons.as_array().ok_or("fileIcons 须为数组")?;
        if icons.len() > MAX_FILE_ICONS {
            return Err("fileIcons 超上限".into());
        }
        for ic in icons {
            let ext = str_field(ic, "extension").ok_or("fileIcon 缺少 extension")?;
            let norm = ext.trim().to_ascii_lowercase();
            let norm = if norm.starts_with('.') { norm } else { format!(".{norm}") };
            if norm.len() < 2 || !norm[1..].chars().all(|ch| ch.is_ascii_alphanumeric()) {
                return Err(format!("fileIcon extension 非法: {ext}"));
            }
            let glyph = str_field(ic, "glyph").ok_or("fileIcon 缺少 glyph")?;
            if glyph.is_empty() || glyph.len() > 64 {
                return Err("fileIcon glyph 须为 1-64 字符".into());
            }
            if let Some(col) = str_field(ic, "color") {
                if !is_safe_color(col) {
                    return Err(format!("fileIcon color 非法: {col}"));
                }
            }
        }
    }
    if let Some(pvs) = c.get("previewers") {
        let pvs = pvs.as_array().ok_or("previewers 须为数组")?;
        if pvs.len() > MAX_PREVIEWERS {
            return Err("previewers 超上限".into());
        }
        for pv in pvs {
            let lang = str_field(pv, "language").ok_or("previewer 缺少 language")?;
            if lang.is_empty() || lang.len() > 64 {
                return Err("previewer language 非法".into());
            }
            if let Some(l) = str_field(pv, "label") {
                if l.chars().count() > 64 {
                    return Err("previewer label 超 64 字符".into());
                }
            }
        }
    }
    if let Some(themes) = c.get("themes") {
        let themes = themes.as_array().ok_or("themes 须为数组")?;
        if themes.len() > MAX_THEMES {
            return Err("themes 超上限".into());
        }
        for th in themes {
            let tid = str_field(th, "id").ok_or("theme 缺少 id")?;
            if !crate::appstore::is_valid_plugin_id(tid) {
                return Err(format!("theme id 非法: {tid}"));
            }
            if let Some(p) = str_field(th, "path") {
                if !is_safe_rel(p) {
                    return Err(format!("theme path 非法: {p}"));
                }
            }
            if let Some(l) = str_field(th, "label") {
                if l.chars().count() > 64 {
                    return Err("theme label 超 64 字符".into());
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("crabpad_plugins_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_plugin(root: &Path, id: &str, manifest: &str) {
        let dir = root.join(id);
        std::fs::create_dir_all(dir.join("lang")).unwrap();
        std::fs::write(dir.join("plugin.json"), manifest).unwrap();
        std::fs::write(dir.join("lang").join("x.monarch.json"), r#"{"language":{}}"#).unwrap();
    }

    const VALID: &str = r##"{
        "id": "crabpad-lang-toml", "name": "TOML", "version": "1.0.0",
        "engines": { "crabpad": "^1.0" },
        "contributes": {
            "languages": [{ "id": "toml", "aliases": ["TOML"], "extensions": [".toml", ".tml"], "monarch": "lang/x.monarch.json", "formatCommand": "toml.format" }],
            "fileIcons": [{ "extension": "toml", "glyph": "braces", "color": "#9c6b30" }],
            "commands": [{ "id": "toml.format", "title": "格式化 TOML", "menu": "format", "key": "" }],
            "previewers": [{ "language": "toml", "label": "TOML 预览" }],
            "themes": [{ "id": "sepia", "label": "羊皮纸", "path": "theme/sepia.json" }]
        }
    }"##;

    #[test]
    fn valid_manifest_passes_and_language_maps_build() {
        let root = tmp_root("valid");
        write_plugin(&root, "crabpad-lang-toml", VALID);
        let reg = PluginRegistry::load_at(Some(root.clone()), None, |_| true);
        assert_eq!(reg.entries().len(), 1);
        assert!(reg.entries()[0].error.is_none());
        assert_eq!(reg.lang_for_ext("toml"), Some("toml"));
        assert_eq!(reg.lang_for_ext(".TOML"), Some("toml"));
        assert_eq!(reg.lang_display_for_ext("tml"), Some("TOML"));
        assert!(reg.monarch_json_for_ext("toml").is_some());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn disabled_plugin_does_not_claim_extensions() {
        let root = tmp_root("disabled");
        write_plugin(&root, "crabpad-lang-toml", VALID);
        let reg = PluginRegistry::load_at(Some(root.clone()), None, |_| false);
        assert_eq!(reg.lang_for_ext("toml"), None);
        let (items, _) = reg.list_payload(|_| false);
        assert_eq!(items[0]["enabled"], false);
        assert!(items[0]["error"].is_null());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn missing_manifest_reports_error() {
        let root = tmp_root("missing");
        std::fs::create_dir_all(root.join("some-plugin")).unwrap();
        let reg = PluginRegistry::load_at(Some(root.clone()), None, |_| true);
        assert_eq!(reg.entries().len(), 1);
        assert!(reg.entries()[0].error.is_some());
        assert!(reg.entries()[0].manifest.is_null());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn id_mismatch_and_bad_engines_rejected() {
        let root = tmp_root("reject");
        let m = VALID.replace("crabpad-lang-toml", "other-id");
        write_plugin(&root, "crabpad-lang-toml", &m);
        assert!(scan(&root, true)[0].error.is_some());
        let bad = VALID.replace("\"^1.0\"", "\"^9.0\"").replace("crabpad-lang-toml", "e-bad");
        write_plugin(&root, "e-bad", &bad);
        let reg = PluginRegistry::load_at(Some(root.clone()), None, |_| true);
        assert!(reg.entries().iter().find(|e| e.id == "e-bad").unwrap().error.is_some());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn unsafe_paths_rejected() {
        let root = tmp_root("paths");
        for (tag, rel) in [("esc", "../x.json"), ("abs", "C:/x.json"), ("bs", "a\\\\b.json"), ("pct", "%2e%2e/x.json")] {
            let id = format!("p-{tag}");
            let m = VALID.replace("lang/x.monarch.json", rel).replace("crabpad-lang-toml", &id);
            write_plugin(&root, &id, &m);
        }
        for e in scan(&root, true) {
            assert!(e.error.is_some(), "{} 应被拒绝", e.id);
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn type_errors_rejected() {
        let root = tmp_root("types");
        let m1 = VALID
            .replace("\"languages\": [", "\"languages\": \"x\", \"languagesX\": [")
            .replace("crabpad-lang-toml", "t-1");
        write_plugin(&root, "t-1", &m1);
        let m2 = VALID.replace("\"extensions\": [\".toml\", \".tml\"],", "").replace("crabpad-lang-toml", "t-2");
        write_plugin(&root, "t-2", &m2);
        let m3 = VALID
            .replace("\"formatCommand\": \"toml.format\"", "\"formatCommand\": \"toml.missing\"")
            .replace("crabpad-lang-toml", "t-3");
        write_plugin(&root, "t-3", &m3);
        let long_name = "x".repeat(65);
        let m4 = VALID.replace("\"TOML\"", &long_name).replace("crabpad-lang-toml", "t-4");
        write_plugin(&root, "t-4", &m4);
        for e in scan(&root, true) {
            assert!(e.error.is_some(), "{} 应被拒绝", e.id);
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn user_plugin_cannot_shadow_system() {
        let sys = tmp_root("sys");
        let user = tmp_root("user");
        write_plugin(&sys, "crabpad-lang-toml", VALID);
        let m = VALID.replace("\"TOML\"", "\"USER\"");
        write_plugin(&user, "crabpad-lang-toml", &m);
        write_plugin(&user, "my-plugin", &VALID.replace("crabpad-lang-toml", "my-plugin"));
        let reg = PluginRegistry::load_at(Some(sys.clone()), Some(user.clone()), |_| true);
        assert_eq!(reg.entries().len(), 2, "系统 id 不得被用户目录重复装载");
        assert!(reg.entries().iter().find(|e| e.id == "crabpad-lang-toml").unwrap().system);
        assert_eq!(reg.entries().iter().filter(|e| e.id == "my-plugin").count(), 1);
        let (_, dir) = reg.list_payload(|_| true);
        assert_eq!(dir, user.to_str().map(str::to_string));
        let _ = std::fs::remove_dir_all(&sys);
        let _ = std::fs::remove_dir_all(&user);
    }

    #[test]
    fn later_plugin_can_supply_monarch_for_shared_language() {
        // svg 插件（先）只声明 xml 扩展名；xml 插件（后）提供 monarch
        let root = tmp_root("shared");
        let svg = r#"{
            "id": "a-svg", "name": "SVG", "version": "1.0.0",
            "engines": { "crabpad": "^1.0" },
            "contributes": { "languages": [{ "id": "xml", "aliases": ["XML"], "extensions": [".svg"] }] }
        }"#;
        let xml = r#"{
            "id": "b-xml", "name": "XML", "version": "1.0.0",
            "engines": { "crabpad": "^1.0" },
            "contributes": { "languages": [{ "id": "xml", "aliases": ["XML"], "extensions": [".xml"], "monarch": "lang/x.monarch.json" }] }
        }"#;
        write_plugin(&root, "a-svg", svg);
        write_plugin(&root, "b-xml", xml);
        let reg = PluginRegistry::load_at(Some(root.clone()), None, |_| true);
        assert_eq!(reg.lang_for_ext("svg"), Some("xml"));
        assert_eq!(reg.lang_display_for_ext("svg"), Some("XML"));
        assert!(reg.monarch_json_for_ext("svg").is_some(), "共享语言应取到后到插件的 monarch");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn asset_url_only_reads_inside_plugin_dir() {
        let root = tmp_root("asset");
        write_plugin(&root, "crabpad-lang-toml", VALID);
        std::fs::write(root.join("crabpad-lang-toml").join("main.js"), "window.X = 1").unwrap();
        std::fs::write(root.join("secret.txt"), "nope").unwrap();
        let reg = PluginRegistry::load_at(Some(root.clone()), None, |_| true);
        assert_eq!(
            reg.read_asset("https://app.local/plugins/crabpad-lang-toml/main.js"),
            Some("window.X = 1".into())
        );
        assert_eq!(reg.read_asset("https://app.local/plugins/crabpad-lang-toml/plugin.json").is_some(), true);
        for bad in [
            "https://app.local/plugins/crabpad-lang-toml/../secret.txt",
            "https://app.local/plugins/../secret.txt",
            "https://app.local/plugins/crabpad-lang-toml/%2e%2e/secret.txt",
            "https://app.local/plugins/nope/main.js",
            "https://evil.local/plugins/crabpad-lang-toml/plugin.json",
        ] {
            assert_eq!(reg.read_asset(bad), None, "应拒绝: {bad}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn engine_accepts_caret_and_ge() {
        assert!(engines_ok("^1.0"));
        assert!(engines_ok(">=1.0"));
        assert!(engines_ok(">=0.9"));
        assert!(!engines_ok("^9.0"));
        assert!(!engines_ok(">=9.0"));
        assert!(!engines_ok("1.0"));
    }

    /// 随包系统插件与 appstore 的「不可卸载」名单必须一致（新增/改名插件时锁死漂移）
    #[test]
    fn system_plugin_ids_match_bundled_plugins() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui/public/plugins");
        let mut bundled: Vec<String> = std::fs::read_dir(&root)
            .expect("ui/public/plugins 缺失")
            .flatten()
            .filter(|e| e.path().is_dir())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|id| crate::appstore::is_valid_plugin_id(id))
            .collect();
        bundled.sort();
        let mut expected: Vec<String> = crate::appstore::SYSTEM_PLUGIN_IDS.iter().map(|s| s.to_string()).collect();
        expected.sort();
        assert_eq!(bundled, expected, "系统插件目录与 SYSTEM_PLUGIN_IDS 不一致");
    }

    /// 系统插件清单必须全部通过本模块校验（防「打包了但装载报错」）
    #[test]
    fn shipped_plugins_validate() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui/public/plugins");
        let entries = scan(&root, true);
        assert!(!entries.is_empty());
        for e in entries {
            assert!(e.error.is_none(), "{}: {:?}", e.id, e.error);
        }
    }
}

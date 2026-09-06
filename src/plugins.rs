//! 插件清单扫描/校验/删除（P-A 插件体系）：data_root\plugins\<id>\plugin.json。
//! 校验纯函数化；扫描目录名字典序稳定（跨插件冲突仲裁「先到先得」的裁决序）。
//! 完全信任模型：仅校验形状与路径安全，不做权限裁决。
// 本模块尚未被 bridge/main/webview2 接线消费（Task 3/4/5 完成），暂允许 dead_code；
// 接线后移除本行以维持 cargo check 零警告。
#![allow(dead_code)]
use std::path::Path;

use serde_json::Value;

/// 插件 id 合法形：^[a-z0-9][a-z0-9-]*$，长度 ≤ 64（目录名/清单 id/桥载荷、资源 URL 首段共用）。
pub(crate) fn is_valid_plugin_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars().next().is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// 扫描结果：manifest = 清单原文（前端二次解析；校验失败时为 Value::Null）。
#[derive(Clone, Debug)]
pub(crate) struct PluginEntry {
    pub id: String,
    pub manifest: Value,
    pub error: Option<String>,
}

/// 语言 id 合法形：^[A-Za-z0-9][A-Za-z0-9_-]*$（Monaco 语言 id 字符集）。
fn is_valid_lang_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// 清单内相对路径：非空、≤200、不以 / 开头、无反斜杠、无 ".."（含 %2E 编码后形态）。
/// 无冒号（Windows 盘符形态 C:/x、C:\x 的绝对路径拒绝；合法相对路径不含冒号）。
fn is_safe_rel(p: &str) -> bool {
    !p.is_empty()
        && p.len() <= 200
        && !p.starts_with('/')
        && !p.contains('\\')
        && !p.contains("..")
        && !p.contains(':')
}

/// 颜色：#RRGGBB / #RGB
fn is_safe_color(s: &str) -> bool {
    let b = s.as_bytes();
    (b.len() == 7 || b.len() == 4)
        && b[0] == b'#'
        && b[1..].iter().all(|c| c.is_ascii_hexdigit())
}

/// engines.crabpad 兼容：仅支持 "^x.y"（同主版本且次版本 ≥）与 ">=x.y"。
/// 当前版本 = CARGO_PKG_VERSION（构建期注入）。
fn engines_ok(spec: &str) -> bool {
    let cur: Vec<u64> = env!("CARGO_PKG_VERSION")
        .split('.')
        .filter_map(|p| p.parse().ok())
        .collect();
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

fn str_field<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

/// 每类贡献数量上限（防滥用；超限拒绝）。
const MAX_LANGUAGES: usize = 32;
const MAX_FILE_ICONS: usize = 128;
const MAX_COMMANDS: usize = 128;
const MAX_PREVIEWERS: usize = 16;
const MAX_THEMES: usize = 16;

/// 清单校验（目录名 + 清单形状 + engines 兼容 + 引用路径安全）。
fn validate_manifest(dir: &str, manifest: &Value) -> Result<(), String> {
    let Some(obj) = manifest.as_object() else {
        return Err("plugin.json 须为对象".into());
    };
    let id = str_field(manifest, "id").ok_or("缺少 id")?;
    if !is_valid_plugin_id(id) {
        return Err(format!("id 非法: {id}"));
    }
    if id != dir {
        return Err(format!("id 与目录名不一致: {id} != {dir}"));
    }
    let name = str_field(manifest, "name").ok_or("缺少 name")?;
    if name.is_empty() || name.chars().count() > 64 {
        return Err("name 须为 1-64 字符".into());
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
        return Err(format!("engines 不兼容（当前 {}）: {engines}", env!("CARGO_PKG_VERSION")));
    }
    if let Some(entry) = str_field(manifest, "entry") {
        if !is_safe_rel(entry) {
            return Err(format!("entry 路径非法: {entry}"));
        }
    }
    if !obj.contains_key("contributes") {
        return Ok(()); // 无贡献合法（纯空插件）
    }
    let Some(c) = manifest.get("contributes").and_then(Value::as_object) else {
        return Err("contributes 须为对象".into());
    };
    // languages
    let mut command_ids: Vec<&str> = Vec::new();
    if let Some(cmds) = c.get("commands") {
        let cmds = cmds.as_array().ok_or("commands 须为数组")?;
        if cmds.len() > MAX_COMMANDS {
            return Err("commands 超上限".into());
        }
        for cmd in cmds {
            let cid = str_field(cmd, "id").ok_or("command 缺少 id")?;
            if cid.is_empty() || cid.len() > 128 || !cid.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '.' || ch == '_' || ch == '-') {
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
                if al.len() > 8 || al.iter().any(|a| a.as_str().is_none_or(|s| s.is_empty() || s.chars().count() > 64)) {
                    return Err("aliases 非法".into());
                }
            }
            if let Some(m) = str_field(lang, "monarch") {
                if !is_safe_rel(m) {
                    return Err(format!("monarch 路径非法: {m}"));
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
            if !is_valid_plugin_id(tid) {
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

pub(crate) fn scan(root: &Path) -> Vec<PluginEntry> {
    let Ok(rd) = std::fs::read_dir(root) else { return Vec::new() };
    let mut out: Vec<PluginEntry> = Vec::new();
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !is_valid_plugin_id(&name) {
            continue; // 非法目录名忽略（不进列表，无启用/卸载入口）
        }
        let raw = match std::fs::read_to_string(entry.path().join("plugin.json")) {
            Ok(r) => r,
            Err(_) => {
                out.push(PluginEntry { id: name, manifest: Value::Null, error: Some("plugin.json 缺失或不可读".into()) });
                continue;
            }
        };
        let (manifest, error) = match serde_json::from_str::<Value>(&raw) {
            Ok(v) => match validate_manifest(&name, &v) {
                Ok(()) => (v, None),
                Err(e) => (v, Some(e)),
            },
            Err(e) => (Value::Null, Some(format!("plugin.json 解析失败: {e}"))),
        };
        out.push(PluginEntry { id: name, manifest, error });
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// 卸载：id 合法（防路径注入）后整目录删除。
pub(crate) fn remove(root: &Path, id: &str) -> Result<(), String> {
    if !is_valid_plugin_id(id) {
        return Err(format!("非法插件 id: {id}"));
    }
    let dir = root.join(id);
    if !dir.is_dir() {
        return Err("插件目录不存在".into());
    }
    std::fs::remove_dir_all(&dir).map_err(|e| format!("删除失败（目录可能被占用）: {e}"))
}

/// pluginList 回包载荷：插件摘要数组 + 插件目录路径（管理面板空态指引）。
pub(crate) fn list_payload(root: &Path, is_enabled: impl Fn(&str) -> bool) -> (Vec<Value>, Option<String>) {
    let items: Vec<Value> = scan(root)
        .iter()
        .map(|e| {
            serde_json::json!({
                "id": e.id,
                "name": str_field(&e.manifest, "name").unwrap_or(""),
                "version": str_field(&e.manifest, "version").unwrap_or(""),
                "description": str_field(&e.manifest, "description").unwrap_or(""),
                "error": e.error,
                "enabled": is_enabled(&e.id),
                "manifest": e.manifest,
            })
        })
        .collect();
    (items, root.to_str().map(str::to_string))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_root(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("crabpad_plugins_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_plugin(root: &Path, id: &str, manifest: &str) {
        let dir = root.join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("plugin.json"), manifest).unwrap();
    }

    const VALID: &str = r##"{
        "id": "crabpad-lang-toml", "name": "TOML", "version": "1.0.0",
        "engines": { "crabpad": "^1.0" },
        "contributes": {
            "languages": [{ "id": "toml", "aliases": ["TOML"], "extensions": [".toml", ".tml"], "monarch": "lang/toml.monarch.json", "formatCommand": "toml.format" }],
            "fileIcons": [{ "extension": "toml", "glyph": "braces", "color": "#9c6b30" }],
            "commands": [{ "id": "toml.format", "title": "格式化 TOML", "menu": "format", "key": "" }],
            "previewers": [{ "language": "toml", "label": "TOML 预览" }],
            "themes": [{ "id": "sepia", "label": "羊皮纸", "path": "theme/sepia.json" }]
        }
    }"##;

    #[test]
    fn valid_manifest_passes() {
        let root = tmp_root("valid");
        write_plugin(&root, "crabpad-lang-toml", VALID);
        let out = scan(&root);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].id, "crabpad-lang-toml");
        assert!(out[0].error.is_none());
        assert_eq!(out[0].manifest["name"], "TOML");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn missing_manifest_reports_error() {
        let root = tmp_root("missing");
        std::fs::create_dir_all(root.join("some-plugin")).unwrap();
        let out = scan(&root);
        assert_eq!(out.len(), 1);
        assert!(out[0].error.is_some());
        assert!(out[0].manifest.is_null());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn id_mismatch_rejected() {
        let root = tmp_root("idmis");
        let m = VALID.replace("crabpad-lang-toml", "other-id");
        write_plugin(&root, "crabpad-lang-toml", &m);
        assert!(scan(&root)[0].error.is_some());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn engines_incompatible_rejected() {
        let root = tmp_root("engines");
        let m = VALID.replace("\"^1.0\"", "\"^9.0\"");
        write_plugin(&root, "crabpad-lang-toml", &m);
        assert!(scan(&root)[0].error.is_some());
        // 次版本兼容（^1.0 对 1.x.y 均通过；非法 spec 拒绝）
        let ok = VALID.replace("\"^1.0\"", "\">=1.0\"").replace("crabpad-lang-toml", "crabpad-lang-alt");
        write_plugin(&root, "crabpad-lang-alt", &ok);
        let out = scan(&root);
        assert!(out.iter().find(|e| e.id == "crabpad-lang-alt").unwrap().error.is_none());
        let bad = VALID.replace("\"^1.0\"", "\"1.0\"").replace("crabpad-lang-toml", "crabpad-lang-bad");
        write_plugin(&root, "crabpad-lang-bad", &bad);
        assert!(scan(&root).iter().find(|e| e.id == "crabpad-lang-bad").unwrap().error.is_some());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn unsafe_paths_rejected() {
        let root = tmp_root("paths");
        for (tag, rel) in [("esc", "../x.monarch.json"), ("abs", "C:/x.json"), ("bs", "a\\\\b.json")] {
            let id = format!("p-{tag}");
            let m = VALID.replace("lang/toml.monarch.json", rel).replace("crabpad-lang-toml", &id);
            write_plugin(&root, &id, &m);
        }
        for e in scan(&root) {
            assert!(e.error.is_some(), "{} 应被拒绝", e.id);
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn type_errors_rejected() {
        let root = tmp_root("types");
        // languages 非数组（替换后 JSON 仍合法）/ extensions 缺失 / formatCommand 未声明 / name 超长
        let m1 = VALID.replace("\"languages\": [", "\"languages\": \"x\", \"languagesX\": [").replace("crabpad-lang-toml", "t-1");
        write_plugin(&root, "t-1", &m1);
        let m2 = VALID.replace("\"extensions\": [\".toml\", \".tml\"],", "").replace("crabpad-lang-toml", "t-2");
        write_plugin(&root, "t-2", &m2);
        let m3 = VALID.replace("\"formatCommand\": \"toml.format\"", "\"formatCommand\": \"toml.missing\"").replace("crabpad-lang-toml", "t-3");
        write_plugin(&root, "t-3", &m3);
        let long_name = "x".repeat(65);
        let m4 = VALID.replace("\"TOML\"", &long_name).replace("crabpad-lang-toml", "t-4");
        write_plugin(&root, "t-4", &m4);
        for e in scan(&root) {
            assert!(e.error.is_some(), "{} 应被拒绝", e.id);
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn invalid_dir_name_skipped_and_scan_sorted() {
        let root = tmp_root("order");
        std::fs::create_dir_all(root.join("Bad_Name")).unwrap();
        write_plugin(&root, "b-plugin", VALID.replace("crabpad-lang-toml", "b-plugin").as_str());
        write_plugin(&root, "a-plugin", VALID.replace("crabpad-lang-toml", "a-plugin").as_str());
        let out = scan(&root);
        assert_eq!(out.iter().map(|e| e.id.clone()).collect::<Vec<_>>(), vec!["a-plugin", "b-plugin"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn remove_validates_id_and_deletes() {
        let root = tmp_root("remove");
        write_plugin(&root, "p-x", VALID.replace("crabpad-lang-toml", "p-x").as_str());
        assert!(remove(&root, "../hack").is_err());
        assert!(remove(&root, "nope").is_err());
        assert!(remove(&root, "p-x").is_ok());
        assert!(!root.join("p-x").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn list_payload_merges_enabled() {
        let root = tmp_root("payload");
        write_plugin(&root, "p-on", VALID.replace("crabpad-lang-toml", "p-on").as_str());
        write_plugin(&root, "p-off", VALID.replace("crabpad-lang-toml", "p-off").as_str());
        let (items, dir) = list_payload(&root, |id| id != "p-off");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["id"], "p-off");
        assert_eq!(items[0]["enabled"], false);
        assert_eq!(items[1]["enabled"], true);
        assert_eq!(items[1]["name"], "TOML");
        assert_eq!(dir, root.to_str().map(str::to_string));
        let _ = std::fs::remove_dir_all(&root);
    }
}
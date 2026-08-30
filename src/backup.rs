//! 崩溃备份（P3 Task 5）：%APPDATA%\CrabPad\backup\ 下按「净化文件名-FNV 哈希.bak」
//! 落盘脏标签文本（UTF-8 无 BOM——备份是恢复工件而非往返文件）。
//! bak 名由全路径确定性生成（无需 index 即可反查）；index.json 另存 bak→原路径映射，
//! 供启动检测枚举。生命周期：自动保存 tick 写入 → 正常退出（WM_DESTROY）全清 /
//! 对应文件保存成功时单清（备份已达成使命）；崩溃 = 未清除 → 下次启动 init 检出
//! （bak mtime > 原文件 mtime）→ recoveryCandidates 横幅提示逐个恢复。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

/// FNV-1a 32 位哈希（备份文件名去重后缀；无需密码学强度）
pub(crate) fn fnv1a(bytes: &[u8]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for &b in bytes {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// 备份目录：%APPDATA%\CrabPad\backup（None = 无 APPDATA 环境，调用方静默跳过）
fn backup_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(|base| PathBuf::from(base).join("CrabPad").join("backup"))
}

fn index_path(dir: &Path) -> PathBuf {
    dir.join("index.json")
}

/// 备份文件名：全路径净化（Windows 文件名禁用字符 → '_'，截断 64 字符防超长）
/// + '-' + FNV-1a 8 位 hex + .bak。确定性：同一路径恒同名。
fn backup_name(full_path: &str) -> String {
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

/// 读 index.json（bak 名 → 原路径）；损坏/缺失回空表（启动检测降级为无候选）
fn load_index(dir: &Path) -> BTreeMap<String, String> {
    let Ok(raw) = std::fs::read_to_string(index_path(dir)) else {
        return BTreeMap::new();
    };
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw) else {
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
    let _ = std::fs::write(index_path(dir), Value::Object(map).to_string());
}

/// 写入一条备份（UTF-8 无 BOM）并登记 index
pub(crate) fn write_backup(full_path: &str, text: &str) {
    let Some(dir) = backup_dir() else { return };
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

/// 读回备份文本（按原路径确定性命名定位，无需 index；不存在/读失败 → Err）
pub(crate) fn read_backup(full_path: &str) -> Result<String, String> {
    let dir = backup_dir().ok_or("无 APPDATA 环境，备份不可用")?;
    std::fs::read_to_string(dir.join(backup_name(full_path)))
        .map_err(|_| "未找到该文件的备份".to_string())
}

/// 启动检测：枚举 index 中「原文件存在且 bak 更新」的条目（bak mtime > 原文件 mtime）；
/// 原文件已删除 / bak 丢失 / 原文件更新的条目跳过。返回 (原路径, bak 文件名)，按路径排序。
pub(crate) fn list_recoverable() -> Vec<(String, String)> {
    let Some(dir) = backup_dir() else { return Vec::new() };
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
        if bt > ft {
            out.push((original, name));
        }
    }
    out.sort();
    out
}

/// 删除指定路径的备份（该文件保存成功后调用——文件已比 bak 新，备份使命完成）
pub(crate) fn clear_for(full_path: &str) {
    let Some(dir) = backup_dir() else { return };
    let name = backup_name(full_path);
    let _ = std::fs::remove_file(dir.join(&name));
    let mut index = load_index(&dir);
    if index.remove(&name).is_some() {
        save_index(&dir, &index);
    }
}

/// 清空备份目录（正常退出 WM_DESTROY / 横幅「忽略并清除」）：*.bak + index.json
pub(crate) fn clear_all() {
    let Some(dir) = backup_dir() else { return };
    let Ok(entries) = std::fs::read_dir(&dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        let ours = p.extension().map(|x| x == "bak").unwrap_or(false)
            || p.file_name().map(|n| n == "index.json").unwrap_or(false);
        if ours {
            let _ = std::fs::remove_file(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::APPDATA_ENV_LOCK;
    use std::time::{Duration, SystemTime};

    /// 临时重定向 APPDATA 的脚手架（与 session.rs 同模式，共用锁串行）
    fn with_temp_appdata() -> (PathBuf, Option<std::ffi::OsString>) {
        let dir = std::env::temp_dir().join(format!("crabpad_backup_test_{}", std::process::id()));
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

    /// 设置文件 mtime（File::set_times 稳定版路径）
    fn set_mtime(path: &std::path::Path, t: SystemTime) {
        let f = std::fs::File::options().write(true).open(path).unwrap();
        f.set_times(std::fs::FileTimes::new().set_modified(t)).unwrap();
    }

    /// FNV-1a 32 已知向量（空串 / "a" / "foobar"）
    #[test]
    fn fnv1a_known_vectors() {
        assert_eq!(fnv1a(b""), 0x811c_9dc5);
        assert_eq!(fnv1a(b"a"), 0xe40c_292c);
        assert_eq!(fnv1a(b"foobar"), 0xbf9c_f968);
    }

    /// 备份名：净化 Windows 禁用字符、含 8 位 hex 哈希后缀、长度受控、异路径异名
    #[test]
    fn backup_name_shape_and_uniqueness() {
        let n = backup_name("C:\\Users\\蟹\\a.md");
        assert!(!n.contains(':') && !n.contains('\\') && !n.contains('/'), "禁用字符应被净化: {n}");
        assert!(n.ends_with(".bak"));
        let hash = n.trim_end_matches(".bak").rsplit('-').next().unwrap();
        assert_eq!(hash.len(), 8, "哈希后缀应为 8 位 hex: {n}");
        assert!(hash.bytes().all(|b| b.is_ascii_hexdigit()));
        // 超长路径截断后仍由哈希保证唯一
        let long1 = "C:\\".to_string() + &"x".repeat(300) + "1.md";
        let long2 = "C:\\".to_string() + &"x".repeat(300) + "2.md";
        assert!(backup_name(&long1).len() < 100, "文件名长度应受控");
        assert_ne!(backup_name(&long1), backup_name(&long2), "截断后仍需可区分");
        // 确定性：同路径同名
        assert_eq!(backup_name("D:/a.log"), backup_name("D:/a.log"));
    }

    /// 备份全周期：写入/读回 → 新文件比 bak 新则不候选 → 文件更旧则候选 →
    /// 文件缺失跳过 → clear_for 单清 → clear_all 全清（含 index）
    #[test]
    fn backup_cycle_recoverable_and_clear() {
        let _env = APPDATA_ENV_LOCK.lock().unwrap();
        let (appdata, old) = with_temp_appdata();
        let src = std::env::temp_dir().join(format!("crabpad_backup_src_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&src);
        std::fs::create_dir_all(&src).unwrap();
        let a = src.join("a.md");
        std::fs::write(&a, "old").unwrap();
        // 原文件 mtime 拨到 10 秒前（防同刻写盘的粒度歧义）
        set_mtime(&a, SystemTime::now() - Duration::from_secs(10));

        write_backup(&a.to_string_lossy(), "recovered text");
        assert_eq!(
            read_backup(&a.to_string_lossy()).unwrap(),
            "recovered text",
            "备份应可按原路径读回"
        );
        let cands = list_recoverable();
        assert_eq!(cands.len(), 1, "bak 新于文件应检为候选");
        assert_eq!(cands[0].0, a.to_string_lossy());

        // 原文件更新（mtime 在未来）→ 不再候选
        set_mtime(&a, SystemTime::now() + Duration::from_secs(10));
        assert!(list_recoverable().is_empty(), "文件已比 bak 新不应候选");

        // 原文件删除 → 跳过
        std::fs::remove_file(&a).unwrap();
        assert!(list_recoverable().is_empty(), "原文件缺失应跳过");

        // clear_for：单清对应 bak + index 条目
        std::fs::write(&a, "v2").unwrap();
        set_mtime(&a, SystemTime::now() - Duration::from_secs(10));
        write_backup(&a.to_string_lossy(), "v3");
        assert_eq!(list_recoverable().len(), 1);
        clear_for(&a.to_string_lossy());
        assert!(list_recoverable().is_empty(), "clear_for 后不应有候选");
        assert!(read_backup(&a.to_string_lossy()).is_err(), "bak 文件应已删除");

        // clear_all：清掉重新写入的备份与 index
        write_backup(&a.to_string_lossy(), "v4");
        clear_all();
        assert!(list_recoverable().is_empty());
        let dir = appdata.join("CrabPad").join("backup");
        assert!(!dir.join("index.json").exists(), "index.json 应一并清除");

        restore_appdata(&appdata, old);
        let _ = std::fs::remove_dir_all(&src);
    }
}

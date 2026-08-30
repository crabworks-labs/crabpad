//! 缓存维护（P3 Task 7）：UDF 目录体积统计（限幅）/ 计划清理 / 可写探测。
//! 清理必须在启动早期（WebView2 创建前）执行——运行期 Runtime 持有目录锁无法删除。

use std::path::Path;

/// 递归统计目录体积（字节）。文件数超 max_files 返回 None（调用方显示「未知」）；
/// 目录不存在返回 Some(0)。DirEntry::metadata 在 Windows 不追踪 reparse point，无环回风险。
pub(crate) fn dir_size_capped(dir: &Path, max_files: usize) -> Option<u64> {
    let mut stack = vec![dir.to_path_buf()];
    let mut files = 0usize;
    let mut total = 0u64;
    while let Some(cur) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&cur) else { continue };
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else { continue };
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

/// 清空目录内容（保留目录本身）。仅在启动早期调用（Runtime 未持有锁）；
/// 逐项忽略错误——清不掉的留给系统，不阻断启动。
pub(crate) fn clean_contents(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
        if is_dir {
            let _ = std::fs::remove_dir_all(&path);
        } else {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// 目录可写探测：建目录 + 写探测文件 + 删除（Err 为用户可读提示）
pub(crate) fn probe_writable(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("无法创建目录: {e}"))?;
    let probe = dir.join(".crabpad-probe");
    std::fs::write(&probe, b"probe").map_err(|e| format!("目录不可写: {e}"))?;
    let _ = std::fs::remove_file(&probe);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("crabpad_cache_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// 体积统计：多层目录累计正确；文件数超限返回 None；缺目录 = Some(0)
    #[test]
    fn dir_size_counts_and_cap() {
        let dir = temp("size");
        std::fs::write(dir.join("a.bin"), vec![0u8; 100]).unwrap();
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub").join("b.bin"), vec![0u8; 50]).unwrap();
        assert_eq!(dir_size_capped(&dir, 100), Some(150));
        assert_eq!(dir_size_capped(&dir, 1), None, "2 文件超 1 上限应未知");
        assert_eq!(dir_size_capped(&dir.join("missing"), 100), Some(0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 清空内容：文件/子目录删除，目录本身保留；缺目录静默
    #[test]
    fn clean_removes_contents_keeps_dir() {
        let dir = temp("clean");
        std::fs::write(dir.join("f.txt"), b"x").unwrap();
        std::fs::create_dir_all(dir.join("d").join("e")).unwrap();
        std::fs::write(dir.join("d").join("e").join("g.txt"), b"y").unwrap();
        clean_contents(&dir);
        assert!(dir.is_dir(), "目录本身保留");
        assert!(std::fs::read_dir(&dir).unwrap().next().is_none(), "内容应清空");
        clean_contents(&dir.join("missing"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 可写探测：可写目录 Ok；缺目录自动创建
    #[test]
    fn probe_writable_ok() {
        let dir = temp("probe");
        let nested = dir.join("a").join("b");
        assert!(probe_writable(&nested).is_ok());
        assert!(!nested.join(".crabpad-probe").exists(), "探测文件应删除");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

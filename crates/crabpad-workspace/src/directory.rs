//! 工作区目录列举与回包。

use serde_json::{Value, json};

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

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("crabpad_r4_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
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
}

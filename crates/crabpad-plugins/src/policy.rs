use std::path::Path;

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

/// 系统内置插件 id（P6：可禁用不可卸载）
pub const SYSTEM_PLUGIN_IDS: &[&str] = &[
    "crabpad-lang-config",
    "crabpad-lang-cpp",
    "crabpad-lang-csharp",
    "crabpad-lang-go",
    "crabpad-lang-java",
    "crabpad-lang-json",
    "crabpad-lang-lua",
    "crabpad-lang-log",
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_policy_preserves_system_plugins_and_removes_user_directory() {
        let root = std::env::temp_dir().join(format!("crabpad_plugin_policy_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        assert!(is_valid_plugin_id("crabpad-lang-toml"));
        assert!(!is_valid_plugin_id("../bad"));
        assert!(remove_plugin_dir(&root.join("plugins"), "crabpad-lang-json").is_err());

        let user_plg = root.join("plugins").join("my-plugin");
        std::fs::create_dir_all(&user_plg).unwrap();
        std::fs::write(user_plg.join("plugin.json"), "{}").unwrap();
        assert!(remove_plugin_dir(&root.join("plugins"), "my-plugin").is_ok());
        assert!(!user_plg.exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}

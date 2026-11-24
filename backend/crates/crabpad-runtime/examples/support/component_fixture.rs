//! 组件矩阵的本地输入快照；目录标识和文件名都受固定白名单约束。
use std::path::{Component, Path, PathBuf};

#[path = "../../tests/support/paths.rs"]
mod paths;

pub(super) struct Fixture {
    directory: PathBuf,
    bundle: String,
    styles: String,
}

impl Fixture {
    pub(super) fn load(token: &str, prefix: &'static str, bundle_name: &'static str) -> Result<Self, String> {
        if !matches!((prefix, bundle_name), ("inputs-e2e-", "inputs.cjs") | ("overlays-e2e-", "overlays.cjs")) {
            return Err("unexpected component fixture kind".into());
        }
        if !token.starts_with(prefix) || token.len() > 96
            || !token.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-') {
            return Err(format!("expected {} directory identifier, not a path", prefix.trim_end_matches('-')));
        }
        let base = paths::scratch();
        plain(&base)?;
        let base = base.canonicalize().map_err(|e| e.to_string())?;
        let directory = base.join(token);
        plain(&directory)?;
        let directory = directory.canonicalize().map_err(|e| e.to_string())?;
        if !directory.is_dir() || directory.parent() != Some(base.as_path()) {
            return Err("fixture must be a direct child of target/tmp".into());
        }
        let bundle = input(&directory, bundle_name, bundle_name)?;
        let styles = input(&directory, "author.tbl", bundle_name)?;
        Ok(Self { directory, bundle, styles })
    }

    pub(super) fn directory(&self) -> &Path { &self.directory }
    pub(super) fn bundle(&self) -> &str { &self.bundle }
    pub(super) fn styles(&self) -> &str { &self.styles }
}

pub(super) fn plain(path: &Path) -> Result<(), String> {
    let mut current = PathBuf::new();
    for part in path.components() {
        if matches!(part, Component::ParentDir) { return Err("parent traversal is forbidden".into()); }
        current.push(part.as_os_str());
        if matches!(part, Component::Prefix(_)) { continue; }
        let metadata = std::fs::symlink_metadata(&current).map_err(|e| format!("plain path {}: {e}", current.display()))?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if metadata.file_attributes() & 0x400 != 0 { return Err("linked path is forbidden".into()); }
        }
        if metadata.file_type().is_symlink() { return Err("linked path is forbidden".into()); }
    }
    Ok(())
}

fn input(root: &Path, name: &str, bundle_name: &str) -> Result<String, String> {
    if name != bundle_name && name != "author.tbl" { return Err("unexpected fixture input".into()); }
    let path = root.join(name);
    plain(&path)?;
    if !path.is_file() || path.canonicalize().map_err(|e| e.to_string())?.parent() != Some(root) {
        return Err("fixture input outside root".into());
    }
    String::from_utf8(crabpad_runtime::render::image::read_bounded(&path, 4 * 1024 * 1024)?).map_err(|e| e.to_string())
}

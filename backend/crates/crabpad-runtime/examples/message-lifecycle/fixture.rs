//! 消息矩阵只读取 target/tmp 下固定名字的普通文件，构造后持有输入快照。
use std::path::{Component, Path, PathBuf};

#[path = "../../tests/support/paths.rs"]
mod paths;

pub(super) struct Fixture {
    directory: PathBuf,
    bundle: String,
    styles: String,
}

impl Fixture {
    pub(super) fn load(bundle: &Path) -> Result<Self, String> {
        let base = paths::scratch();
        plain_path(&base)?;
        plain_path(bundle)?;
        let parent = bundle.parent().ok_or("message matrix requires a fixture directory")?;
        let token = parent.file_name().and_then(|name| name.to_str()).ok_or("message directory identifier")?;
        let base = base.canonicalize().map_err(|error| error.to_string())?;
        let directory = parent.canonicalize().map_err(|error| error.to_string())?;
        if !token.starts_with("message-quickjs-") || token.len() > 96
            || !token.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            || directory.parent() != Some(base.as_path())
            || bundle.file_name().and_then(|name| name.to_str()) != Some("message.cjs") {
            return Err("message matrix requires a plain target/tmp fixture, not an arbitrary path".into());
        }
        let bundle = input(&directory, "message.cjs")?;
        let styles = input(&directory, "author.tbl")?;
        Ok(Self { directory, bundle, styles })
    }

    pub(super) fn directory(&self) -> &Path { &self.directory }
    pub(super) fn bundle(&self) -> &str { &self.bundle }
    pub(super) fn styles(&self) -> &str { &self.styles }
}

pub(super) fn plain_path(path: &Path) -> Result<(), String> {
    let mut current = PathBuf::new();
    for component in path.components() {
        if component == Component::ParentDir { return Err("message fixture traversal rejected".into()); }
        current.push(component);
        if matches!(component, Component::Prefix(_)) { continue; }
        let metadata = std::fs::symlink_metadata(&current).map_err(|error| error.to_string())?;
        if metadata.file_type().is_symlink() { return Err("linked message fixture rejected".into()); }
        #[cfg(windows)] {
            use std::os::windows::fs::MetadataExt;
            if metadata.file_attributes() & 0x400 != 0 { return Err("reparse message fixture rejected".into()); }
        }
    }
    Ok(())
}

fn input(root: &Path, name: &str) -> Result<String, String> {
    if !matches!(name, "message.cjs" | "author.tbl") { return Err("unexpected message fixture input".into()); }
    let path = root.join(name);
    plain_path(&path)?;
    if !path.is_file() || path.canonicalize().map_err(|error| error.to_string())?.parent() != Some(root) {
        return Err("message matrix input must be a file inside the fixture".into());
    }
    String::from_utf8(crabpad_runtime::render::image::read_bounded(&path, 4 * 1024 * 1024)?)
        .map_err(|error| error.to_string())
}

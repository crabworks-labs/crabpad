//! 本地控件输入边界：只接受目录标识，构造后持有已校验的文件快照。
use std::path::{Component, Path, PathBuf};

#[path = "../../tests/support/paths.rs"]
mod paths;

#[derive(Clone, Copy)]
pub(super) enum NegativeControl {
    None,
    Checkbox,
    RadioShadow,
}

impl NegativeControl {
    pub(super) fn parse(raw: Option<&str>) -> Result<Self, String> {
        match raw {
            None => Ok(Self::None),
            Some("--without-checkbox") => Ok(Self::Checkbox),
            Some("--without-radio-shadow") => Ok(Self::RadioShadow),
            Some(_) => Err("unknown controls negative control".into()),
        }
    }

    pub(super) fn selector(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Checkbox => Some("n-checkbox"),
            Self::RadioShadow => Some("n-radio__dot--checked"),
        }
    }
}

pub(super) struct Fixture {
    directory: PathBuf,
    bundle: String,
    styles: String,
    negative: NegativeControl,
}

impl Fixture {
    pub(super) fn load(token: &str, negative: NegativeControl) -> Result<Self, String> {
        let directory = fixture_root(token)?;
        let bundle = input(&directory, "controls.cjs")?;
        let styles = input(&directory, "author.tbl")?;
        Ok(Self { directory, bundle, styles, negative })
    }

    pub(super) fn directory(&self) -> &Path { &self.directory }
    pub(super) fn bundle(&self) -> &str { &self.bundle }
    pub(super) fn styles(&self) -> &str { &self.styles }
    pub(super) fn negative(&self) -> NegativeControl { self.negative }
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

fn fixture_root(token: &str) -> Result<PathBuf, String> {
    if !token.starts_with("controls-e2e-") || token.len() > 96
        || !token.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-') {
        return Err("expected controls-e2e directory identifier, not a path".into());
    }
    let base = paths::scratch();
    plain(&base)?;
    let base = base.canonicalize().map_err(|e| e.to_string())?;
    let candidate = base.join(token);
    plain(&candidate)?;
    let candidate = candidate.canonicalize().map_err(|e| e.to_string())?;
    if !candidate.is_dir() || candidate.parent() != Some(base.as_path()) {
        return Err("fixture must be a direct child of target/tmp".into());
    }
    Ok(candidate)
}

fn input(root: &Path, name: &str) -> Result<String, String> {
    if !matches!(name, "controls.cjs" | "author.tbl") { return Err("unexpected fixture input".into()); }
    let path = root.join(name);
    plain(&path)?;
    if !path.is_file() || path.canonicalize().map_err(|e| e.to_string())?.parent() != Some(root) {
        return Err("fixture input outside root".into());
    }
    String::from_utf8(crabpad_runtime::render::image::read_bounded(&path, 4 * 1024 * 1024)?).map_err(|e| e.to_string())
}

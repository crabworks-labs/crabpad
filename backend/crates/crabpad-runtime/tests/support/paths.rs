//! Workspace-relative inputs for tests and examples, including detached source packages.

use std::path::{Path, PathBuf};

pub fn workspace_from(start: &Path) -> Option<PathBuf> {
    start.ancestors().find_map(|dir| {
        let manifest = std::fs::read_to_string(dir.join("Cargo.toml")).ok()?;
        manifest.lines().any(|line| line.trim() == "[workspace]").then(|| dir.to_path_buf())
    })
}

pub fn workspace() -> PathBuf {
    workspace_from(Path::new(env!("CARGO_MANIFEST_DIR"))).expect("test workspace manifest")
}

pub fn scratch() -> PathBuf {
    workspace().join("target/tmp")
}

pub fn fonts() -> PathBuf {
    std::env::var_os("CRABPAD_TEST_FONT_DIR").map(PathBuf::from)
        .unwrap_or_else(|| workspace().join("assets/fonts"))
}

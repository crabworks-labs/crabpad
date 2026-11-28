#[path = "workspace.rs"]
mod workspace;

use std::path::{Path, PathBuf};

fn selected_target(project: &Path) -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .map(|path| if path.is_absolute() { path } else { project.join(path) })
        .unwrap_or_else(|| project.join("target"))
}

pub fn scratch() -> PathBuf {
    if let Some(path) = std::env::var_os("CRABPAD_TEST_TMP") {
        return PathBuf::from(path);
    }
    if let Some(path) = std::env::var_os("CARGO_TARGET_TMPDIR") {
        return PathBuf::from(path);
    }
    selected_target(&workspace::root()).join("tmp")
}

#[test]
fn scratch_defaults_under_the_selected_target() {
    let project = workspace::root();
    let expected = std::env::var_os("CRABPAD_TEST_TMP")
        .or_else(|| std::env::var_os("CARGO_TARGET_TMPDIR"))
        .map(PathBuf::from)
        .unwrap_or_else(|| selected_target(&project).join("tmp"));
    assert_eq!(scratch(), expected);
}

#[test]
fn scratch_uses_the_explicit_project_temp_root_when_configured() {
    if let Some(expected) = std::env::var_os("CRABPAD_TEST_TMP") {
        assert_eq!(scratch(), PathBuf::from(expected));
    }
}
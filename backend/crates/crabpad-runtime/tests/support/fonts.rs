#[path = "workspace.rs"]
mod workspace;

use std::path::PathBuf;

pub fn fonts() -> PathBuf {
    std::env::var_os("CRABPAD_TEST_FONT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| workspace::root().join("assets/fonts"))
}

use std::path::{Path, PathBuf};

pub(super) fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find_map(|dir| {
            let manifest = std::fs::read_to_string(dir.join("Cargo.toml")).ok()?;
            manifest
                .lines()
                .any(|line| line.trim() == "[workspace]")
                .then(|| dir.to_path_buf())
        })
        .expect("test workspace manifest")
}

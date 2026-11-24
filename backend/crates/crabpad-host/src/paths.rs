//! Product development paths belong to the workspace, not the host package.

use std::path::{Path, PathBuf};

pub fn workspace_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .expect("host workspace root")
}

pub fn target_dir() -> PathBuf {
    let root = workspace_root();
    std::env::var_os("CARGO_TARGET_DIR")
        .filter(|value| !value.is_empty())
        .map_or_else(|| root.join("target"), |value| root.join(PathBuf::from(value)))
}

/// A package inside this checkout still resolves UI, assets and evidence at the workspace.
pub fn normalize_repo_root(root: PathBuf) -> PathBuf {
    if let Some(backend) = root.ancestors().find(|dir| {
        dir.file_name().is_some_and(|name| name == "backend") && dir.join("Cargo.toml").is_file()
    }) {
        if let Some(parent) = backend.parent() {
            if std::fs::read_to_string(parent.join("Cargo.toml"))
                .is_ok_and(|manifest| manifest.contains("[workspace]"))
            {
                return parent.to_path_buf();
            }
        }
    }
    root
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn product_package_is_not_the_resource_root() {
        assert!(workspace_root().join("ui/src").is_dir());
        assert!(workspace_root().join("backend/Cargo.toml").is_file());
        assert_eq!(normalize_repo_root(PathBuf::from(env!("CARGO_MANIFEST_DIR"))), workspace_root());
    }

    #[test]
    fn all_backend_packages_share_the_checkout_resource_root() {
        let root = workspace_root();
        for package in ["backend", "backend/crates/crabpad-host", "backend/crates/crabpad-editor"] {
            let package = root.join(package);
            assert!(package.join("Cargo.toml").is_file());
            assert_eq!(normalize_repo_root(package), root);
        }
        assert_eq!(normalize_repo_root(root.to_path_buf()), root);
    }
}

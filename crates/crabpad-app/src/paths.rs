//! Product development paths belong to the application workspace, not the host repository.

use std::path::{Path, PathBuf};

pub fn workspace_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("application workspace root")
}

pub fn target_dir() -> PathBuf {
    let root = workspace_root();
    std::env::var_os("CARGO_TARGET_DIR")
        .filter(|value| !value.is_empty())
        .map_or_else(|| root.join("target"), |value| root.join(PathBuf::from(value)))
}

/// A crate directory inside this application workspace still resolves UI, assets and evidence at
/// the workspace root that owns `[workspace]`. Paths outside this checkout (fixtures, foreign
/// repositories) are never rewritten just because someone above them owns a workspace manifest.
pub fn normalize_repo_root(root: PathBuf) -> PathBuf {
    let workspace = workspace_root();
    if root == workspace {
        return root;
    }
    let inside_crates = root.strip_prefix(workspace).is_ok_and(|rel| {
        rel.components().next() == Some(std::path::Component::Normal(std::ffi::OsStr::new("crates")))
    });
    if inside_crates {
        return workspace.to_path_buf();
    }
    root
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn product_package_is_not_the_resource_root() {
        assert!(workspace_root().join("ui/src").is_dir());
        assert!(workspace_root().join("Cargo.toml").is_file());
        assert_eq!(normalize_repo_root(PathBuf::from(env!("CARGO_MANIFEST_DIR"))), workspace_root());
    }

    #[test]
    fn all_application_packages_share_the_checkout_resource_root() {
        let root = workspace_root();
        for package in ["crates/crabpad-app", "crates/crabpad-editor", "crates/crabpad-check"] {
            let package = root.join(package);
            assert!(package.join("Cargo.toml").is_file());
            assert_eq!(normalize_repo_root(package), root);
        }
        assert_eq!(normalize_repo_root(root.to_path_buf()), root);
    }
}

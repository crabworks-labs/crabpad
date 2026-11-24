use std::collections::{BTreeMap, HashSet};
use std::path::{Component, Path};
use serde::Deserialize;

pub const RUNTIME_ABI: u32 = 1;
pub const STYLE_ABI: u32 = 2;

#[derive(Deserialize)]
struct PackageManifest {
    #[serde(rename = "buildId")]
    build_id: String,
    #[serde(rename = "runtimeAbi")]
    runtime_abi: u32,
    #[serde(rename = "styleAbi")]
    style_abi: u32,
    assets: Vec<crate::asset_manifest::AssetEntry>,
}

pub struct PackageSnapshot {
    pub build_id: String,
    pub bundle: String,
    pub author_styles: String,
    pub component_styles: String,
    pub files: BTreeMap<String, Vec<u8>>,
}

fn safe_name(name: &str) -> bool {
    !name.is_empty() && !name.contains('\\') && !name.starts_with('/')
        && !name.chars().any(|c| c.is_control() || "<>:\"|?*".contains(c))
        && name.split('/').all(|part| !part.is_empty() && part != "." && part != ".."
            && !part.ends_with([' ', '.'])
            && !matches!(part.split('.').next().unwrap_or("").to_ascii_lowercase().as_str(),
                "con" | "prn" | "aux" | "nul" | "com1" | "com2" | "com3" | "com4" | "com5" | "com6" | "com7" | "com8" | "com9" |
                "lpt1" | "lpt2" | "lpt3" | "lpt4" | "lpt5" | "lpt6" | "lpt7" | "lpt8" | "lpt9"))
}

fn plain_path(path: &Path) -> Result<(), String> {
    let mut current = std::path::PathBuf::new();
    for component in path.components() {
        if matches!(component, Component::ParentDir) { return Err(format!("parent traversal: {}", path.display())); }
        current.push(component.as_os_str());
        let meta = std::fs::symlink_metadata(&current).map_err(|e| format!("{}: {e}", current.display()))?;
        #[cfg(windows)]
        let linked = { use std::os::windows::fs::MetadataExt; meta.file_attributes() & 0x400 != 0 };
        #[cfg(not(windows))]
        let linked = meta.file_type().is_symlink();
        if linked || meta.file_type().is_symlink() { return Err(format!("linked resource is not allowed: {}", current.display())); }
    }
    Ok(())
}

impl PackageSnapshot {
    pub fn load(root: &Path) -> Result<Self, String> {
        if !root.is_absolute() { return Err("package root must be absolute".into()); }
        plain_path(root)?;
        let manifest_path = root.join("assets.manifest.json");
        plain_path(&manifest_path)?;
        let bytes = crate::render::image::read_bounded(&manifest_path, 2 * 1024 * 1024)?;
        let manifest: PackageManifest = serde_json::from_slice(&bytes).map_err(|e| format!("assets.manifest.json: {e}"))?;
        if manifest.runtime_abi != RUNTIME_ABI || manifest.style_abi != STYLE_ABI {
            return Err(format!("runtime/style ABI mismatch: {}/{} expected {RUNTIME_ABI}/{STYLE_ABI}", manifest.runtime_abi, manifest.style_abi));
        }
        if manifest.build_id.is_empty() || manifest.build_id.len() > 200
            || !manifest.build_id.bytes().all(|b| b.is_ascii_alphanumeric() || b"+._-".contains(&b)) {
            return Err("invalid build ID".into());
        }
        let mut files = BTreeMap::new();
        let mut seen = HashSet::new();
        let mut total = 0u64;
        for entry in manifest.assets {
            if !safe_name(&entry.path) || !seen.insert(entry.path.to_ascii_lowercase()) || entry.path == "assets.manifest.json"
                || entry.size > 64 * 1024 * 1024 || entry.sha256.len() != 64
                || !entry.sha256.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)) {
                return Err(format!("invalid manifest entry: {}", entry.path));
            }
            total = total.checked_add(entry.size).ok_or("asset size overflow")?;
            if total > 256 * 1024 * 1024 { return Err("package snapshot exceeds 256 MiB".into()); }
            let path = root.join(&entry.path);
            plain_path(&path)?;
            let data = crate::render::image::read_bounded(&path, 64 * 1024 * 1024)?;
            if data.len() as u64 != entry.size || crate::sha256::sha256_hex(&data) != entry.sha256 {
                return Err(format!("asset size/hash mismatch: {}", entry.path));
            }
            files.insert(entry.path, data);
        }
        for required in ["app.cjs", "author.tbl", "components.tbl", "build-id.txt", "fonts/NotoSansSC-Regular.ttf", "fonts/NotoSansSC-Bold.ttf", "fonts/OFL.txt"] {
            if !files.contains_key(required) { return Err(format!("missing required asset: {required}")); }
        }
        let text = |name: &str| String::from_utf8(files[name].clone()).map_err(|_| format!("invalid UTF-8: {name}"));
        let bundle = text("app.cjs")?;
        if text("build-id.txt")?.trim() != manifest.build_id || !bundle.starts_with(&format!("/*! crabpad-build-id: {} */\n", manifest.build_id)) {
            return Err("bundle generation mismatch".into());
        }
        Ok(Self { build_id: manifest.build_id, bundle, author_styles: text("author.tbl")?, component_styles: text("components.tbl")?, files })
    }

    pub fn load_fonts(&self, font: &mut cosmic_text::FontSystem) -> Result<(), String> {
        for name in ["fonts/NotoSansSC-Regular.ttf", "fonts/NotoSansSC-Bold.ttf"] {
            let before = font.db().faces().count();
            font.db_mut().load_font_data(self.files[name].clone());
            if font.db().faces().count() <= before { return Err(format!("font contains no loadable face: {name}")); }
        }
        Ok(())
    }
}

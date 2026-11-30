//! 组件预览的显式资源快照。校验和执行消费同一份字节，产品窗口不读预览根。
use super::*;

pub(super) static PREVIEW_ASSETS: std::sync::OnceLock<PreviewAssets> = std::sync::OnceLock::new();

#[derive(Debug)]
pub(super) struct PreviewAssets {
    root: std::path::PathBuf,
    build_id: String,
    pub(super) bundle: String,
    fonts: Vec<(String, Vec<u8>)>,
}

fn preview_plain_path(path: &std::path::Path) -> Result<(), String> {
    let mut current = std::path::PathBuf::new();
    for part in path.components() {
        current.push(part.as_os_str());
        if matches!(part, std::path::Component::Prefix(_)) { continue; }
        let metadata = std::fs::symlink_metadata(&current)
            .map_err(|e| format!("{} 读取失败: {e}", current.display()))?;
        if crate::appio::is_link_metadata(&metadata) {
            return Err(format!("不允许资源链接/link: {}", current.display()));
        }
    }
    Ok(())
}

fn preview_read(root: &std::path::Path, relative: &str, limit: u64) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let path = root.join(relative);
    preview_plain_path(&path).map_err(|error| format!("{relative}: {error}"))?;
    let file = std::fs::File::open(&path).map_err(|e| format!("{relative} 读取失败: {e}"))?;
    let metadata = file.metadata().map_err(|e| format!("{relative} 读取失败: {e}"))?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > limit {
        return Err(format!("{relative} 必须是非空普通文件，size={} limit={limit}", metadata.len()));
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes).map_err(|e| format!("{relative} 读取失败: {e}"))?;
    if bytes.is_empty() || bytes.len() as u64 > limit { return Err(format!("{relative} 读取大小超限")); }
    Ok(bytes)
}

pub(super) fn preview_relative_path(value: &str) -> bool {
    !value.is_empty() && !value.contains(['\\', ':', '<', '>', '"', '|', '?', '*'])
        && !value.chars().any(char::is_control)
        && value.split('/').all(|part| !part.is_empty() && part != "." && part != ".."
            && !part.ends_with(['.', ' ']) && !matches!(part.split('.').next().unwrap_or("").to_ascii_lowercase().as_str(),
                "con" | "prn" | "aux" | "nul" | "com1" | "com2" | "com3" | "com4" | "com5" | "com6" | "com7" | "com8" | "com9"
                | "lpt1" | "lpt2" | "lpt3" | "lpt4" | "lpt5" | "lpt6" | "lpt7" | "lpt8" | "lpt9"))
}

pub(super) fn preview_build_id(value: &str) -> bool {
    !value.is_empty() && value.len() <= 200 && value.as_bytes()[0].is_ascii_alphanumeric()
        && value.bytes().all(|b| b.is_ascii_alphanumeric() || b"+._-".contains(&b))
}

impl PreviewAssets {
    pub(super) fn load(root: &std::path::Path) -> Result<Self, String> {
        use crate::asset_manifest::{Manifest, MANIFEST_FILE};
        if !root.is_absolute() || root.as_os_str().is_empty()
            || root.components().any(|c| c == std::path::Component::ParentDir) {
            return Err(format!("preview root 必须是绝对目录且不含 ..: {}", root.display()));
        }
        preview_plain_path(root)?;
        if !root.is_dir() { return Err(format!("preview root 不是目录: {}", root.display())); }
        let root = root.canonicalize().map_err(|e| format!("preview root: {e}"))?;
        let manifest_bytes = preview_read(&root, MANIFEST_FILE, 1024 * 1024)?;
        let text = std::str::from_utf8(&manifest_bytes).map_err(|e| format!("{MANIFEST_FILE} UTF-8: {e}"))?;
        let manifest = Manifest::parse(text).map_err(|e| format!("{MANIFEST_FILE} 解析失败: {e}"))?;
        if !preview_build_id(&manifest.build_id) || manifest.assets.is_empty() {
            return Err(format!("{MANIFEST_FILE} 缺少有效build-id或资产条目"));
        }
        let mut paths = std::collections::HashSet::new();
        let mut names = std::collections::HashSet::new();
        for entry in &manifest.assets {
            if !preview_relative_path(&entry.path) || entry.size == 0 || entry.size > 256 * 1024 * 1024
                || entry.sha256.len() != 64 || !entry.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(format!("{MANIFEST_FILE} path/size/hash无效: {}", entry.path));
            }
            let key = entry.path.to_ascii_lowercase();
            let name = key.rsplit('/').next().unwrap().to_string();
            if !paths.insert(key) || !names.insert(name) {
                return Err(format!("{MANIFEST_FILE} 重复path或basename: {}", entry.path));
            }
        }
        let checked = |relative: &str, limit: u64| -> Result<Vec<u8>, String> {
            if !manifest.assets.iter().any(|e| e.path == relative) {
                return Err(format!("{MANIFEST_FILE} 缺少精确路径 {relative}"));
            }
            let bytes = preview_read(&root, relative, limit)?;
            manifest.verify_bytes(relative, &bytes)?;
            Ok(bytes)
        };
        let id = String::from_utf8(checked("build-id.txt", 1024)?).map_err(|e| format!("build-id.txt UTF-8: {e}"))?;
        if id.trim() != manifest.build_id { return Err("build-id.txt 与manifest不一致".into()); }
        let bundle = String::from_utf8(checked("ui-bundle.cjs", 32 * 1024 * 1024)?).map_err(|e| format!("ui-bundle.cjs UTF-8: {e}"))?;
        let banner = format!("/*! crabpad-build-id: {} */", manifest.build_id);
        if bundle.lines().next() != Some(banner.as_str()) { return Err("ui-bundle.cjs 首部build-id与manifest不一致".into()); }
        checked("fonts/OFL.txt", 1024 * 1024)?;
        let mut fonts = Vec::new();
        for relative in ["fonts/NotoSansSC-Bold.ttf", "fonts/NotoSansSC-Regular.ttf"] {
            fonts.push((relative.to_string(), checked(relative, 32 * 1024 * 1024)?));
        }
        Ok(Self { root, build_id: manifest.build_id, bundle, fonts })
    }

    pub(super) fn load_fonts(&self, font: &mut FontSystem) -> Result<usize, String> {
        for (name, bytes) in &self.fonts {
            let before = font.db().faces().count();
            font.db_mut().load_font_data(bytes.clone());
            if font.db().faces().count() <= before { return Err(format!("{name} 无可解析字体字面")); }
        }
        Ok(self.fonts.len())
    }
}

pub(super) fn prepare_preview_assets() {
    let Some(root) = std::env::var_os("CRABPAD_PREVIEW_DIR") else { return };
    let result = PreviewAssets::load(std::path::Path::new(&root)).and_then(|assets| {
        assets.load_fonts(&mut FontSystem::new())?;
        println!("preview-assets: PASS root={} build={} bundle=ui-bundle.cjs fonts={}", assets.root.display(), assets.build_id, assets.fonts.len());
        PREVIEW_ASSETS.set(assets).map_err(|_| "preview assets initialized twice".to_string())
    });
    if let Err(error) = result {
        eprintln!("preview-assets: FAIL root={} {error}", std::path::Path::new(&root).display());
        std::process::exit(1);
    }
}

pub(super) fn new_preview_scene(component: Option<&str>, props: Option<&str>) -> VlineApp {
    new_preview_scene_with_clock(component, props, Default::default())
}

pub(super) fn new_preview_scene_with_clock(component: Option<&str>, props: Option<&str>,
    clock: crabpad_runtime::vline::host::FrameClock) -> VlineApp {
    match PREVIEW_ASSETS.get() {
        Some(assets) => VlineApp::from_source_with_clock(&assets.bundle, component, props, clock),
        None => VlineApp::new_scene_with_clock(&find_ui_bundle(), component, props, clock),
    }
}

pub(super) fn new_shot_scene(component: Option<&str>, props: Option<&str>) -> VlineApp {
    new_preview_scene_with_clock(component, props, crabpad_runtime::vline::host::FrameClock::frozen())
}

pub(super) fn load_bundled_fonts(font: &mut FontSystem) -> usize {
    if let Some(assets) = PREVIEW_ASSETS.get() {
        return assets.load_fonts(font).unwrap_or_else(|error| panic!("preview-assets: FAIL {error}"));
    }
    let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.to_path_buf()));
    let candidates = [exe_dir.map(|d| d.join("fonts")), Some(crate::paths::workspace_root().join("assets").join("fonts"))];
    let mut loaded = 0usize;
    for dir in candidates.into_iter().flatten() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue; };
        let mut files: Vec<std::path::PathBuf> = entries.flatten().map(|e| e.path()).collect();
        files.sort();
        for path in files {
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            if !matches!(ext.as_str(), "ttf" | "otf" | "ttc") { continue; }
            if let Ok(bytes) = std::fs::read(&path) {
                font.db_mut().load_font_data(bytes);
                loaded += 1;
            }
        }
        if loaded > 0 { break; }
    }
    loaded
}

pub(super) fn find_vline_bundle() -> std::path::PathBuf { find_bundle("vue-bundle.cjs") }
pub(super) fn find_ui_bundle() -> std::path::PathBuf { find_bundle("ui-bundle.cjs") }

fn find_bundle(file: &str) -> std::path::PathBuf {
    let candidates = crate::appshell::bundle_candidates(file);
    for p in &candidates { if p.exists() { return p.clone(); } }
    let tried: Vec<String> = candidates.iter().map(|p| p.display().to_string()).collect();
    panic!("{file} 缺失（先跑 node packages/crabpad-sdk/crabpad/build/build-ui.cjs）：已尝试 {}", tried.join(" | "));
}

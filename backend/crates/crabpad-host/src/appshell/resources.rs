//! 安装目录资产解析。命中的第一份 bundle 立即对账，坏副本不得退回旧资产。
use super::*;

pub(super) fn plugin_system_root_at(exe_dir: Option<&Path>) -> Option<PathBuf> {
    if let Some(dir) = exe_dir {
        let packaged = dir.join("plugins");
        if packaged.is_dir() {
            return Some(packaged);
        }
    }
    let dev = crate::paths::workspace_root().join("ui/public/plugins");
    dev.is_dir().then_some(dev)
}

pub fn bundle_candidates(file: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(dir) = std::env::var("CRABPAD_BUNDLE_DIR") {
        if !dir.trim().is_empty() {
            out.push(PathBuf::from(dir.trim()).join(file));
        }
    }
    if let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
        out.push(dir.join(file));
    }
    out.push(crate::paths::target_dir().join("bundles").join(file));
    out
}

pub(super) fn resolve_bundle(file: &str) -> Result<PathBuf, String> {
    let mut missing = Vec::new();
    for c in bundle_candidates(file) {
        if c.exists() {
            return match crate::asset_manifest::verify_bundle(&c) {
                Some(why) => Err(why),
                None => Ok(c),
            };
        }
        missing.push(c.display().to_string());
    }
    Err(format!(
        "{file} 缺失（先跑 node packages/crabpad-sdk/crabpad/build/build-ui.cjs）。已尝试：{}",
        missing.join(" | ")
    ))
}

pub(super) fn app_bundle_path() -> PathBuf {
    resolve_bundle("app-bundle.cjs").unwrap_or_else(|e| fatal_asset("缺省资产", &e))
}

pub(super) fn app_full_bundle_path() -> PathBuf {
    resolve_bundle("app-full-bundle.cjs").unwrap_or_else(|e| fatal_asset("缺省资产", &e))
}

pub(super) fn chrome_bundle_path() -> PathBuf {
    resolve_bundle("chrome-bundle.cjs").unwrap_or_else(|e| fatal_asset("缺省资产", &e))
}

pub(super) fn fatal_asset(title: &str, message: &str) -> ! {
    eprintln!("{title}: {message}");
    crate::appio::fatal_message_box(title, message);
    std::process::exit(2);
}

pub(super) fn load_bundled_fonts(font: &mut FontSystem) -> usize {
    let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.to_path_buf()));
    let candidates = [
        exe_dir.map(|d| d.join("fonts")),
        Some(crate::paths::workspace_root().join("assets").join("fonts")),
    ];
    let mut loaded = 0usize;
    for dir in candidates.into_iter().flatten() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        let mut files: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        files.sort();
        for path in files {
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            if matches!(ext.as_str(), "ttf" | "otf" | "ttc") {
                if let Ok(bytes) = std::fs::read(&path) {
                    font.db_mut().load_font_data(bytes);
                    loaded += 1;
                }
            }
        }
        if loaded > 0 {
            break;
        }
    }
    loaded
}

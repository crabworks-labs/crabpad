//! 安装目录资产解析。只解析单一标准入口 `app.cjs` 并做 `assets.manifest.json` 哈希校验。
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
    let target = crate::paths::target_dir();
    if let Ok(gen_id) = std::fs::read_to_string(target.join("current.txt")) {
        let gen_id = gen_id.trim();
        if !gen_id.is_empty() {
            out.push(target.join("build").join(gen_id).join(file));
        }
    }
    out.push(target.join("bundles").join(file));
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
        "{file} 缺失（请先通过 crabpad-sdk 构建前端 bundle）。已尝试：{}",
        missing.join(" | ")
    ))
}

pub(super) fn app_bundle_path() -> PathBuf {
    resolve_bundle("app.cjs").unwrap_or_else(|e| fatal_asset("缺省资产", &e))
}

pub(super) fn fatal_asset(title: &str, message: &str) -> ! {
    eprintln!("{title}: {message}");
    crate::appio::fatal_message_box(title, message);
    std::process::exit(2);
}

pub(crate) fn load_bundled_fonts(font: &mut FontSystem) -> usize {
    let exe_fonts = std::env::current_exe().ok().and_then(|path| path.parent().map(|dir| dir.join("fonts")));
    let sdk_dir = std::env::var("CRABPAD_SDK_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            let preferred = crate::paths::workspace_root().join("../crabkit");
            if preferred.exists() {
                preferred
            } else {
                crate::paths::workspace_root().join("../crabpad-sdk")
            }
        });
    let sdk_fonts = sdk_dir.join("assets").join("fonts");
    let dirs = exe_fonts
        .into_iter()
        .chain([sdk_fonts])
        .collect::<Vec<_>>();
    crabpad_runtime::package::load_fonts_from_dirs(font, &dirs)
}

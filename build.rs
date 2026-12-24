// CrabPad 产品声明：任务栏/资源管理器图标表 + exe 身份。
// 把资源编进 exe 的机制在 SDK（crabpad_assets::exe_resources）；版本号只取
// Cargo.toml，不在这里手抄。winit 注册的窗口类不带图标，Shell 取「exe 内嵌的
// 第一个图标」；运行期按 DPI 挂载在 appicon.rs（资源 ID 与本资源表首条 ICON 一致，
// 见 appicon::MAIN_ICON_ID 的单测）。
use std::env;
use std::path::PathBuf;

use crabpad_assets::exe_resources::{self, ExeIdentity};

fn main() {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let assets = root.join("assets");
    let script = assets.join("crabpad.rc");
    println!("cargo:rerun-if-changed={}", script.display());
    if let Ok(entries) = std::fs::read_dir(&assets) {
        let mut icons: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("ico")))
            .collect();
        icons.sort();
        for icon in icons {
            println!("cargo:rerun-if-changed={}", icon.display());
        }
    }
    if !script.is_file() {
        panic!("assets/crabpad.rc 缺失：不能构建缺少产品图标的发行程序");
    }
    let identity = ExeIdentity {
        internal_name: "crabpad".into(),
        original_filename: "crabpad.exe".into(),
        product_name: "CrabPad".into(),
        file_description: "CrabPad 轻量文本编辑器".into(),
        company_name: "CrabPad".into(),
        legal_copyright: String::new(),
        lang_id: exe_resources::LANG_ZH_CN,
    };
    if let Err(error) = exe_resources::embed_for_target(Some(&script), identity) {
        panic!("无法把图标和版本信息编进 crabpad.exe：{error}");
    }
}

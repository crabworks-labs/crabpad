// 任务栏 / 资源管理器图标：把 assets/crabpad.rc（RT_GROUP_ICON + VERSIONINFO）
// 编进 exe。winit 注册的窗口类 hIcon=0（见 window.rs::register_window_class），
// 所以 Shell 会回退到「exe 内嵌第一个图标」——不编资源就永远是通用应用图标。
// 与主产品 build.rs 同一手法，零新增 crate（rc.exe 属 Windows SDK）。
use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/crabpad.rc");
    println!("cargo:rerun-if-changed=assets/crabpad.ico");
    println!("cargo:rerun-if-changed=assets/icons");
    if env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let rc = manifest.join("assets").join("crabpad.rc");
    if !rc.is_file() {
        println!("cargo:warning=assets/crabpad.rc 缺失：exe 无内嵌图标（任务栏/资源管理器显示通用图标）");
        return;
    }
    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let res = out.join("crabpad.res");
    let Some(rc_exe) = find_rc_exe() else {
        println!("cargo:warning=未找到 Windows SDK rc.exe：跳过图标资源编译（exe 无内嵌图标）");
        return;
    };
    let status = Command::new(&rc_exe)
        .arg("/nologo")
        .arg(format!("/fo{}", res.display()))
        .current_dir(manifest.join("assets"))
        .arg(&rc)
        .status();
    match status {
        Ok(s) if s.success() => {
            println!("cargo:rustc-link-arg={}", res.display());
        }
        Ok(s) => println!("cargo:warning=rc.exe 编译图标资源失败（{s}）：exe 无内嵌图标"),
        Err(e) => println!("cargo:warning=rc.exe 不可执行（{e}）：exe 无内嵌图标"),
    }
}

/// PATH 上的 rc.exe 优先，其次按 SDK 版本降序扫 `Windows Kits\10\bin\*\x64\rc.exe`。
fn find_rc_exe() -> Option<PathBuf> {
    if let Ok(p) = which("rc.exe") {
        return Some(p);
    }
    let root = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut found: Vec<PathBuf> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(root) {
        for e in rd.flatten() {
            let cand = e.path().join("x64").join("rc.exe");
            if cand.is_file() {
                found.push(cand);
            }
        }
    }
    found.sort();
    found.into_iter().rev().next()
}

fn which(exe: &str) -> Result<PathBuf, ()> {
    for dir in env::split_paths(&env::var_os("PATH").ok_or(())?) {
        let cand = dir.join(exe);
        if cand.is_file() {
            return Ok(cand);
        }
    }
    Err(())
}

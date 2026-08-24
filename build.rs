use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/crabpad.ico");
    println!("cargo:rerun-if-changed=assets/crabpad.rc");
    if env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }

    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("Cargo manifest directory"));
    let out = PathBuf::from(env::var("OUT_DIR").expect("Cargo output directory"));
    let rc = manifest.join("assets").join("crabpad.rc");
    let res = out.join("crabpad.res");
    let sdk_rc = r"C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\rc.exe";

    let status = Command::new(sdk_rc)
        .arg("/nologo")
        .arg(format!("/fo{}", res.display()))
        .arg(&rc)
        .status()
        .expect("run Windows SDK resource compiler; install the Windows 10 SDK if rc.exe is unavailable");
    assert!(status.success(), "compile CrabPad Windows icon resource");
    println!("cargo:rustc-link-arg={}", res.display());
}

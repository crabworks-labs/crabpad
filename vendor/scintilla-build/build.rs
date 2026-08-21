//! 编译 vendored Scintilla 5.5 核心（不含 Lexilla lexer，POC 用纯文本）。
//! 只编译核心 src/*.cxx + win32 平台层，规避 crates.io 上 scintilla-sys 的旧构建脚本。

use std::path::PathBuf;

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../scintilla");
    let inc = root.join("include");
    let src = root.join("src");
    let win = root.join("win32");

    let mut b = cc::Build::new();
    b.cpp(true)
        .opt_level(3)
        .warnings(false)
        .define("STATIC_BUILD", None)
        .flag_if_supported("/std:c++17")
        .include(&inc)
        .include(&src)
        .include(&win);

    // 核心源（33 个）
    for entry in std::fs::read_dir(&src).expect("scintilla/src missing") {
        let p = entry.expect("readdir").path();
        if p.extension().map(|x| x == "cxx").unwrap_or(false) {
            b.file(p);
        }
    }
    // Win32 平台层
    for f in ["PlatWin.cxx", "HanjaDic.cxx", "ScintillaWin.cxx"] {
        b.file(win.join(f));
    }
    b.compile("scintilla");

    println!("cargo:rustc-link-lib=dylib=imm32");
    println!("cargo:rustc-link-lib=dylib=ole32");
    println!("cargo:rustc-link-lib=dylib=oleaut32");
    println!("cargo:rustc-link-lib=dylib=uuid");
    println!("cargo:rerun-if-changed=../scintilla/src");
    println!("cargo:rerun-if-changed=../scintilla/win32");
    println!("cargo:rerun-if-changed=../scintilla/include");
}

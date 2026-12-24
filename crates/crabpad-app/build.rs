// 唯一 CSS 规则表来源：`ui/src` 由 SDK 的 `crabpad-stylec` 编译成 `author.tbl`。
// 表在编译期生成到 OUT_DIR，仓库内不签入任何 `.tbl` 副本——样式与 Rust 镜像之间
// 没有第二份可能漂移的中间物。改 CSS 后 `cargo build` 自动重编（rerun-if-changed），
// 编译不过就是 CSS 过不了 SDK 的解析口径，当场停。
use std::env;
use std::path::PathBuf;

fn main() {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"))
        .join("../..");
    let ui_src = root.join("ui").join("src");
    println!("cargo:rerun-if-changed={}", ui_src.display());
    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));

    // 与 SDK CLI 的 `crabpad-stylec --compile-ui <ui-src> <tbl> <json>` 同一实现：
    // 直接调库，省掉在构建期定位 stylec 可执行文件的第二套路径解析。
    let (table, report) = crabpad_stylec::report::compile_ui_directory(&ui_src, "ui/src")
        .unwrap_or_else(|error| {
            panic!("无法把 {} 编译成产品规则表 author.tbl: {error}", ui_src.display())
        });
    std::fs::write(out.join("author.tbl"), table).expect("写入 OUT_DIR/author.tbl");
    std::fs::write(out.join("author.json"), report).expect("写入 OUT_DIR/author.json");
}

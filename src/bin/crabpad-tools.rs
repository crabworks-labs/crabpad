//! `crabpad-tools` —— 桶 A「纯计算工具」的 console 壳（第十五批 C）。
//!
//! 为什么必须是**独立 bin**：主 bin `crabpad.exe`/`gui-poc.exe` 是
//! `windows_subsystem = "windows"`，stdout 不挂控制台，`node verify.cjs` 读到的
//! 管道也是空的——判据全在输出里，静默等于没有闸门。先例见 `src/bin/k0.rs`。
//!
//! 判据本体全部在 `gui_poc::tools`（`src/tools/`），因此 `cargo test --offline
//! --release --lib` 能直接覆盖到；原 python 工具自身零测试，靠外部
//! `check-coverage-tools.py` 起子进程代跑。
//!
//! 用法：`target\release\crabpad-tools.exe <子命令> [参数]`（`help` 列出全部）。

fn main() {
    std::process::exit(gui_poc::tools::main(std::env::args().skip(1)))
}

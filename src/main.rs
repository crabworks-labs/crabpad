//! CrabPad — Rust 原生轻量文本编辑器（Windows 优先）
//! 入口：创建 eframe 窗口，注册中文字体，加载命令行参数中的文件。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod buffer;
mod lang;
mod logview;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1200.0, 800.0])
            .with_min_inner_size([560.0, 360.0])
            .with_title("CrabPad — 轻量文本编辑器"),
        ..Default::default()
    };
    eframe::run_native(
        "CrabPad",
        options,
        Box::new(|cc| {
            app::setup_fonts(&cc.egui_ctx);
            Ok(Box::new(app::App::new(cc)))
        }),
    )
}

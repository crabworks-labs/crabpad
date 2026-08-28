//! WebView2 集成：COM 手写 FFI（对照 assets/webview2/WebView2.h）、loader 装载、环境创建。
pub(crate) mod com;
pub(crate) mod handlers;
pub(crate) mod loader;
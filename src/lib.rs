//! gui-poc 库面：测量学（mem）/IME 状态机（ime）/K0 黄金差分 harness（k0）/
//! K1 编辑内核文档模型（edit）挂为 lib，供主 bin 与 `src/bin/k0.rs` 对拍器复用。
//! vline = V 线控件工具包（E5 议题 2.3）：QuickJS×Vue3 组件树 → Taffy → wgpu。
//! appio = App 宿主服务（对话框/编码/剪贴板）；appshell = 新架构 CrabPad app
//!（App 骨架批次：chrome×Vue + EditorSurface 多标签 + 宿主服务，--app 进窗）。

pub mod appicon;
pub mod appio;
pub mod appshell;
pub mod appstore;
pub mod asset_manifest;
pub mod edit;
pub mod format;
pub mod ime;
pub mod k0;
pub mod large;
pub mod meeting;
pub mod mem;
pub mod render;
pub mod sha256;
pub mod surface;
pub mod view;
pub mod vline;
pub mod workspace_find;

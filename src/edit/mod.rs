//! K1 编辑内核（实现方案 §4.1 edit/）：纯 lib，禁依赖 wgpu/winit，headless 可测。

pub mod bridge;
pub mod diff;
pub mod doc;
pub mod find;
pub mod monarch;
pub mod nav;
pub mod txn;
pub mod window_sched;

pub use bridge::KernelBridge;
pub use doc::{EditorKernelDoc, Pos, RopeDoc};
pub use txn::RopeTxn;

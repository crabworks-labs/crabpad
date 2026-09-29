//! K1 编辑内核（实现方案 §4.1 edit/）：纯 lib，禁依赖 wgpu/winit，headless 可测。

pub mod doc;

pub use doc::{EditorKernelDoc, Pos, RopeDoc};

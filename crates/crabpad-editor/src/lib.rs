//! 编辑内核：文档、事务、查找、diff、Monarch、导航与共享文本桥。
//! 纯 lib，禁依赖产品壳、wgpu/winit/QuickJS；黄金差分对拍归本库。

pub mod bridge;
pub mod diff;
pub mod doc;
pub mod find;
pub mod golden;
pub mod monarch;
pub mod nav;
pub mod op;
pub mod txn;
pub mod window_sched;

pub use bridge::KernelBridge;
pub use doc::{EditorKernelDoc, Pos, RopeDoc};
pub use op::Op;
pub use txn::RopeTxn;

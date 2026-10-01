//! gui-poc 库面：测量学（mem）/IME 状态机（ime）/K0 黄金差分 harness（k0）/
//! K1 编辑内核文档模型（edit）挂为 lib，供主 bin 与 `src/bin/k0.rs` 对拍器复用。

pub mod edit;
pub mod ime;
pub mod k0;
pub mod mem;
pub mod render;
pub mod surface;
pub mod view;

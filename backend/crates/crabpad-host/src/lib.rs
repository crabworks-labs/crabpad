//! CrabPad 原生宿主：窗口、编辑表面与 Vue 组件运行时的产品接线。
//! 通用运行时不反向依赖本库；业务算法由各自的独立 crate 提供。

pub mod appicon;
pub mod appio;
pub mod appshell;
pub mod entry;
pub mod mem;
pub mod paths;
pub mod surface;
pub mod vline;

pub use crabpad_assets::{asset_manifest, sha256};
pub use crabpad_editor as edit;
pub use crabpad_editor::golden;
pub use crabpad_meeting as meeting;
pub use crabpad_plugins as plugins;
pub use crabpad_runtime::{ime, input, render, view};
pub use crabpad_runtime::render::shot;
pub use crabpad_store as appstore;
pub use crabpad_text::format;
pub use crabpad_workspace::{large, workspace_find};

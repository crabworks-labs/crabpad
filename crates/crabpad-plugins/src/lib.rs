//! 插件发现、清单校验、语言映射与资源读取。根路径与启用状态由宿主注入。

pub mod policy;
mod registry;

pub use policy::{SYSTEM_PLUGIN_IDS, is_system_plugin_id, is_valid_plugin_id, remove_plugin_dir};
pub use registry::{PLUGIN_API_VERSION, PluginEntry, PluginRegistry};

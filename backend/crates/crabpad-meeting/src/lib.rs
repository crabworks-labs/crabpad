//! 会议域：会话模型、状态机、存储、迁移与进程内音频/ASR/LLM 管线。
//! 宿主只负责桥命令、后台投递与 UI 会话编排，不持有第二份业务实现。

mod model;
mod state;
mod time;
mod storage;
mod wire;
mod settings;
mod profiles;
mod transcript;
mod recording;
mod search;
mod migration;

pub mod asr;
pub mod llm;

pub(crate) use crabpad_assets::sha256;

pub use model::*;
pub use state::*;
pub use time::*;
pub use storage::*;
pub use wire::*;
pub use settings::*;
pub use profiles::*;
pub use transcript::*;
pub use recording::*;
pub use search::*;
pub use migration::*;

#[cfg(test)]
mod tests;

//! 文本编码、文件读写与格式化；不依赖窗口、渲染器或 JS 运行时。

pub mod codec;
pub mod file;
pub mod format;
pub use file::file_format_display;

pub use codec::{MAX_OPEN_BYTES, decode_as, detect_and_decode, read_file_as, save_encode,
    save_encode_with_bom};

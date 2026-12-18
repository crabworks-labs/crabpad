//! 编辑操作契约：黄金差分脚本与事务内核共用同一类型，serde 形状保持不变。

use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Op {
    /// 在当前光标键入文本（\n 用 newline 表达，保持操作原子性对齐编辑器）
    Type { text: String },
    /// 回车断行
    Newline,
    /// 退格（光标前删一字符）
    Backspace,
    /// 撤销 / 重做
    Undo,
    Redo,
    /// 光标移动（line/col 均 1 起，对齐 Position 口径）
    MoveTo { line: usize, col: usize },
}

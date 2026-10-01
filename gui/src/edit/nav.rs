//! K2 后续（M3）：单光标导航 + 坐标桥接。
//!
//! 坐标口径沿 K1：`Pos { line, col }` 1 起、col 按 char 计（Monaco 对齐）。
//! 渲染层（view.rs）为行内字节口径——`col_of_byte`/`byte_of_col` 是两套口径
//! 的唯一桥。纯 lib（禁 wgpu/winit），headless 单测。
//! RopeTxn 的 M3 编辑事务（insert_text_at/delete_backward/delete_range）在
//! txn.rs（私有字段同模块）。

use super::doc::{EditorKernelDoc, Pos};
use super::txn::RopeTxn;

/// 光标导航方向（M3 GUI 键盘）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nav {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
}

/// 单光标导航：char 步进（跨行 Left/Right 首尾跳转）、Up/Down 保守列钳制
/// （理想列记忆留后续）、Home/End 行首尾。
pub fn move_caret(k: &RopeTxn, pos: Pos, nav: Nav) -> Pos {
    let line_len = |l: usize| k.line_str(l).chars().count();
    match nav {
        Nav::Left => {
            if pos.col > 1 {
                Pos { line: pos.line, col: pos.col - 1 }
            } else if pos.line > 1 {
                Pos { line: pos.line - 1, col: line_len(pos.line - 1) + 1 }
            } else {
                pos
            }
        }
        Nav::Right => {
            if pos.col <= line_len(pos.line) {
                Pos { line: pos.line, col: pos.col + 1 }
            } else if pos.line < k.line_count() {
                Pos { line: pos.line + 1, col: 1 }
            } else {
                pos
            }
        }
        Nav::Up => {
            if pos.line <= 1 {
                Pos { line: 1, col: 1 }
            } else {
                let target = pos.line - 1;
                Pos { line: target, col: line_len(target).min(pos.col - 1) + 1 }
            }
        }
        Nav::Down => {
            if pos.line >= k.line_count() {
                Pos { line: pos.line, col: line_len(pos.line) + 1 }
            } else {
                let target = pos.line + 1;
                Pos { line: target, col: line_len(target).min(pos.col - 1) + 1 }
            }
        }
        Nav::Home => Pos { line: pos.line, col: 1 },
        Nav::End => Pos { line: pos.line, col: line_len(pos.line) + 1 },
    }
}

/// 选区端点排序（Pos 字典序）
pub fn order_pos(a: Pos, b: Pos) -> (Pos, Pos) {
    if (a.line, a.col) <= (b.line, b.col) {
        (a, b)
    } else {
        (b, a)
    }
}

/// 行文本 + 行内字节偏移 → col（1 起 char 列；byte 来自像素 hit-test，
/// 已按字形边界对齐，此处兜底钳到字符边界）
pub fn col_of_byte(line_text: &str, byte: usize) -> usize {
    let mut end = byte.min(line_text.len());
    while end > 0 && !line_text.is_char_boundary(end) {
        end -= 1;
    }
    line_text[..end].chars().count() + 1
}

/// col（1 起 char 列）→ 行内字节偏移（渲染 hit 用）
pub fn byte_of_col(line_text: &str, col: usize) -> usize {
    line_text
        .chars()
        .take(col.saturating_sub(1))
        .map(|c| c.len_utf8())
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nav_crosses_lines_and_clamps() {
        let k = RopeTxn::new("你好\nab");
        assert_eq!(move_caret(&k, Pos { line: 1, col: 3 }, Nav::Left), Pos { line: 1, col: 2 });
        assert_eq!(move_caret(&k, Pos { line: 2, col: 1 }, Nav::Left), Pos { line: 1, col: 3 });
        assert_eq!(move_caret(&k, Pos { line: 1, col: 3 }, Nav::Right), Pos { line: 2, col: 1 });
        assert_eq!(move_caret(&k, Pos { line: 2, col: 3 }, Nav::Right), Pos { line: 2, col: 3 });
        assert_eq!(move_caret(&k, Pos { line: 2, col: 3 }, Nav::Up), Pos { line: 1, col: 3 });
        assert_eq!(move_caret(&k, Pos { line: 1, col: 3 }, Nav::Down), Pos { line: 2, col: 3 });
        assert_eq!(move_caret(&k, Pos { line: 2, col: 2 }, Nav::Home), Pos { line: 2, col: 1 });
        assert_eq!(move_caret(&k, Pos { line: 2, col: 1 }, Nav::End), Pos { line: 2, col: 3 });
        assert_eq!(move_caret(&k, Pos { line: 1, col: 2 }, Nav::Up), Pos { line: 1, col: 1 });
    }

    #[test]
    fn col_byte_bridge_roundtrip_with_cjk() {
        let text = "你好ab";
        assert_eq!(byte_of_col(text, 1), 0);
        assert_eq!(byte_of_col(text, 2), 3);
        assert_eq!(byte_of_col(text, 3), 6);
        assert_eq!(byte_of_col(text, 5), 8);
        assert_eq!(col_of_byte(text, 0), 1);
        assert_eq!(col_of_byte(text, 3), 2);
        assert_eq!(col_of_byte(text, 8), 5);
        // 非边界兜底（像素 hit 恒在字形边界，防御性钳位）：byte 4 仍在
        // 「好」(3..6) 内 → 钳到 3 → col 2
        assert_eq!(col_of_byte(text, 4), 2);
    }

    #[test]
    fn order_pos_lexicographic() {
        let a = Pos { line: 2, col: 1 };
        let b = Pos { line: 1, col: 9 };
        assert_eq!(order_pos(a, b), (b, a));
    }
}

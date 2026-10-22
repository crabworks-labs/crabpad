//! K1 编辑内核文档模型（实现方案 §3 K1，gate = trait 冻结）。
//!
//! `EditorKernelDoc` 是内核的稳定接口面：K0 harness、K2 事务/撤销、K3 查找、
//! K4 Monarch 着色、M5 渲染对接全部只依赖此 trait（+ K2 将追加的事务分组
//! 能力）。坐标口径与 Monaco/K0 对齐：line/col 均 1 起，col 按 char 计。
//!
//! 本模块位于 edit/ 纯 lib（禁依赖 wgpu/winit），headless 单测。
//!
//! 冻结纪律：trait 方法自本注释起为冻结面；新增能力走「新 trait + 超级
//! trait 组合」（如 K2 的 `EditorKernelTxn: EditorKernelDoc`），不改动既有
//! 签名——K0 golden corpus 的形状由它背书。

use std::ops::Range;

/// 行列位置（1 起，col 按 char 计；与 Monaco Position / K0 脚本同口径）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pos {
    pub line: usize,
    pub col: usize,
}

/// 编辑内核文档稳定接口（K1 冻结面）。
///
/// 实现者：`RopeDoc`（ropey 1.6，本模块）。K0 的 `NaiveDoc` 是 harness
/// 参照实现，不受此 trait 约束。
pub trait EditorKernelDoc {
    /// 全文（行尾统一 \n；是否含末尾换行由内容决定）
    fn text(&self) -> String;
    /// 总字符数（char 计，非字节）
    fn len_chars(&self) -> usize;
    fn is_empty(&self) -> bool {
        self.len_chars() == 0
    }
    /// 行数（1 起；"a\nb" = 2 行，"a\n" = 2 行——与 Monaco lineCount 口径一致）
    fn line_count(&self) -> usize;
    /// 某行文本（1 起；不含行尾符；越界返回空串）
    fn line_str(&self, line: usize) -> String;
    /// (line, col) → char 偏移（越界钳位到文本尾）
    fn offset_of(&self, pos: Pos) -> usize;
    /// char 偏移 → (line, col)
    fn pos_of(&self, offset: usize) -> Pos;
    /// 在 char 偏移处插入文本（text 可含 \n）
    fn insert(&mut self, offset: usize, text: &str);
    /// 删除 char 偏移区间 [start, end)
    fn remove(&mut self, range: Range<usize>);
}

/// ropey 1.6 封装（钉 1.6 不追 2.0-beta，见方案 §2.1）。
#[derive(Clone)]
pub struct RopeDoc {
    rope: ropey::Rope,
}

impl RopeDoc {
    pub fn new(initial: &str) -> Self {
        Self {
            rope: ropey::Rope::from_str(initial),
        }
    }
}

impl EditorKernelDoc for RopeDoc {
    fn text(&self) -> String {
        self.rope.to_string()
    }

    fn len_chars(&self) -> usize {
        self.rope.len_chars()
    }

    fn line_count(&self) -> usize {
        // ropey len_lines：末尾 \n 后的空行计入（"a\n"=2 行），与 Monaco lineCount 对齐
        self.rope.len_lines()
    }

    fn line_str(&self, line: usize) -> String {
        if line == 0 || line > self.line_count() {
            return String::new();
        }
        self.rope.line(line - 1).to_string().trim_end_matches(['\n', '\r']).to_string()
    }

    fn offset_of(&self, pos: Pos) -> usize {
        if pos.line == 0 {
            return 0;
        }
        // 越界钳位：行超出 → 文本尾；列超出 → 行尾
        let line = pos.line.min(self.line_count());
        let line_start = self.rope.try_line_to_char(line - 1).unwrap_or(self.rope.len_chars());
        let line_len = self.rope.line(line - 1).len_chars();
        let col_chars = self.line_str(line).chars().count().min(pos.col.saturating_sub(1));
        let _ = line_len;
        line_start + col_chars
    }

    fn pos_of(&self, offset: usize) -> Pos {
        let offset = offset.min(self.rope.len_chars());
        let line = self.rope.try_char_to_line(offset).unwrap_or(0) + 1; // 1 起
        let line_start = self.rope.try_line_to_char(line - 1).unwrap_or(offset);
        let col = self.rope.slice(line_start..offset).chars().count() + 1;
        Pos { line, col }
    }

    fn insert(&mut self, offset: usize, text: &str) {
        let offset = offset.min(self.rope.len_chars());
        self.rope.insert(offset, text);
    }

    fn remove(&mut self, range: Range<usize>) {
        let start = range.start.min(self.rope.len_chars());
        let end = range.end.min(self.rope.len_chars());
        if start < end {
            self.rope.remove(start..end);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(s: &str) -> RopeDoc {
        RopeDoc::new(s)
    }

    #[test]
    fn line_count_matches_monaco_semantics() {
        assert_eq!(doc("").line_count(), 1); // Monaco：空文档 lineCount=1
        assert_eq!(doc("a").line_count(), 1);
        assert_eq!(doc("a\nb").line_count(), 2);
        assert_eq!(doc("a\n").line_count(), 2); // 尾换行 = 末尾空行计入
        assert_eq!(doc("你好\n世界\n").line_count(), 3);
    }

    #[test]
    fn line_str_excludes_terminator() {
        let d = doc("ab\ncd\n");
        assert_eq!(d.line_str(1), "ab");
        assert_eq!(d.line_str(2), "cd");
        assert_eq!(d.line_str(3), "");
        assert_eq!(d.line_str(99), "");
    }

    #[test]
    fn offset_pos_roundtrip_with_cjk() {
        let d = doc("你好\nab");
        // 行 1 col 3（"你好" 尾）= char 2
        assert_eq!(d.offset_of(Pos { line: 1, col: 3 }), 2);
        // 行 2 col 1 = char 3（跨过 \n）
        assert_eq!(d.offset_of(Pos { line: 2, col: 1 }), 3);
        assert_eq!(d.pos_of(2), Pos { line: 1, col: 3 });
        assert_eq!(d.pos_of(3), Pos { line: 2, col: 1 });
        // 越界钳位
        assert_eq!(d.offset_of(Pos { line: 99, col: 99 }), d.len_chars());
    }

    #[test]
    fn insert_with_newline_splits_line() {
        let mut d = doc("ac");
        d.insert(1, "b\nd");
        assert_eq!(d.text(), "ab\ndc");
        assert_eq!(d.line_count(), 2);
        assert_eq!(d.line_str(1), "ab");
        assert_eq!(d.line_str(2), "dc");
    }

    #[test]
    fn remove_range_clamped() {
        let mut d = doc("你好世界");
        d.remove(1..3); // 删 "好世"
        assert_eq!(d.text(), "你界");
        d.remove(5..9); // 越界钳位，no-op
        assert_eq!(d.text(), "你界");
    }
}

//! K2 开篇：事务化撤销（Monaco 分组语义 golden 对齐版）。
//!
//! 分组规则（由 K0 golden 三场景实测反推，全部吻合——见 testdata/golden）：
//! 1. 插入（type/newline）与上一个**插入型**单元合并（跨 moveTo 亦合并）；
//! 2. backspace **总是开启新单元**（不与插入单元合并）；
//! 3. undo/redo 打断合并链（其后的插入开启新单元）；
//! 4. moveTo 只移动光标，不影响单元。
//!
//! 推导记录：typing-basic(depth3)= {hello,NL,世界}{BS}{界}；cursor-edit(depth2)=
//! {ac,NL,第二行,b(跨 move 合并)}{BS}；undo-redo(depth2)= {abc,def}{ghi}——
//! 文本与 undo_depth 双双与 Monaco 观测精确一致。

use super::doc::{EditorKernelDoc, Pos, RopeDoc};
use crate::k0::Op;

/// 单个撤销单元：单元前/后的全文快照（rope 场景下可后续优化为增量，先保正确）
#[derive(Debug, Clone)]
struct TxnUnit {
    before: String,
    after: String,
}

/// 带事务撤销的内核文档（K2 第一步：单光标 + Monaco 分组语义）
pub struct RopeTxn {
    doc: RopeDoc,
    undo_stack: Vec<TxnUnit>,
    redo_stack: Vec<TxnUnit>,
    /// 上一个单元是否为插入型（决定后续插入能否合并）
    last_unit_insert: bool,
}

impl RopeTxn {
    pub fn new(initial: &str) -> Self {
        Self {
            doc: RopeDoc::new(initial),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            last_unit_insert: false,
        }
    }

    /// 应用一个脚本操作（含撤销分组语义）；返回操作后光标
    pub fn apply_op(&mut self, caret: Pos, op: &Op) -> Pos {
        match op {
            Op::Type { text } => {
                let before = self.doc.text();
                let at = self.doc.offset_of(caret);
                self.doc.insert(at, text);
                self.record_insert(before);
                Pos {
                    line: caret.line,
                    col: caret.col + text.chars().count(),
                }
            }
            Op::Newline => {
                let before = self.doc.text();
                let at = self.doc.offset_of(caret);
                self.doc.insert(at, "\n");
                self.record_insert(before);
                Pos {
                    line: caret.line + 1,
                    col: 1,
                }
            }
            Op::Backspace => {
                if caret.col <= 1 {
                    return caret; // 行首回退（跨行合并删除）留待 K2 后续，golden 未覆盖
                }
                let before = self.doc.text();
                let at = self.doc.offset_of(caret);
                self.doc.remove(at.saturating_sub(1)..at);
                // backspace 总是开启新单元（规则 2）
                self.push_unit(before);
                Pos {
                    line: caret.line,
                    col: caret.col - 1,
                }
            }
            Op::Undo => {
                self.undo();
                self.tail_pos()
            }
            Op::Redo => {
                self.redo();
                self.tail_pos()
            }
            Op::MoveTo { line, col } => Pos {
                line: *line,
                col: *col,
            },
        }
    }

    /// 插入型操作：可合并则更新栈顶单元 after，否则压新单元
    fn record_insert(&mut self, before: String) {
        let after = self.doc.text();
        if self.last_unit_insert {
            if let Some(unit) = self.undo_stack.last_mut() {
                unit.after = after;
            }
        } else {
            self.undo_stack.push(TxnUnit { before, after });
            self.last_unit_insert = true;
        }
        self.redo_stack.clear();
    }

    /// backspace：压新单元（不合并）
    fn push_unit(&mut self, before: String) {
        let after = self.doc.text();
        self.undo_stack.push(TxnUnit { before, after });
        self.last_unit_insert = false;
        self.redo_stack.clear();
    }

    pub fn undo(&mut self) {
        if let Some(unit) = self.undo_stack.pop() {
            self.redo_stack.push(unit.clone());
            self.set_text(&unit.before);
            self.last_unit_insert = false;
        }
    }

    pub fn redo(&mut self) {
        if let Some(unit) = self.redo_stack.pop() {
            self.undo_stack.push(unit.clone());
            self.set_text(&unit.after);
            self.last_unit_insert = false;
        }
    }

    fn set_text(&mut self, text: &str) {
        self.doc.remove(0..self.doc.len_chars());
        self.doc.insert(0, text);
    }

    fn tail_pos(&self) -> Pos {
        let text = self.doc.text();
        let line = text.split('\n').count();
        let col = text.split('\n').next_back().map_or(1, |l| l.chars().count() + 1);
        Pos { line, col }
    }

    /// 重放 K0 操作脚本（内置光标跟踪），返回最终光标
    pub fn run_ops(&mut self, ops: &[Op]) -> Pos {
        let mut caret = Pos { line: 1, col: 1 };
        for op in ops {
            caret = self.apply_op(caret, op);
        }
        caret
    }

    /* ---------------- M3：GUI 接线用编辑事务（新方法，冻结面不动） ---------------- */

    /// caret 处插入文本（可含 \n；分组语义与 Op::Type 同源——与上一个插入型
    /// 单元合并）。返回插入后 caret。
    pub fn insert_text_at(&mut self, caret: Pos, text: &str) -> Pos {
        let before = self.doc.text();
        let at = self.doc.offset_of(caret);
        self.doc.insert(at, text);
        self.record_insert(before);
        self.doc.pos_of(at + text.chars().count())
    }

    /// 退格。行内删前一 char；行首删 \n 合并到上一行行尾（K0 golden 未覆盖的
    /// 扩展，语义 = Monaco BS）。backspace 恒开启新撤销单元（规则 2）。
    /// 返回 (新 caret, 是否有删除)。
    pub fn delete_backward(&mut self, caret: Pos) -> (Pos, bool) {
        if caret.line == 1 && caret.col <= 1 {
            return (caret, false);
        }
        let before = self.doc.text();
        let at = self.doc.offset_of(caret);
        if caret.col <= 1 {
            // 行首：删换行符合并（落上一行尾）——上一行长度须在删除前取
            // （合并后该行已包含本行内容）
            let prev_len = self.doc.line_str(caret.line - 1).chars().count();
            self.doc.remove(at - 1..at);
            self.push_unit(before);
            (Pos { line: caret.line - 1, col: prev_len + 1 }, true)
        } else {
            self.doc.remove(at - 1..at);
            self.push_unit(before);
            (Pos { line: caret.line, col: caret.col - 1 }, true)
        }
    }

    /// 删除选区（两端自动排序）；空选区 no-op。恒开启新撤销单元。
    pub fn delete_range(&mut self, a: Pos, b: Pos) -> bool {
        let (start, end) = crate::edit::nav::order_pos(a, b);
        if start == end {
            return false;
        }
        let before = self.doc.text();
        let s = self.doc.offset_of(start);
        let e = self.doc.offset_of(end);
        self.doc.remove(s..e);
        self.push_unit(before);
        true
    }

    /// 规范化输出（与 K0 Expect 对齐：text + undo_depth）
    pub fn capture(&self) -> (Option<String>, Option<usize>) {
        (
            Some(self.doc.text()),
            Some(self.undo_stack.len()),
        )
    }
}

// EditorKernelDoc 委托（K2 后续：事务能力经 EditorKernelTxn 超级 trait 暴露）
impl EditorKernelDoc for RopeTxn {
    fn text(&self) -> String {
        self.doc.text()
    }
    fn len_chars(&self) -> usize {
        self.doc.len_chars()
    }
    fn line_count(&self) -> usize {
        self.doc.line_count()
    }
    fn line_str(&self, line: usize) -> String {
        self.doc.line_str(line)
    }
    fn offset_of(&self, pos: Pos) -> usize {
        self.doc.offset_of(pos)
    }
    fn pos_of(&self, offset: usize) -> Pos {
        self.doc.pos_of(offset)
    }
    fn insert(&mut self, offset: usize, text: &str) {
        self.doc.insert(offset, text)
    }
    fn remove(&mut self, range: std::ops::Range<usize>) {
        self.doc.remove(range)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::k0::Op;

    fn txn(ops: &[Op]) -> RopeTxn {
        let mut t = RopeTxn::new("");
        t.run_ops(ops);
        t
    }

    #[test]
    fn golden_undo_redo_scenario_text_exact() {
        // golden undo-redo：Monaco 观测最终文本 abcdefghi（含撤销合并语义）
        let t = txn(&[
            Op::Type { text: "abc".into() },
            Op::Type { text: "def".into() },
            Op::Undo,
            Op::Undo,
            Op::Redo,
            Op::Type { text: "ghi".into() },
        ]);
        let (text, depth) = t.capture();
        assert_eq!(text.as_deref(), Some("abcdefghi"));
        assert_eq!(depth, Some(2)); // {abc,def} 与 {ghi} 两个单元
    }

    #[test]
    fn backspace_starts_new_unit() {
        // golden typing-basic 的分组：{hello,NL,世界}{BS}{界} → depth 3
        let t = txn(&[
            Op::Type { text: "hello".into() },
            Op::Newline,
            Op::Type { text: "世界".into() },
            Op::Backspace,
            Op::Type { text: "界".into() },
        ]);
        let (_, depth) = t.capture();
        assert_eq!(depth, Some(3));
        assert_eq!(t.text(), "hello\n世界");
    }

    #[test]
    fn insert_merges_across_move() {
        // golden cursor-edit 的分组：move 不打断插入合并 → depth 2
        let t = txn(&[
            Op::Type { text: "ac".into() },
            Op::Newline,
            Op::Type { text: "第二行".into() },
            Op::MoveTo { line: 1, col: 2 },
            Op::Type { text: "b".into() },
            Op::MoveTo { line: 2, col: 4 },
            Op::Backspace,
        ]);
        let (text, depth) = t.capture();
        // 末尾 BS 删掉"行"
        assert_eq!(text.as_deref(), Some("abc\n第二"));
        assert_eq!(depth, Some(2));
    }

    #[test]
    fn undo_after_backspace_restores_unit() {
        let mut t = txn(&[
            Op::Type { text: "hello".into() },
            Op::Backspace,
        ]);
        // {hello}{BS}：undo 撤销 BS → "hello"
        t.undo();
        assert_eq!(t.text(), "hello");
    }

    /* ---------------- M3 事务扩展（nav.rs 配合的接线路径） ---------------- */

    #[test]
    fn insert_text_at_multiline_and_grouping() {
        let mut k = RopeTxn::new("ac");
        let c = k.insert_text_at(Pos { line: 1, col: 2 }, "b\nd");
        assert_eq!(k.text(), "ab\ndc");
        assert_eq!(c, Pos { line: 2, col: 2 });
        // 与后续插入合并（K2 规则 1）
        let c2 = k.insert_text_at(c, "x");
        assert_eq!(k.capture().1, Some(1), "连续插入同单元");
        assert_eq!(c2, Pos { line: 2, col: 3 });
    }

    #[test]
    fn delete_backward_joins_lines_new_unit() {
        let mut k = RopeTxn::new("ab\ncd");
        let (c, hit) = k.delete_backward(Pos { line: 2, col: 1 });
        assert!(hit);
        assert_eq!(k.text(), "abcd");
        assert_eq!(c, Pos { line: 1, col: 3 }, "合并后落到上一行尾");
        assert_eq!(k.capture().1, Some(1));
        // 文首退格 no-op
        let (c2, hit2) = k.delete_backward(Pos { line: 1, col: 1 });
        assert!(!hit2);
        assert_eq!(c2, Pos { line: 1, col: 1 });
    }

    #[test]
    fn delete_range_then_insert_replaces_selection() {
        let mut k = RopeTxn::new("你好世界");
        assert!(k.delete_range(Pos { line: 1, col: 2 }, Pos { line: 1, col: 4 }));
        assert_eq!(k.text(), "你界");
        let c = k.insert_text_at(Pos { line: 1, col: 2 }, "XX");
        assert_eq!(k.text(), "你XX界");
        assert_eq!(c, Pos { line: 1, col: 4 });
        // 空选区 no-op
        assert!(!k.delete_range(Pos { line: 1, col: 1 }, Pos { line: 1, col: 1 }));
    }

    #[test]
    fn m3_edit_sequence_with_undo_redo() {
        // M3 接线路径的全序列模拟：输入/换行/退格/undo/redo 混合
        let mut k = RopeTxn::new("");
        let mut caret = Pos { line: 1, col: 1 };
        caret = k.insert_text_at(caret, "hello");
        caret = k.insert_text_at(caret, "\n");
        caret = k.insert_text_at(caret, "世界");
        assert_eq!(k.text(), "hello\n世界");
        let (c, hit) = k.delete_backward(caret);
        assert!(hit && c.col == caret.col - 1);
        assert_eq!(k.text(), "hello\n世");
        k.undo();
        assert_eq!(k.text(), "hello\n世界");
        k.undo();
        assert_eq!(k.text(), "");
        k.redo();
        assert_eq!(k.text(), "hello\n世界");
        // redo 只恢复了插入单元（BS 单元仍在 redo 栈）：undo_stack = 1
        assert_eq!(k.capture().1, Some(1));
    }
}

//! K0 黄金差分 harness（实现方案 §3 K0）：操作脚本 JSON 驱动内核 → 规范化输出
//! （文本 + 选区 + undo 深度 + token 流）。golden corpus 是 WebView2 时代由
//! `tools/gen-golden-cdp.mjs`（CDP 驱动编辑器）生成的冻结基线；生成器已随
//! WebView2 退役删除（仅存于 Git 历史），语料不再重新生成。
//!
//! K0 阶段的内核是 NaiveDoc（String + 快照栈）——用于把「脚本解析 → 操作应用 →
//! 规范化输出 → 对拍」管线先钉死；K1 ropey 模型落地后替换 Doc 实现，脚本格式、
//! 规范化与比对器不变。
//!
//! 操作脚本（.ops.json）：
//! ```json
//! { "name": "typing-basic", "lang": "plaintext", "initial": "",
//!   "ops": [ {"op":"type","text":"hello"}, {"op":"newline"}, {"op":"undo"} ],
//!   "expect": { "text": "...", "selections": [[l,c,l,c]], "undo_depth": 2,
//!               "tokens": [[{"s":0,"e":5,"t":"..."}]] } }
//! ```
//! expect 段由生成器回填（编辑器观测值）；undo_depth = 连续 undo 至文本不再
//! 变化的步数（行为语义，编辑器无公开 undo 深度 API）；tokens 为
//! editorApi.editor.tokenize 的逐行 (startOffset,endOffset,type) 序列。

use crate::edit::{EditorKernelDoc, Pos as KernelPos};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct Script {
    pub name: String,
    #[serde(default)]
    #[allow(dead_code)]
    pub lang: String,
    #[serde(default)]
    pub initial: String,
    pub ops: Vec<Op>,
    /// 允许分歧的段落（undo_depth/selections/tokens/text）——记录不判失败；
    /// 典型用途：K0 朴素内核无法表达的编辑器语义（如连续 type 合并的撤销粒度），
    /// 留待 K2 实现后从 tolerance 移除。
    #[serde(default)]
    pub tolerance: Vec<String>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub expect: Option<Expect>,
}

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

/// 规范化输出（编辑器观测侧与 Rust 侧同一形状）
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
pub struct Expect {
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub selections: Option<Vec<[usize; 4]>>,
    #[serde(default)]
    pub undo_depth: Option<usize>,
    #[serde(default)]
    pub tokens: Option<Vec<Vec<TokenSpan>>>,
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct TokenSpan {
    pub s: usize,
    pub e: usize,
    pub t: String,
}

/// K0 朴素文档：String 文本 + 单光标（1 起 line/col）+ 快照式 undo 栈。
/// 刻意不追求正确性完备（无多光标/无 undo 分组）——它是管线的占位内核。
pub struct NaiveDoc {
    text: String,
    line: usize,
    col: usize,
    undo_stack: Vec<String>,
    redo_stack: Vec<String>,
}

impl NaiveDoc {
    pub fn new(initial: &str) -> Self {
        Self {
            text: initial.to_string(),
            line: 1,
            col: 1,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        }
    }

    /// line/col（1 起）→ 字节偏移；越界钳到文本尾
    fn offset_of(&self, line: usize, col: usize) -> usize {
        let mut off = 0usize;
        for (i, l) in self.text.split('\n').enumerate() {
            if i + 1 == line {
                let mut byte_col = 0usize;
                for (bi, ch) in l.char_indices() {
                    if byte_col + 1 == col {
                        return off + bi;
                    }
                    let _ = ch;
                    byte_col += 1;
                }
                return off + l.len();
            }
            off += l.len() + 1; // 含 \n
        }
        self.text.len()
    }

    fn snapshot(&mut self) {
        self.undo_stack.push(self.text.clone());
        self.redo_stack.clear();
    }

    pub fn apply(&mut self, op: &Op) {
        match op {
            Op::Type { text } => {
                self.snapshot();
                let at = self.offset_of(self.line, self.col);
                self.text.insert_str(at, text);
                self.col += text.chars().count();
            }
            Op::Newline => {
                self.snapshot();
                let at = self.offset_of(self.line, self.col);
                self.text.insert(at, '\n');
                self.line += 1;
                self.col = 1;
            }
            Op::Backspace => {
                if self.col <= 1 {
                    return;
                }
                self.snapshot();
                let at = self.offset_of(self.line, self.col);
                // 删光标前一字符（按 char 边界回退）
                let prev = self.text[..at].char_indices().last().map(|(i, _)| i);
                if let Some(pi) = prev {
                    self.text.drain(pi..at);
                    self.col -= 1;
                }
            }
            Op::Undo => {
                if let Some(prev) = self.undo_stack.pop() {
                    self.redo_stack.push(std::mem::replace(&mut self.text, prev));
                    // undo 后光标归位文档尾（朴素语义，K2 换成真实选区模型）
                    let (l, c) = self.tail_pos();
                    self.line = l;
                    self.col = c;
                }
            }
            Op::Redo => {
                if let Some(next) = self.redo_stack.pop() {
                    self.undo_stack.push(std::mem::replace(&mut self.text, next));
                    let (l, c) = self.tail_pos();
                    self.line = l;
                    self.col = c;
                }
            }
            Op::MoveTo { line, col } => {
                self.line = *line;
                self.col = *col;
            }
        }
    }

    fn tail_pos(&self) -> (usize, usize) {
        let lines = self.text.split('\n').count();
        let last_len = self.text.split('\n').next_back().map_or(0, |l| l.chars().count());
        (lines, last_len + 1)
    }

    pub fn run(&mut self, ops: &[Op]) {
        for op in ops {
            self.apply(op);
        }
    }

    /// 规范化输出：K0 只产 text + undo_depth（= 栈深行为语义），selections/tokens
    /// 待 K1/K2/K4 内核能力就位后产出；对拍时缺省段跳过（None 不比）。
    pub fn capture(&self) -> Expect {
        Expect {
            text: Some(self.text.clone()),
            selections: None,
            undo_depth: Some(self.undo_stack.len()),
            tokens: None,
        }
    }
}

/// K1 起：操作脚本可直接驱动内核 trait（K2 前无 undo 能力，Undo/Redo 跳过）。
/// 光标由本函数跟踪（内核 trait 无光标概念——选区/多光标属 K2 选区模型）。
pub fn run_ops_on_kernel(doc: &mut dyn EditorKernelDoc, ops: &[Op]) -> KernelPos {
    let mut caret = KernelPos { line: 1, col: 1 };
    for op in ops {
        match op {
            Op::Type { text } => {
                let at = doc.offset_of(caret);
                doc.insert(at, text);
                caret.col += text.chars().count();
            }
            Op::Newline => {
                let at = doc.offset_of(caret);
                doc.insert(at, "\n");
                caret.line += 1;
                caret.col = 1;
            }
            Op::Backspace => {
                if caret.col > 1 {
                    // 同行回退：col>1 保证 at-1 与 at 同行，删单字符即可
                    let at = doc.offset_of(caret);
                    doc.remove(at.saturating_sub(1)..at);
                    caret.col -= 1;
                }
            }
            Op::Undo | Op::Redo => { /* K2 事务/撤销能力落地后接入 */ }
            Op::MoveTo { line, col } => {
                caret = KernelPos { line: *line, col: *col };
            }
        }
    }
    caret
}

/// 对拍：actual（Rust 侧）vs expect（golden 观测值）。返回差异描述列表（空 = 全绿）。
/// `tolerance` 列出的段落差异降级为 note（入返回值的第二段，不判失败）。
pub fn diff_expect(actual: &Expect, expect: &Expect, tolerance: &[String]) -> (Vec<String>, Vec<String>) {
    let mut diffs = Vec::new();
    let mut notes = Vec::new();
    let mut push = |section: &str, msg: String| {
        if tolerance.iter().any(|t| t == section) {
            notes.push(msg);
        } else {
            diffs.push(msg);
        }
    };
    if let (Some(a), Some(e)) = (&actual.text, &expect.text) {
        if a != e {
            push("text", format!("text: golden {:?} vs actual {:?}", e, a));
        }
    }
    if let (Some(a), Some(e)) = (&actual.selections, &expect.selections) {
        if a != e {
            push("selections", format!("selections: golden {e:?} vs actual {a:?}"));
        }
    }
    if let (Some(a), Some(e)) = (&actual.undo_depth, &expect.undo_depth) {
        if a != e {
            push("undo_depth", format!("undo_depth: golden {e} vs actual {a}"));
        }
    }
    if let (Some(a), Some(e)) = (&actual.tokens, &expect.tokens) {
        if a != e {
            push("tokens", format!("tokens: golden {e:?} vs actual {a:?}"));
        }
    }
    (diffs, notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(ops: &[Op]) -> NaiveDoc {
        let mut d = NaiveDoc::new("");
        d.run(ops);
        d
    }

    #[test]
    fn type_and_newline_basic() {
        let d = run(&[
            Op::Type { text: "hello".into() },
            Op::Newline,
            Op::Type { text: "世界".into() },
        ]);
        assert_eq!(d.capture().text.as_deref(), Some("hello\n世界"));
    }

    #[test]
    fn undo_restores_and_redo_replays() {
        let d = run(&[
            Op::Type { text: "ab".into() },
            Op::Type { text: "cd".into() },
            Op::Undo,
        ]);
        assert_eq!(d.capture().text.as_deref(), Some("ab"));
        let d2 = {
            let mut d = run(&[Op::Type { text: "ab".into() }, Op::Type { text: "cd".into() }]);
            d.apply(&Op::Undo);
            d.apply(&Op::Redo);
            d
        };
        assert_eq!(d2.capture().text.as_deref(), Some("abcd"));
    }

    #[test]
    fn backspace_deletes_char_before_caret_cjk() {
        let d = run(&[Op::Type { text: "你好a".into() }, Op::Backspace]);
        assert_eq!(d.capture().text.as_deref(), Some("你好"));
        let d = run(&[Op::Type { text: "你好".into() }, Op::Backspace]);
        assert_eq!(d.capture().text.as_deref(), Some("你"));
    }

    #[test]
    fn move_to_then_type_inserts_mid_text() {
        let d = run(&[
            Op::Type { text: "ac".into() },
            Op::MoveTo { line: 1, col: 2 },
            Op::Type { text: "b".into() },
        ]);
        assert_eq!(d.capture().text.as_deref(), Some("abc"));
    }

    #[test]
    fn diff_reports_only_mismatching_sections() {
        let a = Expect { text: Some("x".into()), ..Default::default() };
        let e = Expect { text: Some("y".into()), undo_depth: None, ..Default::default() };
        let (d, n) = diff_expect(&a, &e, &[]);
        assert_eq!(d.len(), 1);
        assert!(n.is_empty());
        assert!(d[0].starts_with("text:"));
        // 缺省段（None）跳过不比
        let both_none = Expect::default();
        assert_eq!(diff_expect(&both_none, &Expect::default(), &[]), (vec![], vec![]));
    }

    #[test]
    fn tolerance_downgrades_diff_to_note() {
        let a = Expect { text: Some("x".into()), undo_depth: Some(1), ..Default::default() };
        let e = Expect { text: Some("y".into()), undo_depth: Some(3), ..Default::default() };
        let (d, n) = diff_expect(&a, &e, &["undo_depth".to_string()]);
        assert_eq!(d.len(), 1); // text 仍判失败
        assert_eq!(n.len(), 1); // undo_depth 降级为 note
    }

    #[test]
    fn rope_kernel_matches_naive_on_k0_scenarios() {
        // K1 交叉验证：rope 内核与 NaiveDoc 在无 undo 场景下文本全等
        use crate::edit::RopeDoc;
        let typing_basic = [
            Op::Type { text: "hello".into() },
            Op::Newline,
            Op::Type { text: "世界".into() },
            Op::Backspace,
            Op::Type { text: "界".into() },
        ];
        let cursor_edit = [
            Op::Type { text: "ac".into() },
            Op::Newline,
            Op::Type { text: "第二行".into() },
            Op::MoveTo { line: 1, col: 2 },
            Op::Type { text: "b".into() },
            Op::MoveTo { line: 2, col: 4 },
            Op::Backspace,
        ];
        for (name, ops) in [("typing-basic", &typing_basic[..]), ("cursor-edit", &cursor_edit[..])] {
            let mut naive = NaiveDoc::new("");
            naive.run(ops);
            let mut rope = RopeDoc::new("");
            run_ops_on_kernel(&mut rope, ops);
            assert_eq!(rope.text(), naive.capture().text.unwrap(), "scenario {name}");
        }
    }
}

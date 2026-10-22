//! K3 diff 引擎（实现方案 §3 K3）：imara-diff 行级 diff + similar 字符细化。
//! 输出口径对齐 Monaco getLineChanges/getCharChanges（1-based 行列），
//! similar 做 oracle 交叉验证（不进产品路径，仅测试）。

use imara_diff::{Algorithm, Diff, InternedInput};

/// 行级变更（Monaco ILineChange 同构；1-based，inclusive）
#[derive(Debug, Clone, PartialEq)]
pub struct LineChange {
    pub orig_start: usize,
    pub orig_end: usize,
    pub mod_start: usize,
    pub mod_end: usize,
    /// 字符级细化（仅当 hunks 两侧均非空时填充）
    pub char_changes: Vec<CharChange>,
}

/// 字符级变更（Monaco ICharChange 同构；1-based 行列）
#[derive(Debug, Clone, PartialEq)]
pub struct CharChange {
    pub orig_start_line: usize,
    pub orig_start_col: usize,
    pub orig_end_line: usize,
    pub orig_end_col: usize,
    pub mod_start_line: usize,
    pub mod_start_col: usize,
    pub mod_end_line: usize,
    pub mod_end_col: usize,
}

/// 行级 diff：两文本 → 变更列表（Monaco getLineChanges 同构）
pub fn diff_lines(orig: &str, modified: &str) -> Vec<LineChange> {
    let input = InternedInput::new(orig, modified);
    let mut diff = Diff::compute(Algorithm::Histogram, &input);
    diff.postprocess_lines(&input);

    let orig_lines: Vec<&str> = orig.split('\n').collect();
    let mod_lines: Vec<&str> = modified.split('\n').collect();

    let mut changes = Vec::new();
    for hunk in diff.hunks() {
        let b = &hunk.before;
        let a = &hunk.after;
        // Hunk.before/after 是 0-based 半开区间（token = 行）
        // Monaco: 1-based, inclusive; 纯插入时 orig 区间为空（end = start - 1）
        let orig_start = b.start as usize + 1; // 1-based
        let orig_end = b.end as usize; // inclusive 1-based
        let mod_start = a.start as usize + 1;
        let mod_end = a.end as usize;

        let char_changes = if !b.is_empty() && !a.is_empty() {
            char_refine(
                &orig_lines[b.start as usize..b.end as usize],
                &mod_lines[a.start as usize..a.end as usize],
                b.start as usize + 1, // 1-based 行偏移
                a.start as usize + 1,
            )
        } else {
            Vec::new()
        };

        changes.push(LineChange {
            orig_start,
            orig_end,
            mod_start,
            mod_end,
            char_changes,
        });
    }
    changes
}

/// 字符级细化：对一对行段做字符 diff，产出 Monaco ICharChange 同构的变更。
/// `orig_line_offset` / `mod_line_offset` = 该段首行的 1-based 行号。
fn char_refine(
    orig_lines: &[&str],
    mod_lines: &[&str],
    orig_line_offset: usize,
    mod_line_offset: usize,
) -> Vec<CharChange> {
    let orig_text: String = orig_lines.join("\n");
    let mod_text: String = mod_lines.join("\n");

    // similar 字符级 diff
    let td = similar::TextDiff::from_chars(&orig_text, &mod_text);
    let mut changes = Vec::new();

    // 按行/列跟踪两侧位置（1-based，char 计数）
    let mut o_line = 0usize; // 0-based within segment
    let mut o_col = 0usize;
    let mut m_line = 0usize;
    let mut m_col = 0usize;

    let mut pending: Option<PendingChange> = None;

    for change in td.iter_all_changes() {
        let text = change.value();
        let tag = change.tag();

        // 逐字符推进位置
        for ch in text.chars() {
            let is_newline = ch == '\n';
            match tag {
                similar::ChangeTag::Equal => {
                    // 收 pending
                    if let Some(p) = pending.take() {
                        changes.push(p.finish(
                            orig_line_offset,
                            mod_line_offset,
                            o_line,
                            o_col,
                            m_line,
                            m_col,
                        ));
                    }
                    advance(&mut o_line, &mut o_col, is_newline);
                    advance(&mut m_line, &mut m_col, is_newline);
                }
                similar::ChangeTag::Delete => {
                    let p = pending.get_or_insert_with(|| PendingChange {
                        orig_start_line: o_line,
                        orig_start_col: o_col,
                        orig_end_line: o_line,
                        orig_end_col: o_col,
                        mod_start_line: m_line,
                        mod_start_col: m_col,
                        mod_end_line: m_line,
                        mod_end_col: m_col,
                    });
                    advance(&mut o_line, &mut o_col, is_newline);
                    p.orig_end_line = o_line;
                    p.orig_end_col = o_col;
                }
                similar::ChangeTag::Insert => {
                    let p = pending.get_or_insert_with(|| PendingChange {
                        orig_start_line: o_line,
                        orig_start_col: o_col,
                        orig_end_line: o_line,
                        orig_end_col: o_col,
                        mod_start_line: m_line,
                        mod_start_col: m_col,
                        mod_end_line: m_line,
                        mod_end_col: m_col,
                    });
                    advance(&mut m_line, &mut m_col, is_newline);
                    p.mod_end_line = m_line;
                    p.mod_end_col = m_col;
                }
            }
        }
    }

    // 收尾
    if let Some(p) = pending {
        changes.push(p.finish(
            orig_line_offset,
            mod_line_offset,
            o_line,
            o_col,
            m_line,
            m_col,
        ));
    }

    changes
}

struct PendingChange {
    orig_start_line: usize,
    orig_start_col: usize,
    orig_end_line: usize,
    orig_end_col: usize,
    mod_start_line: usize,
    mod_start_col: usize,
    mod_end_line: usize,
    mod_end_col: usize,
}

impl PendingChange {
    fn finish(
        self,
        o_off: usize,
        m_off: usize,
        _final_o_line: usize,
        _final_o_col: usize,
        _final_m_line: usize,
        _final_m_col: usize,
    ) -> CharChange {
        CharChange {
            orig_start_line: self.orig_start_line + o_off,
            orig_start_col: self.orig_start_col + 1, // 1-based col
            orig_end_line: self.orig_end_line + o_off,
            orig_end_col: self.orig_end_col + 1,
            mod_start_line: self.mod_start_line + m_off,
            mod_start_col: self.mod_start_col + 1,
            mod_end_line: self.mod_end_line + m_off,
            mod_end_col: self.mod_end_col + 1,
        }
    }
}

fn advance(line: &mut usize, col: &mut usize, is_newline: bool) {
    if is_newline {
        *line += 1;
        *col = 0;
    } else {
        *col += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── 行级 diff ──

    #[test]
    fn identical_texts_no_changes() {
        let changes = diff_lines("hello\nworld\n", "hello\nworld\n");
        assert!(changes.is_empty());
    }

    #[test]
    fn empty_to_nonempty() {
        let changes = diff_lines("", "hello\nworld\n");
        assert_eq!(changes.len(), 1);
        assert!(changes[0].char_changes.is_empty()); // 纯插入无字符细化
    }

    #[test]
    fn pure_insertion() {
        let orig = "line1\nline3\n";
        let mod_ = "line1\nline2\nline3\n";
        let changes = diff_lines(orig, mod_);
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].mod_start, 2);
        assert_eq!(changes[0].mod_end, 2);
        assert!(changes[0].char_changes.is_empty());
    }

    #[test]
    fn pure_deletion() {
        let orig = "line1\nline2\nline3\n";
        let mod_ = "line1\nline3\n";
        let changes = diff_lines(orig, mod_);
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].orig_start, 2);
        assert_eq!(changes[0].orig_end, 2);
        assert!(changes[0].char_changes.is_empty());
    }

    #[test]
    fn modified_lines_have_char_changes() {
        let orig = "fn main() {\n    println!(\"hello\");\n}\n";
        let mod_ = "fn main() {\n    println!(\"world\");\n}\n";
        let changes = diff_lines(orig, mod_);
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].orig_start, 2);
        assert_eq!(changes[0].orig_end, 2);
        assert_eq!(changes[0].mod_start, 2);
        assert_eq!(changes[0].mod_end, 2);
        // 有字符级细化
        assert!(!changes[0].char_changes.is_empty());
    }

    #[test]
    fn multi_hunk() {
        let orig = "a\nb\nc\nd\ne\nf\ng\n";
        let mod_ = "a\nX\nc\nd\nY\nf\ng\n";
        let changes = diff_lines(orig, mod_);
        assert_eq!(changes.len(), 2);
        // 第一处：第 2 行 b → X
        assert_eq!(changes[0].orig_start, 2);
        assert_eq!(changes[0].mod_start, 2);
        // 第二处：第 5 行 e → Y
        assert_eq!(changes[1].orig_start, 5);
        assert_eq!(changes[1].mod_start, 5);
    }

    #[test]
    fn insertion_at_end() {
        let orig = "a\nb\n";
        let mod_ = "a\nb\nc\n";
        let changes = diff_lines(orig, mod_);
        assert_eq!(changes.len(), 1);
        assert!(changes[0].char_changes.is_empty());
    }

    #[test]
    fn insertion_at_start() {
        let orig = "b\nc\n";
        let mod_ = "a\nb\nc\n";
        let changes = diff_lines(orig, mod_);
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].mod_start, 1);
        assert!(changes[0].char_changes.is_empty());
    }

    // ── 字符级细化 ──

    #[test]
    fn char_refine_single_char() {
        let orig = "hello\n";
        let mod_ = "helpo\n";
        let changes = diff_lines(orig, mod_);
        assert_eq!(changes.len(), 1);
        assert!(!changes[0].char_changes.is_empty());
        // 应定位到第 1 行的字符变更
        let cc = &changes[0].char_changes[0];
        assert_eq!(cc.orig_start_line, 1);
    }

    #[test]
    fn char_refine_multi_line_hunk() {
        let orig = "line one\nline two\n";
        let mod_ = "line ONE\nline TWO\n";
        let changes = diff_lines(orig, mod_);
        assert_eq!(changes.len(), 1);
        assert!(!changes[0].char_changes.is_empty());
        // 两处字符变更（one→ONE, two→TWO）
        let ccs = &changes[0].char_changes;
        assert!(ccs.len() >= 2);
        // 第一处在第 1 行，第二处在第 2 行
        assert_eq!(ccs[0].orig_start_line, 1);
        assert_eq!(ccs[1].orig_start_line, 2);
    }

    // ── similar oracle 交叉验证 ──

    #[test]
    fn oracle_line_count_agrees() {
        // similar 行级 diff 的 op 数量（非 Equal）与 imara-diff hunk 数量同量级
        let orig = "a\nb\nc\nd\ne\nf\ng\n";
        let mod_ = "a\nX\nc\nd\nY\nf\ng\n";
        let changes = diff_lines(orig, mod_);
        let td = similar::TextDiff::from_lines(orig, mod_);
        let similar_non_equal_ops = td
            .ops()
            .iter()
            .filter(|op| !matches!(op, similar::DiffOp::Equal { .. }))
            .count();
        assert_eq!(changes.len(), similar_non_equal_ops);
    }

    // ── 随机文档对差异率 = 0（K3 gate）──

    #[test]
    fn randomized_pairs_no_mismatch() {
        // 100 组随机文档对，验证 diff 基本不变量：应用变更后等于目标文本。
        // 不比 imara-diff(Histogram) vs similar(Myers) 的分组——不同算法天然产生
        // 不同分组，但应用结果必须一致。
        for seed in 0..100 {
            let (orig, mod_) = gen_pair(seed);
            let changes = diff_lines(&orig, &mod_);

            // 应用 diff：从原文件出发，逐 hunk 应用（跳过 orig 行、插入 mod 行）
            let orig_lines: Vec<&str> = orig.split('\n').collect();
            let mod_lines: Vec<&str> = mod_.split('\n').collect();
            let mut result: Vec<String> = Vec::new();
            let mut o_cursor = 1usize; // 1-based
            for ch in &changes {
                // 拷贝未变更行
                while o_cursor < ch.orig_start {
                    result.push(orig_lines[o_cursor - 1].to_string());
                    o_cursor += 1;
                }
                // 插入变更行
                for i in ch.mod_start..=ch.mod_end {
                    if i > 0 && i <= mod_lines.len() {
                        result.push(mod_lines[i - 1].to_string());
                    }
                }
                o_cursor = ch.orig_end + 1;
            }
            // 尾部未变更行
            while o_cursor <= orig_lines.len() && o_cursor > 0 {
                result.push(orig_lines[o_cursor - 1].to_string());
                o_cursor += 1;
            }

            let applied = result.join("\n");
            let applied_norm = if applied.ends_with('\n') {
                applied.clone()
            } else {
                format!("{applied}\n")
            };
            assert_eq!(
                applied_norm,
                mod_,
                "seed {seed}: diff application mismatch\norig: {orig:?}\nexpected: {mod_:?}\napplied: {applied_norm:?}"
            );
        }
    }

    /// 确定性伪随机文档对生成器
    fn gen_pair(seed: u64) -> (String, String) {
        let mut rng = seed;
        let mut rand = move || {
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
            (rng >> 33) as usize
        };

        let n_lines = 5 + rand() % 45; // 5-50 行
        let mut lines: Vec<String> = Vec::new();
        for _ in 0..n_lines {
            let n_words = 1 + rand() % 10;
            let mut line = String::new();
            for _ in 0..n_words {
                let wlen = 1 + rand() % 8;
                for _ in 0..wlen {
                    line.push((b'a' + (rand() % 26) as u8) as char);
                }
                line.push(' ');
            }
            lines.push(line);
        }
        let orig = lines.join("\n") + "\n";

        // 随机修改：30% 概率修改每行
        let mut mod_lines = lines;
        let mut rng2 = seed.wrapping_add(42);
        let mut rand2 = move || {
            rng2 = rng2.wrapping_mul(6364136223846793005).wrapping_add(1);
            (rng2 >> 33) as usize
        };
        for line in mod_lines.iter_mut() {
            if rand2() % 100 < 30 {
                let wlen = 1 + rand2() % 6;
                let mut nl = String::new();
                for _ in 0..wlen {
                    nl.push((b'a' + (rand2() % 26) as u8) as char);
                }
                *line = nl;
            }
        }
        // 随机插入 0-3 行
        let n_ins = rand2() % 4;
        for _ in 0..n_ins {
            let pos = rand2() % (mod_lines.len() + 1);
            mod_lines.insert(pos, "inserted line".to_string());
        }
        // 随机删除 0-2 行
        let n_del = rand2() % 3;
        for _ in 0..n_del {
            if !mod_lines.is_empty() {
                let pos = rand2() % mod_lines.len();
                mod_lines.remove(pos);
            }
        }

        (orig, mod_lines.join("\n") + "\n")
    }
}

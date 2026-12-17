//! K3 查找条件模型（实现方案 §3 K3）：宿主 find.rs 与前端 engine.ts 双实现的
//! Rust 收敛。语义与两者严格一致（镜像契约见宿主 find.rs 头注释），同时补前端
//! 独有的 `lineHits`/`firstHit`（宿主侧此前无等价物）——收敛后两端各删一份，
//! 本模块为唯一权威。
//!
//! 【镜像契约】行级匹配、零正则、条件按出现顺序左折叠（and → prev && cur；
//! or → prev || cur；not → prev && !cur）；含空文本条件恒为 false；
//! 大小写不敏感 = to_lowercase 归一；整词边界字符仅 [A-Za-z0-9_]。

use crate::doc::EditorKernelDoc;

/// 匹配规则（与宿主 find.rs / 前端 Rule 一一对应）
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rule {
    Contains,
    NotContains,
    StartsWith,
    EndsWith,
    WholeWord,
}

/// 条件间连接词（首条件恒为 None）
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Connector {
    And,
    Or,
    Not,
}

/// 单个查找条件
#[derive(Clone, Debug)]
pub struct Condition {
    pub connector: Option<Connector>,
    pub rule: Rule,
    pub text: String,
    pub case_sensitive: bool,
}

/// 行内命中区间（char 偏移，左闭右开）
#[derive(Debug, Clone, PartialEq)]
pub struct HitSpan {
    pub start: usize,
    pub len: usize,
}

/// 整词边界字符：仅 [A-Za-z0-9_] 视为词内字符
fn is_word_char(c: Option<char>) -> bool {
    matches!(c, Some('a'..='z' | 'A'..='Z' | '0'..='9' | '_'))
}

/// 整词命中（hay 中两侧均为行界或非词字符的首个出现处，char 偏移）
fn whole_word_hit(hay: &[char], needle: &[char], from: usize) -> Option<usize> {
    let n = needle.len();
    if n == 0 || hay.len() < n {
        return None;
    }
    let mut i = from;
    while i + n <= hay.len() {
        if hay[i..i + n] == needle[..] {
            let before = if i > 0 { Some(hay[i - 1]) } else { None };
            let after = if i + n < hay.len() { Some(hay[i + n]) } else { None };
            if !is_word_char(before) && !is_word_char(after) {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

/// 大小写归一（to_lowercase 逐字符，多输出保守原样——与宿主 find.rs 同语义）
fn norm(s: &str) -> Vec<char> {
    let mut out = Vec::with_capacity(s.len());
    for c in s.chars() {
        let mut it = c.to_lowercase();
        let first = it.next().unwrap();
        if it.next().is_none() {
            out.push(first);
        } else {
            out.push(c);
        }
    }
    out
}

/// 子串查找（char 数组上的朴素匹配，从零开始逐位置尝试）
fn find_sub(hay: &[char], needle: &[char], from: usize) -> Option<usize> {
    let n = needle.len();
    if n == 0 || hay.len() < n {
        return None;
    }
    let mut i = from;
    while i + n <= hay.len() {
        if hay[i..i + n] == needle[..] {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// 单条件谓词（hay/needle 已按大小写归一为 char 数组）
fn predicate(rule: Rule, hay: &[char], needle: &[char]) -> bool {
    match rule {
        Rule::Contains => find_sub(hay, needle, 0).is_some(),
        Rule::NotContains => find_sub(hay, needle, 0).is_none(),
        Rule::StartsWith => {
            needle.len() <= hay.len() && hay[..needle.len()] == needle[..]
        }
        Rule::EndsWith => {
            needle.len() <= hay.len() && hay[hay.len() - needle.len()..] == needle[..]
        }
        Rule::WholeWord => whole_word_hit(hay, needle, 0).is_some(),
    }
}

/// 单行是否命中条件链（按出现顺序左折叠；含空文本条件时恒为 false）
pub fn line_matches(conds: &[Condition], line: &str) -> bool {
    if conds.is_empty() {
        return false;
    }
    let mut result: Option<bool> = None;
    for c in conds {
        if c.text.is_empty() {
            return false;
        }
        let (hay, needle) = if c.case_sensitive {
            (
                line.chars().collect::<Vec<char>>(),
                c.text.chars().collect::<Vec<char>>(),
            )
        } else {
            (norm(line), norm(&c.text))
        };
        let cur = predicate(c.rule, &hay, &needle);
        result = Some(match result {
            None => cur,
            Some(prev) => match c.connector.unwrap_or(Connector::And) {
                Connector::And => prev && cur,
                Connector::Or => prev || cur,
                Connector::Not => prev && !cur,
            },
        });
    }
    result == Some(true)
}

/// 日志联合查找只编译一次；普通规则复用条件引擎，正则走有界线性引擎。
pub struct SearchPattern {
    regex: Option<regex::Regex>,
    conditions: Vec<Condition>,
}

impl SearchPattern {
    pub fn new(text: &str, case_sensitive: bool, whole_word: bool, regular_expression: bool) -> Result<Self, String> {
        if text.is_empty() || text.len() > 8192 { return Err("查找内容为空或超过 8192 字节".into()); }
        if regular_expression {
            let pattern = if whole_word { format!(r"\b(?:{text})\b") } else { text.to_owned() };
            let regex = regex::RegexBuilder::new(&pattern).case_insensitive(!case_sensitive)
                .size_limit(1024 * 1024).build().map_err(|e| format!("正则表达式无效：{e}"))?;
            Ok(Self { regex: Some(regex), conditions: Vec::new() })
        } else {
            Ok(Self { regex: None, conditions: vec![Condition {
                connector: None, rule: if whole_word { Rule::WholeWord } else { Rule::Contains },
                text: text.to_owned(), case_sensitive,
            }] })
        }
    }

    pub fn is_match(&self, text: &str) -> bool {
        self.regex.as_ref().map_or_else(|| line_matches(&self.conditions, text), |regex| regex.is_match(text))
    }
}

/// 全文行级匹配：返回命中的 1-based 行号（升序）；条件为空/含空文本 = 无匹配
pub fn match_lines(doc: &dyn EditorKernelDoc, conds: &[Condition]) -> Vec<usize> {
    if conds.is_empty() || conds.iter().any(|c| c.text.is_empty()) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for i in 1..=doc.line_count() {
        let line = doc.line_str(i);
        if line_matches(conds, &line) {
            out.push(i);
        }
    }
    out
}

/// 行内全部可见命中（词级高亮用）：逐条件枚举该行所有出现处（否定规则无可见
/// 命中），输出按 start 升序（同 start 保留最长——重叠时取更完整词形），
/// 去重叠（相邻重叠丢弃后者）。
pub fn line_hits(conds: &[Condition], line: &str) -> Vec<HitSpan> {
    let mut spans: Vec<HitSpan> = Vec::new();
    for c in conds {
        if c.text.is_empty() {
            continue;
        }
        let (hay, needle) = if c.case_sensitive {
            (
                line.chars().collect::<Vec<char>>(),
                c.text.chars().collect::<Vec<char>>(),
            )
        } else {
            (norm(line), norm(&c.text))
        };
        let n = needle.len();
        match c.rule {
            Rule::Contains => {
                let mut i = 0;
                while let Some(s) = find_sub(&hay, &needle, i) {
                    spans.push(HitSpan { start: s, len: n });
                    i = s + 1;
                }
            }
            Rule::NotContains => {}
            Rule::StartsWith => {
                if n <= hay.len() && hay[..n] == needle[..] {
                    spans.push(HitSpan { start: 0, len: n });
                }
            }
            Rule::EndsWith => {
                if n <= hay.len() && hay[hay.len() - n..] == needle[..] {
                    spans.push(HitSpan {
                        start: hay.len() - n,
                        len: n,
                    });
                }
            }
            Rule::WholeWord => {
                let mut i = 0;
                while let Some(s) = whole_word_hit(&hay, &needle, i) {
                    spans.push(HitSpan { start: s, len: n });
                    i = s + n;
                }
            }
        }
    }
    // 按 start 升序，同 start 保留最长
    spans.sort_by(|a, b| a.start.cmp(&b.start).then(b.len.cmp(&a.len)));
    // 去重叠：相邻重叠丢弃后者
    let mut out: Vec<HitSpan> = Vec::new();
    let mut last_end = 0usize;
    for s in spans {
        if s.start >= last_end || out.is_empty() {
            out.push(s.clone());
            last_end = s.start + s.len;
        }
    }
    out
}

/// 统计单个条件的可见命中，达到上限即停止。工作区搜索只使用单一条件，
/// 这里复用 line_hits 的字符与重叠语义，但不为整行构造、排序全部命中区间。
pub fn line_hit_count_up_to(condition: &Condition, line: &str, limit: usize) -> usize {
    if limit == 0 || condition.text.is_empty() {
        return 0;
    }
    let (hay, needle) = if condition.case_sensitive {
        (line.chars().collect::<Vec<char>>(), condition.text.chars().collect::<Vec<char>>())
    } else {
        (norm(line), norm(&condition.text))
    };
    let n = needle.len();
    if n == 0 { return 0; }
    match condition.rule {
        Rule::NotContains => 0,
        Rule::StartsWith => usize::from(n <= hay.len() && hay[..n] == needle[..]),
        Rule::EndsWith => usize::from(n <= hay.len() && hay[hay.len() - n..] == needle[..]),
        Rule::Contains | Rule::WholeWord => {
            let mut count = 0;
            let mut from = 0;
            loop {
                let found = match condition.rule {
                    Rule::Contains => find_sub(&hay, &needle, from),
                    Rule::WholeWord => whole_word_hit(&hay, &needle, from),
                    _ => unreachable!(),
                };
                let Some(start) = found else { break };
                count += 1;
                if count == limit { return count; }
                from = start + n;
            }
            count
        }
    }
}

/// 行内首个可见命中（用于跳转后的光标定位/选中）：
/// 取各条件文本在该行的最早出现处；仅靠否定规则成立的行无可见命中，返回 None
pub fn first_hit(conds: &[Condition], line: &str) -> Option<HitSpan> {
    let mut best: Option<HitSpan> = None;
    for c in conds {
        if c.text.is_empty() {
            continue;
        }
        let (hay, needle) = if c.case_sensitive {
            (
                line.chars().collect::<Vec<char>>(),
                c.text.chars().collect::<Vec<char>>(),
            )
        } else {
            (norm(line), norm(&c.text))
        };
        let n = needle.len();
        let start = match c.rule {
            Rule::Contains => find_sub(&hay, &needle, 0),
            Rule::NotContains => None,
            Rule::StartsWith => {
                if n <= hay.len() && hay[..n] == needle[..] {
                    Some(0)
                } else {
                    None
                }
            }
            Rule::EndsWith => {
                if n <= hay.len() && hay[hay.len() - n..] == needle[..] {
                    Some(hay.len() - n)
                } else {
                    None
                }
            }
            Rule::WholeWord => whole_word_hit(&hay, &needle, 0),
        };
        if let Some(s) = start {
            let span = HitSpan { start: s, len: n };
            if best.is_none() || s < best.as_ref().unwrap().start {
                best = Some(span);
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::RopeDoc;

    fn cond(connector: Option<Connector>, rule: Rule, text: &str, cs: bool) -> Condition {
        Condition {
            connector,
            rule,
            text: text.to_string(),
            case_sensitive: cs,
        }
    }

    // ── line_matches 核心语义（镜像宿主 find.rs / 前端 engine.ts）──

    #[test]
    fn single_rules() {
        let line = "ERROR 2026-08-30 connection refused";
        assert!(line_matches(&[cond(None, Rule::Contains, "connection", false)], line));
        assert!(!line_matches(&[cond(None, Rule::Contains, "timeout", false)], line));
        assert!(line_matches(&[cond(None, Rule::NotContains, "timeout", false)], line));
        assert!(line_matches(&[cond(None, Rule::StartsWith, "ERROR", false)], line));
        assert!(line_matches(&[cond(None, Rule::EndsWith, "refused", false)], line));
        assert!(line_matches(&[cond(None, Rule::WholeWord, "ERROR", false)], line));
    }

    #[test]
    fn case_insensitive() {
        let line = "Error Connection Failed";
        assert!(line_matches(&[cond(None, Rule::Contains, "error", false)], line));
        assert!(!line_matches(&[cond(None, Rule::Contains, "error", true)], line));
    }

    #[test]
    fn case_insensitive_cjk() {
        let line = "连接错误超时";
        assert!(line_matches(&[cond(None, Rule::Contains, "超时", false)], line));
        // CJK 无大小写概念，大小写敏感也命中（含中文的条件 caseSensitive 无实际区别）
        assert!(line_matches(&[cond(None, Rule::Contains, "超时", true)], line));
    }

    #[test]
    fn whole_word_boundary() {
        // "cat" 在 "concatenate" 中不是整词
        assert!(!line_matches(&[cond(None, Rule::WholeWord, "cat", false)], "concatenate"));
        // "cat" 在 "the cat sat" 中是整词
        assert!(line_matches(&[cond(None, Rule::WholeWord, "cat", false)], "the cat sat"));
        // CJK 天然构成边界
        assert!(line_matches(&[cond(None, Rule::WholeWord, "cat", false)], "中文cat中文"));
    }

    #[test]
    fn connector_folding() {
        let line = "ERROR at 10:30 connection refused";
        // and: 包含 ERROR 且包含 refused
        assert!(line_matches(
            &[
                cond(None, Rule::Contains, "ERROR", false),
                cond(Some(Connector::And), Rule::Contains, "refused", false),
            ],
            line
        ));
        // or: 包含 ERROR 或包含 timeout
        assert!(line_matches(
            &[
                cond(None, Rule::Contains, "ERROR", false),
                cond(Some(Connector::Or), Rule::Contains, "timeout", false),
            ],
            line
        ));
        // not: 包含 ERROR 排除包含 warning
        assert!(line_matches(
            &[
                cond(None, Rule::Contains, "ERROR", false),
                cond(Some(Connector::Not), Rule::Contains, "warning", false),
            ],
            line
        ));
        // not 排除失败
        assert!(!line_matches(
            &[
                cond(None, Rule::Contains, "ERROR", false),
                cond(Some(Connector::Not), Rule::Contains, "refused", false),
            ],
            line
        ));
    }

    #[test]
    fn empty_condition_always_false() {
        assert!(!line_matches(&[cond(None, Rule::Contains, "", false)], "anything"));
        assert!(!line_matches(
            &[
                cond(None, Rule::Contains, "ERROR", false),
                cond(Some(Connector::And), Rule::Contains, "", false),
            ],
            "ERROR"
        ));
    }

    #[test]
    fn no_connector_first_condition() {
        // 首条件无连接词直接取谓词
        assert!(line_matches(
            &[cond(Some(Connector::Or), Rule::Contains, "x", false)],
            "x"
        ));
    }

    // ── match_lines（全文行级匹配）──

    #[test]
    fn match_lines_basic() {
        let doc = RopeDoc::new("line one\nline two\nline three\nerror line four\n");
        let hits = match_lines(&doc, &[cond(None, Rule::Contains, "error", false)]);
        assert_eq!(hits, vec![4]);
    }

    #[test]
    fn match_lines_multi_condition() {
        let doc = RopeDoc::new("error at 10:00 timeout\nerror at 10:01 ok\nerror at 10:02 timeout\n");
        let hits = match_lines(
            &doc,
            &[
                cond(None, Rule::Contains, "error", false),
                cond(Some(Connector::And), Rule::Contains, "timeout", false),
            ],
        );
        assert_eq!(hits, vec![1, 3]);
    }

    #[test]
    fn match_lines_empty_conditions() {
        let doc = RopeDoc::new("hello\n");
        assert!(match_lines(&doc, &[]).is_empty());
    }

    // ── line_hits（行内全部可见命中）──

    #[test]
    fn bounded_line_hit_count_matches_visible_spans_and_stops_at_limit() {
        for rule in [Rule::Contains, Rule::WholeWord, Rule::StartsWith, Rule::EndsWith, Rule::NotContains] {
            let condition = cond(None, rule, "a", false);
            let line = "a aaaaa a";
            let expected = line_hits(std::slice::from_ref(&condition), line).len();
            for limit in 0..=expected + 1 {
                assert_eq!(line_hit_count_up_to(&condition, line, limit), expected.min(limit), "{rule:?}, limit={limit}");
            }
        }
        let frequent = cond(None, Rule::Contains, "a", true);
        assert_eq!(line_hit_count_up_to(&frequent, &"a".repeat(100_000), 7), 7);
    }

    #[test]
    fn line_hits_contains_multiple() {
        let hits = line_hits(&[cond(None, Rule::Contains, "ab", false)], "abababab");
        assert_eq!(hits.len(), 4);
        assert_eq!(hits[0].start, 0);
        assert_eq!(hits[1].start, 2);
        assert_eq!(hits[2].start, 4);
        assert_eq!(hits[3].start, 6);
    }

    #[test]
    fn line_hits_overlap_dedup() {
        // 两个条件命中同一区域，重叠去重
        let hits = line_hits(
            &[
                cond(None, Rule::Contains, "hello", false),
                cond(None, Rule::Contains, "hello world", false),
            ],
            "hello world",
        );
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].start, 0);
        assert_eq!(hits[0].len, 11); // 长词吞短词
    }

    #[test]
    fn line_hits_whole_word_multiple() {
        let hits = line_hits(
            &[cond(None, Rule::WholeWord, "cat", false)],
            "the cat and cat sat",
        );
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].start, 4);
        assert_eq!(hits[1].start, 12);
    }

    #[test]
    fn line_hits_not_contains_no_visible() {
        let hits = line_hits(
            &[cond(None, Rule::NotContains, "x", false)],
            "hello world",
        );
        assert!(hits.is_empty());
    }

    #[test]
    fn line_hits_starts_with_ends_with() {
        let hits = line_hits(
            &[cond(None, Rule::StartsWith, "hello", false)],
            "hello world",
        );
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].start, 0);

        let hits = line_hits(
            &[cond(None, Rule::EndsWith, "world", false)],
            "hello world",
        );
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].start, 6);
    }

    #[test]
    fn line_hits_case_insensitive() {
        let hits = line_hits(
            &[cond(None, Rule::Contains, "error", false)],
            "ERROR at 10:30 Error again",
        );
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].start, 0);
        assert_eq!(hits[1].start, 15);
    }

    // ── first_hit（行内首个可见命中）──

    #[test]
    fn first_hit_basic() {
        let hit = first_hit(&[cond(None, Rule::Contains, "cat", false)], "the cat sat");
        assert_eq!(hit, Some(HitSpan { start: 4, len: 3 }));
    }

    #[test]
    fn first_hit_earliest_across_conditions() {
        // 两个条件命中不同位置，取最早的
        let hit = first_hit(
            &[
                cond(None, Rule::Contains, "world", false),
                cond(None, Rule::Contains, "hello", false),
            ],
            "hello world",
        );
        assert_eq!(hit, Some(HitSpan { start: 0, len: 5 }));
    }

    #[test]
    fn first_hit_no_visible_returns_none() {
        assert!(first_hit(&[cond(None, Rule::NotContains, "x", false)], "hello").is_none());
    }

    // ── CJK 专项 ──

    #[test]
    fn cjk_contains() {
        assert!(line_matches(
            &[cond(None, Rule::Contains, "连接", false)],
            "ERROR 连接超时"
        ));
        assert!(line_matches(
            &[cond(None, Rule::Contains, "超时", false)],
            "ERROR 连接超时"
        ));
    }

    #[test]
    fn cjk_line_hits() {
        let hits = line_hits(
            &[cond(None, Rule::Contains, "错误", false)],
            "发现错误，另一个错误在后面",
        );
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].start, 2);
    }
}

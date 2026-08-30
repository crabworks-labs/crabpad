//! 多条件查找谓词（P3 Task 6）：ui/src/find/engine.ts 的 Rust 移植，
//! 供大文件流式查找（host::search_file）复用与前端完全一致的匹配语义。
//! 【镜像契约】语义必须与前端严格一致：行级匹配、零正则、条件按出现顺序左折叠
//! （and → prev && cur；or → prev || cur；not → prev && !cur，首条件无连接词直接取谓词）；
//! 含空文本条件恒为 false；大小写不敏感 = to_lowercase 归一；
//! 整词边界字符仅 [A-Za-z0-9_]（CJK 等其余字符天然构成边界）。

/// 匹配规则（与前端 Rule 枚举一一对应）
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Rule {
    Contains,
    NotContains,
    StartsWith,
    EndsWith,
    WholeWord,
}

impl Rule {
    /// 桥协议字符串 → 枚举（bridge.rs 解析用；未知名 → None）
    pub fn from_protocol(s: &str) -> Option<Rule> {
        Some(match s {
            "contains" => Rule::Contains,
            "notContains" => Rule::NotContains,
            "startsWith" => Rule::StartsWith,
            "endsWith" => Rule::EndsWith,
            "wholeWord" => Rule::WholeWord,
            _ => return None,
        })
    }
}

/// 条件间连接词（首条件恒为 None）
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Connector {
    And,
    Or,
    Not,
}

impl Connector {
    pub fn from_protocol(s: &str) -> Option<Connector> {
        Some(match s {
            "and" => Connector::And,
            "or" => Connector::Or,
            "not" => Connector::Not,
            _ => return None,
        })
    }
}

/// 单个查找条件（与前端 FindCondition 同形，去掉运行时 id）
#[derive(Clone, Debug)]
pub(crate) struct Condition {
    pub connector: Option<Connector>,
    pub rule: Rule,
    pub text: String,
    pub case_sensitive: bool,
}

/// 整词边界字符：仅 [A-Za-z0-9_] 视为词内字符
fn is_word_char(c: Option<char>) -> bool {
    matches!(c, Some('a'..='z' | 'A'..='Z' | '0'..='9' | '_'))
}

/// 整词命中（hay 中两侧均为行界或非词字符的首个出现处）
fn whole_word_hit(hay: &str, needle: &str) -> bool {
    let mut from = 0usize;
    while let Some(rel) = hay[from..].find(needle) {
        let i = from + rel;
        let end = i + needle.len();
        let before = hay[..i].chars().next_back();
        let after = if end < hay.len() { hay[end..].chars().next() } else { None };
        if !is_word_char(before) && !is_word_char(after) {
            return true;
        }
        from = end;
    }
    false
}

/// 单条件谓词（hay/needle 已按大小写敏感性归一）
fn predicate(rule: Rule, hay: &str, needle: &str) -> bool {
    match rule {
        Rule::Contains => hay.contains(needle),
        Rule::NotContains => !hay.contains(needle),
        Rule::StartsWith => hay.starts_with(needle),
        Rule::EndsWith => hay.ends_with(needle),
        Rule::WholeWord => whole_word_hit(hay, needle),
    }
}

/// 单行是否命中条件链（按出现顺序左折叠；含空文本条件时恒为 false）
pub(crate) fn line_matches(conds: &[Condition], line: &str) -> bool {
    if conds.is_empty() {
        return false;
    }
    let mut result: Option<bool> = None;
    for c in conds {
        if c.text.is_empty() {
            return false;
        }
        let cur = if c.case_sensitive {
            predicate(c.rule, line, &c.text)
        } else {
            // 与 JS toLowerCase 对应（CJK/ASCII 一致；个别 Unicode 特例差异可接受）
            let hay = line.to_lowercase();
            let needle = c.text.to_lowercase();
            predicate(c.rule, &hay, &needle)
        };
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

#[cfg(test)]
mod tests {
    use super::*;

    fn cond(connector: Option<Connector>, rule: Rule, text: &str, cs: bool) -> Condition {
        Condition {
            connector,
            rule,
            text: text.to_string(),
            case_sensitive: cs,
        }
    }

    /// 五种单规则语义（与前端 engine.ts 行为镜像）
    #[test]
    fn single_rules_mirror_frontend() {
        let line = "ERROR 2026-08-30 connection refused";
        assert!(line_matches(&[cond(None, Rule::Contains, "connection", false)], line));
        assert!(!line_matches(&[cond(None, Rule::Contains, "warning", false)], line));
        assert!(line_matches(&[cond(None, Rule::NotContains, "warning", false)], line));
        assert!(line_matches(&[cond(None, Rule::StartsWith, "error", false)], line));
        assert!(!line_matches(&[cond(None, Rule::StartsWith, "2026", false)], line));
        assert!(line_matches(&[cond(None, Rule::EndsWith, "refused", false)], line));
        assert!(!line_matches(&[cond(None, Rule::EndsWith, "ERROR", false)], line));
        // 大小写敏感：ERROR ≠ error
        assert!(line_matches(&[cond(None, Rule::Contains, "ERROR", true)], line));
        assert!(!line_matches(&[cond(None, Rule::Contains, "error", true)], line));
        // 中文条件
        assert!(line_matches(&[cond(None, Rule::Contains, "连接失败", false)], "连接失败: timeout"));
        assert!(!line_matches(&[cond(None, Rule::Contains, "连接失败", false)], "正常"));
    }

    /// 整词边界：仅 [A-Za-z0-9_] 为词内字符，CJK 天然构成边界
    #[test]
    fn whole_word_boundaries() {
        let c = |t: &str| cond(None, Rule::WholeWord, t, false);
        assert!(line_matches(&[c("foo")], "foo bar"));
        assert!(line_matches(&[c("foo")], "bar foo"));
        assert!(line_matches(&[c("foo")], "food? foo!")); // foo 后跟标点
        assert!(!line_matches(&[c("foo")], "foobar")); // 右侧词字符
        assert!(!line_matches(&[c("foo")], "xfoo")); // 左侧词字符
        assert!(!line_matches(&[c("foo")], "_foo")); // 下划线属词内字符
        assert!(line_matches(&[c("foo")], "食物foo")); // CJK 是天然边界
        assert!(line_matches(&[c("foo")], "foo")); // 整行即该词
        assert!(!line_matches(&[c("foo")], "bar"));
    }

    /// 连接词左折叠（and/or/not）+ 首条件连接词忽略 + 空文本恒 false + 空条件恒 false
    #[test]
    fn connector_folding_and_guards() {
        let line = "ERROR 2026-08-30 connection refused";
        // 并且
        assert!(line_matches(
            &[
                cond(None, Rule::Contains, "error", false),
                cond(Some(Connector::And), Rule::Contains, "refused", false),
            ],
            line,
        ));
        // 或者（一真一假 → true）
        assert!(line_matches(
            &[
                cond(None, Rule::Contains, "error", false),
                cond(Some(Connector::Or), Rule::Contains, "warning", false),
            ],
            line,
        ));
        // 排除 = 并且不是
        assert!(line_matches(
            &[
                cond(None, Rule::Contains, "error", false),
                cond(Some(Connector::Not), Rule::Contains, "warning", false),
            ],
            line,
        ));
        assert!(!line_matches(
            &[
                cond(None, Rule::Contains, "error", false),
                cond(Some(Connector::Not), Rule::Contains, "refused", false),
            ],
            line,
        ));
        // 左折叠优先级：a or b and c → (a or b) and c（出现顺序，非运算符优先级）
        assert!(!line_matches(
            &[
                cond(None, Rule::Contains, "warning", false),
                cond(Some(Connector::Or), Rule::Contains, "error", false),
                cond(Some(Connector::And), Rule::Contains, "warning", false),
            ],
            line,
        ));
        // 空文本 / 空条件恒 false
        assert!(!line_matches(&[cond(None, Rule::Contains, "", false)], line));
        assert!(!line_matches(&[], line));
    }
}

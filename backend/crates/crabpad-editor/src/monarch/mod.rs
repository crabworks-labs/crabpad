//! K4 Monarch-Rust（实现方案 §3 K4）：Monarch 求值器 Rust 移植。
//! 插件 monarch JSON 由本求值器装载；token 流比对用 K0 已冻结的 golden corpus。
//!
//! 模块划分：
//! - `lang.rs`   — 类型定义（serde 反序列化）
//! - `compile.rs` — @引用替换 + include 展开 + regex/action 编译
//! - `lexer.rs`   — 逐行 tokenize，状态栈推进

pub mod compile;
pub mod lang;
pub mod lexer;

pub use compile::compile;
pub use lexer::{MonarchLexer, TokenSpan};

#[cfg(test)]
mod tests {
    use super::*;

    /// 简单语言：识别数字和关键字
    const SIMPLE_LANG: &str = r#"{
        "conf": {},
        "language": {
            "defaultToken": "",
            "tokenPostfix": ".test",
            "ignoreCase": false,
            "keywords": ["let", "const", "fn"],
            "tokenizer": {
                "root": [
                    ["\\s+", "whitespace"],
                    ["[a-zA-Z_]\\w*", {"cases": {"@keywords": "keyword", "@default": "identifier"}}],
                    ["\\d+", "number"],
                    [".", "delimiter"]
                ]
            }
        }
    }"#;

    #[test]
    fn simple_tokenize() {
        let compiled = compile(SIMPLE_LANG).expect("compile");
        let mut lexer = MonarchLexer::new(compiled);
        let spans = lexer.tokenize_line("let x = 42");
        assert!(!spans.is_empty());
        // "let" 应为 keyword
        let kw = spans.iter().find(|s| s.token_type == "keyword.test");
        assert!(kw.is_some(), "expected keyword token, got: {spans:?}");
        // "42" 应为 number
        let num = spans.iter().find(|s| s.token_type == "number.test");
        assert!(num.is_some(), "expected number token, got: {spans:?}");
    }

    #[test]
    fn state_push_pop() {
        let lang = r#"{
            "conf": {},
            "language": {
                "defaultToken": "",
                "tokenPostfix": ".test",
                "tokenizer": {
                    "root": [
                        ["\"", {"token": "string.quote", "next": "@string"}],
                        ["\\w+", "identifier"]
                    ],
                    "string": [
                        ["[^\"]+", "string"],
                        ["\"", {"token": "string.quote", "next": "@pop"}]
                    ]
                }
            }
        }"#;
        let compiled = compile(lang).expect("compile");
        let mut lexer = MonarchLexer::new(compiled);
        let spans = lexer.tokenize_line(r#"say "hello" end"#);
        let strings: Vec<_> = spans
            .iter()
            .filter(|s| s.token_type.contains("string"))
            .collect();
        assert!(strings.len() >= 2, "expected string tokens, got: {spans:?}");
        // 状态栈应回到 root（@pop 生效）
        assert_eq!(lexer.state_stack(), &["root".to_string()]);
    }

    #[test]
    fn cases_keyword_dispatch() {
        let lang = r#"{
            "conf": {},
            "language": {
                "defaultToken": "",
                "tokenPostfix": ".sql",
                "ignoreCase": true,
                "keywords": ["SELECT", "FROM", "WHERE"],
                "tokenizer": {
                    "root": [
                        ["\\s+", "whitespace"],
                        ["[a-zA-Z_]\\w*", {"cases": {"@keywords": "keyword", "@default": "identifier"}}],
                        [".", "delimiter"]
                    ]
                }
            }
        }"#;
        let compiled = compile(lang).expect("compile");
        let mut lexer = MonarchLexer::new(compiled);
        // ignoreCase=true: "select" 也命中 keywords
        let spans = lexer.tokenize_line("select name from users");
        let kws: Vec<_> = spans
            .iter()
            .filter(|s| s.token_type == "keyword.sql")
            .collect();
        assert_eq!(kws.len(), 2, "expected 2 keywords (select, from), got: {spans:?}");
        // "name" 应为 identifier
        let ident = spans.iter().find(|s| s.token_type == "identifier.sql");
        assert!(ident.is_some(), "expected identifier, got: {spans:?}");
    }

    #[test]
    fn include_expansion() {
        let lang = r#"{
            "conf": {},
            "language": {
                "defaultToken": "",
                "tokenPostfix": ".test",
                "tokenizer": {
                    "root": [
                        {"include": "@whitespace"},
                        ["\\w+", "identifier"]
                    ],
                    "whitespace": [
                        ["\\s+", "whitespace"]
                    ]
                }
            }
        }"#;
        let compiled = compile(lang).expect("compile");
        let mut lexer = MonarchLexer::new(compiled);
        let spans = lexer.tokenize_line("hello world");
        let idents: Vec<_> = spans
            .iter()
            .filter(|s| s.token_type == "identifier.test")
            .collect();
        assert_eq!(idents.len(), 2);
    }

    #[test]
    fn at_reference_in_regex() {
        let lang = r#"{
            "conf": {},
            "language": {
                "defaultToken": "",
                "tokenPostfix": ".test",
                "escapes": "\\\\(?:[abfnrtv\\\\\"']|x[0-9A-Fa-f]{1,4})",
                "tokenizer": {
                    "root": [
                        ["\"(?:[^\"\\\\]|@escapes)*\"", "string"],
                        ["\\w+", "identifier"]
                    ]
                }
            }
        }"#;
        let compiled = compile(lang).expect("compile");
        let mut lexer = MonarchLexer::new(compiled);
        let spans = lexer.tokenize_line(r#"say "hello\nworld" end"#);
        let string_spans: Vec<_> = spans
            .iter()
            .filter(|s| s.token_type == "string.test")
            .collect();
        assert_eq!(string_spans.len(), 1, "expected 1 string token, got: {spans:?}");
    }

    #[test]
    fn go_back_action() {
        // goBack 在 XML 等场景用于回退匹配
        let lang = r#"{
            "conf": {},
            "language": {
                "defaultToken": "",
                "tokenPostfix": ".test",
                "tokenizer": {
                    "root": [
                        ["(<)(\\w+)", {"token": "tag", "goBack": 3}],
                        ["\\w+", "identifier"]
                    ]
                }
            }
        }"#;
        let compiled = compile(lang).expect("compile");
        let mut lexer = MonarchLexer::new(compiled);
        let spans = lexer.tokenize_line("<div hello");
        // goBack=3 → 从 match_end 回退 3 → "div" 重新以 identifier 匹配
        assert!(!spans.is_empty());
    }

    #[test]
    fn cjk_identifier() {
        let lang = r#"{
            "conf": {},
            "language": {
                "defaultToken": "",
                "tokenPostfix": ".test",
                "tokenizer": {
                    "root": [
                        ["[a-zA-Z_\\u4e00-\\u9fff]\\w*", "identifier"],
                        ["\\s+", "whitespace"]
                    ]
                }
            }
        }"#;
        let compiled = compile(lang).expect("compile");
        let mut lexer = MonarchLexer::new(compiled);
        let spans = lexer.tokenize_line("变量 = 值");
        let idents: Vec<_> = spans
            .iter()
            .filter(|s| s.token_type == "identifier.test")
            .collect();
        assert!(idents.len() >= 2, "CJK identifiers should tokenize, got: {spans:?}");
    }

    /// 双引擎分派回归：无 lookaround 走线性引擎，有 lookaround 退回 fancy-regex；
    /// `^` 头部规则仅行首匹配（Monarch matchOnlyAtLineStart 语义）。
    #[test]
    fn dual_engine_and_line_start_anchor() {
        use crate::monarch::lang::RuleMatcher;
        let lang = r#"{
            "conf": {},
            "language": {
                "defaultToken": "",
                "tokenPostfix": ".t",
                "tokenizer": {
                    "root": [
                        ["^\\s*#\\s*\\w+", "preproc"],
                        ["[a-z]+(?=\\()", "function"],
                        ["[a-z]+", "identifier"],
                        ["\\s+", "whitespace"]
                    ]
                }
            }
        }"#;
        let compiled = compile(lang).expect("compile");
        // 引擎分派：规则 0/2 线性，规则 1 lookahead 走 fancy
        let rules = &compiled.states["root"].rules;
        assert!(
            matches!(rules[0].matcher, RuleMatcher::Lin(_)),
            "^\\s*# 无 lookaround → 线性"
        );
        assert!(rules[0].match_only_at_line_start, "头部 ^ 应置 matchOnlyAtLineStart");
        assert!(
            matches!(rules[1].matcher, RuleMatcher::Fancy(_)),
            "lookahead 规则 → fancy-regex"
        );

        let mut lexer = MonarchLexer::new(compiled);
        // 行首 "# include" → preproc；行中 "a # b" 的 # 不匹配 preproc（^ 仅行首）
        let spans = lexer.tokenize_line("# include");
        assert!(
            spans.iter().any(|s| s.token_type.starts_with("preproc")),
            "行首 # 应匹配 preproc：{spans:?}"
        );
        // 行中 # 不该被 preproc 吞（^ 仅 pos==0）
        let mut lexer2 = MonarchLexer::new(compile(lang).expect("compile"));
        let spans2 = lexer2.tokenize_line("abc # def");
        assert!(
            !spans2.iter().any(|s| s.token_type.starts_with("preproc")),
            "行中 # 不应匹配 preproc（^ 仅行首）：{spans2:?}"
        );
    }
}

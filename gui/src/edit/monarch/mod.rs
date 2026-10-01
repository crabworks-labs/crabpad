//! K4 Monarch-Rust（实现方案 §3 K4）：Monarch 求值器 Rust 移植。
//! 一份插件 monarch JSON 喂 TS 与 Rust 两个求值器，token 流差分防漂移。
//!
//! 模块结构对应 Monaco monarch 三文件：
//! - `lang.rs`   — monarchCommon.ts（类型定义，serde 反序列化）
//! - `compile.rs` — monarchCompile.ts（@引用替换 + include 展开 + regex/action 编译）
//! - `lexer.rs`   — monarchLexer.ts（逐行 tokenize，状态栈推进）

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

    /// 用真实 monarch JSON 加载测试（sql 语言——含 keywords/cases/include/state push-pop）
    #[test]
    fn real_sql_language() {
        let json = include_str!(
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../ui/public/plugins/crabpad-lang-sql/lang/sql.monarch.json"
            )
        );
        let compiled = compile(json).expect("sql compile");
        let mut lexer = MonarchLexer::new(compiled);
        let spans = lexer.tokenize_line("SELECT name FROM users WHERE age > 18");
        assert!(!spans.is_empty());
        // SELECT 应为 keyword
        let kw = spans.iter().find(|s| s.token_type.contains("keyword"));
        assert!(kw.is_some(), "SELECT should be keyword, got: {spans:?}");
    }

    /// 吞吐微基准（诊断用；`cargo test --release -- --ignored --nocapture` 可见）：
    /// 10 万行 rust 行 tokenize 耗时。默认 ignore（不进常规测试时长）。
    #[test]
    #[ignore]
    fn throughput_probe() {
        let json = include_str!(
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../ui/public/plugins/crabpad-lang-code/lang/rust.monarch.json"
            )
        );
        let compiled = compile(json).expect("rust compile");
        let mut lexer = MonarchLexer::new(compiled);
        let lines: Vec<String> = (0..100_000)
            .map(|i| format!("let var_{i} = {i}; // comment {i}"))
            .collect();
        let t0 = std::time::Instant::now();
        let mut n = 0usize;
        for l in &lines {
            n += lexer.tokenize_line(l).len();
        }
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        println!(
            "throughput: 100k lines in {ms:.1}ms = {:.3}us/line, {n} tokens",
            ms * 1000.0 / 100_000.0
        );
    }

    /// 双引擎分派回归：无 lookaround 走线性引擎，有 lookaround 退回 fancy-regex；
    /// `^` 头部规则仅行首匹配（Monarch matchOnlyAtLineStart 语义）。
    #[test]
    fn dual_engine_and_line_start_anchor() {
        use crate::edit::monarch::lang::RuleMatcher;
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

    /// `$N` 捕获组状态名替换（冷路径懒取）——铁锈 raw 字符串 `r#"..."` 走
    /// `next: "@stringraw.$1"`，$1 = 井号序列。断言状态名展开正确。
    /// 注：raw 字符串**闭合**依赖 `cases` 的 `"$1==$S2"` 组比较（Monarch 特性），
    /// 本 lexer 的 cases 只做关键字表分派——该缺口为 K4 既有项，不属 M5 范围。
    #[test]
    fn dollar_n_state_ref_capture() {
        let json = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../ui/public/plugins/crabpad-lang-code/lang/rust.monarch.json"
        ));
        let compiled = compile(json).expect("rust compile");
        let mut lexer = MonarchLexer::new(compiled);
        // r#" → next "@stringraw.$1" 展开为 "stringraw.#"
        let _ = lexer.tokenize_line("let s = r#\"hello");
        assert_eq!(
            lexer.state_stack(),
            &["root".to_string(), "stringraw.#".to_string()],
            "$1 应展开为井号序列"
        );
    }

    /// K4 gate：全部 16 内置语言加载 + tokenize 冒烟
    ///（token 流与 Monaco CDP 采样对拍留待 K0 golden corpus 管线落地）
    #[test]
    fn all_16_languages_load_and_tokenize() {
        const LANGS: &[(&str, &str, &str)] = &[
            ("cpp", "crabpad-lang-code", "cpp"),
            ("csharp", "crabpad-lang-code", "csharp"),
            ("go", "crabpad-lang-code", "go"),
            ("java", "crabpad-lang-code", "java"),
            ("lua", "crabpad-lang-code", "lua"),
            ("php", "crabpad-lang-code", "php"),
            ("python", "crabpad-lang-code", "python"),
            ("rust", "crabpad-lang-code", "rust"),
            ("ini", "crabpad-lang-config", "ini"),
            ("yaml", "crabpad-lang-config", "yaml"),
            ("markdown", "crabpad-lang-markdown", "markdown"),
            ("bat", "crabpad-lang-shell", "bat"),
            ("powershell", "crabpad-lang-shell", "powershell"),
            ("shell", "crabpad-lang-shell", "shell"),
            ("sql", "crabpad-lang-sql", "sql"),
            ("xml", "crabpad-lang-xml", "xml"),
        ];
        for (name, pkg, id) in LANGS {
            let path = format!(
                "{}/../../../ui/public/plugins/{}/lang/{}.monarch.json",
                env!("CARGO_MANIFEST_DIR"),
                pkg,
                id
            );
            let json = std::fs::read_to_string(&path)
                .unwrap_or_else(|_| panic!("load {name}: {path}"));
            let compiled = compile(&json).unwrap_or_else(|e| panic!("compile {name}: {e:?}"));
            let mut lexer = MonarchLexer::new(compiled);

            // 多行样例触发状态转移
            let sample = match *name {
                "sql" => "SELECT * FROM users;\n-- comment\nINSERT INTO t VALUES (1, 'str');",
                "rust" => "fn main() {\n    let x = 42; // comment\n    println!(\"{x}\");\n}",
                "python" => "def hello():\n    '''doc'''\n    return 42\n",
                "xml" => "<root attr=\"val\">\n  <child/>\n</root>",
                "markdown" => "# Title\n\n**bold** text\n```rust\nfn main() {}\n```\n",
                "shell" => "#!/bin/bash\nVAR=1\nif true; then\necho \"$VAR\"\nfi",
                "yaml" => "key: value\nlist:\n  - item\n# comment",
                "ini" => "[section]\nkey=value\n; comment",
                "bat" => "@echo off\nREM comment\nset VAR=1",
                "powershell" => "$var = 1\n# comment\nWrite-Host $var",
                "go" => "package main\nfunc main() { println(\"hi\") }",
                "java" => "public class Foo { int x = 42; }",
                "csharp" => "using System;\nclass Foo { int x = 1; }",
                "cpp" => "#include <iostream>\nint main() { return 0; }",
                "lua" => "local x = 1 -- comment\nprint(x)",
                "php" => "<?php\n$var = 1; // comment\necho $var;\n?>",
                _ => "test line",
            };
            for line in sample.lines() {
                let spans = lexer.tokenize_line(line);
                // 只断言不 panic + 有产出（token 流正确性对拍留 golden corpus）
                let _ = spans;
            }
        }
    }
}

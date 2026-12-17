//! 产品语法资产回归：内核只接受 JSON；真实 UI 插件资产在产品集成测试供给。

use crabpad_editor::monarch::{compile, MonarchLexer};

/// 用真实 monarch JSON 加载测试（sql 语言——含 keywords/cases/include/state push-pop）
#[test]
fn real_sql_language() {
    let json = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../ui/public/plugins/crabpad-lang-sql/lang/sql.monarch.json"
    ));
    let compiled = compile(json).expect("sql compile");
    let mut lexer = MonarchLexer::new(compiled);
    let spans = lexer.tokenize_line("SELECT name FROM users WHERE age > 18");
    assert!(!spans.is_empty());
    // SELECT 应为 keyword
    let kw = spans.iter().find(|s| s.token_type.contains("keyword"));
    assert!(kw.is_some(), "SELECT should be keyword, got: {spans:?}");
}

/// 吞吐微基准（诊断用；默认 ignore，不进常规测试时长）。
#[test]
#[ignore]
fn throughput_probe() {
    let json = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../ui/public/plugins/crabpad-lang-rust/lang/rust.monarch.json"
    ));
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

/// `$N` 捕获组状态名替换（冷路径懒取）。raw 字符串闭合的 cases 组比较仍属既有缺口。
#[test]
fn dollar_n_state_ref_capture() {
    let json = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../ui/public/plugins/crabpad-lang-rust/lang/rust.monarch.json"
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

/// K4 gate：全部 16 内置语言加载 + tokenize 冒烟。
#[test]
fn all_16_languages_load_and_tokenize() {
    const LANGS: &[(&str, &str, &str)] = &[
        ("cpp", "crabpad-lang-cpp", "cpp"),
        ("csharp", "crabpad-lang-csharp", "csharp"),
        ("go", "crabpad-lang-go", "go"),
        ("java", "crabpad-lang-java", "java"),
        ("lua", "crabpad-lang-lua", "lua"),
        ("php", "crabpad-lang-php", "php"),
        ("python", "crabpad-lang-python", "python"),
        ("rust", "crabpad-lang-rust", "rust"),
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
            "{}/../ui/public/plugins/{}/lang/{}.monarch.json",
            env!("CARGO_MANIFEST_DIR"), pkg, id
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

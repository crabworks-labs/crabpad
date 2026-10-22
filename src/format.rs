//! 文本格式化器（A.20：对齐老架构 `src/lang.rs` 的纯函数实现，零 WebView2/Monaco 依赖）。
//!
//! 供 `formatTextReq` 桥命令（`reqId` 多路复用）调用：
//! - `("json", "format")` → `format_json`（严格 JSON 走 serde_json pretty；带注释/尾随逗号走 JSONC 保留注释格式化）
//! - `("json", "minify")` → `minify_json`（JSONC 容错：剥注释与尾随逗号后压缩为一行）
//! - `("json", "escape")` → `escape_json`（压缩后整体编码为 JSON 字符串字面量）
//! - `("json", "unescape")` → `unescape_json`（还原外层引号包裹的 JSON 字符串字面量）
//! - `("sql", "format")` → `format_sql`（轻量 SQL 美化：关键字大写、子句换行、子查询跟随式缩进、CASE/WHEN 对齐、中文标识符与多字符运算符保留）
//! - `("markdown", "format")` → `format_md`（轻量 Markdown 整理：围栏与行内码保护、ATX 标题前空行归一、3+ 空行折叠、列表符统一为 `-`、去行尾空白、保持主导行尾符）
//! - `("xml", "format")` → `format_xml`（轻量 XML 美化：2 空格缩进、属性空白归一、纯文本/空元素单行内联、选区片段友好）

/// 按 `(format, action)` 分派文本格式化操作（与老架构 `src/main.rs::FormatTextReq` 同口径）
pub fn dispatch_format(format: &str, action: &str, text: &str) -> Result<String, String> {
    match (format, action) {
        ("json", "format") => format_json(text),
        ("json", "minify") => minify_json(text),
        ("json", "escape") => escape_json(text),
        ("json", "unescape") => unescape_json(text),
        ("sql", "format") => format_sql(text),
        ("markdown", "format") => Ok(format_md(text)),
        ("xml", "format") => format_xml(text),
        _ => Err(format!("不支持的格式化操作: {format}/{action}")),
    }
}

// ---------- JSON 校验与格式化 ----------

/// 校验 JSON，返回错误信息（含行列）
#[allow(dead_code)]
pub fn validate_json(text: &str) -> Result<(), String> {
    serde_json::from_str::<serde_json::Value>(text)
        .map(|_| ())
        .map_err(|e| {
            let line = e.line();
            let col = e.column();
            if line > 0 {
                format!("JSON 语法错误: 第 {line} 行第 {col} 列 — {e}")
            } else {
                format!("JSON 语法错误: {e}")
            }
        })
}

pub fn format_json(text: &str) -> Result<String, String> {
    // 严格 JSON 走 serde 快路径（行为与历史版本一致）
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(text) {
        return serde_json::to_string_pretty(&v).map_err(|e| format!("格式化失败: {e}"));
    }
    // JSONC 容错：带注释/尾随逗号的 JSON 走保留注释格式化（.jsonc 文件如 settings.json）
    format_jsonc(text)
}

pub fn minify_json(text: &str) -> Result<String, String> {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(text) {
        return serde_json::to_string(&v).map_err(|e| format!("压缩失败: {e}"));
    }
    // JSONC 容错：剥注释与尾随逗号后重试（压缩语义本就不保留注释）
    let toks = jsonc_tokens(text)?;
    let strict = jsonc_strict_text(&toks);
    let v: serde_json::Value =
        serde_json::from_str(&strict).map_err(|e| format!("JSON 语法错误: {e}"))?;
    serde_json::to_string(&v).map_err(|e| format!("压缩失败: {e}"))
}

/// JSON 转义：合法 JSON 压缩为一行后整体转为 JSON 字符串字面量
/// （外层引号 + 内部转义），便于嵌入其他 JSON/代码的字符串字段。
/// 例：`{"a":"x"}` → `"{\"a\":\"x\"}"`。
pub fn escape_json(text: &str) -> Result<String, String> {
    let minified = minify_json(text)?;
    serde_json::to_string(&serde_json::Value::String(minified)).map_err(|e| format!("转义失败: {e}"))
}

/// JSON 去转义（escape_json 的逆）：文本须整体为一个 JSON 字符串字面量
/// （含外层引号），还原其内容。例：`"{\"a\":1}"` → `{"a":1}`。
pub fn unescape_json(text: &str) -> Result<String, String> {
    let v: serde_json::Value =
        serde_json::from_str(text.trim()).map_err(|e| format!("JSON 语法错误: {e}"))?;
    match v {
        serde_json::Value::String(s) => Ok(s),
        _ => Err("内容不是 JSON 字符串字面量（需整体含外层引号）".into()),
    }
}

// ---------- JSONC（带注释 JSON）容错格式化 ----------
//
// 严格 JSON 解析失败（注释/尾随逗号）时的回退路径：手写 tokenizer + 递归下降重排，
// 格式化后注释保留（VS Code settings.json/tsconfig.json 等文件格式化不丢注释）。
// 无注释文本的输出与 serde_json::to_string_pretty 逐字节一致（缩进 2 空格）。

/// JSONC token（原文保留；注释含界定符）
#[derive(Debug, Clone)]
enum JTok {
    /// 字符串字面量（含外层引号）
    Str(String),
    /// 数字原文（合法性由剥离注释后的 serde 校验兜底）
    Num(String),
    /// 字面量（true/false/null；其他标识符由 serde 兜底拒绝）
    Lit(String),
    /// 标点 { } [ ] : ,
    Punct(char),
    /// 行注释（// 起至行尾，不含换行）
    LineComment(String),
    /// 块注释（含 /* */）
    BlockComment(String),
}

impl JTok {
    fn text(&self) -> String {
        match self {
            JTok::Punct(c) => c.to_string(),
            JTok::Str(s)
            | JTok::Num(s)
            | JTok::Lit(s)
            | JTok::LineComment(s)
            | JTok::BlockComment(s) => s.clone(),
        }
    }
}

/// JSONC 词法分析：字符串内不识别注释（转义跳过）；非法字符报错（含字节偏移）
fn jsonc_tokens(text: &str) -> Result<Vec<JTok>, String> {
    let b = text.as_bytes();
    let mut toks = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        match c {
            b' ' | b'\t' | b'\r' | b'\n' => i += 1,
            b'"' => {
                let start = i;
                i += 1;
                loop {
                    match b.get(i) {
                        None => {
                            return Err(format!("JSON 语法错误: 字符串未闭合（偏移 {start}）"));
                        }
                        Some(b'\\') => i += 2, // 越过转义符与后一字符
                        Some(b'"') => {
                            i += 1;
                            break;
                        }
                        Some(_) => i += 1,
                    }
                }
                toks.push(JTok::Str(text[start..i].to_string()));
            }
            b'/' => {
                if b.get(i + 1) == Some(&b'/') {
                    let start = i;
                    i += 2;
                    while i < b.len() && b[i] != b'\n' {
                        i += 1;
                    }
                    let slice = text[start..i].trim_end_matches('\r');
                    toks.push(JTok::LineComment(slice.to_string()));
                } else if b.get(i + 1) == Some(&b'*') {
                    let start = i;
                    i += 2;
                    let mut closed = false;
                    while i < b.len() {
                        if b[i] == b'*' && b.get(i + 1) == Some(&b'/') {
                            i += 2;
                            closed = true;
                            break;
                        }
                        i += 1;
                    }
                    if !closed {
                        return Err(format!("JSON 语法错误: 块注释未闭合（偏移 {start}）"));
                    }
                    toks.push(JTok::BlockComment(text[start..i].to_string()));
                } else {
                    return Err(format!("JSON 语法错误: 非法字符 '/'（偏移 {i}）"));
                }
            }
            b'{' | b'}' | b'[' | b']' | b':' | b',' => {
                toks.push(JTok::Punct(c as char));
                i += 1;
            }
            b'-' | b'0'..=b'9' => {
                let start = i;
                i += 1;
                while i < b.len()
                    && matches!(b[i], b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-')
                {
                    i += 1;
                }
                toks.push(JTok::Num(text[start..i].to_string()));
            }
            b'a'..=b'z' => {
                let start = i;
                while i < b.len() && b[i].is_ascii_lowercase() {
                    i += 1;
                }
                toks.push(JTok::Lit(text[start..i].to_string()));
            }
            _ => {
                // 回退到多字节 UTF-8 序列首（i 可能停在续字节上），取完整字符报错
                let mut s = i;
                while s > 0 && (b[s] & 0xC0) == 0x80 {
                    s -= 1;
                }
                let ch = text[s..].chars().next().unwrap();
                return Err(format!("JSON 语法错误: 非法字符 '{ch}'（偏移 {s}）"));
            }
        }
    }
    Ok(toks)
}

/// token 流重组为严格 JSON 文本：丢弃注释与尾随逗号（minify 回退与格式化结果校验共用）
fn jsonc_strict_text(toks: &[JTok]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < toks.len() {
        match &toks[i] {
            JTok::LineComment(_) | JTok::BlockComment(_) => {}
            JTok::Punct(',') => {
                // 尾随逗号（后随仅注释即闭合）连同其后注释一并跳过
                let mut j = i + 1;
                while matches!(
                    toks.get(j),
                    Some(JTok::LineComment(_)) | Some(JTok::BlockComment(_))
                ) {
                    j += 1;
                }
                if matches!(toks.get(j), Some(JTok::Punct('}')) | Some(JTok::Punct(']'))) {
                    i += 1;
                    continue;
                }
                out.push(',');
            }
            t => out.push_str(&t.text()),
        }
        i += 1;
    }
    out
}

/// 追加 2 空格 × ind 层缩进（与 serde_json pretty 一致）
fn jsonc_pad(out: &mut String, ind: usize) {
    for _ in 0..ind {
        out.push_str("  ");
    }
}

/// 递归下降格式化器：token 位置 i 只进不退
struct JsoncFmt<'a> {
    t: &'a [JTok],
    i: usize,
}

impl<'a> JsoncFmt<'a> {
    fn peek(&self) -> Option<&JTok> {
        self.t.get(self.i)
    }

    /// 收集连续注释（不越过其他 token）
    fn collect_comments(&mut self) -> Vec<&'a JTok> {
        let mut v = Vec::new();
        while matches!(
            self.peek(),
            Some(JTok::LineComment(_)) | Some(JTok::BlockComment(_))
        ) {
            v.push(&self.t[self.i]);
            self.i += 1;
        }
        v
    }

    /// 值：前导注释独立成行（罕见位置，如 "k": // c\n 1）后接值本体
    fn fmt_value(&mut self, ind: usize, out: &mut String) -> Result<(), String> {
        let cmts = self.collect_comments();
        if !cmts.is_empty() {
            for c in &cmts {
                out.push('\n');
                jsonc_pad(out, ind);
                out.push_str(&c.text());
            }
            out.push('\n');
            jsonc_pad(out, ind);
        }
        match self.peek() {
            Some(JTok::Punct('{')) => self.fmt_container(ind, out, true),
            Some(JTok::Punct('[')) => self.fmt_container(ind, out, false),
            Some(JTok::Str(s)) | Some(JTok::Num(s)) | Some(JTok::Lit(s)) => {
                out.push_str(s);
                self.i += 1;
                Ok(())
            }
            Some(_) => Err("JSON 语法错误: 此处应为值".into()),
            None => Err("JSON 语法错误: 意外结束（缺少值）".into()),
        }
    }

    /// 容器（对象/数组同构，obj 区分成员头）。
    fn fmt_container(&mut self, ind: usize, out: &mut String, obj: bool) -> Result<(), String> {
        let open = if obj { '{' } else { '[' };
        let close = if obj { '}' } else { ']' };
        out.push(open);
        self.i += 1;
        let mut first = true;
        loop {
            let mut had_comma = false;
            if !first {
                if let Some(JTok::Punct(',')) = self.peek() {
                    self.i += 1;
                    had_comma = true;
                }
            }
            let cmts = self.collect_comments();
            match self.peek() {
                Some(JTok::Punct(c)) if *c == close => {
                    if !(first && cmts.is_empty()) {
                        for c in &cmts {
                            out.push('\n');
                            jsonc_pad(out, ind + 1);
                            out.push_str(&c.text());
                        }
                        out.push('\n');
                        jsonc_pad(out, ind);
                    }
                    out.push(close);
                    self.i += 1;
                    return Ok(());
                }
                _ if !first && !had_comma => {
                    return Err("JSON 语法错误: 成员之间缺少 ','".into());
                }
                _ => {}
            }
            if first {
                out.push('\n');
            } else {
                out.push_str(",\n");
            }
            for c in &cmts {
                jsonc_pad(out, ind + 1);
                out.push_str(&c.text());
                out.push('\n');
            }
            if obj {
                match self.peek() {
                    Some(JTok::Str(k)) => {
                        jsonc_pad(out, ind + 1);
                        out.push_str(k);
                        self.i += 1;
                    }
                    _ => return Err("JSON 语法错误: 对象成员应为 \"键\": 值".into()),
                }
                match self.peek() {
                    Some(JTok::Punct(':')) => {
                        out.push_str(": ");
                        self.i += 1;
                    }
                    _ => return Err("JSON 语法错误: 键后缺少 ':'".into()),
                }
            } else {
                jsonc_pad(out, ind + 1);
            }
            self.fmt_value(ind + 1, out)?;
            let trail = self.collect_comments();
            for c in &trail {
                out.push(' ');
                out.push_str(&c.text());
            }
            first = false;
        }
    }
}

/// JSONC 保留注释格式化（无注释输出与 serde_json pretty 逐字节一致）。
fn format_jsonc(text: &str) -> Result<String, String> {
    let toks = jsonc_tokens(text)?;
    let mut f = JsoncFmt { t: &toks, i: 0 };
    let mut out = String::new();
    for c in &f.collect_comments() {
        out.push_str(&c.text());
        out.push('\n');
    }
    f.fmt_value(0, &mut out)?;
    for c in &f.collect_comments() {
        out.push('\n');
        out.push_str(&c.text());
    }
    if f.i != toks.len() {
        return Err("JSON 语法错误: 值后存在多余内容".into());
    }
    let strict = jsonc_strict_text(&toks);
    if let Err(e) = serde_json::from_str::<serde_json::Value>(&strict) {
        return Err(format!("JSON 语法错误: {e}"));
    }
    Ok(out)
}

// ---------- SQL 格式化（轻量美化） ----------

const SQL_KEYWORDS: &[&str] = &[
    "select", "from", "where", "group", "having", "order", "limit", "offset", "union",
    "except", "intersect", "all", "distinct", "as", "insert", "into", "values", "update",
    "set", "delete", "create", "table", "index", "view", "database", "schema", "drop",
    "alter", "add", "column", "primary", "key", "foreign", "references", "constraint",
    "default", "unique", "check", "not", "null", "if", "exists", "case", "when", "then",
    "else", "end", "join", "inner", "left", "right", "full", "outer", "cross", "natural",
    "on", "and", "or", "in", "is", "like", "between", "asc", "desc", "with", "recursive",
    "begin", "commit", "rollback", "transaction", "returning", "window", "partition", "by",
    "execute", "procedure", "function", "trigger", "cascade", "restrict", "using", "grant",
    "revoke", "cast", "coalesce", "nullif", "over",
];

fn is_sql_kw(lower: &str) -> bool {
    SQL_KEYWORDS.contains(&lower)
}

/// 顶层换行的子句关键字（CASE/END 是表达式结构词，走 CASE 块缩进逻辑，不在此列）
fn is_sql_clause(lower: &str) -> bool {
    matches!(
        lower,
        "select" | "from" | "where" | "group" | "having" | "order" | "limit" | "offset"
            | "union" | "except" | "intersect" | "set" | "values" | "insert" | "update"
            | "delete" | "into" | "returning" | "with" | "create" | "alter" | "drop"
            | "begin" | "commit" | "rollback" | "when" | "then" | "else"
            | "and" | "or" | "on" | "add" | "join"
    )
}

/// JOIN 相关词（修饰符 + join 本体）
fn is_join_word(lower: &str) -> bool {
    matches!(
        lower,
        "join" | "inner" | "left" | "right" | "full" | "outer" | "cross" | "natural"
    )
}

fn sql_line_len(out: &str) -> usize {
    out.len() - out.rfind('\n').map_or(0, |p| p + 1)
}

fn opens_subquery(b: &[u8], mut i: usize) -> bool {
    i += 1; // 越过 '('
    loop {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < b.len() && b[i] == b'(' {
            i += 1;
            continue;
        }
        break;
    }
    let start = i;
    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
        i += 1;
    }
    if i == start {
        return false;
    }
    let w = &b[start..i];
    w.eq_ignore_ascii_case(b"select") || w.eq_ignore_ascii_case(b"with")
}

pub fn format_sql(text: &str) -> Result<String, String> {
    if text.trim().is_empty() {
        return Ok(String::new());
    }
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len() + 64);
    let mut depth: usize = 0;
    let mut at_line_start = true;
    let mut pending_space = false;
    let mut last_word = String::new();
    let mut align_col: Option<usize> = None;
    let mut kinds: Vec<bool> = Vec::new();
    let mut align_stack: Vec<Option<usize>> = Vec::new();
    let mut case_depth: usize = 0;
    let mut case_stack: Vec<(usize, usize)> = Vec::new();
    let mut after_open_paren = false;
    let mut i = 0usize;

    let push_indent = |out: &mut String, depth: usize| {
        for _ in 0..depth {
            out.push_str("  ");
        }
    };

    while i < b.len() {
        let c = b[i];
        if c >= 0x80 {
            let mut j = i + 1;
            while j < b.len()
                && (b[j] >= 0x80
                    || b[j].is_ascii_alphanumeric()
                    || b[j] == b'_'
                    || b[j] == b'$'
                    || b[j] == b'.')
            {
                j += 1;
            }
            if pending_space && !out.is_empty() && !out.ends_with('\n') {
                out.push(' ');
            }
            out.push_str(&text[i..j]);
            last_word.clear();
            at_line_start = false;
            pending_space = true;
            i = j;
            continue;
        }
        // 行注释 -- 或 #
        if (c == b'-' && i + 1 < b.len() && b[i + 1] == b'-') || c == b'#' {
            if pending_space && !out.is_empty() && !out.ends_with('\n') {
                out.push(' ');
            }
            let end = text[i..].find('\n').map(|p| i + p).unwrap_or(text.len());
            out.push_str(&text[i..end]);
            if end < text.len() {
                out.push('\n');
                at_line_start = true;
                pending_space = false;
            } else {
                pending_space = true;
            }
            i = end;
            continue;
        }
        // 块注释
        if c == b'/' && i + 1 < b.len() && b[i + 1] == b'*' {
            match text[i + 2..].find("*/") {
                Some(p) => {
                    if pending_space && !out.is_empty() && !out.ends_with('\n') {
                        out.push(' ');
                    }
                    let end = i + 2 + p + 2;
                    out.push_str(&text[i..end]);
                    pending_space = true;
                    i = end;
                }
                None => return Err("SQL 语法错误: 未闭合的块注释 /*".into()),
            }
            continue;
        }
        // 单引号字符串
        if c == b'\'' {
            let mut j = i + 1;
            let mut closed = false;
            while j < b.len() {
                if b[j] == b'\'' {
                    if j + 1 < b.len() && b[j + 1] == b'\'' {
                        j += 2;
                        continue;
                    }
                    closed = true;
                    j += 1;
                    break;
                }
                j += 1;
            }
            if !closed {
                return Err("SQL 语法错误: 未闭合的字符串字面量".into());
            }
            if pending_space && !out.is_empty() && !out.ends_with('\n') {
                out.push(' ');
            }
            out.push_str(&text[i..j]);
            pending_space = true;
            i = j;
            continue;
        }
        // 双引号 / 反引号标识符
        if c == b'"' || c == b'`' {
            let q = c;
            let mut j = i + 1;
            let mut closed = false;
            while j < b.len() {
                if b[j] == q {
                    if j + 1 < b.len() && b[j + 1] == q {
                        j += 2;
                        continue;
                    }
                    closed = true;
                    j += 1;
                    break;
                }
                j += 1;
            }
            if !closed {
                return Err("SQL 语法错误: 未闭合的标识符引号".into());
            }
            if pending_space && !out.is_empty() && !out.ends_with('\n') {
                out.push(' ');
            }
            out.push_str(&text[i..j]);
            pending_space = true;
            i = j;
            continue;
        }
        // 空白
        if c.is_ascii_whitespace() {
            pending_space = !at_line_start && !out.ends_with(' ');
            i += 1;
            continue;
        }
        // 单词 / 数字
        if c.is_ascii_alphanumeric() || c == b'_' || c == b'$' {
            let mut j = i;
            while j < b.len()
                && (b[j].is_ascii_alphanumeric() || b[j] == b'_' || b[j] == b'$' || b[j] == b'.')
            {
                j += 1;
            }
            let word = &text[i..j];
            let lower = word.to_ascii_lowercase();
            let is_kw = is_sql_kw(&lower);
            let follower = matches!(lower.as_str(), "by" | "into");
            let connector = matches!(lower.as_str(), "and" | "or" | "on");
            let in_case = case_depth > 0;
            let is_case_head = lower == "case";
            let is_when_else = matches!(lower.as_str(), "when" | "else");
            let is_end = lower == "end";
            if is_case_head {
                case_depth += 1;
                case_stack.push((depth, align_col.unwrap_or(depth * 2 + 2)));
            }
            let case_suppress = in_case && case_stack.last().is_some_and(|&(d, _)| d == depth);
            let lead_when = is_when_else && last_word == "case";
            let trigger = if is_join_word(&lower) {
                !is_join_word(&last_word)
            } else {
                is_sql_clause(&lower)
            };
            let clause_start =
                !case_suppress && !is_end && is_kw && !follower && trigger && !at_line_start;
            let lead_select = after_open_paren && lower == "select";
            let clause_start = clause_start && !lead_select;
            let case_break = in_case && (is_when_else || is_end) && !at_line_start && !lead_when;
            if after_open_paren && !lead_select {
                after_open_paren = false;
            }
            if clause_start || case_break {
                out.push('\n');
                at_line_start = true;
                pending_space = false;
            }
            if at_line_start {
                if in_case && (is_when_else || is_end) {
                    let col = case_stack.last().map_or(depth * 2, |&(_, c)| c);
                    for _ in 0..col {
                        out.push(' ');
                    }
                } else if in_case && depth > case_stack.last().map_or(usize::MAX, |&(d, _)| d) {
                    push_indent(&mut out, depth + 1);
                } else {
                    push_indent(&mut out, depth + usize::from(connector));
                }
                at_line_start = false;
            } else if pending_space && !out.is_empty() && !out.ends_with('\n') {
                out.push(' ');
            }
            if is_end && in_case {
                case_depth -= 1;
                case_stack.pop();
            }
            let head_start = sql_line_len(&out);
            if is_kw {
                out.push_str(&lower.to_uppercase());
            } else {
                out.push_str(word);
            }
            if is_kw && !connector && (trigger || follower || is_join_word(&lower)) {
                let col = if depth > 0 {
                    depth * 2 + (sql_line_len(&out) - head_start) + 1
                } else {
                    sql_line_len(&out) + 1
                };
                align_col = Some(col);
            }
            last_word = lower;
            pending_space = !(j < b.len() && b[j] == b'(');
            i = j;
            continue;
        }
        // 标点
        match c {
            b'(' => {
                if pending_space && !out.is_empty() && !out.ends_with('\n') {
                    out.push(' ');
                }
                out.push('(');
                let subq = opens_subquery(b, i);
                align_stack.push(align_col);
                if subq {
                    align_col = None;
                }
                kinds.push(subq);
                depth += 1;
                pending_space = false;
                after_open_paren = subq;
            }
            b')' => {
                kinds.pop();
                if let Some(saved) = align_stack.pop() {
                    align_col = saved;
                }
                depth = depth.saturating_sub(1);
                out.push(')');
                pending_space = true;
            }
            b',' => {
                if depth == 0 || kinds.last() == Some(&true) {
                    out.push_str(",\n");
                    let align = align_col.unwrap_or(2);
                    for _ in 0..align {
                        out.push(' ');
                    }
                    at_line_start = false;
                    pending_space = false;
                } else {
                    out.push_str(", ");
                    pending_space = false;
                }
            }
            b';' => {
                out.push_str(";\n");
                at_line_start = true;
                pending_space = false;
                align_col = None;
            }
            b'-' => {
                if pending_space && !out.is_empty() && !out.ends_with('\n') {
                    out.push(' ');
                }
                out.push('-');
                pending_space = !(i + 1 < b.len() && b[i + 1].is_ascii_digit());
            }
            _ => {
                const EQ: u8 = b'=';
                let op: &str = if i + 1 < b.len() {
                    let (a, n) = (b[i], b[i + 1]);
                    if (a == b'>' || a == b'<' || a == b'!' || a == b'|') && n == EQ {
                        &text[i..i + 2]
                    } else if (a == b'<' && n == b'>')
                        || (a == b'|' && n == b'|')
                        || (a == b'&' && n == b'&')
                    {
                        &text[i..i + 2]
                    } else {
                        ""
                    }
                } else {
                    ""
                };
                if !op.is_empty() {
                    if pending_space && !out.is_empty() && !out.ends_with('\n') {
                        out.push(' ');
                    }
                    out.push_str(op);
                    pending_space = true;
                    i += 2;
                    continue;
                }
                if pending_space && !out.is_empty() && !out.ends_with('\n') {
                    out.push(' ');
                }
                out.push(c as char);
                pending_space = true;
            }
        }
        i += 1;
    }
    Ok(out.trim_end().to_string())
}

// ---------- Markdown 整理（轻量） ----------

fn md_is_atx_heading(line: &str) -> bool {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return false;
    }
    let t = &line[indent..];
    let hashes = t.chars().take_while(|&c| c == '#').count();
    (1..=6).contains(&hashes)
        && (hashes == t.len() || matches!(t.as_bytes().get(hashes), Some(&b' ') | Some(&b'\t')))
}

fn md_fence_ticks(line: &str) -> Option<usize> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return None;
    }
    let t = &line[indent..];
    let ticks = t.chars().take_while(|&c| c == '`').count();
    if ticks >= 3 { Some(ticks) } else { None }
}

fn md_is_closing_fence(line: &str, open_ticks: usize) -> bool {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return false;
    }
    let t = line[indent..].trim_end();
    let ticks = t.chars().take_while(|&c| c == '`').count();
    ticks >= open_ticks && ticks == t.len()
}

fn md_split_inline_code(line: &str) -> Vec<(bool, &str)> {
    let b = line.as_bytes();
    let mut segs: Vec<(bool, &str)> = Vec::new();
    let mut text_start = 0usize;
    let mut i = 0usize;
    while i < b.len() {
        if b[i] != b'`' {
            i += 1;
            continue;
        }
        let run = i;
        while i < b.len() && b[i] == b'`' {
            i += 1;
        }
        let n = i - run;
        let mut k = i;
        let mut close = None;
        while k < b.len() {
            if b[k] != b'`' {
                k += 1;
                continue;
            }
            let s = k;
            while k < b.len() && b[k] == b'`' {
                k += 1;
            }
            if k - s == n {
                close = Some(k);
                break;
            }
        }
        match close {
            Some(end) => {
                if text_start < run {
                    segs.push((false, &line[text_start..run]));
                }
                segs.push((true, &line[run..end]));
                text_start = end;
                i = end;
            }
            None => {}
        }
    }
    if text_start < line.len() {
        segs.push((false, &line[text_start..]));
    }
    segs
}

fn md_unify_bullet(seg: &str) -> String {
    let b = seg.as_bytes();
    let mut i = 0usize;
    while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
        i += 1;
    }
    if i < b.len()
        && matches!(b[i], b'*' | b'+')
        && i + 1 < b.len()
        && (b[i + 1] == b' ' || b[i + 1] == b'\t')
    {
        let mut s = String::with_capacity(seg.len());
        s.push_str(&seg[..i]);
        s.push('-');
        s.push_str(&seg[i + 1..]);
        s
    } else {
        seg.to_string()
    }
}

fn md_tidy_line(line: &str) -> String {
    let segs = md_split_inline_code(line);
    let last = segs.len().saturating_sub(1);
    let mut out = String::with_capacity(line.len());
    for (idx, (is_code, seg)) in segs.iter().enumerate() {
        if *is_code {
            out.push_str(seg);
            continue;
        }
        if idx == 0 {
            let unified = md_unify_bullet(seg);
            out.push_str(&unified);
        } else {
            out.push_str(seg);
        }
        if idx == last {
            while out.ends_with(' ') || out.ends_with('\t') {
                out.pop();
            }
        }
    }
    out
}

fn flush_blanks(out: &mut Vec<String>, pending: &mut usize) {
    let n = if *pending >= 3 { 1 } else { *pending };
    for _ in 0..n {
        out.push(String::new());
    }
    *pending = 0;
}

pub fn format_md(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let crlf = text.matches("\r\n").count();
    let lone_lf = text.matches('\n').count() - crlf;
    let eol = if crlf > lone_lf { "\r\n" } else { "\n" };

    let norm = text.replace("\r\n", "\n");
    let ends_with_newline = norm.ends_with('\n');
    let mut lines: Vec<&str> = norm.split('\n').collect();
    if ends_with_newline {
        lines.pop();
    }

    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let mut pending_blanks = 0usize;
    let mut in_fence = false;
    let mut fence_ticks = 0usize;
    let mut seen_content = false;

    for line in lines {
        if !in_fence {
            if let Some(ticks) = md_fence_ticks(line) {
                flush_blanks(&mut out, &mut pending_blanks);
                out.push(line.to_string());
                in_fence = true;
                fence_ticks = ticks;
                seen_content = true;
                continue;
            }
        } else if md_is_closing_fence(line, fence_ticks) {
            out.push(line.to_string());
            in_fence = false;
            continue;
        }
        if in_fence {
            out.push(line.to_string());
            continue;
        }
        if line.trim().is_empty() {
            pending_blanks += 1;
            continue;
        }
        if md_is_atx_heading(line) && seen_content {
            pending_blanks = 1;
        }
        flush_blanks(&mut out, &mut pending_blanks);
        out.push(md_tidy_line(line));
        seen_content = true;
    }
    flush_blanks(&mut out, &mut pending_blanks);

    let mut result = out.join(eol);
    if ends_with_newline {
        result.push_str(eol);
    }
    result
}

// ---------- XML 格式化（轻量美化） ----------

enum XmlEvent {
    Start {
        tag: String,
        name: String,
        self_closing: bool,
    },
    End {
        tag: String,
        name: String,
    },
    Text(String),
    CData(String),
    Misc(String),
}

fn find_ascii(hay: &[u8], from: usize, pat: &[u8]) -> Option<usize> {
    let mut i = from;
    while i + pat.len() <= hay.len() {
        if &hay[i..i + pat.len()] == pat {
            return Some(i + pat.len());
        }
        i += 1;
    }
    None
}

fn is_xml_name_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b':' || b >= 0x80
}

fn is_xml_name_char(b: u8) -> bool {
    is_xml_name_start(b) || b.is_ascii_digit() || b == b'.' || b == b'-'
}

fn valid_xml_name(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty() && is_xml_name_start(b[0]) && b[1..].iter().all(|&c| is_xml_name_char(c))
}

fn normalize_attrs(inner: &str) -> String {
    let mut norm = String::with_capacity(inner.len());
    let mut pending_space = false;
    let mut in_quote: Option<char> = None;
    for ch in inner.chars() {
        match in_quote {
            Some(q) => {
                norm.push(ch);
                if ch == q {
                    in_quote = None;
                }
            }
            None => {
                if ch == '"' || ch == '\'' {
                    if pending_space && !norm.is_empty() {
                        norm.push(' ');
                    }
                    pending_space = false;
                    in_quote = Some(ch);
                    norm.push(ch);
                } else if ch.is_whitespace() {
                    pending_space = !norm.is_empty();
                } else {
                    if pending_space {
                        norm.push(' ');
                        pending_space = false;
                    }
                    norm.push(ch);
                }
            }
        }
    }
    norm.trim().to_string()
}

fn scan_xml(text: &str) -> Result<Vec<XmlEvent>, String> {
    let b = text.as_bytes();
    let mut events = Vec::new();
    let mut i = 0usize;
    while i < b.len() {
        if b[i] != b'<' {
            let mut j = i;
            while j < b.len() && b[j] != b'<' {
                j += 1;
            }
            events.push(XmlEvent::Text(text[i..j].to_string()));
            i = j;
            continue;
        }
        if text[i..].starts_with("<!--") {
            let end = find_ascii(b, i + 4, b"-->").ok_or("XML 语法错误: 未闭合的注释 <!--")?;
            events.push(XmlEvent::Misc(text[i..end].to_string()));
            i = end;
        } else if text[i..].starts_with("<![CDATA[") {
            let end = find_ascii(b, i + 9, b"]]>").ok_or("XML 语法错误: 未闭合的 CDATA 节")?;
            events.push(XmlEvent::CData(text[i..end].to_string()));
            i = end;
        } else if text[i..].starts_with("<?") {
            let end = find_ascii(b, i + 2, b"?>").ok_or("XML 语法错误: 未闭合的处理指令 <?")?;
            events.push(XmlEvent::Misc(text[i..end].to_string()));
            i = end;
        } else if text[i..].starts_with("<!") {
            let mut depth = 0usize;
            let mut j = i + 2;
            let mut end = None;
            while j < b.len() {
                match b[j] {
                    b'[' => depth += 1,
                    b']' => depth = depth.saturating_sub(1),
                    b'>' if depth == 0 => {
                        end = Some(j + 1);
                        break;
                    }
                    _ => {}
                }
                j += 1;
            }
            let end = end.ok_or("XML 语法错误: 未闭合的 DOCTYPE 声明")?;
            events.push(XmlEvent::Misc(text[i..end].to_string()));
            i = end;
        } else if text[i..].starts_with("</") {
            let mut j = i + 2;
            while j < b.len() && b[j] != b'>' {
                j += 1;
            }
            if j >= b.len() {
                return Err("XML 语法错误: 未闭合的结束标签".into());
            }
            let name = text[i + 2..j].trim();
            if !valid_xml_name(name) {
                return Err("XML 语法错误: 非法结束标签名".into());
            }
            events.push(XmlEvent::End {
                tag: format!("</{name}>"),
                name: name.to_string(),
            });
            i = j + 1;
        } else {
            let mut j = i + 1;
            if j >= b.len() || !is_xml_name_start(b[j]) {
                return Err("XML 语法错误: 非法标签名".into());
            }
            while j < b.len() && is_xml_name_char(b[j]) {
                j += 1;
            }
            let name = text[i + 1..j].to_string();
            let mut k = j;
            let mut quote = 0u8;
            while k < b.len() {
                let c = b[k];
                if quote != 0 {
                    if c == quote {
                        quote = 0;
                    }
                } else if c == b'"' || c == b'\'' {
                    quote = c;
                } else if c == b'>' {
                    break;
                }
                k += 1;
            }
            if k >= b.len() {
                return Err(if quote != 0 {
                    "XML 语法错误: 未闭合的属性引号".into()
                } else {
                    "XML 语法错误: 未闭合的标签".into()
                });
            }
            let inner = normalize_attrs(&text[j..k]);
            let (attrs, self_closing) = if inner.ends_with('/') {
                (inner[..inner.len() - 1].trim_end().to_string(), true)
            } else {
                (inner, false)
            };
            let tag = if attrs.is_empty() {
                format!("<{name}{}>", if self_closing { "/" } else { "" })
            } else {
                format!("<{name} {attrs}{}>", if self_closing { "/" } else { "" })
            };
            events.push(XmlEvent::Start {
                tag,
                name,
                self_closing,
            });
            i = k + 1;
        }
    }
    Ok(events)
}

pub fn format_xml(text: &str) -> Result<String, String> {
    if text.trim().is_empty() {
        return Ok(String::new());
    }
    let events = scan_xml(text)?;
    let mut lines: Vec<String> = Vec::new();
    let mut push = |depth: usize, s: &str| {
        let mut l = String::with_capacity(s.len() + depth * 2);
        for _ in 0..depth {
            l.push_str("  ");
        }
        l.push_str(s);
        lines.push(l);
    };
    let mut stack: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < events.len() {
        match &events[i] {
            XmlEvent::Misc(raw) => push(stack.len(), raw),
            XmlEvent::CData(raw) => push(stack.len(), raw),
            XmlEvent::Text(t) => {
                let trimmed = t.trim();
                if !trimmed.is_empty() {
                    push(stack.len(), trimmed);
                }
            }
            XmlEvent::Start {
                tag,
                name,
                self_closing,
            } => {
                if *self_closing {
                    push(stack.len(), tag);
                    i += 1;
                    continue;
                }
                if let Some(XmlEvent::End {
                    tag: end_tag,
                    name: end_name,
                }) = events.get(i + 1)
                {
                    if end_name == name {
                        push(stack.len(), &format!("{tag}{end_tag}"));
                        i += 2;
                        continue;
                    }
                }
                if let (
                    Some(mid),
                    Some(XmlEvent::End {
                        tag: end_tag,
                        name: end_name,
                    }),
                ) = (events.get(i + 1), events.get(i + 2))
                {
                    let mid_str = match mid {
                        XmlEvent::Text(t) => Some(t.trim().to_string()),
                        XmlEvent::CData(c) => Some(c.clone()),
                        _ => None,
                    };
                    if let Some(mid_str) = mid_str {
                        if end_name == name {
                            push(stack.len(), &format!("{tag}{mid_str}{end_tag}"));
                            i += 3;
                            continue;
                        }
                    }
                }
                push(stack.len(), tag);
                stack.push(name.clone());
            }
            XmlEvent::End { tag, name } => match stack.pop() {
                Some(top) => {
                    if top != *name {
                        return Err(format!(
                            "XML 语法错误: 结束标签 </{name}> 与开始标签 <{top}> 不匹配"
                        ));
                    }
                    push(stack.len(), tag);
                }
                None => push(0, tag),
            },
        }
        i += 1;
    }
    if let Some(name) = stack.last() {
        return Err(format!("XML 语法错误: 元素 <{name}> 未闭合"));
    }
    Ok(lines.join("\n").trim_end().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_and_jsonc_format_minify_escape_unescape() {
        let pretty = format_json(r#"{"a":1,"b":[true,false]}"#).unwrap();
        assert_eq!(pretty, "{\n  \"a\": 1,\n  \"b\": [\n    true,\n    false\n  ]\n}");

        let jsonc = "{\n  // 注释\n  \"a\": 1,\n}\n";
        let formatted_jsonc = format_json(jsonc).unwrap();
        assert!(formatted_jsonc.contains("// 注释"), "{formatted_jsonc}");
        assert!(!formatted_jsonc.contains("1,\n}"), "{formatted_jsonc}");

        let minified = minify_json(jsonc).unwrap();
        assert_eq!(minified, r#"{"a":1}"#);

        let escaped = escape_json(jsonc).unwrap();
        assert_eq!(escaped, r#""{\"a\":1}""#);

        let unescaped = unescape_json(&escaped).unwrap();
        assert_eq!(unescaped, r#"{"a":1}"#);
        assert!(unescape_json("123").is_err());
    }

    #[test]
    fn sql_md_xml_format_roundtrip_and_errors() {
        assert_eq!(
            format_sql("select 姓名,b from 用户表 where x>=1 and y<>2").unwrap(),
            "SELECT 姓名,\n       b\nFROM 用户表\nWHERE x >= 1\n  AND y <> 2"
        );
        assert!(format_sql("select 'unclosed").is_err());

        assert_eq!(
            format_md("正文\n# 标题\n\n\n\n* 列表  "),
            "正文\n\n# 标题\n\n- 列表"
        );

        assert_eq!(
            format_xml("<root><item  id=\"1\">你好</item></root>").unwrap(),
            "<root>\n  <item id=\"1\">你好</item>\n</root>"
        );
        assert!(format_xml("<root><unclosed></root>").is_err());
    }

    #[test]
    fn dispatch_format_routes_all_supported_pairs() {
        assert!(dispatch_format("json", "format", r#"{"x":1}"#).is_ok());
        assert!(dispatch_format("json", "minify", r#"{"x": 1}"#).is_ok());
        assert!(dispatch_format("json", "escape", r#"{"x":1}"#).is_ok());
        assert!(dispatch_format("json", "unescape", r#""{\"x\":1}""#).is_ok());
        assert!(dispatch_format("sql", "format", "select 1").is_ok());
        assert!(dispatch_format("markdown", "format", "# H").is_ok());
        assert!(dispatch_format("xml", "format", "<a/>").is_ok());
        assert!(dispatch_format("sql", "minify", "select 1").is_err());
        assert!(dispatch_format("unknown", "format", "x").is_err());
    }
}

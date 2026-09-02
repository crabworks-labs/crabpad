//! 语言层：格式识别、手写轻量分词高亮（JSON/Markdown/Log/SQL）、JSON 校验与格式化、SQL 格式化。
//! 刻意不引入语法引擎：纯字符扫描，启动零开销，老电脑友好。无 GUI 框架依赖。

// P1 桥接线前的服务预留：API 在 P1 经桥调用（json 格式化/编码检测/SQL 格式化），此处保留完整实现。
#![allow(dead_code)]

use std::ops::Range;
use std::path::Path;

/// 24 位颜色（与 GUI 框架无关，便于映射到 Scintilla/GDI）
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rgb(pub u8, pub u8, pub u8);

const fn rgb(r: u8, g: u8, b: u8) -> Rgb {
    Rgb(r, g, b)
}

/// 文本编码（解码/编码/自动检测；encoding_rs + chardetng，纯 Rust）
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Encoding {
    Utf8,
    Gbk,
    Utf16Le,
    Utf16Be,
}

impl Encoding {
    pub fn name(self) -> &'static str {
        match self {
            Encoding::Utf8 => "UTF-8",
            Encoding::Gbk => "GBK",
            Encoding::Utf16Le => "UTF-16LE",
            Encoding::Utf16Be => "UTF-16BE",
        }
    }

    /// 按名称解析（与 name() 互逆；桥协议 fileSave 的 encoding 字段往返用）
    pub fn from_name(name: &str) -> Option<Encoding> {
        match name {
            "UTF-8" => Some(Encoding::Utf8),
            "GBK" => Some(Encoding::Gbk),
            "UTF-16LE" => Some(Encoding::Utf16Le),
            "UTF-16BE" => Some(Encoding::Utf16Be),
            _ => None,
        }
    }

    /// 自动检测编码：BOM 优先，其次 chardetng 内容启发式，兜底 UTF-8。
    /// 返回 (编码, 是否带 BOM)
    pub fn detect(bytes: &[u8]) -> (Encoding, bool) {
        if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
            return (Encoding::Utf8, true);
        }
        if bytes.starts_with(&[0xFF, 0xFE]) {
            return (Encoding::Utf16Le, true);
        }
        if bytes.starts_with(&[0xFE, 0xFF]) {
            return (Encoding::Utf16Be, true);
        }
        let mut det = chardetng::EncodingDetector::new();
        det.feed(bytes, true);
        let enc = det.guess(None, true);
        if enc == encoding_rs::GBK {
            (Encoding::Gbk, false)
        } else if enc == encoding_rs::UTF_16LE {
            (Encoding::Utf16Le, false)
        } else if enc == encoding_rs::UTF_16BE {
            (Encoding::Utf16Be, false)
        } else {
            (Encoding::Utf8, false) // UTF-8 / ASCII / 兜底
        }
    }

    /// 解码（UTF-16 跳过 BOM；UTF-8 BOM 由 detect 处理）
    pub fn decode(self, bytes: &[u8]) -> String {
        match self {
            Encoding::Utf8 => {
                let b = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) { &bytes[3..] } else { bytes };
                String::from_utf8_lossy(b).into_owned()
            }
            Encoding::Gbk => encoding_rs::GBK.decode(bytes).0.into_owned(),
            Encoding::Utf16Le => {
                let b = if bytes.starts_with(&[0xFF, 0xFE]) { &bytes[2..] } else { bytes };
                encoding_rs::UTF_16LE.decode(b).0.into_owned()
            }
            Encoding::Utf16Be => {
                let b = if bytes.starts_with(&[0xFE, 0xFF]) { &bytes[2..] } else { bytes };
                encoding_rs::UTF_16BE.decode(b).0.into_owned()
            }
        }
    }

    /// 编码（不写 BOM）。注意：encoding_rs 的 UTF-16 编码器是伪编码器（输出 UTF-8），
    /// 必须手写 UTF-16 字节。
    pub fn encode(self, s: &str) -> Vec<u8> {
        match self {
            Encoding::Utf8 => s.as_bytes().to_vec(),
            Encoding::Gbk => encoding_rs::GBK.encode(s).0.into_owned(),
            Encoding::Utf16Le => s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect(),
            Encoding::Utf16Be => s.encode_utf16().flat_map(|u| u.to_be_bytes()).collect(),
        }
    }

    /// 该编码的 BOM 字节（保存时保留原 BOM 用）
    pub fn bom_bytes(self) -> Option<&'static [u8]> {
        match self {
            Encoding::Utf8 => Some(&[0xEF, 0xBB, 0xBF]),
            Encoding::Gbk => None,
            Encoding::Utf16Le => Some(&[0xFF, 0xFE]),
            Encoding::Utf16Be => Some(&[0xFE, 0xFF]),
        }
    }
}

/// 支持的五种格式
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Plain,
    Markdown,
    Json,
    Log,
    Sql,
}

impl Format {
    pub fn name(self) -> &'static str {
        match self {
            Format::Plain => "纯文本",
            Format::Markdown => "Markdown",
            Format::Json => "JSON",
            Format::Log => "Log",
            Format::Sql => "SQL",
        }
    }
}

/// 按扩展名识别格式
pub fn detect(path: Option<&Path>) -> Format {
    let ext = path
        .and_then(|p| p.extension())
        .map(|e| e.to_string_lossy().to_ascii_lowercase());
    match ext.as_deref() {
        Some("md" | "markdown") => Format::Markdown,
        Some("json" | "jsonc") => Format::Json,
        Some("log") => Format::Log,
        Some("sql") => Format::Sql,
        _ => Format::Plain,
    }
}

/// 配色（深色/浅色两套）
#[derive(Clone, Copy)]
pub struct Palette {
    pub default: Rgb,
    pub string: Rgb,
    pub number: Rgb,
    pub key: Rgb,
    pub keyword: Rgb,
    pub punct: Rgb,
    pub comment: Rgb,
    pub func: Rgb,
    pub md_heading: Rgb,
    pub md_code: Rgb,
    pub md_quote: Rgb,
    pub md_list: Rgb,
    pub md_link: Rgb,
    pub log_error: Rgb,
    pub log_warn: Rgb,
    pub log_info: Rgb,
    pub log_debug: Rgb,
    pub log_trace: Rgb,
    pub log_time: Rgb,
}

impl Palette {
    pub fn dark() -> Self {
        Self {
            default: rgb(0xd4, 0xd4, 0xd4),
            string: rgb(0xce, 0x91, 0x78),
            number: rgb(0xb5, 0xce, 0xa8),
            key: rgb(0x9c, 0xdc, 0xfe),
            keyword: rgb(0x56, 0x9c, 0xd6),
            punct: rgb(0x80, 0x80, 0x80),
            comment: rgb(0x6a, 0x99, 0x55),
            func: rgb(0xdc, 0xdc, 0xaa),
            md_heading: rgb(0x4e, 0xc9, 0xb0),
            md_code: rgb(0xce, 0x91, 0x78),
            md_quote: rgb(0x6a, 0x99, 0x55),
            md_list: rgb(0xdc, 0xdc, 0xaa),
            md_link: rgb(0x4f, 0xa9, 0xff),
            log_error: rgb(0xf1, 0x4c, 0x4c),
            log_warn: rgb(0xcc, 0xa7, 0x00),
            log_info: rgb(0x4e, 0xc9, 0xb0),
            log_debug: rgb(0x56, 0x9c, 0xd6),
            log_trace: rgb(0x80, 0x80, 0x80),
            log_time: rgb(0x6a, 0x99, 0x55),
        }
    }
    pub fn light() -> Self {
        Self {
            default: rgb(0x1f, 0x1f, 0x1f),
            string: rgb(0xa3, 0x15, 0x15),
            number: rgb(0x09, 0x86, 0x58),
            key: rgb(0x04, 0x51, 0xa5),
            keyword: rgb(0x00, 0x00, 0xff),
            punct: rgb(0x50, 0x50, 0x50),
            comment: rgb(0x00, 0x80, 0x00),
            func: rgb(0x79, 0x5e, 0x26),
            md_heading: rgb(0x0f, 0x7f, 0x9b),
            md_code: rgb(0xa3, 0x15, 0x15),
            md_quote: rgb(0x00, 0x80, 0x00),
            md_list: rgb(0x79, 0x5e, 0x26),
            md_link: rgb(0x0b, 0x61, 0xc4),
            log_error: rgb(0xc6, 0x28, 0x28),
            log_warn: rgb(0x9e, 0x6a, 0x03),
            log_info: rgb(0x00, 0x69, 0x5c),
            log_debug: rgb(0x15, 0x65, 0xc0),
            log_trace: rgb(0x75, 0x75, 0x75),
            log_time: rgb(0x00, 0x69, 0x5c),
        }
    }
    pub fn by_dark(dark: bool) -> Self {
        if dark { Self::dark() } else { Self::light() }
    }
}

/// 高亮片段：范围 + 颜色 + 斜体
#[derive(Clone, Debug)]
pub struct Span {
    pub range: Range<usize>,
    pub color: Rgb,
    pub italics: bool,
}

fn span(range: Range<usize>, color: Rgb) -> Span {
    Span { range, color, italics: false }
}

fn is_alnum(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

// ---------- JSON 分词（按行，无跨行状态） ----------

pub fn json_tokens(line: &str, p: &Palette) -> Vec<Span> {
    let b = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < b.len() {
        let c = b[i];
        match c {
            b'"' => {
                // 字符串（含转义）
                let mut j = i + 1;
                while j < b.len() {
                    if b[j] == b'\\' {
                        j += 2;
                    } else if b[j] == b'"' {
                        j += 1;
                        break;
                    } else {
                        j += 1;
                    }
                }
                // 字符串后紧跟冒号 → 键
                let after = j;
                let mut k = after;
                while k < b.len() && (b[k] == b' ' || b[k] == b'\t') {
                    k += 1;
                }
                let is_key = k < b.len() && b[k] == b':';
                let color = if is_key { p.key } else { p.string };
                out.push(span(i..j, color));
                i = j;
            }
            b'-' | b'0'..=b'9' => {
                let mut j = i;
                while j < b.len() && (b[j].is_ascii_digit() || matches!(b[j], b'-' | b'+' | b'.' | b'e' | b'E')) {
                    j += 1;
                }
                out.push(span(i..j, p.number));
                i = j;
            }
            b't' | b'f' | b'n' => {
                let mut matched = false;
                for kw in ["true", "false", "null"] {
                    if line[i..].starts_with(kw)
                        && (i + kw.len() >= b.len() || !is_alnum(b[i + kw.len()]))
                    {
                        out.push(span(i..i + kw.len(), p.keyword));
                        i += kw.len();
                        matched = true;
                        break;
                    }
                }
                if !matched {
                    i += 1;
                }
            }
            b'{' | b'}' | b'[' | b']' | b':' | b',' => {
                out.push(span(i..i + 1, p.punct));
                i += 1;
            }
            _ => i += 1,
        }
    }
    out
}

// ---------- Markdown 分词（按行，无跨行状态） ----------

pub fn md_tokens(line: &str, p: &Palette) -> Vec<Span> {
    let b = line.as_bytes();
    if b.is_empty() {
        return Vec::new();
    }
    // 标题
    let mut hs = 0usize;
    while hs < b.len() && b[hs] == b'#' {
        hs += 1;
    }
    if hs >= 1 && hs <= 6 && hs < b.len() && b[hs] == b' ' {
        return vec![span(0..line.len(), p.md_heading)];
    }
    // 代码围栏
    if line.starts_with("```") {
        return vec![span(0..line.len(), p.md_code)];
    }
    // 引用
    if line.starts_with('>') {
        let mut s = span(0..line.len(), p.md_quote);
        s.italics = true;
        return vec![s];
    }
    // 列表 / 分隔线
    if line.starts_with("- ") || line.starts_with("* ") || line.starts_with("+ ") {
        return vec![span(0..2, p.md_list)];
    }
    if line.starts_with("---") || line.starts_with("===") {
        return vec![span(0..line.len(), p.md_code)];
    }
    if b.len() >= 2 && b[0].is_ascii_digit() && b[1] == b'.' {
        return vec![span(0..2, p.md_list)];
    }
    // 行内：`code`、**bold**、*italic*、[link](url)
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < b.len() {
        // 跳过完整的多字节字符，保证 i 始终在字符边界上
        if b[i] >= 0x80 {
            i += 1;
            while i < b.len() && (b[i] & 0xC0) == 0x80 {
                i += 1;
            }
            continue;
        }
        if b[i] == b'`' {
            let mut j = i + 1;
            while j < b.len() && b[j] != b'`' {
                j += 1;
            }
            if j < b.len() {
                out.push(span(i..j + 1, p.md_code));
                i = j + 1;
            } else {
                out.push(span(i..j, p.md_code));
                break;
            }
        } else if line[i..].starts_with("**") {
            match line[i + 2..].find("**") {
                Some(rel) => {
                    let end = i + 2 + rel + 2;
                    out.push(span(i..end, p.md_heading));
                    i = end;
                }
                None => i += 1,
            }
        } else if b[i] == b'*' || b[i] == b'_' {
            let ch = b[i];
            let mut j = i + 1;
            while j < b.len() && b[j] != ch {
                j += 1;
            }
            if j < b.len() && j > i + 1 {
                let mut s = span(i..j + 1, p.default);
                s.italics = true;
                out.push(s);
                i = j + 1;
            } else {
                i += 1;
            }
        } else if b[i] == b'[' {
            if let Some(close) = line[i..].find("](") {
                if let Some(end) = line[i + close..].find(')') {
                    let end = i + close + end + 1;
                    out.push(span(i..end, p.md_link));
                    i = end;
                    continue;
                }
            }
            i += 1;
        } else {
            i += 1;
        }
    }
    out
}

// ---------- Log 分词（按行） ----------

pub fn log_tokens(line: &str, p: &Palette) -> Vec<Span> {
    let b = line.as_bytes();
    let mut out = Vec::new();
    // 时间戳：[...] 或 ISO/空格日期开头
    if b.len() >= 1 && b[0] == b'[' {
        if let Some(close) = line.find(']') {
            out.push(span(0..close + 1, p.log_time));
        }
    } else if b.len() >= 19 {
        let head = &line[..19];
        let digits = |s: &str, a: usize, c: usize| {
            s[a..a + c].bytes().all(|x| x.is_ascii_digit())
        };
        let iso = b[4] == b'-' && b[7] == b'-' && (b[10] == b'T' || b[10] == b' ') && b[13] == b':'
            && b[16] == b':'
            && digits(head, 0, 4)
            && digits(head, 5, 2)
            && digits(head, 8, 2)
            && digits(head, 11, 2)
            && digits(head, 14, 2)
            && digits(head, 17, 2);
        if iso {
            out.push(span(0..19, p.log_time));
        }
    }
    // 级别关键字（大小写不敏感、词边界）
    let lower = line.to_ascii_lowercase();
    for (kw, color) in [
        ("fatal", p.log_error),
        ("error", p.log_error),
        ("err", p.log_error),
        ("warn", p.log_warn),
        ("warning", p.log_warn),
        ("info", p.log_info),
        ("debug", p.log_debug),
        ("trace", p.log_trace),
    ] {
        if let Some(rel) = lower.find(kw) {
            let start = rel;
            let end = rel + kw.len();
            let before_ok = start == 0 || !is_alnum(b[start - 1]);
            let after_ok = end >= b.len() || !is_alnum(b[end]);
            if before_ok && after_ok {
                out.push(span(start..end, color));
                break;
            }
        }
    }
    out
}

// ---------- SQL 分词（按行） ----------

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
    matches!(lower, "join" | "inner" | "left" | "right" | "full" | "outer" | "cross" | "natural")
}

pub fn sql_tokens(line: &str, p: &Palette) -> Vec<Span> {
    let b = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < b.len() {
        let c = b[i];
        // 行注释 -- 或 #
        if (c == b'-' && i + 1 < b.len() && b[i + 1] == b'-') || c == b'#' {
            out.push(span(i..line.len(), p.comment));
            break;
        }
        // 块注释 /* */
        if c == b'/' && i + 1 < b.len() && b[i + 1] == b'*' {
            let mut end = line.len();
            let mut j = i + 2;
            while j + 1 < b.len() {
                if b[j] == b'*' && b[j + 1] == b'/' {
                    end = j + 2;
                    break;
                }
                j += 1;
            }
            out.push(span(i..end, p.comment));
            i = end;
            continue;
        }
        // 单引号字符串（'' 转义）
        if c == b'\'' {
            let mut j = i + 1;
            while j < b.len() {
                if b[j] == b'\'' {
                    if j + 1 < b.len() && b[j + 1] == b'\'' {
                        j += 2;
                        continue;
                    }
                    j += 1;
                    break;
                }
                j += 1;
            }
            out.push(span(i..j.min(line.len()), p.string));
            i = j;
            continue;
        }
        // 双引号 / 反引号标识符
        if c == b'"' || c == b'`' {
            let q = c;
            let mut j = i + 1;
            while j < b.len() {
                if b[j] == q {
                    if j + 1 < b.len() && b[j + 1] == q {
                        j += 2;
                        continue;
                    }
                    j += 1;
                    break;
                }
                j += 1;
            }
            out.push(span(i..j.min(line.len()), p.string));
            i = j;
            continue;
        }
        // 数字（含负数）
        if c.is_ascii_digit() || (c == b'-' && i + 1 < b.len() && b[i + 1].is_ascii_digit()) {
            let mut j = i + usize::from(c == b'-');
            while j < b.len()
                && (b[j].is_ascii_digit()
                    || b[j] == b'.'
                    || b[j] == b'e'
                    || b[j] == b'E'
                    || b[j] == b'-'
                    || b[j] == b'+')
            {
                j += 1;
            }
            out.push(span(i..j, p.number));
            i = j;
            continue;
        }
        // 单词：关键字 / 函数调用 / 标识符
        if c.is_ascii_alphabetic() || c == b'_' || c == b'$' {
            let mut j = i;
            while j < b.len()
                && (b[j].is_ascii_alphanumeric() || b[j] == b'_' || b[j] == b'$' || b[j] == b'.')
            {
                j += 1;
            }
            let word = &line[i..j];
            let lower = word.to_ascii_lowercase();
            let color = if is_sql_kw(&lower) {
                p.keyword
            } else if j < b.len() && b[j] == b'(' {
                p.func
            } else {
                p.default
            };
            out.push(span(i..j, color));
            i = j;
            continue;
        }
        i += 1;
    }
    out
}

/// Scintilla 容器样式编号（CrabPad v2 使用）
#[allow(dead_code)]
pub mod styles {
    pub const DEFAULT: u8 = 0;
    pub const STRING: u8 = 1;
    pub const NUMBER: u8 = 2;
    pub const KEY: u8 = 3;
    pub const KEYWORD: u8 = 4;
    pub const PUNCT: u8 = 5;
    pub const COMMENT: u8 = 6;
    pub const FUNC: u8 = 7;
    pub const MD_HEADING: u8 = 8;
    pub const MD_CODE: u8 = 9;
    pub const MD_QUOTE: u8 = 10;
    pub const MD_LIST: u8 = 11;
    pub const MD_LINK: u8 = 12;
    pub const LOG_ERROR: u8 = 13;
    pub const LOG_WARN: u8 = 14;
    pub const LOG_INFO: u8 = 15;
    pub const LOG_DEBUG: u8 = 16;
    pub const LOG_TRACE: u8 = 17;
    pub const LOG_TIME: u8 = 18;
}

/// 把一行文本按格式转成 Scintilla 样式区间（容器词法用）
pub fn style_spans(line: &str, fmt: Format, dark: bool) -> Vec<(std::ops::Range<usize>, u8)> {
    use styles::*;
    let p = Palette::by_dark(dark);
    let spans: Vec<Span> = match fmt {
        Format::Plain => Vec::new(),
        Format::Json => json_tokens(line, &p),
        Format::Markdown => md_tokens(line, &p),
        Format::Log => log_tokens(line, &p),
        Format::Sql => sql_tokens(line, &p),
    };
    let id = |c: Rgb| -> Option<u8> {
        Some(if c == p.string {
            STRING
        } else if c == p.number {
            NUMBER
        } else if c == p.key {
            KEY
        } else if c == p.keyword {
            KEYWORD
        } else if c == p.punct {
            PUNCT
        } else if c == p.comment {
            COMMENT
        } else if c == p.func {
            FUNC
        } else if c == p.md_heading {
            MD_HEADING
        } else if c == p.md_code {
            MD_CODE
        } else if c == p.md_quote {
            MD_QUOTE
        } else if c == p.md_list {
            MD_LIST
        } else if c == p.md_link {
            MD_LINK
        } else if c == p.log_error {
            LOG_ERROR
        } else if c == p.log_warn {
            LOG_WARN
        } else if c == p.log_info {
            LOG_INFO
        } else if c == p.log_debug {
            LOG_DEBUG
        } else if c == p.log_trace {
            LOG_TRACE
        } else if c == p.log_time {
            LOG_TIME
        } else {
            return None;
        })
    };
    spans.into_iter().filter_map(|s| id(s.color).map(|sid| (s.range, sid))).collect()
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
    let v: serde_json::Value = serde_json::from_str(text.trim())
        .map_err(|e| format!("JSON 语法错误: {e}"))?;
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
            JTok::Str(s) | JTok::Num(s) | JTok::Lit(s)
            | JTok::LineComment(s) | JTok::BlockComment(s) => s.clone(),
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
                        None => return Err(format!("JSON 语法错误: 字符串未闭合（偏移 {start}）")),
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
                    toks.push(JTok::LineComment(text[start..i].to_string()));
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
                while i < b.len() && matches!(b[i], b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-') {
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
    /// 语法：{ (成员 (, 成员)*)? ,? }——尾随逗号容忍并消除（规范重发）。
    /// 注释归属：开括号/分隔逗号后的注释为成员前导（独立行）；
    /// 成员值后的注释为行内（跟值同行）；闭括号前的注释为容器尾注（独立行）。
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
/// 输出前将剥离注释/尾随逗号的重组文本过 serde 校验（数字/字面量兜底）。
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

/// 当前输出行的字节数（换行后为 0）；顶层逗号续行对齐列计算用。
/// 子句关键字均为 ASCII（字节数 = 显示列数），中文项出现在对齐基准之后不影响。
fn sql_line_len(out: &str) -> usize {
    out.len() - out.rfind('\n').map_or(0, |p| p + 1)
}

/// 判定当前位置的 '(' 是否开启子查询：跨空白与嵌套 '(' 后首词为 select/with。
/// 值列表（VALUES/IN (1,2)）、函数实参（count(a,b)）、列清单（t(a,b)）不命中 → 豁免不拆行。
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

/// 轻量 SQL 美化：关键字大写、顶层子句换行、括号缩进、顶层逗号分行；
/// 字符串/注释/引号标识符原样保留。不解析语义，复杂语句结果可能不完美，但安全可逆。
/// 缩进规则（2026-09-01）：
/// - 顶层逗号续行对齐到子句关键字后首项所在列（SELECT a,⏎       b；GROUP BY a,⏎         b）
/// - AND/OR/ON 连接词换行后缩进一级（depth+1，2 空格）
/// - BY/INTO 跟随词不换行（INSERT INTO 保持同一行）
pub fn format_sql(text: &str) -> Result<String, String> {
    if text.trim().is_empty() {
        return Ok(String::new());
    }
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len() + 64);
    let mut depth: usize = 0;
    let mut at_line_start = true;
    let mut pending_space = false;
    let mut last_word = String::new(); // 小写，用于 JOIN 修饰符判断
    // 顶层逗号续行的对齐列（发出子句关键字时刷新；None = 无关键字上下文，兜底缩进 2）
    let mut align_col: Option<usize> = None;
    // 括号结构感知（子查询多级缩进）：kinds[k] = 第 k 层括号是否子查询
    // （true = 括号内子句换行缩进/逗号续行；false = 值列表·函数实参等豁免）。
    // 跟随式（2026-09-01 定稿）：'(' 跟随前词不换行，')' 就地跟随不独占一行
    let mut kinds: Vec<bool> = Vec::new();
    // 进括号前的外层对齐列快照（')' 恢复，防内层子句覆盖外层逗号对齐）
    let mut align_stack: Vec<Option<usize>> = Vec::new();
    // CASE 块深度计数：>0 时处于 CASE 块内——WHEN/ELSE 换行缩进一级、END 回退，
    // 普通子句换行抑制（THEN/ELSE 表达式里的 FROM/WHERE 不换行；子查询括号内
    // 因深度增加自动解除抑制）
    let mut case_depth: usize = 0;
    // 各层 CASE 头快照：(括号 depth, 对齐列)。WHEN/ELSE/END 按列对齐 CASE 后首词；
    // 子句抑制只在「当前括号深度 == CASE 开启深度」时生效（进子查询即恢复断行）
    let mut case_stack: Vec<(usize, usize)> = Vec::new();
    // 刚发出子查询 '('（其间只允许空白/注释）：首个 SELECT 跟随括号不换行
    let mut after_open_paren = false;
    let mut i = 0usize;

    let push_indent = |out: &mut String, depth: usize| {
        for _ in 0..depth {
            out.push_str("  ");
        }
    };

    while i < b.len() {
        let c = b[i];
        // 非 ASCII 字符（瀚高/神通等国产库允许裸中文标识符）：连续非 ASCII 及后随的
        // 标识符字符（字母/数字/_/$/.，与下方单词分支的字符集一致）整体按切片拷贝。
        // 修复（2026-09-01）：此前落入标点兜底分支逐字节 `as char`，UTF-8 多字节
        // 序列被拆成 Latin-1 乱码（"用" → "ç\x94¨"）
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
            at_line_start = false; // 与单词分支一致：已输出内容，后续子句可换行
            pending_space = true;
            i = j;
            continue;
        }
        // 行注释 -- 或 #
        if (c == b'-' && i + 1 < b.len() && b[i + 1] == b'-') || c == b'#' {
            if pending_space && !out.is_empty() && !out.ends_with('\n') {
                out.push(' ');
            }
            let end = text[i..]
                .find('\n')
                .map(|p| i + p)
                .unwrap_or(text.len());
            out.push_str(&text[i..end]);
            // 注释止于行尾（原文带换行）→ 注释独占一行，后续子句必须另起一行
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
        // 单引号字符串（'' 转义，允许跨行）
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
        // 双引号 / 反引号标识符（支持 "" 与 `` 转义）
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
        // 空白：压缩为待定空格（行首或已推对齐缩进——顶层逗号续行刚缩进过——时不累积）
        if c.is_ascii_whitespace() {
            pending_space = !at_line_start && !out.ends_with(' ');
            i += 1;
            continue;
        }
        // 单词 / 数字（含 . 与 $）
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
            // 跟随词（by/into）保持在引导子句同一行；连接词（and/or/on）换行后缩进一级
            let follower = matches!(lower.as_str(), "by" | "into");
            let connector = matches!(lower.as_str(), "and" | "or" | "on");
            // CASE 块：WHEN/ELSE 换行缩进一级（随当前括号深度），END 换行回退与 CASE 平齐；
            // 块内普通子句换行抑制（THEN/ELSE 表达式里的 FROM/WHERE 不换行）
            let in_case = case_depth > 0;
            let is_case_head = lower == "case";
            let is_when_else = matches!(lower.as_str(), "when" | "else");
            let is_end = lower == "end";
            if is_case_head {
                case_depth += 1;
                case_stack.push((depth, align_col.unwrap_or(depth * 2 + 2)));
            }
            // CASE 块内子句抑制判定：仅当前括号深度与 CASE 开启深度相同（子查询括号
            // 内深度更大，恢复断行——IN (SELECT ... FROM) 的 FROM 正常换行缩进）
            let case_suppress = in_case
                && case_stack.last().is_some_and(|&(d, _)| d == depth);
            // 首个 WHEN 跟随 CASE 同行；后续 WHEN/ELSE/END 断行按 CASE 对齐列
            let lead_when = is_when_else && last_word == "case";
            // 子句/连接词判定：CASE 块内不触发普通换行
            let trigger = if is_join_word(&lower) {
                !is_join_word(&last_word)
            } else {
                is_sql_clause(&lower)
            };
            let clause_start =
                !case_suppress && !is_end && is_kw && !follower && trigger && !at_line_start;
            // 子查询跟随式：'(' 后的首个 SELECT 不换行（跟随括号），后续子句正常断行
            let lead_select = after_open_paren && lower == "select";
            let clause_start = clause_start && !lead_select;
            let case_break = in_case && (is_when_else || is_end) && !at_line_start && !lead_when;
            if after_open_paren && !lead_select {
                // '(', 首词非 SELECT（WITH 等）也解除跟随态
                after_open_paren = false;
            }
            if clause_start || case_break {
                out.push('\n');
                at_line_start = true;
                pending_space = false;
            }
            if at_line_start {
                // 连接词（AND/OR/ON）缩进一级；WHEN/ELSE/END 按所属 CASE 头的对齐列
                // 平铺（SELECT 列表内 CASE 的 WHEN 对齐 CASE 后首词）；
                // CASE 块内的子查询括号（depth 已大于 CASE 开启深度）子句再叠一级——
                // WHEN 分支表达式内的 FROM 比子查询常态更深一层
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
            // END 出栈时机：换行与对齐取列之后（上面的 case_stack 读取所属 CASE 头）
            if is_end && in_case {
                case_depth -= 1;
                case_stack.pop();
            }
            // 子句头发出前的行内长度（对齐列计算：子句头宽 = 发出后差值）
            let head_start = sql_line_len(&out);
            if is_kw {
                out.push_str(&lower.to_uppercase());
            } else {
                out.push_str(word);
            }
            // 子句头（含 JOIN 修饰短语与 BY/INTO 跟随词）刷新逗号续行对齐列。
            // 顶层 = 绝对列（首项在本行末 +1）；子查询括号内 = 相对内容块对齐
            // （depth*2 缩进 + 子句头宽 + 1，外层前缀不计入——FROM (SELECT a,⏎
            // 续行对齐内容块 SELECT 后）；列表中段关键字（AS/DESC/IN 等）与
            // 连接词（AND/OR/ON，保留所属子句对齐）不刷新
            if is_kw && !connector && (trigger || follower || is_join_word(&lower)) {
                let col = if depth > 0 {
                    depth * 2 + (sql_line_len(&out) - head_start) + 1
                } else {
                    sql_line_len(&out) + 1
                };
                align_col = Some(col);
            }
            last_word = lower;
            // 函数调用：紧跟 '(' 不加空格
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
                // 括号分类（子查询 vs 豁免）：子查询清空对齐列（内层子句关键字将重设），
                // 外层值入栈待 ')' 恢复；豁免括号（值列表/函数实参/列清单）内容不分行。
                // 跟随式：'(' 跟随前词，内层首个子句关键字自行断行缩进
                let subq = opens_subquery(b, i);
                align_stack.push(align_col);
                if subq {
                    align_col = None;
                }
                kinds.push(subq);
                depth += 1;
                pending_space = false;
                after_open_paren = subq; // 子查询括号：首个 SELECT 跟随（豁免括号无子句词）
            }
            b')' => {
                kinds.pop();
                if let Some(saved) = align_stack.pop() {
                    align_col = saved;
                }
                depth = depth.saturating_sub(1);
                // 跟随式（2026-09-01 定稿）：')' 就地跟随不独占一行（后随 AS 别名/逗号续排）
                out.push(')');
                pending_space = true;
            }
            b',' => {
                // 顶层或子查询括号内：逗号续行（对齐所属子句关键字）；豁免括号（值列表/
                // 函数实参/列清单）保持行内
                if depth == 0 || kinds.last() == Some(&true) {
                    out.push_str(",\n");
                    // 续行对齐到子句关键字后首项（无关键字上下文兜底缩进 2）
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
                align_col = None; // 语句结束，新子句从零计列
            }
            b'-' => {
                // 负数：紧跟数字时不留空格
                if pending_space && !out.is_empty() && !out.ends_with('\n') {
                    out.push(' ');
                }
                out.push('-');
                pending_space = !(i + 1 < b.len() && b[i + 1].is_ascii_digit());
            }
            _ => {
                // 多字符运算符整体输出（修复：>= <= <> != || 等被逐字符拆成 "> ="）
                const EQ: u8 = b'=';
                let op: &str = if i + 1 < b.len() {
                    let (a, n) = (b[i], b[i + 1]);
                    if (a == b'>' || a == b'<' || a == b'!' || a == b'|') && n == EQ {
                        &text[i..i + 2]
                    } else if (a == b'<' && n == b'>') || (a == b'|' && n == b'|') || (a == b'&' && n == b'&') {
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

/// ATX 标题判定：≤3 空格缩进 + 1-6 个 `#` + 空格/制表符或行尾（CommonMark 子集）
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

/// 围栏标记判定（``` 开头，≤3 空格缩进）：返回反引号串长度
fn md_fence_ticks(line: &str) -> Option<usize> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return None;
    }
    let t = &line[indent..];
    let ticks = t.chars().take_while(|&c| c == '`').count();
    if ticks >= 3 { Some(ticks) } else { None }
}

/// 闭合围栏判定：≤3 空格缩进 + 去行尾空白后全为反引号（数量 ≥ 开栏数量）
fn md_is_closing_fence(line: &str, open_ticks: usize) -> bool {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return false;
    }
    let t = line[indent..].trim_end();
    let ticks = t.chars().take_while(|&c| c == '`').count();
    ticks >= open_ticks && ticks == t.len()
}

/// 行内代码切分：返回（是否代码段, 片段）序列。
/// n 连反引号开栏必须由下一个恰好 n 连反引号串闭栏（`` `x` `` 内可含单反引号）；
/// 未闭合的反引号按普通文本处理。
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
        // 向后找恰好 n 连的反引号串作闭合（更长/更短的串跳过继续找）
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
            None => {
                // 未闭合：该串留在文本段中，继续扫描其后（i 已越过本串）
            }
        }
    }
    if text_start < line.len() {
        segs.push((false, &line[text_start..]));
    }
    segs
}

/// 列表符统一：段首 `^(\s*)[-*+](\s+)` 的 `*`/`+` 替换为 `-`（缩进与后续空白原样）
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

/// 普通行整理：行内代码段逐字保留；文本段仅施加列表符统一（行首段）与行尾空白删除（行尾段）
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
            // 行尾文本段去尾部空白（代码段总以反引号结尾，不受影响）
            while out.ends_with(' ') || out.ends_with('\t') {
                out.pop();
            }
        }
    }
    out
}

/// 输出待定空行：连续 3 行及以上折叠为 1 行，1-2 行原样
fn flush_blanks(out: &mut Vec<String>, pending: &mut usize) {
    let n = if *pending >= 3 { 1 } else { *pending };
    for _ in 0..n {
        out.push(String::new());
    }
    *pending = 0;
}

/// 轻量 Markdown 整理（保守规则，不做语义解析；与 JSON/SQL 不同，无失败路径，返回 String）：
/// - 代码围栏（``` 围栏行与其间内容，含未闭合围栏到文件尾）与行内代码（`...`）逐字保留；
/// - ATX 标题（#..######）前保证恰好一个空行（标题为文件首个非空行时除外；标题后不强制空行）；
/// - 连续 3 行及以上空行折叠为 1 行（1-2 行空行原样保留）；
/// - 行首列表符 `-`/`*`/`+` 统一为 `-`（保留缩进；符号后须有空白）；
/// - 删除行尾空白（代码段内除外）；
/// - 行尾符跟随输入主导风格（CRLF 出现次数多于孤立 LF 用 CRLF，否则 LF）。
pub fn format_md(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let crlf = text.matches("\r\n").count();
    let lone_lf = text.matches('\n').count() - crlf;
    let eol = if crlf > lone_lf { "\r\n" } else { "\n" };

    // 统一 LF 处理；结尾换行先摘除 split 尾部空元素，输出时补回
    let norm = text.replace("\r\n", "\n");
    let ends_with_newline = norm.ends_with('\n');
    let mut lines: Vec<&str> = norm.split('\n').collect();
    if ends_with_newline {
        lines.pop();
    }

    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let mut pending_blanks = 0usize; // 围栏外待输出的连续空行数
    let mut in_fence = false;
    let mut fence_ticks = 0usize;
    let mut seen_content = false; // 是否已输出内容行（首个非空行标题豁免空行规则的依据）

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
            out.push(line.to_string()); // 围栏内容逐字保留（含空行）
            continue;
        }
        if line.trim().is_empty() {
            pending_blanks += 1;
            continue;
        }
        if md_is_atx_heading(line) && seen_content {
            pending_blanks = 1; // 标题前收敛为恰好一个空行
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

/// XML 语法事件（扫描阶段产物）
enum XmlEvent {
    /// 开始标签（tag 为归一后的完整串，如 `<a x="1">`；self_closing 为 `<a/>` 形态）
    Start { tag: String, name: String, self_closing: bool },
    /// 结束标签（tag 为归一后的 `</a>`）
    End { tag: String, name: String },
    /// 文本节点（标签间原样内容）
    Text(String),
    /// CDATA 节（`<![CDATA[...]]>` 原样）
    CData(String),
    /// 注释 / 处理指令 / DOCTYPE（原样整段）
    Misc(String),
}

/// 字节序列中查找 ASCII 子串（返回模式末尾后一位置；多字节内容字节值 ≥0x80 不与 ASCII 冲突）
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

/// XML 名字串校验（结束标签内容用）
fn valid_xml_name(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty() && is_xml_name_start(b[0]) && b[1..].iter().all(|&c| is_xml_name_char(c))
}

/// 标签内部（名字与 '>' 之间）空白归一：引号外空白串折叠单空格，引号内逐字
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

/// 词法扫描：文本 → 事件流。未闭合注释/CDATA/PI/DOCTYPE/标签/属性引号、
/// 非法标签名报中文错误。
fn scan_xml(text: &str) -> Result<Vec<XmlEvent>, String> {
    let b = text.as_bytes();
    let mut events = Vec::new();
    let mut i = 0usize;
    while i < b.len() {
        if b[i] != b'<' {
            // 文本节点：到下一个 '<'（多字节字节值 ≥0x80，不与 '<' 冲突，切片边界安全）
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
            // DOCTYPE：扫描到括号深度 0 的 '>'（内部子集 [..] 内允许出现标记文本）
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
            events.push(XmlEvent::End { tag: format!("</{name}>"), name: name.to_string() });
            i = j + 1;
        } else {
            // 开始标签：<name attrs...>（属性引号内的 '>' 不终止；`/>` 自闭合）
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
            events.push(XmlEvent::Start { tag, name, self_closing });
            i = k + 1;
        }
    }
    Ok(events)
}

/// 轻量 XML 美化：标签独立成行 + 深度缩进（2 空格）；属性间空白归一（引号内逐字）；
/// 纯文本元素（开标签+文本/CDATA+同名闭标签三连）单行内联；注释/PI/DOCTYPE/CDATA
/// 原样保留。选区片段友好：孤儿结束标签原样输出不报错；空栈起步无上下文重排。
/// 未闭合/不匹配结构报中文错误（与 format_sql 同风格）。不解析语义（DTD/命名空间不管）。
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
            XmlEvent::Start { tag, name, self_closing } => {
                if *self_closing {
                    push(stack.len(), tag);
                    i += 1;
                    continue;
                }
                // 紧邻同名结束标签：空元素内联 <a></a>
                if let Some(XmlEvent::End { tag: end_tag, name: end_name }) = events.get(i + 1) {
                    if end_name == name {
                        push(stack.len(), &format!("{tag}{end_tag}"));
                        i += 2;
                        continue;
                    }
                }
                // Start + 文本/CDATA + 同名 End 三连：文本元素单行内联
                if let (Some(mid), Some(XmlEvent::End { tag: end_tag, name: end_name })) =
                    (events.get(i + 1), events.get(i + 2))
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
            XmlEvent::End { tag, name } => {
                match stack.pop() {
                    Some(top) => {
                        if top != *name {
                            return Err(format!("XML 语法错误: 结束标签 </{name}> 与开始标签 <{top}> 不匹配"));
                        }
                        push(stack.len(), tag);
                    }
                    None => push(0, tag), // 选区片段孤儿结束标签：无上下文，原样输出
                }
            }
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
    fn detect_by_extension() {
        assert_eq!(detect(Some(Path::new("a.md"))), Format::Markdown);
        assert_eq!(detect(Some(Path::new("a.MARKDOWN"))), Format::Markdown);
        assert_eq!(detect(Some(Path::new("a.json"))), Format::Json);
        assert_eq!(detect(Some(Path::new("a.jsonc"))), Format::Json);
        assert_eq!(detect(Some(Path::new("a.log"))), Format::Log);
        assert_eq!(detect(Some(Path::new("a.SQL"))), Format::Sql);
        assert_eq!(detect(Some(Path::new("a.txt"))), Format::Plain);
        assert_eq!(detect(None), Format::Plain);
    }

    #[test]
    fn sql_tokens_keywords_strings_comments_funcs() {
        let p = Palette::dark();
        let line = "select count(*) from t where a = 'x' and b = -1 -- 注释";
        let spans = sql_tokens(line, &p);
        assert!(spans.iter().any(|s| &line[s.range.clone()] == "select" && s.color == p.keyword));
        assert!(spans.iter().any(|s| &line[s.range.clone()] == "count" && s.color == p.func), "函数应着色");
        assert!(spans.iter().any(|s| s.color == p.comment), "行注释应着色");
        assert!(spans.iter().any(|s| &line[s.range.clone()] == "'x'" && s.color == p.string), "字符串应着色");
        assert!(spans.iter().any(|s| &line[s.range.clone()] == "-1" && s.color == p.number), "数字应着色");
    }

    #[test]
    fn sql_format_basic() {
        assert_eq!(
            format_sql("select a,b from t where x=1").unwrap(),
            "SELECT a,\n       b\nFROM t\nWHERE x = 1"
        );
        assert_eq!(
            format_sql("SeLeCt 'from' as x").unwrap(),
            "SELECT 'from' AS x",
            "关键字大小写归一，字符串内容原样"
        );
    }

    #[test]
    fn sql_format_join_and_subquery() {
        assert_eq!(
            format_sql("select * from a left join b on a.id=b.id").unwrap(),
            "SELECT *\nFROM a\nLEFT JOIN b\n  ON a.id = b.id"
        );
        // FROM 子查询（跟随式）：'(' 跟随前词，内层子句换行缩进一级，')' 就地跟随别名
        assert_eq!(
            format_sql("select * from (select a from t) s").unwrap(),
            "SELECT *\nFROM (SELECT a\n  FROM t) s"
        );
        assert_eq!(
            format_sql("select id, name from users order by id desc limit 10").unwrap(),
            "SELECT id,\n       name\nFROM users\nORDER BY id DESC\nLIMIT 10"
        );
    }

    #[test]
    fn sql_format_comments_and_errors() {
        assert_eq!(
            format_sql("select 1 -- hi\nfrom t").unwrap(),
            "SELECT 1 -- hi\nFROM t",
            "行注释原样保留"
        );
        assert_eq!(
            format_sql("select /* 块\n注释 */ 1").unwrap(),
            "SELECT /* 块\n注释 */ 1"
        );
        assert!(format_sql("select 'abc").is_err(), "未闭合字符串应报错");
        assert!(format_sql("/* nope").is_err(), "未闭合注释应报错");
        assert_eq!(format_sql("   ").unwrap(), "", "纯空白返回空");
    }

    /// 缩进增强（2026-09-01 用户实测：格式化后全部顶格）：
    /// 顶层逗号续行对齐到子句关键字后首项；AND/OR/ON 连接词换行后缩进一级；
    /// BY/INTO 跟随词不换行（修复 INSERT INTO 被拆两行）。
    #[test]
    fn sql_format_indentation() {
        // GROUP BY / ORDER BY 逗号续行对齐到各自关键字后（9 列）
        assert_eq!(
            format_sql("select a,b,c from t group by a,b order by a desc,b asc").unwrap(),
            "SELECT a,\n       b,\n       c\nFROM t\nGROUP BY a,\n         b\nORDER BY a DESC,\n         b ASC"
        );
        // INSERT INTO 跟随词不换行；值列表括号不拆行（VALUES ( 后逗号保持行内）；
        // 函数调用紧跟 '(' 无空格
        assert_eq!(
            format_sql("insert into t(a,b) values(1,2)").unwrap(),
            "INSERT INTO t(a, b)\nVALUES(1, 2)"
        );
        // 分号后新语句对齐列重置（第二句 SELECT 从头计列）
        assert_eq!(
            format_sql("select a,b from t; select c from u").unwrap(),
            "SELECT a,\n       b\nFROM t;\nSELECT c\nFROM u"
        );
        // UNION 两侧子句各自顶格；多表 FROM 逗号也按 FROM 对齐
        assert_eq!(
            format_sql("select 1 union select 2").unwrap(),
            "SELECT 1\nUNION\nSELECT 2"
        );
        assert_eq!(
            format_sql("select * from a, b where x=1").unwrap(),
            "SELECT *\nFROM a,\n     b\nWHERE x = 1"
        );
    }

    /// 子查询跟随式缩进（2026-09-01 用户定稿：'(' 不独占一行）+ CASE WHEN 块缩进：
    /// - 子查询：'(' 跟随前词，内层子句换行缩进一级，')' 就地跟随（别名/AS 同行续排）
    /// - CASE：WHEN/ELSE 换行缩进一级（随当前深度），END 回退；块内普通子句换行抑制
    /// - 豁免括号（VALUES/IN 值列表、函数实参）保持行内不拆
    #[test]
    fn sql_format_subquery_nesting() {
        // 两级嵌套：深度逐级 +2，')' 就地跟随
        assert_eq!(
            format_sql("select * from (select * from (select a from t) x) y").unwrap(),
            "SELECT *\nFROM (SELECT *\n  FROM (SELECT a\n    FROM t) x) y"
        );
        // WHERE 表达式子查询（跟随式）+ 深度内 AND 缩进
        assert_eq!(
            format_sql("select a from t where a in (select b from u where c=1 and d=2)").unwrap(),
            "SELECT a\nFROM t\nWHERE a IN (SELECT b\n  FROM u\n  WHERE c = 1\n    AND d = 2)"
        );
        // 函数调用括号不拆（count( 无空格、括号内不换行）
        assert_eq!(
            format_sql("select count(*) from t group by a").unwrap(),
            "SELECT count(*)\nFROM t\nGROUP BY a"
        );
        // IN 值列表不拆行
        assert_eq!(
            format_sql("select a from t where a in (1,2,3)").unwrap(),
            "SELECT a\nFROM t\nWHERE a IN (1, 2, 3)"
        );
        // VALUES 值列表不拆行
        assert_eq!(
            format_sql("insert into t values(1,2)").unwrap(),
            "INSERT INTO t\nVALUES(1, 2)"
        );
        // 深度内逗号续行：对齐到深度内子句关键字后
        assert_eq!(
            format_sql("select * from (select a,b from t) s").unwrap(),
            "SELECT *\nFROM (SELECT a,\n         b\n  FROM t) s"
        );
        // CTE：AS ( 子查询跟随式；多个 CTE 逗号对齐 WITH 后
        assert_eq!(
            format_sql("with x as (select a from t), y as (select b from u) select * from x").unwrap(),
            "WITH x AS (SELECT a\n  FROM t),\n     y AS (SELECT b\n  FROM u)\nSELECT *\nFROM x"
        );
        // 括号前有行注释：下一词非 select（是注释）→ 豁免，不拆行（保守降级）
        assert_eq!(
            format_sql("select count(*) -- 总数\nfrom t").unwrap(),
            "SELECT count(*) -- 总数\nFROM t"
        );
    }

    /// CASE WHEN 块缩进（2026-09-01 用户实测未实现）：
    /// WHEN/ELSE 换行并缩进一级（随所在深度），END 回退与 CASE 对齐；
    /// CASE 块内不触发普通子句换行（FROM/WHERE 在 THEN 表达式里常见）。
    #[test]
    fn sql_format_case_when() {
        // 基本形态：SELECT 列表内的 CASE
        assert_eq!(
            format_sql("select case when a=1 then 'x' when a=2 then 'y' else 'z' end from t").unwrap(),
            "SELECT CASE WHEN a = 1 THEN 'x'\n       WHEN a = 2 THEN 'y'\n       ELSE 'z'\n       END\nFROM t"
        );
        // 用户样例：标量子查询（跟随式）+ AS 别名
        assert_eq!(
            format_sql("select (select max(id) from t) as mx from u").unwrap(),
            "SELECT (SELECT max(id)\n  FROM t) AS mx\nFROM u"
        );
        // CASE 嵌套子查询：THEN 内子查询跟随式缩进随深度
        assert_eq!(
            format_sql("select case when a in (select b from u) then 1 else 0 end from t").unwrap(),
            "SELECT CASE WHEN a IN (SELECT b\n    FROM u) THEN 1\n       ELSE 0\n       END\nFROM t"
        );
        // WHERE 内 CASE + 深度叠加（CASE 在子查询里再缩进一级）
        assert_eq!(
            format_sql("select a from t where a in (select case when b=1 then 2 end from u)").unwrap(),
            "SELECT a\nFROM t\nWHERE a IN (SELECT CASE WHEN b = 1 THEN 2\n         END\n  FROM u)"
        );
    }

    /// 冒烟事故回归（2026-08-30 用户实测）：>=/<=/<> 等多字符运算符被拆成 "> ="；
    /// 注释独占一行时其后子句未换行（注释与 SELECT 挤行）。
    #[test]
    fn sql_format_operators_and_standalone_comment() {
        // 多字符运算符：>= <= <> != = 等保持整体、两侧空格规则一致
        assert_eq!(
            format_sql("select * from t where a>=1 and b<>2 and c<=3 and d!=4").unwrap(),
            "SELECT *\nFROM t\nWHERE a >= 1\n  AND b <> 2\n  AND c <= 3\n  AND d != 4"
        );
        // 注释独占一行：后续子句必须另起一行
        assert_eq!(
            format_sql("-- 用户订单统计\nselect u.name from users u").unwrap(),
            "-- 用户订单统计\nSELECT u.name\nFROM users u"
        );
    }

    /// 冒烟事故回归（2026-09-01 用户实测）：裸中文标识符（瀚高/神通等国产库允许）
    /// 被逐字节 as char 拆成 Latin-1 乱码（"用" → "ç\x94¨"）；字符串/注释内中文一直正常，
    /// 因为它们按切片拷贝——只有标识符走标点兜底分支。
    #[test]
    fn sql_format_chinese_identifiers() {
        assert_eq!(
            format_sql("select 姓名,年龄 from 用户表 where 姓名='张三'").unwrap(),
            "SELECT 姓名,\n       年龄\nFROM 用户表\nWHERE 姓名 = '张三'"
        );
        // 中文别名 + 字符串内容原样
        assert_eq!(
            format_sql("select 姓名 as 名称 from t").unwrap(),
            "SELECT 姓名 AS 名称\nFROM t"
        );
        // 中文+数字混合标识符（列1 等）不被拆开
        assert_eq!(
            format_sql("select 列1 from t").unwrap(),
            "SELECT 列1\nFROM t"
        );
    }

    #[test]
    fn json_tokens_no_overlap_and_colors() {
        let p = Palette::dark();
        let line = r#"{"name": "crabpad", "n": 3.14, "ok": true, "arr": [1, 2]}"#;
        let spans = json_tokens(line, &p);
        // 端点检查：span 有序且不重叠（未着色字符可留缝，由 highlight_line 补默认色）
        assert_eq!(spans.first().unwrap().range.start, 0);
        for w in spans.windows(2) {
            assert!(
                w[0].range.end <= w[1].range.start,
                "span 不应重叠: {:?}",
                w
            );
        }
        assert!(spans.last().unwrap().range.end <= line.len());
        // 键与字符串颜色不同
        let key = spans.iter().find(|s| &line[s.range.clone()] == "\"name\"").unwrap();
        let val = spans.iter().find(|s| &line[s.range.clone()] == "\"crabpad\"").unwrap();
        assert_eq!(key.color, p.key);
        assert_eq!(val.color, p.string);
        // 3.14 数字与 true 关键字着色
        assert!(spans.iter().any(|s| &line[s.range.clone()] == "3.14" && s.color == p.number));
        assert!(spans.iter().any(|s| &line[s.range.clone()] == "true" && s.color == p.keyword));
    }

    #[test]
    fn md_tokens_basic() {
        let p = Palette::dark();
        let spans = md_tokens("# 标题", &p);
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].color, p.md_heading);
        let spans = md_tokens("普通 **加粗** 和 `代码`", &p);
        assert!(spans.iter().any(|s| s.color == p.md_heading), "应识别加粗");
        assert!(spans.iter().any(|s| s.color == p.md_code), "应识别行内代码");
    }

    #[test]
    fn log_tokens_level_and_time() {
        let p = Palette::dark();
        let line = "[2026-08-21 11:28:45] [ERROR] 连接失败 database timeout";
        let spans = log_tokens(line, &p);
        assert!(spans.iter().any(|s| s.color == p.log_time), "应识别时间戳");
        assert!(spans.iter().any(|s| s.color == p.log_error), "应识别 ERROR");
        // 大小写不敏感
        let spans2 = log_tokens("  warn: slow query", &p);
        assert!(spans2.iter().any(|s| s.color == p.log_warn));
    }

    #[test]
    fn json_validate_and_format() {
        assert!(validate_json(r#"{"a":1}"#).is_ok());
        assert!(validate_json(r#"{a:1}"#).is_err());
        let err = validate_json("{\n  \"a\": 1,\n}").unwrap_err();
        assert!(err.contains("行"), "错误信息应含行列: {err}");
        let pretty = format_json(r#"{"a":1,"b":[1,2]}"#).unwrap();
        assert!(pretty.contains('\n'));
        assert_eq!(minify_json("{\n  \"a\" : 1\n}").unwrap(), r#"{"a":1}"#);
        assert!(format_json("not json").is_err());
    }

    #[test]
    fn json_escape_unescape_roundtrip() {
        // 转义：压缩 + 外层引号 + 内部转义
        let escaped = escape_json(r#"{ "a": "x\"y" }"#).unwrap();
        assert_eq!(escaped, r#""{\"a\":\"x\\\"y\"}""#);
        // 去转义 = 转义的逆（roundtrip）
        assert_eq!(unescape_json(&escaped).unwrap(), r#"{"a":"x\"y"}"#);
        // 非法 JSON / 非字符串字面量 → 报错
        assert!(escape_json("not json").is_err());
        assert!(unescape_json(r#"{"a":1}"#).is_err());
        // 首尾空白容忍
        assert_eq!(unescape_json("  \"{\\\"a\\\":1}\"  ").unwrap(), r#"{"a":1}"#);
    }

    #[test]
    fn jsonc_format_matches_serde_pretty_when_no_comments() {
        // 无注释 JSONC 路径输出应与 serde pretty 逐字节一致（含空容器）
        let src = r#"{"a":[1,2,{"b":null}],"c":{},"d":[],"e":true,"f":"s"}"#;
        let expect =
            serde_json::to_string_pretty(&serde_json::from_str::<serde_json::Value>(src).unwrap())
                .unwrap();
        assert_eq!(format_jsonc(src).unwrap(), expect);
    }

    #[test]
    fn jsonc_format_keeps_comments_and_drops_trailing_commas() {
        let src = "{\n  // 名称\n  \"name\": \"crab\", /* 行内 */\n  \"list\": [\n    1, // 一\n    2, // 二\n  ], // 尾\n  \"obj\": { \"x\": true },\n}\n// 尾注\n";
        let out = format_json(src).unwrap();
        // 注释全保留（值前导/值后行内/容器尾注/文档级）
        assert!(out.contains("// 名称"), "{out}");
        assert!(out.contains("/* 行内 */"), "{out}");
        assert!(out.contains("// 一"), "{out}");
        assert!(out.contains("// 二"), "{out}");
        assert!(out.contains("// 尾\n"), "{out}");
        assert!(out.ends_with("// 尾注"), "{out}");
        // 尾随逗号消除：闭括号前不得再出现逗号
        assert!(!out.contains(",\n  ]"), "{out}");
        assert!(!out.contains(",\n}"), "{out}");
        // 缩进为 2 空格层级
        assert!(out.contains("\n  \"name\""), "{out}");
        assert!(out.contains("\n    1"), "{out}");
    }

    #[test]
    fn jsonc_string_slashes_not_treated_as_comments() {
        // 字符串内的 // 与 /* */ 不剥离
        let src = "{\n  // u\n  \"url\": \"http://x/*y*/z\", // r\n  \"re\": \"a//b\" // t\n}";
        let out = format_json(src).unwrap();
        assert!(out.contains("\"http://x/*y*/z\""), "{out}");
        assert!(out.contains("\"a//b\""), "{out}");
    }

    #[test]
    fn jsonc_minify_and_escape_tolerant() {
        // 压缩：剥注释与尾随逗号
        assert_eq!(
            minify_json("{\n  // c\n  \"a\": 1, /* b */ \"b\": [1, 2,],\n}\n").unwrap(),
            r#"{"a":1,"b":[1,2]}"#
        );
        // 转义随 minify 自动容错
        assert_eq!(escape_json("// c\n{\"a\":1}").unwrap(), r#""{\"a\":1}""#);
    }

    #[test]
    fn jsonc_syntax_errors() {
        assert!(format_json("{\"a\":1 \"b\":2}").is_err()); // 成员间缺逗号
        assert!(format_json("{\"a\":1,,}").is_err()); // 连续逗号
        assert!(format_json("{\"a\":\"b}").is_err()); // 字符串未闭合
        assert!(format_json("/* 未闭合").is_err()); // 块注释未闭合
        assert!(format_json("{\"a\":1} x").is_err()); // 值后多余内容
        assert!(format_json("{\"a\":truex}").is_err()); // 非法字面量（serde 兜底）
    }

    #[test]
    fn encoding_detect_bom_and_content() {
        // BOM 优先
        let (enc, bom) = Encoding::detect(&[0xEF, 0xBB, 0xBF, b'h', b'i']);
        assert_eq!(enc, Encoding::Utf8);
        assert!(bom);
        let (enc, bom) = Encoding::detect(&[0xFF, 0xFE, b'h', 0x00]);
        assert_eq!(enc, Encoding::Utf16Le);
        assert!(bom);
        let (enc, bom) = Encoding::detect(&[0xFE, 0xFF, 0x00, b'h']);
        assert_eq!(enc, Encoding::Utf16Be);
        assert!(bom);
        // 无 BOM：GBK 中文内容 → chardetng 识别
        let gbk = encoding_rs::GBK.encode("你好，世界 这是 GBK 编码").0.into_owned();
        let (enc, bom) = Encoding::detect(&gbk);
        assert_eq!(enc, Encoding::Gbk, "GBK 应被自动识别");
        assert!(!bom);
        assert_eq!(Encoding::Gbk.decode(&gbk), "你好，世界 这是 GBK 编码");
        // 无 BOM 的 UTF-8
        let (enc, _) = Encoding::detect("你好，UTF-8 文本".as_bytes());
        assert_eq!(enc, Encoding::Utf8);
        // 解码时剥离 BOM
        assert_eq!(Encoding::Utf16Le.decode(&[0xFF, 0xFE, b'a', 0x00, b'b', 0x00]), "ab");
    }

    #[test]
    fn encoding_roundtrip_all() {
        // 注：GBK 不含 emoji，往返测试用 GBK 可表示的字符
        let s = "CrabPad 测试 中文 GBK UTF-16 Hello";
        for e in [Encoding::Utf8, Encoding::Gbk, Encoding::Utf16Le, Encoding::Utf16Be] {
            assert_eq!(e.decode(&e.encode(s)), s, "{} 往返应一致", e.name());
        }
        assert_eq!(Encoding::Utf8.bom_bytes(), Some(&[0xEF, 0xBB, 0xBF][..]));
        assert_eq!(Encoding::Gbk.bom_bytes(), None);
    }

    #[test]
    fn md_format_heading_blank_lines() {
        // 文件首个非空行是标题：不插入空行
        assert_eq!(format_md("# 标题\n正文"), "# 标题\n正文");
        assert_eq!(format_md("\n\n\n\n# 标题"), "\n# 标题", "首个非空行前的 4 空行折叠为 1");
        // 标题前确保恰好一个空行（0/1/2/4 个空行都归一为 1）
        assert_eq!(format_md("正文\n# 标题"), "正文\n\n# 标题");
        assert_eq!(format_md("正文\n\n# 标题"), "正文\n\n# 标题");
        assert_eq!(format_md("正文\n\n\n# 标题"), "正文\n\n# 标题");
        assert_eq!(format_md("正文\n\n\n\n\n# 标题"), "正文\n\n# 标题");
        // 连续标题之间也保证一个空行；标题后不强制空行（正文紧跟合法）
        assert_eq!(format_md("# 甲\n# 乙"), "# 甲\n\n# 乙");
        assert_eq!(format_md("正文\n\n## 二级\n内容"), "正文\n\n## 二级\n内容");
        // 7 个 # 不是 ATX 标题，不触发空行规则
        assert_eq!(format_md("正文\n####### 伪标题"), "正文\n####### 伪标题");
    }

    #[test]
    fn md_format_bullet_unify() {
        assert_eq!(format_md("* 甲\n+ 乙\n- 丙"), "- 甲\n- 乙\n- 丙");
        // 缩进保留
        assert_eq!(format_md("  * 缩进\n    + 深层"), "  - 缩进\n    - 深层");
        // 符号后无空白不视为列表：加粗/斜体/分隔线不受影响
        assert_eq!(format_md("**加粗**"), "**加粗**");
        assert_eq!(format_md("*强调文本*"), "*强调文本*");
        assert_eq!(format_md("---"), "---");
    }

    #[test]
    fn md_format_fence_protection() {
        // 围栏内：列表符、行尾空白、连续空行全部逐字保留
        let src = "正文\n```\n* 星号   \n\n\n\n+ 加号\n```\n后续";
        assert_eq!(format_md(src), "正文\n```\n* 星号   \n\n\n\n+ 加号\n```\n后续");
        // 围栏内标题不触发空行规则
        assert_eq!(format_md("```\n# 标题\n```"), "```\n# 标题\n```");
        // 未闭合围栏：其后内容逐字保留
        assert_eq!(format_md("```\n* 未闭合   "), "```\n* 未闭合   ");
        // 四反引号围栏：内部三反引号行不构成闭合
        assert_eq!(format_md("````\n```\n````"), "````\n```\n````");
    }

    #[test]
    fn md_format_inline_code_protection() {
        // 行内代码内的列表符与行内空白原样；代码外的行尾空白删除
        assert_eq!(format_md("- `* 保留  ` 尾巴   "), "- `* 保留  ` 尾巴");
        // 成对双反引号内的单反引号
        assert_eq!(format_md("`` `代码` ``"), "`` `代码` ``");
        // 未闭合反引号按普通文本（行尾空白仍清理）
        assert_eq!(format_md("正文 `未闭合  "), "正文 `未闭合");
    }

    #[test]
    fn md_format_blank_collapse() {
        // 3+ 连续空行折叠为 1；1-2 行空行原样保留
        assert_eq!(format_md("甲\n乙"), "甲\n乙");
        assert_eq!(format_md("甲\n\n乙"), "甲\n\n乙");
        assert_eq!(format_md("甲\n\n\n乙"), "甲\n\n\n乙", "2 行空行应保留");
        assert_eq!(format_md("甲\n\n\n\n乙"), "甲\n\n乙");
        // 文件首尾的空行同样折叠
        assert_eq!(format_md("\n\n\n\n甲"), "\n甲");
        assert_eq!(format_md("甲\n\n\n\n"), "甲\n\n");
    }

    #[test]
    fn md_format_trailing_whitespace() {
        assert_eq!(format_md("普通行   \n下一行\t"), "普通行\n下一行");
        assert_eq!(format_md("  - 列表项  "), "  - 列表项");
        // 标题行的行尾空白也清理（标题判定在原文上做）
        assert_eq!(format_md("正文\n# 标题  "), "正文\n\n# 标题");
    }

    #[test]
    fn md_format_line_endings() {
        // CRLF 主导 → 输出 CRLF（含格式化新产生的空行）
        assert_eq!(format_md("正文\r\n# 标题"), "正文\r\n\r\n# 标题");
        // 孤立 LF 占多 → 输出 LF
        assert_eq!(format_md("正文\r\n乙\n丙\n"), "正文\n乙\n丙\n");
        // 纯 LF；无换行输入原样
        assert_eq!(format_md("* 甲\n+ 乙\n"), "- 甲\n- 乙\n");
        assert_eq!(format_md("* 单行"), "- 单行");
    }

    #[test]
    fn md_format_empty_and_idempotent() {
        assert_eq!(format_md(""), "");
        assert_eq!(format_md("\n"), "\n");
        // 幂等：整理一次的结果再整理不变
        let once = format_md("正文\n# 标题\n\n\n\n* 项   ");
        assert_eq!(format_md(&once), once);
    }

    #[test]
    fn xml_format_basic_and_attrs() {
        assert_eq!(format_xml("<a><b>x</b></a>").unwrap(), "<a>\n  <b>x</b>\n</a>");
        // 属性空白归一 + 引号内容原样 + 空元素内联
        assert_eq!(
            format_xml("<a  x=\"1\"   y='2  t' ></a>").unwrap(),
            "<a x=\"1\" y='2  t'></a>"
        );
        assert_eq!(format_xml("<a />").unwrap(), "<a/>");
        assert_eq!(format_xml("<a x=\"1\"/>").unwrap(), "<a x=\"1\"/>");
        // 声明独立行 + 中文文本元素内联原样
        assert_eq!(
            format_xml("<?xml version=\"1.0\"?><a>你好</a>").unwrap(),
            "<?xml version=\"1.0\"?>\n<a>你好</a>"
        );
        // 多层嵌套 + 已排版输入幂等
        let pretty = "<root>\n  <item id=\"1\">文本</item>\n</root>";
        assert_eq!(format_xml(pretty).unwrap(), pretty);
    }

    #[test]
    fn xml_format_misc_nodes_and_multiline_text() {
        // 注释独立行
        assert_eq!(
            format_xml("<a><!-- c --></a>").unwrap(),
            "<a>\n  <!-- c -->\n</a>"
        );
        // CDATA 元素内联、内容逐字
        assert_eq!(
            format_xml("<a><![CDATA[x<y]]></a>").unwrap(),
            "<a><![CDATA[x<y]]></a>"
        );
        // 混合内容：文本 trim 后独立成行
        assert_eq!(format_xml("<a><b>1</b> tail </a>").unwrap(), "<a>\n  <b>1</b>\n  tail\n</a>");
        // 多行文本元素：内联保留（trim 首尾，内部原样）
        assert_eq!(format_xml("<a>l1\nl2</a>").unwrap(), "<a>l1\nl2</a>");
        // DOCTYPE（含内部子集）原样独立行
        let dtd = "<!DOCTYPE a [<!ELEMENT a (#PCDATA)>]><a>x</a>";
        assert_eq!(format_xml(dtd).unwrap(), "<!DOCTYPE a [<!ELEMENT a (#PCDATA)>]>\n<a>x</a>");
        assert_eq!(format_xml("   ").unwrap(), "", "纯空白返回空");
    }

    #[test]
    fn xml_format_fragment_friendly() {
        // 选区片段：孤儿结束标签原样输出（不报错）
        assert_eq!(format_xml("</a>").unwrap(), "</a>");
        assert_eq!(format_xml("<b>x</b></a>").unwrap(), "<b>x</b>\n</a>");
        assert_eq!(format_xml("<a/><b/>").unwrap(), "<a/>\n<b/>");
        // 兄弟片段 + 标签间空白折叠
        assert_eq!(format_xml("<a>1</a>  <b>2</b>").unwrap(), "<a>1</a>\n<b>2</b>");
    }

    #[test]
    fn xml_format_errors() {
        assert!(format_xml("<a>").is_err(), "未闭合元素");
        assert!(format_xml("<a><b></a>").is_err(), "结束标签不匹配");
        assert!(format_xml("<a></b>").is_err(), "结束标签与栈顶不匹配");
        assert!(format_xml("<!-- x").is_err(), "未闭合注释");
        assert!(format_xml("<a><![CDATA[x</a>").is_err(), "未闭合 CDATA");
        assert!(format_xml("<a><?pi x</a>").is_err(), "未闭合 PI");
        assert!(format_xml("<3>").is_err(), "非法标签名");
        assert!(format_xml("<a x=\"1></a>").is_err(), "未闭合属性引号");
        // 错误信息中文化
        let err = format_xml("<a>").unwrap_err();
        assert!(err.contains("未闭合"), "错误信息应中文可读: {err}");
    }
}

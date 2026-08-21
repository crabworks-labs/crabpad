//! 语言层：格式识别、手写轻量分词高亮（JSON/Markdown/Log/SQL）、JSON 校验与格式化、SQL 格式化。
//! 刻意不引入语法引擎：纯字符扫描，启动零开销，老电脑友好。无 GUI 框架依赖。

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

    /// 编码（不写 BOM）。注意：encoding_rs 便捷 encode() 对 UTF-16 返回 UTF-8，
    /// 必须用 new_encoder() 拿真正的 UTF-16 字节。
    pub fn encode(self, s: &str) -> Vec<u8> {
        match self {
            Encoding::Utf8 => s.as_bytes().to_vec(),
            Encoding::Gbk => encoding_rs::GBK.encode(s).0.into_owned(),
            Encoding::Utf16Le => {
                let mut enc = encoding_rs::UTF_16LE.new_encoder();
                let mut buf = vec![0u8; s.len() * 2 + 32];
                let (_, _, written) = enc.encode_from_utf8(s, &mut buf, true);
                buf.truncate(written);
                buf
            }
            Encoding::Utf16Be => {
                let mut enc = encoding_rs::UTF_16BE.new_encoder();
                let mut buf = vec![0u8; s.len() * 2 + 32];
                let (_, _, written) = enc.encode_from_utf8(s, &mut buf, true);
                buf.truncate(written);
                buf
            }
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
        Some("json") => Format::Json,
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

/// 顶层换行的子句关键字
fn is_sql_clause(lower: &str) -> bool {
    matches!(
        lower,
        "select" | "from" | "where" | "group" | "having" | "order" | "limit" | "offset"
            | "union" | "except" | "intersect" | "set" | "values" | "insert" | "update"
            | "delete" | "into" | "returning" | "with" | "create" | "alter" | "drop"
            | "begin" | "commit" | "rollback" | "case" | "when" | "then" | "else" | "end"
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
    let v: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("JSON 语法错误: {e}"))?;
    serde_json::to_string_pretty(&v).map_err(|e| format!("格式化失败: {e}"))
}

pub fn minify_json(text: &str) -> Result<String, String> {
    let v: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("JSON 语法错误: {e}"))?;
    serde_json::to_string(&v).map_err(|e| format!("压缩失败: {e}"))
}

// ---------- SQL 格式化（轻量美化） ----------

/// 轻量 SQL 美化：关键字大写、顶层子句换行、括号缩进、顶层逗号分行；
/// 字符串/注释/引号标识符原样保留。不解析语义，复杂语句结果可能不完美，但安全可逆。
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
    let mut i = 0usize;

    let push_indent = |out: &mut String, depth: usize| {
        for _ in 0..depth {
            out.push_str("  ");
        }
    };

    while i < b.len() {
        let c = b[i];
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
            pending_space = true;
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
        // 空白：压缩为待定空格
        if c.is_ascii_whitespace() {
            pending_space = !at_line_start;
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
            // 顶层子句 / JOIN 短语开头 → 换行（JOIN 紧跟修饰符时不换行）
            let trigger = if is_join_word(&lower) {
                !is_join_word(&last_word)
            } else {
                is_sql_clause(&lower)
            };
            let clause_start = is_kw && depth == 0 && trigger && !at_line_start;
            if clause_start {
                out.push('\n');
                at_line_start = true;
                pending_space = false;
            }
            if at_line_start {
                push_indent(&mut out, depth);
                at_line_start = false;
            } else if pending_space && !out.is_empty() && !out.ends_with('\n') {
                out.push(' ');
            }
            if is_kw {
                out.push_str(&lower.to_uppercase());
            } else {
                out.push_str(word);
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
                depth += 1;
                pending_space = false;
            }
            b')' => {
                out.push(')');
                depth = depth.saturating_sub(1);
                pending_space = true;
            }
            b',' => {
                if depth == 0 {
                    out.push_str(",\n");
                    at_line_start = true;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_by_extension() {
        assert_eq!(detect(Some(Path::new("a.md"))), Format::Markdown);
        assert_eq!(detect(Some(Path::new("a.MARKDOWN"))), Format::Markdown);
        assert_eq!(detect(Some(Path::new("a.json"))), Format::Json);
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
            "SELECT a,\nb\nFROM t\nWHERE x = 1"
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
            "SELECT *\nFROM a\nLEFT JOIN b\nON a.id = b.id"
        );
        assert_eq!(
            format_sql("select * from (select a from t) s").unwrap(),
            "SELECT *\nFROM (SELECT a FROM t) s",
            "子查询括号内不换行"
        );
        assert_eq!(
            format_sql("select id, name from users order by id desc limit 10").unwrap(),
            "SELECT id,\nname\nFROM users\nORDER BY id DESC\nLIMIT 10"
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
}

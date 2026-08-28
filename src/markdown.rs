//! Markdown 解析层：md 文本 -> 块级 AST + 行内 span。零 GUI 依赖，可独立单测。
//! 语法：标题/段落/围栏代码/引用(嵌套)/有序无序列表(嵌套/任务)/GFM 表格/分隔线/链接/图片/脚注。
//! 每个块记录 0 起始源行号（供预览任务回写定位）。

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    None,
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListItem {
    Task(bool),
    Plain,
}

#[derive(Debug, PartialEq)]
pub enum Block {
    Heading {
        level: u8,
        inlines: Vec<Inline>,
        src_line: usize,
    },
    Paragraph {
        inlines: Vec<Inline>,
        src_line: usize,
    },
    Code {
        lang: String,
        lines: Vec<String>,
        src_line: usize,
    },
    Quote {
        children: Vec<Block>,
        src_line: usize,
    },
    List {
        ordered: bool,
        markers: Vec<ListItem>,
        items: Vec<Vec<Block>>,
        src_line: usize,
    },
    Table {
        aligns: Vec<Align>,
        head: Vec<Vec<Inline>>,
        rows: Vec<Vec<Vec<Inline>>>,
        src_line: usize,
    },
    Hr {
        src_line: usize,
    },
    FootnoteDef {
        label: String,
        inlines: Vec<Inline>,
        src_line: usize,
    },
}

#[derive(Debug, PartialEq)]
pub enum Inline {
    Text(String),
    Bold(Vec<Inline>),
    Italic(Vec<Inline>),
    Code(String),
    Link { text: Vec<Inline>, url: String },
    Image { alt: String, url: String },
    FootnoteRef(String),
}

pub struct Doc {
    pub blocks: Vec<Block>,
}

pub fn parse(text: &str) -> Doc {
    let lines: Vec<&str> = text.lines().collect();
    Doc {
        blocks: parse_blocks(&lines, 0),
    }
}

fn heading_level(t: &str) -> Option<usize> {
    let n = t.chars().take_while(|&c| c == '#').count();
    if (1..=6).contains(&n) && t[n..].starts_with(' ') {
        Some(n)
    } else {
        None
    }
}

fn is_hr(t: &str) -> bool {
    let s: String = t.chars().filter(|&c| c != ' ').collect();
    (s.starts_with("---") || s.starts_with("***") || s.starts_with("___"))
        && s.chars().all(|c| c == '-' || c == '*' || c == '_')
}

/// 列表行：返回 (有序?, 标记后剩余, 任务状态)
fn list_marker(t: &str) -> Option<(bool, &str, Option<bool>)> {
    let rest = t
        .strip_prefix("- ")
        .or_else(|| t.strip_prefix("* "))
        .or_else(|| t.strip_prefix("+ "));
    if let Some(r) = rest {
        let task = r
            .strip_prefix("[ ] ")
            .map(|_| false)
            .or_else(|| r.strip_prefix("[x] ").map(|_| true))
            .or_else(|| r.strip_prefix("[X] ").map(|_| true));
        return Some((false, if task.is_some() { &r[3..] } else { r }, task));
    }
    let bytes = t.as_bytes();
    if bytes.len() >= 3 && bytes[0].is_ascii_digit() && bytes[1] == b'.' && bytes[2] == b' ' {
        return Some((true, &t[3..], None));
    }
    None
}

fn is_table_sep(t: &str) -> bool {
    let s = t.replace(' ', "");
    if !s.starts_with('|') || !s.ends_with('|') || s.len() < 5 {
        return false;
    }
s[1..s.len() - 1].split('|').all(|c| {
        let inner = c.trim_matches(':');
        c.len() >= 3 && !inner.is_empty() && inner.chars().all(|ch| ch == '-')
    })
}

fn parse_aligns(t: &str) -> Vec<Align> {
    t.trim()
        .trim_matches('|')
        .split('|')
        .map(|c| {
            let c = c.trim();
            match (c.starts_with(':'), c.ends_with(':')) {
                (true, true) => Align::Center,
                (true, false) => Align::Left,
                (false, true) => Align::Right,
                _ => Align::None,
            }
        })
        .collect()
}

fn parse_row(t: &str) -> Vec<Vec<Inline>> {
    t.trim()
        .trim_matches('|')
        .split('|')
        .map(|c| parse_inline(c.trim()))
        .collect()
}

/// base = 本切片首行在原文档中的全局行号（嵌套递归时非 0，保证 src_line 全局有效）
fn parse_blocks(lines: &[&str], base: usize) -> Vec<Block> {
    let mut out = Vec::new();
    let mut para: Vec<&str> = Vec::new();
    let mut para_line = 0usize;
    macro_rules! flush {
        () => {
            if !para.is_empty() {
                out.push(Block::Paragraph {
                    inlines: parse_inline(&para.join(" ")),
                    src_line: para_line,
                });
                para.clear();
            }
        };
    }
    let mut i = 0usize;
    while i < lines.len() {
        let l = lines[i];
        let t = l.trim_start();
        let indent = l.len() - t.len();
        if t.is_empty() {
            flush!();
            i += 1;
            continue;
        }
        if let Some(lang) = t.strip_prefix("```") {
            flush!();
            let src = i + base;
            let lang = lang.trim().to_string();
            i += 1;
            let mut body = Vec::new();
            while i < lines.len() && !lines[i].trim_start().starts_with("```") {
                body.push(lines[i].to_string());
                i += 1;
            }
            i += 1; // 跳过收尾围栏（缺失也容忍）
            out.push(Block::Code {
                lang,
                lines: body,
                src_line: src,
            });
            continue;
        }
        if let Some(n) = heading_level(t) {
            flush!();
            out.push(Block::Heading {
                level: n as u8,
                inlines: parse_inline(t[n + 1..].trim()),
                src_line: i + base,
            });
            i += 1;
            continue;
        }
        if is_hr(t) {
            flush!();
            out.push(Block::Hr { src_line: i + base });
            i += 1;
            continue;
        }
        if t.starts_with('>') {
            flush!();
            let src = i + base;
            let mut inner: Vec<String> = Vec::new();
            while i < lines.len() {
                let ct = lines[i].trim_start();
                match ct.strip_prefix('>') {
                    Some(rest) => {
                        inner.push(rest.strip_prefix(' ').unwrap_or(rest).to_string());
                        i += 1;
                    }
                    None if ct.is_empty()
                        && i + 1 < lines.len()
                        && lines[i + 1].trim_start().starts_with('>') =>
                    {
                        inner.push(String::new());
                        i += 1;
                    }
                    None => break,
                }
            }
            let refs: Vec<&str> = inner.iter().map(|s| s.as_str()).collect();
            out.push(Block::Quote {
                children: parse_blocks(&refs, src),
                src_line: src,
            });
            continue;
        }
        if t.contains('|') && i + 1 < lines.len() && is_table_sep(lines[i + 1].trim()) {
            flush!();
            let src = i + base;
            let aligns = parse_aligns(lines[i + 1]);
            let head = parse_row(t);
            i += 2;
            let mut rows = Vec::new();
            while i < lines.len() {
                let ct = lines[i].trim();
                if ct.is_empty() || !ct.contains('|') {
                    break;
                }
                rows.push(parse_row(ct));
                i += 1;
            }
            out.push(Block::Table {
                aligns,
                head,
                rows,
                src_line: src,
            });
            continue;
        }
        if t.starts_with("[^") {
            if let Some(close) = t.find("]: ") {
                flush!();
                out.push(Block::FootnoteDef {
                    label: t[2..close].to_string(),
                    inlines: parse_inline(&t[close + 3..]),
                    src_line: i + base,
                });
                i += 1;
                continue;
            }
        }
        if list_marker(t).is_some() {
            flush!();
            let src = i + base;
            let ordered = list_marker(t).unwrap().0;
            let mut markers = Vec::new();
            let mut items = Vec::new();
            while i < lines.len() {
                let cur = lines[i];
                let ct = cur.trim_start();
                if cur.len() - ct.len() != indent {
                    break;
                }
                let Some((ord, rest, task)) = list_marker(ct) else { break };
                if ord != ordered {
                    break;
                }
                markers.push(task.map(ListItem::Task).unwrap_or(ListItem::Plain));
                let item_src = i + base; // 标记行全局行号（任务回写定位基准）
                let mut item_lines: Vec<String> = vec![rest.to_string()];
                i += 1;
                while i < lines.len() {
                    let n = lines[i];
                    let nt = n.trim_start();
                    if nt.is_empty() {
                        item_lines.push(String::new());
                        i += 1;
                        continue;
                    }
if n.len() - nt.len() > indent {
                        if list_marker(nt).is_some() {
                            break;
                        }
                        item_lines.push(n.to_string());
                        i += 1;
                    } else {
                        break;
                    }
                }
                let dedent: Vec<String> = dedent_lines(&item_lines, indent + 2);
                let refs: Vec<&str> = dedent.iter().map(|s| s.as_str()).collect();
                items.push(parse_blocks(&refs, item_src));
            }
            out.push(Block::List {
                ordered,
                markers,
                items,
                src_line: src,
            });
            continue;
        }
        if para.is_empty() {
            para_line = i + base;
        }
        para.push(t);
        i += 1;
    }
    flush!();
    out
}

/// 去掉每行至少 n 个前导空格（不足则全去）
fn dedent_lines(lines: &[String], n: usize) -> Vec<String> {
    lines
        .iter()
        .map(|l| {
            let cut = l.bytes().take_while(|&b| b == b' ').count().min(n);
            l[cut..].to_string()
        })
        .collect()
}

// ---------- 行内解析 ----------

pub fn parse_inline(s: &str) -> Vec<Inline> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut i = 0usize;
macro_rules! flush {
        () => {
            if buf.trim().is_empty() {
                buf.clear();
            } else if !buf.is_empty() {
                out.push(Inline::Text(std::mem::take(&mut buf)));
            }
        };
    }
    while i < b.len() {
        if b[i] >= 0x80 {
            let ch = s[i..].chars().next().unwrap();
            buf.push(ch);
            i += ch.len_utf8();
            continue;
        }
        if b[i] == b'`' {
            if let Some(j) = s[i + 1..].find('`') {
                flush!();
                out.push(Inline::Code(s[i + 1..i + 1 + j].to_string()));
                i = i + 1 + j + 1;
                continue;
            }
        }
        if s[i..].starts_with("![") {
            if let Some((alt, url, end)) = parse_link_parts(s, i + 1) {
                flush!();
                out.push(Inline::Image { alt, url });
                i = end;
                continue;
            }
        }
        if b[i] == b'[' {
            if s[i..].starts_with("[^") {
                if let Some(close) = s[i..].find(']') {
                    flush!();
                    out.push(Inline::FootnoteRef(s[i + 2..i + close].to_string()));
                    i += close + 1;
                    continue;
                }
            }
            if let Some((text, url, end)) = parse_link_parts(s, i) {
                flush!();
                out.push(Inline::Link {
                    text: parse_inline(&text),
                    url,
                });
                i = end;
                continue;
            }
        }
        if s[i..].starts_with("**") {
            if let Some(rel) = s[i + 2..].find("**") {
                flush!();
                out.push(Inline::Bold(parse_inline(&s[i + 2..i + 2 + rel])));
                i = i + 2 + rel + 2;
                continue;
            }
        }
        if b[i] == b'*' || b[i] == b'_' {
            let ch = b[i] as char;
            if let Some(rel) = s[i + 1..].find(ch) {
                if rel > 0 {
                    flush!();
                    out.push(Inline::Italic(parse_inline(&s[i + 1..i + 1 + rel])));
                    i = i + 1 + rel + 1;
                    continue;
                }
            }
        }
        buf.push(b[i] as char);
        i += 1;
    }
    flush!();
    out
}

/// 解析 [text](url)：start 指向 [，返回 (text, url, 结束偏移)
fn parse_link_parts(s: &str, start: usize) -> Option<(String, String, usize)> {
    let close = s[start..].find(']')? + start;
    let text = s[start + 1..close].to_string();
    if !s[close..].starts_with("](") {
        return None;
    }
let end = s[close + 1..].find(')')? + close + 1;
    Some((text, s[close + 2..end].to_string(), end + 1))
}

/// 定位第 src_line 行（0 起始）任务勾选框 [ ]/[x]/[X] 的文档级字节范围
pub fn task_span(text: &str, src_line: usize) -> Option<std::ops::Range<usize>> {
    let mut off = 0usize;
    for (i, line) in text.lines().enumerate() {
        if i == src_line {
            let pos = ["[ ]", "[x]", "[X]"].iter().find_map(|m| line.find(m))?;
            return Some(off + pos..off + pos + 3);
        }
        off += line.len() + 1;
    }
    None
}

/// 递归收集文档全部图片 url（去重）
pub fn collect_images(doc: &Doc) -> Vec<String> {
    fn walk(blocks: &[Block], out: &mut Vec<String>) {
        for b in blocks {
            match b {
                Block::Paragraph { inlines, .. }
                | Block::Heading { inlines, .. }
                | Block::FootnoteDef { inlines, .. } => {
                    walk_inline(inlines, out);
                }
                Block::Quote { children, .. } => walk(children, out),
                Block::List { items, .. } => {
                    for item in items {
                        walk(item, out);
                    }
                }
                Block::Table { head, rows, .. } => {
                    for cell in head.iter().chain(rows.iter().flatten()) {
                        walk_inline(cell, out);
                    }
                }
                _ => {}
            }
        }
    }
    fn walk_inline(inlines: &[Inline], out: &mut Vec<String>) {
        for i in inlines {
            match i {
                Inline::Image { url, .. } => {
                    if !out.iter().any(|u| u == url) {
                        out.push(url.clone());
                    }
                }
                Inline::Bold(v) | Inline::Italic(v) => walk_inline(v, out),
                Inline::Link { text: v, .. } => walk_inline(v, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(&doc.blocks, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_heading_paragraph_fence() {
        let d = parse("# 标题\n\n正文 **粗体** `code`\n\n```rust\nfn a() {}\n```\n");
        assert!(matches!(d.blocks[0], Block::Heading { level: 1, .. }));
        assert!(matches!(d.blocks[2], Block::Code { ref lang, .. } if lang == "rust"));
    }

    #[test]
    fn parses_nested_list_with_task() {
        let d = parse("- [ ] 任务一\n- [x] 任务二\n  - 嵌套项\n");
        match &d.blocks[0] {
            Block::List {
                ordered,
                markers,
                items,
                ..
            } => {
                assert!(!ordered);
                assert_eq!(markers[0], ListItem::Task(false));
                assert_eq!(markers[1], ListItem::Task(true));
                assert_eq!(items[1].len(), 1);
            }
            _ => panic!("应为列表"),
        }
    }

    #[test]
    fn parses_table_aligns() {
        let d = parse("| A | B | C |\n| --- | :---: | ---: |\n| 1 | 2 | 3 |\n");
        match &d.blocks[0] {
            Block::Table { aligns, head, rows, .. } => {
                assert_eq!(aligns, &vec![Align::None, Align::Center, Align::Right]);
                assert_eq!(head.len(), 3);
                assert_eq!(rows.len(), 1);
            }
            _ => panic!("应为表格"),
        }
    }

    #[test]
    fn parses_quote_nested_blocks() {
        let d = parse("> 引用文本\n> - 列表\n");
        match &d.blocks[0] {
            Block::Quote { children, .. } => assert_eq!(children.len(), 2),
            _ => panic!("应为引用"),
        }
    }

    #[test]
    fn parses_inline_link_image_footnote() {
        let d = parse("[文字](https://a.b) ![图](./x.png) 文[^1]\n\n[^1]: 注\n");
        match &d.blocks[0] {
            Block::Paragraph { inlines, .. } => {
                assert!(matches!(&inlines[0], Inline::Link { url, .. } if url == "https://a.b"));
                assert!(matches!(&inlines[1], Inline::Image { url, .. } if url == "./x.png"));
                assert!(matches!(&inlines[3], Inline::FootnoteRef(l) if l == "1"));
            }
            _ => panic!("应为段落"),
        }
assert!(matches!(&d.blocks[1], Block::FootnoteDef { label, .. } if label == "1"));
    }

    #[test]
    fn task_span_locates_checkbox_bytes() {
        let text = "# T\n\n- [ ] 第一项\n- [x] 第二项\n";
        let r = task_span(text, 2).unwrap();
        assert_eq!(&text[r.clone()], "[ ]");
        let r2 = task_span(text, 3).unwrap();
        assert_eq!(&text[r2.clone()], "[x]");
        assert!(task_span(text, 0).is_none());
    }

    #[test]
    fn collect_images_dedups_nested() {
        let doc = parse("![a](x.png)\n\n> ![b](y.png) ![c](x.png)\n");
        let mut urls = collect_images(&doc);
        urls.sort();
        assert_eq!(urls, vec!["x.png".to_string(), "y.png".to_string()]);
    }
}

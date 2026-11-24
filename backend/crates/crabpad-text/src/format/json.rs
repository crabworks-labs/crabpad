//! JSON 校验与 JSONC 容错格式化。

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

/// JSON 转义：合法 JSON 压缩为一行后整体转为 JSON 字符串字面量。
pub fn escape_json(text: &str) -> Result<String, String> {
    let minified = minify_json(text)?;
    serde_json::to_string(&serde_json::Value::String(minified)).map_err(|e| format!("转义失败: {e}"))
}

/// JSON 去转义（escape_json 的逆）：还原外层引号包裹的 JSON 字符串。
pub fn unescape_json(text: &str) -> Result<String, String> {
    let v: serde_json::Value =
        serde_json::from_str(text.trim()).map_err(|e| format!("JSON 语法错误: {e}"))?;
    match v {
        serde_json::Value::String(s) => Ok(s),
        _ => Err("内容不是 JSON 字符串字面量（需整体含外层引号）".into()),
    }
}

// 严格 JSON 解析失败时：tokenizer + 递归下降重排，格式化后注释保留。
// 无注释文本的输出与 serde_json::to_string_pretty 逐字节一致（缩进 2 空格）。

/// JSONC token（原文保留；注释含界定符）
#[derive(Debug, Clone)]
enum JTok {
    Str(String),
    Num(String),
    Lit(String),
    Punct(char),
    LineComment(String),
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
                        Some(b'\\') => i += 2,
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

/// token 流重组为严格 JSON 文本：丢弃注释与尾随逗号。
fn jsonc_strict_text(toks: &[JTok]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < toks.len() {
        match &toks[i] {
            JTok::LineComment(_) | JTok::BlockComment(_) => {}
            JTok::Punct(',') => {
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

fn jsonc_pad(out: &mut String, ind: usize) {
    for _ in 0..ind {
        out.push_str("  ");
    }
}

struct JsoncFmt<'a> {
    t: &'a [JTok],
    i: usize,
}

impl<'a> JsoncFmt<'a> {
    fn peek(&self) -> Option<&JTok> {
        self.t.get(self.i)
    }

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

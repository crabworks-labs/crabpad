//! XML 结构扫描、属性空白归一与片段格式化。

enum XmlEvent {
    Start { tag: String, name: String, self_closing: bool },
    End { tag: String, name: String },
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
                    b'>' if depth == 0 => { end = Some(j + 1); break; }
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
                    if c == quote { quote = 0; }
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

pub fn format_xml(text: &str) -> Result<String, String> {
    if text.trim().is_empty() {
        return Ok(String::new());
    }
    let events = scan_xml(text)?;
    let mut lines: Vec<String> = Vec::new();
    let mut push = |depth: usize, s: &str| {
        let mut l = String::with_capacity(s.len() + depth * 2);
        for _ in 0..depth { l.push_str("  "); }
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
                if !trimmed.is_empty() { push(stack.len(), trimmed); }
            }
            XmlEvent::Start { tag, name, self_closing } => {
                if *self_closing {
                    push(stack.len(), tag);
                    i += 1;
                    continue;
                }
                if let Some(XmlEvent::End { tag: end_tag, name: end_name }) = events.get(i + 1) {
                    if end_name == name {
                        push(stack.len(), &format!("{tag}{end_tag}"));
                        i += 2;
                        continue;
                    }
                }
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
            XmlEvent::End { tag, name } => match stack.pop() {
                Some(top) => {
                    if top != *name {
                        return Err(format!("XML 语法错误: 结束标签 </{name}> 与开始标签 <{top}> 不匹配"));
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

//! Markdown 围栏与行内码保护、标题和空行整理。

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

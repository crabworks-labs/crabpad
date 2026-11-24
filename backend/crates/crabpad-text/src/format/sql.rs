//! SQL 关键字、子句与子查询格式化。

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

/// 顶层换行的子句关键字（CASE/END 是表达式结构词，走 CASE 块缩进逻辑）。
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

fn is_join_word(lower: &str) -> bool {
    matches!(lower, "join" | "inner" | "left" | "right" | "full" | "outer" | "cross" | "natural")
}

fn sql_line_len(out: &str) -> usize {
    out.len() - out.rfind('\n').map_or(0, |p| p + 1)
}

fn opens_subquery(b: &[u8], mut i: usize) -> bool {
    i += 1;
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
                && (b[j] >= 0x80 || b[j].is_ascii_alphanumeric() || b[j] == b'_'
                    || b[j] == b'$' || b[j] == b'.')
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

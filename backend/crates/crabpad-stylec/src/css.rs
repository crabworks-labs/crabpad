//! 第十五批 C：CSS 解析（原 `tools/vue-nativec/css.mjs` 的 Rust 直译）。
//!
//! 为什么值得从 JS 搬进 Rust：这张表的**生产端与消费端本来分家**——本模块解析
//! CSS 出 TSV，`crates/crabpad-runtime/src/vline/cssrules.rs::StyleSheet::parse` 再解析 TSV。同一份选择器
//! 语法写了两遍，中间还夹一个文本契约：生产端静默丢掉的（`!important`、媒体条件）
//! 消费端永远不会知道。同源之后至少能在一处记账。
//!
//! 移植口径：**逐条照抄**原 JS 语义，不做「顺手修正」。原因很直接——
//! `crates/crabpad-runtime/src/vline/native-styles.tbl` 是 `include_str!` 烘进 exe 的编译期常量，32 帧像素
//! 回归按它出图；任何解析差异都会变成视觉回归。故本轮只搬不判，差异点留在注释里。
//! 已知不修的两处，都在 `walk`/`match_brace` 上标注。

/// 选择器组合链里的一段（compound selector）。
///
/// `combinator` 是**这一段与前一段之间**的组合符：首段恒为 `""`，其余为 `" "`（后代）
/// / `">"` / `"+"` / `"~"`。
#[derive(Debug, Clone, PartialEq)]
pub struct Compound {
    pub combinator: String,
    pub tag: String,
    pub id: String,
    pub classes: Vec<String>,
    pub attrs: Vec<String>,
    pub pseudos: Vec<String>,
    pub pseudo_elements: Vec<String>,
}

impl Compound {
    fn empty_at(combinator: &str) -> Self {
        Self {
            combinator: combinator.to_string(),
            tag: String::new(),
            id: String::new(),
            classes: Vec::new(),
            attrs: Vec::new(),
            pseudos: Vec::new(),
            pseudo_elements: Vec::new(),
        }
    }

    fn matched(&self) -> bool {
        !self.tag.is_empty()
            || !self.id.is_empty()
            || !self.classes.is_empty()
            || !self.attrs.is_empty()
            || !self.pseudos.is_empty()
            || !self.pseudo_elements.is_empty()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Location {
    pub line: usize,
    pub column: usize,
}

#[derive(Debug, Clone)]
pub struct Diagnostic {
    pub code: &'static str,
    pub location: Location,
    pub context: String,
}

#[derive(Debug, Clone)]
pub struct Decl {
    pub prop: String,
    pub value: String,
    pub important: bool,
    pub location: Location,
}

#[derive(Debug, Clone)]
pub struct Rule {
    pub selector: String,
    pub chain: Vec<Compound>,
    /// 所在条件组的 prelude 串联（`@media (…) && @supports (…)`）；顶层为 `""`
    pub media: String,
    pub decls: Vec<Decl>,
    pub location: Location,
}

#[derive(Debug, Clone)]
pub struct AtRule {
    pub name: String,
    pub prelude: String,
    pub media: String,
    /// `@keyframes` 主体：合法停靠点（from=0、to=10000、`12.5%`=1250，基点制）。
    /// 非法/越界选择器按规范忽略；非 keyframes at 规则恒为空。
    pub keyframes: Vec<KeyframeStop>,
}

#[derive(Debug, Clone)]
pub struct KeyframeStop {
    pub progress: u32,
    pub decls: Vec<Decl>,
}

#[derive(Debug, Default)]
pub struct Css {
    pub rules: Vec<Rule>,
    pub at_rules: Vec<AtRule>,
    pub diagnostics: Vec<Diagnostic>,
}

/// JS 的 `\s`（WhiteSpace + LineTerminator，按 ECMAScript 表抄）。与 Rust
/// `char::is_whitespace` 的差别只有 U+FEFF（JS 视为空白、Unicode White_Space=No），
/// 这里按 JS 走。注意 U+001C..U+001F **不在** JS 的 `\s` 里。
///
/// `pub`：`styles.rs` 的 `split(/[\s]+/)` 等价实现也要同一张表，否则「模板里用到的
/// class」与「样式表里声明的 class」会按两套空白口径切分。
pub fn is_ws_js(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\r' | '\u{b}' | '\u{c}' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2028}'
            | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}'
    ) || ('\u{2000}'..='\u{200a}').contains(&c)
}

/// 对应 JS `String.prototype.trim()`（按 `is_ws_js` 取两端）。
pub fn trim(s: &str) -> &str {
    s.trim_matches(is_ws_js)
}

/// 对应 JS `/\s+/g → ''`（剥全部空白）。
fn drop_ws(s: &str) -> String {
    s.chars().filter(|c| !is_ws_js(*c)).collect()
}

/// 对应选择器语法里的标识符字符集 `/[A-Za-z0-9_\-\u00a0-\uffff]/`。
///
/// 上界取 `\uffff` 是**照抄 JS**：JS 按 UTF-16 码元测，BMP 之外（如 emoji）不识别为
/// 标识符。Rust 按 `char` 测，若不封顶会把 astral 平面当成 class 名的一部分。
fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-' || ('\u{a0}'..='\u{ffff}').contains(&c)
}

/// 去注释（替换为一个空格）并原样保留字符串字面量，避免值里的 `/*` 误判。
pub fn strip_comments(src: &str) -> String {
    let s: Vec<char> = src.chars().collect();
    let mut out = String::with_capacity(src.len());
    let mut i = 0usize;
    while i < s.len() {
        let c = s[i];
        if c == '/' && s.get(i + 1) == Some(&'*') {
            // 对应 src.indexOf('*/', i + 2)：找**相邻**的 `*/`，不是「先找 * 再找后边的 /」
            // （`/* a*b/c */` 里后者会提前收口，把注释尾当正文）。
            let end = (i + 2..s.len()).find(|&k| s[k] == '*' && s.get(k + 1) == Some(&'/'));
            i = end.map_or(s.len(), |e| e + 2);
            out.push(' ');
        } else if c == '"' || c == '\'' {
            let mut j = i + 1;
            while j < s.len() && s[j] != c {
                if s[j] == '\\' {
                    j += 1;
                }
                j += 1;
            }
            for &x in &s[i..(j + 1).min(s.len())] {
                out.push(x);
            }
            i = j + 1;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

/// 按分隔符在「括号/引号深度 0」处切分（`rgb(1,2,3)`、`:not(.a,.b)` 不被切）。
pub fn split_top(str_: &str, sep: char) -> Vec<String> {
    let s: Vec<char> = str_.chars().collect();
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut cur = String::new();
    let mut i = 0usize;
    while i < s.len() {
        let c = s[i];
        i += 1;
        if let Some(q) = quote {
            cur.push(c);
            if c == '\\' {
                if i < s.len() {
                    cur.push(s[i]);
                    i += 1;
                }
            } else if c == q {
                quote = None;
            }
            continue;
        }
        if c == '"' || c == '\'' {
            quote = Some(c);
            cur.push(c);
            continue;
        }
        if c == '(' || c == '[' {
            depth += 1;
        }
        if c == ')' || c == ']' {
            depth -= 1;
        }
        if c == sep && depth == 0 {
            parts.push(std::mem::take(&mut cur));
            continue;
        }
        cur.push(c);
    }
    parts.push(cur);
    parts
}

/// Match blocks while treating quoted/escaped braces as declaration data.
fn match_brace(s: &[char], open: usize) -> usize {
    let mut depth = 0i32;
    let mut quote = None;
    let mut escaped = false;
    for i in open..s.len() {
        if escaped { escaped = false; continue; }
        if s[i] == '\\' { escaped = true; continue; }
        if let Some(q) = quote {
            if s[i] == q { quote = None; }
            continue;
        }
        if matches!(s[i], '\'' | '"') { quote = Some(s[i]); }
        else if s[i] == '{' { depth += 1; }
        else if s[i] == '}' {
            depth -= 1;
            if depth == 0 { return i; }
        }
    }
    s.len()
}

/// 声明块 → `[{prop, value, important}]`（保序、保重复——层叠由使用方按序应用）。
pub fn parse_decls(body: &str) -> Vec<Decl> {
    let mut out = Vec::new();
    for chunk in split_top(body, ';') {
        let t = trim(&chunk);
        if t.is_empty() {
            continue;
        }
        let k = match t.find(':') {
            Some(0) | None => continue,
            Some(k) => k,
        };
        let prop = lower(trim(&t[..k]));
        let mut value = trim(&t[k + 1..]).to_string();
        let mut important = false;
        // 对应 /!\s*important\s*$/i：取**最早**那个能让后半截成立的 `!`
        for (pos, c) in value.char_indices() {
            if c != '!' {
                continue;
            }
            let rest = &value[pos + 1..];
            let bytes: Vec<char> = rest.chars().collect();
            let mut idx = 0usize;
            while idx < bytes.len() && is_ws_js(bytes[idx]) {
                idx += 1;
            }
            let tail = &bytes[idx..];
            let word: String = tail.iter().collect();
            let word = trim(&word);
            if word.len() == 9 && word.eq_ignore_ascii_case("important") && is_trimmed_ws(rest, idx + 9)
            {
                important = true;
                value = trim(&value[..pos]).to_string();
                break;
            }
        }
        if !prop.is_empty() {
            out.push(Decl { prop, value, important, location: Location::default() });
        }
    }
    out
}

/// `!` 后的 `important` 之外只剩空白？（对应正则里的 `\s*$`）
fn is_trimmed_ws(rest: &str, skip_chars: usize) -> bool {
    rest.chars().skip(skip_chars).all(is_ws_js)
}

/// 对应 JS `String.prototype.toLowerCase()`（ASCII 场景等价；`İ` 一类特例本表无）。
fn lower(s: &str) -> String {
    s.chars().flat_map(char::to_lowercase).collect()
}

/// 单个选择器（不含 `,`）→ 组合链。
pub fn parse_selector(sel: &str) -> Vec<Compound> {
    let s = collapse_ws(trim(sel));
    let chars: Vec<char> = s.chars().collect();
    // 先按组合符切段（保留组合符）
    let mut segs: Vec<(String, String)> = Vec::new(); // (combinator, raw)
    let mut buf = String::new();
    let mut parens = 0usize;
    let mut brackets = 0usize;
    let mut quote = None;
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if let Some(q) = quote {
            buf.push(c);
            if c == '\\' && i + 1 < chars.len() { i += 1; buf.push(chars[i]); }
            else if c == q { quote = None; }
            i += 1;
            continue;
        }
        if matches!(c, '\'' | '"') { quote = Some(c); buf.push(c); i += 1; continue; }
        match c {
            '(' => parens += 1,
            ')' => { if parens == 0 { return Vec::new(); } parens -= 1; },
            '[' => brackets += 1,
            ']' => { if brackets == 0 { return Vec::new(); } brackets -= 1; },
            _ => {},
        }
        if parens == 0 && brackets == 0 && (c == ' ' || c == '>' || c == '+' || c == '~') {
            if !buf.is_empty() {
                segs.push((String::new(), std::mem::take(&mut buf)));
            }
            i += 1;
            while i < chars.len() && chars[i] == ' ' {
                i += 1;
            }
            segs.push((c.to_string(), String::new()));
            continue;
        }
        buf.push(c);
        i += 1;
    }
    if parens != 0 || brackets != 0 || quote.is_some() { return Vec::new(); }
    if !buf.is_empty() {
        segs.push((String::new(), buf));
    }
    // 合并：组合符段与其后的选择器段配对
    let mut chain = Vec::new();
    let mut pending = String::new();
    for (combinator, raw) in segs {
        if raw.is_empty() && matches!(combinator.as_str(), " " | ">" | "+" | "~") {
            // 组合符必须位于两段之间；空白可包围显式组合符，但不能补救缺段。
            if chain.is_empty() || (combinator != " " && !pending.is_empty() && pending != " ") {
                return Vec::new();
            }
            if pending.is_empty() || combinator != " " {
                pending = combinator;
            }
            continue;
        }
        let comb = if chain.is_empty() {
            String::new()
        } else if pending.is_empty() {
            " ".to_string()
        } else {
            pending.clone()
        };
        let Some(cmp) = parse_compound(&raw, &comb) else {
            return Vec::new(); // 任何缺段都使整条选择器失效，不能缩短后误匹配。
        };
        chain.push(cmp);
        pending.clear();
    }
    if !pending.is_empty() {
        return Vec::new();
    }
    chain
}

/// `/\s+/g → ' '`（JS 里选择器先折叠空白再解析）。
/// 对应 JS `.replace(/\s+/g, ' ')`：连续空白折成**一个**空格（不是删除）。
/// 与 [`drop_ws`] 的区别就在这一格。
fn collapse_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut run = false;
    for c in s.chars() {
        if is_ws_js(c) {
            run = true;
            continue;
        }
        if run {
            out.push(' ');
            run = false;
        }
        out.push(c);
    }
    if run {
        out.push(' ');
    }
    out
}

fn parse_compound(raw: &str, combinator: &str) -> Option<Compound> {
    let mut out = Compound::empty_at(combinator);
    let s: Vec<char> = raw.chars().collect();
    let mut i = 0usize;
    while i < s.len() {
        let c = s[i];
        if c == '*' {
            // 显式保留通配段，不能让 matched() 把裸 * 与空/坏段混为一谈。
            // 通配类型选择器只可出现在 compound 开头；拒绝 ** / .foo* 等坏写法。
            if i != 0 || s.get(i + 1).is_some_and(|c| !matches!(c, '.' | '#' | '[' | ':')) {
                return None;
            }
            out.tag = "*".to_string();
            i += 1;
        } else if c == '.' {
            let mut j = i + 1;
            while j < s.len() && is_ident(s[j]) {
                j += 1;
            }
            if j == i + 1 {
                return None;
            }
            out.classes.push(s[i + 1..j].iter().collect());
            i = j;
        } else if c == '#' {
            let mut j = i + 1;
            while j < s.len() && is_ident(s[j]) {
                j += 1;
            }
            if j == i + 1 {
                return None;
            }
            out.id = s[i + 1..j].iter().collect();
            i = j;
        } else if c == '[' {
            let j = (i + 1..s.len()).find(|&k| s[k] == ']')?;
            let attr = trim(&s[i + 1..j].iter().collect::<String>()).to_string();
            if attr.is_empty() {
                return None;
            }
            out.attrs.push(attr);
            i = j + 1;
        } else if c == ':' {
            let is_element = s.get(i + 1) == Some(&':');
            let name_start = i + if is_element { 2 } else { 1 };
            let mut j = name_start;
            while j < s.len() && is_ident(s[j]) {
                j += 1;
            }
            if j == name_start {
                return None;
            }
            if s.get(j) == Some(&'(') {
                let mut depth = 0i32;
                let mut k = j;
                while k < s.len() {
                    if s[k] == '(' {
                        depth += 1;
                    } else if s[k] == ')' {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    k += 1;
                }
                if k == s.len() || k == j + 1 {
                    return None;
                }
                j = k + 1;
            }
            // 逗号旁的空白可压缩；compound 之间的空格是后代组合符。
            // 保留后者交给 supported_selector 拒绝，不可把 `.a .b` 编成 `.a.b`。
            let raw = s[i..j].iter().collect::<String>();
            let descendant = [":is(", ":not(", ":where("].iter().any(|prefix|
                raw.strip_prefix(prefix).and_then(|x| x.strip_suffix(')')).is_some_and(|args|
                    split_top(args, ',').iter().any(|arm| split_top(trim(arm), ' ').len() > 1)));
            let name = if descendant { raw } else { drop_ws(&raw) };
            if is_element {
                out.pseudo_elements.push(name);
            } else {
                out.pseudos.push(name);
            }
            i = j;
        } else if is_ident(c) {
            if out.tag == "*" {
                return None;
            }
            let mut j = i;
            while j < s.len() && is_ident(s[j]) {
                j += 1;
            }
            out.tag = lower(&s[i..j].iter().collect::<String>());
            i = j;
        } else {
            if out.tag == "*" {
                return None; // 通配段不能忽略坏后缀，退化成更宽的匹配。
            }
            i += 1; // 其它段仍沿用旧的未知字符处理，避免无关语法迁移。
        }
    }
    if out.matched() {
        Some(out)
    } else {
        None
    }
}

/// at 规则名：`prelude.split(/[\s(]/)[0]` 再小写。
fn at_name(prelude: &str) -> String {
    let cut = prelude
        .chars()
        .position(|c| c == '(' || is_ws_js(c))
        .unwrap_or(prelude.len());
    lower(&prelude[..cut])
}

/// `@keyframes` 主体 → 停靠点。选择器 `from`/`to`/`<0..=100>%`（允许逗号共享一个块）；
/// 其余选择器按规范忽略。进度以基点存储：12.5% → 1250。
fn parse_keyframes(body: &[char]) -> Vec<KeyframeStop> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < body.len() {
        while i < body.len() && (is_ws_js(body[i]) || body[i] == ';') {
            i += 1;
        }
        if i >= body.len() {
            break;
        }
        let mut j = i;
        while j < body.len() && body[j] != '{' {
            j += 1;
        }
        if j >= body.len() {
            break;
        }
        let close = match_brace(body, j);
        let prelude = trim(&body[i..j].iter().collect::<String>()).to_string();
        let decls = parse_decls(&body[(j + 1).min(close)..close].iter().collect::<String>());
        for selector in split_top(&prelude, ',') {
            let progress = match trim(&selector).to_ascii_lowercase().as_str() {
                "from" => Some(0u32),
                "to" => Some(10000),
                percent => {
                    let Some(number) = percent.strip_suffix('%').and_then(|n| n.trim().parse::<f64>().ok()).filter(|n| n.is_finite() && (0.0..=100.0).contains(n)) else { continue };
                    Some((number * 100.0).round() as u32)
                }
            };
            if let Some(progress) = progress {
                if !decls.is_empty() {
                    out.push(KeyframeStop { progress, decls: decls.clone() });
                }
            }
        }
        i = close + 1;
    }
    out
}

/// 顶层解析；位置沿原始字符流保留，注释和条件组不改变行列。
pub fn parse_css(src: &str) -> Css {
    let mut out = Css::default();
    let mut chars: Vec<char> = src.chars().collect();
    let mut locations = Vec::with_capacity(chars.len());
    let (mut line, mut column) = (1, 1);
    for &ch in &chars {
        locations.push(Location { line, column });
        if ch == '\n' { line += 1; column = 1; } else { column += 1; }
    }
    let (mut i, mut quote) = (0, None);
    while i < chars.len() {
        if let Some(q) = quote {
            if chars[i] == '\\' { i += 2; continue; }
            if chars[i] == q { quote = None; }
        } else if matches!(chars[i], '\'' | '"') {
            quote = Some(chars[i]);
        } else if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
            let end = (i + 2..chars.len()).find(|&k| chars[k] == '*' && chars.get(k + 1) == Some(&'/'));
            if end.is_none() {
                out.diagnostics.push(Diagnostic { code: "CSS_INVALID_COMMENT", location: locations[i], context: "unterminated comment".into() });
            }
            let end = end.map_or(chars.len(), |end| end + 2);
            for ch in &mut chars[i..end] { if !matches!(ch, '\n' | '\r') { *ch = ' '; } }
            i = end;
            continue;
        }
        i += 1;
    }
    walk(&chars, &locations, "", 0, chars.len(), 0, &mut out);
    out
}

fn located_decls(body: &[char], locations: &[Location], out: &mut Css) -> Vec<Decl> {
    let mut decls = Vec::new();
    let mut offset = 0;
    for chunk in split_top(&body.iter().collect::<String>(), ';') {
        let leading = chunk.chars().take_while(|ch| is_ws_js(*ch)).count();
        let location = locations.get(offset + leading).copied().unwrap_or_default();
        let text = trim(&chunk);
        if !text.is_empty() {
            let parsed = parse_decls(text);
            if parsed.is_empty() || parsed.iter().any(|decl| decl.prop.is_empty() || decl.value.is_empty()) {
                out.diagnostics.push(Diagnostic { code: "CSS_INVALID_DECLARATION", location, context: text.to_string() });
            } else {
                decls.extend(parsed.into_iter().map(|mut decl| { decl.location = location; decl }));
            }
        }
        offset += chunk.chars().count() + 1;
    }
    decls
}

fn walk(s: &[char], locations: &[Location], media: &str, lo: usize, hi: usize, depth: usize, out: &mut Css) {
    if depth > 16 {
        out.diagnostics.push(Diagnostic { code: "CSS_INVALID_LIMIT", location: locations.get(lo).copied().unwrap_or_default(), context: "conditional groups exceed 16 levels".into() });
        return;
    }
    let mut i = lo;
    while i < hi {
        while i < hi && (is_ws_js(s[i]) || s[i] == ';') { i += 1; }
        if i >= hi { break; }
        let (mut j, mut quote, mut parens, mut brackets) = (i, None, 0usize, 0usize);
        while j < hi {
            let ch = s[j];
            if let Some(q) = quote {
                if ch == '\\' { j += 2; continue; }
                if ch == q { quote = None; }
            } else if matches!(ch, '\'' | '"') { quote = Some(ch); }
            else if ch == '(' { parens += 1; }
            else if ch == ')' { parens = parens.saturating_sub(1); }
            else if ch == '[' { brackets += 1; }
            else if ch == ']' { brackets = brackets.saturating_sub(1); }
            else if parens == 0 && brackets == 0 && matches!(ch, '{' | ';') { break; }
            j += 1;
        }
        if j >= hi {
            out.diagnostics.push(Diagnostic { code: "CSS_INVALID_SYNTAX", location: locations[i], context: trim(&s[i..hi].iter().collect::<String>()).to_string() });
            break;
        }
        let prelude = trim(&s[i..j].iter().collect::<String>()).to_string();
        if s[j] == ';' {
            if prelude.starts_with('@') {
                out.at_rules.push(AtRule { name: at_name(&prelude), prelude, media: media.to_string(), keyframes: Vec::new() });
            } else {
                out.diagnostics.push(Diagnostic { code: "CSS_INVALID_SYNTAX", location: locations[i], context: prelude });
            }
            i = j + 1;
            continue;
        }
        let close = match_brace(s, j);
        if close >= hi {
            out.diagnostics.push(Diagnostic { code: "CSS_INVALID_SYNTAX", location: locations[j], context: "unterminated block".into() });
            break;
        }
        if prelude.starts_with('@') {
            let name = at_name(&prelude);
            let keyframes = if name == "@keyframes" { parse_keyframes(&s[j + 1..close]) } else { Vec::new() };
            out.at_rules.push(AtRule { name: name.clone(), prelude: prelude.clone(), media: media.to_string(), keyframes });
            if matches!(name.as_str(), "@media" | "@supports" | "@layer") {
                let inner = if media.is_empty() { prelude } else { format!("{media} && {prelude}") };
                walk(s, locations, &inner, j + 1, close, depth + 1, out);
            }
        } else {
            let decls = located_decls(&s[j + 1..close], &locations[j + 1..close], out);
            let mut offset = i;
            for one in split_top(&prelude, ',') {
                let leading = one.chars().take_while(|ch| is_ws_js(*ch)).count();
                let location = locations.get(offset + leading).copied().unwrap_or(locations[i]);
                offset += one.chars().count() + 1;
                let sel = trim(&one).to_string();
                let chain = parse_selector(&sel);
                if chain.is_empty() {
                    out.diagnostics.push(Diagnostic { code: "CSS_INVALID_SELECTOR", location, context: sel });
                    continue;
                }
                out.rules.push(Rule { selector: sel, chain, media: media.to_string(), decls: decls.clone(), location });
            }
        }
        i = close + 1;
    }
}

#[derive(Debug)]
pub struct Stats {
    pub rules: usize,
    pub at_rules: usize,
    pub media_scoped: usize,
    /// (class, 出现次数)，按次数降序、同次数按名
    pub classes: Vec<(String, usize)>,
    pub props: Vec<(String, usize)>,
}

/// 规则表统计 + 选择器里出现的 class 清单（覆盖率报告用）。
///
/// 收 `&[Rule]`/`&[AtRule]` 而非 `&Css`：调用方（`styles.rs`）还要拿同一份 rules
/// 去出 JSON 与规则表，按 `Css` 取值就得先整体 clone 一次——那是纯粹的形状代价。
pub fn summarize(rules_in: &[Rule], at_rules_in: &[AtRule]) -> Stats {
    let mut classes: Vec<(String, usize)> = Vec::new();
    let mut props: Vec<(String, usize)> = Vec::new();
    let bump = |v: &mut Vec<(String, usize)>, k: String| match v.iter_mut().find(|x| x.0 == k) {
        Some(x) => x.1 += 1,
        None => v.push((k, 1)),
    };
    for r in rules_in {
        for cmp in &r.chain {
            for c in &cmp.classes {
                bump(&mut classes, c.clone());
            }
        }
        for d in &r.decls {
            bump(&mut props, d.prop.clone());
        }
    }
    // JS 侧 sort((a,b) => b[1]-a[1] || a[0].localeCompare(b[0]))。
    // localeCompare 走 ICU 区域序，这里用字节序——只有「属性分布」打印行的前 12 名
    // 顺序可能不同，不进规则表、不进 JSON 字段（JSON 只存 .length）。
    let by_count_then_name = |v: &mut Vec<(String, usize)>| {
        v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)))
    };
    by_count_then_name(&mut classes);
    by_count_then_name(&mut props);
    Stats {
        rules: rules_in.len(),
        at_rules: at_rules_in.len(),
        media_scoped: rules_in.iter().filter(|r| !r.media.is_empty()).count(),
        classes,
        props,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comment_between_declarations_does_not_swallow_the_block() {
        let css = parse_css("a { color: red; /* x { y } */ background: blue }");
        assert_eq!(css.rules.len(), 1);
        let props: Vec<&str> = css.rules[0].decls.iter().map(|d| d.prop.as_str()).collect();
        assert_eq!(props, vec!["color", "background"]);
    }

    #[test]
    fn strings_keep_braces_and_semicolons_verbatim() {
        let css = parse_css("a::before { content: \"a;b{c}\"; color: red }");
        assert_eq!(css.rules[0].decls.len(), 2);
        assert_eq!(css.rules[0].decls[0].value, "\"a;b{c}\"");
    }

    #[test]
    fn split_top_resolves_paren_depth() {
        assert_eq!(split_top("rgb(1,2,3), b", ','), vec!["rgb(1,2,3)", " b"]);
    }

    #[test]
    fn important_flag_is_taken_but_never_reaches_the_table() {
        let d = parse_decls("color: red !important; width: 2px");
        assert_eq!(d.len(), 2);
        assert!(d[0].important, "取位失败——原样照抄 m.index 截断语义");
        assert_eq!(d[0].value, "red");
        assert!(!d[1].important);
    }

    #[test]
    fn important_is_case_insensitive_and_earliest_bang_wins() {
        let d = parse_decls("margin: 0!auto !IMPORTANT");
        assert_eq!(d[0].value, "0!auto");
        assert!(d[0].important);
    }

    #[test]
    fn selector_chain_records_combinators_and_attrs() {
        let chain = parse_selector(":root[data-theme='dark'] .panel > .x:hover");
        assert_eq!(chain.len(), 3);
        assert_eq!(chain[0].combinator, "");
        assert_eq!(chain[0].pseudos, vec![":root"]);
        assert_eq!(chain[0].attrs, vec!["data-theme='dark'"]);
        assert_eq!(chain[1].combinator, " ");
        assert_eq!(chain[1].classes, vec!["panel"]);
        assert_eq!(chain[2].combinator, ">");
        assert_eq!(chain[2].pseudos, vec![":hover"]);
    }

    #[test]
    fn universal_selector_survives_css_parsing() {
        let css = parse_css("* { margin: 0; padding: 0; box-sizing: border-box }");
        assert_eq!(css.rules.len(), 1, "全局 reset 不得因通配段无条件而丢失");
        assert_eq!(css.rules[0].chain.len(), 1);
        assert_eq!(css.rules[0].chain[0].tag, "*");
        assert_eq!(css.rules[0].decls.len(), 3);
    }

    #[test]
    fn universal_selector_keeps_descendant_and_child_segments() {
        for (selector, combinator) in [(".foo *", " "), (".foo > *", ">")] {
            let chain = parse_selector(selector);
            assert_eq!(chain.len(), 2, "{selector} 不得缩成 .foo");
            assert_eq!(chain[0].classes, vec!["foo"]);
            assert_eq!(chain[1].tag, "*");
            assert_eq!(chain[1].combinator, combinator);
        }
        let chain = parse_selector("*.foo");
        assert_eq!(chain.len(), 1);
        assert_eq!(chain[0].tag, "*");
        assert_eq!(chain[0].classes, vec!["foo"]);
    }

    #[test]
    fn universal_selector_does_not_rescue_empty_or_broken_selectors() {
        for selector in ["", " \t\n", "?", ".foo ?", "> *", "* >", "* > > *", "**", "*?", "?*", ".foo*"] {
            assert!(parse_selector(selector).is_empty(), "坏选择器不得退化成有效规则: {selector:?}");
            let css = parse_css(&format!("{selector} {{ margin: 0 }}"));
            assert!(css.rules.is_empty(), "坏选择器不得进入规则表: {selector:?}");
        }
    }

    #[test]
    fn universal_selector_rejects_empty_or_malformed_compound_suffixes() {
        for selector in ["*.", "*#", "*[]", "*[ ]", "*[", "*[data-x", "*:", "*::", "*:not(", "*:not()", "*.foo?", "*div"] {
            assert!(parse_selector(selector).is_empty(), "通配符不得吞掉空/坏限定条件: {selector:?}");
            assert!(parse_css(&format!("{selector} {{ padding: 0 }}")).rules.is_empty(), "{selector:?}");
        }
    }

    #[test]
    fn functional_pseudo_keeps_its_argument() {
        let chain = parse_selector(".a:not(.disabled)");
        assert_eq!(chain[0].pseudos, vec![":not(.disabled)"]);
    }

    #[test]
    fn media_rules_are_expanded_and_tagged_not_dropped_silently() {
        let css = parse_css("@media (max-width: 600px) { .a { color: red } }");
        assert_eq!(css.rules.len(), 1);
        assert_eq!(css.rules[0].media, "@media (max-width: 600px)");
        assert_eq!(css.at_rules.len(), 1);
        assert_eq!(css.at_rules[0].name, "@media");
        assert_eq!(summarize(&css.rules, &css.at_rules).media_scoped, 1);
    }

    #[test]
    fn astral_codepoints_are_not_selector_ident_chars() {
        // 照抄 JS 的 BMP 上界：astral 字符在 compound 里按未知字符跳过
        let chain = parse_selector(".a\u{1f600}b");
        assert_eq!(chain[0].classes, vec!["a"]);
        assert_eq!(chain[0].tag, "b");
    }

    #[test]
    fn unknown_prelude_semicolon_without_at_is_ignored() {
        let css = parse_css("garbage; a { color: red }");
        assert_eq!(css.rules.len(), 1);
        assert!(css.at_rules.is_empty());
    }

    #[test]
    fn stats_counts_repeat_across_rules() {
        let css = parse_css(".a .b { color: red } .a { color: blue; color: green }");
        let s = summarize(&css.rules, &css.at_rules);
        assert_eq!(s.classes[0], ("a".to_string(), 2));
        assert_eq!(s.props.iter().find(|p| p.0 == "color").unwrap().1, 3);
    }

    // ── 以下五条逐条移植自 `tools/vue-nativec/test-css.mjs`（第十五批 C）──
    // 那个 `node --test` 文件随 css.mjs 一起删除；判据不随之消失，改在这里锁。

    #[test]
    fn comments_are_replaced_by_one_space_but_survive_inside_strings() {
        // 原断言 1：`a/*x*/b` 去注释后按空白剥掉得 `ab`；字符串里的 `/*` 不是注释起始；
        // 未闭合的注释吞到结尾（`/* trailing` 那种手滑不会把半截注释当正文）。
        assert_eq!(drop_ws(&strip_comments("a/*x*/b")), "ab");
        assert_eq!(strip_comments("content: \"/* not comment */\""), "content: \"/* not comment */\"");
        assert_eq!(trim(&strip_comments(".a{color:red}/* trailing")), ".a{color:red}");
    }

    #[test]
    fn split_top_stops_at_depth_zero_only() {
        // 原断言 2：括号、`[...]`、引号内部的分隔符都不算切分点。
        assert_eq!(split_top("a,b", ','), vec!["a", "b"]);
        assert_eq!(split_top("rgb(1,2,3)", ','), vec!["rgb(1,2,3)"]);
        assert_eq!(split_top(":not(.a,.b)", ','), vec![":not(.a,.b)"]);
        assert_eq!(split_top("\"a,b\",c", ','), vec!["\"a,b\"", "c"]);
    }

    #[test]
    fn parse_decls_keeps_order_custom_props_and_colons_in_values() {
        // 原断言 3：属性/值、!important、`--x` 自定义属性、值里含冒号（url(a:b)）。
        let d = parse_decls("width: 240px; color: red !important; --x: 1; background: url(a:b)");
        let got: Vec<(&str, &str, bool)> = d.iter().map(|x| (x.prop.as_str(), x.value.as_str(), x.important)).collect();
        assert_eq!(
            got,
            vec![
                ("width", "240px", false),
                ("color", "red", true),
                ("--x", "1", false),
                ("background", "url(a:b)", false),
            ]
        );
    }

    #[test]
    fn parse_selector_covers_descendant_compound_pseudo_and_id() {
        // 原断言 4：后代/子代组合符、复合 class、伪类与伪元素分列、id、属性选择器。
        let chain = parse_selector(".pane > .tab.active:hover::before");
        assert_eq!(chain.len(), 2);
        assert_eq!(chain[0].classes, vec!["pane"]);
        assert_eq!(chain[0].combinator, "");
        assert_eq!(chain[1].classes, vec!["tab", "active"]);
        assert_eq!(chain[1].combinator, ">");
        assert_eq!(chain[1].pseudos, vec![":hover"]);
        assert_eq!(chain[1].pseudo_elements, vec!["::before"]);

        let d = parse_selector("div#root .a .b");
        assert_eq!(d[0].tag, "div");
        assert_eq!(d[0].id, "root");
        assert_eq!(d[1].combinator, " ");
        assert_eq!(d[2].classes, vec!["b"]);

        let attr = parse_selector("input[type=\"number\"]");
        assert_eq!(attr[0].attrs, vec!["type=\"number\""]);
    }

    #[test]
    fn selector_list_expands_and_keyframes_body_never_leaks_into_rules() {
        // 原断言 5：顶层规则、选择器列表逗号展开、@media 递归并把条件带到规则上、
        // @keyframes 只记 at 规则不进规则表。
        let css = parse_css(
            "/* c */\n.a { width: 10px; height: 20px }\n.b, .c { color: red }\n\
             @media (max-width: 600px) { .a { width: 5px } }\n\
             @keyframes spin { from { transform: rotate(0) } to { transform: rotate(1turn) } }\n",
        );
        let flat: Vec<String> = css
            .rules
            .iter()
            .map(|r| format!("{}@{}", r.selector, if r.media.is_empty() { "-" } else { &r.media }))
            .collect();
        for want in [".a@-", ".b@-", ".c@-", ".a@@media (max-width: 600px)"] {
            assert!(flat.iter().any(|l| l == want), "缺 {want}：{flat:?}");
        }
        assert_eq!(
            css.rules.iter().find(|r| r.selector == ".a" && r.media.is_empty()).unwrap().decls.len(),
            2
        );
        assert!(css.rules.iter().all(|r| !r.selector.contains("from")), "keyframes 内部声明混进了规则表");
        assert!(css.at_rules.iter().any(|a| a.name == "@keyframes"));
        assert!(css.at_rules.iter().any(|a| a.name == "@media"));
    }

    #[test]
    fn keyframes_body_parses_stops_and_drops_invalid_selectors() {
        let css = parse_css(
            "@keyframes spin { from { opacity: 0 } 12.5%, TO { opacity: 1; transform: rotate(1turn) } \
             broken { color: red } -5% { color: blue } 110% { color: lime } }\n.card { color: #123 }",
        );
        assert!(css.rules.iter().all(|r| r.selector == ".card"), "keyframes 内部声明混进了规则表");
        let kf = css.at_rules.iter().find(|a| a.name == "@keyframes").expect("keyframes at rule");
        let stops: Vec<(u32, Vec<&str>)> = kf.keyframes.iter()
            .map(|s| (s.progress, s.decls.iter().map(|d| d.prop.as_str()).collect())).collect();
        assert_eq!(stops, [(0, vec!["opacity"]), (1250, vec!["opacity", "transform"]), (10000, vec!["opacity", "transform"])],
            "from/to/percent with shared blocks; invalid, negative and over-100% selectors are dropped: {stops:?}");
        assert_eq!(kf.keyframes[0].decls[0].value, "0");
        assert_eq!(kf.keyframes[1].decls[0].value, "1");
        assert_eq!(kf.keyframes[1].decls[1].value, "rotate(1turn)");
    }

    #[test]
    fn keyframes_inside_media_keep_their_condition_and_nested_bodies_never_leak() {
        let css = parse_css("@media (x) { @keyframes spin { from { opacity: 0 } } }");
        let kf = css.at_rules.iter().find(|a| a.name == "@keyframes").expect("keyframes at rule");
        assert_eq!(kf.media, "@media (x)");
        assert_eq!(kf.keyframes.len(), 1);
        assert_eq!(kf.keyframes[0].progress, 0);
    }

    #[test]
    fn summarize_matches_the_js_counts_exactly() {
        // 原断言 6：rules 计数按展开后的选择器条数；class/属性按**出现次数**累加。
        let css = parse_css(".a.b{width:1px} .a{color:red} .a{color:blue}");
        let s = summarize(&css.rules, &css.at_rules);
        assert_eq!(s.rules, 3);
        assert_eq!(s.classes.iter().find(|c| c.0 == "a").unwrap().1, 3);
        assert_eq!(s.classes.iter().find(|c| c.0 == "b").unwrap().1, 1);
        assert_eq!(s.props.iter().find(|p| p.0 == "color").unwrap().1, 2);
        assert_eq!(s.props.iter().find(|p| p.0 == "width").unwrap().1, 1);
    }
}

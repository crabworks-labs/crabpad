//! CSS parser and native table encoder shared by product tooling and standalone projects.
pub mod css;
pub mod table;
pub mod media;

/// Bounded identifier subset shared by both native keyframe outputs.
pub fn keyframe_name(prelude: &str) -> Option<&str> {
    let (at, name) = prelude.split_once(char::is_whitespace)?;
    let name = name.trim();
    let lower = name.to_ascii_lowercase();
    let first = name.as_bytes().first()?;
    (at.eq_ignore_ascii_case("@keyframes") && name.len() <= 128
        && !matches!(lower.as_str(), "none" | "initial" | "inherit" | "unset" | "revert" | "revert-layer" | "default")
        && (first.is_ascii_alphabetic() || *first == b'_' || *first == b'-' && name.as_bytes().get(1).is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_'))
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))).then_some(name)
}

pub fn keyframe_rows(at: &css::AtRule) -> Result<String, String> {
    let name = keyframe_name(&at.prelude).ok_or_else(|| format!("unsupported or invalid keyframes name in {}", at.prelude))?;
    if at.keyframes.len() > 1024 || at.keyframes.iter().any(|stop| stop.decls.len() > 256) {
        return Err(format!("keyframes {name} exceeds the 1024 stop / 256 declaration limit"));
    }
    let mut output = format!("@keyframes\t{name}\n");
    for stop in &at.keyframes {
        let mut row = vec![format!("@{name}"), stop.progress.to_string()];
        for decl in stop.decls.iter().filter(|decl| !decl.important) {
            row.push(table::clean(&decl.prop)); row.push(table::clean(&decl.value));
        }
        if row.len() > 2 { output.push_str(&row.join("\t")); output.push('\n'); }
    }
    Ok(output)
}

pub fn conditional_rows(condition:&str, rows:&str) -> Result<String,String> {
    if condition.is_empty() { return Ok(rows.to_string()); }
    Ok(format!("@media\t{}\n{rows}@endmedia\n",media::encode(condition)?))
}

pub fn supported_selector(chain: &[css::Compound]) -> bool {
    !chain.is_empty() && chain.len() <= 128 && chain.iter().all(|part| {
        part.pseudo_elements.is_empty()
            && part.attrs.iter().all(|attribute| {
                attribute.len() <= 2048 && !attribute.contains(['~', '|', '^', '$', '*'])
            })
            && part.pseudos.iter().all(|pseudo| supported_pseudo(pseudo, true))
    })
}

fn supported_pseudo(pseudo: &str, functions: bool) -> bool {
    if matches!(pseudo, ":root" | ":hover" | ":focus" | ":focus-within" | ":active" | ":disabled"
        | ":enabled" | ":checked" | ":empty" | ":first-child" | ":last-child" | ":only-child") { return true; }
    for prefix in [":nth-child(", ":nth-last-child("] {
        if let Some(expression) = pseudo.strip_prefix(prefix).and_then(|value| value.strip_suffix(')')) {
            if expression.len() > 64 { return false; }
            if matches!(expression, "odd" | "even") { return true; }
            let number = |value: &str| value.parse::<i64>().ok().is_some_and(|value| value.unsigned_abs() <= 1_000_000);
            return if let Some((a, b)) = expression.split_once('n') {
                (matches!(a, "" | "+" | "-") || number(a)) && (b.is_empty() || number(b))
            } else { number(expression) };
        }
    }
    if functions {
        for prefix in [":is(", ":where(", ":not("] {
            if let Some(argument) = pseudo.strip_prefix(prefix).and_then(|value| value.strip_suffix(')')) {
                if argument.len() > 2048 { return false; }
                let arguments = css::split_top(argument, ',');
                return !arguments.is_empty() && arguments.len() <= 16 && arguments.iter().all(|argument| {
                    let chain = css::parse_selector(argument);
                    chain.len() == 1 && chain[0].pseudo_elements.is_empty()
                        && chain[0].pseudos.iter().all(|pseudo| supported_pseudo(pseudo, false))
                        && chain[0].attrs.iter().all(|attribute| !attribute.contains(['~', '|', '^', '$', '*']))
                });
            }
        }
    }
    false
}

pub fn compile(source: &str) -> Result<String, String> {
    compile_named(source, "<css>")
}

pub fn compile_named(source: &str, name: &str) -> Result<String, String> {
    if source.len() > 4 * 1024 * 1024 { return Err("CSS input exceeds the 4MiB limit".into()); }
    let parsed = css::parse_css(source);
    let mut diagnostics = parsed.diagnostics.iter().map(|diagnostic| format!(
        "{name}:{}:{} {} {}", diagnostic.location.line, diagnostic.location.column, diagnostic.code, diagnostic.context
    )).collect::<Vec<_>>();
    for rule in &parsed.rules {
        if !supported_selector(&rule.chain) {
            diagnostics.push(format!("{name}:{}:{} CSS_UNSUPPORTED_SELECTOR {}",
                rule.location.line, rule.location.column, rule.selector));
        }
    }
    if !diagnostics.is_empty() { return Err(diagnostics.join("\n")); }
    if parsed.at_rules.iter().filter(|at| at.name == "@keyframes").count() > 128 {
        return Err("CSS exceeds the 128 keyframe definition limit".into());
    }
    for at in &parsed.at_rules {
        if at.name == "@media" {
            media::encode(&if at.media.is_empty() { at.prelude.clone() } else { format!("{} && {}",at.media,at.prelude) })?;
        } else if at.name == "@keyframes" {
            if !at.media.is_empty() { media::encode(&at.media)?; }
        } else {
            return Err(format!("at-rule {} is not supported by the current table format", at.name));
        }
    }
    if parsed.rules.is_empty() && parsed.at_rules.is_empty()
        && !css::strip_comments(source).trim().is_empty() {
        return Err("CSS produced no supported rules".into());
    }
    let mut output = String::new();
    for at in parsed.at_rules.iter().filter(|at| at.name == "@keyframes") {
        let row = keyframe_rows(at)?;
        output.push_str(&conditional_rows(&at.media,&row)?);
    }
    for rule in &parsed.rules {
        if let Some(row) = table::rule_row(rule) {
            output.push_str(&conditional_rows(&rule.media,&format!("{row}\n"))?);
        }
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::compile;

    #[test]
    fn compile_emits_keyframe_rows_before_rules_and_keeps_rejections() {
        let table = compile("@keyframes Spin { from { opacity: 0 } to { opacity: 1 } } .card { color: #fff }").unwrap();
        assert_eq!(table, "@keyframes\tSpin\n@Spin\t0\topacity\t0\n@Spin\t10000\topacity\t1\n1000\t,,,card,,,\tcolor\t#fff\n");
        for source in ["@media (x) { .a { color: #fff } }",
            "@font-face { src: url(x) }", "@supports (x) { .a { color: #fff } }"] {
            assert!(compile(source).is_err(), "must reject: {source}");
        }
        assert_eq!(compile("/* only comments */").unwrap(), "", "comment-only input is an empty table, not an error");
        assert!(compile("only garbage here").is_err());
        assert!(compile("@keyframes spin { broken { opacity: 0 } } .card { color: #fff }").unwrap()
            == "@keyframes\tspin\n1000\t,,,card,,,\tcolor\t#fff\n", "an empty definition keeps its replacement boundary");
    }
}

use crate::css::{self, Compound};

pub fn comb_code(c: &str) -> &'static str {
    match c { "" => "", " " => "d", ">" => "c", "+" => "a", "~" => "s", _ => "d" }
}

pub fn clean(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut run = false;
    for c in s.chars() {
        if c == '\t' || c == '\r' || c == '\n' { run = true; continue; }
        if run { out.push(' '); run = false; }
        out.push(c);
    }
    if run { out.push(' '); }
    css::trim(&out).to_string()
}

pub fn spec_of(chain: &[Compound]) -> u64 {
    spec_parts(chain, 0)
}

fn spec_parts(chain: &[Compound], depth: usize) -> u64 {
    if depth > 16 { return 0; }
    let mut spec = 0;
    for c in chain {
        spec += u64::from(!c.id.is_empty()) * 1_000_000;
        spec += (c.classes.len() + c.attrs.len()) as u64 * 1_000;
        for pseudo in &c.pseudos {
            if pseudo.starts_with(":where(") { continue; }
            let argument = pseudo.strip_prefix(":not(").or_else(|| pseudo.strip_prefix(":is("))
                .and_then(|rest| rest.strip_suffix(')'));
            spec += match argument {
                Some(argument) => css::split_top(argument, ',').iter()
                    .map(|selector| spec_parts(&css::parse_selector(selector), depth + 1)).max().unwrap_or(0),
                None => 1_000,
            };
        }
        spec += c.pseudo_elements.len() as u64;
        if !c.tag.is_empty() && c.tag != "*" { spec += 1; }
    }
    spec
}

pub fn chain_code(chain: &[Compound]) -> String {
    chain.iter().map(|c| format!("{},{},{},{},{},{},{}", comb_code(&c.combinator), c.tag, c.id,
        c.classes.join(" "), c.pseudos.iter().map(|pseudo| pseudo.replace(',', "%2C")).collect::<Vec<_>>().join(" "), c.pseudo_elements.join(" "),
        c.attrs.iter().map(|a| clean(a).replace(',', "%2C")).collect::<Vec<_>>().join(" ")))
        .collect::<Vec<_>>().join("|")
}

pub fn rule_row(rule: &css::Rule) -> Option<String> {
    if rule.decls.is_empty() { return None; }
    let mut row = vec![spec_of(&rule.chain).to_string(), chain_code(&rule.chain)];
    for decl in &rule.decls {
        row.push(format!("{}{}",if decl.important { "!" } else { "" },clean(&decl.prop)));
        row.push(clean(&decl.value));
    }
    Some(row.join("\t"))
}

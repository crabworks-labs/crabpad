//! Bounded author media queries encoded as a postfix predicate program.

fn feature(source: &str) -> Result<String, String> {
    let (name,value) = source.split_once(':').ok_or("expected media feature:value")?;
    let (name,value) = (name.trim(),value.trim());
    match name {
        "prefers-color-scheme" => match value { "dark" => Ok("dark".into()), "light" => Ok("dark !".into()), _ => Err("unsupported color scheme".into()) },
        "prefers-reduced-motion" => match value { "reduce" => Ok("motion".into()), "no-preference" => Ok("motion !".into()), _ => Err("unsupported motion preference".into()) },
        "orientation" => match value { "landscape" => Ok("landscape".into()), "portrait" => Ok("landscape !".into()), _ => Err("unsupported orientation".into()) },
        "min-width" | "max-width" | "width" | "min-height" | "max-height" | "height" => {
            let number = if value == "0" { Some(0.0) } else { value.strip_suffix("px").and_then(|value| value.trim().parse::<f32>().ok()) }
                .filter(|value| value.is_finite() && *value >= 0.0).ok_or("media sizes require finite nonnegative px")?;
            let axis = if name.ends_with("width") { 'w' } else { 'h' };
            let operator = if name.starts_with("min-") { ">=" } else if name.starts_with("max-") { "<=" } else { "=" };
            Ok(format!("{axis}{operator}{number}"))
        },
        _ => Err(format!("unsupported media feature {name}")),
    }
}

fn query(source: &str) -> Result<String,String> {
    let mut rest = source.trim();
    let negated = rest.strip_prefix("not ").is_some();
    if negated { rest = rest[4..].trim_start(); }
    else if let Some(value) = rest.strip_prefix("only ") { rest = value.trim_start(); }
    let mut output = Vec::new();
    if !rest.starts_with('(') {
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let kind = &rest[..end];
        if !matches!(kind,"all" | "screen" | "print") { return Err(format!("unsupported media type {kind}")); }
        output.push(kind.to_string());
        rest = rest[end..].trim_start();
    }
    let mut count = output.len();
    while !rest.is_empty() {
        if count > 0 { rest = rest.strip_prefix("and ").ok_or("expected media and conjunction")?.trim_start(); }
        let inner = rest.strip_prefix('(').ok_or("expected parenthesized media feature")?;
        let end = inner.find(')').ok_or("unterminated media feature")?;
        if inner[..end].contains(['(',')']) { return Err("nested media feature is unsupported".into()); }
        output.push(feature(inner[..end].trim())?);
        if count > 0 { output.push("&".into()); }
        count += 1;
        if count > 32 { return Err("media query exceeds 32 features".into()); }
        rest = inner[end+1..].trim_start();
    }
    if count == 0 { return Err("empty media query".into()); }
    if negated { output.push("!".into()); }
    Ok(output.join(" "))
}

pub fn encode(source: &str) -> Result<String,String> {
    if source.len() > 2048 { return Err("media query exceeds 2048 bytes".into()); }
    let source = source.to_ascii_lowercase();
    let mut output = Vec::new();
    for (group_index,group) in source.split(" && ").enumerate() {
        if group_index >= 16 { return Err("media nesting exceeds 16 groups".into()); }
        let body = group.trim().strip_prefix("@media ").ok_or("only @media conditional groups are supported")?;
        let queries:Vec<_> = body.split(',').collect();
        if queries.len() > 16 { return Err("media list exceeds 16 alternatives".into()); }
        for (index,source) in queries.into_iter().enumerate() {
            output.push(query(source)?);
            if index > 0 { output.push("|".into()); }
        }
        if group_index > 0 { output.push("&".into()); }
    }
    let code = output.join(" ");
    if code.split_whitespace().count() > 256 { return Err("media predicate exceeds 256 instructions".into()); }
    Ok(code)
}

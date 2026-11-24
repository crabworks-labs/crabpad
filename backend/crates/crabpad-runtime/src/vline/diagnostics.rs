//! Author CSS diagnostics use the same bounded declaration parser as rendering.

use serde::Serialize;
use super::style::{Style, Dim, SizeMath, normalize_key, parse_color, parse_dim};

#[derive(Debug, Serialize)]
pub struct Declaration {
    pub file: String,
    pub line: usize,
    pub column: usize,
    pub selector: String,
    pub property: String,
    pub value: String,
    pub status: &'static str,
    pub reason: &'static str,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub declarations: Vec<Declaration>,
    pub failures: usize,
}

pub fn declaration_capability(key: &str, value: &str) -> (&'static str, &'static str) {
    let key = normalize_key(key);
    let value = value.trim();
    if value.is_empty() || value.len() > 8192 { return ("invalid", "empty or oversized value"); }
    if key.starts_with("--") { return ("bounded", "custom property; resolved in the element variable environment"); }
    if !Style::recognizes_property(&key) { return ("unsupported", "property has no native declaration consumer"); }
    if matches!(key.as_str(), "filter" | "word-break" | "content" | "border-collapse"
        | "font-variant-numeric" | "color-scheme" | "background-clip" | "-webkit-background-clip" | "background-size"
        | "-webkit-appearance" | "-moz-appearance" | "appearance" | "-webkit-app-region" | "resize"
        | "accent-color" | "vertical-align" | "-webkit-text-fill-color") {
        return ("unsupported", "registered name without a layout, paint or input consumer");
    }
    if value.contains("var(") {
        return if balanced_functions(value) {
            ("bounded", "variable-dependent value; the element environment is required before value validation")
        } else { ("invalid", "unbalanced variable expression") };
    }
    if matches!(key.as_str(), "user-select" | "-webkit-user-select") && value.eq_ignore_ascii_case("contain") {
        return ("unsupported", "selection containment is outside the native text-selection contract");
    }
    if matches!((key.as_str(), value), ("display", "contents" | "table" | "table-row" | "table-cell")
        | ("visibility", "collapse") | ("white-space", "break-spaces") | ("text-align", "justify" | "start" | "end")
        | ("cursor", "none")) {
        return ("unsupported", "CSS form outside the current native contract");
    }
    if matches!(key.as_str(), "background" | "background-color") && (value.contains("gradient(") || value.contains("url(")) {
        return ("unsupported", "background painting consumes solid colors only");
    }
    if key.starts_with("outline") && (value == "inherit" || value.split_whitespace().any(|token|
        matches!(token, "auto" | "dotted" | "dashed" | "double" | "groove" | "ridge" | "inset" | "outset"))) {
        return ("unsupported", "outline supports solid/none, lengths and currentColor only");
    }
    if value.ends_with('%') && matches!(key.as_str(), "font-size" | "line-height" | "stroke-width") {
        return ("unsupported", "percentage has no property-specific font or SVG reference consumer");
    }
    if key == "opacity" && value == "inherit" {
        return ("unsupported", "explicit opacity inheritance is not implemented");
    }
    if key.starts_with("border") && !key.ends_with("radius") && value.split_whitespace().any(|token|
        matches!(token, "dotted" | "dashed" | "double" | "groove" | "ridge" | "inset" | "outset")) {
        return ("unsupported", "border consumer supports solid/none, not this line style");
    }
    if !value.contains('%') && ["calc(", "min(", "max(", "clamp("].iter().any(|prefix| value.starts_with(prefix)) {
        if let Some(resolved) = super::cssrules::resolve_value_vp(&Default::default(), value,
            Some(super::cssrules::Viewport { w: 960.0, h: 640.0 }), None).filter(|resolved| resolved != value) {
            let (status, _) = declaration_capability(&key, &resolved);
            return if matches!(status, "supported" | "bounded") {
                ("bounded", "computed expression validated through the native value resolver")
            } else { (status, "computed expression does not produce a value consumed by this property") };
        }
    }
    if !value.contains('%') && (value.contains("vw") || value.contains("vh")) {
        let viewport = super::cssrules::Viewport { w: 960.0, h: 640.0 };
        return match super::cssrules::resolve_value_vp(&Default::default(), value, Some(viewport), None) {
            Some(resolved) => {
                let (status, _) = declaration_capability(&key, &resolved);
                if matches!(status, "supported" | "bounded") { ("bounded", "viewport-dependent expression; actual value is recomputed each frame") }
                else { (status, "viewport expression does not produce a value consumed by this property") }
            },
            None => ("invalid", "viewport expression is not supported by the native value resolver"),
        };
    }
    let mut style = Style::default();
    let wide = matches!(value.to_ascii_lowercase().as_str(), "inherit" | "initial" | "unset");
    if wide {
        return if style.apply(&key, value) {
            ("bounded", "property-specific CSS-wide reset or inheritance; not a general CSS-wide guarantee")
        } else { ("unsupported", "CSS-wide value is not implemented for this property") };
    }
    let number = |value: &str| value.parse::<f32>().ok().filter(|value| value.is_finite());
    let length = |value: &str, signed: bool, auto: bool| {
        if value == "auto" { return auto; }
        if value.starts_with("calc(") { return super::style::parse_calc_inset(value).is_some(); }
        let dim = if let Some(value) = value.strip_suffix("em") {
            number(value).map(Dim::Px)
        } else {
            match parse_dim(value) { Dim::Auto => None, value => Some(value) }
        };
        dim.is_some_and(|dim| match dim {
            Dim::Px(value) | Dim::Percent(value) => value.is_finite() && value.abs() <= 1_000_000.0 && (signed || value >= 0.0),
            Dim::Auto => auto,
        })
    };
    let words = super::style::split_grid_tokens(value);
    let valid = match key.as_str() {
        "width" | "height" | "min-width" | "min-height" | "max-width" | "max-height" =>
            length(value, false, true) || SizeMath::parse(value).is_some(),
        "flex-basis" => length(value, false, true),
        "top" | "right" | "bottom" | "left" => length(value, true, true),
        "inset" => (1..=4).contains(&words.len()) && words.iter().all(|value| length(value, true, true)),
        "padding" | "margin" => (1..=4).contains(&words.len()) && words.iter().all(|value| length(value, key == "margin", key == "margin")),
        "gap" => (1..=2).contains(&words.len()) && words.iter().all(|value| length(value, false, false)),
        "padding-top" | "padding-right" | "padding-bottom" | "padding-left" | "row-gap" | "column-gap" => length(value, false, false),
        "margin-top" | "margin-right" | "margin-bottom" | "margin-left" => length(value, true, true),
        "box-sizing" => matches!(value, "content-box" | "border-box"),
        "display" => matches!(value, "none" | "block" | "flow-root" | "flex" | "inline-flex" | "inline" | "inline-block" | "grid" | "inline-grid"),
        "position" => matches!(value, "static" | "relative" | "absolute" | "fixed" | "sticky"),
        "visibility" => matches!(value, "visible" | "hidden"),
        "pointer-events" => matches!(value, "auto" | "none" | "all"),
        "cursor" => matches!(value, "auto" | "default" | "pointer" | "text"),
        "overflow" => (1..=2).contains(&words.len()) && words.iter().all(|value| overflow(value)),
        "overflow-x" | "overflow-y" => overflow(value),
        "z-index" => value == "auto" || value.parse::<i32>().is_ok(),
        "flex-grow" | "flex-shrink" => number(value).is_some_and(|value| value >= 0.0),
        "flex-wrap" => matches!(value, "nowrap" | "wrap" | "wrap-reverse"),
        "flex-direction" => matches!(value, "row" | "column"),
        "align-items" | "align-self" | "justify-items" | "justify-self" => matches!(value,
            "auto" | "normal" | "stretch" | "flex-start" | "start" | "self-start" | "center" | "flex-end" | "end" | "self-end"),
        "align-content" | "justify-content" => matches!(value,
            "normal" | "stretch" | "flex-start" | "start" | "center" | "flex-end" | "end" | "space-between" | "space-around" | "space-evenly"),
        "opacity" | "fill-opacity" | "stroke-opacity" => number(value.strip_suffix('%').unwrap_or(value)).is_some(),
        "color" | "background" | "background-color" | "__placeholder-color" =>
            value.eq_ignore_ascii_case("currentcolor") || value == "none" && key == "background"
                || parse_color(value).is_some_and(|color| color.iter().all(|value| value.is_finite())),
        "font-size" => length(value, false, false),
        "font-weight" => matches!(value, "normal" | "bold" | "bolder" | "lighter") || number(value).is_some_and(|value| (1.0..=1000.0).contains(&value)),
        "font-family" => !super::style::parse_font_family(value).is_empty(),
        "line-height" => length(value, false, false) || number(value).is_some_and(|value| value >= 0.0),
        "white-space" => matches!(value, "normal" | "nowrap" | "pre" | "pre-wrap" | "pre-line"),
        "text-overflow" => matches!(value, "clip" | "ellipsis"),
        "text-align" => matches!(value, "left" | "center" | "right"),
        "fill" | "stroke" => super::style::SvgPaint::parse(value).is_some(),
        "stroke-width" => length(value, false, false),
        "transform" => super::transform::Transform::parse(value).is_ok(),
        "transform-origin" => super::transform::TransformOrigin::parse(value).is_some(),
        "grid-template-columns" | "grid-template-rows" => super::style::parse_grid_template(value).is_some(),
        "grid-template-areas" => super::style::parse_grid_areas(value).is_some(),
        "grid-row" | "grid-column" => super::style::parse_grid_line_pair(value).is_some(),
        _ => style.apply(&key, value),
    };
    if !valid { return ("invalid", "value cannot be parsed by the native declaration subset"); }
    if key == "pointer-events" && value == "all" {
        return ("bounded", "native hit-enabled alias; not SVG painted-area pointer semantics");
    }
    if matches!(key.as_str(), "opacity" | "visibility" | "pointer-events" | "box-sizing") {
        ("supported", "consumed by the native presentation contract")
    } else {
        ("bounded", "consumed within the documented CSS, layout, drawing or input subset")
    }
}

fn overflow(value: &str) -> bool { matches!(value, "visible" | "hidden" | "clip" | "scroll" | "auto" | "overlay") }

fn balanced_functions(value: &str) -> bool {
    let (mut depth, mut quote, mut escape) = (0usize, None, false);
    for ch in value.chars() {
        if escape { escape = false; continue; }
        if ch == '\\' { escape = true; continue; }
        if let Some(q) = quote { if ch == q { quote = None; } continue; }
        if matches!(ch, '\'' | '"') { quote = Some(ch); }
        else if ch == '(' { depth += 1; if depth > 16 { return false; } }
        else if ch == ')' { if depth == 0 { return false; } depth -= 1; }
    }
    depth == 0 && quote.is_none() && !escape
}

pub fn audit(table: &str, file: &str) -> Result<Report, String> {
    if table.len() > 8 * 1024 * 1024 { return Err("CSS diagnostic table exceeds 8MiB".into()); }
    let mut report = Report { declarations: Vec::new(), failures: 0 };
    let mut source = (file.to_string(), 1, 1, String::new());
    for (line, row) in table.lines().enumerate() {
        if row.is_empty() { continue; }
        let fields = row.split('\t').collect::<Vec<_>>();
        if fields[0] == "#source" {
            if fields.len() != 5 { return Err(format!("{file}:{} invalid CSS source metadata", line + 1)); }
            let position = |value: &str| value.parse::<usize>().ok().filter(|value| *value > 0 && *value <= 10_000_000);
            source = (fields[1].to_string(), position(fields[2]).ok_or("invalid CSS source line")?,
                position(fields[3]).ok_or("invalid CSS source column")?, fields[4].to_string());
            continue;
        }
        if row.starts_with('#') || matches!(fields[0], "@media" | "@endmedia" | "@keyframes") { continue; }
        if fields.len() < 4 || fields.len() % 2 != 0 || fields.len() > 514 {
            return Err(format!("{file}:{} malformed CSS declaration row", line + 1));
        }
        if !row.starts_with('@') && fields[0].parse::<u32>().is_err() {
            return Err(format!("{file}:{} invalid CSS specificity", line + 1));
        }
        for pair in fields[2..].chunks_exact(2) {
            let property = pair[0].strip_prefix('!').unwrap_or(pair[0]);
            let (status, reason) = declaration_capability(property, pair[1]);
            report.failures += usize::from(matches!(status, "unsupported" | "invalid"));
            report.declarations.push(Declaration {
                file: source.0.clone(), line: source.1, column: source.2,
                selector: if source.3.is_empty() { fields[1].to_string() } else { source.3.clone() },
                property: property.to_string(), value: pair[1].to_string(), status, reason,
            });
            if report.declarations.len() > 65_536 { return Err("CSS diagnostic declaration limit exceeded".into()); }
        }
    }
    Ok(report)
}

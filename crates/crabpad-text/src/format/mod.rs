//! 文本格式化器（A.20）：供 `formatTextReq` 调用，不依赖窗口或编辑器。

mod json;
mod markdown;
mod sql;
mod xml;

pub use json::{escape_json, format_json, minify_json, unescape_json, validate_json};
pub use markdown::format_md;
pub use sql::format_sql;
pub use xml::format_xml;

/// 按 `(format, action)` 分派文本格式化操作（与老架构 `FormatTextReq` 同口径）。
pub fn dispatch_format(format: &str, action: &str, text: &str) -> Result<String, String> {
    match (format, action) {
        ("json", "format") => format_json(text),
        ("json", "minify") => minify_json(text),
        ("json", "escape") => escape_json(text),
        ("json", "unescape") => unescape_json(text),
        ("sql", "format") => format_sql(text),
        ("markdown", "format") => Ok(format_md(text)),
        ("xml", "format") => format_xml(text),
        _ => Err(format!("不支持的格式化操作: {format}/{action}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_and_jsonc_format_minify_escape_unescape() {
        let pretty = format_json(r#"{"a":1,"b":[true,false]}"#).unwrap();
        assert_eq!(pretty, "{\n  \"a\": 1,\n  \"b\": [\n    true,\n    false\n  ]\n}");
        let jsonc = "{\n  // 注释\n  \"a\": 1,\n}\n";
        let formatted_jsonc = format_json(jsonc).unwrap();
        assert!(formatted_jsonc.contains("// 注释"), "{formatted_jsonc}");
        assert!(!formatted_jsonc.contains("1,\n}"), "{formatted_jsonc}");
        let minified = minify_json(jsonc).unwrap();
        assert_eq!(minified, r#"{"a":1}"#);
        let escaped = escape_json(jsonc).unwrap();
        assert_eq!(escaped, r#""{\"a\":1}""#);
        let unescaped = unescape_json(&escaped).unwrap();
        assert_eq!(unescaped, r#"{"a":1}"#);
        assert!(unescape_json("123").is_err());
    }

    #[test]
    fn sql_md_xml_format_roundtrip_and_errors() {
        assert_eq!(
            format_sql("select 姓名,b from 用户表 where x>=1 and y<>2").unwrap(),
            "SELECT 姓名,\n       b\nFROM 用户表\nWHERE x >= 1\n  AND y <> 2"
        );
        assert!(format_sql("select 'unclosed").is_err());
        assert_eq!(format_md("正文\n# 标题\n\n\n\n* 列表  "), "正文\n\n# 标题\n\n- 列表");
        assert_eq!(
            format_xml("<root><item  id=\"1\">你好</item></root>").unwrap(),
            "<root>\n  <item id=\"1\">你好</item>\n</root>"
        );
        assert!(format_xml("<root><unclosed></root>").is_err());
    }

    #[test]
    fn dispatch_format_routes_all_supported_pairs() {
        assert!(dispatch_format("json", "format", r#"{"x":1}"#).is_ok());
        assert!(dispatch_format("json", "minify", r#"{"x": 1}"#).is_ok());
        assert!(dispatch_format("json", "escape", r#"{"x":1}"#).is_ok());
        assert!(dispatch_format("json", "unescape", r#""{\"x\":1}""#).is_ok());
        assert!(dispatch_format("sql", "format", "select 1").is_ok());
        assert!(dispatch_format("markdown", "format", "# H").is_ok());
        assert!(dispatch_format("xml", "format", "<a/>").is_ok());
        assert!(dispatch_format("sql", "minify", "select 1").is_err());
        assert!(dispatch_format("unknown", "format", "x").is_err());
    }
}

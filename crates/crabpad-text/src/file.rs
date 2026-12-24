//! 文件格式元数据（与宿主/大文件共用的五值显示口径）。

/// 只有明确的另存为/确认重建可以创建文件。不先 exists 后 write，以免已移走的文件被悄悄重建。
pub fn write_document(path: &std::path::Path, text: &str, encoding: &str,
    bom: Option<bool>, create: bool) -> std::io::Result<bool> {
    use std::io::Write;
    let bom = crate::codec::save_bom(encoding, bom);
    let bytes = crate::codec::save_encode_with_bom(text, encoding, bom);
    let mut file = std::fs::OpenOptions::new().write(true).create(create).truncate(true).open(path)?;
    file.write_all(&bytes)?;
    Ok(bom)
}

/// 宿主「纯文本识别名」——**逐字照抄老 `lang.rs::Format::name` 的五个值**
/// （Plain/Markdown/Json/Log/Sql，见旧 src/lang.rs:126-149）。
///
/// 为什么不用插件语言显示名：前端 `ui/src/stores/documents.ts` 的语义是
/// 「宿主只报『纯文本』时，用**插件语言名**升级状态栏显示」。若宿主对 .rs/.xml 直接
/// 报 "Rust"/"XML"，前端就不再走插件专名分支，显示名会与老版漂移。
pub fn file_format_display(ext: &str) -> &'static str {
    match ext.to_ascii_lowercase().as_str() {
        "md" | "markdown" => "Markdown",
        "json" | "jsonc" => "JSON",
        "log" => "Log",
        "sql" => "SQL",
        _ => "纯文本",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A.16：格式名五值守卫，不能绕开插件专名升级分支。
    #[test]
    fn file_format_display_matches_legacy_five_names() {
        assert_eq!(file_format_display("md"), "Markdown");
        assert_eq!(file_format_display("MD"), "Markdown");
        assert_eq!(file_format_display("markdown"), "Markdown");
        assert_eq!(file_format_display("json"), "JSON");
        assert_eq!(file_format_display("jsonc"), "JSON");
        assert_eq!(file_format_display("log"), "Log");
        assert_eq!(file_format_display("sql"), "SQL");
        for ext in ["txt", "rs", "xml", "yaml", "toml", "unknown", ""] {
            assert_eq!(file_format_display(ext), "纯文本", "ext={ext}");
        }
    }
}

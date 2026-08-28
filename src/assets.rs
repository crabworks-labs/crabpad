//! 内嵌前端资源表：build.rs 生成 OUT_DIR/assets_table.rs（路径→字节→MIME），本模块提供查询。
//! P0 资源根为 assets/ui/**（静态测试页）；P1 起切至 ui/dist/**（Vite 产物），只改 build.rs 目录。

include!(concat!(env!("OUT_DIR"), "/assets_table.rs"));

/// 按资源根相对路径查询；路径含 `..` 或未命中返回 None
pub(crate) fn lookup(path: &str) -> Option<(&'static [u8], &'static str)> {
    if path.contains("..") {
        return None;
    }
    ASSETS
        .iter()
        .find(|(p, _, _)| *p == path)
        .map(|(_, bytes, mime)| (*bytes, *mime))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookup_finds_index_html_with_html_mime() {
        let (bytes, mime) = lookup("index.html").expect("index.html 必须在资源表中");
        assert!(bytes.len() > 0);
        assert!(mime.starts_with("text/html"));
    }

    #[test]
    fn lookup_rejects_traversal_and_unknown() {
        assert!(lookup("../Cargo.toml").is_none());
        assert!(lookup("nope.html").is_none());
        assert!(lookup("").is_none());
    }
}

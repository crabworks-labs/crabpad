//! 内嵌前端资源表：build.rs 生成 OUT_DIR/assets_table.rs（路径→字节→MIME），本模块提供查询。
//! 资源根 ui/dist/**（P1，Vite 产物），dist 缺失时 build.rs 回退 assets/ui/**（P0 静态页）。
//! 表由 build.rs 按路径严格升序生成，lookup 依赖此排序做二分查找。

include!(concat!(env!("OUT_DIR"), "/assets_table.rs"));

/// 按资源根相对路径查询；路径含 `..` 或未命中返回 None
pub(crate) fn lookup(path: &str) -> Option<(&'static [u8], &'static str)> {
    if path.contains("..") {
        return None;
    }
    ASSETS
        .binary_search_by(|(p, _, _)| (*p).cmp(path))
        .ok()
        .map(|i| (ASSETS[i].1, ASSETS[i].2))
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

    #[test]
    fn assets_table_sorted_for_binary_search() {
        for w in ASSETS.windows(2) {
            assert!(w[0].0 < w[1].0, "资源表必须按路径严格升序：{} !< {}", w[0].0, w[1].0);
        }
    }
}

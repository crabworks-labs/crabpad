use crabpad_workspace::logs::{LogBook, is_log_path};
use serde_json::{Value, json};
use std::{fs, path::{Path, PathBuf}, sync::atomic::AtomicBool};

struct Fixture(PathBuf);
impl Fixture {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!("crabpad-logs-{tag}-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        Self(root)
    }
    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, text).unwrap();
        path
    }
}
impl Drop for Fixture {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}
fn open(path: &Path) -> Result<(fs::File, String), String> {
    Ok((fs::File::open(path).map_err(|e| e.to_string())?, path.to_string_lossy().into_owned()))
}
fn request(paths: &[PathBuf], start: u64, count: u64, action: &str) -> Value {
    json!({"t":"readLines", "startLine":start, "count":count,
        "log":{"viewId":1, "requestId":1, "paths":paths, "action":action}})
}
fn read(book: &mut LogBook, paths: &[PathBuf], start: u64, count: u64, action: &str) -> Value {
    book.window(&request(paths, start, count, action), &open, &AtomicBool::new(false)).unwrap()
}

#[test]
fn virtual_window_crosses_files_without_writing_sources() {
    let f = Fixture::new("concat");
    let a = f.file("server-a.log", "first\nsecond\n");
    let b = f.file("server-b.log.1", "第三行\r\nfourth");
    let mut book = LogBook::default();
    let result = read(&mut book, &[a.clone(), b.clone()], 2, 2, "window");
    assert_eq!(result["totalLines"], 4);
    assert_eq!(result["log"]["rows"][0]["text"], "second");
    assert_eq!(result["log"]["rows"][0]["line"], 2);
    assert_eq!(result["log"]["rows"][1]["text"], "第三行");
    assert_eq!(result["log"]["rows"][1]["line"], 1);
    assert_eq!(result["log"]["rows"][1]["globalLine"], 3);
    assert_eq!(result["log"]["rows"][1]["path"], b.to_string_lossy().as_ref());
    assert_eq!(fs::read_to_string(a).unwrap(), "first\nsecond\n");
}

#[test]
fn tail_reindexes_partial_last_line_append_and_truncation() {
    let f = Fixture::new("tail");
    let a = f.file("app.log", "one\npart");
    let mut book = LogBook::default();
    assert_eq!(read(&mut book, &[a.clone()], 1, 2, "tail")["totalLines"], 2);
    fs::write(&a, "one\npartial\n最新\n").unwrap();
    let result = read(&mut book, &[a.clone()], 1, 2, "tail");
    assert_eq!(result["startLine"], 2);
    assert_eq!(result["log"]["rows"][0]["text"], "partial");
    assert_eq!(result["log"]["rows"][1]["text"], "最新");
    fs::write(&a, "reset\n").unwrap();
    assert_eq!(read(&mut book, &[a], 5000, 2, "tail")["log"]["rows"][0]["text"], "reset");
}

#[test]
fn sparse_index_reads_across_marker_boundaries_and_handles_empty_files() {
    let f = Fixture::new("sparse");
    let empty = f.file("empty.log", "");
    let text = (1..=1200).map(|i| format!("row-{i}\n")).collect::<String>();
    let a = f.file("many.log", &text);
    let mut book = LogBook::default();
    let result = read(&mut book, &[empty, a], 255, 4, "window");
    assert_eq!(result["totalLines"], 1200);
    let rows = result["log"]["rows"].as_array().unwrap();
    assert_eq!(rows.iter().map(|r| r["text"].as_str().unwrap()).collect::<Vec<_>>(),
        vec!["row-255", "row-256", "row-257", "row-258"]);
}

#[test]
fn missing_source_is_visible_and_does_not_hide_readable_sources() {
    let f = Fixture::new("missing");
    let a = f.file("ok.log", "ok\n");
    let missing = f.0.join("missing.log");
    let mut book = LogBook::default();
    let result = read(&mut book, &[a, missing], 1, 500, "window");
    assert!(result["log"]["sources"][1]["error"].as_str().is_some());
    assert_eq!(result["log"]["rows"][0]["text"], "ok");
}

#[test]
fn unified_search_keeps_source_line_and_supports_regex() {
    let f = Fixture::new("search");
    let a = f.file("a.log", "[INFO] ok\n[ERROR] id=12\n");
    let b = f.file("b.log", "[ERROR] id=34\n");
    let mut book = LogBook::default();
    let mut payload = request(&[a, b], 1, 500, "window");
    payload["pattern"] = json!("ERROR.*id=\\d+");
    payload["log"]["regularExpression"] = json!(true);
    let result = book.search(&payload, &open, &AtomicBool::new(false), &mut |_| {}).unwrap();
    assert_eq!(result["log"]["rows"].as_array().unwrap().len(), 2);
    assert_eq!(result["log"]["rows"][1]["line"], 1);
    assert_eq!(result["log"]["rows"][1]["globalLine"], 3);
    payload["pattern"] = json!("[");
    assert!(book.search(&payload, &open, &AtomicBool::new(false), &mut |_| {}).is_err());
}

#[test]
fn discover_only_matches_the_same_rotation_family_and_rejects_compressed_logs() {
    let f = Fixture::new("discover");
    let a = f.file("app.log", "now\n");
    f.file("app.log.1", "old\n");
    f.file("app.log.2026-12-01", "older\n");
    f.file("other.log", "unrelated\n");
    f.file("app.log.2.gz", "not text\n");
    let mut book = LogBook::default();
    let result = read(&mut book, &[a], 1, 500, "discover");
    assert_eq!(result["log"]["sources"].as_array().unwrap().len(), 3);
    assert!(is_log_path(Path::new("APP.LOG.1")));
    assert!(!is_log_path(Path::new("app.log.gz")));
}

#[test]
fn following_multiple_files_includes_new_lines_from_an_earlier_source() {
    let f = Fixture::new("multi-tail");
    let a = f.file("server-a.log", "a1\na2\n");
    let b = f.file("server-b.log", "b1\nb2\n");
    let mut book = LogBook::default();
    let before = read(&mut book, &[a.clone(), b.clone()], 1, 500, "tail");
    fs::write(&a, "a1\na2\na-new\n").unwrap();
    let mut payload = request(&[a, b], 1, 500, "tail");
    payload["log"]["after"] = before["log"]["sources"].clone();
    let result = book.window(&payload, &open, &AtomicBool::new(false)).unwrap();
    assert!(result["log"]["rows"].as_array().unwrap().iter().any(|row| row["text"] == "a-new"));
    assert!(!result["log"]["rows"].as_array().unwrap().iter().any(|row| row["text"] == "b1"),
        "未变化来源不得以老内容替换最新采样");
}

#[test]
fn unchanged_follow_sample_has_no_new_rows() {
    let f = Fixture::new("idle-tail");
    let a = f.file("app.log", "a1\na2\n");
    let mut book = LogBook::default();
    let before = read(&mut book, &[a.clone()], 1, 500, "tail");
    let mut payload = request(&[a], 1, 500, "tail");
    payload["log"]["after"] = before["log"]["sources"].clone();
    let result = book.window(&payload, &open, &AtomicBool::new(false)).unwrap();
    assert_eq!(result["log"]["rows"].as_array().unwrap().len(), 0);
}

#[test]
fn clipped_long_line_does_not_break_next_line_coordinates() {
    let f = Fixture::new("long-line");
    let a = f.file("app.log", &format!("{}\nnext\n", "x".repeat(100_000)));
    let mut book = LogBook::default();
    let result = read(&mut book, &[a], 1, 2, "window");
    assert_eq!(result["totalLines"], 2);
    assert_eq!(result["log"]["rows"][0]["truncated"], true);
    assert_eq!(result["log"]["rows"][1]["text"], "next");
    assert_eq!(result["log"]["rows"][1]["line"], 2);
}

#[test]
fn following_replaced_or_emptied_sources_marks_old_rows_for_removal() {
    let f = Fixture::new("reset-tail");
    let a = f.file("app.log", "old one\nold two\n");
    let mut book = LogBook::default();
    let before = read(&mut book, &[a.clone()], 1, 500, "tail");
    fs::write(&a, "").unwrap();
    let mut payload = request(&[a.clone()], 1, 500, "tail");
    payload["log"]["after"] = before["log"]["sources"].clone();
    let result = book.window(&payload, &open, &AtomicBool::new(false)).unwrap();
    assert_eq!(result["log"]["resetPaths"], json!([a]), "空轮转文件也必须通知 UI 移除旧文件内容");
    assert_eq!(result["log"]["rows"], json!([]));
}

#[test]
fn tail_byte_budget_does_not_hide_the_actual_last_line() {
    let f = Fixture::new("tail-budget");
    let a = f.file("app.log", &format!("{}last line\n", format!("{}\n", "x".repeat(64 * 1024)).repeat(20)));
    let mut book = LogBook::default();
    let result = read(&mut book, &[a], 1, 21, "tail");
    let rows = result["log"]["rows"].as_array().unwrap();
    assert_eq!(rows.last().unwrap()["line"], 21, "字节上限不能把到底读成窗口中间");
    assert_eq!(rows.last().unwrap()["text"], "last line");
    assert!(rows.iter().any(|row| row["truncated"] == true));
    assert!(rows.iter().map(|row| row["text"].as_str().unwrap().len()).sum::<usize>() <= 1024 * 1024);
}

#[test]
fn manually_selected_compressed_source_is_a_readable_error_not_binary_text() {
    let f = Fixture::new("compressed");
    let a = f.file("app.log", "readable\n");
    let compressed = f.file("app.log.1.gz", "compressed bytes");
    let mut book = LogBook::default();
    let result = read(&mut book, &[a, compressed], 1, 500, "window");
    assert!(result["log"]["sources"][1]["error"].as_str().is_some_and(|error| error.contains("解压")));
    assert_eq!(result["log"]["rows"].as_array().unwrap().len(), 1);
}

#[test]
fn source_order_uses_filenames_and_modification_times_not_parent_directories() {
    let f = Fixture::new("source-order");
    fs::create_dir_all(f.0.join("server-a")).unwrap();
    fs::create_dir_all(f.0.join("server-b")).unwrap();
    let z = f.file("server-a/z.log", "z\n");
    let a = f.file("server-b/a.log", "a\n");
    fs::OpenOptions::new().write(true).open(&z).unwrap().set_times(fs::FileTimes::new().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(20))).unwrap();
    fs::OpenOptions::new().write(true).open(&a).unwrap().set_times(fs::FileTimes::new().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(10))).unwrap();
    let mut book = LogBook::default();
    let mut payload = request(&[z.clone(), a.clone()], 1, 500, "window");
    let selected = book.window(&payload, &open, &AtomicBool::new(false)).unwrap();
    assert_eq!(selected["log"]["rows"][0]["text"], "z");
    payload["log"]["order"] = json!("name");
    let named = book.window(&payload, &open, &AtomicBool::new(false)).unwrap();
    assert_eq!(named["log"]["rows"][0]["text"], "a", "按文件名排序不应被服务器目录名抢先决定");
    assert_eq!(named["log"]["rows"][1]["globalLine"], 2);
    payload["log"]["order"] = json!("modified");
    let modified = book.window(&payload, &open, &AtomicBool::new(false)).unwrap();
    assert_eq!(modified["log"]["rows"][0]["text"], "a");
}

#[test]
fn relative_navigation_keeps_a_source_anchor_when_an_earlier_file_grows() {
    let f = Fixture::new("relative-anchor");
    let a = f.file("a.log", "a1\n");
    let b = f.file("b.log", "b1\nb2\nb3\nb4\n");
    let mut book = LogBook::default();
    read(&mut book, &[a.clone(), b.clone()], 1, 2, "window");
    fs::write(&a, "a1\na2\n").unwrap();
    let mut payload = request(&[a, b.clone()], 1, 2, "window");
    payload["log"]["anchor"] = json!({"path":b, "line":2, "offset":1});
    let result = book.window(&payload, &open, &AtomicBool::new(false)).unwrap();
    assert_eq!(result["log"]["anchorLine"], 5, "相对翻页必须基于刷新后的来源坐标");
    assert_eq!(result["log"]["rows"][1]["text"], "b3");
}

#[test]
fn excessive_source_count_and_cancelled_work_fail_closed() {
    let mut book = LogBook::default();
    let paths = vec![PathBuf::from("x.log"); 129];
    assert!(book.window(&request(&paths, 1, 500, "window"), &open, &AtomicBool::new(false)).is_err());
    assert!(book.window(&request(&[PathBuf::from("x.log")], 1, 500, "window"), &open, &AtomicBool::new(true)).is_err());
}

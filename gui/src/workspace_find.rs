//! 跨文件查找（P4 工作区级 `searchInFiles`）——新架构 E5/A.12。
//!
//! **语义对齐**：匹配核心直接复用 `crate::edit::find`（`Condition`/`Rule`/`line_matches`），
//! 与老架构 `src/find.rs` 的行匹配同源（老架构体检曾记「查找条件模型双实现」为已知偏离，
//! 新架构不复制第三份）：
//!   - `wholeWord=false` → `Rule::Contains`；`true` → `Rule::WholeWord`
//!   - 回包形状严格对齐前端校验器 `ui/src/bridge/protocol/editor.ts:
//!     SearchInFilesResultMessage`：`{t, results:[{path, hits:[{line, text}]}],
//!     truncated, scanned, skipped, error?}`（少一个键前端就整包丢弃——旧宿主
//!     `minutes:null` 就是这么翻车的，故本模块的 json 构造函数有形状单测兜底）。
//!
//! **与老架构的已知偏离（如实记录，未对齐项）**：老架构在 2026-09-15「编辑器域命令
//! 后台化」整改里把 searchInFiles 移到后台线程 + `post_to_ui` 回包，避免扫描期间
//! 卡住 UI 消息泵。新架构目前**没有**「后台线程→UI 线程回包」设施（无 EventLoopProxy
//! / user_event 通道），故本切片是**同步**实现，改用硬上限把 UI 阻塞封顶：
//!   - 时间闸 `MAX_MILLIS`（到点即 truncated=true 收工）
//!   - 文件数 / 单文件字节 / 命中数三上限
//!   - 跳过 `.git`/`node_modules`/`target` 等重目录与二进制文件（计入 skipped）
//! 后果：大仓扫描最坏仍冻 UI ~MAX_MILLIS；真正的后台化需要新基础设施，记为后续项。
//! 同理 `searchCancel` 在本切片**无意义**（同步扫描期间 UI 线程收不到取消消息），
//! 故意不实现空壳，留在未对齐清单里。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use crate::edit::find::{line_matches, Condition, Rule};

/// 单次扫描的硬上限（同时决定 UI 阻塞上界）。
#[derive(Clone, Copy)]
pub struct Caps {
    pub max_files: usize,
    pub max_file_bytes: u64,
    pub max_hits: usize,
    pub max_millis: u128,
}

impl Default for Caps {
    fn default() -> Self {
        Self {
            max_files: 5000,
            max_file_bytes: 1024 * 1024,
            max_hits: 5000,
            max_millis: 1500,
        }
    }
}

/// 恒定跳过的目录名（重目录；命中即整棵跳过，不递归）。
const SKIP_DIRS: &[&str] = &[
    ".git", ".svn", ".hg", "node_modules", "target", "dist", ".idea", "__pycache__",
];

/// 单文件命中集合。
#[derive(Debug, Clone, PartialEq)]
pub struct FileHits {
    pub path: String,
    /// (1-based 行号, 行文本)
    pub hits: Vec<(usize, String)>,
}

/// 扫描结果（回包字段一一对应）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScanOutcome {
    pub results: Vec<FileHits>,
    pub truncated: bool,
    pub scanned: usize,
    pub skipped: usize,
}

/// 通配匹配：`*` 不跨 `/`，`?` 单字符且不匹配 `/`，`**` 跨目录（`**/` 允许零层，
/// 即 `**/*.rs` 也匹配 `a.rs`）。递归实现——模式与路径都很短，可读性优先于常数优化。
fn wildcard_match(pat: &str, text: &str) -> bool {
    fn go(p: &[char], t: &[char]) -> bool {
        if p.is_empty() {
            return t.is_empty();
        }
        match p[0] {
            '*' => {
                let double = p.len() > 1 && p[1] == '*';
                if double {
                    let mut rest: &[char] = &p[2..];
                    if !rest.is_empty() && rest[0] == '/' {
                        rest = &rest[1..];
                    }
                    // `**` 可吞任意前缀（含分隔符，也可吞零个字符）
                    for i in 0..=t.len() {
                        if go(rest, &t[i..]) {
                            return true;
                        }
                    }
                    false
                } else {
                    // 单星：一路吞到下一个 '/' 之前，逐长度回溯
                    let mut i = 0usize;
                    loop {
                        if go(&p[1..], &t[i..]) {
                            return true;
                        }
                        if i >= t.len() || t[i] == '/' {
                            return false;
                        }
                        i += 1;
                    }
                }
            }
            '?' => !t.is_empty() && t[0] != '/' && go(&p[1..], &t[1..]),
            c => !t.is_empty() && t[0] == c && go(&p[1..], &t[1..]),
        }
    }
    let p: Vec<char> = pat.chars().collect();
    let t: Vec<char> = text.chars().collect();
    go(&p, &t)
}

/// 单条过滤模式是否命中：模式含 `/` 则对相对路径匹配，否则只对文件名匹配。
pub fn filter_matches(pattern: &str, name: &str, rel: &str) -> bool {
    let pat = pattern.trim();
    if pat.is_empty() {
        return false;
    }
    let pat = pat.trim_start_matches("./");
    let pat = pat.strip_prefix("**/").unwrap_or(pat);
    if pat.contains('/') {
        wildcard_match(pat, rel) || wildcard_match(pat, name)
    } else {
        wildcard_match(pat, name)
    }
}

/// 过滤列表：空列表 = 全部放行。
pub fn filters_allow(filters: &[String], name: &str, rel: &str) -> bool {
    if filters.iter().all(|f| f.trim().is_empty()) {
        return true;
    }
    filters.iter().any(|f| filter_matches(f, name, rel))
}

/// 构造与前端 `SearchInFilesResultMessage` 严格同形的 JSON。
///
/// `error` 仅在出错时出现（有值才写键）——避免「键在但值非法」被整包丢弃。
pub fn reply_json(outcome: &ScanOutcome, error: Option<&str>) -> String {
    let results: Vec<serde_json::Value> = outcome
        .results
        .iter()
        .map(|f| {
            let hits: Vec<serde_json::Value> = f
                .hits
                .iter()
                .map(|(line, text)| serde_json::json!({ "line": line, "text": text }))
                .collect();
            serde_json::json!({ "path": f.path, "hits": hits })
        })
        .collect();
    let mut obj = serde_json::Map::new();
    obj.insert("t".into(), serde_json::json!("searchInFilesResult"));
    obj.insert("results".into(), serde_json::Value::Array(results));
    obj.insert("truncated".into(), serde_json::json!(outcome.truncated));
    obj.insert("scanned".into(), serde_json::json!(outcome.scanned));
    obj.insert("skipped".into(), serde_json::json!(outcome.skipped));
    if let Some(e) = error {
        obj.insert("error".into(), serde_json::json!(e));
    }
    serde_json::Value::Object(obj).to_string()
}

/// 工作区跨文件扫描。`cancel` 供将来后台化使用（当前同步路径恒 false）。
pub fn scan(
    root: &Path,
    pattern: &str,
    case_sensitive: bool,
    whole_word: bool,
    filters: &[String],
    caps: &Caps,
    cancel: &AtomicBool,
) -> ScanOutcome {
    let mut out = ScanOutcome::default();
    if pattern.is_empty() || !root.is_dir() {
        return out;
    }
    let rule = if whole_word { Rule::WholeWord } else { Rule::Contains };
    let conds = vec![Condition {
        connector: None,
        rule,
        text: pattern.to_string(),
        case_sensitive,
    }];

    let start = Instant::now();
    let mut stack: Vec<(PathBuf, String)> = vec![(root.to_path_buf(), String::new())];
    'walk: while let Some((dir, rel)) = stack.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            if cancel.load(Ordering::Relaxed) {
                out.truncated = true;
                break 'walk;
            }
            if start.elapsed().as_millis() > caps.max_millis {
                out.truncated = true;
                break 'walk;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            let child_rel = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            let ft = match entry.file_type() {
                Ok(t) => t,
                Err(_) => continue,
            };
            if ft.is_dir() {
                if SKIP_DIRS.iter().any(|d| *d == name) {
                    out.skipped += 1;
                    continue;
                }
                stack.push((entry.path(), child_rel));
                continue;
            }
            if !ft.is_file() || !filters_allow(filters, &name, &child_rel) {
                continue;
            }
            if out.scanned >= caps.max_files {
                out.truncated = true;
                break 'walk;
            }
            let path = entry.path();
            let meta = match entry.metadata() {
                Ok(m) => m,
                Err(_) => {
                    out.skipped += 1;
                    continue;
                }
            };
            if meta.len() > caps.max_file_bytes {
                out.skipped += 1;
                continue;
            }
            let bytes = match std::fs::read(&path) {
                Ok(b) => b,
                Err(_) => {
                    out.skipped += 1;
                    continue;
                }
            };
            // 二进制嗅探：前 8KB 含 NUL 即跳过（与老架构同口径的粗筛）
            if bytes.iter().take(8192).any(|b| *b == 0) {
                out.skipped += 1;
                continue;
            }
            out.scanned += 1;
            let (text, _enc) = crate::appio::detect_and_decode(&bytes);
            let mut hits: Vec<(usize, String)> = Vec::new();
            for (i, line) in text.split('\n').enumerate() {
                let line = line.strip_suffix('\r').unwrap_or(line);
                if line_matches(&conds, line) {
                    hits.push((i + 1, line.to_string()));
                    if out.results.iter().map(|f| f.hits.len()).sum::<usize>() + hits.len()
                        >= caps.max_hits
                    {
                        out.truncated = true;
                        break;
                    }
                }
            }
            if !hits.is_empty() {
                out.results.push(FileHits {
                    path: path.to_string_lossy().to_string(),
                    hits,
                });
            }
            if out.truncated {
                break 'walk;
            }
        }
    }
    out.results.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// 便捷入口：从桥命令载荷直接产回包（root 非法/空 pattern 走 error 分支）。
pub fn reply_from_payload(v: &serde_json::Value, caps: &Caps) -> String {
    let root = v["root"].as_str().unwrap_or("");
    let pattern = v["pattern"].as_str().unwrap_or("");
    if root.is_empty() {
        return reply_json(&ScanOutcome::default(), Some("缺少 root（工作区根目录）"));
    }
    if pattern.is_empty() {
        return reply_json(&ScanOutcome::default(), Some("缺少 pattern（查找内容）"));
    }
    let case_sensitive = v["caseSensitive"].as_bool().unwrap_or(false);
    let whole_word = v["wholeWord"].as_bool().unwrap_or(false);
    let filters: Vec<String> = v["filters"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let root_path = Path::new(root);
    if !root_path.is_dir() {
        return reply_json(&ScanOutcome::default(), Some("root 不是目录"));
    }
    let cancel = AtomicBool::new(false);
    let out = scan(
        root_path,
        pattern,
        case_sensitive,
        whole_word,
        &filters,
        caps,
        &cancel,
    );
    reply_json(&out, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    static SEQ: AtomicUsize = AtomicUsize::new(0);

    fn tmp_tree(tag: &str) -> PathBuf {
        let n = SEQ.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "crabpad-wsfind-{}-{}-{}",
            std::process::id(),
            tag,
            n
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(dir: &Path, rel: &str, body: &str) {
        let p = dir.join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&p, body).unwrap();
    }

    fn caps() -> Caps {
        Caps::default()
    }

    #[test]
    fn wildcard_single_star_does_not_cross_separator() {
        assert!(wildcard_match("*.md", "a.md"));
        assert!(!wildcard_match("*.md", "a.txt"));
        assert!(wildcard_match("src/*.rs", "src/x.rs"));
        assert!(!wildcard_match("src/*.rs", "src/sub/x.rs"));
        assert!(wildcard_match("**/*.rs", "src/sub/x.rs"));
        assert!(wildcard_match("a?c.txt", "abc.txt"));
        assert!(!wildcard_match("a?c.txt", "abbc.txt"));
    }

    #[test]
    fn filters_empty_or_name_or_path() {
        let none: Vec<String> = vec![];
        assert!(filters_allow(&none, "x.rs", "src/x.rs"));
        let by_name = vec!["*.rs".to_string()];
        assert!(filters_allow(&by_name, "x.rs", "src/x.rs"));
        assert!(!filters_allow(&by_name, "x.md", "src/x.md"));
        let by_path = vec!["src/*.md".to_string()];
        assert!(filters_allow(&by_path, "a.md", "src/a.md"));
        assert!(!filters_allow(&by_path, "a.md", "doc/a.md"));
        // `**/` 前缀也放行文件名匹配
        let deep = vec!["**/*.txt".to_string()];
        assert!(filters_allow(&deep, "a.txt", "deep/nest/a.txt"));
    }

    #[test]
    fn scan_finds_lines_across_files_and_skips_binary() {
        let dir = tmp_tree("basic");
        write(&dir, "a.md", "hello\nZZMARK here\nbye\n");
        write(&dir, "sub/b.md", "no hit\nZZMARK again\n");
        write(&dir, "bin.dat", "ZZMARK\0binary");
        write(&dir, "node_modules/c.md", "ZZMARK should be skipped\n");
        let out = scan(&dir, "ZZMARK", false, false, &[], &caps(), &AtomicBool::new(false));
        let paths: Vec<String> = out
            .results
            .iter()
            .map(|f| {
                Path::new(&f.path)
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .to_string()
            })
            .collect();
        assert_eq!(paths, vec!["a.md".to_string(), "b.md".to_string()]);
        assert_eq!(out.results[0].hits, vec![(2usize, "ZZMARK here".to_string())]);
        assert_eq!(out.results[1].hits, vec![(2usize, "ZZMARK again".to_string())]);
        // 二进制与重目录不计入 scanned
        assert_eq!(out.scanned, 2);
        assert!(!out.truncated);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scan_filters_only_matching_names() {
        let dir = tmp_tree("filters");
        write(&dir, "a.md", "ZZMARK\n");
        write(&dir, "b.rs", "ZZMARK\n");
        let f = vec!["*.rs".to_string()];
        let out = scan(&dir, "ZZMARK", false, false, &f, &caps(), &AtomicBool::new(false));
        assert_eq!(out.results.len(), 1);
        assert!(out.results[0].path.ends_with("b.rs"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scan_caps_and_truncated_flag() {
        let dir = tmp_tree("caps");
        for i in 0..5 {
            write(&dir, &format!("f{i}.txt"), "ZZMARK\n");
        }
        let c = Caps {
            max_files: 2,
            ..Caps::default()
        };
        let out = scan(&dir, "ZZMARK", false, false, &[], &c, &AtomicBool::new(false));
        assert_eq!(out.scanned, 2);
        assert!(out.truncated);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scan_case_and_whole_word() {
        let dir = tmp_tree("case");
        write(&dir, "a.txt", "FooBar\nfoobar\nFoo Bar\n");
        // 不敏感 + 非整词：只有前两行含 "foobar"（"Foo Bar" 中间有空格，不含）
        let hit_all = scan(&dir, "foobar", false, false, &[], &caps(), &AtomicBool::new(false));
        assert_eq!(hit_all.results[0].hits.len(), 2);
        // 敏感：仅第一行
        let hit_cs = scan(&dir, "FooBar", true, false, &[], &caps(), &AtomicBool::new(false));
        assert_eq!(hit_cs.results[0].hits.len(), 1);
        // 整词 "Foo"：第一行 "FooBar" 后接词内字符 B → **不算**整词；第三行 "Foo Bar" 算
        let hit_word = scan(&dir, "Foo", false, true, &[], &caps(), &AtomicBool::new(false));
        assert_eq!(
            hit_word.results[0].hits,
            vec![(3usize, "Foo Bar".to_string())]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reply_json_matches_frontend_contract() {
        let out = ScanOutcome {
            results: vec![FileHits {
                path: "C:/w/a.md".to_string(),
                hits: vec![(3usize, "line text".to_string())],
            }],
            truncated: false,
            scanned: 7,
            skipped: 1,
        };
        let s = reply_json(&out, None);
        let v: serde_json::Value = serde_json::from_str(&s).unwrap();
        assert_eq!(v["t"], "searchInFilesResult");
        assert_eq!(v["truncated"], false);
        assert_eq!(v["scanned"], 7);
        assert_eq!(v["skipped"], 1);
        assert!(v.get("error").is_none(), "无错时不应出现 error 键");
        assert_eq!(v["results"][0]["path"], "C:/w/a.md");
        assert_eq!(v["results"][0]["hits"][0]["line"], 3);
        assert_eq!(v["results"][0]["hits"][0]["text"], "line text");
        // 出错时 error 必须存在且为字符串
        let e = reply_json(&ScanOutcome::default(), Some("boom"));
        let ev: serde_json::Value = serde_json::from_str(&e).unwrap();
        assert_eq!(ev["error"], "boom");
        assert_eq!(ev["results"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn reply_from_payload_error_branches() {
        let v = serde_json::json!({"t":"searchInFiles","root":"","pattern":"x"});
        let s = reply_from_payload(&v, &caps());
        let j: serde_json::Value = serde_json::from_str(&s).unwrap();
        assert_eq!(j["t"], "searchInFilesResult");
        assert!(j["error"].as_str().unwrap().contains("root"));
        let v2 = serde_json::json!({"t":"searchInFiles","root":"C:/nope/nope","pattern":"x"});
        let j2: serde_json::Value =
            serde_json::from_str(&reply_from_payload(&v2, &caps())).unwrap();
        assert!(j2["error"].as_str().unwrap().contains("目录"));
    }
}

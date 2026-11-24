//! 跨文件查找（P4 工作区级 `searchInFiles`）——新架构 E5/A.12。
//!
//! **语义对齐**：匹配核心直接复用 `crabpad_editor::find`（`Condition`/`Rule`/`line_matches`），
//! 与老架构 `src/find.rs` 的行匹配同源（老架构体检曾记「查找条件模型双实现」为已知偏离，
//! 新架构不复制第三份）：
//!   - `wholeWord=false` → `Rule::Contains`；`true` → `Rule::WholeWord`
//!   - 回包形状严格对齐前端校验器 `ui/src/bridge/protocol/editor.ts:
//!     SearchInFilesResultMessage`：`{t, results:[{path, hits:[{line, text}]}],
//!     truncated, scanned, skipped, error?}`（少一个键前端就整包丢弃——旧宿主
//!     `minutes:null` 就是这么翻车的，故本模块的 json 构造函数有形状单测兜底）。
//!
//! **后台化（A.14 已消除此前的偏离）**：老架构在 2026-09-15「编辑器域命令后台化」
//! 整改里把 searchInFiles/replaceInFiles 移到后台线程 + `post_to_ui` 回包。新架构
//! 起初没有对应设施，A.12/A.13 只能同步跑在 UI 线程并用时间闸兜底（会冻 UI，且
//! `searchCancel` 结构上不可能生效）。A.14 补上了事件循环通道（`appshell::spawn_bg`
//! + `BgEvent` 唤醒 + outbox 投递），本模块的两条命令已改为后台执行：
//!   - 扫描期间 UI 不冻（桥入口立即返回 `BridgeOutcome::Deferred`）
//!   - `searchCancel` 真的生效（取消位在扫描循环里逐条目检查，命中即收工返回部分结果）
//!   - 时间闸不再是「防冻 UI」的必需品——缺省关闭（`max_millis = u128::MAX`，与老架构
//!     的「无时间闸」一致）；字段保留供测试与将来的限流策略使用
//! 上限口径仍逐条对齐老架构（20000 文件 / 32MB 单文件 / 2000 命中 / 300 字预览），
//! 不跳任何目录——结果集必须与老版相同。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use crabpad_editor::find::{line_matches, Condition, Rule};

/// 单次扫描的硬上限。
///
/// **口径对齐老架构**（`src/host.rs`：`SIF_MAX_FILES` 20000 / `SIF_MAX_FILE_BYTES`
/// 32MB / `SIF_MAX_TOTAL_HITS` 2000 / `SIF_PREVIEW_CHARS` 300）——这些数字是用户
/// 看得见的行为（哪些文件被扫、结果被截断、预览行长度），不是内部调参：A.12 首版
/// 我按「感觉合理」写了 5000/1MB/5000 且预览不截断，导致 1~32MB 的文件被静默跳过
/// （老版会扫）、超长行可能把桥消息撑爆（老版有 300 字上限）。已按老架构改正。
///
/// `max_millis`：**缺省关闭**（u128::MAX）。老架构没有时间闸，A.12/A.13 之所以加上
/// 它，是因为那两轮的实现同步跑在 UI 线程、需要一个「冻 UI 上界」；A.14 后台化之后
/// 这个理由消失了，再留着会让大仓扫描被静默截断成老版不会有的部分结果——故缺省关，
/// 字段保留供测试/将来限流使用。真正约束工作量的是 max_files/max_file_bytes/max_hits。
#[derive(Clone, Copy)]
pub struct Caps {
    pub max_files: usize,
    pub max_file_bytes: u64,
    pub max_hits: usize,
    /// 回包预览行字符上限（超出静默截断，无省略号——与老架构同）
    pub preview_chars: usize,
    pub max_millis: u128,
}

impl Default for Caps {
    fn default() -> Self {
        Self {
            max_files: 20000,
            max_file_bytes: 32 * 1024 * 1024,
            max_hits: 2000,
            preview_chars: 300,
            max_millis: u128::MAX,
        }
    }
}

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
    let mut total_hits = 0usize;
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
                // 与老架构一致：不收任何「跳过目录清单」——用户搜到的结果集必须与
                // 老版相同（.git/node_modules/target 里命中就是命中）。reparse point
                // 目录 file_type() 非 dir → 不入栈，天然无环（同老架构注释）。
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
            // 口径对齐老架构：scanned = 进入扫描的候选文件数（后续因超限/不可读/
            // 二进制被跳过的**同时计入** skipped）。
            out.scanned += 1;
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
            let (text, _enc) = crabpad_text::detect_and_decode(&bytes);
            // 二进制判据同老架构：**解码后**文本含 NUL（不是裸字节嗅探）
            if text.contains('\0') {
                out.skipped += 1;
                continue;
            }
            let mut hits: Vec<(usize, String)> = Vec::new();
            for (i, line) in text.split('\n').enumerate() {
                let line = line.strip_suffix('\r').unwrap_or(line);
                if line_matches(&conds, line) {
                    // 预览行截断（无省略号，同老架构 SIF_PREVIEW_CHARS）
                    hits.push((i + 1, line.chars().take(caps.preview_chars).collect()));
                }
            }
            if !hits.is_empty() {
                total_hits += hits.len();
                out.results.push(FileHits {
                    path: path.to_string_lossy().to_string(),
                    hits,
                });
                if total_hits >= caps.max_hits {
                    out.truncated = true;
                    break 'walk;
                }
            }
        }
    }
    // 结果按路径排序（确定性 UI；老架构为遍历序——小偏离，已在台账注明）
    out.results.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// 查找/替换互斥锁（老架构 `SEARCH_IN_FILES_LOCK` 的对应物）：回包没有 reqId，
/// 靠「同一时刻只有一个工作区扫描/替换在跑」保证先请求先回包，防旧结果覆写新结果。
pub static SEARCH_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// 便捷入口：从桥命令载荷直接产回包（root 非法/空 pattern 走 error 分支）。
/// 无取消位版本（单测 / 同步路径）；后台路径用 `reply_from_payload_cancellable`。
pub fn reply_from_payload(v: &serde_json::Value, caps: &Caps) -> String {
    reply_from_payload_cancellable(v, caps, &AtomicBool::new(false))
}

/// 可取消版：`cancel` 由桥命令 `searchCancel` 置位，扫描循环逐条目检查，
/// 命中即 `truncated=true` 提前收工，返回**已收集的部分结果**（与老架构
/// 「取消 → 部分结果」语义一致）。
pub fn reply_from_payload_cancellable(
    v: &serde_json::Value,
    caps: &Caps,
    cancel: &AtomicBool,
) -> String {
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
    let out = scan(
        root_path,
        pattern,
        case_sensitive,
        whole_word,
        &filters,
        caps,
        cancel,
    );
    reply_json(&out, None)
}

/// 跨文件替换结果（回包字段一一对应）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReplaceOutcome {
    pub files: usize,
    pub replacements: usize,
    pub errors: Vec<String>,
}

/// 构造与前端 `ReplaceInFilesResultMessage` 严格同形的 JSON（`errors` 恒为数组）。
pub fn replace_reply_json(outcome: &ReplaceOutcome, error: Option<&str>) -> String {
    let mut obj = serde_json::Map::new();
    obj.insert("t".into(), serde_json::json!("replaceInFilesResult"));
    obj.insert("files".into(), serde_json::json!(outcome.files));
    obj.insert(
        "replacements".into(),
        serde_json::json!(outcome.replacements),
    );
    obj.insert(
        "errors".into(),
        serde_json::Value::Array(
            outcome
                .errors
                .iter()
                .map(|e| serde_json::json!(e))
                .collect(),
        ),
    );
    if let Some(e) = error {
        obj.insert("error".into(), serde_json::json!(e));
    }
    serde_json::Value::Object(obj).to_string()
}

/// 行内字面量替换（无 `$1` 反向引用——与老架构 `find::plain_replace` 同语义）。
/// 命中区间是 **char 偏移**（`edit::find::HitSpan` 口径），故按 char 切片拼接。
pub fn plain_replace_line(conds: &[Condition], line: &str, replacement: &str) -> String {
    let hits = crabpad_editor::find::line_hits(conds, line);
    if hits.is_empty() {
        return line.to_string();
    }
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    let mut cursor = 0usize;
    for h in &hits {
        if h.start > cursor && h.start <= chars.len() {
            out.extend(chars[cursor..h.start].iter());
        }
        out.push_str(replacement);
        cursor = (h.start + h.len).min(chars.len());
    }
    if cursor < chars.len() {
        out.extend(chars[cursor..].iter());
    }
    out
}

/// 原文件是否带 BOM（老架构 `Encoding::detect` 的第二返回值；新 appio 只回文本与
/// 编码名，故在此按编码族看字节前缀）。
fn had_bom(bytes: &[u8], enc: &str) -> bool {
    if enc.starts_with("UTF-8") {
        bytes.starts_with(&[0xEF, 0xBB, 0xBF])
    } else if enc.eq_ignore_ascii_case("UTF-16LE") {
        bytes.starts_with(&[0xFF, 0xFE])
    } else if enc.eq_ignore_ascii_case("UTF-16BE") {
        bytes.starts_with(&[0xFE, 0xFF])
    } else {
        false
    }
}

/// 跨文件替换（P4）。语义逐条镜像老架构 `host::replace_in_files`：
/// - root 非目录 → `Err("目录不存在或不可访问: {root}")`
/// - 超限文件（>max_file_bytes）**静默跳过**（不计 errors，同查找侧 skipped 语义）
/// - 读失败/写失败 → 计入 `errors` 并继续（**部分成功语义**：尽量完成其余文件）
/// - 解码后含 NUL（二进制）→ 跳过
/// - 逐行字面量替换，**保留原行尾**（剥 `\r` 匹配、回拼 `\r`；`\n` 由 join 复原）
/// - `replacements` = **变化行数**（同一行多处命中只算 1，与老架构 zip/filter 口径同）
/// - 写盘前先 `backup(path, 原文本)` 留底（崩溃恢复目录可找回），再按原编码 + BOM 标志回写
pub fn replace_in_files(
    root: &Path,
    pattern: &str,
    replacement: &str,
    case_sensitive: bool,
    whole_word: bool,
    filters: &[String],
    caps: &Caps,
    cancel: &AtomicBool,
    backup: &dyn Fn(&str, &str),
) -> Result<ReplaceOutcome, String> {
    if !root.is_dir() {
        return Err(format!("目录不存在或不可访问: {}", root.display()));
    }
    let rule = if whole_word { Rule::WholeWord } else { Rule::Contains };
    let conds = vec![Condition {
        connector: None,
        rule,
        text: pattern.to_string(),
        case_sensitive,
    }];
    let mut out = ReplaceOutcome::default();
    let start = Instant::now();

    let mut stack: Vec<(PathBuf, String)> = vec![(root.to_path_buf(), String::new())];
    let mut visited = 0usize;
    'walk: while let Some((dir, rel)) = stack.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            if cancel.load(Ordering::Relaxed) || start.elapsed().as_millis() > caps.max_millis {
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
                stack.push((entry.path(), child_rel));
                continue;
            }
            if !ft.is_file() || !filters_allow(filters, &name, &child_rel) {
                continue;
            }
            if visited >= caps.max_files {
                break 'walk;
            }
            visited += 1;
            let path = entry.path();
            let ps = path.to_string_lossy().to_string();
            if std::fs::metadata(&path)
                .map(|m| m.len() > caps.max_file_bytes)
                .unwrap_or(true)
            {
                continue; // 与查找侧一致：超限静默跳过
            }
            let bytes = match std::fs::read(&path) {
                Ok(b) => b,
                Err(e) => {
                    out.errors.push(format!("{ps}: 读取失败 {e}"));
                    continue;
                }
            };
            let (text, enc) = crabpad_text::detect_and_decode(&bytes);
            if text.contains('\0') {
                continue; // 二进制内容跳过
            }
            let bom = had_bom(&bytes, enc);
            let replaced: String = text
                .split('\n')
                .map(|line| {
                    let (body, cr) = match line.strip_suffix('\r') {
                        Some(b) => (b, "\r"),
                        None => (line, ""),
                    };
                    format!(
                        "{}{cr}",
                        plain_replace_line(&conds, body, replacement)
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            if replaced == text {
                continue;
            }
            let n = text
                .split('\n')
                .zip(replaced.split('\n'))
                .filter(|(a, b)| a != b)
                .count();
            // 留底：替换前文本经回调写入崩溃备份目录（恢复横幅可找回）
            backup(&ps, &text);
            // 与老架构 write_file_preserve 同构：编码器出字节 + 直写（save_encode_with_bom
            // 是纯编码函数，含 BOM 位），失败计入 errors 继续下一个文件。
            let bytes_out = crabpad_text::save_encode_with_bom(&replaced, enc, bom);
            if let Err(e) = std::fs::write(&path, &bytes_out) {
                out.errors.push(format!("{ps}: 写入失败 {e}"));
                continue;
            }
            out.files += 1;
            out.replacements += n;
        }
    }
    Ok(out)
}

/// 便捷入口：桥命令载荷 → 回包（含 root/pattern 校验的错误分支）。
pub fn replace_from_payload(
    v: &serde_json::Value,
    caps: &Caps,
    backup: &dyn Fn(&str, &str),
) -> String {
    let root = v["root"].as_str().unwrap_or("");
    let pattern = v["pattern"].as_str().unwrap_or("");
    let replacement = v["replacement"].as_str().unwrap_or("");
    if pattern.is_empty() {
        // 老架构此处无守卫（空模式会命中每行/退化成逐字符插入），新架构显式拒绝
        return replace_reply_json(
            &ReplaceOutcome::default(),
            Some("缺少 pattern（查找内容）"),
        );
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
    let cancel = AtomicBool::new(false);
    match replace_in_files(
        Path::new(root),
        pattern,
        replacement,
        case_sensitive,
        whole_word,
        &filters,
        caps,
        &cancel,
        backup,
    ) {
        Ok(outcome) => replace_reply_json(&outcome, None),
        Err(e) => replace_reply_json(&ReplaceOutcome::default(), Some(&e)),
    }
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
    fn scan_mirrors_old_walk_semantics() {
        let dir = tmp_tree("basic");
        write(&dir, "a.md", "hello\nZZMARK here\nbye\n");
        write(&dir, "sub/b.md", "no hit\nZZMARK again\n");
        write(&dir, "bin.dat", "ZZMARK\0binary");
        // 老架构**不收任何跳过目录清单**：.git/node_modules/target 里命中就是命中。
        // 我 A.12 首版自作主张跳了 node_modules/target 等 → 结果集与老版不同，已撤。
        write(&dir, "node_modules/c.md", "ZZMARK in node_modules\n");
        let out = scan(&dir, "ZZMARK", false, false, &[], &caps(), &AtomicBool::new(false));
        let names: Vec<String> = out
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
        // 按路径排序：a.md < node_modules/c.md < sub/b.md
        assert_eq!(
            names,
            vec!["a.md".to_string(), "c.md".to_string(), "b.md".to_string()]
        );
        assert_eq!(out.results[0].hits, vec![(2usize, "ZZMARK here".to_string())]);
        assert_eq!(out.results[2].hits, vec![(2usize, "ZZMARK again".to_string())]);
        // 口径同老架构：scanned = 候选文件数（含被跳过的）；binary 同时计入 skipped
        assert_eq!(out.scanned, 4);
        assert_eq!(out.skipped, 1);
        assert!(!out.truncated);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scan_truncates_preview_like_old_sif_preview_chars() {
        let dir = tmp_tree("preview");
        let long = format!("ZZMARK{}", "x".repeat(500));
        write(&dir, "a.txt", &format!("{long}\n"));
        let c = Caps {
            preview_chars: 8,
            ..Caps::default()
        };
        let out = scan(&dir, "ZZMARK", false, false, &[], &c, &AtomicBool::new(false));
        assert_eq!(out.results[0].hits[0].1, "ZZMARKxx"); // 无省略号，同老架构
        let d = scan(&dir, "ZZMARK", false, false, &[], &caps(), &AtomicBool::new(false));
        assert_eq!(d.results[0].hits[0].1.chars().count(), 300); // 缺省 SIF_PREVIEW_CHARS
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scan_counts_oversize_as_scanned_and_skipped() {
        let dir = tmp_tree("oversize");
        write(&dir, "big.txt", &"x".repeat(64));
        let c = Caps {
            max_file_bytes: 16,
            ..Caps::default()
        };
        let out = scan(&dir, "x", false, false, &[], &c, &AtomicBool::new(false));
        assert_eq!((out.scanned, out.skipped), (1, 1));
        assert!(out.results.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn replace_counts_changed_lines_and_records_backup() {
        let dir = tmp_tree("repl");
        write(&dir, "a.txt", "hello foo\nbar foo foo\n");
        write(&dir, "b.txt", "nothing here\n");
        write(&dir, "c.txt", "foo\r\nfoo\r\n"); // CRLF 保真
        let backups: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());
        let bk = |p: &str, t: &str| {
            backups.lock().unwrap().push((p.to_string(), t.to_string()));
        };
        let out = replace_in_files(
            &dir,
            "foo",
            "baz",
            false,
            false,
            &[],
            &caps(),
            &AtomicBool::new(false),
            &bk,
        )
        .unwrap();
        // 无命中的 b.txt 不计 files；replacements = 变化行数（a.txt 2 行 + c.txt 2 行）
        assert_eq!(out.files, 2);
        assert_eq!(out.replacements, 4);
        assert!(out.errors.is_empty());
        assert_eq!(
            std::fs::read_to_string(dir.join("a.txt")).unwrap(),
            "hello baz\nbar baz baz\n"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("c.txt")).unwrap(),
            "baz\r\nbaz\r\n",
            "行尾必须保真"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("b.txt")).unwrap(),
            "nothing here\n"
        );
        let b = backups.lock().unwrap();
        assert_eq!(b.len(), 2, "每个改动文件留底一次");
        assert!(b.iter().any(|(_, t)| t.contains("hello foo")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn replace_preserves_utf8_bom_and_gbk() {
        let dir = tmp_tree("enc");
        // UTF-8 + BOM
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice("foo here\n".as_bytes());
        std::fs::write(dir.join("bom.txt"), &bytes).unwrap();
        // GBK（"中" = D6 D0）+ ASCII 命中词
        let mut gbk = vec![0xD6u8, 0xD0];
        gbk.extend_from_slice(b"foo\n");
        std::fs::write(dir.join("gbk.txt"), &gbk).unwrap();
        let out = replace_in_files(
            &dir,
            "foo",
            "baz",
            false,
            false,
            &[],
            &caps(),
            &AtomicBool::new(false),
            &|_: &str, _: &str| {},
        )
        .unwrap();
        assert_eq!(out.files, 2);
        let got_bom = std::fs::read(dir.join("bom.txt")).unwrap();
        assert!(got_bom.starts_with(&[0xEF, 0xBB, 0xBF]), "BOM 应保留");
        assert_eq!(&got_bom[3..], b"baz here\n");
        let got_gbk = std::fs::read(dir.join("gbk.txt")).unwrap();
        assert_eq!(&got_gbk[..2], &[0xD6, 0xD0], "GBK 双字节应原样保留");
        assert_eq!(&got_gbk[2..], b"baz\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn replace_is_literal_not_regex() {
        let dir = tmp_tree("literal");
        write(&dir, "a.txt", "foo\n");
        replace_in_files(
            &dir,
            "foo",
            "$1\\n",
            false,
            false,
            &[],
            &caps(),
            &AtomicBool::new(false),
            &|_: &str, _: &str| {},
        )
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("a.txt")).unwrap(),
            "$1\\n\n",
            "替换文本按字面量写入（无反向引用/转义展开，同老架构）"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn replace_leaves_binary_untouched() {
        let dir = tmp_tree("replbin");
        std::fs::write(dir.join("b.dat"), b"foo\0foo").unwrap();
        let out = replace_in_files(
            &dir,
            "foo",
            "baz",
            false,
            false,
            &[],
            &caps(),
            &AtomicBool::new(false),
            &|_: &str, _: &str| {},
        )
        .unwrap();
        assert_eq!((out.files, out.replacements), (0, 0));
        assert_eq!(std::fs::read(dir.join("b.dat")).unwrap(), b"foo\0foo");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn replace_reply_json_matches_frontend_contract() {
        let out = ReplaceOutcome {
            files: 3,
            replacements: 9,
            errors: vec!["x: 读取失败 拒绝访问".to_string()],
        };
        let v: serde_json::Value = serde_json::from_str(&replace_reply_json(&out, None)).unwrap();
        assert_eq!(v["t"], "replaceInFilesResult");
        assert_eq!(v["files"], 3);
        assert_eq!(v["replacements"], 9);
        assert_eq!(v["errors"].as_array().unwrap().len(), 1);
        assert!(v.get("error").is_none(), "无错时不应出现 error 键");
        // root 非目录 → error + 零计数 + 空数组合集
        let v2 = serde_json::json!({"t":"replaceInFiles","root":"C:/nope/nope","pattern":"x","replacement":"y"});
        let j2: serde_json::Value =
            serde_json::from_str(&replace_from_payload(&v2, &caps(), &|_: &str, _: &str| {})).unwrap();
        assert_eq!(j2["files"], 0);
        assert_eq!(j2["replacements"], 0);
        assert_eq!(j2["errors"].as_array().unwrap().len(), 0);
        assert!(j2["error"].as_str().unwrap().contains("目录不存在"));
        // 空 pattern 显式拒绝（老架构无守卫会退化成逐字符插入）
        let v3 = serde_json::json!({"t":"replaceInFiles","root":"C:/x","pattern":"","replacement":"y"});
        let j3: serde_json::Value =
            serde_json::from_str(&replace_from_payload(&v3, &caps(), &|_: &str, _: &str| {})).unwrap();
        assert!(j3["error"].as_str().unwrap().contains("pattern"));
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

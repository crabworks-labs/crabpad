//! 跨文件查找（P4 工作区级 `searchInFiles`）——新架构 E5/A.12。
//!
//! **语义对齐**：匹配核心直接复用 `crabpad_editor::find`（`Condition`/`Rule`/`line_hits`），
//! 与老架构 `src/find.rs` 的行匹配同源（老架构体检曾记「查找条件模型双实现」为已知偏离，
//! 新架构不复制第三份）：
//!   - `wholeWord=false` → `Rule::Contains`；`true` → `Rule::WholeWord`
//!   - 回包形状严格对齐前端校验器 `ui/src/bridge/protocol/editor.ts:
//!     SearchInFilesResultMessage`：`{t, previewId?, results:[{path, occurrences, hits:[{line, text}]}],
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

use std::hash::{BuildHasher, RandomState};
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use crabpad_editor::find::{line_hit_count_up_to, line_hits, Condition, Rule};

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
    /// 未被行预览裁剪的真实、不重叠匹配处数。
    pub occurrences: usize,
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

#[derive(PartialEq)]
struct Query {
    root: PathBuf,
    pattern: String,
    case_sensitive: bool,
    whole_word: bool,
    filters: Vec<String>,
}

impl Query {
    fn from_payload(v: &serde_json::Value) -> Result<Self, String> {
        let root = v["root"].as_str().filter(|s| !s.is_empty()).ok_or("缺少 root（工作区根目录）")?;
        let pattern = v["pattern"].as_str().filter(|s| !s.is_empty()).ok_or("缺少 pattern（查找内容）")?;
        let root = PathBuf::from(root);
        if !root.is_dir() {
            return Err(format!("目录不存在或不可访问: {}", root.display()));
        }
        let flag = |key| match v.get(key) {
            None => Ok(false),
            Some(val) => val.as_bool().ok_or_else(|| format!("{key} 不是布尔值")),
        };
        let filters = v.get("filters").map(|f| serde_json::from_value(f.clone())).transpose()
            .map_err(|_| "filters 不是字符串数组")?.unwrap_or_default();
        Ok(Self { root, pattern: pattern.into(), case_sensitive: flag("caseSensitive")?,
            whole_word: flag("wholeWord")?, filters })
    }

    fn condition(&self) -> Condition {
        Condition { connector: None, rule: if self.whole_word { Rule::WholeWord } else { Rule::Contains },
            text: self.pattern.clone(), case_sensitive: self.case_sensitive }
    }
}

struct PreviewFile {
    path: PathBuf,
    resolved: PathBuf,
    stamp: u64,
    occurrences: usize,
}

struct Preview {
    id: u64,
    query: Query,
    files: Vec<PreviewFile>,
}

// 只保留最近一次完整查找的有界清单；原文不跨请求常驻，文件版本戳不出进程。
#[derive(Default)]
struct PreviewState {
    generation: u64,
    preview: Option<Preview>,
}

impl PreviewState {
    fn begin_search(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1).max(1);
        self.preview = None;
        self.generation
    }

    fn publish(&mut self, generation: u64, preview: Option<Preview>) {
        if self.generation == generation {
            self.preview = preview;
        }
    }
}

static PREVIEW: Mutex<PreviewState> = Mutex::new(PreviewState { generation: 0, preview: None });
static STAMPS: LazyLock<RandomState> = LazyLock::new(RandomState::new);

fn preview_id(v: &serde_json::Value) -> Option<u64> {
    v["previewId"].as_u64().filter(|&id| (1..=9_007_199_254_740_991).contains(&id))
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
fn reply_json(outcome: &ScanOutcome, error: Option<&str>, id: Option<u64>) -> String {
    let results: Vec<serde_json::Value> = outcome
        .results
        .iter()
        .map(|f| {
            let hits: Vec<serde_json::Value> = f
                .hits
                .iter()
                .map(|(line, text)| serde_json::json!({ "line": line, "text": text }))
                .collect();
            serde_json::json!({ "path": f.path, "hits": hits, "occurrences": f.occurrences })
        })
        .collect();
    let mut obj = serde_json::Map::new();
    obj.insert("t".into(), serde_json::json!("searchInFilesResult"));
    obj.insert("results".into(), serde_json::Value::Array(results));
    obj.insert("truncated".into(), serde_json::json!(outcome.truncated));
    obj.insert("scanned".into(), serde_json::json!(outcome.scanned));
    obj.insert("skipped".into(), serde_json::json!(outcome.skipped));
    if let Some(id) = id { obj.insert("previewId".into(), id.into()); }
    if let Some(e) = error {
        obj.insert("error".into(), serde_json::json!(e));
    }
    serde_json::Value::Object(obj).to_string()
}

/// 工作区跨文件扫描。后台线程通过 `cancel` 提前结束遍历，截断结果不会成为可替换预览。
pub fn scan(
    root: &Path,
    pattern: &str,
    case_sensitive: bool,
    whole_word: bool,
    filters: &[String],
    caps: &Caps,
    cancel: &AtomicBool,
) -> ScanOutcome {
    scan_for_preview(&Query { root: root.into(), pattern: pattern.into(),
        case_sensitive, whole_word, filters: filters.to_vec() }, caps, cancel).0
}

fn scan_for_preview(query: &Query, caps: &Caps, cancel: &AtomicBool) -> (ScanOutcome, Vec<PreviewFile>) {
    let mut out = ScanOutcome::default();
    let mut files = Vec::new();
    let root = &query.root;
    let Ok(root_resolved) = root.canonicalize() else { return (out, files) };
    if query.pattern.is_empty() || !root.is_dir() {
        return (out, files);
    }
    let conds = [query.condition()];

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
            if !ft.is_file() || !filters_allow(&query.filters, &name, &child_rel) {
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
            let resolved = match path.canonicalize() {
                Ok(p) if p.starts_with(&root_resolved) => p,
                _ => { out.skipped += 1; continue; }
            };
            let bytes = match std::fs::read(&resolved) {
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
            let mut occurrences = 0;
            for (i, line) in text.split('\n').enumerate() {
                let line = line.strip_suffix('\r').unwrap_or(line);
                let remaining = caps.max_hits.saturating_sub(total_hits + occurrences);
                if remaining == 0 { out.truncated = true; break; }
                let count = line_hit_count_up_to(&conds[0], line, remaining);
                if count != 0 {
                    // 预览行截断（无省略号，同老架构 SIF_PREVIEW_CHARS）
                    hits.push((i + 1, line.chars().take(caps.preview_chars).collect()));
                    occurrences += count;
                    if total_hits + occurrences >= caps.max_hits { break; }
                }
            }
            if !hits.is_empty() {
                total_hits += occurrences;
                out.results.push(FileHits {
                    path: path.to_string_lossy().to_string(),
                    occurrences,
                    hits,
                });
                files.push(PreviewFile { path, resolved, stamp: STAMPS.hash_one(&bytes), occurrences });
                if total_hits >= caps.max_hits {
                    out.truncated = true;
                    break 'walk;
                }
            }
        }
    }
    // 结果按路径排序（确定性 UI；老架构为遍历序——小偏离，已在台账注明）
    out.results.sort_by(|a, b| a.path.cmp(&b.path));
    (out, files)
}

/// 便捷入口：从桥命令载荷直接产回包（root 非法/空 pattern 走 error 分支）。
/// 无取消位版本（单测 / 同步路径）；后台路径用 `reply_from_payload_cancellable`。
pub fn reply_from_payload(v: &serde_json::Value, caps: &Caps) -> String {
    reply_from_payload_cancellable(v, caps, &AtomicBool::new(false))
}

/// 可取消版：`cancel` 由桥命令 `searchCancel` 置位，扫描循环逐条目检查，
/// 命中即 `truncated=true` 提前收工，返回**已收集的部分结果**（与老架构
/// 「取消 → 部分结果」语义一致）。
pub fn reserve_search_generation() -> u64 {
    PREVIEW.lock().unwrap_or_else(|e| e.into_inner()).begin_search()
}

pub fn reply_from_payload_cancellable(
    v: &serde_json::Value,
    caps: &Caps,
    cancel: &AtomicBool,
) -> String {
    let generation = reserve_search_generation();
    reply_from_payload_for_generation(v, caps, cancel, generation)
}

pub fn reply_from_payload_for_generation(
    v: &serde_json::Value,
    caps: &Caps,
    cancel: &AtomicBool,
    generation: u64,
) -> String {
    let mut preview = None;
    let reply = search_session(&mut preview, v, caps, cancel);
    PREVIEW.lock().unwrap_or_else(|e| e.into_inner()).publish(generation, preview);
    reply
}

fn search_session(pending: &mut Option<Preview>, v: &serde_json::Value, caps: &Caps, cancel: &AtomicBool) -> String {
    *pending = None; // 包括失败、截断、无命中或无 previewId 的只读请求
    let id = preview_id(v);
    let query = match Query::from_payload(v) {
        Ok(query) => query,
        Err(e) => return reply_json(&ScanOutcome::default(), Some(&e), id),
    };
    let (out, files) = scan_for_preview(&query, caps, cancel);
    if let Some(id) = id.filter(|_| !out.truncated && !files.is_empty()) {
        *pending = Some(Preview { id, query, files });
    }
    reply_json(&out, None, id)
}

/// 跨文件替换结果（回包字段一一对应）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReplaceOutcome {
    pub files: usize,
    pub replacements: usize,
    pub errors: Vec<String>,
}

/// 构造与前端 `ReplaceInFilesResultMessage` 严格同形的 JSON（`errors` 恒为数组）。
fn replace_reply_json(outcome: &ReplaceOutcome, error: Option<&str>, id: Option<u64>) -> String {
    let mut obj = serde_json::Map::new();
    obj.insert("t".into(), serde_json::json!("replaceInFilesResult"));
    obj.insert("files".into(), serde_json::json!(outcome.files));
    if let Some(id) = id { obj.insert("previewId".into(), id.into()); }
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
fn append_replaced_line(out: &mut String, conds: &[Condition], line: &str, replacement: &str) -> usize {
    let hits = line_hits(conds, line);
    if hits.is_empty() {
        out.push_str(line);
        return 0;
    }
    let chars: Vec<char> = line.chars().collect();
    let mut cursor = 0usize;
    let mut changes = 0;
    for h in &hits {
        if h.start > cursor && h.start <= chars.len() {
            out.extend(chars[cursor..h.start].iter());
        }
        out.push_str(replacement);
        if !chars[h.start..h.start + h.len].iter().copied().eq(replacement.chars()) { changes += 1; }
        cursor = (h.start + h.len).min(chars.len());
    }
    if cursor < chars.len() {
        out.extend(chars[cursor..].iter());
    }
    changes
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

/// 只写已确认的普通文件。打开现有文件时不截断、不重建；同一把文件锁覆盖版本检查、备份及写回。
fn replace_preview_file(
    target: &PreviewFile, conds: &[Condition], replacement: &str, max_bytes: u64,
    ensure_single_link: &dyn Fn(&std::fs::File) -> Result<(), String>,
    backup: &dyn Fn(&str, &str) -> Result<(), String>,
) -> Result<usize, String> {
    let stale = "文件与预览不一致，请重新查找";
    if target.path.canonicalize().ok().as_ref() != Some(&target.resolved) {
        return Err(stale.into());
    }
    let mut file = std::fs::OpenOptions::new().read(true).write(true).open(&target.resolved)
        .map_err(|e| format!("打开预览文件失败：{e}"))?;
    file.try_lock().map_err(|e| format!("无法锁定预览文件：{e}"))?;
    ensure_single_link(&file)?;
    let mut bytes = Vec::new();
    (&mut file).take(max_bytes.saturating_add(1)).read_to_end(&mut bytes)
        .map_err(|e| format!("读取失败：{e}"))?;
    if bytes.len() as u64 > max_bytes || STAMPS.hash_one(&bytes) != target.stamp {
        return Err(stale.into());
    }
    let (text, enc) = crabpad_text::detect_and_decode(&bytes);
    let bom = had_bom(&bytes, enc);
    let mut replaced = String::with_capacity(text.len());
    let mut changes = 0;
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 { replaced.push('\n'); }
        let body = line.strip_suffix('\r').unwrap_or(line);
        changes += append_replaced_line(&mut replaced, conds, body, replacement);
        if body.len() != line.len() { replaced.push('\r'); }
    }
    if changes == 0 { return Ok(0); }
    if changes > target.occurrences { return Err(stale.into()); }
    let bytes_out = crabpad_text::save_encode_with_bom(&replaced, enc, bom);
    backup(&target.path.to_string_lossy(), &text).map_err(|e| format!("备份失败，未替换：{e}"))?;
    file.rewind().and_then(|_| file.write_all(&bytes_out))
        .and_then(|_| file.set_len(bytes_out.len() as u64)).map_err(|e| format!("写入失败：{e}"))?;
    Ok(changes)
}

fn apply_preview(
    preview: Preview, replacement: &str, caps: &Caps,
    ensure_single_link: &dyn Fn(&std::fs::File) -> Result<(), String>,
    backup: &dyn Fn(&str, &str) -> Result<(), String>,
) -> ReplaceOutcome {
    let conds = [preview.query.condition()];
    let mut out = ReplaceOutcome::default();
    for target in &preview.files {
        match replace_preview_file(target, &conds, replacement, caps.max_file_bytes, ensure_single_link, backup) {
            Ok(0) => (),
            Ok(n) => { out.files += 1; out.replacements += n; }
            Err(e) => out.errors.push(format!("{}: {e}", target.path.display())),
        }
    }
    out
}

fn take_preview_for_replace(
    pending: &mut Option<Preview>, v: &serde_json::Value,
) -> Result<(Preview, String), String> {
    let query = Query::from_payload(v)?;
    let id = preview_id(v).ok_or("缺少已确认的预览，请重新查找")?;
    if !pending.as_ref().is_some_and(|p| p.id == id) {
        return Err("预览已失效或不完整，请重新查找".into());
    }
    let preview = pending.take().unwrap(); // 单次兑现；旧请求不能取走较新的预览
    if preview.query != query { return Err("查找条件与预览不一致，请重新查找".into()); }
    let replacement = v["replacement"].as_str().ok_or("缺少 replacement（替换内容）")?.to_owned();
    Ok((preview, replacement))
}

#[cfg(test)]
fn replace_session_with_guard(
    pending: &mut Option<Preview>, v: &serde_json::Value, caps: &Caps,
    ensure_single_link: &dyn Fn(&std::fs::File) -> Result<(), String>,
    backup: &dyn Fn(&str, &str) -> Result<(), String>,
) -> Result<ReplaceOutcome, String> {
    let (preview, replacement) = take_preview_for_replace(pending, v)?;
    Ok(apply_preview(preview, &replacement, caps, ensure_single_link, backup))
}

#[cfg(test)]
fn replace_session(
    pending: &mut Option<Preview>, v: &serde_json::Value, caps: &Caps,
    backup: &dyn Fn(&str, &str) -> Result<(), String>,
) -> Result<ReplaceOutcome, String> {
    replace_session_with_guard(pending, v, caps, &|_| Ok(()), backup)
}

/// 桥命令沿用 replaceInFiles。只消费本次预览里的路径，不再遍历目录找更多文件。
pub fn replace_from_payload(
    v: &serde_json::Value, caps: &Caps,
    ensure_single_link: &dyn Fn(&std::fs::File) -> Result<(), String>,
    backup: &dyn Fn(&str, &str) -> Result<(), String>,
) -> String {
    let prepared = {
        let mut state = PREVIEW.lock().unwrap_or_else(|e| e.into_inner());
        take_preview_for_replace(&mut state.preview, v)
    };
    match prepared {
        Ok((preview, replacement)) => {
            let out = apply_preview(preview, &replacement, caps, ensure_single_link, backup);
            replace_reply_json(&out, None, preview_id(v))
        }
        Err(e) => replace_reply_json(&ReplaceOutcome::default(), Some(&e), preview_id(v)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    static SEQ: AtomicUsize = AtomicUsize::new(0);
    static PREVIEW_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn tmp_tree(tag: &str) -> PathBuf {
        let n = SEQ.fetch_add(1, Ordering::SeqCst);
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        let project = manifest.ancestors().nth(2).expect("workspace root");
        let scratch = std::env::var_os("CRABPAD_TEST_TMP")
            .or_else(|| std::env::var_os("CARGO_TARGET_TMPDIR"))
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                let target = std::env::var_os("CARGO_TARGET_DIR")
                    .map(PathBuf::from)
                    .map(|path| if path.is_absolute() { path } else { project.join(path) })
                    .unwrap_or_else(|| project.join("target"));
                target.join("tmp")
            });
        let dir = scratch.join(format!(
            "workspace-find-{}-{}-{}",
            std::process::id(),
            tag,
            n
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap_or_else(|error| panic!("cannot create test scratch {}: {error}", dir.display()));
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
    fn scan_respects_the_hit_budget_across_source_lines() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut limit = caps();
        limit.max_hits = 7;
        let out = scan(&root, "use", false, false, &[], &limit, &AtomicBool::new(false));
        assert!(
            out.truncated,
            "the source tree contains more than the configured hit budget: scanned={}, skipped={}, files={}, occurrences={}",
            out.scanned,
            out.skipped,
            out.results.len(),
            out.results.iter().map(|file| file.occurrences).sum::<usize>()
        );
        assert_eq!(out.results.iter().map(|file| file.occurrences).sum::<usize>(), 7);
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

    fn request(dir: &Path, pattern: &str, replacement: &str) -> serde_json::Value {
        serde_json::json!({"root":dir, "pattern":pattern, "replacement":replacement, "previewId":1})
    }

    fn preview_request(v: &serde_json::Value, caps: &Caps) -> Option<Preview> {
        let mut pending = None;
        search_session(&mut pending, v, caps, &AtomicBool::new(false));
        pending
    }

    #[test]
    fn newer_preview_request_wins_over_out_of_order_completion() {
        fn preview(id: u64) -> Preview {
            Preview {
                id,
                query: Query {
                    root: PathBuf::new(),
                    pattern: String::new(),
                    case_sensitive: false,
                    whole_word: false,
                    filters: Vec::new(),
                },
                files: Vec::new(),
            }
        }

        let mut state = PreviewState::default();
        let first = state.begin_search();
        let second = state.begin_search();
        assert_ne!(first, second);

        state.publish(first, Some(preview(1)));
        assert!(state.preview.is_none(), "旧扫描不得覆盖新请求状态");
        state.publish(second, Some(preview(2)));
        assert_eq!(state.preview.as_ref().map(|p| p.id), Some(2));
    }
    #[test]
    fn late_old_worker_cannot_clear_or_replace_the_newer_preview() {
        fn preview(id: u64) -> Preview {
            Preview {
                id,
                query: Query { root: PathBuf::new(), pattern: String::new(), case_sensitive: false,
                    whole_word: false, filters: Vec::new() },
                files: Vec::new(),
            }
        }
        let mut state = PreviewState::default();
        // Bridge request order reserves both generations before either worker runs.
        let older_request = state.begin_search();
        let newer_request = state.begin_search();
        state.publish(newer_request, Some(preview(2)));
        state.publish(older_request, Some(preview(1)));

        assert_eq!(state.preview.as_ref().map(|p| p.id), Some(2),
            "request order, not worker scheduling order, decides which preview is current");
    }

    #[test]
    fn replace_preview_never_adds_files_or_overwrites_changed_or_missing_targets() {
        let dir = tmp_tree("preview-drift");
        for name in ["ok.txt", "changed.txt", "gone.txt"] { write(&dir, name, "red red\r\n"); }
        let req = request(&dir, "red", "blue");
        let mut pending = preview_request(&req, &caps());
        write(&dir, "new.txt", "red red\r\n");
        write(&dir, "changed.txt", "RED red\r\n"); // 相同长度、命中处数，内容不同
        std::fs::remove_file(dir.join("gone.txt")).unwrap();
        let out = replace_session(&mut pending, &req, &caps(), &|p, t| {
            assert!(p.ends_with("ok.txt"));
            assert_eq!(t, "red red\r\n");
            Ok(())
        }).unwrap();
        assert_eq!((out.files, out.replacements), (1, 2));
        for name in ["changed.txt", "gone.txt"] {
            assert!(out.errors.iter().any(|e| e.contains(name) && e.contains("预览")), "{out:?}");
        }
        assert_eq!(std::fs::read(dir.join("ok.txt")).unwrap(), b"blue blue\r\n");
        assert_eq!(std::fs::read(dir.join("changed.txt")).unwrap(), b"RED red\r\n");
        assert_eq!(std::fs::read(dir.join("new.txt")).unwrap(), b"red red\r\n");
        assert!(!dir.join("gone.txt").exists());
        assert!(replace_session(&mut pending, &req, &caps(), &|_, _| panic!("重放")).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn replace_preview_rejects_changed_query_old_id_and_truncation() {
        let dir = tmp_tree("preview-invalid");
        write(&dir, "a.md", "red red\n");
        let req = request(&dir, "red", "blue");
        let never = |_: &str, _: &str| -> Result<(), String> { panic!("未经授权，不应备份") };
        for (key, value) in [("pattern", serde_json::json!("r")), ("wholeWord", true.into()),
            ("caseSensitive", true.into()), ("filters", serde_json::json!(["*.md"])), ("previewId", 2.into())] {
            let mut changed = req.clone();
            changed[key] = value;
            assert!(replace_session(&mut preview_request(&req, &caps()), &changed, &caps(), &never)
                .unwrap_err().contains("预览"), "{key}");
        }
        let mut pending = preview_request(&req, &caps());
        for cancel in [false, true] {
            let small = Caps { max_hits: 1, ..caps() };
            let json = search_session(&mut pending, &req, &small, &AtomicBool::new(cancel));
            let reply: serde_json::Value = serde_json::from_str(&json).unwrap();
            assert_eq!(reply["truncated"], true);
            assert!(replace_session(&mut pending, &req, &caps(), &never).unwrap_err().contains("预览"));
        }
        assert_eq!(std::fs::read(dir.join("a.md")).unwrap(), b"red red\n");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn replace_preview_does_not_write_through_unconfirmed_hard_link() {
        let dir = tmp_tree("preview-links");
        write(&dir, "shown.txt", "red red\n");
        let hidden = dir.join("not-in-filter.md");
        std::fs::hard_link(dir.join("shown.txt"), &hidden).unwrap();
        let mut req = request(&dir, "red", "blue");
        req["filters"] = serde_json::json!(["*.txt"]);
        let out = replace_session_with_guard(
            &mut preview_request(&req, &caps()), &req, &caps(),
            &|_| Err("文件存在硬链接，无法安全替换".into()),
            &|_, _| panic!("硬链接文件不应创建备份"),
        ).unwrap();
        assert_eq!((out.files, out.replacements), (0, 0));
        assert!(out.errors.iter().any(|error| error.contains("硬链接")), "{out:?}");
        assert_eq!(std::fs::read(&hidden).unwrap(), b"red red\n", "过滤外的硬链接不能被改写");
        assert_eq!(std::fs::read(dir.join("shown.txt")).unwrap(), b"red red\n");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn replace_counts_occurrences_and_records_backup() {
        let dir = tmp_tree("repl");
        write(&dir, "a.txt", "hello foo\nbar foo foo\n");
        write(&dir, "b.txt", "nothing here\n");
        write(&dir, "c.txt", "foo\r\nfoo\r\n"); // CRLF 保真
        let backups: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());
        let bk = |p: &str, t: &str| {
            backups.lock().unwrap().push((p.to_string(), t.to_string()));
            Ok(())
        };
        let req = request(&dir, "foo", "baz");
        let out = replace_session(&mut preview_request(&req, &caps()), &req, &caps(), &bk).unwrap();
        // 无命中的 b.txt 不计 files；第二行两个 foo 是两处，不是一处。
        assert_eq!(out.files, 2);
        assert_eq!(out.replacements, 5);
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
        let req = request(&dir, "foo", "baz");
        let out = replace_session(&mut preview_request(&req, &caps()), &req, &caps(), &|_, _| Ok(())).unwrap();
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
        let req = request(&dir, "foo", "$1\\n");
        replace_session(&mut preview_request(&req, &caps()), &req, &caps(), &|_, _| Ok(())).unwrap();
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
        let req = request(&dir, "foo", "baz");
        let err = replace_session(&mut preview_request(&req, &caps()), &req, &caps(), &|_, _| panic!("不应备份")).unwrap_err();
        assert!(err.contains("预览"), "{err}");
        assert_eq!(std::fs::read(dir.join("b.dat")).unwrap(), b"foo\0foo");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn new_search_can_reserve_generation_while_replacement_is_in_backup() {
        use std::{sync::mpsc, thread, time::Duration};
        let _preview_guard = PREVIEW_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let dir = tmp_tree("replace-backup-search");
        let file = dir.join("a.txt");
        std::fs::write(&file, "foo").unwrap();
        let req = request(&dir, "foo", "baz");
        let generation = reserve_search_generation();
        reply_from_payload_for_generation(&req, &caps(), &AtomicBool::new(false), generation);

        let (next, reply) = thread::scope(|scope| {
            let (entered, backing_up) = mpsc::channel();
            let (release_backup, resume) = mpsc::channel();
            let replace_req = &req;
            let replacement = scope.spawn(move || {
                replace_from_payload(replace_req, &caps(), &|_| Ok(()), &|_, _| {
                    entered.send(()).unwrap();
                    resume.recv().unwrap();
                    Ok(())
                })
            });
            backing_up.recv_timeout(Duration::from_secs(5)).expect("replacement reached backup");
            let (reserved, get_next) = mpsc::channel();
            scope.spawn(move || reserved.send(reserve_search_generation()));
            let next = get_next.recv_timeout(Duration::from_secs(3));
            release_backup.send(()).unwrap();
            (next, replacement.join().unwrap())
        });
        let reply: serde_json::Value = serde_json::from_str(&reply).unwrap();
        assert_eq!(reply["replacements"], 1, "{reply}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "baz");
        std::fs::remove_dir_all(&dir).unwrap();
        assert_ne!(next.expect("search reservation waited for replacement I/O"), generation);
    }

    #[test]
    fn replace_reply_json_matches_frontend_contract() {
        let _preview_guard = PREVIEW_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let out = ReplaceOutcome {
            files: 3,
            replacements: 9,
            errors: vec!["x: 读取失败 拒绝访问".to_string()],
        };
        let v: serde_json::Value = serde_json::from_str(&replace_reply_json(&out, None, Some(4))).unwrap();
        assert_eq!(v["previewId"], 4);
        assert_eq!(v["t"], "replaceInFilesResult");
        assert_eq!(v["files"], 3);
        assert_eq!(v["replacements"], 9);
        assert_eq!(v["errors"].as_array().unwrap().len(), 1);
        assert!(v.get("error").is_none(), "无错时不应出现 error 键");
        // root 非目录 → error + 零计数 + 空数组合集
        let v2 = serde_json::json!({"t":"replaceInFiles","root":"C:/nope/nope","pattern":"x","replacement":"y"});
        let j2: serde_json::Value =
            serde_json::from_str(&replace_from_payload(&v2, &caps(), &|_| Ok(()), &|_, _| Ok(()))).unwrap();
        assert_eq!(j2["files"], 0);
        assert_eq!(j2["replacements"], 0);
        assert_eq!(j2["errors"].as_array().unwrap().len(), 0);
        assert!(j2["error"].as_str().unwrap().contains("目录不存在"));
        // 空 pattern 显式拒绝（老架构无守卫会退化成逐字符插入）
        let v3 = serde_json::json!({"t":"replaceInFiles","root":"C:/x","pattern":"","replacement":"y"});
        let j3: serde_json::Value =
            serde_json::from_str(&replace_from_payload(&v3, &caps(), &|_| Ok(()), &|_, _| Ok(()))).unwrap();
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
                occurrences: 2,
                hits: vec![(3usize, "line text".to_string())],
            }],
            truncated: false,
            scanned: 7,
            skipped: 1,
        };
        let s = reply_json(&out, None, Some(4));
        let v: serde_json::Value = serde_json::from_str(&s).unwrap();
        assert_eq!(v["t"], "searchInFilesResult");
        assert_eq!(v["truncated"], false);
        assert_eq!(v["scanned"], 7);
        assert_eq!(v["skipped"], 1);
        assert!(v.get("error").is_none(), "无错时不应出现 error 键");
        assert_eq!(v["results"][0]["path"], "C:/w/a.md");
        assert_eq!(v["results"][0]["hits"][0]["line"], 3);
        assert_eq!(v["results"][0]["hits"][0]["text"], "line text");
        assert_eq!(v["previewId"], 4);
        assert_eq!(v["results"][0]["occurrences"], 2);
        // 出错时 error 必须存在且为字符串
        let e = reply_json(&ScanOutcome::default(), Some("boom"), None);
        let ev: serde_json::Value = serde_json::from_str(&e).unwrap();
        assert_eq!(ev["error"], "boom");
        assert_eq!(ev["results"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn reply_from_payload_error_branches() {
        let _preview_guard = PREVIEW_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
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

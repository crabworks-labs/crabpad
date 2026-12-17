//! 独立日志数据源：稀疏行索引、跨文件虚拟拼接与联合查找。原文件从不写入。
//! 平台文件身份由宿主注入；追加只索引新增字节，替换/截断重建索引。

use std::{collections::{HashMap, HashSet}, fs::File, io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf}, sync::atomic::{AtomicBool, Ordering}, time::{Instant, SystemTime, UNIX_EPOCH}};
use serde_json::{Value, json};
use crabpad_editor::find::SearchPattern;
use crate::large::{Enc, MAX_WINDOW_LINES, SNIFF_BYTES};

const INDEX_STEP: u64 = 256;
const MAX_INDEX_OFFSETS: usize = 131072;
const MAX_INDEX_BYTES: usize = 32 * 1024 * 1024;
const MAX_ROW_BYTES: usize = 64 * 1024;
const MAX_SEARCH_LINE_BYTES: usize = 8 * 1024 * 1024;
const MAX_PAGE_BYTES: usize = 1024 * 1024;
const MAX_HITS: usize = 10000;
const MAX_FILES: usize = 128;
const MAX_SAFE_INTEGER: u64 = 9007199254740991;

type OpenResult = Result<(File, String), String>;

#[derive(Default)]
pub struct LogBook {
    indexes: HashMap<String, LogIndex>,
}

struct LogIndex {
    file: File,
    identity: String,
    version: u64,
    replaced: bool,
    len: u64,
    modified: Option<SystemTime>,
    encoding: Enc,
    offsets: Vec<u64>,
    total: u64,
    last_start: u64,
    ends_newline: bool,
    head: Vec<u8>,
    tail: Vec<u8>,
}

fn is_compressed_path(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    [".gz", ".zip", ".bz2", ".xz", ".zst", ".7z"].iter().any(|ext| name.ends_with(ext))
}

pub fn is_log_path(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    !is_compressed_path(path) && (name.ends_with(".log") || name.contains(".log."))
}

fn key(path: &Path) -> String {
    let path = path.to_string_lossy().replace('\\', "/");
    if cfg!(windows) { path.to_lowercase() } else { path }
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) { Err("日志操作已取消".into()) } else { Ok(()) }
}

/// 读一条物理行；超过保留上限的字节照样消费，不能把半行当成后续行。
fn record(reader: &mut impl BufRead, limit: usize, cancel: &AtomicBool) -> Result<Option<(Vec<u8>, u64, bool, bool)>, String> {
    let mut bytes = Vec::new();
    let mut consumed = 0u64;
    let mut newline = false;
    let mut clipped = false;
    loop {
        check_cancel(cancel)?;
        let available = reader.fill_buf().map_err(|e| format!("读取日志失败：{e}"))?;
        if available.is_empty() { break; }
        let end = available.iter().position(|b| *b == b'\n');
        let take = end.map_or(available.len(), |i| i + 1);
        let content = end.unwrap_or(take);
        let retained = content.min(limit.saturating_sub(bytes.len()));
        bytes.extend_from_slice(&available[..retained]);
        clipped |= retained < content;
        consumed += take as u64;
        reader.consume(take);
        if end.is_some() { newline = true; break; }
    }
    if consumed == 0 { return Ok(None); }
    if newline && !clipped && bytes.last() == Some(&b'\r') { bytes.pop(); }
    Ok(Some((bytes, consumed, newline, clipped)))
}

fn sample(file: &mut File, start: u64, len: usize) -> Result<Vec<u8>, String> {
    file.seek(SeekFrom::Start(start)).map_err(|e| e.to_string())?;
    let mut bytes = vec![0; len];
    file.read_exact(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes)
}

impl LogIndex {
    fn refresh(previous: Option<Self>, mut file: File, identity: String, cancel: &AtomicBool) -> Result<Self, String> {
        let meta = file.metadata().map_err(|e| e.to_string())?;
        if !meta.is_file() { return Err("日志来源不是普通文件".into()); }
        let len = meta.len();
        let modified = meta.modified().ok();
        let version = previous.as_ref().map_or(1, |index| index.version.saturating_add(1).min(MAX_SAFE_INTEGER));
        if let Some(mut index) = previous {
            if index.identity == identity && index.len == len && index.modified == modified {
                index.file = file;
                return Ok(index);
            }
            let append = index.identity == identity && len > index.len
                && sample(&mut file, 0, index.head.len())? == index.head
                && sample(&mut file, index.len.saturating_sub(index.tail.len() as u64), index.tail.len())? == index.tail;
            if append {
                let start = if index.ends_newline { index.len } else { index.last_start };
                if !index.ends_newline && index.total > 0 { index.total -= 1; }
                index.offsets.truncate(index.total.div_ceil(INDEX_STEP) as usize);
                index.file = file;
                index.scan(start, len, cancel)?;
                index.modified = modified;
                index.version = version;
                index.replaced = false;
                return Ok(index);
            }
        }
        let sniff = sample(&mut file, 0, len.min(SNIFF_BYTES as u64) as usize)?;
        let (_, name) = crabpad_text::detect_and_decode(&sniff);
        let encoding = crate::large::large_encoding(Some(name))?;
        let mut index = Self { file, identity, version, replaced: true, len: 0, modified, encoding, offsets: Vec::new(),
            total: 0, last_start: 0, ends_newline: true, head: Vec::new(), tail: Vec::new() };
        index.scan(0, len, cancel)?;
        Ok(index)
    }

    fn scan(&mut self, start: u64, len: u64, cancel: &AtomicBool) -> Result<(), String> {
        self.file.seek(SeekFrom::Start(start)).map_err(|e| e.to_string())?;
        let mut reader = BufReader::with_capacity(SNIFF_BYTES, (&mut self.file).take(len - start));
        let mut offset = start;
        while let Some((_, consumed, newline, _)) = record(&mut reader, 0, cancel)? {
            if self.total % INDEX_STEP == 0 {
                if self.offsets.len() >= MAX_INDEX_OFFSETS { return Err("日志行索引超过内存上限".into()); }
                self.offsets.push(offset);
            }
            self.last_start = offset;
            self.total += 1;
            self.ends_newline = newline;
            offset += consumed;
        }
        self.len = len;
        self.head = sample(&mut self.file, 0, len.min(128) as usize)?;
        self.tail = sample(&mut self.file, len.saturating_sub(128), len.min(128) as usize)?;
        Ok(())
    }

    fn text(&self, mut bytes: Vec<u8>, line: u64) -> String {
        if line == 1 && self.encoding == Enc::Utf8 && bytes.starts_with(&[0xef, 0xbb, 0xbf]) { bytes.drain(..3); }
        self.encoding.decode(&bytes)
    }

    fn rows(&mut self, path: &str, base: u64, first: u64, count: u64, row_limit: usize, budget: &mut usize, cancel: &AtomicBool) -> Result<Vec<Value>, String> {
        let marker = (first - 1) / INDEX_STEP;
        let offset = self.offsets[marker as usize];
        self.file.seek(SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
        let mut reader = BufReader::with_capacity(SNIFF_BYTES, self.file.try_clone().map_err(|e| e.to_string())?.take(self.len - offset));
        let mut line = marker * INDEX_STEP + 1;
        let mut rows = Vec::new();
        while line < first { if record(&mut reader, 0, cancel)?.is_none() { return Err("日志在读取期间发生变化，请刷新".into()); } line += 1; }
        while rows.len() < count as usize && *budget > 0 {
            let limit = row_limit.min(*budget);
            let Some((bytes, _, _, mut clipped)) = record(&mut reader, limit, cancel)? else { break };
            let mut text = self.text(bytes, line);
            if text.len() > limit {
                let mut end = limit;
                while !text.is_char_boundary(end) { end -= 1; }
                text.truncate(end);
                clipped = true;
            }
            *budget = budget.saturating_sub(text.len());
            rows.push(json!({"path":path, "line":line, "globalLine":base + line - 1, "text":text, "truncated":clipped}));
            line += 1;
        }
        Ok(rows)
    }
}

fn request_paths(payload: &Value) -> Result<Vec<PathBuf>, String> {
    for field in ["viewId", "requestId"] {
        if payload["log"][field].as_u64().filter(|id| *id > 0 && *id <= MAX_SAFE_INTEGER).is_none() {
            return Err(format!("日志请求缺少合法 {field}"));
        }
    }
    let paths = payload["log"]["paths"].as_array().filter(|paths| !paths.is_empty() && paths.len() <= MAX_FILES)
        .ok_or("请选择 1–128 个日志文件")?;
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for value in paths {
        let text = value.as_str().filter(|s| !s.is_empty()).ok_or("日志路径必须是非空字符串")?;
        let path = PathBuf::from(text);
        if !path.is_absolute() { return Err(format!("日志路径必须是绝对路径：{text}")); }
        if seen.insert(key(&path)) { out.push(path); }
    }
    Ok(out)
}

fn discover(seed: &Path) -> Result<Vec<PathBuf>, String> {
    let name = seed.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    let end = name.find(".log").ok_or("此文件不是 .log 日志，无法自动发现轮转切片")? + 4;
    let family = &name[..end];
    let directory = seed.parent().ok_or("日志缺少目录")?;
    let mut paths = Vec::new();
    for entry in std::fs::read_dir(directory).map_err(|e| format!("无法扫描日志目录：{e}"))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let filename = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if (filename == family || filename.starts_with(&format!("{family}.")))
            && is_log_path(&entry.path()) && entry.file_type().map_err(|e| e.to_string())?.is_file() {
            paths.push(entry.path());
            if paths.len() > MAX_FILES { return Err("轮转日志超过 128 个，请分组选择".into()); }
        }
    }
    paths.sort_by_key(|p| key(p));
    Ok(paths)
}

impl LogBook {
    pub fn clear(&mut self) { self.indexes.clear(); }

    fn sources(&mut self, paths: &[PathBuf], open: &impl Fn(&Path) -> OpenResult, cancel: &AtomicBool) -> Result<Vec<Value>, String> {
        let selected = paths.iter().map(|p| key(p)).collect::<HashSet<_>>();
        self.indexes.retain(|key, _| selected.contains(key));
        let mut sources = Vec::new();
        let mut global = 1u64;
        for path in paths {
            check_cancel(cancel)?;
            let cache_key = key(path);
            let previous = self.indexes.remove(&cache_key);
            let result = if is_compressed_path(path) {
                Err("压缩日志请先解压后再加入日志组".into())
            } else { open(path).and_then(|(file, identity)| LogIndex::refresh(previous, file, identity, cancel)) };
            let info = match result {
                Ok(index) => {
                    if self.indexes.values().map(|i| i.offsets.len() * 8).sum::<usize>() + index.offsets.len() * 8 > MAX_INDEX_BYTES {
                        return Err("日志索引总量超过 32 MiB，请缩小文件组".into());
                    }
                    let modified = index.modified.and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map(|t| (t.as_millis().min(MAX_SAFE_INTEGER as u128)) as u64).unwrap_or(0);
                    let info = json!({"path":path, "encoding":if index.encoding == Enc::Utf8 { "UTF-8" } else { "GB18030" },
                        "startLine":global, "totalLines":index.total, "modifiedMs":modified, "version":index.version});
                    global = global.checked_add(index.total).filter(|total| *total <= MAX_SAFE_INTEGER).ok_or("日志总行数超过安全整数上限")?;
                    self.indexes.insert(cache_key, index);
                    info
                }
                Err(error) => {
                    check_cancel(cancel)?;
                    json!({"path":path, "encoding":"UTF-8", "startLine":global, "totalLines":0, "modifiedMs":0, "error":error})
                }
            };
            sources.push(info);
        }
        Ok(sources)
    }

    fn ordered_sources(&mut self, payload: &Value, open: &impl Fn(&Path) -> OpenResult, cancel: &AtomicBool) -> Result<Vec<Value>, String> {
        let mut paths = request_paths(payload)?;
        if payload["log"]["action"] == "discover" { paths = discover(&paths[0])?; }
        if payload["log"]["order"] == "name" {
            paths.sort_by_key(|path| (path.file_name().unwrap_or_default().to_string_lossy().to_lowercase(), key(path)));
        }
        let mut sources = self.sources(&paths, open, cancel)?;
        match payload["log"]["order"].as_str().unwrap_or("selected") {
            "modified" => sources.sort_by_key(|source| source["modifiedMs"].as_u64().unwrap_or(0)),
            "selected" | "name" => {},
            _ => return Err("不支持的日志排序方式".into()),
        }
        let mut start = 1u64;
        for source in &mut sources {
            source["startLine"] = json!(start);
            start += source["totalLines"].as_u64().unwrap_or(0);
        }
        Ok(sources)
    }

    pub fn window(&mut self, payload: &Value, open: &impl Fn(&Path) -> OpenResult, cancel: &AtomicBool) -> Result<Value, String> {
        check_cancel(cancel)?;
        let sources = self.ordered_sources(payload, open, cancel)?;
        let total = sources.iter().map(|s| s["totalLines"].as_u64().unwrap_or(0)).sum::<u64>();
        let count = payload["count"].as_u64().unwrap_or(500).clamp(1, MAX_WINDOW_LINES);
        if payload["log"]["action"] == "tail" && payload["log"]["after"].is_array() {
            return self.follow_window(payload, sources, total, count, cancel);
        }
        let mut start = payload["startLine"].as_u64().unwrap_or(1).max(1);
        match payload["log"]["action"].as_str().unwrap_or("window") {
            "tail" => start = total.saturating_sub(count) + 1,
            "window" | "discover" => {},
            _ => return Err("不支持的日志读取动作".into()),
        }
        let mut anchor_line = None;
        if let (Some(path), Some(line)) = (payload["log"]["anchor"]["path"].as_str(), payload["log"]["anchor"]["line"].as_u64()) {
            let source = sources.iter().find(|s| key(Path::new(s["path"].as_str().unwrap_or(""))) == key(Path::new(path)))
                .ok_or("定位来源不在日志组中")?;
            if let Some(error) = source["error"].as_str() { return Err(format!("定位来源不可读：{path}：{error}")); }
            let lines = source["totalLines"].as_u64().unwrap_or(0);
            if lines == 0 { return Err("定位来源已为空，请刷新查找".into()); }
            let offset = match payload["log"]["anchor"].get("offset") {
                Some(value) => value.as_i64().filter(|offset| offset.unsigned_abs() <= MAX_SAFE_INTEGER).ok_or("日志定位偏移必须是安全整数")?,
                None => 0,
            };
            let target = (source["startLine"].as_u64().unwrap_or(1) + line.max(1).min(lines) - 1)
                .saturating_add_signed(offset).max(1).min(total.max(1));
            anchor_line = Some(target);
            start = target.saturating_sub(count / 2).max(1);
        }
        start = start.min(total.saturating_sub(count) + 1);
        let mut rows = Vec::new();
        let mut budget = MAX_PAGE_BYTES;
        for source in &sources {
            let base = source["startLine"].as_u64().unwrap_or(1);
            let lines = source["totalLines"].as_u64().unwrap_or(0);
            if lines == 0 || base + lines <= start || rows.len() >= count as usize || budget == 0 { continue; }
            let path = source["path"].as_str().unwrap_or("");
            if let Some(index) = self.indexes.get_mut(&key(Path::new(path))) {
                let first = start.saturating_sub(base) + 1;
                let wanted = (count - rows.len() as u64).min(lines - first + 1);
                rows.extend(index.rows(path, base, first, wanted, (MAX_PAGE_BYTES / count as usize).min(MAX_ROW_BYTES), &mut budget, cancel)?);
            }
        }
        let mut reply = json!({"t":"linesRead", "path":sources.first().and_then(|s| s["path"].as_str()).unwrap_or(""),
            "startLine":start, "count":rows.len(), "totalLines":total, "text":"",
            "log":{"viewId":payload["log"]["viewId"], "requestId":payload["log"]["requestId"], "sources":sources, "rows":rows, "done":true}});
        if let Some(line) = anchor_line { reply["log"]["anchorLine"] = json!(line); }
        Ok(reply)
    }

    fn follow_window(&mut self, payload: &Value, sources: Vec<Value>, total: u64, count: u64, cancel: &AtomicBool) -> Result<Value, String> {
        let after = payload["log"]["after"].as_array().ok_or("跟踪快照无效")?;
        if after.len() > MAX_FILES { return Err("跟踪快照超过来源上限".into()); }
        let mut plans = Vec::new();
        let mut reset_paths = Vec::new();
        let mut wanted = 0u64;
        for source in &sources {
            let path = source["path"].as_str().unwrap_or("");
            let Some(index) = self.indexes.get(&key(Path::new(path))) else { reset_paths.push(path.to_owned()); continue };
            let previous = after.iter().find(|item| item["path"].as_str()
                .is_some_and(|old| key(Path::new(old)) == key(Path::new(path))));
            if previous.is_some_and(|old| old["version"] == source["version"] && old["totalLines"] == source["totalLines"]) { continue; }
            let old_total = previous.and_then(|old| old["totalLines"].as_u64()).unwrap_or(0);
            if previous.is_none() || index.replaced || index.total < old_total { reset_paths.push(path.to_owned()); }
            if index.total == 0 { continue; }
            let first = if index.replaced || index.total < old_total {
                index.total.saturating_sub(count) + 1
            } else { old_total.max(1).min(index.total) };
            let lines = index.total - first + 1;
            wanted += lines;
            plans.push((path.to_owned(), source["startLine"].as_u64().unwrap_or(1), first, lines));
        }
        // 超过单窗只返回本轮最新部分，并显式标注；完整原文仍可分页/联合检索。
        let mut skip = wanted.saturating_sub(count);
        let mut rows = Vec::new();
        let mut budget = MAX_PAGE_BYTES;
        for (path, base, first, lines) in plans {
            let drop = lines.min(skip);
            skip -= drop;
            if drop == lines || budget == 0 { continue; }
            if let Some(index) = self.indexes.get_mut(&key(Path::new(&path))) {
                rows.extend(index.rows(&path, base, first + drop, lines - drop, (MAX_PAGE_BYTES / count as usize).min(MAX_ROW_BYTES), &mut budget, cancel)?);
            }
        }
        let start = rows.first().and_then(|row| row["globalLine"].as_u64()).unwrap_or(1);
        Ok(json!({"t":"linesRead", "path":sources.first().and_then(|s| s["path"].as_str()).unwrap_or(""),
            "startLine":start, "count":rows.len(), "totalLines":total, "text":"",
            "log":{"viewId":payload["log"]["viewId"], "requestId":payload["log"]["requestId"], "sources":sources,
                "rows":rows, "resetPaths":reset_paths, "done":true, "truncated":wanted > count || budget == 0}}))
    }

    pub fn search(&mut self, payload: &Value, open: &impl Fn(&Path) -> OpenResult, cancel: &AtomicBool,
        emit: &mut impl FnMut(Value)) -> Result<Value, String> {
        let pattern = SearchPattern::new(payload["pattern"].as_str().unwrap_or(""), payload["caseSensitive"] == true,
            payload["wholeWord"] == true, payload["log"]["regularExpression"] == true)?;
        let sources = self.ordered_sources(payload, open, cancel)?;
        let mut rows = Vec::new();
        let mut hits = 0usize;
        let mut scanned = 0u64;
        let mut truncated = sources.iter().any(|s| s.get("error").is_some());
        let skipped = sources.iter().filter(|s| s.get("error").is_some()).count();
        let mut last_emit = Instant::now();
        let mut bytes = 0usize;
        for source in &sources {
            check_cancel(cancel)?;
            let path = source["path"].as_str().unwrap_or("");
            let Some(index) = self.indexes.get_mut(&key(Path::new(path))) else { continue };
            index.file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
            let mut reader = BufReader::with_capacity(SNIFF_BYTES, index.file.try_clone().map_err(|e| e.to_string())?.take(index.len));
            let base = source["startLine"].as_u64().unwrap_or(1);
            let mut line = 0u64;
            while let Some((raw, _, _, clipped)) = record(&mut reader, MAX_SEARCH_LINE_BYTES, cancel)? {
                line += 1;
                scanned += 1;
                truncated |= clipped;
                let text = index.text(raw, line);
                if pattern.is_match(&text) {
                    if hits >= MAX_HITS { truncated = true; break; }
                    let preview = text.chars().take(500).collect::<String>();
                    let preview_clipped = preview.len() < text.len();
                    bytes += preview.len();
                    rows.push(json!({"path":path, "line":line, "globalLine":base + line - 1,
                        "text":preview, "truncated":clipped || preview_clipped}));
                    hits += 1;
                }
                if rows.len() >= 500 || bytes >= MAX_PAGE_BYTES || last_emit.elapsed().as_millis() >= 200 {
                    emit(search_reply(payload, &sources, std::mem::take(&mut rows), false, truncated, scanned, skipped));
                    bytes = 0;
                    last_emit = Instant::now();
                }
            }
            if hits >= MAX_HITS { truncated = true; break; }
        }
        Ok(search_reply(payload, &sources, rows, true, truncated, scanned, skipped))
    }
}

fn search_reply(payload: &Value, sources: &[Value], rows: Vec<Value>, done: bool, truncated: bool, scanned: u64, skipped: usize) -> Value {
    json!({"t":"searchInFilesResult", "previewId":payload["log"]["requestId"], "results":[],
        "truncated":truncated, "scanned":scanned, "skipped":skipped,
        "log":{"viewId":payload["log"]["viewId"], "requestId":payload["log"]["requestId"], "sources":sources, "rows":rows, "done":done}})
}

pub fn error_reply(payload: &Value, search: bool, error: &str) -> String {
    let log = json!({"viewId":payload["log"]["viewId"], "requestId":payload["log"]["requestId"],
        "sources":[], "rows":[], "done":true, "error":error});
    if search { json!({"t":"searchInFilesResult", "previewId":payload["log"]["requestId"],
        "results":[], "truncated":true, "scanned":0, "skipped":0, "log":log}).to_string() }
    else { json!({"t":"linesRead", "path":"", "startLine":1, "count":0, "totalLines":0, "text":"", "log":log}).to_string() }
}

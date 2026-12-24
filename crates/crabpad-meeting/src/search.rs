use crate::find_sessions;
use serde_json::{json, Value};
use std::path::Path;

/// 检索命中条目（与前端 `MeetingSearchItem` 逐键对齐）
pub struct SearchItem {
    pub meeting_id: String,
    pub project: String,
    pub title: String,
    pub kind: String,
    pub snippet: String,
    pub created_at: i64,
    pub t0: Option<i64>,
    pub t1: Option<i64>,
    pub dir: String,
}

impl SearchItem {
    pub fn to_json(&self) -> Value {
        json!({
            "meetingId": self.meeting_id, "project": self.project, "title": self.title,
            "kind": self.kind, "snippet": self.snippet, "createdAt": self.created_at,
            "t0": self.t0, "t1": self.t1, "dir": self.dir,
        })
    }
}

/// 摘录片段：截到 `MAX` 字符（字符级，防多字节截半）并压掉换行/多余空白
fn snippet_of(line: &str) -> String {
    const MAX: usize = 160;
    let flat: String = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= MAX {
        return flat;
    }
    flat.chars().take(MAX).collect::<String>() + "…"
}

/// `[MM:SS]` / `[H:MM:SS]` 时间标记 → 秒（笔记要点时间窗用；无标记 → None）
fn parse_mmss_marker(line: &str) -> Option<i64> {
    let start = line.find('[')?;
    let end = line[start..].find(']')? + start;
    let body = &line[start + 1..end];
    let mut parts = body.split(':');
    let (h, m, s) = match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(a), Some(b), None, None) => (0i64, a, b),
        (Some(a), Some(b), Some(c), None) => (a.parse().ok()?, b, c),
        _ => return None,
    };
    let (m, s) = (m.parse::<i64>().ok()?, s.parse::<i64>().ok()?);
    if !(0..60).contains(&m) || !(0..60).contains(&s) {
        return None;
    }
    Some(h * 3600 + m * 60 + s)
}

/// 会议检索（词法面）：新架构零 SQLite，故以**纯 Rust 目录扫描 + 逐文件词法匹配**
/// 等价老架构 FTS 索引的可见语义——命中来源 `kind` 与老 FTS 文档 kind 同名
/// （`meeting` 元数据 / `notes` 笔记 / `minutes` 纪要 / `transcript` 转写段），
/// 笔记时间窗取同行或最近前置 `[MM:SS]` 标记，转写段直接取 `t0/t1`。
/// 结果按会话最新优先（`find_sessions` 序），单会话内 元数据→笔记→纪要→转写 排序。
pub fn search_sessions(
    root: &Path,
    query: &str,
    project: Option<&str>,
    limit: usize,
) -> Vec<SearchItem> {
    let needle = query.trim().to_lowercase();
    let mut out: Vec<SearchItem> = Vec::new();
    if needle.is_empty() {
        return out;
    }
    for (dir, s) in find_sessions(root, false) {
        if out.len() >= limit {
            break;
        }
        if let Some(p) = project {
            if !p.is_empty() && s.project != p {
                continue;
            }
        }
        let dir_str = dir.to_string_lossy().into_owned();
        let mut push = |kind: &str, snippet: String, t0: Option<i64>, t1: Option<i64>| {
            out.push(SearchItem {
                meeting_id: s.id.clone(),
                project: s.project.clone(),
                title: s.title.clone(),
                kind: kind.to_string(),
                snippet,
                created_at: s.created_at,
                t0,
                t1,
                dir: dir_str.clone(),
            });
        };
        // ① 元数据（标题/项目）：本地回退扫描的主要命中类，时间窗为 null
        if s.title.to_lowercase().contains(&needle)
            || s.project.to_lowercase().contains(&needle)
        {
            push("meeting", snippet_of(&format!("{} · {}", s.project, s.title)), None, None);
        }
        // ② 笔记 / 纪要：按行匹配，片段取命中行；笔记记录最近一次时间标记作为窗起
        for (file, kind) in [("notes.md", "notes"), ("minutes.md", "minutes")] {
            let Ok(text) = std::fs::read_to_string(dir.join(file)) else {
                continue;
            };
            let mut last_marker: Option<i64> = None;
            for line in text.lines() {
                if let Some(secs) = parse_mmss_marker(line) {
                    last_marker = Some(secs);
                }
                if !line.to_lowercase().contains(&needle) {
                    continue;
                }
                let t0 = parse_mmss_marker(line).or(last_marker);
                push(kind, snippet_of(line), t0, t0);
            }
        }
        // ③ 转写段：整段匹配，时间窗取该段 t0/t1
        for p in &s.transcripts {
            if p.text.to_lowercase().contains(&needle) {
                push("transcript", snippet_of(&p.text), Some(p.t0), Some(p.t1));
            }
        }
    }
    out.truncate(limit);
    out
}

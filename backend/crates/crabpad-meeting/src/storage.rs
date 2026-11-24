use crate::{MeetingSession, DEFAULT_PROJECT};
use serde_json::Value;
use std::path::{Path, PathBuf};

/* ---------- 存储树 ---------- */

/// 目录名消毒：Windows 非法字符与控制符替下划线、去首尾空白、截断 64 字符
/// （字符级，防多字节截半）；空/纯非法 → 默认项目名；另挡 `.`/`..`
pub fn sanitize_component(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if (c as u32) < 0x20 => '_',
            c => c,
        })
        .collect();
    let mut out: String = cleaned.trim().chars().take(64).collect();
    out = out.trim_end_matches(['.', ' ']).to_string();
    if out.is_empty() || out == "." || out == ".." {
        return DEFAULT_PROJECT.to_string();
    }
    out
}

/// 会话目录构建：`<存储根>\<项目|"默认会议">\<yyyymmdd>\<yyyymmdd-HHMMSS>\`
/// id 为空 = 返回场次父目录本身。**不得用 `join("")`** 拼——空段会产生尾随
/// 分隔符，`parent()` 把日期层当文件名剥掉（老架构 P0 回归教训）
pub fn session_dir(root: &Path, project: &str, date: &str, id: &str) -> PathBuf {
    let proj = sanitize_component(project);
    let dir = root.join(proj).join(date);
    if id.is_empty() {
        dir
    } else {
        dir.join(id)
    }
}

/// 独占分配会话目录：`create_dir` 是权威的免竞态分配；冲突按稳定数字后缀推进
pub fn allocate_session_dir(
    root: &Path,
    project: &str,
    date: &str,
    id: &str,
) -> Result<(PathBuf, String), String> {
    let parent = session_dir(root, project, date, "");
    std::fs::create_dir_all(&parent).map_err(|e| format!("创建会议日期目录失败: {e}"))?;
    for n in 1..1000u32 {
        let candidate_id = if n == 1 { id.to_string() } else { format!("{id}-{n}") };
        let candidate = parent.join(&candidate_id);
        match std::fs::create_dir(&candidate) {
            Ok(()) => return Ok((candidate, candidate_id)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("创建会话目录失败: {e}")),
        }
    }
    Err("无法分配唯一会议目录".into())
}

/// 目录名重命名目标（主题 → 文件夹名）：空标题/同名 → None（幂等）；
/// 同层冲突追加 -2/-3… 直到空闲（exists 回调注入便于测试）
pub fn rename_target(
    current_name: &str,
    title: &str,
    exists: &dyn Fn(&str) -> bool,
) -> Option<String> {
    if title.trim().is_empty() {
        return None;
    }
    let clean = sanitize_component(title);
    if clean == current_name {
        return None;
    }
    if !exists(&clean) {
        return Some(clean);
    }
    for n in 2..1000 {
        let cand = format!("{clean}-{n}");
        if !exists(&cand) {
            return Some(cand);
        }
    }
    None
}

/// 目录且非符号链接/reparse point（Windows 目录 reparse 逐项遍历有环回风险）
pub(crate) fn dir_without_reparse(entry: &std::fs::DirEntry) -> bool {
    entry
        .file_type()
        .map(|t| t.is_dir() && !t.is_symlink())
        .unwrap_or(false)
}

/* ---------- 落盘 / 恢复 ---------- */

/// 原子写：同目录临时文件 + rename（防写一半崩溃留下半截 JSON/notes）
pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).map_err(|e| format!("写临时文件失败: {e}"))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("替换目标失败: {e}"))?;
    Ok(())
}

/// 会话落盘（meeting.json，每次状态变更/段落完成即写）
pub fn save_session_atomic(dir: &Path, s: &MeetingSession) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("创建会话目录失败: {e}"))?;
    atomic_write(&dir.join("meeting.json"), s.to_json().to_string().as_bytes())
}

/// 会话恢复（崩溃恢复源；缺失/解析失败一律 Err，调用方按无会话处理）
pub fn load_session(dir: &Path) -> Result<MeetingSession, String> {
    let raw = std::fs::read_to_string(dir.join("meeting.json"))
        .map_err(|e| format!("读取 meeting.json 失败: {e}"))?;
    let v: Value = serde_json::from_str(&raw).map_err(|e| format!("meeting.json 解析失败: {e}"))?;
    MeetingSession::from_json(&v).ok_or_else(|| "meeting.json 字段缺失".to_string())
}

/// 手工记录落盘（notes.md，自包含可独立打开）
pub fn save_notes(dir: &Path, text: &str) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("创建会话目录失败: {e}"))?;
    atomic_write(&dir.join("notes.md"), text.as_bytes())
}

pub fn load_notes(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("notes.md")).unwrap_or_default()
}

pub fn load_minutes(dir: &Path) -> Option<String> {
    std::fs::read_to_string(dir.join("minutes.md")).ok()
}

/// 纪要落盘（minutes.md；与 notes.md 同为自包含可独立打开的文件）
pub fn save_minutes(dir: &Path, text: &str) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("创建会话目录失败: {e}"))?;
    atomic_write(&dir.join("minutes.md"), text.as_bytes())
}

/* ---------- 切片账目 / 查询 ---------- */

/// 音频切片文件名：chunk-001.wav（三位零填充，>999 自然进位不截断）
pub fn chunk_name(index: u32) -> String {
    format!("chunk-{index:03}.wav")
}

/// 切片文件名 → 序号（严格匹配自身产出的命名）
pub fn parse_chunk_seq(name: &str) -> Option<u32> {
    let rest = name.strip_prefix("chunk-")?.strip_suffix(".wav")?;
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    rest.parse::<u32>().ok()
}

/// 会话目录切片枚举（按序号升序）。本构建不产切片 → 恒空（如实）
pub fn recordings(dir: &Path) -> Vec<String> {
    let mut found: Vec<(u32, String)> = std::fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            parse_chunk_seq(&name).map(|seq| (seq, name))
        })
        .collect();
    found.sort_unstable_by_key(|(seq, _)| *seq);
    found.into_iter().map(|(_, name)| name).collect()
}

/// 权威文件按 id 查找（无老架构多根与 16 条上限——新架构单根）
pub fn find_session_by_id(root: &Path, id: &str) -> Option<(PathBuf, MeetingSession)> {
    let projects = std::fs::read_dir(root).ok()?;
    for project in projects.flatten().filter(dir_without_reparse) {
        let Ok(dates) = std::fs::read_dir(project.path()) else {
            continue;
        };
        for date in dates.flatten().filter(dir_without_reparse) {
            let Ok(sessions) = std::fs::read_dir(date.path()) else {
                continue;
            };
            for dir in sessions.flatten().filter(dir_without_reparse) {
                let Ok(session) = load_session(&dir.path()) else {
                    continue;
                };
                if session.id == id {
                    return Some((dir.path(), session));
                }
            }
        }
    }
    None
}

/// 会话扫描（历史列表）：最新优先；only_active=false 时含全部阶段
pub fn find_sessions(root: &Path, only_active: bool) -> Vec<(PathBuf, MeetingSession)> {
    let mut out: Vec<(PathBuf, MeetingSession)> = Vec::new();
    let Ok(projects) = std::fs::read_dir(root) else {
        return out;
    };
    let mut projects: Vec<_> = projects
        .flatten()
        .filter(dir_without_reparse)
        .map(|e| e.path())
        .collect();
    projects.sort_unstable();
    for project in projects {
        let Ok(dates) = std::fs::read_dir(&project) else {
            continue;
        };
        let mut dates: Vec<_> = dates
            .flatten()
            .filter(dir_without_reparse)
            .map(|e| e.path())
            .collect();
        dates.sort_unstable();
        for date in dates.into_iter().rev() {
            let Ok(sessions) = std::fs::read_dir(&date) else {
                continue;
            };
            let mut sessions: Vec<_> = sessions
                .flatten()
                .filter(dir_without_reparse)
                .map(|e| e.path())
                .collect();
            sessions.sort_unstable();
            for session in sessions.into_iter().rev() {
                let Ok(s) = load_session(&session) else {
                    continue;
                };
                if !only_active || s.phase.is_active() {
                    out.push((session, s));
                }
            }
        }
    }
    out.sort_by(|a, b| b.1.id.cmp(&a.1.id));
    out
}

/// 草稿启动前置（仅草稿可启动；id 不匹配即拒）
pub fn prepare_start_draft(
    current: Option<&MeetingSession>,
    meeting_id: &str,
    now_unix: i64,
) -> Result<MeetingSession, String> {
    let current = current.ok_or_else(|| "无打开的会议".to_string())?;
    if current.id != meeting_id {
        return Err("会议标识不匹配".to_string());
    }
    let mut updated = current.clone();
    if !updated.start_draft(now_unix) {
        return Err("仅草稿会议可启动".to_string());
    }
    Ok(updated)
}

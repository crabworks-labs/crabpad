use crate::{find_sessions, load_session, session_dir, storage_path_key};
use crate::storage::dir_without_reparse;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/* ---------- A.24：会议存储根迁移（旧路径全部会议 → 新路径） ---------- */

/// 迁移报告（用户语义：旧路径下的**全部会议**搬到新路径）
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MigrationReport {
    /// 真正整体搬入新根的会议数
    pub sessions_moved: usize,
    /// 新根已有同一 meetingId 且内容一致 → 视为已迁移（源侧清理）
    pub sessions_skipped: usize,
    /// 失败原因（非空 = 有会议没迁过去，源侧保持原样、可重试）
    pub errors: Vec<String>,
    /// 该源是否确有会议需要处理（老 `MigrationSourceResult::copied` 同义：
    /// 源不存在/空源 = false，源里确有会议 = true，不论是否真的发生了复制）
    pub copied: bool,
    /// 该源是否被完整处理（无失败）——老 `verified` 同义
    pub verified: bool,
    /// 该源的会议是否已从源侧清理干净（老 `deleted` 同义；与会话无关的
    /// 根级杂项按设计保留，不影响该位）
    pub deleted: bool,
}

impl MigrationReport {
    fn err(&mut self, msg: String) {
        if !self.errors.iter().any(|e| e == &msg) {
            self.errors.push(msg);
        }
    }

    /// 收口三个布尔位（老 `migrate_one_root` 的 `(copied, deleted)` + `verified`
    /// 语义；**类型必须是 boolean**，前端 `meetingStorageMigrateResult` 校验器硬要求）
    ///
    /// - `copied` = 该源确有会议需要处理（源不存在/空源 = false，老语义）
    /// - `verified` = 该源无失败
    /// - `deleted` = 该源的会议已全部清干净（不看与会话无关的根级杂项）
    fn finish(mut self, sessions_left: usize) -> Self {
        if self.errors.is_empty() {
            self.copied = self.sessions_moved + self.sessions_skipped > 0;
            self.verified = true;
            self.deleted = sessions_left == 0;
        } else {
            self.copied = self.sessions_moved > 0;
            self.verified = false;
            self.deleted = false;
        }
        self
    }

    /// 有失败 = 调用方应让 migrate 可重试（老 `retryable` 语义）
    pub fn retryable(&self) -> bool {
        !self.errors.is_empty()
    }

    /// 老线形 `sources: [{source, copied, verified, deleted, error}]`（每源一条真值）
    pub fn to_sources_json(&self, sources: &[(String, MigrationReport)]) -> Value {
        let _ = self;
        Value::Array(
            sources
                .iter()
                .map(|(src, rep)| {
                    let ok = rep.errors.is_empty();
                    json!({
                        "source": src,
                        // 三个位均为 boolean：前端 `meetingStorageMigrateResult` 校验器
                        // 对 `typeof x !== 'boolean'` 直接**弃整包**（UI 会永远停在
                        // 「迁移中」、历史不刷新）——曾因这里出数字而整条命令不可见。
                        "copied": rep.copied,
                        "verified": rep.verified,
                        "deleted": rep.deleted,
                        "error": if ok { Value::Null } else { json!(rep.errors.join("；")) },
                    })
                })
                .collect(),
        )
    }
}

/// 一次「源根」的处理结果（供回包如实给出每源状态）
pub struct MigrationSourceOutcome {
    pub source: String,
    pub report: MigrationReport,
}

/// 相对路径逐段校验：空段 / `.` / `..` / 绝对路径 / 盘符一律拒绝（防越界写出）
fn safe_rel_path(rel: &Path) -> Result<(), String> {
    if rel.as_os_str().is_empty() || rel.is_absolute() {
        return Err("非法相对路径".into());
    }
    for c in rel.components() {
        match c {
            std::path::Component::Normal(_) => {}
            _ => return Err(format!("非法路径段: {rel:?}")),
        }
    }
    Ok(())
}

/// 递归收集目录下全部文件（相对路径，正序；不跟随符号链接/reparse）
fn collect_rel_files(root: &Path) -> Result<Vec<PathBuf>, String> {
    fn walk(base: &Path, cur: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
        let rd = std::fs::read_dir(cur).map_err(|e| format!("读取目录失败 {cur:?}: {e}"))?;
        for entry in rd {
            let entry = entry.map_err(|e| format!("读取目录项失败: {e}"))?;
            let ft = entry
                .file_type()
                .map_err(|e| format!("读取文件类型失败: {e}"))?;
            if ft.is_symlink() {
                return Err(format!(
                    "拒绝迁移符号链接/重解析点: {}",
                    entry.path().to_string_lossy()
                ));
            }
            let path = entry.path();
            if ft.is_dir() {
                walk(base, &path, out)?;
            } else if ft.is_file() {
                let rel = path
                    .strip_prefix(base)
                    .map_err(|_| "内部错误：相对路径解析失败".to_string())?
                    .to_path_buf();
                safe_rel_path(&rel)?;
                out.push(rel);
            } else {
                return Err(format!(
                    "拒绝迁移非常规文件（设备/管道等）: {}",
                    path.to_string_lossy()
                ));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(root, root, &mut out)?;
    out.sort();
    Ok(out)
}

/// 逐文件比对（相对路径集合 + 长度 + 逐字节内容）。真做内容比对：
/// 只比长度会让「同长不同内容」被误判为已迁移而删源
fn same_tree(a: &Path, b: &Path) -> Result<bool, String> {
    let fa = collect_rel_files(a)?;
    let fb = collect_rel_files(b)?;
    if fa != fb {
        return Ok(false);
    }
    for rel in fa {
        let ba = std::fs::read(a.join(&rel)).map_err(|e| format!("读取失败 {rel:?}: {e}"))?;
        let bb = std::fs::read(b.join(&rel)).map_err(|e| format!("读取失败 {rel:?}: {e}"))?;
        if ba != bb {
            return Ok(false);
        }
    }
    Ok(true)
}

/// 测试用接缝：强制走跨卷「复制 → 校验」分支，并可注入中途复制失败。
/// 生产构建里该模块不存在（`#[cfg(test)]`），行为与直接 `rename` 完全一致。
/// 用 thread_local 而非全局静态：迁移在调用线程同步执行，各测试线程互不干扰。
#[cfg(test)]
pub(crate) mod seam {
    use std::cell::Cell;

    thread_local! {
        static FORCE_COPY: Cell<bool> = const { Cell::new(false) };
        /// 允许成功复制多少个文件后失败（`usize::MAX` = 不注入）
        static FAIL_AFTER: Cell<usize> = const { Cell::new(usize::MAX) };
    }

    pub fn forced() -> bool {
        FORCE_COPY.with(|c| c.get())
    }

    pub fn should_fail(done: usize) -> bool {
        FAIL_AFTER.with(|c| done >= c.get())
    }

    pub fn arm(fail_after: usize) {
        FORCE_COPY.with(|c| c.set(true));
        FAIL_AFTER.with(|c| c.set(fail_after));
    }

    pub fn reset() {
        FORCE_COPY.with(|c| c.set(false));
        FAIL_AFTER.with(|c| c.set(usize::MAX));
    }
}

/// 一对一会话搬迁的落账（失败时按逆序回滚已搬项）
struct MigrateTxn {
    /// (搬运后的目标路径, 源路径)
    moved: Vec<(PathBuf, PathBuf)>,
    /// (created_dir, created_by_txn)
    created: Vec<(PathBuf, bool)>,
}

impl MigrateTxn {
    fn new() -> Self {
        Self { moved: Vec::new(), created: Vec::new() }
    }

    /// 目标父目录缺失时创建并记账（回滚时按反序删除空目录）
    fn ensure_parent(&mut self, parent: &Path) -> Result<(), String> {
        if parent.is_dir() {
            return Ok(());
        }
        if let Some(gp) = parent.parent() {
            self.ensure_parent(gp)?;
        }
        std::fs::create_dir(parent)
            .map_err(|e| format!("创建目标目录失败 {parent:?}: {e}"))?;
        self.created.push((parent.to_path_buf(), true));
        Ok(())
    }

    /// 目标父目录的每一级（用于成功后清理空日期/项目目录）
    fn prune_empty_parents(&self, upto: &Path) {
        let mut cur = upto.parent();
        while let Some(p) = cur {
            if p.as_os_str().is_empty() {
                break;
            }
            if std::fs::remove_dir(p).is_err() {
                break
            }
            cur = p.parent();
        }
    }

    fn commit(&mut self, from: &Path, to: &Path) -> Result<(), String> {
        if let Some(parent) = to.parent() {
            self.ensure_parent(parent)?;
        }
        // Windows 同卷 rename 是原子的；跨卷走「复制 → 校验 → 删源」
        #[cfg(test)]
        let rename_out = if seam::forced() {
            Err(std::io::Error::other("seam: 强制跨卷分支"))
        } else {
            std::fs::rename(from, to)
        };
        #[cfg(not(test))]
        let rename_out = std::fs::rename(from, to);
        let renamed = match rename_out {
            Ok(()) => true,
            Err(rename_err) => {
                // 复制分支：目标目录可能本次新建，必须在**动第一个文件之前**整体记账，
                // 否则中途失败会留下半截会议目录（下一轮校验会把它判成内容冲突而永久卡死）
                self.created.push((to.to_path_buf(), true));
                if let Err(e) = self.copy_tree(from, to) {
                    // 本次复制已成的残片必须就地清掉，源侧一个文件都不少
                    let _ = std::fs::remove_dir_all(to);
                    return Err(format!("{e}（同卷改名也失败: {rename_err}）"));
                }
                false
            }
        };
        if !renamed && !same_tree(from, to)? {
            let _ = std::fs::remove_dir_all(to);
            return Err("跨卷复制后内容校验失败".into());
        }
        self.moved.push((to.to_path_buf(), from.to_path_buf()));
        Ok(())
    }

    /// 跨卷复制整棵会话目录（逐文件 copy，保留相对结构）
    fn copy_tree(&mut self, from: &Path, to: &Path) -> Result<(), String> {
        let files = collect_rel_files(from)?;
        if let Some(p) = to.parent() {
            self.ensure_parent(p)?;
        }
        // `_done` 只在测试接缝里用（生产构建不注入失败），下划线前缀避免 unused 告警
        for (_done, rel) in files.iter().enumerate() {
            #[cfg(test)]
            if seam::forced() && seam::should_fail(_done) {
                return Err(format!("注入的复制失败（第 {} 个文件）: {rel:?}", _done + 1));
            }
            let dst = to.join(rel);
            if let Some(p) = dst.parent() {
                self.ensure_parent(p)?;
            }
            std::fs::copy(from.join(rel), &dst)
                .map_err(|e| format!("复制失败 {rel:?}: {e}"))?;
        }
        Ok(())
    }

    fn rollback(&mut self) {
        for (to, from) in self.moved.drain(..).rev() {
            if let Some(p) = from.parent() {
                let _ = std::fs::create_dir_all(p);
            }
            if std::fs::rename(&to, &from).is_err() {
                // 跨卷回退：复制回源后删目标副本
                if let Ok(files) = collect_rel_files(&to) {
                    for rel in files {
                        if let Some(p) = from.join(&rel).parent() {
                            let _ = std::fs::create_dir_all(p);
                        }
                        let _ = std::fs::copy(to.join(&rel), from.join(&rel));
                    }
                }
                let _ = std::fs::remove_dir_all(&to);
            }
        }
        for (dir, _) in self.created.drain(..).rev() {
            let _ = std::fs::remove_dir(&dir);
        }
    }
}

/// 一个源根下的会话清单（严格三级树；非会话项不参与迁移）
struct FoundSession {
    dir: PathBuf,
    project: String,
    date: String,
    id: String,
}

/// 扫描源根的会话：严格 `<项目>/<yyyymmdd>/<id>/meeting.json`。
/// 任一候选目录缺 meeting.json 即报错（**源整体保持原样**，不搬半截）
fn scan_source_sessions(source: &Path) -> Result<Vec<FoundSession>, String> {
    let mut out = Vec::new();
    let projects = std::fs::read_dir(source)
        .map_err(|e| format!("读取源根失败 {source:?}: {e}"))?;
    for project in projects.flatten().filter(dir_without_reparse) {
        let project_name = project.file_name().to_string_lossy().into_owned();
        let Ok(dates) = std::fs::read_dir(project.path()) else {
            continue;
        };
        for date in dates.flatten().filter(dir_without_reparse) {
            let date_name = date.file_name().to_string_lossy().into_owned();
            let Ok(sessions) = std::fs::read_dir(date.path()) else {
                continue;
            };
            for session in sessions.flatten().filter(dir_without_reparse) {
                let dir = session.path();
                let id = session.file_name().to_string_lossy().into_owned();
                if id.is_empty() {
                    return Err(format!("会话目录名为空: {}", dir.to_string_lossy()));
                }
                if !dir.join("meeting.json").is_file() {
                    return Err(format!(
                        "会议目录缺少 meeting.json（未做任何搬迁）: {}",
                        dir.to_string_lossy()
                    ));
                }
                // 与 find_sessions 同口径：解析失败即视为非会话，不误搬
                if load_session(&dir).is_err() {
                    continue;
                }
                out.push(FoundSession {
                    dir,
                    project: project_name.clone(),
                    date: date_name.clone(),
                    id,
                });
            }
        }
    }
    out.sort_by(|a, b| a.dir.cmp(&b.dir));
    Ok(out)
}

/// 单个源根 → 目标根：先全部校验，再逐会话原子搬入；失败整体回滚
pub fn migrate_one_source(source: &Path, target: &Path) -> MigrationReport {
    let rep = migrate_one_source_raw(source, target);
    // `deleted` = 源侧已无残留会议（与会话无关的根级杂项按设计保留，不计入）
    let left = if source.exists() {
        find_sessions(source, false).len()
    } else {
        0
    };
    rep.finish(left)
}

fn migrate_one_source_raw(source: &Path, target: &Path) -> MigrationReport {
    let mut rep = MigrationReport::default();
    if !source.exists() {
        return rep; // 源不存在 = 无事可做（首次设置存储路径的常见情形）
    }
    let ks = storage_path_key(source);
    let kt = storage_path_key(target);
    if ks == kt {
        rep.err(format!("源目录与目标目录相同，拒绝迁移: {}", source.to_string_lossy()));
        return rep;
    }
    if kt.starts_with(&ks) || ks.starts_with(&kt) {
        rep.err(format!(
            "源目录与目标目录存在嵌套关系，拒绝迁移: {} -> {}",
            source.to_string_lossy(),
            target.to_string_lossy()
        ));
        return rep;
    }
    let sessions = match scan_source_sessions(source) {
        Ok(v) => v,
        Err(e) => {
            rep.err(e);
            return rep;
        }
    };
    if sessions.is_empty() {
        return rep;
    }

    // ① 校验阶段：全部会话先判冲突，无冲突才动文件
    let mut plan: Vec<(FoundSession, PathBuf, bool)> = Vec::new();
    for s in sessions {
        let dst = session_dir(target, &s.project, &s.date, &s.id);
        match std::fs::symlink_metadata(&dst) {
            Ok(_) => {
                if !dst.is_dir() {
                    rep.err(format!("目标路径已存在且不是目录，拒绝覆盖: {}", dst.to_string_lossy()));
                    return rep;
                }
                match same_tree(&s.dir, &dst) {
                    Ok(true) => plan.push((s, dst, true)),
                    Ok(false) => {
                        rep.err(format!(
                            "meetingId 内容冲突，拒绝覆盖目标已有会议: {}",
                            s.id
                        ));
                        return rep;
                    }
                    Err(e) => {
                        rep.err(e);
                        return rep;
                    }
                }
            }
            Err(_) => plan.push((s, dst, false)),
        }
    }

    // ② 提交阶段：逐会话原子搬入，任一步失败整体回滚
    let mut txn = MigrateTxn::new();
    let mut moved = 0usize;
    let mut skipped = 0usize;
    for (s, dst, exists) in &plan {
        if *exists {
            skipped += 1;
            continue;
        }
        match txn.commit(&s.dir, dst) {
            Ok(()) => moved += 1,
            Err(e) => {
                txn.rollback();
                let mut r = MigrationReport::default();
                r.err(format!("迁移会议 {} 失败（已回滚）: {e}", s.id));
                return r;
            }
        }
    }
    rep.sessions_moved = moved;
    rep.sessions_skipped = skipped;

    // ③ 源侧清理：会话已确认到达目标（内容一致）才删源；否则留源报错
    let mut removed_any = false;
    for (s, dst, _) in &plan {
        if !s.dir.exists() {
            continue;
        }
        match same_tree(&s.dir, dst) {
            Ok(true) => match std::fs::remove_dir_all(&s.dir) {
                Ok(()) => removed_any = true,
                Err(e) => rep.err(format!(
                    "源会议已复制但删除源目录失败（可重试）: {}: {e}",
                    s.dir.to_string_lossy()
                )),
            },
            _ => rep.err(format!(
                "源会议与目标内容不一致，保留源以便重试: {}",
                s.dir.to_string_lossy()
            )),
        }
    }
    // 空的项目/日期/源目录一并收掉（只删空目录，绝不删非空目录）
    for (s, _, _) in &plan {
        txn.prune_empty_parents(&s.dir);
    }
    if removed_any && rep.errors.is_empty() {
        txn.prune_empty_parents(source);
    } else if rep.errors.is_empty() {
        let _ = std::fs::remove_dir(source);
    }
    rep
}

/// 迁移入口（多源根去重；老 `migrate_meeting_roots` 同名移植）。
/// 返回每源真实结果，调用方按 `sessions_moved/skipped/errors` 出回包与写历史根。
pub fn migrate_meeting_sources(sources: &[PathBuf], target: &Path) -> Vec<MigrationSourceOutcome> {
    let mut seen: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for s in sources {
        let key = storage_path_key(s);
        if key.is_empty() || seen.contains(&key) {
            continue;
        }
        seen.push(key);
        let report = migrate_one_source(s, target);
        out.push(MigrationSourceOutcome {
            source: s.to_string_lossy().into_owned(),
            report,
        });
    }
    out
}

/// 汇总（回包 ok/retryable 与总数）
pub fn summarize_migration(outcomes: &[MigrationSourceOutcome]) -> MigrationReport {
    let mut total = MigrationReport::default();
    // verified/deleted 是「全部源都满足」的合取，初值必须为 true（空集合 = 真）
    total.verified = true;
    total.deleted = true;
    for o in outcomes {
        total.sessions_moved += o.report.sessions_moved;
        total.sessions_skipped += o.report.sessions_skipped;
        total.copied |= o.report.copied;
        total.verified &= o.report.verified;
        total.deleted &= o.report.deleted;
        for e in &o.report.errors {
            total.err(e.clone());
        }
    }
    total
}

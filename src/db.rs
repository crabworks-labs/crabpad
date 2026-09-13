//! Rebuildable SQLite index for meeting history.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rusqlite::{Connection, OptionalExtension, params};

fn scan_all_sessions(
    root: &Path,
) -> Result<(Vec<(PathBuf, crate::meeting::MeetingSession)>, usize), String> {
    let mut out = Vec::new();
    let mut skipped = 0usize;
    let projects = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok((out, skipped)),
        Err(error) => return Err(format!("读取会议存储根失败 ({}): {error}", root.display())),
    };
    for project in projects {
        let project =
            project.map_err(|e| format!("读取项目目录项失败 ({}): {e}", root.display()))?;
        if !is_real_dir(&project)? {
            continue;
        }
        let project_path = project.path();
        let dates = std::fs::read_dir(&project_path)
            .map_err(|e| format!("读取项目目录失败 ({}): {e}", project_path.display()))?;
        for date in dates {
            let date =
                date.map_err(|e| format!("读取日期目录项失败 ({}): {e}", project_path.display()))?;
            if !is_real_dir(&date)? {
                continue;
            }
            let date_path = date.path();
            let sessions = std::fs::read_dir(&date_path)
                .map_err(|e| format!("读取日期目录失败 ({}): {e}", date_path.display()))?;
            for session in sessions {
                let session = session
                    .map_err(|e| format!("读取会议目录项失败 ({}): {e}", date_path.display()))?;
                if !is_real_dir(&session)? {
                    continue;
                }
                let session_path = session.path();
                match crate::meeting::load_session(&session_path) {
                    Ok(value) => out.push((session_path, value)),
                    // 损坏 meeting.json（或缺失）不中断重建：跳过并计入报告
                    Err(_) => skipped += 1,
                }
            }
        }
    }
    out.sort_by(|a, b| b.1.id.cmp(&a.1.id));
    Ok((out, skipped))
}

fn is_real_dir(entry: &std::fs::DirEntry) -> Result<bool, String> {
    let kind = entry
        .file_type()
        .map_err(|e| format!("读取目录项类型失败 ({}): {e}", entry.path().display()))?;
    Ok(kind.is_dir() && !kind.is_symlink())
}

pub(crate) const SCHEMA_VERSION: i32 = 5;

/// FTS5 中文 tokenizer 策略（固定决策，勿回退 unicode61）：
/// **trigram**——原文整体进索引（snippet/highlight 偏移与原文字节对齐），
/// ≥3 字 CJK/西文查询按精确子串 MATCH；<3 字查询由宿主 LIKE 兜底（search_lexical）。
/// 应用预分词方案被否决的原因：预分词正文会使 FTS snippet 返回插空格的畸变文本。
const FTS_TABLE_SQL: &str = "CREATE VIRTUAL TABLE search_documents_fts USING fts5(kind, meeting_id, source_path, body, content='search_documents', content_rowid='id', tokenize='trigram')";
const FTS_TRIGGERS_SQL: &str = "CREATE TRIGGER search_documents_ai AFTER INSERT ON search_documents BEGIN INSERT INTO search_documents_fts(rowid, kind, meeting_id, source_path, body) VALUES (new.id, new.kind, new.meeting_id, new.source_path, new.body); END;
CREATE TRIGGER search_documents_ad AFTER DELETE ON search_documents BEGIN INSERT INTO search_documents_fts(search_documents_fts, rowid, kind, meeting_id, source_path, body) VALUES ('delete', old.id, old.kind, old.meeting_id, old.source_path, old.body); END;
CREATE TRIGGER search_documents_au AFTER UPDATE ON search_documents BEGIN INSERT INTO search_documents_fts(search_documents_fts, rowid, kind, meeting_id, source_path, body) VALUES ('delete', old.id, old.kind, old.meeting_id, old.source_path, old.body); INSERT INTO search_documents_fts(rowid, kind, meeting_id, source_path, body) VALUES (new.id, new.kind, new.meeting_id, new.source_path, new.body); END;";
/// 摘除 FTS 触发器与虚表（须先于 DELETE FROM search_documents，避免对损坏索引执行 delete 指令）
const FTS_DROP_SQL: &str = "DROP TRIGGER IF EXISTS search_documents_ai;
DROP TRIGGER IF EXISTS search_documents_ad;
DROP TRIGGER IF EXISTS search_documents_au;
DROP TABLE IF EXISTS search_documents_fts;";

/// 全文索引重建/导入报告：meetings = 入索引会话数，documents = 全文文档数
/// （元数据/notes/minutes/转写段），skipped = 扫描中损坏跳过的会话目录数。
#[derive(Debug, PartialEq, Eq, Clone)]
pub(crate) struct IndexStats {
    pub meetings: usize,
    pub documents: usize,
    pub skipped: usize,
}

/// lexical 检索过滤条件（project 精确匹配；created_from/to 为会话创建时刻 UNIX 秒区间）
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SearchFilters {
    pub project: Option<String>,
    pub created_from: Option<i64>,
    pub created_to: Option<i64>,
}

/// 检索命中条目（与前端 MeetingSearchItem 镜像；dir = 会话目录）
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SearchItem {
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

/// 语义检索未启用：宿主不伪造向量结果，显式报告能力缺失（前端既有降级路径承接）
#[derive(Debug, PartialEq, Eq)]
#[allow(dead_code)] // Task 7 契约接口：测试消费，前端接线属后续任务
pub(crate) struct CapabilityUnavailable(pub(crate) &'static str);

/// 参会人档案（会议域全局通讯录；与会内参会人 meeting_participants 区分）
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ParticipantProfile {
    pub name: String,
    pub organization: String,
    pub title: String,
    pub contact: String,
}

/// memory 条目（仅版本化 CRUD/状态，不生成 embedding）
#[derive(Clone, Debug, PartialEq)]
#[allow(dead_code)] // Task 7 契约接口：测试消费，前端接线属后续任务
pub(crate) struct MemoryItem {
    pub id: String,
    pub meeting_id: Option<String>,
    pub kind: String,
    pub content: String,
    pub created_unix: i64,
    pub revision: i64,
}

pub(crate) struct DbStore {
    connection: Mutex<Connection>,
}

impl DbStore {
    pub(crate) fn open(path: &Path) -> Result<DbStore, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("创建数据库目录失败: {e}"))?;
        }
        let existed = path.exists();
        let connection = Connection::open(path).map_err(|e| format!("打开数据库失败: {e}"))?;
        if let Err(error) = migrate(&connection) {
            drop(connection);
            // Never destroy a database that may contain user data.  The only
            // safe cleanup is a file this invocation created and that is still
            // demonstrably empty after SQLite has released it.
            if !existed
                && std::fs::metadata(path)
                    .map(|m| m.len() == 0)
                    .unwrap_or(false)
            {
                let _ = std::fs::remove_file(path);
            }
            return Err(error);
        }
        Ok(DbStore {
            connection: Mutex::new(connection),
        })
    }

    pub(crate) fn with_write<T>(
        &self,
        f: impl FnOnce(&Connection) -> Result<T, String>,
    ) -> Result<T, String> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| "数据库锁已损坏".to_string())?;
        connection
            .execute_batch("PRAGMA journal_mode=WAL; PRAGMA busy_timeout=5000;")
            .map_err(|e| format!("设置数据库参数失败: {e}"))?;
        let transaction = connection
            .unchecked_transaction()
            .map_err(|e| format!("开启数据库事务失败: {e}"))?;
        let result = f(&transaction)?;
        transaction
            .commit()
            .map_err(|e| format!("提交数据库事务失败: {e}"))?;
        Ok(result)
    }

    #[allow(dead_code)]
    pub(crate) fn rebuild_from_files(&self, root: &Path) -> Result<IndexStats, String> {
        self.rebuild_from_roots(&[root.to_path_buf()])
    }

    pub(crate) fn rebuild_from_roots(&self, roots: &[PathBuf]) -> Result<IndexStats, String> {
        let mut ordered = roots.to_vec();
        ordered.sort_by_key(|root| crate::settings::storage_path_key(root));
        ordered.dedup_by(|a, b| {
            crate::settings::storage_path_key(a) == crate::settings::storage_path_key(b)
        });
        let mut by_id: std::collections::BTreeMap<
            String,
            (PathBuf, crate::meeting::MeetingSession),
        > = std::collections::BTreeMap::new();
        let mut skipped = 0usize;
        for root in ordered {
            let (items, root_skipped) = scan_all_sessions(&root)?;
            skipped += root_skipped;
            for item in items {
                if let Some(existing) = by_id.get(&item.1.id) {
                    if !crate::meeting::sessions_have_same_manifest(&existing.0, &item.0)? {
                        return Err(format!(
                            "多存储根存在冲突的 meetingId: {}",
                            item.1.id
                        ));
                    }
                } else {
                    by_id.insert(item.1.id.clone(), item);
                }
            }
        }
        let sessions: Vec<_> = by_id.into_values().collect();
        self.with_write(|connection| {
            // 全量重置 FTS 结构：先摘触发器/虚表再清内容表，损坏索引也走同一清空
            // 路径自愈（对残缺索引执行 FTS delete 指令会报 malformed）
            connection
                .execute_batch(FTS_DROP_SQL)
                .map_err(|e| format!("重置全文索引结构失败: {e}"))?;
            connection
                .execute_batch(
                    "DELETE FROM meeting_participants;
                 DELETE FROM transcript_paragraphs;
                 DELETE FROM search_documents;
                 DELETE FROM meetings;",
                )
                .map_err(|e| format!("清空数据库索引失败: {e}"))?;
            connection
                .execute_batch(&format!("{FTS_TABLE_SQL};{FTS_TRIGGERS_SQL}"))
                .map_err(|e| format!("重建全文索引结构失败: {e}"))?;
            for (dir, session) in &sessions {
                upsert_session(connection, dir, session)?;
            }
            let documents: i64 = connection
                .query_row("SELECT COUNT(*) FROM search_documents", [], |r| r.get(0))
                .map_err(|e| format!("统计全文文档失败: {e}"))?;
            Ok(IndexStats {
                meetings: sessions.len(),
                documents: documents as usize,
                skipped,
            })
        })
    }

    /// 单会话幂等导入（meeting.json 元数据 + notes.md + minutes.md + 转写段全文）。
    /// `root` 为该会话所属存储根（保留签名供按根记账；当前导入仅需会话目录）。
    /// 损坏 meeting.json 显式报错——批量扫描路径（rebuild_from_roots）才跳过并计数。
    #[allow(dead_code)] // Task 7 契约接口：测试消费，前端接线属后续任务
    pub(crate) fn index_meeting_from_files(
        &self,
        _root: &Path,
        session_dir: &Path,
    ) -> Result<IndexStats, String> {
        let session = crate::meeting::load_session(session_dir)?;
        let documents = self.with_write(|connection| upsert_session(connection, session_dir, &session))?;
        Ok(IndexStats {
            meetings: 1,
            documents,
            skipped: 0,
        })
    }

    /// FTS 索引完整性校验（rank=1：外部内容表模式下同时校验索引与内容表逐行一致）。
    /// 失败 = 索引损坏，调用方应走 rebuild_from_roots 自动重建。
    pub(crate) fn check_fts_integrity(&self) -> Result<(), String> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| "数据库锁已损坏".to_string())?;
        connection
            .execute(
                "INSERT INTO search_documents_fts(search_documents_fts, rank) VALUES('integrity-check', 1)",
                [],
            )
            .map(|_| ())
            .map_err(|e| format!("全文索引完整性校验失败: {e}"))
    }

    /// lexical 检索：≥3 字查询走 FTS trigram 精确子串（snippet 高亮 + BM25 排序），
    /// <3 字查询走 LIKE 兜底（trigram 无从成串），空查询返回空结果。
    pub(crate) fn search_lexical(
        &self,
        query: &str,
        filters: &SearchFilters,
        limit: usize,
    ) -> Result<Vec<SearchItem>, String> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let limit = limit.clamp(1, 200) as i64;
        if query.chars().count() >= 3 {
            self.search_fts(query, filters, limit)
        } else {
            self.search_like(query, filters, limit)
        }
    }

    /// 语义检索：能力未启用。宿主不伪造向量结果，由前端既有降级路径承接。
    #[allow(dead_code)] // Task 7 契约接口：测试消费，前端接线属后续任务
    pub(crate) fn search_semantic(
        &self,
        _query: &str,
        _filters: &SearchFilters,
        _limit: usize,
    ) -> Result<Vec<SearchItem>, CapabilityUnavailable> {
        Err(CapabilityUnavailable(
            "CapabilityUnavailable: semantic index not built (no embedding model); lexical search remains available",
        ))
    }

    fn search_fts(
        &self,
        query: &str,
        filters: &SearchFilters,
        limit: i64,
    ) -> Result<Vec<SearchItem>, String> {
        // 首尾引号包裹成短语（trigram = 原文精确子串）；内嵌引号翻倍转义。
        // MATCH 限定 body 列（kind/source_path/meeting_id 不参与匹配），
        // bm25 权重按列序 (kind, meeting_id, source_path, body) 只计 body——
        // 元数据列即便意外命中也不得影响排序。
        let phrase = format!("\"{}\"", query.replace('"', "\"\""));
        self.connection
            .lock()
            .map_err(|_| "数据库锁已损坏".to_string())?
            .prepare(&format!(
                "SELECT s.kind, s.meeting_id, snippet(search_documents_fts, 3, '[', ']', '…', 24), \
                 m.project, m.title, m.created_at, m.source_path, s.t0, s.t1 \
                 FROM search_documents_fts \
                 JOIN search_documents s ON s.id = search_documents_fts.rowid \
                 JOIN meetings m ON m.id = s.meeting_id \
                 WHERE search_documents_fts.body MATCH ?1{} \
                 ORDER BY bm25(search_documents_fts, 0.0, 0.0, 0.0, 1.0), m.created_at DESC LIMIT ?5",
                FILTERS_SQL
            ))
            .map_err(|e| format!("准备全文检索失败: {e}"))?
            .query_map(
                params![
                    phrase,
                    filters.project,
                    filters.created_from,
                    filters.created_to,
                    limit
                ],
                |row| {
                    Ok(SearchItem {
                        kind: row.get(0)?,
                        meeting_id: row.get(1)?,
                        snippet: row.get(2)?,
                        project: row.get(3)?,
                        title: row.get(4)?,
                        created_at: row.get(5)?,
                        dir: row.get(6)?,
                        t0: row.get(7)?,
                        t1: row.get(8)?,
                    })
                },
            )
            .map_err(|e| format!("全文检索失败: {e}"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("读取检索结果失败: {e}"))
    }

    fn search_like(
        &self,
        query: &str,
        filters: &SearchFilters,
        limit: i64,
    ) -> Result<Vec<SearchItem>, String> {
        let pattern = like_pattern(query);
        let connection = self.connection.lock().map_err(|_| "数据库锁已损坏".to_string())?;
        let mut statement = connection
            .prepare(&format!(
                "SELECT s.kind, s.meeting_id, s.body, m.project, m.title, m.created_at, m.source_path, s.t0, s.t1 \
                 FROM search_documents s \
                 JOIN meetings m ON m.id = s.meeting_id \
                 WHERE s.body LIKE ?1 ESCAPE '\\'{} \
                 ORDER BY m.created_at DESC, s.id ASC LIMIT ?5",
                FILTERS_SQL
            ))
            .map_err(|e| format!("准备短词检索失败: {e}"))?;
        let rows = statement
            .query_map(
                params![
                    pattern,
                    filters.project,
                    filters.created_from,
                    filters.created_to,
                    limit
                ],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, i64>(5)?,
                        row.get::<_, String>(6)?,
                        row.get::<_, Option<i64>>(7)?,
                        row.get::<_, Option<i64>>(8)?,
                    ))
                },
            )
            .map_err(|e| format!("短词检索失败: {e}"))?;
        let mut items = Vec::new();
        for row in rows {
            let (kind, meeting_id, body, project, title, created_at, dir, t0, t1) =
                row.map_err(|e| format!("读取检索结果失败: {e}"))?;
            items.push(SearchItem {
                meeting_id,
                project,
                title,
                kind,
                snippet: make_snippet(&body, query),
                created_at,
                t0,
                t1,
                dir,
            });
        }
        Ok(items)
    }

    /// 版本化写入 memory 条目：expected_revision=None 仅新建（键已存在报错）；
    /// Some(r) 须与当前版本一致（乐观并发），成功后版本 +1。
    #[allow(dead_code)] // Task 7 契约接口：测试消费，前端接线属后续任务
    pub(crate) fn memory_put(
        &self,
        item: &MemoryItem,
        expected_revision: Option<i64>,
    ) -> Result<MemoryItem, String> {
        self.with_write(|connection| {
            let current: Option<i64> = connection
                .query_row(
                    "SELECT revision FROM memory_items WHERE id=?1",
                    params![item.id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|e| format!("读取 memory 条目失败: {e}"))?;
            match (current, expected_revision) {
                (None, None) => {
                    connection
                        .execute(
                            "INSERT INTO memory_items (id,meeting_id,kind,content,created_unix,revision) VALUES (?1,?2,?3,?4,?5,1)",
                            params![item.id, item.meeting_id, item.kind, item.content, item.created_unix],
                        )
                        .map_err(|e| format!("写入 memory 条目失败: {e}"))?;
                    Ok(MemoryItem {
                        revision: 1,
                        ..item.clone()
                    })
                }
                (None, Some(_)) => Err(format!("memory 条目 {} 不存在", item.id)),
                (Some(_), None) => {
                    Err(format!("memory 条目 {} 已存在，新建拒绝（用版本更新）", item.id))
                }
                (Some(current), Some(expected)) => {
                    if current != expected {
                        return Err(format!(
                            "memory 条目 {} 版本冲突: 期望 {expected} 实际 {current}",
                            item.id
                        ));
                    }
                    connection
                        .execute(
                            "UPDATE memory_items SET meeting_id=?2,kind=?3,content=?4,revision=?5 WHERE id=?1",
                            params![item.id, item.meeting_id, item.kind, item.content, current + 1],
                        )
                        .map_err(|e| format!("更新 memory 条目失败: {e}"))?;
                    Ok(MemoryItem {
                        revision: current + 1,
                        ..item.clone()
                    })
                }
            }
        })
    }

    /// 版本化删除：版本不符报冲突；条目不存在返回 false。
    #[allow(dead_code)] // Task 7 契约接口：测试消费，前端接线属后续任务
    pub(crate) fn memory_delete(&self, id: &str, expected_revision: i64) -> Result<bool, String> {
        self.with_write(|connection| {
            let current: Option<i64> = connection
                .query_row(
                    "SELECT revision FROM memory_items WHERE id=?1",
                    params![id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|e| format!("读取 memory 条目失败: {e}"))?;
            let Some(current) = current else {
                return Ok(false);
            };
            if current != expected_revision {
                return Err(format!(
                    "memory 条目 {id} 版本冲突: 期望 {expected_revision} 实际 {current}"
                ));
            }
            connection
                .execute("DELETE FROM memory_items WHERE id=?1", params![id])
                .map(|n| n > 0)
                .map_err(|e| format!("删除 memory 条目失败: {e}"))
        })
    }

    /// 状态接口：全量/按会话列出 memory 条目（含版本），不生成 embedding。
    #[allow(dead_code)] // Task 7 契约接口：测试消费，前端接线属后续任务
    pub(crate) fn memory_list(&self, meeting_id: Option<&str>) -> Result<Vec<MemoryItem>, String> {
        let connection = self.connection.lock().map_err(|_| "数据库锁已损坏".to_string())?;
        let mut statement = connection
            .prepare(if meeting_id.is_some() {
                "SELECT id,meeting_id,kind,content,created_unix,revision FROM memory_items WHERE meeting_id=?1 ORDER BY created_unix, id"
            } else {
                "SELECT id,meeting_id,kind,content,created_unix,revision FROM memory_items ORDER BY created_unix, id"
            })
            .map_err(|e| format!("准备 memory 查询失败: {e}"))?;
        let map = |row: &rusqlite::Row| {
            Ok(MemoryItem {
                id: row.get(0)?,
                meeting_id: row.get(1)?,
                kind: row.get(2)?,
                content: row.get(3)?,
                created_unix: row.get(4)?,
                revision: row.get(5)?,
            })
        };
        let rows = match meeting_id {
            Some(mid) => statement
                .query_map(params![mid], map)
                .map_err(|e| format!("查询 memory 条目失败: {e}"))?,
            None => statement
                .query_map([], map)
                .map_err(|e| format!("查询 memory 条目失败: {e}"))?,
        };
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("读取 memory 条目失败: {e}"))
    }

    pub(crate) fn sync_session(
        &self,
        dir: &Path,
        session: &crate::meeting::MeetingSession,
    ) -> Result<(), String> {
        self.with_write(|connection| upsert_session(connection, dir, session).map(|_| ()))
    }

    pub(crate) fn update_session_path(&self, meeting_id: &str, dir: &Path) -> Result<(), String> {
        self.with_write(|connection| {
            connection
                .execute(
                    "UPDATE meetings SET source_path=?2 WHERE id=?1",
                    params![meeting_id, dir.to_string_lossy()],
                )
                .map(|_| ())
                .map_err(|e| format!("更新会议索引路径失败: {e}"))
        })
    }

    /// 会议设置子树（key → JSON 文本；当前唯一键 `meeting`）。
    pub(crate) fn settings_get(&self, key: &str) -> Result<Option<String>, String> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| "数据库锁已损坏".to_string())?;
        let mut statement = connection
            .prepare("SELECT value FROM meeting_settings WHERE key=?1")
            .map_err(|e| format!("准备会议设置查询失败: {e}"))?;
        let mut rows = statement
            .query_map(params![key], |row| row.get::<_, String>(0))
            .map_err(|e| format!("读取会议设置失败: {e}"))?;
        Ok(rows.next().transpose().map_err(|e| format!("读取会议设置失败: {e}"))?)
    }

    pub(crate) fn settings_put(&self, key: &str, value: &str) -> Result<(), String> {
        self.with_write(|connection| {
            connection
                .execute(
                    "INSERT INTO meeting_settings (key,value) VALUES (?1,?2)
                     ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                    params![key, value],
                )
                .map(|_| ())
                .map_err(|e| format!("写入会议设置失败: {e}"))
        })
    }

    /// 参会人档案全量（updated_unix 倒序 = 最近使用优先）。
    pub(crate) fn profiles_list(&self) -> Result<Vec<ParticipantProfile>, String> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| "数据库锁已损坏".to_string())?;
        let mut statement = connection
            .prepare(
                "SELECT name,organization,title,contact FROM participant_profiles
                 ORDER BY updated_unix DESC, name ASC",
            )
            .map_err(|e| format!("准备参会人档案查询失败: {e}"))?;
        let rows = statement
            .query_map([], |row| {
                Ok(ParticipantProfile {
                    name: row.get(0)?,
                    organization: row.get(1)?,
                    title: row.get(2)?,
                    contact: row.get(3)?,
                })
            })
            .map_err(|e| format!("读取参会人档案失败: {e}"))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("读取参会人档案失败: {e}"))
    }

    /// 参会人档案 upsert（按名唯一；重复保存刷新 updated_unix 前移排序）。
    pub(crate) fn profile_upsert(
        &self,
        name: &str,
        organization: &str,
        title: &str,
        contact: &str,
    ) -> Result<(), String> {
        self.with_write(|connection| {
            connection
                .execute(
                    "INSERT INTO participant_profiles (name,organization,title,contact,updated_unix) VALUES (?1,?2,?3,?4,?5)
                     ON CONFLICT(name) DO UPDATE SET organization=excluded.organization,title=excluded.title,contact=excluded.contact,updated_unix=excluded.updated_unix",
                    params![name, organization, title, contact, crate::meeting::now_unix()],
                )
                .map(|_| ())
                .map_err(|e| format!("写入参会人档案失败: {e}"))
        })
    }

    pub(crate) fn profile_delete(&self, name: &str) -> Result<bool, String> {
        self.with_write(|connection| {
            let changed = connection
                .execute("DELETE FROM participant_profiles WHERE name=?1", params![name])
                .map_err(|e| format!("删除参会人档案失败: {e}"))?;
            Ok(changed > 0)
        })
    }
}

/// 单会话入索引（幂等：先清后插）。返回写入的全文文档数：
/// 元数据（标题/项目/参会人）+ notes.md + minutes.md（存在且非空才建）+
/// 非空转写段（kind='transcript'，携带 t0/t1 时间窗）。
fn upsert_session(
    connection: &Connection,
    dir: &Path,
    session: &crate::meeting::MeetingSession,
) -> Result<usize, String> {
    connection.execute(
        "INSERT INTO meetings (id,project,title,phase,created_at,started_unix,ended_unix,source_path,chunks_done,chunks_total,chunk_seq) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)
         ON CONFLICT(id) DO UPDATE SET project=excluded.project,title=excluded.title,phase=excluded.phase,created_at=excluded.created_at,started_unix=excluded.started_unix,ended_unix=excluded.ended_unix,source_path=excluded.source_path,chunks_done=excluded.chunks_done,chunks_total=excluded.chunks_total,chunk_seq=excluded.chunk_seq",
        params![session.id,session.project,session.title,session.phase.as_str(),session.created_at,session.started_unix,session.ended_unix,dir.to_string_lossy(),session.chunks_done,session.chunks_total,session.chunk_seq],
    ).map_err(|e| format!("写入会议索引失败: {e}"))?;
    connection
        .execute(
            "DELETE FROM meeting_participants WHERE meeting_id=?1",
            params![session.id],
        )
        .map_err(|e| format!("清理参会人索引失败: {e}"))?;
    for (ordinal, participant) in session.participants.iter().enumerate() {
        connection.execute(
            "INSERT INTO meeting_participants (meeting_id,name,organization,title,contact,ordinal) VALUES (?1,?2,?3,?4,?5,?6)",
            params![session.id,participant.name,participant.organization,participant.title,participant.contact,ordinal as i64],
        ).map_err(|e| format!("写入参会人索引失败: {e}"))?;
    }
    connection
        .execute(
            "DELETE FROM transcript_paragraphs WHERE meeting_id=?1",
            params![session.id],
        )
        .map_err(|e| format!("清理转写索引失败: {e}"))?;
    for para in &session.transcripts {
        connection.execute("INSERT INTO transcript_paragraphs (meeting_id,seq,speaker,text,t0,t1,ok) VALUES (?1,?2,?3,?4,?5,?6,?7)", params![session.id,para.seq,para.speaker,para.text,para.t0,para.t1,para.ok])
            .map_err(|e| format!("写入转写索引失败: {e}"))?;
    }
    connection
        .execute(
            "DELETE FROM search_documents WHERE meeting_id=?1",
            params![session.id],
        )
        .map_err(|e| format!("清理全文索引失败: {e}"))?;
    let manifest_path = dir.join("meeting.json");
    let manifest = manifest_path.to_string_lossy();
    let mut documents = 0usize;
    // 元数据文档（kind='meeting'，与前端本地回退扫描的 kind 对齐）
    let participants = session
        .participants
        .iter()
        .map(|p| p.name.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    connection
        .execute(
            "INSERT INTO search_documents (kind,meeting_id,source_path,body) VALUES ('meeting',?1,?2,?3)",
            params![session.id, manifest, format!("{} {} {}", session.title, session.project, participants)],
        )
        .map_err(|e| format!("写入全文索引失败: {e}"))?;
    documents += 1;
    let notes_path = dir.join("notes.md");
    let notes = match std::fs::read_to_string(&notes_path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => {
            return Err(format!(
                "读取会议笔记失败 ({}): {error}",
                notes_path.display()
            ));
        }
    };
    connection.execute("INSERT INTO search_documents (kind,meeting_id,source_path,body) VALUES ('notes',?1,?2,?3)", params![session.id,notes_path.to_string_lossy(),notes])
        .map_err(|e| format!("写入全文索引失败: {e}"))?;
    documents += 1;
    let minutes_path = dir.join("minutes.md");
    match std::fs::read_to_string(&minutes_path) {
        Ok(minutes)
            if !minutes.trim().is_empty() => {
                connection.execute("INSERT INTO search_documents (kind,meeting_id,source_path,body) VALUES ('minutes',?1,?2,?3)", params![session.id,minutes_path.to_string_lossy(),minutes])
                    .map_err(|e| format!("写入全文索引失败: {e}"))?;
                documents += 1;
            }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(format!(
                "读取会议纪要失败 ({}): {error}",
                minutes_path.display()
            ));
        }
    }
    for para in &session.transcripts {
        if para.text.trim().is_empty() {
            continue;
        }
        let body = if para.speaker.trim().is_empty() {
            para.text.clone()
        } else {
            format!("{}: {}", para.speaker, para.text)
        };
        connection.execute("INSERT INTO search_documents (kind,meeting_id,source_path,body,t0,t1) VALUES ('transcript',?1,?2,?3,?4,?5)", params![session.id,manifest,body,para.t0,para.t1])
            .map_err(|e| format!("写入全文索引失败: {e}"))?;
        documents += 1;
    }
    Ok(documents)
}

/// FILTERS_SQL：检索两路（FTS/LIKE）共享的元数据过滤片段（?2=project ?3=from ?4=to）
const FILTERS_SQL: &str = " AND (?2 IS NULL OR m.project = ?2) AND (?3 IS NULL OR m.created_at >= ?3) AND (?4 IS NULL OR m.created_at <= ?4)";

/// LIKE 兜底模式串：转义 % _ \，防止用户输入扩大匹配面
fn like_pattern(query: &str) -> String {
    let mut out = String::with_capacity(query.len() + 2);
    out.push('%');
    for c in query.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('%');
    out
}

/// LIKE 路径的自绘 snippet：定位命中（ASCII 大小写折叠），前后各取 48 字符窗口，
/// 命中词以 [ ] 包裹；大小写折叠导致字符数变化等无法定位时回退正文开头截断。
fn make_snippet(body: &str, needle: &str) -> String {
    const WINDOW: usize = 48;
    let body_chars: Vec<char> = body.chars().collect();
    let lower_body: Vec<char> = body.to_lowercase().chars().collect();
    let lower_needle: Vec<char> = needle.to_lowercase().chars().collect();
    if lower_needle.is_empty() || lower_body.len() != body_chars.len() {
        return body_chars.iter().take(WINDOW * 2).collect();
    }
    let position = lower_body
        .windows(lower_needle.len())
        .position(|window| window == lower_needle.as_slice());
    let Some(position) = position else {
        return body_chars.iter().take(WINDOW * 2).collect();
    };
    let start = position.saturating_sub(WINDOW);
    let end = (position + lower_needle.len() + WINDOW).min(body_chars.len());
    let mut out = String::new();
    if start > 0 {
        out.push('…');
    }
    out.extend(&body_chars[start..position]);
    out.push('[');
    out.extend(&body_chars[position..position + lower_needle.len()]);
    out.push(']');
    out.extend(&body_chars[position + lower_needle.len()..end]);
    if end < body_chars.len() {
        out.push('…');
    }
    out
}

fn migrate(connection: &Connection) -> Result<(), String> {
    let version: i32 = connection
        .query_row("PRAGMA user_version", [], |row| row.get::<_, i32>(0))
        .map_err(|e| e.to_string())?;
    if version > SCHEMA_VERSION {
        return Err(format!(
            "数据库版本 {version} 高于当前版本 {SCHEMA_VERSION}"
        ));
    }
    if version < 1 {
        let transaction = connection
            .unchecked_transaction()
            .map_err(|e| format!("开启数据库迁移失败: {e}"))?;
        transaction.execute_batch(
            "CREATE TABLE IF NOT EXISTS meetings (id TEXT PRIMARY KEY, project TEXT NOT NULL, title TEXT NOT NULL, phase TEXT NOT NULL, started_unix INTEGER NOT NULL, ended_unix INTEGER, source_path TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS meeting_participants (meeting_id TEXT NOT NULL, name TEXT NOT NULL, PRIMARY KEY (meeting_id, name));
             CREATE TABLE IF NOT EXISTS transcript_paragraphs (meeting_id TEXT NOT NULL, seq INTEGER NOT NULL, speaker TEXT NOT NULL, text TEXT NOT NULL, t0 INTEGER NOT NULL, t1 INTEGER NOT NULL, ok INTEGER NOT NULL, PRIMARY KEY (meeting_id, seq));
             CREATE TABLE IF NOT EXISTS search_documents (id INTEGER PRIMARY KEY, kind TEXT NOT NULL, meeting_id TEXT NOT NULL, source_path TEXT NOT NULL, body TEXT NOT NULL);
             CREATE VIRTUAL TABLE IF NOT EXISTS search_documents_fts USING fts5(kind, meeting_id, source_path, body, content='search_documents', content_rowid='id');
             CREATE TRIGGER IF NOT EXISTS search_documents_ai AFTER INSERT ON search_documents BEGIN INSERT INTO search_documents_fts(rowid, kind, meeting_id, source_path, body) VALUES (new.id, new.kind, new.meeting_id, new.source_path, new.body); END;
             CREATE TRIGGER IF NOT EXISTS search_documents_ad AFTER DELETE ON search_documents BEGIN INSERT INTO search_documents_fts(search_documents_fts, rowid, kind, meeting_id, source_path, body) VALUES ('delete', old.id, old.kind, old.meeting_id, old.source_path, old.body); END;
             CREATE TRIGGER IF NOT EXISTS search_documents_au AFTER UPDATE ON search_documents BEGIN INSERT INTO search_documents_fts(search_documents_fts, rowid, kind, meeting_id, source_path, body) VALUES ('delete', old.id, old.kind, old.meeting_id, old.source_path, old.body); INSERT INTO search_documents_fts(rowid, kind, meeting_id, source_path, body) VALUES (new.id, new.kind, new.meeting_id, new.source_path, new.body); END;
             CREATE TABLE IF NOT EXISTS embedding_items (meeting_id TEXT NOT NULL, item_key TEXT NOT NULL, model TEXT NOT NULL, vector BLOB NOT NULL, PRIMARY KEY (meeting_id, item_key));
             CREATE TABLE IF NOT EXISTS memory_items (id TEXT PRIMARY KEY, meeting_id TEXT, kind TEXT NOT NULL, content TEXT NOT NULL, created_unix INTEGER NOT NULL);
             PRAGMA user_version = 1;",
        ).map_err(|e| format!("数据库迁移失败: {e}"))?;
        transaction
            .commit()
            .map_err(|e| format!("提交数据库迁移失败: {e}"))?;
    }
    let version: i32 = connection
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(|e| e.to_string())?;
    if version < 2 {
        let transaction = connection
            .unchecked_transaction()
            .map_err(|e| format!("开启数据库迁移失败: {e}"))?;
        transaction
            .execute_batch(
                "ALTER TABLE meetings ADD COLUMN created_at INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE meeting_participants ADD COLUMN organization TEXT NOT NULL DEFAULT '';
             ALTER TABLE meeting_participants ADD COLUMN title TEXT NOT NULL DEFAULT '';
             ALTER TABLE meeting_participants ADD COLUMN contact TEXT NOT NULL DEFAULT '';
             ALTER TABLE meeting_participants ADD COLUMN ordinal INTEGER NOT NULL DEFAULT 0;
             UPDATE meetings SET created_at=started_unix WHERE created_at=0;
             PRAGMA user_version = 2;",
            )
            .map_err(|e| format!("数据库迁移失败: {e}"))?;
        transaction
            .commit()
            .map_err(|e| format!("提交数据库迁移失败: {e}"))?;
    }
    if version < 3 {
        let transaction = connection
            .unchecked_transaction()
            .map_err(|e| format!("开启数据库迁移失败: {e}"))?;
        transaction
            .execute_batch(
                "ALTER TABLE meetings ADD COLUMN chunks_done INTEGER NOT NULL DEFAULT 0;
                 ALTER TABLE meetings ADD COLUMN chunks_total INTEGER NOT NULL DEFAULT 0;
                 ALTER TABLE meetings ADD COLUMN chunk_seq INTEGER NOT NULL DEFAULT 0;
                 PRAGMA user_version = 3;",
            )
            .map_err(|e| format!("数据库迁移失败: {e}"))?;
        transaction
            .commit()
            .map_err(|e| format!("提交数据库迁移失败: {e}"))?;
    }
    if version < 4 {
        // v4：全文检索扩展——search_documents 时间窗列（转写段命中回显 t0/t1）、
        // memory_items 版本列（乐观并发）、FTS 重构为 trigram tokenizer。
        // 旧部分迁移库可能缺表，先按需补建再补列。
        let transaction = connection
            .unchecked_transaction()
            .map_err(|e| format!("开启数据库迁移失败: {e}"))?;
        transaction
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS search_documents (id INTEGER PRIMARY KEY, kind TEXT NOT NULL, meeting_id TEXT NOT NULL, source_path TEXT NOT NULL, body TEXT NOT NULL);
                 CREATE TABLE IF NOT EXISTS memory_items (id TEXT PRIMARY KEY, meeting_id TEXT, kind TEXT NOT NULL, content TEXT NOT NULL, created_unix INTEGER NOT NULL, revision INTEGER NOT NULL DEFAULT 1);",
            )
            .map_err(|e| format!("数据库迁移失败: {e}"))?;
        for (table, column, ddl) in [
            ("search_documents", "t0", "ALTER TABLE search_documents ADD COLUMN t0 INTEGER"),
            ("search_documents", "t1", "ALTER TABLE search_documents ADD COLUMN t1 INTEGER"),
            ("memory_items", "revision", "ALTER TABLE memory_items ADD COLUMN revision INTEGER NOT NULL DEFAULT 1"),
        ] {
            if !column_exists(&transaction, table, column)? {
                transaction
                    .execute_batch(ddl)
                    .map_err(|e| format!("数据库迁移失败: {e}"))?;
            }
        }
        // FTS 重构为 trigram + 按内容表重建索引（rebuild 指令）
        transaction
            .execute_batch(&format!(
                "{FTS_DROP_SQL}{FTS_TABLE_SQL};{FTS_TRIGGERS_SQL}\
                 INSERT INTO search_documents_fts(search_documents_fts) VALUES('rebuild');"
            ))
            .map_err(|e| format!("数据库迁移失败: {e}"))?;
        transaction
            .execute_batch("PRAGMA user_version = 4;")
            .map_err(|e| format!("数据库迁移失败: {e}"))?;
        transaction
            .commit()
            .map_err(|e| format!("提交数据库迁移失败: {e}"))?;
    }
    if version < 5 {
        // v5：会议设置 + 参会人档案入 SQLite（原 settings.json editor.meeting 子树 /
        // participantHistory，首次读取时由宿主播种迁移——P7-M6 设计 §1）
        let transaction = connection
            .unchecked_transaction()
            .map_err(|e| format!("开启数据库迁移失败: {e}"))?;
        transaction
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS meeting_settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                 CREATE TABLE IF NOT EXISTS participant_profiles (
                   name TEXT PRIMARY KEY,
                   organization TEXT NOT NULL DEFAULT '',
                   title TEXT NOT NULL DEFAULT '',
                   contact TEXT NOT NULL DEFAULT '',
                   updated_unix INTEGER NOT NULL);",
            )
            .map_err(|e| format!("数据库迁移失败: {e}"))?;
        transaction
            .execute_batch("PRAGMA user_version = 5;")
            .map_err(|e| format!("数据库迁移失败: {e}"))?;
        transaction
            .commit()
            .map_err(|e| format!("提交数据库迁移失败: {e}"))?;
    }
    Ok(())
}

fn column_exists(connection: &Connection, table: &str, column: &str) -> Result<bool, String> {
    let mut statement = connection
        .prepare(&format!("PRAGMA table_info({table})"))
        .map_err(|e| e.to_string())?;
    let rows = statement
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(|e| e.to_string())?;
    Ok(rows
        .flatten()
        .any(|name| name.eq_ignore_ascii_case(column)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meeting::{MeetingSession, TranscriptPara, save_session_atomic};
    use std::fs;
    use std::path::PathBuf;
    fn temp_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("crabpad_db_{name}_{}", std::process::id()))
    }
    #[test]
    fn sync_session_upserts_full_metadata_and_replaces_participants() {
        let root = temp_path("sync_session");
        let _ = fs::remove_dir_all(&root);
        let db = DbStore::open(&root.join("history.sqlite3")).unwrap();
        let dir = root.join("项目/20260911/m1");
        let mut s = MeetingSession::create_draft(
            "m1".into(),
            "项目".into(),
            "周会".into(),
            vec![crate::meeting::Participant {
                name: "张三".into(),
                organization: "研发".into(),
                title: "经理".into(),
                contact: "138".into(),
            }],
            10,
        );
        db.sync_session(&dir, &s).unwrap();
        s.title = "新周会".into();
        s.participants = vec![crate::meeting::Participant {
            name: "李四".into(),
            organization: "产品".into(),
            title: "总监".into(),
            contact: "139".into(),
        }];
        s.chunks_done = 1;
        s.chunks_total = 2;
        s.chunk_seq = 2;
        s.transcripts.push(TranscriptPara {
            seq: 1,
            speaker: "李四".into(),
            text: "已确认".into(),
            t0: 0,
            t1: 30,
            ok: true,
        });
        db.sync_session(&dir, &s).unwrap();
        let row = db
            .with_write(|c| {
                c.query_row(
                    "SELECT title,created_at,source_path FROM meetings WHERE id='m1'",
                    [],
                    |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, i64>(1)?,
                            r.get::<_, String>(2)?,
                        ))
                    },
                )
                .map_err(|e| e.to_string())
            })
            .unwrap();
        assert_eq!(row.0, "新周会");
        assert_eq!(row.1, 10);
        assert_eq!(row.2, dir.to_string_lossy());
        let counters = db
            .with_write(|c| {
                c.query_row(
                    "SELECT chunks_done,chunks_total,chunk_seq FROM meetings WHERE id='m1'",
                    [],
                    |r| {
                        Ok((
                            r.get::<_, i64>(0)?,
                            r.get::<_, i64>(1)?,
                            r.get::<_, i64>(2)?,
                        ))
                    },
                )
                .map_err(|e| e.to_string())
            })
            .unwrap();
        assert_eq!(counters, (1, 2, 2));
        s.transcripts[0] = TranscriptPara {
            seq: 1,
            speaker: "王五".into(),
            text: "人工修正".into(),
            t0: 2,
            t1: 31,
            ok: true,
        };
        db.sync_session(&dir, &s).unwrap();
        let transcript = db
            .with_write(|c| {
                c.query_row(
                    "SELECT seq,speaker,text,t0,t1,ok FROM transcript_paragraphs WHERE meeting_id='m1'",
                    [],
                    |r| {
                        Ok((
                            r.get::<_, i64>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, String>(2)?,
                            r.get::<_, i64>(3)?,
                            r.get::<_, i64>(4)?,
                            r.get::<_, bool>(5)?,
                        ))
                    },
                )
                .map_err(|e| e.to_string())
            })
            .unwrap();
        assert_eq!(
            transcript,
            (1, "王五".into(), "人工修正".into(), 2, 31, true)
        );
        let participant=db.with_write(|c| c.query_row("SELECT name,organization,title,contact,ordinal FROM meeting_participants WHERE meeting_id='m1'",[],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,i64>(4)?))).map_err(|e|e.to_string())).unwrap();
        assert_eq!(
            participant,
            ("李四".into(), "产品".into(), "总监".into(), "139".into(), 0)
        );
        drop(db);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn update_session_path_and_archive_are_incremental() {
        let root = temp_path("incremental");
        let _ = fs::remove_dir_all(&root);
        let db = DbStore::open(&root.join("history.sqlite3")).unwrap();
        let dir = root.join("old");
        let s = MeetingSession::create_draft("m1".into(), "p".into(), "t".into(), vec![], 1);
        db.sync_session(&dir, &s).unwrap();
        let new_dir = root.join("new");
        db.update_session_path("m1", &new_dir).unwrap();
        let mut archived = s.clone();
        archived.phase = crate::meeting::Phase::Cancelled;
        archived.ended_unix = Some(12);
        db.sync_session(&new_dir, &archived).unwrap();
        let row = db
            .with_write(|c| {
                c.query_row(
                    "SELECT phase,ended_unix,source_path FROM meetings WHERE id='m1'",
                    [],
                    |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, i64>(1)?,
                            r.get::<_, String>(2)?,
                        ))
                    },
                )
                .map_err(|e| e.to_string())
            })
            .unwrap();
        assert_eq!(
            row,
            (
                "cancelled".into(),
                12,
                new_dir.to_string_lossy().into_owned()
            )
        );
        drop(db);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn migration_adds_profile_and_creation_columns_to_v1_database() {
        let root = temp_path("migration_v2");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let path = root.join("history.sqlite3");
        let c = Connection::open(&path).unwrap();
        c.execute_batch("CREATE TABLE meetings (id TEXT PRIMARY KEY, project TEXT NOT NULL, title TEXT NOT NULL, phase TEXT NOT NULL, started_unix INTEGER NOT NULL, ended_unix INTEGER, source_path TEXT NOT NULL); CREATE TABLE meeting_participants (meeting_id TEXT NOT NULL, name TEXT NOT NULL, PRIMARY KEY(meeting_id,name)); PRAGMA user_version=1;").unwrap();
        drop(c);
        let db = DbStore::open(&path).unwrap();
        let columns = db
            .with_write(|c| {
                let mut q = c
                    .prepare("PRAGMA table_info(meeting_participants)")
                    .map_err(|e| e.to_string())?;
                let rows = q
                    .query_map([], |r| r.get::<_, String>(1))
                    .map_err(|e| e.to_string())?;
                Ok(rows.flatten().collect::<Vec<_>>())
            })
            .unwrap();
        assert!(columns.contains(&"organization".into()) && columns.contains(&"ordinal".into()));
        let meeting_columns = db
            .with_write(|c| {
                let mut q = c
                    .prepare("PRAGMA table_info(meetings)")
                    .map_err(|e| e.to_string())?;
                let rows = q
                    .query_map([], |r| r.get::<_, String>(1))
                    .map_err(|e| e.to_string())?;
                Ok(rows.flatten().collect::<Vec<_>>())
            })
            .unwrap();
        assert!(meeting_columns.contains(&"created_at".into()));
        assert!(meeting_columns.contains(&"chunks_done".into()));
        // v4：search_documents 时间窗列 + memory_items 版本列 + FTS trigram 固定
        let doc_columns = db
            .with_write(|c| {
                let mut q = c
                    .prepare("PRAGMA table_info(search_documents)")
                    .map_err(|e| e.to_string())?;
                let rows = q
                    .query_map([], |r| r.get::<_, String>(1))
                    .map_err(|e| e.to_string())?;
                Ok(rows.flatten().collect::<Vec<_>>())
            })
            .unwrap();
        assert!(doc_columns.contains(&"t0".into()) && doc_columns.contains(&"t1".into()));
        let memory_columns = db
            .with_write(|c| {
                let mut q = c
                    .prepare("PRAGMA table_info(memory_items)")
                    .map_err(|e| e.to_string())?;
                let rows = q
                    .query_map([], |r| r.get::<_, String>(1))
                    .map_err(|e| e.to_string())?;
                Ok(rows.flatten().collect::<Vec<_>>())
            })
            .unwrap();
        assert!(memory_columns.contains(&"revision".into()));
        let ddl = db
            .with_write(|c| {
                c.query_row(
                    "SELECT sql FROM sqlite_master WHERE name='search_documents_fts'",
                    [],
                    |r| r.get::<_, String>(0),
                )
                .map_err(|e| e.to_string())
            })
            .unwrap();
        assert!(ddl.contains("trigram"));
        assert_eq!(SCHEMA_VERSION, 5);
        drop(db);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn open_creates_parent_and_migrates_schema_version() {
        let root = temp_path("open");
        let db_path = root.join("nested/history.sqlite3");
        let _ = fs::remove_dir_all(&root);
        let db = DbStore::open(&db_path).unwrap();
        assert!(db_path.is_file());
        let version = db
            .with_write(|c| {
                c.query_row("PRAGMA user_version", [], |r| r.get::<_, i32>(0))
                    .map_err(|e| e.to_string())
            })
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        drop(db);
        let _ = fs::remove_dir_all(root);
    }
    #[test]
    fn fts5_uses_trigram_and_matches_cjk_substrings() {
        // 中文 tokenizer 策略（Task 7 固定决策）：FTS5 trigram——原文进索引，
        // ≥3 字查询走 MATCH 精确子串（snippet/highlight 偏移字节级对齐原文）；
        // <3 字查询由宿主 LIKE 兜底（见 search_lexical_short_query_uses_like_fallback）。
        let root = temp_path("fts");
        let _ = fs::remove_dir_all(&root);
        let db = DbStore::open(&root.join("history.sqlite3")).unwrap();
        let hit=db.with_write(|c| { c.execute("INSERT INTO search_documents (kind,meeting_id,source_path,body) VALUES ('notes','m1','one','会议形成了决议')",[]).map_err(|e|e.to_string())?; c.query_row("SELECT source_path FROM search_documents_fts WHERE search_documents_fts MATCH '\"形成了\"' ORDER BY bm25(search_documents_fts) LIMIT 1",[],|r|r.get::<_,String>(0)).map_err(|e|e.to_string()) }).unwrap();
        assert_eq!(hit, "one");
        // 确认 schema 侧 trigram tokenizer 固定（迁移/重建后不得回退 unicode61）
        let ddl = db
            .with_write(|c| {
                c.query_row(
                    "SELECT sql FROM sqlite_master WHERE name='search_documents_fts'",
                    [],
                    |r| r.get::<_, String>(0),
                )
                .map_err(|e| e.to_string())
            })
            .unwrap();
        assert!(ddl.contains("trigram"), "FTS 表必须固定 trigram: {ddl}");
        drop(db);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn search_lexical_matches_with_snippet_and_bm25_ranking() {
        let root = temp_path("search_rank");
        let _ = fs::remove_dir_all(&root);
        let mut hot = MeetingSession::new("m1".into(), "项目".into(), "评审会".into(), vec![], 100);
        hot.phase = crate::meeting::Phase::Done;
        let mut cold = MeetingSession::new("m2".into(), "项目".into(), "周会".into(), vec![], 200);
        cold.phase = crate::meeting::Phase::Done;
        let d1 = root.join("项目/20260911/20260911-100000");
        let d2 = root.join("项目/20260911/20260911-200000");
        save_session_atomic(&d1, &hot).unwrap();
        save_session_atomic(&d2, &cold).unwrap();
        fs::write(d1.join("notes.md"), "数据库方案 数据库方案 数据库方案 已确认").unwrap();
        fs::write(d2.join("notes.md"), "数据库方案评审一次通过").unwrap();
        let db = DbStore::open(&root.join("history.sqlite3")).unwrap();
        db.rebuild_from_files(&root).unwrap();
        let hits = db
            .search_lexical("数据库方案", &SearchFilters::default(), 10)
            .unwrap();
        assert_eq!(hits.len(), 2, "两个会话都应命中: {hits:?}");
        // bm25：词频更高的 m1 排前
        assert_eq!(hits[0].meeting_id, "m1");
        assert_eq!(hits[0].kind, "notes");
        assert_eq!(hits[0].project, "项目");
        assert_eq!(hits[0].title, "评审会");
        assert_eq!(hits[0].created_at, 100);
        assert_eq!(
            crate::settings::storage_path_key(Path::new(&hits[0].dir)),
            crate::settings::storage_path_key(&d1),
            "dir 应为会话目录"
        );
        // snippet 高亮标记围绕命中词
        assert!(hits[0].snippet.contains('[') && hits[0].snippet.contains(']'));
        // 元数据类文档（notes）不带转写时间窗
        assert_eq!(hits[0].t0, None);
        assert_eq!(hits[0].t1, None);
        drop(db);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn search_lexical_filters_by_project_and_time() {
        let root = temp_path("search_filter");
        let _ = fs::remove_dir_all(&root);
        let mut a = MeetingSession::new("ma".into(), "Alpha".into(), "会A".into(), vec![], 100);
        a.phase = crate::meeting::Phase::Done;
        let mut b = MeetingSession::new("mb".into(), "Beta".into(), "会B".into(), vec![], 300);
        b.phase = crate::meeting::Phase::Done;
        let da = root.join("Alpha/20260911/20260911-100000");
        let db_dir = root.join("Beta/20260911/20260911-200000");
        save_session_atomic(&da, &a).unwrap();
        save_session_atomic(&db_dir, &b).unwrap();
        fs::write(da.join("notes.md"), "发布计划已确认").unwrap();
        fs::write(db_dir.join("notes.md"), "发布计划已确认").unwrap();
        let db = DbStore::open(&root.join("history.sqlite3")).unwrap();
        db.rebuild_from_files(&root).unwrap();
        let project = |p: &str| SearchFilters {
            project: Some(p.into()),
            ..SearchFilters::default()
        };
        let hits = db.search_lexical("发布计划", &project("Alpha"), 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].meeting_id, "ma");
        // 时间过滤（created_at 单调等于 started_unix）
        let from = SearchFilters { created_from: Some(150), ..Default::default() };
        let hits = db.search_lexical("发布计划", &from, 10).unwrap();
        assert_eq!(hits.iter().map(|h| h.meeting_id.as_str()).collect::<Vec<_>>(), vec!["mb"]);
        let to = SearchFilters { created_to: Some(150), ..Default::default() };
        let hits = db.search_lexical("发布计划", &to, 10).unwrap();
        assert_eq!(hits.iter().map(|h| h.meeting_id.as_str()).collect::<Vec<_>>(), vec!["ma"]);
        drop(db);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn search_lexical_short_query_uses_like_fallback() {
        // <3 字查询 trigram 无从成串：宿主按 LIKE 兜底并自绘 snippet
        let root = temp_path("search_short");
        let _ = fs::remove_dir_all(&root);
        let mut s = MeetingSession::new("m1".into(), "项目".into(), "评审".into(), vec![], 100);
        s.phase = crate::meeting::Phase::Done;
        let dir = root.join("项目/20260911/20260911-100000");
        save_session_atomic(&dir, &s).unwrap();
        fs::write(dir.join("notes.md"), "会议决议通过，成本 ABC_50% 把控").unwrap();
        let db = DbStore::open(&root.join("history.sqlite3")).unwrap();
        db.rebuild_from_files(&root).unwrap();
        let hits = db.search_lexical("决议", &SearchFilters::default(), 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert!(hits[0].snippet.contains('[') && hits[0].snippet.contains("决议"));
        // LIKE 通配符转义：短查询中的 % 按字面匹配（不扩大匹配面）
        let hits = db.search_lexical("5%", &SearchFilters::default(), 10).unwrap();
        assert_eq!(hits.len(), 0, "% 不应作为通配符命中（正文无字面 5%）");
        // 空查询直接空结果
        assert!(db.search_lexical("   ", &SearchFilters::default(), 10).unwrap().is_empty());
        drop(db);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn search_fts_matches_body_column_only() {
        // Important#1 回归：MATCH 限定 body 列 + bm25 只按 body 权重。
        // ① 查询词出现在 kind/source_path（notes.md）时不得命中；
        // ② source_path 额外命中不得抬升 bm25 排名（排序只看 body 词频）。
        let root = temp_path("fts_body_only");
        let _ = fs::remove_dir_all(&root);
        let mut frequent = MeetingSession::new("mf".into(), "项目".into(), "评审".into(), vec![], 100);
        frequent.phase = crate::meeting::Phase::Done;
        let mut rare = MeetingSession::new("mr".into(), "项目".into(), "周会".into(), vec![], 200);
        rare.phase = crate::meeting::Phase::Done;
        // rare 的会话目录名含查询词（source_path 命中面），body 只命中一次；
        // frequent 的 body 命中两次，source_path 不含查询词
        let rare_dir = root.join("数据库方案/20260911/20260911-100000");
        let frequent_dir = root.join("普通目录/20260911/20260911-200000");
        save_session_atomic(&rare_dir, &rare).unwrap();
        save_session_atomic(&frequent_dir, &frequent).unwrap();
        fs::write(rare_dir.join("notes.md"), "数据库方案 已确认").unwrap();
        fs::write(frequent_dir.join("notes.md"), "数据库方案 数据库方案 通过").unwrap();
        let db = DbStore::open(&root.join("history.sqlite3")).unwrap();
        db.rebuild_from_files(&root).unwrap();
        // kind 列含 'notes' 且 source_path 含 'notes.md'——body 不含即不得命中
        let hits = db.search_lexical("notes.md", &SearchFilters::default(), 10).unwrap();
        assert!(hits.is_empty(), "kind/source_path 命中必须被排除: {hits:?}");
        // bm25 只按 body 权重：body 词频高的 mf 排前（mr 的 source_path 命中不得反超）
        let hits = db
            .search_lexical("数据库方案", &SearchFilters::default(), 10)
            .unwrap();
        assert_eq!(
            hits.iter().map(|h| h.meeting_id.as_str()).collect::<Vec<_>>(),
            vec!["mf", "mr"],
            "bm25 排序必须只按 body 词频: {hits:?}"
        );
        drop(db);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn search_fts_phrase_escapes_embedded_quotes() {
        // FTS 短语包裹：内嵌双引号按 FTS5 语法翻倍转义，查询词带引号仍能精确子串命中
        let root = temp_path("fts_quote");
        let _ = fs::remove_dir_all(&root);
        let mut s = MeetingSession::new("m1".into(), "项目".into(), "评审".into(), vec![], 100);
        s.phase = crate::meeting::Phase::Done;
        let dir = root.join("项目/20260911/20260911-100000");
        save_session_atomic(&dir, &s).unwrap();
        fs::write(dir.join("notes.md"), "他说\"好的\"然后确认发布").unwrap();
        let db = DbStore::open(&root.join("history.sqlite3")).unwrap();
        db.rebuild_from_files(&root).unwrap();
        let hits = db
            .search_lexical("他说\"好的", &SearchFilters::default(), 10)
            .unwrap();
        assert_eq!(hits.len(), 1, "内嵌引号查询应命中: {hits:?}");
        assert!(hits[0].snippet.contains('['));
        // 首尾均为引号的短语同样转义命中（转义破坏会直接报 FTS 语法错误）
        let hits = db
            .search_lexical("\"好的\"然后确认", &SearchFilters::default(), 10)
            .unwrap();
        assert_eq!(hits.len(), 1, "首尾引号短语应命中: {hits:?}");
        drop(db);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn search_like_escapes_underscore_and_backslash() {
        // LIKE 兜底转义：`_` 不作单字符通配、`\` 不作转义前缀/模式尾错误
        let root = temp_path("search_like_escape");
        let _ = fs::remove_dir_all(&root);
        let mut a = MeetingSession::new("ma".into(), "项目".into(), "会A".into(), vec![], 100);
        a.phase = crate::meeting::Phase::Done;
        let mut b = MeetingSession::new("mb".into(), "项目".into(), "会B".into(), vec![], 200);
        b.phase = crate::meeting::Phase::Done;
        let da = root.join("项目/20260911/20260911-100000");
        let db_dir = root.join("项目/20260911/20260911-200000");
        save_session_atomic(&da, &a).unwrap();
        save_session_atomic(&db_dir, &b).unwrap();
        fs::write(da.join("notes.md"), "预算 ABC_50 元").unwrap();
        fs::write(db_dir.join("notes.md"), "目录 C:\\docs 文件").unwrap();
        let db = DbStore::open(&root.join("history.sqlite3")).unwrap();
        db.rebuild_from_files(&root).unwrap();
        // `_` 转义后按字面匹配：只命中含下划线的正文（未转义则 `%_%` 匹配任意非空正文）
        let hits = db.search_lexical("_", &SearchFilters::default(), 10).unwrap();
        assert_eq!(
            hits.iter().map(|h| h.meeting_id.as_str()).collect::<Vec<_>>(),
            vec!["ma"],
            "`_` 必须按字面匹配: {hits:?}"
        );
        // `\` 转义后按字面匹配：只命中含反斜杠的正文（未转义则模式尾转义符直接报错）
        let hits = db.search_lexical("\\", &SearchFilters::default(), 10).unwrap();
        assert_eq!(
            hits.iter().map(|h| h.meeting_id.as_str()).collect::<Vec<_>>(),
            vec!["mb"],
            "`\\` 必须按字面匹配: {hits:?}"
        );
        // 两个正文均无字面 %，查询 % 不得命中
        assert!(db.search_lexical("%", &SearchFilters::default(), 10).unwrap().is_empty());
        drop(db);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn search_semantic_reports_capability_unavailable() {
        let root = temp_path("search_sem");
        let _ = fs::remove_dir_all(&root);
        let db = DbStore::open(&root.join("history.sqlite3")).unwrap();
        let error = db
            .search_semantic("任何查询", &SearchFilters::default(), 10)
            .unwrap_err();
        assert!(
            error.0.contains("CapabilityUnavailable"),
            "语义检索未启用必须显式报 CapabilityUnavailable: {error:?}"
        );
        drop(db);
        let _ = fs::remove_dir_all(root);
    }
    #[test]
    fn open_failure_leaves_no_database_product() {
        let root = temp_path("failed_open");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let parent = root.join("not-a-directory");
        fs::write(&parent, "x").unwrap();
        let path = parent.join("history.sqlite3");
        assert!(DbStore::open(&path).is_err());
        assert!(!path.exists());
        let _ = fs::remove_dir_all(root);
    }
    #[test]
    fn rebuild_from_files_is_idempotent() {
        let root = temp_path("rebuild");
        let _ = fs::remove_dir_all(&root);
        let dir = root.join("项目/20260911/20260911-100000");
        let mut s = MeetingSession::new(
            "20260911-100000".into(),
            "项目".into(),
            "周会".into(),
            vec!["张三".into()],
            1,
        );
        s.transcripts.push(TranscriptPara {
            seq: 1,
            speaker: "张三".into(),
            text: "确认发布计划".into(),
            t0: 0,
            t1: 10,
            ok: true,
        });
        save_session_atomic(&dir, &s).unwrap();
        let db = DbStore::open(&root.join("history.sqlite3")).unwrap();
        let a = db.rebuild_from_files(&root).unwrap();
        let b = db.rebuild_from_files(&root).unwrap();
        assert_eq!(
            a,
            IndexStats {
                meetings: 1,
                documents: 3, // 元数据 + notes + 1 段非空转写
                skipped: 0
            }
        );
        assert_eq!(a, b);
        let count = db
            .with_write(|c| {
                c.query_row("SELECT COUNT(*) FROM meetings", [], |r| r.get::<_, i64>(0))
                    .map_err(|e| e.to_string())
            })
            .unwrap();
        assert_eq!(count, 1);
        drop(db);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn migration_failure_preserves_existing_database() {
        let root = temp_path("migration_failure");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let path = root.join("history.sqlite3");
        let c = Connection::open(&path).unwrap();
        c.execute_batch("PRAGMA user_version=99;").unwrap();
        drop(c);
        assert!(DbStore::open(&path).is_err());
        assert!(path.is_file());
        let _ = fs::remove_dir_all(root);
    }
    #[test]
    fn with_write_configures_wal_and_busy_timeout() {
        let root = temp_path("pragmas");
        let _ = fs::remove_dir_all(&root);
        let db = DbStore::open(&root.join("history.sqlite3")).unwrap();
        let values = db
            .with_write(|c| {
                Ok((
                    c.query_row("PRAGMA journal_mode", [], |r| r.get::<_, String>(0))
                        .unwrap(),
                    c.query_row("PRAGMA busy_timeout", [], |r| r.get::<_, i64>(0))
                        .unwrap(),
                ))
            })
            .unwrap();
        assert_eq!(values, ("wal".into(), 5000));
        drop(db);
        let _ = fs::remove_dir_all(root);
    }
    #[test]
    fn with_write_rolls_back_callback_error() {
        let root = temp_path("rollback");
        let _ = fs::remove_dir_all(&root);
        let db = DbStore::open(&root.join("history.sqlite3")).unwrap();
        assert!(db.with_write(|c| { c.execute("INSERT INTO search_documents (kind,meeting_id,source_path,body) VALUES ('notes','rollback','x','body')",[]).map_err(|e|e.to_string())?; Err::<(), String>("failure".into()) }).is_err());
        let count = db
            .with_write(|c| {
                c.query_row(
                    "SELECT COUNT(*) FROM search_documents WHERE meeting_id='rollback'",
                    [],
                    |r| r.get::<_, i64>(0),
                )
                .map_err(|e| e.to_string())
            })
            .unwrap();
        assert_eq!(count, 0);
        drop(db);
        let _ = fs::remove_dir_all(root);
    }
    #[test]
    fn fts_tracks_update_and_delete() {
        let root = temp_path("fts_multi");
        let _ = fs::remove_dir_all(&root);
        let db = DbStore::open(&root.join("history.sqlite3")).unwrap();
        db.with_write(|c| { c.execute("INSERT INTO search_documents (kind,meeting_id,source_path,body) VALUES ('notes','m1','one','数据库设计评审')",[]).map_err(|e|e.to_string())?; c.execute("INSERT INTO search_documents (kind,meeting_id,source_path,body) VALUES ('notes','m2','two','其他内容归档')",[]).map_err(|e|e.to_string())?; Ok(()) }).unwrap();
        db.with_write(|c| {
            c.execute(
                "UPDATE search_documents SET body='全新设计文档' WHERE source_path='one'",
                [],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
        })
        .unwrap();
        let n=db.with_write(|c|c.query_row("SELECT COUNT(*) FROM search_documents_fts WHERE search_documents_fts MATCH '\"全新设计\"'",[],|r|r.get::<_,i64>(0)).map_err(|e|e.to_string())).unwrap();
        assert_eq!(n, 1);
        db.with_write(|c| {
            c.execute("DELETE FROM search_documents WHERE source_path='two'", [])
                .map(|_| ())
                .map_err(|e| e.to_string())
        })
        .unwrap();
        let n=db.with_write(|c|c.query_row("SELECT COUNT(*) FROM search_documents_fts WHERE search_documents_fts MATCH '\"其他内容\"'",[],|r|r.get::<_,i64>(0)).map_err(|e|e.to_string())).unwrap();
        assert_eq!(n, 0);
        drop(db);
        let _ = fs::remove_dir_all(root);
    }
    #[test]
    fn rebuild_scans_more_than_recovery_limit() {
        let root = temp_path("many");
        let _ = fs::remove_dir_all(&root);
        for n in 0..20 {
            let dir = root
                .join("项目")
                .join("20260911")
                .join(format!("20260911-{n:06}"));
            let s = MeetingSession::new(
                format!("20260911-{n:06}"),
                "项目".into(),
                format!("会议{n}"),
                vec![],
                n,
            );
            save_session_atomic(&dir, &s).unwrap();
        }
        let db = DbStore::open(&root.join("history.sqlite3")).unwrap();
        assert_eq!(db.rebuild_from_files(&root).unwrap().meetings, 20);
        drop(db);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn rebuild_rejects_conflicting_duplicate_ids_across_roots() {
        let base = temp_path("multi_root_conflict");
        let _ = fs::remove_dir_all(&base);
        let one = base.join("one");
        let two = base.join("two");
        let mut first = MeetingSession::new("same".into(), "P".into(), "one".into(), vec![], 1);
        first.phase = crate::meeting::Phase::Done;
        let mut second = first.clone();
        second.title = "two".into();
        save_session_atomic(&one.join("P/20260911/a"), &first).unwrap();
        save_session_atomic(&two.join("Q/20260910/b"), &second).unwrap();
        let db = DbStore::open(&base.join("history.sqlite3")).unwrap();
        let error = db.rebuild_from_roots(&[one, two]).unwrap_err();
        assert!(error.contains("same"));
        drop(db);
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn rebuild_deduplicates_identical_duplicate_ids_deterministically() {
        let base = temp_path("multi_root_identical");
        let _ = fs::remove_dir_all(&base);
        let one = base.join("one");
        let two = base.join("two");
        let session = MeetingSession::new("same".into(), "P".into(), "same".into(), vec![], 1);
        let one_dir = one.join("P/20260911/a");
        let two_dir = two.join("P/20260911/a");
        save_session_atomic(&one_dir, &session).unwrap();
        save_session_atomic(&two_dir, &session).unwrap();
        let db = DbStore::open(&base.join("history.sqlite3")).unwrap();
        assert_eq!(db.rebuild_from_roots(&[two.clone(), one.clone()]).unwrap().meetings, 1);
        let source = db.with_write(|c| {
            c.query_row("SELECT source_path FROM meetings WHERE id='same'", [], |row| row.get::<_, String>(0))
                .map_err(|e| e.to_string())
        }).unwrap();
        assert_eq!(
            crate::settings::storage_path_key(Path::new(&source)),
            crate::settings::storage_path_key(&one_dir)
        );
        drop(db);
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn rebuild_skips_corrupt_meeting_json_and_reports_it() {
        // 损坏会话不中断重建：跳过并计入报告，其余会话照常入索引
        let root = temp_path("corrupt_scan");
        let _ = fs::remove_dir_all(&root);
        let good_dir = root.join("项目/20260911/20260911-100000");
        let mut good = MeetingSession::new(
            "20260911-100000".into(),
            "项目".into(),
            "周会".into(),
            vec![],
            1,
        );
        good.phase = crate::meeting::Phase::Done;
        save_session_atomic(&good_dir, &good).unwrap();
        let bad_dir = root.join("项目/20260911/20260911-090000");
        fs::create_dir_all(&bad_dir).unwrap();
        fs::write(bad_dir.join("meeting.json"), b"{broken").unwrap();
        let db = DbStore::open(&root.join("history.sqlite3")).unwrap();
        let report = db.rebuild_from_files(&root).unwrap();
        assert_eq!(
            report,
            IndexStats {
                meetings: 1,
                documents: 2,
                skipped: 1
            }
        );
        let count = db
            .with_write(|c| {
                c.query_row("SELECT COUNT(*) FROM meetings", [], |r| r.get::<_, i64>(0))
                    .map_err(|e| e.to_string())
            })
            .unwrap();
        assert_eq!(count, 1);
        drop(db);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn index_meeting_from_files_imports_all_documents_idempotently() {
        let root = temp_path("index_one");
        let _ = fs::remove_dir_all(&root);
        let dir = root.join("项目/20260911/20260911-100000");
        let mut s = MeetingSession::new(
            "20260911-100000".into(),
            "项目".into(),
            "发布评审".into(),
            vec!["张三".into()],
            100,
        );
        s.transcripts.push(TranscriptPara {
            seq: 1,
            speaker: "张三".into(),
            text: "确认数据库方案".into(),
            t0: 0,
            t1: 30,
            ok: true,
        });
        s.transcripts.push(TranscriptPara {
            seq: 2,
            speaker: "李四".into(),
            text: "   ".into(),
            t0: 30,
            t1: 60,
            ok: false,
        });
        save_session_atomic(&dir, &s).unwrap();
        fs::write(dir.join("notes.md"), "笔记：确认发布计划").unwrap();
        fs::write(dir.join("minutes.md"), "# 纪要\n数据库方案通过").unwrap();
        let db = DbStore::open(&root.join("history.sqlite3")).unwrap();
        let stats = db.index_meeting_from_files(&root, &dir).unwrap();
        // 元数据 + notes + minutes + 1 段非空转写（空白转写段不入全文索引）
        assert_eq!(
            stats,
            IndexStats {
                meetings: 1,
                documents: 4,
                skipped: 0
            }
        );
        // 幂等：重复导入不重复建文档
        let again = db.index_meeting_from_files(&root, &dir).unwrap();
        assert_eq!(stats, again);
        let docs = db
            .with_write(|c| {
                c.query_row("SELECT COUNT(*) FROM search_documents", [], |r| {
                    r.get::<_, i64>(0)
                })
                .map_err(|e| e.to_string())
            })
            .unwrap();
        assert_eq!(docs, 4);
        // 转写命中带时间窗；纪要命中不带
        let hits = db
            .search_lexical("数据库方案", &SearchFilters::default(), 10)
            .unwrap();
        assert_eq!(hits.len(), 2, "转写段与纪要都应命中: {hits:?}");
        let transcript = hits.iter().find(|h| h.kind == "transcript").unwrap();
        assert_eq!((transcript.t0, transcript.t1), (Some(0), Some(30)));
        assert_eq!(transcript.meeting_id, "20260911-100000");
        assert_eq!(transcript.dir, dir.to_string_lossy());
        let minutes = hits.iter().find(|h| h.kind == "minutes").unwrap();
        assert_eq!((minutes.t0, minutes.t1), (None, None));
        // 标题命中走元数据文档
        let hits = db
            .search_lexical("发布评审", &SearchFilters::default(), 10)
            .unwrap();
        assert!(hits.iter().any(|h| h.kind == "meeting"));
        // 损坏会话单点导入显式报错（批量扫描才跳过）
        fs::write(dir.join("meeting.json"), b"{broken").unwrap();
        assert!(db.index_meeting_from_files(&root, &dir).is_err());
        drop(db);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn rebuild_resets_corrupt_fts_index_automatically() {
        let root = temp_path("fts_corrupt");
        let _ = fs::remove_dir_all(&root);
        let dir = root.join("项目/20260911/20260911-100000");
        let mut s = MeetingSession::new(
            "20260911-100000".into(),
            "项目".into(),
            "周会".into(),
            vec![],
            1,
        );
        s.phase = crate::meeting::Phase::Done;
        save_session_atomic(&dir, &s).unwrap();
        let db = DbStore::open(&root.join("history.sqlite3")).unwrap();
        db.rebuild_from_files(&root).unwrap();
        assert!(db.check_fts_integrity().is_ok());
        // 模拟索引损坏：旁路触发器直接摘除 FTS 行（内容表完好，索引缺失）
        db.with_write(|c| {
            c.execute("DELETE FROM search_documents_fts", [])
                .map(|_| ())
                .map_err(|e| e.to_string())
        })
        .unwrap();
        assert!(
            db.check_fts_integrity().is_err(),
            "索引缺行必须被完整性校验发现"
        );
        // 重建 = 全量重置 FTS 结构 + 重新导入，损坏自愈
        let report = db.rebuild_from_files(&root).unwrap();
        assert_eq!(report.meetings, 1);
        assert!(db.check_fts_integrity().is_ok());
        let hits = db
            .search_lexical("周会", &SearchFilters::default(), 10)
            .unwrap();
        assert!(!hits.is_empty());
        drop(db);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn memory_items_crud_is_versioned() {
        let root = temp_path("memory_items");
        let _ = fs::remove_dir_all(&root);
        let db = DbStore::open(&root.join("history.sqlite3")).unwrap();
        let item = MemoryItem {
            id: "k1".into(),
            meeting_id: Some("m1".into()),
            kind: "decision".into(),
            content: "v1".into(),
            created_unix: 5,
            revision: 0,
        };
        let stored = db.memory_put(&item, None).unwrap();
        assert_eq!(stored.revision, 1);
        // 二次新建拒绝（防覆盖已有键）
        assert!(db.memory_put(&item, None).is_err());
        // 乐观并发：版本不匹配拒绝写入
        let mut updated = stored.clone();
        updated.content = "v2".into();
        assert!(db.memory_put(&updated, Some(99)).is_err());
        let v2 = db.memory_put(&updated, Some(1)).unwrap();
        assert_eq!((v2.revision, v2.content.as_str()), (2, "v2"));
        // 状态接口：列表带版本，可按会话过滤
        let all = db.memory_list(None).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].revision, 2);
        assert_eq!(db.memory_list(Some("m1")).unwrap()[0].id, "k1");
        assert!(db.memory_list(Some("m2")).unwrap().is_empty());
        // 删除同样版本化：旧版本拒绝、当前版本成功、再删报不存在
        assert!(db.memory_delete("k1", 1).is_err());
        assert!(db.memory_delete("k1", 2).unwrap());
        assert!(!db.memory_delete("k1", 2).unwrap());
        assert!(db.memory_list(None).unwrap().is_empty());
        drop(db);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn rebuild_treats_missing_root_as_empty_but_rejects_unreadable_root() {
        let root = temp_path("scan_root");
        let _ = fs::remove_dir_all(&root);
        let db = DbStore::open(&root.join("history.sqlite3")).unwrap();
        let missing = root.join("does-not-exist");
        assert_eq!(
            db.rebuild_from_files(&missing).unwrap(),
            IndexStats {
                meetings: 0,
                documents: 0,
                skipped: 0
            }
        );
        let file_root = root.join("not-a-directory");
        fs::write(&file_root, b"x").unwrap();
        assert!(db.rebuild_from_files(&file_root).is_err());
        drop(db);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn meeting_settings_roundtrip_and_overwrite() {
        let root = temp_path("meeting_settings");
        let _ = fs::remove_dir_all(&root);
        let db = DbStore::open(&root.join("history.sqlite3")).unwrap();
        assert_eq!(db.settings_get("meeting").unwrap(), None);
        db.settings_put("meeting", r#"{"asrUrl":"https://a"}"#).unwrap();
        db.settings_put("meeting", r#"{"asrUrl":"https://b"}"#).unwrap();
        assert_eq!(
            db.settings_get("meeting").unwrap().as_deref(),
            Some(r#"{"asrUrl":"https://b"}"#)
        );
        assert_eq!(db.settings_get("missing").unwrap(), None);
        drop(db);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn participant_profiles_upsert_list_order_delete() {
        let root = temp_path("profiles");
        let _ = fs::remove_dir_all(&root);
        let db = DbStore::open(&root.join("history.sqlite3")).unwrap();
        db.profile_upsert("张三", "A局", "科长", "111").unwrap();
        db.profile_upsert("李四", "", "", "").unwrap();
        // 重名 upsert 覆盖 + 刷新排序
        db.profile_upsert("张三", "B局", "副科长", "222").unwrap();
        let list = db.profiles_list().unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "张三");
        assert_eq!(
            (list[0].organization.as_str(), list[0].title.as_str(), list[0].contact.as_str()),
            ("B局", "副科长", "222")
        );
        assert!(db.profile_delete("李四").unwrap());
        assert!(!db.profile_delete("李四").unwrap());
        assert_eq!(db.profiles_list().unwrap().len(), 1);
        drop(db);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn migration_v4_database_gains_settings_and_profile_tables() {
        let root = temp_path("v4_upgrade");
        let _ = fs::remove_dir_all(&root);
        // 构造 v4 库：先建到 v4 形状再手降 user_version 不便——直接开新库（v5 全量），
        // 手动 DROP v5 表并降版本模拟老库升级路径
        let db = DbStore::open(&root.join("history.sqlite3")).unwrap();
        drop(db);
        let connection = rusqlite::Connection::open(root.join("history.sqlite3")).unwrap();
        connection
            .execute_batch(
                "DROP TABLE meeting_settings; DROP TABLE participant_profiles; PRAGMA user_version=4;",
            )
            .unwrap();
        drop(connection);
        let db = DbStore::open(&root.join("history.sqlite3")).unwrap();
        db.profile_upsert("王五", "C厅", "", "").unwrap();
        assert_eq!(db.profiles_list().unwrap()[0].name, "王五");
        drop(db);
        let _ = fs::remove_dir_all(root);
    }
}

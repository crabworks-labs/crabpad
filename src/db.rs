//! Rebuildable SQLite index for meeting history.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rusqlite::{Connection, params};

fn scan_all_sessions(
    root: &Path,
) -> Result<Vec<(PathBuf, crate::meeting::MeetingSession)>, String> {
    let mut out = Vec::new();
    let projects = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(out),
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
                let value = crate::meeting::load_session(&session_path)
                    .map_err(|e| format!("读取会议会话失败 ({}): {e}", session_path.display()))?;
                out.push((session_path, value));
            }
        }
    }
    out.sort_by(|a, b| b.1.id.cmp(&a.1.id));
    Ok(out)
}

fn is_real_dir(entry: &std::fs::DirEntry) -> Result<bool, String> {
    let kind = entry
        .file_type()
        .map_err(|e| format!("读取目录项类型失败 ({}): {e}", entry.path().display()))?;
    Ok(kind.is_dir() && !kind.is_symlink())
}

pub(crate) const SCHEMA_VERSION: i32 = 3;

pub(crate) struct DbStore {
    path: PathBuf,
    connection: Mutex<Connection>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct RebuildReport {
    pub meetings: usize,
    pub transcript_paragraphs: usize,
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
            path: path.to_path_buf(),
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
    pub(crate) fn rebuild_from_files(&self, root: &Path) -> Result<RebuildReport, String> {
        self.rebuild_from_roots(&[root.to_path_buf()])
    }

    pub(crate) fn rebuild_from_roots(&self, roots: &[PathBuf]) -> Result<RebuildReport, String> {
        let mut ordered = roots.to_vec();
        ordered.sort_by_key(|root| crate::settings::storage_path_key(root));
        ordered.dedup_by(|a, b| {
            crate::settings::storage_path_key(a) == crate::settings::storage_path_key(b)
        });
        let mut by_id: std::collections::BTreeMap<
            String,
            (PathBuf, crate::meeting::MeetingSession),
        > = std::collections::BTreeMap::new();
        for root in ordered {
            for item in scan_all_sessions(&root)? {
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
            connection
                .execute_batch(
                    "DELETE FROM meeting_participants;
                 DELETE FROM transcript_paragraphs;
                 DELETE FROM search_documents;
                 DELETE FROM meetings;",
                )
                .map_err(|e| format!("清空数据库索引失败: {e}"))?;
            for (dir, session) in &sessions {
                upsert_session(connection, dir, session)?;
            }
            let paragraphs = sessions.iter().map(|(_, s)| s.transcripts.len()).sum();
            Ok(RebuildReport {
                meetings: sessions.len(),
                transcript_paragraphs: paragraphs,
            })
        })
    }

    pub(crate) fn sync_session(
        &self,
        dir: &Path,
        session: &crate::meeting::MeetingSession,
    ) -> Result<(), String> {
        self.with_write(|connection| upsert_session(connection, dir, session))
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

    #[allow(dead_code)]
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

fn upsert_session(
    connection: &Connection,
    dir: &Path,
    session: &crate::meeting::MeetingSession,
) -> Result<(), String> {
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
    Ok(())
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
    Ok(())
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
        assert_eq!(SCHEMA_VERSION, 3);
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
    fn fts5_supports_match_and_bm25_ranking() {
        let root = temp_path("fts");
        let _ = fs::remove_dir_all(&root);
        let db = DbStore::open(&root.join("history.sqlite3")).unwrap();
        let hit=db.with_write(|c| { c.execute("INSERT INTO search_documents (kind,meeting_id,source_path,body) VALUES ('notes','m1','one','会议 决议')",[]).map_err(|e|e.to_string())?; c.query_row("SELECT source_path FROM search_documents_fts WHERE search_documents_fts MATCH '决议' ORDER BY bm25(search_documents_fts) LIMIT 1",[],|r|r.get::<_,String>(0)).map_err(|e|e.to_string()) }).unwrap();
        assert_eq!(hit, "one");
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
            RebuildReport {
                meetings: 1,
                transcript_paragraphs: 1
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
        db.with_write(|c| { c.execute("INSERT INTO search_documents (kind,meeting_id,source_path,body) VALUES ('notes','m1','one','决议')",[]).map_err(|e|e.to_string())?; c.execute("INSERT INTO search_documents (kind,meeting_id,source_path,body) VALUES ('notes','m2','two','其他')",[]).map_err(|e|e.to_string())?; Ok(()) }).unwrap();
        db.with_write(|c| {
            c.execute(
                "UPDATE search_documents SET body='更新后' WHERE source_path='one'",
                [],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
        })
        .unwrap();
        let n=db.with_write(|c|c.query_row("SELECT COUNT(*) FROM search_documents_fts WHERE search_documents_fts MATCH '更新后'",[],|r|r.get::<_,i64>(0)).map_err(|e|e.to_string())).unwrap();
        assert_eq!(n, 1);
        db.with_write(|c| {
            c.execute("DELETE FROM search_documents WHERE source_path='two'", [])
                .map(|_| ())
                .map_err(|e| e.to_string())
        })
        .unwrap();
        let n=db.with_write(|c|c.query_row("SELECT COUNT(*) FROM search_documents_fts WHERE search_documents_fts MATCH '其他'",[],|r|r.get::<_,i64>(0)).map_err(|e|e.to_string())).unwrap();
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
    fn rebuild_rejects_corrupt_session_without_destroying_existing_index() {
        let root = temp_path("corrupt_scan");
        let _ = fs::remove_dir_all(&root);
        let db = DbStore::open(&root.join("history.sqlite3")).unwrap();
        db.with_write(|c| { c.execute("INSERT INTO meetings (id,project,title,phase,started_unix,source_path) VALUES ('old','p','old','done',1,'old')", []).map(|_| ()).map_err(|e| e.to_string()) }).unwrap();
        let dir = root.join("项目/20260911/20260911-100000");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("meeting.json"), b"{broken").unwrap();
        let error = db.rebuild_from_files(&root).unwrap_err();
        assert!(error.contains("meeting.json"));
        let count = db
            .with_write(|c| {
                c.query_row("SELECT COUNT(*) FROM meetings WHERE id='old'", [], |r| {
                    r.get::<_, i64>(0)
                })
                .map_err(|e| e.to_string())
            })
            .unwrap();
        assert_eq!(count, 1);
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
            RebuildReport {
                meetings: 0,
                transcript_paragraphs: 0
            }
        );
        let file_root = root.join("not-a-directory");
        fs::write(&file_root, b"x").unwrap();
        assert!(db.rebuild_from_files(&file_root).is_err());
        drop(db);
        let _ = fs::remove_dir_all(root);
    }
}

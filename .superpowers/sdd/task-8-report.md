# Task 8 报告：集成验证、依赖审查与文档收口

**日期：** 2026-09-12  
**分支：** feature/meeting-history-sqlite（Task 1-7 后收口）

## 1. 构建与测试验证

| 检查 | 命令 | 结果 |
|---|---|---|
| 格式化 | `cargo fmt --check` | **跳过**：仓库无此惯例（fmt diff 遍布全仓所有模块，含本分支未触碰的 lang.rs/plugins.rs/host.rs/webhost 等），不做全仓格式化 |
| 编译 | `cargo check --bin crabpad --offline` | 通过，**零警告**（清理后复验） |
| Rust 单测 | `cargo test --bin crabpad --offline` | **265 passed; 0 failed**（与基线一致） |
| 前端单测 | `cd ui && npm test`（`node --test`） | **21 passed; 0 failed**；package.json 原缺 `test` 脚本，本次补上 `"test": "node --test"`（注：`node --test tests/` 目录参数形式在 Windows Node 22 下异常，故用默认发现模式） |
| 前端构建 | `cd ui && npm run build`（vue-tsc + vite） | 通过，89 modules，dist 产物正常生成 |
| release 构建 | `cargo build --offline --release --bin crabpad` | 通过；产物 `target\release\crabpad.exe`（12,167,168 字节，sha256 `f1de4a890cbf6a450288eba1b7c4ee3462ffa3ede58fda7415772b4c86ac5679`） |
| dist 不入库 | `git check-ignore -v ui/dist` + `git ls-files ui/dist` | `.gitignore:7 **/*/dist` 命中；零跟踪、零 force-add；`git log main..HEAD -- ui/dist` 为空 |

## 2. 单文件 EXE 无外部 SQLite DLL 证明

`objdump -p target/release/crabpad.exe` 导入表仅含系统 DLL（KERNEL32/USER32/ADVAPI32/SHELL32/SHLWAPI/ole32/combase/dwmapi/gdi32/psapi/ws2_32/bcrypt*/ntdll/api-ms-win-*）与 `VCRUNTIME140.dll`。**无 sqlite3.dll / 无任何第三方运行时 DLL**——`rusqlite` 走 `bundled` feature，SQLite 以 C 源码静态编译进 EXE（`libsqlite3-sys` 构建 `sqlite3.c`）。

## 3. 依赖许可证清单（SQLite 链路）

**直接依赖（本分支新增）：**

| crate | 版本 | 许可证 | 说明 |
|---|---|---|---|
| rusqlite | 0.32.1 | MIT | SQLite Rust 绑定；feature `bundled`（default-features=false） |
| libsqlite3-sys | 0.30.1 | MIT | bundled SQLite 3.46.0 源码静态编译，FTS5 启用 |

**传递依赖（rusqlite 引入）：**

| crate | 版本 | 许可证 |
|---|---|---|
| bitflags | 2.13.1 | MIT OR Apache-2.0 |
| fallible-iterator | 0.3.0 | MIT OR Apache-2.0 |
| fallible-streaming-iterator | 0.1.9 | MIT OR Apache-2.0 |
| hashlink | 0.9.1 | MIT OR Apache-2.0 |
| hashbrown | 0.14.5 | MIT OR Apache-2.0 |
| smallvec | 1.15.2 | MIT OR Apache-2.0 |
| libsqlite3-sys 构建依赖：cc / pkg-config / vcpkg | — | MIT/Apache（构建期，不进产物） |

**SQLite 本体：Public Domain**（sqlite3.c/h 随 libsqlite3-sys bundled 分发，无署名要求，无 copyleft 义务）。

**非 SQLite 相关既有依赖抽查：** ureq 2.12.1 = MIT OR Apache-2.0。sqlite-vec **未引入**（规格 DB-2 预留；`search_semantic` 显式 `CapabilityUnavailable`，前端 lexical 降级，未把未引入能力写成已支持）。

## 4. 集成冒烟——离线自动化覆盖核对

| 冒烟项 | 自动化测试（全部通过） |
|---|---|
| 草稿创建/保存/保存并开始 | Rust: `draft_host_decisions_do_not_activate_audio_and_validate_start_identity`、`draft_rejects_non_start_transitions_and_recording_pipeline`、`draft_start_preserves_creation_time_and_sets_start_time`；UI: `Task 5 draft creation supports save and save-and-start while errors retain form data` |
| 重启后打开草稿/开始 | Rust: `find_session_by_id_is_not_limited_to_recovery_window`、`save_load_session_roundtrip_atomic`、`db::rebuild_from_files_is_idempotent`；UI: `Task 5 opens and starts a draft and uses real recording metadata for playback` |
| 参会人历史选择/编辑/兼容 | Rust: `participant_profiles_read_legacy_and_object_arrays`、`db::sync_session_upserts_full_metadata_and_replaces_participants`、`db::migration_adds_profile_and_creation_columns_to_v1_database`；UI: `Task 5 participant profiles search, select, edit, tooltip and persist by name` |
| 项目树两级 + 倒序 | UI: `Task 5 groups meetings by project and sorts each project newest first`（store.ts 按项目分组、组内/组间按 createdAt 倒序）；Rust: `db::search_lexical_filters_by_project_and_time` |
| 路径多源迁移 | Rust: `migration_merges_distinct_meetings_and_deletes_verified_source`、`migration_rejects_same_or_nested_roots_and_deduplicates_sources`、`migration_global_meeting_id_collision_is_checked_across_relative_paths`、`migration_accepts_identical_existing_meeting_without_overwrite`、`db::rebuild_rejects_conflicting_duplicate_ids_across_roots` |
| 迁移失败重试/回滚 | Rust: `migration_retry_recovers_deterministic_tombstone_before_deciding_source_is_missing`、`migration_delete_failure_restores_source_or_retains_discoverable_tombstone`、`migration_is_source_transactional_across_commit_and_delete_failures`、`migration_preserves_source_on_conflicting_id_or_invalid_entry`、`migration_reports_rollback_failure_and_keeps_recoverable_stage`、`missing_migration_source_is_completed_not_retryable`、`db::migration_failure_preserves_existing_database`；UI: `meeting storage migration protocol validates, sends, and stores retry state` |
| FTS 搜索 | Rust: `fts5_uses_trigram_and_matches_cjk_substrings`、`fts_tracks_update_and_delete`、`search_fts_matches_body_column_only`、`search_fts_phrase_escapes_embedded_quotes`、`search_lexical_matches_with_snippet_and_bm25_ranking`、`search_lexical_short_query_uses_like_fallback`、`search_like_escapes_underscore_and_backslash`、`rebuild_resets_corrupt_fts_index_automatically`；UI: `Task 6 meeting search protocol validates result payloads and mirrors the request`、`Task 6 local fallback scans history...` |
| semantic 降级 | Rust: `db::search_semantic_reports_capability_unavailable`；UI: `Task 6 semantic and hybrid modes degrade explicitly without faking vector results`、`Task 6 lexical search degrades to local scan when the host search stays silent` |

## 5. 残留扫描与清理（本次代码改动）

**bridge 前后端消息镜像（一次性脚本比对）：** `ui/src/bridge/client.ts` 发送的 68 种 `t` 全部能被 `src/bridge.rs parse_inbound` 解析（`replaceInFiles` 走 `"searchInFiles" | "replaceInFiles"` 多臂 match，初提取漏报已人工确认）；Rust 67 个入站命令全部在 protocol.ts 有对应 `*Message` 类型。镜像完整。

**participants 类型残留：** 无。草稿/更新走 `Vec<Participant>`（对象档案），`meetingStart` 保持 `string[]`（M1 协议既有形态，两侧镜像一致），旧 JSON 读取经 `Participant::from_json` 兼容转换——均为设计内行为，非残留。

**重复分组逻辑：** 无重复。项目分组/倒序仅存在于前端 `ui/src/meeting/store.ts`（74-75 行）；宿主侧只提供按时间倒序的扁平列表。

**已清理死代码/过时标注：**

1. `src/bridge.rs`：移除 `outbound_mem_info`/`outbound_mem_release` 上过时的 `#[allow(dead_code)] // Task 3 main.rs 分发接线后移除`——两函数实际已在 `main.rs:2118/2133` 接线。
2. `src/meeting.rs`：移除 `Phase::Idle`、`Phase::from_str`、`MeetingSession::from_json`、`chunk_name`、`load_session` 上 5 处过时 `#[allow(dead_code)]`（注释均明言「接线后移除」，现均已接线消费）。
3. `src/meeting.rs`：删除 `find_recoverable`（单根包装函数；本分支重构为多根 `find_sessions_in_roots` 后宿主不再调用），其 2 个测试改调 `find_sessions_in_roots(&[root], true)`，语义（active 过滤/最新优先/有界截断）保持被测。
4. `src/db.rs`：删除从未被调用的 `DbStore::path()` 访问器及随之失去唯一读者的 `path: PathBuf` 字段。

**保留的预留接口（非死代码，规格明确范围控制）：** `db.rs` 的 `search_semantic`/`CapabilityUnavailable`/`MemoryItem`/`memory_put`/`memory_delete`/`memory_list`/`index_meeting_from_files` 带「Task 7 契约接口」注释保留；`meeting.rs` 的 `MeetingEv::Start` 状态机臂为预留分支。均测试消费且有注释说明。

## 6. 文档更新

- `docs/superpowers/specs/2026-09-11-meeting-history-draft-participants-migration-design.md`：状态行改为「已实施」，文末追加「附录：实现状态注记」（DB-1 落地、sqlite-vec 未引入、participants 兼容策略、依赖锁定版本）。
- `docs/architecture/`：仓库无此目录（架构文档未维护），按 brief 的条件性要求跳过 `meeting-index-and-memory.md`。
- README 未提及依赖清单，无需改动。

## 7. 留待用户手动真机验证（无法离线自动化）

1. GUI 全流程真机冒烟：新建草稿弹窗（保存/保存并开始）、会议历史两级树展开、参会人悬浮详情 tooltip、会议重命名/归档后的列表即时刷新；
2. 设置面板改存储目录后，多源迁移横幅→确认→旧目录清空→新目录就位的端到端交互；
3. 真实 ASR/LLM 配置下的录音→转写→FTS 搜索中文/英文片段召回质量与性能（规格 §7.6 要求的真实语料测量）；
4. 单文件 EXE 在无开发环境机器上的安装运行（Inno Setup 安装包未在本任务重建）。

---

# 最终审查收口修复（追加）

**日期：** 2026-09-11　**范围：** 仅三项审查意见，无其他改动

## 修复 1（P1）：迁移前释放 MEETING_DB 连接 + portable 迁移成功后重开索引

- `src/main.rs`：新增 `migrate_meeting_roots_releasing_db(sources, target)`——统一入口先置空
  `MEETING_DB`（释放源根 `history.sqlite3` 打开连接；Windows 下未关闭句柄阻止源目录
  重命名/删除），再调 `meeting::migrate_meeting_roots`。两个迁移入口改走此函数：
  - `flow_meeting_storage_migrate`：目标重开逻辑**维持原样**（open → rebuild_from_roots →
    替换 MEETING_DB，失败追加进 report）；
  - `flow_portable_set`：迁移成功（无 failed 源）后在新目标根 `target_meetings\history.sqlite3`
    重开索引并替换 MEETING_DB（参照 3115-3117 既有写法）；重开/重建失败仅 `webhost::diag`
    留痕降级不否定已完成的文件迁移（索引属可重建加速层，`ensure_meeting_db` 兜底）。
- 回归测试 `tests::meeting_migration_deletes_source_root_despite_globally_open_db_connection`：
  源根内建会话文件 + `DbStore::open` 指向源根 `history.sqlite3` 并置入 `MEETING_DB`
  （模拟启动期持连接），调 `migrate_meeting_roots_releasing_db`，断言源根被删除且连接保持释放。
  **有效性实证**：临时注释放发行后该测试 FAILED（源根残留），恢复后通过。

## 修复 2（P2.3）：handleCreateResult 归零事件 seq 水位

- `ui/src/meeting/store.ts` `handleCreateResult` 成功分支加 `this.seqLast = 0`（与
  `handleStartResult` 对齐）：防止上一会话残留的高 seq 水位丢弃新会话早期事件（如草稿
  stateChanged/transcript 晚于建会回包到达）。带注释说明动机。
- 测试：`ui/tests/meeting-m3.test.mjs`「Task 5 draft creation」用例扩展——置 `seqLast = 9`
  模拟残留水位 → `handleCreateResult` 后断言归零，且 seq:1 的新会话事件不被丢弃（transcripts
  落 1 段）。

## 修复 3（P3.4）：删除无调用方的 sendMeetingStart

- `ui/src/bridge/client.ts`：删除唯一无调用方的 `sendMeetingStart` 导出（建会语义已由
  `sendMeetingCreateDraft`/`sendMeetingStartDraft` 承接）。`protocol.ts` 的
  `MeetingStartMessage` 入站类型与 Rust 桥镜像**不动**（协议镜像完整性保持）。

## 验证（全部离线本机）

| 检查 | 结果 |
|---|---|
| `cargo test --bin crabpad --offline` | **266 passed; 0 failed**（265 基线 + 1 新回归） |
| `cargo check --bin crabpad --offline` | 通过，代码零警告 |
| `cd ui && npm test`（node --test） | **21 passed; 0 failed** |
| `cd ui && npm run build`（vue-tsc + vite） | 通过（89 modules，dist 已重建） |

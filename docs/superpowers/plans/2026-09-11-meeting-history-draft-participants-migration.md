# 会议历史、草稿会议、参会人档案与 SQLite 检索 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 将会议历史升级为项目分组树，支持草稿保存、完整参会人档案和安全目录迁移，并引入 SQLite + FTS5 作为可重建的本地索引，为后续向量检索和大模型记忆预留稳定接口。

**Architecture:** 会议目录中的 `meeting.json`、笔记、纪要、转写和录音仍是权威事实源；Rust 宿主通过单一数据库写入层维护位于会议存储根下 `.crabpad/index.db` 的结构化索引和 FTS5 索引。前端通过镜像桥协议访问会议和检索能力，不直接访问文件或数据库。SQLite 采用 bundled 编译，向量索引本轮不引入，embedding/memory 表仅保存未来任务元数据和能力降级状态。

**Tech Stack:** Rust stable/MSVC、`rusqlite` bundled SQLite、SQLite FTS5、现有 Rust bridge、Vue 3 + TypeScript + Pinia、现有 Node 前端测试和 Rust 单元测试。

## Global Constraints

- 新增 crate 依赖已获用户明确同意，但必须锁定版本并验证 Cargo offline、Windows MSVC 和 release 单文件构建。
- `meeting.json` 与会议文件是事实源，SQLite、FTS5 和未来向量索引均可重建，不得替代原始文件。
- SQLite 写入集中在 Rust 宿主单写者路径；UI、录音线程和 ASR worker 不直接共享连接。
- `rusqlite` 使用 bundled/bundled-windows 路线，启用 FTS5；不得依赖运行时系统 SQLite DLL。
- 本轮不引入 `sqlite-vec`、LanceDB、sqlite-vss、DuckDB 或服务型向量数据库；保留 `embedding_items`/`memory_items` schema 和 lexical 降级接口。
- bridge 入站/出站白名单必须在 `src/bridge.rs` 与 `ui/src/bridge/protocol.ts` 中严格镜像；未知消息继续忽略。
- 迁移采用复制、校验、成功后删除源目录；任何失败保留源数据并返回结构化错误。
- 改动应整段替换高耦合旧逻辑，避免长期保留重复状态和死代码；每个任务先写失败测试再实现。
- 前端改动后执行 `cd ui && npm run build`，再执行 Rust offline 检查和测试。

---

### Task 1: 锁定 SQLite 依赖与数据库边界

**Files:**
- Modify: `Cargo.toml`
- Modify: `Cargo.lock`
- Create: `src/db.rs`
- Modify: `src/main.rs`
- Test: `src/db.rs` inline tests

**Interfaces:**
- Produces `DbStore::open(path: &Path) -> Result<DbStore, String>`。
- Produces `DbStore::with_write<T>(&self, f: impl FnOnce(&Connection) -> Result<T, String>) -> Result<T, String>`，内部建立 WAL、busy timeout 和 schema migration。
- Produces `DbStore::rebuild_from_files(root: &Path) -> Result<RebuildReport, String>`。
- Exposes schema version and FTS5 capability checks；不暴露裸 `Connection` 给 UI 或后台线程。

- [ ] **Step 1: 写失败测试**：覆盖打开数据库创建目录、`PRAGMA user_version` 递增 migration、FTS5 `MATCH`/`bm25`、连接失败不生成半成品、重建可重复执行。
- [ ] **Step 2: 运行 `cargo test --bin crabpad db::`**，确认新增类型/表/feature 尚不存在而失败。
- [ ] **Step 3: 在 `Cargo.toml` 加入锁定版本的 `rusqlite`，使用 `default-features = false` 与 bundled Windows feature；运行 `cargo check --offline`，若缓存缺失先报告具体缺失 crate，不绕过 offline。
- [ ] **Step 4: 实现 `db.rs`：schema migration 包在事务中；表包括 `meetings`、`meeting_participants`、`transcript_paragraphs`、`search_documents`、`search_documents_fts`、`embedding_items`、`memory_items`；FTS5 使用外部内容或事务同步方案，写入失败回滚。
- [ ] **Step 5: 在宿主启动时按当前会议存储根打开索引；数据库不可用时记录诊断并降级为现有文件扫描，不阻塞编辑器启动。
- [ ] **Step 6: 运行该任务的 Rust 测试和 `cargo check --offline`，确认零 warning。
- [ ] **Step 7: 提交 `feat: add sqlite index foundation`。

### Task 2: 会议领域模型支持草稿与参会人档案

**Files:**
- Modify: `src/meeting.rs`
- Test: `src/meeting.rs` inline tests
- Modify: `ui/src/bridge/protocol.ts`
- Modify: `ui/src/bridge/client.ts`
- Test: `ui/tests/meeting-m3.test.mjs`

**Interfaces:**
- `Participant { name, organization, title, contact }`，含旧 `string` 兼容反序列化。
- `Phase::Draft`，允许 `Draft -> Recording`，禁止草稿触发采集/ASR。
- `MeetingSession::create_draft(...)`、`start_draft(...)`、`unique_session_dir(...)`。
- `MeetingOpenResultMessage` 增加 participants、createdAt、recordings；list summary 增加 draft 和 createdAt。

- [ ] **Step 1: 写旧 participants 字符串数组、对象数组、draft 状态、同秒目录唯一性和非法状态转移的失败测试。
- [ ] **Step 2: 运行 Rust meeting 测试与前端协议测试，确认失败。
- [ ] **Step 3: 实现 serde 兼容层、`Draft` 状态和稳定唯一目录名；不改变既有 recording/paused/stopping/done/cancelled 的序列化含义。
- [ ] **Step 4: 更新 TypeScript 镜像、客户端 payload 和解析校验；旧 host 回包缺少新增字段时使用空数组/默认值。
- [ ] **Step 5: 运行 Rust 与 Node 定向测试并提交 `feat: support draft meetings and participant profiles`。

### Task 3: 宿主草稿创建、启动、打开与索引同步

**Files:**
- Modify: `src/bridge.rs`
- Modify: `src/main.rs`
- Modify: `src/db.rs`
- Test: `src/bridge.rs` tests
- Test: `src/main.rs` focused tests/helpers if existing test boundary permits

**Interfaces:**
- `meetingCreateDraft{project,title,participants}` → `meetingCreateResult{meetingId,dir,phase}`。
- `meetingStartDraft{meetingId}` → existing start/action result；仅此路径启动计时、录音和 ASR。
- `meetingUpdateParticipants{meetingId,participants}` → action result。
- Existing list/open/status replies include complete participant and recording metadata.

- [ ] **Step 1: 为入站解析、白名单、字段长度、空主题和 draft-only no-recording 写失败测试。
- [ ] **Step 2: 运行 bridge/main 定向测试确认失败。
- [ ] **Step 3: 实现创建草稿流程：分配目录、写 `meeting.json`、更新 SQLite meeting/participant rows，但不调用 `meetingRecordOn`。
- [ ] **Step 4: 实现从 draft 启动流程并复用既有管线；打开会议回填 participants、createdAt、录音片段；修复 rename 写入 new_dir、archive 更新全局状态并停止管线。
- [ ] **Step 5: 对历史会议列表建立/刷新 SQLite 索引；索引失败不影响文件列表。
- [ ] **Step 6: 运行 Rust 全套 `cargo test --bin crabpad --offline`，提交 `feat: wire draft meeting host flows`。

### Task 4: 会议目录历史与安全迁移

**Files:**
- Modify: `src/settings.rs`
- Modify: `src/meeting.rs`
- Modify: `src/bridge.rs`
- Modify: `src/main.rs`
- Test: `src/settings.rs` tests
- Test: `src/meeting.rs` tests
- Test: `src/bridge.rs` tests

**Interfaces:**
- Settings 新增 `meetingStorageHistory: Vec<String>`，保存旧默认路径、变更前当前路径和历史自定义路径，规范化去重。
- `migrate_meeting_roots(sources: &[PathBuf], target: &Path) -> MigrationReport`：每个 source 独立返回 copied/verified/deleted/error。
- 新增 `meetingStorageMigrate` bridge 命令，返回逐源结果和 retryable 标志。

- [ ] **Step 1: 写测试覆盖默认目录、自定义目录、多源去重、源/目标相等或嵌套拒绝、同名会议合并、复制中断源保留、校验后删除。
- [ ] **Step 2: 运行 settings/meeting/bridge 测试确认失败。
- [ ] **Step 3: 实现路径历史记录和保存时迁移触发；迁移仅处理会议树，拒绝 symlink/reparse、目录越界和目标覆盖已有不同 meetingId。
- [ ] **Step 4: 实现复制到临时目录、文件清单/大小/hash 校验、目标合并和成功后删除源；失败报告不吞错。
- [ ] **Step 5: 迁移后重建目标 SQLite 索引，源目录保留时继续加入多源扫描；更新便携模式迁移覆盖会议目录和历史路径记录。
- [ ] **Step 6: 运行 Rust 全套测试并提交 `feat: migrate meeting storage safely`。

### Task 5: 前端新建会议弹窗与参会人历史档案

**Files:**
- Modify: `ui/src/meeting/store.ts`
- Modify: `ui/src/stores/settings.ts`
- Modify: `ui/src/components/MeetingHome.vue`
- Create or modify: `ui/src/components/MeetingCreateDialog.vue`
- Modify: `ui/src/components/MeetingMode.vue`
- Modify: `ui/src/components/TranscriptStream.vue`
- Test: `ui/tests/meeting-m3.test.mjs`

**Interfaces:**
- Store exposes `createDraft`, `startDraft`, `saveParticipants`, `participantHistory`, `openCreateDialog`/close state。
- Participant profile uses `{name, organization, title, contact}` and chips render only `name` with title/tooltip text.
- MeetingHome renders `project -> meetings` two-level tree, meetings sorted by `createdAt` descending。

- [ ] **Step 1: 写 Node 测试覆盖两级分组、draft 操作、参会人搜索选择、四字段修改、姓名显示/完整 tooltip、保存与保存并开始。
- [ ] **Step 2: 运行 `cd ui && npm test -- meeting-m3` 确认失败。
- [ ] **Step 3: 抽出独立弹窗组件，按钮分别发送 create draft 和 create+start；取消不产生 bridge 请求；表单错误保留输入。
- [ ] **Step 4: 将历史姓名 datalist 改为可点击历史档案面板；支持搜索、完整带入、四字段编辑、同名覆盖和持久化。
- [ ] **Step 5: 将首页列表改为项目折叠节点和会议行；草稿显示未开始/开始会议；完成、恢复和归档入口保持既有语义。
- [ ] **Step 6: 打开历史会议回填 participants/recordings；修正录音片段定位优先使用真实 chunk metadata，不再只用 `floor(t0/30)`。
- [ ] **Step 7: 运行 Node 测试、`npm run build`，提交 `feat: add meeting draft dialog and participant picker`。

### Task 6: 前端设置迁移结果与 SQLite 检索 UI 接口

**Files:**
- Modify: `ui/src/bridge/protocol.ts`
- Modify: `ui/src/bridge/client.ts`
- Modify: `ui/src/stores/settings.ts`
- Modify: `ui/src/components/SettingsDialog.vue`
- Modify: `ui/src/meeting/store.ts`
- Test: `ui/tests/meeting-m3.test.mjs`

**Interfaces:**
- Settings 显示当前会议目录、历史源目录数量、最近迁移结果和失败重试。
- 新增 `meetingSearch{query,mode,project,limit}`；回包统一为 `{mode,items,degraded,error?}`。
- mode=`lexical` 本轮实现；semantic/hybrid 明确返回能力未启用并降级 lexical，不伪造向量结果。

- [ ] **Step 1: 写协议和 UI 状态测试，覆盖迁移成功/失败显示及 semantic 降级。
- [ ] **Step 2: 运行 Node 定向测试确认失败。
- [ ] **Step 3: 实现设置界面的历史路径摘要、逐源失败原因和重试按钮；保存路径时显示迁移进度/结果。
- [ ] **Step 4: 实现会议搜索 store 接口，结果携带 meetingId、project、title、kind、snippet、createdAt、t0/t1 和 dir。
- [ ] **Step 5: 在会议历史界面增加可选搜索入口，默认 lexical；无数据库时回退现有文件扫描/简单匹配。
- [ ] **Step 6: 运行前端测试和 `npm run build`，提交 `feat: expose meeting search and migration results`。

### Task 7: 文件扫描导入、FTS 同步与未来 memory 接口

**Files:**
- Modify: `src/db.rs`
- Modify: `src/meeting.rs`
- Modify: `src/main.rs`
- Modify: `src/bridge.rs`
- Test: `src/db.rs` tests
- Test: `src/bridge.rs` tests

**Interfaces:**
- `index_meeting_from_files(root, session_dir) -> Result<IndexStats, String>` 幂等导入 meeting.json/notes/minutes/transcripts。
- `search_lexical(query, filters) -> Result<Vec<SearchItem>, String>` 使用 FTS5 + metadata filter。
- `search_semantic` 暂返回 `CapabilityUnavailable`，不执行假向量检索。
- `memory_items` 仅提供版本化 CRUD/状态接口，不生成 embedding。

- [ ] **Step 1: 写真实文件树导入、重复导入不重复、FTS snippet/highlight、项目/时间过滤和损坏 meeting.json 跳过保留报告的失败测试。
- [ ] **Step 2: 运行定向 Rust 测试确认失败。
- [ ] **Step 3: 实现扫描导入和索引重建；中文采用已验证 tokenizer 策略，先以 trigram/应用预分词之一固定并记录测试结果，不宣称默认 tokenizer 支持中文分词。
- [ ] **Step 4: 实现 `meetingSearch` bridge 与 `memory_items` 最小宿主 API；索引损坏时自动重建，原文件扫描仍可用。
- [ ] **Step 5: 运行 Rust 全套测试、验证 lexical/semantic 降级和数据库重建。
- [ ] **Step 6: 提交 `feat: add rebuildable meeting full text index`。

### Task 8: 集成验证、依赖审查与文档收口

**Files:**
- Modify: `docs/superpowers/specs/2026-09-11-meeting-history-draft-participants-migration-design.md`
- Create: `docs/architecture/meeting-index-and-memory.md` if architecture documentation is maintained
- Modify: `README.md` or release docs only if current docs mention dependency list
- Test/Artifacts: `ui/dist/` local only, never force-add

- [ ] **Step 1: 运行 `cargo fmt --check`、`cargo check --bin crabpad --offline`、`cargo test --bin crabpad --offline`。
- [ ] **Step 2: 运行 `cd ui && npm test` 与 `npm run build`，确认 dist 仍被忽略且未被 force-add。
- [ ] **Step 3: 运行 `cargo build --offline --release`，确认单文件 EXE 不依赖外部 SQLite DLL。
- [ ] **Step 4: 做集成冒烟：新建保存草稿、重启打开、单独开始、参会人历史选择与悬浮详情、项目树倒序、路径多源迁移、迁移失败重试、FTS 搜索和 semantic lexical 降级。
- [ ] **Step 5: 扫描残留旧接口/旧 participants string-only 类型/重复列表分组逻辑，清理死代码并确认 bridge 前后端消息镜像。
- [ ] **Step 6: 生成依赖许可证清单，记录 SQLite Public Domain 和 `rusqlite`/传递依赖实际版本信息；不把未引入的 sqlite-vec 写成已支持能力。
- [ ] **Step 7: 提交 `chore: verify meeting storage and sqlite integration`。

## Self-review checklist

- **规格覆盖：** 项目两级历史树、草稿保存/开始、参会人档案与兼容、路径历史与安全迁移、重命名/归档一致性、SQLite + FTS5、未来 embedding/memory 接口、备份降级和测试均有任务覆盖。
- **范围控制：** 本轮只实现 SQLite + FTS5；`sqlite-vec`、LanceDB、USearch 等仅保留接口和 schema，符合用户“增加 SQLite”同时避免不稳定向量依赖。
- **兼容性：** 旧 `participants: string[]`、旧会议状态和无数据库环境均有明确降级路径。
- **一致性：** `DbStore` 是唯一 SQLite 边界；后续任务只使用其接口，不让 UI/采集线程直接持有连接。
- **发布风险：** 依赖版本、offline/MSVC、许可证和单文件验证均在 Task 1/8 明确列出。

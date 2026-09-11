# Task 7 Report — 文件扫描导入、FTS 同步与未来 memory 接口

## Status

Done. 宿主检索链路补齐 Task 6 欠账（`meetingSearch` 白名单镜像 + FTS5 lexical 实现），
`index_meeting_from_files` 幂等导入、`search_lexical`（snippet/highlight + BM25 + 项目/时间过滤）、
`search_semantic` 显式 `CapabilityUnavailable` 降级、`memory_items` 最小版本化 CRUD/状态接口、
损坏 meeting.json 跳过计入报告、索引损坏自动重建均已实现并测试。前端零改动（Task 6 已备好
协议与降级路径，本轮宿主回包形状严格按前端 `parseHostMessage` 守卫产出，400ms 回退竞态由
前端 query 对账处理，与 brief 预期一致）。

## Changes

- `src/db.rs`（核心）：
  - **Schema v3→v4**（`SCHEMA_VERSION=4`）：`search_documents` 增可空 `t0/t1`（转写段时间窗回显）；
    `memory_items` 增 `revision INTEGER NOT NULL DEFAULT 1`；FTS 虚表重构为
    `tokenize='trigram'` 并以 `'rebuild'` 指令按内容表重建。v4 迁移对旧部分迁移库先
    `CREATE TABLE IF NOT EXISTS` 补表再按 `column_exists` 条件补列。
  - **中文 tokenizer 策略（固定决策）**：FTS5 **trigram**（原文整体进索引，≥3 字查询
    `'"..."'` 精确子串 MATCH，snippet/highlight 偏移与原文字节对齐）；**<3 字查询宿主
    LIKE 兜底**（`ESCAPE '\'` 转义 `% _ \`，Rust 侧自绘 snippet，ASCII 大小写折叠定位）。
    应用预分词方案被否决并记录原因：预分词正文会使 FTS snippet 返回插空格的畸变文本。
    测试结果：`fts5_uses_trigram_and_matches_cjk_substrings`（MATCH + DDL 含 trigram 断言）、
    `search_lexical_short_query_uses_like_fallback`（2 字 CJK 命中 + 通配符不扩大匹配面 +
    空查询空结果）。**不宣称默认 tokenizer 支持中文分词**——trigram 是子串匹配不是分词。
  - `upsert_session` 扩展为四类全文文档（先清后插 = 幂等）：`meeting`（标题+项目+参会人
    元数据，与前端回退扫描 kind 对齐）/ `notes`（notes.md 缺省建空文档）/ `minutes`
    （minutes.md 存在且非空才建）/ `transcript`（非空段逐段，携带 t0/t1）；返回文档数。
  - `index_meeting_from_files(_root, session_dir) -> IndexStats{meetings,documents,skipped}`：
    单会话文件导入，损坏 meeting.json **显式报错**（单点导入语义）。
  - `rebuild_from_roots`：`scan_all_sessions` 损坏会话**跳过并计数**（skipped 进报告）；
    清空阶段改为「先摘 FTS 触发器/虚表 → 清内容表 → 重建 trigram 虚表+触发器」（对残缺
    索引执行 FTS delete 指令会 malformed，故结构重置前置于数据清空）；documents 改为
    `COUNT(*)` 实测；多根冲突 meetingId 仍拒绝、不可读根仍报错（原有语义保留）。
  - `search_lexical(query, filters, limit)`：≥3 字 → FTS 路径
    （`snippet(fts,3,'[',']','…',24)` + `bm25(fts)` 升序 + created_at DESC，JOIN meetings
    做 project 精确匹配与 created 区间过滤，LIMIT 钳 1..200）；<3 字 → LIKE 路径；
    空查询空结果。
  - `search_semantic(...) -> Result<_, CapabilityUnavailable>`：恒返
    `CapabilityUnavailable`，不执行假向量检索。
  - `check_fts_integrity`：`INSERT INTO search_documents_fts(search_documents_fts, rank)
    VALUES('integrity-check', 1)`——rank=1 形态在 external content 模式下逐行校验索引与
    内容表一致（SQLite 3.41+；普通形态不比对内容表，测不出缺行）。
  - `memory_put/memory_delete/memory_list`：乐观并发版本化 CRUD/状态（None=仅新建，
    Some(r)=版本一致才写并 +1；删除版本不符报冲突；list 全量/按会话携带 revision）。
    不生成 embedding。
- `src/bridge.rs`：`Inbound::MeetingSearch{query,mode,project,limit}` +
  `HostAction::MeetingSearch` + `MeetingSearchMode`（lexical/semantic/hybrid，与
  protocol.ts 镜像）+ 解析校验（query 必填非空 ≤256 字、mode 枚举、limit>0 钳 200、
  project trim 去空）+ `outbound_meeting_search_result`（error 仅失败时出现，与
  `meetingOpenResult` 风格一致）。
- `src/main.rs`：
  - `flow_meeting_search`：semantic → degraded=true + `CapabilityUnavailable` 文案（items 空）；
    hybrid → 按 lexical 执行 + degraded 标记；lexical → `search_lexical`，失败先
    `ensure_meeting_db`（懒开库）+ `rebuild_from_roots` 重试一次，仍失败 → degraded=true
    交前端本地扫描承接。items 按前端 `MeetingSearchItem` 逐字段产出（t0/t1 Option→null）。
  - `open_meeting_db`：打开成功后先 `check_fts_integrity`，失败 → 重建；重建失败 →
    `reset_meeting_db`（删库文件+WAL/SHM → 重开 → 全量重建）；打开即损坏
    （malformed/not a database，`is_db_corruption_error`）→ 同样删库重建。其余打开失败
    （版本前瞻/占用）保留现场放弃，宿主退回文件扫描（启动期与检索期语义一致）。
  - 启动建库块与 `open_meeting_db` 收敛复用。

## TDD Evidence

- RED：`cargo test --bin crabpad --offline db::` — 47 个编译错误（`search_lexical`/
  `index_meeting_from_files`/`memory_*`/`IndexStats` 等全部不存在）。
- GREEN 迭代中修正三处：SQL LIMIT 占位符与过滤参数复用冲突（?4→?5）；三个测试断言
  与 trigram 精确子串语义不符（m2 笔记需含完整词、纪要命中改用「数据库方案」、通配符
  转义用例改用 2 字短查询走 LIKE 路径）；`check_fts_integrity` 首版把指令插错表
  （search_documents → search_documents_fts）且普通形态不校验外部内容表，改 rank=1 形态。
- 最终：db 模块 23/23 通过；全套 262/262 通过。

## Verification

- `cargo test --bin crabpad --offline` — **262 passed, 0 failed**。
- `cargo check --bin crabpad --offline` — 零代码警告（仅 build.rs 对 ui/dist 缺失的既有
  环境提示；报告完成后已补跑 `npm run build`，dist 就绪，下次构建消除）。
- `node --experimental-strip-types --test tests/*.test.mjs` — 21 passed, 0 failed。
- `npm run build`（vue-tsc + Vite）— 通过（前端零改动，跑通以确认协议类型一致）。
- 降级验证（测试覆盖）：semantic 回包 degraded=true + CapabilityUnavailable（bridge 测试）；
  hybrid 执行 lexical 且 degraded（main 逻辑）；索引库不可用/检索失败两次 → degraded=true
  （前端 400ms 回退路径承接，回退扫描为 Task 6 既有实现）。
- 数据库重建验证：`rebuild_resets_corrupt_fts_index_automatically`（旁路摘 FTS 行 →
  integrity 失败 → 重建 → integrity 通过 → 检索恢复）；`rebuild_skips_corrupt_meeting_json_
  and_reports_it`（损坏跳过 skipped=1，其余照常入索引）。

## Commit

- `feat: add rebuildable meeting full text index`（含本报告；hash 见 `git log -1 --format=%H`）。

## Notes / 后续

- `memory_items` 本轮为 **DbStore 宿主接口**（版本化 CRUD/状态），未进桥白名单——前端无
  消费协议，按硬性约定 4（桥协议必须镜像）不引入单向死协议；后续任务需要时再加
  memoryItemPut/Delete/List 镜像。
- `SearchFilters.created_from/created_to` 宿主 API 已支持时间过滤，桥暂不透传（前端无
  该输入；MeetingHome 检索未传 project，宿主 project 过滤为已测能力预留）。
- `src/meeting.rs` 本轮未触及（brief 列为可能修改，实际无需改动）。

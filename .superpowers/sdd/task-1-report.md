# Task 1 报告：SQLite 依赖与数据库边界

## 改动文件
- `Cargo.toml`：锁定 `rusqlite = 0.32.1`，关闭默认 feature，启用 `bundled`，用于 Windows MSVC 离线构建及 FTS5。
- `Cargo.lock`：锁定 rusqlite/libsqlite3-sys 及其依赖。
- `src/db.rs`：新增 `DbStore::open`、事务化 `with_write`、`rebuild_from_files`、schema migration、WAL/busy timeout、FTS5 外部内容表及触发器、会议/参会人/转写/embedding/memory 表和 inline tests。
- `src/main.rs`：注册数据库模块；启动时按会议存储根打开并从文件事实源重建索引。数据库不可用或重建失败时记录诊断并继续启动，现有文件扫描仍可用。

## 提交
- 实现提交：`2e176bcb167f4f2d1538bebf90544ea6b2026360`
- 提交信息：`feat: add sqlite index foundation`

## TDD 与验证
1. 先加入 `src/db.rs` 失败测试并运行：测试按预期因 `DbStore` 尚未实现而失败；随后修正了 Windows 临时路径测试夹具的路径问题。
2. `cargo test --bin crabpad db:: --offline`：4 passed, 0 failed（另有仓库既有 `src/host.rs` unused doc comment warning）。
3. `cargo check --bin crabpad --offline`：通过；同样仅有 build.rs 的既有 ui/dist 回退提示，未新增 Rust 编译错误。

## 风险或疑问
- 当前索引是可重建加速层，文件 `meeting.json`/`notes.md` 仍为事实源；Task 1 未接入 UI 查询或增量写入。
- `bundled` feature 使用 rusqlite bundled SQLite，FTS5 已通过 MATCH + bm25 测试；没有额外的系统 SQLite 运行时依赖。
- 仓库已有 warning（`src/host.rs:1032` unused doc comment）及 ui/dist 缺失的 build.rs 提示；本任务未修改它们。
- 报告要求的无数据库降级已在启动路径实现；若会议存储根无法定位则不初始化数据库，启动继续。

## 审查修复追加
- `src/db.rs`：migration 失败不再删除已有数据库；重建改用不设恢复上限的完整三层遍历；`notes.md` 仅将 NotFound 视为空，其余读取错误失败；补充 WAL/busy_timeout、事务回滚、migration 保留、FTS 触发器同步及超过 16 个会议的回归测试。
- `src/main.rs`：重建失败时不注册不完整 `DbStore`，继续使用文件扫描降级。
- 测试新增后 `cargo test --bin crabpad db:: --offline`：9 passed, 0 failed；`cargo check --bin crabpad --offline`：通过。
- 输出中仍有仓库既有 `src/host.rs:1032` unused doc comment warning，以及 build.rs 的既有 ui/dist 回退提示；本修复未新增 warning。此前“零 warning”表述应理解为“未新增 warning”。
- 修复提交：待提交。
- 仍存 concerns：新建数据库在迁移失败时采取保守保留策略（仅确认文件长度为 0 才清理），不会误删 SQLite 产物；Task 1 仍未接入 UI 查询或增量写入。

## Task 1 复审修复（扫描错误与原子重建）
- `src/db.rs`：`scan_all_sessions` 改为 `Result`，严格传播存储根、项目/日期目录、目录项类型、`meeting.json` 的 IO/解析错误；仅将不存在的存储根视为空目录。`notes.md` 继续仅将 NotFound 视为空，其余错误失败。
- 重建先完成全量扫描，再在 `with_write` 事务中删除并重建索引；扫描或写入失败均不会破坏旧索引，事务自动回滚。
- 新增回归测试：损坏 `meeting.json` 拒绝重建且保留既有索引；缺失根为空而非目录根错误失败。
- 验证命令：`cargo test --bin crabpad db:: --offline`（11 passed, 0 failed）；`cargo test --bin crabpad --offline`（214 passed, 0 failed）；`cargo check --bin crabpad --offline`（通过）。输出仍有既有 `src/host.rs:1032` unused doc comment 与 ui/dist 回退提示。
- 修复提交：待提交。

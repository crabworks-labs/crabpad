# CrabPad 后端工作区

所有 Rust 编译入口、业务实现与运行时归入此目录。构建、发布、验证及 CrabPad 专项维护工具统一由 `packages/crabpad-sdk/crabpad/` 提供。根 `Cargo.toml` 是 virtual workspace，唯一 Cargo.lock/.cargo/默认 target 仍在仓库根；产品名称、版本、旗标与协议不因迁移改变。

## 组合与依赖方向

- `backend/Cargo.toml`：`crabpad` 产品包，正常依赖只有 host/tools；editor 仅为真实插件集成测试的 dev-dependency。
- `backend/src/main.rs`：Windows GUI subsystem 与 `crabpad_host::entry::run`。
- `backend/src/bin/crabpad-tools.rs`：参数转发、真实退出码；工具与 `editor-golden` CLI 编排在 tools crate。
- `backend/src/lib.rs`：兼容组合导出，不复制实现。Cargo 必需入口不为了“src 零文件”再加空包装。

```text
product → host → 七个业务 crates + runtime
product → tools → host / assets / editor / meeting / stylec
runtime → assets
workspace → editor / text
meeting → assets
editor / text / store / plugins / assets 不依赖窗口或 QuickJS
```

host 不依赖 tools 或 product；runtime 不依赖产品业务。真实 Cargo metadata 的传递图与反例由 `packages/crabpad-sdk/tests/build/backend-domain-graph.test.cjs`、`packages/crabpad-sdk/tests/build/src-responsibility.test.cjs` 核验，不靠 manifest 字面自证。

## 职责索引

以下路径均从仓库根解释；索引写符号，不依赖易漂移的行号。

| 职责 | 当前权威位置 |
|---|---|
| 清单与 SHA-256 | `backend/crates/crabpad-assets/src/{asset_manifest,sha256}.rs` |
| 编码/BOM/格式化/格式名 | `backend/crates/crabpad-text/src/{codec,format,file}.rs` |
| 文档/事务/导航/查找/diff/Monarch | `backend/crates/crabpad-editor/src/` |
| 编辑器桥、黄金差分数据与算法 | `backend/crates/crabpad-editor/src/{bridge,golden,op}.rs` |
| 目录、大文件、跨文件服务 | `backend/crates/crabpad-workspace/src/{directory,large,workspace_find}.rs` |
| 设置/会话/备份/缓存/数据根 | `backend/crates/crabpad-store/src/lib.rs` |
| 插件注册与卸载策略 | `backend/crates/crabpad-plugins/src/{registry,policy}.rs`；宿主注入根与 enabled 查询 |
| 会议模型/状态/时间/存储/迁移 | `backend/crates/crabpad-meeting/src/`；ASR 在 `asr/`，LLM 在 `llm.rs` |
| 通用布局/绘制/输入/运行器与桌面底座 | `backend/crates/crabpad-runtime/src/`（含 `platform`/`window`/`host_api`/`capabilities`），详见本 crate README |
| CSS 编译器 | `backend/crates/crabpad-stylec/src/` |
| 产品平台服务/编辑表面 | `backend/crates/crabpad-host/src/{appio,appicon,mem,surface}.rs`（`fatal_message_box`/`save_dialog`/`open_dir_dialog`/剪贴板统一委托给 `crabpad-runtime::platform`） |
| 产品旗标、诊断与模式入口 | `backend/crates/crabpad-host/src/entry/` |
| 唯一 AppShell 状态与启动 | `backend/crates/crabpad-host/src/appshell/mod.rs` |
| 入站白名单与 pump 顺序 | `backend/crates/crabpad-host/src/appshell/bridge.rs` |
| 后台 proxy/outbox | `backend/crates/crabpad-host/src/appshell/background.rs` |
| 设置、文档、工作区接线 | `backend/crates/crabpad-host/src/appshell/{settings,documents,workspace}.rs` |
| 会议接线/回包/自动迁移 | `backend/crates/crabpad-host/src/appshell/meeting_host/` |
| 事件/输入/帧调度/绘制/资源 | `backend/crates/crabpad-host/src/appshell/{events,input,scheduler,compose,resources}.rs` |
| 截图帧表与行为/像素 | `backend/crates/crabpad-host/src/appshell/shotreg.rs` 及 `shotreg/` 子模块 |
| PNG 出图/采样 | `backend/crates/crabpad-runtime/src/render/shot.rs`，宿主复用，无第二套算法 |
| 产品 V 线服务注入 | `backend/crates/crabpad-host/src/vline/host.rs` |
| 装载/覆盖率/资源/归档/黄金差分 CLI | `backend/crates/crabpad-tools/src/` |

`AppShell`、后台队列、ASR controller、迁移 busy 位与文本权威各只有一份。`pump_bridge` 保持 chrome 早退 → 全部设置回复 → 自动迁移 → 后台投递；pending 和迁移结果并集语义不变。

## 工具与夹具

- `backend/packages/crabpad-sdk/crabpad/lib/`：后端脚手架、许可/物料与源码审计实现；根 `packages/crabpad-sdk/crabpad/lib/` 放跨 UI 构建、发布编排和参考校验共用实现，不充当兼容转发层。
- CrabPad 专用工具统一位于 `packages/crabpad-sdk/crabpad/tools/`，分为 `asr/`、`check/`、`generate/`、`materials/` 与 `vue-nativec/`；Rust 工程目录不保留脚本副本或转发器。
- `materials/` 承载真实 A/B、模块加载来源、独立磁盘证明与 PREPARE；`captureGeneratedMaterials` 是唯一物料提升口，PREPARE 不冒充提升。
- SDK 脚手架和许可证机制的 Node 回归位于 `packages/crabpad-sdk/tests/scaffold/`。SDK 构建及产品配置回归位于 `packages/crabpad-sdk/tests/build/`，CrabPad 产品验收位于 `packages/crabpad-sdk/tests/crabpad/acceptance/`。`node packages/crabpad-sdk/crabpad/check/test.cjs` 统一发现并执行这些用例，`ui/package.json` 的 `npm test` 委托给同一入口。
- `packages/crabpad-sdk/tests/fixtures/`：作者 Vue/JS/CSS 与会话驱动夹具。Rust 探针归运行时自己的 examples/tests，不从工具目录跨包编译源码。

生成的作者项目仍采用 native/cli.cjs、native/components.tbl、bin、target/build、target/package；这些是分发拓扑，不能机械加 backend 前缀。

## 验证与历史路径

在仓库根运行 `cargo test --offline --locked --release --workspace --all-targets -- --test-threads=2`。裸产品 lib 不代表全部 crates；静态图、局部单测、脱仓源码包、真实 GPU、活窗与跨引擎各自报告结果，不混算分母。

脱仓 SDK 测试只复制 assets/runtime/stylec 三个源码包，外部字体明确传入，禁止隐藏产品/UI/工具源码依赖；这不是干净机器或发布认证。

历史文档中的根 src/edit、src/meeting、src/appshell、src/tools 与根 crates 已被上表取代。历史 A.x 的采样值、旧路径和原始命令保留为当时记录，不表示文件仍在场。旧 WebView2 的 src/bridge.rs 是归档输入格式，不能改成当前 bridge 路径或拷回工作树。

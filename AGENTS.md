# AGENTS.md — CrabPad 纯业务应用仓库规范（双仓彻底解耦）

本文件是 AI 编码代理在 CrabPad 应用仓库（`te`）工作的最高准则。任何任务开工前必须先读本文件，严禁恢复已废止的双轨宿主或平行构建脚本。

## 1. 双仓物理隔离架构与唯一检验标准

原混合单仓已拆分为两个物理独立的同级仓库（对标 Electron / Tauri v2 与上层业务应用的关系）：

1. **独立 SDK 宿主仓库（`../crabkit`，可通过 `CRABPAD_SDK_DIR` 覆盖）**：
   - **“宿主（Host / Runtime）”在术语上唯一指代独立仓库 `crabpad-sdk`**。
   - 独占跨平台原生窗口宿主（`winit` + `wgpu` + `cosmic-text` + `Taffy` + `rquickjs` Vue 3 渲染运行时）、玻璃/自绘 Chrome 外壳、CSS 编译器（`crabpad-stylec`）、资产清单与 exe 资源烘焙（`crabpad-assets`）、通用平台服务、自定义画布插槽（`CustomLayer`），以及统一的 `crabpad-sdk` CLI（`init / dev / test / verify / build / package / bundle`）。
   - `crabpad-sdk` 仓库物理上不含任何 CrabPad 业务代码、业务资产或业务测试，自身可 100% 独立编译、烘焙组件表（`extract-naive`）、测试与导出分发。
2. **CrabPad 业务应用仓库（本仓库 `te`）**：
   - **本仓库只是运行在 `crabpad-sdk` 之上的一个标准桌面业务应用（App）**，严禁称本仓库为“宿主”，也严禁在本仓库重新塞回 `crabpad-sdk` 的源码目录或任何未拆分的宿主副本。
   - 仅保留纯业务能力：6 个独立业务 Rust crates（`text` / `editor` / `workspace` / `store` / `plugins` / `meeting`）、薄业务装配扩展 crate（`crabpad-app`，向 SDK `AppBuilder` 注册 77 条业务命令、注入 `__kb` 内核桥、挂载 `EditorSurface` 自定义图层）、纯业务专项校验 CLI（`crabpad-check`）、纯前端展示层 `ui/`（单入口调 SDK `mountNative`）与产品专属资产（图标、ASR 模型语料、语言高亮插件）。
3. **两条验收死标准**：
   - **双仓物理独立检验**：`../crabkit` 在完全不存在本仓库的情况下 100% 独立构建与测试全绿；
   - **单轨复用检验**：已退役的双轨窗口壳与多档历史过渡 bundle（旧 `ui/app/chrome/` 入口目录）已物理删除，根部手写 744 行渲染胶水与业务侧平行构建/检查/打包脚本目录均不再存在，一切构建、封印、门禁运行与安装包打包均通过 `crabpad-sdk` CLI 驱动。

---

## 2. 十条硬性红线（违反即返工）

1. **不做 `git commit` / `git push`**：除非用户当次明确指示，所有修改留在各自工作树。
2. **依赖管控**：新增任何外部 Cargo/npm 依赖或平台 feature 必须先经用户确认；严禁引入 `wry` / `webview` 类封装库。
3. **单轨宿主边界**：窗口生命周期、`winit` 事件循环、通用输入/焦点/表单/滑块/滚动/浮层、GPU 场景合成与组件预览唯一归属独立仓库 `crabpad-sdk`；本仓库所有 crate **严禁**直接依赖 `winit` 或 `windows-sys`。
4. **单轨 CLI 与构建边界**：前端编译（单一 `app.cjs` + `author.tbl`）、CSS 审计、`assets.manifest.json` 封印、许可证清单生成、通用验收门禁执行器（超时控制、`logs/` 落盘、`verdict.txt` 汇总、证据归档）与安装器生成唯一归属 `crabpad-sdk` CLI；本仓库只通过根 `crabpad.config.cjs` 声明业务配置与专项检查项，严禁私建平行构建或验证脚本。
5. **前端纯展示，业务在独立 Rust crate**：
   - 77 条业务命令路由在 `crates/crabpad-app`，协议镜像在 `ui/src/bridge/protocol/`，增改命令必须同批改两端并过 `coverage-bridge`。
   - 耗时 IO / 大文件 / 跨文件搜索 / ASR / LLM 一律走后台线程并回投递（保持设置确认先于自动会议存储迁移的顺序契约），UI 线程只做渲染。
   - 六个独立业务 crate 严禁反向依赖 `crabpad-app`、`crabpad-runtime`、`wgpu` 或 `rquickjs`。
6. **构建产物隔离与随包资产 fail-closed**：
   - 编译产物只落所选 `<target>`（缺省本仓 `target/`，`CARGO_TARGET_DIR` 相对值按仓库根解析）；测试临时文件统一落 `<target>/tmp/`（绑定 `TEMP` / `TMP` / `CRABPAD_TEST_TMP`）。
   - 随包字体、语言插件、ASR 模型资产必须逐项校验存在性与哈希，缺件可读地 fatal 点名，严禁静默跳过或回退旧副本。
7. **闸门诚实性与无死代码**：
   - 降级态必须自曝「不可用（未校验）」（缺外部旧归档 `CRABPAD_OLD_BRIDGE` 时只报当前 77 条统计，不冒充历史 75/75 对账）；静态锁必须配子进程行为探针；`degraded` / `broken` / `typo` 互斥归因。
   - 禁止保留死代码、已退役过渡入口或空转发壳。
8. **文档与路径引用同批清零**：移动或删除文件必须在同一批用 `rg` 扫清源码、测试、配置与文档中的旧路径；索引写符号名，不写易漂移的行号。
9. **跨仓修改同批验证**：若因底座能力扩展需改动 `../crabkit`，必须先在 `../crabkit` 跑通 SDK 构建与回归并更新导出成品，再在本仓库验证集成。
10. **构建性能与内存红线**：
   - **禁止散放顶层集成测试 `.rs`**：新增集成测试并入合并套入口（如 `tests/product/main.rs`）。
   - **内存与时限保护**：系统可用物理内存低于 `4096 MiB` 时立即熔断停机；嵌套 Cargo 子进程按 worker 自动收缩并发；正式应用发布总限时 10 分钟，超时即停不盲目重跑。
   - **高熵权重免压与统一 lints**：Inno Setup 保持 `Compression=lzma2/fast`、`SolidCompression=no` 且 `asr\*` 标记 `nocompression`；全工作区继承 `[workspace.lints.rust] warnings = "deny"` 与 `[profile.release] debug = 0 / strip = "debuginfo"`。

---

## 3. 本仓库目标目录速览（`te` — 纯业务应用）

| 路径 | 职责 |
| :--- | :--- |
| `crabpad.config.cjs` | CrabPad 应用唯一配置清单（入口、窗口属性、自定义 Rust 包、随包资产、业务门禁、安装器参数） |
| `package.json` | 薄命令转发至 `../crabkit` CLI（`dev` / `test` / `verify` / `release`） |
| `Cargo.toml` / `Cargo.lock` / `.cargo/` | CrabPad 应用 workspace、依赖锁与编译配置；`build.rs` 调 `crabpad_assets::exe_resources` 注入产品图标与版本 |
| `src/main.rs` / `src/lib.rs` | `crabpad.exe` 薄入口，委托 `crabpad_app::run()` |
| `crates/crabpad-app/` | 业务装配扩展层：77 条业务命令、文档/工作区/设置/会议协调、`EditorSurface` 自定义图层、`__kb` 内核桥、产品截图回归帧表 |
| `crates/{crabpad-text,crabpad-editor,crabpad-workspace,crabpad-store,crabpad-plugins,crabpad-meeting}/` | 六个纯业务独立 Rust crates |
| `crates/crabpad-check/` | 纯业务专项检查 CLI（`check-asr`、`editor-golden`、77 条业务桥与台账对账） |
| `ui/` | 纯前端视图与 Pinia 状态（`ui/src/main.ts` 注入 `editor-shim` 后调 SDK `mountNative`；产出单一 `app.cjs` + `author.tbl`） |
| `assets/` | CrabPad 专属图标（`crabpad.ico` / `crabpad.rc`）、ASR 模型与验证语料、产品分发许可审批 |
| `tests/` | CrabPad 产品/架构 Node 测试与产品打包验收测试（Rust 集成测试在 `tests/product/`） |
| `tests/architecture/` | 业务领域依赖守卫（六业务 crate 与 `crabpad-check`/`crabpad-app` 的分层不变量） |
| `examples/` / `testdata/` / `docs/` | 示例插件、编辑器黄金语料与产品设计文档 |

---

## 4. 构建、测试与发布命令

1. **构建并导出独立 SDK**（在 `../crabkit` 仓库执行，仅在首次或 SDK 源码变更时运行）：
   ```sh
   npm --prefix ../crabkit run build
   ```
2. **构建、验证并发布 CrabPad 应用**（在本仓库根目录执行，总限时 10 分钟）：
   ```sh
   npm run release
   ```
   自动校验已导出的 SDK、增量编译 `crabpad.exe` 与 `crabpad-check.exe`、编译单入口 `app.cjs` + `author.tbl` 并封印 `assets.manifest.json`、运行本仓全部 Rust/Node 测试与自动验收门禁，产出解压目录、`crabpad-app-v<版本>.zip`、`crabpad-app-v<版本>.exe` 与 `SHA256SUMS.txt` 至 `target/release/`。
3. **日常测试与证据归档**：
   - 运行本仓测试：`npm test`
   - 长期留证：清理 `target/` 前将 `target/verify/` 归档至 `.tmp/test-evidence/<批次标签>/`。

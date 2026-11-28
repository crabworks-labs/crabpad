# 构建与发布 — 设计

## 工作区与入口

根 `Cargo.toml` 是 virtual workspace：成员 `backend` 与 `backend/crates/*`，默认成员为产品 `backend`。版本来自 `backend/Cargo.toml`；根 Cargo.lock 与 .cargo 配置保持唯一。所有 Rust 编译入口与实现都在 backend，根 tools 负责全仓/UI/跨引擎编排，后端专项在 backend/tools。

裸 Cargo 只保留产品默认目标；全仓验证必须显式 `--workspace`，并分别覆盖 lib、bins、integration 与 examples。当前只使用 release；本机 debug 的 QuickJS C 编译不可用。

## 从零构建

`tools/build-all.ps1`：

⓪ 保全独有证据后清输出（真实 cargo clean + 目录归零）→ 五档 bundle → 工具/规则表 → 可选 workspace 测试 → release workspace → bundle seal → 全部闸门 → 目录包/安装器。

删不干净即失败；闸门红了不组包。UI 源 → bundle → 规则表 → 消费表的 Rust → 闸门的顺序不变。

`tools/build-paths.ps1::Resolve-BuildPaths` 统一产物绑定：未设/空 `CARGO_TARGET_DIR` 为 checkout/target，相对值按工作区根解释；工具、bundle、包与 installer 使用同一个选定根。
清理/打包先拒绝磁盘/仓库根、源目录、输出重叠和链接树，再执行删除/拷贝。GUI 子程序通过 `Invoke-WaitedBuildProcess` 等真实退出，不能读 PS 5.1 的空 ExitCode。

### 正式验收分两段

1. `tools/build-all.ps1 -PrepareChecks -Test`：使用缺省 `target` 或其下新的专用目录（原 Webref 准备器的边界）。从零生成 bundle、规则表、workspace release 和封印；`-Test` 执行 `--workspace --all-targets`。原 Webref 准备器创建本轮六帧页面，原 layout 构建器准备参照页。阶段收据为 `<target>/check-handoff/crabpad-check-handoff.json`，状态 **AWAITING_EXTERNAL_CAPTURE / NOT_RUN**。本段不采集、验收或组包。
2. 外部用官方 Browser Use 完成采集。Webref 以 `<target>/check-handoff/webref` 为本轮静态服务根，默认 URL `http://127.0.0.1:8765/`；按其中 `capture-manifest.json` 的精确页面 URL 和帧身份取得原图/元数据，将实测索引保存为同目录 `browser-results.json`。Layout 提供 `<target>/layoutref/index.html`，用本轮 `runId` 和准备器打印的 `sourceHash`，按 `?case=all&width=…&run=…&source=…` 分别采集两种宽度、DPI 1/1.5/2，合计 102 配对。带源/JS/CSS 封印的原始测量索引放 `<target>/check-handoff/layout-results.json`。两份索引均使用本轮 runId；准备清单/模板不是结果，禁止重标历史图片、DPR 或身份。
3. 保持同一 `CARGO_TARGET_DIR`，执行 `tools/build-all.ps1 -FinishChecks`（`-Checks` 是续验别名，可加 `-Installer`）。入口不再 clean/build/seal，先对账二进制、整套 bundle 和准备时的采集清单，再把本轮输入交给**原** `tools/verify.cjs`。缺件、错轮、与本轮冲突的环境覆盖、原闸门失败、验收前后输入变化均中止；全部通过才调用 `package-app.ps1`。仅验不组包用 `-FinishChecks -SkipPackage`，不将普通调试构建当正式验收。

清理会在首次删除前拒绝已配置的 `CRABPAD_WEBREF_BROWSER_RESULTS` / `CRABPAD_LAYOUT_BROWSER_RESULTS` 在场输入及识别到的采集清单/索引/交接收据。已有采集时可保留整个旧目标并换用 `target` 内新的同级子目录；不要让新构建覆盖旧采集。未完成的 Node 门用 `preclean-evidence.cjs::preserve` 按原始字节保全 `verify/node-test-files.jsonl`，包括不完整末行；它不是验收结论。

## bundle、表与打包

根 crabpad.js 与 ui/native/entries 的五档产物统一在 `<target>/bundles/`，不入库。`tools/seal-bundles.cjs` 核对 build-id/banner 并生成清单；手工重打后也必须重新 seal。

产品规则表在 `backend/crates/crabpad-runtime/src/vline/native-*.tbl`，仍为内嵌输入；独立作者包用 generation 外置表。样式/体积资产两种装载口径不能混淆。

`tools/package-app.ps1` 校验必需字体、16 语言插件树与 ASR 白名单后拷贝；“缺了就跳过”不是闸。安装器版本从 backend 产品 manifest 读取，Inno 源/输出由选定 PackageDir/InstallerDir 传入。目录包与随包依赖是安装目录文件，不是单 exe 内嵌。

数据根保持既有 store 策略：CRABPAD_DATA_ROOT 覆盖，Data/portable.marker 选择便携根，否则 APPDATA/CrabPadVline。重组不借文档更改运行期数据策略。

## 18 项闸门与证据

`node tools/verify.cjs`：五个真实 QuickJS 装载预检 + 四个覆盖率/台账工具 + backend Python 口径锁 + root/backend 两目录全部 Node 测试 + 三套 --shot* + 两条 ASR + webref + layout。

退出码与 stdout verdict 双闸，任何红即 exit 1；截图退出码不对称，不能只看进程状态。webref/layout 缺官方采集仍 FAIL；layout 不缩 102 配对。

每门 raw stdout/stderr 在 `<target>/verify/logs/`，结论在 verdict.txt。`crabpad-tools archive-evidence` 归档整棵验证与打包对账到 `.tmp/test-evidence/<批次>/`，自列 checksums；缺结论、日志数不符、打包三件套缺件、已有非空批次在写入前拒绝。

FAIL 自带子判据、真值、期望；静态锁配能塌的行为反例。降级/破损/显式错路径与读取失败的归因不折叠；只打印段落不参与成功终态。

## 清理与材料

默认 `node tools/clean-target.cjs` 保留 release、bundles、webref、layoutref、native-styles.json 与 Cargo 标记；`--all` 同时清构建资产。证据与不可再生记录在清理前归档；先检查整棵待删树，链接拒绝而不跟随。清理成功不等于测试通过。

物料采集/证明/prepare/唯一 promote 在 backend/tools；旧原件先归档，不改写旧 receipts/proofs 为新身份。当前源码或校验器变化必须重新真实捕获。模块来源对账不认证 OS/非模块闭包、历史生成或法律；候选仍 CANDIDATE_ONLY，干净机器、运行依赖与再分发许可未验时不得标成正式分发。

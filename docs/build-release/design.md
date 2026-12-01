# 构建与发布 — 设计

## 工作区与源码归属

根 `Cargo.toml` 是 virtual workspace：成员为 `backend` 与 `backend/crates/*`，产品版本来自 `backend/Cargo.toml`，根 `Cargo.lock`、`.cargo/` 与默认 `target/` 唯一。所有 Rust 编译入口与实现位于 `backend/`；根 `crabpad.config.cjs` 声明应用入口和发布保护参数，正式构建入口与实现由 `packages/crabpad-sdk/` 提供。仓库 Node 用例按归属放在 `ui/tests/` 和 `packages/crabpad-sdk/tests/`，根目录不保留测试或工具目录。

JS 真源为根 `crabpad.js`、`ui/native/` 与 `ui/src/`；五档 bundle 写入所选 `<target>/bundles/`。CSS 规则表由 `crabpad-tools styles` 与 Naive 提取脚本生成，是 Rust 编译期输入；修改后必须重编 workspace。产品运行时不切换到 Vite，也不引入第二套编译器。

## SDK 构建与应用发布

```sh
npm run sdk:build
npm run release
```

SDK 构建编译 Rust 工作区，核对规则表，运行工作区全部 targets 的测试和 SDK Node 回归，导出并验证 `packages/.artifacts/crabpad-sdk/`。成品包含独立脚手架与 CrabPad 预编译 profile。校验清单绑定平台、SDK 输入和成品文件 SHA-256，成品缺失、过期或字节不匹配时应用发布立即报错。

两组测试通过后，`crabpad/lib/sdk-test-state.cjs` 把结果记到 `packages/.artifacts/sdk-test-state.json`，收据钉住源码身份、平台、工具链版本和测试命令。再次执行时四者一致且两组都有通过记录就跳过测试阶段；成品仍有效时整轮不清理不重编，直接报 up to date。任一项变化、收据缺失或损坏都会完整重跑，失败不写收据，`npm run sdk:build -- --force` 无视收据。收据不覆盖源码身份之外的测试数据（如 ASR 语料）。

应用发布清理自己的输出目录并复制已验证的二进制，随后构建前端 bundle、逐字节核对 CSS 规则表、封印 bundle、运行 14 项自动验收，输出目录包和 ZIP，默认再经 Inno Setup 生成安装器，最后把解压版 ZIP 与安装器移入 `target/release/` 并写 `SHA256SUMS.txt`（`-- --no-installer` 显式跳过安装器；`-- --installer-probe` 追加静默安装逐文件比对，会写 HKCU，不默认开）。应用发布总限时 10 分钟，SDK 构建不设总限时。两者均保留至少 4096 MiB 系统可用内存；并发度未配置时按机器推算（`cli/build-crabpad.cjs::deriveConcurrency`：RAM/8 GiB → cargo jobs 与 Node worker，RAM/5 GiB → Rust 测试线程，上限逻辑核数−2；机器未知回落 2），`crabpad.config.cjs` 的 `build.cargoJobs/rustTestThreads/nodeTestWorkers` 显式配置时优先；Node 回归按上轮收据的逐文件时长做最长优先排程。

SDK 先清理 `packages/target/` 的 scratch（tmp/verify/bundles）并保留 Cargo 缓存（`release/`、`tools-tests/`）后编译，验收通过后更新 `packages/.artifacts/crabpad-sdk/`。应用发布默认清理根 `target/` 后构建：解压树 `target/dist-app/crabpad-app-v<版本>/`（= ZIP 内容 = 安装器载荷源），成品 `target/release/crabpad-app-v<版本>.zip`、`crabpad-app-v<版本>.exe` 与 `SHA256SUMS.txt`（文件名单一来源 `crabpad/lib/release-names.cjs`，版本来自 `backend/Cargo.toml`）。`CARGO_TARGET_DIR` 非空时覆盖本轮输出位置，相对路径按仓库根解析。夹具和子进程临时文件使用所选 `<target>/tmp/`。清理先校验本轮待删除的目录和文件，发现链接、源码重叠或受保护的采集文件时拒绝运行。

构建脚本的文件读写以解析出的仓库根、所选 target 或生成项目根为基准，使用 `path.join` / `path.resolve`，不依赖命令的当前目录，也不写死本机绝对路径。同包模块的 `require('./…')` 和 `require('../…')` 按调用文件定位，与文件系统路径分开；前端导入别名不用于找构建产物。

## 工具目录职责

根目录不保留 `tools/`。CrabPad profile 的 `build/`、`check/`、`package/`、`reference/` 和 `tools/` 分别负责构建、验证、打包、跨引擎参照与产品专项工具，共用实现放在 profile 的 `lib/`；通用构建、测试、项目命令归 SDK 顶层。能力清单位于 `packages/crabpad-sdk/export/`；ASR 分片、图标/Rust 源码生成、物料验证及 Vue 原生编译位于 `packages/crabpad-sdk/crabpad/tools/`；脚手架生成入口是 `packages/crabpad-sdk/export/create-scaffold.cjs`。`packages/crabpad-sdk/cli/package-sdk.cjs` 复用生成器做独立 SDK 导出。

## 自动验证与人工验收

`packages/crabpad-sdk/crabpad/check/verify.cjs` 是已完成 release 构建后的自动验证入口，共 14 项：五个真实 QuickJS 装载预检、四个覆盖率/台账工具、两条 ASR 检查、Python 覆盖口径锁、Vue/TypeScript 类型检查，以及通过 `packages/crabpad-sdk/crabpad/check/test.cjs` 执行的 Node 测试。业务发布通过根目录 `npm run release` 执行这些自动验收。Rust 工作区测试在 SDK 构建时执行。

`ui/package.json` 的 `npm test` 与 `packages/crabpad-sdk/crabpad/check/verify.cjs` 共用 `packages/crabpad-sdk/crabpad/check/test.cjs`，按任务选择测试范围。业务范围是 `ui/tests/` 与 `packages/crabpad-sdk/tests/crabpad/`，剩余 SDK 测试在 SDK 构建运行。生成的 SDK 项目复用同一执行框架，但只扫描自身 `tests/`。Node 测试并发为 2，使用逐文件收据及 TAP 终态核对。失败或不完整输出不会记为通过。

产品截图、活窗像素对照和桌面交互留给人工验证，不单列为正式自动闸门，也不计为自动 PASS。少数 Node 功能回归仍在原生运行时离屏渲染或读取临时 PNG 来检验组件行为，这不替代产品人工验收。Browser Use、webref、layout 的专项工具与测试可单独使用，但缺少其外部采集不再阻塞统一正式构建。

验证原始输出位于 `<target>/verify/logs/`，总结为 `<target>/verify/verdict.txt`，Node 逐文件收据为 `<target>/verify/node-test-files.jsonl`。这些属于可再生 target 产物；若需跨轮保存，使用 `crabpad-tools.exe archive-evidence <批次标签>` 写入 `.tmp/test-evidence/<批次>/` 并核对 checksums。严禁下一轮清 target 前覆盖或误删不可再生采集材料。

## 随包数据与许可边界

`packages/crabpad-sdk/crabpad/package/package-app.cjs` 硬闸校验必需字体、插件目录与 ASR 白名单后再拷贝，缺项立即失败；不允许“缺了就跳过”。目录包与随包依赖是 `crabpad.exe` 同级磁盘文件，不是单 exe 内嵌。安装器版本来自 `backend/Cargo.toml`；Inno Setup 由 `packages/crabpad-sdk/crabpad/package/build-installer-vline.cjs` 调用；安装器把整包（目录树减 `Data\`）作为载荷编进单个 Setup exe（`crabpad-vline.iss` `[Files]` + `SolidCompression`），`verifyInstallerPayload` 对照包目录树核对载荷清单与体积下限（≥0.4×ZIP，启发式），`verify-installer-vline.cjs` 可选静默安装逐文件比对；`publish-release.cjs` 只搬运已验成品、按白名单清理 `release/` 内旧成品并复核哈希。

分发包仍须遵守物料来源与许可证审核结论。构建成功和测试通过不等于干净机器启动、运行内存表现、再分发许可或生产部署验收；未经对应验收，不得把候选包标记为已发布。

## 清理与材料

`node packages/crabpad-sdk/crabpad/build/clean-target.cjs` 默认仅清理可再生的临时构建内容并保留目标产物；`--all` 会清理 release/bundles 等构建资产。正式 `npm run release` 由 `packages/crabpad-sdk/cli/build-crabpad.cjs` 使用更严格的全量清理流程。清理前要先归档验收证据；采集输入、链接和非普通目录会被拒绝，清理成功本身不代表测试通过。

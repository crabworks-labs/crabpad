# 构建与发布 — 设计

## 双仓与源码归属

本仓（`te`）的根 `Cargo.toml` 是应用 workspace：自身为 `crabpad` 产品组合包，成员为 `crates/*`（六个独立业务 crate、`crabpad-app`、`crabpad-check`），产品版本来自根 `Cargo.toml`，根 `Cargo.lock`、`.cargo/` 与默认 `target/` 唯一。SDK 构建依赖以相对路径指向同级独立仓库 `../crabkit/crates/*`（`CRABPAD_SDK_DIR` 可覆盖）。所有构建、测试、封印、门禁与打包实现位于 SDK 的 `project/`、`cli/`、`build/`、`check/`、`testing/`；本仓只有根 `crabpad.config.cjs` 声明与薄转发入口 `cli.cjs` / `package.json`，不再保留业务侧平行脚本。

JS 真源只有 `ui/src/`（单入口 `ui/src/main.ts`，先注入 `ui/src/native/editor-shim.js`，再调用 SDK `mountNative`）。业务代码不由 Vite 打包；SDK `project/scaffold-project.cjs` 以 esbuild 编译出单一 `app.cjs` + `author.tbl` + `components.tbl`，写入所选 `<target>/build/<build-id>/`，并原子更新 `<target>/current.txt`。CSS 规则表由 SDK `crabpad-stylec --compile-ui ui/src <表> <json>` 生成，写入产物目录的 `author.tbl` 供运行时装载。Rust 侧唯一作者表由 `crates/crabpad-app/build.rs` 直接调用同一实现 `crabpad_stylec::report::compile_ui_directory(&ui_src, "ui/src")` 在编译期生成到 `OUT_DIR/author.tbl`，再由 `include_str!(concat!(env!("OUT_DIR"), "/author.tbl"))` 编入 `crate::vline::AUTHOR_TABLE`；仓库内不签入任何 `.tbl` 副本，改 CSS 后 `cargo build` 自动重编。

## SDK 构建与应用发布

```sh
npm --prefix ../crabkit run build         # SDK：编译、测试、发布成品到 <sdk>/.artifacts/crabpad-sdk
npm run release                               # 应用：见下（本仓根）
```

SDK 构建编译 `crabpad-assets` / `crabpad-runtime` / `crabpad-stylec` / `crabpad-audio`，运行 SDK Rust 与 Node 回归，导出并验证 `<sdk>/.artifacts/crabpad-sdk/`（`starter/` 模板与 `sdk.manifest.json` 逐文件 SHA-256，绑定平台与输入身份）。成品缺失、过期或字节不匹配时应用发布立即报错。

SDK 测试收据在 `<sdk>/.artifacts/sdk-test-state.json`（钉住源码身份、平台、工具链版本和测试命令）；再次执行时四者一致即有通过记录可跳过测试，成品仍有效时整轮直接报 up to date；`-- --force` 无视收据。收据不覆盖源码身份之外的测试数据（如 ASR 语料）。

应用发布 `npm run release` 由 SDK `cli/build-all.cjs` 装配阶段（`MODES` 为 build / test / verify / package / bundle / release）：清理应用 target → `cargo build --release --offline --locked` 编译 `crabpad` 与 `crabpad-check`（`buildApplicationBinaries`）→ 单入口前端编译并产出 `assets.manifest.json` 封印（`buildApplicationFrontend`）→ 已声明的样式表对账（`checkStyleTables`；本仓不再声明 `rust.styleTables`，该阶段为空操作，作者表改由 `crates/crabpad-app/build.rs` 在 `cargo build` 编译期生成到 `OUT_DIR/author.tbl`）→ 产品 Rust `--all-targets` 测试（`runApplicationRustTests`）→ `verifyGates` 通用门禁执行器（`runVerifyGates`：超时、内存熔断、`logs/`、`verdict.txt`）→ 产品 Node 测试（`runApplicationNodeTests`）→ `packageApplication`（解压目录 + 三方许可证 + 便携 `.zip`）→ `buildInstaller`（Inno Setup，默认开启，`--no-installer` 跳过）→ `probeInstaller`（仅 `--installer-probe`，写 HKCU 的静默安装逐文件比对）→ `publishRelease`（把 ZIP/安装器搬入 `target/release/` 并写 `SHA256SUMS.txt`）。`npm run build` 只跑前三个构建阶段，`npm run test` 跑 Rust + Node 测试，`npm run verify` 只跑门禁，`npm run package` 为 frontend + package，`npm run bundle` 为 frontend + package + installer + publish。

应用发布总限时 10 分钟（`build.maxRunMinutes: 10`），SDK 构建不设总限时。两者均保留至少 4096 MiB 系统可用内存（`build.minFreeMemoryMb: 4096`）；低于阈值退出码 125，超时退出码 124。并发度未配置时由 SDK `build/build-policy.cjs::deriveConcurrency` 按机器推算（RAM/8 GiB → cargo jobs 与 Node worker，RAM/5 GiB → Rust 测试线程，上限逻辑核数−2，未知回落 2），`crabpad.config.cjs` 的 `build.cargoJobs / rustTestThreads / nodeTestWorkers` 显式配置时优先；Node 回归按上轮逐文件时长最长优先排程。`prepareEnvironment` 绑定 `CARGO_TARGET_DIR`、`RUST_TEST_THREADS`、`CRABPAD_TEST_WORKERS`、`TEMP/TMP/CRABPAD_TEST_TMP = <target>/tmp` 并注入 `RUSTFLAGS=--deny warnings`。

发布产物：`<target>/build/<build-id>/`（`app.cjs`、`author.tbl`、`components.tbl`、`build-id.txt`、`native.config.json`、`fonts/`、`assets.manifest.json`）、`target/dist-app/crabpad-app-v<版本>/`（= ZIP 内容 = 安装器载荷源）、`target/release/crabpad-app-v<版本>.zip`、`crabpad-app-v<版本>.exe` 与 `SHA256SUMS.txt`。版本与包名单一来源是 SDK `project/app-config.cjs::loadApplicationConfig`（读根 `Cargo.toml` 的 `package.version`，经 `readCargoManifest` / `packageNames`）；`CARGO_TARGET_DIR` 非空时覆盖本轮输出位置，相对路径按仓库根解析；夹具和子进程临时文件使用所选 `<target>/tmp/`。清理先校验待删除目录与文件，发现链接、源码重叠或受保护的采集文件时拒绝运行。

构建脚本的文件读写以解析出的仓库根、所选 target 或生成项目根为基准，使用 `path.join` / `path.resolve`，不依赖命令的当前目录，也不写死本机绝对路径。

## 工具目录职责

本仓不保留任何脚本式构建工具目录：

- `crabpad.config.cjs`：入口、窗口、`rust`（`manifest`/`binaries`/`tools`/`tests`/`runArgs`；本仓不声明 `styleTables`）、`assets`（步骤、资产树、文件、文本、插件，fail-closed）、`verifyGates`、`nodeTests`（`roots: ['tests','ui/tests']`）、`licenses`、`installer`（含 `uncompressed: ['asr']`）、`build`。
- `cli.cjs` / `package.json`：薄转发至 SDK `cli/crabpad-sdk.cjs`；`sdk:build` / `clean:sdk-cache` 直接调用 SDK 自身脚本。
- `tools/asr/model_parts.py`、`tools/check/check-coverage-tools.py`：业务专用 Python 工具（ASR 分片、覆盖率口径锁）；后者由 `verifyGates` 真跑，前者按需人工调用。

SDK 仓（`../crabkit`）职责：`build/`（路径、策略、清理、流水线、插件）、`check/` 与 `testing/`（测试发现、执行、收据）、`project/`（`app-config` / `app-build` / `app-verify` / `app-package` / `app-installer` / `app-publish` 与 `scaffold-project` 等）、`export/`（脚手架与 SDK 候选生成）、`licenses/`、`reference/`、`tools/`。脚手架生成入口是 `export/create-scaffold.cjs`；`cli/package-sdk.cjs` 复用生成器导出独立 SDK。旧 Browser Use / webref 对照工具依赖已退役的旧多入口截图 API，已随旧架构删除。

## 自动验证与人工验收

`verifyGates`（12 项，按 `crabpad.config.cjs` 顺序）由 SDK `project/app-verify.cjs::runVerifyGates` 执行：`crabpad-check` 的 `check-bridge`、`check-app`、`check-kernel`、`check-stores`、`coverage-bridge`、`coverage-reach`、`ledger-complete`、`coverage-sheet`、`check-asr`（资产清点）、`check-asr --wav assets/asr/fixtures/zh-verify-16k.wav --lang zh --expect 乡村振兴`（中文内容）、`python tools/check/check-coverage-tools.py`、`node ui/node_modules/vue-tsc/bin/vue-tsc.js --noEmit --project ui/tsconfig.typecheck.json`。旧的 16 项 verify 入口已退役；QuickJS 装载、桥、覆盖率/台账、ASR 与类型检查均在此列。产品 Rust 测试在应用发布流水线内执行（不再只在 SDK 构建时执行）。

Node 测试由 SDK `testing/` 统一发现与执行：`crabpad.config.cjs` 的 `nodeTests.roots` 声明本仓测试根（`tests`、`ui/tests`），`ui/package.json` 的 `npm test` 单独跑 `ui/tests/*.test.mjs`。收据与 TAP 终态核对写 `<target>/verify/`；失败或不完整输出不会记为通过。生成的 SDK 项目复用同一框架，只扫描自身 `tests/`。

产品截图、活窗像素对照和桌面交互留给人工验证，不单列为正式自动闸门，也不计为自动 PASS。少数 Node 功能回归仍在原生运行时离屏渲染或读取临时 PNG 来检验组件行为，这不替代产品人工验收。旧 Browser Use / webref / layout 外部采集工具不再随仓提供，其缺失不阻塞统一正式构建。

验证原始输出位于 `<target>/verify/logs/`，总结为 `<target>/verify/verdict.txt`，Node 逐文件收据为 `<target>/verify/node-test-files.jsonl`。若需跨轮保存，使用 `target\release\crabpad-check.exe archive-evidence <批次标签> --root .` 写入 `.tmp/test-evidence/<批次>/` 并核对 checksums。严禁下一轮清 target 前覆盖或误删不可再生采集材料。

## 随包数据与许可边界

SDK `project/app-package.cjs::packageApplication` 在业务配置驱动下做 fail-closed 硬闸：先跑 `assets.steps`（`crabpad-check asr-assets` 清点 ASR 白名单），校验必需字体（构建输出 `fonts/` 来自 SDK `native/fonts`，NotoSansSC 两档 + OFL）、插件目录（每个插件需 `plugin.json` 且 `id` 等于目录名）与 ASR 资产树（跳过 `.mimosa` 与分片目录，`require` 列表中的模型与运行时 DLL 缺一即失败），然后拷贝到 `target/dist-app/<packageName>` 暂存目录（`.<packageName>-staging-<pid>/` 内先写 `INCOMPLETE.txt`，封印成功前不提升）。目录包与随包依赖是 `crabpad.exe` 同级磁盘文件，不是单 exe 内嵌：`crabpad.exe`（只打包 `rust.binaries[0]`，检查器 `crabpad-check.exe` 不随用户包分发）、`app.cjs`、`author.tbl`、`components.tbl`、`build-id.txt`、`native.config.json`、`fonts/`、`asr/`、`plugins/`、`README.md`、`Data/portable.marker`、`third-party/`、`THIRD_PARTY_LICENSES.txt` 与 `assets.manifest.json`（经 SDK 原生 `crabpad-native --write-manifest <staged> --build-id <id> --generated-at <stamp>` 封印）。版本来自根 `Cargo.toml`；安装器由 SDK `project/app-installer.cjs` 按 `crabpad.config.cjs` 的 `installer` 段渲染脚本并调用 Inno Setup（保持 `Compression=lzma2/fast`、`SolidCompression=no`、`asr\*` 标 `nocompression`）；`app-installer.cjs` 还提供 `resolveIscc` / `writeInstallerScript` / `probeInstaller`（`--installer-probe` 静默安装逐文件比对）；`app-publish.cjs::publishRelease` 只搬运已验成品到 `target/release/` 并按白名单清理旧成品、写 `SHA256SUMS.txt`。

分发包仍须遵守第三方许可证审核结论。构建成功和测试通过不等于干净机器启动、运行内存表现、再分发许可或生产部署验收；未经对应验收，不得把候选包标记为已发布。

## 清理与材料

SDK `build/clean-target.cjs` 默认只清理可再生的临时内容并保留目标产物；`--all` 清理 release/bundles 等构建资产。正式 `npm run release` 的 `clean` 阶段调用 SDK `clearTarget(paths, runner, 'app')` 做更严格的全量清理。清理前要先归档验收证据；采集输入、链接和非普通目录会被拒绝，清理成功本身不代表测试通过。SDK 侧的 `npm run clean:cache` / 本仓 `npm run clean:sdk-cache` 对应 `--all-sdk`。

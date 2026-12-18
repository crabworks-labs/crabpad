# AGENTS.md — CrabPad

本文件是给 AI 编码代理的工作说明。在 CrabPad 仓库改代码的任务，请先读本文件并遵守约定。

## 项目是什么（2026-11-22 后端重组）

CrabPad 是一个 **Rust 原生宿主 + wgpu 自绘 + QuickJS 中的 Vue 3 运行时** 的轻量文本编辑器。
分发走**安装模式 = 目录包**，随包体积资产按磁盘文件装载，不硬塞进单一 exe。

- **当前仅 Windows 跑通并验证**，跨平台是路线约束，不是本批完成项。
  平台服务在 `backend/crates/crabpad-host/src/appio.rs` / `mem.rs`，WASAPI 采集与回放在
  `backend/crates/crabpad-meeting/src/asr/`。host 的 Windows 导入和依赖仍有无条件面；
  移植需实现平台分支并门控对应依赖，新增平台差异不要散进编辑内核和绘制层。
- **所有 Rust 编译入口与实现均在 `backend/`**。根 `Cargo.toml` 是 virtual workspace，
  产品 manifest 在 `backend/Cargo.toml`；根 `Cargo.lock`、`.cargo/` 和默认 `target/` 唯一。
  `backend/src/` 只保留 Cargo 要求的薄入口，不复制业务或主壳实现。职责表见下文和
  `backend/README.md`。
- 窗口外壳：winit；渲染：wgpu Vulkan + cosmic-text + Taffy；JS：rquickjs + Vue 3。
  **一套底座（2026-12-18 统一）**：CrabPad 产品（`backend/crates/crabpad-host/`）与独立 SDK（`crabpad-native`）共用 `backend/crates/crabpad-runtime/` 的跨平台桌面底座（`platform` 对话框/消息框/剪贴板/外链、`window` 配置/命令执行器/状态快照、`host_api` + `capabilities`），根 `crabpad.js` 挂载同款 `globalThis.crabpad.*` 运行时 API 并保留 81 条产品桥命令向后兼容；CSS 编译在 `backend/crates/crabpad-stylec/`，业务分属七个独立 crates。
- bundle 装载在 `backend/crates/crabpad-host/src/appshell/resources.rs`：
  `bundle_candidates`（`CRABPAD_BUNDLE_DIR` → exe 同级 → 所选 target/bundles）→
  `resolve_bundle`。第一份存在的候选当场校验，坏副本不得回落到旧候选；缺件通过
  `fatal_asset` / `appio::fatal_message_box` 可读地报错。字体候选为 exe 同级 fonts 与
  开发态 `assets/fonts/`；组包前必须校验并拷齐字体和 ASR 资产，不能靠开发机系统字体过关。
- **仍嵌入 exe 的**：两张 `native-*.tbl`、Monarch 语法、`quad.wgsl` 与窗口图标。
  修改编译期资源后必须重编 Rust；`backend/build.rs` 按 Windows 门控编 `assets/crabpad.rc`。
- JS 真源在根 `crabpad.js`、`ui/native/` 和 `ui/src/`；五档 bundle 由
  `packages/crabpad-sdk/crabpad/build/build-ui.cjs` 生成到所选 target/bundles，不入库。Vue/CSS-render 原生适配真源在
  `packages/crabpad-sdk/vue-native/`，脚手架复制到生成项目的 `native/vue-native/`。
  不切换 Vite，不另写语言编译器。

> **历史与当前口径分开**：2026-10-19 的 `gui/` 上提、2026-11-19 的两 crate 脚手架，
> 以及下文带日期的基线均为当时事实。其旧 `src/` / `crates/` 路径不再是当前源码入口。
> 旧 WebView2 代码留在 **`release/webview2`**，不要拷回工作树。需老权威面时可用
> `git show e19fb49:src/bridge.rs` 导出到仓库外归档，再用
> `crabpad-tools.exe coverage-reach <归档目录|文件>` / `CRABPAD_OLD_BRIDGE` 校验。
> **当前派发面 81 条，旧架构分母 75 条**；当前缺少旧源时必须明示未校验，不得把降级统计
> 当作「75/75 已对账」。后端重组没有新增或改名桥命令。

## 硬性约定（违反即返工）

1. **不做 git 提交/push**，除非用户当次明示；改动留在工作树（新文件是否入库由人决定，
   本文件里点到「已跟踪/未跟踪」只是现状记账，不是授权）。
2. **任何依赖新增先确认**（含 windows-sys 加 feature）。本次已批准内部职责 crates 的
   提取，不构成以后新增外部依赖或平台 feature 的授权。**禁**引入 wry/webview 类封装库。
3. **未经确认不重构模块边界与桥命令表**。当前派发在
   `backend/crates/crabpad-host/src/appshell/bridge.rs`，协议镜像在 `ui/src/bridge/protocol/`；
   新增/改名必须同批改两端并跑 `coverage-bridge`。当前源有 81 条（2026-12-01 增 `licenseNotices`：帮助菜单「第三方许可」读随包 `third-party/NOTICES.md`），老侧 75 条是历史分母，
   缺老源不能自证对账。资源路径拒绝 `..`，本地资源读取不认外网 host。
4. **前端只展示，业务在 Rust**：业务规则/IO/持久化放各自独立业务 crate；host 负责
   产品接线、交互和后台调度，JS 只留展示、编排与纯 UI 状态。耗时命令后台执行并回投递，
   UI 线程只渲染；不得让业务 crate 反向依赖 host、wgpu、winit 或 QuickJS。
5. **编译产物只落所选 target，收口构建必须先清空**（`npm run release` 的安全预检与清理阶段）。
   缺省为根 `target/`，`CARGO_TARGET_DIR` 非空时按仓库根解析相对值；根/backend/外部 cwd
   必须同口径。不另建隐式输出目录。全仓/产品生成器放 `packages/crabpad-sdk/`，不放 target；
   gitignore 掉的产物必须能由脚本再造。测试运行生成的临时夹具、文件和子进程临时目录一律落在所选 `<target>/tmp/`；SDK 构建入口统一绑定 `TEMP`、`TMP` 与 `CRABPAD_TEST_TMP`。归档验收证据仍搬至 `.tmp/test-evidence/` 后再清理构建目录。
6. **随包依赖与数据放安装目录**（exe 同级）：装载走磁盘解析候选，缺件必须**可读地 fatal**
   并点名缺哪件，禁止静默回退上一代副本；打包脚本里「缺了就跳过」= 随机项，
   「缺了就 throw」才是闸。
7. **判据必须能塌**：新增静态锁一律配行为探针（「能不能被一行改动绕过而不改变字面」）；
   FAIL 行自带归因真值；复合判据拆到子判据；「只打印、不进 failures」的段落不得能改
   终态与退出码；终态行不写死条数；缺件照记 FAIL——缺件不能是静默绿。
8. **诊断/排查期临时代码**（日志插桩、探针、对照实验）收尾时清理或做成环境变量门控，
   不进主干；临时探针的 RED 样要留在批次上下文里，不要只留一句结论。
9. **文档指针必须能在盘上找到**：删/移文件就在同一批改所有引用（`rg` 扫旧名）。
   索引里优先写**符号名**而不是行号（行号一改就烂）。
10. **新代码按域归位**：`backend/src/` 只保留 Cargo 薄入口；主壳/事件/平台/产品适配在
    `backend/crates/crabpad-host/src/`，编辑/文本/工作区/设置/插件/会议/资产在各自 crate，
    V 线绘制/布局在 `backend/crates/crabpad-runtime/src/`，CSS 编译在 stylec，闸门在
    `backend/crates/crabpad-tools/src/`。CrabPad 专项 JS/Python 工具实现在 SDK profile 的
    `packages/crabpad-sdk/crabpad/tools/`，
    仓库根不保留 `tools/` 或 `tests/`；正式构建配置为根 `crabpad.config.cjs`，构建入口、能力清单、产品验收、脚手架与通用实现统一归入 `packages/crabpad-sdk/`，不在根目录保留转发入口。
    旧 `src/bridge.rs` / `src/webhost/` 属历史 WebView2，不是当前源码。
11. **构建性能与内存红线（2026-12-17，已由 `packages/crabpad-sdk/tests/build/build-budget-guard.test.cjs` 锁住）**：
    - **禁止在 `tests/` 顶层散放独立 Rust 集成测试 `.rs`**：Cargo 会为每个顶层 `.rs` 独立编译链接一份完整 `.exe`（曾导致 104 个 release 测试二进制）。新增集成测试一律挂进对应 crate 的合并套入口（如 `crabpad-runtime/tests/contracts/main.rs`、`crabpad-stylec/tests/contracts/main.rs`、`backend/tests/product/main.rs`）；仅允许被外部脚本显式 `--test <name>` 独立调用的契约入口保留为顶层单文件（当前为 `starter-hmr.rs`、`component-tree.rs`、`render-pipeline.rs`）。
    - **禁止嵌套并发放大**：`node --test` 多 worker 运行期，`packages/crabpad-sdk/testing/test-runner.cjs` 通过 `nestedCargoBudget` 按 worker 数收缩透传给子进程的 `CARGO_BUILD_JOBS` 与 `RUST_TEST_THREADS`，防止 `workers × cargoJobs` 击穿 4096 MiB 内存闸。
    - **禁止用 `lzma2/max` / `SolidCompression=yes` 强压高熵模型权重**：`packages/crabpad-sdk/crabpad/package/crabpad-vline.iss` 必须保持 `Compression=lzma2/fast`、`SolidCompression=no`，并对 `asr\*` 加 `nocompression`（`asr\` ~277 MB 几乎不可压缩，强压会吃满 1 GB+ 字典内存并拖慢 2 分钟以上）。
    - **统一 workspace lints 与 release debug 剥离**：根 `Cargo.toml` 声明 `[workspace.lints.rust] warnings = "deny"` 与 `[profile.release] debug = 0 / strip = "debuginfo"`，所有工作区 crate 必须继承 `[lints] workspace = true`，使开发态与正式构建警告约束同源。
    - **SDK 缓存自动瘦身与防膨胀**：`npm run sdk:build` 发布成功后通过 `cleanupSdkOutputs` 自动清理 `packages/target/tmp`，并通过 `pruneStaleCargoArtifacts` 修剪 `deps/` 中同一产物多代残留的历史哈希 `.exe/.rlib`（只留最新一代）；当本机启用了 `RUSTC_WRAPPER`（如 `sccache` 公共缓存）时同步回收 `packages/target/tools-tests`。随时可通过 `npm run clean:sdk-cache`（`clean-target.cjs --all-sdk`）安全清空 `packages/target` 而不影响 `packages/.artifacts/crabpad-sdk/`。

## 当前工程约定

- 根 `Cargo.toml` = virtual workspace，members 为 `backend` 与 `backend/crates/*`，
  default-members 为产品 `backend`；产品名/版本来自 `backend/Cargo.toml`。
  根 `target/release/` 只放 staged 的 `crabpad.exe`、`crabpad-tools.exe` 与成品 `crabpad-app-v<版本>.zip`、`crabpad-app-v<版本>.exe`、`SHA256SUMS.txt`（crabpad-native / crabpad-stylec 在 `packages/target/release/`，由 SDK 构建产出，不随应用 target 装载）。
  裸 `cargo test --lib` 不覆盖整个工作区，完整验证必须显式 `--workspace`。
- `ui/` 保留**组件与协议真源**（`ui/src/**`，含协议镜像 `ui/src/bridge/protocol/`）与插件资源
  （`ui/public/plugins/`）；Vite 开发壳（`index.html`/`vite.config.ts`/`src/main.ts`/`logo.svg`）
  已随 WebView2 遗老清理删除（2026-10-23），源文件只经 esbuild 打包进 `target/bundles/`。
  编辑器实例由 `ui/native/components/editor-shim.js` 提供（`window.crabpadEditor`），
  vendored AMD 资源与 AMD 装载分支均已删除
- **JS 源与产物分家（2026-10-23 第十六批）**：仓库根只留**一个入口** `crabpad.js`（缺省整壳），
  其余四档开发/中间态入口在 `ui/native/entries/`（`vline`/`ui`/`app`/`chrome.js`），共享渲染器与
  宿主共享适配在 `packages/crabpad-sdk/vue-native/runtime/`。产品专用 `editor-shim.js` 在 `ui/native/components/`。
  五档 bundle 全是构建产物、**一律落 `target/bundles/` 且不入库**：改任何 JS 源后在根跑
  `node packages/crabpad-sdk/crabpad/build/build-ui.cjs` 重打；未重打时宿主按「bundle 缺失」可读地 fatal，不回退旧副本
- **SDK 与业务分别发布**：`npm run sdk:build` 编译并验证 Rust 工作区、共享编译器、原生运行时和脚手架，通过后更新 `packages/.artifacts/crabpad-sdk/`。SDK 没有总墙钟上限。`npm run release` 读取根 `crabpad.config.cjs`，校验成品后清理应用 target、复用预编译宿主、重打 bundle、核对规则表、完成业务自动验收、目录包/ZIP、Inno Setup 安装器（默认；`-- --no-installer` 显式跳过），再把解压版 ZIP 与安装器移入 `target/release/` 并写 `SHA256SUMS.txt`，限时 10 分钟（实测 ISCC 压 317 MB ≈166 s）。`-- --installer-probe` 可选静默安装逐文件比对（写 HKCU 卸载键；沙箱内被进程级写过滤拦住，需普通终端）。
  并发度默认按机器推算（cargo jobs 与 Node worker = RAM/8 GiB、Rust 测试线程 = RAM/5 GiB，再取 min(逻辑核数−2, 硬上限)；本机 22 核/32 GiB 推出 4/6/4，机器信息不可得时回落 2），根 `crabpad.config.cjs` 的 `build.cargoJobs / rustTestThreads / nodeTestWorkers` 显式配置时优先；内存闸 4096 MiB 不随并发度放宽；Node 回归按上轮收据的逐文件时长做最长优先排程。系统可用内存低于 4096 MiB 时停止并保存本轮证据。
  **SDK 测试状态收据**（`packages/crabpad-sdk/crabpad/lib/sdk-test-state.cjs` → `packages/.artifacts/sdk-test-state.json`）：SDK 两组测试（Rust 工作区、SDK Node）通过后按「源码身份 + 平台 + 工具链（rustc/cargo/node 版本）+ 测试命令」记一条收据；下次 `npm run sdk:build` 四者完全一致且两组都有通过记录即跳过测试阶段（成品也仍有效时整轮直接报 up to date，不清理不重编）。身份/平台/工具链/命令任一变化、文件缺失或损坏、任一组没有通过记录 ⇒ 测试全部照常跑；失败永不写收据；`npm run sdk:build -- --force` 无视收据强制重跑。收据只钉源码身份，测试数据（如 `assets/asr/fixtures` 语料）变化不触发重跑，需要时用 `--force`。
- **自动验证当前 14 项**：五个真实 QuickJS 装载预检 + 四个覆盖率/台账工具 + 两条 ASR 检查（装载与真中文内容）+ `packages/crabpad-sdk/crabpad/tools/check/check-coverage-tools.py` + Vue/TypeScript 检查 + 一个统一 Node 测试入口。
  `node packages/crabpad-sdk/crabpad/check/verify.cjs` 只检查已构建的 release；正式入口 `npm run release` 编排并在每个阶段继承总时限和内存保护。根配置指定应用入口和保护参数。截图、窗口图像比较和桌面交互不再自动运行，留给用户人工验证，不计入自动通过。webref/layout 专项仍可独立使用，但缺少外部采集不会阻塞正式构建。
- **测试与执行框架分开**：UI 业务用例放在 `ui/tests/`；CrabPad 产品验收及 SDK 构建、编译器、运行时、脚手架和测试框架回归统一放在 `packages/crabpad-sdk/tests/` 的对应域目录；生成项目示例用例放 `packages/crabpad-sdk/templates/vue/tests/`。`packages/crabpad-sdk/testing/` 提供唯一 Node 测试框架及报告器，`packages/crabpad-sdk/crabpad/check/test.cjs` 是仓库模式入口。`app` 扫描 `ui/tests/` 与 `packages/crabpad-sdk/tests/crabpad/`，`sdk` 扫描其余 SDK 用例，无参数时扫描两组。Node worker 数由配置决定（当前 4），逐文件收据落在 `<target>/verify/node-test-files.jsonl`，并核对文件集合、同一 PID、TAP 终态与退出码。SDK 打包复制同一框架，生成项目只执行自己的 `tests/`，且组包前必须通过。测试用例不放入任何工具目录；不保留 `.ps1` 构建/测试入口。
- **验收日志与归档**：`verify.cjs` 把每档原始 stdout+stderr 写入 `<target>/verify/logs/`，汇总为 `verdict.txt`。如需长期保留，使用 `crabpad-tools.exe archive-evidence <批次标签>` 归档至 `.tmp/test-evidence/<批次>/` 并复核 checksums；正式构建开始清空 target 前必须先保全需要的证据。日志/闸门数不配平、缺终态、归档批次已存在或打包对账缺件均按失败处理。
- 单项入口：所选 target/release 下的 `crabpad-tools.exe`，子命令包括
  `check-bridge` / `check-app` / `check-chrome` / `check-kernel` / `check-stores`、四个 coverage/ledger、
  `styles` / `prepare-fonts` / `check-asr` / `sha256-const` / `archive-evidence`。
  实现在 `backend/crates/crabpad-tools/src/`，控制台壳在 `backend/src/bin/crabpad-tools.rs`。
  口径锁 `python packages/crabpad-sdk/crabpad/tools/check/check-coverage-tools.py` 真跑工具壳；全部 Node 自测由 `packages/crabpad-sdk/crabpad/check/test.cjs` 以 2 workers 跑完。
- **装载预检使用真运行时**：`backend/crates/crabpad-tools/src/check.rs` 跑产品同款 QuickJS +
  host `VlineHost`，不是 V8 替身。五档预检、Rust 单测、截图、活窗各自证明自己的面，不能互换。
  第十五批工具合并及下文 A.26–A.28 中旧 `*.py` / `*.cjs` 名称均按当时实现理解。
- 台账：`docs/native-runtime/parity-ledger.md`；§0 随当前工具入口维护，§1/A.x 保留历史采样，
  不以旧路径或历史固定计数冒充本轮验收。工具仍消费当前 §0 与原判据层。
- **闸门诚实性四条（A.26/A.26b/A.27/A.28，判据层规则；逐条红样与断言全文见台账
  `### A.26`–`### A.28`，由 `packages/crabpad-sdk/crabpad/tools/check/check-coverage-tools.py` 的 C 族断言锁住）**：
  ① **降级态必须自曝**——工具拿不到输入时打印「不可用（未校验）」并跳过该面，
  降级态里那一列全为「有」属定义使然、不含信息，不得当校验结论引用；
  ② **静态锁必须配行为探针**——源码字面匹配能被「一行短路 + 不改字面」绕过（实测全绿而
  入口已死），所以判据要真起子进程核对**打印的数字与退出码**，不能只读源码；
  ③ **同族缺陷必须一起收**——修了一处就要把同族其余工具（如 `ledger-complete`）一起验，
  否则锁只锁住自己写的那份；
  ④ **三种失败原因互斥**：`degraded`（未指定路径且文件缺失 = 仓库事实）/
  `broken`（文件在但提取不到 = 口径失效）/ `typo`（显式指定却不可用 = 路径打错）——
  折叠任意两种，都会让一次真实故障看起来像一次正常降级
- **`exists()` 不等于「读得出来」**：归档里 `src/bridge.rs` 可能是**目录**（Windows 下
  `open()` 抛 `PermissionError`）。此时必须非零退出**且**归因「读取失败：<原因>」，
  不得写成「提取口径失效」；反过来「读得到但没有命令臂」时不得出现「读取失败」。
  候选按「含 `fn parse_inbound`」挑，不按存在性挑（真假两份可能同在归档根）
- **路径校验按主流脚手架模式（2026-11-30 起）**：输出目录自建且已存在即拒、entry 名拒绝
  `..`/绝对路径、**叶子** lstat（普通文件、可读；符号链接叶子与 nlink>1 拒绝）、删除类工具
  （`clean-target`）拒绝链接的删除根与树内链接条目；**不再**对每个文件从盘符根逐段重走祖先去拒
  junction/符号链接——pnpm/Dev Drive/junction 迁移 `target/` 等正当环境必须可用，且该重走是
  fs 调用放大 10–100× 的根因。保留名大小写问题用归一化比较解决，不靠重走文件系统。
- 恢复老侧校验的入口（**不要把归档文件拷回工作树**）：`crabpad-tools.exe coverage-reach <归档目录|文件>`
  或 `CRABPAD_OLD_BRIDGE=…`（`backend/crates/crabpad-tools/src/coverage.rs` 的
  `old_bridge_candidates()` + `resolve_old_bridge()`）；当前派发定位由 tools 的 `DISPATCH_SOURCE`
  指向 host 的真实 `bridge_command`。必须分开报告旧源对账与仅当前源统计。

## 历史基线（日期、计数与旧路径仅代表当时）

以下不是本轮完整验收结论。后端重组的执行状态在 `docs/build-release/plan.md` 和
`docs/scaffold/plan.md`；每轮原始证据在 `.tmp/test-evidence/`，不把局部测试混算全量通过。

- 已验证基线（2026-10-23 第十五批收口）：`cargo test --offline --release --lib` **532 passed /
  0 failed / 1 ignored**（468→532 全是本批 `src/tools/` 六模块的新单测）；`node packages/crabpad-sdk/crabpad/check/verify.cjs`
  **14 项 / 失败 0**（其中 `--shot-app-full` **32 帧 fails=0**，
  含 `theme-light/green/dark` + `fontsize-20` + `settings_geometry`/`find_geometry` +
  `pick`/`pick-applied` + `settings-open`/`settings-scrolled` + `sif-replace`/`sif-closed` +
  `edge`（描边像素对账）；`--shot-vline` 两条 verdict；`--shot-ui` 四场景 ALL PASS）；
  `历史活窗冒烟脚本（已移除） -Suite all -WaitSec 12`（六例；原 `历史活窗冒烟脚本（已移除）` /
  `历史活窗冒烟脚本（已移除）` 已于 2026-10-22 合并）PASS；`package-app.cjs` 产出 36.6 MB 目录 +
  18.7 MB zip（该轮证据已随 2026-11-19 文档整理清理，git 历史可查）
- 已验证基线（2026-10-25 会议语音整改批次）：`cargo test --offline --release --lib`
  **586 passed / 0 failed / 1 ignored**；`node packages/crabpad-sdk/crabpad/check/verify.cjs` **16 项 / 失败 0**
  （`--shot-app-full` **46 帧 fails=0**、`--shot-vline` 2/2、`--shot-ui` 四场景 ALL PASS、
  `check-asr` 两条含真中文内容断言）；`ui` 侧 `vue-tsc --noEmit` 干净 + `npm test` **90 passed**；
  `历史活窗冒烟脚本（已移除） -Suite all -WaitSec 12` **六例 PASS**；`package-app.cjs` 产出
  **313.8 MB 目录 + 210 MB zip**（含 `asr\` 277 MB + `fonts\` 21 MB），包内 `crabpad.exe`
  独立跑 `--shot-app-full`（fails=0）与 `--shot-ui`（ALL PASS）均通过（该轮证据已随
  2026-11-19 文档整理清理）
  - 本批实证要点：同一份真实会议录音在 `lang=auto` 下解出英文（`Yes.Thank.Thank.Yeah.Yeah.`）、
    在 `lang=zh` 下解出中文（`没有。确人。谢谢。嗯。去。`）⇒ 「中文被识别成英文」的根因是
    语种设置未透传到引擎，不是前端翻译；干净中文语料（`assets/asr/fixtures/zh-verify-16k.wav`）
    在 16.5s 上解出完整句子（RTF≈0.04）
  - 该录音的输入电平实测峰值 0.134 / RMS 0.0029（绝大多数语音帧低于 0.02），
    `check-asr --wav` 现在会打印 `level:` 行并在 <0.02 时自曝「先修采集」——
    低电平会议内容识别质量仍受麦克风增益限制，不能归因成模型不准
  - **仍未实机验证**（如实登记，勿当已完成）：真实 LLM 服务（本机无外网；已用 loopback
    HTTP 服务验证请求体/Authorization 头/200 解析/401 归因）、两台不同人的真实多说话人会议
    （声纹合并逻辑有单测，真机分人效果待现场）、活窗口内真实拖动进度条（几何/映射有单测
    与 `paint_range` 像素单测，鼠标链路待目检）
- 已验证基线（2026-10-31 naive 集成 + webref 跨引擎保真批次）：`cargo test --offline
  --release --lib` **617 passed / 0 failed / 1 ignored**；`node packages/crabpad-sdk/crabpad/check/verify.cjs`
  **17 项 / 失败 0**（含新第 17 档 `webref 跨引擎保真`：mbox/banner/about/fileicon
  五帧 10 条不变量双侧全过——danger 色块 1753 vs 1674 px、卡片盒 x/y/w parity
  Δ(0,0,0)、banner 盒逐轴 Δ0、TS 蓝 glyph 70 vs 70 px；几何 parity 口径
  x/y/w≤12px、内容驱动 h≤24px）；`ui` 侧 vue-tsc 干净 + `npm test` **92 passed**。
  本批工具面：`packages/crabpad-sdk/build/ui-build-plugins.cjs`（build-ui 插件库原样迁出，五档
  bundle 逐字节同量级）、`packages/crabpad-sdk/crabpad/reference/build-webref.cjs`、`packages/crabpad-sdk/crabpad/reference/check-webref.cjs`、
  `packages/crabpad-sdk/crabpad/reference/webref/entries/`；顺手收口 `backend/tools/generate/port-fns.py` 缺 UTF-8 守卫（②-d 挪入
  tools/ 时口径锁抓到的真遗漏）
  - **webref 三血训**：① 孪生侧 `h()` 拿到**字符串**组件名会被 Vue 当未知自定义
    元素静默渲染（生产构建连 warn 都没有，画面纯背景）——组件表必须映射到
    **组件对象**；② headless 里 Vue 生产构建的渲染错误走 errorHandler 吞进
    console（window.onerror 收不到）⇒ 孪生必须挂 app.config.errorHandler/warnHandler
    把错误画进画面；③ webref 页面**不得**覆盖 body background——native 场景的
    可见底是 body 的 CSS 背景（--chrome），模板写死清屏色会抢级联让遮罩不变量假红
- 已验证基线（2026-10-31 AppSelect 迁 naive 批次22，用户拍板推翻「薄壳保留」）：
  全仓**无原生 `<select>`**——三处消费面（SettingsDialog ×4 / FindPanel 每条件行 ×2 /
  MeetingSettingsDialog ×2）改走 native 出口的 NSelect（`v-model:value`/`:value` +
  `:options` + `@update:value`），`components/AppSelect.vue` 删除，M3.2 的
  selectInfo/宿主 Picker 通道**保留未达**（桥面 75/75 不动）；pick 三帧改口 naive
  链路（帧 16 点 `.n-base-selection` 开菜单 → 帧 17 选 `.n-base-select-option` 行 →
  v-model:value → 树），「收起」判据 = v-show 的 display:none（浏览器同语义）；
  webref 增第 5 场景 `select`（dark Provider + 固定 options，双侧 bbox
  Δ(0,1,0,0)）。终态：cargo test --lib **617/0/1**；ui 91 passed + vue-tsc 干净
  （顺手修掉 MenuBar 四处存量类型错——此前把链式命令的 npm test 退出码误读成
  tsc 干净）；verify **17 项 / 失败 0**（shot-app-full 46 帧 fails=0、shot-ui
  **五场景** ALL PASS、webref 12 条不变量双侧全过）；历史活窗冒烟六例 PASS（脚本已移除）；
  app-full bundle 713→**1651 KB**（NSelect 拉进 select-menu/虚拟滚动族）。
  工具面：无新增（check-webref 增 predBbox/pred bright）。
  - 本批引擎修一行：假 DOM 文本/注释锚点补 `nextElementSibling`（vueuc
    VResizeObserver 观察目标解析依赖它，缺 = 虚拟列表 0 行 = 菜单空壳），
    详见「血训速查」三条 + 台账 A.38
- 已验证基线（2026-10-31 菜单 naive 化收口批次23）：App.vue 挂
  `<AppConfigProvider abstract :theme="naiveTheme">`（useNaiveTheme 的接线点
  此前一直缺位——暗色壳白面板的根因；green 走 light 口径不变）；帧 11-13 主题帧
  补 `probeStore('{"op":"setTheme",…}')` store 侧同步（宿主 settings_put 直写
  不经过前端 store ⇒ naiveTheme 永远等不到播种）；**引擎修两处**：①
  `resolve_em(inherited, scale)`——em 尺寸基准折回逻辑域（A.30 后 inherited 走
  物理域，`width:1em` 被 dpi 放大两次，naive 图标 svg 全部 2×）；② svg 无尺寸
  回退（无属性且 CSS 未给尺寸时按 viewBox 像素落盒，+3 单测）。终态：cargo
  test --lib **620/0/1**；ui 91 + vue-tsc 干净；verify **17/17**（46 帧
  fails=0）；smoke 6/6。观感：暗色菜单面板、子菜单小箭头右对齐不压线。
  追加（用户报「悬浮阴影看不到」）：像素实测 naive 阴影在画但暗底上不可见
  （~3% 压暗）、select 菜单族无 box-shadow 声明——styles.css 作者层用
  `--shadow-menu` 统一两族（`.n-dropdown-menu, .n-base-select-menu`）。
  追加二（用户复测「阴影还是不对」）：新写 `tools/历史菜单活窗诊断（已移除）`
  （活窗诊断：真实 exe + 分步移入 mousemove 流 + BitBlt 桌面真值 + 双时刻抓拍）
  ——**用户真实环境是 light 主题**（此前暗色帧参照全偏了），light 令牌 α0.14
  在白面板叠浅灰底上不可见 ⇒ light/green 令牌改三层（1px 定义环 + 2px 贴合 +
  24px 悬浮；dark 单层 0.5 已验证不动），sheet.rs 调色板同源更新（
  `menu_popup_shadow_matches_the_css_token` 层数锁放宽为非空）。活窗复测
  light 阴影清晰可见。主题联动确认：视图菜单 setTheme → store → Provider
  全链已通（帧 13→18 暗、37→38 明即端到端证据），对话框「编辑即预览」不含
  theme、overlay 弹窗都在 chrome 树内，无第二/第三缺口。台账 A.39
- 已验证基线（2026-11-18/19 原生脚手架批次隔夜收口，接手 dsh 会话
  session-ecc9ca68——其工具审核通道额度耗尽暂停，任务未坏）：本分支
  `feat/native-scaffold-complete-20261108` 的脚手架批次（runtime crate 拆分
  `crates/{crabpad-runtime,crabpad-stylec}`、`packages/crabpad-sdk/crabpad/lib/` starter 链、
  `templates/vue`（后迁至 `packages/crabpad-sdk/templates/vue`）、`ui/src/scaffold/`、物料捕获链、~90 个新闸门测试文件）
  与当晚补修一起首次提交。当晚补修（全部 RED→绿留痕
  `target/session-resume-20261116/`）：
  ① build 入口消费门控——`create-scaffold` 失败保留的根部 `INCOMPLETE.txt`
  此前无消费端拒绝，`scaffold-project.cjs` build() 顶部加
  `STARTER_INCOMPLETE`（dev/build/package 单闸覆盖），判据在
  `generated-distribution.test.cjs`（RED=「Missing expected rejection」）；
  ② 同族归因形状——`scaffold-project.cjs` 的 `generatedProblem` 补
  `componentPath:'components.tbl'`（全族唯一缺者），漂移三轮
  「component copy/last source check/last copied-material check」确定性绿；
  ③ **生成物料真实捕获链打通**（**已于 2026-12-01 整体退役**，改为构建时从依赖图生成许可证清单；本条仅作历史记录）（dsh 会话始终未跑成的一段）：
  `prepare-real-materials-r2.sh`（UNVERIFIED_PREPARATION_ONLY，钉 size+sha256
  的单链 node.exe 副本——原 node.exe 是 nvm4w 硬链接 nlink=2，工具要求
  `nlink===1` ordinary 文件；checkpoint `target/native-autonomous-20261115/`
  只读）→ `capture-promote-real.cjs`（`captureGeneratedMaterials` 唯一授权；**注意（2026-12-01 更正）：两个脚本从未入库（`git log --all` 无记录）、不在工作树，checkpoint 也随根 `target/` 整删消失——要改钉身份的校验器只能按上述叙事重写整条链；M1 的 O(N²) 应改用夹具嵌套布局清掉，不依赖此链**）
  提升口）→ **`assets/licenses/generated-components/`（80 文件，component=
  活表 166657/683e3b2a，A/B 封存原件 byteEqual）**。两处同族放行：raw trace
  的 `coverage` 自曝键（normalizer+helper 的闭合 shape 加 optional——
  夹具没有、真机 checkpoint 记录有，「预检绿真机红」同族）。
  **凡 helper/normalizer 再改动，必须重跑 prepare+promote（record 自指钉住
  当前 verifier 身份）**；
  ④ followup 三族补修（25/25）：F1 重复 `--tools`（单次出现钉死
  SOURCE_VERIFICATION_PENDING，镜像 `--require` 先例）、F2 保留名大小写
  别名折叠 `PATH_INVALID`（helper+normalizer 两处 store；readSnapshot 的
  INCOMPLETE.txt 标记检查改**精确拼写**判定——Windows 大小写不敏感下别名
  不得伪装成 pending，review 132 的精确名 pending 语义保持不变）、F3 原始
  标量校验先于缺声明检查（两遍式，单因行为不变）；⑤ capability-snapshot
  竞态单测的依赖白名单补物料预检桩；⑥ **手动重打 bundle 后必须重写
  `target/bundles/assets.manifest.json`**（`crabpad.exe --write-manifest
  target/bundles --build-id "$(cat target/bundles/build-id.txt)" --generated-at
  <UTC>`——build-id/banner/manifest 三处同一值；build-ui.cjs 只更新前两处，
  verify 全量闸门抓到 11-14 旧清单 vs 11-18 新 build-id 的真实违约）。
  **真实链终态**：create-scaffold ✓ → starter 内 `npm install --prefer-offline`
  46 包纯离线 ✓ → 生产 build PASS（generation 随轮变）→ `package` =
  build + writeDistribution v2 + packageStandalone ⇒ CANDIDATE_ONLY
  228 文件 / 36.6 MB（`third-party/` 含 NOTICES/inventory/npm/texts；
  CANDIDATE_ONLY.txt 自曝「redistribution licenses、runtime deps、
  clean-machine 仍 pending」）。
  验收：`cargo test --offline --release --lib --workspace` **771 passed / 0
  failed / 1 ignored**（430 根包 + 317 runtime + 24 stylec——注意 crate 拆分
  后裸 `--lib` 只测根包 430，必须 `--workspace`）；五套物料回归 **253/253**；
  ui 侧 `npm test` **434/434** + `vue-tsc --noEmit` 干净；
  `node packages/crabpad-sdk/crabpad/check/verify.cjs` **16/18**（门 13 全量 Node 测试 1083/1083；
  **webref 跨引擎保真、layout CSS 布局数学两门为设计上的 fail-closed**：
  缺官方 Browser Use 采集结果即 FAIL——目标明示保留的「浏览器边界」，采集
  目录已冻结在 `target/webref-capture-20261119/`（runId=8e0bad66…，六帧
  URL+SRI 固定），layout 侧 102 组 = 34 案例 × DPI[1,1.5,2]，待官方
  Browser Use 采集后 `--browser-results` 导入）；`tools/历史活窗冒烟脚本（已移除）
  -Suite all` **7/7 PASS**（六例 + 新增 scaffold 活窗例）。**仍未实机验证
  （如实登记）**：官方浏览器采集（webref/layout 两门）、打包候选的干净机器
  启动、独立依赖分发
  （starter 用共享离线缓存装包）、活窗桌面保真（已移除的原生预览准备工具 需
  Computer Use）、再分发许可终审。目录速览/关键位置索引已同步共享 crate 与产品薄适配。
  提交前补修：followup 子进程探针移入 `tests/scaffold/helpers/generated-material-probe.cjs`，
  隐藏旧 `target/` 探针后整套 **25/25**（RED 为 `MODULE_NOT_FOUND`）；遗留 UI
  诊断副本移出工作树，原件与 RED/GREEN 日志保存在本批证据中。
  哈希字节保护：`.gitattributes` 对物料、两张规则表、捕获校验器与钉住的源码
  关闭文本转换（保留原件 LF/CRLF）；`material-git-roundtrip.test.cjs` 真跑 Git
  add → write-tree → checkout-index：无保护 **84/110** 文件字节变化且 Git 报干净，
  有保护 **0/110**；三条移除规则负控与公共读取拒绝，新增测试 **4/4**。未改
  生产校验器或捕获记录字节，不把这四条新自测冒充已封存的 1083 条全量轮次。
## 当前验证与实现的关键约束

- **agent 沙箱里新构建的 exe 写权限受限（2026-11-19 起证据落 `.tmp/test-evidence/`）**：对
  `src/` 等目录建文件可能 `os error 5 拒绝访问`（git-bash 的 `cp` 写得进去——是**进程**级
  写过滤，不是文件属性）。故 `archive-evidence` 若直跑报「拒绝访问」（exit=1 收口——**这是
  正确行为，别为跑通而改成静默**）：跑法是先建临时根 `.tmp/evroot/`（`Cargo.toml`
  + `.tmp/` 真目录，`target/` 用**目录 junction** 指回仓库 `target/`）再加 `--root .tmp/evroot`
  跑，产物已落在 `.tmp/test-evidence/<批次>/`，按 `checksums.txt` 逐文件复核
  （清单记相对路径，搬动不改哈希）。**收 junction 用 `cmd /c rmdir <link>`，不要 `rm -rf`**——
  工具可能跟随它删到真实 `target/`。同类后果的还有 `crabpad-tools styles`（写
  `backend/crates/crabpad-runtime/src/vline/native-styles.tbl`）：复算进 scratch 目录 + `cmp` 证明在场版本仍是当前 CSS 的产物，
  不能拿 `-SkipStyles` 当过关
- **血训速查（一句一条 = 改这块必须先知道的规则；批次叙事全文已于 2026-11-19 文档整理删除，
  git 历史可查；执行记录要点并入 docs/ 各模块 plan，A.x 判据全文见台账）**：
  - **绘制与命中必须消费同一份解析副本**：`z-index`/`display`/`pointer-events` 只在 resolve
    后的树里，拿 live 树做 `hit_test_deep` 会让越出导航矩形的下拉永远 miss
  - **布局测量与绘制必须同一套 `Attrs`**（measure 闭包曾漏 `font-family`：实测 171 vs 185，
    rect 按窄给、paint 按宽折行，单行高容器把第二行裁掉）——回归锁
    `layout_measure_and_paint_use_same_font_family`
  - `clickable` **只按按压族判**（click/mousedown/mouseup/dblclick）——按「带任意 `on*` 属性」
    判会让只挂 `@contextmenu` 的大容器吞掉每一次左键；`tap` 必须**单事件 + 带坐标**
  - `scale` 必须在 props **顶层**（`px()` 读 `overlayProps.scale`），塞进子对象静默退化成 1
    （症状 = 行高/字号减半）
  - overlay 挂载根（tag `OVL`）为继承 CSS 被映射成 `body` ⇒ 必须**只摘 `background`**，
    否则 `body{background:var(--chrome)}` 把整片 chrome 盖成不透明
  - Vue 单选 `setSelected` 只改 `selectedIndex`、不回写 `option.selected`（浏览器由原生 DOM
    联动）⇒ 假 DOM 必须自己三级兜底，否则永远选中第一项
  - **不可见节点也占盒**：`v-if` 关闭分支的注释锚点曾被建成零尺寸元素并被 flex `gap` 收费
    （面板多出 56 物理 px 空白）——`create_nodes` 跳过 `Kind::Comment`，锁
    `comment_nodes_do_not_consume_flex_gap`（影响所有含 `v-if` 的 flex 容器）
  - CSS 百分比 inset 写进 `calc()` 会**整条静默失效**（退化 `auto`）→ 偏移一律
    `left:100%` + `margin-left`；根节点 CSS key 的 tag 必须是 `body`（曾为 `"ROOT"`
    ⇒ `body` 规则永不命中、字号/字体继承断链）
  - 无边框窗的边界色不能复用 `--border`（那是贴自己底色的分隔线色），要向 `--text` 混 45%
    取中灰、画在**所有层之上**、最大化时不画；失焦时向 `--surface` 退 45%，渲染与像素闸共用
    同一函数 `frame_rgb_state`
  - 像素断言一律以 **BitBlt 桌面真值**为准：PrintWindow 会给无边框 winit 窗合成出**不存在的**
    系统标题栏，同一 exe 连拍采样差异实测 90.4% ⇒ 它只能回答「窗口在不在画」，
    UI 保真走 `--shot*`（宿主内存采样）
  - 建窗**只给尺寸不给位置**会被按层叠放置（200% DPI 上底边推到工作区外，而 32 帧回归全绿
    ——它拍的是客户区不是屏幕）→ 走 `appio::primary_work_area` + `place_in_work_area`，
    且尺寸按**请求值**算，别信建窗瞬间的 `inner_size()`（当场报 2160x1331、随后纠正到 1440）
  - **凡「状态变了但只有事件驱动才重绘」的视觉项，要在那条事件分支里主动 `request_redraw()`**
    （失焦描边变浅曾「写了不生效」：`WindowEvent::Focused` 只置标志 + 停闪，恰好掐断唯一帧源）
  - **凡「异步或外部事件能改视觉状态」的通道，出图窗口里要么关掉、要么由 harness 驱动**
    （人手把鼠标掠过 chrome 会经 `CursorMoved` → `refresh_hover` → 「`<nav>` 移出立即收起」
    把刚点开的下拉收掉，setup 与绿色轮逐字相同）——修 = 截图档独占指针
  - 面板「全透明」**先查编辑器层视口几何**（`editor_rect_from` 上缘取错 → 行号/文本整层盖住
    面板并吃掉点击），别先怪背景色；断言取 padding 必须读**解析后**的树（源码树未套 CSS/DPI，
    padding 恒 0 会假报越界）
  - 图像通道：**登记只在解析期**（`tree.rs` 见 `img[src]` 即 `note_src`）——paint 里登记 =
    自锁死（未解码 → 零盒 → paint 早退 → 永不登记）；uv 稳定性要 `generation` **+**
    `retains(keys)` 两条一起查（LRU 回收不 bump generation）；`Scene::set_images` **必须在
    `set_lines` 之后**（后者整份重置 stats）；离屏三档用 `load_sync_all` 同帧解完，
    **禁用于活窗口 UI 线程**
  - 全局 image store 是**进程态**：任何断言/排空全局队列的测试必须串行化（按 `BG_TEST_LOCK`
    先例加 `IMG_GLOBAL_LOCK`），否则会踩坏别处测试与 `clear_store()`
  - 取证手法：诊断须在 compose 同链路取（clone → resolve → layout → paint），直接 paint 未
    resolve 的树会退回缺省 13px 得出假结论；判像素前先确认图是**本轮**产物（陈旧 PNG 会把
    修好读成没修）；静态 SVG 走 `insertStaticContent` 旁路，图标缺属性只能从
    `renderer-ops.js` 的 HTML 片段解析器查
  - 插件通道三坑：① 假 URL 的 `origin` 不含末尾斜杠，手写 `origin + rel` 会拼出
    `https://app.localplugins/`（整批插件资源取不到）——相对段归一后必须补前导 `/`；
    ② `<script>` 必须**间接 eval**（`(0, eval)(code)`），直接 `eval` 会让 UMD 顶层
    `this` 不是 window、声明也不落全局；③ `__crabpadPluginAsset` 在 chrome 装载**之后**
    才注入，桩必须**调用时**再取全局（模块求值期缓存引用 = 永远拿不到）。
    `CRABPAD_DIAG_PLUGINS=1` 打印每条资源读取（url + 字节数）
- **`line-height` 是继承属性，引擎必须沿祖先取值**（2026-10-31 菜单居中批）：
  naive 把 `line-height: var(--n-option-height)`（34px）声明在选项**行**上，文字
  实际由**孙级文本叶**绘制。文本叶自身无声明时，布局测量与 paint 若各自退回
  `字号×1.4`（18.2），叶高 18 顶在行首 ⇒ 行内文字偏上 6.5 逻辑 px（用户报
  「文字不居中」）。修法 = `Tree::inherited_line_height(id)` 沿祖先取最近声明，
  **布局测量闭包与 paint 文本分支必须同口径调用**（测量/绘制不同源 = 折行/裁切
  的老血训同族）。同批：`cursor` 从「登记不消费」清单转出（`CursorKind` +
  `Style.cursor` + `VLayout.cursors` + 活窗沿祖先取最近值 → winit `set_cursor`）。
- **假 DOM 锚点节点必须带 `nextElementSibling`**（2026-10-31 naive select 批）：
  生产 Vue 的 Fragment 锚是**空文本节点**，slot-only 组件（vueuc `VResizeObserver`）
  的 `$el` 就是它，观察目标 = `$el.nextElementSibling`——文本/注释节点面缺这个键
  会拿到 `undefined`，`undefined !== null` 恒真 ⇒ 注册到 undefined ⇒ 回调永不触发
  ⇒ 虚拟列表量不到容器高、naive select 菜单**永远 0 行**（症状：白面板开出、
  选项整片缺席、diag 无任何错误）。修法 = `makeText`/`makeComment` 补
  `siblingOf(this, true)`（`packages/crabpad-sdk/vue-native/runtime/renderer-ops.js`）
- **naive 浮层的「收起」是 v-show 不是卸载**（同批）：naive SelectMenu 带
  `withDirectives([[vShow]])`，选后 `display:none` **元素仍在树上**（与真浏览器
  同语义）——判「菜单开着」必须查节点缺失**或** `style.display == none`，
  查「节点还在」会把关得好的一帧读成假红
- **VVirtualList 的选项行要等 ResizeObserver 喂过尺寸才进树**（同批）：naive
  select 菜单内容走 vueuc 虚拟列表，tap 后**立即**查树 = 永远 0 行；行选择/行
  断言必须在 compose 收敛环（setRects → flush RO → 重渲染）之后（帧 16 开、
  帧 17 选的帧序就是这么排的）
- **图片与组件支持以当前矩阵为准**：`ui/src/scaffold/COMPATIBILITY.md` / `CSS-SUPPORT.md`
  及 `backend/crates/crabpad-runtime/src/render/image.rs` 为当前权威。早期外部 SVG/动图/EXIF/
  object-fit/error 等缺口已被后续有界实现取代，不能拿旧结论判断当前版本；也不能把独立
  runtime 的合同自动算成产品活窗或 `PreviewPane` 完成。两个产品桩仍不在本次实现范围。
- **桥口径**：当前 host 分派 81 条（含 `licenseNotices`），旧架构 75 条逐项是历史台账；后端重组不改协议。
  会议迁移实现在 `backend/crates/crabpad-meeting/src/migration.rs`，宿主接线在
  `backend/crates/crabpad-host/src/appshell/meeting_host/storage.rs`。
- **自动迁移接线**：改会议存储根 ⇒ 宿主自动发起整根迁移（不再依赖用户点重试）。
  两个设置写入口（`settings_put` / `persist_meeting_settings`）用 `meeting_root_key()` 判定改根，
  命中 `queue_auto_migrate`，`pump_bridge` 在**回包投递完毕后** `flush_auto_migrate` 复用 A.24
  迁移面（后台线程 + `Deferred`）；进行中会议在 queue/flush 两处各拒一次。改这块务必保住
  「设置回包先于迁移回包」的顺序契约（锁 `bridge_meeting_settings_set_auto_migrates_default_root_into_new_path`）
  - `pump_bridge` 三条位置硬约束：① chrome 早退在派发前；② flush 在 `push_host(replies)` 之后；
    ③ `deliver_bg` 在 flush 之后。任一条移动都会让迁移结果抢在设置确认之前。
  - **并发门控** `MEETING_MIGRATE_BUSY` + `MigrateBusyGuard`（RAII 复位，panic 不卡死）：
    自动迁移不经前端，前端 `storageMigrationBusy` 挡不住并发；忙时回 `ok=false/retryable=true`。
  - **`apply_storage_migrate` 是并集语义**：只有「本次 `error` 为 null 且 `deleted=true`」的源才从
    `editor.meetingStorageHistory` 摘除；未出现在本次结果里的旧源必须保留——切勿改回整体覆盖
    （乱序回包会把失败源整片抹掉 ⇒ 迁移源静默丢失）。
  - 被活跃会议挡下的 pending **放回** `pending_auto_migrate`（等会议结束后下一次桥活动再发起），
    不静默丢弃。
  - **`meeting_storage_migrate` 返回 `(BridgeOutcome, bool)`**：第二项 = 是否真的发起。自动路径
    （`flush_auto_migrate`）被忙位拒绝时那条 `Reply` **无人投递**（`pump_bridge` 派发循环已跑完），
    必须据 `started` 把 target 放回 pending，否则「第二次改根时首次迁移还在跑」会静默丢掉这次
    自动迁移（复核第二轮 N1）。桥命令路径取 `.0` 照常投递拒绝包。
- **统一构建路径与清理**：`packages/crabpad-sdk/crabpad/lib/build-paths.cjs` 的 `resolveApplicationBuildPaths` 和 `resolveSdkBuildPaths` 统一解析仓库根与各自的构建目录；host `paths.rs` 和 tools `Repo::discover` 消费选定的 `CARGO_TARGET_DIR`，相对值按仓库根解释。正式构建先校验目录及祖先，拒绝源码重叠和链接，再清空各自的 target。`packages/crabpad-sdk/crabpad/build/clean-target.cjs` 不跟随 junction。
- **内存与并发保护**：应用发布总限时 10 分钟，SDK 无总限时。并发度未配置时按机器 RAM/核数推算（`cli/build-crabpad.cjs::deriveConcurrency`），`crabpad.config.cjs build.{cargoJobs,rustTestThreads,nodeTestWorkers}` 显式配置时优先；Node 测试 worker 数经 `CRABPAD_TEST_WORKERS` 下发、文件顺序经 `CRABPAD_NODE_TEST_ORDER` 最长优先。系统可用内存低于 4096 MiB 时停下并终止子进程树。这是并发/剩余可用内存保护，不是 4 GiB 的进程树硬上限。失败后不得续跑；测试阶段只能凭上条所述与当前输入完全一致的 SDK 测试状态收据跳过，不得凭任何其他旧收据跳测。
- **测试和工具目录边界**：产品全量发布由根 `crabpad.config.cjs` 配置，并通过 SDK 的 `cli/build-crabpad.cjs` 执行；CrabPad 产品配置与适配命令位于 SDK 的 `crabpad/` profile，其 `build/`、`check/`、`package/`、`reference/`、`tools/` 按职责放置产品实现。SDK 通用实现位于 `packages/crabpad-sdk/{build,testing,project,export,cli}/`，SDK 导出在 `packages/crabpad-sdk/cli/package-sdk.cjs`，回归在 `packages/crabpad-sdk/tests/`。CrabPad 专用 ASR、生成、物料与 Vue 原生工具统一位于 `packages/crabpad-sdk/crabpad/tools/`；仓库根不保留 `tests/` 或 `tools/`，也不保留重复转发器、`.ps1`、截图探针或临时诊断入口。
- **随包资产必须 fail-closed**：`packages/crabpad-sdk/crabpad/package/package-app.cjs` 校验必需字体、插件目录与 ASR 白名单后再拷贝，缺件立即中止，不静默跳过。字体授权/来源与哈希闸仍须分别维护；哈希一致不替代来源追溯。
- **闸门输出即证据**：FAIL 必须自带归因，复合判据拆成可定位的子项；只打印不参与成功终态的段落不能影响退出码。截图、窗口像素和桌面交互已从自动闸门移除，用户人工确认；不能把未执行的视觉面报告为自动 PASS。
- **历史 Windows 自动化约束**：旧 PowerShell 构建/活窗脚本已移除，现代构建、打包和测试统一走 Node.js；旧版 PS 5.1 空 `ExitCode`、ShellExecute 安全警告等经验仅作历史记录，不再作为当前执行入口或验收步骤。
- **本轮不做的两项（用户明示）**：宿主原生大文件窗口入口、两个桩（`EditorHost`/`PreviewPane`）
  ——均需用户决策或属组件面大工程。（插件系统执行形态已于 2026-10-23 按用户要求落地，
  见下条「插件体系」）

## 目录速览（当前权威）

| 路径 | 用途 |
|---|---|
| `Cargo.toml` / `Cargo.lock` / `.cargo/` | virtual workspace、唯一依赖锁与构建配置 |
| `backend/Cargo.toml` / `backend/build.rs` | 产品包名称/版本、Windows 图标资源编译；不内嵌全量 UI |
| `backend/src/` | main/lib 和 bin 薄入口；GUI 进 host::entry，工具 CLI 进 tools crate |
| `backend/crates/crabpad-assets/src/` | 清单与零依赖 SHA-256；runtime/meeting/tools 共用一份 |
| `backend/crates/crabpad-text/src/` | 编码/BOM/读写、格式化、五值文件格式名 |
| `backend/crates/crabpad-editor/src/` | Rope/事务/find/diff/Monarch/内核桥、黄金差分数据与算法 |
| `backend/crates/crabpad-workspace/src/` | 目录、大文件切片/图片服务、跨文件查找替换 |
| `backend/crates/crabpad-store/src/lib.rs` | 设置/会话/备份/缓存与既有数据根策略 |
| `backend/crates/crabpad-plugins/src/` | registry 和 id/内置/卸载 policy；不依赖 store/host |
| `backend/crates/crabpad-meeting/src/` | 模型/状态/时间/存储/设置/搜索/迁移、asr/、llm.rs |
| `backend/crates/crabpad-runtime/src/` | 通用 vline/render/input/IME/runner 与跨平台桌面底座（`platform`/`window`/`host_api`/`capabilities`）；PNG 在 render/shot.rs，examples/tests 由本 crate 持有 |
| `backend/crates/crabpad-stylec/src/` | 共享 CSS 解析/表编码，独立编译器壳与 tools styles 复用 |
| `backend/crates/crabpad-host/src/` | 产品 appio/appicon/mem/surface/vline 接线、entry/ 模式与 appshell/ 唯一状态/事件/桥/后台/绘制/截图 |
| `backend/crates/crabpad-tools/src/` | 真 QuickJS 装载、coverage/ledger、styles、资源/ASR、归档、stacking、黄金差分 CLI |
| `packages/crabpad-sdk/crabpad/tools/` | ASR、生成、检查和 Vue 原生编译工具；不放测试目录 |
| `crabpad.config.cjs` | 仓库应用入口与正式构建保护参数，由 SDK 构建入口读取 |
| `crabpad.js` / `ui/native/` / `ui/src/` | 五档 JS 真源、renderer/host shims、Vue 组件、协议镜像、styles.css |
| `ui/tests/` / `packages/crabpad-sdk/tests/` | 分别放 UI 业务用例、CrabPad 产品验收、SDK 回归和共享测试辅助 |
| `ui/public/plugins/` | 16 个系统语言插件真源；发布拷 exe 同级 plugins，不从外网读取 |
| `assets/` / `assets/fonts/` / `assets/licenses/` | 图标、两份 Noto+OFL、随包许可原文与 `sources.json`；ASR approved 缓存忽略规则保留 |
| `packages/crabpad-sdk/` | SDK CLI、共用 Vue/CSS-render 原生适配与 Vue 脚手架模板；生成项目仍使用 `native/vue-native/` 与 `native/cli.cjs` |
| `target/` | 缺省唯一构建目录，或明确选择的 CARGO_TARGET_DIR；`release/` 兼作成品目录（解压版 ZIP + 安装器 + SHA256SUMS）；清理前搬证据 |
| `docs/` | 八模块 design/ui/plan 和 native-runtime/parity-ledger；历史数字与本轮结果分开 |

依赖图：product → host/tools；host → 七个业务 crates + runtime；tools → host/assets/editor/meeting/stylec；
runtime → assets；workspace → editor/text；meeting → assets。业务无 host/render/QuickJS，host 无 tools/product
回边。脱仓 SDK 只复制 assets/runtime/stylec，字体显式外部提供；不能隐藏读取 checkout 的 UI/产品源码。

## 关键位置索引（写符号名，不写行号）

| 要看什么 | 去哪里 |
|---|---|
| 唯一状态 / 模式入口 | `backend/crates/crabpad-host/src/appshell/mod.rs`：`AppShell`；`backend/crates/crabpad-host/src/entry/cli.rs`：`run` |
| 事件循环 / 帧调度 | `backend/crates/crabpad-host/src/appshell/events.rs`；`backend/crates/crabpad-host/src/appshell/scheduler.rs`：`FrameScheduler` / `BlinkTicker` |
| 桥派发 / 顺序 | `backend/crates/crabpad-host/src/appshell/bridge.rs`：`pump_bridge` / `bridge_command`；chrome 早退 → push_host(replies) → flush_auto_migrate → deliver_bg |
| 会议存储 / 自动迁移 | `backend/crates/crabpad-meeting/src/migration.rs`：`migrate_meeting_sources` / `migrate_one_source` / `summarize_migration`；`backend/crates/crabpad-host/src/appshell/meeting_host/storage.rs`：queue_auto_migrate / flush_auto_migrate |
| 迁移结果并集 | `backend/crates/crabpad-host/src/appshell/meeting_host/messages.rs`：`apply_storage_migrate` |
| 菜单 / 浮层 / 层组合 | `backend/crates/crabpad-host/src/appshell/chrome.rs`：menu_items / open_menu / open_picker；`backend/crates/crabpad-host/src/appshell/compose.rs`：compose_layers / frame_rgb_state |
| 主题 / 字号 / 字体 | `backend/crates/crabpad-host/src/appshell/settings.rs`；`backend/crates/crabpad-runtime/src/render/theme.rs` |
| CSS / 规则表 | `backend/crates/crabpad-runtime/src/vline/cssrules.rs`：apply_path；同目录 native-styles.tbl / native-naive.tbl / product_sheet.rs；`backend/crates/crabpad-stylec/src/` |
| 布局 / 命中 / 测绘同源 | `backend/crates/crabpad-runtime/src/vline/layout.rs`：ScrollRange / apply_scroll / hit_test_deep；`backend/crates/crabpad-runtime/src/vline/paint.rs`：attrs_of；host input.rs 负责滚轮归属 |
| 图像 / 场景 | `backend/crates/crabpad-runtime/src/render/image.rs`：ImageStore / ImageAtlas / load_sync_all（活窗禁用）；`backend/crates/crabpad-runtime/src/render/scene.rs`：set_images 必须在 set_lines 后 |
| 编辑权威 / 内核桥 | `backend/crates/crabpad-editor/src/doc.rs` / `txn.rs` / `bridge.rs` / `monarch/`；同一 SharedDoc，不复制 rope |
| 平台差异与 SDK 底座 | `backend/crates/crabpad-runtime/src/{platform,window,host_api,capabilities}.rs`（通用底座）；`backend/crates/crabpad-host/src/appio.rs`：primary_work_area / place_in_work_area 及委托调用；同 crate mem.rs |
| 随包清单 / 哈希 / 候选 | `backend/crates/crabpad-assets/src/asset_manifest.rs` / `sha256.rs`；`backend/crates/crabpad-host/src/appshell/resources.rs`：bundle_candidates / resolve_bundle / fatal_asset |
| 安装器 / 成品发布 | `packages/crabpad-sdk/crabpad/package/build-installer-vline.cjs`：findIscc / verifyInstallerPayload / buildInstaller；同目录 `crabpad-vline.iss`、`publish-release.cjs`：publishRelease、`verify-installer-vline.cjs`：installerProbe；文件名单一来源 `crabpad/lib/release-names.cjs` |
| 并发 / 排程 / 清理策略 | `packages/crabpad-sdk/cli/build-crabpad.cjs`：deriveConcurrency / resolveBuildPolicy（未配置则按 RAM/核数推算）；`packages/crabpad-sdk/testing/test-runner.cjs`：resolveWorkers / orderTests；`packages/crabpad-sdk/crabpad-build.cjs`：rustTestArgs / testCommands；`crabpad/build/clean-target.cjs`：KEEP_SDK（保留 Cargo 缓存） |
| 插件注册 / policy / 真资源测试 | `backend/crates/crabpad-plugins/src/registry.rs`：load_at / list_payload / read_asset；同 crate policy.rs；`backend/tests/plugins.rs`；host resources.rs 注入根，不反向依赖 store |
| 截图 / PNG | `backend/crates/crabpad-host/src/appshell/shotreg.rs` 与 shotreg/：ShotState / shot_step / 子判据；`backend/crates/crabpad-runtime/src/render/shot.rs`：write |
| 闸门 / 工具 CLI | `backend/crates/crabpad-tools/src/`：check / coverage / styles / evidence / golden（`editor-golden`）；`backend/src/bin/` 只转 args 和 exit |
| 第三方许可证清单 | `packages/crabpad-sdk/licenses/license-materials.cjs`：captureCargo / writeDistribution / readDistribution（构建时从 Cargo 包表与 esbuild metafile 生成 `third-party/`）；`licenses/audit-scaffold-licenses.cjs`：jsPackages；`export/cargo-licenses.cjs`：cargoPackages |
| 闸门编排 | 根 `crabpad.config.cjs` / `packages/crabpad-sdk/cli/build-crabpad.cjs` / `packages/crabpad-sdk/crabpad/check/verify.cjs` / `packages/crabpad-sdk/crabpad/check/test.cjs`；`packages/crabpad-sdk/tests/build/verify-gates.test.cjs` 证明判据区分力 |

## 构建 / 验证（本机）

```sh
npm run release
```

此命令使用 `packages/.artifacts/crabpad-sdk/` 的已验证成品。首次构建或 SDK 输入变动时执行 `npm run sdk:build`。根 `crabpad.config.cjs` 指定应用入口、10 分钟应用发布上限和 4096 MiB 内存余量。SDK 先清理 `packages/target/` 的 scratch（tmp/verify/bundles 等）但保留 Cargo 缓存（`release/`、`tools-tests/`），依赖不再从零冷编，workspace crate 由 cargo fingerprint 自行重建；再编译和验证。验收通过后更新 `packages/.artifacts/crabpad-sdk/`。应用发布先清理根 `target/`：解压树落 `target/dist-app/crabpad-app-v<版本>/`，成品（`crabpad-app-v<版本>.zip`、`crabpad-app-v<版本>.exe`、`SHA256SUMS.txt`）由 `publish-release.cjs` 移入 `target/release/`，文件名单一来源 `packages/crabpad-sdk/crabpad/lib/release-names.cjs`。可通过 `CARGO_TARGET_DIR` 为本轮指定隔离目录。先归档需要长期保存的日志，再执行发布。

`node packages/crabpad-sdk/crabpad/check/verify.cjs` 只针对已构建 release 跑 14 项自动功能/结构检查；`npm --prefix ui test` 仅跑统一 Node 测试集。截图、活窗和视觉对照由用户人工验证；它们不会被统计成自动 PASS。不要从同一轮收据跳过失败测试，也不要以单独 `cargo test --lib` 代替 `--workspace --all-targets`。

> 应用发布使用已验证的预编译 Rust，生成本轮 bundle 后逐字节核对 CSS 规则表并封印 bundle，再完成验收和组包。正式构建失败或超时后停止并保留本轮证据。

## 工作方式建议

- **先读代码再动手**，动完**给验证**（跑了什么命令、什么结果，别只说「应该没问题」）。
- **单步单任务**：一次一个可验证小改动；渲染/事件模型改动必须跑 `verify.cjs` + 活窗口冒烟。
- **拆分按同域聚拢，不按行数判**：本次已拆入 host appshell/entry 和独立业务 crates。
  `ShotState` / `shot_step` 与截图子判据在 host shotreg，同一状态不克隆成第二套。
  后续拆分要核对原测试正文、帧表与 verdict，不删除测试来凑绿；薄 Cargo 入口不再加空抽象。
- **测试按证明边界组织**：纯算法在 owner crate 就地测；CLI/退出码、真实 GPU、脱仓源码包、
  真实作者链、活窗与跨引擎各有行为探针。小测试可以注入 IO/时钟/输出，不可把夹具冒充
  真捕获或把零测试成功当通过。长编译与测试预算分开，完整 all-targets 分母不能缩。
- **测试性能原则**：跨用例逐字节相同的夹具/脚手架/捕获在文件级 `before` 建一次、每例私有克隆
  （`cpSync`/深拷贝），变异只落在私有副本上；不在每例重建相同输入，不对未变祖先反复校验；
  子进程/编译按文件或套件级共享（cargo `--examples`/`--no-run` 预热、在场 stylec 直接用）；
  长文件拆分让 worker 填满；runner 按上轮收据逐文件时长最长优先排程；offscreen example
  矩阵经并发对照后不持 `gpu-renderer` 锁（窗口类仍持）。每个结构改动配塌样（改共享基底一字节
  → 依赖用例仍以原归因失败），用例数与断言逐条不变。
- **第三方许可证清单按主流做法在构建时生成（2026-12-01 起）**：`license-materials.cjs` 从依赖图
  （Cargo 包表 + esbuild metafile 里实际消费的 npm 包）生成 `third-party/`（inventory.json + 许可原文 +
  NOTICES.md）随包分发；`native/components.tbl` 是 UI 编译步骤的普通构建产物。已退役「生成物料」证明链
  （自指校验器、A/B 逐字节复现、collect/trace/check 工具与 `assets/licenses/generated-components/`，
  git 历史可查；清单归档 `.tmp/test-evidence/2026-12-01-materials-retirement/`）。
  `licensesComplete:false`、`runtimeVerified:false`、CANDIDATE_ONLY 与「清单不是再分发放行」的边界保留。
- **改判据的那一批必须留红样**：新闸门/新断言落地时，同批附一条「它塌起来长什么样」的
  探针或日志，进批次上下文留底（`target/verify/batch*-context/` 先例）。
- **如遇冲突先问**：方案与协议/模块边界/依赖新增/删文件冲突时先请示，不要自作主张。

## 本文件不放什么（去哪里看）

| 要查的东西 | 位置 |
|---|---|
| 各模块设计/交互/实施状态 | `docs/<模块>/{design,ui,plan}.md`（八模块，见 docs/README.md） |
| 逐条 parity 台账与 A.x 判据 | `docs/native-runtime/parity-ledger.md` |
| 旧 WebView2 宿主的分期记录 | git 历史（2026-11-19 文档整理删除；**代码**在分支 `release/webview2`） |
| 保真/打包设计要点 | `docs/build-release/design.md` |
| 某一轮的真实日志/截图/单测输出 | `.tmp/test-evidence/<批次>/`（archive-evidence 产物；历史批次已清理） |
| 最近改了什么 | `git log` / `CHANGELOG.md`（不要靠本文件推断现状） |

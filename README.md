# 🦀 CrabPad — 轻量文本编辑器

**Rust 原生宿主 + wgpu 自绘 + QuickJS 中的 Vue 3 运行时**。不使用 Chrome、Chromium 或 WebView2 作为产品运行时；Vue 组件通过原生适配层生成节点操作，Rust 负责布局、绘制、编辑与业务服务。

跨平台是路线约束，**目前只在 Windows/MSVC 上验证**。分发是目录包，不是单文件 exe：单一前端入口 `app.cjs`、样式表、字体、插件与本地 ASR 资产放在 `crabpad.exe` 同级（安装器只是把这棵树作为载荷编进单个 Setup exe，装完仍是同一布局）。缺少运行必需资产时给出可读错误，不借旧副本静默回退。

> 本仓库 `te` 是运行在独立宿主仓库 `../crabkit`（可用 `CRABPAD_SDK_DIR` 覆盖）之上的标准桌面业务应用。原混合单仓已于 2026-12-22 彻底拆为两个物理独立的同级仓库：`crabpad-sdk` 独占窗口生命周期、QuickJS/wgpu/cosmic-text 运行时、样式编译器、资产清单与统一 CLI；本仓只保留业务 crate、业务装配层与产品资产。构建、封印、门禁、打包与安装器生成全部由 SDK CLI 驱动，本仓不保留任何平行构建脚本。

## 架构与职责

```text
Cargo.toml / Cargo.lock / .cargo/     应用 workspace、锁文件与 Cargo 配置
build.rs                              只声明 crabpad.exe 身份（机制在 SDK crabpad-assets）
src/main.rs / src/lib.rs              GUI 入口 → crabpad_app::run
crates/
  crabpad-text                        编码/BOM、文件读写、格式化与文件格式元数据
  crabpad-editor                      RopeDoc/事务/导航/查找/diff/Monarch/内核桥/黄金差分算法
  crabpad-workspace                   目录枚举、大文件切片、跨文件查找替换
  crabpad-store                       设置、会话、备份、恢复、数据根与缓存持久化
  crabpad-plugins                     清单、语言注册、插件资产与卸载策略
  crabpad-meeting                     状态/存储/迁移/设置/转写/ASR/LLM
  crabpad-app                         产品窗口、平台服务、编辑表面与业务接线（接入 SDK RuntimeHost/AppHost，77 条业务命令）
  crabpad-check                       装载预检、覆盖率、资源对账、归档与黄金差分 CLI
ui/                                   Vue 组件、协议镜像、插件真源、原生 JS 适配（ui/src/native）与 tests/
assets/                               产品图标（crabpad.ico / crabpad.rc）、ASR 模型语料与产品分发许可审批
installer/                            Inno Setup 语言文件与包内 README 模板
tests/                                产品/架构 Node 测试与 Rust 集成测试（tests/product/、tests/architecture/）
tools/                                ASR 模型分片、覆盖率口径锁、函数移植等专用 Python 工具
crabpad.config.cjs                    应用唯一清单（入口、窗口、rust、assets、verifyGates、nodeTests、licenses、installer、build）
cli.cjs / package.json                薄转发至 ../crabkit CLI 的唯一入口
../crabkit/                       独立 SDK 宿主仓库（crabpad-assets / crabpad-runtime / crabpad-stylec 与 CLI）
```

业务 `src/` 只保留 Cargo 必需入口与组合导出。六个独立业务 crate 不依赖 `crabpad-app`、`crabpad-runtime`、wgpu、winit 或 QuickJS；`crabpad-app` 消费业务与 SDK 运行时；`crabpad-check` 可以消费真实装载链，`crabpad-app` 不反向依赖 `crabpad-check`。

SDK 运行时统一持有帧调度、绘制合成、表单几何、运行时事件循环、平台文件/链接/内存服务、窗口落位与图标选择、PNG/RGB/阴影像素原语；`crabpad-app` 只保留 CrabPad 产品接线、样式表、截图帧表与报告口径，不直接依赖 `winit` 或 `windows-sys`。

主壳位于 `crates/crabpad-app/src/appshell/`，按桥编排、后台回投递、文档、设置、工作区、会议接线、事件、绘制、调度、资源与截图 harness 聚拢。`AppShell` 持有唯一会话与可变状态；拆文件不是复制状态或协议。前端单入口是 `ui/src/main.ts`：先注入 `ui/src/native/editor-shim.js` 与 `crabpad-ui` 别名，再调用 SDK `mountNative(App, { setupApp, overlays, extendVline, physicalOutsideTap })` 挂载主壳与浮层。

## 功能与边界

- 多标签编辑、Rust 文本权威、撤销/重做、查找替换、diff、Monarch 16 语言高亮。
- UTF-8/GBK/UTF-16 编码检测与写回、BOM 可见可控；保存保持输入形态，除非用户显式修改。
- JSON/JSONC、SQL、Markdown、XML 格式化；跨文件查找替换与大文件流式切片在 Rust。
- 工作区目录树、最近工作区与别名、设置、会话恢复、备份与恢复横幅。
- 无边框窗口、DPI、主题、菜单与 Naive 派生组件的有界原生适配。
- 会议手工记录与语音区域、内嵌 sherpa-onnx/SenseVoice、WASAPI 录音与回放、LLM 总结、历史检索和存储根迁移。
- 插件静态贡献与 `main.js` 的 `activate(ctx)`；本地资产读取，不提供网络插件市场。

**不能把桥命令分派当作完整 UI 验收。** 旧架构 75 条入站命令仍逐项对账；现有原生命令另有扩展，拆仓不新增或改名协议。
大文件服务已实现，但原生大文件窗口入口尚未接线；`EditorHost`/`PreviewPane` 的产品预览面仍有明确边界。
完整 CSS/浏览器兼容、其他组件库、非 Windows、干净机器分发、再分发许可终审和现场会议效果不能由单测代替。

详细能力与状态见 [模块文档](docs/README.md)、[功能对齐台账](docs/native-runtime/parity-ledger.md) 与 SDK 仓的脚手架兼容说明（`../crabkit/docs/scaffold/COMPATIBILITY.md`）。

## 构建与验证

两个仓库分别构建，先 SDK 后应用：

```sh
npm --prefix ../crabkit run build       # 构建并导出已验证 SDK（源码变动或首次时）
npm run release                             # 本仓：编译、测试、门禁、打包、安装器、SHA256SUMS
```

- **SDK 构建**（在 `../crabkit`）：编译与测试 `crabpad-assets` / `crabpad-runtime` / `crabpad-stylec` 及其 Node 用例，通过后发布成品到 `<sdk>/.artifacts/crabpad-sdk/`，测试收据在 `<sdk>/.artifacts/sdk-test-state.json`。源码身份、平台、工具链与测试命令未变时可跳过测试；`npm --prefix ../crabkit run build -- --force` 强制重跑。SDK 构建不设总时限，修改本仓业务代码不会使 SDK 失效。
- **应用发布**（在 `te` 根目录）：`npm run release` 先校验已导出的 SDK 成品，再按 `crabpad.config.cjs` 执行 Cargo Release 编译（`crabpad.exe` / `crabpad-check.exe`）、单一入口 `app.cjs` + `author.tbl` 编译、产品 Rust 测试、12 项业务自动验收、产品 Node 测试、目录包 / 三方许可证 / 便携 `.zip` / Inno Setup `.exe` / `SHA256SUMS.txt` 产出。总限时 10 分钟；系统可用内存低于 4096 MiB 立即熔断。支持 `--no-installer` 跳过安装器、`--installer-probe` 追加静默安装逐文件比对（写 HKCU 卸载键，需在非沙箱终端运行）。
- 日常命令：`npm test`（产品 Rust + Node 测试）、`npm run verify`（只跑 12 项业务门禁）、`npm run package`（前端 + 目录包）、`npm run bundle`（完整打包出版），均转发同一个 SDK CLI。`CRABPAD_SDK_DIR` 可指向另一份已验证 SDK；`CARGO_TARGET_DIR` 非空时可为该轮选择独立 target 目录，相对路径按仓库根解析。

流水线产物：前端构建落 `target/build/<build-id>/`（`app.cjs` 首部带 build id，`target/current.txt` 指向当前构建；`author.tbl`、`components.tbl`、`build-id.txt`、`native.config.json`、`fonts/`、`assets.manifest.json` 同目录）；解压树 `target/dist-app/crabpad-app-v<版本>/`（= ZIP 内容 = 安装器载荷源）；成品 `target/release/crabpad-app-v<版本>.zip`、`crabpad-app-v<版本>.exe` 与 `SHA256SUMS.txt`。字体等公共输入由 SDK 成品 `native/fonts` 提供并随构建输出封印，本仓不再保留重复字体副本。

产品样式表只有一条来源：SDK `crabpad-stylec --compile-ui ui/src` 把 `ui/src` 编成 `author.tbl`。Rust 侧由 `crates/crabpad-app/build.rs` 在编译期调同一个编译器生成进 `OUT_DIR`（仓库内不签入任何 `.tbl` 副本），运行时优先吃包内那份 `author.tbl`。改 CSS 后重编 Rust 即生效：表随源码走，没有第二份可漂移的签入文件。

### 测试

- `ui/tests/*.test.mjs`：产品业务域 Node 测试（文档、表单控件、日志查看、会议、预览、跨文件搜索）；`npm --prefix ui test` 或 `npm test` 均可运行。
- `tests/`：本仓产品/架构 Node 测试（如 `tests/architecture/business-domain-graph.test.cjs` 业务领域依赖守卫）；由 `crabpad.config.cjs` 的 `nodeTests.roots` 声明，SDK 测试执行器逐文件收据落 `target/verify/`。
- Rust 测试：九个业务 crate 的 `--all-targets` 测试集（`crabpad.config.cjs` 的 `rust.tests`），`tests/product/` 是合并后的集成测试入口。
- SDK 自身的构建、编译器、运行时、脚手架与执行器测试在 `../crabkit/tests/`，由 SDK 构建运行。

### 自动验收门禁（12 项，配置在 `crabpad.config.cjs` 的 `verifyGates`）

`crabpad-check` 的 `check-bridge`、`check-app`、`check-kernel`、`check-stores`、`coverage-bridge`、`coverage-reach`、`ledger-complete`、`coverage-sheet`，两次 `check-asr`（资产清点与中文内容 `assets/asr/fixtures/zh-verify-16k.wav`）、Python 口径锁 `tools/check/check-coverage-tools.py`，以及 `vue-tsc --noEmit --project ui/tsconfig.typecheck.json`。**截图、窗口图像与交互保真不再作为自动闸门，由人工验证**；旧 Browser Use / webref 专项工具已随旧架构退役。验证原始输出与终态留在 `<target>/verify/logs/` 与 `<target>/verify/verdict.txt`。

需要长期保留证据时，用 `target\release\crabpad-check.exe archive-evidence <批次标签> --root .` 把结论与日志归档到 `.tmp/test-evidence/<批次标签>/` 并生成校验和；再次执行正式发布前先归档。清理安全可用 `npm run clean:sdk-cache` 或 SDK 的 `build/clean-target.cjs --check-only` 预检；存在受保护的采集材料、链接或异常目录时正式清理会拒绝继续。

## 配置驱动的工具位置

根 `crabpad.config.cjs` 是本仓唯一清单：

- `rust`：主包 `crabpad`、检查器 `crabpad-check`、测试 crate 列表、样式表对账项；
- `assets`：随包资产步骤（`asr-assets` 清点）、资产树（`assets/asr/approved/v1` → `asr`，跳过 `.mimosa` 与 `model.int8.onnx.parts`，必需文件缺失即失败）、包内文件/文本/插件树（`installer/package-README.md` → `README.md`，`Data/portable.marker`，`ui/public/plugins` → `plugins`）；
- `verifyGates`、`nodeTests`、`licenses`（产品分发审批与许可来源索引）、`installer`（Inno 语言、README、图标、是否编译）与 `build`（10 分钟、4096 MiB）。

ASR 分片工具 `tools/asr/model_parts.py`、覆盖率口径锁 `tools/check/check-coverage-tools.py` 保留在 `tools/`，由上述门禁或人工按需调用，不是构建脚本。SDK 侧通用构建、测试、脚手架、参考工具在 `../crabkit/{build,check,testing,project,licenses,export,tools,reference,docs,examples}`；唯一命令行入口是 SDK 的 `cli/crabpad-sdk.cjs`（本仓 `cli.cjs` 只转发）。

## 脚手架与许可证清单

```powershell
node ../crabkit/.artifacts/crabpad-sdk/cli/crabpad-sdk.cjs init <应用目录>
# 在生成项目内，安装依赖后通过 native/cli.cjs 执行 dev/test/build/run/package/bundle
```

可以把已验证 SDK 的整个成品目录复制到工作区之外，继续使用其中的 CLI。发布命令、用例写法与本地分发限制见 SDK 仓 `../crabkit/README.md`。生成项目采用 `native/cli.cjs`、`native/components.tbl`、`bin/`、`target/build/` 和 `target/package/`；失败保留 `INCOMPLETE.txt`，dev/build/package 都拒绝未完成项目。

第三方许可证清单在打包时从依赖图生成：Cargo 包表（SDK `export/cargo-licenses.cjs`）与 esbuild metafile 里实际消费的 npm 包（SDK `licenses/audit-scaffold-licenses.cjs`）→ `third-party/`（inventory.json、许可原文、NOTICES.md），实现在 SDK `licenses/license-materials.cjs`。`components.tbl` 是 UI 编译步骤的普通构建产物。许可证清单不等于完整再分发审核或法律放行。

## 安装与数据

`npm run release` 在应用测试与自动验收通过后生成目录包/ZIP 与 Inno Setup 安装器（`-- --no-installer` 跳过安装器），成品统一落 `target/release/`；版本来自根 `Cargo.toml`（`crabpad.config.cjs` 可覆写安装器/应用元数据）。包内必需字体、插件和 ASR 资产先校验再拷贝，缺件即中止。实际体积随本轮资产与构建记录报告，不拿历史体积作为当前结论。

设置数据根保持现有策略：`CRABPAD_DATA_ROOT` 显式覆盖；便携包 `Data/portable.marker` 存在时用包内 `Data/`，否则使用 `%APPDATA%/CrabPadVline`。随包依赖位于安装目录，不意味着这次拆仓改变用户数据策略。

## 环境备忘

- 构建入口使用 Node.js 等待真实子进程退出并传递非零码；不保留 Windows `.ps1` 构建/测试脚本。退出码 124 = 总时限到期，125 = 内存余量不足熔断。
- 测试运行生成的临时数据统一写入所选 `<target>/tmp`；`TEMP/TMP/CRABPAD_TEST_TMP` 由 SDK 构建入口绑定，归档验收证据仍按规则放在 `.tmp/test-evidence/`；杀毒锁定或权限错误如实报告，不删闸门绕过。
- 桌面像素真值用 BitBlt，PrintWindow 只能帮助判断窗口是否在画；由当前模型直接看图，不默认外传。
- 守则、符号索引与已知陷阱见 [AGENTS.md](AGENTS.md)。

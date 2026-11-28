# 🦀 CrabPad — 轻量文本编辑器

**Rust 原生宿主 + wgpu 自绘 + QuickJS 中的 Vue 3 运行时**。不使用 Chrome、Chromium 或 WebView2 作为产品运行时；Vue 组件通过原生适配层生成节点操作，Rust 负责布局、绘制、编辑与业务服务。

跨平台是路线约束，**目前只在 Windows/MSVC 上验证**。分发是目录包，不是单文件 exe：bundle、字体、插件与本地 ASR 资产放在 `crabpad.exe` 同级。缺少运行必需资产时给出可读错误，不借旧副本静默回退。

> 旧 WebView2 架构留底在 `release/webview2`，不拷回当前工作树。2026-11 后端重组将所有 Rust 编译入口与实现归入 `backend/`；根目录保留工作区、UI、资产与全仓构建编排。

## 架构与职责

```text
Cargo.toml / Cargo.lock / .cargo/     唯一工作区、锁文件与 Cargo 配置
backend/
  Cargo.toml / build.rs              crabpad 产品组合包与 Windows 图标资源
  src/main.rs                       GUI 入口 → crabpad_host::entry::run
  src/bin/crabpad-tools.rs           工具入口 → crabpad_tools::main
  src/bin/k0.rs                      K0 入口 → crabpad_tools::k0::main
  crates/
    crabpad-assets                  清单与 SHA-256；无窗口或 JS 依赖
    crabpad-text                    编码/BOM、文件读写、格式化与文件格式元数据
    crabpad-editor                  RopeDoc/事务/导航/查找/diff/Monarch/内核桥/K0 算法
    crabpad-workspace               目录枚举、大文件切片、跨文件查找替换
    crabpad-store                   设置、会话、备份、恢复、数据根与缓存持久化
    crabpad-plugins                 清单、语言注册、插件资产与卸载策略
    crabpad-meeting                 状态/存储/迁移/设置/转写/ASR/LLM
    crabpad-runtime                 通用 QuickJS/V 线布局绘制/输入与独立运行器
    crabpad-stylec                  CSS 解析与原生规则表编码
    crabpad-host                    产品窗口、平台服务、编辑表面与业务接线
    crabpad-tools                   装载预检、覆盖率、资源对账、归档与 K0 CLI
  tools/                            后端专项脚手架、物料工具、测试与作者夹具
ui/                                 Vue 组件、协议、插件真源与原生 JS 适配
platform/                           Vue/CSS-render 原生出口
assets/                             字体、图标、许可材料与 ASR 资产
tools/                              全仓构建/打包/窗口与跨引擎验证编排
target/                             默认构建输出；不入库
```

产品 `src/` 只保留 Cargo 必需入口与组合导出，不堆放业务实现，也不为了“零文件”再包一层空代理。
七个业务 crates 不依赖产品、wgpu、winit 或 QuickJS；通用运行时不依赖编辑器或会议服务。
宿主消费业务与运行时，工具可以消费宿主的真实装载链，宿主不反向依赖工具。

主壳位于 `backend/crates/crabpad-host/src/appshell/`，按桥编排、后台回投递、文档、设置、工作区、会议接线、事件、绘制、调度、资源与截图 harness 聚拢。
`AppShell` 仍持有唯一会话与可变状态；拆文件不是复制状态或协议。

## 功能与边界

- 多标签编辑、Rust 文本权威、撤销/重做、查找替换、diff、Monarch 16 语言高亮。
- UTF-8/GBK/UTF-16 编码检测与写回、BOM 可见可控；保存保持输入形态，除非用户显式修改。
- JSON/JSONC、SQL、Markdown、XML 格式化；跨文件查找替换与大文件流式切片在 Rust。
- 工作区目录树、最近工作区与别名、设置、会话恢复、备份与恢复横幅。
- 无边框窗口、DPI、主题、菜单与 Naive 派生组件的有界原生适配。
- 会议手工记录与语音区域、内嵌 sherpa-onnx/SenseVoice、WASAPI 录音与回放、LLM 总结、历史检索和存储根迁移。
- 插件静态贡献与 `main.js` 的 `activate(ctx)`；本地资产读取，不提供网络插件市场。

**不能把桥命令分派当作完整 UI 验收。** 旧架构 75 条入站命令仍逐项对账；现有原生命令另有扩展，重组不新增或改名协议。
大文件服务已实现，但原生大文件窗口入口尚未接线；`EditorHost`/`PreviewPane` 的产品预览面仍有明确边界。
完整 CSS/浏览器兼容、其他组件库、非 Windows、干净机器分发、再分发许可终审和现场会议效果不能由单测代替。

详细能力与状态见 [模块文档](docs/README.md)、[功能对齐台账](docs/native-runtime/parity-ledger.md) 和 [脚手架兼容说明](ui/src/scaffold/COMPATIBILITY.md)。

## 构建

需要已缓存的 Rust stable MSVC 与 UI npm 依赖。当前工程只使用 `--release`；debug 的 QuickJS C 编译在本机环境不可用。

```powershell
rustup default stable-x86_64-pc-windows-msvc
# 第一段：选定空的构建目录，从零构建、跑 workspace all-targets，准备本轮采集页；不组包
pwsh -File tools/build-all.ps1 -PrepareChecks -Test
# 按输出用官方 Browser Use 采集 Webref 六帧和 layout 102 配对，使用本轮 runId。
# 第二段：保持相同 CARGO_TARGET_DIR，不清理、不重建；完整验收绿后才组包
pwsh -File tools/build-all.ps1 -FinishChecks
```

准备成功不等于验收通过。已有采集先归档或另选 `target/` 下新的子目录；不要靠移动旧图、改清单或 `-SkipClean` 接续另一代构建。两份结果的位置及续验规则见[构建与发布设计](docs/build-release/design.md#正式验收分两段)。

工作区根 `Cargo.toml` 是 virtual workspace，`default-members = ["backend"]`。
裸 Cargo 命令保留产品默认目标；**全仓构建或测试必须加 `--workspace`**。
需要单独排查时，在仓库根执行：

```powershell
$repoRoot = (Resolve-Path $PWD).Path
. .\tools\build-paths.ps1
$targetDir = (Resolve-BuildPaths $repoRoot).Target
$env:CARGO_TARGET_DIR = $targetDir
$testTmp = Join-Path $targetDir 'tmp'
$env:TEMP = $testTmp
$env:TMP = $testTmp
$env:CRABPAD_TEST_TMP = $testTmp
New-Item -ItemType Directory -Force $env:TEMP | Out-Null
node tools/build-ui.cjs
cargo build --offline --locked --release -p crabpad --bin crabpad-tools
target/release/crabpad-tools.exe styles
# 规则表更新后重编消费它的 Rust
cargo build --offline --locked --release --workspace
node tools/seal-bundles.cjs
```

五档 JS 产物统一在 `<target>/bundles/`；源码入口是根 `crabpad.js` 和 `ui/native/entries/`。
规则表在 `backend/crates/crabpad-runtime/src/vline/native-*.tbl`，仍是编译期资源；随包 bundle 则从磁盘装载。
手工重打 bundle 后必须重新封印，build-id、banner、manifest 必须一致。

`CARGO_TARGET_DIR` 未设或为空时使用仓库 `target/`；相对值按**工作区根**解释。
从 `backend/` 或外部目录驱动脚本不改变产物位置；PowerShell 入口通过 `tools/build-paths.ps1` 统一绑定工具、bundle、目录包和安装器。
清理和打包拒绝源目录、仓库/磁盘根、输出重叠及链接树，先检查再删除。

## 验证与证据

```powershell
cargo test --offline --locked --release --workspace --lib
cargo test --offline --locked --release --workspace --bins
# integration 与 examples 不在 --lib/--bins 的分母里
cargo test --offline --locked --release --workspace --all-targets -- --test-threads=1
node --test --test-concurrency=1 "tools/tests/*.test.cjs" "backend/tools/tests/*.test.cjs"
npm --prefix ui test
node tools/verify.cjs
pwsh -File tools/smoke-window.ps1 -Suite all -WaitSec 20
```

`verify.cjs` 保留 **18 项**：五个真实 QuickJS 装载预检、四个覆盖率/台账工具、Python 口径锁、两目录全部 Node 测试、三套截图、两条 ASR 探针、webref 与 layout。
截图档按“退出码正常且 stdout verdict 为真”双闸判断；缺二进制、缺浏览器采集、错来源封印均是 FAIL，不缩分母。
webref/layout 只接受官方 Browser Use 的真实采集，不从 shell 启动浏览器；layout 是 34 案例 × DPI 1/1.5/2，共 102 配对。

原始输出留在 `<target>/verify/logs/`，汇总为 `verdict.txt`。
验收后用 `crabpad-tools.exe archive-evidence <批次标签>` 归档到 `.tmp/test-evidence/`，并复核清单哈希；编译前另保全局部 RED/GREEN 和不可再生记录。
缺结论、日志数不符、打包对账缺件或已有非空归档目录都会拒绝。
默认 `node tools/clean-target.cjs` 保留最新 release/bundles/webref/layoutref/样式报告，`--all` 也清构建资产；清理不是验证通过记录。

脱仓运行时验证：`node --test tools/tests/runtime-source-package.test.cjs` 只复制 assets/runtime/stylec 三个源码包与锁文件，在独立工作区执行全部 Cargo targets；字体明确从工作区外提供，四个父工作区二进制身份不能改变。

## 脚手架与物料

```powershell
node backend/tools/create-scaffold.cjs target/my-starter
# 在生成项目内，安装依赖后通过 native/cli.cjs 执行 dev/build/run/package
```

后端专项实现与自测位于 `backend/tools/`。根 `tools/create-scaffold.cjs` 等保留兼容入口，导出同一个实现，不复制算法。
生成项目仍采用 `native/cli.cjs`、`native/components.tbl`、`bin/`、`target/build/` 和 `target/package/`，不把仓库的 `backend/` 前缀塞进作者项目。
失败保留 `INCOMPLETE.txt`，dev/build/package 都拒绝未完成项目。

当前物料链是实际 A/B 生成 → 七个独立模块来源/磁盘证明 → `prepareGeneratedComponentCapture` → `captureGeneratedMaterials` 唯一提升口。
工具在 `backend/tools/{collect-generated-components,check-generated-modules,trace-generated-modules,capture-generated-components}.cjs`；真实原件与旧记录不手工改写。
模块来源证明不等于完整 OS/非模块读闭包、历史生成认证或法律放行。候选保持 `CANDIDATE_ONLY`、`runtimeVerified:false`、`licensesComplete:false`。

## 安装与数据

`tools/build-all.ps1 -FinishChecks -Installer` 在本轮闸门通过后生成目录包/zip及 Inno Setup 安装器；版本来自 `backend/Cargo.toml`。
包内必需字体、插件和 ASR 资产先校验再拷贝，缺件即中止。实际体积随本轮资产与构建记录报告，不拿历史体积作为当前结论。

设置数据根保持现有策略：`CRABPAD_DATA_ROOT` 显式覆盖；便携包 `Data/portable.marker` 存在时用包内 `Data/`，否则使用 `%APPDATA%/CrabPadVline`。
随包依赖位于安装目录，不意味着这次重组改变用户数据策略。

## 环境备忘

- 中文 PowerShell 文件必须 UTF-8 BOM；GUI 子程序必须等待真实退出。
  `Invoke-WaitedBuildProcess` 使用 `ProcessStartInfo`、`UseShellExecute=false`，不要用 PS 5.1 的空 `ExitCode` 或陈旧 `$LASTEXITCODE`。
- 测试运行生成的临时数据统一写入所选 `<target>/tmp`；`TEMP/TMP/CRABPAD_TEST_TMP` 由 `build-all.ps1` 绑定，归档验收证据仍按规则放在 `.tmp/test-evidence/`；杀毒锁定或权限错误如实报告，不删闸门绕过
- 桌面像素真值用 BitBlt，PrintWindow 只能帮助判断窗口是否在画；由当前模型直接看图，不默认外传。
- 守则、符号索引与已知陷阱见 [AGENTS.md](AGENTS.md)。

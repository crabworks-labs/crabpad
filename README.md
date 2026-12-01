# 🦀 CrabPad — 轻量文本编辑器

**Rust 原生宿主 + wgpu 自绘 + QuickJS 中的 Vue 3 运行时**。不使用 Chrome、Chromium 或 WebView2 作为产品运行时；Vue 组件通过原生适配层生成节点操作，Rust 负责布局、绘制、编辑与业务服务。

跨平台是路线约束，**目前只在 Windows/MSVC 上验证**。分发是目录包，不是单文件 exe：bundle、字体、插件与本地 ASR 资产放在 `crabpad.exe` 同级（安装器只是把这棵树作为载荷编进单个 Setup exe，装完仍是同一布局）。缺少运行必需资产时给出可读错误，不借旧副本静默回退。

> 旧 WebView2 架构留底在 `release/webview2`，不拷回当前工作树。2026-11 后端重组将所有 Rust 编译入口与实现归入 `backend/`；通用构建、测试和脚手架能力统一由 `packages/crabpad-sdk/` 提供，根配置为 `crabpad.config.cjs`。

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
ui/                                 Vue 组件、协议、插件真源、原生 JS 适配与 tests/ 测试目录
packages/crabpad-sdk/               SDK 通用构建/测试/脚手架实现与 CrabPad 项目配置
assets/                             字体、图标、许可材料与 ASR 资产
crabpad.config.cjs                  应用入口和正式构建保护参数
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

## 构建与验证

SDK 和应用分别构建：

```sh
npm run sdk:build
npm run release
```

- `npm run sdk:build` 编译 Rust、执行 Rust 工作区全部 targets 测试和 SDK Node 用例，通过后更新 `packages/.artifacts/crabpad-sdk/`。SDK 构建不设总时限。共享源码、Rust 或编入二进制的资源发生变化时重跑。测试通过状态记录在 `packages/.artifacts/sdk-test-state.json`：源码身份、平台、工具链和测试命令都没变时，再次执行会跳过两组测试（成品仍有效时整轮秒级报 up to date）；任何一项变化、收据缺失或损坏都会完整重跑；`npm run sdk:build -- --force` 强制重跑。
- `npm run release` 校验并复用 SDK 成品，重建五档 JS bundle、核对 CSS 规则表、封印 bundle、完成应用验收，输出目录包与 ZIP，默认生成 Inno Setup 安装器，并把解压版 `crabpad-app-v<版本>.zip` 与安装器 `crabpad-app-v<版本>.exe` 移入 `target/release/`（附 `SHA256SUMS.txt`）。限时 10 分钟。运行目录包中的 `crabpad.exe` 即可启动。`-- --no-installer` 显式跳过安装器；`-- --installer-probe` 追加静默安装逐文件比对（写 HKCU 卸载键，需在非沙箱终端运行）。

SDK 先清 `packages/target/` 的 scratch 但保留 Cargo 缓存（`release/`、`tools-tests/`），再编译和验证。验证通过后更新 `packages/.artifacts/crabpad-sdk/`。应用发布先清理根 `target/`，再生成 `target/bundles/` 与解压树 `target/dist-app/crabpad-app-v<版本>/`；成品落 `target/release/`：`crabpad-app-v<版本>.zip`（解压即用）、`crabpad-app-v<版本>.exe`（安装器，整包作为载荷内嵌）与 `SHA256SUMS.txt`。`CARGO_TARGET_DIR` 非空时可为本轮选择独立目录，相对路径按仓库根解析。夹具、临时文件及子进程临时目录统一进入所选 `<target>/tmp/`。并发度未配置时按机器推算（RAM/8 GiB 为 cargo jobs 与 Node worker、RAM/5 GiB 为 Rust 测试线程，上限为逻辑核数−2；22 核/32 GiB 推出 4/6/4，机器未知回落 2），`crabpad.config.cjs` 的 `build.cargoJobs / rustTestThreads / nodeTestWorkers` 显式配置时优先；Node 回归按上轮逐文件时长最长优先排程；系统可用内存低于 4096 MiB 时停止。

前端 JS 真源位于根 `crabpad.js`、`ui/native/` 和 `ui/src/`，不使用 Vite 作为产品打包入口；`node packages/crabpad-sdk/crabpad/build/build-ui.cjs` 仅用于单独重建五档 bundle。CSS 规则表仍是 Rust 编译期资源；手工更新后需重编消费它的 Rust 并运行 `node packages/crabpad-sdk/crabpad/build/seal-bundles.cjs`。

`ui/tests/` 每个产品业务域一个 `*.test.mjs` 文件，覆盖文档、表单控件、会议、预览和跨文件搜索。SDK 的构建、CrabPad 产品验收、编译器、运行时、脚手架和测试执行器用例统一位于 `packages/crabpad-sdk/tests/`。根目录不再保留 `tests/` 或 `tools/`；`npm --prefix ui test` 与 `npm test` 共用 SDK 测试入口。应用发布跑 `ui/tests/` 与 `packages/crabpad-sdk/tests/crabpad/`，SDK 构建跑其余 SDK 测试。

自动验证入口 `node packages/crabpad-sdk/crabpad/check/verify.cjs` 需要已有 release 二进制，执行 14 项功能/结构检查：QuickJS 装载预检、桥和覆盖率/台账、ASR 中文内容、Python 口径锁、Vue/TypeScript 类型检查与 Node 测试。**截图、窗口图像与交互保真不再作为自动闸门，由人工验证**；Browser Use / webref / layout 专项工具不属于正式全量构建的必跑步骤。

验证原始输出与终态留在 `<target>/verify/`。再次执行正式应用发布会清理上一轮应用产物。需要长期保留证据时，先用 `crabpad-tools.exe archive-evidence <批次标签>` 归档到 `.tmp/test-evidence/`。`node packages/crabpad-sdk/crabpad/build/clean-target.cjs --check-only` 可单独预检清理安全；存在受保护的采集材料、链接或异常目录时，正式清理会拒绝继续。


## 工具目录

根目录的 `crabpad.config.cjs` 指定应用 bundle 入口和发布保护参数。SDK 提供构建、验收、打包实现。

- `packages/crabpad-sdk/build/`、`testing/`、`project/`：生成项目与 CrabPad 共用的构建、测试和项目流程实现；
- `packages/crabpad-sdk/crabpad/`：CrabPad 的构建配置、产品验收、目录包和可选跨引擎检查；
- `packages/crabpad-sdk/cli/`：SDK 初始化、项目命令与 SDK 导出入口；
- `packages/crabpad-sdk/crabpad/tools/`：CrabPad 专用的 ASR 模型分片、图标与源码生成、检查和 Vue 原生编译工具；

能力清单位于 `packages/crabpad-sdk/export/`，产品与 SDK 的 Node 回归统一位于 `packages/crabpad-sdk/tests/`；根目录不再保留 Windows 脚本、重复入口或测试目录。

## 脚手架与许可证清单

```powershell
node packages/.artifacts/crabpad-sdk/cli/crabpad-sdk.cjs init <应用目录>
# 在生成项目内，安装依赖后通过 native/cli.cjs 执行 dev/test/build/run/package
```

可以把已验证 SDK 的整个成品目录复制到工作区之外，继续使用其中的 CLI。发布命令、用例写法与本地分发限制见 [SDK 说明](packages/crabpad-sdk/README.md)。

CrabPad 专属工具源码统一位于 SDK 的 `crabpad/tools/`，`backend/` 只保留 Rust 工程与实现；不维护重复转发脚本。
生成项目仍采用 `native/cli.cjs`、`native/components.tbl`、`bin/`、`target/build/` 和 `target/package/`，不把仓库的 `backend/` 前缀塞进作者项目。
失败保留 `INCOMPLETE.txt`，dev/build/package 都拒绝未完成项目。

第三方许可证清单在打包时从依赖图生成：Cargo 包表（`export/cargo-licenses.cjs`）与 esbuild metafile 里实际消费的 npm 包（`licenses/audit-scaffold-licenses.cjs`）→ `third-party/`（inventory.json、许可原文、NOTICES.md），实现在 `packages/crabpad-sdk/licenses/license-materials.cjs`。`native/components.tbl` 是 UI 编译步骤的普通构建产物；带自指校验器的「生成物料」证明链已于 2026-12-01 退役。
许可证清单不等于完整再分发审核或法律放行。候选保持 `CANDIDATE_ONLY`、`runtimeVerified:false`、`licensesComplete:false`。

## 安装与数据

`npm run release` 在应用测试与自动验收通过后生成目录包/ZIP 与 Inno Setup 安装器（`-- --no-installer` 跳过安装器），成品统一落 `target/release/`；版本来自 `backend/Cargo.toml`。
包内必需字体、插件和 ASR 资产先校验再拷贝，缺件即中止。实际体积随本轮资产与构建记录报告，不拿历史体积作为当前结论。

设置数据根保持现有策略：`CRABPAD_DATA_ROOT` 显式覆盖；便携包 `Data/portable.marker` 存在时用包内 `Data/`，否则使用 `%APPDATA%/CrabPadVline`。
随包依赖位于安装目录，不意味着这次重组改变用户数据策略。

## 环境备忘

- 构建入口使用 Node.js 等待真实子进程退出并传递非零码；不保留 Windows `.ps1` 构建/测试脚本。
- 测试运行生成的临时数据统一写入所选 `<target>/tmp`；`TEMP/TMP/CRABPAD_TEST_TMP` 由 SDK 构建入口绑定，归档验收证据仍按规则放在 `.tmp/test-evidence/`；杀毒锁定或权限错误如实报告，不删闸门绕过
- 桌面像素真值用 BitBlt，PrintWindow 只能帮助判断窗口是否在画；由当前模型直接看图，不默认外传。
- 守则、符号索引与已知陷阱见 [AGENTS.md](AGENTS.md)。

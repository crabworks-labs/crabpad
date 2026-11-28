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
  产品接线在 `backend/crates/crabpad-host/`，共享绘制在 `backend/crates/crabpad-runtime/`，
  CSS 编译在 `backend/crates/crabpad-stylec/`，业务分属七个独立 crates。
- bundle 装载在 `backend/crates/crabpad-host/src/appshell/resources.rs`：
  `bundle_candidates`（`CRABPAD_BUNDLE_DIR` → exe 同级 → 所选 target/bundles）→
  `resolve_bundle`。第一份存在的候选当场校验，坏副本不得回落到旧候选；缺件通过
  `fatal_asset` / `appio::fatal_message_box` 可读地报错。字体候选为 exe 同级 fonts 与
  开发态 `assets/fonts/`；组包前必须校验并拷齐字体和 ASR 资产，不能靠开发机系统字体过关。
- **仍嵌入 exe 的**：两张 `native-*.tbl`、Monarch 语法、`quad.wgsl` 与窗口图标。
  修改编译期资源后必须重编 Rust；`backend/build.rs` 按 Windows 门控编 `assets/crabpad.rc`。
- JS 真源在根 `crabpad.js`、`ui/native/` 和 `ui/src/`；五档 bundle 由
  `tools/build-ui.cjs` 生成到所选 target/bundles，不入库。不切换 Vite，不另写语言编译器。

> **历史与当前口径分开**：2026-10-19 的 `gui/` 上提、2026-11-19 的两 crate 脚手架，
> 以及下文带日期的基线均为当时事实。其旧 `src/` / `crates/` 路径不再是当前源码入口。
> 旧 WebView2 代码留在 **`release/webview2`**，不要拷回工作树。需老权威面时可用
> `git show e19fb49:src/bridge.rs` 导出到仓库外归档，再用
> `crabpad-tools.exe coverage-reach <归档目录|文件>` / `CRABPAD_OLD_BRIDGE` 校验。
> **当前派发面 80 条，旧架构分母 75 条**；当前缺少旧源时必须明示未校验，不得把降级统计
> 当作「75/75 已对账」。后端重组没有新增或改名桥命令。

## 硬性约定（违反即返工）

1. **不做 git 提交/push**，除非用户当次明示；改动留在工作树（新文件是否入库由人决定，
   本文件里点到「已跟踪/未跟踪」只是现状记账，不是授权）。
2. **任何依赖新增先确认**（含 windows-sys 加 feature）。本次已批准内部职责 crates 的
   提取，不构成以后新增外部依赖或平台 feature 的授权。**禁**引入 wry/webview 类封装库。
3. **未经确认不重构模块边界与桥命令表**。当前派发在
   `backend/crates/crabpad-host/src/appshell/bridge.rs`，协议镜像在 `ui/src/bridge/protocol/`；
   新增/改名必须同批改两端并跑 `coverage-bridge`。当前源有 80 条，老侧 75 条是历史分母，
   缺老源不能自证对账。资源路径拒绝 `..`，本地资源读取不认外网 host。
4. **前端只展示，业务在 Rust**：业务规则/IO/持久化放各自独立业务 crate；host 负责
   产品接线、交互和后台调度，JS 只留展示、编排与纯 UI 状态。耗时命令后台执行并回投递，
   UI 线程只渲染；不得让业务 crate 反向依赖 host、wgpu、winit 或 QuickJS。
5. **编译产物只落所选 target，收口构建必须先清空**（`tools/build-all.ps1` 的 ⓪ 步）。
   缺省为根 `target/`，`CARGO_TARGET_DIR` 非空时按仓库根解析相对值；根/backend/外部 cwd
   必须同口径。不另建隐式输出目录。生成器放 `tools/` 或 `backend/tools/`，不放 target；
   gitignore 掉的产物必须能由脚本再造。测试运行生成的临时夹具、文件和子进程临时目录一律落在所选 `<target>/tmp/`；`build-all.ps1` 统一绑定 `TEMP`、`TMP` 与 `CRABPAD_TEST_TMP`。归档验收证据仍搬至 `.tmp/test-evidence/` 后再清理构建目录。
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
    `backend/crates/crabpad-tools/src/`。后端专项 JS/Python 实现在 `backend/tools/`，
    根 `tools/` 放跨 UI/构建/发布编排；兼容入口可委托，但不能复制算法或假装 SDK 独立。
    旧 `src/bridge.rs` / `src/webhost/` 属历史 WebView2，不是当前源码。

## 当前工程约定

- 根 `Cargo.toml` = virtual workspace，members 为 `backend` 与 `backend/crates/*`，
  default-members 为产品 `backend`；产品名/版本来自 `backend/Cargo.toml`。
  默认产物 `target\release\{crabpad,crabpad-tools,k0,crabpad-native,crabpad-stylec}.exe`。
  裸 `cargo test --lib` 不覆盖整个工作区，完整验证必须显式 `--workspace`。
- `ui/` 保留**组件与协议真源**（`ui/src/**`，含协议镜像 `ui/src/bridge/protocol/`）与插件资源
  （`ui/public/plugins/`）；Vite 开发壳（`index.html`/`vite.config.ts`/`src/main.ts`/`logo.svg`）
  已随 WebView2 遗老清理删除（2026-10-23），源文件只经 esbuild 打包进 `target/bundles/`。
  编辑器实例由 `ui/native/components/editor-shim.js` 提供（`window.crabpadEditor`），
  vendored AMD 资源与 AMD 装载分支均已删除
- **JS 源与产物分家（2026-10-23 第十六批）**：仓库根只留**一个入口** `crabpad.js`（缺省整壳），
  其余四档开发/中间态入口在 `ui/native/entries/`（`vline`/`ui`/`app`/`chrome.js`），共享渲染器与
  宿主 shim 在 `ui/native/components/`（`renderer-ops`/`ops-core`/`host-shims`/`editor-shim`）。
  五档 bundle 全是构建产物、**一律落 `target/bundles/` 且不入库**：改任何 JS 源后在根跑
  `node tools/build-ui.cjs` 重打；未重打时宿主按「bundle 缺失」可读地 fatal，不回退旧副本
- **闸门一条命令（当前 18 项）**：`node tools/verify.cjs` = 5 个装载预检 +
  4 个覆盖率/台账工具（所选 target/release 的 `crabpad-tools.exe <子命令>`）+
  `backend/tools/check-coverage-tools.py` 口径锁 +
  `node --test --test-concurrency=1 "tools/tests/*.test.cjs" "backend/tools/tests/*.test.cjs"` + 三套 `--shot*`
  + **2 条 ASR 探针**（`check-asr` 装载链路 / `check-asr --wav … --lang zh --expect 乡村振兴`
  真中文内容断言）+ **webref 跨引擎保真对照**（V 线 vs 官方 Browser Use 采集的同源六帧，
  同一不变量集双侧断言 + 几何逐轴 parity——「native-ui 展示与 web 端一致」的行为判据；
  工具链 `tools/build-webref.cjs` + `tools/check-webref.cjs`，孪生入口
  `tools/webref/entries/`）+ **layout CSS 布局数学/双引擎**（`tools/check-layout.cjs`，
  34 案例 × DPI 1/1.5/2 = 102 配对），共 **18 项**。
  webref/layout 需要官方 Browser Use 采集结果；缺少结果照记 FAIL，不从 shell 启动浏览器，
  逐条打印退出码/verdict，任一红即 exit 1；正式入口先 `-PrepareChecks -Test` 从零准备，
  外部完成本轮采集后 `-FinishChecks` 在同一 Rust release 上验收，绿后才组包。
  三套截图档**退出码不对称**：`--shot-ui` 失败 `exit(1)`，`--shot-app-full`（打完终态行走
  `el.exit()`）与 `--shot-vline`（在 join 回来的线程里 `return`）失败也退 0 ⇒ 结论只在 stdout
  的 verdict 行里，闸门一律按「exit=0 **且** verdict 为真」双闸收口；只看退出码会把红轮读成绿轮。
  缺 release 二进制时三条截图档**照记 FAIL**（缺件不能是静默绿）。闸门自己的区分力由
  `tools/tests/verify-gates.test.cjs` 用真实红/绿日志喂出来（判据必须有行为探针，见 A.26b）
- **每步留底 + 收口归档（2026-10-23 第十五批 E；2026-11-19 起证据落 `.tmp/test-evidence/`）**：
  `verify.cjs` 把每档的**原始 stdout+stderr**
  写 `target/verify/logs/<序号>-<闸门名>.txt`、把结论汇总写 `target/verify/verdict.txt`
  （开跑前先清空 `logs/`，否则改了闸门名的上一轮日志会跟新一轮凑成假配平）；随后
  `crabpad-tools.exe archive-evidence <批次标签>` 把整棵 `target/verify` + 打包对账搬到
  `.tmp/test-evidence/<批次标签>/`（含 `checksums.txt` 自列哈希；Git 忽略，docs/ 不再存证据）。
  **为什么必须搬出来**：
  `build-all.ps1` 的 ⓪ 步每次编译前清空 `target/`（防陈旧目检素材，规矩在第十二批），
  不搬则「本轮 32 帧 fails=0」只剩一句口头结论。四条 fail-closed 判据：缺结论表 /
  日志数 ≠ 闸门行数 / 打包三件套不齐 / 批次目录已存在且非空——全在写入**之前**拒绝
- 第 13 项保持一个 Node runner、两个完整 glob、文件并发 1。正式入口使用
  `tools/lib/node-file-receipts.cjs`，每个文件开始和结束时刷盘到所选
  `target/verify/node-test-files.jsonl`（不占 `logs/` 的 18 个门日志名额）。
  中断时只看该轮完整行；`file-begin` 不等于完成，截断末行不作数，旧轮不能用于跳测。
  通过还要核对同一 PID、全体文件、真实 TAP 终态和子进程退出码。以 Node 22.23.1 验证；
  全量入口拒绝外部 `NODE_OPTIONS` / `NODE_TEST_CONTEXT` 改变用例选择或报告目的地。
  **`tools/verify.cjs` 自身在 Webref 源清单内**：即使只是改门控编排，也要在新源码上重新采集；
  上版浏览器图片不能改哈希后复用。
- 单项入口：所选 target/release 下的 `crabpad-tools.exe`，子命令包括
  `check-bridge` / `check-app` / `check-chrome` / `check-kernel` / `check-stores`、四个 coverage/ledger、
  `styles` / `prepare-fonts` / `check-asr` / `sha256-const` / `archive-evidence`。
  实现在 `backend/crates/crabpad-tools/src/`，控制台壳在 `backend/src/bin/crabpad-tools.rs`。
  口径锁 `python backend/tools/check-coverage-tools.py` 真跑工具壳；Node 自测两目录均须串行跑。
- **装载预检使用真运行时**：`backend/crates/crabpad-tools/src/check.rs` 跑产品同款 QuickJS +
  host `VlineHost`，不是 V8 替身。五档预检、Rust 单测、截图、活窗各自证明自己的面，不能互换。
  第十五批工具合并及下文 A.26–A.28 中旧 `*.py` / `*.cjs` 名称均按当时实现理解。
- 台账：`docs/native-runtime/parity-ledger.md`；§0 随当前工具入口维护，§1/A.x 保留历史采样，
  不以旧路径或历史固定计数冒充本轮验收。工具仍消费当前 §0 与原判据层。
- **闸门诚实性四条（A.26/A.26b/A.27/A.28，判据层规则；逐条红样与断言全文见台账
  `### A.26`–`### A.28`，由 `backend/tools/check-coverage-tools.py` 的 C 族断言锁住）**：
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
- 恢复老侧校验的入口（**不要把归档文件拷回工作树**）：`crabpad-tools.exe coverage-reach <归档目录|文件>`
  或 `CRABPAD_OLD_BRIDGE=…`（`backend/crates/crabpad-tools/src/coverage.rs` 的
  `old_bridge_candidates()` + `resolve_old_bridge()`）；当前派发定位由 tools 的 `DISPATCH_SOURCE`
  指向 host 的真实 `bridge_command`。必须分开报告旧源对账与仅当前源统计。

## 历史基线（日期、计数与旧路径仅代表当时）

以下不是本轮完整验收结论。后端重组的执行状态在 `docs/build-release/plan.md` 和
`docs/scaffold/plan.md`；每轮原始证据在 `.tmp/test-evidence/`，不把局部测试混算全量通过。

- 已验证基线（2026-10-23 第十五批收口）：`cargo test --offline --release --lib` **532 passed /
  0 failed / 1 ignored**（468→532 全是本批 `src/tools/` 六模块的新单测）；`node tools/verify.cjs`
  **14 项 / 失败 0**（其中 `--shot-app-full` **32 帧 fails=0**，
  含 `theme-light/green/dark` + `fontsize-20` + `settings_geometry`/`find_geometry` +
  `pick`/`pick-applied` + `settings-open`/`settings-scrolled` + `sif-replace`/`sif-closed` +
  `edge`（描边像素对账）；`--shot-vline` 两条 verdict；`--shot-ui` 四场景 ALL PASS）；
  `smoke-window.ps1 -Suite all -WaitSec 12`（六例；原 `smoke-app-window.ps1` /
  `smoke-vline-window.ps1` 已于 2026-10-22 合并）PASS；`package-app.ps1` 产出 36.6 MB 目录 +
  18.7 MB zip（该轮证据已随 2026-11-19 文档整理清理，git 历史可查）
- 已验证基线（2026-10-25 会议语音整改批次）：`cargo test --offline --release --lib`
  **586 passed / 0 failed / 1 ignored**；`node tools/verify.cjs` **16 项 / 失败 0**
  （`--shot-app-full` **46 帧 fails=0**、`--shot-vline` 2/2、`--shot-ui` 四场景 ALL PASS、
  `check-asr` 两条含真中文内容断言）；`ui` 侧 `vue-tsc --noEmit` 干净 + `npm test` **90 passed**；
  `smoke-window.ps1 -Suite all -WaitSec 12` **六例 PASS**；`package-app.ps1` 产出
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
  --release --lib` **617 passed / 0 failed / 1 ignored**；`node tools/verify.cjs`
  **17 项 / 失败 0**（含新第 17 档 `webref 跨引擎保真`：mbox/banner/about/fileicon
  五帧 10 条不变量双侧全过——danger 色块 1753 vs 1674 px、卡片盒 x/y/w parity
  Δ(0,0,0)、banner 盒逐轴 Δ0、TS 蓝 glyph 70 vs 70 px；几何 parity 口径
  x/y/w≤12px、内容驱动 h≤24px）；`ui` 侧 vue-tsc 干净 + `npm test` **92 passed**。
  本批工具面：`tools/lib/ui-build-plugins.cjs`（build-ui 插件库原样迁出，五档
  bundle 逐字节同量级）、`tools/build-webref.cjs`、`tools/check-webref.cjs`、
  `tools/webref/entries/`；顺手收口 `tools/port-fns.py` 缺 UTF-8 守卫（②-d 挪入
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
  **五场景** ALL PASS、webref 12 条不变量双侧全过）；smoke-window 六例 PASS；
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
  追加二（用户复测「阴影还是不对」）：新写 `tools/probe-menu-live.ps1`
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
  `crates/{crabpad-runtime,crabpad-stylec}`、`tools/lib/` starter 链、
  `templates/vue`、`ui/src/scaffold/`、物料捕获链、~90 个新闸门测试文件）
  与当晚补修一起首次提交。当晚补修（全部 RED→绿留痕
  `target/session-resume-20261116/`）：
  ① build 入口消费门控——`create-scaffold` 失败保留的根部 `INCOMPLETE.txt`
  此前无消费端拒绝，`scaffold-project.cjs` build() 顶部加
  `STARTER_INCOMPLETE`（dev/build/package 单闸覆盖），判据在
  `generated-distribution.test.cjs`（RED=「Missing expected rejection」）；
  ② 同族归因形状——`scaffold-project.cjs` 的 `generatedProblem` 补
  `componentPath:'components.tbl'`（全族唯一缺者），漂移三轮
  「component copy/last source check/last copied-material check」确定性绿；
  ③ **生成物料真实捕获链打通**（dsh 会话始终未跑成的一段）：
  `prepare-real-materials-r2.sh`（UNVERIFIED_PREPARATION_ONLY，钉 size+sha256
  的单链 node.exe 副本——原 node.exe 是 nvm4w 硬链接 nlink=2，工具要求
  `nlink===1` ordinary 文件；checkpoint `target/native-autonomous-20261115/`
  只读）→ `capture-promote-real.cjs`（`captureGeneratedMaterials` 唯一授权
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
  `node tools/verify.cjs` **16/18**（门 13 全量 tools/tests 1083/1083；
  **webref 跨引擎保真、layout CSS 布局数学两门为设计上的 fail-closed**：
  缺官方 Browser Use 采集结果即 FAIL——目标明示保留的「浏览器边界」，采集
  目录已冻结在 `target/webref-capture-20261119/`（runId=8e0bad66…，六帧
  URL+SRI 固定），layout 侧 102 组 = 34 案例 × DPI[1,1.5,2]，待官方
  Browser Use 采集后 `--browser-results` 导入）；`tools/smoke-window.ps1
  -Suite all` **7/7 PASS**（六例 + 新增 scaffold 活窗例）。**仍未实机验证
  （如实登记）**：官方浏览器采集（webref/layout 两门）、打包候选的干净机器
  启动、独立依赖分发
  （starter 用共享离线缓存装包）、活窗桌面保真（prepare-native-live 需
  Computer Use）、再分发许可终审。目录速览/关键位置索引已同步共享 crate 与产品薄适配。
  提交前补修：followup 子进程探针移入 `tools/tests/helpers/generated-material-probe.cjs`，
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
  `siblingOf(this, true)`（`ui/native/components/renderer-ops.js`）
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
- **桥口径**：当前 host 分派 80 条，旧架构 75 条逐项是历史台账；后端重组不改协议。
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
- **统一构建路径与清理**：`tools/build-paths.ps1::Resolve-BuildPaths`、
  `backend/crates/crabpad-host/src/paths.rs` 和 tools `Repo::discover` 使用同一个仓库根与
  selected target 语义。PowerShell 开始构建前将相对 env 规范成绝对值，所有消费者仍须
  在 foreign cwd 测试。`tools/clean-target.cjs` 默认仅保留 release/bundles/webref/layoutref/
  样式报告和 Cargo 元数据，`--all` 连 release/bundles 清掉；先完整拒绝链接/源目录重叠，
  再删除。junction 只删链接本身，不递归跟随。
- **收口构建从零**：`tools/build-all.ps1` 默认检查普通目录 → `cargo clean --offline` →
  目录归零；清不干净即 throw。`-SkipClean` 只可用于局部调试，素材不得冒充从零验收。
  先用 `tools/lib/preclean-evidence.cjs::preserve` 把日志、源码包收据、A/B/trace/proofs
  搬出 target 并核对，再清理；链接只记录不遍历。bundle/.tbl 都要可由已跟踪脚本重造。
- **PowerShell GUI 进程必须真等退出**：`backend/src/main.rs` 为 Windows GUI subsystem，
  `& exe` + `$LASTEXITCODE` 不能作为门控。统一使用
  `tools/build-paths.ps1::Invoke-WaitedBuildProcess`（ProcessStartInfo、UseShellExecute=false、
  WaitForExit 后取 ExitCode，正确处理 PS5.1/7 的空参数、引号、空格和尾部反斜杠）。
  PS5.1 的 Start-Process -NoNewWindow 曾返回 null ExitCode，不能拿它算成功/失败。
- **随包资产断供（第十二批，2026-10-22，打包规格 §23）**：融合提交 `e647f32` 删掉 11 个
  tools 文件，其中 `tools/prepare-fonts.ps1`（**现 `crabpad-tools.exe prepare-fonts`**）
  是随包 CJK 兜底字体的唯一校验器；
  `package-app.ps1` 里 `if (Test-Path $fontsSrc) { Copy-Item … }` 于是**静默跳过**，
  包从 32.6MB 掉到 16.5MB、`fonts\` 整目录消失，而 `cargo test` / 三套 `--shot*` /
  资产清单**全部全绿**——清单只对在场文件算哈希（缺文件 = 少一行），离屏帧与单测又都跑在
  有中文系统字体的开发机上（`load_bundled_fonts` 第 2 候选还是 `CARGO_MANIFEST_DIR\assets\fonts`，
  开发态永远看得见中文）。恢复：`assets/fonts/` 两份 Noto Sans SC 静态字面 + OFL 入库
  （用户拍板），校验器**由下载器改哈希校验**（本机无外网出口，且
  「哈希对得上」不等于「来源可追溯」，故不做第三方拉取），`package-app.ps1` 改硬闸
  （先校验、后无条件拷贝，缺资产即中止）。**判据**：打包脚本里凡「缺了就 `throw`」的
  都是闸，凡「缺了就跳过」的都是随机项——产品能力（不是构建能力）被降级时往往只有
  装到另一台机器上才暴露。顺带同批：`.gitignore` 曾被改坏过（`.worktrees/`、
  `/assets/asr/` 两条忽略规则一起丢了 ⇒ 60MB+ 不可再生的 ASR 缓存裸在未跟踪列表里，
  一次 `git add -A` 就会进主干），改 `.gitignore` 要用 `git check-ignore -v` 逐条验
- **闸门输出即证据（第十二/十三/十四批同一判据，叙事见附录第三部分）**：FAIL 必须自带归因
  （子判据 + 采样真值 + 期望值 + 帧尺寸），复合判据要拆到能回答「塌在哪」；
  「只打印、不进 `failures`」的段落**不得能改终态与退出码**；终态行不写死条数（由闸自己数）；
  工具的能力边界写在**它自己的输出/头注释**里——PrintWindow 只能答「窗口在不在画」
  （同 exe 连拍差异实测 90.4%），UI 保真一律 `--shot*` 或 BitBlt 桌面真值
- **同族多副本比单点缺陷更危险**：窗口脚本合并到 `tools/winprobe-lib.ps1` 后必须**逐档对账
  证明判据有区分度**（恒真的判据等于没有判据）；「看起来没用」的探针可能是某条设计判据的
  唯一出处（`editor-shim.js` 头注释那批实测）⇒ 先把产出折进同名闸门，再谈删
- **Windows 脚本坑**：`pwsh -File` **不做表达式求值**（`-Mode '--vline-ui','about'` 会并成
  一个 token）⇒ 对外参数收一整串再按空格拆，并把 `argv=[..]` 打进输出；P/Invoke 未标
  `SetLastError` 却读 `GetLastWin32Error()` 是垃圾值；GDI+ `Save` 的父目录不存在即抛
  （而 ⓪ 步每次清空 `target/`）；`Start-Process` 默认走 ShellExecute，未签名的新构建 exe
  会弹「打开文件 - 安全警告」（360/附件管理器）⇒ 冒烟/探针改用 `ProcessStartInfo` +
  `UseShellExecute=false`，别把弹窗误读成启动失败；且 **PS 5.1 的 `-NoNewWindow` 返回对象
  `ExitCode` 恒为 `$null`**（`-ne 0` 恒真 = 门控假红），要退出码用 `[System.Diagnostics.Process]::Start`
  或 `pwsh` 7
- **偶发红的取证顺序不许跳步**：量速率 → 拆子判据归因 → 临时探针定位到臂 → 修 → 复跑 N 轮 →
  **临时探针按约定清理不进主干**；一次观测、未复现的外部改窗**不臆断归因**，改在截图档内
  打自曝行（`RESIZED 外部改窗 WxH`）等复发即可归属
- **本轮不做的两项（用户明示）**：宿主原生大文件窗口入口、两个桩（`EditorHost`/`PreviewPane`）
  ——均需用户决策或属组件面大工程。（插件系统执行形态已于 2026-10-23 按用户要求落地，
  见下条「插件体系」）

## 目录速览（当前权威）

| 路径 | 用途 |
|---|---|
| `Cargo.toml` / `Cargo.lock` / `.cargo/` | virtual workspace、唯一依赖锁与构建配置 |
| `backend/Cargo.toml` / `backend/build.rs` | 产品包名称/版本、Windows 图标资源编译；不内嵌全量 UI |
| `backend/src/` | main/lib 和 bin 薄入口；GUI 进 host::entry，tools/K0 CLI 进 tools crate |
| `backend/crates/crabpad-assets/src/` | 清单与零依赖 SHA-256；runtime/meeting/tools 共用一份 |
| `backend/crates/crabpad-text/src/` | 编码/BOM/读写、格式化、五值文件格式名 |
| `backend/crates/crabpad-editor/src/` | Rope/事务/find/diff/Monarch/内核桥、K0 数据与算法 |
| `backend/crates/crabpad-workspace/src/` | 目录、大文件切片/图片服务、跨文件查找替换 |
| `backend/crates/crabpad-store/src/lib.rs` | 设置/会话/备份/缓存与既有数据根策略 |
| `backend/crates/crabpad-plugins/src/` | registry 和 id/内置/卸载 policy；不依赖 store/host |
| `backend/crates/crabpad-meeting/src/` | 模型/状态/时间/存储/设置/搜索/迁移、asr/、llm.rs |
| `backend/crates/crabpad-runtime/src/` | 通用 vline/render/input/IME/runner；PNG 在 render/shot.rs，examples/tests 由本 crate 持有 |
| `backend/crates/crabpad-stylec/src/` | 共享 CSS 解析/表编码，独立编译器壳与 tools styles 复用 |
| `backend/crates/crabpad-host/src/` | 产品 appio/appicon/mem/surface/vline 接线、entry/ 模式与 appshell/ 唯一状态/事件/桥/后台/绘制/截图 |
| `backend/crates/crabpad-tools/src/` | 真 QuickJS 装载、coverage/ledger、styles、资源/ASR、归档、stacking、K0 CLI |
| `backend/tools/` | 脚手架/许可/物料/捕获单一实现、vue-nativec、Python 口径锁、后端专项自测和作者夹具 |
| `tools/` | 全仓/UI/构建/打包/窗口/跨引擎编排、行为探针；旧公共入口可薄委托 backend，不能复制实现 |
| `crabpad.js` / `ui/native/` / `ui/src/` | 五档 JS 真源、renderer/host shims、Vue 组件、协议镜像、styles.css |
| `ui/public/plugins/` | 16 个系统语言插件真源；发布拷 exe 同级 plugins，不从外网读取 |
| `assets/` / `assets/fonts/` / `assets/licenses/` | 图标、两份 Noto+OFL、来源物料；ASR approved 缓存忽略规则保留 |
| `platform/` / `templates/vue/` | 原生作者平台资源与模板；生成 native/cli.cjs 等拓扑不机械改名 |
| `target/` | 缺省唯一构建目录，或明确选择的 CARGO_TARGET_DIR；清理前搬证据 |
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
| 平台差异 | `backend/crates/crabpad-host/src/appio.rs`：primary_work_area / place_in_work_area / fatal_message_box；同 crate mem.rs |
| 随包清单 / 哈希 / 候选 | `backend/crates/crabpad-assets/src/asset_manifest.rs` / `sha256.rs`；`backend/crates/crabpad-host/src/appshell/resources.rs`：bundle_candidates / resolve_bundle / fatal_asset |
| 插件注册 / policy / 真资源测试 | `backend/crates/crabpad-plugins/src/registry.rs`：load_at / list_payload / read_asset；同 crate policy.rs；`backend/tests/plugins.rs`；host resources.rs 注入根，不反向依赖 store |
| 截图 / PNG | `backend/crates/crabpad-host/src/appshell/shotreg.rs` 与 shotreg/：ShotState / shot_step / 子判据；`backend/crates/crabpad-runtime/src/render/shot.rs`：write |
| 闸门 / K0 CLI | `backend/crates/crabpad-tools/src/`：check / coverage / styles / evidence / k0；`backend/src/bin/` 只转 args 和 exit |
| 物料真实链 | `backend/tools/collect-generated-components.cjs` → `backend/tools/check-generated-modules.cjs` → `backend/tools/capture-generated-components.cjs` PREPARE → `backend/tools/lib/generated-materials.cjs::captureGeneratedMaterials` 唯一提升 |
| 闸门编排 | `tools/verify.cjs`：steps / exitOnly / gateShot*；`tools/tests/verify-gates.test.cjs` 和 backend/tools/tests 负控证明区分力 |

## 构建 / 验证（本机）

```powershell
rustup default stable-x86_64-pc-windows-msvc
$repoRoot = (Resolve-Path $PWD).Path
. .\tools\build-paths.ps1
$targetDir = (Resolve-BuildPaths $repoRoot).Target
$env:CARGO_TARGET_DIR = $targetDir
$testTmp = Join-Path $targetDir 'tmp'
$env:TEMP = $testTmp; $env:TMP = $testTmp; $env:CRABPAD_TEST_TMP = $testTmp
New-Item -ItemType Directory -Force -Path $testTmp | Out-Null

# 收口优先走统一入口（先搬出旧证据）：
.\tools\build-all.ps1 -PrepareChecks -Test   # 从零 → bundles/styles → workspace all-targets → 准备新采集，不组包
# 用官方 Browser Use 完成本轮六帧和 102 配对，不重建或改封印，再执行：
.\tools\build-all.ps1 -FinishChecks         # 复核同一构建 → 18 门 → 绿后组包

# 局部调试顺序；不把增量素材当成从零验收：
node tools\build-ui.cjs
cargo build --offline --locked --release -p crabpad --bin crabpad-tools
target\release\crabpad-tools.exe styles
node backend\tools\vue-nativec\extract-naive.mjs
cargo build --offline --locked --release --workspace
node tools\seal-bundles.cjs
cargo test --offline --locked --release --workspace --all-targets -- --test-threads=1
node --test --test-concurrency=1 "tools/tests/*.test.cjs" "backend/tools/tests/*.test.cjs"
node tools\verify.cjs                    # 缺官方 browser 结果照 FAIL
.\tools\smoke-window.ps1 -Suite all -WaitSec 12
# 收口：crabpad-tools.exe archive-evidence <批次>（落 .tmp/test-evidence/）
```

> **使用 release**：debug 曾在 rquickjs-sys 的 cc-rs 步骤失败；不把未验构建模式当可用。
> Default output is target. Set CARGO_TARGET_DIR consistently across commands; test-generated temporary files belong in its `tmp/` child through TEMP/TMP/CRABPAD_TEST_TMP. Archived verification evidence remains in `.tmp/test-evidence/`.
> 先重打 bundle/规则表，再 Rust、seal、闸门；编译期资源只改源码不等于产物已更新。
> 中文 PowerShell 为 UTF-8 **带 BOM**；日志按实际字节确认编码（Rust CLI 输出 UTF-8，
> 旧 Windows 重定向可能 GBK）。GUI 用真实 waited process 取退出码，冷启动可能 20s，
> 等待不要按控制台速度估。文件锁或权限拒绝如实归因，不擅自改防护设置或放宽闸门。

## 工作方式建议

- **先读代码再动手**，动完**给验证**（跑了什么命令、什么结果，别只说「应该没问题」）。
- **单步单任务**：一次一个可验证小改动；渲染/事件模型改动必须跑 `verify.cjs` + 活窗口冒烟。
- **拆分按同域聚拢，不按行数判**：本次已拆入 host appshell/entry 和独立业务 crates。
  `ShotState` / `shot_step` 与截图子判据在 host shotreg，同一状态不克隆成第二套。
  后续拆分要核对原测试正文、帧表与 verdict，不删除测试来凑绿；薄 Cargo 入口不再加空抽象。
- **测试按证明边界组织**：纯算法在 owner crate 就地测；CLI/退出码、真实 GPU、脱仓源码包、
  真实作者链、活窗与跨引擎各有行为探针。小测试可以注入 IO/时钟/输出，不可把夹具冒充
  真捕获或把零测试成功当通过。长编译与测试预算分开，完整 all-targets 分母不能缩。
- **捕获身份与历史不可改写**：修改 backend material helper/normalizer/trace/checker/collector
  或被钉住的输入后重跑真实 collect → PREPARE → 唯一 captureGeneratedMaterials。
  旧 raw A/B/proof/receipt 整体按字节留底，不手工改历史字段；Git index/checkout 字节往返要真跑。
  CANDIDATE_ONLY、licensesComplete:false、runtimeVerified:false 和 OS/非模块闭包未认证边界保留。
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

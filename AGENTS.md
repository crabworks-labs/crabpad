# AGENTS.md — CrabPad

本文件是给 AI 编码代理的工作说明。在 CrabPad 仓库改代码的任务，请先读本文件并遵守约定。

## 项目是什么（2026-10-19 融合后）

CrabPad 是一个 **Rust 原生宿主 + wgpu 自绘 + QuickJS 中的 Vue 3 运行时** 的轻量文本编辑器
（**跨平台**；分发走**安装模式** = 目录包，**依赖与数据都放安装目录**里，与 exe 同级，
不把静态资源硬塞进单一 exe）。

- 「跨平台」是路线约束，**当前只在 Windows 上跑通并验证**（主干今天非 Windows 编译不过：
  `src/appio.rs` 无条件 `use std::os::windows::ffi`，`windows-sys` 在 `Cargo.toml` 里也没做
  target 门控）。平台专属面已收在两层：`src/appio.rs`（窗口落位 / 工作区取数 / 8.3 短路径 /
  剪贴板 / 可读 fatal 弹窗）与 `src/mem.rs`（Win32 工作集修剪）；其余只有 5 处
  `cfg(target_os = "windows")` 门控（`appshell.rs` 的 winit windows 扩展导入 +
  `appicon::attach` / `set_corner_preference` / 首屏落位，`main.rs` 的
  `EventLoopBuilderExtWindows`），`meeting.rs` 的符号链接测试臂已带对称 `cfg(unix)`，
  `build.rs` 的 `.rc` 图标步按 `CARGO_CFG_WINDOWS` 早退。
  **移植第一步 = 给 `appio`/`mem` 做平台分支 + `[[target.'cfg(windows)'.dependencies]]`**；
  新增平台差异往这层收，别散进渲染与编辑内核
- 「依赖数据在安装目录」= 随包的**体积资产**按磁盘文件解析装载，与 exe 同级：`*-bundle.cjs`
  走 `appshell::bundle_candidates`（`CRABPAD_BUNDLE_DIR` → exe 同级 → 仓库 `target/bundles`）→
  `resolve_bundle`（当场对账 `assets.manifest.json`，清单不符即不加载），`assets/fonts/`
  走 `load_bundled_fonts`（exe 同级 `fonts\` → 开发态 `assets/fonts`）。缺件必须**可读地
  fatal**（`appshell::fatal_asset`），不允许静默回退到上一代副本（第十二批断供就是这么发生的）
- **仍在 exe 内的**：`native-styles.tbl`、Monarch 语法 JSON、`quad.wgsl`（三者都是
  `include_str!` 编译期常量，改源码必须重编 cargo）与窗口图标（`build.rs` 编 `assets/crabpad.rc`）
  ——「依赖放安装目录」只针对体积资产，不是把所有文件都往外搬

> **架构沿革**：`gui/` 原生方案已定为最终形态并融合为仓库根工程（原 `gui/src`→`src/`、
> `gui/tools`→`tools/`、`gui/assets`→`assets/`）。旧的 **WebView2 宿主**（`WebHost COM +
> 编辑器全量前端`）源码已退出主干，留底在分支 **`release/webview2`**——要跑老版本或对照
> 老架构行为，检出该分支，**不要往主干拷回**。
> 需要老架构权威面时（如 `crabpad-tools coverage-reach` 的老分母校验）按需从 Git 取，
> **不要拷回工作树**（会变成可被误提交的未跟踪文件）：
> ```
> mkdir %TEMP%\oldsnap\src && git show e19fb49:src/bridge.rs > %TEMP%\oldsnap\src\bridge.rs
> target\release\crabpad-tools.exe coverage-reach %TEMP%\oldsnap
> ```
> 实测该路径输出与已删快照完全一致（老架构入站命令 75 / 新架构已分派 75，exit=0）。

- 窗口外壳：Rust + winit（无边框圆角窗口、边缘缩放、DPI 感知、单消息循环）
- UI 渲染：wgpu（Vulkan 后端）+ cosmic-text + Taffy，V 线把 CSS 规则表编译成盒模型自绘
- JS 运行时：rquickjs 承载 Vue 3 组件树（入口 `crabpad.js` → `target/bundles/app-full-bundle.cjs`；产物不入库）
- 编辑内核：Monarch 语法移植（`src/edit/monarch/`，16 语言）+ 自研 doc/find/diff/大文件切片
- Rust 宿主服务：桥命令分发（`src/appshell.rs`）、文件 IO/编码检测、格式化（`src/format.rs`）、
  设置持久化（`src/appstore.rs`，`settings.json`）、会议纪要全管线（`src/meeting.rs`）

## 硬性约定（违反即返工）

1. **不做 git 提交/push**，除非用户当次明示；改动留在工作树（新文件是否入库由人决定，
   本文件里点到「已跟踪/未跟踪」只是现状记账，不是授权）。
2. **任何 crate 依赖新增先确认**（含 windows-sys 加 feature）。先例：第十一批四个专用解码器
   是用户放行后才加的，并当场记体积差与许可。**禁**引入 wry/webview 类封装库。
3. **未经确认不重构模块边界与桥命令表**。入站命令面在宿主派发、前端协议镜像在
   `ui/src/bridge/protocol/`——新增/改名命令必须同批改两端并跑 `coverage-bridge` 对账
   （当前口径 75/75）。资源路径一律拒绝 `..`，外网 host 不认（本地渲染器不联网）。
4. **前端只展示，业务在宿主**：业务规则/数据加工/IO/持久化落 Rust，JS 侧只留 UI 展示、
   交互编排与纯 UI 状态。宿主侧耗时命令走后台线程 + 回投递，UI 线程只渲染。
5. **产物只落 `target/`，每次编译前清空**（`tools/build-all.ps1` 的 ⓪ 步）。gitignore 掉的
   运行期产物都要问一句「脚本能不能把它重新造出来」；被文档引用的生成器必须放在
   会被跟踪的位置（`tools/`），不进构建目录。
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
10. **新代码按域归位**：壳与派发 → `src/appshell.rs`（继续变大前先按域拆，见「工作方式建议」）、
    会议域 → `src/meeting.rs`、编辑内核 → `src/edit/`、V 线绘制/布局 → `crates/crabpad-runtime/src/vline/`（产品适配仍在 `src/vline/`）、
    平台差异 → `src/appio.rs`、闸门工具 → `src/tools/`。
    （旧架构的 `src/meeting_host.rs`/`src/webhost/`/`src/bridge.rs` 属 `release/webview2`，
    主干没有这些文件，别按它们找代码。）

## 当前工程约定（融合后）

- 根 `Cargo.toml` = 原生工程（package `crabpad`），产物 `target\release\crabpad.exe`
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
- **闸门一条命令（2026-10-23 起；2026-10-31 增第 17 档，脚手架批次增第 18 档）**：`node tools/verify.cjs` = 5 个装载预检 +
  4 个覆盖率/台账工具（均 `target\release\crabpad-tools.exe <子命令>`）+ `check-coverage-tools.py`
  口径锁 + `node --test --test-concurrency=1 "tools/tests/*.test.cjs"` + 三套 `--shot*`
  + **2 条 ASR 探针**（`check-asr` 装载链路 / `check-asr --wav … --lang zh --expect 乡村振兴`
  真中文内容断言）+ **webref 跨引擎保真对照**（V 线 vs 官方 Browser Use 采集的同源六帧，
  同一不变量集双侧断言 + 几何逐轴 parity——「native-ui 展示与 web 端一致」的行为判据；
  工具链 `tools/build-webref.cjs` + `tools/check-webref.cjs`，孪生入口
  `tools/webref/entries/`）+ **layout CSS 布局数学/双引擎**（`tools/check-layout.cjs`，
  34 案例 × DPI 1/1.5/2 = 102 配对），共 **18 项**。
  webref/layout 需要官方 Browser Use 采集结果；缺少结果照记 FAIL，不从 shell 启动浏览器，
  逐条打印退出码/verdict，任一红即 exit 1；`tools/build-all.ps1 -Checks` 在 Rust release
  之后、组包之前跑它（红了别组包——30+ MB 的红产物会以上一代目录包的形态活到下一轮骗目检）。
  三套截图档**退出码不对称**：`--shot-ui` 失败 `exit(1)`，`--shot-app-full`（打完终态行走
  `el.exit()`）与 `--shot-vline`（在 join 回来的线程里 `return`）失败也退 0 ⇒ 结论只在 stdout
  的 verdict 行里，闸门一律按「exit=0 **且** verdict 为真」双闸收口；只看退出码会把红轮读成绿轮。
  缺 release 二进制时三条截图档**照记 FAIL**（缺件不能是静默绿）。闸门自己的区分力由
  `tools/tests/verify-gates.test.cjs` 用真实红/绿日志喂出来（判据必须有行为探针，见 A.26b）
- **每步留底 + 收口归档（2026-10-23 第十五批 E）**：`verify.cjs` 把每档的**原始 stdout+stderr**
  写 `target/verify/logs/<序号>-<闸门名>.txt`、把结论汇总写 `target/verify/verdict.txt`
  （开跑前先清空 `logs/`，否则改了闸门名的上一轮日志会跟新一轮凑成假配平）；随后
  `crabpad-tools.exe archive-evidence <批次标签>` 把整棵 `target/verify` + 打包对账搬到
  `docs/test-evidence/<批次标签>/`（含 `checksums.txt` 自列哈希）。**为什么必须搬出来**：
  `build-all.ps1` 的 ⓪ 步每次编译前清空 `target/`（防陈旧目检素材，规矩在第十二批），
  不搬则「本轮 32 帧 fails=0」只剩一句口头结论。四条 fail-closed 判据：缺结论表 /
  日志数 ≠ 闸门行数 / 打包三件套不齐 / 批次目录已存在且非空——全在写入**之前**拒绝
- 单项入口（要单独跑某一条时）：
  `target\release\crabpad-tools.exe {check-bridge,check-app,check-chrome,check-kernel,check-stores,coverage-bridge,coverage-reach,ledger-complete,coverage-sheet,styles,prepare-fonts,sha256-const,archive-evidence}`、
  `python tools/check-coverage-tools.py`（口径锁，真跑工具壳）；自测 `node --test "tools/tests/*.test.cjs"`。
  **2026-10-23 第十五批 C**：四条覆盖率/台账对账 + CSS 规则表编译器 + 字体/sha256 常量对账
  原先是 `tools/*.py` / `tools/vue-nativec/*` / `tools/prepare-fonts.ps1`，现已并入
  `src/tools/`（库）＋ `src/bin/crabpad-tools.rs`（控制台壳），旧脚本已删——`cargo test --lib`
  直接覆盖它们的解析函数。
  **2026-10-23 第十五批 D**：五个装载预检原住 `tools/check-*.cjs`（Node V8 替身），现住
  `src/tools/check.rs`，跑的是**产品真正使用的 QuickJS + 同一份 `VlineHost` 装载代码**，
  「预检绿、真机红」的环境差就此消失；`check-ui.cjs` 随之删除（四条场景判据被 `--shot-ui`
  逐条覆盖且更强）。下面 A.26–A.28 各条里出现的 `*.py` / `*.cjs` 名字请按「当时的实现」理解
- 台账：`docs/superpowers/specs/2026-10-14-crabpad-parity-ledger.md`（`docs/` 被忽略，改动用 `git add -f`）
- **闸门诚实性四条（A.26/A.26b/A.27/A.28，判据层规则；逐条红样与断言全文见台账
  `### A.26`–`### A.28`，由 `tools/check-coverage-tools.py` 的 C 族断言锁住）**：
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
  或 `CRABPAD_OLD_BRIDGE=…`（`src/tools/coverage.rs` 的 `old_bridge_candidates()` +
  `resolve_old_bridge()` 三级解析；已回测 75/75 无漂移）
- 已验证基线（2026-10-23 第十五批收口）：`cargo test --offline --release --lib` **532 passed /
  0 failed / 1 ignored**（468→532 全是本批 `src/tools/` 六模块的新单测）；`node tools/verify.cjs`
  **14 项 / 失败 0**（其中 `--shot-app-full` **32 帧 fails=0**，
  含 `theme-light/green/dark` + `fontsize-20` + `settings_geometry`/`find_geometry` +
  `pick`/`pick-applied` + `settings-open`/`settings-scrolled` + `sif-replace`/`sif-closed` +
  `edge`（描边像素对账）；`--shot-vline` 两条 verdict；`--shot-ui` 四场景 ALL PASS）；
  `smoke-window.ps1 -Suite all -WaitSec 12`（六例；原 `smoke-app-window.ps1` /
  `smoke-vline-window.ps1` 已于 2026-10-22 合并）PASS；`package-app.ps1` 产出 36.6 MB 目录 +
  18.7 MB zip；收口证据已归档 `docs/test-evidence/2026-10-23-批次15/`（见下条）
- 已验证基线（2026-10-25 会议语音整改批次）：`cargo test --offline --release --lib`
  **586 passed / 0 failed / 1 ignored**；`node tools/verify.cjs` **16 项 / 失败 0**
  （`--shot-app-full` **46 帧 fails=0**、`--shot-vline` 2/2、`--shot-ui` 四场景 ALL PASS、
  `check-asr` 两条含真中文内容断言）；`ui` 侧 `vue-tsc --noEmit` 干净 + `npm test` **90 passed**；
  `smoke-window.ps1 -Suite all -WaitSec 12` **六例 PASS**；`package-app.ps1` 产出
  **313.8 MB 目录 + 210 MB zip**（含 `asr\` 277 MB + `fonts\` 21 MB），包内 `crabpad.exe`
  独立跑 `--shot-app-full`（fails=0）与 `--shot-ui`（ALL PASS）均通过；证据归档
  `docs/test-evidence/2026-10-25-批次20/`（266 文件，搬动后按 `checksums.txt` 逐字节复核 0 mismatch）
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
- **agent 沙箱里新构建的 exe 只能写 `target/`**：对 `docs/` 与 `src/` 建目录/写文件一律
  `os error 5 拒绝访问`（同一文件 git-bash 的 `cp` 写得进去，`target/` 也写得进——是**进程**级
  写过滤，不是文件属性）。故 `archive-evidence` 直跑必然红（它会逐条打「拒绝访问」并以 exit=1
  收口——**这是正确行为，别为跑通而改成静默**）：跑法是先建临时根 `.tmp/evroot/`（`Cargo.toml`
  + `docs/` 真目录，`target/` 用**目录 junction** 指回仓库 `target/`）再加 `--root .tmp/evroot`
  跑，最后 git-bash `cp -r` 搬进 `docs/test-evidence/` 并按 `checksums.txt` 逐文件复核
  （清单记相对路径，搬动不改哈希）。**收 junction 用 `cmd /c rmdir <link>`，不要 `rm -rf`**——
  工具可能跟随它删到真实 `target/`。同类后果的还有 `crabpad-tools styles`（写
  `crates/crabpad-runtime/src/vline/native-styles.tbl`）：复算进 scratch 目录 + `cmp` 证明在场版本仍是当前 CSS 的产物，
  不能拿 `-SkipStyles` 当过关
- **血训速查（一句一条 = 改这块必须先知道的规则；批次叙事全文见
  `docs/superpowers/specs/2026-10-23-agents-md-appendix-history.md` 第二部分，
  执行记录见 native-plan-v2 §6.x、fidelity 规格 §2–§22、台账 A.29–A.35）**：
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
- **`<img>` 通道边界（勿当已完成）**：外部 SVG 经 `<img>` 只到解码 + 内禀尺寸、**不上屏**
  （`ImageAtlas::entry` 只接 Raster）；无 GIF/WebP 动画、无 EXIF 方向、`object-fit` 仅缺省
  fill、无 `@error`、图像 `border-radius` 未接；`PreviewPane` 仍是桩，打包态目检走 `--vline` 档
- **桥命令面 75/75 = 100%**（A.24 落地最后一条 `meetingStorageMigrate`；实现见 `src/meeting.rs`
  的 `migrate_meeting_sources`/`migrate_one_source`/`summarize_migration`，桥臂见 `src/appshell.rs`）
- **A.25 自动迁移接线**：改会议存储根 ⇒ 宿主自动发起整根迁移（不再依赖用户点重试）。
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
- 构建缓存注意：**2026-10-20 起 `target/` 已回到仓库内**（仓库根 `target/`；原先它在
  `.worktrees/gui-renderer/target`，该 worktree 已于 2026-10-22 删除并并入主干），
  默认直接 `cargo` 即可，无需设 `CARGO_TARGET_DIR`；原先仓库外的
  `D:\cache\code_agent\gui-build-cache\gui-target` 已整体搬入并删除该外部目录。
  `tools/*.ps1` 与 `package-app.ps1` 仍按 `$env:CARGO_TARGET_DIR` 优先解析产物路径
  （未设则回退仓库内 `target`），两套用法均可
- **构建目录每次编译前先清空（2026-10-22 起，`tools/build-all.ps1` 的 ⓪ 步）**：默认
  `cargo clean --offline` + 目录归零，删不干净即抛错（静默残留会让"全量构建"其实是增量）。
  理由是 §6.5 血训那类：陈旧 BMP/PNG 与上一代 `dist-app` 会骗过目检与对账。赶时间可
  `-SkipClean`，但那一轮目检素材不得用于收口。**编译产物一律落 `target/`（仓库根，已被
  忽略），不再有第二个产物目录**——因此 ⓪ 步会把上一轮的 `target/dist-app`、留底包、
  `--shot*` 素材一起清掉，要留底请在发起编译前先自行拷出构建目录。**工具不进构建目录**：
  `sha256-const.mjs` 与 `bmp2png.ps1` 曾住 `target/`，随清理丢失——前者已并入
  `crabpad-tools.exe sha256-const`（`src/tools/`，入库），后者因 `--shot*` 改直写 PNG
  后不再需要转换步骤，顺势不重建。规则：**被文档引用的生成器/脚本必须在会被跟踪的位置**
  **同一判据也管构建产物的「可再生性」**：`vue-bundle.cjs`（`--vline`/`--shot-vline` 的
  JS 侧）曾既不入库、`tools/build-ui.cjs` 里又没有它的一步，只能靠记忆手敲 esbuild 命令
  ⇒ 一次清理即不可恢复；已补为第 5 条 `buildOnce(ui/native/entries/vline.js → vue-bundle.cjs)`。
  凡是 gitignore 掉的运行期产物，都要问一句「脚本能不能把它重新造出来」
- **PowerShell 驱动 `crabpad.exe` 取退出码，必须 `Start-Process -Wait -PassThru`**：
  主程序是 `windows_subsystem = "windows"`（无控制台），`& exe ...` 在 PowerShell 里
  **不等待进程退出**就返回，`$LASTEXITCODE` 仍是 `$null` ⇒ `-ne 0` 恒真，门控把成功
  当失败抛错（实测：throw 之后 exe 的 stdout 才刷出「manifest: saved」）。
  凡在 `.ps1` 里要退出码，用 `$p = Start-Process ... -NoNewWindow -Wait -PassThru`
  再读 `$p.ExitCode`，不要读 `$LASTEXITCODE`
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

## 目录速览（当前原生线；旧 WebView2 的表见附录第一部分）

| 路径 | 用途 |
|---|---|
| `src/main.rs` | 进程入口：命令行旗标 → `appshell::run_app_full`（缺省即真实整壳）；`--vline`/`--shot-vline` 的 PoC 演示窗与 bench 也在这里 |
| `src/appshell.rs` | **产品主壳（最大文件）**：winit 事件循环、桥命令派发 `pump_bridge`、菜单/浮层/拾取器、主题 token（`theme_var_rgb`）、帧调度（`FrameScheduler`/`BlinkTicker`/`request_redraw`）、随包资产解析（`bundle_candidates`/`resolve_bundle`/`fatal_asset`）、截图回归 harness（`ShotState`/`shot_step`/`shot_assert`） |
| `src/appio.rs` | **平台层**：文件对话框 / 编码读写 / Win32 剪贴板 / 工作区取数 / 窗口落位 / 8.3 短路径 / 可读 fatal 弹窗——移植时与 `src/mem.rs` 一起替换 |
| `src/appstore.rs` | 设置持久化（`settings.json`） |
| `src/plugins.rs` | **插件域**：系统插件树发现/清单校验（系统 `exe\plugins\` → 开发态 `ui/public/plugins`；用户 `<data_root>\plugins\`）、语言映射（ext/显示名/monarch，先到先得同前端语义）、`pluginList` 载荷、`read_asset`（`app.local/plugins/<id>/<rel>` canonicalize 前缀校验，8MB 上限） |
| `crates/crabpad-runtime/src/asset_manifest.rs` `crates/crabpad-runtime/src/sha256.rs` `src/appicon.rs` `src/mem.rs` `crates/crabpad-runtime/src/ime.rs` | 随包清单校验 / 零依赖哈希 / 窗口图标 / 内存修剪 / IME |
| `src/shot.rs` | 截图出图与像素采样支撑（帧表在 `appshell.rs`） |
| `src/vline/` | 产品薄适配：`host.rs` 注入编辑内核/插件服务，`mod.rs` re-export 共享实现，`tests.rs` 保留依赖产品 bundle 的 MessageBox 几何回归 |
| `crates/crabpad-runtime/src/vline/` | 共享 V 线（CSS→盒模型→绘制）：`host.rs` QuickJS、`tree.rs` 建树/回收、`cssrules.rs` 规则表消费、两张 `native-*.tbl`、`product_sheet.rs` 产品兼容注册表（feature 门控）、`sheet.rs` 通用主题、`layout.rs` 布局/命中、`paint.rs` 绘制、`svg.rs` 内联 SVG |
| `crates/crabpad-stylec/src/` | 共享 CSS 解析/规则表编码：`css.rs`、`table.rs`；独立 `crabpad-stylec` 壳与产品 `tools::styles` 复用同一实现 |
| `crates/crabpad-runtime/src/render/` | `scene.rs` 四层 compose、`image.rs` `<img>` 解码/图集/后台装载、`atlas.rs`、`theme.rs`、`quad.wgsl` |
| `src/edit/` | 编辑内核：`doc.rs`/`find.rs`/`diff.rs`/`nav.rs`/`txn.rs`/`window_sched.rs`/`monarch/`（16 语言）+ `bridge.rs`（**内核桥**：`editor-shim.js` 的 `ITextModel` 代理 ↔ Rust `RopeDoc` 注册表） |
| `src/format.rs` `src/large.rs` `src/workspace_find.rs` `src/meeting.rs` `src/k0.rs` `crates/crabpad-runtime/src/view.rs` | 格式化 / 大文件与图片域宿主服务 / 跨文件查找替换 / 会议纪要管线 / K0 黄金差分 harness / M2.4 控件最小集视图模型（纯函数层） |
| `src/tools/` + `src/bin/crabpad-tools.rs` | **闸门工具**（库 + 控制台壳）：`check.rs` 装载预检（跑真 QuickJS）、`coverage.rs`、`styles.rs`（解析/编码委托 `crabpad-stylec`）、`assets.rs`、`evidence.rs` 归档——全部由 `cargo test --release --lib` 覆盖 |
| 根 `crabpad.js` + `ui/native/` | JS 侧：根 `crabpad.js` 是唯一入口（缺省整壳 → `app-full-bundle.cjs`）；`ui/native/entries/{vline,ui,app,chrome}.js` 为开发/中间态入口；`ui/native/components/` 是共享渲染器与宿主 shim（`ops-core.js`/`renderer-ops.js`/`host-shims.js`/`editor-shim.js`；`dom-ops.js` 已并入 `renderer-ops.js`）。五档产物统一落 `target/bundles/`（不入库） |
| `ui/` | UI 真源：`ui/src/**`（含 `ui/src/styles.css` = CSS 单源）、`ui/src/bridge/protocol/` 协议镜像、`ui/tests/` 前端单测、`ui/public/plugins/<id>/`（**系统插件树真源**：`plugin.json` + `main.js` + `lang/*.monarch.json` + `vendor/`；16 个逐语言插件，打包整目录拷到 `exe\plugins\`）；Vite 开发壳已删除，`npm run test` 之外不承担构建（打包走根 `tools/build-ui.cjs`） |
| `assets/` `assets/fonts/` | 图标资源 + `crabpad.rc`；随包 CJK 兜底字体（Noto Sans SC 两份 + OFL，`prepare-fonts` 只做哈希校验）。`assets/asr/` 是下载缓存，**已被 .gitignore 忽略**，不要 `git add -A` |
| `tools/` | `verify.cjs`（一条命令闸门）+ `tests/verify-gates.test.cjs`（闸门自己的探针）、`build-all.ps1`、`build-ui.cjs`、`package-app.ps1`、`build-installer-vline.ps1` + `crabpad-vline.iss` + `ChineseSimplified.isl`、`winprobe-lib.ps1`/`smoke-window.ps1`/`probe-window.ps1`、`probe-{find,settings,workspace}.cjs`、`check-coverage-tools.py`（口径锁，最后一个 .py）、`gen-icon.py`（SVG→逐尺寸 PNG→ICO，含满幅断言；依赖系统 Edge，产物入库） |
| `build.rs` | Windows 图标资源编译（非 Windows 直接早退）。**不含**旧「ui/dist → 资源字节表」内嵌段——V 线走外置 bundle，合并时勿整体覆盖 |
| `target/` | **唯一构建目录**（每次编译前清空；证据/留底必须在编译前搬出） |
| `docs/`（被 .gitignore 忽略，改动要 `git add -f`） | `superpowers/specs/` 设计规格与台账、`test-evidence/<批次>/` 收口证据 |

## 关键位置索引（写符号名，不写行号）

| 要看什么 | 去哪里 |
|---|---|
| 事件循环 / 帧调度 / 上屏唯一入口 | `src/appshell.rs`：`AppShell::resumed`、`FrameScheduler`、`BlinkTicker`、`request_redraw`、`refresh_hover` |
| 桥命令派发与回投递 | `src/appshell.rs`：`pump_bridge`（顺序契约：chrome 早退在派发前 → `push_host(replies)` → `flush_auto_migrate` → `deliver_bg`） |
| 会议域（状态机/存储树/迁移） | `src/meeting.rs`：`session_dir`、`migrate_meeting_sources`；接线在 `appshell::queue_auto_migrate`/`flush_auto_migrate` |
| 菜单与浮层 | `src/appshell.rs`：`menu_items`、`open_menu`、`open_picker`、`chrome_frame_tree`、`subtree_first_with_class`、`compose_layers` |
| 主题 / 字号 / 字体 | `src/appshell.rs`：`default_editor_settings`、`theme_var_rgb`；`crates/crabpad-runtime/src/render/theme.rs`；`Scale` 由 `fontSize/lineHeight/uiFontSize` 派生（钳位在 appshell） |
| CSS 与规则表 | `crates/crabpad-runtime/src/vline/cssrules.rs`：`apply_path`（权威层，逃生门 `CRABPAD_CSS_LAYER=0`）；产物 `crates/crabpad-runtime/src/vline/native-styles.tbl`；手写注册表 `crates/crabpad-runtime/src/vline/product_sheet.rs` |
| 布局 / 滚动 / 命中 | `crates/crabpad-runtime/src/vline/layout.rs`：`scrolls_y`、`ScrollRange`、`apply_scroll`（返回偏移表）、`hit_test_deep`；测量与绘制同源的 `attrs_of` 在 `crates/crabpad-runtime/src/vline/paint.rs`；滚轮归属 `appshell::nearest_scroll_container`/`nudge_scroll` |
| 绘制层与子树回收 | `crates/crabpad-runtime/src/vline/paint.rs`（`raised_from`、`split_raised`）、`crates/crabpad-runtime/src/vline/tree.rs`（`replay`、`subtree_ids`、`sweep_detached`） |
| 图像通道 | `crates/crabpad-runtime/src/render/image.rs`：`resolve_src`、`sniff`、`ImageStore`、`ImageAtlas`、`load_sync_all`（**禁用于活窗口 UI 线程**）；上屏顺序 `Scene::set_images` 在 `set_lines` 之后 |
| 编辑内核 | `src/edit/`：`doc.rs`、`find.rs`、`diff.rs`、`txn.rs`、`monarch/`；内核桥 `src/edit/bridge.rs`（`ITextModel` 代理 ↔ `RopeDoc`） |
| 平台差异（窗口/工作区/短路径/弹窗） | `src/appio.rs`：`primary_work_area`、`place_in_work_area`、`fatal_message_box` |
| 随包资产 | `crates/crabpad-runtime/src/asset_manifest.rs`（`find`/`verify_bytes`/`verify_bundle`）+ `crates/crabpad-runtime/src/sha256.rs` + `appshell::bundle_candidates`/`resolve_bundle`/`fatal_asset` |
| 插件体系 | 宿主 `src/plugins.rs`（`PluginRegistry::load`/`list_payload`/`lang_for_ext`/`monarch_json_for_ext`/`read_asset`）；接入点 `appshell::plugins`/`plugins_rc`、`VlineHost::install_asset_reader`（注入 `__crabpadPluginAsset`）；JS 侧 `ui/src/plugins/{host,registry,types}.ts`、`ui/src/scriptInject.ts`、`ui/native/components/editor-shim.js` 的 `<script>`/`fetch` 桩；清单校验/语言映射锁在同文件 `#[cfg(test)]`（`shipped_plugins_validate`、`system_plugin_ids_match_bundled_plugins`） |
| 截图回归 harness | `src/appshell.rs`：`ShotState`、`shot_step`（帧表）、`shot_assert`（像素判据）、`src/shot.rs`（出图）；JS 侧探针在各入口（`crabpad.js` / `ui/native/entries/*.js`）的 `VLINE` 通道 |
| 闸门工具 | `src/tools/`：`check.rs`（装载预检，跑产品同款 QuickJS + `VlineHost`）、`coverage.rs`、`styles.rs`（共享解析在 `crates/crabpad-stylec/src/css.rs`）、`evidence.rs::archive`；壳 `src/bin/crabpad-tools.rs` |
| 闸门编排 | `tools/verify.cjs`（`steps` + `exitOnly`/`gateShot*` 判据）与自己的区分力探针 `tools/tests/verify-gates.test.cjs` |

## 构建 / 验证（本机）

```powershell
rustup default stable-x86_64-pc-windows-msvc
$env:TEMP = "$PWD\target\tmp"; $env:TMP = $env:TEMP    # 否则约 94 个单测 PermissionDenied

cargo build  --offline --release      # 产物 target\release\{crabpad,crabpad-tools,k0}.exe
cargo test   --offline --release --workspace --lib   # 根包 + runtime + stylec
node tools\build-ui.cjs               # 改过 crabpad.js / ui/native/** 后重打五档 bundle
target\release\crabpad-tools.exe styles        # 改过 ui/src/styles.css 后重编规则表
node tools\verify.cjs                          # 18 项闸门（含 webref/layout；缺官方浏览器采集结果为 FAIL）
tools\build-all.ps1 -Checks                    # 从零：清空 target → bundle → 规则表 → release → 闸门 → 组包
tools\smoke-window.ps1 -Suite all -WaitSec 12  # 活窗口七例（含 scaffold；BitBlt 桌面真值）
target\release\crabpad-tools.exe archive-evidence <YYYY-MM-DD-批次N>   # 收口证据搬出 target/
```

> **只有 `--release` 能用**：debug  profil 在 `rquickjs-sys` 的 cc-rs 步骤挂。
> 改动顺序固定：UI 源（`ui/src/**`、`crabpad.js`、`ui/native/**`）→ 重打 bundle → 重编规则表 → cargo → 闸门。
> 两者都是**构建产物**（bundle 与 `.tbl`），只改源码等于没改。
> 环境坑：360 可能锁 `target\`（构建失败先暂停防护）；含中文的 `.ps1` 必须 UTF-8 **带 BOM**；
> 控制台重定向落盘是 **GBK**（`iconv -f GBK -t UTF-8` 再读）；主程序
> `windows_subsystem = "windows"` ⇒ PowerShell 里 `& exe` 不等退出，要退出码必须
> `Start-Process -Wait -PassThru` 读 `$p.ExitCode`；AV 下 GUI 冷启动可达 20s 量级，冒烟等待别按控制台速度估。

## 工作方式建议

- **先读代码再动手**，动完**给验证**（跑了什么命令、什么结果，别只说「应该没问题」）。
- **单步单任务**：一次一个可验证小改动；渲染/事件模型改动必须跑 `verify.cjs` + 活窗口冒烟。
- **拆分按「同域聚拢」判，不按行数判**：先切「只被单一模式消费、与运行期零共享可变状态」的面。
  已定的第一刀 = `src/appshell.rs` 的截图 harness（`ShotState` + `shot_step`…`shot_assert` 整段
  → `src/appshell/shotreg.rs`），验收 = 32 帧 verdict **逐字不变** + `--lib` 单测数不变；
  禁止「行数超标就拆」和一次切两刀。
- **改判据的那一批必须留红样**：新闸门/新断言落地时，同批附一条「它塌起来长什么样」的
  探针或日志，进批次上下文留底（`target/verify/batch*-context/` 先例）。
- **如遇冲突先问**：方案与协议/模块边界/依赖新增/删文件冲突时先请示，不要自作主张。

## 本文件不放什么（去哪里看）

| 要查的东西 | 位置 |
|---|---|
| 批次叙事与血训全文（M1/M2/M3 + 热修四至十一批） | `docs/superpowers/specs/2026-10-23-agents-md-appendix-history.md` 第二部分 |
| 旧 WebView2 宿主的 P0–P7 分期记录 | 同一文件第一部分（其**代码**在分支 `release/webview2`） |
| 逐条 parity 台账与 A.x 判据 | `docs/superpowers/specs/2026-10-14-crabpad-parity-ledger.md` |
| 保真/打包设计与各批终态数字 | `docs/superpowers/specs/2026-10-21-native-fidelity-hotfix-and-packaging-design.md`（§2–§26） |
| 原生线里程碑执行记录 | `docs/superpowers/specs/2026-10-20-native-plan-v2.md`（§6.x） |
| 某一轮的真实日志/截图/单测输出 | `docs/test-evidence/<批次>/` |
| 最近改了什么 | `git log` / `CHANGELOG.md`（不要靠本文件推断现状） |
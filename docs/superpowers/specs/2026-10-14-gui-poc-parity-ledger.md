# gui-poc（E5 新架构）对 WebView2 老架构的功能对齐台账

> 生成时间：2026-10-14 · 轮次 18/40 · 分支 `gui/renderer-poc`（worktree `.worktrees/gui-renderer`）
>
> **口径**：本表只写「可复现证据」。每一项的判定都能用下面三条命令之一重放，
> 不写印象、不写推断。已实测项（`已对齐 25` / `未对齐 50`）来自桥台账工具；
> 组件面与按设计不支持项来自模块清单与前端源码行号。

## 0. 复现口径（三条命令）

| 面 | 工具 | 命令 | 当前实测 |
|---|---|---|---|
| 桥命令 75 条 | `gui/tools/coverage-bridge.py` | `python gui/tools/coverage-bridge.py` | **已实现 25 / 75 = 33.3%，未实现 50** |
| 样式 class 覆盖 | `gui/tools/coverage-sheet.py` | `python gui/tools/coverage-sheet.py` | 老 CSS 声明 422 类 / `sheet.rs` 手写注册 101 / CSS 规则表 673 规则（**已切默认样式源**） |
| 回归基线 | 截图 + 单测 + 探针 | `gui-poc --shot-app-full` / `cargo test --release --lib` / `node gui/tools/check-*.cjs` | **十一帧 fails=0** / **225 passed 0 failed** / 12 探针全绿 |

判定用词：**已对齐** = 老架构行为在新架构有等效实现且有实测证据；**未对齐** = 老架构有、新架构没有（缺口）；**按设计不支持** = 新架构按四项决策**有意不做**（Monaco / WebView2 / Vue 运行期 / JS 引擎），不算缺陷。

---

## 1. 桥命令面：75 条逐项

老架构权威面 = `src/bridge.rs::parse_inbound` 顶层白名单臂（**75 条**，按臂缩进提取，与 `^ {8}"[A-Za-z]` 行数逐一致）。新架构实现面 = `gui/src/appshell.rs::bridge_command`。

### 1.1 已对齐（25 条）

| 命令 | 证据 |
|---|---|
| `ready` | `appshell.rs:985` → `init_sequence()`（init → sessionRestore → workspaceRoot → recoveryCandidates），对齐老架构 Init 后同序多包 |
| `fileOpen` | `appshell.rs:987`；十一帧截图 base 帧渲染出文件文本 |
| `fileSave` / `fileSaveAs` | `appshell.rs:1030/1083`；宿主单测含 BOM 写头往返 |
| `settingsGet` / `settingsPut` | `appshell.rs:1129/1131`；`probe-settings.cjs` PASS |
| `recentFiles` | `appshell.rs:1136` |
| `sessionSave` | `appshell.rs:1144`；截图非确定性修复依赖它 |
| `workspaceOpen` / `workspaceOpenPath` / `workspaceList` / `workspaceRemove` / `workspaceAliasSet` | `appshell.rs:1153/1158/1168/1190/1199`；`probe-workspace.cjs` PASS；第 9/10 帧工作区树断言（`.workspace-pane` + `ws-node` 行 > 0 + 夹具三文本） |
| `recentWorkspaces` | `appshell.rs:1188` |
| `backupSave` / `readBackup` / `clearBackups` | `appshell.rs:1212/1227/1249` |

### 1.2 未对齐（50 条，按域）

| 域 | 缺口 | 备注（含可见后果） |
|---|---|---|
| **会议 24** | `meetingStartDraft/Pause/Resume/Stop/Cancel/Status/Notes/RecordOn/RecordOff/Summarize/List/Open/Search/Archive/Reveal/AudioMerge/SettingsGet/SettingsSet/ProfilesGet/ProfileSave/ProfileDelete/TranslateSeg/RetrySeg/UpdateTranscript/Rename/ModeOn/ModeOff/StorageMigrate/CreateDraft/UpdateParticipants` | 会中工作台整体不可用：新架构无 `meeting*` 模块（见 §2.1）；前端 `ui/src/meeting/` 与 workbench 组件齐备，全在等宿主臂 |
| **编辑/大文件 6** | `readLines` `writeSlice` `readImage` `imagePaste` `searchFile` `searchFileExtract` | 大文件只读窗口/切片编辑/流式查找/截图粘贴/命中行导出不可用 |
| 查找替换 | — | **三条全实施**（A.12 查找 / A.13 替换 / A.14 取消）；A.14 起走后台线程 + outbox 投递，不再有「同步 + 时间闸」偏离 |
| **插件 2** | `pluginSetEnabled` `pluginUninstall` | `pluginList` 已按 A.10 补齐（即时应答，见 §1.3）；原**每次启动卡满 2s**——`ui/src/plugins/host.ts:77-95` 发 `pluginList` 后等回包，超时 2000ms 才空列表放行，而该超时在 `App.vue` ready 门控链上，sessionRestore/启动文件排队其后 |
| **编码 1** | `fileReinterpret` | 「以指定编码重读」不可用（`appio.rs` 只有检测式 `detect_and_decode`，无名编码读入口） |
| **格式化 1** | `formatTextReq` | JSON/XML/SQL/Markdown 格式化不可用；老架构 `src/lang.rs` 100KB，新架构无对应模块 |
| **缓存 1** | `cacheInfo` | 设置里缓存占用/清理入口不可用 |
| **未归类 15** | `cacheSetUdf` `cacheBrowse` `cacheClean` `portableSet` `pickFolder` `runCommand` `diffPick` `memInfo` `memRelease` `meetingCreateDraft` `meetingStartDraft` `meetingUpdateParticipants` `meetingRename` `meetingModeOn` `meetingModeOff` | 便携模式/缓存位置/选择目录/运行命令/文件对比/内存信息/会议草稿族 |

### 1.2b 结构性缺口（不是某条命令，但同属启动/文件面）

> **状态：已修（A.11）** —— `main.rs` 增裸位置参数兜底（OS 双击形式）+ app 档前调
> `appshell::set_startup_file`（进程级 static，避开入口表 `fn(Option<String>,bool)`
> 的 shot_dir 语义冲突）；`appshell.rs` 的 `ready` 臂在 `init_sequence()` 之后取走启动
> 文件并复用既有 `open_path` + `push_state`，与老架构 `STARTUP_OPEN` 同序。
> 证据：`CRABPAD_DIAG_BRIDGE=1` 下 `--file <路径>` 与**裸位置参数**两种形式均出
> `diag-bridge: startup-file opened -> …`；十一帧截图 `fails=0`（无 --file 基线不受扰）；
> 单测 225 passed/0 failed；打包版同项复核：**打包 exe 启动后窗口标题为 `startup-marker.md — CrabPad`** —— 文件真的开了、标签建了、标题贯通（这条同时**排除**了上一轮「标题不镜像启动文件」的猜想：标题机制一直是好的，只是文件从没开过）；帧级 `bmpdiff`（有/无启动文件两次 shot）差异集中在 `app-tabs.bmp` **7534 px / 0.24%**（多出的标签条），其余帧 25~325 px。

| 缺口 | 根因（读代码实测，非推断） | 后果 |
|---|---|---|
| **启动文件 / 文件关联完全不可用** | ① `gui/src/main.rs:150-217` 参数循环只有 `--x` 分支，**无 bare 位置参数兜底** —— OS 双击关联文件的形式是 `crabpad.exe <路径>`（不带旗标），该路径被静默丢弃；② `--file <路径>` 虽解析进 `file_arg`，但只在 `:224`/`:245` 交给 `bench_m5_run`/`shot_m5_run`，**app 档从未接收**；③ `appshell.rs:2746 pub fn run_app_full(shot_dir, diag_frame)` 签名里根本没有启动文件参数，`:230` 入口表签名 `fn(Option<String>, bool)` 也只传 shot/diag | 双击关联文件或带路径启动 → 开窗但**不打开该文件**。老架构此能力早已实施（2026-09-17「双击启动文件标签定位修复」）且修过焦点仲裁 |

**判定为真实缺口的证据链**：三轮窗口探针（`--file` 相对路径 / 绝对路径 / 抓宿主 stdout）标题始终
`未命名 — CrabPad`、宿主 stdout 空 → 转读代码路径，上表三条独立命中（解析丢弃 + 传递缺失 + 签名无此参数），
根因闭合。**先前（A.10）记为「未能确认打开」的开放项，本轮定位为确认缺口**。
修法（下一轮）：`main.rs` 位置参数兜底 + 把启动文件传进 app 档 + ready 门控后发 `fileOpen`
（老架构 `STARTUP_OPEN` 同模式）+ 标签焦点仲裁（新架构前端已有 `resolveRestoredActiveIndex` 可复用）。
'### 1.3 近期已修（A.8 / A.10 / A.12，从「未对齐」移出）

**A.12 `searchInFiles`（跨文件查找，P4）**：新模块 `gui/src/workspace_find.rs` + `bridge_command`
增臂。**匹配核心复用 `edit::find`**（`Condition`/`Rule`/`line_matches`），不复制第三份条件模型
（老架构体检把「查找条件模型双实现」记为已知偏离，新架构不再加一份）；回包形状严格对齐
`ui/src/bridge/protocol/editor.ts:SearchInFilesResultMessage`（`{t,results:[{path,hits:[{line,text}]}],
truncated,scanned,skipped,error?}`），且**有形状单测**兜底（旧宿主 `minutes:null` 整包被弃的教训）。
**已知偏离（未对齐）**：老架构 2026-09-15 已把此命令后台化（escape UI 消息泵），新架构**没有**
「后台线程→UI 线程回包」设施，故本切片**同步**执行，改用硬上限封顶 UI 阻塞——时间闸 1500ms +
文件数 5000 + 单文件 1MB + 命中 5000 + 跳过 `.git`/`node_modules`/`target` 等重目录与二进制。
`searchCancel` 因此在同步模型下**无意义**（扫描期间 UI 线程收不到取消消息），故意不实现空壳。
验证：单测 8 个（通配/过滤/跨文件命中/上限截断/大小写与整词/回包形状/错误分支）→ 全套
**233 passed / 0 failed**；十一帧截图 `fails=0`；桥台账 22/75 → **23/75 = 30.7%**。
**A.13 `replaceInFiles`（跨文件替换）+ A.12 口径纠偏**：`workspace_find` 增 `replace_in_files`
/`plain_replace_line`/`replace_reply_json`/`replace_from_payload`，`bridge_command` 增臂
（留底回调 = `appstore::write_backup`，即老架构 `backup::write_backup` 的新架构对应物）。
逐条镜像老架构 `host::replace_in_files`：root 非目录 → error；超限文件静默跳过；读/写失败
进 `errors` 继续（**部分成功语义**）；解码后含 NUL 跳过（二进制不写）；逐行**字面量**替换并
保真行尾（剥 `\r` 匹配、回拼）；`replacements` = **变化行数**（同行多处只算 1，老架构
zip/filter 口径）；按原编码 + BOM 标志回写（`save_encode_with_bom` + `fs::write` 与老
`write_file_preserve` 同构）。

**同时纠偏 A.12 里「自作主张」的口径**（本轮通读老 `host.rs` 才发现，属于上一轮我引入的
**假对齐**）：① 上限数字——老架构 20000 文件 / 32MB 单文件 / 2000 命中 / **300 字预览截断**，
我写了 5000 / 1MB / 5000 且预览不截断；后果：1~32MB 的文件被静默跳过（老版能搜到）、超长行
可能撑爆桥消息（老版有 300 字闸）→ 已改回老架构数字 + 补预览截断（无省略号，同老架构）。
② **跳过目录清单**——老架构 `walk_files` 一个都不跳（.git/node_modules/target 里命中就是
命中），我自作主张跳了 8 个重目录 → 结果集与老版不同 → **已撤**（不跳任何目录；reparse
point 目录靠 `file_type()` 非 dir 天然不递归，与老架构同）。③ `scanned` 口径——老架构 =
候选文件数（被跳过的也计入），我算的是「成功读取数」→ 已改；二进制判据也从「前 8KB 裸字节
含 NUL」改回老架构的「**解码后**文本含 NUL」。④ 保留一处显式更严：空 pattern 直接 error
（老架构无守卫，空模式会退化成逐字符插入）。小偏离一处：结果按路径排序（老架构为遍历序）。

验证：单测 **240 passed / 0 failed**（workspace_find 新增/改写 8 个：老遍历口径对照、预览
截断、超限计数、替换计数+留底、UTF-8 BOM 与 **GBK 双字节原样保留**、字面量非正则、二进制
不写、回包形状与错误分支）；十一帧截图 `fails=0`；桥台账 23/75 → **24/75 = 32.0%**。
**A.14 后台线程 → UI 线程回包设施（补齐老架构 `spawn_bg` + `post_to_ui`）**：新架构此前
没有这条通道，是 A.12/A.13「同步 + 时间闸」偏离的**根因**。本轮补上：

```
后台线程 ──push──> BG_OUTBOX ──send_event 唤醒──> user_event（UI 线程）drain
                                                    └─> chrome.push_host(js)
```

- `BridgeOutcome` 增 `Deferred`；`spawn_bg(name, work)`（命名线程 + 结果入 outbox + 唤醒）；
  `BgEvent` 用户事件 + `ApplicationHandler<BgEvent>::user_event` 在 UI 线程投递并
  `request_redraw`（空闲事件循环原本会一直阻塞）；三个入口 `run_app*` 统一改
  `EventLoop::<BgEvent>::with_user_event()` + `set_bg_proxy(event_loop.create_proxy())`。
- **设计要点：事件只当唤醒提示，出站消息以 outbox 为准** —— proxy 未建、事件被合并、
  或无事件循环（单测）时，`pump_bridge` 兜底 drain，**不丢包**；线程启动失败也把闭包从
  槽里取回同步跑（`Builder::spawn` 失败会吞掉闭包）。
- `searchInFiles`/`replaceInFiles` 改后台执行（老架构 2026-09-15 同款整改）；
  `SEARCH_LOCK` = 老架构 `SEARCH_IN_FILES_LOCK`（回包无 reqId，靠串行保「先请求先回包」，
  防旧结果覆写新结果）。`replaceInFiles` 的留底回调把 store 根取成 owned PathBuf
  （后台闭包须 `'static`，不能借 self）。
- **`searchCancel` 从「未实现」转为已对齐**：同步模型下它结构上不可能生效（扫描占着 UI
  线程收不到取消消息），后台化后取消位在扫描循环里逐条目检查 → 真的能停（返回部分结果
  + `truncated=true`）。
- **同时撤掉时间闸这个已无理由的偏离**：`Caps.max_millis` 缺省 `u128::MAX`（= 关）。
  A.12/A.13 加它是因为同步执行需要「冻 UI 上界」；后台化后该理由消失，再留着会让大仓
  扫描被静默截断成老版不会有的部分结果。工作量改由老架构同款的 `max_files`/`max_file_bytes`
  /`max_hits` 约束。字段保留供测试与将来限流。

**证据（`CRABPAD_DIAG_BG_SEARCH=<dir>` 自检，走真实桥入口）**：`自检派发 searchInFiles
→ 桥入口返回 Deferred（已交后台）→ 线程[search-in-files] 产出 3932 字节 → 入 outbox +
唤醒事件循环 → user_event 唤醒 → 投递 1 条回包给 JS`。**四步顺序本身就是「UI 线程未被
阻塞」的证据**（Deferred 先返回，线程后完成）。十一帧截图两次均 `fails=0 / PASS(App 骨架
十一帧)`（无 diag 变量时行为零变化）；单测 **240 passed / 0 failed**；桥台账
24/75 → **25/75 = 33.3%**（查找替换域 **3/3 全实施**）。

**教训（本轮真踩到）**：我连续两次用 `Select-String "^test result"` 过滤 `cargo test`
输出，而那次测试**根本没编译过**（`BridgeOutcome` 增 `Deferred` 后一处测试内 match 变成
非穷尽）——过滤模式看不见编译错误，于是「单测无输出」被我一闪而过当成输出被吞。**过滤
cargo 输出时必须先看尾部原文**，绿色结论只能来自完整的 `test result` 行。'

`windowMin` `windowMax` `windowClose` `windowDrag` 四条此前**全落进 `_ => Silent` 静默无效**——`ui/src/App.vue:557-558` 的 – / □ 按钮、`:106` 标题栏拖拽、`ui/src/bridge/client.ts:57` 的 ✕ 都在发它们。已实现（winit 同义 API）+ 同时把窗口改为**无边框**（老架构即无边框 + 自绘标题栏，此前系统标题栏与自绘标题栏双层并存）。

证据：`gui/tools/probe-window-style.ps1` —— 无边框时**窗口 rect == 客户区**（边框差 **0px**）；反事实（临时注释该行重建）客户区 0x0、边框差 **25px**。WM_CLOSE 退出码 0。
**遗留**：端到端点击（真点 – / □ / ✕ / 拖标题栏）需人工或物理输入注入，'本轮只到「编译通过 + 与既有 `request_exit()` 同路径」。

**A.10 `pluginList`（消除启动 2s 停顿）**：`ui/src/plugins/host.ts:77-95` 在**有宿主**时发 `pluginList`
并 `setTimeout(2000)` 等回包（无宿主才走立即空列表短路），该 Promise 被 `App.vue` 的 ready 门控 await →
新架构此前从无此臂，**每次启动白等满 2s** 才冲刷排队中的 sessionRestore/启动文件。
现补回包 `{t:"pluginListResult",plugins:[],pluginsDir:null}`（与 host.ts 自身退化路径同形；不谎报
一个放了插件也无效的目录）。证据：`CRABPAD_DIAG_BRIDGE=1` 下 `--shot-app-full` 留痕
`diag-bridge: pluginList -> pluginListResult(空清单, 即时应答)` —— 真实 App.vue 初始化序列里该臂
被走到并当场回包即判据（JS 等的就是这条消息；没它必走满 2000ms）。
**边界如实**：这只对齐「有问必答」的契约；插件**发现/装载/main.js 执行**仍属未对齐（§3 末行决策）。'

---

## 2. 组件面：23 个

### 2.1 未对齐（前端齐备、宿主缺失 —— 结构性缺口）

新架构 `gui/src` 模块清单（实测）**没有** `meeting*`、`plugins.rs`、`lang.rs`、`cache.rs`、`find.rs`（工作区级）、`db.rs`、`http.rs`、`session.rs`、`backup.rs`、`single_instance.rs`、`meminfo.rs`。老架构对应模块体量：`meeting_host.rs` 184KB、`meeting.rs` 123KB、`lang.rs` 100KB、`db.rs` 78KB、`host.rs` 69KB、`plugins.rs` 26KB。

| 组件 | 状态 | 证据 |
|---|---|---|
| `MeetingMode.vue` / `MeetingHome.vue` / `MeetingSettingsDialog.vue` / `TranscriptStream.vue` / `ParticipantAddDialog.vue` / `ParticipantManagerDialog.vue` | **未对齐** | §1.2 会议 24 条桥令全缺 + 无 `meeting*` 模块 → 进入工作台无任何回包 |
| `PreviewPane.vue` | **未对齐** | 新架构以 `gui/stubs/PreviewPane.vue`（905B）替换，仅满足接口契约；Markdown/SVG/图片预览无宿主管线 |
| `SearchInFilesPanel.vue` / `sif-form` | **未对齐** | 依赖 `searchInFiles`/`replaceInFiles`（缺） |
| 设置面板插件管理区 | **未对齐** | 依赖 `pluginList`（缺），且启动因此卡 2s |
| 查找面板 `FindPanel.vue` | **部分**：前端链路已验（`probe-find.cjs` PASS），宿主跨文件命令缺 | 同 §1.2 查找 3 |

### 2.2 已对齐（本轮及既往验证）

| 面 | 证据 |
|---|---|
| 整壳 chrome（标题栏/菜单栏/标签栏/状态栏/编辑区五带） | 十一帧截图；`check-app.cjs`「store 变更驱动整壳重渲染」PASS |
| 标签栏空态 → 建标签迁移 | 第 11 帧 `probeStore("newTab")` → `bar=true n_tab=1 named=true` assert=PASS |
| 样式引擎 | CSS 规则表 673 规则**已切默认样式源**；`.tabbar-row` = 1680x**68**（34 逻辑 × scale2，与 `styles.css` `min-height:34px` 逐位相符），`CRABPAD_CSS_LAYER=0` 可回退旧行为 |
| DPI 缩放 | `--diag-frame`：titlebar 88 / statusbar 48 / 文本 26px（scale=2 全链路） |
| 编辑内核 | `gui/src/edit/`（`doc.rs` rope、`txn.rs` 事务、`monarch/` 高亮、`window_sched.rs` 大文件换窗、`find.rs` 文内查找、`diff.rs`）——Monaco 已按设计丢弃，文本编辑自研；Rust 侧绘制编辑表面（`EditorSurface`），前端 `EditorHost.vue` 为契约桩（`gui/stubs/EditorHost.vue`，`emit('ready')` 必须保留，否则会话恢复永久排队） |
| 内核桥 `__kb` | 12 个同步函数，QuickJS 装载期注入；`check-kernel.cjs` PASS（含无 `__kb` 退化路径） |
| 桥客户端零改动 | `ui/src/bridge/client.ts` 未改，靠 `window.chrome?.webview.postMessage` shim；`check-bridge.cjs` PASS |

---

## 3. 按设计不支持（不算缺陷）

| 项 | 依据 |
|---|---|
| Monaco 编辑器与 `ui/public/vendor/monaco/**` | 用户明确「Monaco 不再计划内，所有文本编辑自研」；新架构 `edit/` 自研内核替代 |
| WebView2 / WebHost COM | 四项决策②「运行期去 JS 引擎，全部编译到 Rust」；新架构 = wgpu + winit 自绘 |
| Vue 运行期（`vue` runtime-core + RendererOptions 补丁） | 决策①「产物 = 原生 IR + 极薄运行期」；`ui/src/**` 零改动红线保留（前端源码仍按老架构书写，由 gui-poc 侧承载） |
| 插件 `main.js`（UMD，`CrabPadPlugin.activate(ctx)`）在宿主内执行 | 决策②后插件 JS 无处运行 —— **待用户拍板**（规格 §4-C）：(a) 插件一并编译 (b) 仅插件保留受限 JS 引擎 (c) 声明式清单 + 内建 Rust 实现。**这是当前唯一阻塞项** |
| `meetingExportDocx` | 老架构自身即未实施（P7-M4 记录：按「新增依赖先确认」约定留待确认） |

---

## 4. 已知缺陷与开放项（与对齐无关，但要跟踪）

1. ~~**启动 2s 停顿**~~ **已修（A.10）**：见 §1.3。插件**发现/装载/执行**仍未移植（老 `plugins.rs` 26KB），属未对齐。
2. **`*` 通用选择器规则被丢弃**：`compile-styles.mjs` 的 `parseCss` 对无 tag/id/class 的 compound 产出空 chain → 老 CSS `*{box-sizing:border-box;margin:0;padding:0}` reset 未进规则表，需先有框架侧 box-sizing 语义。
3. **伪元素规则整条丢弃**：`:before/:after/::x` 规则载入期过滤（17 行），策略待定（当前丢弃是有意的，见 A.4 修复）。
4. **探针自身教训（已写进工具注释）**：覆盖面工具的分母必须独立计数校正（A.7 三次假数 71→36→75）；窗口样式判定必须用 rect vs 客户区（样式位保留 WS_CAPTION，A.8 误判过一次）；`cargo test` 只重建测试骨架，行为验证必须 rebuilt bin（A.6 踩坑）。

---

## 5. 结论

- **桥命令：25/75 = 33.3% 已对齐。** 已对齐集中在**设置/会话（4/4）、文件（3/4）、工作区（2/3）、窗口（4/4，本轮补齐）**。
- **三个大块 0 起步**：会议 24、编辑/大文件 6、查找替换 0（三条全实施：A.12/A.13/A.14）；另有插件 2、格式化 1、编码 1、缓存 1。
- **可见优先级建议**（按「用户打开就会碰到」排序）：① ~~`pluginList`~~（A.10 已修）② 查找替换 0（三条全实施：A.12/A.13/A.14） ③ 编辑/大文件 6 ④ 格式化 1 ⑤ 编码/缓存 ⑥ 插件系统全量 ⑦ 会议 24。
- **按设计不支持的 5 项**已单列，其中**插件 JS 执行形态是唯一阻塞决策**（§3 末行）。
- 回归基线：单测 **225 passed / 0 failed**、十一帧截图 **fails=0**、12 个 JS 探针全绿；发行版 `gui/target/dist-app/crabpad-vline.zip`（约 16.4MB，`Data\portable.marker` 便携隔离）。

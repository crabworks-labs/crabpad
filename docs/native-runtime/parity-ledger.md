# CrabPad 原生运行时对 WebView2 老架构的功能对齐台账

> **2026-11-22 当前源码入口**：产品与所有 Rust 实现在 `backend/`；桥派发权威为
> `backend/crates/crabpad-host/src/appshell/bridge.rs::bridge_command`，工具为
> `backend/crates/crabpad-tools/src/coverage.rs` 和 `backend/tools/check-coverage-tools.py`。
> 根 `Cargo.toml` 是 virtual workspace，版本来自 `backend/Cargo.toml`。
>
> **当前派发面 80 条，旧架构逐项分母 75 条**。目录重组未新增/改名协议；旧侧缺失时工具
> 显式降级「未校验」，当前 80 条统计不能当作完成旧 75 条的对账。活跃架构与验收状态见
> `backend/README.md`、`docs/build-release/plan.md`；最终计数来自本轮证据而非历史基线。
>
> 本文件 2026-11-19 迁移自历史 parity 台账。§0 更新为当前可运行入口；**§1 之后的采样值、
> A.x 判据、旧路径/行号与曾缺失的能力均保留为当时记录**，不是要求今天旧文件还在盘上，
> 也不是当前功能边界。原生成时间 2026-10-14 · 轮次 32/40 · 分支 `gui/renderer-poc`。
> 2026-10-19 的 `gui/` 上提、旧 WebView2 的 Git/仓库外快照均为历史。
>
> 判定只凭可复现证据，不写印象或推断。「有分派」「可达」「功能对等」分别报告；
> 历史 `已对齐 72` / `未对齐 0` 不改写成未经本轮验证的结论。

## 0. 复现口径（命令表）

| 面 | 工具 | 命令 | 当前实测 |
|---|---|---|---|
| 当前分派 / 旧架构分母 | `backend/crates/crabpad-tools/src/coverage.rs` → 工具壳 | `target\release\crabpad-tools.exe coverage-bridge` | **当前真实函数有 80 条分派**；旧侧 75 条仅在实际提供归档时计算交集。缺旧源输出未校验，不能当作 75/75 对账；A.24 的历史 75/75 留在 §1/A.x |
| 已实现命令的 UI 可达性 | `backend/crates/crabpad-tools/src/coverage.rs` → 工具壳 | `target\release\crabpad-tools.exe coverage-reach [归档目录]`（亦读 `CRABPAD_OLD_BRIDGE`） | 见 §1.2c：A.15 六条**命令面已对齐、功能面 0/6 可达**（调用点的事件/API 面未接 / 被大文件标签门控；原记「调用点在桩文件」的依据已于 2026-10-23 作废）（A.35 起原 `coverage-reach.py` 并入宿主工具壳，三态口径不变） |
| 台账逐条覆盖 | `backend/crates/crabpad-tools/src/coverage.rs` → 工具壳 | `target\release\crabpad-tools.exe ledger-complete [归档目录]`（亦读 `CRABPAD_OLD_BRIDGE`） | 老架构 75 条命令在台账中逐一出现（原 `check-ledger-complete.py`，A.35 并入工具壳；A.35 起与 `coverage-reach` 同一三级入口，此前只认 argv——设了环境变量而它仍打「已归档到仓库外」= 同族两个工具对同一指向各说一套） |
| 样式 class 覆盖 | `backend/crates/crabpad-tools/src/styles.rs` + `backend/crates/crabpad-runtime/src/vline/cssrules.rs` → 工具壳 | `target\release\crabpad-tools.exe coverage-sheet`（先跑 `styles` 生成 `target/native-styles.json`） | 老 CSS 声明 422 类 / `sheet.rs` 手写注册 101 / CSS 规则表 673 规则（**已切默认样式源**；A.35 起原 `vue-nativec/coverage-sheet.py` 并入宿主工具壳） |
| §0 口径自检（A.23 新增，A.26/A.26b/A.27/A.28 扩断言，A.35 改驱工具壳） | `backend/tools/check-coverage-tools.py`（根同名脚本仅兼容委托） | `python backend/tools/check-coverage-tools.py` | **A：§0 引用的每个工具路径真实存在（含工具壳 exe）；B：`tools` 下每个残留 python 工具都带 UTF-8 输出守卫；B′：工具壳中文输出以 UTF-8 字节写出且可严格解码；C：`coverage-reach` 的老分母降级必须显式记账（`degraded` 未指定路径且文件缺失 / `broken` 存在但提取不到 / `typo` 显式指定却不可用，**三态分开**）、漂移比对须门控、降级态须向读者挑明；C5/C5b 外部指向入口且已接线；C6 行为探针——真起子进程、以 argv/env 双入口 import 模块后比对 `OLD_BRIDGE` 实际解析结果；C7–C12 数据来源行为探针——真跑工具核对**打印的老分母数字与退出码**（假归档 2 条臂⇒必须打印 2 / 解析失败⇒非零退出 / 候选按 `fn parse_inbound` 挑 / **未指定路径时**真缺失⇒降级 exit=0 / 非 UTF-8 二进制⇒不得抛 traceback 而须走同一 broken 归因 / **显式指定却不可用**⇒非零退出且不得套用「已归档到仓库外」）；C13 同族工具 `ledger-complete` 三态亦须真跑核对（无参数且无文件⇒exit=0 且明示未校验 / 显式给不可用路径⇒非零（argv 与 env 双入口都要）/ 存在但提取不到 `enum Inbound`⇒非零）**（防「可复现口径自身不可复现」复发——A.23 首跑 exit=1 两处问题，修后 exit=0；A.26 补 C 防工具拿自己的数自证；A.26b 补 C6 防「一行短路让字面断言全绿而入口已死」；A.27 补 C7–C12 防「入口正常但输出被换成同源的数」；C13 同族工具 `check-ledger-complete.py` 三态亦须真跑核对（无参数且无文件⇒exit=0 且明示未校验 / 显式给不可用路径⇒非零 / 存在但提取不到 `enum Inbound`⇒非零）；**C14/C15 存在≠读得出来**——归档内 `src/bridge.rs` 若是**目录**（`exists()` 仍为 True、`open()` 抛 `PermissionError`），两工具都必须非零退出且归因「读取失败：<原因>」，**不得**折叠成「提取口径失效」，同时「读得到但没有命令臂」时**不得**出现「读取失败」（两种原因折叠会把「你给的是个目录」误导成「解析器坏了」）**（防「可复现口径自身不可复现」复发——A.23 首跑 exit=1 两处问题，修后 exit=0；A.26 补 C 防工具拿自己的数自证；A.26b 补 C6 防「一行短路让字面断言全绿而入口已死」；A.27 补 C7–C12 防「入口正常但输出被换成同源的数」；C13 补同族工具未跟着收；A.28 补 C14/C15 防「存在但读不出来」被当成口径漂移；A.35 把 C 族从「源码字面匹配」整体改成真起 `crabpad-tools.exe` 子进程比对退出码与文案，另补 **D：无法行为化的门控保留字面锁并写明为什么抓不住**） |
| 当前完整回归入口 | `tools/verify.cjs`（18 门） | `node tools/verify.cjs` / `cargo test --offline --locked --release --workspace --all-targets -- --test-threads=1` / `tools\smoke-window.ps1 -Suite all` | **本轮完整结果以新证据为准，不预填全绿**。18 门＝5 装载预检 + 4 覆盖率/台账 + 1 外部口径锁 + 1 全仓 Node（root/backend 两目录串行）+ 3 截图 + 2 ASR + webref + layout。截图按 exit=0 **且** verdict 真，帧/场景数从输出读取；缺二进制/bundle/官方浏览器结果照 FAIL。webref 六帧与 layout 34×DPI[1,1.5,2]=102 配对不缩分母；原始日志/结论配平和 archive-evidence 四条 fail-closed 不变 |

判定用词：**已对齐** = 老架构行为在新架构有等效实现且有实测证据；**未对齐** = 老架构有、新架构没有（缺口）；**按设计不支持** = 目标架构的四项决策（Monaco / WebView2 / Vue 运行期 / JS 引擎）**有意不做**，不算缺陷——**注意这是目标态，当前运行期仍是 QuickJS + Vue runtime（编译器仅阶段 A 已落地）**，见 §3 开头的口径校正。

---

## 1. 桥命令面：75 条逐项

老架构权威面 = `src/bridge.rs::parse_inbound` 顶层白名单臂（**75 条**，按臂缩进提取，与 `^ {8}"[A-Za-z]` 行数逐一致）。新架构实现面 = `src/appshell.rs::bridge_command`。

### 1.1 已对齐（72 条）

> **口径分界（A.22 起显式化）**：`coverage-bridge.py` 统计的是**命令已分派**（`bridge_command`
> 有臂、不再静默丢包）；本表 §1.1 统计的是**功能已对齐**（老架构行为有等效实现 + 实测证据）。
> A.24 起两者**相差 3 条**：`meetingSummarize`/`meetingTranslateSeg`/`meetingRetrySeg`
> 已接线并如实回包（不再是静默丢包），但依赖 LLM/ASR 调用面 ⇒ 留在 §1.2。
> 故 `已分派 75` = §1.1 的 72 + §1.2 中「命令面已接线」的 3。

> **可达性别混淆**：本表判定的是**桥命令面**（老架构有此命令 + 新架构有等效实现 + 实测证据），
> **不等于**「用户点得到」。A.15 的六条大文件/图片命令即为「命令已对齐、UI 暂不可达」，
> 机械事实与根因见 §1.2c。

| 命令 | 证据 |
|---|---|
| `ready` | `appshell.rs:985` → `init_sequence()`（init → sessionRestore → workspaceRoot → recoveryCandidates），对齐老架构 Init 后同序多包 |
| `fileOpen` | `appshell.rs:987`；十一帧截图 base 帧渲染出文件文本 |
| `fileSave` / `fileSaveAs` | `appshell.rs:1030/1083`；宿主单测含 BOM 写头往返 |
| `fileReinterpret` | A.19：`appio::read_file_as`/`decode_as`（按 UTF-8/GBK/UTF-16LE/UTF-16BE 名解码、剥 BOM + lossy、超 32MB 拒绝）+ `surface::replace_all`（同一份 rope 原地改写，A.17 前端 model 仍绑同句柄）+ `bridge_command` 臂回 `fileReopened` 六键（path/text/encoding/format/bom）；宿主标签编码/BOM/文本同步落地，大文件标签明示拒绝 |
| `settingsGet` / `settingsPut` | `appshell.rs:1129/1131`；`probe-settings.cjs` PASS |
| `recentFiles` | `appshell.rs:1136` |
| `sessionSave` | `appshell.rs:1144`；截图非确定性修复依赖它 |
| `workspaceOpen` / `workspaceOpenPath` / `workspaceList` / `workspaceRemove` / `workspaceAliasSet` | `appshell.rs:1153/1158/1168/1190/1199`；`probe-workspace.cjs` PASS；第 9/10 帧工作区树断言（`.workspace-pane` + `ws-node` 行 > 0 + 夹具三文本） |
| `recentWorkspaces` | `appshell.rs:1188` |
| `backupSave` / `readBackup` / `clearBackups` | `appshell.rs:1212/1227/1249` |
| `searchInFiles` / `replaceInFiles` / `searchCancel` | A.12/A.13/A.14（见 §1.3）；注意 A.15 纠偏：`searchCancel` 的真实作用对象是 `searchFile`（老 `SEARCH_SEQ`），不是 `searchInFiles` |
| `pluginList` | A.10（见 §1.3） |
| `windowMin` / `windowMax` / `windowClose` / `windowDrag` | A.8（见 §1.3）；`tools/probe-window.ps1 -What styles` 无边框 rect==客户区（边框差 0px） |
| `readLines` / `writeSlice` | A.15：`src/large.rs` 行窗口（BOM/CRLF 剥除、`count` clamp 2000、每次全文件数总行数）+ 切片写回（两遍流式、主导行尾重排、头尾原样字节、tmp+rename、`totalLinesBefore` 校验、返回新总行数） |
| `searchFile` / `searchFileExtract` | A.15：首命中急送 + 每 500 一批 + 进度双闸（8192 行 / 350ms，带 `scannedBytes/totalBytes`）+ 命中上限 10000 截断 + `seq` 失效取消；提取命中行**全文**（10000 行 / 800 万字符双闸） |
| `readImage` / `imagePaste` | A.15：扩展名白名单 + 8MB 上限 + data URL；截图落 `assets/截图-<stamp>.<ext>`（同秒 `-N` 去重，返回 `/` 分隔相对路径） |
| `formatTextReq` | A.20：`src/format.rs`（JSON/JSONC 双路 + minify/escape/unescape、SQL 关键字大写与子句换行、Markdown 围栏/行内码保护、XML 两空格缩进）→ 后台线程 + `reqId` 多路复用回 `formatTextResp`（成功 `text`、失败 `text:""` + `error`，无 `ok` 键，逐字复刻老线形） |
| `pickFolder` | A.20：`appio::open_dir_dialog`（SHBrowseForFolderW）→ `folderPicked{path: string|null}`（取消 null） |
| `diffPick` | A.20：UI 线程 `appio::open_dialog` 取路径 → 后台读盘（编码检测 + 格式识别，> 32MB 拒绝）→ `diffLoaded{path,text,encoding,format}` / `diffCancelled` / `fileIOError{op:"diff"}` |
| `runCommand` | A.20：`appio::run_command_detached`（手写 `CreateProcessW` + `DETACHED_PROCESS`，零新增 feature）→ `runCommandResult{ok}` 或 `{ok:false,error}`；空命令静默（老 parse 层拒绝） |
| `memInfo` | A.20：`mem::sample_self()`（PSAPI `GetProcessMemoryInfo`）→ `memInfoResult{hostWS,hostPriv,webWS:0,webPriv:0,webProcCount:0}`（新架构零 WebView2 子进程，web* 恒 0） |
| `memRelease` | A.20：`mem::release_working_sets()`（`EmptyWorkingSet(GetCurrentProcess())`）→ `memReleaseResult{ok,releasedProc,failedProc}` |
| `cacheInfo` | A.20：读 `cache.udfPath` + `active_udf()` + `is_portable()`；目录体积后台统计（`dir_size_capped` 5 万文件上限，超限 `-1`）→ `cacheInfoResult{udfPath,sizeBytes,portable,restartNeeded}` |
| `cacheSetUdf` | A.20：拒便携模式 + 绝对路径校验 + `probe_writable` 探测 → 写 `cache.udfPath` → `cacheSetDone{restartNeeded:true}` / `{restartNeeded:false,error}` |
| `cacheBrowse` | A.20：`appio::open_dir_dialog("选择缓存目录")` → `cachePicked{path: string|null}` |
| `cacheClean` | A.20：置 `cache.cleanOnExit=true` 落盘 → `cacheCleanScheduled` |
| `portableSet` | A.20：`appstore::set_portable_at`（迁移 `settings.json`/`session.json`/`backup\`/`plugins\` + 维护 `Data\portable.marker`）→ `portableSetDone{restartNeeded:true}` / `{restartNeeded:false,error}` |
| `pluginSetEnabled` | A.20：校验 id 合法形（`^[a-z0-9][a-z0-9-]*$` + ≤64）→ `plugins.enabled[id]` 落盘 → `pluginSetEnabledResult{ok:true}`；非法 id 静默 |
| `pluginUninstall` | A.20：`appstore::remove_plugin_dir`（校验 id + 拒 9 个系统内置插件 + `remove_dir_all`）→ `pluginUninstallResult{ok}` / `{ok:false,error}` |
| `meetingModeOn` / `meetingModeOff` | A.21：`appshell.rs` 臂 → `meeting_mode` 置位 → `meetingActionResult{action:"modeOn"/"modeOff",state,seconds}`（无会话 = `idle`/0）。老架构 modeOn 另拉起本地引擎、modeOff 杀引擎；**本构建无 ASR 栈，无引擎可拉**（§1.5 决策 4） |
| `meetingCreateDraft` | A.21：入站白名单同口径（`project`≤128、`title` 非空≤256、`participants` 必须**对象数组**且 `name` 非空——字符串条目整条丢包）+ `meeting::allocate_session_dir` 三级目录独占分配 + `meeting.json` 原子落盘 → `meetingCreateResult{ok,meetingId,dir,phase:"draft"}` |
| `meetingStartDraft` | A.21：`meeting::prepare_start_draft`（仅草稿可启动 / id 不匹配拒）→ 落盘 → `stateChanged{state:"recording",meetingId}` + `actionResult{action:"start"}`。**录音启动必失败**（无采集栈）⇒ 走老架构 `flow_meeting_start_draft` 的失败路径（error 事件 + `ok:false`+error，阶段**不回退**），与老架构录音失败现场逐字同形 |
| `meetingUpdateParticipants` | A.21：id 校验 + 落盘 + 重取会话复核「打开的会议已变化」 → `actionResult{action:"updateParticipants"}` |
| `meetingPause` / `meetingResume` / `meetingStop` / `meetingCancel` | A.21：`meeting::advance` 纯函数状态机（老 `MeetingEv`/`MeetingOut` 逐字移植）+ 落盘 + `stateChanged` 事件 + `actionResult`。**多包回包**（事件在前、动作回包在后）。无采集、无待转写 ⇒ Stop 后立即 Finish=done（等价老架构 `finish_meeting_now`「纯手工记录」分支）；非法转移（如 draft 阶段 pause）→ `ok:false` + `状态机拒绝 pause 于 draft 阶段` |
| `meetingStatus` | A.21：`meetingStatusResult` 十一键全齐（state/seconds/chunksDone/chunksTotal/lastTranscript/transcripts/participants/createdAt/recordings/localEngine/llmConfigured）；无会话 = `idle` 全零**仍回包**。`localEngine{bundled:false,running:false}`、`llmConfigured:false` 为**如实上报**（本构建无 ASR/LLM 栈） |
| `meetingNotes` | A.21：`meeting::save_notes`（`notes.md` 临时文件 + rename 原子写）→ `actionResult{action:"notes"}`；结束后仍受理（仅要求会话目录存在），无会话 → `无进行中的会议` |
| `meetingList` | A.21：`meeting::find_sessions` 三层扫描（拒 reparse/symlink、日期与场次倒序、按 id 最新优先）→ `meetingListResult{sessions[]}`，行含 `id/phase/title/project/startedUnix/endedUnix/chunksDone/chunksTotal/participants/recordings/hasMinutes/dir/draft/createdAt` 十四键（与老 `flow_meeting_list` 同形） |
| `meetingOpen` | A.21：活跃会话拒绝 → 按 id 权威定位 → 转写/笔记/纪要快照一次下发 → `stateChanged` 事件 + `meetingOpenResult{ok,meetingId,dir,phase,seconds,notes,minutes,transcripts,participants,createdAt,recordings}`。`minutes` 无纪要时为 `null`（老宿主同形，前端协议已归一缺省键）；`会话不存在` / `存储根不可用` 如实 `ok:false` |
| `meetingRename` | A.21：`meeting::rename_target`（标题消毒 + 同层冲突追加 `-2`/`-3`）→ 目录改名 + `meeting.json` 随目录迁移 → `actionResult{action:"rename"}`；空标题/同名 = 幂等 `ok:true`（不误建目录） |
| `meetingRecordOn` | A.21：阶段前置 `仅进行中的会议可开录音`、目录前置 `会话目录缺失` 与老架构同文案；采集启动缺席 ⇒ 如实回 `ok:false` + `本构建未包含录音组件（新架构无音频采集栈）`（等价老架构 `start_capture` Err 分支） |
| `meetingRecordOff` | A.21：未在录 ⇒ 幂等 `ok:true`（与老架构 `handle=None` 分支同语义） |
| `meetingUpdateTranscript` | A.22：`meeting::update_transcript`（老函数逐字移植：按 seq 改说话人/正文 + `ok` 置 true 让失败占位转正 + 正文改写后清空 `translation` 待重译）→ 落盘 → 复核会话未变（`打开的会议已变化`）→ `transcript` 事件 + `actionResult{action:"updateTranscript"}`。守卫 `无进行中的会议` / `转写段不存在` 与老架构同文案；单测覆盖「ok 转正 + 旧译文清空 + 未命中 false」 |
| `meetingArchive` | A.22：`find_session_by_id` 权威定位 + `archive_disposition` 语义（`phase != Draft && !is_active` ⇒ `会话不存在或已结束`）+ 目标为当前会话时**先重读盘上最新版本**再落 `cancelled` + `ended_unix` → `stateChanged{state:"cancelled",meetingId}` + `actionResult{action:"archive"}`。入站 `id` 与老架构同口径（**零校验纯字符串比对**，不参与路径拼接）；跨根冲突检测（老 `多存储根存在冲突的 meetingId`）不适用——新架构单存储根（§1.6 差异 1） |
| `meetingReveal` | A.22：`appio::reveal_in_explorer`（手写 `#[link(name="shell32")] ShellExecuteW("explorer.exe","/select,<path>",SW_SHOWNORMAL=1)`，与老 `ffi::reveal_in_explorer` 同形、零新增 feature）+ 纯文件名前置（`非法文件名`）+ `canonicalize` 双重校验（父目录恒等 + `is_file`）→ `actionResult{action:"reveal"}`；`无进行中的会议` / `会话目录不可解析: {e}` / `文件不存在或越出会话目录` 与老架构同文案。**单测只覆盖守卫与失败分支**（成功路径会真起资源管理器窗口，副作用不进单测） |
| `meetingAudioMerge` | A.22：`meeting::merge_full_recording`（老函数逐字移植：`chunk-NNN.wav` 按 seq 排序 → 逐片校验规范 44 字节头 → 拼 PCM 载荷 → 重写头 → `tmp`+`rename` 原子落盘；已存在且载荷总量一致**复用缓存**、补片后总量变化自动重建、256MB 上限拒绝）+ `MEETING_MERGE_BUSY` 并发门控 → `meetingAudioMergeResult{meetingId,ok[,error]}`；`无打开的会议` / `正在合并录音，请稍候` / `录音合并失败: {e}` 与老架构同文案。合并产物名 `recording-full.wav` 不匹配 `parse_chunk_seq` ⇒ 不污染切片账目（实测 `recordings().len()` 仍 4） |
| `meetingSearch` | A.22：`meeting::search_sessions`（**新架构零 SQLite**，以纯 Rust 三级目录扫描 + 逐文件词法匹配等效老 FTS 可见语义：命中来源 `kind` 与老 FTS 文档同名 `meeting`/`notes`/`minutes`/`transcript`，笔记时间窗取同行或最近前置 `[MM:SS]` 标记、转写段直取 `t0/t1`，`project` 精确过滤 + `limit` clamp 1..200 缺省 50）→ `meetingSearchResult{query,mode,items,degraded[,error]}`；`semantic` 恒显式降级 `CapabilityUnavailable: 语义检索未启用（无向量索引）`、`hybrid` 按 lexical 执行并标 `degraded:true`（**与老架构逐字同包，不伪造向量结果**） |
| `meetingSettingsGet` / `meetingSettingsSet` / `meetingProfilesGet` / `meetingProfileSave` / `meetingProfileDelete` | A.23：`settings.json` 的 `editor.meeting` / `editor.meetingProfiles` 子树等效老 `meeting.sqlite3` 两表（详见 §1.7） |
| `meetingStorageMigrate` | A.24：`meeting::migrate_meeting_sources`（多源根去重 → 逐源 `migrate_one_source`）+ `summarize_migration` 汇总 → `meeting::out_storage_migrate_result` 出老线形 `{t,ok,retryable,sources:[{source,copied,verified,deleted,error}]}`；源集合 = `<数据根>\meetings` 队首 + `editor.meetingStorageHistory`（`storage_path_key` 归一后去重、剔与目标同根者）；逐文件内容比对后搬移（相对路径集合 + 长度 + 逐字节）、失败按逆序回滚已提交项、源侧成功后删空目录；有失败源则保留在历史待重试（详见 §1.8） |

### 1.2 未对齐（0 条）

> **A.23 已移出**：`meetingSettingsGet`/`meetingSettingsSet`/`meetingProfilesGet`/
> `meetingProfileSave`/`meetingProfileDelete` 五条已落地（见 §1.7）。
> **A.24 已移出**：`meetingStorageMigrate` 跨根迁移已落地（见 §1.8），桥命令面 **75/75**。

无未对齐命令。

**命令面已接线但功能面未对齐（3 条，计入 `coverage-bridge.py` 的 75 而**不计入** §1.1）**：

| 命令 | 已接线部分（实测） | 仍缺的功能面 |
|---|---|---|
| `meetingSummarize` | 前置半段与老架构**逐字一致**：`MEETING_SUMMARY_BUSY` 并发门控（`纪要正在生成，请等待完成`）→ 无会话/无目录守卫 → `save_notes` 笔记落盘 + 标题/参会人覆盖落盘 → 回 `meetingSummaryResult{meetingId,ok:false,error:"LLM 未配置（设置 → 会议纪要，填写服务地址与模型名）"}`（**该文案逐字取自老 `http.rs::llm_summarize` 未配置分支**）；无会话时回 `actionResult{action:"summarize",ok:false}`（老架构前置失败亦走动作回包） | LLM HTTP 调用 + `complete_minutes` 结构规范化 + `minutes.md` 落盘 + `markdown/path` 成功包。⇒ 与老架构**未配置 LLM 时行为一致**，配置后老架构能出纪要而本构建不能 |
| `meetingTranslateSeg` | 守卫链逐条移植且**默认态与老架构逐字同包**：`translateLang` 缺省 `off` ⇒ `未开启翻译（会议设置 → 纪要生成 → 译文语言）`（老架构默认值即 `off`）；后续 `无打开的会议` / `打开的会议已变化` / `转写段不存在` / `该段转写失败，请先重试转写` / `该段无正文可翻译` 同序同文案；末段回老 `llm_translate` 未配置文案 | **配置入口已具备**（A.23 会议设置弹窗「纪要生成」页签 `translateLang` 三选一，`ui/src/meeting/MeetingSettingsDialog.vue:330-337`；A.25 起设置落库即生效），故用户可把 off 切成 zh/en 越过第一道守卫；**仍缺**：LLM 调用 + 译文落 `transcripts[].translation` + `transcript` 事件对账 |
| `meetingRetrySeg` | 守卫链逐条移植且同序：`无打开的会议`（无会话目录 / 无内存会话）→ `音频切片不存在，无法重转`（切片文件缺失，**先于段状态判定**）→ `打开的会议已变化`（id 不匹配）→ `该段已转写成功`（`ok == true`）；末段回老 `asr_transcribe` 未配置文案 `ASR 未配置（设置 → 会议纪要，填写服务地址与密钥）` | ASR 入队与重转执行。⇒ 本构建无切片产物，实际**恒在第二道守卫**（`音频切片不存在，无法重转`）返回；若用户手工放入切片则走到 ASR 未配置分支——两条都是老架构自身存在的失败路径 |

> 已移出「未对齐」的历史缺口（逐条对应关系，供机械核对「逐一」）：编辑/大文件 6（A.15）·查找替换 3（A.12/A.13/A.14）·插件 2（A.20）·编码 1（A.19）·格式化 1（A.20）·缓存 1（A.20）·**会议草稿族 6（A.21）**·**会议第二批 5 已对齐（A.22：updateTranscript/archive/reveal/audioMerge/search）+ 3 命令面已接线（A.22：summarize/translateSeg/retrySeg）**·**会议配置库 5（A.23：meetingSettingsGet/Set、meetingProfilesGet、meetingProfileSave/ProfileDelete）**；A.8/A.10/A.11/A.12/A.13/A.14/A.15/A.16/A.17/A.18/A.19 见 §1.3，A.20 十三条见 §1.4，A.21 十六条见 §1.5，**A.22 八条见 §1.6**，**A.23 五条见 §1.7**。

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
| **启动文件 / 文件关联完全不可用** | ① `src/main.rs:150-217` 参数循环只有 `--x` 分支，**无 bare 位置参数兜底** —— OS 双击关联文件的形式是 `crabpad.exe <路径>`（不带旗标），该路径被静默丢弃；② `--file <路径>` 虽解析进 `file_arg`，但只在 `:224`/`:245` 交给 `bench_m5_run`/`shot_m5_run`，**app 档从未接收**；③ `appshell.rs:2746 pub fn run_app_full(shot_dir, diag_frame)` 签名里根本没有启动文件参数，`:230` 入口表签名 `fn(Option<String>, bool)` 也只传 shot/diag | 双击关联文件或带路径启动 → 开窗但**不打开该文件**。老架构此能力早已实施（2026-09-17「双击启动文件标签定位修复」）且修过焦点仲裁 |

**判定为真实缺口的证据链**：三轮窗口探针（`--file` 相对路径 / 绝对路径 / 抓宿主 stdout）标题始终
`未命名 — CrabPad`、宿主 stdout 空 → 转读代码路径，上表三条独立命中（解析丢弃 + 传递缺失 + 签名无此参数），
根因闭合。**先前（A.10）记为「未能确认打开」的开放项，本轮定位为确认缺口**。
修法（下一轮）：`main.rs` 位置参数兜底 + 把启动文件传进 app 档 + ready 门控后发 `fileOpen`
（老架构 `STARTUP_OPEN` 同模式）+ 标签焦点仲裁（新架构前端已有 `resolveRestoredActiveIndex` 可复用）。
### 1.2c UI 可达性（「已对齐」≠「用户点得到」——A.15 新增口径）

**为什么单列**：§1 判的是**桥命令面**（老架构有命令、新架构有等效实现 + 实测证据）。
但 A.15 撞到一个必须说清的区别——六条大文件/图片命令**宿主侧全部实现并过了桥级 +
真实事件循环实证**，可是**驱动它们的前端组件在新架构里是桩**，或被「必须存在大文件
标签」的前置条件门控 → **当前 UI 上 0/6 可用**。把这两种状态混为一谈，就会得出
「已对齐 = 能用」的假结论。

**机械事实（工具产出，判定人工写）**：`python tools/coverage-reach.py`
（口径与 `coverage-bridge.py` **同源**：按 `"ready"` 臂缩进动态探测顶层臂、分组臂一次
收全；分母漂移会告警）。输出「命令 / 宿主臂 / 前端发送函数 / 调用文件」（原第五列
「是否桩」2026-10-23 已撤，理由见 §1.2c 更正）：

> **A.26 降级态提示**：融合后 `src/bridge.rs` 已归档到仓库外，工具**无法**在本地取得
> 老架构分母。此时它会明确打印「老架构入站命令: 不可用（bridge.rs 已归档，未校验）」，
> 并跳过老侧漂移比对——**降级态的「宿主臂」一列全为「有」属定义使然，不含信息**，
> 不得当作老侧校验结论引用。要恢复老侧校验：`git show HEAD:src/bridge.rs` 取回该文件
> 后再跑（已验证取回后表头为 75 / 75 且无漂移告警）。
>
> **A.27 追加**：判「降级」的唯一依据是**该文件不存在**。若归档文件**存在**但从中提取
> 不到任何入站命令（不是旧宿主 `bridge.rs`，或 `top_arm_names` 口径失效），工具会打印
> 「✗ 老架构权威面 … 存在，但从中提取不到任何入站命令」并 **`return 1`**——那不是降级态，
> 是可重跑的真实缺陷，**不得引用该次结果**。另：归档根目录同时存在 `src/bridge.rs` 与顶层
> `bridge.rs` 时，候选按「含 `fn parse_inbound`」挑（不按存在性取首个），已用真假同名文件
> 双向实测。

| 命令 | 前端调用点 | 机械事实 | 当前可达性 |
|---|---|---|---|
| `readImage` | `ui/src/components/PreviewPane.vue:198` | 调用点在**真实组件**里（预览需 `v-html` 的 HTML 通道 + `IntersectionObserver`，假 DOM 无 `IntersectionObserver` 桩、宿主未实现 HTML 通道） | ✗ 不可达（无 Markdown 预览管线） |
| `imagePaste` | `ui/src/components/EditorHost.vue:780` | 调用点在**真实组件**里（`EditorHost.vue:229 addEventListener('paste', …)`）；宿主**不合成 `paste` 事件**（appshell.rs 内 `"paste"` 0 处）、假 DOM 无 `FileReader` 桩 | ✗ 不可达（事件与 API 面未覆盖） |
| `readLines` / `writeSlice` | `ui/src/stores/documents.ts`（5 + 1 处） | 调用点全在**大文件标签**逻辑里；而大文件标签由前端 `case 'fileLarge'` 创建。A.18 后宿主已发 `fileLarge`（open_path 超阈值 → sniff + 首窗 + 出站 fileLarge）。 | 部分（宿主触发已就位；前端大文件逻辑仍 gated 于 large 标签 + EditorHost 未接的窗调度） |
| `searchFile` / `searchFileExtract` | `ui/src/components/FindPanel.vue` | 组件是**真实组件**，但这两条只在活动标签为**大文件标签**时发送。A.18 后可触发条件（宿主发 fileLarge）。 | 部分（同上） |

> **2026-10-23 依据更正（结论不变、判据作废）**：本节原把「根目录 `stubs/<Name>.vue`
> 存在」当作「该组件在新架构是桩 ⇒ 路径不可达」的机械判据。取证结果：打包插件
> `crabpad-stubs` 的 onResolve filter `/\.\/(EditorHost|PreviewPane)\.vue$/` **从不命中**
> 真实 import `./components/EditorHost.vue`（`ui/src/App.vue:12,18`），五个 bundle 内
> `editor-host-stub` 各 0 次、真组件独有的 `editor-host-split`/`editor-host-diff` 各 1 次
> ⇒ 桩从未进过任何 bundle，桩目录与插件已删除。可达性的**结论**由其他事实支撑
> （宿主不合成 `paste`、无 `FileReader`/`IntersectionObserver` 桩、`v-html` 无 HTML 通道、
> 大文件窗调度未接），但「盘上有没有同名桩文件」既非充分也非必要条件，已从
> `tools/coverage-reach.py` 撤列。**教训**：用「某个文件存在」代理「某段代码被执行」，
> 中间缺的是打包器的实际解析结果——代理判据必须对齐产物，不能对齐目录。

**为什么不可达（读到代码的根因，非推断）**：
- 新架构的编辑视口是**宿主原生** `DocTab.surface`（`appshell.rs:866 make_surface` +
  原生绘制），前端 `EditorHost` 在屏幕上只是「留给宿主画编辑表面的洞」→ 粘贴处理的
  调用点在，但它挂在假 DOM 的 `paste` 事件上，而宿主从不合成该事件（2026-10-23 更正
  措辞：原文写「自然没有调用点」，实为「有调用点、无事件源」）。
- 宿主 → 前端的状态在 A.16 之前确实一条都没走通（A.16 修通 fileOpened）。A.18 后
  宿主**会发 fileLarge**（open_path 超阈值 → sniff + 首窗 + `file_opened_message` 回
  `fileLarge`）。**此后 readLines/writeSlice/searchFile/searchFileExtract 的宿主触发
  条件已具备**。
- 仍不可达的剩余原因：
  ① 前端 `EditorHost.vue` / `PreviewPane.vue` 里的大文件标签渲染/事件通路未接
     （真实组件在 bundle 内，靠 `monaco-shim.js` 承接 Monaco 面；大文件换窗所需的
     DOM 侧滚动/窗调度不在 shim 覆盖范围内）。
  ② 大文件标签的创建依赖前端收到 `fileLarge` 后走 `openLargeFromHost` + `appendTab`
    （`documents.ts:263`），而 EditorHost 一侧不提供完整的 large 标签模型/滚动换窗环境。
  ③ 查找面板等调用点有 `if (tab.large)` 守卫，没有 large 标签就发不出命令。
- **实测（A.18 后）**：42MB 多行文件 `--shot-app-full --file <big>` 能让宿主打
  `large_total_lines`、回 `fileLarge`、前端 store 出现该路径、`single_rope` 对窗口
  文本通过（`fails=0`）。但因为桩，UI 层的大文件窗口/换窗/查找仍不可用。
  （`appshell.rs` 的 `sessionSave` 臂直接落前端 payload）→ 重启不恢复任何文件。
- **A.16 时期遗留段落（A.23 更正）**：此处原写「`open_path` 只做 >32MB 报错 / 全量读入
  两档、A.16 补了 `fileOpened` 但 **`fileLarge` 仍未发** → 大文件档仍不可达」。该陈述
  已被 **A.18** 证伪：宿主超阈值即走窗口路径并出站 `fileLarge`
  —— `src/appshell.rs:1088-1098`（注释「A.18 大文件窗口模式：改发 fileLarge」，
  `t.large_total_lines.is_some()` 分支 `return Some(crate::large::outbound_file_large(…)`）、
  `src/large.rs:302-314`（`outbound_file_large{path,sizeBytes,encoding,format,bom}`）、
  回归锁 `appshell::tests::bridge_file_open_large_emits_file_large_and_marks_tab`
  （`appshell.rs:5547`；`:5575` 断言 `v["t"] == "fileLarge"`）。故上表「部分可达」为准确
  表述——`fileLarge` 本身**不再是缺口**，剩余缺口是前端桩与 large 标签渲染/换窗通路。

**结论**：A.15 交付的是**命令面 6/6 对齐**（§1.1，证据充分）；**功能面（大文件窗口 +
编辑器粘贴 + 预览图片）仍是未对齐**，且不是「缺命令」而是「缺宿主原生实现 + 前端桩
未落地」。这是本轮**最重要的边界收敛**：下一轮若只按 §1.2 的名单补命令，会继续
产出「实现了但没人调用」的代码。

### 1.2d A.16：文件打开 → 前端 store 链路（已修，含一条结构性缺口）

**修了什么**：`open_path` 成功后在四条打开链路（ready 启动文件 / `fileOpen` 带 path /
`fileOpen` 对话框 / 原生 `dispatch("file.open")`）**显式发 `fileOpened`**
（老 `outbound_file_opened` 六键：`t/path/text/encoding/format/bom`）。文本取宿主
`EditorSurface` 权威副本；`format` 逐字复刻老 `lang.rs::Format::name` 五值
（Markdown/JSON/Log/SQL/其余「纯文本」——前端 `documents.ts:200-206` 只在收到
「纯文本」时才用插件语言名升级状态栏显示，故 .rs/.xml **必须**报「纯文本」）。

**证据（同一命令、同一档、改前改后对照）**：
- 改前：`前端 store count=0 paths=[]`（宿主 tabs=2、行数 5）→ 标签栏空。
- 改后：`前端 paths=["…\sample.md"]`（帧 10 的 `probeStore("newTab")` 另建一个
  `path=null` 的标签，两者可按路径区分）；dev 与**打包版** `crabpad.exe` 均
  `fails=0` + 11 帧 + `PASS(App 骨架十一帧)`。

**新增回归锁（补覆盖漏洞）**：十一帧此前**从不校验「打开文件后前端 store 是否有标签」**
（帧 10 的标签是探针手工造的），本 bug 正是从那里溜过。现新增断言
`shot-app: startup_tab`（启动文件档启用，按**路径**对账前端 store 与宿主标签；
另加 `probeStore("paths")` 探针分支）。**反证已做**：临时撤掉 ready 臂的投递后
该断言 `FAIL`、`fails=1`、整体 `FAIL` —— 证明它咬得住，不是恒真断言。

**新发现的结构性缺口（本轮未修，下一轮第一优先）：**文本有两份权威**
- 前端 model 走 `monaco-shim.js` → `__kb` → `KernelBridge`（`src/edit/bridge.rs:25`），
  而 `install_kernel_bridge` **每个 VlineApp 新建一个**（`src/vline/host.rs:375`）；
- 宿主编辑视口是 `EditorSurface` 自己的 `EditorKernelDoc`（`src/surface.rs`）；
- **两者没有任何连接点**（全仓 grep 无共享注册表）→ 宿主侧输入只改前者，
  前端 `setValue/executeEdits` 只改后者，互相看不见。
- 因此 `fileSave`/`fileSaveAs` 曾按老架构用**前端回传文本**落盘：一旦前端 store 有标签
  （A.16 之后必然），用户敲的字会被内核里的**陈旧副本覆盖 → 静默丢数据**。
  A.16 已把落盘口径改为「有同路径宿主标签时以宿主文本为准」，并加防回归单测
  `bridge_file_save_prefers_host_surface_over_stale_frontend_text`。
- **今天无残留丢数据路径**（已核）：宿主独占键盘（`appshell.rs on_key`，无按键转发给
  JS），菜单项表由 Rust 权威且只有 14 项（文件/编辑/帮助），前端 acts 仅
  `menu.open/close`、`tab.switch/close` → 前端文本写入者（行操作 `lineOps.ts`、
  插件 `host.ts:148/159`、格式化回写、`applyReopened`、MergePane）**当前全部不可达**。
- **但只要放开任一条**（补 `formatTextReq`/`fileReinterpret`/键位转发/大文件档），
  双权威立刻变成丢数据路径 → 正解是**单一 rope**（让 `EditorSurface` 与前端 model
  绑定同一 kernel 句柄）或等价的双向同步协议，属结构性改造。

**顺带确认的好消息**：`ui/src/App.vue:354-366 ioOpLabel` 的 op 表含
`open/saveAs/reinterpret/readLines/search/slice/diff` —— 恰好覆盖 A.15 选用的
`readLines`/`search`/`slice`（错误提示文案能正确显示「读取/搜索/写回失败」）；
`extract` 不在表内 → 回落「保存失败」，**老架构同样如此**（老 `main.rs:1227` 也用
`"extract"`），属忠实而非缺陷。

### 1.3 近期已修（A.8 / A.10 / A.12 / A.13 / A.14 / A.15 / A.16 / A.17 / A.19，从「未对齐」移出）

**A.19 按指定编码重读（fileReinterpret，乱码修复入口）**：
- 宿主 `appio::decode_as` / `read_file_as`：按目标编码名（`UTF-8`/`GBK`/`UTF-16LE`/`UTF-16BE`，与前端 `encRules.ENCODINGS` 镜像）解码，不做自动检测；剥 BOM + lossy（与 `detect_and_decode` 同源）；超 32MB 拒绝（大文件纵深防御，老架构 `large_file_threshold_mb` 同口径）。
- `surface::replace_all`：**原地改写同一份 shared rope**（A.17 前端 model 绑定的句柄不变），重建窗口/令牌/undo 缓存、落 `is_large=false`、光标归位。
- `bridge_command` 增 `fileReinterpret` 臂：宿主标签编码/BOM/文本同步落地（dirty=true，保存以新编码落盘），回 `fileReopened{path,text,encoding,format,bom}` 六键（老架构同线形，前端 `applyReopened` 挂既有标签全量替换）。
- 大文件标签明示拒绝（`fileIOError op=reinterpret`「大文件只读窗口模式不支持按编码重读」）——前端 `canReinterpret` 已拒，宿主 `reinterpret_path` 再拒一层。
- 证据：单测新增 6 条（`appio::tests` 解码矩阵与超限拒绝、`surface::tests` 同 rope 原地改写 + 大转小、`appshell::tests` 桥级重读往返 + 大标签拒绝）；全量 **283 passed / 0 failed / 1 ignored**（基线 277 → 283）；十一帧 `fails=0`；桥台账 **32/75 = 42.7%**（未实现 43）。
- 边界：宿主臂为同步实现（文件 ≤32MB，与 `fileOpen` 同模式）；老架构走 `spawn_bg` 后台，同步读盘最长 32MB 解码毫秒级，不构成可感知 UI 阻塞。

**A.18 大文件窗口模式（宿主原生 fileLarge + 窗口装载，解锁 4 条已实现命令的先决条件）**：
- 宿主 `open_path` 超 32MB（`appio::MAX_OPEN_BYTES`）时走窗口路径：
  - 64KB 嗅探（`large::sniff_large`）得 encoding/format/bom（与老 `host::sniff_large` 同口径）。
  - 首窗（500 行）载入 `EditorSurface::new_windowed`（`is_large=true`，`large_total_lines` 置真总行数，surface 只持窗口文本）。
  - 出站改发 `fileLarge{path,sizeBytes,encoding,format,bom}`（老 `outbound_file_large` 形状），前端 `openLargeFromHost` 收到后发 `sendReadLines`。
- `readLines` 后台读窗 → `deliver_bg` / `apply_lines_read` 在 UI 线程把窗口装进**对应大文件标签的 surface**（`set_window` 替换 rope 内容 + 更新 win 元数据）。
  - A.17 单一 rope：前端 model 经 `kernelCreateAt(uri)` 绑定宿主 rope，`handleLinesRead` 的 `model.setValue(window)` 即改宿主 rope → 宿主视口与前端 model 同步。
- `fileSave` 在大文件标签上**明示拒绝**（`fileIOError`，提示走 `writeSlice`）。这是对老架构**潜在截断 bug** 的有意偏离（老 `saveActive` 对 large 无守卫，会把一窗文本当全文写盘）。
- 证据：
  - 单测新增：`large.rs`（sniff_large 编码/格式/BOM/只读头、outbound 形状）、`surface.rs`（`new_windowed` + `set_window` + total/window_start）、`appshell.rs`（bridge 大文件 open 回 fileLarge + 打标、save 拒绝、纯函数 `apply_lines_read` 只作用于 large 标签）。
  - E2E（真实 42MB 多行文件，`--shot-app-full --file <big>`）：
    - `shot-app: startup_tab 前端 paths=[...big40m.txt] 宿主文件标签=[...]`（前端 store 出现大文件标签）。
    - `single_rope 宿主写入前端可见=true 已还原=true`（宿主 ~1.1M 字符窗口与前端 model 同一 rope，双向证明）。
    - `shot-app: done fails=0`、`PASS(App 骨架十一帧)`。
  - 回归基线：全量 `cargo test --release --lib` **276 passed / 0 failed / 1 ignored**（+3）；十一帧无文件/有文件均 `fails=0`；6 离线 JS 检查全 PASS；打包版 31.3 MB 复核同绿。
- 现状：命令面 4 条（readLines/writeSlice/searchFile/searchFileExtract）**宿主已对齐**（A.15 实现 + A.18 触发/窗口装载）。UI 可达性仍 0/6（前端组件桩 + “必须是大文件标签”前置条件），见 §1.2c。
- 未做/边界：未保存标签仍是普通模式；`fileLarge` 后的 readLines 幂等重载同窗；大文件 find/replace 仍 gated 在前端（需大文件标签存在）。

**A.17 单一 rope（原计划 R1-F，结构性缺口 §4.9 的修复）**：
`KernelBridge` 与 `EditorSurface` 从「各持一份 rope」改为**共用同一份**——宿主在标签
打开/另存为时把 `surface.doc_handle()` 按路径登记进 chrome 的内核桥，前端
`createModel(text, lang, uri)` 经 shim 改调 `__kb.kernelCreateAt` 命中同 URI 即**绑定**
那份 rope（未命中 = 未保存标签/Node 预检，仍新建独立 rope）。

- **改动面**：`edit/bridge.rs`（`SharedDoc = Rc<RefCell<RopeTxn>>` + `register/unregister/
  create_for/attach` + `norm_uri` 纯函数）、`surface.rs`（`doc: SharedDoc` +
  `doc_handle()` + `new_with()`；29 处调用点转 `borrow()/borrow_mut()`）、
  `vline/host.rs`（`install_kernel_bridge` 返回句柄、新增 `kernelCreateAt`、
  `VlineHost::kernel()`）、`vline/mod.rs`（`VlineApp::kernel()`）、`monaco-shim.js`
  （`createModel` 先定 URI 再建 rope，带 URI 走 `kernelCreateAt`）、`appshell.rs`
  （`register_tab_rope`/`unregister_tab_rope` 接 open_path / close_tab / saveAs）。
- **实测双向证明**（`CRABPAD_DIAG_ROPE=1`，同一份 rope 的充分条件）：
  ```
  diag-rope: path=…\sample.md 登记数=1
  diag-rope: 前端标签 [{path:…\sample.md, uri:file:///D:/…/sample.md, chars:18}, {path:null, uri:inmemory://unsaved-2}]
  diag-rope: 基线一致=true (宿主 18 字符 / 前端 18 字符)
  diag-rope: 宿主写后 前端可见=true   前端前缀="ZZHOSTWRITE# 标题…"   ← 宿主键盘输入 → 前端 model 立刻可见
  diag-rope: 前端写(ok) 宿主可见=true  宿主前缀="ZZFRONTWRITE# 标题…" ← 前端 setValue → 宿主 Surface 立刻可见
  diag-rope: 结论 同一份 rope=true     已还原基线=true
  ```
- **回归锁（`shot-app: single_rope`，含反证）**：断言必须判**行为同一性**，不能只比
  「前端文本 == 宿主文本」——**反证实测抓到**：不登记时前端会自建一份**内容相同**的
  rope，相等断言恒真（`一致=true`、`fails=0`，等于不会失败的断言）。改为「宿主写入
  → 前端该路径 model 必须看见 → 宿主 undo 还原」后，撤掉登记即
  `宿主写入前端可见=false` → `FAIL`/`fails=1`；恢复登记即 `可见=true 已还原=true`/
  `fails=0`。
- **新增单测 6 条**（`edit/bridge.rs`）：URI 规范化五写法归一、命中登记则绑定而非复制
  （前端旧副本被忽略）、未命中回落独立 rope、撤登记后已建句柄仍可用、dispose 不动宿主
  登记、宿主 txn 的 undo 对前端可见。累计 **268 passed / 0 failed / 1 ignored**（连跑 3 次）。
- **未做的部分（如实记录）**：① 前端**未保存标签**仍是独立 rope（无路径可登记）——宿主
  对应的是无路径标签，两者不共享；② 大文件切片标签（`fileLarge`，宿主仍不发）与
  `fileReinterpret` 重载路径未接登记；③ 会话恢复重建标签时只登记「文件标签」，未保存
  标签内容仍以 `sessionSave` 的前端 payload 为准（A.16 起该 payload 因 store 接通而
  变得有效，属改善而非本项范围）。

**A.16 文件打开 → 前端 store 链路（修一条**用户可见的 P0 级缺口**）**：
`open_path` 成功后不再只更新宿主自身 `tabs`/`surface`，而是**显式发 `fileOpened`**
（六键同老 `outbound_file_opened`），四条打开链路全覆盖（ready 启动文件 /
`fileOpen` 带 path / `fileOpen` 对话框 / 原生 `dispatch("file.open")`）。

- **为什么是 P0**：app-full 的 `setProps` 是空实现（`app-full-entry.js:172-175`），
  而宿主此前**一条 `fileOpened` 都不发** → 前端真实 store 恒为空。用户可见后果：
  ① 打开文件后**标签栏空**、状态栏无路径；② `sessionSave` 落的是前端 payload
  （`appshell.rs` sessionSave 臂）→ **会话快照为空、重启不恢复文件**；
  ③ 前端一切依赖 store 的能力（普通文件查找、BOM/编码菜单、未保存内容恢复）全部
  无输入。**实测**（`CRABPAD_DIAG_STORE=1`）：改前 `前端 count=0`，改后
  `前端 paths=["…\sample.md"]`（dev 与打包版一致，均 `fails=0` + 11 帧 PASS）。
- **口径对齐**：`format` 逐字复刻老 `lang.rs::Format::name` **五值**（Markdown/JSON/
  Log/SQL/其余「纯文本」），不用本文件 `lang_display` 的 monarch 英文名——前端
  `documents.ts:200-206` 只在「纯文本」时用插件语言名升级状态栏显示。
- **配套防丢数据**：`fileSave`/`fileSaveAs` 改为「有同路径宿主标签时以宿主
  `EditorSurface` 文本落盘」。前端 model 走独立的 `__kb` rope（见 §1.2d），
  若仍用前端回传文本，用户输入会被陈旧副本覆盖。
- **补覆盖漏洞（这是本 bug 能长期潜伏的原因）**：十一帧此前**从不校验「打开文件后
  前端 store 是否真有标签」**（帧 10 的标签是 `probeStore("newTab")` 手工造的）。
  现新增 `shot-app: startup_tab` 断言（按**路径**对账，新增 `probeStore("paths")`
  探针分支），并**做了反证**：临时撤掉投递 → 断言 `FAIL`/`fails=1`/整体 `FAIL`。
- **测试基建修复**：`bridge_search_file_streams_batches_then_done` 在整套跑时偶发
  拿到空回包、单独跑却全绿——根因是 `BG_OUTBOX` 是**进程级**全局而 cargo 并行跑测试，
  谁先 `drain_bg_outbox()` 谁拿走全部条目（A.15 引入的潜在 flake，本轮新增测试改变
  时序后稳定复现）。`bridge_cmds` 加进程级测试锁串行化（中毒也放行，避免级联毒死），
  连跑 3 次全绿。

**A.15 大文件/图片域六条（`readLines` `writeSlice` `searchFile` `searchFileExtract` `readImage` `imagePaste`）**：
新模块 `src/large.rs`——**逐字段照抄老 `src/host.rs`，不自造口径**（A.12 那次自造上限/自造跳过目录的教训是反面教材），
+ `appshell.rs` 六个臂。

- **后台化对齐老架构 2026-09-15 整改**：五条走 `spawn_bg`；`imagePaste` 老架构**有意留同步**
  （百 KB 级毫秒耗时、无收益），本实现照做——同步在这里**不是**缺口。
- **新增「多包后台通道」（本轮真正的基建）**：老架构的 `post_to_ui` 能被一次工作调用**多次**
  （`searchFile` 的进度与命中批次是多条消息），而 A.14 的 `spawn_bg` 只回收单条 `String`。
  新增 `appshell::post_to_ui`（入 outbox + 唤醒事件循环）与 `bg_enqueue` 空串哨兵
  （工作已逐条投递完毕时不再补一条空包），`spawn_bg` 的返回值语义扩展为「还可带一条终包」。
- **纠偏 A.14 的一处自造语义**：老 `SearchCancel` 臂只有 `SEARCH_SEQ.store(0)`（令在途
  **`searchFile`** 失效），**不**作用于 `searchInFiles`（老 `host::search_in_files` 签名里
  根本没有取消位）。A.14 把 `searchCancel` 接在 searchInFiles 上是错的 → 已改为
  `SEARCH_SEQ`（登记 seq + 每事件先比失效 + 被取代即静默退出**不回包**），
  searchInFiles 传恒 false 位（函数保留，供将来接真正的中断）。
- **顺手修复一处既有缺陷（真 bug，非本轮引入，非 A.12/A.14 那类自造口径）**：
  `bridge_command` 的 `fileIOError` 包原先写成 `{t, op, path, message}`，而权威前端
  `ui/src/bridge/protocol/editor.ts:255/461-463` 要求 `{t, op, error}` 且
  `typeof o.error === 'string'`——**校验不过则整包被丢弃** → 文件打开/保存失败在 UI 上
  **完全静默**（4 处：`fileOpen`×2、`fileSave`、`fileSaveAs`；A.11 的启动文件路径本来就写对了
  `error`）。这是「看似有回包、实际被前端吞掉」的第三例（前两例：`minutes:null` 整包被弃、
  `searchProgress` 漏透传字节字段），已全部改回 `error`。
- **错误路径 op 逐字对齐老实现**：`searchFile` → `"search"`、`searchFileExtract` → `"extract"`、
  `writeSlice` → `"slice"`（取老 `main.rs:1205/1227` 原文，**不是**命令名）。
- **如实记录的差异**：① 截图文件名时间戳用固定 UTC+8 计算（老取系统本地时间）——非 UTC+8
  机器上时间戳会偏；② 老 `searchFile` 的 `Err` 分支只发 `fileIOError("search")`、**不补终包**，
  本实现照此（前端 spinner 由新查询/取消收尾，而非靠错误包）。

**证据**：
- 单测 **240 → 259 passed / 0 failed / 1 ignored**：`large.rs` 14 条（base64 已知向量 / 行窗口+总行数+EOF 收窄 / CRLF+BOM+GBK 解码 / 切片写回+行数不符拒绝不动文件 / CRLF+BOM+GBK+末行无换行四边界 / 首命中急送与 `rest` / 取消即停 / 进度行闸单调 / 命中行提取 / 图片守卫与 data URL / 截图命名与同秒去重 / 六种回包形状 / `conditions` 白名单 / 编码名与 UTF-16 拒绝）
  + `appshell.rs` 桥级 5 条（readLines 窗口 / writeSlice 往返+错误包 / searchFile 多包+终包拼接 / searchCancel 静默+extract / readImage+imagePaste）。
  **两处失败是「我的测试期望错」而非实现错**：切片尾段存在时本就该补行尾（否则尾段粘在切片末行）、
  `search_file` 的首条急送使 `SearchOutcome::Done.rest` 非空（前端 batches+rest 拼接才是全量）——
  判定依据都回到老实现逐行读，**没有**「把期望改成实现输出」了事。
- **真实事件循环多包投递自检**（新增 `CRABPAD_DIAG_BG_SEARCHFILE=<文件>`；夹具 20000 行、每
  100 行一条命中 = 200 命中）：
  `自检派发 searchFile → 桥入口返回 Deferred（已交后台）→ 线程[search-file] 产出 1261 字节
  → 入 outbox + 唤醒 → user_event 唤醒 → 投递 4 条回包给 JS`（其后唤醒均投递 0 条）。
  **4 = 1 急送批次 + 2 进度（8192/16384 行闸）+ 1 终包**，与算术精确吻合——A.14 自检只覆盖
  单包（searchInFiles 只回一条），「一次后台工作产出多条消息、逐条投递」的不变式本轮才被真正实证。
- 十一帧 `--shot-app-full`：`fails=0 / PASS(App 骨架十一帧)`（含 diag 变量在场时，默认不设变量则行为零变化）。
- 桥台账 `tools/coverage-bridge.py`：25/75 → **31/75 = 41.3%**，未实现 50 → **44**。
- 打包版同项复核见 §5（`crabpad.exe` PE Subsystem=2 + 十一帧 `fails=0`）。

**A.12 `searchInFiles`（跨文件查找，P4）**：新模块 `src/workspace_find.rs` + `bridge_command`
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

证据：`tools/probe-window.ps1 -What styles`（2026-10-22 起，原 `tools/probe-window-style.ps1`
已并入）—— 无边框时**窗口 rect == 客户区**（边框差 **0px**）；反事实（临时注释该行重建）客户区 0x0、边框差 **25px**。WM_CLOSE 退出码 0。
**遗留**：端到端点击（真点 – / □ / ✕ / 拖标题栏）需人工或物理输入注入，'本轮只到「编译通过 + 与既有 `request_exit()` 同路径」。

**A.10 `pluginList`（消除启动 2s 停顿）**：`ui/src/plugins/host.ts:77-95` 在**有宿主**时发 `pluginList`
并 `setTimeout(2000)` 等回包（无宿主才走立即空列表短路），该 Promise 被 `App.vue` 的 ready 门控 await →
新架构此前从无此臂，**每次启动白等满 2s** 才冲刷排队中的 sessionRestore/启动文件。
现补回包 `{t:"pluginListResult",plugins:[],pluginsDir:null}`（与 host.ts 自身退化路径同形；不谎报
一个放了插件也无效的目录）。证据：`CRABPAD_DIAG_BRIDGE=1` 下 `--shot-app-full` 留痕
`diag-bridge: pluginList -> pluginListResult(空清单, 即时应答)` —— 真实 App.vue 初始化序列里该臂
被走到并当场回包即判据（JS 等的就是这条消息；没它必走满 2000ms）。
**边界如实**：A.10 当时只对齐「有问必答」的契约；插件**发现/装载/main.js 执行**已于
A.36（2026-10-23）落地——`pluginList` 现回真实清单（16 个系统插件），见 §A.36。

### 1.4 A.20：格式化 / 运行命令 / 内存监控 / 缓存与便携 / 插件管理 / 目录选择 / 对比选文件（13 条，全部移出「未对齐」）

**动机**：本轮把「非会议域」的剩余 13 条一次性补齐，使**除会议域外的入站命令面 100% 对齐**
（桥命令 45/75 = 60.0%，未实现的 30 条**全部**是会议域命令）。这是「以老版真实功能面为准
逐一给结论」中最可机械验证的一步。

| 命令 | 宿主实现落点 | 出站线形（逐字对齐老架构） |
|---|---|---|
| `formatTextReq` | `src/format.rs`（新模块，约 1000 行纯函数 + 3 组单测）→ `appshell.rs` 臂后台线程 | `formatTextResp{reqId,text}` / `{reqId,text:"",error}` |
| `pickFolder` | `appio::open_dir_dialog` | `folderPicked{path:string\|null}` |
| `diffPick` | `appio::open_dialog`（UI 线程）→ 后台读盘 | `diffLoaded{path,text,encoding,format}` / `{"t":"diffCancelled"}` / `fileIOError{op:"diff"}` |
| `runCommand` | `appio::run_command_detached`（手写 `CreateProcessW` + `DETACHED_PROCESS`） | `runCommandResult{ok}` / `{ok:false,error}` |
| `memInfo` | `mem::sample_self()`（PSAPI） | `memInfoResult{hostWS,hostPriv,webWS:0,webPriv:0,webProcCount:0}` |
| `memRelease` | `mem::release_working_sets()`（`EmptyWorkingSet`） | `memReleaseResult{ok,releasedProc,failedProc}` |
| `cacheInfo` | `appstore::{cache_udf_path,active_udf,dir_size_capped}` + `is_portable` | `cacheInfoResult{udfPath,sizeBytes,portable,restartNeeded}` |
| `cacheSetUdf` | `appstore::{probe_writable,set_cache_udf_path}` | `cacheSetDone{restartNeeded:true}` / `{restartNeeded:false,error}` |
| `cacheBrowse` | `appio::open_dir_dialog("选择缓存目录")` | `cachePicked{path:string\|null}` |
| `cacheClean` | `appstore::set_cache_clean_on_exit` | `{"t":"cacheCleanScheduled"}` |
| `portableSet` | `appstore::set_portable_at`（迁移 4 类数据 + `portable.marker`） | `portableSetDone{restartNeeded:true}` / `{restartNeeded:false,error}` |
| `pluginSetEnabled` | `appstore::{is_valid_plugin_id,set_plugin_enabled}` | `pluginSetEnabledResult{ok:true}`（非法 id 静默丢包） |
| `pluginUninstall` | `appstore::{remove_plugin_dir,is_system_plugin_id}` | `pluginUninstallResult{ok}` / `{ok:false,error}` |

**关键对齐决策与证据**：

1. **格式化器零外部依赖移植**：`format.rs` 只依赖 `serde_json`（已在依赖树），把老 `src/lang.rs`
   的 JSONC 保留注释格式化器（`jsonc_tokens`/`jsonc_strict_text`/`JsoncFmt`）、SQL 关键字大写与
   子句换行、Markdown 围栏/行内码保护、XML 事件扫描/属性归一全部逐函数移植。**验证**：单测断言
   「无注释 JSONC 输出与 `serde_json::to_string_pretty` 逐字节一致」+ SQL/XML 已知向量 +
   `dispatch_format` 全 7 组受支持 `(format,action)` 对 + 非法对拒绝。
2. **`CreateProcessW` 手写声明**：gui crate 用 `windows-sys 0.60.2`，其 `CreateProcessW` 签名含
   `SECURITY_ATTRIBUTES`（需 `Win32_Security` feature），而该 feature 未启用 → 直接 `use` 编译失败。
   按老架构 `ffi.rs` 同做法在 `appio.rs` 内 `#[link(name="kernel32")] unsafe extern "system"` 手写声明，
   `SECURITY_ATTRIBUTES` 参数以 `*const core::ffi::c_void` 占位（ABI 等价），**零新增 feature**。
3. **`memInfo` 的 web\* 恒 0 是有意如实**：新架构零 WebView2 子进程（无 `msedgewebview2.exe`），
   故 `webWS/webPriv/webProcCount` 恒 0 而非「未实现」——前端 `AboutDialog` 会显示 0，语义正确。
4. **`portableSet` 的沙箱友好**：`appstore::set_portable` 在 `CRABPAD_DATA_ROOT` 覆盖存在时
   走 `set_portable_at(override, override, enabled)`，使单测/冒烟**绝不触碰真实 %APPDATA% 与 exe 目录**
   （A.16 起确立的「纯函数化 + 注入根」纪律），而真实运行仍走 `exe_dir()` + `%APPDATA%\CrabPad`。
5. **`pluginUninstall` 的系统插件白名单**：老架构 `plugins.rs::scan_system()` 从内嵌 assets 表
   动态枚举，新架构（无 assets 内嵌插件表）改写为**常量白名单** `SYSTEM_PLUGIN_IDS`（9 个
   `crabpad-lang-{code,config,json,markdown,shell,sql,svg,web,xml}` 字典序），语义等价：可禁用不可卸载。

**验证证据（本轮实测）**：
- `cargo build --release` 干净；`cargo test --release --lib` → **291 passed / 0 failed / 1 ignored**。
- `coverage-bridge.py` → **已实现 45 / 75 (60.0%)，未实现 30**（按域：窗口 5/5、文件 4/4、编辑/大文件 6/6、
  查找替换 3/3、设置/会话 4/4、工作区 3/3、插件 **3/3**、格式化 **1/1**，未实现 = 会议 0/24 + 会议草稿族 0/6）。
- `gui-poc --shot-app-full` 十一帧 → **fails=0，exit=0**（`chrome_diag` error/warn 均空）。
- 6 个离线 JS 检查（`check-bridge`/`check-chrome`/`check-app`/`check-kernel`/`check-stores`/`check-ui`）全 PASS。

**新增回归锁（含负向用例）**：
- `bridge_format_text_req_all_formats_and_guards`：5 种 format/action 正例 + XML 语法错误回包 + `reqId<=0` /
  `sql+minify` 两类非法请求**静默丢包**（负向）。
- `bridge_mem_run_diff_cache_portable_plugin_contracts`：13 条命令端到端桥契约 + 非法 id 静默 +
  系统插件拒卸 + 用户插件目录真删（负向 + 正向）。
- `mem::release_working_sets_trims_self` / `appio::run_command_detached_rejects_missing_executable_and_empty` /
  `appstore::cache_portable_and_plugin_store_helpers`（含 `set_portable_at` 往返）。

### 1.5 A.21：会议域会话骨架（16 条，全部移出「未对齐」）

**动机**：会议域是老架构最后、也是最大的一块（`meeting_host.rs` 184KB + `meeting.rs` 123KB + `db.rs` 79KB +
`http.rs` + `meeting_audio.rs` + `meeting_asr_local.rs` ≈ 426KB Rust，含 WASAPI 手写 COM、切片器、ASR 三引擎
（whisper-server 常驻 / sherpa CLI / 云端 HTTP）、LLM 总结与翻译、SQLite FTS）。**新架构零 WebView2、零音频栈、
零 SQLite**，故本轮不追求一次到位，而是按「能不能脱开音频/ASR/LLM/DB」切开：

| 层 | 内容 | 本轮 |
|---|---|---|
| 纯 Rust 会话骨架（无外部依赖） | 状态机 + 三级存储树 + 落盘/恢复 + 历史扫描 + 目录改名 + 出站线形 | **A.21 已落地（`src/meeting.rs`）** |
| 文件面（无外部依赖） | 纪要/转写段改写、归档、reveal 定位、跨根迁移 | 留待下一批（`appstore` 已有 `copy_dir_recursive`/`migrate_data_between` 可复用） |
| 配置面（老走 SQLite） | 会议设置 + 参会人档案 | 留待下一批（以 `appstore` JSON 子树等效，去掉 SQLite 依赖） |
| 音频/ASR/LLM 面 | 采集、切片、转写、翻译、总结、单段重转、切片合并 | **按设计不支持**（新架构无音频/ASR/LLM 栈）；相关命令已按老架构**失败路径**如实回包，不静默丢包 |

**移植清单（老 → 新，逐字对齐）**：`Phase`/`MeetingEv`/`MeetingOut`/`advance`、`Participant`/`parse_participants`
（字符串条目**拒收**，老架构有回归单测钉死）、`TranscriptPara`、`MeetingSession`（`create_draft`/`start_draft`/
`elapsed_secs`/`to_json`/`from_json` 含 `createdAt` 缺省回落 `startedUnix` 与未知 phase → `Idle`）、
`sanitize_component`（非法字符替下划线 + 64 字符截断 + 拒 `.`/`..`）、`session_dir`（**空 id 显式分支**，
老 P0「三级树被吞」回归锁随迁）、`allocate_session_dir`（`create_dir` 独占分配 + `-2`/`-3` 冲突推进）、
`rename_target`、`save_session_atomic`/`load_session`/`save_notes`（tmp+rename 原子写）、`find_session_by_id`/
`find_sessions`（拒 reparse/symlink）、`prepare_start_draft`、`recordings`/`parse_chunk_seq`/`chunk_name`。

**五条关键对齐决策（含与老架构的**有意**差异）**：

1. **`ok` 由 `error` 在场推导，而非调用方传入**——老 `outbound_meeting_action_result` 匹配的是
   `error: Option<&str>`：`meeting_reply_action("start", true, Some(err))`（录音启动失败）真实上线是
   **`ok:false` + error**。A.21 保持逐字一致（否则两端口径分叉）；此语义已写成断言并附注释锁死。
2. **多包回包**：状态机命令回 `[stateChanged 事件, …, actionResult]`（老架构事件走 `post_to_ui` 队列、回包走
   `post_json`，顺序不保证；新架构以 `Replies` 显式定序：事件在前）。**单测须取末包断言动作回包**——测试助手
   曾误取首包（事件无 `ok` 键）而假失败，已写入注释。
3. **Stop → 立即 done**：新架构无采集、无待转写 ⇒ 等价老架构 `finish_meeting_now()`「纯手工记录」分支，
   一次 Stop 推 `stopping` + `done` 两个 `stateChanged`，动作回包 `state:"done"`。
4. **`localEngine{bundled:false,running:false}` / `llmConfigured:false` 为如实上报**，不是占位假值：本构建确实
   无本地引擎可探测、无 LLM 客户端。老架构该键缺省即「未就绪」，前端据此置灰引擎状态行与段级翻译按钮。
5. **存储根权威**：老架构 = SQLite 配置库 `meeting.storageDir` > `settings.json` 旧路径 > `<数据根>\meetings`，
   外加迁移历史多根；新架构无配置库 ⇒ `editor.meeting` 子树（`meetingSettingsSet`）里的存储根 >
   `editor.meetingStorageDir` 镜像键 > `<数据根>\meetings`（`meeting_settings_doc` 统一解析，运行期与回包同源）。
   **A.24 起**多根历史（`editor.meetingStorageHistory`，A.23 已按老架构「无上限」口径保留全部未迁移根）
   成为 `meetingStorageMigrate` 的**源集合**，由该命令把旧根整根并入当前根后清空成功项——
   与老 `migrate_meeting_roots_releasing_db` 的语义差仅在于「无 SQLite 句柄可释放、无 FTS 索引可重建」。

**与老架构的差异（如实登记，不掩盖）**：
- `meetingModeOn` 不拉起本地 ASR 引擎、`meetingModeOff` 无引擎可杀（老架构该两处动作在新架构是 no-op）；
- `meetingStartDraft` 必然走录音失败路径（阶段仍进 `recording`——与老架构失败后不回退阶段一致）；
- 打开会话时不做「未完成切片按 WAV 时长排队重转」（无切片、无 ASR worker）。

**验证证据（本轮实测）**：
- `cargo build --release` 干净；`cargo test --release --lib` → **303 passed / 0 failed / 1 ignored**（基线 291 → 303，+12）。
- `coverage-bridge.py` → **已实现 61 / 75 (81.3%)，未实现 14**（按域：窗口 5/5、文件 4/4、编辑/大文件 6/6、
  查找替换 3/3、设置/会话 4/4、工作区 3/3、插件 3/3、格式化 1/1、**会议 10/24**、**会议草稿族 6/6**）。
- `gui-poc --shot-app-full` 十一帧 → **fails=0，exit=0**（`chrome_diag` error/warn 均空，`overlay_diag` PASS）。
- 6 个离线 JS 检查（`check-bridge`/`check-chrome`/`check-app`/`check-kernel`/`check-stores`/`check-ui`）全 PASS。

**新增回归锁（含负向用例）**：
- `appshell::tests::bridge_meeting_session_lifecycle_end_to_end`：16 条命令端到端——模式开关 → 建草稿（三级树
  磁盘断言 + `meeting.json` 内容）→ status/notes/参会人 → 草稿期 pause 被拒 → 启动（`stateChanged` + `error`
  事件 + 失败包三包断言）→ recordOn/Off → pause/resume/stop（`stopping`→`done` 两事件 + 末包 `state:"done"`）→
  改名（目录真改 + `meeting.json` 随迁 + 幂等）→ 列表十四键 → 打开（快照 + `notes` 内容 + `minutes:null`）。
- `appshell::tests::bridge_meeting_rejects_malformed_inbound_silently`：**负向**——缺 title / 空白 title /
  超长 title / **字符串参会人** / 空与含 `..`·`\` 的 `meetingId` / 缺 `text` / 空 `id` 全部**静默丢包**；
  不存在的 id 回 `会话不存在`；无会话动作回 `idle`/0 + `无进行中的会议`。
- `meeting::tests::*`（10 个）：消毒/截断/回退、三级树空 id 无尾随分隔符、冲突分配、状态机合法+非法转移、
  Cancel 收尾结算暂停段、JSON 往返 + 旧文件回落、notes/扫描/切片枚举往返、`prepare_start_draft` 三态守卫 +
  `rename_target` 冲突推进、出站线形逐键（含 `error` 在场 ⇒ `ok:false` 语义锁）、参会人数组负向矩阵。

---

### 1.6 A.22：会议域第二批（8 条命令面接线 —— 5 条功能对齐 + 3 条如实失败）

**动机**：A.21 把会议域切开了「纯会话骨架」这一层。A.22 继续按**依赖缺口**切第二刀——
把**不依赖音频/ASR/LLM/SQLite** 的命令全部落地，并把**依赖 LLM/ASR** 的三条命令**接线到
老架构自身的失败路径**（老架构在未配置 LLM/ASR 时走的就是这条路径），从而消灭「静默丢包」
（前端按钮点了没反应、草稿永久 pending）。切分依据来自老 `meeting_host.rs` 逐函数通读：

| 命令 | 老架构依赖 | A.22 处置 | 判定 |
|---|---|---|---|
| `meetingUpdateTranscript` | 无（纯文件改写） | 逐字移植 | **已对齐** |
| `meetingArchive` | 无（状态机 + 落盘） | 逐字移植（去 SQLite 索引同步） | **已对齐** |
| `meetingReveal` | 无（ShellExecuteW） | 手写 shell32 声明移植 | **已对齐** |
| `meetingAudioMerge` | 无（纯字节拼接） | 逐字移植 | **已对齐** |
| `meetingSearch` | SQLite FTS | 纯 Rust 词法扫描等效 | **已对齐** |
| `meetingSummarize` | LLM HTTP | 前置半段逐字移植 + 老「LLM 未配置」失败包 | 命令面已接线，**功能面未对齐** |
| `meetingTranslateSeg` | LLM HTTP | 守卫链逐字移植（默认态同包）+ 老「LLM 未配置」失败包 | 命令面已接线，**功能面未对齐** |
| `meetingRetrySeg` | ASR | 守卫链逐字移植 + 老「ASR 未配置」失败包 | 命令面已接线，**功能面未对齐** |

**关键对齐决策（含与老架构的**有意**差异）**：

1. **`meetingSearch` 以纯 Rust 词法扫描替代 SQLite FTS**——新架构零 SQLite（四项决策之一）。
   等效的是**可见语义**而非内部机制：命中来源 `kind` 沿用老 FTS 文档名（`meeting` 元数据 /
   `notes` / `minutes` / `transcript`），`items[]` 九键逐键对齐前端 `MeetingSearchItem` 校验，
   笔记时间窗取同行或最近前置 `[MM:SS]` 标记、转写段直取 `t0/t1`。老架构的「索引库缺失/损坏
   → 自动重建 → 仍失败则 `degraded:true` 交前端本地扫描」三级降级链**不适用**（无索引库），
   故新架构只保留 `semantic`/`hybrid` 两处显式降级——**这两处的 `error` 文案与老架构逐字相同**。
2. **`meetingArchive` 的 `id` 保持老架构口径：零校验纯字符串比对**。老 `parse_inbound` 对
   `meetingArchive.id` 只查键在不在（不 trim、不截断、不拒 `..`），因为它**不参与任何路径拼接**
   （只与 `session.id` 做相等比较）。A.22 逐字保持：非法/不存在的 id 一律回
   `会话不存在或已结束`（老 `archive_disposition` 同文案），**不静默丢包**。
   （对照：`meetingId` 类命令走 `meeting_inbound_id` 白名单——那是真参与定位的键。）
3. **归档前重读盘上最新版本**（老 `load_session(&dir)` 同序）：目标为当前会话时先 `load_session`
   再落 `cancelled`，避免覆盖并发写入；非当前会话（崩溃残留）直接改内存副本落盘。
4. **`meetingReveal` 成功路径不进单测**：它会真起一个资源管理器窗口（有副作用），
   单测只覆盖守卫与失败分支；成功路径的实现与老 `ffi::reveal_in_explorer` 同形
   （`ShellExecuteW("explorer.exe", "/select,<path>", SW_SHOWNORMAL)`），并已写入测试文档注释。
5. **三条 LLM/ASR 命令的失败文案逐字取自老 `http.rs`**：
   `LLM 未配置（设置 → 会议纪要，填写服务地址与模型名）`、`ASR 未配置（设置 → 会议纪要，填写服务地址与密钥）`。
   这不是自造占位——老架构未配置时回的就是这两句。**因此本构建的可见行为 = 老架构未配置态**；
   配置后老架构能出纪要/译文/重转，本构建不能 ⇒ 功能面留在 §1.2。
6. **`meetingSummarize` 的失败包形状按老架构分支区分**：前置失败（无会话）走
   `actionResult{action:"summarize",ok:false}`，LLM 阶段失败走
   `meetingSummaryResult{meetingId,ok:false,error}`（老架构 `flow_meeting_summarize` 同序）。

**与老架构的差异（如实登记，不掩盖）**：
- `meetingAudioMerge` 老架构跑在后台线程（`spawn_bg` + `post_to_ui`），新架构**同步执行**——
  合并是纯字节拼接（本构建无切片产物，最快路径即守卫返回），且新架构的桥臂本身不在 UI 消息
  循环上（`bridge_command` 由 `app` 线程驱动），故无 UI 冻结风险；
- `meetingArchive` 不做 SQLite 索引同步（`sync_meeting_index` 在 A.21 已记录为无对象）；
- `meetingSearch` 无「索引库重建」重试链（见决策 1）。

**验证证据（本轮实测）**：
- `cargo build --release` 干净；`cargo test --release --lib` → **310 passed / 0 failed / 1 ignored**（基线 303 → 310，+7）。
- `coverage-bridge.py` → **已实现 69 / 75 (92.0%)，未实现 6**（按域：窗口 5/5、文件 4/4、编辑/大文件 6/6、
  查找替换 3/3、设置/会话 4/4、工作区 3/3、插件 3/3、格式化 1/1、**会议 18/24**、**会议草稿族 6/6**）。
- `check-ledger-complete.py` → **75 / 75**（每条命令在台账中逐一出现）。
- `gui-poc --shot-app-full` 十一帧 → **fails=0，exit=0**（开发版与打包版各一轮）。
- 6 个离线 JS 检查全 PASS。

**新增回归锁（含负向用例）**：
- `meeting::tests::update_transcript_marks_ok_and_clears_stale_translation`：命中即改写 + `ok` 转正 +
  旧译文清空 + 未命中 `false`。
- `meeting::tests::wav_build_parse_round_trip_and_malformed_rejected`：`build_wav`/`wav_duration_ms` 往返
  （100ms）+ 三种畸形头（过短 / 无 `data` 块 / 声明长度超载荷）+ 零载荷不判时。
- `meeting::tests::merge_full_recording_concatenates_caches_and_rejects_bad_dirs`：空目录 Err、
  **乱序落盘按 seq 有序拼接**（逐字节验证 chunk-001 在前）、缓存复用（mtime 不变）、补片后重建、
  畸形切片头 Err、合并产物名不污染切片账目。
- `meeting::tests::search_sessions_matches_all_kinds_with_project_filter_and_limit`：四类命中来源 +
  笔记时间窗取 `[MM:SS]` + 转写段 `t0/t1` + 标题命中 `kind:"meeting"` 且时间窗 null + 项目过滤 +
  `limit` 截断 + 空查询不命中 + `items[]` 九键逐键校验 + semantic 降级形态。
- `meeting::tests::a22_outbound_shapes_match_frontend_contract`：四条新出站线形逐键
  （audioMerge 成功不带 `error`、summary 失败省略 `markdown`/`path`、storageMigrate 三键 +
  `sources[]` 五键且成功源 `error` 为 `null`）。
- `appshell::tests::bridge_meeting_a22_commands_end_to_end`：8 条命令端到端——归档（两包：
  `stateChanged{cancelled}` + 动作回包 + 磁盘 `phase`/`ended_unix` + 重复归档与不存在 id 同文案）→
  打开 → 改段（事件 + 回包 + 磁盘复核）→ reveal 守卫（`非法文件名` / `文件不存在或越出会话目录`）→
  合并（无切片失败包带 `meetingId` → 补两片后 ok + `recording-full.wav` 200ms）→ 检索
  （lexical 命中 notes/transcript、semantic 降级、hybrid `degraded` + `limit`）→ 重转四条守卫 →
  译段默认态文案 → 总结（笔记/标题/参会人三处落盘复核 + LLM 失败包 + 无会话时动作回包）。
- `appshell::tests::bridge_meeting_a22_rejects_malformed_inbound_silently`：**负向**——缺 `seq`/`speaker`/`text`、
  `seq` 超 u32、`seq` 类型错、缺 `name`、缺 `query`/`mode`、`mode` 白名单外、缺 `meetingId`、
  `participants` 非字符串数组、超长与含 `..` 的 `meetingId` 全部**静默丢包**；无会话/无目录时的
  守卫文案逐条断言。

### 1.7 A.23：会议设置/档案 5 条（配置库面，全部功能对齐）

老架构权威是 `<数据根>\meeting.sqlite3` 的 `meeting_settings`（key/value JSON）与
`participant_profiles`（schema v5）两表；新架构**零 SQLite**，故落在 `settings.json`：

| 命令 | 落地形态 | 等价性要点 |
|---|---|---|
| `meetingSettingsGet` | 回 `meetingSettingsResult{settings}`，形状 = 老出站全量广播同形状（Get 与变更同一包） | `meeting::meeting_settings_doc(&editor)` 统一解析：优先 `editor.meeting` 子树，缺失时回退老 `editor.meetingStorageDir` 镜像 + 老 `editor.meeting` 平铺键（**首启兼容**，与老 `seed_from_settings` 的播种等价） |
| `meetingSettingsSet` | 合并 → 白名单清洗 → 落 `editor.meeting`（+ `meetingStorageDir` 镜像）→ 落盘 → **全量广播** | 清洗项：`asrFormat` 白名单、`local.port` 范围钳位（0→缺省 18930）、`asrModel` 缺省 `whisper-1`、`local.engine`∈{whisper,sherpa}、`local.modelType`∈{sense-voice,fire-red-ctc,qwen3-asr}、`asrLang`∈{auto,zh,en}、`translateLang`∈{off,zh,en}；字符串长度上限；**落盘失败仍生效并明示失败**（沿用老缓存语义） |
| `meetingProfilesGet` | 回 `meetingProfilesResult{profiles}` | `meeting::profiles_json` 规范化：**仅收对象条目**（老表无字符串行）、空名丢弃、按名去重、`org`/`title`/`contact` 缺省空串 |
| `meetingProfileSave` | 同名覆盖（**新档案置顶**，与老 upsert 的 `ORDER BY updated DESC` 可见序一致）→ 事务化落盘 → 广播 | `meeting::upsert_profile`：先按名 retain 再 `insert(0, …)` |
| `meetingProfileDelete` | 按名删除 → 事务化落盘 → 广播；未命中回 `档案不存在` | 事务语义：副本 `AppStore` 先 `persist_checked()` 成功才发布到宿主内存，**失败不改已知档案**（老 SQLite upsert/delete 失败不广播的同构）；数据根不可用时回 `参会人档案库不可用` |

- **关于「不填充假数据」**：`meeting.sqlite3` 的历史索引（`history.sqlite3` FTS）在 A.22 已被纯 Rust
  词法扫描取代并如实标注降级；本次不新增任何伪造的 SQLite 等价物——配置就是 `settings.json`
  的 JSON 子树，字段名/语义/缺省值逐项对齐老表列。
- 回归锁（A.23 新增 5 条 + 3 条评审派生）：
  - `appshell::tests::bridge_meeting_config_round_trip_and_persistence`：Get 缺省包 → Set 清洗
    （非法 `asrFormat`/越界端口/超长字符串回落）→ Get 复读 → 广播包形状 → 重启后仍在。
  - `appshell::tests::bridge_meeting_config_validates_wire_inputs`：`settings` 非对象/缺 `settings`
    静默丢包；`local.port` 负数与字符串、`modelType` 白名单外均被钳回/忽略。
  - `appshell::tests::bridge_meeting_config_without_storage_reports_honest_results`：数据根不可写时
    Set 仍生效但回 `ok:false` + `落盘失败` 类文案（不谎报成功）。
  - `appshell::tests::bridge_meeting_profiles_failed_write_preserves_state`：落盘失败时内存档案不变、
    不广播。
  - `appshell::tests::bridge_meeting_config_survives_stale_editor_snapshot`（I1）：**陈旧全量
    `settingsPut` 快照不得回滚** `meeting` 子树与 `meetingStorageDir` 镜像。
  - `appshell::tests::bridge_meeting_storage_ui_two_packet_sequence_preserves_authority`（I1）：
    模拟真实设置弹窗两包（全量快照 + `meetingSettingsSet`），断言全量镜像不抢先、历史只记一次。
  - `appshell::tests::bridge_meeting_storage_history_retains_all_unmigrated_roots`（I2）：19 个自定义
    根全量保留在 `meetingStorageHistory`、重启后仍在（原 16 上限会静默丢最旧 3 个）。
  - `appshell::tests::bridge_meeting_storage_settings_share_authority_and_history`：存储根走
    `meetingSettingsSet` 时历史记录一条，且与 `meeting_root()` 运行期取值一致。
- **已知风险 M1（未修）**：三条写命令在重绘线程做同步落盘 IO，慢盘/网络盘下可能卡一帧；
  见 §5 A.23 条目与 §4。

---

### 1.8 A.24：会议存储根迁移 1 条（跨根迁移面，功能对齐）

**用户裁定语义**（2026-10-19，原始答复）：设置新的会议存储路径后，**把旧路径下的全部会议文件
迁移到新路径**。故本节是「整根搬迁」，不是「多根并存」。

| 面 | 实现 | 证据要点 |
|---|---|---|
| 源集合 | `AppShell::meeting_migrate_sources`：`<数据根>\meetings` 恒在队首 + `editor.meetingStorageHistory` 登记过的历史根；`storage_path_key` 归一后去重，与目标根同键者剔除 | 老 `flow_meeting_storage_migrate` 同口径（第 1 源就是 dataRoot/meetings）；去重锁 `a24_migrate_multiple_sources_dedupes_and_tolerates_empty` |
| 逐源迁移 | `meeting::migrate_meeting_sources(&sources, target)` → 逐源 `migrate_one_source` | `migrate_one_source` + `MigrationSourceOutcome` |
| 搬迁正确性 | 相对路径集合 + 长度 + **逐字节内容**比对（`same_tree`）后才删源；`collect_rel_files` 拒符号链接/reparse 与非常规文件，`safe_rel_path` 拒 `..`/绝对路径 | 只比长度会让「同长不同内容」被误判已迁移而删源；锁 `a24_migrate_rejects_symlinks_inside_session` |
| 冲突处理 | 目标已有同 meetingId 且内容一致 → `sessions_skipped`（视为已迁移，源侧清理）；内容不一致 → 记 error 且**源侧原样保留**；不同 meetingId 的目录不覆盖 | 锁 `a24_migrate_skips_identical_duplicate_instead_of_colliding` / `a24_migrate_refuses_conflicting_same_id` |
| 失败原子性 | `MigrateTxn` 记录已提交项，后段失败按**逆序回滚**；回滚后源不删。**跨卷复制分支**：目标目录在动第一个文件前整体记账，复制中途失败即 `remove_dir_all` 清残片（否则下一轮校验会把它判成「meetingId 内容冲突」而永久卡死） | 锁 `a24_migrate_rolls_back_committed_sessions_on_late_failure` / `a24_migrate_cleans_partial_copy_and_retry_succeeds`（注入中途失败 → 目标无残留 + 重试成功） / `a24_migrate_cross_volume_copy_path_moves_content`（跨卷正常路径逐字节到达） |
| 边界 | 源不存在不算错误；同根/嵌套根拒绝（`roots_overlap`）；非会议文件与目录**不搬不删** | 锁 `a24_migrate_missing_source_is_not_an_error` / `a24_migrate_refuses_overlapping_roots` / `a24_migrate_leaves_non_session_entries_alone` |
| 回包线形 | `out_storage_migrate_result(ok, retryable, sources)` → `{t,ok,retryable,sources:[{source,copied,verified,deleted,error}]}`（**老线形逐键**，`error` 失败时为合并文案、成功为 `null`） | 与老 `outbound_meeting_storage_migrate_result` 同形 |
| 历史重写 | 迁移后 `editor.meetingStorageHistory` 只保留**失败源**，落盘；`retryable = 有失败源` | 老架构「仅对失败源 `record_meeting_storage_paths` 重新记录」的同构 |
| 活跃会议守卫 | 会话进行中（`phase.is_active()`）直接回 `ok:false, retryable:true`，不搬 | 锁 `bridge_meeting_storage_migrate_refuses_while_meeting_active` |
| 零 SQLite | 老架构迁移后要重建 FTS 索引；新架构检索是纯 Rust 目录扫描 ⇒ **无索引可重建**，不存在该步骤 | §1.6 差异 1 的延续 |

回归锁：`meeting::tests::a24_*` **14 例**（搬移/跳过/冲突/重叠/缺源/非法会话/多源/根归一/回滚/
符号链接/非会议项/回包线形类型/跨卷残片清理+重试/跨卷正常路径）
+ `appshell::tests::bridge_meeting_storage_migrate_*` **2 例**桥级（进行中会议被拒 /
投递点只留失败源）+ `apply_storage_migrate_ignores_other_messages` 1 例；
「命令能搬完整根」的端到端已由 §1.9 的 `bridge_meeting_settings_set_auto_migrates_default_root_into_new_path` 覆盖
（只发设置命令即可触发，比旧「显式两步」用例更强）。

**后台化（对齐老架构 M5 约定，A.24 收口已做）**：`meetingStorageMigrate` 早先与其余 `meeting*` 臂
一样在 UI 消息循环上同步执行——几百个会话 + 逐字节双遍 `same_tree` 时可能卡住消息泵。现已改走
`spawn_bg` 后台线程，回包与历史根重写（`editor.meetingStorageHistory` 只留失败源 +
`persist_checked()`）一并挪到 `post_to_ui` 投递点执行，保证「先落盘再回包」的顺序语义且不占消息泵。
**仍为同步的会议臂**：其余 `meeting*` 命令（列表/状态/打开/归档/检索等）在新架构里仍是同步实现，
属会议域整体现状，非 A.24 引入；老架构 M5 的「六命令后台化」约定尚未整体对齐，列为后续候选。

### 1.9 A.25：设置改存储路径 ⇒ 自动迁移（用户语义收口）

**为什么单列**：A.24 只做到「命令能迁」——但用户语义（m01634）是「**设置新路径后**把旧路径全部会议
文件迁到新路径」。A.24 之后前端唯一的迁移发送点是设置弹窗里的**重试按钮**，而该按钮的渲染条件
（`storageMigrationBusy || storageMigrationSources.length > 0`）在首次改路径时**不成立** ⇒ 迁移永不发生。
这是「命令已分派 ≠ 用户可见行为达成」的又一实例（同 §1.1 口径分界）。

| 面 | 实现 | 证据要点 |
|---|---|---|
| 变更判定 | `AppShell::meeting_root_key()`（`storage_path_key` 归一）在写入前后各取一次，键变才回报迁移目标 | 与老 `apply_editor_settings` 的 `changed` 同语义；`None`（无数据根）不触发 |
| 两个写入口都接 | `settings_put`（编辑器全量快照镜像）与 `persist_meeting_settings`（`meetingSettingsSet`）返回 `Option<PathBuf>`，调用方 `queue_auto_migrate` | 老架构只有 `settingsPut` 一个入口；新架构多一条会议独立设置通道，两条都得上 |
| 发起时机 | **不在桥臂内当场 spawn**：先 `queue_auto_migrate`，`pump_bridge` 在**回包投递完毕后**调 `flush_auto_migrate` | 否则后台线程产出的 `meetingStorageMigrateResult` 会先于设置回包入队，前端先收迁移账目再收设置确认 ⇒ 历史对不上。与老架构「先 `post_to_ui_local(reply)` 再 spawn」同序 |
| 复用既有迁移面 | `flush_auto_migrate` 直接调 `meeting_storage_migrate(&target)`（`spawn_bg` + `Deferred`） | 迁移本体/源集合/历史重写/回包线形全部复用 A.24，零重复实现 |
| 活跃会议守卫 | `queue_auto_migrate` 与 `flush_auto_migrate` 各判一次 `phase.is_active()`；被跳过则旧根仍留在 `meetingStorageHistory`，结束会议后可显式重试 | 同一批消息里 `meetingStart` 可能排在 `settingsPut` 之后，故两处都要判 |
| 前端等待态 | `MeetingSettingsDialog.vue finishSave()` 改为「目录一变就进等待态」，不再以 `storageMigrationBusy` 为前提；15s 安全闸防死等 | 旧前提「settingsSet 只落库不触发迁移」已被 A.25 推翻，若不同步改会立刻关窗、用户看不到迁移结果 |

回归锁：`appshell::tests::bridge_meeting_settings_set_auto_migrates_default_root_into_new_path`
（**只发设置命令、不发迁移命令**，断言：① 回包序列里出现 `meetingStorageMigrateResult`；
② `meetingSettingsResult` 排在迁移结果**之前**；③ 两会议搬到新根且 `notes.md` 逐字；
④ 旧根 0 会话；⑤ 历史清空；⑥ 三键 boolean 线形；⑦ 显式再发一次迁移 = 幂等空操作）。
`bridge_meeting_storage_migrate_refuses_while_meeting_active` 同时覆盖「进行中会议不自动发」。

**语义修正（原断言已推翻）**：A.23 的两条用例曾断言「设置变更**不**创建或迁移会议目录」
（`bridge_meeting_storage_settings_share_authority_and_history` 末行 `!custom.exists()`、
`bridge_meeting_storage_history_retains_all_unmigrated_roots` 末行 `!p.exists()`）——那是 A.24
未接自动触发时的事实描述，**与用户最终语义相反**，已按新语义改写。

**A.25 复核收缴（独立只读复核后发现并修复的三处，均带 RED→GREEN 实证）**：

| 缺陷 | 后果 | 修法 |
|---|---|---|
| **无并发门控**（P1） | 自动迁移**不经前端**，前端 `storageMigrationBusy` 挡不住「自动 × 自动」「自动 × 重试按钮」；两线程同扫一批源根会看到对方搬了一半的目录（间歇「会议目录缺少 meeting.json」） | 新增 `MEETING_MIGRATE_BUSY`（与 `MEETING_MERGE_BUSY`/`MEETING_SUMMARY_BUSY` 同形）+ `MigrateBusyGuard` RAII 释放（迁移 work panic 也不会把忙位永久卡死）；忙时回 `ok=false/retryable=true`（与「进行中会议」同形，源根留在历史可重试） |
| **历史改写是整体覆盖**（P1） | `apply_storage_migrate` 原 `editor["meetingStorageHistory"] = json!(failed)`——两次结果乱序到达时，后到的（failed 为空）会把先到的失败源**整片抹掉**，而该源下会议可能根本没迁过去 ⇒ 迁移源静默丢失，与 A.23 I2「不设上限，截断会静默丢掉未迁移的迁移源」初衷冲突 | 改**并集**语义：只有「本次 `error` 为 null **且** `deleted=true`」的源才摘除；未出现在本次结果里的旧源原样保留；已是当前目标的根一律剔除 |
| **被挡下的 pending 静默丢弃**（P2） | `flush_auto_migrate` 先 `take()` 再因活跃会议 `return false`，pending 直接丢弃且无日志/回包——用户侧表现为「改了路径但什么都没发生」，且前端只在收到迁移结果后才渲染重试按钮 ⇒ 无重试入口 | 改成把 target **放回 pending**，等会议结束后的下一次桥活动再发起（旧根同时在历史里）；`CRABPAD_DIAG_BRIDGE` 下打一行 diag |

回归锁（+3 例，共 **349** passed）：
`apply_storage_migrate_keeps_unmentioned_and_failed_sources`（覆盖语义下断言「未提及旧源不得被抹掉」失败——RED 实证 `left: ["C:/历史根甲"]` / `right: ["C:/历史根甲","C:/历史根乙"]`，exit=101）、
`meeting_storage_migrate_refuses_when_busy`（RED 实证去掉忙位判断后 `ok` 变 `true`，exit=101）、
`flush_auto_migrate_keeps_pending_while_meeting_active`。
另修三处**断言目标漂移**：`bridge_meeting_storage_settings_share_authority_and_history`、
`bridge_meeting_storage_ui_two_packet_sequence_preserves_authority`、
`bridge_meeting_storage_history_retains_all_unmigrated_roots` 原用 `replies.last()` 取设置受理回包，
A.25 之后 `bridge_cmds` 尾部会追加迁移回包 ⇒ `.last()` 拿到的是迁移结果（验的其实是迁移 ok）。
统一改走新助手 `assert_action_ok(&replies, "settingsSet")`，按键挑 `meetingActionResult`，
不按位置。

**复核第二轮补强（D 组剩余两处口径，同样带实证）**：
- **顺序契约覆盖不全**：原用例只比较「首个 `meetingSettingsResult`」与迁移结果的位置，
  而真实 UI 一次设置会产两条设置类回包（`meetingSettingsResult` 广播 +
  `meetingActionResult{action:"settingsSet"}` 受理）。已改为**遍历全部回包**，任何一条
  设置类回包排到迁移结果之后即 fail。
- **历史终态未锁**：`bridge_meeting_storage_history_retains_all_unmigrated_roots` 验的是
  「结果应用前」的中间态（`bridge_cmds` 不调 `apply_storage_migrate`），而生产路径
  每条迁移结果投递后都会按并集语义改写历史；这 19 个自定义源根都是空的 ⇒ 每条结果都报
  「干净且已删」⇒ 生产终态是历史被清空。已显式构造结果并断言终态为空，避免把中间态
  当最终态。
- `fn pump_bridge` 增「三条位置硬约束」注释块（① chrome 早退在派发前 ⇒ pending 不会跨轮
  悬挂；② flush 必须在 `push_host(replies)` 之后；③ `deliver_bg` 必须在 flush 之后），
  并指向回归锁用例。

**复核第二轮再收两处（N1 真实缺口 + N3 测试缺口，均带 RED→GREEN）**：

| 编号 | 问题 | 修法 |
|---|---|---|
| **N1**（P2，A.25 修复引入） | 自动路径被**忙位**拒绝时，`meeting_storage_migrate` 只返回一条 `BridgeOutcome::Reply`，而自动路径**没有任何人投递它**（`pump_bridge` 的派发循环已跑完）——若此时也把 pending `take` 掉，这次自动迁移就彻底静默丢失（用户观感「改了路径什么都没发生」）。原注释还写「不能用返回值判断是否真的发起」，与事实不符（用于自动路径时正需要它判断） | `meeting_storage_migrate` 改返回 `(BridgeOutcome, bool)`（第二项 = 是否真的发起）；`flush_auto_migrate` 按 `started` 决定是否把 target 放回 pending + diag 一行；桥命令路径取 `.0`（拒绝包照常投递） |
| **N3**（测试缺口） | `apply_storage_migrate` 单测只覆盖「失败源保留 / 未提及源保留 / 干净源摘除 / 反向乱序」，未覆盖 `deleted` 缺失或非 boolean、以及 `target_key` 为空两类边界 | 补断言：`deleted` 缺失 / 字符串 `"true"` / `null` 三种线形**都不得**被误判为「已搬干净」（偏保守，宁可多留待重试源）；无数据根（`target_key` 空）时干净源仍摘除但不得误伤其它源 |

回归锁（+1 例，累计 **349** passed = 345 + 第一轮 3 + 本轮 1）：`flush_auto_migrate_keeps_pending_when_busy`
（RED 实证：把「放回 pending」去掉后 pending 变 `None`，exit=101）；N3 部分为**扩展既有**用例
`apply_storage_migrate_keeps_unmentioned_and_failed_sources`（加三组 `deleted` 线形 + 无数据根边界），
不新增测试条数。**N2 为观察项**（`spawn_bg` 闭包 panic 时无回包 ⇒ 前端 `storageMigrationBusy`
只能靠超时自愈；非 A.25 引入，未修，登记在案）。

## 2. 组件面：23 个

### 2.1 未对齐（前端齐备、宿主缺失 —— 结构性缺口）

新架构 `src` 模块清单（实测）：**仍缺** `db.rs`、`http.rs`、`meeting_audio.rs`、`meeting_asr_local.rs`、`session.rs`（前端驱动，宿主无独立模块）、`backup.rs`（并入 `appstore.rs`）、`single_instance.rs`、`meminfo.rs`（A.20 以 `mem.rs` 覆盖单进程采样 + 工作集修剪）。**A.20 起已补**：`format.rs`（对齐老 `lang.rs` 的 JSON/JSONC/SQL/Markdown/XML 格式化面）、`appstore.rs` 内的缓存/便携/插件启用与卸载 helper（对齐老 `cache.rs` + `settings.rs` + `plugins.rs` 的非清单部分）。**A.21 起已补**：`meeting.rs`（对齐老 `meeting.rs` + `meeting_host.rs` 的**非音频/非 ASR/非 LLM/非 SQLite** 切面——会话模型、状态机、三级存储树、落盘恢复、历史扫描、改名、出站线形）。**A.22 起 `meeting.rs` 再补**：段级改写（`update_transcript`）、规范 WAV 构造/判时（`build_wav`/`wav_duration_ms`）、切片合并（`merge_full_recording`）、词法检索（`search_sessions`）+ 四条新出站线形；`appio.rs` 补 `reveal_in_explorer`（手写 shell32 `ShellExecuteW`）。**A.23 起 `meeting.rs` 补配置面**：`meeting_settings_doc`/`merge_meeting_settings`（白名单清洗 + 长度上限 + 非法值保持现值）+ 参会人档案 sanitize/read/upsert/remove；`appstore.rs` 的 `save` 改返回 `bool` 并新增 `persist_checked()`（提交失败不再静默）。**A.24 起 `meeting.rs` 补迁移面**：`MigrationReport`/`MigrationSourceOutcome`、`safe_rel_path`/`collect_rel_files`（拒 symlink）、`same_tree`（逐字节对账）、`MigrateTxn`（跨卷复制回退 + 逆序回滚）、`scan_source_sessions`、`migrate_one_source`/`migrate_meeting_sources`/`summarize_migration`。老架构对应模块体量：`meeting_host.rs` 184KB、`meeting.rs` 123KB、`lang.rs` 100KB、`db.rs` 78KB、`host.rs` 69KB、`plugins.rs` 26KB（**注意：老会议域合计约 426KB，A.21–A.24 覆盖的是其中可脱开音频栈与 SQLite 的部分；剩余体量集中在 WASAPI 采集、切片器、ASR 三引擎、LLM 总结/翻译、SQLite FTS 索引**）。

| 组件 | 状态 | 证据 |
|---|---|---|
| `MeetingMode.vue` / `MeetingHome.vue` / `MeetingSettingsDialog.vue` / `TranscriptStream.vue` / `ParticipantAddDialog.vue` / `ParticipantManagerDialog.vue` | **命令面全对齐（A.21 十六条 + A.22 八条 + A.23 五条 + A.24 一条）** | A.21 起「进入工作台 → 建草稿会 → 计时/暂停/继续/结束/取消 → 笔记 → 列表 → 打开 → 改名」全链路有真实回包（§1.5 端到端契约测试）；A.22 起再补「转写段确认整理（改说话人/正文）→ 归档 → explorer 定位 → 完整录音合并回放 → 全文检索」五条（§1.6）；**A.23 起会议设置弹窗（语音识别/纪要生成/会议存储三页签）与参会人管理（分单位分组/新增/编辑/删除）可真实读写并即时生效**（§1.7）；**A.24 起「会议存储」页签改路径会触发整根迁移并回真实 `sources` 账目**（§1.8）；**A.25 起该迁移由宿主在设置落库时自动发起**，用户无需再点重试（§1.9）。**仍缺**：`meetingSummarize`/`meetingTranslateSeg`/`meetingRetrySeg` 已接线但恒走老架构「未配置」失败路径（纪要页签/译按钮/重转按钮**不再无响应**，但拿不到真实结果） |
| `PreviewPane.vue` | **未对齐** | 真实组件已随 app-full 打包（曾计划的 `stubs/` 桩从未生效，2026-10-23 已删）；但其 `v-html` HTML 通道与 `IntersectionObserver` 在假 DOM 上未覆盖，Markdown/SVG/图片预览无宿主管线 |
| `SearchInFilesPanel.vue` / `sif-form` | **命令面已对齐（A.12/A.13）**，UI 可达性待核 | `searchInFiles`/`replaceInFiles` 宿主臂齐备（§1.1）；面板渲染在 App.vue 整壳内 |
| 设置面板插件管理区 | **已对齐（A.10/A.20/A.36）** | `pluginList` 回真实清单（系统 16 + 用户插件，A.36）；`pluginSetEnabled`/`pluginUninstall` 宿主臂齐备（A.20）；`main.js` 经 `__crabpadPluginAsset` + 间接 eval 在 chrome QuickJS 内执行（A.36，实测 5 个动态插件入口被读取执行） |
| 查找面板 `FindPanel.vue` | **部分**：前端链路已验（`probe-find.cjs` PASS），宿主跨文件命令**已齐**（A.12/A.13/A.14） | 同 §1.1 查找替换 3 |

### 2.2 已对齐（本轮及既往验证）

| 面 | 证据 |
|---|---|
| 整壳 chrome（标题栏/菜单栏/标签栏/状态栏/编辑区五带） | 十一帧截图；`check-app.cjs`「store 变更驱动整壳重渲染」PASS |
| 标签栏空态 → 建标签迁移 | 第 11 帧 `probeStore("newTab")` → `bar=true n_tab=1 named=true` assert=PASS |
| 样式引擎 | CSS 规则表 673 规则**已切默认样式源**；`.tabbar-row` = 1680x**68**（34 逻辑 × scale2，与 `styles.css` `min-height:34px` 逐位相符），`CRABPAD_CSS_LAYER=0` 可回退旧行为 |
| DPI 缩放 | `--diag-frame`：titlebar 88 / statusbar 48 / 文本 26px（scale=2 全链路） |
| 编辑内核 | `src/edit/`（`doc.rs` rope、`txn.rs` 事务、`monarch/` 高亮、`window_sched.rs` 大文件换窗、`find.rs` 文内查找、`diff.rs`）——Monaco 已按设计丢弃，文本编辑自研；Rust 侧绘制编辑表面（`EditorSurface`），前端 `EditorHost.vue` 是**真实组件**（经根目录 `monaco-shim.js` 把 model 面转发给 Rust 内核），它 `emit('ready')`（`EditorHost.vue:189,231`）必须成立，否则会话恢复永久排队 |
| 内核桥 `__kb` | 12 个同步函数，QuickJS 装载期注入；`check-kernel.cjs` PASS（含无 `__kb` 退化路径） |
| 桥客户端零改动 | `ui/src/bridge/client.ts` 未改，靠 `window.chrome?.webview.postMessage` shim；`check-bridge.cjs` PASS |

---

## 3. 按设计不支持（不算缺陷）

> **口径校正（2026-10-19 复核）**：下表是**目标架构的四项决策**（历史设计规格已归并至 `docs/native-runtime/design.md`），**不是当前运行期现状**。
> 当前实现处于编译器阶段 A 已完成、B/C 未做：`crates/crabpad-runtime/src/vline/host.rs` 仍用 `rquickjs` 加载
> `app-full-bundle.cjs`（实测该 bundle 内含 `@vue/runtime-core v3.5.42` 代码与 `vnode`/`isVNode`/
> `suspense` 等符号），即**运行期仍在跑 QuickJS + Vue runtime**；已落地的只是阶段 A——
> CSS 规则表编译（`crates/crabpad-runtime/src/vline/cssrules.rs:84` `StyleSheet::parse(include_str!("native-styles.tbl"))`，
> 673 条规则，取代 `sheet.rs` 手写注册表作默认样式源）。因此「WebView2」「Vue 运行期」
> 两行的准确含义是「**不在目标架构里，但当前仍在跑**」，不是「已经从产物里消失了」。

| 项 | 依据 |
|---|---|
| Monaco 编辑器与 `ui/public/vendor/monaco/**` | 用户明确「Monaco 不再计划内，所有文本编辑自研」；新架构 `edit/` 自研内核替代 |
| WebView2 / WebHost COM | 四项决策②「运行期去 JS 引擎，全部编译到 Rust」；新架构 = wgpu + winit 自绘（**WebView2 确已去掉**：当前跑的是 QuickJS，不是 WebView2） |
| Vue 运行期（`vue` runtime-core + RendererOptions 补丁） | 决策①「产物 = 原生 IR + 极薄运行期」；`ui/src/**` 零改动红线保留（前端源码仍按老架构书写，由 gui-poc 侧承载）。**当前仍经 QuickJS 加载 Vue runtime，属迁移未完成而非已完成** |
| ~~插件 `main.js`（UMD，`CrabPadPlugin.activate(ctx)`）在宿主内执行~~ | **已落地（A.36，2026-10-23）**：按用户要求走「(b) 仅插件保留受限 JS 引擎」——复用 chrome 的 QuickJS runtime，宿主只开放 `__crabpadPluginAsset(url)` 只读资源通道（插件目录内 canonicalize 约束，8MB 上限）+ 既有桥命令面；`<script>`/`fetch` 桩补齐后 `main.js` 与预览库 UMD 正常执行 |
| `meetingExportDocx` | 老架构自身即未实施（P7-M4 记录：按「新增依赖先确认」约定留待确认） |

---

## 4. 已知缺陷与开放项（与对齐无关，但要跟踪）

1. ~~**启动 2s 停顿**~~ **已修（A.10）**：见 §1.3。~~插件**发现/装载/执行**仍未移植~~ **已落地（A.36）**：`src/plugins.rs` 对齐老 `plugins.rs` 的清单/发现/语言映射面，`main.js` 在 chrome QuickJS 内执行。
2. **`*` 通用选择器规则被丢弃**：`compile-styles.mjs` 的 `parseCss` 对无 tag/id/class 的 compound 产出空 chain → 老 CSS `*{box-sizing:border-box;margin:0;padding:0}` reset 未进规则表，需先有框架侧 box-sizing 语义。
3. **伪元素规则整条丢弃**：`:before/:after/::x` 规则载入期过滤（17 行），策略待定（当前丢弃是有意的，见 A.4 修复）。
4. **探针自身教训（已写进工具注释）**：覆盖面工具的分母必须独立计数校正（A.7 三次假数 71→36→75）；窗口样式判定必须用 rect vs 客户区（样式位保留 WS_CAPTION，A.8 误判过一次）；`cargo test` 只重建测试骨架，行为验证必须 rebuilt bin（A.6 踩坑）。
5. ~~**`fileIOError` 键名不符前端校验（静默失败）**~~ **已修（A.15）**：新架构发 `{op,path,message}`，
   前端 `editor.ts:461-463` 要求 `{op,error}` 且 `typeof o.error === 'string'`，不符即 `null`
   → **整包被前端丢弃** → 文件打开/保存失败在 UI 上完全无提示（真静默，不是提示文案问题）。
   4 处已改（`fileOpen`×2 / `fileSave` / `fileSaveAs`）。**同类风险面**：桥命令面 75 条的出站形状
   目前靠「跑起来看」，尚无**自动化**「宿主出站形状 × 前端校验器」对账工具——`coverage-bridge.py`
   只数入站命令条数。建议下一轮加形状对账（前端校验器是唯一权威，且它「多一个键容忍、少一个键弃包」）。
6. **自检验证习惯（本轮再次获益）**：先看 `cargo test` **尾部原文**再看结论（A.14 教训）本轮又救一次
   ——`large.rs` 的测试体有 borrow 错误（E0716），`cargo build --release` 却是绿的（测试体不进 bin），
   只筛 `^test result` 会把它误判成「输出被吞」。
7. **「命令实现了」、「有人调用」、「调用点跑得起来」是三件事（建议纳入每轮检查）**：A.15
   六条命令宿主侧全绿、真实事件循环也实证了多包投递，但前端调用点被大文件标签门控、
   或挂在假 DOM 没有的事件/API 上 → UI 上 0/6 可用。已加 `tools/coverage-reach.py`
   （机械列出「命令 → 前端发送函数 → 调用文件」，分母与 `coverage-bridge.py` 同源并带
   漂移告警）。**判定（前置门控/是否真会到达）仍须人工读代码**，工具不代答。
   **A.15 当时补的第五列「是否桩」是错的代理判据**（依据 = 根目录 `stubs/<Name>.vue`
   存在，而该桩从未被打包器命中）——2026-10-23 收缴，见 §1.2c 更正。**教训**：代理判据
   必须对齐**产物的实际解析结果**，不能对齐目录里有没有某个文件；一行不命中的
   `onResolve` filter 就能让「按存在性推断行为」整条链静默失真。
8. **分母必须复用权威工具**：`coverage-reach.py` 首版自写正则取老架构命令面得 **71**（漏了分组臂
   `"a" | "b" =>`），与权威 `coverage-bridge.py` 的 **75** 对不上——这正是台账 §4.4 记过的
   「分母必须独立计数校正」第 N 次复现。已改为照抄 `top_arm_names`（按 `"ready"` 臂缩进动态探测 +
   分组臂一次收全）并加 `EXPECT_OLD/EXPECT_NEW` 漂移告警。
   **A.26 补记（同一失效模式第三次，换了个方向）**：融合后老架构 `src/bridge.rs` 归档到仓库外，
   工具降级时用 `cmds = sorted(impl)` 兜底 ⇒ **老分母变成了新架构的数**，`EXPECT_OLD` 比对两侧
   同源、告警恒不触发 —— 工具在用自己的数自证自己。已改为显式 `degraded` 记账 + 表头打「不可用」
   + 老侧比对门控 + 输出标注，并用 `check-coverage-tools.py` **断言 C** 静态锁住。教训：**「降级
   兜底」也是分母来源，兜底值若与被校验量同源，校验就等于没做**——凡 fallback 必须能把
   「本轮无法校验」这件事说出来。
   **A.26b 补记（第四次，这次失效的是「锁」本身）**：C1–C5c 全是字面/结构匹配，实测在
   `_resolve_old_bridge()` 首行插一句 `return <工作树死路径>` 短路，三处字面标记仍在、
   **断言全绿而入口已死**——静态锁只证明「字面还在」，不证明「真的能跑」。已增 C6 行为探针
   （子进程 + argv/env 双入口 import + 比对 `OLD_BRIDGE` 真实解析结果，RED=2 条/GREEN=0）。
   教训：**静态断言必须配一个最小行为探针；且 RED 要打到真正的控制流入口**（一次把短路加在
   函数末尾 `return cand` 分支上，探针走目录分支故 RED 不成立——「RED 无问题」不能当锁有效的证据）。
   **A.27 补记（第五次，方向再变：锁住了入口却没锁住输出）**：C6 只证明「`OLD_BRIDGE` 变量解析
   到哪个文件」，没约束「表格里打印的那个老分母是从哪读的」。实测在 `old_commands()` 里写
   「解析为空就 `return implemented_commands()`」，表头仍打「老架构入站命令: 75」（实为新架构数）、
   降级文案消失、**C1–C6 全绿且 exit=0**；另有两处：老架构文件**存在但提取不出命令**时与
   「文件不存在」走同一分支（把缺陷说成「已归档」仓库事实、exit=0），以及候选只按
   `os.path.exists` 取首个（同名真假文件时可能取到假的）。修法 = 断言 C 增 **C7–C12 数据来源
   行为探针**：真跑工具核对**打印的数字与退出码**（假归档 2 条臂 ⇒ 必须打印 2；解析失败 ⇒
   必须非零退出并说「存在但提取不到」；候选按内容挑；真缺失仍降级 exit=0）。七个变异体分别被
   2/3/1/2 条断言抓住。教训：**凡「校验工具」的输出里含有被校验量，判断必须落到输出本身，
   不能落到「变量解析正确」**——入口正常不等于输出没被换源。
   **A.28 补记（第六次，换到「对象读不出来」这一面）**：前五次都在问「数字对不对」，
   没人问「拿到数字的过程会不会崩」。归档里 `src/bridge.rs` **是目录**时 `os.path.exists()`
   仍返回 True、`open()` 抛 `PermissionError`：`check-ledger-complete.py` 直接崩栈
   （读者看到解释器栈而不是归因），`coverage-reach.py` 则被 `region()` 的 `except` 吞掉、
   转而说「该文件不是旧宿主 bridge.rs，或提取口径已失效」——**退出码都是非零，所以既有的
   「非零退出」断言一条都抓不住，错的是归因方向**。已让两工具记账读失败原因
   （`READ_ERROR` / `READ_ERRORS[path]`），broken 分支先打「读取失败：<原因>」，并增
   **C14/C15** 双向锁：不可读 ⇒ 必须出现「读取失败」；**读得到但没有命令臂 ⇒ 必须不出现**
   （两种原因折叠会把「你给的是个目录」误导成「解析器坏了」）。
   教训：`exists()` 只回答「这个名字有没有东西」，不回答「它是不是可读的文件句柄」。
9. ~~**「两份文本权威」是当前最深的结构性缺口（A.16 发现）**~~ **已修（A.17 单一 rope）**：
   前端 model 与宿主 `EditorSurface` 现共用同一份 rope（宿主按路径登记 → 前端
   `createModel` 命中同 URI 即绑定），双向实测可见（见 §1.3 A.17）。
   **残留**：未保存标签仍是两份（无路径可登记）、大文件/重读路径未接登记。
10. **截图回归的覆盖漏洞（A.16 的教训，已补）**：十一帧此前从不校验「打开文件 → 前端出现标签」
    这条**最基本**的链路（帧 10 的标签是探针手工造的），所以「宿主开了文件而外壳不知道」
    能长期 `fails=0`。两条常设规则：①**新链路必须有对应断言**，否则「绿」不代表覆盖；
    ②**断言必须做反证**（临时撤掉被测行为，确认它真的变红）——A.16 已对 `startup_tab` 做了反证
    （撤投递 → `FAIL`/`fails=1`）。同理，`cargo test` 的偶发 flake 也是覆盖问题：
    `BG_OUTBOX` 是进程级全局 + cargo 并行 → 已给 `bridge_cmds` 加测试锁串行化。
11. **A.22 观察到一次、未能复现的 Taffy panic（如实登记，判定为**非** A.22 回归）**：
    首轮误以 `gui-poc --shot-app-full`（**漏传目录参数**）调用时进程 `exit=101`，栈为
    `thread 'crabpad-app' panicked at taffy-0.14.0/src/tree/taffy_tree.rs:727:
    called Option::unwrap() on a None value` → `main.rs:252` join 失败。
    **归属证据**：① 该调用落进 `shot_app=None` 的**真实窗口**分支（`main.rs:169` 的
    `args.next()` 把目录参数取走），与 A.22 改动无关——本轮 diff 只碰
    `appshell.rs`/`meeting.rs`/`appio.rs`（新增臂/助手/纯函数/windows 声明），
    `main.rs`、`surface.rs`、`vline/layout`、taffy 调用路径**零改动**；
    ② 同一条命令**连跑 3 次全部正常**（窗口存活，20s 后由测试主动 kill）⇒ **0/3 复现**；
    ③ 正规档 `--shot-app-full <目录>` 十一帧 `fails=0`（开发版 + 打包版各一轮）；
    ④ `--app-full` 真实窗口档同样正常存活 20s 无 panic。
    结论：**判为一次性瞬态**（最可能是首帧窗口尺寸未定 / 上一轮残留状态），不列为缺陷，
    但记此备查——**若在本路径复现，须按真缺陷处理**（Taffy `unwrap` 对 0 尺寸/节点缺失不设防）。
12. **M1：会议配置三条写命令在重绘线程做同步落盘 IO（A.23 独立评审发现，本轮如实登记未修）**：
    `meetingSettingsSet`/`meetingProfileSave`/`meetingProfileDelete` 直接在消息循环线程里
    `persist_checked()` 写 `settings.json`。会议配置属低频人工操作、单文件百字节级，实测无可感知
    停顿（11 帧截图回归与全量单测均无迟滞）；但用户数据根若在慢盘/网络盘，理论上会卡一帧。
    **不修的理由**：改后台化会牵动「设置沿用旧缓存语义（落盘失败仍生效）」「档案事务（失败不发布）」
    两条已锁定的语义边界，需与 `spawn_bg` 回包投递一并设计；本轮优先级低于命令面补齐。
    **整改方向**：比照 `meetingSummarize`——落盘在线程内完成，回包/广播经 `post_to_ui` 投递，
    内存发布与落盘失败的判定仍在同一次线程内完成以保证事务语义不变。
13. **工具假绿的通用教训（A.23 第二次栽在同一类）**：Node 脚本「自然退出 0」**不等于** PASS。
    未决 Promise 不维持事件循环，所以任何「等一个永不到来的 UI 回调」的检查都会静默通过。
    两条常设规则：① 每个检查脚本都必须有**终态行**且被断言；② 用 `process.exitCode = 1` +
    `beforeExit` 做 fail-closed 门禁，并写一个「注入挂起 → 必须 exit=1」的反证用例
    （`tools/tests/check-stores-completion.test.cjs` 即此模式）。

---

## 5. 结论

- **本轮变动（A.28：`exists()` ≠ 读得出来，C14/C15）**：归档里 `src/bridge.rs` 若是**目录**，
  `os.path.exists()` 仍为 True 而 `open()` 抛 `PermissionError`。两工具都错在归因：
  `check-ledger-complete.py` 直接崩栈；`coverage-reach.py` 被 `region()` 的 `except` 吞掉后
  说「该文件不是旧宿主 bridge.rs，或提取口径已失效」。**退出码都是非零，既有「非零退出」
  断言一条都抓不住**。修复：两工具记账读失败原因（`READ_ERROR` / `READ_ERRORS[path]`），
  broken 分支先打「读取失败：<原因>」并在 coverage-reach 侧补一句「先核对路径指向的对象」；
  断言 C 增 **C14**（ledger-complete）与 **C15**（coverage-reach）双向锁——不可读 ⇒ 必须
  出现「读取失败」，**读得到但无命令臂 ⇒ 必须不出现**。RED：删掉
  `READ_ERRORS[path] = …` 赋值行 ⇒ C15 报 1 条问题、断言 C exit=1；还原后 0 条、exit=0。
  断言 C 全量耗时 3.38s。**本次不动 Rust 代码**，基线保持 **349 passed / 0 failed / 1 ignored**，
  命令面 75/75（功能对齐 72/75）。
- **本轮变动（A.27：校验工具的输出口径，C6 的补集）**：A.26 的 C6 只锁「`OLD_BRIDGE` 变量解析
  到哪个文件」，未约束「表头那个老分母是从哪读的」。独立复核提出三项、lead 全部复现成立：
  ① `old_commands()` 空解析回落 `implemented_commands()` ⇒ 表头仍打 75（新架构数）、降级文案
  消失、**C1–C6 全绿 exit=0**；② 老架构文件**存在**但提取不到命令时与「文件不存在」走同一分支，
  把解析失效说成「已归档」仓库事实且 `exit=0`；③ `_resolve_old_bridge()` 候选只按
  `os.path.exists` 取首个，同名真假文件时可能取到假的再误报「找不到」。
  修复：`main()` 拆 `degraded`（缺失）/`broken`（存在但提取不到，打印原因并 `return 1`）两态；
  候选改为「先取含 `fn parse_inbound` 的那份，再退化为按存在性」；`check-coverage-tools.py`
  断言 C 扩容 **C1 拆三态** + **C7–C13 数据来源行为探针**（真跑工具核对打印数字与退出码：
  假归档 2 条臂必须打印 2 / 解析失败必须非零退出 / 候选按内容挑 / 真缺失仍降级 /
  显式路径不可用非零 / 同族 ledger-complete 三态一致）。七个变异体
  分别被 2/3/1/2/1/3/1 条断言抓住，还原后 0 条。**本次不动 Rust 代码**，基线保持
  **349 passed / 0 failed / 1 ignored**，命令面 75/75（功能对齐 72/75）。
- **本轮变动（A.26：验证工具诚实性修复）**：`coverage-reach.py` 在融合后老架构 `src/bridge.rs`
  归档不可得的**降级态**里，把 `cmds` 直接兜底成新架构命令表，于是表头「老架构入站命令: 75」
  实为新架构的数、漂移告警两侧同源恒不触发——工具在用自己的数自证自己。改为显式 `degraded`
  记账 + 表头打「不可用（bridge.rs 已归档，未校验）」+ 老侧比对 `not degraded` 门控 +
  输出末尾标注降级结论不可引用；`check-coverage-tools.py` 增**断言 C** 静态锁这三处
  （RED 3 条 → GREEN 0 条）。非降级路径已用 `git show HEAD:src/bridge.rs`（148321B）回测：
  表头 75 / 75 且无漂移告警。**本次不动 Rust 代码**，单测基线保持 **349 passed / 0 failed /
  1 ignored**，命令面仍 75/75（功能对齐 72/75）。详见 §1.2c 提示块与 §4.8 补记。
- **本轮变动（A.26b：C6 行为探针，给「锁」本身加锁）**：C1–C5c 全是字面匹配，实测在
  `_resolve_old_bridge()` 首行插一句 `return <死路径>` 短路即可让三处字面标记全在、
  断言 C 全绿而外部指向入口彻底失效（RED 复现 2 条）。`check-coverage-tools.py` 增 **C6**：
  造只含 `src/bridge.rs` 的临时归档，分别以 `argv[1]` / `CRABPAD_OLD_BRIDGE` 双入口
  `import` 该模块，读回 `OLD_BRIDGE` 并 `normcase` 比对真实解析结果（RED 短路注入 → 2 条 /
  GREEN → 0 条，耗时 0.32s）。**仍不动 Rust 代码**，基线 349 passed / 0 failed / 1 ignored。
- **本轮变动（A.25：设置改存储路径 ⇒ 自动迁移，用户语义收口）**：A.24 只做到「命令能迁」，
  但用户语义是「**设置新路径后**把旧路径全部会议文件迁到新路径」，而当时前端唯一的迁移发送点
  （设置弹窗重试按钮）在**首次改路径时渲染条件不成立** ⇒ 迁移永不发生。A.25 补齐这根接线：
  两个设置写入口（`settingsPut` 与 `meetingSettingsSet`）都用 `meeting_root_key()` 做改根判定，
  命中则 `queue_auto_migrate`，`pump_bridge` 在**回包投递完毕后** `flush_auto_migrate` 复用
  A.24 的 `meeting_storage_migrate`（后台线程 + `Deferred`）；进行中会议两处各拒一次，旧根留在
  历史待重试。前端 `finishSave()` 相应改为「目录一变就进等待态」+15s 安全闸。
  **A.25 回归锁**：`bridge_meeting_settings_set_auto_migrates_default_root_into_new_path`
  （只发设置命令、不发迁移命令；断言回包序列含迁移结果且**设置回包在前**、两会议搬到新根、
  旧根清空、历史清空、三键 boolean、二次迁移幂等）。
  **A.23 两条反向断言已推翻改写**（原断言「设置变更不创建或迁移会议目录」= A.24 未接自动触发时
  的事实描述，与用户最终语义相反）。
  **A.25 复核收缴（独立只读复核后修复，见 §1.9）**：① 补 `MEETING_MIGRATE_BUSY` 并发门控
  （自动迁移不经前端，前端 busy 挡不住并发同扫源根）；② `apply_storage_migrate` 历史改写
  由「整体覆盖成本次失败源」改**并集**语义（乱序回包时失败源不再被抹掉）；③ 被活跃会议挡下的
  pending 不再静默丢弃（放回 pending，会议结束后再发起）；④ 三处 `replies.last()` 断言目标漂移
  改走 `assert_action_ok`（按键挑 `meetingActionResult`，不按位置）。⇒ 单测 **345 → 349 passed**。
- **本轮变动（A.24 + 工程融合）**：**最后一条桥命令 `meetingStorageMigrate` 落地** —— 用户裁定的
  语义是「设置新存储路径后，把旧路径下的全部会议文件迁到新路径」，故实现为**整根搬迁**
  （多源根去重 → 逐源逐会话搬移 → 内容级校验 → 失败逆序回滚 → 源侧清理 → 历史只留失败源），
  回包沿用老线形 `{t,ok,retryable,sources[]}`。桥命令面 **75/75 = 100%**（已分派口径）；
  **功能对齐 72/75 = 96.0%**（§1.1 72），差额 3 条仍是 LLM/ASR 依赖项
  （`meetingSummarize`/`meetingTranslateSeg`/`meetingRetrySeg`——命令面已接线、如实走
  老架构自身「未配置」失败路径）。
  **同批完成工程融合**：`gui/` 原生方案上提为仓库根工程（`gui/src`→`src`、`gui/tools`→`tools`、
  `gui/assets`→`assets`），旧 WebView2 宿主退出主干（Git 历史 `e19fb49` + 仓库外快照可恢复）；
  根 `Cargo.toml` 现为原生工程（package `gui-poc`，产物 `target\release\gui-poc.exe`）；
  全部路径常量按新布局改写（`CARGO_MANIFEST_DIR` = 仓库根 ⇒ 插件资源 `ui/public/plugins` 一层）。
  **A.24 回归锁**：`meeting::tests::a24_*` **14 例** + `appshell::tests::bridge_meeting_storage_migrate_*`
  **2 例**桥级 + `apply_storage_migrate_ignores_other_messages`（见 §1.8）；
  单测 **327 → 340** passed（0 failed / 1 ignored）；十一帧截图 **fails=0**；
  **A.24 收口补丁（三批，共 +5 例）**：
  ① 迁移回包 `copied` 由数字改为 boolean（对齐前端 `meetingStorageMigrateResult`
  校验器，否则整包被丢弃、UI 永停在「迁移中」）+ 桥层线形类型断言 1 条；
  ② 跨卷复制中途失败在目标侧留半截会议目录（残片被下一轮判成「内容冲突」⇒ 该会议永久迁不过去）
  ——修 `MigrateTxn` 目标目录先整体记账 + 失败 `remove_dir_all` 清残片，+2 例；
  ③ `meetingStorageMigrate` 移出 UI 消息循环（`spawn_bg`），历史根重写挪到 `post_to_ui` 投递点
  ——+2 例（投递点同步历史 / 进行中会议被拒时不改历史）。合计 ⇒ 单测 **345** passed；
  6 个 JS 检查 + 2 个工具自测 + 5 个 Python 工具全部 exit=0；前端单测 **83 passed**（cd ui && node --test "tests/*.test.mjs"）。
  **融合期收缴的路径失效缺陷（非功能缺陷，但会破坏仓库事实）**：`.gitignore` 中
  `gui/assets/fonts/*.ttf` 与 `gui/*.bmp` 融合后路径失效（17.7MB 下载字体变可提交）；
  同时新增块误把 HEAD 已跟踪的运行期必需 bundle（`app-bundle.cjs` / `app-full-bundle.cjs` /
  `chrome-bundle.cjs`）列入忽略——两处均已修正并有 `git check-ignore` 实测对照。
- **本轮变动（A.23）**：**会议设置/档案 5 条命令落地** —— `meetingSettingsGet`/`meetingSettingsSet`/
  `meetingProfilesGet`/`meetingProfileSave`/`meetingProfileDelete`。新架构零 SQLite，故以
  `settings.json` 的 `editor.meeting` 子树（键 `meeting`）与 `editor.meetingProfiles` 数组等效
  老 `meeting.sqlite3` 的 `meeting_settings`/`participant_profiles` 两表；`meetingStorageDir`
  镜像键仍作存储根权威（`meeting_settings_doc` 统一解析，运行期与回包同源）。
  （A.23 当时为 **74/75**、功能对齐 71/75；A.24 补齐最后一条后为 75/75、72/75。）
  **可见变化**：会议设置弹窗（语音识别/纪要生成/会议存储三页签）与参会人管理界面
  在本架构下可真实读写配置——改 ASR 引擎/端口、LLM 地址模型、存储根都会立即生效并落盘。
  **A.23 内三条独立评审发现与处置**：
  - **I1（已修）陈旧全量快照回滚权威存储根**：真实前端 `persistEditor()` 发的是多键全量快照，
    其陈旧/空串 `meetingStorageDir` 会把 `meetingSettingsSet` 刚设的根回滚。
    修法 = `settings_put` 在「独立 `meeting` 子树已存在 且 载荷键数 > 1」时跳过该镜像键；
    **单键显式补丁仍生效**（保留老 `settingsPut` 窄口语义与向后兼容）。
    回归锁 `bridge_meeting_config_survives_stale_editor_snapshot` +
    `bridge_meeting_storage_ui_two_packet_sequence_preserves_authority`（模拟真实两包序列：
    先全量快照、再 `meetingSettingsSet` 补丁，断言快照不抢先、历史只记一次）。
  - **I2（已修）历史截断丢迁移源**：`record_meeting_root_change` 原写「上限 16」并 `split_off`
    静默丢弃最旧项——老 `src/settings.rs::record_meeting_storage_paths` **无上限**，截断会让
    未迁移目录永久脱离 `meetingStorageMigrate` 源集合。修法 = 删除该上限（仅按
    `storage_path_key` 去重）。回归锁 `bridge_meeting_storage_history_retains_all_unmigrated_roots`
    （19 个自定义根全量保留 + 重启后仍在）。
  - **M1（记录为已知风险，本轮不改）**：三条写命令（`meetingSettingsSet`/`meetingProfileSave`/
    `meetingProfileDelete`）在重绘线程上做同步落盘 IO。会议配置是低频人工操作、单文件百字节级，
    实测无可感知停顿；但用户数据根在慢盘/网络盘时理论上会卡一帧。**整改方向**：
    比照 `spawn_bg` 把落盘移出重绘线程，回包经 `post_to_ui` 投递（与 `meetingSummarize` 同模式）。
  - **工具链同批修复**：`tools/check-stores.cjs` 曾**假绿**——脏标签 `closeTab()` 等待的
    `confirmBox` 在 Node 下永不结算，未决 Promise 不维持事件循环 ⇒ 自然 `exit 0`。
    修法 = ① 探针导出 `msgState`/`settleMsgBox` 并真实驱动关闭确认；② `process.exitCode = 1`
    + `beforeExit` 兜底门禁（未到终态即 FAIL，不把自然退出当 PASS）。
    回归锁 `tools/tests/check-stores-completion.test.cjs` 3 例（正常收尾/挂起必须失败/
    带失败收尾保持非零）+ 注入挂起实测 exit=1 并打印 FAIL 终态行。
    另 `coverage-reach.py` 的 `EXPECT_NEW` 69 → **74**（判据随实测同步，漂移告警才有意义；
    A.24 补齐最后一条后再同步为 **75**，与 `EXPECT_OLD` 相等 = 命令面 100%）。
- **本轮变动（A.22）**：**会议域第二批 8 条命令面接线** —— 5 条**功能对齐**
  （`meetingUpdateTranscript` 段级确认整理、`meetingArchive` 归档、`meetingReveal` explorer 定位、
  `meetingAudioMerge` 切片合并、`meetingSearch` 词法检索）+ 3 条**如实失败接线**
  （`meetingSummarize`/`meetingTranslateSeg`/`meetingRetrySeg`：守卫链与前置半段逐字移植，
  末段回老架构自身「LLM/ASR 未配置」文案）。`src/meeting.rs` 补 6 个纯函数 + 4 条出站线形，
  `src/appio.rs` 补手写 shell32 `reveal_in_explorer`，`appshell.rs` 补 8 条入站臂 + 8 个助手。
  持桥命令 **69/75 = 92.0%**（**已分派**口径）；**功能对齐 66/75 = 88.0%**（§1.1），
  差额即上表 3 条 LLM/ASR 依赖项。回归锁 2 组桥级（端到端 + 负向静默）+ 5 个会议模块单测。
  **可见变化**：转写段改说话人/正文会真的落盘并回 `transcript` 事件（不再永久 pending）、
  会议列表归档会真的落 `cancelled`、纪要页签「打开文件夹」会真的定位文件、
  「完整录音回放」在有切片时能真出合并产物、检索框在 lexical/hybrid 下能真出命中
  （semantic 如实降级并给出原因，不再无响应）。
- **本轮变动（A.21）**：**会议域会话骨架 16 条落地** —— 新增 `src/meeting.rs`（A.21 port：
  会话模型 / 状态机 / 三级存储树 / 原子落盘与恢复 / 历史扫描 / 目录改名 / 出站线形）+
  `appshell.rs` 十六条入站臂与会议状态字段。持桥命令 **61/75 = 81.3%**；未实现 14 条**全部**
  在会议域，且已按根因分组（ASR/LLM 依赖 4 + SQLite 配置库 5 + 存储/检索/文件面 5）。
  **可见变化**：进入会议工作台不再「无任何回包」——建草稿会会真实分配
  `<存储根>\<项目>\<yyyymmdd>\<yyyymmdd-HHMMSS>\` 三级目录并落 `meeting.json`，
  计时/暂停/继续/结束/取消/笔记/列表/打开/改名全链路可用；录音相关命令按老架构失败路径
  如实回包（不静默丢包）。回归锁 3 组（端到端生命周期 + 非法入站静默负向 + 会议模块 10 单测）。
- **本轮变动（A.20）**：**非会议域入站命令面 100% 对齐** —— 一次性补齐 13 条
  （`formatTextReq`、`pickFolder`、`diffPick`、`runCommand`、`memInfo`、`memRelease`、
  `cacheInfo`/`cacheSetUdf`/`cacheBrowse`/`cacheClean`、`portableSet`、
  `pluginSetEnabled`/`pluginUninstall`）。新增 `src/format.rs`（纯 Rust 格式化器，
  零新增依赖）与 `appstore.rs` 的缓存/便携/插件 helper，`mem.rs`/`appio.rs` 各扩一个函数。
  回归锁 5 组（含非法请求静默丢包、系统插件拒卸、空命令拒启等负向用例）。
- **本轮变动（A.17）**：**单一 rope 落地**（原 R1-F，§4.9 的结构性缺口）——宿主
  `EditorSurface` 与前端 model 共用一份文本，双向实测可见（宿主写入前端可见 / 前端写入
  宿主可见），并补 `shot-app: single_rope` 回归锁（**含反证**：不登记即 FAIL）。
  这条把「前端文本写入者一旦可达就丢数据」的隐患从根上移除：此后补命令/补入口不再需要
  逐个做文本同步。
- **本轮变动（A.16）**：修**文件打开 → 前端 store 链路**（用户可见 P0：改前打开文件后
  标签栏空、状态栏无路径、会话快照为空；改后前端 store 出现该文件标签，dev 与打包版实测一致），
  并配套把 `fileSave`/`fileSaveAs` 落盘口径钉在宿主权威文本上、补 `startup_tab` 回归断言
  （含反证）、串行化一处 `BG_OUTBOX` 测试 flake。
  **纠正 A.15 的一处根因表述**：前端状态不是「走 setProps 但缺 fileOpened 出站词」，
  而是 **app-full 的 `setProps` 是空实现 + 宿主从不发 `fileOpened`**（实测 `count=0`）。
- **桥命令：已分派 75/75 = 100%，功能对齐 72/75 = 96.0%。** 已对齐覆盖**窗口 5/5、文件 4/4、
  编辑/大文件 6/6、查找替换 3/3、设置/会话 4/4、工作区 3/3、插件 3/3、格式化 1/1、
  会议草稿族 6/6、会议 24/24**（A.21 起 `会议 18/24` 是**已分派**口径，其中 3 条为
  LLM/ASR 依赖的如实失败接线；A.23 再落 5 条配置库 = 23/24；**A.24 落最后 1 条
  `meetingStorageMigrate` = 24/24**）。**无未对齐命令**。
- **A.15 变动**：编辑/大文件 6 条从未对齐移入已对齐（A.15），并在此过程中修复一处**既有静默缺陷**
  （`fileIOError` 包键名不符前端校验 → 文件打开/保存失败在 UI 上完全无提示）与一处**A.14 自造语义**
  （`searchCancel` 的作用对象搞错：真实对象是 `searchFile`，不是 `searchInFiles`）。
- **§1.2c 可达性口径（A.15 新增，A.16 部分修正）**：A.15 的六条**命令面已对齐、功能面 0/6 可达**
  ——前端驱动它们的组件是桩（`EditorHost`/`PreviewPane`），或被「需先有大文件标签」门控，
  而宿主从不发 `fileLarge`、编辑视口是原生 `DocSurface`。A.16 修好了**普通文件**的打开链路
  （`fileOpened`），但六条的可达性**不变**（大文件档仍无入口）。
- **剩余缺口已不在命令面**：桥命令 75/75 全部分派完毕。当前缺口集中在两处——
  ① **会议域音频/ASR/LLM 面**（按设计不支持：WASAPI 采集、切片器、三档 ASR 引擎、
  LLM 总结/翻译——新架构无音频栈与网络栈，故 3 条依赖命令恒走老架构「未配置」失败路径）；
  ② **组件面 UI 可达性**（两个桩 `EditorHost`/`PreviewPane` + 大文件档无入口）。
- **可见优先级建议**（按「用户打开就会碰到」排序）：① ~~`pluginList`~~（A.10 已修）
  ② ~~查找替换~~（A.12/A.13/A.14 三条全实施）③ ~~编辑/大文件 6~~（A.15 六条全实施）
  ④ ~~打开文件 → 前端 store 链路~~（A.16 已修，用户可见 P0）
  ⑤ ~~**单一 rope**~~（A.17 已修：宿主 Surface 与前端 model 共用一份文本，含反证回归锁）
  ⑥ ~~格式化 / 编码 / 缓存 / 未归类 15~~（A.19/A.20 全部落地）
  ⑦ 宿主原生大文件窗口（`fileLarge` 等价入口，解锁 §1.2c 四条）
  ⑧ 编辑器粘贴/预览管线（换掉两个桩）⑨ ~~插件系统**执行面**~~（A.36 已落地）
  ⑩ ~~会议 30~~ **→ 会议 14**（A.21 骨架 16 条）**→ 会议 6**（A.22 八条）
  **→ 会议 1**（A.23 配置库 5 条）**→ 会议 0**（**A.24 `meetingStorageMigrate` 落地，
  用户已裁定「整根搬迁」语义；A.25 再补「设置改根即自动迁移」的触发接线**）。
  **A.24 之后的建议顺序**：⑦⑧ 两项组件面（大文件窗口入口 / 两个桩）——均需用户决策或属
  组件面大工程，本轮按用户指示**不做**；⑨ 插件执行面已按用户 2026-10-23 指示落地（A.36）。
- **按设计不支持的项**已单列；~~插件 JS 执行形态是唯一阻塞决策~~ **已按用户指示实现（A.36）**。
- 回归基线：单测 **369 passed / 0 failed / 1 ignored**（A.29–A.31 收口后；此前 A.25 两轮复核
  收缴后 349、A.24 收口与 A.25 首版均为 345〔A.25 只改接线未加用例〕、A.24 落地时 340、
  A.23 为 327）、
  十五帧截图 **fails=0**（`--shot-app-full` 实测 15 个 BMP 全部产出）、
  6 个离线 JS 检查 + 2 个工具自测 + 5 个 Python 工具全 PASS/0 FAIL
  （`check-ui`/`check-bridge`/`check-app`/`check-chrome`/`check-kernel`/`check-stores`，
  均有完整终态行与断言行数，见 §0 回归基线行的 fail-closed 说明）。

### A.24 —— 崩溃恢复候选漏报修复（真实缺陷，非测试 flaky）

- **现象**：清理 `target` 后跑全量单测，`bridge_backup_save_read_clear_and_save_clears`
  在 `assert_eq!(list_recoverable(..).len(), 1)` 处得到 `left: 0`；单跑该用例恒过。
- **根因**（非环境噪声）：`appstore::list_recoverable` 用 `bak.mtime > file.mtime` 判「备份更新」。
  NTFS 时间戳精度约 1ms，同一毫秒内「写原文件 → 写 bak」可得**完全相等**的 mtime
  （独立探针实测 **177/200 相等**）→ `>` 为假 → 候选漏报 → **用户的未保存草稿在崩溃后静默丢失**。
  全量并行跑加大 IO 压力才稳定复现，属真实时序缺陷而非偶发。
- **修复**：判据改 `bt >= ft`。语义依据：备份目录里残留 bak 本身就意味着它写于原文件最近一次
  落盘之后——`clear_for` 会在保存成功时删 bak，故「相等」必须计为候选；「bak 明确更旧」
  仍排除（不放宽反向判据）。
- **回归用例**：`appstore::tests::recoverable_equal_mtime_still_counts_as_candidate`——
  显式把 bak mtime 拨到与原文件**完全相等**（不靠本机精度掷骰，避免 CI 上偶发跳过），
  断言仍报候选 + 仍下发 `recoveryCandidates`；并反向断言 bak 更旧时排除。
  RED 证据：前置条件成立下 `left: 0 / right: 1` 失败；GREEN 后连跑 3 次全绿。
- **影响面**：单测 326 → **327**；`list_recoverable` 仅此一处语义变更，`recovery_candidates_reply`
  与前端 `recoveryCandidates` 包形状不变。

### A.26 —— `coverage-reach.py` 降级态自证缺陷（验证工具诚实性，已修）

- **现象**：融合后 `src/bridge.rs` 归档到仓库外，`old_commands()` 返回空。工具首版用
  `cmds = sorted(impl)` 兜底，于是表头打印「老架构入站命令: 75」——**那个 75 其实是新架构
  的数**。更糟的是紧随其后的漂移告警 `if cmds and len(cmds) != EXPECT_OLD` 因两侧同源
  而恒不触发（75 == 75），工具于是**在用自己的数自证自己**——正是该文件开头明写要避免的
  「假结论」。读者会把「宿主臂」一列全为「有」误读成老侧校验通过，而实际上老侧根本没被校验。
- **修法**：降级态显式记账 `degraded = not cmds`；表头老分母打印
  「不可用（bridge.rs 已归档，未校验）」而非伪装成数字；老侧漂移比对加 `not degraded`
  门控；输出末尾追加降级态说明（明示「宿主臂全有」属定义使然、不含信息，并给出恢复
  老侧校验的方法：从 Git HEAD 取回 `src/bridge.rs`）。
- **静态锁**：`tools/check-coverage-tools.py` 新增**断言 C**（降级记账 / 漂移比对门控 /
  读者提示 / 同族 `check-ledger-complete.py` 明示未校验，共 4 处源码标记），与既有
  断言 A（台账路径可解析）、B（UTF-8 输出守卫）并列为 §0 口径锁。RED→GREEN 实证：
  对修复前源码跑 `check_reach_degradation()` 返回 **3 条问题**（本轮扩 C4 后再注入旧文案
  返回 1 条），修复后返回 0 条。
- **同族补齐（C4）**：`tools/check-ledger-complete.py` 降级态原只打印「跳过」，
  `exit=0` 却不校验任何东西——绿灯极易被读成「75 条已逐条核对」。现补明示
  「⚠ 本次未做任何台账完整性校验」+ 恢复方法（`git show HEAD:src/bridge.rs` 到归档目录
  后作为第 1 参数传入）。**已用它做真实核对**：临时归档 HEAD 的 `src/bridge.rs` 后跑
  `python tools/check-ledger-complete.py <归档目录>` 得到
  「老架构入站命令: 75 / 台账中已提及: 75 / 75 ✓ 全部逐条出现」。
- **C5 恢复路径必须真可执行（同一失效模式第三处）**：`coverage-reach.py` 的降级文案写着
  「要恢复老侧校验，请从 Git HEAD 取回 `src/bridge.rs` 后再跑本工具」，但 `OLD_BRIDGE`
  是工作树死路径、工具无 argv/无环境变量入口——照文案做只能把归档文件**拷回工作树**，
  从而制造一个可被误提交的未跟踪文件；等于宣称了一条自己走不通的恢复路径。
  修复：`_resolve_old_bridge()` 三级解析（`argv[1]` > `CRABPAD_OLD_BRIDGE` > 工作树缺省），
  且 argv 既收「归档根目录」也收「bridge.rs 文件本身」；文案改为显式命令。
  实测四种入口 exit=0 且结果正确：归档目录 argv / bridge.rs 文件 argv / env 变量
  → 老分母 **75**（显示真实老侧数字）；无参数、路径不存在 → 降级「不可用（未校验）」。
  断言 C 增 **C5**（必须有外部指向入口），RED 注入（删掉 env 与 argv）→ 1 条问题。
- **C5b 防形式化绕过（静态锁的固有限制，主动收紧）**：C5 只检查 `sys.argv[1]` /
  `CRABPAD_OLD_BRIDGE` 字样，理论上「写了解析函数但没人调用」也能骗过它。故增 C5b：
  源码必须含 `OLD_BRIDGE = _resolve_old_bridge()`，否则报「解析函数存在但没生效」。
  实测 RED（把赋值改名成 `OLD_BRIDGE = OLD_BRIDGE_UNUSED`）→ 1 条问题；GREEN → 0 条。
  **静态锁的上限如实记在此**：C5b 仍可被「赋值后又覆盖」绕过，它拦的是最可能的
  退化形态（解析函数写了不接线），不是形式化完备性。
- **E 项：路径解析歧义自检（已实测）**：归档目录内**同时**放顶层假 `bridge.rs`
  （`pub enum Inbound { FakeOne, FakeTwo }`）与真 `src/bridge.rs`（`git show HEAD:src/bridge.rs`）
  → 工具取 `src/bridge.rs`（表头 75），优先级正确、未被顶层同名文件劫持；传入当前工作树根
  （无 `src/bridge.rs`）→ 正确降级为「不可用」。`region()` 对 `OSError` 返回 `[]`
  （`coverage-reach.py:117-121`）⇒ 不存在的路径不会崩、只会降级。**已知残余**：若把「当前
  仓库根」误传而又恰好存在 `src/bridge.rs`（未来若有人恢复该文件），工具会当成老侧权威面
  与 EXPECT_OLD=75 比对——但那正是该文件的本义，不算静默取错。
- **非降级路径已实证**：`git show HEAD:src/bridge.rs` 取回 148321B 后以该文件为
  `OLD_BRIDGE` 跑 `main()`，表头为「老架构入站命令: 75   新架构已分派: 75」且**无漂移告警**
  ——降级分支没有污染正常路径的判定。
- **C6 行为探针（字面锁的逃生口，同一失效模式第四次换方向）**：C1–C5c 全部是源码
  字面/结构匹配。实测在 `_resolve_old_bridge()` 首行插入一句
  `return os.path.join(ROOT, "src", "bridge.rs")` 短路，三处字面标记全部健在、
  **断言 C 全绿而入口彻底失效**（外部指向被无声忽略）——锁只证明了「字面还在」。
  之前一次 RED 试验还暴露了方法学问题：把短路加在函数**末尾**的 `return cand`
  分支时 RED 不成立（探针传目录走的是目录分支 `return p`），**RED 必须打到真正的
  控制流入口**，否则「RED 无问题」会被误读成「锁有效」。
  C6 现改为真起子进程实证：造只含 `src/bridge.rs` 的临时归档目录，分别以
  `argv[1]` 与 `CRABPAD_OLD_BRIDGE` 两种入口 `import` 该模块，读回 `OLD_BRIDGE`
  并 `normcase` 比对等于归档内真实文件。RED（首行短路注入）→ **2 条问题**
  （argv 与 env 各一条），GREEN → 0 条；耗时 0.32s（`subprocess.run(timeout=60)`，
  环境异常如实上报而非静默放行）。**教训**：静态锁锁的是文本形态，判据不覆盖
  「真的能跑」时，绕过只需一行；凡静态锁都要配一个最小行为探针。
- **影响面**：只改 `tools/coverage-reach.py` 与 `tools/check-coverage-tools.py`；
  单测基线不变（**349 passed / 0 failed / 1 ignored**），命令面仍 75/75。

### A.27 —— C6 只锁「解析到哪个文件」，不锁「打印的分母取自哪个文件」（验证工具诚实性，已修）

独立复核（只读）在 A.26 全绿之后仍提出三项可疑，lead 逐条复现，**全部成立**：

- **缺陷一（自证复发，换了条路径）**：`old_commands()` 写成「解析为空就回落到新架构」——

  ```python
  def old_commands():
      cmds = top_arm_names(region(OLD_BRIDGE, ...))
      if not cmds:
          return implemented_commands()   # ← 自证
      return cmds
  ```

  此时表头仍打印「老架构入站命令: 75   新架构已分派: 75」，降级文案**一个字都不出现**，
  且 `degraded = not cmds` 的字面还在源码里（只是永不成立）⇒ **C1–C6 全绿、exit=0**。
  C6 只证明「`OLD_BRIDGE` 变量解析到了哪个文件」，完全没有约束「表格里那个 75 是从哪读的」。
- **缺陷二（把缺陷说成仓库事实）**：老架构文件**存在**但提取不到命令（文件根本不是
  `bridge.rs`、或 `top_arm_names` 口径失效）时，原实现与「文件不存在」走**同一条**分支：
  打印「跳过：找不到老架构权威面 …（融合后该文件已归档到仓库外）」并 `exit=0`。
  最该报警的解析失效被说成了「归档」这个仓库事实，且退出码为 0 ⇒ CI 全绿。
- **缺陷三（候选只看存在性）**：`_resolve_old_bridge()` 对归档根目录按
  `src/bridge.rs` > 顶层 `bridge.rs` 顺序**只看 `os.path.exists`**，不看内容。
  归档目录里两份同名文件（真/假各一）时可能取到假的那份，再叠加缺陷二 →
  误报「找不到」并降级放行。A.26 的「E 项路径解析歧义自检」只测了「`src/` 真、顶层假」，
  恰好没测反向。

**修法（`tools/coverage-reach.py`）**：

- 候选筛选改为「先取含 `fn parse_inbound` 的那份，再退化为按存在性取首个」：
  `_old_bridge_candidates()` 给候选列表，`_has_parse_inbound(path)` 逐份探内容，
  `_resolve_old_bridge()` 两轮挑选。
- `main()` 把「老分母为空」拆成两态并给不同后果：

  ```python
  exists = os.path.exists(OLD_BRIDGE)
  degraded = not cmds and not exists     # 文件确实缺失 → 降级、exit 0、标注不可用
  broken   = not cmds and exists         # 存在但提取不到 → 缺陷、打印原因、return 1
  ```

  `broken` 分支明确写出「期望在 `fn parse_inbound` 区间内找到顶层命令臂，实得 0 条」
  「这不是降级态而是缺陷 …… 不要引用本次结果」。

**静态锁（`tools/check-coverage-tools.py` 断言 C 扩容）**：

- **C1 拆三态**：要求 `degraded = not cmds and not exists and not explicit`、
  `broken = not cmds and exists`、`typo = not cmds and not exists and explicit` 三行都在，
  否则「文件在、解析器坏了」或「用户把路径打错」都会被当成「文件已归档」静默放行。
- **C7–C12 数据来源行为探针**（新增 `_behavioral_data_source_probe()`，真跑工具、
  核对**打印的数字**与**退出码**——这是 C6 的补集：C6 看变量，C7–C12 看输出）：

  | 断言 | 夹具 | 期望 |
  |---|---|---|
  | C7 | 假归档只含 2 条臂 | 表头打印的老分母必须是 **2**（不是 75） |
  | C8 | 归档存在但内容是 `pub fn unrelated() {}` | **exit≠0** 且输出含「存在，但从中提取不到任何入站命令」 |
  | C9 | 归档 `src/bridge.rs` 假、顶层 `bridge.rs` 真（3 条臂） | 分母 **3**（能解析的那份被选中） |
  | C10 | **不带 argv**、工作树无 `src/bridge.rs` | **exit=0** 且标注「不可用（bridge.rs 已归档，未校验）」 |
  | C11 | 归档 `src/bridge.rs` 是 0x00–0xFF 全字节二进制 | **不得抛 `UnicodeDecodeError` traceback**，须走 `broken` 的同一归因并非零退出 |
  | C12 | **显式指定**（argv 一个空目录 / env 一个不存在路径） | **exit≠0**，且输出不得含「跳过：找不到老架构权威面」 |
  | C13 | `check-ledger-complete.py` 三态（无参数 / 显式不存在目录 / 显式存在但无 `enum Inbound`） | 依次 = exit0+明示未校验 / exit≠0 且不含降级文案 / exit≠0 且说明「提取不到」 |

- **C13 的来源（第八处，同族工具没跟着收）**：修完 `coverage-reach.py` 的三态后
  `tools/check-ledger-complete.py` 仍是两态——实测 `python tools/check-ledger-complete.py
  D:\no\such\dir` ⇒ **exit=0** + 「跳过：找不到旧宿主 src/bridge.rs（…\src\bridge.rs）；
  融合后该文件已归档到仓库外…」；显式给一个存在但只含 `pub fn unrelated() {}` 的
  `bridge.rs` 同样 exit=0。修法 = `EXPLICIT_ROOT` 记账 + `main()` 三态分支 +
  `enum_variants()`/台账读取改 `errors="replace"`；断言 = C13 真跑三态。

- **C11 的来源（lead 自查发现的第六处，本轮内追加修）**：`region()` 原写
  `open(path, encoding="utf-8").read()`，只 catch `OSError`。归档路径是「用户随手
  指的外部路径」，指到二进制/非 UTF-8 文件时直接抛 `UnicodeDecodeError` —— 退出码
  是 1（方向对）但**归因信息全丢**，现场看到的是一段解释器栈，看起来像工具自己坏了，
  与「该文件不是旧宿主 bridge.rs」这个真实结论无关。修复 = 该处改
  `errors="replace"` 并 catch `(OSError, ValueError)`：读不出命令自然落到 `broken`
  分支，由后者给出人话归因。

- **C12 的来源（第七处，lead 手工边界测试时发现）**：修复 C8 时把「文件存在但解析不出」
  与「文件缺失」分开后，仍漏了第三种情形——**用户显式指定了一个不可用路径**。
  实测 `python tools/coverage-reach.py D:\no\such\archive`：exit=**0**，输出
  「跳过：找不到老架构权威面 D:\no\such\archive（融合后该文件已归档到仓库外，Git HEAD
  可恢复…）」。逐字都是**未指定路径时的仓库事实**，而这里是「你给的路径不存在」。
  后果 = 打错路径的人拿到一份 exit=0、看起来完全正常的报告，报告里还写着一条与他的
  操作无关的解释。修复 = 新增 `_explicit_old_bridge_requested()`（argv[1] 或
  `CRABPAD_OLD_BRIDGE` 非空即算显式），`degraded` 追加 `and not explicit`，新增
  第三态 `typo = not cmds and not exists and explicit` → 非零退出 + 三段人话
  （「你显式指定的老架构路径不存在」/「这不是已归档的降级态」/「核对 argv 或 env 后重跑，
  本次结果不可引用」）。**注意**：C10 因此必须改成「不带 argv 跑」才是真降级态
  ——原 C10 传的是空目录 argv，在新语义下正确行为是 `typo` 非零退出。

- 夹具口径注意：`top_arm_names()` 以首个 `"ready" =>` 臂的缩进为基准，故假归档也必须
  含 `"ready"` 臂，否则夹具自己就提取不到（首版夹具缺 `"ready"` 导致 C7/C9 假失败，
  已修正——**造夹具必须复用被测口径的先决条件**）。

**RED→GREEN 实证（七个变异体，全部就地注入后跑断言 C）**：

| 变异体 | 注入内容 | 被抓条数 | 命中断言 |
|---|---|---|---|
| V1 | `old_commands()` 空解析回落 `implemented_commands()` | 2 | C8、C10 |
| V2 | `degraded = not cmds` + `broken = False` | 3 | C1 两条字面 + C8 |
| V3 | 删掉「按 `fn parse_inbound` 挑选」那一轮 | 1 | C9 |
| V4 | `old_label` 改取 `len(impl)` | 2 | C7、C9 |
| V5 | `region()` 退回严格 `open(path, encoding="utf-8")`（去掉 `errors="replace"`） | 1 | C11 |
| V6 | `typo = False`（第三态退回两态） | 3 | C1b + C12（argv/env 各一） |
| V7 | `check-ledger-complete.py` 的 `if EXPLICIT_ROOT:` 改 `if False:`（typo 分支短路） | 1 | C13 |

还原后断言 C **0 条问题、exit=0**。

**教训（同一失效模式第五次，方向再变）**：「锁住可执行入口」和「锁住输出数据来源」
是两件事。A.26 的 C6 解决了前者，但工具仍可以在**入口完全正常**的情况下、
在入口下游把分母偷偷换成另一份自我同源的数。凡「校验工具」的输出里含有被校验量，
判断都必须落到**输出本身**（数字 + 退出码），而不是落到「变量解析正确」。

**第六次（C11，同一族的另一面）**：前五次都在问「数字对不对」，没人问「拿到数字的
过程会不会崩」。`region()` 只 catch `OSError`，非 UTF-8 输入抛 `UnicodeDecodeError`
直接越过 `broken` 分支——**退出码恰好看上去是对的（1），但归因从「该文件不是旧宿主
bridge.rs」变成了一段解释器栈**。教训：异常兜底的 catch 清单必须按输入来源写
（外部路径 ⇒ 编码不可信），且「错了但错得没信息」当缺陷处理。

**第七次（C13，同族工具没跟着收）**：修完 `coverage-reach.py` 的三态后
`tools/check-ledger-complete.py` 仍是两态——实测 `python tools/check-ledger-complete.py
D:\no\such\dir` ⇒ **exit=0** + 「跳过：找不到旧宿主 src/bridge.rs
（D:\no\such\dir\src\bridge.rs）…已归档到仓库外」；显式给一个存在但只含
`pub fn unrelated() {}` 的 bridge.rs 同样 exit=0——与 C12 是同一缺陷的两个实例。
修法：`EXPLICIT_ROOT = LEGACY_ROOT is not None` 记账 + `main()` 三态分支
（degraded exit=0 且明示「本次未做任何台账完整性校验」 / broken `return 1`
说「存在，但从中提取不到 `enum Inbound` 变体」 / typo `return 1` 说「你显式指定的
归档目录不可用…这不是『已归档到仓库外』的降级态」）；`enum_variants()` 与台账读取
同 coverage-reach 改 `errors="replace"`（外部归档指向二进制不得抛解释器栈）。
断言 C 增 **C13**（`_behavioral_ledger_complete_probe()` 真跑三态），RED
（`if EXPLICIT_ROOT:` 改 `if False:`）→ **1 条问题**；七个变异体累计
被 2/3/1/2/1/3/1 条断言抓住，还原后 0 条。
教训：**修了一处同族缺陷，必须把同族其余成员一起收**，否则锁只锁住自己写的那份。

- **影响面**：只改 `tools/coverage-reach.py`、`tools/check-coverage-tools.py`、
  `tools/check-ledger-complete.py` 与四份文档；单测基线不变
  （**349 passed / 0 failed / 1 ignored**），命令面仍 75/75。

### A.28 —— `exists()` 不等于「读得出来」：不可读归档被说成「口径失效」（验证工具诚实性，已修）

A.27 的 C13 全绿之后，lead 做边界穷举时发现**同一失效模式的第六个方向**：前五次都在问
「打印出来的数字对不对」，没有人问「拿到数字的过程会不会崩」。

- **缺陷（两工具同源，归因方向错）**：把归档里的 `src/bridge.rs` 做成**目录**（
  `New-Item -ItemType Directory`），则 `os.path.exists()` 仍返回 `True`，随后 `open()` 抛
  `PermissionError: [Errno 13] Permission denied`。
  - `tools/check-ledger-complete.py` 的 `enum_variants()` 只判 `exists()` 就 `open()` ⇒
    进程直接崩栈，读者看到的是 `Traceback (most recent call last): … PermissionError …`，
    **没有任何一句归因**。
  - `tools/coverage-reach.py` 的 `region()` 有 `except (OSError, ValueError)` ⇒ 返回 `[]`，
    于是走 `broken` 分支，但文案是「要么该文件不是旧宿主 bridge.rs，要么提取口径
    （top_arm_names）已失效」——**把「你给的是个目录」说成「解析器坏了」**。
  - 关键：**两条路径的退出码都是非零（1）**，所以 A.27 加的所有「非零退出」断言一条都
    抓不住它们。错的是**归因**，不是状态。
- **修法**：
  - `check-ledger-complete.py`：新增模块级 `READ_ERROR = ""`，`enum_variants()` 内
    `global READ_ERROR` + `except OSError as exc: READ_ERROR = f"{type(exc).__name__}: {exc.strerror or exc}"`；
    `main()` 的 broken 分支在原有归因前先打 `读取失败：{READ_ERROR}`。
  - `coverage-reach.py`：新增 `READ_ERRORS = {}`（**按 path 记账，不用单个全局量**——`region()`
    同时用于 `OLD_BRIDGE` 与新架构 `appshell.rs`，单个全局量会被新架构的读失败污染），
    `region()` 的 `except` 里写 `READ_ERRORS[path] = …`；broken 分支经
    `reason = READ_ERRORS.get(OLD_BRIDGE)` 打印「读取失败：<原因>」+「这多半不是旧宿主
    bridge.rs（例如给的是目录名），也可能是权限/设备问题——先核对路径指向的对象」。
- **断言 C 增 C14 / C15（双向锁）**：
  - **C14**（`_behavioral_ledger_complete_probe()`）：临时归档内建 `src/bridge.rs` 为目录 ⇒
    必须非零退出、输出不得含 `Traceback (most recent call last)`、且必须含「读取失败」。
  - **C15**（`_behavioral_data_source_probe()`）：同样的目录归档喂给 `coverage-reach.py` ⇒
    非零退出 + 含「读取失败」；并且额外一条**反向断言**——「读得到但没有命令臂」（真实文件
    `pub fn unrelated() {}`）时**不得**出现「读取失败」，否则两种原因又被折叠。
- **RED→GREEN 实测**：删掉 `coverage-reach.py` 里 `READ_ERRORS[path] = …` 那**一行赋值**
  （保留 `except` 与 `return []`，即退回「吞掉异常但不记账」）⇒ 断言 C **exit=1**，报
  `✗ coverage-reach.py: C15 归档不可读时未说明读取失败原因，会被误读成「提取口径失效」`；
  还原后 0 条问题、exit=0。同理对 `check-ledger-complete.py` 把 `except OSError` 临时改回
  `except ValueError` ⇒ C14 报 traceback 一条。
- **教训**：`exists()` 只回答「这个名字有没有东西」，**不回答「它是不是一个可读的文件句柄」**；
  而「两种不同的读失败原因被折叠成同一条文案」本身就是缺陷——它把用户支到错误的方向上去查。

- **影响面**：只改 `tools/coverage-reach.py`、`tools/check-coverage-tools.py`、
  `tools/check-ledger-complete.py` 与四份文档；单测基线不变
  （**349 passed / 0 failed / 1 ignored**），命令面仍 75/75；断言 C 全量耗时 3.38s。

### A.29 —— 主题接线：设置值 → chrome + 编辑器（M2 第一批，已完成）

- **缺陷形态（用户实测）**：`settings.editor.theme` 只有持久化，生产代码零消费；
  `ThemeKind::Dark` 硬编码在合成/命中/菜单/建标签/大文件窗口，`render::Theme` 只有
  `dark()` 一个构造器。设置面板切浅色/护眼：JSON 变了、UI 高亮变了、**画面一个像素不变**。
- **实现**：
  - `appshell.rs::theme_kind()`（chrome 样式层）与 `editor_theme()`（编辑器 token）都从
    `effective_settings().theme` 解析，`light`/`green`/其他→`Dark`；两方法同源同判据。
  - `render/theme.rs` 增 `Theme::light()`（Monaco Light+：bg/gutter `#FFFFFF`、text `#000000`、
    keyword `#0000FF`、string `#A31515`、comment `#008000`、selection `#ADD6FF`）与
    `Theme::green()`（底 `#C7EDCC`、gutter_fg `#4F7A5C`、选区 `#9AD8A6`）+ `from_setting()`。
  - `settings_put` 末尾 `apply_render_settings()`：全部已开标签 `surface.set_theme()`
    （不动文本/光标/undo 栈）→ `push_state()` → `request_redraw()`。
- **回归锁（4）**：`a29_settings_put_rethemes_open_tabs` / `a29_retheme_covers_all_open_tabs` /
  `a29_theme_kind_and_editor_theme_agree` / `a29_new_tab_inherits_current_theme`。
- **帧验收**：`--shot-app-full` 新增 `theme-light` / `theme-green` / `theme-dark` 三帧
  （帧序 11/12/13），每帧断言 titlebar/statusbar/编辑器行号栏三带：

  | 帧 | titlebar `--surface` | statusbar `--chrome` | 行号栏 |
  |---|---|---|---|
  | light | (255,255,255) | (245,245,247) | (255,255,255) |
  | green | (199,237,204) | (207,237,212) | (199,237,204) |
  | dark | (37,37,40) | (30,30,32) | (30,30,30) |

  **口径修正**：原计划的「menubar = `#f5f5f7`/`#cfedd4`/`#1e1e20`」不成立——`titlebar`
  规则是 `var(--surface)`；statusbar 在 CSS 中同样写 `var(--surface)` 却被 `sheet.rs`
  手写注册表覆盖成 chrome。此裂缝（CSS 加法层 vs 手写注册表）登记为 M1/A.4 切主从的
  首要回归点，本帧按实际权威值断言，不粉饰。**→ 已由 A.32（M1 收口）修复**：A.4 后
  statusbar 亦取 `--surface`，本表 chrome 列作废。

### A.30 —— 字号/行距/界面字号接线（M2 第二批，已完成）

- **缺陷形态**：`Scale(f32)` 写死 `font_size=15*dpi / line_h=25*dpi / pad=8*dpi`，只随 DPI；
  `fontSize`/`lineHeight`/`uiFontSize` 生产消费 0 处；chrome 字号是 tbl 里的 `13px` 常量。
- **实现**：
  - `Scale { dpi, fs, lh, pad_px, ui_fs }` + `from_settings`：`fs=clamp(8..40)*dpi`、
    `lh=fs*clamp(1.0..3.0)`、`pad=8*dpi`、`ui_fs=clamp(9..24)`；非法回退 `14/1.5/13`。
  - `apply_render_settings()` **重建 Scale**（Copy 快照，不重建则改字号永不生效）。
  - `chrome_vars()` 覆盖 `--ui-font-size`/`--ui-font`，compose/命中/菜单浮层三处 resolve 共用。
- **回归锁（5）**：`a30_settings_put_updates_editor_metrics` /
  `a30_ui_font_size_reaches_chrome_css_var` / `a30_ui_font_family_override` /
  `a30_metric_clamps_dirty_settings` / `a30_css_var_override_changes_resolved_font_size`
  （末者从解析后的 Style 反查字号，不只断言变量字符串）。
- **帧验收**：`fontsize-20` 帧（帧序 14）——先向活动标签插入 `"L1\nL2"`（空白标签只有一行，
  量不出行距），再 `settings_put({"fontSize":20})`，下一拍出图。实测：
  `fs=40 lh=60 dpi=2 gutter_dy=60 rows=Some(182)/Some(122)` → PASS。
  行号「2」为高亮色（插入后光标在行 2），相减取绝对值，避免「按颜色名假设上下顺序」得 −60。

### A.31 —— 字体族接线 + 根节点 CSS 命中修复 + 测量同源（M2 第三批，已完成）

- **P0 根因**：原生根节点 CSS key 的 tag 是 `"ROOT"`，`native-styles.tbl:13`
  的 `body { background/color/font-family/font-size }` 永不命中 ⇒ 字号/字体族继承断链，
  子节点 `font_family` 恒 `None`。修复：`tree.rs::css_key` 根节点 tag → `"body"`，
  同时保留 `:root` 与 `data-theme='...'` 属性（主题变量选择器不受影响）。
  回归锁 `a31_css_font_family_reaches_style` 断言子节点继承到 body 的族列表。
- **设置 → 渲染**：`editor_font_family()` = `fontFamily → cjkFontFamily → monospace`
  （大小写不敏感去重；两者皆空返回空列表 = 与 A.31 前画面逐像素等价）；
  `make_surface` 建新标签、`apply_render_settings` 给已开标签全部 `set_font_family`。
- **样式/绘制**：`Style.font_family: Option<Vec<String>>`（回退列表）+ `style.rs` 解析
  `font-family`/`font` 简写 + 树继承；`paint.rs`/`scene.rs` 取首项 `.family()`。
- **测量同源（原方案第 5 步，补收口）**：`view::caret_x_family` / `byte_at_x_family` /
  `gutter_width_family` / `selection_rects_family` 带族参数；编辑视口的选区/查找命中/光标/
  行号栏、IME 候选窗锚点、鼠标命中全部传当前标签族；旧无族入口保留为 `&[]` 包装
  （`family_measurement_wrapper_keeps_legacy_semantics` 逐步长相等）。
- **回归锁（8）**：`a31_settings_put_updates_editor_font_family` /
  `a31_cjk_family_joins_fallback_list` / `a31_new_tab_inherits_font_family` /
  `a31_duplicate_family_deduped` / `a31_css_font_family_reaches_style` /
  `a31_ui_font_family_reaches_resolved_chrome_style` /
  `family_aware_measurement_changes_advance` / `family_measurement_wrapper_keeps_legacy_semantics`。
- **未做**：`fontFamily` 截图帧——族切换的像素差异依赖系统字体存在性，确定性不足；
  由单测锁四段接线，真机观感留 M3 交互冒烟。

### M2 收口验证（A.29–A.31 合计）

```
cargo test --offline --release --lib
  → 369 passed / 0 failed / 1 ignored        （A.25 后 349 → +20）

gui-poc --shot-app-full <dir>
  → 15 个 BMP；theme-* 三帧 + fontsize-20 帧断言全过
  → done fails=0 ... PASS(App 骨架十五帧含主题/字号)
```

- **影响面**：`src/appshell.rs`（主题/度量/族/帧序列/断言 + 15 测试）、`src/render/theme.rs`
  （light/green/from_setting + 3 测试）、`crates/crabpad-runtime/src/vline/style.rs`（font-family 解析）、
  `crates/crabpad-runtime/src/vline/tree.rs`（根→body CSS key）、`crates/crabpad-runtime/src/vline/paint.rs`/`src/render/scene.rs`
  （绘制族）、`crates/crabpad-runtime/src/view.rs`（测量族 + 2 测试）、`src/surface.rs`（视口测量/绘制同族）、
  `src/main.rs`（未改，传统演示路径残余 Dark 已登记）。
- **设计文档同步**：`2026-10-20-native-plan-v2.md` §4/§6/§6.1、
  `2026-10-20-native-baseline-gap-and-plan.md` §0–§3。D1–D6 仍待用户拍板，M1 为下一步。

### A.32 —— M1 布局引擎收口（A3.1–A3.3 + A.4 CSS 切主从，已完成）

- **完成范围**：`Style` 扩 display/position/inset/z-index/overflow/flex-wrap/border 简写/
  box-shadow/white-space/text-overflow；taffy 映射 + 缺省 display=Block（标签级 UA 缺省）+
  `display:none` 子树过滤；渲染层 scissor 裁剪 + CSS box-shadow；**CSS 规则表切为权威层**
  （`apply_path` 覆盖 `sheet.rs`，逃生门 `CRABPAD_CSS_LAYER=0` / `CRABPAD_CSS_AUTHORITY=0`）。
- **视口定值**：`calc()/clamp()/min()/max()` + `vw/vh/%` 按**逻辑 px** 视口求值，之后
  `scale_all(dpi)`；`%` 仅在尺寸类属性按轴近似（inset 不近似）。两个 P0：视口二次除 DPI
  （modal 几何缩小到 72%）、CSS 权威后绝对定位查找面板被不透明兄弟背景盖住（paint 增
  CSS 层叠近似：负 z-index < 普通流 < 绝对定位/正 z-index）。
- **度量**：`Style::apply` 返回 bool + `rule_effectiveness()`；实测 **655/656 = 99.8%**
  （唯一缺口 `border-style:dashed`，`.keycap.none` 装饰按实线绘制）。
- **几何断言入帧**：settings 帧校验 `.field-row > label` 定宽 64 逻辑 px、`.pill` 与同排
  label 中心 y 差 ≤2 逻辑 px；find 帧校验面板 rect 内文本落点（14 条，首行 y=134）。
- **验收**：`385 passed / 0 failed / 1 ignored`；`--shot-app-full target/shots-a4v4`
  十五帧 `fails=0` + `settings_geometry PASS` + `find_geometry PASS`。
- **详细执行记录**：`2026-10-20-native-plan-v2.md` §6.2/§6.3；下一步 = v2 M3 控件交互
  （select 展开 / input IME / 容器滚动 / hover-focus 注入）。
- **M3.1 hover/focus 状态注入（2026-10-21 收口）**：`:hover`（含祖先链）/`:focus`/
  `:focus-within`/`:disabled` 以注入标记进 `Key.attrs` 参与 CSS 匹配；`:not(...)` 参数
  不再被编译器丢弃（tbl 673 条、13 处 `:not`）；`hit_test_deep` 供表单控件与 hover 命中。
  `390 passed / 0 failed / 1 ignored`；`--shot-app-full target/shots-m31` 十五帧
  `fails=0` + settings/find 几何 PASS。下一步 = M3.2 select 展开与选中（见 A.33）。

### A.33 —— M3.2 select 展开与选中（已完成，2026-10-21）

- **完成范围**：`<select>` 从「所有选项文字拼成一行」改为真正的单行控件 + 原生下拉接层 +
  选中回写，M3 里程碑表那条验收（「点击下拉 → 选中 → 落盘 → 渲染变化」）以**真实事件驱动**达成。
- **职责切分**：选项表与选中态真相在 JS 假 DOM（Vue 的 `options`/`selectedIndex`/`v-model`），
  宿主看不见 ⇒ JS 侧 `syncSelects()` 每次 take 前推三个私有 prop（`__selectedLabel` 绘制文本 /
  `__selectedIndex` / `__selectMaxLabel` 仅量宽 = 最宽选项），并新增两个宿主入口
  `selectInfo{id}`（取全量选项表）与 `selectPick{id,index}`（落位 + 合成 `input`/`change`，
  越界与禁用项拒绝）。**血训**：Vue 单选 `setSelected` 只改 `selectedIndex`、**不回写
  `option.selected`**（浏览器由原生 DOM 联动），假 DOM 必须自己三级兜底
  （`selectedIndex` → `option.selected` → 按 `value` 匹配），否则永远选中第一项。
- **控件层**：`tree.rs` select 按单行文本控件渲染、option 子树不进布局/绘制；`layout.rs`
  按 `__selectMaxLabel` 量宽（宽度不随选中项抖动）并预留 `font_size × 0.9` 给 ▾；
  `paint.rs` 画 ▾。
- **接层 `Overlay::Picker`**：`open_picker()` 经 chrome runtime 取表 → 独立 QuickJS overlay
  （行高 `26×dpi`、面板高 `n×行高+8×dpi`、宽 `max(rect.w,160×dpi)`、x 视口夹取、
  底部空间不足时**向上翻**）；点击路由用 M3.1 的 `hit_test_deep`（select **且有布局 rect**
  才开层），选中走 `act('picker.pick')` → `drain_acts` → `selectPick` → `keep=None` 收层并清
  `hover_overlay`/`overlay_layout`。
- **收缴的两个「全覆盖层」级缺陷**（不只影响 picker）：① overlay 挂载根（tag `OVL`）为继承
  CSS 被映射成 `body`，`body{background:var(--chrome)}` 命中 ⇒ 下拉/对话框变成不透明全屏板，
  现仅对 `OVL` 摘 `background`、color/font 继承照旧；② `scale` 必须在 props **顶层**
  （`AppPicker`/`AppMenu` 的 `px()` 读 `overlayProps.scale`），塞进 `picker` 子对象会静默退化
  成 1，症状 = 行高/字号减半、长选项折行被裁。
- **收缴的测量/绘制不同源 P0（本轮最大一条）**：`layout.rs` 的 measure 闭包曾只给 `weight`、
  **不带 `font-family`**，而 `paint.rs` 用族列表 → 两者量宽不同（实测 `'Cascadia Mono'`@25px
  量宽 171 / 绘制 185）→ rect 按窄给、paint 按宽折行、单行高容器把第二行裁掉
  （观感 = 下拉/菜单选项尾部消失）。修复 = `paint::attrs_of` 提 `pub(crate)` 供测量同源。
  **设置面板 hint 与标题栏此前已注意到的截断同源，一并修好。** 回归锁
  `layout_measure_and_paint_use_same_font_family`（RED 已验证：回退修复即
  `left:"Cascadia"` / `right:"Cascadia Mono"`）+ `select_renders_only_selected_label`。
- **手法教训（取证侧）**：① `--shot-app-full` 产物是 **BMP**，判像素前必须转**本轮** BMP
  （曾因对照陈旧 PNG 误判「修复没生效」）；② 诊断须在 compose 同链路取
  （clone → `resolve_native_styles_scaled_vars_state` → `VLayout::build` → `vpaint`），
  对**未 resolve** 的树直接 paint 会退回缺省 13px 得出与截图矛盾的假结论；
  ③ 曾把 paint 换行容差放宽到 `font_size/8`，实测无据，已回退为文档化的 `content_w + 1.0`。
- **验收**：`392 passed / 0 failed / 1 ignored`（+2）；`--shot-app-full target/shots-m32`
  **十八帧** `done fails=0`、终态行 `PASS(App 骨架十八帧含主题/字号/下拉)`；新增三帧
  `pick-frame`/`pick`/`pick-applied`，真值行 `picker_open select=543 cur=1 target=0
  label='Cascadia Mono'` / `PASS rows=4`（结构断言 `.picker-popup` + ≥2 `.menu-item`）/
  `pick_applied now='Cascadia Mono' overlay_closed=true`。
- **明确边界（留后续）**：多选/`<optgroup>` 不消费；键盘 Enter/Space/方向键展开与导航 → M3.3；
  select 焦点环 → M3.3；选项超视口只翻方向、列表不滚动 → M3.4。
- **详细执行记录**：`2026-10-20-native-plan-v2.md` §6.5；下一步 = M3.3 input/textarea 键盘与 IME。

### A.34 —— 闸门收口一条命令 + 截图档独占指针（验证基建诚实性，已完成 2026-10-23）

- **用户拍板**：「写 `tools/verify.cjs` 一条命令（推荐）……并在 `tools/build-all.ps1` 加一个
  `-Checks` 步，让 AGENTS.md 里那串记忆化基线变成一条命令」。落地为 **15 项**
  （6 个 `check-*.cjs` + 5 个 Python 工具 + `node --test tools/tests/*.test.cjs` + 三套 `--shot*`），
  `-Checks` 钉在 **Rust release 之后、组包之前**。
- **退出码不对称是本批的口径核心**：`--shot-ui` 失败退 1，而 `--shot-app-full`（打完终态行
  `el.exit()`）与 `--shot-vline`（join 回来的线程里 `return`）**失败也退 0** ⇒ 双闸
  「exit==0 **且** stdout verdict 为真」；缺 exe 时三条截图档照记 FAIL。
  这与 A.26/A.27 同源：**工具的结论必须写在自己的输出里**，不能靠读者记住哪一档退几。
- **A.26b 那条「静态锁必须配行为探针」在闸门自己身上复现**：新增
  `tools/tests/verify-gates.test.cjs` 用真实红/绿日志喂 gate；变异验证 = 删掉
  「终态行存在且 `fails==0`」这一子句，第 3 用例立刻红。**否则「一条命令」只是把十六个
  可能静默绿的入口串成一个可能静默绿的入口。**
- **`menu_sub` 偶发塌红的根因是 OS 光标，不在渲染**：`--shot-app-full` 第 24 帧 7/24 轮塌，
  归因行显示整个父下拉缺席；临时 setup 探针证明塌点前状态与绿色轮逐字相同 ⇒ 范围收到
  `CursorMoved/CursorEntered/CursorLeft` 三臂——出图窗口是真的桌面窗口，人工鼠标掠过会经
  `refresh_hover` 派发 mouseleave 链，把 harness 刚点开的下拉按「`<nav>` 移出立即收起」收掉。
  修复 = 截图档**独占指针**（三臂 `if self.shot.is_some() => {}`），与同档抑制 blink 线程/
  `ImageLoader` 同一口径；修后 24/24 绿。**规范推论**：凡异步帧源或外部事件能改视觉状态，
  在按步出图的窗口里要么关掉、要么由 harness 驱动。
- **复合判据的 FAIL 必须拆到子判据**：`menu_sub` 四条（host 在场 / 几何贴边 / 悬停归属 /
  父下拉含「新建」）原串一条 `&&`，现无条件打 `PASS=`、塌时打 `归因 …` 八项真值；
  与第十三批 `base`/`menu` 两臂补子判据同族（A.33「一次说不清的红会让人下调对全部绿的信任」）。
- **两处诚实性收口**：① 终态行不再写死帧数（曾钉「十八帧」而帧表已 32，**数错了没人会发现**），
  条数由闸门自己数；② 某轮外部改窗（25 fails / surface 314×50 而布局报 2160×1440）
  60 轮仅 1 次且不可复现 ⇒ 记「一次观测、未复现、归因未定」，改在截图档 `Resized` 分支自曝
  `RESIZED 外部改窗`，复发即可归属。
- **第十三批折入段的回归**：`check-stores.cjs` 折入的 survey 直调 `fs.readFileSync`，而 VM 夹具
  按设计给 `fs: {}` ⇒ `exit 1` 且无终态汇总（2 个 `node --test` 用例红）。改为 try/catch +
  如实打「未统计——不含结论，勿当『无依赖』引用」。**约束补一条**：闸门里「只打印、
  不进 `failures`」的段落，不得有任何路径能改终态与退出码。
- **验收**：`cargo test --offline --release --lib` **468 passed / 0 failed / 1 ignored**；
  `node tools/verify.cjs` **15 项 / 失败 0**（app-full `帧=32 fails=0`、vline `verdict=2/2`、
  ui `ALL PASS`）。详细执行记录：`2026-10-21-native-fidelity-hotfix-and-packaging-design.md` §25。

### A.35 —— 目录归位与工具同源（第十五批 A–E，已完成 2026-10-23）

- **用户诉求与拍板范围**：「根目录 JS 删无用/合同类」「`stubs/` 的 vue 该在 `ui/` 吗」「只该有
  前台与后台 rust 两类，py/ps1 也改 rust」「单元测试单独存档」。四项拍板 = ①归档的是**测试证据**
  （不是把 `#[test]` 搬出源码）②桶 A 八个纯计算工具全量 Rust + `check-*.cjs` 改宿主档
  ③`stubs/` 删目录 + 改注释 ④根 JS 收成一档。**桶 B（编排 `.ps1`）与桶 C（Win32/GDI 取证探针）
  本轮不做**，需用户决策。
- **A｜`stubs/` 是两个从未生效的桩**：`app-full-bundle.cjs` 的 8 条 import 全部指向主工作树真实
  组件，桩从未进 bundle。危害不在体积而在认知——文档里「打包的是桩，所以缺功能是设计使然」会
  把真实缺口（宿主不合成 `paste`、无 `FileReader`/`IntersectionObserver` 桩、`v-html` 通道未实现）
  掩护成已交代的事。处置 = 删目录 + 三处文档把「桩」改成「真实组件 + 未覆盖的 API 面」。
- **B｜根 JS 从 10 个到 9 个**：`dom-ops.js` 并入 `renderer-ops.js`，公共原语抽 `ops-core.js`
  （`OP_SEP='\u{1e}'` / `FIELD_SEP='\u{1f}'` / op 码 `c t m s i r p y q`）。三条**有意的**行为变化
  写在 diff 里而非藏在 diff 里：`tap` 统一带 `target=element`（热修 §13 单事件+坐标语义）、
  `ui-entry` 补 focus→`q` 通道、四份化石 entry 补 `setScopeId/cloneNode/insertStaticContent`。
- **C｜八个纯计算工具进 `src/tools/` + 一个控制台壳**：`styles`/`css`/`coverage`/`assets`/`check`/
  `evidence`，零新增 crate 依赖。**验收口径 = 产物 `cmp` 逐字节相同**（`native-styles.tbl`
  707 条规则与 node 版只差首行 provenance 注释）；`sha256-const` 从「打印常量表由人贴」升级成
  「推导 + 与 `crates/crabpad-runtime/src/sha256.rs` 编译期常量对账，不等即非零」——贴错一位原形态没有任何闸门会发现。
  搬完 `cargo test --lib` 直接覆盖解析函数（原 py/mjs 零自带测试，靠外部脚本起子进程代跑）。
- **D｜装载预检五档换引擎**：`tools/check-{bridge,app,chrome,kernel,stores}.cjs`（Node V8 替身）
  → `crabpad-tools check-<面>`（**产品真正使用的 rquickjs + 同一份 `VlineHost` 装载代码**）。
  `check-ui.cjs` **删除**：四条场景判据被 `--shot-ui` 逐条覆盖且带像素对账——**删判据的条件是
  证明等价覆盖，不是「看起来重复」**。逐条对账（五面 15→16 / 17→14 / 19→14 / 6→13 / 20→22，
  每条「旧有新无」写明去向）留痕已随 2026-11-19 文档整理清理。
  **收缴一类假绿**：探针读数原按 `!s.starts_with("ERR")` 判，而求值失败串是 `EVAL_ERR…`、
  不存在的键返回 `'null'` ⇒ 探针整个缺席时「store 可访问」仍绿。改按形状收口
  （`probe_count`/`probe_string`/`theme_valid`）+ 单测锁线形；两条编造的 FAIL detail
  （`typeof=`/`len=`）换成探针原样读数。
- **E｜证据按批次归档**：`verify.cjs` 每档原始输出落 `target/verify/logs/<序号>-<闸门名>.txt` +
  结论表 `verdict.txt`，**开跑前先清空 `logs/`**（闸门改过名就会留下旧文件，与新一轮凑成
  「日志数 == 闸门行数」的假配平）；`crabpad-tools archive-evidence <批次>` 把 `target/verify`
  整棵 + 打包对账搬到 Git 忽略的 `.tmp/test-evidence/<批次>/` 并自列 `checksums.txt`。四条 fail-closed
  （缺结论表 / 日志与闸门数不等 / 打包三件套不齐 / 批次目录已存在非空）全部在写入之前拒绝。
  **为什么必须搬出来**：`build-all.ps1` ⓪ 步每次编译清空 `target/`（第十二批定的规矩），
  不搬则「本轮 32 帧 fails=0」只剩一句口头结论——A.33「说不清的红」的时间维度版本。
  **fixture 与实现共谋的错**：首次真跑红在「zip 当目录内文件找」（真实落点是 `crabpad-vline`
  的**同级** `crabpad-vline.zip`），而测试 fixture 把 zip 摆在同一个错位置，于是「缺 zip 必须拒」
  对着一个从不存在的路径空过——单测永远抓不住这类错，只有真跑会。修正后三件套逐个缺一次，
  并断言「拒绝时必须还没有写出批次目录」。
- **环境事实两条（不是缺陷，但会让判据说谎）**：① 沙箱里**新构建的 exe 只能写 `target/`**：
  `crabpad-tools styles` 写 `crates/crabpad-runtime/src/vline/native-styles.tbl` 被拒（os error 5），
  `archive-evidence` 写入 Git 忽略的 `.tmp/test-evidence/`（同一进程级写过滤；git-bash 的 `cp`
  进得去）——`-SkipStyles` 跳过等于默认「在场版本仍是当前 CSS 的产物」，须用 scratch-root
  复算 + `cmp` 证明；归档的跑法见 AGENTS「agent 沙箱里新构建的 exe 只能写 `target/`」条
  （临时根 + 目录 junction + `--root`，搬完按 `checksums.txt` 逐文件复核；收 junction 用
  `cmd /c rmdir`，`rm -rf` 会跟随它删进真实 `target/`）。**工具本身一条都没改**：直跑打
  89 条「拒绝访问」并 exit=1 是正确行为，为跑通而静默它就是把 fail-closed 拆了；② `Start-Process` 冷启动 release GUI
  子程实测 **21.7 s**（杀软扫新写入的 16MB exe；同目录 console exe 1.3 s）——活窗冒烟在这种机器上
  慢是环境使然，但 `-WaitSec` 太短会把「还没建窗」读成「建窗失败」，收口按 12s 跑。
- **`tools/` 现状**：`.py` 只剩 `check-coverage-tools.py`（它要在 crate 之外真起 release 工具壳做
  行为探针，`cargo test --lib` 不能依赖自己尚未构建的兄弟 bin）；`.cjs` 剩 `build-ui`/`verify` +
  三个 `probe-*`（R2/R3/R4 证据链）；`.ps1` 剩构建/打包/活窗/窗样式探针（桶 B/C，待用户裁决）。
- **验收**：`cargo test --offline --release --lib` **532 passed / 0 failed / 1 ignored**
  （468→532 = 本批 `src/tools/` 六模块新增 64 条单测）；`node tools/verify.cjs` **14 项 / 失败 0**
  （app-full `帧=32 fails=0`、vline `verdict=2/2`、ui `ALL PASS`）；`node --test tools/tests/*.test.cjs`
  **7/7**；`tools/smoke-window.ps1 -Suite all -WaitSec 12` 六例 PASS；包 38,402,933 B（36.6 MiB）
  + zip 19,589,039 B（18.7 MiB，清单 buildId `10f6a72+2026-10-23T02-37-47-945Z` / 25 项资产），包内 `crabpad.exe`
  与被测二进制逐字节相同（MD5 `cf1f9c55ea325af16e361cd274320403`）。归档已落
  历史批次曾生成 90 个文件（`verdict.txt` + `logs/` 14 份 + 三套截图 +
  单测/活窗日志 + `batch15-context/` + `package.txt` + `checksums.txt` 89 条），复制进 `docs/`
  后逐文件复核 sha256 与 size 无一条不符。执行记录：
  `2026-10-21-native-fidelity-hotfix-and-packaging-design.md` §26。

### A.36 —— 原生插件体系（发现/校验/执行/打包，已完成 2026-10-23）

**起因（用户指示）**：「请完成新架构插件的研发」+「code 插件不要笼统为一个要细分 java rust 这些」。
新架构此前只有 A.10 的空清单回包与 A.20 的管理臂，插件**发现/装载/main.js 执行**均缺位；
系统插件树仍是 WebView2 时代内嵌 ASSETS，融合后没有对应物。

**决策**：插件 JS 复用 chrome 的 QuickJS runtime（决策②的例外仅限插件，用户已拍板）；
宿主只开放一个只读资源通道 `__crabpadPluginAsset(url)`，不新增桥命令（命令面保持 75/75）。

**落地**：

1. `src/plugins.rs`（新模块）：系统插件根 `exe\plugins\`（开发态回退 `ui/public/plugins`）+
   用户插件根 `<data_root>\plugins\`；清单校验逐条移植老 `plugins.rs`（id/name/version/
   engines/entry/languages/fileIcons/commands/previewers/themes 及数量上限）；
   `PLUGIN_API_VERSION = "1.0"` 单独定常量（crate semver 0.1.0 不能拿来比清单 `^1.0`）；
   语言映射与前端 `registry.ts::mergeStaticContributions` 同语义（ext 先到先得、语言显示名
   先到先得、共享语言 monarch 允许后到插件补齐）；`read_asset` 只认
   `app.local/plugins/<id>/<rel>`，canonicalize 前缀校验 + 8MB 上限（拒 `..`/`%`/`\`/`:`）。
2. `appshell.rs` 接线：`plugins: OnceCell<Rc<PluginRegistry>>`（映射冻结在启动期 =
   「启用/禁用重启生效」同老语义）；`make_surface`/大文件窗口取 monarch、`push_state` 取语言
   显示名、`pluginList` 回真实清单（16 个系统插件）；chrome 装载后注入资源读取器。
3. 执行面：`editor-shim.js` 的 `<script>` 桩改为经 `__crabpadPluginAsset` 取源码 + **间接 eval**
   （`(0, eval)`，UMD 顶层 `this` = window、声明落全局），回调 `onload`/`onerror`；`fetch` 桩
   返回 `{ok,status,text(),json()}`（主题 JSON 用）；同时修复假 URL 拼接缺前导 `/` 的既有缺陷
   （`https://app.localplugins/` → 全部插件资源取不到）。
4. 插件拆分：`crabpad-lang-code` → `crabpad-lang-{cpp,java,python,rust,go,csharp,php,lua}`；
   原 `code` 的 toml/cfg/conf、psm1、bash/zsh、xaml/csproj/vcxproj 等扩展名分别并入
   config/shell/xml 清单；系统插件 9 → **16**，`SYSTEM_PLUGIN_IDS` 与目录树由单测锁死
   （`system_plugin_ids_match_bundled_plugins`）。
5. 打包：`package-app.ps1` 由「摊平 `lang\*.monarch.json`」改为整目录拷 `plugins\<id>\`
   （旧摊平布局在新解析器下会让随包语言全部失配，且开发机回退会掩盖问题）；缺源目录/
   缺 `plugin.json`/id 与目录名不符即中止；清单改为 UTF-8 读取（PS 5.1 缺省 ANSI 会把中文
   清单解坏，实测 `crabpad-lang-config` 直接抛 `ConvertFrom-Json`）。

**判据与证据**：

- `cargo test --offline --release --lib` **544 passed / 0 failed / 1 ignored**（532 → 544 = 12 条
  `src/plugins.rs` 单测：清单校验/不安全路径/类型错误/用户插件不顶替系统/共享语言 monarch/
  资产 URL 越界/系统清单全量校验）。
- `node tools/verify.cjs` **14 项 / 失败 0**（`--shot-app-full` 32 帧 fails=0、`--shot-vline` 2/2、
  `--shot-ui` ALL PASS）；`smoke-window.ps1 -Suite all -WaitSec 12` **6/6 PASS**。
- 执行面实测：`CRABPAD_DIAG_PLUGINS=1` 下 `--shot-app-full` 打印 5 条
  `asset …/main.js → N bytes`（json/markdown/sql/svg/xml 五个动态插件入口被读取并执行）；
  **打包版 exe**（`target/dist-app-plugins/crabpad-vline`）同样 5 条且 `fails=0`，证明
  `exe\plugins\` 解析生效而非开发态回退。
- 设置面板插件列表从空态变为 16 项，内容高度超过一屏：`settings-scrolled` 档的单次滚轮
  （-60 行 ≈ 3600px）不够到 4434px，改为按 `chrome_scroll_ranges` 连续投轮至 max（上限 32 次）
  ——判据仍是「真实 wheel 路由把偏移送到内容底」，未放宽。

**边界如实**：`PreviewPane` 仍是桩，插件 `previewers` 的渲染函数虽已注册但消费端未落地；
插件代码按完全信任模型执行（等同用户安装的程序）；插件 `enabled` 变更对语言映射仍要重启生效
（与老架构一致）；`file:` 形态插件图标在开发态缺 `ui/public` 候选根（当前 16 个插件全用内建
glyph，不触发）。

### A.37 —— webref 跨引擎保真对照：native-ui 展示 = web 端（已完成 2026-10-31）

**诉求**：用户「继续深化改造，保证 native-ui 的展示不变样，与 web 端保持一致」。
naive 集成（② 系列）落地后，V 线渲染 naive 组件的保真只有「自身截图回归」没有
「与 web 端对照」的判据——本批补上这一层：**同一个不变量集施加在 V 线截图与
Edge headless 截图（渲染同一份 ui/src 组件源）两侧**，两侧都过才算「与 web 一致」。

**工具链**（全部入库）：

- `tools/lib/ui-build-plugins.cjs` —— build-ui.cjs 的 SFC 编译链 / naive ESM 解析 /
  运行时闸门插件**原样迁出**为共享库（webref 构建复用；五档产物逐字节同量级）。
- `tools/webref/entries/` —— web 孪生四场景（mbox/banner/about/fileicon）+ harness：
  与 `ui/native/entries/ui.js` 的场景协议逐点镜像（同组件、同 props、同动作序列、
  同 NoopTransition），跑在真浏览器（runtime-dom + naive cssr 运行时样式）上；
  场景契约差异三处且都有注释：dataset.theme='dark'（对应 frame_vline 硬编码
  ThemeKind::Dark）、无动画、桥命令可选链短路。
- `tools/build-webref.cjs` —— 四场景打包到 `target/webref/`（iife + 真 vue +
  真 cssr；**不**走 platform 别名；反向闸门：引 naive 却缺 runtime-dom = 配置错误）。
- `tools/check-webref.cjs` —— 对照器：零依赖 PNG 解码（Node zlib + 反滤波，色型
  2/6 双支持）+ Edge headless 截图（gen-icon.py 同一套防坑旗标）+ 双侧同一不变量集
  + 几何逐轴 parity；缺 exe/缺 Edge/缺帧照记 FAIL。已接入 verify.cjs 第 17 档。

**不变量集（值全部来自 CSS/主题常量，不从任一侧截图抄阈值）**：
danger 色块 #d03050±14 ≥300px（naive errorColor）；卡片/弹窗盒 #252528±3 的
bbox（mbox 宽=400、about 宽=460，CSS 固定宽）；遮罩压暗（0.36 黑罩叠
--chrome #1e1e20，采样点 (5,5)）；横幅底色 #fff3cd±10 ≥20000px + 贴顶带；
FileIcon 蓝/灰 glyph 判据（与 scene_fileicon 同谓词）；about 数字表格亮文字带。
**几何 parity**：x/y/w ≤12px（CSS 驱动轴）；h ≤24px（内容驱动轴——文字行高随
光栅器差，是「不做逐像素 diff」边界在几何上的落实）。

**终态数字**（10 条不变量 / 双侧 20 次断言全过）：

| 帧 | 不变量 | native（V 线） | web（Edge） |
|---|---|---|---|
| mbox#1 | danger 色块 | 1753 px | 1674 px |
| mbox#1 | 卡片盒 | (280,78,400×132) | (280,78,400×142) |
| mbox#1 | 遮罩采样 | rgb(19,19,20) | rgb(19,19,20) |
| banner#0 | 横幅盒 | (0,0,960×46) | (0,0,960×46) |
| about#2 | 弹窗盒 | (251,78,458×339) | (250,79,460×359) |
| fileicon#0 | TS 蓝 glyph | 70 px | 70 px |
| fileicon#1 | 灰 glyph | 55 px | 52 px |

**三血训（调试 web 孪生空屏所得）**：

1. 孪生侧 `h()` 拿到**字符串**组件名 → Vue 当未知自定义元素静默渲染成
   `<recoverybanner></recoverybanner>`（生产构建无 warn、无异常、画面纯背景）——
   组件表必须映射到组件对象。取证手法：把 `#app.innerHTML` 画进画面横幅再截图看图。
2. Vue 生产构建把渲染错误经 `app.config.errorHandler` 吞进 console（headless 里
   console 无人听，window.onerror 也收不到）⇒ 孪生必须挂 errorHandler/warnHandler
   把错误画进画面。
3. webref 页面**不得**覆盖 body background：native 场景的可见底是 body 的 CSS
   背景（--chrome，dark #1e1e20），模板写死清屏色 #101617 会抢级联——遮罩不变量
   当场假红（0.36 黑罩叠 #101617=(10,14,14) ≠ native 的叠 --chrome=(19,19,20)）。
   归因靠混合算术反推（见 A.26「判据必须有归因」精神）。

**顺手收口**：`tools/port-fns.py` 补 UTF-8 输出守卫（②-d 把它挪进 tools/ 时
口径锁断言 B 抓到的真遗漏，口径锁因此回绿）。

**边界如实**：对照面 = 四个自包含组件场景的 5 帧；菜单下拉/整壳 chrome 不在
webref 内（需完整宿主桥环境，浏览器孪生成本另计）；文字字形光栅跨引擎必然
不同（cosmic-text vs DirectWrite），判据取色块/容器几何/文字亮像素带，不做逐像素 diff；
Edge headless 依赖本机 Edge（gen-icon.py 同依赖）。

**判据与证据**：`node tools/check-webref.cjs` 10/10 PASS；`node tools/verify.cjs`
**17 项 / 失败 0**；`cargo test --offline --release --lib` 617 passed / 0 failed /
1 ignored；`ui` 侧 vue-tsc 干净 + `npm test` 92 passed。

### A.38 —— AppSelect 迁 naive NSelect（薄壳推翻，用户拍板 2026-10-31）

**决策**：用户推翻 3d3e304 的「按设计保留 AppInput/AppSelect 薄壳」——下拉全部
迁 naive NSelect。AppInput（IME 契约）**不在本批范围**，保持薄壳。

**迁移面**：

- 消费者 ×8：SettingsDialog（fontFamily/cjkFontFamily/uiFontFamily/locale）、
  FindPanel（每条件行 connector/rule，`:value` + `@update:value` 受控用法）、
  MeetingSettingsDialog（asrFormat/asrLang）。选项源本来就是 `{value,label}[]`
  （naive options 原生形状）；i18n 标签改 computed 重算。
- 删除 `components/AppSelect.vue` 薄壳 + `.app-select*` 样式族；
  `.n-select.ai-grow` 保留布局壳语义（调用方类经 Vue fallthrough 落 naive 根）。
- `ui/tests/app-select.test.mjs` 守卫翻转：全仓**禁止**原生 `<select>` +
  三消费面必须走 native 出口（v-model:value / :options / @update:value 通道）。
- M3.2 遗产处置：`selectInfo` 探针 / `open_picker` / `Overlay::Picker` /
  `selectPick` 桥命令**保留未达**（桥面 75/75 不动，AGENTS 规则 3）。

**pick 三帧改口（naive 全链路）**：帧 16 点 `.n-base-selection`（press_chain
全链：handleMouseDown 焦点态 + handleTriggerClick openMenu）→ 帧 17 选
`.n-base-select-option` 行（带 `--selected` 类的行跳过，option_label 归一 ✓
勾选格）→ on-select → `on-update:value` → v-model:value → 树。帧序要害：
**行选择必须在帧 17**（菜单内容走 VVirtualList，选项行要等 compose 收敛环
喂了 ResizeObserver 才进树——tap 后立即查 = 永远 0 行）。

**两处引擎/适配层修复（naive 集成后首次真实页面暴露）**：

1. **假 DOM 文本/注释锚点缺 `nextElementSibling`**（renderer-ops.js）：生产
   Vue 的 Fragment 锚 = 空文本节点；vueuc `VResizeObserver`（slot-only 组件）
   的 `$el` 就是锚本身，观察目标 = `$el.nextElementSibling`。缺键 → `undefined
   !== null` 恒真 → `registerHandler(undefined, cb)` → 回调永不触发 →
   VVirtualList 量不到容器高 → **菜单永久 0 行**（白面板、选项整片缺席、
   diag 干净——三无症状）。取证链：shot_assert FAIL 归因（menu_text 空 +
   无 n-empty）→ CRABPAD_OPS_DIAG 转储 ops 流（结构 ops 全在、class/text
   patch 缺）→ 读 VResizeObserver 源定位锚点解析。
2. **「菜单收起」语义 = v-show**：naive SelectMenu 带 `withDirectives([[vShow]])`，
   选后 `display:none` **元素仍在树上**（与真浏览器逐字节同语义）。断言从
   「节点消失」改为「节点缺失或 `style.display == none`」——查节点在不在会把
   关得好的一帧读成假红（实测：画面已无菜单、树里还有）。

**MenuBar 存量类型错修复**（顺手）：3d3e304 起 `vue-tsc` 对 MenuBar 四处一直红
（本地 `DropdownOption` 与 naive 联合的可选判别式 `type?: 'divider'` 证不了
分支归属 + 回调参数逆变）——此前批次把链式命令的 npm test 退出码误读成 tsc
干净。修法：props 侧按 naive 的 `DropdownMixedOption`/`OnUpdateValueImpl`
收口、回调内窄化回本地形状，options 计算处显式收窄一处（运行时 naive 按
字段判定，形状实兼容）。

**webref 第 5 场景 `select`**：NaiveSelect 包装（dark Provider + 固定 options，
与 ui.js 逐字节同构）——新增 pred `bright`（dark 主题亮字）与 `predBbox`
不变量种类；终态 native 标签 bbox (73,71,58×11) vs web (73,72,58×11)，
parity Δ(0,1,0,0)。check-webref 的 stage 诊断横幅改深底暗字（白条曾把
bright 计数顶到 68k 污染不变量——诊断输出不得污染判据）。

**终态数字**：cargo test --lib 617/0/1；ui 91 passed + vue-tsc 干净；
verify 17/17（shot-app-full 46 帧 fails=0 含 pick 三帧 naive 链路、shot-ui
五场景 ALL PASS、webref 12 条不变量双侧全过）；smoke-window 六例 PASS。

### A.39 —— 菜单 naive 化收口：主题接线 + em 域修正 + svg 回退（2026-10-31）

**诉求**：用户报「菜单文字布局怪、二级菜单『〉』难看，菜单完整用 native-ui 了吗」。
分析结论：结构已是 NDropdown（37 条规则在效），三个缺口 = ① naive 主题从未接线
（`useNaiveTheme` 写好了 Provider 绑定但全仓没人挂它 → 暗色壳白面板）；② 子菜单
箭头 SVG 尺寸失控；③ 行内 label 是手写列（by design，快捷键/删记录 ✕）。

**修复一：naive 主题接线**。App.vue 挂 `<AppConfigProvider abstract :theme="naiveTheme">`
（abstract 零包装元素，V 线树形不变；green 走 light 的既定口径不变）。
**harness 侧缺口**：帧 11-13 的主题帧走**宿主 settings_put 直写**（真实落盘/应用链），
前端 store 不感知 ⇒ naiveTheme 的 watchEffect 永远等不到播种（真实对话框保存经
store.$patch 走到）。补 `probeStore('{"op":"setTheme","theme":…}')` 探针（crabpad.js，
与真实路径同语义），帧 11-13 双写。**调试插曲**：探针初版引用了声明之前的
`settings` ⇒ QuickJS TDZ「n is not initialized」——回包直接可见，一挪即好。

**修复二（真引擎缺陷）：em 尺寸的量纲域混乱**。A.30 之后 `inherited_font_size`
走**物理域**（根 = --ui-font-size × dpi；父级字号 = scale_all 后的值），而
`resolve_em` 的结果还要再过一次 `scale_all` ⇒「节点无自身 font-size 时」的
`width:1em`（naive 图标 svg）被 dpi 放大**两次**（实测 200% 屏箭头盒 33 逻辑 px，
应 16；文字未坏是因为字号链在 scale_all **之后**经 `font_size = inherited` 落地）。
修法：`resolve_em(inherited, scale)` —— 两个分支的基准先除回逻辑域，font-size
分支同改（父级字号的逻辑值）。取证链：像素量墨迹（20 逻辑 px ≈ 0.606 × 33 盒）→
svg_diag18（箭头父级 = n-icon ⇒ `n-icon>svg{width:1em}` 命中）→ 读 Dropdown.mjs
（--n-option-icon-size=16px）→ 对账 2× → 读 resolve_em/scale_all/inherited 链。

**修复三：无尺寸 svg 的浏览器回退**。naive 图标 SVG 只有 viewBox 无宽高属性
（Chrome/Edge 解析为 viewBox 量级小盒再由 flex 收缩，Edge 实测对照）；V 线尺寸链
只认 width/height 属性 ⇒ 盒被拉到行高。`resolve_node_family` 的 svg 分支补：
无属性且 CSS 未给尺寸时按 viewBox 像素落盒（img 不需要，已有内禀链）。
单测 ×3：viewBox 落盒 / 属性胜回退 / 解析拒绝。

**终态观感**（帧表目检）：暗色菜单面板与壳一体、子菜单小箭头右对齐不压线、
二级 chip 干净；46 帧 fails=0（连跑两轮）。
**回归**：cargo test --lib 620/0/1（+3 svg 单测）；ui 91 + vue-tsc 干净；
verify 17/17；smoke-window 6/6。

**追加（同批，用户报「菜单的悬浮阴影还没看到」）**：像素实测阴影**在画**——
面板右缘外 22→30（bg）的渐变 = naive 多层 popover 阴影生效，但黑影叠近黑底弱到
不可见（~3% 压暗）；且 `.n-base-select-menu` 族**一条 box-shadow 声明都没有**。
修法：作者层用应用自己的悬浮设计令牌统一两族——styles.css 加
`.n-dropdown-menu, .n-base-select-menu { box-shadow: var(--shadow-menu) }`
（dark 0 8px 24px rgba(0,0,0,.5) / light .14，与查找面板同 elevation）。
像素复测：边缘压暗 50%（15 vs bg 30）、扩散 ~20 逻辑 px，悬浮感肉眼可见。
帧表 46 帧 fails=0 不回退。

**追加二（同批，用户复测「阴影还是不对」+「主题要与 nativeui 一起切换」）**：
新写 `tools/probe-menu-live.ps1`（活窗诊断工具，入库）——启动真实 exe → 分步移入
产生真实 mousemove 流 → 点击「文件」标题 → BitBlt 桌面真值抓窗 → 双时刻抓拍 →
WM_CLOSE 收尾（血训：Get-CrabPadWindow 返回 IntPtr、Send-WmClose 收 -Hwnd 非 PID、
finally 里的 throw 会吞真实错误、PS5.1 中文要 BOM）。两 findings：
① **用户真实环境是 light 主题**（此前所有暗色帧参照都偏了）——`--shadow-menu`
的 light 值（0 8px 24px α0.14）在白面板叠浅灰底上不可见；② 合成单击有
「悬停开+点击收」竞态（分步移入+先等 350ms 再单击解决）。
修法：light/green 的 `--shadow-menu` 改三层「1px 定义环 + 2px 贴合 + 24px 悬浮」
（dark 保持已验证的单层 0.5 不动）；活窗复测 light 阴影清晰可见（1px 环 +
柔投影贴圆角）。
**主题联动确认**：视图菜单 → setTheme → store → watchEffect → naiveTheme →
Provider 全链已通（帧 13→18-24 暗、37→38 明即端到端证据）；设置对话框的
「编辑即预览」watch 不含 theme（主题只在视图菜单），无第二缺口；overlay 弹窗
都在 chrome 树内（crabpad.js 无 mountOverlay 面），无第三缺口。

### A.40 —— naive-ui 样式面系统审计 + 悬停/光标两项收口（2026-10-31）

**诉求**：用户「希望你自己发现 native-ui 还有哪些样式没调好，不是我一条条报」。
新工具 `tools/audit-naive-styles.cjs`（入库，零依赖）：把 native-naive.tbl 的
830 条规则按七维全量分类——A 属性消费 / B 伪元素 / C 媒体 / D !important /
E 变量闭环 / F 组合符 / G 值形态。

**审计结论（修复前基线）**：

- **A**：「登记不消费」清单里被 naive 实际使用的有 transition×158（无动画
  时间轴，by design）、outline×20（focus 环走 box-shadow，无碍）、
  user-select×13（无文本选择，无碍）、word-break×9、**cursor（本轮转出）**、
  animation×2（loading 旋转不动，轻微）、text-decoration×2（link 下划线，轻微）。
- **B**：伪元素 ::before/::after 共 13 组件面；**在用组件族 = dropdown×4 与
  select-menu×4**（选项 hover/选中底色的胶囊容器与状态着色）——其余（tabs/
  badge/date-picker/tree…）均未消费组件，缓办。
- **C/D**：@media 2 块（打印视图，本就直写）、!important×3（编译期剥除，无碍）。
- **E**：`--n-merged-*` ×7 = data-table 的运行期合并变量（AppTable 未被任何
  .vue 消费，缓办）。**工具血训**：定义集正则须同时匹配字面量键与成员赋值
  （`"--x":` 与 `"--x"] =`），且捕获组含 `--` 前缀——前缀不归一会假报全量缺失。
- **F**：组合符 a(21)/c(215)/d(785)/s(3) 全在 parse_chain 支持集内，无缺口。
- **G**：sticky/gradient 仅在未消费组件；**ellipsis 在用**（select 选项，
  引擎 TextOverflowKind 已消费，省略号字符未绘制 = 长标签截断，轻微）。

**修复一（悬停高亮）**：naive 的选项 hover/选中底色画在 **::before 胶囊**
（提取期整类剔除）⇒ `--pending/--selected` 类挂上后底色无从渲染。作者层
按组件族补全状态：dropdown `-pending→--n-option-color-hover` /
`-active→--n-option-color-active`；select-menu `-pending→--n-option-color-pending`
（**变量名与 dropdown 不同**，首版误用 -hover）/`-selected→-active`/
组合态 `-active-pending`。闸门两层：类闸（menu_real idx=0 断言
`--pending` 在场）+ **像素闸**（menu_hover_pixel：hovered 行中心 vs 第二行
中心任一通道差 ≥3）。

**修复二（悬浮小手）**：CSS `cursor` 此前在「登记不消费」清单——naive 交互面
大量 `cursor: pointer` 全部塌成默认箭头。全链打通：`CursorKind` 枚举 +
`Style.cursor` 字段 + apply 解析（pointer/text/其余→Default）+ VLayout
`cursors` 映射（显式声明收集）+ 活窗 refresh_hover **沿祖先取最近声明** →
winit `set_cursor`（os_cursor 去重防抖）。单测：cursor_parses_to_kind +
unknown_key_ignored 改判（cursor 转出后 animation/transition 仍应全弃）。

**活窗证据**（tools/probe-menu-live.ps1 抓真值）：新建行悬停底色清晰可见 +
面板悬浮阴影同框；光标形状为 OS 级（截图不可见，由解析单测 + 映射链保证）。
**环境血训**：用户真实环境是 light 主题——一切观感调参照必须先确认用户的
主题/环境，暗色帧参照会系统性偏航。

**终态**：cargo test --lib 620/0/1（+cursor 解析测试）；ui 91 + vue-tsc 干净；
verify 17/17（含 menu_hover_pixel 新闸）；smoke 6/6。审计剩余登记：
transition/animation（动画面，by design）、::before 其余（未消费组件）、
--n-merged-*（data-table 未消费）、ellipsis 字符（轻微）——均记台账缓办。

**追加三（用户「文字不在阴影中间、不居中」）**：量测坐实——菜单行盒 34 逻辑 px，
但文字墨迹中心比行中心**高 6.5 逻辑 px**（偏上，非居中）。根因：**CSS
`line-height` 是继承属性，而引擎只在「本节点有声明」时用它**——naive 把
`line-height: var(--n-option-height)` 声明在选项行（`.n-dropdown-option-body`）
上，文字实际由**孙级文本叶**绘制，文本叶自身无声明 ⇒ 测量与绘制双双退回
`字号×1.4`（13×1.4=18.2），叶高 18 顶在行首而非占满 34。
修法：`Tree::inherited_line_height(id)`（沿祖先取最近显式声明，CSS 继承语义）
+ 布局测量闭包与 paint 文本分支同口径调用（测量/绘制必须同源）。
复测：墨迹中心 vs 行盒中心偏差 **0.5 物理 px**（原 13）。四帧目检：文字垂直居中、
快捷键列同步居中。
**工具血训（本次踩到）**：`menu_hover_pixel` 像素闸首版把 `AbsRect`（**已是
物理 px**）又乘了一次 dpi，采样点跑到面板外 ⇒ 好帧读成「底色没变」假红。
凡是「rect → 像素坐标」一律不再乘 dpi，只在「逻辑值 → 物理」时才乘。

### A.40 会议模式下菜单被遮住（提升层语义修正 + 绘制区间判据）2026-11-03

**用户报障**：「打开会议模式 再点击菜单 菜单被遮住了」。

**先纠正一个前提**：会议模式**不是路由**——`App.vue` 里是
`<MeetingMode v-if="ui.meetingModeVisible">`，组件根 `.meeting-mode`
（`position:absolute; inset:0; z-index:30`）铺在 `.editor-area` 上，是**覆盖层**。
所以菜单与它是**两棵子树的层叠竞争**，不是同一页内的元素遮挡。

**根因（引擎级，非样式）**：`paint` 的提升层是**排空式批次**——单轮内按 `(z, seq)`
排序，新摘出的项留到下一轮。真实节点 z 值：

- `.meeting-mode` **z=30**（会议层）
- `.meeting-home` **z=30**（会议层**子节点**，同为 30）
- `.v-binder-follower-container` **z=2024**（菜单壳）

第一轮画 `[meeting-mode(30), 菜单壳(2024)]`；walk(meeting-mode) 时把子节点
`meeting-home(30)` 摘进**第二轮**批次 ⇒ 它在菜单之后才画，整片盖住菜单
（绘制区间实证：菜单 `[694,702)`、会议首页 `[766,802)`；像素实证：面板 rect 内
墨迹 2181→修复后 11480）。

**修法**：`walk` 增加 `in_raised`——**已进入提升层的子树，其后代的 z-index 只在
本子树内部排序（layer=3，z 升序），不逃逸到全局层级** = CSS stacking context 语义。
批处理入口一律 `in_raised=true`。单测锁
`nested_z_inside_raised_subtree_does_not_escape_to_global`（红样：`menu #1 ≤ home #2`）。

**判据（本批新增，可复用）**：`paint_with_form_traced` 回填
`PaintRanges = Vec<(node_id, start, end)>`——回答「谁盖住了谁」必须用**节点身份**，
不能按 rect 反查：同帧 `.meeting-mode` 与 `.meeting-home` 的 rect **完全相同**
（本轮按 rect 猜，把结论带偏过一次）。`trace_range_of` 取节点最后一次落笔区间。
新帧 `app-meeting-menu`（帧 46）= 关掉会议设置弹窗（模态遮罩会挡住点击，那是弹窗语义）
→ 点真实文件菜单 → 断言「面板 start ≥ raised_from **且** > 会议内容 start」+
像素墨迹 ≥300 旁证。

**假绿血训**：首版判据是「面板中心单点比色 = --surface」，而 light 主题下会议首页
与 naive 面板**都是 #ffffff** ⇒ 面板被整片盖掉时仍判绿，截图目视才发现「菜单根本没画」。
**单点比色无法证明"内容可见"**——要找"只有在内容画出来时才存在"的量（墨迹/字形像素）。

**红/绿双样**：把 `if !in_raised && stacks_above` 退回 `if stacks_above` 重跑，
新帧即红并自带归因（`菜单 start=694 ≤ 会议内容 start=766`），恢复后绿。

**终态**：cargo test --lib **622/0/1**；ui 91 + vue-tsc 干净；verify **17/17**
（shot-app-full **47 帧 fails=0**）；smoke-window **6/6**。

### A.41 层叠从「单层近似」升级为 stacking context 树 2026-11-03

**动机**：A.40 用 `in_raised`（已提升子树内部不逃逸）修掉了会议模式菜单遮挡，但那是
单层提升模型上的补丁。单层模型有两处结构性错误：

1. **只有「提升」没有「容纳」**：任何 `z>0` 的节点都被摘到全局顶层，其 z 与**整棵树**
   比较。CSS 里 z-index 只在所属上下文内比较——`z-index:0`+定位、`opacity<1`、
   `transform` 都会建上下文，其后代的高 z 必须被围住。
2. **绘制与命中各写一套**：命中侧 `raised_topmost` 用「最外层根沿子树传播」的独立
   口径，与绘制侧的批次排序是两份实现，迟早分叉（历史血训同理）。

**新模型**（`crates/crabpad-runtime/src/vline/paint.rs`）：

- `creates_stacking_context(node)`：`z-index` 已声明且（非 0 **或** 已定位）／
  `opacity < 1`／有 `transform`。根节点恒为上下文。`z-index:auto` 解析为 `None` 不建上下文。
- `frame_contexts(tree, frame_id)`：一个 frame **直接拥有**的子上下文（DFS 遇到第一个
  上下文即收下、不再深入），`seq` = 文档序。**绘制与命中都只调这一个函数**。
- `paint_frame`：先画本 frame 的常规流（`walk_flow` 跳过**正 z** 子上下文），
  再按 `(z, seq)` 递归画正 z 子上下文。根 frame 的常规流结束时登记 `raised_from`
  （`split_raised` 的浮层分界）。
- `flow_children(tree, node, skip)`：frame 内非上下文子节点的绘制顺序（负 z <
  常规流 < 绝对定位，同层树序）。命中取其**逆序**。
- 命中侧 `hit_test`/`hit_test_deep`：每个 frame 先试正 z 子上下文（z 降序），
  再走常规流逆序；非正 z 的上下文原位递归成新 frame。`raised_topmost` 删除。

**两条实测踩出来的语义**（都有单测锁）：

1. **建上下文 ≠ 提升**。`opacity:0.5` 的普通元素只「围住后代」，自己仍按常规流位置
   绘制。首版把内联上下文也延后到浮层层，`split_raised` 的 base 层直接空掉
   （`split_raised_remaps_image_indices` 抓到：`base.images.len()==0`）。
   修法 = `paint_frame` 只延后 `z > 0`；非正 z 上下文由 `walk_inner` 原位调
   `paint_frame`（围住后代，但位置不变）。
2. **路径累积不能含自身**。`frame_path_state` 给被摘出的上下文算 ancestors 的
   opacity/clip 时，若把上下文自己也乘进去，`walk` 里再乘一次 ⇒ **透明度被平方**
   （`native_paint_consumes_border_radius_and_opacity` 实测：0.5 画成 0.25）。
   修法 = `chain.iter().rev().take(chain.len()-1)`（去掉末尾的 ctx），
   `frame_path_pe_none` 同口径。

**红/绿双样**：先写三条单测 `z_zero_positioned_*` / `opacity_*` / `transform_*`
（场景：容器内 z=5000 vs 外层浮层 z=2024），旧实现三条全红
（`内部 z=5000 逃逸出了容器`），新实现全绿。

**夹具血训**：测试 ops 必须 **create → insert → 样式**。反序（insert 在 create 之前）
时 `Op::Create` 重建节点会清掉 `parent`，而 `frame_path_state` 依赖父链——症状是
「透明度/裁剪路径算不全」，不是编译错。生产 JS op 流本就是 create 在前，故只影响夹具。

**绘制与命中同源验证**：三条新单测同时断言 `hit_test_deep` 的落点（重叠区必须命中
外层浮层子树）；`layout.rs` 的 `zero_size_raised_shell_still_hits_overlay_child` 等
既有命中单测全绿。

**已知边界**（登记，勿当已完成）：`isolation`/`filter`/`clip-path`/`mix-blend-mode`
未纳入建上下文判据；`position: sticky` 无 `PositionKind` 变体；负 z 上下文与正 z
同组在常规流之后绘制（CSS 要求负 z 在常规流内容之下）——本项目两份样式源均无
负 z-index，故按可读性优先。

**终态**：cargo test --lib **625/0/1**（vline 155）；ui 91 + vue-tsc 干净；
verify **17/17**（shot-app-full **47 帧 fails=0**，含 A.40 的 meeting-menu 帧）；
smoke-window **6/6**。

**A.41 追补（性能修正）**：首版 `frame_contexts` 在 `paint_frame` 里**每次现算**——
先 DFS 一遍收集子上下文、再由 `walk` 遍历一遍，根 frame 等于把整棵树走两趟，上下文
嵌套几层再乘几趟。实测闸门耗时 shot-app-full **9.9s → 22.8s**（2.3×），shot-ui
2.2→3.3s，webref 8.7→13.2s。修法 = **布局期一次遍历**建好「frame → 直接子上下文」
表（`paint::build_frame_contexts`，按 `(z, 文档序)` 预排序）缓存进
`VLayout::frame_ctx`，绘制与命中都查这份（`paint::contexts_of`），单趟完成。
复测：shot-app-full **10.7s**、shot-ui 2.4s、webref 7.4s —— 相对重构前 +8%（多出的
就是那一次布局期遍历），webref 反而更快。
**教训**：递归结构里「每层再扫一遍子树」是隐蔽的 O(深度×节点数)；共享表要放在
同时被绘制与命中消费的**布局产物**里，而不是各调用点现算。

### A.42 层叠诊断 devtool：`crabpad-tools stacking-report` 2026-11-03

**动机**：层叠缺陷在像素上只表现为「东西不见了」，而 rect 反查会歧义（同帧多层全屏
底色矩形完全相同——A.40 排查时按 rect 猜把结论带偏过一次）。唯一可靠的身份是
**节点 id + 绘制区间**，这两个只有引擎内部有。脚手架方向下，这是组件开发者最省
时间的一环（「这个元素被谁盖住 / 它属于哪个上下文 / 点下去会命中谁」）。

**为什么是 tools 子命令而不是主 exe 的 flag**：主 exe `windows_subsystem = "windows"`，
stdout 不挂控制台——判据写进去等于静默（`src/bin/crabpad-tools.rs` 头注释同因）。

**实现**（`src/tools/stacking.rs`，复用 `check::bundle_path`/`guard` 与 `VlineHost`）：

- `--bundle/--theme/--dpi/--width/--height`：装载真实 bundle 后按同一套
  `resolve_native_styles_scaled_vars_state` + `VLayout::build_with_font` 建树。
- `--probe name[:arg]`：先调一个 `VLINE` 探针（如 `probeMeeting:open`）。
- `--tap <class>`：按类名找到节点、发 **mousedown + click**（菜单标题的展开挂在
  `@mousedown`，只发 click 树不动——本轮实测踩到），再 settle 重解析。
- 报告三段：① 概要（节点/上下文/frame/绘制项/`raised_from`）；② **上下文树**
  （缩进 + z + class + rect，标 `[浮层]`（z>0 延后绘制）或 `[内联]`（opacity/
  transform/z:0 建上下文但原位绘制））；③ 目标报告 = frame 链 + 绘制区间 +
  **后画且严格相交**的节点清单 + 中心点 `hit_test_deep` 归属。

**判据口径**（纯函数，`#[cfg(test)]` 覆盖三条）：遮挡候选用**绘制区间**而不是 z
（区间是实际落笔顺序，跨 frame 也成立；拿 z 跨 frame 比就是错的）；排除目标自己的
后代（它们本就该画在目标之上，不排除会淹没真候选）；排除零面积盒（`height:0` 的
定位壳不画东西）；严格相交（仅接触边不算盖住）。

**实测两幕**（工具输出即证据）：
- 菜单：`--tap menu-title --class n-dropdown-menu` → 目标 `[31,51)`、
  「后画且相交: （无）」、中心点命中在目标子树内 ✓。
- 会议模式 + 菜单：`--probe probeMeeting:open --tap menu-title` → 上下文树直接显示出
  `.meeting-mode`(z30) → `.meeting-home`(z30) 的**嵌套**关系（A.40 的根因形态），
  菜单面板 `[70,90)` 无后画遮挡 ✓。

**终态**：cargo test --lib **628/0/1**（新增 3 条 stacking 单测）；ui 91 + vue-tsc 干净；
verify **17/17**（47 帧 fails=0）；smoke **6/6**。

### A.43 窗口内层叠 HUD（F12 / `CRABPAD_DIAG_STACKING=1`）2026-11-03

**动机**：A.42 的 `stacking-report` 只能在**离线装载**时回答一次性问题；真机问题
往往要边操作边看（悬停、点开菜单后的瞬间状态）。补一个运行期 HUD。

**实现**：
- `AppShell::diag_stacking`（默认 `std::env::var("CRABPAD_DIAG_STACKING") == "1"`），
  **F12 切换**（`on_key` 最前，不被 overlay/表单焦点拦）。
- 开启时 `compose` 走 `paint_with_form_traced` 取节点绘制区间（关闭时保持原
  `paint_with_form` 零开销路径），并构建一个 `Painted` 作为**第六层**并入
  `compose_layers`（在 chrome/编辑器/浮层/overlay 之后 = 最上层）。
- HUD 内容：hover 节点 id/tag/class/rect、**frame 链**（沿父链收集
  `creates_stacking_context` 祖先）、`paint [start,end) · raised_from`、
  `later∩` 最多 3 条、指针中心 `hit_test_deep` 归属（不在子树内标 ⚠）；
  另给 hover 矩形描青框、给嫌疑遮挡者描红框。
- 判据与工具**同源**：把「后画且严格相交」的实现从 `tools/stacking.rs` 上移为
  `paint::later_overlappers`（+ `paint::rects_overlap`），tools 与 HUD 都调它
  ——离线报告与在线 HUD 不可能给出不同结论。

**截图档隔离（必须保住）**：`diag_on = diag_stacking && shot.is_none()`。
否则某个 shell 里残留 `CRABPAD_DIAG_STACKING=1` 会把 HUD 画进 `--shot*` 帧，
像素判据随之假红——同一条命令在不同环境得出不同 verdict 是闸门大忌。
实测：带该环境变量跑 `--shot-app-full` 仍 **47 帧 fails=0**（HUD 被抑制）。

**活窗口验证**（`tools/probe-menu-live.ps1` + 环境变量，BitBlt 真值）：
HUD 显示 `hover #228 <span> .mi-label @191,82 150x68`、
frame 链 `#211.v-binder-follower-container → #212.v-binder-follower-content →
#224.n-dropdown-option-body__label`、`paint [52,55) · raised_from 24`、
`later∩: （无）`、`hit #228 .mi-label（目标子树内）`，并给「新建」行描了青框。

**终态**：cargo test --lib **628/0/1**；ui 91 + vue-tsc 干净；verify **17/17**；
smoke **6/6**。

### A.44 组件作者脚手架首个切片（源码 API + 单页预览 + 行为闸门）2026-11-04

**作者入口**：`ui/src/index.ts` + `ui/package.json` 包自引用 `crabpad-ui`，显式六项
`AppButton` / `AppCard` / `AppSwitch` / `AppSelect` / `AppConfigProvider` / `appDarkTheme`。
示例 `ui/src/scaffold/App.vue` 只引用 Vue 与公开包入口，计数/开关/选择/同树遮罩均为本地
UI 状态；没有桥、文件、会议或持久化副作用。不新增宿主模块、crate 或桥命令。
当前 App* **仍是 naive 原始组件运行时**，沿用 props/slots（Switch/Select 用
`v-model:value`），不是自研控件库完成或可独立发布 SDK 的声明；单页示例不等于禁路由。

**复用与补缺**：登记在既有 `ui-bundle.cjs`，独立窗走
`crabpad.exe --vline-ui scaffold` → `VlineWindowApp`，不启动产品 AppShell。
`ui.js::setRects` 补假 DOM rect/resize/RO 回馈；`main::settle_vline` 统一离屏与活窗
的解析副本、同源 FontSystem 测量与最多六轮收敛。只有无新 ops 的快照才能绘制/命中；
耗尽轮数报失败，活窗清空命中快照，禁止拿旧 layout 继续点击。`hit_tree` 与绘制同源。

**行为判据**：`scene_scaffold_inner` 为六场景表新增 `scaffold`，35 子判据，包括：
- 非零且在视口内的几何；计数 0→1 的实际坐标命中与读数区域像素变化；
- Switch `aria-checked` 与可见读数、圆点右移 18px 和白色像素一起成立；
- Select 真开菜单 → RO 后两个选项行 → 坐标选 Web → 标签/读数同步，收起允许 v-show；
- 遮罩挡背景坐标并真实派发该点击（计数不增），内部按钮关闭、背景计数恢复到 2；
  重开后点遮罩关闭；卡片和遮罩均必须缺失或显式 display:none，最终背景命中恢复；
- 所有失败进入计数并返回 false，渲染/布局 panic 捕获后场景判红；打印实际值/期望/帧尺寸。

`gateShotUi` 要求恰好一条合法终态，六个场景各一次；空/漏/重复名单、重复或矛盾终态、
场景裸 FAIL 即使终态绿色也判红。顶层 verify 仍 17 项，不重复记账。

**同批 RED**：临时把 `@click="count++"` 改为空回调，保留文字/类名。
原生探针实际输出 Count:0（期望 1）、像素变化 0、`failed=[scaffold] FAIL`，exit=1。
源与 bundle 已恢复；完整 stdout、退出码和构建日志在批次证据 `batch29-context/pre-fix/`。

**主动看图抓到的引擎缺口**：选中态绿色但 Switch 圆点还在左侧。
naive 的 `left:calc(100% - var(--n-button-width) - var(--n-offset))` 被旧 CSS 求值器
丢弃，回落到基础 `left:2px`；不是状态或 transform 问题。新增 `CalcInset` 保存 px/%
仿射项，DPI 只缩放 px；布局拿真实包含块后回填 Taffy 并重算，按祖先深度处理尺寸传播。
无 viewport 近似、无组件类名特例、无示例 CSS 绕过。只支持空白分隔的加减项，
乘除/嵌套/其它单位不在新增能力内。新增解析/级联/DPI/四边/嵌套父盒回归。
实测修后圆点 x=34→52（宽18），右中心=[255,255,255]、旧中心=[42,148,125]；
修前红样左中心白、右中心绿，已单独封存。

**验证**：从清空 target 开始的最终构建，cargo lib **634 passed / 0 failed / 1 ignored**，
主二进制 **5/5**，UI **99/99**、vue-tsc exit=0、工具 Node **84/84**（含收尾新增的3条探针防假绿回归）；verify **17/17**
（整壳47帧 fails=0、组件六场景、scaffold35条、既有webref），活窗生命周期 **7/7**。
2026-11-05 补活窗真实输入与客户区 BitBlt：`probe-scaffold-live.ps1` 连续三轮
**43/43**（r5/r6/r7），七状态下四个小 ROI（计数/开关读数/选择读数/开关控件）
均 changed=0；遮罩及关闭/恢复的整帧差异仅在系统圆角处，最多112/614400像素。
初轮 C# 引用缺失已修；r2/r3 指针漂移显式中止、r4 省掉 move 消费等待后
出现 Count2/开关no，43条中18条红（大ROI仍绿），红样日志和截图全部保留。
恢复 mousemove 消费等待并加逐次输入抓拍后连续三轮绿，不据单次绿宣称所有输入环境可靠。
收尾 review 再补两处验收缺口：`run.claim` 用 CreateNew 原子预留证据目录，第二次打开遮罩
先核对可见性再点击背景；补强版连续三轮 **45/45**（r8/r9/r10，8状态）。在内存副本中把
CreateNew 换 Create、或短路第二次遮罩检查，分别实测得到「claimed=2/rejected=0」及
「stopped=false/clicks=[open,increment]」两条 FAIL、exit=1；恢复后两条 PASS、exit=0。
权威旧侧补核：从 Git `e19fb49:src/bridge.rs` 取原文到仓库外临时目录，148321字节，
SHA-256=`705641e7cfb54489dfcbda03667339a136d0c06796270e64a0cc817a7f9033dc` 与 Git 原始流一致。
`ledger-complete` 实跑为 **75/75**，非默认缺旧源的降级态；带旧源重跑 verify 仍17/17。
必须保留的存量警告：reach 显示当前分派 **80**、其 EXPECT_NEW 仍75；75条旧命令宿主臂/
发送函数/调用点齐，额外5条为音频导入、取消转写、播放/停播/跳转。本切片未新增这些桥命令，
也未改旧分母常量；工具 exit=0 **不等于** 分母已同步，不能写成当前桥面75/75。
> **已清理**：最终证据批次曾封存 305 文件、304 条 checksum 记录并复核 0 mismatch；原始目录已随 2026-11-19 文档整理清理，结论文字保留，git 历史可查。

**边界**：组件预览仍是点击驱动，不保证键盘/IME/滚轮/拖动/完整定时器或 HUD；本页没有
新增浏览器孪生场景，因此既有 webref 通过不外推为 scaffold 的浏览器 parity。样式用
普通 `<style>` + `scaffold-*` 前缀，当前不承诺 scoped CSS；操作说明在
`ui/src/scaffold/README.md`。没有提交或推送。


### A.45 —— 原生预览与系统动态插件适配（2026-11-27）

**范围**：新架构下系统插件复核，聚焦 JSON、Markdown、SQL、SVG、XML 五个带动态入口的插件；其余 11 个静态语言插件核对 manifest、入口资源引用与格式化命令台账。

**修复**：QuickJS 原生 document shim 不具备 DOMParser/完整 DOM，DOMPurify 因此不提供 sanitize；Markdown 改为仅在 sanitizer 可用时调用，否则把 HTML 交给最终原生 v-html 白名单解析器。白名单限制标签、属性及 URL，丢弃脚本/危险子树。PreviewPane 的图片改写不再调用 DOMParser/querySelectorAll/replaceWith；本地图片继续走 readImage，SVG data 图片继续由原生 img 解码；补齐 children/offsetTop 查询。未改桥协议或新增依赖/网络能力。

**判据与证据**：本轮临时原生插件兼容回归覆盖五个动态插件、Markdown 的 QuickJS 降级与危险 HTML 过滤、隐藏图片请求、预览锚点几何；3/3 通过（按收口要求删除临时测试源，保留运行日志）。完整 UI 测试 438/438，vue-tsc 退出码 0，UI bundle 构建成功。证据目录：`D:/cache/code_agent/.tmp/te/plugin-compatibility-20261127/`。

**未闭合**：原生预览按离线 IO 约束不下载 HTTP(S) 图片，界面显示明确不支持提示；Rust 插件注册测试为 1 passed / 10 failed，失败均落在临时目录创建的 Windows `PermissionDenied (OS code 5)`，未能取得该 crate 的绿轮。debug formatter 桥测试编译还遇 MSVC/QuickJS `D8050`，release 定向桥测试 1/1 通过。以上都不得改写成全量通过。Webref/Layout/完整框架闸门本批未重复执行。


**产品实窗复核（2026-11-27）**：Markdown UMD 装载和 SVG 圆角已用真实文档触发并修复。Debug 桥接验证、图像写入权限归因及当前边界见 [插件实施状态](../plugins/plan.md#产品实窗补验2026-11-27)。

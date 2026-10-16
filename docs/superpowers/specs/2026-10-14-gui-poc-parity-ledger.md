# gui-poc（E5 新架构）对 WebView2 老架构的功能对齐台账

> 生成时间：2026-10-14 · 轮次 32/40 · 分支 `gui/renderer-poc`（worktree `.worktrees/gui-renderer`）
>
> **口径**：本表只写「可复现证据」。每一项的判定都能用下面三条命令之一重放，
> 不写印象、不写推断。已实测项（`已对齐 69` / `未对齐 6`）来自桥台账工具；
> 组件面与按设计不支持项来自模块清单与前端源码行号。

## 0. 复现口径（三条命令）

| 面 | 工具 | 命令 | 当前实测 |
|---|---|---|---|
| 桥命令 75 条 | `gui/tools/coverage-bridge.py` | `python gui/tools/coverage-bridge.py` | **已实现 69 / 75 = 92.0%，未实现 6**（全部会议域：5 条配置库 + 1 条跨根迁移） |
| 已实现命令的 UI 可达性 | `gui/tools/coverage-reach.py` | `python gui/tools/coverage-reach.py` | 见 §1.2c：A.15 六条**命令面已对齐、功能面 0/6 可达**（调用点在桩文件 / 被大文件标签门控） |
| 样式 class 覆盖 | `gui/tools/coverage-sheet.py` | `python gui/tools/coverage-sheet.py` | 老 CSS 声明 422 类 / `sheet.rs` 手写注册 101 / CSS 规则表 673 规则（**已切默认样式源**） |
| 回归基线 | 截图 + 单测 + 探针 | `gui-poc --shot-app-full` / `cargo test --release --lib` / `node gui/tools/check-*.cjs` | **十一帧 fails=0** / **310 passed 0 failed** / 6 离线 JS 检查全绿 |

判定用词：**已对齐** = 老架构行为在新架构有等效实现且有实测证据；**未对齐** = 老架构有、新架构没有（缺口）；**按设计不支持** = 新架构按四项决策**有意不做**（Monaco / WebView2 / Vue 运行期 / JS 引擎），不算缺陷。

---

## 1. 桥命令面：75 条逐项

老架构权威面 = `src/bridge.rs::parse_inbound` 顶层白名单臂（**75 条**，按臂缩进提取，与 `^ {8}"[A-Za-z]` 行数逐一致）。新架构实现面 = `gui/src/appshell.rs::bridge_command`。

### 1.1 已对齐（69 条）

> **口径分界（A.22 起显式化）**：`coverage-bridge.py` 统计的是**命令已分派**（`bridge_command`
> 有臂、不再静默丢包）；本表 §1.1 统计的是**功能已对齐**（老架构行为有等效实现 + 实测证据）。
> 两者在 A.22 后**相差 3 条**：`meetingSummarize`/`meetingTranslateSeg`/`meetingRetrySeg`
> 已接线并如实回包（不再是静默丢包），但依赖 LLM/ASR 调用面 ⇒ 留在 §1.2。
> 故 `已分派 69` = §1.1 的 66 + §1.2 中「命令面已接线」的 3。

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
| `windowMin` / `windowMax` / `windowClose` / `windowDrag` | A.8（见 §1.3）；`probe-window-style.ps1` 无边框 rect==客户区（边框差 0px） |
| `readLines` / `writeSlice` | A.15：`gui/src/large.rs` 行窗口（BOM/CRLF 剥除、`count` clamp 2000、每次全文件数总行数）+ 切片写回（两遍流式、主导行尾重排、头尾原样字节、tmp+rename、`totalLinesBefore` 校验、返回新总行数） |
| `searchFile` / `searchFileExtract` | A.15：首命中急送 + 每 500 一批 + 进度双闸（8192 行 / 350ms，带 `scannedBytes/totalBytes`）+ 命中上限 10000 截断 + `seq` 失效取消；提取命中行**全文**（10000 行 / 800 万字符双闸） |
| `readImage` / `imagePaste` | A.15：扩展名白名单 + 8MB 上限 + data URL；截图落 `assets/截图-<stamp>.<ext>`（同秒 `-N` 去重，返回 `/` 分隔相对路径） |
| `formatTextReq` | A.20：`gui/src/format.rs`（JSON/JSONC 双路 + minify/escape/unescape、SQL 关键字大写与子句换行、Markdown 围栏/行内码保护、XML 两空格缩进）→ 后台线程 + `reqId` 多路复用回 `formatTextResp`（成功 `text`、失败 `text:""` + `error`，无 `ok` 键，逐字复刻老线形） |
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

### 1.2 未对齐（6 条，全在会议域）

| 命令 | 缺口性质 | 备注（含可见后果与根因） |
|---|---|---|
| `meetingSettingsGet` | 配置库面 | 老架构权威 = `<数据根>\meeting.sqlite3` 表 `meeting_settings`（key/value JSON），新架构**零 SQLite 依赖**；须以 `appstore` 的 `editor.meeting` JSON 子树等效落地（含首启播种语义、白名单清洗、`meetingSettingsResult` 全量广播）。当前入站未接线 ⇒ 前端会议设置弹窗（语音识别/纪要生成/会议存储三页签）**发不出回包** |
| `meetingSettingsSet` | 配置库面 | 同上；另含存储目录变更触发的迁移链与 `local.*`/`asr*`/`llm*`/`translateLang`/`minutesNormalize` 白名单清洗与范围钳位 |
| `meetingProfilesGet` | 配置库面 | 老架构表 `participant_profiles`（schema v5）；须以 JSON 档案数组等效落地 |
| `meetingProfileSave` | 配置库面 | 同上（含同名覆盖语义） |
| `meetingProfileDelete` | 配置库面 | 同上 |
| `meetingStorageMigrate` | 跨根迁移面 | 老架构 `settings.meeting_storage_history` 多根 + `migrate_meeting_roots_releasing_db`（复制→校验→删除→重建 SQLite 索引→失败根回写历史）；新架构**单存储根**（`editor.meetingStorageDir` 或 `<数据根>\meetings`，无历史根列表）⇒ 迁移源集恒空，功能面**无对象可迁**。落地形态待定（见 §1.6 差异 1 的两种候选），当前入站未接线 |

**命令面已接线但功能面未对齐（3 条，计入 `coverage-bridge.py` 的 69 而**不计入** §1.1）**：

| 命令 | 已接线部分（实测） | 仍缺的功能面 |
|---|---|---|
| `meetingSummarize` | 前置半段与老架构**逐字一致**：`MEETING_SUMMARY_BUSY` 并发门控（`纪要正在生成，请等待完成`）→ 无会话/无目录守卫 → `save_notes` 笔记落盘 + 标题/参会人覆盖落盘 → 回 `meetingSummaryResult{meetingId,ok:false,error:"LLM 未配置（设置 → 会议纪要，填写服务地址与模型名）"}`（**该文案逐字取自老 `http.rs::llm_summarize` 未配置分支**）；无会话时回 `actionResult{action:"summarize",ok:false}`（老架构前置失败亦走动作回包） | LLM HTTP 调用 + `complete_minutes` 结构规范化 + `minutes.md` 落盘 + `markdown/path` 成功包。⇒ 与老架构**未配置 LLM 时行为一致**，配置后老架构能出纪要而本构建不能 |
| `meetingTranslateSeg` | 守卫链逐条移植且**默认态与老架构逐字同包**：`translateLang` 缺省 `off` ⇒ `未开启翻译（会议设置 → 纪要生成 → 译文语言）`（老架构默认值即 `off`）；后续 `无打开的会议` / `打开的会议已变化` / `转写段不存在` / `该段转写失败，请先重试转写` / `该段无正文可翻译` 同序同文案；末段回老 `llm_translate` 未配置文案 | `translateLang` 无配置入口（会议设置未落地）⇒ 恒走 off 分支；LLM 调用 + 译文落 `transcripts[].translation` + `transcript` 事件对账全缺 |
| `meetingRetrySeg` | 守卫链逐条移植且同序：`无打开的会议`（无会话目录 / 无内存会话）→ `音频切片不存在，无法重转`（切片文件缺失，**先于段状态判定**）→ `打开的会议已变化`（id 不匹配）→ `该段已转写成功`（`ok == true`）；末段回老 `asr_transcribe` 未配置文案 `ASR 未配置（设置 → 会议纪要，填写服务地址与密钥）` | ASR 入队与重转执行。⇒ 本构建无切片产物，实际**恒在第二道守卫**（`音频切片不存在，无法重转`）返回；若用户手工放入切片则走到 ASR 未配置分支——两条都是老架构自身存在的失败路径 |

> 已移出「未对齐」的历史缺口（逐条对应关系，供机械核对「逐一」）：编辑/大文件 6（A.15）·查找替换 3（A.12/A.13/A.14）·插件 2（A.20）·编码 1（A.19）·格式化 1（A.20）·缓存 1（A.20）·**会议草稿族 6（A.21）**·**会议第二批 5 已对齐（A.22：updateTranscript/archive/reveal/audioMerge/search）+ 3 命令面已接线（A.22：summarize/translateSeg/retrySeg）**；A.8/A.10/A.11/A.12/A.13/A.14/A.15/A.16/A.17/A.18/A.19 见 §1.3，A.20 十三条见 §1.4，A.21 十六条见 §1.5，**A.22 八条见 §1.6**。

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
### 1.2c UI 可达性（「已对齐」≠「用户点得到」——A.15 新增口径）

**为什么单列**：§1 判的是**桥命令面**（老架构有命令、新架构有等效实现 + 实测证据）。
但 A.15 撞到一个必须说清的区别——六条大文件/图片命令**宿主侧全部实现并过了桥级 +
真实事件循环实证**，可是**驱动它们的前端组件在新架构里是桩**，或被「必须存在大文件
标签」的前置条件门控 → **当前 UI 上 0/6 可用**。把这两种状态混为一谈，就会得出
「已对齐 = 能用」的假结论。

**机械事实（工具产出，判定人工写）**：`python gui/tools/coverage-reach.py`
（口径与 `coverage-bridge.py` **同源**：按 `"ready"` 臂缩进动态探测顶层臂、分组臂一次
收全；分母漂移会告警）。输出「命令 / 宿主臂 / 前端发送函数 / 调用文件（是否桩）」：

| 命令 | 前端调用点 | 机械事实 | 当前可达性 |
|---|---|---|---|
| `readImage` | `ui/src/components/PreviewPane.vue:198` | 该组件在新架构用 **桩** 替换（`gui/stubs/PreviewPane.vue`，905B） | ✗ 不可达（无 Markdown 预览管线） |
| `imagePaste` | `ui/src/components/EditorHost.vue:780` | 该组件在新架构用 **桩** 替换（`gui/stubs/EditorHost.vue`：只 `emit('ready')`，视口由 Rust `EditorSurface` 画） | ✗ 不可达（桩内无粘贴处理） |
| `readLines` / `writeSlice` | `ui/src/stores/documents.ts`（5 + 1 处） | 调用点全在**大文件标签**逻辑里；而大文件标签由前端 `case 'fileLarge'` 创建。A.18 后宿主已发 `fileLarge`（open_path 超阈值 → sniff + 首窗 + 出站 fileLarge）。 | 部分（宿主触发已就位；前端大文件逻辑仍 gated 于 large 标签 + EditorHost 桩） |
| `searchFile` / `searchFileExtract` | `ui/src/components/FindPanel.vue` | 组件是**真组件**（非桩），但这两条只在活动标签为**大文件标签**时发送。A.18 后可触发条件（宿主发 fileLarge）。 | 部分（同上） |

**为什么不可达（读到代码的根因，非推断）**：
- 新架构的编辑视口是**宿主原生** `DocTab.surface`（`appshell.rs:866 make_surface` +
  原生绘制），前端 `EditorHost` 只是「留给宿主画编辑表面的洞」→ 编辑器域的
  `imagePaste` 自然没有调用点。
- 宿主 → 前端的状态在 A.16 之前确实一条都没走通（A.16 修通 fileOpened）。A.18 后
  宿主**会发 fileLarge**（open_path 超阈值 → sniff + 首窗 + `file_opened_message` 回
  `fileLarge`）。**此后 readLines/writeSlice/searchFile/searchFileExtract 的宿主触发
  条件已具备**。
- 仍不可达的剩余原因：
  ① 前端 `EditorHost.vue` / `PreviewPane.vue` 仍是**桩**（`gui/stubs/`），没有大文件
     标签的完整渲染/事件通路。
  ② 大文件标签的创建依赖前端收到 `fileLarge` 后走 `openLargeFromHost` + `appendTab`
    （`documents.ts:263`），而 EditorHost 桩不提供完整的 large 标签模型/滚动换窗环境。
  ③ 查找面板等调用点有 `if (tab.large)` 守卫，没有 large 标签就发不出命令。
- **实测（A.18 后）**：42MB 多行文件 `--shot-app-full --file <big>` 能让宿主打
  `large_total_lines`、回 `fileLarge`、前端 store 出现该路径、`single_rope` 对窗口
  文本通过（`fails=0`）。但因为桩，UI 层的大文件窗口/换窗/查找仍不可用。
  （`appshell.rs` 的 `sessionSave` 臂直接落前端 payload）→ 重启不恢复任何文件。
- `open_path` 只做「> 32MB 报错 / 以下全量读入」两档，**没有**大文件窗口概念
  （老架构 `flow_open` 有超阈值 → `sniff_large` → `fileLarge` 分流）。A.16 补了
  `fileOpened`，**`fileLarge` 仍未发** → 大文件档仍不可达（上表不变）。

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
- 前端 model 走 `monaco-shim.js` → `__kb` → `KernelBridge`（`gui/src/edit/bridge.rs:25`），
  而 `install_kernel_bridge` **每个 VlineApp 新建一个**（`gui/src/vline/host.rs:375`）；
- 宿主编辑视口是 `EditorSurface` 自己的 `EditorKernelDoc`（`gui/src/surface.rs`）；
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

- **为什么是 P0**：app-full 的 `setProps` 是空实现（`gui/app-full-entry.js:172-175`），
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
新模块 `gui/src/large.rs`——**逐字段照抄老 `src/host.rs`，不自造口径**（A.12 那次自造上限/自造跳过目录的教训是反面教材），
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
- 桥台账 `gui/tools/coverage-bridge.py`：25/75 → **31/75 = 41.3%**，未实现 50 → **44**。
- 打包版同项复核见 §5（`crabpad.exe` PE Subsystem=2 + 十一帧 `fails=0`）。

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

### 1.4 A.20：格式化 / 运行命令 / 内存监控 / 缓存与便携 / 插件管理 / 目录选择 / 对比选文件（13 条，全部移出「未对齐」）

**动机**：本轮把「非会议域」的剩余 13 条一次性补齐，使**除会议域外的入站命令面 100% 对齐**
（桥命令 45/75 = 60.0%，未实现的 30 条**全部**是会议域命令）。这是「以老版真实功能面为准
逐一给结论」中最可机械验证的一步。

| 命令 | 宿主实现落点 | 出站线形（逐字对齐老架构） |
|---|---|---|
| `formatTextReq` | `gui/src/format.rs`（新模块，约 1000 行纯函数 + 3 组单测）→ `appshell.rs` 臂后台线程 | `formatTextResp{reqId,text}` / `{reqId,text:"",error}` |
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
| 纯 Rust 会话骨架（无外部依赖） | 状态机 + 三级存储树 + 落盘/恢复 + 历史扫描 + 目录改名 + 出站线形 | **A.21 已落地（`gui/src/meeting.rs`）** |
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
5. **存储根单根**：老架构 = SQLite 配置库 `meeting.storageDir` > `settings.json` 旧路径 > `<数据根>\meetings`，
   外加迁移历史多根；新架构无配置库/无迁移史 ⇒ `editor.meetingStorageDir` > `<数据根>\meetings` 单根。
   多根相关命令（`meetingStorageMigrate`）随之留在未对齐。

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

---

## 2. 组件面：23 个

### 2.1 未对齐（前端齐备、宿主缺失 —— 结构性缺口）

新架构 `gui/src` 模块清单（实测）：**仍缺** `db.rs`、`http.rs`、`meeting_audio.rs`、`meeting_asr_local.rs`、`session.rs`（前端驱动，宿主无独立模块）、`backup.rs`（并入 `appstore.rs`）、`single_instance.rs`、`meminfo.rs`（A.20 以 `mem.rs` 覆盖单进程采样 + 工作集修剪）。**A.20 起已补**：`format.rs`（对齐老 `lang.rs` 的 JSON/JSONC/SQL/Markdown/XML 格式化面）、`appstore.rs` 内的缓存/便携/插件启用与卸载 helper（对齐老 `cache.rs` + `settings.rs` + `plugins.rs` 的非清单部分）。**A.21 起已补**：`meeting.rs`（对齐老 `meeting.rs` + `meeting_host.rs` 的**非音频/非 ASR/非 LLM/非 SQLite** 切面——会话模型、状态机、三级存储树、落盘恢复、历史扫描、改名、出站线形）。**A.22 起 `meeting.rs` 再补**：段级改写（`update_transcript`）、规范 WAV 构造/判时（`build_wav`/`wav_duration_ms`）、切片合并（`merge_full_recording`）、词法检索（`search_sessions`）+ 四条新出站线形；`appio.rs` 补 `reveal_in_explorer`（手写 shell32 `ShellExecuteW`）。老架构对应模块体量：`meeting_host.rs` 184KB、`meeting.rs` 123KB、`lang.rs` 100KB、`db.rs` 78KB、`host.rs` 69KB、`plugins.rs` 26KB（**注意：老会议域合计约 426KB，A.21+A.22 覆盖的是其中可脱开音频栈与 SQLite 的部分；剩余体量集中在 WASAPI 采集、切片器、ASR 三引擎、LLM 总结/翻译、SQLite FTS 索引**）。

| 组件 | 状态 | 证据 |
|---|---|---|
| `MeetingMode.vue` / `MeetingHome.vue` / `MeetingSettingsDialog.vue` / `TranscriptStream.vue` / `ParticipantAddDialog.vue` / `ParticipantManagerDialog.vue` | **命令面大部分对齐（A.21 十六条 + A.22 八条）**；设置/档案弹窗仍缺宿主 | A.21 起「进入工作台 → 建草稿会 → 计时/暂停/继续/结束/取消 → 笔记 → 列表 → 打开 → 改名」全链路有真实回包（§1.5 端到端契约测试）；A.22 起再补「转写段确认整理（改说话人/正文）→ 归档 → explorer 定位 → 完整录音合并回放 → 全文检索」五条（§1.6）。**仍缺**：`meetingSettings*`/`meetingProfiles*`（会议设置弹窗与参会人管理无回包）、`meetingStorageMigrate`（存储迁移块无回包）；`meetingSummarize`/`meetingTranslateSeg`/`meetingRetrySeg` 已接线但恒走老架构「未配置」失败路径（纪要页签/译按钮/重转按钮**不再无响应**，但拿不到真实结果） |
| `PreviewPane.vue` | **未对齐** | 新架构以 `gui/stubs/PreviewPane.vue`（905B）替换，仅满足接口契约；Markdown/SVG/图片预览无宿主管线 |
| `SearchInFilesPanel.vue` / `sif-form` | **命令面已对齐（A.12/A.13）**，UI 可达性待核 | `searchInFiles`/`replaceInFiles` 宿主臂齐备（§1.1）；面板渲染在 App.vue 整壳内 |
| 设置面板插件管理区 | **命令面已对齐（A.10/A.20）**；插件**装载/执行**仍缺 | `pluginList` 即时应答（A.10）已消除启动 2s 停顿；`pluginSetEnabled`/`pluginUninstall` 落 A.20 → 列表/启用/卸载三条宿主臂齐备；`main.js` 执行面留 §3 末行决策 |
| 查找面板 `FindPanel.vue` | **部分**：前端链路已验（`probe-find.cjs` PASS），宿主跨文件命令**已齐**（A.12/A.13/A.14） | 同 §1.1 查找替换 3 |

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
5. ~~**`fileIOError` 键名不符前端校验（静默失败）**~~ **已修（A.15）**：新架构发 `{op,path,message}`，
   前端 `editor.ts:461-463` 要求 `{op,error}` 且 `typeof o.error === 'string'`，不符即 `null`
   → **整包被前端丢弃** → 文件打开/保存失败在 UI 上完全无提示（真静默，不是提示文案问题）。
   4 处已改（`fileOpen`×2 / `fileSave` / `fileSaveAs`）。**同类风险面**：桥命令面 75 条的出站形状
   目前靠「跑起来看」，尚无**自动化**「宿主出站形状 × 前端校验器」对账工具——`coverage-bridge.py`
   只数入站命令条数。建议下一轮加形状对账（前端校验器是唯一权威，且它「多一个键容忍、少一个键弃包」）。
6. **自检验证习惯（本轮再次获益）**：先看 `cargo test` **尾部原文**再看结论（A.14 教训）本轮又救一次
   ——`large.rs` 的测试体有 borrow 错误（E0716），`cargo build --release` 却是绿的（测试体不进 bin），
   只筛 `^test result` 会把它误判成「输出被吞」。
7. **「命令实现了」与「有人调用」是两件事（建议纳入每轮检查）**：A.15 六条命令宿主侧全绿、
   真实事件循环也实证了多包投递，但前端调用点落在桩文件 / 被大文件标签门控 → UI 上 0/6 可用。
   已加 `gui/tools/coverage-reach.py`（机械列出「命令 → 前端发送函数 → 调用文件（是否桩）」，
   分母与 `coverage-bridge.py` 同源并带漂移告警）。**判定（前置门控/是否真会到达）仍须人工读代码**，
   工具不代答。
8. **分母必须复用权威工具**：`coverage-reach.py` 首版自写正则取老架构命令面得 **71**（漏了分组臂
   `"a" | "b" =>`），与权威 `coverage-bridge.py` 的 **75** 对不上——这正是台账 §4.4 记过的
   「分母必须独立计数校正」第 N 次复现。已改为照抄 `top_arm_names`（按 `"ready"` 臂缩进动态探测 +
   分组臂一次收全）并加 `EXPECT_OLD/EXPECT_NEW` 漂移告警。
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

---

## 5. 结论

- **本轮变动（A.22）**：**会议域第二批 8 条命令面接线** —— 5 条**功能对齐**
  （`meetingUpdateTranscript` 段级确认整理、`meetingArchive` 归档、`meetingReveal` explorer 定位、
  `meetingAudioMerge` 切片合并、`meetingSearch` 词法检索）+ 3 条**如实失败接线**
  （`meetingSummarize`/`meetingTranslateSeg`/`meetingRetrySeg`：守卫链与前置半段逐字移植，
  末段回老架构自身「LLM/ASR 未配置」文案）。`gui/src/meeting.rs` 补 6 个纯函数 + 4 条出站线形，
  `gui/src/appio.rs` 补手写 shell32 `reveal_in_explorer`，`appshell.rs` 补 8 条入站臂 + 8 个助手。
  持桥命令 **69/75 = 92.0%**（**已分派**口径）；**功能对齐 66/75 = 88.0%**（§1.1），
  差额即上表 3 条 LLM/ASR 依赖项。回归锁 2 组桥级（端到端 + 负向静默）+ 5 个会议模块单测。
  **可见变化**：转写段改说话人/正文会真的落盘并回 `transcript` 事件（不再永久 pending）、
  会议列表归档会真的落 `cancelled`、纪要页签「打开文件夹」会真的定位文件、
  「完整录音回放」在有切片时能真出合并产物、检索框在 lexical/hybrid 下能真出命中
  （semantic 如实降级并给出原因，不再无响应）。
- **本轮变动（A.21）**：**会议域会话骨架 16 条落地** —— 新增 `gui/src/meeting.rs`（A.21 port：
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
  `pluginSetEnabled`/`pluginUninstall`）。新增 `gui/src/format.rs`（纯 Rust 格式化器，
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
- **桥命令：已分派 69/75 = 92.0%，功能对齐 66/75 = 88.0%。** 已对齐覆盖**窗口 5/5、文件 4/4、
  编辑/大文件 6/6、查找替换 3/3、设置/会话 4/4、工作区 3/3、插件 3/3、格式化 1/1、
  会议草稿族 6/6、会议 15/24**（A.22 起 `meeting 18/24` 是**已分派**口径，其中 3 条为
  LLM/ASR 依赖的如实失败接线）。剩余 6 条**全部在会议域**（5 条配置库 + 1 条跨根迁移），见 §1.2。
- **A.15 变动**：编辑/大文件 6 条从未对齐移入已对齐（A.15），并在此过程中修复一处**既有静默缺陷**
  （`fileIOError` 包键名不符前端校验 → 文件打开/保存失败在 UI 上完全无提示）与一处**A.14 自造语义**
  （`searchCancel` 的作用对象搞错：真实对象是 `searchFile`，不是 `searchInFiles`）。
- **§1.2c 可达性口径（A.15 新增，A.16 部分修正）**：A.15 的六条**命令面已对齐、功能面 0/6 可达**
  ——前端驱动它们的组件是桩（`EditorHost`/`PreviewPane`），或被「需先有大文件标签」门控，
  而宿主从不发 `fileLarge`、编辑视口是原生 `DocSurface`。A.16 修好了**普通文件**的打开链路
  （`fileOpened`），但六条的可达性**不变**（大文件档仍无入口）。
- **剩余唯一大块**：**会议 6 条**（A.21 落地会话骨架 16 条、A.22 落地第二批 8 条；
  剩余为 **SQLite 配置库 5 条**（`meetingSettings*`/`meetingProfiles*`，须以 `appstore` JSON
  子树等效）与 **跨根迁移 1 条**（`meetingStorageMigrate`，新架构单存储根 ⇒ 功能面无对象可迁，
  落地形态待定））。非会议域的**桥命令面已全部对齐**，因此缺口集中在
  「会议域剩余 6 条」「会议域音频/ASR/LLM 面（按设计不支持）」与「组件面 UI 可达性
  （两个桩 + 大文件档）」三处，不再是「缺命令」。
- **可见优先级建议**（按「用户打开就会碰到」排序）：① ~~`pluginList`~~（A.10 已修）
  ② ~~查找替换~~（A.12/A.13/A.14 三条全实施）③ ~~编辑/大文件 6~~（A.15 六条全实施）
  ④ ~~打开文件 → 前端 store 链路~~（A.16 已修，用户可见 P0）
  ⑤ ~~**单一 rope**~~（A.17 已修：宿主 Surface 与前端 model 共用一份文本，含反证回归锁）
  ⑥ ~~格式化 / 编码 / 缓存 / 未归类 15~~（A.19/A.20 全部落地）
  ⑦ 宿主原生大文件窗口（`fileLarge` 等价入口，解锁 §1.2c 四条）
  ⑧ 编辑器粘贴/预览管线（换掉两个桩）⑨ 插件系统**执行面**（待决策）
  ⑩ ~~会议 30~~ **→ 会议 14**（A.21 已落地骨架 16 条；剩余见 §1.2 三组根因）
  **→ 会议 6**（A.22 再落地 8 条：5 条功能对齐 + 3 条如实失败接线；剩余 = 配置库 5 + 迁移 1）。
  **A.23 建议顺序**：⑩-a 会议设置/档案 5 条（`appstore` JSON 子树等效，一次解锁会议设置弹窗
  + 参会人管理两个界面）→ ⑩-b `meetingStorageMigrate`（先定单根语义）→ ⑩-c 组件面
  ⑦⑧⑨（大文件窗口入口 / 两个桩 / 插件执行面决策）。
- **按设计不支持的 5 项**已单列，其中**插件 JS 执行形态是唯一阻塞决策**（§3 末行）。
- 回归基线：单测 **310 passed / 0 failed / 1 ignored**、十一帧截图 **fails=0**（dev 与打包版各一次；
  另跑 `--shot-app`/`--shot-chrome` 各 3 帧 PASS）、6 个离线 JS 检查全 PASS/0 FAIL
  （`check-ui`/`check-bridge`/`check-app`/`check-chrome`/`check-kernel`/`check-stores`）；
  发行版 `gui/target/dist-app/crabpad-vline.zip`（`Data\portable.marker` 便携隔离、
  `crabpad.exe` PE Subsystem=2 无控制台黑窗）。

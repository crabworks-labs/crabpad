# App 打包（R4 更新）：新架构 CrabPad（V 线）自包含发行包。
# 产物 = target/dist-app/crabpad-vline/：
#   crabpad.exe          新架构主程序（gui-poc release 构建更名；零 WebView2 依赖）
#   app-full-bundle.cjs  真实 App.vue 整壳（MenuBar/TabBar/StatusBar + 真 stores
#                        + monaco shim + 内核桥）——默认 chrome
#   chrome-bundle.cjs    真实三件套（R1-C 中间态，`--chrome-real` 用）
#   app-bundle.cjs       App 骨架期占位三件套（回归基线，`--app` 用）
#   lang\*.monarch.json  K4 高亮语言（16 内置语言）
#   fonts\               随包 Noto Sans SC 子集 + OFL 许可
#   Data\portable.marker **便携隔离开关**：新架构与老架构共用同一个数据根
#                        `%APPDATA%\CrabPad`（同源便于对比），测试包必须隔离，
#                        否则会话/备份/最近工作区会与用户在用的老版互相污染
#   run.bat              默认 --app-full 启动（真实整壳）
#   README.md
# 并打 zip。构建前置：cargo build --release --bin gui-poc + node tools/build-ui.cjs
param([string]$OutDir = (Join-Path $PSScriptRoot '..\target\dist-app'))

$ErrorActionPreference = 'Stop'
$root = Join-Path $OutDir 'crabpad-vline'
$exe = Join-Path $PSScriptRoot '..\target\release\gui-poc.exe'
$fontsSrc = Join-Path $PSScriptRoot '..\assets\fonts'
$pluginsSrc = Join-Path $PSScriptRoot '..\..\ui\public\plugins'

# 三个 chrome bundle（缺 app-full 无法出可用包；其余为可选对照档）
$bundles = @(
    @{ Src = 'app-full-bundle.cjs'; Required = $true },
    @{ Src = 'chrome-bundle.cjs';   Required = $false },
    @{ Src = 'app-bundle.cjs';      Required = $false }
)

if (-not (Test-Path $exe)) { throw "release exe 缺失：先 cargo build --release --bin gui-poc" }
foreach ($b in $bundles) {
    $p = Join-Path $PSScriptRoot "..\$($b.Src)"
    if ($b.Required -and -not (Test-Path $p)) {
        throw "$($b.Src) 缺失：先 node tools/build-ui.cjs"
    }
}

if (Test-Path $root) { Remove-Item -Recurse -Force $root }
New-Item -ItemType Directory -Force -Path $root | Out-Null

Copy-Item $exe (Join-Path $root 'crabpad.exe')
$copied = @()
foreach ($b in $bundles) {
    $p = Join-Path $PSScriptRoot "..\$($b.Src)"
    if (Test-Path $p) {
        Copy-Item $p $root
        $copied += $b.Src
    }
}

# 字体（随包兜底；目录缺失静默跳过 = 运行时同语义）
if (Test-Path $fontsSrc) {
    Copy-Item $fontsSrc (Join-Path $root 'fonts') -Recurse
}

# monarch 语言（exe 同目录 lang\ 优先加载）
$langDir = Join-Path $root 'lang'
New-Item -ItemType Directory -Force -Path $langDir | Out-Null
Get-ChildItem -Path $pluginsSrc -Filter 'crabpad-lang-*' -Directory | ForEach-Object {
    $langSub = Join-Path $_.FullName 'lang'
    if (Test-Path $langSub) {
        Get-ChildItem -Path $langSub -Filter '*.monarch.json' | ForEach-Object {
            Copy-Item $_.FullName $langDir
        }
    }
}
$langCount = (Get-ChildItem $langDir -Filter '*.monarch.json').Count

# 便携隔离标记（R4）：数据根 = <包>\Data（settings.json / session.json / backup\）。
# 新架构与老架构共用 %APPDATA%\CrabPad 是**有意同源**（便于对比真实工作区/会话），
# 但测试包必须隔离——否则测试期的会话快照/备份会污染用户正在使用的老版数据，
# 老版下次启动可能弹出假的「崩溃恢复」横幅。
$dataDir = Join-Path $root 'Data'
New-Item -ItemType Directory -Force -Path $dataDir | Out-Null
Set-Content -Path (Join-Path $dataDir 'portable.marker') -Value 'CrabPad portable (V-line test package)' -Encoding ascii

@'
@echo off
rem 默认 = 真实 App.vue 整壳（R1-D/E）
start "" "%~dp0crabpad.exe" --app-full %*
'@ | Out-File -FilePath (Join-Path $root 'run.bat') -Encoding ascii

@'
# CrabPad（V 线架构预览包 · R4）

新架构 CrabPad——Rust 宿主 + QuickJS×Vue3 真实前端 + 自研编辑内核
（rope 事务撤销 / Monarch 高亮 / 大文件窗口调度）+ wgpu 渲染。
**零 WebView2 依赖、零 Chromium 分发**。Monaco 已按设计丢弃，文本编辑全自研。

## 运行

双击 `run.bat`（或 `crabpad.exe --app-full`）。要求 Windows 10+ 与 Vulkan 运行时。
窗口默认 `--app-full` = **真实 App.vue 整壳**：菜单栏/标签栏/状态栏都是主产品真实
组件（`ui/src/**` 源码零改动），经 `chrome.webview` 桥与宿主通信。

## 数据目录（重要）

本包带 `Data\portable.marker` = **便携隔离**：设置/会话/备份全部落在包内 `Data\`，
**不会碰你正在使用的老版 `%APPDATA%\CrabPad`**。

想用老版的工作区/会话做对比，删掉 `Data\portable.marker` 即可（两边同源）。

## 已对齐（R1–R4 + A.15–A.22，均有单测/截图断言实证）

- **真实 chrome**：MenuBar 六菜单 + TabBar + StatusBar + 空态（App.vue 零改动）
- **桥通道**：真实 `bridge/client.ts` 零改动经 shim 收发；ready/fileOpen/fileSave/
  fileSaveAs/settingsGet/settingsPut/recentFiles/sessionSave/工作区域/恢复域全部落地
- **文档模型**：真实 `documents` store（1003 行零改动），ITextModel 由 **Rust rope
  内核**承载（monaco shim ↔ KernelBridge 同步通道）
- **编辑内核**：rope + 撤销/重做事务 + Monarch 16 语言高亮 + 大文件窗口调度
- **单一 rope（A.17）**：宿主编辑面与前端 model 共用一份文本（双向可见）
- **大文件窗口（A.18）**：> 32MB 走宿主流式窗口（fileLarge + readLines/writeSlice）
- **按指定编码重读（A.19）**：fileReinterpret（乱码修复）
- **文件 IO**：编码探测（UTF-8/BOM/UTF-16LE/GBK）、BOM 显式位、宿主文件对话框
- **格式化（A.20）**：JSON/JSONC 格式化·压缩·转义·去转义、SQL/Markdown/XML 格式化
  （`gui/src/format.rs` 纯 Rust 移植，reqId 多路复用回包）
- **文件对比（A.20）**：diffPick 选目标文件（diffLoaded / diffCancelled / fileIOError）
- **运行外部命令（A.20）**：runCommand（CreateProcessW + DETACHED_PROCESS）
- **缓存与便携（A.20）**：cacheInfo（体积统计）/cacheSetUdf/cacheBrowse/cacheClean、
  portableSet（迁移 settings/session/backup/plugins + portable.marker）
- **插件管理（A.10/A.20）**：pluginList 即时应答、pluginSetEnabled、pluginUninstall
  （系统内置插件可禁用不可卸载）
- **内存监控（A.20）**：memInfo（宿主 WS/私有，新架构零 WebView2 → web* 恒 0）、
  memRelease（修剪本进程工作集）
- **会议工作台骨架（A.21）**：会议模式开关、建草稿会（三级存储树
  `<存储根>\<项目>\<yyyymmdd>\<yyyymmdd-HHMMSS>\` + `meeting.json` 原子落盘）、
  状态机（暂停/继续/结束/取消，Stop 无采集即 done）、会议状态对账（meetingStatus 十一键）、
  笔记落盘、历史列表（十四键）、打开历史会话快照、主题改名（目录 + 落盘随迁）。
  **本包不含音频/ASR/LLM 组件**：录音/转写/总结/翻译类命令按老架构失败路径如实回报
  （不静默丢包）；`localEngine{bundled:false,running:false}`、`llmConfigured:false` 为如实上报
- **会议域第二批（A.22）**：
  - **转写段确认整理**（`meetingUpdateTranscript`）：改说话人/正文真实落盘 + `transcript` 事件
    收口，失败占位段经人工修正即转正，正文改写后旧译文自动清空
  - **归档**（`meetingArchive`）：未完结/草稿会话落 `cancelled` + 结束时刻 + 状态事件
  - **资源管理器定位**（`meetingReveal`）：`explorer /select` 精确选中会话产物（纯文件名 +
    目录内 canonicalize 双重校验，拒路径逃逸）
  - **完整录音合并回放**（`meetingAudioMerge`）：切片按序拼接为 `recording-full.wav`
    （规范 44 字节头逐片校验、载荷总量缓存复用、补片自动重建、256MB 上限、并发门控）
  - **会议全文检索**（`meetingSearch`）：纯 Rust 词法扫描（新架构零 SQLite）命中
    标题/笔记/纪要/转写段四类来源；`semantic` 如实降级（无向量索引，不伪造结果），
    `hybrid` 按 lexical 执行并标降级
  - **LLM/ASR 三条命令已接线并如实回包**（`meetingSummarize`/`meetingTranslateSeg`/
    `meetingRetrySeg`）：守卫链与前置半段逐字移植（总结的笔记/标题/参会人**已真实落盘**），
    末段回老架构自身「LLM 未配置」/「ASR 未配置」文案 —— 与老版**未配置状态**行为一致
- **Vue RendererOptions 全量对齐**（11 必需 + 3 可选 nodeOp）：含 `insertStaticContent`
  的 HTML 片段真解析（`dom-ops.js`）——查找面板首挂即炸的根因
- **设置面板（R2）**：真实 SettingsDialog 渲染 + 主题切换 + 键位表；settings.json 真实落盘
- **查找面板（R3）**：真实 FindPanel 浮层（多条件/连接词/大小写），sheet.rs 样式逐条对齐
- **工作区侧栏（R4）**：打开文件夹 / 懒加载目录树 / 最近工作区 + 别名 / 重启自动恢复
- **会话与崩溃恢复（R4）**：session.json 快照往返（含 BOM 位）、backup\.bak 全周期
  （写入/读回/候选检出/保存后单清/忽略全清）、启动横幅
- **跨文件查找替换（A.12–A.14）**：searchInFiles / replaceInFiles / searchCancel
- 中文 IME 内联组合；高 DPI 随系统缩放

## 尚未对齐（后续轮次）

**会议域剩余 6 条**：`meetingSettingsGet`/`meetingSettingsSet`（会议设置：语音识别/纪要生成/
会议存储三页签）、`meetingProfilesGet`/`meetingProfileSave`/`meetingProfileDelete`（参会人档案库）
—— 老架构走 `<数据根>\meeting.sqlite3`，新架构零 SQLite 依赖，须以 `appstore` 的
`editor.meeting` JSON 子树等效落地；`meetingStorageMigrate`（跨根迁移）—— 新架构**单存储根**，
迁移源集恒空，落地形态待定。**受影响的界面**：会议设置弹窗、参会人管理弹窗点开无回包。
另：Markdown/SVG 预览（`PreviewPane` 当前为桩）、大文件标签的 UI 交互（换窗/查找面板入口
待 EditorHost 桩替换）、插件 main.js **执行**面（装载编排待决策）、i18n 全量。
桥命令面：**已分派 69/75 = 92.0%，功能对齐 66/75 = 88.0%**；未实现的 6 条全部属会议域，
另有 3 条（`meetingSummarize`/`meetingTranslateSeg`/`meetingRetrySeg`）**命令面已接线、
功能面依赖本包不含的 LLM/ASR**。

## 已知观感差异（不是渲染故障）

窗口大面积深色 = **dark 主题 + 空文档**（老架构同为深色）。

- **打开文件后标签栏会出现该文件标签**（A.16 起 `fileOpened` 已贯通；`--shot-app-full`
  的 `startup_tab` 断言与打包版实测均通过）。空文档时显示空态遮罩（「暂无打开的文件」
  + 打开文件/新建文件按钮），与老架构一致。
- **编辑区底色是否铺满视口**仍待观感复核（老架构 Monaco 会铺满；列 R5 候选）。
- 大文件标签、Markdown 预览暂无 UI 入口（见上「尚未对齐」）。

## 目录

- `crabpad.exe`            主程序（bundle 经相对路径加载）
- `app-full-bundle.cjs`    真实 App.vue 整壳（默认）
- `chrome-bundle.cjs`      真实三件套（`--chrome-real` 中间态对照）
- `app-bundle.cjs`         App 骨架期占位三件套（`--app` 回归基线）
- `lang\`                  Monarch 高亮语言（16 内置）
- `fonts\`                 随包 Noto Sans SC（OFL，系统无 CJK 时兜底）
- `Data\`                  便携数据根（settings/session/backup）

许可：本包代码随主仓许可；Noto Sans SC 见 fonts\OFL.txt（OFL）。
whisper/sherpa 不在本包内（无 ASR 组件）。
'@ | Out-File -FilePath (Join-Path $root 'README.md') -Encoding utf8

# zip
$zip = Join-Path $OutDir 'crabpad-vline.zip'
if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path $root -DestinationPath $zip

$size = (Get-ChildItem $root -Recurse | Measure-Object Length -Sum).Sum
Write-Output "package: $root ($([math]::Round($size/1MB,1)) MB, lang=$langCount, bundles=$($copied -join ',')) + zip → $zip"

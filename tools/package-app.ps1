# App 打包（R4 更新）：新架构 CrabPad（V 线）自包含发行包。
# 产物 = target/dist-app/crabpad-vline/：
#   crabpad.exe          新架构主程序（crabpad release 构建更名；零 WebView2 依赖）
#   app-full-bundle.cjs  真实 App.vue 整壳（MenuBar/TabBar/StatusBar + 真 stores
#                        + editor shim + 内核桥）——默认 chrome
#   chrome-bundle.cjs    真实三件套（R1-C 中间态，`--chrome-real` 用）
#   app-bundle.cjs       App 骨架期占位三件套（回归基线，`--app` 用）
#   plugins\<id>\         系统插件树（plugin.json + main.js + lang\*.monarch.json；
#                         16 个内置语言插件，见 src/plugins.rs + appstore::SYSTEM_PLUGIN_IDS）
#   fonts\               随包 Noto Sans SC 子集 + OFL 许可
#   assets.manifest.json 热修 §6.3 资产对账清单（每文件 sha256 + size + buildId）
#   Data\portable.marker **便携隔离开关**：V 线非便携根是独立目录
#                        `%APPDATA%\CrabPadVline`（热修 §6.2 改判——与老版同名
#                        settings.json/session.json 共用一根会覆盖用户在用的数据），
#                        带 marker 时整包自包含，拷走/删掉都不留 residue
#   README.md
# （热修 §6.1：run.bat 已删除 —— exe 无参启动即 --app-full，双击 exe 就能用）
# 并打 zip。构建前置：cargo build --release --bin crabpad + node tools/build-ui.cjs
param([string]$OutDir = (Join-Path $PSScriptRoot '..\target\dist-app'))
# 融合后（2026-10-19）本脚本就在仓库根的 tools\ 下：仓库根 = 上一级；
# 构建产物目录可能有 CARGO_TARGET_DIR 覆盖，优先用它（否则仍按仓库根 target）。
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $repoRoot 'target' }
# bundle 是 build-ui.cjs 的产物，固定落仓库 target\bundles（与 CARGO_TARGET_DIR 无关：
# 运行期解析器按 CARGO_MANIFEST_DIR\target\bundles 找它，exe 自身可被重定向）。
$bundleDir = Join-Path $repoRoot 'target\bundles'

$ErrorActionPreference = 'Stop'
# 必须 GetFullPath 归一：缺省 $OutDir 里带 `..\`，未归一时它比 Get-ChildItem 的
# FullName 前缀长 9 个字符（正好是 `\tools\..`），下面的相对路径切片会集体少 9 位
# ——清单里全是 "xe"/"ndle.cjs" 这种残尾，exe 侧按相对路径查 sha 永远查不到。
$OutDir = [System.IO.Path]::GetFullPath($OutDir)
$root = Join-Path $OutDir 'crabpad-vline'
$exe = Join-Path $targetDir 'release\crabpad.exe'
$fontsSrc = Join-Path $PSScriptRoot '..\assets\fonts'
$pluginsSrc = Join-Path $PSScriptRoot '..\ui\public\plugins'

# 三个 chrome bundle（缺 app-full 无法出可用包；其余为可选对照档）
$bundles = @(
    @{ Src = 'app-full-bundle.cjs'; Required = $true },
    @{ Src = 'chrome-bundle.cjs';   Required = $false },
    @{ Src = 'app-bundle.cjs';      Required = $false }
)

if (-not (Test-Path $exe)) { throw "release exe 缺失：先 cargo build --release --bin crabpad" }
foreach ($b in $bundles) {
    $p = Join-Path $bundleDir $($b.Src)
    if ($b.Required -and -not (Test-Path $p)) {
        throw "$($b.Src) 缺失：先 node tools/build-ui.cjs"
    }
}

if (Test-Path $root) { Remove-Item -Recurse -Force $root }
New-Item -ItemType Directory -Force -Path $root | Out-Null

Copy-Item $exe (Join-Path $root 'crabpad.exe')
$copied = @()
foreach ($b in $bundles) {
    $p = Join-Path $bundleDir $($b.Src)
    if (Test-Path $p) {
        Copy-Item $p $root
        $copied += $b.Src
    }
}

# 字体（随包兜底；目录缺失静默跳过 = 运行时同语义）
# 随包字体：先对账（缺文件或 sha256 不符即中止），再整目录拷进包。
# 旧口径 `if (Test-Path $fontsSrc)` 静默跳过 ⇒ 「包里没有 CJK 兜底字体」这件事永不报错，
# 而它正是 prepare-fonts.ps1 被融合提交 e647f32 连带删掉后静默降级好几轮的原因。
# 2026-10-23 第十五批 C：对账器由 tools\prepare-fonts.ps1 改为 crabpad-tools.exe prepare-fonts
# （哈希与主程序 crates/crabpad-runtime/src/sha256.rs 同源，不再有两套实现漂移的空间；缺 exe 直接中止，不回退旧脚本）。
$toolsExe = if ($env:CARGO_TARGET_DIR) { Join-Path $env:CARGO_TARGET_DIR 'release\crabpad-tools.exe' } else { Join-Path $repoRoot 'target\release\crabpad-tools.exe' }
if (-not (Test-Path $toolsExe)) { throw "工具壳缺失：$toolsExe（先 cargo build --release --bin crabpad-tools）——字体对账不能跳过" }
& $toolsExe prepare-fonts
if ($LASTEXITCODE -ne 0) { throw "prepare-fonts 失败（exit=$LASTEXITCODE）：随包字体不合规，打包中止" }
Copy-Item $fontsSrc (Join-Path $root 'fonts') -Recurse

# ASR 随包资产（2026-10-24 D1 放行，设计 2026-10-23-local-asr-sensevoice-design.md §6）：
# 先对账（asr-assets：运行库/模型/VAD 包哈希+版本配对），后整目录拷贝。
# 缺资产即中止——「缺了就跳过」= 随机项，「缺了就 throw」才是闸（第十二批口径）；
# 运行期缺件走 asr::assets::resolve_root 候选链的可读 fatal，不静默降级。
$asrSrc = Join-Path $PSScriptRoot '..\assets\asr\approved\v1'
if (-not (Test-Path $asrSrc)) { throw "ASR 随包资产缺失：$asrSrc（分片重组见 tools/asr/model_parts.py assemble）" }
& $toolsExe asr-assets --asr-root $asrSrc
if ($LASTEXITCODE -ne 0) { throw "asr-assets 校验失败（exit=$LASTEXITCODE）：随包 ASR 资产不合规，打包中止" }
Copy-Item $asrSrc (Join-Path $root 'asr') -Recurse
# 分片（.parts/）是 git 入库正本，运行期只认 plain 单文件——包里排除，免得 228MiB 翻倍；
# 诊断钩子状态目录（.mimosa 等）同理不入包
$partsDir = Join-Path $root 'asr\models\sensevoice-small\model.int8.onnx.parts'
if (Test-Path $partsDir) { Remove-Item $partsDir -Recurse -Force }
Get-ChildItem (Join-Path $root 'asr') -Recurse -Force -Directory -Filter '.mimosa' |
    Remove-Item -Recurse -Force

# 系统插件树（P-A 原生线）：<exe>\plugins\<id>\ 整目录拷入。
# 旧口径把 lang\*.monarch.json 摊平到包根 lang\——新架构按插件目录解析
# （src/plugins.rs::system_root_at → PluginRegistry::load_at），摊平布局会让
# 随包语言全部失配，且开发机 ui/public/plugins 回退会让本机永远看不出问题。
# 判据：源目录缺失/无插件/任一插件缺 plugin.json 或 id 与目录名不符 = 中止。
$pluginsDst = Join-Path $root 'plugins'
if (-not (Test-Path $pluginsSrc)) { throw "系统插件源缺失：$pluginsSrc" }
$pluginDirs = @(Get-ChildItem -Path $pluginsSrc -Directory)
if ($pluginDirs.Count -eq 0) { throw "系统插件源为空：$pluginsSrc" }
foreach ($p in $pluginDirs) {
    $manifestPath = Join-Path $p.FullName 'plugin.json'
    if (-not (Test-Path $manifestPath)) { throw "插件清单缺失：$manifestPath" }
    # 清单是 UTF-8 无 BOM：PS 5.1 的 Get-Content 缺省按 ANSI 解码，中文会解坏后
    # ConvertFrom-Json 抛 ArgumentException（实测 crabpad-lang-config）。
    $m = Get-Content -LiteralPath $manifestPath -Raw -Encoding UTF8 | ConvertFrom-Json
    if ($m.id -ne $p.Name) { throw "插件 id 与目录名不一致：$manifestPath（id=$($m.id)）" }
}
Copy-Item $pluginsSrc $pluginsDst -Recurse
$pluginCount = (Get-ChildItem $pluginsDst -Directory).Count
$langCount = (Get-ChildItem $pluginsDst -Recurse -Filter '*.monarch.json').Count

# 便携隔离标记（R4）：数据根 = <包>\Data（settings.json / session.json / backup\）。
# 热修 §6.2 改判后，无 marker 也只落独立的 %APPDATA%\CrabPadVline（不再与老版同名共根，
# 免得预览版覆盖用户在用的设置/会话快照）；带 marker 的好处是整包自包含，删掉即无痕。
$dataDir = Join-Path $root 'Data'
New-Item -ItemType Directory -Force -Path $dataDir | Out-Null
Set-Content -Path (Join-Path $dataDir 'portable.marker') -Value 'CrabPad portable (V-line test package)' -Encoding ascii

@'
# CrabPad（V 线架构预览包 · R4）

新架构 CrabPad——Rust 宿主 + QuickJS×Vue3 真实前端 + 自研编辑内核
（rope 事务撤销 / Monarch 高亮 / 大文件窗口调度）+ wgpu 渲染。
**零 WebView2 依赖、零 Chromium 分发**。第三方编辑器引擎已按设计丢弃，文本编辑全自研。

## 运行

双击 `crabpad.exe` 即可（无参启动 = 真实 App.vue 整壳档，等价 `crabpad.exe --app-full`；
也可以直接把文件拖到 exe 上或经文件关联双击打开 `crabpad.exe <文件路径>`）。
要求 Windows 10+ 与 Vulkan 运行时。
窗口默认 `--app-full` = **真实 App.vue 整壳**：菜单栏/标签栏/状态栏都是主产品真实
组件（`ui/src/**` 源码零改动），经 `chrome.webview` 桥与宿主通信。

## 数据目录（重要）

本包带 `Data\portable.marker` = **便携隔离**：设置/会话/备份全部落在包内 `Data\`，
**不会碰你正在使用的老版 `%APPDATA%\CrabPad`**。

删掉 marker 后落 `%APPDATA%\CrabPadVline` —— V 线的非便携根是**独立目录**（热修 §6.2
改判）：两边用的本是同一组文件名（settings.json / session.json），同源会让预览版覆盖
你在用老版的设置与会话快照。要在老版数据上做对比，请把老版 `settings.json` 拷进
`CrabPadVline\`，不要删 marker 去共用根。

## 已对齐（R1–R4 + A.15–A.33，均有单测/截图断言实证）

- **真实 chrome**：MenuBar 六菜单 + TabBar + StatusBar + 空态（App.vue 零改动）
- **桥通道**：真实 `bridge/client.ts` 零改动经 shim 收发；ready/fileOpen/fileSave/
  fileSaveAs/settingsGet/settingsPut/recentFiles/sessionSave/工作区域/恢复域全部落地
- **文档模型**：真实 `documents` store（1003 行零改动），ITextModel 由 **Rust rope
  内核**承载（editor shim ↔ KernelBridge 同步通道）
- **编辑内核**：rope + 撤销/重做事务 + Monarch 16 语言高亮 + 大文件窗口调度
- **单一 rope（A.17）**：宿主编辑面与前端 model 共用一份文本（双向可见）
- **大文件窗口（A.18）**：> 32MB 走宿主流式窗口（fileLarge + readLines/writeSlice）
- **按指定编码重读（A.19）**：fileReinterpret（乱码修复）
- **文件 IO**：编码探测（UTF-8/BOM/UTF-16LE/GBK）、BOM 显式位、宿主文件对话框
- **格式化（A.20）**：JSON/JSONC 格式化·压缩·转义·去转义、SQL/Markdown/XML 格式化
  （`src/format.rs` 纯 Rust 移植，reqId 多路复用回包）
- **文件对比（A.20）**：diffPick 选目标文件（diffLoaded / diffCancelled / fileIOError）
- **运行外部命令（A.20）**：runCommand（CreateProcessW + DETACHED_PROCESS）
- **缓存与便携（A.20）**：cacheInfo（体积统计）/cacheSetUdf/cacheBrowse/cacheClean、
  portableSet（迁移 settings/session/backup/plugins + portable.marker）
- **插件管理（A.10/A.20）**：pluginList 即时应答、pluginSetEnabled、pluginUninstall
  （系统内置插件可禁用不可卸载）
- **原生插件体系（P-A）**：系统插件树 `plugins\<id>\`（清单校验 + 语言/图标/命令/预览器/
  主题贡献），16 个内置语言插件按语言拆分（C/C++、Java、Python、Rust、Go、C#、PHP、Lua、
  Web、Config、Shell、SQL、XML、SVG、Markdown、JSON）；`main.js` 经 QuickJS `<script>`
  通道执行（`window.CrabPadPlugin.activate(ctx)`），预览库 UMD 与主题 JSON 走同一资源通道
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
  的 HTML 片段真解析（`renderer-ops.js`，原 `dom-ops.js` 已折入）——查找面板首挂即炸的根因
- **设置面板（R2）**：真实 SettingsDialog 渲染 + 主题切换 + 键位表；settings.json 真实落盘
- **查找面板（R3）**：真实 FindPanel 浮层（多条件/连接词/大小写），sheet.rs 样式逐条对齐
- **工作区侧栏（R4）**：打开文件夹 / 懒加载目录树 / 最近工作区 + 别名 / 重启自动恢复
- **会话与崩溃恢复（R4）**：session.json 快照往返（含 BOM 位）、backup\.bak 全周期
  （写入/读回/候选检出/保存后单清/忽略全清）、启动横幅
- **跨文件查找替换（A.12–A.14）**：searchInFiles / replaceInFiles / searchCancel
- 中文 IME 内联组合；高 DPI 随系统缩放
- **会议域命令面（A.23–A.25）**：会议设置/参会人档案五条、跨根迁移、自动迁移接线全部落地
- **渲染保真 M1–M3.2（2026-10-21）**：布局引擎按 CSS 语义达标（display/position/overflow/
  scissor 裁剪，规则生效率 655/656 = 99.8%）；主题/字号/行距/字体族接线；`:hover`/`:focus`/
  `:focus-within`/`:disabled` 状态注入；`<select>` 单行控件 + 原生下拉接层 + 点击选中回写
  （真实事件链：展开 → 选中 → `change` → `v-model` → 标签与落盘变化）

## 尚未对齐（后续轮次）

**表单输入与滚动（M3.3/M3.4）**：`input`/`textarea` 已可点击置焦，但键盘打字、Tab 焦点序、
IME 组合路由与 `:focus-visible` 焦点环未接；容器滚动（`overflow:auto` 记 `scroll_y` +
滚轮按命中容器路由）未做，选项长列表超视口时只换展开方向、不滚动。
另：Markdown/SVG 预览（`PreviewPane` 当前为桩；插件预览器渲染函数已注册）、大文件标签的
UI 交互（换窗/查找面板入口待 EditorHost 桩替换）、i18n 全量。
桥命令面：**75/75 = 100%（A.24 收口，见台账）**；其中录音/转写/总结/翻译类
（`meetingSummarize`/`meetingTranslateSeg`/`meetingRetrySeg` + 采集域）**命令面已接线、
功能面依赖本包不含的音频采集与 ASR/LLM 组件**，按老架构「未配置」路径如实回包，不静默丢包。

## 已知观感差异（不是渲染故障）

窗口大面积深色 = **dark 主题 + 空文档**（老架构同为深色）。

- **打开文件后标签栏会出现该文件标签**（A.16 起 `fileOpened` 已贯通；`--shot-app-full`
  的 `startup_tab` 断言与打包版实测均通过）。空文档时显示空态遮罩（「暂无打开的文件」
  + 打开文件/新建文件按钮），与老架构一致。
- **编辑区底色是否铺满视口**仍待观感复核（老架构编辑器会铺满；列 R5 候选）。
- 大文件标签、Markdown 预览暂无 UI 入口（见上「尚未对齐」）。

## 目录

- `crabpad.exe`            主程序（bundle 经相对路径加载）
- `app-full-bundle.cjs`    真实 App.vue 整壳（默认）
- `chrome-bundle.cjs`      真实三件套（`--chrome-real` 中间态对照）
- `app-bundle.cjs`         App 骨架期占位三件套（`--app` 回归基线）
- `plugins\`               系统插件树（16 个内置语言插件：清单/脚本/Monarch 资源）
- `fonts\`                 随包 Noto Sans SC（OFL，系统无 CJK 时兜底）
- `Data\`                  便携数据根（settings/session/backup）

许可：本包代码随主仓许可；Noto Sans SC 见 fonts\OFL.txt（OFL）。
本地语音转写（内嵌 sherpa-onnx × SenseVoice）随包：许可见 asruntime\…\LICENSE 与
asr\models\sensevoice-small\licenses\SENSEVOICE_MODEL_LICENSE.txt（FunASR 模型协议）。
'@ | Out-File -FilePath (Join-Path $root 'README.md') -Encoding utf8

# 热修 §6.3 资产对账清单：exe 启动时按「当前加载的 bundle」在**同目录**查这份清单，
# sha256 不符即一次性弹窗拒绝加载。清单缺席 = 源码树布局（cargo run / --shot），
# exe 会跳过校验，所以开发链路不受任何影响。
$buildId = 'unknown'
$idFile = Join-Path $bundleDir 'build-id.txt'
if (Test-Path $idFile) { $buildId = (Get-Content -LiteralPath $idFile -Raw).Trim() }
# 清单交给**刚组好的包内 exe** 自己算：生成端与判定端从此共用 `crates/crabpad-runtime/src/sha256.rs` 一份实现。
# 旧口径在这里用 Get-FileHash 逐文件算哈希、再手写 JSON 拼接，与运行期 `sha256_hex`
# 是两套实现——换机器/换 PowerShell 版本就可能「清单说自己是对的、程序读不懂」，
# 而这正是 §6.3 要拦的那类错位；目录遍历、排序、跳过清单自身都挪进了 Rust（含单测）。
# 必须 Start-Process -Wait：crabpad.exe 是 windows 子系统（无控制台）程序，`& exe` 在
# PowerShell 里**不等退出**就返回，$LASTEXITCODE 还是 $null ⇒ 门控假报失败，
# 而清单其实已经写出来了（实测：抛错之后 stdout 才刷出「manifest: saved」）。
$manifestProc = Start-Process -FilePath (Join-Path $root 'crabpad.exe') `
    -ArgumentList @('--write-manifest', $root, '--build-id', $buildId,
                   '--generated-at', ([DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ssZ'))) `
    -NoNewWindow -Wait -PassThru
if ($manifestProc.ExitCode -ne 0) {
    throw "资产清单生成失败（exit=$($manifestProc.ExitCode)）——半套产物比没有产物更危险"
}

# zip
$zip = Join-Path $OutDir 'crabpad-vline.zip'
if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path $root -DestinationPath $zip

$size = (Get-ChildItem $root -Recurse | Measure-Object Length -Sum).Sum
Write-Output "package: $root ($([math]::Round($size/1MB,1)) MB, plugins=$pluginCount, monarch=$langCount, bundles=$($copied -join ',')) + zip → $zip"

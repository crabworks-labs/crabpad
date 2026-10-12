# App 打包（R1 更新）：新架构 CrabPad（V 线）自包含发行包。
# 产物 = target/dist-app/crabpad-vline/：
#   crabpad.exe          新架构主程序（gui-poc release 构建更名；零 WebView2 依赖）
#   app-full-bundle.cjs  真实 App.vue 整壳（MenuBar/TabBar/StatusBar + 真 stores
#                        + monaco shim + 内核桥）——R1 默认 chrome
#   chrome-bundle.cjs    真实三件套（R1-C 中间态，`--chrome-real` 用）
#   app-bundle.cjs       App 骨架期占位三件套（回归基线，`--app` 用）
#   lang\*.monarch.json  K4 高亮语言（16 内置语言）
#   fonts\               随包 Noto Sans SC 子集 + OFL 许可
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

@'
@echo off
rem 默认 = 真实 App.vue 整壳（R1）
start "" "%~dp0crabpad.exe" --app-full %*
'@ | Out-File -FilePath (Join-Path $root 'run.bat') -Encoding ascii

@'
# CrabPad（V 线架构预览包 · R1）

新架构 CrabPad——Rust 宿主 + QuickJS×Vue3 真实前端 + 自研编辑内核
（rope 事务撤销 / Monarch 高亮 / 大文件窗口调度）+ wgpu 渲染。
**零 WebView2 依赖、零 Chromium 分发**（系统 Runtime 也不需要）。

## 运行

双击 `run.bat`（或 `crabpad.exe --app-full`）。要求 Windows 10+ 与 Vulkan 运行时
（wgpu Vulkan 后端）。

`run.bat` 默认带 `--app-full` = **真实 App.vue 整壳**：菜单栏/标签栏/状态栏都是
主产品真实组件（源码零改动），经 chrome.webview 桥与宿主通信。

## 本轮（R1）已对齐的能力

- 真实 chrome：MenuBar（文件/编辑/视图/运行/工具/帮助 六菜单）+ StatusBar + 空态
- 桥通道：真实 `bridge/client.ts` 零改动，经 chrome.webview shim 收发（ready /
  settingsGet / recentFiles / pluginList 已实测自动发出）
- 文档模型：真实 `documents` store（1003 行零改动），其 ITextModel 由 **Rust rope
  内核**承载（monaco shim ↔ KernelBridge，同步通道）
- 编辑内核：rope + 撤销/重做事务 + Monarch 16 语言高亮 + 大文件窗口调度
- 文件 IO：编码探测（UTF-8/BOM/UTF-16LE/GBK）、BOM 显式位、宿主侧文件对话框
- 中文 IME 内联组合；高 DPI 随系统缩放

## 本轮尚未对齐（后续轮次）

设置面板、查找/替换面板、工作区侧栏、会话/备份恢复、格式化、预览、diff/merge、
插件体系、会议纪要系统。**这是新架构功能对齐的中间节点，不是完成态。**

## 目录

- `crabpad.exe`            主程序（chrome bundle 经相对路径加载）
- `app-full-bundle.cjs`    真实 App.vue 整壳（默认）
- `chrome-bundle.cjs`      真实三件套（`--chrome-real` 中间态对照）
- `app-bundle.cjs`         App 骨架期占位三件套（`--app` 回归基线）
- `lang\`                  Monarch 高亮语言（16 内置）
- `fonts\`                 随包 Noto Sans SC（OFL，系统无 CJK 时兜底）

许可：本包代码随主仓许可；Noto Sans SC 见 fonts\OFL.txt（OFL）。
whisper/sherpa 不在本包内（无 ASR 组件）。
'@ | Out-File -FilePath (Join-Path $root 'README.md') -Encoding utf8

# zip
$zip = Join-Path $OutDir 'crabpad-vline.zip'
if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path $root -DestinationPath $zip

$size = (Get-ChildItem $root -Recurse | Measure-Object Length -Sum).Sum
Write-Output "package: $root ($([math]::Round($size/1MB,1)) MB, lang=$langCount, bundles=$($copied -join ',')) + zip → $zip"

# App 骨架批次打包：新架构 CrabPad（V 线）自包含发行包。
# 产物 = target/dist-app/crabpad-vline/：
#   crabpad.exe        新架构主程序（gui-poc release 构建更名；零 WebView2 依赖）
#   app-bundle.cjs     chrome×Vue 组件包（exe 同目录优先加载）
#   lang\*.monarch.json  K4 高亮语言（16 内置语言）
#   fonts\             随包 Noto Sans SC 子集 + OFL 许可
#   run.bat / README.md
# 并打 zip。构建前置：cargo build --release --bin gui-poc --offline + node tools/build-ui.cjs
param([string]$OutDir = (Join-Path $PSScriptRoot '..\target\dist-app'))

$ErrorActionPreference = 'Stop'
$root = Join-Path $OutDir 'crabpad-vline'
$exe = Join-Path $PSScriptRoot '..\target\release\gui-poc.exe'
$bundle = Join-Path $PSScriptRoot '..\app-bundle.cjs'
$fontsSrc = Join-Path $PSScriptRoot '..\assets\fonts'
$pluginsSrc = Join-Path $PSScriptRoot '..\..\ui\public\plugins'

if (-not (Test-Path $exe)) { throw "release exe 缺失：先 cargo build --release --bin gui-poc" }
if (-not (Test-Path $bundle)) { throw "app-bundle.cjs 缺失：先 node tools/build-ui.cjs" }

if (Test-Path $root) { Remove-Item -Recurse -Force $root }
New-Item -ItemType Directory -Force -Path $root | Out-Null

Copy-Item $exe (Join-Path $root 'crabpad.exe')
Copy-Item $bundle (Join-Path $root 'app-bundle.cjs')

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
start "" "%~dp0crabpad.exe" %*
'@ | Out-File -FilePath (Join-Path $root 'run.bat') -Encoding ascii

@'
# CrabPad（V 线架构预览包）

新架构 CrabPad——Rust 宿主 + QuickJS×Vue3 chrome（菜单/标签/状态栏）+ 自研编辑器内核
（rope 事务撤销 / Monarch 高亮 / 大文件窗口调度）+ wgpu 渲染。**零 WebView2 依赖**。

## 运行

双击 `run.bat`（或直接 `crabpad.exe`）。要求 Windows 10+ 与 Vulkan 运行时
（wgpu Vulkan 后端；dx12 fallback 待后续批次回测）。

## 功能面（App 骨架批次）

- 文件：新建 / 打开 / 保存 / 另存为（编码探测 UTF-8/BOM/UTF-16LE/GBK，保存原编码写回）
- 编辑：撤销 / 重做 / 剪切 / 复制 / 粘贴（Win32 剪贴板）、拖选、行号点击跳行、滚轮/滚动条
- 标签：多标签（点击切换 / × 关闭）、脏标记（● + 标题 •）、关闭未保存确认（真实 MessageBox 组件）
- 帮助：关于（真实 AboutDialog 组件）
- 中文 IME 内联组合；高 DPI 随系统缩放
- 键位：Ctrl+N/O/S/Ctrl+Shift+S、Ctrl+Z/Y、Ctrl+X/C/V、Home/End/方向键、Esc 收弹层

## 目录

- `crabpad.exe` 主程序（单文件；chrome 组件包与高亮语言经相对路径加载）
- `app-bundle.cjs` chrome×Vue 组件包（QuickJS 装载）
- `lang\` Monarch 高亮语言（16 内置）
- `fonts\` 随包 Noto Sans SC（OFL，仅系统无 CJK 时兜底）

许可：本包代码随主仓许可；Noto Sans SC 见 fonts\OFL.txt（OFL）；
whisper/sherpa 不在本包内（编辑器预览包无 ASR 组件）。
'@ | Out-File -FilePath (Join-Path $root 'README.md') -Encoding utf8

# zip
$zip = Join-Path $OutDir 'crabpad-vline.zip'
if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path $root -DestinationPath $zip

$size = (Get-ChildItem $root -Recurse | Measure-Object Length -Sum).Sum
Write-Output "package: $root ($([math]::Round($size/1MB,1)) MB, lang=$langCount) + zip → $zip"

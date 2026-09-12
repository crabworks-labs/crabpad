# 构建 CrabPad 安装包：cargo release -> ISCC -> target\installer\CrabPad-Setup-1.0.0.exe
# 前置依赖：Inno Setup 6（ISCC.exe，支持 per-user 或机器级安装两种位置）
# 可选代码签名（门控）：设置环境变量 CRABPAD_SIGNTOOL_CMD 后启用，未设置则完全跳过、
# 与无证书的历史构建一致。值为普通命令行，采用 Inno SignTool 占位符约定（官方 isetup 文档）：
#   $q = 字面引号（包裹含空格的工具路径），$f = 待签文件（Inno 替换为带引号路径，命令必含）
# 启用后双层签名：先签内层 crabpad.exe，再以 /S 命令行定义工具 + /D 走 crabpad.iss 的
# #ifdef 门控，由 ISCC 签 setup.exe 及内嵌卸载器（ISCC 签名后自验，失败即中止）。
# 示例（CA 证书 + RFC3161 时间戳，时间戳必带——证书过期后历史签名不失效）：
#   $env:CRABPAD_SIGNTOOL_CMD = '$qC:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\signtool.exe$q sign /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 $f'
# Microsoft Trusted Signing 用户把命令换成 tsgtool（$q/$f 约定不变）即可。
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot

# 签名命令（可选门控）：空 = 本次构建不签名
$signCmd = $env:CRABPAD_SIGNTOOL_CMD

# 定位 ISCC.exe（优先 per-user 安装，其次机器级）
$isccCandidates = @(
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
    "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
    "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
)
$iscc = $isccCandidates | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw "未找到 ISCC.exe，请先安装 Inno Setup 6" }

Push-Location $root
try {
    # 本地语音识别随包资产（whisper.cpp 引擎 + ggml 模型，均 MIT；assets\asr\whisper
    # 为下载缓存不入库）：prepare 脚本幂等（已存在且 sha256 匹配则跳过下载），
    # 失败即中止——安装包承诺本地转写开箱即用
    & (Join-Path $PSScriptRoot "prepare-asr.ps1")
    if ($LASTEXITCODE -ne 0) { throw "prepare-asr failed（本地转写引擎/模型准备失败）" }

    cargo build --offline --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
} finally {
    Pop-Location
}

New-Item -ItemType Directory -Path (Join-Path $root "target\installer") -Force | Out-Null

# 内层 exe 先签再打包（ISCC 的 SignTool 只签 setup 外壳与内嵌卸载器，包内文件需单独签）；
# $q/$f 手工替换后经 cmd 执行（/s /c 含内层引号的整行命令为既定模式）
if ($signCmd) {
    $exe = Join-Path $root "target\release\crabpad.exe"
    $cmdline = $signCmd.Replace('$q', '"').Replace('$f', '"' + $exe + '"')
    cmd.exe /s /c "$cmdline"
    if ($LASTEXITCODE -ne 0) { throw "签名失败: $exe" }
}

# 外层 setup.exe：/S 命令行定义签名工具（纯本次调用生效，无注册表/IDE 残留），
# /D 传工具名走 crabpad.iss 的 #ifdef SignToolName 门控
$isccArgs = @()
if ($signCmd) {
    $isccArgs += "/DSignToolName=crabpad_sign"
    $isccArgs += "/Scrabpad_sign=$signCmd"
}
$isccArgs += (Join-Path $PSScriptRoot "crabpad.iss")
& $iscc @isccArgs | Out-Null
if ($LASTEXITCODE -ne 0) { throw "ISCC failed" }

$artifact = Join-Path $root "target\installer\CrabPad-Setup-1.0.0.exe"
if (-not (Test-Path $artifact)) { throw "未生成安装包: $artifact" }
Get-Item $artifact | Select-Object FullName, @{n="MB";e={[math]::Round($_.Length/1MB,2)}}

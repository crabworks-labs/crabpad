# 构建 CrabPad 安装包：cargo release -> ISCC -> target\installer\CrabPad-Setup-2.0.0.exe
# 前置依赖：Inno Setup 6（ISCC.exe，支持 per-user 或机器级安装两种位置）
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot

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
    cargo build --offline --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
} finally {
    Pop-Location
}

New-Item -ItemType Directory -Path (Join-Path $root "target\installer") -Force | Out-Null
& $iscc (Join-Path $PSScriptRoot "crabpad.iss") | Out-Null
if ($LASTEXITCODE -ne 0) { throw "ISCC failed" }

$artifact = Join-Path $root "target\installer\CrabPad-Setup-2.0.0.exe"
if (-not (Test-Path $artifact)) { throw "未生成安装包: $artifact" }
Get-Item $artifact | Select-Object FullName, @{n="MB";e={[math]::Round($_.Length/1MB,2)}}

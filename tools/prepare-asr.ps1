# prepare-asr.ps1 — 本地语音识别（whisper.cpp）随包资产准备脚本
#
# 用途：下载并校验 whisper.cpp 引擎与 ggml 模型到 assets\asr\whisper\，供
#   1) tools\build-installer.ps1 打包进安装器（{app}\asr\whisper\）
#   2) 开发/便携冒烟（拷贝到 exe 同目录 asr\whisper\）
# 幂等：目标文件存在且 sha256 匹配时跳过下载。
# 许可：whisper.cpp 引擎 MIT（ggml authors）；Whisper 模型权重 MIT（OpenAI）。
#   两份许可文本随捆绑目录分发（LICENSE-whisper.cpp.txt / LICENSE-openai-whisper.txt）。
#
# 环境变量：
#   CRABPAD_ASR_MIRROR = gh | ghproxy | hfmirror（默认自动：GitHub 直连失败自动切镜像；
#                        显式设置则只用指定源）
#
# 用法：powershell -ExecutionPolicy Bypass -File tools\prepare-asr.ps1
#   可选参数 -AssetsDir <path> 覆盖目标目录（默认 <repo>\assets\asr\whisper）

param(
    [string]$AssetsDir = ""
)

$ErrorActionPreference = "Stop"

# ---- 版本与校验和（升级时三处同步：URL 路径中的 tag、sha256、本注释） ----
# 引擎：whisper.cpp b5130（v1.9.4 之后的 CI 构建，API release latest tag）
# 模型：ggerganov/whisper.cpp@main 的 ggml-base-q5_1.bin（多语种；中文场景可换
#       ggml-small-q5_1.bin，约 190MB，同步修改下面的 URL 与 sha256 即可）
$WinTag   = "b5130"
$WinZipName = "whisper-bin-x64.zip"
$WinZipUrl  = "https://github.com/ggml-org/whisper.cpp/releases/download/$WinTag/$WinZipName"
$WinZipSha  = "F9EC6C52A2E949B62AB51FA21D0D497958F9E41C3010C157C4E42932D5316F3C"
$ModelName  = "ggml-base-q5_1.bin"
$ModelUrl   = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/$ModelName"
$ModelSha   = "422F1AE452ADE6F30A004D7E5C6A43195E4433BC370BF23FAC9CC591F01A8898"  # HF LFS OID（ggml-small-q5_1.bin 为 AE85E4A9…0411BB，换档时同步改 URL 与此值）
$LicenseCppUrl   = "https://raw.githubusercontent.com/ggml-org/whisper.cpp/$WinTag/LICENSE"
$LicenseOpenAiUrl = "https://raw.githubusercontent.com/openai/whisper/main/LICENSE"

# zip 内只需 server 运行子集（cli 备用排查用；DLL 为 CPU 后端按代际分发）
$ZipKeep = @(
    "Release/whisper-server.exe", "Release/whisper-cli.exe", "Release/whisper.dll",
    "Release/ggml.dll", "Release/ggml-base.dll",
    "Release/ggml-cpu-alderlake.dll", "Release/ggml-cpu-cannonlake.dll",
    "Release/ggml-cpu-cascadelake.dll", "Release/ggml-cpu-haswell.dll",
    "Release/ggml-cpu-icelake.dll", "Release/ggml-cpu-sandybridge.dll",
    "Release/ggml-cpu-skylakex.dll", "Release/ggml-cpu-sse42.dll",
    "Release/ggml-cpu-x64.dll"
)

# ---- 目录 ----
$RepoRoot = Split-Path -Parent $PSScriptRoot
if ($AssetsDir -eq "") { $AssetsDir = Join-Path $RepoRoot "assets\asr\whisper" }
New-Item -ItemType Directory -Force -Path $AssetsDir | Out-Null

function Get-FileSha256([string]$Path) {
    (Get-FileHash -Path $Path -Algorithm SHA256).Hash.ToUpperInvariant()
}

# 下载，带镜像回退：GitHub 直连失败自动切镜像（模型走 hf-mirror，其余走 ghproxy）
function Invoke-Download([string]$Url, [string]$Out, [int]$TimeoutSec = 900) {
    $mirror = $env:CRABPAD_ASR_MIRROR
    $urls = @($Url)
    if ($mirror -eq "hfmirror") {
        $urls = @($Url -replace '^https://huggingface\.co', 'https://hf-mirror.com')
    } elseif ($mirror -eq "ghproxy") {
        $urls = @("https://mirror.ghproxy.com/$Url")
    } elseif ($mirror -eq "") {
        if ($Url -like "https://huggingface.co/*") {
            $urls = @($Url, ($Url -replace '^https://huggingface\.co', 'https://hf-mirror.com'))
        }
        if ($Url -like "https://github.com/*" -or $Url -like "https://raw.githubusercontent.com/*") {
            $urls = @($Url) + @("https://mirror.ghproxy.com/$Url")
        }
    }
    foreach ($u in $urls) {
        try {
            Write-Host "GET $u"
            # -MaximumRetryCount PS5.1 不支持；用 curl.exe（Win10 1803+ 自带）保证重试与超时
            & curl.exe -sSL --retry 3 --connect-timeout 15 --max-time $TimeoutSec -o $Out $u
            if ($LASTEXITCODE -eq 0 -and (Test-Path $Out)) { return $true }
        } catch { Write-Warning "download failed: $u" }
    }
    return $false
}

# ---- 1. 引擎 zip：存在且校验通过则跳过；否则下载、校验、解压子集 ----
$zipPath = Join-Path $env:TEMP $WinZipName
$exePath = Join-Path $AssetsDir "whisper-server.exe"
$needExtract = $true
if ((Test-Path $exePath) -and (Test-Path (Join-Path $AssetsDir "whisper.dll"))) {
    Write-Host "[skip] engine already present in $AssetsDir"
    $needExtract = $false
} else {
    if ((Test-Path $zipPath) -and ((Get-FileSha256 $zipPath) -eq $WinZipSha)) {
        Write-Host "[skip] zip cached and verified"
    } else {
        if (-not (Invoke-Download $WinZipUrl $zipPath)) { throw "engine zip download failed" }
        $actual = Get-FileSha256 $zipPath
        if ($actual -ne $WinZipSha) { throw "engine zip sha256 mismatch: $actual" }
    }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [System.IO.Compression.ZipFile]::OpenRead($zipPath)
    try {
        foreach ($entry in $zip.Entries) {
            if (-not $ZipKeep.Contains($entry.FullName)) { continue }
            $dstName = Split-Path -Leaf $entry.FullName
            $dst = Join-Path $AssetsDir $dstName
            [System.IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $dst, $true)
            Write-Host "  extract $($entry.FullName) -> $dstName"
        }
    } finally { $zip.Dispose() }
    $needExtract = $false
}

# ---- 2. 模型：sha256 = HF LFS OID，脚本内置常量 + 落盘缓存双保险 ----
$modelPath = Join-Path $AssetsDir $ModelName
$oidCache  = Join-Path $AssetsDir "$ModelName.sha256"
if (Test-Path $modelPath) {
    $expect = $ModelSha
    if (Test-Path $oidCache) {
        $cached = (Get-Content $oidCache -Raw).Trim().ToUpperInvariant()
        if ($cached -match '^[0-9A-F]{64}$') { $expect = $cached }
    }
    $actual = Get-FileSha256 $modelPath
    if ($actual -ne $expect) { throw "model sha256 mismatch (expected $expect, got $actual) — delete and retry" }
    Write-Host "[skip] model present and verified"
} else {
    if (-not (Invoke-Download $ModelUrl $modelPath)) { throw "model download failed" }
    Set-Content -Path $oidCache -Value $ModelSha
    $actual = Get-FileSha256 $modelPath
    if ($actual -ne $ModelSha) { throw "model sha256 mismatch after download" }
    Write-Host "[ok] model downloaded and verified"
}

# ---- 3. 许可文本（MIT 要求保留版权与许可声明） ----
foreach ($spec in @(@($LicenseCppUrl, "LICENSE-whisper.cpp.txt"), @($LicenseOpenAiUrl, "LICENSE-openai-whisper.txt"))) {
    $dst = Join-Path $AssetsDir $spec[1]
    if (-not (Test-Path $dst)) {
        if (-not (Invoke-Download $spec[0] $dst 120)) { throw "license download failed: $($spec[1])" }
    }
}

Write-Host "`n[done] asr assets ready at $AssetsDir"
Get-ChildItem $AssetsDir | ForEach-Object { Write-Host ("  {0}  {1:N0} bytes" -f $_.Name, $_.Length) }

exit 0

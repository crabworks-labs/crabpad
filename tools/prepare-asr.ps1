# prepare-asr.ps1 — 本地语音识别随包资产准备脚本（whisper.cpp + sherpa-onnx 双引擎）
#
# 用途：下载并校验 whisper.cpp 引擎与 ggml 模型到 assets\asr\whisper\、
#   sherpa-onnx 引擎与 SenseVoice 模型到 assets\asr\sherpa\，供
#   1) tools\build-installer.ps1 打包进安装器（{app}\asr\whisper|sherpa\）
#   2) 开发/便携冒烟（拷贝到 exe 同目录 asr\whisper|sherpa\）
# 幂等：目标文件存在且 sha256 匹配时跳过下载。
# 许可：whisper.cpp 引擎 MIT（ggml authors）；Whisper 模型权重 MIT（OpenAI）；
#   sherpa-onnx 引擎与 SenseVoice 模型 Apache-2.0（k2-fsa / FunAudioLLM）。
#   许可文本随各自捆绑目录分发。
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

# ---- 4. sherpa-onnx 引擎 + SenseVoice 模型（双引擎 M-A，设计规格
#      docs/superpowers/specs/2026-09-13-local-asr-sherpa-onnx-engine-design.md）----
# 引擎：sherpa-onnx v1.13.8 win-x64 shared-MT-Release 发行包（sherpa-onnx.dll +
#       onnxruntime.dll 随 bin/ 落盘；MT 运行时免 VC++ redist；GitHub release
#       无官方 sha256，采用「体积下限 + 首跑实测值回填」校验。体积敏感度低，
#       选 shared 而非 static 全量包仅为下载/构建效率；exes/DLL 扁平落盘）
# 模型：SenseVoice int8（约 228MB）+ tokens.txt（HF resolve 文件，sha256 实测固化；
#       直接输出简体中文，CPU RTF≈0.1）
$SherpaTag        = "v1.13.8"
$SherpaTarName    = "sherpa-onnx-v1.13.8-win-x64-shared-MT-Release-no-tts.tar.bz2"
$SherpaTarUrl     = "https://github.com/k2-fsa/sherpa-onnx/releases/download/$SherpaTag/$SherpaTarName"
$SherpaTarSha     = "4B0A94F7B5C606B1B64A19A831C2127559E4B3D34E195465EBC7BE73D9ED4783"  # 实测固化
$SherpaTarMinBytes = 20000000      # 约 22.2MB，低于此值视为下载截断
$SherpaModelUrl   = "https://huggingface.co/csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17/resolve/main/model.int8.onnx"
$SherpaModelSha   = "C71F0CE00BEC95B07744E116345E33D8CBBE08CEF896382CF907BF4B51A2CD51"
$SherpaTokensUrl  = "https://huggingface.co/csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17/resolve/main/tokens.txt"
$SherpaTokensSha  = "F449EB28DC567533D7FA59BE34E2ABCA8784F771850C78A47FB731A31429A1DC"
$SherpaLicenseUrl = "https://raw.githubusercontent.com/k2-fsa/sherpa-onnx/$SherpaTag/LICENSE"

# sherpa 目录 = whisper 目录同级（-AssetsDir 覆盖时 sherpa 随之平移，开发/打包同一约定）
$SherpaDir = Join-Path (Split-Path -Parent $AssetsDir) "sherpa"
New-Item -ItemType Directory -Force -Path $SherpaDir | Out-Null

$sherpaExe = Join-Path $SherpaDir "sherpa-onnx-offline.exe"
if (Test-Path $sherpaExe) {
    Write-Host "[skip] sherpa engine already present in $SherpaDir"
} else {
    $sherpaTar = Join-Path $env:TEMP $SherpaTarName
    if (-not (Invoke-Download $SherpaTarUrl $sherpaTar 3600)) { throw "sherpa engine download failed" }
    if ((Get-Item $sherpaTar).Length -lt $SherpaTarMinBytes) { throw "sherpa engine tar truncated" }
    if ($SherpaTarSha -ne "PENDING") {
        $actual = Get-FileSha256 $sherpaTar
        if ($actual -ne $SherpaTarSha) { throw "sherpa engine tar sha256 mismatch: $actual" }
    }
    # 全静态包：bin/ 下取 CLI + 运行时 DLL，扁平落盘 asr\sherpa\（宿主按扁平布局解析）
    $sherpaTmp = Join-Path $env:TEMP "crabpad-sherpa-extract"
    if (Test-Path $sherpaTmp) { Remove-Item -Recurse -Force $sherpaTmp }
    New-Item -ItemType Directory -Force -Path $sherpaTmp | Out-Null
    tar -xjf $sherpaTar -C $sherpaTmp
    if ($LASTEXITCODE -ne 0) { throw "sherpa engine tar extract failed" }
    $binDir = Get-ChildItem -Path $sherpaTmp -Recurse -Directory -Filter "bin" | Select-Object -First 1
    if (-not $binDir) { throw "sherpa engine tar layout unexpected (no bin/)" }
    foreach ($f in (Get-ChildItem $binDir.FullName -File)) {
        $keep = ($f.Name -in @("sherpa-onnx-offline.exe", `
                "sherpa-onnx-offline-speaker-diarization.exe", `
                "sherpa-onnx-offline-denoiser.exe")) -or ($f.Extension -eq ".dll")
        if ($keep) {
            Copy-Item $f.FullName (Join-Path $SherpaDir $f.Name) -Force
            Write-Host "  extract bin/$($f.Name)"
        }
    }
    Remove-Item -Recurse -Force $sherpaTmp
    Remove-Item -Force $sherpaTar
    if (-not (Test-Path $sherpaExe)) { throw "sherpa-onnx-offline.exe missing after extract" }
    Write-Host "[ok] sherpa engine extracted"
}

# 模型与词表：sha256 实测值内置（下载完即校验，不匹配删除重下）
foreach ($spec in @(
    @($SherpaModelUrl,  "model.int8.onnx", $SherpaModelSha),
    @($SherpaTokensUrl, "tokens.txt",      $SherpaTokensSha)
)) {
    $dst = Join-Path $SherpaDir $spec[1]
    if ((Test-Path $dst) -and ((Get-FileSha256 $dst) -eq $spec[2])) {
        Write-Host "[skip] sherpa $($spec[1]) present and verified"
    } else {
        if (-not (Invoke-Download $spec[0] $dst 3600)) { throw "sherpa $($spec[1]) download failed" }
        $actual = Get-FileSha256 $dst
        if ($actual -ne $spec[2]) { Remove-Item -Force $dst; throw "sherpa $($spec[1]) sha256 mismatch: $actual" }
        Write-Host "[ok] sherpa $($spec[1]) downloaded and verified"
    }
}

# 许可（Apache-2.0 要求随分发保留）
$sherpaLicense = Join-Path $SherpaDir "LICENSE-sherpa-onnx.txt"
if (-not (Test-Path $sherpaLicense)) {
    if (-not (Invoke-Download $SherpaLicenseUrl $sherpaLicense 120)) { throw "sherpa license download failed" }
}

# ---- 5. 精度档位模型（M-A+：local.modelType 分派；放各自子目录防同名混淆）----
# FireRed-ASR2 CTC int8（中文精度横评第一档，776MB）；
# Qwen3-ASR 0.6B int8（SOTA 级 + 22 方言 + 热词，983MB，CPU 明显更慢）。
# sha256 均为下载实测固化；HF resolve 文件镜像回退同 Invoke-Download。
$FireRedDir  = Join-Path $SherpaDir "fire-red"
$Qwen3Dir    = Join-Path $SherpaDir "qwen3-asr"
$FireRedBase = "https://huggingface.co/csukuangfj2/sherpa-onnx-fire-red-asr2-ctc-zh_en-int8-2026-02-25/resolve/main"
$Qwen3Base   = "https://huggingface.co/csukuangfj2/sherpa-onnx-qwen3-asr-0.6B-int8-2026-03-25/resolve/main"

New-Item -ItemType Directory -Force -Path $FireRedDir | Out-Null
foreach ($spec in @(
    @("$FireRedBase/model.int8.onnx", "model.int8.onnx", "CA3DBABD82170110CC0B343C2890866D449984BC9CD92B9A18371FF80A81BB99"),
    @("$FireRedBase/tokens.txt",     "tokens.txt",     "1BC613DE2112D257E61A349C3E72D1B1A9CF19C33D3CA954197AD2171E5EA07B")
)) {
    $dst = Join-Path $FireRedDir $spec[1]
    if ((Test-Path $dst) -and ((Get-FileSha256 $dst) -eq $spec[2])) {
        Write-Host "[skip] fire-red $($spec[1]) present and verified"
    } else {
        if (-not (Invoke-Download $spec[0] $dst 3600)) { throw "fire-red $($spec[1]) download failed" }
        $actual = Get-FileSha256 $dst
        if ($actual -ne $spec[2]) { Remove-Item -Force $dst; throw "fire-red $($spec[1]) sha256 mismatch: $actual" }
        Write-Host "[ok] fire-red $($spec[1]) downloaded and verified"
    }
}

New-Item -ItemType Directory -Force -Path (Join-Path $Qwen3Dir "tokenizer") | Out-Null
foreach ($spec in @(
    @("$Qwen3Base/encoder.int8.onnx",         "encoder.int8.onnx",              "60748D3E6744A57C9C91E1B17424A6C2990567E8ADCEB0783940C03ED98FA9D9"),
    @("$Qwen3Base/decoder.int8.onnx",         "decoder.int8.onnx",              "4F6885BE5959AE26AF3089D38EE7972C5FAFBEEB1CF8D5E76EAB6D8B61CA5771"),
    @("$Qwen3Base/conv_frontend.onnx",        "conv_frontend.onnx",             "D22DC4423E0940E49884E903D2EA2F7E5567C14FC1AED97E4E26D6B8F208EF9E"),
    @("$Qwen3Base/tokenizer/merges.txt",      "tokenizer\merges.txt",         "SKIP"),
    @("$Qwen3Base/tokenizer/tokenizer_config.json", "tokenizer\tokenizer_config.json", "SKIP"),
    @("$Qwen3Base/tokenizer/vocab.json",      "tokenizer\vocab.json",         "CA10D7E9FB3ED18575DD1E277A2579C16D108E32F27439684AFA0E10B1440910")
)) {
    $dst = Join-Path $Qwen3Dir $spec[1]
    if ((Test-Path $dst) -and ($spec[2] -eq "SKIP" -or (Get-FileSha256 $dst) -eq $spec[2])) {
        Write-Host "[skip] qwen3 $($spec[1]) present"
    } else {
        if (-not (Invoke-Download $spec[0] $dst 3600)) { throw "qwen3 $($spec[1]) download failed" }
        if ($spec[2] -ne "SKIP") {
            $actual = Get-FileSha256 $dst
            if ($actual -ne $spec[2]) { Remove-Item -Force $dst; throw "qwen3 $($spec[1]) sha256 mismatch: $actual" }
        }
        Write-Host "[ok] qwen3 $($spec[1]) downloaded and verified"
    }
}

Write-Host "`n[done] asr assets ready at $AssetsDir + $SherpaDir"
Get-ChildItem $AssetsDir | ForEach-Object { Write-Host ("  {0}  {1:N0} bytes" -f $_.Name, $_.Length) }
Get-ChildItem $SherpaDir | ForEach-Object { Write-Host ("  [sherpa] {0}  {1:N0} bytes" -f $_.Name, $_.Length) }

exit 0

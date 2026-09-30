# prepare-fonts.ps1 — 下载随包兜底字体（M2.3 拍板：Noto Sans SC，SIL OFL 1.1）
# 用法：powershell -File tools\prepare-fonts.ps1
# 幂等：已存在且 sha256 匹配即跳过；CRABPAD_FONT_MIRROR 可指定备用源（拼文件名）。
# 产物：gui\assets\fonts\NotoSansSC[wght].ttf + OFL.txt（ttf 不入库，OFL 入库）。
# 注意：文件名含 [wght]，Test-Path/Get-FileHash 必须 -LiteralPath（[] 是通配符）。
$ErrorActionPreference = 'Stop'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$Root = Split-Path -Parent $PSScriptRoot
$Dir = Join-Path $Root 'gui\assets\fonts'
New-Item -ItemType Directory -Force -Path $Dir | Out-Null

# 固化哈希（2026-10-01 实测 jsdelivr @main 产物）
$FontName = 'NotoSansSC[wght].ttf'
$FontSha256 = 'a3041811a78c361b1de50f953c805e0244951c21c5bd412f7232ef0d899af0da'
$OflName = 'OFL.txt'
$OflSha256 = '1c05c68c34f9708415aada51f17e1b0092d2cea709bf4a94cd38114f9e73d7d9'
$RelPath = 'ofl/notosanssc'

function Get-File([string]$Name, [string]$Sha) {
    $dest = Join-Path $Dir $Name
    if ((Test-Path -LiteralPath $dest) -and ((Get-FileHash -LiteralPath $dest -Algorithm SHA256).Hash.ToLower() -eq $Sha)) {
        Write-Host "prepare-fonts: $Name 已存在且校验通过，跳过"
        return
    }
    $enc = [Uri]::EscapeDataString($Name)
    $urls = @()
    $mirror = $env:CRABPAD_FONT_MIRROR
    if ($mirror) { $urls += "$mirror/$RelPath/$enc" }
    $urls += "https://cdn.jsdelivr.net/gh/google/fonts@main/$RelPath/$enc"
    $urls += "https://raw.githubusercontent.com/google/fonts/main/$RelPath/$enc"
    $downloaded = $false
    foreach ($u in $urls) {
        try {
            Write-Host "prepare-fonts: 下载 $Name <- $u"
            Invoke-WebRequest -Uri $u -OutFile $dest -TimeoutSec 300 -UseBasicParsing
            $downloaded = Test-Path -LiteralPath $dest
            if ($downloaded) { break }
        } catch {
            Write-Host "prepare-fonts: 源失败：$u（$($_.Exception.Message)）"
        }
    }
    if (-not $downloaded) {
        throw "prepare-fonts: $Name 所有源下载失败"
    }
    $actual = (Get-FileHash -LiteralPath $dest -Algorithm SHA256).Hash.ToLower()
    if ($actual -ne $Sha) {
        throw "prepare-fonts: $Name sha256 不匹配（期望 $Sha 实得 $actual）"
    }
    Write-Host "prepare-fonts: $Name 校验通过"
}

Get-File $FontName $FontSha256
Get-File $OflName $OflSha256
Write-Host "prepare-fonts: 完成（$Dir）"

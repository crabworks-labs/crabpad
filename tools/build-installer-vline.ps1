# V 线安装包构建（热修 §6.3/§6.4 第 ⑤ 步）：ISCC 打 setup.exe。
# 前置：cargo build --release --bin crabpad + node tools/build-ui.cjs + tools/package-app.ps1
# （日常请直接用 `tools/build-all.ps1 -Installer`，它按序跑完 ①–⑤）
# 产物：target/installer/CrabPad-VLine-Setup-<version>.exe
param([string]$OutDir = '')
$ErrorActionPreference = 'Stop'
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
. (Join-Path $PSScriptRoot 'build-paths.ps1')
$paths = Resolve-BuildPaths $repoRoot $OutDir
$targetDir = $paths.Target

# 版本号单一来源 = Cargo.toml（老仓的「三处同步」在 V 线没有必要：exe 里无 VERSIONINFO）
$version = (Select-String -Path $paths.ProductManifest -Pattern '^version\s*=\s*"([^"]+)"' |
    Select-Object -First 1).Matches.Groups[1].Value
if (-not $version) { throw 'backend/Cargo.toml 里没读到 version' }

# 定位 ISCC.exe（per-user 安装优先，与主产品 build-installer.ps1 同一查找序）
$iscc = @(
    (Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 6\ISCC.exe'),
    "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
    (Join-Path $env:ProgramFiles 'Inno Setup 6\ISCC.exe')
) | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw '未找到 ISCC.exe，请先安装 Inno Setup 6（https://jrsoftware.org/isdl.php）' }

$pkg = $paths.Package
if (-not (Test-Path (Join-Path $pkg 'crabpad.exe'))) {
    throw "组包产物缺失：先跑 tools/package-app.ps1（当前查找路径 $pkg）"
}
# 清单缺失 = package-app 版本过旧；没有它装出去的包无法对账，直接拒
if (-not (Test-Path (Join-Path $pkg 'assets.manifest.json'))) {
    throw "assets.manifest.json 缺失：先跑 tools/package-app.ps1（资产对账是 §6.3 的硬验收项）"
}

$iss = Join-Path $PSScriptRoot 'crabpad-vline.iss'
Write-Output "iscc: $iscc  version=$version  pkg=$pkg"
& $iscc "/DMyAppVersion=$version" "/DPackageDir=$pkg" "/DInstallerDir=$($paths.Installer)" $iss
if ($LASTEXITCODE -ne 0) { throw "ISCC 失败（exit=$LASTEXITCODE）" }

$setup = Join-Path $targetDir "installer\CrabPad-VLine-Setup-$version.exe"
if (-not (Test-Path $setup)) { throw "ISCC 跑完但产物不在预期位置：$setup" }
$mb = [math]::Round((Get-Item $setup).Length / 1MB, 1)
Write-Output "installer: $setup ($mb MB)"

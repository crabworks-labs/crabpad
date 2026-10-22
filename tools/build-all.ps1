# V 线一键编译管线（热修 §6.4「新的编译程序」）：把原先「人记着的五步」固化成一条命令。
#
#   powershell -File tools/build-all.ps1              # ①–④：出可运行目录包 + zip
#   powershell -File tools/build-all.ps1 -Installer    # ①–⑤：再打 Inno 安装器
#   powershell -File tools/build-all.ps1 -Test         # 跑单测（默认不跑，release 前建议带上）
#
# 步骤与产物：
#   ① node tools/build-ui.cjs                  → 三档 bundle（*.cjs，首部戳 buildId）+ build-id.txt
#   ② node tools/vue-nativec/compile-styles.mjs → src/vline/native-styles.tbl（CSS 规则表，编译期内嵌）
#   ③ cargo build --release --bin gui-poc      → target/release/gui-poc.exe
#   ④ tools/package-app.ps1                    → target/dist-app/crabpad-vline/（外置资产 +
#                                                 assets.manifest.json 对账清单）+ zip
#   ⑤ tools/build-installer-vline.ps1          → target/installer/CrabPad-VLine-Setup-<ver>.exe
#
# 步骤间是真依赖（②的 tbl 与 ①的 bundle 都进 ③ 的构建输入/④ 的打包输入），故串行执行，
# 任一步非零退出立即中止——半套产物比没有产物更危险（清单与 exe 不同代 = 启动被 §6.3 拦下）。
param(
    [switch]$Installer,
    [switch]$Test,
    [switch]$SkipUi,
    [switch]$SkipStyles,
    [switch]$SkipPackage
)
$ErrorActionPreference = 'Stop'
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
Set-Location $repoRoot

function Invoke-Step([string]$name, [scriptblock]$body) {
    Write-Output ''
    Write-Output "=== [$name] ==="
    $t0 = Get-Date
    & $body
    if ($LASTEXITCODE -ne 0) { throw "$name 失败（exit=$LASTEXITCODE）" }
    Write-Output "--- [$name] 用时 $([math]::Round(((Get-Date) - $t0).TotalSeconds, 1))s"
}

if (-not $SkipUi) {
    Invoke-Step '1/5 前端 bundle（build-ui.cjs）' { node tools/build-ui.cjs }
}
if (-not $SkipStyles) {
    Invoke-Step '2/5 CSS 规则表（compile-styles）' { node tools/vue-nativec/compile-styles.mjs }
}
if ($Test) {
    Invoke-Step '3/5 单测' { cargo test --offline }
}
Invoke-Step '4/5 Rust release' { cargo build --offline --release --bin gui-poc }
if (-not $SkipPackage) {
    Invoke-Step '5/5 组包（package-app）' {
        powershell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'package-app.ps1')
    }
}
if ($Installer) {
    Invoke-Step '6 安装器（build-installer-vline）' {
        powershell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'build-installer-vline.ps1')
    }
}

$pkg = Join-Path $repoRoot 'target\dist-app\crabpad-vline'
Write-Output ''
Write-Output "可运行目录 = $pkg（双击 crabpad.exe 即真实整壳档，无需 run.bat）"
if ($Installer) {
    $version = (Select-String -Path (Join-Path $repoRoot 'Cargo.toml') -Pattern '^version\s*=\s*"([^"]+)"' |
        Select-Object -First 1).Matches.Groups[1].Value
    Write-Output "安装包     = $repoRoot\target\installer\CrabPad-VLine-Setup-$version.exe"
}

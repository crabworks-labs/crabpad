# V 线一键编译管线（热修 §6.4「新的编译程序」）：把原先「人记着的五步」固化成一条命令。
#
#   powershell -File tools/build-all.ps1              # ⓪–④：先清空构建目录，再出可运行目录包 + zip
#   powershell -File tools/build-all.ps1 -Installer    # ⓪–⑤：再打 Inno 安装器
#   powershell -File tools/build-all.ps1 -Test         # 跑单测（默认不跑，release 前建议带上）
#   powershell -File tools/build-all.ps1 -Checks       # 跑全套闸门（node tools/verify.cjs，默认不跑）
#   powershell -File tools/build-all.ps1 -SkipClean    # 保留增量缓存（赶时间用，见 ⓪ 说明）
#   node tools/clean-target.cjs                        # 散测/散跑后清理 target（2026-11-19 起
#                                                       # 保留 release+bundles+样式报告；--all 全清）
#
# 步骤与产物：
#   ⓪ cargo clean + 目录归零                     → 构建目录整份清空。产物只有 target/ 一处，
#                                                 故上一轮 dist-app、留底包与 --shot* 素材
#                                                 一并没掉——要留底请在发起编译前自行拷出
#   ① node tools/build-ui.cjs                  → 五档 bundle（target/bundles/*.cjs，首部戳 buildId）+ build-id.txt
#   ② cargo build --release --bin crabpad-tools → target/release/crabpad-tools.exe（工具壳，不进包）
#   ②b crabpad-tools.exe styles                → backend/crates/crabpad-runtime/src/vline/native-styles.tbl（编译期内嵌）
#   ②c node backend/tools/vue-nativec/extract-naive.mjs → 同目录 native-naive.tbl
#   ③ cargo build --release --workspace        → 所有产品、运行时与工具入口
#   ④ node tools/verify.cjs（仅 -Checks）      → 18 条闸门（含两处完整 Node 测试集），任一红即中止
#   ⑤ tools/package-app.ps1                   → target/dist-app/crabpad-vline/（外置资产 +
#                                                 assets.manifest.json 对账清单）+ zip
#   ⑥ tools/build-installer-vline.ps1         → target/installer/CrabPad-VLine-Setup-<ver>.exe
#
# ④ 放在 ⑤ 之前：闸门红了就别组包——打包一次 30+ MB，红产物还会以「上一代目录包」的形态
# 活到下一轮，正是 ⓪ 要防的那类骗人留底。
#
# 步骤间是真依赖（②b 的 tbl 与 ①的 bundle 都进 ③ 的构建输入/⑤ 的打包输入），故串行执行，
# 任一步非零退出立即中止——半套产物比没有产物更危险（清单与 exe 不同代 = 启动被 §6.3 拦下）。
#
# ⓪ 每次先清空是刻意的：增量构建会留下**上一代的散装产物**（陈旧 BMP/PNG 目检素材、
# 旧 buildId 的 bundle 副本、上一版 dist-app），热修 §6.5 血训就是"拿陈旧 PNG 判像素，
# 修复没生效被误判成生效"。代价是 release 全量重编（依赖在 ~/.cargo 缓存里，仍 --offline
# 可编）；真要赶时间用 -SkipClean，但那一轮的目检素材与对账清单不可信，别拿来收口。
param(
    [switch]$Installer,
    [switch]$Test,
    [switch]$Checks,
    [switch]$SkipUi,
    [switch]$SkipStyles,
    [switch]$SkipPackage,
    [switch]$SkipClean
)
$ErrorActionPreference = 'Stop'
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
. (Join-Path $PSScriptRoot 'build-paths.ps1')
$paths = Resolve-BuildPaths $repoRoot
$targetDir = $paths.Target
$env:CARGO_TARGET_DIR = $targetDir
Set-Location $repoRoot

function Invoke-Step([string]$name, [scriptblock]$body) {
    Write-Output ''
    Write-Output "=== [$name] ==="
    $t0 = Get-Date
    & $body
    if ($LASTEXITCODE -ne 0) { throw "$name 失败（exit=$LASTEXITCODE）" }
    Write-Output "--- [$name] 用时 $([math]::Round(((Get-Date) - $t0).TotalSeconds, 1))s"
}

if (-not $SkipClean) {
    Invoke-Step '0 清空构建目录' {
        if (Test-Path $targetDir) {
            # cargo clean 走它自己的记账删除（长路径 .fingerprint/incremental 由它处理），
            # 删完再兜一层：非 cargo 产物（dist-app、--shot* 落盘的 BMP/PNG）不在它账上。
            Assert-PlainBuildTree $targetDir
            cargo clean --offline
            if ($LASTEXITCODE -ne 0) { throw "cargo clean 失败（exit=$LASTEXITCODE）" }
            if (Test-Path $targetDir) { Remove-Item -LiteralPath $targetDir -Recurse -Force }
            # 真清干净才算成——静默残留会让下一轮"全量构建"其实是增量
            if (Test-Path $targetDir) { throw "构建目录未清空：$targetDir（请关闭占用 exe 的进程）" }
        }
        $LASTEXITCODE = 0
    }
}

$env:TEMP = Join-Path $targetDir 'tmp'
$env:TMP = $env:TEMP
New-Item -ItemType Directory -Force -Path $env:TEMP | Out-Null

if (-not $SkipUi) {
    Invoke-Step '1 前端 bundle（build-ui.cjs）' { node tools/build-ui.cjs }
}
if (-not $SkipStyles) {
    # ⓪ 把 target/ 整份清空，工具壳也在被清之列，故 styles 之前必须先把它编出来——
    # 否则这一步要么找不到 exe，要么更糟：跑到**上一代**的 tools exe（判据已过期却全绿）。
    Invoke-Step '2 工具壳（crabpad-tools）' { cargo build --offline --locked --release --bin crabpad-tools }
    Invoke-Step '2b CSS 规则表（crabpad-tools styles）' {
        $toolsExe = Join-Path $targetDir 'release\crabpad-tools.exe'
        & $toolsExe styles
    }
    Invoke-Step '2c Naive 规则表（extract-naive）' { node backend/tools/vue-nativec/extract-naive.mjs }
}
if ($Test) {
    Invoke-Step '单测（-Test）' { cargo test --offline --locked --release --workspace --lib -- --test-threads=1 }
}
Invoke-Step '3 Rust release' { cargo build --offline --locked --release --workspace }
Invoke-Step '3b Bundle 清单（seal-bundles.cjs）' { node tools/seal-bundles.cjs }
if ($Checks) {
    # verify.cjs 自己逐条打印退出码/verdict 并以「失败项数」决定退出码；这里只认它的终态退出码。
    Invoke-Step '4 全套闸门（verify.cjs）' { node tools/verify.cjs }
}
if (-not $SkipPackage) {
    Invoke-Step '5 组包（package-app）' {
        powershell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'package-app.ps1')
    }
}
if ($Installer) {
    Invoke-Step '6 安装器（build-installer-vline）' {
        powershell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'build-installer-vline.ps1')
    }
}

$pkg = $paths.Package
Write-Output ''
Write-Output "可运行目录 = $pkg（双击 crabpad.exe 即真实整壳档，无需 run.bat）"
if ($Installer) {
    $version = (Select-String -Path (Join-Path $repoRoot 'backend/Cargo.toml') -Pattern '^version\s*=\s*"([^"]+)"' |
        Select-Object -First 1).Matches.Groups[1].Value
    Write-Output "安装包     = $(Join-Path $paths.Installer "CrabPad-VLine-Setup-$version.exe")"
}

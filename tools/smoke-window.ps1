# smoke-window.ps1 — 活窗口冒烟一条命令
#   （原 smoke-app-window.ps1 + smoke-vline-window.ps1 合并；判据在 winprobe-lib.ps1）
#
# 为什么合并：两个脚本除「argv」和「标题判据」外逐字相同（起进程 → 等 → 找可见窗 →
# 判标题 → WM_CLOSE → 判退出码 0），而且都用 `$p.MainWindowHandle` 找窗——那正是
# probe-window-style 自己的头注释写过的误判来源（winit 事件循环另有不可见消息窗，
# MainWindowHandle 不保证是应用主窗）。四份复制粘贴里藏着两套不同的窗判据，
# 比单点缺陷危险：改对了 smoke 那侧，capture 那侧还在用错的。
#
# 用法：
#   pwsh -File tools/smoke-window.ps1                  # 缺省 -Suite app-full（R1 交付档）
#   pwsh -File tools/smoke-window.ps1 -Suite app       # App 骨架期占位三件套
#   pwsh -File tools/smoke-window.ps1 -Suite vline     # 五例组件窗（含 scaffold，标题逐字对账）
#   pwsh -File tools/smoke-window.ps1 -Suite all       # 收口档：以上全跑
#   pwsh -File tools/smoke-window.ps1 -Exe <打包 exe>  # 打包产物复测
param(
    [string]$Exe = '',
    [ValidateSet('app-full', 'app', 'vline', 'all')][string]$Suite = 'app-full',
    [int]$WaitSec = 6
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'winprobe-lib.ps1')

$Exe = Resolve-ReleaseExe -Exe $Exe
# 工作目录统一取 exe 同目录。原两个 smoke 一个用 exe 目录、一个用其父目录，
# 差别只是巧合：bundle 解析只看 exe 同目录与 CARGO_MANIFEST_DIR，与 cwd 无关
# （src/main.rs 的 vue/ui/app-full 三条 bundle 定位皆如此）。定死一个口径，
# 免得下一次「换目录跑不通」被当成窗口问题去查。
$workingDir = Split-Path $Exe -Parent

# Title 为空 = 只要求「含 CrabPad」（整壳标题会随 dirty 标记变，逐字判据抓不住）；
# 给了 Title = 逐字相等（V 线各组件各建一窗，contains 判据会把「开错窗」放过）
$cases = @()
if ($Suite -in @('app-full', 'all')) {
    $cases += @{ Label = 'app-full'; Mode = @('--app-full'); Title = ''; Wait = $WaitSec }
}
if ($Suite -in @('app', 'all')) {
    $cases += @{ Label = 'app'; Mode = @('--app'); Title = ''; Wait = $WaitSec }
}
if ($Suite -in @('vline', 'all')) {
    $cases += @(
        @{ Label = 'about';    Mode = @('--vline-ui', 'about');    Title = '关于 CrabPad — V 线';      Wait = 5 },
        @{ Label = 'mbox';     Mode = @('--vline-ui', 'mbox');     Title = 'MessageBox 弹窗 — CrabPad V 线'; Wait = 5 },
        @{ Label = 'banner';   Mode = @('--vline-ui', 'banner');   Title = '恢复横幅 — CrabPad V 线';  Wait = 5 },
        @{ Label = 'fileicon'; Mode = @('--vline-ui', 'fileicon'); Title = '文件图标 — CrabPad V 线';  Wait = 5 },
        @{ Label = 'scaffold'; Mode = @('--vline-ui', 'scaffold'); Title = 'CrabPad component scaffold'; Wait = 5 }
    )
}

$failed = @()
foreach ($case in $cases) {
    # UseShellExecute=false 走 CreateProcess：ShellExecute 会对未签名的新构建 exe 弹
    # 「打开文件 - 安全警告」（360/附件管理器）；且 PS 5.1 的 -NoNewWindow 返回对象
    # ExitCode 恒为 $null，故直接起 ProcessStartInfo
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $Exe
    $psi.Arguments = ($case.Mode -join ' ')
    $psi.WorkingDirectory = $workingDir
    $psi.UseShellExecute = $false
    $p = [System.Diagnostics.Process]::Start($psi)
    try {
        Start-Sleep -Seconds $case.Wait
        $p.Refresh()
        if ($p.HasExited) { throw "PID $($p.Id) 提前退出（exit=$($p.ExitCode)）" }

        $hits = @(Get-CrabPadWindows -ProcessId ([uint32]$p.Id) |
            Where-Object { -not $case.Title -or $_.Title -eq $case.Title })
        if ($hits.Count -eq 0) {
            # FAIL 自带归因：把「看见了哪些窗」打出来，否则一次标题改名只会得到
            # 「has no visible window」，分不清是没建窗、还是标题不匹配
            $all = @(Get-TopLevelWindows -ProcessId ([uint32]$p.Id))
            $seen = ($all | ForEach-Object { "'$($_.Title)' vis=$($_.Visible) class=$($_.Class)" }) -join ' / '
            $want = if ($case.Title) { "标题逐字等于 [$($case.Title)]" } else { '标题含 CrabPad' }
            throw "找不到$want 的可见顶层窗（顶层窗 $($all.Count) 个：$seen）"
        }
        $w = $hits[0]
        Write-Output "LIVE $($case.Label): PID=$($p.Id) HWND=$($w.Hwnd) class=$($w.Class) title='$($w.Title)' window=$($w.Window) client=$($w.Client)"
        Send-WmClose -Hwnd $w.Hwnd
        if (-not $p.WaitForExit(15000)) { throw 'WM_CLOSE 后 15s 未退出' }
        if ($p.ExitCode -ne 0) { throw "WM_CLOSE 异常退出码 $($p.ExitCode)" }
        Write-Output "PASS $($case.Label): WM_CLOSE 退出码 0"
    } catch {
        $failed += $case.Label
        Write-Output "FAIL $($case.Label): $_"
    } finally {
        $p.Refresh()
        if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force }
        $p.Dispose()
    }
}

if ($failed.Count -gt 0) {
    Write-Output "smoke-window: suite=$Suite 失败 $($failed.Count)/$($cases.Count)（$($failed -join ', ')）"
    exit 1
}
Write-Output "smoke-window: suite=$Suite PASS $($cases.Count)/$($cases.Count)"

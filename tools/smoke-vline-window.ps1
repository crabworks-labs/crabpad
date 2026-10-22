# 启动明确构建出的 release exe，验证真实窗口常驻、标题和 WM_CLOSE 生命周期。
param([string]$Exe = '')

# 构建产物根：融合后 target/ 在仓库内（2026-10-20 起构建缓存已回到仓库 `target/`）；
# 仍优先尊重 CARGO_TARGET_DIR，未设则回退仓库内 target。
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $repoRoot 'target' }
if (-not $Exe) { $Exe = Join-Path $targetDir 'release\gui-poc.exe' }

$ErrorActionPreference = 'Stop'
$Exe = (Resolve-Path $Exe).Path
$workingDir = Split-Path (Split-Path $Exe -Parent) -Parent
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class GuiSmokeWindow {
    [DllImport("user32.dll", SetLastError = true)]
    public static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll", EntryPoint = "PostMessageW", SetLastError = true)]
    public static extern bool PostMessage(IntPtr hwnd, uint message, IntPtr wParam, IntPtr lParam);
}
'@

$cases = @(
    @{ Component = 'about'; Title = '关于 CrabPad — V 线' },
    @{ Component = 'mbox'; Title = 'MessageBox 弹窗 — CrabPad V 线' },
    @{ Component = 'banner'; Title = '恢复横幅 — CrabPad V 线' },
    @{ Component = 'fileicon'; Title = '文件图标 — CrabPad V 线' }
)
foreach ($case in $cases) {
    $process = Start-Process -FilePath $Exe -ArgumentList @('--vline-ui', $case.Component) -WorkingDirectory $workingDir -PassThru
    try {
        Start-Sleep -Seconds 5
        $process.Refresh()
        if ($process.HasExited) { throw "$($case.Component): PID $($process.Id) exited early ($($process.ExitCode))" }
        $hwnd = $process.MainWindowHandle
        if ($hwnd -eq [IntPtr]::Zero -or -not [GuiSmokeWindow]::IsWindowVisible($hwnd)) {
            throw "$($case.Component): PID $($process.Id) has no visible window"
        }
        if ($process.MainWindowTitle -ne $case.Title) {
            throw "$($case.Component): unexpected title [$($process.MainWindowTitle)]"
        }
        Write-Output "LIVE $($case.Component): PID=$($process.Id), HWND=$hwnd, title=$($process.MainWindowTitle)"
        if (-not [GuiSmokeWindow]::PostMessage($hwnd, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)) {
            throw "$($case.Component): WM_CLOSE failed"
        }
        if (-not $process.WaitForExit(15000)) { throw "$($case.Component): WM_CLOSE did not exit" }
        if ($process.ExitCode -ne 0) { throw "$($case.Component): abnormal exit $($process.ExitCode)" }
        Write-Output "PASS $($case.Component): WM_CLOSE exit code 0"
    } finally {
        $process.Refresh()
        if (-not $process.HasExited) { Stop-Process -Id $process.Id -Force }
        $process.Dispose()
    }
}

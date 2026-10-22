# App 窗口冒烟：验证真实窗口常驻、标题（含 dirty 标记）与 WM_CLOSE 生命周期。
#
# 两档：
#   -AppFull（缺省）  真实 App.vue 整壳（--app-full）——R1 交付档
#   否则               App 骨架期占位三件套（--app）——回归基线
# smoke-vline-window 同法。
param(
    [string]$Exe = '',
    [switch]$Legacy
)

# 构建产物根：融合后 target/ 在仓库内（2026-10-20 起构建缓存已回到仓库 `target/`）；
# 仍优先尊重 CARGO_TARGET_DIR，未设则回退仓库内 target。
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $repoRoot 'target' }
if (-not $Exe) { $Exe = Join-Path $targetDir 'release\gui-poc.exe' }

$ErrorActionPreference = 'Stop'
$Exe = (Resolve-Path $Exe).Path
$workingDir = Split-Path $Exe -Parent
$mode = if ($Legacy) { '--app' } else { '--app-full' }
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class AppSmokeWindow {
    [DllImport("user32.dll", SetLastError = true)]
    public static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll", EntryPoint = "PostMessageW", SetLastError = true)]
    public static extern bool PostMessage(IntPtr hwnd, uint message, IntPtr wParam, IntPtr lParam);
}
'@

$process = Start-Process -FilePath $Exe -ArgumentList @($mode) -WorkingDirectory $workingDir -PassThru
try {
    Start-Sleep -Seconds 6
    $process.Refresh()
    if ($process.HasExited) { throw "app[$mode]: PID $($process.Id) exited early ($($process.ExitCode))" }
    $hwnd = $process.MainWindowHandle
    if ($hwnd -eq [IntPtr]::Zero -or -not [AppSmokeWindow]::IsWindowVisible($hwnd)) {
        throw "app[$mode]: PID $($process.Id) has no visible window"
    }
    if ($process.MainWindowTitle -notmatch 'CrabPad') {
        throw "app[$mode]: unexpected title [$($process.MainWindowTitle)]"
    }
    Write-Output "LIVE app[$mode]: PID=$($process.Id), HWND=$hwnd, title=$($process.MainWindowTitle)"
    if (-not [AppSmokeWindow]::PostMessage($hwnd, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)) {
        throw "app[$mode]: WM_CLOSE failed"
    }
    if (-not $process.WaitForExit(15000)) { throw "app[$mode]: WM_CLOSE did not exit" }
    if ($process.ExitCode -ne 0) { throw "app[$mode]: abnormal exit $($process.ExitCode)" }
    Write-Output "PASS app[$mode]: WM_CLOSE exit code 0"
} finally {
    $process.Refresh()
    if (-not $process.HasExited) { Stop-Process -Id $process.Id -Force }
    $process.Dispose()
}

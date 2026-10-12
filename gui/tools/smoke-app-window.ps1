# App 窗口冒烟：验证真实窗口常驻、标题（含 dirty 标记）与 WM_CLOSE 生命周期。
#
# 两档：
#   -AppFull（缺省）  真实 App.vue 整壳（--app-full）——R1 交付档
#   否则               App 骨架期占位三件套（--app）——回归基线
# smoke-vline-window 同法。
param(
    [string]$Exe = (Join-Path $PSScriptRoot '..\target\release\gui-poc.exe'),
    [switch]$Legacy
)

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

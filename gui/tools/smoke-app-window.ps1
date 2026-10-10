# App 骨架批次窗口冒烟：--app 起新架构 app（chrome×Vue + EditorSurface + 宿主服务），
# 验证真实窗口常驻、标题（含 dirty 标记）与 WM_CLOSE 生命周期（smoke-vline-window 同法）。
param([string]$Exe = (Join-Path $PSScriptRoot '..\target\release\gui-poc.exe'))

$ErrorActionPreference = 'Stop'
$Exe = (Resolve-Path $Exe).Path
$workingDir = Split-Path (Split-Path $Exe -Parent) -Parent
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

$process = Start-Process -FilePath $Exe -ArgumentList @('--app') -WorkingDirectory $workingDir -PassThru
try {
    Start-Sleep -Seconds 6
    $process.Refresh()
    if ($process.HasExited) { throw "app: PID $($process.Id) exited early ($($process.ExitCode))" }
    $hwnd = $process.MainWindowHandle
    if ($hwnd -eq [IntPtr]::Zero -or -not [AppSmokeWindow]::IsWindowVisible($hwnd)) {
        throw "app: PID $($process.Id) has no visible window"
    }
    if ($process.MainWindowTitle -ne '未命名 — CrabPad') {
        throw "app: unexpected title [$($process.MainWindowTitle)] (expected 未命名 — CrabPad)"
    }
    Write-Output "LIVE app: PID=$($process.Id), HWND=$hwnd, title=$($process.MainWindowTitle)"
    if (-not [AppSmokeWindow]::PostMessage($hwnd, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)) {
        throw "app: WM_CLOSE failed"
    }
    if (-not $process.WaitForExit(15000)) { throw "app: WM_CLOSE did not exit" }
    if ($process.ExitCode -ne 0) { throw "app: abnormal exit $($process.ExitCode)" }
    Write-Output "PASS app: WM_CLOSE exit code 0"
} finally {
    $process.Refresh()
    if (-not $process.HasExited) { Stop-Process -Id $process.Id -Force }
    $process.Dispose()
}

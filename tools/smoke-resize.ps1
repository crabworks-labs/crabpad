# 冒烟辅助：以隔离便携模式启动 crabpad（exe 同目录 Data\portable.marker），
# 并把主窗口调到指定尺寸（外部尺寸，客户区约小 10x10）。
# 用法：smoke-resize.ps1 -W 1600 -H 900 [-WorkDir <dir>] [-NoLaunch] [-Pid <procId>]
param(
  [Parameter(Mandatory=$true)][int]$W,
  [Parameter(Mandatory=$true)][int]$H,
  [string]$WorkDir = "$env:TEMP\crabpad-smoke-ui",
  [switch]$NoLaunch,
  [int]$ProcId = 0
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$exeSrc = Join-Path $repo "target\release\crabpad.exe"
if (-not (Test-Path $exeSrc)) { throw "exe missing: $exeSrc" }
New-Item -ItemType Directory -Force -Path $WorkDir | Out-Null
if (-not $NoLaunch) {
  Copy-Item -Force $exeSrc (Join-Path $WorkDir "crabpad.exe")
}
New-Item -ItemType Directory -Force -Path (Join-Path $WorkDir "Data") | Out-Null
New-Item -ItemType File -Force -Path (Join-Path $WorkDir "Data\portable.marker") | Out-Null

if ($ProcId -eq 0) {
  $p = Start-Process -FilePath (Join-Path $WorkDir "crabpad.exe") -WorkingDirectory $WorkDir -PassThru
  Start-Sleep -Milliseconds 3000
  $procId = $p.Id
}

Add-Type @"
using System;
using System.Runtime.InteropServices;
public class Win {
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hWnd, IntPtr a, int X, int Y, int cx, int cy, uint f);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r);
  [DllImport("shcore.dll")] public static extern int SetProcessDpiAwareness(int value);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
}
"@
[Win]::SetProcessDpiAwareness(2) | Out-Null  # PROCESS_PER_MONITOR_DPI_AWARE：坐标即物理像素
$proc = Get-Process -Id $procId
$h = $proc.MainWindowHandle
if ($h -eq [IntPtr]::Zero) { Start-Sleep -Milliseconds 1500; $proc.Refresh(); $h = $proc.MainWindowHandle }
if ($h -eq [IntPtr]::Zero) { throw "no main window for pid $procId" }
[Win]::ShowWindow($h, 9) | Out-Null  # SW_RESTORE
[Win]::SetWindowPos($h, [IntPtr]::Zero, 40, 40, $W, $H, 0x0004 -bor 0x0040) | Out-Null # NOZORDER|NOACTIVATE? keep simple
Start-Sleep -Milliseconds 1200
$rect = New-Object Win+RECT
[Win]::GetClientRect($h, [ref]$rect) | Out-Null
Write-Output "pid=$procId hwnd=$h client=$($rect.R - $rect.L)x$($rect.B - $rect.T)"

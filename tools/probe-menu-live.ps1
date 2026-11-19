# 活窗口菜单抓取（2026-10-31 菜单阴影批诊断工具）：
# 启动真实 crabpad.exe → 找窗 → 模拟点击「文件」菜单标题 → 等浮层 → BitBlt 桌面真值
# 抓窗口区域 PNG → WM_CLOSE 收尾。用法：
#   powershell -File tools/probe-menu-live.ps1 [-Out target\webref\live-menu.png] [-ClickX 98] [-ClickY 20]
# ClickX/ClickY = 菜单标题点击点相对窗口客户区左上角的**逻辑** px（缺省 = 文件）。
# 血训对照：启动走 Process+UseShellExecute=false（防 ShellExecute 弹未签名警告）；
# BitBlt 桌面真值（PrintWindow 对无边框 winit 窗会合成不存在的系统标题栏）；
# PS5.1 中文注释必须 UTF-8 带 BOM；Get-CrabPadWindow 返回 IntPtr（hwnd），
# Send-WmClose 收 -Hwnd（不是 PID）——传错会把真实错误吞在 finally 里。

param(
  [string]$Out = "target\webref\live-menu.png",
  [int]$ClickX = 98,
  [int]$ClickY = 20,
  [int]$WaitOpenMs = 1200,
  [switch]$HoverOnly,
  [switch]$EnterMeeting
)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\winprobe-lib.ps1"

Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class LiveProbe {
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr extra);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref POINT p);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  public static void Click(int x, int y) {
    SetCursorPos(x, y);
    mouse_event(0x0002, 0, 0, 0, UIntPtr.Zero);
    mouse_event(0x0004, 0, 0, 0, UIntPtr.Zero);
  }
}
"@
[LiveProbe]::SetProcessDPIAware() | Out-Null

$exe = Resolve-ReleaseExe
$psi = New-Object System.Diagnostics.ProcessStartInfo
$psi.FileName = $exe
$psi.UseShellExecute = $false
$psi.WorkingDirectory = (Split-Path $exe)
$p = [System.Diagnostics.Process]::Start($psi)
$hwnd = [IntPtr]::Zero
try {
  for ($i = 0; $i -lt 40; $i++) {
    Start-Sleep -Milliseconds 500
    $hwnd = Get-CrabPadWindow -ProcessId ([uint32]$p.Id)
    if ($hwnd -ne [IntPtr]::Zero) { break }
  }
  if ($hwnd -eq [IntPtr]::Zero) { throw "crabpad main window not found (PID=$($p.Id))" }
  Start-Sleep -Milliseconds 2500

  $origin = New-Object LiveProbe+POINT
  $origin.X = 0; $origin.Y = 0
  [LiveProbe]::ClientToScreen($hwnd, [ref]$origin) | Out-Null
  $g = [System.Drawing.Graphics]::FromHwnd($hwnd)
  $dpi = $g.DpiX / 96.0
  $g.Dispose()
  Write-Host "probe-menu-live: dpi=$dpi hwnd=$hwnd origin=($($origin.X),$($origin.Y))"

  # 分步移入：产生真实 mousemove 流（瞬移一次可能丢 hover 链）
  $tx = $origin.X + [int]($ClickX * $dpi)
  $ty = $origin.Y + [int]($ClickY * $dpi)
  $sx = $origin.X + 40; $sy = $origin.Y + [int]($ClickY * $dpi)
  for ($i = 1; $i -le 8; $i++) {
    $nx = $sx + [int](($tx - $sx) * $i / 8)
    [LiveProbe]::SetCursorPos($nx, $ty) | Out-Null
    Start-Sleep -Milliseconds 30
  }
  if (-not $HoverOnly) {
    Start-Sleep -Milliseconds 350   # 悬停语义落地（悬停开→首次按下不收的守卫以此为前提）
    [LiveProbe]::Click($tx, $ty)
  }
  Start-Sleep -Milliseconds $WaitOpenMs
  if ($EnterMeeting) {
    # 工具菜单（第 5 个标题，逻辑 x≈430）→ 点「会议纪要」项（第一项，标题下 ~35px）
    [LiveProbe]::Click($origin.X + [int](430 * $dpi), $origin.Y + [int](20 * $dpi))
    Start-Sleep -Milliseconds 700
    [LiveProbe]::Click($origin.X + [int](430 * $dpi), $origin.Y + [int](55 * $dpi))
    Start-Sleep -Milliseconds 1500
    # 再点文件菜单，看是否被会议层遮住
    [LiveProbe]::Click($origin.X + [int](98 * $dpi), $origin.Y + [int](20 * $dpi))
    Start-Sleep -Milliseconds 900
  } else {
  # 悬停第一个选项行（菜单顶 ≈ 标题栏底，行高 ~34 逻辑 px）——hover 高亮入画
  [LiveProbe]::SetCursorPos($origin.X + [int]($ClickX * $dpi), $origin.Y + [int](($ClickY + 35) * $dpi)) | Out-Null
  Start-Sleep -Milliseconds 400
  }

  $r = New-Object LiveProbe+RECT
  [LiveProbe]::GetWindowRect($hwnd, [ref]$r) | Out-Null
  $w = $r.R - $r.L; $h = $r.B - $r.T
  $bmp = New-Object System.Drawing.Bitmap($w, $h)
  $g2 = [System.Drawing.Graphics]::FromImage($bmp)
  $g2.CopyFromScreen($r.L, $r.T, 0, 0, (New-Object System.Drawing.Size($w, $h)))
  $g2.Dispose()
  $outAbs = Join-Path (Get-Location) $Out
  $dir = Split-Path $outAbs
  if (-not (Test-Path $dir)) { New-Item -ItemType Directory -Path $dir | Out-Null }
  $bmp.Save($outAbs, [System.Drawing.Imaging.ImageFormat]::Png)
  $bmp.Dispose()
  Write-Host "probe-menu-live: saved $Out ($w x $h)"
  # 第二时刻抓拍（浮层是否瞬时开又收）
  Start-Sleep -Milliseconds 900
  $out2 = $Out -replace '\.png$', '-t2.png'
  $out2Abs = Join-Path (Get-Location) $out2
  $bmp2 = New-Object System.Drawing.Bitmap($w, $h)
  $g3 = [System.Drawing.Graphics]::FromImage($bmp2)
  $g3.CopyFromScreen($r.L, $r.T, 0, 0, (New-Object System.Drawing.Size($w, $h)))
  $g3.Dispose()
  $bmp2.Save($out2Abs, [System.Drawing.Imaging.ImageFormat]::Png)
  $bmp2.Dispose()
  Write-Host "probe-menu-live: saved $out2"
} finally {
  if ($p -and -not $p.HasExited) {
    try {
      if ($hwnd -ne [IntPtr]::Zero) { Send-WmClose $hwnd | Out-Null }
      if (-not $p.WaitForExit(5000)) { $p.Kill() }
    } catch {
      try { $p.Kill() } catch {}
    }
  }
}

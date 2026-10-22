# 窗口样式探针（R6/A.8）：列出一个进程的**全部**顶层窗口 —— 类名/标题/rect/样式位。
#
# 为什么需要：`$p.MainWindowHandle` 只给一个句柄，曾据此误判「无边框不生效」——
# 必须看到全部顶层窗口（winit 事件循环另有不可见消息窗；多 handler 可能各建一窗）
# 才能判定样式探针读到的是不是应用主窗。样式位解读：
#   WS_CAPTION   0x00C00000（系统标题栏；无边框应为 0）
#   WS_THICKFRAME 0x00040000（可缩放边框）
#   WS_POPUP     0x80000000
# 用法：pwsh -File tools/probe-window-style.ps1 -Exe <exe> [-Args '--app-full'] [-WaitSec 4]
param(
    [Parameter(Mandatory = $true)][string]$Exe,
    [string]$Args = '--app-full',
    [int]$WaitSec = 4
)
Add-Type @"
using System;using System.Text;using System.Collections.Generic;using System.Runtime.InteropServices;
public class WinEnum {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern int GetWindowLong(IntPtr h, int i);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassNameW(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  public static string Rects(IntPtr h) {
    RECT w, c; GetWindowRect(h, out w); GetClientRect(h, out c);
    return string.Format("{0}x{1}|{2}x{3}", w.R - w.L, w.B - w.T, c.R - c.L, c.B - c.T);
  }
  public static List<string> ForPid(uint want) {
    var outp = new List<string>();
    EnumWindows((h, l) => {
      uint pid; GetWindowThreadProcessId(h, out pid);
      if (pid != want) return true;
      var t = new StringBuilder(256); GetWindowTextW(h, t, 256);
      var c = new StringBuilder(256); GetClassNameW(h, c, 256);
      RECT r; GetWindowRect(h, out r);
      int s = GetWindowLong(h, -16);
      outp.Add(string.Format("{0}|{1}|{2}|{3}|{4}x{5}|0x{6:X8}",
        h.ToInt64(), c.ToString(), t.ToString(), IsWindowVisible(h) ? "vis" : "hid",
        r.R - r.L, r.B - r.T, s));
      return true;
    }, IntPtr.Zero);
    return outp;
  }
}
"@
$p = Start-Process -FilePath $Exe -ArgumentList $Args -PassThru
Start-Sleep -Seconds $WaitSec
$p.Refresh()
Write-Host ("探针进程 PID={0} 状态={1}" -f $p.Id, $(if ($p.HasExited) { "已退出" } else { "存活" }))
$rows = [WinEnum]::ForPid([uint32]$p.Id)
Write-Host ("顶层窗口数 = {0}" -f $rows.Count)
$main = $null
foreach ($row in $rows) {
    $f = $row -split '\|'
    $s = [Convert]::ToInt64($f[5], 16)
    Write-Host ("  hwnd={0} class={1} title='{2}' {3} {4}" -f $f[0], $f[1], $f[2], $f[3], $f[4])
    Write-Host ("      style={0}  CAPTION={1} THICKFRAME={2} POPUP={3} SYSMENU={4}" -f $f[5],
        (($s -band 0x00C00000) -ne 0), (($s -band 0x00040000) -ne 0),
        (($s -band 0x80000000) -ne 0), (($s -band 0x00080000) -ne 0))
    if ($f[3] -eq 'vis' -and $f[2] -like '*CrabPad*' -and $null -eq $main) { $main = [IntPtr][int64]$f[0] }
}
if ($main) {
    # 关键判据：**窗口 rect vs 客户区 rect**。样式位不足以判定——winit 0.30 的
    # decorations(false) 会保留 WS_CAPTION 位而改用 DWM 隐藏边框，故只读样式位
    # 会误判「无边框不生效」。真正可观测的是：有系统标题栏时窗口 rect 比客户区
    # 高出「标题栏+边框」（100% DPI 约 31px + 8px），无边框时二者相等。
    $rc = ([WinEnum]::Rects($main)) -split '\|'
    $wo = $rc[0] -split 'x'; $co = $rc[1] -split 'x'
    $dh = [int]$wo[1] - [int]$co[1]
    Write-Host ("  -- 主窗 rect={0} 客户区={1} 边框差高度={2}px --" -f $rc[0], $rc[1], $dh)
    Write-Host ("  无边框判定（边框差高度 < 8px）= {0}" -f ($dh -lt 8))
    Write-Host "  -- 对可见 CrabPad 窗发 WM_CLOSE --"
    [WinEnum]::PostMessage($main, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
}
if (-not $p.WaitForExit(6000)) { Write-Host "  WM_CLOSE 后未退出（超时）"; $p.Kill() } else { Write-Host ("  WM_CLOSE 退出码 = {0}" -f $p.ExitCode) }

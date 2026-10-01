# enumerate top-level windows: class / title / visible / rect
Add-Type @"
using System;
using System.Text;
using System.Collections.Generic;
using System.Runtime.InteropServices;
public class E {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc f, IntPtr l);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassNameW(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  public static List<string> Found = new List<string>();
  public static uint TargetPid;
  public static bool Cb(IntPtr h, IntPtr l) {
    uint pid; GetWindowThreadProcessId(h, out pid);
    if (pid != TargetPid) return true;
    var cls = new StringBuilder(256); GetClassNameW(h, cls, 256);
    var txt = new StringBuilder(256); GetWindowTextW(h, txt, 256);
    Found.Add(string.Format("hwnd={0} visible={1} class={2} title={3}", h, IsWindowVisible(h), cls, txt));
    return true;
  }
}
"@
$p = Get-Process embed-poc -ErrorAction Stop
[E]::TargetPid = $p.Id
[E]::EnumWindows([E+EnumProc][E]::Cb, [IntPtr]::Zero) | Out-Null
[E]::Found | ForEach-Object { Write-Output $_ }

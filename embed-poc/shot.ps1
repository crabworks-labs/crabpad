# embed-poc smoke v2: Get-Process MainWindowHandle -> capture shot -> WM_CLOSE
param([string]$OutPng = "shot.png")
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Text;
using System.Runtime.InteropServices;
public class W {
  [DllImport("user32.dll", CharSet = CharSet.Unicode)]
  public static extern IntPtr FindWindowW(string cls, string title);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool SendMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern int GetClassNameW(IntPtr h, [MarshalAs(UnmanagedType.LPWStr)] StringBuilder s, int n);
  public struct RECT { public int L, T, R, B; }
}
"@
$h = [W]::FindWindowW($null, "embed-poc host")
if ($h -eq [IntPtr]::Zero) { Write-Output "SHOT_FAIL: window not found"; exit 1 }
$sb = New-Object System.Text.StringBuilder 256
[W]::GetClassNameW($h, $sb, 256) | Out-Null
Write-Output "class=$($sb.ToString())"
[W]::SetForegroundWindow($h) | Out-Null
Start-Sleep -Milliseconds 600
$r = New-Object W+RECT
[W]::GetWindowRect($h, [ref]$r) | Out-Null
$wd = $r.R - $r.L; $ht = $r.B - $r.T
$bmp = New-Object System.Drawing.Bitmap($wd, $ht)
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.CopyFromScreen($r.L, $r.T, 0, 0, $bmp.Size)
$bmp.Save($OutPng, [System.Drawing.Imaging.ImageFormat]::Png)
$g.Dispose(); $bmp.Dispose()
Write-Output "SHOT_OK ${wd}x${ht} -> $OutPng"
[W]::SendMessageW($h, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
Write-Output "WM_CLOSE sent"

param(
    [string]$Exe = '',
    [string]$Mode = '--app-full',
    [string]$Out = '',
    [int]$WaitSec = 7
)

# 构建产物根：融合后 target/ 在仓库内（2026-10-20 起构建缓存已回到仓库 `target/`）；
# 仍优先尊重 CARGO_TARGET_DIR，未设则回退仓库内 target。
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $repoRoot 'target' }
if (-not $Exe) { $Exe = Join-Path $targetDir 'release\gui-poc.exe' }
if (-not $Out) { $Out = Join-Path $targetDir 'shot-app\window-content.png' }

# 真实窗口**自身内容**取像：PrintWindow(PW_RENDERFULLCONTENT) 只抓该窗口的
# 客户区合成结果，不碰桌面像素（避免拍到用户桌面）。用途：窗口档（draw_to_surface，
# 交换链）与离屏档（read_offscreen）是两条路——需要独立取证窗口是不是黑的。
$ErrorActionPreference = 'Stop'

function TestMostlyDark($bmp) {
    # 采样：若 >85% 采样点为 (0,0,0) 判「全黑图」（PrintWindow 抓不到 GPU 内容的特征）
    $black = 0; $total = 0
    for ($y = 0; $y -lt $bmp.Height; $y += 11) {
        for ($x = 0; $x -lt $bmp.Width; $x += 11) {
            $c = $bmp.GetPixel($x, $y); $total++
            if ($c.R -eq 0 -and $c.G -eq 0 -and $c.B -eq 0) { $black++ }
        }
    }
    if ($total -eq 0) { return $true }
    return ($black / $total) -gt 0.85
}
$Exe = (Resolve-Path $Exe).Path
$Out = [System.IO.Path]::GetFullPath($Out)

Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
public static class WinShot {
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
    public delegate bool EnumProc(IntPtr h, IntPtr p);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr p);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr h, System.Text.StringBuilder s, int n);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassNameW(IntPtr h, System.Text.StringBuilder s, int n);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint flags);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);

    public static List<IntPtr> TopLevel(uint pid) {
        var list = new List<IntPtr>();
        EnumWindows((h, p) => { uint w; GetWindowThreadProcessId(h, out w); if (w == pid) list.Add(h); return true; }, IntPtr.Zero);
        return list;
    }
}
'@

function Describe([IntPtr]$h) {
    $t = New-Object System.Text.StringBuilder 256; [void][WinShot]::GetWindowTextW($h, $t, 256)
    $c = New-Object System.Text.StringBuilder 256; [void][WinShot]::GetClassNameW($h, $c, 256)
    $r = New-Object WinShot+RECT; [void][WinShot]::GetClientRect($h, [ref]$r)
    "hwnd=$h class=$($c.ToString()) title='$($t.ToString())' visible=$([WinShot]::IsWindowVisible($h)) client=$($r.R)x$($r.B)"
}

$p = Start-Process -FilePath $Exe -ArgumentList @($Mode) -WorkingDirectory (Split-Path $Exe -Parent) -PassThru
try {
    Start-Sleep -Seconds $WaitSec
    $p.Refresh()
    if ($p.HasExited) { throw "窗口进程提前退出：exit=$($p.ExitCode)" }

    $target = [IntPtr]::Zero
    foreach ($h in [WinShot]::TopLevel([uint32]$p.Id)) {
        $line = Describe $h
        Write-Output "  win: $line"
        if ($line -match "visible=True" -and $line -match "CrabPad") { $target = $h }
    }
    if ($target -eq [IntPtr]::Zero) { throw '未找到可见的 CrabPad 顶层窗口' }

    $r = New-Object WinShot+RECT
    $w = 0; $h2 = 0
    # 尺寸取数重试：窗口刚建好时 GetClientRect/GetWindowRect 可能瞬时返回 0
    for ($i = 0; $i -lt 10; $i++) {
        [void][WinShot]::GetWindowRect($target, [ref]$r)
        $w = $r.R - $r.L; $h2 = $r.B - $r.T
        if ($w -le 0 -or $h2 -le 0) {
            $cr = New-Object WinShot+RECT
            [void][WinShot]::GetClientRect($target, [ref]$cr)
            $w = $cr.R; $h2 = $cr.B
        }
        if ($w -gt 0 -and $h2 -gt 0) { break }
        Start-Sleep -Milliseconds 500
    }
    if ($w -le 0 -or $h2 -le 0) { throw "窗口尺寸取数失败: ${w}x${h2}" }

    $bmp = New-Object System.Drawing.Bitmap $w, $h2
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $hdc = $g.GetHdc()
    # PW_RENDERFULLCONTENT(0x2)：DWM 合成的 GPU 内容也抓（普通 PrintWindow 对
    # 交换链/GPU 窗口常返回黑图，1 与 2 都试，取非黑的那张）
    $ok1 = [WinShot]::PrintWindow($target, $hdc, 1)
    $g.ReleaseHdc($hdc); $g.Dispose()
    $dark1 = TestMostlyDark $bmp

    $bmp2 = New-Object System.Drawing.Bitmap $w, $h2
    $g2 = [System.Drawing.Graphics]::FromImage($bmp2)
    $hdc2 = $g2.GetHdc()
    $ok2 = [WinShot]::PrintWindow($target, $hdc2, 2)
    $g2.ReleaseHdc($hdc2); $g2.Dispose()
    $dark2 = TestMostlyDark $bmp2
    Write-Output "PrintWindow flags=1 ok=$ok1 mostlyDark=$dark1 | flags=2 ok=$ok2 mostlyDark=$dark2"

    $final = if ($dark1 -and -not $dark2) { $bmp2 } else { $bmp }
    $final.Save($Out, [System.Drawing.Imaging.ImageFormat]::Png)
    Write-Output "client=${w}x${h2} saved=$Out"
    $bmp.Dispose(); $bmp2.Dispose()

    [void][WinShot]::PostMessage($target, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
    [void]$p.WaitForExit(12000)
} finally {
    $p.Refresh()
    if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force }
    $p.Dispose()
}
# Real Win32 input and client-only desktop BitBlt evidence for the scaffold.
# Requires an already-built release binary and matching --shot-ui references.
# Never builds or generates references. Run on an unlocked, unobstructed desktop.
# Targets and viewport are physical 1x pixels: do NOT multiply by monitor DPI.
# PrintWindow is deliberately not used (it is not desktop pixel truth).
# Default relative paths resolve against the repository, not the caller's cwd.
# Example: pwsh -File tools/probe-scaffold-live.ps1 -WaitSec 40 -SettleMs 1200
# Closed reuses updated (Count 1); restored/final reuse final (Count 2).
# Small state ROIs are mandatory: a 1% whole-controls tolerance alone can hide
# a no-op increment. Missing/stale/indistinguishable reference inputs fail closed.
[CmdletBinding()]
param(
    [string]$Exe = '',
    [string]$Prefix = 'target/verify/shot-ui',
    [string]$OutDir = 'target/verify/live-scaffold',
    [ValidateRange(1, 300)][int]$WaitSec = 40,
    [ValidateRange(100, 10000)][int]$SettleMs = 1000,
    [ValidateRange(1, 60)][int]$CloseWaitSec = 12
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2.0
. (Join-Path $PSScriptRoot 'winprobe-lib.ps1')
Add-Type -AssemblyName System.Drawing

if (-not ('CrabPadScaffoldLive' -as [type])) {
    # Explicit references replace Add-Type's defaults in pwsh. Retain the framework
    # reference set plus Drawing's implementation dependencies (split in .NET 10).
    $references = @('System.Drawing')
    $frameworkRefs = Join-Path $PSHOME 'ref'
    if (Test-Path -LiteralPath $frameworkRefs -PathType Container) {
        $references = @(Get-ChildItem $frameworkRefs -Filter '*.dll' | ForEach-Object FullName) +
            @([System.Drawing.Bitmap].Assembly.Location) +
            @(Get-ChildItem $PSHOME -Filter 'System.Private.Windows*.dll' | ForEach-Object FullName)
    }
    Add-Type -ReferencedAssemblies $references -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
public static class CrabPadScaffoldLive {
    [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
    [StructLayout(LayoutKind.Sequential)] public struct MONITORINFO {
        public int Size; public RECT Monitor, Work; public uint Flags;
    }
    public sealed class Diff { public long Changed, Total; public int Max; }
    [DllImport("user32.dll", SetLastError=true)] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern bool IsProcessDPIAware();
    [DllImport("user32.dll", SetLastError=true)] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll", SetLastError=true)] public static extern bool GetClientRect(IntPtr h, out RECT r);
    [DllImport("user32.dll", SetLastError=true)] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll", SetLastError=true)] public static extern bool ClientToScreen(IntPtr h, ref POINT p);
    [DllImport("user32.dll", EntryPoint="GetWindowLongW")] public static extern int GetWindowLong(IntPtr h, int index);
    [DllImport("user32.dll", SetLastError=true)] public static extern bool AdjustWindowRectEx(ref RECT r, uint style, bool menu, uint exStyle);
    [DllImport("user32.dll")] public static extern IntPtr GetMenu(IntPtr h);
    [DllImport("user32.dll", SetLastError=true)] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int height, uint flags);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern IntPtr MonitorFromWindow(IntPtr h, uint flags);
    [DllImport("user32.dll", CharSet=CharSet.Unicode, SetLastError=true)] public static extern bool GetMonitorInfoW(IntPtr monitor, ref MONITORINFO info);
    [DllImport("user32.dll", SetLastError=true)] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll", SetLastError=true)] public static extern bool GetCursorPos(out POINT p);
    [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(POINT p);
    [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr h, uint flags);
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr extra);
    [DllImport("user32.dll")] public static extern IntPtr GetDC(IntPtr h);
    [DllImport("user32.dll")] public static extern int ReleaseDC(IntPtr h, IntPtr dc);
    [DllImport("gdi32.dll", SetLastError=true)] public static extern bool BitBlt(IntPtr dst, int x, int y, int w, int h, IntPtr src, int sx, int sy, uint op);
    [DllImport("dwmapi.dll")] public static extern int DwmFlush();
    public static void Check(bool ok, string operation) {
        if (!ok) throw new Win32Exception(Marshal.GetLastWin32Error(), operation);
    }
    public static void Capture(string path, int x, int y, int w, int h) {
        using (var bitmap = new Bitmap(w, h, PixelFormat.Format32bppArgb))
        using (var graphics = Graphics.FromImage(bitmap)) {
            IntPtr source = GetDC(IntPtr.Zero);
            if (source == IntPtr.Zero) throw new InvalidOperationException("GetDC(desktop) failed");
            IntPtr dest = IntPtr.Zero;
            try {
                dest = graphics.GetHdc();
                Check(BitBlt(dest, 0, 0, w, h, source, x, y, 0x40CC0020), "BitBlt(client)");
            } finally {
                if (dest != IntPtr.Zero) graphics.ReleaseHdc(dest);
                ReleaseDC(IntPtr.Zero, source);
            }
            bitmap.Save(path, ImageFormat.Png);
        }
    }
    public static void CheckImage(string path) {
        using (var bitmap = new Bitmap(path)) {
            if (bitmap.Width != 960 || bitmap.Height != 640)
                throw new InvalidOperationException(path + " frame=" + bitmap.Width + "x" + bitmap.Height + " expected=960x640");
        }
    }
    public static Diff Compare(string actual, string expected, int x, int y, int w, int h) {
        using (var a = new Bitmap(actual))
        using (var b = new Bitmap(expected)) {
            if (a.Width != 960 || a.Height != 640 || b.Width != 960 || b.Height != 640)
                throw new InvalidOperationException("comparison requires two 960x640 frames: " + actual + " / " + expected);
            if (x < 0 || y < 0 || w <= 0 || h <= 0 || x + w > 960 || y + h > 640)
                throw new InvalidOperationException("invalid comparison ROI");
            var result = new Diff();
            for (int py = y; py < y + h; py++) for (int px = x; px < x + w; px++) {
                Color ca = a.GetPixel(px, py), cb = b.GetPixel(px, py);
                int delta = Math.Max(Math.Abs((int)ca.R - cb.R), Math.Max(Math.Abs((int)ca.G - cb.G), Math.Abs((int)ca.B - cb.B)));
                result.Total++;
                if (delta > 12) result.Changed++;
                result.Max = Math.Max(result.Max, delta);
            }
            return result;
        }
    }
}
'@
}

$repo = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
function Resolve-ProbePath([string]$Path) {
    if ([string]::IsNullOrWhiteSpace($Path)) { throw 'Empty path is not allowed' }
    if (-not [IO.Path]::IsPathRooted($Path)) { $Path = Join-Path $repo $Path }
    return [IO.Path]::GetFullPath($Path)
}
$Prefix = Resolve-ProbePath $Prefix
$OutDir = Resolve-ProbePath $OutDir
# Evidence is a build/runtime artifact. Do not accidentally overwrite source/docs.
$targetRoot = (Resolve-ProbePath 'target').TrimEnd('\', '/') + [IO.Path]::DirectorySeparatorChar
if (-not $OutDir.StartsWith($targetRoot, [StringComparison]::OrdinalIgnoreCase)) {
    throw "OutDir must be inside repository target/: $OutDir"
}
if ($Exe) { $Exe = Resolve-ProbePath $Exe }
$Exe = Resolve-ReleaseExe -Exe $Exe
$targetsPath = "${Prefix}-scaffold-targets.json"
if (-not (Test-Path -LiteralPath $targetsPath -PathType Leaf)) { throw "Missing targets: $targetsPath (generate matching --shot-ui references first)" }
$targets = [IO.File]::ReadAllText($targetsPath) | ConvertFrom-Json
function Get-Pair($Object, [string]$Name) {
    $property = $Object.PSObject.Properties[$Name]
    if ($null -eq $property) { throw "Missing targets field: $Name" }
    $items = @($property.Value)
    if ($items.Count -ne 2) { throw "Invalid targets field $Name (expected [x,y])" }
    $values = @()
    foreach ($item in $items) {
        $number = [double]$item
        if ($null -eq $item -or [double]::IsNaN($number) -or [double]::IsInfinity($number)) { throw "Invalid numeric target: $Name" }
        $values += $number
    }
    return $values
}
$viewport = @(Get-Pair $targets 'viewport')
if ($viewport[0] -ne 960 -or $viewport[1] -ne 640) { throw "viewport=$($viewport -join ',') expected=960,640 physical pixels" }
$points = @{}
foreach ($name in @('increment', 'switch', 'select', 'option', 'open', 'close', 'delay', 'cancelDelay', 'message', 'messageClose')) {
    $xy = @(Get-Pair $targets $name)
    if ($xy[0] -lt 0 -or $xy[0] -ge 960 -or $xy[1] -lt 0 -or $xy[1] -ge 640) { throw "Target outside client: $name=$($xy -join ',')" }
    $points[$name] = @([int][Math]::Floor($xy[0]), [int][Math]::Floor($xy[1]))
}
$regionProperty = $targets.PSObject.Properties['regions']
if ($null -eq $regionProperty -or $null -eq $regionProperty.Value) { throw 'Missing targets.regions (count/switchState/selection/switch are required)' }
$regions = @{}
foreach ($name in @('count', 'switchState', 'selection', 'switch', 'delayedCount', 'message', 'messageSuccessIcon', 'messageCloseIcon')) {
    $property = $regionProperty.Value.PSObject.Properties[$name]
    if ($null -eq $property) { throw "Missing targets.regions.$name" }
    $raw = @($property.Value)
    if ($raw.Count -ne 4) { throw "Invalid regions.$name (expected [x,y,w,h])" }
    $values = @()
    foreach ($item in $raw) {
        $number = [double]$item
        if ($null -eq $item -or [double]::IsNaN($number) -or [double]::IsInfinity($number)) { throw "Invalid regions.$name number" }
        $values += $number
    }
    if ($values[0] -lt 0 -or $values[1] -lt 0 -or $values[2] -le 0 -or $values[3] -le 0 -or
        $values[0] + $values[2] -gt 960 -or $values[1] + $values[3] -gt 640) { throw "Invalid regions.$name bounds=$($values -join ',')" }
    # Pixel coverage of the exact supplied rectangle, not a large guessed ROI.
    $x = [int][Math]::Floor($values[0]); $y = [int][Math]::Floor($values[1])
    $regions[$name] = @($x, $y, ([int][Math]::Ceiling($values[0] + $values[2]) - $x), ([int][Math]::Ceiling($values[1] + $values[3]) - $y))
}
$refs = @{}
foreach ($name in @('0', 'select', 'updated', 'overlay', 'final', 'timer', 'message-base', 'message-open', 'message-closed')) {
    $path = "${Prefix}-scaffold-${name}.png"
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { throw "Missing reference: $path" }
    [CrabPadScaffoldLive]::CheckImage($path)
    $refs[$name] = $path
}
$controls = @(25, 25, 420, 400)
$full = @(0, 0, 960, 640)
# The centered 360px dialog must be visible here; complements the whole-frame test.
$dialogCenter = @(300, 280, 360, 80)
$script:Checks = 0
$script:Failures = 0
$script:InputSteps = 0
function Compare-Region([string]$Actual, [string]$Expected, [int[]]$Rect) {
    return [CrabPadScaffoldLive]::Compare($Actual, $Expected, $Rect[0], $Rect[1], $Rect[2], $Rect[3])
}
function Assert-Pixels([string]$Label, [string]$Actual, [string]$Expected, [int[]]$Rect, [double]$Tolerance) {
    $diff = Compare-Region $Actual $Expected $Rect
    $allowed = [long][Math]::Floor($diff.Total * $Tolerance)
    $ok = $diff.Changed -le $allowed
    $script:Checks++
    if (-not $ok) { $script:Failures++ }
    $verdict = if ($ok) { 'PASS' } else { 'FAIL' }
    Write-Host ("live-scaffold: {0} {1} changed={2}/{3} max={4} allowed={5} delta>12 roi=[{6}] frame=960x640 expected={7}" -f
        $Label, $verdict, $diff.Changed, $diff.Total, $diff.Max, $allowed, ($Rect -join ','), $Expected)
}
# Reference distinguishability is itself checked, so permissive/small ROIs cannot
# silently accept Count 0/1/2, a wrong switch state, selection, or absent dialog.
foreach ($signal in @(
    @{ Name='count-0-1'; A='0'; B='updated'; Rect=$regions['count']; Tolerance=0.003 },
    @{ Name='count-1-2'; A='updated'; B='final'; Rect=$regions['count']; Tolerance=0.003 },
    @{ Name='switch-state'; A='0'; B='updated'; Rect=$regions['switchState']; Tolerance=0.003 },
    @{ Name='switch-control'; A='0'; B='updated'; Rect=$regions['switch']; Tolerance=0.003 },
    @{ Name='selection'; A='select'; B='updated'; Rect=$regions['selection']; Tolerance=0.003 },
    @{ Name='dialog-center'; A='updated'; B='overlay'; Rect=$dialogCenter; Tolerance=0.003 }
)) {
    $d = Compare-Region $refs[$signal.A] $refs[$signal.B] $signal.Rect
    $limit = [long][Math]::Floor($d.Total * $signal.Tolerance)
    $ok = $d.Changed -gt (2 * $limit)
    Write-Host "live-scaffold: reference-$($signal.Name) distinguishable=$ok changed=$($d.Changed)/$($d.Total) max=$($d.Max) required>$(2 * $limit) frame=960x640"
    if (-not $ok) { throw "Reference signal cannot reject a no-op: $($signal.Name)" }
}
# Evidence from earlier attempts is immutable, even during concurrent startup.
function Claim-EvidenceDirectory([string]$Directory) {
    if (Test-Path -LiteralPath $Directory) {
        if (-not (Test-Path -LiteralPath $Directory -PathType Container) -or
            @(Get-ChildItem -LiteralPath $Directory -Force).Count -gt 0) {
            throw "OutDir already exists and is not empty; choose a new evidence directory: $Directory"
        }
    }
    [void][IO.Directory]::CreateDirectory($Directory)
    # CreateNew is atomic. Keep the claim after success or failure so another run
    # cannot overwrite evidence before the first PNG has been captured.
    $claim = [IO.File]::Open((Join-Path $Directory 'run.claim'), [IO.FileMode]::CreateNew, [IO.FileAccess]::Write, [IO.FileShare]::None)
    try {
        $bytes = [Text.Encoding]::UTF8.GetBytes("probe-pid=$PID`n")
        $claim.Write($bytes, 0, $bytes.Length)
    } finally { $claim.Dispose() }
}
Claim-EvidenceDirectory $OutDir

function Get-ClientBounds([IntPtr]$Handle) {
    $r = New-Object CrabPadScaffoldLive+RECT
    $o = New-Object CrabPadScaffoldLive+POINT
    [CrabPadScaffoldLive]::Check([CrabPadScaffoldLive]::GetClientRect($Handle, [ref]$r), 'GetClientRect')
    [CrabPadScaffoldLive]::Check([CrabPadScaffoldLive]::ClientToScreen($Handle, [ref]$o), 'ClientToScreen')
    return [pscustomobject]@{ X=$o.X; Y=$o.Y; W=($r.R-$r.L); H=($r.B-$r.T) }
}
function Assert-LiveWindow {
    $p.Refresh()
    if ($p.HasExited) { throw "Scaffold exited early: PID=$($p.Id) exit=$($p.ExitCode)" }
    if (-not [CrabPadScaffoldLive]::IsWindowVisible($hwnd) -or [CrabPadScaffoldLive]::IsIconic($hwnd)) { throw 'Scaffold is hidden/minimized' }
    if ([CrabPadScaffoldLive]::GetForegroundWindow() -ne $hwnd) { throw 'Scaffold lost foreground; refusing desktop capture/input' }
    $b = Get-ClientBounds $hwnd
    if ($b.W -ne 960 -or $b.H -ne 640) { throw "Client resized externally: $($b.W)x$($b.H) expected=960x640" }
    $window = New-Object CrabPadScaffoldLive+RECT
    [CrabPadScaffoldLive]::Check([CrabPadScaffoldLive]::GetWindowRect($hwnd, [ref]$window), 'GetWindowRect')
    $mi = New-Object CrabPadScaffoldLive+MONITORINFO
    $mi.Size = [Runtime.InteropServices.Marshal]::SizeOf($mi)
    $monitor = [CrabPadScaffoldLive]::MonitorFromWindow($hwnd, 2)
    [CrabPadScaffoldLive]::Check([CrabPadScaffoldLive]::GetMonitorInfoW($monitor, [ref]$mi), 'GetMonitorInfo')
    if ($window.L -lt $mi.Work.L -or $window.T -lt $mi.Work.T -or $window.R -gt $mi.Work.R -or $window.B -gt $mi.Work.B -or
        $b.X -lt $mi.Work.L -or $b.Y -lt $mi.Work.T -or $b.X+$b.W -gt $mi.Work.R -or $b.Y+$b.H -gt $mi.Work.B) {
        throw "Window/client not fully visible in monitor work area: client=[$($b.X),$($b.Y),$($b.W),$($b.H)]"
    }
    # A foreground window can still be covered by an unrelated topmost window.
    foreach ($offset in @(@(1,1), @(958,1), @(1,638), @(958,638), @(480,320))) {
        $pt = New-Object CrabPadScaffoldLive+POINT
        $pt.X=$b.X+$offset[0]; $pt.Y=$b.Y+$offset[1]
        $owner = [CrabPadScaffoldLive]::GetAncestor([CrabPadScaffoldLive]::WindowFromPoint($pt), 2)
        if ($owner -ne $hwnd) { throw "Client is occluded at screen=($($pt.X),$($pt.Y)) owner=$owner expected=$hwnd" }
    }
    return $b
}
function Move-PointerOutside($Bounds) {
    # Just above the client, normally in this decorated preview's title bar.
    $pt = New-Object CrabPadScaffoldLive+POINT
    $pt.X=$Bounds.X+480; $pt.Y=$Bounds.Y-4
    [CrabPadScaffoldLive]::Check([CrabPadScaffoldLive]::SetCursorPos($pt.X,$pt.Y), 'SetCursorPos(outside)')
    Start-Sleep -Milliseconds 100
    $actual = New-Object CrabPadScaffoldLive+POINT
    [CrabPadScaffoldLive]::Check([CrabPadScaffoldLive]::GetCursorPos([ref]$actual), 'GetCursorPos')
    if ($actual.X -ge $Bounds.X -and $actual.X -lt $Bounds.X+960 -and $actual.Y -ge $Bounds.Y -and $actual.Y -lt $Bounds.Y+640) {
        throw 'Cursor is still inside the client (possibly confined)'
    }
}
function Click-Target([string]$Name, [int]$AfterMs = $SettleMs) {
    $b = Assert-LiveWindow
    $xy = $points[$Name]
    $pt = New-Object CrabPadScaffoldLive+POINT
    $pt.X=$b.X+$xy[0]; $pt.Y=$b.Y+$xy[1]
    $owner = [CrabPadScaffoldLive]::GetAncestor([CrabPadScaffoldLive]::WindowFromPoint($pt), 2)
    if ($owner -ne $hwnd) { throw "Click target $Name is occluded" }
    [CrabPadScaffoldLive]::Check([CrabPadScaffoldLive]::SetCursorPos($pt.X,$pt.Y), 'SetCursorPos(target)')
    # Positioning is synchronous, but winit consumes WM_MOUSEMOVE before it can
    # use that position for MouseInput. Let the target drain its move event, and
    # fail if unrelated input moved the pointer during that wait.
    Start-Sleep -Milliseconds 100
    $actual = New-Object CrabPadScaffoldLive+POINT
    [CrabPadScaffoldLive]::Check([CrabPadScaffoldLive]::GetCursorPos([ref]$actual), 'GetCursorPos(target)')
    if ($actual.X -ne $pt.X -or $actual.Y -ne $pt.Y) {
        throw "Cursor did not reach ${Name}: actual=($($actual.X),$($actual.Y)) expected=($($pt.X),$($pt.Y)); external input or coordinate mapping changed"
    }
    [void](Assert-LiveWindow)
    try {
        [CrabPadScaffoldLive]::mouse_event(0x0002,0,0,0,[UIntPtr]::Zero)
        Start-Sleep -Milliseconds 70
    } finally {
        [CrabPadScaffoldLive]::mouse_event(0x0004,0,0,0,[UIntPtr]::Zero)
    }
    Write-Host "live-scaffold: click=$Name client=($($xy[0]),$($xy[1])) screen=($($pt.X),$($pt.Y)) physical-1x"
    if ($AfterMs -gt 0) { Start-Sleep -Milliseconds $AfterMs }
    $b = Assert-LiveWindow
    $path = Join-Path $OutDir ("input-{0:D2}-{1}.png" -f $script:InputSteps, $Name)
    $script:InputSteps++
    [CrabPadScaffoldLive]::Capture($path,$b.X,$b.Y,960,640)
    Write-Host "live-scaffold: input-checkpoint=$path"
}
function Save-Stage([string]$Name, [string]$Reference, [switch]$OverlayCheck, [switch]$OverlayOnly) {
    $b = Assert-LiveWindow
    Move-PointerOutside $b
    Start-Sleep -Milliseconds $SettleMs
    $b = Assert-LiveWindow
    $flush = [CrabPadScaffoldLive]::DwmFlush()
    if ($flush -ne 0) { throw "DwmFlush failed: HRESULT=$flush" }
    $path = Join-Path $OutDir "scaffold-$Name.png"
    [CrabPadScaffoldLive]::Capture($path,$b.X,$b.Y,960,640)
    [void](Assert-LiveWindow)
    Write-Host "live-scaffold: saved=$path client-only-BitBlt=960x640"
    if (-not $OverlayOnly) {
        Assert-Pixels "$Name/controls" $path $refs[$Reference] $controls 0.01
        foreach ($state in @('count','switchState','selection','switch','delayedCount')) {
            Assert-Pixels "$Name/$state" $path $refs[$Reference] $regions[$state] 0.003
        }
    }
    if ($OverlayCheck) {
        Assert-Pixels "$Name/full" $path $refs[$Reference] $full 0.01
        Assert-Pixels "$Name/dialog-center" $path $refs[$Reference] $dialogCenter 0.003
    }
}
function Confirm-BackdropDismissal {
    Click-Target 'open'
    $before = $script:Failures
    # Count is now 2, unlike the first overlay reference (Count 1). Compare the
    # overlay as a whole and its unchanged card, not the underlying count text.
    Save-Stage 'reopened' 'overlay' -OverlayCheck -OverlayOnly
    if ($script:Failures -ne $before) { throw 'Reopened overlay is not visibly correct; refusing backdrop input' }
    # The counter's coordinates must hit the visible backdrop, not Count 3.
    Click-Target 'increment'
    Save-Stage 'final' 'final' -OverlayCheck
}

function Confirm-TimerWakeup {
    $signal = Compare-Region $refs['final'] $refs['timer'] $regions['delayedCount']
    if ($signal.Changed -le 2 * [math]::Floor($signal.Total * 0.003)) {
        throw 'Timer reference cannot distinguish a missing callback'
    }
    $b = Assert-LiveWindow
    Move-PointerOutside $b
    # After the short click checkpoint, wait without another input/move event.
    # A missing deadline wakeup cannot borrow a later mouse event to redraw.
    Click-Target 'delay' 0
    $checkpoint = Join-Path $OutDir ("input-{0:D2}-delay.png" -f ($script:InputSteps - 1))
    $before = $script:Failures
    Assert-Pixels 'timer/not-yet' $checkpoint $refs['final'] $regions['delayedCount'] 0.003
    if ($script:Failures -ne $before) { throw 'Timer fired before the delayed observation; refusing an ambiguous wakeup result' }
    Start-Sleep -Milliseconds 1400
    $b = Assert-LiveWindow
    $fired = Join-Path $OutDir 'scaffold-timer-idle-wakeup.png'
    [CrabPadScaffoldLive]::Capture($fired,$b.X,$b.Y,960,640)
    Assert-Pixels 'timer/idle-wakeup' $fired $refs['timer'] $regions['delayedCount'] 0.003
    Click-Target 'delay' 0
    $checkpoint = Join-Path $OutDir ("input-{0:D2}-delay.png" -f ($script:InputSteps - 1))
    $before = $script:Failures
    Assert-Pixels 'timer/rearmed' $checkpoint $refs['timer'] $regions['delayedCount'] 0.003
    if ($script:Failures -ne $before) { throw 'Timer fired before cancellation; refusing an ambiguous cancellation result' }
    Click-Target 'cancelDelay' 0
    Start-Sleep -Milliseconds 1400
    $b = Assert-LiveWindow
    $cancelled = Join-Path $OutDir 'scaffold-timer-cancelled.png'
    [CrabPadScaffoldLive]::Capture($cancelled,$b.X,$b.Y,960,640)
    Assert-Pixels 'timer/cancelled' $cancelled $refs['timer'] $regions['delayedCount'] 0.003
}

function Assert-IconColor([string]$Label, [string]$Actual, [int[]]$Rect, [int[]]$Expected, [int]$Minimum) {
    $image = [Drawing.Bitmap]::FromFile($Actual)
    try {
        if ($image.Width -ne 960 -or $image.Height -ne 640 -or $Rect.Count -ne 4 -or $Expected.Count -ne 3 -or
            $Rect[0] -lt 0 -or $Rect[1] -lt 0 -or $Rect[2] -le 0 -or $Rect[3] -le 0 -or
            $Rect[0] + $Rect[2] -gt 960 -or $Rect[1] + $Rect[3] -gt 640 -or $Minimum -le 0) { throw 'Invalid icon color ROI/frame/expectation' }
        $matched = 0; $black = 0; $total = 0
        for ($y = $Rect[1]; $y -lt $Rect[1] + $Rect[3]; $y++) {
            for ($x = $Rect[0]; $x -lt $Rect[0] + $Rect[2]; $x++) {
                $p = $image.GetPixel($x,$y)
                if ([Math]::Abs([int]$p.R - $Expected[0]) -le 2 -and [Math]::Abs([int]$p.G - $Expected[1]) -le 2 -and [Math]::Abs([int]$p.B - $Expected[2]) -le 2) { $matched++ }
                if ($p.R -le 2 -and $p.G -le 2 -and $p.B -le 2) { $black++ }
                $total++
            }
        }
        $maximum = [int][Math]::Floor($total * 0.75)
        $ok = $matched -ge $Minimum -and $matched -le $maximum -and $black -eq 0
        $script:Checks++
        if (-not $ok) { $script:Failures++ }
        $verdict = if ($ok) { 'PASS' } else { 'FAIL' }
        Write-Host ("live-scaffold: {0} {1} matched={2}/{3} black={4} expected=rgb({5}) matched={6}..{8}/black=0 tolerance=2 roi=[{7}] frame=960x640" -f
            $Label,$verdict,$matched,$total,$black,($Expected -join ','),$Minimum,($Rect -join ','),$maximum)
    } finally { $image.Dispose() }
}

function Confirm-MessageAutoClose {
    $signal = Compare-Region $refs['message-base'] $refs['message-open'] $regions['message']
    if ($signal.Changed -le 2 * [math]::Floor($signal.Total * 0.003)) {
        throw 'Message reference cannot distinguish absent content'
    }
    $restored = Compare-Region $refs['message-closed'] $refs['message-base'] $regions['message']
    if ($restored.Changed -ne 0) { throw 'Closed message reference does not restore the baseline' }
    $b = Assert-LiveWindow
    $baseline = Join-Path $OutDir 'scaffold-message-live-baseline.png'
    [CrabPadScaffoldLive]::Capture($baseline,$b.X,$b.Y,960,640)
    $before = $script:Failures
    Assert-Pixels 'message/baseline' $baseline $refs['message-base'] $regions['message'] 0.003
    if ($script:Failures -ne $before) { throw 'Live message baseline differs from the current reference' }
    Click-Target 'message' 200
    $sample = 0
    $checkpoint = Join-Path $OutDir ("input-{0:D2}-message.png" -f ($script:InputSteps - 1))
    $allowed = [long][Math]::Floor($signal.Total * 0.003)
    $visible = $false
    # A 2s message may be captured during its 300ms native entry transition.
    # Retry only inside a bounded ~1s window; transient frames are observations,
    # not failed assertions. The final stable-frame verdict still enters failures.
    for ($attempt = 0; $attempt -le 8; $attempt++) {
        if ($attempt -gt 0) {
            Start-Sleep -Milliseconds 100
            $b = Assert-LiveWindow
            $checkpoint = Join-Path $OutDir ("scaffold-message-visible-{0:D2}.png" -f $attempt)
            [CrabPadScaffoldLive]::Capture($checkpoint,$b.X,$b.Y,960,640)
        }
        $observed = Compare-Region $checkpoint $refs['message-open'] $regions['message']
        Write-Host ("live-scaffold: message/visible-sample-{0:D2} OBSERVE changed={1}/{2} max={3} allowed={4}" -f
            $attempt,$observed.Changed,$observed.Total,$observed.Max,$allowed)
        $sample = $attempt
        if ($observed.Changed -le $allowed) { $visible = $true; break }
    }
    $script:Checks++
    if (-not $visible) { $script:Failures++ }
    $verdict = if ($visible) { 'PASS' } else { 'FAIL' }
    Write-Host ("live-scaffold: message/visible {0} sample={1:D2} frame=960x640 expected={2}" -f
        $verdict,$sample,$refs['message-open'])
    if (-not $visible) { throw 'Message did not reach the visible reference within the bounded transition window' }
    $before = $script:Failures
    # Theme truth is independent of the native reference PNG, so shared black icons fail.
    Assert-IconColor 'message/success-color' $checkpoint $regions['messageSuccessIcon'] @(99,226,183) 100
    Assert-IconColor 'message/close-color' $checkpoint $regions['messageCloseIcon'] @(167,167,170) 10
    if ($script:Failures -ne $before) { throw 'Message icon colors differ from the dark theme' }
    # No pointer movement or other input after the visible checkpoint.
    Start-Sleep -Milliseconds 2200
    $b = Assert-LiveWindow
    $closed = Join-Path $OutDir 'scaffold-message-auto-closed.png'
    [CrabPadScaffoldLive]::Capture($closed,$b.X,$b.Y,960,640)
    Assert-Pixels 'message/auto-closed' $closed $baseline $regions['message'] 0.003
}

$p = $null
$hwnd = [IntPtr]::Zero
$oldDpiContext = [IntPtr]::Zero
$savedCursor = New-Object CrabPadScaffoldLive+POINT
$haveCursor = $false
$cleanupFailure = ''
try {
    # An already DPI-aware pwsh host may reject changing the process context;
    # confirm awareness, then opt this thread into physical per-monitor coords.
    if (-not [CrabPadScaffoldLive]::SetProcessDPIAware() -and -not [CrabPadScaffoldLive]::IsProcessDPIAware()) { throw 'Cannot enable process DPI awareness' }
    $oldDpiContext = [CrabPadScaffoldLive]::SetThreadDpiAwarenessContext([IntPtr](-4))
    if ($oldDpiContext -eq [IntPtr]::Zero) { throw 'Cannot enable per-monitor-v2 physical coordinate context' }
    $haveCursor = [CrabPadScaffoldLive]::GetCursorPos([ref]$savedCursor)
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $Exe
    $psi.Arguments = '--vline-ui scaffold'
    $psi.WorkingDirectory = Split-Path $Exe -Parent
    $psi.UseShellExecute = $false
    $p = [Diagnostics.Process]::Start($psi)
    Write-Host "live-scaffold: PID=$($p.Id) exe=$Exe argv=[--vline-ui] [scaffold] coordinates=physical-1x"
    $deadline = [DateTime]::UtcNow.AddSeconds($WaitSec)
    do {
        $p.Refresh()
        if ($p.HasExited) { throw "Scaffold exited before visible window: exit=$($p.ExitCode)" }
        $hwnd = Get-CrabPadWindow -ProcessId ([uint32]$p.Id) -TitlePattern 'CrabPad component scaffold'
        if ($hwnd -ne [IntPtr]::Zero) { break }
        Start-Sleep -Milliseconds 250
    } while ([DateTime]::UtcNow -lt $deadline)
    if ($hwnd -eq [IntPtr]::Zero) { throw "Visible scaffold window not found: PID=$($p.Id) wait=${WaitSec}s" }
    [void][CrabPadScaffoldLive]::ShowWindow($hwnd,9)
    Start-Sleep -Milliseconds 300
    $mi = New-Object CrabPadScaffoldLive+MONITORINFO
    $mi.Size = [Runtime.InteropServices.Marshal]::SizeOf($mi)
    [CrabPadScaffoldLive]::Check([CrabPadScaffoldLive]::GetMonitorInfoW([CrabPadScaffoldLive]::MonitorFromWindow($hwnd,2),[ref]$mi), 'GetMonitorInfo(resize)')
    $adjusted = New-Object CrabPadScaffoldLive+RECT
    $adjusted.R=960; $adjusted.B=640
    $style = [uint32]([int64][CrabPadScaffoldLive]::GetWindowLong($hwnd,-16) -band 4294967295L)
    $exStyle = [uint32]([int64][CrabPadScaffoldLive]::GetWindowLong($hwnd,-20) -band 4294967295L)
    [CrabPadScaffoldLive]::Check([CrabPadScaffoldLive]::AdjustWindowRectEx([ref]$adjusted,$style,([CrabPadScaffoldLive]::GetMenu($hwnd) -ne [IntPtr]::Zero),$exStyle), 'AdjustWindowRectEx')
    $width=$adjusted.R-$adjusted.L; $height=$adjusted.B-$adjusted.T
    # AdjustWindowRectEx is the initial estimate. Observe and correct physical
    # client size for decorated/per-monitor-DPI windows instead of scaling targets.
    for ($attempt=0; $attempt -lt 8; $attempt++) {
        $workW=$mi.Work.R-$mi.Work.L; $workH=$mi.Work.B-$mi.Work.T
        if ($width -gt $workW -or $height -gt $workH) { throw "Desktop work area ${workW}x${workH} cannot contain requested decorated client" }
        $left=$mi.Work.L+[int][Math]::Floor(($workW-$width)/2)
        $top=$mi.Work.T+[int][Math]::Floor(($workH-$height)/2)
        [CrabPadScaffoldLive]::Check([CrabPadScaffoldLive]::SetWindowPos($hwnd,[IntPtr]::Zero,$left,$top,$width,$height,0x0040), 'SetWindowPos(960x640 client)')
        Start-Sleep -Milliseconds 300
        $b=Get-ClientBounds $hwnd
        if ($b.W -eq 960 -and $b.H -eq 640) { break }
        $outer=New-Object CrabPadScaffoldLive+RECT
        [CrabPadScaffoldLive]::Check([CrabPadScaffoldLive]::GetWindowRect($hwnd,[ref]$outer), 'GetWindowRect(resize)')
        $width=($outer.R-$outer.L)+960-$b.W; $height=($outer.B-$outer.T)+640-$b.H
    }
    for ($attempt=0; $attempt -lt 10; $attempt++) {
        [void][CrabPadScaffoldLive]::SetForegroundWindow($hwnd)
        Start-Sleep -Milliseconds 150
        if ([CrabPadScaffoldLive]::GetForegroundWindow() -eq $hwnd) { break }
    }
    [void](Assert-LiveWindow)
    Start-Sleep -Milliseconds $SettleMs
    Save-Stage 'initial' '0'
    Click-Target 'increment'
    Click-Target 'switch'
    Click-Target 'select'
    Save-Stage 'select-open' 'select'
    Click-Target 'option'
    Save-Stage 'updated' 'updated'
    Click-Target 'open'
    Save-Stage 'overlay' 'overlay' -OverlayCheck
    Click-Target 'close'
    Save-Stage 'closed' 'updated' -OverlayCheck
    Click-Target 'increment'
    Save-Stage 'restored' 'final' -OverlayCheck
    Confirm-BackdropDismissal
    Confirm-TimerWakeup
    Confirm-MessageAutoClose
} finally {
    if ($null -ne $p) {
        try {
            $p.Refresh()
            if (-not $p.HasExited) {
                if ($hwnd -eq [IntPtr]::Zero) { $hwnd = Get-CrabPadWindow -ProcessId ([uint32]$p.Id) -TitlePattern 'CrabPad component scaffold' }
                if ($hwnd -ne [IntPtr]::Zero) { Send-WmClose -Hwnd $hwnd }
                else { $cleanupFailure = 'No scaffold hwnd available for WM_CLOSE' }
                if (-not $p.WaitForExit($CloseWaitSec*1000)) {
                    $cleanupFailure = "WM_CLOSE did not exit within ${CloseWaitSec}s; forced termination required"
                    $p.Kill()
                    if (-not $p.WaitForExit(5000)) { throw 'Forced process termination timed out' }
                }
            }
            if ($p.HasExited) {
                Write-Host "live-scaffold: process-exit=$($p.ExitCode)"
                if ($p.ExitCode -ne 0 -and -not $cleanupFailure) { $cleanupFailure = "Scaffold process exit=$($p.ExitCode)" }
            }
        } catch {
            $cleanupFailure = "Cleanup failed: $($_.Exception.Message)"
            try { if (-not $p.HasExited) { $p.Kill(); [void]$p.WaitForExit(5000) } } catch { Write-Warning "Cannot stop scaffold: $_" }
        } finally { $p.Dispose() }
    }
    if ($haveCursor) { [void][CrabPadScaffoldLive]::SetCursorPos($savedCursor.X,$savedCursor.Y) }
    if ($oldDpiContext -ne [IntPtr]::Zero) { [void][CrabPadScaffoldLive]::SetThreadDpiAwarenessContext($oldDpiContext) }
    if ($cleanupFailure) { throw $cleanupFailure }
}
$verdict = if ($script:Failures -eq 0) { 'PASS' } else { 'FAIL' }
Write-Host "live-scaffold: checks=$script:Checks failed=$script:Failures $verdict output=$OutDir"
if ($script:Failures -ne 0) { throw "live-scaffold: $script:Failures pixel assertions failed (see per-ROI truth above)" }

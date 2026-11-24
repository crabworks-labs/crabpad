# winprobe-lib.ps1 — 活窗口取证的共享底盘（被 smoke-window.ps1 / probe-window.ps1 dot-source）
#
# 为什么要有这一份：窗口取证这件事原本有四个脚本各写一套 user32 声明
# （smoke-app-window / smoke-vline-window / capture-window-content / probe-window-style），
# 其中「按 PID 找那个可见的 CrabPad 窗」的判据写了两样——两条 smoke 用
# `$p.MainWindowHandle`，而 probe-window-style 的头注释里就写着它**只给一个句柄**、
# 曾据此误判「无边框不生效」（winit 事件循环另有不可见消息窗，MainWindowHandle
# 不保证是主窗）。同一个坑的多个副本比一个坑更危险，故收敛到这里一份。
#
# 提供：Resolve-ReleaseExe / Get-CrabPadWindows / Get-CrabPadWindow / Send-WmClose /
#       [CrabPadWinProbe]（原生声明，需要细读样式位或客户区差时直接用）
$script:WinProbeRoot = Split-Path -Parent $PSCommandPath

if (-not ('CrabPadWinProbe' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public static class CrabPadWinProbe {
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
    public delegate bool EnumProc(IntPtr h, IntPtr p);

    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr p);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassNameW(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern int GetWindowLong(IntPtr h, int i);
    // SetLastError 必给：Send-WmClose 投递失败时要取真 Win32 错误码；
    // 未声明该位的 P/Invoke 里 Marshal::GetLastWin32Error() 是垃圾值
    [DllImport("user32.dll", SetLastError = true, EntryPoint = "PostMessageW")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint flags);

    public static string TitleOf(IntPtr h) { var s = new StringBuilder(512); GetWindowTextW(h, s, 512); return s.ToString(); }
    public static string ClassOf(IntPtr h) { var s = new StringBuilder(512); GetClassNameW(h, s, 512); return s.ToString(); }
    // GWL_STYLE = -16；WS_EX_WINDOWEDGE 之类扩展位在 -20（GWL_EXSTYLE），本底盘只读样式位
    public static int StyleOf(IntPtr h) { return GetWindowLong(h, -16); }
    public static string WindowSize(IntPtr h) { RECT r; GetWindowRect(h, out r); return (r.R - r.L) + "x" + (r.B - r.T); }
    public static string ClientSize(IntPtr h) { RECT r; GetClientRect(h, out r); return (r.R - r.L) + "x" + (r.B - r.T); }

    /// 该进程的**全部**顶层窗口（含不可见的消息窗）——判「读到的是不是主窗」必须看全量
    public static List<IntPtr> TopLevel(uint pid) {
        var list = new List<IntPtr>();
        EnumProc cb = (h, p) => {
            uint w; GetWindowThreadProcessId(h, out w);
            if (w == pid) list.Add(h);
            return true;
        };
        EnumWindows(cb, IntPtr.Zero);
        GC.KeepAlive(cb); // 回调存活期若被 GC 收走，EnumWindows 会打到已回收的委托上
        return list;
    }
}
'@
}

# 构建产物根：融合后 target/ 在仓库内（2026-10-20 起）；仍优先尊重 CARGO_TARGET_DIR，
# 未设回退仓库内 target。口径与 package-app.ps1 一致，四处脚本各写一遍不如这里一份
# （原四个窗口脚本各有两份复制粘贴的 targetDir 解析）。
function Resolve-TargetDir {
    $repoRoot = (Resolve-Path (Join-Path $script:WinProbeRoot '..')).Path
    . (Join-Path $script:WinProbeRoot 'build-paths.ps1')
    return (Resolve-BuildPaths $repoRoot).Target
}

# 默认取本轮刚构建的 release exe。显式给了 -Exe 就用显式的（打包内 crabpad.exe 复测走这条）
function Resolve-ReleaseExe {
    param([string]$Exe)
    if ($Exe) { return (Resolve-Path $Exe).Path }
    $p = Join-Path (Resolve-TargetDir) 'release\crabpad.exe'
    if (-not (Test-Path $p)) { throw "release exe 缺失：先 cargo build --release --bin crabpad（$p）" }
    return (Resolve-Path $p).Path
}

function Get-TopLevelWindows {
    param([uint32]$ProcessId)
    $rows = @()
    foreach ($h in [CrabPadWinProbe]::TopLevel($ProcessId)) {
        $rows += [pscustomobject]@{
            Hwnd    = $h
            Class   = [CrabPadWinProbe]::ClassOf($h)
            Title   = [CrabPadWinProbe]::TitleOf($h)
            Visible = [CrabPadWinProbe]::IsWindowVisible($h)
            Window  = [CrabPadWinProbe]::WindowSize($h)
            Client  = [CrabPadWinProbe]::ClientSize($h)
            Style   = [CrabPadWinProbe]::StyleOf($h)
        }
    }
    return $rows
}

function Get-CrabPadWindows {
    param([uint32]$ProcessId, [string]$TitlePattern = 'CrabPad')
    return @(Get-TopLevelWindows -ProcessId $ProcessId |
        Where-Object { $_.Visible -and $_.Title -like "*$TitlePattern*" })
}

# 可见且标题含 CrabPad 的第一个窗；找不到返回 Zero（调用方据此判失败，不要退回
# MainWindowHandle——那正是本文件头注释里要避免的写法）
function Get-CrabPadWindow {
    param([uint32]$ProcessId, [string]$TitlePattern = 'CrabPad')
    $found = @(Get-CrabPadWindows -ProcessId $ProcessId -TitlePattern $TitlePattern)
    if ($found.Count -eq 0) { return [IntPtr]::Zero }
    return $found[0].Hwnd
}

function Send-WmClose {
    param([IntPtr]$Hwnd)
    if (-not [CrabPadWinProbe]::PostMessage($Hwnd, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)) {
        $err = [System.Runtime.InteropServices.Marshal]::GetLastWin32Error()
        throw "WM_CLOSE 投递失败（hwnd=$Hwnd Win32Error=$err）"
    }
}

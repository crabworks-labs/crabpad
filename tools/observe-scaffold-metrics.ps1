param([Parameter(Mandatory = $true)][int]$ProcessId)
$ErrorActionPreference = 'Stop'
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class CrabPadMetricObservation {
    [StructLayout(LayoutKind.Sequential)] public struct LASTINPUTINFO { public uint Size, Time; }
    [DllImport("user32.dll", SetLastError=true)] static extern bool GetLastInputInfo(ref LASTINPUTINFO info);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr window);
    public static uint InputTime() {
        var info = new LASTINPUTINFO { Size = (uint)Marshal.SizeOf(typeof(LASTINPUTINFO)) };
        if (!GetLastInputInfo(ref info)) throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
        return info.Time;
    }
}
'@
$p = Get-Process -Id $ProcessId -ErrorAction Stop
$p.Refresh()
$window = $p.MainWindowHandle
$foreground = [CrabPadMetricObservation]::GetForegroundWindow()
[uint32]$foregroundPid = 0
[void][CrabPadMetricObservation]::GetWindowThreadProcessId($foreground, [ref]$foregroundPid)
[pscustomobject]@{
    pid = $p.Id
    cpuSeconds = $p.TotalProcessorTime.TotalSeconds
    workingSet = $p.WorkingSet64
    privateBytes = $p.PrivateMemorySize64
    responding = $p.Responding
    timestamp = [DateTimeOffset]::Now.ToUnixTimeMilliseconds()
    inputTick = [CrabPadMetricObservation]::InputTime()
    foregroundPid = $foregroundPid
    windowVisible = $window -ne [IntPtr]::Zero -and [CrabPadMetricObservation]::IsWindowVisible($window)
    minimized = $window -ne [IntPtr]::Zero -and [CrabPadMetricObservation]::IsIconic($window)
} | ConvertTo-Json -Compress

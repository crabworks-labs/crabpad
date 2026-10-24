# probe-window.ps1 — 活窗口取证（样式位 + 客户区取像），诊断期工具，非常规闸门
#   （原 capture-window-content.ps1 + probe-window-style.ps1 合并；判据在 winprobe-lib.ps1）
#
# 两个档合并的原因：它们做的是同一件事的两半——「这个进程到底建了哪个窗」，
# 一个从样式/几何看，一个从像素看，各写一套 user32 声明、各挑一次主窗。
#
#   -What styles  列出该进程**全部**顶层窗口（含不可见消息窗）：类名/标题/
#                 window×client/样式位；给出无边框判据
#   -What content PrintWindow 抓主窗客户区 → PNG（flags=1/2 各试一次取非黑那张）
#   -What both    缺省：先 styles 再 content，最后一次 WM_CLOSE
#
# content 档能证明什么、不能证明什么（2026-10-22 实测，见设计规格 §24.4）：
#   能——「窗口是不是黑的」「有没有在画」；不能——**UI 保真**。三张实拍里
#   两张各带一个「没人点过」的浮层（视图菜单 / 设置弹窗），一张几乎空白，
#   原件自对照（同一 exe 连跑两次）采样差异 90.4%、maxChannelDelta=216。
#   原因两条：① PrintWindow 对无边框 winit 窗会**合成一条假系统标题栏**
#   （三张图顶部那条蓝色 caption 都不存在于真实屏幕上）；② 抓的是活窗的
#   当下状态——鼠标悬停即开菜单、用户手点的弹窗、以及未合成完的半帧都会入画。
#   所以像素级判据一律走 `--shot*`（宿主内存采样）或 BitBlt 桌面真值。
#
# 用法：
#   pwsh -File tools/probe-window.ps1                                   # 整壳，both
#   pwsh -File tools/probe-window.ps1 -What styles                      # 只看窗与样式
#   pwsh -File tools/probe-window.ps1 -Mode '--vline-ui about' -What content -Out t.png
#   pwsh -File tools/probe-window.ps1 -Exe <打包 exe>                   # 打包产物复测
#
# -Mode 是**一整串**再按空格拆，不是 string[]：`pwsh -File` 传参不做 PowerShell 表达式
# 求值，`-Mode '--vline-ui','about'` 会原样成一个 token "--vline-ui,about"，exe 收到
# 未知参数就退回缺省 demo 窗——标题照样含 CrabPad，光看「有没有窗」根本发现不了
# （实测踩过，故这里连 argv 一起打出来）。
param(
    [string]$Exe = '',
    [string]$Mode = '--app-full',
    [ValidateSet('styles', 'content', 'both')][string]$What = 'both',
    [string]$Out = '',
    [int]$WaitSec = 6
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'winprobe-lib.ps1')
Add-Type -AssemblyName System.Drawing

$Exe = Resolve-ReleaseExe -Exe $Exe
if (-not $Out) { $Out = Join-Path (Resolve-TargetDir) 'shot-app\window-content.png' }
$Out = [System.IO.Path]::GetFullPath($Out)

function Test-MostlyDark([System.Drawing.Bitmap]$Bmp) {
    # >85% 采样点为纯黑 ⇒ PrintWindow 没抓到 GPU 内容（交换链窗口的典型假黑图）
    $black = 0; $total = 0
    for ($y = 0; $y -lt $Bmp.Height; $y += 11) {
        for ($x = 0; $x -lt $Bmp.Width; $x += 11) {
            $c = $Bmp.GetPixel($x, $y); $total++
            if ($c.R -eq 0 -and $c.G -eq 0 -and $c.B -eq 0) { $black++ }
        }
    }
    if ($total -eq 0) { return $true }
    return ($black / $total) -gt 0.85
}

$argvList = @($Mode -split '\s+' | Where-Object { $_ -ne '' })
if ($argvList.Count -eq 0) { throw "-Mode 拆完是空 argv（至少要给一个模式串）" }

# UseShellExecute=false：绕开 ShellExecute 对未签名 exe 的安全警告弹窗（见 smoke-window.ps1）
$psi = New-Object System.Diagnostics.ProcessStartInfo
$psi.FileName = $Exe
$psi.Arguments = ($argvList -join ' ')
$psi.WorkingDirectory = (Split-Path $Exe -Parent)
$psi.UseShellExecute = $false
$p = [System.Diagnostics.Process]::Start($psi)
try {
    Start-Sleep -Seconds $WaitSec
    $p.Refresh()
    if ($p.HasExited) { throw "探针进程提前退出：exit=$($p.ExitCode)" }
    Write-Output "PID=$($p.Id) 存活 exe=$Exe argv=[$($argvList -join '] [')]"

    $all = @(Get-TopLevelWindows -ProcessId ([uint32]$p.Id))
    Write-Output "顶层窗口数 = $($all.Count)"
    # 主窗 = 可见 + 标题含 CrabPad 的第一个（两个原脚本各挑一次、口径还不同：
    # capture 取循环里最后一个、style 取第一个；这里定死「第一个」并把它打出来）
    $cand = @($all | Where-Object { $_.Visible -and $_.Title -like '*CrabPad*' })

    if ($What -in @('styles', 'both')) {
        foreach ($w in $all) {
            # 按 Int32 格式化：先升成 int64 会把负数补成 0xFFFFFFFF……（8 位十六进制
            # 正是样式位的原样，Windows 文档也这么写）
            $s = [int]$w.Style
            Write-Output ("  hwnd={0} class={1} title='{2}' {3} window={4} client={5}" -f
                $w.Hwnd, $w.Class, $w.Title, $(if ($w.Visible) { 'vis' } else { 'hid' }), $w.Window, $w.Client)
            Write-Output ("      style=0x{0:X8}  CAPTION={1} THICKFRAME={2} POPUP={3} SYSMENU={4}" -f $s,
                (($s -band 0x00C00000) -ne 0), (($s -band 0x00040000) -ne 0),
                (($s -band 0x80000000) -ne 0), (($s -band 0x00080000) -ne 0))
        }
        # 无边框判据看的是**窗口 rect vs 客户区 rect**，不是样式位：winit 0.30 的
        # decorations(false) 保留 WS_CAPTION 位而改用 DWM 隐藏边框，只读样式位会误判
        # 「无边框不生效」。有系统标题栏时 window 高比 client 高高出「标题栏+边框」
        # （100% DPI 约 31px + 8px），无边框时二者相等。
        if ($cand.Count -eq 0) {
            Write-Output '  无边框判定：无（未找到可见的 CrabPad 窗——见上表 vis 列）'
        } else {
            $wh = [int](($cand[0].Window -split 'x')[1])
            $ch = [int](($cand[0].Client -split 'x')[1])
            $delta = $wh - $ch
            Write-Output ("  主窗 window={0} client={1} 边框差高度={2}px -> 无边框判定（< 8px）= {3}" -f
                $cand[0].Window, $cand[0].Client, $delta, ($delta -lt 8))
        }
    }

    if ($What -in @('content', 'both')) {
        if ($cand.Count -eq 0) { throw '未找到可见的 CrabPad 顶层窗口' }
        $target = $cand[0].Hwnd
        foreach ($w in $cand) {
            Write-Output ("  cand: hwnd={0} class={1} title='{2}' window={3} client={4}" -f
                $w.Hwnd, $w.Class, $w.Title, $w.Window, $w.Client)
        }

        $wpx = 0; $hpx = 0
        # 尺寸取数重试：窗口刚建好时 GetWindowRect/GetClientRect 可能瞬时返回 0
        for ($i = 0; $i -lt 10; $i++) {
            $r = New-Object CrabPadWinProbe+RECT
            [void][CrabPadWinProbe]::GetWindowRect($target, [ref]$r)
            $wpx = $r.R - $r.L; $hpx = $r.B - $r.T
            if ($wpx -le 0 -or $hpx -le 0) {
                $cr = New-Object CrabPadWinProbe+RECT
                [void][CrabPadWinProbe]::GetClientRect($target, [ref]$cr)
                $wpx = $cr.R; $hpx = $cr.B
            }
            if ($wpx -gt 0 -and $hpx -gt 0) { break }
            Start-Sleep -Milliseconds 500
        }
        if ($wpx -le 0 -or $hpx -le 0) { throw "窗口尺寸取数失败: ${wpx}x${hpx}" }

        # PW_RENDERFULLCONTENT(0x2)：DWM 合成的 GPU 内容也抓；普通 PrintWindow(1) 对
        # 交换链/GPU 窗口常返回黑图，两档都拍、取非黑的那张
        $shots = @()
        foreach ($flag in 1, 2) {
            $bmp = New-Object System.Drawing.Bitmap $wpx, $hpx
            $g = [System.Drawing.Graphics]::FromImage($bmp)
            $hdc = $g.GetHdc()
            $ok = [CrabPadWinProbe]::PrintWindow($target, $hdc, $flag)
            $g.ReleaseHdc($hdc); $g.Dispose()
            $dark = Test-MostlyDark $bmp
            Write-Output "PrintWindow flags=$flag ok=$ok mostlyDark=$dark"
            $shots += @{ Flag = $flag; Bmp = $bmp; Dark = $dark }
        }
        # 默认 flags=1 那张；只有「1 是黑的而 2 不是」才换（两张都黑时保留 1，
        # 与两档 ok/dark 打印一起交给看的人判）
        $chosen = if ($shots[0].Dark -and -not $shots[1].Dark) { $shots[1] } else { $shots[0] }
        # 目录不存在时 GDI+ 的 Save 抛的是 ParentContainsErrorRecordException，
        # 报「directory does not exist」——而 ⓪ 步每次编译都清空 target/，所以
        # 「先构建再取证」必然踩到；这里直接建父目录，别让人去猜 PNG 写不出去
        $outDir = Split-Path $Out -Parent
        if ($outDir -and -not (Test-Path $outDir)) { [void](New-Item -ItemType Directory -Force -Path $outDir) }
        $chosen.Bmp.Save($Out, [System.Drawing.Imaging.ImageFormat]::Png)
        Write-Output "size=${wpx}x${hpx} usedFlag=$($chosen.Flag) saved=$Out"
        foreach ($s in $shots) { $s.Bmp.Dispose() }
    }

    if ($cand.Count -gt 0) { Send-WmClose -Hwnd $cand[0].Hwnd }
    elseif ($all.Count -gt 0) { Send-WmClose -Hwnd $all[0].Hwnd }
    if (-not $p.WaitForExit(12000)) { Write-Output 'WM_CLOSE 后 12s 未退出（将由收尾强杀）' }
    else { Write-Output "WM_CLOSE 退出码 = $($p.ExitCode)" }
} finally {
    $p.Refresh()
    if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force }
    $p.Dispose()
}

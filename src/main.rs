//! CrabPad Web 化宿主壳 —— Rust 只负责窗口外壳，UI 全部由 WebHost 渲染。
//! P0：静态测试页 + 桥协议验证（规格 docs/superpowers/specs/2026-08-28-crabpad-web-rewrite-design.md）。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![allow(unsafe_op_in_unsafe_fn)]

mod assets;
mod backup;
mod bridge;
mod cache;
mod db;
mod ffi;
mod find;
mod host;
mod http;
mod lang;
mod meeting;
mod meeting_asr_local;
mod meeting_audio;
mod meminfo;
mod plugins;
mod session;
mod settings;
mod webhost;

use std::ffi::c_void;

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

use ffi::*;

const DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2: isize = -4;
/// P0 固定初始尺寸（P1 恢复设置持久化后由设置驱动）
const INIT_W: i32 = 1100;
const INIT_H: i32 = 720;
/// 主窗口句柄（isize 位模式存储：main 线程创建窗口后 Release 写一次，桥回调 Acquire 读）
static MAIN_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
/// 运行期设置（UI 线程独占；启动加载，关闭/更新时落盘）
static SETTINGS: std::sync::Mutex<Option<settings::Settings>> = std::sync::Mutex::new(None);
/// 本次启动实际使用的 WebHost UDF（cacheInfo.restartNeeded 与设置期望值比对用）
static STARTUP_UDF: std::sync::Mutex<Option<std::path::PathBuf>> = std::sync::Mutex::new(None);
/// 命令行待打开文件（shell 关联 "%1" 启动）：前端 ready（Init）后经 flow_open 下发
static STARTUP_OPEN: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
/// WebHost 是否就绪：false 期间 WM_PAINT 自绘「启动中」占位（壳先行，消除窗口白屏）
static WEBHOST_READY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// 启动占位主题（settings.editor.theme 启动早期判定）：paint_splash 配色与
/// 窗口类背景刷共同消费，保证深色/护眼用户无浅色闪变
static SPLASH_THEME: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
/// 启动占位品牌 logo（exe 资源 ID 1 crabpad.ico，替代 emoji）：按所需像素尺寸
/// 缓存复用，跨屏 DPI 变更（尺寸不符）时重载；WM_DESTROY 统一销毁
static SPLASH_LOGO: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
static SPLASH_LOGO_SIZE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
/// 启动占位动画定时器 ID：16ms 触发重绘进度条；WebHost 就绪后 KillTimer
const SPLASH_TIMER_ID: usize = 1;
/// 启动占位兜底超时定时器 ID：10s 内未收到前端 ready 强制显示 WebHost
/// （防前端 JS 异常导致永久启动画面）；ready 正常到达则提前解除
const SPLASH_TIMEOUT_TIMER_ID: usize = 2;
/// 大文件流式查找活动序号（P4 后台化）：searchFile 携带的前端递增 seq store 于此，
/// searchCancel 置 0 失效一切；扫描线程各检查点比对，不等即停（迟到回包静默丢弃）
static SEARCH_SEQ: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
/// 会议会话（M1 单活动会话；UI 线程独占，meeting.rs 状态机驱动）
static MEETING: std::sync::Mutex<Option<meeting::MeetingSession>> = std::sync::Mutex::new(None);
/// Serializes file-authoritative meeting mutations while leaving MEETING free during I/O.
static MEETING_PERSIST: std::sync::Mutex<()> = std::sync::Mutex::new(());
/// SQLite meeting history index; unavailable means file-backed scanning remains authoritative.
static MEETING_DB: std::sync::Mutex<Option<db::DbStore>> = std::sync::Mutex::new(None);
/// 会议域配置库（P7-M6）：`<数据根>\meeting.sqlite3`，承载会议设置 + 参会人档案等
/// **权威数据**。与 MEETING_DB（history.sqlite3，可重建派生索引）分库——索引损坏
/// 重建/存储迁移不得波及配置。不可用 = 降级读 settings.json 旧路径（零功能损失）。
static MEETING_CONFIG_DB: std::sync::Mutex<Option<db::DbStore>> = std::sync::Mutex::new(None);
/// 会议设置子树内存权威（meeting_settings 表单键 `meeting` 的 JSON 镜像；
/// meetingSettingsSet 直改缓存+落库，宿主各读点零锁开销）。None = 库不可用，走降级。
static MEETING_SETTINGS: std::sync::Mutex<Option<serde_json::Value>> =
    std::sync::Mutex::new(None);
/// 当前会话目录（meetingNotes 落盘与状态查询定位；None = 无会话）
static MEETING_DIR: std::sync::Mutex<Option<std::path::PathBuf>> = std::sync::Mutex::new(None);
/// 会议事件序号（meetingEvent seq，会话内单调递增防乱序；meetingStart 归零）
static MEETING_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// 会议录音采集句柄（None = 未开录音；M2 meetingRecordOn/Off 驱动）
static MEETING_AUDIO: std::sync::Mutex<Option<meeting_audio::CaptureHandle>> =
    std::sync::Mutex::new(None);

#[derive(Clone)]
struct MeetingPipelineToken {
    generation: u64,
    cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl MeetingPipelineToken {
    fn new(generation: u64) -> Self {
        Self {
            generation,
            cancelled: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }

    fn cancel(&self) {
        self.cancelled
            .store(true, std::sync::atomic::Ordering::Release);
    }

    fn allows(&self, generation: u64) -> bool {
        self.generation == generation && !self.cancelled.load(std::sync::atomic::Ordering::Acquire)
    }
}

fn pipeline_commit_guard<'a>(
    persist: &'a std::sync::Mutex<()>,
    token: &MeetingPipelineToken,
) -> Option<std::sync::MutexGuard<'a, ()>> {
    let guard = persist.lock().unwrap();
    token.allows(token.generation).then_some(guard)
}

#[cfg(test)]
fn pipeline_commit(
    persist: &std::sync::Mutex<()>,
    token: &MeetingPipelineToken,
    commit: impl FnOnce(),
) -> bool {
    let _guard = persist.lock().unwrap();
    if !token.allows(token.generation) {
        return false;
    }
    commit();
    true
}

fn archive_commit(
    persist: &std::sync::Mutex<()>,
    tokens: &[MeetingPipelineToken],
    commit: impl FnOnce(),
) {
    for token in tokens {
        token.cancel();
    }
    let _guard = persist.lock().unwrap();
    commit();
}

struct PipelineSender<T> {
    inner: std::sync::Arc<std::sync::Mutex<Option<std::sync::mpsc::Sender<T>>>>,
}

impl<T> Clone for PipelineSender<T> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

impl<T> PipelineSender<T> {
    fn new(sender: std::sync::mpsc::Sender<T>) -> Self {
        Self {
            inner: std::sync::Arc::new(std::sync::Mutex::new(Some(sender))),
        }
    }

    fn send(&self, value: T) -> Result<(), std::sync::mpsc::SendError<T>> {
        let guard = self.inner.lock().unwrap();
        match guard.as_ref() {
            Some(sender) => sender.send(value),
            None => Err(std::sync::mpsc::SendError(value)),
        }
    }

    fn close(&self) {
        self.inner.lock().unwrap().take();
    }
}

#[derive(Clone, Copy, Debug)]
enum CapturePipelineExit {
    Ended,
    DeviceLost,
    CaptureDisconnected,
}

fn close_sender_for_capture_exit<T>(_exit: CapturePipelineExit, sender: &PipelineSender<T>) {
    sender.close();
}

fn close_sender_for_asr_only<T>(sender: &PipelineSender<T>) {
    sender.close();
}

struct MeetingPipeline {
    meeting_id: String,
    token: MeetingPipelineToken,
    asr_sender: PipelineSender<AsrJob>,
    pipeline_join: Option<std::thread::JoinHandle<()>>,
    asr_join: Option<std::thread::JoinHandle<()>>,
}

static MEETING_PIPELINE_GENERATION: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);
static MEETING_PIPELINES: std::sync::Mutex<Vec<MeetingPipeline>> =
    std::sync::Mutex::new(Vec::new());
/// ASR 切片任务（队列载荷：路径 + 时间窗，时间窗由切片时刻精确携带）
struct AsrJob {
    path: String,
    seq: u32,
    t0: i64,
    t1: i64,
}

/// 待转写切片数（Stopping 后是否需要转写收尾的判定依据）
static MEETING_ASR_PENDING: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// 本地语音转文字子进程（whisper.cpp server；打开会议模式自动拉起、关闭自动结束）
static MEETING_LOCAL_ASR: std::sync::Mutex<Option<std::process::Child>> =
    std::sync::Mutex::new(None);
/// 本地引擎激活位（whisper=子进程 spawn 成功；sherpa=引擎解析成功即置位——
/// 按切片调 CLI 无常驻进程）。None = 本地引擎未激活（走云端/未配置）
static MEETING_LOCAL_ASR_KIND: std::sync::Mutex<Option<LocalAsrKind>> =
    std::sync::Mutex::new(None);
/// 在线 ASR 失败（额度耗尽/网络不可达）后切本地引擎的回退位（用户确认语义：
/// 配置了在线就不启动本地；在线失败才提醒并切本地，置位后本会话内持续用本地）
static MEETING_ASR_FALLBACK: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// 当前会话目录下的音频切片资源（webhost handlers 回放通道消费；None = 拒绝）。
/// 除切片外放行合并产物 recording-full.wav（会议详情「总录音回放」，上限放宽到
/// 512MB——16k/16bit/mono 下 ≈4.5 小时，正常会议远达不到）
pub(crate) fn meeting_audio_asset(name: &str) -> Option<(Vec<u8>, &'static str)> {
    if name.contains("..") || name.contains('\\') || name.contains('/') {
        return None;
    }
    let is_full = name == crate::meeting::FULL_RECORDING_NAME;
    if !is_full && crate::meeting::parse_chunk_seq(name).is_none() {
        return None;
    }
    let dir = MEETING_DIR.lock().unwrap().clone()?;
    let path = dir.join(name);
    let meta = std::fs::metadata(&path).ok()?;
    let cap = if is_full {
        512 * 1024 * 1024
    } else {
        64 * 1024 * 1024
    };
    if !meta.is_file() || meta.len() > cap {
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    Some((bytes, "audio/wav"))
}
/// 后台线程 → UI 线程回包队列（大文件查找增量回包；WM_APP 唤醒 wndproc 派发。
/// with_instance 语义约束 UI 线程独占，后台线程不得直调 WebHost COM）
static HOST_POST_QUEUE: std::sync::Mutex<std::collections::VecDeque<String>> =
    std::sync::Mutex::new(std::collections::VecDeque::new());

/// 后台线程投递回包：入队 + PostMessageW 唤醒 UI 线程派发（单消息循环约定）
fn post_to_ui(json: String) {
    let mut q = HOST_POST_QUEUE.lock().unwrap();
    q.push_back(json);
    let hwnd = main_hwnd();
    if !hwnd.is_null() {
        unsafe { PostMessageW(hwnd, WM_APP, 0, 0) };
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCCALCSIZE => {
            // 无系统标题栏；最大化时客户区限制到工作区（排除任务栏）
            if wp != 0 {
                let params = lp as *mut NCCALCSIZE_PARAMS;
                if !params.is_null()
                    && (GetWindowLongPtrW(hwnd, GWL_STYLE) as u32) & WS_MAXIMIZE != 0
                {
                    let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                    let mut mi: MONITORINFO = std::mem::zeroed();
                    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
                    if GetMonitorInfoW(monitor, &mut mi) != 0 {
                        (*params).rgrc[0] = mi.rcWork;
                    }
                }
                return 0;
            }
            0
        }
        WM_NCHITTEST => {
            // WebHost 子窗口覆盖客户区；宿主仅响应边缘缩放（非最大化时四周 5px）
            let mut pt = POINT {
                x: (lp & 0xFFFF) as i32,
                y: ((lp >> 16) & 0xFFFF) as i32,
            };
            ScreenToClient(hwnd, &mut pt);
            let (w, h) = client_size(hwnd);
            if IsZoomed(hwnd) != 0 {
                return HTCLIENT as LRESULT;
            }
            let (x, y) = (pt.x, pt.y);
            let e = 5;
            let top = y <= e;
            let bottom = y >= h - e;
            let left = x <= e;
            let right = x >= w - e;
            if top && left {
                return HTTOPLEFT as LRESULT;
            }
            if top && right {
                return HTTOPRIGHT as LRESULT;
            }
            if bottom && left {
                return HTBOTTOMLEFT as LRESULT;
            }
            if bottom && right {
                return HTBOTTOMRIGHT as LRESULT;
            }
            if top {
                return HTTOP as LRESULT;
            }
            if bottom {
                return HTBOTTOM as LRESULT;
            }
            if left {
                return HTLEFT as LRESULT;
            }
            if right {
                return HTRIGHT as LRESULT;
            }
            HTCLIENT as LRESULT
        }
        WM_GETMINMAXINFO => {
            let info = lp as *mut MINMAXINFO;
            if !info.is_null() {
                let dpi = GetDpiForWindow(hwnd).max(96);
                let scale = |v: i32| ((v as f32 * dpi as f32 / 96.0).round() as i32).max(v);
                (*info).ptMinTrackSize.x = scale(520);
                (*info).ptMinTrackSize.y = scale(320);
                let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                let mut mi: MONITORINFO = std::mem::zeroed();
                mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
                if GetMonitorInfoW(monitor, &mut mi) != 0 {
                    (*info).ptMaxPosition.x = mi.rcWork.left - mi.rcMonitor.left;
                    (*info).ptMaxPosition.y = mi.rcWork.top - mi.rcMonitor.top;
                    (*info).ptMaxSize.x = mi.rcWork.right - mi.rcWork.left;
                    (*info).ptMaxSize.y = mi.rcWork.bottom - mi.rcWork.top;
                }
            }
            0
        }
        WM_SIZE => {
            apply_webhost_bounds(hwnd);
            0
        }
        WM_PAINT => {
            // 壳先行启动画面：WebHost 孵化期（约 1-2 秒）原生绘制与前端 boot-splash
            // 同构的画面（logo + CrabPad + 不定态进度条），消除窗口出现到前端就绪
            // 之间的白屏与跳变；就绪后 WebHost 子窗口覆盖客户区，本分支不再触发。
            // ValidateRect 快速确认避免重复 WM_PAINT 洪泛。
            if !WEBHOST_READY.load(std::sync::atomic::Ordering::Acquire) {
                paint_splash(hwnd);
            }
            ValidateRect(hwnd, std::ptr::null());
            0
        }
        WM_ERASEBKGND => {
            // 孵化期占位走双缓冲自绘（BitBlt 全覆盖客户区），跳过系统背景擦除，
            // 消除「擦成纯背景 → 逐图元重画」之间的可视闪烁；就绪后恢复默认擦除
            // （边缘 5px 边框带仍依赖背景刷）
            if !WEBHOST_READY.load(std::sync::atomic::Ordering::Acquire) {
                1
            } else {
                DefWindowProcW(hwnd, msg, wp, lp)
            }
        }
        WM_TIMER => {
            // 孵化期进度条动画：整窗失效触发重绘（就绪后 KillTimer + WEBHOST_READY 双保险）
            if wp == SPLASH_TIMER_ID && !WEBHOST_READY.load(std::sync::atomic::Ordering::Acquire) {
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
            // 兜底超时：前端 ready 未达（JS 异常等）也强制显示 WebHost，避免永久启动画面
            if wp == SPLASH_TIMEOUT_TIMER_ID {
                unsafe { reveal_webhost() };
            }
            0
        }
        WM_APP => {
            // 后台线程回包派发（大文件流式查找）：drain 队列逐条投递 WebHost
            while let Some(json) = HOST_POST_QUEUE.lock().unwrap().pop_front() {
                webhost::with_instance(|wv| wv.post_json(&json));
            }
            0
        }
        WM_DESTROY => {
            save_settings_on_close(hwnd);
            // 清理 splash logo 缓存句柄（0 = 未加载）
            let logo = SPLASH_LOGO.swap(0, std::sync::atomic::Ordering::AcqRel);
            if logo != 0 {
                DestroyIcon(logo as HICON);
            }
            // 正常退出清空崩溃备份（P3 Task 5）：崩溃路径不走此处 → 下次启动可检出
            backup::clear_all();
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe fn client_size(hwnd: HWND) -> (i32, i32) {
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    GetClientRect(hwnd, &mut rc);
    (rc.right - rc.left, rc.bottom - rc.top)
}

/// splash 字体：-高度 为像素制字符高度（weight/face 与前端 CSS 对齐）
unsafe fn splash_font(h: i32, weight: i32, face: windows_sys::core::PCWSTR) -> HFONT {
    CreateFontW(
        -h,
        0,
        0,
        0,
        weight,
        0,
        0,
        0,
        DEFAULT_CHARSET as u32,
        OUT_DEFAULT_PRECIS as u32,
        CLIP_DEFAULT_PRECIS as u32,
        CLEARTYPE_QUALITY as u32,
        (DEFAULT_PITCH | FF_DONTCARE) as u32,
        face,
    )
}

/// 单行 DT_CALCRECT 尺寸测量（s 须以 NUL 结尾）
unsafe fn dt_measure(hdc: HDC, font: HFONT, s: &[u16]) -> (i32, i32) {
    let old = SelectObject(hdc, font as _);
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    DrawTextW(hdc, s.as_ptr(), -1, &mut rc, DT_CALCRECT);
    SelectObject(hdc, old);
    (rc.right - rc.left, rc.bottom - rc.top)
}

/// 启动占位品牌 logo（替代 emoji 🦀）：exe 资源 ID 1（crabpad.ico，与窗口图标
/// 同源），按所需物理像素尺寸加载（ICO 多尺寸帧自动选最近）并缓存复用。
unsafe fn splash_logo(size: i32) -> HICON {
    let cached = SPLASH_LOGO.load(std::sync::atomic::Ordering::Acquire);
    if cached != 0 && SPLASH_LOGO_SIZE.load(std::sync::atomic::Ordering::Acquire) == size {
        return cached as HICON;
    }
    if cached != 0 {
        DestroyIcon(cached as HICON);
        SPLASH_LOGO.store(0, std::sync::atomic::Ordering::Release);
    }
    let hinst = GetModuleHandleW(std::ptr::null());
    let hicon = LoadImageW(
        hinst,
        1 as windows_sys::core::PCWSTR, // assets/crabpad.rc：资源 ID 1 主图标
        IMAGE_ICON,
        size,
        size,
        LR_DEFAULTCOLOR,
    ) as HICON;
    if !hicon.is_null() {
        SPLASH_LOGO.store(hicon as isize, std::sync::atomic::Ordering::Release);
        SPLASH_LOGO_SIZE.store(size, std::sync::atomic::Ordering::Release);
    }
    hicon
}

/// 启动占位绘制：与前端 boot-splash 严格同构——logo + CrabPad 品牌行
/// （横排 gap 10）→ 14 → 120×3 胶囊进度条 → 14 → 「正在启动，请稍候…」，
/// 字号 30/28/12、间距 14 均为前端逻辑像素 × DPI；配色随 settings.editor.theme
/// 深浅切换（与 CSS 变量同值，COLORREF = 0x00BBGGRR）；进度条为 1.1s ease-in-out
/// 不定态滑动（SPLASH_TIMER_ID 定时重绘驱动），WebHost 就绪后前端无缝接管。
/// 双缓冲：全部图元先画进内存位图，一次 BitBlt 上屏——16ms 定时重绘不逐图元
/// 直写屏幕，消除「FillRect 抹掉内容 → 逐图元画回」间隙造成的闪烁。
unsafe fn paint_splash(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let hdc = BeginPaint(hwnd, &mut ps);
    if hdc.is_null() {
        return;
    }
    let (w, h) = client_size(hwnd);
    let dpi = GetDpiForWindow(hwnd).max(96) as i32;
    let px = |v: i32| v * dpi / 96;
    let theme =
        webhost::ThemeKind::from_u8(SPLASH_THEME.load(std::sync::atomic::Ordering::Acquire));
    let (bg, text, text2, accent, bar_track) = match theme {
        // 深色组：--chrome #1e1e20 / --text #e8e8ea / --text2 #98989d
        // / --accent #e8e8ea（曜石黑主题：深色 accent 为白）/ --border #3a3a3d
        webhost::ThemeKind::Dark => (
            0x00201E1Eu32,
            0x00EAE8E8,
            0x009D9898,
            0x00EAE8E8,
            0x003D3A3A,
        ),
        // 护眼组：--chrome #cfedd4 / --text #1d1d1f / --text2 #5f6b61
        // / --accent #1d1d1f / --border #b5d6bc
        webhost::ThemeKind::Green => (0x00D4EDCF, 0x001F1D1D, 0x00616B5F, 0x001F1D1D, 0x00BCD6B5),
        // 浅色组：--chrome #f5f5f7 / --text #1d1d1f / --text2 #86868b
        // / --accent #1d1d1f（曜石黑主题：浅色 accent 为黑）/ --border #e8e8ed
        webhost::ThemeKind::Light => (0x00F7F5F5, 0x001F1D1D, 0x008B8686, 0x001F1D1D, 0x00EDE8E8),
    };

    // 双缓冲画布：与窗口 DC 同尺寸兼容位图
    let mem = CreateCompatibleDC(hdc);
    let bmp = CreateCompatibleBitmap(hdc, w, h);
    let old_bmp = SelectObject(mem, bmp as _);

    let brush = CreateSolidBrush(bg);
    let rc_bg = RECT {
        left: 0,
        top: 0,
        right: w,
        bottom: h,
    };
    FillRect(mem, &rc_bg, brush);
    DeleteObject(brush as _);

    let font_word = splash_font(px(28), FW_SEMIBOLD as i32, w!("Segoe UI"));
    let font_hint = splash_font(px(12), FW_NORMAL as i32, w!("Segoe UI"));
    let word: Vec<u16> = "CrabPad".encode_utf16().chain(std::iter::once(0)).collect();
    let hint: Vec<u16> = "正在启动，请稍候…"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let (word_w, word_h) = dt_measure(hdc, font_word, &word);
    let (_, hint_h) = dt_measure(hdc, font_hint, &hint);
    let logo_size = px(30);
    let logo = splash_logo(logo_size);

    // 垂直布局：brand(max(logo,word)) → 14 → bar(120×3) → 14 → hint，整体垂直居中
    let brand_h = word_h.max(logo_size);
    let total = brand_h + px(14) + px(3) + px(14) + hint_h;
    let top = h / 2 - total / 2;
    let brand_w = logo_size + px(10) + word_w;
    let bx = w / 2 - brand_w / 2;

    let old_mode = SetBkMode(mem, TRANSPARENT as i32);
    // 品牌行：logo 与 word 各自在 brand 带内垂直居中（对齐 flex align-center）
    if !logo.is_null() {
        DrawIconEx(
            mem,
            bx,
            top + (brand_h - logo_size) / 2,
            logo,
            logo_size,
            logo_size,
            0,
            std::ptr::null_mut(),
            DI_NORMAL,
        );
    }
    let old_text = SetTextColor(mem, text);
    let old_font = SelectObject(mem, font_word);
    let w_left = bx + logo_size + px(10);
    let mut rc_w = RECT {
        left: w_left,
        top: top,
        right: w_left + word_w,
        bottom: top + brand_h,
    };
    DrawTextW(
        mem,
        word.as_ptr(),
        -1,
        &mut rc_w,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );

    // 进度条：胶囊底（border 色）+ 40% 宽 accent 填充自左滑出至右；
    // 相位取开机毫秒，1.1s ease-in-out 循环（与 CSS boot-slide 同参数，
    // easeInOutQuad 近似 cubic-bezier(0.42,0,0.58,1)）
    let (bar_l, bar_t) = (w / 2 - px(60), top + brand_h + px(14));
    let (bar_r, bar_b) = (bar_l + px(120), bar_t + px(3));
    let null_pen = CreatePen(PS_NULL as i32, 0, 0);
    let old_pen = SelectObject(mem, null_pen as _);
    let track_brush = CreateSolidBrush(bar_track);
    let old_brush = SelectObject(mem, track_brush as _);
    RoundRect(mem, bar_l, bar_t, bar_r + 1, bar_b + 1, px(3), px(3));
    let fill_w = px(48); // 40% × 120
    let phase = (GetTickCount() % 1100) as f64 / 1100.0;
    let ease = if phase < 0.5 {
        2.0 * phase * phase
    } else {
        1.0 - (2.0 * phase - 2.0).powi(2) / 2.0
    };
    let fill_x = bar_l as f64 - fill_w as f64 + ease * ((bar_r - bar_l) + fill_w) as f64;
    SaveDC(mem);
    IntersectClipRect(mem, bar_l, bar_t, bar_r + 1, bar_b + 1); // 对齐 overflow:hidden
    let fill_brush = CreateSolidBrush(accent);
    SelectObject(mem, fill_brush as _);
    RoundRect(
        mem,
        fill_x as i32,
        bar_t,
        fill_x as i32 + fill_w + 1,
        bar_b + 1,
        px(3),
        px(3),
    );
    RestoreDC(mem, -1);

    // 提示行
    SetTextColor(mem, text2);
    SelectObject(mem, font_hint);
    let h_top = bar_b + px(14);
    let mut rc_h = RECT {
        left: 0,
        top: h_top,
        right: w,
        bottom: h_top + hint_h,
    };
    DrawTextW(
        mem,
        hint.as_ptr(),
        -1,
        &mut rc_h,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );

    // 还原 GDI 状态并清理自建对象
    SelectObject(mem, old_brush);
    SelectObject(mem, old_pen);
    SelectObject(mem, old_font);
    SetTextColor(mem, old_text);
    SetBkMode(mem, old_mode);
    DeleteObject(track_brush as _);
    DeleteObject(fill_brush as _);
    DeleteObject(null_pen as _);
    DeleteObject(font_word as _);
    DeleteObject(font_hint as _);

    // 一次上屏（原子替换整帧，配合 WM_ERASEBKGND 拦截 → 无可视闪烁）
    BitBlt(hdc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
    SelectObject(mem, old_bmp);
    DeleteObject(bmp as _);
    DeleteDC(mem);
    let _ = EndPaint(hwnd, &ps);
}

/// 前端就绪收尾（ready 或 10s 兜底触发）：显示 WebHost（孵化期白闪已被隐藏态
/// 吸收，此刻前端 Splash 已在屏，视觉无缝）+ 停原生占位与两个定时器。
/// WEBHOST_READY 先查后置保证幂等（ready 与超时两路竞争只生效一次）。
unsafe fn reveal_webhost() {
    if WEBHOST_READY.load(std::sync::atomic::Ordering::Acquire) {
        return;
    }
    WEBHOST_READY.store(true, std::sync::atomic::Ordering::Release);
    let hwnd = main_hwnd();
    if hwnd != std::ptr::null_mut() {
        KillTimer(hwnd, SPLASH_TIMER_ID);
        KillTimer(hwnd, SPLASH_TIMEOUT_TIMER_ID);
    }
    webhost::with_instance(|wv| wv.set_visible(true));
    webhost::diag("reveal: webhost visible");
}

/// 读取主窗口句柄（0 = 窗口尚未创建；与写入侧 Release/Acquire 配对同步）
fn main_hwnd() -> HWND {
    MAIN_HWND.load(std::sync::atomic::Ordering::Acquire) as HWND
}

/// WebHost 边界：非最大化时四边内缩 5px 露出宿主缩放边框；最大化铺满
unsafe fn apply_webhost_bounds(hwnd: HWND) {
    webhost::with_instance(|wv| {
        let (w, h) = client_size(hwnd);
        let inset = if IsZoomed(hwnd) != 0 { 0 } else { 5 };
        wv.resize(RECT {
            left: inset,
            top: inset,
            right: (w - inset).max(inset),
            bottom: (h - inset).max(inset),
        });
    });
}

/// 枚举全部显示器（物理像素）：(显示器全矩形, 工作区矩形)。失败返回空表（校验放行）。
unsafe fn collect_screens() -> Vec<(RECT, RECT)> {
    static SCREENS: std::sync::Mutex<Vec<(RECT, RECT)>> = std::sync::Mutex::new(Vec::new());
    unsafe extern "system" fn on_monitor(
        hmon: HMONITOR,
        _: HDC,
        _: *mut RECT,
        _: LPARAM,
    ) -> windows_sys::core::BOOL {
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(hmon, &mut mi) != 0 {
            if let Ok(mut v) = SCREENS.lock() {
                v.push((mi.rcMonitor, mi.rcWork));
            }
        }
        1
    }
    if let Ok(mut v) = SCREENS.lock() {
        v.clear();
    }
    EnumDisplayMonitors(std::ptr::null_mut(), std::ptr::null(), Some(on_monitor), 0);
    SCREENS.lock().map(|v| v.clone()).unwrap_or_default()
}

/// 保存的窗口几何校验（纯函数，可单测）。screens = (显示器全矩形, 工作区矩形) 列表。
/// 规则：与所有显示器都无交集（整体在屏外）→ None（调用方回默认位置）；
/// 有交集 → 取交集面积最大的屏为目标屏，尺寸压入其工作区、左上角平移进工作区。
/// screens 为空（枚举失败）保守原样放行。
fn sanitize_window_geom(
    g: &settings::WindowGeom,
    screens: &[(RECT, RECT)],
) -> Option<settings::WindowGeom> {
    if screens.is_empty() {
        return Some(*g);
    }
    let (wl, wt, wr, wb) = (g.x, g.y, g.x + g.w, g.y + g.h);
    let mut best: Option<(i64, RECT)> = None;
    for &(mon, work) in screens {
        let (il, it, ir, ib) = (
            wl.max(mon.left),
            wt.max(mon.top),
            wr.min(mon.right),
            wb.min(mon.bottom),
        );
        if ir <= il || ib <= it {
            continue;
        }
        let area = ((ir - il) as i64) * ((ib - it) as i64);
        if best.as_ref().map_or(true, |(a, _)| area > *a) {
            best = Some((area, work));
        }
    }
    // 交集面积最大的屏的工作区（无交集时 best=None → 回默认）
    let work = best?.1;
    let w = g.w.min(work.right - work.left);
    let h = g.h.min(work.bottom - work.top);
    let x = g.x.clamp(work.left, (work.right - w).max(work.left));
    let y = g.y.clamp(work.top, (work.bottom - h).max(work.top));
    Some(settings::WindowGeom {
        x,
        y,
        w,
        h,
        maximized: g.maximized,
    })
}

fn main() {
    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        // WebHost 官方要求：创建环境 API（见 webhost::Loader::create_env）调用之前，调用线程须完成
        // STA COM 初始化（ICoreHostEnvironment 单线程且依赖 COM 组件；缺失会导致环境
        // 创建失败，文档示例即 CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED)）。
        // S_OK/S_FALSE 均可接受；异常模式由 WebHost 自身错误码暴露，不在此重复判断。
        let cohr = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        webhost::diag(&format!("main: CoInitializeEx hr=0x{cohr:08X}"));

        // 设置加载提前至注册窗口类之前：启动占位画面（paint_splash 深浅配色）与
        // 窗口背景刷均依赖 settings.editor.theme，须在首个 WM_PAINT 前就绪；
        // 窗口几何恢复（无记录→默认位置与 P0 固定初始尺寸）亦由此 cfg 驱动
        let mut cfg = settings::load();
        // 诊断日志开关（editor.diagLog 持久化；须在 WebHost 创建前注入，create 期即有 diag 留痕）
        webhost::set_diag_enabled(
            cfg.editor
                .get("diagLog")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false),
        );
        let theme = webhost::ThemeKind::from_setting(
            cfg.editor.get("theme").and_then(serde_json::Value::as_str),
        );
        SPLASH_THEME.store(theme.to_u8(), std::sync::atomic::Ordering::Release);
        // 内存上限（editor.jsHeapMB，默认 1024 MB，0 = 不限）：经 WebHost 环境选项注入
        // --js-flags=--max-old-space-size=N 限制前端 JS 堆增长，超限时 V8 更积极 GC；
        // 同时启动守护线程周期修剪工作集（物理占用回落，账面不变）
        let js_heap_mb = cfg
            .editor
            .get("jsHeapMB")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(1024);
        let mut args = String::new();
        if js_heap_mb > 0 {
            args.push_str(&format!("--js-flags=--max-old-space-size={js_heap_mb}"));
        }
        webhost::set_browser_args(args);
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: LoadIconW(hinst, 1 as *const u16), // assets/crabpad.rc：资源 ID 1
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            // 与 paint_splash 背景同色（--chrome：浅 #f5f5f7 / 深 #1e1e20 / 护眼 #cfedd4）
            hbrBackground: CreateSolidBrush(theme.chrome_bg()),
            lpszMenuName: std::ptr::null(),
            lpszClassName: w!("CrabPad"),
        };
        RegisterClassW(&wc);
        // 计划中的缓存清理（P3 Task 7）：必须在 WebHost 创建前执行（Runtime 持锁后无法删）；
        // 清完即复位标记落盘——后续即使异常退出也不重复清理
        if cfg.cache.clean_on_exit {
            if let Some(udf) = settings::active_udf(&cfg) {
                cache::clean_contents(&udf);
            }
            cfg.cache.clean_on_exit = false;
            settings::save(&cfg);
        }
        // 保存几何校验：拔外接屏/改分辨率后，上次窗口可能整体或大部分落在屏幕外
        // （表现如设置面板按钮不可见不可点）。与所有显示器无交集 → 回默认位置尺寸；
        // 有交集 → 尺寸压入目标屏工作区、左上角平移进工作区（几何合法则原样放行）
        let geom = cfg
            .window
            .as_ref()
            .and_then(|g| sanitize_window_geom(g, &collect_screens()));
        let (x, y, w, h) = match geom {
            Some(g) => (g.x, g.y, g.w, g.h),
            None => (CW_USEDEFAULT, CW_USEDEFAULT, INIT_W, INIT_H),
        };
        let hwnd = CreateWindowExW(
            0,
            w!("CrabPad"),
            w!("CrabPad"),
            // 无系统标题栏，保留缩放边框/最小/最大化；WS_CLIPCHILDREN 防子窗口闪烁
            WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_CLIPCHILDREN,
            x,
            y,
            w,
            h,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        );
        MAIN_HWND.store(hwnd as isize, std::sync::atomic::Ordering::Release);

        let corner: i32 = DWMWCP_ROUND;
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const i32 as *const c_void,
            4,
        );

        // 上次以最大化退出 → 恢复最大化
        if geom.map(|g| g.maximized).unwrap_or(false) {
            ShowWindow(hwnd, SW_MAXIMIZE);
        } else {
            ShowWindow(hwnd, SW_SHOW);
        }
        UpdateWindow(hwnd);

        // 壳先行启动画面动画：16ms 定时器驱动进度条重绘（创建期泵 pump_one 派发）
        SetTimer(hwnd, SPLASH_TIMER_ID, 16, None);

        // WebHost 创建失败：runtime 缺失给引导，其余给错误码
        // --dev-ui：导航 Vite dev server（cd ui && npm run dev 后 cargo run -- --dev-ui）
        let dev = std::env::args().any(|a| a == "--dev-ui");
        let target = if dev {
            webhost::NavTarget::Dev("http://localhost:5173/")
        } else {
            webhost::NavTarget::Embedded
        };
        // --shot [path]：P3 Task 8 回归截图模式——创建窗口/WebHost 后固定延迟 3s
        // 等首帧渲染（未接 NavigationCompleted 回调，工具场景可接受的简化），
        // 截 PNG 后自动退出；path 缺省 %TEMP%\crabpad-shot.png
        let shot_path = shot_target();
        // 命令行文件参数（shell 关联启动 "%1"）：Init 时作为首个打开的文件下发
        let open_path = startup_open(&std::env::args().collect::<Vec<_>>());
        *STARTUP_OPEN.lock().unwrap() = open_path;
        // UDF 解析（P3 Task 7）：便携 Data\Cache > 自定义 cache.udfPath > %LOCALAPPDATA% 默认
        let Some(udf) = settings::active_udf(&cfg) else {
            let wmsg: Vec<u16> = "无法确定用户数据目录（LOCALAPPDATA 环境缺失）。"
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            MessageBoxW(hwnd, wmsg.as_ptr(), w!("CrabPad"), MB_ICONERROR);
            return;
        };
        *STARTUP_UDF.lock().unwrap() = Some(udf.clone());
        if let Err(e) = webhost::create(hwnd, target, udf, theme) {
            let msg = match &e {
                webhost::WebHostError::NoRuntime => {
                    "未检测到浏览器内核运行时（Evergreen Runtime）。\n\nCrabPad 需要系统安装 Evergreen 运行时后才能启动。\n请更新系统或安装相关运行时组件后重试。".to_string()
                }
                other => format!("浏览器内核初始化失败：{other}"),
            };
            let wmsg: Vec<u16> = msg.encode_utf16().chain(std::iter::once(0)).collect();
            MessageBoxW(hwnd, wmsg.as_ptr(), w!("CrabPad"), MB_ICONERROR);
            return;
        }
        apply_webhost_bounds(hwnd);
        // 壳先行收尾（v2 隐藏孵化）：WebHost 隐藏中（create 内 put_IsVisible(false)），
        // 原生启动画面持续动画；前端桥 ready → reveal_webhost 才显示（见 Init 分支）。
        // 10s 兜底定时器防前端异常导致永久启动画面。
        SetTimer(hwnd, SPLASH_TIMEOUT_TIMER_ID, 10_000, None);
        *SETTINGS.lock().unwrap() = Some(cfg); // WebHost 就绪后设置才生效（失败路径不落盘）
        // SQLite is a rebuildable acceleration layer; rebuild every retained root at startup.
        // 打开失败且属损坏（malformed/not a database）→ 删库自动重建；其余失败退回文件扫描。
        let roots = meeting_storage_roots();
        if let Some(root) = roots.first() {
            let db_path = root.join("history.sqlite3");
            if let Some(store) = open_meeting_db(&db_path, &roots) {
                *MEETING_DB.lock().unwrap() = Some(store);
            }
        }

        // 桥消息分发（UI 线程回调）
        webhost::set_message_sink(|raw| {
            // 诊断（CRABPAD_DIAG）：readLines 入站留痕，裁决大文件换窗「请求未达宿主」嫌疑；
            // parse_inbound 失败时此日志仍出（与下方分支日志对比即定位解析丢弃）
            if raw.contains("\"readLines\"") {
                webhost::diag(&format!("bridge: <- {raw}"));
            }
            let Ok(msg) = bridge::parse_inbound(raw) else {
                return;
            }; // 白名单外忽略
            match bridge::handle(msg) {
                bridge::HostAction::Init => {
                    // 前端 ready（Vue 已挂载、Splash 在屏）：隐藏孵化结束，无缝显示 WebHost
                    reveal_webhost();
                    webhost::with_instance(|wv| {
                        wv.post_json(&bridge::outbound_init());
                        // 会话恢复紧随 init 下发（null = 无会话，前端不必等待恢复）
                        let s = session::load();
                        wv.post_json(&bridge::outbound_session_restore(s.as_ref()));
                        // 最近工作区恢复（P4 后迭代）：上次工作区目录仍存在 → 复用
                        // workspaceRoot 回包展开侧栏；不写回 settings（避免启动写盘），
                        // 目录丢失静默跳过
                        let last_ws = SETTINGS
                            .lock()
                            .unwrap()
                            .as_ref()
                            .and_then(|s| s.recent_workspaces.first().cloned());
                        if let Some(ws) = last_ws {
                            if std::path::Path::new(&ws.path).is_dir() {
                                wv.post_json(&bridge::outbound_workspace_root(Some(&ws.path)));
                            }
                        }
                        // 崩溃备份检测（P3 Task 5）：正常退出已清空备份目录，
                        // 有残留 .bak 且新于原文件 = 上次异常退出 → 通知前端横幅
                        let cands = backup::list_recoverable();
                        if !cands.is_empty() {
                            wv.post_json(&bridge::outbound_recovery_candidates(&cands));
                        }
                        // 启动文件（关联双击/命令行）：紧随 init 下发，复用 fileOpen 全链路
                        //（含大文件 fileLarge 通道与 recent 记录，前端零特判）
                        if let Some(p) = STARTUP_OPEN.lock().unwrap().take() {
                            wv.post_json(&flow_open(Some(&p)));
                        }
                    });
                }
                bridge::HostAction::WindowMin => {
                    ShowWindow(main_hwnd(), SW_MINIMIZE);
                }
                bridge::HostAction::WindowMax => {
                    if IsZoomed(main_hwnd()) != 0 {
                        ShowWindow(main_hwnd(), SW_RESTORE);
                    } else {
                        ShowWindow(main_hwnd(), SW_MAXIMIZE);
                    }
                }
                bridge::HostAction::WindowClose => {
                    SendMessageW(main_hwnd(), WM_CLOSE, 0, 0);
                }
                bridge::HostAction::WindowDrag => {
                    ReleaseCapture();
                    SendMessageW(main_hwnd(), WM_NCLBUTTONDOWN, HTCAPTION as WPARAM, 0);
                }
                bridge::HostAction::ShellOpen(url) => ffi::shell_open_url(&url),
                bridge::HostAction::EchoReply(t) => {
                    webhost::with_instance(|wv| wv.post_json(&bridge::outbound_echo_reply(&t)));
                }
                bridge::HostAction::FileOpen(path) => {
                    let reply = flow_open(path.as_deref());
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::FileSave {
                    path,
                    text,
                    encoding,
                    force,
                } => {
                    let reply = flow_save(&path, &text, encoding.as_deref(), force);
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::FileSaveAs { text, encoding } => {
                    let reply = flow_save_as(&text, encoding.as_deref());
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::DiffPick => {
                    let reply = flow_diff_pick();
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::SettingsGet => {
                    let reply = match SETTINGS.lock().unwrap().as_ref() {
                        Some(s) => bridge::outbound_settings_loaded(&s.editor),
                        None => bridge::outbound_settings_loaded(&serde_json::json!({})),
                    };
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::SettingsPut(editor) => {
                    // 诊断日志开关即时生效（保存即翻转写盘门控，无需重启）
                    webhost::set_diag_enabled(
                        editor
                            .get("diagLog")
                            .and_then(serde_json::Value::as_bool)
                            .unwrap_or(false),
                    );
                    let changed = {
                        let mut guard = SETTINGS.lock().unwrap();
                        guard.as_mut().is_some_and(|settings| {
                            let changed = apply_editor_settings(
                                settings,
                                editor,
                                settings::data_root().as_deref(),
                            );
                            settings::save(settings);
                            changed
                        })
                    };
                    if changed {
                        let reply = flow_meeting_storage_migrate();
                        webhost::with_instance(|wv| wv.post_json(&reply));
                    }
                }
                bridge::HostAction::RecentFiles => {
                    let reply = match SETTINGS.lock().unwrap().as_ref() {
                        Some(s) => bridge::outbound_recent_files(&s.recent),
                        None => bridge::outbound_recent_files(&[]),
                    };
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::RecentWorkspaces => {
                    let reply = match SETTINGS.lock().unwrap().as_ref() {
                        Some(s) => bridge::outbound_recent_workspaces(&s.recent_workspaces),
                        None => bridge::outbound_recent_workspaces(&[]),
                    };
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::WorkspaceOpenPath(path) => {
                    // 目录存在 → 记录并回根；不存在 → 回 null（前端静默，列表条目保留）
                    let ok = std::path::Path::new(&path).is_dir();
                    if ok {
                        if let Some(s) = SETTINGS.lock().unwrap().as_mut() {
                            settings::push_recent_workspace(s, &path);
                            settings::save(s);
                        }
                    }
                    let reply = bridge::outbound_workspace_root(if ok {
                        Some(path.as_str())
                    } else {
                        None
                    });
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::WorkspaceRemove(path) => {
                    // 仅移除最近列表记录（当前工作区/侧栏不受影响）→ 回最新列表刷新菜单
                    let reply = {
                        let mut guard = SETTINGS.lock().unwrap();
                        match guard.as_mut() {
                            Some(s) => {
                                settings::remove_recent_workspace(s, &path);
                                settings::save(s);
                                bridge::outbound_recent_workspaces(&s.recent_workspaces)
                            }
                            None => bridge::outbound_recent_workspaces(&[]),
                        }
                    };
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::WorkspaceAliasSet { path, alias } => {
                    // 设置/清除工作区别名（P4 后迭代；settings 层负责 trim/长度上限）→
                    // 回最新列表刷新菜单；路径未在最近列表（false）静默仍回列表
                    let reply = {
                        let mut guard = SETTINGS.lock().unwrap();
                        match guard.as_mut() {
                            Some(s) => {
                                settings::set_workspace_alias(s, &path, &alias);
                                settings::save(s);
                                bridge::outbound_recent_workspaces(&s.recent_workspaces)
                            }
                            None => bridge::outbound_recent_workspaces(&[]),
                        }
                    };
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::SessionSave { tabs, active } => {
                    // 前端定时 tick / 退出前触发；落盘失败静默（下一 tick 重试，退出路径不阻断）
                    session::save(&serde_json::json!({ "tabs": tabs, "active": active }));
                }
                bridge::HostAction::FormatTextReq {
                    req_id,
                    format,
                    action,
                    text,
                } => {
                    let reply = flow_format(req_id, &format, &action, &text);
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::ReadImage(path) => {
                    let reply = flow_read_image(&path);
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::ImagePaste {
                    data_base64,
                    md_path,
                } => {
                    let reply = flow_image_paste(&data_base64, md_path.as_deref());
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::BackupSave(tabs) => {
                    // 自动保存 tick 附带（P3 Task 5）；写失败静默（下一 tick 重试）
                    for t in &tabs {
                        backup::write_backup(&t.path, &t.text);
                    }
                }
                bridge::HostAction::ReadBackup(path) => {
                    let reply = match backup::read_backup(&path) {
                        Ok(text) => bridge::outbound_backup_content(&path, &text, None),
                        Err(e) => bridge::outbound_backup_content(&path, "", Some(&e)),
                    };
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::ClearBackups => {
                    backup::clear_all();
                }
                bridge::HostAction::ReadLines {
                    path,
                    encoding,
                    start_line,
                    count,
                } => {
                    // 诊断（CRABPAD_DIAG）：分支进入 + 读取结果 + 回包投递三段留痕
                    webhost::diag(&format!(
                        "readLines: recv path={path} start={start_line} count={count}"
                    ));
                    let reply = match host::read_lines(
                        &path,
                        encoding.as_deref(),
                        start_line.max(1) as u64,
                        count.max(1) as u64,
                    ) {
                        Ok(w) => {
                            webhost::diag(&format!(
                                "readLines: served start={} count={} total={}",
                                w.start_line, w.count, w.total_lines
                            ));
                            bridge::outbound_lines_read(
                                &path,
                                w.start_line,
                                w.count,
                                w.total_lines,
                                &w.text,
                            )
                        }
                        Err(e) => {
                            webhost::diag(&format!("readLines: ERR {e}"));
                            bridge::outbound_file_io_error("readLines", &e)
                        }
                    };
                    webhost::with_instance(|wv| wv.post_json(&reply));
                    webhost::diag("readLines: reply posted");
                }
                bridge::HostAction::WriteSlice {
                    path,
                    encoding,
                    start_line,
                    end_line,
                    total_lines_before,
                    text,
                } => {
                    let reply = match host::write_slice(
                        &path,
                        encoding.as_deref(),
                        start_line.max(1) as u64,
                        end_line.max(1) as u64,
                        total_lines_before.max(1) as u64,
                        &text,
                    ) {
                        Ok(new_total) => bridge::outbound_slice_saved(&path, new_total),
                        Err(e) => bridge::outbound_file_io_error("slice", &e),
                    };
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::SearchFile {
                    seq,
                    path,
                    encoding,
                    conditions,
                } => {
                    // P4 后台化：登记活动序号（在途旧查询随即失效），扫描移后台线程；
                    // 进度/增量批次/终包一律经 post_to_ui（WM_APP → UI 线程投递）
                    SEARCH_SEQ.store(seq, std::sync::atomic::Ordering::Release);
                    std::thread::spawn(move || {
                        // 每事件先比失效：序号被新查询/searchCancel 取代即停（不回包）
                        let mut on_event = |ev: host::SearchEvent| -> bool {
                            if SEARCH_SEQ.load(std::sync::atomic::Ordering::Acquire) != seq {
                                return false;
                            }
                            match ev {
                                host::SearchEvent::Progress { scanned, hits } => {
                                    post_to_ui(bridge::outbound_search_progress(
                                        &path, seq, scanned, hits,
                                    ));
                                }
                                host::SearchEvent::Batch(lines) => {
                                    post_to_ui(bridge::outbound_search_result(
                                        &path, seq, &lines, false, false,
                                    ));
                                }
                            }
                            true
                        };
                        let outcome = host::search_file(
                            &path,
                            encoding.as_deref(),
                            &conditions,
                            &mut on_event,
                        );
                        // 终包/错误仅在仍为活动查询时回送（取消路径静默退出）
                        if SEARCH_SEQ.load(std::sync::atomic::Ordering::Acquire) != seq {
                            return;
                        }
                        match outcome {
                            Ok(host::SearchOutcome::Done { rest, truncated }) => {
                                post_to_ui(bridge::outbound_search_result(
                                    &path, seq, &rest, truncated, true,
                                ));
                            }
                            Ok(host::SearchOutcome::Cancelled) => {}
                            Err(e) => {
                                post_to_ui(bridge::outbound_file_io_error("search", &e));
                            }
                        }
                    });
                }
                bridge::HostAction::SearchCancel => {
                    // 失效一切在途查询（扫描线程下个检查点退出，无回包）
                    SEARCH_SEQ.store(0, std::sync::atomic::Ordering::Release);
                }
                bridge::HostAction::CacheInfo => {
                    let reply = flow_cache_info();
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::CacheSetUdf(path) => {
                    let reply = flow_cache_set_udf(&path);
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::CacheBrowse => {
                    let picked =
                        host::prompt_pick_folder().map(|p| p.to_string_lossy().into_owned());
                    let reply = bridge::outbound_cache_picked(picked.as_deref());
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::CacheClean => {
                    // 运行期 Runtime 锁 UDF 无法即清：置计划标记，下次启动早期执行
                    if let Some(s) = SETTINGS.lock().unwrap().as_mut() {
                        s.cache.clean_on_exit = true;
                        settings::save(s);
                    }
                    let reply = bridge::outbound_cache_clean_scheduled();
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::PortableSet(enabled) => {
                    let reply = flow_portable_set(enabled);
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::WorkspaceOpen => {
                    let picked =
                        host::prompt_pick_folder().map(|p| p.to_string_lossy().into_owned());
                    // 选定即记录最近工作区（取消不记录）
                    if let Some(p) = picked.as_deref() {
                        if let Some(s) = SETTINGS.lock().unwrap().as_mut() {
                            settings::push_recent_workspace(s, p);
                            settings::save(s);
                        }
                    }
                    let reply = bridge::outbound_workspace_root(picked.as_deref());
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::WorkspaceList(path) => {
                    let reply = match host::list_dir(&path) {
                        Ok(entries) => bridge::outbound_workspace_entries(&path, &entries, None),
                        Err(e) => bridge::outbound_workspace_entries(&path, &[], Some(&e)),
                    };
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::PickFolder => {
                    let picked =
                        host::prompt_pick_folder().map(|p| p.to_string_lossy().into_owned());
                    let reply = bridge::outbound_folder_picked(picked.as_deref());
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::SearchInFiles {
                    root,
                    pattern,
                    case_sensitive,
                    whole_word,
                    filters,
                } => {
                    let reply = match host::search_in_files(
                        &root,
                        &pattern,
                        case_sensitive,
                        whole_word,
                        &filters,
                    ) {
                        Ok(r) => bridge::outbound_search_in_files(
                            &r.results,
                            r.truncated,
                            r.scanned,
                            r.skipped,
                            None,
                        ),
                        Err(e) => bridge::outbound_search_in_files(&[], false, 0, 0, Some(&e)),
                    };
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::ReplaceInFiles {
                    root,
                    pattern,
                    replacement,
                    case_sensitive,
                    whole_word,
                    filters,
                } => {
                    let reply = match host::replace_in_files(
                        &root,
                        &pattern,
                        &replacement,
                        case_sensitive,
                        whole_word,
                        &filters,
                        &backup::write_backup, // 替换前文本留底（崩溃恢复目录可找回）
                    ) {
                        Ok(stats) => bridge::outbound_replace_in_files(
                            stats.files,
                            stats.replacements,
                            &stats.errors,
                            None,
                        ),
                        Err(e) => bridge::outbound_replace_in_files(0, 0, &[], Some(&e)),
                    };
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::RunCommand(command) => {
                    let reply = match ffi::run_command_detached(&command) {
                        Ok(()) => bridge::outbound_run_command(true, None),
                        Err(e) => bridge::outbound_run_command(false, Some(&e)),
                    };
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::PluginList => {
                    // 系统插件（内嵌）+ 磁盘插件合并（系统在前）；数据根缺失 = 仅系统
                    let root = settings::data_root().map(|r| r.join("plugins"));
                    let enabled = |id: &str| {
                        SETTINGS
                            .lock()
                            .unwrap()
                            .as_ref()
                            .map(|s| settings::plugin_enabled(s, id))
                            .unwrap_or(true)
                    };
                    let (items, dir) = plugins::list_payload(root.as_deref(), enabled);
                    let reply = bridge::outbound_plugin_list(items, dir.as_deref());
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::PluginSetEnabled { id, enabled } => {
                    // 只写状态不卸载贡献（重启生效语义）；落盘失败回包带 error
                    let error = match SETTINGS.lock().unwrap().as_mut() {
                        Some(s) => {
                            settings::set_plugin_enabled(s, &id, enabled);
                            settings::save(s);
                            None
                        }
                        None => Some("设置未就绪".to_string()),
                    };
                    let reply =
                        bridge::outbound_plugin_set_enabled(error.is_none(), error.as_deref());
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::PluginUninstall(id) => {
                    let result = match settings::data_root() {
                        Some(root) => plugins::remove(&root.join("plugins"), &id),
                        None => Err("无法定位数据目录".to_string()),
                    };
                    let reply = match result {
                        Ok(()) => bridge::outbound_plugin_uninstall(true, None),
                        Err(e) => bridge::outbound_plugin_uninstall(false, Some(&e)),
                    };
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::None => {}
                bridge::HostAction::MemInfo => {
                    let reply = flow_mem_info();
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::MemRelease => {
                    let reply = flow_mem_release();
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                /* ---------- 会议纪要（M1） ---------- */
                bridge::HostAction::MeetingStart {
                    title,
                    participants,
                    project,
                } => {
                    // 建会写盘+索引：IO 型后台化（UI 线程只渲染约定；同步跑会与
                    // 后台 list 的 DB 写锁互等成环——AppHang 根因）
                    let _ = std::thread::Builder::new()
                        .name("meeting-start".into())
                        .spawn(move || {
                            let reply = flow_meeting_start(title, participants, project);
                            post_to_ui(reply);
                        });
                }
                bridge::HostAction::MeetingCreateDraft {
                    project,
                    title,
                    participants,
                } => {
                    let _ = std::thread::Builder::new()
                        .name("meeting-create".into())
                        .spawn(move || {
                            let reply =
                                flow_meeting_create_draft(&project, &title, participants);
                            post_to_ui(reply);
                        });
                }
                bridge::HostAction::MeetingStartDraft { meeting_id } => {
                    let _ = std::thread::Builder::new()
                        .name("meeting-start-draft".into())
                        .spawn(move || {
                            let reply = flow_meeting_start_draft(&meeting_id);
                            post_to_ui(reply);
                        });
                }
                bridge::HostAction::MeetingUpdateParticipants {
                    meeting_id,
                    participants,
                } => {
                    let reply = flow_meeting_update_participants(&meeting_id, participants);
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::MeetingPause => {
                    let reply = flow_meeting_ev(meeting::MeetingEv::Pause, "pause");
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::MeetingResume => {
                    let reply = flow_meeting_ev(meeting::MeetingEv::Resume, "resume");
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::MeetingStop => {
                    let reply = flow_meeting_ev(meeting::MeetingEv::Stop, "stop");
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::MeetingCancel => {
                    let reply = flow_meeting_ev(meeting::MeetingEv::Cancel, "cancel");
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::MeetingStatus => {
                    // 轮询对账含 recordings 目录枚举 + bundled 引擎文件探测：
                    // IO 型，后台化（UI 线程只渲染约定）
                    let _ = std::thread::Builder::new()
                        .name("meeting-status".into())
                        .spawn(|| {
                            let reply = flow_meeting_status();
                            post_to_ui(reply);
                        });
                }
                bridge::HostAction::MeetingNotes { text } => {
                    let reply = flow_meeting_notes(&text);
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::MeetingRecordOn => {
                    let reply = flow_meeting_record_on();
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::MeetingRecordOff => {
                    let reply = flow_meeting_record_off();
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::MeetingUpdateTranscript { seq, speaker, text } => {
                    let reply = flow_meeting_update_transcript(seq, &speaker, &text);
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::MeetingSummarize {
                    text,
                    title,
                    participants,
                } => {
                    let reply = flow_meeting_summarize(&text, title, participants);
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::MeetingList => {
                    // 列表 = 多根文件扫描 + 索引增量对账（短写锁逐会话 upsert，不再
                    // DROP/重建虚表）：UI 线程只渲染，业务逻辑一律后台线程执行，回包
                    // 经 post_to_ui 队列回 UI（AppHang 回归：后台长持 DB 写锁 → UI 线程
                    // 建会同步等锁成环，拖死消息泵）
                    let _ = std::thread::Builder::new()
                        .name("meeting-list".into())
                        .spawn(|| {
                            let reply = flow_meeting_list();
                            post_to_ui(reply);
                        });
                }
                bridge::HostAction::MeetingOpen { id } => {
                    // 打开会话 = 定位目录 + 载入全量转写/纪要 + 可能重转入队，同上后台化
                    let _ = std::thread::Builder::new()
                        .name("meeting-open".into())
                        .spawn(move || {
                            let reply = flow_meeting_open(&id);
                            post_to_ui(reply);
                        });
                }
                bridge::HostAction::MeetingRename { title } => {
                    let reply = flow_meeting_rename(&title);
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::MeetingModeOn => {
                    let reply = flow_meeting_mode_on();
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::MeetingModeOff => {
                    let reply = flow_meeting_mode_off();
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::MeetingArchive { id } => {
                    // 归档 = 多根定位 + 落盘 + 索引同步，后台化（与 list/open 同约定）
                    let _ = std::thread::Builder::new()
                        .name("meeting-archive".into())
                        .spawn(move || {
                            let reply = flow_meeting_archive(&id);
                            post_to_ui(reply);
                        });
                }
                bridge::HostAction::MeetingStorageMigrate => {
                    // 存储迁移 = 跨根目录复制（潜在 GB 级），绝不可在 UI 线程同步跑
                    let _ = std::thread::Builder::new()
                        .name("meeting-migrate".into())
                        .spawn(|| {
                            let reply = flow_meeting_storage_migrate();
                            post_to_ui(reply);
                        });
                }
                bridge::HostAction::MeetingReveal { name } => {
                    let reply = flow_meeting_reveal(&name);
                    webhost::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::MeetingAudioMerge => {
                    // 完整录音合并 = 读全部切片 + 写盘（潜在百 MB 级 IO），后台化
                    let _ = std::thread::Builder::new()
                        .name("meeting-audio-merge".into())
                        .spawn(|| {
                            let reply = flow_meeting_audio_merge();
                            post_to_ui(reply);
                        });
                }
                bridge::HostAction::MeetingSearch {
                    query,
                    mode,
                    project,
                    limit,
                } => {
                    // FTS 查询 + 本地回退扫描：IO 型，后台化（UI 线程只渲染约定）
                    let _ = std::thread::Builder::new()
                        .name("meeting-search".into())
                        .spawn(move || {
                            let reply = flow_meeting_search(&query, mode, project, limit);
                            post_to_ui(reply);
                        });
                }
                bridge::HostAction::MeetingSettingsGet => {
                    // 配置库 IO：后台化（UI 线程只渲染约定）
                    let _ = std::thread::Builder::new()
                        .name("meeting-settings".into())
                        .spawn(|| {
                            post_to_ui(flow_meeting_settings_get());
                        });
                }
                bridge::HostAction::MeetingSettingsSet { patch } => {
                    let _ = std::thread::Builder::new()
                        .name("meeting-settings".into())
                        .spawn(move || {
                            post_to_ui(flow_meeting_settings_set(&patch));
                        });
                }
                bridge::HostAction::MeetingProfilesGet => {
                    let _ = std::thread::Builder::new()
                        .name("meeting-profiles".into())
                        .spawn(|| {
                            post_to_ui(flow_meeting_profiles_get());
                        });
                }
                bridge::HostAction::MeetingProfileSave {
                    name,
                    organization,
                    title,
                    contact,
                } => {
                    let _ = std::thread::Builder::new()
                        .name("meeting-profiles".into())
                        .spawn(move || {
                            post_to_ui(flow_meeting_profile_save(
                                &name, &organization, &title, &contact,
                            ));
                        });
                }
                bridge::HostAction::MeetingProfileDelete { name } => {
                    let _ = std::thread::Builder::new()
                        .name("meeting-profiles".into())
                        .spawn(move || {
                            post_to_ui(flow_meeting_profile_delete(&name));
                        });
                }
            }
        });

        // 内存守护线程（editor.jsHeapMB > 0 时启用）：60s 周期检查 webhost 子进程合计
        // 物理占用，超限即 EmptyWorkingSet 修剪（数据不丢，物理页换出、再次访问换回）
        // 并落 diag 留痕。低频轻量：Toolhelp 快照 + PSAPI 读数均为毫秒级。
        if js_heap_mb > 0 {
            let limit = js_heap_mb * 1024 * 1024;
            std::thread::spawn(move || {
                loop {
                    std::thread::sleep(std::time::Duration::from_secs(60));
                    let Some(s) = meminfo::collect() else {
                        continue;
                    };
                    if s.web.ws > limit {
                        let (ok, fail) = meminfo::release_working_sets();
                        webhost::diag(&format!(
                            "mem-guard: web ws={ws}B 超限({limit}B)，修剪 ok={ok} fail={fail}",
                            ws = s.web.ws
                        ));
                    }
                }
            });
        }

        let mut msg = MSG::default();
        if let Some(path) = shot_path {
            // 回归截图：等首帧（固定延迟）→ CapturePreview → 关窗退出
            webhost::diag(&format!("shot: waiting first render, target={path}"));
            webhost::pump_ms(3000);
            match webhost::capture_preview_png(&path) {
                Ok(()) => webhost::diag(&format!("shot: captured -> {path}")),
                Err(e) => webhost::diag(&format!("shot: FAILED: {e}")),
            }
            SendMessageW(hwnd, WM_CLOSE, 0, 0);
        }
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// 解析 --shot 参数：`--shot <path>` 或 `--shot`（缺省 %TEMP%\crabpad-shot.png）；无则 None
fn shot_target() -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    let i = args.iter().position(|a| a == "--shot")?;
    Some(
        args.get(i + 1)
            .filter(|s| !s.starts_with("--"))
            .cloned()
            .unwrap_or_else(|| {
                std::env::temp_dir()
                    .join("crabpad-shot.png")
                    .to_string_lossy()
                    .into_owned()
            }),
    )
}

/// 解析启动待打开文件：首个非 flag 参数（shell 关联双击 "%1" 传绝对路径）。
/// `--shot <path>` 的路径值、其余 `--` 开头 flag 均跳过；无则 None
fn startup_open(args: &[String]) -> Option<String> {
    let mut it = args.iter().skip(1).peekable();
    while let Some(a) = it.next() {
        if a == "--shot" {
            // --shot 后随非 flag 参数 = 截图目标路径（见 shot_target），不作为打开文件
            if it.peek().is_some_and(|s| !s.starts_with("--")) {
                it.next();
            }
        } else if !a.starts_with("--") {
            return Some(a.clone());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{
        apply_editor_settings, flow_save, resolve_local_asr, sanitize_window_geom, startup_open,
    };
    use crate::settings::{Settings, WindowGeom};
    use windows_sys::Win32::Foundation::RECT;

    /// 搭一个临时内置引擎目录：asr\whisper\{whisper-server.exe, 可选模型}
    fn bundled_dir(dir: &std::path::Path, model: Option<&str>) -> std::path::PathBuf {
        let whisper = dir.join("asr").join("whisper");
        std::fs::create_dir_all(&whisper).unwrap();
        std::fs::write(whisper.join("whisper-server.exe"), b"exe").unwrap();
        if let Some(m) = model {
            std::fs::write(whisper.join(m), b"model").unwrap();
        }
        whisper
    }

    /// whisper 引擎解析包装（既有用例断言元组形状，降低本轮签名迁移噪音）
    fn resolve_whisper(
        enabled: bool,
        exe: &str,
        model: &str,
        dirs: &[std::path::PathBuf],
        port: u16,
    ) -> Option<(std::path::PathBuf, std::path::PathBuf, u16)> {
        resolve_local_asr(
            enabled,
            super::LocalAsrKind::Whisper,
            crate::meeting_asr_local::SherpaModelKind::SenseVoice,
            exe,
            model,
            dirs,
            port,
        )
            .map(|e| (e.exe, e.model, e.port))
    }

    #[test]
    fn resolve_local_asr_disabled_returns_none() {
        let base = std::env::temp_dir().join("crabpad-resolve-disabled");
        let _ = std::fs::remove_dir_all(&base);
        bundled_dir(&base, Some("ggml-base-q5_1.bin"));
        assert!(resolve_whisper(false, "", "", &[base.clone()], 18930).is_none());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_local_asr_bundled_preferred_model() {
        let base = std::env::temp_dir().join("crabpad-resolve-bundled");
        let _ = std::fs::remove_dir_all(&base);
        let whisper = bundled_dir(&base, Some("ggml-base-q5_1.bin"));
        let (exe, model, port) = resolve_whisper(true, "", "", &[base.clone()], 18930).unwrap();
        assert_eq!(exe, whisper.join("whisper-server.exe"));
        assert_eq!(model, whisper.join("ggml-base-q5_1.bin"));
        assert_eq!(port, 18930);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_local_asr_bundled_falls_back_to_first_ggml_bin() {
        let base = std::env::temp_dir().join("crabpad-resolve-fallback");
        let _ = std::fs::remove_dir_all(&base);
        let whisper = bundled_dir(&base, None);
        std::fs::write(whisper.join("ggml-small-q5_1.bin"), b"m").unwrap();
        let (_, model, _) = resolve_whisper(true, "", "", &[base.clone()], 18930).unwrap();
        assert_eq!(model, whisper.join("ggml-small-q5_1.bin"));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_local_asr_no_bundled_and_no_manual_is_none() {
        let base = std::env::temp_dir().join("crabpad-resolve-empty");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        assert!(resolve_whisper(true, "", "", &[base.clone()], 18930).is_none());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_local_asr_manual_paths_win_when_valid() {
        let base = std::env::temp_dir().join("crabpad-resolve-manual");
        let _ = std::fs::remove_dir_all(&base);
        bundled_dir(&base, Some("ggml-base-q5_1.bin"));
        let manual_exe = base.join("custom.exe");
        let manual_model = base.join("custom.bin");
        std::fs::write(&manual_exe, b"e").unwrap();
        std::fs::write(&manual_model, b"m").unwrap();
        let (exe, model, _) = resolve_whisper(
            true,
            manual_exe.to_str().unwrap(),
            manual_model.to_str().unwrap(),
            &[base.clone()],
            18930,
        )
        .unwrap();
        assert_eq!(exe, manual_exe);
        assert_eq!(model, manual_model);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_local_asr_stale_manual_paths_fall_back_to_bundled() {
        let base = std::env::temp_dir().join("crabpad-resolve-stale");
        let _ = std::fs::remove_dir_all(&base);
        let whisper = bundled_dir(&base, Some("ggml-base-q5_1.bin"));
        // 手填路径指向不存在的文件（升级安装后旧绝对路径失效）→ 回退内置引擎
        let (exe, model, _) = resolve_whisper(
            true,
            "D:/gone/whisper.exe",
            "D:/gone/model.bin",
            &[base.clone()],
            18930,
        )
        .unwrap();
        assert_eq!(exe, whisper.join("whisper-server.exe"));
        assert_eq!(model, whisper.join("ggml-base-q5_1.bin"));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_local_asr_none_base_dir_without_manual_is_none() {
        assert!(resolve_whisper(true, "", "", &[], 18930).is_none());
    }

    #[test]
    fn resolve_local_asr_falls_back_to_second_candidate_dir() {
        // 回归（真机暴露）：开发构建 exe 在 target\release，同目录无引擎；
        // 候选列表第二项 = 仓库 assets\asr\whisper——首候选落空必须继续查下一项，
        // 否则未配云端时本地转写永不启动（报「ASR 未配置」）
        let empty = std::env::temp_dir().join("crabpad-resolve-cand-empty");
        let repo = std::env::temp_dir().join("crabpad-resolve-cand-repo");
        let _ = (std::fs::remove_dir_all(&empty), std::fs::remove_dir_all(&repo));
        std::fs::create_dir_all(&empty).unwrap();
        let whisper = bundled_dir(&repo, Some("ggml-base-q5_1.bin"));
        let found = resolve_whisper(true, "", "", &[empty.clone(), repo.clone()], 18930).unwrap();
        assert_eq!(found.0, whisper.join("whisper-server.exe"));
        assert_eq!(found.1, whisper.join("ggml-base-q5_1.bin"));
        // 首候选命中时不再看后续
        let from_first = resolve_whisper(true, "", "", &[repo.clone(), empty.clone()], 18930).unwrap();
        assert_eq!(from_first.0, whisper.join("whisper-server.exe"));
        let _ = (std::fs::remove_dir_all(&empty), std::fs::remove_dir_all(&repo));
    }

    /// 搭一个临时 sherpa 引擎目录：asr\sherpa\{sherpa-onnx-offline.exe, 模型, 词表}
    fn bundled_sherpa_dir(dir: &std::path::Path, layout: SherpaLayout) -> std::path::PathBuf {
        let sherpa = dir.join("asr").join("sherpa");
        std::fs::create_dir_all(&sherpa).unwrap();
        std::fs::write(sherpa.join("sherpa-onnx-offline.exe"), b"exe").unwrap();
        match layout {
            SherpaLayout::Flat => {
                std::fs::write(sherpa.join("model.int8.onnx"), b"m").unwrap();
                std::fs::write(sherpa.join("tokens.txt"), b"t").unwrap();
            }
            SherpaLayout::Nested => {
                // 用户自行解压出发行包子目录的布局（一层内 *.int8.onnx 命中）
                let sub = sherpa.join("sherpa-onnx-sense-voice-2024-07-17");
                std::fs::create_dir_all(&sub).unwrap();
                std::fs::write(sub.join("model.int8.onnx"), b"m").unwrap();
                std::fs::write(sub.join("tokens.txt"), b"t").unwrap();
            }
            SherpaLayout::NoModel => {}
            SherpaLayout::NoTokens => {
                std::fs::write(sherpa.join("model.int8.onnx"), b"m").unwrap();
            }
        }
        sherpa
    }
    enum SherpaLayout {
        Flat,
        Nested,
        NoModel,
        NoTokens,
    }

    fn resolve_sherpa(
        exe: &str,
        model: &str,
        dirs: &[std::path::PathBuf],
    ) -> Option<super::LocalAsrEngine> {
        resolve_local_asr(
            true,
            super::LocalAsrKind::Sherpa,
            super::meeting_asr_local::SherpaModelKind::SenseVoice,
            exe,
            model,
            dirs,
            18930,
        )
    }

    #[test]
    fn resolve_local_asr_sherpa_flat_layout() {
        let base = std::env::temp_dir().join("crabpad-resolve-sherpa-flat");
        let _ = std::fs::remove_dir_all(&base);
        let sherpa = bundled_sherpa_dir(&base, SherpaLayout::Flat);
        let e = resolve_sherpa("", "", &[base.clone()]).unwrap();
        assert_eq!(e.kind, super::LocalAsrKind::Sherpa);
        assert_eq!(e.exe, sherpa.join("sherpa-onnx-offline.exe"));
        assert_eq!(e.model, sherpa.join("model.int8.onnx"));
        assert_eq!(e.tokens, Some(sherpa.join("tokens.txt")));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_local_asr_sherpa_nested_layout_and_tokens_next_to_model() {
        let base = std::env::temp_dir().join("crabpad-resolve-sherpa-nested");
        let _ = std::fs::remove_dir_all(&base);
        let sherpa = bundled_sherpa_dir(&base, SherpaLayout::Nested);
        let e = resolve_sherpa("", "", &[base.clone()]).unwrap();
        let sub = sherpa.join("sherpa-onnx-sense-voice-2024-07-17");
        assert_eq!(e.model, sub.join("model.int8.onnx"));
        assert_eq!(e.tokens, Some(sub.join("tokens.txt")), "词表跟模型同目录");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_local_asr_sherpa_missing_model_or_tokens_is_none() {
        // 引擎在但无模型 / 有模型无词表 → 均不可用（查下一候选直至 None）
        let base = std::env::temp_dir().join("crabpad-resolve-sherpa-nomodel");
        let _ = std::fs::remove_dir_all(&base);
        bundled_sherpa_dir(&base, SherpaLayout::NoModel);
        assert!(resolve_sherpa("", "", &[base.clone()]).is_none());
        let _ = std::fs::remove_dir_all(&base);
        let base = std::env::temp_dir().join("crabpad-resolve-sherpa-notokens");
        let _ = std::fs::remove_dir_all(&base);
        bundled_sherpa_dir(&base, SherpaLayout::NoTokens);
        assert!(resolve_sherpa("", "", &[base.clone()]).is_none());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_local_asr_sherpa_fire_red_subdir() {
        let base = std::env::temp_dir().join("crabpad-resolve-firered");
        let _ = std::fs::remove_dir_all(&base);
        let sherpa = bundled_sherpa_dir(&base, SherpaLayout::Flat);
        // fire-red 档位只认 asr\sherpaire-red\ 子目录（与 sense-voice 同名防混）
        let fire = sherpa.join("fire-red");
        std::fs::create_dir_all(&fire).unwrap();
        std::fs::write(fire.join("model.int8.onnx"), b"m").unwrap();
        std::fs::write(fire.join("tokens.txt"), b"t").unwrap();
        let e = resolve_local_asr(
            true,
            super::LocalAsrKind::Sherpa,
            super::meeting_asr_local::SherpaModelKind::FireRedCtc,
            "",
            "",
            &[base.clone()],
            18930,
        )
        .unwrap();
        assert_eq!(e.model, fire.join("model.int8.onnx"));
        assert_eq!(e.tokens, Some(fire.join("tokens.txt")));
        assert_eq!(e.decoder, None);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_local_asr_sherpa_qwen3_requires_full_components() {
        let base = std::env::temp_dir().join("crabpad-resolve-qwen3");
        let _ = std::fs::remove_dir_all(&base);
        let sherpa = bundled_sherpa_dir(&base, SherpaLayout::Flat);
        let q = sherpa.join("qwen3-asr");
        std::fs::create_dir_all(&q).unwrap();
        // 组件不全（缺 tokenizer 目录）→ 不可用
        std::fs::write(q.join("encoder.int8.onnx"), b"e").unwrap();
        std::fs::write(q.join("decoder.int8.onnx"), b"d").unwrap();
        std::fs::write(q.join("conv_frontend.onnx"), b"c").unwrap();
        assert!(resolve_local_asr(
            true,
            super::LocalAsrKind::Sherpa,
            super::meeting_asr_local::SherpaModelKind::Qwen3Asr,
            "",
            "",
            &[base.clone()],
            18930,
        )
        .is_none());
        // 补齐 tokenizer 目录 → 全组件解析
        let tok = q.join("tokenizer");
        std::fs::create_dir_all(&tok).unwrap();
        std::fs::write(tok.join("vocab.json"), b"v").unwrap();
        let e = resolve_local_asr(
            true,
            super::LocalAsrKind::Sherpa,
            super::meeting_asr_local::SherpaModelKind::Qwen3Asr,
            "",
            "",
            &[base.clone()],
            18930,
        )
        .unwrap();
        assert_eq!(e.model, q.join("encoder.int8.onnx"));
        assert_eq!(e.tokens, Some(tok.clone()));
        assert_eq!(e.decoder, Some(q.join("decoder.int8.onnx")));
        assert_eq!(e.conv_frontend, Some(q.join("conv_frontend.onnx")));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_local_asr_kind_default_is_whisper() {
        assert_eq!(super::LocalAsrKind::from_setting(""), super::LocalAsrKind::Whisper);
        assert_eq!(super::LocalAsrKind::from_setting("bogus"), super::LocalAsrKind::Whisper);
        assert_eq!(super::LocalAsrKind::from_setting("sherpa"), super::LocalAsrKind::Sherpa);
        assert_eq!(super::LocalAsrKind::Whisper.as_str(), "whisper");
        assert_eq!(super::LocalAsrKind::Sherpa.as_str(), "sherpa");
    }

    #[test]
    fn merge_meeting_settings_whitelist_caps_and_format_guard() {
        let current = super::legacy_meeting_settings_doc();
        let patch = serde_json::json!({
            "asrUrl": "  https://api.example.com/v1  ",
            "asrKey": "sk-123",
            "asrFormat": "bogus",
            "speaker": true,
            "storageDir": "D:/meeting-records",
            "unknownKey": "dropped",
            "local": { "enabled": false, "port": 20000, "exe": "D:/x/whisper-server.exe", "model": "ggml-x.bin", "engine": "sherpa" }
        });
        let next = super::merge_meeting_settings(&current, &patch);
        assert_eq!(next["asrUrl"], "https://api.example.com/v1", "字符串字段须去首尾空白");
        assert_eq!(next["asrKey"], "sk-123");
        assert_eq!(next["asrFormat"], "openai-audio", "非法 asrFormat 保持现值");
        assert_eq!(next["speaker"], true);
        assert_eq!(next["storageDir"], "D:/meeting-records");
        assert!(next.get("unknownKey").is_none());
        assert_eq!(next["local"]["enabled"], false);
        assert_eq!(next["local"]["port"], 20000);
        assert_eq!(next["local"]["engine"], "sherpa");
        // 引擎白名单：非法值保持现值（缺省无键 = whisper）
        let next = super::merge_meeting_settings(
            &super::meeting_settings_doc(),
            &serde_json::json!({ "local": { "engine": "bogus" } }),
        );
        assert!(
            next["local"].get("engine").is_none() || next["local"]["engine"] != "bogus",
            "非法 engine 不得写入"
        );
        // 端口越界拒绝；长度上限截断
        let next = super::merge_meeting_settings(
            &current,
            &serde_json::json!({ "local": { "port": 99999 }, "asrUrl": "x".repeat(3000) }),
        );
        assert_ne!(next["local"]["port"], 99999);
        assert_eq!(next["asrUrl"].as_str().unwrap().chars().count(), 2048);
    }

    #[test]
    fn sanitize_profile_fields_rejects_blank_name_and_caps_length() {
        assert!(super::sanitize_profile_fields("  ", "", "", "").is_none());
        let (name, org, title, contact) =
            super::sanitize_profile_fields(" 张三 ", " A局 ", " 科长 ", " 138 ").unwrap();
        assert_eq!((name.as_str(), org.as_str(), title.as_str(), contact.as_str()),
            ("张三", "A局", "科长", "138"));
        let long = "长".repeat(200);
        let (name, ..) = super::sanitize_profile_fields(&long, &long, &long, &long).unwrap();
        assert_eq!(name.chars().count(), 64);
    }

    #[test]
    fn meeting_config_db_seed_is_idempotent_and_storage_root_prefers_db_doc() {
        let _guard = super::MEETING_CONFIG_TEST_LOCK.lock().unwrap();
        let base = std::env::temp_dir().join(format!(
            "crabpad-cfg-seed-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&base);
        *super::MEETING_CONFIG_ROOT_OVERRIDE.lock().unwrap() = Some(base.clone());
        // 预置「老库已播种」场景：DB 已有权威值（asrUrl 不同于 settings.json 假设值）
        let store = crate::db::DbStore::open(&base.join("meeting.sqlite3")).unwrap();
        let doc = super::legacy_meeting_settings_doc();
        let doc = super::merge_meeting_settings(
            &doc,
            &serde_json::json!({ "asrUrl": "https://db/v1", "storageDir": "D:/db-meetings" }),
        );
        store
            .settings_put("meeting", &serde_json::to_string(&doc).unwrap())
            .unwrap();
        drop(store);
        // 装载：读取 DB 权威值，而非重新播种
        assert!(super::ensure_meeting_config_db());
        let loaded = super::meeting_settings_doc();
        assert_eq!(loaded["asrUrl"], "https://db/v1");
        assert_eq!(loaded["storageDir"], "D:/db-meetings");
        assert_eq!(
            super::meeting_storage_root().unwrap(),
            std::path::PathBuf::from("D:/db-meetings"),
            "存储根权威序：配置库 storageDir > settings.json"
        );
        // DB doc storageDir 清空 → settings.json 旧路径回退（缺省 = 数据根\meetings 或 None）
        super::persist_meeting_settings(super::merge_meeting_settings(
            &super::meeting_settings_doc(),
            &serde_json::json!({ "storageDir": "" }),
        ));
        let root = super::meeting_storage_root();
        assert_ne!(root, Some(std::path::PathBuf::from("D:/db-meetings")));
        *super::MEETING_SETTINGS.lock().unwrap() = None;
        *super::MEETING_CONFIG_DB.lock().unwrap() = None;
        *super::MEETING_CONFIG_ROOT_OVERRIDE.lock().unwrap() = None;
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn local_asr_base_dirs_orders_and_dedupes() {
        let repo = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets");
        // 无 exe 目录：仅仓库 assets 一项（开发构建兜底不缺席）
        assert_eq!(super::local_asr_base_dirs(None), vec![repo.clone()]);
        // 常规 exe 目录：exe 同目录优先，仓库 assets 垫底
        let exe = std::env::temp_dir().join("crabpad-base-dirs-exe");
        let dirs = super::local_asr_base_dirs(Some(&exe));
        assert_eq!(dirs, vec![exe.clone(), repo.clone()]);
        // exe_dir 恰为仓库 assets 目录（理论边界）：去重不重入列
        assert_eq!(super::local_asr_base_dirs(Some(&repo)), vec![repo]);
    }

    fn rect(l: i32, t: i32, r: i32, b: i32) -> RECT {
        RECT {
            left: l,
            top: t,
            right: r,
            bottom: b,
        }
    }
    fn geom(x: i32, y: i32, w: i32, h: i32) -> WindowGeom {
        WindowGeom {
            x,
            y,
            w,
            h,
            maximized: false,
        }
    }

    fn args(v: &[&str]) -> Vec<String> {
        std::iter::once("crabpad.exe")
            .chain(v.iter().copied())
            .map(String::from)
            .collect()
    }

    #[test]
    fn settings_put_records_old_root_and_requests_migration_only_on_change() {
        let data = std::path::Path::new("D:/data");
        let mut settings = Settings::default();
        settings.editor = serde_json::json!({"meetingStorageDir":"D:/old"});
        assert!(apply_editor_settings(
            &mut settings,
            serde_json::json!({"meetingStorageDir":"D:/new"}),
            Some(data),
        ));
        assert_eq!(settings.meeting_storage_history, vec![r"D:\old"]);
        assert_eq!(settings.editor["meetingStorageDir"], "D:/new");
        assert!(!apply_editor_settings(
            &mut settings,
            serde_json::json!({"meetingStorageDir":"d:\\NEW\\."}),
            Some(data),
        ));
        assert_eq!(settings.meeting_storage_history, vec![r"D:\old"]);
    }

    #[test]
    fn settings_put_default_root_change_remains_retryable_from_history() {
        let data = std::path::Path::new("D:/data");
        let mut settings = Settings::default();
        assert!(apply_editor_settings(
            &mut settings,
            serde_json::json!({"meetingStorageDir":"D:/custom"}),
            Some(data),
        ));
        assert_eq!(settings.meeting_storage_history, vec![r"D:\data\meetings"]);
    }

    #[test]
    fn portable_switch_preserves_old_roots_until_meeting_migration_succeeds() {
        let mut settings = Settings::default();
        settings.editor = serde_json::json!({"meetingStorageDir":"D:/old-custom"});
        let old_roots = vec![
            std::path::PathBuf::from("D:/old-custom"),
            std::path::PathBuf::from("D:/old-default/meetings"),
        ];
        let target = std::path::Path::new("E:/CrabPad/Data/meetings");
        super::prepare_portable_meeting_settings(&mut settings, true, target, &old_roots);
        assert_eq!(settings.editor["meetingStorageDir"], target.to_string_lossy().as_ref());
        assert_eq!(settings.meeting_storage_history.len(), 2);
        super::finish_portable_meeting_settings(&mut settings, &[]);
        assert!(settings.meeting_storage_history.is_empty());
        super::prepare_portable_meeting_settings(&mut settings, true, target, &old_roots);
        assert_eq!(settings.meeting_storage_history.len(), 2, "same-value retry is idempotent");
    }

    #[test]
    fn meeting_open_replies_without_self_deadlock() {
        // 回归（P0）：flow_meeting_open 成功路径曾在同一实参列表中多次 MEETING.lock()。
        // std Mutex 不可重入，首个 guard 存活到整条语句结束 → 第二次 lock 自锁死：
        // meeting-open 线程永久挂起、工作台打不开，且 MEETING 被长期占用拖垮后续会议操作。
        // 本测试在独立线程跑成功路径并限时收包——加回重复取锁即超时失败。
        let base = std::env::temp_dir().join(format!(
            "crabpad-open-deadlock-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("meetings");
        let dir = crate::meeting::session_dir(&root, "P", "20260911", "20260911-101000");
        let mut session = crate::meeting::MeetingSession::new(
            "20260911-101000".into(),
            "P".into(),
            "周会".into(),
            vec!["张三".into()],
            1,
        );
        session.chunks_total = 1;
        session.chunks_done = 1;
        crate::meeting::save_session_atomic(&dir, &session).unwrap();

        let previous = {
            let mut guard = super::SETTINGS.lock().unwrap();
            let previous = guard.clone();
            let mut cfg = guard.take().unwrap_or_default();
            cfg.editor = serde_json::json!({ "meetingStorageDir": root.to_string_lossy() });
            *guard = Some(cfg);
            previous
        };
        let _cfg_guard = super::MEETING_CONFIG_TEST_LOCK.lock().unwrap();
        let previous_session = super::MEETING.lock().unwrap().take();
        let previous_dir = super::MEETING_DIR.lock().unwrap().take();
        // 会议配置库测试隔离：存储根读取优先走配置库 doc——不隔离会用其他并行
        // 测试留下的缓存/真实临时目录 doc，本测试对 SETTINGS 的编辑将被无视
        let cfg_base = base.join("cfg");
        *super::MEETING_CONFIG_ROOT_OVERRIDE.lock().unwrap() = Some(cfg_base.clone());
        *super::MEETING_SETTINGS.lock().unwrap() = None;
        *super::MEETING_CONFIG_DB.lock().unwrap() = None;

        let reply = std::sync::Arc::new(std::sync::Mutex::new(None::<String>));
        let slot = reply.clone();
        let join = std::thread::spawn(move || {
            let value = super::flow_meeting_open("20260911-101000");
            *slot.lock().unwrap() = Some(value);
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while reply.lock().unwrap().is_none() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let finished = reply.lock().unwrap().is_some();
        if !finished {
            // 自锁死：worker 永久持有 MEETING——detach（绝不 join），且**不得**再碰
            // MEETING（否则测试收尾自身也阻塞）；SETTINGS/MEETING_DIR 与死锁无关，
            // 但为保持测试内不悬挂，直接以断言失败收场（进程退出即回收 detach 线程）。
            std::mem::forget(join);
            *super::SETTINGS.lock().unwrap() = previous;
            panic!("flow_meeting_open 未在限时内回包：疑再次自锁死（重复 MEETING.lock）");
        }
        join.join().unwrap();
        *super::MEETING.lock().unwrap() = previous_session;
        *super::MEETING_DIR.lock().unwrap() = previous_dir;
        *super::SETTINGS.lock().unwrap() = previous;
        *super::MEETING_CONFIG_ROOT_OVERRIDE.lock().unwrap() = None;
        *super::MEETING_SETTINGS.lock().unwrap() = None;
        *super::MEETING_CONFIG_DB.lock().unwrap() = None;
        let _ = std::fs::remove_dir_all(&base);

        let reply = reply.lock().unwrap().clone().unwrap();
        assert!(reply.contains("\"ok\":true"), "open 回包应为成功: {reply}");
        assert!(reply.contains("20260911-101000"), "open 回包应携带会话元数据: {reply}");
    }

    #[test]
    fn meeting_migration_deletes_source_root_despite_globally_open_db_connection() {
        let base = std::env::temp_dir().join(format!(
            "crabpad-migrate-db-release-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let source = base.join("source");
        let target = base.join("target");
        let dir = source.join("P/20260911/20260911-101000");
        let session = crate::meeting::MeetingSession::new(
            "20260911-101000".into(),
            "P".into(),
            "周会".into(),
            vec!["张三".into()],
            1,
        );
        crate::meeting::save_session_atomic(&dir, &session).unwrap();
        std::fs::write(dir.join("notes.md"), "要点").unwrap();

        // 模拟启动期：全局 MEETING_DB 持有指向源根内 history.sqlite3 的打开连接。
        // 回归点：迁移入口必须先置空 MEETING_DB 释放连接——Windows 下未关闭句柄
        // 会阻止源目录重命名/删除，漏释放则源根残留、迁移报错。
        let store = crate::db::DbStore::open(&source.join("history.sqlite3")).unwrap();
        *super::MEETING_DB.lock().unwrap() = Some(store);
        let report = super::migrate_meeting_roots_releasing_db(&[source.clone()], &target);
        assert_eq!(report.sources.len(), 1);
        assert_eq!(report.sources[0].error, None, "迁移不应因打开连接失败");
        assert!(report.sources[0].copied);
        assert!(report.sources[0].deleted);
        assert!(!source.exists(), "持打开连接时源根仍必须被删除");
        assert!(super::MEETING_DB.lock().unwrap().is_none(), "迁移后连接保持释放");
        *super::MEETING_DB.lock().unwrap() = None;
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn archive_boundary_blocks_waiting_chunk_and_finalize_commits() {
        #[derive(Default)]
        struct State {
            file_phase: &'static str,
            db_phase: &'static str,
            memory_phase: &'static str,
            events: Vec<&'static str>,
        }

        let persist = std::sync::Arc::new(std::sync::Mutex::new(()));
        let token = super::MeetingPipelineToken::new(7);
        let state = std::sync::Arc::new(std::sync::Mutex::new(State::default()));
        let boundary = persist.lock().unwrap();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let mut workers = Vec::new();
        for event in ["chunkDone", "transcript", "done", "error"] {
            let persist = persist.clone();
            let token = token.clone();
            let state = state.clone();
            let ready_tx = ready_tx.clone();
            workers.push(std::thread::spawn(move || {
                ready_tx.send(()).unwrap();
                super::pipeline_commit(&persist, &token, || {
                    let mut state = state.lock().unwrap();
                    state.file_phase = "recording";
                    state.db_phase = "recording";
                    state.memory_phase = "recording";
                    state.events.push(event);
                });
            }));
        }
        for _ in 0..4 {
            ready_rx.recv().unwrap();
        }

        let archive = {
            let persist = persist.clone();
            let token = token.clone();
            let state = state.clone();
            std::thread::spawn(move || {
                super::archive_commit(&persist, &[token], || {
                    let mut state = state.lock().unwrap();
                    state.file_phase = "cancelled";
                    state.db_phase = "cancelled";
                    state.memory_phase = "cancelled";
                    state.events.push("cancelled");
                });
            })
        };
        while token.allows(token.generation) {
            std::thread::yield_now();
        }
        drop(boundary);
        archive.join().unwrap();
        for worker in workers {
            worker.join().unwrap();
        }

        let state = state.lock().unwrap();
        assert_eq!(state.file_phase, "cancelled");
        assert_eq!(state.db_phase, "cancelled");
        assert_eq!(state.memory_phase, "cancelled");
        assert_eq!(state.events, vec!["cancelled"]);
    }

    #[test]
    fn pipeline_sender_closes_for_capture_end_device_lost_and_asr_only() {
        for exit in [
            super::CapturePipelineExit::Ended,
            super::CapturePipelineExit::DeviceLost,
            super::CapturePipelineExit::CaptureDisconnected,
        ] {
            let (tx, rx) = std::sync::mpsc::channel::<u8>();
            let sender = super::PipelineSender::new(tx);
            super::close_sender_for_capture_exit(exit, &sender);
            assert!(
                rx.recv().is_err(),
                "capture exit {exit:?} must close ASR input"
            );
        }

        let (tx, rx) = std::sync::mpsc::channel::<u8>();
        let sender = super::PipelineSender::new(tx);
        sender.send(1).unwrap();
        super::close_sender_for_asr_only(&sender);
        assert_eq!(rx.recv().unwrap(), 1);
        assert!(
            rx.recv().is_err(),
            "ASR-only recovery must close after enqueue"
        );
    }

    #[test]
    fn pipeline_cancellation_token_invalidates_only_its_generation() {
        let first = super::MeetingPipelineToken::new(41);
        let second = super::MeetingPipelineToken::new(42);
        assert!(first.allows(41));
        assert!(second.allows(42));
        first.cancel();
        assert!(!first.allows(41));
        assert!(
            second.allows(42),
            "cancelling residue must not stop current pipeline"
        );
        assert!(
            !second.allows(41),
            "a generation cannot write another meeting"
        );
    }

    #[test]
    fn record_on_failure_is_reported_on_reply_and_event_channels() {
        let (reply_error, event_error) = super::record_start_failure("麦克风不可用");
        assert_eq!(reply_error, "麦克风不可用");
        assert_eq!(event_error, serde_json::json!({ "error": "麦克风不可用" }));
    }

    #[test]
    fn draft_only_does_not_allow_recording_pipeline() {
        assert!(!crate::meeting::can_start_recording_pipeline(
            crate::meeting::Phase::Draft
        ));
        assert!(crate::meeting::can_start_recording_pipeline(
            crate::meeting::Phase::Recording
        ));
    }

    #[test]
    fn meeting_recordings_are_sorted_and_ignore_unrelated_files() {
        let dir = std::env::temp_dir().join(format!("crabpad_recordings_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("chunk-010.wav"), b"x").unwrap();
        std::fs::write(dir.join("chunk-002.wav"), b"x").unwrap();
        std::fs::write(dir.join("notes.md"), b"x").unwrap();
        // 合并产物不是切片： recordings 枚举/切片账目不受「总录音回放」影响
        std::fs::write(dir.join(crate::meeting::FULL_RECORDING_NAME), b"x").unwrap();
        assert_eq!(
            super::meeting_recordings(&dir),
            vec!["chunk-002.wav", "chunk-010.wav"]
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn startup_open_first_plain_arg_wins() {
        assert_eq!(
            startup_open(&args(&[r"D:\doc\a.txt"])),
            Some(r"D:\doc\a.txt".to_string())
        );
    }

    /// 真机环境校验：EnumDisplayMonitors 至少枚举到一块显示器（sanitize 前提）
    #[test]
    fn collect_screens_enumerates_real_displays() {
        let s = unsafe { super::collect_screens() };
        assert!(!s.is_empty(), "EnumDisplayMonitors 应枚举到至少一块显示器");
        for (mon, work) in &s {
            assert!(work.right >= work.left && work.bottom >= work.top);
            assert!(mon.right >= work.left && mon.bottom >= work.top);
        }
    }

    /// 窗口几何校验：完全在所有屏外（拔外接屏残留）→ 弃用回默认
    #[test]
    fn sanitize_geom_offscreen_dropped() {
        let screens = [(rect(0, 0, 1440, 960), rect(0, 0, 1440, 928))];
        // 2400×1600 @ (200,200)：右下均超屏，但与主屏有交集 → clamp 而非丢弃
        let g = sanitize_window_geom(&geom(200, 200, 2400, 1600), &screens).unwrap();
        assert_eq!((g.x, g.y, g.w, g.h), (0, 0, 1440, 928));
        // 整体在屏外（原屏已拔）→ None 回默认
        assert_eq!(
            sanitize_window_geom(&geom(3000, 2000, 800, 600), &screens),
            None
        );
        assert_eq!(
            sanitize_window_geom(&geom(-3000, -2000, 800, 600), &screens),
            None
        );
    }

    /// 窗口几何校验：合法几何原样放行（含跨屏、maximized 标志保留）
    #[test]
    fn sanitize_geom_valid_passthrough() {
        let screens = [(rect(0, 0, 1440, 960), rect(0, 0, 1440, 928))];
        assert_eq!(
            sanitize_window_geom(&geom(100, 100, 1100, 640), &screens),
            Some(geom(100, 100, 1100, 640))
        );
        let mut g = geom(100, 100, 1100, 640);
        g.maximized = true;
        assert_eq!(
            sanitize_window_geom(&g, &screens).map(|r| r.maximized),
            Some(true)
        );
        // screens 空（枚举失败）→ 保守放行任意几何
        assert_eq!(
            sanitize_window_geom(&geom(5000, 5000, 800, 600), &[]),
            Some(geom(5000, 5000, 800, 600))
        );
    }

    /// 窗口几何校验：多屏时取交集面积最大的屏 clamp
    #[test]
    fn sanitize_geom_multimon_picks_overlapping_screen() {
        let screens = [
            (rect(0, 0, 1440, 960), rect(0, 0, 1440, 928)),
            (rect(1440, 0, 3840, 2160), rect(1440, 0, 3840, 2100)),
        ];
        // 主要落在副屏（2400×1600 大窗口，与主屏无交集、副屏全覆盖）→ clamp 到副屏工作区；
        // 左边界被拉回工作区左缘（w=工作区宽 → x 活动区间收缩为单点）
        let g = sanitize_window_geom(&geom(1600, 100, 2400, 1600), &screens).unwrap();
        assert_eq!((g.x, g.y, g.w, g.h), (1440, 100, 2400, 1600));
        // 平移：左上角越界拉回工作区
        let g2 = sanitize_window_geom(&geom(3000, -500, 800, 600), &screens).unwrap();
        assert_eq!((g2.x, g2.y), (3000, 0));
    }

    #[test]
    fn startup_open_skips_flags_and_shot_value() {
        // --shot 带路径值：值被消费，不误认为待打开文件
        assert_eq!(
            startup_open(&args(&["--shot", r"C:\t\s.png", r"D:\b.sql"])),
            Some(r"D:\b.sql".to_string())
        );
        // --shot 缺省路径：紧随的非 flag 参数是截图目标（与 shot_target 同语义被消费），非待打开文件
        assert_eq!(
            startup_open(&args(&["--dev-ui", "--shot", r"D:\c.md"])),
            None
        );
        // 纯 flag / 空：无待打开文件
        assert_eq!(startup_open(&args(&["--dev-ui"])), None);
        assert_eq!(startup_open(&args(&[])), None);
    }

    /// flow_save 存在性守卫：文件丢失未 force → fileSaveMissing 且不写盘；
    /// force → 重建；文件存在 → 直接写回无需 force
    #[test]
    fn flow_save_missing_guard() {
        let dir = std::env::temp_dir().join(format!("crabpad_flow_save_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("g.txt");
        let ps = p.to_string_lossy().into_owned();

        // 文件不存在且未 force：不写盘，回 fileSaveMissing（前端确认场景）
        let reply = flow_save(&ps, "a", None, false);
        assert!(reply.contains(r#""t":"fileSaveMissing""#));
        assert!(!p.exists());

        // force：确认后在原路径重建，回 fileSaved
        let reply = flow_save(&ps, "a", None, true);
        assert!(reply.contains(r#""t":"fileSaved""#));
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "a");

        // 文件存在：正常写回，不需要 force
        let reply = flow_save(&ps, "b", None, false);
        assert!(reply.contains(r#""t":"fileSaved""#));
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "b");

        std::fs::remove_dir_all(&dir).ok();
    }
}

// ---------- 文件 IO 编排（host 纯文件层 + settings 状态 + 桥回发构造） ----------

/// 大文件阈值（settings.editor.largeFileMB，MB）：低于阈值常规整体读入，超过走只读窗口模式。
/// 缺省 32（host::MAX_FILE_BYTES_DEFAULT 同源）；同时作为常规读入的体积上限
fn large_file_threshold_mb() -> u64 {
    let default_mb = host::MAX_FILE_BYTES_DEFAULT / 1024 / 1024;
    SETTINGS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|s| {
            s.editor
                .get("largeFileMB")
                .and_then(serde_json::Value::as_f64)
        })
        .map(|f| (f.round().max(1.0).min(2048.0)) as u64)
        .unwrap_or(default_mb)
}

/// fileOpen：None 路径→弹对话框；超阈值大文件回 fileLarge（只读窗口模式，P3 Task 6）；
/// 其余常规读入并记录 recent
fn flow_open(path: Option<&str>) -> String {
    let path = match path {
        Some(p) => p.to_string(),
        None => match host::prompt_open() {
            Some(p) => p.to_string_lossy().into_owned(),
            None => return bridge::outbound_file_open_cancelled(),
        },
    };
    let max_bytes = large_file_threshold_mb() * 1024 * 1024;
    let is_large = std::fs::metadata(&path)
        .map(|m| m.len() > max_bytes)
        .unwrap_or(false);
    if is_large {
        // 大文件：64KB 嗅探（编码 + 格式），不整体读入；UTF-16 不支持（多字节切行不安全）
        return match host::sniff_large(&path) {
            Ok(info) if info.encoding.starts_with("UTF-16") => {
                bridge::outbound_file_io_error("open", "大文件模式暂不支持 UTF-16 编码")
            }
            Ok(info) => {
                if let Some(s) = SETTINGS.lock().unwrap().as_mut() {
                    settings::push_recent(s, &path);
                    settings::save(s);
                }
                bridge::outbound_file_large(&path, info.size_bytes, &info.encoding, &info.format)
            }
            Err(e) => bridge::outbound_file_io_error("open", &e),
        };
    }
    match host::read_file_with_cap(&path, max_bytes) {
        Ok(fc) => {
            if let Some(s) = SETTINGS.lock().unwrap().as_mut() {
                settings::push_recent(s, &path);
                settings::save(s);
            }
            bridge::outbound_file_opened(&path, &fc.text, &fc.encoding, &fc.format)
        }
        Err(e) => bridge::outbound_file_io_error("open", &e),
    }
}

/// fileSave：写回既有路径（保码）；成功后清除该文件的崩溃备份（文件已比 bak 新）。
/// 原路径文件不存在（被外部移动/删除）且未带 force：不写盘，回 fileSaveMissing
/// 交前端确认（避免静默在原路径重建）；force = 确认后重建
fn flow_save(path: &str, text: &str, encoding: Option<&str>, force: bool) -> String {
    if !force && !std::path::Path::new(path).exists() {
        return bridge::outbound_file_save_missing(path);
    }
    match host::write_file(path, text, encoding) {
        Ok(_) => {
            backup::clear_for(path);
            bridge::outbound_file_saved(path)
        }
        Err(e) => bridge::outbound_file_io_error("save", &e),
    }
}

/// fileSaveAs：弹另存对话框（预填名 = 传入路径的文件名或"未命名.txt"）→ 写入 → 记 recent
fn flow_save_as(text: &str, encoding: Option<&str>) -> String {
    let Some(p) = host::prompt_save("未命名.txt") else {
        return bridge::outbound_file_open_cancelled();
    };
    let path = p.to_string_lossy().into_owned();
    match host::write_file(&path, text, encoding) {
        Ok(_) => {
            if let Some(s) = SETTINGS.lock().unwrap().as_mut() {
                settings::push_recent(s, &path);
                settings::save(s);
            }
            bridge::outbound_file_saved(&path)
        }
        Err(e) => bridge::outbound_file_io_error("saveAs", &e),
    }
}

/// diffPick（P4 文件对比）：弹打开对话框选对比目标 → 常规读入（编码检测 + 格式识别，
/// 同 flow_open 读取链路）→ diffLoaded；不记 recent、不触发大文件窗口模式
/// （超阈值文件直接报错——对比语义要求全文在内存）
fn flow_diff_pick() -> String {
    let Some(p) = host::prompt_open() else {
        return bridge::outbound_diff_cancelled();
    };
    let path = p.to_string_lossy().into_owned();
    let max_bytes = large_file_threshold_mb() * 1024 * 1024;
    match host::read_file_with_cap(&path, max_bytes) {
        Ok(fc) => bridge::outbound_diff_loaded(&path, &fc.text, &fc.encoding, &fc.format),
        Err(e) => bridge::outbound_file_io_error("diff", &e),
    }
}

/// formatTextReq（reqId 关联回包）：分派到 lang 层格式化（minify 仅 json）；
/// 成功/失败一律回 formatTextResp
fn flow_format(req_id: i64, format: &str, action: &str, text: &str) -> String {
    let result = match (format, action) {
        ("json", "format") => lang::format_json(text),
        ("json", "minify") => lang::minify_json(text),
        ("json", "escape") => lang::escape_json(text),
        ("json", "unescape") => lang::unescape_json(text),
        ("sql", "format") => lang::format_sql(text),
        ("markdown", "format") => Ok(lang::format_md(text)),
        ("xml", "format") => lang::format_xml(text),
        _ => Err("不支持的操作".to_string()), // 桥层已白名单校验，防御兜底
    };
    match result {
        Ok(formatted) => bridge::outbound_format_resp(req_id, &formatted, None),
        Err(e) => bridge::outbound_format_resp(req_id, "", Some(&e)),
    }
}

/// readImage（P3 预览）：本地图片 → data URL 回包（失败 error + 空 dataUrl）
fn flow_read_image(path: &str) -> String {
    match host::read_image(path) {
        Ok(url) => bridge::outbound_image_data(path, &url, None),
        Err(e) => bridge::outbound_image_data(path, "", Some(&e)),
    }
}

/// imagePaste（P3 截图粘贴）：落盘到 md 目录 assets/ → 回相对引用路径；
/// 未保存标签（mdPath=null）/ 落盘失败 → imagePasteFailed（前端 alert 提示）
fn flow_image_paste(data_base64: &str, md_path: Option<&str>) -> String {
    let Some(md) = md_path else {
        return bridge::outbound_image_paste_failed("请先保存文件，再粘贴截图");
    };
    match host::save_pasted_image(md, data_base64) {
        Ok(rel) => bridge::outbound_image_pasted(&rel),
        Err(e) => bridge::outbound_image_paste_failed(&e),
    }
}

/// cacheInfo（P3 Task 7）：设置值 udfPath（null=默认）+ 当前生效 UDF 体积（超 5 万文件 -1）
/// + 便携 marker 判定 + 期望 UDF 与启动 UDF 不一致 → restartNeeded
fn flow_cache_info() -> String {
    let guard = SETTINGS.lock().unwrap();
    let Some(s) = guard.as_ref() else {
        return bridge::outbound_cache_info(None, -1, settings::is_portable(), false);
    };
    let active = settings::active_udf(s);
    let size = active
        .as_ref()
        .and_then(|d| cache::dir_size_capped(d, 50_000))
        .map(|n| n as i64)
        .unwrap_or(-1);
    let restart = *STARTUP_UDF.lock().unwrap() != active;
    bridge::outbound_cache_info(
        s.cache.udf_path.as_deref(),
        size,
        settings::is_portable(),
        restart,
    )
}

/// cacheSetUdf（P3 Task 7）：绝对路径 + 可写探测 → 存 settings.cache.udfPath（重启生效）
fn flow_cache_set_udf(path: &str) -> String {
    if settings::is_portable() {
        return bridge::outbound_cache_set_done(Some(
            "便携模式下缓存位置固定为程序目录 Data\\Cache",
        ));
    }
    let p = std::path::Path::new(path);
    if !p.is_absolute() {
        return bridge::outbound_cache_set_done(Some("缓存位置须为绝对路径"));
    }
    if let Err(e) = cache::probe_writable(p) {
        return bridge::outbound_cache_set_done(Some(&e));
    }
    if let Some(s) = SETTINGS.lock().unwrap().as_mut() {
        s.cache.udf_path = Some(path.to_string());
        settings::save(s);
    }
    bridge::outbound_cache_set_done(None)
}

/// memInfo（关于对话框）：内存快照 → memInfoResult 回包（快照失败带 error，前端显示 --）
fn flow_mem_info() -> String {
    match meminfo::collect() {
        Some(s) => bridge::outbound_mem_info(
            s.host.ws,
            s.host.priv_commit,
            s.web.ws,
            s.web.priv_commit,
            s.web_proc_count,
            None,
        ),
        None => bridge::outbound_mem_info(0, 0, 0, 0, 0, Some("无法枚举系统进程快照")),
    }
}

/// memRelease（关于对话框）：修剪工作集 → memReleaseResult 回包（部分失败不算整体错误）
fn flow_mem_release() -> String {
    let (ok, fail) = meminfo::release_working_sets();
    bridge::outbound_mem_release(ok, fail, None)
}

fn effective_meeting_root(editor: &serde_json::Value, data_root: Option<&std::path::Path>) -> Option<std::path::PathBuf> {
    editor
        .get("meetingStorageDir")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| data_root.map(|root| root.join("meetings")))
}

fn apply_editor_settings(
    settings: &mut settings::Settings,
    editor: serde_json::Value,
    data_root: Option<&std::path::Path>,
) -> bool {
    let old = effective_meeting_root(&settings.editor, data_root);
    let new = effective_meeting_root(&editor, data_root);
    let changed = old
        .as_ref()
        .zip(new.as_ref())
        .is_some_and(|(old, new)| {
            settings::storage_path_key(old) != settings::storage_path_key(new)
        });
    if changed {
        if let Some(old) = old.as_ref() {
            settings::record_meeting_storage_paths(
                settings,
                [old.to_string_lossy().as_ref()],
            );
        }
    }
    settings.editor = editor;
    changed
}

fn prepare_portable_meeting_settings(
    settings: &mut settings::Settings,
    enabled: bool,
    target: &std::path::Path,
    old_roots: &[std::path::PathBuf],
) {
    settings.cache.portable = enabled;
    settings.editor["meetingStorageDir"] =
        serde_json::Value::String(target.to_string_lossy().into_owned());
    for root in old_roots {
        let path = root.to_string_lossy();
        settings::record_meeting_storage_paths(settings, [path.as_ref()]);
    }
}

fn finish_portable_meeting_settings(
    settings: &mut settings::Settings,
    failed: &[std::path::PathBuf],
) {
    settings.meeting_storage_history.clear();
    for root in failed {
        let path = root.to_string_lossy();
        settings::record_meeting_storage_paths(settings, [path.as_ref()]);
    }
}

fn flow_portable_set(enabled: bool) -> String {
    let target_data = match settings::portable_destination(enabled) {
        Ok(path) => path,
        Err(error) => return bridge::outbound_portable_set_done(Some(&error)),
    };
    let target_meetings = target_data.join("meetings");
    let roots = meeting_storage_roots();
    let sources: Vec<_> = roots
        .iter()
        .filter(|root| {
            settings::storage_path_key(root) != settings::storage_path_key(&target_meetings)
        })
        .cloned()
        .collect();
    if let Err(error) = settings::set_portable(enabled) {
        return bridge::outbound_portable_set_done(Some(&error));
    }
    if let Some(settings) = SETTINGS.lock().unwrap().as_mut() {
        prepare_portable_meeting_settings(settings, enabled, &target_meetings, &roots);
        settings::save(settings);
    }
    let report = migrate_meeting_roots_releasing_db(&sources, &target_meetings);
    let failed: Vec<_> = report
        .sources
        .iter()
        .filter(|source| source.error.is_some() || !source.deleted)
        .map(|source| source.source.clone())
        .collect();
    if let Some(settings) = SETTINGS.lock().unwrap().as_mut() {
        finish_portable_meeting_settings(settings, &failed);
        settings::save(settings);
    }
    if !failed.is_empty() {
        let error = report
            .sources
            .iter()
            .find_map(|source| source.error.as_deref())
            .unwrap_or("会议存储迁移未完成；旧目录已保留，可重试");
        return bridge::outbound_portable_set_done(Some(error));
    }
    // 迁移成功：在新目标根重开索引并替换 MEETING_DB（参照 flow_meeting_storage_migrate）。
    // 索引属可重建加速层，重开/重建失败仅留痕降级，不否定已完成的文件迁移。
    match db::DbStore::open(&target_meetings.join("history.sqlite3")) {
        Ok(store) => match store.rebuild_from_roots(&meeting_storage_roots()) {
            Ok(_) => *MEETING_DB.lock().unwrap() = Some(store),
            Err(error) => webhost::diag(&format!("SQLite 索引重建失败: {error}")),
        },
        Err(error) => webhost::diag(&format!("SQLite 索引打开失败: {error}")),
    }
    bridge::outbound_portable_set_done(None)
}

// ---------- 会议纪要（M1，meeting.rs 状态机 + 会话落盘编排） ----------

/// 会议存储根：editor.meetingStorageDir（设置→存储 自定义，非空生效）>
/// data_root\meetings（缺省）。零宿主 settings 结构改动（editor 子树原样透传）
fn meeting_storage_root() -> Option<std::path::PathBuf> {
    // 权威序：会议设置库（meeting_settings.meeting.storageDir）> settings.json 旧路径
    // （配置库不可用时降级）> 数据根\meetings 缺省
    let db_custom = meeting_setting_str_or_legacy("storageDir", "");
    let db_custom = db_custom.trim();
    if !db_custom.is_empty() {
        return Some(std::path::PathBuf::from(db_custom));
    }
    let custom = SETTINGS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|s| {
            s.editor
                .get("meetingStorageDir")
                .and_then(serde_json::Value::as_str)
        })
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(std::path::PathBuf::from);
    custom.or_else(|| settings::data_root().map(|r| r.join("meetings")))
}

/// 会议配置库根目录。运行态 = settings::data_root()；测试态强制走覆盖/进程级
/// 临时目录——单测不得触碰真实 %APPDATA%\CrabPad（回归：meeting_open 自锁死测试
/// 因配置库落真实数据根而「会话不存在」，且测试运行会向用户数据根播种文件）。
#[cfg(not(test))]
fn meeting_config_data_root() -> Option<std::path::PathBuf> {
    settings::data_root()
}

#[cfg(test)]
static MEETING_CONFIG_ROOT_OVERRIDE: std::sync::Mutex<Option<std::path::PathBuf>> =
    std::sync::Mutex::new(None);

/// 串行化触及配置库覆盖位/缓存的测试（override 是进程级单点，并行测试互踩
/// 会令 ensure 命中他人临时目录——症状为 doc 读出空值/存储根漂移）
#[cfg(test)]
static MEETING_CONFIG_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
fn meeting_config_data_root() -> Option<std::path::PathBuf> {
    MEETING_CONFIG_ROOT_OVERRIDE
        .lock()
        .unwrap()
        .clone()
        .or_else(|| {
            Some(
                std::env::temp_dir()
                    .join(format!("crabpad-test-meeting-cfg-{}", std::process::id())),
            )
        })
}

/// 会议配置库懒打开（配置根\meeting.sqlite3）+ 设置缓存装载/播种（幂等）。
/// 首次打开且库中无 `meeting` 键 = 一次性迁移：从 settings.json editor.meeting 子树
/// + meetingStorageDir 播种写回 DB（老升级路径；此后 DB 权威，settings.json 不再读）。
/// 打开/播种失败仅落 diag，返回 false——各读点降级 settings.json 旧路径。
fn ensure_meeting_config_db() -> bool {
    if MEETING_SETTINGS.lock().unwrap().is_some() {
        return true;
    }
    let Some(root) = meeting_config_data_root() else {
        return false;
    };
    let db_path = root.join("meeting.sqlite3");
    let store = match db::DbStore::open(&db_path) {
        Ok(store) => store,
        Err(error) => {
            webhost::diag(&format!("meeting config db unavailable, legacy settings.json fallback: {error}"));
            return false;
        }
    };
    let doc = match store.settings_get("meeting") {
        Ok(Some(json)) => serde_json::from_str::<serde_json::Value>(&json)
            .ok()
            .filter(|v| v.is_object()),
        Ok(None) => None,
        Err(error) => {
            webhost::diag(&format!("meeting config db read failed: {error}"));
            None
        }
    };
    let doc = match doc {
        Some(doc) => Some(doc),
        None => seed_meeting_settings(&store),
    };
    match doc {
        Some(doc) => {
            // 句柄登记到全局（settingsSet 落库 / 参会人档案读写都经 MEETING_CONFIG_DB）
            *MEETING_CONFIG_DB.lock().unwrap() = Some(store);
            *MEETING_SETTINGS.lock().unwrap() = Some(doc);
            true
        }
        None => false,
    }
}

/// 从 settings.json 播种会议设置并写回配置库（一次性迁移；写失败也返回播种值——
/// 本会话内缓存仍可用，重启后重播种，settings.json 值未变则幂等）
fn seed_meeting_settings(store: &db::DbStore) -> Option<serde_json::Value> {
    let doc = legacy_meeting_settings_doc();
    let json = serde_json::to_string(&doc).ok()?;
    match store.settings_put("meeting", &json) {
        Ok(()) => {
            webhost::diag("meeting settings migrated settings.json -> meeting.sqlite3");
            Some(doc)
        }
        Err(error) => {
            webhost::diag(&format!("meeting settings migration write failed: {error}"));
            Some(doc)
        }
    }
}

/// settings.json 旧路径的会议设置子树（播种源/降级读；缺字段以缺省值兜底）
fn legacy_meeting_settings_doc() -> serde_json::Value {
    let guard = SETTINGS.lock().unwrap();
    let m = guard
        .as_ref()
        .and_then(|s| s.editor.get("meeting"))
        .cloned()
        .unwrap_or(serde_json::json!({}));
    let local = m.get("local").cloned().unwrap_or(serde_json::json!({}));
    let storage_dir = guard
        .as_ref()
        .and_then(|s| s.editor.get("meetingStorageDir"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_string();
    serde_json::json!({
        "asrUrl": m.get("asrUrl").and_then(serde_json::Value::as_str).unwrap_or(""),
        "asrKey": m.get("asrKey").and_then(serde_json::Value::as_str).unwrap_or(""),
        "asrFormat": m.get("asrFormat").and_then(serde_json::Value::as_str).unwrap_or("openai-audio"),
        "asrModel": m.get("asrModel").and_then(serde_json::Value::as_str).unwrap_or("whisper-1"),
        "llmUrl": m.get("llmUrl").and_then(serde_json::Value::as_str).unwrap_or(""),
        "llmKey": m.get("llmKey").and_then(serde_json::Value::as_str).unwrap_or(""),
        "llmModel": m.get("llmModel").and_then(serde_json::Value::as_str).unwrap_or(""),
        "speaker": m.get("speaker").and_then(serde_json::Value::as_bool).unwrap_or(false),
        "storageDir": storage_dir,
        "local": {
            "enabled": local.get("enabled").and_then(serde_json::Value::as_bool).unwrap_or(true),
            "exe": local.get("exe").and_then(serde_json::Value::as_str).unwrap_or(""),
            "model": local.get("model").and_then(serde_json::Value::as_str).unwrap_or(""),
            "port": local.get("port").and_then(serde_json::Value::as_u64).unwrap_or(18930),
        },
    })
}

/// 会议设置权威值（缓存优先；缓存未建 = 配置库不可用，降级 settings.json 现读）
fn meeting_settings_doc() -> serde_json::Value {
    if ensure_meeting_config_db() {
        if let Some(doc) = MEETING_SETTINGS.lock().unwrap().as_ref() {
            return doc.clone();
        }
    }
    legacy_meeting_settings_doc()
}

/// 会议设置字符串字段（缺省回退）
fn meeting_setting_str(doc: &serde_json::Value, key: &str, default: &str) -> String {
    doc.get(key)
        .and_then(serde_json::Value::as_str)
        .unwrap_or(default)
        .to_string()
}

/// 无参便利版（存储根读点用）
fn meeting_setting_str_or_legacy(key: &str, default: &str) -> String {
    meeting_setting_str(&meeting_settings_doc(), key, default)
}

/// meetingSettingsSet 白名单清洗 + 浅合并（纯函数，单测覆盖）。
/// 字符串字段超长截断、asrFormat 白名单、端口 1..=65535、布尔字段仅认 bool；
/// 未知键丢弃。返回合并后的完整子树。
fn merge_meeting_settings(current: &serde_json::Value, patch: &serde_json::Value) -> serde_json::Value {
    const STR_KEYS: [(&str, usize); 8] = [
        ("asrUrl", 2048),
        ("asrKey", 512),
        ("asrModel", 128),
        ("llmUrl", 2048),
        ("llmKey", 512),
        ("llmModel", 128),
        ("storageDir", 1024),
        ("asrFormat", 32),
    ];
    let mut next = current.clone();
    for (key, cap) in STR_KEYS {
        if let Some(v) = patch.get(key).and_then(serde_json::Value::as_str) {
            let mut value: String = v.chars().take(cap).collect();
            if key == "asrFormat" && value != "openai-audio" && value != "whisper-cpp" {
                continue; // 非法格式保持现值
            }
            if key != "storageDir" {
                value = value.trim().to_string();
            }
            next[key] = serde_json::Value::String(value);
        }
    }
    if let Some(v) = patch.get("speaker").and_then(serde_json::Value::as_bool) {
        next["speaker"] = serde_json::Value::Bool(v);
    }
    if let Some(local) = patch.get("local").filter(|v| v.is_object()) {
        let entry = next
            .as_object_mut()
            .unwrap()
            .entry("local")
            .or_insert_with(|| serde_json::json!({}));
        if let Some(v) = local.get("enabled").and_then(serde_json::Value::as_bool) {
            entry["enabled"] = serde_json::Value::Bool(v);
        }
        for key in ["exe", "model"] {
            if let Some(v) = local.get(key).and_then(serde_json::Value::as_str) {
                entry[key] = serde_json::Value::String(v.chars().take(1024).collect());
            }
        }
        if let Some(v) = local.get("engine").and_then(serde_json::Value::as_str) {
            if v == "whisper" || v == "sherpa" {
                entry["engine"] = serde_json::Value::String(v.to_string());
            } // 非法值保持现值（缺省 whisper）
        }
        if let Some(v) = local.get("modelType").and_then(serde_json::Value::as_str) {
            if matches!(v, "sense-voice" | "fire-red-ctc" | "qwen3-asr") {
                entry["modelType"] = serde_json::Value::String(v.to_string());
            } // 非法值保持现值（缺省 sense-voice）
        }
        if let Some(v) = local.get("hotwords").and_then(serde_json::Value::as_str) {
            entry["hotwords"] =
                serde_json::Value::String(v.chars().take(512).collect::<String>());
        }
        if let Some(v) = local.get("port").and_then(serde_json::Value::as_u64) {
            if (1..=65535).contains(&v) {
                entry["port"] = serde_json::Value::Number(v.into());
            }
        }
    }
    next
}

/// 持久化会议设置（缓存 + 配置库；库失败 = 缓存仍生效，重启后重播种丢失改动——
/// 落 diag 提醒）。返回是否成功落库。
fn persist_meeting_settings(doc: serde_json::Value) -> bool {
    let json = match serde_json::to_string(&doc) {
        Ok(json) => json,
        Err(_) => return false,
    };
    let ok = MEETING_CONFIG_DB
        .lock()
        .unwrap()
        .as_ref()
        .map(|store| store.settings_put("meeting", &json).is_ok())
        .unwrap_or(false);
    *MEETING_SETTINGS.lock().unwrap() = Some(doc);
    if !ok {
        webhost::diag("meeting settings persist failed (cache-only, will re-seed on restart)");
    }
    ok
}

/// 参会人档案字段清洗（长度上限；姓名必非空）
fn sanitize_profile_fields(
    name: &str,
    organization: &str,
    title: &str,
    contact: &str,
) -> Option<(String, String, String, String)> {
    let cap = |s: &str, n: usize| s.trim().chars().take(n).collect::<String>();
    let name = cap(name, 64);
    if name.is_empty() {
        return None;
    }
    Some((name, cap(organization, 128), cap(title, 128), cap(contact, 128)))
}

fn meeting_storage_roots() -> Vec<std::path::PathBuf> {
    let mut roots = Vec::new();
    if let Some(current) = meeting_storage_root() {
        roots.push(current);
    }
    if let Some(default) = settings::data_root().map(|root| root.join("meetings")) {
        if !roots
            .iter()
            .any(|root| settings::storage_path_key(root) == settings::storage_path_key(&default))
        {
            roots.push(default);
        }
    }
    if let Some(settings) = SETTINGS.lock().unwrap().as_ref() {
        for path in &settings.meeting_storage_history {
            let candidate = std::path::PathBuf::from(path);
            if candidate.is_dir()
                && !roots.iter().any(|root| {
                    settings::storage_path_key(root) == settings::storage_path_key(&candidate)
                })
            {
                roots.push(candidate);
            }
        }
    }
    roots
}

/// 推送会议事件（seq 会话内单调递增；经 post_to_ui 走 WM_APP 派发，
/// 与 M2 后台转写线程的推送通道同源）
fn meeting_push_event(kind: &str, payload: serde_json::Value) {
    let seq = MEETING_SEQ.fetch_add(1, std::sync::atomic::Ordering::AcqRel) + 1;
    post_to_ui(bridge::outbound_meeting_event(seq, kind, payload));
}

/// 会话动作统一回包：state/seconds 取当前会话快照（前端据此对账本地计时）
fn meeting_reply_action(action: &str, ok: bool, error: Option<&str>) -> String {
    let guard = MEETING.lock().unwrap();
    match guard.as_ref() {
        Some(s) => bridge::outbound_meeting_action_result(
            action,
            s.phase.as_str(),
            s.elapsed_secs(meeting::now_unix()),
            if ok {
                error
            } else {
                error.or(Some("操作失败"))
            },
        ),
        None => bridge::outbound_meeting_action_result(action, "idle", 0, error),
    }
}

fn sync_meeting_index(dir: &std::path::Path, session: &meeting::MeetingSession) {
    if let Some(store) = MEETING_DB.lock().unwrap().as_ref() {
        if let Err(error) = store.sync_session(dir, session) {
            webhost::diag(&format!("meeting db incremental sync failed: {error}"));
        }
    }
}

/// SQLite 是可重建的派生加速层（事实源 = 会话文件）。损坏判定：仅限 SQLite
/// 报「磁盘镜像损坏/非数据库文件」；版本高于当前（user_version 更高）视为
/// 前瞻兼容场景，保留文件不销毁（与 DbStore::open 的迁移保护语义一致）。
fn is_db_corruption_error(error: &str) -> bool {
    error.contains("malformed") || error.contains("not a database")
}

/// 索引损坏自动重建兜底：删库文件（含 WAL/SHM 旁支）→ 重新打开 → 全量重建。
/// 任何一步失败即放弃（返回 None），宿主退回文件扫描，不影响会话数据。
/// `stale` 为仍持旧连接的 store（如有）——先释放再删文件（Windows 句柄占用
/// 会阻止/延迟删除）。
fn reset_meeting_db(
    db_path: &std::path::Path,
    roots: &[std::path::PathBuf],
    stale: Option<db::DbStore>,
) -> Option<db::DbStore> {
    drop(stale);
    webhost::diag(&format!("meeting db reset: removing {}", db_path.display()));
    for path in [
        db_path.to_path_buf(),
        db_path.with_extension("sqlite3-wal"),
        db_path.with_extension("sqlite3-shm"),
    ] {
        let _ = std::fs::remove_file(&path);
    }
    match db::DbStore::open(db_path) {
        Ok(store) => match store.rebuild_from_roots(roots) {
            Ok(_) => Some(store),
            Err(error) => {
                webhost::diag(&format!("meeting db rebuild after reset failed: {error}"));
                None
            }
        },
        Err(error) => {
            webhost::diag(&format!("meeting db reopen after reset failed: {error}"));
            None
        }
    }
}

/// 打开会议索引库并保证可用：FTS 完整性校验失败 → 重建；打开即损坏（malformed/
/// not a database）→ 删库重建；其余打开失败（版本前瞻/占用等）→ 保留现场放弃。
/// 失败返回 None，宿主各路径退回原文件扫描（find_sessions_in_roots），零功能损失。
fn open_meeting_db(
    db_path: &std::path::Path,
    roots: &[std::path::PathBuf],
) -> Option<db::DbStore> {
    match db::DbStore::open(db_path) {
        Ok(store) => {
            if let Err(error) = store.check_fts_integrity() {
                webhost::diag(&format!("meeting db fts integrity failed; rebuilding: {error}"));
                if store.rebuild_from_roots(roots).is_err() {
                    return reset_meeting_db(db_path, roots, Some(store));
                }
                // 内层 rebuild_from_roots 即全量重建，启动语义已满足，无需再重建一次
                return Some(store);
            }
            match store.rebuild_from_roots(roots) {
                Ok(_) => Some(store),
                Err(error) => {
                    webhost::diag(&format!("meeting db rebuild failed: {error}"));
                    None
                }
            }
        }
        Err(error) => {
            if is_db_corruption_error(&error) {
                return reset_meeting_db(db_path, roots, None);
            }
            webhost::diag(&format!("meeting db unavailable, using file scan: {error}"));
            None
        }
    }
}

/// 懒确保索引库可用（检索路径用；启动期已尝试一次，此处兜底打开失败/缺失场景）
fn ensure_meeting_db() -> bool {
    if MEETING_DB.lock().unwrap().is_some() {
        return true;
    }
    let roots = meeting_storage_roots();
    let Some(root) = roots.first() else {
        return false;
    };
    let db_path = root.join("history.sqlite3");
    match open_meeting_db(&db_path, &roots) {
        Some(store) => {
            *MEETING_DB.lock().unwrap() = Some(store);
            true
        }
        None => false,
    }
}

/// 创建草稿：文件为事实源；SQLite 仅作可降级派生索引。草稿不启动任何录音/ASR 管线。
fn flow_meeting_create_draft(
    project: &str,
    title: &str,
    participants: Vec<meeting::Participant>,
) -> String {
    if MEETING
        .lock()
        .unwrap()
        .as_ref()
        .map(|s| s.phase.is_active())
        .unwrap_or(false)
    {
        return bridge::outbound_meeting_create_result(
            None,
            None,
            None,
            Some("已有进行中的会议，请先结束或取消"),
        );
    }
    let Some(root) = meeting_storage_root() else {
        return bridge::outbound_meeting_create_result(None, None, None, Some("存储根不可用"));
    };
    let (y, m, d, hh, mm, ss) = meeting::local_now_parts();
    let base_id = meeting::stamp_str(y, m, d, hh, mm, ss);
    let date = meeting::date_str(y, m, d);
    let (dir, id) = match meeting::allocate_session_dir(&root, project, &date, &base_id) {
        Ok(value) => value,
        Err(error) => {
            return bridge::outbound_meeting_create_result(None, None, None, Some(&error));
        }
    };
    let session = meeting::MeetingSession::create_draft(
        id.clone(),
        meeting::sanitize_component(project),
        title.to_string(),
        participants,
        meeting::now_unix(),
    );
    if let Err(error) = meeting::save_session_atomic(&dir, &session) {
        let _ = std::fs::remove_dir(&dir);
        return bridge::outbound_meeting_create_result(None, None, None, Some(&error));
    }
    sync_meeting_index(&dir, &session);
    MEETING_SEQ.store(0, std::sync::atomic::Ordering::Release);
    *MEETING.lock().unwrap() = Some(session);
    *MEETING_DIR.lock().unwrap() = Some(dir.clone());
    bridge::outbound_meeting_create_result(
        Some(&id),
        Some(dir.to_string_lossy().as_ref()),
        Some("draft"),
        None,
    )
}

fn record_start_failure(error: &str) -> (String, serde_json::Value) {
    (error.to_string(), serde_json::json!({ "error": error }))
}

fn flow_meeting_start_draft(meeting_id: &str) -> String {
    let Some(dir) = MEETING_DIR.lock().unwrap().clone() else {
        return meeting_reply_action("start", false, Some("会话目录缺失"));
    };
    let updated = {
        let guard = MEETING.lock().unwrap();
        match meeting::prepare_start_draft(guard.as_ref(), meeting_id, meeting::now_unix()) {
            Ok(updated) => updated,
            Err(error) => return meeting_reply_action("start", false, Some(&error)),
        }
    };
    // File is authoritative: persist before publishing the in-memory transition.
    if let Err(error) = meeting::save_session_atomic(&dir, &updated) {
        return meeting_reply_action("start", false, Some(&error));
    }
    {
        let mut guard = MEETING.lock().unwrap();
        if guard.as_ref().map(|s| s.id.as_str()) != Some(meeting_id) {
            return meeting_reply_action("start", false, Some("打开的会议已变化"));
        }
        *guard = Some(updated.clone());
    }
    sync_meeting_index(&dir, &updated);
    meeting_push_event(
        "stateChanged",
        serde_json::json!({"state":"recording","meetingId":meeting_id}),
    );
    // 只有 draft -> recording 成功后才允许进入现有采集/ASR 管线。
    let record = flow_meeting_record_on();
    let record_value: serde_json::Value = serde_json::from_str(&record).unwrap_or_default();
    if record_value.get("ok").and_then(serde_json::Value::as_bool) == Some(false) {
        let error = record_value
            .get("error")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("录音启动失败");
        let (reply_error, event_error) = record_start_failure(error);
        webhost::diag(&reply_error);
        meeting_push_event("error", event_error);
        return meeting_reply_action("start", true, Some(&reply_error));
    }
    meeting_reply_action("start", true, None)
}

fn flow_meeting_update_participants(
    meeting_id: &str,
    participants: Vec<meeting::Participant>,
) -> String {
    let Some(dir) = MEETING_DIR.lock().unwrap().clone() else {
        return meeting_reply_action("updateParticipants", false, Some("会话目录缺失"));
    };
    let updated = {
        let guard = MEETING.lock().unwrap();
        let Some(current) = guard.as_ref() else {
            return meeting_reply_action("updateParticipants", false, Some("无打开的会议"));
        };
        if current.id != meeting_id {
            return meeting_reply_action("updateParticipants", false, Some("会议标识不匹配"));
        }
        let mut updated = current.clone();
        updated.participants = participants;
        updated
    };
    if let Err(error) = meeting::save_session_atomic(&dir, &updated) {
        return meeting_reply_action("updateParticipants", false, Some(&error));
    }
    {
        let mut guard = MEETING.lock().unwrap();
        if guard.as_ref().map(|s| s.id.as_str()) != Some(meeting_id) {
            return meeting_reply_action("updateParticipants", false, Some("打开的会议已变化"));
        }
        *guard = Some(updated.clone());
    }
    sync_meeting_index(&dir, &updated);
    meeting_reply_action("updateParticipants", true, None)
}

/// meetingStart：建会话目录（<存储根>\<项目|"默认会议">\<yyyymmdd>\<yyyymmdd-HHMMSS>\）
/// + meeting.json 落盘 + stateChanged 事件；活动会话存在时拒绝重复建会
fn flow_meeting_start(
    title: Option<String>,
    participants: Vec<String>,
    project: Option<String>,
) -> String {
    let active = MEETING
        .lock()
        .unwrap()
        .as_ref()
        .map(|s| s.phase.is_active())
        .unwrap_or(false);
    if active {
        return bridge::outbound_meeting_start_result(
            None,
            None,
            None,
            Some("已有进行中的会议，请先结束或取消"),
        );
    }
    let Some(root) = meeting_storage_root() else {
        return bridge::outbound_meeting_start_result(
            None,
            None,
            None,
            Some("无法定位会议存储目录（LOCALAPPDATA 环境缺失）"),
        );
    };
    let (y, m, d, hh, mm, ss) = meeting::local_now_parts();
    let id = meeting::stamp_str(y, m, d, hh, mm, ss);
    let date = meeting::date_str(y, m, d);
    let project_clean = meeting::sanitize_component(project.as_deref().unwrap_or(""));
    let (dir, id) =
        match meeting::allocate_session_dir(&root, project.as_deref().unwrap_or(""), &date, &id) {
            Ok(value) => value,
            Err(e) => return bridge::outbound_meeting_start_result(None, None, None, Some(&e)),
        };
    let s = meeting::MeetingSession::new(
        id.clone(),
        project_clean,
        title.unwrap_or_default(),
        participants,
        meeting::now_unix(),
    );
    if let Err(e) = meeting::save_session_atomic(&dir, &s) {
        return bridge::outbound_meeting_start_result(None, None, None, Some(&e));
    }
    MEETING_SEQ.store(0, std::sync::atomic::Ordering::Release);
    *MEETING.lock().unwrap() = Some(s.clone());
    *MEETING_DIR.lock().unwrap() = Some(dir.clone());
    let started = s.started_unix;
    meeting_push_event(
        "stateChanged",
        serde_json::json!({ "state": s.phase.as_str(), "meetingId": id }),
    );
    bridge::outbound_meeting_start_result(
        Some(&id),
        Some(dir.to_string_lossy().as_ref()),
        Some(started),
        None,
    )
}

/// pause/resume/stop/cancel 共用：状态机转移 → meeting.json 落盘 → stateChanged 事件。
/// M1 无转写队列，Stop 后立即 Finish 转 done（M2 起由转写收尾驱动）
fn flow_meeting_ev(ev: meeting::MeetingEv, action: &str) -> String {
    let now = meeting::now_unix();
    let outcome = match MEETING.lock().unwrap().as_mut() {
        Some(s) => meeting::advance(s, ev, now),
        None => return meeting_reply_action(action, false, Some("无进行中的会议")),
    };
    match outcome {
        meeting::MeetingOut::StateChanged(phase) => {
            let dir = MEETING_DIR.lock().unwrap().clone();
            let session = MEETING.lock().unwrap().clone();
            if let (Some(dir), Some(s)) = (dir.as_deref(), session.as_ref()) {
                if let Err(e) = meeting::save_session_atomic(dir, s) {
                    return meeting_reply_action(action, false, Some(&e));
                }
                sync_meeting_index(dir, s);
            }
            meeting_push_event(
                "stateChanged",
                serde_json::json!({ "state": phase.as_str() }),
            );
            // 同步采集线程暂停/恢复（切片时间轴按样本计，暂停期无 PCM 自然停摆）
            let audio = MEETING_AUDIO.lock().unwrap();
            if let Some(h) = audio.as_ref() {
                if action == "pause" {
                    h.pause();
                } else if action == "resume" {
                    h.resume();
                }
            }
            drop(audio);
            // 结束会议的收尾（设计 §2：停止录音后转写继续后台跑完，不丢段）：
            // 录音在开 → 停采集并关闭切片队列，Finish 由 ASR worker 排空后触发；
            // 纯手工记录（无录音且队列空）→ 立即 Finish（M1 行为）
            if phase == meeting::Phase::Stopping && ev == meeting::MeetingEv::Stop {
                let audio = MEETING_AUDIO.lock().unwrap().is_some();
                if audio || MEETING_ASR_PENDING.load(std::sync::atomic::Ordering::Acquire) > 0 {
                    stop_meeting_audio();
                } else {
                    finish_meeting_now();
                }
            }
            meeting_reply_action(action, true, None)
        }
        meeting::MeetingOut::Error(e) => meeting_reply_action(action, false, Some(&e)),
    }
}

/// 正常停止采集；capture pipeline 收到 Ended 后 flush，并显式关闭自己的 ASR 输入。
fn stop_meeting_audio() {
    let handle = MEETING_AUDIO.lock().unwrap().take();
    if let Some(h) = handle {
        h.stop();
    }
}

fn take_meeting_pipelines(target: Option<&str>) -> Vec<MeetingPipeline> {
    let mut selected = Vec::new();
    let mut pipelines = MEETING_PIPELINES.lock().unwrap();
    let mut index = 0;
    while index < pipelines.len() {
        let matches = target
            .map(|id| pipelines[index].meeting_id == id)
            .unwrap_or(index + 1 == pipelines.len());
        if matches {
            selected.push(pipelines.remove(index));
            if target.is_none() {
                break;
            }
        } else {
            index += 1;
        }
    }
    selected
}

fn cancel_pipelines(pipelines: &[MeetingPipeline]) {
    for pipeline in pipelines {
        pipeline.token.cancel();
        pipeline.asr_sender.close();
    }
}

fn join_pipelines(pipelines: Vec<MeetingPipeline>) {
    for mut pipeline in pipelines {
        if let Some(join) = pipeline.pipeline_join.take() {
            let _ = join.join();
        }
        if let Some(join) = pipeline.asr_join.take() {
            let _ = join.join();
        }
    }
}

/// 归档路径不在 UI 消息线程等待 HTTP/重试；取消令牌先封死提交边界，join 交 reaper。
fn reap_pipelines_async(
    capture: Option<meeting_audio::CaptureHandle>,
    pipelines: Vec<MeetingPipeline>,
) {
    if capture.is_none() && pipelines.is_empty() {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("meeting-pipeline-reaper".into())
        .spawn(move || {
            if let Some(handle) = capture {
                handle.stop();
            }
            join_pipelines(pipelines);
        });
}

/// 启动失败时尚无 HTTP job，可同步回收，避免短命管线残留。
fn cancel_latest_pipeline_blocking() {
    let pipelines = take_meeting_pipelines(None);
    cancel_pipelines(&pipelines);
    join_pipelines(pipelines);
}

/// Stopping → Finish（无待转写时的直落路径）
fn finish_meeting_now() {
    let now = meeting::now_unix();
    let done = match MEETING.lock().unwrap().as_mut() {
        Some(s) => match meeting::advance(s, meeting::MeetingEv::Finish, now) {
            meeting::MeetingOut::StateChanged(p) => Some(p),
            meeting::MeetingOut::Error(_) => None, // 已 done/cancelled 幂等
        },
        None => None,
    };
    if let Some(p) = done {
        let dir = MEETING_DIR.lock().unwrap().clone();
        let session = MEETING.lock().unwrap().clone();
        if let (Some(dir), Some(s)) = (dir, session) {
            let _ = meeting::save_session_atomic(&dir, &s);
        }
        meeting_push_event("stateChanged", serde_json::json!({ "state": p.as_str() }));
    }
}

fn meeting_recordings(dir: &std::path::Path) -> Vec<String> {
    let mut recordings: Vec<(u32, String)> = std::fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            meeting::parse_chunk_seq(&name).map(|seq| (seq, name))
        })
        .collect();
    recordings.sort_unstable_by_key(|(seq, _)| *seq);
    recordings.into_iter().map(|(_, name)| name).collect()
}

/// meetingStatus：事件丢失兜底轮询的对账源（state/seconds/切片进度/转写段全量——
/// 恢复/重连后前端以本回包为权威同步 transcripts）
/// 本地引擎状态（localEngine）：bundled 按当前引擎 kind 探测；running =
/// whisper 子进程存活（sherpa 按片调 CLI 无常驻进程，恒 false）；kind 回传
/// 供前端区分引擎（缺省 whisper 容旧前端）
fn local_engine_status_json() -> serde_json::Value {
    let cfg = meeting_local_asr_cfg();
    let kind = MEETING_LOCAL_ASR_KIND
        .lock()
        .unwrap()
        .unwrap_or(cfg.engine);
    let running = MEETING_LOCAL_ASR.lock().unwrap().is_some();
    serde_json::json!({
        "bundled": bundled_asr_present(kind, cfg.sherpa_model),
        "running": running,
        "kind": kind.as_str(),
        "modelType": cfg.sherpa_model.as_str(),
    })
}

/// meetingStatus：事件丢失兜底轮询的对账源（state/seconds/切片进度/转写段全量——
/// 恢复/重连后前端以本回包为权威同步 transcripts）
fn flow_meeting_status() -> String {
    use serde_json::Value;
    let guard = MEETING.lock().unwrap();
    match guard.as_ref() {
        Some(s) => {
            let transcripts: Vec<Value> = s
                .transcripts
                .iter()
                .map(|p| {
                    serde_json::json!({
                        "seq": p.seq, "speaker": p.speaker, "text": p.text,
                        "t0": p.t0, "t1": p.t1, "ok": p.ok,
                    })
                })
                .collect();
            let participants=serde_json::json!(s.participants.iter().map(|p| serde_json::json!({"name":p.name,"organization":p.organization,"title":p.title,"contact":p.contact})).collect::<Vec<_>>());
            let recordings = MEETING_DIR
                .lock()
                .unwrap()
                .as_ref()
                .map(|dir| meeting_recordings(dir))
                .unwrap_or_default();
            let local_engine = local_engine_status_json();
            bridge::outbound_meeting_status_result(
                s.phase.as_str(),
                s.elapsed_secs(meeting::now_unix()),
                s.chunks_done,
                s.chunks_total,
                s.last_transcript.as_deref(),
                &serde_json::json!(transcripts),
                &participants,
                s.created_at,
                &serde_json::json!(recordings),
                &local_engine,
            )
        }
        None => {
            let local_engine = local_engine_status_json();
            bridge::outbound_meeting_status_result(
                "idle",
                0,
                0,
                0,
                None,
                &serde_json::json!([]),
                &serde_json::json!([]),
                0,
                &serde_json::json!([]),
                &local_engine,
            )
        }
    }
}

/// meetingNotes：手工记录镜像落盘（notes.md 原子写；前端 2s 节流）。
/// 结束后仍受理（工作台保留期可继续编辑），仅要求会话目录存在
fn flow_meeting_notes(text: &str) -> String {
    let dir = MEETING_DIR.lock().unwrap().clone();
    match dir {
        Some(dir) => match meeting::save_notes(&dir, text) {
            Ok(()) => meeting_reply_action("notes", true, None),
            Err(e) => meeting_reply_action("notes", false, Some(&e)),
        },
        None => meeting_reply_action("notes", false, Some("无进行中的会议")),
    }
}

/// ASR 转写路由（每切片重读设计：在线失败回退后下一片立即走本地）。
/// Cloud/LocalWhisper 经 HTTP（openai-audio 模板 / whisper-cpp 模板 /inference）；
/// LocalSherpa 按片 spawn sherpa-onnx-offline.exe 解析 stdout（无 C++ HTTP
/// server 可用，设计规格 §2/§4）
enum AsrRoute {
    Cloud(http::AsrConfig),
    LocalWhisper { port: u16 },
    LocalSherpa {
        exe: std::path::PathBuf,
        paths: crate::meeting_asr_local::SherpaModelPaths,
        hotwords: String,
    },
}

/// whisper.cpp 本地子进程固定请求配置（127.0.0.1 + /inference 模板）
fn whisper_local_asr_config(port: u16) -> http::AsrConfig {
    http::AsrConfig {
        url: format!("http://127.0.0.1:{port}"),
        key: String::new(),
        format: "whisper-cpp".to_string(),
        model: String::new(),
    }
}

/// 解析当前可用的本地引擎路由（读设置 + 候选目录探测；本地引擎激活中优先
/// 用激活 kind，避免会话中改设置导致中途换引擎）
fn resolve_local_asr_route() -> Option<AsrRoute> {
    let cfg = meeting_local_asr_cfg();
    let kind = MEETING_LOCAL_ASR_KIND
        .lock()
        .unwrap()
        .unwrap_or(cfg.engine);
    let base_dirs = local_asr_base_dirs(settings::exe_dir().as_deref());
    let engine = resolve_local_asr(
        cfg.enabled,
        kind,
        cfg.sherpa_model,
        &cfg.exe,
        &cfg.model,
        &base_dirs,
        cfg.port,
    )?;
    Some(match engine.kind {
        LocalAsrKind::Whisper => AsrRoute::LocalWhisper { port: engine.port },
        LocalAsrKind::Sherpa => AsrRoute::LocalSherpa {
            exe: engine.exe.clone(),
            paths: meeting_asr_route_paths(&engine),
            hotwords: cfg.hotwords,
        },
    })
}

/// LocalAsrEngine → sherpa 模型旗标路径组（按档位摆放字段）
fn meeting_asr_route_paths(
    e: &LocalAsrEngine,
) -> crate::meeting_asr_local::SherpaModelPaths {
    use crate::meeting_asr_local::{SherpaModelKind, SherpaModelPaths};
    let kind = e.sherpa_model.unwrap_or(SherpaModelKind::SenseVoice);
    match kind {
        SherpaModelKind::SenseVoice | SherpaModelKind::FireRedCtc => SherpaModelPaths {
            kind,
            model: e.model.to_string_lossy().into_owned(),
            tokens: e
                .tokens
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            ..Default::default()
        },
        SherpaModelKind::Qwen3Asr => SherpaModelPaths {
            kind,
            model: String::new(),
            tokens: e
                .tokens
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            encoder: e.model.to_string_lossy().into_owned(),
            decoder: e
                .decoder
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            conv_frontend: e
                .conv_frontend
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
        },
    }
}

/// editor.meeting 子树 → ASR 路由（密钥仅进请求，不进日志）。
/// 本地引擎激活（kind 置位/在线失败回退位）优先；在线未配置且本地可用也走
/// 本地（首次开启且未配云端的场景）
fn meeting_asr_route() -> AsrRoute {
    let local_active = MEETING_LOCAL_ASR_KIND.lock().unwrap().is_some()
        || MEETING_ASR_FALLBACK.load(std::sync::atomic::Ordering::Acquire);
    if local_active {
        if let Some(route) = resolve_local_asr_route() {
            return route;
        }
    }
    let m = meeting_settings_doc();
    let cloud = http::AsrConfig {
        url: meeting_setting_str(&m, "asrUrl", ""),
        key: meeting_setting_str(&m, "asrKey", ""),
        format: {
            let f = meeting_setting_str(&m, "asrFormat", "openai-audio");
            if f.is_empty() { "openai-audio".to_string() } else { f }
        },
        model: meeting_setting_str(&m, "asrModel", ""),
    };
    if cloud.url.trim().is_empty() {
        if let Some(route) = resolve_local_asr_route() {
            return route;
        }
    }
    AsrRoute::Cloud(cloud)
}

/// meetingRecordOn：启动 WASAPI 采集 + 切片管线 + ASR worker（已在录 → 幂等 ok）
fn flow_meeting_record_on() -> String {
    let phase = MEETING
        .lock()
        .unwrap()
        .as_ref()
        .map(|s| s.phase)
        .unwrap_or(meeting::Phase::Idle);
    if !meeting::can_start_recording_pipeline(phase) {
        return meeting_reply_action("recordOn", false, Some("仅进行中的会议可开录音"));
    }
    if MEETING_AUDIO.lock().unwrap().is_some() {
        return meeting_reply_action("recordOn", true, None); // 幂等
    }
    if MEETING_DIR.lock().unwrap().is_none() {
        return meeting_reply_action("recordOn", false, Some("会话目录缺失"));
    };
    let meeting_id = MEETING.lock().unwrap().as_ref().unwrap().id.clone();
    // 开麦时的会议计时秒（恢复续录的新切片时间轴锚点）
    let t0_anchor = MEETING
        .lock()
        .unwrap()
        .as_ref()
        .map(|s| s.elapsed_secs(meeting::now_unix()))
        .unwrap_or(0);
    let generation =
        MEETING_PIPELINE_GENERATION.fetch_add(1, std::sync::atomic::Ordering::AcqRel) + 1;
    let token = MeetingPipelineToken::new(generation);
    // ASR 切片队列 + worker（转写与录音解耦：停止录音后排空队列才 Finish）
    let (asr_tx, asr_rx) = std::sync::mpsc::channel::<AsrJob>();
    let asr_sender = PipelineSender::new(asr_tx);
    let asr_join = spawn_asr_worker(asr_rx, token.clone(), meeting_id.clone());
    // 采集事件管线（PCM → 切片 → 落盘 → 入队）
    let (ev_tx, ev_rx) = std::sync::mpsc::channel::<meeting_audio::CaptureEvent>();
    let pipeline_join = spawn_capture_pipeline(
        ev_rx,
        asr_sender.clone(),
        token.clone(),
        meeting_id.clone(),
        t0_anchor,
    );
    MEETING_PIPELINES.lock().unwrap().push(MeetingPipeline {
        meeting_id,
        token,
        asr_sender,
        pipeline_join: Some(pipeline_join),
        asr_join: Some(asr_join),
    });
    match meeting_audio::start_capture(ev_tx) {
        Ok(handle) => {
            *MEETING_AUDIO.lock().unwrap() = Some(handle);
            meeting_reply_action("recordOn", true, None)
        }
        Err(e) => {
            // 采集线程都没起来：取消并等待刚建的空管线退出。
            cancel_latest_pipeline_blocking();
            meeting_reply_action("recordOn", false, Some(&e))
        }
    }
}

/// meetingRecordOff：停采集（收尾短切片入队），队列由 worker 排空；未在录幂等 ok
fn flow_meeting_record_off() -> String {
    let handle = MEETING_AUDIO.lock().unwrap().take();
    if handle.is_none() {
        return meeting_reply_action("recordOff", true, None); // 幂等
    }
    handle.unwrap().stop();
    meeting_reply_action("recordOff", true, None)
}

/// meetingUpdateTranscript（M3 确认整理，设计 §1 Otter 对标）：按 seq 改说话人/文本
/// （失败占位段修正后 ok 置 true 摘除失败标记）→ meeting.json 落盘 → 回 actionResult
fn flow_meeting_update_transcript(seq: u32, speaker: &str, text: &str) -> String {
    let dir = MEETING_DIR.lock().unwrap().clone();
    let result = match dir {
        Some(d) => {
            let updated = {
                let guard = MEETING.lock().unwrap();
                let Some(current) = guard.as_ref() else {
                    return meeting_reply_action("updateTranscript", false, Some("无进行中的会议"));
                };
                let mut updated = current.clone();
                if !meeting::update_transcript(&mut updated, seq, speaker, text) {
                    return meeting_reply_action("updateTranscript", false, Some("转写段不存在"));
                }
                updated
            };
            if let Err(error) = meeting::save_session_atomic(&d, &updated) {
                Err(error)
            } else {
                {
                    let mut guard = MEETING.lock().unwrap();
                    if guard.as_ref().map(|s| s.id.as_str()) != Some(updated.id.as_str()) {
                        return meeting_reply_action(
                            "updateTranscript",
                            false,
                            Some("打开的会议已变化"),
                        );
                    }
                    *guard = Some(updated.clone());
                }
                sync_meeting_index(&d, &updated);
                if let Some(p) = updated.transcripts.iter().find(|p| p.seq == seq) {
                    meeting_push_event(
                        "transcript",
                        serde_json::json!({
                            "seq": p.seq, "speaker": p.speaker, "text": p.text,
                            "t0": p.t0, "t1": p.t1, "ok": p.ok,
                        }),
                    );
                }
                Ok(())
            }
        }
        None => Err("无进行中的会议".to_string()),
    };
    meeting_reply_action("updateTranscript", result.is_ok(), result.err().as_deref())
}

/// editor.meeting 子树 → LLM 配置（llmUrl/llmKey/llmModel；密钥仅进请求，不进日志）
fn meeting_llm_cfg() -> http::LlmConfig {
    let m = meeting_settings_doc();
    http::LlmConfig {
        url: meeting_setting_str(&m, "llmUrl", ""),
        key: meeting_setting_str(&m, "llmKey", ""),
        model: meeting_setting_str(&m, "llmModel", ""),
    }
}

static MEETING_SUMMARY_BUSY: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

fn flow_meeting_summarize(
    notes: &str,
    title: Option<String>,
    participants: Option<Vec<String>>,
) -> String {
    use std::sync::atomic::Ordering;
    if MEETING_SUMMARY_BUSY.swap(true, Ordering::AcqRel) {
        return meeting_reply_action("summarize", false, Some("纪要正在生成，请等待完成"));
    }
    let dir = MEETING_DIR.lock().unwrap().clone();
    let prepared = (|| {
        let dir = dir.ok_or("无进行中的会议")?;
        let mut guard = MEETING.lock().unwrap();
        let current = guard.as_mut().ok_or("无进行中的会议")?;
        let mut snapshot = current.clone();
        if let Some(title) = title {
            snapshot.title = title;
        }
        if let Some(participants) = participants {
            snapshot.participants = participants.into_iter().map(meeting::participant).collect();
        }
        meeting::save_notes(&dir, notes)?;
        meeting::save_session_atomic(&dir, &snapshot)?;
        *current = snapshot.clone();
        Ok::<_, String>((dir, snapshot))
    })();
    let (dir, session) = match prepared {
        Ok(pair) => pair,
        Err(e) => {
            MEETING_SUMMARY_BUSY.store(false, Ordering::Release);
            return meeting_reply_action("summarize", false, Some(&e));
        }
    };
    let prompt = meeting::minutes_prompt(&session, notes);
    let notes = notes.to_string();
    let cfg = meeting_llm_cfg();
    let spawned = std::thread::Builder::new()
        .name("meeting-llm".into())
        .spawn(move || {
            let result = http::llm_summarize(&cfg, &prompt).and_then(|body| {
                let markdown = meeting::complete_minutes(&session, &notes, &body);
                meeting::save_minutes(&dir, &markdown)?;
                Ok(markdown)
            });
            let path = dir.join("minutes.md").to_string_lossy().into_owned();
            let reply = match result {
                Ok(markdown) => bridge::outbound_meeting_summary_result(
                    &session.id,
                    Some(&markdown),
                    Some(&path),
                    None,
                ),
                Err(e) => {
                    bridge::outbound_meeting_summary_result(&session.id, None, None, Some(&e))
                }
            };
            post_to_ui(reply);
            MEETING_SUMMARY_BUSY.store(false, Ordering::Release);
        });
    if let Err(e) = spawned {
        MEETING_SUMMARY_BUSY.store(false, Ordering::Release);
        return meeting_reply_action("summarize", false, Some(&format!("无法启动纪要任务: {e}")));
    }
    meeting_reply_action("summarize", true, None)
}

/// 会议存储根迁移统一入口（存储迁移/便携切换共用）：先置空 MEETING_DB 释放
/// 源根 history.sqlite3 打开连接——Windows 下未关闭句柄会阻止源目录重命名/删除——
/// 再执行迁移。迁移后 MEETING_DB 保持 None，由调用方决定重开时机。
fn migrate_meeting_roots_releasing_db(
    sources: &[std::path::PathBuf],
    target: &std::path::Path,
) -> meeting::MigrationReport {
    *MEETING_DB.lock().unwrap() = None;
    meeting::migrate_meeting_roots(sources, target)
}

fn flow_meeting_storage_migrate() -> String {
    let Some(target) = meeting_storage_root() else {
        return bridge::outbound_meeting_storage_migrate_result(&meeting::MigrationReport {
            sources: vec![meeting::MigrationSourceResult {
                source: std::path::PathBuf::new(),
                copied: false,
                verified: false,
                deleted: false,
                error: Some("存储根不可用".into()),
            }],
        });
    };
    let default = settings::data_root().map(|root| root.join("meetings"));
    let sources = {
        let guard = SETTINGS.lock().unwrap();
        let mut paths: Vec<std::path::PathBuf> = guard
            .as_ref()
            .map(|s| {
                s.meeting_storage_history
                    .iter()
                    .map(std::path::PathBuf::from)
                    .collect()
            })
            .unwrap_or_default();
        if let Some(path) = default {
            paths.insert(0, path);
        }
        paths
            .into_iter()
            .filter(|path| {
                settings::storage_path_key(path) != settings::storage_path_key(&target)
            })
            .collect::<Vec<_>>()
    };
    let report = migrate_meeting_roots_releasing_db(&sources, &target);
    let mut rebuild_error = None;
    match db::DbStore::open(&target.join("history.sqlite3")) {
        Ok(store) => match store.rebuild_from_roots(&meeting_storage_roots()) {
            Ok(_) => *MEETING_DB.lock().unwrap() = Some(store),
            Err(error) => rebuild_error = Some(format!("SQLite 索引重建失败: {error}")),
        },
        Err(error) => rebuild_error = Some(format!("SQLite 索引打开失败: {error}")),
    }
    let mut report = report;
    if let Some(error) = rebuild_error {
        webhost::diag(&error);
        report.sources.push(meeting::MigrationSourceResult {
            source: target.clone(),
            copied: false,
            verified: false,
            deleted: false,
            error: Some(error),
        });
    }
    if let Some(settings) = SETTINGS.lock().unwrap().as_mut() {
        let failed: Vec<String> = report
            .sources
            .iter()
            .filter(|item| item.error.is_some() || !item.deleted)
            .filter(|item| item.source != target)
            .map(|item| item.source.to_string_lossy().into_owned())
            .collect();
        settings.meeting_storage_history.clear();
        settings::record_meeting_storage_paths(settings, failed.iter().map(String::as_str));
        settings::save(settings);
    }
    bridge::outbound_meeting_storage_migrate_result(&report)
}

/// meetingSearch（Task 7）：lexical → 宿主 FTS 全文检索；semantic → 能力未启用
/// 显式降级（不伪造向量结果）；hybrid → 按 lexical 执行并标 degraded（语义部分未启用）。
/// 回包统一形状 meetingSearchResult；索引库缺失/损坏时先尝试自动重建，仍失败则
/// degraded=true 交由前端既有本地扫描路径承接（400ms 回退与宿主回包由前端对账）。
fn flow_meeting_search(
    query: &str,
    mode: bridge::MeetingSearchMode,
    project: Option<String>,
    limit: Option<u32>,
) -> String {
    if mode == bridge::MeetingSearchMode::Semantic {
        return bridge::outbound_meeting_search_result(
            query,
            mode,
            &serde_json::json!([]),
            true,
            Some("CapabilityUnavailable: 语义检索未启用（无向量索引）"),
        );
    }
    let limit = limit.unwrap_or(50).clamp(1, 200) as usize;
    let filters = db::SearchFilters {
        project,
        created_from: None,
        created_to: None,
    };
    let degraded_note = if mode == bridge::MeetingSearchMode::Hybrid {
        Some("hybrid 语义部分未启用，已按 lexical 执行")
    } else {
        None
    };
    let search = || -> Result<Vec<db::SearchItem>, String> {
        MEETING_DB
            .lock()
            .unwrap()
            .as_ref()
            .ok_or_else(|| "会议索引库不可用".to_string())?
            .search_lexical(query, &filters, limit)
    };
    let items = match search() {
        Ok(items) => items,
        Err(first) => {
            // 检索失败 → 索引可能损坏：自动重建后重试一次；仍失败则显式降级
            webhost::diag(&format!("meeting search failed, rebuilding index: {first}"));
            if !ensure_meeting_db() {
                return bridge::outbound_meeting_search_result(
                    query,
                    mode,
                    &serde_json::json!([]),
                    true,
                    Some("会议索引库不可用，已降级本地检索"),
                );
            }
            let roots = meeting_storage_roots();
            if let Some(store) = MEETING_DB.lock().unwrap().as_ref() {
                if let Err(error) = store.rebuild_from_roots(&roots) {
                    webhost::diag(&format!("meeting db search-path rebuild failed: {error}"));
                }
            }
            match search() {
                Ok(items) => items,
                Err(error) => {
                    webhost::diag(&format!("meeting search failed after rebuild: {error}"));
                    return bridge::outbound_meeting_search_result(
                        query,
                        mode,
                        &serde_json::json!([]),
                        true,
                        Some("会议索引检索失败，已降级本地检索"),
                    );
                }
            }
        }
    };
    let items_json: Vec<serde_json::Value> = items
        .iter()
        .map(|item| {
            serde_json::json!({
                "meetingId": item.meeting_id, "project": item.project,
                "title": item.title, "kind": item.kind, "snippet": item.snippet,
                "createdAt": item.created_at, "t0": item.t0, "t1": item.t1,
                "dir": item.dir,
            })
        })
        .collect();
    bridge::outbound_meeting_search_result(
        query,
        mode,
        &serde_json::json!(items_json),
        degraded_note.is_some(),
        degraded_note,
    )
}

/// 会议历史列表（M4 后迭代）：全阶段会话按最新优先（含 done/cancelled 供查看/回放）。
/// **不做 FTS 全量重建**——索引是检索加速层（启动重建+增量 sync 维护），列表回包
/// 只依赖文件扫描；曾在此对 MEETING_DB 做 DROP/重建虚表（AppHang 根因：后台 list
/// 线程长持 DB 写锁，UI 线程 createDraft 的 sync_meeting_index 同步等锁成环）
fn flow_meeting_list() -> String {
    use serde_json::Value;
    let roots = meeting_storage_roots();
    let found = match meeting::find_sessions_in_roots(&roots, false) {
        Ok(found) => found,
        Err(error) => {
            webhost::diag(&format!("meeting multi-root list conflict: {error}"));
            Vec::new()
        }
    };
    // 增量对账索引（短写锁，逐会话 upsert；损坏由检索路径自愈重建）
    if let Some(store) = MEETING_DB.lock().unwrap().as_ref() {
        for (dir, s) in &found {
            if let Err(error) = store.sync_session(dir, s) {
                webhost::diag(&format!("meeting db incremental sync failed: {error}"));
            }
        }
    }
    let sessions: Vec<Value> = found.iter()
        .map(|(dir, s)| {
            serde_json::json!({
                "id": s.id, "phase": s.phase.as_str(), "title": s.title,
                "project": s.project, "startedUnix": s.started_unix,
                "endedUnix": s.ended_unix,
                "chunksDone": s.chunks_done, "chunksTotal": s.chunks_total,
                "participants": s.participants.iter().map(|p| serde_json::json!({"name":p.name,"organization":p.organization,"title":p.title,"contact":p.contact})).collect::<Vec<_>>(),
                "recordings": meeting_recordings(dir),
                "hasMinutes": dir.join("minutes.md").is_file(),
                "dir": dir.to_string_lossy(),
                "draft": s.phase == meeting::Phase::Draft, "createdAt": s.created_at,
            })
        })
        .collect();
    bridge::outbound_meeting_list_result(&serde_json::json!(sessions))
}

/// meetingOpen（历史进入/恢复）：载入会话 + 转写/笔记/纪要快照一次下发。
/// 已有活跃会话时拒绝（防列表误入第二会话挂起管线）；done/cancelled 可随时重进
fn flow_meeting_open(id: &str) -> String {
    use serde_json::Value;
    if MEETING
        .lock()
        .unwrap()
        .as_ref()
        .map(|s| s.phase.is_active())
        .unwrap_or(false)
    {
        return bridge::outbound_meeting_open_result(
            "",
            "",
            "",
            0,
            "",
            None,
            &serde_json::json!([]),
            &serde_json::json!([]),
            0,
            &serde_json::json!([]),
            Some("已有进行中的会议，请先结束或退出"),
        );
    }
    let roots = meeting_storage_roots();
    if roots.is_empty() {
        return bridge::outbound_meeting_open_result(
            "",
            "",
            "",
            0,
            "",
            None,
            &serde_json::json!([]),
            &serde_json::json!([]),
            0,
            &serde_json::json!([]),
            Some("存储根不可用"),
        );
    };
    let found = match meeting::find_session_by_id_in_roots(&roots, id) {
        Ok(found) => found,
        Err(error) => {
            return bridge::outbound_meeting_open_result(
                "",
                "",
                "",
                0,
                "",
                None,
                &serde_json::json!([]),
                &serde_json::json!([]),
                0,
                &serde_json::json!([]),
                Some(&error),
            );
        }
    };
    let Some((dir, mut s)) = found else {
        return bridge::outbound_meeting_open_result(
            "",
            "",
            "",
            0,
            "",
            None,
            &serde_json::json!([]),
            &serde_json::json!([]),
            0,
            &serde_json::json!([]),
            Some("会话不存在"),
        );
    };
    let seconds = s.elapsed_secs(s.ended_unix.unwrap_or_else(meeting::now_unix));
    let transcripts: Vec<Value> = s
        .transcripts
        .iter()
        .map(|p| {
            serde_json::json!({
                "seq": p.seq, "speaker": p.speaker, "text": p.text,
                "t0": p.t0, "t1": p.t1, "ok": p.ok,
            })
        })
        .collect();
    let notes = std::fs::read_to_string(dir.join("notes.md")).unwrap_or_default();
    let minutes = std::fs::read_to_string(dir.join("minutes.md")).ok();
    let recordings = meeting_recordings(&dir);
    // 未完结会话：未完成切片（chunk-NNN.wav 无对应 transcript 段）按 WAV 时长
    // 累计秒级时间窗重转入队；已结束会话不重转（历史查看语义）
    let mut jobs: Vec<AsrJob> = Vec::new();
    if s.phase.is_active() {
        let mut t0: i64 = 0;
        let mut max_seq: u32 = 0;
        if let Ok(entries) = std::fs::read_dir(&dir) {
            let mut wavs: Vec<(u32, std::path::PathBuf)> = entries
                .flatten()
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    meeting::parse_chunk_seq(&name).map(|seq| (seq, e.path()))
                })
                .collect();
            wavs.sort_unstable_by_key(|(seq, _)| *seq);
            for (seq, path) in wavs {
                max_seq = max_seq.max(seq);
                let done = s.transcripts.iter().any(|p| p.seq == seq);
                let dur = std::fs::read(&path)
                    .ok()
                    .and_then(|bytes| meeting::wav_duration_ms(&bytes))
                    .unwrap_or(0);
                let dur_secs = dur / 1000; // wav_duration_ms 为毫秒；时间窗用秒
                if !done {
                    jobs.push(AsrJob {
                        path: path.to_string_lossy().into_owned(),
                        seq,
                        t0,
                        t1: t0 + dur_secs,
                    });
                }
                t0 += dur_secs;
            }
        }
        s.chunk_seq = max_seq;
    }
    let _ = meeting::save_session_atomic(&dir, &s);
    *MEETING.lock().unwrap() = Some(s);
    *MEETING_DIR.lock().unwrap() = Some(dir.clone());
    if !jobs.is_empty() {
        let pending = jobs.len() as u32;
        let meeting_id = MEETING.lock().unwrap().as_ref().unwrap().id.clone();
        let generation =
            MEETING_PIPELINE_GENERATION.fetch_add(1, std::sync::atomic::Ordering::AcqRel) + 1;
        let token = MeetingPipelineToken::new(generation);
        let (asr_tx, asr_rx) = std::sync::mpsc::channel::<AsrJob>();
        let asr_sender = PipelineSender::new(asr_tx);
        let asr_join = spawn_asr_worker(asr_rx, token.clone(), meeting_id.clone());
        MEETING_PIPELINES.lock().unwrap().push(MeetingPipeline {
            meeting_id,
            token,
            asr_sender: asr_sender.clone(),
            pipeline_join: None,
            asr_join: Some(asr_join),
        });
        MEETING_ASR_PENDING.fetch_add(pending, std::sync::atomic::Ordering::AcqRel);
        for job in jobs {
            let _ = asr_sender.send(job);
        }
        close_sender_for_asr_only(&asr_sender);
    }
    meeting_push_event(
        "stateChanged",
        serde_json::json!({ "state": MEETING.lock().unwrap().as_ref().map(|s| s.phase.as_str()).unwrap_or("idle") }),
    );
    // 单次取锁快照再序列化：std Mutex 不可重入，若在同一实参列表里多次
    // MEETING.lock()，首个 guard 会存活到整条语句结束 → 第二次 lock 自锁死
    // （P0：meetingOpen 永不回包、工作台打不开，且 MEETING 被长期占用拖垮后续操作）
    let (phase, participants, created_at) = {
        let guard = MEETING.lock().unwrap();
        match guard.as_ref() {
            Some(s) => (
                s.phase.as_str().to_string(),
                s.participants
                    .iter()
                    .map(|p| {
                        serde_json::json!({"name":p.name,"organization":p.organization,"title":p.title,"contact":p.contact})
                    })
                    .collect::<Vec<_>>(),
                s.created_at,
            ),
            None => ("idle".to_string(), Vec::new(), 0),
        }
    };
    bridge::outbound_meeting_open_result(
        id,
        &dir.to_string_lossy(),
        &phase,
        seconds,
        &notes,
        minutes.as_deref(),
        &serde_json::json!(transcripts),
        &serde_json::json!(participants),
        created_at,
        &serde_json::json!(recordings),
        None,
    )
}

/// meetingRename（用户需求：主题 → 会话文件夹名）：消毒 + 同层冲突去重，
/// 活跃会话亦可改名（切片/落盘均经 MEETING_DIR 动态取目录，无悬垂句柄窗口）；
/// 无会话拒绝。改名后 meeting.json 随目录迁移，事件通知前端对账路径
fn flow_meeting_rename(title: &str) -> String {
    let dir = MEETING_DIR.lock().unwrap().clone();
    let Some(dir) = dir else {
        return meeting_reply_action("rename", false, Some("无打开的会议"));
    };
    let parent = match dir.parent() {
        Some(p) => p.to_path_buf(),
        None => return meeting_reply_action("rename", false, Some("会话目录异常")),
    };
    let current = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let Some(target) = meeting::rename_target(&current, title, &|n: &str| parent.join(n).exists())
    else {
        return meeting_reply_action("rename", true, None); // 空标题/同名：无需改名，幂等 ok
    };
    match std::fs::rename(&dir, parent.join(&target)) {
        Ok(()) => {
            let new_dir = parent.join(&target);
            *MEETING_DIR.lock().unwrap() = Some(new_dir.clone());
            let persist_error = {
                let guard = MEETING.lock().unwrap();
                guard.as_ref().and_then(|s| {
                    let result = meeting::save_session_atomic(&new_dir, s).err();
                    if result.is_none() {
                        if let Some(store) = MEETING_DB.lock().unwrap().as_ref() {
                            if let Err(error) = store.update_session_path(&s.id, &new_dir) {
                                webhost::diag(&format!("meeting db rename sync failed: {error}"));
                            }
                        }
                    }
                    result
                })
            };
            match persist_error {
                Some(error) => meeting_reply_action("rename", false, Some(&error)),
                None => meeting_reply_action("rename", true, None),
            }
        }
        Err(e) => meeting_reply_action("rename", false, Some(&format!("重命名失败: {e}"))),
    }
}

/// editor.meeting.local 子树（本地 ASR：whisper.cpp server 子进程方案——零新增
/// crate、低配 CPU 可跑 tiny/base 量化模型；仅会议模式期间驻留）。
/// enabled 缺省 true（内置引擎随安装包分发后开箱即用；显式 false = 用户关闭走云端）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LocalAsrKind {
    Whisper,
    Sherpa,
}

impl LocalAsrKind {
    /// 设置值 → 引擎类型（缺省/非法 = whisper，兼容旧配置零感知）
    fn from_setting(value: &str) -> Self {
        match value {
            "sherpa" => LocalAsrKind::Sherpa,
            _ => LocalAsrKind::Whisper,
        }
    }

    fn as_str(&self) -> &'static str {
        match self {
            LocalAsrKind::Whisper => "whisper",
            LocalAsrKind::Sherpa => "sherpa",
        }
    }
}

struct MeetingLocalAsrCfg {
    enabled: bool,
    engine: LocalAsrKind,
    /// sherpa 识别模型档位（仅 engine=sherpa 时生效）
    sherpa_model: crate::meeting_asr_local::SherpaModelKind,
    /// qwen3-asr 热词（逗号分隔；空 = 不启用）
    hotwords: String,
    exe: String,
    model: String,
    port: u16,
}

fn meeting_local_asr_cfg() -> MeetingLocalAsrCfg {
    let m = meeting_settings_doc();
    let local = m.get("local").cloned().unwrap_or(serde_json::json!({}));
    let enabled = local
        .get("enabled")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(true);
    let engine = local
        .get("engine")
        .and_then(serde_json::Value::as_str)
        .map(LocalAsrKind::from_setting)
        .unwrap_or(LocalAsrKind::Whisper);
    let sherpa_model = local
        .get("modelType")
        .and_then(serde_json::Value::as_str)
        .map(crate::meeting_asr_local::SherpaModelKind::from_setting)
        .unwrap_or(crate::meeting_asr_local::SherpaModelKind::SenseVoice);
    let hotwords = local
        .get("hotwords")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_string();
    let exe = local
        .get("exe")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_string();
    let model = local
        .get("model")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_string();
    let port = local
        .get("port")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(18930)
        .min(65535) as u16;
    MeetingLocalAsrCfg {
        enabled,
        engine,
        sherpa_model,
        hotwords,
        exe,
        model,
        port,
    }
}

/// 参会人档案 → JSON 数组（前端 MeetingProfilePayload 镜像）；库不可用 = 空数组
fn meeting_profiles_json() -> serde_json::Value {
    serde_json::Value::Array(
        MEETING_CONFIG_DB
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|store| store.profiles_list().ok())
            .unwrap_or_default()
            .into_iter()
            .map(|p| {
                serde_json::json!({
                    "name": p.name,
                    "organization": p.organization,
                    "title": p.title,
                    "contact": p.contact,
                })
            })
            .collect(),
    )
}

fn flow_meeting_settings_get() -> String {
    bridge::outbound_meeting_settings_result(&meeting_settings_doc())
}

/// meetingSettingsSet：白名单清洗 + 浅合并 → 缓存 + 配置库 → 广播全量 → 受理回包。
/// 广播先于回包入 post_to_ui 队列（前端以广播为准更新 store）
fn flow_meeting_settings_set(patch: &serde_json::Value) -> String {
    let next = merge_meeting_settings(&meeting_settings_doc(), patch);
    let persisted = persist_meeting_settings(next.clone());
    post_to_ui(bridge::outbound_meeting_settings_result(&next));
    if persisted {
        meeting_reply_action("settingsSet", true, None)
    } else {
        meeting_reply_action("settingsSet", false, Some("设置已生效但落库失败（重启后可能丢失）"))
    }
}

fn flow_meeting_profiles_get() -> String {
    bridge::outbound_meeting_profiles_result(&meeting_profiles_json())
}

/// 参会人档案 upsert（按名唯一）；成功后广播全量（列表页/编辑处实时对账）
fn flow_meeting_profile_save(name: &str, organization: &str, title: &str, contact: &str) -> String {
    let Some((name, organization, title, contact)) =
        sanitize_profile_fields(name, organization, title, contact)
    else {
        return meeting_reply_action("profileSave", false, Some("姓名不能为空"));
    };
    if !ensure_meeting_config_db() {
        return meeting_reply_action("profileSave", false, Some("参会人档案库不可用"));
    }
    let saved = MEETING_CONFIG_DB
        .lock()
        .unwrap()
        .as_ref()
        .map(|store| store.profile_upsert(&name, &organization, &title, &contact).is_ok())
        .unwrap_or(false);
    if !saved {
        return meeting_reply_action("profileSave", false, Some("参会人档案写入失败"));
    }
    post_to_ui(bridge::outbound_meeting_profiles_result(&meeting_profiles_json()));
    meeting_reply_action("profileSave", true, None)
}

fn flow_meeting_profile_delete(name: &str) -> String {
    if !ensure_meeting_config_db() {
        return meeting_reply_action("profileDelete", false, Some("参会人档案库不可用"));
    }
    let deleted = MEETING_CONFIG_DB
        .lock()
        .unwrap()
        .as_ref()
        .map(|store| store.profile_delete(name).unwrap_or(false))
        .unwrap_or(false);
    if deleted {
        post_to_ui(bridge::outbound_meeting_profiles_result(&meeting_profiles_json()));
        meeting_reply_action("profileDelete", true, None)
    } else {
        meeting_reply_action("profileDelete", false, Some("档案不存在"))
    }
}

/// 内置引擎是否随包就绪：候选目录（exe 同目录 > 仓库 assets 回退，与
/// resolve_local_asr 同一解析）按当前引擎 kind 探测——whisper 查
/// asr\whisper\whisper-server.exe；sherpa 查 asr\sherpa\{sherpa-onnx-offline.exe,
/// model.int8.onnx}。设置面板「引擎状态」行据此显示 运行中/已就绪/未找到
fn bundled_asr_present(
    kind: LocalAsrKind,
    sherpa_model: crate::meeting_asr_local::SherpaModelKind,
) -> bool {
    local_asr_base_dirs(settings::exe_dir().as_deref()).iter().any(|base| {
        let dir = base.join("asr").join(match kind {
            LocalAsrKind::Whisper => "whisper",
            LocalAsrKind::Sherpa => "sherpa",
        });
        match kind {
            LocalAsrKind::Whisper => dir.join("whisper-server.exe").is_file(),
            LocalAsrKind::Sherpa => {
                use crate::meeting_asr_local::SherpaModelKind;
                if !dir.join("sherpa-onnx-offline.exe").is_file() {
                    return false;
                }
                match sherpa_model {
                    SherpaModelKind::SenseVoice => {
                        find_sherpa_model_in_dir(&dir).is_some()
                            && dir.join("tokens.txt").is_file()
                    }
                    SherpaModelKind::FireRedCtc => {
                        let m = dir.join("fire-red");
                        find_sherpa_model_in_dir(&m).is_some() && m.join("tokens.txt").is_file()
                    }
                    SherpaModelKind::Qwen3Asr => find_sherpa_qwen3(&dir.join("qwen3-asr")).is_some(),
                }
            }
        }
    })
}

/// sherpa-onnx 模型定位（纯目录约定，供 resolve 与状态探测共用）：
/// 扁平 model.int8.onnx（prepare-asr 落盘布局）> sherpa 根与一层子目录内的
/// *.int8.onnx（排序取首，容忍用户解压出发行包子目录的布局）；tokens.txt
/// 与模型同目录约定
fn find_sherpa_model_in_dir(dir: &std::path::Path) -> Option<std::path::PathBuf> {
    let flat = dir.join("model.int8.onnx");
    if flat.is_file() {
        return Some(flat);
    }
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            // 一层子目录（发行包解压布局，目录名任意）：进目录找模型文件
            let inner = std::fs::read_dir(&path).ok().and_then(|rd| {
                rd.flatten()
                    .map(|e| e.path())
                    .find(|p| {
                        p.is_file()
                            && p.file_name()
                                .map(|n| n.to_string_lossy().ends_with(".int8.onnx"))
                                .unwrap_or(false)
                    })
            });
            if let Some(inner) = inner {
                candidates.push(inner);
            }
        } else if path.is_file()
            && path
                .file_name()
                .map(|n| n.to_string_lossy().ends_with(".int8.onnx"))
                .unwrap_or(false)
        {
            candidates.push(path);
        }
    }
    candidates.sort();
    candidates.into_iter().next()
}

/// 本地 ASR 引擎候选基目录（按序查找 <base>\asr\whisper）：
/// exe 同目录（安装包分发布局 {app}\asr\whisper）优先；回退仓库
/// assets\asr\whisper（prepare-asr.ps1 下载缓存）——开发构建 exe 在
/// target\release，exe 同目录没有引擎，缺此回退时未配云端将永远不启动本地转写
/// （真机暴露：识别失败「ASR 未配置」，diag: no usable engine, cloud not configured）
/// 解析优先级（resolve_local_asr）：手填路径 > 候选目录逐个查 > 无；手填路径
/// 失效继续尝试候选（升级安装后旧绝对路径失效不致整体不可用）；模型取
/// ggml-base-q5_1.bin，缺失回退目录内首个 ggml-*.bin（用户换档零配置）
fn local_asr_base_dirs(exe_dir: Option<&std::path::Path>) -> Vec<std::path::PathBuf> {
    let mut dirs = Vec::new();
    if let Some(base) = exe_dir {
        dirs.push(base.to_path_buf());
    }
    let repo = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets");
    if !dirs.contains(&repo) {
        dirs.push(repo);
    }
    dirs
}

/// 本地 ASR 引擎解析结果（kind 分派转写通道；sherpa 档位细节见 sherpa_model）
struct LocalAsrEngine {
    kind: LocalAsrKind,
    exe: std::path::PathBuf,
    port: u16,
    /// whisper: ggml bin；sense-voice/fire-red: onnx；qwen3: encoder.onnx
    model: std::path::PathBuf,
    /// sense-voice/fire-red: tokens.txt；qwen3: tokenizer 目录
    tokens: Option<std::path::PathBuf>,
    /// qwen3: decoder.int8.onnx
    decoder: Option<std::path::PathBuf>,
    /// qwen3: conv_frontend.onnx
    conv_frontend: Option<std::path::PathBuf>,
    /// sherpa 档位（engine=whisper 时 None）
    sherpa_model: Option<crate::meeting_asr_local::SherpaModelKind>,
}

fn resolve_local_asr(
    enabled: bool,
    kind: LocalAsrKind,
    sherpa_model: crate::meeting_asr_local::SherpaModelKind,
    manual_exe: &str,
    manual_model: &str,
    base_dirs: &[std::path::PathBuf],
    port: u16,
) -> Option<LocalAsrEngine> {
    if !enabled {
        return None;
    }
    // 手填路径优先：两者齐全且存在即采纳；失效继续查随包候选（升级安装后
    // 旧绝对路径失效不致整体不可用）。sherpa 手填语义：model = 主模型
    // （sense-voice/fire-red 的 onnx / qwen3 的 encoder），decoder/conv_frontend/
    // tokenizer(或 tokens.txt) 从 model 同目录解析
    if !manual_exe.is_empty() && !manual_model.is_empty() {
        let exe = std::path::PathBuf::from(manual_exe);
        let model = std::path::PathBuf::from(manual_model);
        if exe.is_file() && model.is_file() {
            let engine = match kind {
                LocalAsrKind::Whisper => LocalAsrEngine {
                    kind,
                    exe,
                    port,
                    model,
                    tokens: None,
                    decoder: None,
                    conv_frontend: None,
                    sherpa_model: None,
                },
                LocalAsrKind::Sherpa => {
                    resolve_sherpa_model_files(sherpa_model, &model).map(
                        |(tokens, decoder, conv_frontend)| LocalAsrEngine {
                            kind,
                            exe,
                            port,
                            model,
                            tokens,
                            decoder,
                            conv_frontend,
                            sherpa_model: Some(sherpa_model),
                        },
                    )?
                }
            };
            return Some(engine);
        }
    }
    for base in base_dirs {
        let dir = base.join("asr").join(match kind {
            LocalAsrKind::Whisper => "whisper",
            LocalAsrKind::Sherpa => "sherpa",
        });
        let exe = dir.join(match kind {
            LocalAsrKind::Whisper => "whisper-server.exe",
            LocalAsrKind::Sherpa => "sherpa-onnx-offline.exe",
        });
        if !exe.is_file() {
            continue;
        }
        let engine = match kind {
            LocalAsrKind::Whisper => {
                let Some(model) = find_whisper_model(&dir) else { continue };
                LocalAsrEngine {
                    kind,
                    exe,
                    port,
                    model,
                    tokens: None,
                    decoder: None,
                    conv_frontend: None,
                    sherpa_model: None,
                }
            }
            LocalAsrKind::Sherpa => {
                // 档位目录约定：sense-voice 根（历史布局），fire-red-ctc/qwen3-asr
                // 各自子目录（模型同名易混淆，不做跨档位回退）
                let model_dir = match sherpa_model {
                    crate::meeting_asr_local::SherpaModelKind::SenseVoice => dir.clone(),
                    crate::meeting_asr_local::SherpaModelKind::FireRedCtc => dir.join("fire-red"),
                    crate::meeting_asr_local::SherpaModelKind::Qwen3Asr => dir.join("qwen3-asr"),
                };
                let (model, tokens, decoder, conv_frontend) = match sherpa_model {
                    crate::meeting_asr_local::SherpaModelKind::SenseVoice => {
                        let model = find_sherpa_model_in_dir(&model_dir)?;
                        let tokens = find_sherpa_tokens(&model, &exe)?;
                        (model, Some(tokens), None, None)
                    }
                    crate::meeting_asr_local::SherpaModelKind::FireRedCtc => {
                        let model = find_sherpa_model_in_dir(&model_dir)?;
                        let tokens = model_dir.join("tokens.txt");
                        if !tokens.is_file() {
                            continue;
                        }
                        (model, Some(tokens), None, None)
                    }
                    crate::meeting_asr_local::SherpaModelKind::Qwen3Asr => {
                        let (encoder, tokens, decoder, conv) =
                            find_sherpa_qwen3(&model_dir)?;
                        (encoder, Some(tokens), Some(decoder), Some(conv))
                    }
                };
                LocalAsrEngine {
                    kind,
                    exe,
                    port,
                    model,
                    tokens,
                    decoder,
                    conv_frontend,
                    sherpa_model: Some(sherpa_model),
                }
            }
        };
        return Some(engine);
    }
    None
}

/// qwen3-asr 组件解析：encoder/decoder/conv_frontend onnx + tokenizer 目录，
/// 全部在位才算可用（任一缺失 = 该候选不可用，查下一候选）
fn find_sherpa_qwen3(
    dir: &std::path::Path,
) -> Option<(
    std::path::PathBuf,
    std::path::PathBuf,
    std::path::PathBuf,
    std::path::PathBuf,
)> {
    let encoder = [dir.join("encoder.int8.onnx"), dir.join("encoder.onnx")]
        .into_iter()
        .find(|p| p.is_file())?;
    let decoder = [dir.join("decoder.int8.onnx"), dir.join("decoder.onnx")]
        .into_iter()
        .find(|p| p.is_file())?;
    let conv = dir.join("conv_frontend.onnx");
    if !conv.is_file() {
        return None;
    }
    let tokenizer = dir.join("tokenizer");
    if !tokenizer.is_dir() {
        return None;
    }
    Some((encoder, tokenizer, decoder, conv))
}

/// sherpa 手填 model 路径时的辅助文件解析（与 model 同目录约定）
fn resolve_sherpa_model_files(
    sherpa_model: crate::meeting_asr_local::SherpaModelKind,
    model: &std::path::Path,
) -> Option<(
    Option<std::path::PathBuf>,
    Option<std::path::PathBuf>,
    Option<std::path::PathBuf>,
)> {
    let parent = model.parent()?;
    match sherpa_model {
        crate::meeting_asr_local::SherpaModelKind::Qwen3Asr => {
            let tokenizer = parent.join("tokenizer");
            if !tokenizer.is_dir() {
                return None;
            }
            let decoder = [parent.join("decoder.int8.onnx"), parent.join("decoder.onnx")]
                .into_iter()
                .find(|p| p.is_file())?;
            let conv = parent.join("conv_frontend.onnx");
            conv.is_file().then_some((Some(tokenizer), Some(decoder), Some(conv)))
        }
        _ => {
            let tokens = parent.join("tokens.txt");
            tokens.is_file().then_some((Some(tokens), None, None))
        }
    }
}

/// whisper.cpp 模型：ggml-base-q5_1.bin 优先，缺失回退目录内首个 ggml-*.bin
///（用户换档零配置）
fn find_whisper_model(dir: &std::path::Path) -> Option<std::path::PathBuf> {
    let preferred = dir.join("ggml-base-q5_1.bin");
    if preferred.is_file() {
        return Some(preferred);
    }
    let mut bins: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .map(|n| {
                    let n = n.to_string_lossy();
                    n.starts_with("ggml-") && n.ends_with(".bin")
                })
                .unwrap_or(false)
        })
        .collect();
    bins.sort();
    bins.into_iter().next()
}

/// sherpa-onnx 词表定位：模型同目录 tokens.txt > exe 同目录
fn find_sherpa_tokens(
    model: &std::path::Path,
    exe: &std::path::Path,
) -> Option<std::path::PathBuf> {
    if let Some(parent) = model.parent() {
        let t = parent.join("tokens.txt");
        if t.is_file() {
            return Some(t);
        }
    }
    let t = exe.parent()?.join("tokens.txt");
    t.is_file().then_some(t)
}

/// 内置引擎就绪探测（仅诊断）：server 监听即 TCP 可连（模型加载完成后才 listen），
/// 探测结果只落 diag，不阻塞会议模式、不影响转写重试链（首切片 ≥30s 到达，余量充足）
fn spawn_local_asr_probe(port: u16) {
    let _ = std::thread::Builder::new()
        .name("asr-probe".into())
        .spawn(move || {
            let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
            for _ in 0..40 {
                if std::net::TcpStream::connect_timeout(
                    &addr,
                    std::time::Duration::from_millis(500),
                )
                .is_ok()
                {
                    webhost::diag(&format!("meeting: local ASR ready on 127.0.0.1:{port}"));
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
            webhost::diag(&format!("meeting: local ASR not ready after 20s (port {port})"));
        });
}

/// meetingModeOn：激活本地 ASR（用户确认语义：配置了在线 ASR 就不启动
/// 本地——在线失败才提醒并切本地；未配在线且引擎可用即激活备用）。
/// whisper = spawn 常驻子进程；sherpa = 引擎解析成功即置激活位（按片调
/// CLI 无常驻进程，无 probe）
fn flow_meeting_mode_on() -> String {
    // 新会话模式开启：清除上一会话的在线失败回退位与本地引擎激活位
    MEETING_ASR_FALLBACK.store(false, std::sync::atomic::Ordering::Release);
    *MEETING_LOCAL_ASR_KIND.lock().unwrap() = None;
    if !meeting_asr_cfg_online_configured() {
        let cfg = meeting_local_asr_cfg();
        let base_dirs = local_asr_base_dirs(settings::exe_dir().as_deref());
        match resolve_local_asr(
            cfg.enabled,
            cfg.engine,
            cfg.sherpa_model,
            &cfg.exe,
            &cfg.model,
            &base_dirs,
            cfg.port,
        )
        {
            None => {
                webhost::diag("meeting: local ASR on but no usable engine (manual paths missing / bundle absent), cloud not configured");
                return meeting_reply_action("modeOn", true, None);
            }
            Some(engine) => match engine.kind {
                LocalAsrKind::Whisper => {
                    return spawn_local_asr_child(&engine.exe, &engine.model, engine.port);
                }
                LocalAsrKind::Sherpa => {
                    *MEETING_LOCAL_ASR_KIND.lock().unwrap() = Some(LocalAsrKind::Sherpa);
                    webhost::diag(&format!(
                        "meeting: local ASR (sherpa-onnx) ready exe={} model={} (per-chunk CLI, no daemon)",
                        engine.exe.display(),
                        engine.model.display()
                    ));
                    return meeting_reply_action("modeOn", true, None);
                }
            },
        }
    }
    webhost::diag("meeting: cloud ASR configured, local engine not started (fallback on demand)");
    meeting_reply_action("modeOn", true, None)
}

/// 在线 ASR 是否已配置（地址非空即视为配置）
fn meeting_asr_cfg_online_configured() -> bool {
    !meeting_setting_str(&meeting_settings_doc(), "asrUrl", "")
        .trim()
        .is_empty()
}

/// 拉起 whisper.cpp 本地子进程（spawn+登记+就绪探测+diag；modeOn 与在线失败
/// 回退共用）。成功置本地激活位，失败不置位
fn spawn_whisper_child(
    exe_path: &std::path::Path,
    model_path: &std::path::Path,
    port: u16,
) -> bool {
    use std::os::windows::process::CommandExt;
    match std::process::Command::new(exe_path)
        .args([
            "-m",
            &model_path.to_string_lossy(),
            // 自动检测语言：默认 en 会把中文语音按英文解码（真机冒烟实证）
            "-l",
            "auto",
            "--host",
            "127.0.0.1",
            "--port",
            &port.to_string(),
        ])
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW：后台驻留不弹控制台
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        Ok(c) => {
            *MEETING_LOCAL_ASR.lock().unwrap() = Some(c);
            *MEETING_LOCAL_ASR_KIND.lock().unwrap() = Some(LocalAsrKind::Whisper);
            webhost::diag(&format!(
                "meeting: local ASR spawned port={port} model={} lang=auto",
                model_path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
            ));
            spawn_local_asr_probe(port);
            true
        }
        Err(e) => {
            webhost::diag(&format!("meeting: local ASR spawn failed: {e}"));
            false
        }
    }
}

/// modeOn 路径的 spawn 包装（保持既有受理回包形状：失败带原因）
fn spawn_local_asr_child(
    exe_path: &std::path::Path,
    model_path: &std::path::Path,
    port: u16,
) -> String {
    {
        if MEETING_LOCAL_ASR.lock().unwrap().is_some() {
            return meeting_reply_action("modeOn", true, None); // 幂等
        }
    }
    if spawn_whisper_child(exe_path, model_path, port) {
        meeting_reply_action("modeOn", true, None)
    } else {
        meeting_reply_action("modeOn", false, Some("本地转写进程启动失败（详见 diag 日志）"))
    }
}

/// meetingModeOff：结束本地 ASR（清激活位 + 结束 whisper 子进程；幂等；
/// 退出会议模式/应用收尾共用）
fn flow_meeting_mode_off() -> String {
    *MEETING_LOCAL_ASR_KIND.lock().unwrap() = None;
    if let Some(mut child) = MEETING_LOCAL_ASR.lock().unwrap().take() {
        let _ = child.kill();
        let _ = child.wait();
    }
    meeting_reply_action("modeOff", true, None)
}

/// meetingArchive：未完结会话直接落 cancelled（数据/目录保留），不载入不重转
fn flow_meeting_archive(id: &str) -> String {
    let roots = meeting_storage_roots();
    if roots.is_empty() {
        return meeting_reply_action("archive", false, Some("存储根不可用"));
    }
    let found = match meeting::find_session_by_id_in_roots(&roots, id) {
        Ok(found) => found,
        Err(error) => return meeting_reply_action("archive", false, Some(&error)),
    };
    let Some((dir, mut s)) = found else {
        return meeting_reply_action("archive", false, Some("会话不存在或已结束"));
    };
    let disposition = {
        let guard = MEETING.lock().unwrap();
        match meeting::archive_disposition(guard.as_ref(), &s) {
            Ok(value) => value,
            Err(error) => return meeting_reply_action("archive", false, Some(&error)),
        }
    };
    // Current pipeline ownership is removed first. Cancellation happens before taking the
    // persistence boundary; workers already waiting there will wake, re-check, and exit.
    let pipelines = if disposition == meeting::ArchiveDisposition::Current {
        take_meeting_pipelines(Some(id))
    } else {
        Vec::new()
    };
    let tokens: Vec<_> = pipelines
        .iter()
        .map(|pipeline| pipeline.token.clone())
        .collect();
    let mut archive_error = None;
    archive_commit(&MEETING_PERSIST, &tokens, || {
        if disposition == meeting::ArchiveDisposition::Current {
            match meeting::load_session(&dir) {
                Ok(latest) => s = latest,
                Err(error) => {
                    archive_error = Some(error);
                    return;
                }
            }
        }
        s.phase = meeting::Phase::Cancelled;
        s.ended_unix = Some(meeting::now_unix());
        if let Err(error) = meeting::save_session_atomic(&dir, &s) {
            archive_error = Some(error);
            return;
        }
        if disposition == meeting::ArchiveDisposition::Current {
            *MEETING.lock().unwrap() = Some(s.clone());
            *MEETING_DIR.lock().unwrap() = Some(dir.clone());
        }
        // Keep file, SQLite, and memory publication in the same serialized commit.
        sync_meeting_index(&dir, &s);
        if disposition == meeting::ArchiveDisposition::Current {
            meeting_push_event(
                "stateChanged",
                serde_json::json!({"state":"cancelled","meetingId":id}),
            );
        }
    });
    if disposition == meeting::ArchiveDisposition::Current {
        let capture = MEETING_AUDIO.lock().unwrap().take();
        reap_pipelines_async(capture, pipelines);
    }
    match archive_error {
        Some(error) => meeting_reply_action("archive", false, Some(&error)),
        None => meeting_reply_action("archive", true, None),
    }
}

/// meetingReveal（M4）：资源管理器定位会话产物。name 仅认纯文件名（无分隔符），
/// 解析后二次校验仍位于会话目录内（防符号链接/相对路径逃逸），文件须已存在
fn flow_meeting_reveal(name: &str) -> String {
    if name.is_empty() || name.contains('\\') || name.contains('/') || name.contains("..") {
        return meeting_reply_action("reveal", false, Some("非法文件名"));
    }
    let Some(dir) = MEETING_DIR.lock().unwrap().clone() else {
        return meeting_reply_action("reveal", false, Some("无进行中的会议"));
    };
    let dir_canon = match std::fs::canonicalize(&dir) {
        Ok(p) => p,
        Err(e) => {
            return meeting_reply_action("reveal", false, Some(&format!("会话目录不可解析: {e}")));
        }
    };
    let path = dir_canon.join(name);
    match std::fs::canonicalize(&path) {
        Ok(p) if p.parent() == Some(dir_canon.as_path()) && p.is_file() => {
            crate::ffi::reveal_in_explorer(&path.to_string_lossy());
            meeting_reply_action("reveal", true, None)
        }
        _ => meeting_reply_action("reveal", false, Some("文件不存在或越出会话目录")),
    }
}

/// 完整录音合并并发门控（同一会话同时只跑一个合并线程；回包提示等待）
static MEETING_AUDIO_MERGE_BUSY: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// meetingAudioMerge（会议详情「总录音回放」）：合并当前会话全部切片为
/// recording-full.wav。IO 型（读全部切片 + 写盘），后台线程执行（UI 线程只渲染
/// 约定）；MEETING_DIR/MEETING 只取快照即放锁，合并期间不持锁（与 M5 自锁教训同源）。
fn flow_meeting_audio_merge() -> String {
    let snapshot: Option<(std::path::PathBuf, String)> = {
        let dir_guard = MEETING_DIR.lock().unwrap();
        let sess_guard = MEETING.lock().unwrap();
        match (dir_guard.as_ref(), sess_guard.as_ref()) {
            (Some(dir), Some(s)) => Some((dir.clone(), s.id.clone())),
            _ => None,
        }
    };
    let Some((dir, meeting_id)) = snapshot else {
        return bridge::outbound_meeting_audio_merge_result("", Some("无打开的会议"));
    };
    if MEETING_AUDIO_MERGE_BUSY.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return bridge::outbound_meeting_audio_merge_result(&meeting_id, Some("正在合并录音，请稍候"));
    }
    let reply = match meeting::merge_full_recording(&dir) {
        Ok(_) => bridge::outbound_meeting_audio_merge_result(&meeting_id, None),
        Err(e) => bridge::outbound_meeting_audio_merge_result(
            &meeting_id,
            Some(&format!("录音合并失败: {e}")),
        ),
    };
    MEETING_AUDIO_MERGE_BUSY.store(false, std::sync::atomic::Ordering::SeqCst);
    reply
}

/// 采集事件管线线程：PCM → 切片器（静音对齐 30~60s）→ chunk-NNN.wav 落盘 → 入 ASR 队列。
/// t0_anchor = 开麦时的会议计时秒：切片时间轴接续全局 elapsed（恢复会话续录时
/// 新片区间不与崩溃前段落重叠，从 0 重计会产出 dupe 时间段）
fn spawn_capture_pipeline(
    ev_rx: std::sync::mpsc::Receiver<meeting_audio::CaptureEvent>,
    asr_tx: PipelineSender<AsrJob>,
    token: MeetingPipelineToken,
    meeting_id: String,
    t0_anchor: i64,
) -> std::thread::JoinHandle<()> {
    std::thread::Builder::new()
        .name("meeting-pipeline".into())
        .spawn(move || {
            let mut chunker = meeting::PcmChunker::with_start_secs(t0_anchor);
            let mut exit = CapturePipelineExit::CaptureDisconnected;
            // 麦克风音量条（P7-M6）：250ms 窗聚合 RMS → audioLevel 事件。
            // 静音不重发（上次已静音且本次仍静音跳过），采集断流 UI 立现平线可察
            let mut last_level_emit = std::time::Instant::now();
            let mut last_level_positive = false;
            for ev in ev_rx {
                match ev {
                    meeting_audio::CaptureEvent::Pcm(samples) => {
                        let level = (meeting::rms(&samples) / 3000.0).min(1.0);
                        if last_level_emit.elapsed() >= std::time::Duration::from_millis(250)
                            && (level > 0.005 || last_level_positive)
                        {
                            last_level_emit = std::time::Instant::now();
                            last_level_positive = level > 0.005;
                            meeting_push_event(
                                "audioLevel",
                                serde_json::json!({
                                    "level": (level * 1000.0).round() / 1000.0
                                }),
                            );
                        }
                        // feed 一次至多产出一片；余量续存 → 空喂至尽
                        let mut rest = &samples[..];
                        loop {
                            match chunker.feed(rest) {
                                Some(chunk) => write_chunk(chunk, &asr_tx, &token, &meeting_id),
                                None => break,
                            }
                            rest = &[];
                        }
                    }
                    meeting_audio::CaptureEvent::DeviceLost(msg) => {
                        handle_device_lost(&msg, &token, &meeting_id);
                        exit = CapturePipelineExit::DeviceLost;
                        break;
                    }
                    meeting_audio::CaptureEvent::Ended => {
                        exit = CapturePipelineExit::Ended;
                        break;
                    }
                }
            }
            // 停止录音/收尾：不足一片的余量也产出（短录音亦有转写机会）
            if let Some(chunk) = chunker.flush() {
                write_chunk(chunk, &asr_tx, &token, &meeting_id);
            }
            close_sender_for_capture_exit(exit, &asr_tx);
        })
        .expect("管线线程启动失败")
}

/// 切片落盘 + 会话账目（chunks_total/chunk_seq）+ chunkDone 事件 + 入 ASR 队列。
/// 目录每片现取 MEETING_DIR——主题重命名目录后新片直落新路径（无悬垂句柄）
fn write_chunk(
    chunk: meeting::ChunkOut,
    asr_tx: &PipelineSender<AsrJob>,
    token: &MeetingPipelineToken,
    meeting_id: &str,
) {
    let Some(_persist) = pipeline_commit_guard(&MEETING_PERSIST, token) else {
        return;
    };
    let Some(dir) = MEETING_DIR.lock().unwrap().clone() else {
        return;
    };
    let (idx, updated, t0, t1) = {
        let g = MEETING.lock().unwrap();
        let Some(current) = g.as_ref() else { return };
        if current.id != meeting_id || current.phase == meeting::Phase::Cancelled {
            return;
        }
        let mut updated = current.clone();
        updated.chunk_seq += 1;
        updated.chunks_total += 1;
        (updated.chunk_seq, updated, chunk.t0, chunk.t1)
    };
    let name = meeting::chunk_name(idx);
    let pcm: Vec<u8> = chunk.samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    let path = dir.join(&name);
    if let Err(e) = std::fs::write(&path, meeting::build_wav(&pcm)) {
        meeting_push_event(
            "error",
            serde_json::json!({ "error": format!("切片写盘失败: {e}") }),
        );
        return;
    }
    if let Err(e) = meeting::save_session_atomic(&dir, &updated) {
        meeting_push_event("error", serde_json::json!({ "error": e }));
        return;
    }
    {
        let mut g = MEETING.lock().unwrap();
        let Some(current) = g.as_ref() else { return };
        if current.id != updated.id || current.chunk_seq + 1 != updated.chunk_seq {
            meeting_push_event(
                "error",
                serde_json::json!({ "error": "切片状态已变化，停止提交" }),
            );
            return;
        }
        *g = Some(updated.clone());
    }
    // meeting.json is authoritative; index failure is diagnostic-only.
    sync_meeting_index(&dir, &updated);
    meeting_push_event(
        "chunkDone",
        serde_json::json!({ "seq": idx, "name": name, "t0": t0, "t1": t1 }),
    );
    MEETING_ASR_PENDING.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    let job = AsrJob {
        path: path.to_string_lossy().into_owned(),
        seq: idx,
        t0,
        t1,
    };
    if asr_tx.send(job).is_err() {
        // 队列已关（停止会议竞态）：账目回退，避免 Stopping 判定悬挂
        MEETING_ASR_PENDING.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
    }
}

/// 设备丢失（拔麦克风，设计 §7）：录音中 → 状态机转 paused + error 事件，设备恢复后手动继续
fn handle_device_lost(msg: &str, token: &MeetingPipelineToken, meeting_id: &str) {
    let Some(_persist) = pipeline_commit_guard(&MEETING_PERSIST, token) else {
        return;
    };
    let now = meeting::now_unix();
    let paused = match MEETING.lock().unwrap().as_mut() {
        Some(s) if s.id == meeting_id && s.phase == meeting::Phase::Recording => {
            match meeting::advance(s, meeting::MeetingEv::Pause, now) {
                meeting::MeetingOut::StateChanged(p) => Some(p),
                meeting::MeetingOut::Error(_) => None,
            }
        }
        _ => None,
    };
    if let Some(p) = paused {
        let dir = MEETING_DIR.lock().unwrap().clone();
        let session = MEETING.lock().unwrap().clone();
        if let (Some(dir), Some(s)) = (dir, session) {
            let _ = meeting::save_session_atomic(&dir, &s);
        }
        meeting_push_event("stateChanged", serde_json::json!({ "state": p.as_str() }));
    }
    *MEETING_AUDIO.lock().unwrap() = None; // 采集线程已随 Ended 退出
    meeting_push_event("error", serde_json::json!({ "error": msg }));
}

fn finish_meeting_pipeline(token: &MeetingPipelineToken, meeting_id: &str) {
    let Some(_persist) = pipeline_commit_guard(&MEETING_PERSIST, token) else {
        return;
    };
    if !MEETING
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|s| s.id == meeting_id && s.phase == meeting::Phase::Stopping)
    {
        return;
    }
    finish_meeting_now();
}

/// ASR worker 线程：切片逐个转写（失败重试 2 次 → 标记失败段落），队列排空且
/// 会话处于 stopping 时触发 Finish（设计 §2：转写收尾后转 done）
fn spawn_asr_worker(
    rx: std::sync::mpsc::Receiver<AsrJob>,
    token: MeetingPipelineToken,
    meeting_id: String,
) -> std::thread::JoinHandle<()> {
    std::thread::Builder::new()
        .name("meeting-asr".into())
        .spawn(move || {
            for job in rx {
                if !token.allows(token.generation) {
                    MEETING_ASR_PENDING.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
                    continue;
                }
                // 每任务重读路由：在线失败回退（MEETING_ASR_FALLBACK 置位/本地
                // 引擎激活）后，后续切片立即走本地引擎，无需重启会话
                let route = meeting_asr_route();
                let text = transcribe_with_retry(&route, &job.path);
                // 在线配置 + 三次全败 → 提醒用户并切本地引擎重转本切片（一次性）
                if text.is_err() && matches!(route, AsrRoute::Cloud(_)) {
                    if try_fallback_to_local(&job, &token, &meeting_id) {
                        MEETING_ASR_PENDING.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
                        continue;
                    }
                }
                finalize_chunk(&job, text, &token, &meeting_id);
                MEETING_ASR_PENDING.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
            }
            // 队列排空：stopping → 转写收尾完成 → done；同样受归档提交边界保护。
            finish_meeting_pipeline(&token, &meeting_id);
        })
        .expect("ASR 线程启动失败")
}

/// 在线 ASR 三次全败后的本地回退（worker 线程调用）：
/// 解析本地引擎 → 置回退位 → whisper spawn 子进程 / sherpa 置激活位（按片 CLI
/// 无常驻进程）→ 提醒事件 → 重转当前切片。
/// 本地引擎不可用/本地已激活（自身故障，不回环）返回 false
fn try_fallback_to_local(
    job: &AsrJob,
    token: &MeetingPipelineToken,
    meeting_id: &str,
) -> bool {
    use std::sync::atomic::Ordering;
    if MEETING_LOCAL_ASR_KIND.lock().unwrap().is_some() {
        return false; // 本地已激活却全败：本地引擎自身故障，不回环
    }
    let cfg = meeting_local_asr_cfg();
    let base_dirs = local_asr_base_dirs(settings::exe_dir().as_deref());
    let Some(engine) =
        resolve_local_asr(
            cfg.enabled,
            cfg.engine,
            cfg.sherpa_model,
            &cfg.exe,
            &cfg.model,
            &base_dirs,
            cfg.port,
        )
    else {
        webhost::diag("meeting: cloud ASR failed but no local engine available");
        return false;
    };
    let route = match engine.kind {
        LocalAsrKind::Whisper => {
            if !spawn_whisper_child(&engine.exe, &engine.model, engine.port) {
                return false;
            }
            AsrRoute::LocalWhisper { port: engine.port }
        }
        LocalAsrKind::Sherpa => {
            *MEETING_LOCAL_ASR_KIND.lock().unwrap() = Some(LocalAsrKind::Sherpa);
            webhost::diag(&format!(
                "meeting: local ASR (sherpa-onnx) activated via fallback model={}",
                engine.model.display()
            ));
            AsrRoute::LocalSherpa {
                exe: engine.exe.clone(),
                paths: meeting_asr_route_paths(&engine),
                hotwords: cfg.hotwords,
            }
        }
    };
    MEETING_ASR_FALLBACK.store(true, Ordering::Release);
    webhost::diag("meeting: cloud ASR failed, switching to local engine for this session");
    meeting_push_event(
        "asrFallback",
        serde_json::json!({
            "message": "在线语音转写失败（额度或网络），已切换到本地引擎继续转写"
        }),
    );
    // 当前切片立即按本地路由重转（whisper 就绪探测只落 diag；转写重试链有 3 次余量）
    let text = transcribe_with_retry(&route, &job.path);
    finalize_chunk(job, text, token, meeting_id);
    true
}

/// 单切片转写：共 3 次尝试（首次 + 重试 2 次，设计 §7），间隔 500ms 退避
fn transcribe_with_retry(route: &AsrRoute, path: &str) -> Result<String, String> {
    let mut last_err = String::new();
    for attempt in 0..3 {
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
        match transcribe_once(route, path) {
            Ok(text) => return Ok(text),
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

fn transcribe_once(route: &AsrRoute, path: &str) -> Result<String, String> {
    match route {
        AsrRoute::Cloud(cfg) => transcribe_http(cfg, path),
        AsrRoute::LocalWhisper { port } => {
            transcribe_http(&whisper_local_asr_config(*port), path)
        }
        AsrRoute::LocalSherpa { exe, paths, hotwords } => {
            sherpa_transcribe(exe, paths, hotwords, path)
        }
    }
}

/// HTTP 通道转写（云端 openai-audio / 本地 whisper-cpp 共用）
fn transcribe_http(cfg: &http::AsrConfig, path: &str) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("读取切片失败: {e}"))?;
    let name = std::path::Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "chunk.wav".to_string());
    http::asr_transcribe(cfg, &bytes, &name)
}

/// sherpa-onnx 按切片转写：spawn sherpa-onnx-offline.exe（CREATE_NO_WINDOW，
/// stdout 收 JSON、stderr 收诊断）→ 120s 超时守卫 → stdout 解析。
/// stdout/stderr 各起读线程 drain（先读后等）：CLI 单行 JSON 可超管道缓冲，
/// 等 wait 再读会互卡死锁；stderr 是字节流（含 GBK 路径回显）必须 lossy 读，
/// read_to_string 会因非 UTF-8 失败丢光诊断。
/// **路径 ASCII 约束（真机冒烟实证）**：sherpa-onnx CLI 按 UTF-8 解释 argv 路径，
/// CRT 给的是 ANSI（GBK）字节——中文目录报 "does not exist"。故 WAV 非 ASCII
/// 时先复制到 ASCII 临时目录；模型各路径取 8.3 短路径（恒 ASCII，卷禁用 8.3
/// 则显式报错）。CLI 直接读 WAV 不经内存中转
fn sherpa_transcribe(
    exe: &std::path::Path,
    paths: &crate::meeting_asr_local::SherpaModelPaths,
    hotwords: &str,
    wav_path: &str,
) -> Result<String, String> {
    use std::io::Read;
    use std::os::windows::process::CommandExt;
    use std::process::Stdio;
    // 全部模型路径过 ASCII 安全化（短路径优先，卷禁 8.3 时报错走重试链）
    let mut safe = paths.clone();
    for (src, dst) in [
        (&paths.model, &mut safe.model),
        (&paths.tokens, &mut safe.tokens),
        (&paths.encoder, &mut safe.encoder),
        (&paths.decoder, &mut safe.decoder),
        (&paths.conv_frontend, &mut safe.conv_frontend),
    ] {
        if src.is_empty() {
            continue;
        }
        *dst = to_ascii_safe_path(std::path::Path::new(src))?
            .to_string_lossy()
            .into_owned();
    }
    // WAV：ASCII 直接用；否则复制到 ASCII 暂存目录（切片 ≤4.6MB，代价可忽略）
    let wav_src = std::path::Path::new(wav_path);
    let (wav_arg, staged_wav) = if wav_src.to_string_lossy().is_ascii() {
        (wav_src.to_path_buf(), None)
    } else {
        let staging = ascii_staging_dir(exe)?;
        let dst = staging.join(format!(
            "chunk-{}-{}.wav",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::copy(wav_src, &dst).map_err(|e| format!("切片暂存复制失败: {e}"))?;
        (dst.clone(), Some(dst))
    };
    let args = meeting_asr_local::sherpa_args(&safe, &wav_arg.to_string_lossy(), hotwords);
    let mut child = std::process::Command::new(exe)
        .args(&args)
        .creation_flags(0x0800_0000)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("本地引擎启动失败: {e}"))?;
    let Some(stdout_pipe) = child.stdout.take() else {
        return Err("本地引擎 stdout 管道不可用".to_string());
    };
    let stdout_reader = std::thread::Builder::new()
        .name("sherpa-stdout".into())
        .spawn(move || {
            let mut raw = Vec::new();
            let mut pipe = stdout_pipe;
            let _ = pipe.read_to_end(&mut raw);
            String::from_utf8_lossy(&raw).into_owned()
        })
        .map_err(|e| format!("stdout 读线程启动失败: {e}"))?;
    let Some(stderr_pipe) = child.stderr.take() else {
        return Err("本地引擎 stderr 管道不可用".to_string());
    };
    let stderr_reader = std::thread::Builder::new()
        .name("sherpa-stderr".into())
        .spawn(move || {
            let mut raw = Vec::new();
            let mut pipe = stderr_pipe;
            let _ = pipe.read_to_end(&mut raw);
            // stderr 回显含 GBK 编码路径（CLI ANSI argv），必须 lossy 否则丢诊断
            String::from_utf8_lossy(&raw).into_owned()
        })
        .map_err(|e| format!("stderr 读线程启动失败: {e}"))?;
    // 超时守卫：CPU 繁忙时单片推理可能明显慢于 RTF 名义值，卡死则杀进程报错重试
    const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_st)) => break,
            Ok(None) => {
                if start.elapsed() > TIMEOUT {
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Err(e) => return Err(format!("本地引擎等待失败: {e}")),
        }
    }
    let stdout = stdout_reader.join().unwrap_or_default();
    let stderr_tail: String = stderr_reader
        .join()
        .unwrap_or_default()
        .lines()
        .last()
        .unwrap_or_default()
        .chars()
        .take(300)
        .collect();
    let code = child.try_wait().ok().flatten().and_then(|st| st.code());
    // 暂存副本用完即弃（成功失败都清；失败时 err 信息里已带 CLI 回显路径）
    if let Some(staged) = &staged_wav {
        let _ = std::fs::remove_file(staged);
    }
    if stdout.trim().is_empty() {
        webhost::diag(&format!(
            "meeting: sherpa CLI no stdout (code={code:?}) stderr_tail={stderr_tail}"
        ));
        return Err(format!(
            "本地引擎无输出（退出码 {code:?}）{}",
            if stderr_tail.is_empty() { String::new() } else { format!(" {stderr_tail}") }
        ));
    }
    match meeting_asr_local::parse_sherpa_stdout(&stdout) {
        Some(r) => Ok(r.text),
        None => {
            webhost::diag(&format!(
                "meeting: sherpa CLI unparseable stdout (code={code:?}): {}",
                stdout.chars().take(300).collect::<String>()
            ));
            Err("本地引擎输出解析失败".to_string())
        }
    }
}

/// 路径 ASCII 安全化（sherpa-onnx CLI 按 UTF-8 解释 ANSI argv 的兜底）：
/// 已 ASCII 原样返回；否则取 8.3 短路径（短名恒 ASCII）——卷禁用 8.3 时
/// GetShortPathNameW 返回原路径，显式报错给重试链落占位段
fn to_ascii_safe_path(p: &std::path::Path) -> Result<std::path::PathBuf, String> {
    let s = p.to_string_lossy();
    if s.is_ascii() {
        return Ok(p.to_path_buf());
    }
    use windows_sys::Win32::Storage::FileSystem::GetShortPathNameW;
    let wide: Vec<u16> = s.encode_utf16().chain(std::iter::once(0)).collect();
    let need = unsafe { GetShortPathNameW(wide.as_ptr(), std::ptr::null_mut(), 0) };
    if need == 0 {
        return Err(format!("路径取 8.3 短名失败（sherpa CLI 要求 ASCII 路径）：{s}"));
    }
    let mut out = vec![0u16; need as usize];
    let got = unsafe { GetShortPathNameW(wide.as_ptr(), out.as_mut_ptr(), need) };
    if got == 0 {
        return Err(format!("路径取 8.3 短名失败（sherpa CLI 要求 ASCII 路径）：{s}"));
    }
    let short = String::from_utf16_lossy(&out[..got as usize]);
    if short.is_ascii() {
        Ok(std::path::PathBuf::from(short))
    } else {
        Err(format!("路径无法 ASCII 化（sherpa CLI 要求 ASCII 路径）：{s}"))
    }
}

/// sherpa WAV 暂存目录：首个可创建且纯 ASCII 的候选（用户 TEMP > 引擎同目录 >
/// ProgramData）——中文用户名/中文安装路径下 %TEMP% 也可能非 ASCII，逐候选回退
fn ascii_staging_dir(exe: &std::path::Path) -> Result<std::path::PathBuf, String> {
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if let Some(t) = std::env::var_os("TEMP") {
        candidates.push(std::path::PathBuf::from(&t).join("crabpad-sherpa"));
    }
    if let Some(parent) = exe.parent() {
        candidates.push(parent.to_path_buf());
    }
    candidates.push(std::path::PathBuf::from(r"C:\ProgramData\CrabPad\tmp"));
    for c in candidates {
        if !c.to_string_lossy().is_ascii() {
            continue;
        }
        if std::fs::create_dir_all(&c).is_ok() {
            return Ok(c);
        }
    }
    Err("无可用 ASCII 暂存目录（sherpa CLI 要求 ASCII 路径）".to_string())
}

/// 转写结果落会话（transcripts 追加 + chunks_done + lastTranscript + transcript 事件；
/// 失败段落 ok=false 保留占位，M3 确认整理可手动重转）
fn finalize_chunk(
    job: &AsrJob,
    result: Result<String, String>,
    token: &MeetingPipelineToken,
    meeting_id: &str,
) {
    let Some(_persist) = pipeline_commit_guard(&MEETING_PERSIST, token) else {
        return;
    };
    // 目录现取 MEETING_DIR（主题重命名后落新路径）
    let Some(dir) = MEETING_DIR.lock().unwrap().clone() else {
        return;
    };
    let (seq, t0, t1) = (job.seq, job.t0, job.t1);
    let (speaker, text, ok) = match result {
        Ok(t) => (String::new(), t, true),
        Err(e) => (String::new(), e, false),
    };
    let display = if ok {
        text.clone()
    } else {
        format!("识别失败：{text}")
    };
    let updated = {
        let g = MEETING.lock().unwrap();
        let Some(current) = g.as_ref() else { return };
        if current.id != meeting_id || current.phase == meeting::Phase::Cancelled {
            return;
        }
        let mut updated = current.clone();
        updated.chunks_done += 1;
        updated.transcripts.push(meeting::TranscriptPara {
            seq,
            speaker: speaker.clone(),
            text: display.clone(),
            t0,
            t1,
            ok,
        });
        if ok {
            updated.last_transcript = Some(display.clone());
        }
        updated
    };
    if let Err(e) = meeting::save_session_atomic(&dir, &updated) {
        meeting_push_event("error", serde_json::json!({ "error": e }));
        return;
    }
    {
        let mut g = MEETING.lock().unwrap();
        if g.as_ref().map(|s| s.id.as_str()) != Some(updated.id.as_str()) {
            return;
        }
        *g = Some(updated.clone());
    }
    // meeting.json is authoritative; index failure is diagnostic-only.
    sync_meeting_index(&dir, &updated);
    meeting_push_event(
        "transcript",
        serde_json::json!({
            "seq": seq, "speaker": speaker, "text": display,
            "t0": t0, "t1": t1, "ok": ok,
        }),
    );
}

/// 关闭时保存窗口几何（还原态矩形 + 最大化标志）与设置
unsafe fn save_settings_on_close(hwnd: HWND) {
    let mut wp: WINDOWPLACEMENT = std::mem::zeroed();
    wp.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
    let geom = if GetWindowPlacement(hwnd, &mut wp) != 0 {
        let r = wp.rcNormalPosition;
        Some(settings::WindowGeom {
            x: r.left,
            y: r.top,
            w: r.right - r.left,
            h: r.bottom - r.top,
            maximized: IsZoomed(hwnd) != 0,
        })
    } else {
        None
    };
    if let Some(s) = SETTINGS.lock().unwrap().as_mut() {
        if let Some(g) = geom {
            s.window = Some(g);
        }
        settings::save(s);
    }
    // 本地 ASR 子进程随宿主退出（正常路径经 meetingModeOff，此处兜底杀进程）
    if let Some(mut child) = MEETING_LOCAL_ASR.lock().unwrap().take() {
        let _ = child.kill();
        let _ = child.wait();
    }
}

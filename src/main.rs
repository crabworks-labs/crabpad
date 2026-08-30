//! CrabPad Web 化宿主壳 —— Rust 只负责窗口外壳，UI 全部由 WebView2 渲染。
//! P0：静态测试页 + 桥协议验证（规格 docs/superpowers/specs/2026-08-28-crabpad-web-rewrite-design.md）。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![allow(unsafe_op_in_unsafe_fn)]

mod ffi;
mod lang;
mod assets;
mod webview2;
mod bridge;
mod host;
mod settings;
mod session;
mod backup;
mod cache;
mod find;

use std::ffi::c_void;

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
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
/// 本次启动实际使用的 WebView2 UDF（cacheInfo.restartNeeded 与设置期望值比对用）
static STARTUP_UDF: std::sync::Mutex<Option<std::path::PathBuf>> = std::sync::Mutex::new(None);
/// WebView2 是否就绪：false 期间 WM_PAINT 自绘「启动中」占位（壳先行，消除窗口白屏）
static WEBVIEW_READY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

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
            // WebView2 子窗口覆盖客户区；宿主仅响应边缘缩放（非最大化时四周 5px）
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
            apply_webview_bounds(hwnd);
            0
        }
        WM_PAINT => {
            // 壳先行启动画面：WebView2 孵化期（约 1-2 秒）原生绘制「正在启动」，
            // 消除窗口出现到前端 Splash 之间的白屏；就绪后 WebView2 子窗口覆盖客户区，
            // 本分支不再触发。ValidateRect 快速确认避免重复 WM_PAINT 洪泛。
            if !WEBVIEW_READY.load(std::sync::atomic::Ordering::Acquire) {
                paint_splash(hwnd);
            }
            ValidateRect(hwnd, std::ptr::null());
            0
        }
        WM_DESTROY => {
            save_settings_on_close(hwnd);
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

/// 启动占位绘制：浅灰底（与 chrome 基色一致）+ 居中「CrabPad」标识与「正在启动…」
unsafe fn paint_splash(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let hdc = BeginPaint(hwnd, &mut ps);
    if hdc.is_null() {
        return;
    }
    let (w, h) = client_size(hwnd);
    // 背景刷（与 WNDCLASSW hbrBackground 同色，避免色差闪变）
    let brush = CreateSolidBrush(0x00F5F5F7);
    let rc_bg = RECT { left: 0, top: 0, right: w, bottom: h };
    FillRect(hdc, &rc_bg, brush);
    DeleteObject(brush as _);
    // 文字色：主字 --text / 次字 --text2（与前端 CSS 变量对齐）
    let title: Vec<u16> = "CrabPad"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let hint: Vec<u16> = "正在启动，请稍候…"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let old_mode = SetBkMode(hdc, TRANSPARENT as i32);
    // 标题：28pt 半粗（近似前端 Splash 样式）；CreateFontW 契约见 windows-sys Gdi::CreateFontW
    let font_big = CreateFontW(
        -(28 * 96 / 72),
        0, 0, 0,
        FW_SEMIBOLD as i32,
        0, 0, 0,
        DEFAULT_CHARSET as u32,
        OUT_DEFAULT_PRECIS as u32,
        CLIP_DEFAULT_PRECIS as u32,
        CLEARTYPE_QUALITY as u32,
        (DEFAULT_PITCH | FF_DONTCARE) as u32,
        w!("Segoe UI"),
    );
    let font_small = CreateFontW(
        -(13 * 96 / 72),
        0, 0, 0,
        FW_NORMAL as i32,
        0, 0, 0,
        DEFAULT_CHARSET as u32,
        OUT_DEFAULT_PRECIS as u32,
        CLIP_DEFAULT_PRECIS as u32,
        CLEARTYPE_QUALITY as u32,
        (DEFAULT_PITCH | FF_DONTCARE) as u32,
        w!("Segoe UI"),
    );
    // 主标识（深色 0x1d1d1f）
    let old_text = SetTextColor(hdc, 0x001F1D1D);
    let old_font = SelectObject(hdc, font_big as _);
    let mut rc_t = RECT { left: 0, top: h / 2 - 76, right: w, bottom: h / 2 - 20 };
    DrawTextW(hdc, title.as_ptr(), -1, &mut rc_t, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
    // 提示（次色 0x86868b）
    SetTextColor(hdc, 0x008B8686);
    SelectObject(hdc, font_small as _);
    let mut rc_h = RECT { left: 0, top: h / 2 + 14, right: w, bottom: h / 2 + 44 };
    DrawTextW(hdc, hint.as_ptr(), -1, &mut rc_h, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
    // 还原 GDI 状态
    SelectObject(hdc, old_font);
    SetTextColor(hdc, old_text);
    SetBkMode(hdc, old_mode);
    DeleteObject(font_big as _);
    DeleteObject(font_small as _);
    let _ = EndPaint(hwnd, &ps);
}

/// 读取主窗口句柄（0 = 窗口尚未创建；与写入侧 Release/Acquire 配对同步）
fn main_hwnd() -> HWND {
    MAIN_HWND.load(std::sync::atomic::Ordering::Acquire) as HWND
}

/// WebView2 边界：非最大化时四边内缩 5px 露出宿主缩放边框；最大化铺满
unsafe fn apply_webview_bounds(hwnd: HWND) {
    webview2::with_instance(|wv| {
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

fn main() {
    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        // WebView2 官方要求：CreateCoreWebView2EnvironmentWithOptions 之前，调用线程须完成
        // STA COM 初始化（ICoreWebView2Environment 单线程且依赖 COM 组件；缺失会导致环境
        // 创建失败，文档示例即 CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED)）。
        // S_OK/S_FALSE 均可接受；异常模式由 WebView2 自身错误码暴露，不在此重复判断。
        let cohr = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        webview2::diag(&format!("main: CoInitializeEx hr=0x{cohr:08X}"));

        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: LoadIconW(hinst, 1 as *const u16), // assets/crabpad.rc：资源 ID 1
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: CreateSolidBrush(0x00F5F5F7),
            lpszMenuName: std::ptr::null(),
            lpszClassName: w!("CrabPad"),
        };
        RegisterClassW(&wc);

        // 设置加载：窗口几何恢复（无记录→默认位置与 P0 固定初始尺寸）
        let mut cfg = settings::load();
        // 计划中的缓存清理（P3 Task 7）：必须在 WebView2 创建前执行（Runtime 持锁后无法删）；
        // 清完即复位标记落盘——后续即使异常退出也不重复清理
        if cfg.cache.clean_on_exit {
            if let Some(udf) = settings::active_udf(&cfg) {
                cache::clean_contents(&udf);
            }
            cfg.cache.clean_on_exit = false;
            settings::save(&cfg);
        }
        let geom = cfg.window;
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

        // WebView2 创建失败：runtime 缺失给引导，其余给错误码
        // --dev-ui：导航 Vite dev server（cd ui && npm run dev 后 cargo run -- --dev-ui）
        let dev = std::env::args().any(|a| a == "--dev-ui");
        let target = if dev {
            webview2::NavTarget::Dev("http://localhost:5173/")
        } else {
            webview2::NavTarget::Embedded
        };
        // --shot [path]：P3 Task 8 回归截图模式——创建窗口/WebView 后固定延迟 3s
        // 等首帧渲染（未接 NavigationCompleted 回调，工具场景可接受的简化），
        // 截 PNG 后自动退出；path 缺省 %TEMP%\crabpad-shot.png
        let shot_path = shot_target();
        // UDF 解析（P3 Task 7）：便携 Data\WebView2 > 自定义 cache.udfPath > %LOCALAPPDATA% 默认
        let Some(udf) = settings::active_udf(&cfg) else {
            let wmsg: Vec<u16> = "无法确定用户数据目录（LOCALAPPDATA 环境缺失）。"
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            MessageBoxW(hwnd, wmsg.as_ptr(), w!("CrabPad"), MB_ICONERROR);
            return;
        };
        *STARTUP_UDF.lock().unwrap() = Some(udf.clone());
        if let Err(e) = webview2::create(hwnd, target, udf) {
            let msg = match &e {
                webview2::Wv2Error::NoRuntime => {
                    "未检测到 WebView2 Runtime。\n\nCrabPad 需要 Microsoft Edge WebView2 Evergreen 运行时。\n下载安装后重试：\nhttps://developer.microsoft.com/microsoft-edge/webview2/".to_string()
                }
                other => format!("WebView2 初始化失败：{other}"),
            };
            let wmsg: Vec<u16> = msg.encode_utf16().chain(std::iter::once(0)).collect();
            MessageBoxW(hwnd, wmsg.as_ptr(), w!("CrabPad"), MB_ICONERROR);
            return;
        }
        apply_webview_bounds(hwnd);
        // 壳先行收尾：WebView2 已覆盖客户区，停用原生启动占位（此后 WM_PAINT 直通）
        WEBVIEW_READY.store(true, std::sync::atomic::Ordering::Release);
        *SETTINGS.lock().unwrap() = Some(cfg); // WebView2 就绪后设置才生效（失败路径不落盘）

        // 桥消息分发（UI 线程回调）
        webview2::set_message_sink(|raw| {
            let Ok(msg) = bridge::parse_inbound(raw) else { return }; // 白名单外忽略
            match bridge::handle(msg) {
                bridge::HostAction::Init => {
                    webview2::with_instance(|wv| {
                        wv.post_json(&bridge::outbound_init());
                        // 会话恢复紧随 init 下发（null = 无会话，前端不必等待恢复）
                        let s = session::load();
                        wv.post_json(&bridge::outbound_session_restore(s.as_ref()));
                        // 崩溃备份检测（P3 Task 5）：正常退出已清空备份目录，
                        // 有残留 .bak 且新于原文件 = 上次异常退出 → 通知前端横幅
                        let cands = backup::list_recoverable();
                        if !cands.is_empty() {
                            wv.post_json(&bridge::outbound_recovery_candidates(&cands));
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
                    webview2::with_instance(|wv| wv.post_json(&bridge::outbound_echo_reply(&t)));
                }
                bridge::HostAction::FileOpen(path) => {
                    let reply = flow_open(path.as_deref());
                    webview2::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::FileSave { path, text, encoding } => {
                    let reply = flow_save(&path, &text, encoding.as_deref());
                    webview2::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::FileSaveAs { text, encoding } => {
                    let reply = flow_save_as(&text, encoding.as_deref());
                    webview2::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::SettingsGet => {
                    let reply = match SETTINGS.lock().unwrap().as_ref() {
                        Some(s) => bridge::outbound_settings_loaded(&s.editor),
                        None => bridge::outbound_settings_loaded(&serde_json::json!({})),
                    };
                    webview2::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::SettingsPut(editor) => {
                    if let Some(s) = SETTINGS.lock().unwrap().as_mut() {
                        s.editor = editor;
                        settings::save(s);
                    }
                }
                bridge::HostAction::RecentFiles => {
                    let reply = match SETTINGS.lock().unwrap().as_ref() {
                        Some(s) => bridge::outbound_recent_files(&s.recent),
                        None => bridge::outbound_recent_files(&[]),
                    };
                    webview2::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::SessionSave { tabs, active } => {
                    // 前端定时 tick / 退出前触发；落盘失败静默（下一 tick 重试，退出路径不阻断）
                    session::save(&serde_json::json!({ "tabs": tabs, "active": active }));
                }
                bridge::HostAction::FormatText { format, action, text } => {
                    let reply = flow_format(&format, &action, &text);
                    webview2::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::ReadImage(path) => {
                    let reply = flow_read_image(&path);
                    webview2::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::ImagePaste { data_base64, md_path } => {
                    let reply = flow_image_paste(&data_base64, md_path.as_deref());
                    webview2::with_instance(|wv| wv.post_json(&reply));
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
                    webview2::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::ClearBackups => {
                    backup::clear_all();
                }
                bridge::HostAction::ReadLines { path, encoding, start_line, count } => {
                    let reply = match host::read_lines(
                        &path,
                        encoding.as_deref(),
                        start_line.max(1) as u64,
                        count.max(1) as u64,
                    ) {
                        Ok(w) => bridge::outbound_lines_read(
                            &path, w.start_line, w.count, w.total_lines, &w.text,
                        ),
                        Err(e) => bridge::outbound_file_io_error("readLines", &e),
                    };
                    webview2::with_instance(|wv| wv.post_json(&reply));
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
                    webview2::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::SearchFile { path, encoding, conditions } => {
                    let reply = match host::search_file(&path, encoding.as_deref(), &conditions) {
                        Ok((hits, truncated)) => {
                            bridge::outbound_search_result(&path, &hits, truncated)
                        }
                        Err(e) => bridge::outbound_file_io_error("search", &e),
                    };
                    webview2::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::CacheInfo => {
                    let reply = flow_cache_info();
                    webview2::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::CacheSetUdf(path) => {
                    let reply = flow_cache_set_udf(&path);
                    webview2::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::CacheBrowse => {
                    let picked =
                        host::prompt_pick_folder().map(|p| p.to_string_lossy().into_owned());
                    let reply = bridge::outbound_cache_picked(picked.as_deref());
                    webview2::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::CacheClean => {
                    // 运行期 Runtime 锁 UDF 无法即清：置计划标记，下次启动早期执行
                    if let Some(s) = SETTINGS.lock().unwrap().as_mut() {
                        s.cache.clean_on_exit = true;
                        settings::save(s);
                    }
                    let reply = bridge::outbound_cache_clean_scheduled();
                    webview2::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::PortableSet(enabled) => {
                    let reply = match settings::set_portable(enabled) {
                        Ok(()) => {
                            if let Some(s) = SETTINGS.lock().unwrap().as_mut() {
                                s.cache.portable = enabled;
                                settings::save(s); // 落盘位置已随 marker 切换
                            }
                            bridge::outbound_portable_set_done(None)
                        }
                        Err(e) => bridge::outbound_portable_set_done(Some(&e)),
                    };
                    webview2::with_instance(|wv| wv.post_json(&reply));
                }
                bridge::HostAction::None => {}
            }
        });

        let mut msg = MSG::default();
        if let Some(path) = shot_path {
            // 回归截图：等首帧（固定延迟）→ CapturePreview → 关窗退出
            webview2::diag(&format!("shot: waiting first render, target={path}"));
            webview2::pump_ms(3000);
            match webview2::capture_preview_png(&path) {
                Ok(()) => webview2::diag(&format!("shot: captured -> {path}")),
                Err(e) => webview2::diag(&format!("shot: FAILED: {e}")),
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
                std::env::temp_dir().join("crabpad-shot.png").to_string_lossy().into_owned()
            }),
    )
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
        .and_then(|s| s.editor.get("largeFileMB").and_then(serde_json::Value::as_f64))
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
    let is_large = std::fs::metadata(&path).map(|m| m.len() > max_bytes).unwrap_or(false);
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

/// fileSave：写回既有路径（保码）；成功后清除该文件的崩溃备份（文件已比 bak 新）
fn flow_save(path: &str, text: &str, encoding: Option<&str>) -> String {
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

/// formatText（P2 Task 4）：分派到 lang 层格式化（minify 仅 json）；成功/失败一律回 formatted
fn flow_format(format: &str, action: &str, text: &str) -> String {
    let result = match (format, action) {
        ("json", "format") => lang::format_json(text),
        ("json", "minify") => lang::minify_json(text),
        ("sql", "format") => lang::format_sql(text),
        ("markdown", "format") => Ok(lang::format_md(text)),
        _ => Err("不支持的操作".to_string()), // 桥层已白名单校验，防御兜底
    };
    match result {
        Ok(formatted) => bridge::outbound_formatted(format, action, &formatted, None),
        Err(e) => bridge::outbound_formatted(format, action, "", Some(&e)),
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
    bridge::outbound_cache_info(s.cache.udf_path.as_deref(), size, settings::is_portable(), restart)
}

/// cacheSetUdf（P3 Task 7）：绝对路径 + 可写探测 → 存 settings.cache.udfPath（重启生效）
fn flow_cache_set_udf(path: &str) -> String {
    if settings::is_portable() {
        return bridge::outbound_cache_set_done(Some("便携模式下缓存位置固定为程序目录 Data\\WebView2"));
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
}
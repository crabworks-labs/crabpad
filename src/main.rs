//! CrabPad Web 化宿主壳 —— Rust 只负责窗口外壳，UI 全部由 WebView2 渲染。
//! P0：静态测试页 + 桥协议验证（规格 docs/superpowers/specs/2026-08-28-crabpad-web-rewrite-design.md）。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![allow(unsafe_op_in_unsafe_fn)]

mod ffi;
mod lang;
mod assets;
mod webview2;
mod bridge;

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
/// 主窗口句柄（UI 线程独占写一次，桥回调在 UI 线程读）
static mut MAIN_HWND: HWND = std::ptr::null_mut();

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
        WM_DESTROY => {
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

unsafe fn main_hwnd() -> HWND {
    // 仅 UI 线程读，创建期单线程写入已同步（见 Task 1 约定）
    std::ptr::addr_of!(MAIN_HWND).read()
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

        let hwnd = CreateWindowExW(
            0,
            w!("CrabPad"),
            w!("CrabPad"),
            // 无系统标题栏，保留缩放边框/最小/最大化；WS_CLIPCHILDREN 防子窗口闪烁
            WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            INIT_W,
            INIT_H,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        );
        MAIN_HWND = hwnd;

        let corner: i32 = DWMWCP_ROUND;
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const i32 as *const c_void,
            4,
        );

        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);

        // WebView2 创建失败：runtime 缺失给引导，其余给错误码
        // --dev-ui：导航 Vite dev server（cd ui && npm run dev 后 cargo run -- --dev-ui）
        let dev = std::env::args().any(|a| a == "--dev-ui");
        let target = if dev {
            webview2::NavTarget::Dev("http://localhost:5173/")
        } else {
            webview2::NavTarget::Embedded
        };
        if let Err(e) = webview2::create(hwnd, target) {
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

        // 桥消息分发（UI 线程回调）
        webview2::set_message_sink(|raw| {
            let Ok(msg) = bridge::parse_inbound(raw) else { return }; // 白名单外忽略
            match bridge::handle(msg) {
                bridge::HostAction::Init => {
                    webview2::with_instance(|wv| wv.post_json(&bridge::outbound_init()));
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
                bridge::HostAction::None => {}
            }
        });

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
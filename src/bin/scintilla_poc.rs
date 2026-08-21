//! Scintilla 对比原型（POC）—— Notepad++ 同款编辑器内核（vendored Scintilla 5.5）
//!
//! 用途：验证 Scintilla 能否补齐 egui TextEdit 的短板（行号、横向滚动、大文件），
//! 供框架选型对比。纯 Win32 原生窗口，非浏览器。
//!
//! 运行：crabpad_scintilla_poc [file]
//! 演示点：左侧行号栏 / 底部横向滚动条 / 超长行可横向拖到底 / 大文件秒开

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::ffi::c_void;
use std::os::raw::c_int;

use windows_sys::core::w;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

// ---- Scintilla SCI_* 消息常量（仅 POC 用到的子集） ----
const SCI_STYLESETFONT: usize = 2081;
const SCI_STYLESETSIZE: usize = 2085;
const SCI_STYLECLEARALL: usize = 2050;
const SCI_GOTOPOS: usize = 2025;
const SCI_SETCODEPAGE: usize = 2037;
const SCI_SETTEXT: usize = 2181;
const SCI_GETLINECOUNT: usize = 2154;
const SCI_SETMARGINTYPEN: usize = 2240;
const SCI_SETMARGINWIDTHN: usize = 2242;
const SCI_SETMARGINMASKN: usize = 2244;
const SCI_SETWRAPMODE: usize = 2268;
const SCI_SETSCROLLWIDTH: usize = 2274;
const SCI_SETSCROLLWIDTHTRACKING: usize = 2516;
const SC_MARGIN_NUMBER: isize = 1;
const SC_WRAP_NONE: isize = 0;
const STYLE_DEFAULT: usize = 32;

#[link(name = "scintilla", kind = "static")]
unsafe extern "C" {
    fn Scintilla_RegisterClasses(hInstance: *mut c_void) -> c_int;
}

const MAIN_CLASS: windows_sys::core::PCWSTR = w!("CrabPadPoc");
const SCINTILLA_CLASS: windows_sys::core::PCWSTR = w!("Scintilla");

/// 向 Scintilla 窗口发送 SCI_* 消息
fn sci(hwnd: HWND, msg: usize, wparam: usize, lparam: isize) -> isize {
    unsafe { SendMessageW(hwnd, msg as u32, wparam as WPARAM, lparam as LPARAM) as isize }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
        WM_CREATE => {
            let hinst = GetModuleHandleW(std::ptr::null());
            let sci_hwnd = CreateWindowExW(
                0,
                SCINTILLA_CLASS,
                w!("scintilla"),
                WS_CHILD | WS_VISIBLE,
                0,
                0,
                0,
                0,
                hwnd,
                std::ptr::null_mut(),
                hinst,
                std::ptr::null(),
            );
            if sci_hwnd.is_null() {
                return 0;
            }
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, sci_hwnd as isize);
            // UTF-8 + 不换行 + 横向滚动按内容宽度
            sci(sci_hwnd, SCI_SETCODEPAGE, 65001, 0);
            sci(sci_hwnd, SCI_SETWRAPMODE, SC_WRAP_NONE as usize, 0);
            sci(sci_hwnd, SCI_SETSCROLLWIDTH, 1, 0);
            sci(sci_hwnd, SCI_SETSCROLLWIDTHTRACKING, 1, 0);
            // 行号栏
            sci(sci_hwnd, SCI_SETMARGINTYPEN, 0, SC_MARGIN_NUMBER);
            sci(sci_hwnd, SCI_SETMARGINMASKN, 0, 0);
            sci(sci_hwnd, SCI_SETMARGINWIDTHN, 0, 42);
            // 等宽字体
            let font = c"Consolas";
            sci(
                sci_hwnd,
                SCI_STYLESETFONT,
                STYLE_DEFAULT,
                font.as_ptr() as isize,
            );
            sci(sci_hwnd, SCI_STYLESETSIZE, STYLE_DEFAULT, 12);
            sci(sci_hwnd, SCI_STYLECLEARALL, 0, 0);
            // 加载文件
            let path = std::env::args()
                .nth(1)
                .unwrap_or_else(|| "testdata/sample.log".to_string());
            if let Ok(bytes) = std::fs::read(&path) {
                if let Ok(s) = std::ffi::CString::new(bytes) {
                    sci(sci_hwnd, SCI_SETTEXT, 0, s.as_ptr() as isize);
                    sci(sci_hwnd, SCI_GOTOPOS, 0, 0);
                }
            }
            let lines = sci(sci_hwnd, SCI_GETLINECOUNT, 0, 0);
            let title = format!("Scintilla POC — {path}（{lines} 行）");
            let wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
            SetWindowTextW(hwnd, wide.as_ptr());
            0
        }
        WM_SIZE => {
            let sci_hwnd = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as HWND;
            if !sci_hwnd.is_null() {
                let w = (lp & 0xFFFF) as i32;
                let h = ((lp >> 16) & 0xFFFF) as i32;
                MoveWindow(sci_hwnd, 0, 0, w, h, 1);
            }
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

fn main() {
    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        Scintilla_RegisterClasses(hinst as *mut c_void);

        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: MAIN_CLASS,
        };
        RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            0,
            MAIN_CLASS,
            w!("Scintilla POC"),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1000,
            700,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        );
        ShowWindow(hwnd, SW_SHOW);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

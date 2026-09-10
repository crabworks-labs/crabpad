//! 平台 FFI 集中声明：user32/dwmapi/shell32 手写外部函数，各模块 use crate::ffi::*。

use windows_sys::Win32::Foundation::{HWND, SYSTEMTIME};

#[link(name = "user32")]
unsafe extern "system" {
    pub(crate) fn GetDpiForWindow(hwnd: HWND) -> u32;
    pub(crate) fn SetProcessDpiAwarenessContext(value: isize) -> i32;
}

#[link(name = "dwmapi")]
unsafe extern "system" {
    pub(crate) fn DwmSetWindowAttribute(
        hwnd: HWND,
        attr: u32,
        value: *const std::ffi::c_void,
        size: u32,
    ) -> i32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteW(
        hwnd: isize,
        verb: *const u16,
        file: *const u16,
        params: *const u16,
        dir: *const u16,
        show: i32,
    ) -> isize;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    pub(crate) fn GetTickCount() -> u32;
    pub(crate) fn GetCurrentThreadId() -> u32;
    pub(crate) fn GetLocalTime(lpsystemtime: *mut SYSTEMTIME);
    fn GetLastError() -> u32;
}

/// 分离启动外部命令（P4 运行菜单）：整条命令行交 CreateProcessW 解析
/// （DETACHED_PROCESS 不接管控制台、不等待、不重定向——N++ Run 同语义）。
/// 命令行缓冲须传可变指针（CreateProcessW 约定可能写入该缓冲）。
pub(crate) fn run_command_detached(command_line: &str) -> Result<(), String> {
    use windows_sys::Win32::System::Threading::{
        CreateProcessW, PROCESS_INFORMATION, STARTUPINFOW, DETACHED_PROCESS,
    };
    let mut cmd: Vec<u16> = command_line.encode_utf16().chain(std::iter::once(0)).collect();
    let mut si: STARTUPINFOW = unsafe { std::mem::zeroed() };
    si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
    let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    let ok = unsafe {
        CreateProcessW(
            std::ptr::null(),
            cmd.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            0,
            DETACHED_PROCESS,
            std::ptr::null(),
            std::ptr::null(),
            &si,
            &mut pi,
        )
    };
    if ok == 0 {
        let code = unsafe { GetLastError() };
        return Err(format!("无法启动命令（错误码 {code}）"));
    }
    unsafe {
        windows_sys::Win32::Foundation::CloseHandle(pi.hProcess);
        windows_sys::Win32::Foundation::CloseHandle(pi.hThread);
    }
    Ok(())
}

/// 本地时间戳 yyyymmdd-hhmmss（P3 截图文件名用；std SystemTime 无本地时区，
/// 故走 Win32 本地钟——与 GetTickCount 等同为 ffi.rs 手写声明）
pub(crate) fn local_timestamp() -> String {
    let mut st: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut st) };
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
    )
}

pub(crate) const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
pub(crate) const DWMWCP_ROUND: i32 = 2;

/// 用默认浏览器/关联程序打开 URL
pub(crate) fn shell_open_url(url: &str) {
    let file: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        ShellExecuteW(0, std::ptr::null(), file.as_ptr(), std::ptr::null(), std::ptr::null(), 1);
    }
}

/// 资源管理器中定位文件（explorer /select；路径由调用方校验后传入）
pub(crate) fn reveal_in_explorer(path: &str) {
    let exe: Vec<u16> = "explorer.exe".encode_utf16().chain(std::iter::once(0)).collect();
    let params: Vec<u16> = format!("/select,{path}").encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        ShellExecuteW(0, std::ptr::null(), exe.as_ptr(), params.as_ptr(), std::ptr::null(), 1);
    }
}

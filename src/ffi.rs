//! 平台 FFI 与经济常量：user32/gdiplus/dwm/shell/scintilla 手动声明的外部函数。
//! 集中在此，各模块 use crate::ffi::* 获取，避免跨模块重复声明。

use std::ffi::c_void;
use std::os::raw::c_int;
use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::Graphics::Gdi::HDC;

use crate::{GdiplusStartupInput, MARGINS, TRACKMOUSEEVENT};

#[link(name = "user32")]
unsafe extern "system" {
    pub(crate) fn GetDpiForWindow(hwnd: HWND) -> u32;
    pub(crate) fn SetProcessDpiAwarenessContext(value: isize) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    pub(crate) fn SetFocus(hwnd: HWND) -> HWND;
    pub(crate) fn GetKeyState(nVirtKey: i32) -> i16;
    pub(crate) fn TrackMouseEvent(lpEventTrack: *mut TRACKMOUSEEVENT) -> i32;
}

#[link(name = "gdiplus")]
unsafe extern "system" {
    pub(crate) fn GdiplusStartup(
        token: *mut usize,
        input: *const GdiplusStartupInput,
        output: *mut *mut c_void,
    ) -> c_int;
    pub(crate) fn GdiplusShutdown(token: usize);
    pub(crate) fn GdipCreateFromHDC(hdc: HDC, graphics: *mut *mut c_void) -> c_int;
    pub(crate) fn GdipDeleteGraphics(graphics: *mut c_void) -> c_int;
    pub(crate) fn GdipCreateSolidFill(color: u32, brush: *mut *mut c_void) -> c_int;
    pub(crate) fn GdipDeleteBrush(brush: *mut c_void) -> c_int;
    pub(crate) fn GdipCreatePen1(color: u32, width: f32, unit: c_int, pen: *mut *mut c_void) -> c_int;
    pub(crate) fn GdipDeletePen(pen: *mut c_void) -> c_int;
    pub(crate) fn GdipDrawLine(g: *mut c_void, pen: *mut c_void, x1: f32, y1: f32, x2: f32, y2: f32) -> c_int;
    pub(crate) fn GdipDrawArc(
        g: *mut c_void,
        pen: *mut c_void,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        start_angle: f32,
        sweep_angle: f32,
    ) -> c_int;
    pub(crate) fn GdipCreatePath(brush_mode: c_int, path: *mut *mut c_void) -> c_int;
    pub(crate) fn GdipDeletePath(path: *mut c_void) -> c_int;
    pub(crate) fn GdipAddPathArc(
        path: *mut c_void,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        start: f32,
        sweep: f32,
    ) -> c_int;
    pub(crate) fn GdipClosePathFigure(path: *mut c_void) -> c_int;
    pub(crate) fn GdipFillPath(g: *mut c_void, brush: *mut c_void, path: *mut c_void) -> c_int;
    pub(crate) fn GdipDrawPath(g: *mut c_void, pen: *mut c_void, path: *mut c_void) -> c_int;
    pub(crate) fn GdipCreateBitmapFromScan0(
        width: c_int,
        height: c_int,
        stride: c_int,
        format: c_int,
        scan0: *mut c_void,
        bitmap: *mut *mut c_void,
    ) -> c_int;
    pub(crate) fn GdipGetImageGraphicsContext(image: *mut c_void, graphics: *mut *mut c_void) -> c_int;
    pub(crate) fn GdipCreateHICONFromBitmap(bitmap: *mut c_void, hicon: *mut *mut c_void) -> c_int;
    pub(crate) fn GdipDisposeImage(image: *mut c_void) -> c_int;
    pub(crate) fn GdipCreateBitmapFromFile(
        filename: *const u16,
        bitmap: *mut *mut c_void,
    ) -> c_int;
    pub(crate) fn GdipGetImageWidth(image: *mut c_void, width: *mut u32) -> c_int;
    pub(crate) fn GdipGetImageHeight(image: *mut c_void, height: *mut u32) -> c_int;
    pub(crate) fn GdipDrawImageRectRectI(
        graphics: *mut c_void,
        image: *mut c_void,
        dstx: c_int,
        dsty: c_int,
        dstw: c_int,
        dsth: c_int,
        srcx: c_int,
        srcy: c_int,
        srcw: c_int,
        srch: c_int,
        srcunit: c_int,
        attrs: *mut c_void,
        callback: *mut c_void,
        callbackdata: *mut c_void,
    ) -> c_int;
}

#[link(name = "dwmapi")]
unsafe extern "system" {
    pub(crate) fn DwmSetWindowAttribute(hwnd: HWND, attr: u32, value: *const c_void, size: u32) -> i32;
    pub(crate) fn DwmExtendFrameIntoClientArea(hwnd: HWND, margins: *const MARGINS) -> i32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    pub(crate) fn DragAcceptFiles(hwnd: HWND, accept: i32);
    pub(crate) fn DragQueryFileW(hdrop: *mut c_void, file: u32, buf: *mut u16, size: u32) -> u32;
    pub(crate) fn DragFinish(hdrop: *mut c_void);
}

#[link(name = "scintilla", kind = "static")]
unsafe extern "C" {
    pub(crate) fn Scintilla_RegisterClasses(hInstance: *mut c_void) -> c_int;
}


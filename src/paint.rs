//! 绘制层：主窗口单帧渲染（D2D 形状+DWrite 文字），BitBlt 上屏，--ui-dump 导出。

use std::ffi::c_void;
use std::os::raw::{c_int, c_char};
use std::path::PathBuf;
use std::sync::Mutex;

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

use crate::app::*;
use crate::dwrite;
use crate::editor;
use crate::ffi::*;
use crate::lang::{self, Format};
use crate::layout::*;
use crate::menus::paint_copy_rect;
use crate::theme::{self, argb, chrome, chrome_a};
use crate::{UI_DUMP_PATH, UI_DUMP_READY};

pub(crate) struct Gfx {
    pub(crate) g: *mut c_void,
}

impl Gfx {
    pub(crate) fn from_hdc(hdc: HDC) -> Option<Gfx> {
        let mut g: *mut c_void = std::ptr::null_mut();
        unsafe {
            if GdipCreateFromHDC(hdc, &mut g) == 0 {
                Some(Gfx { g })
            } else {
                None
            }
        }
    }
    pub(crate) fn from_graphics(g: *mut c_void) -> Gfx {
        Gfx { g }
    }
    /// 圆角矩形路径（GDI+ 扁平 API 无圆角矩形，用 4 段圆弧拼）
    pub(crate) fn rounded_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> *mut c_void {
        let mut path: *mut c_void = std::ptr::null_mut();
        unsafe {
            GdipCreatePath(0, &mut path);
            let r = r.min(w / 2.0).min(h / 2.0);
            GdipAddPathArc(path, x, y, r * 2.0, r * 2.0, 180.0, 90.0);
            GdipAddPathArc(path, x + w - r * 2.0, y, r * 2.0, r * 2.0, 270.0, 90.0);
            GdipAddPathArc(
                path,
                x + w - r * 2.0,
                y + h - r * 2.0,
                r * 2.0,
                r * 2.0,
                0.0,
                90.0,
            );
            GdipAddPathArc(path, x, y + h - r * 2.0, r * 2.0, r * 2.0, 90.0, 90.0);
            GdipClosePathFigure(path);
        }
        path
    }
    pub(crate) fn fill_rounded(&self, brush: *mut c_void, x: f32, y: f32, w: f32, h: f32, r: f32) {
        let path = Self::rounded_path(x, y, w, h, r);
        unsafe {
            GdipFillPath(self.g, brush, path);
        }
        unsafe {
            GdipDeletePath(path);
        }
    }
    pub(crate) fn stroke_rounded(&self, p: *mut c_void, x: f32, y: f32, w: f32, h: f32, r: f32) {
        let path = Self::rounded_path(x, y, w, h, r);
        unsafe {
            GdipDrawPath(self.g, p, path);
        }
        unsafe {
            GdipDeletePath(path);
        }
    }
    pub(crate) fn line(&self, pen: *mut c_void, x1: f32, y1: f32, x2: f32, y2: f32) {
        unsafe {
            GdipDrawLine(self.g, pen, x1, y1, x2, y2);
        }
    }
}

pub(crate) fn solid(color: u32) -> *mut c_void {
    let mut b: *mut c_void = std::ptr::null_mut();
    unsafe {
        GdipCreateSolidFill(color, &mut b);
    }
    b
}

pub(crate) fn pen(color: u32, width: f32) -> *mut c_void {
    let mut p: *mut c_void = std::ptr::null_mut();
    unsafe {
        GdipCreatePen1(color, width, 0, &mut p);
    }
    p
}

pub(crate) fn text_width(s: &str, font: HFONT) -> i32 {
    unsafe {
        let hdc = GetDC(std::ptr::null_mut());
        let old = SelectObject(hdc, font);
        let wide: Vec<u16> = s.encode_utf16().collect();
        let mut size = SIZE { cx: 0, cy: 0 };
        GetTextExtentPoint32W(hdc, wide.as_ptr(), wide.len() as i32, &mut size);
        SelectObject(hdc, old);
        ReleaseDC(std::ptr::null_mut(), hdc);
        size.cx
    }
}

pub(crate) fn draw_crabpad_symbol(g: &Gfx, cx: f32, cy: f32, size: f32) {
    let coral = 0xFF6680FF; // GDI+ ARGB for #FF8066
    let claw = pen(coral, (size * 0.137).max(3.0));
    unsafe {
        GdipDrawArc(
            g.g,
            claw,
            cx - size * 0.32,
            cy - size * 0.32,
            size * 0.64,
            size * 0.64,
            46.0,
            268.0,
        );
        GdipDeletePen(claw);
    }

    let tips = pen(coral, (size * 0.067).max(2.0));
    g.line(
        tips,
        cx + size * 0.105,
        cy - size * 0.172,
        cx + size * 0.273,
        cy - size * 0.281,
    );
    g.line(
        tips,
        cx + size * 0.105,
        cy + size * 0.172,
        cx + size * 0.273,
        cy + size * 0.281,
    );
    unsafe {
        GdipDeletePen(tips);
    }

    let cursor = pen(0xFFFFFFFF, (size * 0.039).max(2.0));
    let x = cx + size * 0.014;
    let top = cy - size * 0.141;
    let bottom = cy + size * 0.141;
    g.line(cursor, x - size * 0.057, top, x + size * 0.057, top);
    g.line(cursor, x, top, x, bottom);
    g.line(cursor, x - size * 0.057, bottom, x + size * 0.057, bottom);
    unsafe {
        GdipDeletePen(cursor);
    }
}

pub(crate) fn draw_crabpad_mark(g: &Gfx, x: f32, y: f32, size: f32) {
    let inset = (size / 32.0).max(0.5);
    let radius = size * 0.25;
    let background = solid(0xFF362B20); // GDI+ ARGB for #202B36
    g.fill_rounded(
        background,
        x + inset,
        y + inset,
        size - inset * 2.0,
        size - inset * 2.0,
        radius,
    );
    unsafe {
        GdipDeleteBrush(background);
    }
    let edge = pen(0x75FFFFFF, 1.0);
    g.stroke_rounded(
        edge,
        x + inset + 0.5,
        y + inset + 0.5,
        size - inset * 2.0 - 1.0,
        size - inset * 2.0 - 1.0,
        (radius - 0.5).max(1.0),
    );
    unsafe {
        GdipDeletePen(edge);
    }
    draw_crabpad_symbol(g, x + size / 2.0, y + size / 2.0, size);
}

pub(crate) fn draw_crabpad_mark_d2d(g: &mut dwrite::Gfx, x: f32, y: f32, size: f32) {
    let inset = (size / 32.0).max(0.5);
    let radius = size * 0.25;
    g.fill_rounded(
        0xFF362B20,
        x + inset,
        y + inset,
        size - inset * 2.0,
        size - inset * 2.0,
        radius,
    );
    g.stroke_rounded(
        0x75FFFFFF,
        1.0,
        x + inset + 0.5,
        y + inset + 0.5,
        size - inset * 2.0 - 1.0,
        size - inset * 2.0 - 1.0,
        (radius - 0.5).max(1.0),
    );
    draw_crabpad_symbol_d2d(g, x + size / 2.0, y + size / 2.0, size);
}

pub(crate) fn draw_crabpad_symbol_d2d(g: &mut dwrite::Gfx, cx: f32, cy: f32, size: f32) {
    let coral = 0xFF6680FF;
    let claw_w = (size * 0.137).max(3.0);
    g.stroke_arc(
        coral,
        claw_w,
        cx - size * 0.32,
        cy - size * 0.32,
        size * 0.64,
        size * 0.64,
        46.0,
        268.0,
    );
    let tips_w = (size * 0.067).max(2.0);
    g.line(
        coral,
        tips_w,
        cx + size * 0.105,
        cy - size * 0.172,
        cx + size * 0.273,
        cy - size * 0.281,
    );
    g.line(
        coral,
        tips_w,
        cx + size * 0.105,
        cy + size * 0.172,
        cx + size * 0.273,
        cy + size * 0.281,
    );
    let cursor = 0xFFFFFFFF;
    let cw = (size * 0.039).max(2.0);
    let x = cx + size * 0.014;
    let top = cy - size * 0.141;
    let bottom = cy + size * 0.141;
    g.line(cursor, cw, x - size * 0.057, top, x + size * 0.057, top);
    g.line(cursor, cw, x, top, x, bottom);
    g.line(cursor, cw, x - size * 0.057, bottom, x + size * 0.057, bottom);
}

pub(crate) struct BrandLayout {
    pub(crate) icon_x: i32,
    pub(crate) icon_y: i32,
    pub(crate) icon_w: i32,
    pub(crate) text_x: i32,
    pub(crate) text_w: i32,
    pub(crate) right: i32,
}

pub(crate) fn title_brand(app: &App) -> BrandLayout {
    let m = UiMetrics::from_dpi(app.dpi);
    let px = |v: f32| (v * m.factor).round() as i32;
    let icon_x = px(14.0);
    let icon_w = px(26.0);
    // 与标签药丸同一视觉带：底边留 4px（对齐药丸），而非标题栏严格居中
    let icon_y = m.title_h - icon_w - px(4.0);
    let text_x = icon_x + icon_w + px(8.0);
    // "CrabPad" 实测宽度 + 余量，避免固定 68px 在高 DPI 下截断成省略号
    let tw = ui_text_width("CrabPad", app.ui_semibold, dwrite::Style::UiSemibold, app.dpi) + px(12.0);
    BrandLayout {
        icon_x,
        icon_y,
        icon_w,
        text_x,
        text_w: tw,
        right: text_x + tw,
    }
}

pub(crate) fn make_crab_icon() -> HICON {
    unsafe {
        pub(crate) const SIZE: c_int = 32;
        let mut bitmap: *mut c_void = std::ptr::null_mut();
        // PixelFormat32bppARGB = 0x26200A
        if GdipCreateBitmapFromScan0(SIZE, SIZE, 0, 0x26200A, std::ptr::null_mut(), &mut bitmap)
            != 0
        {
            return std::ptr::null_mut();
        }
        let mut g: *mut c_void = std::ptr::null_mut();
        if GdipGetImageGraphicsContext(bitmap, &mut g) != 0 {
            GdipDisposeImage(bitmap);
            return std::ptr::null_mut();
        }
        let gfx = Gfx::from_graphics(g);
        draw_crabpad_mark(&gfx, 0.0, 0.0, SIZE as f32);
        GdipDeleteGraphics(g);
        let mut hicon: *mut c_void = std::ptr::null_mut();
        if GdipCreateHICONFromBitmap(bitmap, &mut hicon) != 0 {
            hicon = std::ptr::null_mut();
        }
        GdipDisposeImage(bitmap);
        hicon as HICON
    }
}

pub(crate) fn draw_text_rect_center(hdc: HDC, font: HFONT, color: u32, mut r: RECT, s: &str) {
    if s.is_empty() {
        return;
    }
    unsafe {
        let old = SelectObject(hdc, font);
        SetBkMode(hdc, 1);
        SetTextColor(hdc, color);
        let wide: Vec<u16> = s.encode_utf16().collect();
        DrawTextW(
            hdc,
            wide.as_ptr(),
            wide.len() as i32,
            &mut r,
            DT_SINGLELINE | DT_VCENTER | DT_CENTER | DT_END_ELLIPSIS,
        );
        SelectObject(hdc, old);
    }
}

pub(crate) fn draw_text_rect(hdc: HDC, font: HFONT, color: u32, x: i32, y: i32, w: i32, h: i32, s: &str) {
    if s.is_empty() {
        return; // 空串直接跳过，避免 DrawTextW 读空 Vec 的悬空指针
    }
    unsafe {
        let old = SelectObject(hdc, font);
        SetBkMode(hdc, 1);
        SetTextColor(hdc, color);
        let wide: Vec<u16> = s.encode_utf16().collect();
        let mut r = RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        DrawTextW(
            hdc,
            wide.as_ptr(),
            wide.len() as i32,
            &mut r,
            DT_SINGLELINE | DT_VCENTER | DT_LEFT | DT_END_ELLIPSIS,
        );
        SelectObject(hdc, old);
    }
}

pub(crate) fn ui_text_width(s: &str, font: HFONT, style: dwrite::Style, dpi: u32) -> i32 {
    let m = UiMetrics::from_dpi(dpi);
    let ui_px = m.ui_font_h.abs() as f32;
    let status_px = m.status_font_h.abs() as f32;
    dwrite::measure(s, style, ui_px, status_px).unwrap_or_else(|| text_width(s, font))
}

pub(crate) fn draw_active_tab(gfx: &mut dwrite::Gfx, tab: RECT, title_bottom: i32, editor_bg: u32, accent: u32) {
    let sel_h = (title_bottom - tab.top + 7) as f32;
    gfx.fill_rounded(
        editor_bg,
        tab.left as f32,
        tab.top as f32,
        tab.width() as f32,
        sel_h,
        7.0,
    );
    let bar_w = (tab.width() as f32 * 0.34).max(10.0).min(24.0);
    let bar_x = tab.left as f32 + (tab.width() as f32 - bar_w) / 2.0;
    gfx.fill_rounded(accent, bar_x, (title_bottom - 3) as f32, bar_w, 2.0, 1.0);
}

pub(crate) fn dump_dc_to_bmp(hdc: HDC, hbmp: HBITMAP, w: i32, h: i32, path: &std::path::Path) -> std::io::Result<()> {
    if w <= 0 || h <= 0 {
        return Ok(());
    }
    unsafe {
        let row_bytes = ((w * 3 + 3) / 4) * 4; // 24-bit 行 4 字节对齐
        let img_size = (row_bytes * h) as usize;
        let mut pixels = vec![0u8; img_size];
        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = w;
        bmi.bmiHeader.biHeight = -h; // 负值 = top-down 行序
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 24;
        bmi.bmiHeader.biCompression = BI_RGB;
        let got = GetDIBits(
            hdc,
            hbmp,
            0,
            h as u32,
            pixels.as_mut_ptr() as *mut c_void,
            &mut bmi,
            DIB_RGB_COLORS,
        );
        if got == 0 {
            return Err(std::io::Error::last_os_error());
        }
        let mut out: Vec<u8> = Vec::with_capacity(54 + img_size);
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&(54u32 + img_size as u32).to_le_bytes()); // bfSize
        out.extend_from_slice(&0u32.to_le_bytes()); // reserved
        out.extend_from_slice(&54u32.to_le_bytes()); // bfOffBits
        out.extend_from_slice(&40u32.to_le_bytes()); // biSize
        out.extend_from_slice(&w.to_le_bytes());
        out.extend_from_slice(&(-h).to_le_bytes()); // top-down
        out.extend_from_slice(&1u16.to_le_bytes()); // planes
        out.extend_from_slice(&24u16.to_le_bytes()); // bitcount
        out.extend_from_slice(&BI_RGB.to_le_bytes()); // compression
        out.extend_from_slice(&(img_size as u32).to_le_bytes()); // biSizeImage
        out.extend_from_slice(&0i32.to_le_bytes()); // x ppm
        out.extend_from_slice(&0i32.to_le_bytes()); // y ppm
        out.extend_from_slice(&0u32.to_le_bytes()); // clr used
        out.extend_from_slice(&0u32.to_le_bytes()); // clr important
        out.extend_from_slice(&pixels);
        std::fs::write(path, out)
    }
}

pub(crate) fn paint(app: &mut App) {
    unsafe {
        let (c_chrome, c_text, c_text2, c_accent, c_danger, _c_border, _c_white) =
            chrome(app.dark);
        let (_a_chrome, _a_white, a_hover, a_border, a_accent, a_editor) = chrome_a(app.dark);
        let mut ps = PAINTSTRUCT::default();
        let paint_hdc = BeginPaint(app.hwnd, &mut ps);
        let (w, h) = app.size();
        let buffer_dc = CreateCompatibleDC(paint_hdc);
        let buffer_bitmap = CreateCompatibleBitmap(paint_hdc, w.max(1), h.max(1));
        let previous_bitmap = SelectObject(buffer_dc, buffer_bitmap);
        let hdc = buffer_dc;
        let ui = UiLayout::calculate_for_dpi(w, h, app.dpi, app.find_visible);
        let r = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        let metrics = UiMetrics::from_dpi(app.dpi);
        let mut preview_images: Vec<(String, RECT)> = Vec::new();
        // 主窗口整体 D2D 渲染：形状+文字统一由 Direct2D/DirectWrite 绘制（独占内存 DC），
        // EndDraw 提交后再由 GDI BitBlt 上屏，杜绝 D2D 与 GDI+ 混用导致的整块覆盖。
        let Some(mut gfx) = dwrite::Gfx::begin(
            hdc,
            r,
            metrics.ui_font_h.abs() as f32,
            metrics.status_font_h.abs() as f32,
        ) else {
            // 极端兜底：D2D 不可用时给纯色背景，至少不黑屏
            let bg = CreateSolidBrush(c_chrome);
            FillRect(hdc, &r, bg);
            DeleteObject(bg);
            let copy = paint_copy_rect(ps.rcPaint, w, h);
            BitBlt(
                paint_hdc,
                copy.left,
                copy.top,
                copy.width(),
                copy.height(),
                buffer_dc,
                copy.left,
                copy.top,
                SRCCOPY,
            );
            SelectObject(buffer_dc, previous_bitmap);
            DeleteObject(buffer_bitmap);
            DeleteDC(buffer_dc);
            EndPaint(app.hwnd, &ps);
            return;
        };
        // 基础层：chrome 雾灰全屏 + 工具栏白底
        gfx.fill_rect(argb(c_chrome), 0.0, 0.0, w as f32, h as f32);
        gfx.fill_rect(
            argb(_c_white),
            0.0,
            ui.toolbar.top as f32,
            w as f32,
            ui.toolbar.height() as f32,
        );
        // ===== 自绘 Windows 窗口按钮（现代极简：悬浮圆角，与内容留白分隔） =====
        let buttons = ui.window_buttons;
        for (index, r) in [buttons.minimize, buttons.maximize, buttons.close]
            .iter()
            .enumerate()
        {
            let hovered = app.hover_window_button == Some(index as u8);
            if hovered {
                let color = if index == 2 { 0xFFE5484D } else { a_hover };
                gfx.fill_rounded(
                    color,
                    r.left as f32,
                    r.top as f32,
                    r.width() as f32,
                    r.height() as f32,
                    7.0,
                );
            }
            let cx = (r.left + r.width() / 2) as f32;
            let cy = (r.top + r.height() / 2) as f32;
            // 关闭 hover 白字形；其余灰色
            let color = if index == 2 && hovered {
                0xFFFFFFFF
            } else {
                argb(c_text2)
            };
            match index {
                0 => gfx.line(color, 1.2, cx - 6.0, cy, cx + 6.0, cy), // —
                1 => {
                    if app.maximized {
                        // 还原：后置上/左/下三边 + 前置窗格
                        gfx.line(color, 1.2, cx - 6.0, cy - 4.0, cx + 1.0, cy - 4.0);
                        gfx.line(color, 1.2, cx - 6.0, cy - 4.0, cx - 6.0, cy + 3.0);
                        gfx.line(color, 1.2, cx - 6.0, cy + 3.0, cx + 1.0, cy + 3.0);
                        gfx.stroke_rounded(color, 1.2, cx - 3.0, cy - 1.0, 9.0, 9.0, 1.5);
                    } else {
                        gfx.stroke_rounded(color, 1.2, cx - 5.5, cy - 5.5, 11.0, 11.0, 1.5); // 最大化
                    }
                }
                _ => {
                    // ×
                    gfx.line(color, 1.2, cx - 5.0, cy - 5.0, cx + 5.0, cy + 5.0);
                    gfx.line(color, 1.2, cx - 5.0, cy + 5.0, cx + 5.0, cy - 5.0);
                }
            }
        }
        // ===== 左侧品牌区（DPI 自适应，不再截断）+ 标题栏内嵌标签 =====
        let brand = title_brand(app);
        draw_crabpad_mark_d2d(
            &mut gfx,
            brand.icon_x as f32,
            brand.icon_y as f32,
            brand.icon_w as f32,
        );
        gfx.text(
            rect(
                brand.text_x,
                brand.icon_y,
                brand.text_x + brand.text_w,
                brand.icon_y + brand.icon_w,
            ),
            "CrabPad",
            dwrite::Style::UiSemibold,
            c_text,
            false,
        );
        let tabs = app.title_tabs_layout();
        for slot in &tabs.visible {
            let i = slot.index;
            let tab = &app.tabs[i];
            let r = slot.rect;
            let sel = i == app.active;
            let hovered = app.hover_title_tab == Some(i);
            if sel {
                // 选中：白色药丸向下延伸至标题栏底部并融入工具栏白色区（消除底部灰色缝隙），
                // 底部圆角溢出到工具栏白底（同色融合不可见），形成「上圆下直」的浏览器式标签
                draw_active_tab(&mut gfx, r, ui.title.bottom, a_editor, a_accent);
            } else if hovered {
                gfx.fill_rounded(
                    a_hover,
                    r.left as f32,
                    r.top as f32,
                    r.width() as f32,
                    r.height() as f32,
                    7.0,
                );
            }
            // 脏标记红点
            let mut text_x = r.left + 8;
            if tab.dirty {
                gfx.fill_ellipse(
                    0xFFE5484D,
                    (r.left + 8) as f32,
                    (r.top + r.height() as i32 / 2 - 2) as f32,
                    5.0,
                    5.0,
                );
                text_x += 9;
            }
            let close_zone = r.right - 20;
            let show_close = sel || hovered;
            let text_right = if show_close {
                close_zone - 4
            } else {
                r.right - 8
            };
            gfx.text(
                rect(text_x, r.top, text_right, r.bottom),
                &tab.title,
                dwrite::Style::Ui,
                if sel { c_text } else { c_text2 },
                false,
            );
            if show_close {
                let close_hover = app.hover_title_close == Some(i);
                if close_hover {
                    gfx.fill_rounded(
                        0xFFE5484D,
                        (close_zone - 2) as f32,
                        (r.top + (r.height() - 16) / 2) as f32,
                        16.0,
                        16.0,
                        4.0,
                    );
                }
                let cx = close_zone + 6;
                let cy = r.top + r.height() / 2;
                let color = if close_hover { 0xFFFFFFFF } else { argb(c_text2) };
                gfx.line(color, 1.3, (cx - 4) as f32, (cy - 4) as f32, (cx + 4) as f32, (cy + 4) as f32);
                gfx.line(color, 1.3, (cx - 4) as f32, (cy + 4) as f32, (cx + 4) as f32, (cy - 4) as f32);
            }
        }
        // ／⋯ 溢出按钮
        if tabs.overflow.width() > 0 {
            let r = tabs.overflow;
            if app.hover_title_overflow {
                gfx.fill_rounded(
                    a_hover,
                    r.left as f32,
                    r.top as f32,
                    r.width() as f32,
                    r.height() as f32,
                    6.0,
                );
            }
            gfx.text(r, "⋯", dwrite::Style::Ui, c_text2, true);
        }
        {
            let r = tabs.plus;
            if app.hover_title_plus {
                gfx.fill_rounded(
                    a_hover,
                    r.left as f32,
                    r.top as f32,
                    r.width() as f32,
                    r.height() as f32,
                    6.0,
                );
            }
            let cy = (r.top + r.height() / 2) as f32;
            let cx = (r.left + r.width() / 2) as f32;
            let color = argb(c_text2);
            gfx.line(color, 1.6, cx - 6.0, cy, cx + 6.0, cy);
            gfx.line(color, 1.6, cx, cy - 6.0, cx, cy + 6.0);
        }

        // ===== 工具栏（44px）：仅菜单 =====
        // 菜单按钮（半粗体）
        for m in 0..4 {
            let menu = match m {
                0 => MenuId::File,
                1 => MenuId::Edit,
                2 => MenuId::Format,
                _ => MenuId::View,
            };
            let x = metrics.menu_x0 + m * metrics.menu_bw;
            if app.hover_menu == Some(menu) {
                let menu_button = ui.menu_buttons[m as usize];
                let menu_y = menu_button.top + (menu_button.height() - metrics.menu_bh) / 2;
                gfx.fill_rounded(
                    a_hover,
                    menu_button.left as f32,
                    menu_y as f32,
                    metrics.menu_bw as f32,
                    metrics.menu_bh as f32,
                    7.0,
                );
            }
            let mut label = menu_label(menu).to_string();
            if app.popup_menu == Some(menu) {
                label = format!("{} ▾", label);
            }
            let my = metrics.title_h + (metrics.toolbar_h - metrics.menu_bh) / 2;
            let mr = rect(x, my, x + metrics.menu_bw, my + metrics.menu_bh);
            gfx.text(mr, &label, dwrite::Style::UiSemibold, c_text, true);
        }
        // ===== 工具栏眼睛按钮（Markdown 预览切换）=====
        {
            let r = ui.pv_toggle;
            let is_md = app
                .tabs
                .get(app.active)
                .map(|t| t.fmt == Format::Markdown)
                .unwrap_or(false);
            let hovered = app.hover_pv_toggle;
            if app.preview_mode || (hovered && is_md) {
                gfx.fill_rounded(
                    a_hover,
                    r.left as f32,
                    r.top as f32,
                    r.width() as f32,
                    r.height() as f32,
                    7.0,
                );
            }
            let color = if !is_md {
                argb(c_text2) & 0x33FFFFFF // 置灰（非 md 标签）
            } else if app.preview_mode || hovered {
                a_accent
            } else {
                argb(c_text2)
            };
            let cx = r.left as f32 + r.width() as f32 / 2.0;
            let cy = r.top as f32 + r.height() as f32 / 2.0;
            gfx.stroke_rounded(color, 1.4, cx - 8.0, cy - 5.0, 16.0, 10.0, 5.0);
            gfx.fill_ellipse(color, cx - 1.5, cy - 1.5, 3.0, 3.0);
        }
        // ===== 白色编辑卡片（空状态同样保持卡片结构）=====
        {
            let card_top = ui.toolbar.bottom as f32;
            let card_bottom = ui.status.top as f32;
            gfx.fill_rounded(
                a_editor,
                metrics.editor_inset as f32,
                card_top,
                (w - metrics.editor_inset * 2) as f32,
                card_bottom - card_top,
                8.0,
            );
        }

        // ===== 预览分支（Markdown 预览模式覆盖编辑区） =====
        if app.preview_mode && app.preview_cache.is_some() {
            let cache = app.preview_cache.as_ref().unwrap();
            // 编辑区底色
            gfx.fill_rect(
                argb(c_chrome),
                ui.editor.left as f32,
                ui.editor.top as f32,
                ui.editor.width() as f32,
                ui.editor.height() as f32,
            );
            let th = crate::preview::PreviewTheme::from_dark(app.dark);
            let pm = crate::preview::PreviewMetrics::from_dpi(app.dpi, ui.editor.width());
            let mut links = crate::preview::draw(
                &mut gfx,
                &cache.laid,
                ui.editor,
                app.preview_scroll_y,
                &th,
                &pm,
                &mut preview_images,
            );
            // 悬停链接高亮：accent 下划线
            if let Some(lr) = app.hover_pv_link {
                gfx.line(
                    a_accent,
                    1.0,
                    lr.left as f32,
                    (lr.bottom) as f32,
                    lr.right as f32,
                    (lr.bottom) as f32,
                );
            }
            // 图片放大浮层：半透明遮罩 + 居中占位框（Task 1.10 前仅画边框）
            if let Some(_zoom_url) = &app.preview_zoom {
                gfx.fill_rect(0x80000000, ui.editor.left as f32, ui.editor.top as f32, ui.editor.width() as f32, ui.editor.height() as f32);
                let bw = (ui.editor.width() as f32 * 0.8).max(80.0);
                let bh = (ui.editor.height() as f32 * 0.8).max(60.0);
                let bx = ui.editor.left as f32 + (ui.editor.width() as f32 - bw) / 2.0;
                let by = ui.editor.top as f32 + (ui.editor.height() as f32 - bh) / 2.0;
                gfx.fill_rounded(argb(_c_white), bx, by, bw, bh, 8.0);
                gfx.stroke_rounded(a_accent, 2.0, bx, by, bw, bh, 8.0);
                let zt = rect(bx as i32, by as i32 + 12, (bx + bw) as i32, by as i32 + 40);
                gfx.text(zt, "（图片占位 · Task 1.10 GDI+ 贴图）", dwrite::Style::Status, c_text2, true);
            }
            let _ = &mut links;
        }

        // ===== 空状态 =====
        if app.tab_empty() {
            let ey = ui.editor.top;
            let cy = ey + ui.editor.height() / 2;
            draw_crabpad_mark_d2d(&mut gfx, w as f32 / 2.0 - 30.0, (cy - 64) as f32, 60.0);
            let title_r = rect(0, cy, w, cy + 30);
            let hint_r = rect(0, cy + 32, w, cy + 54);
            gfx.text(title_r, "新建文档", dwrite::Style::UiSemibold, c_text, true);
            gfx.text(
                hint_r,
                "开始输入，或拖入文件到窗口打开 · Ctrl+T 新建标签 · Ctrl+S 保存",
                dwrite::Style::Status,
                c_text2,
                true,
            );
        }

        // ===== 状态栏（右侧状态组）=====
        let sy = ui.status.top;
        gfx.line(a_border, 1.0, 0.0, sy as f32 - 0.5, w as f32, sy as f32 - 0.5);
        let spacing_s = format!("行间距：{}", line_spacing_label(app.line_spacing));
        let saved_s = app
            .tabs
            .get(app.active)
            .map(|t| document_state_label(t.path.is_some(), t.dirty, t.read_only, t.preview_only))
            .unwrap_or("未命名");
        let mut rx = ui.status_parts.right.right;
        let (fmt, enc, pos, size_s, ro, wrap_s) = app.status_text();
        let format_s = format!("{} · {} · {}", fmt, enc, size_s);
        let message_right =
            (ui.status_parts.right.left - metrics.editor_inset).max(metrics.editor_inset);
        if !app.status.is_empty() {
            let message_color = if app.status.contains("失败")
                || app.status.contains("未找到")
                || app.status.contains("无效")
            {
                c_danger
            } else {
                c_text2
            };
            gfx.text(
                rect(metrics.editor_inset, sy, message_right, sy + metrics.status_h - 10),
                &app.status,
                dwrite::Style::Status,
                message_color,
                false,
            );
        }
        // 右组：预览态在首位插入「预览」accent 指示，其余依次排列
        let mut segments: Vec<(String, u32)> = Vec::new();
        if app.preview_mode {
            segments.push(("预览".to_string(), c_accent));
        }
        segments.push((wrap_s.clone(), c_text2));
        segments.push((spacing_s.clone(), c_text2));
        segments.push((ro.clone(), c_text2));
        segments.push((pos.clone(), c_text2));
        segments.push((format_s.clone(), c_text2));
        let saved_color = if saved_s == "已保存" {
            if app.dark {
                0x9AC162
            } else {
                0x688B2E
            }
        } else if saved_s == "未保存" {
            c_danger
        } else {
            c_text2
        };
        segments.push((saved_s.to_string(), saved_color));
        for (s, color) in segments {
            if s.is_empty() {
                continue;
            }
            let tw = ui_text_width(&s, app.status_font, dwrite::Style::Status, app.dpi) + 18;
            let next = (rx - tw).max(metrics.editor_inset);
            gfx.text(
                rect(next, sy, rx, sy + metrics.status_h - 10),
                &s,
                dwrite::Style::Status,
                color,
                false,
            );
            rx = next;
        }

        gfx.end();
        // GDI+ 贴图（预览态：把本地图片画进缓冲 DC，必须在 BitBlt 前、D2D 提交后）
        if app.preview_mode && !preview_images.is_empty() {
            unsafe {
                use crate::ffi::*;
                let mut g: *mut std::ffi::c_void = std::ptr::null_mut();
                if GdipCreateFromHDC(buffer_dc, &mut g) == 0 {
                    for (url, r) in &preview_images {
                        if let Some((_, img, _, _)) = app.images.iter().find(|(p, _, _, _)| p == url) {
                            GdipDrawImageRectRectI(
                                g,
                                *img as *mut std::ffi::c_void,
                                r.left,
                                r.top,
                                r.width(),
                                r.height(),
                                0,
                                0,
                                0xFFFF,
                                0xFFFF,
                                2,
                                std::ptr::null_mut(),
                                std::ptr::null_mut(),
                                std::ptr::null_mut(),
                            );
                        }
                    }
                    GdipDeleteGraphics(g);
                }
            }
        }
        let copy = paint_copy_rect(ps.rcPaint, w, h);
        BitBlt(
            paint_hdc,
            copy.left,
            copy.top,
            copy.width(),
            copy.height(),
            buffer_dc,
            copy.left,
            copy.top,
            SRCCOPY,
        );
        // --ui-dump：内容就绪帧把离屏位图导出为 BMP 后退出（首帧内容未就绪不导出）
        let dump_path = UI_DUMP_PATH.lock().ok().and_then(|g| g.clone());
        if let Some(path) = dump_path {
            let ready = UI_DUMP_READY.lock().map(|r| *r).unwrap_or(false);
            if ready {
                if dump_dc_to_bmp(buffer_dc, buffer_bitmap, w, h, &path).is_ok() {
                    if let Ok(mut g) = UI_DUMP_PATH.lock() {
                        *g = None; // 标记完成，避免重复导出
                    }
                }
                PostQuitMessage(0);
            }
        }
        SelectObject(buffer_dc, previous_bitmap);
        DeleteObject(buffer_bitmap);
        DeleteDC(buffer_dc);
        EndPaint(app.hwnd, &ps);
        // 占位：Task 1.10 将用 GDI+ 在 preview_images 位置贴图（当前仅消费以避免未使用警告）
        for slot in &preview_images {
            let _ = slot;
        }
    }
}

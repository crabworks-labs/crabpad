//! CrabPad v2 —— Scintilla 内核 + 苹果风格 UI（Win32 原生，非浏览器）
//!
//! 设计语言：浅色苹果风（#F5F5F7 灰底、白卡片药丸标签、圆角、蓝色 #007AFF 点缀、
//! Segoe UI 字体、hairline 分隔线），GDI+ 抗锯齿绘制。

// release 不弹 CMD 控制台窗口
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// Win32 回调里大量直接调用 unsafe API，按惯例统一放行（代码本身在 unsafe 函数内）
#![allow(unsafe_op_in_unsafe_fn)]

mod editor;
mod dwrite;
mod lang;

use std::ffi::c_void;
use std::os::raw::{c_char, c_int};
use std::path::PathBuf;
use std::sync::Mutex;

use editor::Editor;
use lang::{Encoding, Format};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

#[link(name = "user32")]
unsafe extern "system" {
    fn ClientToScreen(hwnd: HWND, pt: *mut POINT) -> i32;
    fn ScreenToClient(hwnd: HWND, pt: *mut POINT) -> i32;
    fn GetDpiForWindow(hwnd: HWND) -> u32;
    fn SetProcessDpiAwarenessContext(value: isize) -> i32;
    fn UpdateWindow(hwnd: HWND) -> i32;
    fn IsZoomed(hwnd: HWND) -> i32;
}

const DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2: isize = -4;

type WndProc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

/// 子类化窗口的原始 wndproc 注册表（单线程应用，安全）
static ORIG: Mutex<Vec<(usize, WndProc)>> = Mutex::new(Vec::new());

/// `--ui-dump` 截图导出目标路径（None 表示非导出模式）。
static UI_DUMP_PATH: Mutex<Option<PathBuf>> = Mutex::new(None);
/// 内容就绪标志：dump 模式下仅当为 true 的那一帧才导出并退出（避免导出到空的首帧）。
static UI_DUMP_READY: Mutex<bool> = Mutex::new(false);

fn set_orig(h: HWND, p: WndProc) {
    if let Ok(mut v) = ORIG.lock() {
        v.push((h as usize, p));
    }
}
fn take_orig(h: HWND) -> Option<WndProc> {
    if let Ok(mut v) = ORIG.lock() {
        if let Some(i) = v.iter().position(|(hw, _)| *hw == h as usize) {
            return Some(v.remove(i).1);
        }
    }
    None
}
fn get_orig(h: HWND) -> Option<WndProc> {
    if let Ok(v) = ORIG.lock() {
        return v.iter().find(|(hw, _)| *hw == h as usize).map(|(_, p)| *p);
    }
    None
}

#[link(name = "user32")]
unsafe extern "system" {
    fn SetFocus(hwnd: HWND) -> HWND;
    fn GetKeyState(nVirtKey: i32) -> i16;
    fn TrackMouseEvent(lpEventTrack: *mut TRACKMOUSEEVENT) -> i32;
}

/// WM_MOUSELEAVE 跟踪请求（windows-sys 未启用对应 feature，按现有手动声明模式补齐）
#[repr(C)]
#[allow(non_snake_case)] // 字段名与 Win32 SDK 保持一致，便于对照文档
struct TRACKMOUSEEVENT {
    cbSize: u32,
    dwFlags: u32,
    hwndTrack: HWND,
    dwHoverTime: u32,
}

const TME_LEAVE: u32 = 0x0000_0002;

/// WM_NCCALCSIZE（wParam=TRUE）的参数：rgrc[0] 为提议的客户区矩形（屏幕坐标）
#[repr(C)]
struct NCCALCSIZE_PARAMS {
    rgrc: [RECT; 3],
}

/// 注册 WM_MOUSELEAVE 跟踪：重复调用仅刷新同一请求，无副作用；
/// 鼠标离开后请求自动失效，由下一次 WM_MOUSEMOVE 重新注册。
fn track_mouse_leave(hwnd: HWND) {
    let mut tme = TRACKMOUSEEVENT {
        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    unsafe {
        TrackMouseEvent(&mut tme);
    }
}

// ---------- 颜色（GDI 用 BGR / GDI+ 用 ARGB） ----------
const CHROME: u32 = 0xF6F2EE; // rgb(238,242,246) 雾灰工作区
const WHITE: u32 = 0xFFFFFF;
const TEXT_C: u32 = 0x2B2017; // rgb(23,32,43)
const TEXT2_C: u32 = 0x806F71; // rgb(113,128,150)
const ACCENT: u32 = 0xE87526; // rgb(38,117,232)
const DANGER: u32 = 0x4F48D9; // rgb(217,72,79)

// 深色主题（GDI BGR）
const CHROME_D: u32 = 0x35312D; // rgb(45,49,53)
const TEXT_D: u32 = 0xF6F2EE; // rgb(238,242,246)
const TEXT2_D: u32 = 0xB8B0A8; // rgb(168,176,184)
const ACCENT_D: u32 = 0xFF840A; // rgb(10,132,255) #0A84FF，与设计稿及 GDI+ 深色强调色一致
const DANGER_D: u32 = 0x4F45E8; // rgb(232,69,79)
const BORDER_D: u32 = 0x514A44; // rgb(68,74,81)

/// 按主题返回界面配色（GDI BGR）
fn chrome(dark: bool) -> (u32, u32, u32, u32, u32, u32, u32) {
    if dark {
        (
            CHROME_D, TEXT_D, TEXT2_D, ACCENT_D, DANGER_D, BORDER_D, 0x1E1E1E,
        )
    } else {
        (CHROME, TEXT_C, TEXT2_C, ACCENT, DANGER, 0xEAE5E5, WHITE)
    }
}

/// 按主题返回界面配色（GDI+ ARGB）
fn chrome_a(dark: bool) -> (u32, u32, u32, u32, u32, u32) {
    if dark {
        (
            0xFF2A2A2C, // chrome
            0xFF1E1E1E, // surface
            0x12FFFFFF, // hover
            0xFF3A3A3C, // border
            0xFF0A84FF, // accent
            0xFF1E1E1E, // editor bg
        )
    } else {
        (
            0xFFF6F2EE, 0xFFFFFFFF, 0x14000000, 0xFFE6DFD6,
            0xFF2675E8, // 浅色主题强调色：品牌蓝（同 GDI ACCENT）
            0xFFFFFFFF,
        )
    }
}

#[derive(Clone, Copy)]
struct FindColors {
    surface: u32,
    raised: u32,
    input: u32,
    text: u32,
    muted: u32,
    border: u32,
    focus: u32,
    danger: u32,
}

fn find_colors(dark: bool) -> FindColors {
    if dark {
        FindColors {
            surface: 0x383029,
            raised: 0x433A32,
            input: 0x2B2520,
            text: 0xF7F5F2,
            muted: 0xC1B6AA,
            border: 0x5D5146,
            focus: 0xFFA862,
            danger: 0x736BFF,
        }
    } else {
        FindColors {
            surface: 0xFFFFFF,
            raised: 0xFBF9F7,
            input: 0xFFFFFF,
            text: 0x2B2118,
            muted: 0x7E7061,
            border: 0xE8E0D7,
            focus: 0xED802F,
            danger: 0x5045D6,
        }
    }
}

// ---------- 布局 ----------
const LINE_SPACING_STEPS: [i32; 3] = [0, 4, 9];

fn line_spacing_index(action: Action) -> Option<usize> {
    match action {
        Action::LineSpacing1 => Some(0),
        Action::LineSpacing15 => Some(1),
        Action::LineSpacing2 => Some(2),
        _ => None,
    }
}

fn line_spacing_label(index: usize) -> &'static str {
    match index {
        0 => "1 倍行距",
        1 => "1.5 倍行距",
        _ => "2 倍行距",
    }
}

const EDIT_MAX: u64 = 16 * 1024 * 1024;
const EM_SETMARGINS: u32 = 0x00D3;
const EC_LEFTMARGIN: usize = 0x0001;
const EC_RIGHTMARGIN: usize = 0x0002;

fn edit_margin_lparam(margin: i32) -> LPARAM {
    let margin = margin.clamp(0, u16::MAX as i32) as u16;
    ((margin as u32) | ((margin as u32) << 16)) as LPARAM
}

// 单文档界面（记事本式）：无标签栏，文件新建/打开直接替换当前文档。
#[derive(Clone, Copy)]
struct UiMetrics {
    factor: f32,
    title_h: i32,
    toolbar_h: i32,
    status_h: i32,
    editor_inset: i32,
    tab_pill_h: i32,
    tab_max_w: i32,
    tab_min_w: i32,
    tab_gap: i32,
    menu_x0: i32,
    menu_bw: i32,
    menu_bh: i32,
    win_btn_w: i32,
    win_btn_h: i32,
    win_btn_gap: i32,
    win_btn_margin: i32,
    ui_font_h: i32,
    status_font_h: i32,
}

impl UiMetrics {
    fn from_dpi(dpi: u32) -> Self {
        let factor = dpi.max(96) as f32 / 96.0;
        let px = |value: f32| (value * factor).round() as i32;
        Self {
            factor,
            title_h: px(44.0),
            toolbar_h: px(42.0),
            status_h: px(28.0),
            editor_inset: px(8.0),
            tab_pill_h: px(26.0),
            tab_max_w: px(360.0),
            tab_min_w: px(72.0),
            tab_gap: px(6.0),
            menu_x0: px(12.0),
            menu_bw: px(46.0),
            menu_bh: px(26.0),
            win_btn_w: px(46.0),
            win_btn_h: px(32.0),
            win_btn_gap: px(2.0),
            win_btn_margin: px(12.0),
            ui_font_h: -px(13.0),
            status_font_h: -px(11.0),
        }
    }
}

fn create_ui_fonts(dpi: u32) -> (HFONT, HFONT, HFONT) {
    let scale = UiMetrics::from_dpi(dpi);
    unsafe {
        let make = |height: i32, weight: i32| {
            CreateFontW(
                height,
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
                w!("Segoe UI"),
            )
        };
        (
            make(scale.ui_font_h, 400),
            make(scale.ui_font_h, 600),
            make(scale.status_font_h, 400),
        )
    }
}

trait RectExt {
    fn width(&self) -> i32;
    fn height(&self) -> i32;
    fn contains(&self, x: i32, y: i32) -> bool;
    #[cfg(test)]
    fn intersects(&self, other: RECT) -> bool;
}

impl RectExt for RECT {
    fn width(&self) -> i32 {
        (self.right - self.left).max(0)
    }
    fn height(&self) -> i32 {
        (self.bottom - self.top).max(0)
    }
    fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
    #[cfg(test)]
    fn intersects(&self, other: RECT) -> bool {
        self.left < other.right
            && self.right > other.left
            && self.top < other.bottom
            && self.bottom > other.top
    }
}

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right: right.max(left),
        bottom: bottom.max(top),
    }
}

// ---------- 标题栏内嵌标签（浏览器式） ----------
#[derive(Clone, Copy)]
struct TitleTabSlot {
    index: usize,
    rect: RECT,
}

struct TitleTabsLayout {
    visible: Vec<TitleTabSlot>,
    hidden: Vec<usize>,
    plus: RECT,
    overflow: RECT, // 宽度为 0 表示无需溢出按钮
}

/// 纯几何：在 [left, right) 区间内排布标题栏标签药丸。
/// `widths` 为各标签期望宽度；active 必须可见。
/// 「⋯」溢出按钮与「＋」新建按钮**跟随标签队列流动**（紧贴队尾），
/// 不与右侧窗口按钮堆叠——右侧只保留三个窗口按钮，留出呼吸空间。
fn calculate_title_tabs(
    left: i32,
    right: i32,
    top: i32,
    title_h: i32,
    pill_h: i32,
    gap: i32,
    plus_w: i32,
    overflow_w: i32,
    widths: &[i32],
    active: usize,
) -> TitleTabsLayout {
    let active = active.min(widths.len().saturating_sub(1));
    // 药丸相对标题栏「下贴」摆放（底部留 4px），而非严格垂直居中——更贴近现代浏览器式标签的视觉重心
    let pill_top = (top + (title_h - pill_h) - 4).max(top);
    let fallback_plus = rect(
        (right - plus_w).max(left),
        pill_top,
        right,
        pill_top + pill_h,
    );
    let mut layout = TitleTabsLayout {
        visible: Vec::new(),
        hidden: Vec::new(),
        plus: fallback_plus,
        overflow: rect(0, 0, 0, 0),
    };
    if widths.is_empty() || left >= right - plus_w {
        layout.hidden.extend(0..widths.len());
        return layout;
    }

    let total: i32 = widths.iter().sum::<i32>() + gap * widths.len().saturating_sub(1) as i32;
    // 队列末尾固定有 ＋（plus_w）；若装不下全部标签，还需在 ＋ 前预留 ⋯（overflow_w）。
    let fits_all = left + total + gap + plus_w <= right;
    let avail = if fits_all {
        right - left - gap - plus_w
    } else {
        right - left - gap - overflow_w - gap - plus_w
    };

    let mut selected: Vec<usize> = Vec::new();
    if fits_all {
        selected.extend(0..widths.len());
    } else {
        // 顺序装入；若 active 不在其中，从头移出直到装得下 active
        let mut used = 0i32;
        for i in 0..widths.len() {
            let extra = widths[i] + if selected.is_empty() { 0 } else { gap };
            if used + extra <= avail {
                selected.push(i);
                used += extra;
            }
        }
        if !selected.contains(&active) {
            loop {
                let mut u = 0i32;
                for (k, &i) in selected.iter().enumerate() {
                    u += widths[i] + if k == 0 { 0 } else { gap };
                }
                let extra = widths[active] + if selected.is_empty() { 0 } else { gap };
                if u + extra <= avail || selected.is_empty() {
                    break;
                }
                if selected[0] == active {
                    break;
                }
                selected.remove(0);
            }
            selected.push(active);
            selected.sort_unstable();
        }
    }

    // 流动布局：标签 →（可选 ⋯）→ ＋
    let mut x = left;
    let queue_end = right;
    for &i in &selected {
        let w = widths[i].min((queue_end - x).max(0));
        if w <= 0 {
            break;
        }
        layout.visible.push(TitleTabSlot {
            index: i,
            rect: rect(x, pill_top, x + w, pill_top + pill_h),
        });
        x += w + gap;
    }
    layout.hidden = (0..widths.len())
        .filter(|i| !layout.visible.iter().any(|s| s.index == *i))
        .collect();
    if !layout.hidden.is_empty() {
        layout.overflow = rect(
            x,
            pill_top,
            (x + overflow_w).min(queue_end),
            pill_top + pill_h,
        );
        x = layout.overflow.right + gap;
    }
    layout.plus = rect(x, pill_top, (x + plus_w).min(queue_end), pill_top + pill_h);
    layout
}

/// 大文件预览：在 max 字节内截断到最后一个换行（纯函数，可测）
fn preview_cut(bytes: &[u8], max: usize) -> usize {
    if bytes.len() <= max {
        return bytes.len();
    }
    match bytes[..max].iter().rposition(|&b| b == b'\n') {
        Some(i) => i + 1,
        None => max,
    }
}

#[cfg(test)]
fn place_popup(anchor: RECT, popup_size: SIZE, work_area: RECT) -> POINT {
    let below = anchor.bottom;
    let above = anchor.top - popup_size.cy;
    let y = if below + popup_size.cy <= work_area.bottom || above < work_area.top {
        below
    } else {
        above
    };
    let x = anchor
        .left
        .min(work_area.right - popup_size.cx)
        .max(work_area.left);
    POINT {
        x,
        y: y.max(work_area.top).min(work_area.bottom - popup_size.cy),
    }
}

#[derive(Clone, Copy)]
struct WindowButtons {
    minimize: RECT,
    maximize: RECT,
    close: RECT,
}

/// 右侧窗口按钮：现代极简——小尺寸圆角按钮，与标签药丸同一视觉带（底边留 4px），
/// 不占满整列标题栏；hover 时才显示圆角背景（最小化/最大化淡灰，关闭为红）。
fn calculate_window_buttons(
    width: i32,
    title_top: i32,
    title_h: i32,
    m: &UiMetrics,
) -> WindowButtons {
    let bh = m.win_btn_h;
    let bw = m.win_btn_w;
    let gap = m.win_btn_gap;
    let top = (title_top + title_h - bh - 4).max(title_top);
    let close = rect(
        width - m.win_btn_margin - bw,
        top,
        width - m.win_btn_margin,
        top + bh,
    );
    let maximize = rect(close.left - gap - bw, top, close.left - gap, top + bh);
    let minimize = rect(maximize.left - gap - bw, top, maximize.left - gap, top + bh);
    WindowButtons {
        minimize,
        maximize,
        close,
    }
}

#[derive(Clone, Copy)]
struct FindLayout {
    rect: RECT,
    title: RECT,
    controls: RECT,
    corner_radius: i32,
    input: RECT,
    input_repl: RECT,
    case_r: RECT,
    regex_r: RECT,
    replace: RECT,
    replace_all: RECT,
    next: RECT,
    close: RECT,
    feedback: RECT,
    title_text: RECT,
    find_label: RECT,
    replace_label: RECT,
}

#[derive(Clone, Copy)]
struct StatusLayout {
    right: RECT,
}

#[derive(Clone, Copy)]
struct UiLayout {
    #[allow(dead_code)] // 布局语义保留（测试断言使用）；title 背景由全屏 chrome 覆盖
    title: RECT,
    toolbar: RECT,
    find: Option<FindLayout>,
    editor: RECT,
    status: RECT,
    status_parts: StatusLayout,
    menu_buttons: [RECT; 4],
    window_buttons: WindowButtons,
}

fn document_state_label(
    path: bool,
    dirty: bool,
    read_only: bool,
    preview_only: bool,
) -> &'static str {
    if preview_only {
        "只读预览"
    } else if read_only {
        "只读"
    } else if !path {
        "未命名"
    } else if dirty {
        "未保存"
    } else {
        "已保存"
    }
}

fn format_text_for_action(action: Action, text: &str) -> Result<String, String> {
    match action {
        Action::JsonFormat => lang::format_json(text),
        Action::JsonMinify => lang::minify_json(text),
        Action::SqlFormat => lang::format_sql(text),
        _ => Err("不支持的格式化操作".to_string()),
    }
}

fn format_action_enabled(action: Action, fmt: Format) -> bool {
    matches!(
        (action, fmt),
        (Action::JsonFormat, Format::Json)
            | (Action::JsonFormat, Format::Plain)
            | (Action::JsonMinify, Format::Json)
            | (Action::JsonMinify, Format::Plain)
            | (Action::SqlFormat, Format::Sql)
            | (Action::SqlFormat, Format::Plain)
    )
}

fn should_close_find_for_document_change() -> bool {
    true
}

fn find_default_right_inset(dpi: u32) -> i32 {
    (48.0 * dpi.max(96) as f32 / 96.0).round() as i32
}

fn find_popup_style() -> u32 {
    // WS_CLIPCHILDREN：双缓冲位块回拷时排除两个 EDIT 子窗口，避免输入框被覆盖闪烁。
    WS_POPUP | WS_VISIBLE | WS_CLIPCHILDREN
}

fn find_popup_ex_style() -> u32 {
    WS_EX_TOOLWINDOW
}

#[cfg(test)]
fn find_text_min_width(label: &str, factor: f32) -> i32 {
    let glyphs = label.chars().count().max(1) as f32;
    (glyphs * 14.0 * factor).ceil() as i32 + (12.0 * factor).ceil() as i32
}

fn find_edit_margin(dpi: u32) -> i32 {
    ((8.0 * dpi.max(96) as f32 / 96.0).round() as i32).max(8)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OwnerWindowRelayoutKind {
    Size,
    Move,
    DpiChanged,
}

fn owner_window_relayout_kind(msg: u32) -> Option<OwnerWindowRelayoutKind> {
    match msg {
        WM_SIZE => Some(OwnerWindowRelayoutKind::Size),
        WM_MOVE => Some(OwnerWindowRelayoutKind::Move),
        WM_DPICHANGED => Some(OwnerWindowRelayoutKind::DpiChanged),
        _ => None,
    }
}

fn find_popup_creation_state(popup: HWND) -> (bool, HWND, HWND, HWND) {
    (
        !popup.is_null(),
        popup,
        std::ptr::null_mut(),
        std::ptr::null_mut(),
    )
}

fn constrain_find_popup_position(
    default_position: POINT,
    offset: (i32, i32),
    popup_size: (i32, i32),
    visible: RECT,
) -> POINT {
    let width = popup_size.0.max(0);
    let height = popup_size.1.max(0);
    let x = default_position.x.saturating_add(offset.0);
    let y = default_position.y.saturating_add(offset.1);
    POINT {
        x: x.clamp(visible.left, (visible.right - width).max(visible.left)),
        y: y.clamp(visible.top, (visible.bottom - height).max(visible.top)),
    }
}

fn find_popup_hit_test(find: FindLayout, x: i32, y: i32) -> LRESULT {
    if [
        find.close,
        find.input,
        find.input_repl,
        find.case_r,
        find.regex_r,
        find.replace,
        find.replace_all,
        find.next,
    ]
    .iter()
    .any(|control| control.contains(x, y))
    {
        HTCLIENT as LRESULT
    } else if find.controls.contains(x, y) {
        HTCLIENT as LRESULT
    } else if find.title.contains(x, y) {
        HTCAPTION as LRESULT
    } else {
        HTCLIENT as LRESULT
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FindActivation {
    CreatePopup,
    FocusExisting,
}

fn find_activation(visible: bool, popup_available: bool) -> FindActivation {
    if visible && popup_available {
        FindActivation::FocusExisting
    } else {
        FindActivation::CreatePopup
    }
}

fn find_popup_offset_after_move(
    default_position: POINT,
    moved_position: POINT,
    popup_size: (i32, i32),
    visible: RECT,
) -> (i32, i32) {
    let constrained = POINT {
        x: moved_position.x.clamp(
            visible.left,
            (visible.right - popup_size.0.max(0)).max(visible.left),
        ),
        y: moved_position.y.clamp(
            visible.top,
            (visible.bottom - popup_size.1.max(0)).max(visible.top),
        ),
    };
    (
        constrained.x.saturating_sub(default_position.x),
        constrained.y.saturating_sub(default_position.y),
    )
}

impl UiLayout {
    #[cfg(test)]
    fn calculate(width: i32, height: i32, find_visible: bool) -> Self {
        Self::calculate_for_dpi(width, height, 96, find_visible)
    }

    fn calculate_for_dpi(width: i32, height: i32, dpi: u32, find_visible: bool) -> Self {
        Self::calculate_for_dpi_with_find_offset(width, height, dpi, find_visible, (0, 0))
    }

    fn calculate_for_dpi_with_find_offset(
        width: i32,
        height: i32,
        dpi: u32,
        find_visible: bool,
        find_offset: (i32, i32),
    ) -> Self {
        let metrics = UiMetrics::from_dpi(dpi);
        let width = width.max(0);
        let height = height.max(0);
        let title_bottom = metrics.title_h.min(height);
        let toolbar_bottom = (title_bottom + metrics.toolbar_h).min(height);
        let status_top = (height - metrics.status_h).max(toolbar_bottom);
        let editor_top = (toolbar_bottom + metrics.editor_inset).min(status_top);
        let editor_bottom = (status_top - metrics.editor_inset).max(editor_top);
        let find_bottom = editor_top;
        let menu_buttons = std::array::from_fn(|i| {
            let left = metrics.menu_x0 + i as i32 * metrics.menu_bw;
            rect(left, title_bottom, left + metrics.menu_bw, toolbar_bottom)
        });
        let status = rect(0, status_top, width, height);
        let status_right_left = (width - (520.0 * metrics.factor).round() as i32).max(0);
        let status_parts = StatusLayout {
            right: rect(
                status_right_left,
                status_top,
                (width - 16).max(status_right_left),
                height,
            ),
        };
        let find = find_visible.then(|| {
            let px = |v: f32| (v * metrics.factor).round() as i32;
            let popup_w = px(292.0);
            let popup_h = px(180.0);
            let position = constrain_find_popup_position(
                POINT {
                    x: (width - popup_w - find_default_right_inset(dpi)).max(0),
                    y: editor_top + px(12.0),
                },
                find_offset,
                (popup_w, popup_h),
                rect(0, editor_top, width, status_top),
            );
            let popup_left = position.x;
            let popup_top = position.y;
            let popup_right = popup_left + popup_w;
            let inner_left = popup_left + px(11.0);
            let inner_right = popup_right - px(11.0);
            let input_h = px(30.0);
            let input_top = popup_top + px(49.0);
            let replace_top = input_top + input_h + px(8.0);
            let input = rect(
                inner_left + px(65.0),
                input_top,
                inner_right,
                input_top + input_h,
            );
            let input_repl = rect(
                inner_left + px(65.0),
                replace_top,
                inner_right,
                replace_top + input_h,
            );
            let feedback = rect(
                inner_left + px(65.0),
                replace_top + input_h,
                inner_right,
                replace_top + input_h + px(22.0),
            );
            let button_top = popup_top + px(143.0);
            let close = rect(
                inner_right - px(28.0),
                popup_top + px(8.0),
                inner_right,
                popup_top + px(30.0),
            );
            let next = rect(
                inner_right - px(68.0),
                button_top,
                inner_right,
                button_top + px(27.0),
            );
            let replace_all = rect(next.left - px(54.0), button_top, next.left - px(4.0), button_top + px(27.0));
            let replace = rect(replace_all.left - px(54.0), button_top, replace_all.left - px(4.0), button_top + px(27.0));
            let regex_r = rect(
                inner_left + px(36.0),
                button_top,
                inner_left + px(68.0),
                button_top + px(27.0),
            );
            let case_r = rect(
                inner_left,
                button_top,
                inner_left + px(32.0),
                button_top + px(27.0),
            );
            let title_text = rect(
                popup_left + px(12.0),
                popup_top,
                close.left - px(8.0),
                popup_top + px(38.0),
            );
            let find_label = rect(
                inner_left,
                input_top,
                input.left - px(6.0),
                input_top + input_h,
            );
            let replace_label = rect(
                inner_left,
                replace_top,
                input_repl.left - px(6.0),
                replace_top + input_h,
            );
            FindLayout {
                rect: rect(
                    popup_left,
                    popup_top,
                    popup_right,
                    (popup_top + popup_h).min(status_top),
                ),
                title: rect(popup_left, popup_top, popup_right, popup_top + px(38.0)),
                controls: rect(popup_left, popup_top + px(38.0), popup_right, popup_top + popup_h),
                corner_radius: px(10.0),
                input,
                input_repl,
                case_r,
                regex_r,
                replace,
                replace_all,
                next,
                close,
                feedback,
                title_text,
                find_label,
                replace_label,
            }
        });
        Self {
            title: rect(0, 0, width, title_bottom),
            toolbar: rect(0, title_bottom, width, toolbar_bottom),
            find,
            editor: rect(
                metrics.editor_inset.min(width),
                find_bottom,
                (width - metrics.editor_inset).max(metrics.editor_inset.min(width)),
                editor_bottom,
            ),
            status,
            status_parts,
            menu_buttons,
            window_buttons: calculate_window_buttons(width, 0, title_bottom, &metrics),
        }
    }
}

#[cfg(test)]
mod ui_layout_tests {
    use super::*;

    #[test]
    fn ui_scale_tracks_dpi() {
        let base = UiMetrics::from_dpi(96);
        let high = UiMetrics::from_dpi(192);
        assert_eq!(base.factor, 1.0);
        assert!(high.factor > base.factor);
        assert!(high.title_h > base.title_h);
        assert!(high.toolbar_h > base.toolbar_h);
        assert!(high.ui_font_h.abs() > base.ui_font_h.abs());
        assert!(high.status_font_h.abs() > base.status_font_h.abs());
    }

    #[test]
    fn ui_layout_partitions_default_window() {
        let l = UiLayout::calculate(1100, 760, false);
        let metrics = UiMetrics::from_dpi(96);
        assert_eq!(l.title.bottom, metrics.title_h);
        assert_eq!(metrics.title_h, 44);
        assert_eq!(metrics.toolbar_h, 42);
        assert_eq!(l.toolbar.top, l.title.bottom);
        assert_eq!(l.editor.top, l.toolbar.bottom + metrics.editor_inset);
        assert_eq!(l.editor.bottom, l.status.top - metrics.editor_inset);
        assert!(l.editor.height() > 0);
    }

    #[test]
    fn ui_layout_places_find_as_a_floating_panel() {
        let l = UiLayout::calculate(1100, 760, true);
        let find = l.find.expect("find layout");
        assert_eq!(l.editor.top, l.toolbar.bottom + UiMetrics::from_dpi(96).editor_inset);
        assert!(find.rect.top > l.editor.top);
        assert!(find.rect.right <= 1100);
        assert!(find.rect.bottom < l.status.top);
        assert!(find.input.width() >= 120);
        assert!(find.rect.contains(find.next.left, find.next.top));
        assert!(
            find.rect
                .contains(find.close.right - 1, find.close.bottom - 1)
        );
    }

    #[test]
    fn find_visibility_does_not_reserve_a_full_width_row() {
        let closed = UiLayout::calculate(1100, 760, false);
        let open = UiLayout::calculate(1100, 760, true);
        assert_eq!(closed.editor.top, open.editor.top);
        assert_eq!(closed.editor.bottom, open.editor.bottom);
    }

    #[test]
    fn floating_find_panel_scales_and_stays_inside_client_area() {
        for (width, height, dpi) in [(520, 420, 96), (1100, 760, 144), (1600, 1000, 192)] {
            let layout = UiLayout::calculate_for_dpi(width, height, dpi, true);
            let panel = layout.find.expect("find popup");
            assert!(panel.rect.left >= 0);
            assert!(panel.rect.top >= layout.toolbar.bottom);
            assert!(panel.rect.right <= width);
            assert!(panel.rect.bottom <= layout.status.top);
            assert!(panel.input.left >= panel.rect.left);
            assert!(panel.input.right <= panel.rect.right);
        }
    }

    #[test]
    fn document_state_label_reflects_current_file_state() {
        assert_eq!(document_state_label(false, false, false, false), "未命名");
        assert_eq!(document_state_label(true, false, false, false), "已保存");
        assert_eq!(document_state_label(true, true, false, false), "未保存");
        assert_eq!(document_state_label(true, false, true, false), "只读");
        assert_eq!(document_state_label(true, false, true, true), "只读预览");
    }

    #[test]
    fn editor_has_breathing_room_before_first_line() {
        let layout = UiLayout::calculate(1100, 760, false);
        let metrics = UiMetrics::from_dpi(96);
        assert!(layout.editor.top >= layout.toolbar.bottom + metrics.editor_inset);
        assert!(layout.editor.bottom <= layout.status.top - metrics.editor_inset);
    }

    #[test]
    fn status_bar_has_vertical_breathing_room() {
        let metrics = UiMetrics::from_dpi(96);
        assert!(metrics.status_h >= 28);
    }

    #[test]
    fn plain_documents_can_explicitly_format_sql_or_json() {
        assert!(format_action_enabled(Action::SqlFormat, Format::Plain));
        assert!(format_action_enabled(Action::JsonFormat, Format::Plain));
        assert!(format_action_enabled(Action::JsonMinify, Format::Plain));
        assert_eq!(
            format_text_for_action(Action::SqlFormat, "select a,b from t").unwrap(),
            "SELECT a,\nb\nFROM t"
        );
        assert_eq!(
            format_text_for_action(Action::JsonMinify, "{\"a\": 1}").unwrap(),
            "{\"a\":1}"
        );
    }

    #[test]
    fn ctrl_c_is_reserved_for_editor_copy() {
        assert_eq!(editor::SCI_COPY, 2178);
    }

    #[test]
    fn find_popup_actions_have_distinct_hit_regions() {
        let layout = UiLayout::calculate(1100, 760, true);
        let find = layout.find.expect("find popup");
        assert!(find.next.left >= find.replace_all.right);
        assert!(find.replace_all.left >= find.replace.right);
        assert!(find.replace.left >= find.regex_r.right);
        assert!(find.regex_r.left >= find.case_r.right);
        for button in [find.case_r, find.regex_r, find.replace, find.replace_all, find.next, find.close] {
            assert!(find.rect.contains(button.left, button.top));
            assert!(find.rect.contains(button.right - 1, button.bottom - 1));
        }
    }

    #[test]
    fn find_popup_chinese_labels_have_room_without_ellipsis() {
        for dpi in [96, 144, 192] {
            let factor = UiMetrics::from_dpi(dpi).factor;
            let layout = UiLayout::calculate_for_dpi(1600, 1000, dpi, true);
            let find = layout.find.expect("find popup");
            assert!(find.title_text.width() >= find_text_min_width("查找替换", factor));
            assert!(find.find_label.width() >= find_text_min_width("查找", factor));
            assert!(find.replace_label.width() >= find_text_min_width("替换为", factor));
            assert!(find.replace.width() >= find_text_min_width("替换", factor));
            assert!(find.replace_all.width() >= find_text_min_width("全部", factor));
            assert!(find.next.width() >= find_text_min_width("下一个", factor));
            assert!(find.close.width() >= find_text_min_width("×", factor));
            assert!(find.feedback.width() >= find_text_min_width("未找到：", factor));
            assert!(find.title_text.height() >= (24.0 * factor) as i32);
            assert!(find.find_label.height() >= (24.0 * factor) as i32);
        }
    }

    #[test]
    fn find_edit_text_has_dpi_scaled_inner_margin() {
        assert_eq!(find_edit_margin(96), 8);
        assert_eq!(find_edit_margin(144), 12);
        assert_eq!(find_edit_margin(192), 16);
        assert_eq!(edit_margin_lparam(8) as u32, 0x0008_0008);
    }

    #[test]
    fn document_change_closes_find_popup() {
        assert!(should_close_find_for_document_change());
    }

    #[test]
    fn find_default_position_has_extra_right_inset() {
        assert_eq!(find_default_right_inset(96), 48);
        assert_eq!(find_default_right_inset(144), 72);
        let find = UiLayout::calculate(1100, 760, true).find.expect("find popup");
        assert_eq!(1100 - find.rect.right, find_default_right_inset(96));
    }

    #[test]
    fn find_panel_uses_owned_popup_window_style() {
        let style = find_popup_style();
        assert_ne!(style & WS_POPUP, 0);
        assert_eq!(style & WS_CHILD, 0);
        assert_ne!(style & WS_VISIBLE, 0);
        let ex_style = find_popup_ex_style();
        assert_ne!(ex_style & WS_EX_TOOLWINDOW, 0);
        assert_eq!(ex_style & WS_EX_TOPMOST, 0);
    }

    #[test]
    fn owner_window_changes_reposition_find_popup() {
        assert_eq!(
            owner_window_relayout_kind(WM_SIZE),
            Some(OwnerWindowRelayoutKind::Size)
        );
        assert_eq!(
            owner_window_relayout_kind(WM_MOVE),
            Some(OwnerWindowRelayoutKind::Move)
        );
        assert_eq!(
            owner_window_relayout_kind(WM_DPICHANGED),
            Some(OwnerWindowRelayoutKind::DpiChanged)
        );
        assert_eq!(owner_window_relayout_kind(WM_PAINT), None);
    }

    #[test]
    fn failed_find_popup_creation_has_no_child_window_state() {
        let (visible, popup, edit, replacement) =
            find_popup_creation_state(std::ptr::null_mut());
        assert!(!visible);
        assert!(popup.is_null());
        assert!(edit.is_null());
        assert!(replacement.is_null());

        let popup = 1 as HWND;
        assert_eq!(find_popup_creation_state(popup), (true, popup, std::ptr::null_mut(), std::ptr::null_mut()));
    }

    #[test]
    fn find_panel_uses_compact_dpi_scaled_geometry_and_separates_drag_region() {
        let layout = UiLayout::calculate_for_dpi(1100, 760, 96, true);
        let find = layout.find.expect("find layout");
        assert_eq!(find.rect.width(), 292);
        assert_eq!(find.title.height(), 38);
        assert_eq!(find.corner_radius, 10);
        assert!(find.title.contains(find.close.left, find.close.top));
        assert!(!find.title.intersects(find.input));
        assert!(!find.controls.intersects(find.title));
        for control in [
            find.input,
            find.input_repl,
            find.case_r,
            find.regex_r,
            find.replace,
            find.replace_all,
            find.next,
        ] {
            assert!(find.controls.contains(control.left, control.top));
            assert!(find.controls.contains(control.right - 1, control.bottom - 1));
        }
    }

    #[test]
    fn find_popup_position_applies_session_offset_and_keeps_title_visible() {
        let default_position = POINT { x: 600, y: 300 };
        let popup_size = (292, 180);
        let visible = RECT { left: 0, top: 0, right: 1000, bottom: 700 };
        let moved = constrain_find_popup_position(default_position, (60, 40), popup_size, visible);
        assert_eq!((moved.x, moved.y), (660, 340));
        let constrained =
            constrain_find_popup_position(default_position, (300, -500), popup_size, visible);
        assert_eq!((constrained.x, constrained.y), (708, 0));
    }

    #[test]
    fn find_popup_title_is_caption_but_controls_are_client() {
        let find = UiLayout::calculate(1100, 760, true).find.expect("find popup");
        assert_eq!(
            find_popup_hit_test(find, find.title.left + 8, find.title.top + 8),
            HTCAPTION as LRESULT
        );
        for control in [
            find.close,
            find.input,
            find.input_repl,
            find.case_r,
            find.regex_r,
            find.replace,
            find.replace_all,
            find.next,
        ] {
            assert_eq!(
                find_popup_hit_test(find, control.left, control.top),
                HTCLIENT as LRESULT
            );
        }
    }

    #[test]
    fn repeated_ctrl_f_focuses_existing_popup_without_creating_another() {
        assert_eq!(
            find_activation(false, false),
            FindActivation::CreatePopup
        );
        assert_eq!(
            find_activation(true, true),
            FindActivation::FocusExisting
        );
    }

    #[test]
    fn dragged_find_popup_updates_offset_to_constrained_position() {
        let default_position = POINT { x: 600, y: 300 };
        let visible = RECT { left: 0, top: 0, right: 1000, bottom: 700 };
        assert_eq!(
            find_popup_offset_after_move(
                default_position,
                POINT { x: 660, y: 340 },
                (292, 180),
                visible,
            ),
            (60, 40)
        );
        assert_eq!(
            find_popup_offset_after_move(
                default_position,
                POINT { x: 950, y: -200 },
                (292, 180),
                visible,
            ),
            (108, -300)
        );
    }

    #[test]
    fn scintilla_target_messages_match_vendored_interface() {
        assert_eq!(editor::SCI_GETTARGETSTART, 2191);
        assert_eq!(editor::SCI_GETTARGETEND, 2193);
        assert_eq!(editor::SCI_REPLACETARGET, 2194);
        assert_eq!(editor::SCI_REPLACETARGETRE, 2195);
        assert_eq!(editor::SCI_SEARCHINTARGET, 2197);
        assert_eq!(editor::SCI_SETTARGETRANGE, 2686);
    }

    #[test]
    fn window_title_uses_crabpad_prefix_and_active_document_only() {
        assert_eq!(format!("CrabPad — {}", window_title_label(None, false)), "CrabPad — 未命名");
        assert_eq!(format!("CrabPad — {}", window_title_label(Some("notes.sql"), true)), "CrabPad — notes.sql *");
        assert!(!format!("CrabPad — {}", window_title_label(Some("notes.sql"), false)).contains("SNY"));
    }

    #[test]
    fn ui_layout_clamps_narrow_window_without_negative_rects() {
        let l = UiLayout::calculate(360, 220, true);
        for r in [l.title, l.toolbar, l.editor, l.status] {
            assert!(r.right >= r.left);
            assert!(r.bottom >= r.top);
        }
    }

    #[test]
    fn ui_layout_status_regions_are_ordered() {
        let l = UiLayout::calculate(360, 220, false);
        assert!(l.status.left <= l.status.right);
        assert_eq!(l.editor.bottom, l.status.top - UiMetrics::from_dpi(96).editor_inset);
    }

    #[test]
    fn status_layout_right_region_stays_inside_window() {
        for width in [360, 640, 1100] {
            let l = UiLayout::calculate(width, 400, false);
            assert!(l.status_parts.right.left <= l.status_parts.right.right);
            assert!(l.status_parts.right.right <= width);
        }
        let wide = UiLayout::calculate(1100, 400, false);
        assert_eq!(
            wide.status_parts.right.left,
            1100 - 520,
            "状态栏右侧预留 520px（新版设计）"
        );
    }

    #[test]
    fn window_buttons_follow_windows_order_on_right() {
        let l = UiLayout::calculate(1100, 760, false);
        let m = UiMetrics::from_dpi(96);
        assert!(l.window_buttons.minimize.left < l.window_buttons.maximize.left);
        assert!(l.window_buttons.maximize.left < l.window_buttons.close.left);
        // 现代极简：小圆角按钮不占满整列，右侧留 12px，与药丸同视觉带（底边留 4px）
        assert_eq!(l.window_buttons.close.right, 1100 - m.win_btn_margin);
        assert_eq!(l.window_buttons.close.top, m.title_h - m.win_btn_h - 4);
        assert_eq!(l.window_buttons.close.height(), m.win_btn_h);
    }

    #[test]
    fn window_buttons_are_inline_rounded_not_full_height() {
        let m = UiMetrics::from_dpi(192);
        let b = calculate_window_buttons(2000, 0, m.title_h, &m);
        assert!(
            b.close.height() < m.title_h,
            "按钮应小于标题栏高度（悬浮圆角，而非整列）"
        );
        assert_eq!(b.close.top, m.title_h - m.win_btn_h - 4);
        assert!(b.minimize.left > 0);
    }

    #[test]
    fn window_title_shows_file_name_and_dirty_state() {
        assert_eq!(window_title_label(None, false), "未命名");
        assert_eq!(window_title_label(Some("notes.md"), false), "notes.md");
        assert_eq!(window_title_label(Some("notes.md"), true), "notes.md *");
    }

    #[test]
    fn title_bar_reserves_space_for_window_buttons() {
        let l = UiLayout::calculate(1100, 760, false);
        assert!(l.title.width() > l.window_buttons.minimize.width() * 3);
        let metrics = UiMetrics::from_dpi(96);
        assert_eq!(l.title.bottom, metrics.title_h);
    }

    #[test]
    fn title_bar_matches_prototype_dimensions() {
        let metrics = UiMetrics::from_dpi(96);
        assert_eq!(metrics.title_h, 44);
        assert_eq!(metrics.toolbar_h, 42);
        assert_eq!(metrics.status_h, 28);
        assert_eq!(metrics.editor_inset, 8);
        assert_eq!(metrics.ui_font_h, -13);
        assert_eq!(metrics.status_font_h, -11);
        let p = place_popup(
            rect(980, 760, 1030, 800),
            SIZE { cx: 200, cy: 180 },
            rect(0, 0, 1100, 800),
        );
        assert!(p.x >= 0 && p.y >= 0);
        assert!(p.x + 200 <= 1100);
        assert!(p.y + 180 <= 800);
    }

    #[test]
    fn popup_placement_flips_above_anchor_when_needed() {
        let p = place_popup(
            rect(20, 700, 80, 740),
            SIZE { cx: 180, cy: 160 },
            rect(0, 0, 800, 800),
        );
        assert_eq!(p.y, 540);
    }

    #[test]
    fn editor_card_keeps_editor_inside_the_white_surface() {
        let l = UiLayout::calculate(1100, 760, false);
        let metrics = UiMetrics::from_dpi(96);
        assert_eq!(l.editor.left, metrics.editor_inset);
        assert_eq!(l.editor.right, 1100 - metrics.editor_inset);
        assert!(l.editor.top < l.editor.bottom);
    }

    #[test]
    fn compact_chrome_preserves_editor_height_in_default_window() {
        let layout = UiLayout::calculate(1100, 760, false);
        assert!(layout.editor.height() >= 630);
        assert_eq!(layout.editor.top, 94); // 标题 44 + 工具栏 42 + 编辑区留白 8
    }

    #[test]
    fn popup_paint_and_hit_regions_share_the_same_geometry() {
        for dpi in [96, 144, 192] {
            let metrics = popup_metrics(dpi, 8);
            for index in 0..8 {
                let row = popup_item_rect(metrics, index);
                assert!(row.height() > 0);
                assert_eq!(
                    popup_item_at(metrics, row.top + row.height() / 2, 8),
                    Some(index)
                );
                if row.top > 0 {
                    assert_ne!(popup_item_at(metrics, row.top - 1, 8), Some(index));
                }
            }
        }
    }

    #[test]
    fn popup_metrics_scale_width_and_row_height_together() {
        let base = popup_metrics(96, 8);
        let high = popup_metrics(192, 8);
        assert!(high.width > base.width);
        assert!(high.item_h > base.item_h);
        assert!(high.inset > base.inset);
    }

    #[test]
    fn popup_uses_client_coordinates_for_anchor_and_hit_testing() {
        let metrics = popup_metrics(192, 8);
        let anchor = rect(36, 108, 140, 212);
        let items = &[
            ("一", Action::New),
            ("二", Action::Open),
            ("三", Action::Save),
            ("四", Action::CloseTab),
            ("五", Action::Quit),
            ("六", Action::Find),
            ("七", Action::Wrap),
            ("八", Action::DarkMode),
        ];
        let popup = popup_client_rect(anchor, metrics, items, 2880, 1800);
        assert_eq!(popup.left, anchor.left);
        assert_eq!(popup.top, anchor.bottom);
        let local_y = popup.top + popup_item_rect(metrics, 3).top + 4;
        assert_eq!(popup_item_at(metrics, local_y - popup.top, 8), Some(3));
    }

    #[test]
    fn popup_separator_does_not_consume_a_full_button_row() {
        let items = [
            ("上方", Action::New),
            ("-", Action::Sep),
            ("下方", Action::Save),
        ];
        let metrics = popup_metrics(96, items.len());
        let separator = popup_row_rect(metrics, &items, 1);
        let item = popup_row_rect(metrics, &items, 2);
        assert!(separator.height() < metrics.item_h);
        assert!(item.top < metrics.inset + metrics.item_h * 2);
        assert_eq!(
            popup_item_at_items(metrics, &items, item.top + item.height() / 2),
            Some(2)
        );
    }

    #[test]
    fn popup_hit_testing_skips_separator_and_returns_real_item_index() {
        let items = [
            ("上方", Action::New),
            ("-", Action::Sep),
            ("下方", Action::Save),
        ];
        let metrics = popup_metrics(96, items.len());
        let separator = popup_row_rect(metrics, &items, 1);
        assert_eq!(
            popup_item_at_items(metrics, &items, separator.top + separator.height() / 2),
            None
        );
        let item = popup_row_rect(metrics, &items, 2);
        assert_eq!(
            popup_item_at_items(metrics, &items, item.top + item.height() / 2),
            Some(2)
        );
    }

    #[test]
    fn native_menu_command_maps_back_to_original_item_index() {
        assert_eq!(native_menu_item_index(5000, 4), Some(0));
        assert_eq!(native_menu_item_index(5003, 4), Some(3));
        assert_eq!(native_menu_item_index(4999, 4), None);
        assert_eq!(native_menu_item_index(5004, 4), None);
    }

    #[test]
    fn paint_copy_region_is_clamped_to_client_area() {
        let first = paint_copy_rect(rect(-5, 20, 120, 90), 100, 80);
        assert_eq!(
            (first.left, first.top, first.right, first.bottom),
            (0, 20, 100, 80)
        );
        let second = paint_copy_rect(rect(10, 10, 10, 10), 100, 80);
        assert_eq!(
            (second.left, second.top, second.right, second.bottom),
            (0, 0, 100, 80)
        );
    }

    #[test]
    fn menu_highlight_is_inside_the_same_toolbar_button_as_hit_testing() {
        for dpi in [96, 144, 192] {
            let metrics = UiMetrics::from_dpi(dpi);
            let layout = UiLayout::calculate_for_dpi(1100, 760, dpi, false);
            for button in layout.menu_buttons {
                let highlight = rect(
                    button.left + 2,
                    button.top + (button.height() - metrics.menu_bh) / 2,
                    button.left + metrics.menu_bw - 4,
                    button.top + (button.height() - metrics.menu_bh) / 2 + metrics.menu_bh,
                );
                assert!(button.contains(highlight.left, highlight.top));
                assert!(button.contains(highlight.right - 1, highlight.bottom - 1));
            }
        }
    }

    #[test]
    fn line_spacing_actions_map_to_explicit_choices() {
        assert_eq!(line_spacing_index(Action::LineSpacing1), Some(0));
        assert_eq!(line_spacing_index(Action::LineSpacing15), Some(1));
        assert_eq!(line_spacing_index(Action::LineSpacing2), Some(2));
        assert_eq!(line_spacing_index(Action::Wrap), None);
        assert_eq!(line_spacing_label(0), "1 倍行距");
        assert_eq!(line_spacing_label(1), "1.5 倍行距");
        assert_eq!(line_spacing_label(2), "2 倍行距");
    }

    #[test]
    fn title_tabs_fit_all_when_enough_room() {
        let layout = calculate_title_tabs(70, 600, 0, 44, 30, 6, 26, 26, &[100, 120, 90], 1);
        assert_eq!(layout.visible.len(), 3);
        assert!(layout.hidden.is_empty());
        assert!(layout.overflow.width() == 0);
        assert!(layout.plus.left > 0);
        // 不重叠且都在可用区间内
        for pair in layout.visible.windows(2) {
            assert!(pair[0].rect.right <= pair[1].rect.left);
        }
        assert!(layout.visible.last().unwrap().rect.right <= layout.plus.left);
    }

    #[test]
    fn title_tabs_overflow_keeps_active_visible() {
        // 空间只够放两个标签，active=4 必须可见 → 前面的标签溢出
        let widths = [100, 100, 100, 100, 100];
        let layout = calculate_title_tabs(70, 300, 0, 44, 30, 6, 26, 26, &widths, 4);
        let visible_indices: Vec<usize> = layout.visible.iter().map(|s| s.index).collect();
        assert!(visible_indices.contains(&4), "active 标签必须可见");
        assert!(!layout.hidden.is_empty());
        assert!(layout.overflow.width() > 0, "需要溢出按钮");
        assert!(layout.visible.last().unwrap().rect.right <= layout.overflow.left);
    }

    #[test]
    fn title_tabs_empty_produces_no_tabs() {
        let layout = calculate_title_tabs(70, 600, 0, 44, 30, 6, 26, 26, &[], 0);
        assert!(layout.visible.is_empty());
        assert!(layout.hidden.is_empty());
    }

    #[test]
    fn preview_cut_truncates_at_newline_boundary() {
        let bytes = b"line1\nline2\nline3\n";
        // max 落在 line2 中间，应截断到其前一个换行（含该换行）
        let cut = preview_cut(bytes, 12);
        assert!(cut <= bytes.len());
        assert_eq!(&bytes[..cut], b"line1\nline2\n");
        // 无换行时截断到 max 本身
        let flat = b"abcdefghij";
        assert_eq!(preview_cut(flat, 5), 5);
        // 小于 max 时原样返回长度
        assert_eq!(preview_cut(b"abc", 100), 3);
    }

    #[test]
    fn argb_converts_bgr_to_opaque_argb() {
        // GDI BGR → GDI+ ARGB，alpha 固定 0xFF
        assert_eq!(argb(0x806F71), 0xFF716F80); // c_text2
        assert_eq!(argb(0xF6F2EE), 0xFFEEF2F6); // chrome
        assert_eq!(argb(0x000000), 0xFF000000); // 黑
        assert_eq!(argb(0x0000FF), 0xFFFF0000); // 纯红
    }

    #[test]
    fn title_tab_pill_sits_low_in_title_bar() {
        let l = calculate_title_tabs(70, 600, 0, 44, 26, 6, 26, 26, &[100], 0);
        let r = l.visible[0].rect;
        // 药丸「下贴」：底部留 4px（44 - 26 - 4 = 14），视觉重心偏下
        assert_eq!(r.top, 14, "标签药丸应下贴标题栏底部（留 4px）");
        assert_eq!(r.height(), 26);
        assert_eq!(l.plus.top, r.top, "＋按钮与药丸顶部对齐");
    }

    #[test]
    fn plus_button_follows_tab_queue_not_window_buttons() {
        // right=600 足够放下 3 个标签；＋ 应紧跟队尾，而非固定在最右（窗口按钮旁）
        let l = calculate_title_tabs(70, 600, 0, 44, 26, 6, 24, 24, &[100, 90, 80], 0);
        let last = l.visible.last().unwrap();
        assert_eq!(l.plus.left, last.rect.right + 6, "＋应紧跟标签队尾（+gap）");
        assert!(l.plus.right < 600, "＋不应固定堆叠在最右（窗口按钮旁）");
        assert_eq!(l.overflow.width(), 0, "空间足够时不应出现溢出按钮");
    }

    // ===== UI 还原度回归断言（2026-08-27 起） =====
    // 目的：把已修复的还原度 bug 固化为可持续的数字合约，替代肉眼逐屏比对。

    #[test]
    fn status_bar_always_pinned_to_client_bottom() {
        // 覆盖普通/最大化/超宽尺寸：状态栏必须贴客户区底、高度恒为 status_h、不越界
        for (w, h) in [(520, 420), (1100, 760), (1920, 1040), (2560, 1400)] {
            for dpi in [96, 144, 192] {
                for find_visible in [false, true] {
                    let l = UiLayout::calculate_for_dpi(w, h, dpi, find_visible);
                    let m = UiMetrics::from_dpi(dpi);
                    assert_eq!(l.status.bottom, h, "状态栏必须贴客户区底 ({}x{} @{})", w, h, dpi);
                    assert_eq!(l.status.height(), m.status_h, "状态栏高度恒为 status_h");
                    assert!(l.status.right <= w, "状态栏不越出客户区右缘");
                }
            }
        }
    }

    #[test]
    fn editor_never_overlaps_status_bar_across_dpi_and_size() {
        for (w, h) in [(520, 420), (1100, 760), (1920, 1040)] {
            for dpi in [96, 144, 192] {
                let l = UiLayout::calculate_for_dpi(w, h, dpi, false);
                assert!(l.editor.bottom <= l.status.top, "编辑区不得覆盖状态栏");
                assert!(l.editor.bottom >= l.toolbar.bottom, "编辑区不得覆盖工具栏");
            }
        }
    }

    #[test]
    fn tab_max_width_scales_with_dpi_and_caps_title() {
        // tab_max_w 是文件名截断上限：96dpi 基线 360，随 DPI 单调放大
        let m96 = UiMetrics::from_dpi(96);
        let m144 = UiMetrics::from_dpi(144);
        let m192 = UiMetrics::from_dpi(192);
        assert_eq!(m96.tab_max_w, 360, "96dpi 标签最大宽度基线");
        assert!(m144.tab_max_w > m96.tab_max_w);
        assert!(m192.tab_max_w > m144.tab_max_w);
    }

    #[test]
    fn window_buttons_stay_inside_title_bar_all_dpi() {
        for dpi in [96, 144, 192] {
            let m = UiMetrics::from_dpi(dpi);
            for width in [520, 1100, 1920] {
                let b = calculate_window_buttons(width, 0, m.title_h, &m);
                for r in [b.minimize, b.maximize, b.close] {
                    assert!(r.left >= 0, "窗口按钮不越出左缘");
                    assert!(r.right <= width, "窗口按钮不越出右缘");
                    assert!(r.top >= 0 && r.bottom <= m.title_h, "窗口按钮位于标题栏内");
                }
                // 顺序：min < max < close，且互不重叠
                assert!(b.minimize.right <= b.maximize.left);
                assert!(b.maximize.right <= b.close.left);
            }
        }
    }

    #[test]
    fn design_baseline_metrics_are_pinned() {
        // 设计令牌基线（96dpi）：与原型逐字段对齐，任何改动需同步设计稿
        let m = UiMetrics::from_dpi(96);
        assert_eq!(m.title_h, 44);
        assert_eq!(m.toolbar_h, 42);
        assert_eq!(m.status_h, 28);
        assert_eq!(m.editor_inset, 8);
        assert_eq!(m.tab_pill_h, 26);
        assert_eq!(m.tab_max_w, 360);
        assert_eq!(m.win_btn_w, 46);
        assert_eq!(m.win_btn_h, 32);
        assert_eq!(m.ui_font_h, -13);
        assert_eq!(m.status_font_h, -11);
    }

    #[test]
    fn accent_color_consistent_between_gdi_and_gdiplus_light_theme() {
        // 同一主题下，GDI 强调色经 argb() 转换后必须等于 GDI+ 强调色
        let gdi_accent = chrome(false).3;
        let gdiplus_accent = chrome_a(false).4;
        assert_eq!(argb(gdi_accent), gdiplus_accent, "浅色强调色在 GDI 与 GDI+ 间漂移");
    }

    #[test]
    fn accent_color_consistent_between_gdi_and_gdiplus_dark_theme() {
        let gdi_accent = chrome(true).3;
        let gdiplus_accent = chrome_a(true).4;
        assert_eq!(argb(gdi_accent), gdiplus_accent, "深色强调色在 GDI 与 GDI+ 间漂移");
    }

    #[test]
    fn fill_rounded_pixels_match_rounded_geometry_offscreen() {
        // 离屏渲染像素采样地基：验证 GDI+ 圆角矩形在内存 DC 上可绘制、可读像素，
        // 且圆角外角部为背景色、内部为填充色（圆角几何正确）。
        unsafe {
            let mut token = 0usize;
            let input = GdiplusStartupInput {
                gdiplus_version: 1,
                debug_event_callback: std::ptr::null_mut(),
                suppress_background_thread: 0,
                suppress_external_codecs: 0,
            };
            GdiplusStartup(&mut token, &input, std::ptr::null_mut());

            let screen = GetDC(std::ptr::null_mut());
            let hdc = CreateCompatibleDC(screen);
            let bmp = CreateCompatibleBitmap(screen, 32, 32);
            let old = SelectObject(hdc, bmp);
            // 黑底
            let black = CreateSolidBrush(0x0000_0000);
            let full = rect(0, 0, 32, 32);
            FillRect(hdc, &full, black);
            DeleteObject(black);

            // 白色圆角矩形（半径 8）铺满 32x32
            let g = Gfx::from_hdc(hdc).expect("gdi+ graphics");
            let white = solid(0xFFFF_FFFF);
            g.fill_rounded(white, 0.0, 0.0, 32.0, 32.0, 8.0);
            GdipDeleteBrush(white);
            GdipDeleteGraphics(g.g);

            // GetPixel 返回 COLORREF（0x00BBGGRR）：白=0x00FFFFFF，黑=0x00000000
            let center = GetPixel(hdc, 16, 16);
            let corner = GetPixel(hdc, 1, 1);
            assert_eq!(center, 0x00FF_FFFF, "圆角矩形中心应为白色");
            assert_eq!(corner, 0x0000_0000, "圆角外角部应露出黑底");

            SelectObject(hdc, old);
            DeleteObject(bmp);
            DeleteDC(hdc);
            ReleaseDC(std::ptr::null_mut(), screen);
            GdiplusShutdown(token);
        }
    }

    #[test]
    fn dwrite_gfx_renders_offscreen_and_pixels_are_readable() {
        // D2D/DirectWrite 离屏探针：验证 Gfx::begin 可绑定内存 DC、fill_rounded 可绘制、
        // end() 提交后 GetPixel 可读回像素——这是真实 UI 元素像素断言的可行性地基。
        unsafe {
            let screen = GetDC(std::ptr::null_mut());
            let hdc = CreateCompatibleDC(screen);
            let bmp = CreateCompatibleBitmap(screen, 64, 64);
            let old = SelectObject(hdc, bmp);
            let area = rect(0, 0, 64, 64);
            // 黑底（模拟标题栏底色）
            let black = CreateSolidBrush(0x0000_0000);
            FillRect(hdc, &area, black);
            DeleteObject(black);

            let Some(mut g) = dwrite::Gfx::begin(hdc, area, 13.0, 11.0) else {
                SelectObject(hdc, old);
                DeleteObject(bmp);
                DeleteDC(hdc);
                ReleaseDC(std::ptr::null_mut(), screen);
                panic!("dwrite::Gfx::begin 无法绑定内存 DC");
            };
            // 白色圆角矩形铺满
            g.fill_rounded(0xFFFF_FFFF, 0.0, 0.0, 64.0, 64.0, 8.0);
            g.end();

            let center = GetPixel(hdc, 32, 32);
            let corner = GetPixel(hdc, 1, 1);
            assert_eq!(center, 0x00FF_FFFF, "D2D 圆角矩形中心应为白色");
            assert_eq!(corner, 0x0000_0000, "D2D 圆角外角部应露出黑底");

            SelectObject(hdc, old);
            DeleteObject(bmp);
            DeleteDC(hdc);
            ReleaseDC(std::ptr::null_mut(), screen);
        }
    }

    #[test]
    fn active_tab_extends_seamlessly_below_title_bar() {
        // 真实 UI 元素像素断言：激活标签白色药丸须向下越界延伸、与编辑卡片同色融合（无灰缝），
        // 底部压 accent 签名线。直接调用与 paint 同源的 draw_active_tab。
        unsafe {
            let screen = GetDC(std::ptr::null_mut());
            let hdc = CreateCompatibleDC(screen);
            let bmp = CreateCompatibleBitmap(screen, 200, 60);
            let old = SelectObject(hdc, bmp);
            let area = rect(0, 0, 200, 60);
            // 标题栏灰底（浅色 chrome）
            let chrome_brush = CreateSolidBrush(CHROME);
            FillRect(hdc, &area, chrome_brush);
            DeleteObject(chrome_brush);

            let Some(mut g) = dwrite::Gfx::begin(hdc, area, 13.0, 11.0) else {
                SelectObject(hdc, old);
                DeleteObject(bmp);
                DeleteDC(hdc);
                ReleaseDC(std::ptr::null_mut(), screen);
                panic!("dwrite::Gfx::begin 失败");
            };
            let (_a_chrome, _a_white, _a_hover, _a_border, a_accent, a_editor) = chrome_a(false);
            let tab = rect(20, 14, 120, 40); // 药丸 top=14, height=26
            let title_bottom = 44;
            draw_active_tab(&mut g, tab, title_bottom, a_editor, a_accent);
            g.end();

            // COLORREF = 0x00BBGGRR；白=0x00FFFFFF，浅灰chrome=0x00F6F2EE，浅蓝accent=0x00E87526
            assert_eq!(GetPixel(hdc, 70, 20), 0x00FF_FFFF, "激活标签体应为白色");
            assert_eq!(GetPixel(hdc, 70, 48), 0x00FF_FFFF, "激活标签应向下无缝延伸（越过标题栏底）");
            assert_eq!(GetPixel(hdc, 70, 55), 0x00F6_F2EE, "延伸范围之外应为灰底");
            assert_eq!(GetPixel(hdc, 70, 42), 0x00E8_7526, "激活标签底部签名线应为强调色");

            SelectObject(hdc, old);
            DeleteObject(bmp);
            DeleteDC(hdc);
            ReleaseDC(std::ptr::null_mut(), screen);
        }
    }
}

// ---------- 菜单与动作 ----------
#[derive(Clone, Copy, PartialEq, Eq)]
enum MenuId {
    File,
    Edit,
    Format,
    View,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    New,
    Open,
    Save,
    SaveAs,
    CloseTab,
    Quit,
    Undo,
    Redo,
    Find,
    JsonFormat,
    JsonMinify,
    SqlFormat,
    Wrap,
    EncAuto,
    EncUtf8,
    EncGbk,
    EncUtf16Le,
    EncUtf16Be,
    Font12,
    Font14,
    Font16,
    Font18,
    Font20,
    Font24,
    FontDecr,
    FontIncr,
    LineSpacing1,
    LineSpacing15,
    LineSpacing2,
    DarkMode,
    Sep,
}

const FILE_MENU: &[(&str, Action)] = &[
    ("新建", Action::New),
    ("打开…", Action::Open),
    ("保存", Action::Save),
    ("另存为…", Action::SaveAs),
    ("-", Action::Sep),
    ("关闭文档", Action::CloseTab),
    ("退出", Action::Quit),
    ("-", Action::Sep),
    ("编码：自动检测", Action::EncAuto),
    ("编码：UTF-8", Action::EncUtf8),
    ("编码：GBK", Action::EncGbk),
    ("编码：UTF-16LE", Action::EncUtf16Le),
    ("编码：UTF-16BE", Action::EncUtf16Be),
];
const EDIT_MENU: &[(&str, Action)] = &[
    ("撤销", Action::Undo),
    ("重做", Action::Redo),
    ("-", Action::Sep),
    ("查找…", Action::Find),
];
const FORMAT_MENU: &[(&str, Action)] = &[("SQL 格式化", Action::SqlFormat)];
const JSON_MENU: &[(&str, Action)] = &[
    ("JSON 格式化", Action::JsonFormat),
    ("JSON 压缩", Action::JsonMinify),
];
const ALL_FORMAT_MENU: &[(&str, Action)] = &[
    ("SQL 格式化", Action::SqlFormat),
    ("JSON 格式化", Action::JsonFormat),
    ("JSON 压缩", Action::JsonMinify),
];
const VIEW_MENU: &[(&str, Action)] = &[
    ("自动换行", Action::Wrap),
    ("深色模式", Action::DarkMode),
    ("-", Action::Sep),
    ("1 倍行距", Action::LineSpacing1),
    ("1.5 倍行距", Action::LineSpacing15),
    ("2 倍行距", Action::LineSpacing2),
    ("-", Action::Sep),
    ("字号 12", Action::Font12),
    ("字号 14", Action::Font14),
    ("字号 16", Action::Font16),
    ("字号 18", Action::Font18),
    ("字号 20", Action::Font20),
    ("字号 24", Action::Font24),
];

fn menu_items(m: MenuId) -> &'static [(&'static str, Action)] {
    match m {
        MenuId::File => FILE_MENU,
        MenuId::Edit => EDIT_MENU,
        MenuId::Format => FORMAT_MENU,
        MenuId::View => VIEW_MENU,
    }
}

fn format_menu_items(fmt: Option<Format>) -> &'static [(&'static str, Action)] {
    match fmt {
        Some(Format::Json) => JSON_MENU,
        Some(Format::Plain) | None => ALL_FORMAT_MENU,
        _ => FORMAT_MENU,
    }
}

fn menu_label(m: MenuId) -> &'static str {
    match m {
        MenuId::File => "文件",
        MenuId::Edit => "编辑",
        MenuId::Format => "格式",
        MenuId::View => "视图",
    }
}

fn menu_index(m: MenuId) -> usize {
    match m {
        MenuId::File => 0,
        MenuId::Edit => 1,
        MenuId::Format => 2,
        MenuId::View => 3,
    }
}

// ---------- Scintilla 通知 ----------
#[repr(C)]
struct SciNotifyHeader {
    hwnd_from: *mut c_void,
    id_from: usize,
    code: u32,
}

#[repr(C)]
#[allow(dead_code)]
struct SCNotification {
    nmhdr: SciNotifyHeader,
    position: isize,
    ch: c_int,
    modifiers: c_int,
    modification_type: c_int,
    text: *const c_char,
    length: isize,
    lines_added: isize,
    message: c_int,
    w_param: usize,
    l_param: isize,
    line: isize,
    fold_level_now: c_int,
    fold_level_prev: c_int,
    margin: c_int,
    list_type: c_int,
    x: c_int,
    y: c_int,
    token: c_int,
    annotation_lines_added: isize,
    updated: c_int,
    list_completion_method: c_int,
    character_source: c_int,
}

const SCN_STYLENEEDED: u32 = 2000;
const SCN_SAVEPOINTREACHED: u32 = 2002;
const SCN_SAVEPOINTLEFT: u32 = 2003;
const SCN_UPDATEUI: u32 = 2007;

// ---------- FFI ----------
#[link(name = "gdiplus")]
unsafe extern "system" {
    fn GdiplusStartup(
        token: *mut usize,
        input: *const GdiplusStartupInput,
        output: *mut *mut c_void,
    ) -> c_int;
    fn GdiplusShutdown(token: usize);
    fn GdipCreateFromHDC(hdc: HDC, graphics: *mut *mut c_void) -> c_int;
    fn GdipDeleteGraphics(graphics: *mut c_void) -> c_int;
    fn GdipCreateSolidFill(color: u32, brush: *mut *mut c_void) -> c_int;
    fn GdipDeleteBrush(brush: *mut c_void) -> c_int;
    fn GdipCreatePen1(color: u32, width: f32, unit: c_int, pen: *mut *mut c_void) -> c_int;
    fn GdipDeletePen(pen: *mut c_void) -> c_int;
    fn GdipDrawLine(g: *mut c_void, pen: *mut c_void, x1: f32, y1: f32, x2: f32, y2: f32) -> c_int;
    fn GdipDrawArc(
        g: *mut c_void,
        pen: *mut c_void,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        start_angle: f32,
        sweep_angle: f32,
    ) -> c_int;
    fn GdipCreatePath(brush_mode: c_int, path: *mut *mut c_void) -> c_int;
    fn GdipDeletePath(path: *mut c_void) -> c_int;
    fn GdipAddPathArc(
        path: *mut c_void,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        start: f32,
        sweep: f32,
    ) -> c_int;
    fn GdipClosePathFigure(path: *mut c_void) -> c_int;
    fn GdipFillPath(g: *mut c_void, brush: *mut c_void, path: *mut c_void) -> c_int;
    fn GdipDrawPath(g: *mut c_void, pen: *mut c_void, path: *mut c_void) -> c_int;
    fn GdipCreateBitmapFromScan0(
        width: c_int,
        height: c_int,
        stride: c_int,
        format: c_int,
        scan0: *mut c_void,
        bitmap: *mut *mut c_void,
    ) -> c_int;
    fn GdipGetImageGraphicsContext(image: *mut c_void, graphics: *mut *mut c_void) -> c_int;
    fn GdipCreateHICONFromBitmap(bitmap: *mut c_void, hicon: *mut *mut c_void) -> c_int;
    fn GdipDisposeImage(image: *mut c_void) -> c_int;
}

#[repr(C)]
struct GdiplusStartupInput {
    gdiplus_version: u32,
    debug_event_callback: *mut c_void,
    suppress_background_thread: i32,
    suppress_external_codecs: i32,
}

#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmSetWindowAttribute(hwnd: HWND, attr: u32, value: *const c_void, size: u32) -> i32;
    fn DwmExtendFrameIntoClientArea(hwnd: HWND, margins: *const MARGINS) -> i32;
}

#[repr(C)]
struct MARGINS {
    left: i32,
    right: i32,
    top: i32,
    bottom: i32,
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn DragAcceptFiles(hwnd: HWND, accept: i32);
    fn DragQueryFileW(hdrop: *mut c_void, file: u32, buf: *mut u16, size: u32) -> u32;
    fn DragFinish(hdrop: *mut c_void);
}

#[link(name = "scintilla", kind = "static")]
unsafe extern "C" {
    fn Scintilla_RegisterClasses(hInstance: *mut c_void) -> c_int;
}

const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
const DWMWCP_ROUND: i32 = 2;

// ---------- GDI+ 小封装 ----------
struct Gfx {
    g: *mut c_void,
}

impl Gfx {
    fn from_hdc(hdc: HDC) -> Option<Gfx> {
        let mut g: *mut c_void = std::ptr::null_mut();
        unsafe {
            if GdipCreateFromHDC(hdc, &mut g) == 0 {
                Some(Gfx { g })
            } else {
                None
            }
        }
    }
    fn from_graphics(g: *mut c_void) -> Gfx {
        Gfx { g }
    }
    /// 圆角矩形路径（GDI+ 扁平 API 无圆角矩形，用 4 段圆弧拼）
    fn rounded_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> *mut c_void {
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
    fn fill_rounded(&self, brush: *mut c_void, x: f32, y: f32, w: f32, h: f32, r: f32) {
        let path = Self::rounded_path(x, y, w, h, r);
        unsafe {
            GdipFillPath(self.g, brush, path);
        }
        unsafe {
            GdipDeletePath(path);
        }
    }
    fn stroke_rounded(&self, p: *mut c_void, x: f32, y: f32, w: f32, h: f32, r: f32) {
        let path = Self::rounded_path(x, y, w, h, r);
        unsafe {
            GdipDrawPath(self.g, p, path);
        }
        unsafe {
            GdipDeletePath(path);
        }
    }
    fn line(&self, pen: *mut c_void, x1: f32, y1: f32, x2: f32, y2: f32) {
        unsafe {
            GdipDrawLine(self.g, pen, x1, y1, x2, y2);
        }
    }
}

fn solid(color: u32) -> *mut c_void {
    let mut b: *mut c_void = std::ptr::null_mut();
    unsafe {
        GdipCreateSolidFill(color, &mut b);
    }
    b
}
fn pen(color: u32, width: f32) -> *mut c_void {
    let mut p: *mut c_void = std::ptr::null_mut();
    unsafe {
        GdipCreatePen1(color, width, 0, &mut p);
    }
    p
}

/// GDI BGR → GDI+ ARGB（不透明）。GDI+ 字节序为 AARRGGBB，与 GDI 的 BBGGRR 相反；
/// 直接把 GDI 常量喂给 GDI+ 会得到 alpha=0（完全透明），导致图标“消失”。
fn argb(bgr: u32) -> u32 {
    0xFF000000 | ((bgr & 0xFF) << 16) | (bgr & 0xFF00) | ((bgr >> 16) & 0xFF)
}

// ---------- 应用状态 ----------
struct Tab {
    path: Option<PathBuf>,
    title: String,
    fmt: Format,
    editor: Editor,
    dirty: bool,
    read_only: bool,
    preview_only: bool,
    /// 打开时的原始字节（编码切换时重新解码，解决乱码）
    raw: Vec<u8>,
    /// 当前编码（自动检测或手动选择）
    encoding: Encoding,
    /// 原文件是否带 BOM（保存时保留）
    had_bom: bool,
}

struct App {
    hwnd: HWND,
    hinst: windows_sys::Win32::Foundation::HINSTANCE,
    tabs: Vec<Tab>,
    active: usize,
    dpi: u32,
    ui_font: HFONT,
    ui_semibold: HFONT,
    status_font: HFONT,
    wrap: bool,
    line_spacing: usize,
    dark: bool,
    maximized: bool,
    find_focused: bool,
    find_failed: bool,
    font_size: i32,
    find_visible: bool,
    find_popup_offset: (i32, i32),
    find_popup: HWND,
    find_edit: HWND,
    find_edit_repl: HWND,
    find_match_case: bool,
    find_regex: bool,
    goto_hwnd: HWND,
    recents: Vec<PathBuf>,
    popup_menu: Option<MenuId>,
    hover_menu: Option<MenuId>,
    hover_window_button: Option<u8>,
    hover_title_tab: Option<usize>,
    hover_title_close: Option<usize>,
    hover_title_plus: bool,
    hover_title_overflow: bool,
    hover_find_next: bool,
    hover_find_close: bool,
    hover_find_replace: bool,
    hover_find_replace_all: bool,
    hover_find_case: bool,
    hover_find_regex: bool,
    status: String,
    _gdi_token: usize,
}

impl App {
    fn refresh_dpi(&mut self, dpi: u32) {
        let dpi = dpi.max(96);
        if dpi == self.dpi {
            return;
        }
        let (ui_font, ui_semibold, status_font) = create_ui_fonts(dpi);
        unsafe {
            DeleteObject(self.ui_font);
            DeleteObject(self.ui_semibold);
            DeleteObject(self.status_font);
            if !self.find_edit.is_null() {
                SendMessageW(self.find_edit, WM_SETFONT, ui_font as WPARAM, 1);
                let margin = find_edit_margin(dpi);
                SendMessageW(
                    self.find_edit,
                    EM_SETMARGINS,
                    EC_LEFTMARGIN | EC_RIGHTMARGIN,
                    edit_margin_lparam(margin),
                );
            }
            if !self.find_edit_repl.is_null() {
                SendMessageW(self.find_edit_repl, WM_SETFONT, ui_font as WPARAM, 1);
                let margin = find_edit_margin(dpi);
                SendMessageW(
                    self.find_edit_repl,
                    EM_SETMARGINS,
                    EC_LEFTMARGIN | EC_RIGHTMARGIN,
                    edit_margin_lparam(margin),
                );
            }
        }
        self.dpi = dpi;
        self.ui_font = ui_font;
        self.ui_semibold = ui_semibold;
        self.status_font = status_font;
        for tab in &self.tabs {
            tab.editor.set_font_size(self.font_size as isize);
            let margin = (46.0 * dpi as f32 / 96.0).round() as isize;
            tab.editor.set_margin_width(margin);
        }
        self.layout();
        self.invalidate();
    }

    fn active_tab(&mut self) -> Option<&mut Tab> {
        self.tabs.get_mut(self.active)
    }

    fn new_tab(
        &mut self,
        title: String,
        path: Option<PathBuf>,
        fmt: Format,
        text: &str,
        read_only: bool,
        preview_only: bool,
        encoding: Encoding,
        raw: Vec<u8>,
        had_bom: bool,
    ) {
        if should_close_find_for_document_change() && self.find_visible {
            self.close_find();
        }
        unsafe {
            let Some(editor) = Editor::create(self.hwnd, self.hinst) else {
                return;
            };
            // 子类化 Scintilla 窗口接收通知
            let p: WndProc = sci_proc;
            let orig = SetWindowLongPtrW(editor.hwnd, GWLP_WNDPROC, p as usize as isize);
            set_orig(editor.hwnd, std::mem::transmute::<isize, WndProc>(orig));
            SetWindowLongPtrW(editor.hwnd, GWLP_USERDATA, self.hwnd as isize);
            let idx = self.tabs.len();
            self.tabs.push(Tab {
                path,
                title,
                fmt,
                editor,
                dirty: false,
                read_only,
                preview_only,
                raw,
                encoding,
                had_bom,
            });
            let ed = self.tabs[idx].editor;
            ed.setup_theme(self.dark);
            ed.setup_styles(fmt, self.dark);
            ed.setup_indicators(0xFF7A00); // 命中高亮主题色（ARGB bgr: 0x007AFF 蓝）
            ed.set_font_size(self.font_size as isize);
            ed.set_margin_width((46.0 * self.dpi as f32 / 96.0).round() as isize);
            ed.send(editor::SCI_SETREADONLY, if read_only { 1 } else { 0 }, 0);
            ed.send(
                editor::SCI_SETWRAPMODE,
                if self.wrap {
                    editor::SC_WRAP_WORD as usize
                } else {
                    editor::SC_WRAP_NONE as usize
                },
                0,
            );
            ed.set_text(text, fmt);
            self.active = idx;
            self.show_active_editor();
            self.layout();
            self.sync_window_text();
            self.invalidate();
        }
    }

    fn open_path(&mut self, path: PathBuf) {
        if should_close_find_for_document_change() && self.find_visible {
            self.close_find();
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "未命名".into());
        let fmt = lang::detect(Some(&path));
        match std::fs::metadata(&path) {
            Ok(m) => {
                // 大文件：只载前 8 MB（行边界截断）做只读预览
                const PREVIEW_MAX: u64 = 8 * 1024 * 1024;
                let read_only = m.len() > EDIT_MAX;
                let mut bytes = std::fs::read(&path).unwrap_or_default();
                let mut previewed = false;
                if m.len() > PREVIEW_MAX {
                    let cut = preview_cut(&bytes, PREVIEW_MAX as usize);
                    bytes.truncate(cut);
                    previewed = true;
                }
                // 自动检测编码（BOM 优先 → chardetng 内容检测），乱码可事后手动切换
                let (enc, had_bom) = Encoding::detect(&bytes);
                let text = enc.decode(&bytes);
                self.new_tab(
                    name,
                    Some(path.clone()),
                    fmt,
                    &text,
                    read_only || previewed,
                    previewed,
                    enc,
                    bytes,
                    had_bom,
                );
                self.push_recent(path);
                if previewed {
                    self.status = format!(
                        "大文件：已载入前 8 MB（只读预览，共 {} MB）",
                        m.len() / 1048576
                    );
                    self.invalidate();
                }
            }
            Err(e) => {
                self.status = format!("打开失败：{e}");
                self.invalidate();
            }
        }
    }

    fn push_recent(&mut self, path: PathBuf) {
        self.recents.retain(|p| p != &path);
        self.recents.insert(0, path);
        self.recents.truncate(6);
    }

    /// 切换/重检编码：从原始字节重新解码（解决乱码）
    fn set_encoding(&mut self, enc: Encoding) {
        let Some(idx) = (self.active < self.tabs.len()).then_some(self.active) else {
            return;
        };
        self.tabs[idx].encoding = enc;
        if !self.tabs[idx].raw.is_empty() {
            let text = enc.decode(&self.tabs[idx].raw);
            let fmt = self.tabs[idx].fmt;
            self.tabs[idx].editor.set_text(&text, fmt);
            self.tabs[idx].dirty = false;
            self.tabs[idx].editor.send(editor::SCI_SETSAVEPOINT, 0, 0);
        }
        self.status = format!("编码：{}", enc.name());
        self.invalidate();
    }

    fn open_dialog(&mut self) {
        if let Some(p) = rfd::FileDialog::new()
            .add_filter("文本", &["txt", "md", "markdown", "json", "log", "sql"])
            .add_filter("所有文件", &["*"])
            .pick_file()
        {
            self.open_path(p);
        }
    }

    fn save_active(&mut self) -> bool {
        let Some(path) = self.active_tab().and_then(|t| t.path.clone()) else {
            return self.save_as();
        };
        self.save_to(path)
    }

    fn save_as(&mut self) -> bool {
        let default_name = self
            .active_tab()
            .map(|t| t.title.clone())
            .unwrap_or_else(|| "未命名.txt".into());
        let Some(p) = rfd::FileDialog::new()
            .set_file_name(&default_name)
            .add_filter("纯文本 (*.txt)", &["txt"])
            .add_filter("Markdown (*.md)", &["md", "markdown"])
            .add_filter("JSON (*.json)", &["json"])
            .add_filter("SQL (*.sql)", &["sql"])
            .add_filter("日志 (*.log)", &["log"])
            .add_filter("所有文件 (*.*)", &["*"])
            .save_file()
        else {
            return false;
        };
        self.save_to(p)
    }

    fn save_to(&mut self, path: PathBuf) -> bool {
        let Some(idx) = (self.active < self.tabs.len()).then_some(self.active) else {
            return false;
        };
        let text = self.tabs[idx].editor.get_text();
        // 按所选编码写出（保留原 BOM）
        let enc = self.tabs[idx].encoding;
        let mut out = enc.encode(&text);
        if self.tabs[idx].had_bom {
            if let Some(bom) = enc.bom_bytes() {
                let mut v = bom.to_vec();
                v.extend_from_slice(&out);
                out = v;
            }
        }
        match std::fs::write(&path, &out) {
            Ok(()) => {
                let title = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| self.tabs[idx].title.clone());
                self.tabs[idx].path = Some(path.clone());
                self.tabs[idx].title = title;
                self.tabs[idx].dirty = false;
                self.tabs[idx].editor.send(editor::SCI_SETSAVEPOINT, 0, 0);
                self.delete_backup(idx);
                self.push_recent(path);
                self.sync_window_text();
                self.status = format!("已保存 {}（{}）", self.tabs[idx].title, enc.name());
                self.invalidate();
                true
            }
            Err(e) => {
                self.status = format!("保存失败：{e}");
                self.invalidate();
                false
            }
        }
    }

    fn close_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        if should_close_find_for_document_change() && self.find_visible {
            self.close_find();
        }
        if self.tabs[idx].dirty {
            let r = unsafe {
                MessageBoxW(
                    self.hwnd,
                    w!("此文件有未保存的更改，关闭前保存吗？"),
                    w!("CrabPad"),
                    MB_YESNO | MB_ICONWARNING,
                )
            };
            if r == IDYES {
                let was = self.active;
                self.active = idx;
                if !self.save_active() {
                    self.active = was;
                    return;
                }
            }
        }
        self.delete_backup(idx);
        unsafe {
            take_orig(self.tabs[idx].editor.hwnd);
            DestroyWindow(self.tabs[idx].editor.hwnd);
        }
        self.tabs.remove(idx);
        if self.tabs.is_empty() {
            self.new_tab(
                "未命名".into(),
                None,
                Format::Plain,
                "",
                false,
                false,
                Encoding::Utf8,
                Vec::new(),
                false,
            );
        } else if self.active >= self.tabs.len() {
            self.active = self.tabs.len() - 1;
        }
        self.show_active_editor();
        self.layout();
        self.sync_window_text();
        self.invalidate();
    }

    fn switch_tab(&mut self, dir: i32) {
        let n = self.tabs.len();
        if n <= 1 {
            return;
        }
        if should_close_find_for_document_change() && self.find_visible {
            self.close_find();
        }
        self.active = if dir > 0 {
            (self.active + 1) % n
        } else {
            (self.active + n - 1) % n
        };
        self.show_active_editor();
        self.layout();
        self.sync_window_text();
        self.refresh_find_highlights();
        self.invalidate();
    }

    /// 任务栏/Alt+Tab 窗口标题跟随当前文档
    fn sync_window_text(&self) {
        let text = format!("CrabPad — {}", self_title(self));
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            SetWindowTextW(self.hwnd, wide.as_ptr());
        }
    }

    /// 标题栏单个标签期望宽度（脏点 + 文本 + 关闭区，clamp 到 min/max）
    fn title_tab_width(&self, i: usize) -> i32 {
        let metrics = UiMetrics::from_dpi(self.dpi);
        let title = &self.tabs[i].title;
        let mut w = ui_text_width(title, self.ui_font, dwrite::Style::Ui, self.dpi) + 20;
        if self.tabs[i].dirty {
            w += 9;
        }
        w.clamp(metrics.tab_min_w, metrics.tab_max_w)
    }

    fn title_tabs_layout(&self) -> TitleTabsLayout {
        let (w, _) = self.size();
        let metrics = UiMetrics::from_dpi(self.dpi);
        let brand = title_brand(self);
        let buttons = UiLayout::calculate_for_dpi(w, 0, self.dpi, false).window_buttons;
        let widths: Vec<i32> = (0..self.tabs.len())
            .map(|i| self.title_tab_width(i))
            .collect();
        calculate_title_tabs(
            brand.right,
            // 标签队列与窗口按钮之间留 16px 呼吸空间，右侧不再堆按钮
            buttons.minimize.left - (16.0 * metrics.factor) as i32,
            0,
            metrics.title_h,
            metrics.tab_pill_h,
            metrics.tab_gap,
            (24.0 * metrics.factor) as i32,
            (24.0 * metrics.factor) as i32,
            &widths,
            self.active,
        )
    }

    fn show_active_editor(&mut self) {
        let empty = self.tab_empty();
        unsafe {
            for (i, t) in self.tabs.iter().enumerate() {
                let vis = i == self.active && !empty;
                ShowWindow(t.editor.hwnd, if vis { SW_SHOW } else { SW_HIDE });
            }
        }
    }

    /// 激活标签是否处于"空状态"（新建且未输入任何内容）
    fn tab_empty(&self) -> bool {
        match self.tabs.get(self.active) {
            Some(t) => {
                t.path.is_none() && !t.dirty && t.editor.send(editor::SCI_GETLENGTH, 0, 0) == 0
            }
            None => false,
        }
    }

    fn run_action(&mut self, a: Action) {
        match a {
            Action::New => self.new_tab(
                "未命名".into(),
                None,
                Format::Plain,
                "",
                false,
                false,
                Encoding::Utf8,
                Vec::new(),
                false,
            ),
            Action::Open => self.open_dialog(),
            Action::Save => {
                self.save_active();
            }
            Action::SaveAs => {
                self.save_as();
            }
            Action::CloseTab => {
                let i = self.active;
                self.close_tab(i);
            }
            Action::Quit => unsafe {
                DestroyWindow(self.hwnd);
            },
            Action::Undo => {
                if let Some(t) = self.active_tab() {
                    t.editor.undo();
                }
            }
            Action::Redo => {
                if let Some(t) = self.active_tab() {
                    t.editor.redo();
                }
            }
            Action::Find => self.focus_find(),
            Action::JsonFormat | Action::JsonMinify | Action::SqlFormat => self.format_code(a),
            Action::Wrap => {
                self.wrap = !self.wrap;
                for t in &mut self.tabs {
                    t.editor.send(
                        editor::SCI_SETWRAPMODE,
                        if self.wrap {
                            editor::SC_WRAP_WORD as usize
                        } else {
                            editor::SC_WRAP_NONE as usize
                        },
                        0,
                    );
                }
                self.invalidate();
            }
            Action::EncAuto => {
                // 自动检测（BOM + chardetng）
                if let Some(t) = self.active_tab() {
                    let (enc, _) = Encoding::detect(&t.raw);
                    self.set_encoding(enc);
                }
            }
            Action::EncUtf8 => self.set_encoding(Encoding::Utf8),
            Action::EncGbk => self.set_encoding(Encoding::Gbk),
            Action::EncUtf16Le => self.set_encoding(Encoding::Utf16Le),
            Action::EncUtf16Be => self.set_encoding(Encoding::Utf16Be),
            Action::Font12
            | Action::Font14
            | Action::Font16
            | Action::Font18
            | Action::Font20
            | Action::Font24 => {
                let size = match a {
                    Action::Font12 => 12,
                    Action::Font14 => 14,
                    Action::Font16 => 16,
                    Action::Font18 => 18,
                    Action::Font20 => 20,
                    _ => 24,
                };
                self.font_size = size;
                for t in &self.tabs {
                    t.editor.set_font_size(size as isize);
                }
                self.invalidate();
            }
            Action::FontDecr => {
                self.font_size = (self.font_size - 2).max(12);
                for t in &self.tabs {
                    t.editor.set_font_size(self.font_size as isize);
                }
                self.invalidate();
            }
            Action::FontIncr => {
                self.font_size = (self.font_size + 2).min(24);
                for t in &self.tabs {
                    t.editor.set_font_size(self.font_size as isize);
                }
                self.invalidate();
            }
            Action::LineSpacing1 | Action::LineSpacing15 | Action::LineSpacing2 => {
                self.line_spacing = line_spacing_index(a).unwrap_or(0);
                self.layout();
                self.invalidate();
            }
            Action::DarkMode => {
                self.dark = !self.dark;
                for t in &self.tabs {
                    t.editor.setup_theme(self.dark);
                    t.editor.setup_styles(t.fmt, self.dark);
                }
                self.invalidate();
            }
            Action::Sep => {}
        }
    }

    fn format_code(&mut self, a: Action) {
        let Some(current_fmt) = self.active_tab().map(|t| t.fmt) else {
            return;
        };
        let text = self.active_tab().unwrap().editor.get_text();
        if !format_action_enabled(a, current_fmt) {
            return;
        }
        let result = format_text_for_action(a, &text).and_then(|formatted| {
            if !text.trim().is_empty() && formatted.trim().is_empty() {
                Err("格式化结果为空，未修改原文".to_string())
            } else {
                Ok(formatted)
            }
        });
        match result {
            Ok(s) => {
                let dark = self.dark;
                if let Some(t) = self.active_tab() {
                    t.editor.replace_all(&s);
                    t.fmt = match a {
                        Action::SqlFormat => Format::Sql,
                        Action::JsonFormat | Action::JsonMinify => Format::Json,
                        _ => t.fmt,
                    };
                    t.editor.setup_styles(t.fmt, dark);
                    let len = t.editor.send(editor::SCI_GETLENGTH, 0, 0) as usize;
                    t.editor.style_range(0, len, t.fmt);
                    self.status = match a {
                        Action::JsonFormat => "JSON 已格式化".to_string(),
                        Action::JsonMinify => "JSON 已压缩".to_string(),
                        Action::SqlFormat => "SQL 已格式化".to_string(),
                        _ => String::new(),
                    };
                }
            }
            Err(e) => {
                self.status = format!("格式化失败：{e}");
                self.invalidate();
            }
        }
        self.invalidate();
    }

    fn make_find_edit(&mut self, parent: HWND, placeholder: Option<*const u16>) -> HWND {
        unsafe {
            let h = CreateWindowExW(
                0,
                w!("EDIT"),
                std::ptr::null(),
                WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL as u32, // 无边框，边框由主窗口绘制
                0,
                0,
                100,
                26,
                parent,
                std::ptr::null_mut(),
                self.hinst,
                std::ptr::null(),
            );
            let p: WndProc = edit_proc;
            let orig = SetWindowLongPtrW(h, GWLP_WNDPROC, p as usize as isize);
            set_orig(h, std::mem::transmute::<isize, WndProc>(orig));
            SetWindowLongPtrW(h, GWLP_USERDATA, self.hwnd as isize);
            SendMessageW(h, WM_SETFONT, self.ui_font as WPARAM, 1);
            let margin = find_edit_margin(self.dpi);
            SendMessageW(
                h,
                EM_SETMARGINS,
                EC_LEFTMARGIN | EC_RIGHTMARGIN,
                edit_margin_lparam(margin),
            );
            if let Some(hint) = placeholder {
                SendMessageW(h, 0x1501, 0, hint as LPARAM);
            }
            h
        }
    }

    fn toggle_find(&mut self) {
        if self.find_visible {
            self.close_find();
        } else {
            self.open_find();
        }
    }

    fn open_find(&mut self) {
        self.find_visible = true;
        self.find_failed = false;
        unsafe {
            self.find_popup = CreateWindowExW(
                    find_popup_ex_style(),
                    w!("CrabPadFind"),
                    std::ptr::null(),
                    find_popup_style(),
                    0,
                    0,
                    0,
                    0,
                    self.hwnd,
                    std::ptr::null_mut(),
                    self.hinst,
                    std::ptr::null(),
            );
            (self.find_visible, self.find_popup, self.find_edit, self.find_edit_repl) =
                find_popup_creation_state(self.find_popup);
            if !self.find_visible {
                self.invalidate();
                return;
            }
            SetWindowLongPtrW(self.find_popup, GWLP_USERDATA, self.hwnd as isize);
            // 无边框 popup 默认没有层次感；扩展 1px DWM 框架，由系统合成窗口阴影。
            let corner: i32 = DWMWCP_ROUND;
            DwmSetWindowAttribute(
                self.find_popup,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &corner as *const i32 as *const c_void,
                std::mem::size_of::<i32>() as u32,
            );
            let shadow = MARGINS {
                left: 1,
                right: 1,
                top: 1,
                bottom: 1,
            };
            DwmExtendFrameIntoClientArea(self.find_popup, &shadow);
            self.find_edit = self.make_find_edit(self.find_popup, Some(w!("查找内容，回车下一个")));
            self.find_edit_repl = self.make_find_edit(self.find_popup, Some(w!("替换为")));
        }
        self.layout();
        unsafe {
            SetFocus(self.find_edit);
        }
        self.invalidate();
    }

    fn focus_find(&mut self) {
        match find_activation(self.find_visible, !self.find_popup.is_null()) {
            FindActivation::CreatePopup => self.open_find(),
            FindActivation::FocusExisting => unsafe {
                SetFocus(self.find_edit);
                SendMessageW(self.find_edit, 0x00B1, 0, -1);
            },
        }
    }

    fn close_find(&mut self) {
        self.find_visible = false;
        unsafe {
            for h in [self.find_edit, self.find_edit_repl] {
                if !h.is_null() {
                    take_orig(h);
                    DestroyWindow(h);
                }
            }
            self.find_edit = std::ptr::null_mut();
            self.find_edit_repl = std::ptr::null_mut();
            if !self.find_popup.is_null() {
                DestroyWindow(self.find_popup);
                self.find_popup = std::ptr::null_mut();
            }
            if let Some(t) = self.active_tab() {
                t.editor.clear_highlights();
            }
        }
        self.layout();
        if let Some(t) = self.active_tab() {
            unsafe { SetFocus(t.editor.hwnd); }
        }
        self.invalidate();
    }

    fn find_needle(&mut self) -> String {
        unsafe {
            let mut buf = [0u16; 512];
            let n = GetWindowTextW(self.find_edit, buf.as_mut_ptr(), buf.len() as i32) as usize;
            String::from_utf16_lossy(&buf[..n])
        }
    }

    fn find_replacement(&mut self) -> String {
        unsafe {
            let mut buf = [0u16; 512];
            let n =
                GetWindowTextW(self.find_edit_repl, buf.as_mut_ptr(), buf.len() as i32) as usize;
            String::from_utf16_lossy(&buf[..n])
        }
    }

    /// 按当前开关刷新"全部高亮"，返回命中数
    fn refresh_find_highlights(&mut self) -> usize {
        if !self.find_visible {
            return 0;
        }
        let needle = self.find_needle();
        let (case, regex) = (self.find_match_case, self.find_regex);
        match self.tabs.get(self.active) {
            Some(t) => t.editor.highlight_all(&needle, case, regex),
            None => 0,
        }
    }

    fn do_find(&mut self) {
        let needle = self.find_needle();
        if needle.is_empty() {
            self.find_failed = false;
            return;
        }
        let (case, regex) = (self.find_match_case, self.find_regex);
        let hits = self.refresh_find_highlights();
        let hit = self
            .active_tab()
            .map(|t| t.editor.find_next_ex(&needle, case, regex))
            .unwrap_or(false);
        if hit {
            self.find_failed = false;
            if let Some(t) = self.active_tab() {
                t.editor.send(editor::SCI_SCROLLCARET, 0, 0);
            }
            self.status = format!("找到：{needle}（共 {hits} 处）");
        } else {
            self.find_failed = true;
            self.status = format!("未找到：{needle}");
        }
        self.invalidate();
    }

    /// 替换当前命中并跳到下一个
    fn do_replace_current(&mut self) {
        let needle = self.find_needle();
        let repl = self.find_replacement();
        if needle.is_empty() {
            return;
        }
        let (case, regex) = (self.find_match_case, self.find_regex);
        let replaced = self
            .active_tab()
            .map(|t| t.editor.replace_current(&needle, &repl, case, regex))
            .unwrap_or(false);
        if replaced {
            let fmt = self.active_tab().map(|t| t.fmt);
            if let (Some(t), Some(f)) = (self.active_tab(), fmt) {
                let len = t.editor.send(editor::SCI_GETLENGTH, 0, 0) as usize;
                t.editor.style_range(0, len, f);
            }
        }
        // 继续找下一个
        self.do_find();
    }

    fn do_replace_all(&mut self) {
        let needle = self.find_needle();
        let repl = self.find_replacement();
        if needle.is_empty() {
            return;
        }
        let (case, regex) = (self.find_match_case, self.find_regex);
        let count = self
            .active_tab()
            .map(|t| t.editor.replace_all_ex(&needle, &repl, case, regex))
            .unwrap_or(0);
        if let Some(t) = self.active_tab() {
            let len = t.editor.send(editor::SCI_GETLENGTH, 0, 0) as usize;
            let fmt = t.fmt;
            t.editor.style_range(0, len, fmt);
            t.editor.clear_highlights();
            self.status = format!("已替换 {count} 处：{needle} → {repl}");
        }
        self.invalidate();
    }

    /// 切换 大小写/正则 开关后刷新高亮
    fn toggle_find_flag(&mut self, which: u8) {
        match which {
            0 => self.find_match_case = !self.find_match_case,
            _ => self.find_regex = !self.find_regex,
        }
        let hits = self.refresh_find_highlights();
        let flag = if which == 0 {
            if self.find_match_case {
                "区分大小写"
            } else {
                "忽略大小写"
            }
        } else if self.find_regex {
            "正则模式"
        } else {
            "普通模式"
        };
        self.status = format!("{flag}（命中 {hits} 处）");
        self.invalidate();
    }

    fn on_sci_notify(&mut self, hwnd: HWND, code: u32, position: isize) {
        let Some(idx) = self.tabs.iter().position(|t| t.editor.hwnd == hwnd) else {
            return;
        };
        match code {
            SCN_STYLENEEDED => {
                let start = self.tabs[idx].editor.send(editor::SCI_GETENDSTYLED, 0, 0) as usize;
                let end = position as usize;
                if end > start {
                    let fmt = self.tabs[idx].fmt;
                    self.tabs[idx].editor.style_range(start, end, fmt);
                }
            }
            SCN_SAVEPOINTREACHED => {
                self.tabs[idx].dirty = false;
                if idx == self.active {
                    self.sync_window_text();
                }
                self.invalidate();
            }
            SCN_SAVEPOINTLEFT => {
                self.tabs[idx].dirty = true;
                if idx == self.active {
                    self.sync_window_text();
                }
                self.invalidate();
            }
            SCN_UPDATEUI => {
                if idx == self.active {
                    self.tabs[idx].editor.update_braces();
                    self.invalidate_status();
                }
            }
            _ => {}
        }
    }

    fn menu_item_enabled(&self, m: MenuId, i: usize) -> bool {
        let fmt = self.tabs.get(self.active).map(|t| t.fmt);
        let items = if m == MenuId::Format {
            format_menu_items(fmt)
        } else {
            menu_items(m)
        };
        match items[i].1 {
            action @ (Action::JsonFormat | Action::JsonMinify | Action::SqlFormat) => fmt
                .map(|f| format_action_enabled(action, f))
                .unwrap_or(false),
            _ => true,
        }
    }

    /// 菜单项当前是否处于选中态（画 ✓）
    fn menu_item_checked(&self, a: Action) -> bool {
        let enc = self.tabs.get(self.active).map(|t| t.encoding);
        match a {
            Action::Wrap => self.wrap,
            Action::DarkMode => self.dark,
            Action::EncUtf8 => enc == Some(Encoding::Utf8),
            Action::EncGbk => enc == Some(Encoding::Gbk),
            Action::EncUtf16Le => enc == Some(Encoding::Utf16Le),
            Action::EncUtf16Be => enc == Some(Encoding::Utf16Be),
            Action::Font12 => self.font_size == 12,
            Action::Font14 => self.font_size == 14,
            Action::Font16 => self.font_size == 16,
            Action::Font18 => self.font_size == 18,
            Action::Font20 => self.font_size == 20,
            Action::Font24 => self.font_size == 24,
            Action::LineSpacing1 => self.line_spacing == 0,
            Action::LineSpacing15 => self.line_spacing == 1,
            Action::LineSpacing2 => self.line_spacing == 2,
            _ => false,
        }
    }

    fn open_popup(&mut self, m: MenuId) {
        unsafe {
            self.close_popup();
            let items = if m == MenuId::Format {
                format_menu_items(self.tabs.get(self.active).map(|t| t.fmt))
            } else {
                menu_items(m)
            };
            let menu = CreatePopupMenu();
            for (index, (label, action)) in items.iter().enumerate() {
                let command = 5000 + index;
                if *action == Action::Sep {
                    AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
                    continue;
                }
                let text: Vec<u16> = label.encode_utf16().chain(std::iter::once(0)).collect();
                let mut flags = MF_STRING;
                if !self.menu_item_enabled(m, index) {
                    flags |= MF_GRAYED;
                }
                AppendMenuW(menu, flags, command, text.as_ptr());
                if self.menu_item_checked(*action) {
                    CheckMenuItem(menu, command as u32, MF_BYCOMMAND | MF_CHECKED);
                }
            }
            self.popup_menu = Some(m);
            let (client_w, client_h) = self.size();
            let ui = UiLayout::calculate_for_dpi(client_w, client_h, self.dpi, self.find_visible);
            let mut point = POINT {
                x: ui.menu_buttons[menu_index(m)].left,
                y: ui.menu_buttons[menu_index(m)].bottom,
            };
            ClientToScreen(self.hwnd, &mut point);
            let command = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY,
                point.x,
                point.y,
                0,
                self.hwnd,
                std::ptr::null(),
            );
            DestroyMenu(menu);
            self.popup_menu = None;
            if let Some(index) = native_menu_item_index(command as usize, items.len()) {
                let action = items[index].1;
                if action != Action::Sep && self.menu_item_enabled(m, index) {
                    self.run_action(action);
                }
            }
        }
    }

    fn close_popup(&mut self) {
        // 菜单已改为 TrackPopupMenu 模态返回，无需销毁子窗口，仅同步指示状态。
        self.popup_menu = None;
    }

    fn invalidate(&self) {
        // 背景由 paint 统一绘制，禁止系统先擦除客户区，避免 hover 时闪屏。
        unsafe {
            InvalidateRect(self.hwnd, std::ptr::null(), 0);
            if !self.find_popup.is_null() {
                InvalidateRect(self.find_popup, std::ptr::null(), 0);
            }
        }
    }

    fn invalidate_status(&self) {
        let (w, h) = self.size();
        let metrics = UiMetrics::from_dpi(self.dpi);
        let r = RECT {
            left: 0,
            top: h - metrics.status_h,
            right: w,
            bottom: h,
        };
        unsafe {
            InvalidateRect(self.hwnd, &r, 0);
        }
    }

    fn size(&self) -> (i32, i32) {
        let mut r = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        unsafe {
            GetClientRect(self.hwnd, &mut r);
        }
        (r.right, r.bottom)
    }

    fn layout(&mut self) {
        let (w, h) = self.size();
        let ui = UiLayout::calculate_for_dpi_with_find_offset(
            w,
            h,
            self.dpi,
            self.find_visible,
            self.find_popup_offset,
        );
        let line_spacing = LINE_SPACING_STEPS[self.line_spacing] as isize;
        if let Some(t) = self.active_tab() {
            let r = ui.editor;
            unsafe {
                MoveWindow(t.editor.hwnd, r.left, r.top, r.width(), r.height(), 1);
            }
            t.editor.set_line_spacing(line_spacing);
        }
        if self.find_visible && !self.find_edit.is_null() {
            let Some(find) = ui.find else { return };
            let panel = find.rect;
            unsafe {
                let mut origin = POINT {
                    x: panel.left,
                    y: panel.top,
                };
                ClientToScreen(self.hwnd, &mut origin);
                MoveWindow(
                    self.find_popup,
                    origin.x,
                    origin.y,
                    panel.width(),
                    panel.height(),
                    1,
                );
                let r = find.input;
                // EDIT 内缩垂直居中：上下留 padding，文字垂直居中且不压边框
                let pad = (5.0 * self.dpi as f32 / 96.0).round() as i32;
                let eh = (r.height() - 2 * pad).max(16);
                let ey = r.top + (r.height() - eh) / 2;
                // 水平同样内缩：EDIT 无 WS_BORDER、背景不透明，横贯会盖住主窗口绘制的左右边框线，
                // 因此左右各收进 pad_h，让圆角边框线保留在 EDIT 之外可见。
                let pad_h = (2.0 * self.dpi as f32 / 96.0).round() as i32;
                let ew = (r.width() - 2 * pad_h).max(16);
                let ex = r.left + (r.width() - ew) / 2;
                MoveWindow(
                    self.find_edit,
                    ex - panel.left,
                    ey - panel.top,
                    ew,
                    eh,
                    1,
                );
            }
            if !self.find_edit_repl.is_null() {
                let r2 = find.input_repl;
                let pad = (5.0 * self.dpi as f32 / 96.0).round() as i32;
                let eh = (r2.height() - 2 * pad).max(16);
                let ey = r2.top + (r2.height() - eh) / 2;
                let pad_h = (2.0 * self.dpi as f32 / 96.0).round() as i32;
                let ew = (r2.width() - 2 * pad_h).max(16);
                let ex = r2.left + (r2.width() - ew) / 2;
                unsafe {
                    MoveWindow(
                        self.find_edit_repl,
                        ex - panel.left,
                        ey - panel.top,
                        ew,
                        eh,
                        1,
                    );
                }
            }
        }
    }

    fn status_text(&self) -> (String, String, String, String, String, String) {
        match self.tabs.get(self.active) {
            Some(t) => {
                let (line, col) = t.editor.caret_pos();
                let size = t.editor.send(editor::SCI_GETLENGTH, 0, 0) as usize;
                let size_s = if size >= 1024 * 1024 {
                    format!("{:.1} MB", size as f64 / 1048576.0)
                } else if size >= 1024 {
                    format!("{:.1} KB", size as f64 / 1024.0)
                } else {
                    format!("{size} B")
                };
                (
                    t.fmt.name().to_string(),
                    t.encoding.name().to_string(),
                    format!("行 {line} : 列 {col}"),
                    size_s,
                    if t.read_only { "只读" } else { "" }.to_string(),
                    if self.wrap {
                        "自动换行"
                    } else {
                        "不换行"
                    }
                    .to_string(),
                )
            }
            None => (
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
            ),
        }
    }
}

// 以下弹层几何助手仅供单元测试验证命中模型（运行时菜单已改用 TrackPopupMenu）。
#[cfg(test)]
#[derive(Clone, Copy)]
struct PopupMetrics {
    width: i32,
    item_h: i32,
    inset: i32,
}

#[cfg(test)]
fn popup_metrics(dpi: u32, _item_count: usize) -> PopupMetrics {
    let factor = UiMetrics::from_dpi(dpi).factor;
    PopupMetrics {
        width: (186.0 * factor).round() as i32,
        item_h: (30.0 * factor).round() as i32,
        inset: (8.0 * factor).round() as i32,
    }
}

#[cfg(test)]
fn popup_item_rect(metrics: PopupMetrics, index: usize) -> RECT {
    let top = metrics.inset / 2 + index as i32 * metrics.item_h;
    rect(6, top + 2, metrics.width - 6, top + metrics.item_h - 2)
}

#[cfg(test)]
fn popup_item_at(metrics: PopupMetrics, y: i32, item_count: usize) -> Option<usize> {
    (0..item_count).find(|index| popup_item_rect(metrics, *index).contains(metrics.width / 2, y))
}

#[cfg(test)]
fn popup_row_rect(metrics: PopupMetrics, items: &[(&str, Action)], index: usize) -> RECT {
    let mut top = metrics.inset / 2;
    for (row, (_, action)) in items.iter().enumerate() {
        let height = if *action == Action::Sep {
            metrics.item_h / 2
        } else {
            metrics.item_h
        };
        if row == index {
            return if *action == Action::Sep {
                rect(6, top, metrics.width - 6, top + height)
            } else {
                rect(6, top + 2, metrics.width - 6, top + height - 2)
            };
        }
        top += height;
    }
    rect(0, top, 0, top)
}

#[cfg(test)]
fn popup_rows_height(metrics: PopupMetrics, items: &[(&str, Action)]) -> i32 {
    metrics.inset
        + items
            .iter()
            .map(|(_, action)| {
                if *action == Action::Sep {
                    metrics.item_h / 2
                } else {
                    metrics.item_h
                }
            })
            .sum::<i32>()
}

#[cfg(test)]
fn popup_item_at_items(metrics: PopupMetrics, items: &[(&str, Action)], y: i32) -> Option<usize> {
    items.iter().enumerate().find_map(|(index, (_, action))| {
        (*action != Action::Sep
            && popup_row_rect(metrics, items, index).contains(metrics.width / 2, y))
        .then_some(index)
    })
}

fn native_menu_item_index(command: usize, count: usize) -> Option<usize> {
    const BASE: usize = 5000;
    command.checked_sub(BASE).filter(|index| *index < count)
}

fn paint_copy_rect(dirty: RECT, width: i32, height: i32) -> RECT {
    let clipped = rect(
        dirty.left.max(0),
        dirty.top.max(0),
        dirty.right.min(width),
        dirty.bottom.min(height),
    );
    if clipped.width() == 0 || clipped.height() == 0 {
        rect(0, 0, width.max(0), height.max(0))
    } else {
        clipped
    }
}

#[cfg(test)]
fn popup_client_rect(
    anchor: RECT,
    metrics: PopupMetrics,
    items: &[(&str, Action)],
    width: i32,
    height: i32,
) -> RECT {
    let popup_h = popup_rows_height(metrics, items);
    let left = anchor.left.min((width - metrics.width).max(0));
    let top = if anchor.bottom + popup_h <= height {
        anchor.bottom
    } else {
        (anchor.top - popup_h).max(0)
    };
    rect(left, top, left + metrics.width, (top + popup_h).min(height))
}

// ---------- 子类化过程 ----------
unsafe extern "system" fn sci_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_KEYDOWN
        && wp as u32 == b'C' as u32
        && GetKeyState(0x11) < 0
    {
        SendMessageW(hwnd, editor::SCI_COPY as u32, 0, 0);
        return 0;
    }
    if msg == WM_NOTIFY {
        let main = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as HWND;
        let app = GetWindowLongPtrW(main, GWLP_USERDATA) as *mut App;
        if !app.is_null() {
            let scn = lp as *const SCNotification;
            let code = (*scn).nmhdr.code;
            let pos = (*scn).position;
            (*app).on_sci_notify(hwnd, code, pos);
        }
    }
    if msg == WM_NCDESTROY {
        take_orig(hwnd);
    }
    match get_orig(hwnd) {
        Some(p) => p(hwnd, msg, wp, lp),
        None => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn edit_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let main = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as HWND;
    match msg {
        WM_SETFOCUS | WM_KILLFOCUS => {
            let app = GetWindowLongPtrW(main, GWLP_USERDATA) as *mut App;
            if !app.is_null() {
                (*app).find_focused = msg == WM_SETFOCUS;
                if !(*app).find_popup.is_null() {
                    InvalidateRect((*app).find_popup, std::ptr::null(), 0);
                }
            }
            match get_orig(hwnd) {
                Some(p) => p(hwnd, msg, wp, lp),
                None => DefWindowProcW(hwnd, msg, wp, lp),
            }
        }
        WM_PAINT => {
            // 输入框背景与边框由 find_proc 统一绘制；EDIT 内缩居中，仅原生绘制文字
            match get_orig(hwnd) {
                Some(p) => p(hwnd, msg, wp, lp),
                None => DefWindowProcW(hwnd, msg, wp, lp),
            }
        }
        WM_KEYDOWN if wp as u32 == 0x0D => {
            let app = GetWindowLongPtrW(main, GWLP_USERDATA) as *mut App;
            if !app.is_null() {
                // 回车：查找框 → 下一个；替换框 → 替换当前
                if hwnd == (*app).find_edit_repl {
                    (*app).do_replace_current();
                } else {
                    (*app).do_find();
                }
            }
            0
        }
        WM_KEYDOWN if wp as u32 == 0x1B => {
            let app = GetWindowLongPtrW(main, GWLP_USERDATA) as *mut App;
            if !app.is_null() {
                (*app).toggle_find();
            }
            0
        }
        WM_NCDESTROY => {
            take_orig(hwnd);
            match get_orig(hwnd) {
                Some(p) => p(hwnd, msg, wp, lp),
                None => DefWindowProcW(hwnd, msg, wp, lp),
            }
        }
        _ => match get_orig(hwnd) {
            Some(p) => p(hwnd, msg, wp, lp),
            None => DefWindowProcW(hwnd, msg, wp, lp),
        },
    }
}

fn offset_rect(r: RECT, dx: i32, dy: i32) -> RECT {
    rect(r.left + dx, r.top + dy, r.right + dx, r.bottom + dy)
}

unsafe extern "system" fn find_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let main = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as HWND;
    let app = if main.is_null() {
        std::ptr::null_mut()
    } else {
        GetWindowLongPtrW(main, GWLP_USERDATA) as *mut App
    };
    match msg {
        WM_ERASEBKGND => 1,
        WM_CTLCOLOREDIT => {
            if app.is_null() {
                return DefWindowProcW(hwnd, msg, wp, lp);
            }
            let colors = find_colors((*app).dark);
            let hdc = wp as HDC;
            SetBkColor(hdc, colors.input);
            SetTextColor(hdc, colors.text);
            SetDCBrushColor(hdc, colors.input);
            GetStockObject(DC_BRUSH) as isize
        }
        WM_PAINT => {
            if app.is_null() {
                return DefWindowProcW(hwnd, msg, wp, lp);
            }
            let mut ps = PAINTSTRUCT::default();
            let paint_hdc = BeginPaint(hwnd, &mut ps);
            let mut client = RECT::default();
            GetClientRect(hwnd, &mut client);
            // 内存 DC 双缓冲：离屏整绘后一次性回拷，避免 hover 按钮时逐层绘制闪烁。
            let buffer_dc = CreateCompatibleDC(paint_hdc);
            let buffer_bitmap =
                CreateCompatibleBitmap(paint_hdc, client.right.max(1), client.bottom.max(1));
            let previous_bitmap = SelectObject(buffer_dc, buffer_bitmap);
            let hdc = buffer_dc;
            let colors = find_colors((*app).dark);
            let bg_brush = CreateSolidBrush((colors.surface & 0x00FF_FFFF) as u32);
            FillRect(hdc, &client, bg_brush);
            DeleteObject(bg_brush);
            let (mw, mh) = (*app).size();
            let find_layout = UiLayout::calculate_for_dpi_with_find_offset(
                mw,
                mh,
                (*app).dpi,
                true,
                (*app).find_popup_offset,
            )
            .find;
            if let Some(g) = Gfx::from_hdc(hdc) {
                let border = pen(argb(colors.border), 1.0);
                g.stroke_rounded(
                    border,
                    0.5,
                    0.5,
                    (client.right - 1) as f32,
                    (client.bottom - 1) as f32,
                    find_layout.map(|find| find.corner_radius as f32).unwrap_or(10.0),
                );
                GdipDeletePen(border);
                    if let Some(find) = find_layout {
                    let local = |r: RECT| offset_rect(r, -find.rect.left, -find.rect.top);
                    let input = local(find.input);
                    // 输入框背景填充（EDIT 内缩居中后上下露出的也是 input 色，无缝衔接）
                    let input_bg = solid(argb(colors.input));
                    g.fill_rounded(
                        input_bg,
                        input.left as f32,
                        input.top as f32,
                        input.width() as f32,
                        input.height() as f32,
                        6.0,
                    );
                    GdipDeleteBrush(input_bg);
                    let input_border = pen(
                        if (*app).find_failed {
                            argb(colors.danger)
                        } else if (*app).find_focused {
                            argb(colors.focus)
                        } else {
                            argb(colors.border)
                        },
                        if (*app).find_failed || (*app).find_focused { 1.5 } else { 1.0 },
                    );
                    g.stroke_rounded(
                        input_border,
                        input.left as f32 + 0.5,
                        input.top as f32 + 0.5,
                        (input.width() - 1) as f32,
                        (input.height() - 1) as f32,
                        6.0,
                    );
                    GdipDeletePen(input_border);
                    let repl = local(find.input_repl);
                    let repl_bg = solid(argb(colors.input));
                    g.fill_rounded(
                        repl_bg,
                        repl.left as f32,
                        repl.top as f32,
                        repl.width() as f32,
                        repl.height() as f32,
                        6.0,
                    );
                    GdipDeleteBrush(repl_bg);
                    let repl_border = pen(argb(colors.border), 1.0);
                    g.stroke_rounded(
                        repl_border,
                        repl.left as f32 + 0.5,
                        repl.top as f32 + 0.5,
                        (repl.width() - 1) as f32,
                        (repl.height() - 1) as f32,
                        6.0,
                    );
                    GdipDeletePen(repl_border);
                    for (r, on, label) in [
                        (local(find.case_r), (*app).find_match_case, "Aa"),
                        (local(find.regex_r), (*app).find_regex, ".*"),
                    ] {
                        let hovered = if label == "Aa" { (*app).hover_find_case } else { (*app).hover_find_regex };
                        let br = solid(argb(if on { colors.focus } else if hovered { colors.raised } else { colors.raised }));
                        g.fill_rounded(
                            br,
                            r.left as f32,
                            r.top as f32,
                            r.width() as f32,
                            r.height() as f32,
                            6.0,
                        );
                        GdipDeleteBrush(br);
                        draw_text_rect_center(
                            hdc,
                            (*app).ui_semibold,
                            if on { 0xFFFFFFFF } else { colors.muted },
                            r,
                            label,
                        );
                    }
                    for (r, label, primary, hovered) in [
                        (local(find.replace), "替换", false, (*app).hover_find_replace),
                        (local(find.replace_all), "全部", false, (*app).hover_find_replace_all),
                        (local(find.next), "下一个", true, (*app).hover_find_next),
                    ] {
                        let br = solid(argb(if primary { colors.focus } else if hovered { colors.raised } else { colors.raised }));
                        g.fill_rounded(
                            br,
                            r.left as f32,
                            r.top as f32,
                            r.width() as f32,
                            r.height() as f32,
                            6.0,
                        );
                        GdipDeleteBrush(br);
                        draw_text_rect_center(
                            hdc,
                            (*app).ui_font,
                            if primary { 0xFFFFFFFF } else { colors.text },
                            r,
                            label,
                        );
                    }
                    let close = local(find.close);
                    draw_text_rect_center(hdc, (*app).ui_font, colors.muted, close, "×");
                    let title_text = local(find.title_text);
                    draw_text_rect(
                        hdc,
                        (*app).ui_semibold,
                        colors.text,
                        title_text.left,
                        title_text.top,
                        title_text.width(),
                        title_text.height(),
                        "查找替换",
                    );
                    let feedback_text = if (*app).status.starts_with("找到")
                        || (*app).status.starts_with("未找到")
                        || (*app).status.starts_with("已替换")
                    {
                        (*app).status.as_str()
                    } else {
                        ""
                    };
                    let feedback = local(find.feedback);
                    draw_text_rect(
                        hdc,
                        (*app).status_font,
                        if (*app).find_failed { colors.danger } else { colors.muted },
                        feedback.left,
                        feedback.top,
                        feedback.width(),
                        feedback.height(),
                        feedback_text,
                    );
                    let find_label = local(find.find_label);
                    draw_text_rect(
                        hdc,
                        (*app).ui_font,
                        colors.muted,
                        find_label.left,
                        find_label.top,
                        find_label.width(),
                        find_label.height(),
                        "查找",
                    );
                    let replace_label = local(find.replace_label);
                    draw_text_rect(
                        hdc,
                        (*app).ui_font,
                        colors.muted,
                        replace_label.left,
                        replace_label.top,
                        replace_label.width(),
                        replace_label.height(),
                        "替换为",
                    );
                }
                GdipDeleteGraphics(g.g);
            }
            BitBlt(
                paint_hdc,
                0,
                0,
                client.right,
                client.bottom,
                buffer_dc,
                0,
                0,
                SRCCOPY,
            );
            SelectObject(buffer_dc, previous_bitmap);
            DeleteObject(buffer_bitmap);
            DeleteDC(buffer_dc);
            EndPaint(hwnd, &ps);
            0
        }
        WM_LBUTTONDOWN => {
            if app.is_null() {
                return 0;
            }
            let x = (lp & 0xFFFF) as i32;
            let y = ((lp >> 16) & 0xFFFF) as i32;
            let (mw, mh) = (*app).size();
            if let Some(find) = UiLayout::calculate_for_dpi_with_find_offset(
                mw,
                mh,
                (*app).dpi,
                true,
                (*app).find_popup_offset,
            )
            .find
            {
                let gx = x + find.rect.left;
                let gy = y + find.rect.top;
                if find.close.contains(gx, gy) {
                    (*app).toggle_find();
                } else if find.next.contains(gx, gy) {
                    (*app).do_find();
                } else if find.replace.contains(gx, gy) {
                    (*app).do_replace_current();
                } else if find.replace_all.contains(gx, gy) {
                    (*app).do_replace_all();
                } else if find.case_r.contains(gx, gy) {
                    (*app).toggle_find_flag(0);
                } else if find.regex_r.contains(gx, gy) {
                    (*app).toggle_find_flag(1);
                }
            }
            SetFocus(hwnd);
            0
        }
        WM_MOUSEMOVE => {
            track_mouse_leave(hwnd);
            if app.is_null() {
                return 0;
            }
            let x = (lp & 0xFFFF) as i32;
            let y = ((lp >> 16) & 0xFFFF) as i32;
            let (mw, mh) = (*app).size();
            if let Some(find) = UiLayout::calculate_for_dpi_with_find_offset(
                mw,
                mh,
                (*app).dpi,
                true,
                (*app).find_popup_offset,
            )
            .find
            {
                let gx = x + find.rect.left;
                let gy = y + find.rect.top;
                let values = (
                    find.next.contains(gx, gy),
                    find.close.contains(gx, gy),
                    find.replace.contains(gx, gy),
                    find.replace_all.contains(gx, gy),
                    find.case_r.contains(gx, gy),
                    find.regex_r.contains(gx, gy),
                );
                let changed = values
                    != (
                        (*app).hover_find_next,
                        (*app).hover_find_close,
                        (*app).hover_find_replace,
                        (*app).hover_find_replace_all,
                        (*app).hover_find_case,
                        (*app).hover_find_regex,
                    );
                (
                    (*app).hover_find_next,
                    (*app).hover_find_close,
                    (*app).hover_find_replace,
                    (*app).hover_find_replace_all,
                    (*app).hover_find_case,
                    (*app).hover_find_regex,
                ) = values;
                if changed {
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
            }
            0
        }
        0x02A3 => {
            if !app.is_null() {
                (*app).hover_find_next = false;
                (*app).hover_find_close = false;
                (*app).hover_find_replace = false;
                (*app).hover_find_replace_all = false;
                (*app).hover_find_case = false;
                (*app).hover_find_regex = false;
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
            0
        }
        WM_NCHITTEST => {
            if app.is_null() {
                return HTCLIENT as LRESULT;
            }
            let (mw, mh) = (*app).size();
            let Some(find) = UiLayout::calculate_for_dpi_with_find_offset(
                mw,
                mh,
                (*app).dpi,
                true,
                (*app).find_popup_offset,
            )
            .find else {
                return HTCLIENT as LRESULT;
            };
            let mut point = POINT {
                x: (lp & 0xFFFF) as i16 as i32,
                y: ((lp >> 16) & 0xFFFF) as i16 as i32,
            };
            ScreenToClient(hwnd, &mut point);
            ClientToScreen(hwnd, &mut point);
            ScreenToClient(main, &mut point);
            find_popup_hit_test(find, point.x, point.y)
        }
        WM_MOVE => {
            if !app.is_null() && !(*app).find_popup.is_null() {
                let (mw, mh) = (*app).size();
                let base_ui = UiLayout::calculate_for_dpi(mw, mh, (*app).dpi, true);
                let base = base_ui.find.expect("visible find layout");
                let mut window_rect = RECT::default();
                GetWindowRect(hwnd, &mut window_rect);
                let mut popup_origin = POINT {
                    x: window_rect.left,
                    y: window_rect.top,
                };
                ScreenToClient((*app).hwnd, &mut popup_origin);
                (*app).find_popup_offset = find_popup_offset_after_move(
                    POINT { x: base.rect.left, y: base.rect.top },
                    popup_origin,
                    (base.rect.width(), base.rect.height()),
                    rect(0, base_ui.editor.top, mw, base_ui.status.top),
                );
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

// ---------- 跳转到行弹窗（Ctrl+G） ----------
unsafe extern "system" fn goto_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let main = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as HWND;
    let app = if main.is_null() {
        std::ptr::null_mut()
    } else {
        GetWindowLongPtrW(main, GWLP_USERDATA) as *mut App
    };
    match msg {
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => {
            if app.is_null() {
                return DefWindowProcW(hwnd, msg, wp, lp);
            }
            let (_, text, text_muted, _, _, _, surface) = chrome((*app).dark);
            let hdc = wp as HDC;
            SetBkColor(hdc, surface);
            SetTextColor(
                hdc,
                if msg == WM_CTLCOLORSTATIC {
                    text_muted
                } else {
                    text
                },
            );
            SetDCBrushColor(hdc, surface);
            GetStockObject(DC_BRUSH) as isize
        }
        WM_ERASEBKGND => {
            let hdc = wp as HDC;
            let mut r = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            GetClientRect(hwnd, &mut r);
            let surface = if app.is_null() {
                WHITE
            } else {
                chrome((*app).dark).6
            };
            let brush = CreateSolidBrush(surface);
            FillRect(hdc, &r, brush);
            DeleteObject(brush);
            1
        }
        WM_KILLFOCUS => {
            DestroyWindow(hwnd);
            0
        }
        WM_NCDESTROY => {
            if let Ok(mut guard) = GOTO_STATE.try_lock() {
                *guard = false;
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

static GOTO_STATE: std::sync::Mutex<bool> = std::sync::Mutex::new(false);

// ---------- 设置持久化 / 自动备份 ----------
fn appdata_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|base| PathBuf::from(base).join("CrabPad"))
}

fn settings_path() -> Option<PathBuf> {
    appdata_dir().map(|d| d.join("settings.ini"))
}

fn backup_dir() -> Option<PathBuf> {
    appdata_dir().map(|d| d.join("backup"))
}

/// 读取设置；(x, y, w, h, maximized, font, wrap, spacing, dark, recents)
#[allow(clippy::type_complexity)]
fn load_settings() -> (
    i32,
    i32,
    i32,
    i32,
    bool,
    i32,
    bool,
    usize,
    bool,
    Vec<String>,
) {
    let mut out = (0, 0, 1100, 760, false, 14, true, 1, false, Vec::new());
    let Some(path) = settings_path() else {
        return out;
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return out;
    };
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let (k, v) = (k.trim(), v.trim());
        match k {
            "x" => {
                if let Ok(n) = v.parse() {
                    out.0 = n
                }
            }
            "y" => {
                if let Ok(n) = v.parse() {
                    out.1 = n
                }
            }
            "w" => {
                if let Ok(n) = v.parse::<i32>() {
                    if (520..=8192).contains(&n) {
                        out.2 = n
                    }
                }
            }
            "h" => {
                if let Ok(n) = v.parse::<i32>() {
                    if (320..=8192).contains(&n) {
                        out.3 = n
                    }
                }
            }
            "maximized" => out.4 = v == "1",
            "font" => {
                if let Ok(n) = v.parse::<i32>() {
                    if (12..=24).contains(&n) {
                        out.5 = n
                    }
                }
            }
            "wrap" => out.6 = v == "1",
            "spacing" => {
                if let Ok(n) = v.parse::<usize>() {
                    if n < 3 {
                        out.7 = n
                    }
                }
            }
            "dark" => out.8 = v == "1",
            "recent" if !v.is_empty() => out.9.push(v.to_string()),
            _ => {}
        }
    }
    out
}

fn save_settings(app: &App) {
    let Some(dir) = appdata_dir() else { return };
    let _ = std::fs::create_dir_all(&dir);
    let mut s = String::new();
    unsafe {
        if IsZoomed(app.hwnd) == 0 && IsIconic(app.hwnd) == 0 {
            let mut r = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            GetWindowRect(app.hwnd, &mut r);
            s.push_str(&format!(
                "x={}\ny={}\nw={}\nh={}\n",
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top
            ));
        }
    }
    s.push_str(&format!("maximized={}\n", app.maximized as u8));
    s.push_str(&format!(
        "font={}\nwrap={}\nspacing={}\ndark={}\n",
        app.font_size, app.wrap as u8, app.line_spacing, app.dark as u8
    ));
    for p in app.recents.iter().take(6) {
        s.push_str(&format!("recent={}\n", p.display()));
    }
    if let Some(path) = settings_path() {
        let _ = std::fs::write(path, s);
    }
}

fn sanitize_filename(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

impl App {
    /// 定时自动备份未保存文档（崩溃保护）
    fn auto_backup(&self) {
        if !self.tabs.iter().any(|t| t.dirty) {
            return;
        }
        let Some(dir) = backup_dir() else { return };
        let _ = std::fs::create_dir_all(&dir);
        for (i, t) in self.tabs.iter().enumerate() {
            if !t.dirty {
                continue;
            }
            let name = sanitize_filename(&t.title);
            let path = dir.join(format!("{:03}_{}.bak", i, name));
            let _ = std::fs::write(path, t.editor.get_text());
        }
    }

    /// 文档保存后清除对应备份
    fn delete_backup(&self, idx: usize) {
        let Some(dir) = backup_dir() else { return };
        let Some(t) = self.tabs.get(idx) else { return };
        let name = sanitize_filename(&t.title);
        let _ = std::fs::remove_file(dir.join(format!("{:03}_{}.bak", idx, name)));
    }
}

impl App {
    /// 打开"跳转到行"小弹窗（Ctrl+G），编辑区上方居中
    fn open_goto(&mut self) {
        if let Ok(mut guard) = GOTO_STATE.try_lock() {
            if *guard {
                return;
            }
            *guard = true;
        }
        unsafe {
            let (w, h) = self.size();
            let gw = 300.min(w - 40);
            let gh = 130;
            let gx = (w - gw) / 2;
            let gy = ((h - gh) / 2).max(100);
            let popup = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                w!("CrabPadGoto"),
                w!("跳转到行"),
                WS_POPUP | WS_BORDER | WS_CAPTION,
                gx,
                gy,
                gw,
                gh,
                self.hwnd,
                std::ptr::null_mut(),
                self.hinst,
                std::ptr::null(),
            );
            if popup.is_null() {
                if let Ok(mut guard) = GOTO_STATE.try_lock() {
                    *guard = false;
                }
                return;
            }
            self.goto_hwnd = popup;
            SetWindowLongPtrW(popup, GWLP_USERDATA, self.hwnd as isize);
            let hint = CreateWindowExW(
                0,
                w!("STATIC"),
                w!("行号（1 - 总行数）："),
                WS_CHILD | WS_VISIBLE,
                16,
                14,
                gw - 32,
                20,
                popup,
                std::ptr::null_mut(),
                self.hinst,
                std::ptr::null(),
            );
            let edit = CreateWindowExW(
                WS_EX_CLIENTEDGE,
                w!("EDIT"),
                std::ptr::null(),
                WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL as u32,
                14,
                40,
                gw - 28,
                26,
                popup,
                std::ptr::null_mut(),
                self.hinst,
                std::ptr::null(),
            );
            SendMessageW(hint, WM_SETFONT, self.ui_font as WPARAM, 1);
            SendMessageW(edit, WM_SETFONT, self.ui_font as WPARAM, 1);
            SendMessageW(edit, 0x00CC /* EM_LIMITTEXT */, 10, 0);
            let p: WndProc = goto_edit_proc;
            let orig = SetWindowLongPtrW(edit, GWLP_WNDPROC, p as usize as isize);
            set_orig(edit, std::mem::transmute::<isize, WndProc>(orig));
            let foot = CreateWindowExW(
                0,
                w!("STATIC"),
                w!("回车跳转 · Esc 关闭"),
                WS_CHILD | WS_VISIBLE,
                16,
                76,
                gw - 32,
                18,
                popup,
                std::ptr::null_mut(),
                self.hinst,
                std::ptr::null(),
            );
            SendMessageW(foot, WM_SETFONT, self.status_font as WPARAM, 1);
            ShowWindow(popup, SW_SHOW);
            SetFocus(edit);
        }
    }
}

unsafe extern "system" fn goto_edit_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let popup = GetParent(hwnd);
    match msg {
        WM_KEYDOWN if wp as u32 == 0x0D => {
            let main = GetWindowLongPtrW(popup, GWLP_USERDATA) as HWND;
            let app = GetWindowLongPtrW(main, GWLP_USERDATA) as *mut App;
            if !app.is_null() {
                let mut buf = [0u16; 32];
                let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) as usize;
                let s = String::from_utf16_lossy(&buf[..n]);
                match s.trim().parse::<usize>() {
                    Ok(line) => {
                        if let Some(t) = (*app).active_tab() {
                            t.editor.goto_line(line);
                        }
                        (*app).status = format!("已跳转到第 {line} 行");
                        (*app).invalidate_status();
                    }
                    Err(_) => {
                        (*app).status = format!("无效行号：{}", s.trim());
                        (*app).invalidate_status();
                    }
                }
            }
            DestroyWindow(popup);
            0
        }
        WM_KEYDOWN if wp as u32 == 0x1B => {
            DestroyWindow(popup);
            0
        }
        WM_NCDESTROY => {
            take_orig(hwnd);
            match get_orig(hwnd) {
                Some(p) => p(hwnd, msg, wp, lp),
                None => DefWindowProcW(hwnd, msg, wp, lp),
            }
        }
        _ => match get_orig(hwnd) {
            Some(p) => p(hwnd, msg, wp, lp),
            None => DefWindowProcW(hwnd, msg, wp, lp),
        },
    }
}

// ---------- 文本绘制 ----------
fn text_width(s: &str, font: HFONT) -> i32 {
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

/// CrabPad B 方案标记：深海军蓝底、切角 C 形蟹钳及白色 I-beam。
fn draw_crabpad_symbol(g: &Gfx, cx: f32, cy: f32, size: f32) {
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

fn draw_crabpad_mark(g: &Gfx, x: f32, y: f32, size: f32) {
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

/// CrabPad 标记（D2D 版，供主窗口 paint 使用；GDI+ 版保留供 make_crab_icon 生成任务栏图标）
fn draw_crabpad_mark_d2d(g: &mut dwrite::Gfx, x: f32, y: f32, size: f32) {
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

/// CrabPad 符号（D2D 版）：切角 C 形蟹钳（椭圆弧）+ 白色 I-beam
fn draw_crabpad_symbol_d2d(g: &mut dwrite::Gfx, cx: f32, cy: f32, size: f32) {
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

fn window_title_label(title: Option<&str>, dirty: bool) -> String {
    let title = title.filter(|value| !value.is_empty()).unwrap_or("未命名");
    if dirty {
        format!("{} *", title)
    } else {
        title.to_string()
    }
}

/// 窗口标题（激活标签名）
fn self_title(app: &App) -> String {
    app.tabs
        .get(app.active)
        .map(|t| window_title_label(Some(&t.title), t.dirty))
        .unwrap_or_else(|| window_title_label(None, false))
}

/// 标题栏品牌区几何（DPI 自适应，文本宽度按实测）
struct BrandLayout {
    icon_x: i32,
    icon_y: i32,
    icon_w: i32,
    text_x: i32,
    text_w: i32,
    right: i32,
}

fn title_brand(app: &App) -> BrandLayout {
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

/// 运行时用 GDI+ 生成 32x32 CrabPad 窗口图标。
fn make_crab_icon() -> HICON {
    unsafe {
        const SIZE: c_int = 32;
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

fn draw_text_rect_center(hdc: HDC, font: HFONT, color: u32, mut r: RECT, s: &str) {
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

fn draw_text_rect(hdc: HDC, font: HFONT, color: u32, x: i32, y: i32, w: i32, h: i32, s: &str) {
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

/// 文字宽度：DirectWrite 排版引擎优先（与 D2D 渲染一致），失败回退 GDI GetTextExtentPoint32W。
fn ui_text_width(s: &str, font: HFONT, style: dwrite::Style, dpi: u32) -> i32 {
    let m = UiMetrics::from_dpi(dpi);
    let ui_px = m.ui_font_h.abs() as f32;
    let status_px = m.status_font_h.abs() as f32;
    dwrite::measure(s, style, ui_px, status_px).unwrap_or_else(|| text_width(s, font))
}

// ---------- 主窗口过程 ----------
unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let app = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut App;
    match msg {
        WM_NCCALCSIZE => {
            // 明确移除系统非客户区，标题栏完全由客户区自绘。
            if wp != 0 {
                // 最大化时把客户区限制到显示器工作区（排除任务栏），否则状态栏被遮挡。
                // 用 WS_MAXIMIZE 标志判断（IsZoomed 在 WM_NCCALCSIZE 时机不可靠）。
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
        WM_PAINT => {
            if !app.is_null() {
                paint(&mut *app);
            }
            0
        }
        WM_ERASEBKGND => 1,
        WM_NCHITTEST => {
            // 无边框窗口：标题栏拖动 + 边缘缩放
            if app.is_null() {
                return 0;
            }
            let mut pt = POINT {
                x: (lp & 0xFFFF) as i32,
                y: ((lp >> 16) & 0xFFFF) as i32,
            };
            ScreenToClient(hwnd, &mut pt);
            let (w, h) = (*app).size();
            let e = 5;
            if (*app).maximized {
                return HTCLIENT as LRESULT;
            }
            let (x, y) = (pt.x, pt.y);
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
            // 标题栏右侧按钮区 / 标签药丸区接收点击，其余区域按 Windows 习惯拖动窗口。
            let title_h = UiMetrics::from_dpi((*app).dpi).title_h;
            if y < title_h {
                let buttons = UiLayout::calculate_for_dpi(w, h, (*app).dpi, (*app).find_visible)
                    .window_buttons;
                if buttons.minimize.contains(x, y)
                    || buttons.maximize.contains(x, y)
                    || buttons.close.contains(x, y)
                {
                    return HTCLIENT as LRESULT;
                }
                let tabs = (*app).title_tabs_layout();
                let on_tab = tabs.visible.iter().any(|s| s.rect.contains(x, y))
                    || tabs.plus.contains(x, y)
                    || (tabs.overflow.width() > 0 && tabs.overflow.contains(x, y));
                if on_tab {
                    return HTCLIENT as LRESULT;
                }
                return HTCAPTION as LRESULT;
            }
            HTCLIENT as LRESULT
        }
        WM_DPICHANGED => {
            if !app.is_null() {
                let new_dpi = ((wp >> 16) & 0xFFFF) as u32;
                (*app).refresh_dpi(new_dpi);
                let suggested = lp as *const RECT;
                if !suggested.is_null() {
                    SetWindowPos(
                        hwnd,
                        std::ptr::null_mut(),
                        (*suggested).left,
                        (*suggested).top,
                        (*suggested).right - (*suggested).left,
                        (*suggested).bottom - (*suggested).top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
            }
            0
        }
        WM_SIZE => {
            if !app.is_null() {
                (*app).maximized = IsZoomed(hwnd) != 0;
                (*app).layout();
                (*app).invalidate();
            }
            0
        }
        WM_MOVE if owner_window_relayout_kind(msg) == Some(OwnerWindowRelayoutKind::Move) => {
            if !app.is_null() {
                (*app).layout();
            }
            0
        }
        WM_GETMINMAXINFO => {
            let info = lp as *mut MINMAXINFO;
            if !info.is_null() {
                // 最小尺寸随 DPI 缩放，避免高缩放下按钮重叠
                let dpi = GetDpiForWindow(hwnd).max(96);
                let scale = |v: i32| ((v as f32 * dpi as f32 / 96.0).round() as i32).max(v);
                (*info).ptMinTrackSize.x = scale(520);
                (*info).ptMinTrackSize.y = scale(320);
                // 无边框窗口最大化时限制到显示器工作区（排除任务栏），否则状态栏被遮挡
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
        WM_TIMER => {
            if !app.is_null() && wp == 1 {
                (*app).auto_backup();
            }
            0
        }
        WM_COMMAND => {
            if !app.is_null() {
                let cmd = (wp & 0xFFFF) as u16;
                (*app).run_command(cmd);
            }
            0
        }
        WM_LBUTTONDOWN => {
            if !app.is_null() {
                let x = (lp & 0xFFFF) as i32;
                let y = ((lp >> 16) & 0xFFFF) as i32;
                (*app).on_lbuttondown(x, y);
            }
            0
        }
        WM_MOUSEMOVE => {
            track_mouse_leave(hwnd);
            if !app.is_null() {
                let x = (lp & 0xFFFF) as i32;
                let y = ((lp >> 16) & 0xFFFF) as i32;
                (*app).on_mousemove(x, y);
            }
            0
        }
        // WM_MOUSELEAVE = 0x02A3（windows-sys 未定义该常量）
        0x02A3 => {
            if !app.is_null() {
                (*app).hover_menu = None;
                (*app).hover_window_button = None;
                (*app).hover_title_tab = None;
                (*app).hover_title_close = None;
                (*app).hover_title_plus = false;
                (*app).hover_title_overflow = false;
                (*app).hover_find_next = false;
                (*app).hover_find_close = false;
                (*app).hover_find_replace = false;
                (*app).hover_find_replace_all = false;
                (*app).hover_find_case = false;
                (*app).hover_find_regex = false;
                (*app).invalidate();
            }
            0
        }
        WM_DROPFILES => {
            if !app.is_null() {
                let hdrop = lp as *mut c_void;
                let count = DragQueryFileW(hdrop, 0xFFFFFFFF, std::ptr::null_mut(), 0);
                for i in 0..count {
                    let mut buf = vec![0u16; 2048];
                    let n = DragQueryFileW(hdrop, i, buf.as_mut_ptr(), buf.len() as u32) as usize;
                    let p = String::from_utf16_lossy(&buf[..n]);
                    (*app).open_path(PathBuf::from(p));
                }
                DragFinish(hdrop);
            }
            0
        }
        WM_SETFOCUS => {
            if !app.is_null() {
                if !(*app).find_visible {
                    if let Some(t) = (*app).active_tab() {
                        SetFocus(t.editor.hwnd);
                    }
                }
            }
            0
        }
        WM_CLOSE => {
            if !app.is_null() {
                let dirty_any = (*app).tabs.iter().any(|t| t.dirty);
                if dirty_any {
                    let r = MessageBoxW(
                        hwnd,
                        w!("有未保存的更改，确定退出？"),
                        w!("CrabPad"),
                        MB_YESNO | MB_ICONWARNING,
                    );
                    if r != IDYES {
                        return 0;
                    }
                }
                save_settings(&*app);
            }
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            KillTimer(hwnd, 1);
            if !app.is_null() {
                save_settings(&*app);
            }
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

impl App {
    fn run_command(&mut self, cmd: u16) {
        self.close_popup();
        match cmd {
            1 => self.run_action(Action::New),
            2 => self.run_action(Action::Open),
            3 => self.run_action(Action::Save),
            4 => self.run_action(Action::SaveAs),
            5 => self.run_action(Action::CloseTab),
            6 => self.run_action(Action::Undo),
            7 => self.run_action(Action::Redo),
            8 => self.run_action(Action::Find),
            9 => self.run_action(Action::Quit),
            10 => self.run_action(Action::New), // Ctrl+T
            11 => self.run_action(Action::FontIncr),
            12 => self.run_action(Action::FontDecr),
            13 => self.switch_tab(1),              // Ctrl+Tab
            14 => self.switch_tab(-1),             // Ctrl+Shift+Tab
            15 => self.open_goto(),                // Ctrl+G
            20 => self.open_popup(MenuId::File),   // Alt+F
            21 => self.open_popup(MenuId::Edit),   // Alt+E
            22 => self.open_popup(MenuId::Format), // Alt+O
            23 => self.open_popup(MenuId::View),   // Alt+V
            _ => {}
        }
    }

    /// 标题栏标签溢出：⋯ 弹出隐藏标签菜单
    fn open_title_overflow(&mut self, layout: &TitleTabsLayout) {
        if layout.hidden.is_empty() {
            return;
        }
        unsafe {
            let menu = CreatePopupMenu();
            for (position, index) in layout.hidden.iter().enumerate() {
                let label: Vec<u16> = self.tabs[*index]
                    .title
                    .encode_utf16()
                    .chain(std::iter::once(0))
                    .collect();
                AppendMenuW(menu, MF_STRING, 4000 + position, label.as_ptr());
            }
            let mut pt = POINT {
                x: layout.overflow.left,
                y: layout.overflow.bottom,
            };
            ClientToScreen(self.hwnd, &mut pt);
            let command = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY,
                pt.x,
                pt.y,
                0,
                self.hwnd,
                std::ptr::null(),
            );
            DestroyMenu(menu);
            if command >= 4000 {
                let position = (command - 4000) as usize;
                if let Some(index) = layout.hidden.get(position).copied() {
                    self.active = index;
                    self.show_active_editor();
                    self.layout();
                    self.sync_window_text();
                    self.refresh_find_highlights();
                    self.invalidate();
                }
            }
        }
    }

    fn on_lbuttondown(&mut self, x: i32, y: i32) {
        self.close_popup();
        let title_h = UiMetrics::from_dpi(self.dpi).title_h;
        if y < title_h {
            let buttons = UiLayout::calculate_for_dpi(
                self.size().0,
                self.size().1,
                self.dpi,
                self.find_visible,
            )
            .window_buttons;
            if buttons.minimize.contains(x, y) {
                unsafe {
                    ShowWindow(self.hwnd, SW_MINIMIZE);
                }
                return;
            } else if buttons.maximize.contains(x, y) {
                unsafe {
                    ShowWindow(
                        self.hwnd,
                        if self.maximized {
                            SW_RESTORE
                        } else {
                            SW_MAXIMIZE
                        },
                    );
                }
                return;
            } else if buttons.close.contains(x, y) {
                unsafe {
                    SendMessageW(self.hwnd, WM_CLOSE, 0, 0);
                }
                return;
            }
            let tabs = self.title_tabs_layout();
            if tabs.plus.contains(x, y) {
                self.run_action(Action::New);
                return;
            }
            if tabs.overflow.width() > 0 && tabs.overflow.contains(x, y) {
                self.open_title_overflow(&tabs);
                return;
            }
            if let Some(slot) = tabs.visible.iter().find(|s| s.rect.contains(x, y)) {
                let i = slot.index;
                if x >= slot.rect.right - 20 {
                    self.close_tab(i);
                } else if i != self.active {
                    if self.find_visible {
                        self.close_find();
                    }
                    self.active = i;
                    self.show_active_editor();
                    self.layout();
                    self.sync_window_text();
                    self.refresh_find_highlights();
                }
                self.invalidate();
                return;
            }
            return;
        }
        // 工具栏：仅保留菜单按钮
        let ui =
            UiLayout::calculate_for_dpi(self.size().0, self.size().1, self.dpi, self.find_visible);
        if ui.toolbar.contains(x, y) {
            if let Some((i, _)) = ui
                .menu_buttons
                .iter()
                .enumerate()
                .find(|(_, r)| r.contains(x, y))
            {
                let menu = match i {
                    0 => MenuId::File,
                    1 => MenuId::Edit,
                    2 => MenuId::Format,
                    _ => MenuId::View,
                };
                self.open_popup(menu);
                return;
            }
            return;
        }
        // 空状态点击 → 显示编辑区并获焦，进入编辑
        if self.tab_empty() {
            if let Some(t) = self.active_tab() {
                unsafe {
                    ShowWindow(t.editor.hwnd, SW_SHOW);
                    SetFocus(t.editor.hwnd);
                }
            }
            self.invalidate();
        }
    }

    fn on_mousemove(&mut self, x: i32, y: i32) {
        let mut changed = false;
        let (w, h) = self.size();
        let ui = UiLayout::calculate_for_dpi(w, h, self.dpi, self.find_visible);
        // Windows 标题栏按钮 hover。
        let buttons = ui.window_buttons;
        let window_button = if buttons.minimize.contains(x, y) {
            Some(0)
        } else if buttons.maximize.contains(x, y) {
            Some(1)
        } else if buttons.close.contains(x, y) {
            Some(2)
        } else {
            None
        };
        if window_button != self.hover_window_button {
            self.hover_window_button = window_button;
            changed = true;
        }
        // 标题栏标签 hover。
        let title_h = UiMetrics::from_dpi(self.dpi).title_h;
        if y < title_h {
            let tabs = self.title_tabs_layout();
            let found = tabs
                .visible
                .iter()
                .find(|s| s.rect.contains(x, y))
                .map(|s| s.index);
            let close = tabs
                .visible
                .iter()
                .find(|s| s.rect.contains(x, y) && x >= s.rect.right - 20)
                .map(|s| s.index);
            let plus = tabs.plus.contains(x, y);
            let overflow = tabs.overflow.width() > 0 && tabs.overflow.contains(x, y);
            if found != self.hover_title_tab
                || close != self.hover_title_close
                || plus != self.hover_title_plus
                || overflow != self.hover_title_overflow
            {
                self.hover_title_tab = found;
                self.hover_title_close = close;
                self.hover_title_plus = plus;
                self.hover_title_overflow = overflow;
                changed = true;
            }
        } else if self.hover_title_tab.is_some()
            || self.hover_title_close.is_some()
            || self.hover_title_plus
            || self.hover_title_overflow
        {
            self.hover_title_tab = None;
            self.hover_title_close = None;
            self.hover_title_plus = false;
            self.hover_title_overflow = false;
            changed = true;
        }
        let hm = ui
            .menu_buttons
            .iter()
            .enumerate()
            .find(|(_, r)| r.contains(x, y))
            .map(|(i, _)| match i {
                0 => MenuId::File,
                1 => MenuId::Edit,
                2 => MenuId::Format,
                _ => MenuId::View,
            });
        if hm != self.hover_menu {
            self.hover_menu = hm;
            changed = true;
        }
        if changed {
            self.invalidate();
        }
    }
}

/// 激活标签：白色药丸向下延伸 7px 越过标题栏底边，与下方编辑卡片（同色 a_editor）融合形成"无缝"；
/// 底部再压一条 accent 签名线。抽出为独立函数以便离屏像素断言。
fn draw_active_tab(gfx: &mut dwrite::Gfx, tab: RECT, title_bottom: i32, editor_bg: u32, accent: u32) {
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

/// 把内存 DC 中的位图导出为 24-bit BMP（手写文件头，零外部依赖）。
fn dump_dc_to_bmp(hdc: HDC, hbmp: HBITMAP, w: i32, h: i32, path: &std::path::Path) -> std::io::Result<()> {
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

fn paint(app: &mut App) {
    unsafe {
        let (c_chrome, c_text, c_text2, _c_accent, c_danger, _c_border, _c_white) =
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
        for s in [
            wrap_s.as_str(),
            spacing_s.as_str(),
            ro.as_str(),
            pos.as_str(),
            format_s.as_str(),
            saved_s,
        ] {
            if s.is_empty() {
                continue;
            }
            let tw = ui_text_width(s, app.status_font, dwrite::Style::Status, app.dpi) + 18;
            let next = (rx - tw).max(metrics.editor_inset);
            let color = if s != saved_s {
                c_text2
            } else if saved_s == "已保存" {
                if app.dark { 0x9AC162 } else { 0x688B2E }
            } else if saved_s == "未保存" {
                c_danger
            } else {
                c_text2
            };
            gfx.text(
                rect(next, sy, rx, sy + metrics.status_h - 10),
                s,
                dwrite::Style::Status,
                color,
                false,
            );
            rx = next;
        }

        gfx.end();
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
    }
}

// ---------- 加速键标志（WinUser.h：FVIRTKEY=1, FSHIFT=4, FCONTROL=8, FALT=16） ----------
const FVIRTKEY: u8 = 0x01;
const FCONTROL: u8 = 0x08;
const FSHIFT: u8 = 0x04;
const FALT: u8 = 0x10;

// ---------- 入口 ----------
fn main() {
    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        // 高 DPI 感知：坐标一致、文字清晰（Per-Monitor V2）
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        Scintilla_RegisterClasses(hinst as *mut c_void);

        let mut token: usize = 0;
        let input = GdiplusStartupInput {
            gdiplus_version: 1,
            debug_event_callback: std::ptr::null_mut(),
            suppress_background_thread: 0,
            suppress_external_codecs: 0,
        };
        GdiplusStartup(&mut token, &input, std::ptr::null_mut());

        let icon = make_crab_icon();
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: icon,
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: CreateSolidBrush(CHROME),
            lpszMenuName: std::ptr::null(),
            lpszClassName: w!("CrabPad"),
        };
        RegisterClassW(&wc);

        let mut find_wc: WNDCLASSW = std::mem::zeroed();
        find_wc.style = CS_HREDRAW | CS_VREDRAW;
        find_wc.lpfnWndProc = Some(find_proc);
        find_wc.hInstance = hinst;
        find_wc.hCursor = LoadCursorW(std::ptr::null_mut(), IDC_ARROW);
        find_wc.hbrBackground = std::ptr::null_mut();
        find_wc.lpszClassName = w!("CrabPadFind");
        RegisterClassW(&find_wc);

        // 跳转到行弹窗类
        let mut goto_wc: WNDCLASSW = std::mem::zeroed();
        goto_wc.style = CS_HREDRAW | CS_VREDRAW;
        goto_wc.lpfnWndProc = Some(goto_proc);
        goto_wc.hInstance = hinst;
        goto_wc.hCursor = LoadCursorW(std::ptr::null_mut(), IDC_ARROW);
        goto_wc.hbrBackground = (COLOR_WINDOW + 1) as HBRUSH;
        goto_wc.lpszClassName = w!("CrabPadGoto");
        RegisterClassW(&goto_wc);

        // 读取上次设置
        let (sx, sy, sw, sh, smax, sfont, swrap, sspacing, sdark, srecents) = load_settings();

        let hwnd = CreateWindowExW(
            0,
            w!("CrabPad"),
            w!("CrabPad"),
            // 无系统标题栏，保留缩放边框/最小/最大化（自绘苹果标题栏）；
            // WS_CLIPCHILDREN：hover 全量重绘时 BitBlt 跳过 Scintilla 子窗口，避免编辑器闪白。
            WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_CLIPCHILDREN,
            if sx == 0 && sy == 0 {
                CW_USEDEFAULT
            } else {
                sx
            },
            if sx == 0 && sy == 0 {
                CW_USEDEFAULT
            } else {
                sy
            },
            sw,
            sh,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        );

        let corner: i32 = DWMWCP_ROUND;
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const i32 as *const c_void,
            4,
        );

        // 按 DPI 缩放界面字体（清晰 + 坐标一致）
        let dpi = GetDpiForWindow(hwnd).max(96);
        let (ui_font, ui_semibold, status_font) = create_ui_fonts(dpi);

        let mut app = App {
            hwnd,
            hinst,
            dpi,
            tabs: Vec::new(),
            active: 0,
            ui_font,
            ui_semibold,
            status_font,
            wrap: swrap,
            line_spacing: sspacing,
            dark: sdark,
            maximized: false,
            find_focused: false,
            find_failed: false,
            font_size: sfont,
            find_visible: false,
            find_popup_offset: (0, 0),
            find_popup: std::ptr::null_mut(),
            find_edit: std::ptr::null_mut(),
            find_edit_repl: std::ptr::null_mut(),
            find_match_case: false,
            find_regex: false,
            goto_hwnd: std::ptr::null_mut(),
            recents: srecents.into_iter().map(PathBuf::from).collect(),
            popup_menu: None,
            hover_menu: None,
            hover_window_button: None,
            hover_title_tab: None,
            hover_title_close: None,
            hover_title_plus: false,
            hover_title_overflow: false,
            hover_find_next: false,
            hover_find_close: false,
            hover_find_replace: false,
            hover_find_replace_all: false,
            hover_find_case: false,
            hover_find_regex: false,
            status: String::new(),
            _gdi_token: token,
        };
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, &mut app as *mut App as isize);

        // 任务栏图标（大/小同时设置）
        SendMessageW(hwnd, WM_SETICON, 1, icon as isize); // ICON_BIG
        SendMessageW(hwnd, WM_SETICON, 0, icon as isize); // ICON_SMALL

        DragAcceptFiles(hwnd, 1);

        let accels = [
            ACCEL {
                fVirt: FVIRTKEY | FCONTROL,
                key: b'N' as u16,
                cmd: 1,
            },
            ACCEL {
                fVirt: FVIRTKEY | FCONTROL,
                key: b'O' as u16,
                cmd: 2,
            },
            ACCEL {
                fVirt: FVIRTKEY | FCONTROL,
                key: b'S' as u16,
                cmd: 3,
            },
            ACCEL {
                fVirt: FVIRTKEY | FCONTROL | FSHIFT,
                key: b'S' as u16,
                cmd: 4,
            },
            ACCEL {
                fVirt: FVIRTKEY | FCONTROL,
                key: b'W' as u16,
                cmd: 5,
            },
            ACCEL {
                fVirt: FVIRTKEY | FCONTROL,
                key: b'Z' as u16,
                cmd: 6,
            },
            ACCEL {
                fVirt: FVIRTKEY | FCONTROL,
                key: b'Y' as u16,
                cmd: 7,
            },
            ACCEL {
                fVirt: FVIRTKEY | FCONTROL,
                key: b'F' as u16,
                cmd: 8,
            },
            ACCEL {
                fVirt: FVIRTKEY | FCONTROL,
                key: b'Q' as u16,
                cmd: 9,
            },
            ACCEL {
                fVirt: FVIRTKEY | FCONTROL,
                key: b'T' as u16,
                cmd: 10,
            }, // Ctrl+T 新建标签
            ACCEL {
                fVirt: FVIRTKEY | FCONTROL,
                key: 0xBB,
                cmd: 11,
            }, // Ctrl + '+'
            ACCEL {
                fVirt: FVIRTKEY | FCONTROL,
                key: 0xBD,
                cmd: 12,
            }, // Ctrl + '-'
            ACCEL {
                fVirt: FVIRTKEY | FCONTROL,
                key: 0x09,
                cmd: 13,
            }, // Ctrl+Tab 下一个标签
            ACCEL {
                fVirt: FVIRTKEY | FCONTROL | FSHIFT,
                key: 0x09,
                cmd: 14,
            }, // Ctrl+Shift+Tab
            ACCEL {
                fVirt: FVIRTKEY | FCONTROL,
                key: b'G' as u16,
                cmd: 15,
            }, // Ctrl+G 跳转行
            ACCEL {
                fVirt: FVIRTKEY | FALT,
                key: b'F' as u16,
                cmd: 20,
            }, // Alt+F 文件
            ACCEL {
                fVirt: FVIRTKEY | FALT,
                key: b'E' as u16,
                cmd: 21,
            }, // Alt+E 编辑
            ACCEL {
                fVirt: FVIRTKEY | FALT,
                key: b'O' as u16,
                cmd: 22,
            }, // Alt+O 格式
            ACCEL {
                fVirt: FVIRTKEY | FALT,
                key: b'V' as u16,
                cmd: 23,
            }, // Alt+V 查看
        ];
        let hacc = CreateAcceleratorTableW(accels.as_ptr(), accels.len() as i32);

        // --ui-dump 解析：<out.bmp> [--dark]，其余参数按文件打开
        let mut dump_path: Option<PathBuf> = None;
        let mut dump_dark = false;
        let mut files: Vec<PathBuf> = Vec::new();
        let mut cli_args = std::env::args().skip(1);
        while let Some(a) = cli_args.next() {
            match a.as_str() {
                "--ui-dump" => dump_path = cli_args.next().map(PathBuf::from),
                "--dark" => dump_dark = true,
                _ => files.push(PathBuf::from(a)),
            }
        }
        if let Some(p) = dump_path {
            if let Ok(mut g) = UI_DUMP_PATH.lock() {
                *g = Some(p);
            }
            if dump_dark {
                app.dark = true;
            }
        }
        ShowWindow(hwnd, if smax { SW_MAXIMIZE } else { SW_SHOW });
        UpdateWindow(hwnd); // 首帧立即绘制，避免黑屏闪烁
        app.new_tab(
            "未命名".into(),
            None,
            Format::Plain,
            "",
            false,
            false,
            Encoding::Utf8,
            Vec::new(),
            false,
        );
        for f in files {
            app.open_path(f);
        }
        app.layout();
        app.sync_window_text();
        if smax {
            app.maximized = true;
        }
        // 未保存自动备份定时器（30 秒）
        // dump：内容就绪，标记后强制重绘一帧用于导出（该帧 paint 内导出 BMP 并退出）
        if UI_DUMP_PATH.lock().map(|g| g.is_some()).unwrap_or(false) {
            if let Ok(mut r) = UI_DUMP_READY.lock() {
                *r = true;
            }
            RedrawWindow(
                hwnd,
                std::ptr::null(),
                std::ptr::null_mut(),
                RDW_INVALIDATE | RDW_UPDATENOW,
            );
        }
        SetTimer(hwnd, 1, 30000, None);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            if !hacc.is_null() && TranslateAcceleratorW(hwnd, hacc, &msg) != 0 {
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        DeleteObject(app.ui_font);
        DeleteObject(app.ui_semibold);
        DeleteObject(app.status_font);
        if !hacc.is_null() {
            DestroyAcceleratorTable(hacc);
        }
        GdiplusShutdown(token);
    }
}

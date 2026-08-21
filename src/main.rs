//! CrabPad v2 —— Scintilla 内核 + 苹果风格 UI（Win32 原生，非浏览器）
//!
//! 设计语言：浅色苹果风（#F5F5F7 灰底、白卡片药丸标签、圆角、蓝色 #007AFF 点缀、
//! Segoe UI 字体、hairline 分隔线），GDI+ 抗锯齿绘制。

// release 不弹 CMD 控制台窗口
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// Win32 回调里大量直接调用 unsafe API，按惯例统一放行（代码本身在 unsafe 函数内）
#![allow(unsafe_op_in_unsafe_fn)]

mod editor;
mod lang;

use std::ffi::c_void;
use std::os::raw::{c_char, c_int};
use std::path::PathBuf;
use std::sync::Mutex;

use editor::Editor;
use lang::{Encoding, Format};
use windows_sys::core::w;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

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
}

// ---------- 颜色（GDI 用 BGR / GDI+ 用 ARGB） ----------
const CHROME: u32 = 0xF7F5F5; // rgb(245,245,247) 浅色
const WHITE: u32 = 0xFFFFFF;
const TEXT_C: u32 = 0x1F1D1D; // rgb(29,29,31)
const TEXT2_C: u32 = 0x736E6E; // rgb(110,110,115) 苹果次级文字
const ACCENT: u32 = 0xFF7A00; // rgb(0,122,255) 苹果蓝
const DANGER: u32 = 0x303BFF; // rgb(255,59,48)

// 深色主题（GDI BGR）
const CHROME_D: u32 = 0x2C2A2A; // rgb(42,42,44)
const TEXT_D: u32 = 0xF7F5F5; // rgb(245,245,247)
const TEXT2_D: u32 = 0x98989D; // rgb(152,152,157)
const ACCENT_D: u32 = 0xFF840A; // rgb(10,132,255)
const DANGER_D: u32 = 0x3A45FF; // rgb(255,69,58)
const BORDER_D: u32 = 0x3C3A3A; // rgb(58,58,60)

/// 按主题返回界面配色（GDI BGR）
fn chrome(dark: bool) -> (u32, u32, u32, u32, u32, u32, u32) {
    if dark {
        (CHROME_D, TEXT_D, TEXT2_D, ACCENT_D, DANGER_D, BORDER_D, 0x1E1E1E)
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
            0xFFF5F5F7,
            0xFFFFFFFF,
            0x14000000,
            0xFFE5E5EA,
            0xFF007AFF,
            0xFFFFFFFF,
        )
    }
}

// ---------- 布局 ----------
const TITLE_H: i32 = 36; // 自绘标题栏（Windows 操作习惯）
const TOOLBAR_H: i32 = 44;
const TAB_H: i32 = 40;
const FIND_H: i32 = 42;
const STATUS_H: i32 = 26;
const TAB_PILL_H: i32 = 30;
const MENU_X0: i32 = 116; // 工具栏菜单按钮起始 x
const MENU_BW: i32 = 52; // 每个菜单按钮宽
const MENU_BH: i32 = 28; // 菜单按钮高
// 工具栏右侧图标按钮 x（从右往左排）
const TB_ICON_W: i32 = 30;
const TB_ICON_R: i32 = 10; // 距右边缘
// 品牌色
const CRAB: u32 = 0xFFFF5E3A; // 蟹珊瑚色 (ARGB)

const EDIT_MAX: u64 = 16 * 1024 * 1024;

const TAB_MIN_W: i32 = 90;
const TAB_MAX_W: i32 = 260;

fn tab_display_width(text_width: i32, available: i32) -> i32 {
    text_width
        .saturating_add(58)
        .clamp(TAB_MIN_W, TAB_MAX_W)
        .min(available.max(0).max(TAB_MIN_W))
}

#[derive(Clone, Copy)]
struct TabSlot {
    index: usize,
    rect: RECT,
}

struct TabBarLayout {
    visible: Vec<TabSlot>,
    hidden: Vec<usize>,
    new_button: RECT,
    overflow_button: RECT,
}

fn calculate_tab_bar(width: i32, top: i32, widths: &[i32], active: usize) -> TabBarLayout {
    const LEFT: i32 = 12;
    const GAP: i32 = 6;
    const ACTION_W: i32 = 28;
    let button_top = top + 5;
    let normalized: Vec<i32> = widths.iter().map(|w| (*w).clamp(TAB_MIN_W, TAB_MAX_W)).collect();
    let all_tabs_width = normalized.iter().sum::<i32>() + GAP * normalized.len().saturating_sub(1) as i32;
    let all_fit = LEFT + all_tabs_width + 4 + ACTION_W + 12 <= width;
    let overflow_width = if all_fit { 0 } else { ACTION_W };
    let new_left = (width - 12 - ACTION_W).max(LEFT);
    let overflow_left = new_left - if overflow_width > 0 { GAP + ACTION_W } else { 0 };
    let tabs_right = if overflow_width > 0 { overflow_left - GAP } else { new_left - 4 };

    let mut selected = Vec::new();
    if all_fit {
        selected.extend(0..normalized.len());
    } else if !normalized.is_empty() {
        let active = active.min(normalized.len() - 1);
        selected.push(active);
        for distance in 1..normalized.len() {
            for candidate in [active.checked_sub(distance), active.checked_add(distance)] {
                let Some(index) = candidate.filter(|i| *i < normalized.len()) else { continue };
                let needed = selected.iter().map(|i| normalized[*i]).sum::<i32>()
                    + normalized[index]
                    + GAP * selected.len() as i32;
                if LEFT + needed <= tabs_right {
                    selected.push(index);
                }
            }
        }
        selected.sort_unstable();
    }

    let mut x = LEFT;
    let visible: Vec<TabSlot> = selected
        .iter()
        .map(|index| {
            let width = normalized[*index].min((tabs_right - x).max(0));
            let slot = TabSlot { index: *index, rect: rect(x, button_top, x + width, button_top + TAB_PILL_H) };
            x += width + GAP;
            slot
        })
        .collect();
    let hidden = (0..normalized.len()).filter(|i| !selected.contains(i)).collect();
    TabBarLayout {
        visible,
        hidden,
        new_button: rect(new_left, button_top + 1, new_left + ACTION_W, button_top + TAB_PILL_H - 1),
        overflow_button: rect(overflow_left, button_top + 1, overflow_left + overflow_width, button_top + TAB_PILL_H - 1),
    }
}

#[allow(dead_code)]
#[derive(Clone, Copy)]
struct UiScale {
    factor: f32,
    title_h: i32,
    ui_font_h: i32,
    status_font_h: i32,
}

impl UiScale {
    fn from_dpi(dpi: u32) -> Self {
        // Win32 客户区坐标已由 Per-Monitor V2 映射；保持逻辑字号，避免只放大字体而固定布局未同步导致截断。
        let factor = dpi.max(96) as f32 / 96.0;
        Self {
            factor,
            title_h: TITLE_H,
            ui_font_h: -14,
            status_font_h: -12,
        }
    }
}

fn create_ui_fonts(dpi: u32) -> (HFONT, HFONT, HFONT) {
    let scale = UiScale::from_dpi(dpi);
    unsafe {
        let make = |height: i32, weight: i32| {
            CreateFontW(
                height, 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32,
                CLEARTYPE_QUALITY as u32, (DEFAULT_PITCH | FF_DONTCARE) as u32,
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
}

impl RectExt for RECT {
    fn width(&self) -> i32 { (self.right - self.left).max(0) }
    fn height(&self) -> i32 { (self.bottom - self.top).max(0) }
    fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
}

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT { left, top, right: right.max(left), bottom: bottom.max(top) }
}

fn place_popup(anchor: RECT, popup_size: SIZE, work_area: RECT) -> POINT {
    let below = anchor.bottom;
    let above = anchor.top - popup_size.cy;
    let y = if below + popup_size.cy <= work_area.bottom || above < work_area.top {
        below
    } else {
        above
    };
    let x = anchor.left
        .min(work_area.right - popup_size.cx)
        .max(work_area.left);
    POINT { x, y: y.max(work_area.top).min(work_area.bottom - popup_size.cy) }
}


#[derive(Clone, Copy)]
struct WindowButtons { minimize: RECT, maximize: RECT, close: RECT }

fn calculate_window_buttons(width: i32, title_bottom: i32) -> WindowButtons {
    let button_w = 46;
    WindowButtons {
        minimize: rect(width - button_w * 3, 0, width - button_w * 2, title_bottom),
        maximize: rect(width - button_w * 2, 0, width - button_w, title_bottom),
        close: rect(width - button_w, 0, width, title_bottom),
    }
}

#[derive(Clone, Copy)]
struct FindLayout { rect: RECT, input: RECT, next: RECT, close: RECT }

#[derive(Clone, Copy)]
struct StatusLayout { left: RECT, message: RECT, right: RECT }

#[derive(Clone, Copy)]
struct ToolLayout { find: RECT, font_decr: RECT, font_incr: RECT, wrap: RECT }

struct UiLayout {
    title: RECT,
    toolbar: RECT,
    tabs: RECT,
    find: Option<FindLayout>,
    editor: RECT,
    status: RECT,
    status_parts: StatusLayout,
    menu_buttons: [RECT; 4],
    tools: ToolLayout,
    window_buttons: WindowButtons,
}

impl UiLayout {
    fn calculate(width: i32, height: i32, find_visible: bool, _tab_count: usize) -> Self {
        let width = width.max(0);
        let height = height.max(0);
        let title_bottom = TITLE_H.min(height);
        let toolbar_bottom = (title_bottom + TOOLBAR_H).min(height);
        let tabs_bottom = (toolbar_bottom + TAB_H).min(height);
        let status_top = (height - STATUS_H).max(tabs_bottom);
        let find_bottom = if find_visible { (tabs_bottom + FIND_H).min(status_top) } else { tabs_bottom };
        let menu_buttons = std::array::from_fn(|i| {
            let left = MENU_X0 + i as i32 * MENU_BW;
            rect(left, title_bottom, left + MENU_BW, toolbar_bottom)
        });
        let menu_right = MENU_X0 + 4 * MENU_BW;
        let tool_right = (width - TB_ICON_R).max(0);
        let compact = tool_right < menu_right + TB_ICON_W * 2;
        let wrap = if compact { rect(tool_right, title_bottom, tool_right, toolbar_bottom) } else {
            rect(tool_right - TB_ICON_W, title_bottom, tool_right, toolbar_bottom)
        };
        let font_incr = if compact { rect(wrap.left, title_bottom, wrap.left, toolbar_bottom) } else {
            rect(wrap.left - TB_ICON_W, title_bottom, wrap.left, toolbar_bottom)
        };
        let font_decr = if compact { rect(font_incr.left, title_bottom, font_incr.left, toolbar_bottom) } else {
            rect(font_incr.left - TB_ICON_W, title_bottom, font_incr.left, toolbar_bottom)
        };
        let find_tool = if compact {
            if width >= menu_right + TB_ICON_W {
                rect(menu_right, title_bottom, menu_right + TB_ICON_W, toolbar_bottom)
            } else {
                rect(width, title_bottom, width, toolbar_bottom)
            }
        } else {
            rect(font_decr.left - TB_ICON_W, title_bottom, font_decr.left, toolbar_bottom)
        };
        let status = rect(0, status_top, width, height);
        let status_right_left = (width - 210).max(0);
        let status_left_right = 310.min(status_right_left);
        let status_parts = StatusLayout {
            left: rect(16.min(width), status_top, status_left_right, height),
            message: rect(status_left_right, status_top, status_right_left, height),
            right: rect(status_right_left, status_top, (width - 16).max(status_right_left), height),
        };
        let find = find_visible.then(|| {
            let input_left = 96.min(width);
            let input_right = (width - 320).max(input_left);
            let next = rect((width - 118).max(input_left), tabs_bottom + 8, (width - 84).max(input_left), find_bottom - 8);
            let close = rect((width - 72).max(next.right), tabs_bottom + 8, (width - 24).max(next.right), find_bottom - 8);
            FindLayout {
                rect: rect(0, tabs_bottom, width, find_bottom),
                input: rect(input_left, tabs_bottom + 8, input_right, find_bottom - 8),
                next,
                close,
            }
        });
        Self {
            title: rect(0, 0, width, title_bottom),
            toolbar: rect(0, title_bottom, width, toolbar_bottom),
            tabs: rect(0, toolbar_bottom, width, tabs_bottom),
            find,
            editor: rect(0, find_bottom, width, status_top),
            status,
            status_parts,
            menu_buttons,
            tools: ToolLayout { find: find_tool, font_decr, font_incr, wrap },
            window_buttons: calculate_window_buttons(width, title_bottom),
        }
    }
}

#[cfg(test)]
mod ui_layout_tests {
    use super::*;

    #[test]
    fn tab_layout_caps_long_titles() {
        assert!(TAB_MAX_W > TAB_MIN_W);
        assert!(tab_display_width(40, 500) <= TAB_MAX_W);
        assert_eq!(tab_display_width(40, 50), TAB_MIN_W);
    }

    #[test]
    fn tab_layout_keeps_active_and_actions_visible() {
        let widths = [220; 8];
        let l = calculate_tab_bar(640, 80, &widths, 6);
        assert!(l.visible.iter().any(|slot| slot.index == 6));
        assert!(!l.hidden.is_empty());
        assert!(l.new_button.right <= 640);
        assert!(l.overflow_button.right <= l.new_button.left);
        assert!(l.visible.iter().all(|slot| slot.rect.right <= l.overflow_button.left));
    }

    #[test]
    fn tab_layout_uses_full_width_when_everything_fits() {
        let widths = [100, 110];
        let l = calculate_tab_bar(640, 80, &widths, 0);
        assert_eq!(l.visible.len(), 2);
        assert!(l.hidden.is_empty());
        assert_eq!(l.overflow_button.width(), 0);
    }

    #[test]
    fn ui_scale_tracks_dpi() {
        let base = UiScale::from_dpi(96);
        let high = UiScale::from_dpi(192);
        assert_eq!(base.factor, 1.0);
        assert!(high.factor > base.factor);
        assert_eq!(high.title_h, base.title_h);
        assert_eq!(high.ui_font_h, base.ui_font_h);
    }

    #[test]
    fn ui_layout_partitions_default_window() {
        let l = UiLayout::calculate(1100, 760, false, 3);
        assert_eq!(l.title.bottom, TITLE_H);
        assert_eq!(l.toolbar.top, l.title.bottom);
        assert_eq!(l.tabs.top, l.toolbar.bottom);
        assert_eq!(l.editor.bottom, l.status.top);
        assert!(l.editor.height() > 0);
    }

    #[test]
    fn ui_layout_reserves_find_bar() {
        let l = UiLayout::calculate(1100, 760, true, 1);
        let find = l.find.expect("find layout");
        assert_eq!(l.editor.top, find.rect.bottom);
        assert!(find.input.width() >= 120);
        assert!(find.rect.contains(find.next.left, find.next.top));
        assert!(find.rect.contains(find.close.right - 1, find.close.bottom - 1));
    }

    #[test]
    fn ui_layout_clamps_narrow_window_without_negative_rects() {
        let l = UiLayout::calculate(360, 220, true, 5);
        for r in [l.title, l.toolbar, l.tabs, l.editor, l.status] {
            assert!(r.right >= r.left);
            assert!(r.bottom >= r.top);
        }
    }

    #[test]
    fn ui_layout_narrow_toolbar_tools_do_not_overlap() {
        let l = UiLayout::calculate(360, 220, false, 1);
        let tools = [l.tools.find, l.tools.font_decr, l.tools.font_incr, l.tools.wrap];
        let visible: Vec<_> = tools.into_iter().filter(|r| r.width() > 0).collect();
        for pair in visible.windows(2) {
            assert!(pair[0].right <= pair[1].left, "toolbar tools overlap");
        }
    }

    #[test]
    fn ui_layout_status_regions_are_ordered() {
        let l = UiLayout::calculate(360, 220, false, 1);
        assert!(l.status.left <= l.status.right);
        assert_eq!(l.editor.bottom, l.status.top);
    }

    #[test]
    fn status_layout_regions_never_overlap() {
        for width in [360, 640, 1100] {
            let l = UiLayout::calculate(width, 400, false, 1);
            assert!(l.status_parts.left.right <= l.status_parts.message.left);
            assert!(l.status_parts.message.right <= l.status_parts.right.left);
            assert!(l.status_parts.right.right <= width);
        }
    }

    #[test]
    fn window_buttons_follow_windows_order_on_right() {
        let l = UiLayout::calculate(1100, 760, false, 1);
        assert!(l.window_buttons.minimize.left < l.window_buttons.maximize.left);
        assert!(l.window_buttons.maximize.left < l.window_buttons.close.left);
        assert_eq!(l.window_buttons.close.right, 1100);
        assert_eq!(l.window_buttons.close.top, 0);
    }

    #[test]
    fn popup_placement_stays_inside_work_area() {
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
    fn ui_layout_narrow_toolbar_tools_stay_outside_menu_area() {
        let l = UiLayout::calculate(360, 220, false, 1);
        let menu_right = MENU_X0 + 4 * MENU_BW;
        assert!(l.tools.find.left >= menu_right || l.tools.find.width() == 0);
        assert!(l.tools.font_decr.left >= menu_right || l.tools.font_decr.width() == 0);
        assert!(l.tools.font_incr.left >= menu_right || l.tools.font_incr.width() == 0);
        assert!(l.tools.wrap.left >= menu_right || l.tools.wrap.width() == 0);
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
    DarkMode,
    Sep,
}

const FILE_MENU: &[(&str, Action)] = &[
    ("新建", Action::New),
    ("打开…", Action::Open),
    ("保存", Action::Save),
    ("另存为…", Action::SaveAs),
    ("-", Action::Sep),
    ("关闭标签页", Action::CloseTab),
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
const FORMAT_MENU: &[(&str, Action)] = &[
    ("JSON 格式化", Action::JsonFormat),
    ("JSON 压缩", Action::JsonMinify),
    ("SQL 格式化", Action::SqlFormat),
];
const VIEW_MENU: &[(&str, Action)] = &[
    ("自动换行", Action::Wrap),
    ("深色模式", Action::DarkMode),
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
    fn GdiplusStartup(token: *mut usize, input: *const GdiplusStartupInput, output: *mut *mut c_void) -> c_int;
    fn GdiplusShutdown(token: usize);
    fn GdipCreateFromHDC(hdc: HDC, graphics: *mut *mut c_void) -> c_int;
    fn GdipDeleteGraphics(graphics: *mut c_void) -> c_int;
    fn GdipCreateSolidFill(color: u32, brush: *mut *mut c_void) -> c_int;
    fn GdipDeleteBrush(brush: *mut c_void) -> c_int;
    fn GdipCreatePen1(color: u32, width: f32, unit: c_int, pen: *mut *mut c_void) -> c_int;
    fn GdipDeletePen(pen: *mut c_void) -> c_int;
    fn GdipDrawLine(g: *mut c_void, pen: *mut c_void, x1: f32, y1: f32, x2: f32, y2: f32) -> c_int;
    fn GdipFillEllipse(g: *mut c_void, brush: *mut c_void, x: f32, y: f32, w: f32, h: f32) -> c_int;
    fn GdipCreatePath(brush_mode: c_int, path: *mut *mut c_void) -> c_int;
    fn GdipDeletePath(path: *mut c_void) -> c_int;
    fn GdipAddPathArc(path: *mut c_void, x: f32, y: f32, w: f32, h: f32, start: f32, sweep: f32) -> c_int;
    fn GdipClosePathFigure(path: *mut c_void) -> c_int;
    fn GdipFillPath(g: *mut c_void, brush: *mut c_void, path: *mut c_void) -> c_int;
    fn GdipDrawPath(g: *mut c_void, pen: *mut c_void, path: *mut c_void) -> c_int;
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
    /// 圆角矩形路径（GDI+ 扁平 API 无圆角矩形，用 4 段圆弧拼）
    fn rounded_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> *mut c_void {
        let mut path: *mut c_void = std::ptr::null_mut();
        unsafe {
            GdipCreatePath(0, &mut path);
            let r = r.min(w / 2.0).min(h / 2.0);
            GdipAddPathArc(path, x, y, r * 2.0, r * 2.0, 180.0, 90.0);
            GdipAddPathArc(path, x + w - r * 2.0, y, r * 2.0, r * 2.0, 270.0, 90.0);
            GdipAddPathArc(path, x + w - r * 2.0, y + h - r * 2.0, r * 2.0, r * 2.0, 0.0, 90.0);
            GdipAddPathArc(path, x, y + h - r * 2.0, r * 2.0, r * 2.0, 90.0, 90.0);
            GdipClosePathFigure(path);
        }
        path
    }
    fn fill_rounded(&self, brush: *mut c_void, x: f32, y: f32, w: f32, h: f32, r: f32) {
        let path = Self::rounded_path(x, y, w, h, r);
        unsafe { GdipFillPath(self.g, brush, path); }
        unsafe { GdipDeletePath(path); }
    }
    fn fill_ellipse(&self, brush: *mut c_void, x: f32, y: f32, w: f32, h: f32) {
        unsafe { GdipFillEllipse(self.g, brush, x, y, w, h); }
    }
    fn stroke_rounded(&self, p: *mut c_void, x: f32, y: f32, w: f32, h: f32, r: f32) {
        let path = Self::rounded_path(x, y, w, h, r);
        unsafe { GdipDrawPath(self.g, p, path); }
        unsafe { GdipDeletePath(path); }
    }
    fn line(&self, pen: *mut c_void, x1: f32, y1: f32, x2: f32, y2: f32) {
        unsafe { GdipDrawLine(self.g, pen, x1, y1, x2, y2); }
    }
}

fn solid(color: u32) -> *mut c_void {
    let mut b: *mut c_void = std::ptr::null_mut();
    unsafe { GdipCreateSolidFill(color, &mut b); }
    b
}
fn pen(color: u32, width: f32) -> *mut c_void {
    let mut p: *mut c_void = std::ptr::null_mut();
    unsafe { GdipCreatePen1(color, width, 0, &mut p); }
    p
}

// ---------- 应用状态 ----------
struct Tab {
    path: Option<PathBuf>,
    title: String,
    fmt: Format,
    editor: Editor,
    dirty: bool,
    read_only: bool,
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
    dark: bool,
    maximized: bool,
    find_focused: bool,
    find_failed: bool,
    font_size: i32,
    find_visible: bool,
    find_edit: HWND,
    popup: HWND,
    popup_menu: Option<MenuId>,
    hover_menu: Option<MenuId>,
    hover_window_button: Option<u8>,
    hover_tab: Option<usize>,
    hover_close: Option<usize>,
    hover_find_next: bool,
    hover_find_close: bool,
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
            }
        }
        self.dpi = dpi;
        self.ui_font = ui_font;
        self.ui_semibold = ui_semibold;
        self.status_font = status_font;
        for tab in &self.tabs {
            tab.editor.set_font_size(self.font_size as isize);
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
        encoding: Encoding,
        raw: Vec<u8>,
        had_bom: bool,
    ) {
        unsafe {
            let Some(editor) = Editor::create(self.hwnd, self.hinst) else { return };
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
                raw,
                encoding,
                had_bom,
            });
            let ed = self.tabs[idx].editor;
            ed.setup_theme(self.dark);
            ed.setup_styles(fmt, self.dark);
            ed.send(editor::SCI_SETREADONLY, if read_only { 1 } else { 0 }, 0);
            ed.send(
                editor::SCI_SETWRAPMODE,
                if self.wrap { editor::SC_WRAP_WORD as usize } else { editor::SC_WRAP_NONE as usize },
                0,
            );
            ed.set_text(text, fmt);
            self.active = idx;
            self.show_active_editor();
            self.layout();
            self.invalidate();
        }
    }

    fn open_path(&mut self, path: PathBuf) {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "未命名".into());
        let fmt = lang::detect(Some(&path));
        match std::fs::metadata(&path) {
            Ok(m) => {
                let read_only = m.len() > EDIT_MAX;
                let bytes = std::fs::read(&path).unwrap_or_default();
                // 自动检测编码（BOM 优先 → chardetng 内容检测），乱码可事后手动切换
                let (enc, had_bom) = Encoding::detect(&bytes);
                let text = enc.decode(&bytes);
                self.new_tab(name, Some(path), fmt, &text, read_only, enc, bytes, had_bom);
            }
            Err(e) => {
                self.status = format!("打开失败：{e}");
                self.invalidate();
            }
        }
    }

    /// 切换/重检编码：从原始字节重新解码（解决乱码）
    fn set_encoding(&mut self, enc: Encoding) {
        let Some(idx) = (self.active < self.tabs.len()).then_some(self.active) else { return };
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
        let Some(p) = rfd::FileDialog::new().set_file_name(&default_name).save_file() else {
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
                self.tabs[idx].path = Some(path);
                self.tabs[idx].title = title;
                self.tabs[idx].dirty = false;
                self.tabs[idx].editor.send(editor::SCI_SETSAVEPOINT, 0, 0);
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
        unsafe {
            take_orig(self.tabs[idx].editor.hwnd);
            DestroyWindow(self.tabs[idx].editor.hwnd);
        }
        self.tabs.remove(idx);
        if self.tabs.is_empty() {
            self.new_tab("未命名".into(), None, Format::Plain, "", false, Encoding::Utf8, Vec::new(), false);
        } else if self.active >= self.tabs.len() {
            self.active = self.tabs.len() - 1;
        }
        self.show_active_editor();
        self.layout();
        self.invalidate();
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
                t.path.is_none()
                    && !t.dirty
                    && t.editor.send(editor::SCI_GETLENGTH, 0, 0) == 0
            }
            None => false,
        }
    }

    fn run_action(&mut self, a: Action) {
        match a {
            Action::New => self.new_tab("未命名".into(), None, Format::Plain, "", false, Encoding::Utf8, Vec::new(), false),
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
            Action::Find => self.toggle_find(),
            Action::JsonFormat | Action::JsonMinify | Action::SqlFormat => self.format_code(a),
            Action::Wrap => {
                self.wrap = !self.wrap;
                for t in &mut self.tabs {
                    t.editor.send(
                        editor::SCI_SETWRAPMODE,
                        if self.wrap { editor::SC_WRAP_WORD as usize } else { editor::SC_WRAP_NONE as usize },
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
            Action::Font12 | Action::Font14 | Action::Font16 | Action::Font18 | Action::Font20 | Action::Font24 => {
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
        let Some(fmt) = self.active_tab().map(|t| t.fmt) else { return };
        let text = self.active_tab().unwrap().editor.get_text();
        let result = match (a, fmt) {
            (Action::JsonFormat, Format::Json) => lang::format_json(&text),
            (Action::JsonMinify, Format::Json) => lang::minify_json(&text),
            (Action::SqlFormat, Format::Sql) => lang::format_sql(&text),
            _ => return,
        };
        match result {
            Ok(s) => {
                if let Some(t) = self.active_tab() {
                    t.editor.replace_all(&s);
                    let len = t.editor.send(editor::SCI_GETLENGTH, 0, 0) as usize;
                    t.editor.style_range(0, len, t.fmt);
                }
            }
            Err(e) => {
                self.status = e;
                self.invalidate();
            }
        }
    }

    fn toggle_find(&mut self) {
        self.find_visible = !self.find_visible;
        self.find_failed = false;
        unsafe {
            if self.find_visible {
                self.find_edit = CreateWindowExW(
                    0,
                    w!("EDIT"),
                    std::ptr::null(),
                    WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL as u32, // 无边框，边框由主窗口绘制
                    0,
                    0,
                    100,
                    26,
                    self.hwnd,
                    std::ptr::null_mut(),
                    self.hinst,
                    std::ptr::null(),
                );
                let p: WndProc = edit_proc;
                let orig = SetWindowLongPtrW(self.find_edit, GWLP_WNDPROC, p as usize as isize);
                set_orig(self.find_edit, std::mem::transmute::<isize, WndProc>(orig));
                SetWindowLongPtrW(self.find_edit, GWLP_USERDATA, self.hwnd as isize);
                SendMessageW(self.find_edit, WM_SETFONT, self.ui_font as WPARAM, 1);
                SendMessageW(self.find_edit, 0x1501, 0, w!("输入关键字，回车查找下一个") as LPARAM);
            } else if !self.find_edit.is_null() {
                take_orig(self.find_edit);
                DestroyWindow(self.find_edit);
                self.find_edit = std::ptr::null_mut();
            }
        }
        self.layout();
        unsafe {
            if self.find_visible {
                SetFocus(self.find_edit);
            } else if let Some(t) = self.active_tab() {
                SetFocus(t.editor.hwnd);
            }
        }
        self.invalidate();
    }

    fn do_find(&mut self) {
        let needle = unsafe {
            let mut buf = [0u16; 512];
            let n = GetWindowTextW(self.find_edit, buf.as_mut_ptr(), buf.len() as i32) as usize;
            String::from_utf16_lossy(&buf[..n])
        };
        if needle.is_empty() {
            self.find_failed = false;
            return;
        }
        let hit = self.active_tab().map(|t| t.editor.find_next(&needle)).unwrap_or(false);
        if hit {
            self.find_failed = false;
            if let Some(t) = self.active_tab() {
                t.editor.send(editor::SCI_SCROLLCARET, 0, 0);
            }
            self.status = format!("找到：{needle}");
        } else {
            self.find_failed = true;
            self.status = format!("未找到：{needle}");
        }
        self.invalidate();
    }

    fn on_sci_notify(&mut self, hwnd: HWND, code: u32, position: isize) {
        let Some(idx) = self.tabs.iter().position(|t| t.editor.hwnd == hwnd) else { return };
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
                self.invalidate();
            }
            SCN_SAVEPOINTLEFT => {
                self.tabs[idx].dirty = true;
                self.invalidate();
            }
            SCN_UPDATEUI => {
                if idx == self.active {
                    self.invalidate_status();
                }
            }
            _ => {}
        }
    }

    fn menu_item_enabled(&self, m: MenuId, i: usize) -> bool {
        let fmt = self.tabs.get(self.active).map(|t| t.fmt);
        match menu_items(m)[i].1 {
            Action::JsonFormat | Action::JsonMinify => fmt == Some(Format::Json),
            Action::SqlFormat => fmt == Some(Format::Sql),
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
            _ => false,
        }
    }

    fn open_popup(&mut self, m: MenuId) {
        unsafe {
            self.close_popup();
            let items = menu_items(m);
            let item_h = 30;
            let w = 186;
            let h = items.len() as i32 * item_h + 8;
            let ui = UiLayout::calculate(self.size().0, self.size().1, self.find_visible, self.tabs.len());
            let anchor_client = ui.menu_buttons[menu_index(m)];
            let mut top_left = POINT { x: anchor_client.left, y: anchor_client.top };
            let mut bottom_right = POINT { x: anchor_client.right, y: anchor_client.bottom + 2 };
            ClientToScreen(self.hwnd, &mut top_left);
            ClientToScreen(self.hwnd, &mut bottom_right);
            let anchor = rect(top_left.x, top_left.y, bottom_right.x, bottom_right.y);
            let work = rect(0, 0, GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
            let pt = place_popup(anchor, SIZE { cx: w, cy: h }, work);
            let pw = CreateWindowExW(
                WS_EX_TOPMOST,
                w!("CrabPadMenu"),
                std::ptr::null(),
                WS_POPUP,
                pt.x,
                pt.y,
                w,
                h,
                self.hwnd,
                std::ptr::null_mut(),
                self.hinst,
                std::ptr::null(),
            );
            self.popup = pw;
            self.popup_menu = Some(m);
            let data = Box::into_raw(Box::new(PopupData {
                main_hwnd: self.hwnd,
                menu: m,
                hover: -1,
                selected: -1,
                item_h,
                w,
            }));
            SetWindowLongPtrW(pw, GWLP_USERDATA, data as isize);
            ShowWindow(pw, SW_SHOW);
            SetFocus(self.hwnd);
        }
    }

    fn close_popup(&mut self) {
        unsafe {
            if !self.popup.is_null() {
                let data = GetWindowLongPtrW(self.popup, GWLP_USERDATA) as *mut PopupData;
                if !data.is_null() {
                    drop(Box::from_raw(data));
                }
                DestroyWindow(self.popup);
            }
            self.popup = std::ptr::null_mut();
            self.popup_menu = None;
        }
    }

    fn invalidate(&self) {
        unsafe { InvalidateRect(self.hwnd, std::ptr::null(), 1); }
    }

    fn invalidate_status(&self) {
        let (w, h) = self.size();
        let r = RECT { left: 0, top: h - STATUS_H, right: w, bottom: h };
        unsafe { InvalidateRect(self.hwnd, &r, 0); }
    }

    fn size(&self) -> (i32, i32) {
        let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        unsafe { GetClientRect(self.hwnd, &mut r); }
        (r.right, r.bottom)
    }

    fn layout(&mut self) {
        let (w, h) = self.size();
        let ui = UiLayout::calculate(w, h, self.find_visible, self.tabs.len());
        if let Some(t) = self.active_tab() {
            let r = ui.editor;
            unsafe { MoveWindow(t.editor.hwnd, r.left, r.top, r.width(), r.height(), 1); }
        }
        if self.find_visible && !self.find_edit.is_null() {
            let Some(find) = ui.find else { return };
            let r = find.input;
            unsafe { MoveWindow(self.find_edit, r.left, r.top, r.width(), r.height(), 1); }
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
                    if self.wrap { "自动换行" } else { "不换行" }.to_string(),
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

// ---------- 弹出菜单数据 ----------
struct PopupData {
    main_hwnd: HWND,
    menu: MenuId,
    hover: i32,
    selected: i32,
    item_h: i32,
    w: i32,
}

// ---------- 子类化过程 ----------
unsafe extern "system" fn sci_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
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
                let (w, h) = (*app).size();
                let ui = UiLayout::calculate(w, h, (*app).find_visible, (*app).tabs.len());
                let fy = ui.find.map(|f| f.rect.top).unwrap_or(TITLE_H + TOOLBAR_H + TAB_H);
                let r = RECT { left: 80, top: fy, right: w, bottom: fy + FIND_H };
                InvalidateRect(main, &r, 0);
            }
            0
        }
        WM_KEYDOWN if wp as u32 == 0x0D => {
            let app = GetWindowLongPtrW(main, GWLP_USERDATA) as *mut App;
            if !app.is_null() {
                (*app).do_find();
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

unsafe extern "system" fn menu_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let data = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PopupData;
    if data.is_null() {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    match msg {
        WM_MOUSEACTIVATE => 3, // MA_NOACTIVATE
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            let gfx = Gfx::from_hdc(hdc);
            let items = menu_items((*data).menu);
            let cw = (*data).w;
            let item_h = (*data).item_h;
            let ph = items.len() as i32 * item_h + 8;
            // 主题色（从主窗口取）
            let app0 = GetWindowLongPtrW((*data).main_hwnd, GWLP_USERDATA) as *const App;
            let dark = !app0.is_null() && (*app0).dark;
            let (a_chrome, _a_white, _a_hover, a_border, a_accent, _) = chrome_a(dark);
            let (c_text, c_text2) = if dark { (TEXT_D, TEXT2_D) } else { (TEXT_C, TEXT2_C) };
            if let Some(g) = &gfx {
                let bg = solid(a_chrome);
                g.fill_rounded(bg, 0.0, 0.0, cw as f32, ph as f32, 10.0);
                GdipDeleteBrush(bg);
                let bd = pen(a_border, 1.0);
                g.stroke_rounded(bd, 0.5, 0.5, cw as f32 - 1.0, (ph - 1) as f32, 10.0);
                GdipDeletePen(bd);
            }
            for (i, (label, action)) in items.iter().enumerate() {
                let y = 4 + i as i32 * item_h;
                let app = GetWindowLongPtrW((*data).main_hwnd, GWLP_USERDATA) as *const App;
                let enabled = !app.is_null()
                    && (*app).menu_item_enabled((*data).menu, i)
                    && *label != "-";
                if *label == "-" {
                    if let Some(g) = &gfx {
                        let sep = pen(a_border, 1.0);
                        g.line(sep, 12.0, (y + item_h / 2) as f32, (cw - 12) as f32, (y + item_h / 2) as f32);
                        GdipDeletePen(sep);
                    }
                    continue;
                }
                // 悬停：整行苹果蓝 + 白字
                let hovered = i == (*data).hover as usize && enabled;
                let selected = i == (*data).selected as usize && enabled;
                if hovered || selected {
                    if let Some(g) = &gfx {
                        let hv = solid(a_accent);
                        g.fill_rounded(hv, 6.0, y as f32 + 2.0, (cw - 12) as f32, (item_h - 4) as f32, 6.0);
                        GdipDeleteBrush(hv);
                    }
                }
                // 选中项画 ✓
                let checked = !app.is_null() && (*app).menu_item_checked(*action);
                let text: String = if checked {
                    format!("✓ {label}")
                } else {
                    (*label).to_string()
                };
                draw_text_rect(
                    hdc,
                    (*app).ui_font,
                    if hovered || selected {
                        0xFFFFFF
                    } else if enabled {
                        c_text
                    } else {
                        c_text2
                    },
                    18,
                    y + 2,
                    cw - 36,
                    item_h - 4,
                    &text,
                );
            }
            if let Some(g) = &gfx {
                GdipDeleteGraphics(g.g);
            }
            EndPaint(hwnd, &ps);
            0
        }
        WM_MOUSEMOVE => {
            let y = (lp & 0xFFFF) as i32;
            let item = (y - 4) / (*data).item_h;
            if item != (*data).hover {
                (*data).hover = item;
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
            0
        }
        WM_LBUTTONUP => {
            let y = (lp & 0xFFFF) as i32;
            let item = (y - 4) / (*data).item_h;
            let items = menu_items((*data).menu);
            if item >= 0 && (item as usize) < items.len() {
                let app = GetWindowLongPtrW((*data).main_hwnd, GWLP_USERDATA) as *mut App;
                if !app.is_null() && (*app).menu_item_enabled((*data).menu, item as usize) {
                    let action = items[item as usize].1;
                    if action != Action::Sep {
                        (*app).close_popup();
                        (*app).run_action(action);
                    }
                }
            }
            0
        }
        WM_KEYDOWN if wp as u32 == 0x26 || wp as u32 == 0x28 => {
            let items = menu_items((*data).menu);
            let direction = if wp as u32 == 0x26 { -1 } else { 1 };
            let mut index = (*data).selected;
            for _ in 0..items.len() {
                index = (index + direction).rem_euclid(items.len() as i32);
                if items[index as usize].1 != Action::Sep {
                    let app = GetWindowLongPtrW((*data).main_hwnd, GWLP_USERDATA) as *const App;
                    if !app.is_null() && (*app).menu_item_enabled((*data).menu, index as usize) {
                        (*data).selected = index;
                        InvalidateRect(hwnd, std::ptr::null(), 0);
                        break;
                    }
                }
            }
            0
        }
        WM_KEYDOWN if wp as u32 == 0x0D => {
            let item = (*data).selected;
            let items = menu_items((*data).menu);
            if item >= 0 && (item as usize) < items.len() {
                let app = GetWindowLongPtrW((*data).main_hwnd, GWLP_USERDATA) as *mut App;
                if !app.is_null() && (*app).menu_item_enabled((*data).menu, item as usize) && items[item as usize].1 != Action::Sep {
                    let action = items[item as usize].1;
                    (*app).close_popup();
                    (*app).run_action(action);
                }
            }
            0
        }
        WM_KEYDOWN if wp as u32 == 0x1B => {
            let app = GetWindowLongPtrW((*data).main_hwnd, GWLP_USERDATA) as *mut App;
            if !app.is_null() {
                (*app).close_popup();
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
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

/// 自绘向量小螃蟹（GDI 无法渲染 emoji）
fn draw_crab(g: &Gfx, cx: f32, cy: f32, s: f32) {
    // 身体（椭圆）
    let br = solid(CRAB);
    g.fill_ellipse(br, cx - s * 0.9, cy - s * 0.55, s * 1.8, s * 1.35);
    // 双螯
    g.fill_ellipse(br, cx - s * 1.65, cy - s * 0.85, s * 0.95, s * 0.95);
    g.fill_ellipse(br, cx + s * 0.7, cy - s * 0.85, s * 0.95, s * 0.95);
    unsafe { GdipDeleteBrush(br); }
    // 腿（每侧两条）
    let pn = pen(CRAB, s * 0.16);
    g.line(pn, cx - s * 0.7, cy + s * 0.25, cx - s * 1.35, cy + s * 1.05);
    g.line(pn, cx - s * 0.25, cy + s * 0.45, cx - s * 0.55, cy + s * 1.15);
    g.line(pn, cx + s * 0.7, cy + s * 0.25, cx + s * 1.35, cy + s * 1.05);
    g.line(pn, cx + s * 0.25, cy + s * 0.45, cx + s * 0.55, cy + s * 1.15);
    unsafe { GdipDeletePen(pn); }
}

/// 窗口标题（激活标签名）
fn self_title(app: &App) -> String {
    app.tabs
        .get(app.active)
        .map(|t| t.title.clone())
        .unwrap_or_else(|| "CrabPad".to_string())
}

fn draw_text_rect_center(hdc: HDC, font: HFONT, color: u32, mut r: RECT, s: &str) {
    if s.is_empty() { return; }
    unsafe {
        let old = SelectObject(hdc, font);
        SetBkMode(hdc, 1);
        SetTextColor(hdc, color);
        let wide: Vec<u16> = s.encode_utf16().collect();
        DrawTextW(hdc, wide.as_ptr(), wide.len() as i32, &mut r, DT_SINGLELINE | DT_VCENTER | DT_CENTER | DT_END_ELLIPSIS);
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
        let mut r = RECT { left: x, top: y, right: x + w, bottom: y + h };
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

// ---------- 主窗口过程 ----------
unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let app = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut App;
    match msg {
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
            let mut pt = POINT { x: (lp & 0xFFFF) as i32, y: ((lp >> 16) & 0xFFFF) as i32 };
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
            // 标题栏右侧按钮区接收点击，其余区域按 Windows 习惯拖动窗口。
            if y < TITLE_H {
                let buttons = UiLayout::calculate(w, h, (*app).find_visible, (*app).tabs.len()).window_buttons;
                if buttons.minimize.contains(x, y) || buttons.maximize.contains(x, y) || buttons.close.contains(x, y) {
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
        WM_GETMINMAXINFO => {
            let info = lp as *mut MINMAXINFO;
            if !info.is_null() {
                (*info).ptMinTrackSize.x = 520;
                (*info).ptMinTrackSize.y = 320;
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
                (*app).hover_tab = None;
                (*app).hover_close = None;
                (*app).hover_find_next = false;
                (*app).hover_find_close = false;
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
                if let Some(t) = (*app).active_tab() {
                    SetFocus(t.editor.hwnd);
                }
            }
            0
        }
        WM_CLOSE => {
            if !app.is_null() {
                let dirty_any = (*app).tabs.iter().any(|t| t.dirty);
                if dirty_any {
                    let r = MessageBoxW(hwnd, w!("有未保存的更改，确定退出？"), w!("CrabPad"), MB_YESNO | MB_ICONWARNING);
                    if r != IDYES {
                        return 0;
                    }
                }
            }
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

impl App {
    fn run_command(&mut self, cmd: u16) {
        let action = match cmd {
            1 => Action::New,
            2 => Action::Open,
            3 => Action::Save,
            4 => Action::SaveAs,
            5 => Action::CloseTab,
            6 => Action::Undo,
            7 => Action::Redo,
            8 => Action::Find,
            9 => Action::Quit,
            _ => return,
        };
        self.close_popup();
        self.run_action(action);
    }

    fn tab_bar_layout(&self) -> TabBarLayout {
        let (w, _) = self.size();
        let widths: Vec<i32> = (0..self.tabs.len()).map(|i| self.tab_width(i)).collect();
        calculate_tab_bar(w, TITLE_H + TOOLBAR_H, &widths, self.active)
    }

    fn open_tab_overflow(&mut self, layout: &TabBarLayout) {
        if layout.hidden.is_empty() {
            return;
        }
        unsafe {
            let menu = CreatePopupMenu();
            for (position, index) in layout.hidden.iter().enumerate() {
                let label: Vec<u16> = self.tabs[*index].title.encode_utf16().chain(std::iter::once(0)).collect();
                AppendMenuW(menu, MF_STRING, 4000 + position, label.as_ptr());
            }
            let mut pt = POINT { x: layout.overflow_button.left, y: layout.overflow_button.bottom };
            ClientToScreen(self.hwnd, &mut pt);
            let command = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY, pt.x, pt.y, 0, self.hwnd, std::ptr::null());
            DestroyMenu(menu);
            if command >= 4000 {
                let position = (command - 4000) as usize;
                if let Some(index) = layout.hidden.get(position).copied() {
                    self.active = index;
                    self.show_active_editor();
                    self.layout();
                    self.invalidate();
                }
            }
        }
    }

    fn on_lbuttondown(&mut self, x: i32, y: i32) {
        self.close_popup();
        // Windows 标题栏按钮：右上角最小化、最大化/还原、关闭。
        if y < TITLE_H {
            let buttons = UiLayout::calculate(self.size().0, self.size().1, self.find_visible, self.tabs.len()).window_buttons;
            if buttons.minimize.contains(x, y) {
                unsafe { ShowWindow(self.hwnd, SW_MINIMIZE); }
            } else if buttons.maximize.contains(x, y) {
                unsafe { ShowWindow(self.hwnd, if self.maximized { SW_RESTORE } else { SW_MAXIMIZE }); }
            } else if buttons.close.contains(x, y) {
                unsafe { SendMessageW(self.hwnd, WM_CLOSE, 0, 0); }
            }
            return;
        }
        // 工具栏：菜单按钮 + 右侧图标
        let ui = UiLayout::calculate(self.size().0, self.size().1, self.find_visible, self.tabs.len());
        if ui.toolbar.contains(x, y) {
            if let Some((i, _)) = ui.menu_buttons.iter().enumerate().find(|(_, r)| r.contains(x, y)) {
                let menu = match i {
                    0 => MenuId::File,
                    1 => MenuId::Edit,
                    2 => MenuId::Format,
                    _ => MenuId::View,
                };
                self.open_popup(menu);
                return;
            }
            if ui.tools.find.contains(x, y) {
                self.toggle_find();
            } else if ui.tools.font_decr.contains(x, y) {
                self.run_action(Action::FontDecr);
            } else if ui.tools.font_incr.contains(x, y) {
                self.run_action(Action::FontIncr);
            } else if ui.tools.wrap.contains(x, y) {
                self.run_action(Action::Wrap);
            }
            return;
        }
        if ui.tabs.contains(x, y) {
            let tabs = self.tab_bar_layout();
            if tabs.new_button.contains(x, y) {
                self.run_action(Action::New);
                return;
            }
            if tabs.overflow_button.contains(x, y) {
                self.open_tab_overflow(&tabs);
                return;
            }
            if let Some(slot) = tabs.visible.iter().find(|slot| slot.rect.contains(x, y)) {
                let i = slot.index;
                if x >= slot.rect.right - 24 {
                    self.close_tab(i);
                } else {
                    self.active = i;
                    self.show_active_editor();
                    self.layout();
                }
                self.invalidate();
                return;
            }
            return;
        }
        if self.find_visible {
            let ui = UiLayout::calculate(self.size().0, self.size().1, true, self.tabs.len());
            if let Some(find) = ui.find {
                if find.rect.contains(x, y) {
                    if find.next.contains(x, y) {
                        self.do_find();
                    } else if find.close.contains(x, y) {
                        self.toggle_find();
                    }
                    return;
                }
            }
        }
        // 空状态点击 → 进入编辑
        if self.tab_empty() {
            self.show_active_editor();
            self.layout();
            if let Some(t) = self.active_tab() {
                unsafe { SetFocus(t.editor.hwnd); }
            }
        }
    }

    fn on_mousemove(&mut self, x: i32, y: i32) {
        let mut changed = false;
        let (w, h) = self.size();
        let ui = UiLayout::calculate(w, h, self.find_visible, self.tabs.len());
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
        let hm = ui.menu_buttons.iter().enumerate().find(|(_, r)| r.contains(x, y)).map(|(i, _)| match i {
            0 => MenuId::File,
            1 => MenuId::Edit,
            2 => MenuId::Format,
            _ => MenuId::View,
        });
        if hm != self.hover_menu {
            self.hover_menu = hm;
            changed = true;
        }
        if ui.tabs.contains(x, y) {
            let tabs = self.tab_bar_layout();
            let found = tabs.visible.iter().find(|slot| slot.rect.contains(x, y)).map(|slot| slot.index);
            let close = tabs.visible.iter().find(|slot| {
                slot.rect.contains(x, y) && x >= slot.rect.right - 24
            }).map(|slot| slot.index);
            if found != self.hover_tab || close != self.hover_close {
                self.hover_tab = found;
                self.hover_close = close;
                if let Some(index) = found {
                    self.status = self.tabs[index].path.as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|| self.tabs[index].title.clone());
                }
                changed = true;
            }
        } else if self.hover_tab.is_some() || self.hover_close.is_some() {
            self.hover_tab = None;
            self.hover_close = None;
            changed = true;
        }
        let (w, h) = self.size();
        if self.find_visible {
            let ui = UiLayout::calculate(w, h, true, self.tabs.len());
            if let Some(find) = ui.find {
                let nn = find.next.contains(x, y);
                let nc = find.close.contains(x, y);
                if nn != self.hover_find_next || nc != self.hover_find_close {
                    self.hover_find_next = nn;
                    self.hover_find_close = nc;
                    changed = true;
                }
            }
        }
        if changed {
            self.invalidate();
        }
    }

    fn tab_width(&self, i: usize) -> i32 {
        let title = &self.tabs[i].title;
        tab_display_width(text_width(title, self.ui_font), i32::MAX)
    }
}

fn paint(app: &mut App) {
    unsafe {
        let (c_chrome, c_text, c_text2, _c_accent, c_danger, _c_border, _c_white) = chrome(app.dark);
        let (_a_chrome, a_white, a_hover, a_border, a_accent, a_editor) = chrome_a(app.dark);
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(app.hwnd, &mut ps);
        let (w, h) = app.size();
        let ui = UiLayout::calculate(w, h, app.find_visible, app.tabs.len());
        let bg = CreateSolidBrush(c_chrome);
        let r = RECT { left: 0, top: 0, right: w, bottom: h };
        FillRect(hdc, &r, bg);
        DeleteObject(bg);
        let gfx = Gfx::from_hdc(hdc);

        // ===== 自绘 Windows 标题栏控制区，保留整体圆角与浅色视觉 =====
        let buttons = ui.window_buttons;
        for (index, r) in [buttons.minimize, buttons.maximize, buttons.close].iter().enumerate() {
            if app.hover_window_button == Some(index as u8) {
                if let Some(g) = &gfx {
                    let color = if index == 2 { 0xFFE81123 } else { a_hover };
                    let br = solid(color);
                    g.fill_rounded(br, r.left as f32, r.top as f32, r.width() as f32, r.height() as f32, 0.0);
                    GdipDeleteBrush(br);
                }
            }
            let glyph = if index == 0 { "—" } else if index == 1 { if app.maximized { "❐" } else { "□" } } else { "×" };
            let color = if index == 2 && app.hover_window_button == Some(2) { 0xFFFFFF } else { c_text };
            draw_text_rect_center(hdc, app.ui_font, color, *r, glyph);
        }
        // 居中标题
        let title = format!(
            "{} — CrabPad",
            self_title(app)
        );
        draw_text_rect_center(hdc, app.status_font, c_text2, ui.title, &title);

        // ===== 工具栏（44px）：标识 + 菜单 + 右侧图标 =====
        let toolbar_top = ui.toolbar.top as f32;
        // 向量螃蟹 + 标识（GDI 无法渲染 emoji，改为自绘）
        if let Some(g) = &gfx {
            draw_crab(g, 24.0, toolbar_top + 22.0, 7.0);
        }
        draw_text_rect(hdc, app.ui_semibold, c_text, 38, TITLE_H, 70, TOOLBAR_H, "CrabPad");
        // 分隔线
        if let Some(g) = &gfx {
            let sep = pen(a_border, 1.0);
            g.line(sep, 108.0, toolbar_top + 10.0, 108.0, toolbar_top + (TOOLBAR_H - 10) as f32);
            GdipDeletePen(sep);
        }
        // 菜单按钮（半粗体）
        for m in 0..4 {
            let menu = match m { 0 => MenuId::File, 1 => MenuId::Edit, 2 => MenuId::Format, _ => MenuId::View };
            let x = MENU_X0 + m * MENU_BW;
            if app.hover_menu == Some(menu) {
                if let Some(g) = &gfx {
                    let br = solid(a_hover);
                    g.fill_rounded(br, x as f32, toolbar_top + (TOOLBAR_H - MENU_BH) as f32 / 2.0, MENU_BW as f32 - 4.0, MENU_BH as f32, 7.0);
                    GdipDeleteBrush(br);
                }
            }
            let mut label = menu_label(menu).to_string();
            if app.popup_menu == Some(menu) {
                label = format!("{} ▾", label);
            }
            draw_text_rect(hdc, app.ui_semibold, c_text, x, TITLE_H + (TOOLBAR_H - MENU_BH) / 2, MENU_BW - 4, MENU_BH, &label);
        }
        // 右侧图标按钮：查找 / A- / A+ / 换行（从右往左）
        let iy = toolbar_top + (TOOLBAR_H - 18) as f32 / 2.0;
        // 紧凑窗口隐藏无法容纳的次要工具按钮。
        if ui.tools.wrap.width() > 0 {
            let rx = ui.tools.wrap.left as f32;
            if let Some(g) = &gfx {
                let pn = pen(c_text2, 1.8);
                g.line(pn, rx + 8.0, iy + 13.0, rx + 22.0, iy + 13.0);
                g.line(pn, rx + 8.0, iy + 9.0, rx + 8.0, iy + 13.0);
                g.line(pn, rx + 15.0, iy + 5.0, rx + 8.0, iy + 13.0);
                g.line(pn, rx + 15.0, iy + 5.0, rx + 22.0, iy + 5.0);
                GdipDeletePen(pn);
            }
        }
        if ui.tools.font_incr.width() > 0 {
            let rx = ui.tools.font_incr.left as f32;
            if let Some(g) = &gfx {
                let pn = pen(c_text2, 1.8);
                g.line(pn, rx + 14.0, iy + 2.0, rx + 22.0, iy + 15.0);
                g.line(pn, rx + 9.0, iy + 15.0, rx + 17.0, iy + 2.0);
                g.line(pn, rx + 10.0, iy + 12.0, rx + 20.0, iy + 12.0);
                g.line(pn, rx + 8.0, iy + 8.0, rx + 26.0, iy + 8.0);
                GdipDeletePen(pn);
            }
        }
        if ui.tools.font_decr.width() > 0 {
            let rx = ui.tools.font_decr.left as f32;
            if let Some(g) = &gfx {
                let pn = pen(c_text2, 1.8);
                g.line(pn, rx + 14.0, iy + 2.0, rx + 22.0, iy + 15.0);
                g.line(pn, rx + 9.0, iy + 15.0, rx + 17.0, iy + 2.0);
                g.line(pn, rx + 10.0, iy + 12.0, rx + 20.0, iy + 12.0);
                g.line(pn, rx + 7.0, iy + 8.0, rx + 25.0, iy + 8.0);
                GdipDeletePen(pn);
            }
        }
        if ui.tools.find.width() > 0 {
            let rx = ui.tools.find.left as f32;
            if let Some(g) = &gfx {
                let pn = pen(c_text2, 1.8);
                g.stroke_rounded(pn, rx + 3.0, iy + 2.0, 13.0, 13.0, 6.5);
                g.line(pn, rx + 13.0, iy + 12.0, rx + 22.0, iy + 20.0);
                GdipDeletePen(pn);
            }
        }

        // ===== 标签行（分段药丸）=====
        let tabs_layout = app.tab_bar_layout();
        for slot in &tabs_layout.visible {
            let i = slot.index;
            let tab = &app.tabs[i];
            let tw = slot.rect.width();
            let x0 = slot.rect.left;
            let pill_y = slot.rect.top;
            let sel = i == app.active;
            let hovered = app.hover_tab == Some(i);
            // 激活药丸：柔和投影（多层透明）+ 白色 + 细边框
            if sel {
                if let Some(g) = &gfx {
                    for (off, alpha) in [(1.0f32, 0x05u32), (2.0, 0x08), (3.0, 0x0C)] {
                        let sh = solid((alpha << 24) | 0x000000);
                        g.fill_rounded(sh, (x0 + off as i32) as f32, (pill_y + off as i32) as f32, tw as f32, TAB_PILL_H as f32, 9.0);
                        GdipDeleteBrush(sh);
                    }
                    let br = solid(a_white);
                    g.fill_rounded(br, x0 as f32, pill_y as f32, tw as f32, TAB_PILL_H as f32, 9.0);
                    GdipDeleteBrush(br);
                    let bd = pen(a_border, 1.0);
                    g.stroke_rounded(bd, x0 as f32 + 0.5, pill_y as f32 + 0.5, tw as f32 - 1.0, (TAB_PILL_H - 1) as f32, 9.0);
                    GdipDeletePen(bd);
                }
            } else if hovered {
                if let Some(g) = &gfx {
                    let br = solid(a_hover);
                    g.fill_rounded(br, x0 as f32, pill_y as f32, tw as f32, TAB_PILL_H as f32, 9.0);
                    GdipDeleteBrush(br);
                }
            }
            // 脏标记：橙色小圆点
            if tab.dirty {
                if let Some(g) = &gfx {
                    let br = solid(0xFFFF9F0A);
                    g.fill_rounded(br, (x0 + 12) as f32, (pill_y + TAB_PILL_H / 2) as f32 - 3.5, 7.0, 7.0, 3.5);
                    GdipDeleteBrush(br);
                }
            }
            let title_x = x0 + if tab.dirty { 24 } else { 12 };
            let color = if sel { c_text } else { c_text2 };
            let font = if sel { app.ui_semibold } else { app.ui_font };
            draw_text_rect(hdc, font, color, title_x, pill_y, tw - 58, TAB_PILL_H, &tab.title);
            // 关闭 ✕
            if hovered || sel {
                let close_hover = app.hover_close == Some(i);
                let cx = x0 + tw - 18;
                let cy = pill_y + TAB_PILL_H / 2 - 8;
                if close_hover {
                    if let Some(g) = &gfx {
                        let br = solid(0x1AFF3B30);
                        g.fill_rounded(br, cx as f32 - 2.0, cy as f32 - 2.0, 20.0, 20.0, 6.0);
                        GdipDeleteBrush(br);
                    }
                }
                draw_text_rect(hdc, app.ui_font, if close_hover { c_danger } else { c_text2 }, cx, cy, 16, 16, "✕");
            }
        }
        // 溢出与新建按钮保持在标签栏右侧可见。
        if tabs_layout.overflow_button.width() > 0 {
            let r = tabs_layout.overflow_button;
            if let Some(g) = &gfx {
                let br = solid(a_hover);
                g.fill_rounded(br, r.left as f32, r.top as f32, r.width() as f32, r.height() as f32, 8.0);
                GdipDeleteBrush(br);
            }
            draw_text_rect(hdc, app.ui_font, c_text2, r.left, r.top, r.width(), r.height(), "⋯");
        }
        let r = tabs_layout.new_button;
        if let Some(g) = &gfx {
            let br = solid(a_hover);
            g.fill_rounded(br, r.left as f32, r.top as f32, r.width() as f32, r.height() as f32, 8.0);
            GdipDeleteBrush(br);
        }
        draw_text_rect(hdc, app.ui_font, c_text2, r.left, r.top, r.width(), r.height(), "＋");

        // ===== 查找栏 =====
        if app.find_visible {
            let find = ui.find.expect("visible find bar has layout");
            let fy = find.rect.top;
            if let Some(g) = &gfx {
                let sep = pen(a_border, 1.0);
                g.line(sep, 0.0, fy as f32 - 0.5, w as f32, fy as f32 - 0.5);
                GdipDeletePen(sep);
            }
            draw_text_rect(hdc, app.ui_font, c_text2, 16, fy, 70, FIND_H, "查找");
            // 输入框：圆角边框 + 聚焦蓝晕
            if let Some(g) = &gfx {
                let ix = find.input.left as f32;
                let iy2 = find.input.top as f32;
                let iw = find.input.width() as f32;
                let ih = find.input.height() as f32;
                if app.find_focused {
                    let ring = solid(0x22007AFF);
                    g.fill_rounded(ring, ix - 3.0, iy2 - 3.0, iw + 6.0, ih + 6.0, 9.0);
                    GdipDeleteBrush(ring);
                }
                let fill = solid(if app.dark { 0xFF1E1E1E } else { 0xFFFFFFFF });
                g.fill_rounded(fill, ix, iy2, iw, ih, 7.0);
                GdipDeleteBrush(fill);
                let bd = pen(a_border, 1.0);
                g.stroke_rounded(bd, ix + 0.5, iy2 + 0.5, iw - 1.0, ih - 1.0, 7.0);
                GdipDeletePen(bd);
            }
            // 下一个（实心蓝）
            if let Some(g) = &gfx {
                let br = solid(if app.hover_find_next { a_accent } else { 0xFF0A84FF });
                g.fill_rounded(br, find.next.left as f32, find.next.top as f32, find.next.width() as f32, find.next.height() as f32, 7.0);
                GdipDeleteBrush(br);
            }
            draw_text_rect(hdc, app.ui_font, 0xFFFFFF, find.next.left, find.next.top, find.next.width(), find.next.height(), "下一个");
            // 关闭（幽灵）
            if let Some(g) = &gfx {
                let br = solid(if app.hover_find_close { 0x1AFF3B30 } else { a_hover });
                g.fill_rounded(br, find.close.left as f32, find.close.top as f32, find.close.width() as f32, find.close.height() as f32, 7.0);
                GdipDeleteBrush(br);
            }
            draw_text_rect(hdc, app.ui_font, if app.hover_find_close { c_danger } else { c_text2 }, find.close.left, find.close.top, find.close.width(), find.close.height(), "关闭");
        }

        // ===== 空状态 =====
        if app.tab_empty() {
            let ey = ui.editor.top;
            if let Some(g) = &gfx {
                let br = solid(a_editor);
                g.fill_rounded(br, 0.0, ey as f32, w as f32, ui.editor.height() as f32, 0.0);
                GdipDeleteBrush(br);
            }
            let cy = ey + ui.editor.height() / 2;
            if let Some(g) = &gfx {
                draw_crab(g, w as f32 / 2.0, (cy - 34) as f32, 20.0);
            }
            let title_r = rect(0, cy, w, cy + 30);
            let hint_r = rect(0, cy + 32, w, cy + 54);
            draw_text_rect_center(hdc, app.ui_semibold, c_text, title_r, "新建文档");
            draw_text_rect_center(hdc, app.status_font, c_text2, hint_r, "开始输入，或拖入文件到窗口打开 · Ctrl+S 保存");
        }

        // ===== 状态栏（左信息 + 右状态）=====
        let sy = ui.status.top;
        if let Some(g) = &gfx {
            let sep = pen(a_border, 1.0);
            g.line(sep, 0.0, sy as f32 - 0.5, w as f32, sy as f32 - 0.5);
            GdipDeletePen(sep);
        }
        let (fmt, enc, pos, size_s, ro, wrap_s) = app.status_text();
        let parts = ui.status_parts;
        let left = format!("{fmt}　{enc}　{pos}　{size_s}");
        draw_text_rect(hdc, app.status_font, c_text2, parts.left.left, sy, parts.left.width(), STATUS_H, &left);
        if !app.status.is_empty() {
            draw_text_rect(hdc, app.status_font, if app.find_failed { c_danger } else { c_text2 }, parts.message.left, sy, parts.message.width(), STATUS_H, &app.status);
        }
        let mut rx = parts.right.right;
        for s in [wrap_s.as_str(), ro.as_str()] {
            if s.is_empty() { continue; }
            let tw = text_width(s, app.status_font) + 4;
            rx = (rx - tw).max(parts.right.left);
            draw_text_rect(hdc, app.status_font, c_text2, rx, sy, tw.min(parts.right.right - rx), STATUS_H, s);
        }

        if let Some(g) = &gfx {
            GdipDeleteGraphics(g.g);
        }
        EndPaint(app.hwnd, &ps);
    }
}

// ---------- 加速键 ----------
const FVIRTKEY: u8 = 0x01;
const FCONTROL: u8 = 0x02;
const FSHIFT: u8 = 0x04;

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

        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: CreateSolidBrush(CHROME),
            lpszMenuName: std::ptr::null(),
            lpszClassName: w!("CrabPad"),
        };
        RegisterClassW(&wc);
        let wc_menu = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(menu_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: w!("CrabPadMenu"),
        };
        RegisterClassW(&wc_menu);

        let hwnd = CreateWindowExW(
            0,
            w!("CrabPad"),
            w!("CrabPad"),
            // 无系统标题栏，保留缩放边框/最小/最大化（自绘苹果标题栏）
            WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1100,
            760,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        );

        let corner: i32 = DWMWCP_ROUND;
        DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &corner as *const i32 as *const c_void, 4);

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
            wrap: true,
            dark: false,
            maximized: false,
            find_focused: false,
            find_failed: false,
            font_size: 14,
            find_visible: false,
            find_edit: std::ptr::null_mut(),
            popup: std::ptr::null_mut(),
            popup_menu: None,
            hover_menu: None,
            hover_window_button: None,
            hover_tab: None,
            hover_close: None,
            hover_find_next: false,
            hover_find_close: false,
            status: String::new(),
            _gdi_token: token,
        };
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, &mut app as *mut App as isize);

        DragAcceptFiles(hwnd, 1);

        let accels = [
            ACCEL { fVirt: FVIRTKEY | FCONTROL, key: b'N' as u16, cmd: 1 },
            ACCEL { fVirt: FVIRTKEY | FCONTROL, key: b'O' as u16, cmd: 2 },
            ACCEL { fVirt: FVIRTKEY | FCONTROL, key: b'S' as u16, cmd: 3 },
            ACCEL { fVirt: FVIRTKEY | FCONTROL | FSHIFT, key: b'S' as u16, cmd: 4 },
            ACCEL { fVirt: FVIRTKEY | FCONTROL, key: b'W' as u16, cmd: 5 },
            ACCEL { fVirt: FVIRTKEY | FCONTROL, key: b'Z' as u16, cmd: 6 },
            ACCEL { fVirt: FVIRTKEY | FCONTROL, key: b'Y' as u16, cmd: 7 },
            ACCEL { fVirt: FVIRTKEY | FCONTROL, key: b'F' as u16, cmd: 8 },
            ACCEL { fVirt: FVIRTKEY | FCONTROL, key: b'Q' as u16, cmd: 9 },
        ];
        let hacc = CreateAcceleratorTableW(accels.as_ptr(), accels.len() as i32);

        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd); // 首帧立即绘制，避免黑屏闪烁
        app.new_tab("未命名".into(), None, Format::Plain, "", false, Encoding::Utf8, Vec::new(), false);
        for arg in std::env::args().skip(1) {
            app.open_path(PathBuf::from(arg));
        }
        app.layout();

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

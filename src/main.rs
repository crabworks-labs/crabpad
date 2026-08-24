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
const ACCENT_D: u32 = 0xE88B32; // rgb(50,139,232)
const DANGER_D: u32 = 0x4F45E8; // rgb(232,69,79)
const BORDER_D: u32 = 0x514A44; // rgb(68,74,81)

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
            0xFFF6F2EE,
            0xFFFFFFFF,
            0x14000000,
            0xFFE6DFD6,
            0xFFE87526,
            0xFFFFFFFF,
        )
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
// 品牌色
const CRAB: u32 = 0xFFFF5E3A; // 蟹珊瑚色 (ARGB)

const EDIT_MAX: u64 = 16 * 1024 * 1024;

// 单文档界面（记事本式）：无标签栏，文件新建/打开直接替换当前文档。
#[derive(Clone, Copy)]
struct UiMetrics {
    factor: f32,
    title_h: i32,
    toolbar_h: i32,
    find_h: i32,
    status_h: i32,
    editor_inset: i32,
    menu_x0: i32,
    menu_bw: i32,
    menu_bh: i32,
    button_w: i32,
    icon_w: i32,
    icon_right: i32,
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
            find_h: px(36.0),
            status_h: px(24.0),
            editor_inset: px(8.0),
            menu_x0: px(12.0),
            menu_bw: px(46.0),
            menu_bh: px(26.0),
            button_w: px(44.0),
            icon_w: px(28.0),
            icon_right: px(8.0),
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


#[cfg(test)]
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

fn calculate_window_buttons(width: i32, title_bottom: i32, button_w: i32) -> WindowButtons {
    WindowButtons {
        minimize: rect(width - button_w * 3, 0, width - button_w * 2, title_bottom),
        maximize: rect(width - button_w * 2, 0, width - button_w, title_bottom),
        close: rect(width - button_w, 0, width, title_bottom),
    }
}

#[derive(Clone, Copy)]
struct FindLayout { rect: RECT, input: RECT, next: RECT, close: RECT }

#[derive(Clone, Copy)]
struct StatusLayout { right: RECT }

#[derive(Clone, Copy)]
struct ToolLayout { find: RECT, font_decr: RECT, font_incr: RECT, wrap: RECT }

struct UiLayout {
    title: RECT,
    toolbar: RECT,
    find: Option<FindLayout>,
    editor: RECT,
    status: RECT,
    status_parts: StatusLayout,
    menu_buttons: [RECT; 4],
    tools: ToolLayout,
    window_buttons: WindowButtons,
}

impl UiLayout {
    #[cfg(test)]
    fn calculate(width: i32, height: i32, find_visible: bool) -> Self {
        Self::calculate_for_dpi(width, height, 96, find_visible)
    }

    fn calculate_for_dpi(width: i32, height: i32, dpi: u32, find_visible: bool) -> Self {
        let metrics = UiMetrics::from_dpi(dpi);
        let width = width.max(0);
        let height = height.max(0);
        let title_bottom = metrics.title_h.min(height);
        let toolbar_bottom = (title_bottom + metrics.toolbar_h).min(height);
        let status_top = (height - metrics.status_h).max(toolbar_bottom);
        let find_bottom = if find_visible { (toolbar_bottom + metrics.find_h).min(status_top) } else { toolbar_bottom };
        let menu_buttons = std::array::from_fn(|i| {
            let left = metrics.menu_x0 + i as i32 * metrics.menu_bw;
            rect(left, title_bottom, left + metrics.menu_bw, toolbar_bottom)
        });
        let menu_right = metrics.menu_x0 + 4 * metrics.menu_bw;
        let tool_right = (width - metrics.icon_right).max(0);
        let compact = tool_right < menu_right + metrics.icon_w * 4;
        let wrap = if compact { rect(tool_right, title_bottom, tool_right, toolbar_bottom) } else {
            rect(tool_right - metrics.icon_w, title_bottom, tool_right, toolbar_bottom)
        };
        let font_incr = if compact { rect(wrap.left, title_bottom, wrap.left, toolbar_bottom) } else {
            rect(wrap.left - metrics.icon_w, title_bottom, wrap.left, toolbar_bottom)
        };
        let font_decr = if compact { rect(font_incr.left, title_bottom, font_incr.left, toolbar_bottom) } else {
            rect(font_incr.left - metrics.icon_w, title_bottom, font_incr.left, toolbar_bottom)
        };
        let find_tool = if compact {
            if width >= menu_right + metrics.icon_w {
                rect(menu_right, title_bottom, menu_right + metrics.icon_w, toolbar_bottom)
            } else {
                rect(width, title_bottom, width, toolbar_bottom)
            }
        } else {
            rect(font_decr.left - metrics.icon_w, title_bottom, font_decr.left, toolbar_bottom)
        };
        let status = rect(0, status_top, width, height);
        let status_right_left = (width - (520.0 * metrics.factor).round() as i32).max(0);
        let status_parts = StatusLayout {
            right: rect(status_right_left, status_top, (width - 16).max(status_right_left), height),
        };
        let find = find_visible.then(|| {
            let input_left = ((80.0 * metrics.factor).round() as i32).min(width);
            let input_right = (width - (260.0 * metrics.factor).round() as i32).max(input_left);
            let next = rect((width - 118).max(input_left), toolbar_bottom + 8, (width - 84).max(input_left), find_bottom - 8);
            let close = rect((width - 72).max(next.right), toolbar_bottom + 8, (width - 24).max(next.right), find_bottom - 8);
            FindLayout {
                rect: rect(0, toolbar_bottom, width, find_bottom),
                input: rect(input_left, toolbar_bottom + 8, input_right, find_bottom - 8),
                next,
                close,
            }
        });
        Self {
            title: rect(0, 0, width, title_bottom),
            toolbar: rect(0, title_bottom, width, toolbar_bottom),
            find,
            editor: rect(metrics.editor_inset.min(width), find_bottom, (width - metrics.editor_inset).max(metrics.editor_inset.min(width)), status_top),
            status,
            status_parts,
            menu_buttons,
            tools: ToolLayout { find: find_tool, font_decr, font_incr, wrap },
            window_buttons: calculate_window_buttons(width, title_bottom, metrics.button_w),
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
        assert_eq!(l.editor.top, l.toolbar.bottom);
        assert_eq!(l.editor.bottom, l.status.top);
        assert!(l.editor.height() > 0);
    }

    #[test]
    fn ui_layout_reserves_find_bar() {
        let l = UiLayout::calculate(1100, 760, true);
        let find = l.find.expect("find layout");
        assert_eq!(l.editor.top, find.rect.bottom);
        assert!(find.input.width() >= 120);
        assert!(find.rect.contains(find.next.left, find.next.top));
        assert!(find.rect.contains(find.close.right - 1, find.close.bottom - 1));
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
    fn ui_layout_narrow_toolbar_tools_do_not_overlap() {
        let l = UiLayout::calculate(360, 220, false);
        let tools = [l.tools.find, l.tools.font_decr, l.tools.font_incr, l.tools.wrap];
        let visible: Vec<_> = tools.into_iter().filter(|r| r.width() > 0).collect();
        for pair in visible.windows(2) {
            assert!(pair[0].right <= pair[1].left, "toolbar tools overlap");
        }
    }

    #[test]
    fn ui_layout_status_regions_are_ordered() {
        let l = UiLayout::calculate(360, 220, false);
        assert!(l.status.left <= l.status.right);
        assert_eq!(l.editor.bottom, l.status.top);
    }

    #[test]
    fn status_layout_right_region_stays_inside_window() {
        for width in [360, 640, 1100] {
            let l = UiLayout::calculate(width, 400, false);
            assert!(l.status_parts.right.left <= l.status_parts.right.right);
            assert!(l.status_parts.right.right <= width);
        }
        let wide = UiLayout::calculate(1100, 400, false);
        assert_eq!(wide.status_parts.right.left, 1100 - 520, "状态栏右侧预留 520px（新版设计）");
    }

    #[test]
    fn window_buttons_follow_windows_order_on_right() {
        let l = UiLayout::calculate(1100, 760, false);
        assert!(l.window_buttons.minimize.left < l.window_buttons.maximize.left);
        assert!(l.window_buttons.maximize.left < l.window_buttons.close.left);
        assert_eq!(l.window_buttons.close.right, 1100);
        assert_eq!(l.window_buttons.close.top, 0);
        assert_eq!(l.window_buttons.close.bottom, UiMetrics::from_dpi(96).title_h);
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
        assert_eq!(metrics.find_h, 36);
        assert_eq!(metrics.status_h, 24);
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
    fn ui_layout_narrow_toolbar_tools_stay_outside_menu_area() {
        let l = UiLayout::calculate(360, 220, false);
        let metrics = UiMetrics::from_dpi(96);
        let menu_right = metrics.menu_x0 + 4 * metrics.menu_bw;
        assert!(l.tools.find.left >= menu_right || l.tools.find.width() == 0);
        assert!(l.tools.font_decr.left >= menu_right || l.tools.font_decr.width() == 0);
        assert!(l.tools.font_incr.left >= menu_right || l.tools.font_incr.width() == 0);
        assert!(l.tools.wrap.left >= menu_right || l.tools.wrap.width() == 0);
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
        assert!(layout.editor.height() >= 650);
        assert_eq!(layout.editor.top, 86); // 标题 44 + 工具栏 42，无标签行
    }

    #[test]
    fn popup_paint_and_hit_regions_share_the_same_geometry() {
        for dpi in [96, 144, 192] {
            let metrics = popup_metrics(dpi, 8);
            for index in 0..8 {
                let row = popup_item_rect(metrics, index);
                assert!(row.height() > 0);
                assert_eq!(popup_item_at(metrics, row.top + row.height() / 2, 8), Some(index));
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
        assert_eq!(popup_item_at_items(metrics, &items, item.top + item.height() / 2), Some(2));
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
        assert_eq!(popup_item_at_items(metrics, &items, separator.top + separator.height() / 2), None);
        let item = popup_row_rect(metrics, &items, 2);
        assert_eq!(popup_item_at_items(metrics, &items, item.top + item.height() / 2), Some(2));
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
        assert_eq!((first.left, first.top, first.right, first.bottom), (0, 20, 100, 80));
        let second = paint_copy_rect(rect(10, 10, 10, 10), 100, 80);
        assert_eq!((second.left, second.top, second.right, second.bottom), (0, 0, 100, 80));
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
const FORMAT_MENU: &[(&str, Action)] = &[
    ("SQL 格式化", Action::SqlFormat),
];
const JSON_MENU: &[(&str, Action)] = &[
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
    fn GdiplusStartup(token: *mut usize, input: *const GdiplusStartupInput, output: *mut *mut c_void) -> c_int;
    fn GdiplusShutdown(token: usize);
    fn GdipCreateFromHDC(hdc: HDC, graphics: *mut *mut c_void) -> c_int;
    fn GdipDeleteGraphics(graphics: *mut c_void) -> c_int;
    fn GdipCreateSolidFill(color: u32, brush: *mut *mut c_void) -> c_int;
    fn GdipDeleteBrush(brush: *mut c_void) -> c_int;
    fn GdipCreatePen1(color: u32, width: f32, unit: c_int, pen: *mut *mut c_void) -> c_int;
    fn GdipDeletePen(pen: *mut c_void) -> c_int;
    fn GdipDrawLine(g: *mut c_void, pen: *mut c_void, x1: f32, y1: f32, x2: f32, y2: f32) -> c_int;
    fn GdipDrawArc(g: *mut c_void, pen: *mut c_void, x: f32, y: f32, width: f32, height: f32, start_angle: f32, sweep_angle: f32) -> c_int;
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
    line_spacing: usize,
    dark: bool,
    maximized: bool,
    find_focused: bool,
    find_failed: bool,
    font_size: i32,
    find_visible: bool,
    find_edit: HWND,
    popup_menu: Option<MenuId>,
    hover_menu: Option<MenuId>,
    hover_window_button: Option<u8>,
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
            let margin = (46.0 * dpi as f32 / 96.0).round() as isize;
            tab.editor.set_margin_width(margin);
        }
        self.layout();
        self.invalidate();
    }

    fn active_tab(&mut self) -> Option<&mut Tab> {
        self.tabs.get_mut(self.active)
    }

    /// 单文档（记事本式）：销毁当前文档，换成新文档
    fn replace_document(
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
        if let Some(old) = self.tabs.pop() {
            unsafe {
                take_orig(old.editor.hwnd);
                DestroyWindow(old.editor.hwnd);
            }
        }
        self.active = 0;
        self.new_tab(title, path, fmt, text, read_only, encoding, raw, had_bom);
    }

    /// 替换文档前的未保存确认；返回 true 表示可以继续
    fn confirm_replace(&mut self) -> bool {
        let dirty = self.tabs.get(self.active).map(|t| t.dirty).unwrap_or(false);
        if !dirty {
            return true;
        }
        let r = unsafe {
            MessageBoxW(
                self.hwnd,
                w!("此文件有未保存的更改，保存吗？"),
                w!("CrabPad"),
                MB_YESNO | MB_ICONWARNING,
            )
        };
        if r == IDYES {
            self.save_active()
        } else {
            true // 放弃更改
        }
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
            ed.set_font_size(self.font_size as isize);
            ed.set_margin_width((46.0 * self.dpi as f32 / 96.0).round() as isize);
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
        if !self.confirm_replace() {
            return;
        }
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
                self.replace_document(name, Some(path), fmt, &text, read_only, enc, bytes, had_bom);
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
            Action::New => {
                if self.confirm_replace() {
                    self.replace_document("未命名".into(), None, Format::Plain, "", false, Encoding::Utf8, Vec::new(), false);
                }
            }
            Action::Open => self.open_dialog(),
            Action::Save => {
                self.save_active();
            }
            Action::SaveAs => {
                self.save_as();
            }
            Action::CloseTab => {
                if self.confirm_replace() {
                    self.replace_document("未命名".into(), None, Format::Plain, "", false, Encoding::Utf8, Vec::new(), false);
                }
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
        let items = if m == MenuId::Format { format_menu_items(fmt) } else { menu_items(m) };
        match items[i].1 {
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
            let command = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY, point.x, point.y, 0, self.hwnd, std::ptr::null());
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
        unsafe { InvalidateRect(self.hwnd, std::ptr::null(), 0); }
    }

    fn invalidate_status(&self) {
        let (w, h) = self.size();
        let metrics = UiMetrics::from_dpi(self.dpi);
        let r = RECT { left: 0, top: h - metrics.status_h, right: w, bottom: h };
        unsafe { InvalidateRect(self.hwnd, &r, 0); }
    }

    fn size(&self) -> (i32, i32) {
        let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        unsafe { GetClientRect(self.hwnd, &mut r); }
        (r.right, r.bottom)
    }

    fn layout(&mut self) {
        let (w, h) = self.size();
        let ui = UiLayout::calculate_for_dpi(w, h, self.dpi, self.find_visible);
        let line_spacing = LINE_SPACING_STEPS[self.line_spacing] as isize;
        if let Some(t) = self.active_tab() {
            let r = ui.editor;
            unsafe { MoveWindow(t.editor.hwnd, r.left, r.top, r.width(), r.height(), 1); }
            t.editor.set_line_spacing(line_spacing);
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
        let height = if *action == Action::Sep { metrics.item_h / 2 } else { metrics.item_h };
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
            .map(|(_, action)| if *action == Action::Sep { metrics.item_h / 2 } else { metrics.item_h })
            .sum::<i32>()
}

#[cfg(test)]
fn popup_item_at_items(metrics: PopupMetrics, items: &[(&str, Action)], y: i32) -> Option<usize> {
    items.iter().enumerate().find_map(|(index, (_, action))| {
        (*action != Action::Sep && popup_row_rect(metrics, items, index).contains(metrics.width / 2, y))
            .then_some(index)
    })
}

fn native_menu_item_index(command: usize, count: usize) -> Option<usize> {
    const BASE: usize = 5000;
    command.checked_sub(BASE).filter(|index| *index < count)
}

fn paint_copy_rect(dirty: RECT, width: i32, height: i32) -> RECT {
    let clipped = rect(dirty.left.max(0), dirty.top.max(0), dirty.right.min(width), dirty.bottom.min(height));
    if clipped.width() == 0 || clipped.height() == 0 {
        rect(0, 0, width.max(0), height.max(0))
    } else {
        clipped
    }
}

#[cfg(test)]
fn popup_client_rect(anchor: RECT, metrics: PopupMetrics, items: &[(&str, Action)], width: i32, height: i32) -> RECT {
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
                let ui = UiLayout::calculate_for_dpi(w, h, (*app).dpi, (*app).find_visible);
                let metrics = UiMetrics::from_dpi((*app).dpi);
                let fy = ui.find.map(|f| f.rect.top).unwrap_or(metrics.title_h + metrics.toolbar_h);
                let r = RECT { left: 80, top: fy, right: w, bottom: fy + metrics.find_h };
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
        GdipDrawArc(g.g, claw, cx - size * 0.32, cy - size * 0.32, size * 0.64, size * 0.64, 46.0, 268.0);
        GdipDeletePen(claw);
    }

    let tips = pen(coral, (size * 0.067).max(2.0));
    g.line(tips, cx + size * 0.105, cy - size * 0.172, cx + size * 0.273, cy - size * 0.281);
    g.line(tips, cx + size * 0.105, cy + size * 0.172, cx + size * 0.273, cy + size * 0.281);
    unsafe { GdipDeletePen(tips); }

    let cursor = pen(0xFFFFFFFF, (size * 0.039).max(2.0));
    let x = cx + size * 0.014;
    let top = cy - size * 0.141;
    let bottom = cy + size * 0.141;
    g.line(cursor, x - size * 0.057, top, x + size * 0.057, top);
    g.line(cursor, x, top, x, bottom);
    g.line(cursor, x - size * 0.057, bottom, x + size * 0.057, bottom);
    unsafe { GdipDeletePen(cursor); }
}

fn draw_crabpad_mark(g: &Gfx, x: f32, y: f32, size: f32) {
    let inset = (size / 32.0).max(0.5);
    let radius = size * 0.25;
    let background = solid(0xFF362B20); // GDI+ ARGB for #202B36
    g.fill_rounded(background, x + inset, y + inset, size - inset * 2.0, size - inset * 2.0, radius);
    unsafe { GdipDeleteBrush(background); }
    let edge = pen(0x75FFFFFF, 1.0);
    g.stroke_rounded(edge, x + inset + 0.5, y + inset + 0.5, size - inset * 2.0 - 1.0, size - inset * 2.0 - 1.0, (radius - 0.5).max(1.0));
    unsafe { GdipDeletePen(edge); }
    draw_crabpad_symbol(g, x + size / 2.0, y + size / 2.0, size);
}

fn window_title_label(title: Option<&str>, dirty: bool) -> String {
    let title = title.filter(|value| !value.is_empty()).unwrap_or("未命名");
    if dirty { format!("{} *", title) } else { title.to_string() }
}

/// 窗口标题（激活标签名）
fn self_title(app: &App) -> String {
    app.tabs
        .get(app.active)
        .map(|t| window_title_label(Some(&t.title), t.dirty))
        .unwrap_or_else(|| window_title_label(None, false))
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
        WM_NCCALCSIZE => {
            // 明确移除系统非客户区，标题栏完全由客户区自绘。
            if wp != 0 { return 0; }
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
            let title_h = UiMetrics::from_dpi((*app).dpi).title_h;
            if y < title_h {
                let buttons = UiLayout::calculate_for_dpi(w, h, (*app).dpi, (*app).find_visible).window_buttons;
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
            11 => self.run_action(Action::FontIncr),
            12 => self.run_action(Action::FontDecr),
            _ => {}
        }
    }

    fn on_lbuttondown(&mut self, x: i32, y: i32) {
        self.close_popup();
        // Windows 标题栏按钮：右上角最小化、最大化/还原、关闭。
        let title_h = UiMetrics::from_dpi(self.dpi).title_h;
        if y < title_h {
            let buttons = UiLayout::calculate_for_dpi(self.size().0, self.size().1, self.dpi, self.find_visible).window_buttons;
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
        let ui = UiLayout::calculate_for_dpi(self.size().0, self.size().1, self.dpi, self.find_visible);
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
        if self.find_visible {
            let ui = UiLayout::calculate_for_dpi(self.size().0, self.size().1, self.dpi, true);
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
        if self.find_visible {
            let ui = UiLayout::calculate_for_dpi(w, h, self.dpi, true);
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
}

fn paint(app: &mut App) {
    unsafe {
        let (c_chrome, c_text, c_text2, _c_accent, c_danger, _c_border, _c_white) = chrome(app.dark);
        let (_a_chrome, _a_white, a_hover, a_border, a_accent, a_editor) = chrome_a(app.dark);
        let mut ps = PAINTSTRUCT::default();
        let paint_hdc = BeginPaint(app.hwnd, &mut ps);
        let (w, h) = app.size();
        let buffer_dc = CreateCompatibleDC(paint_hdc);
        let buffer_bitmap = CreateCompatibleBitmap(paint_hdc, w.max(1), h.max(1));
        let previous_bitmap = SelectObject(buffer_dc, buffer_bitmap);
        let hdc = buffer_dc;
        let ui = UiLayout::calculate_for_dpi(w, h, app.dpi, app.find_visible);
        let bg = CreateSolidBrush(c_chrome);
        let r = RECT { left: 0, top: 0, right: w, bottom: h };
        FillRect(hdc, &r, bg);
        DeleteObject(bg);
        // 用 GDI 直接绘制基础层，避免 GDI+ 初始化/设备上下文差异导致标题栏退回浅色。
        let title_bg = CreateSolidBrush(CHROME);
        let title_r = RECT { left: 0, top: 0, right: w, bottom: ui.title.bottom };
        FillRect(hdc, &title_r, title_bg);
        DeleteObject(title_bg);
        let toolbar_bg = CreateSolidBrush(WHITE);
        let toolbar_r = RECT { left: 0, top: ui.toolbar.top, right: w, bottom: ui.toolbar.bottom };
        FillRect(hdc, &toolbar_r, toolbar_bg);
        DeleteObject(toolbar_bg);
        let gfx = Gfx::from_hdc(hdc);

        let metrics = UiMetrics::from_dpi(app.dpi);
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
            let color = if index == 2 && app.hover_window_button == Some(2) { 0xFFFFFF } else { c_text2 };
            draw_text_rect_center(hdc, app.ui_font, color, *r, glyph);
        }
        // 左侧品牌与当前文件名。
        if let Some(g) = &gfx {
            draw_crabpad_mark(g, 14.0, 8.0, 25.0);
        }
        draw_text_rect(hdc, app.ui_semibold, c_text, 47, ui.title.top, 68, ui.title.height(), "CrabPad");
        let title = self_title(app);
        let title_text = rect(125, ui.title.top, buttons.minimize.left - 14, ui.title.bottom);
        draw_text_rect_center(hdc, app.ui_font, c_text2, title_text, &title);

        // ===== 工具栏（44px）：菜单 + 右侧图标 =====
        let toolbar_top = ui.toolbar.top as f32;
        // 菜单按钮（半粗体）
        for m in 0..4 {
            let menu = match m { 0 => MenuId::File, 1 => MenuId::Edit, 2 => MenuId::Format, _ => MenuId::View };
            let x = metrics.menu_x0 + m * metrics.menu_bw;
            if app.hover_menu == Some(menu) {
                if let Some(g) = &gfx {
                    let br = solid(a_hover);
                    let menu_button = ui.menu_buttons[m as usize];
                    let menu_y = menu_button.top + (menu_button.height() - metrics.menu_bh) / 2;
                    g.fill_rounded(br, menu_button.left as f32, menu_y as f32, metrics.menu_bw as f32, metrics.menu_bh as f32, 7.0);
                    GdipDeleteBrush(br);
                }
            }
            let mut label = menu_label(menu).to_string();
            if app.popup_menu == Some(menu) {
                label = format!("{} ▾", label);
            }
            let my = metrics.title_h + (metrics.toolbar_h - metrics.menu_bh) / 2;
            let mr = rect(x, my, x + metrics.menu_bw, my + metrics.menu_bh);
            draw_text_rect_center(hdc, app.ui_semibold, c_text, mr, &label);
        }
        // 右侧图标按钮：查找 / A- / A+ / 换行（从右往左）
        let iy = toolbar_top + (metrics.toolbar_h - 18) as f32 / 2.0;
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

        // ===== 白色编辑卡片（空状态同样保持卡片结构）=====
        {
            if let Some(g) = &gfx {
                let card_top = if app.find_visible {
                    ui.find.map(|f| f.rect.bottom).unwrap_or(ui.toolbar.bottom) as f32
                } else {
                    ui.toolbar.bottom as f32
                };
                let card_bottom = ui.status.top as f32;
                let br = solid(a_editor);
                g.fill_rounded(
                    br,
                    metrics.editor_inset as f32,
                    card_top,
                    (w - metrics.editor_inset * 2) as f32,
                    card_bottom - card_top,
                    8.0,
                );
                GdipDeleteBrush(br);
            }
        }

        // ===== 查找栏 =====
        if app.find_visible {
            let find = ui.find.expect("visible find bar has layout");
            let fy = find.rect.top;
            if let Some(g) = &gfx {
                let sep = pen(a_border, 1.0);
                g.line(sep, 0.0, fy as f32 - 0.5, w as f32, fy as f32 - 0.5);
                GdipDeletePen(sep);
            }
            draw_text_rect(hdc, app.ui_font, c_text2, 16, fy, 70, metrics.find_h, "查找");
            // 输入框：圆角边框 + 聚焦蓝晕
            if let Some(g) = &gfx {
                let ix = find.input.left as f32;
                let iy2 = find.input.top as f32;
                let iw = find.input.width() as f32;
                let ih = find.input.height() as f32;
                if app.find_focused {
                    let ring = solid(0x22000000 | (a_accent & 0xFFFFFF));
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
                let br = solid(if app.hover_find_next { a_accent } else { 0xE6000000u32 | (a_accent & 0xFFFFFF) });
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
            let cy = ey + ui.editor.height() / 2;
            if let Some(g) = &gfx {
                draw_crabpad_mark(g, w as f32 / 2.0 - 30.0, (cy - 64) as f32, 60.0);
            }
            let title_r = rect(0, cy, w, cy + 30);
            let hint_r = rect(0, cy + 32, w, cy + 54);
            draw_text_rect_center(hdc, app.ui_semibold, c_text, title_r, "新建文档");
            draw_text_rect_center(hdc, app.status_font, c_text2, hint_r, "开始输入，或拖入文件到窗口打开 · Ctrl+S 保存");
        }

        // ===== 状态栏（右侧状态组）=====
        let sy = ui.status.top;
        if let Some(g) = &gfx {
            let sep = pen(a_border, 1.0);
            g.line(sep, 0.0, sy as f32 - 0.5, w as f32, sy as f32 - 0.5);
            GdipDeletePen(sep);
        }
        let spacing_s = format!("行间距：{}", line_spacing_label(app.line_spacing));
        let saved_s = if app.tabs.get(app.active).map(|t| t.dirty).unwrap_or(false) { "未保存" } else { "已保存" };
        let mut rx = ui.status_parts.right.right;
        let (fmt, enc, pos, size_s, ro, wrap_s) = app.status_text();
        let format_s = format!("{} · {} · {}", fmt, enc, size_s);
        for s in [wrap_s.as_str(), spacing_s.as_str(), ro.as_str(), pos.as_str(), format_s.as_str(), saved_s] {
            if s.is_empty() { continue; }
            let tw = text_width(s, app.status_font) + 18;
            let next = (rx - tw).max(metrics.editor_inset);
            draw_text_rect(hdc, app.status_font, if s == saved_s { if saved_s == "已保存" { 0x5A8B23 } else { c_danger } } else { c_text2 }, next, sy, rx - next, metrics.status_h, s);
            rx = next;
        }

        if let Some(g) = &gfx {
            GdipDeleteGraphics(g.g);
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
            line_spacing: 1,
            dark: false,
            maximized: false,
            find_focused: false,
            find_failed: false,
            font_size: 14,
            find_visible: false,
            find_edit: std::ptr::null_mut(),
            popup_menu: None,
            hover_menu: None,
            hover_window_button: None,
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
            ACCEL { fVirt: FVIRTKEY | FCONTROL, key: 0xBB, cmd: 11 }, // Ctrl + '+'
            ACCEL { fVirt: FVIRTKEY | FCONTROL, key: 0xBD, cmd: 12 }, // Ctrl + '-'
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

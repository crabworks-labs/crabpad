//! CrabPad v2 —— Scintilla 内核 + 苹果风格 UI（Win32 原生，非浏览器）。
//!
//! 设计语言：浅色苹果风（#F5F5F7 灰底、白卡片药丸标签、圆角、蓝色 #007AFF 点缀、
//! Segoe UI 字体、hairline 分隔线），GDI+ 抗锯齿绘制。

// release 不弹 CMD 控制台窗口
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// Win32 回调里大量直接调用 unsafe API，按惯例统一放行（代码本身在 unsafe 函数内）
#![allow(unsafe_op_in_unsafe_fn)]

mod app;
mod dwrite;
mod editor;
mod ffi;
mod lang;
mod layout;
mod markdown;
mod menus;
mod paint;
mod preview;
mod theme;

use std::ffi::c_void;
use std::os::raw::{c_char, c_int};
use std::path::PathBuf;
use std::sync::Mutex;

use ffi::*;
use app::*;
use editor::Editor;
use lang::*;
use layout::*;
use menus::*;
use paint::*;
use theme::*;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

const DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2: isize = -4;

pub(crate) type WndProc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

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
    fn GetTickCount() -> u32;
}

/// 用默认浏览器/关联程序打开 URL（任务 1.9 链接交互）
pub(crate) fn shell_open_url(url: &str) {
    let file: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        ShellExecuteW(0, std::ptr::null(), file.as_ptr(), std::ptr::null(), std::ptr::null(), 1);
    }
}

/// 单调毫秒数（双击检测）
pub(crate) fn ticks_now() -> u32 {
    unsafe { GetTickCount() }
}

pub(crate) static ORIG: Mutex<Vec<(usize, WndProc)>> = Mutex::new(Vec::new());

pub(crate) static UI_DUMP_PATH: Mutex<Option<PathBuf>> = Mutex::new(None);

pub(crate) static UI_DUMP_READY: Mutex<bool> = Mutex::new(false);

pub(crate) fn set_orig(h: HWND, p: WndProc) {
    if let Ok(mut v) = ORIG.lock() {
        v.push((h as usize, p));
    }
}

pub(crate) fn take_orig(h: HWND) -> Option<WndProc> {
    if let Ok(mut v) = ORIG.lock() {
        if let Some(i) = v.iter().position(|(hw, _)| *hw == h as usize) {
            return Some(v.remove(i).1);
        }
    }
    None
}

pub(crate) fn get_orig(h: HWND) -> Option<WndProc> {
    if let Ok(v) = ORIG.lock() {
        return v.iter().find(|(hw, _)| *hw == h as usize).map(|(_, p)| *p);
    }
    None
}

#[repr(C)]
#[allow(non_snake_case)] // 字段名与 Win32 SDK 保持一致，便于对照文档
struct TRACKMOUSEEVENT {
    cbSize: u32,
    dwFlags: u32,
    hwndTrack: HWND,
    dwHoverTime: u32,
}

const TME_LEAVE: u32 = 0x0000_0002;

#[repr(C)]
struct NCCALCSIZE_PARAMS {
    rgrc: [RECT; 3],
}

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

pub(crate) const EDIT_MAX: u64 = 16 * 1024 * 1024;

pub(crate) const EM_SETMARGINS: u32 = 0x00D3;

pub(crate) const EC_LEFTMARGIN: usize = 0x0001;

pub(crate) const EC_RIGHTMARGIN: usize = 0x0002;

pub(crate) fn edit_margin_lparam(margin: i32) -> LPARAM {
    let margin = margin.clamp(0, u16::MAX as i32) as u16;
    ((margin as u32) | ((margin as u32) << 16)) as LPARAM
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

#[repr(C)]
pub(crate) struct GdiplusStartupInput {
    gdiplus_version: u32,
    debug_event_callback: *mut c_void,
    suppress_background_thread: i32,
    suppress_external_codecs: i32,
}

#[repr(C)]
pub(crate) struct MARGINS {
    pub(crate) left: i32,
    pub(crate) right: i32,
    pub(crate) top: i32,
    pub(crate) bottom: i32,
}

pub(crate) const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;

pub(crate) const DWMWCP_ROUND: i32 = 2;

pub(crate) unsafe extern "system" fn sci_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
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

pub(crate) unsafe extern "system" fn edit_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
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

pub(crate) static GOTO_STATE: std::sync::Mutex<bool> = std::sync::Mutex::new(false);

pub(crate) unsafe extern "system" fn goto_edit_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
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
        WM_MOUSEWHEEL => {
            if !app.is_null() && (*app).preview_mode {
                let delta = ((wp >> 16) & 0xFFFF) as i16 as i32;
                (*app).preview_scroll(delta);
            }
            0
        }
        WM_KEYDOWN if wp as u32 == 0x1B && !app.is_null() && (*app).preview_mode => {
            // ESC：放大图 → 退出预览 → 现有逻辑
            if (*app).preview_zoom.is_some() {
                (*app).preview_zoom = None;
            } else {
                (*app).run_action(Action::MdPreview);
            }
            (*app).invalidate();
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
                (*app).hover_pv_toggle = false;
                (*app).hover_pv_link = None;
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

const FVIRTKEY: u8 = 0x01;

const FCONTROL: u8 = 0x08;

const FSHIFT: u8 = 0x04;

const FALT: u8 = 0x10;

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
            preview_text_version: 0,
            preview_mode: false,
            preview_cache: None,
            preview_scroll_y: 0,
            hover_pv_toggle: false,
            preview_zoom: None,
            pv_last_click: (0, 0, 0),
            hover_pv_link: None,
            images: Vec::new(),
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
                fVirt: FVIRTKEY | FCONTROL | FSHIFT,
                key: b'P' as u16,
                cmd: 16,
            }, // Ctrl+Shift+P Markdown 预览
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
        let mut dump_preview = false;
        let mut files: Vec<PathBuf> = Vec::new();
        let mut cli_args = std::env::args().skip(1);
        while let Some(a) = cli_args.next() {
            match a.as_str() {
                "--ui-dump" => dump_path = cli_args.next().map(PathBuf::from),
                "--dark" => dump_dark = true,
                "--preview" => dump_preview = true,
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
        // --preview：激活标签为 Markdown 时进入预览（须在 UI_DUMP_READY 置位前）
        if dump_preview {
            let is_md = app
                .tabs
                .get(app.active)
                .map(|t| t.fmt == Format::Markdown)
                .unwrap_or(false);
            if is_md {
                app.run_action(Action::MdPreview);
            }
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
        // 释放预览图片 GDI+ 句柄
        for (_, img, _, _) in &app.images {
            unsafe {
                crate::ffi::GdipDisposeImage(*img as *mut std::ffi::c_void);
            }
        }
        if !hacc.is_null() {
            DestroyAcceleratorTable(hacc);
        }
        GdiplusShutdown(token);
    }
}

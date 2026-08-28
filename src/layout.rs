//! 布局层：DPI 度量、窗口几何计算、标签/查找面板布局（纯计算，无副作用）。
//! 所有布局尺寸的唯一来源（AGENTS.md 硬性约定 4：禁止写死像素）。

use windows_sys::Win32::Foundation::{HWND, LRESULT, POINT, RECT};
#[cfg(test)]
use windows_sys::Win32::Foundation::SIZE;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

use crate::lang::{self, Format};
use crate::Action;

pub(crate) const LINE_SPACING_STEPS: [i32; 3] = [0, 4, 9];

pub(crate) fn line_spacing_index(action: Action) -> Option<usize> {
    match action {
        Action::LineSpacing1 => Some(0),
        Action::LineSpacing15 => Some(1),
        Action::LineSpacing2 => Some(2),
        _ => None,
    }
}

pub(crate) fn line_spacing_label(index: usize) -> &'static str {
    match index {
        0 => "1 倍行距",
        1 => "1.5 倍行距",
        _ => "2 倍行距",
    }
}

pub(crate) struct UiMetrics {
    pub(crate) factor: f32,
    pub(crate) title_h: i32,
    pub(crate) toolbar_h: i32,
    pub(crate) status_h: i32,
    pub(crate) editor_inset: i32,
    pub(crate) tab_pill_h: i32,
    pub(crate) tab_max_w: i32,
    pub(crate) tab_min_w: i32,
    pub(crate) tab_gap: i32,
    pub(crate) menu_x0: i32,
    pub(crate) menu_bw: i32,
    pub(crate) menu_bh: i32,
    pub(crate) win_btn_w: i32,
    pub(crate) win_btn_h: i32,
    pub(crate) win_btn_gap: i32,
    pub(crate) win_btn_margin: i32,
    pub(crate) ui_font_h: i32,
    pub(crate) status_font_h: i32,
    pub(crate) pv_btn_w: i32,
    pub(crate) pv_btn_h: i32,
}

impl UiMetrics {
    pub(crate) fn from_dpi(dpi: u32) -> Self {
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
            pv_btn_w: px(34.0),
            pv_btn_h: px(28.0),
        }
    }
}

pub(crate) fn create_ui_fonts(dpi: u32) -> (HFONT, HFONT, HFONT) {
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

pub(crate) trait RectExt {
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

pub(crate) fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right: right.max(left),
        bottom: bottom.max(top),
    }
}

// ---------- 标题栏内嵌标签（浏览器式） ----------
#[derive(Clone, Copy)]
pub(crate) struct TitleTabSlot {
    pub(crate) index: usize,
    pub(crate) rect: RECT,
}

pub(crate) struct TitleTabsLayout {
    pub(crate) visible: Vec<TitleTabSlot>,
    pub(crate) hidden: Vec<usize>,
    pub(crate) plus: RECT,
    pub(crate) overflow: RECT, // 宽度为 0 表示无需溢出按钮
}

/// 纯几何：在 [left, right) 区间内排布标题栏标签药丸。
/// `widths` 为各标签期望宽度；active 必须可见。
/// 「⋯」溢出按钮与「＋」新建按钮**跟随标签队列流动**（紧贴队尾），
/// 不与右侧窗口按钮堆叠——右侧只保留三个窗口按钮，留出呼吸空间。
pub(crate) fn calculate_title_tabs(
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
pub(crate) fn preview_cut(bytes: &[u8], max: usize) -> usize {
    if bytes.len() <= max {
        return bytes.len();
    }
    match bytes[..max].iter().rposition(|&b| b == b'\n') {
        Some(i) => i + 1,
        None => max,
    }
}

#[cfg(test)]
pub(crate) fn place_popup(anchor: RECT, popup_size: SIZE, work_area: RECT) -> POINT {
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
pub(crate) struct WindowButtons {
    pub(crate) minimize: RECT,
    pub(crate) maximize: RECT,
    pub(crate) close: RECT,
}

/// 右侧窗口按钮：现代极简——小尺寸圆角按钮，与标签药丸同一视觉带（底边留 4px），
/// 不占满整列标题栏；hover 时才显示圆角背景（最小化/最大化淡灰，关闭为红）。
pub(crate) fn calculate_window_buttons(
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
pub(crate) struct FindLayout {
    pub(crate) rect: RECT,
    pub(crate) title: RECT,
    pub(crate) controls: RECT,
    pub(crate) corner_radius: i32,
    pub(crate) input: RECT,
    pub(crate) input_repl: RECT,
    pub(crate) case_r: RECT,
    pub(crate) regex_r: RECT,
    pub(crate) replace: RECT,
    pub(crate) replace_all: RECT,
    pub(crate) next: RECT,
    pub(crate) close: RECT,
    pub(crate) feedback: RECT,
    pub(crate) title_text: RECT,
    pub(crate) find_label: RECT,
    pub(crate) replace_label: RECT,
}

#[derive(Clone, Copy)]
pub(crate) struct StatusLayout {
    pub(crate) right: RECT,
}

#[derive(Clone, Copy)]
pub(crate) struct UiLayout {
    #[allow(dead_code)] // 布局语义保留（测试断言使用）；title 背景由全屏 chrome 覆盖
    pub(crate) title: RECT,
    pub(crate) toolbar: RECT,
    pub(crate) find: Option<FindLayout>,
    pub(crate) editor: RECT,
    pub(crate) status: RECT,
    pub(crate) status_parts: StatusLayout,
    pub(crate) menu_buttons: [RECT; 4],
    pub(crate) window_buttons: WindowButtons,
    pub(crate) pv_toggle: RECT,
}

pub(crate) fn document_state_label(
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

pub(crate) fn format_text_for_action(action: Action, text: &str) -> Result<String, String> {
    match action {
        Action::JsonFormat => lang::format_json(text),
        Action::JsonMinify => lang::minify_json(text),
        Action::SqlFormat => lang::format_sql(text),
        _ => Err("不支持的格式化操作".to_string()),
    }
}

pub(crate) fn format_action_enabled(action: Action, fmt: Format) -> bool {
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

pub(crate) fn should_close_find_for_document_change() -> bool {
    true
}

pub(crate) fn find_default_right_inset(dpi: u32) -> i32 {
    (48.0 * dpi.max(96) as f32 / 96.0).round() as i32
}

pub(crate) fn find_popup_style() -> u32 {
    // WS_CLIPCHILDREN：双缓冲位块回拷时排除两个 EDIT 子窗口，避免输入框被覆盖闪烁。
    WS_POPUP | WS_VISIBLE | WS_CLIPCHILDREN
}

pub(crate) fn find_popup_ex_style() -> u32 {
    WS_EX_TOOLWINDOW
}

#[cfg(test)]
pub(crate) fn find_text_min_width(label: &str, factor: f32) -> i32 {
    let glyphs = label.chars().count().max(1) as f32;
    (glyphs * 14.0 * factor).ceil() as i32 + (12.0 * factor).ceil() as i32
}

pub(crate) fn find_edit_margin(dpi: u32) -> i32 {
    ((8.0 * dpi.max(96) as f32 / 96.0).round() as i32).max(8)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OwnerWindowRelayoutKind {
    Size,
    Move,
    DpiChanged,
}

pub(crate) fn owner_window_relayout_kind(msg: u32) -> Option<OwnerWindowRelayoutKind> {
    match msg {
        WM_SIZE => Some(OwnerWindowRelayoutKind::Size),
        WM_MOVE => Some(OwnerWindowRelayoutKind::Move),
        WM_DPICHANGED => Some(OwnerWindowRelayoutKind::DpiChanged),
        _ => None,
    }
}

pub(crate) fn find_popup_creation_state(popup: HWND) -> (bool, HWND, HWND, HWND) {
    (
        !popup.is_null(),
        popup,
        std::ptr::null_mut(),
        std::ptr::null_mut(),
    )
}

pub(crate) fn constrain_find_popup_position(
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

pub(crate) fn find_popup_hit_test(find: FindLayout, x: i32, y: i32) -> LRESULT {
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
pub(crate) enum FindActivation {
    CreatePopup,
    FocusExisting,
}

pub(crate) fn find_activation(visible: bool, popup_available: bool) -> FindActivation {
    if visible && popup_available {
        FindActivation::FocusExisting
    } else {
        FindActivation::CreatePopup
    }
}

pub(crate) fn find_popup_offset_after_move(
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
    pub(crate) fn calculate(width: i32, height: i32, find_visible: bool) -> Self {
        Self::calculate_for_dpi(width, height, 96, find_visible)
    }

    pub(crate) fn calculate_for_dpi(width: i32, height: i32, dpi: u32, find_visible: bool) -> Self {
        Self::calculate_for_dpi_with_find_offset(width, height, dpi, find_visible, (0, 0))
    }

    pub(crate) fn calculate_for_dpi_with_find_offset(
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
            // 工具栏最右：预览切换眼睛按钮（右侧留 editor_inset 边距）
            pv_toggle: {
                let bx = width - metrics.editor_inset - metrics.pv_btn_w;
                let by = title_bottom + (metrics.toolbar_h - metrics.pv_btn_h) / 2;
                rect(bx, by, bx + metrics.pv_btn_w, by + metrics.pv_btn_h)
            },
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

pub(crate) fn offset_rect(r: RECT, dx: i32, dy: i32) -> RECT {
    rect(r.left + dx, r.top + dy, r.right + dx, r.bottom + dy)
}

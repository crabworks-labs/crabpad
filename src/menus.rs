//! 菜单层：弹出下拉菜单与溢出菜单的几何计算（GDI 绘制）。

use windows_sys::Win32::Foundation::RECT;
#[cfg(test)]
use crate::Action;
use crate::layout::*;

#[cfg(test)]
#[derive(Clone, Copy)]
pub(crate) struct PopupMetrics {
    pub(crate) width: i32,
    pub(crate) item_h: i32,
    pub(crate) inset: i32,
}

#[cfg(test)]
pub(crate) fn popup_metrics(dpi: u32, _item_count: usize) -> PopupMetrics {
    let factor = UiMetrics::from_dpi(dpi).factor;
    PopupMetrics {
        width: (186.0 * factor).round() as i32,
        item_h: (30.0 * factor).round() as i32,
        inset: (8.0 * factor).round() as i32,
    }
}

#[cfg(test)]
pub(crate) fn popup_item_rect(metrics: PopupMetrics, index: usize) -> RECT {
    let top = metrics.inset / 2 + index as i32 * metrics.item_h;
    rect(6, top + 2, metrics.width - 6, top + metrics.item_h - 2)
}

#[cfg(test)]
pub(crate) fn popup_item_at(metrics: PopupMetrics, y: i32, item_count: usize) -> Option<usize> {
    (0..item_count).find(|index| popup_item_rect(metrics, *index).contains(metrics.width / 2, y))
}

#[cfg(test)]
pub(crate) fn popup_row_rect(metrics: PopupMetrics, items: &[(&str, Action)], index: usize) -> RECT {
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
pub(crate) fn popup_rows_height(metrics: PopupMetrics, items: &[(&str, Action)]) -> i32 {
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
pub(crate) fn popup_item_at_items(metrics: PopupMetrics, items: &[(&str, Action)], y: i32) -> Option<usize> {
    items.iter().enumerate().find_map(|(index, (_, action))| {
        (*action != Action::Sep
            && popup_row_rect(metrics, items, index).contains(metrics.width / 2, y))
        .then_some(index)
    })
}

pub(crate) fn native_menu_item_index(command: usize, count: usize) -> Option<usize> {
    pub(crate) const BASE: usize = 5000;
    command.checked_sub(BASE).filter(|index| *index < count)
}

pub(crate) fn paint_copy_rect(dirty: RECT, width: i32, height: i32) -> RECT {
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
pub(crate) fn popup_client_rect(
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

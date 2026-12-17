//! 输入焦点、指针路径和滚动路由。命中沿用上一帧的解析副本与字体度量。
use super::*;

mod forms;
mod keyboard;
mod pointer;

pub(super) struct FormState {
    pub(super) id: u32,
    pub(super) input: crate::input::TextInput,
}

/// 移动只发 input 预览，松开发一次 change；inset 与 paint_range 的滑块半径同源。
pub(super) struct RangeDrag {
    pub(super) id: u32,
    pub(super) x: f32,
    pub(super) width: f32,
    pub(super) inset: f32,
    pub(super) min: f64,
    pub(super) max: f64,
}

fn range_sample_at(drag: &RangeDrag, x: f32) -> f64 {
    let span = drag.width - 2.0 * drag.inset;
    let fraction = if span > 0.0 {
        ((x - drag.x - drag.inset) / span).clamp(0.0, 1.0)
    } else {
        0.0
    };
    drag.min + (drag.max - drag.min) * fraction as f64
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct LogTextPoint {
    id: u32,
    byte: usize,
}

/// 选区只属于当前渲染窗口；回包换窗时即使复用了行节点，也不能继续复制旧选区。
pub(super) struct LogSelection {
    body: u32,
    revision: u64,
    anchor: LogTextPoint,
    head: LogTextPoint,
    pub(super) dragging: bool,
}

fn has_class(node: &crate::vline::tree::Node, class: &str) -> bool {
    node.prop("class").is_some_and(|classes| classes.split_ascii_whitespace().any(|c| c == class))
}

fn log_text_rows(tree: &Tree, body: u32) -> impl Iterator<Item = (u32, u32)> + '_ {
    tree.get(body).into_iter().flat_map(|body| body.children.iter().copied()).filter_map(move |row| {
        let row_node = tree.get(row).filter(|node| has_class(node, "log-row"))?;
        let content = row_node.children.iter().find_map(|&id| tree.get(id).filter(|node| has_class(node, "log-content")))?;
        let text = content.children.iter().copied().find(|&id| tree.get(id).is_some_and(|node| has_class(node, "log-text")))?;
        Some((row, text))
    })
}

impl LogSelection {
    fn revision(tree: &Tree, body: u32) -> Option<u64> {
        tree.get(body).filter(|node| has_class(node, "log-rows"))?.prop("data-log-text-revision")?.parse().ok()
    }

    pub(super) fn cache_key(&self) -> (u32, u64, (u32, usize), (u32, usize)) {
        (self.body, self.revision, (self.anchor.id, self.anchor.byte), (self.head.id, self.head.byte))
    }

    pub(super) fn is_current(&self, tree: &Tree) -> bool {
        Self::revision(tree, self.body) == Some(self.revision) && crate::input::PointerTracker::connected(tree, self.body)
    }

    fn ranges(&self, tree: &Tree) -> Option<Vec<(u32, std::ops::Range<usize>)>> {
        if self.anchor == self.head || !self.is_current(tree) { return None; }
        let rows: Vec<_> = log_text_rows(tree, self.body).map(|(_, id)| id).collect();
        let mut from = (rows.iter().position(|&id| id == self.anchor.id)?, self.anchor.byte);
        let mut to = (rows.iter().position(|&id| id == self.head.id)?, self.head.byte);
        if from > to { std::mem::swap(&mut from, &mut to); }
        rows[from.0..=to.0].iter().enumerate().map(|(index, &id)| {
            let text = &tree.get(id)?.text;
            let start = if index == 0 { from.1 } else { 0 };
            let end = if index == to.0 - from.0 { to.1 } else { text.len() };
            text.get(start..end).map(|_| (id, start..end))
        }).collect()
    }

    pub(super) fn text(&self, tree: &Tree) -> Option<String> {
        let mut text = String::new();
        for (index, (id, range)) in self.ranges(tree)?.into_iter().enumerate() {
            if index != 0 { text.push('\n'); }
            text.push_str(tree.get(id)?.text.get(range)?);
        }
        Some(text)
    }

    pub(super) fn present(&self, tree: &mut Tree) {
        let Some(ranges) = self.ranges(tree) else { return };
        for (id, range) in ranges.into_iter().filter(|(_, range)| !range.is_empty()) {
            if let Some(node) = tree.nodes.get_mut(id as usize).and_then(Option::as_mut) {
                node.props.insert("__documentSelectionStart".into(), Some(range.start.to_string()));
                node.props.insert("__documentSelectionEnd".into(), Some(range.end.to_string()));
            }
        }
    }
}

pub(super) fn browser_key_name(key: &Key) -> String {
    crate::input::key_name(key)
}

/// 根在前；重复节点截断，避免坏父链无限循环。
pub(super) fn hover_path(tree: &crate::vline::tree::Tree, id: u32) -> Vec<u32> {
    let mut path = Vec::new();
    let mut cur = Some(id);
    while let Some(n) = cur {
        if path.contains(&n) {
            break;
        }
        path.push(n);
        cur = tree.get(n).and_then(|x| x.parent);
    }
    path.reverse();
    path
}

pub(super) fn nearest_scroll_container(
    tree: &Tree,
    id: u32,
    ranges: &HashMap<u32, ScrollRange>,
) -> Option<u32> {
    let mut cur = Some(id);
    while let Some(n) = cur {
        if ranges.contains_key(&n) {
            return Some(n);
        }
        cur = tree.get(n).and_then(|x| x.parent);
    }
    None
}

pub(super) fn nudge_scroll(
    offsets: &mut HashMap<u32, f32>,
    ranges: &HashMap<u32, ScrollRange>,
    id: u32,
    dy: f32,
) {
    let Some(range) = ranges.get(&id) else { return };
    let max = (range.content_h - range.client_h).max(0.0);
    let off = offsets.entry(id).or_insert(0.0);
    if !off.is_finite() {
        *off = 0.0;
    }
    *off = (*off + dy).clamp(0.0, max);
}

/// 离开从叶到根，进入从根到叶；共享祖先不派发。
pub(super) fn hover_chain_events(old: &[u32], new: &[u32]) -> Vec<(u32, &'static str)> {
    let old_set: std::collections::HashSet<u32> = old.iter().copied().collect();
    let new_set: std::collections::HashSet<u32> = new.iter().copied().collect();
    let mut events = Vec::new();
    for id in old.iter().rev() {
        if !new_set.contains(id) {
            events.push((*id, "mouseleave"));
        }
    }
    for id in new.iter() {
        if !old_set.contains(id) {
            events.push((*id, "mouseenter"));
        }
    }
    events
}

impl AppShell {
    pub(super) fn request_redraw(&mut self) {
        self.sched.mark_dirty();
        self.sync_blink_gate();
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    pub(super) fn reset_blink_phase(&mut self) {
        self.blink_anchor
            .store(blink_now_ms(), std::sync::atomic::Ordering::Release);
        self.set_editor_focus(true);
    }

    pub(super) fn reset_form_blink(&mut self) {
        self.blink_anchor
            .store(blink_now_ms(), std::sync::atomic::Ordering::Release);
        self.sync_blink_gate();
    }

    pub(super) fn set_editor_focus(&mut self, focused: bool) {
        if self.editor_focus != focused {
            self.editor_focus = focused;
            self.sched.mark_dirty();
            if let Some(w) = &self.window {
                w.request_redraw();
            }
        }
        self.sync_blink_gate();
    }

    /// 非活动态的 blink 线程阻塞于 recv；值未变不发，避免无谓唤醒。
    pub(super) fn sync_blink_gate(&mut self) {
        let want = blink_gate(
            self.shot.is_some(),
            self.window_focused || self.blink_force,
            self.editor_focus,
            self.tabs.get(self.active).is_some(),
            self.form.is_some(),
        );
        if self.blink_active_sent == want {
            return;
        }
        let sent = match &self.blink_tx {
            Some(tx) => tx.send(want),
            None => return,
        };
        if sent.is_err() {
            self.blink_tx = None;
        } else {
            self.blink_active_sent = want;
        }
    }

    pub(super) fn refresh_hover(&mut self) -> bool {
        let (mx, my) = (self.mouse[0], self.mouse[1]);
        let mut hover = None;
        let mut hover_overlay = None;
        if self.mouse_inside {
            if let Some(ov) = self.overlay.as_ref() {
                if let Some(layout) = self.overlay_layout.as_ref() {
                    hover_overlay = layout.hit_test_deep(ov.app().tree(), mx, my);
                }
            } else if let (Some(layout), Some(hit_tree)) =
                (self.chrome_layout.as_ref(), self.chrome_hit_tree.as_ref())
            {
                hover = layout.hit_test_deep(hit_tree, mx, my);
            }
        }
        let changed = hover != self.hover || hover_overlay != self.hover_overlay;
        let new_chain = match (self.chrome_hit_tree.as_ref(), hover) {
            (Some(tree), Some(id)) => hover_path(tree, id),
            _ => Vec::new(),
        };
        self.hover = hover;
        self.hover_overlay = hover_overlay;
        let old_chain = std::mem::take(&mut self.hover_chain);
        if old_chain != new_chain {
            self.dispatch_hover_chain(&old_chain, &new_chain);
        }
        self.hover_chain = new_chain;
        if self.overlay.is_none() {
            let want = hover.and_then(|id| {
                let tree = self.chrome_hit_tree.as_ref()?;
                let layout = self.chrome_layout.as_ref()?;
                let mut cur = id;
                for _ in 0..64 {
                    if let Some(c) = layout.cursors.get(&cur) {
                        return Some(match c {
                            crate::vline::style::CursorKind::Pointer => winit::window::CursorIcon::Pointer,
                            crate::vline::style::CursorKind::Text => winit::window::CursorIcon::Text,
                            crate::vline::style::CursorKind::Default => winit::window::CursorIcon::Default,
                        });
                    }
                    let parent = tree.get(cur).and_then(|n| n.parent);
                    cur = parent?;
                }
                None
            });
            let icon = want.unwrap_or(winit::window::CursorIcon::Default);
            if self.os_cursor != Some(icon) {
                if let Some(w) = self.window.as_ref() {
                    w.set_cursor(winit::window::Cursor::Icon(icon));
                }
                self.os_cursor = Some(icon);
            }
        }
        changed
    }

    /// Route native outside gestures without changing the compatibility tap chain.
    /// A miss (including over the Rust editor) still reaches this layer's document.
    pub(super) fn dispatch_outside_pointer(&mut self, event: &str) -> bool {
        let [mx, my] = self.mouse;
        let dpi = self.scale.dpi.max(0.25);
        let (app, presented) = if let Some(overlay) = self.overlay.as_mut() {
            let app = match overlay {
                Overlay::Menu { app } | Overlay::Picker { app, .. } | Overlay::Dialog { app, .. } => app,
            };
            (app, self.overlay_hit_tree.as_ref().zip(self.overlay_layout.as_ref()))
        } else {
            let Some(chrome) = self.chrome.as_mut() else { return false };
            (chrome, self.chrome_hit_tree.as_ref().zip(self.chrome_layout.as_ref()))
        };
        let target = if self.mouse_inside {
            presented.and_then(|(tree, layout)| layout.hit_test_deep(tree, mx, my))
                .filter(|&id| crate::input::PointerTracker::connected(app.tree(), id))
        } else { None };
        let Some(target) = target.or(app.tree().root) else { return false };
        let payload = json!({ "type": event, "x": mx / dpi, "y": my / dpi }).to_string();
        let fired = app.host().ctx.with(|ctx| {
            let vline: rquickjs::Object = ctx.globals().get("VLINE").expect("VLINE");
            let Ok(dispatch) = vline.get::<_, rquickjs::Function>("outsidePointer") else { return 0 };
            dispatch.call::<_, i32>((target, payload)).expect("outside pointer dispatch")
        });
        if fired == 0 { return false; }
        app.host().drain_jobs();
        app.sync();
        self.drain_acts();
        true
    }

    fn dispatch_hover_chain(&mut self, old: &[u32], new: &[u32]) {
        let events = hover_chain_events(old, new);
        if events.is_empty() {
            return;
        }
        if let Some(chrome) = self.chrome.as_mut() {
            chrome.tap_batch(&events, self.mouse[0], self.mouse[1]);
        }
    }

    pub(super) fn pointer_state(&self, overlay: bool) -> crate::vline::tree::PointerState {
        if overlay {
            crate::vline::tree::PointerState { hover: self.hover_overlay, focus: None, active: None }
        } else {
            crate::vline::tree::PointerState { hover: self.hover, focus: self.focus, active: self.active_target }
        }
    }

    pub(super) fn editor_rect(&self) -> Option<[f32; 4]> {
        let tree = self.chrome_hit_tree.as_ref()?;
        let layout = self.chrome_layout.as_ref()?;
        let (w, h) = self.renderer.as_ref()?.size();
        editor_rect_from(tree, layout, w, h)
    }

    pub(super) fn content_height(&self) -> f32 {
        let lines = self.tabs.get(self.active).map(|t| t.surface.line_count()).unwrap_or(0) as f32;
        lines * self.scale.line_h() + 2.0 * self.scale.pad()
    }

    pub(super) fn wheel_delta(&mut self, delta: MouseScrollDelta) -> bool {
        let unit = self.scale.line_h();
        let (x, y) = match delta {
            MouseScrollDelta::LineDelta(x, y) => (x * 3.0, y * 3.0),
            MouseScrollDelta::PixelDelta(p) => (p.x as f32 / unit, p.y as f32 / unit),
        };
        let shift = self.modifiers.shift_key() && x == 0.0 && y != 0.0;
        if self.overlay.is_none() && (x != 0.0 || shift) {
            let range = self.chrome_hit_tree.as_ref().zip(self.chrome_layout.as_ref()).and_then(|(tree, layout)| {
                let id = tree.find_by_class("log-rows")?;
                let hit = layout.hit_test_deep(tree, self.mouse[0], self.mouse[1])?;
                tree.ancestors_inclusive(hit).contains(&id).then(|| (id, layout.horizontal_scroll_range(id)))
            });
            if let Some((id, range)) = range {
                let moved = range.is_some_and(|range| crabpad_runtime::scroll::ScrollState::nudge(
                    &mut self.chrome_scroll_x, id, range, -if shift { y * unit } else { x * unit }));
                return if shift || y == 0.0 { self.dismiss_context_menu() || moved }
                    else { self.wheel_scroll(y) || moved };
            }
        }
        self.wheel_scroll(y)
    }

    /// 接层命中即消费，滚轮不穿透模态遮罩。
    pub(super) fn wheel_scroll(&mut self, lines: f32) -> bool {
        let closed = self.dismiss_context_menu();
        let (mx, my) = (self.mouse[0], self.mouse[1]);
        let dy = -lines * self.scale.line_h();
        if self.overlay.is_some() {
            if let (Some(layout), Some(tree)) = (self.overlay_layout.as_ref(), self.overlay_hit_tree.as_ref()) {
                if let Some(hit) = layout.hit_test_deep(tree, mx, my) {
                    if let Some(id) = nearest_scroll_container(tree, hit, &self.overlay_scroll_ranges) {
                        nudge_scroll(&mut self.overlay_scroll, &self.overlay_scroll_ranges, id, dy);
                    }
                    return true;
                }
            }
            return closed;
        }
        if let (Some(layout), Some(tree)) = (self.chrome_layout.as_ref(), self.chrome_hit_tree.as_ref()) {
            if let Some(hit) = layout.hit_test_deep(tree, mx, my) {
                if let Some(id) = nearest_scroll_container(tree, hit, &self.chrome_scroll_ranges) {
                    nudge_scroll(&mut self.chrome_scroll, &self.chrome_scroll_ranges, id, dy);
                    return true;
                }
            }
        }
        let Some(rect) = self.editor_rect() else { return closed };
        let [ex, ey, ew, eh] = rect;
        if mx < ex || mx >= ex + ew || my < ey || my >= ey + eh {
            return closed;
        }
        let content_h = self.content_height();
        let Some(tab) = self.tabs.get_mut(self.active) else { return closed };
        tab.scroll_y = crate::view::clamp_scroll(tab.scroll_y + dy, eh, content_h);
        true
    }

    pub(super) fn clamp_scroll_to_caret(&mut self) {
        let Some(rect) = self.editor_rect() else { return };
        let [_, _ey, _, eh] = rect;
        let lh = self.scale.line_h();
        let pad = self.scale.pad();
        let caret_line = self.tabs.get(self.active).map(|t| t.surface.caret_line()).unwrap_or(1);
        let caret_top = pad + (caret_line.saturating_sub(1)) as f32 * lh;
        let content_h = self.content_height();
        let Some(tab) = self.tabs.get_mut(self.active) else { return };
        if caret_top - tab.scroll_y < 0.0 {
            tab.scroll_y = caret_top - pad;
        } else if caret_top + lh - tab.scroll_y > eh - pad {
            tab.scroll_y = caret_top + lh - (eh - pad);
        }
        tab.scroll_y = crate::view::clamp_scroll(tab.scroll_y, eh, content_h);
    }

    pub(super) fn hit_caret_at(&mut self, x: f32, y: f32) -> Pos {
        let Some(rect) = self.editor_rect() else { return Pos { line: 1, col: 1 } };
        let [ex, ey, _, _] = rect;
        let pad = self.scale.pad();
        let lh = self.scale.line_h();
        let nlines = self.tabs.get(self.active).map(|t| t.surface.line_count()).unwrap_or(1);
        let family = self.active_font_family();
        let gutter_w = {
            let f = self.font.as_mut().expect("font ready");
            crate::view::gutter_width_family(f, nlines + 1, self.scale.font_size(), pad, &family)
        };
        let text_x = ex + gutter_w + pad;
        let text_y = ey + pad;
        let scroll_y = self.tabs.get(self.active).map(|t| t.scroll_y).unwrap_or(0.0);
        let rel = y - text_y + scroll_y;
        let line0 = if rel < 0.0 { 0 } else { ((rel / lh).floor() as usize).min(nlines.saturating_sub(1)) };
        let text = self.tabs.get(self.active).map(|t| t.surface.line_str(line0 + 1)).unwrap_or_default();
        let byte = {
            let f = self.font.as_mut().expect("font ready");
            crate::view::byte_at_x_family(f, &text, x, text_x, self.scale.font_size(), lh, &family)
        };
        Pos { line: line0 + 1, col: nav::col_of_byte(&text, byte) }
    }

    /// 持久锚点取 anchor_pos，而非随拖动变化的 caret。
    pub(super) fn drag_selection_tick(&mut self) -> bool {
        let Some(rect) = self.editor_rect() else { return false };
        let [_, ey, _, eh] = rect;
        let lh = self.scale.line_h();
        let pad = self.scale.pad();
        let margin = lh;
        let content_h = self.content_height();
        let c = self.hit_caret_at(self.mouse[0], self.mouse[1]);
        let Some(tab) = self.tabs.get_mut(self.active) else { return false };
        let before_scroll = tab.scroll_y;
        let before_caret = tab.surface.caret();
        let before_selection = tab.surface.selection();
        if self.mouse[1] < ey + pad + margin {
            tab.scroll_y = crate::view::clamp_scroll(tab.scroll_y - lh, eh, content_h);
        } else if self.mouse[1] > ey + eh - pad - margin {
            tab.scroll_y = crate::view::clamp_scroll(tab.scroll_y + lh, eh, content_h);
        }
        let anchor = tab.surface.anchor_pos();
        tab.surface.select(anchor, c);
        tab.scroll_y != before_scroll || tab.surface.caret() != before_caret
            || tab.surface.selection() != before_selection
    }
}

#[cfg(test)]
mod range_drag_tests {
    #[test]
    fn range_pointer_is_clamped_and_scaled() {
        let drag = super::RangeDrag {
            id: 1, x: 100.0, width: 200.0, inset: 6.0, min: 0.0, max: 240_000.0,
        };
        assert_eq!(super::range_sample_at(&drag, 200.0), 120_000.0, "中点仍是 50%");
        assert_eq!(super::range_sample_at(&drag, 106.0), 0.0, "左端 = min");
        assert_eq!(super::range_sample_at(&drag, 294.0), 240_000.0, "右端 = max");
        assert_eq!(super::range_sample_at(&drag, -1.0), 0.0, "越界钳到 min");
        assert_eq!(super::range_sample_at(&drag, 900.0), 240_000.0, "越界钳到 max");
        let flat = super::RangeDrag { id: 2, x: 0.0, width: 0.0, inset: 0.0, min: 5.0, max: 9.0 };
        assert_eq!(super::range_sample_at(&flat, 50.0), 5.0);
    }
}

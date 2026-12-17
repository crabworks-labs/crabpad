//! 指针按压按 overlay、chrome、编辑器路由；拖动 range 与滚动条共用绘制几何。
use super::*;

#[cfg(test)]
#[path = "../tests/preview_pointer.rs"]
mod preview_pointer_tests;

/// The press hit accepts the gesture (disabled controls/modal blockers included).
/// Its listener need not be the DOM target. Only dispatch down that same live
/// path, promoting a text run to its element; never click an unrelated layer.
fn tap_presented_press(app: &mut VlineApp, presented: &Tree, owner: u32, deep: Option<u32>,
    x: f32, y: f32) -> Option<usize> {
    let hit = deep?;
    let node = presented.get(hit)?;
    let target = if node.kind == crate::vline::tree::Kind::Element { hit } else { node.parent? };
    if !current_press_target(app.tree(), target)
        || !presented.ancestors_inclusive(target).contains(&owner)
        || !app.tree().ancestors_inclusive(target).contains(&owner) { return None; }
    let events: Vec<_> = app.tree().press_chain(owner).iter().map(|&event| (target, event)).collect();
    if events.is_empty() { return None; }
    Some(app.tap_batch(&events, x, y))
}

fn log_text_point(tree: &Tree, layout: &VLayout, font: &mut FontSystem, id: u32, point: [f32; 2]) -> Option<LogTextPoint> {
    let node = tree.get(id)?;
    if tree.used_user_select(id) == crate::vline::style::UserSelect::None { return None; }
    if node.text.is_empty() { return Some(LogTextPoint { id, byte: 0 }); }
    let [x, y] = layout.local_point(id, point)?;
    let rect = layout.content_rect(id)?;
    let geometry = crate::vline::paint::static_text_geometry(tree, layout, id, font)?;
    let byte = geometry.hit(x, y.clamp(rect.y, (rect.y + rect.h - 0.01).max(rect.y))).min(node.text.len());
    node.text.is_char_boundary(byte).then_some(LogTextPoint { id, byte })
}

impl AppShell {
    fn start_log_selection(&mut self, point: [f32; 2]) -> bool {
        let Some((tree, layout)) = self.chrome_hit_tree.as_ref().zip(self.chrome_layout.as_ref()) else { return false; };
        let Some(chrome) = self.chrome.as_mut() else { return false; };
        let Some(hit) = layout.hit_test_deep(tree, point[0], point[1]) else { return false; };
        let path = tree.ancestors_inclusive(hit);
        let Some(body) = path.iter().copied().find(|&id| tree.get(id).is_some_and(|node| has_class(node, "log-rows"))) else { return false; };
        let Some(id) = path.iter().copied().find(|&id| tree.get(id).is_some_and(|node| has_class(node, "log-text"))) else { return false; };
        let Some(revision) = LogSelection::revision(tree, body) else { return false; };
        if LogSelection::revision(chrome.tree(), body) != Some(revision) || !current_press_target(chrome.tree(), id) { return false; }
        let Some(anchor) = self.font.as_mut().and_then(|font| log_text_point(tree, layout, font, id, point)) else { return false; };
        self.log_selection = Some(LogSelection { body, revision, anchor, head: anchor, dragging: true });
        chrome.tap(id, "mousedown", point[0], point[1]); // 同一事件暂停尾部跟踪。
        self.drain_acts();
        self.set_editor_focus(false);
        self.request_redraw();
        true
    }

    pub(in crate::appshell) fn drag_log_selection(&mut self) -> bool {
        let Some(selection) = self.log_selection.as_mut().filter(|selection| selection.dragging) else { return false; };
        let Some((tree, layout)) = self.chrome_hit_tree.as_ref().zip(self.chrome_layout.as_ref()) else { return false; };
        if !selection.is_current(tree) || !self.chrome.as_ref().is_some_and(|chrome| selection.is_current(chrome.tree())) {
            self.log_selection = None;
            return true;
        }
        let Some(port) = layout.visual_rect(selection.body).filter(|rect| rect.h > 0.0) else { return false; };
        let y = self.mouse[1].clamp(port.y, (port.y + port.h - 0.01).max(port.y));
        let Some(id) = log_text_rows(tree, selection.body).find_map(|(row, text)| {
            layout.visual_rect(row).filter(|rect| y >= rect.y && y < rect.y + rect.h).map(|_| text)
        }) else { return false; };
        let Some(head) = self.font.as_mut().and_then(|font| log_text_point(tree, layout, font, id, [self.mouse[0], y])) else { return false; };
        if selection.head == head { return false; }
        selection.head = head;
        true
    }

    pub(in crate::appshell) fn on_mouse_button(&mut self, state: ElementState, button: MouseButton) {
        if button == MouseButton::Left { self.on_mouse(state); return; }
        if button != MouseButton::Right || state != ElementState::Released { return; }
        let (mx, my) = (self.mouse[0], self.mouse[1]);
        let presented = if self.overlay.is_some() {
            self.overlay_hit_tree.as_ref().zip(self.overlay_layout.as_ref())
        } else {
            self.chrome_hit_tree.as_ref().zip(self.chrome_layout.as_ref())
        };
        let Some(id) = presented.and_then(|(tree, layout)| layout.hit_test_deep(tree, mx, my)) else { return };
        let app = if let Some(overlay) = self.overlay.as_mut() {
            match overlay {
                Overlay::Menu { app } | Overlay::Picker { app, .. } | Overlay::Dialog { app, .. } => app,
            }
        } else {
            let Some(chrome) = self.chrome.as_mut() else { return };
            chrome
        };
        if !current_press_target(app.tree(), id) { return; }
        let dpi = self.scale.dpi.max(0.25);
        let payload = json!({ "type": "contextmenu", "button": 2, "buttons": 0,
            "x": mx / dpi, "y": my / dpi,
            "ctrl": self.modifiers.control_key(), "shift": self.modifiers.shift_key(),
            "alt": self.modifiers.alt_key(), "meta": self.modifiers.super_key() }).to_string();
        app.host().ctx.with(|ctx| {
            let vline: rquickjs::Object = ctx.globals().get("VLINE").expect("VLINE");
            let tap: rquickjs::Function = vline.get("tap").expect("tap");
            let _: i32 = tap.call((id, payload)).expect("contextmenu tap");
        });
        app.host().drain_jobs();
        app.sync();
        self.drain_acts();
        self.request_redraw();
    }

    pub(in crate::appshell) fn range_drag_move(&mut self, x: f32) -> bool {
        let Some(drag) = self.range_drag.as_ref() else { return false };
        let value = range_sample_at(drag, x).round();
        let payload = serde_json::json!({"id": drag.id, "value": value.to_string()}).to_string();
        if let Some(chrome) = self.chrome.as_mut() {
            let _ = chrome.call_str_ret_arg("inputSet", &payload);
        }
        true
    }

    pub(in crate::appshell) fn range_drag_finish(&mut self) {
        let Some(drag) = self.range_drag.take() else { return };
        let value = range_sample_at(&drag, self.mouse[0]).round();
        if let Some(chrome) = self.chrome.as_mut() {
            let payload = serde_json::json!({"id": drag.id, "value": value.to_string()}).to_string();
            let _ = chrome.call_str_ret_arg("inputSet", &payload);
            chrome.tap(drag.id, "change", self.mouse[0], self.mouse[1]);
        }
    }

    pub(in crate::appshell) fn on_mouse(&mut self, state: ElementState) {
        let (mx, my) = (self.mouse[0], self.mouse[1]);
        if diag_click_on() {
            diag_click_log(&format!("mouse {state:?} at ({mx:.0},{my:.0})"));
        }
        let theme = self.theme_kind();
        let cvars = self.chrome_vars();
        let chrome_pointer = self.pointer_state(false);
        let overlay_pointer = self.pointer_state(true);
        if diag_click_on() {
            diag_click_log("prelude done");
        }
        match state {
            ElementState::Pressed => {
                if self.log_selection.take().is_some() { self.request_redraw(); }
                self.dispatch_outside_pointer("vline-outside-down");
                let inside_context_menu = self.chrome_hit_tree.as_ref().zip(self.chrome_layout.as_ref()).is_some_and(|(tree, layout)| {
                    tree.find_by_class("ctx-menu").is_some_and(|menu| layout.hit_test_deep(tree, mx, my)
                        .is_some_and(|hit| hover_path(tree, hit).contains(&menu)))
                });
                if !inside_context_menu { self.dismiss_context_menu(); }
                if self.focus.take().is_some() {
                    self.request_redraw();
                }
                let previous_form = self.form.take();
                let previous_preedit = if previous_form.is_some() {
                    self.preedit_cursor = None;
                    self.sync_blink_gate();
                    self.request_redraw();
                    std::mem::take(&mut self.preedit)
                } else { String::new() };
                // 接层最高优先；模态漏点吞掉，不穿透到背后的编辑器。
                if let Some(overlay) = self.overlay.as_mut() {
                    let (app, is_menu) = match overlay {
                        Overlay::Menu { app } => (app, true),
                        Overlay::Picker { app, .. } => (app, true),
                        Overlay::Dialog { app, .. } => (app, false),
                    };
                    let (w, h) = self.renderer.as_ref().map(|r| r.size()).unwrap_or((0, 0));
                    let snapshot = self.overlay_hit_tree.as_ref().zip(self.overlay_layout.as_ref())
                        .map(|(tree, layout)| (tree.clone(), layout.clone()));
                    let snapshot = snapshot.or_else(|| {
                        let mut tree = app.tree().clone();
                        let dpi = self.scale.dpi.max(0.25);
                        tree.resolve_native_styles_scaled_vars_state(theme, w as f32 / dpi, h as f32 / dpi, dpi, &cvars, overlay_pointer);
                        let layout = VLayout::build_with_font(&tree, w as f32, h as f32, self.font.as_mut())?;
                        Some((tree, layout))
                    });
                    if let Some((tree, layout)) = snapshot {
                        if let Some(hit) = layout.hit_test(&tree, mx, my) {
                            tap_presented_press(app, &tree, hit, layout.hit_test_deep(&tree, mx, my), mx, my);
                            app.sync();
                            self.drain_acts();
                            self.set_editor_focus(false);
                            self.request_redraw();
                            return;
                        }
                    }
                    if !is_menu {
                        return;
                    }
                    self.close_overlay();
                }
                if !inside_context_menu && self.start_log_selection([mx, my]) { return; }
                let mut picker_req: Option<(u32, (f32, f32, f32, f32))> = None;
                if let Some(chrome) = self.chrome.as_mut() {
                    let (w, h) = self.renderer.as_ref().map(|r| r.size()).unwrap_or((0, 0));
                    let snapshot = self.chrome_hit_tree.as_ref().zip(self.chrome_layout.as_ref())
                        .map(|(tree, layout)| (tree.clone(), layout.clone()));
                    let snapshot = snapshot.or_else(|| {
                        let mut tree = chrome.tree().clone();
                        let dpi = self.scale.dpi.max(0.25);
                        tree.resolve_native_styles_scaled_vars_state(theme, w as f32 / dpi, h as f32 / dpi, dpi, &cvars, chrome_pointer);
                        let layout = VLayout::build_with_font(&tree, w as f32, h as f32, self.font.as_mut())?;
                        Some((tree, layout))
                    });
                    if let Some((tree, layout)) = snapshot {
                        if diag_click_on() { diag_click_log("using presented hit snapshot"); }
                        let deep = layout.hit_test_deep(&tree, mx, my);
                        if deep.is_some_and(|id| !current_press_target(chrome.tree(), id)) { return; }
                        if let Some(id) = deep.filter(|id| {
                            tree.get(*id).is_some_and(|n| matches!(n.tag.as_str(), "input" | "select" | "textarea"))
                        }) {
                            let disabled = tree.get(id).and_then(|n| n.prop("disabled")) == Some("true");
                            if !disabled {
                                self.focus = Some(id);
                                let tag = tree.get(id).map(|n| n.tag.clone()).unwrap_or_default();
                                if tag == "select" {
                                    if let Some(r) = layout.rects.get(&id) {
                                        picker_req = Some((id, (r.x, r.y, r.w, r.h)));
                                    }
                                } else if tag == "input" && tree.get(id).and_then(|n| n.prop("type")) == Some("range") {
                                    if let Some(r) = layout.rects.get(&id) {
                                        let min = tree.get(id).and_then(|n| n.prop("min")).and_then(|v| v.parse().ok()).unwrap_or(0.0);
                                        let max = tree.get(id).and_then(|n| n.prop("max")).and_then(|v| v.parse().ok()).unwrap_or(100.0);
                                        let thumb = 12.0f32.min(r.h).max(4.0);
                                        self.range_drag = Some(RangeDrag {
                                            id, x: r.x, width: r.w, inset: thumb / 2.0, min, max,
                                        });
                                        self.range_drag_move(mx);
                                    }
                                } else if matches!(tag.as_str(), "input" | "textarea") {
                                    let value = tree.get(id).and_then(|n| n.prop("__inputValue")).unwrap_or("");
                                    let retained = previous_form.filter(|f| f.id == id && f.input.text() == value);
                                    let preedit = if retained.is_some() { previous_preedit.as_str() } else { "" };
                                    let mut form = retained.unwrap_or_else(|| FormState { id, input: crate::input::TextInput::new(value.into()) });
                                    if let Some(font) = self.font.as_mut() {
                                        form.place_caret(&tree, &layout, font, [mx, my], preedit);
                                    }
                                    self.form = Some(form);
                                    self.reset_form_blink();
                                }
                            }
                            self.hover = Some(id);
                            self.set_editor_focus(false);
                            self.request_redraw();
                            if picker_req.is_none() { return; }
                        } else if let Some(hit) = layout.hit_test(&tree, mx, my) {
                            if diag_click_on() {
                                let node = tree.get(hit);
                                diag_click_log(&format!("hit chrome node={hit} tag={} class={:?} chain={:?}",
                                    node.map(|n| n.tag.as_str()).unwrap_or("?"),
                                    node.and_then(|n| n.prop("class")).unwrap_or(""), tree.press_chain(hit)));
                                for (id, node) in tree.nodes.iter().enumerate() {
                                    let Some(node) = node else { continue; };
                                    if node.prop("class").unwrap_or("").split_whitespace().any(|s| s == "n-dropdown-menu") {
                                        diag_click_log(&format!("presented dropdown node={id} display={:?} rect={:?}", node.style.display, layout.rects.get(&(id as u32))));
                                    }
                                }
                            }
                            let ops = tap_presented_press(chrome, &tree, hit, deep, mx, my);
                            if diag_click_on() { diag_click_log(&format!("tap_press ops={ops:?} runtime_diag={}", chrome.diag())); }
                            chrome.sync();
                            let active = deep.filter(|&id| crate::input::PointerTracker::connected(chrome.tree(), id));
                            self.drain_acts();
                            if diag_click_on() { diag_click_log("chrome tap+sync done"); }
                            self.active_target = active;
                            self.set_editor_focus(false);
                            self.request_redraw();
                            return;
                        }
                    }
                }
                if let Some((id, rect)) = picker_req {
                    self.open_picker(id, rect);
                    self.request_redraw();
                    return;
                }
                let Some(rect) = self.editor_rect() else { return };
                let [ex, ey, ew, eh] = rect;
                if mx < ex || mx >= ex + ew || my < ey || my >= ey + eh { return; }
                let pad = self.scale.pad();
                let track_x = ex + ew - crate::view::SCROLLBAR_W * self.scale.dpi - 2.0;
                let (ty0, th) = (ey + pad, eh - 2.0 * pad);
                let content_h = self.content_height();
                let scroll_y = self.tabs.get(self.active).map(|t| t.scroll_y).unwrap_or(0.0);
                if mx >= track_x {
                    if let Some(sb) = crate::view::scrollbar(track_x, ty0, th, content_h, eh, scroll_y) {
                        let slack = 6.0;
                        if my >= sb.thumb_y - slack && my <= sb.thumb_y + sb.thumb_h + slack {
                            self.dragging_thumb = true;
                            self.thumb_geom = Some(sb);
                        } else {
                            let page = eh * 0.8;
                            let target = if my < sb.thumb_y { scroll_y - page } else { scroll_y + page };
                            if let Some(t) = self.tabs.get_mut(self.active) {
                                t.scroll_y = crate::view::clamp_scroll(target, eh, content_h);
                            }
                        }
                        self.request_redraw();
                    }
                    return;
                }
                let gutter_w = {
                    let nlines = self.tabs.get(self.active).map(|t| t.surface.line_count()).unwrap_or(1);
                    let family = self.active_font_family();
                    let f = self.font.as_mut().expect("font ready");
                    crate::view::gutter_width_family(f, nlines + 1, self.scale.font_size(), pad, &family)
                };
                if mx >= ex && mx < ex + gutter_w {
                    let lh = self.scale.line_h();
                    let total = self.tabs.get(self.active).map(|t| t.surface.line_count()).unwrap_or(1);
                    let rel = my - (ey + pad) + scroll_y;
                    let line0 = if rel < 0.0 { 0 } else { ((rel / lh).floor() as usize).min(total.saturating_sub(1)) };
                    let pos = Pos { line: line0 + 1, col: 1 };
                    if let Some(t) = self.tabs.get_mut(self.active) {
                        if self.modifiers.shift_key() {
                            let anchor = t.surface.caret();
                            t.surface.select(anchor, pos);
                        } else {
                            t.surface.set_caret(pos);
                        }
                    }
                    self.reset_blink_phase();
                    self.push_state();
                    self.request_redraw();
                } else if mx < track_x {
                    let c = self.hit_caret_at(mx, my);
                    if let Some(t) = self.tabs.get_mut(self.active) {
                        if self.modifiers.shift_key() {
                            let anchor = t.surface.caret();
                            t.surface.select(anchor, c);
                        } else {
                            t.surface.set_caret(c);
                        }
                    }
                    self.dragging_selection = true;
                    self.reset_blink_phase();
                    self.push_state();
                    self.request_redraw();
                }
            }
            ElementState::Released => {
                if self.active_target.take().is_some() { self.request_redraw(); }
                if self.dispatch_outside_pointer("vline-outside-up") { self.request_redraw(); }
                self.range_drag_finish();
                if self.drag_log_selection() { self.request_redraw(); }
                if let Some(selection) = self.log_selection.as_mut() { selection.dragging = false; }
                self.dragging_selection = false;
                self.dragging_thumb = false;
                self.thumb_geom = None;
            }
        }
    }
}

//! 全局快捷键与编辑器导航。表单先消费 keydown，不误改背后的文档。
use super::*;

impl AppShell {
    pub(in crate::appshell) fn dismiss_context_menu(&mut self) -> bool {
        let Some(chrome) = self.chrome.as_mut() else { return false };
        let Some(id) = chrome.tree().find_by_class("ctx-menu") else { return false };
        if !chrome.host().has_fn("key") { return false; }
        let payload = json!({ "id": id, "key": "Escape", "code": "Escape" }).to_string();
        let _ = chrome.call_str_ret_arg("key", &payload);
        let closed = chrome.tree().find_by_class("ctx-menu").is_none();
        self.drain_acts();
        if closed { self.request_redraw(); }
        closed
    }

    pub(in crate::appshell) fn on_window_focus_changed(&mut self, focused: bool) {
        self.window_focused = focused;
        if !focused { self.dismiss_context_menu(); }
        self.request_redraw();
    }

    pub(in crate::appshell) fn on_key(&mut self, event: &winit::event::KeyEvent, el: &ActiveEventLoop) {
        if matches!(event.logical_key, Key::Named(NamedKey::F12)) {
            self.diag_stacking = !self.diag_stacking;
            el.set_control_flow(winit::event_loop::ControlFlow::Wait);
            self.request_redraw();
            return;
        }
        let ctrl = self.modifiers.control_key();
        let shift = self.modifiers.shift_key();
        if let Key::Named(NamedKey::Escape) = &event.logical_key {
            if self.overlay.is_some() {
                match self.overlay.take() {
                    Some(Overlay::Dialog { mut app, .. }) => {
                        app.call_void("esc");
                        app.sync();
                        self.drain_acts();
                    }
                    Some(ov) => ov.app().unmount(),
                    None => {}
                }
                if self.overlay.is_none() {
                    self.hover_overlay = None;
                    self.overlay_layout = None;
                    self.reset_overlay_scroll();
                }
                self.request_redraw();
                return;
            }
            if self.dismiss_context_menu() { return; }
            if self.form.is_some() { self.blur_form(); return; }
        }
        if self.form.is_some() { self.on_form_key(event); return; }
        if ctrl {
            if let Key::Character(c) = &event.logical_key {
                let action = if c.eq_ignore_ascii_case("n") { Some("file.new") }
                    else if c.eq_ignore_ascii_case("o") { Some("file.open") }
                    else if c.eq_ignore_ascii_case("s") { if shift { Some("file.saveAs") } else { Some("file.save") } }
                    else if c.eq_ignore_ascii_case("z") && !shift { Some("edit.undo") }
                    else if c.eq_ignore_ascii_case("y") || (c.eq_ignore_ascii_case("z") && shift) { Some("edit.redo") }
                    else if c.eq_ignore_ascii_case("c") { Some("edit.copy") }
                    else if c.eq_ignore_ascii_case("x") { Some("edit.cut") }
                    else if c.eq_ignore_ascii_case("v") { Some("edit.paste") }
                    else { None };
                if let Some(action) = action {
                    let was_exit = action == "app.exit";
                    self.dispatch(action);
                    if was_exit && self.force_exit { el.exit(); }
                    return;
                }
            }
        }
        let mut edited = false;
        match &event.logical_key {
            Key::Named(NamedKey::Backspace) => {
                if let Some(t) = self.tabs.get_mut(self.active) {
                    if t.surface.delete_backward_at_caret() { t.dirty = true; edited = true; }
                }
            }
            Key::Named(NamedKey::Enter) => {
                if let Some(t) = self.tabs.get_mut(self.active) {
                    t.surface.replace_selection("\n");
                    t.dirty = true;
                    edited = true;
                }
            }
            Key::Named(NamedKey::ArrowLeft) => self.key_nav(Nav::Left),
            Key::Named(NamedKey::ArrowRight) => self.key_nav(Nav::Right),
            Key::Named(NamedKey::ArrowUp) => self.key_nav(Nav::Up),
            Key::Named(NamedKey::ArrowDown) => self.key_nav(Nav::Down),
            Key::Named(NamedKey::Home) => self.key_nav(Nav::Home),
            Key::Named(NamedKey::End) => self.key_nav(Nav::End),
            Key::Named(_) => {}
            _ => {
                if self.preedit.is_empty() {
                    if let Some(text) = &event.text {
                        if let Some(t) = self.tabs.get_mut(self.active) {
                            t.surface.replace_selection(text.as_str());
                            t.dirty = true;
                            edited = true;
                        }
                    }
                }
            }
        }
        if edited {
            self.sync_ime_area();
            self.clamp_scroll_to_caret();
            self.push_state();
            self.request_redraw();
        }
    }

    fn key_nav(&mut self, nav: Nav) {
        let extend = self.modifiers.shift_key();
        if let Some(t) = self.tabs.get_mut(self.active) { t.surface.move_caret_nav(nav, extend); }
        self.reset_blink_phase();
        self.clamp_scroll_to_caret();
        self.push_state();
        self.request_redraw();
    }
}

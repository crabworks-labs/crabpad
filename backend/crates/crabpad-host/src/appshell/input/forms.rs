//! 表单文字编辑与 IME 锚定，共用呈现文本、内容盒和字体度量。
use super::*;

impl FormState {
    pub(in crate::appshell) fn presentation(&self, preedit: &str, cursor: Option<usize>) -> crate::input::TextPresentation {
        let mut value = crate::input::TextPresentation::new(self.input.text(), self.input.selection(), preedit, cursor);
        if value.composition.is_none() { value.affinity = self.input.affinity(); }
        value
    }

    /// 输入命中、合成帧与 IME 光标共享同一份内容盒、折行和字形度量。
    pub(in crate::appshell) fn geometry(&self, tree: &Tree, layout: &VLayout, font: &mut FontSystem,
        value: &crate::input::TextPresentation) -> Option<crate::input::TextGeometry> {
        let node = tree.get(self.id)?;
        let r = layout.content_rect(self.id)?;
        if r.w <= 0.0 || r.h <= 0.0 { return None; }
        Some(crate::input::TextGeometry::with_tracking(font, &value.text, [r.x, r.y, r.w, r.h],
            node.style.font_size.unwrap_or(crate::vline::paint::DEFAULT_FONT_SIZE), tree.text_line_height(self.id),
            node.style.bold, node.style.font_family.as_deref().unwrap_or(&[]), node.tag == "textarea",
            None, value.affinity, node.style.letter_spacing.unwrap_or(0.0)))
    }

    pub(super) fn place_caret(&mut self, tree: &Tree, layout: &VLayout, font: &mut FontSystem,
        point: [f32; 2], preedit: &str) {
        let Some([x, y]) = layout.local_point(self.id, point) else { return };
        let value = self.presentation(preedit, None);
        let Some(geometry) = self.geometry(tree, layout, font, &value) else { return };
        let Some(node) = tree.get(self.id) else { return };
        // 只能反算已上屏的滚动，不能先 reveal 新 caret 再命中旧画面。
        let scroll = |key| node.prop(key).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
        let (mut byte, affinity) = geometry.hit_position(x + scroll("__inputScrollX"), y + scroll("__inputScrollY"));
        // 按下终止原来的组合段；命中的是呈现文本，写回的必须是原文本字节位置。
        if let Some((start, end)) = value.composition {
            let (anchor, caret) = self.input.selection();
            byte = if byte <= start { byte } else if byte < end { start } else { anchor.max(caret) + (byte - end) };
        }
        self.input.select_position(byte, byte, affinity);
    }
}

impl AppShell {
    pub(in crate::appshell) fn sync_ime_area(&mut self) {
        if let Some([cx, cy, cw, ch]) = self.form_caret_rect() {
            if let Some(w) = &self.window {
                w.set_ime_cursor_area(
                    winit::dpi::PhysicalPosition::new(cx.floor() as i32, cy.floor() as i32),
                    winit::dpi::PhysicalSize::new(cw.ceil().max(1.0) as u32, ch.ceil().max(1.0) as u32),
                );
            }
            return;
        }
        let Some(rect) = self.editor_rect() else { return };
        let [ex, ey, _, _] = rect;
        let lh = self.scale.line_h();
        let pad = self.scale.pad();
        let (caret_line, caret_col, nlines) = match self.tabs.get(self.active) {
            Some(t) => (t.surface.caret_line(), t.surface.caret_col(), t.surface.line_count()),
            None => return,
        };
        let line_text = self.tabs.get(self.active).map(|t| t.surface.caret_line_text()).unwrap_or_default();
        let cb = nav::byte_of_col(&line_text, caret_col);
        let scroll_y = self.tabs.get(self.active).map(|t| t.scroll_y).unwrap_or(0.0);
        let family = self.active_font_family();
        let gutter_w = {
            let f = self.font.as_mut().expect("font ready");
            crate::view::gutter_width_family(f, nlines + 1, self.scale.font_size(), pad, &family)
        };
        let text_x = ex + gutter_w + pad;
        let mut cx = {
            let f = self.font.as_mut().expect("font ready");
            crate::view::caret_x_family(f, &line_text, cb, text_x, self.scale.font_size(), lh, &family)
        };
        if !self.preedit.is_empty() {
            let pre_at = self.preedit_cursor.unwrap_or(self.preedit.len()).min(self.preedit.len());
            let f = self.font.as_mut().expect("font ready");
            cx += measure(f, &self.preedit[..pre_at], self.scale.font_size(), lh, &family);
        }
        let caret_y = ey + pad + (caret_line.saturating_sub(1)) as f32 * lh - scroll_y;
        if let Some(w) = &self.window {
            w.set_ime_cursor_area(
                winit::dpi::PhysicalPosition::new(cx as i32, (caret_y + 6.0 * self.scale.dpi) as i32),
                winit::dpi::PhysicalSize::new(2u32, lh as u32),
            );
        }
    }

    pub(in crate::appshell) fn form_caret_rect(&mut self) -> Option<[f32; 4]> {
        let form = self.form.as_mut()?;
        let tree = self.chrome_hit_tree.as_ref()?;
        let layout = self.chrome_layout.as_ref()?;
        let content = layout.content_rect(form.id)?;
        let value = form.presentation(&self.preedit, self.preedit_cursor);
        let line_height = tree.text_line_height(form.id);
        let mut geometry = form.geometry(tree, layout, self.font.as_mut()?, &value)?;
        form.input.reveal(&mut geometry, &value);
        let [x, y] = geometry.caret_with_affinity(value.caret, value.affinity);
        Some(layout.transform(form.id).bounds([x,y,2.0,line_height.min(content.h).max(1.0)]))
    }

    pub(in crate::appshell) fn activate_form_focus(&mut self, id: u32) {
        let text = {
            let Some(node) = self.chrome.as_ref().and_then(|c| c.tree().get(id)) else { return };
            if !matches!(node.tag.as_str(), "input" | "textarea") { return; }
            node.prop("__inputValue").unwrap_or("").to_string()
        };
        self.focus = Some(id);
        self.form = Some(FormState { id, input: crate::input::TextInput::new(text) });
        self.set_editor_focus(false);
        self.reset_form_blink();
        self.request_redraw();
    }

    pub(in crate::appshell) fn blur_form(&mut self) {
        self.form = None;
        self.focus = None;
        self.preedit.clear();
        self.preedit_cursor = None;
        self.sync_blink_gate();
        self.request_redraw();
    }

    pub(in crate::appshell) fn form_insert(&mut self, text: &str) -> bool {
        self.form.as_mut().is_some_and(|f| f.input.insert(text))
    }

    fn form_delete_backward(&mut self) -> bool {
        self.form.as_mut().is_some_and(|f| f.input.delete_backward())
    }

    fn form_delete_forward(&mut self) -> bool {
        self.form.as_mut().is_some_and(|f| f.input.delete_forward())
    }

    fn form_move_caret(&mut self, dir: i32) -> bool {
        self.form.as_mut().is_some_and(|f| f.input.move_caret(
            if dir < 0 { crate::input::Movement::Left } else { crate::input::Movement::Right }, false))
    }

    fn form_caret_home(&mut self) -> bool {
        self.form.as_mut().is_some_and(|f| f.input.move_caret(crate::input::Movement::DocumentHome, false))
    }

    fn form_caret_end(&mut self) -> bool {
        self.form.as_mut().is_some_and(|f| f.input.move_caret(crate::input::Movement::DocumentEnd, false))
    }

    fn form_is_textarea(&self) -> bool {
        self.form.as_ref().is_some_and(|f| {
            self.chrome.as_ref().and_then(|c| c.tree().get(f.id)).is_some_and(|n| n.tag == "textarea")
        })
    }

    pub(in crate::appshell) fn commit_form_text(&mut self) {
        let Some(payload) = self.form.as_ref().map(|f| {
            serde_json::json!({ "id": f.id, "text": f.input.text() }).to_string()
        }) else { return };
        if let Some(chrome) = self.chrome.as_mut() {
            let _ = chrome.call_str_ret_arg("inputSet", &payload);
        }
        self.reset_form_blink();
        self.request_redraw();
    }

    fn dispatch_form_keydown(&mut self, id: u32, key: &str, ctrl: bool, shift: bool, alt: bool) -> bool {
        let payload = serde_json::json!({
            "id": id, "key": key, "ctrl": ctrl, "shift": shift, "alt": alt,
        }).to_string();
        let Some(chrome) = self.chrome.as_mut() else { return false };
        let r = chrome.call_str_ret_arg("key", &payload);
        r.trim() == "1"
    }

    pub(in crate::appshell) fn log_search_clipboard_key(&mut self, physical: &winit::keyboard::PhysicalKey,
        read: impl FnOnce() -> Option<String>, write: impl FnOnce(&str)) -> bool {
        use winit::keyboard::{KeyCode, PhysicalKey};
        let Some(form) = self.form.as_mut() else { return false; };
        if self.focus != Some(form.id) || !self.chrome.as_ref().is_some_and(|chrome| {
            chrome.tree().get(form.id).is_some_and(|node| has_class(node, "log-search-input"))
                && current_press_target(chrome.tree(), form.id)
        }) { return false; }
        match physical {
            PhysicalKey::Code(KeyCode::KeyA) => {
                form.input.select(0, form.input.text().len());
                self.reset_form_blink();
                self.request_redraw();
            }
            PhysicalKey::Code(KeyCode::KeyC) => {
                let text = form.input.selected_text();
                if !text.is_empty() { write(text); }
            }
            PhysicalKey::Code(KeyCode::KeyV) => {
                if let Some(text) = read() {
                    let text = text.replace(['\r', '\n'], "");
                    if !text.is_empty() && form.input.insert(&text) { self.commit_form_text(); }
                }
            }
            _ => return false,
        }
        true
    }

    pub(in crate::appshell) fn on_form_key(&mut self, event: &winit::event::KeyEvent) {
        let ctrl = self.modifiers.control_key();
        let shift = self.modifiers.shift_key();
        let alt = self.modifiers.alt_key();
        let Some(id) = self.focus else { return };
        let key_name = browser_key_name(&event.logical_key);
        let prevented = self.dispatch_form_keydown(id, &key_name, ctrl, shift, alt);
        if prevented {
            self.request_redraw();
            return;
        }
        let mut changed = false;
        let mut moved = false;
        match &event.logical_key {
            Key::Named(NamedKey::Escape) => { self.blur_form(); return; }
            Key::Named(NamedKey::Backspace) => changed = self.form_delete_backward(),
            Key::Named(NamedKey::Delete) => changed = self.form_delete_forward(),
            Key::Named(NamedKey::ArrowLeft) => moved = self.form_move_caret(-1),
            Key::Named(NamedKey::ArrowRight) => moved = self.form_move_caret(1),
            Key::Named(NamedKey::Home) => moved = self.form_caret_home(),
            Key::Named(NamedKey::End) => moved = self.form_caret_end(),
            Key::Named(NamedKey::Enter) => {
                if self.form_is_textarea() { changed = self.form_insert("\n"); }
            }
            Key::Named(_) => {}
            _ => {
                if !ctrl && !alt {
                    if let Some(text) = &event.text { changed = self.form_insert(text); }
                }
            }
        }
        if changed { self.commit_form_text(); }
        else if moved {
            self.reset_form_blink();
            self.sync_ime_area();
            self.request_redraw();
        }
    }
}

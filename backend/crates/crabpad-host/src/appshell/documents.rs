//! 标签会话与编辑器文档接线。UI 模型按 URI 登记并绑定同一份 rope。
use super::*;

pub(super) use crabpad_text::file_format_display;

impl DocTab {
    pub(super) fn title(&self) -> String {
        self.path.as_ref().and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "未命名".into())
    }

    pub(super) fn ext(&self) -> String {
        self.path.as_ref().and_then(|p| p.extension())
            .map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
    }
}

pub(super) fn outbound_file_opened(path: &str, text: &str, encoding: &str, format: &str, bom: bool) -> String {
    json!({ "t": "fileOpened", "path": path, "text": text, "encoding": encoding, "format": format, "bom": bom }).to_string()
}

pub(super) fn apply_lines_read(tabs: &mut [DocTab], msg: &str) -> bool {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(msg) else { return false };
    if v["t"].as_str() != Some("linesRead") { return false; }
    let path = v["path"].as_str().unwrap_or("");
    let start = v["startLine"].as_u64().unwrap_or(1) as usize;
    let total = v["totalLines"].as_u64().unwrap_or(0) as usize;
    let text = v["text"].as_str().unwrap_or("");
    let Some(tab) = tabs.iter_mut().find(|t| {
        t.path.as_deref().map(|p| p.to_string_lossy() == path).unwrap_or(false)
    }) else { return false };
    // 普通标签持有全文；不得把分窗回包当作整个文档。
    if tab.large_total_lines.is_none() { return false; }
    tab.surface.set_window(start, total, text);
    tab.large_total_lines = Some(total.max(1));
    true
}

impl AppShell {
    pub(super) fn register_tab_rope(&mut self, tab_index: usize) {
        let Some(chrome) = self.chrome.as_ref() else { return };
        let kb = chrome.kernel();
        let Some(tab) = self.tabs.get(tab_index) else { return };
        let Some(path) = tab.path.clone() else { return };
        kb.borrow_mut().register(&path.to_string_lossy(), tab.surface.doc_handle());
    }

    pub(super) fn unregister_tab_rope(&mut self, path: &Path) {
        if let Some(chrome) = self.chrome.as_ref() {
            chrome.kernel().borrow_mut().unregister(&path.to_string_lossy());
        }
    }

    pub(super) fn make_surface(&self, text: &str, ext: &str) -> EditorSurface {
        let monarch = self.plugins().monarch_json_for_ext(ext);
        let mut s = EditorSurface::new(text, monarch.as_deref(), self.editor_theme(), LARGE_WINDOW)
            .unwrap_or_else(|e| panic!("monarch 编译失败: {e}"));
        s.set_font_family(self.editor_font_family());
        s
    }

    pub(super) fn new_tab(&mut self) {
        let surface = self.make_surface("", "");
        self.tabs.push(DocTab {
            id: self.next_tab_id, surface, path: None, encoding: "UTF-8".to_string(),
            bom: false, dirty: false, scroll_y: 0.0, pending_save_as: false, large_total_lines: None,
        });
        self.next_tab_id += 1;
        self.active = self.tabs.len() - 1;
    }

    pub(super) fn open_path(&mut self, path: &Path) -> Result<(), String> {
        let meta = std::fs::metadata(path).map_err(|e| format!("无法读取文件元数据：{e}"))?;
        if meta.len() > appio::MAX_OPEN_BYTES {
            let info = crate::large::sniff_large(&path.to_string_lossy())?;
            if info.encoding.starts_with("UTF-16") { return Err("大文件模式暂不支持 UTF-16 编码".to_string()); }
            let w = crate::large::read_lines(&path.to_string_lossy(), Some(&info.encoding), 1, LARGE_WINDOW as u64)?;
            let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
            let monarch = self.plugins().monarch_json_for_ext(&ext);
            let mut surface = EditorSurface::new_windowed(
                &w.text, w.total_lines as usize, 1, monarch.as_deref(), self.editor_theme(), LARGE_WINDOW,
            ).unwrap_or_else(|e| panic!("monarch 编译失败: {e}"));
            surface.set_font_family(self.editor_font_family());
            self.store.push_recent_file(&path.to_string_lossy());
            self.store.persist();
            let total = w.total_lines as usize;
            let enc = info.encoding.clone();
            if let Some(idx) = self.tabs.iter().position(|t| t.path.as_deref() == Some(path)) {
                self.tabs[idx].surface = surface;
                self.tabs[idx].encoding = enc;
                self.tabs[idx].bom = info.bom;
                self.tabs[idx].dirty = false;
                self.tabs[idx].scroll_y = 0.0;
                self.tabs[idx].large_total_lines = Some(total);
                self.active = idx;
                self.register_tab_rope(idx);
            } else {
                self.tabs.push(DocTab {
                    id: self.next_tab_id, surface, path: Some(path.to_path_buf()), encoding: enc,
                    bom: info.bom, dirty: false, scroll_y: 0.0, pending_save_as: false, large_total_lines: Some(total),
                });
                self.next_tab_id += 1;
                self.active = self.tabs.len() - 1;
                self.register_tab_rope(self.active);
            }
            return Ok(());
        }
        let bytes = std::fs::read(path).map_err(|e| format!("读取失败：{e}"))?;
        let (text, encoding) = appio::detect_and_decode(&bytes);
        let bom = bytes.starts_with(&[0xEF, 0xBB, 0xBF]) || bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]);
        let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        let surface = self.make_surface(&text, &ext);
        self.store.push_recent_file(&path.to_string_lossy());
        self.store.persist();
        if let Some(idx) = self.tabs.iter().position(|t| t.path.as_deref() == Some(path)) {
            self.tabs[idx].surface = surface;
            self.tabs[idx].encoding = encoding.to_string();
            self.tabs[idx].bom = bom;
            self.tabs[idx].dirty = false;
            self.tabs[idx].scroll_y = 0.0;
            self.active = idx;
            self.register_tab_rope(idx);
        } else {
            self.tabs.push(DocTab {
                id: self.next_tab_id, surface, path: Some(path.to_path_buf()), encoding: encoding.to_string(),
                bom, dirty: false, scroll_y: 0.0, pending_save_as: false, large_total_lines: None,
            });
            self.next_tab_id += 1;
            self.active = self.tabs.len() - 1;
            self.register_tab_rope(self.active);
        }
        Ok(())
    }

    pub(super) fn reinterpret_path(&mut self, path: &Path, encoding: &str) -> Result<(String, bool), String> {
        if let Some(t) = self.tabs.iter().find(|t| t.path.as_deref() == Some(path)) {
            if t.large_total_lines.is_some() { return Err("大文件只读窗口模式不支持按编码重读".to_string()); }
        }
        let (text, bom) = appio::read_file_as(&path.to_string_lossy(), encoding, appio::MAX_OPEN_BYTES)?;
        if let Some(idx) = self.tabs.iter().position(|t| t.path.as_deref() == Some(path)) {
            self.tabs[idx].surface.replace_all(&text);
            self.tabs[idx].encoding = encoding.to_string();
            self.tabs[idx].bom = bom;
            self.tabs[idx].dirty = true;
            self.tabs[idx].scroll_y = 0.0;
        }
        Ok((text, bom))
    }

    pub(super) fn close_tab(&mut self, id: u64) {
        if let Some(idx) = self.tabs.iter().position(|t| t.id == id) {
            if let Some(p) = self.tabs[idx].path.clone() { self.unregister_tab_rope(&p); }
            self.tabs.remove(idx);
            if self.tabs.is_empty() { self.new_tab(); } else { self.active = self.active.min(self.tabs.len() - 1); }
        }
    }

    pub(super) fn save_active(&mut self) -> Result<(), String> {
        let path = self.tabs.get(self.active).and_then(|t| t.path.clone());
        let Some(path) = path else { return self.action_save_as() };
        let text = self.tabs[self.active].surface.text();
        let enc = self.tabs[self.active].encoding.clone();
        let bom = self.tabs[self.active].bom;
        let bytes = appio::save_encode_with_bom(&text, &enc, bom);
        std::fs::write(&path, bytes).map_err(|e| format!("写入失败：{e}"))?;
        self.tabs[self.active].dirty = false;
        Ok(())
    }

    pub(super) fn action_save_as(&mut self) -> Result<(), String> {
        let default_name = self.tabs.get(self.active).map(|t| t.title()).unwrap_or_default();
        let Some(path) = appio::save_dialog(&default_name) else { return Ok(()) };
        let old = self.tabs.get(self.active).and_then(|t| t.path.clone());
        if let Some(tab) = self.tabs.get_mut(self.active) { tab.path = Some(path); }
        if let Some(old) = old { self.unregister_tab_rope(&old); }
        let idx = self.active;
        self.register_tab_rope(idx);
        self.save_active()
    }

    pub(super) fn file_opened_message(&self) -> Option<String> {
        let t = self.tabs.get(self.active)?;
        let path = t.path.as_ref()?.to_string_lossy().into_owned();
        if t.large_total_lines.is_some() {
            let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            return Some(crate::large::outbound_file_large(&path, size, &t.encoding, file_format_display(&t.ext()), t.bom));
        }
        Some(outbound_file_opened(&path, &t.surface.text(), &t.encoding, file_format_display(&t.ext()), t.bom))
    }

    pub(super) fn on_answer(&mut self, _tag: &str, ok: bool) {
        match (self.pending.take(), ok) {
            (Some(PendingAction::CloseTab(id)), true) => { self.close_tab(id); self.push_state(); }
            (Some(PendingAction::Exit), true) => { self.force_exit = true; }
            _ => {}
        }
    }

    pub(super) fn request_close_tab(&mut self, id: u64) {
        let (dirty, title) = match self.tabs.iter().find(|t| t.id == id) {
            Some(t) => (t.dirty, t.title()), None => return,
        };
        if !dirty { self.close_tab(id); self.push_state(); return; }
        self.pending = Some(PendingAction::CloseTab(id));
        self.ask(&format!("close:{id}"), &format!("「{title}」有未保存的修改，关闭将丢弃。"), true);
    }

    pub(super) fn request_exit(&mut self) -> bool {
        let dirty_count = self.tabs.iter().filter(|t| t.dirty).count();
        if dirty_count > 0 {
            self.pending = Some(PendingAction::Exit);
            self.ask("exit", &format!("有 {dirty_count} 个未保存的标签，退出将丢弃未保存的修改。"), true);
            false
        } else { true }
    }

    pub(super) fn dispatch(&mut self, action: &str) {
        let result: Result<(), String> = match action {
            "file.new" => { self.new_tab(); Ok(()) }
            "file.open" => match appio::open_dialog() {
                Some(path) => match self.open_path(&path) {
                    Ok(()) => {
                        self.push_state();
                        let m = self.file_opened_message();
                        if let (Some(c), Some(m)) = (self.chrome.as_mut(), m) { c.push_host(&m); }
                        Ok(())
                    }
                    Err(e) => Err(e),
                },
                None => Ok(()),
            },
            "file.save" => self.save_active(),
            "file.saveAs" => self.action_save_as(),
            "app.exit" => { if self.request_exit() { self.force_exit = true; } Ok(()) }
            "editor.action.selectAll" => { self.run_editor_action(action); Ok(()) }
            "edit.undo" => { if let Some(t) = self.tabs.get_mut(self.active) { t.surface.undo(); } Ok(()) }
            "edit.redo" => { if let Some(t) = self.tabs.get_mut(self.active) { t.surface.redo(); } Ok(()) }
            "edit.copy" => {
                let sel = self.tabs.get(self.active).map(|t| t.surface.selection_text()).unwrap_or_default();
                if !sel.is_empty() { appio::clipboard_set(&sel); }
                Ok(())
            }
            "edit.cut" => {
                let sel = self.tabs.get(self.active).map(|t| t.surface.selection_text()).unwrap_or_default();
                if !sel.is_empty() {
                    appio::clipboard_set(&sel);
                    if let Some(t) = self.tabs.get_mut(self.active) { if t.surface.delete_selection() { t.dirty = true; } }
                }
                Ok(())
            }
            "edit.paste" => {
                if let Some(text) = appio::clipboard_get() {
                    if let Some(t) = self.tabs.get_mut(self.active) { t.surface.replace_selection(&text); t.dirty = true; }
                }
                Ok(())
            }
            "help.about" => { self.open_about(); Ok(()) }
            _ => Ok(()),
        };
        if let Err(e) = result { self.alert(&e); }
        self.push_state();
        self.request_redraw();
    }

    pub(super) fn run_editor_action(&mut self, action: &str) -> bool {
        self.run_editor_action_with_clipboard(action, appio::clipboard_get, |text| {
            match crabpad_runtime::platform::clipboard_set(text) {
                Ok(()) => true,
                Err(error) => { eprintln!("clipboard: {error}"); false }
            }
        })
    }

    pub(super) fn run_editor_action_with_clipboard(&mut self, action: &str,
        mut read: impl FnMut() -> Option<String>, mut write: impl FnMut(&str) -> bool) -> bool {
        let Some(t) = self.tabs.get_mut(self.active) else { return false };
        if t.large_total_lines.is_some() { return false; }
        match action {
            "editor.action.selectAll" => {
                let before = (t.surface.caret(), t.surface.selection());
                let end = t.surface.pos_of(t.surface.len_chars());
                t.surface.select(Pos { line: 1, col: 1 }, end);
                return before != (t.surface.caret(), t.surface.selection());
            }
            "editor.action.clipboardCopyAction" | "editor.action.clipboardCutAction" => {
                let selected = t.surface.selection_text();
                if selected.is_empty() || !write(&selected) { return false; }
                if action == "editor.action.clipboardCutAction" {
                    if !t.surface.delete_selection() { return false; }
                    t.dirty = true;
                }
                return true;
            }
            "editor.action.clipboardPasteAction" => {
                let Some(text) = read().filter(|text| !text.is_empty()) else { return false };
                t.surface.replace_selection(&text);
                t.dirty = true;
                return true;
            }
            _ => {}
        }
        let Some((start, _end)) = t.surface.selection() else { return false };
        let sel = t.surface.selection_text();
        if sel.is_empty() { return false; }
        let next = match action {
            "editor.action.transformToUppercase" => sel.to_uppercase(),
            "editor.action.transformToLowercase" => sel.to_lowercase(),
            "editor.action.transformToTitlecase" => Self::titlecase_text(&sel),
            _ => return false,
        };
        if next == sel { return false; }
        let caret_end = t.surface.replace_selection(&next);
        t.surface.select(start, caret_end);
        t.dirty = true;
        true
    }

    pub(super) fn titlecase_text(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        let mut boundary = true;
        for c in s.chars() {
            if c.is_alphanumeric() {
                if boundary { out.extend(c.to_uppercase()); } else { out.extend(c.to_lowercase()); }
                boundary = false;
            } else { out.push(c); boundary = true; }
        }
        out
    }
}

//! Vue chrome 的状态投递、浮层和私有 act 事件；不改桥协议命令面。
use super::*;

pub(super) const REAL_MENU_TITLES: [&str; 6] = ["文件", "编辑", "视图", "运行", "工具", "帮助"];
pub(super) const REAL_MENU_FIRST: [&str; 6] = ["新建", "查找", "预览", "运行命令…", "会议纪要…", "关于 CrabPad"];
pub(super) const MENU_CLOSE_GRACE_MS: u32 = 260;

pub(super) fn menu_items(idx: usize) -> serde_json::Value {
    let items: &[serde_json::Value] = match idx {
        0 => &[
            json!({"label": "新建", "action": "file.new", "shortcut": "Ctrl+N"}),
            json!({"label": "打开…", "action": "file.open", "shortcut": "Ctrl+O"}),
            json!({"sep": true}),
            json!({"label": "保存", "action": "file.save", "shortcut": "Ctrl+S"}),
            json!({"label": "另存为…", "action": "file.saveAs", "shortcut": "Ctrl+Shift+S"}),
            json!({"sep": true}),
            json!({"label": "退出", "action": "app.exit", "shortcut": "Alt+F4"}),
        ],
        1 => &[
            json!({"label": "撤销", "action": "edit.undo", "shortcut": "Ctrl+Z"}),
            json!({"label": "重做", "action": "edit.redo", "shortcut": "Ctrl+Y"}),
            json!({"sep": true}),
            json!({"label": "剪切", "action": "edit.cut", "shortcut": "Ctrl+X"}),
            json!({"label": "复制", "action": "edit.copy", "shortcut": "Ctrl+C"}),
            json!({"label": "粘贴", "action": "edit.paste", "shortcut": "Ctrl+V"}),
        ],
        _ => &[json!({"label": "关于 CrabPad", "action": "help.about", "shortcut": ""})],
    };
    json!(items)
}

pub(super) fn subtree_text(tree: &Tree, id: u32) -> String {
    fn walk(tree: &Tree, id: u32, out: &mut String) {
        let Some(n) = tree.get(id) else { return };
        let t = n.text.trim();
        if !t.is_empty() {
            if !out.is_empty() { out.push(' '); }
            out.push_str(t);
        }
        for &c in &n.children { walk(tree, c, out); }
    }
    let mut out = String::new();
    walk(tree, id, &mut out);
    out
}

pub(super) fn is_descendant_of(tree: &Tree, id: u32, ancestor: u32) -> bool {
    let mut cur = tree.get(id).and_then(|n| n.parent);
    while let Some(p) = cur {
        if p == ancestor { return true; }
        cur = tree.get(p).and_then(|n| n.parent);
    }
    false
}

pub(super) fn option_label(raw: &str) -> String {
    raw.trim().trim_start_matches('✓').trim_start().to_string()
}

pub(super) fn subtree_first_with_class(tree: &Tree, root: u32, class: &str) -> Option<u32> {
    let n = tree.get(root)?;
    if n.prop("class").unwrap_or("").split_whitespace().any(|c| c == class) { return Some(root); }
    for &c in &n.children {
        if let Some(id) = subtree_first_with_class(tree, c, class) { return Some(id); }
    }
    None
}

pub(super) fn drain(app: &VlineApp) -> Vec<(String, String)> {
    let s = app.call_str_ret("drainActs");
    if diag_click_on() && !s.is_empty() && !s.starts_with('[') {
        diag_click_log(&format!("drainActs non-json: {}", &s.chars().take(200).collect::<String>()));
    }
    serde_json::from_str::<Vec<serde_json::Value>>(&s).map(|v| {
        v.into_iter().map(|o| (
            o["name"].as_str().unwrap_or("").to_string(),
            o.get("arg").and_then(|a| a.as_str()).unwrap_or("").to_string(),
        )).collect()
    }).unwrap_or_default()
}

impl AppShell {
    fn switch_model_handle(&mut self, handle: u32) -> bool {
        let Some(chrome) = self.chrome.as_ref() else { return false };
        let kernel = chrome.kernel();
        let model = {
            let kernel = kernel.borrow();
            (kernel.shared_doc(handle), kernel.uri(handle).map(str::to_owned))
        };
        let (Some(doc), uri) = model else { return false };

        let shared_index = self.tabs.iter().position(|tab| {
            Rc::ptr_eq(&tab.surface.doc_handle(), &doc)
        });
        let file_index = uri.as_deref().filter(|uri| uri.starts_with("file://"))
            .and_then(|uri| self.tab_at_path(Path::new(&crate::edit::bridge::norm_uri(uri))));
        let index = if let Some(index) = shared_index {
            index
        } else if let Some(index) = file_index {
            // Reopened files can leave an existing model handle on the old rope.
            // The model URI identifies the native tab; reconnect that tab to the
            // model's current rope before accepting native keyboard edits.
            let ext = self.tabs[index].ext();
            let surface = self.make_surface_with_doc(doc, &ext);
            self.tabs[index].surface = surface;
            self.register_tab_rope(index);
            index
        } else if uri.as_deref().is_none_or(|uri| !uri.starts_with("file://")) {
            // Unsaved models have no filesystem registration; reuse the host's
            // pathless editor surface and bind it to the selected model rope.
            let index = self.tabs.iter().position(|tab| tab.path.is_none()).unwrap_or_else(|| {
                self.new_tab();
                self.active
            });
            let surface = self.make_surface_with_doc(doc, "");
            let tab = &mut self.tabs[index];
            tab.surface = surface;
            tab.dirty = false;
            tab.scroll_y = 0.0;
            tab.large_total_lines = None;
            index
        } else {
            return false;
        };

        let changed = self.active != index || self.active_model_handle != Some(handle);
        self.active = index;
        self.active_model_handle = Some(handle);
        changed
    }

    pub(super) fn push_state(&mut self) {
        let tabs: Vec<_> = self.tabs.iter().map(|t| json!({
            "id": t.id, "title": t.title(), "ext": t.ext(), "dirty": t.dirty,
        })).collect();
        let (lines, ln, col, enc, path, lang) = match self.tabs.get(self.active) {
            Some(t) => {
                let lang = self.plugins().lang_display_for_ext(&t.ext()).unwrap_or("");
                (t.surface.line_count(), t.surface.caret_line(), t.surface.caret_col(), t.encoding.as_str(),
                    t.path.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(), lang)
            }
            None => (0usize, 1usize, 1usize, "UTF-8", String::new(), ""),
        };
        let native_edit = self.active_model_handle.and_then(|handle| {
            let tab = self.tabs.get(self.active)?;
            let chrome = self.chrome.as_ref()?;
            let doc = chrome.kernel().borrow().shared_doc(handle)?;
            Rc::ptr_eq(&doc, &tab.surface.doc_handle()).then_some(json!({
                "handle": handle,
                "revision": tab.surface.native_revision(),
            }))
        });
        let state = json!({
            "tabs": tabs, "activeId": self.tabs.get(self.active).map(|t| t.id).unwrap_or(0),
            "status": { "path": path, "lines": lines, "ln": ln, "col": col, "enc": enc, "lang": lang },
            "scale": self.scale.dpi,
            "nativeEdit": native_edit,
        });
        if let Some(chrome) = self.chrome.as_mut() { chrome.call_str("setProps", &state.to_string()); }
        let title = match self.tabs.get(self.active) {
            Some(t) => format!("{}{} — CrabPad", t.title(), if t.dirty { " •" } else { "" }),
            None => "CrabPad".into(),
        };
        if let Some(w) = &self.window { w.set_title(&title); }
    }

    pub(super) fn open_menu(&mut self, idx: usize) {
        let Some(chrome) = self.chrome.as_ref() else { return };
        let Some(ref renderer) = self.renderer else { return };
        let (w, h) = renderer.size();
        let mut tree = chrome.tree().clone();
        let dpi = self.scale.dpi.max(0.25);
        let theme = self.theme_kind();
        let cvars = self.chrome_vars();
        let pointer = self.pointer_state(false);
        tree.resolve_native_styles_scaled_vars_state(theme, w as f32 / dpi, h as f32 / dpi, dpi, &cvars, pointer);
        let layout = match VLayout::build_with_font(&tree, w as f32, h as f32, self.font.as_mut()) { Some(l) => l, None => return };
        let names = ["文件", "编辑", "帮助"];
        let name = names.get(idx).copied().unwrap_or("文件");
        let (x, y) = tree.find_by_text(name).and_then(|id| tree.get(id).and_then(|n| n.parent))
            .and_then(|pid| layout.rects.get(&pid)).map(|r| (r.x - 4.0, r.y + r.h))
            .unwrap_or((8.0 * self.scale.dpi, 28.0 * self.scale.dpi));
        // 锚点是物理像素，scale 顶层只供 JS 放大尺寸，不能二次放大坐标。
        let props = json!({ "menu": { "items": menu_items(idx) }, "x": x, "y": y, "scale": self.scale.dpi });
        let bundle = app_bundle_path();
        let app = VlineApp::new_overlay(&bundle, "menu", &props.to_string());
        if diag_click_on() {
            diag_click_log(&format!("open_menu idx={idx} anchor=({x:.0},{y:.0}) overlay_loaded={}", !app.tree().nodes.is_empty()));
        }
        self.overlay = Some(Overlay::Menu { app });
        self.hover_overlay = None;
        self.overlay_layout = None;
        self.reset_overlay_scroll();
    }

    pub(super) fn close_overlay(&mut self) {
        if let Some(ov) = self.overlay.take() { ov.app().unmount(); }
        self.hover_overlay = None;
        self.overlay_layout = None;
        self.reset_overlay_scroll();
    }

    pub(super) fn reset_overlay_scroll(&mut self) {
        self.overlay_scroll.clear();
        self.overlay_scroll_x.clear();
        self.overlay_scroll_ranges.clear();
        self.overlay_hit_tree = None;
    }

    pub(super) fn open_picker(&mut self, select_id: u32, rect: (f32, f32, f32, f32)) {
        let info = match self.chrome.as_mut() {
            Some(chrome) => chrome.call_str_ret_arg("selectInfo", &json!({ "id": select_id }).to_string()),
            None => return,
        };
        let v: serde_json::Value = match serde_json::from_str(&info) {
            Ok(v) => v, Err(_) => { eprintln!("picker: selectInfo 回包非法: {info}"); return; }
        };
        let options = match v.get("options").and_then(|o| o.as_array()) { Some(o) if !o.is_empty() => o.clone(), _ => return };
        let selected = v["selected"].as_i64().unwrap_or(-1);
        let vars = crate::vline::StyleSheet::embedded().theme_vars(self.theme_name());
        let accent = vars.get("--accent").cloned().unwrap_or_else(|| "#1d1d1f".into());
        let accent_fg = vars.get("--accent-fg").cloned().unwrap_or_else(|| "#ffffff".into());
        let dpi = self.scale.dpi.max(0.25);
        let (vw, vh) = self.renderer.as_ref().map(|r| r.size()).unwrap_or((0, 0));
        let (rx, ry, rw, rh) = rect;
        let row_h = 26.0 * dpi;
        let panel_h = options.len() as f32 * row_h + 8.0 * dpi;
        let width = rw.max(160.0 * dpi);
        let x = rx.min((vw as f32 - width).max(0.0));
        let y = if ry + rh + panel_h <= vh as f32 { ry + rh } else { (ry - panel_h).max(0.0) };
        let props = json!({
            "scale": dpi,
            "picker": { "options": options, "selected": selected, "x": x, "y": y, "width": width, "accent": accent, "accentFg": accent_fg },
        });
        let bundle = app_bundle_path();
        let app = VlineApp::new_overlay(&bundle, "picker", &props.to_string());
        self.overlay = Some(Overlay::Picker { app, select_id });
        self.hover_overlay = None;
        self.overlay_layout = None;
        self.reset_overlay_scroll();
    }

    pub(super) fn apply_select_pick(&mut self, select_id: u32, index: u64) {
        if let Some(chrome) = self.chrome.as_mut() {
            let ret = chrome.call_str_ret_arg("selectPick", &json!({ "id": select_id, "index": index }).to_string());
            if ret != "ok" { eprintln!("picker: selectPick 失败: {ret}"); }
        }
    }

    pub(super) fn ask(&mut self, tag: &str, message: &str, danger: bool) {
        let props = json!({ "kind": "confirm" });
        let bundle = app_bundle_path();
        let app = VlineApp::new_overlay(&bundle, "dialog", &props.to_string());
        self.overlay = Some(Overlay::Dialog { app, tag: tag.to_string() });
        self.hover_overlay = None;
        self.overlay_layout = None;
        self.reset_overlay_scroll();
        let payload = json!({ "tag": tag, "message": message, "danger": danger });
        if let Some(Overlay::Dialog { app, .. }) = self.overlay.as_mut() { app.call_str("ask", &payload.to_string()); app.sync(); }
    }

    pub(super) fn open_about(&mut self) {
        let props = json!({ "kind": "about" });
        let bundle = app_bundle_path();
        let app = VlineApp::new_overlay(&bundle, "dialog", &props.to_string());
        self.overlay = Some(Overlay::Dialog { app, tag: "about".into() });
        self.hover_overlay = None;
        self.overlay_layout = None;
        self.reset_overlay_scroll();
    }

    pub(super) fn alert(&mut self, message: &str) {
        let props = json!({ "kind": "confirm" });
        let bundle = app_bundle_path();
        let app = VlineApp::new_overlay(&bundle, "dialog", &props.to_string());
        self.overlay = Some(Overlay::Dialog { app, tag: "error".into() });
        self.hover_overlay = None;
        self.overlay_layout = None;
        self.reset_overlay_scroll();
        let payload = json!({ "tag": "error", "message": message, "isConfirm": false });
        if let Some(Overlay::Dialog { app, .. }) = self.overlay.as_mut() { app.call_str("ask", &payload.to_string()); app.sync(); }
    }

    pub(super) fn drain_acts(&mut self) {
        if let Some(overlay) = self.overlay.take() {
            let acts = match &overlay {
                Overlay::Menu { app } => drain(app), Overlay::Picker { app, .. } => drain(app), Overlay::Dialog { app, .. } => drain(app),
            };
            let tag_owned = match &overlay { Overlay::Dialog { tag, .. } => Some(tag.clone()), _ => None };
            let picker_select = match &overlay { Overlay::Picker { select_id, .. } => Some(*select_id), _ => None };
            let mut keep: Option<Overlay> = Some(overlay);
            for (name, arg) in acts {
                match name.as_str() {
                    "answer" => {
                        let ok = arg.contains("\"ok\":true");
                        if let Some(tag) = tag_owned.clone() { if tag != "error" { self.on_answer(&tag, ok); } }
                        keep = None;
                    }
                    "about.closed" => keep = None,
                    "menu.item" => {
                        if let Ok(o) = serde_json::from_str::<serde_json::Value>(&arg) {
                            let action = o["action"].as_str().unwrap_or("").to_string();
                            keep = None;
                            self.dispatch(&action);
                        }
                    }
                    "menu.dismiss" => keep = None,
                    "picker.pick" => {
                        if let (Some(id), Ok(o)) = (picker_select, serde_json::from_str::<serde_json::Value>(&arg)) {
                            if let Some(idx) = o["index"].as_u64() { self.apply_select_pick(id, idx); }
                        }
                        keep = None;
                    }
                    "picker.dismiss" => keep = None,
                    _ => {}
                }
            }
            self.overlay = keep;
            if self.overlay.is_none() {
                self.hover_overlay = None;
                self.overlay_layout = None;
                self.reset_overlay_scroll();
            }
        }
        let acts = match self.chrome.as_ref() { Some(c) => drain(c), None => Vec::new() };
        if diag_click_on() && !acts.is_empty() {
            let names: Vec<&str> = acts.iter().map(|(n, _)| n.as_str()).collect();
            diag_click_log(&format!("chrome acts: {names:?}"));
        }
        let mut state_dirty = false;
        for (name, arg) in acts {
            match name.as_str() {
                "menu.open" => {
                    if let Ok(o) = serde_json::from_str::<serde_json::Value>(&arg) {
                        let idx = o["index"].as_u64().unwrap_or(0) as usize;
                        self.open_menu(idx);
                    }
                }
                "menu.close" => self.close_overlay(),
                "tab.switch" => {
                    if let Ok(o) = serde_json::from_str::<serde_json::Value>(&arg) {
                        if let Some(handle) = o["handle"].as_u64().and_then(|id| u32::try_from(id).ok()) {
                            state_dirty |= self.switch_model_handle(handle);
                        }
                    }
                }
                "tab.close" => {
                    if let Ok(o) = serde_json::from_str::<serde_json::Value>(&arg) {
                        if let Some(id) = o["id"].as_u64() { self.request_close_tab(id); state_dirty = true; }
                    }
                }
                "editor.action" => {
                    if self.run_editor_action(&arg) { state_dirty = true; self.request_redraw(); }
                }
                _ => {}
            }
        }
        if state_dirty { self.push_state(); }
    }
}

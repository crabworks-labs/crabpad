//! SDK `AppHost` 窗口生命周期、消息泵与建窗落位。异步状态置脏，截图档独占指针和帧序。
use super::*;

impl AppShell {
    pub(super) fn log_view_active(&self) -> bool {
        self.chrome.as_ref().is_some_and(|chrome| chrome.tree().find_by_class("log-viewer").is_some())
    }

    /// 表单、宿主浮层和 context menu 保留既有 Escape 优先级。其余 Escape 从
    /// 已挂载元素进 Vue capture/bubble；即便只 stopPropagation 也不能再派发一次。
    pub(super) fn route_window_key(&mut self, key: &HostKey, native: impl FnOnce(&mut Self)) {
        self.route_window_key_with_clipboard(key, native, appio::clipboard_get, appio::clipboard_set);
    }

    pub(super) fn route_window_key_with_clipboard(&mut self, key: &HostKey,
        native: impl FnOnce(&mut Self),
        mut read: impl FnMut() -> Option<String>, mut write: impl FnMut(&str)) {
        if !key.pressed { return; }
        let escape = key.named == Some(HostNamedKey::Escape);
        let context_menu = self.chrome.as_ref().is_some_and(|chrome| chrome.tree().find_by_class("ctx-menu").is_some());
        let chrome_unblocked = self.overlay.is_none() && !context_menu;
        let log_view = self.log_view_active();
        if log_view && chrome_unblocked {
            if self.form.is_none() && escape && self.log_selection.take().is_some() {
                self.request_redraw();
                return;
            }
            if self.modifiers.is_ctrl_only() && self.preedit.is_empty() {
                if self.log_search_clipboard_key(&key.code, &mut read, &mut write) { return; }
                if self.form.is_none() && key.code == "KeyC" {
                    self.run_editor_action_with_clipboard("editor.action.clipboardCopyAction", || None, |text| { write(text); true });
                    return;
                }
            }
        }
        // 默认预览键交给 Vue 匹配设置，不让原生 Ctrl+V 吞掉它。
        let preview = key.code == "KeyV"
            && self.modifiers.ctrl_or_meta()
            && self.modifiers.shift && !self.modifiers.alt;
        if self.form.is_none() && (preview || log_view && (!escape || chrome_unblocked)) {
            if let Some(chrome) = self.chrome.as_mut().filter(|_| !preview || chrome_unblocked) {
                let tree = chrome.tree();
                let target = self.focus.filter(|id| crate::input::PointerTracker::connected(tree, *id))
                    .or_else(|| tree.find_by_class("log-viewer")).or(tree.root);
                if let Some(id) = target {
                    let payload = json!({"id":id, "key":&key.key, "code":&key.code,
                        "ctrl":self.modifiers.ctrl, "shift":self.modifiers.shift,
                        "alt":self.modifiers.alt, "meta":self.modifiers.meta, "composing":!self.preedit.is_empty()});
                    chrome.call_str_ret_arg("key", &payload.to_string());
                }
            }
            self.drain_acts();
            self.request_redraw();
            return;
        }
        if escape && self.overlay.is_none() && self.form.is_none() {
            if let Some(chrome) = self.chrome.as_mut() {
                let tree = chrome.tree();
                if tree.find_by_class("ctx-menu").is_none() && chrome.host().has_fn("key") {
                    let target = self.focus.filter(|id| crate::input::PointerTracker::connected(tree, *id)).or(tree.root);
                    if let Some(id) = target {
                        let payload = json!({ "id":id, "key":"Escape", "code":"Escape",
                            "ctrl":self.modifiers.ctrl, "shift":self.modifiers.shift,
                            "alt":self.modifiers.alt, "meta":self.modifiers.meta,
                            "composing":!self.preedit.is_empty() });
                        chrome.call_str_ret_arg("key", &payload.to_string());
                        self.drain_acts();
                        self.request_redraw();
                        return;
                    }
                }
            }
        }
        native(self);
    }

    fn push_sdk_window_state(&mut self) {
        let Some(window) = self.window.as_ref() else { return };
        let Some(chrome) = self.chrome.as_mut() else { return };
        if !chrome.host().has_fn("windowState") { return; }
        let snapshot = window.capture_state(
            &self.window_title,
            self.window_always_on_top,
            self.window_visible,
            self.window_focused,
        );
        let Ok(json) = serde_json::to_string(&snapshot) else { return };
        if self.last_window_state_json.as_deref() == Some(json.as_str()) { return; }
        self.last_window_state_json = Some(json.clone());
        chrome.call_str("windowState", &json);
    }

    pub(super) fn request_sdk_close(&mut self) -> bool {
        if self.pending_close_request.is_some() {
            return false;
        }
        let has_handler = self.chrome.as_ref().is_some_and(|c| c.host().has_fn("windowEvent"));
        if !has_handler {
            return self.request_exit();
        }
        self.close_request_seq = self.close_request_seq.wrapping_add(1).max(1);
        let request_id = self.close_request_seq;
        let payload = serde_json::json!({
            "type": "closeRequested",
            "requestId": request_id,
        })
        .to_string();
        let reply = self.chrome.as_mut().map(|c| c.call_str_ret_arg("windowEvent", &payload)).unwrap_or_default();
        let verdict = reply.trim();
        match verdict {
            "prevent" => false,
            "pending" => {
                self.pending_close_request = Some(request_id);
                self.request_redraw();
                false
            }
            _ => {
                let _ = self.pump_bridge();
                self.request_exit()
            }
        }
    }

    pub(super) fn execute_sdk_window_command(&mut self, cmd: &crabpad_runtime::window::WindowCommand) {
        if !self.sdk_capabilities.allows_window_controls()
            && !matches!(cmd, crabpad_runtime::window::WindowCommand::CloseResponse { .. })
        {
            return;
        }
        let outcome = if let Some(window) = self.window.clone() {
            window.execute_command(
                cmd,
                &mut self.window_title,
                &mut self.window_always_on_top,
                &mut self.window_visible,
            )
        } else {
            match cmd {
                crabpad_runtime::window::WindowCommand::SetTitle { title } => {
                    self.window_title = title.clone();
                    crabpad_runtime::window::WindowCommandOutcome::StateChanged
                }
                crabpad_runtime::window::WindowCommand::SetAlwaysOnTop { always_on_top } => {
                    self.window_always_on_top = *always_on_top;
                    crabpad_runtime::window::WindowCommandOutcome::StateChanged
                }
                crabpad_runtime::window::WindowCommand::Show => {
                    self.window_visible = true;
                    crabpad_runtime::window::WindowCommandOutcome::StateChanged
                }
                crabpad_runtime::window::WindowCommand::Hide => {
                    self.window_visible = false;
                    crabpad_runtime::window::WindowCommandOutcome::StateChanged
                }
                crabpad_runtime::window::WindowCommand::Close => {
                    crabpad_runtime::window::WindowCommandOutcome::RequestClose
                }
                crabpad_runtime::window::WindowCommand::Destroy => {
                    crabpad_runtime::window::WindowCommandOutcome::ForceExit
                }
                crabpad_runtime::window::WindowCommand::CloseResponse { request_id, allow } => {
                    crabpad_runtime::window::WindowCommandOutcome::CloseResponse {
                        request_id: *request_id,
                        allow: *allow,
                    }
                }
                _ => crabpad_runtime::window::WindowCommandOutcome::None,
            }
        };
        match outcome {
            crabpad_runtime::window::WindowCommandOutcome::StateChanged => {
                self.push_sdk_window_state();
                self.request_redraw();
            }
            crabpad_runtime::window::WindowCommandOutcome::RequestClose => {
                if self.request_sdk_close() { self.force_exit = true; }
            }
            crabpad_runtime::window::WindowCommandOutcome::CloseResponse { request_id, allow } => {
                if self.pending_close_request == Some(request_id) {
                    self.pending_close_request = None;
                    if allow {
                        let _ = self.pump_bridge();
                        if self.request_exit() { self.force_exit = true; }
                    } else {
                        self.request_redraw();
                    }
                }
            }
            crabpad_runtime::window::WindowCommandOutcome::ForceExit => {
                let _ = self.pump_bridge();
                self.force_exit = true;
            }
            _ => {}
        }
    }

    pub(super) fn sync_sdk_channels(&mut self) {
        let (raw_win, raw_host) = {
            let Some(chrome) = self.chrome.as_mut() else { return };
            chrome.sync();
            let Some(root_id) = chrome.tree().root else { return };
            let win_cmds = chrome.tree().get(root_id).and_then(|n| n.prop("__windowCommands")).map(str::to_string);
            let host_reqs = chrome.tree().get(root_id).and_then(|n| n.prop("__hostRequests")).map(str::to_string);
            if win_cmds.is_some() {
                chrome.tree_mut().apply(&crate::vline::tree::Op::PatchProp {
                    id: root_id,
                    key: "__windowCommands".into(),
                    value: None,
                });
            }
            if host_reqs.is_some() {
                chrome.tree_mut().apply(&crate::vline::tree::Op::PatchProp {
                    id: root_id,
                    key: "__hostRequests".into(),
                    value: None,
                });
            }
            (win_cmds, host_reqs)
        };

        if let Some(raw) = raw_win {
            if let Ok(cmds) = crabpad_runtime::window::parse_window_commands(&raw) {
                for cmd in &cmds {
                    self.execute_sdk_window_command(cmd);
                    if self.force_exit { return; }
                }
            }
        }

        if let Some(raw) = raw_host {
            if let Ok(reqs) = crabpad_runtime::host_api::parse_host_requests(&raw) {
                if !reqs.is_empty() {
                    let owner = self
                        .window
                        .as_ref()
                        .and_then(|w| w.dialog_owner().ok())
                        .unwrap_or(0);
                    let open_windows = vec!["main".to_string()];
                    let launch_args: Vec<String> = Vec::new();
                    let mut platform = crabpad_runtime::host_api::SystemHostPlatform;
                    let mut ctx = crabpad_runtime::host_api::HostContext {
                        identity: &self.sdk_identity,
                        args: &launch_args,
                        owner,
                        window_label: "main",
                        open_windows: &open_windows,
                        capabilities: &self.sdk_capabilities,
                        commands: &self.sdk_commands,
                        store: &mut self.sdk_kv_store,
                    };
                    let mut responses = Vec::with_capacity(reqs.len());
                    let mut emitted = Vec::new();
                    for req in &reqs {
                        let outcome = crabpad_runtime::host_api::dispatch_host_request(req, &mut ctx, &mut platform);
                        responses.push(outcome.response);
                        if let Some(crabpad_runtime::host_api::HostAction::EmitEvent { target, source, event, payload }) = outcome.action {
                            if target.is_none() || target.as_deref() == Some("main") {
                                emitted.push(serde_json::json!({
                                    "event": event,
                                    "source": source,
                                    "payload": payload,
                                }).to_string());
                            }
                        }
                    }
                    if let Some(chrome) = self.chrome.as_mut() {
                        if chrome.host().has_fn("hostResult") {
                            if let Ok(json) = serde_json::to_string(&responses) {
                                chrome.call_str("hostResult", &json);
                            }
                        }
                        if chrome.host().has_fn("hostEvent") {
                            for env in &emitted {
                                chrome.call_str("hostEvent", env);
                            }
                        }
                    }
                    self.request_redraw();
                }
            }
        }
    }

    fn show_boot_window(&mut self) {
        if !self.boot_hidden { return; }
        self.boot_hidden = false;
        self.window_visible = true;
        if let Some(w) = &self.window { w.set_visible(true); w.focus_window(); }
        self.push_sdk_window_state();
        let boot_bg = chrome_background(self.theme_kind());
        if let (Some(w), Some(r)) = (&self.window, self.renderer.as_mut()) {
            let (sw, sh) = w.inner_size();
            if sw > 0 && sh > 0 && (sw, sh) != r.size() { r.resize(sw, sh); }
            r.set_clear(boot_bg);
            r.present_background();
        }
        self.request_redraw();
        let t0 = std::time::Instant::now();
        self.compose(false);
        if std::env::var("CRABPAD_DIAG_BOOT").is_ok() {
            let hint = match (self.chrome.as_ref(), self.chrome_layout.as_ref()) {
                (Some(c), Some(l)) => c.layout_dump(l), _ => String::from("(no layout)"),
            };
            println!("diag-boot: reveal compose {}ms veil_nodes={:?} | {}", t0.elapsed().as_millis(),
                self.chrome.as_ref().and_then(|c| c.tree().find_by_class("boot-veil")), hint);
        }
        // 首帧确实 present 后才开始淡出，避免冷启动时把所有 alpha 挤进同一批回包。
        if self.boot_veil && !self.boot_reveal_started {
            self.boot_reveal_started = true;
            let done = self.boot_fade_done.clone();
            std::thread::spawn(move || boot_veil_fade(&done));
        }
    }
}

impl AppHost for Box<AppShell> {
    type UserEvent = BgEvent;

    fn window(&self) -> Option<&DesktopWindow> {
        self.window.as_ref()
    }

    fn on_ready(&mut self, sender: HostEventSender<BgEvent>) {
        set_bg_proxy(sender);
        let _ = crate::meeting::asr::init(Arc::new(|msg: String| post_to_ui(msg)));
    }

    fn on_user_event(&mut self, _el: &HostControl<'_>, _event: BgEvent) {
        let posted = deliver_bg(self);
        let clocked = self.tick_meeting_clock();
        let timers = self.chrome.as_mut().and_then(|c| c.try_call_str_ret("tick")).unwrap_or_default();
        if timers != "0" { let _ = self.pump_bridge(); self.request_redraw(); }
        if std::env::var("CRABPAD_DIAG_BRIDGE").is_ok() {
            println!("diag-bg: user_event 唤醒 → 投递 {posted} 条回包给 JS（时钟 {clocked}）");
        }
        if posted + clocked > 0 { self.request_redraw(); }
    }

    fn on_resumed(&mut self, el: &HostControl<'_>) {
        if let Some(window) = &self.window { window.request_redraw(); return; }
        // 资产在建窗前解析并对账，拒绝时不先露出半成品空窗。
        let bundle = app_bundle_path();
        const START_LOGICAL: (u32, u32) = (1080, 720);
        self.boot_hidden = self.shot.is_none() && !self.diag_frame;
        self.boot_veil = self.boot_hidden;
        self.window_visible = !self.boot_hidden;
        let win_cfg = crabpad_runtime::window::WindowConfig {
            title: self.window_title.clone(),
            width: START_LOGICAL.0,
            height: START_LOGICAL.1,
            decorations: false,
            visible: !self.boot_hidden,
            ..Default::default()
        };
        let window = el
            .create_window(&win_cfg, Some(crate::appicon::MAIN_ICON_ID))
            .expect("app window");
        let mut renderer = window.new_renderer();
        renderer.set_clear(chrome_background(self.theme_kind()));
        renderer.present_background();
        let mut font = FontSystem::new();
        load_bundled_fonts(&mut font);
        self.scale = Scale::from_settings(effective_dpi(window.scale_factor() as f32), &self.effective_settings());
        self.swash = Some(SwashCache::new());
        self.font = Some(font);
        self.renderer = Some(renderer);
        self.window = Some(window.clone());
        crate::render::image::set_roots(crate::render::image::Roots {
            data_root: self.store.root().map(|p| p.to_path_buf()), exe_dir: crate::appstore::exe_dir(),
        });
        self.new_tab();
        let scale = self.scale.dpi;
        self.chrome = Some(VlineApp::new_scene(&bundle, None, Some(&json!({ "scale": scale }).to_string())));
        {
            let plugins = self.plugins_rc().clone();
            if let Some(chrome) = self.chrome.as_mut() { chrome.install_asset_reader(plugins); }
        }
        self.push_state();
        self.push_sdk_window_state();
        if self.boot_veil {
            if let Some(chrome) = self.chrome.as_mut() {
                let n = chrome.push_host(r#"{"t":"bootVeil","alpha":1}"#);
                if std::env::var("CRABPAD_DIAG_BOOT").is_ok() {
                    println!("diag-boot: veil alpha=1 pushed → listeners={n} tree_has_veil={}", chrome.tree().find_by_class("boot-veil").is_some());
                }
            }
        }
        if self.shot.is_none() {
            let (tx, rx) = std::sync::mpsc::channel::<bool>();
            let anchor = self.blink_anchor.clone();
            let due = self.blink_due.clone();
            window.spawn_blink_loop(rx, anchor, due);
            self.blink_tx = Some(tx);
            if self.blink_force { self.set_editor_focus(true); }
        }
        if self.shot.is_none() {
            let (tx, rx) = std::sync::mpsc::channel::<u64>();
            let due = self.timer_due.clone();
            window.spawn_timer_loop(rx, due);
            self.timer_tx = Some(tx);
        }
        if self.shot.is_none() {
            self.img_loader = Some(window.spawn_image_loader(self.img_due.clone()));
        }
        window.request_redraw();
        if self.boot_hidden {
            let _ = self.pump_bridge(); self.drain_acts(); self.sync_sdk_channels(); self.show_boot_window();
        }
    }

    fn on_exiting(&mut self) {
        if std::env::var("CRABPAD_DIAG_FRAMES").is_ok() {
            println!("frames: composed={} skipped={} editor_focus={} window_focused={} blink={}",
                self.sched.composed, self.sched.skipped, self.editor_focus, self.window_focused, self.blink_active_sent);
        }
    }

    fn on_window_event(&mut self, el: &HostControl<'_>, event: HostWindowEvent) -> bool {
        if let Ok(root) = std::env::var("CRABPAD_DIAG_BG_SEARCH") { maybe_diag_bg_search(self, &root); }
        if let Ok(f) = std::env::var("CRABPAD_DIAG_BG_SEARCHFILE") { maybe_diag_bg_searchfile(self, &f); }
        if self.force_exit { return true; }
        if diag_click_on() && matches!(&event, HostWindowEvent::CursorEntered | HostWindowEvent::CursorLeft
            | HostWindowEvent::CursorMoved(_, _) | HostWindowEvent::MouseInput { .. }) {
            diag_click_log(&format!("pointer_event mouse_inside={}", self.mouse_inside));
        }
        match event {
            HostWindowEvent::CloseRequested => {
                if self.request_sdk_close() { return true; } else { self.request_redraw(); }
            }
            HostWindowEvent::ImeEnabled => self.sync_ime_area(),
            HostWindowEvent::ImePreedit(text, cursor) => {
                self.preedit = text; self.preedit_cursor = cursor;
                self.sync_ime_area(); self.request_redraw();
            }
            HostWindowEvent::ImeCommit(text) => {
                self.preedit.clear(); self.preedit_cursor = None;
                if self.form.is_some() {
                    if self.form_insert(&text) { self.commit_form_text(); }
                } else if !self.log_view_active() {
                    if let Some(t) = self.tabs.get_mut(self.active) {
                        t.surface.replace_selection(&text); t.dirty = true;
                    }
                }
                self.sync_ime_area(); self.clamp_scroll_to_caret(); self.push_state(); self.request_redraw();
            }
            HostWindowEvent::ImeDisabled => {
                self.preedit.clear(); self.preedit_cursor = None;
                if let Some(w) = &self.window { w.set_ime_allowed(true); }
                self.sync_ime_area(); self.request_redraw();
            }
            HostWindowEvent::KeyboardInput(event) => {
                self.route_window_key(&event, |app| app.on_key(&event, el));
            }
            HostWindowEvent::ModifiersChanged(m) => { self.modifiers = m; }
            HostWindowEvent::Focused(f) => {
                self.on_window_focus_changed(f);
                self.push_sdk_window_state();
            }
            // 截图指针独占，不能被桌面光标掠过时的 mouseleave 链改变帧序。
            HostWindowEvent::CursorMoved(_, _) | HostWindowEvent::CursorEntered | HostWindowEvent::CursorLeft
                if self.shot.is_some() => {}
            HostWindowEvent::CursorEntered => { self.mouse_inside = true; if self.refresh_hover() { self.request_redraw(); } }
            HostWindowEvent::CursorLeft => {
                self.mouse_inside = false;
                let changed = self.refresh_hover();
                if self.dispatch_outside_pointer("vline-outside-move") || changed { self.request_redraw(); }
            }
            HostWindowEvent::CursorMoved(px, py) => {
                self.mouse = [px, py];
                let mut changed = self.refresh_hover();
                changed |= self.dispatch_outside_pointer("vline-outside-move");
                if self.range_drag.is_some() { changed |= self.range_drag_move(px); }
                else if self.log_selection.as_ref().is_some_and(|selection| selection.dragging) { changed |= self.drag_log_selection(); }
                else if self.dragging_selection { changed |= self.drag_selection_tick(); }
                else if self.dragging_thumb {
                    if let (Some(geom), Some(rect)) = (self.thumb_geom, self.editor_rect()) {
                        let [_, ey, _, eh] = rect;
                        let content_h = self.content_height();
                        if let Some(tab) = self.tabs.get_mut(self.active) {
                            tab.scroll_y = crate::view::scroll_from_pointer(self.mouse[1] - ey, &geom, eh, content_h);
                        }
                        changed = true;
                    }
                }
                if changed { self.request_redraw(); }
            }
            HostWindowEvent::MouseInput { pressed, button } => {
                self.on_mouse_button(pressed, button);
                self.sync_sdk_channels();
            }
            HostWindowEvent::MouseWheel(delta) => {
                if self.wheel_delta(delta) { self.request_redraw(); }
            }
            HostWindowEvent::Occluded(hidden) => {
                let visible = self.animation_visibility.set_occluded(hidden);
                self.set_animation_visible(visible, Instant::now());
                if visible { self.request_redraw(); }
            }
            HostWindowEvent::Resized(width, height) => {
                if self.shot.is_some() {
                    let cur = self.renderer.as_ref().map(|r| r.size()).unwrap_or((0, 0));
                    if (width, height) != cur {
                        println!("shot-app: RESIZED 外部改窗 {width}x{height}（当前面 {}x{}）", cur.0, cur.1);
                    }
                }
                let visible = self.animation_visibility.set_size((width, height));
                self.set_animation_visible(visible, Instant::now());
                if width == 0 || height == 0 { return false; }
                let boot_clear = if self.sched.composed < 3 || self.boot_hidden { Some(chrome_background(self.theme_kind())) } else { None };
                let boot_recompose = self.boot_veil && self.boot_reveal_started && !self.boot_fade_done.load(std::sync::atomic::Ordering::Acquire);
                if let Some(r) = self.renderer.as_mut() {
                    r.resize(width, height);
                    if let Some(c) = boot_clear { r.set_clear(c); if !boot_recompose { r.present_background(); } }
                }
                if boot_recompose { self.compose(false); }
                self.push_sdk_window_state();
                self.request_redraw();
            }
            HostWindowEvent::ScaleFactorChanged(scale_factor) => {
                self.scale = Scale::from_settings(effective_dpi(scale_factor as f32), &self.effective_settings());
                if let Some(window) = self.window.as_ref() { window.on_scale_factor_changed(scale_factor); }
                self.push_state();
                self.push_sdk_window_state();
                self.request_redraw();
            }
            HostWindowEvent::RedrawRequested => {
                if self.shot.is_none() && !self.animation_visible { return false; }
                if self.blink_due.swap(false, std::sync::atomic::Ordering::AcqRel) { self.sched.mark_blink_due(); }
                if self.timer_due.swap(false, std::sync::atomic::Ordering::AcqRel) { self.sched.mark_timer_due(); }
                if self.img_due.swap(false, std::sync::atomic::Ordering::AcqRel) { self.sched.mark_dirty(); }
                if self.shot.is_none() && !self.sched.take_frame() {
                    if diag_click_on() { diag_click_log("redraw event — idle, skipped"); }
                    return false;
                }
                if diag_click_on() { diag_click_log("frame begin"); }
                let (w, h) = match self.renderer.as_ref() { Some(r) => r.size(), None => return false };
                if w == 0 || h == 0 { return false; }
                let _bridged = self.pump_bridge();
                self.drain_acts();
                self.sync_sdk_channels();
                if self.force_exit { return true; }
                if diag_click_on() { diag_click_log(&format!("pump_bridge done bridged={_bridged}")); }
                self.compose(self.shot.is_some());
                if diag_click_on() { diag_click_log("compose done"); }
                if self.shot.is_some() { self.shot_step(el); }
                else if self.diag_frame {
                    self.frames += 1;
                    if self.frames >= 3 { self.dump_frame_diag(); return true; }
                }
            }
            HostWindowEvent::Other => {}
        }
        self.force_exit
    }
}

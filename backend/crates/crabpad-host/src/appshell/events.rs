//! winit 生命周期、消息泵和建窗落位。异步状态置脏，截图档独占指针和帧序。
use super::*;

impl AppShell {
    pub(super) fn log_view_active(&self) -> bool {
        self.chrome.as_ref().is_some_and(|chrome| chrome.tree().find_by_class("log-viewer").is_some())
    }

    /// 表单、宿主浮层和 context menu 保留既有 Escape 优先级。其余 Escape 从
    /// 已挂载元素进 Vue capture/bubble；即便只 stopPropagation 也不能再派发一次。
    pub(super) fn route_window_key(&mut self, state: ElementState, key: &Key, physical: &winit::keyboard::PhysicalKey, native: impl FnOnce(&mut Self)) {
        self.route_window_key_with_clipboard(state, key, physical, native, appio::clipboard_get, appio::clipboard_set);
    }

    pub(super) fn route_window_key_with_clipboard(&mut self, state: ElementState, key: &Key,
        physical: &winit::keyboard::PhysicalKey, native: impl FnOnce(&mut Self),
        mut read: impl FnMut() -> Option<String>, mut write: impl FnMut(&str)) {
        if state != ElementState::Pressed { return; }
        let escape = matches!(key, Key::Named(NamedKey::Escape));
        let context_menu = self.chrome.as_ref().is_some_and(|chrome| chrome.tree().find_by_class("ctx-menu").is_some());
        let chrome_unblocked = self.overlay.is_none() && !context_menu;
        let log_view = self.log_view_active();
        if log_view && chrome_unblocked {
            if self.form.is_none() && escape && self.log_selection.take().is_some() {
                self.request_redraw();
                return;
            }
            if self.modifiers == ModifiersState::CONTROL && self.preedit.is_empty() {
                if self.log_search_clipboard_key(physical, &mut read, &mut write) { return; }
                if self.form.is_none() && matches!(physical, winit::keyboard::PhysicalKey::Code(winit::keyboard::KeyCode::KeyC)) {
                    self.run_editor_action_with_clipboard("editor.action.clipboardCopyAction", || None, |text| { write(text); true });
                    return;
                }
            }
        }
        // 默认预览键交给 Vue 匹配设置，不让原生 Ctrl+V 吞掉它。
        let preview = matches!(physical, winit::keyboard::PhysicalKey::Code(winit::keyboard::KeyCode::KeyV))
            && (self.modifiers.control_key() || self.modifiers.super_key())
            && self.modifiers.shift_key() && !self.modifiers.alt_key();
        if self.form.is_none() && (preview || log_view && (!escape || chrome_unblocked)) {
            if let Some(chrome) = self.chrome.as_mut().filter(|_| !preview || chrome_unblocked) {
                let tree = chrome.tree();
                let target = self.focus.filter(|id| crate::input::PointerTracker::connected(tree, *id))
                    .or_else(|| tree.find_by_class("log-viewer")).or(tree.root);
                if let Some(id) = target {
                    let name = browser_key_name(key);
                    let payload = json!({"id":id, "key":name, "code":crate::input::key_code(physical),
                        "ctrl":self.modifiers.control_key(), "shift":self.modifiers.shift_key(),
                        "alt":self.modifiers.alt_key(), "meta":self.modifiers.super_key(), "composing":!self.preedit.is_empty()});
                    chrome.call_str_ret_arg("key", &payload.to_string());
                }
            }
            self.drain_acts();
            self.request_redraw();
            return;
        }
        if matches!(key, Key::Named(NamedKey::Escape)) && self.overlay.is_none() && self.form.is_none() {
            if let Some(chrome) = self.chrome.as_mut() {
                let tree = chrome.tree();
                if tree.find_by_class("ctx-menu").is_none() && chrome.host().has_fn("key") {
                    let target = self.focus.filter(|id| crate::input::PointerTracker::connected(tree, *id)).or(tree.root);
                    if let Some(id) = target {
                        let payload = json!({ "id":id, "key":"Escape", "code":"Escape",
                            "ctrl":self.modifiers.control_key(), "shift":self.modifiers.shift_key(),
                            "alt":self.modifiers.alt_key(), "meta":self.modifiers.super_key(),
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
        let snapshot = crabpad_runtime::window::WindowStateSnapshot::capture(
            window,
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

    pub(super) fn execute_sdk_window_command(&mut self, cmd: &crabpad_runtime::window::WindowCommand) {
        if !self.sdk_capabilities.allows_window_controls()
            && !matches!(cmd, crabpad_runtime::window::WindowCommand::CloseResponse { .. })
        {
            return;
        }
        let outcome = if let Some(window) = self.window.clone() {
            crabpad_runtime::window::execute_window_command(
                &window,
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
                _ => crabpad_runtime::window::WindowCommandOutcome::None,
            }
        };
        match outcome {
            crabpad_runtime::window::WindowCommandOutcome::StateChanged => {
                self.push_sdk_window_state();
                self.request_redraw();
            }
            crabpad_runtime::window::WindowCommandOutcome::RequestClose => {
                if self.request_exit() { self.force_exit = true; }
            }
            crabpad_runtime::window::WindowCommandOutcome::ForceExit => {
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
                        .and_then(|w| crabpad_runtime::platform::file_dialog_owner(w).ok())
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
            let s = w.inner_size();
            if s.width > 0 && s.height > 0 && (s.width, s.height) != r.size() { r.resize(s.width, s.height); }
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

impl ApplicationHandler<BgEvent> for AppShell {
    fn user_event(&mut self, _el: &ActiveEventLoop, _event: BgEvent) {
        let posted = deliver_bg(self);
        let clocked = self.tick_meeting_clock();
        let timers = self.chrome.as_mut().and_then(|c| c.try_call_str_ret("tick")).unwrap_or_default();
        if timers != "0" { let _ = self.pump_bridge(); self.request_redraw(); }
        if std::env::var("CRABPAD_DIAG_BRIDGE").is_ok() {
            println!("diag-bg: user_event 唤醒 → 投递 {posted} 条回包给 JS（时钟 {clocked}）");
        }
        if posted + clocked > 0 { self.request_redraw(); }
    }

    fn resumed(&mut self, el: &ActiveEventLoop) {
        if let Some(window) = &self.window { window.request_redraw(); return; }
        // 资产在建窗前解析并对账，拒绝时不先露出半成品空窗。
        let bundle = match self.chrome_mode {
            ChromeMode::AppFull => app_full_bundle_path(),
            ChromeMode::RealTriple => chrome_bundle_path(),
            ChromeMode::Placeholder => app_bundle_path(),
        };
        const START_LOGICAL: (u32, u32) = (1080, 720);
        self.boot_hidden = self.shot.is_none() && !self.diag_frame;
        self.boot_veil = self.boot_hidden && matches!(&self.chrome_mode, ChromeMode::AppFull);
        self.window_visible = !self.boot_hidden;
        let win_cfg = crabpad_runtime::window::WindowConfig {
            title: self.window_title.clone(),
            width: START_LOGICAL.0,
            height: START_LOGICAL.1,
            decorations: false,
            visible: !self.boot_hidden,
            ..Default::default()
        };
        let window = Arc::new(
            crabpad_runtime::window::create_configured_window(el, &win_cfg, None).expect("app window"),
        );
        window.set_ime_allowed(true);
        #[cfg(target_os = "windows")]
        crate::appicon::attach(&window);
        #[cfg(target_os = "windows")]
        window.set_corner_preference(CornerPreference::Round);
        #[cfg(target_os = "windows")]
        if let Some(work) = appio::primary_work_area() {
            let s = window.scale_factor();
            let (x, y, w, h) = appio::place_in_work_area(work, (START_LOGICAL.0 as f64 * s) as u32, (START_LOGICAL.1 as f64 * s) as u32);
            let cur = window.inner_size();
            if (w, h) != (cur.width, cur.height) { let _ = window.request_inner_size(winit::dpi::PhysicalSize::new(w, h)); }
            window.set_outer_position(winit::dpi::PhysicalPosition::new(x, y));
        }
        let mut renderer = Renderer::new_windowed(window.clone());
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
            let blink_window = window.clone();
            std::thread::spawn(move || blink_loop(rx, anchor, due, blink_window));
            self.blink_tx = Some(tx);
            if self.blink_force { self.set_editor_focus(true); }
        }
        if self.shot.is_none() {
            let (tx, rx) = std::sync::mpsc::channel::<u64>();
            let due = self.timer_due.clone();
            let timer_window = window.clone();
            std::thread::spawn(move || timer_loop(rx, due, timer_window));
            self.timer_tx = Some(tx);
        }
        if self.shot.is_none() {
            self.img_loader = Some(crate::render::ImageLoader::spawn_with(window.clone(), self.img_due.clone()));
        }
        window.request_redraw();
        if self.boot_hidden {
            let _ = self.pump_bridge(); self.drain_acts(); self.sync_sdk_channels(); self.show_boot_window();
        }
    }

    fn exiting(&mut self, _el: &ActiveEventLoop) {
        if std::env::var("CRABPAD_DIAG_FRAMES").is_ok() {
            println!("frames: composed={} skipped={} editor_focus={} window_focused={} blink={}",
                self.sched.composed, self.sched.skipped, self.editor_focus, self.window_focused, self.blink_active_sent);
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if let Ok(root) = std::env::var("CRABPAD_DIAG_BG_SEARCH") { maybe_diag_bg_search(self, &root); }
        if let Ok(f) = std::env::var("CRABPAD_DIAG_BG_SEARCHFILE") { maybe_diag_bg_searchfile(self, &f); }
        if self.window.as_ref().is_none_or(|w| w.id() != id) { return; }
        if self.force_exit { el.exit(); return; }
        if diag_click_on() && matches!(&event, WindowEvent::CursorEntered { .. } | WindowEvent::CursorLeft { .. }
            | WindowEvent::CursorMoved { .. } | WindowEvent::MouseInput { .. }) {
            diag_click_log(&format!("pointer_event={event:?} mouse_inside={}", self.mouse_inside));
        }
        match event {
            WindowEvent::CloseRequested => {
                if self.request_exit() { el.exit(); } else { self.request_redraw(); }
            }
            WindowEvent::Ime(Ime::Enabled) => self.sync_ime_area(),
            WindowEvent::Ime(Ime::Preedit(text, cursor)) => {
                self.preedit = text; self.preedit_cursor = cursor.map(|(s, _)| s);
                self.sync_ime_area(); self.request_redraw();
            }
            WindowEvent::Ime(Ime::Commit(text)) => {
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
            WindowEvent::Ime(Ime::Disabled) => {
                self.preedit.clear(); self.preedit_cursor = None;
                if let Some(w) = &self.window { w.set_ime_allowed(true); }
                self.sync_ime_area(); self.request_redraw();
            }
            WindowEvent::KeyboardInput { event, .. } => {
                self.route_window_key(event.state, &event.logical_key, &event.physical_key, |app| app.on_key(&event, el));
            }
            WindowEvent::ModifiersChanged(m) => { self.modifiers = m.state(); }
            WindowEvent::Focused(f) => {
                self.on_window_focus_changed(f);
                self.push_sdk_window_state();
            }
            // 截图指针独占，不能被桌面光标掠过时的 mouseleave 链改变帧序。
            WindowEvent::CursorMoved { .. } | WindowEvent::CursorEntered { .. } | WindowEvent::CursorLeft { .. }
                if self.shot.is_some() => {}
            WindowEvent::CursorEntered { .. } => { self.mouse_inside = true; if self.refresh_hover() { self.request_redraw(); } }
            WindowEvent::CursorLeft { .. } => {
                self.mouse_inside = false;
                let changed = self.refresh_hover();
                if self.dispatch_outside_pointer("vline-outside-move") || changed { self.request_redraw(); }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.mouse = [position.x as f32, position.y as f32];
                let mut changed = self.refresh_hover();
                changed |= self.dispatch_outside_pointer("vline-outside-move");
                if self.range_drag.is_some() { changed |= self.range_drag_move(position.x as f32); }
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
            WindowEvent::MouseInput { state, button, .. } => {
                self.on_mouse_button(state, button);
                self.sync_sdk_channels();
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if self.wheel_delta(delta) { self.request_redraw(); }
            }
            WindowEvent::Occluded(hidden) => {
                let visible = self.animation_visibility.set_occluded(hidden);
                self.set_animation_visible(visible, Instant::now());
                if visible { self.request_redraw(); }
            }
            WindowEvent::Resized(size) => {
                if self.shot.is_some() {
                    let cur = self.renderer.as_ref().map(|r| r.size()).unwrap_or((0, 0));
                    if (size.width, size.height) != cur {
                        println!("shot-app: RESIZED 外部改窗 {}x{}（当前面 {}x{}）", size.width, size.height, cur.0, cur.1);
                    }
                }
                let visible = self.animation_visibility.set_size((size.width, size.height));
                self.set_animation_visible(visible, Instant::now());
                if size.width == 0 || size.height == 0 { return; }
                let boot_clear = if self.sched.composed < 3 || self.boot_hidden { Some(chrome_background(self.theme_kind())) } else { None };
                let boot_recompose = self.boot_veil && self.boot_reveal_started && !self.boot_fade_done.load(std::sync::atomic::Ordering::Acquire);
                if let Some(r) = self.renderer.as_mut() {
                    r.resize(size.width, size.height);
                    if let Some(c) = boot_clear { r.set_clear(c); if !boot_recompose { r.present_background(); } }
                }
                if boot_recompose { self.compose(false); }
                self.push_sdk_window_state();
                self.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.scale = Scale::from_settings(effective_dpi(scale_factor as f32), &self.effective_settings());
                #[cfg(target_os = "windows")]
                if let Some(window) = self.window.as_ref() { crate::appicon::attach_at(window, scale_factor); }
                self.push_state();
                self.push_sdk_window_state();
                self.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                if self.shot.is_none() && !self.animation_visible { return; }
                if self.blink_due.swap(false, std::sync::atomic::Ordering::AcqRel) { self.sched.mark_blink_due(); }
                if self.timer_due.swap(false, std::sync::atomic::Ordering::AcqRel) { self.sched.mark_timer_due(); }
                if self.img_due.swap(false, std::sync::atomic::Ordering::AcqRel) { self.sched.mark_dirty(); }
                if self.shot.is_none() && !self.sched.take_frame() {
                    if diag_click_on() { diag_click_log("redraw event — idle, skipped"); }
                    return;
                }
                if diag_click_on() { diag_click_log("frame begin"); }
                let (w, h) = match self.renderer.as_ref() { Some(r) => r.size(), None => return };
                if w == 0 || h == 0 { return; }
                let _bridged = self.pump_bridge();
                self.drain_acts();
                self.sync_sdk_channels();
                if self.force_exit { el.exit(); return; }
                if diag_click_on() { diag_click_log(&format!("pump_bridge done bridged={_bridged}")); }
                self.compose(self.shot.is_some());
                if diag_click_on() { diag_click_log("compose done"); }
                if self.shot.is_some() { self.shot_step(el); }
                else if self.diag_frame {
                    self.frames += 1;
                    if self.frames >= 3 { self.dump_frame_diag(); el.exit(); }
                }
            }
            _ => {}
        }
        if self.force_exit { el.exit(); }
    }
}

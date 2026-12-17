//! 一帧的组件收敛、编辑器计划与 GPU 提交。活窗解码只交后台线程。
use super::*;

impl AppShell {
    pub(in crate::appshell) fn set_animation_visible(&mut self, visible: bool, now: Instant) {
        self.animation_visible = visible;
        if self.shot.is_none() {
            if let Some(chrome) = &self.chrome { chrome.set_animation_visible(visible, now); }
            if let Some(overlay) = &self.overlay { overlay.app().set_animation_visible(visible, now); }
        }
        if !visible { crate::render::image::legacy_context().present_at(&[], Some(now)); }
    }

    /// 同步解码仅供按步出图的离屏档，活窗口使用装载线程。
    pub(in crate::appshell) fn compose(&mut self, sync_decode: bool) {
        if self.shot.is_some() {
            for _ in 0..128 {
                let clock = self.chrome.as_ref().map(|app| app.host().frame_clock());
                if let Some(clock) = &clock { if !clock.is_frozen() { clock.freeze(); } }
                if let Some(overlay) = &self.overlay {
                    let clock = overlay.app().host().frame_clock();
                    if !clock.is_frozen() { clock.freeze(); }
                }
                self.compose_at(sync_decode, clock.as_ref().map(|clock| clock.now()));
                let pending = self.chrome.as_ref().is_some_and(|app| app.frame_pending())
                    || self.overlay.as_ref().is_some_and(|overlay| overlay.app().frame_pending());
                if !pending { return; }
                if let Some(clock) = &clock { clock.advance(std::time::Duration::from_millis(16)); }
                if let Some(overlay) = &self.overlay { overlay.app().host().frame_clock().advance(std::time::Duration::from_millis(16)); }
            }
            if let Some(shot) = &mut self.shot {
                let reason = "transition phase did not finish in 128 driven frames".to_string();
                println!("shot-app: transition_phase FAIL {reason}");
                shot.failures.push(reason);
            }
            return;
        }
        let now = (!sync_decode).then(Instant::now);
        self.compose_at(sync_decode, now);
    }

    pub(in crate::appshell) fn compose_at(&mut self, sync_decode: bool, now: Option<Instant>) {
        if self.shot.is_none() && !self.animation_visible { return; }
        let diag_frame_env = std::env::var("CRABPAD_DIAG_FRAME").ok().as_deref() == Some("1");
        let frame_t0 = diag_frame_env.then(Instant::now);
        let live_frames = now.is_some();
        if live_frames {
            if let Some(c) = self.chrome.as_mut() {
                if c.has_pump_timers() { c.pump_timers(); }
            }
        }
        let theme = self.theme_kind();
        let cvars = self.chrome_vars();
        let focus_req = self.chrome.as_mut().and_then(|c| c.take_focus_request());
        if let Some(id) = focus_req { self.activate_form_focus(id); }
        if self.form.is_some() {
            let live = self.form.as_ref().and_then(|f| {
                self.chrome.as_ref().and_then(|c| c.tree().get(f.id))
                    .map(|n| n.prop("__inputValue").unwrap_or("").to_string())
            });
            match live {
                None => { self.form = None; self.focus = None; }
                Some(v) => {
                    if let Some(f) = self.form.as_mut() {
                        if f.input.text() != v { f.input = crate::input::TextInput::new(v); }
                    }
                }
            }
        }
        let chrome_pointer = self.pointer_state(false);
        let overlay_pointer = self.pointer_state(true);
        let caret_on = self.editor_focus && blink_phase_on(
            self.blink_anchor.load(std::sync::atomic::Ordering::Acquire), blink_now_ms());
        let form_snapshot = self.form.as_ref().map(|f| (f.id, f.input.text().to_string(), f.input.caret()));
        let form_caret_on = form_snapshot.is_some() && (self.shot.is_some() || blink_phase_on(
            self.blink_anchor.load(std::sync::atomic::Ordering::Acquire), blink_now_ms()));
        let preedit_text = self.preedit.clone();
        let form_selection = self.form.as_ref().map(|form| (form.id, form.input.selection(), form.input.affinity()));
        let form_preedit_caret = self.preedit_cursor;
        let frame_border = self.theme_var_rgb("--border");
        let frame_text = self.theme_var_rgb("--text");
        let frame_surface = self.theme_var_rgb("--surface");
        let AppShell {
            window, renderer, font, swash, chrome, chrome_layout, chrome_hit_tree, chrome_cache, overlay, overlay_layout,
            overlay_hit_tree, chrome_scroll, chrome_scroll_x, chrome_scroll_ranges, overlay_scroll,
            overlay_scroll_x, overlay_scroll_ranges, tabs, active, scale, timer_tx, diag_stacking, hover,
            shot, form, focus, preedit, preedit_cursor, log_selection, ..
        } = self;
        let Some(renderer) = renderer else { return };
        let Some(font) = font else { return };
        let Some(swash) = swash else { return };
        let Some(chrome) = chrome else { return };
        let (w, h) = renderer.size();
        let mut scene = Scene::new(font);
        let overlay_now = if shot.is_some() { overlay.as_ref().map(|overlay| overlay.app().host().frame_clock().now()) } else { now };
        if live_frames || shot.is_some() {
            if let Some(Overlay::Menu { app } | Overlay::Picker { app, .. } | Overlay::Dialog { app, .. }) = overlay.as_mut() {
                if app.has_pump_timers() { app.pump_timers(); }
            }
        }
        let dpi = scale.dpi.max(0.25);
        let (lw, lh) = (w as f32 / dpi, h as f32 / dpi);
        let mut settle_timing = SettleTiming::default();
        let diag_on = *diag_stacking && shot.is_none();
        let can_use_cache = !diag_on
            && shot.is_none()
            && !chrome.frame_pending()
            && chrome.css_deadline().is_none()
            && chrome_layout.is_some()
            && chrome_hit_tree.is_some();
        let form_cache_key = form_snapshot.as_ref().zip(form_selection.as_ref()).map(|((id, text, caret), (_, sel, _))| {
            (*id, text.clone(), *caret, *sel, form_caret_on, preedit_text.clone(), form_preedit_caret)
        });
        let log_cache_key = log_selection.as_ref().map(|s| s.cache_key());
        let cache_key = ChromeFrameKey::build(
            chrome, theme, (w, h), dpi, &cvars, chrome_pointer,
            chrome_scroll_x, chrome_scroll, form_cache_key, log_cache_key,
        );
        let cache_hit = can_use_cache
            && chrome_cache.as_ref().is_some_and(|c| c.key == cache_key)
            && chrome.sync_images() == 0;
        let mut paint_ranges: Option<crate::vline::paint::PaintRanges> = None;
        let mut chrome_raised_from = 0usize;
        let paint_t0 = diag_frame_env.then(Instant::now);
        let (chrome_base_owned, chrome_floats_owned, editor, node_count);
        if cache_hit {
            let cached = chrome_cache.as_ref().unwrap();
            chrome_base_owned = None;
            chrome_floats_owned = None;
            editor = cached.editor;
            node_count = cached.node_count;
        } else {
            let (mut tree, layout) = match settle_component_frame_timed(
                chrome, font, theme, (lw, lh), dpi, &cvars, chrome_pointer, now,
                chrome_scroll_x, chrome_scroll, chrome_scroll_ranges,
                diag_frame_env.then_some(&mut settle_timing),
            ) {
                Ok(frame) => frame,
                Err(error) => {
                    eprintln!("compose chrome: {error}");
                    *chrome_layout = None; *chrome_hit_tree = None; *chrome_cache = None;
                    renderer.set_draw_order(Vec::new());
                    renderer.draw_to_surface();
                    return;
                }
            };
            let form_valid = form.as_ref().is_some_and(|form| crate::input::PointerTracker::connected(chrome.tree(), form.id)
                && layout.rects.contains_key(&form.id));
            if form.is_some() && !form_valid {
                *form = None; *focus = None; preedit.clear(); *preedit_cursor = None;
            }
            let form_snapshot = form_snapshot.filter(|_| form_valid);
            let form_selection = form_selection.filter(|_| form_valid);
            let form_preedit_caret = form_preedit_caret.filter(|_| form_valid);
            let preedit_text = if form_valid { preedit_text } else { String::new() };
            if let Some((id, (start, end), affinity)) = form_selection {
                if let Some(node) = tree.nodes.get_mut(id as usize).and_then(Option::as_mut) {
                    node.props.insert("__selectionStart".into(), Some(start.to_string()));
                    node.props.insert("__selectionEnd".into(), Some(end.to_string()));
                    node.props.insert("__caretAffinity".into(), Some(if affinity == cosmic_text::Affinity::Before { "before" } else { "after" }.into()));
                    if let Some(caret) = form_preedit_caret { node.props.insert("__preeditCaret".into(), Some(caret.to_string())); }
                }
            }
            if let Some(form) = form.as_mut() {
                let value = form.presentation(&preedit_text, form_preedit_caret);
                if let Some(mut geometry) = form.geometry(&tree, &layout, font, &value) {
                    form.input.reveal(&mut geometry, &value);
                    if let Some(node) = tree.nodes.get_mut(form.id as usize).and_then(Option::as_mut) {
                        node.props.insert("__inputScrollX".into(), Some(geometry.scroll()[0].to_string()));
                        node.props.insert("__inputScrollY".into(), Some(geometry.scroll()[1].to_string()));
                    }
                }
            }
            if let Some(selection) = log_selection {
                if selection.is_current(&tree) { selection.present(&mut tree); }
                else { *log_selection = None; }
            }
            *chrome_layout = Some(layout.clone());
            let form_paint = form_snapshot.as_ref().map(|(id, text, caret)| crate::vline::paint::FormPaint {
                id: *id, text, caret: *caret,
                preedit: if preedit_text.is_empty() { "" } else { preedit_text.as_str() }, caret_on: form_caret_on,
            });
            let chrome_painted = if diag_on {
                let mut ranges: crate::vline::paint::PaintRanges = Vec::new();
                let p = crate::vline::paint::paint_with_form_traced(&tree, &layout, font, form_paint.as_ref(), Some(&mut ranges));
                paint_ranges = Some(ranges);
                p
            } else {
                crate::vline::paint::paint_with_form(&tree, &layout, font, form_paint.as_ref())
            };
            node_count = tree.nodes.iter().flatten().count();
            editor = editor_rect_from(&tree, &layout, w, h);
            *chrome_hit_tree = Some(tree);
            chrome_raised_from = chrome_painted.raised_from;
            let (base, floats) = chrome_painted.split_raised();
            if !diag_on && shot.is_none() && !chrome.frame_pending() && chrome.css_deadline().is_none() {
                let post_form_key = form_snapshot.as_ref().zip(form_selection.as_ref()).map(|((id, text, caret), (_, sel, _))| {
                    (*id, text.clone(), *caret, *sel, form_caret_on, preedit_text.clone(), form_preedit_caret)
                });
                let post_log_key = log_selection.as_ref().map(|s| s.cache_key());
                let post_key = ChromeFrameKey::build(
                    chrome, theme, (w, h), dpi, &cvars, chrome_pointer,
                    chrome_scroll_x, chrome_scroll, post_form_key, post_log_key,
                );
                *chrome_cache = Some(ChromeFrameCache { key: post_key, base, floats, editor, node_count });
                chrome_base_owned = None;
                chrome_floats_owned = None;
            } else {
                *chrome_cache = None;
                chrome_base_owned = Some(base);
                chrome_floats_owned = Some(floats);
            }
        }
        let (chrome_base, chrome_floats) = match (&chrome_base_owned, &chrome_floats_owned) {
            (Some(b), Some(f)) => (b, f),
            _ => {
                let cached = chrome_cache.as_ref().unwrap();
                (&cached.base, &cached.floats)
            }
        };
        let mut overlay_painted: Option<Painted> = None;
        if let Some(ov) = overlay {
            let app = match ov { Overlay::Menu { app } => app, Overlay::Picker { app, .. } => app, Overlay::Dialog { app, .. } => app };
            if let Ok((otree, olayout)) = settle_component_frame(app, font, theme, (lw, lh), dpi, &cvars, overlay_pointer, overlay_now, overlay_scroll_x, overlay_scroll, overlay_scroll_ranges) {
                *overlay_layout = Some(olayout.clone());
                *overlay_hit_tree = Some(otree.clone());
                overlay_painted = Some(vpaint(&otree, &olayout, font));
            } else { *overlay_layout = None; *overlay_hit_tree = None; }
        } else {
            *overlay_layout = None; *overlay_hit_tree = None;
            overlay_scroll.clear(); overlay_scroll_x.clear(); overlay_scroll_ranges.clear();
        }
        // 没有已知视口就整层不画，不能把行号和当前行色带盖到 chrome 上。
        let mut plan = None;
        if let (Some(ed), Some(tab)) = (editor, tabs.get_mut(*active)) {
            let vp = Viewport { width: ed[2], height: ed[3], font_size: scale.font_size(), line_h: scale.line_h(), pad: scale.pad() };
            tab.surface.blink_on = caret_on;
            plan = Some(tab.surface.plan_frame(font, vp, tab.scroll_y));
        }
        let diag_hud = paint_ranges.as_ref().and_then(|ranges| chrome_layout.as_ref().and_then(|layout| diag_stacking_hud(
            chrome_hit_tree.as_ref(), layout, ranges, chrome_raised_from, *hover, w as f32, dpi)));
        let (mut bg, shadows, specs, imgs, mut order) = compose_layers(
            chrome_base, chrome_floats, plan.as_ref(), overlay_painted.as_ref(), editor, diag_hud.as_ref());
        let maximized = window.as_ref().is_some_and(|w| w.is_maximized());
        if !maximized {
            let t = dpi.max(1.0).round();
            let f = frame_rgb_state(frame_border, frame_text, frame_surface, self.window_focused);
            let col = [f[0] as f32 / 255.0, f[1] as f32 / 255.0, f[2] as f32 / 255.0, 1.0];
            for q in window_frame_quads(w as f32, h as f32, t, col) {
                let idx = bg.len(); bg.push(q); order.push(SceneDraw::Quad(idx));
            }
        }
        let reqs = crate::render::take_requests();
        if !reqs.is_empty() {
            if sync_decode { crate::render::image::load_sync_all(&reqs); }
            else if let Some(loader) = &self.img_loader { loader.submit(&reqs); }
        }
        let upload_t0 = diag_frame_env.then(Instant::now);
        let paint_ms = paint_t0.map(|t0| t0.elapsed().as_secs_f64() * 1000.0).unwrap_or(0.0);
        scene.set_background(&bg);
        scene.set_shadows(&shadows);
        scene.set_lines(&renderer.queue, font, swash, &mut renderer.atlas, &specs);
        // set_lines 重置 stats，图像提交必须在它之后。
        let image_context = crate::render::image::legacy_context();
        let rects = imgs.iter().map(|image| image.rect).collect::<Vec<_>>();
        let visible = crate::render::image_visibility(&order, &rects, (w, h)).expect("image visibility");
        let sources = imgs.iter().zip(&visible).map(|(image, visible)| if *visible { image.src.as_str() } else { "" }).collect::<Vec<_>>();
        let frames = image_context.present_at(&sources, now);
        let ispecs = imgs.iter().zip(&frames).map(|(image, frame)| ImageSpec {
            key: &frame.key, rect: image.rect, alpha: image.alpha, asset: frame.asset.as_deref(),
        }).collect::<Vec<_>>();
        scene.set_images(&renderer.queue, &mut renderer.images, &ispecs);
        if let Some(tx) = timer_tx.as_ref().filter(|_| live_frames && shot.is_none()) {
            // 每个 QuickJS 实例有自己的 rAF/timer 队列。两层的几何反馈都可能新排任务；
            // 收敛后才统一取最早截止，没有任何待办就不唤醒。
            let layers = std::iter::once(&*chrome).chain(overlay.as_ref().map(Overlay::app));
            let js_wait = layers.clone().filter(|app| app.has_pump_timers())
                .filter_map(|app| timer_wait_ms(&app.timer_wait_ms())).min();
            let motion_wait = layers.filter_map(|app| app.css_deadline())
                .chain(image_context.animation_deadline()).min()
                .map(|deadline| deadline.saturating_duration_since(Instant::now()).as_millis() as u64 + 1);
            if let Some(wait) = js_wait.into_iter().chain(motion_wait).min() {
                let _ = tx.send(blink_now_ms().saturating_add(wait));
            }
        }
        scene.scroll = [0.0, 0.0];
        renderer.set_draw_order(order);
        renderer.upload(&mut scene);
        renderer.draw_to_surface();
        if let Some(t0) = frame_t0 {
            let upload_ms = upload_t0.map(|u| u.elapsed().as_secs_f64() * 1000.0).unwrap_or(0.0);
            let total_ms = t0.elapsed().as_secs_f64() * 1000.0;
            eprintln!(
                "[frame-diag] styleMs={:.3} layoutMs={:.3} feedbackMs={:.3} paintMs={:.3} uploadMs={:.3} totalMs={:.3} rounds={} callbackOps={} nodes={} dpi={dpi} viewport={w}x{h} cacheHit={cache_hit}",
                settle_timing.style_ms, settle_timing.layout_ms, settle_timing.feedback_ms,
                paint_ms, upload_ms, total_ms, settle_timing.rounds, settle_timing.callback_ops, node_count,
            );
        }
    }
}

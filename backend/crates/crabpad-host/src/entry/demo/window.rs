//! 診斷窗口的生命週期與事件分派。
use super::*;

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        let attrs = Window::default_attributes().with_title("CrabPad GUI PoC — M2.1")
            .with_inner_size(winit::dpi::LogicalSize::new(960.0, 560.0));
        let window = std::sync::Arc::new(el.create_window(attrs).expect("window"));
        window.set_ime_allowed(true);
        let mut renderer = Renderer::new_windowed(window.clone());
        renderer.set_clear(f4(BASE_U8));
        let mut font = FontSystem::new();
        load_bundled_fonts(&mut font);
        let scene = Scene::new(&mut font);
        let dpi = Dpi::new(self.dpi_arg.unwrap_or(window.scale_factor() as f32));
        let initial = if self.shot.is_some() && !self.controls_shot {
            SAMPLE.join("\n")
        } else { sample_text(self.lines_arg.unwrap_or(DOC_LINES)) };
        self.gui = Some(GuiState {
            window: window.clone(), renderer, scene, font, swash: SwashCache::new(), ktx: RopeTxn::new(&initial),
            frame_done: false, preedit: String::new(), preedit_cursor: None, dpi,
            caret: Pos { line: 1, col: 1 }, anchor: Some(Pos { line: 1, col: 1 }),
            dragging_selection: false, dragging_thumb: false, thumb_geom: None, scroll_y: 0.0,
            modifiers: ModifiersState::empty(), mouse: [0.0; 2], blink_epoch: std::time::Instant::now(),
        });
        if self.shot.is_none() {
            std::thread::spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_millis(100));
                window.request_redraw();
            });
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let dpi_override = self.dpi_arg;
        let Some(g) = self.gui.as_mut() else { return };
        if id != g.window.id() { return; }
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Ime(Ime::Enabled) => { eprintln!("ime: enabled"); sync_ime_area(g); }
            WindowEvent::Ime(Ime::Preedit(text, cursor)) => {
                g.preedit = text; g.preedit_cursor = cursor.map(|(s, _)| s);
                sync_ime_area(g); g.frame_done = false; g.window.request_redraw();
            }
            WindowEvent::Ime(Ime::Commit(text)) => {
                eprintln!("ime: commit {text:?}");
                g.preedit.clear(); g.preedit_cursor = None;
                edit_insert(g, &text); sync_ime_area(g);
            }
            WindowEvent::Ime(Ime::Disabled) => {
                eprintln!("ime: disabled -> re-allow");
                g.preedit.clear(); g.preedit_cursor = None;
                g.window.set_ime_allowed(true); sync_ime_area(g);
                g.frame_done = false; g.window.request_redraw();
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed {
                    use winit::keyboard::{Key, NamedKey};
                    let mut changed = false;
                    let ctrl = g.modifiers.control_key();
                    match &event.logical_key {
                        Key::Named(NamedKey::Backspace) => { edit_delete_backward(g); changed = true; }
                        Key::Named(NamedKey::Enter) => { edit_insert(g, "\n"); changed = true; }
                        Key::Named(NamedKey::ArrowLeft) => key_nav(g, Nav::Left),
                        Key::Named(NamedKey::ArrowRight) => key_nav(g, Nav::Right),
                        Key::Named(NamedKey::ArrowUp) => key_nav(g, Nav::Up),
                        Key::Named(NamedKey::ArrowDown) => key_nav(g, Nav::Down),
                        Key::Named(NamedKey::Home) => key_nav(g, Nav::Home),
                        Key::Named(NamedKey::End) => key_nav(g, Nav::End),
                        Key::Character(c) if ctrl && c.eq_ignore_ascii_case("z") => {
                            if g.modifiers.shift_key() { g.ktx.redo(); } else { g.ktx.undo(); }
                            g.caret = g.ktx.pos_of(g.ktx.len_chars()); g.anchor = Some(g.caret); changed = true;
                        }
                        Key::Character(c) if ctrl && c.eq_ignore_ascii_case("y") => {
                            g.ktx.redo(); g.caret = g.ktx.pos_of(g.ktx.len_chars()); g.anchor = Some(g.caret); changed = true;
                        }
                        Key::Named(_) => {}
                        _ => {
                            if g.preedit.is_empty() {
                                if let Some(t) = &event.text { edit_insert(g, t.as_str()); changed = true; }
                            }
                        }
                    }
                    if changed { sync_ime_area(g); g.frame_done = false; g.window.request_redraw(); }
                }
            }
            WindowEvent::ModifiersChanged(m) => { g.modifiers = m.state(); }
            WindowEvent::CursorMoved { position, .. } => {
                g.mouse = [position.x as f32, position.y as f32];
                let mut changed = false;
                if g.dragging_selection {
                    let (w, h) = g.renderer.size();
                    let split = split_layout(w as f32, h as f32, g.dpi);
                    let lh = g.dpi.line_h(); let pad = g.dpi.pad(); let margin = lh;
                    if g.mouse[1] < pad + margin {
                        g.scroll_y = view::clamp_scroll(g.scroll_y - lh, h as f32, content_height(g)); changed = true;
                    } else if g.mouse[1] > h as f32 - pad - margin {
                        g.scroll_y = view::clamp_scroll(g.scroll_y + lh, h as f32, content_height(g)); changed = true;
                    }
                    let gw = gutter_of(g);
                    let c = hit_at(g, g.mouse[0], g.mouse[1], gw, &split);
                    if c != g.caret { set_caret(g, c, true); changed = true; }
                } else if g.dragging_thumb {
                    if let Some(geom) = g.thumb_geom {
                        let (_, h) = g.renderer.size();
                        g.scroll_y = view::scroll_from_pointer(g.mouse[1], &geom, h as f32, content_height(g)); changed = true;
                    }
                }
                if changed { g.frame_done = false; g.window.request_redraw(); }
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                let (w, h) = g.renderer.size();
                let (mx, my) = (g.mouse[0], g.mouse[1]);
                match state {
                    ElementState::Pressed => {
                        let split = split_layout(w as f32, h as f32, g.dpi);
                        let tx = track_x(w as f32, g.dpi);
                        let (ty0, th) = track_geom(g, h as f32);
                        if let Some(sb) = view::scrollbar(tx, ty0, th, content_height(g), h as f32, g.scroll_y) {
                            if mx >= tx {
                                let slack = 6.0;
                                if my >= sb.thumb_y - slack && my <= sb.thumb_y + sb.thumb_h + slack {
                                    g.dragging_thumb = true; g.thumb_geom = Some(sb);
                                } else {
                                    let page = h as f32 * 0.8;
                                    let target = if my < sb.thumb_y { g.scroll_y - page } else { g.scroll_y + page };
                                    g.scroll_y = view::clamp_scroll(target, h as f32, content_height(g));
                                }
                                g.frame_done = false; g.window.request_redraw();
                            }
                        }
                        let gw = gutter_of(g); let gutter_x = split.main.x.round(); let lh = g.dpi.line_h();
                        let text_y = split.main.y.round() + g.dpi.pad(); let rel = my - text_y + g.scroll_y;
                        let hit_line0 = if rel < 0.0 { 0 } else { ((rel / lh).floor() as usize).min(g.ktx.line_count() - 1) };
                        if mx >= gutter_x && mx < gutter_x + gw {
                            set_caret(g, Pos { line: hit_line0 + 1, col: 1 }, g.modifiers.shift_key());
                            g.frame_done = false; g.window.request_redraw();
                        } else if mx < tx {
                            let c = hit_at(g, mx, my, gw, &split); set_caret(g, c, g.modifiers.shift_key());
                            g.dragging_selection = true; g.frame_done = false; g.window.request_redraw();
                        }
                    }
                    ElementState::Released => { g.dragging_selection = false; g.dragging_thumb = false; g.thumb_geom = None; }
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta { MouseScrollDelta::LineDelta(_, y) => y * 3.0, MouseScrollDelta::PixelDelta(p) => p.y as f32 / g.dpi.line_h() };
                let (_, h) = g.renderer.size();
                g.scroll_y = view::clamp_scroll(g.scroll_y - lines * g.dpi.line_h(), h as f32, content_height(g));
                g.frame_done = false; g.window.request_redraw();
            }
            WindowEvent::Resized(size) => {
                g.renderer.resize(size.width, size.height); clamp_scroll_to_caret(g, size.height as f32);
                g.frame_done = false; g.window.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                g.dpi = Dpi::new(dpi_override.unwrap_or(scale_factor as f32)); g.scene.invalidate();
                let (_, h) = g.renderer.size(); clamp_scroll_to_caret(g, h as f32);
                g.frame_done = false; g.window.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                if g.frame_done { return; }
                let (w, h) = g.renderer.size();
                let split = split_layout(w as f32, h as f32, g.dpi);
                // 主動滾動可以離開光標，不能每幀強制拉回光標行。
                let lh = g.dpi.line_h(); let pad = g.dpi.pad(); let text_y = split.main.y.round() + pad;
                let visible = (((split.main.h - 2.0 * pad) / lh).floor() as usize).max(1);
                let doc_lines = g.ktx.line_count(); let first_raw = (g.scroll_y / lh) as usize;
                let first = first_raw.min(doc_lines.saturating_sub(1)); let frac = g.scroll_y - first_raw as f32 * lh;
                let end = (first + visible + 1).min(doc_lines);
                let caret_line0 = g.caret.line.saturating_sub(1);
                let caret_col_byte = { let lt = g.ktx.line_str(g.caret.line); nav::byte_of_col(&lt, g.caret.col) };
                let preedit_active = !g.preedit.is_empty() && caret_line0 >= first && caret_line0 < end;
                let window: Vec<String> = (first..end).map(|i| {
                    let mut t = g.ktx.line_str(i + 1);
                    if preedit_active && i == caret_line0 {
                        let at = caret_col_byte.min(t.len()); t = format!("{}▸{}◂{}", &t[..at], g.preedit, &t[at..]);
                    }
                    t
                }).collect();
                let controls = if self.shot.is_none() || self.controls_shot {
                    let fs = g.dpi.font_size(); let gutter_w = view::gutter_width(&mut g.font, doc_lines + 1, fs, pad);
                    let text_x = split.main.x.round() + gutter_w + pad; let caret_line_text = g.ktx.line_str(g.caret.line);
                    let caret_x = view::caret_x(&mut g.font, &caret_line_text, caret_col_byte, text_x, fs, lh);
                    let selection = match selection_range(g) {
                        Some((s0, e0)) => {
                            let base = s0.line.saturating_sub(1);
                            let sel_texts: Vec<String> = (s0.line..=e0.line).map(|l| g.ktx.line_str(l)).collect();
                            let b0 = nav::byte_of_col(&sel_texts[0], s0.col); let b1 = nav::byte_of_col(sel_texts.last().unwrap(), e0.col);
                            view::selection_rects(&mut g.font, &sel_texts, base, b0, b1, text_x, text_y, fs, lh)
                        }
                        None => Vec::new(),
                    };
                    let content_h = content_height(g); let (ty0, th) = track_geom(g, h as f32);
                    let scrollbar = view::scrollbar(track_x(w as f32, g.dpi), ty0, th, content_h, h as f32, g.scroll_y);
                    let blink_on = g.blink_epoch.elapsed().as_millis() / 500 % 2 == 0;
                    let preedit_w = if preedit_active { Some(measure(&mut g.font, &g.preedit, g.dpi)) } else { None };
                    ViewControls { on: true, caret_line0, selection, caret_x, preedit_w, blink_on, scrollbar, scroll_y: g.scroll_y }
                } else { ViewControls::off() };
                frame_scene(&mut g.scene, &g.renderer.queue, &mut g.renderer.atlas, &mut g.font, &mut g.swash, &split,
                    &window, first, frac, doc_lines, g.dpi, &controls);
                g.scene.scroll = [0.0, 0.0]; g.renderer.upload(&mut g.scene); g.renderer.draw_to_surface(); g.frame_done = true;
                if let Some(path) = self.shot.clone() {
                    g.renderer.ensure_offscreen(); let view = g.renderer.offscreen_view(); g.renderer.draw(view);
                    let (rw, rh, data) = g.renderer.read_offscreen(); let saved = crate::shot::write(&path, rw, rh, &data);
                    println!("shot: saved {saved}"); el.exit();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _el: &ActiveEventLoop) {
        if let Some(g) = self.gui.as_mut() { if !g.frame_done { g.window.request_redraw(); } }
    }
}

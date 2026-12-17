use super::*;
use std::time::Duration;

fn with_stack(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(f).unwrap().join().unwrap();
}

const IDLE: &str = r#"globalThis.VLINE={
    mount(){return ''},take(){return ''},setProps(){},drainActs(){return '[]'},
    diag(){return '{"error":"","warn":""}'},unmount(){return ''}
}"#;

fn shell(width: u32, height: u32) -> Box<AppShell> {
    let mut app = AppShell::new(None).with_store(AppStore::in_memory());
    app.scale = Scale::dpi_only(1.0);
    app.renderer = Some(Renderer::new_offscreen(width, height));
    app.font = Some(FontSystem::new());
    app.swash = Some(SwashCache::new());
    let mut chrome = VlineApp::from_source(IDLE, None, None);
    chrome.tree_mut().styles = crate::vline::cssrules::StyleSet::default();
    replay(&mut chrome, "c\x1f1\x1fROOT");
    app.chrome = Some(chrome);
    app
}

fn replay(app: &mut VlineApp, ops: &str) {
    app.tree_mut().replay(&crate::vline::parse_ops(ops));
}

#[test]
fn review_runtime_r1_live_dialog_drives_its_own_raf_then_stops_waking() {
    with_stack(|| {
        let mut app = shell(520, 320);
        let mut dialog = VlineApp::new_overlay(&app_bundle_path(), "dialog", r#"{"kind":"confirm"}"#);
        let clock = dialog.host().frame_clock();
        clock.freeze();
        dialog.call_str("ask", r#"{"tag":"exit","message":"Discard edits?","danger":true}"#);
        let id = dialog.tree().find_by_class("msgbox-overlay").expect("real MessageBox was mounted");
        assert!(dialog.frame_pending(), "enter phase must actually be armed");
        app.overlay = Some(Overlay::Dialog { app: dialog, tag: "exit".into() });
        let (send, recv) = std::sync::mpsc::channel();
        app.timer_tx = Some(send);
        for _ in 0..64 {
            app.compose_at(false, Some(clock.now()));
            let wakes = recv.try_iter().count();
            let layer = app.overlay.as_ref().unwrap().app();
            if !layer.frame_pending() && layer.css_deadline().is_none()
                && timer_wait_ms(&layer.timer_wait_ms()).is_none() {
                let node = app.overlay_hit_tree.as_ref().unwrap().get(id).unwrap();
                assert_eq!(node.style.opacity.unwrap_or(1.0), 1.0, "settled confirmation is visible");
                assert_eq!(wakes, 0, "no new deadline after the last phase");
                return;
            }
            assert!(wakes > 0, "live dialog has pending motion/JS but did not arm the timer channel");
            clock.advance(Duration::from_millis(16));
        }
        panic!("confirmation stayed in its entry phase without external input");
    });
}

#[test]
fn review_runtime_r1_multiline_press_inserts_on_clicked_row_and_uses_presented_scroll() {
    with_stack(|| {
        let mut app = shell(360, 260);
        let text = "one\n二行\nthree\nfour\nfive\nsix";
        replay(app.chrome.as_mut().unwrap(), &format!(concat!(
            "c\x1f2\x1ftextarea\x1ei\x1f2\x1f1\x1f-\x1ep\x1f2\x1f__inputValue\x1f{}\x1e",
            "y\x1f2\x1fposition\x1fabsolute\x1ey\x1f2\x1fleft\x1f30px\x1ey\x1f2\x1ftop\x1f30px\x1e",
            "y\x1f2\x1fwidth\x1f140px\x1ey\x1f2\x1fheight\x1f40px\x1ey\x1f2\x1ffont-size\x1f14px\x1e",
            "y\x1f2\x1fline-height\x1f20px\x1ey\x1f2\x1ftransform-origin\x1f0 0\x1ey\x1f2\x1ftransform\x1fscale(1.5)"
        ), text));
        app.compose_at(false, None);
        let point = |app: &AppShell, row: f32| {
            let layout = app.chrome_layout.as_ref().unwrap();
            let rect = layout.content_rect(2).unwrap();
            layout.transform(2).point([rect.x + 0.1, rect.y + (row + 0.5) * 20.0])
        };
        for (row, expected) in [(0.0, 0), (1.0, 4)] {
            app.mouse = point(&app, row);
            app.on_mouse_button(ElementState::Pressed, MouseButton::Left);
            let input = &mut app.form.as_mut().expect("textarea focused").input;
            assert_eq!(input.caret(), expected, "same visual x, clicked row={row}");
            assert!(input.insert("!"));
            assert_eq!(input.text(), format!("{}!{}", &text[..expected], &text[expected..]));
            app.form = None;
        }
        app.activate_form_focus(2); // caret at end; compose publishes the scrolled viewport
        app.compose_at(false, None);
        let dy = app.form.as_ref().unwrap().input.viewport_scroll()[1];
        assert!(dy >= 60.0, "must exercise a scrolled textarea, got scrollY={dy}");
        let line = ((dy + 10.0) / 20.0).floor() as usize;
        let expected = text.split_inclusive('\n').take(line).map(str::len).sum::<usize>();
        app.mouse = point(&app, 0.0);
        app.on_mouse_button(ElementState::Pressed, MouseButton::Left);
        assert_eq!(app.form.as_ref().unwrap().input.caret(), expected, "press must use presented scrollY={dy}");
    });
}

#[test]
fn review_runtime_r1_split_fullscreen_share_painted_and_input_viewport() {
    with_stack(|| {
        let mut app = shell(320, 180);
        app.chrome_mode = ChromeMode::AppFull;
        app.new_tab();
        app.tabs[app.active].surface.replace_all(&("MMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMM\n".repeat(48)));
        replay(app.chrome.as_mut().unwrap(), concat!(
            "c\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ep\x1f2\x1fclass\x1ftabbar-row\x1e",
            "y\x1f2\x1fwidth\x1f320px\x1ey\x1f2\x1fheight\x1f20px\x1e",
            "c\x1f3\x1ffooter\x1ei\x1f3\x1f1\x1f-\x1ey\x1f3\x1fposition\x1fabsolute\x1ey\x1f3\x1ftop\x1f160px\x1ey\x1f3\x1fheight\x1f20px\x1e",
            "c\x1f4\x1fdiv\x1ei\x1f4\x1f1\x1f-\x1ep\x1f4\x1fclass\x1feditor-split\x1ey\x1f4\x1fposition\x1fabsolute\x1ey\x1f4\x1ftop\x1f20px\x1e",
            "y\x1f4\x1fwidth\x1f320px\x1ey\x1f4\x1fheight\x1f140px\x1ey\x1f4\x1fdisplay\x1fflex\x1ey\x1f4\x1fflex-direction\x1frow\x1e",
            "c\x1f5\x1fdiv\x1ei\x1f5\x1f4\x1f-\x1ep\x1f5\x1fclass\x1feditor-host-split\x1ey\x1f5\x1fflex\x1f1\x1e",
            "c\x1f6\x1fdiv\x1ei\x1f6\x1f5\x1f-\x1ep\x1f6\x1fclass\x1feditor-host\x1ey\x1f6\x1fwidth\x1f100%\x1ey\x1f6\x1fheight\x1f100%\x1e",
            "c\x1f7\x1fdiv\x1ei\x1f7\x1f4\x1f-\x1ep\x1f7\x1fclass\x1fpreview-pane\x1ey\x1f7\x1fflex\x1f1\x1ey\x1f7\x1fbackground\x1f#ff00ff"
        ));
        for (full, left) in [(false, 160usize), (true, 0), (false, 160)] {
            let display = if full { "none" } else { "flex" };
            replay(app.chrome.as_mut().unwrap(), &format!("y\x1f5\x1fdisplay\x1f{display}"));
            app.compose_at(false, None);
            let expected = (!full).then_some([0.0, 20.0, 160.0, 140.0]);
            assert_eq!(app.editor_rect(), expected, "input viewport, previewFullscreen={full}");
            let renderer = app.renderer.as_mut().unwrap();
            renderer.ensure_offscreen();
            renderer.draw(renderer.offscreen_view());
            renderer.poll_wait();
            let (width, _, pixels) = renderer.read_offscreen();
            let leaked = (22..158).flat_map(|y| (left + 2..318).map(move |x| (x,y))).find(|&(x,y)| {
                let i = 4 * (y * width as usize + x);
                pixels[i..i+3] != [255,0,255]
            });
            assert_eq!(leaked, None, "editor draw must not enter preview, full={full}");
            app.mouse = [250.0, 120.0];
            app.on_mouse_button(ElementState::Pressed, MouseButton::Left);
            assert!(!app.dragging_selection && !app.dragging_thumb);
            assert!(!app.wheel_scroll(-2.0));
            assert_eq!(app.tabs[app.active].scroll_y, 0.0, "click/wheel outside must not page the editor");
        }
    });
}

#[test]
fn review_runtime_r1_non_form_escape_reaches_window_once_and_yields_to_native_owners() {
    with_stack(|| {
        let mut app = AppShell::new(None).with_store(AppStore::in_memory());
        let chrome = VlineApp::new_scene(&app_full_bundle_path(), None, None);
        chrome.host().ctx.with(|ctx| ctx.eval::<(),_>(r#"
            globalThis.escapeEvents = [];
            window.addEventListener('keydown', e => {
                if (e.key === 'Escape') { escapeEvents.push([e.key,e.code,e.target.__id]); e.stopPropagation() }
            })
        "#)).unwrap();
        app.chrome = Some(chrome);
        app.sched = FrameScheduler::default();
        let count = |app: &AppShell| app.chrome.as_ref().unwrap().host().ctx.with(|ctx|
            ctx.eval::<String,_>("JSON.stringify(escapeEvents)").unwrap());
        let escape = Key::Named(NamedKey::Escape);
        let mut fallback = 0;
        app.route_window_key(ElementState::Released, &escape, &winit::keyboard::PhysicalKey::Code(winit::keyboard::KeyCode::Escape), |_| fallback += 1);
        app.route_window_key(ElementState::Pressed, &escape, &winit::keyboard::PhysicalKey::Code(winit::keyboard::KeyCode::Escape), |_| fallback += 1);
        assert_eq!(count(&app), r#"[["Escape","Escape",1]]"#, "keydown must bubble from actual mounted root");
        assert_eq!(fallback, 0, "stopPropagation without preventDefault must not redispatch Escape");
        assert!(app.sched.dirty, "JS consumption can change the tree even when key() returns 0");
        app.form = Some(FormState { id: 9, input: crate::input::TextInput::new(String::new()) });
        app.route_window_key(ElementState::Pressed, &escape, &winit::keyboard::PhysicalKey::Code(winit::keyboard::KeyCode::Escape), |_| fallback += 1);
        app.form = None;
        app.overlay = Some(Overlay::Menu { app: VlineApp::from_source(IDLE, None, None) });
        app.route_window_key(ElementState::Pressed, &escape, &winit::keyboard::PhysicalKey::Code(winit::keyboard::KeyCode::Escape), |_| fallback += 1);
        app.overlay = None;
        app.route_window_key(ElementState::Pressed, &Key::Character("a".into()), &winit::keyboard::PhysicalKey::Code(winit::keyboard::KeyCode::KeyA), |_| fallback += 1);
        replay(app.chrome.as_mut().unwrap(), "c\x1f999\x1fdiv\x1ei\x1f999\x1f1\x1f-\x1ep\x1f999\x1fclass\x1fctx-menu");
        app.route_window_key(ElementState::Pressed, &escape, &winit::keyboard::PhysicalKey::Code(winit::keyboard::KeyCode::Escape), |_| fallback += 1);
        assert_eq!(fallback, 4, "form/host overlay/ordinary key/Vue context menu still use the existing router");
        assert_eq!(count(&app), r#"[["Escape","Escape",1]]"#);
        replay(app.chrome.as_mut().unwrap(), "c\x1f1000\x1fsection\x1ei\x1f1000\x1f1\x1f-\x1ep\x1f1000\x1fclass\x1flog-viewer");
        app.route_window_key(ElementState::Pressed, &escape, &winit::keyboard::PhysicalKey::Code(winit::keyboard::KeyCode::Escape), |_| fallback += 1);
        assert_eq!(fallback, 5, "日志视图不能抢在 Vue context menu 之前消费 Escape");
    });
}

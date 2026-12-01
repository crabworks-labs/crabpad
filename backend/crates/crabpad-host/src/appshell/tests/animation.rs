use super::*;

#[test]
fn product_shell_css_keyframes_reach_composed_geometry_events_and_idle() {
    std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
        let mut app = AppShell::new(None).with_store(AppStore::in_memory());
        app.renderer = Some(Renderer::new_offscreen(120, 80));
        app.font = Some(FontSystem::new()); app.swash = Some(SwashCache::new());
        let source = "let ops='',seen=[];globalThis.VLINE={mount(){return ''},take(){const value=ops;ops='';return value},animationEvent(raw){const e=JSON.parse(raw);seen.push(e);if(e.type==='animationend')ops+='y\\x1f2\\x1fwidth\\x1f60px\\x1e';return ''},probe(){return JSON.stringify(seen)},drainActs(){return '[]'},timerWaitMs(){return '-1'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}";
        let mut chrome = VlineApp::from_source(source, None, None);
        chrome.tree_mut().styles = crate::vline::cssrules::StyleSet::new("", "",
            "@grow\t0\twidth\t20px\n@grow\t10000\twidth\t40px\n", "");
        chrome.tree_mut().replay(&crate::vline::parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fposition\x1fabsolute\x1ey\x1f2\x1fwidth\x1f20px\x1ey\x1f2\x1fheight\x1f20px\x1ey\x1f2\x1fanimation\x1fgrow 100ms linear"));
        app.chrome = Some(chrome);
        let start = Instant::now();
        for (ms, width) in [(0, 20.0), (50, 30.0), (100, 60.0), (140, 60.0)] {
            app.compose_at(false, Some(start + std::time::Duration::from_millis(ms)));
            let layout = app.chrome_layout.as_ref().unwrap();
            let dpi = app.scale.dpi.max(0.25);
            assert_eq!(layout.rects[&2].w, width * dpi, "product keyframes elapsed={ms}");
        }
        let seen: Vec<serde_json::Value> = serde_json::from_str(&app.chrome.as_ref().unwrap().call_str_ret("probe")).unwrap();
        assert_eq!(seen.iter().map(|e| (e["id"].as_u64(), e["type"].as_str().unwrap())).collect::<Vec<_>>(),
            [(Some(2), "animationstart"), (Some(2), "animationend")]);
        assert_eq!(app.chrome.as_ref().unwrap().css_deadline(), None);
    }).unwrap().join().unwrap();
}

#[test]
fn product_mouse_uses_presented_animation_geometry_for_chrome_and_overlay() {
    std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
        for overlay in [false, true] {
            let source = "let clicks=[];globalThis.VLINE={mount(){return ''},take(){return ''},tap(id){clicks.push(id);return 1},probe(){return JSON.stringify(clicks)},drainActs(){return '[]'},timerWaitMs(){return '-1'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}";
            let make_layer = || {
                let mut layer = VlineApp::from_source(source, None, None);
                layer.tree_mut().replay(&crate::vline::parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ep\x1f2\x1fonClick\x1f1\x1ey\x1f2\x1fposition\x1fabsolute\x1ey\x1f2\x1fleft\x1f20px\x1ey\x1f2\x1ftop\x1f20px\x1ey\x1f2\x1fwidth\x1f60px\x1ey\x1f2\x1fheight\x1f20px\x1ey\x1f2\x1ftransition\x1fwidth 100ms linear"));
                layer
            };
            let mut app = AppShell::new(None).with_store(AppStore::in_memory());
            app.renderer = Some(Renderer::new_offscreen(200, 100));
            app.font = Some(FontSystem::new()); app.swash = Some(SwashCache::new());
            app.chrome = Some(make_layer());
            if overlay { app.overlay = Some(Overlay::Menu { app: make_layer() }); }
            let start = Instant::now();
            app.compose_at(false, Some(start));
            let layer = if overlay { match app.overlay.as_mut().unwrap() { Overlay::Menu { app } => app, _ => unreachable!() } }
                else { app.chrome.as_mut().unwrap() };
            layer.tree_mut().replay(&crate::vline::parse_ops("y\x1f2\x1fwidth\x1f20px"));
            app.compose_at(false, Some(start));
            app.compose_at(false, Some(start + std::time::Duration::from_millis(50)));
            app.mouse = [55.0, 30.0];
            app.on_mouse(ElementState::Pressed);
            let layer = if overlay { app.overlay.as_ref().unwrap().app() } else { app.chrome.as_ref().unwrap() };
            assert_eq!(layer.call_str_ret("probe"), "[2]", "visible 40px box, not target 20px box; overlay={overlay}");
        }
    }).unwrap().join().unwrap();
}

#[test]
fn product_outside_pointer_routes_physical_events_to_the_chrome_root() {
    let source = "let seen=[];globalThis.VLINE={mount(){return ''},take(){return ''},outsidePointer(id,payload){seen.push([id,JSON.parse(payload)]);return 1},probe(){return JSON.stringify(seen)},drainActs(){return '[]'},diag(){return '{\\\"error\\\":\\\"\\\",\\\"warn\\\":\\\"\\\"}'},unmount(){return ''}}";
    let mut app = AppShell::new(None).with_store(AppStore::in_memory());
    let mut chrome = VlineApp::from_source(source, None, None);
    chrome.tree_mut().replay(&crate::vline::parse_ops("c\x1f1\x1fROOT"));
    app.chrome = Some(chrome);
    app.mouse = [12.0, 24.0];
    app.mouse_inside = false;
    assert!(app.dispatch_outside_pointer("vline-outside-down"));
    assert_eq!(app.chrome.as_ref().unwrap().call_str_ret("probe"), "[[1,{\"type\":\"vline-outside-down\",\"x\":12,\"y\":24}]]");
}

#[test]
fn product_mouse_rejects_a_detached_or_disabled_live_target_in_a_retained_snapshot() {
    for remove in [false, true] {
        let source = "let clicks=[];globalThis.VLINE={mount(){return ''},take(){return ''},tap(id){clicks.push(id);return 1},probe(){return JSON.stringify(clicks)},drainActs(){return '[]'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}";
        let mut app = AppShell::new(None).with_store(AppStore::in_memory());
        let mut chrome = VlineApp::from_source(source, None, None);
        chrome.tree_mut().replay(&crate::vline::parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1fbutton\x1ei\x1f2\x1f1\x1f-\x1ep\x1f2\x1fonClick\x1f1\x1ey\x1f2\x1fwidth\x1f60px\x1ey\x1f2\x1fheight\x1f20px"));
        let mut tree = chrome.tree().clone();
        tree.resolve_native_styles(ThemeKind::Light, 200.0, 100.0);
        app.chrome_layout = VLayout::build(&tree, 200.0, 100.0);
        app.chrome_hit_tree = Some(tree);
        if remove { chrome.tree_mut().replay(&crate::vline::parse_ops("r\x1f2")); }
        else { chrome.tree_mut().replay(&crate::vline::parse_ops("p\x1f2\x1fdisabled\x1ftrue")); }
        app.chrome = Some(chrome); app.mouse = [10.0, 10.0];
        app.on_mouse(ElementState::Pressed);
        assert_eq!(app.chrome.as_ref().unwrap().call_str_ret("probe"), "[]");
    }
}

#[test]
fn product_shell_hidden_state_pauses_chrome_and_overlay_css_together() {
    let mut app = AppShell::new(None).with_store(AppStore::in_memory());
    let source = "globalThis.VLINE={mount(){return ''},take(){return ''},timerWaitMs(){return '-1'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}";
    app.chrome = Some(VlineApp::from_source(source, None, None));
    app.overlay = Some(Overlay::Menu { app: VlineApp::from_source(source, None, None) });
    let start = Instant::now();
    let overlay = match app.overlay.as_mut().unwrap() { Overlay::Menu { app } => app, _ => unreachable!() };
    for layer in [app.chrome.as_mut().unwrap(), overlay] {
        layer.tree_mut().replay(&crate::vline::parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fopacity\x1f0\x1ey\x1f2\x1ftransition\x1fopacity 100ms linear"));
        let mut tree = layer.tree().clone();
        layer.resolve_frame_styles(&mut tree, ThemeKind::Light, 200.0, 100.0, 1.0, &Default::default(), Default::default(), Some(start));
        layer.tree_mut().replay(&crate::vline::parse_ops("y\x1f2\x1fopacity\x1f1"));
        let mut tree = layer.tree().clone();
        layer.resolve_frame_styles(&mut tree, ThemeKind::Light, 200.0, 100.0, 1.0, &Default::default(), Default::default(), Some(start));
        assert!(layer.css_deadline().is_some());
    }
    app.set_animation_visible(false, start + std::time::Duration::from_millis(25));
    assert_eq!(app.chrome.as_ref().unwrap().css_deadline(), None);
    assert_eq!(app.overlay.as_ref().unwrap().app().css_deadline(), None);
    let resumed = start + std::time::Duration::from_secs(60);
    app.set_animation_visible(true, resumed);
    let overlay = match app.overlay.as_mut().unwrap() { Overlay::Menu { app } => app, _ => unreachable!() };
    for layer in [app.chrome.as_mut().unwrap(), overlay] {
        let mut tree = layer.tree().clone();
        layer.resolve_frame_styles(&mut tree, ThemeKind::Light, 200.0, 100.0, 1.0, &Default::default(), Default::default(), Some(resumed));
        assert_eq!(tree.get(2).unwrap().style.opacity, Some(0.25));
    }
}

#[test]
fn product_shell_css_transition_reaches_composed_geometry_and_existing_timer_channel() {
    std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
        let mut app = AppShell::new(None).with_store(AppStore::in_memory());
        app.renderer = Some(Renderer::new_offscreen(120, 80));
        app.font = Some(FontSystem::new()); app.swash = Some(SwashCache::new());
        let mut chrome = VlineApp::from_source("let ops='',seen=[];globalThis.VLINE={mount(){return ''},take(){const value=ops;ops='';return value},transitionEvent(raw){const e=JSON.parse(raw);seen.push(e);if(e.type==='transitionend'&&e.propertyName==='width')ops+='y\\x1f2\\x1fheight\\x1f30px\\x1e';return ''},probe(){return JSON.stringify(seen)},timerWaitMs(){return '-1'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}", None, None);
        chrome.tree_mut().replay(&crate::vline::parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fposition\x1fabsolute\x1ey\x1f2\x1fwidth\x1f20px\x1ey\x1f2\x1fheight\x1f20px\x1ey\x1f2\x1ftransition\x1fwidth 100ms linear"));
        app.chrome = Some(chrome);
        let (send, receive) = std::sync::mpsc::channel();
        app.timer_tx = Some(send);
        let start = Instant::now();
        app.compose_at(false, Some(start));
        app.chrome.as_mut().unwrap().tree_mut().replay(&crate::vline::parse_ops("y\x1f2\x1fwidth\x1f60px"));
        for (ms, width, height) in [(0, 20.0, 20.0), (50, 40.0, 20.0), (100, 60.0, 30.0)] {
            app.compose_at(false, Some(start + std::time::Duration::from_millis(ms)));
            let layout = app.chrome_layout.as_ref().unwrap();
            let dpi = app.scale.dpi.max(0.25);
            assert_eq!([layout.rects[&2].w, layout.rects[&2].h], [width * dpi, height * dpi], "product shell elapsed={ms}");
            let notifications = receive.try_iter().collect::<Vec<_>>();
            assert_eq!(!notifications.is_empty(), ms < 100, "CSS must use the timer channel only while running: {notifications:?}");
        }
        assert_eq!(app.chrome.as_ref().unwrap().css_deadline(), None);
    }).unwrap().join().unwrap();
}

#[test]
fn focused_input_removed_by_a_transition_callback_is_cleared_in_the_same_composed_frame() {
    std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
        let mut app = AppShell::new(None).with_store(AppStore::in_memory());
        app.renderer = Some(Renderer::new_offscreen(200, 100));
        app.font = Some(FontSystem::new()); app.swash = Some(SwashCache::new());
        let source = "let ops='';globalThis.VLINE={mount(){return ''},take(){const value=ops;ops='';return value},transitionEvent(raw){if(JSON.parse(raw).type==='transitionend')ops+='r\\x1f2\\x1e';return ''},timerWaitMs(){return '-1'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}";
        let mut chrome = VlineApp::from_source(source, None, None);
        chrome.tree_mut().replay(&crate::vline::parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1finput\x1ei\x1f2\x1f1\x1f-\x1ep\x1f2\x1f__inputValue\x1ftext\x1ey\x1f2\x1fwidth\x1f20px\x1ey\x1f2\x1fheight\x1f20px\x1ey\x1f2\x1ftransition\x1fwidth 100ms linear"));
        app.chrome = Some(chrome);
        app.form = Some(FormState { id: 2, input: crate::input::TextInput::new("text".into()) });
        app.focus = Some(2);
        app.preedit = "composition".into();
        app.preedit_cursor = Some(1);
        let start = Instant::now();
        app.compose_at(false, Some(start));
        app.chrome.as_mut().unwrap().tree_mut().replay(&crate::vline::parse_ops("y\x1f2\x1fwidth\x1f60px"));
        app.compose_at(false, Some(start));
        assert!(app.form.is_some(), "focus must remain during the leave phase");
        app.compose_at(false, Some(start + std::time::Duration::from_millis(100)));
        assert!(app.chrome.as_ref().unwrap().tree().get(2).is_none());
        assert!(app.form.is_none(), "callback removed the owner before this frame was painted");
        assert_eq!(app.focus, None);
        assert!(app.preedit.is_empty());
        assert_eq!(app.preedit_cursor, None);
        assert!(!app.chrome_layout.as_ref().unwrap().rects.contains_key(&2));
    }).unwrap().join().unwrap();
}

#[test]
fn product_form_caret_uses_multiline_presentation_geometry() {
    let mut app = AppShell::new(None);
    let mut tree = crate::vline::Tree::product();
    tree.replay(&crate::vline::parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1ftextarea\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fwidth\x1f180px\x1ey\x1f2\x1fheight\x1f80px\x1ey\x1f2\x1ffont-size\x1f16px\x1ey\x1f2\x1fline-height\x1f20px"));
    let mut font = cosmic_text::FontSystem::new();
    let layout = crate::vline::VLayout::build_with_font(&tree, 300.0, 120.0, Some(&mut font)).unwrap();
    app.chrome_hit_tree = Some(tree);
    app.chrome_layout = Some(layout);
    app.font = Some(font);
    app.form = Some(FormState { id: 2, input: crate::input::TextInput::new("ab\ncd".into()) });
    let rect = app.form_caret_rect().unwrap();
    assert!((rect[1] - 20.0).abs() < 0.1, "product IME caret must follow row two: {rect:?}");
}

#[test]
fn product_form_caret_maps_through_the_same_affine_as_paint() {
    for dpi in [1.0,1.5,2.0] {
        let mut app=AppShell::new(None);
        let mut tree=crate::vline::Tree::product();
        tree.replay(&crate::vline::parse_ops(concat!(
            "c\x1f1\x1fROOT\x1ec\x1f2\x1ftextarea\x1ei\x1f2\x1f1\x1f-\x1e",
            "y\x1f2\x1fposition\x1fabsolute\x1ey\x1f2\x1fleft\x1f100px\x1ey\x1f2\x1ftop\x1f40px\x1ey\x1f2\x1fwidth\x1f180px\x1ey\x1f2\x1fheight\x1f80px\x1ey\x1f2\x1ffont-size\x1f16px\x1ey\x1f2\x1fline-height\x1f20px\x1ey\x1f2\x1ftransform\x1frotate(90deg)\x1ey\x1f2\x1ftransform-origin\x1f0 0"
        )));
        tree.resolve_native_styles_scaled(crate::vline::sheet::ThemeKind::Light,400.0,300.0,dpi);
        let mut font=cosmic_text::FontSystem::new();
        let layout=crate::vline::VLayout::build_with_font(&tree,400.0*dpi,300.0*dpi,Some(&mut font)).unwrap();
        let content=layout.content_rect(2).unwrap();
        let mut input=crate::input::TextInput::new("ab\ncd".into());
        input.select(3,3);
        app.chrome_hit_tree=Some(tree); app.chrome_layout=Some(layout); app.font=Some(font);
        app.form=Some(FormState {id:2,input});
        let rect=app.form_caret_rect().unwrap();
        let expected=[100.0*dpi-(content.y-40.0*dpi)-40.0*dpi,40.0*dpi+(content.x-100.0*dpi),20.0*dpi,2.0];
        assert!(rect.iter().zip(expected).all(|(a,b)|(a-b).abs()<0.02),"rotated IME caret dpi={dpi} actual={rect:?} expected={expected:?}");
    }
}

#[test]
fn product_form_caret_preserves_the_input_viewport() {
    let mut app = AppShell::new(None);
    let mut tree = crate::vline::Tree::product();
    tree.replay(&crate::vline::parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1ftextarea\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fwidth\x1f180px\x1ey\x1f2\x1fheight\x1f40px\x1ey\x1f2\x1ffont-size\x1f16px\x1ey\x1f2\x1fline-height\x1f20px"));
    let mut font = cosmic_text::FontSystem::new();
    let layout = crate::vline::VLayout::build_with_font(&tree, 300.0, 120.0, Some(&mut font)).unwrap();
    let mut input = crate::input::TextInput::new("ab\ncd\nef".into());
    let mut geometry = crate::input::TextGeometry::new(&mut font, input.text(), [0.0, 0.0, 180.0, 40.0], 16.0, 20.0, false, &[], true, None);
    input.reveal(&mut geometry, &input.presentation());
    input.select(3, 3);
    app.chrome_hit_tree = Some(tree);
    app.chrome_layout = Some(layout);
    app.font = Some(font);
    app.form = Some(FormState { id: 2, input });
    let rect = app.form_caret_rect().unwrap();
    assert!((rect[1] - 0.0).abs() < 0.1, "product IME must consume the same retained viewport as paint: {rect:?}");
}

use super::*;

fn log_bundle() -> PathBuf {
    static BUNDLE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    BUNDLE.get_or_init(|| {
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = crate::paths::target_dir().join("tmp").join(format!("native-log-bundle-{}-{stamp}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let bundle = root.join("app.cjs");
        let output = std::process::Command::new("node")
            .arg(crate::paths::workspace_root().join("packages/crabpad-sdk/tests/crabpad/helpers/log-view-bundle.cjs"))
            .arg(&bundle).env("CRABPAD_TEST_TMP", crate::paths::target_dir().join("tmp"))
            .current_dir(crate::paths::workspace_root()).output().expect("Node 日志夹具编译器必须可用");
        assert!(output.status.success(), "日志夹具编译失败：{}", String::from_utf8_lossy(&output.stderr));
        assert!(bundle.is_file(), "日志夹具编译器必须产出真实 bundle");
        bundle
    }).clone()
}

#[test]
fn log_window_bridge_keeps_native_editor_rope_unchanged() {
    let root = r4_root("log-window");
    let a = root.join("a.log");
    let b = root.join("b.log.1");
    std::fs::write(&a, "a1\na2\n").unwrap();
    std::fs::write(&b, "b1\nb2\n").unwrap();
    let mut app = r4_app(&root);
    app.new_tab();
    app.tabs[0].surface.replace_all("editor draft");
    app.tabs[0].large_total_lines = Some(1000);
    let payload = json!({"t":"readLines", "path":a, "startLine":2, "count":2,
        "log":{"viewId":1, "requestId":1, "paths":[a,b], "action":"window"}});
    let reply = bridge_cmd(&mut app, &payload.to_string()).unwrap();
    let value: serde_json::Value = serde_json::from_str(&reply).unwrap();
    assert_eq!(value["log"]["rows"][0]["text"], "a2");
    assert_eq!(value["log"]["rows"][1]["text"], "b1");
    assert!(!apply_lines_read(&mut app.tabs, &reply), "虚拟日志窗口不得写回编辑器窗口");
    assert_eq!(app.tabs[0].surface.text(), "editor draft");
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn log_search_errors_and_cancel_scope_do_not_affect_regular_search() {
    let root = r4_root("log-search");
    let path = root.join("app.log");
    std::fs::write(&path, "[ERROR] id=1\n[INFO] ok\n").unwrap();
    let mut app = r4_app(&root);
    let payload = json!({"t":"searchInFiles", "pattern":"ERROR", "caseSensitive":false,
        "log":{"viewId":1, "requestId":2, "paths":[path]}});
    let replies = bridge_cmds(&mut app, &payload.to_string());
    let result: serde_json::Value = serde_json::from_str(replies.last().unwrap()).unwrap();
    assert_eq!(result["log"]["rows"][0]["line"], 1);
    assert_eq!(result["log"]["done"], true);
    {
        let _guard = BG_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let before = SEARCH_SEQ.load(std::sync::atomic::Ordering::Acquire);
        app.bridge_command(r#"{"t":"searchCancel","scope":"logs","previewId":2}"#);
        assert_eq!(SEARCH_SEQ.load(std::sync::atomic::Ordering::Acquire), before);
    }
    let mut invalid = payload;
    invalid["log"]["regularExpression"] = json!(true);
    invalid["pattern"] = json!("[");
    let reply = bridge_cmd(&mut app, &invalid.to_string()).unwrap();
    let value: serde_json::Value = serde_json::from_str(&reply).unwrap();
    assert!(value["log"]["error"].as_str().unwrap().contains("正则"));
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn windows_log_file_identity_detects_a_replacement_at_the_same_path() {
    let root = r4_root("log-identity");
    let path = root.join("app.log");
    std::fs::write(&path, "old\n").unwrap();
    let (file, before) = appio::open_log_file(&path).unwrap();
    drop(file);
    std::fs::rename(&path, root.join("app.log.1")).unwrap();
    std::fs::write(&path, "new\n").unwrap();
    let (file, after) = appio::open_log_file(&path).unwrap();
    assert_ne!(before, after, "同一路径同一长度的新文件不能冒充追加");
    drop(file);
    std::fs::remove_dir_all(root).unwrap();
}

fn log_frame(app: &mut AppShell, font: &mut FontSystem, x: &mut HashMap<u32, f32>, y: &mut HashMap<u32, f32>, ranges: &mut HashMap<u32, ScrollRange>) -> (Tree, VLayout) {
    for _ in 0..4 { app.pump_bridge(); app.chrome.as_mut().unwrap().sync(); }
    let mut frame = settle_component_frame(app.chrome.as_mut().unwrap(), font, ThemeKind::Light, (1080.0, 720.0), 1.0,
        &HashMap::new(), Default::default(), None, x, y, ranges).unwrap();
    // 先反馈真实布局，再驱动下一帧 rAF；不放开被宿主接管的 interval。
    for _ in 0..2 {
        let chrome = app.chrome.as_mut().unwrap();
        chrome.host().ctx.with(|ctx| ctx.eval::<(), _>("globalThis.__vlineAdvanceTimers(16)")).unwrap();
        chrome.sync();
        frame = settle_component_frame(chrome, font, ThemeKind::Light, (1080.0, 720.0), 1.0,
            &HashMap::new(), Default::default(), None, x, y, ranges).unwrap();
    }
    frame
}

fn open_log_view(root: &Path, path: &Path) -> Box<AppShell> {
    let mut app = r4_app(root);
    app.new_tab();
    let mut chrome = VlineApp::new_scene(&log_bundle(), None, Some(r#"{"scale":1}"#));
    chrome.install_asset_reader(app.plugins_rc().clone());
    app.chrome = Some(chrome);
    for _ in 0..6 { app.pump_bridge(); app.chrome.as_mut().unwrap().sync(); }
    app.open_path(path).unwrap();
    let opened = app.file_opened_message().unwrap();
    app.chrome.as_mut().unwrap().push_host(&opened);
    for _ in 0..4 { app.pump_bridge(); app.chrome.as_mut().unwrap().sync(); }
    app.chrome.as_mut().unwrap().call_str_ret_arg("probeUi", "togglePreview");
    app
}

#[test]
fn real_quickjs_log_wrap_switch_changes_overflow_and_shaped_text() {
    let _guard = BG_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let root = r4_root("log-wrap");
    let path = root.join("app.log");
    let ascii = format!("{}END", "abc012".repeat(90));
    let cjk = format!("{}末尾", "中文日志".repeat(90));
    std::fs::write(&path, format!("{ascii}\n{cjk}\n")).unwrap();
    let mut app = open_log_view(&root, &path);
    let mut font = FontSystem::new();
    let (mut x, mut y, mut ranges) = (HashMap::new(), HashMap::new(), HashMap::new());
    let chrome = app.chrome.as_mut().unwrap();
    chrome.push_host(r#"{"t":"settingsLoaded","editor":{"wordWrap":false}}"#);
    let (tree, layout) = log_frame(&mut app, &mut font, &mut x, &mut y, &mut ranges);
    let body = tree.find_by_class("log-rows").unwrap();
    let port = layout.visual_rect(body).unwrap();
    let range = layout.horizontal_scroll_range(body).unwrap();
    assert!(range.content_h > range.client_h + 400.0,
        "原生确认的长行宽度必须超过视口：range={range:?} style={:?}", tree.get(body).unwrap().style.grid_template_columns);
    app.mouse = [port.x + 24.0, port.y + 12.0];
    let hit = layout.hit_test_deep(&tree, app.mouse[0], app.mouse[1]);
    assert!(hit.is_some_and(|hit| tree.ancestors_inclusive(hit).contains(&body)), "滚轮测试必须命中日志视口：hit={hit:?} port={port:?}");
    app.chrome_hit_tree = Some(tree);
    app.chrome_layout = Some(layout);
    assert!(app.wheel_delta(MouseScrollDelta::PixelDelta(winit::dpi::PhysicalPosition::new(-32.0, 0.0))));
    let shift_start = app.chrome_scroll_x[&body];
    assert!((shift_start - 32.0).abs() <= 1.0, "触控板位移不能落到纵轴");
    app.modifiers = winit::keyboard::ModifiersState::SHIFT;
    assert!(app.wheel_delta(MouseScrollDelta::LineDelta(0.0, -1.0)));
    assert!(app.chrome_scroll_x[&body] > shift_start, "Shift+滚轮必须移动横轴");
    assert_eq!(app.chrome_scroll.get(&body).copied().unwrap_or(0.0), 0.0);
    app.modifiers = ModifiersState::empty();
    let scrollbar = app.chrome_hit_tree.as_ref().unwrap().find_by_class("log-horizontal").expect("原生布局必须反馈横向溢出");
    let slider = app.chrome_layout.as_ref().unwrap().visual_rect(scrollbar).unwrap();
    app.mouse = [slider.x + 10.0, slider.y + slider.h / 2.0];
    app.on_mouse_button(ElementState::Pressed, MouseButton::Left);
    app.mouse[0] = slider.x + slider.w - 1.0;
    app.on_mouse_button(ElementState::Released, MouseButton::Left);
    let (tree, layout) = log_frame(&mut app, &mut font, &mut x, &mut y, &mut ranges);
    let viewport = layout.visual_rect(body).unwrap();
    assert!((x[&body] - (range.content_h - range.client_h)).abs() <= 1.0,
        "拖动实际滑块应滚到最右侧：offset={} range={range:?}", x[&body]);
    let end = [&ascii, &cjk].into_iter().map(|line| {
        let id = tree.find_by_text(line).unwrap();
        crate::vline::paint::static_text_geometry(&tree, &layout, id, &mut font).unwrap().point(line.len())
    }).max_by(|a, b| a[0].total_cmp(&b[0])).unwrap();
    assert!(end[0] > viewport.x && end[0] <= viewport.x + viewport.w + 1.0,
        "拉到右端必须看得到长行末尾：point={end:?} viewport={viewport:?}");

    // 和「视图 → 自动换行」使用同一个设置动作。
    app.modifiers = winit::keyboard::ModifiersState::ALT;
    app.route_window_key(ElementState::Pressed, &Key::Character("z".into()),
        &winit::keyboard::PhysicalKey::Code(winit::keyboard::KeyCode::KeyZ), |_| panic!("日志按键不能发给编辑器"));
    let (tree, layout) = log_frame(&mut app, &mut font, &mut x, &mut y, &mut ranges);
    assert_eq!(x.get(&body).copied().unwrap_or_default(), 0.0, "开启换行应清除横向偏移");
    for original in [&ascii, &cjk] {
        let text_id = tree.find_by_text(original).unwrap();
        let text = crate::vline::paint::static_text_geometry(&tree, &layout, text_id, &mut font).unwrap();
        assert!(text.point(original.len())[1] > text.point(0)[1], "长词和 CJK 都应在视口内软折行");
        assert_eq!(text.text(), original, "软折行不能改变逻辑行内容");
    }
    drop(app);
    drain_bg_outbox();
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn real_quickjs_log_drag_copies_only_the_selected_source_text() {
    let _guard = BG_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let root = r4_root("log-selection");
    let path = root.join("app.log");
    let first = "prefix 日志😀\t body";
    let last = "  末尾 suffix";
    let original = format!("{first}\n\n{last}\n");
    std::fs::write(&path, &original).unwrap();
    let mut app = open_log_view(&root, &path);
    let mut font = FontSystem::new();
    let (tree, layout) = log_frame(&mut app, &mut font, &mut HashMap::new(), &mut HashMap::new(), &mut HashMap::new());
    let point = |font: &mut FontSystem, line: &str, byte: usize| {
        let id = tree.find_by_text(line).unwrap();
        let geometry = crate::vline::paint::static_text_geometry(&tree, &layout, id, font).unwrap();
        let [x, y] = geometry.point(byte);
        [x + 0.2, y + 2.0]
    };
    let start = point(&mut font, first, "prefix ".len());
    let end = point(&mut font, last, "  末尾".len());
    app.font = Some(font);
    app.chrome_hit_tree = Some(tree);
    app.chrome_layout = Some(layout);
    app.mouse = start;
    app.on_mouse_button(ElementState::Pressed, MouseButton::Left);
    app.mouse = end;
    app.on_mouse_button(ElementState::Released, MouseButton::Left);
    use winit::keyboard::{KeyCode, PhysicalKey};
    app.modifiers = ModifiersState::CONTROL;
    let mut copied = String::new();
    app.route_window_key_with_clipboard(ElementState::Pressed, &Key::Character("c".into()), &PhysicalKey::Code(KeyCode::KeyC),
        |_| panic!("日志 Ctrl+C 不能落入隐藏编辑器"), || panic!("复制不能读取剪贴板"), |text| copied.push_str(text));
    assert_eq!(copied, "日志😀\t body\n\n  末尾", "Ctrl+C 只复制日志正文选区");
    app.route_window_key_with_clipboard(ElementState::Pressed, &Key::Character("v".into()), &PhysicalKey::Code(KeyCode::KeyV),
        |_| panic!("日志 Ctrl+V 不能落入隐藏编辑器"), || panic!("只读正文不能读取粘贴内容"), |_| panic!("不应写剪贴板"));
    app.modifiers = ModifiersState::empty();
    let mut tree = app.chrome_hit_tree.as_ref().unwrap().clone();
    app.log_selection.as_ref().unwrap().present(&mut tree);
    let painted = vpaint(&tree, app.chrome_layout.as_ref().unwrap(), app.font.as_mut().unwrap());
    let highlights = painted.quads.iter().filter(|quad| quad.color == [0.16, 0.38, 0.95, 0.4]).count();
    assert!(highlights >= 2, "跨行选区必须实际画出字形背景");
    assert!(!app.run_editor_action_with_clipboard("editor.action.clipboardPasteAction", || Some("OVERWRITE".into()), |_| true));
    assert_eq!(app.tabs[app.active].surface.text(), original);
    app.route_window_key(ElementState::Pressed, &Key::Named(NamedKey::Home),
        &winit::keyboard::PhysicalKey::Code(winit::keyboard::KeyCode::Home), |_| panic!("日志 Home 不能发给编辑器"));
    let mut font = app.font.take().unwrap();
    log_frame(&mut app, &mut font, &mut HashMap::new(), &mut HashMap::new(), &mut HashMap::new());
    assert!(!app.run_editor_action_with_clipboard("editor.action.clipboardCopyAction", || None, |_| panic!("换窗后不能复制旧选区")));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
    drop(app);
    drain_bg_outbox();
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn real_quickjs_log_search_field_selects_its_own_text() {
    use winit::keyboard::{KeyCode, PhysicalKey};
    let _guard = BG_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let root = r4_root("log-search-selection");
    let path = root.join("app.log");
    std::fs::write(&path, "read-only\n").unwrap();
    let mut app = open_log_view(&root, &path);
    let mut font = FontSystem::new();
    let (tree, _) = log_frame(&mut app, &mut font, &mut HashMap::new(), &mut HashMap::new(), &mut HashMap::new());
    let search = tree.find_by_class("log-search-input").unwrap();
    app.activate_form_focus(search);
    assert!(app.form_insert("filter this"));
    app.commit_form_text();
    app.modifiers = ModifiersState::CONTROL;
    app.route_window_key(ElementState::Pressed, &Key::Character("a".into()), &PhysicalKey::Code(KeyCode::KeyA), |_| {});
    assert_eq!(app.form.as_ref().unwrap().input.selected_text(), "filter this", "日志查找框应选中自己的文字");
    let mut copied = String::new();
    app.route_window_key_with_clipboard(ElementState::Pressed, &Key::Character("c".into()), &PhysicalKey::Code(KeyCode::KeyC),
        |_| panic!("查找框复制不能落入编辑器"), || None, |text| copied.push_str(text));
    assert_eq!(copied, "filter this");
    app.route_window_key_with_clipboard(ElementState::Pressed, &Key::Character("v".into()), &PhysicalKey::Code(KeyCode::KeyV),
        |_| panic!("查找框粘贴不能落入编辑器"), || Some("新条件\r\n".into()), |_| panic!("粘贴不写剪贴板"));
    assert_eq!(app.form.as_ref().unwrap().input.text(), "新条件");
    assert_eq!(app.chrome.as_ref().unwrap().tree().get(search).unwrap().prop("__inputValue"), Some("新条件"));
    assert_eq!(app.tabs[app.active].surface.text(), "read-only\n");
    drop(app);
    drain_bg_outbox();
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn real_quickjs_log_navigation_reaches_the_new_end_and_keeps_page_boundaries_stable() {
    use std::io::Write;
    let _guard = BG_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let root = r4_root("log-navigation");
    let path = root.join("app.log");
    std::fs::write(&path, "line-1\nline-2\n").unwrap();
    let mut app = r4_app(&root);
    app.new_tab();
    let mut chrome = VlineApp::new_scene(&log_bundle(), None, Some(r#"{"scale":1}"#));
    chrome.install_asset_reader(app.plugins_rc().clone());
    app.chrome = Some(chrome);
    for _ in 0..6 { app.pump_bridge(); app.chrome.as_mut().unwrap().sync(); }
    app.open_path(&path).unwrap();
    let opened = app.file_opened_message().unwrap();
    app.chrome.as_mut().unwrap().push_host(&opened);
    for _ in 0..4 { app.pump_bridge(); app.chrome.as_mut().unwrap().sync(); }
    app.chrome.as_mut().unwrap().call_str_ret_arg("probeUi", "togglePreview");
    let mut font = FontSystem::new();
    let (mut x, mut y, mut ranges) = (HashMap::new(), HashMap::new(), HashMap::new());
    log_frame(&mut app, &mut font, &mut x, &mut y, &mut ranges);
    let more = (3..=1002).map(|line| format!("line-{line}\n")).collect::<String>();
    std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(more.as_bytes()).unwrap();
    app.route_window_key(ElementState::Pressed, &Key::Named(NamedKey::End),
        &winit::keyboard::PhysicalKey::Code(winit::keyboard::KeyCode::End), |_| panic!("日志 End 不得进入原生编辑器"));
    let (tree, _) = log_frame(&mut app, &mut font, &mut x, &mut y, &mut ranges);
    assert!(tree.find_by_text("line-1002").is_some(), "End 必须触发 Rust 读取新追加的真正末行");
    let rows = tree.find_by_class("log-rows").unwrap();
    let range = ranges.get(&rows).expect("500 行日志必须形成可滚动的窗口");
    let max = (range.content_h - range.client_h).max(0.0);
    assert!(max > 1000.0);
    let offset = y.get(&rows).copied().unwrap_or(0.0);
    assert!((offset - max).abs() <= 1.0, "到底必须使用新内容高度：offset={offset} max={max}");
    app.route_window_key(ElementState::Pressed, &Key::Named(NamedKey::PageDown),
        &winit::keyboard::PhysicalKey::Code(winit::keyboard::KeyCode::PageDown), |_| panic!("日志 PageDown 不得进入原生编辑器"));
    log_frame(&mut app, &mut font, &mut x, &mut y, &mut ranges);
    assert!((y.get(&rows).copied().unwrap_or(0.0) - max).abs() <= 1.0, "末尾再翻页不能跳回当前窗口开头");
    y.insert(rows, 0.0);
    log_frame(&mut app, &mut font, &mut x, &mut y, &mut ranges);
    app.route_window_key(ElementState::Pressed, &Key::Named(NamedKey::PageUp),
        &winit::keyboard::PhysicalKey::Code(winit::keyboard::KeyCode::PageUp), |_| panic!("日志 PageUp 不得进入原生编辑器"));
    let (tree, layout) = log_frame(&mut app, &mut font, &mut x, &mut y, &mut ranges);
    let viewport = layout.visual_rect(rows).unwrap();
    let boundary = layout.visual_rect(tree.find_by_text("line-503").unwrap()).unwrap();
    assert!(boundary.y >= viewport.y && boundary.y < viewport.y + viewport.h,
        "跨窗口翻页必须保留相邻原文，不能跳过数百行：row={boundary:?} viewport={viewport:?}");
    assert_eq!(app.tabs[app.active].surface.text(), "line-1\nline-2\n");
    drop(app);
    drain_bg_outbox();
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn real_quickjs_log_plugin_reads_rust_sources_and_owns_the_editor_viewport() {
    let _guard = BG_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let root = r4_root("log-quickjs");
    let path = root.join("app.log");
    std::fs::write(&path, "original log\nsecond line\n").unwrap();
    let bundle = log_bundle();
    let mut app = r4_app(&root);
    app.new_tab();
    let plugins = app.plugins_rc().clone();
    let mut chrome = VlineApp::new_scene(&bundle, None, Some(r#"{"scale":1}"#));
    chrome.install_asset_reader(plugins);
    app.chrome = Some(chrome);
    for _ in 0..6 { app.pump_bridge(); app.chrome.as_mut().unwrap().sync(); }
    app.open_path(&path).unwrap();
    let opened = app.file_opened_message().unwrap();
    app.chrome.as_mut().unwrap().push_host(&opened);
    for _ in 0..4 { app.pump_bridge(); app.chrome.as_mut().unwrap().sync(); }
    assert!(!app.log_view_active());
    let key = Key::Character("V".into());
    let physical = winit::keyboard::PhysicalKey::Code(winit::keyboard::KeyCode::KeyV);
    app.modifiers = winit::keyboard::ModifiersState::CONTROL;
    let mut native_called = false;
    app.route_window_key(ElementState::Pressed, &key, &physical, |_| native_called = true);
    assert!(native_called, "Ctrl+V 必须保留原生编辑器粘贴");
    assert!(!app.log_view_active());
    app.modifiers |= winit::keyboard::ModifiersState::SHIFT;
    app.route_window_key(ElementState::Pressed, &key, &physical, |_| panic!("Ctrl+Shift+V 不得走原生粘贴"));
    app.modifiers = Default::default();
    for _ in 0..6 { app.pump_bridge(); app.chrome.as_mut().unwrap().sync(); }
    let chrome = app.chrome.as_mut().unwrap();
    assert!(chrome.tree().find_by_class("log-viewer").is_some(), "真实插件必须建立独立日志视图");
    assert!(chrome.tree().find_by_text("second line").is_some(), "Rust 日志回包必须上真实 QuickJS 节点树");
    let mut font = FontSystem::new();
    let (tree, layout) = settle_component_frame(chrome, &mut font, ThemeKind::Light, (1080.0, 720.0), 1.0,
        &HashMap::new(), Default::default(), None, &mut HashMap::new(), &mut HashMap::new(), &mut HashMap::new()).unwrap();
    let viewer = tree.find_by_class("log-viewer").unwrap();
    let rect = layout.visual_rect(viewer).unwrap();
    assert!(rect.w > 500.0 && rect.h > 300.0, "日志视图必须有可用尺寸：{rect:?}");
    assert!(editor_rect_from(&tree, &layout, 1080, 720).is_none(), "隐藏的原生编辑层不能盖住日志视图");
    app.chrome.as_ref().unwrap().host().ctx.with(|ctx| ctx.eval::<(),_>(
        "globalThis.logKeyCodes = []; window.addEventListener('keydown', e => logKeyCodes.push(e.code));"
    )).unwrap();
    let mut native_called = false;
    app.route_window_key(ElementState::Pressed, &Key::Character("x".into()), &winit::keyboard::PhysicalKey::Code(winit::keyboard::KeyCode::KeyX), |_| native_called = true);
    assert!(!native_called, "日志视图的按键不得落入隐藏的原生编辑器");
    let code = app.chrome.as_ref().unwrap().host().ctx.with(|ctx| ctx.eval::<String,_>("JSON.stringify(logKeyCodes)")).unwrap();
    assert_eq!(code, r#"["KeyX"]"#, "日志视图键盘事件必须提供真实的浏览器 code，不能把快捷键变成裸字符");
    let save = app.bridge_command(&json!({"t":"fileSave", "path":path, "encoding":"UTF-8", "text":"stale"}).to_string());
    let BridgeOutcome::Reply(save) = save else { panic!("日志保存守卫应回可读错误") };
    assert_eq!(serde_json::from_str::<serde_json::Value>(&save).unwrap()["t"], "fileIOError",
        "日志查看期间不能把旧编辑快照写回正在追加的文件");
    let mut chooser_called = false;
    let save_as = app.save_as_with("stale", "UTF-8", Some(false), |_, _| {
        chooser_called = true;
        Ok(Some(root.join("copy.log")))
    });
    assert!(save_as.is_err(), "日志查看期间的另存为必须显式拒绝旧编辑快照");
    assert!(!chooser_called, "日志另存为守卫必须先于弹出文件对话框");
    assert!(!app.run_editor_action_with_clipboard("editor.action.clipboardPasteAction", || Some("stale".into()), |_| true),
        "编辑动作不得修改隐藏的原生编辑器");
    assert!(app.reinterpret_path(&path, "UTF-8").is_err(), "编码重读不得替换日志查看下的编辑快照");
    assert_eq!(app.tabs[app.active].surface.text(), "original log\nsecond line\n");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "original log\nsecond line\n");
    app.tabs[app.active].surface.replace_all("unsaved draft");
    app.dispatch("edit.undo");
    assert_eq!(app.tabs[app.active].surface.text(), "unsaved draft", "旧宿主编辑命令也不能绕过日志只读视图");
    drop(app);
    drain_bg_outbox();
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn real_quickjs_joint_log_search_locates_the_original_source_without_opening_editor_tabs() {
    let _guard = BG_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let root = r4_root("log-joint-search");
    let a = root.join("server-a").join("app.log");
    let b = root.join("server-b").join("app.log");
    std::fs::create_dir_all(a.parent().unwrap()).unwrap();
    std::fs::create_dir_all(b.parent().unwrap()).unwrap();
    std::fs::write(&a, "INFO source-a\n").unwrap();
    std::fs::write(&b, "INFO source-b\nERROR source-b\n").unwrap();
    let mut app = r4_app(&root);
    app.new_tab();
    let mut chrome = VlineApp::new_scene(&log_bundle(), None, Some(r#"{"scale":1}"#));
    chrome.install_asset_reader(app.plugins_rc().clone());
    app.chrome = Some(chrome);
    for _ in 0..6 { app.pump_bridge(); app.chrome.as_mut().unwrap().sync(); }
    app.open_path(&a).unwrap();
    let opened = app.file_opened_message().unwrap();
    app.chrome.as_mut().unwrap().push_host(&opened);
    for _ in 0..4 { app.pump_bridge(); app.chrome.as_mut().unwrap().sync(); }
    app.chrome.as_mut().unwrap().call_str_ret_arg("probeUi", "togglePreview");
    let mut font = FontSystem::new();
    let (mut x, mut y, mut ranges) = (HashMap::new(), HashMap::new(), HashMap::new());
    log_frame(&mut app, &mut font, &mut x, &mut y, &mut ranges);
    let chrome = app.chrome.as_mut().unwrap();
    let sources = chrome.tree().find_by_class("log-sources-toggle").unwrap();
    chrome.tap(sources, "click", 20.0, 20.0);
    let pick = chrome.tree().find_by_class("log-add-files").unwrap();
    chrome.tap(pick, "click", 20.0, 20.0);
    // 仅替代系统选择器的返回；后续分窗、搜索及来源定位都走真实 Rust 桥。
    let selected = chrome.take_outbound().into_iter().map(|raw| serde_json::from_str::<serde_json::Value>(&raw).unwrap())
        .find(|value| value["t"] == "fileOpen" && value["log"].is_object()).expect("添加来源必须请求系统选择器");
    chrome.push_host(&json!({"t":"linesRead", "path":"", "startLine":1, "count":0, "totalLines":0, "text":"",
        "log":{"viewId":selected["log"]["viewId"], "requestId":selected["log"]["requestId"],
            "sources":[{"path":b, "encoding":"UTF-8", "totalLines":0, "startLine":1, "modifiedMs":0}],
            "rows":[], "done":true}}).to_string());
    let (tree, _) = log_frame(&mut app, &mut font, &mut x, &mut y, &mut ranges);
    assert!(tree.find_by_text("ERROR source-b").is_some(), "跨目录来源必须由 Rust 读入虚拟窗口");
    let field = tree.find_by_class("log-search-input").unwrap();
    let chrome = app.chrome.as_mut().unwrap();
    assert_eq!(chrome.call_str_ret_arg("inputSet", &json!({"id":field, "text":"ERROR"}).to_string()), "ok");
    let search = chrome.tree().find_by_class("log-search-go").unwrap();
    chrome.tap(search, "click", 20.0, 20.0);
    let (tree, _) = log_frame(&mut app, &mut font, &mut x, &mut y, &mut ranges);
    assert!(tree.find_by_text("ERROR source-b").is_some(), "联合查找必须显示真实命中");
    assert!(tree.find_by_text("INFO source-a").is_none(), "结果模式不能冒充未筛选的原文窗口");
    let origin = tree.find_by_class("log-origin").unwrap();
    app.chrome.as_mut().unwrap().tap(origin, "click", 20.0, 20.0);
    let (tree, layout) = log_frame(&mut app, &mut font, &mut x, &mut y, &mut ranges);
    let focused = tree.find_by_class("log-row-focused").expect("点击命中必须定位原始来源行");
    assert_eq!(tree.get(focused).unwrap().prop("data-global-line"), Some("3"));
    let viewport = layout.visual_rect(tree.find_by_class("log-rows").unwrap()).unwrap();
    let rect = layout.visual_rect(focused).unwrap();
    assert!(rect.y >= viewport.y && rect.y < viewport.y + viewport.h, "来源定位必须上屏：row={rect:?} viewport={viewport:?}");
    assert_eq!(app.tabs.iter().filter(|tab| tab.path.is_some()).count(), 1, "联合查找不得给每个来源建立编辑器标签");
    assert_eq!(app.tabs[app.active].surface.text(), "INFO source-a\n");
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "INFO source-a\n");
    assert_eq!(std::fs::read_to_string(&b).unwrap(), "INFO source-b\nERROR source-b\n");
    drop(app);
    drain_bg_outbox();
    std::fs::remove_dir_all(root).unwrap();
}

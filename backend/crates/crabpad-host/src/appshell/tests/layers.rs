use super::*;

#[test]
fn menu_items_shapes() {
    for idx in 0..3 {
        let v = menu_items(idx);
        let arr = v.as_array().expect("array");
        assert!(!arr.is_empty());
        for it in arr {
            if it.get("sep").is_none() {
                assert!(it["action"].as_str().is_some_and(|s| !s.is_empty()));
                assert!(it["label"].as_str().is_some_and(|s| !s.is_empty()));
            }
        }
    }
}

#[test]
fn menu_model_matches_frontend_source() {
    let root = crate::paths::workspace_root();
    let menu_bar = std::fs::read_to_string(root.join("ui/src/components/MenuBar.vue"))
        .expect("读不到 ui/src/components/MenuBar.vue（前端菜单权威源）");
    let i18n = std::fs::read_to_string(root.join("ui/src/i18n.ts"))
        .expect("读不到 ui/src/i18n.ts（文案权威源）");
    fn next_i18n_key(src: &str, from: usize) -> Option<(usize, String)> {
        let rel = src[from..].find("t('")?;
        let start = from + rel + 3;
        let end = src[start..].find("')")? + start;
        Some((end + 2, src[start..end].to_string()))
    }
    fn zh_label(i18n: &str, key: &str) -> String {
        let pat = format!("'{key}': '");
        let at = i18n.find(&pat).unwrap_or_else(|| panic!("i18n.ts 缺键 `{key}`"));
        let start = at + pat.len();
        let end = i18n[start..].find('\'').unwrap_or_else(|| panic!("i18n.ts 键 `{key}` 值未闭合"));
        i18n[start..start + end].to_string()
    }
    let ids = ["file", "edit", "view", "run", "tools", "help"];
    let mut marks: Vec<usize> = Vec::new();
    for id in ids {
        let needle = format!("id: '{id}'");
        let at = menu_bar.find(&needle)
            .unwrap_or_else(|| panic!("MenuBar.vue 找不到菜单 `{id}`（期望 `id: '{id}'`）"));
        marks.push(at);
    }
    for w in marks.windows(2) {
        assert!(w[0] < w[1], "MenuBar.vue 菜单声明顺序与宿主对账表不一致: {marks:?}");
    }
    for (i, id) in ids.iter().enumerate() {
        let block_start = marks[i];
        let block_end = marks.get(i + 1).copied().unwrap_or(menu_bar.len());
        let block = &menu_bar[block_start..block_end];
        let (_, title_key) = next_i18n_key(block, 0)
            .unwrap_or_else(|| panic!("菜单 `{id}` 没有标题文案键"));
        let title = zh_label(&i18n, &title_key);
        assert_eq!(title, REAL_MENU_TITLES[i], "第 {} 个菜单标题与前端不符（键 {title_key}）", i + 1);
        let entries_at = block.find("entries: [")
            .unwrap_or_else(|| panic!("菜单 `{id}` 没有 entries 数组")) + block_start;
        let (_, first_key) = next_i18n_key(&menu_bar, entries_at)
            .unwrap_or_else(|| panic!("菜单 `{id}` 首项没有文案键"));
        let first = zh_label(&i18n, &first_key);
        assert_eq!(first, REAL_MENU_FIRST[i], "菜单 `{id}` 首项与前端不符（键 {first_key}）");
    }
}

#[test]
fn compose_layers_remaps_shadows_independently_of_quad_and_text_slots() {
    let layer = |x: f32| Painted {
        shadows: vec![crate::render::ShadowInstance {
            rect: [x, 0.0, 20.0, 20.0], color: [0.5; 4], caster: [x, 0.0, 10.0, 10.0],
            clip: [x, 0.0, 10.0, 10.0], params: [0.0, 0.0, 5.0, 0.0],
        }],
        quads: vec![QuadInstance::solid(x, 0.0, 10.0, 10.0, [1.0; 4])],
        order: vec![PaintOp::Shadow(0), PaintOp::Quad(0)],
        ..Painted::default()
    };
    let base = layer(1.0);
    let floats = layer(2.0);
    let overlay = layer(3.0);
    let hud = layer(4.0);
    let plan = crate::surface::FramePlan {
        lines: Vec::new(), gutter: Vec::new(),
        bg: vec![QuadInstance::solid(0.0, 0.0, 5.0, 5.0, [0.2; 4])],
        first_line: 1, total_lines: 1,
    };
    let (quads, shadows, texts, images, order) = compose_layers(
        &base, &floats, Some(&plan), Some(&overlay), Some([0.0, 30.0, 100.0, 100.0]), Some(&hud),
    );
    assert_eq!(shadows.iter().map(|s| s.rect[0]).collect::<Vec<_>>(), vec![1.0, 2.0, 3.0, 4.0]);
    assert_eq!(quads.len(), 5);
    assert!(texts.is_empty() && images.is_empty());
    assert_eq!(order, vec![
        SceneDraw::Shadow(0), SceneDraw::Quad(0),
        SceneDraw::Clip(Some([0.0, 30.0, 100.0, 100.0])), SceneDraw::Quad(1), SceneDraw::Clip(None),
        SceneDraw::Shadow(1), SceneDraw::Quad(2), SceneDraw::Shadow(2), SceneDraw::Quad(3),
        SceneDraw::Shadow(3), SceneDraw::Quad(4),
    ]);
}

#[test]
fn compose_layers_order_mapping() {
    let chrome_base = Painted {
        quads: vec![QuadInstance::solid(0.0, 0.0, 100.0, 30.0, [0.1; 4])],
        shadows: Vec::new(),
        texts: vec![
            crate::vline::paint::TextDraw {
                text: "文件".into(), origin: [10.0, 5.0], color: [1.0; 4],
                font_size: 25.0, line_height: 35.0, bold: false, family: Vec::new(), shaped: None,
            },
            crate::vline::paint::TextDraw {
                text: "编辑".into(), origin: [60.0, 5.0], color: [1.0; 4],
                font_size: 25.0, line_height: 35.0, bold: false, family: Vec::new(), shaped: None,
            },
        ],
        order: vec![PaintOp::Quad(0), PaintOp::Text(0), PaintOp::Text(1), PaintOp::Image(0)],
        images: vec![ImageDraw { src: "file.png".into(), rect: [4.0, 4.0, 16.0, 16.0], alpha: 1.0 }],
        raised_from: 3,
    };
    let chrome_floats = Painted {
        quads: vec![QuadInstance::solid(10.0, 30.0, 220.0, 240.0, [0.25; 4])],
        shadows: Vec::new(),
        texts: vec![crate::vline::paint::TextDraw {
            text: "打开".into(), origin: [20.0, 40.0], color: [1.0; 4],
            font_size: 25.0, line_height: 35.0, bold: false, family: Vec::new(), shaped: None,
        }],
        order: vec![PaintOp::Quad(0), PaintOp::Text(0)], images: Vec::new(), raised_from: 0,
    };
    let plan = crate::surface::FramePlan {
        lines: vec![crate::surface::LineOwned {
            text: "hello".into(), origin: [20.0, 8.0], color: [1.0; 4], spans: Vec::new(),
            font_size: 30.0, line_height: 50.0, family: Vec::new(),
        }],
        gutter: Vec::new(), bg: vec![QuadInstance::solid(0.0, 0.0, 40.0, 600.0, [0.2; 4])],
        first_line: 1, total_lines: 1,
    };
    let overlay = Painted {
        quads: vec![QuadInstance::solid(8.0, 56.0, 180.0, 200.0, [0.3; 4])],
        shadows: Vec::new(),
        texts: vec![crate::vline::paint::TextDraw {
            text: "新建".into(), origin: [20.0, 70.0], color: [1.0; 4],
            font_size: 25.0, line_height: 35.0, bold: false, family: Vec::new(), shaped: None,
        }],
        order: vec![PaintOp::Quad(0), PaintOp::Text(0), PaintOp::Image(0)],
        images: vec![ImageDraw { src: "menu.png".into(), rect: [12.0, 60.0, 14.0, 14.0], alpha: 0.5 }],
        raised_from: 2,
    };
    let (bg, _, specs, imgs, order) = compose_layers(
        &chrome_base, &chrome_floats, Some(&plan), Some(&overlay), Some([0.0, 30.0, 800.0, 600.0]), None,
    );
    assert_eq!(specs.len(), 5, "chrome2+editor1+floats1+overlay1");
    assert_eq!(bg.len(), 4);
    assert_eq!(specs[2].origin, [20.0, 38.0]);
    assert_eq!(specs[3].text, "打开");
    assert_eq!(specs[4].text, "新建");
    assert_eq!(imgs.len(), 2, "chrome1+overlay1");
    assert_eq!(imgs[0].src, "file.png");
    assert_eq!(imgs[1].src, "menu.png");
    assert_eq!(order, vec![
        SceneDraw::Quad(0), SceneDraw::Text(0), SceneDraw::Text(1), SceneDraw::Image(0),
        SceneDraw::Clip(Some([0.0, 30.0, 800.0, 600.0])), SceneDraw::Quad(1), SceneDraw::Text(2), SceneDraw::Clip(None),
        SceneDraw::Quad(2), SceneDraw::Text(3),
        SceneDraw::Quad(3), SceneDraw::Text(4), SceneDraw::Image(1),
    ]);
}

#[test]
fn compose_layers_skips_editor_without_viewport() {
    let painted = |x: f32| Painted {
        quads: vec![QuadInstance::solid(x, 0.0, 10.0, 10.0, [0.5; 4])],
        shadows: Vec::new(),
        texts: vec![crate::vline::paint::TextDraw {
            text: "t".into(), origin: [x, 0.0], color: [1.0; 4], font_size: 20.0,
            line_height: 28.0, bold: false, family: Vec::new(), shaped: None,
        }],
        order: vec![PaintOp::Quad(0), PaintOp::Text(0)], images: Vec::new(), raised_from: 0,
    };
    let chrome_base = painted(0.0);
    let chrome_floats = painted(100.0);
    let plan = crate::surface::FramePlan {
        lines: vec![crate::surface::LineOwned {
            text: "1".into(), origin: [8.0, 8.0], color: [1.0; 4], spans: Vec::new(),
            font_size: 20.0, line_height: 28.0, family: Vec::new(),
        }],
        gutter: Vec::new(), bg: vec![QuadInstance::solid(0.0, 0.0, 40.0, 600.0, [0.2; 4])],
        first_line: 1, total_lines: 1,
    };
    let (bg, _, specs, imgs, order) = compose_layers(&chrome_base, &chrome_floats, Some(&plan), None, None, None);
    assert_eq!(bg.len(), 2, "无视口 → 只剩 chrome 底带 + 浮层");
    assert_eq!(specs.len(), 2);
    assert!(imgs.is_empty(), "编辑器层不产图");
    assert_eq!(order, vec![SceneDraw::Quad(0), SceneDraw::Text(0), SceneDraw::Quad(1), SceneDraw::Text(1)]);
    let (bg2, _, specs2, _, _) = compose_layers(
        &chrome_base, &chrome_floats, Some(&plan), None, Some([480.0, 158.0, 800.0, 600.0]), None,
    );
    assert_eq!(bg2.len(), 3);
    assert_eq!(specs2.len(), 3);
    assert_eq!(specs2[1].origin, [488.0, 166.0]);
}

#[test]
fn editor_rect_never_falls_back_to_titlebar() {
    use crate::vline::{layout::AbsRect, tree::parse_ops};
    let mut tree = Tree::product();
    tree.replay(&parse_ops(&[
        "c\x1f1\x1fROOT", "i\x1f2\x1f1\x1f-", "c\x1f2\x1fheader", "p\x1f2\x1fclass\x1ftitlebar",
        "i\x1f3\x1f1\x1f-", "c\x1f3\x1fdiv", "p\x1f3\x1fclass\x1fworkspace-pane",
        "i\x1f4\x1f1\x1f-", "c\x1f4\x1ffooter", "p\x1f4\x1fclass\x1fstatusbar",
    ].join("\x1e")));
    let mut rects = std::collections::HashMap::new();
    rects.insert(2, AbsRect { x: 0.0, y: 0.0, w: 2160.0, h: 88.0 });
    rects.insert(3, AbsRect { x: 0.0, y: 88.0, w: 480.0, h: 1300.0 });
    rects.insert(4, AbsRect { x: 0.0, y: 1388.0, w: 2160.0, h: 52.0 });
    let mut layout = VLayout::build(&tree, 2160.0, 1440.0).expect("fixture layout");
    layout.frame_ctx = crate::vline::paint::build_frame_contexts(&tree);
    layout.rects = rects;
    layout.content_rects = HashMap::new(); layout.text_rects = HashMap::new(); layout.cursors = HashMap::new();
    layout.viewport = (2160.0, 1440.0);
    assert_eq!(editor_rect_from(&tree, &layout, 2160, 1440), None,
        "无 `.tabbar-row` = 编辑列不存在，不得退回标题栏矩形");
    tree.replay(&parse_ops(&["i\x1f5\x1f1\x1f-", "c\x1f5\x1fdiv", "p\x1f5\x1fclass\x1ftabbar-row"].join("\x1e")));
    let layout2 = {
        let mut r = layout.rects.clone();
        r.insert(5, AbsRect { x: 480.0, y: 88.0, w: 1680.0, h: 70.0 });
        let mut fixture = layout.clone();
        fixture.rects = r; fixture.content_rects = HashMap::new(); fixture.text_rects = HashMap::new();
        fixture.cursors = layout.cursors.clone(); fixture.viewport = layout.viewport; fixture.frame_ctx = layout.frame_ctx.clone();
        fixture
    };
    assert_eq!(editor_rect_from(&tree, &layout2, 2160, 1440), Some([480.0, 158.0, 1680.0, 1230.0]));
    tree.replay(&parse_ops(&[
        "i\x1f6\x1f1\x1f-", "c\x1f6\x1fdiv", "p\x1f6\x1fclass\x1fsif-panel",
        "i\x1f7\x1f1\x1f-", "c\x1f7\x1fdiv", "p\x1f7\x1fclass\x1feditor-stack",
    ].join("\x1e")));
    let layout3 = {
        let mut r = layout2.rects.clone();
        r.insert(6, AbsRect { x: 480.0, y: 88.0, w: 1680.0, h: 212.0 });
        r.insert(5, AbsRect { x: 480.0, y: 300.0, w: 1680.0, h: 70.0 });
        r.insert(7, AbsRect { x: 480.0, y: 300.0, w: 1680.0, h: 1088.0 });
        let mut fixture = layout.clone();
        fixture.rects = r; fixture.content_rects = HashMap::new(); fixture.text_rects = HashMap::new();
        fixture.cursors = layout.cursors.clone(); fixture.viewport = layout.viewport; fixture.frame_ctx = layout.frame_ctx.clone();
        fixture
    };
    assert_eq!(editor_rect_from(&tree, &layout3, 2160, 1440), Some([480.0, 300.0, 1680.0, 1088.0]),
        "面板在场时编辑器层从 editor-stack 顶缘起，不覆盖面板");
}

fn editor_pointer_fixture(dpi: f32) -> Box<AppShell> {
    let mut app = AppShell::new(None).with_store(AppStore::in_memory());
    app.new_tab();
    app.tabs[app.active].surface.replace_all("first row\n第二行 abcdef\nthird row hello");
    app.scale = Scale::dpi_only(dpi);
    app.renderer = Some(Renderer::new_offscreen((960.0 * dpi) as u32, (600.0 * dpi) as u32));
    app.font = Some(FontSystem::new());
    app.swash = Some(SwashCache::new());
    let source = "let events=[];globalThis.VLINE={mount(){return ''},take(){return ''},tap(id,raw){events.push({id,...JSON.parse(raw)});return 1},probe(){return JSON.stringify(events)},setProps(){},drainActs(){return '[]'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}";
    let mut chrome = VlineApp::from_source(source, None, None);
    chrome.tree_mut().styles = crate::vline::cssrules::StyleSet::new("", "", "", "");
    chrome.tree_mut().replay(&crate::vline::parse_ops(&[
        "c\x1f1\x1fROOT",
        "c\x1f2\x1fdiv", "i\x1f2\x1f1\x1f-", "p\x1f2\x1fclass\x1ftabbar-row",
        "y\x1f2\x1fposition\x1fabsolute", "y\x1f2\x1fwidth\x1f100%", "y\x1f2\x1fheight\x1f40px",
        "c\x1f3\x1ffooter", "i\x1f3\x1f1\x1f-", "y\x1f3\x1fposition\x1fabsolute",
        "y\x1f3\x1ftop\x1f560px", "y\x1f3\x1fwidth\x1f100%", "y\x1f3\x1fheight\x1f40px",
        "c\x1f4\x1fdiv", "i\x1f4\x1f1\x1f-", "p\x1f4\x1fclass\x1feditor-stack",
        "y\x1f4\x1fposition\x1fabsolute", "y\x1f4\x1ftop\x1f40px",
        "y\x1f4\x1fwidth\x1f100%", "y\x1f4\x1fheight\x1f520px",
        "c\x1f5\x1fdiv", "i\x1f5\x1f4\x1f-", "p\x1f5\x1fclass\x1feditor-host-split",
        "p\x1f5\x1fonContextmenu\x1f1", "y\x1f5\x1fwidth\x1f100%", "y\x1f5\x1fheight\x1f100%",
        "c\x1f6\x1fdiv", "i\x1f6\x1f5\x1f-", "y\x1f6\x1fwidth\x1f100%", "y\x1f6\x1fheight\x1f100%",
    ].join("\x1e")));
    app.chrome = Some(chrome);
    app.compose_at(false, None);
    app
}

fn editor_pointer_text_origin(app: &mut AppShell) -> [f32; 2] {
    let rect = app.editor_rect().expect("editor viewport");
    let pad = app.scale.pad();
    let lines = app.tabs[app.active].surface.line_count();
    let family = app.active_font_family();
    let gutter = crate::view::gutter_width_family(app.font.as_mut().unwrap(), lines + 1, app.scale.font_size(), pad, &family);
    [rect[0] + gutter + pad, rect[1] + pad]
}

#[test]
fn product_editor_drag_selection_repaints_without_autoscroll_on_later_rows() {
    std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
        for dpi in [1.0, 1.5, 2.0] {
            let mut app = editor_pointer_fixture(dpi);
            let origin = editor_pointer_text_origin(&mut app);
            for line in [2, 3] {
                app.mouse = [origin[0] + 1.0, origin[1] + app.scale.line_h() * (line as f32 - 0.5)];
                app.on_mouse_button(ElementState::Pressed, MouseButton::Left);
                let anchor = app.tabs[app.active].surface.anchor_pos();
                assert_eq!(anchor.line, line, "press uses the selected row; dpi={dpi}");
                app.mouse[0] += 70.0 * dpi;
                let changed = app.drag_selection_tick();
                assert!(changed, "selection changed but no redraw was requested: row={line} dpi={dpi}");
                assert_eq!(app.tabs[app.active].scroll_y, 0.0, "this probe must not rely on autoscroll");
                assert!(!app.tabs[app.active].surface.selection_text().is_empty());
                assert_eq!(app.tabs[app.active].surface.anchor_pos(), anchor);
                assert!(!app.drag_selection_tick(), "unchanged pointer/selection must stay idle");
                app.on_mouse_button(ElementState::Released, MouseButton::Left);
            }
        }
    }).unwrap().join().unwrap();
}

#[test]
fn product_editor_right_release_dispatches_contextmenu_and_preserves_selection() {
    std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
        for dpi in [1.0, 1.5, 2.0] {
            let mut app = editor_pointer_fixture(dpi);
            let origin = editor_pointer_text_origin(&mut app);
            app.tabs[app.active].surface.select(Pos { line: 2, col: 1 }, Pos { line: 2, col: 4 });
            let selection = app.tabs[app.active].surface.selection();
            app.mouse = [origin[0] + 10.0 * dpi, origin[1] + app.scale.line_h() * 1.5];
            app.on_mouse_button(ElementState::Pressed, MouseButton::Right);
            assert_eq!(app.chrome.as_ref().unwrap().call_str_ret("probe"), "[]", "right press must not open twice");
            app.on_mouse_button(ElementState::Released, MouseButton::Right);
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.chrome.as_ref().unwrap().call_str_ret("probe")).unwrap();
            assert_eq!(events.len(), 1, "right release was lost: dpi={dpi}");
            assert_eq!(events[0]["type"], "contextmenu");
            assert_eq!(events[0]["id"], 6, "dispatch starts at the presented leaf and bubbles to EditorHost");
            assert_eq!(events[0]["button"], 2);
            assert!((events[0]["x"].as_f64().unwrap() as f32 - app.mouse[0] / dpi).abs() < 0.01);
            assert!((events[0]["y"].as_f64().unwrap() as f32 - app.mouse[1] / dpi).abs() < 0.01);
            assert_eq!(app.tabs[app.active].surface.selection(), selection, "right click must not discard the selected text");
            assert!(!app.dragging_selection);
            assert!(app.sched.dirty, "menu dispatch must request a frame");
        }
    }).unwrap().join().unwrap();
}

fn product_context_menu_fixture(dpi: f32) -> Box<AppShell> {
    let mut app = AppShell::new(None).with_store(AppStore::in_memory());
    app.scale = Scale::dpi_only(dpi);
    app.renderer = Some(Renderer::new_offscreen((960.0 * dpi) as u32, (600.0 * dpi) as u32));
    let mut font = FontSystem::new();
    load_bundled_fonts(&mut font);
    app.font = Some(font);
    app.swash = Some(SwashCache::new());
    app.chrome_mode = ChromeMode::AppFull;
    let chrome = VlineApp::new_scene(&app_full_bundle_path(), None, Some(&json!({ "scale": dpi }).to_string()));
    chrome.host().frame_clock().freeze();
    app.chrome = Some(chrome);
    let plugins = app.plugins_rc().clone();
    app.chrome.as_mut().unwrap().install_asset_reader(plugins);
    app.new_tab();
    app.tabs[app.active].path = Some(crate::paths::target_dir().join("tmp/context-menu-fixture.txt"));
    app.tabs[app.active].surface.replace_all("first row\n第二行 abcdef\nthird row hello");
    app.register_tab_rope(app.active);
    let opened = app.file_opened_message().unwrap();
    app.chrome.as_mut().unwrap().call_str("openFromHost", &opened);
    settle_product_context_menu_frame(&mut app);
    assert_eq!(app.chrome.as_mut().unwrap().call_str_ret_arg("probeStore", "activeText"),
        app.tabs[app.active].surface.text(), "the real Vue menu must act on the native document");
    app
}

fn settle_product_context_menu_frame(app: &mut AppShell) {
    let clock = app.chrome.as_ref().unwrap().host().frame_clock();
    app.compose_at(false, Some(clock.now()));
    for _ in 0..4 {
        clock.advance(std::time::Duration::from_millis(16));
        app.compose_at(false, Some(clock.now()));
    }
}

fn open_product_context_menu(app: &mut AppShell) -> u32 {
    let origin = editor_pointer_text_origin(app);
    app.tabs[app.active].surface.select(Pos { line: 2, col: 1 }, Pos { line: 2, col: 4 });
    app.mouse = [origin[0] + 10.0 * app.scale.dpi, origin[1] + app.scale.line_h() * 1.5];
    app.on_mouse_button(ElementState::Pressed, MouseButton::Right);
    app.on_mouse_button(ElementState::Released, MouseButton::Right);
    settle_product_context_menu_frame(app);
    let tree = app.chrome.as_ref().unwrap().tree();
    let menu = tree.find_by_class("ctx-menu").expect("right click must open the real ContextMenu.vue");
    let rect = app.chrome_layout.as_ref().unwrap().rects[&menu];
    let (w, h) = app.renderer.as_ref().unwrap().size();
    assert!(rect.w > 100.0 && rect.h > 100.0 && rect.x >= 0.0 && rect.y >= 0.0
        && rect.x + rect.w <= w as f32 + 1.0 && rect.y + rect.h <= h as f32 + 1.0,
        "menu must be visible and inside the actual viewport: {rect:?} frame={w}x{h}");
    assert_eq!(app.tabs[app.active].surface.selection_text(), "第二行");
    menu
}

#[test]
fn product_context_menu_select_all_reaches_the_native_doc() {
    std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
        for dpi in [1.0, 1.5, 2.0] {
            let mut app = product_context_menu_fixture(dpi);
            let menu = open_product_context_menu(&mut app);
            let tree = app.chrome.as_ref().unwrap().tree();
            let select_all = tree.node_ids_with_class("menu-item").into_iter().find(|id| {
                is_descendant_of(tree, *id, menu) && subtree_text(tree, *id) == "全选"
            }).expect("real select-all menu item");
            let rect = app.chrome_layout.as_ref().unwrap().rects[&select_all];
            app.mouse = [rect.x + rect.w / 2.0, rect.y + rect.h / 2.0];
            app.on_mouse_button(ElementState::Pressed, MouseButton::Left);
            app.on_mouse_button(ElementState::Released, MouseButton::Left);
            settle_product_context_menu_frame(&mut app);
            assert!(app.chrome.as_ref().unwrap().tree().find_by_class("ctx-menu").is_none());
            assert_eq!(app.tabs[app.active].surface.selection_text(), app.tabs[app.active].surface.text());
            assert!(!app.tabs[app.active].dirty);
            let diag = app.chrome.as_ref().unwrap().diag();
            assert_eq!(serde_json::from_str::<serde_json::Value>(&diag).unwrap()["error"], "", "{diag}");
        }
    }).unwrap().join().unwrap();
}

#[test]
fn product_context_menu_outside_editor_press_closes_and_starts_selection() {
    std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
        let mut app = product_context_menu_fixture(1.5);
        open_product_context_menu(&mut app);
        let origin = editor_pointer_text_origin(&mut app);
        app.mouse = [origin[0] + 600.0 * app.scale.dpi, origin[1] + app.scale.line_h() * 2.5];
        app.on_mouse_button(ElementState::Pressed, MouseButton::Left);
        settle_product_context_menu_frame(&mut app);
        assert!(app.chrome.as_ref().unwrap().tree().find_by_class("ctx-menu").is_none(),
            "a native editor press outside the menu must dismiss the Vue menu");
        assert!(app.dragging_selection, "dismissal must not eat the editor press");
        assert_eq!(app.tabs[app.active].surface.caret().line, 3);
        app.on_mouse_button(ElementState::Released, MouseButton::Left);
    }).unwrap().join().unwrap();
}

#[test]
fn product_context_menu_dismissal_uses_the_existing_escape_handler() {
    std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
        let mut app = product_context_menu_fixture(1.0);
        open_product_context_menu(&mut app);
        let selection = app.tabs[app.active].surface.selection();
        assert!(app.dismiss_context_menu(), "Escape/external close must reach the real Vue handler");
        settle_product_context_menu_frame(&mut app);
        assert!(app.chrome.as_ref().unwrap().tree().find_by_class("ctx-menu").is_none());
        assert_eq!(app.tabs[app.active].surface.selection(), selection);
        assert!(!app.dismiss_context_menu(), "there is no second host menu state to close");
    }).unwrap().join().unwrap();
}

#[test]
fn product_context_menu_wheel_closes_without_changing_selection() {
    std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
        let mut app = product_context_menu_fixture(1.5);
        open_product_context_menu(&mut app);
        let selection = app.tabs[app.active].surface.selection();
        let origin = editor_pointer_text_origin(&mut app);
        app.mouse = [origin[0] + 600.0 * app.scale.dpi, origin[1] + app.scale.line_h() * 2.5];
        assert!(app.wheel_scroll(-1.0), "the native editor must still receive the wheel");
        settle_product_context_menu_frame(&mut app);
        assert!(app.chrome.as_ref().unwrap().tree().find_by_class("ctx-menu").is_none(),
            "wheel must dismiss the real Vue menu");
        assert_eq!(app.tabs[app.active].surface.selection(), selection);
    }).unwrap().join().unwrap();
}

#[test]
fn product_context_menu_window_blur_closes_without_changing_selection() {
    std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
        let mut app = product_context_menu_fixture(1.0);
        open_product_context_menu(&mut app);
        let selection = app.tabs[app.active].surface.selection();
        app.on_window_focus_changed(true);
        settle_product_context_menu_frame(&mut app);
        assert!(app.chrome.as_ref().unwrap().tree().find_by_class("ctx-menu").is_some(),
            "gaining focus must not dismiss a menu");
        app.on_window_focus_changed(false);
        settle_product_context_menu_frame(&mut app);
        assert!(app.chrome.as_ref().unwrap().tree().find_by_class("ctx-menu").is_none(),
            "window blur must dismiss the real Vue menu");
        assert!(!app.window_focused);
        assert_eq!(app.tabs[app.active].surface.selection(), selection);
    }).unwrap().join().unwrap();
}

#[test]
fn window_frame_color_and_quads() {
    let f = frame_rgb([0xe8, 0xe8, 0xed], [0x1d, 0x1d, 0x1f]);
    assert!((f[0] as i32 - 140).abs() <= 3 && (f[1] as i32 - 140).abs() <= 3);
    assert!(245 - f[0] as i32 >= 50 && 255 - f[2] as i32 >= 50);
    let fd = frame_rgb([0x3a, 0x3a, 0x3d], [0xe8, 0xe8, 0xea]);
    assert!(fd[0] as i32 - 0x1e >= 50);
    let light_surface = [0xff, 0xff, 0xff];
    let unfocused = frame_rgb_state([0xe8, 0xe8, 0xed], [0x1d, 0x1d, 0x1f], light_surface, false);
    assert_ne!(unfocused, f);
    assert!(255 - unfocused[0] as i32 >= 30);
    assert_eq!(frame_rgb_state([0xe8, 0xe8, 0xed], [0x1d, 0x1d, 0x1f], light_surface, true), f);
    let dark_unfocused = frame_rgb_state([0x3a, 0x3a, 0x3d], [0xe8, 0xe8, 0xea], [0x1e, 0x1e, 0x20], false);
    assert!(dark_unfocused[0] < fd[0] && dark_unfocused[0] as i32 - 0x1e >= 20);
    let q = window_frame_quads(2160.0, 1440.0, 2.0, [0.5; 4]);
    assert_eq!(q.len(), 4);
    assert_eq!(q[0].rect, [0.0, 0.0, 2160.0, 2.0]);
    assert_eq!(q[1].rect, [0.0, 1438.0, 2160.0, 2.0]);
    assert_eq!(q[2].rect, [0.0, 0.0, 2.0, 1440.0]);
    assert_eq!(q[3].rect, [2158.0, 0.0, 2.0, 1440.0]);
    assert!(window_frame_quads(3.0, 1440.0, 2.0, [0.5; 4]).is_empty());
}

#[test]
fn shadow_ramp_stats_rejects_bands_and_accepts_smooth_falloff() {
    let (card_left, scrim) = (236usize, 157u8);
    let mut banded = vec![scrim; 300];
    for (i, level) in [136u8, 141, 146, 151].iter().enumerate() {
        let to = card_left - 4 - i * 24;
        for v in &mut banded[to - 24..to] { *v = *level; }
    }
    let (plateau, jump, len) = shadow_ramp_stats(&banded, card_left, scrim, 160);
    assert!(plateau >= 20 && jump >= 4 && len >= 20,
        "实心多层应被读成台阶：plateau={plateau} jump={jump} len={len}");
    let mut smooth = vec![scrim; 300];
    for x in 0..card_left - 4 {
        let t = (card_left - 5 - x) as f32 / 96.0;
        smooth[x] = if t >= 1.0 { scrim } else {
            (scrim as f32 - 24.0 * (1.0 - t) * (1.0 - t)).round().max(0.0) as u8
        };
    }
    let s = shadow_ramp_stats(&smooth, card_left, scrim, 160);
    assert!(s.0 <= 10 && s.1 <= 3 && s.2 >= 20,
        "连续衰减不该被误判成台阶：plateau={} jump={} len={}", s.0, s.1, s.2);
}

#[test]
fn shadow_ramp_stats_skips_the_card_border_antialiasing() {
    let mut row = vec![100u8; 300];
    row[232..236].fill(233);
    row[236..].fill(255);
    let (plateau, jump, len) = shadow_ramp_stats(&row, 236, 200, 160);
    assert_eq!(jump, 0, "首样必须落在阴影内，不得读到边框列的亮差");
    assert!(plateau > 100 && len > 100, "整段等值 = 台阶；这里只为验证取样起点");
}

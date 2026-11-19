//! 控件矩阵第三批：NModal（Teleport 到 body、mask clickoutside、Esc 焦点陷阱、
//! 进出场）与 NSlider（rail 点击定值、document 级拖拽、键盘步进）的真实
//! Vue/QuickJS/native CSS/GPU 验证（明暗 × DPI 1/1.5/2，六阶段）。
//! 驱动结构与 controls.rs/inputs.rs 同构；拖拽/键盘按真实 DOM 事件载荷走宿主
//! input 通道（mousedown/mouseup/mousemove/keydown 冒泡到 document，evtd 的
//! clickoutside 与 FocusTrap 的 keydown 都挂在那里）。不测活窗指针/键盘。

use std::{path::{Component, Path, PathBuf}, thread};
use std::time::Duration;
use cosmic_text::{FontSystem, SwashCache};
use crabpad_runtime::render::{Renderer, Scene, SceneDraw};
use crabpad_runtime::vline::{VlineApp, VLayout, StyleSet, host::{FrameClock, VlineHost},
    paint::{paint, to_line_spec, PaintOp}, sheet::ThemeKind};
use serde_json::{json, Value};

fn plain(path: &Path) -> Result<(), String> {
    let mut current = PathBuf::new();
    for part in path.components() {
        if matches!(part, Component::ParentDir) { return Err("parent traversal is forbidden".into()); }
        current.push(part.as_os_str());
        if matches!(part, Component::Prefix(_)) { continue; }
        let metadata = std::fs::symlink_metadata(&current).map_err(|e| format!("plain path {}: {e}", current.display()))?;
        #[cfg(windows)]
        { use std::os::windows::fs::MetadataExt; if metadata.file_attributes() & 0x400 != 0 { return Err("linked path is forbidden".into()); } }
        if metadata.file_type().is_symlink() { return Err("linked path is forbidden".into()); }
    }
    Ok(())
}
fn fixture_root(token: &str) -> Result<PathBuf, String> {
    if !token.starts_with("overlays-e2e-") || token.len() > 96
        || !token.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-') { return Err("expected overlays-e2e directory identifier, not a path".into()); }
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join("tmp");
    plain(&base)?;
    let base = base.canonicalize().map_err(|e| e.to_string())?;
    let candidate = base.join(token);
    plain(&candidate)?;
    let candidate = candidate.canonicalize().map_err(|e| e.to_string())?;
    if !candidate.is_dir() || candidate.parent() != Some(base.as_path()) { return Err("fixture must be a direct child of target/tmp".into()); }
    Ok(candidate)
}
fn input(root: &Path, name: &str) -> Result<String, String> {
    if !matches!(name, "overlays.cjs" | "author.tbl") { return Err("unexpected fixture input".into()); }
    let path = root.join(name);
    plain(&path)?;
    if !path.is_file() || path.canonicalize().map_err(|e| e.to_string())?.parent() != Some(root) { return Err("fixture input outside root".into()); }
    String::from_utf8(crabpad_runtime::render::image::read_bounded(&path, 4 * 1024 * 1024)?).map_err(|e| e.to_string())
}

fn focus_node(app:&mut VlineApp, id:Option<u32>) {
    let previous=snapshot(app)["active"].as_u64().map(|id|id as u32);
    if previous==id{return;}
    if let Some(previous)=previous {for kind in ["blur","focusout"] {
        app.call_str_ret_arg("input",&json!({"id":previous,"type":kind,"relatedTargetId":id}).to_string());
    }}
    if let Some(id)=id {for kind in ["focus","focusin"] {
        app.call_str_ret_arg("input",&json!({"id":id,"type":kind,"relatedTargetId":previous}).to_string());
    }}
}

fn sync_focus(app: &mut VlineApp, tree: &crabpad_runtime::vline::Tree) -> bool {
    let Some(id) = app.take_focus_request() else { return false; };
    if !crabpad_runtime::input::focusable(tree, id) { return false; }
    let previous = snapshot(app)["active"].as_u64().map(|id| id as u32);
    if previous == Some(id) { return false; }
    if let Some(previous) = previous {
        for kind in ["blur", "focusout"] {
            app.call_str_ret_arg("input", &json!({ "id": previous, "type": kind, "relatedTargetId": id }).to_string());
        }
    }
    for kind in ["focus", "focusin"] {
        app.call_str_ret_arg("input", &json!({ "id": id, "type": kind, "relatedTargetId": previous }).to_string());
    }
    true
}
fn settle(app: &mut VlineApp, font: &mut FontSystem, dpi: f32) -> (crabpad_runtime::vline::Tree, VLayout) {
    let clock = app.host().frame_clock();
    for _ in 0..8 {
        app.pump_timers();
        let now = clock.now();
        let mut tree = app.tree().clone();
        let focus = snapshot(app)["active"].as_u64().map(|id| id as u32);
        if app.resolve_frame_styles(&mut tree, ThemeKind::Light, 960.0, 640.0, dpi,
            &Default::default(), crabpad_runtime::vline::tree::PointerState { focus, ..Default::default() }, Some(now)) > 0 { continue; }
        if sync_focus(app, &tree) { continue; }
        let layout = match VLayout::build_with_font(&tree, 960.0 * dpi, 640.0 * dpi, Some(font)) {
            Some(layout) => layout,
            None => panic!("overlays taffy layout failed: root={:?} nodes={} diag={}",
                tree.root, tree.nodes.len(), app.diag()),
        };
        let raw = app.frame_rects_json_at(&tree, &layout, 960.0 * dpi, 640.0 * dpi, dpi, Some(now));
        if app.set_rects(&raw) == 0 { return (tree, layout); }
    }
    panic!("overlays geometry and callbacks did not settle: diag={}", app.diag());
}
fn advance(app: &mut VlineApp, font: &mut FontSystem, dpi: f32, ms: u64) -> (crabpad_runtime::vline::Tree, VLayout) {
    let clock = app.host().frame_clock();
    let mut frame = settle(app, font, dpi);
    let mut elapsed = 0;
    while elapsed < ms {
        let remaining = ms - elapsed;
        let step = if app.css_deadline().is_some() || app.frame_pending() { remaining.min(16) }
            else { app.timer_wait_ms().parse::<i64>().ok().filter(|wait| *wait >= 0)
                .map_or(remaining, |wait| remaining.min(wait.max(1) as u64)) };
        clock.advance(Duration::from_millis(step));
        elapsed += step;
        frame = settle(app, font, dpi);
    }
    frame
}
fn probe_id(frame: &(crabpad_runtime::vline::Tree, VLayout), name: &str) -> u32 {
    frame.0.nodes.iter().enumerate().find_map(|(id, node)|
        node.as_ref().filter(|node| node.prop("data-probe") == Some(name)).map(|_| id as u32))
        .unwrap_or_else(|| panic!("overlays probe missing: {name}"))
}
fn has_class(tree: &crabpad_runtime::vline::Tree, id: u32, class: &str) -> bool {
    tree.get(id).and_then(|node| node.prop("class"))
        .is_some_and(|classes| classes.split_whitespace().any(|token| token == class))
}
fn descendants(tree: &crabpad_runtime::vline::Tree, root: u32) -> Vec<u32> {
    let mut result = Vec::new();
    let mut pending = vec![root];
    while let Some(id) = pending.pop() {
        if result.contains(&id) { continue; }
        if let Some(node) = tree.get(id) { result.push(id); pending.extend(node.children.iter().copied()); }
    }
    result
}
fn subtree_id(frame: &(crabpad_runtime::vline::Tree, VLayout), probe: &str, class: &str) -> u32 {
    descendants(&frame.0, probe_id(frame, probe)).into_iter()
        .find(|id| has_class(&frame.0, *id, class))
        .unwrap_or_else(|| panic!("overlays subtree class missing: {class}"))
}
fn tap(app: &mut VlineApp, frame: &(crabpad_runtime::vline::Tree, VLayout), id: u32) {
    let rect = frame.1.rects[&id];
    let point = frame.1.transform(id).point([rect.x + rect.w / 2.0, rect.y + rect.h / 2.0]);
    let hit = frame.1.hit_test_deep(&frame.0, point[0], point[1]).expect("overlays deep hit");
    let mut target = hit;
    while frame.0.get(target).is_some_and(|node| node.kind == crabpad_runtime::vline::tree::Kind::Text) {
        match frame.0.get(target).and_then(|node| node.parent) { Some(parent) => target = parent, None => break }
    }
    let describe = |target| frame.0.get(target).map(|node| format!("{target} {} class={:?} probe={:?}",
        node.tag, node.prop("class"), node.prop("data-probe")));
    assert!(descendants(&frame.0, id).contains(&target) || target == id,
        "overlays hit={hit} target={target} expected subtree={id} point={point:?} actual={:?} expected={:?}",
        describe(target), describe(id));
    let mut focus = Some(target);
    for _ in 0..frame.0.nodes.len() {
        let Some(id) = focus else { break; };
        if crabpad_runtime::input::focusable(&frame.0, id) { break; }
        focus = frame.0.get(id).and_then(|node| node.parent);
    }
    focus_node(app, focus);
    app.tap(target, "click", point[0], point[1]);
}
fn tap_probe(app: &mut VlineApp, frame: &(crabpad_runtime::vline::Tree, VLayout), name: &str) {
    tap(app, frame, probe_id(frame, name));
}
/// 宿主 input 通道的真实 DOM 事件载荷：坐标换算到帧物理像素后按逻辑域下发
///（与 bin 指针面同语义），事件在目标元素上派发并冒泡到 document。
fn dispatch_at(app: &mut VlineApp, frame: &(crabpad_runtime::vline::Tree, VLayout), id: u32,
    event_type: &str, fx: f32, fy: f32, dpi: f32, extra: Value) {
    let rect = frame.1.rects[&id];
    let point = frame.1.transform(id).point([rect.x + rect.w * fx, rect.y + rect.h * fy]);
    let mut target = frame.1.hit_test_deep(&frame.0, point[0], point[1]).expect("overlays pointer deep hit");
    while frame.0.get(target).is_some_and(|node| node.kind == crabpad_runtime::vline::tree::Kind::Text) {
        match frame.0.get(target).and_then(|node| node.parent) { Some(parent) => target = parent, None => break }
    }
    let payload = json!({
        "id": target, "type": event_type, "button": 0, "buttons": if event_type == "mouseup" { 0 } else { 1 },
        "clientX": point[0] / dpi, "clientY": point[1] / dpi,
    });
    let merged = match (payload, extra) {
        (Value::Object(mut base), Value::Object(rest)) => { base.extend(rest); Value::Object(base) }
        (base, _) => base,
    };
    app.call_str_ret_arg("input", &merged.to_string());
}
fn dispatch_key(app: &mut VlineApp, _frame: &(crabpad_runtime::vline::Tree, VLayout), id: u32, key: &str) {
    // 真实键盘事件同时携带 key 与 code（Escape/方向键两者同词）；vueuc 的
    // FocusTrap 按 e.code 判 Escape。
    let payload = json!({ "id": id, "type": "keydown", "key": key, "code": key });
    app.call_str_ret_arg("input", &payload.to_string());
}
fn draw(renderer: &mut Renderer, font: &mut FontSystem, frame: &(crabpad_runtime::vline::Tree, VLayout)) -> Vec<u8> {
    let painted = paint(&frame.0, &frame.1, font);
    let mut scene = Scene::new(font);
    scene.set_background(&painted.quads); scene.set_shadows(&painted.shadows);
    let lines = painted.texts.iter().map(to_line_spec).collect::<Vec<_>>();
    scene.set_lines(&renderer.queue, font, &mut SwashCache::new(), &mut renderer.atlas, &lines);
    renderer.set_draw_order(painted.order.iter().map(|op| match *op {
        PaintOp::Quad(i) => SceneDraw::Quad(i), PaintOp::Text(i) => SceneDraw::Text(i), PaintOp::Image(i) => SceneDraw::Image(i),
        PaintOp::Shadow(i) => SceneDraw::Shadow(i), PaintOp::Clip(c) => SceneDraw::Clip(c),
        PaintOp::PushOpacity(a) => SceneDraw::PushOpacity(a), PaintOp::PopOpacity => SceneDraw::PopOpacity,
        PaintOp::PushTransform(m) => SceneDraw::PushTransform(m), PaintOp::PopTransform => SceneDraw::PopTransform,
        PaintOp::PushRoundedClip(c) => SceneDraw::PushRoundedClip(c), PaintOp::PopRoundedClip => SceneDraw::PopRoundedClip,
    }).collect());
    renderer.upload(&mut scene); renderer.ensure_offscreen(); renderer.draw(renderer.offscreen_view()); renderer.poll_wait();
    renderer.read_offscreen().2
}
fn save(root: &Path, case: usize, phase: usize, width: u32, height: u32, pixels: &[u8]) {
    assert!(case < 6 && phase < 6, "unexpected overlays output index");
    plain(root).unwrap();
    let file = std::fs::OpenOptions::new().write(true).create_new(true)
        .open(root.join(format!("overlays-{case}-{phase}.png"))).unwrap();
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgba); encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().unwrap().write_image_data(pixels).unwrap();
}
fn gpu_at(frame: &(crabpad_runtime::vline::Tree, VLayout), id: u32, fx: f32, fy: f32, pixels: &[u8], width: u32) -> [u8; 3] {
    let rect = frame.1.rects[&id];
    let point = frame.1.transform(id).point([rect.x + rect.w * fx, rect.y + rect.h * fy]);
    assert!(point.iter().all(|value| value.is_finite()) && point[0] >= 0.0 && point[0] < width as f32
        && point[1] >= 0.0 && point[1] < (pixels.len() / 4 / width as usize) as f32, "overlays sample outside image: {point:?}");
    let start = ((point[1] as u32 * width + point[0] as u32) * 4) as usize;
    [pixels[start], pixels[start + 1], pixels[start + 2]]
}
fn texts(frame: &(crabpad_runtime::vline::Tree, VLayout), font: &mut FontSystem) -> Vec<String> {
    paint(&frame.0, &frame.1, font).texts.into_iter().map(|draw| draw.text).collect()
}
fn snapshot(app: &VlineApp) -> Value {
    serde_json::from_str(&app.call_str_ret("snapshot")).expect("overlays fixture snapshot")
}

fn run(root: &Path, source: &str, css: &str, components: &str, negative: Option<&str>) -> Result<(), String> {
    if !matches!(negative, None | Some("--slider-drag" | "--without-modal-rules" | "--without-slider-rules")) {
        return Err("unknown overlays fixture mode".into());
    }
    if negative == Some("--slider-drag") { return run_slider_drag(root, source, css, components); }
    let selector = match negative {
        None => None,
        Some("--without-modal-rules") => Some("n-modal"),
        Some("--without-slider-rules") => Some("n-slider"),
        Some(_) => return Err("unknown overlays negative control".into()),
    };
    let mut removed = 0;
    let components = components.lines().filter(|line| {
        let rejected = selector.is_some_and(|selector| line.split('\t').nth(1)
            .is_some_and(|chain| chain.contains(selector)));
        if rejected { removed += 1; }
        !rejected
    }).collect::<Vec<_>>().join("\n");
    if let Some(selector) = selector {
        if removed == 0 { return Err(format!("overlays negative removed no rules for {selector}")); }
        println!("overlays-native: negative selector={selector} removed={removed}");
    }
    let mut case = 0;
    for dark in [false, true] {
        for dpi in [1.0, 1.5, 2.0] {
            let mut font = FontSystem::new();
            let (width, height) = ((960.0 * dpi) as u32, (640.0 * dpi) as u32);
            let mut renderer = Renderer::new_offscreen(width, height);
            let host = VlineHost::from_source_with_clock(source, |_| {}, FrameClock::frozen());
            host.mount("mount", "", &json!({ "dark": dark }).to_string());
            let mut app = VlineApp::mounted(host, crabpad_runtime::vline::Tree::new());
            assert!(app.tree().root.is_some(), "overlays mount produced no ops");
            app.tree_mut().styles = StyleSet::new("", &components, css, "");

            // 阶段0：初始渲染。两只滑杆（默认 50 / 禁用 30）、无模态容器。
            let frame = settle(&mut app, &mut font, dpi);
            assert_eq!(frame.0.node_ids_with_class("n-slider").len(), 2, "overlays two sliders: dark={dark} dpi={dpi}");
            assert_eq!(frame.0.node_ids_with_class("n-slider--disabled").len(), 1, "overlays disabled slider variant");
            assert_eq!(frame.0.node_ids_with_class("n-modal-body-wrapper").len(), 0, "overlays no modal before open");
            let fill = subtree_id(&frame, "slider", "n-slider-rail__fill");
            let fill_rect = frame.1.rects[&fill];
            let rail = subtree_id(&frame, "slider", "n-slider-rail");
            let rail_rect = frame.1.rects[&rail];
            assert!((rail_rect.w - 420.0 * dpi).abs() <= 1.0, "overlays slider rail width: {rail_rect:?}");
            assert!(fill_rect.w > rail_rect.w * 0.4 && fill_rect.w < rail_rect.w * 0.6,
                "overlays slider fill tracks the value: fill={fill_rect:?} rail={rail_rect:?}");
            {
                let painted = texts(&frame, &mut font);
                assert!(painted.iter().any(|drawn| drawn.contains("value 50 locked 30 events 0")), "overlays ledger text");
            }
            let pixels = draw(&mut renderer, &mut font, &frame);
            save(&root, case, 0, width, height, &pixels);
            println!("overlays-native: PASS case={case} phase=initial dark={dark} dpi={dpi}");

            // 阶段1：打开模态。Teleport 到 body 根、卡片与正文渲染、进出场事件。
            let frame = settle(&mut app, &mut font, dpi);
            tap_probe(&mut app, &frame, "open");
            let frame = advance(&mut app, &mut font, dpi, 80);
            let state_border = subtree_id(&frame, "open", "n-button__state-border");
            let mask = frame.0.node_ids_with_class("n-modal-mask")[0];
            let mask_rect = frame.1.visual_rect(mask).unwrap();
            assert!(mask_rect.x.abs() <= 1.0 && mask_rect.y.abs() <= 1.0
                && (mask_rect.w - width as f32).abs() <= 1.0 && (mask_rect.h - height as f32).abs() <= 1.0,
                "overlays modal mask viewport: dark={dark} dpi={dpi} mask={mask_rect:?} expected={width}x{height}");
            let mut ranges = Vec::new();
            crabpad_runtime::vline::paint::paint_with_form_traced(&frame.0, &frame.1, &mut font, None, Some(&mut ranges));
            let border_range = crabpad_runtime::vline::paint::trace_range_of(&ranges, state_border).unwrap();
            let mask_range = crabpad_runtime::vline::paint::trace_range_of(&ranges, mask).unwrap();
            assert!(border_range.1 <= mask_range.0,
                "the pressed button decoration must be drawn before the modal mask: dark={dark} dpi={dpi} border={border_range:?} mask={mask_range:?}");
            assert!(frame.0.get(frame.0.node_ids_with_class("n-modal-container")[0]).unwrap().style.z_index.is_some_and(|z| z >= 2000),
                "reactive modal styles must not erase the z-index directive");
            let frame = advance(&mut app, &mut font, dpi, 340);
            assert_eq!(frame.0.node_ids_with_class("n-modal-body-wrapper").len(), 1, "overlays modal teleported wrapper");
            let modal_card = frame.0.node_ids_with_class("n-modal")[0];
            assert!(has_class(&frame.0, modal_card, "n-card"), "overlays card preset renders inside the modal");
            assert_eq!(frame.0.node_ids_with_class("n-card").len(), 1, "overlays exactly one card");
            let active=snapshot(&app)["active"].as_u64().map(|id|id as u32).expect("overlays modal initial focus");
            let wrapper=frame.0.node_ids_with_class("n-modal-body-wrapper")[0];
            assert!(descendants(&frame.0,wrapper).contains(&active),"overlays initial focus stays inside modal");
            focus_node(&mut app,Some(probe_id(&frame,"open")));
            let frame=settle(&mut app,&mut font,dpi);
            let active=snapshot(&app)["active"].as_u64().unwrap() as u32;
            assert!(descendants(&frame.0,wrapper).contains(&active),"overlays focus trap redirects background focus");
            {
                let painted = texts(&frame, &mut font);
                let subtree: Vec<String> = descendants(&frame.0, modal_card).into_iter().filter_map(|id|
                    frame.0.get(id).map(|node| format!("{}[{}]", node.tag, node.prop("class").unwrap_or("")))).collect();
                let wrapper = frame.0.node_ids_with_class("n-modal-body-wrapper")[0];
                let rects: Vec<String> = [wrapper, modal_card]
                    .iter().map(|&id| format!("id={id} class={:?} rect={:?}",
                        frame.0.get(id).and_then(|node| node.prop("class")),
                        frame.1.rects.get(&id))).collect();
                let describe = |id: u32| {
                    let node = frame.0.get(id).unwrap();
                    format!("wrapper(id={id}) display={:?} opacity={:?}", node.style.display, node.style.opacity)
                };
                assert!(painted.iter().any(|drawn| drawn.contains("Modal body")), "overlays modal body text: painted={painted:?} rects={rects:?} wrapper={} card={:?} subtree={subtree:?}",
                    describe(wrapper), frame.0.get(modal_card).map(|node| (node.style.display, node.style.opacity)));
                assert!(painted.iter().any(|drawn| drawn.contains("Native modal")), "overlays modal title");
            }
            let value: Value = snapshot(&app);
            assert!(value["events"].as_array().unwrap().contains(&json!("entered")), "overlays after-enter event: {value}");
            let modal_pixels = draw(&mut renderer, &mut font, &frame);
            save(&root, case, 1, width, height, &modal_pixels);
            let card_bg = frame.0.get(modal_card).unwrap().style.background
                .unwrap_or_else(|| panic!("overlays modal card background unresolved"));
            assert!(card_bg[3] > 0.9, "overlays modal card background visible: {card_bg:?}");
            let card_pixel = gpu_at(&frame, modal_card, 0.5, 0.35, &modal_pixels, width);
            assert!(card_pixel.iter().zip(card_bg).all(|(&actual, expected)| (actual as f32 - expected * 255.0).abs() <= 6.0),
                "overlays modal card GPU background: pixel={card_pixel:?} expected={card_bg:?} rect={:?} transform={:?}",
                frame.1.rects.get(&modal_card), frame.1.transform(modal_card));
            println!("overlays-native: PASS case={case} phase=open dark={dark} dpi={dpi}");

            // 阶段2：Esc 关闭。keydown 在卡片上派发并冒泡到 document 焦点陷阱。
            let frame = settle(&mut app, &mut font, dpi);
            dispatch_key(&mut app, &frame, modal_card, "Escape");
            let frame = advance(&mut app, &mut font, dpi, 420);
            let value: Value = snapshot(&app);
            assert_eq!(frame.0.node_ids_with_class("n-modal-body-wrapper").len(), 0,
                "overlays esc closes the modal: {value} diag={}", app.diag());
            let value: Value = snapshot(&app);
            assert!(value["events"].as_array().unwrap().contains(&json!("esc")), "overlays esc event: {value}");
            assert!(value["events"].as_array().unwrap().contains(&json!("left")), "overlays after-leave after esc: {value}");
            assert_eq!(value["active"],json!(probe_id(&frame,"open")),"overlays Escape returns focus to the opener");
            save(&root, case, 2, width, height, &draw(&mut renderer, &mut font, &frame));
            println!("overlays-native: PASS case={case} phase=esc dark={dark} dpi={dpi}");

            // 阶段3：mask 点击关闭。mousedown+mouseup 落在卡片外（wrapper 上），
            // evtd clickoutside 陷阱在 document 上接住。
            let frame = settle(&mut app, &mut font, dpi);
            tap_probe(&mut app, &frame, "open");
            let frame = advance(&mut app, &mut font, dpi, 420);
            assert_eq!(frame.0.node_ids_with_class("n-modal-body-wrapper").len(), 1, "overlays modal reopened");
            let wrapper = frame.0.node_ids_with_class("n-modal-body-wrapper")[0];
            dispatch_at(&mut app, &frame, wrapper, "mousedown", 0.5, 0.02, dpi, json!({}));
            dispatch_at(&mut app, &frame, wrapper, "mouseup", 0.5, 0.02, dpi, json!({}));
            let frame = advance(&mut app, &mut font, dpi, 420);
            assert_eq!(frame.0.node_ids_with_class("n-modal-body-wrapper").len(), 0, "overlays mask click closes the modal");
            let value: Value = snapshot(&app);
            assert!(value["events"].as_array().unwrap().contains(&json!("left")), "overlays after-leave after mask click: {value}");
            save(&root, case, 3, width, height, &draw(&mut renderer, &mut font, &frame));
            println!("overlays-native: PASS case={case} phase=mask dark={dark} dpi={dpi}");

            // 阶段4：滑杆交互。rail 点击定值、document 级拖拽、键盘步进。
            let frame = settle(&mut app, &mut font, dpi);
            // Naive 以 handles 轨道（两端扣半个 thumb）计算百分比，不是外层 rail。
            let handles = subtree_id(&frame, "slider", "n-slider-handles");
            dispatch_at(&mut app, &frame, handles, "mousedown", 0.75, 0.5, dpi, json!({}));
            dispatch_at(&mut app, &frame, handles, "mouseup", 0.75, 0.5, dpi, json!({}));
            let frame = settle(&mut app, &mut font, dpi);
            let value: Value = snapshot(&app);
            assert_eq!(value["value"], json!(75), "overlays rail click sets the nearest value: {value}");
            let handle = subtree_id(&frame, "slider", "n-slider-handle-wrapper");
            assert_eq!(value["active"], json!(handle), "overlays host applies the requested handle focus: {value}");
            dispatch_at(&mut app, &frame, handles, "mousedown", 0.75, 0.5, dpi, json!({}));
            let frame = settle(&mut app, &mut font, dpi);
            // 移到 rail 外的页面，事件 target 不再是 slider；只有 document 拖拽监听可更新。
            dispatch_at(&mut app, &frame, handles, "mousemove", 0.25, 8.0, dpi, json!({}));
            let frame = settle(&mut app, &mut font, dpi);
            let value: Value = snapshot(&app);
            assert_eq!(value["value"], json!(25), "overlays document drag follows the moved pointer: {value}");
            dispatch_at(&mut app, &frame, handles, "mouseup", 0.25, 8.0, dpi, json!({}));
            dispatch_at(&mut app, &frame, handles, "mousemove", 0.9, 8.0, dpi, json!({ "buttons": 0 }));
            let frame = settle(&mut app, &mut font, dpi);
            let value: Value = snapshot(&app);
            assert_eq!(value["value"], json!(25), "overlays released drag no longer responds to document movement: {value}");
            dispatch_key(&mut app, &frame, handle, "ArrowLeft");
            let frame = settle(&mut app, &mut font, dpi);
            let value: Value = snapshot(&app);
            assert_eq!(value["value"], json!(24), "overlays focused keyboard step decrements: {value}");
            dispatch_key(&mut app, &frame, handle, "ArrowRight");
            let frame = settle(&mut app, &mut font, dpi);
            let value: Value = snapshot(&app);
            assert_eq!(value["value"], json!(25), "overlays focused keyboard step increments: {value}");
            let fill = subtree_id(&frame, "slider", "n-slider-rail__fill");
            let fill_rect = frame.1.rects[&fill];
            assert!(fill_rect.w < rail_rect.w * 0.35, "overlays fill tracks the reduced value: fill={fill_rect:?}");
            save(&root, case, 4, width, height, &draw(&mut renderer, &mut font, &frame));
            println!("overlays-native: PASS case={case} phase=slider dark={dark} dpi={dpi}");

            // 阶段5：禁用滑杆 + 堆叠模态 + 卸载清理。
            let frame = settle(&mut app, &mut font, dpi);
            let locked = probe_id(&frame, "locked");
            let locked_before = value["locked"].clone();
            dispatch_at(&mut app, &frame, locked, "mousedown", 0.9, 0.5, dpi, json!({}));
            dispatch_at(&mut app, &frame, locked, "mouseup", 0.9, 0.5, dpi, json!({}));
            let locked_handle = subtree_id(&frame, "locked", "n-slider-handle-wrapper");
            dispatch_key(&mut app, &frame, locked_handle, "ArrowRight");
            let frame = settle(&mut app, &mut font, dpi);
            let value: Value = snapshot(&app);
            assert_eq!(value["locked"], locked_before, "overlays disabled slider ignores the pointer: {value}");
            tap_probe(&mut app, &frame, "open");
            let frame = advance(&mut app, &mut font, dpi, 420);
            tap_probe(&mut app, &frame, "stack");
            let frame = advance(&mut app, &mut font, dpi, 420);
            assert_eq!(frame.0.node_ids_with_class("n-modal-body-wrapper").len(), 2, "overlays stacked modals coexist");
            let lower = probe_id(&frame, "close");
            let rect = frame.1.rects[&lower];
            let point = frame.1.transform(lower).point([rect.x + rect.w / 2.0, rect.y + rect.h / 2.0]);
            let hit = frame.1.hit_test_deep(&frame.0, point[0], point[1]).expect("overlays stacked hit");
            assert!(!descendants(&frame.0, lower).contains(&hit), "overlays top modal blocks the lower footer");
            tap_probe(&mut app, &frame, "stack-close");
            let frame = advance(&mut app, &mut font, dpi, 420);
            assert_eq!(frame.0.node_ids_with_class("n-modal-body-wrapper").len(), 1, "overlays top footer closes only its modal");
            assert!(texts(&frame, &mut font).iter().any(|text| text.contains("Modal body")), "overlays lower modal remains visible");
            tap_probe(&mut app, &frame, "close");
            let frame = advance(&mut app, &mut font, dpi, 420);
            assert!(frame.0.node_ids_with_class("n-modal-body-wrapper").is_empty(), "overlays lower footer closes the remaining modal");
            tap_probe(&mut app, &frame, "open");
            let frame = advance(&mut app, &mut font, dpi, 420);
            let wrapper = frame.0.node_ids_with_class("n-modal-body-wrapper")[0];
            dispatch_at(&mut app, &frame, wrapper, "mousedown", 0.5, 0.02, dpi, json!({}));
            dispatch_at(&mut app, &frame, wrapper, "mouseup", 0.5, 0.02, dpi, json!({}));
            let frame = advance(&mut app, &mut font, dpi, 420);
            assert!(frame.0.node_ids_with_class("n-modal-body-wrapper").is_empty(), "overlays all modals closed");
            save(&root, case, 5, width, height, &draw(&mut renderer, &mut font, &frame));
            app.unmount();
            app.sync();
            assert!(!app.frame_pending() && app.css_deadline().is_none(), "overlays unmount releases CSS frame work");
            assert_eq!(app.timer_wait_ms(), "-1", "overlays unmount releases JS timer work");
            app.host().frame_clock().advance(Duration::from_secs(1));
            assert_eq!(app.pump_timers(), 0, "overlays unmount cannot revive callback ops");
            assert!(app.tree().node_ids_with_class("n-slider").is_empty(), "overlays unmount releases the author tree");
            assert_eq!(app.diag(), r#"{"error":"","warn":""}"#, "overlays callbacks remain clean");
            println!("overlays-native: PASS case={case} phase=complete dark={dark} dpi={dpi} modal/slider/stack/cleanup");
            case += 1;
        }
    }
    println!("overlays-native: PASS cases={case} Vue/QuickJS/native-CSS/GPU/states");
    Ok(())
}

fn run_slider_drag(root: &Path, source: &str, css: &str, components: &str) -> Result<(), String> {
    let mut case = 0;
    for dark in [false, true] {
        for dpi in [1.0, 1.5, 2.0] {
            let host = VlineHost::from_source_with_clock(source, |_| {}, FrameClock::frozen());
            host.mount("mount", "", &json!({ "dark": dark }).to_string());
            let mut app = VlineApp::mounted(host, crabpad_runtime::vline::Tree::new());
            app.tree_mut().styles = StyleSet::new("", components, css, "");
            let mut font = FontSystem::new();
            let frame = settle(&mut app, &mut font, dpi);
            let handles = subtree_id(&frame, "slider", "n-slider-handles");
            dispatch_at(&mut app, &frame, handles, "mousedown", 0.09, 0.5, dpi, json!({}));
            let mut frame = advance(&mut app, &mut font, dpi, 420);
            let handle = subtree_id(&frame, "slider", "n-slider-handle-wrapper");
            let indicator = frame.0.node_ids_with_class("n-slider-handle-indicator")[0];
            let initial_handle = frame.1.visual_rect(handle).unwrap();
            let initial_indicator = frame.1.visual_rect(indicator).unwrap();
            let rail = frame.1.visual_rect(handles).unwrap();
            let mut renderer = Renderer::new_offscreen((960.0 * dpi) as u32, (640.0 * dpi) as u32);
            for value in [9, 10, 11, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 98, 99, 100, 99, 58, 57, 56, 10, 9] {
                dispatch_at(&mut app, &frame, handles, "mousemove", value as f32 / 100.0, 0.5, dpi, json!({}));
                frame = advance(&mut app, &mut font, dpi, 16);
                let actual_handle = frame.1.visual_rect(handle).unwrap();
                let actual_indicator = frame.1.visual_rect(indicator).unwrap();
                let snapshot = snapshot(&app);
                println!("slider-drag-sample: case={case} dark={dark} dpi={dpi} pointer={value} value={} handle={actual_handle:?} indicator={actual_indicator:?}", snapshot["value"]);
                assert_eq!(snapshot["value"], json!(value), "slider value must follow each real document move");
                assert_eq!(frame.0.node_ids_with_class("n-slider-handle-indicator"), [indicator], "dragging must retain one tooltip owner");
                assert!((actual_handle.y - initial_handle.y).abs() <= 1.0 && (actual_handle.h - initial_handle.h).abs() <= 1.0,
                    "slider handle must not bounce vertically during a horizontal drag: dpi={dpi} value={value} before={initial_handle:?} actual={actual_handle:?}");
                assert!((actual_indicator.y - initial_indicator.y).abs() <= 1.0 && (actual_indicator.h - initial_indicator.h).abs() <= 1.0,
                    "slider tooltip must not bounce vertically during a horizontal drag: dpi={dpi} value={value} before={initial_indicator:?} actual={actual_indicator:?}");
                let expected_center = rail.x + rail.w * value as f32 / 100.0;
                assert!((actual_handle.x + actual_handle.w / 2.0 - expected_center).abs() <= 1.0,
                    "slider handle center must follow the current value without a stale presentation");
                assert!((actual_indicator.x + actual_indicator.w / 2.0 - expected_center).abs() <= 1.5 * dpi,
                    "slider tooltip must follow the current handle center: dpi={dpi} value={value} expected={expected_center} indicator={actual_indicator:?}");
                assert!(frame.0.get(indicator).unwrap().style.opacity.is_none_or(|opacity| opacity == 1.0), "an active drag must not restart tooltip opacity");
                draw(&mut renderer, &mut font, &frame);
            }
            dispatch_at(&mut app, &frame, handles, "mouseup", 0.09, 0.5, dpi, json!({}));
            dispatch_at(&mut app, &frame, handles, "mousemove", 0.57, 0.5, dpi, json!({ "buttons": 0 }));
            let frame = advance(&mut app, &mut font, dpi, 420);
            assert_eq!(snapshot(&app)["value"], json!(9), "released pointer must not keep changing the value");
            assert_eq!(frame.1.visual_rect(handle).unwrap().y, initial_handle.y);
            assert_eq!(app.diag(), r#"{"error":"","warn":""}"#);
            app.unmount();
            println!("slider-drag-native: PASS case={case} dark={dark} dpi={dpi} continuous/value/handle/tooltip/owner/GPU/release");
            case += 1;
        }
    }
    println!("slider-drag-native: PASS cases={case}");
    Ok(())
}

fn main() {
    let mut args = std::env::args().skip(1);
    let token = args.next().expect("overlays fixture token");
    let negative = args.next();
    assert!(args.next().is_none(), "unexpected overlays arguments");
    thread::Builder::new().stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let root = fixture_root(&token).unwrap();
            let source = input(&root, "overlays.cjs").unwrap();
            let css = input(&root, "author.tbl").unwrap();
            let components = include_str!("../../crates/crabpad-runtime/src/vline/native-naive.tbl");
            run(&root, &source, &css, components, negative.as_deref()).unwrap();
        }).unwrap().join().unwrap();
}

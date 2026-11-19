//! 控件矩阵第二批：NInput/textarea 的真实 Vue/QuickJS/native CSS/GPU 焦点与
//! 输入验证（明暗 × DPI 1/1.5/2，六阶段）。结构与 controls.rs 同构；键盘编辑
//! 契约（grapheme/undo/选择）由 native bin 单测持有，本夹具只把宿主 input 通
//! 道（focus/commit 载荷与 bin `focus_node`/`commit_input` 同形）接到真实
//! NInput 上，验证组件侧状态机、v-model 往返与绘制。不测活窗键盘/IME。

use std::{path::{Component, Path, PathBuf}, thread};
use std::time::Duration;
use cosmic_text::{Affinity, FontSystem, SwashCache};
use crabpad_runtime::input::{focusable, InputAction, TextInput};
use crabpad_runtime::render::{Renderer, Scene, SceneDraw};
use crabpad_runtime::vline::{VlineApp, VLayout, StyleSet, host::{FrameClock, VlineHost},
    paint::{paint_with_form_traced, to_line_spec, FormPaint, PaintOp, Painted}, sheet::ThemeKind};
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
    if !token.starts_with("inputs-e2e-") || token.len() > 96
        || !token.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-') { return Err("expected inputs-e2e directory identifier, not a path".into()); }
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
    if !matches!(name, "inputs.cjs" | "author.tbl") { return Err("unexpected fixture input".into()); }
    let path = root.join(name);
    plain(&path)?;
    if !path.is_file() || path.canonicalize().map_err(|e| e.to_string())?.parent() != Some(root) { return Err("fixture input outside root".into()); }
    String::from_utf8(crabpad_runtime::render::image::read_bounded(&path, 4 * 1024 * 1024)?).map_err(|e| e.to_string())
}

fn settle(app: &mut VlineApp, font: &mut FontSystem, dpi: f32) -> (crabpad_runtime::vline::Tree, VLayout) {
    let clock = app.host().frame_clock();
    for _ in 0..8 {
        app.pump_timers();
        let now = clock.now();
        let mut tree = app.tree().clone();
        if app.resolve_frame_styles(&mut tree, ThemeKind::Light, 960.0, 640.0, dpi,
            &Default::default(), Default::default(), Some(now)) > 0 { continue; }
        let layout = match VLayout::build_with_font(&tree, 960.0 * dpi, 640.0 * dpi, Some(font)) {
            Some(layout) => layout,
            None => panic!("inputs taffy layout failed: root={:?} nodes={} diag={}",
                tree.root, tree.nodes.len(), app.diag()),
        };
        let raw = app.frame_rects_json_at(&tree, &layout, 960.0 * dpi, 640.0 * dpi, dpi, Some(now));
        if app.set_rects(&raw) == 0 { return (tree, layout); }
    }
    panic!("inputs geometry and callbacks did not settle: diag={}", app.diag());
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
        .unwrap_or_else(|| panic!("inputs probe missing: {name}"))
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
        .unwrap_or_else(|| panic!("inputs subtree class missing: {class}"))
}
fn tap(app: &mut VlineApp, frame: &(crabpad_runtime::vline::Tree, VLayout), id: u32) {
    let rect = frame.1.rects[&id];
    let point = frame.1.transform(id).point([rect.x + rect.w / 2.0, rect.y + rect.h / 2.0]);
    let hit = frame.1.hit_test_deep(&frame.0, point[0], point[1]).expect("inputs deep hit");
    let mut target = hit;
    while frame.0.get(target).is_some_and(|node| node.kind == crabpad_runtime::vline::tree::Kind::Text) {
        match frame.0.get(target).and_then(|node| node.parent) { Some(parent) => target = parent, None => break }
    }
    assert!(descendants(&frame.0, id).contains(&target) || target == id,
        "inputs hit={hit} target={target} expected subtree={id}");
    app.tap(target, "click", point[0], point[1]);
}
fn tap_probe(app: &mut VlineApp, frame: &(crabpad_runtime::vline::Tree, VLayout), name: &str) {
    tap(app, frame, probe_id(frame, name));
}
fn paint_frame(frame: &(crabpad_runtime::vline::Tree, VLayout), font: &mut FontSystem, form: Option<FormPaint>) -> Painted {
    paint_with_form_traced(&frame.0, &frame.1, font, form.as_ref(), None)
}
fn draw_painted(renderer: &mut Renderer, font: &mut FontSystem, painted: &Painted) -> Vec<u8> {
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
fn draw(renderer: &mut Renderer, font: &mut FontSystem, frame: &(crabpad_runtime::vline::Tree, VLayout)) -> Vec<u8> {
    let painted = paint_frame(frame, font, None);
    draw_painted(renderer, font, &painted)
}
fn save(root: &Path, case: usize, phase: usize, width: u32, height: u32, pixels: &[u8]) {
    assert!(case < 6 && phase < 6, "unexpected inputs output index");
    plain(root).unwrap();
    let file = std::fs::OpenOptions::new().write(true).create_new(true)
        .open(root.join(format!("inputs-{case}-{phase}.png"))).unwrap();
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgba); encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().unwrap().write_image_data(pixels).unwrap();
}
fn texts(frame: &(crabpad_runtime::vline::Tree, VLayout), font: &mut FontSystem) -> Vec<String> {
    paint_frame(frame, font, None).texts.into_iter().map(|draw| draw.text).collect()
}
fn snapshot(app: &VlineApp) -> Value {
    serde_json::from_str(&app.call_str_ret("snapshot")).expect("inputs fixture snapshot")
}
/// 可见底色 = 沿祖先收集全部非透明背景后自外向内合成（input el 自身透明，
/// 焦点态根上还有 alpha 0.1 的焦点色叠加，取单层会算错对比方向）。
fn visible_backdrop(frame: &(crabpad_runtime::vline::Tree, VLayout), id: u32) -> [f32; 3] {
    let mut layers = Vec::new();
    for node_id in frame.0.ancestors_inclusive(id) {
        if let Some(node) = frame.0.get(node_id) {
            if let Some(background) = node.style.background {
                if background[3] > 0.0 { layers.push(background); }
            }
        }
    }
    let mut backdrop = [1.0f32, 1.0, 1.0];
    for layer in layers.iter().rev() {
        for channel in 0..3 {
            backdrop[channel] = layer[channel] * layer[3] + backdrop[channel] * (1.0 - layer[3]);
        }
    }
    backdrop
}

/// 宿主焦点权威的最小镜像：与 bin `focus_node` 同形的载荷与顺序
/// （blur/focusout → focus/focusin），可聚焦性用共享 `focusable` 判定。
#[derive(Debug)]
struct FormFocus { id: u32, input: TextInput, read_only: bool }
fn focus_input(app: &mut VlineApp, tree: &crabpad_runtime::vline::Tree, current: &mut Option<FormFocus>, id: u32) {
    assert!(focusable(tree, id), "inputs focusable gate rejected #{id}");
    if let Some(previous) = current.take() {
        for kind in ["blur", "focusout"] {
            app.call_str_ret_arg("input", &json!({ "id": previous.id, "type": kind, "relatedTargetId": id }).to_string());
        }
    }
    let node = tree.get(id).unwrap_or_else(|| panic!("inputs focus target #{id} vanished"));
    let read_only = ["readonly", "readOnly"].iter().any(|name| node.prop(name).is_some_and(|value| value != "false"));
    *current = Some(FormFocus { id, input: TextInput::new(node.prop("__inputValue").or_else(|| node.prop("value")).unwrap_or("").to_string()), read_only });
    for kind in ["focus", "focusin"] {
        app.call_str_ret_arg("input", &json!({ "id": id, "type": kind, "relatedTargetId": Value::Null }).to_string());
    }
}
fn blur_input(app: &mut VlineApp, current: &mut Option<FormFocus>) {
    if let Some(previous) = current.take() {
        for kind in ["blur", "focusout"] {
            app.call_str_ret_arg("input", &json!({ "id": previous.id, "type": kind, "relatedTargetId": Value::Null }).to_string());
        }
    }
}
/// 与 bin `key()` 同合同：编辑动作只在真正改变时才提交（浏览器 readonly
/// 不产生 input 事件）。
fn edit(app: &mut VlineApp, form: &mut FormFocus, action: InputAction, disabled: bool) -> bool {
    let changed = form.input.apply(action, disabled, form.read_only);
    if changed {
        let payload = json!({ "id": form.id, "text": form.input.text(), "composing": false, "type": "input" });
        app.call_str_ret_arg("input", &payload.to_string());
    }
    changed
}
fn form_paint(form: &FormFocus) -> FormPaint {
    FormPaint { id: form.id, text: form.input.text(), caret: form.input.text().len(), preedit: "", caret_on: true }
}

fn run(root: &Path, source: &str, css: &str, components: &str, negative: Option<&str>) -> Result<(), String> {
    let selector = match negative {
        None => None,
        Some("--without-input-rules") => Some("n-input"),
        Some(_) => return Err("unknown inputs negative control".into()),
    };
    let mut removed = 0;
    let components = components.lines().filter(|line| {
        let rejected = selector.is_some_and(|selector| line.split('\t').nth(1)
            .is_some_and(|chain| chain.contains(selector)));
        if rejected { removed += 1; }
        !rejected
    }).collect::<Vec<_>>().join("\n");
    if let Some(selector) = selector {
        if removed == 0 { return Err(format!("inputs negative removed no rules for {selector}")); }
        println!("inputs-native: negative selector={selector} removed={removed}");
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
            assert!(app.tree().root.is_some(), "inputs mount produced no ops");
            app.tree_mut().styles = StyleSet::new("", &components, css, "");
            // 上游 input 主题：borderFocus = 1px solid primaryColorHover
            //（light #36ad6a / dark #7fe7c4）。
            let focus_border = if dark { [127.0, 231.0, 196.0] } else { [54.0, 173.0, 106.0] };

            // 阶段0：初始渲染。四只 NInput（含 textarea/disabled 变体）、占位符
            // 上屏、边框颜色与主题一致。
            let frame = settle(&mut app, &mut font, dpi);
            assert_eq!(frame.0.node_ids_with_class("n-input").len(), 4, "inputs four NInput roots: dark={dark} dpi={dpi}");
            assert_eq!(frame.0.node_ids_with_class("n-input--textarea").len(), 1, "inputs textarea variant");
            assert_eq!(frame.0.node_ids_with_class("n-input--disabled").len(), 1, "inputs disabled variant");
            let main_root = probe_id(&frame, "main");
            let main_el = subtree_id(&frame, "main", "n-input__input-el");
            let border = subtree_id(&frame, "main", "n-input__border");
            let border_style = frame.0.get(border).unwrap().style.border_color
                .unwrap_or_else(|| panic!("inputs main border color unresolved"));
            // 上游 input 主题基础 border：light = rgb(224,224,230)；dark = 字面
            // `1px solid #0000`（暗色靠底色对比，边框只在 hover/focus 着色）。
            let (base_border, base_alpha): ([f32; 3], f32) = if dark {
                ([0.0, 0.0, 0.0], 0.0)
            } else {
                ([224.0, 224.0, 230.0], 1.0)
            };
            assert_eq!([border_style[0] * 255.0, border_style[1] * 255.0, border_style[2] * 255.0, border_style[3]],
                [base_border[0], base_border[1], base_border[2], base_alpha],
                "inputs main border upstream color: actual={border_style:?} expected={base_border:?} alpha={base_alpha}");
            {
                let painted = texts(&frame, &mut font);
                for placeholder in ["Type here", "Notes", "Disabled"] {
                    assert!(painted.iter().any(|drawn| drawn.contains(placeholder)), "inputs placeholder {placeholder}");
                }
            }
            let state_border = subtree_id(&frame, "main", "n-input__state-border");
            let unfocused_state = frame.0.get(state_border).unwrap().style.border_color
                .unwrap_or_else(|| panic!("inputs state border unresolved"));
            let initial_pixels = draw(&mut renderer, &mut font, &frame);
            save(&root, case, 0, width, height, &initial_pixels);
            println!("inputs-native: PASS case={case} phase=initial dark={dark} dpi={dpi}");

            // 阶段1：焦点。宿主 input 通道送 focus/focusin → NInput focus 态、
            // state-border 换焦点色、活动元素落位、占位符与 caret 同帧。
            let mut form: Option<FormFocus> = None;
            let frame = settle(&mut app, &mut font, dpi);
            tap_probe(&mut app, &frame, "main");
            let frame = settle(&mut app, &mut font, dpi);
            focus_input(&mut app, &frame.0, &mut form, main_el);
            // 上游给 border-color/box-shadow/background 都声明了 .3s 过渡：
            // 聚焦第一帧是过渡起点（透明），必须越过过渡再断言焦点色。
            let frame = advance(&mut app, &mut font, dpi, 352);
            assert!(has_class(&frame.0, main_root, "n-input--focus"), "inputs focus class after host focus event");
            let value: Value = snapshot(&app);
            assert!(value["active"].as_str().unwrap_or("").contains("n-input__input-el"), "inputs active element after focus: {value}");
            assert_eq!(value["events"], json!(["focus:main"]), "inputs focus event ledger: {value} diag={}", app.diag());
            if std::env::var("CRABPAD_INPUTS_DIAG").is_ok() {
                let root_node = frame.0.get(main_root).unwrap();
                let vars: Vec<String> = root_node.inline_style.iter()
                    .filter(|(key, _)| key.starts_with("--"))
                    .map(|(key, value)| format!("{key}={value}"))
                    .collect();
                eprintln!("inputs-diag: root-vars={vars:?}");
                let state_node = frame.0.get(state_border).unwrap();
                eprintln!("inputs-diag: state-border border_color={:?} inline={:?}",
                    state_node.style.border_color, state_node.inline_style);
            }
            let focused_state = frame.0.get(state_border).unwrap().style.border_color
                .unwrap_or_else(|| panic!("inputs focused state border unresolved"));
            for channel in 0..3 {
                assert!((focused_state[channel] * 255.0 - focus_border[channel]).abs() <= 2.0,
                    "inputs state-border focus color: actual={:?} expected={focus_border:?}", [focused_state[0] * 255.0, focused_state[1] * 255.0, focused_state[2] * 255.0]);
            }
            assert!(focused_state != unfocused_state, "inputs state-border must change with focus");
            let focused_painted = paint_frame(&frame, &mut font, form.as_ref().map(form_paint));
            let content = frame.1.rects[&main_el];
            // caret 特征：宽 2 物理px、α≥0.9、位于内容盒内（焦点色断言已在
            // state-border 上证明焦点规则生效，这里不数 quad 总量——背景过渡
            // 等也会增删 quad，数量判据过脆）。
            let caret = focused_painted.quads.iter().find(|quad| {
                let [qx, qy, qw, qh] = quad.rect;
                (qw - 2.0).abs() < 0.01 && qh > 10.0 * dpi && quad.color[3] >= 0.9
                    && qx >= content.x && qx + qw <= content.x + content.w
                    && qy >= content.y && qy + qh <= content.y + content.h
            }).unwrap_or_else(|| panic!("inputs focused paint must draw the caret inside the content box: content={content:?} quads={}",
                focused_painted.quads.iter().map(|q| format!("{:?}", q.rect)).collect::<Vec<_>>().join(",")));
            if std::env::var("CRABPAD_INPUTS_DIAG").is_ok() {
                let near: Vec<String> = focused_painted.quads.iter().enumerate()
                    .filter(|(_, quad)| quad.rect[0] < 70.0 && quad.rect[0] + quad.rect[2] > 30.0)
                    .map(|(index, quad)| format!("#{index} rect={:?} color={:?}",
                        quad.rect, quad.color))
                    .collect();
                eprintln!("inputs-diag: quads-near-caret={near:?}");
            }
            let focused_pixels = draw_painted(&mut renderer, &mut font, &focused_painted);
            save(&root, case, 1, width, height, &focused_pixels);
            {
                // GPU：caret 中心必须是墨水（前景色），不是输入框底色
                let [qx, qy, qw, qh] = caret.rect;
                let cx = (qx + qw / 2.0) as u32;
                let cy = (qy + qh / 2.0) as u32;
                let at = ((cy * width + cx) * 4) as usize;
                let scan: Vec<String> = (cx.saturating_sub(3)..(cx + 4).min(width - 1)).map(|x| {
                    let s = ((cy * width + x) * 4) as usize;
                    format!("{x}:{:?}", &focused_pixels[s..s + 3])
                }).collect();
                let caret_index = focused_painted.quads.iter().position(|quad| std::ptr::eq(quad, caret)).unwrap_or(usize::MAX);
                let order_tail: Vec<String> = focused_painted.order.iter()
                    .skip_while(|op| !matches!(op, PaintOp::Quad(index) if *index == caret_index))
                    .take(4).map(|op| format!("{op:?}")).collect();
                // GPU：caret 像素 ≈ 值文本前景色，且与输入框底色有真实对比
                //（暗色主题 caret 是亮的、light 是暗的，不能按明暗假设方向）。
                let el = frame.0.get(main_el).unwrap();
                let value_color = el.style.color.unwrap_or_else(|| panic!("inputs value color unresolved"));
                let backdrop = visible_backdrop(&frame, main_el);
                assert!(value_color.iter().take(3).zip(backdrop).all(|(a, b)| (a - b).abs() > 0.2),
                    "inputs caret contrast premise: value={value_color:?} backdrop={backdrop:?}");
                assert!(caret.color.iter().take(3).zip(value_color).all(|(a, b)| (a - b).abs() < 0.01),
                    "inputs caret must follow the value text color: caret={:?} value={value_color:?}", caret.color);
                assert!(focused_pixels[at..at + 3].iter().zip(value_color.iter().map(|c| c * 255.0)).all(|(a, b)| (*a as f32 - b).abs() <= 60.0),
                    "inputs caret GPU ink: pixel={:?} at=({cx},{cy}) caret_rect=({qx},{qy},{qw},{qh}) caret_index={caret_index} order_tail={order_tail:?} scan={scan:?}",
                    &focused_pixels[at..at + 3]);
            }
            println!("inputs-native: PASS case={case} phase=focus dark={dark} dpi={dpi}");

            // 阶段2：输入与 v-model 往返。Insert+commit → 作者 ref 与 el.value
            // 同步；blur 后未聚焦绘制仍显示值、占位符让位。
            let active = form.as_mut().unwrap();
            assert!(edit(&mut app, active, InputAction::Insert("Hi 好"), false), "inputs insert must change the empty value");
            let frame = settle(&mut app, &mut font, dpi);
            let value: Value = snapshot(&app);
            assert_eq!(value["name"], json!("Hi 好"), "inputs v-model round trip: {value} diag={}", app.diag());
            assert_eq!(value["events"].as_array().map(|events| events.len()), Some(2), "inputs input event after insert: {value}");
            let focused_painted = paint_frame(&frame, &mut font, form.as_ref().map(form_paint));
            assert!(focused_painted.texts.iter().any(|draw| draw.text.contains("Hi")), "inputs focused text paint");
            assert!(focused_painted.texts.iter().any(|draw| draw.text.contains("好")), "inputs focused non-ascii glyph paint");
            blur_input(&mut app, &mut form);
            let frame = settle(&mut app, &mut font, dpi);
            assert!(!has_class(&frame.0, main_root, "n-input--focus"), "inputs focus class released after blur");
            let painted = texts(&frame, &mut font);
            assert!(painted.iter().any(|drawn| drawn.contains("Hi 好")), "inputs unfocused value paint from __inputValue");
            assert!(!painted.iter().any(|drawn| drawn.contains("Type here")), "inputs placeholder yields to the value");
            let typed_pixels = draw(&mut renderer, &mut font, &frame);
            {
                // GPU：内容盒里必须有字形墨水（值文本上屏，不只是树侧声明）。
                // 墨水 = 与可见底色逐通道差 >60 的像素。
                let rect = frame.1.rects[&main_el];
                let background = visible_backdrop(&frame, main_el);
                let mut ink = 0;
                for y in (rect.y.max(0.0) as u32)..((rect.y + rect.h).min(height as f32) as u32) {
                    for x in (rect.x.max(0.0) as u32)..((rect.x + rect.w).min(width as f32) as u32) {
                        let at = ((y * width + x) * 4) as usize;
                        if typed_pixels[at..at + 3].iter().zip(background).any(|(value, expected)| (*value as f32 - expected * 255.0).abs() > 60.0) { ink += 1; }
                    }
                }
                assert!(ink as f32 > 20.0 * dpi, "inputs typed value GPU ink: ink={ink} dpi={dpi}");
            }
            save(&root, case, 2, width, height, &typed_pixels);
            println!("inputs-native: PASS case={case} phase=typed dark={dark} dpi={dpi}");

            // 阶段3：编辑动作。退格按字素删（'好' 整体消失）；全选替换覆盖旧值；
            // 重新聚焦保持活动元素。
            focus_input(&mut app, &frame.0, &mut form, main_el);
            let active = form.as_mut().unwrap();
            assert!(edit(&mut app, active, InputAction::DeleteBackward, false), "inputs backspace must change the value");
            let frame = settle(&mut app, &mut font, dpi);
            let value: Value = snapshot(&app);
            assert_eq!(value["name"], json!("Hi "), "inputs backspace removes the whole grapheme: {value}");
            let active = form.as_mut().unwrap();
            let length = active.input.text().len();
            active.input.select_position(0, length, Affinity::After);
            assert!(edit(&mut app, active, InputAction::Insert("Yo"), false), "inputs selection replace must change the value");
            let frame = settle(&mut app, &mut font, dpi);
            let value: Value = snapshot(&app);
            assert_eq!(value["name"], json!("Yo"), "inputs select-all replace: {value}");
            assert!(value["active"].as_str().unwrap_or("").contains("n-input__input-el"), "inputs refocus keeps the active element: {value}");
            save(&root, case, 3, width, height, &draw(&mut renderer, &mut font, &frame));
            println!("inputs-native: PASS case={case} phase=editing dark={dark} dpi={dpi}");

            // 阶段4：禁用/只读。禁用不可聚焦；只读可聚焦但编辑被拒且无 input 事件。
            blur_input(&mut app, &mut form);
            let frame = settle(&mut app, &mut font, dpi);
            let locked_el = subtree_id(&frame, "locked", "n-input__input-el");
            assert!(!focusable(&frame.0, locked_el), "inputs disabled input must not be focusable");
            let frozen_root = probe_id(&frame, "frozen");
            let frozen_el = subtree_id(&frame, "frozen", "n-input__input-el");
            assert!(focusable(&frame.0, frozen_el), "inputs readonly input stays focusable");
            focus_input(&mut app, &frame.0, &mut form, frozen_el);
            let frame = settle(&mut app, &mut font, dpi);
            assert!(has_class(&frame.0, frozen_root, "n-input--focus"), "inputs readonly input takes the focus class");
            let value: Value = snapshot(&app);
            assert!(value["events"].as_array().unwrap().contains(&json!("focus:frozen")), "inputs readonly focus event: {value} diag={}", app.diag());
            let active = form.as_mut().unwrap();
            assert!(!edit(&mut app, active, InputAction::Insert("nope"), false), "inputs readonly insert must be rejected");
            let frame = settle(&mut app, &mut font, dpi);
            let value: Value = snapshot(&app);
            assert_eq!(value["name"], json!("Yo"), "inputs readonly cannot change the author value: {value}");
            assert!(!value["events"].as_array().unwrap().contains(&json!("input:frozen")), "inputs readonly fires no input event: {value}");
            assert_eq!(value["notes"], json!(""), "inputs textarea untouched so far: {value}");
            save(&root, case, 4, width, height, &draw(&mut renderer, &mut font, &frame));
            println!("inputs-native: PASS case={case} phase=guarded dark={dark} dpi={dpi}");

            // 阶段5：textarea 多行值 + 卸载清理。
            blur_input(&mut app, &mut form);
            let frame = settle(&mut app, &mut font, dpi);
            let notes_el = subtree_id(&frame, "notes", "n-input__textarea-el");
            focus_input(&mut app, &frame.0, &mut form, notes_el);
            let active = form.as_mut().unwrap();
            assert!(edit(&mut app, active, InputAction::Insert("行一\n行二"), false), "inputs textarea insert must change the value");
            let frame = settle(&mut app, &mut font, dpi);
            let value: Value = snapshot(&app);
            assert_eq!(value["notes"], json!("行一\n行二"), "inputs textarea v-model round trip: {value}");
            {
                let focused_painted = paint_frame(&frame, &mut font, form.as_ref().map(form_paint));
                let rows: Vec<&str> = focused_painted.texts.iter().map(|draw| draw.text.as_str()).collect();
                assert!(rows.iter().any(|text| text.contains("行一")), "inputs textarea first line paint: {rows:?}");
                assert!(rows.iter().any(|text| text.contains("行二")), "inputs textarea second line paint: {rows:?}");
            }
            save(&root, case, 5, width, height, &draw(&mut renderer, &mut font, &frame));
            blur_input(&mut app, &mut form);
            app.unmount();
            app.sync();
            assert!(!app.frame_pending() && app.css_deadline().is_none(), "inputs unmount releases CSS frame work");
            assert_eq!(app.timer_wait_ms(), "-1", "inputs unmount releases JS timer work");
            app.host().frame_clock().advance(Duration::from_secs(1));
            assert_eq!(app.pump_timers(), 0, "inputs unmount cannot revive callback ops");
            assert!(app.tree().node_ids_with_class("n-input").is_empty(), "inputs unmount releases the author tree");
            assert_eq!(app.diag(), r#"{"error":"","warn":""}"#, "inputs callbacks remain clean");
            println!("inputs-native: PASS case={case} phase=complete dark={dark} dpi={dpi} focus/edit/guard/cleanup");
            case += 1;
        }
    }
    println!("inputs-native: PASS cases={case} Vue/QuickJS/native-CSS/GPU/states");
    Ok(())
}

fn main() {
    let mut args = std::env::args().skip(1);
    let token = args.next().expect("inputs fixture token");
    let negative = args.next();
    assert!(args.next().is_none(), "unexpected inputs arguments");
    thread::Builder::new().stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let root = fixture_root(&token).unwrap();
            let source = input(&root, "inputs.cjs").unwrap();
            let css = input(&root, "author.tbl").unwrap();
            let components = include_str!("../../crates/crabpad-runtime/src/vline/native-naive.tbl");
            run(&root, &source, &css, components, negative.as_deref()).unwrap();
        }).unwrap().join().unwrap();
}

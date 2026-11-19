//! 控件矩阵第一批：Button/Card/Tag/Checkbox/Radio/Switch 的真实 Vue/QuickJS/
//! native CSS/GPU 渲染与交互验证（明暗 × DPI 1/1.5/2，六阶段）。
//! 驱动结构与 notification.rs 同构：冻结 FrameClock 收敛、data-probe 命中、
//! GPU 采样、规则删除负控。不测活窗鼠标/键盘——那些走产品窗路径另批验收。

use std::{path::{Component, Path, PathBuf}, thread};
use std::time::Duration;
use cosmic_text::{FontSystem, SwashCache};
use crabpad_runtime::render::{Renderer, Scene, SceneDraw};
use crabpad_runtime::vline::{VlineApp, VLayout, StyleSet, host::{FrameClock, VlineHost}, paint::{paint, to_line_spec, PaintOp}, sheet::ThemeKind};
use serde_json::json;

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
    if !token.starts_with("controls-e2e-") || token.len() > 96
        || !token.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-') { return Err("expected controls-e2e directory identifier, not a path".into()); }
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
    if !matches!(name, "controls.cjs" | "author.tbl") { return Err("unexpected fixture input".into()); }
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
            None => {
                let shape: Vec<String> = tree.nodes.iter().flatten().take(24).map(|node|
                    format!("{}[{}]c={:?}", node.tag, node.prop("class").unwrap_or(""), node.children.len())).collect();
                panic!("controls taffy layout failed: root={:?} nodes={} shape={shape:?} diag={}",
                    tree.root, tree.nodes.len(), app.diag());
            }
        };
        let raw = app.frame_rects_json_at(&tree, &layout, 960.0 * dpi, 640.0 * dpi, dpi, Some(now));
        if app.set_rects(&raw) == 0 { return (tree, layout); }
    }
    panic!("controls geometry and callbacks did not settle: root={:?} nodes={} diag={}",
        app.tree().root, app.tree().nodes.len(), app.diag());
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
        .unwrap_or_else(|| panic!("controls probe missing: {name}"))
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
        .unwrap_or_else(|| panic!("controls subtree class missing: {class}"))
}
fn tap(app: &mut VlineApp, frame: &(crabpad_runtime::vline::Tree, VLayout), id: u32) {
    tap_at(app, frame, id, 0.5, 0.5);
}
fn tap_at(app: &mut VlineApp, frame: &(crabpad_runtime::vline::Tree, VLayout), id: u32, fx: f32, fy: f32) {
    let rect = frame.1.rects[&id];
    let point = frame.1.transform(id).point([rect.x + rect.w * fx, rect.y + rect.h * fy]);
    // 组合控件（checkbox/switch/radio 根含 onClick，命中点落在子节点上）走 deep-hit，
    // click 沿假 DOM 冒泡到根处理器——与产品 click 派发同一合同。
    if std::env::var("CRABPAD_CONTROLS_DIAG").is_ok() {
        let probes: Vec<String> = frame.0.nodes.iter().enumerate().filter_map(|(id, node)| {
            let node = node.as_ref()?;
            let probe = node.prop("data-probe")?;
            Some(format!("{}={}{}", id, probe, node.tag))
        }).collect();
        eprintln!("controls-diag: probes={probes:?}");
    }
    let hit = frame.1.hit_test_deep(&frame.0, point[0], point[1]).expect("controls deep hit");
    // 产品指针合同：文本命中映射到元素目标再派发（裸文本节点在假 DOM 事件链上
    // 不携带监听器路径），见 pointer_host_hover_uses_element_targets_even_on_text。
    let mut target = hit;
    while frame.0.get(target).is_some_and(|node| node.kind == crabpad_runtime::vline::tree::Kind::Text) {
        match frame.0.get(target).and_then(|node| node.parent) { Some(parent) => target = parent, None => break }
    }
    let describe = |id: u32| {
        let label = frame.0.get(id).map(|node|
            format!("{}[{}]", node.tag, node.prop("class").unwrap_or("")))
            .unwrap_or_else(|| format!("#{id}"));
        format!("{label} rect={:?}", frame.1.rects.get(&id))
    };
    assert!(descendants(&frame.0, id).contains(&target) || target == id,
        "controls hit={hit}({}) tap_point={point:?} target={target}({}) expected subtree={id}({})",
        describe(hit), describe(target), describe(id));
    app.tap(target, "click", point[0], point[1]);
}
fn tap_probe(app: &mut VlineApp, frame: &(crabpad_runtime::vline::Tree, VLayout), name: &str) {
    tap(app, frame, probe_id(frame, name));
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
    assert!(case < 6 && phase < 6, "unexpected controls output index");
    plain(root).unwrap();
    let file = std::fs::OpenOptions::new().write(true).create_new(true)
        .open(root.join(format!("controls-{case}-{phase}.png"))).unwrap();
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgba); encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().unwrap().write_image_data(pixels).unwrap();
}
fn gpu_at(frame: &(crabpad_runtime::vline::Tree, VLayout), id: u32, fx: f32, fy: f32, pixels: &[u8], width: u32) -> [u8; 3] {
    let rect = frame.1.rects[&id];
    let point = frame.1.transform(id).point([rect.x + rect.w * fx, rect.y + rect.h * fy]);
    assert!(point.iter().all(|value| value.is_finite()) && point[0] >= 0.0 && point[0] < width as f32
        && point[1] >= 0.0 && point[1] < (pixels.len() / 4 / width as usize) as f32, "controls sample outside image: {point:?}");
    let start = ((point[1] as u32 * width + point[0] as u32) * 4) as usize;
    [pixels[start], pixels[start + 1], pixels[start + 2]]
}
// 采样点必须避开覆盖件：checkbox/radio 中心是对勾/内圆，switch 端部是白色旋钮。
fn assert_fill(frame: &(crabpad_runtime::vline::Tree, VLayout), id: u32, fx: f32, fy: f32, pixels: &[u8], width: u32,
    expected: [f32; 3], label: &str) {
    let style = frame.0.get(id).unwrap().style.background
        .unwrap_or_else(|| panic!("controls {label} has no resolved background"));
    for channel in 0..3 {
        assert!((style[channel] * 255.0 - expected[channel]).abs() <= 1.0,
            "controls {label} upstream color: actual={:?} expected={expected:?}", [style[0] * 255.0, style[1] * 255.0, style[2] * 255.0]);
    }
    let actual = gpu_at(frame, id, fx, fy, pixels, width);
    for channel in 0..3 {
        assert!((actual[channel] as f32 - expected[channel]).abs() <= 3.0,
            "controls {label} GPU fill: actual={actual:?} expected={expected:?} channel={channel}");
    }
}
fn texts(frame: &(crabpad_runtime::vline::Tree, VLayout), font: &mut FontSystem) -> Vec<String> {
    paint(&frame.0, &frame.1, font).texts.into_iter().map(|draw| draw.text).collect()
}

fn run(root: &Path, source: &str, css: &str, components: &str, negative: Option<&str>) -> Result<(), String> {
    let selector = match negative {
        None => None,
        Some("--without-checkbox") => Some("n-checkbox"),
        Some("--without-radio-shadow") => Some("n-radio__dot--checked"),
        Some(_) => return Err("unknown controls negative control".into()),
    };
    let mut removed = 0;
    let components = components.lines().filter(|line| {
        let rejected = selector.is_some_and(|selector| line.split('\t').nth(1)
            .is_some_and(|chain| chain.contains(selector)));
        if rejected { removed += 1; }
        !rejected
    }).collect::<Vec<_>>().join("\n");
    if let Some(selector) = selector {
        if removed == 0 { return Err(format!("controls negative removed no rules for {selector}")); }
        println!("controls-native: negative selector={selector} removed={removed}");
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
            assert!(app.tree().root.is_some(), "controls mount produced no ops");
            app.tree_mut().styles = StyleSet::new("", &components, css, "");
            let primary = if dark { [99.0, 226.0, 183.0] } else { [24.0, 160.0, 88.0] };
            let card = if dark { [24.0, 24.0, 28.0] } else { [255.0; 3] };

            let frame = settle(&mut app, &mut font, dpi);
            assert_eq!(frame.0.node_ids_with_class("n-card").len(), 1, "controls card renders: dark={dark} dpi={dpi}");
            assert_eq!(frame.0.node_ids_with_class("n-button").len(), 3, "three naive buttons");
            assert_eq!(frame.0.node_ids_with_class("n-checkbox").len(), 3, "three checkboxes");
            assert_eq!(frame.0.node_ids_with_class("n-switch").len(), 2, "two switches");
            assert_eq!(frame.0.node_ids_with_class("n-radio").len(), 2, "two radios");
            assert_eq!(frame.0.node_ids_with_class("n-tag").len(), 3, "three tags");
            assert_eq!(frame.0.node_ids_with_class("n-button--disabled").len(), 1, "disabled button carries the class");
            assert_eq!(frame.0.node_ids_with_class("n-button--loading").len(), 1, "loading button carries the class");
            assert_eq!(frame.0.node_ids_with_class("n-checkbox--indeterminate").len(), 1, "indeterminate checkbox");
            assert_eq!(frame.0.node_ids_with_class("n-switch--active").len(), 1, "one value-true switch starts active");
            let card_id = frame.0.node_ids_with_class("n-card")[0];
            {
                let painted_texts = texts(&frame, &mut font);
                assert!(painted_texts.iter().any(|text| text.contains("Native controls")), "card header text");
                for text in ["plain 0", "check off", "indeterminate", "alpha"] {
                    assert!(painted_texts.iter().any(|drawn| drawn.contains(text)), "initial text {text}");
                }
            }
            let inner = descendants(&frame.0, card_id).into_iter()
                .find(|id| has_class(&frame.0, *id, "n-card-content")).expect("card content box");
            assert!(frame.1.rects[&inner].w > 200.0 * dpi, "card content sized: dark={dark} dpi={dpi}");
            let card_pixels = draw(&mut renderer, &mut font, &frame);
            assert_fill(&frame, card_id, 0.4, 0.09, &card_pixels, width, card, "card background");
            save(&root, case, 0, width, height, &card_pixels);
            println!("controls-native: PASS case={case} phase=initial dark={dark} dpi={dpi}");

            let frame = settle(&mut app, &mut font, dpi);
            tap_probe(&mut app, &frame, "check");
            let frame = advance(&mut app, &mut font, dpi, 352);
            assert_eq!(frame.0.node_ids_with_class("n-checkbox--checked").len(), 3, "v-model checkbox joins the checked set");
            let box_id = subtree_id(&frame, "check", "n-checkbox-box");
            let checked_pixels = draw(&mut renderer, &mut font, &frame);
            assert_fill(&frame, box_id, 0.18, 0.18, &checked_pixels, width, primary, "checked box fill");
            save(&root, case, 1, width, height, &checked_pixels);

            let frame = settle(&mut app, &mut font, dpi);
            tap_probe(&mut app, &frame, "switch");
            let frame = advance(&mut app, &mut font, dpi, 352);
            assert_eq!(frame.0.node_ids_with_class("n-switch--active").len(), 2, "both switches active");
            let rail_id = subtree_id(&frame, "switch", "n-switch__rail");
            let rail_pixels = draw(&mut renderer, &mut font, &frame);
            let active_rail = if dark { [42.0, 148.0, 125.0] } else { primary };
            assert_fill(&frame, rail_id, 0.12, 0.5, &rail_pixels, width, active_rail, "active rail fill");
            save(&root, case, 2, width, height, &rail_pixels);

            let frame = settle(&mut app, &mut font, dpi);
            tap_probe(&mut app, &frame, "radio-beta");
            let frame = advance(&mut app, &mut font, dpi, 352);
            assert!(!has_class(&frame.0, probe_id(&frame, "radio-alpha"), "n-radio--checked")
                && !descendants(&frame.0, probe_id(&frame, "radio-alpha")).into_iter()
                    .any(|id| has_class(&frame.0, id, "n-radio__dot--checked")),
                "radio selection moved off alpha");
            let beta_dot = subtree_id(&frame, "radio-beta", "n-radio__dot--checked");
            // 选中 dot 的颜色载体是 inset 1px primary 的 box-shadow（bg 本身透明）：
            // 树侧断言 shadow 颜色 = 上游常量；GPU 用 ink 计数环带像素（1px 环
            // 逐点采样过于贴边）。
            let dot_shadow = &frame.0.get(beta_dot).unwrap().style.box_shadow;
            assert_eq!(dot_shadow.len(), 1, "controls radio dot active shadow count: {dot_shadow:?}");
            let shadow = dot_shadow[0];
            assert!(shadow.inset && shadow.x == 0.0 && shadow.y == 0.0 && shadow.blur == 0.0
                && (shadow.spread - dpi).abs() <= 0.001 && shadow.color[3] == 1.0
                && shadow.color[..3].iter().zip(primary).all(|(&color, expected)| (color * 255.0 - expected).abs() <= 1.0),
                "controls radio dot active shadow: actual={shadow:?} expected=inset 0 0 0 {dpi}px {primary:?}");
            let dot_pixels = draw(&mut renderer, &mut font, &frame);
            let inner_dot = subtree_id(&frame, "radio-beta", "n-radio__dot-inner");
            let dot_rect = frame.1.rects[&beta_dot];
            let inner_rect = frame.1.rects[&inner_dot];
            assert_eq!([inner_rect.w, inner_rect.h], [8.0 * dpi; 2], "controls radio inner dot geometry: {inner_rect:?}");
            assert!((inner_rect.x - dot_rect.x - 4.0 * dpi).abs() <= 0.001
                && (inner_rect.y - dot_rect.y - 4.0 * dpi).abs() <= 0.001,
                "controls radio inner dot inset: outer={dot_rect:?} inner={inner_rect:?}");
            assert_fill(&frame, inner_dot, 0.5, 0.5, &dot_pixels, width, primary, "radio inner dot fill");
            assert_eq!(frame.0.get(inner_dot).unwrap().style.opacity, Some(1.0));
            let mut ring_ink = 0;
            for y in (dot_rect.y.max(0.0) as u32)..((dot_rect.y + dot_rect.h).min(height as f32) as u32) {
                for x in (dot_rect.x.max(0.0) as u32)..((dot_rect.x + dot_rect.w).min(width as f32) as u32) {
                    let at = ((y * width + x) * 4) as usize;
                    if dot_pixels[at..at + 3].iter().zip(primary).all(|(value, expected)| (*value as f32 - expected).abs() <= 40.0) { ring_ink += 1; }
                }
            }
            assert!(ring_ink as f32 > 12.0 * dpi * dpi,
                "controls radio dot GPU ring ink: ink={ring_ink} expected>{} dpi={dpi}", 12.0 * dpi * dpi);
            save(&root, case, 3, width, height, &dot_pixels);

            let frame = settle(&mut app, &mut font, dpi);
            let two = probe_id(&frame, "tag-Two");
            tap(&mut app, &frame, subtree_id(&frame, "tag-One", "n-tag__close"));
            let frame = advance(&mut app, &mut font, dpi, 352);
            assert_eq!(probe_id(&frame, "tag-Two"), two, "remaining keyed tag keeps its owner");
            assert_eq!(frame.0.node_ids_with_class("n-tag").len(), 2, "closed tag removed from the tree");
            {
                let painted_texts = texts(&frame, &mut font);
                assert!(painted_texts.iter().any(|drawn| drawn.contains("Two")), "remaining tag still renders");
                assert!(painted_texts.iter().any(|drawn| drawn.contains("One")), "close ledger records the removal");
            }
            save(&root, case, 4, width, height, &draw(&mut renderer, &mut font, &frame));

            let frame = settle(&mut app, &mut font, dpi);
            tap_probe(&mut app, &frame, "counter");
            let frame = advance(&mut app, &mut font, dpi, 352);
            assert!(texts(&frame, &mut font).iter().any(|drawn| drawn.contains("plain 1")),
                "ordinary button click updates text");
            tap_probe(&mut app, &frame, "primary");
            let frame = advance(&mut app, &mut font, dpi, 352);
            assert!(texts(&frame, &mut font).iter().any(|drawn| drawn.contains("plain 2")),
                "primary naive button invokes the same counter handler");
            let mut frame = frame;
            for name in ["disabled", "loading"] {
                tap_probe(&mut app, &frame, name);
                frame = advance(&mut app, &mut font, dpi, 352);
                let painted_texts = texts(&frame, &mut font);
                assert!(painted_texts.iter().any(|drawn| drawn.contains("plain 2")), "{name} button keeps the counter");
                assert!(!painted_texts.iter().any(|drawn| drawn.contains("plain 3")), "{name} button cannot invoke the shared handler");
            }
            tap_probe(&mut app, &frame, "stop-loading");
            let frame = advance(&mut app, &mut font, dpi, 640);
            assert!(frame.0.node_ids_with_class("n-button--loading").is_empty(), "loading can be retired through author interaction");
            save(&root, case, 5, width, height, &draw(&mut renderer, &mut font, &frame));
            app.unmount();
            app.sync();
            assert!(!app.frame_pending() && app.css_deadline().is_none(), "controls unmount releases CSS frame work");
            assert_eq!(app.timer_wait_ms(), "-1", "controls unmount releases JS timer work");
            app.host().frame_clock().advance(Duration::from_secs(1));
            assert_eq!(app.pump_timers(), 0, "controls unmount cannot revive callback ops");
            assert!(app.tree().node_ids_with_class("n-card").is_empty(), "controls unmount releases the author tree");
            assert_eq!(app.diag(), r#"{"error":"","warn":""}"#, "controls callbacks remain clean");
            println!("controls-native: PASS case={case} phase=complete dark={dark} dpi={dpi} states/hit/GPU/cleanup");
            case += 1;
        }
    }
    println!("controls-native: PASS cases={case} Vue/QuickJS/native-CSS/GPU/states");
    Ok(())
}

fn main() {
    let mut args = std::env::args().skip(1);
    let token = args.next().expect("controls fixture token");
    let negative = args.next();
    assert!(args.next().is_none(), "unexpected controls arguments");
    thread::Builder::new().stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let root = fixture_root(&token).unwrap();
            let source = input(&root, "controls.cjs").unwrap();
            let css = input(&root, "author.tbl").unwrap();
            let components = include_str!("../../crates/crabpad-runtime/src/vline/native-naive.tbl");
            run(&root, &source, &css, components, negative.as_deref()).unwrap();
        }).unwrap().join().unwrap();
}

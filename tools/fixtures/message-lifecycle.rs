use crabpad::vline::{host::VlineHost, VLayout, sheet::ThemeKind};
type VlineApp = crabpad_runtime::vline::VlineApp<VlineHost>;
use serde_json::{Value, json};
use std::{path::Path, thread, time::{Duration, Instant}};

fn snapshot(host: &VlineHost) -> Value {
    let value: Value = serde_json::from_str(&host.call_str_ret("snapshot", "")).unwrap();
    assert_eq!(value["error"], "", "message diagnostic: {value}");
    assert_eq!(value["warn"], "", "message warning: {value}");
    value
}

fn empty(value: &Value) {
    assert_eq!(value["contents"], json!([]), "message content retained: {value}");
    assert_eq!(value["containers"], 0, "empty container retained: {value}");
    if !value["provider"].is_null() {
        assert_eq!(value["provider"]["messages"], 0, "provider records retained: {value}");
        assert_eq!(value["provider"]["refs"], 0, "provider references retained: {value}");
    }
}

fn settle(app: &mut VlineApp) {
    for _ in 0..8 {
        let mut tree = app.tree().clone();
        let now = Instant::now();
        if app.resolve_frame_styles(&mut tree, ThemeKind::Light, 640.0, 480.0, 1.0,
            &Default::default(), Default::default(), Some(now)) > 0 { continue; }
        let layout = VLayout::build(&tree, 640.0, 480.0).unwrap();
        let feedback = app.frame_rects_json_at(&tree, &layout, 640.0, 480.0, 1.0, Some(now));
        if app.set_rects(&feedback) == 0 { return; }
    }
    panic!("message geometry and CSS callbacks did not settle");
}
fn wait(app: &mut VlineApp, ms: u64) {
    let until = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < until {
        thread::sleep(Duration::from_millis(16));
        app.pump_timers();
        settle(app);
    }
    for _ in 0..128 {
        if !app.frame_pending() { return; }
        thread::sleep(Duration::from_millis(16));
        app.pump_timers();
        settle(app);
    }
    panic!("message transition did not finish in 128 host frames: {}", snapshot(app.host()));
}
fn click(app: &mut VlineApp, name: &str) { app.call_str("click", name); settle(app); }

fn run(bundle: &Path) {
    let host = VlineHost::new_no_mount(bundle);
    host.drain_jobs();
    let mut app = VlineApp::mounted(host, crabpad::vline::Tree::new());
    settle(&mut app);
    empty(&snapshot(app.host()));
    click(&mut app, "message-test-first");
    let value = snapshot(app.host());
    assert_eq!(value["contents"], json!(["first"]));
    assert!(value["timers"]["pending"].as_u64().unwrap() >= 1);
    wait(&mut app, 450);
    let value = snapshot(app.host());
    empty(&value);
    assert_eq!(value["timers"]["pending"], 0);
    assert!(value["events"].as_array().unwrap().contains(&json!("left:first")));
    println!("message-quickjs: auto-close PASS {value}");

    click(&mut app, "message-test-first");
    click(&mut app, "message-test-close-first");
    click(&mut app, "message-test-close-first");
    wait(&mut app, 450);
    let value = snapshot(app.host());
    empty(&value);
    assert_eq!(value["timers"]["pending"], 0);
    let executed = value["timers"]["executed"].clone();
    wait(&mut app, 140);
    let value = snapshot(app.host());
    assert_eq!(value["timers"]["executed"], executed);
    println!("message-quickjs: manual-close PASS {value}");

    click(&mut app, "message-test-outsider");
    click(&mut app, "message-test-first");
    click(&mut app, "message-test-second");
    assert!(snapshot(app.host())["timers"]["pending"].as_u64().unwrap() >= 3);
    click(&mut app, "message-test-toggle");
    let value = snapshot(app.host());
    empty(&value);
    assert_eq!(value["timers"]["pending"], 1, "provider teardown preserves the unrelated timer: {value}");
    app.host().take();
    let executed = value["timers"]["executed"].clone();
    wait(&mut app, 300);
    let value = snapshot(app.host());
    assert_eq!(value["timers"]["executed"], executed);
    assert_eq!(app.host().take(), "", "unmounted provider emitted orphan ops");
    println!("message-quickjs: provider-unmount PASS {value}");

    click(&mut app, "message-test-toggle");
    click(&mut app, "message-test-first");
    assert_eq!(snapshot(app.host())["contents"], json!(["first"]));
    wait(&mut app, 450);
    let value = snapshot(app.host());
    empty(&value);
    assert_eq!(value["timers"]["pending"], 1);
    app.unmount();
    assert_eq!(app.call_str_ret("timerWaitMs"), "-1");
    println!("message-quickjs: remount-and-runtime-unmount PASS {value}");
    println!("message-quickjs: PASS real components/clock/host jobs/cleanup");
}

use cosmic_text::{FontSystem, SwashCache};
use crabpad_runtime::{render::{Renderer, Scene, SceneDraw}, vline::{Tree, StyleSet, AbsRect}};
use crabpad_runtime::vline::paint::{paint, paint_with_form_traced, to_line_spec, PaintOp};
use std::{io::Read, path::Component};

type NativeApp = crabpad_runtime::vline::VlineApp;
struct NativeFrame { tree: Tree, layout: VLayout, feedback: Value, sampled_at: Instant }

fn plain_path(path: &Path) -> Result<(), String> {
    let mut current = std::path::PathBuf::new();
    for component in path.components() {
        if component == Component::ParentDir { return Err("message fixture traversal rejected".into()); }
        current.push(component);
        let metadata = std::fs::symlink_metadata(&current).map_err(|error| error.to_string())?;
        if metadata.file_type().is_symlink() { return Err("linked message fixture rejected".into()); }
        #[cfg(windows)] {
            use std::os::windows::fs::MetadataExt;
            if metadata.file_attributes() & 0x400 != 0 { return Err("reparse message fixture rejected".into()); }
        }
    }
    Ok(())
}
fn matrix_root(bundle: &Path) -> Result<std::path::PathBuf, String> {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/tmp");
    plain_path(&base)?;
    plain_path(bundle)?;
    let parent = bundle.parent().ok_or("message matrix requires a fixture directory")?;
    let token = parent.file_name().and_then(|name| name.to_str()).ok_or("message directory identifier")?;
    if !token.starts_with("message-quickjs-") || token.len() > 96
        || !token.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        || parent.canonicalize().map_err(|error| error.to_string())?.parent() != Some(base.canonicalize().map_err(|error| error.to_string())?.as_path())
        || bundle.file_name().and_then(|name| name.to_str()) != Some("message.cjs") {
        return Err("message matrix requires a plain target/tmp fixture, not an arbitrary path".into());
    }
    Ok(parent.to_path_buf())
}
fn matrix_input(root: &Path, name: &str) -> Result<String, String> {
    let path = root.join(name);
    plain_path(&path)?;
    if !path.is_file() { return Err("message matrix input must be a file".into()); }
    let mut bytes = Vec::new();
    std::fs::File::open(path).map_err(|error| error.to_string())?.take(4 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes).map_err(|error| error.to_string())?;
    if bytes.len() > 4 * 1024 * 1024 { return Err("message matrix input too large".into()); }
    String::from_utf8(bytes).map_err(|error| error.to_string())
}
fn native_settle(app: &mut NativeApp, font: &mut FontSystem, dpi: f32) -> NativeFrame {
    app.pump_timers();
    for _ in 0..8 {
        let now = Instant::now();
        let mut tree = app.tree().clone();
        if app.resolve_frame_styles(&mut tree, ThemeKind::Light, 960.0, 640.0, dpi,
            &Default::default(), Default::default(), Some(now)) > 0 { continue; }
        let layout = VLayout::build_with_font(&tree, 960.0 * dpi, 640.0 * dpi, Some(font)).unwrap();
        let raw = app.frame_rects_json_at(&tree, &layout, 960.0 * dpi, 640.0 * dpi, dpi, Some(now));
        if app.set_rects(&raw) == 0 { return NativeFrame { tree, layout, feedback: serde_json::from_str(&raw).unwrap(), sampled_at: now }; }
    }
    panic!("message native geometry and callbacks did not settle");
}
fn native_click(app: &mut NativeApp, frame: &NativeFrame, name: &str) {
    let id = frame.tree.node_ids_with_class(name)[0];
    let rect = frame.layout.rects[&id];
    let point = frame.layout.transform(id).point([rect.x + rect.w / 2.0, rect.y + rect.h / 2.0]);
    let hit = frame.layout.hit_test(&frame.tree, point[0], point[1]).expect("message native hit");
    assert!(frame.tree.ancestors_inclusive(hit).contains(&id), "message target hit={hit} expected={id}");
    app.tap(hit, "click", point[0], point[1]);
}
fn native_wait(app: &mut NativeApp, font: &mut FontSystem, dpi: f32) -> NativeFrame {
    for _ in 0..128 {
        let frame = native_settle(app, font, dpi);
        if !app.frame_pending() { return frame; }
        thread::sleep(Duration::from_millis(16));
    }
    panic!("message native transition exceeded 128 frames");
}
fn remaining(frame: &NativeFrame, id: u32, property: &str) -> Option<f64> {
    frame.feedback["frames"][id.to_string()]["transitions"].as_array()?
        .iter().find(|motion| motion["name"] == property)?["remainingMs"].as_f64()
}
fn midpoint_owner_painted(frame: &NativeFrame, id: u32) -> bool {
    if !frame.tree.get(id).is_some_and(|node| node.style.opacity.unwrap_or(1.0) > 0.0
        && node.prop("__nativeLayoutPending").is_none()
        && node.prop("class").unwrap_or("").split_whitespace().any(|name|
            ["fade-in-height-expand-transition-enter-to", "fade-in-height-expand-transition-leave-to"].contains(&name))) { return false; }
    [("opacity", "message original opacity transition"), ("transform", "message original scale transition")]
        .map(|(property, reason)| remaining(frame, id, property).unwrap_or_else(||
            panic!("{reason}: owner={id} rect={:?} motion={}", frame.layout.rects.get(&id), frame.feedback["frames"][id.to_string()])))
        .into_iter().all(|left| left > 0.0 && left < 299.0)
}
fn midpoint_sampler_stalled(previous: Option<(Instant, Option<f64>)>, sampled_at: Instant, left: Option<f64>) -> bool {
    match previous {
        Some((at, Some(prev))) => prev - left.unwrap_or(0.0) <= sampled_at.duration_since(at).as_secs_f64() * 1000.0 + 1.0,
        _ => left.is_some(),
    }
}
/// 采样 max-height 的 [90,180] 中点窗。真实单调时钟下，采样迭代的墙钟可能被
/// 套件并行负载拉长（verify 实测一次迭代消费 165ms，红样见 2026-11-12 verify
/// 273 号），窗口会在两次采样之间被越过。这与「转移本身跳变」必须互斥区分：
/// 只有消费量不超过真实流逝时间（同一单调钟可证）才按采样停顿处理——重新驱动
/// 同一触发事件（rearm）后有界重试；消费量超过流逝时间即时间线跳变，当场红。
/// 窗口只是采样点选择：返回帧仍要过 native_motion 的全套自洽物理/GPU 断言。
fn native_midpoint(app: &mut NativeApp, font: &mut FontSystem, dpi: f32,
    rearm: &mut dyn FnMut(&mut NativeApp, &mut FontSystem) -> Result<(), String>) -> NativeFrame {
    let mut stalls = 0u32;
    loop {
        let mut history = Vec::new();
        let mut rearmed = false;
        let mut previous: Option<(Instant, Option<f64>)> = None;
        for index in 0..128 {
            let frame = native_settle(app, font, dpi);
            let owners = frame.tree.node_ids_with_class("n-message-wrapper");
            if history.len() < 16 || index == 127 {
                history.push(json!({ "frame": index, "owners": owners.iter().map(|&id| {
                    let node = frame.tree.get(id).unwrap();
                    json!({ "id": id, "class": node.prop("class"), "phase": node.prop("__nativeTransitionPhase"),
                        "pending": node.prop("__nativeLayoutPending"), "alpha": node.style.opacity,
                        "rect": frame.layout.rects.get(&id).map(|rect| [rect.x, rect.y, rect.w, rect.h]),
                        "motion": frame.feedback["frames"][id.to_string()] })
                }).collect::<Vec<_>>() }));
            }
            let left = owners.first().and_then(|&id| remaining(&frame, id, "max-height"));
            if let Some(left) = left {
                if (90.0..=180.0).contains(&left) {
                    if owners.first().is_some_and(|&id| frame.tree.get(id).is_some_and(|node| node.style.opacity.unwrap_or(1.0) > 0.0)
                        && ["opacity", "transform"].into_iter().any(|property| remaining(&frame, id, property).is_none())) {
                        eprintln!("message-native: missing-midpoint-channel history={history:?} snapshot={}", app.call_str_ret("snapshot"));
                    }
                    if owners.first().is_some_and(|&id| midpoint_owner_painted(&frame, id)) { return frame; }
                }
            }
            if left.is_some_and(|left| left < 90.0) || left.is_none() && previous.is_some_and(|(_, left)| left.is_some()) {
                let wall = previous.map(|(at, _)| frame.sampled_at.duration_since(at).as_secs_f64() * 1000.0);
                let consumed = previous.and_then(|(_, before)| before).map(|before| before - left.unwrap_or(0.0));
                eprintln!("message-native: midpoint-stall consumption={consumed:?}ms wall={wall:?}ms remaining={left:?}");
                if !midpoint_sampler_stalled(previous, frame.sampled_at, left) {
                    panic!("message native transition consumed time discontinuously: remaining={left:?} history={history:?}");
                }
                stalls += 1;
                assert!(stalls <= 4, "message native midpoint window crossed by {stalls} sampler stalls: history={history:?}");
                rearm(app, font).unwrap_or_else(|error| panic!("message midpoint re-arm failed: {error}"));
                rearmed = true;
                break;
            }
            previous = Some((frame.sampled_at, left));
            // 距窗口尚远时才让出调度；临近窗口逐次 settle 热采样，降低单次迭代跨窗概率
            if !left.is_some_and(|value| value <= 240.0) { thread::sleep(Duration::from_millis(16)); }
        }
        if !rearmed { panic!("message native max-height midpoint unavailable: history={history:?} snapshot={}", app.call_str_ret("snapshot")); }
    }
}
fn native_draw(renderer: &mut Renderer, font: &mut FontSystem, frame: &NativeFrame) -> Vec<u8> {
    let painted = paint(&frame.tree, &frame.layout, font);
    let mut scene = Scene::new(font);
    scene.set_background(&painted.quads); scene.set_shadows(&painted.shadows);
    let lines = painted.texts.iter().map(to_line_spec).collect::<Vec<_>>();
    scene.set_lines(&renderer.queue, font, &mut SwashCache::new(), &mut renderer.atlas, &lines);
    renderer.set_draw_order(painted.order.iter().map(|op| match *op {
        PaintOp::Quad(i) => SceneDraw::Quad(i), PaintOp::Text(i) => SceneDraw::Text(i), PaintOp::Image(i) => SceneDraw::Image(i),
        PaintOp::Shadow(i) => SceneDraw::Shadow(i), PaintOp::Clip(clip) => SceneDraw::Clip(clip),
        PaintOp::PushOpacity(alpha) => SceneDraw::PushOpacity(alpha), PaintOp::PopOpacity => SceneDraw::PopOpacity,
        PaintOp::PushTransform(matrix) => SceneDraw::PushTransform(matrix), PaintOp::PopTransform => SceneDraw::PopTransform,
        PaintOp::PushRoundedClip(clip) => SceneDraw::PushRoundedClip(clip), PaintOp::PopRoundedClip => SceneDraw::PopRoundedClip,
    }).collect());
    renderer.upload(&mut scene); renderer.ensure_offscreen(); renderer.draw(renderer.offscreen_view()); renderer.poll_wait();
    renderer.read_offscreen().2
}
fn save_matrix(root: &Path, case: usize, phase: usize, width: u32, height: u32, pixels: &[u8]) {
    assert!(case < 36 && phase < 11, "message matrix output index out of bounds");
    plain_path(root).unwrap();
    let file = std::fs::OpenOptions::new().write(true).create_new(true).open(root.join(format!("message-{case}-{phase}.png"))).unwrap();
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgba); encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().unwrap().write_image_data(pixels).unwrap();
}
fn sample(pixels: &[u8], width: u32, point: [f32; 2]) -> [u8; 3] {
    assert!(point.iter().all(|value| value.is_finite()) && point[0] >= 0.0 && point[0] < width as f32
        && point[1] >= 0.0 && point[1] < (pixels.len() / 4 / width as usize) as f32, "message sample outside image: {point:?}");
    let start = ((point[1] as u32 * width + point[0] as u32) * 4) as usize;
    [pixels[start], pixels[start + 1], pixels[start + 2]]
}
fn contained(inner: AbsRect, outer: AbsRect) -> bool {
    inner.x + 1.0 >= outer.x && inner.y + 1.0 >= outer.y
        && inner.x + inner.w <= outer.x + outer.w + 1.0 && inner.y + inner.h <= outer.y + outer.h + 1.0
}
fn native_alpha_reference(renderer: &mut Renderer, font: &mut FontSystem, frame: &NativeFrame) -> (u32, Vec<u8>) {
    let mut trace = Vec::new();
    paint_with_form_traced(&frame.tree, &frame.layout, font, None, Some(&mut trace));
    let card = frame.tree.node_ids_with_class("n-message").into_iter().filter_map(|id|
        crabpad_runtime::vline::paint::trace_range_of(&trace, id).map(|(start, _)| (start, id)))
        .max().map(|(_, id)| id).unwrap_or_else(|| {
            for id in frame.tree.node_ids_with_class("n-message-wrapper") {
                let node = frame.tree.get(id).unwrap();
                eprintln!("message-alpha-unpainted: owner={id} class={:?} phase={:?} layout_pending={:?} rect={:?} alpha={:?} height={:?} motion={}",
                    node.prop("class"), node.prop("__nativeTransitionPhase"), node.prop("__nativeLayoutPending"),
                    frame.layout.rects.get(&id), node.style.opacity, node.style.max_height,
                    frame.feedback["frames"][id.to_string()]);
            }
            panic!("message alpha reference requires a painted card");
        });
    let wrapper = frame.tree.get(card).unwrap().parent.expect("message wrapper");
    assert!(frame.tree.get(wrapper).unwrap().prop("class").unwrap_or("").split_whitespace()
        .any(|class| class == "n-message-wrapper"), "message alpha reference must remove the whole opacity owner");
    // Keep the presented geometry and every other owner exactly as drawn. Only
    // omit the topmost opacity group from this underlay; never resolve/reflow it.
    let mut tree = frame.tree.clone();
    tree.replay(&crabpad_runtime::vline::parse_ops(&format!("r\x1f{wrapper}")));
    let underlay = NativeFrame { tree, layout: frame.layout.clone(), feedback: frame.feedback.clone(), sampled_at: frame.sampled_at };
    (card, native_draw(renderer, font, &underlay))
}

fn native_motion(frame: &NativeFrame, pixels: &[u8], reference: &(u32, Vec<u8>), dpi: f32, dark: bool, enter: bool, full_height: f32) {
    use crabpad_runtime::vline::{animation::Easing, style::Dim};
    let card = reference.0;
    let wrapper = frame.tree.get(card).unwrap().parent.expect("message wrapper");
    let node = frame.tree.get(wrapper).unwrap();
    let height_progress = 1.0 - remaining(frame, wrapper, "max-height").expect("real native message size transition") / 300.0;
    let curve = Easing::parse("cubic-bezier(.4,0,.2,1)").unwrap().value(height_progress) as f32;
    let expected_height = full_height * if enter { curve } else { 1.0 - curve };
    let actual_height = match node.style.max_height { Some(Dim::Px(value)) => value, other => panic!("message max-height is not measured: {other:?}") };
    assert!((actual_height - expected_height).abs() <= 1.0,
        "message interpolated max-height: actual={actual_height} expected={expected_height} progress={height_progress}");
    let matrix = node.style.transform.as_ref().expect("message original scale transition").resolve([frame.layout.rects[&wrapper].w, frame.layout.rects[&wrapper].h]).unwrap().0;
    let transform_progress = 1.0 - remaining(frame, wrapper, "transform").expect("message scale midpoint") / 300.0;
    let curve = Easing::parse("cubic-bezier(.4,0,.2,1)").unwrap().value(transform_progress) as f32;
    let expected_scale = if enter { 0.85 + 0.15 * curve } else { 1.0 - 0.15 * curve };
    assert!((matrix[0] - expected_scale).abs() < 0.002 && (matrix[3] - expected_scale).abs() < 0.002,
        "message scale midpoint: matrix={matrix:?} expected={expected_scale}");
    let alpha_progress = 1.0 - remaining(frame, wrapper, "opacity").expect("message original opacity transition") / 300.0;
    let curve = Easing::parse(if enter { "cubic-bezier(.4,0,1,1)" } else { "cubic-bezier(0,0,.2,1)" }).unwrap().value(alpha_progress) as f32;
    let alpha = node.style.opacity.unwrap_or(1.0);
    let expected_alpha = if enter { curve } else { 1.0 - curve };
    assert!((alpha - expected_alpha).abs() < 0.002, "message opacity midpoint: actual={alpha} expected={expected_alpha}");
    let rect = frame.layout.rects[&card];
    let point = frame.layout.transform(card).point([rect.x + rect.w / 2.0, rect.y + 6.0 * dpi]);
    let actual = sample(pixels, (960.0 * dpi) as u32, point);
    if std::env::var("CRABPAD_MESSAGE_MATRIX_DIAG").is_ok() {
        let mut trace = Vec::new();
        let painted = crabpad_runtime::vline::paint::paint_with_form_traced(&frame.tree, &frame.layout,
            &mut FontSystem::new(), None, Some(&mut trace));
        eprintln!("message-diag: sampled_card={card} point={point:?} pixel={actual:?} alpha={alpha} expected_alpha={expected_alpha} classes={:?} remaining_height={:?} remaining_opacity={:?}",
            node.prop("class"), remaining(frame, wrapper, "max-height"), remaining(frame, wrapper, "opacity"));
        for id in frame.tree.node_ids_with_class("n-message") {
            let parent = frame.tree.get(id).unwrap().parent.unwrap();
            eprintln!("message-diag: sibling_card={id} parent={parent} rect={:?} matrix={:?} alpha={:?} range={:?}",
                frame.layout.rects[&id], frame.layout.transform(id), frame.tree.get(parent).unwrap().style.opacity,
                crabpad_runtime::vline::paint::trace_range_of(&trace, id));
        }
        for shadow in &painted.shadows {
            eprintln!("message-diag: shadow owner={:?} caster={:?} params={:?} color={:?}",
                shadow.clip, shadow.caster, shadow.params, shadow.color);
        }
    }
    let background = sample(&reference.1, (960.0 * dpi) as u32, point);
    let color = if dark { [72.0, 72.0, 78.0] } else { [255.0; 3] };
    for channel in 0..3 {
        let expected = color[channel] * expected_alpha + background[channel] as f32 * (1.0 - expected_alpha);
        assert!((actual[channel] as f32 - expected).abs() <= 3.0,
            "message group-alpha GPU midpoint: card={card} point={point:?} actual={actual:?} underlay={background:?} alpha={expected_alpha} expected={expected} channel={channel}");
    }
}
fn run_matrix(bundle: &Path, control: &str) -> Result<(), String> {
    let root = matrix_root(bundle)?;
    let source = matrix_input(&root, "message.cjs")?;
    let css = matrix_input(&root, "author.tbl")?;
    let component_source = include_str!("../../crates/crabpad-runtime/src/vline/native-naive.tbl");
    let removed = match control { "--matrix" => None, "--matrix-without-transform" => Some("transform"), "--matrix-without-opacity" => Some("opacity"), _ => return Err("unknown message matrix control".into()) };
    let components = component_source.lines().map(|line| {
        let mut columns = line.split('\t').collect::<Vec<_>>();
        if columns.len() >= 2 && columns[1].contains("fade-in-height-expand-transition") {
            let mut next = columns[..2].to_vec();
            for pair in columns[2..].chunks_exact(2) { if Some(pair[0]) != removed { next.extend_from_slice(pair); } }
            columns = next;
        }
        columns.join("\t")
    }).collect::<Vec<_>>().join("\n");
    let mut case = 0;
    for dark in [false, true] {
        for placement in ["top", "bottom", "top-left", "top-right", "bottom-left", "bottom-right"] {
            for dpi in [1.0, 1.5, 2.0] {
                let mut font = FontSystem::new();
                let (width, height) = ((960.0 * dpi) as u32, (640.0 * dpi) as u32);
                let mut renderer = Renderer::new_offscreen(width, height);
                let configured = format!("globalThis.__messageOptions={};\n{source}", json!({ "dark": dark, "placement": placement, "max": 3 }));
                let host = crabpad_runtime::vline::VlineHost::from_source_with(&configured, |_| {});
                let mut app = NativeApp::mounted(host, Tree::new());
                app.tree_mut().styles = StyleSet::new("", &components, &css, "");
                let frame = native_settle(&mut app, &mut font, dpi);
                native_click(&mut app, &frame, "message-test-persistent");
                let frame = native_settle(&mut app, &mut font, dpi);
                let full_height = frame.layout.rects[&frame.tree.node_ids_with_class("n-message")[0]].h;
                assert!(full_height > 30.0 * dpi, "message natural card height");
                let mut enter_rearm = |app: &mut NativeApp, font: &mut FontSystem| {
                    let closed = native_settle(app, font, dpi);
                    native_click(app, &closed, "message-test-close-all");
                    native_wait(app, font, dpi);
                    let armed = native_settle(app, font, dpi);
                    native_click(app, &armed, "message-test-persistent");
                    Ok(())
                };
                let middle = native_midpoint(&mut app, &mut font, dpi, &mut enter_rearm);
                let reference = native_alpha_reference(&mut renderer, &mut font, &middle);
                let pixels = native_draw(&mut renderer, &mut font, &middle);
                save_matrix(&root, case, 0, width, height, &pixels);
                native_motion(&middle, &pixels, &reference, dpi, dark, true, full_height);
                let frame = native_wait(&mut app, &mut font, dpi);
                native_click(&mut app, &frame, "message-test-type-error");
                let frame = native_wait(&mut app, &mut font, dpi);
                let mut cards = frame.tree.node_ids_with_class("n-message");
                assert_eq!(cards.len(), 2, "stacked original messages");
                cards.sort_by(|a, b| frame.layout.rects[a].y.total_cmp(&frame.layout.rects[b].y));
                assert!(frame.layout.rects[&cards[0]].y + frame.layout.rects[&cards[0]].h <= frame.layout.rects[&cards[1]].y + 1.0, "messages may not overlap");
                for &id in &cards { assert!(contained(frame.layout.rects[&id], AbsRect { x: 0.0, y: 0.0, w: width as f32, h: height as f32 }), "message inside viewport"); }
                let pixels = native_draw(&mut renderer, &mut font, &frame);
                let painted = paint(&frame.tree, &frame.layout, &mut font);
                assert!(painted.texts.iter().any(|draw| draw.text == "persistent"));
                assert!(painted.texts.iter().any(|draw| draw.text == "error"));
                save_matrix(&root, case, 1, width, height, &pixels);
                native_click(&mut app, &frame, "message-test-close-first");
                // The persistent handle is updated and then closed via an ordinary public button.
                native_click(&mut app, &frame, "message-test-update");
                let frame = native_wait(&mut app, &mut font, dpi);
                let wrappers = frame.tree.node_ids_with_class("n-message-wrapper");
                assert_eq!(wrappers.len(), 2);
                let updated = frame.tree.node_ids_with_class("n-message--success-type")[0];
                assert_eq!(updated, cards.iter().copied().find(|id| frame.tree.get(*id).unwrap().prop("class").unwrap_or("").contains("success-type")).unwrap());
                save_matrix(&root, case, 2, width, height, &native_draw(&mut renderer, &mut font, &frame));
                native_click(&mut app, &frame, "message-test-close-all");
                let mut leave_rearm = |app: &mut NativeApp, font: &mut FontSystem| {
                    let armed = native_settle(app, font, dpi);
                    native_click(app, &armed, "message-test-persistent");
                    let frame = native_wait(app, font, dpi);
                    native_click(app, &frame, "message-test-type-error");
                    let frame = native_wait(app, font, dpi);
                    native_click(app, &frame, "message-test-close-all");
                    Ok(())
                };
                let middle = native_midpoint(&mut app, &mut font, dpi, &mut leave_rearm);
                let reference = native_alpha_reference(&mut renderer, &mut font, &middle);
                let pixels = native_draw(&mut renderer, &mut font, &middle);
                save_matrix(&root, case, 3, width, height, &pixels);
                native_motion(&middle, &pixels, &reference, dpi, dark, false, full_height);
                let frame = native_wait(&mut app, &mut font, dpi);
                assert!(frame.tree.node_ids_with_class("n-message-container").is_empty());
                assert_eq!(app.css_deadline(), None); assert_eq!(app.timer_wait_ms(), "-1");
                let value: Value = serde_json::from_str(&app.call_str_ret("snapshot")).unwrap();
                assert_eq!(value["error"], ""); assert_eq!(value["warn"], "");
                assert_eq!(value["provider"]["messages"], 0); assert_eq!(value["provider"]["refs"], 0);
                save_matrix(&root, case, 4, width, height, &native_draw(&mut renderer, &mut font, &frame));
                app.unmount();
                println!("message-native: PASS placement={placement} dark={dark} dpi={dpi} measured-motion/stack/update/cleanup");
                case += 1;
            }
        }
    }
    println!("message-native: PASS cases={case} original-Vue/QuickJS/real-clock/CSS/GPU");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_midpoint_selection_requires_all_original_channels_to_have_started() {
        let mut tree = Tree::new();
        tree.replay(&crabpad_runtime::vline::parse_ops(concat!(
            "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1e",
            "p\x1f2\x1fclass\x1fn-message-wrapper fade-in-height-expand-transition-enter-to\x1ey\x1f2\x1fwidth\x1f100px\x1ey\x1f2\x1fheight\x1f40px\x1e",
            "y\x1f2\x1fopacity\x1f0.5"
        )));
        let layout = VLayout::build(&tree, 960.0, 640.0).unwrap();
        let mut frame = NativeFrame { tree, layout, feedback: json!({ "frames": { "2": { "transitions": [
            { "name": "max-height", "remainingMs": 160.0 },
            { "name": "opacity", "remainingMs": 300.0 },
            { "name": "transform", "remainingMs": 300.0 }
        ] } } }), sampled_at: Instant::now() };
        assert!(!midpoint_owner_painted(&frame, 2), "max-height midpoint is not an opacity/scale midpoint before those channels start");
        frame.feedback["frames"]["2"]["transitions"][1]["remainingMs"] = json!(150.0);
        frame.feedback["frames"]["2"]["transitions"][2]["remainingMs"] = json!(150.0);
        assert!(midpoint_owner_painted(&frame, 2));
        frame.tree.replay(&crabpad_runtime::vline::parse_ops("y\x1f2\x1fopacity\x1f0"));
        assert!(!midpoint_owner_painted(&frame, 2), "zero-alpha clear pixels cannot be message evidence");
    }

    #[test]
    fn message_midpoint_missing_channels_fail_before_sampling_stall() {
        for (missing, reason) in [("transform", "message original scale transition"),
            ("opacity", "message original opacity transition")] {
            let mut tree = Tree::new();
            tree.replay(&crabpad_runtime::vline::parse_ops(concat!(
                "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1e",
                "p\x1f2\x1fclass\x1fn-message-wrapper fade-in-height-expand-transition-enter-to\x1ey\x1f2\x1fwidth\x1f100px\x1ey\x1f2\x1fheight\x1f40px\x1e",
                "y\x1f2\x1fopacity\x1f0.5"
            )));
            let layout = VLayout::build(&tree, 960.0, 640.0).unwrap();
            let transitions = ["max-height", "opacity", "transform"].into_iter()
                .filter(|&name| name != missing).map(|name| json!({ "name": name, "remainingMs": 150.0 }))
                .collect::<Vec<_>>();
            let frame = NativeFrame { tree, layout, feedback: json!({ "frames": { "2": { "transitions": transitions } } }), sampled_at: Instant::now() };
            let rejected = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| midpoint_owner_painted(&frame, 2)))
                .expect_err("missing motion must fail at the channel, not wait for a sampler stall");
            let message = rejected.downcast_ref::<String>().map(String::as_str)
                .or_else(|| rejected.downcast_ref::<&str>().copied()).unwrap();
            assert!(message.contains(reason), "missing={missing} actual={message} expected={reason}");
        }
    }

    #[test]
    fn message_midpoint_waits_for_leave_to_and_consumed_layout_before_checking_missing_motion() {
        let mut tree = Tree::new();
        tree.replay(&crabpad_runtime::vline::parse_ops(concat!(
            "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1e",
            "p\x1f2\x1fclass\x1fn-message-wrapper fade-in-height-expand-transition-leave-from fade-in-height-expand-transition-leave-active\x1e",
            "p\x1f2\x1f__nativeTransitionPhase\x1fleave\x1ey\x1f2\x1fopacity\x1f1"
        )));
        let layout = VLayout::build(&tree, 960.0, 640.0).unwrap();
        let mut frame = NativeFrame { tree, layout, sampled_at: Instant::now(), feedback: json!({ "frames": { "2": { "transitions": [
            { "name": "max-height", "remainingMs": 160.0 }, { "name": "transform", "remainingMs": 120.0 }
        ] } } }) };
        assert!(!midpoint_owner_painted(&frame, 2), "leave-from at alpha=1 is not the consumed target phase");
        frame.tree.replay(&crabpad_runtime::vline::parse_ops(concat!(
            "p\x1f2\x1fclass\x1fn-message-wrapper fade-in-height-expand-transition-leave-to fade-in-height-expand-transition-leave-active\x1e",
            "p\x1f2\x1f__nativeLayoutPending\x1ffade"
        )));
        assert!(!midpoint_owner_painted(&frame, 2), "pending target geometry cannot validate missing channels yet");
        frame.tree.replay(&crabpad_runtime::vline::parse_ops("p\x1f2\x1f__nativeLayoutPending\x1f-"));
        frame.feedback["frames"]["2"]["transitions"].as_array_mut().unwrap().push(json!({ "name": "opacity", "remainingMs": 120.0 }));
        assert!(midpoint_owner_painted(&frame, 2));
    }

    #[test]
    fn message_expired_midpoint_only_rearms_when_the_sample_clock_proves_the_stall() {
        let at = Instant::now();
        let previous = Some((at, Some(249.0)));
        assert!(midpoint_sampler_stalled(previous, at + Duration::from_millis(400), None),
            "a completed motion across a 400ms sampler gap must not become an unavailable-channel failure");
        assert!(!midpoint_sampler_stalled(previous, at + Duration::from_millis(20), None),
            "a channel disappearing before its recorded deadline is not a sampler stall");
        assert!(!midpoint_sampler_stalled(None, at, None), "a missing initial channel is not a stall");
        assert!(midpoint_sampler_stalled(previous, at + Duration::from_millis(170), Some(79.0)));
        assert!(!midpoint_sampler_stalled(previous, at + Duration::from_millis(20), Some(79.0)),
            "consumption faster than the actual frame clock must fail");
    }

    #[test]
    fn stacked_shadow_underlay_invalidates_the_old_flat_background_alpha_oracle() {
        for dpi in [1.0, 1.5, 2.0] {
            let mut tree = Tree::new();
            tree.replay(&crabpad_runtime::vline::parse_ops(concat!(
                "c\x1f1\x1fROOT\x1ey\x1f1\x1fwidth\x1f960px\x1ey\x1f1\x1fheight\x1f640px\x1ey\x1f1\x1fbackground\x1f#f0f4f8\x1e",
                "c\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ep\x1f2\x1fclass\x1fn-message-wrapper\x1ey\x1f2\x1fopacity\x1f0.5\x1e",
                "c\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-\x1ep\x1f3\x1fclass\x1fn-message\x1ey\x1f3\x1fposition\x1fabsolute\x1e",
                "y\x1f3\x1fleft\x1f100px\x1ey\x1f3\x1ftop\x1f20px\x1ey\x1f3\x1fwidth\x1f120px\x1ey\x1f3\x1fheight\x1f42px\x1ey\x1f3\x1fbackground\x1fwhite\x1e",
                "c\x1f4\x1fdiv\x1ei\x1f4\x1f1\x1f-\x1ep\x1f4\x1fclass\x1fn-message-wrapper\x1ey\x1f4\x1fopacity\x1f0.5\x1e",
                "c\x1f5\x1fdiv\x1ei\x1f5\x1f4\x1f-\x1ep\x1f5\x1fclass\x1fn-message\x1ey\x1f5\x1fposition\x1fabsolute\x1e",
                "y\x1f5\x1fleft\x1f100px\x1ey\x1f5\x1ftop\x1f40px\x1ey\x1f5\x1fwidth\x1f120px\x1ey\x1f5\x1fheight\x1f42px\x1ey\x1f5\x1fbackground\x1fwhite\x1e",
                "y\x1f5\x1fbox-shadow\x1f0 -20px 0 black"
            )));
            tree.resolve_native_styles_scaled(ThemeKind::Light, 960.0, 640.0, dpi);
            let layout = VLayout::build(&tree, 960.0 * dpi, 640.0 * dpi).unwrap();
            let frame = NativeFrame { tree, layout, feedback: json!({}), sampled_at: Instant::now() };
            let mut font = FontSystem::new();
            let mut renderer = Renderer::new_offscreen((960.0 * dpi) as u32, (640.0 * dpi) as u32);
            let pixels = native_draw(&mut renderer, &mut font, &frame);
            let point = [160.0 * dpi, 26.0 * dpi];
            let actual = sample(&pixels, (960.0 * dpi) as u32, point);
            let old_expected = [247.5, 249.5, 251.5];
            assert!(actual.iter().zip(old_expected).any(|(&value, expected)| (value as f32 - expected).abs() > 3.0),
                "flat underlay negative must reproduce actual sibling shadow coverage: actual={actual:?} dpi={dpi}");
            let (top, underlay) = native_alpha_reference(&mut renderer, &mut font, &frame);
            assert_eq!(top, 5, "alpha oracle must follow actual paint order, not arena id guesses");
            let point = [160.0 * dpi, 46.0 * dpi];
            let actual = sample(&pixels, (960.0 * dpi) as u32, point);
            let below = sample(&underlay, (960.0 * dpi) as u32, point);
            for channel in 0..3 {
                let expected = 255.0 * 0.5 + below[channel] as f32 * 0.5;
                assert!((actual[channel] as f32 - expected).abs() <= 3.0,
                    "same-frame underlay alpha: actual={actual:?} below={below:?} expected={expected} dpi={dpi}");
            }
        }
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let bundle = args.next().expect("message fixture bundle");
    let matrix = args.next();
    assert!(args.next().is_none(), "unexpected message fixture arguments");
    // Same stack allowance as the product's QuickJS-bearing thread.
    thread::Builder::new().stack_size(32 * 1024 * 1024)
        .spawn(move || {
            if let Some(control) = matrix { run_matrix(Path::new(&bundle), &control).unwrap(); }
            else { run(Path::new(&bundle)); }
        }).unwrap().join().unwrap();
}

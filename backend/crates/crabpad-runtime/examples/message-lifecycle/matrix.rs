//! 消息位置/主题/DPI 的真实单调时钟、CSS 插值与 GPU 合成矩阵。
use cosmic_text::{FontSystem, SwashCache};
use crabpad_runtime::{render::{Renderer, Scene, SceneDraw}, vline::{Tree, StyleSet, AbsRect, VLayout, VlineApp}};
use crabpad_runtime::vline::{paint::{paint, paint_with_form_traced, to_line_spec, PaintOp}, sheet::ThemeKind};
use serde_json::{json, Value};
use std::{path::Path, thread, time::{Duration, Instant}};
use super::fixture::{self, Fixture};

#[derive(Clone, Copy)]
pub(super) enum Control { Matrix, WithoutTransform, WithoutOpacity }
impl Control {
    pub(super) fn parse(raw: &str) -> Result<Self, String> {
        match raw {
            "--matrix" => Ok(Self::Matrix),
            "--matrix-without-transform" => Ok(Self::WithoutTransform),
            "--matrix-without-opacity" => Ok(Self::WithoutOpacity),
            _ => Err("unknown message matrix control".into()),
        }
    }
}

struct NativeFrame { tree: Tree, layout: VLayout, feedback: Value, sampled_at: Instant }
fn native_settle(app: &mut VlineApp, font: &mut FontSystem, dpi: f32) -> NativeFrame {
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
fn native_click(app: &mut VlineApp, frame: &NativeFrame, name: &str) {
    let id = frame.tree.node_ids_with_class(name)[0];
    let rect = frame.layout.rects[&id];
    let point = frame.layout.transform(id).point([rect.x + rect.w / 2.0, rect.y + rect.h / 2.0]);
    let hit = frame.layout.hit_test(&frame.tree, point[0], point[1]).expect("message native hit");
    assert!(frame.tree.ancestors_inclusive(hit).contains(&id), "message target hit={hit} expected={id}");
    app.tap(hit, "click", point[0], point[1]);
}
fn native_wait(app: &mut VlineApp, font: &mut FontSystem, dpi: f32) -> NativeFrame {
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
/// 中点窗只控制采样位置。仅在同一单调钟证明墙钟消费时才有界 rearm；
/// 时间线跳变和缺失通道直接失败，返回帧仍须通过完整物理/GPU 断言。
fn native_midpoint(app: &mut VlineApp, font: &mut FontSystem, dpi: f32,
    rearm: &mut dyn FnMut(&mut VlineApp, &mut FontSystem) -> Result<(), String>) -> NativeFrame {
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
    fixture::plain_path(root).unwrap();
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
    // 只摘最上面的透明组；其余呈现几何、遮挡和阴影均保留，不 resolve/reflow。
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

pub(super) fn verify(fixture: Fixture, control: Control) -> Result<(), String> {
    let root = fixture.directory();
    let source = fixture.bundle();
    let css = fixture.styles();
    let component_source = include_str!("../../src/vline/native-naive.tbl");
    let removed = match control {
        Control::Matrix => None,
        Control::WithoutTransform => Some("transform"),
        Control::WithoutOpacity => Some("opacity"),
    };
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
                let mut app = VlineApp::mounted(host, Tree::new());
                app.tree_mut().styles = StyleSet::new("", &components, css, "");
                let frame = native_settle(&mut app, &mut font, dpi);
                native_click(&mut app, &frame, "message-test-persistent");
                let frame = native_settle(&mut app, &mut font, dpi);
                let full_height = frame.layout.rects[&frame.tree.node_ids_with_class("n-message")[0]].h;
                assert!(full_height > 30.0 * dpi, "message natural card height");
                let mut enter_rearm = |app: &mut VlineApp, font: &mut FontSystem| {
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
                save_matrix(root, case, 0, width, height, &pixels);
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
                save_matrix(root, case, 1, width, height, &pixels);
                native_click(&mut app, &frame, "message-test-close-first");
                native_click(&mut app, &frame, "message-test-update");
                let frame = native_wait(&mut app, &mut font, dpi);
                let wrappers = frame.tree.node_ids_with_class("n-message-wrapper");
                assert_eq!(wrappers.len(), 2);
                let updated = frame.tree.node_ids_with_class("n-message--success-type")[0];
                assert_eq!(updated, cards.iter().copied().find(|id| frame.tree.get(*id).unwrap().prop("class").unwrap_or("").contains("success-type")).unwrap());
                save_matrix(root, case, 2, width, height, &native_draw(&mut renderer, &mut font, &frame));
                native_click(&mut app, &frame, "message-test-close-all");
                let mut leave_rearm = |app: &mut VlineApp, font: &mut FontSystem| {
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
                save_matrix(root, case, 3, width, height, &pixels);
                native_motion(&middle, &pixels, &reference, dpi, dark, false, full_height);
                let frame = native_wait(&mut app, &mut font, dpi);
                assert!(frame.tree.node_ids_with_class("n-message-container").is_empty());
                assert_eq!(app.css_deadline(), None); assert_eq!(app.timer_wait_ms(), "-1");
                let value: Value = serde_json::from_str(&app.call_str_ret("snapshot")).unwrap();
                assert_eq!(value["error"], ""); assert_eq!(value["warn"], "");
                assert_eq!(value["provider"]["messages"], 0); assert_eq!(value["provider"]["refs"], 0);
                save_matrix(root, case, 4, width, height, &native_draw(&mut renderer, &mut font, &frame));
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
#[path = "matrix_tests.rs"]
mod tests;

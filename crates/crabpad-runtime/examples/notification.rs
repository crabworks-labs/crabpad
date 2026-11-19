use std::path::{Component, Path, PathBuf};
use std::time::Duration;
use cosmic_text::{FontSystem, SwashCache};
use crabpad_runtime::render::{Renderer, Scene, SceneDraw};
use crabpad_runtime::vline::{VlineApp, VLayout, StyleSet, host::{FrameClock, VlineHost}, paint::{paint, to_line_spec, PaintOp}, sheet::ThemeKind};
use serde_json::Value;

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
    if !token.starts_with("notification-e2e-") || token.len() > 96
        || !token.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-') { return Err("expected notification-e2e directory identifier, not a path".into()); }
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).parent().and_then(Path::parent).ok_or("workspace root missing")?;
    let base = workspace.join("target").join("tmp");
    plain(&base)?;
    let base = base.canonicalize().map_err(|e| e.to_string())?;
    let candidate = base.join(token);
    plain(&candidate)?;
    let candidate = candidate.canonicalize().map_err(|e| e.to_string())?;
    if !candidate.is_dir() || candidate.parent() != Some(base.as_path()) { return Err("fixture must be a direct child of target/tmp".into()); }
    Ok(candidate)
}

fn input(root: &Path, name: &str) -> Result<String, String> {
    if !matches!(name, "notification.cjs" | "author.tbl") { return Err("unexpected fixture input".into()); }
    let path = root.join(name);
    plain(&path)?;
    if !path.is_file() || path.canonicalize().map_err(|e| e.to_string())?.parent() != Some(root) { return Err("fixture input outside root".into()); }
    String::from_utf8(crabpad_runtime::render::image::read_bounded(&path, 4 * 1024 * 1024)?).map_err(|e| e.to_string())
}

fn snapshot(app: &VlineApp) -> Value { serde_json::from_str(&app.call_str_ret("notificationProbe")).unwrap() }

fn settle(app: &mut VlineApp, font: &mut FontSystem, dpi: f32) -> (crabpad_runtime::vline::Tree, VLayout) {
    settle_viewport(app, font, dpi, (960.0,640.0), &mut Default::default(), true)
}

fn settle_viewport(app: &mut VlineApp, font: &mut FontSystem, dpi: f32, viewport:(f32,f32), scroll:&mut crabpad_runtime::scroll::ScrollState, feedback_enabled:bool) -> (crabpad_runtime::vline::Tree, VLayout) {
    let clock = app.host().frame_clock();
    for _ in 0..8 {
        app.pump_timers();
        scroll.consume_requests(app.tree_mut(), dpi).unwrap();
        let mut tree = app.tree().clone();
        if app.resolve_frame_styles(&mut tree, ThemeKind::Light, viewport.0, viewport.1, dpi,
            &Default::default(), Default::default(), Some(clock.now())) > 0 { continue; }
        let mut layout = VLayout::build_with_font(&tree, viewport.0 * dpi, viewport.1 * dpi, Some(font)).unwrap();
        scroll.apply(&tree, &mut layout);
        let feedback = app.frame_rects_json_at(&tree, &layout, viewport.0 * dpi, viewport.1 * dpi, dpi, Some(clock.now()));
        let feedback = if feedback_enabled { feedback } else {
            let mut value:Value = serde_json::from_str(&feedback).unwrap();
            value["scrolls"] = serde_json::json!({});
            value.to_string()
        };
        if app.set_rects(&feedback) == 0 { return (tree, layout); }
    }
    panic!("notification layout and frame callbacks did not settle");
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

fn tap(app: &mut VlineApp, frame: &(crabpad_runtime::vline::Tree, VLayout), name: &str) {
    let id = frame.0.nodes.iter().enumerate().find_map(|(id, node)|
        node.as_ref().filter(|node| node.prop("data-probe") == Some(name)).map(|_| id as u32)).unwrap();
    tap_id(app, frame, id);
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

fn tap_id(app: &mut VlineApp, frame: &(crabpad_runtime::vline::Tree, VLayout), id: u32) {
    let rect = frame.1.rects[&id];
    let point = frame.1.transform(id).point([rect.x + rect.w / 2.0, rect.y + rect.h / 2.0]);
    let hit = frame.1.hit_test(&frame.0, point[0], point[1]).expect("notification target hit");
    assert!(descendants(&frame.0, id).contains(&hit), "notification hit={hit} expected subtree={id}");
    app.tap(hit, "click", point[0], point[1]);
}

fn hover(app: &mut VlineApp, frame: &(crabpad_runtime::vline::Tree, VLayout), pointer: &mut crabpad_runtime::input::PointerTracker, point: [f32;2], dpi: f32) {
    use crabpad_runtime::input::PointerKind;
    let hit = frame.1.hit_test_deep(&frame.0, point[0], point[1]);
    for event in pointer.move_to(&frame.0, hit, (point[0], point[1])) {
        let name = match event.kind {
            PointerKind::Enter => "mouseenter", PointerKind::Leave => "mouseleave",
            PointerKind::Over => "mouseover", PointerKind::Out => "mouseout", PointerKind::Move => "mousemove", _ => continue,
        };
        let payload = serde_json::json!({ "id": event.target, "type": name, "x": point[0] / dpi, "y": point[1] / dpi, "relatedTargetId": event.related });
        app.call_str("input", &payload.to_string());
    }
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

fn motion(frame: &(crabpad_runtime::vline::Tree, VLayout), pixels: &[u8], placement: &str, dpi: f32, dark: bool, enter: bool) {
    use crabpad_runtime::vline::animation::Easing;
    let wrapper = frame.0.node_ids_with_class("n-notification-wrapper")[0];
    let card = frame.0.node_ids_with_class("n-notification")[0];
    let node = frame.0.get(wrapper).unwrap();
    let box_rect = frame.1.rects[&wrapper];
    let matrix = node.style.transform.as_ref().expect("original notification placement transform").resolve([box_rect.w, box_rect.h]).unwrap().0;
    let curve = Easing::parse(if enter { "cubic-bezier(0,0,.2,1)" } else { "cubic-bezier(.4,0,1,1)" }).unwrap().value(0.5) as f32;
    let progress = if enter { 1.0 - curve } else { curve };
    let close = |actual: f32, expected: f32, property: &str| assert!((actual - expected).abs() < 0.002,
        "notification {property} midpoint: placement={placement} dpi={dpi} enter={enter} actual={actual} expected={expected}");
    if placement.contains('-') {
        let sign = if placement.ends_with("left") { -1.0 } else { 1.0 };
        close(matrix[0], 1.0, "scale-x"); close(matrix[3], 1.0, "scale-y");
        close(matrix[4] / dpi, sign * box_rect.w / dpi * progress, "own-box translate-x");
        close(matrix[5], 0.0, "translate-y");
    } else {
        close(matrix[0], 1.0 - 0.15 * progress, "scale-x"); close(matrix[3], matrix[0], "scale-y");
    }
    let alpha_curve = Easing::parse("cubic-bezier(.4,0,.2,1)").unwrap().value(0.5) as f32;
    let alpha = node.style.opacity.unwrap();
    close(alpha, if enter { alpha_curve } else { 1.0 - alpha_curve }, "opacity");
    let q = frame.1.rects[&card];
    let point = frame.1.transform(card).point([q.x + q.w / 2.0, q.y + 6.0 * dpi]);
    let width = (960.0 * dpi) as u32;
    assert!(point[0] >= 0.0 && point[0] < width as f32 && point[1] >= 0.0 && point[1] < 640.0 * dpi, "midpoint sample outside frame: {point:?}");
    let at = ((point[1] as u32 * width + point[0] as u32) * 4) as usize;
    let background = if dark { [24.0,24.0,28.0] } else { [240.0,244.0,248.0] };
    let card_color = frame.0.get(card).unwrap().style.background.unwrap();
    for channel in 0..3 {
        let expected = card_color[channel] * 255.0 * alpha + background[channel] * (1.0 - alpha);
        assert!((pixels[at+channel] as f32 - expected).abs() <= 3.0, "notification group-alpha GPU midpoint: placement={placement} dpi={dpi} enter={enter} channel={channel} actual={} expected={expected}", pixels[at+channel]);
    }
}

fn save(root: &Path, case: usize, phase: usize, width: u32, height: u32, pixels: &[u8]) {
    assert!(case < 36 && phase < 6, "unexpected notification output index");
    plain(root).unwrap();
    let file = std::fs::OpenOptions::new().write(true).create_new(true).open(root.join(format!("notice-{case}-{phase}.png"))).unwrap();
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgba); encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().unwrap().write_image_data(pixels).unwrap();
}

fn run(token: &str, control: Option<&str>) -> Result<(), String> {
    let root = fixture_root(token)?;
    let source = input(&root, "notification.cjs")?;
    let css = input(&root, "author.tbl")?;
    let components = include_str!("../src/vline/native-naive.tbl");
    if control == Some("--scrollable") { return run_scrollable(&root, &source, &css, components); }
    if control == Some("--stack") { return run_stack(&root, &source, &css, components); }
    if control == Some("--multiline") { return run_multiline(&root, &source, &css, components); }
    if matches!(control, Some("--overflow" | "--without-scroll-feedback" | "--without-scrollbar-rules")) {
        let stripped = (control == Some("--without-scrollbar-rules")).then(|| components.lines().filter(|line|
            !line.contains("n-scrollbar")).collect::<Vec<_>>().join("\n"));
        return run_overflow(&root, &source, &css, stripped.as_deref().unwrap_or(components), control != Some("--without-scroll-feedback"));
    }
    let negative = match control {
        None => None,
        Some("--without-motion-transform") => Some(components.lines().filter(|line|
            !(line.contains("notification-transition") && line.contains("\ttransform\t"))).collect::<Vec<_>>().join("\n")),
        Some("--without-motion-opacity") => Some(components.lines().filter(|line|
            !(line.contains("notification-transition") && line.contains("\topacity\t"))).collect::<Vec<_>>().join("\n")),
        Some(_) => return Err("unknown notification negative control".into()),
    };
    run_matrix(&root, &source, &css, negative.as_deref().unwrap_or(components))
}

fn probe_id(frame: &(crabpad_runtime::vline::Tree, VLayout), name:&str) -> u32 {
    frame.0.nodes.iter().enumerate().find_map(|(id,node)| node.as_ref()
        .filter(|node| node.prop("data-probe") == Some(name)).map(|_| id as u32))
        .unwrap_or_else(|| panic!("notification probe missing: {name}"))
}

fn dispatch_pointer(app:&mut VlineApp, frame:&(crabpad_runtime::vline::Tree,VLayout), point:[f32;2], dpi:f32, kind:&str, buttons:u8) {
    let mut id = frame.1.hit_test_deep(&frame.0, point[0],point[1]).expect("notification pointer hit");
    while frame.0.get(id).is_some_and(|node| node.kind == crabpad_runtime::vline::tree::Kind::Text) {
        match frame.0.get(id).and_then(|node| node.parent) { Some(parent) => id=parent, None => break }
    }
    app.call_str_ret_arg("input", &serde_json::json!({ "id":id, "type":kind, "button":0, "buttons":buttons,
        "clientX":point[0]/dpi, "clientY":point[1]/dpi }).to_string());
}

fn run_overflow(root: &Path, source: &str, css: &str, components: &str, feedback_enabled:bool) -> Result<(), String> {
    let mut case = 0;
    for dark in [false,true] {
        for viewport in [(960.0,640.0),(360.0,540.0)] {
            for dpi in [1.0,1.5,2.0] {
                let host = VlineHost::from_source_with_clock(source, |_| {}, FrameClock::frozen());
                host.mount("mount", "", &serde_json::json!({ "placement":"top-right", "dark":dark, "scrollable":true,
                    "overflow":true, "viewportWidth":viewport.0, "viewportHeight":viewport.1 }).to_string());
                let mut app = VlineApp::mounted(host, crabpad_runtime::vline::Tree::new());
                app.tree_mut().styles = StyleSet::new("", components, css, "");
                let mut scroll = crabpad_runtime::scroll::ScrollState::default();
                let mut font = FontSystem::new();
                for _ in 0..30 {
                    settle_viewport(&mut app, &mut font, dpi, viewport, &mut scroll, feedback_enabled);
                    app.host().frame_clock().advance(Duration::from_millis(16));
                }
                let frame = settle_viewport(&mut app, &mut font, dpi, viewport, &mut scroll, feedback_enabled);
                assert_eq!(frame.0.node_ids_with_class("n-notification").len(), 8, "overflow keeps eight real notifications");
                let container = frame.0.node_ids_with_class("n-scrollbar-container")[0];
                let range = *scroll.ranges_y.get(&container).expect("notification overflow scroll range");
                assert!(range.content_h > range.client_h + 200.0*dpi && range.client_h > 100.0*dpi
                    && range.client_h <= viewport.1*dpi + 1.0, "notification overflow must exceed a bounded viewport: range={range:?} viewport={viewport:?} dpi={dpi}");
                let (width,height) = ((viewport.0*dpi) as u32,(viewport.1*dpi) as u32);
                let mut renderer = Renderer::new_offscreen(width,height);
                let body = probe_id(&frame,"long-0");
                let body_y = frame.1.rects[&body].y;
                let first_pixels = draw(&mut renderer,&mut font,&frame);
                save(root,case,0,width,height,&first_pixels);
                let hit = frame.1.hit_test_deep(&frame.0,viewport.0*dpi-80.0*dpi,80.0*dpi).expect("overflow wheel target");
                assert!(descendants(&frame.0,container).contains(&hit), "notification wheel starts inside the real scroll container");
                assert!(scroll.wheel(&frame.0,Some(hit),(0.0,120.0*dpi)),"notification wheel consumes overflowing content");
                let frame = settle_viewport(&mut app,&mut font,dpi,viewport,&mut scroll,feedback_enabled);
                assert!((frame.1.rects[&body].y-(body_y-120.0*dpi)).abs() <= 1.0,"notification wheel moves the drawn body with the offset");
                let rect = &snapshot(&app)["rects"]["long-0"];
                assert!((rect["top"].as_f64().unwrap() as f32-frame.1.rects[&body].y/dpi).abs() <= 0.02,"notification DOMRect shares the scrolled drawing coordinates");
                let wheel_pixels = draw(&mut renderer,&mut font,&frame);
                assert!(wheel_pixels.iter().zip(&first_pixels).filter(|(a,b)|a!=b).count()>100,"notification wheel changes actual pixels");
                save(root,case,1,width,height,&wheel_pixels);
                let mut pointer = crabpad_runtime::input::PointerTracker::default();
                let content_rect = frame.1.rects[&container];
                hover(&mut app,&frame,&mut pointer,[content_rect.x+content_rect.w/2.0,content_rect.y+80.0*dpi],dpi);
                // 新 thumb 正处在 fade-in 的 all 过渡起点；先用真实宿主帧完成入场，
                // 否则同钟拖拽后的 top 仍是过渡呈现旧值，不能当回流失效。
                for _ in 0..14 {
                    app.host().frame_clock().advance(Duration::from_millis(16));
                    settle_viewport(&mut app,&mut font,dpi,viewport,&mut scroll,feedback_enabled);
                }
                let frame = settle_viewport(&mut app,&mut font,dpi,viewport,&mut scroll,feedback_enabled);
                let vertical = frame.0.node_ids_with_class("n-scrollbar-rail--vertical").into_iter().next().expect("notification vertical scrollbar rail");
                let thumb = descendants(&frame.0,vertical).into_iter().find(|id|frame.0.get(*id).is_some_and(|node|
                    node.prop("class").is_some_and(|value|value.split_whitespace().any(|token|token=="n-scrollbar-rail__scrollbar"))))
                    .expect("notification visible scrollbar thumb");
                let thumb_rect = frame.1.rects[&thumb];
                assert!(thumb_rect.h>1.0 && thumb_rect.h<content_rect.h,"notification thumb reflects the overflow ratio: {thumb_rect:?}");
                let point = [thumb_rect.x+thumb_rect.w/2.0,thumb_rect.y+thumb_rect.h/2.0];
                let hit = frame.1.hit_test_deep(&frame.0,point[0],point[1]).expect("notification thumb hit");
                assert!(descendants(&frame.0,thumb).contains(&hit),"notification thumb is the visible pointer target: hit={hit} thumb={thumb}");
                dispatch_pointer(&mut app,&frame,point,dpi,"mousedown",1);
                let moved = [content_rect.x+20.0*dpi,point[1]+60.0*dpi];
                dispatch_pointer(&mut app,&frame,moved,dpi,"mousemove",1);
                let frame = settle_viewport(&mut app,&mut font,dpi,viewport,&mut scroll,feedback_enabled);
                let after_drag = scroll.y[&container];
                assert!(after_drag>120.0*dpi+20.0*dpi,"notification scrollbar drag must reach host offsets: actual={after_drag} dpi={dpi}");
                // all 过渡中的 top 呈现值在同钟首帧仍是旧值；推进真实时钟再验移动。
                app.host().frame_clock().advance(Duration::from_millis(32));
                let frame = settle_viewport(&mut app,&mut font,dpi,viewport,&mut scroll,feedback_enabled);
                assert!(frame.1.rects[&thumb].y>thumb_rect.y,"notification host feedback updates the thumb position: old={thumb_rect:?} new={:?} offset={after_drag}",frame.1.rects[&thumb]);
                dispatch_pointer(&mut app,&frame,moved,dpi,"mouseup",0);
                dispatch_pointer(&mut app,&frame,[moved[0],moved[1]+30.0*dpi],dpi,"mousemove",0);
                let frame = settle_viewport(&mut app,&mut font,dpi,viewport,&mut scroll,feedback_enabled);
                assert_eq!(scroll.y[&container],after_drag,"notification released scrollbar no longer handles window movement");
                save(root,case,2,width,height,&draw(&mut renderer,&mut font,&frame));
                assert!(scroll.wheel(&frame.0,Some(container),(0.0,100000.0*dpi)),"notification wheel reaches the lower boundary");
                let frame = settle_viewport(&mut app,&mut font,dpi,viewport,&mut scroll,feedback_enabled);
                assert!((scroll.y[&container]-(range.content_h-range.client_h)).abs()<=1.0,"notification scrolling clamps at the exact content boundary");
                tap(&mut app,&frame,"long-action-7");
                assert!(snapshot(&app)["events"].as_array().unwrap().contains(&serde_json::json!("long-action:7")),"notification scrolled action receives the real click");
                save(root,case,3,width,height,&draw(&mut renderer,&mut font,&frame));
                assert!(!scroll.wheel(&frame.0,Some(container),(0.0,100.0*dpi)),"notification wheel at bottom is not falsely consumed");
                assert!(scroll.wheel(&frame.0,Some(container),(0.0,-100000.0*dpi)),"notification wheel restores the top");
                let frame = settle_viewport(&mut app,&mut font,dpi,viewport,&mut scroll,feedback_enabled);
                assert_eq!(scroll.y[&container],0.0);
                tap(&mut app,&frame,"long-action-0");
                assert!(snapshot(&app)["events"].as_array().unwrap().contains(&serde_json::json!("long-action:0")),"notification restored top action remains clickable");
                save(root,case,4,width,height,&draw(&mut renderer,&mut font,&frame));
                app.unmount();
                app.sync();
                let frame = settle_viewport(&mut app,&mut font,dpi,viewport,&mut scroll,feedback_enabled);
                assert!(scroll.x.is_empty() && scroll.y.is_empty(),"notification unmount releases scrolling state");
                assert_eq!(app.timer_wait_ms(),"-1","notification scrollbar timers are released");
                assert_eq!(app.diag(),r#"{"error":"","warn":""}"#,"notification overflow callbacks remain clean");
                save(root,case,5,width,height,&draw(&mut renderer,&mut font,&frame));
                println!("notification-overflow: PASS case={case} dark={dark} dpi={dpi} width={} wheel/drag/DOMRect/GPU/clamp/actions/cleanup",viewport.0);
                case += 1;
            }
        }
    }
    println!("notification-overflow: PASS cases={case}");
    Ok(())
}

fn run_multiline(root: &Path, source: &str, css: &str, components: &str) -> Result<(), String> {
    for (case, dpi) in [1.0,1.5,2.0].into_iter().enumerate() {
        let host = VlineHost::from_source_with_clock(source, |_| {}, FrameClock::frozen());
        host.mount("mount", "", r#"{"placement":"top-right"}"#);
        let mut app = VlineApp::mounted(host, crabpad_runtime::vline::Tree::new());
        app.tree_mut().styles = StyleSet::new("", components, css, "");
        let mut font = FontSystem::new();
        let frame = settle(&mut app, &mut font, dpi);
        tap(&mut app, &frame, "multiline");
        let frame = advance(&mut app, &mut font, dpi, 352);
        let id = frame.0.node_ids_with_class("n-notification-main__content")[0];
        let content = frame.1.rects[&id];
        let expected_height = 4.0 * 14.0 * 1.6 * dpi;
        assert!((content.h - expected_height).abs() <= 1.0, "notification pre-wrap must reserve the blank line: dpi={dpi} actual={} expected={expected_height}", content.h);
        let description = frame.0.node_ids_with_class("n-notification-main__description")[0];
        assert!((frame.1.rects[&description].h - 2.0*12.0*1.6*dpi).abs() <= 1.0, "description two preserved newlines");
        let painted = paint(&frame.0, &frame.1, &mut font);
        assert!(painted.texts.iter().any(|draw| draw.text.starts_with("  Alpha  Beta")), "notification pre-wrap keeps author indentation");
        let last = painted.texts.iter().find(|draw| draw.text == "Last line").expect("notification draws the final line");
        let expected_y = content.y + 3.0 * 14.0 * 1.6 * dpi;
        assert!((last.origin[1] - expected_y).abs() <= 1.0, "notification blank line must appear before Last line, not as trailing empty height: dpi={dpi} actual={} expected={expected_y}", last.origin[1]);
        assert!(last.shaped.is_some(), "notification text must preserve full-source shaped glyphs rather than reshape substrings");
        tap(&mut app, &frame, "action-long");
        assert!(snapshot(&app)["events"].as_array().unwrap().contains(&serde_json::json!("action:long")));
        let mut renderer = Renderer::new_offscreen((960.0*dpi) as u32, (640.0*dpi) as u32);
        save(root, case, 0, (960.0*dpi) as u32, (640.0*dpi) as u32, &draw(&mut renderer, &mut font, &frame));
        tap(&mut app, &frame, "destroy-all");
        let frame = advance(&mut app, &mut font, dpi, 352);
        assert!(frame.0.node_ids_with_class("n-notification-container").is_empty());
        assert_eq!(app.timer_wait_ms(), "-1"); app.unmount();
        println!("notification-multiline: PASS dpi={dpi} whitespace/blank-line/action/cleanup");
    }
    println!("notification-multiline: PASS cases=3");
    Ok(())
}

fn run_scrollable(root: &Path, source: &str, css: &str, components: &str) -> Result<(), String> {
    for (case, dpi) in [1.0,1.5,2.0].into_iter().enumerate() {
        let host = VlineHost::from_source_with_clock(source, |_| {}, FrameClock::frozen());
        host.mount("mount", "", r#"{"placement":"top-right","scrollable":true}"#);
        let mut app = VlineApp::mounted(host, crabpad_runtime::vline::Tree::new());
        app.tree_mut().styles = StyleSet::new("", components, css, "");
        let mut font = FontSystem::new();
        let frame = settle(&mut app, &mut font, dpi);
        tap(&mut app, &frame, "first");
        let frame = advance(&mut app, &mut font, dpi, 352);
        tap(&mut app, &frame, "second");
        let frame = advance(&mut app, &mut font, dpi, 352);
        let ids = frame.0.node_ids_with_class("n-notification");
        assert_eq!(ids.len(), 2, "original scrollable notifications");
        assert_eq!(frame.0.node_ids_with_class("n-notification-container--scrollable").len(), 1);
        assert_eq!(frame.0.node_ids_with_class("n-scrollbar-container").len(), 1);
        for id in &ids {
            let q = frame.1.rects[id];
            assert!(q.x >= 0.0 && q.y >= 0.0 && q.x + q.w <= 960.0*dpi+1.0 && q.y+q.h <= 640.0*dpi+1.0,
                "every scrollable notice must fit the viewport: dpi={dpi} id={id} rect={q:?}");
        }
        let mut renderer = Renderer::new_offscreen((960.0*dpi) as u32, (640.0*dpi) as u32);
        save(root, case, 0, (960.0*dpi) as u32, (640.0*dpi) as u32, &draw(&mut renderer, &mut font, &frame));
        let close = frame.0.node_ids_with_class("n-notification__close").into_iter().find(|id| descendants(&frame.0, ids[0]).contains(id)).unwrap();
        tap_id(&mut app, &frame, close);
        let frame = advance(&mut app, &mut font, dpi, 352);
        assert_eq!(frame.0.node_ids_with_class("n-notification").len(), 1);
        tap(&mut app, &frame, "destroy-all");
        let frame = advance(&mut app, &mut font, dpi, 352);
        assert!(frame.0.node_ids_with_class("n-notification-container").is_empty());
        assert_eq!(app.css_deadline(), None); assert_eq!(app.timer_wait_ms(), "-1");
        let diag: Value = serde_json::from_str(&app.diag()).unwrap();
        assert_eq!(diag["error"], "", "{diag}"); assert_eq!(diag["warn"], "", "{diag}");
        app.unmount();
        println!("notification-scrollable: PASS dpi={dpi} original-container/close/cleanup");
    }
    println!("notification-scrollable: PASS cases=3");
    Ok(())
}

fn run_stack(root: &Path, source: &str, css: &str, components: &str) -> Result<(), String> {
    let mut case = 0;
    for dark in [false, true] {
        for placement in ["bottom-right", "bottom-left", "top-right", "top-left", "bottom", "top"] {
            for dpi in [1.0, 1.5, 2.0] {
                let host = VlineHost::from_source_with_clock(source, |_| {}, FrameClock::frozen());
                host.mount("mount", "", &serde_json::json!({ "placement": placement, "dark": dark, "stack": true }).to_string());
                let mut app = VlineApp::mounted(host, crabpad_runtime::vline::Tree::new());
                app.tree_mut().styles = StyleSet::new("", components, css, "");
                let mut font = FontSystem::new();
                let frame = settle(&mut app, &mut font, dpi);
                tap(&mut app, &frame, "first");
                let frame = advance(&mut app, &mut font, dpi, 352);
                tap(&mut app, &frame, "second");
                let frame = advance(&mut app, &mut font, dpi, 352);
                let (width, height) = ((960.0 * dpi) as u32, (640.0 * dpi) as u32);
                let mut renderer = Renderer::new_offscreen(width, height);
                let pixels = draw(&mut renderer, &mut font, &frame);
                save(root, case, 0, width, height, &pixels);
                let ids = frame.0.node_ids_with_class("n-notification");
                assert_eq!(ids.len(), 2, "default scrollable stack keeps both original notices");
                let containers = frame.0.node_ids_with_class("n-notification-container");
                assert_eq!(containers.len(), 1, "one original notification container");
                let scrollable = placement.contains('-');
                assert_eq!(frame.0.node_ids_with_class("n-notification-container--scrollable").len(), usize::from(scrollable),
                    "Naive scrolls corner placements only; centered top/bottom retain their documented non-scrollable structure");
                let container = frame.1.rects[&containers[0]];
                if placement.starts_with("bottom-") {
                    assert!((container.y + container.h - height as f32).abs() <= 1.0,
                        "bottom default scrollable container must reanchor its final height: placement={placement} dpi={dpi} container={container:?} viewport={width}x{height}");
                }
                let scroll = frame.0.node_ids_with_class("n-scrollbar-container");
                assert_eq!(scroll.len(), usize::from(scrollable));
                let clip = if scrollable { frame.1.content_rect(scroll[0]).unwrap() } else { container };
                let mut ranges = Vec::new();
                let painted = crabpad_runtime::vline::paint::paint_with_form_traced(&frame.0, &frame.1, &mut font, None, Some(&mut ranges));
                let mut boxes = Vec::new();
                for label in ["first", "second"] {
                    let action = probe_id(&frame, &format!("action-{label}"));
                    let card = ids.iter().copied().find(|id| descendants(&frame.0, *id).contains(&action)).unwrap();
                    let body = descendants(&frame.0, card).into_iter().find(|id| frame.0.get(*id).is_some_and(|node|
                        node.prop("class").is_some_and(|value| value.split_whitespace().any(|token| token == "n-notification-main__content")))).unwrap();
                    let q = frame.1.rects[&card];
                    assert!(q.x >= 0.0 && q.y >= 0.0 && q.x + q.w <= width as f32 + 1.0 && q.y + q.h <= height as f32 + 1.0,
                        "every default scrollable card must fit: placement={placement} dark={dark} dpi={dpi} label={label} card={q:?} viewport={width}x{height}");
                    assert!(q.y >= clip.y - 1.0 && q.y + q.h <= clip.y + clip.h + 1.0,
                        "both notices must fit the actual scrollbar clip: placement={placement} dpi={dpi} label={label} card={q:?} clip={clip:?}");
                    boxes.push(q);
                    let inside = descendants(&frame.0, card);
                    let footer = inside.iter().copied().find(|id| frame.0.get(*id).is_some_and(|node|
                        node.prop("class").is_some_and(|value| value.split_whitespace().any(|token| token == "n-notification-main-footer")))).unwrap();
                    for id in inside.iter().copied().filter(|id| *id == body || *id == footer || *id == action
                        || frame.0.get(*id).is_some_and(|node| !node.text.is_empty())) {
                        let r = frame.1.rects[&id];
                        assert!(r.x >= q.x - 1.0 && r.y >= q.y - 1.0 && r.x + r.w <= q.x + q.w + 1.0 && r.y + r.h <= q.y + q.h + 1.0,
                            "notice body/footer/text must fit its card: placement={placement} dpi={dpi} label={label} id={id} rect={r:?} card={q:?}");
                    }
                    let body_rect = frame.1.rects[&body];
                    let (start, end) = crabpad_runtime::vline::paint::trace_range_of(&ranges, body).expect("notification body paint interval");
                    let last_row = painted.order[start..end].iter().filter_map(|op| match op {
                        PaintOp::Text(index) => Some(&painted.texts[*index]), _ => None,
                    }).max_by(|a, b| a.origin[1].total_cmp(&b.origin[1]))
                        .expect("notification body must produce drawn text rows");
                    assert!(last_row.text.contains("action."), "notification must draw the final body word: label={label} last={last_row:?}");
                    for (part, r) in [("last body row", [body_rect.x, last_row.origin[1], body_rect.w, last_row.line_height]),
                        ("footer action", { let a = frame.1.rects[&action]; [a.x, a.y, a.w, a.h] })] {
                        let color = frame.0.get(card).unwrap().style.background.unwrap();
                        let mut ink = 0;
                        for y in r[1].max(0.0) as u32..(r[1] + r[3]).min(height as f32) as u32 {
                            for x in r[0].max(0.0) as u32..(r[0] + r[2]).min(width as f32) as u32 {
                                let at = ((y * width + x) * 4) as usize;
                                if pixels[at..at + 3].iter().zip(color).any(|(value, background)| (*value as f32 - background * 255.0).abs() > 40.0) { ink += 1; }
                            }
                        }
                        assert!(ink > 10, "notification {part} must reach GPU pixels: placement={placement} dark={dark} dpi={dpi} label={label} ink={ink} rect={r:?} viewport={width}x{height}");
                    }
                    tap_id(&mut app, &frame, action);
                    assert!(snapshot(&app)["events"].as_array().unwrap().contains(&serde_json::json!(format!("action:{label}"))),
                        "each complete footer must remain independently clickable: placement={placement} dpi={dpi} label={label}");
                }
                boxes.sort_by(|a, b| a.y.total_cmp(&b.y));
                assert!(boxes[0].y + boxes[0].h <= boxes[1].y + 1.0, "default scrollable cards must not overlap: {boxes:?}");
                let close = frame.0.node_ids_with_class("n-notification__close").into_iter()
                    .find(|id| descendants(&frame.0, ids[1]).contains(id)).unwrap();
                tap_id(&mut app, &frame, close);
                let frame = advance(&mut app, &mut font, dpi, 352);
                assert_eq!(frame.0.node_ids_with_class("n-notification"), [ids[0]], "closing the second notice must preserve the first owner");
                save(root, case, 1, width, height, &draw(&mut renderer, &mut font, &frame));
                tap(&mut app, &frame, "destroy-all");
                let frame = advance(&mut app, &mut font, dpi, 352);
                assert!(frame.0.node_ids_with_class("n-notification-container").is_empty());
                assert_eq!(app.css_deadline(), None); assert_eq!(app.timer_wait_ms(), "-1");
                assert_eq!(app.diag(), r#"{"error":"","warn":""}"#);
                save(root, case, 2, width, height, &draw(&mut renderer, &mut font, &frame));
                app.unmount();
                println!("notification-stack: PASS placement={placement} dark={dark} dpi={dpi} default-scrollable/two-cards/body/footer/GPU/actions/close/cleanup");
                case += 1;
            }
        }
    }
    println!("notification-stack: PASS cases={case}");
    Ok(())
}

fn run_matrix(root: &Path, source: &str, css: &str, components: &str) -> Result<(), String> {
    let mut case = 0;
    for dark in [false, true] {
        for placement in ["top", "bottom", "top-left", "top-right", "bottom-left", "bottom-right"] {
            for dpi in [1.0, 1.5, 2.0] {
                let clock = FrameClock::frozen();
                let host = VlineHost::from_source_with_clock(&source, |_| {}, clock);
                host.mount("mount", "", &serde_json::json!({ "placement": placement, "dark": dark }).to_string());
                let mut app = VlineApp::mounted(host, crabpad_runtime::vline::Tree::new());
                app.tree_mut().styles = StyleSet::new("", components, css, "");
                let mut font = FontSystem::new();
                let mut renderer = Renderer::new_offscreen((960.0 * dpi) as u32, (640.0 * dpi) as u32);
                let frame = settle(&mut app, &mut font, dpi);
                tap(&mut app, &frame, "first");
                let frame = advance(&mut app, &mut font, dpi, 182);
                let wrapper = frame.0.node_ids_with_class("n-notification-wrapper")[0];
                let card = frame.0.node_ids_with_class("n-notification")[0];
                let height = frame.1.rects[&wrapper].h / dpi;
                let full_height = frame.1.rects[&card].h / dpi;
                assert!(height > 1.0 && height < full_height, "native enter height must be measured then interpolated, not zero until afterEnter: placement={placement} dpi={dpi} wrapper={height} card={full_height}");
                assert!(frame.0.get(wrapper).unwrap().style.opacity.is_some_and(|alpha| alpha > 0.0 && alpha < 1.0), "native enter opacity midpoint");
                assert!(!snapshot(&app)["events"].as_array().unwrap().contains(&serde_json::json!("entered:first")), "enter callback cannot fire at the midpoint");
                let pixels = draw(&mut renderer, &mut font, &frame);
                motion(&frame, &pixels, placement, dpi, dark, true);
                save(&root, case, 3, (960.0 * dpi) as u32, (640.0 * dpi) as u32, &pixels);
                let frame = advance(&mut app, &mut font, dpi, 170);
                assert!(snapshot(&app)["events"].as_array().unwrap().contains(&serde_json::json!("entered:first")), "native enter must finish");
                tap(&mut app, &frame, "second");
                let frame = advance(&mut app, &mut font, dpi, 352);
                let ids = frame.0.node_ids_with_class("n-notification");
                assert_eq!(ids.len(), 2, "two original notifications placement={placement} dpi={dpi}");
                let mut boxes = ids.iter().map(|id| {
                    let q = frame.1.rects[id];
                    assert!((q.w / dpi - 365.0).abs() <= 1.0 / dpi, "notification width: {q:?}");
                    assert!(q.x >= 0.0 && q.y >= 0.0 && q.x + q.w <= 960.0 * dpi + 1.0 && q.y + q.h <= 640.0 * dpi + 1.0,
                        "notification outside viewport: placement={placement} dpi={dpi} box={q:?}");
                    (q, *id)
                }).collect::<Vec<_>>();
                boxes.sort_by(|(a, _), (b, _)| a.y.total_cmp(&b.y));
                assert!(boxes[0].0.y + boxes[0].0.h <= boxes[1].0.y + 1.0, "notifications overlap: {boxes:?}");
                if std::env::var("CRABPAD_NOTIFICATION_DIAG").is_ok() {
                    let container = frame.0.node_ids_with_class("n-notification-container").first().copied();
                    let root = frame.0.root;
                    eprintln!("notification-diag: placement={placement} dpi={dpi} root={root:?} root_rect={:?} container_rect={:?} cards={:?}",
                        root.and_then(|id| frame.1.rects.get(&id)),
                        container.as_ref().and_then(|id| frame.1.rects.get(id)),
                        boxes.iter().map(|(q, _)| [q.x, q.y, q.w, q.h]).collect::<Vec<_>>());
                }
                let pixels = draw(&mut renderer, &mut font, &frame);
                let width = (960.0 * dpi) as u32;
                for (q, id) in &boxes {
                    let at = (((q.y + q.h / 2.0) as u32 * width + (q.x + 4.0 * dpi) as u32) * 4) as usize;
                    let expected = frame.0.get(*id).unwrap().style.background.unwrap();
                    let reference = if dark { [72.0,72.0,78.0] } else { [255.0;3] };
                    assert!(expected[..3].iter().zip(reference).all(|(actual, expected)| (actual*255.0-expected).abs() <= 1.0), "notification upstream theme must be correct, not merely self-consistent: dark={dark} actual={expected:?} reference={reference:?}");
                    assert!(pixels[at..at + 3].iter().zip(expected).all(|(actual, expected)|
                        (*actual as f32 - expected * 255.0).abs() <= 2.0), "notification theme background: placement={placement} dark={dark}");
                    let inside = descendants(&frame.0, *id);
                    let mut ink = 0;
                    for text_id in inside.into_iter().filter(|id| frame.0.get(*id).is_some_and(|node| !node.text.is_empty())) {
                        if let Some(text_rect) = frame.1.rects.get(&text_id) {
                            assert!(text_rect.x >= q.x - 1.0 && text_rect.y >= q.y - 1.0 && text_rect.x + text_rect.w <= q.x + q.w + 1.0
                                && text_rect.y + text_rect.h <= q.y + q.h + 1.0, "notification text outside card: {text_rect:?} card={q:?}");
                        }
                    }
                    for y in q.y.max(0.0) as u32..(q.y + q.h).min(640.0 * dpi) as u32 {
                        for x in q.x.max(0.0) as u32..(q.x + q.w).min(960.0 * dpi) as u32 {
                            let at = ((y * width + x) * 4) as usize;
                            if pixels[at..at + 3].iter().zip(expected).any(|(value, background)| (*value as f32 - background * 255.0).abs() > 40.0) { ink += 1; }
                        }
                    }
                    assert!(ink > 100, "notification title/body/action cannot be an empty background: ink={ink}");
                }
                save(&root, case, 0, width, (640.0 * dpi) as u32, &pixels);
                tap(&mut app, &frame, "action-first");
                assert!(snapshot(&app)["events"].as_array().unwrap().contains(&serde_json::json!("action:first")));
                let close = frame.0.node_ids_with_class("n-notification__close").into_iter()
                    .find(|id| descendants(&frame.0, ids[0]).contains(id)).unwrap();
                tap_id(&mut app, &frame, close);
                let frame = advance(&mut app, &mut font, dpi, 182);
                assert_eq!(frame.0.node_ids_with_class("n-notification").len(), 2, "leave retains its original owner at midpoint");
                let wrapper = frame.0.get(ids[0]).unwrap().parent.unwrap();
                let node = frame.0.get(wrapper).unwrap();
                let height = frame.1.rects[&wrapper].h / dpi;
                assert!(height > 1.0 && height < full_height, "native leave height midpoint: placement={placement} dpi={dpi} wrapper={height} original={full_height}");
                assert!(node.style.opacity.is_some_and(|alpha| alpha > 0.0 && alpha < 1.0), "native leave opacity midpoint");
                let pixels = draw(&mut renderer, &mut font, &frame);
                motion(&frame, &pixels, placement, dpi, dark, false);
                save(&root, case, 4, width, (640.0 * dpi) as u32, &pixels);
                let frame = advance(&mut app, &mut font, dpi, 170);
                assert_eq!(frame.0.node_ids_with_class("n-notification").len(), 1, "close removes only one notification");
                save(&root, case, 1, width, (640.0 * dpi) as u32, &draw(&mut renderer, &mut font, &frame));
                tap(&mut app, &frame, "destroy-all");
                let frame = advance(&mut app, &mut font, dpi, 352);
                assert!(frame.0.node_ids_with_class("n-notification-container").is_empty());
                assert_eq!(app.css_deadline(), None); assert_eq!(app.timer_wait_ms(), "-1");
                let diag: Value = serde_json::from_str(&app.diag()).unwrap();
                assert_eq!(diag["error"], "", "{diag}"); assert_eq!(diag["warn"], "", "{diag}");
                save(&root, case, 2, width, (640.0 * dpi) as u32, &draw(&mut renderer, &mut font, &frame));
                tap(&mut app, &frame, "timed");
                let frame = advance(&mut app, &mut font, dpi, 352);
                let owner = frame.0.node_ids_with_class("n-notification")[0];
                assert!(frame.0.node_ids_with_class("n-notification__close").is_empty(), "closable=false cannot expose a close icon");
                let q = frame.1.rects[&owner];
                let point = frame.1.transform(owner).point([q.x + q.w / 2.0, q.y + 6.0 * dpi]);
                let mut pointer = crabpad_runtime::input::PointerTracker::default();
                hover(&mut app, &frame, &mut pointer, point, dpi);
                let frame = advance(&mut app, &mut font, dpi, 1200);
                assert_eq!(frame.0.node_ids_with_class("n-notification"), [owner], "real native enter pauses the notice deadline");
                assert!(!snapshot(&app)["events"].as_array().unwrap().contains(&serde_json::json!("left:timed")));
                tap(&mut app, &frame, "update");
                let frame = settle(&mut app, &mut font, dpi);
                assert_eq!(frame.0.node_ids_with_class("n-notification"), [owner], "reactive update cannot replace the owner");
                assert!(snapshot(&app)["rects"].get("updated").is_some(), "updated content reaches real DOMRect feedback");
                save(&root, case, 5, width, (640.0 * dpi) as u32, &draw(&mut renderer, &mut font, &frame));
                hover(&mut app, &frame, &mut pointer, [32.0*dpi,300.0*dpi], dpi);
                let frame = advance(&mut app, &mut font, dpi, 999);
                assert_eq!(frame.0.node_ids_with_class("n-notification"), [owner], "mouseleave restarts full duration");
                let frame = advance(&mut app, &mut font, dpi, 1);
                assert_eq!(frame.0.node_ids_with_class("n-notification"), [owner], "expiry retains the leaving owner");
                let frame = advance(&mut app, &mut font, dpi, 352);
                assert!(frame.0.node_ids_with_class("n-notification-container").is_empty());
                assert_eq!(app.timer_wait_ms(), "-1");
                tap(&mut app, &frame, "outsider"); tap(&mut app, &frame, "timed");
                let frame = advance(&mut app, &mut font, dpi, 352);
                let pending: f64 = app.timer_wait_ms().parse().unwrap();
                assert!(pending > 0.0 && pending <= 1000.0, "notice deadline is earliest before unmount: {pending}");
                tap(&mut app, &frame, "provider");
                let frame = settle(&mut app, &mut font, dpi);
                assert!(frame.0.node_ids_with_class("n-notification-container").is_empty());
                let pending: f64 = app.timer_wait_ms().parse().unwrap();
                assert!(pending > 9000.0, "provider unmount cancels its deadline but preserves unrelated timer: {pending}");
                let frame = advance(&mut app, &mut font, dpi, 1200);
                assert!(frame.0.node_ids_with_class("n-notification-container").is_empty());
                assert!(!snapshot(&app)["events"].as_array().unwrap().contains(&serde_json::json!("outsider")));
                let diag: Value = serde_json::from_str(&app.diag()).unwrap();
                assert_eq!(diag["error"], "", "{diag}"); assert_eq!(diag["warn"], "", "{diag}");
                app.unmount(); assert_eq!(app.timer_wait_ms(), "-1");
                println!("notification-native: PASS placement={placement} dark={dark} dpi={dpi} stack/theme/text/motion/action/close/hover/update/unmount/idle");
                case += 1;
            }
        }
    }
    assert_eq!(case, 36);
    println!("notification-native: PASS cases=36 Vue/QuickJS/native-timeline/GPU/placement/stack/theme/cleanup");
    Ok(())
}

fn main() {
    let mut args = std::env::args().skip(1);
    let token = args.next().unwrap_or_default();
    let control = args.next();
    let result = std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(move || run(&token, control.as_deref())).unwrap().join();
    match result { Ok(Ok(())) => {}, Ok(Err(error)) => { eprintln!("notification-native: FAIL {error}"); std::process::exit(1); }, Err(_) => std::process::exit(1) }
}

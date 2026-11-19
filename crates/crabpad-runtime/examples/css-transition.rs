use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};
use cosmic_text::{FontSystem, SwashCache};
use crabpad_runtime::render::{Renderer, Scene, SceneDraw};
use crabpad_runtime::vline::{VlineApp, VLayout, StyleSet, paint::{paint, to_line_spec, PaintOp}, sheet::ThemeKind};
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
    if !token.starts_with("transition-e2e-") || token.len() > 96
        || !token.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-') { return Err("expected transition-e2e directory identifier, not a path".into()); }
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
    if !matches!(name, "transition.cjs" | "author.tbl") { return Err("unexpected fixture input".into()); }
    let path = root.join(name);
    plain(&path)?;
    if !path.is_file() || path.canonicalize().map_err(|e| e.to_string())?.parent() != Some(root) { return Err("fixture input outside root".into()); }
    String::from_utf8(crabpad_runtime::render::image::read_bounded(&path, 4 * 1024 * 1024)?).map_err(|e| e.to_string())
}

fn output(root: &Path, frame: usize, dpi: usize) -> std::fs::File {
    assert!(frame <= 7 && (1..=3).contains(&dpi), "unexpected fixture output index");
    plain(root).expect("plain fixture root");
    std::fs::OpenOptions::new().write(true).create_new(true).open(root.join(format!("frame-{frame}-dpi-{dpi}.png"))).expect("new fixture output")
}

fn snapshot(app: &VlineApp) -> Value { serde_json::from_str(&app.call_str_ret("transitionProbe")).unwrap() }

fn sample(app: &mut VlineApp, renderer: &mut Renderer, font: &mut FontSystem, scene: &mut Scene,
    time: Instant, dpi: f32, expected: f32, elapsed_ms: u64, file: std::fs::File) {
    let (tree, layout) = (0..8).find_map(|_| {
        let mut tree = app.tree().clone();
        if app.resolve_frame_styles(&mut tree, ThemeKind::Light, 640.0, 360.0, dpi, &Default::default(), Default::default(), Some(time)) > 0 { return None; }
        let layout = VLayout::build_with_font(&tree, 640.0 * dpi, 360.0 * dpi, Some(font)).unwrap();
        if app.set_rects(&layout.rects_json_at(640.0 * dpi, 360.0 * dpi, dpi)) > 0 { return None; }
        Some((tree, layout))
    }).expect("transition fixture settles within eight passes");
    let node_id = |name: &str| tree.nodes.iter().enumerate().find_map(|(id, node)|
        node.as_ref().filter(|node| node.prop("data-probe") == Some(name)).map(|_| id as u32)).unwrap();
    let width_id = node_id("width");
    let width = layout.rects[&width_id];
    assert!((width.w / dpi - (80.0 + expected * 80.0)).abs() <= 1.0 / dpi, "width dpi={dpi} progress={expected} actual={width:?}");
    let rotate_id = node_id("rotation");
    let matrix = layout.transform(rotate_id);
    let angle = expected * std::f32::consts::PI;
    assert!((matrix.0[0] - angle.cos()).abs() < 0.0001 && (matrix.0[1] - angle.sin()).abs() < 0.0001,
        "rotation midpoint dpi={dpi} progress={expected} matrix={matrix:?}");
    let tile = layout.rects[&rotate_id];
    let center = matrix.point([tile.x + tile.w / 2.0, tile.y + tile.h / 2.0]);
    assert_eq!(layout.hit_test_deep(&tree, center[0], center[1]), Some(rotate_id), "paint and hit snapshot must agree");
    // The @keyframes pulse tile interpolates red→blue over 400ms and holds blue
    // via fill forwards; its sampled color is part of the same presented snapshot.
    let pulse_progress = (elapsed_ms as f32 / 400.0).clamp(0.0, 1.0);
    let pulse = layout.rects[&node_id("pulse")];
    let painted = paint(&tree, &layout, font);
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
    renderer.upload(scene); renderer.ensure_offscreen(); renderer.draw(renderer.offscreen_view()); renderer.poll_wait();
    let (w, h, pixels) = renderer.read_offscreen();
    let at = (((width.y + 28.0 * dpi) as u32 * w + (width.x + 20.0 * dpi) as u32) * 4) as usize;
    let color = [((1.0 - expected) * 255.0).round() as i32, 0, (expected * 255.0).round() as i32];
    assert!(pixels[at..at + 3].iter().zip(color).all(|(a, b)| (*a as i32 - b).abs() <= 1), "GPU color dpi={dpi} actual={:?} expected={color:?}", &pixels[at..at + 4]);
    let pulse_at = (((pulse.y + pulse.h / 2.0) as u32 * w + (pulse.x + pulse.w / 2.0) as u32) * 4) as usize;
    let pulse_color = [((1.0 - pulse_progress) * 255.0).round() as i32, 0, (pulse_progress * 255.0).round() as i32];
    assert!(pixels[pulse_at..pulse_at + 3].iter().zip(pulse_color).all(|(a, b)| (*a as i32 - b).abs() <= 1),
        "GPU keyframe color dpi={dpi} elapsed={elapsed_ms}ms actual={:?} expected={pulse_color:?}", &pixels[pulse_at..pulse_at + 4]);
    let raw = app.host().call_str_checked("transitionRects", "").expect("fixture DOMRect callback");
    let probe: Value = serde_json::from_str(&raw).expect("fixture DOMRect JSON");
    let box_width = probe["width"]["width"].as_f64().unwrap();
    assert!((box_width - f64::from(width.w / dpi)).abs() < 0.001, "DOMRect uses presentation geometry");
    let mut encoder = png::Encoder::new(file, w, h);
    encoder.set_color(png::ColorType::Rgba); encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().unwrap().write_image_data(&pixels).unwrap();
    let diag: Value = serde_json::from_str(&app.diag()).unwrap();
    assert_eq!(diag["error"], "", "fixture error: {diag}"); assert_eq!(diag["warn"], "", "fixture warning: {diag}");
}

fn run(token: &str) -> Result<(), String> {
    let root = fixture_root(token)?;
    let source = input(&root, "transition.cjs")?;
    let css = input(&root, "author.tbl")?;
    for (index, dpi) in [1.0, 1.5, 2.0].into_iter().enumerate() {
        let mut app = VlineApp::from_source(&source, None, None);
        app.tree_mut().styles = StyleSet::new("", "", &css, "");
        let mut renderer = Renderer::new_offscreen((640.0 * dpi) as u32, (360.0 * dpi) as u32);
        let mut font = FontSystem::new(); let mut scene = Scene::new(&mut font);
        let start = Instant::now();
        sample(&mut app, &mut renderer, &mut font, &mut scene, start, dpi, 0.0, 0, output(&root, 0, index + 1));
        let toggle = app.tree().nodes.iter().enumerate().find_map(|(id, node)| node.as_ref().filter(|node| node.prop("data-probe") == Some("toggle")).map(|_| id as u32)).unwrap();
        app.tap(toggle, "click", 60.0, 311.0);
        for (frame, ms, progress) in [(1, 0, 0.0), (2, 100, 0.25), (3, 200, 0.5), (4, 400, 1.0)] {
            sample(&mut app, &mut renderer, &mut font, &mut scene, start + Duration::from_millis(ms), dpi, progress, ms, output(&root, frame, index + 1));
        }
        let ended = snapshot(&app);
        assert_eq!(ended["done"], true, "real @transitionend changes Vue state");
        assert_eq!(ended["events"].as_array().unwrap().iter().filter(|e| e["type"] == "transitionend").count(), 3);
        assert_eq!(app.css_deadline(), None);
        assert_eq!(app.timer_wait_ms(), "-1", "no hidden JavaScript animation timer");
        app.call_str("transitionCommand", r#"{"active":false}"#);
        sample(&mut app, &mut renderer, &mut font, &mut scene, start + Duration::from_millis(500), dpi, 1.0, 500, output(&root, 5, index + 1));
        sample(&mut app, &mut renderer, &mut font, &mut scene, start + Duration::from_millis(600), dpi, 0.75, 600, output(&root, 6, index + 1));
        app.call_str("transitionCommand", r#"{"active":true}"#);
        // Reverse at 25% elapsed; remaining distance is 25% of the original duration.
        let mut scratch = app.tree().clone();
        app.resolve_frame_styles(&mut scratch, ThemeKind::Light, 640.0, 360.0, dpi, &Default::default(), Default::default(), Some(start + Duration::from_millis(600)));
        sample(&mut app, &mut renderer, &mut font, &mut scene, start + Duration::from_millis(700), dpi, 1.0, 700, output(&root, 7, index + 1));
        assert!(snapshot(&app)["events"].as_array().unwrap().iter().any(|event| event["type"] == "transitioncancel"));
        assert_eq!(app.css_deadline(), None); app.unmount();
    }
    println!("css-transition: PASS Vue/QuickJS/SFC/scoped-CSS/GPU/DPI/midpoint/DOMRect/hit/events/keyframes/reverse/idle");
    Ok(())
}

fn main() {
    let token = std::env::args().nth(1).unwrap_or_default();
    let result = std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(move || run(&token)).unwrap().join();
    match result { Ok(Ok(())) => {}, Ok(Err(error)) => { eprintln!("css-transition: FAIL {error}"); std::process::exit(1); }, Err(_) => std::process::exit(1) }
}

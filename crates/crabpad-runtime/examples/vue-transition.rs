//! Offline Vue lifecycle/GPU fixture. Only allowlisted local files below target/tmp
//! are read; no URLs, sockets, external resources or dynamic commands are accepted.
use std::{path::{Component, Path, PathBuf}, time::Duration};
use cosmic_text::{FontSystem, SwashCache};
use crabpad_runtime::{render::{Renderer, Scene, SceneDraw}, vline::{Tree, VLayout, VlineApp, StyleSet,
    host::{VlineHost, FrameClock}, sheet::ThemeKind, paint::{paint, to_line_spec, PaintOp}}};
use serde_json::{json, Value};

type Frame = (Tree, VLayout);
fn plain(path: &Path) -> Result<(), String> {
    let mut current = PathBuf::new();
    for part in path.components() {
        if matches!(part, Component::ParentDir) { return Err("parent traversal is forbidden".into()); }
        current.push(part.as_os_str());
        if matches!(part, Component::Prefix(_)) { continue; }
        let metadata = std::fs::symlink_metadata(&current).map_err(|error| format!("plain path {}: {error}", current.display()))?;
        #[cfg(windows)]
        { use std::os::windows::fs::MetadataExt; if metadata.file_attributes() & 0x400 != 0 { return Err("linked path is forbidden".into()); } }
        if metadata.file_type().is_symlink() { return Err("linked path is forbidden".into()); }
    }
    Ok(())
}
fn fixture_root(token: &str) -> Result<PathBuf, String> {
    if !token.starts_with("vue-transition-e2e-") || token.len() > 96
        || !token.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-') {
        return Err("expected vue-transition-e2e directory identifier, not a path".into());
    }
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).parent().and_then(Path::parent).ok_or("workspace root missing")?;
    let base = workspace.join("target/tmp");
    plain(&base)?;
    let base = base.canonicalize().map_err(|error| error.to_string())?;
    let root = base.join(token);
    plain(&root)?;
    let root = root.canonicalize().map_err(|error| error.to_string())?;
    if !root.is_dir() || root.parent() != Some(base.as_path()) { return Err("fixture must be a direct child of target/tmp".into()); }
    Ok(root)
}
fn input(root: &Path, name: &str) -> Result<String, String> {
    if !matches!(name, "vue-transition.cjs" | "author.tbl") { return Err("unexpected fixture input".into()); }
    let file = root.join(name);
    plain(&file)?;
    if !file.is_file() || file.canonicalize().map_err(|error| error.to_string())?.parent() != Some(root) {
        return Err("fixture input outside local root".into());
    }
    String::from_utf8(crabpad_runtime::render::image::read_bounded(&file, 4 * 1024 * 1024)?).map_err(|error| error.to_string())
}
fn snapshot(app: &VlineApp) -> Value {
    serde_json::from_str(&app.call_str_ret("vueTransitionProbe")).expect("transition author snapshot")
}
fn settle(app: &mut VlineApp, font: &mut FontSystem, dpi: f32) -> Frame {
    for _ in 0..8 {
        app.pump_timers();
        let now = Some(app.host().frame_clock().now());
        let mut tree = app.tree().clone();
        if app.resolve_frame_styles(&mut tree, ThemeKind::Light, 720.0, 480.0, dpi,
            &Default::default(), Default::default(), now) > 0 { continue; }
        let layout = VLayout::build_with_font(&tree, 720.0 * dpi, 480.0 * dpi, Some(font)).expect("Vue transition layout");
        let feedback = app.frame_rects_json_at(&tree, &layout, 720.0 * dpi, 480.0 * dpi, dpi, now);
        if app.set_rects(&feedback) == 0 {
            assert_eq!(app.diag(), r#"{"error":"","warn":""}"#, "transition author callbacks remain clean");
            return (tree, layout);
        }
    }
    panic!("Vue transition callbacks did not settle: {}", app.diag());
}
fn advance(app: &mut VlineApp, font: &mut FontSystem, dpi: f32, ms: u64) -> Frame {
    let mut left = ms;
    while left > 0 {
        let step = left.min(16);
        app.host().frame_clock().advance(Duration::from_millis(step));
        settle(app, font, dpi);
        left -= step;
    }
    settle(app, font, dpi)
}
fn id(frame: &Frame, name: &str) -> u32 {
    frame.0.nodes.iter().enumerate().find_map(|(id, node)| node.as_ref()
        .filter(|node| node.prop("data-probe") == Some(name)).map(|_| id as u32))
        .unwrap_or_else(|| panic!("missing transition probe {name}"))
}
fn draw(renderer: &mut Renderer, font: &mut FontSystem, frame: &Frame) -> Vec<u8> {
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
fn save(root: &Path, case: usize, phase: usize, renderer: &mut Renderer, font: &mut FontSystem, frame: &Frame) -> Vec<u8> {
    assert!(case < 6 && phase < 14, "unexpected Vue transition frame");
    let pixels = draw(renderer, font, frame);
    let (width, height) = renderer.size();
    plain(root).unwrap();
    let file = std::fs::OpenOptions::new().write(true).create_new(true)
        .open(root.join(format!("vue-transition-{case}-{phase}.png"))).unwrap();
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgba); encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().unwrap().write_image_data(&pixels).unwrap();
    pixels
}
fn pixel(frame: &Frame, id: u32, pixels: &[u8], dpi: f32, expected: [u8; 3]) {
    let rect = frame.1.rects[&id];
    let point = frame.1.transform(id).point([rect.x + rect.w * 0.7, rect.y + rect.h * 0.7]);
    let width = (720.0 * dpi) as u32;
    assert!(point[0] >= 0.0 && point[0] < width as f32 && point[1] >= 0.0 && point[1] < 480.0 * dpi,
        "transition sample outside frame {point:?}");
    let at = ((point[1] as u32 * width + point[0] as u32) * 4) as usize;
    for channel in 0..3 { assert!((pixels[at + channel] as i32 - expected[channel] as i32).abs() <= 2,
        "transition GPU id={id} actual={:?} expected={expected:?}", &pixels[at..at + 3]); }
}
fn rect_matches(app: &VlineApp, frame: &Frame, name: &str, dpi: f32) {
    let rect = frame.1.visual_rect(id(frame, name)).unwrap();
    let snap = snapshot(app);
    let actual = &snap["rects"][name];
    for (field, expected) in [("left", rect.x / dpi), ("top", rect.y / dpi), ("width", rect.w / dpi), ("height", rect.h / dpi)] {
        assert!((actual[field].as_f64().unwrap() as f32 - expected).abs() <= 0.02,
            "TransitionGroup DOMRect {name} {field}: actual={} expected={expected}", actual[field]);
    }
}
fn run(token: &str, negative: Option<&str>) -> Result<(), String> {
    let root = fixture_root(token)?;
    let source = input(&root, "vue-transition.cjs")?;
    let author = input(&root, "author.tbl")?;
    let author = match negative {
        None => author,
        Some("--without-move-rules") => author.lines().filter(|line| !line.contains("rows-move")).collect::<Vec<_>>().join("\n"),
        Some("--without-opacity-rules") => author.lines().filter(|line| !line.contains("\topacity\t")).collect::<Vec<_>>().join("\n"),
        Some(_) => return Err("unknown transition negative control".into()),
    };
    let mut case = 0;
    for scale in [1.0, 1.5] { for dpi in [1.0, 1.5, 2.0] {
        let host = VlineHost::from_source_with_clock(&source, |_| {}, FrameClock::frozen());
        host.mount("mount", "", &json!({ "scale": scale }).to_string());
        let mut app = VlineApp::mounted(host, Tree::new());
        app.tree_mut().styles = StyleSet::new("", "", &author, "");
        let mut font = FontSystem::new();
        let mut renderer = Renderer::new_offscreen((720.0 * dpi) as u32, (480.0 * dpi) as u32);
        let frame = settle(&mut app, &mut font, dpi);
        let fade = id(&frame, "fade"); let shown = id(&frame, "show");
        let a = id(&frame, "row-a"); let b = id(&frame, "row-b");
        save(&root, case, 0, &mut renderer, &mut font, &frame);
        advance(&mut app, &mut font, dpi, 32);
        let frame = advance(&mut app, &mut font, dpi, 50);
        assert!((frame.0.get(fade).unwrap().style.opacity.unwrap_or(1.0) - 0.5).abs() < 0.0001, "Vue appear opacity midpoint");
        assert!(!snapshot(&app)["events"].as_array().unwrap().contains(&json!("entered")), "appear cannot finish at the midpoint");
        let pixels = save(&root, case, 1, &mut renderer, &mut font, &frame);
        pixel(&frame, fade, &pixels, dpi, [128, 0, 0]); pixel(&frame, shown, &pixels, dpi, [0, 128, 0]);
        let frame = advance(&mut app, &mut font, dpi, 50);
        assert!(snapshot(&app)["events"].as_array().unwrap().contains(&json!("entered")));
        save(&root, case, 2, &mut renderer, &mut font, &frame);
        let old_y = frame.1.visual_rect(a).unwrap().y;
        app.call_str("vueTransitionCommand", "reorder");
        let frame = settle(&mut app, &mut font, dpi);
        assert_eq!(id(&frame, "row-a"), a, "keyed reorder preserves the original row owner");
        assert_eq!(id(&frame, "row-b"), b);
        assert!((frame.1.visual_rect(a).unwrap().y - old_y).abs() <= 1.0, "Group inversion holds the old drawing position");
        save(&root, case, 3, &mut renderer, &mut font, &frame);
        advance(&mut app, &mut font, dpi, 12);
        let frame = advance(&mut app, &mut font, dpi, 50);
        let midpoint = (100.0 + 20.0) * dpi * scale;
        assert!((frame.1.visual_rect(a).unwrap().y - midpoint).abs() <= 1.0,
            "TransitionGroup FLIP midpoint scale={scale} dpi={dpi}: actual={:?} expected={midpoint}", frame.1.visual_rect(a));
        rect_matches(&app, &frame, "row-a", dpi);
        let rect = frame.1.rects[&a];
        let point = frame.1.transform(a).point([rect.x + rect.w * 0.7, rect.y + rect.h * 0.7]);
        assert_eq!(frame.1.hit_test(&frame.0, point[0], point[1]), Some(a), "Group hit consumes the same moving row as paint");
        let pixels = save(&root, case, 4, &mut renderer, &mut font, &frame);
        pixel(&frame, a, &pixels, dpi, [0, 0, 255]);
        let frame = advance(&mut app, &mut font, dpi, 50);
        assert!((frame.1.visual_rect(a).unwrap().y - 140.0 * dpi * scale).abs() <= 1.0);
        assert!(!frame.0.get(a).unwrap().prop("class").unwrap().contains("rows-move"), "Group move class is retired at native completion");
        assert_eq!(app.css_deadline(), None);
        save(&root, case, 5, &mut renderer, &mut font, &frame);
        app.call_str("vueTransitionCommand", "group-remove");
        settle(&mut app, &mut font, dpi); advance(&mut app, &mut font, dpi, 32);
        let frame = advance(&mut app, &mut font, dpi, 50);
        assert_eq!(id(&frame, "row-a"), a, "leaving keyed node stays alive at midpoint");
        assert!((frame.0.get(a).unwrap().style.opacity.unwrap_or(1.0) - 0.5).abs() < 0.0001, "Group leave opacity midpoint");
        let pixels = save(&root, case, 6, &mut renderer, &mut font, &frame);
        pixel(&frame, a, &pixels, dpi, [0, 0, 128]);
        let frame = advance(&mut app, &mut font, dpi, 50);
        assert!(frame.0.get(a).is_none(), "leaving node is freed only after native completion");
        save(&root, case, 7, &mut renderer, &mut font, &frame);
        app.call_str("vueTransitionCommand", "group-add");
        settle(&mut app, &mut font, dpi); advance(&mut app, &mut font, dpi, 32);
        let frame = advance(&mut app, &mut font, dpi, 50);
        let c = id(&frame, "row-c");
        assert_ne!(c, a, "new keyed child gets a new native identity");
        assert!((frame.0.get(c).unwrap().style.opacity.unwrap_or(1.0) - 0.5).abs() < 0.0001);
        let pixels = save(&root, case, 8, &mut renderer, &mut font, &frame);
        pixel(&frame, c, &pixels, dpi, [0, 102, 68]);
        let frame = advance(&mut app, &mut font, dpi, 50);
        save(&root, case, 9, &mut renderer, &mut font, &frame);
        app.call_str("vueTransitionCommand", "show-hide");
        settle(&mut app, &mut font, dpi); advance(&mut app, &mut font, dpi, 32);
        let frame = advance(&mut app, &mut font, dpi, 50);
        assert_eq!(id(&frame, "show"), shown, "v-show retains its original node during leave");
        save(&root, case, 10, &mut renderer, &mut font, &frame);
        app.call_str("vueTransitionCommand", "show-enter");
        settle(&mut app, &mut font, dpi);
        let frame = advance(&mut app, &mut font, dpi, 132);
        assert!(snapshot(&app)["events"].as_array().unwrap().contains(&json!("show-cancelled")), "v-show reentry cancels the prior leave");
        assert_eq!(id(&frame, "show"), shown);
        save(&root, case, 11, &mut renderer, &mut font, &frame);
        app.call_str("vueTransitionCommand", "leave");
        settle(&mut app, &mut font, dpi); advance(&mut app, &mut font, dpi, 32);
        let frame = advance(&mut app, &mut font, dpi, 100);
        assert!(frame.0.get(fade).is_none());
        assert!(snapshot(&app)["events"].as_array().unwrap().contains(&json!("left")));
        save(&root, case, 12, &mut renderer, &mut font, &frame);
        app.unmount(); app.sync();
        assert!(!app.frame_pending() && app.css_deadline().is_none());
        assert_eq!(app.timer_wait_ms(), "-1");
        app.host().frame_clock().advance(Duration::from_secs(1));
        assert_eq!(app.pump_timers(), 0, "unmount cannot revive deferred FLIP work");
        let frame = settle(&mut app, &mut font, dpi);
        save(&root, case, 13, &mut renderer, &mut font, &frame);
        println!("vue-transition-native: PASS case={case} scale={scale} dpi={dpi} appear/FLIP/keyed/leave/add/cancel/GPU/DOMRect/hit/cleanup");
        case += 1;
    }}
    println!("vue-transition-native: PASS cases={case}");
    Ok(())
}
fn main() {
    let mut args = std::env::args().skip(1);
    let token = args.next().expect("Vue transition token");
    let negative = args.next();
    assert!(args.next().is_none() && negative.as_deref().is_none_or(|value|
        matches!(value, "--without-move-rules" | "--without-opacity-rules")), "unexpected Vue transition arguments");
    let result = std::thread::Builder::new().stack_size(32 * 1024 * 1024)
        .spawn(move || run(&token, negative.as_deref())).unwrap().join();
    if let Err(error) = result.unwrap_or_else(|_| Err("Vue transition runtime panicked".into())) {
        eprintln!("vue-transition-native: FAIL {error}"); std::process::exit(1);
    }
}

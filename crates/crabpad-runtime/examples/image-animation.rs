use std::path::{Component, Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use cosmic_text::{FontSystem, SwashCache};
use crabpad_runtime::render::{Renderer, Scene, ImageSpec, SceneDraw, image::{ImageLoader, Roots}};
use crabpad_runtime::vline::{VlineApp, VLayout, paint::{paint, to_line_spec, PaintOp}, sheet::ThemeKind};
use serde_json::{Value, json};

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
    if !token.starts_with("animation-e2e-") || token.len() > 96
        || !token.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-') { return Err("expected animation-e2e directory identifier, not a path".into()); }
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let workspace = manifest.parent().and_then(Path::parent).ok_or("workspace root missing")?;
    let base = workspace.join("target").join("tmp");
    plain(&base)?;
    let base = base.canonicalize().map_err(|e| e.to_string())?;
    let candidate = base.join(token);
    plain(&candidate)?;
    let candidate = candidate.canonicalize().map_err(|e| e.to_string())?;
    if !candidate.is_dir() || candidate.parent() != Some(base.as_path()) { return Err("fixture must be a direct child of target/tmp".into()); }
    Ok(candidate)
}

fn output(root: &Path, name: &str) -> std::fs::File {
    assert!(matches!(name, "finite.gif" | "infinite.webp" | "frame-0.png" | "frame-50.png" | "frame-100.png"
        | "frame-150.png" | "frame-1000.png" | "hidden.png" | "resumed.png" | "offscreen-first.png"), "unexpected fixture output name");
    plain(root).expect("plain fixture root");
    std::fs::OpenOptions::new().write(true).create_new(true).open(root.join(name)).expect("new fixture output")
}

fn write_gif(directory: &Path) {
    let mut file = output(directory, "finite.gif");
    let mut encoder = gif::Encoder::new(&mut file, 2, 2, &[255, 0, 0, 0, 255, 0, 0, 0, 255]).unwrap();
    for index in 0..3 {
        let mut frame = gif::Frame::default();
        frame.width = 2; frame.height = 2; frame.delay = 5; frame.dispose = gif::DisposalMethod::Keep;
        frame.buffer = std::borrow::Cow::Owned(vec![index; 4]);
        encoder.write_frame(&frame).unwrap();
    }
}

fn chunk(bytes: &mut Vec<u8>, name: &[u8; 4], payload: &[u8]) {
    bytes.extend_from_slice(name); bytes.extend_from_slice(&(payload.len() as u32).to_le_bytes()); bytes.extend_from_slice(payload);
    if payload.len() % 2 == 1 { bytes.push(0); }
}
fn write_webp(directory: &Path) {
    use std::io::Write;
    let mut body = b"WEBP".to_vec();
    chunk(&mut body, b"VP8X", &[2, 0, 0, 0, 1, 0, 0, 1, 0, 0]);
    chunk(&mut body, b"ANIM", &[0; 6]);
    for color in [[255, 0, 0], [0, 255, 0], [0, 0, 255]] {
        let mut encoded = Vec::new();
        image_webp::WebPEncoder::new(&mut encoded).encode(&color.repeat(4), 2, 2, image_webp::ColorType::Rgb8).unwrap();
        let mut frame = vec![0, 0, 0, 0, 0, 0, 1, 0, 0, 1, 0, 0, 50, 0, 0, 2];
        frame.extend_from_slice(&encoded[12..]); chunk(&mut body, b"ANMF", &frame);
    }
    let mut bytes = b"RIFF".to_vec(); bytes.extend_from_slice(&(body.len() as u32).to_le_bytes()); bytes.extend(body);
    output(directory, "infinite.webp").write_all(&bytes).unwrap();
}

fn sample(app: &mut VlineApp, renderer: &mut Renderer, font: &mut FontSystem, scene: &mut Scene, now: Option<Instant>, file: std::fs::File) -> Vec<[u8; 4]> {
    app.sync_images();
    let mut tree = app.tree().clone();
    tree.resolve_native_styles_scaled(ThemeKind::Light, 320.0, 180.0, 1.0);
    let layout = VLayout::build_with_font(&tree, 320.0, 180.0, Some(font)).unwrap();
    let painted = paint(&tree, &layout, font);
    let order = painted.order.iter().map(|op| match *op {
        PaintOp::Quad(i) => SceneDraw::Quad(i), PaintOp::Text(i) => SceneDraw::Text(i), PaintOp::Image(i) => SceneDraw::Image(i),
        PaintOp::Shadow(i) => SceneDraw::Shadow(i), PaintOp::Clip(c) => SceneDraw::Clip(c),
        PaintOp::PushOpacity(a) => SceneDraw::PushOpacity(a), PaintOp::PopOpacity => SceneDraw::PopOpacity,
        PaintOp::PushTransform(m) => SceneDraw::PushTransform(m), PaintOp::PopTransform => SceneDraw::PopTransform,
        PaintOp::PushRoundedClip(c) => SceneDraw::PushRoundedClip(c), PaintOp::PopRoundedClip => SceneDraw::PopRoundedClip,
    }).collect::<Vec<_>>();
    let rects = painted.images.iter().map(|image| image.rect).collect::<Vec<_>>();
    let visible = crabpad_runtime::render::image_visibility(&order, &rects, (320, 180)).unwrap();
    let sources = painted.images.iter().zip(visible).map(|(image, visible)| if visible { image.src.as_str() } else { "" }).collect::<Vec<_>>();
    let frames = tree.images.present_at(&sources, now);
    let images = painted.images.iter().zip(&frames).map(|(image, frame)| ImageSpec { key: &frame.key, rect: image.rect, alpha: image.alpha, asset: frame.asset.as_deref() }).collect::<Vec<_>>();
    scene.set_background(&painted.quads); scene.set_shadows(&painted.shadows);
    let lines = painted.texts.iter().map(to_line_spec).collect::<Vec<_>>();
    scene.set_lines(&renderer.queue, font, &mut SwashCache::new(), &mut renderer.atlas, &lines);
    scene.set_images(&renderer.queue, &mut renderer.images, &images);
    renderer.upload(scene); renderer.set_draw_order(order);
    renderer.ensure_offscreen(); renderer.draw(renderer.offscreen_view()); renderer.poll_wait();
    let (w, h, pixels) = renderer.read_offscreen();
    let mut encoder = png::Encoder::new(file, w, h);
    encoder.set_color(png::ColorType::Rgba); encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().unwrap().write_image_data(&pixels).unwrap();
    [64, 224].iter().map(|x| { let at = ((80 * w + x) * 4) as usize; pixels[at..at + 4].try_into().unwrap() }).collect()
}

fn snapshot(app: &VlineApp) -> Value { serde_json::from_str(&app.call_str_ret("animationProbe")).unwrap() }

fn run(token: &str) -> Result<(), String> {
    let directory = fixture_root(token)?;
    let bundle = directory.join("images.cjs");
    plain(&bundle)?;
    if !bundle.is_file() || bundle.canonicalize().map_err(|e| e.to_string())?.parent() != Some(directory.as_path()) { return Err("bundle must stay inside fixture root".into()); }
    let source = crabpad_runtime::render::image::read_bounded(&bundle, 4 * 1024 * 1024)?;
    let source = String::from_utf8(source).map_err(|e| e.to_string())?;
    write_gif(&directory); write_webp(&directory);
    let mut app = VlineApp::from_source(&source, None, None);
    app.tree().images.set_roots(Roots { data_root: Some(directory.clone()), exe_dir: Some(directory.clone()) });
    app.tree_mut().resolve_native_styles(ThemeKind::Light, 320.0, 180.0);
    let context = app.tree().images.clone();
    let (send, receive) = mpsc::channel();
    let loader = ImageLoader::spawn_scoped(context.clone(), move || { send.send(()).unwrap(); });
    let requests = context.take_requests();
    assert_eq!(requests.len(), 2);
    loader.submit_requests(&requests);
    for _ in &requests { receive.recv_timeout(Duration::from_secs(5)).unwrap(); }
    app.sync_images();
    assert_eq!(snapshot(&app)["loads"], json!([1, 1]));
    assert_eq!(snapshot(&app)["sizes"], json!(["2x2", "2x2"]));
    let mut renderer = Renderer::new_offscreen(320, 180);
    let mut font = FontSystem::new();
    let mut scene = Scene::new(&mut font);
    let start = Instant::now();
    let colors = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]];
    for (ms, indices) in [(0, [0, 0]), (50, [1, 1]), (100, [2, 2]), (150, [2, 0]), (1000, [2, 2])] {
        let actual = sample(&mut app, &mut renderer, &mut font, &mut scene, Some(start + Duration::from_millis(ms)), output(&directory, &format!("frame-{ms}.png")));
        assert_eq!(actual, indices.map(|index| colors[index]), "GPU animation elapsed={ms}");
        assert_eq!(snapshot(&app)["loads"], json!([1, 1]), "frame advance is not another load event");
    }
    app.call_str("animationCommand", r#"{"visible":false}"#);
    sample(&mut app, &mut renderer, &mut font, &mut scene, Some(start + Duration::from_millis(1010)), output(&directory, "hidden.png"));
    assert_eq!(context.animation_deadline(), None);
    app.call_str("animationCommand", r#"{"visible":true}"#);
    let resumed = sample(&mut app, &mut renderer, &mut font, &mut scene, Some(start + Duration::from_millis(5000)), output(&directory, "resumed.png"));
    assert_eq!(resumed, [colors[2], colors[2]]);
    assert_eq!(snapshot(&app)["loads"], json!([2, 2]), "new img elements each receive one cached load");
    let frozen = sample(&mut app, &mut renderer, &mut font, &mut scene, None, output(&directory, "offscreen-first.png"));
    assert_eq!(frozen, [colors[0], colors[0]]);
    app.unmount();
    drop(loader);
    println!("image-animation: PASS Vue/QuickJS/worker/GIF/WebP/GPU/timeline/finite/hidden/load-once");
    Ok(())
}

fn main() {
    let token = std::env::args().nth(1).unwrap_or_default();
    let result = std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(move || run(&token)).unwrap().join();
    match result { Ok(Ok(())) => {}, Ok(Err(error)) => { eprintln!("image-animation: FAIL {error}"); std::process::exit(1); }, Err(_) => std::process::exit(1) }
}

use crabpad_runtime::render::image::ImageLoader;
use crabpad_runtime::vline::{VlineApp, sheet::ThemeKind};
use serde_json::{Value, json};

fn snapshot(app: &VlineApp) -> Value {
    serde_json::from_str(&app.call_str_ret("imageProbe")).unwrap()
}

fn command(app: &mut VlineApp, op: &str, value: &str) {
    app.call_str("imageCommand", &json!({ "op": op, "value": value }).to_string());
}

fn register(app: &mut VlineApp) {
    let mut tree = app.tree().clone();
    tree.resolve_native_styles_scaled(ThemeKind::Light, 200.0, 150.0, 2.0);
    app.sync_images();
}

fn load(app: &mut VlineApp, worker: &ImageLoader, receive: &std::sync::mpsc::Receiver<()>) {
    register(app);
    let requests = app.tree().images.take_requests();
    worker.submit_requests(&requests);
    for _ in &requests {
        receive.recv_timeout(std::time::Duration::from_secs(5)).expect("image worker wake");
    }
    app.sync_images();
}

fn run(bundle: &std::path::Path) {
    let mut app = VlineApp::new(bundle);
    let context = app.tree().images.clone();
    let (send, receive) = std::sync::mpsc::channel();
    let worker = ImageLoader::spawn_scoped(context.clone(), move || { let _ = send.send(()); });
    let initial = snapshot(&app);
    assert_eq!(initial["complete"], false);
    assert_eq!(initial["width"], 0);
    load(&mut app, &worker, &receive);
    let ready = snapshot(&app);
    assert_eq!(ready["events"].as_array().unwrap().len(), 1);
    assert_eq!(json!([ready["events"][0]["type"], ready["complete"], ready["width"], ready["height"]]), json!(["load", true, 12, 8]));
    assert_eq!(ready["events"][0]["bubbles"], false);
    assert_eq!(ready["events"][0]["cancelable"], false);
    assert_eq!(app.tree().nodes.iter().flatten().find(|node| node.tag == "output").unwrap().text, "load");
    for _ in 0..3 { app.sync(); register(&mut app); }
    assert_eq!(snapshot(&app)["events"], ready["events"], "redraws do not repeat terminal image events");

    command(&mut app, "source", "invalid");
    load(&mut app, &worker, &receive);
    let failed = snapshot(&app);
    assert_eq!(json!([failed["events"][1]["type"], failed["complete"], failed["width"]]), json!(["error", true, 0]));
    let diagnostic: Value = serde_json::from_str(&app.diag()).unwrap();
    assert!(diagnostic["warn"].as_str().unwrap().contains("SVG"), "unsupported image reason must be visible to diagnostics");

    command(&mut app, "source", "second");
    register(&mut app);
    let old = context.take_requests().pop().unwrap();
    let before_hide = snapshot(&app)["events"].as_array().unwrap().len();
    command(&mut app, "hide", "");
    worker.submit_requests(&[old]);
    receive.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    app.sync_images();
    assert_eq!(snapshot(&app)["events"].as_array().unwrap().len(), before_hide);
    command(&mut app, "show", "");
    load(&mut app, &worker, &receive);
    let shown = snapshot(&app);
    assert_eq!(shown["width"], 24);
    assert_eq!(shown["events"].as_array().unwrap().len(), before_hide + 1);

    let count = shown["events"].as_array().unwrap().len();
    context.invalidate();
    load(&mut app, &worker, &receive);
    assert_eq!(snapshot(&app)["events"].as_array().unwrap().len(), count + 1, "new generation of same source emits one new load");
    command(&mut app, "fallback", "");
    load(&mut app, &worker, &receive);
    load(&mut app, &worker, &receive);
    let fallback = snapshot(&app);
    assert_eq!(fallback["events"].as_array().unwrap().len(), count + 3);
    assert_eq!(fallback["width"], 24);
    assert_eq!(fallback["complete"], true);
    assert_eq!(serde_json::from_str::<Value>(&app.diag()).unwrap()["error"], "");
    // Both pair sources must already be ready; otherwise a cached second image
    // legitimately finishes before the first image's worker request.
    let first_source = initial["source"].as_str().unwrap();
    context.note(first_source);
    let warm = context.take_requests();
    worker.submit_requests(&warm);
    for _ in &warm { receive.recv_timeout(std::time::Duration::from_secs(5)).unwrap(); }
    assert!(context.asset(first_source).is_some());
    assert!(context.asset(fallback["source"].as_str().unwrap()).is_some());
    command(&mut app, "pair", "");
    load(&mut app, &worker, &receive);
    app.sync();
    assert_eq!(snapshot(&app)["pairEvents"], json!(["first"]), "Vue removal from the first load callback must retire the second pending target before its event");
    app.unmount();
    app.sync_images();
    assert_eq!(snapshot(&app)["events"], fallback["events"], "unmount cannot revive image handlers");
    drop(worker);
    println!("image-events: PASS QuickJS/Vue/worker/load/error/metadata/generation/unmount/fallback");
}

fn main() {
    let bundle = std::path::PathBuf::from(std::env::args().nth(1).expect("bundle path"));
    std::thread::Builder::new().stack_size(32 * 1024 * 1024)
        .spawn(move || run(&bundle)).unwrap().join().unwrap();
}

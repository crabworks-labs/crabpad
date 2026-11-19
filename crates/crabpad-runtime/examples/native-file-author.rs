use crabpad_runtime::input::file_drop::{FileWorker, FileEvent, FileRequest};
use crabpad_runtime::vline::{VlineApp, paint, VLayout, sheet::ThemeKind};
use std::path::Path;
use std::time::Duration;

fn take_requests(app: &mut VlineApp) -> Vec<FileRequest> {
    let root = app.tree().root.unwrap();
    let Some(raw) = app.tree().get(root).unwrap().prop("__fileRequest").map(str::to_string) else { return Vec::new(); };
    app.tree_mut().apply(&crabpad_runtime::vline::tree::Op::PatchProp { id: root, key: "__fileRequest".into(), value: None });
    let value: serde_json::Value = serde_json::from_str(&raw).unwrap();
    let batch = if let serde_json::Value::Array(values) = value { values } else { vec![value] };
    batch.into_iter().map(|value| FileRequest::parse(&value.to_string()).unwrap()).collect()
}

fn run() {
    // No CLI path or URL inputs: this probe reads only its dedicated local fixture.
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
    let root = workspace.join("target/tmp/native-file-author-fixture");
    let package = crabpad_runtime::package::PackageSnapshot::load(&root).unwrap();
    assert!(package.files.contains_key("fixtures/drop.txt"), "fixture must be in the verified package snapshot");
    let mut app = VlineApp::from_source(&package.bundle, None, None);
    app.tree_mut().styles = crabpad_runtime::vline::StyleSet::new("", &package.component_styles, &package.author_styles, "");
    let zone = app.tree().nodes.iter().enumerate().find_map(|(id, node)| node.as_ref()
        .filter(|node| node.prop("data-test") == Some("drop-zone")).map(|_| id as u32)).expect("actual author drop zone");
    let mut font = cosmic_text::FontSystem::new();
    package.load_fonts(&mut font).unwrap();
    let mut tree = app.tree().clone();
    tree.resolve_native_styles(ThemeKind::Light, 480.0, 240.0);
    let layout = VLayout::build_with_font(&tree, 480.0, 240.0, Some(&mut font)).unwrap();
    let selected = paint::static_text_geometry(&tree, &layout, zone, &mut font).unwrap().text().to_string();
    app.call_str_ret_arg("input", &serde_json::json!({ "id": zone, "type": "documentselection", "text": selected,
        "selectionStart": 0, "selectionEnd": selected.encode_utf16().count(), "selectionDirection": "forward" }).to_string());
    let probe: serde_json::Value = serde_json::from_str(&app.call_str_ret_arg("probe", "")).unwrap();
    assert_eq!(probe["selection"], "Author drop zone");
    assert_eq!(app.call_str_ret_arg("input", &serde_json::json!({ "id": zone, "type": "dragover", "files": [],
        "clientX": 16, "clientY": 20 }).to_string()), "1", "author dragover.prevent authorizes admission");
    let (send, receive) = std::sync::mpsc::channel();
    let worker = FileWorker::spawn(move |event| { send.send(event).unwrap(); });
    worker.admit(zone, vec![root.join("fixtures/drop.txt")]).unwrap();
    let FileEvent::Admitted { generation, target, files } = receive.recv_timeout(Duration::from_secs(5)).unwrap()
        else { panic!("expected admission") };
    assert_eq!(generation, worker.generation());
    assert_eq!(target, zone);
    let files = files.unwrap();
    assert!(!serde_json::to_string(&files).unwrap().contains("\"path\""));
    app.call_str_ret_arg("input", &serde_json::json!({ "id": target, "type": "drop", "files": files,
        "clientX": 16, "clientY": 20 }).to_string());
    let requests = take_requests(&mut app);
    assert_eq!(requests.len(), 2, "concurrent awaits survive one native prop");
    assert_eq!(requests.iter().map(|request| request.mode.as_str()).collect::<Vec<_>>(), ["text", "bytes"]);
    for request in requests { worker.request(request).unwrap(); }
    for _ in 0..2 {
        let FileEvent::Reply { generation, reply } = receive.recv_timeout(Duration::from_secs(5)).unwrap()
            else { panic!("expected file reply") };
        assert_eq!(generation, worker.generation());
        app.call_str_ret_arg("fileResult", &reply.json().to_string());
    }
    let probe: serde_json::Value = serde_json::from_str(&app.call_str_ret_arg("probe", "")).unwrap();
    assert_eq!(probe["text"], "Hi 会议");
    assert_eq!(probe["bytes"], 9);
    assert_eq!(probe["names"], serde_json::json!(["drop.txt"]));
    assert_eq!(probe["path"], false);
    assert_eq!(probe["errors"], serde_json::json!([]));
    assert!(app.tree().nodes.iter().flatten().any(|node| node.text.contains("Hi 会议")), "reactive result reaches the native tree");
    assert_eq!(serde_json::from_str::<serde_json::Value>(&app.diag()).unwrap()["error"], "");
    app.unmount();
    worker.reset().unwrap();
    assert_eq!(app.call_str_ret_arg("selectionAfter", ""), "");
    println!("native-file-author: PASS QuickJS/Vue/scoped-CSS/selection/dragover/drop/two-reads/snapshot/unmount");
}

fn main() {
    std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(run).unwrap().join().unwrap();
}

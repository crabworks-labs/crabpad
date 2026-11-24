use crabpad_runtime::vline::VlineApp;
use serde_json::Value;

fn snapshot(app: &mut VlineApp) -> Value {
    serde_json::from_str(&app.call_str_ret_arg("eventProbe", "")).unwrap()
}

fn run(bundle: &std::path::Path) {
    let mut app = VlineApp::new(bundle);
    let input = app.tree().nodes.iter().enumerate().find_map(|(id, node)| node.as_ref().filter(|node| node.tag == "input").map(|_| id as u32)).unwrap();
    let button = app.tree().nodes.iter().enumerate().find_map(|(id, node)| node.as_ref().filter(|node| node.tag == "button").map(|_| id as u32)).unwrap();
    let initial = snapshot(&mut app);
    assert_eq!(initial["text"], "initial");
    assert_eq!(initial["rootTag"], "section", "mounted ref: {initial}");
    assert_eq!(initial["rootProxy"], false, "DOM refs must preserve node identity: {initial}");
    assert!(initial["windowKeys"].as_u64().unwrap_or(0) > 0, "delegated registration: {initial}");
    let prevented = app.call_str_ret_arg("input", &serde_json::json!({ "id": input, "type": "keydown", "key": "a" }).to_string());
    assert_eq!(prevented, "0");
    assert_eq!(snapshot(&mut app)["events"], serde_json::json!([
        "capture:a:1:input:section", "child:a:2:input:input", "parent:a:3:input:section",
        "document:a:3:input:document", "delegate:a:3:input:section",
    ]));
    let prevented = app.call_str_ret_arg("input", &serde_json::json!({ "id": input, "type": "keydown", "key": "b", "ctrl": true }).to_string());
    assert_eq!(prevented, "1");
    assert_eq!(snapshot(&mut app)["events"], serde_json::json!(["capture:b:1:input:section", "child:b:2:input:input"]));
    app.tap(button, "click", 10.0, 10.0);
    app.tap(button, "click", 10.0, 10.0);
    assert_eq!(snapshot(&mut app)["count"], 1);
    app.call_str_ret_arg("input", &serde_json::json!({ "id": input, "type": "compositionstart", "composing": true }).to_string());
    app.call_str_ret_arg("input", &serde_json::json!({ "id": input, "type": "input", "text": "pending", "composing": true }).to_string());
    assert_eq!(snapshot(&mut app)["text"], "initial", "v-model must ignore composing input");
    app.call_str_ret_arg("input", &serde_json::json!({ "id": input, "type": "compositionend", "text": "confirmed", "composing": false }).to_string());
    app.call_str_ret_arg("input", &serde_json::json!({ "id": input, "type": "input", "text": "confirmed", "composing": false }).to_string());
    assert_eq!(snapshot(&mut app)["text"], "confirmed");
    let diag: Value = serde_json::from_str(&app.diag()).unwrap();
    assert_eq!(diag["error"], "", "{diag}");
    app.unmount();
    app.call_str_ret_arg("eventAfterUnmount", &input.to_string());
    assert_eq!(snapshot(&mut app)["events"], serde_json::json!([]), "window/document listeners must be removed on unmount");
    println!("native-events: PASS QuickJS/Vue/capture/bubble/once/evtd/IME-model/unmount");
}

fn main() {
    let bundle = std::path::PathBuf::from(std::env::args().nth(1).expect("bundle path"));
    std::thread::Builder::new().stack_size(32 * 1024 * 1024)
        .spawn(move || run(&bundle)).unwrap().join().unwrap();
}

use super::*;

const CHROME: &str = r#"globalThis.acts=[];globalThis.state={};globalThis.VLINE={
    mount(){return ''},take(){return ''},
    enqueue(raw){globalThis.acts.push(JSON.parse(raw))},
    drainActs(){const out=JSON.stringify(globalThis.acts);globalThis.acts=[];return out},
    setProps(raw){globalThis.state=JSON.parse(raw)},
    currentState(){return JSON.stringify(globalThis.state)},
    diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}
}"#;

fn shell() -> Box<AppShell> {
    let mut app = AppShell::new(None).with_store(AppStore::in_memory());
    app.chrome = Some(VlineApp::from_source(CHROME, None, None));
    app.new_tab();
    app
}

fn queue(app: &mut AppShell, handle: u32) {
    let payload = json!({"handle": handle});
    let act = json!({"name": "tab.switch", "arg": payload.to_string()});
    app.chrome.as_mut().unwrap().call_str("enqueue", &act.to_string());
}

fn state(app: &mut AppShell) -> serde_json::Value {
    serde_json::from_str(&app.chrome.as_mut().unwrap().call_str_ret("currentState")).unwrap()
}

#[test]
fn app_full_model_handle_selects_the_matching_rust_surface_and_publishes_native_revision() {
    let mut app = shell();
    let first = std::path::PathBuf::from(r"C:\first\note.md");
    app.tabs[app.active].path = Some(first.clone());
    app.tabs[app.active].surface.replace_all("# first");
    app.register_tab_rope(app.active);
    app.new_tab();
    let second = std::path::PathBuf::from(r"C:\second\note.md");
    app.tabs[app.active].path = Some(second);
    app.tabs[app.active].surface.replace_all("# second");
    app.register_tab_rope(app.active);
    let path = first.to_string_lossy().into_owned();
    let handle = app.chrome.as_ref().unwrap().kernel().borrow_mut()
        .create_for("stale model text", "markdown", &format!("file:///{path}"));
    queue(&mut app, handle);

    app.drain_acts();

    assert_eq!(app.tabs[app.active].path.as_deref(), Some(first.as_path()),
        "the frontend sends its kernel handle; Rust must activate the surface bound to that same rope");
    assert_eq!(state(&mut app)["nativeEdit"], json!({"handle": handle, "revision": 0}),
        "binding an existing model publishes its current baseline without inventing an edit");

    app.tabs[app.active].surface.insert_at_caret("!");
    app.push_state();
    assert_eq!(state(&mut app)["nativeEdit"], json!({"handle": handle, "revision": 1}),
        "native edits publish a monotonic per-surface revision for the active model");

    let kernel = app.chrome.as_ref().unwrap().kernel();
    kernel.borrow_mut().set_value(handle, "# from model");
    app.push_state();
    assert_eq!(state(&mut app)["nativeEdit"]["revision"], 1,
        "a model-originated write shares the rope but does not get echoed as a native edit");

}

#[test]
fn app_full_unsaved_model_is_bound_to_the_rust_surface_before_native_input() {
    let mut app = shell();
    let handle = app.chrome.as_ref().unwrap().kernel().borrow_mut()
        .create("unsaved markdown", "markdown");
    queue(&mut app, handle);

    app.drain_acts();
    app.tabs[app.active].surface.insert_at_caret("!");
    app.push_state();

    assert_eq!(app.chrome.as_ref().unwrap().kernel().borrow().get_value(handle),
        "!unsaved markdown", "a pathless tab still has one shared Rust/JS document rope");
    assert_eq!(state(&mut app)["nativeEdit"], json!({"handle": handle, "revision": 1}));
}

#[test]
fn failed_open_path_preserves_the_active_model_binding() {
    let mut app = shell();
    let handle = app.chrome.as_ref().unwrap().kernel().borrow_mut()
        .create("still active", "markdown");
    queue(&mut app, handle);
    app.drain_acts();

    let missing = std::env::temp_dir().join(format!("crabpad-missing-open-{}", std::process::id()));
    assert!(app.open_path(&missing).is_err());
    assert_eq!(app.active_model_handle, Some(handle),
        "a failed open must leave the current model bound to its still-active Rust surface");

    app.tabs[app.active].surface.insert_at_caret("!");
    app.push_state();
    let kernel = app.chrome.as_ref().unwrap().kernel();
    assert_eq!(kernel.borrow().get_value(handle), "!still active");
    assert_eq!(state(&mut app)["nativeEdit"], json!({"handle": handle, "revision": 1}));
}



#[test]
fn reopening_a_clean_path_as_large_keeps_the_model_bound_to_the_windowed_surface() {
    use std::io::{Seek, SeekFrom, Write};

    let temp = std::env::var_os("CRABPAD_TEST_TMP")
        .or_else(|| std::env::var_os("CARGO_TARGET_TMPDIR"))
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
            let project = manifest.ancestors().nth(3).expect("workspace root");
            let target = std::env::var_os("CARGO_TARGET_DIR")
                .map(std::path::PathBuf::from)
                .map(|path| if path.is_absolute() { path } else { project.join(path) })
                .unwrap_or_else(|| project.join("target"));
            target.join("tmp")
        });
    let path = temp.join(format!("native-model-large-reopen-{}.txt", std::process::id()));
    std::fs::write(&path, "old small document").unwrap();
    let mut app = shell();
    app.open_path(&path).unwrap();
    let uri = path.to_string_lossy();
    let handle = app.chrome.as_ref().unwrap().kernel().borrow_mut()
        .create_for("stale model text", "plaintext", &uri);
    queue(&mut app, handle);
    app.drain_acts();
    let original_doc = app.chrome.as_ref().unwrap().kernel().borrow().shared_doc(handle).unwrap();

    let mut file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.seek(SeekFrom::Start(0)).unwrap();
    let contents = (0..crate::surface::LARGE_WINDOW)
        .map(|line| match line {
            0 => "new first line".to_string(),
            1 => "second line".to_string(),
            _ => format!("line {line}"),
        })
        .collect::<Vec<_>>()
        .join("\n") + "\n";
    file.write_all(contents.as_bytes()).unwrap();
    file.set_len(crate::appio::MAX_OPEN_BYTES + 1).unwrap();
    app.open_path(&path).unwrap();

    assert!(app.tabs[app.active].large_total_lines.is_some());
    assert!(std::rc::Rc::ptr_eq(&original_doc, &app.tabs[app.active].surface.doc_handle()));
    let reopened_text = app.chrome.as_ref().unwrap().kernel().borrow().get_value(handle);
    assert!(reopened_text.starts_with("new first line\nsecond line\n"));
    assert_eq!(app.tabs[app.active].surface.text(), reopened_text,
        "native window and frontend model must expose the same shared rope");
    assert!(app.file_opened_message().unwrap().contains("\"t\":\"fileLarge\""));
    drop(file);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn reopening_a_clean_path_updates_the_existing_shared_model() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let expected = std::fs::read_to_string(&path).unwrap();
    let mut app = shell();
    app.open_path(&path).unwrap();
    let uri = path.to_string_lossy();
    let handle = app.chrome.as_ref().unwrap().kernel().borrow_mut()
        .create_for("stale model text", "toml", &uri);
    queue(&mut app, handle);
    app.drain_acts();
    let original_doc = app.chrome.as_ref().unwrap().kernel().borrow().shared_doc(handle).unwrap();
    app.tabs[app.active].surface.replace_all("stale model text");
    app.tabs[app.active].dirty = false;

    app.open_path(&path).unwrap();

    let reopened_doc = app.tabs[app.active].surface.doc_handle();
    assert!(std::rc::Rc::ptr_eq(&original_doc, &reopened_doc),
        "reopening a clean path must retain the rope already owned by its frontend model");
    assert_eq!(app.chrome.as_ref().unwrap().kernel().borrow().get_value(handle), expected);
    assert_eq!(app.active_model_handle, Some(handle));
}

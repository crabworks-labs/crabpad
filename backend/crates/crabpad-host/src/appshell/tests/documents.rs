use super::*;

#[test]
fn open_save_encoding_roundtrip() {
    let dir = std::env::temp_dir().join(format!("crabpad-app-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let gbk_path = dir.join("gbk.txt");
    let utf8_path = dir.join("utf8.md");
    std::fs::write(&gbk_path, appio::save_encode("中文内容
第二行", "GBK")).unwrap();
    std::fs::write(&utf8_path, "# 标题

正文 UTF-8".as_bytes()).unwrap();

    let mut app = AppShell::new(None);
    app.open_path(&gbk_path).expect("open gbk");
    assert_eq!(app.tabs.len(), 1);
    assert_eq!(app.tabs[0].encoding, "GBK");
    assert_eq!(app.tabs[0].title(), "gbk.txt");
    assert_eq!(app.tabs[0].ext(), "txt");
    assert!(!app.tabs[0].dirty);
    assert_eq!(app.tabs[0].surface.text(), "中文内容
第二行");
    assert_eq!(app.active, 0);

    app.open_path(&utf8_path).expect("open utf8");
    assert_eq!(app.tabs.len(), 2);
    assert_eq!(app.active, 1);
    assert_eq!(app.tabs[1].encoding, "UTF-8");

    app.open_path(&utf8_path).expect("reopen utf8");
    assert_eq!(app.tabs.len(), 2);
    app.tabs[0].surface.replace_selection("追加");
    app.tabs[0].dirty = true;
    app.active = 0;
    app.save_active().expect("save");
    let (text, enc) = appio::detect_and_decode(&std::fs::read(&gbk_path).unwrap());
    assert_eq!(enc, "GBK");
    assert!(text.contains("追加"), "text={text}");
    assert!(!app.tabs[0].dirty);

    let id_gbk = app.tabs.iter().find(|t| t.path == Some(gbk_path.clone())).map(|t| t.id).unwrap();
    let id_utf8 = app.tabs.iter().find(|t| t.path == Some(utf8_path.clone())).map(|t| t.id).unwrap();
    app.close_tab(id_utf8);
    app.close_tab(id_gbk);
    assert_eq!(app.tabs.len(), 1);
    assert_eq!(app.tabs[0].title(), "未命名");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn editor_action_transforms_case_and_keeps_selection() {
    let mut app = AppShell::new(None);
    app.new_tab();
    let idx = app.active;
    app.tabs[idx].surface.replace_selection("hello World");
    app.tabs[idx].surface.select(Pos { line: 1, col: 1 }, Pos { line: 1, col: 12 });

    assert!(app.run_editor_action("editor.action.transformToUppercase"));
    assert_eq!(app.tabs[idx].surface.text(), "HELLO WORLD");
    assert!(app.tabs[idx].dirty);
    assert_eq!(app.tabs[idx].surface.selection_text(), "HELLO WORLD",
        "选区必须覆盖替换后的文本，否则第二次点击菜单就对不上了");
    assert!(app.run_editor_action("editor.action.transformToLowercase"));
    assert_eq!(app.tabs[idx].surface.text(), "hello world");
    assert_eq!(app.tabs[idx].surface.selection_text(), "hello world");
    assert!(app.run_editor_action("editor.action.transformToTitlecase"));
    assert_eq!(app.tabs[idx].surface.text(), "Hello World");

    app.tabs[idx].surface.select(Pos { line: 1, col: 1 }, Pos { line: 1, col: 1 });
    assert!(!app.run_editor_action("editor.action.transformToUppercase"));
    assert_eq!(app.tabs[idx].surface.text(), "Hello World");
    assert!(!app.run_editor_action("editor.action.unknown"));
    assert_eq!(AppShell::titlecase_text("o'neil mc-donald"), "O'Neil Mc-Donald");
}

#[test]
fn editor_action_select_all_does_not_require_a_selection() {
    let mut app = AppShell::new(None).with_store(AppStore::in_memory());
    app.new_tab();
    let text = "中文😀 first\n第二行 abc\n末行";
    app.tabs[app.active].surface.replace_all(text);
    assert!(app.run_editor_action("editor.action.selectAll"));
    assert_eq!(app.tabs[app.active].surface.selection_text(), text);
    assert!(!app.tabs[app.active].dirty, "selecting text must not modify the document");
    assert!(!app.run_editor_action("editor.action.selectAll"), "the same full selection stays idle");
}

#[test]
fn editor_action_clipboard_uses_the_native_selection_and_injected_io() {
    let mut app = AppShell::new(None).with_store(AppStore::in_memory());
    app.new_tab();
    app.tabs[app.active].surface.replace_all("first\n第二行 abc");
    app.tabs[app.active].surface.select(Pos { line: 2, col: 1 }, Pos { line: 2, col: 4 });
    let mut copied = String::new();
    assert!(app.run_editor_action_with_clipboard("editor.action.clipboardCopyAction",
        || panic!("copy must not read the clipboard"), |text| { copied = text.into(); true }));
    assert_eq!(copied, "第二行");
    assert_eq!(app.tabs[app.active].surface.text(), "first\n第二行 abc");
    assert!(!app.tabs[app.active].dirty);
    assert!(app.run_editor_action_with_clipboard("editor.action.clipboardCutAction",
        || panic!("cut must not read the clipboard"), |text| { copied = text.into(); true }));
    assert_eq!(copied, "第二行");
    assert_eq!(app.tabs[app.active].surface.text(), "first\n abc");
    assert!(app.tabs[app.active].dirty);
    assert!(app.run_editor_action_with_clipboard("editor.action.clipboardPasteAction",
        || Some("粘贴😀".into()), |_| panic!("paste must not write the clipboard")));
    assert_eq!(app.tabs[app.active].surface.text(), "first\n粘贴😀 abc");
}

#[test]
fn editor_action_failed_clipboard_write_keeps_the_selected_text() {
    let mut app = AppShell::new(None).with_store(AppStore::in_memory());
    app.new_tab();
    app.tabs[app.active].surface.replace_all("中文");
    app.tabs[app.active].surface.select(Pos { line: 1, col: 1 }, Pos { line: 1, col: 3 });
    assert!(!app.run_editor_action_with_clipboard("editor.action.clipboardCutAction",
        || panic!("cut must not read the clipboard"), |_| false));
    assert_eq!(app.tabs[app.active].surface.text(), "中文");
    assert_eq!(app.tabs[app.active].surface.selection_text(), "中文");
    assert!(!app.tabs[app.active].dirty);
    app.tabs[app.active].large_total_lines = Some(10000);
    assert!(!app.run_editor_action_with_clipboard("editor.action.clipboardPasteAction",
        || panic!("read-only tab must not read the clipboard"), |_| panic!("read-only tab must not write the clipboard")));
    assert_eq!(app.tabs[app.active].surface.text(), "中文");
}

#[test]
fn bridge_file_open_with_path_opens_tab_and_reports_file_opened() {
    let dir = std::env::temp_dir().join(format!("crabpad-br-open-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("hello.txt");
    std::fs::write(&p, "桥通道内容").unwrap();

    let mut app = AppShell::new(None);
    let raw = serde_json::json!({ "t": "fileOpen", "path": p.to_string_lossy() }).to_string();
    let r = bridge_cmd(&mut app, &raw).expect("A.16：成功打开必须回 fileOpened");
    assert_eq!(app.tabs.len(), 1);
    assert_eq!(app.tabs[0].title(), "hello.txt");
    assert_eq!(app.tabs[0].surface.text(), "桥通道内容");
    assert!(!app.tabs[0].dirty);
    let v: serde_json::Value = serde_json::from_str(&r).unwrap();
    assert_eq!(v["t"], "fileOpened");
    assert_eq!(v["path"], p.to_string_lossy().as_ref());
    assert_eq!(v["text"], "桥通道内容", "文本取宿主 EditorSurface 权威副本");
    assert_eq!(v["encoding"], "UTF-8");
    assert_eq!(v["format"], "纯文本", "老 lang.rs 五值口径：.txt → 纯文本");
    assert_eq!(v["bom"], false);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn file_opened_message_carries_host_text_and_format() {
    let dir = std::env::temp_dir().join(format!("crabpad-fom-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("doc.md");
    std::fs::write(&p, "# 标题\n正文").unwrap();

    let mut app = AppShell::new(None);
    assert!(app.file_opened_message().is_none(), "空白标签无路径 → 不发");
    app.open_path(&p).unwrap();
    let v: serde_json::Value = serde_json::from_str(&app.file_opened_message().unwrap()).unwrap();
    assert_eq!(v["t"], "fileOpened");
    assert_eq!(v["format"], "Markdown");
    assert_eq!(v["text"], "# 标题\n正文");

    app.tabs[app.active].surface.select(Pos { line: 1, col: 1 }, Pos { line: 1, col: 1 });
    app.tabs[app.active].surface.replace_selection("插入");
    let v2: serde_json::Value = serde_json::from_str(&app.file_opened_message().unwrap()).unwrap();
    assert!(v2["text"].as_str().unwrap().contains("插入"), "v2={v2}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn bridge_file_save_prefers_host_surface_over_stale_frontend_text() {
    let dir = std::env::temp_dir().join(format!("crabpad-save-auth-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("auth.txt");
    std::fs::write(&p, "原始").unwrap();

    let mut app = AppShell::new(None);
    app.open_path(&p).unwrap();
    app.tabs[app.active].surface.select(Pos { line: 1, col: 1 }, Pos { line: 1, col: 1 });
    app.tabs[app.active].surface.replace_selection("新输入");
    assert_eq!(app.tabs[app.active].surface.text(), "新输入原始");
    let raw = serde_json::json!({
        "t": "fileSave", "path": p.to_string_lossy(), "text": "原始", "encoding": "UTF-8", "bom": false,
    }).to_string();
    let r = bridge_cmd(&mut app, &raw).expect("应回 fileSaved");
    assert!(r.contains("fileSaved"), "r={r}");
    let on_disk = std::fs::read_to_string(&p).unwrap();
    assert_eq!(on_disk, "新输入原始", "落盘必须是宿主权威文本，不能被陈旧副本覆盖");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn bridge_file_open_missing_reports_error() {
    let mut app = AppShell::new(None);
    let before = app.tabs.len();
    let r = bridge_cmd(&mut app, r#"{"t":"fileOpen","path":"C:\\__crabpad_no_such_file__.txt"}"#)
        .expect("应回 fileIOError");
    assert!(r.contains("fileIOError"), "r={r}");
    assert!(r.contains("\"op\":\"open\""), "r={r}");
    assert_eq!(app.tabs.len(), before, "失败不应新增标签");
}

#[test]
fn bridge_file_save_writes_and_clears_dirty() {
    let dir = std::env::temp_dir().join(format!("crabpad-br-save-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("out.txt");
    std::fs::write(&p, b"replace this existing document").unwrap();
    let mut app = AppShell::new(None);
    app.new_tab();
    let raw = serde_json::json!({
        "t": "fileSave", "path": p.to_string_lossy(), "text": "保存的正文", "encoding": "UTF-8",
    }).to_string();
    let r = bridge_cmd(&mut app, &raw).expect("应回 fileSaved");
    assert!(r.contains("fileSaved"), "r={r}");
    assert_eq!(std::fs::read_to_string(&p).unwrap(), "保存的正文");
    let bytes = std::fs::read(&p).unwrap();
    assert!(!bytes.starts_with(&[0xEF, 0xBB, 0xBF]), "不应写入 BOM");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn bridge_file_save_with_explicit_bom_writes_header() {
    let dir = std::env::temp_dir().join(format!("crabpad-br-bom-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("bom.txt");
    let mut app = AppShell::new(None);
    let raw = serde_json::json!({
        "t": "fileSave", "path": p.to_string_lossy(), "text": "带 BOM", "encoding": "UTF-8", "bom": true, "force": true,
    }).to_string();
    let _ = bridge_cmd(&mut app, &raw).expect("应回包");
    let bytes = std::fs::read(&p).unwrap();
    assert!(bytes.starts_with(&[0xEF, 0xBB, 0xBF]), "应写入 BOM");
    let (text, enc) = appio::detect_and_decode(&bytes);
    assert_eq!(enc, "UTF-8 BOM");
    assert_eq!(text, "带 BOM");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn bridge_file_open_large_emits_file_large_and_marks_tab() {
    use std::io::Write;
    let dir = std::env::temp_dir().join(format!("crabpad-large-open-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("big.log");
    {
        let mut f = std::fs::File::create(&p).unwrap();
        let chunk = vec![b'x'; 1024];
        for _ in 0..(33 * 1024) { let _ = f.write_all(&chunk); }
    }
    assert!(std::fs::metadata(&p).unwrap().len() > appio::MAX_OPEN_BYTES);

    let mut app = AppShell::new(None);
    let raw = serde_json::json!({ "t": "fileOpen", "path": p.to_string_lossy() }).to_string();
    let r = bridge_cmd(&mut app, &raw).expect("大文件打开应回 fileLarge");
    assert_eq!(app.tabs.len(), 1);
    let t = &app.tabs[0];
    assert!(t.large_total_lines.is_some(), "须标记为大文件标签");
    let surf_lines = t.surface.line_count();
    assert!(surf_lines <= LARGE_WINDOW, "surface 只应持有窗口，实际行={surf_lines}");
    let v: serde_json::Value = serde_json::from_str(&r).unwrap();
    assert_eq!(v["t"], "fileLarge");
    assert_eq!(v["path"], p.to_string_lossy().as_ref());
    assert!(v["sizeBytes"].as_u64().unwrap() > appio::MAX_OPEN_BYTES);
    assert_eq!(v.get("text"), None, "fileLarge 不带全文 text");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn bridge_file_save_on_large_tab_refuses() {
    let mut app = AppShell::new(None);
    let p = std::path::PathBuf::from("C:\\fake\\big.log");
    let surf = EditorSurface::new("window line 1\nwindow line 2", None, Theme::dark(), LARGE_WINDOW).expect("surf");
    app.tabs.push(DocTab {
        id: 1, surface: surf, path: Some(p.clone()), encoding: "UTF-8".into(), bom: false,
        dirty: false, scroll_y: 0.0, large_total_lines: Some(12345),
    });
    app.active = 0;
    let raw = serde_json::json!({
        "t": "fileSave", "path": p.to_string_lossy(), "text": "window line 1\nwindow line 2",
        "encoding": "UTF-8", "bom": false,
    }).to_string();
    let r = bridge_cmd(&mut app, &raw).expect("应回 fileIOError");
    let v: serde_json::Value = serde_json::from_str(&r).unwrap();
    assert_eq!(v["t"], "fileIOError");
    assert_eq!(v["op"], "save");
    assert!(v["error"].as_str().unwrap().contains("大文件"), "错误须说明大文件只读窗口");
}

#[test]
fn apply_lines_read_only_affects_large_tabs() {
    let mut tabs: Vec<DocTab> = Vec::new();
    let small = EditorSurface::new("small\ncontent", None, Theme::dark(), LARGE_WINDOW).unwrap();
    tabs.push(DocTab {
        id: 1, surface: small, path: Some(std::path::PathBuf::from("C:\\a.txt")), encoding: "UTF-8".into(),
        bom: false, dirty: false, scroll_y: 0.0, large_total_lines: None,
    });
    let big = EditorSurface::new("old window", None, Theme::dark(), LARGE_WINDOW).unwrap();
    tabs.push(DocTab {
        id: 2, surface: big, path: Some(std::path::PathBuf::from("C:\\big.log")), encoding: "UTF-8".into(),
        bom: false, dirty: false, scroll_y: 0.0, large_total_lines: Some(10000),
    });
    let msg = r#"{"t":"linesRead","path":"C:\\big.log","startLine":10,"count":2,"totalLines":10000,"text":"n1\nn2"}"#;
    let did = apply_lines_read(&mut tabs, msg);
    assert!(did);
    assert_eq!(tabs[1].surface.text(), "n1\nn2");
    assert_eq!(tabs[1].large_total_lines, Some(10000));
    assert_eq!(tabs[0].surface.text(), "small\ncontent");
    assert!(tabs[0].large_total_lines.is_none());
}

#[test]
fn apply_lines_read_updates_window_on_subsequent_reads() {
    let mut tabs: Vec<DocTab> = Vec::new();
    let s = EditorSurface::new("init", None, Theme::dark(), LARGE_WINDOW).unwrap();
    tabs.push(DocTab {
        id: 99, surface: s, path: Some(std::path::PathBuf::from("C:\\huge.txt")), encoding: "UTF-8".into(),
        bom: false, dirty: false, scroll_y: 0.0, large_total_lines: Some(50000),
    });
    let m1 = r#"{"t":"linesRead","path":"C:\\huge.txt","startLine":1,"count":2,"totalLines":50000,"text":"a\nb"}"#;
    assert!(apply_lines_read(&mut tabs, m1));
    assert_eq!(tabs[0].surface.text(), "a\nb");
    assert_eq!(tabs[0].large_total_lines, Some(50000));
    let m2 = r#"{"t":"linesRead","path":"C:\\huge.txt","startLine":100,"count":3,"totalLines":50000,"text":"x\ny\nz"}"#;
    assert!(apply_lines_read(&mut tabs, m2));
    assert_eq!(tabs[0].surface.text(), "x\ny\nz");
    assert_eq!(tabs[0].large_total_lines, Some(50000));
}

#[test]
fn bridge_file_reinterpret_rereads_and_updates_tab() {
    let dir = std::env::temp_dir().join(format!("crabpad-reint-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("enc.txt");
    std::fs::write(&p, "中文").unwrap();
    let mut app = AppShell::new(None);
    app.open_path(&p).unwrap();
    assert_eq!(app.tabs[0].encoding, "UTF-8");
    assert_eq!(app.tabs[0].surface.text(), "中文");
    let raw = serde_json::json!({ "t": "fileReinterpret", "path": p.to_string_lossy(), "encoding": "GBK" }).to_string();
    let r = bridge_cmd(&mut app, &raw).expect("fileReinterpret 应回 fileReopened");
    let v: serde_json::Value = serde_json::from_str(&r).unwrap();
    assert_eq!(v["t"], "fileReopened");
    assert_eq!(v["path"], p.to_string_lossy().as_ref());
    assert_eq!(v["encoding"], "GBK");
    assert_eq!(v["format"], "纯文本");
    assert_eq!(v["bom"], false);
    let gbktxt = v["text"].as_str().unwrap().to_string();
    assert_ne!(gbktxt, "中文", "GBK 解释下必乱码，v={v}");
    assert_eq!(app.tabs[0].encoding, "GBK");
    assert_eq!(app.tabs[0].surface.text(), gbktxt, "宿主 surface 与回包同文");
    let raw2 = serde_json::json!({ "t": "fileReinterpret", "path": p.to_string_lossy(), "encoding": "UTF-8" }).to_string();
    let r2 = bridge_cmd(&mut app, &raw2).expect("回 UTF-8");
    let v2: serde_json::Value = serde_json::from_str(&r2).unwrap();
    assert_eq!(v2["text"], "中文");
    assert_eq!(app.tabs[0].encoding, "UTF-8");
    assert_eq!(app.tabs[0].surface.text(), "中文");
    let raw3 = serde_json::json!({ "t": "fileReinterpret", "path": p.to_string_lossy(), "encoding": "BOGUS" }).to_string();
    let r3 = bridge_cmd(&mut app, &raw3).expect("应回错误包");
    let v3: serde_json::Value = serde_json::from_str(&r3).unwrap();
    assert_eq!(v3["t"], "fileIOError");
    assert_eq!(v3["op"], "reinterpret");
    assert!(v3["error"].as_str().unwrap_or("").contains("不支持的编码"), "v3={v3}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn bridge_file_reinterpret_refuses_large_tab() {
    let mut app = AppShell::new(None);
    let p = std::path::PathBuf::from("C:\\fake\\big.log");
    let surf = EditorSurface::new("window", None, Theme::dark(), LARGE_WINDOW).unwrap();
    app.tabs.push(DocTab {
        id: 1, surface: surf, path: Some(p.clone()), encoding: "UTF-8".into(), bom: false,
        dirty: false, scroll_y: 0.0, large_total_lines: Some(12345),
    });
    app.active = 0;
    let raw = serde_json::json!({ "t": "fileReinterpret", "path": p.to_string_lossy(), "encoding": "GBK" }).to_string();
    let r = bridge_cmd(&mut app, &raw).expect("应回 fileIOError");
    let v: serde_json::Value = serde_json::from_str(&r).unwrap();
    assert_eq!(v["t"], "fileIOError");
    assert_eq!(v["op"], "reinterpret");
    assert!(v["error"].as_str().unwrap().contains("只读窗口"), "v={v}");
}

#[test]
fn bridge_file_save_without_path_reports_missing() {
    let mut app = AppShell::new(None);
    let r = bridge_cmd(&mut app, r#"{"t":"fileSave","path":"","text":"x"}"#).expect("应回 fileSaveMissing");
    assert!(r.contains("fileSaveMissing"), "r={r}");
}

#[test]
fn native_save_rejects_a_window_without_writing_its_excerpt() {
    let path = std::env::temp_dir().join(format!("crabpad-window-save-{}.txt", std::process::id()));
    let mut app = AppShell::new(None).with_store(AppStore::in_memory());
    std::fs::write(&path, b"first\nmiddle\nlast").unwrap();
    app.open_path(&path).unwrap();
    app.tabs[0].large_total_lines = Some(3);
    app.tabs[0].surface = EditorSurface::new_windowed("middle", 3, 2, None, Theme::dark(), 1).unwrap();
    let result = app.save_active();
    assert_eq!(std::fs::read(&path).unwrap(), b"first\nmiddle\nlast");
    assert!(result.unwrap_err().contains("只读"));
    std::fs::remove_file(path).unwrap();
}

#[test]
fn removed_document_requires_explicit_recreation() {
    let path = std::env::temp_dir().join(format!("crabpad-missing-save-{}.txt", std::process::id()));
    let mut app = AppShell::new(None).with_store(AppStore::in_memory());
    std::fs::write(&path, b"saved").unwrap();
    app.open_path(&path).unwrap();
    app.tabs[0].surface.replace_all("保留的草稿");
    app.tabs[0].dirty = true;
    std::fs::remove_file(&path).unwrap();
    let mut msg = json!({"t":"fileSave", "path":path, "text":"stale"});
    let reply = |app: &mut AppShell, msg: &serde_json::Value| -> serde_json::Value {
        serde_json::from_str(&bridge_cmd(app, &msg.to_string()).unwrap()).unwrap()
    };
    assert_eq!(reply(&mut app, &msg)["t"], "fileSaveMissing");
    assert!(!path.exists() && app.tabs[0].dirty);
    assert!(app.save_active().is_err());
    assert!(!path.exists() && app.tabs[0].dirty);
    msg["force"] = json!(true);
    assert_eq!(reply(&mut app, &msg)["t"], "fileSaved");
    assert_eq!(std::fs::read(&path).unwrap(), "保留的草稿".as_bytes());
    assert!(!app.tabs[0].dirty);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn reopening_an_open_dirty_tab_preserves_edits_and_closing_an_earlier_tab_keeps_focus() {
    let path = std::env::temp_dir().join(format!("crabpad-dirty-open-{}.txt", std::process::id()));
    let mut app = AppShell::new(None).with_store(AppStore::in_memory());
    std::fs::write(&path, b"old").unwrap();
    app.new_tab();
    let first_id = app.tabs[0].id;
    app.open_path(&path).unwrap();
    let edited_id = app.tabs[1].id;
    app.tabs[1].surface.replace_all("unsaved");
    app.tabs[1].dirty = true;
    app.new_tab();
    app.open_path(&path).unwrap();
    assert_eq!(app.tabs[app.active].surface.text(), "unsaved");
    assert!(app.tabs[app.active].dirty);
    app.close_tab(first_id);
    assert_eq!(app.tabs[app.active].id, edited_id);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn save_as_only_commits_the_selected_identity_after_the_write() {
    let dir = std::env::temp_dir().join(format!("crabpad-save-as-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let original = dir.join("original.txt");
    let new = dir.join("new.txt");
    std::fs::write(&original, b"original").unwrap();
    let mut app = AppShell::new(None).with_store(AppStore::in_memory());
    app.open_path(&original).unwrap();
    app.tabs[0].surface.replace_all("中😀");
    app.tabs[0].dirty = true;
    assert_eq!(app.save_as_with("", "UTF-16BE", Some(true), |_, _| Ok(None)), Ok(None));
    let bad = dir.join("not-a-directory").join("target.txt");
    assert_eq!(app.save_as_with("", "UTF-16BE", Some(true), |_, _| Ok(Some(bad.clone())))
        .unwrap_err().0, bad);
    assert_eq!(app.tabs[0].path.as_ref(), Some(&original));
    assert_eq!(app.tabs[0].encoding, "UTF-8");
    assert!(app.tabs[0].dirty);
    assert_eq!(app.save_as_with("stale", "UTF-16BE", Some(true), |_, _| Ok(Some(new.clone()))), Ok(Some(new.clone())));
    assert_eq!(std::fs::read(&original).unwrap(), b"original");
    assert_eq!(std::fs::read(&new).unwrap(), [0xfe,0xff,0x4e,0x2d,0xd8,0x3d,0xde,0x00]);
    assert_eq!(app.tabs[0].path.as_ref(), Some(&new));
    assert!(app.tabs[0].bom && !app.tabs[0].dirty);
    app.tabs[0].surface.replace_all("A");
    app.save_active().unwrap();
    assert_eq!(std::fs::read(&new).unwrap(), [0xfe,0xff,0,65]);
    app.open_path(&original).unwrap();
    assert!(app.save_as_with("", "UTF-8", None, |_, _| Ok(Some(new.clone()))).is_err());
    assert_eq!(std::fs::read(&new).unwrap(), [0xfe,0xff,0,65]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn windowed_save_as_rejects_before_dialog_and_regular_reopen_restores_full_mode() {
    let path = std::env::temp_dir().join(format!("crabpad-window-reopen-{}.txt", std::process::id()));
    std::fs::write(&path, b"small now").unwrap();
    let mut app = AppShell::new(None).with_store(AppStore::in_memory());
    app.open_path(&path).unwrap();
    app.tabs[0].large_total_lines = Some(100);
    let r = bridge_cmd(&mut app, r#"{"t":"fileSaveAs","encoding":"UTF-8"}"#).unwrap();
    let v: serde_json::Value = serde_json::from_str(&r).unwrap();
    assert_eq!(v["op"], "saveAs");
    assert_eq!(v["t"], "fileIOError");
    assert!(app.save_as_with("", "UTF-8", None, |_, _| panic!("read-only tab opened a dialog")).is_err());
    app.open_path(&path).unwrap();
    assert!(app.tabs[0].large_total_lines.is_none());
    assert_eq!(app.tabs[0].surface.text(), "small now");
    std::fs::remove_file(path).unwrap();
}

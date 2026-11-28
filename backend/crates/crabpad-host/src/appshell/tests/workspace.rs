use super::*;

#[test]
fn bridge_ready_emits_init_session_workspace_and_recovery() {
    let root = r4_root("ready");
    let ws = root.join("wsroot");
    std::fs::create_dir_all(&ws).unwrap();
    let file = root.join("doc.md");
    std::fs::write(&file, "old").unwrap();
    {
        let f = std::fs::File::options().write(true).open(&file).unwrap();
        f.set_times(
            std::fs::FileTimes::new()
                .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(10)),
        )
        .unwrap();
    }
    crate::appstore::save_session(
        Some(&root),
        &json!({"tabs": [{"path": "C:/a.md", "text": "内容", "dirty": true}], "active": 0}),
    );
    crate::appstore::write_backup(Some(&root), &file.to_string_lossy(), "recovered").unwrap();
    {
        let mut st = AppStore::at(Some(root.clone()));
        st.push_recent_workspace("Z:\\ghost\\nope");
        st.push_recent_workspace(&ws.to_string_lossy());
        st.persist();
    }

    let mut app = r4_app(&root);
    let replies = bridge_cmds(&mut app, r#"{"t":"ready"}"#);
    assert_eq!(replies.len(), 4, "应同序回四包: {replies:?}");
    assert_eq!(replies[0], r#"{"t":"init","ok":true}"#);
    let s: serde_json::Value = serde_json::from_str(&replies[1]).unwrap();
    assert_eq!(s["t"], "sessionRestore");
    assert_eq!(s["session"]["tabs"][0]["text"], "内容");
    let w: serde_json::Value = serde_json::from_str(&replies[2]).unwrap();
    assert_eq!(w["t"], "workspaceRoot");
    assert_eq!(w["path"], ws.to_string_lossy().as_ref(), "最新且存在的应恢复");
    let rc: serde_json::Value = serde_json::from_str(&replies[3]).unwrap();
    assert_eq!(rc["t"], "recoveryCandidates");
    assert_eq!(rc["files"][0]["path"], file.to_string_lossy().as_ref());
    assert!(rc["files"][0]["bak"].as_str().unwrap().ends_with(".bak"));

    let bare = r4_root("ready_bare");
    let mut app2 = r4_app(&bare);
    let r2 = bridge_cmds(&mut app2, r#"{"t":"ready"}"#);
    assert_eq!(r2.len(), 2, "无候选/无工作区应只两包: {r2:?}");
    assert_eq!(r2[0], r#"{"t":"init","ok":true}"#);
    let s2: serde_json::Value = serde_json::from_str(&r2[1]).unwrap();
    assert_eq!(s2["session"], serde_json::Value::Null, "无会话应 null");

    std::fs::remove_dir_all(&root).ok();
    std::fs::remove_dir_all(&bare).ok();
}

#[test]
fn bridge_workspace_list_entries_and_missing_error() {
    let root = r4_root("wslist");
    let ws = root.join("ws");
    std::fs::create_dir_all(ws.join("sub")).unwrap();
    std::fs::write(ws.join("b.txt"), "bb").unwrap();
    std::fs::write(ws.join("A.md"), "a").unwrap();

    let mut app = r4_app(&root);
    let raw = serde_json::json!({ "t": "workspaceList", "path": ws.to_string_lossy() }).to_string();
    let v: serde_json::Value = serde_json::from_str(&bridge_cmd(&mut app, &raw).unwrap()).unwrap();
    assert_eq!(v["t"], "workspaceEntries");
    assert_eq!(v["path"], ws.to_string_lossy().as_ref());
    let names: Vec<&str> = v["entries"].as_array().unwrap().iter()
        .map(|e| e["name"].as_str().unwrap()).collect();
    assert_eq!(names, vec!["sub", "A.md", "b.txt"], "目录优先再名序");
    assert_eq!(v["entries"][0]["dir"], true);
    assert_eq!(v["entries"][2]["size"], 2);
    assert!(v.get("error").is_none());

    let miss = serde_json::json!({ "t": "workspaceList", "path": root.join("nope").to_string_lossy() }).to_string();
    let v2: serde_json::Value = serde_json::from_str(&bridge_cmd(&mut app, &miss).unwrap()).unwrap();
    assert_eq!(v2["entries"].as_array().unwrap().len(), 0);
    assert!(v2["error"].as_str().unwrap().contains("不存在"));
    assert!(bridge_cmd(&mut app, r#"{"t":"workspaceList","path":"  "}"#).is_none());

    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn bridge_workspace_open_path_sets_root_and_records_recent() {
    let root = r4_root("wsopen");
    let ws = root.join("proj");
    std::fs::create_dir_all(&ws).unwrap();

    let mut app = r4_app(&root);
    let raw = serde_json::json!({ "t": "workspaceOpenPath", "path": ws.to_string_lossy() }).to_string();
    let v: serde_json::Value = serde_json::from_str(&bridge_cmd(&mut app, &raw).unwrap()).unwrap();
    assert_eq!(v["t"], "workspaceRoot");
    assert_eq!(v["path"], ws.to_string_lossy().as_ref());
    assert_eq!(app.workspace_root.as_deref(), Some(ws.to_string_lossy().as_ref()));
    let st = AppStore::at(Some(root.clone()));
    assert_eq!(st.recent_workspaces().first().map(|(p, _)| p.as_str()),
        Some(ws.to_string_lossy().as_ref()), "应置顶最近工作区");

    let ghost = serde_json::json!({ "t": "workspaceOpenPath", "path": "Z:\\ghost\\nope" }).to_string();
    let v2: serde_json::Value = serde_json::from_str(&bridge_cmd(&mut app, &ghost).unwrap()).unwrap();
    assert_eq!(v2["path"], serde_json::Value::Null);
    assert!(app.workspace_root.is_none());
    assert_eq!(AppStore::at(Some(root.clone())).recent_workspaces().len(), 1);

    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn bridge_recent_workspaces_remove_and_alias() {
    let root = r4_root("wsrecent");
    {
        let mut st = AppStore::at(Some(root.clone()));
        st.push_recent_workspace("D:\\a");
        st.push_recent_workspace("D:\\b");
        st.persist();
    }
    let mut app = r4_app(&root);
    let v: serde_json::Value =
        serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"recentWorkspaces"}"#).unwrap()).unwrap();
    assert_eq!(v["t"], "recentWorkspacesList");
    let paths: Vec<&str> = v["paths"].as_array().unwrap().iter()
        .map(|p| p.as_str().unwrap()).collect();
    assert_eq!(paths, vec!["D:\\b", "D:\\a"], "最新置顶");
    assert!(v.get("aliases").is_none(), "无别名应省略键（前端缺省 undefined）");

    let raw = serde_json::json!({ "t": "workspaceAliasSet", "path": "D:\\b", "alias": " 乙项目 " }).to_string();
    let v: serde_json::Value = serde_json::from_str(&bridge_cmd(&mut app, &raw).unwrap()).unwrap();
    assert_eq!(v["aliases"]["D:\\b"], "乙项目", "别名应 trim 后回包");
    assert_eq!(AppStore::at(Some(root.clone())).recent_workspaces()[0].1.as_deref(),
        Some("乙项目"), "别名应落盘");

    let raw = serde_json::json!({ "t": "workspaceAliasSet", "path": "D:\\never", "alias": "x" }).to_string();
    let v: serde_json::Value = serde_json::from_str(&bridge_cmd(&mut app, &raw).unwrap()).unwrap();
    assert_eq!(v["paths"].as_array().unwrap().len(), 2, "未在列表不应新增条目");
    assert!(v["aliases"].get("D:\\never").is_none(), "未在列表不应新增别名: {v}");
    assert_eq!(v["aliases"]["D:\\b"], "乙项目", "既有别名应保留");

    let raw = serde_json::json!({ "t": "workspaceRemove", "path": "d:\\B" }).to_string();
    let v: serde_json::Value = serde_json::from_str(&bridge_cmd(&mut app, &raw).unwrap()).unwrap();
    let paths: Vec<&str> = v["paths"].as_array().unwrap().iter()
        .map(|p| p.as_str().unwrap()).collect();
    assert_eq!(paths, vec!["D:\\a"]);

    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn bridge_backup_save_read_clear_and_save_clears() {
    let root = r4_root("backup");
    let docdir = r4_root("backup_doc");
    let f = docdir.join("a.md");
    std::fs::write(&f, "disk-old").unwrap();
    {
        let fh = std::fs::File::options().write(true).open(&f).unwrap();
        fh.set_times(
            std::fs::FileTimes::new()
                .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(10)),
        ).unwrap();
    }
    let fpath = f.to_string_lossy().into_owned();
    let mut app = r4_app(&root);
    let raw = serde_json::json!({ "t": "backupSave", "tabs": [{ "path": fpath, "text": "内存草稿" }] }).to_string();
    assert!(bridge_cmd(&mut app, &raw).is_none(), "backupSave 不回包");
    assert_eq!(crate::appstore::list_recoverable(Some(&root)).len(), 1, "应产生崩溃恢复候选");

    let raw = serde_json::json!({ "t": "readBackup", "path": fpath }).to_string();
    let v: serde_json::Value = serde_json::from_str(&bridge_cmd(&mut app, &raw).unwrap()).unwrap();
    assert_eq!(v["t"], "backupContent");
    assert_eq!(v["text"], "内存草稿");
    assert!(v.get("error").is_none());

    let raw = serde_json::json!({ "t": "readBackup", "path": "Z:\\nope.md" }).to_string();
    let v: serde_json::Value = serde_json::from_str(&bridge_cmd(&mut app, &raw).unwrap()).unwrap();
    assert_eq!(v["text"], "");
    assert!(v["error"].as_str().unwrap().contains("未找到"));

    let raw = serde_json::json!({
        "t": "fileSave", "path": fpath, "text": "保存后的内容", "encoding": "UTF-8", "bom": false,
    }).to_string();
    let v: serde_json::Value = serde_json::from_str(&bridge_cmd(&mut app, &raw).unwrap()).unwrap();
    assert_eq!(v["t"], "fileSaved");
    assert!(crate::appstore::list_recoverable(Some(&root)).is_empty(), "保存成功后不应再有该路径候选");

    crate::appstore::write_backup(Some(&root), &fpath, "again").unwrap();
    assert_eq!(crate::appstore::list_recoverable(Some(&root)).len(), 1);
    assert!(bridge_cmd(&mut app, r#"{"t":"clearBackups"}"#).is_none());
    assert!(crate::appstore::list_recoverable(Some(&root)).is_empty());

    std::fs::remove_dir_all(&root).ok();
    std::fs::remove_dir_all(&docdir).ok();
}

#[test]
fn bridge_replace_preview_requires_indexed_backup_before_overwrite() {
    let root = r4_root("replace_backup");
    let data = root.join("data");
    let ws = root.join("docs");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&ws).unwrap();
    let file = ws.join("one.txt");
    let original = "red red\r\n保留\r\n";
    std::fs::write(&file, original).unwrap();
    let mut app = r4_app(&data);
    let mut run = |id| {
        let mut msg = json!({"t":"searchInFiles","root":ws,"pattern":"red","filters":["*.txt"],"previewId":id});
        let found: serde_json::Value = serde_json::from_str(&bridge_cmd(&mut app, &msg.to_string()).unwrap()).unwrap();
        assert_eq!(found["previewId"], id);
        assert_eq!(found["results"][0]["occurrences"], 2);
        msg["t"] = json!("replaceInFiles");
        msg["replacement"] = json!("blue");
        serde_json::from_str::<serde_json::Value>(&bridge_cmd(&mut app, &msg.to_string()).unwrap()).unwrap()
    };
    let backup = data.join("backup");
    std::fs::write(&backup, "占位").unwrap();
    let denied = run(1);
    assert_eq!((&denied["files"], &denied["replacements"]), (&json!(0), &json!(0)));
    let error = denied["errors"][0].as_str().unwrap();
    assert!(error.contains("one.txt") && error.contains("备份"), "{denied}");
    assert_eq!(std::fs::read(&file).unwrap(), original.as_bytes());
    std::fs::remove_file(&backup).unwrap();

    let ok = run(2);
    assert_eq!((&ok["files"], &ok["replacements"], &ok["errors"]), (&json!(1), &json!(2), &json!([])));
    assert_eq!(std::fs::read(&file).unwrap(), "blue blue\r\n保留\r\n".as_bytes());
    let index: std::collections::BTreeMap<String, String> =
        serde_json::from_slice(&std::fs::read(backup.join("index.json")).unwrap()).unwrap();
    let (name, _) = index.iter().find(|(_, p)| Path::new(p) == file).expect("索引必须指回原件");
    assert_eq!(std::fs::read(backup.join(name)).unwrap(), original.as_bytes());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn bridge_session_save_persists_and_ready_restores() {
    let root = r4_root("session");
    {
        let mut app = r4_app(&root);
        let raw = json!({
            "t": "sessionSave",
            "tabs": [
                {"path": "C:/a.md", "text": "已保存的草稿", "encoding": "GBK", "format": "Markdown", "dirty": true, "bom": true},
                {"path": null, "text": "未保存临时", "dirty": true},
            ],
            "active": 1,
        }).to_string();
        assert!(bridge_cmd(&mut app, &raw).is_none(), "sessionSave 不回包");
        assert!(app.pending_session.is_some(), "应暂存原文（诊断留痕）");
    }
    assert!(root.join("session.json").is_file(), "session.json 应落盘");

    let mut app2 = r4_app(&root);
    let replies = bridge_cmds(&mut app2, r#"{"t":"ready"}"#);
    let s: serde_json::Value = serde_json::from_str(&replies[1]).unwrap();
    assert_eq!(s["t"], "sessionRestore");
    assert_eq!(s["session"]["tabs"][0]["bom"], true);
    assert_eq!(s["session"]["tabs"][0]["encoding"], "GBK");
    assert_eq!(s["session"]["tabs"][0]["text"], "已保存的草稿");
    assert_eq!(s["session"]["tabs"][1]["path"], serde_json::Value::Null);
    assert_eq!(s["session"]["active"], 1);

    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn bridge_recent_files_records_opened() {
    let root = r4_root("recentfiles");
    let docs = r4_root("recentfiles_docs");
    let a = docs.join("a.txt");
    let b = docs.join("b.txt");
    std::fs::write(&a, "a").unwrap();
    std::fs::write(&b, "b").unwrap();

    let mut app = r4_app(&root);
    for p in [&a, &b] {
        let raw = json!({ "t": "fileOpen", "path": p.to_string_lossy() }).to_string();
        let r = bridge_cmd(&mut app, &raw).expect("fileOpen 成功应回 fileOpened");
        assert!(r.contains("\"t\":\"fileOpened\""), "r={r}");
    }
    let v: serde_json::Value =
        serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"recentFiles"}"#).unwrap()).unwrap();
    let files: Vec<&str> = v["files"].as_array().unwrap().iter()
        .map(|f| f.as_str().unwrap()).collect();
    assert_eq!(files, vec![b.to_string_lossy().as_ref(), a.to_string_lossy().as_ref()], "最新打开的应置顶");

    std::fs::remove_dir_all(&root).ok();
    std::fs::remove_dir_all(&docs).ok();
}

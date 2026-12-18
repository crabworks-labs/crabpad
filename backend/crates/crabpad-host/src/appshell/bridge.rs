//! 入站白名单与回包编排。设置确认、自动迁移、后台投递的先后顺序不可交换。
use super::*;

impl AppShell {
    fn init_sequence(&self) -> Vec<String> {
        let mut out = vec![r#"{"t":"init","ok":true}"#.to_string()];
        let session = crate::appstore::load_session(self.store.root());
        out.push(serde_json::json!({ "t": "sessionRestore", "session": session }).to_string());
        if let Some((path, _)) = self.store.recent_workspaces().first() {
            if appio::dir_exists(path) {
                out.push(serde_json::json!({ "t": "workspaceRoot", "path": path }).to_string());
            }
        }
        if let Some(reply) = crate::appstore::recovery_candidates_reply(self.store.root()) {
            out.push(reply);
        }
        out
    }

    pub(super) fn pump_bridge(&mut self) -> usize {
        let Some(chrome) = self.chrome.as_mut() else { return 0 };
        let msgs = chrome.take_outbound();
        if msgs.is_empty() { return 0; }
        let mut replies: Vec<String> = Vec::new();
        for raw in &msgs {
            match self.bridge_command(raw) {
                BridgeOutcome::Reply(json) => replies.push(json),
                BridgeOutcome::Replies(mut list) => replies.append(&mut list),
                BridgeOutcome::Silent | BridgeOutcome::Deferred => {}
            }
        }
        if let Some(chrome) = self.chrome.as_mut() {
            for r in &replies { chrome.push_host(r); }
        }
        // chrome 早退在派发前；flush 在全部设置回包之后；deliver_bg 在 flush 之后。
        if self.pending_auto_migrate.is_some() && self.flush_auto_migrate() {
            if std::env::var("CRABPAD_DIAG_BRIDGE").is_ok() {
                println!("diag-bg: 存储根变更，已发起自动迁移");
            }
        }
        let n_bg = deliver_bg(self);
        if n_bg > 0 && std::env::var("CRABPAD_DIAG_BRIDGE").is_ok() {
            println!("diag-bg: pump_bridge 兜底投递 {n_bg} 条后台回包");
        }
        msgs.len()
    }

    pub(super) fn bridge_command(&mut self, raw: &str) -> BridgeOutcome {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(raw) else { return BridgeOutcome::Silent };
        let Some(t) = v["t"].as_str() else { return BridgeOutcome::Silent };
        match t {
            "ready" => {
                let mut out = self.init_sequence();
                if let Some(p) = take_startup_file() {
                    let path = PathBuf::from(&p);
                    match self.open_path(&path) {
                        Ok(()) => {
                            self.push_state();
                            if let Some(m) = self.file_opened_message() { out.push(m); }
                            STARTUP_OPENED.store(true, std::sync::atomic::Ordering::SeqCst);
                            if std::env::var("CRABPAD_DIAG_BRIDGE").is_ok() {
                                println!("diag-bridge: startup-file opened -> {p}");
                            }
                        }
                        Err(e) => {
                            out.push(serde_json::json!({ "t": "fileIOError", "op": "open", "path": p, "error": e }).to_string());
                            if std::env::var("CRABPAD_DIAG_BRIDGE").is_ok() {
                                println!("diag-bridge: startup-file FAILED -> {p}: {e}");
                            }
                        }
                    }
                }
                BridgeOutcome::Replies(out)
            }
            "fileOpen" => {
                if v.get("log").is_some() {
                    return match appio::open_log_dialog(self.window.as_deref()) {
                        Ok(paths) => BridgeOutcome::Reply(json!({"t":"linesRead", "path":"", "startLine":1,
                            "count":0, "totalLines":0, "text":"", "log":{"viewId":v["log"]["viewId"],
                                "requestId":v["log"]["requestId"], "sources":paths.iter().map(|path| json!({
                                    "path":path, "encoding":"UTF-8", "totalLines":0, "startLine":1, "modifiedMs":0,
                                })).collect::<Vec<_>>(), "rows":[], "done":true}}).to_string()),
                        Err(error) => BridgeOutcome::Reply(crabpad_workspace::logs::error_reply(&v, false, &error)),
                    };
                }
                let path = v["path"].as_str().filter(|s| !s.is_empty());
                match path {
                    Some(p) => {
                        let p = PathBuf::from(p);
                        match self.open_path(&p) {
                            Ok(()) => {
                                self.push_state();
                                match self.file_opened_message() {
                                    Some(m) => BridgeOutcome::Reply(m), None => BridgeOutcome::Silent,
                                }
                            }
                            Err(e) => BridgeOutcome::Reply(serde_json::json!({
                                "t": "fileIOError", "op": "open", "path": p.to_string_lossy(), "error": e,
                            }).to_string()),
                        }
                    }
                    None => match appio::open_dialog() {
                        Some(p) => match self.open_path(&p) {
                            Ok(()) => {
                                self.push_state();
                                match self.file_opened_message() {
                                    Some(m) => BridgeOutcome::Reply(m), None => BridgeOutcome::Silent,
                                }
                            }
                            Err(e) => BridgeOutcome::Reply(serde_json::json!({
                                "t": "fileIOError", "op": "open", "path": p.to_string_lossy(), "error": e,
                            }).to_string()),
                        },
                        None => BridgeOutcome::Reply(r#"{"t":"fileOpenCancelled"}"#.to_string()),
                    },
                }
            }
            "fileSave" => {
                let path = v["path"].as_str().unwrap_or("");
                let encoding = v["encoding"].as_str().unwrap_or("UTF-8");
                let force = v["force"].as_bool() == Some(true);
                let missing = || BridgeOutcome::Reply(json!({"t":"fileSaveMissing", "path":path}).to_string());
                if path.is_empty() { return missing(); }
                let target = Path::new(path);
                match self.save_document(self.tab_at_path(target), target, v["text"].as_str().unwrap_or(""),
                    encoding, v["bom"].as_bool(), force) {
                    Ok(()) => {
                        self.push_state();
                        BridgeOutcome::Reply(json!({"t":"fileSaved", "path":path, "encoding":encoding}).to_string())
                    }
                    Err(e) if !force && e.kind() == std::io::ErrorKind::NotFound => missing(),
                    Err(e) => BridgeOutcome::Reply(json!({"t":"fileIOError", "op":"save", "path":path,
                        "error":format!("写入失败：{e}")}).to_string()),
                }
            }
            "fileSaveAs" => {
                let encoding = v["encoding"].as_str().unwrap_or("UTF-8");
                match self.save_as_with(v["text"].as_str().unwrap_or(""), encoding, v["bom"].as_bool(), appio::save_dialog) {
                    Ok(Some(path)) => {
                        self.push_state();
                        BridgeOutcome::Reply(json!({"t":"fileSaved", "path":path.to_string_lossy(), "encoding":encoding}).to_string())
                    }
                    Ok(None) => BridgeOutcome::Reply(r#"{"t":"fileOpenCancelled"}"#.to_string()),
                    Err((path, error)) => BridgeOutcome::Reply(json!({"t":"fileIOError", "op":"saveAs",
                        "path":path.to_string_lossy(), "error":error}).to_string()),
                }
            }
            "fileReinterpret" => {
                let path = v["path"].as_str().filter(|s| !s.is_empty()).unwrap_or("");
                let encoding = v["encoding"].as_str().filter(|s| !s.is_empty()).unwrap_or("");
                if path.is_empty() {
                    return BridgeOutcome::Reply(serde_json::json!({
                        "t": "fileIOError", "op": "reinterpret", "path": "", "error": "缺少路径",
                    }).to_string());
                }
                match self.reinterpret_path(Path::new(path), encoding) {
                    Ok((text, bom)) => {
                        let ext = Path::new(path).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
                        self.push_state();
                        BridgeOutcome::Reply(serde_json::json!({
                            "t": "fileReopened", "path": path, "text": text, "encoding": encoding,
                            "format": file_format_display(&ext), "bom": bom,
                        }).to_string())
                    }
                    Err(e) => BridgeOutcome::Reply(serde_json::json!({
                        "t": "fileIOError", "op": "reinterpret", "path": path, "error": e,
                    }).to_string()),
                }
            }
            "settingsGet" => BridgeOutcome::Reply(self.settings_get_reply()),
            "settingsPut" => {
                let migrate_to = match self.settings_put(&v["editor"]) {
                    Ok(target) => target,
                    Err(e) => return BridgeOutcome::Replies(vec![self.settings_get_reply(), self.meeting_action("settingsSet", false, Some(e))]),
                };
                self.queue_auto_migrate(migrate_to);
                BridgeOutcome::Reply(self.settings_get_reply())
            }
            "recentFiles" => BridgeOutcome::Reply(serde_json::json!({ "t": "recentFiles", "files": self.store.recent_files() }).to_string()),
            "sessionSave" => {
                let v: serde_json::Value = serde_json::from_str(raw).unwrap_or_default();
                crate::appstore::save_session(self.store.root(), &v);
                self.pending_session = Some(raw.to_string());
                BridgeOutcome::Silent
            }
            "workspaceOpen" => {
                let picked = appio::open_dir_dialog("选择工作区文件夹");
                BridgeOutcome::Reply(self.set_workspace_root(picked.as_deref()))
            }
            "workspaceOpenPath" => {
                let path = v["path"].as_str().unwrap_or("").trim().to_string();
                let picked = if path.is_empty() || !appio::dir_exists(&path) { None } else { Some(PathBuf::from(&path)) };
                BridgeOutcome::Reply(self.set_workspace_root(picked.as_deref()))
            }
            "workspaceList" => {
                let path = v["path"].as_str().unwrap_or("").trim().to_string();
                if path.is_empty() { BridgeOutcome::Silent } else {
                    let reply = if appio::dir_exists(&path) { crabpad_workspace::workspace_entries_reply(&path) } else {
                        serde_json::json!({ "t": "workspaceEntries", "path": path, "entries": [], "error": "目录不存在或不可访问" }).to_string()
                    };
                    BridgeOutcome::Reply(reply)
                }
            }
            "recentWorkspaces" => BridgeOutcome::Reply(self.store.recent_workspaces_reply()),
            "workspaceRemove" => {
                let path = v["path"].as_str().unwrap_or("").trim().to_string();
                if !path.is_empty() { self.store.remove_recent_workspace(&path); self.store.persist(); }
                BridgeOutcome::Reply(self.store.recent_workspaces_reply())
            }
            "workspaceAliasSet" => {
                let path = v["path"].as_str().unwrap_or("").trim().to_string();
                let alias = v["alias"].as_str().unwrap_or("");
                if !path.is_empty() {
                    if self.store.set_workspace_alias(&path, alias) { self.store.persist(); }
                }
                BridgeOutcome::Reply(self.store.recent_workspaces_reply())
            }
            "backupSave" => {
                if let Some(arr) = v["tabs"].as_array() {
                    for t in arr {
                        let (Some(path), Some(text)) = (t["path"].as_str(), t["text"].as_str()) else { continue };
                        if !path.is_empty() { let _ = crate::appstore::write_backup(self.store.root(), path, text); }
                    }
                }
                BridgeOutcome::Silent
            }
            "readBackup" => {
                let path = v["path"].as_str().unwrap_or("").to_string();
                if path.is_empty() { return BridgeOutcome::Silent; }
                match crate::appstore::read_backup(self.store.root(), &path) {
                    Ok(text) => BridgeOutcome::Reply(serde_json::json!({ "t": "backupContent", "path": path, "text": text }).to_string()),
                    Err(e) => BridgeOutcome::Reply(serde_json::json!({ "t": "backupContent", "path": path, "text": "", "error": e }).to_string()),
                }
            }
            "clearBackups" => { crate::appstore::clear_all(self.store.root()); BridgeOutcome::Silent }
            "windowMin" => {
                if diag_click_on() { diag_click_log("cmd windowMin"); }
                self.execute_sdk_window_command(&crabpad_runtime::window::WindowCommand::Minimize);
                BridgeOutcome::Silent
            }
            "windowMax" => {
                if diag_click_on() { diag_click_log("cmd windowMax"); }
                self.execute_sdk_window_command(&crabpad_runtime::window::WindowCommand::ToggleMaximize);
                BridgeOutcome::Silent
            }
            "windowClose" => {
                if diag_click_on() { diag_click_log("cmd windowClose"); }
                if self.request_exit() { self.force_exit = true; }
                BridgeOutcome::Silent
            }
            "windowDrag" => {
                self.execute_sdk_window_command(&crabpad_runtime::window::WindowCommand::StartDragging);
                BridgeOutcome::Silent
            }
            "pluginList" => {
                let (plugins, plugins_dir) = self.plugins().list_payload(|id| self.store.plugin_enabled(id));
                if std::env::var("CRABPAD_DIAG_BRIDGE").is_ok() {
                    println!("diag-bridge: pluginList -> pluginListResult({} 个插件, dir={plugins_dir:?})", plugins.len());
                }
                BridgeOutcome::Reply(serde_json::json!({ "t": "pluginListResult", "plugins": plugins, "pluginsDir": plugins_dir }).to_string())
            }
            "searchInFiles" => {
                if v.get("log").is_some() { return self.start_log_work(&v, true); }
                let payload = v.clone();
                let generation = crate::workspace_find::reserve_search_generation();
                let cancel = start_search_in_files(payload["previewId"].as_u64());
                spawn_bg("search-in-files", move || {
                    let reply = crate::workspace_find::reply_from_payload_for_generation(
                        &payload, &crate::workspace_find::Caps::default(), &cancel, generation,
                    );
                    finish_search_in_files(&cancel);
                    reply
                });
                BridgeOutcome::Deferred
            }
            "searchCancel" => {
                if v["scope"].as_str() == Some("logs") {
                    if let Some((id, cancel)) = &self.log_task
                        && v["previewId"].as_u64().is_none_or(|requested| requested == *id) {
                        cancel.store(true, std::sync::atomic::Ordering::Release);
                    }
                } else if v["scope"].as_str() == Some("inFiles") {
                    cancel_search_in_files(v["previewId"].as_u64());
                    if std::env::var("CRABPAD_DIAG_BRIDGE").is_ok() {
                        println!("diag-bridge: searchCancel scope=inFiles previewId={}", v["previewId"]);
                    }
                } else {
                    SEARCH_SEQ.store(0, std::sync::atomic::Ordering::Release);
                    if std::env::var("CRABPAD_DIAG_BRIDGE").is_ok() {
                        println!("diag-bridge: searchCancel -> SEARCH_SEQ=0（在途 searchFile 失效）");
                    }
                }
                BridgeOutcome::Silent
            }
            "replaceInFiles" => {
                let store_root = self.store.root().map(|p| p.to_path_buf());
                let payload = v.clone();
                spawn_bg("replace-in-files", move || {
                    crate::workspace_find::replace_from_payload(&payload, &crate::workspace_find::Caps::default(),
                        &crate::appio::ensure_single_link,
                        &|p: &str, t: &str| { crate::appstore::write_backup(store_root.as_deref(), p, t) })
                });
                BridgeOutcome::Deferred
            }
            "readLines" => {
                if v.get("log").is_some() { return self.start_log_work(&v, false); }
                let path = v["path"].as_str().unwrap_or("").to_string();
                let encoding = v["encoding"].as_str().map(|s| s.to_string());
                let start = v["startLine"].as_u64().unwrap_or(1);
                let count = v["count"].as_u64().unwrap_or(500);
                spawn_bg("read-lines", move || {
                    match crate::large::read_lines(&path, encoding.as_deref(), start, count) {
                        Ok(w) => crate::large::outbound_lines_read(&path, w.start_line, w.count, w.total_lines, &w.text),
                        Err(e) => crate::large::outbound_file_io_error("readLines", &e),
                    }
                });
                BridgeOutcome::Deferred
            }
            "writeSlice" => {
                let path = v["path"].as_str().unwrap_or("").to_string();
                let encoding = v["encoding"].as_str().map(|s| s.to_string());
                let start = v["startLine"].as_u64().unwrap_or(1);
                let end = v["endLine"].as_u64().unwrap_or(1);
                let total_before = v["totalLinesBefore"].as_u64().unwrap_or(0);
                let text = v["text"].as_str().unwrap_or("").to_string();
                spawn_bg("write-slice", move || {
                    match crate::large::write_slice(&path, encoding.as_deref(), start, end, total_before, &text) {
                        Ok(total) => crate::large::outbound_slice_saved(&path, total),
                        Err(e) => crate::large::outbound_file_io_error("slice", &e),
                    }
                });
                BridgeOutcome::Deferred
            }
            "searchFile" => {
                let path = v["path"].as_str().unwrap_or("").to_string();
                let encoding = v["encoding"].as_str().map(|s| s.to_string());
                let seq = v["seq"].as_i64().unwrap_or(0);
                match crate::large::parse_conditions(&v) {
                    Ok(conds) => {
                        SEARCH_SEQ.store(seq, std::sync::atomic::Ordering::Release);
                        spawn_bg("search-file", move || {
                            let p_ev = path.clone();
                            let mut on_event = move |ev: crate::large::SearchEvent| -> bool {
                                if SEARCH_SEQ.load(std::sync::atomic::Ordering::Acquire) != seq { return false; }
                                match ev {
                                    crate::large::SearchEvent::Progress { scanned, hits, scanned_bytes, total_bytes } => {
                                        post_to_ui(crate::large::outbound_search_progress(&p_ev, seq, scanned, hits, scanned_bytes, total_bytes))
                                    }
                                    crate::large::SearchEvent::Batch(lines) => post_to_ui(crate::large::outbound_search_result(&p_ev, seq, &lines, false, false)),
                                }
                                true
                            };
                            let outcome = crate::large::search_file(&path, encoding.as_deref(), &conds, &mut on_event);
                            if SEARCH_SEQ.load(std::sync::atomic::Ordering::Acquire) != seq { return String::new(); }
                            match outcome {
                                Ok(crate::large::SearchOutcome::Done { rest, truncated }) => {
                                    crate::large::outbound_search_result(&path, seq, &rest, truncated, true)
                                }
                                Ok(crate::large::SearchOutcome::Cancelled) => String::new(),
                                Err(e) => { post_to_ui(crate::large::outbound_file_io_error("search", &e)); String::new() }
                            }
                        });
                        BridgeOutcome::Deferred
                    }
                    Err(e) => {
                        if std::env::var("CRABPAD_DIAG_BRIDGE").is_ok() { println!("diag-bridge: searchFile 条件非法，静默丢弃：{e}"); }
                        BridgeOutcome::Silent
                    }
                }
            }
            "searchFileExtract" => {
                let path = v["path"].as_str().unwrap_or("").to_string();
                let encoding = v["encoding"].as_str().map(|s| s.to_string());
                match crate::large::parse_conditions(&v) {
                    Ok(conds) => {
                        spawn_bg("search-extract", move || {
                            match crate::large::extract_matched_lines(&path, encoding.as_deref(), &conds) {
                                Ok(r) => crate::large::outbound_search_extract_result(&path, &r.text, r.hits, r.truncated),
                                Err(e) => crate::large::outbound_file_io_error("extract", &e),
                            }
                        });
                        BridgeOutcome::Deferred
                    }
                    Err(e) => {
                        if std::env::var("CRABPAD_DIAG_BRIDGE").is_ok() { println!("diag-bridge: searchFileExtract 条件非法，静默丢弃：{e}"); }
                        BridgeOutcome::Silent
                    }
                }
            }
            "readImage" => {
                let path = v["path"].as_str().unwrap_or("").to_string();
                spawn_bg("read-image", move || match crate::large::read_image(&path) {
                    Ok(url) => crate::large::outbound_image_data(&path, &url, None),
                    Err(e) => crate::large::outbound_image_data(&path, "", Some(&e)),
                });
                BridgeOutcome::Deferred
            }
            "imagePaste" => {
                let data = v["dataBase64"].as_str().unwrap_or("").to_string();
                let md_path = v["mdPath"].as_str().map(|s| s.to_string());
                match md_path {
                    None => BridgeOutcome::Reply(crate::large::outbound_image_paste_failed("请先保存文件，再粘贴截图")),
                    Some(md) => BridgeOutcome::Reply(match crate::large::save_pasted_image(&md, &data) {
                        Ok(rel) => crate::large::outbound_image_pasted(&rel), Err(e) => crate::large::outbound_image_paste_failed(&e),
                    }),
                }
            }
            "formatTextReq" => {
                let req_id = match v.get("reqId").and_then(serde_json::Value::as_i64) {
                    Some(id) if id > 0 => id, _ => return BridgeOutcome::Silent,
                };
                let format = match v.get("format").and_then(serde_json::Value::as_str) {
                    Some(f @ ("json" | "sql" | "markdown" | "xml")) => f.to_string(), _ => return BridgeOutcome::Silent,
                };
                let action = match v.get("action").and_then(serde_json::Value::as_str) {
                    Some(a @ ("format" | "minify" | "escape" | "unescape")) => a.to_string(), _ => return BridgeOutcome::Silent,
                };
                if matches!(action.as_str(), "minify" | "escape" | "unescape") && format != "json" { return BridgeOutcome::Silent; }
                let Some(text) = v.get("text").and_then(serde_json::Value::as_str).map(str::to_string) else { return BridgeOutcome::Silent };
                spawn_bg("format-text", move || {
                    match crate::format::dispatch_format(&format, &action, &text) {
                        Ok(formatted) => serde_json::json!({ "t": "formatTextResp", "reqId": req_id, "text": formatted }).to_string(),
                        Err(e) => serde_json::json!({ "t": "formatTextResp", "reqId": req_id, "text": "", "error": e }).to_string(),
                    }
                });
                BridgeOutcome::Deferred
            }
            "pickFolder" => {
                let picked = appio::open_dir_dialog("选择文件夹").map(|p| p.to_string_lossy().into_owned());
                BridgeOutcome::Reply(serde_json::json!({ "t": "folderPicked", "path": picked }).to_string())
            }
            "diffPick" => {
                let picked = match v.get("path").and_then(serde_json::Value::as_str).filter(|s| !s.is_empty()) {
                    Some(p) => Some(std::path::PathBuf::from(p)), None => appio::open_dialog(),
                };
                match picked {
                    None => BridgeOutcome::Reply(r#"{"t":"diffCancelled"}"#.to_string()),
                    Some(p) => {
                        let path_str = p.to_string_lossy().into_owned();
                        spawn_bg("diff-pick", move || {
                            let meta = match std::fs::metadata(&path_str) {
                                Ok(m) => m,
                                Err(e) => return serde_json::json!({ "t": "fileIOError", "op": "diff", "error": format!("无法读取文件元数据：{e}") }).to_string(),
                            };
                            if meta.len() > appio::MAX_OPEN_BYTES {
                                return serde_json::json!({ "t": "fileIOError", "op": "diff",
                                    "error": format!("文件过大（>{} MB），不支持对比", appio::MAX_OPEN_BYTES / 1024 / 1024), }).to_string();
                            }
                            match std::fs::read(&path_str) {
                                Ok(bytes) => {
                                    let (text, enc) = appio::detect_and_decode(&bytes);
                                    let encoding = if enc == "UTF-8 BOM" { "UTF-8" } else { enc };
                                    let ext = Path::new(&path_str).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
                                    let format = file_format_display(&ext);
                                    serde_json::json!({ "t": "diffLoaded", "path": path_str, "text": text, "encoding": encoding, "format": format }).to_string()
                                }
                                Err(e) => serde_json::json!({ "t": "fileIOError", "op": "diff", "error": format!("读取失败：{e}") }).to_string(),
                            }
                        });
                        BridgeOutcome::Deferred
                    }
                }
            }
            "runCommand" => {
                let Some(cmd) = v.get("command").and_then(serde_json::Value::as_str).filter(|s| !s.trim().is_empty()) else {
                    return BridgeOutcome::Silent;
                };
                match appio::run_command_detached(cmd) {
                    Ok(()) => BridgeOutcome::Reply(serde_json::json!({ "t": "runCommandResult", "ok": true }).to_string()),
                    Err(e) => BridgeOutcome::Reply(serde_json::json!({ "t": "runCommandResult", "ok": false, "error": e }).to_string()),
                }
            }
            "memInfo" => match crate::mem::sample_self() {
                Some(m) => BridgeOutcome::Reply(serde_json::json!({
                    "t": "memInfoResult", "hostWS": m.ws, "hostPriv": m.priv_bytes, "webWS": 0, "webPriv": 0, "webProcCount": 0,
                }).to_string()),
                None => BridgeOutcome::Reply(serde_json::json!({ "t": "memInfoResult", "error": "无法读取当前进程内存快照" }).to_string()),
            },
            "memRelease" => {
                let (released, failed) = crate::mem::release_working_sets();
                BridgeOutcome::Reply(serde_json::json!({ "t": "memReleaseResult", "ok": true, "releasedProc": released, "failedProc": failed }).to_string())
            }
            "licenseNotices" => {
                let app_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf()));
                BridgeOutcome::Reply(license_notices_reply(app_dir.as_deref()).to_string())
            }
            "cacheInfo" => {
                let udf_path = self.store.cache_udf_path();
                let active_dir = self.store.active_udf();
                let portable = crate::appstore::is_portable();
                let restart_needed = udf_path.is_some();
                spawn_bg("cache-info", move || {
                    let size_bytes = active_dir.as_deref().and_then(|d| crate::appstore::dir_size_capped(d, 50_000)).map(|n| n as i64).unwrap_or(-1);
                    serde_json::json!({ "t": "cacheInfoResult", "udfPath": udf_path, "sizeBytes": size_bytes, "portable": portable, "restartNeeded": restart_needed }).to_string()
                });
                BridgeOutcome::Deferred
            }
            "cacheSetUdf" => {
                let Some(path) = v.get("path").and_then(serde_json::Value::as_str).filter(|s| !s.trim().is_empty()) else { return BridgeOutcome::Silent };
                if crate::appstore::is_portable() {
                    return BridgeOutcome::Reply(serde_json::json!({ "t": "cacheSetDone", "restartNeeded": false, "error": "便携模式下缓存位置固定为程序目录 Data\\Cache" }).to_string());
                }
                let p = Path::new(path);
                if !p.is_absolute() {
                    return BridgeOutcome::Reply(serde_json::json!({ "t": "cacheSetDone", "restartNeeded": false, "error": "缓存位置须为绝对路径" }).to_string());
                }
                if let Err(e) = crate::appstore::probe_writable(p) {
                    return BridgeOutcome::Reply(serde_json::json!({ "t": "cacheSetDone", "restartNeeded": false, "error": e }).to_string());
                }
                self.store.set_cache_udf_path(Some(path));
                self.store.persist();
                BridgeOutcome::Reply(serde_json::json!({ "t": "cacheSetDone", "restartNeeded": true }).to_string())
            }
            "cacheBrowse" => {
                let picked = appio::open_dir_dialog("选择缓存目录").map(|p| p.to_string_lossy().into_owned());
                BridgeOutcome::Reply(serde_json::json!({ "t": "cachePicked", "path": picked }).to_string())
            }
            "cacheClean" => {
                self.store.set_cache_clean_on_exit(true);
                self.store.persist();
                BridgeOutcome::Reply(r#"{"t":"cacheCleanScheduled"}"#.to_string())
            }
            "portableSet" => {
                let Some(enabled) = v.get("enabled").and_then(serde_json::Value::as_bool) else { return BridgeOutcome::Silent };
                let res = self.store.set_portable_mode(enabled);
                match res {
                    Ok(()) => BridgeOutcome::Reply(serde_json::json!({ "t": "portableSetDone", "restartNeeded": true }).to_string()),
                    Err(e) => BridgeOutcome::Reply(serde_json::json!({ "t": "portableSetDone", "restartNeeded": false, "error": e }).to_string()),
                }
            }
            "pluginSetEnabled" => {
                let Some(id) = v.get("id").and_then(serde_json::Value::as_str) else { return BridgeOutcome::Silent };
                if !crate::plugins::is_valid_plugin_id(id) { return BridgeOutcome::Silent; }
                let Some(enabled) = v.get("enabled").and_then(serde_json::Value::as_bool) else { return BridgeOutcome::Silent };
                self.store.set_plugin_enabled(id, enabled);
                self.store.persist();
                BridgeOutcome::Reply(serde_json::json!({ "t": "pluginSetEnabledResult", "ok": true }).to_string())
            }
            "pluginUninstall" => {
                let Some(id) = v.get("id").and_then(serde_json::Value::as_str) else { return BridgeOutcome::Silent };
                if !crate::plugins::is_valid_plugin_id(id) { return BridgeOutcome::Silent; }
                let res = match self.store.root() {
                    Some(root) => crate::plugins::remove_plugin_dir(&root.join("plugins"), id), None => Err("无法定位数据目录".to_string()),
                };
                match res {
                    Ok(()) => BridgeOutcome::Reply(serde_json::json!({ "t": "pluginUninstallResult", "ok": true }).to_string()),
                    Err(e) => BridgeOutcome::Reply(serde_json::json!({ "t": "pluginUninstallResult", "ok": false, "error": e }).to_string()),
                }
            }
            "meetingModeOn" => { self.meeting_mode = true; BridgeOutcome::Reply(self.meeting_action("modeOn", true, None)) }
            "meetingModeOff" => {
                if !self.meeting.as_ref().map(|s| s.phase.is_active()).unwrap_or(false) { self.stop_recording(); }
                self.meeting_mode = false;
                BridgeOutcome::Reply(self.meeting_action("modeOff", true, None))
            }
            "meetingCreateDraft" => {
                let project = v.get("project").and_then(serde_json::Value::as_str).unwrap_or("").trim();
                if project.chars().count() > crate::meeting::MEETING_PROJECT_MAX { return BridgeOutcome::Silent; }
                let Some(title) = v.get("title").and_then(serde_json::Value::as_str).map(str::trim) else { return BridgeOutcome::Silent };
                if title.is_empty() || title.chars().count() > crate::meeting::MEETING_TITLE_MAX { return BridgeOutcome::Silent; }
                let Ok(participants) = crate::meeting::parse_participants(v.get("participants")) else { return BridgeOutcome::Silent };
                BridgeOutcome::Reply(self.meeting_create_draft(project, title, participants))
            }
            "meetingStartDraft" => match meeting_inbound_id(&v) { Some(id) => self.meeting_start_draft(&id), None => BridgeOutcome::Silent },
            "meetingUpdateParticipants" => {
                let Some(id) = meeting_inbound_id(&v) else { return BridgeOutcome::Silent };
                let Ok(participants) = crate::meeting::parse_participants(v.get("participants")) else { return BridgeOutcome::Silent };
                BridgeOutcome::Reply(self.meeting_update_participants(&id, participants))
            }
            "meetingPause" => self.meeting_ev(crate::meeting::MeetingEv::Pause, "pause"),
            "meetingResume" => self.meeting_ev(crate::meeting::MeetingEv::Resume, "resume"),
            "meetingStop" => self.meeting_ev(crate::meeting::MeetingEv::Stop, "stop"),
            "meetingCancel" => self.meeting_ev(crate::meeting::MeetingEv::Cancel, "cancel"),
            "meetingStatus" => BridgeOutcome::Reply(self.meeting_status_reply()),
            "meetingNotes" => {
                let Some(text) = v.get("text").and_then(serde_json::Value::as_str) else { return BridgeOutcome::Silent };
                BridgeOutcome::Reply(self.meeting_notes(text))
            }
            "meetingList" => BridgeOutcome::Reply(self.meeting_list_reply()),
            "meetingOpen" => {
                let Some(id) = v.get("id").and_then(serde_json::Value::as_str).map(str::trim) else { return BridgeOutcome::Silent };
                if id.is_empty() || id.chars().count() > crate::meeting::MEETING_ID_MAX { return BridgeOutcome::Silent; }
                self.meeting_open(id)
            }
            "meetingRename" => {
                let Some(title) = v.get("title").and_then(serde_json::Value::as_str) else { return BridgeOutcome::Silent };
                BridgeOutcome::Reply(self.meeting_rename(title))
            }
            "meetingRecordOn" => BridgeOutcome::Reply(self.meeting_record_on()),
            "meetingRecordOff" => BridgeOutcome::Reply(self.meeting_record_off()),
            "meetingUpdateTranscript" => {
                let Some(seq) = v.get("seq").and_then(serde_json::Value::as_u64) else { return BridgeOutcome::Silent };
                let (Some(speaker), Some(text)) = (v.get("speaker").and_then(serde_json::Value::as_str), v.get("text").and_then(serde_json::Value::as_str)) else { return BridgeOutcome::Silent };
                let Ok(seq) = u32::try_from(seq) else { return BridgeOutcome::Silent };
                self.meeting_update_transcript(seq, speaker, text)
            }
            "meetingArchive" => {
                let Some(id) = v.get("id").and_then(serde_json::Value::as_str) else { return BridgeOutcome::Silent };
                self.meeting_archive(id)
            }
            "meetingReveal" => {
                let Some(name) = v.get("name").and_then(serde_json::Value::as_str) else { return BridgeOutcome::Silent };
                BridgeOutcome::Reply(self.meeting_reveal(name))
            }
            "meetingAudioMerge" => BridgeOutcome::Reply(self.meeting_audio_merge()),
            "meetingSearch" => {
                let Some(query) = v.get("query").and_then(serde_json::Value::as_str) else { return BridgeOutcome::Silent };
                let Some(mode) = v.get("mode").and_then(serde_json::Value::as_str) else { return BridgeOutcome::Silent };
                if !matches!(mode, "lexical" | "semantic" | "hybrid") { return BridgeOutcome::Silent; }
                let project = v.get("project").and_then(serde_json::Value::as_str);
                let limit = v.get("limit").and_then(serde_json::Value::as_u64);
                BridgeOutcome::Reply(self.meeting_search(query, mode, project, limit))
            }
            "meetingRetrySeg" => {
                let (Some(id), Some(seq)) = (meeting_inbound_id(&v), v.get("seq").and_then(serde_json::Value::as_u64)) else { return BridgeOutcome::Silent };
                let Ok(seq) = u32::try_from(seq) else { return BridgeOutcome::Silent };
                BridgeOutcome::Reply(self.meeting_retry_seg(&id, seq))
            }
            "meetingImportAudio" => {
                let resume = v.get("resume").and_then(serde_json::Value::as_bool).unwrap_or(false);
                self.meeting_import_audio(resume)
            }
            "meetingTranscriptionCancel" => {
                let job_id = v.get("jobId").and_then(serde_json::Value::as_str).unwrap_or("").trim().to_string();
                BridgeOutcome::Reply(self.meeting_transcription_cancel(&job_id))
            }
            "meetingPlayAudio" => {
                let Some(name) = v.get("name").and_then(serde_json::Value::as_str) else { return BridgeOutcome::Silent };
                let seek = v.get("seekSample").and_then(serde_json::Value::as_u64);
                BridgeOutcome::Reply(self.meeting_play_audio(name, seek))
            }
            "meetingStopAudio" => BridgeOutcome::Reply(self.meeting_stop_audio()),
            "meetingSeekAudio" => {
                let Some(sample) = v.get("sample").and_then(serde_json::Value::as_u64) else { return BridgeOutcome::Silent };
                BridgeOutcome::Reply(self.meeting_seek_audio(sample))
            }
            "meetingTranslateSeg" => {
                let (Some(id), Some(seq)) = (meeting_inbound_id(&v), v.get("seq").and_then(serde_json::Value::as_u64)) else { return BridgeOutcome::Silent };
                let Ok(seq) = u32::try_from(seq) else { return BridgeOutcome::Silent };
                self.meeting_translate_seg(&id, seq)
            }
            "meetingSummarize" => {
                let Some(text) = v.get("text").and_then(serde_json::Value::as_str) else { return BridgeOutcome::Silent };
                let title = v.get("title").and_then(serde_json::Value::as_str);
                let participants = match v.get("participants") {
                    None | Some(serde_json::Value::Null) => None,
                    Some(serde_json::Value::Array(list)) => {
                        let mut names = Vec::with_capacity(list.len());
                        for item in list { match item.as_str() { Some(s) => names.push(s.to_string()), None => return BridgeOutcome::Silent } }
                        Some(names)
                    }
                    Some(_) => return BridgeOutcome::Silent,
                };
                self.meeting_summarize(text, title, participants)
            }
            "meetingSettingsGet" => BridgeOutcome::Reply(crate::meeting::out_settings_result(&self.meeting_settings_doc())),
            "meetingSettingsSet" => {
                let Some(patch) = v.get("patch").filter(|p| p.is_object()).cloned() else { return BridgeOutcome::Silent };
                let next = crate::meeting::merge_meeting_settings(&self.meeting_settings_doc(), &patch);
                let (persisted, migrate_to) = match self.persist_meeting_settings(&next) {
                    Ok(result) => result,
                    Err(e) => return BridgeOutcome::Replies(vec![crate::meeting::out_settings_result(&self.meeting_settings_doc()), self.meeting_action("settingsSet", false, Some(e))]),
                };
                self.queue_auto_migrate(migrate_to);
                let broadcast = crate::meeting::out_settings_result(&next);
                let reply = if persisted { self.meeting_action("settingsSet", true, None) } else {
                    self.meeting_action("settingsSet", false, Some("设置已生效但落盘失败（重启后可能丢失）"))
                };
                BridgeOutcome::Replies(vec![broadcast, reply])
            }
            "meetingProfilesGet" => BridgeOutcome::Reply(crate::meeting::out_profiles_result(&self.meeting_profiles())),
            "meetingProfileSave" => {
                let field = |key: &str| { v.get(key).and_then(serde_json::Value::as_str).map(str::to_string) };
                let (Some(name), Some(organization), Some(title), Some(contact)) = (field("name"), field("organization"), field("title"), field("contact")) else {
                    return BridgeOutcome::Silent;
                };
                let Some(profile) = crate::meeting::sanitize_profile_fields(&name, &organization, &title, &contact) else {
                    return BridgeOutcome::Reply(self.meeting_action("profileSave", false, Some("姓名不能为空")));
                };
                if self.store.root().is_none() { return BridgeOutcome::Reply(self.meeting_action("profileSave", false, Some("参会人档案库不可用"))); }
                let next = crate::meeting::upsert_profile(&self.meeting_profiles(), &profile);
                if !self.persist_meeting_profiles(next) { return BridgeOutcome::Reply(self.meeting_action("profileSave", false, Some("参会人档案写入失败"))); }
                BridgeOutcome::Replies(vec![crate::meeting::out_profiles_result(&self.meeting_profiles()), self.meeting_action("profileSave", true, None)])
            }
            "meetingProfileDelete" => {
                let Some(name) = v.get("name").and_then(serde_json::Value::as_str) else { return BridgeOutcome::Silent };
                if self.store.root().is_none() { return BridgeOutcome::Reply(self.meeting_action("profileDelete", false, Some("参会人档案库不可用"))); }
                let (next, deleted) = crate::meeting::remove_profile(&self.meeting_profiles(), name);
                if !deleted { return BridgeOutcome::Reply(self.meeting_action("profileDelete", false, Some("档案不存在"))); }
                if !self.persist_meeting_profiles(next) { return BridgeOutcome::Reply(self.meeting_action("profileDelete", false, Some("参会人档案写入失败"))); }
                BridgeOutcome::Replies(vec![crate::meeting::out_profiles_result(&self.meeting_profiles()), self.meeting_action("profileDelete", true, None)])
            }
            "meetingStorageMigrate" => {
                let Some(target) = self.meeting_root() else { return BridgeOutcome::Reply(crate::meeting::out_storage_migrate_result(false, true, &serde_json::json!([]))) };
                if let Some(s) = self.meeting.as_ref() {
                    if s.phase.is_active() { return BridgeOutcome::Reply(crate::meeting::out_storage_migrate_result(false, true, &serde_json::json!([]))); }
                }
                // 手动路径的忙位拒绝也要回包；自动路径由 started 决定是否保留 pending。
                self.meeting_storage_migrate(&target).0
            }
            _ => BridgeOutcome::Silent,
        }
    }
}

/// 第三方许可清单回包：读取 exe 同级 `third-party/NOTICES.md`（`npm run release` 在打包时从依赖图
/// 生成，帮助菜单「第三方许可」展示）。随包未携带或读取失败时 ok=false 带 error——对话框如实提示，
/// 不伪造内容；开发态（裸 exe）因此恒为 ok=false，属仓库事实而非故障。
pub(super) fn license_notices_reply(app_dir: Option<&std::path::Path>) -> serde_json::Value {
    let Some(dir) = app_dir else {
        return serde_json::json!({ "t": "licenseNoticesResult", "ok": false, "error": "无法定位程序目录" });
    };
    let file = dir.join("third-party").join("NOTICES.md");
    match std::fs::read_to_string(&file) {
        Ok(text) if text.trim().is_empty() => serde_json::json!({
            "t": "licenseNoticesResult", "ok": false, "error": format!("第三方许可清单为空：{}", file.display()),
        }),
        Ok(text) => serde_json::json!({ "t": "licenseNoticesResult", "ok": true, "text": text }),
        Err(e) => serde_json::json!({
            "t": "licenseNoticesResult", "ok": false, "error": format!("未携带第三方许可清单（{}）：{e}", file.display()),
        }),
    }
}

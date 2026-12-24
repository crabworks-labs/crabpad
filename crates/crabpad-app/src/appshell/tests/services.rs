use super::*;

#[test]
fn bridge_ready_replies_init() {
    let mut app = AppShell::new(None);
    let r = bridge_cmd(&mut app, r#"{"t":"ready"}"#).expect("ready 应回包");
    assert_eq!(r, r#"{"t":"init","ok":true}"#);
}

#[test]
fn bridge_unknown_command_is_silent() {
    let mut app = AppShell::new(None);
    assert!(bridge_cmd(&mut app, r#"{"t":"definitelyNotACommand"}"#).is_none());
    assert!(bridge_cmd(&mut app, r#"{"noT":1}"#).is_none());
    assert!(bridge_cmd(&mut app, "not json at all").is_none());
}

#[test]
fn bridge_session_save_is_fire_and_forget() {
    let mut app = AppShell::new(None);
    let raw = r#"{"t":"sessionSave","tabs":[{"path":"C:\\a.txt","dirty":false}],"active":0}"#;
    assert!(bridge_cmd(&mut app, raw).is_none(), "不应回包");
    assert!(app.pending_session.is_some(), "应暂存快照");
}

#[test]
fn bridge_recent_files_replies_empty_list() {
    let mut app = AppShell::new(None);
    let r = bridge_cmd(&mut app, r#"{"t":"recentFiles"}"#).expect("应回包");
    assert!(r.contains("recentFiles"), "r={r}");
    assert!(r.contains("\"files\":[]"), "r={r}");
}

#[test]
fn bridge_end_to_end_real_bundle_roundtrip() {
    let bundle = app_bundle();
    assert_app_bundle(&bundle);
    let mut chrome = VlineApp::new(&bundle);
    // 真实整壳挂载后会先发初始化消息（ready/settingsGet/recentFiles/pluginList 等）；
    // 本用例验证显式 ready → init 往返，先把初始化队列取走。
    let initial = chrome.take_outbound();
    assert!(!initial.is_empty(), "真实整壳挂载应发出初始化消息");
    {
        let host = chrome.host_mut_for_test();
        host.ctx.with(|ctx| {
            let _ = ctx.eval::<(), _>(
                "globalThis.__recv = [];\
                     chrome.webview.addEventListener('message', function (ev) { __recv.push(ev.data) });\
                     chrome.webview.postMessage({t:'ready'});".as_bytes().to_vec(),
            );
        });
    }
    let msgs = chrome.take_outbound();
    assert_eq!(msgs.len(), 1, "应取到 1 条出站消息: {msgs:?}");
    assert!(msgs[0].contains("\"t\":\"ready\""), "msg={}", msgs[0]);
    let mut app = AppShell::new(None);
    let reply = bridge_cmd(&mut app, &msgs[0]).expect("ready 应回 init");
    let fired = chrome.push_host(&reply);
    assert!(fired >= 1, "回包应派发到 JS 监听器，实际 {fired}");
    let seen: String = {
        let host = chrome.host_mut_for_test();
        host.ctx.with(|ctx| {
            ctx.eval::<String, _>("JSON.stringify(__recv)".as_bytes().to_vec()).unwrap_or_default()
        })
    };
    assert!(seen.contains("\"t\":\"init\""), "JS 应收到 init: {seen}");
    assert!(seen.contains("\"ok\":true"), "JS 应收到 ok:true: {seen}");
}

#[test]
fn bridge_read_lines_returns_window() {
    let dir = std::env::temp_dir().join(format!("crabpad-br-rl-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("big.txt");
    std::fs::write(&p, "l1\nl2\nl3\nl4\nl5\n").unwrap();
    let mut app = AppShell::new(None);
    let raw = json!({
        "t": "readLines", "path": p.to_string_lossy(),
        "encoding": "UTF-8", "startLine": 2, "count": 2,
    }).to_string();
    let msgs = bridge_cmds(&mut app, &raw);
    assert_eq!(msgs.len(), 1, "readLines 恰一回包: {msgs:?}");
    let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
    assert_eq!(v["t"], "linesRead");
    assert_eq!(v["startLine"].as_u64(), Some(2));
    assert_eq!(v["count"].as_u64(), Some(2));
    assert_eq!(v["totalLines"].as_u64(), Some(5));
    assert_eq!(v["text"], "l2\nl3");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn bridge_write_slice_round_trip() {
    let dir = std::env::temp_dir().join(format!("crabpad-br-ws-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("big.txt");
    std::fs::write(&p, "l1\nl2\nl3\nl4\nl5\n").unwrap();
    let mut app = AppShell::new(None);
    let raw = json!({
        "t": "writeSlice", "path": p.to_string_lossy(), "encoding": "UTF-8",
        "startLine": 2, "endLine": 3, "totalLinesBefore": 5, "text": "X\nY\nZ",
    }).to_string();
    let msgs = bridge_cmds(&mut app, &raw);
    assert_eq!(msgs.len(), 1, "writeSlice 恰一回包: {msgs:?}");
    let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
    assert_eq!(v["t"], "sliceSaved");
    assert_eq!(v["totalLines"].as_u64(), Some(6), "5 - 2 + 3");
    assert_eq!(std::fs::read_to_string(&p).unwrap(), "l1\nX\nY\nZ\nl4\nl5\n");
    let bad = json!({
        "t": "writeSlice", "path": p.to_string_lossy(), "encoding": "UTF-8",
        "startLine": 1, "endLine": 1, "totalLinesBefore": 999, "text": "q",
    }).to_string();
    let emsgs = bridge_cmds(&mut app, &bad);
    assert_eq!(emsgs.len(), 1, "writeSlice 错误恰一回包: {emsgs:?}");
    let ev: serde_json::Value = serde_json::from_str(&emsgs[0]).unwrap();
    assert_eq!(ev["t"], "fileIOError");
    assert_eq!(ev["op"], "slice");
    assert!(ev["error"].as_str().unwrap().contains("行数已变化"), "{ev}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn bridge_search_file_streams_batches_then_done() {
    let dir = std::env::temp_dir().join(format!("crabpad-br-sf-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("big.log");
    let mut body = String::new();
    for i in 1..=50u64 {
        if i % 10 == 0 {
            body.push_str(&format!("ERROR line {i}\n"));
        } else {
            body.push_str(&format!("ok line {i}\n"));
        }
    }
    std::fs::write(&p, &body).unwrap();
    let mut app = AppShell::new(None);
    let raw = json!({
        "t": "searchFile", "seq": 7, "path": p.to_string_lossy(), "encoding": "UTF-8",
        "conditions": [{ "connector": null, "rule": "contains", "text": "ERROR", "caseSensitive": false }],
    }).to_string();
    let msgs = bridge_cmds(&mut app, &raw);
    assert!(msgs.len() >= 2, "首命中急送 + 终包 ≥ 2 条: {msgs:?}");
    let first: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
    assert_eq!(first["t"], "searchResult");
    assert_eq!(first["done"].as_bool(), Some(false));
    assert_eq!(first["seq"].as_i64(), Some(7));
    assert_eq!(first["lines"].as_array().unwrap().len(), 1, "首命中单条急送");
    let last: serde_json::Value = serde_json::from_str(msgs.last().unwrap()).unwrap();
    assert_eq!(last["done"].as_bool(), Some(true));
    assert_eq!(last["truncated"].as_bool(), Some(false));
    let mut all: Vec<u64> = Vec::new();
    for m in &msgs {
        let v: serde_json::Value = serde_json::from_str(m).unwrap();
        if v["t"] == "searchResult" {
            all.extend(v["lines"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap()));
        }
    }
    all.sort_unstable();
    assert_eq!(all, vec![10, 20, 30, 40, 50]);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn bridge_search_cancel_scopes_workspace_search_by_preview_id() {
    let _guard = BG_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let cancel = start_search_in_files(Some(73));
    let mut app = AppShell::new(None);
    let default = app.bridge_command(r#"{"t":"searchCancel"}"#);
    let default_kept_workspace_scan = !cancel.load(std::sync::atomic::Ordering::Acquire);
    let scoped = app.bridge_command(r#"{"t":"searchCancel","scope":"inFiles","previewId":73}"#);
    let scoped_cancelled_workspace_scan = cancel.load(std::sync::atomic::Ordering::Acquire);
    finish_search_in_files(&cancel);

    assert!(matches!(default, BridgeOutcome::Silent));
    assert!(default_kept_workspace_scan, "旧 searchCancel 仍只取消大文件搜索");
    assert!(matches!(scoped, BridgeOutcome::Silent));
    assert!(scoped_cancelled_workspace_scan, "inFiles scope 应按 previewId 取消扫描");
}

#[test]
fn bridge_search_cancel_silent_and_extract_full_lines() {
    let dir = std::env::temp_dir().join(format!("crabpad-br-se-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("big.log");
    std::fs::write(&p, "hit 甲\nmiss\nhit 乙\n").unwrap();
    let mut app = AppShell::new(None);
    assert!(bridge_cmds(&mut app, r#"{"t":"searchCancel"}"#).is_empty(), "searchCancel 不回包");
    let raw = json!({
        "t": "searchFileExtract", "path": p.to_string_lossy(), "encoding": "UTF-8",
        "conditions": [{ "connector": null, "rule": "contains", "text": "hit", "caseSensitive": false }],
    }).to_string();
    let msgs = bridge_cmds(&mut app, &raw);
    assert_eq!(msgs.len(), 1);
    let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
    assert_eq!(v["t"], "searchExtractResult");
    assert_eq!(v["text"], "hit 甲\nhit 乙");
    assert_eq!(v["hits"].as_u64(), Some(2));
    assert_eq!(v["truncated"].as_bool(), Some(false));
    let bad = json!({
        "t": "searchFile", "seq": 1, "path": p.to_string_lossy(), "encoding": "UTF-8",
        "conditions": [{ "rule": "regex", "text": "x" }],
    }).to_string();
    assert!(bridge_cmds(&mut app, &bad).is_empty(), "非法 conditions 不回包");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn bridge_read_image_and_image_paste() {
    let dir = std::env::temp_dir().join(format!("crabpad-br-img-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let png = dir.join("i.png");
    std::fs::write(&png, [0x89u8, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]).unwrap();
    let md = dir.join("doc.md");
    std::fs::write(&md, "# x").unwrap();
    let mut app = AppShell::new(None);
    let raw = json!({ "t": "readImage", "path": png.to_string_lossy() }).to_string();
    let msgs = bridge_cmds(&mut app, &raw);
    assert_eq!(msgs.len(), 1);
    let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
    assert_eq!(v["t"], "imageData");
    assert!(v["dataUrl"].as_str().unwrap().starts_with("data:image/png;base64,"), "{v}");
    assert!(v.get("error").is_none(), "成功不带 error 键");
    let miss = json!({ "t": "readImage", "path": dir.join("nope.png").to_string_lossy() }).to_string();
    let emsgs = bridge_cmds(&mut app, &miss);
    let ev: serde_json::Value = serde_json::from_str(&emsgs[0]).unwrap();
    assert_eq!(ev["dataUrl"], "");
    assert!(ev["error"].as_str().unwrap().contains("无法读取"), "{ev}");
    let nullmd = json!({ "t": "imagePaste", "dataBase64": "AAAA", "mdPath": null }).to_string();
    let nmsgs = bridge_cmds(&mut app, &nullmd);
    let nv: serde_json::Value = serde_json::from_str(&nmsgs[0]).unwrap();
    assert_eq!(nv["t"], "imagePasteFailed");
    assert!(nv["error"].as_str().unwrap().contains("先保存"), "{nv}");
    let b64 = crate::large::base64_encode(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]);
    let ok = json!({ "t": "imagePaste", "dataBase64": b64, "mdPath": md.to_string_lossy() }).to_string();
    let omsgs = bridge_cmds(&mut app, &ok);
    let ov: serde_json::Value = serde_json::from_str(&omsgs[0]).unwrap();
    assert_eq!(ov["t"], "imagePasted");
    let rel = ov["path"].as_str().unwrap();
    assert!(rel.starts_with("assets/") && rel.ends_with(".png"), "{rel}");
    assert!(dir.join(rel.replace('/', "\\")).exists(), "落盘文件应存在");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn bridge_format_text_req_all_formats_and_guards() {
    let mut app = AppShell::new(None);
    let msgs = bridge_cmds(&mut app,
        &json!({"t": "formatTextReq", "reqId": 11, "format": "json", "action": "format", "text": "{\"a\":1}"}).to_string());
    assert_eq!(msgs.len(), 1);
    let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
    assert_eq!(v["t"], "formatTextResp");
    assert_eq!(v["reqId"], 11);
    assert_eq!(v["text"], "{\n  \"a\": 1\n}");
    assert!(v.get("error").is_none());
    let msgs = bridge_cmds(&mut app,
        &json!({"t": "formatTextReq", "reqId": 12, "format": "json", "action": "escape", "text": "{\n  \"a\": 1\n}"}).to_string());
    let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
    assert_eq!(v["text"], r#""{\"a\":1}""#);
    let msgs = bridge_cmds(&mut app,
        &json!({"t": "formatTextReq", "reqId": 13, "format": "sql", "action": "format", "text": "select a from t where x=1"}).to_string());
    let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
    assert_eq!(v["text"], "SELECT a\nFROM t\nWHERE x = 1");
    let msgs = bridge_cmds(&mut app,
        &json!({"t": "formatTextReq", "reqId": 14, "format": "xml", "action": "format", "text": "<a/><b>"}).to_string());
    let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
    assert_eq!(v["reqId"], 14);
    assert_eq!(v["text"], "");
    assert!(v["error"].as_str().unwrap().contains("XML"));
    assert!(bridge_cmds(&mut app,
        &json!({"t": "formatTextReq", "reqId": 0, "format": "json", "action": "format", "text": "{}"}).to_string()).is_empty());
    assert!(bridge_cmds(&mut app,
        &json!({"t": "formatTextReq", "reqId": 15, "format": "sql", "action": "minify", "text": "select 1"}).to_string()).is_empty());
}

#[test]
fn license_notices_read_the_bundled_inventory_or_report_its_absence() {
    use super::super::bridge::license_notices_reply;
    let dir = std::env::temp_dir().join(format!("crabpad-br-license-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("third-party")).unwrap();
    // No inventory next to the executable: ok=false with an attributable reason, never a fake text.
    let missing = license_notices_reply(Some(&dir));
    assert_eq!(missing["t"], "licenseNoticesResult");
    assert_eq!(missing["ok"], false);
    assert!(missing["error"].as_str().unwrap().contains("NOTICES.md"));
    assert!(missing["text"].is_null());
    assert_eq!(license_notices_reply(None)["ok"], false);
    // An empty inventory is a packaging accident, not a pass.
    std::fs::write(dir.join("third-party").join("NOTICES.md"), "  \n").unwrap();
    assert_eq!(license_notices_reply(Some(&dir))["ok"], false);
    // The real inventory text is passed through verbatim.
    let text = "# Third-party original license materials\n\n- npm naive-ui@2.45.3: MIT\n";
    std::fs::write(dir.join("third-party").join("NOTICES.md"), text).unwrap();
    let present = license_notices_reply(Some(&dir));
    assert_eq!(present["ok"], true);
    assert_eq!(present["text"].as_str().unwrap(), text);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bridge_mem_run_diff_cache_portable_plugin_contracts() {
    let dir = std::env::temp_dir().join(format!("crabpad-br-a20-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut app = AppShell::new(None).with_store(crate::appstore::AppStore::at(Some(dir.clone())));
    let msgs = bridge_cmds(&mut app, r#"{"t":"memInfo"}"#);
    let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
    assert_eq!(v["t"], "memInfoResult");
    assert!(v["hostWS"].as_u64().unwrap() > 0);
    assert_eq!(v["webWS"], 0);
    assert_eq!(v["webProcCount"], 0);
    let msgs = bridge_cmds(&mut app, r#"{"t":"memRelease"}"#);
    let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
    assert_eq!(v["t"], "memReleaseResult");
    assert_eq!(v["ok"], true);
    assert_eq!(v["releasedProc"], 1);
    // 第三方许可：桥命令永远回包；是否携带清单由 exe 同级 third-party/NOTICES.md 决定。
    let msgs = bridge_cmds(&mut app, r#"{"t":"licenseNotices"}"#);
    assert_eq!(msgs.len(), 1);
    let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
    assert_eq!(v["t"], "licenseNoticesResult");
    assert!(v["ok"].is_boolean());
    if v["ok"] == false {
        assert!(v["error"].as_str().unwrap().contains("第三方许可清单"));
    } else {
        assert!(v["text"].as_str().unwrap().contains("Third-party original license materials"));
    }
    assert!(bridge_cmds(&mut app, r#"{"t":"runCommand","command":"   "}"#).is_empty());
    let msgs = bridge_cmds(&mut app, r#"{"t":"runCommand","command":"Z:\\nonexistent_crabpad_bin_999.exe"}"#);
    let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
    assert_eq!(v["t"], "runCommandResult");
    assert_eq!(v["ok"], false);
    assert!(v["error"].as_str().unwrap().contains("无法启动命令"));
    let diff_file = dir.join("cmp.json");
    std::fs::write(&diff_file, r#"{"k":1}"#).unwrap();
    let msgs = bridge_cmds(&mut app, &json!({"t": "diffPick", "path": diff_file.to_string_lossy()}).to_string());
    let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
    assert_eq!(v["t"], "diffLoaded");
    assert_eq!(v["text"], r#"{"k":1}"#);
    assert_eq!(v["format"], "JSON");
    let msgs = bridge_cmds(&mut app, r#"{"t":"cacheSetUdf","path":"relative/path"}"#);
    let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
    assert_eq!(v["t"], "cacheSetDone");
    assert_eq!(v["restartNeeded"], false);
    assert!(v["error"].as_str().unwrap().contains("绝对路径"));
    let custom_udf = dir.join("my_cache");
    let msgs = bridge_cmds(&mut app, &json!({"t": "cacheSetUdf", "path": custom_udf.to_string_lossy()}).to_string());
    let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
    assert_eq!(v["t"], "cacheSetDone");
    assert_eq!(v["restartNeeded"], true);
    let msgs = bridge_cmds(&mut app, r#"{"t":"cacheInfo"}"#);
    let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
    assert_eq!(v["t"], "cacheInfoResult");
    assert_eq!(v["udfPath"].as_str(), Some(custom_udf.to_string_lossy().as_ref()));
    assert_eq!(v["sizeBytes"], 0);
    let msgs = bridge_cmds(&mut app, r#"{"t":"cacheClean"}"#);
    let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
    assert_eq!(v["t"], "cacheCleanScheduled");
    assert!(app.store.cache_clean_on_exit());
    let msgs = bridge_cmds(&mut app, r#"{"t":"portableSet","enabled":true}"#);
    let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
    assert_eq!(v["t"], "portableSetDone");
    assert_eq!(v["restartNeeded"], true);
    assert!(bridge_cmds(&mut app, r#"{"t":"pluginSetEnabled","id":"../bad","enabled":false}"#).is_empty());
    let msgs = bridge_cmds(&mut app, r#"{"t":"pluginSetEnabled","id":"crabpad-lang-json","enabled":false}"#);
    let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
    assert_eq!(v["t"], "pluginSetEnabledResult");
    assert_eq!(v["ok"], true);
    assert!(!app.store.plugin_enabled("crabpad-lang-json"));
    let msgs = bridge_cmds(&mut app, r#"{"t":"pluginUninstall","id":"crabpad-lang-json"}"#);
    let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
    assert_eq!(v["t"], "pluginUninstallResult");
    assert_eq!(v["ok"], false);
    assert!(v["error"].as_str().unwrap().contains("系统内置插件"));
    let user_plg = dir.join("plugins").join("crabpad-user-demo");
    std::fs::create_dir_all(&user_plg).unwrap();
    let msgs = bridge_cmds(&mut app, r#"{"t":"pluginUninstall","id":"crabpad-user-demo"}"#);
    let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
    assert_eq!(v["t"], "pluginUninstallResult");
    assert_eq!(v["ok"], true);
    assert!(!user_plg.exists());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn sdk_unified_base_roundtrip_on_appshell() {
    let bundle = app_bundle();
    assert_app_bundle(&bundle);
    let tmp_base = std::env::var_os("CRABPAD_TEST_TMP")
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::paths::target_dir().join("tmp"));
    let dir = tmp_base.join(format!("crabpad-sdk-unified-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let mut app = AppShell::new(None).with_store(crate::appstore::AppStore::at(Some(dir.clone())));
    app.sdk_kv_store = crabpad_runtime::host_api::KvStore::new(dir.join("sdk"));
    app.chrome = Some(VlineApp::new(&bundle));

    // 1. 验证单一 app.cjs 入口挂载了完整的 SDK 运行时 API，并在同一轮中派发 window + host 请求
    {
        let host = app.chrome.as_mut().unwrap().host_mut_for_test();
        host.ctx.with(|ctx| {
            ctx.eval::<(), _>(
                "globalThis.__sdkProbe = { events: [] };\
                 if (!globalThis.crabpad || !crabpad.window || !crabpad.store || !crabpad.app || !crabpad.events) {\
                     throw new Error('missing globalThis.crabpad SDK namespaces');\
                 }\
                 crabpad.events.listen('sdk:ping', function (ev) { __sdkProbe.events.push(ev); });\
                 crabpad.window.setTitle('CrabPad SDK Unified');\
                 crabpad.app.getInfo().then(function (info) { __sdkProbe.info = info; });\
                 crabpad.store.set('theme_token', { name: 'unified', rev: 1 }).then(function () { __sdkProbe.setOk = true; });\
                 crabpad.events.emit('sdk:ping', { n: 42 });".as_bytes().to_vec(),
            ).expect("JS SDK probe eval failed");
        });
    }

    app.sync_sdk_channels();
    assert_eq!(app.window_title, "CrabPad SDK Unified", "crabpad.window.setTitle 必须更新 AppShell 标题状态");
    assert!(dir.join("sdk").join("store.json").exists(), "crabpad.store.set 必须持久化到 sdk/store.json");

    // 2. 验证 Promise 回调和事件总线已送达，再发起 store.get 读回持久化值
    {
        let host = app.chrome.as_mut().unwrap().host_mut_for_test();
        host.ctx.with(|ctx| {
            ctx.eval::<(), _>(
                "crabpad.store.get('theme_token').then(function (val) { __sdkProbe.loaded = val; });"
                    .as_bytes()
                    .to_vec(),
            ).expect("JS store.get eval failed");
        });
    }
    app.sync_sdk_channels();

    let summary: String = {
        let host = app.chrome.as_mut().unwrap().host_mut_for_test();
        host.ctx.with(|ctx| {
            ctx.eval::<String, _>("JSON.stringify(__sdkProbe)".as_bytes().to_vec()).unwrap_or_default()
        })
    };
    let v: serde_json::Value = serde_json::from_str(&summary).expect("probe summary must be valid JSON");
    assert_eq!(v["info"]["identifier"], "com.crabpad.editor", "summary={summary}");
    assert_eq!(v["info"]["name"], "CrabPad", "summary={summary}");
    assert_eq!(v["setOk"], true, "summary={summary}");
    assert_eq!(v["loaded"]["name"], "unified", "summary={summary}");
    assert_eq!(v["loaded"]["rev"], 1, "summary={summary}");
    assert_eq!(v["events"][0]["payload"]["n"], 42, "summary={summary}");

    // 3. 验证老桥窗口控制命令已退役（全部走 SDK crabpad.window，而非双轨兼容）
    for retired in [
        r#"{"t":"windowMin"}"#,
        r#"{"t":"windowMax"}"#,
        r#"{"t":"windowDrag"}"#,
        r#"{"t":"windowClose"}"#,
    ] {
        assert!(bridge_cmd(&mut app, retired).is_none(), "retired command must not be dispatched: {retired}");
    }
    assert!(!app.force_exit, "retired windowClose must not trigger exit");

    // 4. 验证 SDK onCloseRequested 关闭拦截（先阻止关闭，再放行关闭）
    {
        let host = app.chrome.as_mut().unwrap().host_mut_for_test();
        host.ctx.with(|ctx| {
            ctx.eval::<(), _>(
                "globalThis.__blockClose = true;\
                 globalThis.__closeHits = 0;\
                 crabpad.window.onCloseRequested(function (ev) {\
                     __closeHits += 1;\
                     if (__blockClose) ev.preventDefault();\
                 });".as_bytes().to_vec(),
            ).expect("JS onCloseRequested setup failed");
        });
    }
    assert!(!app.request_sdk_close(), "onCloseRequested preventDefault 应阻止关闭");
    assert!(!app.force_exit, "被拦截后 force_exit 应保持 false");

    // 解除拦截后走 crabpad.window.close()，同步放行应落盘会话并置 force_exit = true
    {
        let host = app.chrome.as_mut().unwrap().host_mut_for_test();
        host.ctx.with(|ctx| {
            ctx.eval::<(), _>(
                "globalThis.__blockClose = false; crabpad.window.close();".as_bytes().to_vec(),
            ).expect("JS window.close eval failed");
        });
    }
    app.sync_sdk_channels();
    assert!(app.force_exit, "解除拦截后 crabpad.window.close() 应放行退出");
    assert!(app.pending_session.is_some(), "App.vue 的 onCloseRequested 放行前应已落盘会话快照");

    let _ = std::fs::remove_dir_all(&dir);
}

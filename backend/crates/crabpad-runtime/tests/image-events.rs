use crabpad_runtime::render::image::{Asset, ImageLoader, fit_asset};
use crabpad_runtime::vline::{VlineApp, sheet::ThemeKind};
use serde_json::{Value, json};
use std::sync::Arc;

fn fixture(source: &str) -> VlineApp {
    let source = serde_json::to_string(source).unwrap();
    VlineApp::from_source(&format!(r#"
        let ops = '', records = [], request = 1;
        const field = '\x1f', end = '\x1e';
        const op = (...parts) => {{ ops += parts.join(field) + end }};
        globalThis.VLINE = {{
          mount() {{
            op('c',1,'ROOT'); op('c',2,'img'); op('i',2,1,'-');
            op('p',2,'src',{source}); op('p',2,'__imageRequest',request);
            op('c',3,'label'); op('i',3,1,'-'); op('s',3,'waiting');
            return '';
          }},
          take() {{ const value=ops; ops=''; return value }},
          imageState(raw) {{
            for (const record of JSON.parse(raw)) {{
              records.push(record);
              if (record.status==='ready' || record.status==='failed') op('s',3,record.status);
            }}
            return '';
          }},
          probe() {{ return JSON.stringify(records) }},
          source(value) {{ op('p',2,'src',value); op('p',2,'__imageRequest',++request); return '' }},
          detach() {{ op('r',2); return '' }},
          unmount() {{ return '' }},
          diag() {{ return '{{"error":"","warn":""}}' }},
        }};
    "#), None, None)
}

fn records(app: &VlineApp) -> Vec<Value> {
    serde_json::from_str(&app.call_str_ret("probe")).unwrap()
}

fn register(app: &mut VlineApp) {
    app.tree_mut().resolve_native_styles(ThemeKind::Light, 100.0, 100.0);
    app.sync();
}

fn raster() -> Asset {
    Asset::Raster { w: 8, h: 4, rgba: Arc::from([255, 0, 0, 255].repeat(32)) }
}

#[test]
fn decoded_image_state_reaches_quickjs_and_replays_ui_changes_once() {
    let mut app = fixture("first.png");
    register(&mut app);
    let request = app.tree().images.take_requests().pop().unwrap();
    assert!(app.tree().images.complete(&request, Ok(fit_asset(raster(), 4))));
    let changed = app.sync();
    assert!(changed > 0, "image callback UI ops must be included in sync's changed count");
    assert_eq!(app.tree().get(3).unwrap().text, "ready");
    let log = records(&app);
    let result = log.last().expect("image state must reach actual QuickJS");
    assert_eq!(result["status"], "ready");
    assert_eq!(result["request"], 1);
    assert_eq!((result["width"].as_u64(), result["height"].as_u64()), (Some(8), Some(4)));
    assert_eq!(app.sync(), 0);
    assert_eq!(records(&app), log, "ordinary redraws cannot repeat an image event");
}

#[test]
fn source_change_and_unmount_exclude_old_image_completions() {
    let mut app = fixture("first.png");
    register(&mut app);
    let old = app.tree().images.take_requests().pop().unwrap();
    app.call_str("source", "second.png");
    register(&mut app);
    let current = app.tree().images.take_requests().into_iter().find(|r| r.src() == "second.png").unwrap();
    app.tree().images.complete(&old, Ok(raster()));
    app.sync();
    assert!(records(&app).iter().all(|r| r["status"] != "ready"), "old source must not finish the new element request");
    app.tree().images.complete(&current, Err("PNG: corrupt fixture".into()));
    app.sync();
    let log = records(&app);
    let failed = log.last().expect("failure state must be delivered");
    assert_eq!(failed["status"], "failed");
    assert_eq!(failed["request"], 2);
    assert_eq!(failed["error"], "PNG: corrupt fixture");
    app.call_str("source", "third.png");
    register(&mut app);
    let pending = app.tree().images.take_requests().pop().unwrap();
    app.call_void("detach");
    let before = records(&app);
    app.tree().images.complete(&pending, Ok(raster()));
    app.sync();
    assert_eq!(records(&app), before, "detached images cannot receive late completion");
}

#[test]
fn resource_generation_change_reloads_same_src_without_accepting_old_requests() {
    let mut app = fixture("same.png");
    register(&mut app);
    let old = app.tree().images.take_requests().pop().unwrap();
    app.tree().images.invalidate();
    register(&mut app);
    let current = app.tree().images.take_requests().pop().unwrap();
    assert!(!app.tree().images.complete(&old, Ok(raster())));
    assert!(app.tree().images.complete(&current, Ok(raster())));
    app.sync();
    let log = records(&app);
    assert!(log.len() >= 3, "pending generations and terminal state must be observable: {log:?}");
    assert_ne!(log[0]["generation"], log[1]["generation"]);
    assert_eq!(log.last().unwrap()["generation"], log[1]["generation"]);
    assert_eq!(log.iter().filter(|r| r["status"] == "ready").count(), 1);
}

#[test]
fn image_worker_only_updates_rust_state_until_the_ui_sync_delivers_it() {
    let source = "data:image/svg+xml,%3Csvg%20width='12'%20height='8'%3E%3Crect%20width='12'%20height='8'/%3E%3C/svg%3E";
    let mut app = fixture(source);
    register(&mut app);
    let before = records(&app);
    let context = app.tree().images.clone();
    let (send, receive) = std::sync::mpsc::channel();
    let loader = ImageLoader::spawn_scoped(context.clone(), move || { send.send(()).unwrap(); });
    loader.submit_requests(&context.take_requests());
    receive.recv_timeout(std::time::Duration::from_secs(5)).expect("worker completion wake");
    assert_eq!(records(&app), before, "worker cannot run JavaScript");
    app.sync();
    let log = records(&app);
    assert_eq!(log.last().map(|r| json!([r["status"], r["width"], r["height"]])), Some(json!(["ready", 12, 8])));
    drop(loader);
}

#[test]
fn animation_frame_changes_do_not_repeat_load_metadata_or_js_callbacks() {
    use crabpad_runtime::render::image::ImageFrame;
    use std::time::{Duration, Instant};
    let mut app = fixture("animated.gif");
    register(&mut app);
    let context = app.tree().images.clone();
    let request = context.take_requests().pop().unwrap();
    context.complete(&request, Ok(Asset::Animated { w: 1, h: 1, natural: [1, 1], plays: None,
        frames: [[255, 0, 0, 255], [0, 255, 0, 255]].into_iter().map(|color| ImageFrame { rgba: Arc::from(color), duration_ms: 30 }).collect() }));
    app.sync_images();
    let loaded = records(&app);
    assert_eq!(loaded.iter().filter(|entry| entry["status"] == "ready").count(), 1);
    let start = Instant::now();
    for ms in [0, 30, 59, 60, 5000] {
        context.present_at(&["animated.gif"], Some(start + Duration::from_millis(ms)));
        assert_eq!(app.sync_images(), 0, "frame selection cannot emit new image events");
        assert_eq!(records(&app), loaded);
    }
}

#[test]
fn whole_app_unmount_stops_late_delivery_even_if_the_host_leaves_old_tree_ops() {
    let mut app = fixture("late.png");
    register(&mut app);
    let request = app.tree().images.take_requests().pop().unwrap();
    let before = records(&app);
    app.unmount();
    app.tree().images.complete(&request, Ok(raster()));
    assert_eq!(app.sync_images(), 0);
    assert_eq!(records(&app), before, "unmounted runtime must not reenter image callbacks");
}

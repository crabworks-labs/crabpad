//! 真实 QuickJS 消息期限、Provider 重挂载与回调清理；不安装编辑器或产品服务。
use crabpad_runtime::vline::{VlineHost, VlineApp, VLayout, Tree, sheet::ThemeKind};
use serde_json::{Value, json};
use std::{thread, time::{Duration, Instant}};
use super::fixture::Fixture;

fn snapshot(host: &VlineHost) -> Value {
    let value: Value = serde_json::from_str(&host.call_str_ret("snapshot", "")).unwrap();
    assert_eq!(value["error"], "", "message diagnostic: {value}");
    assert_eq!(value["warn"], "", "message warning: {value}");
    value
}
fn empty(value: &Value) {
    assert_eq!(value["contents"], json!([]), "message content retained: {value}");
    assert_eq!(value["containers"], 0, "empty container retained: {value}");
    if !value["provider"].is_null() {
        assert_eq!(value["provider"]["messages"], 0, "provider records retained: {value}");
        assert_eq!(value["provider"]["refs"], 0, "provider references retained: {value}");
    }
}
fn settle(app: &mut VlineApp) {
    for _ in 0..8 {
        let mut tree = app.tree().clone();
        let now = Instant::now();
        if app.resolve_frame_styles(&mut tree, ThemeKind::Light, 640.0, 480.0, 1.0,
            &Default::default(), Default::default(), Some(now)) > 0 { continue; }
        let layout = VLayout::build(&tree, 640.0, 480.0).unwrap();
        let feedback = app.frame_rects_json_at(&tree, &layout, 640.0, 480.0, 1.0, Some(now));
        if app.set_rects(&feedback) == 0 { return; }
    }
    panic!("message geometry and CSS callbacks did not settle");
}
fn wait(app: &mut VlineApp, ms: u64) {
    let until = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < until {
        thread::sleep(Duration::from_millis(16));
        app.pump_timers();
        settle(app);
    }
    for _ in 0..128 {
        if !app.frame_pending() { return; }
        thread::sleep(Duration::from_millis(16));
        app.pump_timers();
        settle(app);
    }
    panic!("message transition did not finish in 128 host frames: {}", snapshot(app.host()));
}
fn click(app: &mut VlineApp, name: &str) { app.call_str("click", name); settle(app); }

pub(super) fn verify(fixture: Fixture) {
    let host = VlineHost::from_source_with(fixture.bundle(), |_| {});
    host.drain_jobs();
    let mut app = VlineApp::mounted(host, Tree::new());
    settle(&mut app);
    empty(&snapshot(app.host()));
    click(&mut app, "message-test-first");
    let value = snapshot(app.host());
    assert_eq!(value["contents"], json!(["first"]));
    assert!(value["timers"]["pending"].as_u64().unwrap() >= 1);
    wait(&mut app, 450);
    let value = snapshot(app.host());
    empty(&value);
    assert_eq!(value["timers"]["pending"], 0);
    assert!(value["events"].as_array().unwrap().contains(&json!("left:first")));
    println!("message-quickjs: auto-close PASS {value}");

    click(&mut app, "message-test-first");
    click(&mut app, "message-test-close-first");
    click(&mut app, "message-test-close-first");
    wait(&mut app, 450);
    let value = snapshot(app.host());
    empty(&value);
    assert_eq!(value["timers"]["pending"], 0);
    let executed = value["timers"]["executed"].clone();
    wait(&mut app, 140);
    let value = snapshot(app.host());
    assert_eq!(value["timers"]["executed"], executed);
    println!("message-quickjs: manual-close PASS {value}");

    click(&mut app, "message-test-outsider");
    click(&mut app, "message-test-first");
    click(&mut app, "message-test-second");
    assert!(snapshot(app.host())["timers"]["pending"].as_u64().unwrap() >= 3);
    click(&mut app, "message-test-toggle");
    let value = snapshot(app.host());
    empty(&value);
    assert_eq!(value["timers"]["pending"], 1, "provider teardown preserves the unrelated timer: {value}");
    app.host().take();
    let executed = value["timers"]["executed"].clone();
    wait(&mut app, 300);
    let value = snapshot(app.host());
    assert_eq!(value["timers"]["executed"], executed);
    assert_eq!(app.host().take(), "", "unmounted provider emitted orphan ops");
    println!("message-quickjs: provider-unmount PASS {value}");

    click(&mut app, "message-test-toggle");
    click(&mut app, "message-test-first");
    assert_eq!(snapshot(app.host())["contents"], json!(["first"]));
    wait(&mut app, 450);
    let value = snapshot(app.host());
    empty(&value);
    assert_eq!(value["timers"]["pending"], 1);
    app.unmount();
    assert_eq!(app.call_str_ret("timerWaitMs"), "-1");
    println!("message-quickjs: remount-and-runtime-unmount PASS {value}");
    println!("message-quickjs: PASS real components/clock/host jobs/cleanup");
}

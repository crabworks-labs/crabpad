//! 后台任务、唤醒事件和唯一回包队列。事件只提示唤醒，消息以 outbox 为准。
use super::*;

#[derive(Debug, Clone, Copy)]
pub enum BgEvent {
    Wake,
}

pub(super) static BG_PROXY: std::sync::Mutex<Option<winit::event_loop::EventLoopProxy<BgEvent>>> =
    std::sync::Mutex::new(None);
pub(super) static BG_OUTBOX: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
// searchCancel 只取消大文件 searchFile，不作用于 searchInFiles。
pub(super) static SEARCH_SEQ: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

pub fn set_bg_proxy(proxy: winit::event_loop::EventLoopProxy<BgEvent>) {
    if let Ok(mut g) = BG_PROXY.lock() {
        *g = Some(proxy.clone());
    }
    std::thread::Builder::new()
        .name("meeting-clock".into())
        .spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_secs(1));
            let _ = proxy.send_event(BgEvent::Wake);
        })
        .ok();
}

fn bg_enqueue(s: String) {
    if s.is_empty() {
        return;
    }
    if let Ok(mut q) = BG_OUTBOX.lock() {
        q.push(s);
    }
}

pub fn post_to_ui(msg: String) {
    if msg.is_empty() {
        return;
    }
    bg_enqueue(msg);
    let wake = BG_PROXY.lock().ok().and_then(|g| g.clone());
    if let Some(p) = wake {
        let _ = p.send_event(BgEvent::Wake);
    }
}

pub fn spawn_bg<F>(name: &str, work: F) -> bool
where
    F: FnOnce() -> String + Send + 'static,
{
    let proxy = BG_PROXY.lock().ok().and_then(|g| g.clone());
    let diag = std::env::var("CRABPAD_DIAG_BRIDGE").is_ok();
    let Some(p) = proxy else {
        if diag {
            println!("diag-bg: 无事件循环 → 同步执行[{name}]（单测路径）");
        }
        bg_enqueue(work());
        return false;
    };
    // spawn 失败会吞掉闭包；槽保留工作，失败时取回同步执行，不能丢命令。
    let slot = std::sync::Arc::new(std::sync::Mutex::new(Some(work)));
    let slot_thread = slot.clone();
    let owned = name.to_string();
    let spawned = std::thread::Builder::new()
        .name(owned.clone())
        .spawn(move || {
            let job = slot_thread.lock().ok().and_then(|mut g| g.take());
            let Some(job) = job else { return };
            let out = job();
            let n = out.len();
            bg_enqueue(out);
            if diag {
                println!("diag-bg: 线程[{owned}] 产出 {n} 字节 → 入 outbox + 唤醒事件循环");
            }
            let _ = p.send_event(BgEvent::Wake);
        });
    match spawned {
        Ok(_) => true,
        Err(e) => {
            if diag {
                println!("diag-bg: 线程[{name}] 启动失败 {e} → 退化同步");
            }
            let job = slot.lock().ok().and_then(|mut g| g.take());
            if let Some(job) = job {
                bg_enqueue(job());
            }
            false
        }
    }
}

pub(super) fn drain_bg_outbox() -> Vec<String> {
    BG_OUTBOX.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default()
}

pub(super) fn deliver_bg(app: &mut AppShell) -> usize {
    // 无 chrome 时不取队列；下次 pump 仍能投递。
    if app.chrome.is_none() {
        return 0;
    }
    let msgs = drain_bg_outbox();
    let mut forward: Vec<String> = Vec::new();
    for m in &msgs {
        apply_lines_read(&mut app.tabs, m);
        apply_storage_migrate(app, m);
        if m.contains("\"t\":\"meetingLlmResult\"") {
            if let Some(reply) = apply_meeting_llm(app, m) { forward.push(reply); }
            continue;
        }
        if is_asr_internal(m) {
            if let Some(ev) = apply_meeting_asr(app, m) {
                forward.push(ev);
            }
            continue;
        }
        forward.push(m.clone());
    }
    let Some(chrome) = app.chrome.as_mut() else { return 0 };
    for m in &forward {
        chrome.push_host(m);
    }
    forward.len()
}

//! 后台任务、唤醒事件和唯一回包队列。事件只提示唤醒，消息以 outbox 为准。
use super::*;

#[derive(Debug, Clone, Copy)]
pub enum BgEvent {
    Wake,
}

pub(super) static BG_PROXY: std::sync::Mutex<Option<winit::event_loop::EventLoopProxy<BgEvent>>> =
    std::sync::Mutex::new(None);
pub(super) static BG_OUTBOX: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
// searchCancel 默认取消大文件 searchFile；scope=inFiles 按 previewId 取消跨文件扫描。
pub(super) static SEARCH_SEQ: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

struct ActiveWorkspaceSearch {
    preview_id: Option<u64>,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

#[derive(Default)]
struct WorkspaceSearchTasks {
    active: Option<ActiveWorkspaceSearch>,
}

impl WorkspaceSearchTasks {
    fn start(&mut self, preview_id: Option<u64>) -> std::sync::Arc<std::sync::atomic::AtomicBool> {
        if let Some(active) = self.active.take() {
            active.cancel.store(true, std::sync::atomic::Ordering::Release);
        }
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.active = Some(ActiveWorkspaceSearch { preview_id, cancel: cancel.clone() });
        cancel
    }

    fn cancel(&self, preview_id: Option<u64>) {
        if let Some(active) = self.active.as_ref()
            && preview_id.is_none_or(|id| active.preview_id == Some(id))
        {
            active.cancel.store(true, std::sync::atomic::Ordering::Release);
        }
    }

    fn finish(&mut self, cancel: &std::sync::Arc<std::sync::atomic::AtomicBool>) {
        if self.active.as_ref().is_some_and(|active| std::sync::Arc::ptr_eq(&active.cancel, cancel)) {
            self.active = None;
        }
    }
}

static WORKSPACE_SEARCH_TASKS: std::sync::Mutex<WorkspaceSearchTasks> =
    std::sync::Mutex::new(WorkspaceSearchTasks { active: None });

pub(super) fn start_search_in_files(preview_id: Option<u64>) -> std::sync::Arc<std::sync::atomic::AtomicBool> {
    WORKSPACE_SEARCH_TASKS.lock().unwrap_or_else(|e| e.into_inner()).start(preview_id)
}

pub(super) fn cancel_search_in_files(preview_id: Option<u64>) {
    WORKSPACE_SEARCH_TASKS.lock().unwrap_or_else(|e| e.into_inner()).cancel(preview_id);
}

pub(super) fn finish_search_in_files(cancel: &std::sync::Arc<std::sync::atomic::AtomicBool>) {
    WORKSPACE_SEARCH_TASKS.lock().unwrap_or_else(|e| e.into_inner()).finish(cancel);
}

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

impl AppShell {
    pub(super) fn start_log_work(&mut self, payload: &serde_json::Value, search: bool) -> BridgeOutcome {
        if let Some((_, cancel)) = self.log_task.take() { cancel.store(true, std::sync::atomic::Ordering::Release); }
        if payload["log"]["action"] == "close" {
            // 丢弃当前缓存句柄，不在 UI 线程等待在途 IO 的锁。
            self.log_book = Arc::new(std::sync::Mutex::new(Default::default()));
            return BridgeOutcome::Silent;
        }
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.log_task = Some((payload["log"]["requestId"].as_u64().unwrap_or(0), cancel.clone()));
        let book = self.log_book.clone();
        let payload = payload.clone();
        spawn_bg(if search { "log-search" } else { "log-window" }, move || {
            if cancel.load(std::sync::atomic::Ordering::Acquire) { return String::new(); }
            let result = match book.lock() {
                Ok(mut book) => if search {
                    book.search(&payload, &appio::open_log_file, &cancel, &mut |reply| post_to_ui(reply.to_string()))
                } else { book.window(&payload, &appio::open_log_file, &cancel) },
                Err(_) => Err("日志索引锁已失效，请重新打开日志视图".into()),
            };
            if cancel.load(std::sync::atomic::Ordering::Acquire) { return String::new(); }
            match result {
                Ok(reply) => reply.to_string(),
                Err(error) => crabpad_workspace::logs::error_reply(&payload, search, &error),
            }
        });
        BridgeOutcome::Deferred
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
        if let Some(wire) = apply_storage_migrate(app, m) {
            forward.push(wire);
            continue;
        }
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
#[cfg(test)]
mod workspace_search_cancel_tests {
    use super::*;

    #[test]
    fn replacement_cancels_old_task_and_scoped_cancel_targets_the_current_preview() {
        let mut tasks = WorkspaceSearchTasks::default();
        let first = tasks.start(Some(41));
        let second = tasks.start(Some(42));

        assert!(first.load(std::sync::atomic::Ordering::Acquire));
        assert!(!second.load(std::sync::atomic::Ordering::Acquire));
        tasks.finish(&first);
        tasks.cancel(Some(41));
        assert!(!second.load(std::sync::atomic::Ordering::Acquire));
        tasks.cancel(Some(42));
        assert!(second.load(std::sync::atomic::Ordering::Acquire));
    }
}

//! 帧脏位、光标相位与定时器唤醒。空闲时阻塞，不用定频全量重绘。
use super::*;

fn blink_base() -> &'static Instant {
    static BASE: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    BASE.get_or_init(Instant::now)
}

pub(super) fn blink_now_ms() -> u64 {
    blink_base().elapsed().as_millis() as u64
}

pub(super) const BLINK_HALF_MS: u64 = 500;

pub(super) fn blink_phase_on(anchor_ms: u64, ms: u64) -> bool {
    (ms.saturating_sub(anchor_ms) / BLINK_HALF_MS) % 2 == 0
}

pub(super) fn blink_gate(
    shot_mode: bool,
    window_focused: bool,
    editor_focus: bool,
    has_tab: bool,
    form_focus: bool,
) -> bool {
    !shot_mode && window_focused && ((editor_focus && has_tab) || form_focus)
}

pub(super) const TIMER_MIN_WAIT_MS: u64 = 16;
pub(super) const TIMER_MAX_WAIT_MS: u64 = 250;

pub(super) fn timer_wait_ms(raw: &str) -> Option<u64> {
    let v: f64 = raw.trim().parse().ok()?;
    if !v.is_finite() || v < 0.0 {
        return None;
    }
    Some((v.ceil().min(2147483647.0) as u64 + 1).max(TIMER_MIN_WAIT_MS))
}

#[derive(Debug, Default)]
pub(super) struct BlinkTicker {
    last_on: bool,
}

impl BlinkTicker {
    pub(super) fn tick(&mut self, anchor_ms: u64, now_ms: u64) -> bool {
        let on = blink_phase_on(anchor_ms, now_ms);
        if on == self.last_on {
            return false;
        }
        self.last_on = on;
        true
    }
}

#[derive(Debug, Default)]
pub(super) struct FrameScheduler {
    pub(super) dirty: bool,
    pub(super) blink_due: bool,
    pub(super) timer_due: bool,
    pub(super) composed: u64,
    pub(super) skipped: u64,
}

impl FrameScheduler {
    pub(super) fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub(super) fn mark_blink_due(&mut self) {
        self.blink_due = true;
    }

    pub(super) fn mark_timer_due(&mut self) {
        self.timer_due = true;
    }

    pub(super) fn take_frame(&mut self) -> bool {
        if self.dirty || self.blink_due || self.timer_due {
            self.dirty = false;
            self.blink_due = false;
            self.timer_due = false;
            self.composed += 1;
            true
        } else {
            self.skipped += 1;
            false
        }
    }
}

pub(super) fn blink_loop(
    rx: std::sync::mpsc::Receiver<bool>,
    anchor: Arc<std::sync::atomic::AtomicU64>,
    due: Arc<std::sync::atomic::AtomicBool>,
    window: Arc<Window>,
) {
    use std::sync::atomic::Ordering;
    let mut active = false;
    let mut ticker = BlinkTicker::default();
    loop {
        if !active {
            match rx.recv() {
                Ok(true) => active = true,
                Ok(false) => {}
                Err(_) => return,
            }
            continue;
        }
        match rx.recv_timeout(std::time::Duration::from_millis(100)) {
            Ok(v) => {
                active = v;
                continue;
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
        }
        if ticker.tick(anchor.load(Ordering::Acquire), blink_now_ms()) {
            due.store(true, Ordering::Release);
            window.request_redraw();
        }
    }
}

// 传绝对截止，避免连续输入把组件的延时一再重新起算。
pub(super) fn timer_loop(
    rx: std::sync::mpsc::Receiver<u64>,
    due: Arc<std::sync::atomic::AtomicBool>,
    window: Arc<Window>,
) {
    use std::sync::atomic::Ordering;
    let mut deadline: Option<u64> = None;
    loop {
        let now = blink_now_ms();
        match deadline {
            None => match rx.recv() {
                Ok(v) => deadline = Some(v),
                Err(_) => return,
            },
            Some(d) => {
                if now >= d {
                    due.store(true, Ordering::Release);
                    window.request_redraw();
                    deadline = None;
                    continue;
                }
                let wait = (d - now).min(TIMER_MAX_WAIT_MS);
                match rx.recv_timeout(std::time::Duration::from_millis(wait)) {
                    Ok(v) => deadline = Some(deadline.map_or(v, |cur| cur.min(v))),
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                }
            }
        }
    }
}

// 首帧确实上屏后才启动；提前投递会把整个淡出挤进第一次 outbox 消费。
pub(super) fn boot_veil_fade(done: &std::sync::atomic::AtomicBool) {
    const STEPS: u32 = 14;
    const STEP_MS: u64 = 33;
    let diag = std::env::var("CRABPAD_DIAG_BOOT").is_ok();
    std::thread::sleep(std::time::Duration::from_millis(160));
    for i in 1..=STEPS {
        let t = i as f64 / STEPS as f64;
        let alpha = (1.0 - t).powi(3);
        if diag {
            println!("diag-boot: fade post alpha={alpha:.4} step={i}");
        }
        post_to_ui(format!(r#"{{"t":"bootVeil","alpha":{alpha:.4}}}"#));
        if i < STEPS {
            std::thread::sleep(std::time::Duration::from_millis(STEP_MS));
        }
    }
    done.store(true, std::sync::atomic::Ordering::Release);
}

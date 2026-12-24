//! 产品启动遮罩淡出；通用帧调度由 SDK runtime 提供。
use super::*;

pub(super) use crabpad_runtime::scheduler::*;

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

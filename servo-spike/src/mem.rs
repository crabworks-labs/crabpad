//! 关④内存采样：与 gui-poc mem.rs / 主仓 meminfo.rs 同一 PSAPI 双口径
//! （WorkingSetSize + PrivateUsage）。webcrypto/no-wgl 特性下 Servo 全栈
//! 的空闲读数直接进 M2.2 对撞表。

use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

pub fn sample_self() -> Option<(u64, u64)> {
    unsafe {
        let mut pmc: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
        pmc.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        let ok = GetProcessMemoryInfo(
            GetCurrentProcess(),
            &mut pmc as *mut PROCESS_MEMORY_COUNTERS_EX as *mut _,
            pmc.cb,
        );
        (ok != 0).then_some((pmc.WorkingSetSize as u64, pmc.PrivateUsage as u64))
    }
}

pub fn median3(mut v: [u64; 3]) -> u64 {
    v.sort_unstable();
    v[1]
}

pub fn report_line(ws: [u64; 3], pv: [u64; 3]) -> String {
    let ws_m = median3(ws);
    let pv_m = median3(pv);
    format!(
        "mem-report(servo): ws_median={}B({:.1}MB) priv_median={}B({:.1}MB) ws_samples={:?} priv_samples={:?}",
        ws_m,
        ws_m as f64 / 1048576.0,
        pv_m,
        pv_m as f64 / 1048576.0,
        ws,
        pv
    )
}

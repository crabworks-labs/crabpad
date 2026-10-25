//! M2.0 测量学采样器（`--mem` 模式）。
//!
//! 口径与主仓严格同源，保证 M2.2 内存对撞表跨工具可比：
//! - 本模块：PSAPI `GetProcessMemoryInfo(PROCESS_MEMORY_COUNTERS_EX)` →
//!   WorkingSetSize（工作集）+ PrivateUsage（私有已申请字节）——同 `src/meminfo.rs`；
//! - 对照侧：WebView2 时代的 `ui/smoke-mem.mjs`（留底在分支 release/webview2）用
//!   PowerShell WorkingSet64/PrivateMemorySize64 逐进程采样再求和（WebView2 底盘 =
//!   browser+GPU+renderer+utility 多进程总和）。
//! 设计文档 §2.1 列 sysinfo 为备选轮子，留给后续多进程树枚举；单进程自采样
//! 走 PSAPI 零中间层。
//!
//! 节律（方案 §3 M2.0 gate）：进程启动稳定 5s 后采样 3 次（间隔 1s）取中位；
//! 验收 = 同场景复跑中位数差异 <±5%。

use windows_sys::Win32::System::ProcessStatus::{
    EmptyWorkingSet, GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// 单次采样：工作集 + 私有字节（与 meminfo.rs ProcMem 同义）
#[derive(Clone, Copy, Debug)]
pub struct ProcMem {
    pub ws: u64,
    pub priv_bytes: u64,
}

pub fn sample_self() -> Option<ProcMem> {
    unsafe {
        let mut pmc: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
        pmc.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        // cb 传 EX 结构大小以取得 PrivateUsage
        let ok = GetProcessMemoryInfo(
            GetCurrentProcess(),
            &mut pmc as *mut PROCESS_MEMORY_COUNTERS_EX as *mut _,
            pmc.cb,
        );
        (ok != 0).then_some(ProcMem {
            ws: pmc.WorkingSetSize as u64,
            priv_bytes: pmc.PrivateUsage as u64,
        })
    }
}

/// 释放本进程工作集（A.20 `memRelease` 桥命令对应物；新架构零 WebView2 子进程，
/// 仅对本进程伪句柄调 `EmptyWorkingSet`）。返回 `(releasedProc, failedProc)`。
pub fn release_working_sets() -> (u32, u32) {
    let ok = unsafe { EmptyWorkingSet(GetCurrentProcess()) != 0 };
    if ok {
        (1, 0)
    } else {
        (0, 1)
    }
}

pub fn median3(mut v: [u64; 3]) -> u64 {
    v.sort_unstable();
    v[1]
}

/// 机器可读单行报告（M2.2 对撞表直接吃这行的字段）
pub fn report_line(ws: [u64; 3], pv: [u64; 3]) -> String {
    let ws_m = median3(ws);
    let pv_m = median3(pv);
    format!(
        "mem-report: ws_median={}B({:.1}MB) priv_median={}B({:.1}MB) ws_samples={:?} priv_samples={:?}",
        ws_m,
        ws_m as f64 / 1048576.0,
        pv_m,
        pv_m as f64 / 1048576.0,
        ws,
        pv
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn psapi_reads_nonzero_self_memory() {
        let m = sample_self().expect("psapi");
        assert!(m.ws > 0 && m.priv_bytes > 0);
    }

    #[test]
    fn median3_picks_middle() {
        assert_eq!(median3([10, 1, 5]), 5);
        assert_eq!(median3([7, 7, 7]), 7);
    }

    #[test]
    fn report_line_is_machine_parseable() {
        let line = report_line([100, 90, 95], [50, 55, 52]);
        assert!(line.starts_with("mem-report:"));
        assert!(line.contains("ws_median=95B") && line.contains("priv_median=52B"));
        assert!(line.contains("ws_samples=[100, 90, 95]"));
    }

    #[test]
    fn release_working_sets_trims_self() {
        let (ok, fail) = release_working_sets();
        assert_eq!((ok, fail), (1, 0));
    }
}

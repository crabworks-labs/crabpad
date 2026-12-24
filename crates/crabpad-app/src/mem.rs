//! CrabPad memory-report formatting; process sampling is owned by the SDK platform layer.

pub use crabpad_runtime::platform::ProcMem;

pub fn sample_self() -> Option<ProcMem> {
    crabpad_runtime::platform::sample_self()
}

pub fn release_working_sets() -> (u32, u32) {
    crabpad_runtime::platform::release_working_sets()
}

pub fn median3(mut v: [u64; 3]) -> u64 {
    v.sort_unstable();
    v[1]
}

/// 机器可读单行报告。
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

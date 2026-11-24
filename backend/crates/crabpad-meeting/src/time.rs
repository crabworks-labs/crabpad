/* ---------- 本地时刻（GetLocalTime，零新增 windows-sys feature） ---------- */

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLocalTime(out: *mut SystemTime);
}

/// UNIX 秒（时钟回拨等异常回 0；elapsed 侧已 clamp）
pub fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// 本地当前时刻分解（已是本地时区）。失败字段全 0（调用方兜底）
pub fn local_now_parts() -> (u16, u16, u16, u16, u16, u16) {
    let mut st = SystemTime::default();
    unsafe { GetLocalTime(&mut st) };
    (
        st.year, st.month, st.day, st.hour, st.minute, st.second,
    )
}

pub fn date_str(y: u16, m: u16, d: u16) -> String {
    format!("{y:04}{m:02}{d:02}")
}

/// 会话 id 形状 yyyymmdd-HHMMSS（与目录名同源）
pub fn stamp_str(y: u16, m: u16, d: u16, hh: u16, mm: u16, ss: u16) -> String {
    format!("{}-{hh:02}{mm:02}{ss:02}", date_str(y, m, d))
}

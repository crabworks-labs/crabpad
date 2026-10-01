//! M4 数据②：gpui-ce 对照 PoC（E4 平台矩阵 gpui 行内存实测）。
//!
//! 场景与 gui-poc 对齐（M2.0 测量学可比口径）：
//! - 960x560 逻辑窗口；同款样张文本 + 分栏底色（左 220 逻辑 px 侧栏 + 右正文列）
//! - `--mem`：启动稳定 5s 后 3 次采样取中位（PSAPI，与 gui/src/mem.rs 同源）
//!
//! 渲染走 gpui-ce 自身栈（文本 shaping/布局/光栅全部框架内建），
//! 本 crate 只组装场景，不干预其内部实现——测的就是「直接用 gpui-ce」的地板。

use gpui::{
    div, point, prelude::*, px, rgb, size, App, Bounds, Context, Render, SharedString, Window,
    WindowBounds, WindowOptions,
};
use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// 样张（与 gui-poc 的 SAMPLE 同文）
const SAMPLE: [&str; 3] = [
    "CrabPad GUI 自研渲染 PoC — 第 M1 步",
    "中文 shaping 与字体回退验证：等宽代码 const x = 42; 与正文混排。",
    "The quick brown fox jumps over the lazy dog 0123456789 —— 2026。",
];

fn sample_text(n: usize) -> Vec<SharedString> {
    (0..n)
        .map(|i| SharedString::from(format!("{:>6}| {}", i + 1, SAMPLE[i % SAMPLE.len()])))
        .collect()
}

struct Doc {
    lines: Vec<SharedString>,
}

impl Render for Doc {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self
            .lines
            .iter()
            .map(|l| div().child(l.clone()))
            .collect::<Vec<_>>();
        div()
            .size_full()
            .flex()
            .flex_row()
            .bg(rgb(0x181a1f)) // BASE 底色（与 gui-poc 同值）
            .child(div().w(px(220.0)).h_full().bg(rgb(0x2c3038))) // 侧栏
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .flex()
                    .flex_col()
                    .text_color(rgb(0xe6e6e6))
                    .children(rows),
            )
    }
}

/// PSAPI 单次采样（与 gui/src/mem.rs 同源）。
fn psapi_sample() -> Option<(u64, u64)> {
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

fn median3(mut v: [u64; 3]) -> u64 {
    v.sort_unstable();
    v[1]
}

fn report(ws: [u64; 3], pv: [u64; 3], n_lines: usize) {
    let wm = median3(ws);
    let pm = median3(pv);
    println!(
        "mem-report: lines={} ws_median={}B({:.1}MB) priv_median={}B({:.1}MB) ws_samples={:?} priv_samples={:?}",
        n_lines,
        wm,
        wm as f64 / 1048576.0,
        pm,
        pm as f64 / 1048576.0,
        ws,
        pv
    );
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mem_mode = args.iter().any(|a| a == "--mem");
    let n_lines: usize = args
        .iter()
        .position(|a| a == "--lines")
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse().ok())
        .unwrap_or(200);

    if mem_mode {
        // 启动稳定 5s 后 3 次采样（间隔 1s）取中位——与 gui-poc --mem 同节律；
        // 采完直接 process::exit 收口 gpui event loop。
        let mut ws = [0u64; 3];
        let mut pv = [0u64; 3];
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(5));
            for i in 0..3 {
                let (w, p) = psapi_sample().expect("psapi sample");
                ws[i] = w;
                pv[i] = p;
                if i < 2 {
                    std::thread::sleep(std::time::Duration::from_secs(1));
                }
            }
            report(ws, pv, n_lines);
            std::process::exit(0);
        });
    }

    let data = sample_text(n_lines);
    gpui_ce_platform::application().run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(960.0), px(560.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            move |_window, cx| cx.new(|_| Doc { lines: data.clone() }),
        )
        .expect("open window");
        // 保持窗口存活引用（防未使用告警）
        let _ = point(px(0.0), px(0.0));
    });
}

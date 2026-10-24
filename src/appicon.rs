//! 任务栏 / Alt-Tab 图标（真机反馈⑥续：换构建后仍是通用图标）。
//!
//! 两条链路，各管一半：
//! 1. **exe 内嵌资源**——`build.rs` 编 `assets/crabpad.rc`（组图标 ID 1）。资源管理器
//!    里 `crabpad.exe` 的图标只能来自它；winit 注册的窗口类 `hIcon = 0`，所以 Shell
//!    找不到窗口图标时也回退到它。
//! 2. **WM_SETICON**（本模块，经 winit `IconExtWindows` / `WindowExtWindows`）——
//!    任务栏与 Alt-Tab。只靠 ① 的回退那条要走 Windows 图标缓存（按 exe 路径记账，
//!    同路径反复换构建常读到陈旧的通用图标，正是本次现场），且只有单档尺寸。
//!
//! 尺寸**随 DPI 取档**（真机反馈「dock 栏的图标不清楚，是分辨率的问题吗」= 命中）：
//! 系统图标基准档 SM_CXICON=32 / SM_CXSMICON=16 都在 96dpi 上定义，槽位按 DPI 线性
//! 放大（150% ⇒ 48 / 24，200% ⇒ 64 / 32）。写死 32/16 时 Shell 只能把位图**放大**，
//! 任务栏与 Alt-Tab 就是一团糊——与渲染分辨率无关，是喂给 Shell 的那一档太小。
use winit::dpi::PhysicalSize;
use winit::platform::windows::{IconExtWindows, WindowExtWindows};
use winit::window::{Icon, Window};

/// `assets/crabpad.rc` 首行 `1 ICON "crabpad.ico"` 的资源 ID。
pub const MAIN_ICON_ID: u16 = 1;

/// `assets/crabpad.ico` 里**实际存在**的档位（升序；由单测
/// `icon_ladder_matches_ico_directory` 钉在 .ico 目录表上）。
/// 选档取「≥ 需求的最小档」：命中原生档 ⇒ `LoadImageW` 不拉伸，Shell 只做高质量
/// 缩小；反向（拿小档放大）才是糊的来源。
const ICO_LADDER: [u32; 6] = [16, 32, 48, 64, 128, 256];

/// 当前 DPI 下该挂的两档：`(ICON_BIG 任务栏/Alt-Tab, ICON_SMALL 窗口)`。
pub fn icon_sizes(scale: f64) -> (u32, u32) {
    (pick(32.0, scale), pick(16.0, scale))
}

fn pick(base: f64, scale: f64) -> u32 {
    let s = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    let need = (base * s).ceil() as u32;
    ICO_LADDER.into_iter().find(|&v| v >= need).unwrap_or(ICO_LADDER[ICO_LADDER.len() - 1])
}

/// 建窗后立即调用：大档给任务栏（ICON_BIG），小档给窗口/Alt-Tab（ICON_SMALL）。
pub fn attach(window: &Window) {
    attach_at(window, window.scale_factor());
}

/// 按**指定** dpi 挂档。跨屏拖拽时 winit 先更新窗口状态再发
/// `ScaleFactorChanged`，事件里的新 scale 比当场读 `window.scale_factor()` 可靠；
/// 而 Shell 不会自己换档，不重挂就会一直用旧尺寸的位图。
pub fn attach_at(window: &Window, scale: f64) {
    let (big_px, small_px) = icon_sizes(scale);
    if let Some(big) = load_icon(big_px) {
        window.set_taskbar_icon(Some(big));
    }
    if let Some(small) = load_icon(small_px) {
        window.set_window_icon(Some(small));
    }
    ATTACHED.store((big_px as u64) << 32 | small_px as u64, std::sync::atomic::Ordering::Release);
}

/// 最近一次 `attach_at` **实际挂上去**的两档（高 32 位 = ICON_BIG，低 32 位 = ICON_SMALL）。
/// 存在理由：截图档的判据要读「喂给 Shell 的那一档」，而不是再算一遍 `icon_sizes`——
/// 后者即使把 `attach` 改回写死 32/16 也照样绿（同义反复，零区分力）。
/// 从未挂档 = `(0,0)`，判据据此报「attach 未执行」。
pub fn attached() -> (u32, u32) {
    let v = ATTACHED.load(std::sync::atomic::Ordering::Acquire);
    ((v >> 32) as u32, v as u32)
}

static ATTACHED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn load_icon(px: u32) -> Option<Icon> {
    Icon::from_resource(MAIN_ICON_ID, Some(PhysicalSize::new(px, px))).ok()
}

#[cfg(test)]
mod tests {
    /// 契约：`MAIN_ICON_ID` 必须仍是 `assets/crabpad.rc` 里第一条 `ICON` 的 ID。
    /// rc 重排/改号后 `LoadImageW` 只会静默返回失败，任务栏退回通用图标——
    /// 现场表现是「图标又没了」，所以把 ID 钉在资源表上而不是钉在常量上。
    #[test]
    fn main_icon_id_is_first_rc_icon() {
        let rc = include_str!("../assets/crabpad.rc");
        let first = rc
            .lines()
            .filter_map(|line| {
                let mut it = line.split_whitespace();
                let id = it.next()?;
                (it.next() == Some("ICON")).then_some(id.to_owned())
            })
            .next()
            .expect("crabpad.rc 里找不到 ICON 语句");
        assert_eq!(
            first.parse::<u16>().ok(),
            Some(super::MAIN_ICON_ID),
            "crabpad.rc 首条 ICON 的资源 ID 与 appicon::MAIN_ICON_ID 不一致"
        );
    }

    /// 选档契约：随 DPI 放大，且**只取 .ico 里真实存在的档**（命中原生档 = Shell 只做
    /// 高质量缩小；反向拿小档放大，就是真机反馈「dock 栏的图标不清楚」的成因）。
    /// 旧实现写死 `32 / 16`，在 150% 与 200% 两档上都会塌。
    #[test]
    fn icon_sizes_follow_dpi() {
        assert_eq!(super::icon_sizes(1.0), (32, 16));
        assert_eq!(super::icon_sizes(1.25), (48, 32));
        assert_eq!(super::icon_sizes(1.5), (48, 32));
        assert_eq!(super::icon_sizes(2.0), (64, 32));
        assert_eq!(super::icon_sizes(3.0), (128, 48));
        // 非法 dpi（0 / NaN）退回 100% 档：不能让 pick 算出 0 去喂 LoadImageW
        assert_eq!(super::icon_sizes(0.0), (32, 16));
        assert_eq!(super::icon_sizes(f64::NAN), (32, 16));
        // 超出 .ico 最大档时封顶，不要溢出成 0
        assert_eq!(super::icon_sizes(20.0), (256, 256));
    }

    /// 行为探针（判据必须能塌）：`ICO_LADDER` 逐项等于 `assets/crabpad.ico` 的目录表。
    /// 重新生成 .ico 时若少了 48/64 档，选档会静默退到别档并被 Shell 拉伸——单测在这里拦住。
    #[test]
    fn icon_ladder_matches_ico_directory() {
        let ico = include_bytes!("../assets/crabpad.ico");
        assert!(ico.len() > 6 + 16, "crabpad.ico 太小，连目录头都读不出");
        assert_eq!(u16::from_le_bytes([ico[2], ico[3]]), 1, "crabpad.ico 不是 ICON 类型");
        let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
        let side = |b: u8| if b == 0 { 256u32 } else { b as u32 };
        let mut sizes: Vec<u32> = (0..count)
            .map(|i| {
                let o = 6 + i * 16;
                (side(ico[o]), side(ico[o + 1]))
            })
            .filter(|&(w, h)| w == h)
            .map(|(w, _)| w)
            .collect();
        sizes.sort_unstable();
        sizes.dedup();
        assert_eq!(sizes, super::ICO_LADDER.to_vec(), "crabpad.ico 实际档位与 ICO_LADDER 漂移");
    }

    /// 行为探针（N2「任务栏图标偏小」）：档位全对、画稿却留白，任务栏上仍比邻座小一圈。
    /// 2026-10-24 之前底板是 240/256（四边各 8px 留白），所有档位断言都绿。
    /// 这里真解每档 PNG 的 alpha 通道，按生成器同一判据核四边贴边（≥32 档容 1px 抗锯齿）。
    #[test]
    fn ico_artwork_is_full_bleed() {
        let ico = include_bytes!("../assets/crabpad.ico");
        let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
        let side = |b: u8| if b == 0 { 256u32 } else { b as u32 };
        assert!(count > 0, "crabpad.ico 目录表为空");
        for i in 0..count {
            let o = 6 + i * 16;
            let px = side(ico[o]);
            let len = u32::from_le_bytes([ico[o + 8], ico[o + 9], ico[o + 10], ico[o + 11]]) as usize;
            let off = u32::from_le_bytes([ico[o + 12], ico[o + 13], ico[o + 14], ico[o + 15]]) as usize;
            let bytes = &ico[off..off + len];
            assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "{px}px 档不是 PNG 负载");
            let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
            decoder.set_transformations(png::Transformations::normalize_to_color8());
            let mut reader = decoder.read_info().expect("解不出 PNG 头");
            let mut buf = vec![0; reader.output_buffer_size().expect("PNG 输出尺寸溢出")];
            let info = reader.next_frame(&mut buf).expect("解不出 PNG 帧");
            assert_eq!((info.width, info.height), (px, px), "{px}px 档尺寸与目录表不符");
            assert_eq!(info.color_type, png::ColorType::Rgba, "{px}px 档不是 RGBA");
            let stride = info.line_size;
            let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0u32, 0u32);
            for y in 0..px {
                for x in 0..px {
                    if buf[y as usize * stride + x as usize * 4 + 3] > 8 {
                        x0 = x0.min(x);
                        y0 = y0.min(y);
                        x1 = x1.max(x + 1);
                        y1 = y1.max(y + 1);
                    }
                }
            }
            assert!(x0 != u32::MAX, "{px}px 档全透明");
            let tol = if px >= 32 { 1 } else { 0 };
            assert!(
                x0 <= tol && y0 <= tol && px - x1 <= tol && px - y1 <= tol,
                "{px}px 档画稿未满幅：bbox=({x0},{y0},{x1},{y1}) —— 留白底板会让任务栏图标比邻座小一圈（N2）"
            );
        }
    }
}

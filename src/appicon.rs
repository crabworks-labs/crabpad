//! 任务栏 / Alt-Tab 图标（真机反馈⑥续：换构建后仍是通用图标）。
//!
//! 两条链路，各管一半：
//! 1. **exe 内嵌资源**——`build.rs` 编 `assets/crabpad.rc`（组图标 ID 1）。资源管理器
//!    里 `crabpad.exe` 的图标只能来自它；winit 注册的窗口类 `hIcon = 0`，所以 Shell
//!    找不到窗口图标时也回退到它。
//! 2. **WM_SETICON**（本模块，经 winit `IconExtWindows` / `WindowExtWindows`）——
//!    任务栏与 Alt-Tab。只靠 ① 的回退那条要走 Windows 图标缓存（按 exe 路径记账，
//!    同路径反复换构建常读到陈旧的通用图标，正是本次现场），且只有单档尺寸；
//!    200% DPI 的任务栏取 32px 档，只挂 16px 小档会糊。
use winit::dpi::PhysicalSize;
use winit::platform::windows::{IconExtWindows, WindowExtWindows};
use winit::window::{Icon, Window};

/// `assets/crabpad.rc` 首行 `1 ICON "crabpad.ico"` 的资源 ID。
pub const MAIN_ICON_ID: u16 = 1;

/// 建窗后立即调用：大档给任务栏（ICON_BIG），小档给窗口/Alt-Tab（ICON_SMALL）。
pub fn attach(window: &Window) {
    if let Some(big) = load_icon(32) {
        window.set_taskbar_icon(Some(big));
    }
    if let Some(small) = load_icon(16) {
        window.set_window_icon(Some(small));
    }
}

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
}

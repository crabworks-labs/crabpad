//! 主题层：双主题颜色令牌（GDI 用 BGR / GDI+ 用 ARGB）。
//! 所有界面配色必须经此处获取，禁止散落硬编码。

// ---------- 颜色（GDI 用 BGR / GDI+ 用 ARGB） ----------
pub(crate) const CHROME: u32 = 0xF6F2EE; // rgb(238,242,246) 雾灰工作区
pub(crate) const WHITE: u32 = 0xFFFFFF;
pub(crate) const TEXT_C: u32 = 0x2B2017; // rgb(23,32,43)
pub(crate) const TEXT2_C: u32 = 0x806F71; // rgb(113,128,150)
pub(crate) const ACCENT: u32 = 0xE87526; // rgb(38,117,232)
pub(crate) const DANGER: u32 = 0x4F48D9; // rgb(217,72,79)

// 深色主题（GDI BGR）
pub(crate) const CHROME_D: u32 = 0x35312D; // rgb(45,49,53)
pub(crate) const TEXT_D: u32 = 0xF6F2EE; // rgb(238,242,246)
pub(crate) const TEXT2_D: u32 = 0xB8B0A8; // rgb(168,176,184)
pub(crate) const ACCENT_D: u32 = 0xFF840A; // rgb(10,132,255) #0A84FF，与设计稿及 GDI+ 深色强调色一致
pub(crate) const DANGER_D: u32 = 0x4F45E8; // rgb(232,69,79)
pub(crate) const BORDER_D: u32 = 0x514A44; // rgb(68,74,81)

/// 按主题返回界面配色（GDI BGR）
pub(crate) fn chrome(dark: bool) -> (u32, u32, u32, u32, u32, u32, u32) {
    if dark {
        (
            CHROME_D, TEXT_D, TEXT2_D, ACCENT_D, DANGER_D, BORDER_D, 0x1E1E1E,
        )
    } else {
        (CHROME, TEXT_C, TEXT2_C, ACCENT, DANGER, 0xEAE5E5, WHITE)
    }
}

/// 按主题返回界面配色（GDI+ ARGB）
pub(crate) fn chrome_a(dark: bool) -> (u32, u32, u32, u32, u32, u32) {
    if dark {
        (
            0xFF2A2A2C, // chrome
            0xFF1E1E1E, // surface
            0x12FFFFFF, // hover
            0xFF3A3A3C, // border
            0xFF0A84FF, // accent
            0xFF1E1E1E, // editor bg
        )
    } else {
        (
            0xFFF6F2EE, 0xFFFFFFFF, 0x14000000, 0xFFE6DFD6,
            0xFF2675E8, // 浅色主题强调色：品牌蓝（同 GDI ACCENT）
            0xFFFFFFFF,
        )
    }
}

#[derive(Clone, Copy)]
pub(crate) struct FindColors {
    pub(crate) surface: u32,
    pub(crate) raised: u32,
    pub(crate) input: u32,
    pub(crate) text: u32,
    pub(crate) muted: u32,
    pub(crate) border: u32,
    pub(crate) focus: u32,
    pub(crate) danger: u32,
}

pub(crate) fn find_colors(dark: bool) -> FindColors {
    if dark {
        FindColors {
            surface: 0x383029,
            raised: 0x433A32,
            input: 0x2B2520,
            text: 0xF7F5F2,
            muted: 0xC1B6AA,
            border: 0x5D5146,
            focus: 0xFFA862,
            danger: 0x736BFF,
        }
    } else {
        FindColors {
            surface: 0xFFFFFF,
            raised: 0xFBF9F7,
            input: 0xFFFFFF,
            text: 0x2B2118,
            muted: 0x7E7061,
            border: 0xE8E0D7,
            focus: 0xED802F,
            danger: 0x5045D6,
        }
    }
}

/// GDI BGR → GDI+ ARGB（不透明）。GDI+ 字节序为 AARRGGBB，与 GDI 的 BBGGRR 相反；
/// 直接把 GDI 常量喂给 GDI+ 会得到 alpha=0（完全透明），导致图标“消失”。
pub(crate) fn argb(bgr: u32) -> u32 {
    0xFF000000 | ((bgr & 0xFF) << 16) | (bgr & 0xFF00) | ((bgr >> 16) & 0xFF)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn argb_converts_bgr_to_opaque_argb() {
        // GDI BGR → GDI+ ARGB，alpha 固定 0xFF
        assert_eq!(argb(0x806F71), 0xFF716F80); // c_text2
        assert_eq!(argb(0xF6F2EE), 0xFFEEF2F6); // chrome
        assert_eq!(argb(0x000000), 0xFF000000); // 黑
        assert_eq!(argb(0x0000FF), 0xFFFF0000); // 纯红
    }
}
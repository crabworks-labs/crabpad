//! Product resource identity checks around the SDK's DPI-aware icon attachment.

/// assets/crabpad.rc 首条 ICON 资源 ID。
pub const MAIN_ICON_ID: u16 = 1;

pub fn icon_sizes(scale: f64) -> (u32, u32) {
    crabpad_runtime::window::icon_sizes(scale)
}

/// 最近实际挂上的两档（由 SDK `DesktopWindow` 自动挂载并记录）；未挂为 `(0, 0)`。
pub fn attached() -> (u32, u32) {
    crabpad_runtime::window::last_attached_resource_icon_sizes()
}

#[cfg(test)]
mod tests {
    #[test]
    fn main_icon_id_is_first_rc_icon() {
        let rc = include_str!("../../../assets/crabpad.rc");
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

    #[test]
    fn icon_sizes_follow_dpi() {
        assert_eq!(super::icon_sizes(1.0), (32, 16));
        assert_eq!(super::icon_sizes(1.25), (48, 32));
        assert_eq!(super::icon_sizes(1.5), (48, 32));
        assert_eq!(super::icon_sizes(2.0), (64, 32));
        assert_eq!(super::icon_sizes(3.0), (128, 48));
        assert_eq!(super::icon_sizes(0.0), (32, 16));
        assert_eq!(super::icon_sizes(f64::NAN), (32, 16));
        assert_eq!(super::icon_sizes(20.0), (256, 256));
    }

    #[test]
    fn icon_ladder_matches_ico_directory() {
        let ico = include_bytes!("../../../assets/crabpad.ico");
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
        assert_eq!(sizes, vec![16, 32, 48, 64, 128, 256], "crabpad.ico 实际档位与 SDK 图标档位不符");
    }

    #[test]
    fn ico_artwork_is_full_bleed() {
        let ico = include_bytes!("../../../assets/crabpad.ico");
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
                "{px}px 档画稿未满幅：bbox=({x0},{y0},{x1},{y1})"
            );
        }
    }
}

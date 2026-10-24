//! `--shot*` 离屏取证落盘：RGBA(top-down) → PNG，一次写到位。
//!
//! 为什么不再落 BMP：BMP 换来的只是「不用编码器」，代价是每条目检链路都要再过
//! 一道转换脚本（`tools/bmp2png.ps1`，靠运行时编 C# 的 System.Drawing，Windows
//! 专属）。§6.5 那条误判正是「上一代 PNG 没被换掉」造成的——中间产物少一环，
//! 这类错位就少一环。`png` 已在依赖里（第十一批图像通道），编码 idiom 同
//! `render/image.rs` 测试。
//!
//! alpha 一律打平成不透明，与旧 BMP 同口径：透明区在看图器里叠成棋盘格，会把
//! 「渲染真色」和「查看器底色」混在一起，目检不可信。

use std::io::Write;
use std::path::Path;

/// 写出取证图，返回**实际**落盘路径。请求名以 `.bmp` 结尾时就地改成 `.png`——
/// 冒烟脚本与人工命令行里还写着旧扩展名，改名后打印的才是真名（字节写 PNG 却挂
/// `.bmp` 后缀，正是本项目最恨的「看起来像成功」）。
pub fn write(path: &str, w: u32, h: u32, px: &[u8]) -> String {
    let out_path = png_name(path);
    if let Some(parent) = Path::new(&out_path).parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).expect("create screenshot directory");
    }
    let expected = w as usize * h as usize * 4;
    assert_eq!(px.len(), expected, "回读像素与声明尺寸不符（{w}×{h} 应有 {expected} 字节）");

    // RGBA → RGB（打平 alpha），PNG 无损：编码参数只影响体积/速度，不影响像素值
    let mut rgb = Vec::with_capacity(px.len() / 4 * 3);
    for c in px.chunks_exact(4) {
        rgb.extend_from_slice(&c[..3]);
    }
    let mut buf = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut buf, w, h);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        enc.write_header()
            .expect("png header")
            .write_image_data(&rgb)
            .expect("png data");
    }
    std::fs::File::create(&out_path)
        .and_then(|mut f| f.write_all(&buf))
        .expect("write png");
    out_path
}

fn png_name(path: &str) -> String {
    let (base, ext) = match path.rfind('.') {
        Some(i) => (&path[..i], &path[i..]),
        None => (path, ""),
    };
    if ext.eq_ignore_ascii_case(".bmp") {
        format!("{base}.png")
    } else {
        path.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bmp_request_is_renamed_to_png() {
        assert_eq!(png_name("target/shot/app.bmp"), "target/shot/app.png");
        assert_eq!(png_name("target/shot/APP.BMP"), "target/shot/APP.png");
        // 已经是别的扩展名/无扩展名 → 原样（不猜第三种口径）
        assert_eq!(png_name("a/b.png"), "a/b.png");
        assert_eq!(png_name("a/b"), "a/b");
    }

    /// 编码→解码往返必须逐像素等于打平后的输入：像素闸门与目检看的是同一份数
    #[test]
    fn png_round_trip_preserves_pixels() {
        let dir = std::env::temp_dir().join(format!("crabpad-shot-{}", std::process::id()));
        let px = vec![
            10, 20, 30, 0, // alpha 被丢弃
            200, 100, 50, 255, 0, 0, 0, 128, 255, 255, 255, 255,
        ];
        let saved = write(&dir.join("f.bmp").to_string_lossy(), 2, 2, &px);
        assert!(saved.ends_with(".png"), "落盘名要指向真实格式: {saved}");
        let bytes = std::fs::read(&saved).expect("read back");
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "PNG 魔数");

        let d = png::Decoder::new(std::io::Cursor::new(&bytes));
        let mut r = d.read_info().expect("png info");
        let size = r.output_buffer_size().expect("png output size");
        let mut buf = vec![0u8; size];
        let out = r.next_frame(&mut buf).expect("decode");
        // 2×2 的 RGB8 = 12 字节（曾按 6 断言，把 alpha 误当成了「已打平后的一半」）
        assert_eq!((buf.len(), out.color_type), (12, png::ColorType::Rgb));
        assert_eq!(buf, vec![10, 20, 30, 200, 100, 50, 0, 0, 0, 255, 255, 255]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn mismatched_buffer_is_named_in_the_panic() {
        // 尺寸/像素数不一致时（曾会 panic 成无信息越界索引）要说清是哪个尺寸错了
        let r = std::panic::catch_unwind(|| {
            write(&std::env::temp_dir().join("never.bmp").to_string_lossy(), 4, 4, &[0; 8])
        });
        assert!(r.is_err());
    }
}

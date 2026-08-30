//! 宿主文件服务：读（编码检测）/ 写（保码写回）/ 系统对话框（rfd）/ 本地图片读取（P3 预览）
//! / 截图粘贴落盘（P3：md 目录 assets/ 下保存剪贴板图片，返回相对引用路径）。
//! 桥 fileOpen/fileSave/fileSaveAs/readImage/imagePaste 的纯文件层；编排（回发消息/recent 更新）在 main.rs。

use std::path::{Path, PathBuf};

use crate::ffi::local_timestamp;
use crate::lang::{self, Encoding};

/// 读取上限（P2 评估大文件流式方案）
const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;

pub(crate) struct FileContent {
    pub text: String,
    pub encoding: String,
    pub format: String,
}

/// 读取文件：编码自动检测 + 解码 + 格式识别
pub(crate) fn read_file(path: &str) -> Result<FileContent, String> {
    let p = Path::new(path);
    let meta = std::fs::metadata(p).map_err(|e| format!("无法读取: {e}"))?;
    if meta.len() > MAX_FILE_BYTES {
        return Err(format!("文件 {}MB 超过 32MB 上限", meta.len() / 1024 / 1024));
    }
    let bytes = std::fs::read(p).map_err(|e| format!("无法读取: {e}"))?;
    let (enc, _bom) = Encoding::detect(&bytes);
    let text = enc.decode(&bytes);
    let format = lang::detect(Some(p)).name();
    Ok(FileContent {
        text,
        encoding: enc.name().to_string(),
        format: format.to_string(),
    })
}

/// 写入文件：按指定编码（保码写回，带 BOM 的编码保留 BOM）。
/// encoding 省略（None）= 纯 UTF-8 无 BOM（新文件默认语义）。返回实际写入字节数。
pub(crate) fn write_file(path: &str, text: &str, encoding: Option<&str>) -> Result<usize, String> {
    let (enc, with_bom) = match encoding {
        Some(name) => (
            Encoding::from_name(name).ok_or_else(|| format!("不支持的编码: {name}"))?,
            true, // 显式指定编码 = 打开时带了 BOM 的场景，保留
        ),
        None => (Encoding::Utf8, false),
    };
    let mut bytes = enc.encode(text);
    if with_bom {
        if let Some(bom) = enc.bom_bytes() {
            bytes.splice(0..0, bom.iter().copied());
        }
    }
    let n = bytes.len();
    std::fs::write(Path::new(path), bytes).map_err(|e| format!("无法写入: {e}"))?;
    Ok(n)
}

/// 系统打开对话框（UI 线程；None = 用户取消）
pub(crate) fn prompt_open() -> Option<PathBuf> {
    rfd::FileDialog::new().add_filter("所有文件", &["*"]).pick_file()
}

/// 系统另存为对话框（default_name 预填文件名；None = 用户取消）
pub(crate) fn prompt_save(default_name: &str) -> Option<PathBuf> {
    rfd::FileDialog::new().set_file_name(default_name).save_file()
}

/// 图片读取上限（P3 预览；base64 后体积约 ×4/3，8MB 图片 data URL ≈ 10.7MB）
const MAX_IMAGE_BYTES: u64 = 8 * 1024 * 1024;

/// 常见图片扩展名 → MIME（白名单外扩展名拒绝读取；`..` 路径穿越由桥层拦截）
fn image_mime(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        _ => return None,
    })
}

/// base64 标准字母表（不引入 base64 crate，内置实现）
const BASE64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// 标准 base64 编码（含尾部 '=' 填充；输出长度恒为 4 的倍数）
pub(crate) fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(BASE64_TABLE[(n >> 18 & 0x3f) as usize] as char);
        out.push(BASE64_TABLE[(n >> 12 & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 { BASE64_TABLE[(n >> 6 & 0x3f) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { BASE64_TABLE[(n & 0x3f) as usize] as char } else { '=' });
    }
    out
}

/// 读取本地图片 → data URL（P3 预览 readImage 桥的文件层）：
/// 扩展名白名单 + 8MB 上限 + base64 内联（svg 亦走 base64，统一 data:<mime>;base64,… 形态）
pub(crate) fn read_image(path: &str) -> Result<String, String> {
    let p = Path::new(path);
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let mime = image_mime(&ext).ok_or("不支持的图片格式")?;
    let meta = std::fs::metadata(p).map_err(|e| format!("无法读取: {e}"))?;
    if meta.len() > MAX_IMAGE_BYTES {
        return Err(format!("图片 {}MB 超过 8MB 上限", meta.len() / 1024 / 1024));
    }
    let bytes = std::fs::read(p).map_err(|e| format!("无法读取: {e}"))?;
    Ok(format!("data:{mime};base64,{}", base64_encode(&bytes)))
}

/// 标准 base64 解码（与 base64_encode 配对；P3 截图粘贴用）。
/// 输入须为含 '=' 填充、总长 4 的倍数的标准形态（前端 FileReader data URL 去前缀后即此形态）。
pub(crate) fn base64_decode(s: &str) -> Result<Vec<u8>, String> {
    let body = s.trim_end_matches('=');
    if s.len() % 4 != 0 || s.len() - body.len() > 2 {
        return Err("非法 base64 长度".to_string());
    }
    if !body.bytes().all(|b| matches!(b, b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'+' | b'/')) {
        return Err("非法 base64 字符".to_string());
    }
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let mut acc: u32 = 0;
    let mut nbits: u32 = 0;
    for b in body.bytes() {
        let v = match b {
            b'A'..=b'Z' => u32::from(b - b'A'),
            b'a'..=b'z' => u32::from(b - b'a' + 26),
            b'0'..=b'9' => u32::from(b - b'0' + 52),
            b'+' => 62,
            _ => 63, // '/'（字符集已在上方校验）
        };
        acc = (acc << 6) | v;
        nbits += 6;
        if nbits >= 8 {
            nbits -= 8;
            out.push((acc >> nbits) as u8);
        }
    }
    Ok(out)
}

/// 剪贴板图片字节 → 扩展名（魔数嗅探；截图粘贴不信任前端声明的 MIME，未知格式 None）
fn sniff_image_ext(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
        Some("png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else if bytes.starts_with(b"GIF8") {
        Some("gif")
    } else if bytes.starts_with(b"BM") {
        Some("bmp")
    } else if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        Some("webp")
    } else {
        None
    }
}

/// 截图粘贴落盘（P3 imagePaste 桥的文件层）：md 文件目录下 assets/截图-yyyymmdd-hhmmss.<ext>；
/// 同秒重名追加 -2/-3…（上限 99）；返回相对 md 目录的引用路径（'/' 分隔，可直接入 Markdown）
pub(crate) fn save_pasted_image(md_path: &str, data_base64: &str) -> Result<String, String> {
    let bytes = base64_decode(data_base64)?;
    if bytes.is_empty() {
        return Err("截图数据为空".to_string());
    }
    let ext = sniff_image_ext(&bytes).ok_or("无法识别的图片格式")?;
    let dir = Path::new(md_path)
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .ok_or_else(|| "无法确定 Markdown 文件目录".to_string())?;
    let assets = dir.join("assets");
    std::fs::create_dir_all(&assets).map_err(|e| format!("无法创建 assets 目录: {e}"))?;
    let stamp = local_timestamp();
    let mut seq = 1u32;
    let file_name = loop {
        let name = if seq == 1 {
            format!("截图-{stamp}.{ext}")
        } else {
            format!("截图-{stamp}-{seq}.{ext}")
        };
        if !assets.join(&name).exists() {
            break name;
        }
        seq += 1;
        if seq > 99 {
            return Err("同一秒同名截图过多".to_string());
        }
    };
    std::fs::write(assets.join(&file_name), &bytes)
        .map_err(|e| format!("无法写入截图: {e}"))?;
    Ok(format!("assets/{file_name}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 编码往返：UTF-8 / UTF-8+BOM / GBK / UTF-16LE+BOM 写入→读出，文本与编码名一致
    #[test]
    fn write_then_read_roundtrips_encodings() {
        let dir = std::env::temp_dir().join(format!("crabpad_host_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let text = "蟹编辑器 CrabPad 中文内容 ABC 123";

        for (i, enc) in ["UTF-8", "GBK", "UTF-16LE", "UTF-16BE"].iter().enumerate() {
            let p = dir.join(format!("rt{i}.txt"));
            let ps = p.to_string_lossy().into_owned();
            write_file(&ps, text, Some(enc)).expect("写入");
            let fc = read_file(&ps).expect("读回");
            assert_eq!(fc.text, text, "{enc} 往返文本不一致");
            assert_eq!(fc.encoding, *enc, "{enc} 往返编码名不一致");
        }

        // 无 encoding 参数 = UTF-8 无 BOM
        let p = dir.join("noenc.txt");
        let ps = p.to_string_lossy().into_owned();
        write_file(&ps, text, None).unwrap();
        let raw = std::fs::read(&p).unwrap();
        assert_ne!(raw[0], 0xEF, "无 encoding 参数不应写 BOM");
        let fc = read_file(&ps).unwrap();
        assert_eq!(fc.text, text);

        // 不支持的编码名
        assert!(write_file(&ps, text, Some("Latin-1")).is_err());

        // 读不存在文件
        assert!(read_file("Z:/definitely/not/exist.txt").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// base64 已知向量（RFC 4648）+ 任意长度输出恒为 4 的倍数（data URL 拼接前提）
    #[test]
    fn base64_encoder_known_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"h"), "aA==");
        assert_eq!(base64_encode(b"he"), "aGU=");
        assert_eq!(base64_encode(b"hello"), "aGVsbG8=");
        assert_eq!(base64_encode(&[0xff, 0xef, 0xff]), "/+//");
        for n in 0..=64usize {
            assert_eq!(base64_encode(&vec![0xa5; n]).len() % 4, 0, "长度 {n} 输出应补齐到 4 的倍数");
        }
    }

    /// read_image：png 头 → data:image/png;base64 前缀；白名单外扩展名 / 不存在文件拒绝
    #[test]
    fn read_image_guards_and_data_url() {
        let dir = std::env::temp_dir().join(format!("crabpad_img_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // PNG 魔数头（内容不校验，仅验证读取+编码链路）
        let p = dir.join("dot.png");
        std::fs::write(&p, [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]).unwrap();
        let url = read_image(&p.to_string_lossy()).expect("读取 png");
        assert_eq!(url, format!("data:image/png;base64,{}", base64_encode(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A])));

        // jpg 大小写扩展名等价（jpeg 二级映射）
        let p = dir.join("pic.JPG");
        std::fs::write(&p, [0xFF, 0xD8]).unwrap();
        assert!(read_image(&p.to_string_lossy()).unwrap().starts_with("data:image/jpeg;base64,"));

        // 白名单外扩展名拒绝
        let t = dir.join("x.txt");
        std::fs::write(&t, b"hello").unwrap();
        assert_eq!(read_image(&t.to_string_lossy()).unwrap_err(), "不支持的图片格式");

        // 不存在文件拒绝
        assert!(read_image("Z:/definitely/not/exist.png").is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// base64 解码已知向量（与编码器 RFC 4648 向量互逆）+ 0..=64 全长度编解码往返
    #[test]
    fn base64_decoder_known_vectors_and_roundtrip() {
        assert_eq!(base64_decode("").unwrap(), b"");
        assert_eq!(base64_decode("aA==").unwrap(), b"h");
        assert_eq!(base64_decode("aGU=").unwrap(), b"he");
        assert_eq!(base64_decode("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64_decode("/+//").unwrap(), vec![0xff, 0xef, 0xff]);
        for n in 0..=64usize {
            let data: Vec<u8> = (0..n).map(|i| (i * 37 + 11) as u8).collect();
            assert_eq!(base64_decode(&base64_encode(&data)).unwrap(), data, "长度 {n} 往返不一致");
        }
        // 非法输入拒绝：未补齐 / 非法字符 / 填充超限
        assert!(base64_decode("aGVsbG8").is_err());
        assert!(base64_decode("aGVs!G8=").is_err());
        assert!(base64_decode("AAAA====").is_err());
    }

    /// save_pasted_image：PNG/JPEG 魔数 → assets/截图-*.{png,jpg} + 相对路径回值；
    /// 同秒重名追加序号；未知魔数 / 非法 base64 / 无父目录拒绝
    #[test]
    fn save_pasted_image_guards_and_paths() {
        let dir = std::env::temp_dir().join(format!("crabpad_paste_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let md = dir.join("note.md");
        std::fs::write(&md, b"# t").unwrap();
        let mds = md.to_string_lossy().into_owned();

        let png = [0x89u8, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
        let rel = save_pasted_image(&mds, &base64_encode(&png)).expect("落盘");
        assert!(rel.starts_with("assets/截图-") && rel.ends_with(".png"), "相对路径形态: {rel}");
        let written = std::fs::read(dir.join(rel.replace('/', "\\"))).expect("文件应存在");
        assert_eq!(written, png);

        // 同秒重名（时间戳跨秒亦不等）→ 序号后缀区分
        let rel2 = save_pasted_image(&mds, &base64_encode(&png)).expect("落盘 2");
        assert_ne!(rel, rel2);

        // JPEG 魔数 → .jpg
        let rel3 = save_pasted_image(&mds, &base64_encode(&[0xFF, 0xD8, 0xFF, 0xE0])).unwrap();
        assert!(rel3.ends_with(".jpg"));

        // 未知魔数 / 空数据 / 非法 base64 拒绝
        assert_eq!(save_pasted_image(&mds, &base64_encode(b"plain")).unwrap_err(), "无法识别的图片格式");
        assert_eq!(save_pasted_image(&mds, "").unwrap_err(), "截图数据为空");
        assert!(save_pasted_image(&mds, "!!!").is_err());

        // 无父目录的裸文件名（相对路径 md）拒绝，不在 cwd 误建 assets/
        assert_eq!(
            save_pasted_image("a.md", &base64_encode(&png)).unwrap_err(),
            "无法确定 Markdown 文件目录"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}

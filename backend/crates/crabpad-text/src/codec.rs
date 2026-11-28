//! BOM 探测、指定编码重读与保存编码；保持产品原有编码名和容错语义。

/// 文件大小上限（MVP：rope 全量装载；大文件虚拟化属 K5 会话批次）
pub const MAX_OPEN_BYTES: u64 = 32 * 1024 * 1024;

/// 编码探测 + 解码。返回 (文本, 编码名)。
/// UTF-16 的两种字节序按 BOM 区分，保存时保留对应编码。
pub fn detect_and_decode(bytes: &[u8]) -> (String, &'static str) {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        let (s, _, _) = encoding_rs::UTF_8.decode(&bytes[3..]);
        return (s.into_owned(), "UTF-8 BOM");
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let (s, _, _) = encoding_rs::UTF_16LE.decode(&bytes[2..]);
        return (s.into_owned(), "UTF-16LE");
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let (s, _, _) = encoding_rs::UTF_16BE.decode(&bytes[2..]);
        return (s.into_owned(), "UTF-16BE");
    }
    if std::str::from_utf8(bytes).is_ok() {
        return (String::from_utf8_lossy(bytes).into_owned(), "UTF-8");
    }
    let (s, _, _) = encoding_rs::GBK.decode(bytes);
    (s.into_owned(), "GBK")
}

/// 按指定编码名解码（「以指定编码重读」fileReinterpret；不做自动检测）。
/// 返回 (文本, bom)。编码白名单与前端 `encRules.ENCODINGS` 镜像：
/// `UTF-8` / `GBK` / `UTF-16LE` / `UTF-16BE`（非法名即回错，老架构
/// `Encoding::from_name` 同语义）。剥 BOM + lossy（与 `detect_and_decode` 同源）。
pub fn decode_as(bytes: &[u8], encoding: &str) -> Result<(String, bool), String> {
    match encoding {
        "UTF-8" => {
            let bom = bytes.starts_with(&[0xEF, 0xBB, 0xBF]);
            let body = if bom { &bytes[3..] } else { bytes };
            let (s, _, _) = encoding_rs::UTF_8.decode(body);
            Ok((s.into_owned(), bom))
        }
        "GBK" => {
            let (s, _, _) = encoding_rs::GBK.decode(bytes);
            Ok((s.into_owned(), false))
        }
        "UTF-16LE" => {
            let bom = bytes.starts_with(&[0xFF, 0xFE]);
            let body = if bom { &bytes[2..] } else { bytes };
            let (s, _, _) = encoding_rs::UTF_16LE.decode(body);
            Ok((s.into_owned(), bom))
        }
        "UTF-16BE" => {
            let bom = bytes.starts_with(&[0xFE, 0xFF]);
            let body = if bom { &bytes[2..] } else { bytes };
            let (s, _, _) = encoding_rs::UTF_16BE.decode(body);
            Ok((s.into_owned(), bom))
        }
        other => Err(format!("不支持的编码：{other}")),
    }
}

/// 按指定编码名读取文件（fileReinterpret 宿主侧）。超 `max_bytes` 拒绝
/// （大文件纵深防御，老架构 `large_file_threshold_mb` 同口径）。
pub fn read_file_as(path: &str, encoding: &str, max_bytes: u64) -> Result<(String, bool), String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("无法读取文件元数据：{e}"))?;
    if meta.len() > max_bytes {
        return Err(format!("文件过大（>{max_bytes} 字节），不支持按编码重读"));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("读取失败：{e}"))?;
    decode_as(&bytes, encoding)
}

/// 按编码名编码（保存写回）。未知编码名按 UTF-8。
pub fn save_encode(text: &str, encoding: &str) -> Vec<u8> {
    save_encode_with_bom(text, encoding, save_bom(encoding, None))
}

pub(crate) fn save_bom(encoding: &str, explicit: Option<bool>) -> bool {
    encoding != "GBK" && explicit.unwrap_or(matches!(encoding, "UTF-8 BOM" | "UTF-16LE" | "UTF-16BE"))
}

/// 显式 BOM 位编码（「BOM 可见可控」语义，对齐主产品 write_file 的显式位口径）。
///
/// 血训（老架构 f856759）：打开**无 BOM 的 UTF-8** 文件后原样保存，曾被无条件塞
/// BOM。因此此处 BOM 由调用方显式给出，不做「按编码名猜」：
/// - `bom == true`  → UTF-8 前置 EF BB BF；UTF-16 按字节序写 FF FE 或 FE FF
/// - `bom == false` → 一律不写 BOM 头
/// - GBK 无 BOM 概念，bom 参数被忽略
pub fn save_encode_with_bom(text: &str, encoding: &str, bom: bool) -> Vec<u8> {
    // 编码名归一：探测端可能给 "UTF-8 BOM"，显式位优先
    let base = match encoding {
        "UTF-8 BOM" => "UTF-8",
        other => other,
    };
    match base {
        "UTF-16LE" | "UTF-16BE" => {
            let ordered = if base == "UTF-16BE" { u16::to_be_bytes } else { u16::to_le_bytes };
            let mut v = Vec::with_capacity(text.len() + 2);
            if bom {
                v.extend(ordered(0xfeff));
            }
            v.extend(text.encode_utf16().flat_map(ordered));
            v
        }
        "GBK" => {
            let (enc, _, _) = encoding_rs::GBK.encode(text);
            enc.into_owned()
        }
        // UTF-8（含缺省）：BOM 由显式位决定，不按编码名猜
        _ => {
            let mut v = Vec::with_capacity(text.len() + 3);
            if bom {
                v.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
            }
            v.extend_from_slice(text.as_bytes());
            v
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_bom_and_encodings() {
        assert_eq!(detect_and_decode("你好".as_bytes()), ("你好".into(), "UTF-8"));
        let mut bom = vec![0xEF, 0xBB, 0xBF];
        bom.extend_from_slice(b"hi");
        assert_eq!(detect_and_decode(&bom), ("hi".into(), "UTF-8 BOM"));
        // GBK「中文」= D6 D0 CE C4（严格 UTF-8 校验不过 → GBK 回退）
        assert_eq!(detect_and_decode(&[0xD6, 0xD0, 0xCE, 0xC4]), ("中文".into(), "GBK"));
        // UTF-16LE BOM
        let u16le: Vec<u8> = "A".encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        let mut with_bom = vec![0xFF, 0xFE];
        with_bom.extend_from_slice(&u16le);
        assert_eq!(detect_and_decode(&with_bom), ("A".into(), "UTF-16LE"));
    }

    #[test]
    fn utf16be_save_roundtrips_multibyte_text_with_and_without_bom() {
        let text = "A中😀";
        let raw = [0x00, 0x41, 0x4e, 0x2d, 0xd8, 0x3d, 0xde, 0x00];
        let marked = [&[0xfe, 0xff][..], &raw].concat();
        assert_eq!(detect_and_decode(&marked), (text.into(), "UTF-16BE"));
        assert_eq!(save_encode(text, "UTF-16BE"), marked);
        assert_eq!(save_encode_with_bom(text, "UTF-16BE", true), marked);
        assert_eq!(save_encode_with_bom(text, "UTF-16BE", false), raw);
    }

    #[test]
    fn save_encode_roundtrip() {
        for enc in ["UTF-8", "UTF-8 BOM", "GBK", "UTF-16LE"] {
            let bytes = save_encode("中文mix", enc);
            let (text, detected) = detect_and_decode(&bytes);
            assert_eq!(text, "中文mix", "roundtrip {enc}");
            assert_eq!(detected, enc, "detect {enc}");
        }
    }

    #[test]
    fn gbk_unmappable_is_lossless_enough() {
        // GBK 编码日文假名不可映射 → lossy 替换；探测端不误判 UTF-8
        let bytes = save_encode("ハロ", "GBK");
        let (text, enc) = detect_and_decode(&bytes);
        assert_eq!(enc, "GBK");
        assert!(text.contains('\u{FFFD}') || text == "ハロ");
    }

    #[test]
    fn decode_as_named_encodings_and_bom() {
        // UTF-8 无 BOM / 有 BOM
        assert_eq!(decode_as("你好".as_bytes(), "UTF-8").unwrap(), ("你好".into(), false));
        let mut u8bom = vec![0xEF, 0xBB, 0xBF];
        u8bom.extend_from_slice("hi".as_bytes());
        assert_eq!(decode_as(&u8bom, "UTF-8").unwrap(), ("hi".into(), true));
        // GBK「中文」= D6 D0 CE C4，恒无 BOM
        assert_eq!(decode_as(&[0xD6, 0xD0, 0xCE, 0xC4], "GBK").unwrap(), ("中文".into(), false));
        // UTF-16LE（带 BOM 剥除）
        let mut u16le = vec![0xFF, 0xFE];
        u16le.extend("A".encode_utf16().flat_map(|u| u.to_le_bytes()));
        assert_eq!(decode_as(&u16le, "UTF-16LE").unwrap(), ("A".into(), true));
        // UTF-16BE
        let mut u16be = vec![0xFE, 0xFF];
        u16be.extend("A".encode_utf16().flat_map(|u| u.to_be_bytes()));
        assert_eq!(decode_as(&u16be, "UTF-16BE").unwrap(), ("A".into(), true));
        let gbk = save_encode("中文", "GBK");
        assert_eq!(decode_as(&gbk, "GBK").unwrap(), ("中文".into(), false));
        assert!(decode_as(b"x", "BOGUS").is_err());
    }

    #[test]
    fn read_file_as_rejects_oversize_and_reads_named_encoding() {
        let dir = std::env::temp_dir().join(format!("crabpad-rfa-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("gbk.txt");
        std::fs::write(&p, save_encode("中文", "GBK")).unwrap();
        let (text, bom) = read_file_as(&p.to_string_lossy(), "GBK", 1024).unwrap();
        assert_eq!(text, "中文");
        assert!(!bom);
        let err = read_file_as(&p.to_string_lossy(), "GBK", 1).unwrap_err();
        assert!(err.contains("过大"), "err={err}");
        std::fs::remove_dir_all(&dir).ok();
    }
}

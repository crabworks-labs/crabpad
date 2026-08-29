//! 宿主文件服务：读（编码检测）/ 写（保码写回）/ 系统对话框（rfd）。
//! 桥 fileOpen/fileSave/fileSaveAs 的纯文件层；编排（回发消息/recent 更新）在 main.rs。

use std::path::{Path, PathBuf};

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
}

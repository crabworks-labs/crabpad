//! 产品平台服务：文件对话框 / Win32 剪贴板 / 工作区取数 / 窗口落位。
//!
//! chrome（QuickJS×Vue）只呈现状态与转发事件；平台差异留在本模块。
//! 文本编码与文件重读委托独立的 crabpad-text，兼容旧调用路径，不复制业务实现。

pub use crabpad_text::{MAX_OPEN_BYTES, decode_as, detect_and_decode, read_file_as, save_encode,
    save_encode_with_bom};

/// 资源根拒绝符号链接；Windows junction/mount point 同属 reparse point。
pub fn is_link_metadata(metadata: &std::fs::Metadata) -> bool {
    crabpad_runtime::platform::is_link_metadata(metadata)
}

/// Refuse in-place replacement when another directory entry shares this file's contents.
pub fn ensure_single_link(file: &std::fs::File) -> Result<(), String> {
    crabpad_runtime::platform::ensure_single_link(file)
}

/// 一次性可读错误（热修 §6.3 资产对账失败用），统一委托给 SDK 跨平台平台层。
pub fn fatal_message_box(title: &str, message: &str) {
    let _ = crabpad_runtime::platform::message_box(&crabpad_runtime::platform::MessageBoxOptions {
        owner: 0,
        title: title.to_string(),
        message: message.to_string(),
        kind: crabpad_runtime::platform::MessageBoxKind::Error,
        buttons: crabpad_runtime::platform::MessageBoxButtons::Ok,
    });
}

/// 打开文件对话框（comdlg32 GetOpenFileNameW；独占模态自泵消息循环，
/// 与宿主单消息循环约定不冲突——对话框期间宿主事件暂停）。
pub fn open_dialog() -> Option<std::path::PathBuf> {
    crabpad_runtime::platform::open_file_dialog(None).ok().flatten()
}

/// 所有者显式绑定本产品窗口；系统对话框故障不是用户取消。
/// 统一委托给 SDK 跨平台 `crabpad_runtime::platform::save_file`。
pub fn save_dialog(owner: Option<&crabpad_runtime::window::DesktopWindow>, default_name: &str) -> Result<Option<std::path::PathBuf>, String> {
    let owner_handle = match owner {
        Some(win) => win.dialog_owner().map_err(|e| format!("无法取得文件对话框所属窗口：{e}"))?,
        None => 0,
    };
    crabpad_runtime::platform::save_file(&crabpad_runtime::platform::SaveFileOptions {
        owner: owner_handle,
        title: None,
        default_name: (!default_name.is_empty()).then(|| default_name.to_string()),
        extensions: Vec::new(),
    })
}

/// WAV 录音选择对话框（会议域「导入录音」；带类型过滤器，收 16k/单声道/PCM16）
pub fn open_wav_dialog() -> Option<std::path::PathBuf> {
    crabpad_runtime::platform::open_file_dialog(Some("WAV 录音（16kHz 单声道 PCM）\0*.wav\0所有文件\0*.*\0"))
        .ok().flatten()
}

/// 日志读取的文件身份由平台层提供，轮转换文件不能误认成原文件追加。
pub fn open_log_file(path: &std::path::Path) -> Result<(std::fs::File, String), String> {
    let file = std::fs::File::open(path).map_err(|error| format!("无法打开日志：{error}"))?;
    let identity = crabpad_runtime::platform::file_identity(&file)?;
    Ok((file, identity))
}

/// 一次选择多个本地/已挂载日志，取消返回空集合；不打开或改写编辑器标签。
pub fn open_log_dialog(owner: Option<&crabpad_runtime::window::DesktopWindow>) -> Result<Vec<std::path::PathBuf>, String> {
    let owner = match owner {
        Some(window) => window.dialog_owner().map_err(|error| format!("无法取得日志选择所属窗口：{error}"))?,
        None => 0,
    };
    crabpad_runtime::platform::open_files_dialog(owner,
        "日志及轮转切片\0*.log;*.log.*\0所有文件\0*.*\0", 128)
        .map(|paths| paths.unwrap_or_default())
}

/// 目录选择对话框（工作区/缓存目录），统一委托给 SDK 跨平台 `crabpad_runtime::platform::open_folder`。
pub fn open_dir_dialog(title: &str) -> Option<std::path::PathBuf> {
    crabpad_runtime::platform::open_folder(&crabpad_runtime::platform::OpenFolderOptions {
        owner: 0,
        title: (!title.is_empty()).then(|| title.to_string()),
    })
    .ok()
    .flatten()
}

/// 标准目录是否存在（工作区打开校验；文件/不存在均 false）
pub fn dir_exists(path: &str) -> bool {
    std::fs::metadata(path).map(|m| m.is_dir()).unwrap_or(false)
}

/// 分离启动外部命令；实现由 SDK 平台层持有。
pub fn run_command_detached(command_line: &str) -> Result<(), String> {
    crabpad_runtime::platform::run_command_detached(command_line)
}

/// 资源管理器定位文件（A.22 对齐老 `ffi::reveal_in_explorer`）；实现由 SDK 平台层持有。
pub fn reveal_in_explorer(path: &str) {
    if let Err(error) = crabpad_runtime::platform::reveal_in_file_manager(std::path::Path::new(path)) {
        eprintln!("reveal: {error}");
    }
}

/// Product compatibility surface over the shared platform clipboard.
pub fn clipboard_get() -> Option<String> {
    crabpad_runtime::platform::clipboard_get().ok()
}

pub fn clipboard_set(text: &str) {
    if let Err(error) = crabpad_runtime::platform::clipboard_set(text) {
        eprintln!("clipboard: {error}");
    }
}

pub fn primary_work_area() -> Option<(i32, i32, i32, i32)> {
    crabpad_runtime::platform::primary_work_area()
}

/// 首屏落位：把窗口夹进工作区并居中，返回物理像素坐标。
pub fn place_in_work_area(work: (i32, i32, i32, i32), w: u32, h: u32) -> (i32, i32, u32, u32) {
    crabpad_runtime::window::place_in_work_area(work, w, h)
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
        assert_eq!(
            decode_as(&[0xD6, 0xD0, 0xCE, 0xC4], "GBK").unwrap(),
            ("中文".into(), false)
        );

        // UTF-16LE（带 BOM 剥除）
        let mut u16le = vec![0xFF, 0xFE];
        u16le.extend("A".encode_utf16().flat_map(|u| u.to_le_bytes()));
        assert_eq!(decode_as(&u16le, "UTF-16LE").unwrap(), ("A".into(), true));
        // UTF-16BE
        let mut u16be = vec![0xFE, 0xFF];
        u16be.extend("A".encode_utf16().flat_map(|u| u.to_be_bytes()));
        assert_eq!(decode_as(&u16be, "UTF-16BE").unwrap(), ("A".into(), true));

        // UTF-8 乱码按 GBK 重读 → 修复（字节仍是原 GBK 字节）
        let gbk = save_encode("中文", "GBK");
        assert_eq!(decode_as(&gbk, "GBK").unwrap(), ("中文".into(), false));

        // 非法编码拒绝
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

        // 超上限拒绝（不改文件）
        let err = read_file_as(&p.to_string_lossy(), "GBK", 1).unwrap_err();
        assert!(err.contains("过大"), "err={err}");

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn run_command_detached_rejects_missing_executable_and_empty() {
        assert!(run_command_detached("   ").is_err());
        let err = run_command_detached("Z:\\definitely_nonexistent_crabpad_cmd_99999.exe").unwrap_err();
        assert!(err.contains("无法启动命令"), "err={err}");
    }

    #[test]
    fn place_in_work_area_centers_and_clamps() {
        // 1920x1080 主屏、底部 48px 任务栏 ⇒ 工作区 0,0..1920,1032
        let work = (0, 0, 1920, 1032);
        assert_eq!(place_in_work_area(work, 800, 600), (560, 216, 800, 600));
        // 比工作区还高：夹到工作区尺寸——真机缺陷就是状态栏整条被任务栏盖住
        assert_eq!(place_in_work_area(work, 1920, 1440), (0, 0, 1920, 1032));
        // 负原点副屏：居中按工作区自身坐标算，不能拿绝对值当原点
        assert_eq!(
            place_in_work_area((-1920, 0, -100, 1000), 800, 600),
            (-1410, 200, 800, 600)
        );
    }

    #[test]
    fn ensure_single_link_rejects_hard_linked_files() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("crabpad-hardlinks-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("shown.txt");
        std::fs::write(&path, b"shared contents").unwrap();

        let file = std::fs::File::open(&path).unwrap();
        ensure_single_link(&file).unwrap();
        drop(file);

        std::fs::hard_link(&path, dir.join("hidden.md")).unwrap();
        let file = std::fs::File::open(&path).unwrap();
        let error = ensure_single_link(&file).unwrap_err();
        assert!(error.contains("硬链接"), "{error}");

        drop(file);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

//! App 宿主服务（App 骨架批次）：文件对话框 / 编码读写 / Win32 剪贴板。
//!
//! 职责边界（AGENTS.md 约定 10「前端只展示，业务在宿主」的 V 线对应物）：
//! chrome（QuickJS×Vue）只呈现 tab/状态与转发事件；文件 IO/编码/剪贴板全在本模块
//! （Rust）。纯函数（detect_and_decode/save_encode）headless 单测覆盖。
//!
//! 编码策略（MVP 口径，对齐主产品 chardetng 语义的子集）：
//! BOM 权威（UTF-8/UTF-16LE）→ 严格 UTF-8 校验通过 → GBK 回退（lossy）。
//! 保存按探测到的编码原样写回（不做转码；转码属后续批次）。

use std::ffi::OsStr;
use std::os::windows::ffi::{OsStrExt, OsStringExt};

/// 文件大小上限（MVP：rope 全量装载；大文件虚拟化属 K5 会话批次）
pub const MAX_OPEN_BYTES: u64 = 32 * 1024 * 1024;

/// 编码探测 + 解码。返回 (文本, 编码名)。
/// UTF-16BE BOM 文件极少见，MVP 按容错解码（lossy）不单列编码名。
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

/// 按编码名编码（保存写回）。未知编码名按 UTF-8。
pub fn save_encode(text: &str, encoding: &str) -> Vec<u8> {
    match encoding {
        "UTF-8 BOM" => {
            let mut v = vec![0xEF, 0xBB, 0xBF];
            v.extend_from_slice(text.as_bytes());
            v
        }
        "UTF-16LE" => {
            // BOM 前置（探测端依赖 BOM 权威；无 BOM 的 UTF-16 无法与 GBK 区分）
            let mut v = vec![0xFF, 0xFE];
            v.extend(text.encode_utf16().flat_map(|u| u.to_le_bytes()));
            v
        }
        "GBK" => {
            let (enc, _, _) = encoding_rs::GBK.encode(text);
            enc.into_owned()
        }
        _ => text.as_bytes().to_vec(),
    }
}

/// 显式 BOM 位编码（「BOM 可见可控」语义，对齐主产品 write_file 的显式位口径）。
///
/// 血训（老架构 f856759）：打开**无 BOM 的 UTF-8** 文件后原样保存，曾被无条件塞
/// BOM。因此此处 BOM 由调用方显式给出，不做「按编码名猜」：
/// - `bom == true`  → UTF-8 前置 EF BB BF；UTF-16LE 前置 FF FE
/// - `bom == false` → 一律不写 BOM 头（UTF-8 原样、UTF-16LE 无 BOM 直出）
/// - GBK 无 BOM 概念，bom 参数被忽略
pub fn save_encode_with_bom(text: &str, encoding: &str, bom: bool) -> Vec<u8> {
    // 编码名归一：探测端可能给 "UTF-8 BOM"，显式位优先
    let base = match encoding {
        "UTF-8 BOM" => "UTF-8",
        other => other,
    };
    match base {
        "UTF-16LE" => {
            let mut v = Vec::with_capacity(text.len() * 2 + 2);
            if bom {
                v.extend_from_slice(&[0xFF, 0xFE]);
            }
            v.extend(text.encode_utf16().flat_map(|u| u.to_le_bytes()));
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

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain([0]).collect()
}

/// 打开文件对话框（comdlg32 GetOpenFileNameW；独占模态自泵消息循环，
/// 与宿主单消息循环约定不冲突——对话框期间宿主事件暂停）。
pub fn open_dialog() -> Option<std::path::PathBuf> {
    file_dialog(false, None)
}

/// 另存为对话框（缺省文件名）
pub fn save_dialog(default_name: &str) -> Option<std::path::PathBuf> {
    file_dialog(true, Some(default_name))
}

fn file_dialog(save: bool, default_name: Option<&str>) -> Option<std::path::PathBuf> {
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, GetSaveFileNameW, OPENFILENAMEW, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST,
    };
    // 多次尝试缓冲（长路径截断重试是桌面惯例；MVP 单次 32K 宽字符足够）
    let mut buf = [0u16; 32 * 1024];
    if let Some(name) = default_name {
        let wide = to_wide(name);
        let n = wide.len().min(buf.len());
        buf[..n].copy_from_slice(&wide[..n]);
    }
    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = std::ptr::null_mut();
    ofn.lpstrFile = buf.as_mut_ptr();
    ofn.nMaxFile = buf.len() as u32;
    ofn.Flags = OFN_PATHMUSTEXIST | if save { OFN_OVERWRITEPROMPT } else { 0 };
    let ok = if save {
        unsafe { GetSaveFileNameW(&mut ofn) }
    } else {
        unsafe { GetOpenFileNameW(&mut ofn) }
    };
    if ok == 0 {
        return None; // 用户取消（0 = cancel/error；MVP 不区分）
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(0);
    if len == 0 {
        return None;
    }
    Some(std::path::PathBuf::from(std::ffi::OsString::from_wide(&buf[..len])))
}

/// 目录选择对话框（R4 工作区「打开文件夹为工作区」）。
///
/// 用 shell32 的 `SHBrowseForFolderW` 而非 comdlg32——`GetOpenFileNameW` **不支持
/// 选目录**（只能选文件）。零新增 crate（老架构走 rfd，V 线口径是不引 UI 依赖）。
/// 独占模态自泵消息循环，与宿主的「对话框留 UI 线程」约定一致。
pub fn open_dir_dialog(title: &str) -> Option<std::path::PathBuf> {
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{
        BROWSEINFOW, SHBrowseForFolderW, SHGetPathFromIDListW,
    };
    // BIF_RETURNONLYFSDIRS（只要文件系统目录）| BIF_NEWDIALOGSTYLE（可调整大小）
    const BIF_RETURNONLYFSDIRS: u32 = 0x0000_0001;
    const BIF_NEWDIALOGSTYLE: u32 = 0x0000_0040;

    let title_wide = to_wide(title);
    let mut display = [0u16; 260];
    let mut bi: BROWSEINFOW = unsafe { std::mem::zeroed() };
    bi.hwndOwner = std::ptr::null_mut();
    bi.pszDisplayName = display.as_mut_ptr();
    bi.lpszTitle = title_wide.as_ptr();
    bi.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE;
    let pidl = unsafe { SHBrowseForFolderW(&bi) };
    if pidl.is_null() {
        return None; // 用户取消
    }
    let mut buf = [0u16; 32 * 1024];
    let ok = unsafe { SHGetPathFromIDListW(pidl, buf.as_mut_ptr()) };
    unsafe { CoTaskMemFree(pidl as *mut std::ffi::c_void) };
    if ok == 0 {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(0);
    if len == 0 {
        return None;
    }
    Some(std::path::PathBuf::from(std::ffi::OsString::from_wide(&buf[..len])))
}

/// 标准目录是否存在（工作区打开校验；文件/不存在均 false）
pub fn dir_exists(path: &str) -> bool {
    std::fs::metadata(path).map(|m| m.is_dir()).unwrap_or(false)
}

const CF_UNICODETEXT: u32 = 13;

/// 读剪贴板（CF_UNICODETEXT；非文本/占用 = None）
pub fn clipboard_get() -> Option<String> {
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, OpenClipboard,
    };
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return None;
        }
        let out = (|| {
            let h = GetClipboardData(CF_UNICODETEXT);
            if h.is_null() {
                return None;
            }
            let ptr = GlobalLock(h as HANDLE) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let mut len = 0usize;
            while *ptr.add(len) != 0 {
                len += 1;
            }
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
            GlobalUnlock(h as HANDLE);
            Some(s)
        })();
        CloseClipboard();
        out
    }
}

/// 写剪贴板（CF_UNICODETEXT；失败静默——MVP 无错误弹层通道时不动 UI）
pub fn clipboard_set(text: &str) {
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    wide.push(0);
    let bytes = wide.len() * 2;
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return;
        }
        EmptyClipboard();
        let h = GlobalAlloc(GMEM_MOVEABLE, bytes);
        if !h.is_null() {
            let ptr = GlobalLock(h as HANDLE) as *mut u16;
            if !ptr.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
                GlobalUnlock(h as HANDLE);
                SetClipboardData(CF_UNICODETEXT, h as HANDLE);
                // 所有权移交剪贴板（成功时不 GlobalFree）
            }
        }
        CloseClipboard();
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
}

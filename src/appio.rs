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

/// 一次性可读错误（热修 §6.3 资产对账失败用）。release 构建是 **GUI 子系统**
/// （`windows_subsystem = "windows"`），stderr 用户根本看不见，故走原生 MessageBoxW。
/// 独占模态自泵消息循环，与本仓「对话框留 UI 线程 / 单消息循环」约定一致。
pub fn fatal_message_box(title: &str, message: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    let t = to_wide(title);
    let m = to_wide(message);
    unsafe {
        MessageBoxW(std::ptr::null_mut(), m.as_ptr(), t.as_ptr(), MB_OK | MB_ICONERROR);
    }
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

/// WAV 录音选择对话框（会议域「导入录音」；带类型过滤器，收 16k/单声道/PCM16）
pub fn open_wav_dialog() -> Option<std::path::PathBuf> {
    file_dialog_filtered(false, None, "WAV 录音（16kHz 单声道 PCM）\0*.wav\0所有文件\0*.*\0")
}

fn file_dialog(save: bool, default_name: Option<&str>) -> Option<std::path::PathBuf> {
    file_dialog_filtered(save, default_name, "")
}

fn file_dialog_filtered(
    save: bool,
    default_name: Option<&str>,
    filter: &str,
) -> Option<std::path::PathBuf> {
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
    // 过滤器转为宽字符双 NUL 结尾（"desc\0pattern\0" × n + 终止 NUL）
    let filter_wide: Vec<u16> = if filter.is_empty() {
        Vec::new()
    } else {
        OsStr::new(filter)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    };
    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = std::ptr::null_mut();
    ofn.lpstrFile = buf.as_mut_ptr();
    ofn.nMaxFile = buf.len() as u32;
    if !filter_wide.is_empty() {
        ofn.lpstrFilter = filter_wide.as_ptr();
    }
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

/// 分离启动外部命令（A.20 对齐老架构 `ffi::run_command_detached`）：
/// 整条命令行交 `CreateProcessW` 解析（`DETACHED_PROCESS` 不接管控制台、不等待、不重定向）。
///
/// CreateProcessW 手写声明（老架构 ffi.rs 同做法）：windows-sys 0.60 的该函数
/// 签名含 SECURITY_ATTRIBUTES（需额外 Win32_Security feature），此处以
/// `*const c_void` 占位等价 ABI，零新增 feature。
pub fn run_command_detached(command_line: &str) -> Result<(), String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        DETACHED_PROCESS, PROCESS_INFORMATION, STARTUPINFOW,
    };

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateProcessW(
            lpapplicationname: *const u16,
            lpcommandline: *mut u16,
            lpprocessattributes: *const core::ffi::c_void,
            lpthreadattributes: *const core::ffi::c_void,
            binherithandles: i32,
            dwcreationflags: u32,
            lpenvironment: *const core::ffi::c_void,
            lpcurrentdirectory: *const u16,
            lpstartupinfo: *const STARTUPINFOW,
            lpprocessinformation: *mut PROCESS_INFORMATION,
        ) -> i32;
        fn GetLastError() -> u32;
    }

    let trimmed = command_line.trim();
    if trimmed.is_empty() {
        return Err("runCommand command 不能为空".into());
    }
    let mut cmd: Vec<u16> = command_line.encode_utf16().chain(std::iter::once(0)).collect();
    let mut si: STARTUPINFOW = unsafe { std::mem::zeroed() };
    si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
    let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    let ok = unsafe {
        CreateProcessW(
            std::ptr::null(),
            cmd.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            0,
            DETACHED_PROCESS,
            std::ptr::null(),
            std::ptr::null(),
            &si,
            &mut pi,
        )
    };
    if ok == 0 {
        let code = unsafe { GetLastError() };
        return Err(format!("无法启动命令（错误码 {code}）"));
    }
    unsafe {
        CloseHandle(pi.hProcess);
        CloseHandle(pi.hThread);
    }
    Ok(())
}

/// 资源管理器定位文件（A.22 对齐老 `ffi::reveal_in_explorer`）：`ShellExecuteW`
/// 以 `explorer.exe` + `/select,<path>` 打开（SW_SHOWNORMAL=1）。
///
/// ShellExecuteW 手写声明（老架构 ffi.rs 同做法）：windows-sys 0.60 的该函数要求
/// `Win32_UI_Shell` feature，此处 `#[link(name = "shell32")]` 直接声明等价 ABI，
/// 零新增 feature（与 `run_command_detached` 的 CreateProcessW 同一模式）。
pub fn reveal_in_explorer(path: &str) {
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            hwnd: *mut core::ffi::c_void,
            lpoperation: *const u16,
            lpfile: *const u16,
            lpparameters: *const u16,
            lpdirectory: *const u16,
            nshowcmd: i32,
        ) -> *mut core::ffi::c_void;
    }
    let exe: Vec<u16> = "explorer.exe".encode_utf16().chain(std::iter::once(0)).collect();
    let params: Vec<u16> = format!("/select,{path}")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            std::ptr::null(),
            exe.as_ptr(),
            params.as_ptr(),
            std::ptr::null(),
            1, // SW_SHOWNORMAL（老架构同值）
        );
    }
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

/// 主屏工作区（物理像素，已扣任务栏）`(left, top, right, bottom)`。
///
/// `SPI_GETWORKAREA` 只对主屏有意义，而本壳层从不跨屏建窗；取不到即 `None`，
/// 调用方保持系统默认落位（宁可位置一般，也不要猜错工作区把窗口推到屏外）。
/// 进程必须已是 DPI-aware（winit 建窗时已设），否则拿到的是虚拟化坐标。
pub fn primary_work_area() -> Option<(i32, i32, i32, i32)> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETWORKAREA, SystemParametersInfoW};
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    let ok = unsafe {
        SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut r as *mut RECT as *mut _, 0)
    };
    (ok == 1 && r.right > r.left && r.bottom > r.top).then_some((r.left, r.top, r.right, r.bottom))
}

/// 首屏落位（纯函数）：把 `w x h` 夹进工作区并居中，返回 `(x, y, w, h)` 物理像素。
pub fn place_in_work_area(work: (i32, i32, i32, i32), w: u32, h: u32) -> (i32, i32, u32, u32) {
    let (l, t, r, b) = work;
    let aw = (r - l).max(1) as u32;
    let ah = (b - t).max(1) as u32;
    let nw = w.min(aw);
    let nh = h.min(ah);
    (l + ((aw - nw) / 2) as i32, t + ((ah - nh) / 2) as i32, nw, nh)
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
}

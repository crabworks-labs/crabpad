//! 产品平台服务：文件对话框 / Win32 剪贴板 / 工作区取数 / 窗口落位。
//!
//! chrome（QuickJS×Vue）只呈现状态与转发事件；平台差异留在本模块。
//! 文本编码与文件重读委托独立的 crabpad-text，兼容旧调用路径，不复制业务实现。

use std::ffi::OsStr;
use std::os::windows::ffi::{OsStrExt, OsStringExt};

pub use crabpad_text::{MAX_OPEN_BYTES, decode_as, detect_and_decode, read_file_as, save_encode,
    save_encode_with_bom};

/// 资源根拒绝符号链接；Windows junction/mount point 同属 reparse point。
pub fn is_link_metadata(metadata: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_type().is_symlink() || metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    { metadata.file_type().is_symlink() }
}

/// Refuse in-place replacement when another directory entry shares this file's contents.
pub fn ensure_single_link(file: &std::fs::File) -> Result<(), String> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };

    let mut info = unsafe { std::mem::zeroed::<BY_HANDLE_FILE_INFORMATION>() };
    let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) };
    if ok == 0 {
        return Err(format!("无法确认文件硬链接数：{}", std::io::Error::last_os_error()));
    }
    if info.nNumberOfLinks != 1 {
        return Err(format!("文件存在 {} 个硬链接，无法安全替换", info.nNumberOfLinks));
    }
    Ok(())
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
    file_dialog_filtered(None, false, None, "").ok().flatten()
}

/// 所有者显式绑定本产品窗口；系统对话框故障不是用户取消。
pub fn save_dialog(owner: Option<&winit::window::Window>, default_name: &str) -> Result<Option<std::path::PathBuf>, String> {
    file_dialog_filtered(owner, true, Some(default_name), "")
}

/// WAV 录音选择对话框（会议域「导入录音」；带类型过滤器，收 16k/单声道/PCM16）
pub fn open_wav_dialog() -> Option<std::path::PathBuf> {
    file_dialog_filtered(None, false, None, "WAV 录音（16kHz 单声道 PCM）\0*.wav\0所有文件\0*.*\0").ok().flatten()
}

/// 日志读取的文件身份由平台层提供，轮转换文件不能误认成原文件追加。
pub fn open_log_file(path: &std::path::Path) -> Result<(std::fs::File, String), String> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};
    let file = std::fs::File::open(path).map_err(|e| format!("无法打开日志：{e}"))?;
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(format!("无法读取日志文件身份：{}", std::io::Error::last_os_error()));
    }
    Ok((file, format!("{}:{}:{}", info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow)))
}

/// 一次选择多个本地/已挂载日志，取消返回空集合；不打开或改写编辑器标签。
pub fn open_log_dialog(owner: Option<&winit::window::Window>) -> Result<Vec<std::path::PathBuf>, String> {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::UI::Controls::Dialogs::{CommDlgExtendedError, GetOpenFileNameW, OPENFILENAMEW,
        OFN_ALLOWMULTISELECT, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST};
    let mut buf = vec![0u16; 32 * 1024];
    let filter = to_wide("日志及轮转切片\0*.log;*.log.*\0所有文件\0*.*\0");
    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    if let Some(owner) = owner {
        let handle = owner.window_handle().map_err(|e| e.to_string())?;
        let RawWindowHandle::Win32(handle) = handle.as_raw() else { return Err("文件选择需要 Win32 窗口".into()) };
        ofn.hwndOwner = handle.hwnd.get() as _;
    }
    ofn.lpstrFile = buf.as_mut_ptr();
    ofn.nMaxFile = buf.len() as u32;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.Flags = OFN_ALLOWMULTISELECT | OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST;
    if unsafe { GetOpenFileNameW(&mut ofn) } == 0 {
        let code = unsafe { CommDlgExtendedError() };
        return if code == 0 { Ok(Vec::new()) } else { Err(format!("日志选择失败（0x{code:04x}）")) };
    }
    let parts = buf.split(|c| *c == 0).take_while(|p| !p.is_empty())
        .map(std::ffi::OsString::from_wide).collect::<Vec<_>>();
    if parts.is_empty() { return Err("日志选择未返回文件名".into()); }
    if parts.len() == 1 { return Ok(vec![std::path::PathBuf::from(&parts[0])]); }
    if parts.len() > 129 { return Err("一次最多选择 128 个日志文件".into()); }
    let directory = std::path::PathBuf::from(&parts[0]);
    Ok(parts[1..].iter().map(|name| directory.join(name)).collect())
}

fn file_dialog_filtered(
    owner: Option<&winit::window::Window>,
    save: bool,
    default_name: Option<&str>,
    filter: &str,
) -> Result<Option<std::path::PathBuf>, String> {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::UI::Controls::Dialogs::{
        CommDlgExtendedError, GetOpenFileNameW, GetSaveFileNameW, OPENFILENAMEW, OFN_NOCHANGEDIR,
        OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST,
    };
    // 多次尝试缓冲（长路径截断重试是桌面惯例；MVP 单次 32K 宽字符足够）
    let mut buf = [0u16; 32 * 1024];
    if let Some(name) = default_name {
        let wide = to_wide(name);
        let n = wide.len().min(buf.len() - 1);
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
    if let Some(owner) = owner {
        let handle = owner.window_handle().map_err(|e| format!("无法取得文件对话框所属窗口：{e}"))?;
        let RawWindowHandle::Win32(h) = handle.as_raw() else { return Err("文件对话框需要 Win32 窗口".into()) };
        ofn.hwndOwner = h.hwnd.get() as _;
    }
    ofn.lpstrFile = buf.as_mut_ptr();
    ofn.nMaxFile = buf.len() as u32;
    if !filter_wide.is_empty() {
        ofn.lpstrFilter = filter_wide.as_ptr();
    }
    ofn.Flags = OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | if save { OFN_OVERWRITEPROMPT } else { 0 };
    let ok = if save {
        unsafe { GetSaveFileNameW(&mut ofn) }
    } else {
        unsafe { GetOpenFileNameW(&mut ofn) }
    };
    if ok == 0 {
        let code = unsafe { CommDlgExtendedError() };
        return if code == 0 { Ok(None) } else { Err(format!("文件对话框失败（0x{code:04x}）")) };
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(0);
    if len == 0 {
        return Err("文件对话框未返回文件名".into());
    }
    Ok(Some(std::path::PathBuf::from(std::ffi::OsString::from_wide(&buf[..len]))))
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

/// Product compatibility surface over the shared platform clipboard.
pub fn clipboard_get() -> Option<String> {
    crabpad_runtime::platform::clipboard_get().ok()
}

pub fn clipboard_set(text: &str) {
    if let Err(error) = crabpad_runtime::platform::clipboard_set(text) {
        eprintln!("clipboard: {error}");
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

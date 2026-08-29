//! WebView2Loader.dll 内嵌释放与动态装载。
//! dll 来源：NuGet Microsoft.Web.WebView2（x64），随仓库分发于 assets/webview2/。
//! 运行期释放到 %LOCALAPPDATA%\CrabPad\runtime\（内容一致则复用），LoadLibraryW 取符号。

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::OnceLock;

use windows_sys::core::PCWSTR;
use windows_sys::Win32::System::Com::CoTaskMemFree;

/// create_env = CreateCoreWebView2EnvironmentWithOptions
/// get_version = GetAvailableCoreWebView2BrowserVersionString（出参字符串需 CoTaskMemFree）
pub(crate) struct Loader {
    pub create_env: unsafe extern "system" fn(
        browser_folder: PCWSTR,
        user_data_folder: PCWSTR,
        options: *const c_void,
        handler: *mut c_void,
    ) -> i32,
    pub get_version: unsafe extern "system" fn(browser_folder: PCWSTR, version: *mut PCWSTR) -> i32,
    _lib: isize, // HMODULE，持有防卸载
}

/// 装载结果（OnceLock：装载一次后进程级复用，HMODULE 持有至进程退出不卸载）
static LOADER: OnceLock<Loader> = OnceLock::new();

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(path: *const u16) -> isize;
    fn GetProcAddress(module: isize, name: *const u8) -> *mut c_void;
}

/// 按导出名解析符号。GetProcAddress 要求 NUL 结尾的 ANSI 串；
/// `&str` 字面量尾部无 `\0` 保证（release LTO 紧凑布局下必翻车），必须显式补零。
unsafe fn get_proc(lib: isize, name: &str) -> *mut c_void {
    let cname = format!("{name}\0");
    GetProcAddress(lib, cname.as_ptr())
}

const LOADER_DLL: &[u8] = include_bytes!("../../assets/webview2/WebView2Loader.dll");

/// 释放目标路径：%LOCALAPPDATA%\CrabPad\runtime\WebView2Loader.dll（纯函数，可测）
pub(crate) fn loader_dest(base: &std::path::Path) -> PathBuf {
    base.join("CrabPad").join("runtime").join("WebView2Loader.dll")
}

/// 把内嵌 dll 写到 dest；已存在且内容一致则跳过（返回是否写入）。
/// 注意：比较必须基于内容而非长度——不同版本 loader 字节数可能相同（本机实测
/// 1.0.3800.47 与 1.0.4191.47 均为 160880 字节），按长度跳过会导致版本升级永不生效。
pub(crate) fn extract_to(dest: &std::path::Path) -> std::io::Result<bool> {
    if let Ok(existing) = std::fs::read(dest) {
        if existing == LOADER_DLL {
            return Ok(false);
        }
    }
    if let Some(dir) = dest.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(dest, LOADER_DLL)?;
    Ok(true)
}

/// 装载 loader（UI 线程调用一次；失败返回错误描述）。
///
/// 单线程调用假设：仅 main/UI 线程经 `webview2::create` 调用；OnceLock 兜底保证
/// 意外并发时也只装载一次——后到者直接复用先到者的 Loader（竞争失败方丢弃本份）。
pub(crate) fn ensure() -> Result<&'static Loader, String> {
    // 快路径：已装载直接返回（首次成功后所有调用都走这里）
    if let Some(l) = LOADER.get() {
        return Ok(l);
    }
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .ok_or("LOCALAPPDATA 不存在")?;
    let dest = loader_dest(&base);
    extract_to(&dest).map_err(|e| format!("释放 WebView2Loader 失败: {e}"))?;
    use std::os::windows::ffi::OsStrExt; // encode_wide 需要
    let wpath: Vec<u16> = dest.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    unsafe {
        let lib = LoadLibraryW(wpath.as_ptr());
        if lib == 0 {
            return Err("LoadLibraryW(WebView2Loader.dll) 失败".into());
        }
        let sym = |name: &str| -> Result<*mut c_void, String> {
            let p = get_proc(lib, name);
            if p.is_null() {
                Err(format!("缺少导出符号 {name}"))
            } else {
                Ok(p)
            }
        };
        let create_env: unsafe extern "system" fn(PCWSTR, PCWSTR, *const c_void, *mut c_void) -> i32 =
            std::mem::transmute(sym("CreateCoreWebView2EnvironmentWithOptions")?);
        let get_version: unsafe extern "system" fn(PCWSTR, *mut PCWSTR) -> i32 =
            std::mem::transmute(sym("GetAvailableCoreWebView2BrowserVersionString")?);
        // 值已算出；get_or_init 免闭包捕获 Result（竞争失败方本份 loaded 被丢弃复用先者）
        let loaded = Loader { create_env, get_version, _lib: lib };
        Ok(LOADER.get_or_init(|| loaded))
    }
}

impl Loader {
    /// 系统是否装有 Evergreen Runtime（版本串非空即有）
    pub(crate) fn runtime_available(&self) -> bool {
        unsafe {
            let mut ver: PCWSTR = std::ptr::null();
            if (self.get_version)(std::ptr::null(), &mut ver) != 0 {
                return false;
            }
            if ver.is_null() {
                return false;
            }
            let ok = *ver != 0;
            CoTaskMemFree(ver as *mut c_void);
            ok
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_writes_then_skips_identical() {
        let dir = std::env::temp_dir().join(format!("crabpad_loader_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let dest = loader_dest(&dir);
        assert!(extract_to(&dest).unwrap(), "首次必须写入");
        assert_eq!(std::fs::read(&dest).unwrap(), LOADER_DLL);
        assert!(!extract_to(&dest).unwrap(), "内容一致时跳过写入");
        // 同长度但内容不同（模拟 loader 版本升级）→ 必须重新写入
        let mut tampered = LOADER_DLL.to_vec();
        let n = tampered.len();
        tampered[n - 1] ^= 0xFF;
        std::fs::write(&dest, &tampered).unwrap();
        assert!(extract_to(&dest).unwrap(), "内容不一致时必须重写");
        assert_eq!(std::fs::read(&dest).unwrap(), LOADER_DLL, "重写后与内嵌一致");
        // 子目录被自动创建
        assert!(dest.parent().unwrap().is_dir());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn embedded_dll_is_pe_image() {
        // MZ 头 + PE 签名偏移处的 'PE\0\0'（x64 dll 完整性粗校验）
        assert_eq!(&LOADER_DLL[0..2], b"MZ");
        let pe_off = u32::from_le_bytes(LOADER_DLL[0x3c..0x40].try_into().unwrap()) as usize;
        assert_eq!(&LOADER_DLL[pe_off..pe_off + 4], b"PE\0\0");
        assert!(LOADER_DLL.len() > 100_000);
    }

    /// 回归（2026-08-29 真机冒烟事故）：GetProcAddress 需要 NUL 结尾 ANSI 名，
    /// 曾经 `&str::as_ptr()` 直传导致 release LTO 下符号解析失败。
    /// 本测试真实装载 dll 并走 get_proc（生产代码路径）解析两个必需导出。
    #[test]
    fn loader_exports_resolve_via_get_proc() {
        use std::os::windows::ffi::OsStrExt;
        unsafe {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("assets")
                .join("webview2")
                .join("WebView2Loader.dll");
            let w: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
            let lib = LoadLibraryW(w.as_ptr());
            assert_ne!(lib, 0, "装载仓库内 WebView2Loader.dll 失败");
            assert!(
                !get_proc(lib, "CreateCoreWebView2EnvironmentWithOptions").is_null(),
                "必须能解析 CreateCoreWebView2EnvironmentWithOptions"
            );
            assert!(
                !get_proc(lib, "GetAvailableCoreWebView2BrowserVersionString").is_null(),
                "必须能解析 GetAvailableCoreWebView2BrowserVersionString"
            );
        }
    }
}
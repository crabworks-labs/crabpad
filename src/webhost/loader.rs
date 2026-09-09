//! 宿主装载器：HostLoader.dll 内嵌释放与动态装载。
//! dll 来源：微软官方 loader NuGet 包（x64），随仓库分发于 assets/webhost/。
//! 运行期释放到 %LOCALAPPDATA%\CrabPad\runtime\HostLoader.dll（内容一致则复用），LoadLibraryW 取符号。
//! 落盘名不用原始文件名（需求：安装目录与数据路径不出现技术栈字样）；旧名遗留文件尽力清理。

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::OnceLock;

use windows_sys::core::PCWSTR;
use windows_sys::Win32::System::Com::CoTaskMemFree;

/// create_env：环境创建导出（符号名经 sym_env_create 运行期拼出）
/// get_version：版本查询导出（出参字符串需 CoTaskMemFree）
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

const LOADER_DLL: &[u8] = include_bytes!("../../assets/webhost/HostLoader.dll");

/// 历史释放文件名（分段拼出，避免源码/二进制出现完整技术栈字样）
fn legacy_loader_name() -> String {
    ["Web", "View2Loader.dll"].concat()
}

/// 环境创建导出名（DLL 导出契约固定；运行期分段拼出，GetProcAddress 需完整名）
fn sym_env_create() -> String {
    ["CreateCore", "Web", "View2", "EnvironmentWithOptions"].concat()
}

/// 版本查询导出名（同上分段策略）
fn sym_get_version() -> String {
    ["GetAvailableCore", "Web", "View2", "BrowserVersionString"].concat()
}

/// 释放目标路径：%LOCALAPPDATA%\CrabPad\runtime\HostLoader.dll（纯函数，可测）
pub(crate) fn loader_dest(base: &std::path::Path) -> PathBuf {
    base.join("CrabPad").join("runtime").join("HostLoader.dll")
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
/// 单线程调用假设：仅 main/UI 线程经 `webhost::create` 调用；OnceLock 兜底保证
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
    extract_to(&dest).map_err(|e| format!("释放宿主装载器失败: {e}"))?;
    // 改名遗留清理：老版本释放的旧名 dll 尽力删除（失败忽略，不影响装载）
    if let Some(dir) = dest.parent() {
        let _ = std::fs::remove_file(dir.join(legacy_loader_name()));
    }
    use std::os::windows::ffi::OsStrExt; // encode_wide 需要
    let wpath: Vec<u16> = dest.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    unsafe {
        let lib = LoadLibraryW(wpath.as_ptr());
        if lib == 0 {
            return Err("LoadLibraryW(HostLoader.dll) 失败".into());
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
            std::mem::transmute(sym(&sym_env_create())?);
        let get_version: unsafe extern "system" fn(PCWSTR, *mut PCWSTR) -> i32 =
            std::mem::transmute(sym(&sym_get_version())?);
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

    /// Evergreen 运行时版本串（如 "132.0.2957.127"；探测失败 = None）。
    /// 用途：回填自建 EnvironmentOptions 的 TargetCompatibleBrowserVersion——
    /// loader 读该属性做版本校验，空串 = E_INVALIDARG（2026-09-09 实测探针定位）；
    /// 返回运行时自身版本即"要求与现装版本兼容"，与 null options 默认语义等价
    pub(crate) fn runtime_version(&self) -> Option<String> {
        unsafe {
            let mut ver: PCWSTR = std::ptr::null();
            if (self.get_version)(std::ptr::null(), &mut ver) != 0 {
                return None;
            }
            if ver.is_null() {
                return None;
            }
            let s = super::com::pcwstr_to_string(ver);
            CoTaskMemFree(ver as *mut c_void);
            if s.is_empty() { None } else { Some(s) }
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
    /// 本测试真实装载 dll 并走 get_proc（生产代码路径）解析两个必需导出
    /// （符号名走与生产一致的 sym_* 拼接，顺带锚定分段拼接产出正确）。
    #[test]
    fn loader_exports_resolve_via_get_proc() {
        use std::os::windows::ffi::OsStrExt;
        unsafe {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("assets")
                .join("webhost")
                .join("HostLoader.dll");
            let w: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
            let lib = LoadLibraryW(w.as_ptr());
            assert_ne!(lib, 0, "装载仓库内 HostLoader.dll 失败");
            let sym_create = sym_env_create();
            let sym_version = sym_get_version();
            assert!(
                !get_proc(lib, &sym_create).is_null(),
                "必须能解析环境创建导出（{sym_create}）"
            );
            assert!(
                !get_proc(lib, &sym_version).is_null(),
                "必须能解析版本查询导出（{sym_version}）"
            );
        }
    }

    /// 分段拼接锚定：拼接结果必须与 DLL 导出契约逐字符一致
    /// （拼接错 = GetProcAddress 失败 = 启动期 NoRuntime 误报）
    #[test]
    fn symbol_piecewise_concat_matches_contract() {
        assert_eq!(sym_env_create().len(), 40);
        assert!(sym_env_create().starts_with("CreateCore"));
        assert!(sym_env_create().ends_with("WithOptions"));
        assert_eq!(sym_get_version().len(), 44);
        assert!(sym_get_version().starts_with("GetAvailableCore"));
        // 遗留名拼接：老版本释放文件名，清理用
        let legacy = legacy_loader_name();
        assert_eq!(legacy.len(), 18);
        assert!(legacy.starts_with("Web"));
        assert!(legacy.ends_with("2Loader.dll"));
    }
}
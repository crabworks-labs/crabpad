//! WebHost 集成：COM 手写 FFI（对照 assets/webhost/HostApi.h）、loader 装载、环境创建。

pub(crate) mod com;
pub(crate) mod drop;
pub(crate) mod handlers;

/// 启动参数注册（转发 handlers::set_browser_args；create 前调用一次）
pub(crate) use handlers::set_browser_args;
pub(crate) mod loader;

use std::ffi::c_void;
use std::sync::Mutex;
use std::time::Duration;

use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE,
};

use com::{HRESULT, ICoreHostControllerVtbl, ICoreHostEnvironmentVtbl, ICoreHostVtbl, S_OK};

#[derive(Debug)]
pub(crate) enum WebHostError {
    NoRuntime,
    Loader(String),
    CreateFailed(HRESULT),
    Timeout,
}

impl std::fmt::Display for WebHostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WebHostError::NoRuntime => write!(f, "未检测到浏览器内核运行时（Evergreen Runtime）"),
            WebHostError::Loader(s) => write!(f, "装载宿主装载器失败: {s}"),
            WebHostError::CreateFailed(h) => write!(f, "浏览器内核创建失败 (HRESULT=0x{h:08X})"),
            WebHostError::Timeout => write!(f, "浏览器内核创建超时"),
        }
    }
}

pub(crate) struct WebHost {
    controller: *mut c_void,
    core: *mut c_void,
}

// 静态 INSTANCE: Mutex<Option<WebHost>> 要求 Option<WebHost> 满足 Send；
// 结构体内裸指针在 edition 2024 下不走 Send/Sync，做最小局部适配。
// 语义约束：单实例、UI 线程独占 创建/持有/访问，指针所指 COM 对象只传址不跨线程 move。
unsafe impl Send for WebHost {}
unsafe impl Sync for WebHost {}

/// 单实例（UI 线程独占）
static INSTANCE: Mutex<Option<WebHost>> = Mutex::new(None);

/// 持锁借用实例执行操作（RAII：Mutex guard 作用域结束自动归还，panic 安全）。
/// 实例未创建或锁 poison 时静默跳过。
pub(crate) fn with_instance<F: FnOnce(&WebHost)>(f: F) {
    if let Ok(guard) = INSTANCE.lock() {
        if let Some(wv) = guard.as_ref() {
            f(wv);
        }
    }
}

pub(crate) fn set_message_sink(f: fn(&str)) {
    handlers::set_message_sink(f);
}

/// 导航目标：内嵌资源（release）或 Vite dev server（开发 HMR）
pub(crate) enum NavTarget {
    /// https://app.local/（资源拦截供给，单文件 exe）
    Embedded,
    /// dev server URL（如 http://localhost:5173/，不加资源拦截，直连）
    Dev(&'static str),
}

/// 主题三值（settings.editor.theme）：宿主启动链路（splash 配色/背景刷/WebHost 底色/
/// 导航参数）与前端 `<html data-theme>` 三值对齐；未知/缺失回退浅色。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ThemeKind {
    Light,
    Dark,
    Green,
}

impl ThemeKind {
    /// editor.theme 字符串解析（settings::load 的 JSON Value 场景）
    pub(crate) fn from_setting(v: Option<&str>) -> Self {
        match v {
            Some("dark") => ThemeKind::Dark,
            Some("green") => ThemeKind::Green,
            _ => ThemeKind::Light,
        }
    }

    /// AtomicU8 存取序列化（0=light / 1=dark / 2=green）
    pub(crate) fn to_u8(self) -> u8 {
        match self {
            ThemeKind::Light => 0,
            ThemeKind::Dark => 1,
            ThemeKind::Green => 2,
        }
    }

    pub(crate) fn from_u8(v: u8) -> Self {
        match v {
            1 => ThemeKind::Dark,
            2 => ThemeKind::Green,
            _ => ThemeKind::Light,
        }
    }

    /// chrome 基色（styles.css --chrome；COLORREF = 0x00BBGGRR）
    pub(crate) fn chrome_bg(self) -> u32 {
        match self {
            ThemeKind::Light => 0x00F7F5F5, // #f5f5f7
            ThemeKind::Dark => 0x00201E1E,  // #1e1e20
            ThemeKind::Green => 0x00D4EDCF, // #cfedd4
        }
    }
}

/// 创建环境+控制器（阻塞泵消息直至就绪；调用点：main() 窗口显示后）。
/// udf = WebHost 用户数据目录（P3 Task 7 起由 settings 决定：便携/自定义/默认）。
///
/// # 契约（不变式）
/// - 调用线程必须已完成 STA COM 初始化（CoInitializeEx(APARTMENTTHREADED)）；
/// - 全进程仅调用一次（单实例约定：重复调用会覆盖 INSTANCE 并泄漏旧引用）；
/// - 阻塞期间泵消息派发回调，不得从窗口过程/WebHost 回调内重入调用。
pub(crate) fn create(hwnd: HWND, target: NavTarget, udf: std::path::PathBuf, theme: ThemeKind) -> Result<(), WebHostError> {
    unsafe {
        diag("create: enter");
        let loader = loader::ensure().map_err(|e| {
            diag(&format!("create: loader err: {e}"));
            WebHostError::Loader(e)
        })?;
        if !loader.runtime_available() {
            diag("create: runtime NOT available");
            return Err(WebHostError::NoRuntime);
        }
        // 用户数据目录（调用方已解析：便携 Data\Cache / 自定义 / %LOCALAPPDATA%\CrabPad\Cache）
        std::fs::create_dir_all(&udf).map_err(|e| WebHostError::Loader(format!("创建用户数据目录失败: {e}")))?;
        let udf_w = com::wstr(&udf.to_string_lossy());
        diag(&format!("create: udf = {}", udf.display()));

        // 1) 环境（异步完成 → ENV_SLOT）。第 3 参传自建 ICoreHostEnvironmentOptions
        // （handlers::environment_options_ptr，静态对象），携带启动参数（JS 堆上限等，
        // create 前经 set_browser_args 注册）；TargetCompatibleBrowserVersion 须为
        // 运行时实际版本（loader 对空串版本报 E_INVALIDARG，runtime_version 回填）。
        // 防御：参数为空 → null options（loader 对空串参数可能报 E_INVALIDARG）；
        // 带 options 创建失败 → 降级重试 null 兜底启动（参数问题不挡用户启动）。
        if let Some(v) = loader.runtime_version() {
            handlers::set_target_version(v);
        } else {
            diag("create: runtime_version 探测失败，TargetCompatibleBrowserVersion 将回退空串");
        }
        let mut opts: *mut c_void = if handlers::has_browser_args() {
            handlers::environment_options_ptr()
        } else {
            std::ptr::null_mut()
        };
        let mut r = (loader.create_env)(
            std::ptr::null(),          // browserExecutableFolder：null = 自动发现 Evergreen
            udf_w.as_ptr(),
            opts,
            handlers::env_completed_ptr(),
        );
        diag(&format!("create: create_env hr=0x{r:08X} (opts={})", if opts.is_null() { "default" } else { "custom" }));
        if r != S_OK && !opts.is_null() {
            diag("create: options 注入失败，降级重试默认环境");
            opts = std::ptr::null_mut();
            r = (loader.create_env)(
                std::ptr::null(),
                udf_w.as_ptr(),
                opts,
                handlers::env_completed_ptr(),
            );
            diag(&format!("create: create_env retry hr=0x{r:08X}"));
        }
        if r != S_OK {
            return Err(WebHostError::CreateFailed(r));
        }
        pump_until_set(&handlers::ENV_SLOT)?;
        let env = take_result(&handlers::ENV_SLOT)?;
        *handlers::ENV_PTR.lock().unwrap() = Some(handlers::RawPtr::new(env));

        // 2) 控制器（异步回调 → CONTROLLER_SLOT）
        let env_vtbl = com::vtbl::<ICoreHostEnvironmentVtbl>(env);
        let r = ((*env_vtbl).create_controller)(env, hwnd, handlers::controller_completed_ptr());
        diag(&format!("create: create_controller hr=0x{r:08X}"));
        if r != S_OK {
            return Err(WebHostError::CreateFailed(r));
        }
        pump_until_set(&handlers::CONTROLLER_SLOT)?;
        let controller = take_result(&handlers::CONTROLLER_SLOT)?;
        let ctrl_vtbl = com::vtbl::<ICoreHostControllerVtbl>(controller);

        // 隐藏孵化：控制器默认可见，其子窗口首次擦背景为白色。先隐藏再导航，
        // 孵化期一切白色擦除/合成闪断都被不可见吸收；宿主原生启动画面持续绘制，
        // 前端桥 ready（Vue 已挂载、boot-splash 在屏）后由 main 侧 reveal 显示。
        ((*ctrl_vtbl).put_is_visible)(controller, 0);

        // WebHost 默认底色 = chrome 基色（深 #1E1E20 / 浅 #F5F5F7，随 settings.editor.theme）：
        // 消除「原生启动画面 → Chromium 白底 → 前端 Splash」中间的白屏闪断，启动视觉
        // 三段统一。经 QI 取 ICoreHostController2（QI 成功即持有新引用，用毕 Release
        // 归还）；hr 落 diag 便于排查 QI 失败导致的白屏复发。
        {
            let mut ctrl2: *mut c_void = std::ptr::null_mut();
            let iid2 = com::IID_ICoreHostController2;
            let hr = ((*ctrl_vtbl).query_interface)(controller, &iid2, &mut ctrl2);
            diag(&format!("create: QI Controller2 hr=0x{hr:08X}"));
            if hr == S_OK && !ctrl2.is_null() {
                let v2 = com::vtbl::<com::ICoreHostController2Vtbl>(ctrl2);
                // 与原生 paint_splash / WNDCLASS 背景刷同值（styles.css --chrome）
                let (r, g, b) = match theme {
                    ThemeKind::Dark => (0x1E, 0x1E, 0x20),
                    ThemeKind::Green => (0xCF, 0xED, 0xD4),
                    ThemeKind::Light => (0xF5, 0xF5, 0xF7),
                };
                let bg = com::core_host_color(0xFF, r, g, b);
                let hr_put = ((*v2).put_default_background_color)(ctrl2, bg);
                diag(&format!("create: put_DefaultBackgroundColor hr=0x{hr_put:08X}"));
                ((*v2).release)(ctrl2);
            }
        }

        let mut core: *mut c_void = std::ptr::null_mut();
        ((*ctrl_vtbl).get_core)(controller, &mut core);
        if core.is_null() {
            diag("create: get_core returned null");
            return Err(WebHostError::CreateFailed(S_OK));
        }
        let core_vtbl = com::vtbl::<ICoreHostVtbl>(core);

        // 关闭 WebHost 内建右键菜单（英文系统菜单 Back/Forward/Reload…）：
        // 出参 settings 为 AddRef 引用，用毕 Release 归还；hr 落 diag 便于排查。
        // 编辑器右键由前端自定义菜单接管（ContextMenu.vue，随界面语言）。
        {
            let mut settings: *mut c_void = std::ptr::null_mut();
            let hr = ((*core_vtbl).get_settings)(core, &mut settings);
            diag(&format!("create: get_Settings hr=0x{hr:08X}"));
            if hr == S_OK && !settings.is_null() {
                let s_vtbl = com::vtbl::<com::ICoreHostSettingsVtbl>(settings);
                let hr_put = ((*s_vtbl).put_are_default_context_menus_enabled)(settings, 0);
                diag(&format!("create: put_AreDefaultContextMenusEnabled hr=0x{hr_put:08X}"));
                ((*s_vtbl).release)(settings);
            }
        }

        // 3) 事件注册 + 资源过滤（仅内嵌模式）+ 导航
        let mut token = com::EventRegistrationToken { value: 0 };
        ((*core_vtbl).add_web_message_received)(core, handlers::web_message_received_ptr(), &mut token);
        ((*core_vtbl).add_web_resource_requested)(core, handlers::web_resource_requested_ptr(), &mut token);
        let nav_url: &str = match target {
            NavTarget::Embedded => {
                let filter = com::wstr("https://app.local/*");
                ((*core_vtbl).add_web_resource_requested_filter)(core, filter.as_ptr(), 0 /* CONTEXT_ALL */);
                // theme 查询参数：index.html 内联脚本据此在 CSS 生效前同步设
                // html[data-theme]，深色/护眼用户首帧即对应变量（消除浅色闪变）
                match theme {
                    ThemeKind::Dark => "https://app.local/index.html?theme=dark",
                    ThemeKind::Green => "https://app.local/index.html?theme=green",
                    ThemeKind::Light => "https://app.local/index.html?theme=light",
                }
            }
            NavTarget::Dev(url) => {
                diag(&format!("create: dev-ui -> {url}"));
                url
            }
        };
        let url = com::wstr(nav_url);
        ((*core_vtbl).navigate)(core, url.as_ptr());

        *INSTANCE.lock().unwrap() = Some(WebHost { controller, core });
        diag("create: DONE");
        Ok(())
    }
}

/// 诊断日志设置开关（设置面板「诊断日志」持久化于 editor.diagLog；启动时由 main 读取注入）。
/// env CRABPAD_DIAG=1 保留为强制手段——任一开启 diag() 即写盘。
static DIAG_ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 设置面板「诊断日志」开关注入（启动读 settings + settingsPut 即时翻转，无需重启）
pub(crate) fn set_diag_enabled(on: bool) {
    DIAG_ENABLED.store(on, std::sync::atomic::Ordering::Release);
}

/// P0 诊断日志：设 CRABPAD_DIAG=1 或设置面板开启「诊断日志」时追加到
/// data_root()\diag.log（排查环境创建用；P3 Task 7 起随数据根走——便携模式日志落在 exe\Data\）
pub(crate) fn diag(msg: &str) {
    // 原子位先查（热路径零系统调用）；设置开启与 env 任一即写盘，env 保留强制手段
    if !DIAG_ENABLED.load(std::sync::atomic::Ordering::Acquire)
        && std::env::var_os("CRABPAD_DIAG").is_none()
    {
        return;
    }
    let Some(mut p) = crate::settings::data_root() else { return };
    let _ = std::fs::create_dir_all(&p);
    p.push("diag.log");
    let line = format!(
        "[{:08} t={:04}] {msg}\n",
        unsafe { crate::ffi::GetTickCount() },
        unsafe { crate::ffi::GetCurrentThreadId() }
    );
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
        let _ = f.write_all(line.as_bytes());
    }
}

impl WebHost {
    /// JS → 宿主方向的宿主应答：postMessage(JSON)
    pub(crate) fn post_json(&self, json: &str) {
        unsafe {
            let vtbl = com::vtbl::<ICoreHostVtbl>(self.core);
            let w = com::wstr(json);
            ((*vtbl).post_web_message_as_json)(self.core, w.as_ptr());
        }
    }

    #[allow(dead_code)] // P1 接线用（导航/历史前进后退）
    pub(crate) fn navigate(&self, url: &str) {
        unsafe {
            let vtbl = com::vtbl::<ICoreHostVtbl>(self.core);
            let w = com::wstr(url);
            ((*vtbl).navigate)(self.core, w.as_ptr());
        }
    }

    /// 客户区坐标（相对父窗口）
    pub(crate) fn resize(&self, r: RECT) {
        unsafe {
            let vtbl = com::vtbl::<ICoreHostControllerVtbl>(self.controller);
            ((*vtbl).put_bounds)(self.controller, r);
        }
    }

    #[allow(dead_code)] // P1 接线用（窗口显示/隐藏）
    pub(crate) fn set_visible(&self, v: bool) {
        unsafe {
            let vtbl = com::vtbl::<ICoreHostControllerVtbl>(self.controller);
            ((*vtbl).put_is_visible)(self.controller, v as i32);
        }
    }
}

/// 泵单条消息（无消息时短眠让出；WebHost 完成回调均经此派发）
unsafe fn pump_one() {
    let mut msg = MSG::default();
    if PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    } else {
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// 定时泵消息（--shot 工具：首帧渲染固定延迟等待）
pub(crate) fn pump_ms(ms: u32) {
    let start = unsafe { crate::ffi::GetTickCount() };
    loop {
        unsafe { pump_one() };
        if unsafe { crate::ffi::GetTickCount() }.wrapping_sub(start) >= ms {
            return;
        }
    }
}

/// 泵消息直到 slot 有值（WebHost 完成回调经由消息循环派发）
fn pump_until_set(
    slot: &Mutex<Option<Result<handlers::RawPtr, HRESULT>>>,
) -> Result<(), WebHostError> {
    let start = unsafe { crate::ffi::GetTickCount() };
    loop {
        if slot.lock().unwrap().is_some() {
            return Ok(());
        }
        if unsafe { crate::ffi::GetTickCount() }.wrapping_sub(start) > 15_000 {
            return Err(WebHostError::Timeout);
        }
        unsafe { pump_one() };
    }
}

/// 取走并解开最终结果：Ok(内部裸指针) / Err(HRESULT)
fn take_result(slot: &Mutex<Option<Result<handlers::RawPtr, HRESULT>>>) -> Result<*mut c_void, WebHostError> {
    match slot.lock().unwrap().take() {
        Some(Ok(raw)) => Ok(raw.as_ptr()),
        Some(Err(h)) => Err(WebHostError::CreateFailed(h)),
        None => Err(WebHostError::Timeout),
    }
}

/// P3 Task 8：当前 WebHost 内容截图为 PNG（--shot 回归工具）。
/// 文件流直写（SHCreateStreamOnFileEx，免手写 IStream Write）；完成回调经消息循环
/// 派发，就地泵等待（5s 超时）。调用契约：UI 线程（与 INSTANCE 同线程）、WebHost 就绪后。
pub(crate) fn capture_preview_png(path: &str) -> Result<(), String> {
    use std::sync::atomic::Ordering;
    unsafe {
        diag(&format!("capture: begin -> {path}"));
        handlers::CAPTURE_DONE.store(false, Ordering::SeqCst);
        handlers::CAPTURE_ERROR.store(0, Ordering::SeqCst);
        let core = {
            let guard = INSTANCE.lock().unwrap();
            guard.as_ref().map(|wv| wv.core).ok_or_else(|| "WebHost 未就绪".to_string())?
        };

        // 文件流（STGM_WRITE|STGM_CREATE=0x1001 / FILE_ATTRIBUTE_NORMAL / 覆盖建新）
        let mut stream: *mut c_void = std::ptr::null_mut();
        let wpath = com::wstr(path);
        let hr = handlers::SHCreateStreamOnFileEx(
            wpath.as_ptr(), 0x1001, 0x80, 1, std::ptr::null_mut(), &mut stream,
        );
        if hr != S_OK || stream.is_null() {
            return Err(format!("创建文件流失败 0x{hr:08X}"));
        }

        let core_vtbl = com::vtbl::<ICoreHostVtbl>(core);
        let hr = ((*core_vtbl).capture_preview)(
            core, 0 /* PNG */, stream, handlers::capture_preview_completed_ptr(),
        );
        diag(&format!("capture: call hr=0x{hr:08X}"));
        let mut timed_out = false;
        if hr == S_OK {
            let start = crate::ffi::GetTickCount();
            while !handlers::CAPTURE_DONE.load(Ordering::SeqCst) {
                if crate::ffi::GetTickCount().wrapping_sub(start) > 5_000 {
                    timed_out = true;
                    break;
                }
                pump_one();
            }
        }
        // 释放文件流（回调完成后字节已由 WebHost 写齐）
        ((*com::vtbl::<com::IStreamVtbl>(stream)).release)(stream);

        if hr != S_OK {
            return Err(format!("CapturePreview 调用失败 0x{hr:08X}"));
        }
        if timed_out {
            return Err("CapturePreview 等待完成超时".to_string());
        }
        let cb_err = handlers::CAPTURE_ERROR.load(Ordering::SeqCst);
        if cb_err != S_OK {
            return Err(format!("CapturePreview 完成异常 0x{cb_err:08X}"));
        }
        diag("capture: DONE");
        Ok(())
    }
}

#[cfg(test)]
mod theme_tests {
    use super::ThemeKind;

    #[test]
    fn theme_kind_parses_setting() {
        assert_eq!(ThemeKind::from_setting(None), ThemeKind::Light);
        assert_eq!(ThemeKind::from_setting(Some("light")), ThemeKind::Light);
        assert_eq!(ThemeKind::from_setting(Some("dark")), ThemeKind::Dark);
        assert_eq!(ThemeKind::from_setting(Some("green")), ThemeKind::Green);
        assert_eq!(ThemeKind::from_setting(Some("bogus")), ThemeKind::Light);
    }

    #[test]
    fn theme_kind_u8_roundtrip() {
        for t in [ThemeKind::Light, ThemeKind::Dark, ThemeKind::Green] {
            assert_eq!(ThemeKind::from_u8(t.to_u8()), t);
        }
    }

    #[test]
    fn theme_kind_chrome_bg_matches_css() {
        // COLORREF = 0x00BBGGRR，与 styles.css --chrome 同值
        assert_eq!(ThemeKind::Light.chrome_bg(), 0x00F7F5F5); // #f5f5f7
        assert_eq!(ThemeKind::Dark.chrome_bg(), 0x00201E1E); // #1e1e20
        assert_eq!(ThemeKind::Green.chrome_bg(), 0x00D4EDCF); // #cfedd4
    }
}
//! WebView2 集成：COM 手写 FFI（对照 assets/webview2/WebView2.h）、loader 装载、环境创建。

pub(crate) mod com;
pub(crate) mod handlers;
pub(crate) mod loader;

use std::ffi::c_void;
use std::sync::Mutex;
use std::time::Duration;

use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE,
};

use com::{HRESULT, ICoreWebView2ControllerVtbl, ICoreWebView2EnvironmentVtbl, ICoreWebView2Vtbl, S_OK};

#[derive(Debug)]
pub(crate) enum Wv2Error {
    NoRuntime,
    Loader(String),
    CreateFailed(HRESULT),
    Timeout,
}

impl std::fmt::Display for Wv2Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Wv2Error::NoRuntime => write!(f, "未检测到 WebView2 Runtime"),
            Wv2Error::Loader(s) => write!(f, "装载 WebView2Loader 失败: {s}"),
            Wv2Error::CreateFailed(h) => write!(f, "WebView2 创建失败 (HRESULT=0x{h:08X})"),
            Wv2Error::Timeout => write!(f, "WebView2 创建超时"),
        }
    }
}

pub(crate) struct WebView2 {
    controller: *mut c_void,
    core: *mut c_void,
}

// 静态 INSTANCE: Mutex<Option<WebView2>> 要求 Option<WebView2> 满足 Send；
// 结构体内裸指针在 edition 2024 下不走 Send/Sync，做最小局部适配。
// 语义约束：单实例、UI 线程独占 创建/持有/访问，指针所指 COM 对象只传址不跨线程 move。
unsafe impl Send for WebView2 {}
unsafe impl Sync for WebView2 {}

/// 单实例（UI 线程独占）
static INSTANCE: Mutex<Option<WebView2>> = Mutex::new(None);

pub(crate) fn instance() -> Option<WebView2> {
    INSTANCE.lock().unwrap().take()
}

/// 把实例放回（instance() 取走调用后归还；简化借用语义）
pub(crate) fn put_back(w: WebView2) {
    *INSTANCE.lock().unwrap() = Some(w);
}

pub(crate) fn set_message_sink(f: fn(&str)) {
    handlers::set_message_sink(f);
}

/// 创建环境+控制器（阻塞泵消息直至就绪；调用点：main() 窗口显示后）
pub(crate) fn create(hwnd: HWND) -> Result<(), Wv2Error> {
    unsafe {
        let loader = loader::ensure().map_err(Wv2Error::Loader)?;
        if !loader.runtime_available() {
            return Err(Wv2Error::NoRuntime);
        }
        // 用户数据目录 %LOCALAPPDATA%\CrabPad\WebView2
        let base = std::env::var_os("LOCALAPPDATA")
            .map(std::path::PathBuf::from)
            .ok_or_else(|| Wv2Error::Loader("LOCALAPPDATA 不存在".into()))?;
        let udf = base.join("CrabPad").join("WebView2");
        std::fs::create_dir_all(&udf).map_err(|e| Wv2Error::Loader(format!("创建用户数据目录失败: {e}")))?;
        let udf_w = com::wstr(&udf.to_string_lossy());

        // 1) 环境（异步完成 → ENV_SLOT）
        let r = (loader.create_env)(
            std::ptr::null(),          // browserExecutableFolder：null = 自动发现 Evergreen
            udf_w.as_ptr(),
            std::ptr::null(),          // 默认环境选项
            handlers::env_completed_ptr(),
        );
        if r != S_OK {
            return Err(Wv2Error::CreateFailed(r));
        }
        pump_until_set(&handlers::ENV_SLOT)?;
        let env = take_result(&handlers::ENV_SLOT)?;
        *handlers::ENV_PTR.lock().unwrap() = Some(handlers::RawPtr::new(env));

        // 2) 控制器（异步回调 → CONTROLLER_SLOT）
        let env_vtbl = com::vtbl::<ICoreWebView2EnvironmentVtbl>(env);
        let r = ((*env_vtbl).create_controller)(env, hwnd, handlers::controller_completed_ptr());
        if r != S_OK {
            return Err(Wv2Error::CreateFailed(r));
        }
        pump_until_set(&handlers::CONTROLLER_SLOT)?;
        let controller = take_result(&handlers::CONTROLLER_SLOT)?;
        let ctrl_vtbl = com::vtbl::<ICoreWebView2ControllerVtbl>(controller);
        let mut core: *mut c_void = std::ptr::null_mut();
        ((*ctrl_vtbl).get_core)(controller, &mut core);
        if core.is_null() {
            return Err(Wv2Error::CreateFailed(S_OK));
        }
        let core_vtbl = com::vtbl::<ICoreWebView2Vtbl>(core);

        // 3) 事件注册 + 资源过滤 + 导航
        let mut token = com::EventRegistrationToken { value: 0 };
        ((*core_vtbl).add_web_message_received)(core, handlers::web_message_received_ptr(), &mut token);
        ((*core_vtbl).add_web_resource_requested)(core, handlers::web_resource_requested_ptr(), &mut token);
        let filter = com::wstr("https://app.local/*");
        ((*core_vtbl).add_web_resource_requested_filter)(core, filter.as_ptr(), 0 /* CONTEXT_ALL */);
        let url = com::wstr("https://app.local/index.html");
        ((*core_vtbl).navigate)(core, url.as_ptr());

        *INSTANCE.lock().unwrap() = Some(WebView2 { controller, core });
        Ok(())
    }
}

impl WebView2 {
    /// JS → 宿主方向的宿主应答：postMessage(JSON)
    pub(crate) fn post_json(&self, json: &str) {
        unsafe {
            let vtbl = com::vtbl::<ICoreWebView2Vtbl>(self.core);
            let w = com::wstr(json);
            ((*vtbl).post_web_message_as_json)(self.core, w.as_ptr());
        }
    }

    pub(crate) fn navigate(&self, url: &str) {
        unsafe {
            let vtbl = com::vtbl::<ICoreWebView2Vtbl>(self.core);
            let w = com::wstr(url);
            ((*vtbl).navigate)(self.core, w.as_ptr());
        }
    }

    /// 客户区坐标（相对父窗口）
    pub(crate) fn resize(&self, r: RECT) {
        unsafe {
            let vtbl = com::vtbl::<ICoreWebView2ControllerVtbl>(self.controller);
            ((*vtbl).put_bounds)(self.controller, r);
        }
    }

    pub(crate) fn set_visible(&self, v: bool) {
        unsafe {
            let vtbl = com::vtbl::<ICoreWebView2ControllerVtbl>(self.controller);
            ((*vtbl).put_is_visible)(self.controller, v as i32);
        }
    }
}

/// 泵消息直到 slot 有值（WebView2 完成回调经由消息循环派发）
fn pump_until_set(
    slot: &Mutex<Option<Result<handlers::RawPtr, HRESULT>>>,
) -> Result<(), Wv2Error> {
    let start = unsafe { crate::ffi::GetTickCount() };
    loop {
        if slot.lock().unwrap().is_some() {
            return Ok(());
        }
        if unsafe { crate::ffi::GetTickCount() }.wrapping_sub(start) > 15_000 {
            return Err(Wv2Error::Timeout);
        }
        unsafe {
            let mut msg = MSG::default();
            if PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            } else {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
}

/// 取走并解开最终结果：Ok(内部裸指针) / Err(HRESULT)
fn take_result(slot: &Mutex<Option<Result<handlers::RawPtr, HRESULT>>>) -> Result<*mut c_void, Wv2Error> {
    match slot.lock().unwrap().take() {
        Some(Ok(raw)) => Ok(raw.as_ptr()),
        Some(Err(h)) => Err(Wv2Error::CreateFailed(h)),
        None => Err(Wv2Error::Timeout),
    }
}
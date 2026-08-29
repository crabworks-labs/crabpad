//! WebView2 回调处理器（Rust 实现 COM 接口）与 https://app.local/ 资源拦截。
//! 生命周期约定：单 WebView2 实例、静态 handler（永不销毁，AddRef/Release 恒定计数）。

use std::ffi::c_void;
use std::sync::Mutex;

use windows_sys::core::PCWSTR;
use windows_sys::Win32::System::Com::CoTaskMemFree;

use super::com::*;
use crate::assets;

/// 原始指针的线程安全包装：仅使静态 `Mutex` 满足 `Sync`（COM 对象只传指针、不跨线程 move 所指对象）。
/// edition 2024 下裸指针不走 `Send`/`Sync`，静态存储的 Mutex 需要内部类型 `Send`，此处做最小局部适配。
#[derive(Clone, Copy)]
pub(crate) struct RawPtr(*mut c_void);
unsafe impl Send for RawPtr {}
unsafe impl Sync for RawPtr {}
impl RawPtr {
    #[inline]
    pub(crate) fn new(p: *mut c_void) -> Self {
        RawPtr(p)
    }
    #[inline]
    pub(crate) fn as_ptr(self) -> *mut c_void {
        self.0
    }
}

/// 创建完成槽：Ok(裸指针) / Err(HRESULT)
pub(crate) static ENV_SLOT: Mutex<Option<Result<RawPtr, HRESULT>>> = Mutex::new(None);
pub(crate) static CONTROLLER_SLOT: Mutex<Option<Result<RawPtr, HRESULT>>> = Mutex::new(None);
/// 资源拦截用：环境指针（CreateWebResourceResponse 在 Environment 上）
pub(crate) static ENV_PTR: Mutex<Option<RawPtr>> = Mutex::new(None);
/// JS→Rust 消息回调（UI 线程注册、UI 线程触发）
static MESSAGE_SINK: Mutex<Option<fn(&str)>> = Mutex::new(None);

pub(crate) fn set_message_sink(f: fn(&str)) {
    *MESSAGE_SINK.lock().unwrap() = Some(f);
}

// ---------- IUnknown 公共实现（静态实例：恒定引用计数，永不销毁） ----------

unsafe extern "system" fn h_add_ref(_: *mut c_void) -> u32 {
    2
}
unsafe extern "system" fn h_release(_: *mut c_void) -> u32 {
    1
}

/// 诊断：把 Guid 格式化为标准 UUID 串
fn guid_str(g: &Guid) -> String {
    format!(
        "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        g[0],
        (g[1] >> 16) & 0xFFFF,
        g[1] & 0xFFFF,
        (g[2] >> 24) as u8,
        (g[2] >> 16) as u8,
        (g[2] >> 8) as u8,
        g[2] as u8,
        (g[3] >> 24) as u8,
        (g[3] >> 16) as u8,
        (g[3] >> 8) as u8,
        g[3] as u8
    )
}

unsafe extern "system" fn env_qi(this: *mut c_void, riid: *const Guid, ppv: *mut *mut c_void) -> HRESULT {
    super::diag(&format!("env_qi: riid={}", guid_str(&*riid)));
    if riid.is_null() || ppv.is_null() {
        return E_POINTER;
    }
    if *riid == IID_IUnknown
        || *riid == IID_ICoreWebView2CreateCoreWebView2EnvironmentCompletedHandler
        || *riid == IID_IAgileObject
    {
        *ppv = this;
        return S_OK;
    }
    *ppv = std::ptr::null_mut();
    E_NOINTERFACE
}

unsafe extern "system" fn ctrl_qi(this: *mut c_void, riid: *const Guid, ppv: *mut *mut c_void) -> HRESULT {
    if riid.is_null() || ppv.is_null() {
        return E_POINTER;
    }
    if *riid == IID_IUnknown
        || *riid == IID_ICoreWebView2CreateCoreWebView2ControllerCompletedHandler
        || *riid == IID_IAgileObject
    {
        *ppv = this;
        return S_OK;
    }
    *ppv = std::ptr::null_mut();
    E_NOINTERFACE
}

unsafe extern "system" fn wmr_qi(this: *mut c_void, riid: *const Guid, ppv: *mut *mut c_void) -> HRESULT {
    if riid.is_null() || ppv.is_null() {
        return E_POINTER;
    }
    if *riid == IID_IUnknown
        || *riid == IID_ICoreWebView2WebMessageReceivedEventHandler
        || *riid == IID_IAgileObject
    {
        *ppv = this;
        return S_OK;
    }
    *ppv = std::ptr::null_mut();
    E_NOINTERFACE
}

unsafe extern "system" fn wrr_qi(this: *mut c_void, riid: *const Guid, ppv: *mut *mut c_void) -> HRESULT {
    if riid.is_null() || ppv.is_null() {
        return E_POINTER;
    }
    if *riid == IID_IUnknown
        || *riid == IID_ICoreWebView2WebResourceRequestedEventHandler
        || *riid == IID_IAgileObject
    {
        *ppv = this;
        return S_OK;
    }
    *ppv = std::ptr::null_mut();
    E_NOINTERFACE
}

// ---------- EnvironmentCompleted ----------

#[repr(C)]
pub(crate) struct EnvCompletedHandler {
    vtbl: *const EnvCompletedVtbl,
}
pub(crate) struct EnvCompletedVtbl {
    pub(crate) query_interface: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> HRESULT,
    pub(crate) add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    pub(crate) release: unsafe extern "system" fn(*mut c_void) -> u32,
    pub(crate) invoke: unsafe extern "system" fn(*mut c_void, HRESULT, *mut c_void) -> HRESULT,
}

// 静态 handler 跨 COM 线程共享，须满足 static 的 Sync 约束；对象本身只传址不 move
unsafe impl Send for EnvCompletedHandler {}
unsafe impl Sync for EnvCompletedHandler {}

unsafe extern "system" fn env_completed_invoke(_: *mut c_void, error_code: HRESULT, env: *mut c_void) -> HRESULT {
    super::diag(&format!("env_completed_invoke: errorCode=0x{error_code:08X}"));
    if error_code == S_OK && !env.is_null() {
        // COM 生命周期契约：回调出参对象若要在 Invoke 返回后继续持有，必须 AddRef。
        // loader 在 Invoke 返回后会释放自己的引用；不 AddRef 会让对象被销毁，
        // 留下悬垂指针（表面症状：一切方法调用报 UI_E_WRONG_THREAD 0x802A000C）。
        let v = super::com::vtbl::<super::com::ICoreWebView2EnvironmentVtbl>(env);
        ((*v).add_ref)(env);
    }
    *ENV_SLOT.lock().unwrap() = Some(if error_code == S_OK { Ok(RawPtr::new(env)) } else { Err(error_code) });
    S_OK
}

static ENV_COMPLETED_VTBL: EnvCompletedVtbl = EnvCompletedVtbl {
    query_interface: env_qi,
    add_ref: h_add_ref,
    release: h_release,
    invoke: env_completed_invoke,
};
static ENV_COMPLETED: EnvCompletedHandler = EnvCompletedHandler { vtbl: &ENV_COMPLETED_VTBL };

pub(crate) fn env_completed_ptr() -> *mut c_void {
    &ENV_COMPLETED as *const EnvCompletedHandler as *mut c_void
}

// ---------- ControllerCompleted ----------

#[repr(C)]
pub(crate) struct ControllerCompletedHandler {
    vtbl: *const ControllerCompletedVtbl,
}
pub(crate) struct ControllerCompletedVtbl {
    pub(crate) query_interface: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> HRESULT,
    pub(crate) add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    pub(crate) release: unsafe extern "system" fn(*mut c_void) -> u32,
    pub(crate) invoke: unsafe extern "system" fn(*mut c_void, HRESULT, *mut c_void) -> HRESULT,
}

// 静态 handler 跨 COM 线程共享，须满足 static 的 Sync 约束；对象本身只传址不 move
unsafe impl Send for ControllerCompletedHandler {}
unsafe impl Sync for ControllerCompletedHandler {}

unsafe extern "system" fn controller_completed_invoke(_: *mut c_void, error_code: HRESULT, controller: *mut c_void) -> HRESULT {
    super::diag(&format!("controller_completed_invoke: errorCode=0x{error_code:08X}"));
    if error_code == S_OK && !controller.is_null() {
        // 同 env：AddRef 持有，防止 loader 释放后悬垂
        let v = super::com::vtbl::<super::com::ICoreWebView2ControllerVtbl>(controller);
        ((*v).add_ref)(controller);
    }
    *CONTROLLER_SLOT.lock().unwrap() = Some(if error_code == S_OK { Ok(RawPtr::new(controller)) } else { Err(error_code) });
    S_OK
}

static CONTROLLER_COMPLETED_VTBL: ControllerCompletedVtbl = ControllerCompletedVtbl {
    query_interface: ctrl_qi,
    add_ref: h_add_ref,
    release: h_release,
    invoke: controller_completed_invoke,
};
static CONTROLLER_COMPLETED: ControllerCompletedHandler =
    ControllerCompletedHandler { vtbl: &CONTROLLER_COMPLETED_VTBL };

pub(crate) fn controller_completed_ptr() -> *mut c_void {
    &CONTROLLER_COMPLETED as *const ControllerCompletedHandler as *mut c_void
}

// ---------- WebMessageReceived ----------

#[repr(C)]
pub(crate) struct WebMessageReceivedHandler {
    vtbl: *const WebMessageReceivedVtbl,
}
pub(crate) struct WebMessageReceivedVtbl {
    pub(crate) query_interface: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> HRESULT,
    pub(crate) add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    pub(crate) release: unsafe extern "system" fn(*mut c_void) -> u32,
    pub(crate) invoke: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> HRESULT,
}

// 静态 handler 跨 COM 线程共享，须满足 static 的 Sync 约束；对象本身只传址不 move
unsafe impl Send for WebMessageReceivedHandler {}
unsafe impl Sync for WebMessageReceivedHandler {}

unsafe extern "system" fn wmr_invoke(_: *mut c_void, _: *mut c_void, args: *mut c_void) -> HRESULT {
    unsafe {
        let args_vtbl = vtbl::<ICoreWebView2WebMessageReceivedEventArgsVtbl>(args);
        let mut json: PCWSTR = std::ptr::null();
        ((*args_vtbl).get_web_message_as_json)(args, &mut json);
        if !json.is_null() {
            let s = pcwstr_to_string(json);
            CoTaskMemFree(json as *mut c_void);
            if let Some(f) = *MESSAGE_SINK.lock().unwrap() {
                f(&s);
            }
        }
    }
    S_OK
}

static WMR_VTBL: WebMessageReceivedVtbl = WebMessageReceivedVtbl {
    query_interface: wmr_qi,
    add_ref: h_add_ref,
    release: h_release,
    invoke: wmr_invoke,
};
static WMR_HANDLER: WebMessageReceivedHandler = WebMessageReceivedHandler { vtbl: &WMR_VTBL };

pub(crate) fn web_message_received_ptr() -> *mut c_void {
    &WMR_HANDLER as *const WebMessageReceivedHandler as *mut c_void
}

// ---------- WebResourceRequested（资源拦截） ----------

#[repr(C)]
pub(crate) struct WebResourceRequestedHandler {
    vtbl: *const WebResourceRequestedVtbl,
}
pub(crate) struct WebResourceRequestedVtbl {
    pub(crate) query_interface: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> HRESULT,
    pub(crate) add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    pub(crate) release: unsafe extern "system" fn(*mut c_void) -> u32,
    pub(crate) invoke: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> HRESULT,
}

// 静态 handler 跨 COM 线程共享，须满足 static 的 Sync 约束；对象本身只传址不 move
unsafe impl Send for WebResourceRequestedHandler {}
unsafe impl Sync for WebResourceRequestedHandler {}

#[link(name = "shlwapi")]
unsafe extern "system" {
    fn SHCreateMemStream(data: *const u8, len: u32) -> *mut c_void;
}

unsafe extern "system" fn wrr_invoke(_: *mut c_void, _: *mut c_void, args: *mut c_void) -> HRESULT {
    unsafe {
        let args_vtbl = vtbl::<ICoreWebView2WebResourceRequestedEventArgsVtbl>(args);
        let mut req: *mut c_void = std::ptr::null_mut();
        ((*args_vtbl).get_request)(args, &mut req);
        if req.is_null() {
            return S_OK;
        }
        let req_vtbl = vtbl::<ICoreWebView2WebResourceRequestVtbl>(req);
        let mut uri: PCWSTR = std::ptr::null();
        ((*req_vtbl).get_uri)(req, &mut uri);
        let uri_s = pcwstr_to_string(uri);
        CoTaskMemFree(uri as *mut c_void);

        let Some(RawPtr(env)) = *ENV_PTR.lock().unwrap() else { return S_OK };
        let env_vtbl = vtbl::<ICoreWebView2EnvironmentVtbl>(env);

        let mut resp: *mut c_void = std::ptr::null_mut();
        if let Some(path) = uri_to_path(&uri_s) {
            if let Some((bytes, mime)) = assets::lookup(&path) {
                let stream = SHCreateMemStream(bytes.as_ptr(), bytes.len() as u32);
                let headers = wstr(&format!("Content-Type: {mime}\r\n"));
                let ok = wstr("OK");
                ((*env_vtbl).create_web_resource_response)(
                    env, stream, 200, ok.as_ptr(), headers.as_ptr(), &mut resp,
                );
            }
        }
        if resp.is_null() {
            // 未命中/越权：显式 404（空内容流）
            let nf = wstr("Not Found");
            let ct = wstr("Content-Type: text/plain\r\n");
            ((*env_vtbl).create_web_resource_response)(
                env, std::ptr::null_mut(), 404, nf.as_ptr(), ct.as_ptr(), &mut resp,
            );
        }
        ((*args_vtbl).put_response)(args, resp);
    }
    S_OK
}

static WRR_VTBL: WebResourceRequestedVtbl = WebResourceRequestedVtbl {
    query_interface: wrr_qi,
    add_ref: h_add_ref,
    release: h_release,
    invoke: wrr_invoke,
};
static WRR_HANDLER: WebResourceRequestedHandler = WebResourceRequestedHandler { vtbl: &WRR_VTBL };

pub(crate) fn web_resource_requested_ptr() -> *mut c_void {
    &WRR_HANDLER as *const WebResourceRequestedHandler as *mut c_void
}

// ---------- URI → 资源路径（纯函数，可测） ----------

/// "https://app.local/index.html?v=1" → Some("index.html")；越权/非本域 → None
pub(crate) fn uri_to_path(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix("https://app.local/")?;
    let path = rest.split('?').next().unwrap_or("");
    if path.is_empty() || path.contains("..") {
        return None;
    }
    Some(percent_decode(path))
}

/// 百分号解码（UTF-8）；非法转义原样保留
pub(crate) fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |c: u8| -> Option<u8> {
                match c {
                    b'0'..=b'9' => Some(c - b'0'),
                    b'a'..=b'f' => Some(c - b'a' + 10),
                    b'A'..=b'F' => Some(c - b'A' + 10),
                    _ => None,
                }
            };
            if let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_to_path_basic() {
        assert_eq!(uri_to_path("https://app.local/index.html"), Some("index.html".into()));
        assert_eq!(uri_to_path("https://app.local/js/main.js?v=2"), Some("js/main.js".into()));
        assert_eq!(uri_to_path("https://evil.com/index.html"), None);
        assert_eq!(uri_to_path("https://app.local/"), None);
        assert_eq!(uri_to_path("https://app.local/../secret"), None);
    }

    #[test]
    fn percent_decode_works() {
        assert_eq!(percent_decode("a%20b"), "a b");
        assert_eq!(percent_decode("%E4%B8%AD"), "中");
        assert_eq!(percent_decode("100%"), "100%"); // 非法转义原样保留
        assert_eq!(uri_to_path("https://app.local/my%20file.html"), Some("my file.html".into()));
    }
}
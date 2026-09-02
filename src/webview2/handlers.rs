//! WebView2 回调处理器（Rust 实现 COM 接口）与 https://app.local/ 资源拦截。
//! 生命周期约定：单 WebView2 实例、静态 handler（永不销毁，AddRef/Release 恒定计数）。

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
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

// ---------- 静态 COM handler 生成宏 ----------
// 四份 handler 结构完全同构（静态实例 + 恒定引用计数 + QI 支持 IUnknown/接口/IAgileObject）。
// 参数：handler 结构名、vtable 结构名、QI 函数名、Invoke 函数名、接口 IID、实例静态名、vtable 静态名、访问器名。
macro_rules! com_handler {
    (
        handler = $handler:ident, vtbl = $vtbl:ident, qi = $qi:ident, invoke = $invoke:ident,
        iid = $iid:ident, inst = $inst:ident, inst_vtbl = $inst_vtbl:ident, ptr_fn = $ptr_fn:ident,
        invoke_sig = ( $($arg:ident : $aty:ty),* )
    ) => {
        unsafe extern "system" fn $qi(this: *mut c_void, riid: *const Guid, ppv: *mut *mut c_void) -> HRESULT {
            if riid.is_null() || ppv.is_null() {
                return E_POINTER;
            }
            if *riid == IID_IUnknown || *riid == $iid || *riid == IID_IAgileObject {
                *ppv = this;
                return S_OK;
            }
            *ppv = std::ptr::null_mut();
            E_NOINTERFACE
        }

        #[repr(C)]
        pub(crate) struct $handler {
            vtbl: *const $vtbl,
        }
        #[allow(dead_code)] // 字段由 COM 运行时经函数指针调用，Rust 侧不直接读取
        pub(crate) struct $vtbl {
            pub(crate) query_interface: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> HRESULT,
            pub(crate) add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
            pub(crate) release: unsafe extern "system" fn(*mut c_void) -> u32,
            pub(crate) invoke: unsafe extern "system" fn(*mut c_void, $($aty),*) -> HRESULT,
        }

        // 静态 handler 跨 COM 线程共享，须满足 static 的 Sync 约束；对象本身只传址不 move
        unsafe impl Send for $handler {}
        unsafe impl Sync for $handler {}

        static $inst_vtbl: $vtbl = $vtbl {
            query_interface: $qi,
            add_ref: h_add_ref,
            release: h_release,
            invoke: $invoke,
        };
        static $inst: $handler = $handler { vtbl: &$inst_vtbl };

        pub(crate) fn $ptr_fn() -> *mut c_void {
            &$inst as *const $handler as *mut c_void
        }
    };
}

// ---------- EnvironmentCompleted ----------

/// EnvironmentCompleted::Invoke（FFI 回调，可能来自 COM 工作线程）。
///
/// # Safety
/// - `this` 指向静态实例（进程存活期有效，引用计数恒定）；FFI 边界不得 panic
///   （release panic=abort 直接终止进程），锁 poison 时静默放弃本次写入。
/// - 成功路径的 `env` 出参要在 Invoke 返回后持有，必须先 AddRef（loader 随后会
///   释放自身引用，不 AddRef 即悬垂）。
unsafe extern "system" fn env_completed_invoke(_: *mut c_void, error_code: HRESULT, env: *mut c_void) -> HRESULT {
    super::diag(&format!("env_completed_invoke: errorCode=0x{error_code:08X}"));
    if error_code == S_OK && !env.is_null() {
        // COM 生命周期契约：回调出参对象若要在 Invoke 返回后继续持有，必须 AddRef。
        // loader 在 Invoke 返回后会释放自己的引用；不 AddRef 会让对象被销毁，
        // 留下悬垂指针（表面症状：一切方法调用报 UI_E_WRONG_THREAD 0x802A000C）。
        let v = super::com::vtbl::<super::com::ICoreWebView2EnvironmentVtbl>(env);
        ((*v).add_ref)(env);
    }
    // FFI 边界不得 panic（release panic=abort 会直接终止进程）；lock poison 时静默放弃本次写入
    if let Ok(mut slot) = ENV_SLOT.lock() {
        *slot = Some(if error_code == S_OK { Ok(RawPtr::new(env)) } else { Err(error_code) });
    }
    S_OK
}

com_handler! {
    handler = EnvCompletedHandler, vtbl = EnvCompletedVtbl, qi = env_qi, invoke = env_completed_invoke,
    iid = IID_ICoreWebView2CreateCoreWebView2EnvironmentCompletedHandler,
    inst = ENV_COMPLETED, inst_vtbl = ENV_COMPLETED_VTBL, ptr_fn = env_completed_ptr,
    invoke_sig = (error_code: HRESULT, env: *mut c_void)
}

// ---------- ControllerCompleted ----------

/// ControllerCompleted::Invoke（FFI 回调）。
///
/// # Safety
/// - `this` 指向静态实例；FFI 边界不得 panic，锁 poison 时静默放弃。
/// - 成功路径的 `controller` 出参要在 Invoke 返回后持有，必须先 AddRef。
unsafe extern "system" fn controller_completed_invoke(_: *mut c_void, error_code: HRESULT, controller: *mut c_void) -> HRESULT {
    super::diag(&format!("controller_completed_invoke: errorCode=0x{error_code:08X}"));
    if error_code == S_OK && !controller.is_null() {
        // 同 env：AddRef 持有，防止 loader 释放后悬垂
        let v = super::com::vtbl::<super::com::ICoreWebView2ControllerVtbl>(controller);
        ((*v).add_ref)(controller);
    }
    // FFI 边界不得 panic；lock poison 时静默放弃
    if let Ok(mut slot) = CONTROLLER_SLOT.lock() {
        *slot = Some(if error_code == S_OK { Ok(RawPtr::new(controller)) } else { Err(error_code) });
    }
    S_OK
}

com_handler! {
    handler = ControllerCompletedHandler, vtbl = ControllerCompletedVtbl, qi = ctrl_qi, invoke = controller_completed_invoke,
    iid = IID_ICoreWebView2CreateCoreWebView2ControllerCompletedHandler,
    inst = CONTROLLER_COMPLETED, inst_vtbl = CONTROLLER_COMPLETED_VTBL, ptr_fn = controller_completed_ptr,
    invoke_sig = (error_code: HRESULT, controller: *mut c_void)
}

// ---------- WebMessageReceived ----------

/// WebMessageReceived::Invoke（FFI 回调，UI 线程触发）。
///
/// # Safety
/// - `this` 指向静态实例；FFI 边界不得 panic。
/// - `args` 及其出参（JSON 串）仅在本回调内有效，须在返回前取值并 CoTaskMemFree。
/// - sink 未注册或锁 poison 时静默丢弃本条消息。
unsafe extern "system" fn wmr_invoke(_: *mut c_void, _: *mut c_void, args: *mut c_void) -> HRESULT {
    unsafe {
        let args_vtbl = vtbl::<ICoreWebView2WebMessageReceivedEventArgsVtbl>(args);
        let mut json: PCWSTR = std::ptr::null();
        ((*args_vtbl).get_web_message_as_json)(args, &mut json);
        if !json.is_null() {
            let s = pcwstr_to_string(json);
            CoTaskMemFree(json as *mut c_void);
            // FFI 边界不得 panic；lock poison 时静默放弃本消息
            if let Ok(sink) = MESSAGE_SINK.lock() {
                if let Some(f) = *sink {
                    f(&s);
                }
            }
        }
    }
    S_OK
}

com_handler! {
    handler = WebMessageReceivedHandler, vtbl = WebMessageReceivedVtbl, qi = wmr_qi, invoke = wmr_invoke,
    iid = IID_ICoreWebView2WebMessageReceivedEventHandler,
    inst = WMR_HANDLER, inst_vtbl = WMR_VTBL, ptr_fn = web_message_received_ptr,
    invoke_sig = (sender: *mut c_void, args: *mut c_void)
}

// ---------- WebResourceRequested（资源拦截） ----------

#[link(name = "shlwapi")]
unsafe extern "system" {
    fn SHCreateMemStream(data: *const u8, len: u32) -> *mut c_void;
    /// 文件流（P3 Task 8）：CapturePreview 字节直写文件，免手写 IStream Write。
    /// grfMode STGM_WRITE|STGM_CREATE=0x1001，dwAttributes FILE_ATTRIBUTE_NORMAL=0x80
    pub(crate) fn SHCreateStreamOnFileEx(
        psz_file: PCWSTR,
        grf_mode: u32,
        dw_attributes: u32,
        f_create: i32,
        pstm_template: *mut c_void,       // 保留参，恒 NULL
        ppstm: *mut *mut c_void,
    ) -> HRESULT;
}

/// 截图回调完成标志（pump 等待用；每次 capture 前 reset）
pub(crate) static CAPTURE_DONE: AtomicBool = AtomicBool::new(false);
/// 截图回调错误码（CAPTURE_DONE 置位后有效）
pub(crate) static CAPTURE_ERROR: AtomicI32 = AtomicI32::new(0);

// ---------- CapturePreviewCompleted（--shot 回归截图） ----------

/// CapturePreviewCompleted::Invoke（FFI 回调，经消息循环派发）。
///
/// # Safety
/// `this` 指向静态实例（进程存活期有效）；FFI 边界不得 panic，只写原子量。
unsafe extern "system" fn capture_preview_invoke(_: *mut c_void, error_code: HRESULT) -> HRESULT {
    super::diag(&format!("capture_preview_invoke: errorCode=0x{error_code:08X}"));
    CAPTURE_ERROR.store(error_code, Ordering::SeqCst);
    CAPTURE_DONE.store(true, Ordering::SeqCst);
    S_OK
}

com_handler! {
    handler = CapturePreviewCompletedHandler, vtbl = CapturePreviewCompletedVtbl, qi = cpv_qi,
    invoke = capture_preview_invoke,
    iid = IID_ICoreWebView2CapturePreviewCompletedHandler,
    inst = CAPTURE_COMPLETED, inst_vtbl = CAPTURE_COMPLETED_VTBL, ptr_fn = capture_preview_completed_ptr,
    invoke_sig = (error_code: HRESULT)
}

/// WebResourceRequested::Invoke（FFI 回调，资源拦截供给 https://app.local/）。
///
/// # Safety
/// - `this` 指向静态实例；FFI 边界不得 panic。
/// - `args`/`req` 及其出参仅在本回调内有效，不得存出 Invoke 作用域。
/// - 必须始终 put_response（命中资源或显式 404），否则该请求永远挂起。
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

        // FFI 边界不得 panic；lock poison 时本次请求走 404 分支（不响应资源）
        let Ok(env_guard) = ENV_PTR.lock() else { return S_OK };
        let Some(RawPtr(env)) = *env_guard else { return S_OK };
        drop(env_guard);
        let env_vtbl = vtbl::<ICoreWebView2EnvironmentVtbl>(env);

        let mut resp: *mut c_void = std::ptr::null_mut();
        if let Some(path) = uri_to_path(&uri_s) {
            if let Some((bytes, mime)) = assets::lookup(&path) {
                let stream = SHCreateMemStream(bytes.as_ptr(), bytes.len() as u32);
                // no-store：内嵌资源随 exe 更新，禁 HTTP 缓存防止升级后命中旧 index.html/JS
                let headers = wstr(&format!(
                    "Content-Type: {mime}\r\nCache-Control: no-store\r\n"
                ));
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

com_handler! {
    handler = WebResourceRequestedHandler, vtbl = WebResourceRequestedVtbl, qi = wrr_qi, invoke = wrr_invoke,
    iid = IID_ICoreWebView2WebResourceRequestedEventHandler,
    inst = WRR_HANDLER, inst_vtbl = WRR_VTBL, ptr_fn = web_resource_requested_ptr,
    invoke_sig = (sender: *mut c_void, args: *mut c_void)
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

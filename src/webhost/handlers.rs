//! WebHost 回调处理器（Rust 实现 COM 接口）与 https://app.local/ 资源拦截。
//! 生命周期约定：单 WebHost 实例、静态 handler（永不销毁，AddRef/Release 恒定计数）。

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Mutex;

use windows_sys::core::PCWSTR;
use windows_sys::Win32::System::Com::{CoTaskMemAlloc, CoTaskMemFree};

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

// ---------- EnvironmentOptions（自建环境选项：启动参数注入） ----------

/// 启动参数寄存器（create 前由 mod.rs 写入；COM get 出参消费）。
/// 静态存储因 options 对象按本项目「静态 handler、恒定计数」模式实现——
/// create_env 仅在启动期调用一次，调用前写入、调用后不再变更，无竞态窗口。
static BROWSER_ARGS: Mutex<Option<String>> = Mutex::new(None);

/// TargetCompatibleBrowserVersion 寄存器（create 前由 mod.rs 以运行时实际版本回填；
/// loader 对空串版本报 E_INVALIDARG——2026-09-09 探针实测，故必须为真实版本号）
static TARGET_VERSION: Mutex<Option<String>> = Mutex::new(None);

/// 注册启动参数（create_env 调用前调用一次）
pub(crate) fn set_browser_args(args: String) {
    *BROWSER_ARGS.lock().unwrap() = Some(args);
}

/// 注册兼容版本目标（create_env 调用前回填运行时实际版本）
pub(crate) fn set_target_version(v: String) {
    *TARGET_VERSION.lock().unwrap() = Some(v);
}

/// 是否有非空启动参数（空 → create_env 传 null options 回退默认路径）
pub(crate) fn has_browser_args() -> bool {
    BROWSER_ARGS.lock().unwrap().as_deref().is_some_and(|s| !s.trim().is_empty())
}

unsafe extern "system" fn opts_get_additional_browser_arguments(
    _: *mut c_void,
    value: *mut PCWSTR,
) -> HRESULT {
    if value.is_null() {
        return E_POINTER;
    }
    let s = BROWSER_ARGS.lock().unwrap().clone().unwrap_or_default();
    super::diag(&format!("opts: get_AdditionalBrowserArguments len={} -> [{s}]", s.len()));
    *value = alloc_task_wstr(&s);
    S_OK
}

/// String → CoTaskMemAlloc UTF-16（COM get 出参约定：调用方 CoTaskMemFree）
unsafe fn alloc_task_wstr(s: &str) -> PCWSTR {
    let mut w: Vec<u16> = s.encode_utf16().collect();
    w.push(0);
    let bytes = w.len() * 2;
    let p = CoTaskMemAlloc(bytes) as *mut u16;
    if p.is_null() {
        return std::ptr::null();
    }
    std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
    p
}

unsafe extern "system" fn opts_get_language(_: *mut c_void, value: *mut PCWSTR) -> HRESULT {
    if value.is_null() {
        return E_POINTER;
    }
    // 空串 = 未设置（运行时取系统默认语言）
    *value = alloc_task_wstr("");
    S_OK
}

/// 版本 get（TargetCompatibleBrowserVersion：运行时实际版本，loader 空串报 E_INVALIDARG）
unsafe extern "system" fn opts_get_version_str(_: *mut c_void, value: *mut PCWSTR) -> HRESULT {
    super::diag("opts: get_TargetCompatibleBrowserVersion");
    if value.is_null() {
        return E_POINTER;
    }
    let s = TARGET_VERSION.lock().unwrap().clone().unwrap_or_default();
    *value = alloc_task_wstr(&s);
    S_OK
}

/// FALSE get（AllowSingleSignOnUsingOSPrimaryAccount：BOOL 出参）
unsafe extern "system" fn opts_get_sso(_: *mut c_void, value: *mut i32) -> HRESULT {
    super::diag("opts: get_AllowSingleSignOn");
    if value.is_null() {
        return E_POINTER;
    }
    *value = 0;
    S_OK
}

unsafe extern "system" fn opts_put_allow_sso(_: *mut c_void, _: i32) -> HRESULT {
    S_OK // 忽略写入（编辑器场景不用 OS 单点登录）
}

/// 槽位顺序对照 HostApi.h L48425-48523（vtable 结构：com::ICoreHostEnvironmentOptionsVtbl，
/// 11 槽全真类型——本对象为「宿主实现、loader 消费」，loader 会调用全部 get_*）

unsafe extern "system" fn opts_qi(
    this: *mut c_void,
    riid: *const Guid,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if riid.is_null() || ppv.is_null() {
        return E_POINTER;
    }
    if *riid == IID_IUnknown || *riid == IID_ICoreHostEnvironmentOptions || *riid == IID_IAgileObject {
        *ppv = this;
        return S_OK;
    }
    *ppv = std::ptr::null_mut();
    E_NOINTERFACE
}

unsafe extern "system" fn opts_put_args_nop(_: *mut c_void, _: PCWSTR) -> HRESULT {
    S_OK
}
unsafe extern "system" fn opts_put_language_nop(_: *mut c_void, _: PCWSTR) -> HRESULT {
    S_OK
}

static ENV_OPTIONS_VTBL: ICoreHostEnvironmentOptionsVtbl = ICoreHostEnvironmentOptionsVtbl {
    query_interface: opts_qi,
    add_ref: h_add_ref,
    release: h_release,
    get_additional_browser_arguments: opts_get_additional_browser_arguments,
    put_additional_browser_arguments: opts_put_args_nop,
    get_language: opts_get_language,
    put_language: opts_put_language_nop,
    get_target_compatible_browser_version: opts_get_version_str,
    put_target_compatible_browser_version: opts_put_language_nop, // 同签名 PCWSTR 入参，忽略写入
    get_allow_sso: opts_get_sso,
    put_allow_sso: opts_put_allow_sso,
};

#[repr(C)]
struct EnvOptions {
    vtbl: *const ICoreHostEnvironmentOptionsVtbl,
}
unsafe impl Send for EnvOptions {}
unsafe impl Sync for EnvOptions {}

static ENV_OPTIONS: EnvOptions = EnvOptions { vtbl: &ENV_OPTIONS_VTBL };

/// 环境选项对象指针（传给 create_env 第 3 参；静态对象恒定计数，无需释放）
pub(crate) fn environment_options_ptr() -> *mut c_void {
    &ENV_OPTIONS as *const EnvOptions as *mut c_void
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
        let v = super::com::vtbl::<super::com::ICoreHostEnvironmentVtbl>(env);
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
    iid = IID_ICoreHostCreateCoreHostEnvironmentCompletedHandler,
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
        let v = super::com::vtbl::<super::com::ICoreHostControllerVtbl>(controller);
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
    iid = IID_ICoreHostCreateCoreHostControllerCompletedHandler,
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
        let args_vtbl = vtbl::<ICoreHostWebMessageReceivedEventArgsVtbl>(args);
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
    iid = IID_ICoreHostWebMessageReceivedEventHandler,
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
    iid = IID_ICoreHostCapturePreviewCompletedHandler,
    inst = CAPTURE_COMPLETED, inst_vtbl = CAPTURE_COMPLETED_VTBL, ptr_fn = capture_preview_completed_ptr,
    invoke_sig = (error_code: HRESULT)
}

/// 内嵌资源缓存策略（纯函数，可测）：带构建 hash 的产物文件名（Vite `assets/` 下
/// 全量、monaco chunk `-xxxxxxxx.js` 8 位 hash）→ 长缓存 immutable（内容变则名变，
/// 跨启动 UDF 磁盘缓存复用，消除每次启动对 Monaco 20+ 文件的全量重拉）；入口/
/// 固定名文件（index.html/loader.js/editor.main.css 等）→ no-store（防升级后命中旧入口）。
pub(crate) fn cache_control_for(path: &str) -> &'static str {
    const IMMUTABLE: &str = "max-age=31536000, immutable";
    // Vite 构建产物目录：文件名带内容 hash，随 dist 重建整体更名
    if path.starts_with("assets/") {
        return IMMUTABLE;
    }
    // monaco chunk：basename 形如 editor-KLE6jdfb.js / markdown-C_rD0bIw.js
    // （8 位 [A-Za-z0-9_] hash）；固定名文件（loader.js/editor.main.js/nls.messages-loader.js）
    // hash 段缺省或长度不符，自然落回 no-store
    let base = path.rsplit('/').next().unwrap_or(path);
    if let Some(stem) = base.strip_suffix(".js") {
        if let Some((_, hash)) = stem.rsplit_once('-') {
            if hash.len() == 8 && hash.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                return IMMUTABLE;
            }
        }
    }
    "no-store"
}

/// WebResourceRequested::Invoke（FFI 回调，资源拦截供给 https://app.local/）。
///
/// # Safety
/// - `this` 指向静态实例；FFI 边界不得 panic。
/// - `args`/`req` 及其出参仅在本回调内有效，不得存出 Invoke 作用域。
/// - 必须始终 put_response（命中资源或显式 404），否则该请求永远挂起。
unsafe extern "system" fn wrr_invoke(_: *mut c_void, _: *mut c_void, args: *mut c_void) -> HRESULT {
    unsafe {
        let args_vtbl = vtbl::<ICoreHostWebResourceRequestedEventArgsVtbl>(args);
        let mut req: *mut c_void = std::ptr::null_mut();
        ((*args_vtbl).get_request)(args, &mut req);
        if req.is_null() {
            return S_OK;
        }
        let req_vtbl = vtbl::<ICoreHostWebResourceRequestVtbl>(req);
        let mut uri: PCWSTR = std::ptr::null();
        ((*req_vtbl).get_uri)(req, &mut uri);
        let uri_s = pcwstr_to_string(uri);
        CoTaskMemFree(uri as *mut c_void);

        // FFI 边界不得 panic；lock poison 时本次请求走 404 分支（不响应资源）
        let Ok(env_guard) = ENV_PTR.lock() else { return S_OK };
        let Some(RawPtr(env)) = *env_guard else { return S_OK };
        drop(env_guard);
        let env_vtbl = vtbl::<ICoreHostEnvironmentVtbl>(env);

        let mut resp: *mut c_void = std::ptr::null_mut();
        if let Some(path) = uri_to_path(&uri_s) {
            // 缓存策略按路径判定：带 hash 产物长缓存 immutable（跨启动 UDF 复用），
            // 入口/固定名 no-store（防升级后命中旧入口）
            let cache_ctl = cache_control_for(&path);
            if let Some((bytes, mime)) = assets::lookup(&path) {
                let stream = SHCreateMemStream(bytes.as_ptr(), bytes.len() as u32);
                let headers = wstr(&format!("Content-Type: {mime}\r\nCache-Control: {cache_ctl}\r\n"));
                let ok = wstr("OK");
                ((*env_vtbl).create_web_resource_response)(
                    env, stream, 200, ok.as_ptr(), headers.as_ptr(), &mut resp,
                );
            } else if let Some((bytes, mime)) = meeting_audio_asset(&path) {
                // 会议录音切片（回放通道 app.local/meeting-audio/chunk-NNN.wav →
                // 当前会话目录）：no-store + 动态取 MEETING_DIR（重命名后即时生效）
                let stream = SHCreateMemStream(bytes.as_ptr(), bytes.len() as u32);
                let headers = wstr(&format!("Content-Type: {mime}

Cache-Control: no-store

"));
                let ok = wstr("OK");
                ((*env_vtbl).create_web_resource_response)(
                    env, stream, 200, ok.as_ptr(), headers.as_ptr(), &mut resp,
                );
            } else if let Some((bytes, mime)) = plugin_asset(&path) {
                // 插件磁盘资源（Vec<u8>）：no-store 同内嵌——用户随时可能覆写磁盘文件
                let stream = SHCreateMemStream(bytes.as_ptr(), bytes.len() as u32);
                let headers = wstr(&format!("Content-Type: {mime}\r\nCache-Control: no-store\r\n"));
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
    iid = IID_ICoreHostWebResourceRequestedEventHandler,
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

// ---------- 插件磁盘资源（P-A：app.local/plugins/<id>/** → data_root\plugins\<id>\） ----------

/// 插件资源单文件上限（8MB：monarch/main.js/图标/主题均远小于此）
const MAX_PLUGIN_ASSET: u64 = 8 * 1024 * 1024;

/// 插件磁盘资源解析（可测核心：显式注入数据根）。
/// 安全：uri_to_path 已拒编码前的 ".."，此处对**解码后**路径再检（%2E%2E 穿越防御）+
/// 拒反斜杠（Windows 备用分隔符）+ 插件目录名走 id 规则；仅文件（目录 → 404）。
fn plugin_asset_at(plugins_root: Option<&std::path::Path>, path: &str) -> Option<(Vec<u8>, &'static str)> {
    let rest = path.strip_prefix("plugins/")?;
    if rest.is_empty() || rest.ends_with('/') {
        return None;
    }
    if rest.contains("..") || rest.contains('\\') {
        return None;
    }
    let mut parts = rest.split('/');
    let id = parts.next()?;
    if !crate::plugins::is_valid_plugin_id(id) {
        return None;
    }
    let rel: Vec<&str> = parts.collect();
    if rel.is_empty() || rel.iter().any(|c| c.is_empty()) {
        return None;
    }
    let root = plugins_root?.join(id);
    let fs_path = root.join(rel.join("/"));
    let meta = std::fs::metadata(&fs_path).ok()?;
    if !meta.is_file() || meta.len() > MAX_PLUGIN_ASSET {
        return None;
    }
    let bytes = std::fs::read(&fs_path).ok()?;
    if bytes.is_empty() {
        return None;
    }
    Some((bytes, plugin_asset_mime(path)))
}

/// 会议录音切片查找（wrr_invoke 消费）：app.local/meeting-audio/<chunk-NNN.wav>
/// → 当前打开会话目录；文件名严格校验 + 大小上限在 crate::meeting_audio_asset
fn meeting_audio_asset(path: &str) -> Option<(Vec<u8>, &'static str)> {
    let name = path.strip_prefix("meeting-audio/")?;
    crate::meeting_host::meeting_audio_asset(name)
}

/// 当前数据根下的插件资源查找（wrr_invoke 消费）
fn plugin_asset(path: &str) -> Option<(Vec<u8>, &'static str)> {
    let root = crate::settings::data_root().map(|r| r.join("plugins"));
    plugin_asset_at(root.as_deref(), path)
}

/// 插件资源 MIME 小表（未知后缀二进制流）
fn plugin_asset_mime(path: &str) -> &'static str {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "js" | "mjs" => "text/javascript",
        "css" => "text/css",
        "svg" => "image/svg+xml",
        "json" => "application/json",
        "png" => "image/png",
        "html" | "htm" => "text/html",
        "txt" | "md" => "text/plain",
        _ => "application/octet-stream",
    }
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

    /// 缓存策略判定：Vite 产物 / monaco chunk 带 hash → immutable；
    /// 入口与固定名文件 / 插件磁盘资源 → no-store
    #[test]
    fn cache_control_for_works() {
        const IMMUT: &str = "max-age=31536000, immutable";
        // Vite 产物目录全量长缓存
        assert_eq!(cache_control_for("assets/index-oT8QGoov.js"), IMMUT);
        assert_eq!(cache_control_for("assets/index-Bx9Tss9e.css"), IMMUT);
        assert_eq!(cache_control_for("assets/logo-DPKJLJAD.svg"), IMMUT);
        // monaco 8 位 hash chunk / worker
        assert_eq!(cache_control_for("vendor/monaco/min/vs/editor-KLE6jdfb.js"), IMMUT);
        assert_eq!(cache_control_for("vendor/monaco/min/vs/markdown-C_rD0bIw.js"), IMMUT);
        assert_eq!(cache_control_for("vendor/monaco/min/vs/assets/editor.worker-lj3bdIIn.js"), IMMUT);
        // 入口与固定名文件 → no-store
        assert_eq!(cache_control_for("index.html"), "no-store");
        assert_eq!(cache_control_for("logo.svg"), "no-store");
        assert_eq!(cache_control_for("vendor/monaco/min/vs/loader.js"), "no-store");
        assert_eq!(cache_control_for("vendor/monaco/min/vs/editor/editor.main.js"), "no-store");
        assert_eq!(cache_control_for("vendor/monaco/min/vs/editor/editor.main.css"), "no-store");
        assert_eq!(cache_control_for("vendor/monaco/min/vs/nls.messages-loader.js"), "no-store");
        assert_eq!(cache_control_for("vendor/monaco/min/vs/basic-languages/monaco.contribution.js"), "no-store");
        // 插件磁盘资源（磁盘可覆写）→ no-store
        assert_eq!(cache_control_for("plugins/crabpad-lang-json/main.js"), "no-store");
        assert_eq!(cache_control_for("plugins/crabpad-lang-markdown/vendor/marked/marked.umd.js"), "no-store");
    }

    use crate::settings::APPDATA_ENV_LOCK;

    /// 插件磁盘资源映射：正常命中 / 路径穿越 / 非法 id / 目录请求 / 不存在拒绝
    #[test]
    fn plugin_asset_at_rules() {
        let _env = APPDATA_ENV_LOCK.lock().unwrap();
        let base = std::env::temp_dir().join(format!("crabpad_passet_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let appdata = base.join("appdata");
        let root = appdata.join("CrabPad").join("plugins");
        let dir = root.join("p-x").join("lang");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("toml.monarch.json"), br#"{"conf":{},"language":{}}"#).unwrap();
        let old = std::env::var_os("APPDATA");
        unsafe { std::env::set_var("APPDATA", &appdata) };
        // 正常命中（wrr_invoke 传入的是 uri_to_path 解码后的相对路径）
        let hit = plugin_asset("plugins/p-x/lang/toml.monarch.json");
        assert!(hit.is_some());
        assert_eq!(hit.unwrap().1, "application/json");
        // 穿越：uri_to_path 的 ".." 检查在 percent_decode 之前，%2E%2E 解码后才现形——
        // 此处经完整链路（uri → 解码路径 → plugin_asset）验证二次检查拦得住
        let decoded = uri_to_path("https://app.local/plugins/p-x/%2E%2E/%2E%2E/settings.json").unwrap();
        assert!(decoded.contains(".."), "前置：解码路径须还原出 .. 才测得到真实防御");
        assert!(plugin_asset(&decoded).is_none());
        // 反斜杠（Windows 备用分隔符 a\..\b 形态）直接拒
        assert!(plugin_asset("plugins/p-x/a\\b.js").is_none());
        // 非法插件目录名 / 前缀不匹配 / 目录请求 / 不存在
        assert!(plugin_asset("plugins/Bad/x.js").is_none());
        assert!(plugin_asset("vendor/x.js").is_none());
        assert!(plugin_asset("plugins/p-x/lang").is_none());
        assert!(plugin_asset("plugins/p-x/lang/nope.json").is_none());
        match old {
            Some(v) => unsafe { std::env::set_var("APPDATA", v) },
            None => unsafe { std::env::remove_var("APPDATA") },
        }
        let _ = std::fs::remove_dir_all(&base);
    }
}

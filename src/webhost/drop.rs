//! 文件拖放接管（OLE 层 IDropTarget 覆盖注册）。
//!
//! 背景：WebView2 在输入子窗口（Chrome_WidgetWin_*）注册了自己的 IDropTarget，
//! 外部拖放默认交给渲染器——可渲染类型直接导航走丢应用，不可渲染文档类型
//! （docx/xlsx 等）经 NewWindowRequested 缺省行为外开系统默认浏览器/「打开方式」
//! 弹窗。JS 层拿不到拖入文件的磁盘完整路径（File.path 是 Electron 专有扩展；
//! WebView2 实测 drop 的 File.path 恒为 undefined，2026-09-15 经 CDP 真实拖放
//! 管道 dispatchDragEvent 注入文件路径实证），故纯前端路线无法打开文件。
//!
//! 方案：枚举全部子窗口逐个 RegisterDragDrop 覆盖为本模块 IDropTarget。
//! 实证（2026-09-17 diag 探针）：Chrome_WidgetWin_1/Chrome_RenderWidgetHostHWND
//! 归属浏览器进程（pid 不同），其原生拖放目标登记在对方公寓，本进程
//! RevokeDragDrop 撤销不了（RPC_E_WRONG_THREAD / DRAGDROP_E_NOTREGISTERED）；
//! 但 OLE 拖放按 HWND 的 OleDropTargetInterface 属性路由，RegisterDragDrop
//! 跨进程覆盖该属性实测返回 S_OK（本对象经 ole32 标准 proxy/stub 跨公寓编组；
//! 浏览器进程侧善后 RevokeDragDrop 只会 Release 到本静态对象，其引用计数
//! 恒为空操作，无副作用）。
//!
//! 语义：DragEnter/Over 对含 CF_HDROP 的载荷回 DROPEFFECT_COPY（拷贝光标），
//! 非文件载荷回 NONE（外部文本拖入编辑器不再可用——覆盖式接管的已知取舍，
//! 原目标指针不可得无法透传）；Drop 经 DragQueryFileW 取完整路径（目录剔除）
//! 交 fileOpen 链路后台打开——未知扩展名由前端 langIdFromPath 兜底 plaintext
//! （txt 模式）。JS 层（ui/src/filedrop.ts）仅保留 drop 默认行为抑制，作为
//! 本接管未命中时的兜底（拖入不再外开浏览器）。

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};

use windows_sys::core::BOOL; // 0.60 起 BOOL 在 core（Foundation 不再导出）
use windows_sys::Win32::Foundation::{HWND, LPARAM, POINTL};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, GetFileAttributesW, INVALID_FILE_ATTRIBUTES,
};
use windows_sys::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, STGMEDIUM, TYMED_HGLOBAL};
use windows_sys::Win32::System::Ole::{
    CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE, OleInitialize, RegisterDragDrop,
    ReleaseStgMedium, RevokeDragDrop,
};
use windows_sys::Win32::UI::Shell::DragQueryFileW;
use windows_sys::Win32::UI::WindowsAndMessaging::{EnumChildWindows, GetClassNameW};

use super::com::{self, E_NOINTERFACE, E_POINTER, Guid, HRESULT, IID_IUnknown, S_OK};
use super::diag;

/// IDataObject vtable 前六槽（objidl.h 顺序：QI/AddRef/Release/GetData/
/// GetDataHere/QueryGetData）。windows-sys 0.60 未导出 IDataObject，按仓库
/// 惯例手写——槽位顺序唯一权威为 objidl.h，调错槽 = 崩溃。
#[repr(C)]
#[allow(dead_code)] // 仅经函数指针消费 GetData/QueryGetData 两槽
struct IDataObjectVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    get_data: unsafe extern "system" fn(*mut c_void, *const FORMATETC, *mut STGMEDIUM) -> HRESULT,
    get_data_here: unsafe extern "system" fn(*mut c_void, *const FORMATETC) -> HRESULT,
    query_get_data: unsafe extern "system" fn(*mut c_void, *const FORMATETC) -> HRESULT,
}

/// IDropTarget IID（oleidl.h：{00000122-0000-0000-C000-000000000046}）
const IID_IDROP_TARGET: Guid =
    com::guid(0x00000122, 0x0000, 0x0000, [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46]);
/// 敏捷对象标记：与 handlers.rs 同口径（静态无状态对象可敏捷）
const IID_IAGILE_OBJECT: Guid =
    com::guid(0x94ea2b94, 0xe9cc, 0x49e0, [0xC0, 0xFF, 0xEE, 0x64, 0xCA, 0x8F, 0x5B, 0x90]);

/// CF_HDROP 查询格式（DragEnter/Over 探测、Drop 取数共用）
fn hdrop_format() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_HDROP,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT,
        lindex: -1,
        tymed: TYMED_HGLOBAL as u32, // windows-sys 0.60：TYMED=i32、FORMATETC.tymed=u32
    }
}

/// 载荷是否含文件（CF_HDROP 探测；S_OK=0 命中）
unsafe fn has_file_payload(data_obj: *mut c_void) -> bool {
    if data_obj.is_null() {
        return false;
    }
    let vtbl = com::vtbl::<IDataObjectVtbl>(data_obj);
    let fmt = hdrop_format();
    ((*vtbl).query_get_data)(data_obj, &fmt) == S_OK
}

/// Drop 载荷提取文件路径（CF_HDROP → DragQueryFileW；目录剔除，保序去重）
unsafe fn paths_from_drop(data_obj: *mut c_void) -> Vec<String> {
    let mut paths: Vec<String> = Vec::new();
    if data_obj.is_null() {
        return paths;
    }
    let vtbl = com::vtbl::<IDataObjectVtbl>(data_obj);
    let fmt = hdrop_format();
    let mut medium: STGMEDIUM = std::mem::zeroed();
    if ((*vtbl).get_data)(data_obj, &fmt, &mut medium) != S_OK || medium.u.hGlobal.is_null() {
        return paths;
    }
    // CF_HDROP 的 STGMEDIUM.hGlobal 即 HDROP 句柄本体（无需 GlobalLock）
    let hdrop = medium.u.hGlobal;
    let count = DragQueryFileW(hdrop, u32::MAX, std::ptr::null_mut(), 0);
    for i in 0..count {
        let mut buf = [0u16; 520]; // 长路径上限（\\?\ 前缀 4 + 259 + 余量）×2 保险
        let len = DragQueryFileW(hdrop, i, buf.as_mut_ptr(), buf.len() as u32);
        if len == 0 || len as usize >= buf.len() {
            continue;
        }
        let p = String::from_utf16_lossy(&buf[..len as usize]);
        let attrs = GetFileAttributesW(
            p.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>().as_ptr(),
        );
        if attrs != INVALID_FILE_ATTRIBUTES && attrs & FILE_ATTRIBUTE_DIRECTORY != 0 {
            continue; // 目录剔除（拖目录语义未定义，不做工作区推断）
        }
        if !paths.contains(&p) {
            paths.push(p);
        }
    }
    ReleaseStgMedium(&mut medium);
    paths
}

unsafe extern "system" fn dt_query_interface(
    this: *mut c_void,
    riid: *const Guid,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if riid.is_null() || ppv.is_null() {
        return E_POINTER;
    }
    if *riid == IID_IUnknown || *riid == IID_IDROP_TARGET || *riid == IID_IAGILE_OBJECT {
        *ppv = this;
        return S_OK;
    }
    *ppv = std::ptr::null_mut();
    E_NOINTERFACE
}

/// 静态单例：恒定引用计数（与 handlers.rs 静态 handler 同模式；
/// 浏览器进程善后 RevokeDragDrop 若 Release 到本对象亦为空操作）
unsafe extern "system" fn dt_add_ref(_: *mut c_void) -> u32 {
    1
}
unsafe extern "system" fn dt_release(_: *mut c_void) -> u32 {
    1
}

/// DragEnter 判定的载荷结论（DragOver 跟随同一结论，保持光标一致；
/// OLE 保证同次拖拽 Enter→Over*→Leave/Drop 顺序调用，单值足够）
static LAST_HAS_FILES: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn dt_drag_enter(
    _: *mut c_void,
    data_obj: *mut c_void,
    _key_state: u32,
    _pt: POINTL,
    effect: *mut DROPEFFECT,
) -> HRESULT {
    if effect.is_null() {
        return E_POINTER;
    }
    let has_files = has_file_payload(data_obj);
    LAST_HAS_FILES.store(has_files, Ordering::Relaxed);
    *effect = if has_files { DROPEFFECT_COPY } else { DROPEFFECT_NONE };
    S_OK
}

unsafe extern "system" fn dt_drag_over(
    _: *mut c_void,
    _key_state: u32,
    _pt: POINTL,
    effect: *mut DROPEFFECT,
) -> HRESULT {
    if effect.is_null() {
        return E_POINTER;
    }
    *effect = if LAST_HAS_FILES.load(Ordering::Relaxed) { DROPEFFECT_COPY } else { DROPEFFECT_NONE };
    S_OK
}

unsafe extern "system" fn dt_drag_leave(_: *mut c_void) -> HRESULT {
    S_OK
}

unsafe extern "system" fn dt_drop(
    _: *mut c_void,
    data_obj: *mut c_void,
    _key_state: u32,
    _pt: POINTL,
    effect: *mut DROPEFFECT,
) -> HRESULT {
    if effect.is_null() {
        return E_POINTER;
    }
    let paths = paths_from_drop(data_obj);
    *effect = if paths.is_empty() { DROPEFFECT_NONE } else { DROPEFFECT_COPY };
    if !paths.is_empty() {
        diag(&format!("drop: {} file(s) -> fileOpen", paths.len()));
        crate::open_dropped_files(paths);
    }
    S_OK
}

#[repr(C)]
struct DropTargetVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    drag_enter:
        unsafe extern "system" fn(*mut c_void, *mut c_void, u32, POINTL, *mut DROPEFFECT) -> HRESULT,
    drag_over: unsafe extern "system" fn(*mut c_void, u32, POINTL, *mut DROPEFFECT) -> HRESULT,
    drag_leave: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    drop:
        unsafe extern "system" fn(*mut c_void, *mut c_void, u32, POINTL, *mut DROPEFFECT) -> HRESULT,
}

#[repr(C)]
struct DropTarget {
    vtbl: *const DropTargetVtbl,
}

// 静态对象跨线程共享（OLE 回调在 UI 线程，但 Sync 是 static 的硬约束）
unsafe impl Send for DropTarget {}
unsafe impl Sync for DropTarget {}

static DROP_TARGET_VTBL: DropTargetVtbl = DropTargetVtbl {
    query_interface: dt_query_interface,
    add_ref: dt_add_ref,
    release: dt_release,
    drag_enter: dt_drag_enter,
    drag_over: dt_drag_over,
    drag_leave: dt_drag_leave,
    drop: dt_drop,
};
static DROP_TARGET: DropTarget = DropTarget { vtbl: &DROP_TARGET_VTBL };

/// 枚举回调：逐子窗口「先撤后注」覆盖为本模块拖放目标。
static DROP_INSTALL_LOG: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// 实证（2026-09-17 两轮 diag 探针对照）：浏览器进程登记的窗口（Chrome_WidgetWin_1）
/// 跨进程 RevokeDragDrop 返回 RPC_E_WRONG_THREAD 但有副作用——窗口的
/// OleDropTargetInterface 属性被摘除，随后的 RegisterDragDrop 才能返回 S_OK 接管路由；
/// 省略撤销直接注册会被 DRAGDROP_E_ALREADYREGISTERED 拒绝（属性仍在）。
unsafe extern "system" fn enum_child_install(hwnd: HWND, _lparam: LPARAM) -> BOOL {
    let mut cls = [0u16; 64];
    let n = GetClassNameW(hwnd, cls.as_mut_ptr(), cls.len() as i32);
    let cls_name = String::from_utf16_lossy(&cls[..n.max(0) as usize]);
    let hr_revoke = RevokeDragDrop(hwnd); // 结果忽略：未注册/跨公寓皆正常，要的是副作用
    let hr = RegisterDragDrop(hwnd, &DROP_TARGET as *const DropTarget as *mut c_void);
    DROP_INSTALL_LOG.lock().unwrap().push(format!(
        "hwnd={hwnd:?} cls={cls_name} revoke=0x{hr_revoke:08X} register=0x{hr:08X}"
    ));
    1 // 继续枚举
}

/// 安装拖放接管（UI 线程，前端 Init 就绪后调用一次）。
/// 时机：create 完成时 Chromium 输入子窗口尚未注册自身拖放目标（实测探针必空），
/// Init 时窗口树已就绪。重复调用幂等（已登记本对象的窗口返回
/// DRAGDROP_E_ALREADYREGISTERED，仅留痕）。失败仅 diag——JS 层抑制兜底仍在，
/// 最坏退回「拖入无反应」而非外开浏览器。
pub(crate) fn install(host_hwnd: HWND) {
    unsafe {
        // OLE 拖放 API 要求 OleInitialize（CoInitialize 的公寓超集；已初始化返 S_FALSE）
        let hr_ole = OleInitialize(std::ptr::null());
        let self_pid = std::process::id();
        DROP_INSTALL_LOG.lock().unwrap().clear();
        EnumChildWindows(host_hwnd, Some(enum_child_install), 0);
        let log = DROP_INSTALL_LOG.lock().unwrap().clone();
        let ok = log.iter().filter(|l| l.contains("register=0x00000000")).count();
        diag(&format!(
            "drop: install pid={self_pid} ole=0x{hr_ole:08X} registered {ok}/{}\n  {}",
            log.len(),
            log.join("\n  ")
        ));
        if ok == 0 {
            diag("drop: no child window accepted drop target（JS 抑制兜底生效）");
        }
    }
}

//! WebHost COM 声明。
//! IID 与 vtable 槽位唯一权威来源：assets/webhost/HostApi.h（SDK 头文件，2026-08-28 逐条核对）。
//! 槽位顺序错误 = 调错函数 = 崩溃；任何改动必须回查头文件。

#![allow(non_upper_case_globals)] // IID_* 常量名沿用 COM 习惯

use std::ffi::c_void;

use windows_sys::core::PCWSTR;

pub(crate) type HRESULT = i32;
pub(crate) const S_OK: HRESULT = 0;
pub(crate) const E_NOINTERFACE: HRESULT = 0x8000_4002u32 as i32;
pub(crate) const E_POINTER: HRESULT = 0x8000_4003u32 as i32;

pub(crate) type Guid = [u32; 4];

/// GUID 按 u32×4 存储（data1, data2|data3, data4[0..4], data4[4..8]）——见下方编码契约。
/// 编码契约：内存逐字节等价于 Windows GUID（data1:u32 LE / data2:u16 LE /
/// data3:u16 LE / data4[8] 原序）——x86 LE 下按 u32 切片即：
/// word1 = data2 | data3<<16（data2 在低 16 位），word2/3 = data4 段字节倒序组合。
/// 任何作为客户端传入 COM API 的 IID（如 QI Controller2）都依赖此布局；
/// 错位编码 = E_NOINTERFACE（P0 血训：2026-08-30 QI Controller2 排查发现）。
pub(crate) const fn guid(d1: u32, d2: u16, d3: u16, d4: [u8; 8]) -> Guid {
    [
        d1,
        (d3 as u32) << 16 | d2 as u32,
        (d4[3] as u32) << 24 | (d4[2] as u32) << 16 | (d4[1] as u32) << 8 | d4[0] as u32,
        (d4[7] as u32) << 24 | (d4[6] as u32) << 16 | (d4[5] as u32) << 8 | d4[4] as u32,
    ]
}

pub(crate) const IID_IUnknown: Guid =
    guid(0x00000000, 0x0000, 0x0000, [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46]);
/// 敏捷对象标记：windows-rs `#[implement]` 生成的 QI 默认认 IAgileObject（对应的行为口径）；我们 handler 静态无状态可敏捷，
/// 保留该支持以兼容 loader 的跨线程 QI 探测（无实际使用证据）。
pub(crate) const IID_IAgileObject: Guid =
    guid(0x94ea2b94, 0xe9cc, 0x49e0, [0xC0, 0xFF, 0xEE, 0x64, 0xCA, 0x8F, 0x5B, 0x90]);
pub(crate) const IID_ICoreHostCreateCoreHostEnvironmentCompletedHandler: Guid =
    guid(0x4e8a3389, 0xc9d8, 0x4bd2, [0xb6, 0xb5, 0x12, 0x4f, 0xee, 0x6c, 0xc1, 0x4d]);
pub(crate) const IID_ICoreHostCreateCoreHostControllerCompletedHandler: Guid =
    guid(0x6c4819f3, 0xc9b7, 0x4260, [0x81, 0x27, 0xc9, 0xf5, 0xbd, 0xe7, 0xf6, 0x8c]);
pub(crate) const IID_ICoreHostWebMessageReceivedEventHandler: Guid =
    guid(0x57213f19, 0x00e6, 0x49fa, [0x8e, 0x07, 0x89, 0x8e, 0xa0, 0x1e, 0xcb, 0xd2]);
pub(crate) const IID_ICoreHostWebResourceRequestedEventHandler: Guid =
    guid(0xab00b74c, 0x15f1, 0x4646, [0x80, 0xe8, 0xe7, 0x63, 0x41, 0xd2, 0x5d, 0x71]);
/// CapturePreview 完成回调（HostApi.h L5144；Invoke 单参 errorCode）
pub(crate) const IID_ICoreHostCapturePreviewCompletedHandler: Guid =
    guid(0x697e05e9, 0x3d8f, 0x45fa, [0x96, 0xf4, 0x8f, 0xfe, 0x1e, 0xde, 0xda, 0xf5]);

#[repr(C)]
pub(crate) struct EventRegistrationToken {
    pub(crate) value: i64,
}

/// COM 对象首字段即 vtable 指针：`obj` 是接口指针
///
/// # Safety
/// `obj` 必须是存活（未被 Release 销毁）的 COM 接口指针，且 `T` 的槽位声明与该
/// 接口真实 vtable 一致（唯一权威：assets/webhost/HostApi.h）。
#[inline]
pub(crate) unsafe fn vtbl<T>(obj: *mut c_void) -> *const T {
    *(obj as *const *const T)
}

/// PCWSTR → String（空指针返回空串）
///
/// # Safety
/// `p` 须为 null 或指向 NUL 结尾的 UTF-16 串，且本调用期间保持有效
/// （COM 出参约定：返回的 String 是拷贝，原串由调用方 CoTaskMemFree）。
pub(crate) unsafe fn pcwstr_to_string(p: PCWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    while *p.add(len) != 0 {
        len += 1;
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(p, len))
}

/// &str → NUL 结尾 UTF-16（PCWSTR 用）
pub(crate) fn wstr(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

type QiFn = unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> HRESULT;
type U32Fn = unsafe extern "system" fn(*mut c_void) -> u32;

/// ICoreHost（用到槽 57 → 58 槽；槽位对照 HostApi.h）
#[repr(C)]
pub(crate) struct ICoreHostVtbl {
    pub(crate) query_interface: QiFn,
    pub(crate) add_ref: U32Fn,
    pub(crate) release: U32Fn,
    /// [3] get_Settings（出参 ICoreHostSettings*，AddRef 过引用，调用方 Release）
    pub(crate) get_settings: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
    _get_source: usize,                  // [4]
    pub(crate) navigate: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT, // [5]
    pub(crate) navigate_to_string: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT, // [6]
    _pad7: usize, _pad8: usize, _pad9: usize, _pad10: usize, _pad11: usize, _pad12: usize,
    _pad13: usize, _pad14: usize, _pad15: usize, _pad16: usize, _pad17: usize, _pad18: usize,
    _pad19: usize, _pad20: usize, _pad21: usize, _pad22: usize, _pad23: usize, _pad24: usize,
    _pad25: usize, _pad26: usize, _pad27: usize, _pad28: usize, // [7..28]
    pub(crate) execute_script: unsafe extern "system" fn(*mut c_void, PCWSTR, *mut c_void) -> HRESULT, // [29]
    /// [30] CapturePreview（P3 --shot 回归截图；imageFormat 0=PNG；imageStream 为 IStream*）
    pub(crate) capture_preview: unsafe extern "system" fn(*mut c_void, i32, *mut c_void, *mut c_void) -> HRESULT,
    _pad31: usize,                       // Reload
    pub(crate) post_web_message_as_json: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT, // [32]
    _pad33: usize,                       // PostWebMessageAsString
    pub(crate) add_web_message_received: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut EventRegistrationToken) -> HRESULT, // [34]
    _remove_web_message_received: usize, // [35]
    _pad36: usize, _pad37: usize, _pad38: usize, _pad39: usize, _pad40: usize, _pad41: usize,
    _pad42: usize, _pad43: usize, _pad44: usize, _pad45: usize, _pad46: usize, _pad47: usize,
    _pad48: usize, _pad49: usize, _pad50: usize, _pad51: usize, _pad52: usize, _pad53: usize,
    _pad54: usize,                       // [36..54]
    pub(crate) add_web_resource_requested: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut EventRegistrationToken) -> HRESULT, // [55]
    _remove_web_resource_requested: usize, // [56]
    pub(crate) add_web_resource_requested_filter: unsafe extern "system" fn(*mut c_void, PCWSTR, i32) -> HRESULT, // [57]
}

/// IStream 最小声明（P3 Task 8 CapturePreview 文件流出参；对照 objidl.h：
/// [0..2] IUnknown，[3] ISequentialStream::Read，[4] ISequentialStream::Write）。
/// 本项目只调用 Release（字节由 WebHost 直写，不经 Rust 侧 Read/Write）
#[repr(C)]
pub(crate) struct IStreamVtbl {
    pub(crate) query_interface: QiFn,
    pub(crate) add_ref: U32Fn,
    pub(crate) release: U32Fn,
    _read: usize,                        // [3]
    _write: usize,                       // [4]
}

/// ICoreHostEnvironment（5 槽）
#[repr(C)]
pub(crate) struct ICoreHostEnvironmentVtbl {
    pub(crate) query_interface: QiFn,
    pub(crate) add_ref: U32Fn,
    pub(crate) release: U32Fn,
    pub(crate) create_controller: unsafe extern "system" fn(
        *mut c_void,
        windows_sys::Win32::Foundation::HWND,
        *mut c_void,
    ) -> HRESULT, // [3]
    pub(crate) create_web_resource_response: unsafe extern "system" fn(
        *mut c_void,
        content: *mut c_void,     // IStream*
        status_code: i32,
        reason_phrase: PCWSTR,
        headers: PCWSTR,
        response: *mut *mut c_void,
    ) -> HRESULT, // [4]
}

/// ICoreHostController（26 槽）
#[repr(C)]
pub(crate) struct ICoreHostControllerVtbl {
    pub(crate) query_interface: QiFn,
    pub(crate) add_ref: U32Fn,
    pub(crate) release: U32Fn,
    _get_is_visible: usize,              // [3]
    pub(crate) put_is_visible: unsafe extern "system" fn(*mut c_void, i32) -> HRESULT, // [4]
    _get_bounds: usize,                  // [5]
    pub(crate) put_bounds: unsafe extern "system" fn(*mut c_void, windows_sys::Win32::Foundation::RECT) -> HRESULT, // [6]
    _pad7: usize, _pad8: usize, _pad9: usize, _pad10: usize, _pad11: usize, _pad12: usize,
    _pad13: usize, _pad14: usize, _pad15: usize, _pad16: usize, _pad17: usize, _pad18: usize,
    _pad19: usize, _pad20: usize, _pad21: usize, _pad22: usize, _pad23: usize, // [7..23]
    pub(crate) close: unsafe extern "system" fn(*mut c_void) -> HRESULT, // [24]
    pub(crate) get_core: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT, // [25]
}

/// ICoreHostEnvironmentOptions（11 槽；对照 HostApi.h L48425-48523 C 形式 vtable）。
/// IID 源：HostApi.h L48425（2fde08a8-1e9a-4766-8c05-95a9ceb9d1c5）。
/// 用途：自建 options 对象传入 CreateCoreWebView2EnvironmentWithOptions 第 3 参
/// （此前传 null = 默认选项），注入启动参数（JS 堆上限等 Chromium 开关）。
/// 本接口由宿主实现、loader 消费（loader 调 get 读值）——11 槽全部真类型。
/// get_* 出参为 LPWSTR（CoTaskMemAlloc 分配、调用方 CoTaskMemFree）；
/// 不支持的属性返回空串（Language/TargetCompatibleBrowserVersion 交运行时默认值，
/// 运行时对空串按未设置处理——与 null options 路径等价）。
#[repr(C)]
pub(crate) struct ICoreHostEnvironmentOptionsVtbl {
    pub(crate) query_interface: QiFn,
    pub(crate) add_ref: U32Fn,
    pub(crate) release: U32Fn,
    pub(crate) get_additional_browser_arguments:
        unsafe extern "system" fn(*mut c_void, *mut PCWSTR) -> HRESULT, // [3]
    pub(crate) put_additional_browser_arguments:
        unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT, // [4]
    pub(crate) get_language: unsafe extern "system" fn(*mut c_void, *mut PCWSTR) -> HRESULT, // [5]
    pub(crate) put_language: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT, // [6]
    pub(crate) get_target_compatible_browser_version:
        unsafe extern "system" fn(*mut c_void, *mut PCWSTR) -> HRESULT, // [7]
    pub(crate) put_target_compatible_browser_version:
        unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT, // [8]
    pub(crate) get_allow_sso: unsafe extern "system" fn(*mut c_void, *mut i32) -> HRESULT, // [9]
    pub(crate) put_allow_sso: unsafe extern "system" fn(*mut c_void, i32) -> HRESULT, // [10]
}

pub(crate) const IID_ICoreHostEnvironmentOptions: Guid =
    guid(0x2fde08a8, 0x1e9a, 0x4766, [0x8c, 0x05, 0x95, 0xa9, 0xce, 0xb9, 0xd1, 0xc5]);

/// COREHOST_COLOR（HostApi.h：{BYTE A; BYTE R; BYTE G; BYTE B}，按值传参）。
/// 字节序契约：A 在最低字节（x64 LE 下 4 字节 struct 传入寄存器即内存原序），
/// 即 u32 = A | R<<8 | G<<16 | B<<24。A 仅允许 0（透明）/255（不透明），
/// 其余值 put_DefaultBackgroundColor 返回 E_INVALIDARG（2026-08-30 实测）。
pub(crate) type CoreHostColor = u32;
pub(crate) const fn core_host_color(a: u8, r: u8, g: u8, b: u8) -> CoreHostColor {
    (a as u32) | ((r as u32) << 8) | ((g as u32) << 16) | ((b as u32) << 24)
}

/// ICoreHostController2（28 槽 = Controller 26 + DefaultBackgroundColor get/put）
/// IID 源：HostApi.h L39889（c979903e-d4ca-4228-92eb-47ee3fa96eab）。
/// 用途：put_DefaultBackgroundColor 把 WebHost 默认底色设为 chrome 基色，
/// 消除「原生启动画面 → Chromium 白底」的闪断（启动视觉三段统一）。
#[repr(C)]
pub(crate) struct ICoreHostController2Vtbl {
    pub(crate) query_interface: QiFn,
    pub(crate) add_ref: U32Fn,
    pub(crate) release: U32Fn,
    _pad3: usize, _pad4: usize, _pad5: usize, _pad6: usize,
    _pad7: usize, _pad8: usize, _pad9: usize, _pad10: usize, _pad11: usize, _pad12: usize,
    _pad13: usize, _pad14: usize, _pad15: usize, _pad16: usize, _pad17: usize, _pad18: usize,
    _pad19: usize, _pad20: usize, _pad21: usize, _pad22: usize, _pad23: usize, _pad24: usize,
    _pad25: usize,                        // [3..25] Controller 基础槽
    _get_default_bg: usize,               // [26]
    pub(crate) put_default_background_color: unsafe extern "system" fn(*mut c_void, CoreHostColor) -> HRESULT, // [27]
}

pub(crate) const IID_ICoreHostController2: Guid =
    guid(0xc979903e, 0xd4ca, 0x4228, [0x92, 0xeb, 0x47, 0xee, 0x3f, 0xa9, 0x6e, 0xab]);

/// ICoreHostSettings（21 槽；对照 HostApi.h L63982-64092 C 形式 vtable）。
/// 用途：put_AreDefaultContextMenusEnabled(FALSE) 关闭 WebHost 内建右键菜单
/// （英文系统菜单 Back/Forward/Reload…），编辑器右键由前端自定义菜单接管（i18n）。
#[repr(C)]
pub(crate) struct ICoreHostSettingsVtbl {
    pub(crate) query_interface: QiFn,
    pub(crate) add_ref: U32Fn,
    pub(crate) release: U32Fn,
    _get_is_script_enabled: usize,       // [3]
    _put_is_script_enabled: usize,       // [4]
    _get_is_web_message_enabled: usize,  // [5]
    _put_is_web_message_enabled: usize,  // [6]
    _get_are_default_script_dialogs_enabled: usize, // [7]
    _put_are_default_script_dialogs_enabled: usize, // [8]
    _get_is_status_bar_enabled: usize,   // [9]
    _put_is_status_bar_enabled: usize,   // [10]
    _get_are_dev_tools_enabled: usize,   // [11]
    _put_are_dev_tools_enabled: usize,   // [12]
    _get_are_default_context_menus_enabled: usize,  // [13]
    pub(crate) put_are_default_context_menus_enabled: unsafe extern "system" fn(*mut c_void, i32) -> HRESULT, // [14]
    _get_are_host_objects_allowed: usize, // [15]
    _put_are_host_objects_allowed: usize, // [16]
    _get_is_zoom_control_enabled: usize, // [17]
    _put_is_zoom_control_enabled: usize, // [18]
    _get_is_builtin_error_page_enabled: usize, // [19]
    _put_is_builtin_error_page_enabled: usize, // [20]
}

/// ICoreHostWebMessageReceivedEventArgs（5 槽）
#[repr(C)]
pub(crate) struct ICoreHostWebMessageReceivedEventArgsVtbl {
    pub(crate) query_interface: QiFn,
    pub(crate) add_ref: U32Fn,
    pub(crate) release: U32Fn,
    _get_source: usize,                  // [3]
    pub(crate) get_web_message_as_json: unsafe extern "system" fn(*mut c_void, *mut PCWSTR) -> HRESULT, // [4]
}

/// ICoreHostWebResourceRequestedEventArgs（6 槽）
#[repr(C)]
pub(crate) struct ICoreHostWebResourceRequestedEventArgsVtbl {
    pub(crate) query_interface: QiFn,
    pub(crate) add_ref: U32Fn,
    pub(crate) release: U32Fn,
    pub(crate) get_request: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT, // [3]
    _get_response: usize,                // [4]
    pub(crate) put_response: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT, // [5]
}

/// ICoreHostWebResourceRequest（4 槽）
#[repr(C)]
pub(crate) struct ICoreHostWebResourceRequestVtbl {
    pub(crate) query_interface: QiFn,
    pub(crate) add_ref: U32Fn,
    pub(crate) release: U32Fn,
    pub(crate) get_uri: unsafe extern "system" fn(*mut c_void, *mut PCWSTR) -> HRESULT, // [3]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 槽位数量契约：结构体字节数 = 8 × (最高槽位 + 1)。改动槽位必须同步改 HostApi.h 对照注释。
    #[test]
    fn vtable_slot_counts_match_header() {
        assert_eq!(std::mem::size_of::<ICoreHostVtbl>(), 8 * 58);
        assert_eq!(std::mem::size_of::<ICoreHostEnvironmentVtbl>(), 8 * 5);
        assert_eq!(std::mem::size_of::<ICoreHostControllerVtbl>(), 8 * 26);
        assert_eq!(std::mem::size_of::<ICoreHostController2Vtbl>(), 8 * 28);
        assert_eq!(
            std::mem::size_of::<ICoreHostWebMessageReceivedEventArgsVtbl>(),
            8 * 5
        );
        assert_eq!(
            std::mem::size_of::<ICoreHostWebResourceRequestedEventArgsVtbl>(),
            8 * 6
        );
        assert_eq!(
            std::mem::size_of::<ICoreHostWebResourceRequestVtbl>(),
            8 * 4
        );
        assert_eq!(std::mem::size_of::<IStreamVtbl>(), 8 * 5);
        assert_eq!(std::mem::size_of::<ICoreHostSettingsVtbl>(), 8 * 21);
        assert_eq!(
            std::mem::size_of::<ICoreHostEnvironmentOptionsVtbl>(),
            8 * 11
        );
    }

    /// CapturePreview 完成 handler IID 与 HostApi.h L5144 字面值一致
    /// （按新编码契约独立换算：word1 = d2|d3<<16，word2/3 = d4 段字节倒序）
    #[test]
    fn capture_preview_iid_matches_header() {
        assert_eq!(
            IID_ICoreHostCapturePreviewCompletedHandler,
            [0x697e05e9, 0x45fa3d8f, 0xfe8ff496, 0xf5dade1e]
        );
    }

    /// GUID 内存布局锚定：编码结果按小端展开后与 Windows GUID 字节流逐字节一致
    /// （IUnknown = {00000000-0000-0000-C000-000000000046}）。
    /// 此契约是客户端 QI 成功的前提，回归防错位编码复发。
    #[test]
    fn guid_layout_matches_windows_guid_bytes() {
        let bytes = IID_IUnknown;
        let le: [u8; 16] = std::array::from_fn(|i| {
            (bytes[i / 4] >> ((i % 4) * 8)) as u8
        });
        assert_eq!(
            le,
            [
                0x00, 0x00, 0x00, 0x00, // data1
                0x00, 0x00, // data2
                0x00, 0x00, // data3
                0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46, // data4
            ]
        );
    }

    #[test]
    fn wstr_roundtrip_is_nul_terminated() {
        let w = wstr("abc");
        assert_eq!(&w[..3], &[b'a' as u16, b'b' as u16, b'c' as u16]);
        assert_eq!(*w.last().unwrap(), 0);
    }

    /// CoreHostColor 字节序锚定：LE 展开后 A/R/G/B 依序占据字节 0/1/2/3
    /// （与 COREHOST_COLOR struct 内存一致；错序 = A 校验失败 E_INVALIDARG）
    #[test]
    fn core_host_color_layout_matches_struct_memory() {
        let c = core_host_color(0xFF, 0x1E, 0x1E, 0x20); // 深色 chrome
        assert_eq!(c.to_le_bytes(), [0xFF, 0x1E, 0x1E, 0x20]);
    }
}

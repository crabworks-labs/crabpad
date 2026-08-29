//! WebView2 COM 声明。
//! IID 与 vtable 槽位唯一权威来源：assets/webview2/WebView2.h（SDK 头文件，2026-08-28 逐条核对）。
//! 槽位顺序错误 = 调错函数 = 崩溃；任何改动必须回查头文件。

use std::ffi::c_void;

use windows_sys::core::PCWSTR;

pub(crate) type HRESULT = i32;
pub(crate) const S_OK: HRESULT = 0;
pub(crate) const E_NOINTERFACE: HRESULT = 0x8000_4002u32 as i32;
pub(crate) const E_POINTER: HRESULT = 0x8000_4003u32 as i32;

/// GUID 按 u32×4 存储（data1, data2|data3, data4[0..4], data4[4..8]）
pub(crate) type Guid = [u32; 4];

pub(crate) const fn guid(d1: u32, d2: u16, d3: u16, d4: [u8; 8]) -> Guid {
    [
        d1,
        ((d2 as u32) << 16) | d3 as u32,
        ((d4[0] as u32) << 24) | ((d4[1] as u32) << 16) | ((d4[2] as u32) << 8) | d4[3] as u32,
        ((d4[4] as u32) << 24) | ((d4[5] as u32) << 16) | ((d4[6] as u32) << 8) | d4[7] as u32,
    ]
}

pub(crate) const IID_IUnknown: Guid =
    guid(0x00000000, 0x0000, 0x0000, [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46]);
/// 敏捷对象标记：loader 会 QI 完成 handler 是否可跨线程；拒绝会导致环境创建退化
/// 为 inline 完成 + 亲和性损坏的 env（一切方法调用报 UI_E_WRONG_THREAD 0x802A000C）。
/// IID 源：objidl.h / windows-core com_bindings.rs（94ea2b94-e9cc-49e0-c0ff-ee64ca8f5b90）。
pub(crate) const IID_IAgileObject: Guid =
    guid(0x94ea2b94, 0xe9cc, 0x49e0, [0xC0, 0xFF, 0xEE, 0x64, 0xCA, 0x8F, 0x5B, 0x90]);
pub(crate) const IID_ICoreWebView2: Guid =
    guid(0x76eceacb, 0x0462, 0x4d94, [0xac, 0x83, 0x42, 0x3a, 0x67, 0x93, 0x77, 0x5e]);
pub(crate) const IID_ICoreWebView2Environment: Guid =
    guid(0xb96d755e, 0x0319, 0x4e92, [0xa2, 0x96, 0x23, 0x43, 0x6f, 0x46, 0xa1, 0xfc]);
pub(crate) const IID_ICoreWebView2Controller: Guid =
    guid(0x4d00c0d1, 0x9434, 0x4eb6, [0x80, 0x78, 0x86, 0x97, 0xa5, 0x60, 0x33, 0x4f]);
pub(crate) const IID_ICoreWebView2CreateCoreWebView2EnvironmentCompletedHandler: Guid =
    guid(0x4e8a3389, 0xc9d8, 0x4bd2, [0xb6, 0xb5, 0x12, 0x4f, 0xee, 0x6c, 0xc1, 0x4d]);
pub(crate) const IID_ICoreWebView2CreateCoreWebView2ControllerCompletedHandler: Guid =
    guid(0x6c4819f3, 0xc9b7, 0x4260, [0x81, 0x27, 0xc9, 0xf5, 0xbd, 0xe7, 0xf6, 0x8c]);
pub(crate) const IID_ICoreWebView2WebMessageReceivedEventHandler: Guid =
    guid(0x57213f19, 0x00e6, 0x49fa, [0x8e, 0x07, 0x89, 0x8e, 0xa0, 0x1e, 0xcb, 0xd2]);
pub(crate) const IID_ICoreWebView2WebResourceRequestedEventHandler: Guid =
    guid(0xab00b74c, 0x15f1, 0x4646, [0x80, 0xe8, 0xe7, 0x63, 0x41, 0xd2, 0x5d, 0x71]);

#[repr(C)]
pub(crate) struct EventRegistrationToken {
    pub(crate) value: i64,
}

/// COM 对象首字段即 vtable 指针：`obj` 是接口指针
#[inline]
pub(crate) unsafe fn vtbl<T>(obj: *mut c_void) -> *const T {
    *(obj as *const *const T)
}

/// PCWSTR → String（空指针返回空串）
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

/// ICoreWebView2（用到槽 57 → 58 槽；槽位对照 WebView2.h）
#[repr(C)]
pub(crate) struct ICoreWebView2Vtbl {
    pub(crate) query_interface: QiFn,
    pub(crate) add_ref: U32Fn,
    pub(crate) release: U32Fn,
    _get_settings: usize,                // [3]
    _get_source: usize,                  // [4]
    pub(crate) navigate: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT, // [5]
    pub(crate) navigate_to_string: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT, // [6]
    _pad7: usize, _pad8: usize, _pad9: usize, _pad10: usize, _pad11: usize, _pad12: usize,
    _pad13: usize, _pad14: usize, _pad15: usize, _pad16: usize, _pad17: usize, _pad18: usize,
    _pad19: usize, _pad20: usize, _pad21: usize, _pad22: usize, _pad23: usize, _pad24: usize,
    _pad25: usize, _pad26: usize, _pad27: usize, _pad28: usize, // [7..28]
    pub(crate) execute_script: unsafe extern "system" fn(*mut c_void, PCWSTR, *mut c_void) -> HRESULT, // [29]
    _capture_preview: usize,             // [30]（P3 回归截图用，暂不声明签名）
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

/// ICoreWebView2Environment（6 槽；对照 WebView2.h：[3]CreateController [4]CreateWebResourceResponse [5]get_BrowserVersionString）
#[repr(C)]
pub(crate) struct ICoreWebView2EnvironmentVtbl {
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
    pub(crate) get_browser_version_string: unsafe extern "system" fn(*mut c_void, *mut PCWSTR) -> HRESULT, // [5]
}

/// ICoreWebView2Controller（26 槽）
#[repr(C)]
pub(crate) struct ICoreWebView2ControllerVtbl {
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

/// ICoreWebView2WebMessageReceivedEventArgs（5 槽）
#[repr(C)]
pub(crate) struct ICoreWebView2WebMessageReceivedEventArgsVtbl {
    pub(crate) query_interface: QiFn,
    pub(crate) add_ref: U32Fn,
    pub(crate) release: U32Fn,
    _get_source: usize,                  // [3]
    pub(crate) get_web_message_as_json: unsafe extern "system" fn(*mut c_void, *mut PCWSTR) -> HRESULT, // [4]
}

/// ICoreWebView2WebResourceRequestedEventArgs（6 槽）
#[repr(C)]
pub(crate) struct ICoreWebView2WebResourceRequestedEventArgsVtbl {
    pub(crate) query_interface: QiFn,
    pub(crate) add_ref: U32Fn,
    pub(crate) release: U32Fn,
    pub(crate) get_request: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT, // [3]
    _get_response: usize,                // [4]
    pub(crate) put_response: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT, // [5]
}

/// ICoreWebView2WebResourceRequest（4 槽）
#[repr(C)]
pub(crate) struct ICoreWebView2WebResourceRequestVtbl {
    pub(crate) query_interface: QiFn,
    pub(crate) add_ref: U32Fn,
    pub(crate) release: U32Fn,
    pub(crate) get_uri: unsafe extern "system" fn(*mut c_void, *mut PCWSTR) -> HRESULT, // [3]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 槽位数量契约：结构体字节数 = 8 × (最高槽位 + 1)。改动槽位必须同步改 WebView2.h 对照注释。
    #[test]
    fn vtable_slot_counts_match_header() {
        assert_eq!(std::mem::size_of::<ICoreWebView2Vtbl>(), 8 * 58);
        assert_eq!(std::mem::size_of::<ICoreWebView2EnvironmentVtbl>(), 8 * 6);
        assert_eq!(std::mem::size_of::<ICoreWebView2ControllerVtbl>(), 8 * 26);
        assert_eq!(
            std::mem::size_of::<ICoreWebView2WebMessageReceivedEventArgsVtbl>(),
            8 * 5
        );
        assert_eq!(
            std::mem::size_of::<ICoreWebView2WebResourceRequestedEventArgsVtbl>(),
            8 * 6
        );
        assert_eq!(
            std::mem::size_of::<ICoreWebView2WebResourceRequestVtbl>(),
            8 * 4
        );
    }

    #[test]
    fn wstr_roundtrip_is_nul_terminated() {
        let w = wstr("abc");
        assert_eq!(&w[..3], &[b'a' as u16, b'b' as u16, b'c' as u16]);
        assert_eq!(*w.last().unwrap(), 0);
    }
}

//! 单实例门控：双击不同文件不再各开一个窗口——同谱系（同一 exe 全路径）只允许
//! 一个实例存活；后来者把待打开文件经 WM_COPYDATA 转发给既有实例（复用
//! open_dropped_files 链路 → fileOpen 后台链路开 tab），激活其窗口后立即退出。
//!
//! 设计要点：
//! - 锁名含 exe 全路径 FNV-1a 哈希：便携版与安装版各自单实例、互不串扰
//!   （跨谱系转发会把文件开进「另一个应用」的窗口，弊大于利）；
//! - 目标窗口定位 = EnumWindows 按类名 CrabPad + 目标进程 image 路径与本进程
//!   一致，而非裸 FindWindowW——防止把文件发给另一谱系实例的窗口；
//! - 发送方先 AllowSetForegroundWindow(目标 pid) 让渡前台权（双击启动期 shell
//!   尚未剥夺），接收方 Restore + SetForegroundWindow 才不会被系统拒绝置前；
//! - 转发 5s 超时（SMTO_ABORTIFHUNG）+ 3 次重试：对端启动早期窗口未建好偶发
//!   僵死时不卡本进程；重试仍失败放行自启（双击永远有响应，diag 留痕）；
//! - 接收侧：WebHost 未就绪（启动孵化期）路径入 PENDING 暂存，Init 臂消费
//!   （与 STARTUP_OPEN 同模式），启动期转发不丢；
//! - WM_COPYDATA 载荷指针仅在本条消息返回前有效——接收臂同步处理，不得异步接力。

use std::ffi::c_void;

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows_sys::Win32::System::Threading::{
    CreateMutexW, OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, EnumWindows, GetClassNameW, GetWindowThreadProcessId, IsIconic,
    SendMessageTimeoutW, SetForegroundWindow, ShowWindow, SMTO_ABORTIFHUNG, SW_RESTORE,
    WM_COPYDATA,
};

/// WM_COPYDATA 载荷签名（'CPD1' 小端）：防其他寄主消息误触发单实例通道
pub(crate) const COPYDATA_TAG: usize = 0x4350_4431;
/// WM_COPYDATA 结构（winuser COPYDATASTRUCT 的 24 字节 ABI；windows-sys 定义
/// 在未启用的 System_DataExchange feature，手写等价定义免加 feature）
// 字段名对齐 winuser 头文件，不按 Rust snake_case 折行
#[allow(non_snake_case)]
#[repr(C)]
struct CopyDataStruct {
    dwData: usize,
    cbData: u32,
    lpData: *const c_void,
}

/// 启动孵化期接收的转发文件暂存（Init 臂 drain——WebHost 就绪前 fileOpened
/// JSON 直投 WebHost 会无实例丢弃，与 STARTUP_OPEN 同策略门控到前端 ready）
static PENDING: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// 启动门控：返回 true = 本进程继续启动（首个实例或降级放行）；
/// false = 已把文件转发给既有实例并激活其窗口，调用方应立即退出。
/// --shot 截图回归模式由调用方先行剔除（多实例并行截图互不干扰）。
pub(crate) fn acquire_or_forward(paths: &[String]) -> bool {
    let exe = exe_path_lower();
    let name_w: Vec<u16> = mutex_name(&exe)
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let h = CreateMutexW(std::ptr::null(), 0, name_w.as_ptr());
        if h.is_null() {
            // 内核对象创建失败（句柄耗尽等极端场景）：退化为多实例，保启动
            crate::webhost::diag("single-instance: CreateMutexW 失败，放行自启");
            return true;
        }
        if GetLastError() != ERROR_ALREADY_EXISTS {
            // 首个实例：句柄有意不 Close（锁随进程退出自动释放）
            return true;
        }
        // 锁被同谱系既有实例持有：定位其窗口转发
        for attempt in 0..3 {
            if let Some(hwnd) = find_family_window(&exe) {
                let payload = encode_payload(paths);
                let mut pid = 0u32;
                GetWindowThreadProcessId(hwnd, &mut pid);
                if pid != 0 {
                    AllowSetForegroundWindow(pid);
                }
                let mut cds = CopyDataStruct {
                    dwData: COPYDATA_TAG,
                    cbData: (payload.len() * 2) as u32,
                    lpData: payload.as_ptr() as *const c_void,
                };
                let mut lresult = 0usize;
                let sent = SendMessageTimeoutW(
                    hwnd,
                    WM_COPYDATA,
                    0,
                    &mut cds as *mut CopyDataStruct as LPARAM,
                    SMTO_ABORTIFHUNG,
                    5000,
                    &mut lresult,
                );
                if sent != 0 && lresult != 0 {
                    crate::webhost::diag(&format!(
                        "single-instance: 转发成功（{} 个文件），本进程退场",
                        paths.len()
                    ));
                    return false;
                }
                crate::webhost::diag(&format!(
                    "single-instance: 第 {} 次转发未确认（sent={sent:#x} lresult={lresult}）",
                    attempt + 1
                ));
            } else {
                crate::webhost::diag(&format!(
                    "single-instance: 第 {} 次未找到同谱系窗口（对端启动早期？）",
                    attempt + 1
                ));
            }
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
        // 重试仍失败：放行自启（双击永远有响应优先于严格单例），diag 留痕
        crate::webhost::diag("single-instance: 转发三次未达，放行自启");
        true
    }
}

/// WM_COPYDATA 接收臂（wnd_proc 调用）：返回 true = 已处理（调用方回 1，
/// 不再走 DefWindowProc——载荷 tag 不匹配的转发消息必须原样交给系统）
/// # Safety
/// lp 须为本条 WM_COPYDATA 消息原样传来的 LPARAM（指针仅本条消息有效）
pub(crate) unsafe fn handle_copydata(hwnd: HWND, lp: LPARAM) -> bool {
    let cds = lp as *const CopyDataStruct;
    if cds.is_null() || (*cds).dwData != COPYDATA_TAG {
        return false;
    }
    let count = ((*cds).cbData / 2) as usize;
    let paths = if count == 0 || (*cds).lpData.is_null() {
        Vec::new()
    } else {
        decode_payload(std::slice::from_raw_parts((*cds).lpData as *const u16, count))
    };
    // 激活既有窗口：最小化先还原；发送方已 AllowSetForegroundWindow 让渡前台权，
    // 本进程 SetForegroundWindow 不再被系统拒置前
    if IsIconic(hwnd) != 0 {
        ShowWindow(hwnd, SW_RESTORE);
    }
    SetForegroundWindow(hwnd);
    if paths.is_empty() {
        crate::webhost::diag("single-instance: 转发到达（无文件，仅激活）");
    } else if crate::WEBHOST_READY.load(std::sync::atomic::Ordering::Acquire) {
        crate::webhost::diag(&format!("single-instance: 转发到达 {} 个文件", paths.len()));
        crate::open_dropped_files(paths);
    } else {
        crate::webhost::diag(&format!(
            "single-instance: 转发到达 {} 个文件（WebHost 未就绪，暂存 Init 消费）",
            paths.len()
        ));
        PENDING.lock().unwrap().extend(paths);
    }
    true
}

/// Init 臂消费孵化期暂存的转发文件（与 STARTUP_OPEN take 同模式）
pub(crate) fn drain_pending() -> Vec<String> {
    std::mem::take(&mut *PENDING.lock().unwrap())
}

/// 转发载荷编码：路径 join '\n' 后 UTF-16 码元序列（路径可含任何合法字符，
/// '\n' 非法故作分隔；长度由 cbData 携带，无 NUL 终止）
fn encode_payload(paths: &[String]) -> Vec<u16> {
    paths.join("\n").encode_utf16().collect()
}

fn decode_payload(units: &[u16]) -> Vec<String> {
    String::from_utf16_lossy(units)
        .split('\n')
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect()
}

/// 本进程 exe 全路径小写（谱系标识）：GetModuleFileNameW 失败退空串（锁名
/// 退化为公共名——退化场景下仍单实例，转发匹配随即失败放行自启）
fn exe_path_lower() -> String {
    let mut buf = [0u16; 1024];
    let n = unsafe { GetModuleFileNameW(std::ptr::null_mut(), buf.as_mut_ptr(), buf.len() as u32) }
        as usize;
    String::from_utf16_lossy(&buf[..n]).to_lowercase()
}

/// 命名互斥锁（Local 会话命名空间，登出即清）：CrabPad.si.<exe 路径哈希>。
/// 路径小写归一内聚于此（Windows 路径大小写不敏感）
fn mutex_name(exe_path: &str) -> String {
    format!(
        "Local\\CrabPad.si.{:016x}",
        fnv1a64(exe_path.to_lowercase().as_bytes())
    )
}

/// FNV-1a 64 位（无依赖短哈希，谱系互斥锁名用）
fn fnv1a64(data: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in data {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

// 枚举上下文（EnumWindows 回调无闭包参数，thread_local 中转）
thread_local! {
    static ENUM_CTX: std::cell::RefCell<(String, Option<HWND>)> =
        const { std::cell::RefCell::new((String::new(), None)) };
}

/// 定位同谱系既有实例的主窗口：类名 CrabPad + 目标进程 image 路径与本进程一致
fn find_family_window(exe_lower: &str) -> Option<HWND> {
    unsafe {
        ENUM_CTX.with(|ctx| *ctx.borrow_mut() = (exe_lower.to_string(), None));
        EnumWindows(Some(enum_family_window), 0);
        ENUM_CTX.with(|ctx| ctx.borrow().1)
    }
}

unsafe extern "system" fn enum_family_window(hwnd: HWND, _lp: LPARAM) -> i32 {
    ENUM_CTX.with(|ctx| {
        let mut ctx = ctx.borrow_mut();
        if ctx.1.is_some() {
            return 0; // 已命中，停止枚举
        }
        let mut cls = [0u16; 16];
        let n = GetClassNameW(hwnd, cls.as_mut_ptr(), 16) as usize;
        if cls[..n] != CLASS_CRABPAD {
            return 1; // 类名不匹配，继续枚举
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 || pid == std::process::id() {
            return 1; // 自身/不明归属，继续（防御：门控期本进程无窗口）
        }
        match process_image_lower(pid) {
            Some(img) if img == ctx.0 => {
                ctx.1 = Some(hwnd);
                0
            }
            _ => 1, // 异谱系（便携版/安装版并存）窗口，跳过
        }
    })
}

/// 主窗口类名（main.rs RegisterClassW 同源："CrabPad"）
const CLASS_CRABPAD: [u16; 7] = [67, 114, 97, 98, 80, 97, 100];

fn process_image_lower(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut n = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut n);
        CloseHandle(h);
        if ok == 0 {
            None
        } else {
            Some(String::from_utf16_lossy(&buf[..n as usize]).to_lowercase())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{decode_payload, encode_payload, fnv1a64, mutex_name};

    /// 载荷往返：多路径含中文/空格/盘符，逐条还原
    #[test]
    fn payload_roundtrip() {
        let paths = vec![
            r"C:\a b\笔记.md".to_string(),
            r"D:\会议纪要\2026-09-18 记录.txt".to_string(),
            r"E:\plain.txt".to_string(),
        ];
        assert_eq!(decode_payload(&encode_payload(&paths)), paths);
    }

    /// 空载荷 = 仅激活转发；单路径= 双击单文件
    #[test]
    fn payload_empty_and_single() {
        assert!(decode_payload(&encode_payload(&[])).is_empty());
        assert!(encode_payload(&[]).is_empty());
        let one = vec![r"C:\x.txt".to_string()];
        assert_eq!(decode_payload(&encode_payload(&one)), one);
    }

    /// FNV-1a 64 标准测试向量；锁名按 exe 谱系区分且稳定
    #[test]
    fn fnv1a64_known_vectors_and_mutex_namespacing() {
        assert_eq!(fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
        let portable = mutex_name(r"d:\portable\crabpad.exe");
        let installed = mutex_name(r"c:\program files\crabpad\crabpad.exe");
        assert_ne!(portable, installed, "不同谱系锁名必须互异");
        assert_eq!(portable, mutex_name(r"D:\PORTABLE\CRABPAD.EXE"), "已小写归一");
        assert!(portable.starts_with("Local\\CrabPad.si."));
    }
}

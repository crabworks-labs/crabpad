//! 内存占用监控（关于对话框）：Toolhelp 快照枚举 + 两层 BFS 收集 webhost 子进程
//! + PSAPI 双口径读数（物理内存/已申请内存）+ EmptyWorkingSet 修剪工作集。
//! 纯函数 descendant_pids 单测覆盖结构判定；collect/release 走真实 API（本进程冒烟断言）。

use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::ProcessStatus::{
    EmptyWorkingSet, GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, OpenProcess, PROCESS_QUERY_INFORMATION,
    PROCESS_SET_QUOTA, PROCESS_VM_READ,
};

/// 快照条目（collect 阶段从 PROCESSENTRY32W 提取；exe 统一小写比较）
pub(crate) struct ProcEntry {
    pub pid: u32,
    pub ppid: u32,
    pub exe: String,
}

/// webhost 子进程可执行名（快照比较统一小写）
pub(crate) const WEBVIEW_EXE: &str = "msedgewebview2.exe";

/// 单进程内存读数（字节）
pub(crate) struct ProcMem {
    pub ws: u64,
    pub priv_commit: u64,
}

/// 内存快照：主进程 + webhost 子进程合计（memInfo 回包载荷）
pub(crate) struct MemSnapshot {
    pub host: ProcMem,
    pub web: ProcMem,
    /// 读数成功的子进程数（打开/读取失败的已跳过）
    pub web_proc_count: u32,
}

/// 枚举 webhost 子进程 PID（原子快照 + 两层 BFS；快照失败 => 空表）
fn webview_pids() -> Vec<u32> {
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return Vec::new();
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut entries: Vec<ProcEntry> = Vec::new();
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                let name: String = entry
                    .szExeFile
                    .iter()
                    .take_while(|&&c| c != 0)
                    .map(|&c| char::from_u32(u32::from(c)).unwrap_or('\u{FFFD}'))
                    .collect();
                entries.push(ProcEntry {
                    pid: entry.th32ProcessID,
                    ppid: entry.th32ParentProcessID,
                    exe: name.to_lowercase(),
                });
                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
        descendant_pids(&entries, GetCurrentProcessId())
    }
}

/// 单进程读数（句柄已打开）；失败 => None（调用方按 0 跳过）。
/// cb 传 EX 结构大小以取得 PrivateUsage（已申请内存字节）
unsafe fn read_mem(handle: *mut core::ffi::c_void) -> Option<ProcMem> {
    let mut pmc: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
    pmc.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    let ok = GetProcessMemoryInfo(
        handle,
        &mut pmc as *mut PROCESS_MEMORY_COUNTERS_EX as *mut PROCESS_MEMORY_COUNTERS,
        pmc.cb,
    );
    if ok == 0 {
        return None;
    }
    Some(ProcMem { ws: pmc.WorkingSetSize as u64, priv_commit: pmc.PrivateUsage as u64 })
}

/// 两层 BFS 纯函数：root 自身排除；仅收集 exe == WEBVIEW_EXE 的后代。
/// crabpad → webhost browser → renderer/gpu/utility 链天然两层内；
/// 非 webhost 直系子进程整棵剪枝；visited 集合防御异常快照中的环。
pub(crate) fn descendant_pids(entries: &[ProcEntry], root: u32) -> Vec<u32> {
    // ppid → [pid] 子进程索引（快照一次遍历建立；快照内 PPID 自洽，无 PID 复用竞态）
    let mut children: std::collections::HashMap<u32, Vec<u32>> = std::collections::HashMap::new();
    for e in entries {
        children.entry(e.ppid).or_default().push(e.pid);
    }
    let mut out = Vec::new();
    let mut visited: std::collections::HashSet<u32> = std::collections::HashSet::new();
    // 第一层：root 的直接子进程；第二层：browser 的子进程（沿链扩展）
    let mut frontier: Vec<u32> = children.get(&root).cloned().unwrap_or_default();
    while let Some(pid) = frontier.pop() {
        if !visited.insert(pid) {
            continue;
        }
        let is_web = entries.iter().any(|e| e.pid == pid && e.exe == WEBVIEW_EXE);
        if is_web {
            out.push(pid);
            if let Some(grand) = children.get(&pid) {
                frontier.extend(grand.iter().copied());
            }
        }
    }
    out
}

/// 收集内存快照：主进程（伪句柄零开销）+ 全部 webhost 子进程求和。
/// 单进程打开/读失败按 0 跳过；快照整体失败 => None（前端显示 --）
pub(crate) fn collect() -> Option<MemSnapshot> {
    let host = unsafe { read_mem(GetCurrentProcess()) }.unwrap_or(ProcMem { ws: 0, priv_commit: 0 });
    let mut web = ProcMem { ws: 0, priv_commit: 0 };
    let mut web_proc_count = 0u32;
    for pid in webview_pids() {
        unsafe {
            // 读数需 QUERY_INFORMATION | VM_READ；空句柄 / INVALID_HANDLE_VALUE 均视为失败
            let handle = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, 0, pid);
            if handle.is_null() || handle == INVALID_HANDLE_VALUE {
                continue;
            }
            if let Some(m) = read_mem(handle) {
                web.ws += m.ws;
                web.priv_commit += m.priv_commit;
                web_proc_count += 1;
            }
            CloseHandle(handle);
        }
    }
    Some(MemSnapshot { host, web, web_proc_count })
}

/// 释放内存（修剪工作集）：本进程 + 全部 webhost 子进程逐个 EmptyWorkingSet。
/// 物理占用换出 standby 列表，再次访问按需换回，可逆零风险。返回 (成功数, 失败数)
pub(crate) fn release_working_sets() -> (u32, u32) {
    let self_pid = unsafe { GetCurrentProcessId() };
    let mut pids = vec![self_pid];
    pids.extend(webview_pids());
    let mut ok = 0u32;
    let mut fail = 0u32;
    for pid in pids {
        unsafe {
            // 本进程走伪句柄；子进程需 QUERY_INFORMATION | SET_QUOTA（EmptyWorkingSet 要求）
            let success = if pid == self_pid {
                EmptyWorkingSet(GetCurrentProcess()) != 0
            } else {
                let handle = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_SET_QUOTA, 0, pid);
                if handle.is_null() || handle == INVALID_HANDLE_VALUE {
                    false
                } else {
                    let s = EmptyWorkingSet(handle) != 0;
                    CloseHandle(handle);
                    s
                }
            };
            if success { ok += 1 } else { fail += 1 }
        }
    }
    (ok, fail)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(pid: u32, ppid: u32, exe: &str) -> ProcEntry {
        ProcEntry { pid, ppid, exe: exe.to_string() }
    }

    /// 两层链：browser 直系 + renderer 隔代均收集；root 自身不收
    #[test]
    fn two_levels() {
        let snap = vec![
            e(1, 0, "crabpad.exe"),
            e(2, 1, WEBVIEW_EXE),
            e(3, 2, WEBVIEW_EXE),
            e(4, 2, WEBVIEW_EXE),
        ];
        let mut got = descendant_pids(&snap, 1);
        got.sort_unstable();
        assert_eq!(got, vec![2, 3, 4]);
    }

    /// 非 webhost 直系子进程整棵剪枝（其孙进程也不收）
    #[test]
    fn non_web_branch_pruned() {
        let snap = vec![
            e(1, 0, "crabpad.exe"),
            e(5, 1, "other.exe"),
            e(6, 5, WEBVIEW_EXE),
        ];
        assert!(descendant_pids(&snap, 1).is_empty());
    }

    /// 环引用防御：重复 pid 构造环不死循环（visited 剪枝后正常终止）
    #[test]
    fn cycle_defense() {
        let snap = vec![
            e(2, 1, WEBVIEW_EXE),
            e(3, 2, WEBVIEW_EXE),
            e(2, 3, WEBVIEW_EXE),
        ];
        let mut got = descendant_pids(&snap, 1);
        got.sort_unstable();
        assert_eq!(got, vec![2, 3]);
    }

    /// 无子进程：空表
    #[test]
    fn no_children() {
        let snap = vec![e(1, 0, "crabpad.exe")];
        assert!(descendant_pids(&snap, 1).is_empty());
    }

    /// 真实 API 冒烟：本进程必有物理内存占用与已申请内存
    #[test]
    fn collect_smoke() {
        let snap = collect().expect("快照不应失败");
        assert!(snap.host.ws > 0);
        assert!(snap.host.priv_commit > 0);
    }

    /// 释放冒烟：至少处理自身 1 个进程且成功
    #[test]
    fn release_smoke() {
        let (ok, fail) = release_working_sets();
        assert!(ok + fail >= 1);
        assert!(ok >= 1);
    }
}

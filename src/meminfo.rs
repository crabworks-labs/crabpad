//! 内存占用监控（关于对话框）：Toolhelp 快照枚举 + 两层 BFS 收集 WebView2 子进程
//! + PSAPI 双口径读数（工作集/私有提交）+ EmptyWorkingSet 修剪工作集。
//! 纯函数 descendant_pids 单测覆盖结构判定；collect/release 走真实 API（本进程冒烟断言）。

/// 快照条目（collect 阶段才构造消费；Task 1 仅测试构造，dead_code 待 Task 3 移除）
#[allow(dead_code)]
pub(crate) struct ProcEntry {
    pub pid: u32,
    pub ppid: u32,
    pub exe: String,
}

/// WebView2 子进程可执行名（快照比较统一小写）
#[allow(dead_code)]
pub(crate) const WEBVIEW_EXE: &str = "msedgewebview2.exe";

/// 两层 BFS：root 自身排除；仅收集 exe == WEBVIEW_EXE 的后代。
/// crabpad → WebView2 browser → renderer/gpu/utility 链天然两层内；
/// 非 WebView 直系子进程整棵剪枝；visited 集合防御异常快照中的环。
#[allow(dead_code)]
pub(crate) fn descendant_pids(entries: &[ProcEntry], root: u32) -> Vec<u32> {
    // ppid → [pid] 子进程索引（快照一次遍历建立；快照内 PPID 自洽，无 PID 复用竞态）
    let mut children: std::collections::HashMap<u32, Vec<u32>> = std::collections::HashMap::new();
    for e in entries {
        children.entry(e.ppid).or_default().push(e.pid);
    }
    let mut out = Vec::new();
    let mut visited: std::collections::HashSet<u32> = std::collections::HashSet::new();
    // 第一层：root 的直接子进程；第二层：WebView2 browser 的子进程（沿链扩展）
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

    /// 非 WebView 直系子进程整棵剪枝（其孙进程也不收）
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
}

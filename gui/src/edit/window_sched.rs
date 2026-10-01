//! K5 大文件窗调度（实现方案 §3 K5）：现役 500 行窗/滚动换窗/乱序自愈
//! 三件套 Rust 化（P2 专利逻辑移植，语义与 ui/src/stores/documents.ts 镜像）。
//!
//! 纯逻辑模块——不执行 IO。产出 `WindowAction` 由调用方翻译为实际桥调用
//! （readLines/writeSlice）。调度器状态与前端 largeState 一一对应。

/// 调度器动作（调用方执行）
#[derive(Debug, Clone, PartialEq)]
pub enum WindowAction {
    /// 请求读取 [start, start+count) 行（1-based start）
    ReadLines { start: usize, count: usize },
    /// 换窗完成，定位到指定行（1-based 文件行号）
    Reveal(usize),
    /// 无动作
    None,
}

/// 大文件窗调度器（每标签一个实例）
#[derive(Debug, Clone)]
pub struct WindowScheduler {
    /// 当前窗口起始行（1-based）
    pub start_line: usize,
    /// 当前窗口实际行数
    pub window_lines: usize,
    /// 全文件总行数
    pub total_lines: usize,
    /// 窗口尺寸（请求行数）
    pub window_size: usize,
    /// 在途换窗请求互斥（true = 已发 readLines 未回）
    pub pending: bool,
    /// 换窗完成后的定位行（undefined = 窗口首行）
    pub reveal_line: Option<usize>,
    /// pending 期间被合并的换窗请求起点（回包落地即补发）
    pub queued_start: Option<usize>,
    /// 与 queued_start 配对的定位行
    pub queued_reveal: Option<usize>,
}

impl WindowScheduler {
    /// 新建调度器（初始窗口 = 文件头）
    pub fn new(total_lines: usize, window_size: usize) -> Self {
        let window_lines = window_size.min(total_lines);
        Self {
            start_line: 1,
            window_lines,
            total_lines,
            window_size,
            pending: false,
            reveal_line: None,
            queued_start: None,
            queued_reveal: None,
        }
    }

    /// 以 center 行计算 clamp 后的窗口起点
    fn compute_start(&self, center: usize) -> usize {
        let half = self.window_size / 2;
        let max_start = if self.total_lines > self.window_size {
            self.total_lines - self.window_size + 1
        } else {
            1
        };
        center.saturating_sub(half).max(1).min(max_start)
    }

    /// 当前窗口末尾行（1-based，inclusive）
    pub fn end_line(&self) -> usize {
        self.start_line + self.window_lines.saturating_sub(1)
    }

    /// 滚动驱动换窗：可视行接近窗口边界时自动加载相邻窗口。
    /// 守卫阈值 = 窗口行数的 25%（比例随 windowSize 缩放）。
    pub fn ensure_visible(&mut self, visible_top: usize, visible_bottom: usize) -> WindowAction {
        if self.pending {
            return WindowAction::None;
        }
        let guard = (self.window_lines / 4).max(40);
        let end = self.end_line();
        let half = self.window_size / 2;

        let center = if visible_top <= self.start_line + guard && self.start_line > 1 {
            // 接近窗口顶 → 向上换窗
            let c = self.start_line.saturating_sub(half).max(1);
            self.reveal_line = Some(c); // 新窗口中部，远离守卫区
            c
        } else if visible_bottom >= end.saturating_sub(guard) && end < self.total_lines {
            // 接近窗口底 → 向下换窗
            let c = (end + half).min(self.total_lines);
            self.reveal_line = Some(c);
            c
        } else {
            return WindowAction::None;
        };

        let start = self.compute_start(center);
        self.pending = true;
        WindowAction::ReadLines {
            start,
            count: self.window_size,
        }
    }

    /// 以 center_line 为中心加载窗口（查找命中跳转/编辑此区域刷新共用）。
    /// pending 在途期间 coalesce 为最新目标（queued_start/queued_reveal）。
    pub fn load_centered(&mut self, center_line: usize) -> WindowAction {
        let start = self.compute_start(center_line);
        if self.pending {
            self.queued_start = Some(start);
            self.queued_reveal = Some(center_line);
            return WindowAction::None;
        }
        self.reveal_line = Some(center_line);
        self.pending = true;
        WindowAction::ReadLines {
            start,
            count: self.window_size,
        }
    }

    /// 处理 readLines 回包：更新窗口状态 → 检查 queued → 返回后续动作。
    /// `resp_start` = 回包的起始行（1-based），`resp_lines` = 实际行数。
    pub fn handle_lines_read(&mut self, resp_start: usize, resp_lines: usize) -> WindowAction {
        self.start_line = resp_start;
        self.window_lines = resp_lines;

        // revealLine 定位（由调用方执行滚动）
        let reveal = self.reveal_line.take();

        // pending 期间被合并的请求立即补发（保持 pending 锁）
        if let Some(qs) = self.queued_start.take() {
            let qr = self.queued_reveal.take();
            self.reveal_line = qr;
            self.pending = true;
            return WindowAction::ReadLines {
                start: qs,
                count: self.window_size,
            };
        }

        // 无合并请求 → 延迟解锁（调用方在 50ms 后清 pending）
        // 此处直接清除（Rust 侧由调用方控制时序）
        self.pending = false;

        match reveal {
            Some(line) => WindowAction::Reveal(line),
            None => WindowAction::None,
        }
    }

    /// 更新总行数（文件被外部追加/截断后）
    pub fn update_total_lines(&mut self, total: usize) {
        self.total_lines = total;
        // 钳位当前窗口
        if self.start_line > self.total_lines.max(1) {
            self.start_line = self.total_lines.max(1);
        }
    }

    /// 目标行是否在当前窗口内
    pub fn contains_line(&self, line: usize) -> bool {
        line >= self.start_line && line <= self.end_line()
    }

    /// 落窗校验：回包窗口是否包含目标行；不含时计算自愈重跳的窗口起点
    pub fn validate_and_remediate(&mut self, target_line: usize) -> Option<WindowAction> {
        if self.contains_line(target_line) {
            return None;
        }
        // 目标行不在窗口 → 以目标行为中心重跳（最多 2 次由调用方控制）
        let start = self.compute_start(target_line);
        if self.pending {
            self.queued_start = Some(start);
            self.queued_reveal = Some(target_line);
            return None;
        }
        self.reveal_line = Some(target_line);
        self.pending = true;
        Some(WindowAction::ReadLines {
            start,
            count: self.window_size,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sched(total: usize, win: usize) -> WindowScheduler {
        WindowScheduler::new(total, win)
    }

    #[test]
    fn new_starts_at_line_1() {
        let s = sched(10000, 500);
        assert_eq!(s.start_line, 1);
        assert_eq!(s.window_lines, 500);
        assert_eq!(s.total_lines, 10000);
        assert!(!s.pending);
    }

    #[test]
    fn small_file_window_covers_all() {
        let s = sched(100, 500);
        assert_eq!(s.window_lines, 100);
        assert_eq!(s.end_line(), 100);
    }

    // ── compute_start 钳位 ──

    #[test]
    fn compute_start_clamps_to_valid_range() {
        let s = sched(10000, 500);
        // center=1 → start=1
        assert_eq!(s.compute_start(1), 1);
        // center=10000 → start = 10000-500+1 = 9501
        assert_eq!(s.compute_start(10000), 9501);
        // center=5000 → start = 5000-250 = 4750
        assert_eq!(s.compute_start(5000), 4750);
    }

    // ── load_centered ──

    #[test]
    fn load_centered_sends_read_lines() {
        let mut s = sched(10000, 500);
        let action = s.load_centered(5000);
        assert!(s.pending);
        assert_eq!(s.reveal_line, Some(5000));
        match action {
            WindowAction::ReadLines { start, count } => {
                assert_eq!(count, 500);
                assert!(start <= 5000 && 5000 <= start + 499);
            }
            _ => panic!("expected ReadLines"),
        }
    }

    #[test]
    fn load_centered_coalesces_during_pending() {
        let mut s = sched(10000, 500);
        s.load_centered(5000); // → pending
        let action = s.load_centered(7000); // coalesce
        assert_eq!(action, WindowAction::None);
        assert!(s.queued_start.is_some());
        assert_eq!(s.queued_reveal, Some(7000));
    }

    // ── handle_lines_read ──

    #[test]
    fn handle_lines_read_returns_reveal() {
        let mut s = sched(10000, 500);
        s.load_centered(5000);
        let action = s.handle_lines_read(4751, 500);
        assert_eq!(s.start_line, 4751);
        assert_eq!(s.window_lines, 500);
        assert!(!s.pending);
        assert_eq!(action, WindowAction::Reveal(5000));
    }

    #[test]
    fn handle_lines_read_resends_queued() {
        let mut s = sched(10000, 500);
        s.load_centered(5000);
        s.load_centered(7000); // coalesce
        let action = s.handle_lines_read(4751, 500);
        // 应补发 queued 请求
        match action {
            WindowAction::ReadLines { start, count } => {
                assert_eq!(count, 500);
                let qs = s.compute_start(7000);
                assert_eq!(start, qs);
            }
            _ => panic!("expected ReadLines for queued"),
        }
        assert!(s.pending); // 保持锁
        assert_eq!(s.reveal_line, Some(7000));
    }

    // ── ensure_visible ──

    #[test]
    fn ensure_visible_no_action_when_comfortable() {
        let mut s = sched(10000, 500);
        // 可视行在窗口中部——不触发
        let action = s.ensure_visible(200, 300);
        assert_eq!(action, WindowAction::None);
    }

    #[test]
    fn ensure_visible_top_guard_triggers_upward() {
        let mut s = sched(10000, 500);
        // 模拟当前窗口从 4000 开始
        s.start_line = 4000;
        s.window_lines = 500;
        let guard = 125; // 500/4 = 125
        let action = s.ensure_visible(4000, 4100); // visible_top 在守卫区内
        assert!(s.pending);
        match action {
            WindowAction::ReadLines { start, .. } => {
                assert!(start < 4000, "should load upward");
            }
            _ => panic!("expected ReadLines"),
        }
    }

    #[test]
    fn ensure_visible_bottom_guard_triggers_downward() {
        let mut s = sched(10000, 500);
        s.start_line = 4000;
        s.window_lines = 500;
        let guard = 125;
        let action = s.ensure_visible(4300, 4499); // visible_bottom 接近 end (4499)
        assert!(s.pending);
        match action {
            WindowAction::ReadLines { start, .. } => {
                assert!(start > 4000, "should load downward");
            }
            _ => panic!("expected ReadLines"),
        }
    }

    #[test]
    fn ensure_visible_blocked_when_pending() {
        let mut s = sched(10000, 500);
        s.pending = true;
        let action = s.ensure_visible(1, 100);
        assert_eq!(action, WindowAction::None);
    }

    #[test]
    fn ensure_visible_no_upward_at_file_start() {
        let mut s = sched(10000, 500);
        // start_line=1 → 上方无内容
        let action = s.ensure_visible(1, 100);
        assert_eq!(action, WindowAction::None);
    }

    // ── 乱序自愈 ──

    #[test]
    fn validate_and_remediate_in_window() {
        let mut s = sched(10000, 500);
        s.start_line = 4751;
        s.window_lines = 500;
        assert!(s.validate_and_remediate(5000).is_none()); // 在窗口内
    }

    #[test]
    fn validate_and_remediate_out_of_window() {
        let mut s = sched(10000, 500);
        s.start_line = 4751;
        s.window_lines = 500;
        let action = s.validate_and_remediate(7000);
        assert!(action.is_some());
        assert!(s.pending);
        assert_eq!(s.reveal_line, Some(7000));
    }

    #[test]
    fn validate_and_remediate_coalesces_when_pending() {
        let mut s = sched(10000, 500);
        s.start_line = 4751;
        s.window_lines = 500;
        s.pending = true;
        let action = s.validate_and_remediate(7000);
        assert!(action.is_none());
        assert!(s.queued_start.is_some());
        assert_eq!(s.queued_reveal, Some(7000));
    }

    // ── update_total_lines ──

    #[test]
    fn update_total_lines_clamps_start() {
        let mut s = sched(10000, 500);
        s.start_line = 9000;
        s.update_total_lines(5000);
        assert_eq!(s.start_line, 5000);
    }

    // ── 端到端序列（模拟乱序场景）──

    #[test]
    fn out_of_order_responses_latest_wins() {
        let mut s = sched(200000, 500);
        // 1. 跳转到 5000
        s.load_centered(5000); // pending, start=4751
        // 2. 又跳转到 50000（coalesce）
        s.load_centered(50000); // queued_start=49751, queued_reveal=50000

        // 3. 第一个回包到达
        let action = s.handle_lines_read(4751, 500);
        // 应立即补发 queued（不回退到旧窗口）
        match action {
            WindowAction::ReadLines { start, .. } => {
                assert!(start <= 50000 && 50000 <= start + 499);
            }
            _ => panic!("expected resend"),
        }
        assert!(s.pending);

        // 4. 第二个回包到达（新窗口）
        let action = s.handle_lines_read(49751, 500);
        assert_eq!(s.start_line, 49751);
        assert!(!s.pending);
        assert_eq!(action, WindowAction::Reveal(50000));
    }

    #[test]
    fn multiple_coalesce_latest_only() {
        let mut s = sched(200000, 500);
        s.load_centered(5000);
        s.load_centered(10000);
        s.load_centered(20000); // 只有最新的 20000 被保留
        assert_eq!(s.queued_reveal, Some(20000));
        let qs = s.queued_start.unwrap();
        assert!(qs <= 20000 && 20000 <= qs + 499);
    }

    /// K5 gate：20 万行文档滚动行为一致性 + 内存有界性
    /// （调度器本身 O(1) 状态；行为断言 = 滚动换窗与跳转组合序列产出正确动作）
    #[test]
    fn gate_200k_lines_scroll_and_jump() {
        let mut s = sched(200_000, 500);
        let mut actions = Vec::new();

        // 模拟连续向下滚动 10 次（每次换窗→回包→再换窗）
        for round in 0..10 {
            let end = s.end_line();
            let action = s.ensure_visible(end - 10, end);
            assert!(s.pending, "round {round}: should be pending");
            actions.push(action);
            // 模拟回包（start 由 action 带回）
            if let Some(WindowAction::ReadLines { start, .. }) = actions.last() {
                let start = *start;
                s.handle_lines_read(start, 500);
            }
        }
        // 10 次换窗后窗口应远离起点
        assert!(s.start_line > 1);

        // 查找命中跳转到 150000
        let action = s.load_centered(150_000);
        assert!(s.pending);
        if let WindowAction::ReadLines { start, .. } = action {
            assert!(start <= 150_000 && 150_000 <= start + 499);
        }
        s.handle_lines_read(s.compute_start(150_000), 500);

        // 验证目标在窗口内
        assert!(s.contains_line(150_000));
        assert!(!s.pending);
    }
}

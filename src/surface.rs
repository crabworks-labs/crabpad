//! M5 内核×渲染对接（实现方案 v1.1 注记 1：K 系列产出首次接入渲染管线）。
//!
//! 对接面：`EditorSurface` 组合——
//! - **K1/K2** 文档：`RopeTxn`（编辑即事务，`insert_at_caret` 带撤销单元）
//! - **K4** Monarch 着色：lexer 状态栈**检查点缓存**（每 [`CHECKPOINT_EVERY`]
//!   行快照栈顶状态），跳转/换窗从最近检查点重放，不从第 1 行全量重推；
//!   编辑使 `dirty_from` 起的检查点作废（前向失效）
//! - **K5** 大文件窗调度：`WindowScheduler` 驱动物化窗口（> [`LARGE_THRESHOLD`]
//!   行启用）；token 缓存以窗口为界——窗口外不持有任何 token 数据
//! - **K3** 查找装饰：可视行 `line_hits` → 命中矩形（背景层）
//! - **view** 光标/选区/行号栏/滚动条几何（shaping 同源 FontSystem 注入）
//!
//! `plan_frame` 产出自有所有权的 [`FramePlan`]（headless 可测）；
//! [`apply_plan`] 是唯一碰 wgpu 的点（借用转 `LineSpec` 铺场景）。

use cosmic_text::FontSystem;
use std::cell::RefCell;
use std::rc::Rc;

use crate::edit::bridge::SharedDoc;
use crate::edit::doc::{EditorKernelDoc, Pos};
use crate::edit::find::{self, Condition};
use crate::edit::monarch::{compile, MonarchLexer, TokenSpan};
use crate::edit::nav::{self, Nav};
use crate::edit::txn::RopeTxn;
use crate::edit::window_sched::{WindowAction, WindowScheduler};
use crate::render::{GlyphAtlas, LineSpec, QuadInstance, Scene, Theme};
use crate::view;

/// lexer 状态检查点间隔（行）：每 256 行快照一次状态栈
pub const CHECKPOINT_EVERY: usize = 256;
/// 大文件窗口行数（与前端 windowSize 对齐）
pub const LARGE_WINDOW: usize = 500;
/// 行数超过阈值即走 K5 大文件窗路径（小文档单窗 = 全文）
pub const LARGE_THRESHOLD: usize = 2000;

/// 视口几何（物理像素；字号/行高/pad 由调用方乘好 scale 传入）
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub width: f32,
    pub height: f32,
    pub font_size: f32,
    pub line_h: f32,
    pub pad: f32,
}

impl Viewport {
    /// 视口内完整行数
    pub fn visible_lines(&self) -> usize {
        (((self.height - 2.0 * self.pad) / self.line_h).floor() as usize).max(1)
    }
    pub fn scale(&self) -> f32 {
        self.line_h / 34.0
    }
}

/// 一行的帧计划（自有所有权；`apply_plan` 时转借用 `LineSpec`）
#[derive(Clone, Debug)]
pub struct LineOwned {
    pub text: String,
    pub origin: [f32; 2],
    pub color: [f32; 4],
    pub spans: Vec<(usize, [f32; 4])>,
    pub font_size: f32,
    pub line_height: f32,
    /// A.31：字体族回退列表（行号栏与正文同族；空 = 缺省无衬线）
    pub family: Vec<String>,
}

/// 一帧的全部产出（headless 可测）
#[derive(Clone, Debug)]
pub struct FramePlan {
    /// 正文行（可视窗口内）
    pub lines: Vec<LineOwned>,
    /// 行号行（与 `lines` 同序对齐）
    pub gutter: Vec<LineOwned>,
    /// 背景层（chrome 底色 → 当前行 → 选区 → 查找命中 → 光标 → 滚动条）
    pub bg: Vec<QuadInstance>,
    /// 首个可见文档行（1 起）
    pub first_line: usize,
    /// 文档总行数
    pub total_lines: usize,
}

pub struct EditorSurface {
    /// 文档 rope（**A.17 单一权威**）：`Rc<RefCell<..>>` 以便宿主把同一份登记给
    /// 内核桥（前端 model 与编辑视口共享一份文本，见 `edit/bridge.rs` 模块头）。
    doc: SharedDoc,
    lexer: Option<MonarchLexer>,
    theme: Theme,
    /// lexer 状态检查点：`(line, 栈)` = tokenize 完 `line`（1 起）之后的状态
    checkpoints: Vec<(usize, Vec<String>)>,
    /// 检查点失效水位：`>= dirty_from` 的检查点全部作废（编辑前向失效）
    dirty_from: usize,
    win: WindowScheduler,
    is_large: bool,
    /// 窗口 token 缓存：`win_tokens[i]` 对应 `win.start_line + i`（1 起）
    win_tokens: Vec<Vec<TokenSpan>>,
    window_dirty: bool,
    /// 光标（1 起行 + 1 起 char 列——与 RopeTxn/nav 同口径）
    caret: Pos,
    /// 选区锚点（None 或等于 caret = 坍缩无选区）
    anchor: Option<Pos>,
    find_conds: Vec<Condition>,
    /// A.31：正文字体族回退列表（设置 `fontFamily`/`cjkFontFamily` 驱动）。
    ///
    /// 放在 Surface 而非 `Viewport`：`Viewport` 是 `Copy` 且每帧现造，
    /// 族列表是 `Vec<String>`（设置变更时才变），放 Surface 上一次设定即可。
    family: Vec<String>,
    /// 光标闪烁相位（demo/截图恒 true；互动帧由调用方翻转）
    pub blink_on: bool,
}

impl EditorSurface {
    pub fn new(
        text: &str,
        lang_json: Option<&str>,
        theme: Theme,
        window_size: usize,
    ) -> Result<Self, String> {
        let doc: SharedDoc = Rc::new(RefCell::new(RopeTxn::new(text)));
        Self::new_with(doc, lang_json, theme, window_size)
    }

    /// 由既有共享 rope 构造（A.17：宿主先把 rope 登记给内核桥，再建 Surface ——
    /// 会话恢复 / 重新装载时复用同一份，杜绝「两份文本权威」分叉）
    pub fn new_with(
        doc: SharedDoc,
        lang_json: Option<&str>,
        theme: Theme,
        window_size: usize,
    ) -> Result<Self, String> {
        let total = doc.borrow().line_count();
        let lexer = match lang_json {
            Some(json) => Some(MonarchLexer::new(
                compile(json).map_err(|e| format!("{e:?}"))?,
            )),
            None => None,
        };
        let is_large = total > LARGE_THRESHOLD;
        let win = WindowScheduler::new(total, window_size.max(1));
        let mut s = Self {
            doc,
            lexer,
            theme,
            checkpoints: Vec::new(),
            dirty_from: usize::MAX,
            win,
            is_large,
            win_tokens: Vec::new(),
            window_dirty: true,
            caret: Pos { line: 1, col: 1 },
            anchor: None,
            find_conds: Vec::new(),
            family: Vec::new(),
            blink_on: true,
        };
        // 初始窗口物化（小文档 = 全文单窗）
        if s.is_large {
            s.tokenize_range(1, s.win.window_lines);
        } else if s.lexer.is_some() {
            s.ensure_tokenized(total);
        }
        Ok(s)
    }

    /// 大文件**窗口模式**构造（A.18）：`doc` 只装**当前窗口**文本，`total_lines`
    /// 是文件真实行数（窗口外不持有任何文本/token）。与老架构前端 `largeState`
    /// 同口径：窗口 = 500 行，换窗由 readLines 驱动。
    pub fn new_windowed(
        window_text: &str,
        total_lines: usize,
        start_line: usize,
        lang_json: Option<&str>,
        theme: Theme,
        window_size: usize,
    ) -> Result<Self, String> {
        let mut s = Self::new(window_text, lang_json, theme, window_size)?;
        s.is_large = true;
        s.win = WindowScheduler::new(total_lines.max(1), window_size.max(1));
        s.win.start_line = start_line.max(1);
        s.win.window_lines = window_text.lines().count().max(1);
        s.window_dirty = true;
        s.checkpoints.clear();
        s.dirty_from = usize::MAX;
        s.win_tokens.clear();
        let wl = s.win.window_lines;
        s.tokenize_range(1, wl);
        Ok(s)
    }

    /// 换窗（A.18）：把新窗口文本装进**同一份 rope**（前端绑定的 model 同步可见），
    /// 并更新窗口起点与文件总行数。返回是否发生了变化。
    pub fn set_window(&mut self, start_line: usize, total_lines: usize, text: &str) -> bool {
        {
            let d = self.doc.clone();
            let mut d = d.borrow_mut();
            let len = d.len_chars();
            if len > 0 {
                d.remove(0..len);
            }
            if !text.is_empty() {
                d.insert(0, text);
            }
        }
        let wl = self.doc.borrow().line_count().max(1);
        self.is_large = true;
        self.win.total_lines = total_lines.max(1);
        self.win.start_line = start_line.max(1);
        self.win.window_lines = wl;
        self.checkpoints.clear();
        self.dirty_from = usize::MAX;
        self.win_tokens.clear();
        self.window_dirty = true;
        self.caret = Pos { line: 1, col: 1 };
        self.anchor = None;
        self.tokenize_range(1, wl);
        true
    }

    /// 整体替换小文档 rope 文本（「以指定编码重读」fileReinterpret 落地）：**原地改写
    /// 同一份 shared rope**（A.17 前端 model 绑定的句柄不变，故前端 applyReopened 的
    /// `model.setValue` 写进的就是这份 rope），并重建窗口/令牌/undo 缓存。
    /// 仅小文档语义（is_large = false）；大文件窗口模式不走此路径（前端
    /// `encRules.canReinterpret` 已拒大文件/切片标签）。
    pub fn replace_all(&mut self, text: &str) {
        {
            let mut d = self.doc.borrow_mut();
            let len = d.len_chars();
            if len > 0 {
                d.remove(0..len);
            }
            if !text.is_empty() {
                d.insert(0, text);
            }
        }
        let total = self.doc.borrow().line_count().max(1);
        self.is_large = false;
        self.win = WindowScheduler::new(total, self.win.window_size.max(1));
        self.checkpoints.clear();
        self.dirty_from = usize::MAX;
        self.win_tokens.clear();
        self.window_dirty = true;
        self.caret = Pos { line: 1, col: 1 };
        self.anchor = None;
        if self.lexer.is_some() {
            self.ensure_tokenized(total);
        }
    }

    /// 文件真行数（大文件 = 窗口调度器口径；小文档 = rope 行数）
    pub fn total_lines(&self) -> usize {
        if self.is_large {
            self.win.total_lines
        } else {
            self.line_count()
        }
    }

    /// 窗口起点（1 起；小文档恒 1）
    pub fn window_start(&self) -> usize {
        self.win.start_line
    }

    pub fn line_count(&self) -> usize {
        self.doc.borrow().line_count()
    }

    /// 文档 rope 的共享句柄（A.17：宿主登记给内核桥 → 前端 model 与视口同一份文本）
    pub fn doc_handle(&self) -> SharedDoc {
        self.doc.clone()
    }
    pub fn caret(&self) -> Pos {
        self.caret
    }
    pub fn is_large(&self) -> bool {
        self.is_large
    }
    pub fn window_range(&self) -> (usize, usize) {
        (self.win.start_line, self.win.end_line())
    }

    /// 窗内 token 缓存行数（大文件 = 窗口行数；小文档 = 全文行数）
    pub fn token_cache_len(&self) -> usize {
        self.win_tokens.len()
    }

    /// 检查点数量（每 [`CHECKPOINT_EVERY`] 行一个；跳转重放的缓存规模指标）
    pub fn checkpoint_len(&self) -> usize {
        self.checkpoints.len()
    }

    /// 光标定位（anchor 清空 = 坍缩）
    pub fn set_caret(&mut self, pos: Pos) {
        let clamped = self.clamp_pos(pos);
        self.caret = clamped;
        self.anchor = None;
    }

    /// 选区（anchor/focus 任意方向）
    pub fn select(&mut self, anchor: Pos, focus: Pos) {
        self.anchor = Some(self.clamp_pos(anchor));
        self.caret = self.clamp_pos(focus);
    }

    /// 查找装饰条件（空 = 清除）
    pub fn set_find(&mut self, conds: Vec<Condition>) {
        self.find_conds = conds;
    }

    /// A.29 换肤：切换 token 色表与编辑区底色（三底座）。
    ///
    /// 只换配色，**不动**文本/光标/选区/undo 栈——所以已开标签切主题是
    /// 无损的（与全局主题切换同语义）。`window_dirty` 置真让
    /// 窗口调度器重算帧（否则大文件窗口标签会保留旧配色直到下次滚动）。
    /// A.31：设置正文字体族（`fontFamily` + `cjkFontFamily` 合成的回退列表）。
    /// 与 `set_theme` 同语义：只改呈现参数并标脏，不动文本/光标/undo 栈。
    pub fn set_font_family(&mut self, family: Vec<String>) {
        if self.family == family {
            return;
        }
        self.family = family;
        self.window_dirty = true;
    }

    /// 当前字体族（换肤/字体接线的判据；测试与诊断用）
    pub fn font_family(&self) -> &[String] {
        &self.family
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
        self.window_dirty = true;
    }

    /// 当前主题（只读；换肤接线与帧断言的权威判据）
    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    // —— App 骨架批次会话面（appshell 多标签驱动；交互语义与 GuiState 对齐）——

    /// 全文快照（保存/复制用）
    pub fn text(&self) -> String {
        self.doc.borrow().text()
    }

    /// 行文本（1 起；行号栏/命中折算/状态栏同源）
    pub fn line_str(&self, line: usize) -> String {
        self.doc.borrow().line_str(line)
    }

    /// 字符总数（caret 恢复钳位用）
    pub fn len_chars(&self) -> usize {
        self.doc.borrow().len_chars()
    }

    /// 文档 Pos → char 偏移（nav 联动）
    pub fn offset_of(&self, pos: Pos) -> usize {
        self.doc.borrow().offset_of(pos)
    }

    /// char 偏移 → 文档 Pos
    pub fn pos_of(&self, offset: usize) -> Pos {
        self.doc.borrow().pos_of(offset)
    }

    /// 撤销（K2 事务栈）；返回是否发生变更
    pub fn undo(&mut self) -> bool {
        let before = self.doc.borrow().text();
        self.doc.borrow_mut().undo();
        self.doc.borrow().text() != before
    }

    /// 重做
    pub fn redo(&mut self) -> bool {
        let before = self.doc.borrow().text();
        self.doc.borrow_mut().redo();
        self.doc.borrow().text() != before
    }

    /// 撤销/重做后按偏移恢复光标（内核 undo 不返回 caret——call 侧 snapshot）
    pub fn set_caret_offset(&mut self, offset: usize) {
        // 先算好再改 caret（RefCell 借用不能跨 &mut self 调用）
        let pos = {
            let d = self.doc.borrow();
            d.pos_of(offset.min(d.len_chars()))
        };
        self.set_caret(pos);
    }

    /// 插入文本并作废检查点（编辑路径唯一入口；insert_at_caret 已有，
    /// 这里补「显式脏标记」挂点供 appshell 置 dirty）
    pub fn insert_text(&mut self, text: &str) -> Pos {
        self.insert_at_caret(text)
    }

    /// 删除选区（无选区返回 false）；caret 落选区起点
    pub fn delete_selection(&mut self) -> bool {
        let Some((a, b)) = self.selection() else { return false };
        let (s, e) = nav::order_pos(a, b);
        let from = s.line;
        self.doc.borrow_mut().delete_range(s, e);
        self.caret = s;
        self.anchor = None;
        self.invalidate_lines(from);
        true
    }

    /// 删除选区或退格（编辑器语义：有选区删选区，否则删前一字符）
    pub fn delete_backward_at_caret(&mut self) -> bool {
        if self.delete_selection() {
            return true;
        }
        let (c, hit) = self.doc.borrow_mut().delete_backward(self.caret);
        if !hit {
            return false;
        }
        let from = c.line;
        self.caret = c;
        self.anchor = None;
        self.invalidate_lines(from);
        true
    }

    /// 锚点（无选区语义 = caret；Shift 扩选起点）
    pub fn anchor_pos(&self) -> Pos {
        self.anchor.unwrap_or(self.caret)
    }

    /// 键盘导航（nav 消费内核文档；extend = Shift 扩选，锚点持久语义与窗口 demo 对齐）
    pub fn move_caret_nav(&mut self, mv: Nav, extend: bool) {
        let cur = self.caret;
        let next = {
            let d = self.doc.borrow();
            nav::move_caret(&*d, cur, mv)
        };
        if extend {
            self.select(self.anchor.unwrap_or(cur), next);
        } else {
            self.set_caret(next);
        }
    }

    /// 当前选区（Some((start, end)) 有序；无选区 None）
    pub fn selection(&self) -> Option<(Pos, Pos)> {
        let a = self.anchor?;
        if a == self.caret { None } else { Some(nav::order_pos(a, self.caret)) }
    }

    /// 选区文本（复制/剪切用；无选区 = 空串）
    pub fn selection_text(&self) -> String {
        let Some((s, e)) = self.selection() else { return String::new() };
        let t = self.doc.borrow().text();
        let b0 = self.doc.borrow().offset_of(s);
        let b1 = self.doc.borrow().offset_of(e);
        t[b0..b1].to_string()
    }

    /// 选区替换为文本（粘贴/剪切语义；无选区等价插入）
    pub fn replace_selection(&mut self, text: &str) -> Pos {
        let _ = self.delete_selection();
        self.insert_at_caret(text)
    }

    /// 命中即滚跟基准：caret 行号（状态栏）
    pub fn caret_line(&self) -> usize {
        self.caret.line
    }

    pub fn caret_col(&self) -> usize {
        self.caret.col
    }

    /// 光标行文本（IME 锚定）
    pub fn caret_line_text(&self) -> String {
        self.doc.borrow().line_str(self.caret.line)
    }

    fn clamp_pos(&self, p: Pos) -> Pos {
        let line = p.line.clamp(1, self.doc.borrow().line_count().max(1));
        let col_max = self.doc.borrow().line_str(line).chars().count() + 1;
        Pos {
            line,
            col: p.col.clamp(1, col_max),
        }
    }

    /// 编辑（K2 事务插入）：光标处插入文本，tokenizer 前向失效
    pub fn insert_at_caret(&mut self, text: &str) -> Pos {
        let from = self.caret.line;
        self.caret = self.doc.borrow_mut().insert_text_at(self.caret, text);
        self.invalidate_lines(from);
        self.caret
    }

    /// `from`（1 起）起检查点作废 + 窗内 token 缓存失效
    fn invalidate_lines(&mut self, from: usize) {
        // 编辑行的栈快照本身也作废（该行内容变了 → 其后栈可能不同）
        let cut = from.saturating_sub(1).max(1);
        self.dirty_from = self.dirty_from.min(cut);
        let cut = self.dirty_from;
        self.checkpoints.retain(|(line, _)| *line < cut);
        self.window_dirty = true;
    }

    /// 定位到指定行（查找跳转路径）：大文件走 load_centered（K5），小文档只动光标
    pub fn reveal_line(&mut self, line: usize) {
        if self.is_large {
            if let WindowAction::ReadLines { start, count } = self.win.load_centered(line) {
                self.tokenize_range(start, count);
                // 同步物化路径：回包即刻到达
                self.settle_read(start, count);
            }
        }
    }

    /// readLines 回包落地（同步路径）：处理合并队列一层
    fn settle_read(&mut self, start: usize, count: usize) {
        if let WindowAction::ReadLines {
            start: s2,
            count: c2,
        } = self.win.handle_lines_read(start, count)
        {
            self.tokenize_range(s2, c2);
            let _ = self.win.handle_lines_read(s2, c2);
        }
    }

    /// 窗口/滚动同步：大文件按可视区驱动 K5 换窗；
    /// 返回（首可见行 0 起, 末可见行 0 起, 首行像素分数偏移）
    fn sync_window(&mut self, vp: Viewport, scroll_y: f32) -> (usize, usize, f32) {
        let total = self.doc.borrow().line_count();
        self.win.update_total_lines(total);
        let visible = vp.visible_lines();
        let first_raw = (scroll_y / vp.line_h) as usize;
        let first0 = first_raw.min(total.saturating_sub(1));
        let frac = scroll_y - first_raw as f32 * vp.line_h;
        let last0 = (first0 + visible).min(total.saturating_sub(1));

        if self.is_large {
            // 滚动换窗：可视区完全落在窗口外（深跳/程序式滚动）→ 一次 load_centered
            // 直达（等价前端 loadLargeWindow 跳转路径，避免 ensure_visible 逐次轻推）；
            // 仍在窗口内则走守卫式 ensure_visible（滚动驱动，25% 阈值）。
            let outside = !self.win.contains_line(first0 + 1)
                || !self.win.contains_line(last0 + 1);
            let action = if outside {
                self.win.load_centered((first0 + last0) / 2 + 1)
            } else {
                self.win.ensure_visible(first0 + 1, last0 + 1)
            };
            if let WindowAction::ReadLines { start, count } = action {
                self.tokenize_range(start, count);
                self.settle_read(start, count);
            }
            if self.window_dirty || self.win_tokens.len() != self.win.window_lines {
                self.tokenize_range(self.win.start_line, self.win.window_lines);
            }
        } else if self.lexer.is_some() && self.window_dirty {
            self.ensure_tokenized(total);
        }
        (first0, last0, frac)
    }

    /// 小文档：全文单窗 tokenize（检查点随推随记）
    fn ensure_tokenized(&mut self, total: usize) {
        self.tokenize_range(1, total);
        self.window_dirty = false;
    }

    /// tokenize `[start, start+count)`（1 起），写入窗内缓存。
    /// lexer 入场状态 = `start-1` 行末栈——优先最近检查点重放补齐，
    /// 无检查点则从行 1 全量推（一次性成本，检查点链建立后跳转 O(1) 重放）。
    fn tokenize_range(&mut self, start: usize, count: usize) {
        let Some(lexer) = self.lexer.as_mut() else {
            self.win_tokens.clear();
            self.window_dirty = false;
            return;
        };
        let end = start + count;
        // 已缓存且未脏：同范围直接复用
        if !self.window_dirty
            && self.win_tokens.len() == count
            && self.win.start_line == start
        {
            return;
        }

        // 找 start-1 行末状态的最近检查点
        let mut from = start;
        let mut entry: Option<(usize, Vec<String>)> = self
            .checkpoints
            .iter()
            .rev()
            .find(|(line, _)| *line < start && *line < self.dirty_from)
            .cloned();
        if let Some((line, _)) = entry.as_ref() {
            from = line + 1;
        } else if start > 1 {
            entry = None;
            from = 1;
        }
        // 冷跳重放（未访问区首次进入）：从最近检查点重放到目标行，成本与距离线性，
        // 但**保持正确性**——lexer 状态是路径相关的，截断重放会得到错误的高亮。
        // 一次冷跳后检查点链覆盖 [1, target]，此后任意跳转都 ≤ CHECKPOINT_EVERY
        // 行重放（O(1) 有界）。20 万行首次冷跳在线性引擎后约 1s（bench-m5 实测）。
        match entry {
            Some((_, stack)) => lexer.restore_state(&stack),
            None => lexer.reset(),
        }

        // 重放段（from..start）补检查点；正式段（start..end）出 token
        let mut spans: Vec<Vec<TokenSpan>> = Vec::with_capacity(count);
        for line in from..end {
            let text = self.doc.borrow().line_str(line);
            let toks = lexer.tokenize_line(&text);
            if line % CHECKPOINT_EVERY == 0 {
                let stack = lexer.state_stack().to_vec();
                // 同行检查点覆盖（重放产生的应一致；以最新为准）
                match self.checkpoints.iter_mut().find(|(l, _)| *l == line) {
                    Some(e) => e.1 = stack,
                    None => self.checkpoints.push((line, stack)),
                }
            }
            if line >= start {
                spans.push(toks);
            }
        }
        self.checkpoints.sort_by_key(|(l, _)| *l);
        self.win_tokens = spans;
        if start == self.win.start_line || !self.is_large {
            self.window_dirty = false;
        }
    }

    /// 一行的高亮 span 序列（相邻同色合并；无 lexer = 空）
    fn spans_of(&self, line1: usize, base: [f32; 4]) -> Vec<(usize, [f32; 4])> {
        if self.lexer.is_none() {
            return Vec::new();
        }
        let idx = if self.is_large {
            line1.checked_sub(self.win.start_line)
        } else {
            line1.checked_sub(1)
        };
        let Some(toks) = idx.and_then(|i| self.win_tokens.get(i)) else {
            return Vec::new();
        };
        let mut out: Vec<(usize, [f32; 4])> = Vec::with_capacity(toks.len());
        for t in toks {
            let c = self.theme.token_color(&t.token_type);
            match out.last_mut() {
                Some((_, last)) if *last == c => {}
                _ => out.push((t.start, c)),
            }
        }
        // span(0, 底色) 冗余（colorize 默认即底色）——剔除
        if out.first().is_some_and(|(s, c)| *s == 0 && *c == base) {
            out.remove(0);
        }
        out
    }

    /// 组装一帧
    pub fn plan_frame(&mut self, font: &mut FontSystem, vp: Viewport, scroll_y: f32) -> FramePlan {
        let total = self.doc.borrow().line_count();
        let content_h = total as f32 * vp.line_h + 2.0 * vp.pad;
        let scroll_y = view::clamp_scroll(scroll_y, vp.height, content_h);
        let (first0, last0, frac) = self.sync_window(vp, scroll_y);

        // A.31：行号栏/正文测量必须与绘制同族（`self.family` 同时传给
        // gutter_width / caret_x 与 LineOwned），否则换字体后选区与文字错位。
        let gutter_w =
            view::gutter_width_family(font, total + 1, vp.font_size, vp.pad, &self.family);
        let text_x = gutter_w + vp.pad;
        let base = self.theme.text;

        // 行 y（视口坐标）
        let line_y = |line0: usize| vp.pad + (line0.saturating_sub(first0)) as f32 * vp.line_h - frac;

        // 正文 + 行号
        let mut lines = Vec::with_capacity(last0 - first0 + 1);
        let mut gutter = Vec::with_capacity(last0 - first0 + 1);
        let digits = "0".repeat(total.to_string().len().max(1));
        let digits_w = view::caret_x_family(
            font,
            &digits,
            digits.len(),
            0.0,
            vp.font_size,
            vp.font_size * 1.4,
            &self.family,
        );
        let gutter_text_x = gutter_w - vp.pad - digits_w;
        for line0 in first0..=last0 {
            let line1 = line0 + 1;
            let text = self.doc.borrow().line_str(line1);
            let y = line_y(line0);
            let spans = self.spans_of(line1, base);
            lines.push(LineOwned {
                text,
                origin: [text_x, y],
                color: base,
                spans,
                font_size: vp.font_size,
                line_height: vp.line_h,
                family: self.family.clone(),
            });
            gutter.push(LineOwned {
                text: line1.to_string(),
                origin: [gutter_text_x, y],
                color: if line1 == self.caret.line {
                    self.theme.gutter_fg_active
                } else {
                    self.theme.gutter_fg
                },
                spans: Vec::new(),
                font_size: vp.font_size,
                line_height: vp.line_h,
                // 行号栏与正文同族：`gutter_width_family` / `caret_x_family`
                // 已按同一份 `self.family` 测量，绘制侧不再有族不一致。
                family: self.family.clone(),
            });
        }

        // 背景层
        let mut bg = Vec::with_capacity(16);
        bg.push(QuadInstance::solid(0.0, 0.0, gutter_w, vp.height, self.theme.gutter_bg));

        // 当前行高亮
        if self.caret.line >= first0 + 1 && self.caret.line <= last0 + 1 {
            let y = line_y(self.caret.line - 1);
            bg.push(QuadInstance::solid(
                gutter_w,
                y,
                vp.width - gutter_w,
                vp.line_h,
                self.theme.current_line,
            ));
        }

        // 选区
        if let Some(anchor) = self.anchor {
            if (anchor.line, anchor.col) != (self.caret.line, self.caret.col) {
                let (s, e) = if (anchor.line, anchor.col) <= (self.caret.line, self.caret.col) {
                    (anchor, self.caret)
                } else {
                    (self.caret, anchor)
                };
                let lo = (first0 + 1).max(s.line);
                let hi = (last0 + 1).min(e.line);
                for line1 in lo..=hi {
                    let text = self.doc.borrow().line_str(line1);
                    let col_start = if line1 == s.line {
                        s.col
                    } else {
                        1
                    };
                    let col_end = if line1 == e.line {
                        e.col
                    } else {
                        text.chars().count() + 1
                    };
                    let b0 = nav::byte_of_col(&text, col_start.min(text.chars().count() + 1));
                    let b1 = nav::byte_of_col(&text, col_end.min(text.chars().count() + 1));
                    let x0 = view::caret_x_family(
                        font, &text, b0, text_x, vp.font_size, vp.line_h, &self.family,
                    );
                    let x1 = view::caret_x_family(
                        font, &text, b1, text_x, vp.font_size, vp.line_h, &self.family,
                    );
                    if x1 > x0 {
                        bg.push(QuadInstance::solid(
                            x0,
                            line_y(line1 - 1),
                            x1 - x0,
                            vp.line_h,
                            self.theme.selection,
                        ));
                    }
                }
            }
        }

        // 查找命中装饰
        if !self.find_conds.is_empty() {
            for line0 in first0..=last0 {
                let line1 = line0 + 1;
                let text = self.doc.borrow().line_str(line1);
                if !find::line_matches(&self.find_conds, &text) {
                    continue;
                }
                for hs in find::line_hits(&self.find_conds, &text) {
                    let b0 = nav::byte_of_col(&text, hs.start + 1);
                    let b1 = nav::byte_of_col(&text, hs.start + hs.len + 1);
                    let x0 = view::caret_x_family(
                        font, &text, b0, text_x, vp.font_size, vp.line_h, &self.family,
                    );
                    let x1 = view::caret_x_family(
                        font, &text, b1, text_x, vp.font_size, vp.line_h, &self.family,
                    );
                    bg.push(QuadInstance::solid(
                        x0,
                        line_y(line0),
                        (x1 - x0).max(2.0 * vp.scale()),
                        vp.line_h,
                        self.theme.find_hit,
                    ));
                }
            }
        }

        // 光标竖条
        if self.blink_on
            && self
                .anchor
                .is_none_or(|a| (a.line, a.col) == (self.caret.line, self.caret.col))
            && self.caret.line >= first0 + 1
            && self.caret.line <= last0 + 1
        {
            let text = self.doc.borrow().line_str(self.caret.line);
            let b = nav::byte_of_col(&text, self.caret.col);
            let x = view::caret_x_family(
                font,
                &text,
                b,
                text_x,
                vp.font_size,
                vp.line_h,
                &self.family,
            );
            bg.push(QuadInstance::solid(
                x,
                line_y(self.caret.line - 1),
                2.0 * vp.scale(),
                vp.line_h,
                self.theme.caret,
            ));
        }

        // 滚动条
        if let Some(g) = view::scrollbar(
            vp.width - view::SCROLLBAR_W * vp.scale(),
            0.0,
            vp.height,
            content_h,
            vp.height,
            scroll_y,
        ) {
            bg.push(QuadInstance::solid(
                g.track_x, g.track_y, view::SCROLLBAR_W * vp.scale(), g.track_h, self.theme.track,
            ));
            bg.push(QuadInstance::solid(
                g.track_x,
                g.thumb_y,
                view::SCROLLBAR_W * vp.scale(),
                g.thumb_h,
                self.theme.thumb,
            ));
        }

        FramePlan {
            lines,
            gutter,
            bg,
            first_line: first0 + 1,
            total_lines: total,
        }
    }
}

/// 帧计划 → 场景（唯一碰 wgpu 的点）
pub fn apply_plan(
    scene: &mut Scene,
    queue: &wgpu::Queue,
    font: &mut FontSystem,
    swash: &mut cosmic_text::SwashCache,
    atlas: &mut GlyphAtlas,
    plan: &FramePlan,
) {
    let mut specs: Vec<LineSpec> = Vec::with_capacity(plan.lines.len() + plan.gutter.len());
    for l in plan.lines.iter().chain(plan.gutter.iter()) {
        specs.push(LineSpec {
            text: &l.text,
            origin: l.origin,
            color: l.color,
            spans: &l.spans,
            font_size: l.font_size,
            line_height: l.line_height,
            weight: cosmic_text::Weight::NORMAL,
            family: &l.family,
            shaped: None,
        });
    }
    scene.set_lines(queue, font, swash, atlas, &specs);
    scene.set_background(&plan.bg);
    scene.scroll = [0.0, 0.0];
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUST_MONARCH: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/ui/public/plugins/crabpad-lang-rust/lang/rust.monarch.json"
    ));

    fn vp() -> Viewport {
        Viewport {
            width: 800.0,
            height: 600.0,
            font_size: 24.0,
            line_h: 34.0,
            pad: 8.0,
        }
    }

    fn font() -> FontSystem {
        FontSystem::new()
    }

    fn surface(text: &str) -> EditorSurface {
        EditorSurface::new(text, Some(RUST_MONARCH), Theme::dark(), LARGE_WINDOW)
            .expect("rust monarch compiles")
    }

    /// 指定行（1 起）的 span 序列
    fn spans_line(plan: &FramePlan, line1: usize) -> &[(usize, [f32; 4])] {
        let idx = line1 - plan.first_line;
        &plan.lines[idx].spans
    }

    fn bg_with_color<'p>(plan: &'p FramePlan, color: [f32; 4]) -> Vec<&'p QuadInstance> {
        plan.bg.iter().filter(|q| q.color == color).collect()
    }

    #[test]
    fn rust_tokens_map_to_theme_colors() {
        let mut s = surface("fn main() {}\n// 注释行\nlet x = 42;\n");
        let mut font = font();
        let theme = Theme::dark();
        let plan = s.plan_frame(&mut font, vp(), 0.0);
        assert_eq!(plan.lines.len(), 4, "3 行内容 + 尾空行");
        // 第 1 行 `fn` 关键字色
        let kw = theme.token_color("keyword.rust");
        assert!(
            spans_line(&plan, 1).contains(&(0, kw)),
            "fn 应着 keyword 色：{:?}",
            spans_line(&plan, 1)
        );
        // 第 2 行整行注释色
        let cmt = theme.token_color("comment.rust");
        assert!(
            spans_line(&plan, 2).contains(&(0, cmt)),
            "注释行应着 comment 色：{:?}",
            spans_line(&plan, 2)
        );
        // 行号与正文同数
        assert_eq!(plan.gutter.len(), plan.lines.len());
        assert_eq!(plan.gutter[0].text, "1");
    }

    #[test]
    fn block_comment_state_survives_large_jump() {
        // 3000 行：1000..2000 在块注释内（1000 行 `/*`，2000 行 `*/`）
        let mut lines: Vec<String> = (1..=3000).map(|i| format!("let v{i} = {i};")).collect();
        lines[999] = "/* 块注释开始".to_string();
        for l in lines.iter_mut().take(1999).skip(1000) {
            *l = "注释内的 let x = 1;".to_string();
        }
        lines[1999] = "*/ 结束".to_string();
        let mut s = surface(&lines.join("\n"));
        assert!(s.is_large(), "3000 行应走大文件路径");
        // 跳到注释内部 1500 行：先定位窗口，再以此行真实 scroll 采样
        s.reveal_line(1500);
        let (ws, we) = s.window_range();
        let mut font = font();
        let v = vp();
        // 1500 行视口顶（scroll 会按内容高度钳位；1500 远未到底部，无钳位）
        let scroll = (1500.0 - 1.0) * v.line_h;
        let plan = s.plan_frame(&mut font, v, scroll);
        // 注释内部行（窗口内连续注释区，避开第一行/最后一行边界）：
        // 该探针行必须在窗口内且所有 span 皆为注释色（跳窗从检查点重放建立正确状态）
        let cmt = Theme::dark().token_color("comment.rust");
        let probe = 1500usize;
        assert!(probe >= ws && probe <= we, "探针行应在窗口 {ws}..{we} 内");
        let idx = probe - plan.first_line;
        let spans = &plan.lines[idx].spans;
        assert!(
            spans.contains(&(0, cmt)),
            "跳窗后行 {probe} 注释态必须正确（重放自检查点）：{spans:?}"
        );
        assert_eq!(s.win_tokens.len(), LARGE_WINDOW, "token 缓存以窗为界");
        // 窗口边界外的行不得持有 token 缓存
        assert_eq!(s.win_tokens.len(), LARGE_WINDOW);
    }

    #[test]
    fn edit_invalidates_forward_checkpoints() {
        let mut s = surface("let a = 1;\nlet b = 2;\nlet c = 3;\n");
        let mut font = font();
        let v = vp();
        let _ = s.plan_frame(&mut font, v, 0.0);
        // 在行 1 头部插入未闭合块注释 → 后续全变注释色
        s.set_caret(Pos { line: 1, col: 1 });
        s.insert_at_caret("/* ");
        let plan = s.plan_frame(&mut font, v, 0.0);
        let cmt = Theme::dark().token_color("comment.rust");
        let idx = 3 - plan.first_line; // 原第 3 行（编辑后仍是第 3 行）
        assert!(
            plan.lines[idx].spans.contains(&(0, cmt)),
            "编辑后第 3 行应被注释吞掉：{:?}",
            plan.lines[idx].spans
        );
    }

    #[test]
    fn find_selection_caret_quads() {
        let mut s = surface("hello TODO world\nfn main() {}\nTODO again\n");
        let mut font = font();
        let v = vp();
        s.set_find(vec![Condition {
            connector: None,
            rule: find::Rule::Contains,
            text: "TODO".to_string(),
            case_sensitive: false,
        }]);
        let plan = s.plan_frame(&mut font, v, 0.0);
        let hits = bg_with_color(&plan, Theme::dark().find_hit);
        assert_eq!(hits.len(), 2, "两处 TODO 各一个命中矩形");
        assert!(hits[0].rect[2] > 0.0 && (hits[0].rect[3] - v.line_h).abs() < 1e-3);
        // 命中 y = 行 1 / 行 3
        assert!((hits[1].rect[1] - (v.pad + 2.0 * v.line_h)).abs() < 1e-3, "第二命中在第 3 行");

        // 光标（无选区）
        let caret_q = bg_with_color(&plan, Theme::dark().caret);
        assert_eq!(caret_q.len(), 1);

        // 选区覆盖 find 命中后仍在（bg 顺序：命中在下、选区在上）
        s.select(Pos { line: 1, col: 1 }, Pos { line: 3, col: 5 });
        let plan2 = s.plan_frame(&mut font, v, 0.0);
        let sel = bg_with_color(&plan2, Theme::dark().selection);
        assert_eq!(sel.len(), 3, "三行选区各一矩形");
        assert!(
            bg_with_color(&plan2, Theme::dark().caret).is_empty(),
            "有选区时光标竖条不画"
        );
    }

    #[test]
    fn large_doc_scroll_moves_window_tokens_bounded() {
        let text: String = (1..=10000)
            .map(|i| format!("let v{i} = {i}; // 尾注释\n"))
            .collect();
        let mut s = surface(&text);
        let mut font = font();
        let v = vp();
        // 初始窗 = 文件头
        assert_eq!(s.window_range().0, 1);
        // 滚到 8000 行：触发换窗（守卫区在窗口底 25% 内）
        let plan = s.plan_frame(&mut font, v, 8000.0 * v.line_h);
        let (ws, we) = s.window_range();
        assert!(ws > 1, "深滚动应换窗（window start={ws}）");
        assert!(plan.first_line >= ws && plan.first_line <= we);
        assert_eq!(s.win_tokens.len(), LARGE_WINDOW, "token 缓存以窗为界");
        // 尾注释仍着色（窗口内连续 tokenize，状态正确）
        let cmt = Theme::dark().token_color("comment.rust");
        assert!(
            plan.lines[0].spans.iter().any(|(_, c)| *c == cmt),
            "窗口内尾注释应着色：{:?}",
            plan.lines[0].spans
        );
        // 滚动条出现（内容溢出）
        assert!(plan.bg.iter().any(|q| q.color == Theme::dark().thumb));
    }

    #[test]
    fn no_lang_plain_text_zero_spans() {
        let mut s = EditorSurface::new("hello\nworld\n", None, Theme::dark(), LARGE_WINDOW)
            .expect("no lang");
        let mut font = font();
        let plan = s.plan_frame(&mut font, vp(), 0.0);
        assert!(plan.lines.iter().all(|l| l.spans.is_empty()));
    }

    // ---- A.18 大文件窗口模式构造与换窗（与前端 largeState 同口径）----

    #[test]
    fn windowed_surface_loads_window_and_updates_total() {
        // 构造一个“窗口”：3 行内容，宣称文件总行 12345
        let win = "w1\nw2\nw3";
        let mut s = EditorSurface::new_windowed(win, 12345, 10, None, Theme::dark(), LARGE_WINDOW)
            .expect("windowed");
        assert!(s.is_large());
        assert_eq!(s.total_lines(), 12345);
        assert_eq!(s.window_start(), 10);
        assert_eq!(s.line_count(), 3);
        // rope 内容即窗口
        assert_eq!(s.text(), "w1\nw2\nw3");

        // 换窗：替换 rope 内容 + 更新窗口元数据
        let win2 = "x1\nx2";
        let changed = s.set_window(42, 99999, win2);
        assert!(changed);
        assert_eq!(s.window_start(), 42);
        assert_eq!(s.total_lines(), 99999);
        assert_eq!(s.line_count(), 2);
        assert_eq!(s.text(), "x1\nx2");
    }

    #[test]
    fn windowed_then_small_toggle_keeps_is_large_until_explicit() {
        // new_windowed 显式置 is_large；后续 set_window 也保持
        let mut s = EditorSurface::new_windowed("a\nb", 100, 1, None, Theme::dark(), LARGE_WINDOW).unwrap();
        assert!(s.is_large());
        s.set_window(1, 100, "c");
        assert!(s.is_large());
    }

    #[test]
    fn replace_all_rewrites_same_rope_and_drops_large_flag() {
        // 小文档 = 初始就非大文件；doc 句柄不变（单绳绑定保真）
        let mut s = EditorSurface::new("旧内容", None, Theme::dark(), LARGE_WINDOW).unwrap();
        let handle = s.doc_handle();
        s.replace_all("新内容\n两行");
        assert_eq!(s.text(), "新内容\n两行");
        assert!(!s.is_large());
        assert_eq!(s.line_count(), 2);
        assert!(Rc::ptr_eq(&handle, &s.doc_handle()), "句柄必须同一份（前端 model 仍绑它）");
    }

    #[test]
    fn replace_all_drops_large_to_small() {
        // 大文件窗口态 → replace_all 显式落地为小文档全量
        let mut s = EditorSurface::new_windowed("w", 9999, 1, None, Theme::dark(), LARGE_WINDOW).unwrap();
        assert!(s.is_large());
        s.replace_all("全文\n两行");
        assert!(!s.is_large());
        assert_eq!(s.total_lines(), 2, "小文档 total = rope 行数");
        assert_eq!(s.window_start(), 1);
        assert_eq!(s.text(), "全文\n两行");
    }
}

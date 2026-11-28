//! 编辑内核与渲染对接：共享 rope、Monarch 检查点、大文件窗口和帧计划。
//! 业务内核归 crabpad-editor，通用绘制归 crabpad-runtime；宿主组合两者。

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

pub const CHECKPOINT_EVERY: usize = 256;
pub const LARGE_WINDOW: usize = 500;
pub const LARGE_THRESHOLD: usize = 2000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub width: f32,
    pub height: f32,
    pub font_size: f32,
    pub line_h: f32,
    pub pad: f32,
}

impl Viewport {
    pub fn visible_lines(&self) -> usize {
        (((self.height - 2.0 * self.pad) / self.line_h).floor() as usize).max(1)
    }
    pub fn scale(&self) -> f32 {
        self.line_h / 34.0
    }
}

#[derive(Clone, Debug)]
pub struct LineOwned {
    pub text: String,
    pub origin: [f32; 2],
    pub color: [f32; 4],
    pub spans: Vec<(usize, [f32; 4])>,
    pub font_size: f32,
    pub line_height: f32,
    pub family: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct FramePlan {
    pub lines: Vec<LineOwned>,
    pub gutter: Vec<LineOwned>,
    pub bg: Vec<QuadInstance>,
    pub first_line: usize,
    pub total_lines: usize,
}

pub struct EditorSurface {
    /// 与前端内核桥绑定同一份 rope。
    doc: SharedDoc,
    lexer: Option<MonarchLexer>,
    theme: Theme,
    checkpoints: Vec<(usize, Vec<String>)>,
    dirty_from: usize,
    win: WindowScheduler,
    is_large: bool,
    win_tokens: Vec<Vec<TokenSpan>>,
    window_dirty: bool,
    native_revision: u32,
    caret: Pos,
    anchor: Option<Pos>,
    find_conds: Vec<Condition>,
    family: Vec<String>,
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
            native_revision: 0,
            caret: Pos { line: 1, col: 1 },
            anchor: None,
            find_conds: Vec::new(),
            family: Vec::new(),
            blink_on: true,
        };
        if s.is_large {
            s.tokenize_range(1, s.win.window_lines);
        } else if s.lexer.is_some() {
            s.ensure_tokenized(total);
        }
        Ok(s)
    }

    pub fn new_windowed(
        window_text: &str,
        total_lines: usize,
        start_line: usize,
        lang_json: Option<&str>,
        theme: Theme,
        window_size: usize,
    ) -> Result<Self, String> {
        let doc = Rc::new(RefCell::new(RopeTxn::new(window_text)));
        Self::new_windowed_with_doc(doc, window_text, total_lines, start_line, lang_json, theme, window_size)
    }

    /// 转换已有标签到窗口模式时保留前端模型绑定的共享 rope。
    pub fn new_windowed_with_doc(
        doc: SharedDoc,
        window_text: &str,
        total_lines: usize,
        start_line: usize,
        lang_json: Option<&str>,
        theme: Theme,
        window_size: usize,
    ) -> Result<Self, String> {
        {
            let mut document = doc.borrow_mut();
            let len = document.len_chars();
            if len > 0 { document.remove(0..len); }
            if !window_text.is_empty() { document.insert(0, window_text); }
        }
        let mut s = Self::new_with(doc, lang_json, theme, window_size)?;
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

    /// 换窗原地改写共享 rope，内核桥句柄保持不变。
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

    pub fn total_lines(&self) -> usize {
        if self.is_large {
            self.win.total_lines
        } else {
            self.line_count()
        }
    }

    pub fn window_start(&self) -> usize {
        self.win.start_line
    }

    pub fn line_count(&self) -> usize {
        self.doc.borrow().line_count()
    }

    pub fn doc_handle(&self) -> SharedDoc {
        self.doc.clone()
    }
    pub fn native_revision(&self) -> u32 {
        self.native_revision
    }
    fn note_native_edit(&mut self) {
        self.native_revision = self.native_revision.saturating_add(1);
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

    pub fn token_cache_len(&self) -> usize {
        self.win_tokens.len()
    }

    pub fn checkpoint_len(&self) -> usize {
        self.checkpoints.len()
    }

    pub fn set_caret(&mut self, pos: Pos) {
        let clamped = self.clamp_pos(pos);
        self.caret = clamped;
        self.anchor = None;
    }

    pub fn select(&mut self, anchor: Pos, focus: Pos) {
        self.anchor = Some(self.clamp_pos(anchor));
        self.caret = self.clamp_pos(focus);
    }

    pub fn set_find(&mut self, conds: Vec<Condition>) {
        self.find_conds = conds;
    }

    pub fn set_font_family(&mut self, family: Vec<String>) {
        if self.family == family {
            return;
        }
        self.family = family;
        self.window_dirty = true;
    }

    pub fn font_family(&self) -> &[String] {
        &self.family
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
        self.window_dirty = true;
    }

    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    pub fn text(&self) -> String {
        self.doc.borrow().text()
    }

    pub fn line_str(&self, line: usize) -> String {
        self.doc.borrow().line_str(line)
    }

    pub fn len_chars(&self) -> usize {
        self.doc.borrow().len_chars()
    }

    pub fn offset_of(&self, pos: Pos) -> usize {
        self.doc.borrow().offset_of(pos)
    }

    pub fn pos_of(&self, offset: usize) -> Pos {
        self.doc.borrow().pos_of(offset)
    }

    pub fn undo(&mut self) -> bool {
        let before = self.doc.borrow().text();
        self.doc.borrow_mut().undo();
        let changed = self.doc.borrow().text() != before;
        if changed {
            self.note_native_edit();
            self.invalidate_lines(1);
        }
        changed
    }

    pub fn redo(&mut self) -> bool {
        let before = self.doc.borrow().text();
        self.doc.borrow_mut().redo();
        let changed = self.doc.borrow().text() != before;
        if changed {
            self.note_native_edit();
            self.invalidate_lines(1);
        }
        changed
    }

    pub fn set_caret_offset(&mut self, offset: usize) {
        let pos = {
            let d = self.doc.borrow();
            d.pos_of(offset.min(d.len_chars()))
        };
        self.set_caret(pos);
    }

    pub fn insert_text(&mut self, text: &str) -> Pos {
        self.insert_at_caret(text)
    }

    pub fn delete_selection(&mut self) -> bool {
        let Some((a, b)) = self.selection() else { return false };
        let (s, e) = nav::order_pos(a, b);
        let from = s.line;
        self.doc.borrow_mut().delete_range(s, e);
        self.note_native_edit();
        self.caret = s;
        self.anchor = None;
        self.invalidate_lines(from);
        true
    }

    pub fn delete_backward_at_caret(&mut self) -> bool {
        if self.delete_selection() {
            return true;
        }
        let (c, hit) = self.doc.borrow_mut().delete_backward(self.caret);
        if !hit {
            return false;
        }
        let from = c.line;
        self.note_native_edit();
        self.caret = c;
        self.anchor = None;
        self.invalidate_lines(from);
        true
    }

    pub fn anchor_pos(&self) -> Pos {
        self.anchor.unwrap_or(self.caret)
    }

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

    pub fn selection(&self) -> Option<(Pos, Pos)> {
        let a = self.anchor?;
        if a == self.caret { None } else { Some(nav::order_pos(a, self.caret)) }
    }

    pub fn selection_text(&self) -> String {
        let Some((s, e)) = self.selection() else { return String::new() };
        let d = self.doc.borrow();
        let start = d.offset_of(s);
        let end = d.offset_of(e);
        d.text().chars().skip(start).take(end - start).collect()
    }

    pub fn replace_selection(&mut self, text: &str) -> Pos {
        let _ = self.delete_selection();
        self.insert_at_caret(text)
    }

    pub fn caret_line(&self) -> usize {
        self.caret.line
    }

    pub fn caret_col(&self) -> usize {
        self.caret.col
    }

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

    pub fn insert_at_caret(&mut self, text: &str) -> Pos {
        let from = self.caret.line;
        self.caret = self.doc.borrow_mut().insert_text_at(self.caret, text);
        if !text.is_empty() {
            self.note_native_edit();
        }
        self.invalidate_lines(from);
        self.caret
    }

    fn invalidate_lines(&mut self, from: usize) {
        let cut = from.saturating_sub(1).max(1);
        self.dirty_from = self.dirty_from.min(cut);
        let cut = self.dirty_from;
        self.checkpoints.retain(|(line, _)| *line < cut);
        self.window_dirty = true;
    }

    pub fn reveal_line(&mut self, line: usize) {
        if self.is_large {
            if let WindowAction::ReadLines { start, count } = self.win.load_centered(line) {
                self.tokenize_range(start, count);
                self.settle_read(start, count);
            }
        }
    }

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

    fn sync_window(&mut self, vp: Viewport, scroll_y: f32) -> (usize, usize, f32) {
        let total = self.doc.borrow().line_count();
        self.win.update_total_lines(total);
        let visible = vp.visible_lines();
        let first_raw = (scroll_y / vp.line_h) as usize;
        let first0 = first_raw.min(total.saturating_sub(1));
        let frac = scroll_y - first_raw as f32 * vp.line_h;
        let last0 = (first0 + visible).min(total.saturating_sub(1));

        if self.is_large {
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

    fn ensure_tokenized(&mut self, total: usize) {
        self.tokenize_range(1, total);
        self.window_dirty = false;
    }

    /// 从最近有效检查点重放；不得截断路径相关的词法状态。
    fn tokenize_range(&mut self, start: usize, count: usize) {
        let Some(lexer) = self.lexer.as_mut() else {
            self.win_tokens.clear();
            self.window_dirty = false;
            return;
        };
        let end = start + count;
        if !self.window_dirty
            && self.win_tokens.len() == count
            && self.win.start_line == start
        {
            return;
        }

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
        match entry {
            Some((_, stack)) => lexer.restore_state(&stack),
            None => lexer.reset(),
        }

        let mut spans: Vec<Vec<TokenSpan>> = Vec::with_capacity(count);
        for line in from..end {
            let text = self.doc.borrow().line_str(line);
            let toks = lexer.tokenize_line(&text);
            if line % CHECKPOINT_EVERY == 0 {
                let stack = lexer.state_stack().to_vec();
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
        if out.first().is_some_and(|(s, c)| *s == 0 && *c == base) {
            out.remove(0);
        }
        out
    }

    pub fn plan_frame(&mut self, font: &mut FontSystem, vp: Viewport, scroll_y: f32) -> FramePlan {
        let total = self.doc.borrow().line_count();
        let content_h = total as f32 * vp.line_h + 2.0 * vp.pad;
        let scroll_y = view::clamp_scroll(scroll_y, vp.height, content_h);
        let (first0, last0, frac) = self.sync_window(vp, scroll_y);

        let gutter_w =
            view::gutter_width_family(font, total + 1, vp.font_size, vp.pad, &self.family);
        let text_x = gutter_w + vp.pad;
        let base = self.theme.text;

        let line_y = |line0: usize| vp.pad + (line0.saturating_sub(first0)) as f32 * vp.line_h - frac;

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
                family: self.family.clone(),
            });
        }

        let mut bg = Vec::with_capacity(16);
        bg.push(QuadInstance::solid(0.0, 0.0, gutter_w, vp.height, self.theme.gutter_bg));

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

/// 帧计划 → 场景（唯一碰 wgpu 的点）。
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
        "/../../../ui/public/plugins/crabpad-lang-rust/lang/rust.monarch.json"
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
        let kw = theme.token_color("keyword.rust");
        assert!(
            spans_line(&plan, 1).contains(&(0, kw)),
            "fn 应着 keyword 色：{:?}",
            spans_line(&plan, 1)
        );
        let cmt = theme.token_color("comment.rust");
        assert!(
            spans_line(&plan, 2).contains(&(0, cmt)),
            "注释行应着 comment 色：{:?}",
            spans_line(&plan, 2)
        );
        assert_eq!(plan.gutter.len(), plan.lines.len());
        assert_eq!(plan.gutter[0].text, "1");
    }

    #[test]
    fn block_comment_state_survives_large_jump() {
        let mut lines: Vec<String> = (1..=3000).map(|i| format!("let v{i} = {i};")).collect();
        lines[999] = "/* 块注释开始".to_string();
        for l in lines.iter_mut().take(1999).skip(1000) {
            *l = "注释内的 let x = 1;".to_string();
        }
        lines[1999] = "*/ 结束".to_string();
        let mut s = surface(&lines.join("\n"));
        assert!(s.is_large(), "3000 行应走大文件路径");
        s.reveal_line(1500);
        let (ws, we) = s.window_range();
        let mut font = font();
        let v = vp();
        let scroll = (1500.0 - 1.0) * v.line_h;
        let plan = s.plan_frame(&mut font, v, scroll);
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
        assert_eq!(s.win_tokens.len(), LARGE_WINDOW);
    }

    #[test]
    fn edit_invalidates_forward_checkpoints() {
        let mut s = surface("let a = 1;\nlet b = 2;\nlet c = 3;\n");
        let mut font = font();
        let v = vp();
        let _ = s.plan_frame(&mut font, v, 0.0);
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
    fn selection_text_uses_character_offsets_after_multibyte_lines() {
        let mut s = EditorSurface::new("中文😀 first\n第二行 abc\n末行", None, Theme::dark(), LARGE_WINDOW).unwrap();
        for (a, b, expected) in [
            (Pos { line: 2, col: 1 }, Pos { line: 2, col: 4 }, "第二行"),
            (Pos { line: 2, col: 4 }, Pos { line: 2, col: 1 }, "第二行"),
            (Pos { line: 1, col: 3 }, Pos { line: 2, col: 2 }, "😀 first\n第"),
            (Pos { line: 3, col: 1 }, Pos { line: 3, col: 3 }, "末行"),
        ] {
            s.select(a, b);
            assert_eq!(s.selection_text(), expected, "selection={a:?}..{b:?}");
        }
        s.set_caret(Pos { line: 2, col: 2 });
        assert_eq!(s.selection_text(), "");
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
        assert!((hits[1].rect[1] - (v.pad + 2.0 * v.line_h)).abs() < 1e-3, "第二命中在第 3 行");

        let caret_q = bg_with_color(&plan, Theme::dark().caret);
        assert_eq!(caret_q.len(), 1);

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
        assert_eq!(s.window_range().0, 1);
        let plan = s.plan_frame(&mut font, v, 8000.0 * v.line_h);
        let (ws, we) = s.window_range();
        assert!(ws > 1, "深滚动应换窗（window start={ws}）");
        assert!(plan.first_line >= ws && plan.first_line <= we);
        assert_eq!(s.win_tokens.len(), LARGE_WINDOW, "token 缓存以窗为界");
        let cmt = Theme::dark().token_color("comment.rust");
        assert!(
            plan.lines[0].spans.iter().any(|(_, c)| *c == cmt),
            "窗口内尾注释应着色：{:?}",
            plan.lines[0].spans
        );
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

    #[test]
    fn windowed_surface_loads_window_and_updates_total() {
        let win = "w1\nw2\nw3";
        let mut s = EditorSurface::new_windowed(win, 12345, 10, None, Theme::dark(), LARGE_WINDOW)
            .expect("windowed");
        assert!(s.is_large());
        assert_eq!(s.total_lines(), 12345);
        assert_eq!(s.window_start(), 10);
        assert_eq!(s.line_count(), 3);
        assert_eq!(s.text(), "w1\nw2\nw3");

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
        let mut s = EditorSurface::new_windowed("a\nb", 100, 1, None, Theme::dark(), LARGE_WINDOW).unwrap();
        assert!(s.is_large());
        s.set_window(1, 100, "c");
        assert!(s.is_large());
    }

    #[test]
    fn switching_to_windowed_mode_keeps_the_model_rope_and_replaces_its_excerpt() {
        let full = "line one\nline two\nline three";
        let original = EditorSurface::new(full, None, Theme::dark(), LARGE_WINDOW).unwrap();
        let doc = original.doc_handle();
        let windowed = EditorSurface::new_windowed_with_doc(
            doc.clone(), "line two", 3, 2, None, Theme::dark(), LARGE_WINDOW,
        ).unwrap();
        assert!(Rc::ptr_eq(&doc, &windowed.doc_handle()));
        assert_eq!(windowed.text(), "line two");
        assert!(windowed.is_large());
        assert_eq!(doc.borrow().capture().0.as_deref(), Some("line two"));
    }

    #[test]
    fn replace_all_rewrites_same_rope_and_drops_large_flag() {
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
        let mut s = EditorSurface::new_windowed("w", 9999, 1, None, Theme::dark(), LARGE_WINDOW).unwrap();
        assert!(s.is_large());
        s.replace_all("全文\n两行");
        assert!(!s.is_large());
        assert_eq!(s.total_lines(), 2, "小文档 total = rope 行数");
        assert_eq!(s.window_start(), 1);
        assert_eq!(s.text(), "全文\n两行");
    }
}

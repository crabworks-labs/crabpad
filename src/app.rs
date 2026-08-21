//! 应用主状态：标签页、菜单、状态栏、快捷键、打开/保存、主题、中文字体注册。
//! UI 全部由 egui 立即模式绘制（原生窗口 + GPU，非浏览器）。

use std::path::PathBuf;
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{Align2, Color32, FontId, Key, RichText, ScrollArea, TextEdit, TextStyle, Ui};

use crate::buffer::EditBuffer;
use crate::lang::{self, Format};
use crate::logview::LogView;

/// 可编辑文件大小上限（字节）：超过一律走只读大文件视图
const EDIT_MAX: u64 = 16 * 1024 * 1024;
/// JSON 实时校验的最大文本字节数（超过则跳过，避免老机器输入卡顿）
const JSON_LIVE_MAX: usize = 1024 * 1024;
/// JSON 校验防抖间隔
const JSON_DEBOUNCE: Duration = Duration::from_millis(300);
/// 后台索引完成前的临时总行数（虚拟化渲染用）
const PROVISIONAL_TOTAL: usize = 1_000_000_000;
/// log 视图单行最多显示的字符数（超长截断，防巨型 galley；复制仍是全文）
const MAX_LOG_DISPLAY_CHARS: usize = 4096;

/// 显示用截断：超过 max 个字符时保留前 max 个并加省略号（按字符截，不拆多字节）
fn clip_display(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let head: String = text.chars().take(max).collect();
    format!("{head}…")
}

enum TabKind {
    Edit(EditBuffer),
    Log(LogView),
}

struct Tab {
    kind: TabKind,
    title: String,
}

/// 每帧从输入收集的快捷键动作
#[derive(Default)]
struct Actions {
    new: bool,
    open: bool,
    save: bool,
    save_as: bool,
    close_tab: bool,
    undo: bool,
    redo: bool,
    find: bool,
    format: bool,
    quit: bool,
}

pub struct App {
    tabs: Vec<Tab>,
    active: usize,
    theme_dark: bool,
    /// (消息, 是否错误)
    json_status: Option<(String, bool)>,
    json_checked: String,
    json_last_check: Instant,
    /// 编辑器自动换行（默认开；关闭后超长行会被裁切，无横向滚动）
    wrap: bool,
    /// 查找栏
    find_open: bool,
    find_text: String,
    find_idx: usize,
    /// log 跳转目标行
    log_jump: Option<usize>,
    /// 待确认关闭的标签页
    confirm_close: Option<usize>,
    /// 错误弹窗
    error: Option<String>,
    /// 光标行列缓存：(字符偏移, (行, 列))
    cursor_cache: (usize, (usize, usize)),
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut app = Self {
            tabs: Vec::new(),
            active: 0,
            theme_dark: true,
            json_status: None,
            json_checked: String::new(),
            json_last_check: Instant::now(),
            wrap: true,
            find_open: false,
            find_text: String::new(),
            find_idx: 0,
            log_jump: None,
            confirm_close: None,
            error: None,
            cursor_cache: (usize::MAX, (0, 0)),
        };
        cc.egui_ctx.set_theme(egui::ThemePreference::Dark);
        // 编辑器等宽字体调大一号，行距更舒适
        cc.egui_ctx.all_styles_mut(|s| {
            s.text_styles
                .insert(egui::TextStyle::Monospace, egui::FontId::monospace(14.0));
        });
        // 命令行参数打开文件
        for arg in std::env::args().skip(1) {
            app.open_path(PathBuf::from(arg));
        }
        if app.tabs.is_empty() {
            app.new_tab();
        }
        app
    }

    fn new_tab(&mut self) {
        self.tabs.push(Tab {
            kind: TabKind::Edit(EditBuffer::new(String::new(), None)),
            title: "未命名".into(),
        });
        self.active = self.tabs.len() - 1;
    }

    fn open_dialog(&mut self) {
        let path = rfd::FileDialog::new()
            .add_filter("文本文件", &["txt", "md", "markdown", "json", "log"])
            .add_filter("所有文件", &["*"])
            .pick_file();
        if let Some(p) = path {
            self.open_path(p);
        }
    }

    fn open_path(&mut self, path: PathBuf) {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "未命名".into());
        match std::fs::metadata(&path) {
            Ok(m) if m.len() > EDIT_MAX => match LogView::open(&path) {
                Ok(v) => {
                    self.tabs.push(Tab { kind: TabKind::Log(v), title: name });
                    self.active = self.tabs.len() - 1;
                }
                Err(e) => self.error = Some(format!("打开 {name} 失败: {e}")),
            },
            Ok(_) => match EditBuffer::load(&path) {
                Ok(b) => {
                    self.tabs.push(Tab { kind: TabKind::Edit(b), title: name });
                    self.active = self.tabs.len() - 1;
                }
                Err(e) => self.error = Some(format!("打开 {name} 失败: {e}")),
            },
            Err(e) => self.error = Some(format!("打开 {name} 失败: {e}")),
        }
    }

    fn save_active(&mut self) {
        let i = self.active;
        let (need_as, path) = match &self.tabs[i].kind {
            TabKind::Edit(b) => (b.path.is_none(), b.path.clone()),
            TabKind::Log(_) => return,
        };
        if need_as {
            self.save_as();
            return;
        }
        let path = path.unwrap();
        if let TabKind::Edit(b) = &mut self.tabs[i].kind {
            match b.save(&path) {
                Ok(_) => self.tabs[i].title = b.file_name(),
                Err(e) => self.error = Some(format!("保存失败: {e}")),
            }
        }
    }

    fn save_as(&mut self) {
        let i = self.active;
        if let TabKind::Log(_) = &self.tabs[i].kind {
            return;
        }
        let default_name = match &self.tabs[i].kind {
            TabKind::Edit(b) => b.file_name(),
            _ => "未命名.txt".into(),
        };
        let path = rfd::FileDialog::new()
            .set_file_name(&default_name)
            .save_file();
        let Some(path) = path else { return };
        if let TabKind::Edit(b) = &mut self.tabs[i].kind {
            match b.save(&path) {
                Ok(_) => self.tabs[i].title = b.file_name(),
                Err(e) => self.error = Some(format!("保存失败: {e}")),
            }
        }
    }

    fn close_tab(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        let dirty = matches!(&self.tabs[i].kind, TabKind::Edit(b) if b.dirty);
        if dirty {
            self.confirm_close = Some(i);
            return;
        }
        self.remove_tab(i);
    }

    fn remove_tab(&mut self, i: usize) {
        self.tabs.remove(i);
        if self.tabs.is_empty() {
            self.new_tab();
        }
        if self.active >= self.tabs.len() {
            self.active = self.tabs.len() - 1;
        }
        self.json_checked.clear();
    }

    /// 收集快捷键（在渲染前调用）
    fn collect_actions(&mut self, ctx: &egui::Context) -> Actions {
        let mut a = Actions::default();
        ctx.input(|i| {
            if !i.modifiers.command {
                return;
            }
            let shift = i.modifiers.shift;
            for key in &i.events {
                if let egui::Event::Key { key, pressed: true, .. } = key {
                    match key {
                        Key::N => a.new = true,
                        Key::O => a.open = true,
                        Key::S => {
                            a.save = !shift;
                            a.save_as = shift;
                        }
                        Key::W => a.close_tab = true,
                        Key::Z => a.undo = true,
                        Key::Y => a.redo = true,
                        // Ctrl+F = 格式化代码（JSON）；Ctrl+Shift+F = 查找栏
                        Key::F => {
                            if shift {
                                a.find = true;
                            } else {
                                a.format = true;
                            }
                        }
                        Key::Q => a.quit = true,
                        _ => {}
                    }
                }
            }
        });
        a
    }

    fn apply_actions(&mut self, a: Actions, ctx: &egui::Context) {
        if a.new {
            self.new_tab();
        }
        if a.open {
            self.open_dialog();
        }
        if a.save {
            self.save_active();
        }
        if a.save_as {
            self.save_as();
        }
        if a.close_tab {
            self.close_tab(self.active);
        }
        if a.undo && !self.tabs.is_empty() {
            if let TabKind::Edit(b) = &mut self.tabs[self.active].kind {
                b.undo();
            }
        }
        if a.redo && !self.tabs.is_empty() {
            if let TabKind::Edit(b) = &mut self.tabs[self.active].kind {
                b.redo();
            }
        }
        if a.find {
            self.find_open = !self.find_open;
        }
        // Ctrl+F：JSON 标签页 → 格式化代码；Log 标签页 → 查找栏；其他无操作
        if a.format {
            let is_edit = matches!(
                self.tabs.get(self.active).map(|t| &t.kind),
                Some(TabKind::Edit(_))
            );
            let is_log = matches!(
                self.tabs.get(self.active).map(|t| &t.kind),
                Some(TabKind::Log(_))
            );
            match self.active_format() {
                Format::Json if is_edit => self.format_action(lang::format_json),
                Format::Sql if is_edit => self.format_action(lang::format_sql),
                _ if is_log => self.find_open = !self.find_open,
                _ => {}
            }
        }
        if a.quit {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    // ---------- 渲染 ----------

    fn menu_bar_ui(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("文件", |ui| {
                if ui.button("新建").clicked() {
                    self.new_tab();
                    ui.close();
                }
                if ui.button("打开…").clicked() {
                    self.open_dialog();
                    ui.close();
                }
                if ui.button("保存").clicked() {
                    self.save_active();
                    ui.close();
                }
                if ui.button("另存为…").clicked() {
                    self.save_as();
                    ui.close();
                }
                ui.separator();
                if ui.button("关闭标签页").clicked() {
                    self.close_tab(self.active);
                    ui.close();
                }
                if ui.button("退出").clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    ui.close();
                }
            });
            ui.menu_button("编辑", |ui| {
                let (can_u, can_r) = match self.tabs.get(self.active).map(|t| &t.kind) {
                    Some(TabKind::Edit(b)) => (b.can_undo(), b.can_redo()),
                    _ => (false, false),
                };
                if ui.add_enabled(can_u, egui::Button::new("撤销")).clicked() {
                    if let TabKind::Edit(b) = &mut self.tabs[self.active].kind {
                        b.undo();
                    }
                    ui.close();
                }
                if ui.add_enabled(can_r, egui::Button::new("重做")).clicked() {
                    if let TabKind::Edit(b) = &mut self.tabs[self.active].kind {
                        b.redo();
                    }
                    ui.close();
                }
                ui.separator();
                if ui.button("查找").clicked() {
                    self.find_open = !self.find_open;
                    ui.close();
                }
            });
            ui.menu_button("格式", |ui| {
                let is_edit = matches!(
                    self.tabs.get(self.active).map(|t| &t.kind),
                    Some(TabKind::Edit(_))
                );
                let is_json = is_edit && self.active_format() == Format::Json;
                let is_sql = is_edit && self.active_format() == Format::Sql;
                if ui.add_enabled(is_json, egui::Button::new("JSON 格式化")).clicked() {
                    self.format_action(lang::format_json);
                    ui.close();
                }
                if ui.add_enabled(is_json, egui::Button::new("JSON 压缩")).clicked() {
                    self.format_action(lang::minify_json);
                    ui.close();
                }
                if ui.add_enabled(is_sql, egui::Button::new("SQL 格式化")).clicked() {
                    self.format_action(lang::format_sql);
                    ui.close();
                }
            });
            ui.menu_button("视图", |ui| {
                if ui
                    .checkbox(&mut self.theme_dark, "深色主题")
                    .on_hover_text("浅色主题更省电，深色更护眼")
                    .changed()
                {
                    let t = if self.theme_dark {
                        egui::ThemePreference::Dark
                    } else {
                        egui::ThemePreference::Light
                    };
                    ctx.set_theme(t);
                }
                ui.checkbox(&mut self.wrap, "自动换行")
                    .on_hover_text("关闭后超长行不换行，但无横向滚动条，内容会被裁切");
            });
        });
    }

    fn active_format(&self) -> Format {
        match self.tabs.get(self.active).map(|t| &t.kind) {
            Some(TabKind::Edit(b)) => lang::detect(b.path.as_deref()),
            Some(TabKind::Log(_)) => Format::Log,
            None => Format::Plain,
        }
    }

    fn format_action(&mut self, f: fn(&str) -> Result<String, String>) {
        let i = self.active;
        if let TabKind::Edit(b) = &mut self.tabs[i].kind {
            match f(&b.text) {
                Ok(s) => b.replace_all(s),
                Err(e) => self.error = Some(e),
            }
        }
    }

    fn tab_bar(&mut self, ui: &mut Ui) {
        let c = UiColors::for_dark(self.theme_dark);
        let font_id = egui::FontId::proportional(13.0);
        let height = 28.0f32;
        let mut close = None;
        let mut switch = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            for (i, tab) in self.tabs.iter().enumerate() {
                let sel = i == self.active;
                let dirty = matches!(&tab.kind, TabKind::Edit(b) if b.dirty);
                let title = tab.title.clone();
                let text_w = ui
                    .fonts_mut(|f| f.layout_no_wrap(title.clone(), font_id.clone(), Color32::WHITE))
                    .size()
                    .x;
                let w = text_w + 36.0; // 左 padding 10 + 右关闭区 26
                let (rect, resp) =
                    ui.allocate_exact_size(egui::vec2(w, height), egui::Sense::click());

                // 标签底色：激活=与编辑区同色（连成一体的 VS Code 风），悬停=微亮
                let bg = if sel {
                    c.active_tab
                } else if resp.hovered() {
                    c.hover_tab
                } else {
                    Color32::TRANSPARENT
                };
                ui.painter().rect_filled(rect, 6.0, bg);

                // 激活标签顶部主题强调线（签名元素）
                if sel {
                    ui.painter().rect_filled(
                        egui::Rect::from_min_max(
                            egui::pos2(rect.left() + 10.0, rect.top() + 1.5),
                            egui::pos2(rect.right() - 10.0, rect.top() + 3.5),
                        ),
                        0.0,
                        c.accent,
                    );
                }

                // 标题：未保存的标签用主题色标示
                let text_color = if dirty {
                    c.accent
                } else if sel {
                    c.text
                } else if resp.hovered() {
                    c.text
                } else {
                    c.text_muted
                };
                ui.painter().text(
                    egui::pos2(rect.left() + 10.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    &title,
                    font_id.clone(),
                    text_color,
                );

                // 关闭 ✕：悬停标签才显现，悬停 ✕ 变红
                let pointer = ui.ctx().pointer_hover_pos();
                let close_rect = egui::Rect::from_center_size(
                    egui::pos2(rect.right() - 12.0, rect.center().y),
                    egui::vec2(16.0, 16.0),
                );
                let close_hover = pointer.is_some_and(|p| close_rect.contains(p));
                if resp.hovered() || sel || close_hover {
                    if close_hover {
                        ui.painter()
                            .circle_filled(close_rect.center(), 8.0, Color32::from_white_alpha(22));
                    }
                    let cc = if close_hover {
                        c.danger
                    } else if dirty {
                        c.accent
                    } else {
                        c.text_muted
                    };
                    ui.painter().text(
                        close_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "✕",
                        egui::FontId::proportional(11.0),
                        cc,
                    );
                }
                if resp.clicked() {
                    if close_hover {
                        close = Some(i);
                    } else {
                        switch = Some(i);
                    }
                }
            }
        });
        if let Some(i) = switch {
            self.active = i;
            self.json_checked.clear();
            self.log_jump = None;
        }
        if let Some(i) = close {
            self.close_tab(i);
        }
    }

    fn render_edit(&mut self, ui: &mut Ui) {
        let i = self.active;
        let (buf, fmt) = match &mut self.tabs[i].kind {
            TabKind::Edit(b) => {
                let fmt = lang::detect(b.path.as_deref());
                (b, fmt)
            }
            TabKind::Log(_) => return,
        };
        let dark = self.theme_dark;
        let wrap = self.wrap;
        let font_id = ui
            .style()
            .text_styles
            .get(&TextStyle::Monospace)
            .cloned()
            .unwrap_or_else(|| FontId::monospace(14.0));
        // 让编辑器撑满可用区域（TextEdit 默认只按行数自适应，会缩成一个小框）
        let row_h = ui.text_style_height(&TextStyle::Monospace);
        let avail = ui.available_size();
        let rows = ((avail.y / row_h).floor() as usize).max(4) + 1;
        let resp = TextEdit::multiline(&mut buf.text)
            .font(TextStyle::Monospace)
            .code_editor()
            .desired_width(f32::INFINITY)
            .desired_rows(rows)
            .hint_text("🦀 输入内容开始编辑…　Ctrl+S 保存")
            .layouter(&mut |ui, text, wrap_width| {
                let mut job = egui::text::LayoutJob::default();
                // 自动换行：内容宽度受限 → 滚动条回到视口边缘，横竖都可看全；
                // 关闭换行时超长行会撑出巨大 galley（无横向滚动，旧缺陷）
                job.wrap.max_width = if wrap { wrap_width } else { f32::INFINITY };
                lang::highlight_line(text.as_str(), fmt, dark, &font_id, &mut job);
                ui.fonts_mut(|f| f.layout_job(job))
            })
            .show(ui);

        // 同步撤销快照（内部先做 O(n) 无分配比较）
        buf.sync();
        if !buf.undo_enabled() && resp.response.changed() {
            buf.mark_dirty();
        }

        // 光标行列缓存
        if let Some(cr) = resp.cursor_range {
            let off: usize = cr.primary.index.into();
            if off != self.cursor_cache.0 {
                self.cursor_cache.0 = off;
                self.cursor_cache.1 = cursor_pos(&buf.text, off);
            }
        }

        // JSON 实时校验（防抖 + 大小限制）
        if fmt == Format::Json
            && buf.text.len() <= JSON_LIVE_MAX
            && self.json_last_check.elapsed() >= JSON_DEBOUNCE
        {
            self.json_last_check = Instant::now();
            if self.json_checked != buf.text {
                self.json_checked = buf.text.clone();
                self.json_status = match lang::validate_json(&buf.text) {
                    Ok(()) => Some(("JSON 有效".into(), false)),
                    Err(e) => Some((e, true)),
                };
            }
        }
    }

    fn render_log(&mut self, ui: &mut Ui) {
        let i = self.active;
        let dark = self.theme_dark;
        let font_id = ui
            .style()
            .text_styles
            .get(&TextStyle::Monospace)
            .cloned()
            .unwrap_or_else(|| FontId::monospace(14.0));

        // 查找栏（先收集意图，避免闭包与后续借用冲突）
        let mut do_search = false;
        let mut do_prev = false;
        let mut do_next = false;
        if self.find_open {
            ui.horizontal(|ui| {
                ui.label("查找:");
                let resp = ui.add(
                    TextEdit::singleline(&mut self.find_text)
                        .desired_width(240.0)
                        .hint_text("输入关键字，回车查找"),
                );
                let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                let searchable = !self.find_text.is_empty();
                do_search =
                    ui.add_enabled(searchable, egui::Button::new("查找")).clicked() || (searchable && enter);
                let has_matches = matches!(
                    self.tabs.get(i).map(|t| &t.kind),
                    Some(TabKind::Log(l))
                        if l.search_state.as_ref().map(|s| s.done && !s.lines.is_empty()).unwrap_or(false)
                );
                do_prev = ui.add_enabled(has_matches, egui::Button::new("上一个")).clicked();
                do_next = ui.add_enabled(has_matches, egui::Button::new("下一个")).clicked();
                if let Some(TabKind::Log(l)) = self.tabs.get(i).map(|t| &t.kind) {
                    if let Some(s) = &l.search_state {
                        let msg = if s.done {
                            format!("{} 处匹配", s.total)
                        } else {
                            "搜索中…".into()
                        };
                        ui.label(msg);
                    }
                }
            });
        }

        // 应用查找动作
        let log = match &mut self.tabs[i].kind {
            TabKind::Log(l) => l,
            TabKind::Edit(_) => return,
        };
        log.poll();
        if do_search {
            self.find_idx = 0;
            log.search(&self.find_text.clone());
        }
        if do_next || do_prev {
            if let Some(idx) = Self::step_find_idx(log, self.find_idx, do_next) {
                self.find_idx = idx;
                if let Some(s) = &log.search_state {
                    self.log_jump = s.lines.get(idx).map(|&l| l as usize);
                }
            }
        }

        let row_h = ui.text_style_height(&TextStyle::Monospace);
        let total = if log.indexing() {
            PROVISIONAL_TOTAL
        } else {
            log.total().max(1)
        };

        let mut vscroll = ScrollArea::vertical().auto_shrink([false, false]);
        if let Some(line) = self.log_jump.take() {
            vscroll = vscroll.vertical_scroll_offset(line as f32 * row_h);
        }
        vscroll.show_rows(ui, row_h, total, |ui, range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for n in range {
                let bytes = log.line_text(n as u64);
                if bytes.is_empty() && !log.indexing() {
                    break; // 已超出真实行数
                }
                let text = String::from_utf8_lossy(bytes);
                // 超长行只显示前段（防巨型 galley 卡顿/爆内存），复制仍是全文
                let display = clip_display(&text, MAX_LOG_DISPLAY_CHARS);
                let mut job = egui::text::LayoutJob::default();
                job.wrap.max_width = f32::INFINITY;
                lang::highlight_line(&display, Format::Log, dark, &font_id, &mut job);
                let resp = ui.add(egui::Label::new(job));
                let copied = text.to_string();
                resp.context_menu(|ui| {
                    if ui.button("复制本行").clicked() {
                        ui.ctx().copy_text(copied);
                        ui.close();
                    }
                });
            }
        });
    }

    /// 计算下一个/上一个匹配序号（无匹配返回 None）
    fn step_find_idx(log: &LogView, cur: usize, forward: bool) -> Option<usize> {
        let s = log.search_state.as_ref()?;
        if !s.done || s.lines.is_empty() {
            return None;
        }
        let n = s.lines.len();
        Some(if forward {
            if cur + 1 >= n { 0 } else { cur + 1 }
        } else if cur == 0 {
            n - 1
        } else {
            cur - 1
        })
    }

    fn status_bar_ui(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            match self.tabs.get(self.active).map(|t| &t.kind) {
                Some(TabKind::Edit(b)) => {
                    let (line, col) = self.cursor_cache.1;
                    ui.label(format!(
                        "行 {line} : 列 {col}    {}    {}",
                        self.active_format().name(),
                        format_size(b.text.len())
                    ));
                    if b.dirty {
                        ui.label(RichText::new("● 未保存").color(Color32::from_rgb(0xcc, 0xa7, 0x00)));
                    }
                    if let Some((msg, err)) = &self.json_status {
                        let color = if *err {
                            Color32::from_rgb(0xf1, 0x4c, 0x4c)
                        } else {
                            Color32::from_rgb(0x4e, 0xc9, 0xb0)
                        };
                        ui.label(RichText::new(msg).color(color));
                    }
                }
                Some(TabKind::Log(l)) => {
                    ui.label("只读预览");
                    ui.label(if l.indexing() {
                        "索引中…".into()
                    } else {
                        format!("{} 行", l.total())
                    });
                    ui.label(self.active_format().name());
                }
                None => {}
            }
        });
    }

    fn error_dialog(&mut self, ctx: &egui::Context) {
        let Some(err) = self.error.clone() else { return };
        let mut open = true;
        let mut clicked = false;
        egui::Window::new("提示")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(RichText::new(&err).color(Color32::from_rgb(0xf1, 0x4c, 0x4c)));
                if ui.button("确定").clicked() {
                    clicked = true;
                }
            });
        if clicked {
            self.error = None;
        }
    }

    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(i) = self.confirm_close else { return };
        let title = self.tabs[i].title.clone();
        let mut open = true;
        let mut do_save = false;
        let mut do_discard = false;
        let mut do_cancel = false;
        egui::Window::new("未保存的更改")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(format!("「{title}」有未保存的更改，是否保存？"));
                ui.horizontal(|ui| {
                    if ui.button("保存并关闭").clicked() {
                        do_save = true;
                    }
                    if ui.button("不保存").clicked() {
                        do_discard = true;
                    }
                    if ui.button("取消").clicked() {
                        do_cancel = true;
                    }
                });
            });
        if do_cancel {
            self.confirm_close = None;
        } else if do_discard {
            self.remove_tab(i);
            self.confirm_close = None;
        } else if do_save {
            let prev_active = self.active;
            self.active = i;
            self.save_active();
            let saved_ok = !matches!(&self.tabs[i].kind, TabKind::Edit(b) if b.dirty);
            if saved_ok {
                self.remove_tab(i);
                self.active = prev_active.min(self.tabs.len().saturating_sub(1));
                self.confirm_close = None;
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let actions = self.collect_actions(&ctx);
        self.apply_actions(actions, &ctx);

        let c = UiColors::for_dark(self.theme_dark);

        egui::Panel::top("menu")
            .frame(egui::Frame::new().fill(c.panel))
            .show_separator_line(false)
            .show(ui, |ui| {
                self.menu_bar_ui(ui, &ctx);
            });

        egui::Panel::top("tabs")
            .frame(egui::Frame::new().fill(c.panel).inner_margin(egui::Margin::symmetric(8, 5)))
            .show_separator_line(false)
            .show(ui, |ui| {
                self.tab_bar(ui);
            });

        egui::Panel::bottom("status")
            .frame(egui::Frame::new().fill(c.panel))
            .show(ui, |ui| {
                self.status_bar_ui(ui);
            });

        // 编辑区：页面卡片式（圆角 + 细边框 + 留白），与标签栏连成一体
        egui::CentralPanel::no_frame().show(ui, |ui| {
            egui::Frame::new()
                .fill(c.editor)
                .corner_radius(8.0)
                .stroke(egui::Stroke::new(1.0, c.border))
                .inner_margin(egui::Margin::symmetric(12, 10))
                .outer_margin(egui::Margin::symmetric(10, 10))
                .show(ui, |ui| {
                    let is_edit = matches!(
                        self.tabs.get(self.active).map(|t| &t.kind),
                        Some(TabKind::Edit(_))
                    );
                    if is_edit {
                        self.render_edit(ui);
                    } else {
                        self.render_log(ui);
                    }
                });
        });

        self.error_dialog(&ctx);
        self.confirm_dialog(&ctx);
        // 仅当存在后台索引/搜索任务时才持续重绘，空闲时零开销
        let needs_poll = self.tabs.iter().any(|t| {
            matches!(&t.kind, TabKind::Log(l)
                if l.indexing() || l.search_state.as_ref().map(|s| !s.done).unwrap_or(false))
        });
        if needs_poll {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }
}

/// 界面配色（CrabPad 深/浅主题）
/// 设计语言：克制的编辑器视觉，单一蟹橙色强调（激活标签顶线 / 未保存标签）。
#[derive(Clone, Copy)]
struct UiColors {
    panel: Color32,      // 菜单/标签栏底色
    active_tab: Color32, // 激活标签底（与编辑区同色，连成一体）
    hover_tab: Color32,  // 标签悬停底
    editor: Color32,     // 编辑区底
    border: Color32,     // 细边框
    text: Color32,       // 主文字
    text_muted: Color32, // 次要文字
    accent: Color32,     // 蟹橙强调色
    danger: Color32,     // 关闭按钮悬停红
}

impl UiColors {
    fn for_dark(dark: bool) -> Self {
        if dark {
            Self {
                panel: Color32::from_rgb(0x25, 0x25, 0x26),
                active_tab: Color32::from_rgb(0x1E, 0x1E, 0x1E),
                hover_tab: Color32::from_rgb(0x2A, 0x2A, 0x2D),
                editor: Color32::from_rgb(0x1E, 0x1E, 0x1E),
                border: Color32::from_rgb(0x3F, 0x3F, 0x46),
                text: Color32::from_rgb(0xE6, 0xE6, 0xE6),
                text_muted: Color32::from_rgb(0x9D, 0x9D, 0x9D),
                accent: Color32::from_rgb(0xE8, 0xA3, 0x3D),
                danger: Color32::from_rgb(0xE0, 0x6C, 0x75),
            }
        } else {
            Self {
                panel: Color32::from_rgb(0xF3, 0xF3, 0xF3),
                active_tab: Color32::WHITE,
                hover_tab: Color32::from_rgb(0xE9, 0xE9, 0xE9),
                editor: Color32::WHITE,
                border: Color32::from_rgb(0xD4, 0xD4, 0xD4),
                text: Color32::from_rgb(0x1F, 0x1F, 0x1F),
                text_muted: Color32::from_rgb(0x6B, 0x6B, 0x6B),
                accent: Color32::from_rgb(0xC8, 0x7F, 0x0A),
                danger: Color32::from_rgb(0xC4, 0x2B, 0x1C),
            }
        }
    }
}

/// 光标字符索引 → (行, 列)，1-based
/// egui 的 CCursor.index 是 Unicode 字符数（CharIndex）而非字节偏移，
/// 必须先把字符索引换算成字节偏移再切片，否则中文/emoji 会越界 panic。
fn cursor_pos(text: &str, char_idx: usize) -> (usize, usize) {
    let mut byte_off = text.len();
    let mut n = 0usize;
    for (bi, _) in text.char_indices() {
        if n == char_idx {
            byte_off = bi;
            break;
        }
        n += 1;
    }
    let before = &text[..byte_off];
    let line = before.bytes().filter(|&b| b == b'\n').count() + 1;
    // 列 = 最后一个换行之后的字符数 + 1（中文一个字符算一列）
    let col = match before.rfind('\n') {
        Some(i) => before[i + 1..].chars().count() + 1,
        None => before.chars().count() + 1,
    };
    (line, col)
}

#[cfg(test)]
mod tests {
    use super::{clip_display, cursor_pos};

    #[test]
    fn clip_display_truncates_by_chars() {
        assert_eq!(clip_display("hello", 10), "hello", "短文本原样");
        assert_eq!(clip_display("hello world", 5), "hello…", "超长加省略号");
        assert_eq!(clip_display("你好世界", 2), "你好…", "按字符截断，不拆多字节");
        assert_eq!(clip_display("", 5), "");
    }

    #[test]
    fn cursor_pos_ascii() {
        assert_eq!(cursor_pos("hello\nworld", 5), (1, 6), "第一个换行前第 6 列");
        assert_eq!(cursor_pos("hello\nworld", 11), (2, 6), "第二行第 6 列");
        assert_eq!(cursor_pos("", 0), (1, 1));
    }

    #[test]
    fn cursor_pos_cjk_does_not_panic_and_counts_chars() {
        // 中文每字符 3 字节；字符索引 1 = 第一个汉字之后
        assert_eq!(cursor_pos("你好世界", 2), (1, 3));
        assert_eq!(cursor_pos("第一行\n第二行", 3), (1, 4));
        assert_eq!(cursor_pos("第一行\n第二行", 4), (2, 1), "换行后的行首");
        assert_eq!(cursor_pos("a你b", 2), (1, 3));
        // 越界不 panic
        assert_eq!(cursor_pos("你好", 99), (1, 3));
    }
}

fn format_size(n: usize) -> String {
    if n >= 1024 * 1024 {
        format!("{:.1} MB", n as f64 / (1024.0 * 1024.0))
    } else if n >= 1024 {
        format!("{:.1} KB", n as f64 / 1024.0)
    } else {
        format!("{n} B")
    }
}

/// 注册字体：等宽主字体 + 中文字体兜底（系统字体，不在二进制里）
pub fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    // 等宽字体：优先 Consolas，其次 Cascadia Mono
    let mono_candidates = [
        ("consolas", r"C:\Windows\Fonts\consola.ttf"),
        ("cascadiamono", r"C:\Windows\Fonts\cascadiamono.ttf"),
    ];
    let mut mono_name: Option<String> = None;
    for (name, path) in mono_candidates {
        if let Ok(bytes) = std::fs::read(path) {
            if !bytes.is_empty() {
                fonts
                    .font_data
                    .insert(name.into(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
                mono_name = Some(name.into());
                break;
            }
        }
    }
    if let Some(name) = mono_name {
        if let Some(f) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
            f.insert(0, name);
        }
    }
    // 中文兜底：追加到比例/等宽字体族末尾，缺字形时自动回退
    let cjk_candidates = [
        ("msyh", r"C:\Windows\Fonts\msyh.ttc"),
        ("simhei", r"C:\Windows\Fonts\simhei.ttf"),
        ("simsun", r"C:\Windows\Fonts\simsun.ttc"),
    ];
    for (name, path) in cjk_candidates {
        if let Ok(bytes) = std::fs::read(path) {
            if !bytes.is_empty() {
                fonts
                    .font_data
                    .insert(name.into(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
                for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                    fonts.families.entry(family).or_default().push(name.into());
                }
                break;
            }
        }
    }
    ctx.set_fonts(fonts);
}

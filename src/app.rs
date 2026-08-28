//! 应用层：文档标签状态、文件 IO、查找/编码/格式化业务、菜单表、设置持久化。

use std::ffi::c_void;
use std::os::raw::{c_char, c_int};
use std::path::PathBuf;

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

use crate::dwrite;
use crate::editor::{self, Editor};
use crate::ffi::*;
use crate::lang::{self, Encoding, Format};
use crate::layout::*;
use crate::menus::native_menu_item_index;
use crate::paint::{title_brand, ui_text_width};
use crate::{
    edit_margin_lparam, edit_proc, goto_edit_proc, sci_proc, take_orig, set_orig, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND, EC_LEFTMARGIN, EC_RIGHTMARGIN, EDIT_MAX, EM_SETMARGINS, GOTO_STATE, MARGINS, WndProc,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum MenuId {
    File,
    Edit,
    Format,
    View,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    New,
    Open,
    Save,
    SaveAs,
    CloseTab,
    Quit,
    Undo,
    Redo,
    Find,
    JsonFormat,
    JsonMinify,
    SqlFormat,
    Wrap,
    EncAuto,
    EncUtf8,
    EncGbk,
    EncUtf16Le,
    EncUtf16Be,
    Font12,
    Font14,
    Font16,
    Font18,
    Font20,
    Font24,
    FontDecr,
    FontIncr,
    LineSpacing1,
    LineSpacing15,
    LineSpacing2,
    DarkMode,
    MdPreview,
    Sep,
}

pub(crate) const FILE_MENU: &[(&str, Action)] = &[
    ("新建", Action::New),
    ("打开…", Action::Open),
    ("保存", Action::Save),
    ("另存为…", Action::SaveAs),
    ("-", Action::Sep),
    ("关闭文档", Action::CloseTab),
    ("退出", Action::Quit),
    ("-", Action::Sep),
    ("编码：自动检测", Action::EncAuto),
    ("编码：UTF-8", Action::EncUtf8),
    ("编码：GBK", Action::EncGbk),
    ("编码：UTF-16LE", Action::EncUtf16Le),
    ("编码：UTF-16BE", Action::EncUtf16Be),
];

pub(crate) const EDIT_MENU: &[(&str, Action)] = &[
    ("撤销", Action::Undo),
    ("重做", Action::Redo),
    ("-", Action::Sep),
    ("查找…", Action::Find),
];

pub(crate) const FORMAT_MENU: &[(&str, Action)] = &[("SQL 格式化", Action::SqlFormat)];

pub(crate) const JSON_MENU: &[(&str, Action)] = &[
    ("JSON 格式化", Action::JsonFormat),
    ("JSON 压缩", Action::JsonMinify),
];

pub(crate) const ALL_FORMAT_MENU: &[(&str, Action)] = &[
    ("SQL 格式化", Action::SqlFormat),
    ("JSON 格式化", Action::JsonFormat),
    ("JSON 压缩", Action::JsonMinify),
];

pub(crate) const VIEW_MENU: &[(&str, Action)] = &[
    ("自动换行", Action::Wrap),
    ("深色模式", Action::DarkMode),
    ("Markdown 预览", Action::MdPreview),
    ("-", Action::Sep),
    ("1 倍行距", Action::LineSpacing1),
    ("1.5 倍行距", Action::LineSpacing15),
    ("2 倍行距", Action::LineSpacing2),
    ("-", Action::Sep),
    ("字号 12", Action::Font12),
    ("字号 14", Action::Font14),
    ("字号 16", Action::Font16),
    ("字号 18", Action::Font18),
    ("字号 20", Action::Font20),
    ("字号 24", Action::Font24),
];

pub(crate) fn menu_items(m: MenuId) -> &'static [(&'static str, Action)] {
    match m {
        MenuId::File => FILE_MENU,
        MenuId::Edit => EDIT_MENU,
        MenuId::Format => FORMAT_MENU,
        MenuId::View => VIEW_MENU,
    }
}

pub(crate) fn format_menu_items(fmt: Option<Format>) -> &'static [(&'static str, Action)] {
    match fmt {
        Some(Format::Json) => JSON_MENU,
        Some(Format::Plain) | None => ALL_FORMAT_MENU,
        _ => FORMAT_MENU,
    }
}

pub(crate) fn menu_label(m: MenuId) -> &'static str {
    match m {
        MenuId::File => "文件",
        MenuId::Edit => "编辑",
        MenuId::Format => "格式",
        MenuId::View => "视图",
    }
}

pub(crate) fn menu_index(m: MenuId) -> usize {
    match m {
        MenuId::File => 0,
        MenuId::Edit => 1,
        MenuId::Format => 2,
        MenuId::View => 3,
    }
}

#[repr(C)]
pub(crate) struct SciNotifyHeader {
    pub(crate) hwnd_from: *mut c_void,
    pub(crate) id_from: usize,
    pub(crate) code: u32,
}

#[repr(C)]
#[allow(dead_code)]
pub(crate) struct SCNotification {
    pub(crate) nmhdr: SciNotifyHeader,
    pub(crate) position: isize,
    pub(crate) ch: c_int,
    pub(crate) modifiers: c_int,
    pub(crate) modification_type: c_int,
    pub(crate) text: *const c_char,
    pub(crate) length: isize,
    pub(crate) lines_added: isize,
    pub(crate) message: c_int,
    pub(crate) w_param: usize,
    pub(crate) l_param: isize,
    pub(crate) line: isize,
    pub(crate) fold_level_now: c_int,
    pub(crate) fold_level_prev: c_int,
    pub(crate) margin: c_int,
    pub(crate) list_type: c_int,
    pub(crate) x: c_int,
    pub(crate) y: c_int,
    pub(crate) token: c_int,
    pub(crate) annotation_lines_added: isize,
    pub(crate) updated: c_int,
    pub(crate) list_completion_method: c_int,
    pub(crate) character_source: c_int,
}

pub(crate) const SCN_STYLENEEDED: u32 = 2000;

pub(crate) const SCN_SAVEPOINTREACHED: u32 = 2002;

pub(crate) const SCN_SAVEPOINTLEFT: u32 = 2003;

pub(crate) const SCN_UPDATEUI: u32 = 2007;

pub(crate) const SCN_MODIFIED: u32 = 2008;

pub(crate) struct Tab {
    pub(crate) path: Option<PathBuf>,
    pub(crate) title: String,
    pub(crate) fmt: Format,
    pub(crate) editor: Editor,
    pub(crate) dirty: bool,
    pub(crate) read_only: bool,
    pub(crate) preview_only: bool,
    /// 打开时的原始字节（编码切换时重新解码，解决乱码）
    pub(crate) raw: Vec<u8>,
    /// 当前编码（自动检测或手动选择）
    pub(crate) encoding: Encoding,
    /// 原文件是否带 BOM（保存时保留）
    pub(crate) had_bom: bool,
}

pub(crate) struct PreviewState {
    pub text_version: u64,
    pub doc: crate::markdown::Doc,
    pub laid: crate::preview::LaidDoc,
}

pub(crate) struct App {
    pub(crate) hwnd: HWND,
    pub(crate) hinst: windows_sys::Win32::Foundation::HINSTANCE,
    pub(crate) tabs: Vec<Tab>,
    pub(crate) active: usize,
    pub(crate) dpi: u32,
    pub(crate) ui_font: HFONT,
    pub(crate) ui_semibold: HFONT,
    pub(crate) status_font: HFONT,
    pub(crate) wrap: bool,
    pub(crate) line_spacing: usize,
    pub(crate) dark: bool,
    pub(crate) maximized: bool,
    pub(crate) find_focused: bool,
    pub(crate) find_failed: bool,
    pub(crate) font_size: i32,
    pub(crate) find_visible: bool,
    pub(crate) find_popup_offset: (i32, i32),
    pub(crate) find_popup: HWND,
    pub(crate) find_edit: HWND,
    pub(crate) find_edit_repl: HWND,
    pub(crate) find_match_case: bool,
    pub(crate) find_regex: bool,
    pub(crate) goto_hwnd: HWND,
    pub(crate) recents: Vec<PathBuf>,
    pub(crate) popup_menu: Option<MenuId>,
    pub(crate) hover_menu: Option<MenuId>,
    pub(crate) hover_window_button: Option<u8>,
    pub(crate) hover_title_tab: Option<usize>,
    pub(crate) hover_title_close: Option<usize>,
    pub(crate) hover_title_plus: bool,
    pub(crate) hover_title_overflow: bool,
    pub(crate) hover_find_next: bool,
    pub(crate) hover_find_close: bool,
    pub(crate) hover_find_replace: bool,
    pub(crate) hover_find_replace_all: bool,
    pub(crate) hover_find_case: bool,
    pub(crate) hover_find_regex: bool,
    pub(crate) status: String,
    pub(crate) preview_text_version: u64,
    pub(crate) preview_mode: bool,
    pub(crate) preview_cache: Option<PreviewState>,
    pub(crate) preview_scroll_y: i32,
    pub(crate) hover_pv_toggle: bool,
    pub(crate) preview_zoom: Option<String>,
    pub(crate) pv_last_click: (u32, i32, i32),
    pub(crate) hover_pv_link: Option<RECT>,
    pub(crate) images: Vec<(String, isize, i32, i32)>, // 路径 → GPIMAGE 句柄 + 原始宽高
    pub(crate) _gdi_token: usize,
}

impl App {
    pub(crate) fn refresh_dpi(&mut self, dpi: u32) {
        let dpi = dpi.max(96);
        if dpi == self.dpi {
            return;
        }
        let (ui_font, ui_semibold, status_font) = create_ui_fonts(dpi);
        unsafe {
            DeleteObject(self.ui_font);
            DeleteObject(self.ui_semibold);
            DeleteObject(self.status_font);
            if !self.find_edit.is_null() {
                SendMessageW(self.find_edit, WM_SETFONT, ui_font as WPARAM, 1);
                let margin = find_edit_margin(dpi);
                SendMessageW(
                    self.find_edit,
                    EM_SETMARGINS,
                    EC_LEFTMARGIN | EC_RIGHTMARGIN,
                    edit_margin_lparam(margin),
                );
            }
            if !self.find_edit_repl.is_null() {
                SendMessageW(self.find_edit_repl, WM_SETFONT, ui_font as WPARAM, 1);
                let margin = find_edit_margin(dpi);
                SendMessageW(
                    self.find_edit_repl,
                    EM_SETMARGINS,
                    EC_LEFTMARGIN | EC_RIGHTMARGIN,
                    edit_margin_lparam(margin),
                );
            }
        }
        self.dpi = dpi;
        self.ui_font = ui_font;
        self.ui_semibold = ui_semibold;
        self.status_font = status_font;
        for tab in &self.tabs {
            tab.editor.set_font_size(self.font_size as isize);
            let margin = (46.0 * dpi as f32 / 96.0).round() as isize;
            tab.editor.set_margin_width(margin);
        }
        self.layout();
        self.invalidate();
    }

    pub(crate) fn active_tab(&mut self) -> Option<&mut Tab> {
        self.tabs.get_mut(self.active)
    }

    pub(crate) fn new_tab(
        &mut self,
        title: String,
        path: Option<PathBuf>,
        fmt: Format,
        text: &str,
        read_only: bool,
        preview_only: bool,
        encoding: Encoding,
        raw: Vec<u8>,
        had_bom: bool,
    ) {
        if should_close_find_for_document_change() && self.find_visible {
            self.close_find();
        }
        unsafe {
            let Some(editor) = Editor::create(self.hwnd, self.hinst) else {
                return;
            };
            // 子类化 Scintilla 窗口接收通知
            let p: WndProc = sci_proc;
            let orig = SetWindowLongPtrW(editor.hwnd, GWLP_WNDPROC, p as usize as isize);
            set_orig(editor.hwnd, std::mem::transmute::<isize, WndProc>(orig));
            SetWindowLongPtrW(editor.hwnd, GWLP_USERDATA, self.hwnd as isize);
            let idx = self.tabs.len();
            self.tabs.push(Tab {
                path,
                title,
                fmt,
                editor,
                dirty: false,
                read_only,
                preview_only,
                raw,
                encoding,
                had_bom,
            });
            let ed = self.tabs[idx].editor;
            ed.setup_theme(self.dark);
            ed.setup_styles(fmt, self.dark);
            ed.setup_indicators(0xFF7A00); // 命中高亮主题色（ARGB bgr: 0x007AFF 蓝）
            ed.set_font_size(self.font_size as isize);
            ed.set_margin_width((46.0 * self.dpi as f32 / 96.0).round() as isize);
            ed.send(editor::SCI_SETREADONLY, if read_only { 1 } else { 0 }, 0);
            ed.send(
                editor::SCI_SETWRAPMODE,
                if self.wrap {
                    editor::SC_WRAP_WORD as usize
                } else {
                    editor::SC_WRAP_NONE as usize
                },
                0,
            );
            ed.set_text(text, fmt);
            self.active = idx;
            self.show_active_editor();
            self.layout();
            self.sync_window_text();
            self.invalidate();
        }
    }

    pub(crate) fn open_path(&mut self, path: PathBuf) {
        if should_close_find_for_document_change() && self.find_visible {
            self.close_find();
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "未命名".into());
        let fmt = lang::detect(Some(&path));
        match std::fs::metadata(&path) {
            Ok(m) => {
                // 大文件：只载前 8 MB（行边界截断）做只读预览
                pub(crate) const PREVIEW_MAX: u64 = 8 * 1024 * 1024;
                let read_only = m.len() > EDIT_MAX;
                let mut bytes = std::fs::read(&path).unwrap_or_default();
                let mut previewed = false;
                if m.len() > PREVIEW_MAX {
                    let cut = preview_cut(&bytes, PREVIEW_MAX as usize);
                    bytes.truncate(cut);
                    previewed = true;
                }
                // 自动检测编码（BOM 优先 → chardetng 内容检测），乱码可事后手动切换
                let (enc, had_bom) = Encoding::detect(&bytes);
                let text = enc.decode(&bytes);
                self.new_tab(
                    name,
                    Some(path.clone()),
                    fmt,
                    &text,
                    read_only || previewed,
                    previewed,
                    enc,
                    bytes,
                    had_bom,
                );
                self.push_recent(path);
                if previewed {
                    self.status = format!(
                        "大文件：已载入前 8 MB（只读预览，共 {} MB）",
                        m.len() / 1048576
                    );
                    self.invalidate();
                }
            }
            Err(e) => {
                self.status = format!("打开失败：{e}");
                self.invalidate();
            }
        }
    }

    pub(crate) fn push_recent(&mut self, path: PathBuf) {
        self.recents.retain(|p| p != &path);
        self.recents.insert(0, path);
        self.recents.truncate(6);
    }

    /// 切换/重检编码：从原始字节重新解码（解决乱码）
    pub(crate) fn set_encoding(&mut self, enc: Encoding) {
        let Some(idx) = (self.active < self.tabs.len()).then_some(self.active) else {
            return;
        };
        self.tabs[idx].encoding = enc;
        if !self.tabs[idx].raw.is_empty() {
            let text = enc.decode(&self.tabs[idx].raw);
            let fmt = self.tabs[idx].fmt;
            self.tabs[idx].editor.set_text(&text, fmt);
            self.tabs[idx].dirty = false;
            self.tabs[idx].editor.send(editor::SCI_SETSAVEPOINT, 0, 0);
        }
        self.status = format!("编码：{}", enc.name());
        self.invalidate();
    }

    pub(crate) fn open_dialog(&mut self) {
        if let Some(p) = rfd::FileDialog::new()
            .add_filter("文本", &["txt", "md", "markdown", "json", "log", "sql"])
            .add_filter("所有文件", &["*"])
            .pick_file()
        {
            self.open_path(p);
        }
    }

    pub(crate) fn save_active(&mut self) -> bool {
        let Some(path) = self.active_tab().and_then(|t| t.path.clone()) else {
            return self.save_as();
        };
        self.save_to(path)
    }

    pub(crate) fn save_as(&mut self) -> bool {
        let default_name = self
            .active_tab()
            .map(|t| t.title.clone())
            .unwrap_or_else(|| "未命名.txt".into());
        let Some(p) = rfd::FileDialog::new()
            .set_file_name(&default_name)
            .add_filter("纯文本 (*.txt)", &["txt"])
            .add_filter("Markdown (*.md)", &["md", "markdown"])
            .add_filter("JSON (*.json)", &["json"])
            .add_filter("SQL (*.sql)", &["sql"])
            .add_filter("日志 (*.log)", &["log"])
            .add_filter("所有文件 (*.*)", &["*"])
            .save_file()
        else {
            return false;
        };
        self.save_to(p)
    }

    pub(crate) fn save_to(&mut self, path: PathBuf) -> bool {
        let Some(idx) = (self.active < self.tabs.len()).then_some(self.active) else {
            return false;
        };
        let text = self.tabs[idx].editor.get_text();
        // 按所选编码写出（保留原 BOM）
        let enc = self.tabs[idx].encoding;
        let mut out = enc.encode(&text);
        if self.tabs[idx].had_bom {
            if let Some(bom) = enc.bom_bytes() {
                let mut v = bom.to_vec();
                v.extend_from_slice(&out);
                out = v;
            }
        }
        match std::fs::write(&path, &out) {
            Ok(()) => {
                let title = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| self.tabs[idx].title.clone());
                self.tabs[idx].path = Some(path.clone());
                self.tabs[idx].title = title;
                self.tabs[idx].dirty = false;
                self.tabs[idx].editor.send(editor::SCI_SETSAVEPOINT, 0, 0);
                self.delete_backup(idx);
                self.push_recent(path);
                self.sync_window_text();
                self.status = format!("已保存 {}（{}）", self.tabs[idx].title, enc.name());
                self.invalidate();
                true
            }
            Err(e) => {
                self.status = format!("保存失败：{e}");
                self.invalidate();
                false
            }
        }
    }

    pub(crate) fn close_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        if should_close_find_for_document_change() && self.find_visible {
            self.close_find();
        }
        if self.tabs[idx].dirty {
            let r = unsafe {
                MessageBoxW(
                    self.hwnd,
                    w!("此文件有未保存的更改，关闭前保存吗？"),
                    w!("CrabPad"),
                    MB_YESNO | MB_ICONWARNING,
                )
            };
            if r == IDYES {
                let was = self.active;
                self.active = idx;
                if !self.save_active() {
                    self.active = was;
                    return;
                }
            }
        }
        self.delete_backup(idx);
        unsafe {
            take_orig(self.tabs[idx].editor.hwnd);
            DestroyWindow(self.tabs[idx].editor.hwnd);
        }
        self.tabs.remove(idx);
        if self.tabs.is_empty() {
            self.new_tab(
                "未命名".into(),
                None,
                Format::Plain,
                "",
                false,
                false,
                Encoding::Utf8,
                Vec::new(),
                false,
            );
        } else if self.active >= self.tabs.len() {
            self.active = self.tabs.len() - 1;
        }
        self.show_active_editor();
        self.layout();
        self.sync_window_text();
        self.invalidate();
    }

    pub(crate) fn switch_tab(&mut self, dir: i32) {
        let n = self.tabs.len();
        if n <= 1 {
            return;
        }
        if should_close_find_for_document_change() && self.find_visible {
            self.close_find();
        }
        self.active = if dir > 0 {
            (self.active + 1) % n
        } else {
            (self.active + n - 1) % n
        };
        self.show_active_editor();
        self.layout();
        self.sync_window_text();
        self.refresh_find_highlights();
        self.invalidate();
    }

    /// 任务栏/Alt+Tab 窗口标题跟随当前文档
    pub(crate) fn sync_window_text(&self) {
        let text = format!("CrabPad — {}", self_title(self));
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            SetWindowTextW(self.hwnd, wide.as_ptr());
        }
    }

    /// 标题栏单个标签期望宽度（脏点 + 文本 + 关闭区，clamp 到 min/max）
    pub(crate) fn title_tab_width(&self, i: usize) -> i32 {
        let metrics = UiMetrics::from_dpi(self.dpi);
        let title = &self.tabs[i].title;
        let mut w = ui_text_width(title, self.ui_font, dwrite::Style::Ui, self.dpi) + 20;
        if self.tabs[i].dirty {
            w += 9;
        }
        w.clamp(metrics.tab_min_w, metrics.tab_max_w)
    }

    pub(crate) fn title_tabs_layout(&self) -> TitleTabsLayout {
        let (w, _) = self.size();
        let metrics = UiMetrics::from_dpi(self.dpi);
        let brand = title_brand(self);
        let buttons = UiLayout::calculate_for_dpi(w, 0, self.dpi, false).window_buttons;
        let widths: Vec<i32> = (0..self.tabs.len())
            .map(|i| self.title_tab_width(i))
            .collect();
        calculate_title_tabs(
            brand.right,
            // 标签队列与窗口按钮之间留 16px 呼吸空间，右侧不再堆按钮
            buttons.minimize.left - (16.0 * metrics.factor) as i32,
            0,
            metrics.title_h,
            metrics.tab_pill_h,
            metrics.tab_gap,
            (24.0 * metrics.factor) as i32,
            (24.0 * metrics.factor) as i32,
            &widths,
            self.active,
        )
    }

    pub(crate) fn show_active_editor(&mut self) {
        // 预览态只针对当前激活文档；激活文档变化时强制退出预览并清缓存（规格 3.3）
        if self.preview_mode {
            self.preview_mode = false;
            self.preview_cache = None;
            self.preview_zoom = None;
        }
        let empty = self.tab_empty();
        unsafe {
            for (i, t) in self.tabs.iter().enumerate() {
                let vis = i == self.active && !empty;
                ShowWindow(t.editor.hwnd, if vis { SW_SHOW } else { SW_HIDE });
            }
        }
    }

    /// 激活标签是否处于"空状态"（新建且未输入任何内容）
    pub(crate) fn tab_empty(&self) -> bool {
        match self.tabs.get(self.active) {
            Some(t) => {
                t.path.is_none() && !t.dirty && t.editor.send(editor::SCI_GETLENGTH, 0, 0) == 0
            }
            None => false,
        }
    }

    pub(crate) fn run_action(&mut self, a: Action) {
        match a {
            Action::New => self.new_tab(
                "未命名".into(),
                None,
                Format::Plain,
                "",
                false,
                false,
                Encoding::Utf8,
                Vec::new(),
                false,
            ),
            Action::Open => self.open_dialog(),
            Action::Save => {
                self.save_active();
            }
            Action::SaveAs => {
                self.save_as();
            }
            Action::CloseTab => {
                let i = self.active;
                self.close_tab(i);
            }
            Action::Quit => unsafe {
                DestroyWindow(self.hwnd);
            },
            Action::Undo => {
                if let Some(t) = self.active_tab() {
                    t.editor.undo();
                }
            }
            Action::Redo => {
                if let Some(t) = self.active_tab() {
                    t.editor.redo();
                }
            }
            Action::Find => self.focus_find(),
            Action::JsonFormat | Action::JsonMinify | Action::SqlFormat => self.format_code(a),
            Action::Wrap => {
                self.wrap = !self.wrap;
                for t in &mut self.tabs {
                    t.editor.send(
                        editor::SCI_SETWRAPMODE,
                        if self.wrap {
                            editor::SC_WRAP_WORD as usize
                        } else {
                            editor::SC_WRAP_NONE as usize
                        },
                        0,
                    );
                }
                self.invalidate();
            }
            Action::EncAuto => {
                // 自动检测（BOM + chardetng）
                if let Some(t) = self.active_tab() {
                    let (enc, _) = Encoding::detect(&t.raw);
                    self.set_encoding(enc);
                }
            }
            Action::EncUtf8 => self.set_encoding(Encoding::Utf8),
            Action::EncGbk => self.set_encoding(Encoding::Gbk),
            Action::EncUtf16Le => self.set_encoding(Encoding::Utf16Le),
            Action::EncUtf16Be => self.set_encoding(Encoding::Utf16Be),
            Action::Font12
            | Action::Font14
            | Action::Font16
            | Action::Font18
            | Action::Font20
            | Action::Font24 => {
                let size = match a {
                    Action::Font12 => 12,
                    Action::Font14 => 14,
                    Action::Font16 => 16,
                    Action::Font18 => 18,
                    Action::Font20 => 20,
                    _ => 24,
                };
                self.font_size = size;
                for t in &self.tabs {
                    t.editor.set_font_size(size as isize);
                }
                self.invalidate();
            }
            Action::FontDecr => {
                self.font_size = (self.font_size - 2).max(12);
                for t in &self.tabs {
                    t.editor.set_font_size(self.font_size as isize);
                }
                self.invalidate();
            }
            Action::FontIncr => {
                self.font_size = (self.font_size + 2).min(24);
                for t in &self.tabs {
                    t.editor.set_font_size(self.font_size as isize);
                }
                self.invalidate();
            }
            Action::LineSpacing1 | Action::LineSpacing15 | Action::LineSpacing2 => {
                self.line_spacing = line_spacing_index(a).unwrap_or(0);
                self.layout();
                self.invalidate();
            }
            Action::DarkMode => {
                self.dark = !self.dark;
                for t in &self.tabs {
                    t.editor.setup_theme(self.dark);
                    t.editor.setup_styles(t.fmt, self.dark);
                }
                self.invalidate();
            }
            Action::MdPreview => self.toggle_preview(),
            Action::Sep => {}
        }
    }

    pub(crate) fn format_code(&mut self, a: Action) {
        let Some(current_fmt) = self.active_tab().map(|t| t.fmt) else {
            return;
        };
        let text = self.active_tab().unwrap().editor.get_text();
        if !format_action_enabled(a, current_fmt) {
            return;
        }
        let result = format_text_for_action(a, &text).and_then(|formatted| {
            if !text.trim().is_empty() && formatted.trim().is_empty() {
                Err("格式化结果为空，未修改原文".to_string())
            } else {
                Ok(formatted)
            }
        });
        match result {
            Ok(s) => {
                let dark = self.dark;
                if let Some(t) = self.active_tab() {
                    t.editor.replace_all(&s);
                    t.fmt = match a {
                        Action::SqlFormat => Format::Sql,
                        Action::JsonFormat | Action::JsonMinify => Format::Json,
                        _ => t.fmt,
                    };
                    t.editor.setup_styles(t.fmt, dark);
                    let len = t.editor.send(editor::SCI_GETLENGTH, 0, 0) as usize;
                    t.editor.style_range(0, len, t.fmt);
                    self.status = match a {
                        Action::JsonFormat => "JSON 已格式化".to_string(),
                        Action::JsonMinify => "JSON 已压缩".to_string(),
                        Action::SqlFormat => "SQL 已格式化".to_string(),
                        _ => String::new(),
                    };
                }
            }
            Err(e) => {
                self.status = format!("格式化失败：{e}");
                self.invalidate();
            }
        }
        self.invalidate();
    }

    pub(crate) fn make_find_edit(&mut self, parent: HWND, placeholder: Option<*const u16>) -> HWND {
        unsafe {
            let h = CreateWindowExW(
                0,
                w!("EDIT"),
                std::ptr::null(),
                WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL as u32, // 无边框，边框由主窗口绘制
                0,
                0,
                100,
                26,
                parent,
                std::ptr::null_mut(),
                self.hinst,
                std::ptr::null(),
            );
            let p: WndProc = edit_proc;
            let orig = SetWindowLongPtrW(h, GWLP_WNDPROC, p as usize as isize);
            set_orig(h, std::mem::transmute::<isize, WndProc>(orig));
            SetWindowLongPtrW(h, GWLP_USERDATA, self.hwnd as isize);
            SendMessageW(h, WM_SETFONT, self.ui_font as WPARAM, 1);
            let margin = find_edit_margin(self.dpi);
            SendMessageW(
                h,
                EM_SETMARGINS,
                EC_LEFTMARGIN | EC_RIGHTMARGIN,
                edit_margin_lparam(margin),
            );
            if let Some(hint) = placeholder {
                SendMessageW(h, 0x1501, 0, hint as LPARAM);
            }
            h
        }
    }

    pub(crate) fn toggle_find(&mut self) {
        if self.find_visible {
            self.close_find();
        } else {
            self.open_find();
        }
    }

    pub(crate) fn open_find(&mut self) {
        self.find_visible = true;
        self.find_failed = false;
        unsafe {
            self.find_popup = CreateWindowExW(
                    find_popup_ex_style(),
                    w!("CrabPadFind"),
                    std::ptr::null(),
                    find_popup_style(),
                    0,
                    0,
                    0,
                    0,
                    self.hwnd,
                    std::ptr::null_mut(),
                    self.hinst,
                    std::ptr::null(),
            );
            (self.find_visible, self.find_popup, self.find_edit, self.find_edit_repl) =
                find_popup_creation_state(self.find_popup);
            if !self.find_visible {
                self.invalidate();
                return;
            }
            SetWindowLongPtrW(self.find_popup, GWLP_USERDATA, self.hwnd as isize);
            // 无边框 popup 默认没有层次感；扩展 1px DWM 框架，由系统合成窗口阴影。
            let corner: i32 = DWMWCP_ROUND;
            DwmSetWindowAttribute(
                self.find_popup,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &corner as *const i32 as *const c_void,
                std::mem::size_of::<i32>() as u32,
            );
            let shadow = MARGINS {
                left: 1,
                right: 1,
                top: 1,
                bottom: 1,
            };
            DwmExtendFrameIntoClientArea(self.find_popup, &shadow);
            self.find_edit = self.make_find_edit(self.find_popup, Some(w!("查找内容，回车下一个")));
            self.find_edit_repl = self.make_find_edit(self.find_popup, Some(w!("替换为")));
        }
        self.layout();
        unsafe {
            SetFocus(self.find_edit);
        }
        self.invalidate();
    }

    pub(crate) fn focus_find(&mut self) {
        match find_activation(self.find_visible, !self.find_popup.is_null()) {
            FindActivation::CreatePopup => self.open_find(),
            FindActivation::FocusExisting => unsafe {
                SetFocus(self.find_edit);
                SendMessageW(self.find_edit, 0x00B1, 0, -1);
            },
        }
    }

    pub(crate) fn close_find(&mut self) {
        self.find_visible = false;
        unsafe {
            for h in [self.find_edit, self.find_edit_repl] {
                if !h.is_null() {
                    take_orig(h);
                    DestroyWindow(h);
                }
            }
            self.find_edit = std::ptr::null_mut();
            self.find_edit_repl = std::ptr::null_mut();
            if !self.find_popup.is_null() {
                DestroyWindow(self.find_popup);
                self.find_popup = std::ptr::null_mut();
            }
            if let Some(t) = self.active_tab() {
                t.editor.clear_highlights();
            }
        }
        self.layout();
        if let Some(t) = self.active_tab() {
            unsafe { SetFocus(t.editor.hwnd); }
        }
        self.invalidate();
    }

    pub(crate) fn find_needle(&mut self) -> String {
        unsafe {
            let mut buf = [0u16; 512];
            let n = GetWindowTextW(self.find_edit, buf.as_mut_ptr(), buf.len() as i32) as usize;
            String::from_utf16_lossy(&buf[..n])
        }
    }

    pub(crate) fn find_replacement(&mut self) -> String {
        unsafe {
            let mut buf = [0u16; 512];
            let n =
                GetWindowTextW(self.find_edit_repl, buf.as_mut_ptr(), buf.len() as i32) as usize;
            String::from_utf16_lossy(&buf[..n])
        }
    }

    /// 按当前开关刷新"全部高亮"，返回命中数
    pub(crate) fn refresh_find_highlights(&mut self) -> usize {
        if !self.find_visible {
            return 0;
        }
        let needle = self.find_needle();
        let (case, regex) = (self.find_match_case, self.find_regex);
        match self.tabs.get(self.active) {
            Some(t) => t.editor.highlight_all(&needle, case, regex),
            None => 0,
        }
    }

    pub(crate) fn do_find(&mut self) {
        let needle = self.find_needle();
        if needle.is_empty() {
            self.find_failed = false;
            return;
        }
        let (case, regex) = (self.find_match_case, self.find_regex);
        let hits = self.refresh_find_highlights();
        let hit = self
            .active_tab()
            .map(|t| t.editor.find_next_ex(&needle, case, regex))
            .unwrap_or(false);
        if hit {
            self.find_failed = false;
            if let Some(t) = self.active_tab() {
                t.editor.send(editor::SCI_SCROLLCARET, 0, 0);
            }
            self.status = format!("找到：{needle}（共 {hits} 处）");
        } else {
            self.find_failed = true;
            self.status = format!("未找到：{needle}");
        }
        self.invalidate();
    }

    /// 替换当前命中并跳到下一个
    pub(crate) fn do_replace_current(&mut self) {
        let needle = self.find_needle();
        let repl = self.find_replacement();
        if needle.is_empty() {
            return;
        }
        let (case, regex) = (self.find_match_case, self.find_regex);
        let replaced = self
            .active_tab()
            .map(|t| t.editor.replace_current(&needle, &repl, case, regex))
            .unwrap_or(false);
        if replaced {
            let fmt = self.active_tab().map(|t| t.fmt);
            if let (Some(t), Some(f)) = (self.active_tab(), fmt) {
                let len = t.editor.send(editor::SCI_GETLENGTH, 0, 0) as usize;
                t.editor.style_range(0, len, f);
            }
        }
        // 继续找下一个
        self.do_find();
    }

    pub(crate) fn do_replace_all(&mut self) {
        let needle = self.find_needle();
        let repl = self.find_replacement();
        if needle.is_empty() {
            return;
        }
        let (case, regex) = (self.find_match_case, self.find_regex);
        let count = self
            .active_tab()
            .map(|t| t.editor.replace_all_ex(&needle, &repl, case, regex))
            .unwrap_or(0);
        if let Some(t) = self.active_tab() {
            let len = t.editor.send(editor::SCI_GETLENGTH, 0, 0) as usize;
            let fmt = t.fmt;
            t.editor.style_range(0, len, fmt);
            t.editor.clear_highlights();
            self.status = format!("已替换 {count} 处：{needle} → {repl}");
        }
        self.invalidate();
    }

    /// 切换 大小写/正则 开关后刷新高亮
    pub(crate) fn toggle_find_flag(&mut self, which: u8) {
        match which {
            0 => self.find_match_case = !self.find_match_case,
            _ => self.find_regex = !self.find_regex,
        }
        let hits = self.refresh_find_highlights();
        let flag = if which == 0 {
            if self.find_match_case {
                "区分大小写"
            } else {
                "忽略大小写"
            }
        } else if self.find_regex {
            "正则模式"
        } else {
            "普通模式"
        };
        self.status = format!("{flag}（命中 {hits} 处）");
        self.invalidate();
    }

    pub(crate) fn on_sci_notify(&mut self, hwnd: HWND, code: u32, position: isize) {
        let Some(idx) = self.tabs.iter().position(|t| t.editor.hwnd == hwnd) else {
            return;
        };
        match code {
            SCN_MODIFIED => {
                self.preview_text_version += 1;
            }
            SCN_STYLENEEDED => {
                let start = self.tabs[idx].editor.send(editor::SCI_GETENDSTYLED, 0, 0) as usize;
                let end = position as usize;
                if end > start {
                    let fmt = self.tabs[idx].fmt;
                    self.tabs[idx].editor.style_range(start, end, fmt);
                }
            }
            SCN_SAVEPOINTREACHED => {
                self.tabs[idx].dirty = false;
                if idx == self.active {
                    self.sync_window_text();
                }
                self.invalidate();
            }
            SCN_SAVEPOINTLEFT => {
                self.tabs[idx].dirty = true;
                if idx == self.active {
                    self.sync_window_text();
                }
                self.invalidate();
            }
            SCN_UPDATEUI => {
                if idx == self.active {
                    self.tabs[idx].editor.update_braces();
                    self.invalidate_status();
                }
            }
            _ => {}
        }
    }

    pub(crate) fn menu_item_enabled(&self, m: MenuId, i: usize) -> bool {
        let fmt = self.tabs.get(self.active).map(|t| t.fmt);
        let items = if m == MenuId::Format {
            format_menu_items(fmt)
        } else {
            menu_items(m)
        };
        match items[i].1 {
            action @ (Action::JsonFormat | Action::JsonMinify | Action::SqlFormat) => fmt
                .map(|f| format_action_enabled(action, f))
                .unwrap_or(false),
            _ => true,
        }
    }

    /// 菜单项当前是否处于选中态（画 ✓）
    pub(crate) fn menu_item_checked(&self, a: Action) -> bool {
        let enc = self.tabs.get(self.active).map(|t| t.encoding);
        match a {
            Action::Wrap => self.wrap,
            Action::DarkMode => self.dark,
            Action::EncUtf8 => enc == Some(Encoding::Utf8),
            Action::EncGbk => enc == Some(Encoding::Gbk),
            Action::EncUtf16Le => enc == Some(Encoding::Utf16Le),
            Action::EncUtf16Be => enc == Some(Encoding::Utf16Be),
            Action::Font12 => self.font_size == 12,
            Action::Font14 => self.font_size == 14,
            Action::Font16 => self.font_size == 16,
            Action::Font18 => self.font_size == 18,
            Action::Font20 => self.font_size == 20,
            Action::Font24 => self.font_size == 24,
            Action::LineSpacing1 => self.line_spacing == 0,
            Action::LineSpacing15 => self.line_spacing == 1,
            Action::LineSpacing2 => self.line_spacing == 2,
            _ => false,
        }
    }

    pub(crate) fn open_popup(&mut self, m: MenuId) {
        unsafe {
            self.close_popup();
            let items = if m == MenuId::Format {
                format_menu_items(self.tabs.get(self.active).map(|t| t.fmt))
            } else {
                menu_items(m)
            };
            let menu = CreatePopupMenu();
            for (index, (label, action)) in items.iter().enumerate() {
                let command = 5000 + index;
                if *action == Action::Sep {
                    AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
                    continue;
                }
                let text: Vec<u16> = label.encode_utf16().chain(std::iter::once(0)).collect();
                let mut flags = MF_STRING;
                if !self.menu_item_enabled(m, index) {
                    flags |= MF_GRAYED;
                }
                AppendMenuW(menu, flags, command, text.as_ptr());
                if self.menu_item_checked(*action) {
                    CheckMenuItem(menu, command as u32, MF_BYCOMMAND | MF_CHECKED);
                }
            }
            self.popup_menu = Some(m);
            let (client_w, client_h) = self.size();
            let ui = UiLayout::calculate_for_dpi(client_w, client_h, self.dpi, self.find_visible);
            let mut point = POINT {
                x: ui.menu_buttons[menu_index(m)].left,
                y: ui.menu_buttons[menu_index(m)].bottom,
            };
            ClientToScreen(self.hwnd, &mut point);
            let command = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY,
                point.x,
                point.y,
                0,
                self.hwnd,
                std::ptr::null(),
            );
            DestroyMenu(menu);
            self.popup_menu = None;
            if let Some(index) = native_menu_item_index(command as usize, items.len()) {
                let action = items[index].1;
                if action != Action::Sep && self.menu_item_enabled(m, index) {
                    self.run_action(action);
                }
            }
        }
    }

    pub(crate) fn close_popup(&mut self) {
        // 菜单已改为 TrackPopupMenu 模态返回，无需销毁子窗口，仅同步指示状态。
        self.popup_menu = None;
    }

    pub(crate) fn invalidate(&self) {
        // 背景由 paint 统一绘制，禁止系统先擦除客户区，避免 hover 时闪屏。
        unsafe {
            InvalidateRect(self.hwnd, std::ptr::null(), 0);
            if !self.find_popup.is_null() {
                InvalidateRect(self.find_popup, std::ptr::null(), 0);
            }
        }
    }

    pub(crate) fn invalidate_status(&self) {
        let (w, h) = self.size();
        let metrics = UiMetrics::from_dpi(self.dpi);
        let r = RECT {
            left: 0,
            top: h - metrics.status_h,
            right: w,
            bottom: h,
        };
        unsafe {
            InvalidateRect(self.hwnd, &r, 0);
        }
    }

    pub(crate) fn size(&self) -> (i32, i32) {
        let mut r = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        unsafe {
            GetClientRect(self.hwnd, &mut r);
        }
        (r.right, r.bottom)
    }

    fn toggle_preview(&mut self) {
        let is_md = self
            .tabs
            .get(self.active)
            .map(|t| t.fmt == Format::Markdown)
            .unwrap_or(false);
        if !is_md {
            return;
        }
        self.preview_mode = !self.preview_mode;
        if self.preview_mode {
            self.enter_preview();
        } else {
            self.exit_preview();
        }
    }

    fn enter_preview(&mut self) {
        self.rebuild_preview();
        if let Some(t) = self.tabs.get(self.active) {
            unsafe {
                ShowWindow(t.editor.hwnd, 0); // SW_HIDE
            }
        }
        unsafe {
            SetFocus(self.hwnd);
        }
        self.invalidate();
    }

    fn exit_preview(&mut self) {
        if let Some(t) = self.tabs.get(self.active) {
            unsafe {
                ShowWindow(t.editor.hwnd, 5); // SW_SHOW
                SetFocus(t.editor.hwnd);
            }
        }
        self.preview_zoom = None;
        self.invalidate();
    }

    /// 文本版本变化或无缓存时重解析重布局（规则 3.2 数据流）
    pub(crate) fn rebuild_preview(&mut self) {
        let version = self.preview_text_version;
        if let Some(c) = &self.preview_cache {
            if c.text_version == version {
                return;
            }
        }
        let Some(t) = self.tabs.get(self.active) else {
            return;
        };
        let text = t.editor.get_text();
        drop(t);
        let doc = crate::markdown::parse(&text);
        // 先解码本地图片入缓存，再布局（布局期 image_size 读取 images 表）
        for url in crate::markdown::collect_images(&doc) {
            self.decode_image(&url);
        }
        let (w, h) = self.size();
        let ui = UiLayout::calculate_for_dpi(w, h, self.dpi, self.find_visible);
        let m = crate::preview::PreviewMetrics::from_dpi(self.dpi, ui.editor.width());
        let img_map: Vec<(String, (i32, i32))> = crate::markdown::collect_images(&doc)
            .into_iter()
            .filter_map(|url| self.image_size(&url).map(|s| (url, s)))
            .collect();
        let measure = |s: &str, f: &crate::dwrite::MdFont, max: i32| {
            crate::dwrite::md_measure(s, *f, max).unwrap_or((
                (s.chars().count() as i32) * 8,
                f.px as i32 * 2,
            ))
        };
        let img_size = |url: &str| img_map.iter().find(|(u, _)| u == url).map(|(_, s)| *s);
        let laid = crate::preview::layout(&doc, &m, &measure, &img_size);
        self.preview_scroll_y = self.preview_scroll_y.min(laid.height.max(1));
        self.preview_cache = Some(PreviewState {
            text_version: version,
            doc,
            laid,
        });
    }

    /// 图片尺寸（布局期查询；本地相对 tab 目录解析，http 一律 None 占位）
    pub(crate) fn image_size(&self, url: &str) -> Option<(i32, i32)> {
        if url.starts_with("http://") || url.starts_with("https://") {
            return None; // P1 范围声明：远程图片占位
        }
        let path = self.resolve_image_path(url)?;
        for (p, _, w, h) in &self.images {
            if *p == path {
                return Some((*w, *h));
            }
        }
        None
    }

    fn resolve_image_path(&self, url: &str) -> Option<PathBuf> {
        let p = PathBuf::from(url.trim_start_matches("./"));
        if p.is_absolute() {
            return Some(p);
        }
        let dir = self.tabs.get(self.active)?.path.as_ref()?.parent()?.to_path_buf();
        Some(dir.join(p))
    }

    /// 解码本地图片并缓存（GDI+）；已缓存则跳过
    pub(crate) fn decode_image(&mut self, url: &str) {
        if url.starts_with("http://") || url.starts_with("https://") {
            return;
        }
        let Some(path) = self.resolve_image_path(url) else {
            return;
        };
        if self.images.iter().any(|(p, _, _, _)| *p == path) {
            return;
        }
        if !path.is_file() {
            return;
        }
        unsafe {
            use crate::ffi::*;
            use std::os::windows::ffi::OsStrExt;
            let mut bmp: *mut std::ffi::c_void = std::ptr::null_mut();
            let wstr: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
            if GdipCreateBitmapFromFile(wstr.as_ptr(), &mut bmp) == 0 && !bmp.is_null() {
                let mut w: u32 = 0;
                let mut h: u32 = 0;
                GdipGetImageWidth(bmp, &mut w);
                GdipGetImageHeight(bmp, &mut h);
                if w > 0 && h > 0 {
                    self.images
                        .push((path.to_string_lossy().into_owned(), bmp as isize, w as i32, h as i32));
                } else {
                    GdipDisposeImage(bmp);
                }
            }
        }
    }

    /// 预览态滚轮滚动（规格 5.4）
    pub(crate) fn preview_scroll(&mut self, delta: i32) {
        let Some(c) = &self.preview_cache else {
            return;
        };
        let (w, h) = self.size();
        let ui = UiLayout::calculate_for_dpi(w, h, self.dpi, self.find_visible);
        let vh = ui.editor.height();
        let step = 3 * ((13.5 * self.dpi.max(96) as f32 / 96.0 * 1.65) as i32); // 3 行
        self.preview_scroll_y = (self.preview_scroll_y - (delta / 120) * step)
            .max(0)
            .min((c.laid.height - vh).max(0));
        self.invalidate();
    }

    /// 预览命中：屏幕坐标 → 文档坐标 → 最近命中的 HitTarget
    fn preview_hit(&self, x: i32, y: i32) -> Option<crate::preview::HitTarget> {
        let c = self.preview_cache.as_ref()?;
        let (w, h) = self.size();
        let ui = UiLayout::calculate_for_dpi(w, h, self.dpi, self.find_visible);
        if !ui.editor.contains(x, y) {
            return None;
        }
        let vy = y - ui.editor.top + self.preview_scroll_y; // hit 矩形用文档坐标
        for hit in &c.laid.hits {
            if x >= hit.rect.left
                && x <= hit.rect.right
                && vy >= hit.rect.top
                && vy <= hit.rect.bottom
            {
                return Some(hit.target.clone());
            }
        }
        None
    }

    /// 预览命中链接的屏幕坐标矩形（供油漆层高亮）
    fn preview_hit_rect(&self, x: i32, y: i32) -> Option<RECT> {
        let c = self.preview_cache.as_ref()?;
        let (w, h) = self.size();
        let ui = UiLayout::calculate_for_dpi(w, h, self.dpi, self.find_visible);
        let vy = y - ui.editor.top + self.preview_scroll_y;
        for hit in &c.laid.hits {
            if matches!(hit.target, crate::preview::HitTarget::Link { .. })
                && x >= hit.rect.left
                && x <= hit.rect.right
                && vy >= hit.rect.top
                && vy <= hit.rect.bottom
            {
                return Some(rect(
                    hit.rect.left,
                    hit.rect.top - self.preview_scroll_y + ui.editor.top,
                    hit.rect.right,
                    hit.rect.bottom - self.preview_scroll_y + ui.editor.top,
                ));
            }
        }
        None
    }

    /// 任务勾选回写（规格 6.2）：[ ] ↔ [x]，SCN_MODIFIED 触发重建
    fn toggle_task(&mut self, src_line: usize) {
        let Some(t) = self.tabs.get(self.active) else {
            return;
        };
        let text = t.editor.get_text();
        let Some(range) = crate::markdown::task_span(&text, src_line) else {
            return;
        };
        let checked = &text[range.clone()] == "[x]";
        let repl = if checked { "[ ]" } else { "[x]" };
        if let Some(t) = self.tabs.get(self.active) {
            t.editor.replace_range(range.start, range.end, repl);
        }
        self.rebuild_preview();
        self.invalidate();
    }

    pub(crate) fn layout(&mut self) {
        let (w, h) = self.size();
        let ui = UiLayout::calculate_for_dpi_with_find_offset(
            w,
            h,
            self.dpi,
            self.find_visible,
            self.find_popup_offset,
        );
        let line_spacing = LINE_SPACING_STEPS[self.line_spacing] as isize;
        if let Some(t) = self.active_tab() {
            let r = ui.editor;
            unsafe {
                MoveWindow(t.editor.hwnd, r.left, r.top, r.width(), r.height(), 1);
            }
            t.editor.set_line_spacing(line_spacing);
        }
        if self.find_visible && !self.find_edit.is_null() {
            let Some(find) = ui.find else { return };
            let panel = find.rect;
            unsafe {
                let mut origin = POINT {
                    x: panel.left,
                    y: panel.top,
                };
                ClientToScreen(self.hwnd, &mut origin);
                MoveWindow(
                    self.find_popup,
                    origin.x,
                    origin.y,
                    panel.width(),
                    panel.height(),
                    1,
                );
                let r = find.input;
                // EDIT 内缩垂直居中：上下留 padding，文字垂直居中且不压边框
                let pad = (5.0 * self.dpi as f32 / 96.0).round() as i32;
                let eh = (r.height() - 2 * pad).max(16);
                let ey = r.top + (r.height() - eh) / 2;
                // 水平同样内缩：EDIT 无 WS_BORDER、背景不透明，横贯会盖住主窗口绘制的左右边框线，
                // 因此左右各收进 pad_h，让圆角边框线保留在 EDIT 之外可见。
                let pad_h = (2.0 * self.dpi as f32 / 96.0).round() as i32;
                let ew = (r.width() - 2 * pad_h).max(16);
                let ex = r.left + (r.width() - ew) / 2;
                MoveWindow(
                    self.find_edit,
                    ex - panel.left,
                    ey - panel.top,
                    ew,
                    eh,
                    1,
                );
            }
            if !self.find_edit_repl.is_null() {
                let r2 = find.input_repl;
                let pad = (5.0 * self.dpi as f32 / 96.0).round() as i32;
                let eh = (r2.height() - 2 * pad).max(16);
                let ey = r2.top + (r2.height() - eh) / 2;
                let pad_h = (2.0 * self.dpi as f32 / 96.0).round() as i32;
                let ew = (r2.width() - 2 * pad_h).max(16);
                let ex = r2.left + (r2.width() - ew) / 2;
                unsafe {
                    MoveWindow(
                        self.find_edit_repl,
                        ex - panel.left,
                        ey - panel.top,
                        ew,
                        eh,
                        1,
                    );
                }
            }
        }
        // 预览态：视口宽变化需重新布局（清缓存强制重建，滚动归零可接受）
        if self.preview_mode {
            self.preview_cache = None;
            self.rebuild_preview();
        }
    }

    pub(crate) fn status_text(&self) -> (String, String, String, String, String, String) {
        match self.tabs.get(self.active) {
            Some(t) => {
                let (line, col) = t.editor.caret_pos();
                let size = t.editor.send(editor::SCI_GETLENGTH, 0, 0) as usize;
                let size_s = if size >= 1024 * 1024 {
                    format!("{:.1} MB", size as f64 / 1048576.0)
                } else if size >= 1024 {
                    format!("{:.1} KB", size as f64 / 1024.0)
                } else {
                    format!("{size} B")
                };
                (
                    t.fmt.name().to_string(),
                    t.encoding.name().to_string(),
                    format!("行 {line} : 列 {col}"),
                    size_s,
                    if t.read_only { "只读" } else { "" }.to_string(),
                    if self.wrap {
                        "自动换行"
                    } else {
                        "不换行"
                    }
                    .to_string(),
                )
            }
            None => (
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
            ),
        }
    }
}

pub(crate) fn appdata_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|base| PathBuf::from(base).join("CrabPad"))
}

pub(crate) fn settings_path() -> Option<PathBuf> {
    appdata_dir().map(|d| d.join("settings.ini"))
}

pub(crate) fn backup_dir() -> Option<PathBuf> {
    appdata_dir().map(|d| d.join("backup"))
}

#[allow(clippy::type_complexity)]
pub(crate) fn load_settings() -> (
    i32,
    i32,
    i32,
    i32,
    bool,
    i32,
    bool,
    usize,
    bool,
    Vec<String>,
) {
    let mut out = (0, 0, 1100, 760, false, 14, true, 1, false, Vec::new());
    let Some(path) = settings_path() else {
        return out;
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return out;
    };
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let (k, v) = (k.trim(), v.trim());
        match k {
            "x" => {
                if let Ok(n) = v.parse() {
                    out.0 = n
                }
            }
            "y" => {
                if let Ok(n) = v.parse() {
                    out.1 = n
                }
            }
            "w" => {
                if let Ok(n) = v.parse::<i32>() {
                    if (520..=8192).contains(&n) {
                        out.2 = n
                    }
                }
            }
            "h" => {
                if let Ok(n) = v.parse::<i32>() {
                    if (320..=8192).contains(&n) {
                        out.3 = n
                    }
                }
            }
            "maximized" => out.4 = v == "1",
            "font" => {
                if let Ok(n) = v.parse::<i32>() {
                    if (12..=24).contains(&n) {
                        out.5 = n
                    }
                }
            }
            "wrap" => out.6 = v == "1",
            "spacing" => {
                if let Ok(n) = v.parse::<usize>() {
                    if n < 3 {
                        out.7 = n
                    }
                }
            }
            "dark" => out.8 = v == "1",
            "recent" if !v.is_empty() => out.9.push(v.to_string()),
            _ => {}
        }
    }
    out
}

pub(crate) fn save_settings(app: &App) {
    let Some(dir) = appdata_dir() else { return };
    let _ = std::fs::create_dir_all(&dir);
    let mut s = String::new();
    unsafe {
        if IsZoomed(app.hwnd) == 0 && IsIconic(app.hwnd) == 0 {
            let mut r = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            GetWindowRect(app.hwnd, &mut r);
            s.push_str(&format!(
                "x={}\ny={}\nw={}\nh={}\n",
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top
            ));
        }
    }
    s.push_str(&format!("maximized={}\n", app.maximized as u8));
    s.push_str(&format!(
        "font={}\nwrap={}\nspacing={}\ndark={}\n",
        app.font_size, app.wrap as u8, app.line_spacing, app.dark as u8
    ));
    for p in app.recents.iter().take(6) {
        s.push_str(&format!("recent={}\n", p.display()));
    }
    if let Some(path) = settings_path() {
        let _ = std::fs::write(path, s);
    }
}

pub(crate) fn sanitize_filename(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

impl App {
    /// 定时自动备份未保存文档（崩溃保护）
    pub(crate) fn auto_backup(&self) {
        if !self.tabs.iter().any(|t| t.dirty) {
            return;
        }
        let Some(dir) = backup_dir() else { return };
        let _ = std::fs::create_dir_all(&dir);
        for (i, t) in self.tabs.iter().enumerate() {
            if !t.dirty {
                continue;
            }
            let name = sanitize_filename(&t.title);
            let path = dir.join(format!("{:03}_{}.bak", i, name));
            let _ = std::fs::write(path, t.editor.get_text());
        }
    }

    /// 文档保存后清除对应备份
    pub(crate) fn delete_backup(&self, idx: usize) {
        let Some(dir) = backup_dir() else { return };
        let Some(t) = self.tabs.get(idx) else { return };
        let name = sanitize_filename(&t.title);
        let _ = std::fs::remove_file(dir.join(format!("{:03}_{}.bak", idx, name)));
    }
}

impl App {
    /// 打开"跳转到行"小弹窗（Ctrl+G），编辑区上方居中
    pub(crate) fn open_goto(&mut self) {
        if let Ok(mut guard) = GOTO_STATE.try_lock() {
            if *guard {
                return;
            }
            *guard = true;
        }
        unsafe {
            let (w, h) = self.size();
            let gw = 300.min(w - 40);
            let gh = 130;
            let gx = (w - gw) / 2;
            let gy = ((h - gh) / 2).max(100);
            let popup = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                w!("CrabPadGoto"),
                w!("跳转到行"),
                WS_POPUP | WS_BORDER | WS_CAPTION,
                gx,
                gy,
                gw,
                gh,
                self.hwnd,
                std::ptr::null_mut(),
                self.hinst,
                std::ptr::null(),
            );
            if popup.is_null() {
                if let Ok(mut guard) = GOTO_STATE.try_lock() {
                    *guard = false;
                }
                return;
            }
            self.goto_hwnd = popup;
            SetWindowLongPtrW(popup, GWLP_USERDATA, self.hwnd as isize);
            let hint = CreateWindowExW(
                0,
                w!("STATIC"),
                w!("行号（1 - 总行数）："),
                WS_CHILD | WS_VISIBLE,
                16,
                14,
                gw - 32,
                20,
                popup,
                std::ptr::null_mut(),
                self.hinst,
                std::ptr::null(),
            );
            let edit = CreateWindowExW(
                WS_EX_CLIENTEDGE,
                w!("EDIT"),
                std::ptr::null(),
                WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL as u32,
                14,
                40,
                gw - 28,
                26,
                popup,
                std::ptr::null_mut(),
                self.hinst,
                std::ptr::null(),
            );
            SendMessageW(hint, WM_SETFONT, self.ui_font as WPARAM, 1);
            SendMessageW(edit, WM_SETFONT, self.ui_font as WPARAM, 1);
            SendMessageW(edit, 0x00CC /* EM_LIMITTEXT */, 10, 0);
            let p: WndProc = goto_edit_proc;
            let orig = SetWindowLongPtrW(edit, GWLP_WNDPROC, p as usize as isize);
            set_orig(edit, std::mem::transmute::<isize, WndProc>(orig));
            let foot = CreateWindowExW(
                0,
                w!("STATIC"),
                w!("回车跳转 · Esc 关闭"),
                WS_CHILD | WS_VISIBLE,
                16,
                76,
                gw - 32,
                18,
                popup,
                std::ptr::null_mut(),
                self.hinst,
                std::ptr::null(),
            );
            SendMessageW(foot, WM_SETFONT, self.status_font as WPARAM, 1);
            ShowWindow(popup, SW_SHOW);
            SetFocus(edit);
        }
    }
}

pub(crate) fn window_title_label(title: Option<&str>, dirty: bool) -> String {
    let title = title.filter(|value| !value.is_empty()).unwrap_or("未命名");
    if dirty {
        format!("{} *", title)
    } else {
        title.to_string()
    }
}

pub(crate) fn self_title(app: &App) -> String {
    app.tabs
        .get(app.active)
        .map(|t| window_title_label(Some(&t.title), t.dirty))
        .unwrap_or_else(|| window_title_label(None, false))
}

impl App {
    pub(crate) fn run_command(&mut self, cmd: u16) {
        self.close_popup();
        match cmd {
            1 => self.run_action(Action::New),
            2 => self.run_action(Action::Open),
            3 => self.run_action(Action::Save),
            4 => self.run_action(Action::SaveAs),
            5 => self.run_action(Action::CloseTab),
            6 => self.run_action(Action::Undo),
            7 => self.run_action(Action::Redo),
            8 => self.run_action(Action::Find),
            9 => self.run_action(Action::Quit),
            10 => self.run_action(Action::New), // Ctrl+T
            11 => self.run_action(Action::FontIncr),
            12 => self.run_action(Action::FontDecr),
            13 => self.switch_tab(1),              // Ctrl+Tab
            14 => self.switch_tab(-1),             // Ctrl+Shift+Tab
            15 => self.open_goto(),                // Ctrl+G
            16 => self.run_action(Action::MdPreview), // Ctrl+Shift+P Markdown 预览
            20 => self.open_popup(MenuId::File),   // Alt+F
            21 => self.open_popup(MenuId::Edit),   // Alt+E
            22 => self.open_popup(MenuId::Format), // Alt+O
            23 => self.open_popup(MenuId::View),   // Alt+V
            _ => {}
        }
    }

    /// 标题栏标签溢出：⋯ 弹出隐藏标签菜单
    pub(crate) fn open_title_overflow(&mut self, layout: &TitleTabsLayout) {
        if layout.hidden.is_empty() {
            return;
        }
        unsafe {
            let menu = CreatePopupMenu();
            for (position, index) in layout.hidden.iter().enumerate() {
                let label: Vec<u16> = self.tabs[*index]
                    .title
                    .encode_utf16()
                    .chain(std::iter::once(0))
                    .collect();
                AppendMenuW(menu, MF_STRING, 4000 + position, label.as_ptr());
            }
            let mut pt = POINT {
                x: layout.overflow.left,
                y: layout.overflow.bottom,
            };
            ClientToScreen(self.hwnd, &mut pt);
            let command = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY,
                pt.x,
                pt.y,
                0,
                self.hwnd,
                std::ptr::null(),
            );
            DestroyMenu(menu);
            if command >= 4000 {
                let position = (command - 4000) as usize;
                if let Some(index) = layout.hidden.get(position).copied() {
                    self.active = index;
                    self.show_active_editor();
                    self.layout();
                    self.sync_window_text();
                    self.refresh_find_highlights();
                    self.invalidate();
                }
            }
        }
    }

    pub(crate) fn on_lbuttondown(&mut self, x: i32, y: i32) {
        self.close_popup();
        // 预览态：编辑区命中交给预览交互（最优先，放大层点击任意处关闭）
        let ui_pv = UiLayout::calculate_for_dpi(self.size().0, self.size().1, self.dpi, self.find_visible);
        if self.preview_mode && ui_pv.editor.contains(x, y) {
            if self.preview_zoom.is_some() {
                self.preview_zoom = None;
                self.invalidate();
                return;
            }
            match self.preview_hit(x, y) {
                Some(crate::preview::HitTarget::Link { url }) => {
                    crate::shell_open_url(&url);
                    return;
                }
                Some(crate::preview::HitTarget::Image { url }) => {
                    self.preview_zoom = Some(url);
                    self.invalidate();
                    return;
                }
                Some(crate::preview::HitTarget::Task { src_line, .. }) => {
                    self.toggle_task(src_line);
                    return;
                }
                None => {
                    // 双击空白退出预览：500ms 内同点双击
                    let now = crate::ticks_now();
                    let (t, lx, ly) = self.pv_last_click;
                    if now.wrapping_sub(t) < 500 && (lx - x).abs() < 4 && (ly - y).abs() < 4 {
                        self.run_action(Action::MdPreview);
                    } else {
                        self.pv_last_click = (now, x, y);
                    }
                    return;
                }
            }
        }
        let title_h = UiMetrics::from_dpi(self.dpi).title_h;
        if y < title_h {
            let buttons = UiLayout::calculate_for_dpi(
                self.size().0,
                self.size().1,
                self.dpi,
                self.find_visible,
            )
            .window_buttons;
            if buttons.minimize.contains(x, y) {
                unsafe {
                    ShowWindow(self.hwnd, SW_MINIMIZE);
                }
                return;
            } else if buttons.maximize.contains(x, y) {
                unsafe {
                    ShowWindow(
                        self.hwnd,
                        if self.maximized {
                            SW_RESTORE
                        } else {
                            SW_MAXIMIZE
                        },
                    );
                }
                return;
            } else if buttons.close.contains(x, y) {
                unsafe {
                    SendMessageW(self.hwnd, WM_CLOSE, 0, 0);
                }
                return;
            }
            let tabs = self.title_tabs_layout();
            if tabs.plus.contains(x, y) {
                self.run_action(Action::New);
                return;
            }
            if tabs.overflow.width() > 0 && tabs.overflow.contains(x, y) {
                self.open_title_overflow(&tabs);
                return;
            }
            if let Some(slot) = tabs.visible.iter().find(|s| s.rect.contains(x, y)) {
                let i = slot.index;
                if x >= slot.rect.right - 20 {
                    self.close_tab(i);
                } else if i != self.active {
                    if self.find_visible {
                        self.close_find();
                    }
                    self.active = i;
                    self.show_active_editor();
                    self.layout();
                    self.sync_window_text();
                    self.refresh_find_highlights();
                }
                self.invalidate();
                return;
            }
            return;
        }
        // 工具栏：仅保留菜单按钮
        let ui =
            UiLayout::calculate_for_dpi(self.size().0, self.size().1, self.dpi, self.find_visible);
        if ui.toolbar.contains(x, y) {
            if let Some((i, _)) = ui
                .menu_buttons
                .iter()
                .enumerate()
                .find(|(_, r)| r.contains(x, y))
            {
                let menu = match i {
                    0 => MenuId::File,
                    1 => MenuId::Edit,
                    2 => MenuId::Format,
                    _ => MenuId::View,
                };
                self.open_popup(menu);
                return;
            }
            if ui.pv_toggle.contains(x, y) {
                self.run_action(Action::MdPreview);
                return;
            }
            return;
        }
        // 空状态点击 → 显示编辑区并获焦，进入编辑
        if self.tab_empty() {
            if let Some(t) = self.active_tab() {
                unsafe {
                    ShowWindow(t.editor.hwnd, SW_SHOW);
                    SetFocus(t.editor.hwnd);
                }
            }
            self.invalidate();
        }
    }

    pub(crate) fn on_mousemove(&mut self, x: i32, y: i32) {
        let mut changed = false;
        let (w, h) = self.size();
        let ui = UiLayout::calculate_for_dpi(w, h, self.dpi, self.find_visible);
        // 预览态：编辑区内悬停 → 手型光标 + URL 状态栏 + 链接高亮
        if self.preview_mode && ui.editor.contains(x, y) {
            let hit = self.preview_hit(x, y);
            let url = match &hit {
                Some(crate::preview::HitTarget::Link { url }) => Some(url.clone()),
                _ => None,
            };
            let hand = matches!(
                hit,
                Some(crate::preview::HitTarget::Link { .. }) | Some(crate::preview::HitTarget::Image { .. })
            );
            unsafe {
                SetCursor(if hand {
                    LoadCursorW(std::ptr::null_mut(), IDC_HAND)
                } else {
                    LoadCursorW(std::ptr::null_mut(), IDC_ARROW)
                });
            }
            let new_status = url.map(|u| format!("链接：{u}")).unwrap_or_default();
            if new_status != self.status {
                self.status = new_status;
                self.invalidate_status();
            }
            // 链接高亮矩形（Step 6 绘制用）
            let link_rect = match &hit {
                Some(crate::preview::HitTarget::Link { .. }) => {
                    self.preview_hit_rect(x, y)
                }
                _ => None,
            };
            let same_rect = match (&link_rect, &self.hover_pv_link) {
                (Some(a), Some(b)) => {
                    a.left == b.left && a.top == b.top && a.right == b.right && a.bottom == b.bottom
                }
                (None, None) => true,
                _ => false,
            };
            if !same_rect {
                self.hover_pv_link = link_rect;
                self.invalidate();
            }
            return;
        }
        // Windows 标题栏按钮 hover。
        let buttons = ui.window_buttons;
        let window_button = if buttons.minimize.contains(x, y) {
            Some(0)
        } else if buttons.maximize.contains(x, y) {
            Some(1)
        } else if buttons.close.contains(x, y) {
            Some(2)
        } else {
            None
        };
        if window_button != self.hover_window_button {
            self.hover_window_button = window_button;
            changed = true;
        }
        // 标题栏标签 hover。
        let title_h = UiMetrics::from_dpi(self.dpi).title_h;
        if y < title_h {
            let tabs = self.title_tabs_layout();
            let found = tabs
                .visible
                .iter()
                .find(|s| s.rect.contains(x, y))
                .map(|s| s.index);
            let close = tabs
                .visible
                .iter()
                .find(|s| s.rect.contains(x, y) && x >= s.rect.right - 20)
                .map(|s| s.index);
            let plus = tabs.plus.contains(x, y);
            let overflow = tabs.overflow.width() > 0 && tabs.overflow.contains(x, y);
            if found != self.hover_title_tab
                || close != self.hover_title_close
                || plus != self.hover_title_plus
                || overflow != self.hover_title_overflow
            {
                self.hover_title_tab = found;
                self.hover_title_close = close;
                self.hover_title_plus = plus;
                self.hover_title_overflow = overflow;
                changed = true;
            }
        } else if self.hover_title_tab.is_some()
            || self.hover_title_close.is_some()
            || self.hover_title_plus
            || self.hover_title_overflow
        {
            self.hover_title_tab = None;
            self.hover_title_close = None;
            self.hover_title_plus = false;
            self.hover_title_overflow = false;
            changed = true;
        }
        let hm = ui
            .menu_buttons
            .iter()
            .enumerate()
            .find(|(_, r)| r.contains(x, y))
            .map(|(i, _)| match i {
                0 => MenuId::File,
                1 => MenuId::Edit,
                2 => MenuId::Format,
                _ => MenuId::View,
            });
        if hm != self.hover_menu {
            self.hover_menu = hm;
            changed = true;
        }
        let pv_hover = ui.pv_toggle.contains(x, y);
        if pv_hover != self.hover_pv_toggle {
            self.hover_pv_toggle = pv_hover;
            changed = true;
        }
        if changed {
            self.invalidate();
        }
    }
}

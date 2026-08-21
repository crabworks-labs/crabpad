//! CrabPad v2 —— Scintilla 内核 + 苹果风格 UI（Win32 原生，非浏览器）
//!
//! 设计语言：浅色苹果风（#F5F5F7 灰底、白卡片药丸标签、圆角、蓝色 #007AFF 点缀、
//! Segoe UI 字体、hairline 分隔线），GDI+ 抗锯齿绘制。

// release 不弹 CMD 控制台窗口
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// Win32 回调里大量直接调用 unsafe API，按惯例统一放行（代码本身在 unsafe 函数内）
#![allow(unsafe_op_in_unsafe_fn)]

mod editor;
mod lang;

use std::ffi::c_void;
use std::os::raw::{c_char, c_int};
use std::path::PathBuf;
use std::sync::Mutex;

use editor::Editor;
use lang::{Encoding, Format};
use windows_sys::core::w;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[link(name = "user32")]
unsafe extern "system" {
    fn ClientToScreen(hwnd: HWND, pt: *mut POINT) -> i32;
    fn GetDpiForWindow(hwnd: HWND) -> u32;
    fn SetProcessDpiAwarenessContext(value: isize) -> i32;
    fn UpdateWindow(hwnd: HWND) -> i32;
}

const DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2: isize = -4;

type WndProc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

/// 子类化窗口的原始 wndproc 注册表（单线程应用，安全）
static ORIG: Mutex<Vec<(usize, WndProc)>> = Mutex::new(Vec::new());

fn set_orig(h: HWND, p: WndProc) {
    if let Ok(mut v) = ORIG.lock() {
        v.push((h as usize, p));
    }
}
fn take_orig(h: HWND) -> Option<WndProc> {
    if let Ok(mut v) = ORIG.lock() {
        if let Some(i) = v.iter().position(|(hw, _)| *hw == h as usize) {
            return Some(v.remove(i).1);
        }
    }
    None
}
fn get_orig(h: HWND) -> Option<WndProc> {
    if let Ok(v) = ORIG.lock() {
        return v.iter().find(|(hw, _)| *hw == h as usize).map(|(_, p)| *p);
    }
    None
}

#[link(name = "user32")]
unsafe extern "system" {
    fn SetFocus(hwnd: HWND) -> HWND;
}

// ---------- 颜色（GDI 用 BGR / GDI+ 用 ARGB） ----------
const CHROME: u32 = 0xF7F5F5; // rgb(245,245,247)
const WHITE: u32 = 0xFFFFFF;
const TEXT_C: u32 = 0x1F1D1D; // rgb(29,29,31)
const TEXT2_C: u32 = 0x8B8686; // rgb(134,134,139)
const ACCENT: u32 = 0xFF7A00; // rgb(0,122,255) 苹果蓝
const DANGER: u32 = 0x303BFF; // rgb(255,59,48)

const ARGB_CHROME: u32 = 0xFFF5F5F7;
const ARGB_WHITE: u32 = 0xFFFFFFFF;
const ARGB_HOVER: u32 = 0x14000000;
const ARGB_BORDER: u32 = 0xFFE5E5EA;
const ARGB_ACCENT: u32 = 0xFF007AFF;

// ---------- 布局 ----------
const MENU_H: i32 = 34;
const TAB_H: i32 = 40;
const FIND_H: i32 = 38;
const STATUS_H: i32 = 26;
const TAB_PILL_H: i32 = 30;

const EDIT_MAX: u64 = 16 * 1024 * 1024;

// ---------- 菜单与动作 ----------
#[derive(Clone, Copy, PartialEq, Eq)]
enum MenuId {
    File,
    Edit,
    Format,
    View,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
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
    Sep,
}

const FILE_MENU: &[(&str, Action)] = &[
    ("新建", Action::New),
    ("打开…", Action::Open),
    ("保存", Action::Save),
    ("另存为…", Action::SaveAs),
    ("-", Action::Sep),
    ("关闭标签页", Action::CloseTab),
    ("退出", Action::Quit),
    ("-", Action::Sep),
    ("编码：自动检测", Action::EncAuto),
    ("编码：UTF-8", Action::EncUtf8),
    ("编码：GBK", Action::EncGbk),
    ("编码：UTF-16LE", Action::EncUtf16Le),
    ("编码：UTF-16BE", Action::EncUtf16Be),
];
const EDIT_MENU: &[(&str, Action)] = &[
    ("撤销", Action::Undo),
    ("重做", Action::Redo),
    ("-", Action::Sep),
    ("查找…", Action::Find),
];
const FORMAT_MENU: &[(&str, Action)] = &[
    ("JSON 格式化", Action::JsonFormat),
    ("JSON 压缩", Action::JsonMinify),
    ("SQL 格式化", Action::SqlFormat),
];
const VIEW_MENU: &[(&str, Action)] = &[
    ("自动换行", Action::Wrap),
    ("-", Action::Sep),
    ("字号 12", Action::Font12),
    ("字号 14", Action::Font14),
    ("字号 16", Action::Font16),
    ("字号 18", Action::Font18),
    ("字号 20", Action::Font20),
    ("字号 24", Action::Font24),
];

fn menu_items(m: MenuId) -> &'static [(&'static str, Action)] {
    match m {
        MenuId::File => FILE_MENU,
        MenuId::Edit => EDIT_MENU,
        MenuId::Format => FORMAT_MENU,
        MenuId::View => VIEW_MENU,
    }
}

fn menu_label(m: MenuId) -> &'static str {
    match m {
        MenuId::File => "文件",
        MenuId::Edit => "编辑",
        MenuId::Format => "格式",
        MenuId::View => "视图",
    }
}

fn menu_index(m: MenuId) -> usize {
    match m {
        MenuId::File => 0,
        MenuId::Edit => 1,
        MenuId::Format => 2,
        MenuId::View => 3,
    }
}

// ---------- Scintilla 通知 ----------
#[repr(C)]
struct SciNotifyHeader {
    hwnd_from: *mut c_void,
    id_from: usize,
    code: u32,
}

#[repr(C)]
#[allow(dead_code)]
struct SCNotification {
    nmhdr: SciNotifyHeader,
    position: isize,
    ch: c_int,
    modifiers: c_int,
    modification_type: c_int,
    text: *const c_char,
    length: isize,
    lines_added: isize,
    message: c_int,
    w_param: usize,
    l_param: isize,
    line: isize,
    fold_level_now: c_int,
    fold_level_prev: c_int,
    margin: c_int,
    list_type: c_int,
    x: c_int,
    y: c_int,
    token: c_int,
    annotation_lines_added: isize,
    updated: c_int,
    list_completion_method: c_int,
    character_source: c_int,
}

const SCN_STYLENEEDED: u32 = 2000;
const SCN_SAVEPOINTREACHED: u32 = 2002;
const SCN_SAVEPOINTLEFT: u32 = 2003;
const SCN_UPDATEUI: u32 = 2007;

// ---------- FFI ----------
#[link(name = "gdiplus")]
unsafe extern "system" {
    fn GdiplusStartup(token: *mut usize, input: *const GdiplusStartupInput, output: *mut *mut c_void) -> c_int;
    fn GdiplusShutdown(token: usize);
    fn GdipCreateFromHDC(hdc: HDC, graphics: *mut *mut c_void) -> c_int;
    fn GdipDeleteGraphics(graphics: *mut c_void) -> c_int;
    fn GdipCreateSolidFill(color: u32, brush: *mut *mut c_void) -> c_int;
    fn GdipDeleteBrush(brush: *mut c_void) -> c_int;
    fn GdipCreatePen1(color: u32, width: f32, unit: c_int, pen: *mut *mut c_void) -> c_int;
    fn GdipDeletePen(pen: *mut c_void) -> c_int;
    fn GdipDrawLine(g: *mut c_void, pen: *mut c_void, x1: f32, y1: f32, x2: f32, y2: f32) -> c_int;
    fn GdipCreatePath(brush_mode: c_int, path: *mut *mut c_void) -> c_int;
    fn GdipDeletePath(path: *mut c_void) -> c_int;
    fn GdipAddPathArc(path: *mut c_void, x: f32, y: f32, w: f32, h: f32, start: f32, sweep: f32) -> c_int;
    fn GdipClosePathFigure(path: *mut c_void) -> c_int;
    fn GdipFillPath(g: *mut c_void, brush: *mut c_void, path: *mut c_void) -> c_int;
    fn GdipDrawPath(g: *mut c_void, pen: *mut c_void, path: *mut c_void) -> c_int;
}

#[repr(C)]
struct GdiplusStartupInput {
    gdiplus_version: u32,
    debug_event_callback: *mut c_void,
    suppress_background_thread: i32,
    suppress_external_codecs: i32,
}

#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmSetWindowAttribute(hwnd: HWND, attr: u32, value: *const c_void, size: u32) -> i32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn DragAcceptFiles(hwnd: HWND, accept: i32);
    fn DragQueryFileW(hdrop: *mut c_void, file: u32, buf: *mut u16, size: u32) -> u32;
    fn DragFinish(hdrop: *mut c_void);
}

#[link(name = "scintilla", kind = "static")]
unsafe extern "C" {
    fn Scintilla_RegisterClasses(hInstance: *mut c_void) -> c_int;
}

const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
const DWMWCP_ROUND: i32 = 2;

// ---------- GDI+ 小封装 ----------
struct Gfx {
    g: *mut c_void,
}

impl Gfx {
    fn from_hdc(hdc: HDC) -> Option<Gfx> {
        let mut g: *mut c_void = std::ptr::null_mut();
        unsafe {
            if GdipCreateFromHDC(hdc, &mut g) == 0 {
                Some(Gfx { g })
            } else {
                None
            }
        }
    }
    /// 圆角矩形路径（GDI+ 扁平 API 无圆角矩形，用 4 段圆弧拼）
    fn rounded_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> *mut c_void {
        let mut path: *mut c_void = std::ptr::null_mut();
        unsafe {
            GdipCreatePath(0, &mut path);
            let r = r.min(w / 2.0).min(h / 2.0);
            GdipAddPathArc(path, x, y, r * 2.0, r * 2.0, 180.0, 90.0);
            GdipAddPathArc(path, x + w - r * 2.0, y, r * 2.0, r * 2.0, 270.0, 90.0);
            GdipAddPathArc(path, x + w - r * 2.0, y + h - r * 2.0, r * 2.0, r * 2.0, 0.0, 90.0);
            GdipAddPathArc(path, x, y + h - r * 2.0, r * 2.0, r * 2.0, 90.0, 90.0);
            GdipClosePathFigure(path);
        }
        path
    }
    fn fill_rounded(&self, brush: *mut c_void, x: f32, y: f32, w: f32, h: f32, r: f32) {
        let path = Self::rounded_path(x, y, w, h, r);
        unsafe { GdipFillPath(self.g, brush, path); }
        unsafe { GdipDeletePath(path); }
    }
    fn stroke_rounded(&self, p: *mut c_void, x: f32, y: f32, w: f32, h: f32, r: f32) {
        let path = Self::rounded_path(x, y, w, h, r);
        unsafe { GdipDrawPath(self.g, p, path); }
        unsafe { GdipDeletePath(path); }
    }
    fn line(&self, pen: *mut c_void, x1: f32, y1: f32, x2: f32, y2: f32) {
        unsafe { GdipDrawLine(self.g, pen, x1, y1, x2, y2); }
    }
}

fn solid(color: u32) -> *mut c_void {
    let mut b: *mut c_void = std::ptr::null_mut();
    unsafe { GdipCreateSolidFill(color, &mut b); }
    b
}
fn pen(color: u32, width: f32) -> *mut c_void {
    let mut p: *mut c_void = std::ptr::null_mut();
    unsafe { GdipCreatePen1(color, width, 0, &mut p); }
    p
}

// ---------- 应用状态 ----------
struct Tab {
    path: Option<PathBuf>,
    title: String,
    fmt: Format,
    editor: Editor,
    dirty: bool,
    read_only: bool,
    /// 打开时的原始字节（编码切换时重新解码，解决乱码）
    raw: Vec<u8>,
    /// 当前编码（自动检测或手动选择）
    encoding: Encoding,
    /// 原文件是否带 BOM（保存时保留）
    had_bom: bool,
}

struct App {
    hwnd: HWND,
    hinst: windows_sys::Win32::Foundation::HINSTANCE,
    tabs: Vec<Tab>,
    active: usize,
    ui_font: HFONT,
    status_font: HFONT,
    wrap: bool,
    font_size: i32,
    find_visible: bool,
    find_edit: HWND,
    popup: HWND,
    hover_menu: Option<MenuId>,
    hover_tab: Option<usize>,
    hover_close: Option<usize>,
    hover_find_next: bool,
    hover_find_close: bool,
    status: String,
    _gdi_token: usize,
}

impl App {
    fn active_tab(&mut self) -> Option<&mut Tab> {
        self.tabs.get_mut(self.active)
    }

    fn new_tab(
        &mut self,
        title: String,
        path: Option<PathBuf>,
        fmt: Format,
        text: &str,
        read_only: bool,
        encoding: Encoding,
        raw: Vec<u8>,
        had_bom: bool,
    ) {
        unsafe {
            let Some(editor) = Editor::create(self.hwnd, self.hinst) else { return };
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
                raw,
                encoding,
                had_bom,
            });
            let ed = self.tabs[idx].editor;
            ed.setup_styles(fmt);
            ed.send(editor::SCI_SETREADONLY, if read_only { 1 } else { 0 }, 0);
            ed.send(
                editor::SCI_SETWRAPMODE,
                if self.wrap { editor::SC_WRAP_WORD as usize } else { editor::SC_WRAP_NONE as usize },
                0,
            );
            ed.set_text(text, fmt);
            self.active = idx;
            self.show_active_editor();
            self.layout();
            self.invalidate();
        }
    }

    fn open_path(&mut self, path: PathBuf) {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "未命名".into());
        let fmt = lang::detect(Some(&path));
        match std::fs::metadata(&path) {
            Ok(m) => {
                let read_only = m.len() > EDIT_MAX;
                let bytes = std::fs::read(&path).unwrap_or_default();
                // 自动检测编码（BOM 优先 → chardetng 内容检测），乱码可事后手动切换
                let (enc, had_bom) = Encoding::detect(&bytes);
                let text = enc.decode(&bytes);
                self.new_tab(name, Some(path), fmt, &text, read_only, enc, bytes, had_bom);
            }
            Err(e) => {
                self.status = format!("打开失败：{e}");
                self.invalidate();
            }
        }
    }

    /// 切换/重检编码：从原始字节重新解码（解决乱码）
    fn set_encoding(&mut self, enc: Encoding) {
        let Some(idx) = (self.active < self.tabs.len()).then_some(self.active) else { return };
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

    fn open_dialog(&mut self) {
        if let Some(p) = rfd::FileDialog::new()
            .add_filter("文本", &["txt", "md", "markdown", "json", "log", "sql"])
            .add_filter("所有文件", &["*"])
            .pick_file()
        {
            self.open_path(p);
        }
    }

    fn save_active(&mut self) -> bool {
        let Some(path) = self.active_tab().and_then(|t| t.path.clone()) else {
            return self.save_as();
        };
        self.save_to(path)
    }

    fn save_as(&mut self) -> bool {
        let default_name = self
            .active_tab()
            .map(|t| t.title.clone())
            .unwrap_or_else(|| "未命名.txt".into());
        let Some(p) = rfd::FileDialog::new().set_file_name(&default_name).save_file() else {
            return false;
        };
        self.save_to(p)
    }

    fn save_to(&mut self, path: PathBuf) -> bool {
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
                self.tabs[idx].path = Some(path);
                self.tabs[idx].title = title;
                self.tabs[idx].dirty = false;
                self.tabs[idx].editor.send(editor::SCI_SETSAVEPOINT, 0, 0);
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

    fn close_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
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
        unsafe {
            take_orig(self.tabs[idx].editor.hwnd);
            DestroyWindow(self.tabs[idx].editor.hwnd);
        }
        self.tabs.remove(idx);
        if self.tabs.is_empty() {
            self.new_tab("未命名".into(), None, Format::Plain, "", false, Encoding::Utf8, Vec::new(), false);
        } else if self.active >= self.tabs.len() {
            self.active = self.tabs.len() - 1;
        }
        self.show_active_editor();
        self.layout();
        self.invalidate();
    }

    fn show_active_editor(&mut self) {
        unsafe {
            for (i, t) in self.tabs.iter().enumerate() {
                ShowWindow(t.editor.hwnd, if i == self.active { SW_SHOW } else { SW_HIDE });
            }
        }
    }

    fn run_action(&mut self, a: Action) {
        match a {
            Action::New => self.new_tab("未命名".into(), None, Format::Plain, "", false, Encoding::Utf8, Vec::new(), false),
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
            Action::Find => self.toggle_find(),
            Action::JsonFormat | Action::JsonMinify | Action::SqlFormat => self.format_code(a),
            Action::Wrap => {
                self.wrap = !self.wrap;
                for t in &mut self.tabs {
                    t.editor.send(
                        editor::SCI_SETWRAPMODE,
                        if self.wrap { editor::SC_WRAP_WORD as usize } else { editor::SC_WRAP_NONE as usize },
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
            Action::Font12 | Action::Font14 | Action::Font16 | Action::Font18 | Action::Font20 | Action::Font24 => {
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
            Action::Sep => {}
        }
    }

    fn format_code(&mut self, a: Action) {
        let Some(fmt) = self.active_tab().map(|t| t.fmt) else { return };
        let text = self.active_tab().unwrap().editor.get_text();
        let result = match (a, fmt) {
            (Action::JsonFormat, Format::Json) => lang::format_json(&text),
            (Action::JsonMinify, Format::Json) => lang::minify_json(&text),
            (Action::SqlFormat, Format::Sql) => lang::format_sql(&text),
            _ => return,
        };
        match result {
            Ok(s) => {
                if let Some(t) = self.active_tab() {
                    t.editor.replace_all(&s);
                    let len = t.editor.send(editor::SCI_GETLENGTH, 0, 0) as usize;
                    t.editor.style_range(0, len, t.fmt);
                }
            }
            Err(e) => {
                self.status = e;
                self.invalidate();
            }
        }
    }

    fn toggle_find(&mut self) {
        self.find_visible = !self.find_visible;
        unsafe {
            if self.find_visible {
                self.find_edit = CreateWindowExW(
                    0,
                    w!("EDIT"),
                    std::ptr::null(),
                    WS_CHILD | WS_VISIBLE | WS_BORDER | ES_AUTOHSCROLL as u32,
                    0,
                    0,
                    100,
                    26,
                    self.hwnd,
                    std::ptr::null_mut(),
                    self.hinst,
                    std::ptr::null(),
                );
                let p: WndProc = edit_proc;
                let orig = SetWindowLongPtrW(self.find_edit, GWLP_WNDPROC, p as usize as isize);
                set_orig(self.find_edit, std::mem::transmute::<isize, WndProc>(orig));
                SetWindowLongPtrW(self.find_edit, GWLP_USERDATA, self.hwnd as isize);
                SendMessageW(self.find_edit, WM_SETFONT, self.ui_font as WPARAM, 1);
            } else if !self.find_edit.is_null() {
                take_orig(self.find_edit);
                DestroyWindow(self.find_edit);
                self.find_edit = std::ptr::null_mut();
            }
        }
        self.layout();
        unsafe {
            if self.find_visible {
                SetFocus(self.find_edit);
            } else if let Some(t) = self.active_tab() {
                SetFocus(t.editor.hwnd);
            }
        }
        self.invalidate();
    }

    fn do_find(&mut self) {
        let needle = unsafe {
            let mut buf = [0u16; 512];
            let n = GetWindowTextW(self.find_edit, buf.as_mut_ptr(), buf.len() as i32) as usize;
            String::from_utf16_lossy(&buf[..n])
        };
        if needle.is_empty() {
            return;
        }
        let hit = self.active_tab().map(|t| t.editor.find_next(&needle)).unwrap_or(false);
        if hit {
            if let Some(t) = self.active_tab() {
                t.editor.send(editor::SCI_SCROLLCARET, 0, 0);
            }
            self.status = format!("找到：{needle}");
        } else {
            self.status = format!("未找到：{needle}");
        }
        self.invalidate();
    }

    fn on_sci_notify(&mut self, hwnd: HWND, code: u32, position: isize) {
        let Some(idx) = self.tabs.iter().position(|t| t.editor.hwnd == hwnd) else { return };
        match code {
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
                self.invalidate();
            }
            SCN_SAVEPOINTLEFT => {
                self.tabs[idx].dirty = true;
                self.invalidate();
            }
            SCN_UPDATEUI => {
                if idx == self.active {
                    self.invalidate_status();
                }
            }
            _ => {}
        }
    }

    fn menu_item_enabled(&self, m: MenuId, i: usize) -> bool {
        let fmt = self.tabs.get(self.active).map(|t| t.fmt);
        match menu_items(m)[i].1 {
            Action::JsonFormat | Action::JsonMinify => fmt == Some(Format::Json),
            Action::SqlFormat => fmt == Some(Format::Sql),
            _ => true,
        }
    }

    /// 菜单项当前是否处于选中态（画 ✓）
    fn menu_item_checked(&self, a: Action) -> bool {
        let enc = self.tabs.get(self.active).map(|t| t.encoding);
        match a {
            Action::Wrap => self.wrap,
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
            _ => false,
        }
    }

    fn open_popup(&mut self, m: MenuId) {
        unsafe {
            self.close_popup();
            let items = menu_items(m);
            let item_h = 30;
            let w = 186;
            let h = items.len() as i32 * item_h + 8;
            // 弹出窗口使用屏幕坐标（先转换客户端坐标）
            let mut pt = POINT {
                x: 8 + menu_index(m) as i32 * 64,
                y: MENU_H + 2,
            };
            ClientToScreen(self.hwnd, &mut pt);
            let pw = CreateWindowExW(
                WS_EX_TOPMOST,
                w!("CrabPadMenu"),
                std::ptr::null(),
                WS_POPUP,
                pt.x,
                pt.y,
                w,
                h,
                self.hwnd,
                std::ptr::null_mut(),
                self.hinst,
                std::ptr::null(),
            );
            self.popup = pw;
            let data = Box::into_raw(Box::new(PopupData {
                main_hwnd: self.hwnd,
                menu: m,
                hover: -1,
                item_h,
                w,
            }));
            SetWindowLongPtrW(pw, GWLP_USERDATA, data as isize);
            ShowWindow(pw, SW_SHOW);
            SetFocus(self.hwnd);
        }
    }

    fn close_popup(&mut self) {
        unsafe {
            if !self.popup.is_null() {
                let data = GetWindowLongPtrW(self.popup, GWLP_USERDATA) as *mut PopupData;
                if !data.is_null() {
                    drop(Box::from_raw(data));
                }
                DestroyWindow(self.popup);
            }
            self.popup = std::ptr::null_mut();
        }
    }

    fn invalidate(&self) {
        unsafe { InvalidateRect(self.hwnd, std::ptr::null(), 1); }
    }

    fn invalidate_status(&self) {
        let (w, h) = self.size();
        let r = RECT { left: 0, top: h - STATUS_H, right: w, bottom: h };
        unsafe { InvalidateRect(self.hwnd, &r, 0); }
    }

    fn size(&self) -> (i32, i32) {
        let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        unsafe { GetClientRect(self.hwnd, &mut r); }
        (r.right, r.bottom)
    }

    fn layout(&mut self) {
        let (w, h) = self.size();
        let find_y = MENU_H + TAB_H;
        let editor_y = find_y + if self.find_visible { FIND_H } else { 0 };
        let editor_h = h - editor_y - STATUS_H;
        if let Some(t) = self.active_tab() {
            unsafe { MoveWindow(t.editor.hwnd, 0, editor_y, w, editor_h, 1); }
        }
        if self.find_visible && !self.find_edit.is_null() {
            unsafe { MoveWindow(self.find_edit, 92, find_y + 6, w - 262, 26, 1); }
        }
    }

    fn status_text(&self) -> String {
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
                format!(
                    "{}　{}　行 {line} : 列 {col}　{size_s}{}",
                    t.fmt.name(),
                    t.encoding.name(),
                    if t.read_only { "　只读" } else { "" }
                )
            }
            None => String::new(),
        }
    }
}

// ---------- 弹出菜单数据 ----------
struct PopupData {
    main_hwnd: HWND,
    menu: MenuId,
    hover: i32,
    item_h: i32,
    w: i32,
}

// ---------- 子类化过程 ----------
unsafe extern "system" fn sci_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_NOTIFY {
        let main = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as HWND;
        let app = GetWindowLongPtrW(main, GWLP_USERDATA) as *mut App;
        if !app.is_null() {
            let scn = lp as *const SCNotification;
            let code = (*scn).nmhdr.code;
            let pos = (*scn).position;
            (*app).on_sci_notify(hwnd, code, pos);
        }
    }
    if msg == WM_NCDESTROY {
        take_orig(hwnd);
    }
    match get_orig(hwnd) {
        Some(p) => p(hwnd, msg, wp, lp),
        None => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn edit_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let main = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as HWND;
    match msg {
        WM_KEYDOWN if wp as u32 == 0x0D => {
            let app = GetWindowLongPtrW(main, GWLP_USERDATA) as *mut App;
            if !app.is_null() {
                (*app).do_find();
            }
            0
        }
        WM_KEYDOWN if wp as u32 == 0x1B => {
            let app = GetWindowLongPtrW(main, GWLP_USERDATA) as *mut App;
            if !app.is_null() {
                (*app).toggle_find();
            }
            0
        }
        WM_NCDESTROY => {
            take_orig(hwnd);
            match get_orig(hwnd) {
                Some(p) => p(hwnd, msg, wp, lp),
                None => DefWindowProcW(hwnd, msg, wp, lp),
            }
        }
        _ => match get_orig(hwnd) {
            Some(p) => p(hwnd, msg, wp, lp),
            None => DefWindowProcW(hwnd, msg, wp, lp),
        },
    }
}

unsafe extern "system" fn menu_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let data = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PopupData;
    if data.is_null() {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    match msg {
        WM_MOUSEACTIVATE => 3, // MA_NOACTIVATE
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            let gfx = Gfx::from_hdc(hdc);
            let items = menu_items((*data).menu);
            let cw = (*data).w;
            let item_h = (*data).item_h;
            let ph = items.len() as i32 * item_h + 8;
            if let Some(g) = &gfx {
                let bg = solid(ARGB_CHROME);
                g.fill_rounded(bg, 0.0, 0.0, cw as f32, ph as f32, 10.0);
                GdipDeleteBrush(bg);
                let bd = pen(ARGB_BORDER, 1.0);
                g.stroke_rounded(bd, 0.5, 0.5, cw as f32 - 1.0, (ph - 1) as f32, 10.0);
                GdipDeletePen(bd);
            }
            for (i, (label, action)) in items.iter().enumerate() {
                let y = 4 + i as i32 * item_h;
                let app = GetWindowLongPtrW((*data).main_hwnd, GWLP_USERDATA) as *const App;
                let enabled = !app.is_null()
                    && (*app).menu_item_enabled((*data).menu, i)
                    && *label != "-";
                if *label == "-" {
                    if let Some(g) = &gfx {
                        let sep = pen(ARGB_BORDER, 1.0);
                        g.line(sep, 12.0, (y + item_h / 2) as f32, (cw - 12) as f32, (y + item_h / 2) as f32);
                        GdipDeletePen(sep);
                    }
                    continue;
                }
                if i == (*data).hover as usize && enabled {
                    if let Some(g) = &gfx {
                        let hv = solid(ARGB_HOVER);
                        g.fill_rounded(hv, 6.0, y as f32 + 2.0, (cw - 12) as f32, (item_h - 4) as f32, 6.0);
                        GdipDeleteBrush(hv);
                    }
                }
                // 选中项画 ✓（编码 / 字号 / 自动换行）
                let checked = !app.is_null() && (*app).menu_item_checked(*action);
                let text: String = if checked {
                    format!("✓ {label}")
                } else {
                    (*label).to_string()
                };
                draw_text_rect(
                    hdc,
                    (*app).ui_font,
                    if enabled { TEXT_C } else { TEXT2_C },
                    18,
                    y + 2,
                    cw - 36,
                    item_h - 4,
                    &text,
                );
            }
            if let Some(g) = &gfx {
                GdipDeleteGraphics(g.g);
            }
            EndPaint(hwnd, &ps);
            0
        }
        WM_MOUSEMOVE => {
            let y = (lp & 0xFFFF) as i32;
            let item = (y - 4) / (*data).item_h;
            if item != (*data).hover {
                (*data).hover = item;
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
            0
        }
        WM_LBUTTONUP => {
            let y = (lp & 0xFFFF) as i32;
            let item = (y - 4) / (*data).item_h;
            let items = menu_items((*data).menu);
            if item >= 0 && (item as usize) < items.len() {
                let app = GetWindowLongPtrW((*data).main_hwnd, GWLP_USERDATA) as *mut App;
                if !app.is_null() && (*app).menu_item_enabled((*data).menu, item as usize) {
                    let action = items[item as usize].1;
                    if action != Action::Sep {
                        (*app).close_popup();
                        (*app).run_action(action);
                    }
                }
            }
            0
        }
        WM_KEYDOWN if wp as u32 == 0x1B => {
            let app = GetWindowLongPtrW((*data).main_hwnd, GWLP_USERDATA) as *mut App;
            if !app.is_null() {
                (*app).close_popup();
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

// ---------- 文本绘制 ----------
fn text_width(s: &str, font: HFONT) -> i32 {
    unsafe {
        let hdc = GetDC(std::ptr::null_mut());
        let old = SelectObject(hdc, font);
        let wide: Vec<u16> = s.encode_utf16().collect();
        let mut size = SIZE { cx: 0, cy: 0 };
        GetTextExtentPoint32W(hdc, wide.as_ptr(), wide.len() as i32, &mut size);
        SelectObject(hdc, old);
        ReleaseDC(std::ptr::null_mut(), hdc);
        size.cx
    }
}

fn draw_text_rect(hdc: HDC, font: HFONT, color: u32, x: i32, y: i32, w: i32, h: i32, s: &str) {
    if s.is_empty() {
        return; // 空串直接跳过，避免 DrawTextW 读空 Vec 的悬空指针
    }
    unsafe {
        let old = SelectObject(hdc, font);
        SetBkMode(hdc, 1);
        SetTextColor(hdc, color);
        let wide: Vec<u16> = s.encode_utf16().collect();
        let mut r = RECT { left: x, top: y, right: x + w, bottom: y + h };
        DrawTextW(
            hdc,
            wide.as_ptr(),
            wide.len() as i32,
            &mut r,
            DT_SINGLELINE | DT_VCENTER | DT_LEFT | DT_END_ELLIPSIS,
        );
        SelectObject(hdc, old);
    }
}

// ---------- 主窗口过程 ----------
unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let app = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut App;
    match msg {
        WM_PAINT => {
            if !app.is_null() {
                paint(&mut *app);
            }
            0
        }
        WM_ERASEBKGND => 1,
        WM_SIZE => {
            if !app.is_null() {
                (*app).layout();
                (*app).invalidate();
            }
            0
        }
        WM_COMMAND => {
            if !app.is_null() {
                let cmd = (wp & 0xFFFF) as u16;
                (*app).run_command(cmd);
            }
            0
        }
        WM_LBUTTONDOWN => {
            if !app.is_null() {
                let x = (lp & 0xFFFF) as i32;
                let y = ((lp >> 16) & 0xFFFF) as i32;
                (*app).on_lbuttondown(x, y);
            }
            0
        }
        WM_MOUSEMOVE => {
            if !app.is_null() {
                let x = (lp & 0xFFFF) as i32;
                let y = ((lp >> 16) & 0xFFFF) as i32;
                (*app).on_mousemove(x, y);
            }
            0
        }
        // WM_MOUSELEAVE = 0x02A3（windows-sys 未定义该常量）
        0x02A3 => {
            if !app.is_null() {
                (*app).hover_menu = None;
                (*app).hover_tab = None;
                (*app).hover_close = None;
                (*app).hover_find_next = false;
                (*app).hover_find_close = false;
                (*app).invalidate();
            }
            0
        }
        WM_DROPFILES => {
            if !app.is_null() {
                let hdrop = lp as *mut c_void;
                let count = DragQueryFileW(hdrop, 0xFFFFFFFF, std::ptr::null_mut(), 0);
                for i in 0..count {
                    let mut buf = vec![0u16; 2048];
                    let n = DragQueryFileW(hdrop, i, buf.as_mut_ptr(), buf.len() as u32) as usize;
                    let p = String::from_utf16_lossy(&buf[..n]);
                    (*app).open_path(PathBuf::from(p));
                }
                DragFinish(hdrop);
            }
            0
        }
        WM_SETFOCUS => {
            if !app.is_null() {
                if let Some(t) = (*app).active_tab() {
                    SetFocus(t.editor.hwnd);
                }
            }
            0
        }
        WM_CLOSE => {
            if !app.is_null() {
                let dirty_any = (*app).tabs.iter().any(|t| t.dirty);
                if dirty_any {
                    let r = MessageBoxW(hwnd, w!("有未保存的更改，确定退出？"), w!("CrabPad"), MB_YESNO | MB_ICONWARNING);
                    if r != IDYES {
                        return 0;
                    }
                }
            }
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

impl App {
    fn run_command(&mut self, cmd: u16) {
        let action = match cmd {
            1 => Action::New,
            2 => Action::Open,
            3 => Action::Save,
            4 => Action::SaveAs,
            5 => Action::CloseTab,
            6 => Action::Undo,
            7 => Action::Redo,
            8 => Action::Find,
            9 => Action::Quit,
            _ => return,
        };
        self.close_popup();
        self.run_action(action);
    }

    fn on_lbuttondown(&mut self, x: i32, y: i32) {
        self.close_popup();
        if y < MENU_H {
            let m = ((x - 8) / 64).clamp(0, 3) as usize;
            let menu = match m {
                0 => MenuId::File,
                1 => MenuId::Edit,
                2 => MenuId::Format,
                _ => MenuId::View,
            };
            self.open_popup(menu);
            return;
        }
        if y >= MENU_H && y < MENU_H + TAB_H {
            let mut xpos = 12;
            for (i, _) in self.tabs.iter().enumerate() {
                let tw = self.tab_width(i);
                let x0 = xpos;
                let x1 = xpos + tw;
                if x >= x0 && x < x1 {
                    if x >= x1 - 24 {
                        self.close_tab(i);
                    } else {
                        self.active = i;
                        self.show_active_editor();
                        self.layout();
                    }
                    self.invalidate();
                    return;
                }
                xpos = x1 + 6;
            }
            return;
        }
        if self.find_visible && y >= MENU_H + TAB_H && y < MENU_H + TAB_H + FIND_H {
            let (w, _) = self.size();
            if x >= w - 90 && x < w - 58 {
                self.do_find();
            } else if x >= w - 50 && x < w - 16 {
                self.toggle_find();
            }
            return;
        }
    }

    fn on_mousemove(&mut self, x: i32, y: i32) {
        let mut changed = false;
        let hm = if y < MENU_H { Some(((x - 8) / 64).clamp(0, 3) as usize) } else { None };
        let new_menu = hm.map(|m| match m { 0 => MenuId::File, 1 => MenuId::Edit, 2 => MenuId::Format, _ => MenuId::View });
        if new_menu != self.hover_menu {
            self.hover_menu = new_menu;
            changed = true;
        }
        if y >= MENU_H && y < MENU_H + TAB_H {
            let mut xpos = 12;
            let mut found = None;
            let mut close = None;
            for (i, _) in self.tabs.iter().enumerate() {
                let tw = self.tab_width(i);
                if x >= xpos && x < xpos + tw {
                    found = Some(i);
                    if x >= xpos + tw - 24 {
                        close = Some(i);
                    }
                    break;
                }
                xpos += tw + 6;
            }
            if found != self.hover_tab || close != self.hover_close {
                self.hover_tab = found;
                self.hover_close = close;
                changed = true;
            }
        } else if self.hover_tab.is_some() || self.hover_close.is_some() {
            self.hover_tab = None;
            self.hover_close = None;
            changed = true;
        }
        if self.find_visible && y >= MENU_H + TAB_H && y < MENU_H + TAB_H + FIND_H {
            let (w, _) = self.size();
            let nn = x >= w - 90 && x < w - 58;
            let nc = x >= w - 50 && x < w - 16;
            if nn != self.hover_find_next || nc != self.hover_find_close {
                self.hover_find_next = nn;
                self.hover_find_close = nc;
                changed = true;
            }
        }
        if changed {
            self.invalidate();
        }
    }

    fn tab_width(&self, i: usize) -> i32 {
        let title = &self.tabs[i].title;
        (text_width(title, self.ui_font) + 58).max(90)
    }
}

fn paint(app: &mut App) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(app.hwnd, &mut ps);
        let (w, h) = app.size();
        let bg = CreateSolidBrush(CHROME);
        let r = RECT { left: 0, top: 0, right: w, bottom: h };
        FillRect(hdc, &r, bg);
        DeleteObject(bg);
        let gfx = Gfx::from_hdc(hdc);

        // 菜单行
        for m in 0..4 {
            let menu = match m { 0 => MenuId::File, 1 => MenuId::Edit, 2 => MenuId::Format, _ => MenuId::View };
            let x = 8 + m * 64;
            let hovered = app.hover_menu == Some(menu);
            if hovered {
                if let Some(g) = &gfx {
                    let br = solid(ARGB_HOVER);
                    g.fill_rounded(br, x as f32 + 2.0, 4.0, 60.0, (MENU_H - 8) as f32, 7.0);
                    GdipDeleteBrush(br);
                }
            }
            draw_text_rect(hdc, app.ui_font, TEXT_C, x, 0, 60, MENU_H, menu_label(menu));
        }

        // 标签行（药丸）
        let mut xpos = 12;
        for (i, tab) in app.tabs.iter().enumerate() {
            let tw = app.tab_width(i);
            let x0 = xpos;
            let sel = i == app.active;
            let hovered = app.hover_tab == Some(i);
            let pill_y = MENU_H + 5;
            if sel {
                if let Some(g) = &gfx {
                    let br = solid(ARGB_WHITE);
                    g.fill_rounded(br, x0 as f32, pill_y as f32, tw as f32, TAB_PILL_H as f32, 8.0);
                    GdipDeleteBrush(br);
                    let bd = pen(ARGB_BORDER, 1.0);
                    g.stroke_rounded(bd, x0 as f32 + 0.5, pill_y as f32 + 0.5, tw as f32 - 1.0, (TAB_PILL_H - 1) as f32, 8.0);
                    GdipDeletePen(bd);
                }
            } else if hovered {
                if let Some(g) = &gfx {
                    let br = solid(ARGB_HOVER);
                    g.fill_rounded(br, x0 as f32, pill_y as f32, tw as f32, TAB_PILL_H as f32, 8.0);
                    GdipDeleteBrush(br);
                }
            }
            let color = if tab.dirty { ACCENT } else if sel { TEXT_C } else { TEXT2_C };
            draw_text_rect(hdc, app.ui_font, color, x0 + 12, pill_y, tw - 46, TAB_PILL_H, &tab.title);
            if hovered || sel {
                let close_hover = app.hover_close == Some(i);
                let cx = x0 + tw - 18;
                let cy = pill_y + TAB_PILL_H / 2 - 8;
                if close_hover {
                    if let Some(g) = &gfx {
                        let br = solid(0x1AFF3B30);
                        g.fill_rounded(br, cx as f32 - 2.0, cy as f32 - 2.0, 20.0, 20.0, 6.0);
                        GdipDeleteBrush(br);
                    }
                }
                draw_text_rect(hdc, app.ui_font, if close_hover { DANGER } else { TEXT2_C }, cx, cy, 16, 16, "✕");
            }
            xpos += tw + 6;
        }

        // 查找栏
        if app.find_visible {
            let fy = MENU_H + TAB_H;
            if let Some(g) = &gfx {
                let sep = pen(ARGB_BORDER, 1.0);
                g.line(sep, 0.0, fy as f32 - 0.5, w as f32, fy as f32 - 0.5);
                GdipDeletePen(sep);
            }
            draw_text_rect(hdc, app.ui_font, TEXT2_C, 16, fy, 70, FIND_H, "查找");
            let (fw, _) = (w, h);
            // 下一个按钮（蓝）
            if let Some(g) = &gfx {
                let br = solid(if app.hover_find_next { ARGB_ACCENT } else { 0x33FFFFFF });
                g.fill_rounded(br, (fw - 90) as f32, (fy + 6) as f32, 32.0, 26.0, 7.0);
                GdipDeleteBrush(br);
            }
            draw_text_rect(hdc, app.ui_font, if app.hover_find_next { WHITE } else { TEXT_C }, fw - 90, fy + 6, 32, 26, "下一个");
            if let Some(g) = &gfx {
                let br = solid(if app.hover_find_close { 0x33FF3B30 } else { 0x10FFFFFF });
                g.fill_rounded(br, (fw - 50) as f32, (fy + 6) as f32, 34.0, 26.0, 7.0);
                GdipDeleteBrush(br);
            }
            draw_text_rect(hdc, app.ui_font, if app.hover_find_close { DANGER } else { TEXT2_C }, fw - 50, fy + 6, 34, 26, "关闭");
        }

        // 状态栏
        let sy = h - STATUS_H;
        if let Some(g) = &gfx {
            let sep = pen(ARGB_BORDER, 1.0);
            g.line(sep, 0.0, sy as f32 - 0.5, w as f32, sy as f32 - 0.5);
            GdipDeletePen(sep);
        }
        let mut status = app.status_text();
        if !app.status.is_empty() {
            status = format!("{status}　·　{}", app.status);
        }
        draw_text_rect(hdc, app.status_font, TEXT2_C, 16, sy, w - 32, STATUS_H, &status);

        if let Some(g) = &gfx {
            GdipDeleteGraphics(g.g);
        }
        EndPaint(app.hwnd, &ps);
    }
}

// ---------- 加速键 ----------
const FVIRTKEY: u8 = 0x01;
const FCONTROL: u8 = 0x02;
const FSHIFT: u8 = 0x04;

// ---------- 入口 ----------
fn main() {
    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        // 高 DPI 感知：坐标一致、文字清晰（Per-Monitor V2）
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        Scintilla_RegisterClasses(hinst as *mut c_void);

        let mut token: usize = 0;
        let input = GdiplusStartupInput {
            gdiplus_version: 1,
            debug_event_callback: std::ptr::null_mut(),
            suppress_background_thread: 0,
            suppress_external_codecs: 0,
        };
        GdiplusStartup(&mut token, &input, std::ptr::null_mut());

        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: CreateSolidBrush(CHROME),
            lpszMenuName: std::ptr::null(),
            lpszClassName: w!("CrabPad"),
        };
        RegisterClassW(&wc);
        let wc_menu = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(menu_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: w!("CrabPadMenu"),
        };
        RegisterClassW(&wc_menu);

        let hwnd = CreateWindowExW(
            0,
            w!("CrabPad"),
            w!("CrabPad"),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1100,
            760,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        );

        let corner: i32 = DWMWCP_ROUND;
        DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &corner as *const i32 as *const c_void, 4);

        // 按 DPI 缩放界面字体（清晰 + 坐标一致）
        let dpi = GetDpiForWindow(hwnd).max(96);
        let s = dpi as f32 / 96.0;
        let ui_h = -((14.0 * s).round() as i32);
        let status_h = -((13.0 * s).round() as i32);
        let ui_font = CreateFontW(
            ui_h, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32, CLEARTYPE_QUALITY as u32, (DEFAULT_PITCH | FF_DONTCARE) as u32,
            w!("Segoe UI"),
        );
        let status_font = CreateFontW(
            status_h, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32, CLEARTYPE_QUALITY as u32, (DEFAULT_PITCH | FF_DONTCARE) as u32,
            w!("Segoe UI"),
        );

        let mut app = App {
            hwnd,
            hinst,
            tabs: Vec::new(),
            active: 0,
            ui_font,
            status_font,
            wrap: true,
            font_size: 14,
            find_visible: false,
            find_edit: std::ptr::null_mut(),
            popup: std::ptr::null_mut(),
            hover_menu: None,
            hover_tab: None,
            hover_close: None,
            hover_find_next: false,
            hover_find_close: false,
            status: String::new(),
            _gdi_token: token,
        };
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, &mut app as *mut App as isize);

        DragAcceptFiles(hwnd, 1);

        let accels = [
            ACCEL { fVirt: FVIRTKEY | FCONTROL, key: b'N' as u16, cmd: 1 },
            ACCEL { fVirt: FVIRTKEY | FCONTROL, key: b'O' as u16, cmd: 2 },
            ACCEL { fVirt: FVIRTKEY | FCONTROL, key: b'S' as u16, cmd: 3 },
            ACCEL { fVirt: FVIRTKEY | FCONTROL | FSHIFT, key: b'S' as u16, cmd: 4 },
            ACCEL { fVirt: FVIRTKEY | FCONTROL, key: b'W' as u16, cmd: 5 },
            ACCEL { fVirt: FVIRTKEY | FCONTROL, key: b'Z' as u16, cmd: 6 },
            ACCEL { fVirt: FVIRTKEY | FCONTROL, key: b'Y' as u16, cmd: 7 },
            ACCEL { fVirt: FVIRTKEY | FCONTROL, key: b'F' as u16, cmd: 8 },
            ACCEL { fVirt: FVIRTKEY | FCONTROL, key: b'Q' as u16, cmd: 9 },
        ];
        let hacc = CreateAcceleratorTableW(accels.as_ptr(), accels.len() as i32);

        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd); // 首帧立即绘制，避免黑屏闪烁
        app.new_tab("未命名".into(), None, Format::Plain, "", false, Encoding::Utf8, Vec::new(), false);
        for arg in std::env::args().skip(1) {
            app.open_path(PathBuf::from(arg));
        }
        app.layout();

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            if !hacc.is_null() && TranslateAcceleratorW(hwnd, hacc, &msg) != 0 {
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        DeleteObject(ui_font);
        DeleteObject(status_font);
        if !hacc.is_null() {
            DestroyAcceleratorTable(hacc);
        }
        GdiplusShutdown(token);
    }
}

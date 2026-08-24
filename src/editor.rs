//! Scintilla 编辑器封装：创建/配置、容器词法高亮（复用 lang.rs 分词器）、
//! 读写、搜索、光标位置。大文件/行号/横向滚动/撤销由引擎原生提供。
#![allow(dead_code)] // SCI 常量表保留备查

use crate::lang::{self, Format};
use windows_sys::core::w;
use windows_sys::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;

// ---- SCI_* 消息（仅用到的子集） ----
pub const SCI_SETCODEPAGE: usize = 2037;
pub const SCI_SETTEXT: usize = 2181;
pub const SCI_GETTEXT: usize = 2182;
pub const SCI_GETLENGTH: usize = 2183;
pub const SCI_GETCHARACTERPOINTER: usize = 2525;
pub const SCI_GOTOPOS: usize = 2025;
pub const SCI_GETCURRENTPOS: usize = 2008;
pub const SCI_LINEFROMPOSITION: usize = 2166;
pub const SCI_GETCOLUMN: usize = 2129;
pub const SCI_GETLINECOUNT: usize = 2154;
pub const SCI_GETLINE: usize = 2153;
pub const SCI_LINELENGTH: usize = 2350;
pub const SCI_POSITIONFROMLINE: usize = 2167;
pub const SCI_SETWRAPMODE: usize = 2268;
pub const SCI_SETSCROLLWIDTH: usize = 2274;
pub const SCI_SETSCROLLWIDTHTRACKING: usize = 2516;
pub const SCI_SETMARGINTYPEN: usize = 2240;
pub const SCI_SETMARGINWIDTHN: usize = 2242;
pub const SCI_SETMARGINMASKN: usize = 2244;
pub const SCI_SETMARGINBACKN: usize = 2250;
pub const SCI_SETMARGINLEFT: usize = 2155;
pub const SCI_SETMARGINRIGHT: usize = 2157;
pub const SCI_STYLESETFONT: usize = 2056;
pub const SCI_STYLESETSIZE: usize = 2055;
pub const SCI_STYLEGETSIZE: usize = 2485;
pub const SCI_STYLESETFORE: usize = 2051;
pub const SCI_STYLESETBACK: usize = 2052;
pub const SCI_STYLECLEARALL: usize = 2050;
pub const SCI_SETLEXER: usize = 4001;
pub const SCI_SETSTYLING: usize = 2073;
pub const SCI_STARTSTYLING: usize = 2072;
pub const SCI_GETENDSTYLED: usize = 2030;
pub const SCI_SETSEL: usize = 2160;
pub const SCI_GETSELTEXT: usize = 2161;
pub const SCI_REPLACESEL: usize = 2170;
pub const SCI_BEGINUNDOACTION: usize = 2078;
pub const SCI_ENDUNDOACTION: usize = 2079;
pub const SCI_UNDO: usize = 2176;
pub const SCI_REDO: usize = 2011;
pub const SCI_CANUNDO: usize = 2174;
pub const SCI_CANREDO: usize = 2010;
pub const SCI_EMPTYUNDOBUFFER: usize = 2175;
pub const SCI_SETREADONLY: usize = 2180;
pub const SCI_GETMODIFY: usize = 2177;
pub const SCI_SETSAVEPOINT: usize = 2178;
pub const SCI_SEARCHANCHOR: usize = 2192;
pub const SCI_SEARCHNEXT: usize = 2194;
pub const SCI_SETWRAPSTARTINDENT: usize = 2460;
pub const SCI_SETZOOM: usize = 2373;
pub const SCI_SETEXTRAASCENT: usize = 2526;
pub const SCI_SETEXTRADESCENT: usize = 2527;
pub const SCI_SETSELBACK: usize = 2111;
pub const SCI_SETSELFORE: usize = 2108;
pub const SCI_SETCARETFORE: usize = 2069;
pub const SCI_SETCARETWIDTH: usize = 2186;
pub const SCI_SETBUFFEREDDRAW: usize = 2034;
pub const SCI_SCROLLCARET: usize = 2169;
pub const SCI_GETZOOM: usize = 2374;
pub const SCI_SETCURRENTLINEBACK: usize = 2462;
pub const SCI_SETWHITESPACEFORE: usize = 2088;

pub const SC_MARGIN_NUMBER: isize = 1;
pub const SC_WRAP_NONE: isize = 0;
pub const SC_WRAP_WORD: isize = 1;
pub const SCLEX_CONTAINER: usize = 0;
pub const STYLE_DEFAULT: usize = 32;
pub const STYLE_LINENUMBER: usize = 33;

/// Scintilla 子窗口句柄封装
#[derive(Clone, Copy)]
pub struct Editor {
    pub hwnd: HWND,
}

impl Editor {
    pub fn send(&self, msg: usize, wparam: usize, lparam: isize) -> isize {
        unsafe { SendMessageW(self.hwnd, msg as u32, wparam as WPARAM, lparam as LPARAM) as isize }
    }

    /// 创建子窗口并完成基础配置
    pub fn create(parent: HWND, hinst: windows_sys::Win32::Foundation::HINSTANCE) -> Option<Editor> {
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        unsafe {
            let hwnd = CreateWindowExW(
                0,
                w!("Scintilla"),
                w!("scintilla"),
                WS_CHILD | WS_VISIBLE,
                0,
                0,
                0,
                0,
                parent,
                std::ptr::null_mut(),
                hinst,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                return None;
            }
            let ed = Editor { hwnd };
            ed.send(SCI_SETCODEPAGE, 65001, 0);
            ed.send(SCI_SETSCROLLWIDTH, 1, 0);
            ed.send(SCI_SETSCROLLWIDTHTRACKING, 1, 0);
            ed.send(SCI_SETBUFFEREDDRAW, 1, 0);
            ed.send(SCI_SETCARETWIDTH, 2, 0);
            // 行号栏
            ed.send(SCI_SETMARGINTYPEN, 0, SC_MARGIN_NUMBER);
            ed.send(SCI_SETMARGINMASKN, 0, 0);
            ed.send(SCI_SETMARGINWIDTHN, 0, 46);
            // 编辑区字体（Cascadia Mono 优先，缺失回退 Consolas）
            let font_name = if std::path::Path::new(r"C:\Windows\Fonts\CascadiaMono.ttf").exists()
                || std::path::Path::new(r"C:\Windows\Fonts\CascadiaMonoPL.ttf").exists()
            {
                c"Cascadia Mono"
            } else {
                c"Consolas"
            };
            ed.send(SCI_STYLESETFONT, STYLE_DEFAULT, font_name.as_ptr() as isize);
            ed.send(SCI_STYLESETSIZE, STYLE_DEFAULT, 14);
            ed.send(SCI_STYLECLEARALL, 0, 0);
            Some(ed)
        }
    }

    pub fn set_font(&self, name: &str, size: isize) {
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        self.send(SCI_STYLECLEARALL, 0, 0);
        self.send(SCI_STYLESETFONT, STYLE_DEFAULT, wide.as_ptr() as isize);
        self.set_font_size(size);
    }

    /// 设置字号（磅），作用于全部样式
    pub fn set_font_size(&self, pts: isize) {
        for style in 0..=STYLE_LINENUMBER {
            self.send(SCI_STYLESETSIZE, style, pts);
        }
    }

    pub fn set_line_spacing(&self, extra: isize) {
        self.send(SCI_SETEXTRAASCENT, (extra / 2).max(0) as usize, 0);
        self.send(SCI_SETEXTRADESCENT, (extra - extra / 2).max(0) as usize, 0);
    }

    /// 按当前 DPI 调整行号栏宽度（基准 46px @96dpi）
    pub fn set_margin_width(&self, width: isize) {
        self.send(SCI_SETMARGINWIDTHN, 0, width.max(0));
    }

    /// 主题化编辑器外观（选区/当前行/行号/光标/默认底色）
    pub fn setup_theme(&self, dark: bool) {
        self.send(SCI_STYLECLEARALL, 0, 0);
        let (sel, curline, linenum, margin, caret, back) = if dark {
            // 深色：蓝 32% 选区、深灰当前行
            (0x633F18, 0x2C2C2E, 0x4A4848, 0x1E1E1E, 0x0A84FF, 0x1E1E1E)
        } else {
            // 浅色：苹果淡蓝选区、浅灰当前行
            (0xFFE8D6, 0xF2F0F0, 0xC7C7CC, 0xFFFFFF, 0x007AFF, 0xFFFFFF)
        };
        self.send(SCI_SETSELBACK, 1, sel);
        self.send(SCI_SETSELFORE, 0, 0);
        self.send(SCI_SETCURRENTLINEBACK, 1, curline);
        self.send(SCI_STYLESETFORE, STYLE_LINENUMBER, linenum);
        self.send(SCI_STYLESETBACK, STYLE_LINENUMBER, back);
        self.send(SCI_STYLESETBACK, 0, back);
        self.send(SCI_SETMARGINBACKN, 0, margin);
        self.send(SCI_SETCARETFORE, 0, caret);
    }

    /// 配置语法高亮颜色（按主题），并把词法设为容器模式
    pub fn setup_styles(&self, fmt: Format, dark: bool) {
        let p = if dark { lang::Palette::dark() } else { lang::Palette::light() };
        // Scintilla 颜色为 0xBBGGRR
        let bgr = |c: lang::Rgb| -> isize {
            ((c.2 as isize) << 16) | ((c.1 as isize) << 8) | (c.0 as isize)
        };
        for id in 0..=18usize {
            let color = match id {
                0 => p.default,
                1 => p.string,
                2 => p.number,
                3 => p.key,
                4 => p.keyword,
                5 => p.punct,
                6 => p.comment,
                7 => p.func,
                8 => p.md_heading,
                9 => p.md_code,
                10 => p.md_quote,
                11 => p.md_list,
                12 => p.md_link,
                13 => p.log_error,
                14 => p.log_warn,
                15 => p.log_info,
                16 => p.log_debug,
                17 => p.log_trace,
                _ => p.log_time,
            };
            self.send(SCI_STYLESETFORE, id, bgr(color));
        }
        let _ = fmt;
        self.send(SCI_SETLEXER, SCLEX_CONTAINER, 0);
    }

    /// 容器词法：样式 [start, end) 区间的文本（按行分词，缺口补默认样式）
    pub fn style_range(&self, start: usize, end: usize, fmt: Format) {
        let line_start = self.send(SCI_LINEFROMPOSITION, start, 0) as usize;
        let line_end = self.send(SCI_LINEFROMPOSITION, end, 0) as usize;
        let mut pos = start;
        for line in line_start..=line_end {
            let line_start_pos = self.send(SCI_POSITIONFROMLINE, line, 0) as usize;
            if line_start_pos > pos {
                pos = line_start_pos;
            }
            let len = self.send(SCI_LINELENGTH, line, 0) as usize;
            // 读整行
            let mut buf = vec![0u8; len + 1];
            self.send(SCI_GETLINE, line, buf.as_mut_ptr() as isize);
            let s = String::from_utf8_lossy(&buf[..len]);
            // 生成样式区间（字节偏移），缺口用默认样式补齐
            let mut spans: Vec<(usize, usize, u8)> = lang::style_spans(&s, fmt, false)
                .into_iter()
                .map(|(r, id)| (r.start.min(len), r.end.min(len), id))
                .collect();
            spans.push((len, len, 0)); // 哨兵
            self.send(SCI_STARTSTYLING, pos, 0xFF);
            let mut prev_end = 0usize;
            for (st, en, id) in spans {
                if st > prev_end {
                    self.send(SCI_SETSTYLING, st - prev_end, 0);
                }
                if en > st {
                    self.send(SCI_SETSTYLING, en - st, id as isize);
                }
                prev_end = prev_end.max(en);
            }
            if prev_end < len {
                self.send(SCI_SETSTYLING, len - prev_end, 0);
            }
            pos += len;
        }
    }

    /// 载入文本（着色按需由 SCN_STYLENEEDED 驱动，避免大文件打开卡顿）
    pub fn set_text(&self, text: &str, _fmt: Format) {
        let c = std::ffi::CString::new(text).unwrap_or_default();
        self.send(SCI_SETTEXT, 0, c.as_ptr() as isize);
        self.send(SCI_EMPTYUNDOBUFFER, 0, 0);
        self.send(SCI_SETSAVEPOINT, 0, 0);
        self.send(SCI_GOTOPOS, 0, 0);
    }

    /// 取出全部文本（零拷贝取指针，复制到 String）
    pub fn get_text(&self) -> String {
        let len = self.send(SCI_GETLENGTH, 0, 0) as usize;
        let ptr = self.send(SCI_GETCHARACTERPOINTER, 0, 0) as *const u8;
        if ptr.is_null() || len == 0 {
            return String::new();
        }
        unsafe {
            let slice = std::slice::from_raw_parts(ptr, len);
            String::from_utf8_lossy(slice).into_owned()
        }
    }

    /// 撤销/重做/脏标记
    pub fn undo(&self) {
        self.send(SCI_UNDO, 0, 0);
    }
    pub fn redo(&self) {
        self.send(SCI_REDO, 0, 0);
    }
    pub fn can_undo(&self) -> bool {
        self.send(SCI_CANUNDO, 0, 0) != 0
    }
    pub fn can_redo(&self) -> bool {
        self.send(SCI_CANREDO, 0, 0) != 0
    }
    pub fn dirty(&self) -> bool {
        self.send(SCI_GETMODIFY, 0, 0) != 0
    }

    /// 光标 (行, 列)，1-based
    pub fn caret_pos(&self) -> (usize, usize) {
        let pos = self.send(SCI_GETCURRENTPOS, 0, 0) as usize;
        let line = self.send(SCI_LINEFROMPOSITION, pos, 0) as usize + 1;
        let col = self.send(SCI_GETCOLUMN, pos, 0) as usize + 1;
        (line, col)
    }

    /// 查找下一个（从当前位置向后，循环）；命中则选中
    pub fn find_next(&self, needle: &str) -> bool {
        if needle.is_empty() {
            return false;
        }
        let mut nbuf: Vec<u16> = needle.encode_utf16().collect();
        nbuf.push(0);
        let ptr = nbuf.as_ptr() as isize;
        let start = self.send(SCI_GETCURRENTPOS, 0, 0) as usize;
        self.send(SCI_SEARCHANCHOR, start, 0);
        let hit = self.send(SCI_SEARCHNEXT, 0, ptr);
        if hit >= 0 {
            self.select_range(hit as usize, needle.len());
            return true;
        }
        // 循环回绕
        self.send(SCI_SEARCHANCHOR, 0, 0);
        let hit = self.send(SCI_SEARCHNEXT, 0, ptr);
        if hit >= 0 {
            self.select_range(hit as usize, needle.len());
            return true;
        }
        false
    }

    fn select_range(&self, start: usize, len: usize) {
        self.send(SCI_SETSEL, start, (start + len) as isize);
    }

    /// 替换选中文本（保留撤销）
    pub fn replace_selection(&self, text: &str) {
        let c = std::ffi::CString::new(text).unwrap_or_default();
        self.send(SCI_BEGINUNDOACTION, 0, 0);
        self.send(SCI_REPLACESEL, 0, c.as_ptr() as isize);
        self.send(SCI_ENDUNDOACTION, 0, 0);
    }

    /// 整文替换（保留撤销）
    pub fn replace_all(&self, text: &str) {
        let len = self.send(SCI_GETLENGTH, 0, 0) as usize;
        self.send(SCI_BEGINUNDOACTION, 0, 0);
        self.send(SCI_SETSEL, 0, len as isize);
        let c = std::ffi::CString::new(text).unwrap_or_default();
        self.send(SCI_REPLACESEL, 0, c.as_ptr() as isize);
        self.send(SCI_ENDUNDOACTION, 0, 0);
    }
}

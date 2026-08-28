//! Scintilla 编辑器封装：创建/配置、容器词法高亮（复用 lang.rs 分词器）、
//! 读写、搜索、光标位置。大文件/行号/横向滚动/撤销由引擎原生提供。
#![allow(dead_code)] // SCI 常量表保留备查

use crate::lang::{self, Format};
use windows_sys::core::w;
use windows_sys::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;

// ---- SCI_* 消息（仅用到的子集） ----
pub const SCI_SETTECHNOLOGY: usize = 2630;
pub const SC_TECHNOLOGY_DIRECTWRITE: isize = 1;
pub const SCI_SETCODEPAGE: usize = 2037;
pub const SCI_SETTEXT: usize = 2181;
pub const SCI_GETTEXT: usize = 2182;
pub const SCI_COPY: usize = 2178;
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

// ---- 搜索/替换（target 系列，支持大小写与正则标志） ----
pub const SCI_SETSEARCHFLAGS: usize = 2198;
pub const SCI_SETTARGETRANGE: usize = 2686;
pub const SCI_SETTARGETSTART: usize = 2190;
pub const SCI_SETTARGETEND: usize = 2192;
pub const SCI_SEARCHINTARGET: usize = 2197;
pub const SCI_GETTARGETSTART: usize = 2191;
pub const SCI_GETTARGETEND: usize = 2193;
pub const SCI_REPLACETARGET: usize = 2194;
pub const SCI_REPLACETARGETRE: usize = 2195;
pub const SCFIND_MATCHCASE: usize = 4;
pub const SCFIND_REGEXP: usize = 0x0020_0000;
// ---- 命中高亮（indicator） ----
pub const SCI_INDICSETSTYLE: usize = 2080;
pub const SCI_INDICSETFORE: usize = 2082;
pub const SCI_INDICSETALPHA: usize = 2408;
pub const SCI_INDICATORFILLRANGE: usize = 2616;
pub const SCI_INDICATORCLEARRANGE: usize = 2617;
pub const INDIC_ROUNDBOX: isize = 7;
// ---- 括号匹配 / 缩进参考线 / 跳行 ----
pub const SCI_BRACEHIGHLIGHT: usize = 2498;
pub const SCI_BRACEBADLIGHT: usize = 2499;
pub const SCI_BRACEMATCH: usize = 2353;
pub const SCI_GETCHARAT: usize = 2007;
pub const SCI_SETINDENTATIONGUIDES: usize = 2126;
pub const SC_IV_LOOKBOTH: isize = 3;
pub const SCI_GOTOLINE: usize = 2028;

/// Scintilla 子窗口句柄封装
#[derive(Clone, Copy)]
pub struct Editor {
    pub hwnd: HWND,
}

impl Editor {
    pub fn send(&self, msg: usize, wparam: usize, lparam: isize) -> isize {
        unsafe { SendMessageW(self.hwnd, msg as u32, wparam as WPARAM, lparam as LPARAM) as isize }
    }

    /// 替换 [start, end) 字节范围的文本（任务勾选回写用，走 SCI 目标替换）
    pub fn replace_range(&self, start: usize, end: usize, text: &str) {
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        self.send(SCI_SETTARGETSTART, start, 0);
        self.send(SCI_SETTARGETEND, end, 0);
        self.send(SCI_REPLACETARGET, wide.len() - 1, wide.as_ptr() as isize);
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
            // DirectWrite 渲染：ClearType 抗锯齿 + 亚像素定位（须在载入文本/样式前设置）
            ed.send(SCI_SETTECHNOLOGY, SC_TECHNOLOGY_DIRECTWRITE as usize, 0);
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
            ed.set_indent_guides(true);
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

    /// 取出全部文本（通过 Scintilla 缓冲区接口，避免字符指针失效）
    pub fn get_text(&self) -> String {
        let len = self.send(SCI_GETLENGTH, 0, 0) as usize;
        if len == 0 {
            return String::new();
        }
        let mut buf = vec![0u8; len + 1];
        self.send(SCI_GETTEXT, buf.len(), buf.as_mut_ptr() as isize);
        let end = buf.iter().position(|&b| b == 0).unwrap_or(len);
        String::from_utf8_lossy(&buf[..end]).into_owned()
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

    /// 查找下一个（从当前位置向后，循环）；命中则选中。
    /// needle 按 UTF-8 传递（Scintilla 代码页 65001），case/regex 为搜索标志。
    pub fn find_next_ex(&self, needle: &str, case: bool, regex: bool) -> bool {
        if needle.is_empty() {
            return false;
        }
        let flags = (if case { SCFIND_MATCHCASE } else { 0 }) | (if regex { SCFIND_REGEXP } else { 0 });
        self.send(SCI_SETSEARCHFLAGS, flags, 0);
        let c = std::ffi::CString::new(needle).unwrap_or_default();
        let ptr = c.as_ptr() as isize;
        let len = self.send(SCI_GETLENGTH, 0, 0);
        let sel_end = self.send(SCI_GETTARGETEND, 0, 0); // 占位，实际用当前光标
        let _ = sel_end;
        let cur = self.send(SCI_GETCURRENTPOS, 0, 0);
        // 先从光标向后找，找不到再回绕到开头
        self.send(SCI_SETTARGETRANGE, cur as usize, len);
        let mut hit = self.send(SCI_SEARCHINTARGET, c.as_bytes().len(), ptr);
        if hit < 0 {
            self.send(SCI_SETTARGETRANGE, 0, len);
            hit = self.send(SCI_SEARCHINTARGET, c.as_bytes().len(), ptr);
        }
        if hit >= 0 {
            let start = self.send(SCI_GETTARGETSTART, 0, 0);
            let end = self.send(SCI_GETTARGETEND, 0, 0);
            self.send(SCI_SETSEL, start as usize, end);
            true
        } else {
            false
        }
    }

    /// 兼容旧签名：不区分大小写的普通查找
    pub fn find_next(&self, needle: &str) -> bool {
        self.find_next_ex(needle, false, false)
    }

    /// 替换当前命中（选中区间即命中）并跳到下一个；返回是否发生了替换
    pub fn replace_current(&self, needle: &str, repl: &str, case: bool, regex: bool) -> bool {
        let (start, end) = self.selection_range();
        if start == end {
            // 无选中：先找下一个供用户确认
            return false;
        }
        let flags = (if case { SCFIND_MATCHCASE } else { 0 }) | (if regex { SCFIND_REGEXP } else { 0 });
        self.send(SCI_SETSEARCHFLAGS, flags, 0);
        // 校验选中文本确实匹配 needle
        let sel_text = self.selection_text();
        let matched = if regex {
            // 用 target 搜索验证：把目标设为选区本身
            self.send(SCI_SETTARGETRANGE, start as usize, end);
            let c = std::ffi::CString::new(needle).unwrap_or_default();
            self.send(SCI_SEARCHINTARGET, c.as_bytes().len(), c.as_ptr() as isize) >= 0
        } else {
            let eq = |a: &str, b: &str| if case { a == b } else { a.eq_ignore_ascii_case(b) };
            eq(&sel_text, needle)
        };
        let _ = sel_text;
        if !matched {
            return false;
        }
        let r = std::ffi::CString::new(repl).unwrap_or_default();
        self.send(SCI_BEGINUNDOACTION, 0, 0);
        self.send(SCI_SETTARGETRANGE, start as usize, end);
        if regex {
            self.send(SCI_REPLACETARGETRE, r.as_bytes().len(), r.as_ptr() as isize);
        } else {
            self.send(SCI_REPLACETARGET, r.as_bytes().len(), r.as_ptr() as isize);
        }
        self.send(SCI_ENDUNDOACTION, 0, 0);
        true
    }

    /// 全部替换（Scintilla 正则支持 \1 反向引用）；返回替换次数
    pub fn replace_all_ex(&self, needle: &str, repl: &str, case: bool, regex: bool) -> usize {
        if needle.is_empty() {
            return 0;
        }
        let flags = (if case { SCFIND_MATCHCASE } else { 0 }) | (if regex { SCFIND_REGEXP } else { 0 });
        self.send(SCI_SETSEARCHFLAGS, flags, 0);
        let n = std::ffi::CString::new(needle).unwrap_or_default();
        let r = std::ffi::CString::new(repl).unwrap_or_default();
        let mut count = 0usize;
        self.send(SCI_BEGINUNDOACTION, 0, 0);
        let mut pos: isize = 0;
        loop {
            let len = self.send(SCI_GETLENGTH, 0, 0);
            self.send(SCI_SETTARGETRANGE, pos as usize, len);
            if self.send(SCI_SEARCHINTARGET, n.as_bytes().len(), n.as_ptr() as isize) < 0 {
                break;
            }
            let tstart = self.send(SCI_GETTARGETSTART, 0, 0);
            let tend = self.send(SCI_GETTARGETEND, 0, 0);
            let replaced_len = if regex {
                self.send(SCI_REPLACETARGETRE, r.as_bytes().len(), r.as_ptr() as isize)
            } else {
                self.send(SCI_REPLACETARGET, r.as_bytes().len(), r.as_ptr() as isize)
            };
            count += 1;
            // 防零长度死循环
            pos = if tend > tstart { tend } else { tstart + replaced_len.max(1) };
            if count > 1_000_000 {
                break;
            }
        }
        self.send(SCI_ENDUNDOACTION, 0, 0);
        count
    }

    /// 高亮全部命中（indicator 0）；返回命中数。needle 为空时仅清除。
    pub fn highlight_all(&self, needle: &str, case: bool, regex: bool) -> usize {
        let len = self.send(SCI_GETLENGTH, 0, 0) as usize;
        self.send(SCI_INDICATORCLEARRANGE, 0, len as isize);
        if needle.is_empty() {
            return 0;
        }
        let flags = (if case { SCFIND_MATCHCASE } else { 0 }) | (if regex { SCFIND_REGEXP } else { 0 });
        self.send(SCI_SETSEARCHFLAGS, flags, 0);
        let c = std::ffi::CString::new(needle).unwrap_or_default();
        let mut count = 0usize;
        let mut pos: isize = 0;
        loop {
            self.send(SCI_SETTARGETRANGE, pos as usize, len as isize);
            if self.send(SCI_SEARCHINTARGET, c.as_bytes().len(), c.as_ptr() as isize) < 0 {
                break;
            }
            let tstart = self.send(SCI_GETTARGETSTART, 0, 0);
            let tend = self.send(SCI_GETTARGETEND, 0, 0);
            self.send(SCI_INDICATORFILLRANGE, tstart as usize, (tend - tstart).max(1) as isize);
            count += 1;
            pos = if tend > tstart { tend } else { tend + 1 };
            if pos >= len as isize || count > 1_000_000 {
                break;
            }
        }
        count
    }

    pub fn clear_highlights(&self) {
        let len = self.send(SCI_GETLENGTH, 0, 0) as usize;
        self.send(SCI_INDICATORCLEARRANGE, 0, len as isize);
    }

    /// 配置命中高亮外观（主题色）
    pub fn setup_indicators(&self, accent_bgr: isize) {
        self.send(SCI_INDICSETSTYLE, 0, INDIC_ROUNDBOX);
        self.send(SCI_INDICSETFORE, 0, accent_bgr);
        self.send(SCI_INDICSETALPHA, 0, 70);
    }

    /// 括号匹配（光标处为 ()[]{} 之一时高亮对侧）
    pub fn update_braces(&self) {
        let pos = self.send(SCI_GETCURRENTPOS, 0, 0);
        let is_brace = |ch: isize| {
            matches!(ch, 0x28 | 0x29 | 0x5B | 0x5D | 0x7B | 0x7D)
        };
        let ch_before = self.send(SCI_GETCHARAT, (pos - 1).max(0) as usize, 0);
        let ch_at = self.send(SCI_GETCHARAT, pos as usize, 0);
        let (p1, _ch) = if is_brace(ch_before) {
            (pos - 1, ch_before)
        } else if is_brace(ch_at) {
            (pos, ch_at)
        } else {
            self.send(SCI_BRACEHIGHLIGHT, usize::MAX, usize::MAX as isize); // 取消高亮
            return;
        };
        let match_pos = self.send(SCI_BRACEMATCH, p1 as usize, 0);
        if match_pos >= 0 {
            self.send(SCI_BRACEHIGHLIGHT, p1 as usize, match_pos);
        } else {
            self.send(SCI_BRACEBADLIGHT, p1 as usize, 0);
        }
    }

    /// 缩进参考线（同时向前/向后推断层级）
    pub fn set_indent_guides(&self, on: bool) {
        self.send(SCI_SETINDENTATIONGUIDES, if on { SC_IV_LOOKBOTH as usize } else { 0 }, 0);
    }

    /// 跳转到 1-based 行号并滚动到可见
    pub fn goto_line(&self, line_1based: usize) {
        self.send(SCI_GOTOLINE, line_1based.saturating_sub(1), 0);
        self.send(SCI_SCROLLCARET, 0, 0);
    }

    pub fn selection_range(&self) -> (isize, isize) {
        // SCI_GETSELECTIONSTART=2413, SCI_GETSELECTIONEND=2414（避免再添常量直接用数字内联）
        let s = self.send(2413, 0, 0);
        let e = self.send(2414, 0, 0);
        (s, e)
    }

    pub fn selection_text(&self) -> String {
        // SCI_GETSELTEXT：wParam 缓冲长度，lParam 缓冲；返回含结尾 NUL 的字节数
        let need = self.send(SCI_GETSELTEXT, 0, 0);
        if need <= 1 {
            return String::new();
        }
        let mut buf = vec![0u8; need as usize];
        self.send(SCI_GETSELTEXT, buf.len(), buf.as_mut_ptr() as isize);
        let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        String::from_utf8_lossy(&buf[..end]).into_owned()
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

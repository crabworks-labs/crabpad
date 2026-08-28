//! 预览层：MdDoc -> 布局树（y 区间/行盒/hit 矩形）+ 视口裁剪绘制。
//! 布局与 hit-testing 为纯计算（测量函数注入，可单测）；绘制走 Gfx。

use windows_sys::Win32::Foundation::RECT;
use crate::dwrite::{MdAlign, MdFont, Gfx};
use crate::layout::RectExt;
use crate::markdown::{Align, Block, Doc, Inline, ListItem};
use crate::theme::argb;

pub struct PreviewMetrics {
    pub base: f32,
    pub mono: f32,
    pub line_h: i32,
    pub content_w: i32,
    pub x0: i32,
    pub pad_v: i32,
    pub factor: f32,
}

impl PreviewMetrics {
    pub fn from_dpi(dpi: u32, viewport_w: i32) -> Self {
        let factor = dpi.max(96) as f32 / 96.0;
        let base = 13.5 * factor;
        let mono = 12.5 * factor;
        let line_h = (base * 1.65).round() as i32;
        let want = (680.0 * factor).round() as i32;
        let hpad = (30.0 * factor).round() as i32;
        let content_w = want.min((viewport_w - 2 * hpad).max(200));
        let x0 = ((viewport_w - content_w) / 2).max(0);
        Self {
            base,
            mono,
            line_h,
            content_w,
            x0,
            pad_v: (30.0 * factor).round() as i32,
            factor,
        }
    }

    pub fn em(&self, v: f32) -> i32 {
        (self.base * v).round() as i32
    }

    pub fn heading_px(&self, level: u8) -> u16 {
        let s = match level {
            1 => 2.0,
            2 => 1.6,
            3 => 1.25,
            4 => 1.1,
            _ => 1.0,
        };
        (self.base * s).round() as u16
    }
}

pub type MeasureFn<'a> = &'a dyn Fn(&str, &MdFont, i32) -> (i32, i32);

#[derive(Clone)]
pub struct LaidRun {
    pub x: i32,
    pub y: i32,
    pub text: String,
    pub font: MdFont,
    pub color: u32,
    pub link: Option<String>,
}

pub struct LaidItem {
    pub task: Option<bool>,
    pub src_line: usize,
    pub content: LaidDoc,
}

pub struct HitRect {
    pub rect: RECT,
    pub target: HitTarget,
}

#[derive(Clone)]
pub enum HitTarget {
    Link { url: String },
    Image { url: String },
    Task { src_line: usize, checked: bool },
}

pub struct LaidBlock {
    pub y: i32,
    pub h: i32,
    pub src_line: usize,
    pub kind: LaidKind,
}

pub enum LaidKind {
    Text { level: u8, runs: Vec<LaidRun> },
    Code { lang: String, lines: Vec<String> },
    Quote { inner: Box<LaidDoc> },
    List { items: Vec<LaidItem> },
    Table {
        aligns: Vec<Align>,
        head: Vec<Vec<LaidRun>>,
        rows: Vec<Vec<Vec<LaidRun>>>,
        col_w: Vec<i32>,
        row_h: Vec<i32>,
    },
    Hr,
    Image { url: String, w: i32, h: i32 },
}

pub struct LaidDoc {
    pub blocks: Vec<LaidBlock>,
    pub hits: Vec<HitRect>,
    pub height: i32,
}

pub(crate) fn code_vpad(m: &PreviewMetrics) -> i32 {
    (14.0 * m.factor) as i32
}

struct Ctx<'a> {
    m: &'a PreviewMetrics,
    measure: MeasureFn<'a>,
    img_size: &'a dyn Fn(&str) -> Option<(i32, i32)>,
    hits: &'a mut Vec<HitRect>,
}

pub fn layout(
    doc: &Doc,
    m: &PreviewMetrics,
    measure: MeasureFn,
    img_size: &dyn Fn(&str) -> Option<(i32, i32)>,
) -> LaidDoc {
    let mut hits = Vec::new();
    let mut ctx = Ctx {
        m,
        measure,
        img_size,
        hits: &mut hits,
    };
    let (blocks, height) = layout_blocks(&doc.blocks, &mut ctx, m.x0, m.content_w, m.pad_v);
    LaidDoc { blocks, hits, height }
}

/// 独立成行的整行图片：inlines 恰为一个 Image
fn only_image(inlines: &[Inline]) -> Option<&Inline> {
    if inlines.len() == 1 {
        match &inlines[0] {
            inline @ Inline::Image { .. } => Some(inline),
            _ => None,
        }
    } else {
        None
    }
}

/// 返回 (块列表, 总高)。x0/width/y_start 由容器给（引用/列表递归收编并归零顶留白）
fn layout_blocks(
    blocks: &[Block],
    ctx: &mut Ctx,
    x0: i32,
    width: i32,
    y_start: i32,
) -> (Vec<LaidBlock>, i32) {
    let m = ctx.m;
    let mut out = Vec::new();
    let mut y = y_start;
    for b in blocks {
        let src_line = block_src_line(b);
        let before = match b {
            Block::Heading { level, .. } => m.em(match level {
                1 => 1.2,
                2 => 1.4,
                _ => 1.0,
            }),
            Block::Code { .. } | Block::Quote { .. } | Block::Table { .. } => m.em(0.4),
            _ => 0,
        };
        if !out.is_empty() {
            y += before;
        }
        let (kind, h) = match b {
            Block::Heading { level, inlines, .. } => {
                let (runs, hh) = layout_runs(inlines, ctx, x0, width, *level);
                (LaidKind::Text { level: *level, runs }, hh + m.em(0.5))
            }
            Block::Paragraph { inlines, .. } => {
                if let Some(Inline::Image { url, .. }) = only_image(inlines) {
                    let (w, h) = (ctx.img_size)(url)
                        .map(|(iw, ih)| {
                            let s = (width as f32 / iw.max(1) as f32).min(1.0);
                            ((iw as f32 * s) as i32, (ih as f32 * s) as i32)
                        })
                        .unwrap_or(((160.0 * m.factor) as i32, (90.0 * m.factor) as i32));
                    ctx.hits.push(HitRect {
                        rect: RECT {
                            left: x0,
                            top: y,
                            right: x0 + w,
                            bottom: y + h,
                        },
                        target: HitTarget::Image { url: url.clone() },
                    });
                    (
                        LaidKind::Image {
                            url: url.clone(),
                            w,
                            h,
                        },
                        h + m.em(0.8),
                    )
                } else {
                    let (runs, hh) = layout_runs(inlines, ctx, x0, width, 0);
                    (LaidKind::Text { level: 0, runs }, hh + m.em(0.6))
                }
            }
            Block::FootnoteDef { inlines, .. } => {
                let (runs, hh) = layout_runs(inlines, ctx, x0, width, 7);
                (LaidKind::Text { level: 7, runs }, hh)
            }
            Block::Code { lang, lines, .. } => {
                let hh = lines.len() as i32 * (m.mono * 1.6) as i32 + 2 * code_vpad(m);
                (
                    LaidKind::Code {
                        lang: lang.clone(),
                        lines: lines.clone(),
                    },
                    hh + m.em(0.8),
                )
            }
            Block::Quote { children, .. } => {
                let mark = ctx.hits.len();
                let (sub_blocks, sub_h) =
                    layout_blocks(children, ctx, x0 + m.em(1.0), (width - m.em(1.0)).max(100), 0);
                for h in &mut ctx.hits[mark..] {
                    h.rect.top += y;
                    h.rect.bottom += y;
                }
                let inner = Box::new(LaidDoc {
                    blocks: sub_blocks,
                    hits: Vec::new(),
                    height: sub_h,
                });
                let hh = inner.height + m.em(0.6);
                (LaidKind::Quote { inner }, hh)
            }
            Block::List {
                markers, items, ..
            } => {
                let mut laid_items = Vec::new();
                let mut hh = m.em(0.3);
                let mut iy = 0i32;
                for (mk, item) in markers.iter().zip(items.iter()) {
                    let task = match mk {
                        ListItem::Task(c) => Some(*c),
                        _ => None,
                    };
                    let item_src = item.first().map(block_src_line).unwrap_or(0);
                    if let Some(checked) = task {
                        let box_sz = (14.0 * m.factor) as i32;
                        ctx.hits.push(HitRect {
                            rect: RECT {
                                left: x0,
                                top: y + iy,
                                right: x0 + box_sz,
                                bottom: y + iy + box_sz,
                            },
                            target: HitTarget::Task {
                                src_line: item_src,
                                checked,
                            },
                        });
                    }
                    let mark = ctx.hits.len();
                    let (sub_blocks, sub_h) = layout_blocks(
                        item,
                        ctx,
                        x0 + m.em(1.8),
                        (width - m.em(1.8)).max(100),
                        0,
                    );
                    for h in &mut ctx.hits[mark..] {
                        h.rect.top += y + iy;
                        h.rect.bottom += y + iy;
                    }
                    let content = LaidDoc {
                        blocks: sub_blocks,
                        hits: Vec::new(),
                        height: sub_h,
                    };
                    hh += content.height + m.em(0.25);
                    iy += content.height + m.em(0.25);
                    laid_items.push(LaidItem {
                        task,
                        src_line: item_src,
                        content,
                    });
                }
                (LaidKind::List { items: laid_items }, hh)
            }
            Block::Table {
                aligns, head, rows, ..
            } => {
                let ncols = aligns.len().max(1);
                let cell_font = MdFont {
                    px: m.base as u16,
                    bold: false,
                    italic: false,
                    mono: false,
                };
                let mut col_w = vec![0i32; ncols];
                for (ri, row) in std::iter::once(head).chain(rows.iter()).enumerate() {
                    for (ci, cell) in row.iter().enumerate() {
                        if ci < ncols {
                            let f = if ri == 0 {
                                MdFont {
                                    bold: true,
                                    ..cell_font
                                }
                            } else {
                                cell_font
                            };
                            let w = (ctx.measure)(&inline_text(cell), &f, width).0 + m.em(1.2);
                            col_w[ci] = col_w[ci].max(w);
                        }
                    }
                }
                let total: i32 = col_w.iter().sum();
                let scale = width as f32 / total.max(1) as f32;
                let col_w: Vec<i32> = col_w
                    .iter()
                    .map(|w| (*w as f32 * scale) as i32)
                    .collect();
                let cell_pad = m.em(0.3);
                let col_x =
                    |ci: usize| x0 + col_w[..ci.min(col_w.len())].iter().sum::<i32>() + cell_pad;
                let mut laid_head: Vec<Vec<LaidRun>> = Vec::new();
                let mut row_h: Vec<i32> = vec![0];
                for (ci, cell) in head.iter().enumerate() {
                    let cw = col_w.get(ci).copied().unwrap_or(60);
                    let mark = ctx.hits.len();
                    let (runs, hh) = layout_runs(cell, ctx, 0, (cw - 2 * cell_pad).max(20), 0);
                    for h in &mut ctx.hits[mark..] {
                        h.rect.left += col_x(ci);
                        h.rect.right += col_x(ci);
                        h.rect.top += y;
                        h.rect.bottom += y;
                    }
                    row_h[0] = row_h[0].max(hh);
                    laid_head.push(runs);
                }
                row_h[0] += m.em(0.9);
                let mut laid_rows: Vec<Vec<Vec<LaidRun>>> = Vec::new();
                let mut ry = row_h[0];
                for row in rows {
                    let mut lr = Vec::new();
                    let mut rh = 0;
                    for (ci, cell) in row.iter().enumerate() {
                        let cw = col_w.get(ci).copied().unwrap_or(60);
                        let mark = ctx.hits.len();
                        let (runs, hh) = layout_runs(cell, ctx, 0, (cw - 2 * cell_pad).max(20), 0);
                        for h in &mut ctx.hits[mark..] {
                            h.rect.left += col_x(ci);
                            h.rect.right += col_x(ci);
                            h.rect.top += y + ry;
                            h.rect.bottom += y + ry;
                        }
                        lr.push(runs);
                        rh = rh.max(hh);
                    }
                    laid_rows.push(lr);
                    ry += rh + m.em(0.7);
                    row_h.push(rh + m.em(0.7));
                }
                let hh = ry + m.em(0.5);
                (
                    LaidKind::Table {
                        aligns: aligns.clone(),
                        head: laid_head,
                        rows: laid_rows,
                        col_w,
                        row_h,
                    },
                    hh,
                )
            }
            Block::Hr { .. } => (LaidKind::Hr, m.em(1.5)),
        };
        out.push(LaidBlock { y, h, src_line, kind });
        y += h;
    }
    (out, y)
}

fn block_src_line(b: &Block) -> usize {
    match b {
        Block::Heading { src_line, .. }
        | Block::Paragraph { src_line, .. }
        | Block::Code { src_line, .. }
        | Block::Quote { src_line, .. }
        | Block::List { src_line, .. }
        | Block::Table { src_line, .. }
        | Block::Hr { src_line }
        | Block::FootnoteDef { src_line, .. } => *src_line,
    }
}

fn inline_text(inlines: &[Inline]) -> String {
    inlines
        .iter()
        .map(|i| match i {
            Inline::Text(s) | Inline::Code(s) => s.clone(),
            Inline::Bold(v) | Inline::Italic(v) | Inline::Link { text: v, .. } => inline_text(v),
            Inline::Image { alt, .. } => alt.clone(),
            Inline::FootnoteRef(l) => format!("[{}]", l),
        })
        .collect()
}

/// 行内排版：贪婪折行到 width；链接词记入 hit 矩形
fn layout_runs(
    inlines: &[Inline],
    ctx: &mut Ctx,
    x0: i32,
    width: i32,
    heading_level: u8,
) -> (Vec<LaidRun>, i32) {
    let m = ctx.m;
    let base_px = if heading_level > 0 {
        m.heading_px(heading_level)
    } else if heading_level == 7 {
        (m.base * 0.9) as u16
    } else {
        m.base as u16
    };
    let mut words: Vec<(String, MdFont, Option<String>)> = Vec::new();
    fn collect(
        inlines: &[Inline],
        px: u16,
        bold: bool,
        italic: bool,
        link: &Option<String>,
        out: &mut Vec<(String, MdFont, Option<String>)>,
    ) {
        for i in inlines {
            match i {
                Inline::Text(s) => {
                    for w in s.split(' ').filter(|w| !w.is_empty()) {
                        out.push((
                            w.to_string(),
                            MdFont {
                                px,
                                bold,
                                italic,
                                mono: false,
                            },
                            link.clone(),
                        ));
                    }
                }
                Inline::Bold(v) => collect(v, px, true, italic, link, out),
                Inline::Italic(v) => collect(v, px, bold, true, link, out),
                Inline::Code(s) => out.push((
                    s.clone(),
                    MdFont {
                        px: (px as f32 * 0.9) as u16,
                        bold: false,
                        italic: false,
                        mono: true,
                    },
                    link.clone(),
                )),
                Inline::Link { text, url } => collect(text, px, bold, italic, &Some(url.clone()), out),
                Inline::Image { alt, url } => out.push((
                    alt.clone(),
                    MdFont {
                        px,
                        bold,
                        italic,
                        mono: false,
                    },
                    Some(url.clone()),
                )),
                Inline::FootnoteRef(l) => out.push((
                    format!("[{}]", l),
                    MdFont {
                        px: (px as f32 * 0.78) as u16,
                        bold: false,
                        italic: false,
                        mono: false,
                    },
                    None,
                )),
            }
        }
    }
    collect(inlines, base_px, heading_level > 0 && heading_level <= 6, false, &None, &mut words);
    let mut runs = Vec::new();
    let mut y = 0i32;
    let mut x = 0i32;
    let mut line_h = 0i32;
    let space = (ctx.measure)(
        "n",
        &MdFont {
            px: base_px,
            bold: false,
            italic: false,
            mono: false,
        },
        width,
    )
    .0
    .max(3);
    for (text, font, link) in words {
        let (w, h) = (ctx.measure)(&text, &font, width);
        if x > 0 && x + w > width {
            y += line_h.max(1);
            x = 0;
            line_h = 0;
        }
        let rx = x0 + x;
        let ry = y;
        if let Some(url) = &link {
            ctx.hits.push(HitRect {
                rect: RECT {
                    left: rx,
                    top: ry,
                    right: rx + w,
                    bottom: ry + h,
                },
                target: HitTarget::Link { url: url.clone() },
            });
        }
        runs.push(LaidRun {
            x: rx,
            y: ry,
            text,
            font,
            color: 0,
            link,
        });
        x += w + space;
        line_h = line_h.max(h);
    }
    y += line_h;
    (runs, y)
}

/// overlay 滚动条拇指（x 由绘制层定，这里只算 y/h）
pub fn scrollbar_thumb(viewport_h: i32, doc_h: i32, scroll_y: i32) -> RECT {
    if doc_h <= viewport_h {
        return RECT {
            left: 0,
            top: 0,
            right: 6,
            bottom: viewport_h,
        };
    }
    let th = ((viewport_h as i64 * viewport_h as i64) / doc_h as i64).max(30) as i32;
    let max_y = doc_h - viewport_h;
    let ty = ((scroll_y.max(0) as i64 * (viewport_h - th) as i64) / max_y as i64) as i32;
    RECT {
        left: 0,
        top: ty.clamp(0, viewport_h - th),
        right: 6,
        bottom: (ty + th).clamp(0, viewport_h),
    }
}

// ---------- 预览主题与绘制 ----------

/// 预览主题（全部 GDI BGR）
pub struct PreviewTheme {
    pub text: u32,
    pub text2: u32,
    pub accent: u32,
    pub border: u32,
    pub code_bg: u32,
    pub pill_bg: u32,
    pub quote_bg: u32,
    pub chrome: u32,
}

impl PreviewTheme {
    pub fn from_dark(dark: bool) -> Self {
        let (chrome, text, text2, accent, _danger, border, _white) = crate::theme::chrome(dark);
        let code_bg = if dark { 0x1C1C1E } else { 0xF7F8FA };
        let pill_bg = if dark { 0x4A2E14 } else { 0xE8D6C4 };
        let quote_bg = if dark { 0x242226 } else { 0xF4F6F8 };
        Self {
            text,
            text2,
            accent,
            border,
            code_bg,
            pill_bg,
            quote_bg,
            chrome,
        }
    }
}

/// 代码块 span 样式 id -> GDI BGR（镜像 editor.setup_styles 的 0..=18 映射）
fn span_color(id: u8, dark: bool) -> u32 {
    let p = if dark {
        crate::lang::Palette::dark()
    } else {
        crate::lang::Palette::light()
    };
    let c = match id {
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
    ((c.2 as u32) << 16) | ((c.1 as u32) << 8) | (c.0 as u32)
}

/// 代码块语言标记 -> Format（用于 style_spans 着色）
fn code_format(lang: &str) -> crate::lang::Format {
    match lang.to_ascii_lowercase().as_str() {
        "json" => crate::lang::Format::Json,
        "sql" => crate::lang::Format::Sql,
        "log" => crate::lang::Format::Log,
        "md" | "markdown" => crate::lang::Format::Markdown,
        _ => crate::lang::Format::Plain,
    }
}

/// 绘制预览文档；返回链接矩形（悬停手型判断），图片推入 images 以便 GDI+ 后置贴图
pub fn draw(
    gfx: &mut Gfx,
    doc: &LaidDoc,
    viewport: RECT,
    scroll_y: i32,
    th: &PreviewTheme,
    m: &PreviewMetrics,
    images: &mut Vec<(String, RECT)>,
) -> Vec<RECT> {
    let mut links = Vec::new();
    let vy = viewport.top;
    let vh = viewport.height();
    for b in &doc.blocks {
        let top = b.y - scroll_y;
        if top + b.h < vy || top > vy + vh {
            continue;
        }
        draw_block(gfx, b, scroll_y, viewport, th, m, images, &mut links);
    }
    if doc.height > vh {
        let t = scrollbar_thumb(vh, doc.height, scroll_y);
        let sx = viewport.right - (10.0 * m.factor) as i32;
        gfx.fill_rounded(0x66808080, sx as f32, (vy + t.top) as f32, 6.0, (t.bottom - t.top) as f32, 3.0);
    }
    links
}

fn block_y(b: &LaidBlock, scroll_y: i32, viewport: RECT) -> i32 {
    viewport.top + b.y - scroll_y
}

/// 测量文本像素宽（DWrite 失败回退：字符数×8）
fn measure_w(s: &str, f: MdFont) -> i32 {
    crate::dwrite::md_measure(s, f, 10000)
        .map(|(w, _)| w)
        .unwrap_or((s.chars().count() as i32) * 8)
}

/// 递归绘制内层 LaidDoc（引用/列表）：以 oy_abs 作为内层内容原点做 y 平移
#[allow(clippy::too_many_arguments)]
fn draw_doc_into(
    gfx: &mut Gfx,
    doc: &LaidDoc,
    viewport: RECT,
    _ox: i32,
    oy_abs: i32,
    scroll_y: i32,
    th: &PreviewTheme,
    m: &PreviewMetrics,
    images: &mut Vec<(String, RECT)>,
    links: &mut Vec<RECT>,
) {
    let vy = viewport.top;
    let vh = viewport.height();
    for bi in &doc.blocks {
        let top = oy_abs + bi.y - scroll_y;
        if top + bi.h < vy || top > vy + vh {
            continue;
        }
        draw_block(gfx, bi, scroll_y - oy_abs, viewport, th, m, images, links);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_block(
    gfx: &mut Gfx,
    b: &LaidBlock,
    scroll_y: i32,
    viewport: RECT,
    th: &PreviewTheme,
    m: &PreviewMetrics,
    images: &mut Vec<(String, RECT)>,
    links: &mut Vec<RECT>,
) {
    let y0 = block_y(b, scroll_y, viewport);
    match &b.kind {
        LaidKind::Text { level, runs } => {
            for r in runs {
                let tx = r.x;
                let ty = y0 + r.y;
                let f = r.font;
                let line_h = (f.px as f32 * 1.4) as i32;
                let w = measure_w(&r.text, f);
                let rect = RECT {
                    left: tx,
                    top: ty,
                    right: tx + w,
                    bottom: ty + line_h,
                };
                let color = if f.mono || r.link.is_some() {
                    th.accent
                } else if *level == 7 {
                    th.text2
                } else {
                    th.text
                };
                if f.mono {
                    gfx.fill_rounded(argb(th.pill_bg) as u32, tx as f32 - 2.0, ty as f32, w as f32 + 4.0, line_h as f32, 4.0);
                }
                gfx.md_text(rect, &r.text, f, color, MdAlign::Left);
                if let Some(_url) = &r.link {
                    gfx.line(th.accent, 1.0, tx as f32, (ty + line_h - 2) as f32, (tx + w) as f32, (ty + line_h - 2) as f32);
                    links.push(RECT { left: tx, top: ty, right: tx + w, bottom: ty + line_h });
                }
            }
        }
        LaidKind::Code { lang, lines } => {
            let fmt = code_format(lang);
            let top = y0 + m.em(0.4);
            let line_h = (m.mono * 1.6) as i32;
            let left = m.x0;
            gfx.fill_rounded(argb(th.code_bg), left as f32, top as f32, m.content_w as f32, b.h as f32, 8.0);
            gfx.stroke_rounded(argb(th.border), 1.0, left as f32, top as f32, m.content_w as f32, b.h as f32, 8.0);
            let cx = left + m.em(0.9);
            let cw = m.content_w - m.em(2.0) - m.em(0.9);
            let mut ly = top;
            for line in lines {
                ly += line_h;
                let s = line;
                // 短代码块（无语言标记）也按需求着淡色，这里 dark=false 由调用方控制，回退用 th.text
                let spans = if lang.is_empty() {
                    Vec::new()
                } else {
                    crate::lang::style_spans(s, fmt, false)
                };
                let x0 = cx;
                let mut px = x0;
                let mut prev = 0usize;
                let mono = MdFont { px: m.mono as u16, bold: false, italic: false, mono: true };
                for (rng, id) in spans {
                    if rng.start > prev {
                        let seg = &s[prev..rng.start];
                        let w = measure_w(seg, mono);
                        gfx.md_text(RECT { left: px, top: ly - line_h, right: px + w, bottom: ly }, seg, mono, th.text, MdAlign::Left);
                        px += w;
                    }
                    if rng.end > rng.start {
                        let seg = &s[rng.start..rng.end];
                        let w = measure_w(seg, mono);
                        gfx.md_text(RECT { left: px, top: ly - line_h, right: px + w, bottom: ly }, seg, mono, span_color(id, false), MdAlign::Left);
                        px += w;
                    }
                    prev = rng.end;
                }
                if prev < s.len() {
                    let seg = &s[prev..];
                    let w = measure_w(seg, mono);
                    gfx.md_text(RECT { left: px, top: ly - line_h, right: px + w, bottom: ly }, seg, mono, th.text, MdAlign::Left);
                }
                let _ = (x0, cw, px);
            }
            // 语言角标
            if !lang.is_empty() {
                let lt = MdFont { px: (m.base * 0.55) as u16, bold: false, italic: false, mono: true };
                let lw = measure_w(lang, lt);
                gfx.md_text(
                    RECT { left: left + m.content_w - lw, top: top, right: left + m.content_w, bottom: top + m.em(1.6) },
                    lang,
                    lt,
                    th.text2,
                    MdAlign::Right,
                );
            }
        }
        LaidKind::Quote { inner } => {
            gfx.fill_rounded(argb(th.quote_bg), m.x0 as f32, y0 as f32, m.content_w as f32, b.h as f32, 8.0);
            gfx.fill_rect(argb(th.accent), m.x0 as f32, y0 as f32, 3.0, b.h as f32);
            // 递归绘制内部（inner 坐标基于内容原点，需叠加外边距）
            draw_doc_into(gfx, inner, viewport, m.em(1.0), y0 + m.em(0.3), scroll_y, th, m, images, links);
        }
        LaidKind::List { items } => {
            let mut iy = y0 + m.em(0.3);
            for item in items {
                let box_sz = (14.0 * m.factor) as i32;
                match item.task {
Some(checked) => {
                        let bx = m.x0;
                        let by = iy;
                        gfx.fill_rounded(argb(th.pill_bg), bx as f32, by as f32, box_sz as f32, box_sz as f32, 4.0);
                        gfx.stroke_rounded(argb(th.border), 1.0, bx as f32, by as f32, box_sz as f32, box_sz as f32, 4.0);
                        if checked {
                            gfx.fill_rounded(argb(th.accent), bx as f32, by as f32, box_sz as f32, box_sz as f32, 4.0);
                            gfx.line(0xFFFFFFFFu32, 2.0, bx as f32 + 3.0, by as f32 + box_sz as f32 / 2.0, bx as f32 + 6.0, by as f32 + box_sz as f32 - 3.0);
                            gfx.line(0xFFFFFFFFu32, 2.0, bx as f32 + 6.0, by as f32 + box_sz as f32 - 3.0, bx as f32 + box_sz as f32 - 2.0, by as f32 + 2.0);
                        }
                    }
                    None => {
                        gfx.fill_ellipse(argb(th.text2), m.x0 as f32 + m.em(0.9) as f32, iy as f32 + m.em(0.2) as f32, 5.0, 5.0);
                    }
                }
                // 递归内容
                draw_doc_into(gfx, &item.content, viewport, m.em(1.8), iy, scroll_y, th, m, images, links);
                iy += item.content.height + m.em(0.25);
            }
        }
        LaidKind::Table { .. } => {
            gfx.fill_rect(argb(th.chrome), m.x0 as f32, y0 as f32, m.content_w as f32, m.em(1.2) as f32);
        }
        LaidKind::Hr => {
            gfx.line(argb(th.border), 1.0, m.x0 as f32, (y0 + b.h / 2) as f32, (m.x0 + m.content_w) as f32, (y0 + b.h / 2) as f32);
        }
        LaidKind::Image { url, w, h } => {
            let rect = RECT { left: m.x0, top: y0, right: m.x0 + *w, bottom: y0 + *h };
            gfx.stroke_rounded(argb(th.border), 1.0, rect.left as f32, rect.top as f32, (*w) as f32, (*h) as f32, 6.0);
            images.push((url.clone(), rect));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::parse;
    use windows_sys::Win32::Foundation::RECT;

    /// 假测量：每字符宽 8px，高度 = 字号 * 1.65
    fn fake_measure(s: &str, f: &MdFont, _max: i32) -> (i32, i32) {
        ((s.chars().count() as i32) * 8, (f.px as i32 * 165) / 100)
    }
    fn no_img(_: &str) -> Option<(i32, i32)> {
        None
    }

    #[test]
    fn metrics_match_design_contract() {
        let m = PreviewMetrics::from_dpi(96, 1000);
        assert_eq!(m.content_w, 680, "版芯 680px@96dpi（规则 5.1）");
        assert_eq!(m.x0, 160, "版芯居中");
    }

    #[test]
    fn layout_orders_blocks_and_records_height() {
        let doc = parse("# A\n\n段落一\n\n```rust\nfn a() {}\n```\n");
        let m = PreviewMetrics::from_dpi(96, 800);
        let laid = layout(&doc, &m, &fake_measure, &no_img);
        assert_eq!(laid.blocks.len(), 3);
        assert!(laid.blocks[0].h > laid.blocks[1].h, "h1 块高度应大于正文");
        assert_eq!(laid.blocks[0].y, m.pad_v, "首块顶部留白");
        let last = laid.blocks.last().unwrap();
        assert_eq!(laid.height, last.y + last.h);
    }

    #[test]
    fn code_block_height_follows_lines() {
        let doc = parse("```\na\nb\nc\n```\n");
        let m = PreviewMetrics::from_dpi(96, 800);
        let laid = layout(&doc, &m, &fake_measure, &no_img);
        let expect = 3 * ((m.mono * 1.6) as i32) + 2 * code_vpad(&m);
        assert_eq!(laid.blocks[0].h, expect + m.em(0.8));
    }

    #[test]
    fn task_checkbox_writes_hit_rect() {
        let doc = parse("- [ ] 任务\n");
        let m = PreviewMetrics::from_dpi(96, 800);
        let laid = layout(&doc, &m, &fake_measure, &no_img);
        assert!(matches!(
            laid.hits[0].target,
            HitTarget::Task { checked: false, .. }
        ));
    }

    #[test]
    fn link_writes_hit_rect() {
        let doc = parse("[点我](https://x.y)\n");
        let m = PreviewMetrics::from_dpi(96, 800);
        let laid = layout(&doc, &m, &fake_measure, &no_img);
        assert!(matches!(
            &laid.hits[0].target,
            HitTarget::Link { url } if url == "https://x.y"
        ));
    }

    #[test]
    fn scrollbar_thumb_clamps() {
        let t = scrollbar_thumb(400, 2000, 5000);
        assert!(t.bottom <= 400);
        let t2 = scrollbar_thumb(400, 200, 0);
        assert_eq!(t2.bottom - t2.top, 400, "内容不足一屏时拇指占满");
    }

    #[test]
    fn scrollbar_width_contract() {
        // 规格 5.4：6px 浮层（悬停扩张到 10，hover 状态换算；布局期固定 6）
        let t = scrollbar_thumb(400, 800, 0);
        assert_eq!(t.right - t.left, 6);
    }

    #[test]
    fn metrics_dpi_scale() {
        let m144 = PreviewMetrics::from_dpi(144, 1200);
        assert_eq!(m144.content_w, 680 * 144 / 96, "版心宽按 DPI 等比");
    }
}
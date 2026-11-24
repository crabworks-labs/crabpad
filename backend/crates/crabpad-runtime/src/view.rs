//! M2.4 控件最小集的视图模型（纯函数层，headless 可测）。
//!
//! 范围钉死（实现方案 v1.1 M2.4）：文本光标 / 选区高亮 / 行号栏 / 滚动条；
//! **明确不做**按钮/菜单/弹层/阴影动效（防滑向自研 UI 框架）。
//!
//! 坐标系：行内位置 = (line, byte)（UTF-8 字节偏移）；物理像素几何经参数注入
//! （字号/行高/原点均为已乘 scale 的物理值），本模块不持有 DPI 状态。
//! shaping 依赖经 `&mut FontSystem` 参数注入——与渲染同源（同 Metrics shaping，
//! 字形 advance 求和），保证 hit-test 与绘制一致。

use cosmic_text::{Attrs, Buffer, Family, FontSystem, Metrics, Shaping};

/// 滚动条宽（逻辑像素，绘制与命中同源；物理值由调用方乘 scale）。
/// 6px 命中区在 200% DPI 下仅 12 物理像素、基本点不中——10px 是编辑器下限。
pub const SCROLLBAR_W: f32 = 10.0;
/// 光标竖条宽（逻辑像素）
pub const CARET_W: f32 = 2.0;

/// 光标/选区端点：行号 + 行内字节偏移
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct CaretPos {
    pub line: usize,
    pub byte: usize,
}

impl CaretPos {
    pub fn new(line: usize, byte: usize) -> Self {
        Self { line, byte }
    }

    /// 端点排序（选区 anchor/focus 任意方向 → start..end）
    pub fn order(a: Self, b: Self) -> (Self, Self) {
        if (a.line, a.byte) <= (b.line, b.byte) {
            (a, b)
        } else {
            (b, a)
        }
    }
}

/// 光标键移动方向
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaretMove {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
}

/// 前一个字符边界（≤ i）
fn prev_boundary(s: &str, i: usize) -> usize {
    let mut i = i.min(s.len()).max(1);
    i -= 1;
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// 下一个字符边界（> i；i 本身为边界时返回下一字符末尾）
fn next_boundary(s: &str, i: usize) -> usize {
    let mut i = (i.min(s.len().saturating_sub(1))) + 1;
    while i < s.len() && !s.is_char_boundary(i) {
        i += 1;
    }
    i.min(s.len())
}

/// 键盘移动光标（无选区语义——Shift 修饰由调用方组合 anchor）。
/// Up/Down 保守字节钳制到目标行边界（理想列记忆留后续）。
pub fn move_caret(texts: &[String], caret: CaretPos, mv: CaretMove) -> CaretPos {
    let line_len = |l: usize| texts.get(l).map(|t| t.len()).unwrap_or(0);
    let cur_len = line_len(caret.line);
    let byte = caret.byte.min(cur_len);
    match mv {
        CaretMove::Left => {
            if byte > 0 {
                let text = &texts[caret.line];
                CaretPos::new(caret.line, prev_boundary(text, byte))
            } else if caret.line > 0 {
                CaretPos::new(caret.line - 1, line_len(caret.line - 1))
            } else {
                caret
            }
        }
        CaretMove::Right => {
            if byte < cur_len {
                let text = &texts[caret.line];
                CaretPos::new(caret.line, next_boundary(text, byte))
            } else if caret.line + 1 < texts.len() {
                CaretPos::new(caret.line + 1, 0)
            } else {
                caret
            }
        }
        CaretMove::Up => {
            if caret.line == 0 {
                CaretPos::new(0, 0)
            } else {
                let target = caret.line - 1;
                CaretPos::new(target, byte.min(line_len(target)))
            }
        }
        CaretMove::Down => {
            if caret.line + 1 >= texts.len() {
                CaretPos::new(caret.line, cur_len)
            } else {
                let target = caret.line + 1;
                CaretPos::new(target, byte.min(line_len(target)))
            }
        }
        CaretMove::Home => CaretPos::new(caret.line, 0),
        CaretMove::End => CaretPos::new(caret.line, cur_len),
    }
}

/// A.31：CSS 族列表 → `cosmic_text::Attrs`。
///
/// `Attrs` 只能表达单个族，取首个可用项；泛型族映射到对应变体，具体字体名走
/// `Family::Name`。测量与绘制**必须**共用这一份映射，否则换字体后选区/光标 x
/// 按旧族算、文字按新族画，越往行尾偏移越大。
fn attrs_for_family(family: &[String]) -> Attrs<'_> {
    let mut a = Attrs::new();
    if let Some(first) = family.first() {
        a = a.family(family_of(first));
    }
    a
}

fn family_of(name: &str) -> Family<'_> {
    match name.trim().to_ascii_lowercase().as_str() {
        "serif" => Family::Serif,
        "sans-serif" => Family::SansSerif,
        "cursive" => Family::Cursive,
        "fantasy" => Family::Fantasy,
        "monospace" => Family::Monospace,
        _ => Family::Name(name),
    }
}

/// 行内字节偏移 → 物理 x（前缀 shaping 后 advance 求和；origin_x = 行盒左缘）。
/// 与渲染同源：同 Metrics + 同字体族 shaping——空行/空前缀返回 origin_x。
pub fn caret_x(
    font: &mut FontSystem,
    text: &str,
    byte: usize,
    origin_x: f32,
    font_size: f32,
    line_h: f32,
) -> f32 {
    caret_x_family(font, text, byte, origin_x, font_size, line_h, &[])
}

/// A.31：带字体族的 `caret_x`（编辑视口必须走这条）。
pub fn caret_x_family(
    font: &mut FontSystem,
    text: &str,
    byte: usize,
    origin_x: f32,
    font_size: f32,
    line_h: f32,
    family: &[String],
) -> f32 {
    let end = byte.min(text.len());
    let mut end = end;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1; // 钳到 ≤ byte 的最近字符边界（切进多字节字符中间时向前取整）
    }
    if end == 0 {
        return origin_x;
    }
    let mut buffer = Buffer::new(font, Metrics::new(font_size, line_h));
    buffer.set_size(Some(1e6), Some(line_h));
    buffer.set_text(
        &text[..end],
        &attrs_for_family(family),
        Shaping::Advanced,
        None,
    );
    buffer.shape_until_scroll(font, false);
    origin_x + buffer.layout_runs().flat_map(|r| r.glyphs).map(|g| g.w).sum::<f32>()
}

/// 物理 x → 行内字节偏移（字形水平中点判定；行尾超出取行尾）。
pub fn byte_at_x(
    font: &mut FontSystem,
    text: &str,
    x: f32,
    origin_x: f32,
    font_size: f32,
    line_h: f32,
) -> usize {
    byte_at_x_family(font, text, x, origin_x, font_size, line_h, &[])
}

/// A.31：带字体族的 `byte_at_x`（编辑视口命中必须走这条）。
pub fn byte_at_x_family(
    font: &mut FontSystem,
    text: &str,
    x: f32,
    origin_x: f32,
    font_size: f32,
    line_h: f32,
    family: &[String],
) -> usize {
    if text.is_empty() || x <= origin_x {
        return 0;
    }
    let mut buffer = Buffer::new(font, Metrics::new(font_size, line_h));
    buffer.set_size(Some(1e6), Some(line_h));
    buffer.set_text(text, &attrs_for_family(family), Shaping::Advanced, None);
    buffer.shape_until_scroll(font, false);
    for run in buffer.layout_runs() {
        for glyph in run.glyphs {
            let mid = origin_x + glyph.x + glyph.w / 2.0;
            if x < mid {
                return glyph.start;
            }
        }
        // 超出最后一个字形中点：行尾（末字形 end）
        let last = run.glyphs.last();
        if let Some(g) = last {
            if x >= origin_x + g.x + g.w / 2.0 {
                return g.end;
            }
        }
    }
    text.len()
}

/// 点击 → 光标位置（滚动偏移已折算：y 为物理像素，scroll_y 平移内容）。
pub fn hit_caret(
    font: &mut FontSystem,
    texts: &[String],
    x: f32,
    y: f32,
    text_x: f32,
    text_y: f32,
    font_size: f32,
    line_h: f32,
    scroll_y: f32,
) -> CaretPos {
    let rel = y - text_y + scroll_y;
    let line = if rel < 0.0 {
        0
    } else {
        ((rel / line_h).floor() as usize).min(texts.len().saturating_sub(1))
    };
    let byte = texts
        .get(line)
        .map(|t| byte_at_x(font, t, x, text_x, font_size, line_h))
        .unwrap_or(0);
    CaretPos::new(line, byte)
}

/// 选区高亮矩形（逐行，物理像素 [x, y, w, h]）。
/// `base_line`：texts[0] 的文档行号（0 起）——选区可从视口外行开始；
/// `b0`/`b1`：首行/末行的行内字节偏移（调用方已按 start..end 排序）。
/// 中间行/末行矩形宽到行尾文本；空选区返回空。
pub fn selection_rects(
    font: &mut FontSystem,
    texts: &[String],
    base_line: usize,
    b0: usize,
    b1: usize,
    text_x: f32,
    text_y: f32,
    font_size: f32,
    line_h: f32,
) -> Vec<[f32; 4]> {
    selection_rects_family(
        font, texts, base_line, b0, b1, text_x, text_y, font_size, line_h, &[],
    )
}

/// A.31：带字体族的选区矩形（编辑视口必须走这条，否则选区宽度与文字错位）。
pub fn selection_rects_family(
    font: &mut FontSystem,
    texts: &[String],
    base_line: usize,
    b0: usize,
    b1: usize,
    text_x: f32,
    text_y: f32,
    font_size: f32,
    line_h: f32,
    family: &[String],
) -> Vec<[f32; 4]> {
    if texts.is_empty() {
        return Vec::new();
    }
    let mut rects = Vec::new();
    let last = texts.len() - 1;
    for (i, text) in texts.iter().enumerate() {
        let start_b = if i == 0 { b0 } else { 0 };
        let end_b = if i == last { b1 } else { text.len() };
        let x0 = caret_x_family(
            font,
            text,
            start_b.min(text.len()),
            text_x,
            font_size,
            line_h,
            family,
        );
        let x1 = caret_x_family(
            font,
            text,
            end_b.min(text.len()),
            text_x,
            font_size,
            line_h,
            family,
        );
        let y = text_y + (base_line + i) as f32 * line_h;
        rects.push([x0, y, (x1 - x0).max(0.0), line_h]);
    }
    rects
}

/// 行号栏宽度（最大行号位数 + 两侧留白，物理像素）
pub fn gutter_width(
    font: &mut FontSystem,
    nlines: usize,
    font_size: f32,
    pad: f32,
) -> f32 {
    gutter_width_family(font, nlines, font_size, pad, &[])
}

/// A.31：带字体族的行号栏宽度（编辑视口必须走这条——行号栏与正文同族绘制）。
pub fn gutter_width_family(
    font: &mut FontSystem,
    nlines: usize,
    font_size: f32,
    pad: f32,
    family: &[String],
) -> f32 {
    let probe = "0".repeat(nlines.max(1).to_string().len());
    caret_x_family(
        font,
        &probe,
        probe.len(),
        0.0,
        font_size,
        font_size * 1.4,
        family,
    ) + 2.0 * pad
}

/// 滚动条几何（比例式 thumb）。无溢出 = None。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollGeom {
    pub track_x: f32,
    pub track_y: f32,
    pub track_h: f32,
    pub thumb_y: f32,
    pub thumb_h: f32,
}

pub fn scrollbar(
    track_x: f32,
    track_y: f32,
    track_h: f32,
    content_h: f32,
    viewport_h: f32,
    scroll_y: f32,
) -> Option<ScrollGeom> {
    if content_h <= viewport_h || viewport_h <= 0.0 {
        return None;
    }
    let thumb_h = (viewport_h / content_h * track_h).clamp(24.0, track_h);
    let max_scroll = clamp_scroll(scroll_y, viewport_h, content_h);
    let _ = max_scroll;
    let scrollable = content_h - viewport_h;
    let thumb_y = track_y + (scroll_y / scrollable) * (track_h - thumb_h);
    Some(ScrollGeom {
        track_x,
        track_y,
        track_h,
        thumb_y: thumb_y.clamp(track_y, track_y + track_h - thumb_h),
        thumb_h,
    })
}

/// scroll_y 钳位 [0, content_h - viewport_h]
pub fn clamp_scroll(scroll_y: f32, viewport_h: f32, content_h: f32) -> f32 {
    if content_h <= viewport_h {
        return 0.0;
    }
    scroll_y.clamp(0.0, content_h - viewport_h)
}

/// 拖动 thumb → 目标 scroll_y（pointer 物理像素 y；按 thumb 中心对齐指针）
pub fn scroll_from_pointer(
    pointer_y: f32,
    geom: &ScrollGeom,
    viewport_h: f32,
    content_h: f32,
) -> f32 {
    let scrollable = content_h - viewport_h;
    if geom.track_h - geom.thumb_h <= 0.0 {
        return 0.0;
    }
    let center = pointer_y - geom.thumb_h / 2.0 - geom.track_y;
    let ratio = center / (geom.track_h - geom.thumb_h);
    clamp_scroll(ratio * scrollable, viewport_h, content_h)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn font() -> FontSystem {
        FontSystem::new()
    }

    fn doc() -> Vec<String> {
        vec![
            "hello 世界".to_string(),
            "第二行中文".to_string(),
            String::new(),
            "tail".to_string(),
        ]
    }

    #[test]
    fn clamp_scroll_bounds_and_pins_last_line() {
        // 内容不溢出 → 恒 0
        assert_eq!(clamp_scroll(500.0, 600.0, 400.0), 0.0);
        // 溢出 → 钳到 [0, content-viewport]
        assert_eq!(clamp_scroll(-10.0, 600.0, 3400.0), 0.0);
        assert_eq!(clamp_scroll(99999.0, 600.0, 3400.0), 2800.0);
        // 最大 scroll 处最后一行（0 起 = total-1）至多位于视口底部的部分行内
        // （编辑器惯例：末行钉在底边，完全可见需底部留白；不追加空白滚区）
        let line_h = 34.0;
        let viewport_h = 600.0;
        let total = 100usize;
        let content_h = total as f32 * line_h + 16.0; // +2*pad
        let max_scroll = clamp_scroll(f32::MAX, viewport_h, content_h);
        let first0 = (max_scroll / line_h) as usize;
        let visible = (((viewport_h - 16.0) / line_h).floor() as usize).max(1);
        assert!(
            first0 + visible + 1 >= total,
            "末行至多被裁一行：first0={first0} visible={visible} total={total}"
        );
    }

    #[test]
    fn move_left_right_respects_utf8_boundaries() {
        let texts = doc();
        // 行1 "hello 世界"：h=0 e=1 l=2 l=3 o=4 ' '=5 你=6..9 世=9..12 界=12..15（len 15）
        let c = move_caret(&texts, CaretPos::new(0, 9), CaretMove::Left);
        assert_eq!(c, CaretPos::new(0, 6), "Left 跨过中文字节边界");
        let c = move_caret(&texts, c, CaretMove::Right);
        assert_eq!(c, CaretPos::new(0, 9), "Right 回到字符边界");
        let c = move_caret(&texts, CaretPos::new(1, 0), CaretMove::Left);
        assert_eq!(c, CaretPos::new(0, 12), "行首 Left 跳上一行（末字符「界」起点）");
        let c = move_caret(&texts, CaretPos::new(0, 15), CaretMove::Right);
        assert_eq!(c, CaretPos::new(1, 0), "行尾 Right 跳下一行行首");
    }

    #[test]
    fn move_up_down_clamps_to_line_len() {
        let texts = doc();
        // 行3 "tail" len 4；从行0 byte 8 下移两行 → 行2（空行）钳 0 → 行3 钳 4
        let c = move_caret(&texts, CaretPos::new(0, 8), CaretMove::Down);
        assert_eq!(c, CaretPos::new(1, 8));
        let c = move_caret(&texts, c, CaretMove::Down);
        assert_eq!(c, CaretPos::new(2, 0), "空行钳 0");
        let c = move_caret(&texts, CaretPos::new(3, 0), CaretMove::Up);
        assert_eq!(c, CaretPos::new(2, 0));
        // 末行 Down 停行尾
        let c = move_caret(&texts, CaretPos::new(3, 2), CaretMove::Down);
        assert_eq!(c, CaretPos::new(3, 4));
    }

    #[test]
    fn home_end_jump_line() {
        let texts = doc();
        let c = move_caret(&texts, CaretPos::new(1, 6), CaretMove::Home);
        assert_eq!(c, CaretPos::new(1, 0));
        let c = move_caret(&texts, c, CaretMove::End);
        assert_eq!(c, CaretPos::new(1, 15));
    }

    #[test]
    fn order_handles_reversed_selection() {
        let a = CaretPos::new(2, 1);
        let b = CaretPos::new(0, 3);
        let (s, e) = CaretPos::order(a, b);
        assert_eq!(s, b);
        assert_eq!(e, a);
    }

    #[test]
    fn caret_x_and_byte_at_x_roundtrip() {
        let mut font = font();
        let texts = doc();
        let (ox, fs, lh) = (40.0f32, 24.0f32, 34.0f32);
        for (li, text) in texts.iter().enumerate().filter(|(li, _)| *li != 2) {
            // 只测字符边界（len 或中文行首字符起点 3）
            for byte in [0usize, 3, text.len()] {
                let x = caret_x(&mut font, text, byte, ox, fs, lh);
                let back = byte_at_x(&mut font, text, x + 0.1, ox, fs, lh);
                assert_eq!(
                    back, byte,
                    "line {li} byte {byte} 往返失配（x={x}）"
                );
            }
        }
    }

    #[test]
    fn byte_at_x_midpoint_picks_side() {
        let mut font = font();
        let text = "ab";
        let (ox, fs, lh) = (0.0f32, 24.0f32, 34.0f32);
        // 不假设等宽：以首字形真实中点为判定基准
        let wa = caret_x(&mut font, text, 1, ox, fs, lh); // 'a' advance
        let mid_a = wa / 2.0;
        assert_eq!(byte_at_x(&mut font, text, mid_a - 1.0, ox, fs, lh), 0);
        assert_eq!(byte_at_x(&mut font, text, mid_a + 1.0, ox, fs, lh), 1);
        // 行尾外 → 行尾字节
        assert_eq!(byte_at_x(&mut font, text, wa * 3.0, ox, fs, lh), 2);
    }

    #[test]
    fn hit_caret_clamps_line_and_byte() {
        let mut font = font();
        let texts = doc();
        let (tx, ty, fs, lh) = (24.0f32, 24.0f32, 24.0f32, 34.0f32);
        // 负 y → 行 0；超底 → 末行；超右 → 行尾
        let c = hit_caret(&mut font, &texts, 0.0, -10.0, tx, ty, fs, lh, 0.0);
        assert_eq!(c.line, 0);
        let c = hit_caret(&mut font, &texts, 99999.0, ty + 3.5 * lh, tx, ty, fs, lh, 0.0);
        assert_eq!(c.line, 3);
        assert_eq!(c.byte, 4, "超右取行尾");
        // 滚动偏移折算：scroll_y = lh 后点击 ty 应命中行 1
        let c = hit_caret(&mut font, &texts, tx + 2.0, ty, tx, ty, fs, lh, lh);
        assert_eq!(c.line, 1);
    }

    #[test]
    fn selection_rects_single_and_multiline() {
        let mut font = font();
        let texts = vec!["hello 世界".to_string(), "第二行中文".to_string(), String::new(), "tail".to_string()];
        let (tx, ty, fs, lh) = (24.0f32, 24.0f32, 24.0f32, 34.0f32);
        // 单行选区（base=0，byte 0..5；调用方只传选区行）
        let r = selection_rects(&mut font, &texts[0..1], 0, 0, 5, tx, ty, fs, lh);
        assert_eq!(r.len(), 1);
        assert!(r[0][2] > 0.0 && (r[0][3] - lh).abs() < 1e-3);
        // 跨行（base=0，首行 byte5 → 末行 byte2，中间行整行、空行宽 0）
        let r = selection_rects(&mut font, &texts, 0, 5, 2, tx, ty, fs, lh);
        assert_eq!(r.len(), 4);
        assert_eq!(r[2][2], 0.0, "空行选区宽 0");
        assert!((r[2][1] - (ty + 2.0 * lh)).abs() < 1e-3, "y 跟随文档行号");
        // base>0：y 偏移正确
        let r = selection_rects(&mut font, &texts[3..], 3, 0, 4, tx, ty, fs, lh);
        assert_eq!(r.len(), 1);
        assert!((r[0][1] - (ty + 3.0 * lh)).abs() < 1e-3);
    }

    #[test]
    fn scrollbar_geometry_and_drag_math() {
        let (track_x, track_y, track_h) = (100.0f32, 0.0f32, 1000.0f32);
        let (content, viewport) = (4000.0f32, 1000.0f32);
        let g = scrollbar(track_x, track_y, track_h, content, viewport, 0.0).expect("有溢出");
        assert!((g.thumb_h - 250.0).abs() < 1e-3, "thumb=viewport/content 比例");
        assert_eq!(g.thumb_y, track_y);
        // 满滚动：thumb 到底
        let g2 = scrollbar(track_x, track_y, track_h, content, viewport, 3000.0).unwrap();
        assert!((g2.thumb_y - (track_h - g2.thumb_h)).abs() < 1e-3);
        // 拖动往返：指针在 thumb 中心 → scroll 回到原值
        let s = scroll_from_pointer(g2.thumb_y + g2.thumb_h / 2.0, &g2, viewport, content);
        assert!((s - 3000.0).abs() < 1e-3, "拖动数学往返（s={s}）");
        // 无溢出 → None
        assert!(scrollbar(track_x, track_y, track_h, content, content, 0.0).is_none());
        // 钳位
        assert_eq!(clamp_scroll(-5.0, viewport, content), 0.0);
        assert_eq!(clamp_scroll(9999.0, viewport, content), 3000.0);
    }

    #[test]
    fn gutter_width_grows_with_digits() {
        let mut font = font();
        let w1 = gutter_width(&mut font, 9, 24.0, 8.0);
        let w2 = gutter_width(&mut font, 100, 24.0, 8.0);
        let w3 = gutter_width(&mut font, 1000, 24.0, 8.0);
        assert!(w2 > w1 && w3 > w2, "行号位数增长须加宽（{w1}/{w2}/{w3}）");
    }

    /// A.31：字体族必须进入**测量**（不只是绘制）。
    ///
    /// 缺陷形态：`caret_x`/`byte_at_x` 只认 `Attrs::new()` ⇒ 用户换字体后
    /// 文字按新族画、选区/光标/命中仍按旧族算，长行越往后错得越多。
    /// 等宽族与缺省无衬线族的 'iiii' 宽度必然不同，是可判定的探针。
    #[test]
    fn family_aware_measurement_changes_advance() {
        let mut font = font();
        let mono = vec!["monospace".to_string()];
        let default_w = caret_x(&mut font, "iiii", 4, 0.0, 24.0, 34.0);
        let mono_w = caret_x_family(&mut font, "iiii", 4, 0.0, 24.0, 34.0, &mono);
        assert!(
            (mono_w - default_w).abs() > 1.0,
            "等宽族与缺省族的 'iiii' 宽度必须不同（{default_w} vs {mono_w}）"
        );
        // 测量与命中同族：族内 caret 位置反查必须回到同一字节边界
        let x1 = caret_x_family(&mut font, "iiii", 1, 0.0, 24.0, 34.0, &mono);
        assert_eq!(
            byte_at_x_family(&mut font, "iiii", x1 + 0.1, 0.0, 24.0, 34.0, &mono),
            1,
            "带族命中必须与带族测量自洽"
        );
    }

    /// 空族走旧语义（逐位相等）——老路径/测试不受 A.31 改造影响
    #[test]
    fn family_measurement_wrapper_keeps_legacy_semantics() {
        let mut font = font();
        assert_eq!(
            caret_x(&mut font, "abc", 2, 5.0, 20.0, 30.0),
            caret_x_family(&mut font, "abc", 2, 5.0, 20.0, 30.0, &[])
        );
        assert_eq!(
            gutter_width(&mut font, 120, 20.0, 8.0),
            gutter_width_family(&mut font, 120, 20.0, 8.0, &[])
        );
    }
}

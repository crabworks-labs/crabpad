//! V 线控件样式模型（CSS 子集解析，纯函数）。
//!
//! 上游是 Vue `patchProp` 里 style 对象展开后的 `style,<id>,<key>,<value>` op，
//! key 为 JS 侧写法（camelCase 或 kebab-case），value 为 CSS 文本（如 `"12px"`、
//! `"50%"`、`"#3b82f6"`、`"8px 16px"`）。本模块只负责解析进 `Style` 结构，
//! 不做任何布局/绘制——语义映射在 layout.rs / paint.rs。

/// 尺寸（taffy Dimension 的镜像，暂不引入 taffy 依赖到解析层）
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dim {
    Px(f32),
    Percent(f32),
    Auto,
}

/// 四边（top/right/bottom/left，CSS 简写 1-4 值展开后）
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Insets {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl Insets {
    pub fn all(v: f32) -> Self {
        Self { top: v, right: v, bottom: v, left: v }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlexDir {
    Row,
    Column,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentAlign {
    FlexStart,
    Center,
    FlexEnd,
    SpaceBetween,
    SpaceAround,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemsAlign {
    Stretch,
    Center,
    FlexStart,
    FlexEnd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextAlign {
    Left,
    Center,
    Right,
}

/// 一个控件的完整样式。默认 = 透明无背景、文本继承缺省（paint 层兜底）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Style {
    pub width: Option<Dim>,
    pub height: Option<Dim>,
    pub min_width: Option<Dim>,
    pub min_height: Option<Dim>,
    pub max_width: Option<Dim>,
    pub max_height: Option<Dim>,
    pub padding: Insets,
    pub margin: Insets,
    /// [row, column]（CSS gap 简写两值展开）
    pub gap: [f32; 2],
    pub flex_direction: Option<FlexDir>,
    pub justify_content: Option<ContentAlign>,
    pub align_items: Option<ItemsAlign>,
    /// 自身在交叉轴的对齐（CSS align-self:flex-end）。控件层无绝对定位，
    /// 浮层（查找面板等 position:absolute 右锚）用它在父行内右靠。
    pub align_self_end: bool,
    pub flex_grow: Option<f32>,
    pub flex_shrink: Option<f32>,
    pub flex_basis: Option<Dim>,
    pub background: Option<[f32; 4]>,
    pub border_color: Option<[f32; 4]>,
    pub border_width: f32,
    pub border_edges: Insets,
    pub border_radius: f32,
    pub opacity: Option<f32>,
    pub line_height: Option<f32>,
    pub color: Option<[f32; 4]>,
    pub font_size: Option<f32>,
    pub bold: bool,
    pub text_align: Option<TextAlign>,
}

impl Style {
    /// 把样式表派生的**长度量**从逻辑 px 缩放到物理 px（DPI）。
    ///
    /// 存在理由（R5 根因）：`sheet.rs` 的 Px 是**逻辑**值（老架构 CSS 口径），
    /// 而 taffy 视口 / GPU 表面是**物理**像素。200% 缩放下不做这个换算，整个
    /// chrome 只有一半大小（用户观感「窗口一块黑」——标题栏 44 物理 px 应 88、
    /// 13 物理 px 文字应 26，肉眼几乎读不出）。
    ///
    /// **只缩放样式表派生值**：JS inline style（`style,<id>,<key>,<value>` op）
    /// 在 `resolve_node` 里后于本函数应用，且占位 chrome 路径（app-entry.js 的
    /// `px()` 助手）**本来就已乘过 scale**——若连 inline 一起缩会双重放大
    /// （血训：app-entry.js:381 注释「不再乘 scale（双重缩放血训）」）。
    /// 百分比 / Auto / 纯比例量（flex-grow/shrink）与颜色不缩放。
    pub fn scale_all(&mut self, s: f32) {
        if s == 1.0 {
            return;
        }
        fn dim(d: &Option<Dim>, s: f32) -> Option<Dim> {
            match d {
                Some(Dim::Px(v)) => Some(Dim::Px(v * s)),
                other => *other,
            }
        }
        fn insets(i: &Insets, s: f32) -> Insets {
            Insets { top: i.top * s, right: i.right * s, bottom: i.bottom * s, left: i.left * s }
        }
        self.width = dim(&self.width, s);
        self.height = dim(&self.height, s);
        self.min_width = dim(&self.min_width, s);
        self.min_height = dim(&self.min_height, s);
        self.max_width = dim(&self.max_width, s);
        self.max_height = dim(&self.max_height, s);
        self.flex_basis = dim(&self.flex_basis, s);
        self.padding = insets(&self.padding, s);
        self.margin = insets(&self.margin, s);
        self.border_edges = insets(&self.border_edges, s);
        self.gap = [self.gap[0] * s, self.gap[1] * s];
        self.border_width *= s;
        self.border_radius *= s;
        if let Some(lh) = self.line_height {
            self.line_height = Some(lh * s);
        }
        if let Some(fs) = self.font_size {
            self.font_size = Some(fs * s);
        }
    }

    /// 逐条应用一条 `style,<key>,<value>` op（未知 key 静默忽略——CSS 超集容忍）。
    pub fn apply(&mut self, key: &str, value: &str) {
        match normalize_key(key).as_str() {
            "width" => self.width = Some(parse_dim(value)),
            "height" => self.height = Some(parse_dim(value)),
            "min-width" => self.min_width = Some(parse_dim(value)),
            "min-height" => self.min_height = Some(parse_dim(value)),
            "max-width" => self.max_width = Some(parse_dim(value)),
            "max-height" => self.max_height = Some(parse_dim(value)),
            "padding" => {
                let e = parse_len4(value);
                self.padding = Insets { top: e[0], right: e[1], bottom: e[2], left: e[3] };
            }
            "padding-top" => self.padding.top = parse_px(value),
            "padding-right" => self.padding.right = parse_px(value),
            "padding-bottom" => self.padding.bottom = parse_px(value),
            "padding-left" => self.padding.left = parse_px(value),
            "margin" => {
                let e = parse_len4(value);
                self.margin = Insets { top: e[0], right: e[1], bottom: e[2], left: e[3] };
            }
            "margin-top" => self.margin.top = parse_px(value),
            "margin-right" => self.margin.right = parse_px(value),
            "margin-bottom" => self.margin.bottom = parse_px(value),
            "margin-left" => self.margin.left = parse_px(value),
            "gap" => {
                let g = parse_len2(value);
                self.gap = [g[0], g[1]];
            }
            "row-gap" => self.gap[0] = parse_px(value),
            "column-gap" => self.gap[1] = parse_px(value),
            "flex-grow" => self.flex_grow = value.trim().parse().ok(),
            "flex-shrink" => self.flex_shrink = value.trim().parse().ok(),
            "flex-basis" => self.flex_basis = Some(parse_dim(value)),
            "flex" => {
                // MVP 只认 `flex: <number>`（等价 flex-grow）；`none`/`1 0 auto` 忽略
                self.flex_grow = Some(value.trim().parse().unwrap_or(0.0));
            }
            "flex-direction" => {
                self.flex_direction = match value.trim() {
                    "row" => Some(FlexDir::Row),
                    "column" => Some(FlexDir::Column),
                    _ => None,
                }
            }
            "justify-content" => {
                self.justify_content = match value.trim() {
                    "flex-start" => Some(ContentAlign::FlexStart),
                    "center" => Some(ContentAlign::Center),
                    "flex-end" => Some(ContentAlign::FlexEnd),
                    "space-between" => Some(ContentAlign::SpaceBetween),
                    "space-around" => Some(ContentAlign::SpaceAround),
                    _ => None,
                }
            }
            "align-items" => {
                self.align_items = match value.trim() {
                    "stretch" => Some(ItemsAlign::Stretch),
                    "center" => Some(ItemsAlign::Center),
                    "flex-start" => Some(ItemsAlign::FlexStart),
                    "flex-end" => Some(ItemsAlign::FlexEnd),
                    _ => None,
                }
            }
            "background" | "background-color" => self.background = parse_color(value),
            "border-color" => self.border_color = parse_color(value),
            "border-width" => self.border_width = parse_px(value),
            "border-top-width" => self.border_edges.top = parse_px(value),
            "border-right-width" => self.border_edges.right = parse_px(value),
            "border-bottom-width" => self.border_edges.bottom = parse_px(value),
            "border-left-width" => self.border_edges.left = parse_px(value),
            "border-radius" => self.border_radius = parse_px(value),
            "opacity" => self.opacity = value.trim().parse::<f32>().ok().map(|v| v.clamp(0.0, 1.0)),
            "color" => self.color = parse_color(value),
            "font-size" => self.font_size = Some(parse_px(value)),
            "line-height" => self.line_height = Some(parse_px(value)),
            "font-weight" => {
                let v = value.trim();
                self.bold = matches!(v, "bold" | "bolder" | "600" | "700" | "800" | "900")
                    || (v.ends_with('0') && v.parse::<f32>().map(|f| f >= 600.0).unwrap_or(false));
            }
            "text-align" => {
                self.text_align = match value.trim() {
                    "left" => Some(TextAlign::Left),
                    "center" => Some(TextAlign::Center),
                    "right" => Some(TextAlign::Right),
                    _ => None,
                }
            }
            _ => {}
        }
    }
}

/// `fontSize` → `font-size`、`flexGrow` → `flex-grow`（camelCase 归一）。
/// 非字母/数字字符原样保留（`background-color` 已含横线不动）。
pub fn normalize_key(key: &str) -> String {
    let mut out = String::with_capacity(key.len() + 4);
    for (i, ch) in key.chars().enumerate() {
        if ch.is_ascii_uppercase() && i > 0 {
            out.push('-');
        }
        out.push(ch.to_ascii_lowercase());
    }
    out
}

/// `"12px"` / `"0"` / `"12.5"` → 数值（无单位按 px 兜底；无法解析 → 0）
pub fn parse_px(value: &str) -> f32 {
    let v = value.trim();
    let num = v
        .strip_suffix("px")
        .map(str::trim)
        .unwrap_or(v);
    num.parse().unwrap_or(0.0)
}

pub fn parse_dim(value: &str) -> Dim {
    let v = value.trim();
    if v.eq_ignore_ascii_case("auto") {
        return Dim::Auto;
    }
    if let Some(p) = v.strip_suffix('%') {
        if let Ok(f) = p.trim().parse::<f32>() {
            return Dim::Percent(f / 100.0);
        }
        return Dim::Auto;
    }
    if let Some(p) = v.strip_suffix("px") {
        if let Ok(f) = p.trim().parse() {
            return Dim::Px(f);
        }
        return Dim::Auto;
    }
    if let Ok(f) = v.parse() {
        return Dim::Px(f);
    }
    Dim::Auto
}

/// CSS 1-4 值简写 → [top, right, bottom, left]
pub fn parse_len4(value: &str) -> [f32; 4] {
    let xs: Vec<f32> = value.split_whitespace().map(parse_px).collect();
    match xs.len() {
        1 => [xs[0]; 4],
        2 => [xs[0], xs[1], xs[0], xs[1]],
        3 => [xs[0], xs[1], xs[2], xs[1]],
        4 => [xs[0], xs[1], xs[2], xs[3]],
        _ => [0.0; 4],
    }
}

/// CSS 1-2 值简写（gap 用）→ [first, second]（单值复制）
fn parse_len2(value: &str) -> [f32; 2] {
    let xs: Vec<f32> = value.split_whitespace().map(parse_px).collect();
    match xs.len() {
        1 => [xs[0], xs[0]],
        2 => [xs[0], xs[1]],
        _ => [0.0, 0.0],
    }
}

/// `#rgb` / `#rrggbb` / `#rrggbbaa` → [r, g, b, a]（sRGB 0-1 直通，渲染目标非 sRGB）
pub fn parse_color(value: &str) -> Option<[f32; 4]> {
    let v = value.trim();
    let h = v.strip_prefix('#')?;
    let mut buf = [0u8; 4];
    let mut n = 0usize;
    match h.len() {
        3 | 4 => {
            for (i, ch) in h.chars().enumerate() {
                let d = u8::from_str_radix(&ch.to_string(), 16).ok()?;
                buf[i] = d * 0x11;
                n += 1;
            }
        }
        6 | 8 => {
            for (i, s) in h.as_bytes().chunks(2).enumerate() {
                let d = u8::from_str_radix(std::str::from_utf8(s).ok()?, 16).ok()?;
                buf[i] = d;
                n += 1;
            }
        }
        _ => return None,
    }
    if n < 3 {
        return None;
    }
    let alpha = if n == 4 { buf[3] as f32 / 255.0 } else { 1.0 };
    Some([
        buf[0] as f32 / 255.0,
        buf[1] as f32 / 255.0,
        buf[2] as f32 / 255.0,
        alpha,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_camel_case_keys() {
        assert_eq!(normalize_key("fontSize"), "font-size");
        assert_eq!(normalize_key("flexDirection"), "flex-direction");
        assert_eq!(normalize_key("background-color"), "background-color");
        assert_eq!(normalize_key("width"), "width");
        assert_eq!(normalize_key("fontWeight"), "font-weight");
    }

    #[test]
    fn parse_dim_matrix() {
        assert_eq!(parse_dim("100px"), Dim::Px(100.0));
        assert_eq!(parse_dim("50%"), Dim::Percent(0.5));
        assert_eq!(parse_dim("auto"), Dim::Auto);
        assert_eq!(parse_dim("0"), Dim::Px(0.0));
        assert_eq!(parse_dim("garbage"), Dim::Auto);
        assert_eq!(parse_dim("12.5px"), Dim::Px(12.5));
    }

    #[test]
    fn len4_expansion() {
        assert_eq!(parse_len4("8px"), [8.0; 4]);
        assert_eq!(parse_len4("8px 16px"), [8.0, 16.0, 8.0, 16.0]);
        assert_eq!(parse_len4("8px 16px 12px"), [8.0, 16.0, 12.0, 16.0]);
        assert_eq!(parse_len4("1px 2px 3px 4px"), [1.0, 2.0, 3.0, 4.0]);
    }

    #[test]
    fn color_formats() {
        assert_eq!(parse_color("#3b82f6"), Some([0x3b as f32 / 255.0, 0x82 as f32 / 255.0, 0xf6 as f32 / 255.0, 1.0]));
        assert_eq!(parse_color("#fff"), Some([1.0, 1.0, 1.0, 1.0]));
        assert_eq!(parse_color("#3b82f680"), Some([0x3b as f32 / 255.0, 0x82 as f32 / 255.0, 0xf6 as f32 / 255.0, 0x80 as f32 / 255.0]));
        assert_eq!(parse_color("red"), None);
        assert_eq!(parse_color(""), None);
        assert_eq!(parse_color("#12345"), None);
    }

    #[test]
    fn style_apply_full_tree() {
        let mut s = Style::default();
        s.apply("padding", "8px 16px");
        s.apply("gap", "12px");
        s.apply("flexDirection", "column");
        s.apply("justifyContent", "center");
        s.apply("alignItems", "stretch");
        s.apply("background", "#101628");
        s.apply("color", "#e8eaf2");
        s.apply("fontSize", "22px");
        s.apply("fontWeight", "bold");
        s.apply("width", "50%");
        s.apply("flex", "1");
        s.apply("textAlign", "center");
        assert_eq!(s.padding, Insets { top: 8.0, right: 16.0, bottom: 8.0, left: 16.0 });
        assert_eq!(s.gap, [12.0, 12.0]);
        assert_eq!(s.flex_direction, Some(FlexDir::Column));
        assert_eq!(s.justify_content, Some(ContentAlign::Center));
        assert_eq!(s.align_items, Some(ItemsAlign::Stretch));
        assert_eq!(s.background, parse_color("#101628"));
        assert_eq!(s.color, parse_color("#e8eaf2"));
        assert_eq!(s.font_size, Some(22.0));
        assert!(s.bold);
        assert_eq!(s.width, Some(Dim::Percent(0.5)));
        assert_eq!(s.flex_grow, Some(1.0));
        assert_eq!(s.text_align, Some(TextAlign::Center));
    }

    #[test]
    fn unknown_key_ignored() {
        let mut s = Style::default();
        s.apply("transform", "rotate(1deg)");
        s.apply("cursor", "pointer");
        assert_eq!(s, Style::default());
    }

    #[test]
    fn single_edge_overrides() {
        let mut s = Style::default();
        s.apply("padding", "10px");
        s.apply("padding-top", "20px");
        assert_eq!(s.padding, Insets { top: 20.0, right: 10.0, bottom: 10.0, left: 10.0 });
    }
}

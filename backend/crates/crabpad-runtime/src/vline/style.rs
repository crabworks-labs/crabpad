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

/// 延迟到布局后求值的 affine inset：`percent * containing_axis + px`。
/// 百分比为比例（100% = 1）；DPI 只缩放 px，不改变包含块系数。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CalcInset {
    pub percent: f32,
    pub px: f32,
}

/// 仅接受有限的 `calc(<px|%> [+|- <px|%>]...)`。不支持乘除、嵌套、
/// 其它单位或未替换变量；拒绝整条而不是伪造一个视口近似值。
pub(crate) fn parse_calc_inset(value: &str) -> Option<CalcInset> {
    let inner = value.trim().strip_prefix("calc(")?.strip_suffix(')')?.trim();
    let tokens: Vec<&str> = inner.split_whitespace().collect();
    if tokens.is_empty() || tokens.len() % 2 == 0 {
        return None;
    }
    let mut out = CalcInset { percent: 0.0, px: 0.0 };
    let mut sign = 1.0;
    for (i, token) in tokens.iter().enumerate() {
        if i % 2 == 1 {
            sign = match *token { "+" => 1.0, "-" => -1.0, _ => return None };
            continue;
        }
        let (number, percent) = match token.strip_suffix("px") {
            Some(n) => (n, false),
            None => (token.strip_suffix('%')?, true),
        };
        let n = number.parse::<f32>().ok()?;
        if !n.is_finite() {
            return None;
        }
        if percent { out.percent += sign * (n / 100.0); }
        else { out.px += sign * n; }
        if !out.percent.is_finite() || !out.px.is_finite() {
            return None;
        }
    }
    Some(out)
}

/// Bounded CSS min/max/clamp expressions. Percentages retain their containing
/// axis until layout; pixel terms alone participate in DPI scaling.
#[derive(Clone, Debug, PartialEq)]
pub enum SizeMath {
    Length(CalcInset),
    Min(Vec<Self>),
    Max(Vec<Self>),
    Clamp(Box<[Self; 3]>),
    /// Presentation only: evaluate both endpoints before mixing, including branch changes.
    Mix(Box<[Self; 2]>, f32),
}

impl SizeMath {
    pub fn parse(value: &str) -> Option<Self> {
        if value.len() > 4096 { return None; }
        let mut budget = 128;
        Self::parse_at(value, 0, &mut budget)
    }

    fn parse_at(value: &str, depth: usize, budget: &mut usize) -> Option<Self> {
        if depth > 16 || *budget == 0 { return None; }
        *budget -= 1;
        let value = value.trim();
        if value.starts_with("calc(") { return parse_calc_inset(value).map(Self::Length); }
        for name in ["min", "max", "clamp"] {
            let Some(inner) = value.strip_prefix(name).and_then(|value| value.strip_prefix('(')).and_then(|value| value.strip_suffix(')')) else { continue; };
            let args = split_top_level(inner, ',');
            if args.is_empty() || args.len() > 32 || (name == "clamp" && args.len() != 3) { return None; }
            let args: Option<Vec<_>> = args.into_iter().map(|arg| Self::parse_at(arg, depth + 1, budget)).collect();
            let args = args?;
            return Some(match name { "min" => Self::Min(args), "max" => Self::Max(args),
                _ => Self::Clamp(Box::new(args.try_into().ok()?)) });
        }
        let (number, percent) = if let Some(number) = value.strip_suffix("px") { (number, false) }
            else if let Some(number) = value.strip_suffix('%') { (number, true) }
            else if value == "0" { (value, false) } else { return None; };
        let number = number.trim().parse::<f32>().ok()?;
        if !number.is_finite() || number.abs() > 1_000_000.0 { return None; }
        Some(Self::Length(if percent { CalcInset { percent: number / 100.0, px: 0.0 } }
            else { CalcInset { percent: 0.0, px: number } }))
    }

    pub(crate) fn resolve(&self, axis: f32) -> Option<f32> {
        let value = match self {
            Self::Length(value) => value.percent * axis + value.px,
            Self::Min(args) => args.iter().map(|value| value.resolve(axis)).collect::<Option<Vec<_>>>()?.into_iter().reduce(f32::min)?,
            Self::Max(args) => args.iter().map(|value| value.resolve(axis)).collect::<Option<Vec<_>>>()?.into_iter().reduce(f32::max)?,
            Self::Clamp(args) => args[0].resolve(axis)?.max(args[1].resolve(axis)?.min(args[2].resolve(axis)?)),
            Self::Mix(args, progress) => {
                let (from, to) = (args[0].resolve(axis)?, args[1].resolve(axis)?);
                from + (to - from) * progress
            },
        };
        value.is_finite().then_some(value)
    }

    pub(crate) fn interpolate(&self, to: &Self, progress: f64) -> Option<Self> {
        fn count(value: &SizeMath, depth: usize, budget: &mut usize) -> bool {
            if depth > 32 || *budget == 0 { return false; }
            *budget -= 1;
            match value {
                SizeMath::Length(_) => true,
                SizeMath::Min(args) | SizeMath::Max(args) => args.iter().all(|value| count(value, depth + 1, budget)),
                SizeMath::Clamp(args) => args.iter().all(|value| count(value, depth + 1, budget)),
                SizeMath::Mix(args, _) => args.iter().all(|value| count(value, depth + 1, budget)),
            }
        }
        if !progress.is_finite() { return None; }
        let mut budget = 1024;
        if !count(self, 0, &mut budget) || !count(to, 0, &mut budget) { return None; }
        if progress == 0.0 { return Some(self.clone()); }
        if progress == 1.0 { return Some(to.clone()); }
        Some(Self::Mix(Box::new([self.clone(), to.clone()]), progress as f32))
    }

    fn scale_lengths(&mut self, scale: f32) {
        match self { Self::Length(value) => value.px *= scale,
            Self::Min(args) | Self::Max(args) => for value in args { value.scale_lengths(scale); },
            Self::Clamp(args) => for value in args.iter_mut() { value.scale_lengths(scale); },
            Self::Mix(args, _) => for value in args.iter_mut() { value.scale_lengths(scale); } }
    }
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
    /// `stretch`：轨道/行拉伸填满容器（grid 的 align-content 默认值）。
    Stretch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemsAlign {
    Stretch,
    Center,
    FlexStart,
    FlexEnd,
}

/// CSS Grid 单条轨道尺寸（`grid-template-*` 的组成单元）。
///
/// 只建模布局需要的子集：固定长度 / 百分比 / 弹性系数 / 内在尺寸 / fit-content。
/// `min()`/`max()`/`clamp()` 这类数学函数在解析期按「能折成 px 就折」处理，
/// 折不出来的（含百分比歧义）退化为 `Auto`——宁可退化成内容尺寸也不臆造宽度。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GridTrackSize {
    Px(f32),
    /// 0.0–1.0（与 `Dim::Percent` 同口径）
    Percent(f32),
    Fr(f32),
    Auto,
    MinContent,
    MaxContent,
    FitContent(f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridTrack {
    pub min: GridTrackSize,
    pub max: GridTrackSize,
}

/// `repeat()` 的重复方式。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridRepeat {
    AutoFill,
    AutoFit,
    Count(u16),
}

/// `grid-template-columns/rows` 的一项：单轨道或一组重复轨道。
#[derive(Clone, Debug, PartialEq)]
pub enum GridTemplateComponent {
    Single(GridTrack),
    Repeat(GridRepeat, Vec<GridTrack>),
}

/// `grid-row` / `grid-column` 的一侧（起/止）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridLine {
    Auto,
    Line(i16),
    Span(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextAlign {
    Left,
    Center,
    Right,
}

/// CSS 解析树遵循 content-box 初始值；未经 CSS resolve 的旧构造树保留
/// Taffy 的 border-box 缺省（Style.box_sizing = None），不改变旧工具夹具。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoxSizing {
    ContentBox,
    BorderBox,
}

/// CSS `display`（taffy 只有块/弹性/网格三种布局算法；inline 系按内容收缩，
/// 用 `Flex` 近似，`inline-block` 的收缩语义在 flex 容器内由 flex-basis:auto 兜住）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayKind {
    Block,
    Flex,
    Grid,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VisibilityKind {
    Visible,
    Hidden,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PositionKind {
    Relative,
    /// Normal-flow box; insets constrain its presented position against the scrollport.
    Sticky,
    Absolute,
    /// `position: fixed`。Taffy 无 fixed 概念，落图时按绝对定位处理；包含块
    /// 语义由 layout 的包含块修正遍执行：只有 transform 祖先劫持它，否则以
    /// 初始包含块（视口）为准——定位祖先不劫持 fixed。
    Fixed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverflowKind {
    Visible,
    Hidden,
    Clip,
    Scroll,
    Auto,
}

/// CSS `pointer-events`：本引擎只需要「能不能被命中」这一维。
/// 除 `none` 外的一切写法（`auto`/`all`/SVG 的 `visiblePainted`…）都按可命中，
/// 因为 naive 只用 `none` 关、用 `all` 在后代上重新开启。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerEvents {
    Auto,
    None,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UserSelect {
    #[default]
    Auto,
    None,
    Text,
    All,
}

/// CSS `cursor`（2026-10-31 菜单批，此前在「登记不消费」清单里）：宿主在
/// 命中层沿祖先取最近声明值并映射到 OS 窗口光标（winit CursorIcon）。
/// naive 的交互面（选项行/按钮/输入框）大量声明 `cursor: pointer`——
/// 缺这个映射时悬浮交互面全是默认箭头（用户报「悬浮变小手未实现」）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorKind {
    Pointer,
    Text,
    Default,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlexWrapKind {
    NoWrap,
    Wrap,
    WrapReverse,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhiteSpaceKind {
    Normal,
    NoWrap,
    Pre,
    PreWrap,
    PreLine,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextOverflowKind {
    Clip,
    Ellipsis,
}

/// 无单位倍率继承后按消费节点字号求值；em 在声明节点字号确定后转成长度。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LineHeight {
    Px(f32),
    Number(f32),
    Em(f32),
}

/// A corner keeps horizontal/vertical lengths typed until the border box is known.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CornerRadius(pub [CalcInset; 2]);

impl CornerRadius {
    fn parse(value: &str) -> Option<Self> {
        let values: Option<Vec<_>> = split_grid_tokens(value).into_iter().map(|value| {
            let (dim, calc) = parse_inset_value(value).or_else(|| parse_em_token(value)
                .filter(|value| value.is_finite() && *value >= 0.0 && *value <= 65536.0)
                .map(|_| (Dim::Px(0.0), None)))?;
            let length = calc.unwrap_or(match dim { Dim::Px(px) => CalcInset { px, percent: 0.0 },
                Dim::Percent(percent) => CalcInset { px: 0.0, percent }, Dim::Auto => return None });
            (length.px.is_finite() && length.percent.is_finite() && length.px >= 0.0
                && length.percent >= 0.0 && length.px <= 65536.0 && length.percent <= 65536.0).then_some(length)
        }).collect();
        match values?.as_slice() { [a] => Some(Self([*a; 2])), [a, b] => Some(Self([*a, *b])), _ => None }
    }
    pub(crate) fn scale(&mut self, scale: f32) { for length in &mut self.0 { length.px *= scale; } }
    pub(crate) fn resolve(self, size: [f32; 2]) -> [f32; 2] {
        std::array::from_fn(|axis| (self.0[axis].px + self.0[axis].percent * size[axis]).max(0.0))
    }
}

/// Text decorations use the shaped line's width, without reserving layout space.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DecorationStyle {
    #[default]
    Solid,
    Double,
    Dotted,
    Dashed,
    Wavy,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum DecorationLength {
    #[default]
    Auto,
    FromFont,
    Px(f32),
    Em(f32),
    Percent(f32),
}

impl DecorationLength {
    fn parse(value: &str, thickness: bool) -> Option<Self> {
        if value.eq_ignore_ascii_case("auto") { return Some(Self::Auto); }
        if thickness && value.eq_ignore_ascii_case("from-font") { return Some(Self::FromFont); }
        let (number, unit) = if let Some(number) = value.strip_suffix("px") { (number, 0) }
            else if let Some(number) = value.strip_suffix("em") { (number, 1) }
            else if let Some(number) = value.strip_suffix('%') { (number, 2) }
            else if value == "0" { (value, 0) } else { return None; };
        let number = number.parse::<f32>().ok()?;
        if !number.is_finite() || number.abs() > 65536.0 || (thickness && number < 0.0) { return None; }
        Some(match unit { 0 => Self::Px(number), 1 => Self::Em(number), _ => Self::Percent(number / 100.0) })
    }

    fn scale_lengths(&mut self, scale: f32) {
        if let Self::Px(value) = self { *value *= scale; }
    }

    pub(crate) fn resolve(self, size: f32, automatic: f32) -> f32 {
        match self { Self::Auto | Self::FromFont => automatic, Self::Px(value) => value,
            Self::Em(value) | Self::Percent(value) => value * size }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextDecoration {
    pub lines: u8,
    pub style: DecorationStyle,
    /// None is currentColor, evaluated on the box that originates the line.
    pub color: Option<[f32; 4]>,
    pub thickness: DecorationLength,
}

impl TextDecoration {
    pub const UNDERLINE: u8 = 1;
    pub const OVERLINE: u8 = 2;
    pub const LINE_THROUGH: u8 = 4;

    fn line(token: &str) -> Option<u8> {
        match token { "underline" => Some(Self::UNDERLINE), "overline" => Some(Self::OVERLINE),
            "line-through" => Some(Self::LINE_THROUGH), _ => None }
    }

    fn style(token: &str) -> Option<DecorationStyle> {
        match token { "solid" => Some(DecorationStyle::Solid), "double" => Some(DecorationStyle::Double),
            "dotted" => Some(DecorationStyle::Dotted), "dashed" => Some(DecorationStyle::Dashed),
            "wavy" => Some(DecorationStyle::Wavy), _ => None }
    }

    fn lines(value: &str) -> Option<u8> {
        if value.eq_ignore_ascii_case("none") { return Some(0); }
        let mut lines = 0;
        for token in value.split_whitespace() {
            let bit = Self::line(&token.to_ascii_lowercase())?;
            if lines & bit != 0 { return None; }
            lines |= bit;
        }
        (lines != 0).then_some(lines)
    }

    fn parse(value: &str) -> Option<Self> {
        if value.len() > 2048 { return None; }
        let mut result = Self::default();
        let (mut line, mut style, mut color, mut thickness) = (false, false, false, false);
        let tokens = split_grid_tokens(value);
        if tokens.is_empty() || tokens.len() > 8 { return None; }
        for token in tokens {
            let lower = token.to_ascii_lowercase();
            if let Some(bit) = Self::line(&lower) {
                if (line && result.lines == 0) || result.lines & bit != 0 { return None; }
                result.lines |= bit;
                line = true;
            } else if lower == "none" {
                if line { return None; }
                line = true;
            } else if let Some(value) = Self::style(&lower) {
                if style { return None; }
                result.style = value;
                style = true;
            } else if let Some(value) = DecorationLength::parse(&lower, true) {
                if thickness { return None; }
                result.thickness = value;
                thickness = true;
            } else {
                if color { return None; }
                result.color = if lower == "currentcolor" { None }
                    else { Some(parse_color(token).filter(|color| color.iter().all(|value| value.is_finite()))?) };
                color = true;
            }
        }
        Some(result)
    }
}

/// 单条 `box-shadow`（源序全部保留，paint 逐层出一个解析式阴影 quad）
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoxShadow {
    pub inset: bool,
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: [f32; 4],
}

/// SVG 可继承的绘制值；currentColor 必须等到最终图形才取本节点 color。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SvgPaint {
    None,
    CurrentColor,
    Color([f32; 4]),
}

impl SvgPaint {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "none" => Some(Self::None),
            "currentcolor" => Some(Self::CurrentColor),
            "black" => Some(Self::Color([0.0, 0.0, 0.0, 1.0])),
            "white" => Some(Self::Color([1.0; 4])),
            "red" => Some(Self::Color([1.0, 0.0, 0.0, 1.0])),
            "green" => Some(Self::Color([0.0, 0.5, 0.0, 1.0])),
            "blue" => Some(Self::Color([0.0, 0.0, 1.0, 1.0])),
            "gray" | "grey" => Some(Self::Color([0.5, 0.5, 0.5, 1.0])),
            _ => parse_color(value).map(Self::Color),
        }
    }

    pub(crate) fn color(self, current: [f32; 4], alpha: f32) -> Option<[f32; 4]> {
        let mut color = match self { Self::None => return None, Self::CurrentColor => current, Self::Color(color) => color };
        color[3] *= alpha;
        Some(color)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Outline {
    pub width: f32,
    pub offset: f32,
    pub color: Option<[f32; 4]>,
    pub solid: bool,
}

impl Default for Outline {
    fn default() -> Self { Self { width: 3.0, offset: 0.0, color: None, solid: false } }
}

/// 一个控件的完整样式。默认 = 透明无背景、文本继承缺省（paint 层兜底）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ObjectFit {
    #[default]
    Fill,
    Contain,
    Cover,
    None,
    ScaleDown,
}

/// Object position uses the space left after fitting, not the container size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObjectPosition(pub [CalcInset; 2]);

impl Default for ObjectPosition {
    fn default() -> Self { Self([CalcInset { percent: 0.5, px: 0.0 }; 2]) }
}

impl ObjectPosition {
    fn parse(value: &str) -> Option<Self> {
        if value.len() > 4096 { return None; }
        let lower = value.to_ascii_lowercase();
        let parts = split_grid_tokens(&lower);
        let center = CalcInset { percent: 0.5, px: 0.0 };
        let edge = |value: &str| match value {
            "left" => Some((0, 0.0)), "right" => Some((0, 1.0)),
            "top" => Some((1, 0.0)), "bottom" => Some((1, 1.0)), _ => None,
        };
        let length = |value: &str| -> Option<CalcInset> {
            if value.starts_with("calc(") { return parse_calc_inset(value); }
            let (number, percent) = if value == "0" { (value, false) }
                else if let Some(n) = value.strip_suffix("px") { (n, false) }
                else { (value.strip_suffix('%')?, true) };
            let number = number.parse::<f32>().ok().filter(|n| n.is_finite())?;
            Some(if percent { CalcInset { percent: number / 100.0, px: 0.0 } }
                else { CalcInset { percent: 0.0, px: number } })
        };
        let axis = |value: &str, wanted: usize| -> Option<CalcInset> {
            if value == "center" { return Some(center); }
            if let Some((which, percent)) = edge(value) {
                return (which == wanted).then_some(CalcInset { percent, px: 0.0 });
            }
            length(value)
        };
        match parts.as_slice() {
            [one] => {
                if edge(one).is_some_and(|(which, _)| which == 1) { Some(Self([center, axis(one, 1)?])) }
                else { Some(Self([axis(one, 0)?, center])) }
            },
            [first, second] => {
                if edge(first).is_some_and(|(which, _)| which == 1) || edge(second).is_some_and(|(which, _)| which == 0) {
                    if (*first != "center" && edge(first).is_none()) || (*second != "center" && edge(second).is_none()) { return None; }
                    Some(Self([axis(second, 0)?, axis(first, 1)?]))
                } else { Some(Self([axis(first, 0)?, axis(second, 1)?])) }
            },
            parts if (3..=4).contains(&parts.len()) => {
                let mut values = [None, None];
                let (mut at, mut centers, mut groups) = (0, 0, 0);
                while at < parts.len() {
                    groups += 1;
                    if parts[at] == "center" { centers += 1; at += 1; continue; }
                    let (which, percent) = edge(parts[at])?;
                    if values[which].is_some() { return None; }
                    at += 1;
                    let offset = parts.get(at).and_then(|value| length(value));
                    let mut value = CalcInset { percent, px: 0.0 };
                    if let Some(offset) = offset {
                        let direction = if percent == 1.0 { -1.0 } else { 1.0 };
                        value.percent += direction * offset.percent;
                        value.px = direction * offset.px;
                        at += 1;
                    }
                    values[which] = Some(value);
                }
                if groups != 2 || values.iter().filter(|v| v.is_none()).count() != centers { return None; }
                Some(Self(values.map(|v| v.unwrap_or(center))))
            },
            _ => None,
        }
    }

    fn scale_lengths(&mut self, scale: f32) {
        for value in &mut self.0 { value.px *= scale; }
    }

    pub(crate) fn resolve(self, free: [f32; 2]) -> [f32; 2] {
        [self.0[0].percent * free[0] + self.0[0].px, self.0[1].percent * free[1] + self.0[1].px]
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Style {
    pub width: Option<Dim>,
    pub height: Option<Dim>,
    /// Affine width/height expressions, resolved against the containing box.
    pub(crate) size_calc: [Option<CalcInset>; 2],
    /// width/height, minimum and maximum axes share the same deferred math type.
    pub(crate) size_math: [Option<SizeMath>; 6],
    size_inherit: [bool; 6],
    /// SVG viewBox ratio; the automatic axis resolves after CSS percentages.
    pub(crate) intrinsic_ratio: Option<f32>,
    pub min_width: Option<Dim>,
    pub min_height: Option<Dim>,
    pub max_width: Option<Dim>,
    pub max_height: Option<Dim>,
    pub padding: Insets,
    pub margin: Insets,
    /// [row, column]（CSS gap 简写两值展开）
    pub gap: [f32; 2],
    /// CSS 声明的 typed companion（top/right/bottom/left；gap 为 row/column）。
    /// 旧手写样式仍可直接写 Insets/f32；None 时读取这些旧字段。
    /// 百分比与 margin:auto 必须保留到 Taffy，不能在解析期冒充 0px。
    pub padding_values: [Option<Dim>; 4],
    pub margin_values: [Option<Dim>; 4],
    pub gap_values: [Option<Dim>; 2],
    pub box_sizing: Option<BoxSizing>,
    pub flex_direction: Option<FlexDir>,
    pub justify_content: Option<ContentAlign>,
    pub align_items: Option<ItemsAlign>,
    /// 自身在交叉轴的对齐（CSS align-self）。控件层无绝对定位时，浮层
    /// （查找面板等 position:absolute 右锚）用 flex-end 在父行内右靠；
    /// 查找面板「＋ 添加条件」用 flex-start 收缩到内容宽（缺省 stretch 会通栏）。
    pub align_self: Option<ItemsAlign>,
    pub flex_grow: Option<f32>,
    pub flex_shrink: Option<f32>,
    pub flex_basis: Option<Dim>,
    pub flex_wrap: Option<FlexWrapKind>,
    /// CSS `display`（None = 未声明，由 UA 缺省/回退策略决定）
    pub display: Option<DisplayKind>,
    pub visibility: Option<VisibilityKind>,
    pub position: Option<PositionKind>,
    /// CSS `inset`：top/right/bottom/left（`Option<Dim>`；None = 未声明）
    pub inset: [Option<Dim>; 4],
    /// 混合 px/% inset 的延迟表达式；inset 同边保留 Percent 占位，供首遍布局。
    pub inset_calc: [Option<CalcInset>; 4],
    /// CSS 2D transform list; lengths are physical after scale_all, percentages
    /// resolve against the node's border box after layout. None creates no context.
    pub transform: Option<super::transform::Transform>,
    pub transform_origin: super::transform::TransformOrigin,
    transform_inherit: bool,
    transform_origin_inherit: bool,
    /// 绘制层叠序（同层兄弟按 z-index 稳定排序；None/auto 视为 0）
    pub z_index: Option<i32>,
    pub overflow_x: Option<OverflowKind>,
    pub overflow_y: Option<OverflowKind>,
    pub object_fit: ObjectFit,
    pub object_position: ObjectPosition,
    pub(crate) image_size: Option<[f32; 2]>,
    object_fit_inherit: bool,
    object_position_declared: bool,
    /// CSS `pointer-events`——命中层用（`layout::hit_test` / `hit_test_deep`）。
    ///
    /// 此前引擎**完全没有**这个字段，样式表里的 `pointer-events` 全被当未识别
    /// 属性丢弃。naive 大量用它把装饰层（`.n-button__border`、`.n-input__placeholder`、
    /// `.n-dropdown-offset-container`…）设成对指针透明；丢掉后这些**绝对定位、
    /// 铺满父盒**的装饰层就成了最深命中节点，兄弟方向真正挂 handler 的节点
    /// 再也收不到 `mouseenter`/`click`（真机症状：naive 下拉的二级子菜单永远
    /// 不出现——`offset-container` 正好盖在挂 `handleMouseEnter` 的
    /// `.n-dropdown-option-body` 之上）。
    ///
    /// CSS 里这是**继承属性**：`None` = 本节点未声明，由命中层沿祖先取最近声明值。
    pub pointer_events: Option<PointerEvents>,
    pub user_select: Option<UserSelect>,
    user_select_inherit: bool,
    /// CSS `cursor`（继承属性）：`None` = 未声明，命中层沿祖先取最近声明值。
    pub cursor: Option<CursorKind>,
    pub box_shadow: Vec<BoxShadow>,
    pub white_space: Option<WhiteSpaceKind>,
    pub overflow_wrap_anywhere: Option<bool>,
    pub text_overflow: Option<TextOverflowKind>,
    pub background: Option<[f32; 4]>,
    pub border_color: Option<[f32; 4]>,
    border_colors: [Option<[f32; 4]>; 4],
    border_color_explicit: [bool; 4],
    /// `::placeholder` 的 `color` 声明（提取层重编码为 `__placeholder-color`）。
    /// 组件库用它隐藏原生占位符、由自己的 placeholder 元素接管显示；缺省走
    /// paint 层「前景色 0.62 降透明」的回退策略。
    pub placeholder_color: Option<[f32; 4]>,
    pub border_width: f32,
    pub border_edges: Insets,
    /// CSS 已显式写过的边；允许 longhand 把旧统一边宽减小或清零。
    /// 未写过的边仍兼容手写 sheet 的 border_width / border_edges 兜底。
    border_explicit: [bool; 4],
    pub border_radius: f32,
    /// Legacy uniform mirror; corner consumers use the typed companion below.
    pub(crate) border_radius_value: Option<Dim>,
    border_radius_inherit: bool,
    border_corners: [Option<CornerRadius>; 4],
    corner_inherit: [bool; 4],
    pub outline: Outline,
    pub opacity: Option<f32>,
    pub transition: super::animation::Transition,
    pub animation: super::animation::Animation,
    pub line_height: Option<LineHeight>,
    pub letter_spacing: Option<f32>,
    pub text_decoration: TextDecoration,
    text_decoration_inherit: [bool; 4],
    pub underline_offset: Option<DecorationLength>,
    pub color: Option<[f32; 4]>,
    pub fill: Option<SvgPaint>,
    pub stroke: Option<SvgPaint>,
    /// SVG 用户坐标，不随盒模型 DPI 再放大；paint_svg 通过 viewBox 缩放。
    pub stroke_width: Option<f32>,
    pub fill_opacity: Option<f32>,
    pub stroke_opacity: Option<f32>,
    pub font_size: Option<f32>,
    /// A.31：字体族（CSS `font-family`）。此前 `Style` 没有这个字段，样式表里
    /// 13 处 `font-family` 声明全被静默丢弃——用户设了「中文字体」画面不变，
    /// 且 `Consolas`/等宽声明对代码块完全无效。
    ///
    /// 存**已拆分的族列表**（`"Consolas, 'Microsoft YaHei', monospace"` → 三项），
    /// 因为 CSS 回退是逐项尝试，只留第一项会在字体缺失时静默退化成无衬线。
    /// `None` = 继承（与 `font_size` 同语义）。
    pub font_family: Option<Vec<String>>,
    pub bold: bool,
    pub text_align: Option<TextAlign>,
    /// CSS Grid：显式列/行轨道（None = 未声明，按内容自动放置）。
    pub grid_template_columns: Option<Vec<GridTemplateComponent>>,
    pub grid_template_rows: Option<Vec<GridTemplateComponent>>,
    /// `grid-template-areas` 命名区域矩阵；`None` = 空位（`.`）。
    pub grid_template_areas: Option<Vec<Vec<Option<String>>>>,
    /// `grid-area: <name>`——由布局层向父级区域矩阵解析成显式行列。
    pub grid_area_name: Option<String>,
    /// 显式放置 `[start, end]`；由 `grid-row`/`grid-column` 或 `grid-area` 数字式声明。
    pub grid_row: Option<[GridLine; 2]>,
    pub grid_column: Option<[GridLine; 2]>,
    /// `justify-items`（grid 容器的行内轴对齐；flex 下等价于 align-items 的横轴语义）。
    pub justify_items: Option<ItemsAlign>,
    /// `align-content`（多行/多轨道整体对齐；此前与 place-content 一起被静默丢弃）。
    pub align_content: Option<ContentAlign>,
    /// 待定的 `em` 声明 `(属性名, 原始值)`，**同键后写覆盖前写**。
    ///
    /// 存在理由：`em` 的基准是**本节点最终字号**，而字号可能由更特异的规则、
    /// 甚至行内样式声明（`.n-base-icon` 的 `width:1em` 与 select 给
    /// `.n-base-suffix__arrow` 的 `font-size` 分属两条规则）。`apply` 按特异性
    /// 升序逐条执行，此刻基准未知，只能记账；解析末尾由 `resolve_em` 统一定值
    /// （见 `Tree::resolve_node_family`）。未定值 = 按 0 处理 ⇒ naive 每个
    /// `n-base-icon` 塌成 0×0（▾/×/排序箭头全隐身）。
    pending_em: Vec<(String, String)>,
}

impl Style {
    fn set_size(&mut self, index: usize, value: Option<Dim>) {
        match index { 0 => self.width = value, 1 => self.height = value,
            2 => self.min_width = value, 3 => self.min_height = value,
            4 => self.max_width = value, _ => self.max_height = value }
    }

    pub(crate) fn resolve_user_select_inheritance(&mut self, parent: Option<&Self>) {
        if self.user_select_inherit { self.user_select = parent.and_then(|parent| parent.user_select); }
        self.user_select_inherit = false;
    }

    pub(crate) fn resolve_size_inheritance(&mut self, parent: Option<&Self>) {
        for index in 0..6 {
            if !self.size_inherit[index] { continue; }
            let value = parent.and_then(|parent| match index { 0 => parent.width, 1 => parent.height,
                2 => parent.min_width, 3 => parent.min_height, 4 => parent.max_width, _ => parent.max_height });
            self.set_size(index, value);
            self.size_math[index] = parent.and_then(|parent| parent.size_math[index].clone());
            if index < 2 { self.size_calc[index] = parent.and_then(|parent| parent.size_calc[index]); }
        }
        self.size_inherit = [false; 6];
    }

    pub(crate) fn resolve_decoration_inheritance(&mut self, parent: Option<&Self>) {
        let size = self.font_size.or_else(|| parent.and_then(|style| style.font_size)).unwrap_or(13.0).max(1.0);
        if let DecorationLength::Em(value) = self.text_decoration.thickness {
            self.text_decoration.thickness = DecorationLength::Px(value * size);
        }
        if let Some(DecorationLength::Em(value)) = self.underline_offset {
            self.underline_offset = Some(DecorationLength::Px(value * size));
        }
        if let Some(parent) = parent {
            if self.text_decoration_inherit[0] { self.text_decoration.lines = parent.text_decoration.lines; }
            if self.text_decoration_inherit[1] { self.text_decoration.style = parent.text_decoration.style; }
            if self.text_decoration_inherit[2] { self.text_decoration.color = parent.text_decoration.color; }
            if self.text_decoration_inherit[3] { self.text_decoration.thickness = parent.text_decoration.thickness; }
            self.underline_offset = self.underline_offset.or(parent.underline_offset);
        }
        self.text_decoration_inherit = [false; 4];
    }

    fn apply_decoration(&mut self, key: &str, value: &str) -> bool {
        let reset = value.eq_ignore_ascii_case("inherit") || value.eq_ignore_ascii_case("initial") || value.eq_ignore_ascii_case("unset");
        let inherit = value.eq_ignore_ascii_case("inherit");
        if key == "text-underline-offset" {
            self.underline_offset = if inherit || value.eq_ignore_ascii_case("unset") { None }
                else if reset { Some(DecorationLength::Auto) }
                else { match DecorationLength::parse(value, false) { Some(value) => Some(value), None => return false } };
            return true;
        }
        let field = match key { "text-decoration-line" => Some(0), "text-decoration-style" => Some(1),
            "text-decoration-color" => Some(2), "text-decoration-thickness" => Some(3), "text-decoration" => None,
            _ => return false };
        if reset {
            let defaults = TextDecoration::default();
            match field {
                Some(0) => self.text_decoration.lines = defaults.lines,
                Some(1) => self.text_decoration.style = defaults.style,
                Some(2) => self.text_decoration.color = defaults.color,
                Some(3) => self.text_decoration.thickness = defaults.thickness,
                _ => self.text_decoration = defaults,
            }
            if let Some(field) = field { self.text_decoration_inherit[field] = inherit; }
            else { self.text_decoration_inherit = [inherit; 4]; }
            return true;
        }
        match field {
            Some(0) => self.text_decoration.lines = match TextDecoration::lines(value) { Some(lines) => lines, None => return false },
            Some(1) => self.text_decoration.style = match TextDecoration::style(&value.to_ascii_lowercase()) { Some(style) => style, None => return false },
            Some(2) => self.text_decoration.color = if value.eq_ignore_ascii_case("currentcolor") { None }
                else { match parse_color(value).filter(|color| color.iter().all(|value| value.is_finite())) { Some(color) => Some(color), None => return false } },
            Some(3) => self.text_decoration.thickness = match DecorationLength::parse(value, true) { Some(value) => value, None => return false },
            _ => self.text_decoration = match TextDecoration::parse(value) { Some(value) => value, None => return false },
        }
        if let Some(field) = field { self.text_decoration_inherit[field] = false; }
        else { self.text_decoration_inherit = [false; 4]; }
        true
    }

    pub(crate) fn resolve_object_inheritance(&mut self, parent: Option<&Self>) {
        if self.object_fit_inherit { self.object_fit = parent.map_or(ObjectFit::default(), |style| style.object_fit); }
        if !self.object_position_declared { self.object_position = parent.map_or(ObjectPosition::default(), |style| style.object_position); }
        self.object_fit_inherit = false;
        self.object_position_declared = true;
    }

    pub(crate) fn object_size(&self, container: [f32; 2]) -> [f32; 2] {
        let Some(natural) = self.image_size.filter(|size| size.iter().all(|v| v.is_finite() && *v > 0.0)) else { return container };
        let sx = container[0] / natural[0];
        let sy = container[1] / natural[1];
        let scale = match self.object_fit {
            ObjectFit::Fill => return container,
            ObjectFit::Contain => sx.min(sy), ObjectFit::Cover => sx.max(sy),
            ObjectFit::None => 1.0, ObjectFit::ScaleDown => sx.min(sy).min(1.0),
        };
        [natural[0] * scale, natural[1] * scale]
    }

    pub(crate) fn resolve_transform_inheritance(&mut self, parent: Option<&Self>) {
        // Parent values are already in physical units; resolve only after our DPI pass.
        if self.transform_inherit { self.transform=parent.and_then(|style|style.transform.clone()); }
        if self.transform_origin_inherit { self.transform_origin=parent.map_or(Default::default(),|style|style.transform_origin); }
        self.transform_inherit=false;
        self.transform_origin_inherit=false;
    }

    /// 布局与绘制唯一的四边宽口径。CSS 显式边优先，不对它套统一边宽的 max。
    pub fn effective_border(&self) -> Insets {
        let edge = |i: usize, value: f32| {
            if self.border_explicit[i] { value } else { self.border_width.max(value) }
        };
        Insets {
            top: edge(0, self.border_edges.top), right: edge(1, self.border_edges.right),
            bottom: edge(2, self.border_edges.bottom), left: edge(3, self.border_edges.left),
        }
    }

    pub fn effective_border_colors(&self) -> [Option<[f32; 4]>; 4] {
        std::array::from_fn(|edge| if self.border_color_explicit[edge] {
            self.border_colors[edge].or(self.color)
        } else { self.border_color.or(self.color) })
    }

    pub(crate) fn set_border_color(&mut self, edge: Option<usize>, color: Option<[f32; 4]>) {
        for i in 0..4 {
            if !self.border_color_explicit[i] { self.border_colors[i] = self.border_color; }
        }
        self.border_color_explicit = [true; 4];
        if let Some(edge) = edge { self.border_colors[edge] = color; }
        else { self.border_colors = [color; 4]; }
        self.border_color = color;
    }

    pub(crate) fn set_border_edge(&mut self, edge: usize, value: f32) {
        match edge { 0 => self.border_edges.top = value, 1 => self.border_edges.right = value,
            2 => self.border_edges.bottom = value, _ => self.border_edges.left = value }
        self.border_explicit[edge] = true;
    }

    pub fn padding_value(&self, edge: usize) -> Dim {
        let legacy = [self.padding.top, self.padding.right, self.padding.bottom, self.padding.left];
        self.padding_values[edge].unwrap_or(Dim::Px(legacy[edge]))
    }

    pub fn margin_value(&self, edge: usize) -> Dim {
        let legacy = [self.margin.top, self.margin.right, self.margin.bottom, self.margin.left];
        self.margin_values[edge].unwrap_or(Dim::Px(legacy[edge]))
    }

    pub fn gap_value(&self, axis: usize) -> Dim {
        self.gap_values[axis].unwrap_or(Dim::Px(self.gap[axis]))
    }

    fn set_spacing_edge(&mut self, padding: bool, edge: usize, value: &str) {
        let Some(dim) = parse_spacing_value(value, !padding) else { return };
        let (values, legacy) = if padding {
            (&mut self.padding_values, &mut self.padding)
        } else {
            (&mut self.margin_values, &mut self.margin)
        };
        values[edge] = Some(dim);
        // 旧字段仅保留绝对长度镜像。布局/内容盒消费者不得用它求百分比或 auto。
        let px = match dim { Dim::Px(px) => px, _ => 0.0 };
        match edge { 0 => legacy.top = px, 1 => legacy.right = px,
            2 => legacy.bottom = px, _ => legacy.left = px }
    }

    fn set_gap_value(&mut self, axis: usize, value: &str) {
        let Some(dim) = parse_spacing_value(value, false) else { return };
        self.gap_values[axis] = Some(dim);
        self.gap[axis] = match dim { Dim::Px(px) => px, _ => 0.0 };
    }

    pub(crate) fn radius_value(&self) -> Dim {
        self.border_radius_value.unwrap_or(Dim::Px(self.border_radius))
    }

    pub(crate) fn corner_value(&self, corner: usize) -> CornerRadius {
        self.border_corners[corner].unwrap_or_else(|| {
            let value = match self.radius_value() { Dim::Px(px) => CalcInset { px, percent: 0.0 },
                Dim::Percent(percent) => CalcInset { px: 0.0, percent }, Dim::Auto => CalcInset::default() };
            CornerRadius([value; 2])
        })
    }

    pub(crate) fn set_corner_value(&mut self, corner: usize, value: CornerRadius) {
        self.border_corners[corner] = Some(value);
        self.corner_inherit[corner] = false;
        if (0..4).all(|corner| self.corner_value(corner) == value) && value.0[0] == value.0[1] {
            let value = value.0[0];
            self.border_radius_value = if value.percent == 0.0 { Some(Dim::Px(value.px)) }
                else if value.px == 0.0 { Some(Dim::Percent(value.percent)) } else { None };
            self.border_radius = if value.percent == 0.0 { value.px } else { 0.0 };
        }
    }

    fn apply_radius(&mut self, key: &str, value: &str) -> bool {
        let keys = ["border-top-left-radius", "border-top-right-radius", "border-bottom-right-radius", "border-bottom-left-radius"];
        let corner = keys.iter().position(|name| *name == key);
        if key != "border-radius" && corner.is_none() { return false; }
        let reset = value.eq_ignore_ascii_case("inherit") || value.eq_ignore_ascii_case("initial") || value.eq_ignore_ascii_case("unset");
        if let Some(corner) = corner {
            let parsed = if reset { CornerRadius::default() } else { match CornerRadius::parse(value) { Some(value) => value, None => return false } };
            self.pending_em.retain(|(name, _)| name != key);
            self.set_corner_value(corner, parsed);
            self.corner_inherit[corner] = value.eq_ignore_ascii_case("inherit");
            if has_em_length(value) { self.pending_em.push((key.to_string(), value.to_string())); }
            return true;
        }
        let parsed = if reset { [CornerRadius::default(); 4] } else {
            if value.len() > 4096 { return false; }
            let parts: Vec<_> = value.split('/').collect();
            if parts.is_empty() || parts.len() > 2 { return false; }
            let axis = |source: &str| -> Option<[CalcInset; 4]> {
                let values: Option<Vec<_>> = split_grid_tokens(source).into_iter()
                    .map(|value| CornerRadius::parse(value).map(|radius| radius.0[0])).collect();
                edge_values(&values?)
            };
            let Some(horizontal) = axis(parts[0]) else { return false; };
            let vertical = if let Some(part) = parts.get(1) { match axis(part) { Some(values) => values, None => return false } } else { horizontal };
            std::array::from_fn(|corner| CornerRadius([horizontal[corner], vertical[corner]]))
        };
        self.pending_em.retain(|(name, _)| name != "border-radius" && !keys.contains(&name.as_str()));
        for (corner, radius) in parsed.into_iter().enumerate() { self.set_corner_value(corner, radius); }
        self.corner_inherit = [value.eq_ignore_ascii_case("inherit"); 4];
        self.border_radius_inherit = false;
        if !reset && has_em_length(value) {
            let parts: Vec<_> = value.split('/').collect();
            let horizontal = edge_values(&split_grid_tokens(parts[0])).unwrap();
            let vertical = parts.get(1).map(|part| edge_values(&split_grid_tokens(part)).unwrap()).unwrap_or(horizontal);
            for (corner, key) in keys.into_iter().enumerate() {
                self.pending_em.push((key.to_string(), format!("{} {}", horizontal[corner], vertical[corner])));
            }
        }
        true
    }

    pub(crate) fn resolved_corners(&self, size: [f32; 2]) -> super::transform::CornerRadii {
        super::transform::CornerRadii(std::array::from_fn(|corner| self.corner_value(corner).resolve(size))).normalize(size)
    }

    pub(crate) fn set_radius_value(&mut self, value: Dim) {
        self.border_radius_value = Some(value);
        self.border_radius = match value { Dim::Px(px) => px, _ => 0.0 };
        self.border_corners = [None; 4];
        self.corner_inherit = [false; 4];
    }

    pub(crate) fn resolved_radius(&self, size: [f32; 2]) -> f32 {
        self.resolved_corners(size).0.iter().map(|corner| corner[0].min(corner[1])).fold(0.0, f32::max)
    }

    pub(crate) fn resolve_radius_inheritance(&mut self, parent: Option<&Style>) {
        for corner in 0..4 {
            if self.border_radius_inherit || self.corner_inherit[corner] {
                self.set_corner_value(corner, parent.map_or(CornerRadius::default(), |style| style.corner_value(corner)));
            }
        }
        self.border_radius_inherit = false;
        self.corner_inherit = [false; 4];
    }

    /// 把 `pending_em` 里的挂账长度按 CSS 口径定值（见字段注释）。
    ///
    /// 顺序即语义：`font-size` 的基准是**父级**字号，其余属性的基准是**本节点**
    /// 最终字号。必须在所有规则与行内样式都 `apply` 完、且在 `scale_all`（DPI）
    /// 之前调用，量纲才是「逻辑 px」。`rem` 不在此通道（本引擎无根字号概念）。
    ///
    /// `scale`（2026-10-31 菜单箭头批）：A.30 之后 `inherited_font_size` 走
    /// **物理域**（根 = `--ui-font-size` × dpi，父级字号 = scale_all 后的值），
    /// 而本函数的结果还要再过一次 `scale_all`——em 基准必须先折回**逻辑域**，
    /// 否则「节点无自身 font-size 时」的 `width:1em`（naive 图标 svg）会被 dpi
    /// 放大两次（实测 200% 屏上 naive 子菜单箭头盒 33 逻辑 px，应 16）。
    pub fn resolve_em(&mut self, inherited_font_size: f32, scale: f32) {
        self.resolve_em_presented(inherited_font_size, scale, None);
    }

    pub(crate) fn resolve_em_presented(&mut self, inherited_font_size: f32, scale: f32, font_size: Option<f32>) {
        if self.pending_em.is_empty() && !matches!(self.line_height, Some(LineHeight::Em(_))) {
            if let Some(size) = font_size { self.font_size = Some(size); }
            return;
        }
        let s = if scale > 0.0 { scale } else { 1.0 };
        let pend = std::mem::take(&mut self.pending_em);
        for (k, v) in pend.iter().filter(|(k, _)| k == "font-size") {
            self.apply(k, &substitute_em(v, inherited_font_size / s));
        }
        if let Some(size) = font_size { self.font_size = Some(size); }
        let base = self.font_size.unwrap_or(inherited_font_size / s);
        if let Some(LineHeight::Em(em)) = self.line_height {
            self.line_height = Some(LineHeight::Px(em * base));
        }
        for (k, v) in pend.iter().filter(|(k, _)| k != "font-size") {
            if k == "letter-spacing" {
                if let Some(spacing) = parse_em_token(v).map(|value| value * base)
                    .filter(|value| value.is_finite() && value.abs() <= 65536.0) {
                    self.letter_spacing = Some(spacing);
                }
            } else {
                self.apply(k, &substitute_em(v, base));
            }
        }
    }

    /// 把样式表派生的**长度量**从逻辑 px 缩放到物理 px（DPI）。
    ///
    /// 存在理由（R5 根因）：`sheet.rs` 的 Px 是**逻辑**值（老架构 CSS 口径），
    /// 而 taffy 视口 / GPU 表面是**物理**像素。200% 缩放下不做这个换算，整个
    /// chrome 只有一半大小（用户观感「窗口一块黑」——标题栏 44 物理 px 应 88、
    /// 13 物理 px 文字应 26，肉眼几乎读不出）。
    ///
    /// 规则表与 JS inline 的 CSS 长度均先以逻辑 px 解析，再同批经过本函数；
    /// 继承字号已在物理域，由调用方在缩放后补入。百分比 / Auto /
    /// 纯比例量（flex-grow/shrink）与颜色不缩放。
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
        for values in [&mut self.padding_values[..], &mut self.margin_values[..], &mut self.gap_values[..]] {
            for value in values { *value = dim(value, s); }
        }
        for v in &mut self.inset {
            *v = dim(v, s);
        }
        for calc in self.inset_calc.iter_mut().chain(self.size_calc.iter_mut()).flatten() {
            calc.px *= s;
        }
        for math in self.size_math.iter_mut().flatten() { math.scale_lengths(s); }
        if let Some(transform) = &mut self.transform { transform.scale_lengths(s); }
        self.transform_origin.scale_lengths(s);
        self.object_position.scale_lengths(s);
        if let Some(size) = &mut self.image_size { for value in size { *value *= s; } }
        // grid 轨道里的固定长度同样是逻辑 px，必须与其余长度同批放大；
        // 百分比/fr/auto 不缩放（与 Dim 的规则一致）。
        fn scale_track(t: &mut GridTrack, s: f32) {
            for size in [&mut t.min, &mut t.max] {
                match size {
                    GridTrackSize::Px(v) | GridTrackSize::FitContent(v) => *v *= s,
                    _ => {}
                }
            }
        }
        for list in [&mut self.grid_template_columns, &mut self.grid_template_rows] {
            if let Some(list) = list {
                for comp in list.iter_mut() {
                    match comp {
                        GridTemplateComponent::Single(t) => scale_track(t, s),
                        GridTemplateComponent::Repeat(_, ts) => {
                            ts.iter_mut().for_each(|t| scale_track(t, s));
                        }
                    }
                }
            }
        }
        self.padding = insets(&self.padding, s);
        self.margin = insets(&self.margin, s);
        self.border_edges = insets(&self.border_edges, s);
        self.gap = [self.gap[0] * s, self.gap[1] * s];
        self.border_width *= s;
        self.border_radius *= s;
        self.border_radius_value = dim(&self.border_radius_value, s);
        for corner in self.border_corners.iter_mut().flatten() { corner.scale(s); }
        if self.outline.solid {
            self.outline.width *= s;
            self.outline.offset *= s;
        }
        for shadow in &mut self.box_shadow {
            shadow.x *= s;
            shadow.y *= s;
            shadow.blur *= s;
            shadow.spread *= s;
        }
        if let Some(spacing) = &mut self.letter_spacing { *spacing *= s; }
        self.text_decoration.thickness.scale_lengths(s);
        if let Some(offset) = &mut self.underline_offset { offset.scale_lengths(s); }
        if let Some(LineHeight::Px(lh)) = self.line_height {
            self.line_height = Some(LineHeight::Px(lh * s));
        }
        if let Some(fs) = self.font_size {
            self.font_size = Some(fs * s);
        }
    }

    /// 名称台账不校验值，也不证明存在绘制/交互消费者。
    pub fn recognizes_property(key: &str) -> bool {
        matches!(normalize_key(key).as_str(),
            "width" | "height" | "min-width" | "min-height" | "max-width" | "max-height"
            | "padding" | "padding-top" | "padding-right" | "padding-bottom" | "padding-left"
            | "margin" | "margin-top" | "margin-right" | "margin-bottom" | "margin-left"
            | "gap" | "row-gap" | "column-gap" | "box-sizing"
            | "grid-template-columns" | "grid-template-rows" | "grid-template-areas"
            | "grid-area" | "grid-row" | "grid-column" | "justify-items" | "justify-self"
            | "place-items" | "align-content" | "place-content" | "align-self"
            | "flex-grow" | "flex-shrink" | "flex-basis" | "flex" | "flex-wrap"
            | "flex-direction" | "justify-content" | "align-items"
            | "display" | "visibility" | "position" | "top" | "right" | "bottom" | "left"
            | "inset" | "z-index" | "transform" | "transform-origin"
            | "overflow" | "overflow-x" | "overflow-y" | "pointer-events" | "cursor" | "user-select" | "-webkit-user-select"
            | "white-space" | "overflow-wrap" | "text-overflow" | "box-shadow" | "background" | "background-color"
            | "border" | "border-top" | "border-right" | "border-bottom" | "border-left"
            | "border-color" | "border-top-color" | "border-right-color" | "border-bottom-color" | "border-left-color"
            | "border-width" | "border-top-width" | "border-right-width" | "border-bottom-width" | "border-left-width"
            | "border-radius" | "border-top-left-radius" | "border-top-right-radius" | "border-bottom-right-radius" | "border-bottom-left-radius"
            | "outline" | "outline-width" | "outline-offset" | "outline-color" | "outline-style"
            | "opacity" | "fill" | "stroke" | "stroke-width" | "fill-opacity" | "stroke-opacity"
            | "color" | "font-size" | "font-family" | "font-weight" | "text-align" | "font"
            | "line-height" | "letter-spacing" | "text-decoration" | "text-decoration-line"
            | "text-decoration-style" | "text-decoration-color" | "text-decoration-thickness" | "text-underline-offset"
            | "object-fit" | "object-position" | "__placeholder-color"
            | "transition" | "transition-property" | "transition-duration" | "transition-delay" | "transition-timing-function"
            | "animation" | "animation-name" | "animation-duration" | "animation-delay" | "animation-timing-function"
            | "animation-iteration-count" | "animation-direction" | "animation-fill-mode" | "animation-play-state"
            // 历史 A.4 登记项；能力诊断不得把它们当成已消费的声明。
            | "filter" | "word-break" | "content" | "border-collapse" | "font-variant-numeric"
            | "color-scheme" | "background-clip" | "-webkit-background-clip" | "background-size"
            | "-webkit-appearance" | "-moz-appearance" | "appearance" | "-webkit-app-region"
            | "resize" | "accent-color" | "vertical-align" | "-webkit-text-fill-color")
    }

    /// 应用声明；未知属性和不接受的有界值返回 false。历史登记项仍不代表被消费。
    pub fn apply(&mut self, key: &str, value: &str) -> bool {
        // CSS 宽关键字 `inherit`/`unset`：本引擎没有「显式继承」这个状态——继承的
        // 权威在 `resolve_node_family`，它对「未声明」取父值。按数值解析会把继承链
        // 砸成 0：naive 的 `.n-base-selection-input` 声明 `font-size:inherit` +
        // `line-height:inherit`，实测字号归 0 ⇒ 选中项标签量出 240x2 的盒、画面上
        // 只剩一个白框（真机 `--vline-ui naiveselect` 点完看不见选中值）。
        // 非继承属性（height/border-radius…）取不到父值，回落引擎缺省——与 0 同档，
        // 但不再伪造一条显式声明。属性名仍算「认得」（A.4 生效率口径）。
        let v = value.trim();
        let nk = normalize_key(key);
        if matches!(nk.as_str(), "user-select" | "-webkit-user-select") {
            let selection = match v.to_ascii_lowercase().as_str() {
                "auto" | "initial" | "unset" | "inherit" => UserSelect::Auto,
                "none" => UserSelect::None, "text" => UserSelect::Text, "all" => UserSelect::All,
                _ => return false,
            };
            self.user_select = Some(selection);
            self.user_select_inherit = v.eq_ignore_ascii_case("inherit");
            return true;
        }
        if nk == "overflow-wrap" {
            self.overflow_wrap_anywhere = match v.to_ascii_lowercase().as_str() {
                "anywhere" => Some(true),
                "normal" | "initial" => Some(false),
                "inherit" | "unset" => None,
                _ => return false,
            };
            return true;
        }
        if nk == "transition" || nk.starts_with("transition-") { return self.transition.apply(&nk, v); }
        if nk == "animation" || nk.starts_with("animation-") { return self.animation.apply(&nk, v); }
        if nk == "border-radius" || (nk.starts_with("border-") && nk.ends_with("-radius")) {
            return self.apply_radius(&nk, v);
        }
        if matches!(nk.as_str(), "object-fit" | "object-position") {
            let reset = v.eq_ignore_ascii_case("initial") || v.eq_ignore_ascii_case("unset") || v.eq_ignore_ascii_case("inherit");
            if nk == "object-fit" {
                self.object_fit = if reset { ObjectFit::default() } else { match v.to_ascii_lowercase().as_str() {
                    "fill" => ObjectFit::Fill, "contain" => ObjectFit::Contain, "cover" => ObjectFit::Cover,
                    "none" => ObjectFit::None, "scale-down" => ObjectFit::ScaleDown, _ => return false,
                }};
                self.object_fit_inherit = v.eq_ignore_ascii_case("inherit");
            } else {
                let position = if reset { ObjectPosition::default() } else { match ObjectPosition::parse(v) { Some(p) => p, None => return false } };
                self.object_position = position;
                self.object_position_declared = !v.eq_ignore_ascii_case("inherit") && !v.eq_ignore_ascii_case("unset");
            }
            return true;
        }
        if matches!(nk.as_str(),"transform"|"transform-origin")
            && (v.eq_ignore_ascii_case("inherit") || v.eq_ignore_ascii_case("initial") || v.eq_ignore_ascii_case("unset")) {
            self.pending_em.retain(|(key,_)|*key!=nk);
            let inherit=v.eq_ignore_ascii_case("inherit");
            if nk=="transform" {
                self.transform=None;
                self.transform_inherit=inherit;
            } else {
                self.transform_origin=Default::default();
                self.transform_origin_inherit=inherit;
            }
            return true;
        }
        if nk == "text-decoration" || nk.starts_with("text-decoration-") || nk == "text-underline-offset" {
            return self.apply_decoration(&nk, v);
        }
        if nk == "letter-spacing" {
            if v.eq_ignore_ascii_case("inherit") || v.eq_ignore_ascii_case("unset") {
                self.letter_spacing = None;
                self.pending_em.retain(|(key, _)| key != &nk);
            } else if v == "normal" || v == "initial" {
                self.letter_spacing = Some(0.0);
                self.pending_em.retain(|(key, _)| key != &nk);
            } else if parse_em_token(v).is_some_and(|value| value.is_finite() && value.abs() <= 65536.0) {
                self.pending_em.retain(|(key, _)| key != &nk);
                self.pending_em.push((nk, v.to_string()));
            } else if let Some(spacing) = v.strip_suffix("px").or_else(|| (v == "0").then_some(v))
                .and_then(|value| value.parse::<f32>().ok()).filter(|value| value.is_finite() && value.abs() <= 65536.0) {
                self.pending_em.retain(|(key, _)| key != &nk);
                self.letter_spacing = Some(spacing);
            } else { return false; }
            return true;
        }
        if let Some(index) = match nk.as_str() { "width" => Some(0), "height" => Some(1),
            "min-width" => Some(2), "min-height" => Some(3), "max-width" => Some(4), "max-height" => Some(5), _ => None } {
            if v.eq_ignore_ascii_case("initial") || v.eq_ignore_ascii_case("unset") || v.eq_ignore_ascii_case("inherit") {
                self.pending_em.retain(|(key, _)| key != &nk);
                self.size_math[index] = None;
                if index < 2 { self.size_calc[index] = None; }
                self.set_size(index, None);
                self.size_inherit[index] = v.eq_ignore_ascii_case("inherit");
                return true;
            }
            if ["min(", "max(", "clamp("].iter().any(|prefix| v.starts_with(prefix)) || index >= 2 && v.starts_with("calc(") {
                let Some(math) = SizeMath::parse(v) else { return false; };
                self.pending_em.retain(|(key, _)| key != &nk);
                self.size_math[index] = Some(math);
                self.size_inherit[index] = false;
                if index < 2 { self.size_calc[index] = None; }
                self.set_size(index, Some(Dim::Auto));
                return true;
            }
            if parse_inset_value(v).is_some() || has_em_length(v) {
                self.size_math[index] = None;
                self.size_inherit[index] = false;
            }
        }
        if nk == "line-height" {
            if v.eq_ignore_ascii_case("inherit") || v.eq_ignore_ascii_case("unset") {
                self.line_height = None;
            } else {
                let parsed = if let Some(px) = v.strip_suffix("px") {
                    px.trim().parse::<f32>().ok().map(LineHeight::Px)
                } else if let Some(em) = v.strip_suffix("em") {
                    em.trim().parse::<f32>().ok().map(LineHeight::Em)
                } else {
                    v.parse::<f32>().ok().map(LineHeight::Number)
                };
                if let Some(height) = parsed.filter(|h| {
                    let (LineHeight::Px(n) | LineHeight::Number(n) | LineHeight::Em(n)) = *h;
                    n.is_finite() && n >= 0.0
                }) {
                    self.line_height = Some(height);
                }
            }
            // 行高的 em 保留类型，不能经 substitute_em 丢成无单位倍率。
            return true;
        }
        if nk.starts_with("outline") && v.eq_ignore_ascii_case("inherit") { return false; }
        if v.eq_ignore_ascii_case("inherit") || (v.eq_ignore_ascii_case("unset") && !nk.starts_with("outline")) {
            self.pending_em.retain(|(key, _)| *key != nk);
            match nk.as_str() {
                "fill" => self.fill = None,
                "stroke" => self.stroke = None,
                "stroke-width" => self.stroke_width = None,
                "fill-opacity" => self.fill_opacity = None,
                "stroke-opacity" => self.stroke_opacity = None,
                "color" => self.color = None,
                "font-size" => self.font_size = None,
                "font-family" => self.font_family = None,
                "white-space" => self.white_space = None,
                _ => {}
            }
            return true;
        }
        // 简写先展开成长写再参与 em 挂账。同一边共用一个键，保证后写 longhand
        // 能撤销 shorthand 的旧 em，后写 shorthand 也能撤销旧 longhand。
        if matches!(nk.as_str(), "padding" | "margin" | "gap") {
            let tokens = split_grid_tokens(v);
            let expanded = if nk == "gap" {
                match tokens.as_slice() { [a] => Some(vec![*a, *a]),
                    [a, b] => Some(vec![*a, *b]), _ => None }
            } else {
                match tokens.as_slice() { [a] => Some(vec![*a; 4]),
                    [a, b] => Some(vec![*a, *b, *a, *b]),
                    [a, b, c] => Some(vec![*a, *b, *c, *b]),
                    [a, b, c, d] => Some(vec![*a, *b, *c, *d]), _ => None }
            };
            if let Some(values) = expanded {
                // 任意无效项令整条无效；em 等最终字号已知后再定值。
                if values.iter().all(|value| parse_spacing_value(value, nk == "margin").is_some()
                    || parse_em_token(value).is_some()) {
                    let keys: Vec<String> = if nk == "gap" {
                        vec!["row-gap".into(), "column-gap".into()]
                    } else {
                        ["top", "right", "bottom", "left"].iter()
                            .map(|edge| format!("{nk}-{edge}")).collect()
                    };
                    for (name, value) in keys.iter().zip(values) { self.apply(name, value); }
                }
            }
            return true;
        }
        // `em` 记账：基准（本节点最终字号）此刻未知，先挂账、解析末尾定值。
        // 同键**后写覆盖前写**，且非 em 声明要撤销该键的旧账——否则「先 `1em`
        // 后 `16px`」会被定值时的 em 反向覆写。含 `(`（calc/var）的值不挂账：
        // 内部长度要连同表达式一起换算，本引擎尚无该通道。
        if has_em_length(v) {
            self.pending_em.retain(|(k, _)| *k != nk);
            self.pending_em.push((nk.clone(), v.to_string()));
        } else {
            self.pending_em.retain(|(k, _)| *k != nk);
        }
        match nk.as_str() {
            "width" | "height" => {
                let axis = usize::from(nk == "height");
                if let Some((dim, calc)) = parse_inset_value(value)
                    .or_else(|| has_em_length(v).then_some((Dim::Auto, None))) {
                    if axis == 0 { self.width = Some(dim); } else { self.height = Some(dim); }
                    self.size_calc[axis] = calc;
                }
            }
            "min-width" => self.min_width = Some(parse_dim(value)),
            "min-height" => self.min_height = Some(parse_dim(value)),
            "max-width" => self.max_width = Some(parse_dim(value)),
            "max-height" => self.max_height = Some(parse_dim(value)),
            "padding-top" => self.set_spacing_edge(true, 0, value),
            "padding-right" => self.set_spacing_edge(true, 1, value),
            "padding-bottom" => self.set_spacing_edge(true, 2, value),
            "padding-left" => self.set_spacing_edge(true, 3, value),
            "margin-top" => self.set_spacing_edge(false, 0, value),
            "margin-right" => self.set_spacing_edge(false, 1, value),
            "margin-bottom" => self.set_spacing_edge(false, 2, value),
            "margin-left" => self.set_spacing_edge(false, 3, value),
            "row-gap" => self.set_gap_value(0, value),
            "column-gap" => self.set_gap_value(1, value),
            "box-sizing" => self.box_sizing = match v {
                "content-box" => Some(BoxSizing::ContentBox),
                "border-box" => Some(BoxSizing::BorderBox),
                _ => self.box_sizing,
            },
            // —— CSS Grid ——
            "grid-template-columns" => self.grid_template_columns = parse_grid_template(value),
            "grid-template-rows" => self.grid_template_rows = parse_grid_template(value),
            "grid-template-areas" => self.grid_template_areas = parse_grid_areas(value),
            "grid-area" => apply_grid_area(self, value),
            "grid-row" => self.grid_row = parse_grid_line_pair(value),
            "grid-column" => self.grid_column = parse_grid_line_pair(value),
            "justify-items" => self.justify_items = parse_items_align(value),
            "justify-self" => {
                // 归一到 align_self 的同一组语义（grid 行内轴 / flex 交叉轴都按盒子对齐消费）
                if let Some(a) = parse_items_align(value) {
                    self.align_self = Some(a);
                }
            }
            "place-items" => {
                let mut it = value.split_whitespace();
                let a = it.next().and_then(parse_items_align);
                let j = it.next().and_then(parse_items_align).or(a);
                if a.is_some() {
                    self.align_items = a;
                }
                if j.is_some() {
                    self.justify_items = j;
                }
            }
            "align-content" => self.align_content = parse_content_align(value),
            "place-content" => {
                let mut it = value.split_whitespace();
                let a = it.next().and_then(parse_content_align);
                let j = it.next().and_then(parse_content_align).or(a);
                if a.is_some() {
                    self.align_content = a;
                }
                if j.is_some() {
                    self.justify_content = j;
                }
            }
            "flex-grow" => self.flex_grow = value.trim().parse().ok(),
            "flex-shrink" => self.flex_shrink = value.trim().parse().ok(),
            "flex-basis" => self.flex_basis = Some(parse_dim(value)),
            "flex" => apply_flex_shorthand(self, value),
            "flex-wrap" => {
                self.flex_wrap = match value.trim() {
                    "nowrap" => Some(FlexWrapKind::NoWrap),
                    "wrap" => Some(FlexWrapKind::Wrap),
                    "wrap-reverse" => Some(FlexWrapKind::WrapReverse),
                    _ => None,
                }
            }
            "display" => {
                self.display = match value.trim() {
                    "none" => Some(DisplayKind::None),
                    "block" | "flow-root" => Some(DisplayKind::Block),
                    "flex" | "inline-flex" | "inline" | "inline-block" => Some(DisplayKind::Flex),
                    "grid" | "inline-grid" => Some(DisplayKind::Grid),
                    _ => None,
                }
            }
            "visibility" => {
                self.visibility = match value.trim() {
                    "visible" | "initial" => Some(VisibilityKind::Visible),
                    "hidden" => Some(VisibilityKind::Hidden),
                    "inherit" | "unset" => None,
                    _ => return false,
                }
            }
            "position" => {
                self.position = match value.trim() {
                    "relative" => Some(PositionKind::Relative),
                    "sticky" => Some(PositionKind::Sticky),
                    "absolute" => Some(PositionKind::Absolute),
                    "fixed" => Some(PositionKind::Fixed),
                    _ => None,
                }
            }
            "top" | "right" | "bottom" | "left" => {
                let edge = match nk.as_str() { "top" => 0, "right" => 1, "bottom" => 2, _ => 3 };
                if let Some((dim, calc)) = parse_inset_value(value) {
                    self.inset[edge] = Some(dim);
                    self.inset_calc[edge] = calc;
                }
            }
            "inset" => {
                // 按顶层空白拆，calc 内的空白不是简写分隔符；无效任一边则整条不应用。
                let parsed: Option<Vec<_>> = split_grid_tokens(value).into_iter()
                    .map(parse_inset_value).collect();
                if let Some(xs) = parsed {
                    let edges = match xs.as_slice() {
                        [a] => Some([*a; 4]),
                        [a, b] => Some([*a, *b, *a, *b]),
                        [a, b, c] => Some([*a, *b, *c, *b]),
                        [a, b, c, d] => Some([*a, *b, *c, *d]),
                        _ => None,
                    };
                    if let Some(edges) = edges {
                        for (i, (dim, calc)) in edges.into_iter().enumerate() {
                            self.inset[i] = Some(dim);
                            self.inset_calc[i] = calc;
                        }
                    }
                }
            }
            "z-index" => self.z_index = value.trim().parse().ok(),
            "transform" => {
                if let Ok(transform) = super::transform::Transform::parse(value) {
                    self.transform = transform;
                    self.transform_inherit=false;
                }
            }
            "transform-origin" => {
                if let Some(origin) = super::transform::TransformOrigin::parse(value) {
                    self.transform_origin = origin;
                    self.transform_origin_inherit=false;
                }
            }
            "overflow" => {
                let mut it = value.split_whitespace();
                if let Some(x) = it.next().and_then(parse_overflow) {
                    self.overflow_x = Some(x);
                    self.overflow_y = Some(it.next().and_then(parse_overflow).unwrap_or(x));
                }
            }
            "overflow-x" => self.overflow_x = parse_overflow(value),
            "overflow-y" => self.overflow_y = parse_overflow(value),
            "pointer-events" => {
                self.pointer_events = Some(match value.trim() {
                    "none" => PointerEvents::None,
                    _ => PointerEvents::Auto,
                });
            }
            "white-space" => {
                self.white_space = match value.trim() {
                    "normal" => Some(WhiteSpaceKind::Normal),
                    "nowrap" => Some(WhiteSpaceKind::NoWrap),
                    "pre" => Some(WhiteSpaceKind::Pre),
                    "pre-wrap" => Some(WhiteSpaceKind::PreWrap),
                    "pre-line" => Some(WhiteSpaceKind::PreLine),
                    _ => None,
                }
            }
            "text-overflow" => {
                self.text_overflow = match value.trim() {
                    "clip" => Some(TextOverflowKind::Clip),
                    "ellipsis" => Some(TextOverflowKind::Ellipsis),
                    _ => None,
                }
            }
            "box-shadow" => self.box_shadow = parse_box_shadow(value),
            "flex-direction" => {
                self.flex_direction = match value.trim() {
                    "row" => Some(FlexDir::Row),
                    "column" => Some(FlexDir::Column),
                    _ => None,
                }
            }
            "justify-content" => {
                self.justify_content = match value.trim() {
                    "flex-start" | "start" => Some(ContentAlign::FlexStart),
                    "center" => Some(ContentAlign::Center),
                    "flex-end" | "end" => Some(ContentAlign::FlexEnd),
                    "space-between" => Some(ContentAlign::SpaceBetween),
                    "space-around" => Some(ContentAlign::SpaceAround),
                    "stretch" => Some(ContentAlign::Stretch),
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
            "background" | "background-color" => {
                let v = value.trim();
                if v.eq_ignore_ascii_case("none") {
                    self.background = None;
                } else if let Some(c) = parse_color(v) {
                    self.background = Some(c);
                }
            }
            "border" => { if !apply_border_shorthand(self, value, None) { return false; } }
            "border-top" => { if !apply_border_shorthand(self, value, Some(0)) { return false; } }
            "border-right" => { if !apply_border_shorthand(self, value, Some(1)) { return false; } }
            "border-bottom" => { if !apply_border_shorthand(self, value, Some(2)) { return false; } }
            "border-left" => { if !apply_border_shorthand(self, value, Some(3)) { return false; } }
            "border-color" | "border-top-color" | "border-right-color"
            | "border-bottom-color" | "border-left-color" => {
                let edge = match nk.as_str() { "border-top-color" => Some(0), "border-right-color" => Some(1),
                    "border-bottom-color" => Some(2), "border-left-color" => Some(3), _ => None };
                let tokens = split_grid_tokens(value);
                if edge.is_some() {
                    if tokens.len() != 1 { return false; }
                    let Some(color) = parse_border_color(tokens[0]) else { return false; };
                    self.set_border_color(edge, color);
                } else {
                    let Some(colors) = parse_border_colors(&tokens) else { return false; };
                    for (edge, color) in colors.into_iter().enumerate() { self.set_border_color(Some(edge), color); }
                }
            }
            // `::placeholder` 的声明通道（提取层把伪元素行重编码为该内部属性）。
            "__placeholder-color" => {
                if let Some(c) = parse_color(value) {
                    self.placeholder_color = Some(c);
                }
            }
            "border-width" => {
                let tokens = split_grid_tokens(value);
                let Some(widths) = parse_border_widths(&tokens) else { return false; };
                for (edge, width) in widths.into_iter().enumerate() { self.set_border_edge(edge, width); }
                self.border_width = widths[0];
            }
            "border-top-width" | "border-right-width" | "border-bottom-width" | "border-left-width" => {
                let edge = match nk.as_str() { "border-top-width" => 0, "border-right-width" => 1,
                    "border-bottom-width" => 2, _ => 3 };
                let Some(width) = border_length(value) else { return false; };
                self.set_border_edge(edge, width);
            },
            "border-radius" => {
                // Uniform circular path; four-corner/elliptical declarations are not
                // reduced to their first token and silently reported as supported.
                let Some(radius) = parse_spacing_value(v, false) else { return false };
                self.set_radius_value(radius);
                self.border_radius_inherit = false;
            }
            "outline" => {
                if v == "initial" || v == "unset" {
                    let offset = self.outline.offset;
                    self.outline = Outline { offset, ..Outline::default() };
                } else if let Some(mut outline) = parse_outline(v) {
                    outline.offset = self.outline.offset;
                    self.outline = outline;
                } else { return false; }
            }
            "outline-width" => {
                let value = if v == "initial" || v == "unset" { Some(3.0) } else { outline_length(v, true) };
                if let Some(width) = value { self.outline.width = width; } else { return false; }
            }
            "outline-offset" => {
                let value = if v == "initial" || v == "unset" { Some(0.0) } else { outline_length(v, false) };
                if let Some(offset) = value { self.outline.offset = offset; } else { return false; }
            }
            "outline-color" => {
                if v.eq_ignore_ascii_case("currentcolor") || v == "initial" || v == "unset" { self.outline.color = None; }
                else if let Some(color) = parse_color(v) { self.outline.color = Some(color); }
                else { return false; }
            }
            "outline-style" => {
                self.outline.solid = match v { "solid" => true, "none" | "initial" | "unset" => false, _ => return false };
            }
            "opacity" => {
                let parsed = if v.eq_ignore_ascii_case("initial") || v.eq_ignore_ascii_case("unset") { Some(1.0) }
                    else if let Some(percent) = v.strip_suffix('%') { percent.trim().parse::<f32>().ok().map(|n| n / 100.0) }
                    else { v.parse::<f32>().ok() };
                let Some(opacity) = parsed.filter(|n| n.is_finite()) else { return false };
                self.opacity = Some(opacity.clamp(0.0, 1.0));
            },
            "fill" | "stroke" => {
                let paint = if v.eq_ignore_ascii_case("initial") {
                    Some(if nk == "fill" { SvgPaint::Color([0.0, 0.0, 0.0, 1.0]) } else { SvgPaint::None })
                } else { SvgPaint::parse(v) };
                if let Some(paint) = paint {
                    if nk == "fill" { self.fill = Some(paint); } else { self.stroke = Some(paint); }
                }
            }
            "stroke-width" => {
                let width = if v.eq_ignore_ascii_case("initial") { Some(1.0) }
                    else { v.strip_suffix("px").unwrap_or(v).parse::<f32>().ok().filter(|n| n.is_finite() && *n >= 0.0) };
                if let Some(width) = width { self.stroke_width = Some(width); }
            }
            "fill-opacity" | "stroke-opacity" => {
                let opacity = if v.eq_ignore_ascii_case("initial") { Some(1.0) }
                    else { v.strip_suffix('%').map(|n| n.parse::<f32>().ok().map(|n| n / 100.0)).unwrap_or_else(|| v.parse::<f32>().ok()) };
                if let Some(opacity) = opacity.filter(|n| n.is_finite()).map(|n| n.clamp(0.0, 1.0)) {
                    if nk == "fill-opacity" { self.fill_opacity = Some(opacity); } else { self.stroke_opacity = Some(opacity); }
                }
            }
            "color" => self.color = parse_color(value),
            "font-size" => self.font_size = Some(parse_px(value)),
            "font-family" => {
                let list = parse_font_family(value);
                if !list.is_empty() {
                    self.font_family = Some(list);
                }
            }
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
            "align-self" => {
                self.align_self = match value.trim() {
                    "flex-start" | "start" | "self-start" => Some(ItemsAlign::FlexStart),
                    "flex-end" | "end" | "self-end" => Some(ItemsAlign::FlexEnd),
                    "center" => Some(ItemsAlign::Center),
                    "stretch" => Some(ItemsAlign::Stretch),
                    "auto" => None,
                    _ => None,
                };
            }
            "font" => apply_font_shorthand(self, value),
            // CSS `cursor`（2026-10-31 菜单批自「登记不消费」清单转入）：映射到
            // OS 窗口光标。naive 的交互面（选项行/按钮/输入框）大量声明
            // `cursor: pointer`，缺映射时悬浮全是默认箭头。
            "cursor" => {
                self.cursor = match value.trim() {
                    "pointer" => Some(CursorKind::Pointer),
                    "text" => Some(CursorKind::Text),
                    "none" => None,
                    _ => Some(CursorKind::Default),
                };
            }
            // 历史登记项仍无原生消费者；能力诊断把它们单独报告。
            "filter"
            | "word-break" | "content" | "border-collapse" | "font-variant-numeric"
            | "color-scheme" | "background-clip" | "-webkit-background-clip" | "background-size"
            | "-webkit-appearance" | "-moz-appearance" | "appearance"
            | "-webkit-app-region" | "resize" | "accent-color" | "vertical-align"
            | "-webkit-text-fill-color" => {}
            _ => return false,
        }
        true
    }
}

fn outline_length(value: &str, width: bool) -> Option<f32> {
    let n = if width {
        match value { "thin" => Some(1.0), "medium" => Some(3.0), "thick" => Some(5.0), _ => None }
    } else { None };
    n.or_else(|| {
        if value == "0" { Some(0.0) }
        else { value.strip_suffix("px").and_then(|number| number.trim().parse::<f32>().ok()) }
    }).filter(|number| number.is_finite() && (!width || *number >= 0.0))
}

fn parse_outline(value: &str) -> Option<Outline> {
    let mut outline = Outline::default();
    let (mut width, mut style, mut color) = (false, false, false);
    let tokens = split_grid_tokens(value);
    if tokens.is_empty() { return None; }
    for token in tokens {
        if matches!(token, "solid" | "none") {
            if style { return None; }
            outline.solid = token == "solid";
            style = true;
        } else if let Some(value) = outline_length(token, true) {
            if width { return None; }
            outline.width = value;
            width = true;
        } else if token.eq_ignore_ascii_case("currentcolor") {
            if color { return None; }
            color = true;
        } else if let Some(value) = parse_color(token) {
            if color { return None; }
            outline.color = Some(value);
            color = true;
        } else { return None; }
    }
    Some(outline)
}

/// CSS `font` 简写：只取本框架能表达的三项（weight / size / family），
/// 其余（style/variant/stretch 与 `/line-height`）识别后忽略。
fn apply_font_shorthand(s: &mut Style, value: &str) {
    let v = value.trim();
    if v.eq_ignore_ascii_case("inherit") || v.eq_ignore_ascii_case("initial") {
        return;
    }
    for tok in v.split_whitespace() {
        if matches!(tok, "bold" | "bolder") || tok.parse::<u32>().map(|n| n >= 600).unwrap_or(false) {
            s.bold = true;
        }
    }
    // 字号 = 首个 `<num>px` 记号（`/line-height` 可能紧跟在斜杠后）
    let size = v
        .split_whitespace()
        .map(|t| t.split('/').next().unwrap_or(t))
        .find(|t| t.ends_with("px"))
        .map(parse_px);
    if let Some(px) = size {
        if px > 0.0 {
            s.font_size = Some(px);
        }
    }
    // 族列表 = 字号记号之后的剩余部分
    let mut rest = Vec::new();
    let mut seen_size = false;
    for tok in v.split_whitespace() {
        if !seen_size {
            if tok.split('/').next().unwrap_or(tok).ends_with("px") {
                seen_size = true;
            }
            continue;
        }
        rest.push(tok);
    }
    let fam = rest.join(" ");
    if !fam.is_empty() {
        let list = parse_font_family(&fam);
        if !list.is_empty() {
            s.font_family = Some(list);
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

/// 值里是否出现**可定值**的 `em` 长度（`1em`、`0 8px 0 .5em`）。
/// `rem` 不以数字开头，`parse_em_token` 直接拒 ⇒ 不进本通道。
fn has_em_length(value: &str) -> bool {
    !value.contains('(') && value.split_whitespace().any(|t| parse_em_token(t).is_some())
}

/// 单个 `Nem` token → `N`；不是 em 长度则 None
fn parse_em_token(token: &str) -> Option<f32> {
    let (num, unit) = token.split_at(token.len().saturating_sub(2));
    if unit.eq_ignore_ascii_case("em") {
        num.trim().parse::<f32>().ok()
    } else {
        None
    }
}

/// 把值中每个 `Nem` 换成 `N × base` 的无单位数（其余 token 原样保留），
/// 交给既有 `parse_px` / `parse_dim` 通道，避免给每个属性再开一条 em 分支。
fn substitute_em(value: &str, base: f32) -> String {
    value
        .split_whitespace()
        .map(|tok| match parse_em_token(tok) {
            Some(em) => format!("{}", em * base),
            None => tok.to_string(),
        })
        .collect::<Vec<_>>()
        .join(" ")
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

/// 四边/gap 的有限长度语法；无效值不能以 parse_px 的 0 伪装有效声明。
fn parse_spacing_value(value: &str, auto: bool) -> Option<Dim> {
    let value = value.trim();
    if value.eq_ignore_ascii_case("auto") {
        return auto.then_some(Dim::Auto);
    }
    let dim = parse_dim(value);
    match dim {
        Dim::Px(n) | Dim::Percent(n) if n.is_finite() && (auto || n >= 0.0) => Some(dim),
        _ => None,
    }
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

fn parse_inset_value(value: &str) -> Option<(Dim, Option<CalcInset>)> {
    let v = value.trim();
    if v.starts_with("calc(") {
        let calc = parse_calc_inset(v)?;
        return Some((Dim::Percent(calc.percent), Some(calc)));
    }
    let dim = parse_dim(v);
    match dim {
        Dim::Px(n) | Dim::Percent(n) if n.is_finite() => Some((dim, None)),
        Dim::Auto if v.eq_ignore_ascii_case("auto") => Some((dim, None)),
        _ => None,
    }
}

fn parse_items_align(value: &str) -> Option<ItemsAlign> {
    match value.trim() {
        "stretch" | "normal" => Some(ItemsAlign::Stretch),
        "center" => Some(ItemsAlign::Center),
        "start" | "flex-start" | "self-start" => Some(ItemsAlign::FlexStart),
        "end" | "flex-end" | "self-end" => Some(ItemsAlign::FlexEnd),
        _ => None,
    }
}

fn parse_content_align(value: &str) -> Option<ContentAlign> {
    match value.trim() {
        "flex-start" | "start" => Some(ContentAlign::FlexStart),
        "center" => Some(ContentAlign::Center),
        "flex-end" | "end" => Some(ContentAlign::FlexEnd),
        "space-between" => Some(ContentAlign::SpaceBetween),
        // space-evenly 在无原生间距分配模型下按 space-around 近似
        "space-around" | "space-evenly" => Some(ContentAlign::SpaceAround),
        "stretch" | "normal" => Some(ContentAlign::Stretch),
        _ => None,
    }
}

/// 按分隔符切分，但跳过括号内与引号内的分隔符（CSS 函数参数/区域名保护）。
fn split_top_level(value: &str, sep: char) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut start = 0usize;
    for (i, ch) in value.char_indices() {
        match quote {
            Some(q) => {
                if ch == q {
                    quote = None;
                }
            }
            None => match ch {
                '"' | '\'' => quote = Some(ch),
                '(' => depth += 1,
                ')' => depth = (depth - 1).max(0),
                c if c == sep && depth == 0 => {
                    out.push(&value[start..i]);
                    start = i + ch.len_utf8();
                }
                _ => {}
            },
        }
    }
    out.push(&value[start..]);
    out
}

/// 顶层空白切分（`minmax(0, 1fr)` 内部的空格不切）。
pub(crate) fn split_grid_tokens(value: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start: Option<usize> = None;
    for (i, ch) in value.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = (depth - 1).max(0),
            c if c.is_whitespace() && depth == 0 => {
                if let Some(s) = start.take() {
                    out.push(&value[s..i]);
                }
            }
            _ => {
                if start.is_none() {
                    start = Some(i);
                }
            }
        }
    }
    if let Some(s) = start {
        out.push(&value[s..]);
    }
    out
}

/// `min()`/`max()`/`clamp()`/`calc()` 的保守求值：能折成 px 才返回。
///
/// 百分比参数在数学函数内没有包含块上下文，按「极大值」参与选支——这正是
/// `minmax(min(150px, 100%), 1fr)`（n-form-item 的真实写法）想要的语义：
/// 容器足够宽时 100% ≥ 150px，min 取 150px。折不出的整条返回 None（退化为 Auto）。
fn eval_math_arg(arg: &str) -> Option<f32> {
    let t = arg.trim();
    if let Some(px) = t.strip_suffix("px") {
        return px.trim().parse().ok();
    }
    if t.ends_with('%') {
        return Some(1_000_000.0);
    }
    // CSS 允许无单位零参与长度计算：`minmax(0, 1fr)` 是网格模板的常见写法
    if t.parse::<f32>().is_ok_and(|v| v == 0.0) {
        return Some(0.0);
    }
    None
}

fn eval_math_length(tok: &str) -> Option<f32> {
    let t = tok.trim();
    if let Some(px) = t.strip_suffix("px") {
        return px.trim().parse().ok();
    }
    if t.parse::<f32>().is_ok_and(|v| v == 0.0) {
        return Some(0.0);
    }
    for name in ["min", "max", "clamp", "calc"] {
        let Some(inner) = t
            .strip_prefix(name)
            .map(str::trim_start)
            .and_then(|v| v.strip_prefix('('))
            .and_then(|v| v.strip_suffix(')'))
        else {
            continue;
        };
        let args: Vec<f32> = split_top_level(inner, ',')
            .iter()
            .filter_map(|a| eval_math_arg(a))
            .collect();
        match name {
            "min" if !args.is_empty() => {
                return args.iter().copied().reduce(f32::min);
            }
            "max" if !args.is_empty() => {
                return args.iter().copied().reduce(f32::max);
            }
            "clamp" if args.len() == 3 => {
                return Some(args[1].clamp(args[0], args[2]));
            }
            "calc" if args.len() == 1 => return Some(args[0]),
            _ => return None,
        }
    }
    None
}

/// 单条轨道尺寸。返回 None = **不是**可识别的轨道 token（拼写错误/未知关键字）；
/// 可识别但无法定值的数学函数退化为 `Auto`（真实页面存在含 `%` 的 `min()`，
/// 不能因为算不出一个确定值就把整条模板判死）。
fn parse_track_size(tok: &str) -> Option<GridTrackSize> {
    let t = tok.trim();
    match t.to_ascii_lowercase().as_str() {
        "auto" => return Some(GridTrackSize::Auto),
        "min-content" => return Some(GridTrackSize::MinContent),
        "max-content" => return Some(GridTrackSize::MaxContent),
        _ => {}
    }
    if let Some(n) = t.strip_suffix("fr") {
        return Some(
            n.trim()
                .parse::<f32>()
                .map(GridTrackSize::Fr)
                .unwrap_or(GridTrackSize::Auto),
        );
    }
    if let Some(inner) = t
        .strip_prefix("fit-content(")
        .and_then(|v| v.strip_suffix(')'))
    {
        return Some(
            eval_math_length(inner)
                .map(GridTrackSize::FitContent)
                .unwrap_or(GridTrackSize::Auto),
        );
    }
    if let Some(p) = t.strip_suffix('%') {
        return Some(
            p.trim()
                .parse::<f32>()
                .map(|f| GridTrackSize::Percent(f / 100.0))
                .unwrap_or(GridTrackSize::Auto),
        );
    }
    if let Some(px) = eval_math_length(t) {
        return Some(GridTrackSize::Px(px));
    }
    // 数学函数（min/max/clamp/calc）是合法 token：折不出来按 Auto，不判失败
    let math = ["min(", "max(", "clamp(", "calc("]
        .iter()
        .any(|f| t.starts_with(f));
    if math {
        return Some(GridTrackSize::Auto);
    }
    None
}

fn parse_grid_track(tok: &str) -> Option<GridTrack> {
    let t = tok.trim();
    if let Some(inner) = t.strip_prefix("minmax(").and_then(|v| v.strip_suffix(')')) {
        let parts = split_top_level(inner, ',');
        if parts.len() != 2 {
            return None;
        }
        let min = parse_track_size(parts[0])?;
        let max = parse_track_size(parts[1])?;
        // min 侧不接受 fr/fit-content（CSS 语义），按 Auto 处理
        let min = match min {
            GridTrackSize::Fr(_) | GridTrackSize::FitContent(_) => GridTrackSize::Auto,
            other => other,
        };
        return Some(GridTrack { min, max });
    }
    let size = parse_track_size(t)?;
    Some(match size {
        // 裸 `1fr` = `minmax(auto, 1fr)`（CSS 语义）
        GridTrackSize::Fr(f) => GridTrack {
            min: GridTrackSize::Auto,
            max: GridTrackSize::Fr(f),
        },
        s => GridTrack { min: s, max: s },
    })
}

fn parse_track_component(tok: &str) -> Option<GridTemplateComponent> {
    let t = tok.trim();
    if let Some(inner) = t.strip_prefix("repeat(").and_then(|v| v.strip_suffix(')')) {
        let parts = split_top_level(inner, ',');
        if parts.len() != 2 {
            return None;
        }
        let kind = match parts[0].trim().to_ascii_lowercase().as_str() {
            "auto-fill" => GridRepeat::AutoFill,
            "auto-fit" => GridRepeat::AutoFit,
            n => GridRepeat::Count(n.parse::<u16>().ok()?),
        };
        let tracks: Option<Vec<GridTrack>> = split_grid_tokens(parts[1])
            .iter()
            .map(|t| parse_grid_track(t))
            .collect();
        let tracks = tracks?;
        if tracks.is_empty() {
            return None;
        }
        return Some(GridTemplateComponent::Repeat(kind, tracks));
    }
    parse_grid_track(t).map(GridTemplateComponent::Single)
}

pub fn parse_grid_template(value: &str) -> Option<Vec<GridTemplateComponent>> {
    let mut out = Vec::new();
    for tok in split_grid_tokens(value) {
        // 任一轨道解析不了就整体放弃：半套模板会让后续轨道全部错位
        out.push(parse_track_component(tok)?);
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

pub fn parse_grid_areas(value: &str) -> Option<Vec<Vec<Option<String>>>> {
    let mut rows = Vec::new();
    let mut rest = value;
    while let Some(start) = rest.find('"') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('"') else { break };
        let cells: Vec<Option<String>> = after[..end]
            .split_whitespace()
            .map(|t| {
                if t == "." {
                    None
                } else {
                    Some(t.to_string())
                }
            })
            .collect();
        if !cells.is_empty() {
            rows.push(cells);
        }
        rest = &after[end + 1..];
    }
    if rows.is_empty() {
        None
    } else {
        Some(rows)
    }
}

fn parse_grid_line(tok: &str) -> GridLine {
    let t = tok.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("auto") {
        return GridLine::Auto;
    }
    if let Some(rest) = t.strip_prefix("span") {
        if let Ok(n) = rest.trim().parse::<u16>() {
            return GridLine::Span(n);
        }
    }
    if let Ok(i) = t.parse::<i16>() {
        if i != 0 {
            return GridLine::Line(i);
        }
    }
    GridLine::Auto
}

pub fn parse_grid_line_pair(value: &str) -> Option<[GridLine; 2]> {
    let parts = split_top_level(value, '/');
    let first = parts.first()?;
    Some([
        parse_grid_line(first),
        parts.get(1).map(|v| parse_grid_line(v)).unwrap_or(GridLine::Auto),
    ])
}

fn apply_grid_area(s: &mut Style, value: &str) {
    let parts = split_top_level(value, '/');
    if parts.len() == 1 {
        let t = parts[0].trim();
        let looks_numeric = t.parse::<i16>().is_ok();
        let is_span = t.to_ascii_lowercase().starts_with("span");
        if !t.is_empty()
            && !t.eq_ignore_ascii_case("auto")
            && !looks_numeric
            && !is_span
        {
            s.grid_area_name = Some(t.to_string());
            s.grid_row = None;
            s.grid_column = None;
            return;
        }
    }
    s.grid_area_name = None;
    let get = |i: usize| parts.get(i).map(|v| parse_grid_line(v)).unwrap_or(GridLine::Auto);
    // CSS grid-area: row-start / column-start / row-end / column-end
    s.grid_row = Some([get(0), get(2)]);
    s.grid_column = Some([get(1), get(3)]);
}


/// CSS `flex` 简写 → grow/shrink/basis。
///
/// 旧实现只认单数字（等价只设 grow），`flex:1` 的 basis 停在 `auto`，
/// 与 CSS 的 `1 1 0%` 不一致——`flex:1` 子项会按内容宽先占位再分剩余空间，
/// 宽度分配与浏览器不同。`0 0 6px`（分隔条）这类三值写法以前被整条忽略。
fn apply_flex_shorthand(s: &mut Style, value: &str) {
    let v = value.trim();
    match v {
        "none" => {
            s.flex_grow = Some(0.0);
            s.flex_shrink = Some(0.0);
            s.flex_basis = Some(Dim::Auto);
            return;
        }
        "auto" => {
            s.flex_grow = Some(1.0);
            s.flex_shrink = Some(1.0);
            s.flex_basis = Some(Dim::Auto);
            return;
        }
        _ => {}
    }
    let toks: Vec<&str> = v.split_whitespace().collect();
    match toks.len() {
        0 => {}
        1 => {
            if let Ok(g) = toks[0].parse::<f32>() {
                s.flex_grow = Some(g);
                s.flex_shrink = Some(1.0);
                s.flex_basis = Some(Dim::Percent(0.0));
            } else {
                s.flex_grow = Some(1.0);
                s.flex_shrink = Some(1.0);
                s.flex_basis = Some(parse_dim(toks[0]));
            }
        }
        _ => {
            s.flex_grow = toks[0].parse().ok().or(Some(0.0));
            s.flex_shrink = toks[1].parse().ok().or(Some(1.0));
            s.flex_basis = match toks.get(2) {
                Some(b) => Some(parse_dim(b)),
                // 不定主轴下 0% 按内容取 basis，不能折成总可解析的 0px。
                None if toks[1].parse::<f32>().is_ok() => Some(Dim::Percent(0.0)),
                None => Some(Dim::Auto),
            };
        }
    }
}

fn parse_border_color(value: &str) -> Option<Option<[f32; 4]>> {
    if value.eq_ignore_ascii_case("currentcolor") { Some(None) }
    else { parse_color(value).filter(|color| color.iter().all(|value| value.is_finite())).map(Some) }
}

fn border_length(value: &str) -> Option<f32> {
    outline_length(value, true).filter(|value| *value <= 65536.0)
}

fn edge_values<T: Copy>(values: &[T]) -> Option<[T; 4]> {
    match values { [a] => Some([*a; 4]), [a, b] => Some([*a, *b, *a, *b]),
        [a, b, c] => Some([*a, *b, *c, *b]), [a, b, c, d] => Some([*a, *b, *c, *d]), _ => None }
}

fn parse_border_colors(tokens: &[&str]) -> Option<[Option<[f32; 4]>; 4]> {
    if tokens.len() > 4 { return None; }
    let colors: Option<Vec<_>> = tokens.iter().map(|value| parse_border_color(value)).collect();
    edge_values(&colors?)
}

fn parse_border_widths(tokens: &[&str]) -> Option<[f32; 4]> {
    if tokens.len() > 4 { return None; }
    let widths: Option<Vec<_>> = tokens.iter().map(|value| border_length(value)).collect();
    edge_values(&widths?)
}

/// `border` / `border-<edge>` 有界简写；先验证全部 token，再更新对应边。
fn apply_border_shorthand(s: &mut Style, value: &str, edge: Option<usize>) -> bool {
    let tokens = split_grid_tokens(value);
    if tokens.is_empty() || tokens.len() > 3 { return false; }
    let (mut width, mut solid, mut color) = (None, None, None);
    for token in tokens {
        if matches!(token, "solid" | "none" | "hidden") {
            if solid.is_some() { return false; }
            solid = Some(token == "solid");
        } else if let Some(value) = border_length(token) {
            if width.is_some() { return false; }
            width = Some(value);
        } else if let Some(value) = parse_border_color(token) {
            if color.is_some() { return false; }
            color = Some(value);
        } else { return false; }
    }
    let width = if solid == Some(true) { width.unwrap_or(3.0) } else { 0.0 };
    if let Some(edge) = edge { s.set_border_edge(edge, width); }
    else { for edge in 0..4 { s.set_border_edge(edge, width); } s.border_width = width; }
    s.set_border_color(edge, color.unwrap_or(None));
    true
}

fn parse_overflow(value: &str) -> Option<OverflowKind> {
    match value.trim() {
        "visible" => Some(OverflowKind::Visible),
        "hidden" => Some(OverflowKind::Hidden),
        "clip" => Some(OverflowKind::Clip),
        "scroll" => Some(OverflowKind::Scroll),
        "auto" | "overlay" => Some(OverflowKind::Auto),
        _ => None,
    }
}

/// CSS `box-shadow` 列表（顶层逗号分隔，括号内逗号不算）。
/// `pub(crate)`：`sheet.rs` 的宿主合成浮层用**同一个解析器**吃 `--shadow-*` 令牌串，
/// 避免「JS 下拉一套口径、宿主菜单另一套口径」（§14）。
pub(crate) fn parse_box_shadow(value: &str) -> Vec<BoxShadow> {
    let v = value.trim();
    if v.is_empty() || v.eq_ignore_ascii_case("none") {
        return Vec::new();
    }
    split_top_commas(v)
        .into_iter()
        .filter_map(parse_one_shadow)
        .collect()
}

fn parse_one_shadow(raw: &str) -> Option<BoxShadow> {
    let (color, rest) = split_color(raw);
    let mut nums = Vec::new();
    let mut inset = false;
    for tok in rest.split_whitespace() {
        if tok.eq_ignore_ascii_case("inset") {
            inset = true;
        } else if tok.ends_with("px") || tok.parse::<f32>().is_ok() {
            nums.push(parse_px(tok));
        }
    }
    if nums.is_empty() {
        return None;
    }
    Some(BoxShadow {
        inset,
        x: nums[0],
        y: nums.get(1).copied().unwrap_or(0.0),
        blur: nums.get(2).copied().unwrap_or(0.0),
        spread: nums.get(3).copied().unwrap_or(0.0),
        color: color.unwrap_or([0.0, 0.0, 0.0, 0.2]),
    })
}

fn split_top_commas(value: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (i, ch) in value.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                out.push(value[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(value[start..].trim());
    out
}

/// 从声明值里摘出颜色（`#hex` / `rgb()` / `rgba()` / 命名色），
/// 返回 (颜色, 去掉颜色后的剩余 token 文本)。
fn split_color(value: &str) -> (Option<[f32; 4]>, String) {
    let lower = value.to_ascii_lowercase();
    for name in ["rgba(", "rgb("] {
        if let Some(pos) = lower.find(name) {
            let tail = &value[pos..];
            if let Some(end) = paren_end(tail) {
                let color = parse_color(&tail[..=end]);
                let rest = format!("{} {}", &value[..pos], &tail[end + 1..]);
                return (color, rest);
            }
        }
    }
    if let Some(pos) = value.find('#') {
        let hex: String = value[pos + 1..]
            .chars()
            .take_while(|c| c.is_ascii_hexdigit())
            .collect();
        if hex.len() >= 3 {
            let color = parse_color(&format!("#{hex}"));
            let rest = format!("{} {}", &value[..pos], &value[pos + 1 + hex.len()..]);
            return (color, rest);
        }
    }
    if value.split_whitespace().any(|t| t.eq_ignore_ascii_case("transparent")) {
        let rest = value
            .split_whitespace()
            .filter(|t| !t.eq_ignore_ascii_case("transparent"))
            .collect::<Vec<_>>()
            .join(" ");
        return (Some([0.0; 4]), rest);
    }
    for token in value.split_whitespace() {
        if let Some(color) = parse_color(token) {
            let rest = value.split_whitespace().filter(|part| *part != token).collect::<Vec<_>>().join(" ");
            return (Some(color), rest);
        }
    }
    (None, value.to_string())
}

fn paren_end(s: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (i, ch) in s.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// `#rgb` / `#rrggbb` / `#rrggbbaa` / `rgb()` / `rgba()` / `transparent`
/// → [r, g, b, a]（sRGB 0-1 直通，渲染目标非 sRGB）
pub fn parse_color(value: &str) -> Option<[f32; 4]> {
    let v = value.trim();
    let named = match v.to_ascii_lowercase().as_str() {
        "black" => Some(0x000000u32), "silver" => Some(0xc0c0c0),
        "gray" | "grey" => Some(0x808080), "white" => Some(0xffffff),
        "maroon" => Some(0x800000), "red" => Some(0xff0000),
        "purple" => Some(0x800080), "fuchsia" | "magenta" => Some(0xff00ff),
        "green" => Some(0x008000), "lime" => Some(0x00ff00),
        "olive" => Some(0x808000), "yellow" => Some(0xffff00),
        "navy" => Some(0x000080), "blue" => Some(0x0000ff),
        "teal" => Some(0x008080), "aqua" | "cyan" => Some(0x00ffff),
        "orange" => Some(0xffa500), "rebeccapurple" => Some(0x663399),
        _ => None,
    };
    if let Some(rgb) = named {
        return Some([((rgb >> 16) & 255) as f32 / 255.0, ((rgb >> 8) & 255) as f32 / 255.0, (rgb & 255) as f32 / 255.0, 1.0]);
    }
    if v.eq_ignore_ascii_case("transparent") {
        return Some([0.0, 0.0, 0.0, 0.0]);
    }
    if v.to_ascii_lowercase().starts_with("rgb") {
        let open = v.find('(')?;
        let inner = v[open + 1..].strip_suffix(')')?;
        let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
        if parts.len() < 3 {
            return None;
        }
        let comp = |p: &str| -> Option<f32> {
            if let Some(pct) = p.strip_suffix('%') {
                Some(pct.trim().parse::<f32>().ok()? / 100.0 * 255.0)
            } else {
                p.parse::<f32>().ok()
            }
        };
        let r = comp(parts[0])?.clamp(0.0, 255.0);
        let g = comp(parts[1])?.clamp(0.0, 255.0);
        let b = comp(parts[2])?.clamp(0.0, 255.0);
        let a = match parts.get(3) {
            Some(p) => {
                let p = p.trim();
                if let Some(pct) = p.strip_suffix('%') {
                    pct.trim().parse::<f32>().ok()? / 100.0
                } else {
                    p.parse::<f32>().ok()?
                }
            }
            None => 1.0,
        };
        return Some([r / 255.0, g / 255.0, b / 255.0, a.clamp(0.0, 1.0)]);
    }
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

/// A.31：解析 CSS `font-family` 值为族列表。
///
/// 规则（够用即可，不做完整 CSS 词法）：
/// - 按逗号切分；每项 trim；
/// - 引号（`'` / `"`）包裹的整项去引号（`'Microsoft YaHei'` → `Microsoft YaHei`）；
/// - 空项丢弃；
/// - 泛型族（`serif`/`sans-serif`/`monospace`/`cursive`/`fantasy`）保留为小写字面，
///   由渲染层映射到 `cosmic_text::Family` 的对应变体。
pub fn parse_font_family(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw in value.split(',') {
        let item = raw.trim();
        if item.is_empty() {
            continue;
        }
        let unq = item
            .strip_prefix('\'')
            .and_then(|s| s.strip_suffix('\''))
            .or_else(|| item.strip_prefix('"').and_then(|s| s.strip_suffix('"')))
            .unwrap_or(item)
            .trim();
        if unq.is_empty() {
            continue;
        }
        out.push(unq.to_string());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    /// 边界 8 血训：`font-size: inherit` 不得解析成 `Some(0)`。V 线的继承权威在
    /// `Tree::resolve_node_family`（未声明 = 取父值），伪造一个 0 会把 naive 选中态
    /// 标签砸成 2px 高的空盒——画面只剩白框，字没了。
    #[test]
    fn svg_inherit_clears_deferred_stroke_width() {
        let mut style = Style::default();
        style.apply("stroke-width", "1em");
        style.apply("stroke-width", "inherit");
        style.resolve_em(24.0, 1.0);
        assert_eq!(style.stroke_width, None, "inherit must discard the old em declaration before parent inheritance");
    }

    #[test]
    fn css_wide_inherit_leaves_the_property_undeclared() {
        let mut s = Style::default();
        assert!(s.apply("font-size", "inherit"), "属性名仍须计入生效率口径");
        assert_eq!(s.font_size, None, "inherit 不得写成 Some(0)");
        assert!(s.apply("line-height", "inherit"));
        assert_eq!(s.line_height, None);
        assert!(s.apply("font-size", "14px"));
        assert_eq!(s.font_size, Some(14.0), "正常值不受守卫影响");
    }

    #[test]
    fn batch30_line_height_ratio_is_not_a_dpi_length() {
        let mut ratio = Style::default();
        ratio.apply("line-height", "1.6");
        let before = ratio.clone();
        ratio.scale_all(2.0);
        assert_eq!(ratio, before, "unitless ratio must not scale with DPI");

        let mut length = Style::default();
        length.apply("line-height", "16px");
        length.scale_all(2.0);
        let mut expected = Style::default();
        expected.apply("line-height", "32px");
        assert_eq!(length, expected, "absolute length scales once");
    }

    #[test]
    fn batch30_line_height_inherit_clears_previous_value_and_em() {
        for keyword in ["inherit", "unset"] {
            for previous in ["36px", "1.6", "2em"] {
                let mut s = Style::default();
                s.apply("lineHeight", previous);
                s.apply("lineHeight", keyword);
                assert!(s.line_height.is_none(), "{previous} -> {keyword} must inherit");
                assert!(s.pending_em.is_empty(), "{previous} -> {keyword} must discard old em");
            }
        }
    }

    #[test]
    fn batch30_invalid_line_height_keeps_previous_declaration() {
        for value in ["-1", "-1px", "NaN", "inf", "1.5oops", ""] {
            let mut s = Style::default();
            s.apply("line-height", "36px");
            let before = s.clone();
            assert!(s.apply("line-height", value));
            assert_eq!(s, before, "invalid line-height {value:?} must not overwrite 36px");
        }
    }

    /// `em` 的两条硬语义：基准是**本节点最终字号**（不是声明时已知的字号），且
    /// `font-size` 自己的基准是父级。naive 每个内部图标都是
    /// `.n-base-icon{width:1em;height:1em}` + 别处给的 `font-size`，定值顺序错
    /// 一步就退回 0×0（▾/× 隐身）。
    #[test]
    fn em_lengths_resolve_after_the_font_size_is_known() {
        let mut s = Style::default();
        // 先声明 1em（此刻字号未知），后声明 font-size —— 定值仍要用最终字号
        s.apply("width", "1em");
        s.apply("height", "1em");
        assert_eq!(s.width, Some(Dim::Auto), "挂账期间不得伪造显式尺寸");
        s.apply("font-size", "16px");
        s.resolve_em(13.0, 1.0);
        assert_eq!(s.width, Some(Dim::Px(16.0)));
        assert_eq!(s.height, Some(Dim::Px(16.0)));
        assert_eq!(s.pending_em.len(), 0, "定值后账本必须清空");
    }

    #[test]
    fn em_on_font_size_uses_the_parent_size_and_later_declaration_wins() {
        let mut s = Style::default();
        s.apply("font-size", "1.5em");
        s.resolve_em(13.0, 1.0);
        assert_eq!(s.font_size, Some(19.5), "em 字号以父级 13 为基准");
        // 同键后写覆盖前写：`.5em` 之后又声明 `10px`，px 必须赢
        let mut t = Style::default();
        t.apply("padding", "0.5em");
        t.apply("font-size", "20px");
        t.resolve_em(13.0, 1.0);
        assert_eq!(t.padding.top, 10.0);
        t.apply("padding", "10px");
        t.resolve_em(13.0, 1.0);
        assert_eq!(t.padding.top, 10.0, "已定值的属性不得被旧 em 账覆写");
        // 多值简写只换算 em token，其它 token 原样
        let mut u = Style::default();
        u.apply("margin", "0 8px 0 1em");
        u.apply("font-size", "14px");
        u.resolve_em(13.0, 1.0);
        assert_eq!(u.margin.top, 0.0);
        assert_eq!(u.margin.right, 8.0, "非 em token 原样保留");
        assert_eq!(u.margin.bottom, 0.0);
        assert_eq!(u.margin.left, 14.0, "四值简写序 = top right bottom left");
        // calc()/var() 不挂账（无通道），rem 不是 em
        assert!(!has_em_length("calc(100% - 1em)"));
        assert!(!has_em_length("1rem"));
        assert_eq!(substitute_em("1.5em", 10.0), "15");
    }

    #[test]
    fn normalize_camel_case_keys() {
        assert_eq!(normalize_key("fontSize"), "font-size");
        assert_eq!(normalize_key("flexDirection"), "flex-direction");
        assert_eq!(normalize_key("background-color"), "background-color");
        assert_eq!(normalize_key("width"), "width");
        assert_eq!(normalize_key("fontWeight"), "font-weight");
    }

    #[test]
    fn align_self_tri_state() {
        let mut s = Style::default();
        s.apply("align-self", "flex-start");
        assert_eq!(s.align_self, Some(ItemsAlign::FlexStart), "align-self:flex-start 必须可表达（另一值不得沿用旧布尔）");
        s.apply("align-self", "flex-end");
        assert_eq!(s.align_self, Some(ItemsAlign::FlexEnd));
        s.apply("align-self", "stretch");
        assert_eq!(s.align_self, Some(ItemsAlign::Stretch), "stretch 必须覆盖父级 center，不能冒充 auto");
        s.apply("align-self", "auto");
        assert_eq!(s.align_self, None, "只有 auto 撤销自身对齐");
    }

    #[test]
    fn grid_template_parses_naive_shapes() {
        // n-form-item 的真实三条：左标签 / 顶标签 / 无标签
        assert_eq!(
            parse_grid_template("auto minmax(0, 1fr)"),
            Some(vec![
                GridTemplateComponent::Single(GridTrack {
                    min: GridTrackSize::Auto,
                    max: GridTrackSize::Auto,
                }),
                GridTemplateComponent::Single(GridTrack {
                    min: GridTrackSize::Px(0.0),
                    max: GridTrackSize::Fr(1.0),
                }),
            ])
        );
        assert_eq!(
            parse_grid_template("minmax(0, 100%)"),
            Some(vec![GridTemplateComponent::Single(GridTrack {
                min: GridTrackSize::Px(0.0),
                max: GridTrackSize::Percent(1.0),
            })])
        );
        assert_eq!(
            parse_grid_template("minmax(39px, auto) 1fr"),
            Some(vec![
                GridTemplateComponent::Single(GridTrack {
                    min: GridTrackSize::Px(39.0),
                    max: GridTrackSize::Auto,
                }),
                GridTemplateComponent::Single(GridTrack {
                    min: GridTrackSize::Auto,
                    max: GridTrackSize::Fr(1.0),
                }),
            ])
        );
        assert_eq!(
            parse_grid_template("repeat(3, 1fr)"),
            Some(vec![GridTemplateComponent::Repeat(
                GridRepeat::Count(3),
                vec![GridTrack { min: GridTrackSize::Auto, max: GridTrackSize::Fr(1.0) }],
            )])
        );
        // 任一轨道解析失败 → 整条放弃（半套模板会让后续轨道错位）
        assert_eq!(parse_grid_template("1fr garbage("), None);
    }

    #[test]
    fn grid_areas_and_placement_parse() {
        assert_eq!(
            parse_grid_areas(r#""label blank"  "label feedback""#),
            Some(vec![
                vec![Some("label".to_string()), Some("blank".to_string())],
                vec![Some("label".to_string()), Some("feedback".to_string())],
            ])
        );
        // `.` 是空单元；两个引号行之间的双空格不得吞行
        assert_eq!(
            parse_grid_areas(r#""text mark"  "text .""#),
            Some(vec![
                vec![Some("text".to_string()), Some("mark".to_string())],
                vec![Some("text".to_string()), None],
            ])
        );

        let mut s = Style::default();
        s.apply("grid-area", "label");
        assert_eq!(s.grid_area_name.as_deref(), Some("label"));
        // 斜杠形式 → 显式四线（行优先：row-start / col-start / row-end / col-end）
        s.apply("grid-area", "2 / 1 / 3 / 2");
        assert_eq!(s.grid_area_name, None);
        assert_eq!(s.grid_row, Some([GridLine::Line(2), GridLine::Line(3)]));
        assert_eq!(s.grid_column, Some([GridLine::Line(1), GridLine::Line(2)]));
        s.apply("grid-column", "span 2");
        assert_eq!(s.grid_column, Some([GridLine::Span(2), GridLine::Auto]));
    }

    #[test]
    fn grid_tracks_scale_with_dpi() {
        let mut s = Style::default();
        s.apply("grid-template-columns", "auto minmax(0, 1fr)");
        s.apply("grid-template-rows", "40px 1fr");
        s.scale_all(2.0);
        let cols = s.grid_template_columns.expect("columns");
        match &cols[1] {
            GridTemplateComponent::Single(t) => assert_eq!(t.min, GridTrackSize::Px(0.0)),
            other => panic!("expected single track, got {other:?}"),
        }
        let rows = s.grid_template_rows.expect("rows");
        match &rows[0] {
            GridTemplateComponent::Single(t) => assert_eq!(t.min, GridTrackSize::Px(80.0)),
            other => panic!("expected single track, got {other:?}"),
        }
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
        assert_eq!(parse_color("red"), Some([1.0, 0.0, 0.0, 1.0]));
        assert_eq!(parse_color("not-a-color"), None);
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
        assert!(!s.apply("unrecognized-property", "unused"));
        assert_eq!(s, Style::default(), "unrecognized keys cannot change state");
        assert!(s.apply("animation", "spin 1s linear"));
        assert_eq!(s.animation.names, ["spin"]);
        assert_eq!(s.animation.durations_ms, [1000.0]);
        assert!(s.apply("transition", "all .3s"));
        assert_eq!(s.transition.properties, ["all"]);
        assert_eq!(s.transition.durations_ms, [300.0]);
    }

    #[test]
    fn cursor_parses_to_kind() {
        // 2026-10-31 菜单批：cursor 自「登记不消费」清单转入真实映射
        let mut s = Style::default();
        s.apply("cursor", "pointer");
        assert_eq!(s.cursor, Some(CursorKind::Pointer));
        s.apply("cursor", "text");
        assert_eq!(s.cursor, Some(CursorKind::Text));
        s.apply("cursor", "auto");
        assert_eq!(s.cursor, Some(CursorKind::Default));
    }

    #[test]
    fn transform_translate_parses_naive_shapes() {
        let mut s = Style::default();
        let matrix = |s: &Style| s.transform.as_ref().unwrap().resolve([100.0,60.0]).unwrap();
        s.apply("transform", "translateX(-50%) translateY(-50%)");
        assert_eq!(matrix(&s).point([0.0,0.0]), [-50.0,-30.0]);
        s.apply("transform", "translateY(-3px)");
        assert_eq!(matrix(&s).point([0.0,0.0]), [0.0,-3.0]);
        s.apply("transform", "scale(1) translateX(-50%) rotate(90deg)");
        let point=matrix(&s).point([4.0,0.0]);
        assert!((point[0]+50.0).abs()<0.0001 && (point[1]-4.0).abs()<0.0001);
        s.apply("transform", "scale(0.75)");
        assert_eq!(matrix(&s).point([4.0,8.0]), [3.0,6.0]);
        s.apply("transform", "translate(10px, -50%)");
        s.scale_all(2.0);
        assert_eq!(matrix(&s).point([0.0,0.0]), [20.0,-30.0]);
    }

    #[test]
    fn calc_inset_parser_retains_affine_terms_and_rejects_unsupported_math() {
        assert_eq!(parse_calc_inset("calc(100% - 18px - 2px)"),
            Some(CalcInset { percent: 1.0, px: -20.0 }));
        assert_eq!(parse_calc_inset(" calc(-25% + 2.5px + 75% - -1.5px) "),
            Some(CalcInset { percent: 0.5, px: 4.0 }));
        assert_eq!(parse_calc_inset("calc(2px - 5px)"),
            Some(CalcInset { percent: 0.0, px: -3.0 }));
        for bad in [
            "calc()", "calc(100% -)", "calc(100% 2px)", "calc(100%-2px)",
            "calc(100% * 2)", "calc(100% / 0)", "calc((100% - 2px))",
            "calc(100% - calc(2px))", "calc(100% - var(--x))", "calc(100% - 1em)",
            "calc(NaNpx + 1%)", "calc(infpx + 1%)", "calc(1e40px + 1%)",
            "calc(3e38px + 3e38px)", "calc(100% - 2px))", "calc(100% + 1)",
        ] {
            assert_eq!(parse_calc_inset(bad), None, "must reject {bad:?}");
        }
    }

    #[test]
    fn calc_inset_cascade_shorthand_and_dpi_only_scale_px() {
        let mut s = Style::default();
        s.apply("left", "2px");
        s.apply("left", "calc(100% - 18px - 2px)");
        assert_eq!(s.inset[3], Some(Dim::Percent(1.0)));
        assert_eq!(s.inset_calc[3], Some(CalcInset { percent: 1.0, px: -20.0 }));
        s.scale_all(2.0);
        assert_eq!(s.inset[3], Some(Dim::Percent(1.0)));
        assert_eq!(s.inset_calc[3], Some(CalcInset { percent: 1.0, px: -40.0 }));
        s.apply("left", "2px");
        assert_eq!(s.inset[3], Some(Dim::Px(2.0)));
        assert_eq!(s.inset_calc[3], None, "later plain length clears deferred calc");

        s.apply("inset", "calc(50% - 2px) 4px auto calc(100% - 8px)");
        assert_eq!(s.inset, [Some(Dim::Percent(0.5)), Some(Dim::Px(4.0)),
            Some(Dim::Auto), Some(Dim::Percent(1.0))]);
        assert_eq!(s.inset_calc, [Some(CalcInset { percent: 0.5, px: -2.0 }),
            None, None, Some(CalcInset { percent: 1.0, px: -8.0 })]);
        let before = s.clone();
        s.apply("inset", "calc(50% * 2) 4px");
        s.apply("left", "calc(100% - 1em)");
        assert_eq!(s, before, "invalid expressions must not erase a valid declaration");
        s.apply("inset", "0");
        assert_eq!(s.inset, [Some(Dim::Px(0.0)); 4]);
        assert_eq!(s.inset_calc, [None; 4], "plain shorthand clears all four deferred edges");
        for edge in ["top", "right", "bottom", "left"] {
            s.apply(edge, "calc(25% + 3px)");
            s.apply(edge, "auto");
        }
        assert_eq!(s.inset, [Some(Dim::Auto); 4]);
        assert_eq!(s.inset_calc, [None; 4]);
    }

    #[test]
    fn single_edge_overrides() {
        let mut s = Style::default();
        s.apply("padding", "10px");
        s.apply("padding-top", "20px");
        assert_eq!(s.padding, Insets { top: 20.0, right: 10.0, bottom: 10.0, left: 10.0 });
    }

    #[test]
    fn display_position_inset_overflow_parse() {
        let mut s = Style::default();
        s.apply("display", "flex");
        s.apply("position", "absolute");
        s.apply("inset", "1px 2px 3px 4px");
        s.apply("z-index", "60");
        s.apply("overflow", "hidden auto");
        s.apply("flex-wrap", "wrap");
        s.apply("white-space", "nowrap");
        s.apply("text-overflow", "ellipsis");
        assert_eq!(s.display, Some(DisplayKind::Flex));
        assert_eq!(s.position, Some(PositionKind::Absolute));
        assert_eq!(s.inset, [Some(Dim::Px(1.0)), Some(Dim::Px(2.0)), Some(Dim::Px(3.0)), Some(Dim::Px(4.0))]);
        assert_eq!(s.z_index, Some(60));
        assert_eq!(s.overflow_x, Some(OverflowKind::Hidden));
        assert_eq!(s.overflow_y, Some(OverflowKind::Auto));
        assert_eq!(s.flex_wrap, Some(FlexWrapKind::Wrap));
        assert_eq!(s.white_space, Some(WhiteSpaceKind::NoWrap));
        assert_eq!(s.text_overflow, Some(TextOverflowKind::Ellipsis));

        s.apply("display", "inline-flex");
        assert_eq!(s.display, Some(DisplayKind::Flex), "inline-flex 按内容收缩，用 flex 近似");
        s.apply("display", "none");
        assert_eq!(s.display, Some(DisplayKind::None));
        s.apply("position", "fixed");
        assert_eq!(s.position, Some(PositionKind::Fixed), "fixed 是独立定位值（包含块语义在 layout）");
        s.apply("top", "100%");
        assert_eq!(s.inset[0], Some(Dim::Percent(1.0)));
        s.apply("inset", "0");
        assert_eq!(s.inset, [Some(Dim::Px(0.0)); 4]);
    }

    #[test]
    fn pointer_events_parse() {
        // naive 的装饰层与浮层宿主全靠这一条：`.n-button__border`/
        // `.n-dropdown-offset-container`/`.v-binder-follower-container` 都写
        // `pointer-events:none`，浮层本体用 `.v-binder-follower-content > *` 与
        // 嵌套 `.n-dropdown-menu` 写 `all` 重新开启。除 `none` 外一律可命中。
        let mut s = Style::default();
        assert_eq!(s.apply("pointer-events", "none"), true);
        assert_eq!(s.pointer_events, Some(PointerEvents::None));
        s.apply("pointer-events", "all");
        assert_eq!(s.pointer_events, Some(PointerEvents::Auto));
        s.apply("pointer-events", "auto");
        assert_eq!(s.pointer_events, Some(PointerEvents::Auto));
    }

    #[test]
    fn flex_shorthand_matches_css_basis_semantics() {
        let mut s = Style::default();
        s.apply("flex", "1");
        assert_eq!((s.flex_grow, s.flex_shrink, s.flex_basis), (Some(1.0), Some(1.0), Some(Dim::Percent(0.0))));
        s.apply("flex", "2 0");
        assert_eq!((s.flex_grow, s.flex_shrink, s.flex_basis), (Some(2.0), Some(0.0), Some(Dim::Percent(0.0))));
        s.apply("flex", "1 1 0px");
        assert_eq!(s.flex_basis, Some(Dim::Px(0.0)), "explicit zero length must remain a length");
        s.apply("flex", "0 0 6px");
        assert_eq!((s.flex_grow, s.flex_shrink, s.flex_basis), (Some(0.0), Some(0.0), Some(Dim::Px(6.0))));
        s.apply("flex", "0 0 auto");
        assert_eq!((s.flex_grow, s.flex_shrink, s.flex_basis), (Some(0.0), Some(0.0), Some(Dim::Auto)));
        s.apply("flex", "1 1 120px");
        assert_eq!(s.flex_basis, Some(Dim::Px(120.0)));
        s.apply("flex", "none");
        assert_eq!((s.flex_grow, s.flex_basis), (Some(0.0), Some(Dim::Auto)));
    }

    #[test]
    fn border_shorthand_and_rgba_colors() {
        let mut s = Style::default();
        s.apply("border", "1px solid #e8e8ed");
        assert_eq!(s.border_width, 1.0);
        assert_eq!(s.border_edges, Insets::all(1.0));
        assert_eq!(s.border_color, parse_color("#e8e8ed"));

        s.apply("border-bottom", "1px solid rgba(0, 0, 0, 0.32)");
        assert_eq!(s.border_edges.bottom, 1.0);
        assert_eq!(s.border_color, Some([0.0, 0.0, 0.0, 0.32]));
        assert_eq!(s.border_edges.left, 1.0, "单边简写不得清掉其它边");

        s.apply("border", "none");
        assert_eq!(s.border_width, 0.0);
        assert_eq!(s.border_edges, Insets::all(0.0));

        s.apply("background", "rgba(52, 199, 89, 0.13)");
        let bg = s.background.unwrap();
        assert!((bg[1] - 199.0 / 255.0).abs() < 1e-4 && (bg[3] - 0.13).abs() < 1e-4);
        s.apply("background", "transparent");
        assert_eq!(s.background, Some([0.0; 4]));
        assert_eq!(parse_color("rgb(255, 59, 48)"), Some([1.0, 59.0 / 255.0, 48.0 / 255.0, 1.0]));
    }

    #[test]
    fn box_shadow_parses_multiple_layers() {
        let shadows = parse_box_shadow("0 8px 24px rgba(0, 0, 0, 0.14), inset 0 0 0 1px rgba(255, 171, 64, 0.8)");
        assert_eq!(shadows.len(), 2);
        assert_eq!((shadows[0].x, shadows[0].y, shadows[0].blur), (0.0, 8.0, 24.0));
        assert!((shadows[0].color[3] - 0.14).abs() < 1e-4);
        assert!(shadows[1].inset);
        assert_eq!(shadows[1].spread, 1.0);
        assert!(parse_box_shadow("none").is_empty());
    }

    #[test]
    fn scale_all_scales_inset_and_shadow() {
        let mut s = Style::default();
        s.apply("inset", "2px 4px");
        s.apply("box-shadow", "0 8px 24px rgba(0, 0, 0, 0.14)");
        s.scale_all(2.0);
        assert_eq!(s.inset[0], Some(Dim::Px(4.0)));
        assert_eq!(s.inset[1], Some(Dim::Px(8.0)));
        assert_eq!((s.box_shadow[0].y, s.box_shadow[0].blur), (16.0, 48.0));
    }
}

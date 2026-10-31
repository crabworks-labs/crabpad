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
pub enum PositionKind {
    Relative,
    Absolute,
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
    pub position: Option<PositionKind>,
    /// CSS `inset`：top/right/bottom/left（`Option<Dim>`；None = 未声明）
    pub inset: [Option<Dim>; 4],
    /// CSS `transform` 的**平移**部分 `[x, y]`（None = 无声明）。
    ///
    /// 本引擎没有 3D/仿射变换模型：`scale`/`rotate`/`skew` 一律忽略，只取
    /// `translate`/`translateX`/`translateY`/`translate3d` 的平移分量——naive
    /// 的浮层居中（`translate(-50%,-50%)`）与开关滑块（`translateY(-3px)`）
    /// 依赖它。百分比相对**自身 border-box**，故只能在布局后求值（layout.rs
    /// 的 `collect_rects` 把偏移加到子树绝对坐标上）。
    pub transform_translate: Option<[Dim; 2]>,
    /// 绘制层叠序（同层兄弟按 z-index 稳定排序；None/auto 视为 0）
    pub z_index: Option<i32>,
    pub overflow_x: Option<OverflowKind>,
    pub overflow_y: Option<OverflowKind>,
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
    pub box_shadow: Vec<BoxShadow>,
    pub white_space: Option<WhiteSpaceKind>,
    pub text_overflow: Option<TextOverflowKind>,
    pub background: Option<[f32; 4]>,
    pub border_color: Option<[f32; 4]>,
    pub border_width: f32,
    pub border_edges: Insets,
    pub border_radius: f32,
    pub opacity: Option<f32>,
    pub line_height: Option<f32>,
    pub color: Option<[f32; 4]>,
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
    /// 把 `pending_em` 里的挂账长度按 CSS 口径定值（见字段注释）。
    ///
    /// 顺序即语义：`font-size` 的基准是**父级**字号，其余属性的基准是**本节点**
    /// 最终字号。必须在所有规则与行内样式都 `apply` 完、且在 `scale_all`（DPI）
    /// 之前调用，量纲才是「逻辑 px」。`rem` 不在此通道（本引擎无根字号概念）。
    pub fn resolve_em(&mut self, inherited_font_size: f32) {
        if self.pending_em.is_empty() {
            return;
        }
        let pend = std::mem::take(&mut self.pending_em);
        for (k, v) in pend.iter().filter(|(k, _)| k == "font-size") {
            self.apply(k, &substitute_em(v, inherited_font_size));
        }
        let base = self.font_size.unwrap_or(inherited_font_size);
        for (k, v) in pend.iter().filter(|(k, _)| k != "font-size") {
            self.apply(k, &substitute_em(v, base));
        }
    }

    /// 把样式表派生的**长度量**从逻辑 px 缩放到物理 px（DPI）。
    ///
    /// 存在理由（R5 根因）：`sheet.rs` 的 Px 是**逻辑**值（老架构 CSS 口径），
    /// 而 taffy 视口 / GPU 表面是**物理**像素。200% 缩放下不做这个换算，整个
    /// chrome 只有一半大小（用户观感「窗口一块黑」——标题栏 44 物理 px 应 88、
    /// 13 物理 px 文字应 26，肉眼几乎读不出）。
    ///
    /// **只缩放样式表派生值**：JS inline style（`style,<id>,<key>,<value>` op）
    /// 在 `resolve_node` 里后于本函数应用，且占位 chrome 路径（`ui/native/entries/app.js` 的
    /// `px()` 助手）**本来就已乘过 scale**——若连 inline 一起缩会双重放大
    /// （血训：`ui/native/entries/app.js` 注释「不再乘 scale（双重缩放血训）」）。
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
        for v in &mut self.inset {
            *v = dim(v, s);
        }
        if let Some(t) = &mut self.transform_translate {
            for v in t.iter_mut() {
                if let Dim::Px(px) = v {
                    *px *= s;
                }
            }
        }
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
        for shadow in &mut self.box_shadow {
            shadow.x *= s;
            shadow.y *= s;
            shadow.blur *= s;
            shadow.spread *= s;
        }
        if let Some(lh) = self.line_height {
            self.line_height = Some(lh * s);
        }
        if let Some(fs) = self.font_size {
            self.font_size = Some(fs * s);
        }
    }

    /// 逐条应用一条 `style,<key>,<value>` op（未知 key 静默忽略——CSS 超集容忍）。
    ///
    /// 返回值 = 属性名是否被本框架认识（A.4 生效率口径）。`false` 代表规则表里
    /// 有声明被静默丢弃；`true` 不代表值一定生效（如 `display:contents` 回落），
    /// 但对账时「认得属性」是必要条件。
    pub fn apply(&mut self, key: &str, value: &str) -> bool {
        // CSS 宽关键字 `inherit`/`unset`：本引擎没有「显式继承」这个状态——继承的
        // 权威在 `resolve_node_family`，它对「未声明」取父值。按数值解析会把继承链
        // 砸成 0：naive 的 `.n-base-selection-input` 声明 `font-size:inherit` +
        // `line-height:inherit`，实测字号归 0 ⇒ 选中项标签量出 240x2 的盒、画面上
        // 只剩一个白框（真机 `--vline-ui naiveselect` 点完看不见选中值）。
        // 非继承属性（height/border-radius…）取不到父值，回落引擎缺省——与 0 同档，
        // 但不再伪造一条显式声明。属性名仍算「认得」（A.4 生效率口径）。
        let v = value.trim();
        if v.eq_ignore_ascii_case("inherit") || v.eq_ignore_ascii_case("unset") {
            return true;
        }
        let nk = normalize_key(key);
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
            "position" => {
                self.position = match value.trim() {
                    "relative" | "sticky" => Some(PositionKind::Relative),
                    // 控件层无滚动视口坐标：fixed 视作 absolute（就近包含块），
                    // 顶层浮层的包含块本就是窗口尺寸，两者在 App 骨架里等价
                    "absolute" | "fixed" => Some(PositionKind::Absolute),
                    _ => None,
                }
            }
            "top" => self.inset[0] = Some(parse_dim(value)),
            "right" => self.inset[1] = Some(parse_dim(value)),
            "bottom" => self.inset[2] = Some(parse_dim(value)),
            "left" => self.inset[3] = Some(parse_dim(value)),
            "inset" => {
                let e = parse_dim4(value);
                self.inset = [Some(e[0]), Some(e[1]), Some(e[2]), Some(e[3])];
            }
            "z-index" => self.z_index = value.trim().parse().ok(),
            "transform" => self.transform_translate = Some(parse_transform_translate(value)),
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
            "border" => apply_border_shorthand(self, value, None),
            "border-top" => apply_border_shorthand(self, value, Some(0)),
            "border-right" => apply_border_shorthand(self, value, Some(1)),
            "border-bottom" => apply_border_shorthand(self, value, Some(2)),
            "border-left" => apply_border_shorthand(self, value, Some(3)),
            "border-color" | "border-top-color" | "border-right-color"
            | "border-bottom-color" | "border-left-color" => {
                if let Some(c) = parse_color(value) {
                    self.border_color = Some(c);
                }
            }
            "border-width" => {
                let e = parse_len4(value);
                self.border_width = e[0];
                self.border_edges = Insets { top: e[0], right: e[1], bottom: e[2], left: e[3] };
            }
            "border-top-width" => self.border_edges.top = parse_px(value),
            "border-right-width" => self.border_edges.right = parse_px(value),
            "border-bottom-width" => self.border_edges.bottom = parse_px(value),
            "border-left-width" => self.border_edges.left = parse_px(value),
            "border-radius" => {
                // 四角简写只取首值（原生圆角为单值模型；`50%` 这类百分比给 0）
                self.border_radius = value.split_whitespace().next().map(parse_px).unwrap_or(0.0);
            }
            "opacity" => self.opacity = value.trim().parse::<f32>().ok().map(|v| v.clamp(0.0, 1.0)),
            "color" => self.color = parse_color(value),
            "font-size" => self.font_size = Some(parse_px(value)),
            "line-height" => self.line_height = Some(parse_px(value)),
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
                    "stretch" | "auto" => None,
                    _ => None,
                };
            }
            "font" => apply_font_shorthand(self, value),
            // A.4：以下属性是**结构性/交互类**声明——原生层没有对应能力
            // （无动画时间轴、无光标形状、无生成内容、无表单原生控件外观…），
            // 但属性名已登记。计入生效率口径：规则不是写错了，而是本框架不消费。
            // 若后续引入对应能力，从这里搬到上面的真实映射即可。
            "cursor" | "user-select" | "transition" | "animation" | "filter"
            | "outline" | "outline-offset" | "outline-color" | "outline-style" | "outline-width"
            | "word-break" | "content" | "border-collapse" | "font-variant-numeric"
            | "color-scheme" | "background-clip" | "-webkit-background-clip" | "background-size"
            | "-webkit-appearance" | "-moz-appearance" | "appearance"
            | "text-decoration" | "text-underline-offset" | "letter-spacing"
            | "-webkit-app-region" | "visibility" | "resize" | "accent-color" | "vertical-align"
            | "-webkit-text-fill-color" => {}
            _ => return false,
        }
        true
    }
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

/// CSS 1-4 值简写 → [top, right, bottom, left]（inset 用）
fn parse_dim4(value: &str) -> [Dim; 4] {
    let xs: Vec<Dim> = value.split_whitespace().map(parse_dim).collect();
    match xs.len() {
        1 => [xs[0]; 4],
        2 => [xs[0], xs[1], xs[0], xs[1]],
        3 => [xs[0], xs[1], xs[2], xs[1]],
        4 => [xs[0], xs[1], xs[2], xs[3]],
        _ => [Dim::Auto; 4],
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
fn split_grid_tokens(value: &str) -> Vec<&str> {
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

/// CSS `transform` → 平移分量 `[x, y]`。只取 translate 系列：`scale`/`rotate`/
/// `skew`/`matrix` 无几何模型，一律忽略（出现时不影响平移分量的解析）。
/// `translate(10px)` 单参 = 只有 x（CSS 语义），`translate3d(x,y,z)` 取前两参。
pub fn parse_transform_translate(value: &str) -> [Dim; 2] {
    let mut out = [Dim::Px(0.0), Dim::Px(0.0)];
    let mut rest = value.trim();
    while let Some(open) = rest.find('(') {
        let name = rest[..open].trim().to_ascii_lowercase();
        let Some(close) = rest[open..].find(')').map(|i| open + i) else {
            break;
        };
        let args: Vec<&str> = rest[open + 1..close].split(',').map(str::trim).collect();
        let first = args.first().copied().filter(|a| !a.is_empty());
        let second = args.get(1).copied().filter(|a| !a.is_empty());
        match name.as_str() {
            "translate" => {
                if let Some(a) = first {
                    out[0] = parse_dim(a);
                }
                if let Some(a) = second {
                    out[1] = parse_dim(a);
                }
            }
            "translatex" => {
                if let Some(a) = first {
                    out[0] = parse_dim(a);
                }
            }
            "translatey" => {
                if let Some(a) = first {
                    out[1] = parse_dim(a);
                }
            }
            "translate3d" => {
                if let Some(a) = first {
                    out[0] = parse_dim(a);
                }
                if let Some(a) = second {
                    out[1] = parse_dim(a);
                }
            }
            _ => {}
        }
        rest = &rest[close + 1..];
    }
    out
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
                s.flex_basis = Some(Dim::Px(0.0));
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
                // `flex: 1 0` 的省略 basis = 0%
                None if toks[1].parse::<f32>().is_ok() => Some(Dim::Px(0.0)),
                None => Some(Dim::Auto),
            };
        }
    }
}

/// CSS `border` / `border-<edge>` 简写：`[width] [style] [color]`（任意顺序）。
/// 颜色可能是 `rgba(...)`（内部含逗号/空格），先摘出颜色再扫长度，避免把
/// `rgba(0, 0, 0, .3)` 的分量误当 px 值。`none` / `0` 归零（不保留旧边宽）。
fn apply_border_shorthand(s: &mut Style, value: &str, edge: Option<usize>) {
    let (color, rest) = split_color(value);
    let mut width: Option<f32> = None;
    for tok in rest.split_whitespace() {
        let t = tok.trim();
        if t.eq_ignore_ascii_case("none") {
            width = Some(0.0);
        } else if t.ends_with("px") || t == "0" || t.parse::<f32>().is_ok() {
            width = Some(parse_px(t));
        }
    }
    if let Some(w) = width {
        match edge {
            None => {
                s.border_width = w;
                s.border_edges = Insets::all(w);
            }
            Some(0) => s.border_edges.top = w,
            Some(1) => s.border_edges.right = w,
            Some(2) => s.border_edges.bottom = w,
            Some(_) => s.border_edges.left = w,
        }
    }
    if let Some(c) = color {
        s.border_color = Some(c);
    }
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

/// 从声明值里摘出颜色（`#hex` / `rgb()` / `rgba()` / `transparent`），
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
    fn css_wide_inherit_leaves_the_property_undeclared() {
        let mut s = Style::default();
        assert!(s.apply("font-size", "inherit"), "属性名仍须计入生效率口径");
        assert_eq!(s.font_size, None, "inherit 不得写成 Some(0)");
        assert!(s.apply("line-height", "inherit"));
        assert_eq!(s.line_height, None);
        assert!(s.apply("font-size", "14px"));
        assert_eq!(s.font_size, Some(14.0), "正常值不受守卫影响");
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
        s.resolve_em(13.0);
        assert_eq!(s.width, Some(Dim::Px(16.0)));
        assert_eq!(s.height, Some(Dim::Px(16.0)));
        assert_eq!(s.pending_em.len(), 0, "定值后账本必须清空");
    }

    #[test]
    fn em_on_font_size_uses_the_parent_size_and_later_declaration_wins() {
        let mut s = Style::default();
        s.apply("font-size", "1.5em");
        s.resolve_em(13.0);
        assert_eq!(s.font_size, Some(19.5), "em 字号以父级 13 为基准");
        // 同键后写覆盖前写：`.5em` 之后又声明 `10px`，px 必须赢
        let mut t = Style::default();
        t.apply("padding", "0.5em");
        t.apply("font-size", "20px");
        t.resolve_em(13.0);
        assert_eq!(t.padding.top, 10.0);
        t.apply("padding", "10px");
        t.resolve_em(13.0);
        assert_eq!(t.padding.top, 10.0, "已定值的属性不得被旧 em 账覆写");
        // 多值简写只换算 em token，其它 token 原样
        let mut u = Style::default();
        u.apply("margin", "0 8px 0 1em");
        u.apply("font-size", "14px");
        u.resolve_em(13.0);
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
        assert_eq!(s.align_self, None, "stretch = 撤销自对齐");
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
        s.apply("animation", "spin 1s linear");
        s.apply("cursor", "pointer");
        assert_eq!(s, Style::default());
    }

    #[test]
    fn transform_translate_parses_naive_shapes() {
        // naive 实测出现的三种形态：浮层居中、单轴位移、比例位移
        let mut s = Style::default();
        s.apply("transform", "translateX(-50%) translateY(-50%)");
        assert_eq!(
            s.transform_translate,
            Some([Dim::Percent(-0.5), Dim::Percent(-0.5)])
        );
        s.apply("transform", "translateY(-3px)");
        assert_eq!(s.transform_translate, Some([Dim::Px(0.0), Dim::Px(-3.0)]));
        // scale/rotate 无几何模型：忽略，但不得妨碍同一串里的平移
        s.apply("transform", "scale(1) translateX(-50%) rotate(90deg)");
        assert_eq!(s.transform_translate, Some([Dim::Percent(-0.5), Dim::Px(0.0)]));
        // 纯缩放/旋转 → 平移归零（transform 是整条替换，不是累加）
        s.apply("transform", "scale(0.75)");
        assert_eq!(s.transform_translate, Some([Dim::Px(0.0), Dim::Px(0.0)]));
        // DPI：Px 平移随 scale 放大，百分比不动
        s.apply("transform", "translate(10px, -50%)");
        s.scale_all(2.0);
        assert_eq!(s.transform_translate, Some([Dim::Px(20.0), Dim::Percent(-0.5)]));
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
        assert_eq!(s.position, Some(PositionKind::Absolute), "fixed 视作绝对定位");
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
        assert_eq!((s.flex_grow, s.flex_shrink, s.flex_basis), (Some(1.0), Some(1.0), Some(Dim::Px(0.0))));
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

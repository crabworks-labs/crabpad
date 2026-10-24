//! Taffy 0.14 布局集成：控件树 → taffy 节点 → compute_layout → 绝对 rects。
//!
//! 约定：taffy layout 的 location 是相对父 content box（含 padding 后）；
//! 本模块 DFS 累加得到绝对像素 rects（相对根 viewport），供 paint/事件回流用。

use std::collections::HashMap;
use cosmic_text::{Buffer, FontSystem, Metrics, Shaping};
use taffy::prelude::*;
use taffy::{AvailableSpace, TaffyTree};

use crate::vline::style::{
    self, ContentAlign, DisplayKind, FlexDir, FlexWrapKind, ItemsAlign, OverflowKind,
    PositionKind, Style,
};
use crate::vline::tree::{Kind, Tree};

/// 像素矩形（绝对坐标，相对根 viewport 左上角）
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AbsRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl AbsRect {
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

/// 滚动容器的可视/内容高度（M3.4 滚轮路由用）
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollRange {
    /// 裁剪盒高度（rect 高 − padding）
    pub client_h: f32,
    /// 内容高度（首个内容顶 → 最远子底）
    pub content_h: f32,
}

/// 布局结果（存活节点 id → 绝对 rects）
#[derive(Clone)]
pub struct VLayout {
    pub rects: HashMap<u32, AbsRect>,
    /// 根 viewport 尺寸（离屏/窗口）
    pub viewport: (f32, f32),
}

impl VLayout {
    /// 从控件树构建布局（用内部裸 FontSystem 测量——**仅供无字体依赖的单测**）。
    /// 生产路径必须用 `build_with_font` 传绘制同源字体，否则测量与绘制字形不一致。
    pub fn build(tree: &Tree, viewport_w: f32, viewport_h: f32) -> Option<Self> {
        Self::build_with_font(tree, viewport_w, viewport_h, None)
    }

    /// 从控件树构建布局，measure 用调用方提供的 FontSystem（**与绘制同源**）。
    /// 返回 None = 树没有根或 taffy 计算失败（极少——通常 Stretch 不会报错）。
    pub fn build_with_font(
        tree: &Tree,
        viewport_w: f32,
        viewport_h: f32,
        measure_font: Option<&mut FontSystem>,
    ) -> Option<Self> {
        let root = tree.root?;

        // 1. 创建全部 taffy 节点（递归 dfs，map id → NodeId）
        let mut taffy = TaffyTree::<u32>::new();
        let mut tmap: HashMap<u32, NodeId> = HashMap::new();
        create_nodes(&mut taffy, tree, root, &mut tmap)?;

        // 2. 设置父子关系（必须先有所有节点）
        set_children(&mut taffy, tree, root, &tmap)?;

        // 3. 计算布局
        //
        // 血训（R1-F）：测量用的 FontSystem **必须与绘制同源**。原先此处裸建
        // `FontSystem::new()`（未装 bundled 字体），度量走系统回退字形的 advance，
        // 与 Paint 阶段（已装 bundled 字体）算出的宽度不一致 → taffy 给文本节点的
        // 可用宽偏窄（实测 title='CrabPad' 得 51px 而实需 ~58px）→ cosmo 折成两行
        // （出图实证：标题显示成 "CrabPa" + "d"）。用调用方传入的同一个 FontSystem
        // 后，测量与绘制共用字形，宽高一致。
        let mut owned_font;
        let mut font_ref: &mut FontSystem = match measure_font {
            Some(f) => f,
            None => {
                owned_font = FontSystem::new();
                &mut owned_font
            }
        };
        // 3. 计算布局
        let t_root = tmap[&root];
        taffy.compute_layout_with_measure(
            t_root,
            Size {
                width: AvailableSpace::Definite(viewport_w),
                height: AvailableSpace::Definite(viewport_h),
            },
            |input, _, context, tstyle| {
                taffy::compute_leaf_layout(input, tstyle, |_, _| 0.0, |known, available| {
                    let Some(id) = context.as_deref().copied() else { return Size::ZERO };
                    let Some(node) = tree.get(id) else { return Size::ZERO };
                    // M3.2：select 按**最长选项**量宽（浏览器同观感——宽度不随
                    // 选中项变化），绘制文本仍是选中项标签（node.text）。
                    let measure_text = if node.tag == "select" {
                        node.prop("__selectMaxLabel").filter(|s| !s.is_empty()).unwrap_or(&node.text)
                    } else {
                        &node.text
                    };
                    let size = node.style.font_size.unwrap_or(13.0).max(1.0);
                    let line = node.style.line_height.unwrap_or(size * 1.4).max(size);
                    if measure_text.is_empty() {
                        // 替换元素的内禀内容高度：浏览器给 `<input>` 一个行高，
                        // `<textarea>` 一个 `rows` 行高。引擎此前一律返回 0 ⇒ 盒高
                        // 只剩 padding+border（会议设置那批裸 input 实测 12 逻辑 px），
                        // paint_input 的内容盒被算成 0 而早退，值与 caret 都画不出来。
                        // 值文本不进 `node.text`（那是 select 标签通道），所以量高**
                        // 与值无关**——一律给行高，宽度仍交给 flex（0）。
                        let rows = if node.tag == "textarea" {
                            node.prop("rows")
                                .and_then(|r| r.parse::<usize>().ok())
                                .unwrap_or(2)
                                .clamp(1, 64) as f32
                        } else {
                            0.0
                        };
                        let replacement = if node.tag == "input" {
                            Some(line)
                        } else if node.tag == "textarea" {
                            Some(line * rows)
                        } else {
                            None
                        };
                        return match replacement {
                            Some(h) => Size { width: 0.0, height: h },
                            None => Size::ZERO,
                        };
                    }
                    let width = known.width.or_else(|| match available.width {
                        AvailableSpace::Definite(w) => Some(w),
                        _ => None,
                    });
                    let mut buffer = Buffer::new(&mut font_ref, Metrics::new(size, line));
                    buffer.set_size(width.filter(|w| *w > 0.0), None);
                    // 测量与绘制**同一套 Attrs**（含 font-family）：paint 用族列表，
                    // 这里若只给 weight，两者量出的宽度不同（实测 'Cascadia Mono'
                    // 量宽 171 / 绘制 195）→ rect 宽刚好、绘制却按 rect 折行，
                    // 尾巴那一行又被单行高裁掉 = 下拉/菜单标签被截。
                    buffer.set_text(
                        measure_text,
                        &crate::vline::paint::attrs_of(node.style.bold, node.style.font_family.as_deref().unwrap_or(&[])),
                        Shaping::Advanced,
                        None,
                    );
                    buffer.shape_until_scroll(&mut font_ref, false);
                    let (mut max_width, mut rows) = (0.0_f32, 0usize);
                    for run in buffer.layout_runs() { max_width = max_width.max(run.line_w); rows += 1; }
                    // select 的 ▾ 画在 padding 之内（paint.rs 同源），这里把箭头宽度
                    // 预留进量宽，否则最长选项标签会顶到箭头底下。
                    let arrow = if node.tag == "select" { size * 0.9 } else { 0.0 };
                    Size { width: max_width.ceil() + 1.0 + arrow, height: rows.max(1) as f32 * line }
                })
            },
        ).ok()?;

        // 4. 收集绝对 rects（DFS，父绝对 + 父 padding + taffy location）
        let mut rects = HashMap::new();
        collect_rects(&taffy, tree, root, t_root, &tmap, 0.0, 0.0, &mut rects);

        Some(VLayout {
            rects,
            viewport: (viewport_w, viewport_h),
        })
    }

    /// 按「最深 + 子优先（绘制顺序反向）」命中测试。
    /// 只返回 clickable 节点，无命中则 None。
    pub fn hit_test(&self, tree: &Tree, x: f32, y: f32) -> Option<u32> {
        enum Hit { Target(u32), Blocked, Miss }
        // M3.4：命中必须尊重 overflow 裁剪盒——滚动后移出容器可视区的子项
        // rect 仍在地图里（可能落到标题栏/弹窗头部下方），不做裁剪会点中
        // 看不见的控件。裁剪口径与 paint 同一实现（child_clip_rect）。
        fn dfs(
            tree: &Tree,
            rects: &HashMap<u32, AbsRect>,
            id: u32,
            x: f32,
            y: f32,
            clip: Option<[f32; 4]>,
        ) -> Hit {
            let Some(node) = tree.get(id) else { return Hit::Miss };
            if !shown(tree, id) { return Hit::Miss; }
            let Some(rect) = rects.get(&id).copied() else { return Hit::Miss };
            if !rect.contains(x, y) { return Hit::Miss; }
            if let Some(c) = clip {
                if !(x >= c[0] && x < c[0] + c[2] && y >= c[1] && y < c[1] + c[3]) {
                    return Hit::Miss;
                }
            }
            if node.prop("disabled") == Some("true") { return Hit::Blocked; }
            let child_clip = crate::vline::paint::child_clip_rect(node, rect, clip);
            for &child in node.children.iter().rev() {
                match dfs(tree, rects, child, x, y, child_clip) {
                    Hit::Miss => {},
                    hit => return hit,
                }
            }
            if node.clickable { return Hit::Target(id); }
            if node.prop("role") == Some("dialog") { return Hit::Blocked; }
            Hit::Miss
        }
        let root = tree.root?;
        // 热修 §3：浮层（正 z-index / fixed）**先于**常规流命中——与 paint 的
        // 提升层同口径，否则菜单画在最前、点下去却命中被盖住的模态层。
        for id in raised_topmost(tree) {
            match dfs(tree, &self.rects, id, x, y, None) {
                Hit::Miss => {}
                Hit::Blocked => return None,
                Hit::Target(hit) => return Some(hit),
            }
        }
        match dfs(tree, &self.rects, root, x, y, None) {
            Hit::Target(id) => Some(id),
            Hit::Blocked | Hit::Miss => None,
        }
    }

    /// M3.1：**最深命中节点**（不要求 clickable）。表单控件与 `:hover` 用：
    /// `hit_test` 只返回可点击节点，input/select/textarea 不是 clickable，
    /// 浅层命中拿不到它们。disabled 不阻断——`:hover` 与 `:disabled` 可以
    /// 同时成立，由 CSS `:not(:disabled)` 决定样式。
    pub fn hit_test_deep(&self, tree: &Tree, x: f32, y: f32) -> Option<u32> {
        fn dfs(
            tree: &Tree,
            rects: &HashMap<u32, AbsRect>,
            id: u32,
            x: f32,
            y: f32,
            clip: Option<[f32; 4]>,
        ) -> Option<u32> {
            let node = tree.get(id)?;
            if !shown(tree, id) { return None; }
            let rect = rects.get(&id).copied()?;
            if !rect.contains(x, y) { return None; }
            if let Some(c) = clip {
                if !(x >= c[0] && x < c[0] + c[2] && y >= c[1] && y < c[1] + c[3]) {
                    return None;
                }
            }
            let child_clip = crate::vline::paint::child_clip_rect(node, rect, clip);
            for &child in node.children.iter().rev() {
                if let Some(hit) = dfs(tree, rects, child, x, y, child_clip) {
                    return Some(hit);
                }
            }
            Some(id)
        }
        for id in raised_topmost(tree) {
            if let Some(hit) = dfs(tree, &self.rects, id, x, y, None) {
                return Some(hit);
            }
        }
        dfs(tree, &self.rects, tree.root?, x, y, None)
    }

    /// 节点数（诊断摘要）
    pub fn len(&self) -> usize {
        self.rects.len()
    }

    /// 首个可点击节点的矩形（冒烟断言用）
    pub fn first_clickable_rect(&self, tree: &Tree) -> Option<AbsRect> {
        let id = tree.first_clickable()?;
        self.rects.get(&id).copied()
    }

    /// M3.4：把 `overflow-y: auto/scroll` 容器的滚动偏移应用到 rects。
    ///
    /// taffy 只按 CSS 语义限制容器自身尺寸，不产生滚动内容坐标——滚动是绘制/命中
    /// 阶段的事：这里把**容器全体后代**按偏移上移（容器盒本身不动），偏移逐帧
    /// 钳在 `[0, content_h − client_h]`。命中与绘制消费同一份 rects，天然一致；
    /// 裁剪仍由 paint 的 padding-box scissor 完成。
    ///
    /// 返回每个滚动容器的 `ScrollRange`（滚轮路由判「是否有可滚内容」）。
    /// `offsets` 里已不存在的节点会被清理（前端重渲染后节点 id 换代）。
    ///
    /// 契约：**同一 layout 只调一次**（offset 表可跨帧保留，rects 每帧重建；
    /// 重复调用会把偏移叠加两次）。
    pub fn apply_scroll(
        &mut self,
        tree: &Tree,
        offsets: &mut HashMap<u32, f32>,
    ) -> HashMap<u32, ScrollRange> {
        let mut ranges = HashMap::new();
        if let Some(root) = tree.root {
            // 先 take 出来避免递归里同时借 self.rects 与 &mut self
            let mut rects = std::mem::take(&mut self.rects);
            apply_scroll_node(tree, &mut rects, root, 0.0, offsets, &mut ranges);
            self.rects = rects;
        }
        offsets.retain(|id, _| ranges.contains_key(id));
        ranges
    }
}

fn scrolls_y(node: &crate::vline::tree::Node) -> bool {
    matches!(
        node.style.overflow_y,
        Some(OverflowKind::Scroll | OverflowKind::Auto)
    )
}

/// 容器自身只吃祖先偏移；自己的偏移只作用于后代（滚内容不滚盒子）。
fn apply_scroll_node(
    tree: &Tree,
    rects: &mut HashMap<u32, AbsRect>,
    id: u32,
    inherited: f32,
    offsets: &mut HashMap<u32, f32>,
    ranges: &mut HashMap<u32, ScrollRange>,
) {
    let Some(node) = tree.get(id) else { return };
    let Some(raw) = rects.get(&id).copied() else { return };
    let mut child_shift = inherited;
    if scrolls_y(node) {
        let pad = node.style.padding;
        let client_h = (raw.h - pad.top - pad.bottom).max(0.0);
        let top = raw.y + pad.top;
        // 子 rect 此刻是未滚动的布局坐标（apply 只对当帧新建的 layout 调一次）。
        let bottom = node
            .children
            .iter()
            .filter_map(|c| rects.get(c))
            .map(|r| r.y + r.h)
            .fold(top, f32::max);
        let content_h = (bottom - top).max(0.0);
        let max = (content_h - client_h).max(0.0);
        let off = offsets.entry(id).or_insert(0.0);
        if !off.is_finite() {
            *off = 0.0;
        }
        *off = off.clamp(0.0, max);
        child_shift = inherited + *off;
        ranges.insert(id, ScrollRange { client_h, content_h });
    }
    if inherited != 0.0 {
        if let Some(r) = rects.get_mut(&id) {
            r.y -= inherited;
        }
    }
    for &c in &node.children {
        apply_scroll_node(tree, rects, c, child_shift, offsets, ranges);
    }
}

// ── 内部辅助 ──

/// `display:none` 子树整体不建 taffy 节点（CSS 语义：不生成盒子、不占位、
/// 不可命中——taffy 的 Display::None 虽能算零尺寸，但隐藏子树的 rect 仍会进
/// 映射表，绘制/事件靠零尺寸兜底太脆；这里直接不建，从源头过滤）。
fn shown(tree: &Tree, id: u32) -> bool {
    tree.get(id)
        .is_some_and(|n| !matches!(n.style.display, Some(DisplayKind::None)))
}

/// 浮层清单（**最上层在前**）：正 z-index / fixed 定位的子树。
///
/// 判据直接取 `paint::stacks_above` ——绘制与命中必须同一份口径，
/// 两处各写一遍迟早分叉（热修 §3 的「菜单画在最前、点下去命中模态层」即分叉后果）。
fn raised_topmost(tree: &Tree) -> Vec<u32> {
    fn collect(
        tree: &Tree,
        id: u32,
        found: &mut Vec<(i32, usize, u32)>,
        seq: &mut usize,
    ) {
        let Some(node) = tree.get(id) else { return };
        for &c in &node.children {
            *seq += 1;
            let Some(child) = tree.get(c) else { continue };
            if crate::vline::paint::stacks_above(child) {
                found.push((child.style.z_index.unwrap_or(0), *seq, c));
            }
            collect(tree, c, found, seq);
        }
    }
    fn is_ancestor(tree: &Tree, anc: u32, id: u32) -> bool {
        let mut cur = id;
        while let Some(node) = tree.get(cur) {
            match node.parent {
                Some(p) if p == anc => return true,
                Some(p) => cur = p,
                None => return false,
            }
        }
        false
    }
    let mut found = Vec::new();
    let mut seq = 0usize;
    if let Some(root) = tree.root {
        collect(tree, root, &mut found, &mut seq);
    }
    found.sort_by(|a, b| {
        // 堆叠上下文语义：祖先永远画在自己的后代之下（paint 浮层内按 DFS 序，
        // 后代后画 = 在上）。命中也必须先后代、后祖先，否则指针走进祖先的
        // 衬边（padding/border）与后代矩形的重叠区时，祖先凭更高的 z-index
        // 先命中、返回容器自身——`.has-sub:hover` 链断，子菜单闪没
        // （#67：真机三级菜单选不中的根因）。
        if is_ancestor(tree, a.2, b.2) {
            return std::cmp::Ordering::Greater;
        }
        if is_ancestor(tree, b.2, a.2) {
            return std::cmp::Ordering::Less;
        }
        (b.0, b.1).cmp(&(a.0, a.1))
    });
    found.into_iter().map(|(_, _, id)| id).collect()
}

fn create_nodes(
    taffy: &mut TaffyTree<u32>,
    tree: &Tree,
    id: u32,
    map: &mut HashMap<u32, NodeId>,
) -> Option<NodeId> {
    if !shown(tree, id) {
        return None;
    }
    let node = tree.get(id)?;
    // 注释节点不是盒子：v-if 关闭分支留下的是注释锚点，若参与布局会各吃一份
    // flex gap（SIF 面板曾因此多出 56px 空白）。
    if node.kind == Kind::Comment {
        return None;
    }
    let style = to_taffy_style(&node.tag, &node.style);
    let tid = taffy.new_leaf_with_context(style, id).ok()?;
    map.insert(id, tid);
    // M3.2：select 的 option 子节点是**数据**不是盒子——不建布局节点，
    // 否则所有选项文字会被当成子元素拼成一行（视觉缺陷根因）。
    if node.tag == "select" {
        return Some(tid);
    }
    for &c in &node.children {
        create_nodes(taffy, tree, c, map);
    }
    Some(tid)
}

fn set_children(
    taffy: &mut TaffyTree<u32>,
    tree: &Tree,
    id: u32,
    map: &HashMap<u32, NodeId>,
) -> Option<()> {
    let node = tree.get(id)?;
    let tid = *map.get(&id)?;
    if !node.children.is_empty() {
        let cids: Vec<NodeId> = node
            .children
            .iter()
            .filter_map(|c| map.get(c).copied())
            .collect();
        taffy.set_children(tid, &cids).ok()?;
    }
    for &c in &node.children {
        if map.contains_key(&c) {
            set_children(taffy, tree, c, map)?;
        }
    }
    Some(())
}

fn collect_rects(
    taffy: &TaffyTree<u32>,
    tree: &Tree,
    id: u32,
    tid: NodeId,
    map: &HashMap<u32, NodeId>,
    parent_abs_x: f32,
    parent_abs_y: f32,
    rects: &mut HashMap<u32, AbsRect>,
) {
    if !shown(tree, id) {
        return;
    }
    let Ok(lay) = taffy.layout(tid) else { return };
    let abs_x = parent_abs_x + lay.location.x;
    let abs_y = parent_abs_y + lay.location.y;
    rects.insert(
        id,
        AbsRect {
            x: abs_x,
            y: abs_y,
            w: lay.size.width,
            h: lay.size.height,
        },
    );
    let Some(node) = tree.get(id) else { return };
    // taffy location 已相对父 padding-box 原点，子坐标不再叠加 padding
    let child_ox = abs_x;
    let child_oy = abs_y;
    for &child in &node.children {
        if let Some(&ctid) = map.get(&child) {
            collect_rects(taffy, tree, child, ctid, map, child_ox, child_oy, rects);
        }
    }
}

/// 缺省 `display`（A3.2）：CSS UA 语义——块级标签默认 Block，其余按 Flex 近似。
///
/// 为什么按标签而不是一刀切：taffy 无 inline/table 布局，而旧实现全树缺省 Flex
/// 才勉强拼出横排。若把 `div` 也继续当 Flex 行容器，`find-panel` / `submenu`
/// 这类「块级盒子内纵排」的规则在 CSS 层切主从（A.4）后会整片错位；反之把
/// `span`/`button`/`tr` 当 Block 又会让内联内容与表格行塌成纵列。故取
/// 「块级标签 → Block，inline/表格行/自定义控件 → Flex」。
///
/// 逃生门：`CRABPAD_CSS_DISPLAY_DEFAULT=flex` 回退全树 Flex（A3.2 前的历史行为，
/// 供逐帧二分）。
fn default_display(tag: &str) -> DisplayKind {
    use std::sync::OnceLock;
    static LEGACY_FLEX: OnceLock<bool> = OnceLock::new();
    let legacy = *LEGACY_FLEX.get_or_init(|| {
        std::env::var("CRABPAD_CSS_DISPLAY_DEFAULT")
            .map(|v| v.eq_ignore_ascii_case("flex"))
            .unwrap_or(false)
    });
    if legacy {
        return DisplayKind::Flex;
    }
    ua_display(tag)
}

/// 标签级 UA 缺省（与浏览器 UA 样式表的 block/inline 分界对齐）。
/// 未列出的标签（自定义控件 ROOT/OVL/panel…、inline 元素、`tr`/`td`/`th`）
/// 一律 Flex——既是旧行为的延续，也是无 inline 布局下横排内容的近似。
fn ua_display(tag: &str) -> DisplayKind {
    const BLOCK_TAGS: &[&str] = &[
        "html", "body", "div", "p", "h1", "h2", "h3", "h4", "h5", "h6", "ul", "ol", "li", "dl",
        "dt", "dd", "blockquote", "pre", "hr", "form", "fieldset", "legend", "table", "thead",
        "tbody", "tfoot", "caption", "section", "article", "header", "footer", "nav", "main",
        "aside", "figure", "figcaption", "address", "details", "summary", "dialog",
    ];
    if BLOCK_TAGS.iter().any(|t| tag.eq_ignore_ascii_case(t)) {
        DisplayKind::Block
    } else {
        DisplayKind::Flex
    }
}

fn to_taffy_style(tag: &str, s: &Style) -> taffy::Style {
    use taffy::{
        AlignItems, Display, FlexDirection, FlexWrap, JustifyContent, LengthPercentage,
        LengthPercentageAuto, Overflow, Point, Position,
    };
    let display = match s.display.unwrap_or_else(|| default_display(tag)) {
        DisplayKind::Block => Display::Block,
        DisplayKind::Flex => Display::Flex,
        DisplayKind::Grid => Display::Grid,
        DisplayKind::None => Display::None,
    };
    let overflow = |o: Option<OverflowKind>| match o.unwrap_or(OverflowKind::Visible) {
        OverflowKind::Visible => Overflow::Visible,
        OverflowKind::Hidden => Overflow::Hidden,
        OverflowKind::Clip => Overflow::Clip,
        OverflowKind::Scroll | OverflowKind::Auto => Overflow::Scroll,
    };
    taffy::Style {
        display,
        position: match s.position.unwrap_or(PositionKind::Relative) {
            PositionKind::Relative => Position::Relative,
            PositionKind::Absolute => Position::Absolute,
        },
        inset: taffy::Rect {
            top: map_inset(s.inset[0]),
            right: map_inset(s.inset[1]),
            bottom: map_inset(s.inset[2]),
            left: map_inset(s.inset[3]),
        },
        overflow: Point {
            x: overflow(s.overflow_x),
            y: overflow(s.overflow_y),
        },
        flex_wrap: match s.flex_wrap.unwrap_or(FlexWrapKind::NoWrap) {
            FlexWrapKind::NoWrap => FlexWrap::NoWrap,
            FlexWrapKind::Wrap => FlexWrap::Wrap,
            FlexWrapKind::WrapReverse => FlexWrap::WrapReverse,
        },
        flex_direction: match s.flex_direction.unwrap_or(FlexDir::Row) {
            FlexDir::Row => FlexDirection::Row,
            FlexDir::Column => FlexDirection::Column,
        },
        justify_content: Some(match s.justify_content.unwrap_or(ContentAlign::FlexStart) {
            ContentAlign::FlexStart => JustifyContent::FLEX_START,
            ContentAlign::Center => JustifyContent::CENTER,
            ContentAlign::FlexEnd => JustifyContent::FLEX_END,
            ContentAlign::SpaceBetween => JustifyContent::SPACE_BETWEEN,
            ContentAlign::SpaceAround => JustifyContent::SPACE_AROUND,
        }),
        align_items: Some(match s.align_items.unwrap_or(ItemsAlign::Stretch) {
            ItemsAlign::Stretch => AlignItems::STRETCH,
            ItemsAlign::Center => AlignItems::CENTER,
            ItemsAlign::FlexStart => AlignItems::FLEX_START,
            ItemsAlign::FlexEnd => AlignItems::FLEX_END,
        }),
        align_self: s.align_self.map(|a| match a {
            ItemsAlign::Stretch => taffy::AlignSelf::STRETCH,
            ItemsAlign::Center => taffy::AlignSelf::CENTER,
            ItemsAlign::FlexStart => taffy::AlignSelf::FLEX_START,
            ItemsAlign::FlexEnd => taffy::AlignSelf::FLEX_END,
        }),
        gap: taffy::Size {
            // taffy gap: width=column, height=row
            width: LengthPercentage::length(s.gap[1]),
            height: LengthPercentage::length(s.gap[0]),
        },
        padding: taffy::Rect {
            left: LengthPercentage::length(s.padding.left),
            right: LengthPercentage::length(s.padding.right),
            top: LengthPercentage::length(s.padding.top),
            bottom: LengthPercentage::length(s.padding.bottom),
        },
        margin: taffy::Rect {
            left: LengthPercentageAuto::length(s.margin.left),
            right: LengthPercentageAuto::length(s.margin.right),
            top: LengthPercentageAuto::length(s.margin.top),
            bottom: LengthPercentageAuto::length(s.margin.bottom),
        },
        flex_grow: s.flex_grow.unwrap_or(0.0),
        flex_shrink: s.flex_shrink.unwrap_or(1.0),
        flex_basis: map_dim(s.flex_basis),
        border: taffy::Rect {
            left: LengthPercentage::length(s.border_width.max(s.border_edges.left)),
            right: LengthPercentage::length(s.border_width.max(s.border_edges.right)),
            top: LengthPercentage::length(s.border_width.max(s.border_edges.top)),
            bottom: LengthPercentage::length(s.border_width.max(s.border_edges.bottom)),
        },
        size: taffy::Size {
            width: map_dim(s.width),
            height: map_dim(s.height),
        },
        min_size: taffy::Size {
            width: map_minmax_dim(s.min_width),
            height: map_minmax_dim(s.min_height),
        },
        max_size: taffy::Size {
            width: map_minmax_dim(s.max_width),
            height: map_minmax_dim(s.max_height),
        },
        ..Default::default()
    }
}

fn map_dim(d: Option<style::Dim>) -> Dimension {
    match d.unwrap_or(style::Dim::Auto) {
        style::Dim::Px(v) => Dimension::length(v),
        style::Dim::Percent(p) => Dimension::percent(p),
        style::Dim::Auto => Dimension::auto(),
    }
}

fn map_minmax_dim(d: Option<style::Dim>) -> taffy::LengthPercentageAuto {
    match d.unwrap_or(style::Dim::Auto) {
        style::Dim::Px(v) => taffy::LengthPercentageAuto::length(v),
        style::Dim::Percent(p) => taffy::LengthPercentageAuto::percent(p),
        style::Dim::Auto => taffy::LengthPercentageAuto::auto(),
    }
}

fn map_inset(d: Option<style::Dim>) -> taffy::LengthPercentageAuto {
    match d.unwrap_or(style::Dim::Auto) {
        style::Dim::Px(v) => taffy::LengthPercentageAuto::length(v),
        style::Dim::Percent(p) => taffy::LengthPercentageAuto::percent(p),
        style::Dim::Auto => taffy::LengthPercentageAuto::auto(),
    }
}

// ── 单测 ──

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vline::tree::{parse_ops, Tree};

    /// 造一棵三节点树：panel(300×200) → label(text=hi) bottom-right
    fn sample_tree(w: f32, h: f32) -> Tree {
        let raw = &format!(
            "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fpanel\x1ei\x1f3\x1f2\x1f-\x1et\x1f3\x1fhi\
             \x1ey\x1f1\x1fwidth\x1f{w}px\x1ey\x1f1\x1fheight\x1f{h}px\x1ey\x1f2\x1fwidth\x1f200px\x1ey\x1f2\x1fheight\x1f100px"
        );
        let mut tree = Tree::new();
        tree.replay(&parse_ops(raw));
        tree
    }

    #[test]
    fn simple_layout_builds() {
        let tree = sample_tree(800.0, 600.0);
        let layout = VLayout::build(&tree, 800.0, 600.0).expect("layout");
        assert_eq!(layout.len(), 3, "三节点应有 3 个 rect");

        let root_rect = layout.rects.get(&1).unwrap();
        assert_eq!(root_rect.w, 800.0);
        assert_eq!(root_rect.h, 600.0);

        let panel_rect = layout.rects.get(&2).unwrap();
        assert_eq!(panel_rect.w, 200.0);
        assert_eq!(panel_rect.h, 100.0);
        // panel 在 root 左上角（flex-start 默认）
        assert!(panel_rect.x >= 0.0);
        assert!(panel_rect.y >= 0.0);
    }

    #[test]
    fn bare_input_and_textarea_keep_intrinsic_line_height() {
        // 会议设置那批裸 `<input>`：CSS 只给了 padding/border，没有 height。
        // 浏览器语义 = 内容高至少一行行高；引擎此前返回 0 ⇒ 盒高只剩
        // padding(5+5) + border(1+1) = 12px，paint_input 的内容盒为 0 而早退，
        // 值文本与 caret 一个像素都画不出来（真机实测现场）。
        let raw = [
            "c\x1f1\x1fROOT",
            "y\x1f1\x1fwidth\x1f600px",
            "y\x1f1\x1fheight\x1f400px",
            // 缺省 align-items:stretch 会把 auto 高的子项拉满容器——实测锚点
            // 必须是「不被拉伸时的自然高」，与 `.ms-row{align-items:center}` 同形。
            "y\x1f1\x1falign-items\x1fflex-start",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1finput",
            "y\x1f2\x1fpadding\x1f5px 8px",
            "y\x1f2\x1fborder\x1f1px solid #e8e8ed",
            "y\x1f2\x1ffont-size\x1f13px",
            "i\x1f3\x1f1\x1f-",
            "c\x1f3\x1ftextarea",
            "p\x1f3\x1frows\x1f3",
            "y\x1f3\x1fpadding\x1f4px 8px",
            "y\x1f3\x1fborder\x1f1px solid #e8e8ed",
            "y\x1f3\x1ffont-size\x1f13px",
        ]
        .join("\x1e");
        let mut tree = Tree::new();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 600.0, 400.0).expect("layout");

        let input = layout.rects.get(&2).expect("input rect");
        let input_content_h = input.h - 10.0 - 2.0;
        assert!(
            input_content_h >= 13.0,
            "input 应有一行行高的内禀内容高，实测 content_h={input_content_h}（盒高 {}）",
            input.h
        );

        let textarea = layout.rects.get(&3).expect("textarea rect");
        let ta_content_h = textarea.h - 8.0 - 2.0;
        assert!(
            ta_content_h >= input_content_h * 2.9,
            "textarea rows=3 应有三行内容高，实测 content_h={ta_content_h}"
        );
    }

    #[test]
    fn hit_test_finds_clickable() {
        let raw = [
            "c\x1f1\x1fROOT",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1fbutton",
            "p\x1f2\x1fonClick\x1f-",
            "y\x1f2\x1fwidth\x1f100px",
            "y\x1f2\x1fheight\x1f50px",
            "y\x1f2\x1fbackground\x1f#3b82f6",
        ]
        .join("\x1e");
        let mut tree = Tree::new();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 800.0, 600.0).expect("layout");

        // 按钮应在某位置，点其内部 → 命中
        let btn = tree.first_clickable().expect("clickable");
        let rect = layout.rects.get(&btn).expect("btn rect");
        assert!(rect.w > 0.0 && rect.h > 0.0);

        let mid = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
        assert_eq!(layout.hit_test(&tree, mid.0, mid.1), Some(btn));

        // 点击在按钮外 → 不命中
        if rect.x > 10.0 && rect.y > 10.0 {
            assert_eq!(layout.hit_test(&tree, rect.x - 5.0, rect.y - 5.0), None);
        }
    }

    #[test]
    fn raised_float_wins_hit_test_over_document_order() {
        // 热修 §3：绘制把正 z-index 子树**摘出父级压到全帧最后**，命中必须同口径——
        // 否则「看得见却点不到」（真机取证：菜单画在模态层顶上，点下去命中的是背后带）。
        // 造序刻意让浮层**文档序在后**：背景板先声明、浮层后声明，重叠处若按文档序
        // 递归会先撞上背景板，唯有提升层清单能给出浮层。
        let raw = [
            "c\x1f1\x1fROOT",
            "y\x1f1\x1fwidth\x1f400px",
            "y\x1f1\x1fheight\x1f300px",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1fpanel",
            "p\x1f2\x1fonClick\x1f-",
            "y\x1f2\x1fposition\x1fabsolute",
            "y\x1f2\x1ftop\x1f0px",
            "y\x1f2\x1fleft\x1f0px",
            "y\x1f2\x1fwidth\x1f400px",
            "y\x1f2\x1fheight\x1f300px",
            "y\x1f2\x1fbackground\x1f#00ff00",
            "i\x1f3\x1f1\x1f-",
            "c\x1f3\x1fpanel",
            "p\x1f3\x1fonClick\x1f-",
            "y\x1f3\x1fposition\x1fabsolute",
            "y\x1f3\x1ftop\x1f40px",
            "y\x1f3\x1fleft\x1f40px",
            "y\x1f3\x1fwidth\x1f100px",
            "y\x1f3\x1fheight\x1f60px",
            "y\x1f3\x1fz-index\x1f60",
            "y\x1f3\x1fbackground\x1f#ff0000",
        ]
        .join("\x1e");
        let mut tree = Tree::new();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 400.0, 300.0).expect("layout");
        let float = *layout.rects.get(&3).expect("浮层 rect");
        let (x, y) = (float.x + float.w / 2.0, float.y + float.h / 2.0);
        assert_eq!(layout.hit_test(&tree, x, y), Some(3), "重叠处须命中浮层（与绘制同层序）");
        assert_eq!(layout.hit_test_deep(&tree, x, y), Some(3), "深命中同口径");
        // 浮层之外只落在背景板上 → 仍命中背景板（提升层不得吞掉全屏点击）
        assert_eq!(layout.hit_test(&tree, float.x + float.w + 40.0, y), Some(2));
        // 判据口径同源：负 z-index 不算浮层
        assert!(crate::vline::paint::stacks_above(
            tree.get(3).expect("node 3")
        ));
        assert!(!crate::vline::paint::stacks_above(
            tree.get(2).expect("node 2")
        ));
    }

    #[test]
    fn non_clickable_node_not_hit() {
        let raw = "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fpanel\x1ey\x1f2\x1fwidth\x1f800px\x1ey\x1f2\x1fheight\x1f600px";
        let mut tree = Tree::new();
        tree.replay(&parse_ops(raw));
        let layout = VLayout::build(&tree, 800.0, 600.0).expect("layout");
        assert_eq!(layout.hit_test(&tree, 400.0, 300.0), None,
            "无 onClick 的节点不得命中");
    }

    #[test]
    fn deep_hit_test_reaches_non_clickable_controls() {
        let raw = [
            "c\x1f1\x1fROOT",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1fdiv",
            "y\x1f2\x1fwidth\x1f400px",
            "y\x1f2\x1fheight\x1f200px",
            "i\x1f3\x1f2\x1f-",
            "c\x1f3\x1finput",
            "y\x1f3\x1fwidth\x1f120px",
            "y\x1f3\x1fheight\x1f30px",
        ]
        .join("\x1e");
        let mut tree = Tree::new();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 800.0, 600.0).expect("layout");
        let rect = *layout.rects.get(&3).expect("input rect");
        let (x, y) = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
        assert_eq!(layout.hit_test(&tree, x, y), None, "input 无 onClick 不参与浅命中");
        assert_eq!(layout.hit_test_deep(&tree, x, y), Some(3), "深命中应落到 input");
        // 容器内但控件外 → 深命中容器（便于 :hover 祖先链成立）
        assert_eq!(
            layout.hit_test_deep(&tree, rect.x + rect.w + 10.0, rect.y + 10.0),
            Some(2)
        );
    }

    /// M3.2：select 只画选中标签——option 子节点不进布局（此前所有选项文字
    /// 被当子元素横向拼成一行）；标签在解析期由 `__selectedLabel` 落到 text。
    #[test]
    fn select_renders_only_selected_label() {
        let raw = [
            "c\x1f1\x1fROOT",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1fselect",
            "p\x1f2\x1f__selectedLabel\x1f乙",
            "p\x1f2\x1f__selectMaxLabel\x1f甲乙丙",
            "y\x1f2\x1fwidth\x1f200px",
            "y\x1f2\x1fheight\x1f30px",
            "i\x1f3\x1f2\x1f-",
            "c\x1f3\x1foption",
            "s\x1f3\x1f甲",
            "i\x1f4\x1f2\x1f3",
            "c\x1f4\x1foption",
            "s\x1f4\x1f乙",
            "i\x1f5\x1f2\x1f4",
            "c\x1f5\x1foption",
            "s\x1f5\x1f丙",
        ]
        .join("\x1e");
        let mut tree = Tree::new();
        tree.replay(&parse_ops(&raw));
        tree.resolve_native_styles_scaled(
            crate::vline::sheet::ThemeKind::Dark,
            800.0,
            600.0,
            1.0,
        );
        assert_eq!(tree.get(2).unwrap().text, "乙", "select 文本 = 选中项标签");
        let layout = VLayout::build(&tree, 800.0, 600.0).expect("layout");
        assert!(layout.rects.contains_key(&2), "select 自身有盒子");
        for opt in [3u32, 4, 5] {
            assert!(!layout.rects.contains_key(&opt), "option#{opt} 不应进布局");
        }
        // 深命中应落到 select 本身（option 无 rect，不参与命中）
        let r = *layout.rects.get(&2).unwrap();
        assert_eq!(
            layout.hit_test_deep(&tree, r.x + r.w / 2.0, r.y + r.h / 2.0),
            Some(2)
        );
    }

    #[test]
    fn hit_order_child_before_parent() {
        // panel(clickable) 包含 button(clickable) → 点重叠区域时应命中 button
        let raw = [
            "c\x1f1\x1fROOT",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1fpanel",
            "p\x1f2\x1fonClick\x1f-",
            "y\x1f2\x1fwidth\x1f200px",
            "y\x1f2\x1fheight\x1f100px",
            "y\x1f2\x1fjustifyContent\x1fcenter",
            "y\x1f2\x1falignItems\x1fcenter",
            "i\x1f3\x1f2\x1f-",
            "c\x1f3\x1fbutton",
            "p\x1f3\x1fonClick\x1f-",
            "y\x1f3\x1fwidth\x1f100px",
            "y\x1f3\x1fheight\x1f50px",
        ]
        .join("\x1e");
        let mut tree = Tree::new();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 800.0, 600.0).expect("layout");

        let btn_id = 3u32; // button id
        let btn_rect = layout.rects.get(&btn_id).unwrap();
        let cx = btn_rect.x + btn_rect.w / 2.0;
        let cy = btn_rect.y + btn_rect.h / 2.0;
        // 应命中最深可点击节点（button），不是 panel
        assert_eq!(layout.hit_test(&tree, cx, cy), Some(btn_id),
            "子 button 应优先于父 panel 命中");
    }

    /// padding 偏移验证：panel 有 20px padding → 子应从 (20,20) 起步
    #[test]
    fn padding_offsets_child() {
        let raw = [
            "c\x1f1\x1fROOT",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1fpanel",
            "y\x1f2\x1fwidth\x1f400px",
            "y\x1f2\x1fheight\x1f200px",
            "y\x1f2\x1fpadding\x1f20px",
            "y\x1f2\x1fjustifyContent\x1fflex-start",
            "y\x1f2\x1falignItems\x1fflex-start",
            "i\x1f3\x1f2\x1f-",
            "c\x1f3\x1flabel",
            "y\x1f3\x1fwidth\x1f100px",
            "y\x1f3\x1fheight\x1f30px",
        ]
        .join("\x1e");
        let mut tree = Tree::new();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 800.0, 600.0).expect("layout");
        let panel = layout.rects.get(&2).unwrap();
        let label = layout.rects.get(&3).unwrap();
        assert_eq!(label.x - panel.x, 20.0, "label 应在 panel 左 padding 之后");
        assert_eq!(label.y - panel.y, 20.0, "label 应在 panel 上 padding 之后");
    }

    #[test]
    fn native_dialog_and_buttons_have_stable_geometry() {
        let raw = [
            "c\x1f1\x1fROOT", "i\x1f2\x1f1\x1f-", "c\x1f2\x1fdiv", "p\x1f2\x1fclass\x1fmsgbox-overlay",
            "i\x1f3\x1f2\x1f-", "c\x1f3\x1fdiv", "p\x1f3\x1fclass\x1fmsgbox",
            "i\x1f4\x1f3\x1f-", "c\x1f4\x1fdiv", "p\x1f4\x1fclass\x1fmsgbox-main",
            "i\x1f5\x1f4\x1f-", "c\x1f5\x1fdiv", "p\x1f5\x1fclass\x1fmsgbox-text",
            "i\x1f6\x1f5\x1f-", "c\x1f6\x1fh2", "s\x1f6\x1f警告",
            "i\x1f7\x1f5\x1f-", "c\x1f7\x1fp", "s\x1f7\x1f确认丢弃文件吗？",
            "i\x1f8\x1f3\x1f-", "c\x1f8\x1ffooter", "p\x1f8\x1fclass\x1fmsgbox-footer",
            "i\x1f9\x1f8\x1f-", "c\x1f9\x1fbutton", "p\x1f9\x1fclass\x1fbtn", "s\x1f9\x1f取消", "p\x1f9\x1fonClick\x1f-",
            "i\x1f10\x1f8\x1f-", "c\x1f10\x1fbutton", "p\x1f10\x1fclass\x1fbtn danger", "s\x1f10\x1f确定", "p\x1f10\x1fonClick\x1f-",
        ].join("\x1e");
        let mut tree = Tree::new();
        tree.replay(&parse_ops(&raw));
        tree.resolve_native_styles(crate::vline::sheet::ThemeKind::Dark, 960.0, 560.0);
        let layout = VLayout::build(&tree, 960.0, 560.0).expect("native layout");
        let overlay = layout.rects[&2];
        let dialog = layout.rects[&3];
        let title = layout.rects[&6];
        let cancel = layout.rects[&9];
        let danger = layout.rects[&10];
        assert_eq!((overlay.w, overlay.h), (960.0, 560.0));
        assert!((dialog.w - 400.0).abs() < 1.0 && (dialog.x - 280.0).abs() < 1.0, "{dialog:?}");
        assert!((dialog.y - 78.4).abs() < 1.0 && dialog.h > 110.0, "{dialog:?}");
        assert!(title.w > 20.0 && title.h >= 15.0, "text intrinsic size {title:?}");
        assert!(cancel.w > 35.0 && cancel.h >= 26.0 && danger.x > cancel.x + cancel.w, "{cancel:?} {danger:?}");
        assert_eq!(layout.hit_test(&tree, danger.x + danger.w / 2.0, danger.y + danger.h / 2.0), Some(10));
    }

    #[test]
    fn about_table_columns_and_narrow_modal_remain_within_viewport() {
        let raw = [
            "c\x1f1\x1fROOT", "i\x1f2\x1f1\x1f-", "c\x1f2\x1fdiv", "p\x1f2\x1fclass\x1fmodal-overlay",
            "i\x1f3\x1f2\x1f-", "c\x1f3\x1fdiv", "p\x1f3\x1fclass\x1fmodal modal-about",
            "i\x1f4\x1f3\x1f-", "c\x1f4\x1fdiv", "p\x1f4\x1fclass\x1fmodal-body",
            "i\x1f5\x1f4\x1f-", "c\x1f5\x1ftable", "p\x1f5\x1fclass\x1fabout-mem-table",
            "i\x1f6\x1f5\x1f-", "c\x1f6\x1ftbody",
            "i\x1f7\x1f6\x1f-", "c\x1f7\x1ftr",
            "i\x1f8\x1f7\x1f-", "c\x1f8\x1ftd", "s\x1f8\x1f主进程",
            "i\x1f9\x1f7\x1f-", "c\x1f9\x1ftd", "p\x1f9\x1fclass\x1fnum", "s\x1f9\x1f123 MB",
            "i\x1f10\x1f7\x1f-", "c\x1f10\x1ftd", "p\x1f10\x1fclass\x1fnum", "s\x1f10\x1f40 MB",
        ].join("\x1e");
        let mut tree = Tree::new(); tree.replay(&parse_ops(&raw));
        tree.resolve_native_styles(crate::vline::sheet::ThemeKind::Light, 360.0, 400.0);
        let layout = VLayout::build(&tree, 360.0, 400.0).unwrap();
        let dialog = layout.rects[&3];
        assert!(dialog.w <= 312.0 && dialog.x >= 0.0 && dialog.x + dialog.w <= 360.0, "{dialog:?}");
        let columns = [layout.rects[&8], layout.rects[&9], layout.rects[&10]];
        assert!(columns.iter().all(|col| col.w > 0.0));
        assert!(columns[0].x + columns[0].w <= columns[1].x + 1.0 && columns[1].x + columns[1].w <= columns[2].x + 1.0, "{columns:?}");
        assert!(columns[2].x + columns[2].w <= dialog.x + dialog.w, "{columns:?} {dialog:?}");
    }

    #[test]
    fn disabled_button_and_modal_body_do_not_activate_overlay() {
        let mut tree = Tree::new();
        tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fdiv\x1ep\x1f2\x1fclass\x1fmodal-overlay\x1ep\x1f2\x1fonMousedown\x1f-\x1ei\x1f3\x1f2\x1f-\x1ec\x1f3\x1fdiv\x1ep\x1f3\x1fclass\x1fmodal\x1ep\x1f3\x1frole\x1fdialog\x1ei\x1f4\x1f3\x1f-\x1ec\x1f4\x1fbutton\x1ep\x1f4\x1fclass\x1fbtn\x1es\x1f4\x1f等待\x1ep\x1f4\x1fonClick\x1f-\x1ep\x1f4\x1fdisabled\x1ftrue"));
        tree.resolve_native_styles(crate::vline::sheet::ThemeKind::Light, 960.0, 560.0);
        let layout = VLayout::build(&tree, 960.0, 560.0).unwrap();
        let button = layout.rects[&4];
        assert_eq!(layout.hit_test(&tree, button.x + button.w / 2.0, button.y + button.h / 2.0), None);
        let dialog = layout.rects[&3];
        assert_eq!(layout.hit_test(&tree, dialog.x + 3.0, dialog.y + 3.0), None);
        assert_eq!(layout.hit_test(&tree, 10.0, 10.0), Some(2));
    }

    #[test]
    fn display_none_subtree_takes_no_space_and_is_not_clickable() {
        let raw = [
            "c\x1f1\x1fROOT",
            "i\x1f2\x1f1\x1f-", "c\x1f2\x1fpanel", "y\x1f2\x1fdisplay\x1fnone",
            "y\x1f2\x1fwidth\x1f200px", "y\x1f2\x1fheight\x1f100px",
            "i\x1f3\x1f2\x1f-", "c\x1f3\x1fbutton", "p\x1f3\x1fonClick\x1f-",
            "y\x1f3\x1fwidth\x1f50px", "y\x1f3\x1fheight\x1f30px",
            "i\x1f4\x1f1\x1f-", "c\x1f4\x1flabel", "y\x1f4\x1fwidth\x1f100px", "y\x1f4\x1fheight\x1f40px",
        ].join("\x1e");
        let mut tree = Tree::new();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 800.0, 600.0).expect("layout");
        assert!(!layout.rects.contains_key(&2), "display:none 节点不得有 rect");
        assert!(!layout.rects.contains_key(&3), "display:none 子树的子节点同样不建");
        let label = layout.rects[&4];
        assert_eq!((label.x, label.y), (0.0, 0.0), "隐藏子树不占位，后续兄弟从原点开始");
        assert_eq!(layout.hit_test(&tree, 10.0, 10.0), None, "隐藏的按钮不可命中");
        assert_eq!(layout.len(), 2, "只有 ROOT + label");
    }

    #[test]
    fn absolute_inset_zero_fills_parent_and_right_anchor_offsets() {
        let raw = [
            "c\x1f1\x1fROOT",
            "i\x1f2\x1f1\x1f-", "c\x1f2\x1fpanel",
            "y\x1f2\x1fposition\x1frelative", "y\x1f2\x1fwidth\x1f400px", "y\x1f2\x1fheight\x1f200px",
            "i\x1f3\x1f2\x1f-", "c\x1f3\x1fdiv", "p\x1f3\x1fclass\x1foverlay",
            "y\x1f3\x1fposition\x1fabsolute", "y\x1f3\x1finset\x1f0",
            "i\x1f4\x1f2\x1f-", "c\x1f4\x1fdiv", "p\x1f4\x1fclass\x1fpop",
            "y\x1f4\x1fposition\x1fabsolute", "y\x1f4\x1ftop\x1f8px", "y\x1f4\x1fright\x1f12px",
            "y\x1f4\x1fwidth\x1f100px", "y\x1f4\x1fheight\x1f20px",
        ].join("\x1e");
        let mut tree = Tree::new();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 800.0, 600.0).expect("layout");
        let panel = layout.rects[&2];
        let overlay = layout.rects[&3];
        assert_eq!((overlay.x, overlay.y, overlay.w, overlay.h), (panel.x, panel.y, panel.w, panel.h),
            "inset:0 应铺满包含块");
        let pop = layout.rects[&4];
        assert_eq!(pop.x + pop.w, panel.x + panel.w - 12.0, "right 锚定");
        assert_eq!(pop.y, panel.y + 8.0, "top 锚定");
        assert_eq!(layout.hit_test(&tree, panel.x + 3.0, panel.y + 3.0), None,
            "绝对定位子节点不参与 flex 占位（无可点击目标）");
    }

    #[test]
    fn flex_wrap_moves_overflow_items_to_next_line() {
        let raw = [
            "c\x1f1\x1fROOT",
            "y\x1f1\x1fwidth\x1f100px", "y\x1f1\x1fheight\x1f100px",
            "y\x1f1\x1fdisplay\x1fflex", "y\x1f1\x1fflexWrap\x1fwrap",
            "i\x1f2\x1f1\x1f-", "c\x1f2\x1fa", "y\x1f2\x1fwidth\x1f40px", "y\x1f2\x1fheight\x1f10px",
            "i\x1f3\x1f1\x1f-", "c\x1f3\x1fb", "y\x1f3\x1fwidth\x1f40px", "y\x1f3\x1fheight\x1f10px",
            "i\x1f4\x1f1\x1f-", "c\x1f4\x1fc", "y\x1f4\x1fwidth\x1f40px", "y\x1f4\x1fheight\x1f10px",
        ].join("\x1e");
        let mut tree = Tree::new();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 100.0, 100.0).expect("layout");
        let (a, b, c) = (layout.rects[&2], layout.rects[&3], layout.rects[&4]);
        assert_eq!((a.x, a.y), (0.0, 0.0));
        assert_eq!((b.x, b.y), (40.0, 0.0), "40+40 可并排");
        assert!(c.y > b.y, "第三项换到下一行：{c:?}");
        assert_eq!(c.x, 0.0);
    }

    /// 空树 → None
    #[test]
    fn empty_tree_returns_none() {
        let tree = Tree::new();
        assert!(VLayout::build(&tree, 800.0, 600.0).is_none());
    }

    /// A3.2：块级标签缺省纵排、inline/自定义标签仍横排；显式 display:flex 覆盖 UA 缺省。
    #[test]
    fn ua_default_display_blocks_and_inline_tags() {
        let raw = [
            "c\x1f1\x1fROOT",
            "y\x1f1\x1fwidth\x1f400px", "y\x1f1\x1fheight\x1f200px",
            // div 缺省 Block：容器内两个子块必须纵排
            "i\x1f2\x1f1\x1f-", "c\x1f2\x1fdiv",
            "y\x1f2\x1fwidth\x1f200px", "y\x1f2\x1fheight\x1f200px",
            "i\x1f3\x1f2\x1f-", "c\x1f3\x1fdiv",
            "y\x1f3\x1fwidth\x1f100px", "y\x1f3\x1fheight\x1f40px",
            "i\x1f4\x1f2\x1f-", "c\x1f4\x1fdiv",
            "y\x1f4\x1fwidth\x1f100px", "y\x1f4\x1fheight\x1f40px",
            // span 缺省 Flex（inline 近似）：两个子 span 横排
            "i\x1f5\x1f1\x1f-", "c\x1f5\x1fspan",
            "i\x1f6\x1f5\x1f-", "c\x1f6\x1fa", "y\x1f6\x1fwidth\x1f30px", "y\x1f6\x1fheight\x1f10px",
            "i\x1f7\x1f5\x1f-", "c\x1f7\x1fspan", "y\x1f7\x1fwidth\x1f30px", "y\x1f7\x1fheight\x1f10px",
            // div 显式 display:flex → 子元素横排
            "i\x1f8\x1f1\x1f-", "c\x1f8\x1fdiv", "y\x1f8\x1fdisplay\x1fflex",
            "i\x1f9\x1f8\x1f-", "c\x1f9\x1fspan", "y\x1f9\x1fwidth\x1f30px", "y\x1f9\x1fheight\x1f10px",
            "i\x1f10\x1f8\x1f-", "c\x1f10\x1fspan", "y\x1f10\x1fwidth\x1f30px", "y\x1f10\x1fheight\x1f10px",
        ].join("\x1e");
        let mut tree = Tree::new();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 400.0, 200.0).expect("layout");
        let (b1, b2, s1, s2, f1, f2) = (
            layout.rects[&3], layout.rects[&4], layout.rects[&6],
            layout.rects[&7], layout.rects[&9], layout.rects[&10],
        );
        assert_eq!((b1.x, b1.y), (0.0, 0.0));
        assert_eq!(b2.x, 0.0, "div 缺省 Block：子块不横排");
        assert_eq!(b2.y, 40.0, "第二个 div 叠在第一个下方");
        assert_eq!(s2.x - s1.x, 30.0, "span 缺省 Flex：inline 子项横排");
        assert_eq!(s2.y, s1.y);
        assert_eq!(f2.x - f1.x, 30.0, "显式 display:flex 覆盖 UA 缺省");
        assert_eq!(f2.y, f1.y);
    }

    /// M3.4：overflow-y:auto 容器把后代上移，偏移按内容高钳位；
    /// 容器盒自身不动（滚动的是内容，不是盒子）。
    #[test]
    fn apply_scroll_shifts_descendants_and_clamps() {
        let raw = [
            "c\x1f1\x1fROOT",
            "y\x1f1\x1fwidth\x1f100px", "y\x1f1\x1fheight\x1f100px",
            "i\x1f2\x1f1\x1f-", "c\x1f2\x1fdiv",
            "y\x1f2\x1fwidth\x1f100px", "y\x1f2\x1fheight\x1f100px",
            "y\x1f2\x1foverflow-y\x1fauto",
            "i\x1f3\x1f2\x1f-", "c\x1f3\x1fdiv", "y\x1f3\x1fwidth\x1f100px", "y\x1f3\x1fheight\x1f100px",
            "i\x1f4\x1f2\x1f-", "c\x1f4\x1fdiv", "y\x1f4\x1fwidth\x1f100px", "y\x1f4\x1fheight\x1f100px",
            "i\x1f5\x1f2\x1f-", "c\x1f5\x1fdiv", "y\x1f5\x1fwidth\x1f100px", "y\x1f5\x1fheight\x1f100px",
        ].join("\x1e");
        let mut tree = Tree::new();
        tree.replay(&parse_ops(&raw));
        let mut layout = VLayout::build(&tree, 100.0, 100.0).expect("layout");
        let mut offsets = std::collections::HashMap::new();
        offsets.insert(2, 50.0_f32);
        let ranges = layout.apply_scroll(&tree, &mut offsets);

        let range = ranges.get(&2).expect("容器应登记 ScrollRange");
        assert_eq!(range.client_h, 100.0);
        assert_eq!(range.content_h, 300.0);
        assert_eq!(layout.rects[&2].y, 0.0, "容器盒本身不随内容滚动");
        assert_eq!(layout.rects[&3].y, -50.0);
        assert_eq!(layout.rects[&4].y, 50.0);
        assert_eq!(layout.rects[&5].y, 150.0);

        // 超界钳到 content−client；负偏移钳到 0（每轮重建 layout，同调用契约）。
        offsets.insert(2, 999.0);
        let mut layout = VLayout::build(&tree, 100.0, 100.0).expect("layout");
        layout.apply_scroll(&tree, &mut offsets);
        assert_eq!(offsets[&2], 200.0);
        assert_eq!(layout.rects[&5].y, 0.0, "末段贴住可视区底");
        offsets.insert(2, -8.0);
        let mut layout = VLayout::build(&tree, 100.0, 100.0).expect("layout");
        layout.apply_scroll(&tree, &mut offsets);
        assert_eq!(offsets[&2], 0.0);
        assert_eq!(layout.rects[&3].y, 0.0);
    }

    /// 嵌套滚动：外层偏移带动内层盒，内层再叠自己的偏移；内容高按
    /// **未滚动坐标**计算，不会被内层偏移污染。
    #[test]
    fn apply_scroll_nests_and_prunes_stale_offsets() {
        let raw = [
            "c\x1f1\x1fROOT",
            "y\x1f1\x1fwidth\x1f100px", "y\x1f1\x1fheight\x1f100px",
            "i\x1f2\x1f1\x1f-", "c\x1f2\x1fdiv",
            "y\x1f2\x1fwidth\x1f100px", "y\x1f2\x1fheight\x1f100px",
            "y\x1f2\x1foverflow-y\x1fauto",
            "i\x1f3\x1f2\x1f-", "c\x1f3\x1fdiv",
            "y\x1f3\x1fwidth\x1f100px", "y\x1f3\x1fheight\x1f200px",
            "y\x1f3\x1foverflow-y\x1fauto",
            "i\x1f4\x1f3\x1f-", "c\x1f4\x1fdiv", "y\x1f4\x1fwidth\x1f100px", "y\x1f4\x1fheight\x1f400px",
        ].join("\x1e");
        let mut tree = Tree::new();
        tree.replay(&parse_ops(&raw));
        let mut layout = VLayout::build(&tree, 100.0, 100.0).expect("layout");
        let mut offsets = std::collections::HashMap::new();
        offsets.insert(2, 50.0_f32);
        offsets.insert(3, 50.0_f32);
        offsets.insert(77, 12.0_f32); // 已消失节点的陈旧偏移
        let ranges = layout.apply_scroll(&tree, &mut offsets);

        assert_eq!(ranges[&2].content_h, 200.0, "外层内容高 = 内层盒高");
        assert_eq!(ranges[&3].content_h, 400.0, "内层内容高按原始坐标算");
        assert_eq!(layout.rects[&3].y, -50.0, "内层盒随外层滚动");
        assert_eq!(layout.rects[&4].y, -100.0, "内层内容再叠自身偏移");
        assert!(!offsets.contains_key(&77), "陈旧偏移应清理");

        // 非滚动容器不登记、也不许残留偏移。
        let raw2 = [
            "c\x1f1\x1fROOT",
            "y\x1f1\x1fwidth\x1f100px", "y\x1f1\x1fheight\x1f100px",
            "i\x1f2\x1f1\x1f-", "c\x1f2\x1fdiv", "y\x1f2\x1fwidth\x1f100px", "y\x1f2\x1fheight\x1f100px",
        ].join("\x1e");
        let mut tree2 = Tree::new();
        tree2.replay(&parse_ops(&raw2));
        let mut layout2 = VLayout::build(&tree2, 100.0, 100.0).expect("layout");
        let mut off2 = std::collections::HashMap::new();
        off2.insert(2, 10.0_f32);
        let ranges2 = layout2.apply_scroll(&tree2, &mut off2);
        assert!(ranges2.is_empty());
        assert!(off2.is_empty());
        assert_eq!(layout2.rects[&2].y, 0.0, "非滚动容器不受影响");
    }

    /// 注释节点不是盒子：v-if 关闭分支的注释锚点不得占 flex gap
    /// （SIF 面板曾因 7 个注释各吃一份 gap，凭空高出 56px）。
    #[test]
    fn comment_nodes_do_not_consume_flex_gap() {
        let raw = [
            "c\x1f1\x1fROOT",
            "y\x1f1\x1fdisplay\x1fflex", "y\x1f1\x1fflexDirection\x1fcolumn",
            "y\x1f1\x1fgap\x1f10px", "y\x1f1\x1fwidth\x1f100px", "y\x1f1\x1fheight\x1f100px",
            "c\x1f2\x1fa", "y\x1f2\x1fwidth\x1f100px", "y\x1f2\x1fheight\x1f20px",
            "i\x1f2\x1f1\x1f-",
            "m\x1f3", "i\x1f3\x1f1\x1f-",
            "c\x1f4\x1fb", "y\x1f4\x1fwidth\x1f100px", "y\x1f4\x1fheight\x1f20px",
            "i\x1f4\x1f1\x1f-",
        ].join("\x1e");
        let mut tree = Tree::new();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 100.0, 100.0).expect("layout");
        let a = layout.rects[&2];
        let b = layout.rects[&4];
        assert!(!layout.rects.contains_key(&3), "注释不应有布局盒");
        assert_eq!(b.y - (a.y + a.h), 10.0, "两个盒子之间只有一份 gap");
    }
}

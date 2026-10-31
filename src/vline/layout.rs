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

        // 血训（R1-F）：测量用的 FontSystem **必须与绘制同源**。原先此处裸建
        // `FontSystem::new()`（未装 bundled 字体），度量走系统回退字形的 advance，
        // 与 Paint 阶段（已装 bundled 字体）算出的宽度不一致 → taffy 给文本节点的
        // 可用宽偏窄（实测 title='CrabPad' 得 51px 而实需 ~58px）→ cosmo 折成两行
        // （出图实证：标题显示成 "CrabPa" + "d"）。用调用方传入的同一个 FontSystem
        // 后，测量与绘制共用字形，宽高一致。
        let mut owned_font;
        let font_ref: &mut FontSystem = match measure_font {
            Some(f) => f,
            None => {
                owned_font = FontSystem::new();
                &mut owned_font
            }
        };
        let t_root = tmap[&root];
        compute_layout(&mut taffy, tree, t_root, (viewport_w, viewport_h), font_ref)?;

        // 4. 收集绝对 rects（DFS，父绝对 + 父 padding + taffy location）
        let mut rects = HashMap::new();
        collect_rects(&taffy, tree, root, t_root, &tmap, 0.0, 0.0, &mut rects);

        // 4b. 表格列宽回填：taffy 没有 table 算法，`tr` 只是一条 flex 行，
        // 单元格之间没有「同列等宽」约束。先按首遍实测 + `<col>` 声明算出列宽，
        // 再回填到单元格重算一遍（naive 的表头/表体是两张独立 `<table>`，
        // 不回填就会各按内容宽度错开）。无表格或列宽已一致时跳过第二遍。
        if apply_table_layout(&mut taffy, tree, root, &tmap, &rects) {
            compute_layout(&mut taffy, tree, t_root, (viewport_w, viewport_h), font_ref)?;
            rects.clear();
            collect_rects(&taffy, tree, root, t_root, &tmap, 0.0, 0.0, &mut rects);
        }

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
        //
        // 「本盒不含落点」**不剪子树**，只否决本节点作命中：绝对定位的后代
        // 可以越出父盒（vueuc 的 `.v-binder-follower-container` 就恒 `height:0`
        // 而浮层的盒全在它子节点上）——按父盒剪会让整个下拉/气泡永远 miss。
        //
        // `pe_none` = 当前生效的 `pointer-events:none`（CSS 里该属性**继承**，
        // 后代可用 `all`/`auto` 重新开启）。对指针透明的节点自身不作命中，
        // 但仍要向下走——naive 的装饰层（`.n-button__border`、
        // `.n-dropdown-offset-container`）全靠它才不遮住真正挂 handler 的兄弟。
        fn dfs(
            tree: &Tree,
            rects: &HashMap<u32, AbsRect>,
            id: u32,
            x: f32,
            y: f32,
            clip: Option<[f32; 4]>,
            pe_none: bool,
        ) -> Hit {
            let Some(node) = tree.get(id) else { return Hit::Miss };
            if !shown(tree, id) { return Hit::Miss; }
            let Some(rect) = rects.get(&id).copied() else { return Hit::Miss };
            let pe_none = node
                .style
                .pointer_events
                .map_or(pe_none, |p| p == crate::vline::style::PointerEvents::None);
            if let Some(c) = clip {
                if !(x >= c[0] && x < c[0] + c[2] && y >= c[1] && y < c[1] + c[3]) {
                    return Hit::Miss;
                }
            }
            // `disabled` 必须在「落点确实在它盒里」之后判：本 dfs **不按父盒剪枝**
            // （绝对定位后代可越出父盒），把 disabled 放在递归之前会让树上任意一个
            // 远处的禁用控件把**经过它父盒的每一次命中**判成 Blocked——真机症状
            // = 菜单标题点不开（`hit_test` 返回 None）。
            if rect.contains(x, y) && node.prop("disabled") == Some("true") {
                return Hit::Blocked;
            }
            let child_clip = crate::vline::paint::child_clip_rect(node, rect, clip);
            for &child in node.children.iter().rev() {
                match dfs(tree, rects, child, x, y, child_clip, pe_none) {
                    Hit::Miss => {},
                    hit => return hit,
                }
            }
            if pe_none || !rect.contains(x, y) {
                return Hit::Miss;
            }
            if node.clickable { return Hit::Target(id); }
            if node.prop("role") == Some("dialog") { return Hit::Blocked; }
            Hit::Miss
        }
        let root = tree.root?;
        // 热修 §3：浮层（正 z-index / fixed）**先于**常规流命中——与 paint 的
        // 提升层同口径，否则菜单画在最前、点下去却命中被盖住的模态层。
        for id in raised_topmost(tree) {
            match dfs(tree, &self.rects, id, x, y, None, false) {
                Hit::Miss => {}
                Hit::Blocked => return None,
                Hit::Target(hit) => return Some(hit),
            }
        }
        match dfs(tree, &self.rects, root, x, y, None, false) {
            Hit::Target(id) => Some(id),
            Hit::Blocked | Hit::Miss => None,
        }
    }

    /// M3.1：**最深命中节点**（不要求 clickable）。表单控件与 `:hover` 用：
    /// `hit_test` 只返回可点击节点，input/select/textarea 不是 clickable，
    /// 浅层命中拿不到它们。disabled 不阻断——`:hover` 与 `:disabled` 可以
    /// 同时成立，由 CSS `:not(:disabled)` 决定样式。
    pub fn hit_test_deep(&self, tree: &Tree, x: f32, y: f32) -> Option<u32> {
        // dfs 结构与 `hit_test` 完全同口径（同样不剪子树、同样继承 `pe_none`），
        // 差别只在终端：这里不要求 `clickable`，也不认 dialog 阻断。
        fn dfs(
            tree: &Tree,
            rects: &HashMap<u32, AbsRect>,
            id: u32,
            x: f32,
            y: f32,
            clip: Option<[f32; 4]>,
            pe_none: bool,
        ) -> Option<u32> {
            let node = tree.get(id)?;
            if !shown(tree, id) { return None; }
            let rect = rects.get(&id).copied()?;
            let pe_none = node
                .style
                .pointer_events
                .map_or(pe_none, |p| p == crate::vline::style::PointerEvents::None);
            if let Some(c) = clip {
                if !(x >= c[0] && x < c[0] + c[2] && y >= c[1] && y < c[1] + c[3]) {
                    return None;
                }
            }
            let child_clip = crate::vline::paint::child_clip_rect(node, rect, clip);
            for &child in node.children.iter().rev() {
                if let Some(hit) = dfs(tree, rects, child, x, y, child_clip, pe_none) {
                    return Some(hit);
                }
            }
            // 命中结果必须**落在自己的盒里**且对指针不透明。零尺寸的提升层壳
            // （`.v-binder-follower-container`：`left:0;right:0;top:0;height:0` +
            // vueuc 递增的行内 `z-index:2000+`，是提升层里最上的一个）不豁免——
            // 它的盒恒不含落点，一旦充当结果就把**全屏任意落点**都判给它，
            // 真机症状是悬停链变成 `[根…nav, 壳]`：菜单标题永远收不到
            // `mouseenter`（悬停不开），表单点不中（焦点与合成输入全断）。
            // 「穿过壳命中其后代」由上面的子树递归达成，不需要豁免。
            if pe_none || !rect.contains(x, y) {
                None
            } else {
                Some(id)
            }
        }
        for id in raised_topmost(tree) {
            if let Some(hit) = dfs(tree, &self.rects, id, x, y, None, false) {
                return Some(hit);
            }
        }
        dfs(tree, &self.rects, tree.root?, x, y, None, false)
    }

    /// 节点数（诊断摘要）
    pub fn len(&self) -> usize {
        self.rects.len()
    }

    /// 浮层收敛的几何回传：`{"w":…,"h":…,"rects":{"<id>":[x,y,w,h],…}}`。
    /// 只带**可见**节点（`rects` 已按 shown 过滤）。
    ///
    /// 单位口径见 [`VLayout::rects_json_at`]——本函数是 `dpi = 1.0` 的快捷方式，
    /// 用于「布局即逻辑像素」的 `--vline` 演示链路（`resolve_native_styles`
    /// 不做 `scale_all`）。
    pub fn rects_json(&self, w: f32, h: f32) -> String {
        self.rects_json_at(w, h, 1.0)
    }

    /// 同上，但把**物理**像素的 rects/视口换算成 **CSS 逻辑像素**再回传
    /// （`dpi` = 宿主 DPI，如 200% 下为 2.0）。
    ///
    /// 为什么必须是逻辑像素：JS 侧 vueuc 的 `Follower` 拿到 rect 后把位移写成
    /// **行内样式** `transform: translate(Npx)`，而行内 `Px` 会在下一轮解析里被
    /// `Style::scale_all(dpi)` 再乘一次 DPI。直接给物理像素 = 位移被放大两次
    /// （200% 屏上浮层跑到目标位置的两倍远），且永远不收敛。
    pub fn rects_json_at(&self, w: f32, h: f32, dpi: f32) -> String {
        let d = if dpi.is_finite() && dpi > 0.0 { dpi } else { 1.0 };
        let (w, h) = (w / d, h / d);
        let mut s = String::with_capacity(self.rects.len() * 32 + 32);
        s.push_str(&format!("{{\"w\":{w},\"h\":{h},\"rects\":{{"));
        let mut first = true;
        for (id, r) in &self.rects {
            if !first {
                s.push(',');
            }
            first = false;
            s.push_str(&format!(
                "\"{id}\":[{:.2},{:.2},{:.2},{:.2}]",
                r.x / d,
                r.y / d,
                r.w / d,
                r.h / d
            ));
        }
        s.push_str("}}");
        s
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
    /// (浮层根 z, 浮层根 seq, 本节点 seq, id)
    type Hit = (i32, usize, usize, u32);

    /// `root` = 路径上**最外层**那个提升层（(z, DFS 序)）；没进浮层子树时为 None。
    /// 嵌套的提升层沿用外层根——否则同一条链上「外层 z=2000 / 内层 z 缺省」会按
    /// 各自的 z 比较，内层反而排到外层下面（画在上、点不到）。
    fn collect(tree: &Tree, id: u32, root: Option<(i32, usize)>, found: &mut Vec<Hit>, seq: &mut usize) {
        let Some(node) = tree.get(id) else { return };
        for &c in &node.children {
            *seq += 1;
            let Some(child) = tree.get(c) else { continue };
            let raised = crate::vline::paint::stacks_above(child);
            let next = match root {
                Some(r) => Some(r),
                None if raised => Some((child.style.z_index.unwrap_or(0), *seq)),
                None => None,
            };
            if raised {
                let (rz, rs) = next.unwrap_or((0, *seq));
                found.push((rz, rs, *seq, c));
            }
            collect(tree, c, next, found, seq);
        }
    }
    let mut found = Vec::new();
    let mut seq = 0usize;
    if let Some(root) = tree.root {
        collect(tree, root, None, &mut found, &mut seq);
    }
    // 纯整数键 ⇒ 全序（自定义比较器只要不自反/不传递，slice::sort 就直接 panic，
    // 见「does not correctly implement a total order」）。
    // 语义：① 不同浮层之间比最外层根——z 大者在上，同 z 后出现的在上；
    // ② 同一浮层子树内按 DFS 序**倒排**，后代排在祖先之前——绘制与命中同一口径
    //   （祖先凭更高的 z-index 先命中会返回容器自身，`.has-sub:hover` 链断、
    //   三级菜单闪没，#67）。
    found.sort_by(|a, b| (b.0, b.1, b.2).cmp(&(a.0, a.1, a.2)));
    found.into_iter().map(|(_, _, _, id)| id).collect()
}

/// 跑一遍 taffy 布局。抽成函数是因为表格要算两遍（先量、再按列宽回填重算）。
fn compute_layout(
    taffy: &mut TaffyTree<u32>,
    tree: &Tree,
    t_root: NodeId,
    viewport: (f32, f32),
    font_ref: &mut FontSystem,
) -> Option<()> {
    taffy
        .compute_layout_with_measure(
            t_root,
            Size {
                width: AvailableSpace::Definite(viewport.0),
                height: AvailableSpace::Definite(viewport.1),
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
                        // 替换元素的内禀内容高度：浏览器给 `<input>` 一个行高、
                        // `<textarea>` 一个 `rows` 行高。一律返回 0 ⇒ 盒高只剩
                        // padding+border（会议设置那批裸 input 实测 12 逻辑 px），
                        // paint_input 的内容盒被算成 0 而早退，值与 caret 都画不出来。
                        // 值文本不进 `node.text`（那是 select 标签通道），所以量高
                        // **与值无关**——一律给行高，宽度仍交给 flex（0）。
                        let rows = if node.tag == "textarea" {
                            node.prop("rows")
                                .and_then(|r| r.parse::<usize>().ok())
                                .unwrap_or(2)
                                .clamp(1, 64) as f32
                        } else {
                            0.0
                        };
                        return if node.tag == "input" {
                            Some(Size { width: 0.0, height: line })
                        } else if node.tag == "textarea" {
                            Some(Size { width: 0.0, height: line * rows })
                        } else {
                            None
                        }
                        .unwrap_or(Size::ZERO);
                    }
                    let width = known.width.or_else(|| match available.width {
                        AvailableSpace::Definite(w) => Some(w),
                        _ => None,
                    });
                    let mut buffer = Buffer::new(&mut *font_ref, Metrics::new(size, line));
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
                    buffer.shape_until_scroll(&mut *font_ref, false);
                    let (mut max_width, mut rows) = (0.0_f32, 0usize);
                    for run in buffer.layout_runs() { max_width = max_width.max(run.line_w); rows += 1; }
                    // select 的 ▾ 画在 padding 之内（paint.rs 同源），这里把箭头宽度
                    // 预留进量宽，否则最长选项标签会顶到箭头底下。
                    let arrow = if node.tag == "select" { size * 0.9 } else { 0.0 };
                    Size { width: max_width.ceil() + 1.0 + arrow, height: rows.max(1) as f32 * line }
                })
            },
        )
        .ok()?;
    Some(())
}

/// 表格两遍布局的第二遍：按声明/实测推算列宽，回填到单元格。
///
/// 引擎没有 CSS table 算法——`table/thead/tbody` 按 Block 纵排、`tr` 是一条
/// Flex 行，单元格只是普通 flex 子项，没有「同一列等宽」语义。naive 的
/// NDataTable 把列宽写在 `<colgroup><col style="width:…">`（表头与表体**两张
/// 独立 `<table>`**，flex-height/max-height 档位），不按声明回填，两表的列
/// 就会各按内容宽度排开、表头与数据错位。
///
/// 口径（table-layout:fixed 的近似）：
/// - 列宽来源优先级：`<col>` 声明 > 首行单元格声明 > 首遍实测内容宽；
/// - 有声明列 + 无声明列：未声明列均分剩余宽度；
/// - 全部有声明：按表格内容宽整体等比放大（`width:100%` 下表宽大于声明总和）；
/// - 无任何声明：按内容宽定列，剩余均分（`table-layout:auto` 的近似）；
/// - 单元格 `flex-shrink:0`——CSS 里 `td` 不是 flex 项，不该被压缩。
///
/// 返回是否改动了任何单元格（false 则不跑第二遍）。
fn apply_table_layout(
    taffy: &mut TaffyTree<u32>,
    tree: &Tree,
    root: u32,
    tmap: &HashMap<u32, NodeId>,
    rects: &HashMap<u32, AbsRect>,
) -> bool {
    let mut changed = false;
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        let Some(node) = tree.get(id) else { continue };
        if node.tag.eq_ignore_ascii_case("table") {
            changed |= apply_one_table(taffy, tree, id, tmap, rects);
        }
        stack.extend(node.children.iter().copied());
    }
    changed
}

fn apply_one_table(
    taffy: &mut TaffyTree<u32>,
    tree: &Tree,
    table_id: u32,
    tmap: &HashMap<u32, NodeId>,
    rects: &HashMap<u32, AbsRect>,
) -> bool {
    let Some(table) = tree.get(table_id) else { return false };
    let Some(table_rect) = rects.get(&table_id) else { return false };
    let s = &table.style;
    let pad = s.padding.left + s.padding.right;
    let border = s.border_width.max(s.border_edges.left) + s.border_width.max(s.border_edges.right);
    let content_w = (table_rect.w - pad - border).max(0.0);
    if content_w <= 0.0 {
        return false;
    }

    let rows = collect_table_rows(tree, table_id);
    if rows.is_empty() {
        return false;
    }
    let cols_declared = collect_col_specs(tree, table_id);
    let n_cols = rows
        .iter()
        .map(|r| r.iter().map(|(_, span)| *span).sum::<usize>())
        .max()
        .unwrap_or(0)
        .max(cols_declared.len());
    if n_cols == 0 {
        return false;
    }

    // 声明列宽：`<col>` 优先，首行单元格补缺（fixed 布局：首行定列宽）。
    let mut explicit: Vec<Option<f32>> = vec![None; n_cols];
    for (i, w) in cols_declared.iter().enumerate().take(n_cols) {
        explicit[i] = w.and_then(|d| resolve_table_dim(d, content_w));
    }
    if let Some(first) = rows.first() {
        let mut col = 0usize;
        for &(cell, span) in first {
            let span = span.min(n_cols - col).max(1);
            let w = tree
                .get(cell)
                .and_then(|c| c.style.width)
                .and_then(|d| resolve_table_dim(d, content_w));
            if let Some(w) = w {
                if span == 1 {
                    if explicit[col].is_none() {
                        explicit[col] = Some(w);
                    }
                } else if (col..col + span).all(|i| explicit[i].is_none()) {
                    for i in col..col + span {
                        explicit[i] = Some(w / span as f32);
                    }
                }
            }
            col += span;
            if col >= n_cols {
                break;
            }
        }
    }

    let declared = explicit.iter().filter(|w| w.is_some()).count();
    let mut widths = vec![0.0f32; n_cols];
    if declared > 0 {
        let flex_cols: Vec<usize> = (0..n_cols).filter(|&i| explicit[i].is_none()).collect();
        let sum: f32 = explicit.iter().flatten().sum();
        if flex_cols.is_empty() {
            if sum > 0.0 {
                let k = content_w / sum;
                for i in 0..n_cols {
                    widths[i] = explicit[i].unwrap_or(0.0) * k;
                }
            } else {
                widths.fill(content_w / n_cols as f32);
            }
        } else {
            for i in 0..n_cols {
                if let Some(w) = explicit[i] {
                    widths[i] = w;
                }
            }
            let leftover = content_w - sum;
            if leftover > 0.0 {
                let per = leftover / flex_cols.len() as f32;
                for i in flex_cols {
                    widths[i] = per;
                }
            }
        }
    } else {
        // 无声明：按首遍实测内容宽定列（跨列单元格只在整段为空时均分）。
        let mut any = false;
        for row in &rows {
            let mut col = 0usize;
            for &(cell, span) in row {
                let span = span.min(n_cols - col).max(1);
                if let Some(r) = rects.get(&cell) {
                    if span == 1 {
                        widths[col] = widths[col].max(r.w);
                        any = true;
                    } else if (col..col + span).all(|i| widths[i] <= 0.0) {
                        let each = r.w / span as f32;
                        for i in col..col + span {
                            widths[i] = each;
                        }
                        any = true;
                    }
                }
                col += span;
                if col >= n_cols {
                    break;
                }
            }
        }
        if !any {
            return false;
        }
        let sum: f32 = widths.iter().sum();
        if sum > 0.0 && sum < content_w {
            let add = (content_w - sum) / n_cols as f32;
            for w in &mut widths {
                *w += add;
            }
        }
    }

    // 回填到单元格：跨列单元格取所跨列宽之和。
    let mut changed = false;
    for row in &rows {
        let mut col = 0usize;
        for &(cell, span) in row {
            let span = span.min(n_cols - col).max(1);
            let want: f32 = widths[col..col + span].iter().sum();
            col += span;
            if want <= 0.5 {
                continue;
            }
            if rects.get(&cell).is_some_and(|r| (r.w - want).abs() <= 0.5) {
                continue;
            }
            let Some(&nid) = tmap.get(&cell) else { continue };
            let Ok(cur) = taffy.style(nid) else { continue };
            let mut st = cur.clone();
            st.size.width = taffy::Dimension::length(want);
            st.flex_shrink = 0.0;
            if taffy.set_style(nid, st).is_ok() {
                changed = true;
            }
            if col >= n_cols {
                break;
            }
        }
    }
    changed
}

fn resolve_table_dim(d: style::Dim, content_w: f32) -> Option<f32> {
    match d {
        style::Dim::Px(v) => Some(v),
        style::Dim::Percent(p) => Some(content_w * p),
        style::Dim::Auto => None,
    }
}

/// 本表的行（`tr`）；碰到嵌套 `<table>` 不再下钻（它自成一页）。
fn collect_table_rows(tree: &Tree, table_id: u32) -> Vec<Vec<(u32, usize)>> {
    fn walk(tree: &Tree, id: u32, out: &mut Vec<u32>) {
        let Some(node) = tree.get(id) else { return };
        for &c in &node.children {
            let Some(cn) = tree.get(c) else { continue };
            let tag = cn.tag.as_str();
            if tag.eq_ignore_ascii_case("table") {
                continue;
            }
            if tag.eq_ignore_ascii_case("tr") {
                out.push(c);
            } else if tag.eq_ignore_ascii_case("thead")
                || tag.eq_ignore_ascii_case("tbody")
                || tag.eq_ignore_ascii_case("tfoot")
            {
                walk(tree, c, out);
            }
        }
    }
    let mut row_ids = Vec::new();
    walk(tree, table_id, &mut row_ids);
    let mut rows = Vec::new();
    for rid in row_ids {
        let Some(row) = tree.get(rid) else { continue };
        let cells: Vec<(u32, usize)> = row
            .children
            .iter()
            .filter_map(|&c| {
                let cn = tree.get(c)?;
                if !(cn.tag.eq_ignore_ascii_case("td") || cn.tag.eq_ignore_ascii_case("th")) {
                    return None;
                }
                let span = cn
                    .prop("colspan")
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(1)
                    .max(1);
                Some((c, span))
            })
            .collect();
        if !cells.is_empty() {
            rows.push(cells);
        }
    }
    rows
}

/// `<colgroup><col style="width:…">`（含直接挂在 `<table>` 下的 `<col>`）。
fn collect_col_specs(tree: &Tree, table_id: u32) -> Vec<Option<style::Dim>> {
    fn push_col(tree: &Tree, id: u32, out: &mut Vec<Option<style::Dim>>) {
        let Some(col) = tree.get(id) else { return };
        if !col.tag.eq_ignore_ascii_case("col") {
            return;
        }
        let span = col
            .prop("span")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(1)
            .max(1);
        let w = match col.style.width {
            Some(style::Dim::Auto) | None => None,
            other => other,
        };
        for _ in 0..span {
            out.push(w);
        }
    }
    let mut out = Vec::new();
    let Some(table) = tree.get(table_id) else { return out };
    for &c in &table.children {
        let Some(cn) = tree.get(c) else { continue };
        if cn.tag.eq_ignore_ascii_case("colgroup") {
            for &cc in &cn.children {
                push_col(tree, cc, &mut out);
            }
        } else {
            push_col(tree, c, &mut out);
        }
    }
    out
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
    // `colgroup`/`col` 是列宽**声明**不是盒子：建节点会让 `col` 的 inline
    // `width` 变成一个真实占位盒，把 `tr` 之外的空间吃掉。列宽由
    // `apply_table_layout` 单独读取后回填到单元格。
    if node.tag.eq_ignore_ascii_case("colgroup") || node.tag.eq_ignore_ascii_case("col") {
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
    let Some(node) = tree.get(id) else { return };
    // CSS `transform` 的平移分量：百分比相对**自身 border-box**，只能在布局
    // 后求值。偏移加在本节点（及其子树）的绝对坐标上——与真实 transform 一样
    // 不占布局空间、不改变自身盒尺寸，只挪绘制/命中位置。
    let (tx, ty) = match node.style.transform_translate {
        Some([dx, dy]) => (
            match dx {
                crate::vline::style::Dim::Px(v) => v,
                crate::vline::style::Dim::Percent(p) => lay.size.width * p,
                crate::vline::style::Dim::Auto => 0.0,
            },
            match dy {
                crate::vline::style::Dim::Px(v) => v,
                crate::vline::style::Dim::Percent(p) => lay.size.height * p,
                crate::vline::style::Dim::Auto => 0.0,
            },
        ),
        None => (0.0, 0.0),
    };
    let abs_x = parent_abs_x + lay.location.x + tx;
    let abs_y = parent_abs_y + lay.location.y + ty;
    rects.insert(
        id,
        AbsRect {
            x: abs_x,
            y: abs_y,
            w: lay.size.width,
            h: lay.size.height,
        },
    );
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
/// 才勉强拼出横排。若把 `div` 也继续当 Flex 行容器，`find-panel` / `.n-dropdown-menu`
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
        Display, FlexDirection, FlexWrap, JustifyContent, LengthPercentage,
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
        // 网格容器的 justify-content 缺省是 `normal`（隐式 auto 轨道先撑满容器，
        // 再由 justify-items 对齐项），强塞 flex-start 会让 auto 轨道塌成内容宽、
        // 项贴左 —— `display:grid; place-items:center` 因此只在纵向居中。
        justify_content: match (display, s.justify_content) {
            (Display::Grid, None) => None,
            (_, Some(a)) => Some(match a {
                ContentAlign::FlexStart => JustifyContent::FLEX_START,
                ContentAlign::Center => JustifyContent::CENTER,
                ContentAlign::FlexEnd => JustifyContent::FLEX_END,
                ContentAlign::SpaceBetween => JustifyContent::SPACE_BETWEEN,
                ContentAlign::SpaceAround => JustifyContent::SPACE_AROUND,
                ContentAlign::Stretch => JustifyContent::STRETCH,
            }),
            (_, None) => Some(JustifyContent::FLEX_START),
        },
        align_items: Some(map_items_align(s.align_items.unwrap_or(ItemsAlign::Stretch))),
        // —— CSS Grid ——
        //
        // 网格模板/定位在 `style.rs` 解析（CSS 值已做 var()/calc() 求值），这里
        // 一比一喂给 taffy。命名区域靠 taffy 的 `grid-template-areas` + `NamedLine`：
        // 它会为每个区域合成 `<name>-start`/`<name>-end` 两条命名线，
        // `grid-area: label` 因此无需在布局期反查父容器。
        grid_template_rows: map_grid_template(s.grid_template_rows.as_deref()),
        grid_template_columns: map_grid_template(s.grid_template_columns.as_deref()),
        grid_template_areas: map_grid_areas(s.grid_template_areas.as_deref()),
        grid_row: grid_placement_axis(s.grid_area_name.as_deref(), s.grid_row),
        grid_column: grid_placement_axis(s.grid_area_name.as_deref(), s.grid_column),
        justify_items: s.justify_items.map(map_items_align),
        align_content: s.align_content.map(map_content_align),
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
        flex_basis: map_dim(grow_basis(s)),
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

/// `flex:1 1 0`（以及 `flex:1`/`flex-basis:0%`）的 basis 归一。
///
/// 真机症状：naive 下拉只有快捷键落墨、菜单项标签整片隐身，面板量宽 92（= 前缀
/// 28 + 后缀 64），行内标签却按内容 127 画——盒与内容不符，`overflow:hidden` 的
/// `.mi-label` 拿到 0 宽。
///
/// 根因在 taffy 的**内在尺寸（max-content / min-content）测量**：`flex-basis` 是
/// 确定长度时，该项的内在贡献就取这个确定值（0），于是「宽度 auto + 绝对定位」的
/// shrink-to-fit 浮层（naive 的 dropdown / popover / select 全是这个形状）量出的
/// 容器宽**不含**任何 `flex:1 1 0` 子项的内容。CSS 弹性盒规范与 Chrome 相反：
/// 在 indefinite 约束下测量时，可增长项按**内容宽**贡献。
///
/// 这里把 grow>0 的 0 basis 记成 auto：内在测量拿到内容宽（浮层被撑到正确的
/// shrink-to-fit 宽）；定宽容器里终值不变——basis 0 时项 = 容器 − 不可缩兄弟，
/// basis auto 时项 = 内容 + (容器 − 内容 − 不可缩兄弟)，两式相等。
fn grow_basis(s: &Style) -> Option<style::Dim> {
    let grow = s.flex_grow.unwrap_or(0.0);
    if grow <= 0.0 {
        return s.flex_basis;
    }
    match s.flex_basis {
        Some(style::Dim::Px(0.0)) | Some(style::Dim::Percent(0.0)) | None => None,
        other => other,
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

fn map_items_align(a: ItemsAlign) -> taffy::AlignItems {
    match a {
        ItemsAlign::Stretch => taffy::AlignItems::STRETCH,
        ItemsAlign::Center => taffy::AlignItems::CENTER,
        ItemsAlign::FlexStart => taffy::AlignItems::FLEX_START,
        ItemsAlign::FlexEnd => taffy::AlignItems::FLEX_END,
    }
}

fn map_content_align(a: ContentAlign) -> taffy::AlignContent {
    match a {
        ContentAlign::FlexStart => taffy::AlignContent::FLEX_START,
        ContentAlign::Center => taffy::AlignContent::CENTER,
        ContentAlign::FlexEnd => taffy::AlignContent::FLEX_END,
        ContentAlign::SpaceBetween => taffy::AlignContent::SPACE_BETWEEN,
        ContentAlign::SpaceAround => taffy::AlignContent::SPACE_AROUND,
        ContentAlign::Stretch => taffy::AlignContent::STRETCH,
    }
}

fn map_grid_template(
    list: Option<&[style::GridTemplateComponent]>,
) -> Vec<taffy::GridTemplateComponent<String>> {
    let Some(list) = list else { return Vec::new() };
    list.iter()
        .map(|c| match c {
            style::GridTemplateComponent::Single(t) => {
                taffy::GridTemplateComponent::Single(map_grid_track(t))
            }
            style::GridTemplateComponent::Repeat(count, tracks) => {
                taffy::GridTemplateComponent::Repeat(taffy::GridTemplateRepetition {
                    count: match count {
                        style::GridRepeat::AutoFill => taffy::RepetitionCount::AutoFill,
                        style::GridRepeat::AutoFit => taffy::RepetitionCount::AutoFit,
                        style::GridRepeat::Count(n) => taffy::RepetitionCount::Count(*n),
                    },
                    tracks: tracks.iter().map(map_grid_track).collect(),
                    line_names: Vec::new(),
                })
            }
        })
        .collect()
}

fn map_grid_track(t: &style::GridTrack) -> taffy::TrackSizingFunction {
    taffy::TrackSizingFunction { min: map_min_track(t.min), max: map_max_track(t.max) }
}

fn map_min_track(t: style::GridTrackSize) -> taffy::MinTrackSizingFunction {
    use style::GridTrackSize as G;
    match t {
        G::Px(v) => taffy::MinTrackSizingFunction::length(v),
        G::Percent(p) => taffy::MinTrackSizingFunction::percent(p),
        // `fr` / `fit-content` 的下限按 CSS 语义都是 auto（`1fr` = `minmax(auto, 1fr)`）
        G::Fr(_) | G::Auto | G::FitContent(_) => taffy::MinTrackSizingFunction::auto(),
        G::MinContent => taffy::MinTrackSizingFunction::min_content(),
        G::MaxContent => taffy::MinTrackSizingFunction::max_content(),
    }
}

fn map_max_track(t: style::GridTrackSize) -> taffy::MaxTrackSizingFunction {
    use style::GridTrackSize as G;
    match t {
        G::Px(v) => taffy::MaxTrackSizingFunction::length(v),
        G::Percent(p) => taffy::MaxTrackSizingFunction::percent(p),
        G::Fr(f) => taffy::MaxTrackSizingFunction::fr(f),
        G::Auto => taffy::MaxTrackSizingFunction::auto(),
        // 作上限时 `min-content` 按规范退化为 `max-content`
        G::MinContent | G::MaxContent => taffy::MaxTrackSizingFunction::max_content(),
        G::FitContent(limit) => taffy::MaxTrackSizingFunction::fit_content_px(limit),
    }
}

/// `grid-template-areas` → taffy 区域表（行/列数按模板**含空单元**的完整尺寸）。
///
/// CSS 要求同名区域为矩形；非矩形输入不拒绝，取同名格的**最小包围盒**
/// （浏览器对非矩形模板同样按包围盒定位）。
fn map_grid_areas(
    rows: Option<&[Vec<Option<String>>]>,
) -> Option<taffy::GridTemplateAreas<String>> {
    let rows = rows?;
    let row_count = rows.len();
    let column_count = rows.iter().map(Vec::len).max().unwrap_or(0);
    if row_count == 0 || column_count == 0 {
        return None;
    }
    // (名称, (r0, r1, c0, c1))：闭区间，0 基
    let mut names: Vec<(&str, (u16, u16, u16, u16))> = Vec::new();
    for (r, row) in rows.iter().enumerate() {
        for (c, cell) in row.iter().enumerate() {
            let Some(name) = cell.as_deref() else { continue };
            match names.iter_mut().find(|(n, _)| *n == name) {
                Some((_, b)) => {
                    b.0 = b.0.min(r as u16);
                    b.1 = b.1.max(r as u16);
                    b.2 = b.2.min(c as u16);
                    b.3 = b.3.max(c as u16);
                }
                None => names.push((name, (r as u16, r as u16, c as u16, c as u16))),
            }
        }
    }
    let areas = names
        .into_iter()
        .map(|(name, (r0, r1, c0, c1))| taffy::GridTemplateArea {
            name: name.to_string(),
            // 区域线号是 1 基：第 r 行占 (r+1 .. r+2) 两条线
            row_start: r0 + 1,
            row_end: r1 + 2,
            column_start: c0 + 1,
            column_end: c1 + 2,
        })
        .collect();
    Some(taffy::GridTemplateAreas {
        areas,
        row_count: row_count as u16,
        column_count: column_count as u16,
    })
}

/// 单轴的网格定位：显式 `grid-row`/`grid-column` 优先，否则按 `grid-area` 名称
/// （taffy 会把区域名解析成 `<name>-start`/`<name>-end` 命名线）。
fn grid_placement_axis(
    area: Option<&str>,
    explicit: Option<[style::GridLine; 2]>,
) -> taffy::Line<taffy::GridPlacement<String>> {
    if let Some(pair) = explicit {
        return taffy::Line {
            start: map_grid_placement(pair[0]),
            end: map_grid_placement(pair[1]),
        };
    }
    if let Some(name) = area {
        return taffy::Line {
            start: taffy::GridPlacement::NamedLine(name.to_string(), 1),
            end: taffy::GridPlacement::NamedLine(name.to_string(), -1),
        };
    }
    taffy::Line { start: taffy::GridPlacement::Auto, end: taffy::GridPlacement::Auto }
}

fn map_grid_placement(line: style::GridLine) -> taffy::GridPlacement<String> {
    match line {
        style::GridLine::Auto => taffy::GridPlacement::Auto,
        // taffy 的 GridLine 类型不公开，走官方 `line()` 助手构造
        style::GridLine::Line(i) => taffy::style_helpers::line(i),
        style::GridLine::Span(n) => taffy::GridPlacement::Span(n),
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

    /// 浮层几何回传的单位口径：JS 侧 Follower 把位移写成行内 `translate(Npx)`，
    /// 下一轮解析 `scale_all(dpi)` 会再乘一次 DPI ⇒ 给物理像素等于放大两次。
    /// 因此 rects/视口必须按 dpi 归一成 **CSS 逻辑像素**。
    #[test]
    fn rects_json_reports_logical_pixels_at_dpi() {
        // 模拟 200% DPI 的已缩放布局：样式 Px 经 `scale_all(2)` 后，面板的
        // 200×100 逻辑声明在 taffy 里就是 400×200 物理像素。
        let raw = [
            "c\x1f1\x1fROOT",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1fpanel",
            "y\x1f2\x1fmargin-left\x1f100px",
            "y\x1f2\x1fmargin-top\x1f50px",
            "y\x1f2\x1fwidth\x1f400px",
            "y\x1f2\x1fheight\x1f200px",
        ]
        .join("\x1e");
        let mut tree = Tree::new();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 1600.0, 1200.0).expect("layout");
        let r = layout.rects.get(&2).copied().expect("panel rect");
        assert_eq!((r.x, r.y, r.w, r.h), (100.0, 50.0, 400.0, 200.0));

        let physical = layout.rects_json(1600.0, 1200.0);
        let logical = layout.rects_json_at(1600.0, 1200.0, 2.0);
        // 旧口径（--vline 链路 dpi=1，物理即逻辑）逐字节不变
        assert!(
            physical.starts_with(r#"{"w":1600,"h":1200,"rects":{"#),
            "rects_json 仍按 1:1 输出：{physical}"
        );
        assert!(
            physical.contains(r#""2":[100.00,50.00,400.00,200.00]"#),
            "rects_json 未变：{physical}"
        );
        // 新口径：视口与 rect 一同除以 dpi
        assert!(
            logical.starts_with(r#"{"w":800,"h":600,"rects":{"#),
            "视口要按 dpi 归一：{logical}"
        );
        assert!(
            logical.contains(r#""2":[50.00,25.00,200.00,100.00]"#),
            "rect 要按 dpi 归一：{logical}"
        );
        // 非法 dpi 不得把几何变成 NaN/0
        assert_eq!(layout.rects_json_at(1600.0, 1200.0, 0.0), physical);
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
    fn raised_stack_order_is_total_and_inner_subtree_wins_over_sibling() {
        // 提升层清单的排序键必须**自反/反对称/传递**。旧口径把「祖先画在后代之下」
        // 与「z-index 大者在上」两套规则并列写进同一个比较器，于是
        // A(z=2000，祖先) > C(z=1000，无关) > B(A 的后代，z=10) > A 成环：
        // 超过 20 个提升层时 slice::sort 当场 panic
        // （真机症状 = `--shot-app-full` 跑到某帧整个线程崩，
        //  「user-provided comparison function does not correctly implement a total order」），
        // 少于一半时不报panic、只是**顺序随机**——浮层点了没反应就是这么来的。
        // 现口径：先比「最外层提升根」的 (z, DFS 序)，同根之内按 DFS 序倒排（后代在前），
        // 键全为整数 ⇒ 必为全序；顺带修对一件事——A 的整个子树都在 C 之上，
        // 旧口径里 B 却因自身 z 小而排到 C 后面。
        let mut ops = vec![
            "c\x1f1\x1fROOT".to_string(),
            "y\x1f1\x1fwidth\x1f600px".to_string(),
            "y\x1f1\x1fheight\x1f600px".to_string(),
            // 2 = 外层浮层根（z=2000，占 400x400）
            "i\x1f2\x1f1\x1f-".to_string(),
            "c\x1f2\x1foverlay".to_string(),
            "y\x1f2\x1fposition\x1fabsolute".to_string(),
            "y\x1f2\x1ftop\x1f0px".to_string(),
            "y\x1f2\x1fleft\x1f0px".to_string(),
            "y\x1f2\x1fwidth\x1f400px".to_string(),
            "y\x1f2\x1fheight\x1f400px".to_string(),
            "y\x1f2\x1fz-index\x1f2000".to_string(),
            // 3 = 与外层根无关的同级浮层（z=1000），与下面的 4 有重叠区
            "i\x1f3\x1f1\x1f-".to_string(),
            "c\x1f3\x1fsibling".to_string(),
            "y\x1f3\x1fposition\x1fabsolute".to_string(),
            "y\x1f3\x1ftop\x1f60px".to_string(),
            "y\x1f3\x1fleft\x1f60px".to_string(),
            "y\x1f3\x1fwidth\x1f60px".to_string(),
            "y\x1f3\x1fheight\x1f60px".to_string(),
            "y\x1f3\x1fz-index\x1f1000".to_string(),
            // 4 = 外层浮层**之内**的提升层（z=10）：绝对坐标 = 20,20 起（父层从 0,0）
            "i\x1f4\x1f2\x1f-".to_string(),
            "c\x1f4\x1finner".to_string(),
            "y\x1f4\x1fposition\x1fabsolute".to_string(),
            "y\x1f4\x1ftop\x1f20px".to_string(),
            "y\x1f4\x1fleft\x1f20px".to_string(),
            "y\x1f4\x1fwidth\x1f60px".to_string(),
            "y\x1f4\x1fheight\x1f60px".to_string(),
            "y\x1f4\x1fz-index\x1f10".to_string(),
        ];
        // 24 个互不相干的提升层把总数推过 20——短表走插入sort，比较器不传递也不报，
        // 只有长表才走会自检的那条路径。
        //
        // 口径边界（诚实记账）：本用例锁的是**语义**（内层子树压过同级浮层、后代排在
        // 祖先之前）。把它退回旧的「祖先规则 + z 规则并列」写法，此处排序结果未必翻
        // ——比较器不自传递的**崩溃**要靠表序恰好走到那条分支才发生，实测的真机证据是
        // `--shot-app-full` 在设置弹窗那帧 panic（见本文件所在提交说明），不是这条单测。
        for i in 0..24u32 {
            let id = 100 + i;
            ops.push(format!("i\x1f{id}\x1f1\x1f-"));
            ops.push(format!("c\x1f{id}\x1fnoise"));
            ops.push(format!("y\x1f{id}\x1fposition\x1fabsolute"));
            ops.push(format!("y\x1f{id}\x1ftop\x1f{}px", 20 + i * 20));
            ops.push(format!("y\x1f{id}\x1fleft\x1f450px"));
            ops.push(format!("y\x1f{id}\x1fwidth\x1f8px"));
            ops.push(format!("y\x1f{id}\x1fheight\x1f8px"));
            ops.push(format!("y\x1f{id}\x1fz-index\x1f1"));
        }
        let mut tree = Tree::new();
        tree.replay(&parse_ops(&ops.join("\x1e")));
        let layout = VLayout::build(&tree, 600.0, 600.0).expect("layout");
        // 重叠点：外层根（z=2000）的**整棵子树**都在同级浮层（z=1000）之上 ⇒ 命中 4
        assert_eq!(layout.hit_test_deep(&tree, 70.0, 70.0), Some(4));
        // 只落在外层根里（4 之外）→ 外层根本身
        assert_eq!(layout.hit_test_deep(&tree, 350.0, 350.0), Some(2));
        // 只落在同级浮层里（4 与 2 之外）→ 仍命中外层根 2：A 的 z=2000 压过 3 的
        // z=1000，整片矩形都在它上面，命中同口径。
        assert_eq!(layout.hit_test_deep(&tree, 115.0, 115.0), Some(2));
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
    fn zero_size_raised_shell_still_hits_overlay_child() {
        // 与上一条配成一对：命中豁免**只给零尺寸定位壳**（vueuc 的
        // `.v-binder-follower-container` = `height:0` + 正 z-index）。壳自身
        // 不可见，但 CSS overflow 默认可见，浮层的盒在子节点上——不豁免子树
        // 就永远 miss（下拉/气泡点哪都没反应）。
        let raw = [
            "c\x1f1\x1fROOT",
            "y\x1f1\x1fwidth\x1f400px",
            "y\x1f1\x1fheight\x1f300px",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1fOVL",
            "y\x1f2\x1fposition\x1fabsolute",
            "y\x1f2\x1ftop\x1f0px",
            "y\x1f2\x1fleft\x1f0px",
            "y\x1f2\x1fwidth\x1f400px",
            "y\x1f2\x1fheight\x1f0px",
            "y\x1f2\x1fz-index\x1f2000",
            "i\x1f3\x1f2\x1f-",
            "c\x1f3\x1fmenu",
            "p\x1f3\x1fonClick\x1f-",
            "y\x1f3\x1fposition\x1fabsolute",
            "y\x1f3\x1ftop\x1f60px",
            "y\x1f3\x1fleft\x1f40px",
            "y\x1f3\x1fwidth\x1f120px",
            "y\x1f3\x1fheight\x1f80px",
            "y\x1f3\x1fbackground\x1f#ff0000",
        ]
        .join("\x1e");
        let mut tree = Tree::new();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 400.0, 300.0).expect("layout");
        // 落点在壳（height:0）之外、菜单盒之内 → 仍须命中浮层子项
        assert_eq!(layout.hit_test(&tree, 80.0, 100.0), Some(3));
        assert_eq!(layout.hit_test_deep(&tree, 80.0, 100.0), Some(3));
        // 壳与菜单之外 → 不命中（提升层不吞全屏点击）
        assert_eq!(layout.hit_test(&tree, 300.0, 200.0), None);
    }

    #[test]
    fn zero_size_raised_shell_does_not_claim_points_outside_it() {
        // 上一条的**另一半**：豁免只用于「穿过壳去命中其后代」，壳自身不得充当
        // 命中结果。vueuc 的 `.v-binder-follower-container` 恒 `height:0` 且带
        // 递增的行内 `z-index:2000+` ⇒ 它永远是「最上的提升层」，一旦壳自己算
        // 命中，**全屏任意落点**都归它。真机症状：悬停链变成 `[根…nav, 壳]`，
        // 菜单标题永远收不到 `mouseenter`（悬停不开），表单点不中（焦点与
        // 合成输入全断）——而浅命中因为要求 `clickable` 恰好躲过这一劫。
        let raw = [
            "c\x1f1\x1fROOT",
            "y\x1f1\x1fwidth\x1f400px",
            "y\x1f1\x1fheight\x1f300px",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1fbutton",
            "p\x1f2\x1fonClick\x1f-",
            "p\x1f2\x1fonMouseenter\x1f-",
            "y\x1f2\x1fwidth\x1f60px",
            "y\x1f2\x1fheight\x1f32px",
            "i\x1f3\x1f1\x1f-",
            "c\x1f3\x1fdiv",
            "y\x1f3\x1fposition\x1fabsolute",
            "y\x1f3\x1ftop\x1f0px",
            "y\x1f3\x1fleft\x1f0px",
            "y\x1f3\x1fwidth\x1f400px",
            "y\x1f3\x1fheight\x1f0px",
            "y\x1f3\x1fz-index\x1f2005",
        ]
        .join("\x1e");
        let mut tree = Tree::new();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 400.0, 300.0).expect("layout");
        assert_eq!(layout.hit_test(&tree, 30.0, 16.0), Some(2), "浅命中须落到标题钮");
        assert_eq!(
            layout.hit_test_deep(&tree, 30.0, 16.0),
            Some(2),
            "深命中（hover/表单）须落到标题钮，不得被零尺寸壳吞掉"
        );
        // 既不在壳也不在按钮里 → 归常规流的根
        assert_eq!(layout.hit_test_deep(&tree, 200.0, 200.0), Some(1));
    }

    #[test]
    fn pointer_events_none_overlay_lets_the_sibling_win() {
        // naive 的下拉选项**不是**一行一个盒，而是一行两个兄弟：
        // `.n-dropdown-option-body`（挂 mouseenter/click，`handleMouseEnter` 靠它
        // 把本行标成 `--pending`，二级菜单才会挂出来）+
        // `.n-dropdown-offset-container`（`position:absolute` 铺满整行、
        // `pointer-events:none`，子节点是二级菜单本体，自己用 `pointer-events:all`
        // 重新开启）。引擎此前完全不认 `pointer-events` ⇒ 最深的命中永远是那个
        // 透明覆盖层，`mouseenter` 派不到 body → 悬停不展开、二级菜单点不中。
        let raw = [
            "c\x1f1\x1fROOT",
            "y\x1f1\x1fwidth\x1f400px",
            "y\x1f1\x1fheight\x1f300px",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1fmenu",
            "y\x1f2\x1fposition\x1fabsolute",
            "y\x1f2\x1ftop\x1f60px",
            "y\x1f2\x1fleft\x1f20px",
            "y\x1f2\x1fwidth\x1f200px",
            "y\x1f2\x1fheight\x1f32px",
            "y\x1f2\x1fz-index\x1f2000",
            "i\x1f3\x1f2\x1f-",
            "c\x1f3\x1foption",
            "y\x1f3\x1fposition\x1frelative",
            "y\x1f3\x1fwidth\x1f200px",
            "y\x1f3\x1fheight\x1f32px",
            "i\x1f4\x1f3\x1f-",
            "c\x1f4\x1fbody",
            "p\x1f4\x1fonClick\x1f-",
            "p\x1f4\x1fonMouseenter\x1f-",
            "y\x1f4\x1fwidth\x1f200px",
            "y\x1f4\x1fheight\x1f32px",
            "i\x1f5\x1f3\x1f-",
            "c\x1f5\x1foffset",
            "p\x1f5\x1fonClick\x1f-",
            "y\x1f5\x1fposition\x1fabsolute",
            "y\x1f5\x1ftop\x1f-4px",
            "y\x1f5\x1fleft\x1f0px",
            "y\x1f5\x1fwidth\x1f200px",
            "y\x1f5\x1fheight\x1f40px",
            "y\x1f5\x1fpointer-events\x1fnone",
            "i\x1f6\x1f5\x1f-",
            "c\x1f6\x1fsubmenu",
            "p\x1f6\x1fonClick\x1f-",
            "y\x1f6\x1fposition\x1fabsolute",
            "y\x1f6\x1ftop\x1f0px",
            "y\x1f6\x1fleft\x1f200px",
            "y\x1f6\x1fwidth\x1f100px",
            "y\x1f6\x1fheight\x1f60px",
            "y\x1f6\x1fpointer-events\x1fall",
        ]
        .join("\x1e");
        let mut tree = Tree::new();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 400.0, 300.0).expect("layout");
        // 覆盖层与 body 重叠处：两者都得是 body
        let body = *layout.rects.get(&4).expect("body rect");
        let (bx, by) = (body.x + body.w / 2.0, body.y + body.h / 2.0);
        assert_eq!(layout.hit_test_deep(&tree, bx, by), Some(4), "透明覆盖层不得抢走悬停/点击目标");
        assert_eq!(layout.hit_test(&tree, bx, by), Some(4));
        // 子菜单用 `all` 重新开启 → 覆盖层里的这块仍可达（二级菜单能点进）
        let sub = *layout.rects.get(&6).expect("submenu rect");
        let (sx, sy) = (sub.x + sub.w / 2.0, sub.y + sub.h / 2.0);
        assert_eq!(layout.hit_test_deep(&tree, sx, sy), Some(6));
        assert_eq!(layout.hit_test(&tree, sx, sy), Some(6));
        // 只落在透明层自身（body/子菜单之外）：它自己挂了 onClick 也不作命中
        let off = *layout.rects.get(&5).expect("offset rect");
        let (ox, oy) = (off.x + off.w / 2.0, off.y + 2.0);
        assert_eq!(layout.hit_test(&tree, ox, oy), None, "pointer-events:none 的节点自身永不当选");
        assert_eq!(layout.hit_test_deep(&tree, ox, oy), Some(1));
    }

    #[test]
    fn disabled_node_only_blocks_points_inside_it() {
        // dfs 不按父盒剪枝（浮层子树要能越出 `height:0` 的宿主壳），于是
        // `disabled` 的判定**必须**在「落点在本盒里」之后。写在递归之前时，
        // 树里任何一个远处的禁用控件会把经过它父盒的每次命中判成 Blocked
        // （真机 = 菜单标题点不开，`hit_test` 返回 None）。
        let raw = [
            "c\x1f1\x1fROOT",
            "y\x1f1\x1fwidth\x1f400px",
            "y\x1f1\x1fheight\x1f300px",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1fbutton",
            "p\x1f2\x1fonClick\x1f-",
            "y\x1f2\x1fwidth\x1f60px",
            "y\x1f2\x1fheight\x1f32px",
            "i\x1f3\x1f1\x1f-",
            "c\x1f3\x1fpanel",
            "y\x1f3\x1fwidth\x1f400px",
            "y\x1f3\x1fheight\x1f200px",
            "i\x1f4\x1f3\x1f-",
            "c\x1f4\x1fdiv",
            "p\x1f4\x1fdisabled\x1ftrue",
            "y\x1f4\x1fwidth\x1f100px",
            "y\x1f4\x1fheight\x1f30px",
        ]
        .join("\x1e");
        let mut tree = Tree::new();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 400.0, 300.0).expect("layout");
        // (30,16) 在禁用盒之外（禁用钮在它父盒的流内下方）
        assert_eq!(
            layout.hit_test(&tree, 30.0, 16.0),
            Some(2),
            "禁用节点在落点之外 ⇒ 不得阻断别的命中"
        );
        // 落在禁用盒里 ⇒ 仍然阻断（浏览器语义：禁用控件不可点）
        assert_eq!(layout.hit_test(&tree, 50.0, 60.0), None);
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

    /// `repeat(3, 1fr)`：三条等宽轨道按容器宽均分（taffy grid 接线的最小证据）。
    #[test]
    fn grid_repeat_fr_splits_width_evenly() {
        let raw = [
            "c\x1f1\x1fROOT",
            "y\x1f1\x1fdisplay\x1fgrid",
            "y\x1f1\x1fwidth\x1f300px",
            "y\x1f1\x1fheight\x1f100px",
            "y\x1f1\x1fgrid-template-columns\x1frepeat(3, 1fr)",
            "i\x1f2\x1f1\x1f-", "c\x1f2\x1fdiv",
            "i\x1f3\x1f1\x1f-", "c\x1f3\x1fdiv",
            "i\x1f4\x1f1\x1f-", "c\x1f4\x1fdiv",
        ]
        .join("\x1e");
        let mut tree = Tree::new();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 300.0, 100.0).expect("layout");
        let (a, b, c) = (layout.rects[&2], layout.rects[&3], layout.rects[&4]);
        assert!((a.w - 100.0).abs() < 0.5, "首列 100px，实际 {}", a.w);
        assert!((b.w - 100.0).abs() < 0.5, "次列 100px，实际 {}", b.w);
        assert!((c.w - 100.0).abs() < 0.5, "末列 100px，实际 {}", c.w);
        assert_eq!((a.x, b.x, c.x), (0.0, 100.0, 200.0));
    }

    /// NFormItem 左标签布局的完整语义：`"label blank" "label feedback"` 模板下
    /// 标签占左列并纵跨两行，控件与反馈同在右列上下排布。
    #[test]
    fn grid_named_areas_place_form_item_children() {
        let raw = [
            "c\x1f1\x1fROOT",
            "y\x1f1\x1fdisplay\x1fblock",
            "y\x1f1\x1fwidth\x1f300px",
            "y\x1f1\x1fheight\x1f200px",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1fdiv",
            "y\x1f2\x1fdisplay\x1fgrid",
            "y\x1f2\x1fwidth\x1f300px",
            "y\x1f2\x1fheight\x1f200px",
            "y\x1f2\x1fgrid-template-areas\x1f\"label blank\"  \"label feedback\"",
            "y\x1f2\x1fgrid-template-columns\x1fauto minmax(0, 1fr)",
            "y\x1f2\x1fgrid-template-rows\x1fauto 1fr",
            "i\x1f3\x1f2\x1f-", "c\x1f3\x1fdiv",
            "y\x1f3\x1fgrid-area\x1flabel", "s\x1f3\x1fName",
            "i\x1f4\x1f2\x1f-", "c\x1f4\x1fdiv",
            "y\x1f4\x1fgrid-area\x1fblank", "s\x1f4\x1fvalue",
            "i\x1f5\x1f2\x1f-", "c\x1f5\x1fdiv",
            "y\x1f5\x1fgrid-area\x1ffeedback", "s\x1f5\x1ferror",
        ]
        .join("\x1e");
        let mut tree = Tree::new();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 300.0, 200.0).expect("layout");
        let label = layout.rects[&3];
        let blank = layout.rects[&4];
        let feedback = layout.rects[&5];

        assert!(label.w > 0.0, "标签列按内容定宽，不能塌成 0");
        assert_eq!(label.x, 0.0, "label 在左列");
        assert_eq!(blank.x, label.w, "blank 在右列（auto 列之后）");
        assert_eq!(feedback.x, blank.x, "feedback 与 blank 同列");
        assert_eq!(blank.y, 0.0, "blank 首行");
        assert!(
            feedback.y >= blank.y + blank.h,
            "feedback 在 blank 下一行（blank 底 {}, feedback 顶 {}）",
            blank.y + blank.h,
            feedback.y
        );
        assert!(
            (label.h - 200.0).abs() < 0.5,
            "label 纵跨两行（stretch），实际高 {}",
            label.h
        );
    }

    /// 表格两遍布局：`<colgroup><col width>` 声明化成列宽，声明总和小于表宽时
    /// 整体等比放大；**表头与表体是两张独立 `<table>`**（naive NDataTable 的
    /// flex-height 档位），同一声明必须推出同一组列宽，否则表头与数据错位。
    #[test]
    fn table_colgroup_widths_align_header_and_body_tables() {
        let raw = [
            "c\x1f1\x1fROOT",
            "y\x1f1\x1fdisplay\x1fblock",
            "y\x1f1\x1fwidth\x1f400px", "y\x1f1\x1fheight\x1f200px",
            // 表头：独立 <table>
            "i\x1f2\x1f1\x1f-", "c\x1f2\x1ftable", "y\x1f2\x1fwidth\x1f400px",
            "i\x1f3\x1f2\x1f-", "c\x1f3\x1fcolgroup",
            "i\x1f4\x1f3\x1f-", "c\x1f4\x1fcol", "y\x1f4\x1fwidth\x1f100px",
            "i\x1f5\x1f3\x1f-", "c\x1f5\x1fcol", "y\x1f5\x1fwidth\x1f200px",
            "i\x1f6\x1f2\x1f-", "c\x1f6\x1fthead",
            "i\x1f7\x1f6\x1f-", "c\x1f7\x1ftr",
            "i\x1f8\x1f7\x1f-", "c\x1f8\x1fth", "s\x1f8\x1fName",
            "i\x1f9\x1f7\x1f-", "c\x1f9\x1fth", "s\x1f9\x1fValue",
            // 表体：另一张独立 <table>，同一组 <col> 声明
            "i\x1f10\x1f1\x1f-", "c\x1f10\x1ftable", "y\x1f10\x1fwidth\x1f400px",
            "i\x1f11\x1f10\x1f-", "c\x1f11\x1fcolgroup",
            "i\x1f12\x1f11\x1f-", "c\x1f12\x1fcol", "y\x1f12\x1fwidth\x1f100px",
            "i\x1f13\x1f11\x1f-", "c\x1f13\x1fcol", "y\x1f13\x1fwidth\x1f200px",
            "i\x1f14\x1f10\x1f-", "c\x1f14\x1ftbody",
            "i\x1f15\x1f14\x1f-", "c\x1f15\x1ftr",
            "i\x1f16\x1f15\x1f-", "c\x1f16\x1ftd", "s\x1f16\x1falpha",
            "i\x1f17\x1f15\x1f-", "c\x1f17\x1ftd", "s\x1f17\x1f1",
        ]
        .join("\x1e");
        let mut tree = Tree::new();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 400.0, 200.0).expect("layout");

        // colgroup/col 只是声明，不进布局
        for id in [3u32, 4, 5, 11, 12, 13] {
            assert!(!layout.rects.contains_key(&id), "col#{id} 不应有布局盒");
        }
        let th_a = layout.rects[&8];
        let th_b = layout.rects[&9];
        let td_a = layout.rects[&16];
        let td_b = layout.rects[&17];
        // 100:200 声明在 400 宽表里等比放到 133.33 / 266.67
        assert!(th_a.w > 0.0 && th_b.w > 0.0, "{th_a:?} {th_b:?}");
        assert!((th_a.w + th_b.w - 400.0).abs() < 1.0, "两列撑满表宽：{}", th_a.w + th_b.w);
        assert!((th_b.w / th_a.w - 2.0).abs() < 0.02, "列宽保持 1:2 声明比例");
        assert_eq!(th_b.x, th_a.x + th_a.w, "第二列紧接第一列");
        // 两表同列等宽、同 x —— 表头与数据不错位
        assert!((td_a.w - th_a.w).abs() < 0.5, "表体首列 {} vs 表头 {}", td_a.w, th_a.w);
        assert!((td_b.w - th_b.w).abs() < 0.5, "表体次列 {} vs 表头 {}", td_b.w, th_b.w);
        assert_eq!((td_a.x, td_b.x), (th_a.x, th_b.x), "两表列起点一致");
    }

    /// 无 `<col>` 声明时按首行单元格宽度定列（table-layout:fixed 语义），
    /// 后续行即使内容更宽也保持同列等宽。
    #[test]
    fn table_first_row_widths_fix_columns_for_later_rows() {
        let raw = [
            "c\x1f1\x1fROOT",
            "y\x1f1\x1fwidth\x1f320px", "y\x1f1\x1fheight\x1f120px",
            "i\x1f2\x1f1\x1f-", "c\x1f2\x1ftable", "y\x1f2\x1fwidth\x1f240px",
            "i\x1f3\x1f2\x1f-", "c\x1f3\x1ftbody",
            "i\x1f4\x1f3\x1f-", "c\x1f4\x1ftr",
            "i\x1f5\x1f4\x1f-", "c\x1f5\x1ftd", "y\x1f5\x1fwidth\x1f80px", "s\x1f5\x1fID",
            "i\x1f6\x1f4\x1f-", "c\x1f6\x1ftd", "y\x1f6\x1fwidth\x1f160px", "s\x1f6\x1fTitle",
            "i\x1f7\x1f3\x1f-", "c\x1f7\x1ftr",
            "i\x1f8\x1f7\x1f-", "c\x1f8\x1ftd", "s\x1f8\x1fa very long body cell content",
            "i\x1f9\x1f7\x1f-", "c\x1f9\x1ftd", "s\x1f9\x1fshort",
        ]
        .join("\x1e");
        let mut tree = Tree::new();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 320.0, 120.0).expect("layout");
        let (h1, h2) = (layout.rects[&5], layout.rects[&6]);
        let (b1, b2) = (layout.rects[&8], layout.rects[&9]);
        assert!((h1.w - 80.0).abs() < 0.5 && (h2.w - 160.0).abs() < 0.5, "{h1:?} {h2:?}");
        assert_eq!(b1.x, h1.x, "第二行首列与首行对齐");
        assert_eq!(b2.x, h2.x, "第二行次列与首行对齐");
        assert!((b1.w - h1.w).abs() < 0.5, "内容更宽也不撑开列宽：{} vs {}", b1.w, h1.w);
        assert!((b2.w - h2.w).abs() < 0.5, "次列同样固定：{} vs {}", b2.w, h2.w);
    }

    #[test]
    fn grid_place_items_centers_child_both_axes() {
        // `display:grid` + `place-items:center` 与 flex 的 `align-items/justify-content:center`
        // 必须给出同一结果。回归的是 `to_taffy_style` 曾对所有容器强塞
        // `justify_content: Some(FLEX_START)`：网格的缺省是 `normal`（隐式 auto 轨道先
        // 撑满容器），塞 flex-start 会让轨道塌成内容宽、项贴左 ⇒ 图标只纵向居中。
        let raw = [
            "c\x1f1\x1fROOT",
            "y\x1f1\x1fdisplay\x1fgrid",
            "y\x1f1\x1fwidth\x1f30px",
            "y\x1f1\x1fheight\x1f30px",
            "y\x1f1\x1fplace-items\x1fcenter",
            "i\x1f2\x1f1\x1f-", "c\x1f2\x1fsvg",
            "y\x1f2\x1fwidth\x1f14px", "y\x1f2\x1fheight\x1f14px",
        ]
        .join("\x1e");
        let mut tree = Tree::new();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 30.0, 30.0).expect("layout");
        let g = layout.rects[&2];
        assert!(
            (g.x - 8.0).abs() < 0.5 && (g.y - 8.0).abs() < 0.5,
            "grid place-items:center 应双轴居中，实测 {g:?}"
        );

        let raw_flex = [
            "c\x1f1\x1fROOT",
            "y\x1f1\x1fdisplay\x1fflex",
            "y\x1f1\x1fwidth\x1f30px",
            "y\x1f1\x1fheight\x1f30px",
            "y\x1f1\x1falign-items\x1fcenter",
            "y\x1f1\x1fjustify-content\x1fcenter",
            "i\x1f2\x1f1\x1f-", "c\x1f2\x1fsvg",
            "y\x1f2\x1fwidth\x1f14px", "y\x1f2\x1fheight\x1f14px",
        ]
        .join("\x1e");
        let mut tree2 = Tree::new();
        tree2.replay(&parse_ops(&raw_flex));
        let layout2 = VLayout::build(&tree2, 30.0, 30.0).expect("layout");
        let f = layout2.rects[&2];
        assert!(
            (f.x - 8.0).abs() < 0.5 && (f.y - 8.0).abs() < 0.5,
            "flex 双轴居中基准，实测 {f:?}"
        );
        assert!((g.x - f.x).abs() < 0.5 && (g.y - f.y).abs() < 0.5, "两族中心必须一致");
    }

    #[test]
    fn grid_declared_justify_content_still_applies() {
        // 缺省改 None 不能把显式声明一起吞掉：`justify-content: center` 在多列轨道
        // （总宽 < 容器）时仍要把整块轨道组居中。
        let raw = [
            "c\x1f1\x1fROOT",
            "y\x1f1\x1fdisplay\x1fgrid",
            "y\x1f1\x1fwidth\x1f30px",
            "y\x1f1\x1fgrid-template-columns\x1f10px",
            "y\x1f1\x1fjustify-content\x1fcenter",
            "i\x1f2\x1f1\x1f-", "c\x1f2\x1fdiv",
            "y\x1f2\x1fwidth\x1f10px", "y\x1f2\x1fheight\x1f10px",
        ]
        .join("\x1e");
        let mut tree = Tree::new();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 30.0, 30.0).expect("layout");
        let r = layout.rects[&2];
        assert!((r.x - 10.0).abs() < 0.5, "显式 justify-content:center 仍生效，实测 {r:?}");
    }

    #[test]
    fn shrink_to_fit_float_sizes_row_by_content_not_basis() {
        // naive 浮层（下拉/popover/select）的宽度全是「auto + position:absolute」=
        // CSS shrink-to-fit，而行内标签是 `flex:1 1 0`（basis 0 + grow 1）。真机实测：
        // 面板量出 92（= 前缀 28 + 后缀 64，标签按 basis 记 0），标签盒却是 127（内容宽），
        // 二者不符 ⇒ 标签 overflow:hidden 盒宽 0 ⇒ 菜单只剩快捷键、文字全部隐身。
        // 浏览器口径：行宽 = 28 + 120（内容） + 64 = 212，标签 = 120。
        let raw = [
            "c\x1f1\x1fROOT",
            "y\x1f1\x1fwidth\x1f800px",
            "y\x1f1\x1fheight\x1f600px",
            // follower 壳（vueuc 两层 abspos，无 inset，靠 transform 定位）
            "i\x1f2\x1f1\x1f-", "c\x1f2\x1fdiv", "y\x1f2\x1fposition\x1fabsolute",
            "i\x1f3\x1f2\x1f-", "c\x1f3\x1fdiv", "y\x1f3\x1fposition\x1fabsolute",
            // 面板
            "i\x1f4\x1f3\x1f-", "c\x1f4\x1fdiv",
            // 行
            "i\x1f5\x1f4\x1f-", "c\x1f5\x1fdiv", "y\x1f5\x1fdisplay\x1fflex",
            "i\x1f6\x1f5\x1f-", "c\x1f6\x1fdiv",
            "y\x1f6\x1fwidth\x1f28px", "y\x1f6\x1fheight\x1f20px",
            "i\x1f7\x1f5\x1f-", "c\x1f7\x1fdiv", "y\x1f7\x1fflex\x1f1 1 0",
            "i\x1f8\x1f7\x1f-", "c\x1f8\x1fspan",
            "y\x1f8\x1fwidth\x1f120px", "y\x1f8\x1fheight\x1f20px",
            "i\x1f9\x1f5\x1f-", "c\x1f9\x1fdiv",
            "y\x1f9\x1fwidth\x1f64px", "y\x1f9\x1fheight\x1f20px", "y\x1f9\x1fflex-shrink\x1f0",
        ]
        .join("\x1e");
        let mut tree = Tree::new();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 800.0, 600.0).expect("layout");
        let panel = layout.rects[&4];
        let row = layout.rects[&5];
        let label = layout.rects[&7];
        assert!(
            (row.w - 212.0).abs() < 0.5,
            "行宽须等于内容 28+120+64=212，实测 {row:?}"
        );
        assert!(
            (panel.w - 212.0).abs() < 0.5,
            "shrink-to-fit 面板须被内容撑到 212，实测 {panel:?}"
        );
        assert!(
            (label.w - 120.0).abs() < 0.5,
            "`flex:1 1 0` 标签须拿到内容宽 120，实测 {label:?}"
        );
    }
}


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
    /// 最终内容盒高度（已扣 padding、border 与 scrollbar）
    pub client_h: f32,
    /// 内容高度（首个内容顶 → 最远子底）
    pub content_h: f32,
}

/// 布局结果（存活节点 id → 绝对 rects）
#[derive(Clone)]
pub struct VLayout {
    pub rects: HashMap<u32, AbsRect>,
    /// Taffy 最终使用的 content box（绝对物理 px，已扣真实 padding/border/scrollbar）。
    /// 百分比 padding 不得再由 paint 从 Style 的旧 px 镜像自行重算。
    pub content_rects: HashMap<u32, AbsRect>,
    /// flex/grid 直接文本的匿名子项最终盒；不进入 DOM id/命中或几何回传。
    pub text_rects: HashMap<u32, AbsRect>,
    /// Final unrounded content widths for the bounded static normal-wrap path.
    /// Snapped boxes still own placement/clipping; pixel rounding cannot reflow
    /// text after its height was measured. Rebuilt with each layout snapshot.
    normal_text_widths: HashMap<u32, f32>,
    /// Border/client/content sizes before transforms, for DOM measurements and RO.
    layout_sizes: HashMap<u32,[f32;8]>,
    /// Used scroll offsets and overflow extents, in physical px, before DOM feedback.
    scroll_states: HashMap<u32,[f32;4]>,
    has_sticky: bool,
    /// Per-node presentation translations, removed before the next axis scroll pass.
    sticky_shifts: HashMap<u32,[f32;2]>,
    /// 节点 id → CSS `cursor` 声明（仅显式声明者；命中层沿祖先取最近值）。
    /// 2026-10-31 菜单批：naive 交互面大量 `cursor: pointer`，宿主映射到 OS 光标。
    pub cursors: HashMap<u32, crate::vline::style::CursorKind>,
    /// 根 viewport 尺寸（离屏/窗口）
    pub viewport: (f32, f32),
    /// 层叠上下文表：frame 节点 id → 它**直接拥有**的子上下文（`paint::FrameCtx`）。
    /// 布局期一次遍历建好，绘制与命中共用同一份（口径不分叉）。
    pub frame_ctx: std::collections::HashMap<u32, Vec<crate::vline::paint::FrameCtx>>,
    /// Maps untransformed layout coordinates into the frame. Pure translations
    /// remain baked into rects for the existing fast path; other matrices do not
    /// replace local boxes with an AABB (paint and inverse hit need the real box).
    transforms: HashMap<u32, super::transform::Affine>,}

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

        // 1. 创建全部 taffy 节点（递归 dfs，map id → NodeId，并顺手收集后处理 pass 候选）
        let mut taffy = TaffyTree::<MeasureContext>::new();
        let mut tmap: HashMap<u32, NodeId> = HashMap::new();
        let mut text_map = HashMap::new();
        let mut hints = LayoutPassHints::default();
        create_nodes(&mut taffy, tree, root, &mut tmap, &mut text_map, &mut hints)?;

        // 2. 设置父子关系（必须先有所有节点）
        set_children(&mut taffy, tree, root, &tmap, &text_map)?;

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
        let mut measure_cache = MeasureCache::default();
        compute_layout(&mut taffy, tree, t_root, (viewport_w, viewport_h), font_ref, &mut measure_cache)?;
        run_layout_post_passes(&mut taffy, tree, &tmap, &hints, t_root, (viewport_w, viewport_h), font_ref, &mut measure_cache)?;

        // 4. 收集绝对 rects（DFS，父绝对 + 父 padding + taffy location）
        let mut rects = HashMap::new();
        collect_rects(&taffy, tree, root, t_root, &tmap, [0.0; 2], [0.0; 2], &mut rects);

        // 4b. 表格列宽回填：taffy 没有 table 算法，`tr` 只是一条 flex 行，
        // 单元格之间没有「同列等宽」约束。先按首遍实测 + `<col>` 声明算出列宽，
        // 再回填到单元格重算一遍（naive 的表头/表体是两张独立 `<table>`，
        // 不回填就会各按内容宽度错开）。无表格或列宽已一致时跳过第二遍。
        if !hints.tables.is_empty() && apply_table_layout(&mut taffy, tree, &hints.tables, &tmap, &rects) {
            compute_layout(&mut taffy, tree, t_root, (viewport_w, viewport_h), font_ref, &mut measure_cache)?;
            run_layout_post_passes(&mut taffy, tree, &tmap, &hints, t_root, (viewport_w, viewport_h), font_ref, &mut measure_cache)?;
            rects.clear();
            collect_rects(&taffy, tree, root, t_root, &tmap, [0.0; 2], [0.0; 2], &mut rects);
        }

        let content_rects = rects.iter().filter_map(|(&id, rect)| {
            let lay = taffy.layout(*tmap.get(&id)?).ok()?;
            Some((id, AbsRect {
                x: rect.x + lay.border.left + lay.padding.left,
                y: rect.y + lay.border.top + lay.padding.top,
                w: (rect.w - lay.border.left - lay.border.right
                    - lay.padding.left - lay.padding.right - lay.scrollbar_size.width).max(0.0),
                h: (rect.h - lay.border.top - lay.border.bottom
                    - lay.padding.top - lay.padding.bottom - lay.scrollbar_size.height).max(0.0),
            }))
        }).collect();

        let layout_sizes=rects.keys().filter_map(|&id| {
            let lay=taffy.unrounded_layout(*tmap.get(&id)?);
            let client_w=(lay.size.width-lay.border.left-lay.border.right-lay.scrollbar_size.width).max(0.0);
            let client_h=(lay.size.height-lay.border.top-lay.border.bottom-lay.scrollbar_size.height).max(0.0);
            Some((id,[lay.size.width,lay.size.height,client_w,client_h,lay.padding.left,lay.padding.top,
                (client_w-lay.padding.left-lay.padding.right).max(0.0),
                (client_h-lay.padding.top-lay.padding.bottom).max(0.0)]))
        }).collect();

        // Only final layout geometry is authoritative here: the last measure
        // callback may instead have been an intrinsic/shrink-to-fit probe.
        let normal_text_widths = tmap.iter().filter_map(|(&id, &tid)| {
            if crate::vline::paint::static_text_wrap(tree, id) != Some(cosmic_text::Wrap::Word) {
                return None;
            }
            let lay = taffy.unrounded_layout(tid);
            Some((id, (lay.size.width - lay.border.left - lay.border.right
                - lay.padding.left - lay.padding.right - lay.scrollbar_size.width).max(0.0)))
        }).collect();

        let text_rects = text_map.iter().filter_map(|(&id, &tid)| {
            let parent = rects.get(&id)?;
            let lay = taffy.unrounded_layout(tid);
            Some((id, AbsRect {
                x: parent.x + lay.location.x, y: parent.y + lay.location.y,
                w: lay.size.width, h: lay.size.height,
            }))
        }).collect();

        // CSS cursor 收集：只收显式声明（命中层沿祖先取最近值，见 appshell）
        let mut cursors = HashMap::new();
        for id in rects.keys() {
            if let Some(n) = tree.get(*id) {
                if let Some(c) = n.style.cursor {
                    cursors.insert(*id, c);
                }
            }
        }

        // 层叠上下文表：**布局期一次遍历**建好，绘制与命中共用。
        //
        // 为什么不在 paint 里现算：`paint_frame` 若每帧先 DFS 一遍收集子上下文、
        // 再由 walk 遍历一遍，根 frame 等于把整棵树走两遍（实测 shot-app-full
        // 9.9s → 22.8s）。缓存后绘制/命中都是单趟。
        let frame_ctx = crate::vline::paint::build_frame_contexts(tree);

        let mut layout = VLayout {
            rects,
            content_rects,
            text_rects,
            normal_text_widths,
            layout_sizes,
            scroll_states: HashMap::new(),
            has_sticky: hints.has_sticky,
            sticky_shifts: HashMap::new(),
            cursors,
            viewport: (viewport_w, viewport_h),
            frame_ctx,
            transforms: HashMap::new(),
        };
        if layout.has_sticky {
            layout.resolve_sticky(tree);
        }
        if hints.has_transform {
            layout.resolve_transforms(tree);
        }
        Some(layout)
    }

    /// 按「最深 + 子优先（**绘制顺序反向**）」命中测试。只返回 clickable 节点。
    ///
    /// 层叠口径与 `paint` **同源**（2026-11-03 context 树）：
    ///  - 每个 frame 先试它**直接拥有**的子上下文（`paint::frame_contexts`，按
    ///    `(z, 文档序)` **降序** = 后画者先命中），再试常规流
    ///    （`paint::flow_children` **逆序**）；两层都递归。
    ///  - 子上下文的 z 只在 frame 内比较——不会越过 frame 去抢外面的命中。
    ///
    /// 只改绘制不改命中会出现「画在最前、点下去命中被盖住的那层」，反之亦然。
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
        fn dfs_flow(
            tree: &Tree,
            layout: &VLayout,
            id: u32,
            x: f32,
            y: f32,
            clip: Option<[f32; 4]>,
            pe_none: bool,
            skip: &[u32],
        ) -> Hit {
            let rects = &layout.rects;
            let Some(node) = tree.get(id) else { return Hit::Miss };
            if !shown(tree, id) || !layout.transform_visible(id) || !layout.rounded_ancestors_contain(tree,id,[x,y]) { return Hit::Miss; }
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
            if layout.contains_node(tree,id,x,y) && node.prop("disabled") == Some("true")
                && node.style.visibility != Some(crate::vline::style::VisibilityKind::Hidden) {
                return Hit::Blocked;
            }
            let child_clip = crate::vline::paint::child_clip_rect(node, rect, clip);
            // 逆绘制序（后画者先命中）。零层上下文原位递归成新 frame；
            // 非零层已摘出到所属 frame，不能越过它去抢命中外层。
            for child in crate::vline::paint::flow_children(tree, node, skip)
                .into_iter()
                .rev()
            {
                let is_ctx = tree
                    .get(child)
                    .is_some_and(crate::vline::paint::creates_stacking_context);
                let hit = if is_ctx {
                    hit_frame(tree, layout, child, x, y, child_clip, pe_none)
                } else {
                    dfs_flow(tree, layout, child, x, y, child_clip, pe_none, skip)
                };
                match hit {
                    Hit::Miss => {}
                    hit => return hit,
                }
            }
            for context in crate::vline::paint::contexts_of(layout, id).iter().filter(|context| context.z < 0).rev() {
                let (child_clip, child_pe_none) = crate::vline::paint::frame_path_input_state(tree, rects, id, context.id, clip, pe_none);
                match hit_frame(tree, layout, context.id, x, y, child_clip, child_pe_none) {
                    Hit::Miss => {},
                    hit => return hit,
                }
            }
            if pe_none || !layout.contains_node(tree,id,x,y) || node.style.visibility == Some(crate::vline::style::VisibilityKind::Hidden) {
                return Hit::Miss;
            }
            if node.clickable { return Hit::Target(id); }
            if node.prop("role") == Some("dialog") { return Hit::Blocked; }
            Hit::Miss
        }

        /// `frame_id` 内命中：先正 z、再常规流、再负 z，最后自身；零层原位递归。
        fn hit_frame(
            tree: &Tree,
            layout: &VLayout,
            frame_id: u32,
            x: f32,
            y: f32,
            clip: Option<[f32; 4]>,
            pe_none: bool,
        ) -> Hit {
            let rects = &layout.rects;
            if !shown(tree, frame_id) { return Hit::Miss; }
            let Some((x,y,clip))=layout.enter_frame(tree,frame_id,x,y,clip) else { return Hit::Miss };
            if layout.contains_node(tree,frame_id,x,y)
                && tree.get(frame_id).is_some_and(|node| node.prop("disabled") == Some("true")
                    && node.style.visibility != Some(crate::vline::style::VisibilityKind::Hidden))
            {
                return Hit::Blocked;
            }
            // 布局期缓存，已按 (z, 文档序) 升序 ⇒ 逆序即「后画者先命中」
            let ctxs = crate::vline::paint::contexts_of(layout, frame_id);
            let skip: Vec<u32> = ctxs.iter().filter(|c| c.z != 0).map(|c| c.id).collect();
            for c in ctxs.iter().filter(|c| c.z > 0).rev() {
                let (child_clip, child_pe_none) = crate::vline::paint::frame_path_input_state(
                    tree, rects, frame_id, c.id, clip, pe_none,
                );
                match hit_frame(tree, layout, c.id, x, y, child_clip, child_pe_none) {
                    Hit::Miss => {}
                    hit => return hit,
                }
            }
            dfs_flow(tree, layout, frame_id, x, y, clip, pe_none, &skip)
        }

        let root = tree.root?;
        match hit_frame(tree, self, root, x, y, None, false) {
            Hit::Target(id) => Some(id),
            Hit::Blocked | Hit::Miss => None,
        }
    }

    /// M3.1：**最深命中节点**（不要求 clickable）。表单控件与 `:hover` 用：
    /// `hit_test` 只返回可点击节点，input/select/textarea 不是 clickable，
    /// 浅层命中拿不到它们。disabled 不阻断——`:hover` 与 `:disabled` 可以
    /// 同时成立，由 CSS `:not(:disabled)` 决定样式。
    pub fn hit_test_deep(&self, tree: &Tree, x: f32, y: f32) -> Option<u32> {
        // 层叠口径与 `hit_test` 完全一致（同一个 `frame_contexts` / `flow_children`），
        // 差别只在终端：这里不要求 `clickable`，也不认 dialog 阻断。
        fn dfs_flow(
            tree: &Tree,
            layout: &VLayout,
            id: u32,
            x: f32,
            y: f32,
            clip: Option<[f32; 4]>,
            pe_none: bool,
            skip: &[u32],
        ) -> Option<u32> {
            let rects = &layout.rects;
            let node = tree.get(id)?;
            if !shown(tree, id) || !layout.transform_visible(id) || !layout.rounded_ancestors_contain(tree,id,[x,y]) { return None; }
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
            for child in crate::vline::paint::flow_children(tree, node, skip)
                .into_iter()
                .rev()
            {
                let is_ctx = tree
                    .get(child)
                    .is_some_and(crate::vline::paint::creates_stacking_context);
                let hit = if is_ctx {
                    hit_frame(tree, layout, child, x, y, child_clip, pe_none)
                } else {
                    dfs_flow(tree, layout, child, x, y, child_clip, pe_none, skip)
                };
                if let Some(hit) = hit {
                    return Some(hit);
                }
            }
            for context in crate::vline::paint::contexts_of(layout, id).iter().filter(|context| context.z < 0).rev() {
                let (child_clip, child_pe_none) = crate::vline::paint::frame_path_input_state(tree, rects, id, context.id, clip, pe_none);
                if let Some(hit) = hit_frame(tree, layout, context.id, x, y, child_clip, child_pe_none) { return Some(hit); }
            }
            // 命中结果必须**落在自己的盒里**且对指针不透明。零尺寸的提升层壳
            // （`.v-binder-follower-container`：`left:0;right:0;top:0;height:0` +
            // vueuc 递增的行内 `z-index:2000+`，是提升层里最上的一个）不豁免——
            // 它的盒恒不含落点，一旦充当结果就把**全屏任意落点**都判给它，
            // 真机症状是悬停链变成 `[根…nav, 壳]`：菜单标题永远收不到
            // `mouseenter`（悬停不开），表单点不中（焦点与合成输入全断）。
            // 「穿过壳命中其后代」由上面的子树递归达成，不需要豁免。
            if pe_none || !layout.contains_node(tree,id,x,y) || node.style.visibility == Some(crate::vline::style::VisibilityKind::Hidden) {
                None
            } else {
                Some(id)
            }
        }
        fn hit_frame(
            tree: &Tree,
            layout: &VLayout,
            frame_id: u32,
            x: f32,
            y: f32,
            clip: Option<[f32; 4]>,
            pe_none: bool,
        ) -> Option<u32> {
            let rects = &layout.rects;
            if !shown(tree,frame_id) { return None; }
            let (x,y,clip)=layout.enter_frame(tree,frame_id,x,y,clip)?;
            let ctxs = crate::vline::paint::contexts_of(layout, frame_id);
            let skip: Vec<u32> = ctxs.iter().filter(|c| c.z != 0).map(|c| c.id).collect();
            for c in ctxs.iter().filter(|c| c.z > 0).rev() {
                let (child_clip, child_pe_none) = crate::vline::paint::frame_path_input_state(
                    tree, rects, frame_id, c.id, clip, pe_none,
                );
                if let Some(hit) = hit_frame(tree, layout, c.id, x, y, child_clip, child_pe_none) {
                    return Some(hit);
                }
            }
            dfs_flow(tree, layout, frame_id, x, y, clip, pe_none, &skip)
        }

        hit_frame(tree, self, tree.root?, x, y, None, false)
    }

    fn rounded_ancestors_contain(&self,tree:&Tree,id:u32,point:[f32;2]) -> bool {
        let world=self.transform(id).point(point);
        let mut parent=tree.get(id).and_then(|node|node.parent);
        while let Some(id)=parent {
            if let Some(clip)=super::paint::rounded_clip(tree,self,id) {
                let Some(inverse)=clip.transform.inverse() else {return false};
                if !clip.contains(inverse.point(world)) { return false; }
            }
            parent=tree.get(id).and_then(|node|node.parent);
        }
        true
    }

    fn contains_node(&self,tree:&Tree,id:u32,x:f32,y:f32) -> bool {
        let Some(rect)=self.rects.get(&id) else {return false};
        tree.get(id).is_some_and(|node| node.style.resolved_corners([rect.w, rect.h])
            .contains([rect.x, rect.y, rect.w, rect.h], [x, y]))
    }

    pub fn transform(&self, id: u32) -> super::transform::Affine {
        self.transforms.get(&id).copied().unwrap_or_default()
    }

    pub(crate) fn transform_visible(&self,id:u32) -> bool {
        self.transform(id).inverse().is_some() && self.rects.get(&id).is_some_and(|rect|
            [rect.x,rect.y,rect.w,rect.h,rect.x+rect.w,rect.y+rect.h].iter().all(|value|value.is_finite()))
    }

    pub fn local_point(&self, id: u32, point: [f32;2]) -> Option<[f32;2]> {
        if !self.transform_visible(id) { return None; }
        self.transform(id).inverse().map(|inverse| inverse.point(point))
    }

    /// Flow geometry before baked translations. The returned frame-coordinate
    /// delta is in the same pre-affine space as a prepended CSS translate().
    pub fn flow_rect(&self, tree: &Tree, id: u32) -> Option<AbsRect> {
        let mut rect = *self.rects.get(&id)?;
        let mut current = Some(id);
        for _ in 0..tree.nodes.len() {
            let Some(id) = current else { break };
            let node = tree.get(id)?;
            if let (Some(transform), Some(box_rect)) = (&node.style.transform, self.rects.get(&id)) {
                if let Some(matrix) = transform.resolve([box_rect.w, box_rect.h]).filter(|matrix| matrix.is_translation()) {
                    rect.x -= matrix.0[4];
                    rect.y -= matrix.0[5];
                }
            }
            current = node.parent;
        }
        Some(rect)
    }

    pub fn visual_rect(&self, id: u32) -> Option<AbsRect> {
        let rect=self.rects.get(&id)?;
        let [x,y,w,h]=self.transform(id).bounds([rect.x,rect.y,rect.w,rect.h]);
        if ![x,y,w,h].iter().all(|value|value.is_finite()) { return Some(AbsRect::default()); }
        Some(AbsRect { x,y,w,h })
    }

    pub(crate) fn local_transform(&self, tree: &Tree, id: u32) -> super::transform::Affine {
        use super::transform::Affine;
        let Some(node)=tree.get(id) else { return Affine::IDENTITY };
        let Some(transform)=&node.style.transform else { return Affine::IDENTITY };
        let Some(rect)=self.rects.get(&id) else { return Affine::IDENTITY };
        let Some(matrix)=transform.resolve([rect.w,rect.h]) else { return Affine([0.0;6]) };
        if matrix.is_translation() { return Affine::IDENTITY; }
        let origin=node.style.transform_origin.resolve([rect.w,rect.h]);
        let matrix=matrix.about([rect.x+origin[0],rect.y+origin[1]]);
        if matrix.0.iter().all(|value|value.is_finite()) { matrix } else { Affine([0.0;6]) }
    }

    fn resolve_transforms(&mut self, tree: &Tree) {
        use super::transform::Affine;
        self.transforms.clear();
        let Some(root)=tree.root else { return };
        let mut stack=vec![(root,Affine::IDENTITY)];
        while let Some((id,parent))=stack.pop() {
            let matrix=parent.concat(self.local_transform(tree,id));
            let valid=matrix.0.iter().all(|value|value.is_finite()) && self.rects.get(&id).is_none_or(|rect|
                matrix.bounds([rect.x,rect.y,rect.w,rect.h]).iter().all(|value|value.is_finite()));
            let matrix=if valid {matrix} else {Affine([0.0;6])};
            if matrix!=Affine::IDENTITY { self.transforms.insert(id,matrix); }
            if let Some(node)=tree.get(id) {
                stack.extend(node.children.iter().map(|&child|(child,matrix)));
            }
        }
    }

    fn enter_frame(&self, tree: &Tree, id: u32, x: f32, y: f32, clip: Option<[f32;4]>)
        -> Option<(f32,f32,Option<[f32;4]>)>
    {
        if !self.transform_visible(id) { return None; }
        if clip.is_some_and(|c| !(x>=c[0] && y>=c[1] && x<c[0]+c[2] && y<c[1]+c[3])) { return None; }
        let matrix=self.local_transform(tree,id);
        if matrix==super::transform::Affine::IDENTITY {
            return self.rounded_ancestors_contain(tree,id,[x,y]).then_some((x,y,clip));
        }
        let [x,y]=matrix.inverse()?.point([x,y]);
        if !self.rounded_ancestors_contain(tree,id,[x,y]) {return None;}
        // The incoming clip was tested in its defining parent space. Do not
        // reinterpret its AABB as a clip in this transformed frame.
        Some((x,y,None))
    }

    pub fn content_rect(&self, id: u32) -> Option<AbsRect> {
        self.content_rects.get(&id).copied()
    }

    pub(crate) fn normal_text_width(&self, id: u32) -> Option<f32> {
        self.normal_text_widths.get(&id).copied()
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
        for id in self.rects.keys() {
            let Some(r)=self.visual_rect(*id) else { continue };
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
        s.push_str("},\"sizes\":{");
        let mut first=true;
        for (id,values) in &self.layout_sizes {
            if !first { s.push(','); }
            first=false;
            let values=values.map(|v|v/d);
            s.push_str(&format!("\"{id}\":[{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2}]",
                values[0],values[1],values[2],values[3],values[4],values[5],values[6],values[7]));
        }
        s.push_str("},\"scrolls\":{");
        let mut first = true;
        for (&id, state) in &self.scroll_states {
            if !first { s.push(','); }
            first = false;
            s.push_str(&format!("\"{id}\":[{:.2},{:.2},{:.2},{:.2}]", state[0]/d,state[1]/d,state[2]/d,state[3]/d));
        }
        s.push_str("}}");
        s
    }

    pub fn horizontal_scroll_range(&self, id: u32) -> Option<ScrollRange> {
        let client_w = self.content_rect(id)?.w;
        let content_w = self.scroll_states.get(&id)?[2];
        Some(ScrollRange { client_h: client_w, content_h: content_w })
    }

    /// 首个可点击节点的矩形（冒烟断言用）
    pub fn first_clickable_rect(&self, tree: &Tree) -> Option<AbsRect> {
        let id = tree.first_clickable()?;
        self.visual_rect(id)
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
        self.apply_scroll_axis(tree, offsets, false)
    }

    /// Horizontal counterpart with the same content/clip/hit coordinate contract.
    pub fn apply_scroll_x(&mut self, tree: &Tree, offsets: &mut HashMap<u32, f32>) -> HashMap<u32, ScrollRange> {
        self.apply_scroll_axis(tree, offsets, true)
    }

    fn clear_sticky(&mut self) {
        for (id, [x, y]) in std::mem::take(&mut self.sticky_shifts) {
            for rects in [&mut self.rects, &mut self.content_rects, &mut self.text_rects] {
                if let Some(rect) = rects.get_mut(&id) { rect.x -= x; rect.y -= y; }
            }
        }
    }

    fn resolve_sticky(&mut self, tree: &Tree) {
        if !self.has_sticky { return; }
        let Some(root) = tree.root else { return; };
        let axis = |rect: AbsRect, horizontal: bool| if horizontal { (rect.x, rect.w) } else { (rect.y, rect.h) };
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            let Some(node) = tree.get(id) else { continue; };
            stack.extend(node.children.iter().rev().copied());
            if node.style.position != Some(PositionKind::Sticky) { continue; }
            let Some(rect) = self.rects.get(&id).copied() else { continue; };
            let parent = node.parent.and_then(|id| self.content_rects.get(&id).copied());
            let mut shift = [0.0; 2];
            for horizontal in [true, false] {
                let mut scrollport = AbsRect { x: 0.0, y: 0.0, w: self.viewport.0, h: self.viewport.1 };
                let mut ancestor = node.parent;
                for _ in 0..128 {
                    let Some(at_id) = ancestor else { break; };
                    let Some(at) = tree.get(at_id) else { break; };
                    let overflow = if horizontal { at.style.overflow_x } else { at.style.overflow_y };
                    if matches!(overflow, Some(OverflowKind::Hidden | OverflowKind::Scroll | OverflowKind::Auto)) {
                        if let Some(port) = self.content_rects.get(&at_id).copied() { scrollport = port; }
                        break;
                    }
                    ancestor = at.parent;
                }
                let (start, size) = axis(rect, horizontal);
                let (port_start, port_size) = axis(scrollport, horizontal);
                let edges = if horizontal { [3, 1] } else { [0, 2] };
                let inset = |edge: usize| node.style.inset_calc[edge].map(|calc| calc.px + calc.percent*port_size)
                    .or_else(|| match node.style.inset[edge] {
                        Some(style::Dim::Px(value)) => Some(value), Some(style::Dim::Percent(value)) => Some(value*port_size), _ => None,
                    }).filter(|value| value.is_finite());
                let before = inset(edges[0]);
                let after = inset(edges[1]);
                if before.is_none() && after.is_none() { continue; }
                let lower = port_start + before.unwrap_or(0.0);
                let upper = (port_start + port_size - after.unwrap_or(0.0) - size).max(lower);
                let mut desired = start;
                if before.is_some() { desired = desired.max(lower); }
                if after.is_some() { desired = desired.min(upper); }
                if let Some(parent) = parent {
                    let (parent_start, parent_size) = axis(parent, horizontal);
                    desired = desired.min(parent_start + parent_size - size).max(parent_start);
                }
                shift[usize::from(!horizontal)] = desired - start;
            }
            if shift == [0.0; 2] || !shift.iter().all(|value| value.is_finite()) { continue; }
            let mut descendants = vec![id];
            while let Some(at) = descendants.pop() {
                if at != id && viewport_fixed(tree, at) { continue; }
                for rects in [&mut self.rects, &mut self.content_rects, &mut self.text_rects] {
                    if let Some(rect) = rects.get_mut(&at) { rect.x += shift[0]; rect.y += shift[1]; }
                }
                let total = self.sticky_shifts.entry(at).or_insert([0.0; 2]);
                total[0] += shift[0]; total[1] += shift[1];
                if let Some(node) = tree.get(at) { descendants.extend(node.children.iter().rev().copied()); }
            }
        }
    }

    fn apply_scroll_axis(&mut self, tree: &Tree, offsets: &mut HashMap<u32, f32>, horizontal: bool) -> HashMap<u32, ScrollRange> {
        self.clear_sticky();
        let mut ranges = HashMap::new();
        if let Some(root) = tree.root {
            let mut rects = std::mem::take(&mut self.rects);
            apply_scroll_node(tree, &mut rects, &mut self.content_rects, &mut self.text_rects, root, 0.0, offsets, &mut ranges, horizontal);
            self.rects = rects;
            self.resolve_sticky(tree);
            self.resolve_transforms(tree);
        }
        for (&id, range) in &ranges {
            let size = self.layout_sizes.get(&id).copied().unwrap_or([0.0;8]);
            let state = self.scroll_states.entry(id).or_insert([0.0,0.0,size[2],size[3]]);
            state[usize::from(!horizontal)] = *offsets.get(&id).unwrap_or(&0.0);
            let axis = if horizontal { 2 } else { 3 };
            state[axis] = range.content_h.max(size[axis]);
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

fn viewport_fixed(tree: &Tree, id: u32) -> bool {
    let Some(node) = tree.get(id).filter(|node| node.style.position == Some(PositionKind::Fixed)) else { return false; };
    let mut ancestor = node.parent;
    for _ in 0..128 {
        let Some(id) = ancestor else { return true; };
        let Some(node) = tree.get(id) else { return false; };
        if node.style.transform.is_some() { return false; }
        ancestor = node.parent;
    }
    false
}

/// 容器自身只吃祖先偏移；自己的偏移只作用于后代（滚内容不滚盒子）。
fn apply_scroll_node(
    tree: &Tree,
    rects: &mut HashMap<u32, AbsRect>,
    content_rects: &mut HashMap<u32, AbsRect>,
    text_rects: &mut HashMap<u32, AbsRect>,
    id: u32,
    inherited: f32,
    offsets: &mut HashMap<u32, f32>,
    ranges: &mut HashMap<u32, ScrollRange>,
    horizontal: bool,
) {
    let Some(node) = tree.get(id) else { return };
    let Some(raw) = rects.get(&id).copied() else { return };
    let inherited = if viewport_fixed(tree, id) { 0.0 } else { inherited };
    let mut child_shift = inherited;
    let scrolls = if horizontal { matches!(node.style.overflow_x, Some(OverflowKind::Scroll | OverflowKind::Auto)) } else { scrolls_y(node) };
    if scrolls {
        let content = content_rects.get(&id).copied().unwrap_or(raw);
        let client_h = if horizontal { content.w } else { content.h };
        let top = if horizontal { content.x } else { content.y };
        // 子 rect 此刻是未滚动的布局坐标（apply 只对当帧新建的 layout 调一次）。
        let bottom = node
            .children
            .iter()
            .filter_map(|c| rects.get(c))
            .map(|r| if horizontal { r.x + r.w } else { r.y + r.h })
            .fold(top, f32::max)
            .max(text_rects.get(&id).map_or(top, |r| if horizontal { r.x + r.w } else { r.y + r.h }));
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
            if horizontal { r.x -= inherited; } else { r.y -= inherited; }
        }
        if let Some(r) = content_rects.get_mut(&id) {
            if horizontal { r.x -= inherited; } else { r.y -= inherited; }
        }
    }
    if let Some(r) = text_rects.get_mut(&id) {
        if horizontal { r.x -= child_shift; } else { r.y -= child_shift; }
    }
    for &c in &node.children {
        apply_scroll_node(tree, rects, content_rects, text_rects, c, child_shift, offsets, ranges, horizontal);
    }
}

// ── 内部辅助 ──

/// `display:none` 子树整体不建 taffy 节点（CSS 语义：不生成盒子、不占位、
/// 不可命中——taffy 的 Display::None 虽能算零尺寸，但隐藏子树的 rect 仍会进
/// 映射表，绘制/事件靠零尺寸兜底太脆；这里直接不建，从源头过滤）。
fn shown(tree: &Tree, id: u32) -> bool {
    tree.get(id).is_some_and(|n| !matches!(n.style.display, Some(DisplayKind::None))
        && !n.prop("hidden").is_some_and(|value| value != "false")
        && !(n.tag == "input" && n.prop("type").is_some_and(|value| value.eq_ignore_ascii_case("hidden"))))
}

// 注：原 `raised_topmost`（全局提升清单）已随 2026-11-03 的层叠上下文树重构删除。
// 命中不再维护独立的「提升清单」，而是与绘制共用 `paint::frame_contexts` /
// `paint::flow_children`：每个 frame 先试子上下文（z 降序）、再试常规流（逆序），
// 层层递归。旧实现里「外层层叠根沿子树传播」的口径正是单层近似的产物，两处各写
// 一份迟早分叉（热修 §3 的「菜单画在最前、点下去命中模态层」就是分叉后果）。

#[derive(Clone, Copy)]
struct MeasureContext {
    id: u32,
    anonymous_text: bool,
}

/// 单次布局构建期内的文本度量缓存，消除多遍后处理（含 shrink-to-fit / calc / 表格重排）
/// 对同一 `(node_id, anonymous_text, width_bits)` 的重复 `cosmic_text` 塑形。
#[derive(Default)]
struct MeasureCache {
    entries: HashMap<(u32, bool, u32), Size<f32>>,
}

impl MeasureCache {
    #[inline]
    fn key(id: u32, anonymous_text: bool, width: Option<f32>) -> (u32, bool, u32) {
        let w_bits = match width {
            Some(w) if w.is_finite() => w.to_bits(),
            _ => u32::MAX,
        };
        (id, anonymous_text, w_bits)
    }

    #[inline]
    fn get(&self, id: u32, anonymous_text: bool, width: Option<f32>) -> Option<Size<f32>> {
        self.entries.get(&Self::key(id, anonymous_text, width)).copied()
    }

    #[inline]
    fn insert(&mut self, id: u32, anonymous_text: bool, width: Option<f32>, size: Size<f32>) {
        if self.entries.len() < 8192 {
            self.entries.insert(Self::key(id, anonymous_text, width), size);
        }
    }
}

/// 跑一遍 taffy 布局。抽成函数是因为表格要算两遍（先量、再按列宽回填重算）。
fn compute_layout(
    taffy: &mut TaffyTree<MeasureContext>,
    tree: &Tree,
    t_root: NodeId,
    viewport: (f32, f32),
    font_ref: &mut FontSystem,
    cache: &mut MeasureCache,
) -> Option<()> {
    compute_layout_in_space(taffy, tree, t_root, Size {
        width: AvailableSpace::Definite(viewport.0),
        height: AvailableSpace::Definite(viewport.1),
    }, font_ref, cache)
}

fn compute_layout_in_space(
    taffy: &mut TaffyTree<MeasureContext>, tree: &Tree, root: NodeId,
    available: Size<AvailableSpace>, font_ref: &mut FontSystem, cache: &mut MeasureCache,
) -> Option<()> {
    taffy
        .compute_layout_with_measure(
            root,
            available,
            |input, _, context, tstyle| {
                taffy::compute_leaf_layout(input, tstyle, |_, _| 0.0, |known, available| {
                    let Some(context) = context.as_deref().copied() else { return Size::ZERO };
                    let id = context.id;
                    let width = known.width.or_else(|| match available.width {
                        AvailableSpace::Definite(w) => Some(w),
                        _ => None,
                    });
                    if let Some(cached) = cache.get(id, context.anonymous_text, width) {
                        return cached;
                    }
                    let Some(node) = tree.get(id) else { return Size::ZERO };
                    // M3.2：select 按**最长选项**量宽（浏览器同观感——宽度不随
                    // 选中项变化），绘制文本仍是选中项标签（node.text）。
                    let measure_text = if node.tag == "select" {
                        node.prop("__selectMaxLabel").filter(|s| !s.is_empty()).unwrap_or(&node.text)
                    } else {
                        &node.text
                    };
                    let size = node.style.font_size.unwrap_or(13.0).max(1.0);
                    // line-height 是继承属性（2026-10-31 菜单批）：文本叶自身无
                    // 声明时沿祖先取最近值——naive 菜单行靠 line-height:34 居中
                    // 文字，缺继承则叶高 = 字号×1.4 顶在行首。
                    let line = tree.text_line_height(id);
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
                        let measured = if node.tag == "input" {
                            Size { width: 0.0, height: line }
                        } else if node.tag == "textarea" {
                            Size { width: 0.0, height: line * rows }
                        } else {
                            Size::ZERO
                        };
                        cache.insert(id, context.anonymous_text, width, measured);
                        return measured;
                    }
                    if let Some(buffer) = crate::vline::paint::static_text_buffer(tree, id, font_ref, width) {
                        let measured = if buffer.lines.iter().all(|line| line.text().is_empty()) {
                            Size::ZERO
                        } else {
                            let (mut max_width, mut height) = (0.0_f32, 0.0_f32);
                            for run in buffer.layout_runs() {
                                max_width = max_width.max(run.line_w);
                                height = height.max(run.line_top + run.line_height);
                            }
                            // Keep the existing intrinsic width rounding. The buffer always
                            // contains full normalized text, irrespective of text-overflow.
                            Size { width: max_width.ceil() + 1.0, height }
                        };
                        cache.insert(id, context.anonymous_text, width, measured);
                        return measured;
                    }
                    let mut buffer = Buffer::new(&mut *font_ref, Metrics::new(size, line));
                    buffer.set_size(width.filter(|w| *w > 0.0), None);
                    // 测量与绘制**同一套 Attrs**（含 font-family）：paint 用族列表，
                    // 这里若只给 weight，两者量出的宽度不同（实测 'Cascadia Mono'
                    // 量宽 171 / 绘制 195）→ rect 宽刚好、绘制却按 rect 折行，
                    // 尾巴那一行又被单行高裁掉 = 下拉/菜单标签被截。
                    buffer.set_text(
                        measure_text,
                        &crate::vline::paint::attrs_for_style(&node.style),
                        Shaping::Advanced,
                        None,
                    );
                    buffer.shape_until_scroll(&mut *font_ref, false);
                    let (mut max_width, mut rows) = (0.0_f32, 0usize);
                    for run in buffer.layout_runs() { max_width = max_width.max(run.line_w); rows += 1; }
                    // select 的 ▾ 画在 padding 之内（paint.rs 同源），这里把箭头宽度
                    // 预留进量宽，否则最长选项标签会顶到箭头底下。
                    let arrow = if node.tag == "select" { size * 0.9 } else { 0.0 };
                    let width_out = if context.anonymous_text { max_width } else { max_width.ceil() + 1.0 };
                    let measured = Size { width: width_out + arrow, height: rows.max(1) as f32 * line };
                    cache.insert(id, context.anonymous_text, width, measured);
                    measured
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
    taffy: &mut TaffyTree<MeasureContext>,
    tree: &Tree,
    tables: &[u32],
    tmap: &HashMap<u32, NodeId>,
    rects: &HashMap<u32, AbsRect>,
) -> bool {
    let mut changed = false;
    for &id in tables {
        changed |= apply_one_table(taffy, tree, id, tmap, rects);
    }
    changed
}

fn apply_one_table(
    taffy: &mut TaffyTree<MeasureContext>,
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

/// 建树期顺手收集的布局后处理候选与特性标志，避免每帧 6~7 遍无条件全表扫描 `HashMap`。
#[derive(Default)]
struct LayoutPassHints {
    abs_or_fixed: Vec<(u32, NodeId)>,
    calc_or_math: Vec<(u32, NodeId)>,
    shrink_to_fit: Vec<(u32, NodeId)>,
    pct_padding: Vec<(u32, NodeId)>,
    tables: Vec<u32>,
    has_sticky: bool,
    has_transform: bool,
}

fn run_layout_post_passes(
    taffy: &mut TaffyTree<MeasureContext>,
    tree: &Tree,
    tmap: &HashMap<u32, NodeId>,
    hints: &LayoutPassHints,
    t_root: NodeId,
    viewport: (f32, f32),
    font_ref: &mut FontSystem,
    cache: &mut MeasureCache,
) -> Option<()> {
    if !hints.abs_or_fixed.is_empty() {
        resolve_containing_blocks(taffy, tree, tmap, &hints.abs_or_fixed, t_root, viewport, font_ref, cache)?;
    }
    if !hints.calc_or_math.is_empty() {
        resolve_calc_insets(taffy, tree, tmap, &hints.calc_or_math, t_root, viewport, font_ref, cache)?;
    }
    let shrink_ran = if !hints.shrink_to_fit.is_empty() {
        resolve_shrink_to_fit_widths(taffy, tree, tmap, hints, t_root, viewport, font_ref, cache)?
    } else {
        false
    };
    if shrink_ran && !hints.calc_or_math.is_empty() {
        resolve_calc_insets(taffy, tree, tmap, &hints.calc_or_math, t_root, viewport, font_ref, cache)?;
    }
    let pad_ran = if !hints.pct_padding.is_empty() {
        resolve_block_percentage_padding(taffy, tree, &hints.pct_padding, t_root, viewport, font_ref, cache)?
    } else {
        false
    };
    // Width/padding reflow can change an auto-height fixed box after its bottom
    // inset was translated into a parent-relative top. Reanchor the final box.
    if !hints.abs_or_fixed.is_empty() && (shrink_ran || pad_ran || !hints.calc_or_math.is_empty()) {
        resolve_containing_blocks(taffy, tree, tmap, &hints.abs_or_fixed, t_root, viewport, font_ref, cache)?;
    }
    Some(())
}

fn create_nodes(
    taffy: &mut TaffyTree<MeasureContext>,
    tree: &Tree,
    id: u32,
    map: &mut HashMap<u32, NodeId>,
    text_map: &mut HashMap<u32, NodeId>,
    hints: &mut LayoutPassHints,
) -> Option<NodeId> {
    if !shown(tree, id) {
        return None;
    }
    let node = tree.get(id)?;
    // 注释与空文本锚点不生成盒子，但仍留在 DOM 树中供 Vue 插入、移动和查兄弟。
    // 否则 Fragment 的空文本锚点也会被 grid / flex 收一格或一份 gap。
    if node.kind == Kind::Comment || (node.kind == Kind::Text && node.text.is_empty()) {
        return None;
    }
    // `colgroup`/`col` 是列宽**声明**不是盒子：建节点会让 `col` 的 inline
    // `width` 变成一个真实占位盒，把 `tr` 之外的空间吃掉。列宽由
    // `apply_table_layout` 单独读取后回填到单元格。
    if node.tag.eq_ignore_ascii_case("colgroup") || node.tag.eq_ignore_ascii_case("col") {
        return None;
    }
    let style = to_taffy_style(&node.tag, &node.style);
    let anonymous_text = node.kind == Kind::Element && !node.text.trim().is_empty()
        && !matches!(node.tag.as_str(), "input" | "textarea" | "select")
        && matches!(style.display, taffy::Display::Flex | taffy::Display::Grid);
    let tid = taffy.new_leaf_with_context(style, MeasureContext { id, anonymous_text: false }).ok()?;
    map.insert(id, tid);

    let ns = &node.style;
    if matches!(ns.position, Some(PositionKind::Absolute) | Some(PositionKind::Fixed)) {
        hints.abs_or_fixed.push((id, tid));
        if ns.position == Some(PositionKind::Absolute)
            && matches!(ns.width, None | Some(style::Dim::Auto))
            && (matches!(ns.inset[1], None | Some(style::Dim::Auto))
                || matches!(ns.inset[3], None | Some(style::Dim::Auto)))
        {
            hints.shrink_to_fit.push((id, tid));
        }
    } else if ns.position == Some(PositionKind::Sticky) {
        hints.has_sticky = true;
    }
    if ns.inset_calc.iter().any(Option::is_some)
        || ns.size_calc.iter().any(Option::is_some)
        || ns.size_math.iter().any(Option::is_some)
    {
        hints.calc_or_math.push((id, tid));
    }
    if !matches!(ns.position, Some(PositionKind::Absolute) | Some(PositionKind::Fixed))
        && (0..4).any(|edge| matches!(ns.padding_value(edge), style::Dim::Percent(_)))
    {
        hints.pct_padding.push((id, tid));
    }
    if ns.transform.is_some() {
        hints.has_transform = true;
    }
    if node.tag.eq_ignore_ascii_case("table") {
        hints.tables.push(id);
    }

    if anonymous_text {
        let text = taffy.new_leaf_with_context(taffy::Style::default(),
            MeasureContext { id, anonymous_text: true }).ok()?;
        text_map.insert(id, text);
    }
    // M3.2：select 的 option 子节点是**数据**不是盒子——不建布局节点，
    // 否则所有选项文字会被当成子元素拼成一行（视觉缺陷根因）。
    if node.tag == "select" {
        return Some(tid);
    }
    for &c in &node.children {
        create_nodes(taffy, tree, c, map, text_map, hints);
    }
    Some(tid)
}

fn set_children(
    taffy: &mut TaffyTree<MeasureContext>,
    tree: &Tree,
    id: u32,
    map: &HashMap<u32, NodeId>,
    text_map: &HashMap<u32, NodeId>,
) -> Option<()> {
    let node = tree.get(id)?;
    let tid = *map.get(&id)?;
    let cids: Vec<NodeId> = text_map.get(&id).copied()
        .into_iter().chain(node.children.iter().filter_map(|c| map.get(c).copied())).collect();
    if !cids.is_empty() {
        taffy.set_children(tid, &cids).ok()?;
    }
    for &c in &node.children {
        if map.contains_key(&c) {
            set_children(taffy, tree, c, map, text_map)?;
        }
    }
    Some(())
}

/// 绝对定位的 auto 宽度 = min(max(min-content, available), max-content)。
/// Taffy 在 Definite 可用空间下直接累加 flex-basis，会漏掉零 basis 的内容。
/// 用隔离副本测量两端内禀宽，真实树仍保留子项 basis（定宽 flex 等分不受影响）。
fn resolve_shrink_to_fit_widths(
    taffy: &mut TaffyTree<MeasureContext>, tree: &Tree, map: &HashMap<u32, NodeId>,
    hints: &LayoutPassHints, root: NodeId, viewport: (f32, f32), font: &mut FontSystem,
    cache: &mut MeasureCache,
) -> Option<bool> {
    let mut pending = Vec::new();
    for &(id, tid) in &hints.shrink_to_fit {
        let Some(parent) = taffy.parent(tid) else { continue };
        let mut depth = 0;
        let mut ancestor = Some(parent);
        while let Some(p) = ancestor { depth += 1; ancestor = taffy.parent(p); }
        pending.push((depth, id, tid));
    }
    if pending.is_empty() { return Some(false); }
    // 内禀探针始终从作者宽度出发，不读取此前回填的 used width；只克隆一次，
    // 避免每个浮层两次全树复制。真实树上的 basis/overflow 不作任何改写。
    let mut intrinsic_tree = taffy.clone();
    for &(_, id, tid) in &pending {
        let mut st = intrinsic_tree.style(tid).ok()?.clone();
        st.size.width = map_dim(tree.get(id)?.style.width);
        intrinsic_tree.set_style(tid, st).ok()?;
    }
    // Taffy 的 scroll-container 内禀贡献捷径只看 basis。仅在测量副本中让
    // 可增长的零 basis 滚动项按内容取 basis；保留 overflow，避免改掉 auto min。
    for &tid in map.values() {
        let st = intrinsic_tree.style(tid).ok()?;
        if st.flex_grow > 0.0 && st.flex_basis == Dimension::length(0.0)
            && (st.overflow.x.is_scroll_container() || st.overflow.y.is_scroll_container()) {
            let mut st = st.clone();
            st.flex_basis = Dimension::auto();
            intrinsic_tree.set_style(tid, st).ok()?;
        }
    }
    // 子树测量本身递归计算内禀贡献；used width 则必须先父后子，确保 available
    // 来自已修正的包含块。外层 follower 仍不从绝对定位孩子取得流内宽度。
    pending.sort_by_key(|&(depth, id, _)| (depth, id));
    for (_, id, tid) in pending {
        let author = &tree.get(id)?.style;
        let basis = calc_inset_basis(taffy, tid, viewport)?.width;
        let length = |value| match value {
            style::Dim::Px(n) => n, style::Dim::Percent(n) => basis * n, style::Dim::Auto => 0.0,
        };
        let inset = |edge: usize| author.inset_calc[edge].map_or_else(
            || length(author.inset[edge].unwrap_or(style::Dim::Auto)),
            |calc| calc.percent * basis + calc.px);
        let available = (basis - inset(1) - inset(3)
            - length(author.margin_value(1)) - length(author.margin_value(3))).max(0.0);
        let saved = intrinsic_tree.style(tid).ok()?.clone();
        let mut intrinsic = [0.0; 2];
        for (index, width) in [Dimension::min_content(), Dimension::max_content()].into_iter().enumerate() {
            let mut st = saved.clone();
            st.position = taffy::Position::Relative;
            st.inset = taffy::Rect::auto();
            st.margin = taffy::Rect::zero();
            st.size.width = width;
            intrinsic_tree.set_style(tid, st).ok()?;
            let available = if index == 0 { AvailableSpace::MinContent } else { AvailableSpace::MaxContent };
            compute_layout_in_space(&mut intrinsic_tree, tree, tid, Size {
                width: available, height: AvailableSpace::Definite(viewport.1),
            }, font, cache)?;
            intrinsic[index] = intrinsic_tree.unrounded_layout(tid).size.width;
        }
        intrinsic_tree.set_style(tid, saved).ok()?;
        let want = intrinsic[0].max(available.min(intrinsic[1]));
        if !want.is_finite() { return None; }
        let lay = taffy.unrounded_layout(tid);
        let adjustment = if author.box_sizing == Some(style::BoxSizing::ContentBox) {
            lay.border.left + lay.border.right + lay.padding.left + lay.padding.right
        } else { 0.0 };
        let mut st = taffy.style(tid).ok()?.clone();
        st.size.width = Dimension::length((want - adjustment).max(0.0));
        taffy.set_style(tid, st).ok()?;
        compute_layout(taffy, tree, root, viewport, font, cache)?;
        // 上一层 auto 宽度改变后，先兑现依赖它的 calc 拉伸，再处理更深层浮层。
        if !hints.calc_or_math.is_empty() {
            resolve_calc_insets(taffy, tree, map, &hints.calc_or_math, root, viewport, font, cache)?;
        }
    }
    Some(true)
}

/// Taffy 0.14 block 子项预计算 content-box 尺寸时，四边百分比 padding
/// 错按 Size 的两轴解析（上下取父高度）。CSS 四边都取包含块宽；在库边界
/// 按深度把这类值定成长度，再让 Taffy 自己重算尺寸与子项位置。
fn resolve_block_percentage_padding(
    taffy: &mut TaffyTree<MeasureContext>, tree: &Tree, candidates: &[(u32, NodeId)],
    root: NodeId, viewport: (f32, f32), font: &mut FontSystem,
    cache: &mut MeasureCache,
) -> Option<bool> {
    let mut pending = Vec::new();
    for &(id, tid) in candidates {
        let Some(parent) = taffy.parent(tid) else { continue };
        if taffy.style(parent).ok()?.display != taffy::Display::Block
            || taffy.style(tid).ok()?.position == taffy::Position::Absolute {
            continue;
        }
        let mut depth = 0;
        let mut ancestor = Some(parent);
        while let Some(p) = ancestor { depth += 1; ancestor = taffy.parent(p); }
        pending.push((depth, id, tid, parent));
    }
    if pending.is_empty() { return Some(false); }
    pending.sort_by_key(|&(depth, id, _, _)| (depth, id));
    let mut any_changed = false;
    for (_, id, tid, parent) in pending {
        let parent_layout = taffy.unrounded_layout(parent);
        let width = (parent_layout.size.width - parent_layout.border.left - parent_layout.border.right
            - parent_layout.padding.left - parent_layout.padding.right - parent_layout.scrollbar_size.width).max(0.0);
        let mut st = taffy.style(tid).ok()?.clone();
        let mut changed = false;
        for edge in 0..4 {
            if let style::Dim::Percent(p) = tree.get(id)?.style.padding_value(edge) {
                let value = taffy::LengthPercentage::length(width * p);
                let target = match edge { 0 => &mut st.padding.top, 1 => &mut st.padding.right,
                    2 => &mut st.padding.bottom, _ => &mut st.padding.left };
                if *target != value { *target = value; changed = true; }
            }
        }
        if changed {
            any_changed = true;
            taffy.set_style(tid, st).ok()?;
            compute_layout(taffy, tree, root, viewport, font, cache)?;
        }
    }
    Some(any_changed)
}

/// CSS 包含块修正（批准计划 §4「absolute 包含块跨 static 祖先、fixed 与视口」）。
/// Taffy 的绝对定位一律按**父盒**解析 inset，而 CSS 的包含块是：
/// - `absolute` → 最近的定位（position≠static）或 transform 祖先；
/// - `fixed` → 只有 transform 祖先会劫持它（定位祖先不算），否则初始包含块
///   （视口）。
/// Naive Modal「Teleport 到 body 的 0×0 容器里再套 fixed wrapper」的结构没有
/// 这一步会整体塌缩（2026-11-13 overlays 矩阵红样：wrapper 0×0、卡片 0 宽）。
/// 做法：布局后按真实盒算出 CSS 期望盒，再改写成 Taffy 的父相对 inset/size
/// 触发重排；深度分层收敛（与 resolve_calc_insets 同模式）。
fn resolve_containing_blocks(
    taffy: &mut TaffyTree<MeasureContext>,
    tree: &Tree,
    map: &HashMap<u32, NodeId>,
    candidates: &[(u32, NodeId)],
    t_root: NodeId,
    viewport: (f32, f32),
    font: &mut FontSystem,
    cache: &mut MeasureCache,
) -> Option<()> {
    // 每个待修正节点：CSS 期望盒 = f(包含块盒, 声明)。深度分组：父先修正，
    // 子在修正后的盒上继续。
    let mut pending = Vec::new();
    for &(id, tid) in candidates {
        let Some(node) = tree.get(id) else { continue };
        let is_fixed = node.style.position == Some(PositionKind::Fixed);
        // 包含块（引擎 id）：fixed 只认 transform 祖先；absolute 认定位或
        // transform 祖先。都不满足 → ICB（视口）。
        let mut cb: Option<u32> = None;
        let mut walk = node.parent;
        while let Some(ancestor) = walk {
            let Some(a) = tree.get(ancestor) else { break };
            if a.style.transform.is_some() { cb = Some(ancestor); break; }
            if !is_fixed && a.style.position.is_some() { cb = Some(ancestor); break; }
            walk = a.parent;
        }
        // 包含块恰为 DOM 父 → Taffy 的父盒解析就是 CSS 语义，无需修正。
        if cb == node.parent { continue; }
        let mut depth = 0;
        let mut parent = taffy.parent(tid);
        while let Some(p) = parent { depth += 1; parent = taffy.parent(p); }
        pending.push((depth, id, tid, cb));
    }
    if pending.is_empty() { return Some(()); }
    pending.sort_by_key(|&(depth, id, _, _)| (depth, id));
    let mut start = 0;
    while start < pending.len() {
        let depth = pending[start].0;
        let mut end = start;
        let mut changed = false;
        while end < pending.len() && pending[end].0 == depth {
            let (_, id, tid, cb) = pending[end];
            end += 1;
            let node = tree.get(id)?;
            let parent_tid = taffy.parent(tid)?;
            let parent_lay = taffy.unrounded_layout(parent_tid);
            let parent_origin = taffy_absolute_origin(taffy, parent_tid);
            let pad_origin = [parent_origin[0] + parent_lay.border.left,
                parent_origin[1] + parent_lay.border.top];
            let (cb_origin, cb_size) = match cb {
                Some(ancestor) => {
                    let atid = *map.get(&ancestor)?;
                    let lay = taffy.unrounded_layout(atid);
                    let origin = taffy_absolute_origin(taffy, atid);
                    (origin, [lay.size.width, lay.size.height])
                }
                None => ([0.0, 0.0], [viewport.0, viewport.1]),
            };
            let to_px = |dim: Option<style::Dim>, axis: f32| -> Option<f32> {
                match dim {
                    Some(style::Dim::Px(value)) if value.is_finite() => Some(value),
                    Some(style::Dim::Percent(pct)) if pct.is_finite() => Some(pct * axis),
                    _ => None,
                }
            };
            let mut st = taffy.style(tid).ok()?.clone();
            let previous = st.clone();
            // 引擎 inset 顺序 = taffy Rect = [top, right, bottom, left]：
            // 水平轴取 (left,right,width)，垂直轴取 (top,bottom,height)。
            for (axis, (a_css, b_css, size_css)) in [
                (0usize, (node.style.inset[3], node.style.inset[1], node.style.width)),
                (1usize, (node.style.inset[0], node.style.inset[2], node.style.height)),
            ] {
                let cb_origin = if axis == 0 { cb_origin[0] } else { cb_origin[1] };
                let cb_size = if axis == 0 { cb_size[0] } else { cb_size[1] };
                let pad_origin = if axis == 0 { pad_origin[0] } else { pad_origin[1] };
                let a = to_px(a_css, cb_size);
                let b = to_px(b_css, cb_size);
                let size = to_px(size_css, cb_size);
                let mut resolved_size = None;
                // Taffy 当前盒的绝对原点（期望盒以它为基线做平移/拉伸修正）
                let lay = taffy.unrounded_layout(tid);
                let box_size = [lay.size.width, lay.size.height];
                let (a_definite, b_definite) = (a.is_some(), b.is_some());
                let desired_origin;
                let desired_size;
                match (a_definite, b_definite) {
                    (true, true) => {
                        desired_origin = cb_origin + a.unwrap();
                        desired_size = (cb_size - a.unwrap() - b.unwrap()).max(0.0);
                        resolved_size = Some(desired_size);
                    }
                    (true, false) => {
                        desired_origin = cb_origin + a.unwrap();
                        desired_size = size.unwrap_or(box_size[axis]);
                        if size.is_some() { resolved_size = Some(desired_size); }
                    }
                    (false, true) => {
                        let edge = cb_origin + cb_size - b.unwrap();
                        desired_origin = edge - size.unwrap_or(box_size[axis]);
                        desired_size = size.unwrap_or(box_size[axis]);
                        if size.is_some() { resolved_size = Some(desired_size); }
                    }
                    (false, false) => continue,
                }
                // 改写成父相对：left = 期望原点 - 父 padding 原点；right 置 auto。
                let new_a = (desired_origin - pad_origin) as f32;
                let inset_a = taffy::LengthPercentageAuto::length(new_a);
                let inset_b = taffy::LengthPercentageAuto::auto();
                if let Some(size) = resolved_size {
                    if axis == 0 { st.size.width = Dimension::length(size); }
                    else { st.size.height = Dimension::length(size); }
                }
                if axis == 0 {
                    if st.inset.left != inset_a || st.inset.right != inset_b { changed = true; }
                    st.inset.left = inset_a;
                    st.inset.right = inset_b;
                } else {
                    if st.inset.top != inset_a || st.inset.bottom != inset_b { changed = true; }
                    st.inset.top = inset_a;
                    st.inset.bottom = inset_b;
                }
            }
            if st != previous { changed = true; taffy.set_style(tid, st).ok()?; }
        }
        if changed { compute_layout(taffy, tree, t_root, viewport, font, cache)?; }
        start = end;
    }
    Some(())
}

/// taffy 节点的绝对原点：沿 taffy 父链累加 unrounded location（根在 0,0）。
/// 调用方只传 map 里的合法节点。
fn taffy_absolute_origin(taffy: &TaffyTree<MeasureContext>, mut tid: NodeId) -> [f32; 2] {
    let mut origin = [0.0f32, 0.0];
    loop {
        let lay = taffy.unrounded_layout(tid);
        origin[0] += lay.location.x;
        origin[1] += lay.location.y;
        match taffy.parent(tid) { Some(parent) => tid = parent, None => break }
    }
    origin
}

fn resolve_calc_insets(
    taffy: &mut TaffyTree<MeasureContext>,
    tree: &Tree,
    map: &HashMap<u32, NodeId>,
    candidates: &[(u32, NodeId)],
    t_root: NodeId,
    viewport: (f32, f32),
    font: &mut FontSystem,
    cache: &mut MeasureCache,
) -> Option<()> {
    let mut pending = Vec::with_capacity(candidates.len());
    for &(id, tid) in candidates {
        let mut depth = 0;
        let mut parent = taffy.parent(tid);
        while let Some(p) = parent { depth += 1; parent = taffy.parent(p); }
        pending.push((depth, id, tid));
    }
    if pending.is_empty() { return Some(()); }
    pending.sort_by_key(|&(depth, id, _)| (depth, id));
    let mut start = 0;
    while start < pending.len() {
        let depth = pending[start].0;
        let mut end = start;
        let mut changed = false;
        while end < pending.len() && pending[end].0 == depth {
            let (_, id, tid) = pending[end];
            let basis = calc_inset_basis(taffy, tid, viewport)?;
            let size_basis = css_size_basis(taffy, tree, map, id, tid, viewport)?;
            let mut st = taffy.style(tid).ok()?.clone();
            let previous = st.clone();
            for (edge, calc) in tree.get(id)?.style.inset_calc.iter().enumerate() {
                if tree.get(id)?.style.position == Some(PositionKind::Sticky) { continue; }
                let Some(calc) = calc else { continue };
                let axis = if edge == 0 || edge == 2 { basis.height } else { basis.width };
                let px = calc.percent * axis + calc.px;
                if !px.is_finite() { return None; }
                let target = match edge { 0 => &mut st.inset.top, 1 => &mut st.inset.right,
                    2 => &mut st.inset.bottom, _ => &mut st.inset.left };
                let resolved = taffy::LengthPercentageAuto::length(px);
                if *target != resolved { *target = resolved; changed = true; }
            }
            for (axis, calc) in tree.get(id)?.style.size_calc.iter().enumerate() {
                let Some(calc) = calc else { continue };
                let basis = if axis == 0 { size_basis.width } else { size_basis.height };
                let px = calc.percent * basis + calc.px;
                if !px.is_finite() { return None; }
                let target = if axis == 0 { &mut st.size.width } else { &mut st.size.height };
                let resolved = Dimension::length(px.max(0.0));
                if *target != resolved { *target = resolved; changed = true; }
            }
            for (index, math) in tree.get(id)?.style.size_math.iter().enumerate() {
                let Some(math) = math else { continue; };
                let axis = if index % 2 == 0 { size_basis.width } else { size_basis.height };
                let value = math.resolve(axis)?.max(0.0);
                let changed_here = match index {
                    0 | 1 => {
                        let target = if index == 0 { &mut st.size.width } else { &mut st.size.height };
                        let resolved = Dimension::length(value);
                        let changed = *target != resolved;
                        *target = resolved;
                        changed
                    },
                    _ => {
                        let target = match index { 2 => &mut st.min_size.width, 3 => &mut st.min_size.height,
                            4 => &mut st.max_size.width, _ => &mut st.max_size.height };
                        let resolved = taffy::LengthPercentageAuto::length(value);
                        let changed = *target != resolved;
                        *target = resolved;
                        changed
                    },
                };
                changed |= changed_here;
            }
            if st != previous { taffy.set_style(tid, st).ok()?; }
            end += 1;
        }
        if changed { compute_layout(taffy, tree, t_root, viewport, font, cache)?; }
        start = end;
    }
    Some(())
}

fn css_size_basis(taffy: &TaffyTree<MeasureContext>, tree: &Tree, map: &HashMap<u32, NodeId>,
    id: u32, tid: NodeId, viewport: (f32, f32)) -> Option<Size<f32>> {
    let node = tree.get(id)?;
    if !matches!(node.style.position, Some(PositionKind::Absolute | PositionKind::Fixed)) {
        return calc_inset_basis(taffy, tid, viewport);
    }
    let fixed = node.style.position == Some(PositionKind::Fixed);
    let mut ancestor = node.parent;
    for _ in 0..128 {
        let Some(id) = ancestor else { return Some(Size { width: viewport.0, height: viewport.1 }); };
        let node = tree.get(id)?;
        if node.style.transform.is_some() || !fixed && node.style.position.is_some() {
            let parent = *map.get(&id)?;
            if Some(parent) == taffy.parent(tid) { return calc_inset_basis(taffy, tid, viewport); }
            let layout = taffy.unrounded_layout(parent);
            return Some(Size {
                width: (layout.size.width - layout.border.left - layout.border.right - layout.scrollbar_size.width).max(0.0),
                height: (layout.size.height - layout.border.top - layout.border.bottom - layout.scrollbar_size.height).max(0.0),
            });
        }
        ancestor = node.parent;
    }
    None
}

/// 与 Taffy 的百分比 inset 参照物同源：absolute = 父 padding box（扣 border
/// 与 scrollbar）；relative = content box。grid 则使用其实际分配的 grid area，
/// 不把多列中的一个单元误当整个容器。无父的根使用可用视口。
fn calc_inset_basis(taffy: &TaffyTree<MeasureContext>, tid: NodeId, viewport: (f32, f32)) -> Option<Size<f32>> {
    let Some(parent) = taffy.parent(tid) else {
        return Some(Size { width: viewport.0, height: viewport.1 });
    };
    let lay = taffy.unrounded_layout(parent);
    let absolute = taffy.style(tid).ok()?.position == taffy::Position::Absolute;
    let padding_box = taffy::Rect {
        left: lay.border.left,
        right: lay.size.width - lay.border.right - lay.scrollbar_size.width,
        top: lay.border.top,
        bottom: lay.size.height - lay.border.bottom - lay.scrollbar_size.height,
    };
    if taffy.style(parent).ok()?.display == taffy::Display::Grid {
        let taffy::DetailedLayoutInfo::Grid(info) = taffy.detailed_layout_info(parent) else { return None };
        if absolute {
            let st = taffy.style(tid).ok()?;
            let area = info.resolve_absolute_grid_area(st.grid_row.clone(), st.grid_column.clone(),
                taffy::Direction::Ltr, padding_box);
            return Some(Size { width: area.right - area.left, height: area.bottom - area.top });
        }
        let siblings = taffy.children(parent).ok()?;
        let index = siblings.iter().filter(|&&child| taffy.style(child).is_ok_and(|s|
            s.position != taffy::Position::Absolute && s.display != taffy::Display::None))
            .position(|&child| child == tid)?;
        return info.item_grid_area(index).map(|(_, size)| size);
    }
    Some(Size {
        width: (padding_box.right - padding_box.left
            - if absolute { 0.0 } else { lay.padding.left + lay.padding.right }).max(0.0),
        height: (padding_box.bottom - padding_box.top
            - if absolute { 0.0 } else { lay.padding.top + lay.padding.bottom }).max(0.0),
    })
}

fn collect_rects(
    taffy: &TaffyTree<MeasureContext>,
    tree: &Tree,
    id: u32,
    tid: NodeId,
    map: &HashMap<u32, NodeId>,
    parent_unrounded: [f32; 2],
    parent_translate: [f32; 2],
    rects: &mut HashMap<u32, AbsRect>,
) {
    if !shown(tree, id) {
        return;
    }
    let Ok(lay) = taffy.layout(tid) else { return };
    let raw = taffy.unrounded_layout(tid);
    let Some(node) = tree.get(id) else { return };
    // Pure translations keep the existing cheap coordinate path. Other affine
    // transforms are applied from the final box once the full layout is known.
    let translation = node.style.transform.as_ref()
        .and_then(|transform| transform.resolve([lay.size.width,lay.size.height]))
        .filter(|matrix| matrix.is_translation());
    let [tx,ty] = translation.map_or([0.0;2], |matrix| [matrix.0[4],matrix.0[5]]);
    // Taffy sizes are differences of snapped cumulative UNROUNDED edges, even
    // though its final locations are rounded parent-relative offsets. Summing
    // those final offsets mixes phases and can make adjacent boxes overlap.
    // Match Taffy 0.14's floor(v + 0.5), including negative half ties. Visual
    // translations stay outside that snap and never enter descendants' layout.
    let origin = [parent_unrounded[0] + raw.location.x, parent_unrounded[1] + raw.location.y];
    let translate = [parent_translate[0] + tx, parent_translate[1] + ty];
    let abs_x = (origin[0] + 0.5).floor() + translate[0];
    let abs_y = (origin[1] + 0.5).floor() + translate[1];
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
    for &child in &node.children {
        if let Some(&ctid) = map.get(&child) {
            collect_rects(taffy, tree, child, ctid, map, origin, translate, rects);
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
pub(crate) fn default_display(tag: &str) -> DisplayKind {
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
/// 未列出的标签（自定义控件 ROOT/OVL/panel…、inline 元素与 `tr`）
/// 一律 Flex；`td`/`th` 的内容按 Block 排，列宽仍由 table 回填层统一。
fn ua_display(tag: &str) -> DisplayKind {
    const BLOCK_TAGS: &[&str] = &[
        "html", "body", "div", "p", "h1", "h2", "h3", "h4", "h5", "h6", "ul", "ol", "li", "dl",
        "dt", "dd", "blockquote", "pre", "hr", "form", "fieldset", "legend", "table", "thead",
        "tbody", "tfoot", "caption", "td", "th", "section", "article", "header", "footer", "nav", "main",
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
        Overflow, Point, Position,
    };
    let border = s.effective_border();
    let spacing = |value: style::Dim| match value {
        style::Dim::Px(px) => LengthPercentage::length(px),
        style::Dim::Percent(p) => LengthPercentage::percent(p),
        style::Dim::Auto => LengthPercentage::length(0.0), // padding/gap parser rejects auto
    };
    let display = match s.display.unwrap_or_else(|| default_display(tag)) {
        DisplayKind::Block => Display::Block,
        DisplayKind::Flex => Display::Flex,
        DisplayKind::Grid => Display::Grid,
        DisplayKind::None => Display::None,
    };
    let ua_button = tag == "button" && s.display.is_none();
    let justify = s.justify_content.or(if ua_button { Some(ContentAlign::Center) } else { None });
    let items = s.align_items.or(if ua_button { Some(ItemsAlign::Center) } else { None });
    let overflow = |o: Option<OverflowKind>| match o.unwrap_or(OverflowKind::Visible) {
        OverflowKind::Visible => Overflow::Visible,
        OverflowKind::Hidden => Overflow::Hidden,
        OverflowKind::Clip => Overflow::Clip,
        OverflowKind::Scroll | OverflowKind::Auto => Overflow::Scroll,
    };
    taffy::Style {
        display,
        box_sizing: match s.box_sizing {
            Some(style::BoxSizing::ContentBox) => taffy::BoxSizing::ContentBox,
            Some(style::BoxSizing::BorderBox) | None => taffy::BoxSizing::BorderBox,
        },
        position: match s.position.unwrap_or(PositionKind::Relative) {
            PositionKind::Relative | PositionKind::Sticky => Position::Relative,
            PositionKind::Absolute | PositionKind::Fixed => Position::Absolute,
        },
        inset: if s.position == Some(PositionKind::Sticky) { taffy::Rect::auto() } else { taffy::Rect {
            top: map_inset(s.inset[0]),
            right: map_inset(s.inset[1]),
            bottom: map_inset(s.inset[2]),
            left: map_inset(s.inset[3]),
        } },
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
        justify_content: match (display, justify) {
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
        align_items: Some(map_items_align(items.unwrap_or(ItemsAlign::Stretch))),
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
            width: spacing(s.gap_value(1)),
            height: spacing(s.gap_value(0)),
        },
        padding: taffy::Rect {
            left: spacing(s.padding_value(3)),
            right: spacing(s.padding_value(1)),
            top: spacing(s.padding_value(0)),
            bottom: spacing(s.padding_value(2)),
        },
        margin: taffy::Rect {
            left: map_inset(Some(s.margin_value(3))),
            right: map_inset(Some(s.margin_value(1))),
            top: map_inset(Some(s.margin_value(0))),
            bottom: map_inset(Some(s.margin_value(2))),
        },
        flex_grow: s.flex_grow.unwrap_or(0.0),
        flex_shrink: s.flex_shrink.unwrap_or(1.0),
        flex_basis: map_dim(s.flex_basis),
        border: taffy::Rect {
            left: LengthPercentage::length(border.left),
            right: LengthPercentage::length(border.right),
            top: LengthPercentage::length(border.top),
            bottom: LengthPercentage::length(border.bottom),
        },
        aspect_ratio: s.intrinsic_ratio,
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

// flex-basis 保留 CSS 声明，不把全部零 basis 改 auto。绝对定位的 auto 宽度
// 由 resolve_shrink_to_fit_widths 隔离测量；浮层 212px 与定宽多项 150/150
// 分别有行为锁，不能靠全局改 basis 让一侧通过、另一侧失真。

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
        let mut tree = Tree::product();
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
    fn settled_math_and_containing_block_corrections_do_not_dirty_unchanged_taffy_styles() {
        let mut tree = Tree::new();
        tree.replay(&parse_ops(concat!(
            "c\x1f1\x1fROOT\x1ey\x1f1\x1fwidth\x1f400px\x1ey\x1f1\x1fheight\x1f300px\x1e",
            "c\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fwidth\x1f200px\x1ey\x1f2\x1fheight\x1f100px\x1e",
            "c\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-\x1ey\x1f3\x1fposition\x1ffixed\x1ey\x1f3\x1fright\x1f20px\x1ey\x1f3\x1fbottom\x1f20px\x1e",
            "y\x1f3\x1fwidth\x1f100px\x1ey\x1f3\x1fheight\x1f40px\x1e",
            "c\x1f4\x1fdiv\x1ei\x1f4\x1f1\x1f-\x1ey\x1f4\x1fwidth\x1fcalc(100% - 20px)\x1ey\x1f4\x1fheight\x1f30px"
        )));
        tree.resolve_native_styles_scaled(crate::vline::sheet::ThemeKind::Light, 400.0, 300.0, 1.0);
        let mut taffy = TaffyTree::<MeasureContext>::new();
        let mut map = HashMap::new();
        let mut text_map = HashMap::new();
        let mut hints = LayoutPassHints::default();
        create_nodes(&mut taffy, &tree, 1, &mut map, &mut text_map, &mut hints).unwrap();
        set_children(&mut taffy, &tree, 1, &map, &text_map).unwrap();
        let root = map[&1];
        let mut font = FontSystem::new_with_locale_and_db("en-US".into(), Default::default());
        let mut cache = MeasureCache::default();
        compute_layout(&mut taffy, &tree, root, (400.0, 300.0), &mut font, &mut cache).unwrap();
        resolve_containing_blocks(&mut taffy, &tree, &map, &hints.abs_or_fixed, root, (400.0, 300.0), &mut font, &mut cache).unwrap();
        resolve_calc_insets(&mut taffy, &tree, &map, &hints.calc_or_math, root, (400.0, 300.0), &mut font, &mut cache).unwrap();
        compute_layout(&mut taffy, &tree, root, (400.0, 300.0), &mut font, &mut cache).unwrap();
        let final_fixed = *taffy.unrounded_layout(map[&3]);
        let final_math = *taffy.unrounded_layout(map[&4]);
        resolve_containing_blocks(&mut taffy, &tree, &map, &hints.abs_or_fixed, root, (400.0, 300.0), &mut font, &mut cache).unwrap();
        resolve_calc_insets(&mut taffy, &tree, &map, &hints.calc_or_math, root, (400.0, 300.0), &mut font, &mut cache).unwrap();
        for id in [1, 2, 3, 4] {
            assert!(!taffy.dirty(map[&id]).unwrap(), "settled correction must retain cache for id={id}; no-value-change writes cannot invalidate its ancestors");
        }
        assert_eq!(*taffy.unrounded_layout(map[&3]), final_fixed);
        assert_eq!(*taffy.unrounded_layout(map[&4]), final_math);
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
        let mut tree = Tree::product();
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
    fn affine_size_calc_uses_the_real_containing_box_not_the_viewport() {
        for dpi in [1.0, 1.5, 2.0] {
            for parent in [16.0, 32.0] {
                for in_sheet in [false, true] {
                    let mut tree = Tree::new();
                    tree.replay(&parse_ops(concat!(
                        "c\x1f1\x1fROOT\x1ey\x1f1\x1fwidth\x1f800px\x1ey\x1f1\x1fheight\x1f600px\x1e",
                        "c\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fposition\x1fabsolute\x1e",
                        "y\x1f2\x1fleft\x1f20px\x1ey\x1f2\x1ftop\x1f20px\x1e",
                        "c\x1f3\x1fspan\x1ei\x1f3\x1f2\x1f-\x1ep\x1f3\x1fclass\x1finner\x1e",
                        "y\x1f3\x1fposition\x1fabsolute\x1ey\x1f3\x1fleft\x1f4px\x1ey\x1f3\x1ftop\x1f4px"
                    )));
                    tree.replay(&parse_ops(&format!("y\x1f2\x1fwidth\x1f{parent}px\x1ey\x1f2\x1fheight\x1f{parent}px")));
                    if in_sheet {
                        tree.styles = super::super::StyleSet::new("", "", "1000\t,,,inner,,,\twidth\tcalc(100% - 8px)\theight\tcalc(100% - 8px)\n", "");
                    } else {
                        tree.replay(&parse_ops("y\x1f3\x1fwidth\x1fcalc(100% - 8px)\x1ey\x1f3\x1fheight\x1fcalc(100% - 8px)"));
                    }
                    tree.resolve_native_styles_scaled(crate::vline::sheet::ThemeKind::Light, 800.0, 600.0, dpi);
                    let layout = VLayout::build(&tree, 800.0 * dpi, 600.0 * dpi).unwrap();
                    let rect = layout.rects[&3];
                    assert_eq!([rect.w, rect.h], [(parent - 8.0) * dpi; 2],
                        "size calc containing={parent} dpi={dpi} sheet={in_sheet} actual={rect:?}");
                    assert_eq!([rect.x, rect.y], [24.0 * dpi; 2]);
                    tree.replay(&parse_ops("y\x1f3\x1ftransition\x1fwidth 200ms linear\x1ey\x1f3\x1fwidth\x1fcalc(100% - 8px)"));
                    let start = std::time::Instant::now();
                    let mut timeline = crate::vline::animation::TransitionTimeline::default();
                    let mut animations = crate::vline::animation::AnimationTimeline::default();
                    let resolve = |tree: &mut Tree, timeline: &mut crate::vline::animation::TransitionTimeline,
                        animations: &mut crate::vline::animation::AnimationTimeline, now| {
                        tree.resolve_native_styles_scaled_vars_state_at(crate::vline::sheet::ThemeKind::Light,
                            800.0, 600.0, dpi, &Default::default(), Default::default(), timeline, animations, now);
                        VLayout::build(tree, 800.0 * dpi, 600.0 * dpi).unwrap()
                    };
                    resolve(&mut tree, &mut timeline, &mut animations, start);
                    tree.replay(&parse_ops("y\x1f3\x1fwidth\x1fcalc(50% - 4px)"));
                    resolve(&mut tree, &mut timeline, &mut animations, start);
                    let layout = resolve(&mut tree, &mut timeline, &mut animations, start + std::time::Duration::from_millis(100));
                    let sizes: serde_json::Value = serde_json::from_str(&layout.rects_json_at(800.0 * dpi, 600.0 * dpi, dpi)).unwrap();
                    let width = sizes["sizes"]["3"][0].as_f64().unwrap();
                    assert!((width - (parent as f64 * 0.75 - 6.0)).abs() <= 0.01,
                        "interpolated size calc preserves percent and px: used={width} parent={parent} dpi={dpi} sheet={in_sheet}");
                }
            }
        }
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
        let mut tree = Tree::product();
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
        let mut tree = Tree::product();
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
        let mut tree = Tree::product();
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
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 400.0, 300.0).expect("layout");
        let float = *layout.rects.get(&3).expect("浮层 rect");
        let (x, y) = (float.x + float.w / 2.0, float.y + float.h / 2.0);
        assert_eq!(layout.hit_test(&tree, x, y), Some(3), "重叠处须命中浮层（与绘制同层序）");
        assert_eq!(layout.hit_test_deep(&tree, x, y), Some(3), "深命中同口径");
        // 浮层之外只落在背景板上 → 仍命中背景板（提升层不得吞掉全屏点击）
        assert_eq!(layout.hit_test(&tree, float.x + float.w + 40.0, y), Some(2));
        // 判据口径同源：上下文判定（z-index:60 建上下文，背景板不建）
        assert!(crate::vline::paint::creates_stacking_context(
            tree.get(3).expect("node 3")
        ));
        assert!(!crate::vline::paint::creates_stacking_context(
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
        let mut tree = Tree::product();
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
        let mut tree = Tree::product();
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
        let mut tree = Tree::product();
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
        let mut tree = Tree::product();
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
        let mut tree = Tree::product();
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
        let mut tree = Tree::product();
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
        let mut tree = Tree::product();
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
        let mut tree = Tree::product();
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
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 800.0, 600.0).expect("layout");
        let panel = layout.rects.get(&2).unwrap();
        let label = layout.rects.get(&3).unwrap();
        assert_eq!(label.x - panel.x, 20.0, "label 应在 panel 左 padding 之后");
        assert_eq!(label.y - panel.y, 20.0, "label 应在 panel 上 padding 之后");
    }

    #[test]
    fn about_table_columns_and_narrow_modal_remain_within_viewport() {
        let raw = [
            "c\x1f1\x1fROOT", "c\x1f2\x1fdiv", "i\x1f2\x1f1\x1f-", "p\x1f2\x1fclass\x1fmodal-overlay",
            "c\x1f3\x1fdiv", "i\x1f3\x1f2\x1f-", "p\x1f3\x1fclass\x1fmodal modal-about",
            "c\x1f4\x1fdiv", "i\x1f4\x1f3\x1f-", "p\x1f4\x1fclass\x1fmodal-body",
            "i\x1f5\x1f4\x1f-", "c\x1f5\x1ftable", "p\x1f5\x1fclass\x1fabout-mem-table",
            "i\x1f6\x1f5\x1f-", "c\x1f6\x1ftbody",
            "i\x1f7\x1f6\x1f-", "c\x1f7\x1ftr",
            "i\x1f8\x1f7\x1f-", "c\x1f8\x1ftd", "s\x1f8\x1f主进程",
            "i\x1f9\x1f7\x1f-", "c\x1f9\x1ftd", "p\x1f9\x1fclass\x1fnum", "s\x1f9\x1f123 MB",
            "i\x1f10\x1f7\x1f-", "c\x1f10\x1ftd", "p\x1f10\x1fclass\x1fnum", "s\x1f10\x1f40 MB",
        ].join("\x1e");
        let mut tree = Tree::product(); tree.replay(&parse_ops(&raw));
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
        let mut tree = Tree::product();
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
        let mut tree = Tree::product();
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
            "c\x1f3\x1fdiv", "i\x1f3\x1f2\x1f-", "p\x1f3\x1fclass\x1foverlay",
            "y\x1f3\x1fposition\x1fabsolute", "y\x1f3\x1finset\x1f0",
            "i\x1f4\x1f2\x1f-", "c\x1f4\x1fdiv", "p\x1f4\x1fclass\x1fpop",
            "y\x1f4\x1fposition\x1fabsolute", "y\x1f4\x1ftop\x1f8px", "y\x1f4\x1fright\x1f12px",
            "y\x1f4\x1fwidth\x1f100px", "y\x1f4\x1fheight\x1f20px",
        ].join("\x1e");
        let mut tree = Tree::product();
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
    fn fixed_overlay_covers_the_viewport_across_a_zero_static_container() {
        // Naive Modal 的真实结构：Teleport 容器（fixed，0×0）里再套一层 fixed
        // wrapper（inset:0）。CSS 里 fixed 只被 transform 祖先劫持——定位祖先
        // 不算——所以 wrapper 必须盖住初始包含块（视口），而不是 0×0 的父盒。
        let raw = [
            "c\x1f1\x1fROOT", "y\x1f1\x1fdisplay\x1fblock",
            "c\x1f2\x1fdiv", "i\x1f2\x1f1\x1f-", "p\x1f2\x1fclass\x1fn-modal-container",
            "y\x1f2\x1fposition\x1ffixed", "y\x1f2\x1fwidth\x1f0px", "y\x1f2\x1fheight\x1f0px",
            "c\x1f3\x1fdiv", "i\x1f3\x1f2\x1f-", "p\x1f3\x1fclass\x1fn-modal-body-wrapper",
            "y\x1f3\x1fposition\x1ffixed", "y\x1f3\x1fleft\x1f0px", "y\x1f3\x1fright\x1f0px",
            "y\x1f3\x1ftop\x1f0px", "y\x1f3\x1fbottom\x1f0px",
        ].join("\x1e");
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 800.0, 600.0).expect("layout");
        let wrapper = layout.rects[&3];
        assert_eq!((wrapper.x, wrapper.y, wrapper.w, wrapper.h), (0.0, 0.0, 800.0, 600.0),
            "fixed wrapper 必须盖住视口（不是 0×0 的 Teleport 容器）: {wrapper:?}");
    }

    #[test]
    fn absolute_uses_the_nearest_positioned_ancestor_across_static_ones() {
        // absolute 跨过 static 祖先：包含块 = 最近定位祖先的 padding box。
        let raw = [
            "c\x1f1\x1fROOT", "y\x1f1\x1fdisplay\x1fblock",
            "c\x1f2\x1fdiv", "i\x1f2\x1f1\x1f-", "p\x1f2\x1fclass\x1fpage",
            "y\x1f2\x1fposition\x1fabsolute", "y\x1f2\x1fleft\x1f100px", "y\x1f2\x1ftop\x1f50px",
            "y\x1f2\x1fwidth\x1f400px", "y\x1f2\x1fheight\x1f300px",
            "c\x1f3\x1fdiv", "i\x1f3\x1f2\x1f-", "p\x1f3\x1fclass\x1fstatic-mid",
            "y\x1f3\x1fmargin-left\x1f40px",
            "c\x1f4\x1fdiv", "i\x1f4\x1f3\x1f-", "p\x1f4\x1fclass\x1fbadge",
            "y\x1f4\x1fposition\x1fabsolute", "y\x1f4\x1fleft\x1f10px", "y\x1f4\x1ftop\x1f10px",
            "y\x1f4\x1fwidth\x1f40px", "y\x1f4\x1fheight\x1f20px",
        ].join("\x1e");
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 800.0, 600.0).expect("layout");
        let badge = layout.rects[&4];
        assert_eq!((badge.x, badge.y), (110.0, 60.0),
            "absolute 必须锚到定位页面 (100,50)+inset(10,10)，而不是 static 中间层: {badge:?}");
        assert_eq!((badge.w, badge.h), (40.0, 20.0));
    }

    #[test]
    fn fixed_ignores_positioned_ancestors_but_not_transformed_ones() {
        // 定位祖先（absolute 容器）不劫持 fixed；transform 祖先劫持。
        let raw = [
            "c\x1f1\x1fROOT", "y\x1f1\x1fdisplay\x1fblock",
            "c\x1f2\x1fdiv", "i\x1f2\x1f1\x1f-", "p\x1f2\x1fclass\x1fcontainer",
            "y\x1f2\x1fposition\x1fabsolute", "y\x1f2\x1fleft\x1f200px", "y\x1f2\x1ftop\x1f200px",
            "y\x1f2\x1fwidth\x1f100px", "y\x1f2\x1fheight\x1f100px",
            "c\x1f3\x1fdiv", "i\x1f3\x1f2\x1f-", "p\x1f3\x1fclass\x1fwrapper",
            "y\x1f3\x1fposition\x1ffixed", "y\x1f3\x1fleft\x1f0px", "y\x1f3\x1fright\x1f0px",
            "y\x1f3\x1ftop\x1f0px", "y\x1f3\x1fbottom\x1f0px",
        ].join("\x1e");
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 800.0, 600.0).expect("layout");
        let wrapper = layout.rects[&3];
        assert_eq!((wrapper.x, wrapper.y, wrapper.w, wrapper.h), (0.0, 0.0, 800.0, 600.0),
            "定位祖先不劫持 fixed: {wrapper:?}");
    }

    #[test]
    fn root_level_absolute_resolves_insets_against_the_root_box_boundary() {
        // ICB（批准计划 §4「fixed 与滚动关系」）：fixed/根级 absolute 的包含块
        // 是**初始包含块（视口）**——fixed 只被 transform 祖先劫持，定位祖先与
        // 根盒都不参与。2026-11-11 消息矩阵的负坐标红样（y=-42.29 出画面）即
        // 旧「按根盒解析」边界的产品化后果；通知/消息 provider 不 Teleport、
        // 产品根盒本就满视口，行为不变。
        let raw = [
            "c\x1f1\x1fROOT", "y\x1f1\x1fdisplay\x1fblock",
            "c\x1f2\x1fdiv", "i\x1f2\x1f1\x1f-",
            "y\x1f2\x1fposition\x1fabsolute", "y\x1f2\x1fleft\x1f0", "y\x1f2\x1ftop\x1f0",
            "y\x1f2\x1fwidth\x1f960px", "y\x1f2\x1fheight\x1f640px",
            "c\x1f3\x1fdiv", "i\x1f3\x1f1\x1f-", "p\x1f3\x1fclass\x1ftoast",
            "y\x1f3\x1fposition\x1ffixed", "y\x1f3\x1fleft\x1f0", "y\x1f3\x1fright\x1f0",
            "y\x1f3\x1fbottom\x1f4px", "y\x1f3\x1fheight\x1f50px",
            "c\x1f4\x1fdiv", "i\x1f4\x1f1\x1f-", "p\x1f4\x1fclass\x1fautoheight",
            "y\x1f4\x1fposition\x1ffixed", "y\x1f4\x1fbottom\x1f12px",
            "c\x1f5\x1fdiv", "i\x1f5\x1f4\x1f-", "y\x1f5\x1fwidth\x1f100px", "y\x1f5\x1fheight\x1f40px",
        ].join("\x1e");
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 800.0, 600.0).expect("layout");
        let toast = layout.rects[&3];
        assert_eq!((toast.x, toast.y, toast.w, toast.h), (0.0, 546.0, 800.0, 50.0),
            "fixed bottom:4px 锚进视口底缘（600-4-50）: {toast:?}");
        let auto = layout.rects[&4];
        assert_eq!(auto.y, 548.0, "auto 高 fixed 按 bottom:12 锚进视口（600-12-40）");
        assert_eq!(auto.h, 40.0, "容器高度来自内容");
        // 定位祖先内仍按定位祖先盒语义（既有契约不受影响）。
        assert_eq!(layout.rects[&2].w, 960.0);
        // Flex 根（mountNative 的 'ROOT' 模型，通知矩阵实际结构）：ICB 语义一致。
        let raw_flex = [
            "c\x1f1\x1fROOT",
            "c\x1f3\x1fdiv", "i\x1f3\x1f1\x1f-", "p\x1f3\x1fclass\x1fautoheight",
            "y\x1f3\x1fposition\x1ffixed", "y\x1f3\x1fbottom\x1f12px",
            "c\x1f5\x1fdiv", "i\x1f5\x1f3\x1f-", "y\x1f5\x1fwidth\x1f100px", "y\x1f5\x1fheight\x1f40px",
        ].join("\x1e");
        let mut flex_tree = Tree::product();
        flex_tree.replay(&parse_ops(&raw_flex));
        let flex_layout = VLayout::build(&flex_tree, 800.0, 600.0).expect("flex layout");
        let flex_auto = flex_layout.rects[&3];
        assert_eq!(flex_auto.h, 40.0, "Flex 根下容器高度同样来自内容");
        assert_eq!(flex_auto.y, 548.0,
            "Flex 根下 bottom:12px 同样锚进视口（600-12-40）");
    }

    #[test]
    fn native_switch_calc_thumb_moves_in_rail_and_cascade_returns_to_base() {
        let raw = [
            "c\x1f1\x1fROOT", "y\x1f1\x1fdisplay\x1fflex",
            "y\x1f1\x1falign-items\x1fflex-start",
            "c\x1f2\x1fdiv", "i\x1f2\x1f1\x1f-", "p\x1f2\x1fclass\x1fn-switch",
            "y\x1f2\x1f--n-width\x1f40px", "y\x1f2\x1f--n-height\x1f22px",
            "y\x1f2\x1f--n-rail-width\x1f40px", "y\x1f2\x1f--n-rail-height\x1f22px",
            "y\x1f2\x1f--n-button-width\x1f18px", "y\x1f2\x1f--n-button-width-pressed\x1f22px",
            "y\x1f2\x1f--n-button-height\x1f18px", "y\x1f2\x1f--n-offset\x1f2px",
            "c\x1f3\x1fdiv", "i\x1f3\x1f2\x1f-", "p\x1f3\x1fclass\x1fn-switch__rail",
            "c\x1f4\x1fdiv", "i\x1f4\x1f3\x1f-", "p\x1f4\x1fclass\x1fn-switch__button",
        ].join("\x1e");
        let mut font = FontSystem::new();
        for dpi in [1.0, 2.0] {
            let mut tree = Tree::product();
            tree.replay(&parse_ops(&raw));
            let mut off_x = 0.0;
            for (class, want) in [("n-switch", 2.0), ("n-switch n-switch--active", 20.0), ("n-switch", 2.0)] {
                tree.replay(&parse_ops(&format!("p\x1f2\x1fclass\x1f{class}")));
                tree.resolve_native_styles_scaled(crate::vline::sheet::ThemeKind::Light, 1600.0, 900.0, dpi);
                let layout = VLayout::build_with_font(&tree, 1600.0 * dpi, 900.0 * dpi, Some(&mut font)).unwrap();
                let (rail, thumb) = (layout.rects[&3], layout.rects[&4]);
                assert_eq!(rail.w, 40.0 * dpi, "rail at dpi={dpi}");
                assert_eq!(thumb.w, 18.0 * dpi, "native max-width remains authoritative");
                assert_eq!(thumb.x - rail.x, want * dpi, "{class} dpi={dpi}: rail={rail:?} thumb={thumb:?}");
                if want == 2.0 { off_x = thumb.x; }
                else { assert_eq!(thumb.x - off_x, 18.0 * dpi, "active must move, not grow"); }
            }
            // Inline expressions must use the same deferred parser, not parse_dim => Auto.
            tree.replay(&parse_ops("y\x1f4\x1fleft\x1fcalc(100% - 18px - 2px)"));
            tree.resolve_native_styles_scaled(crate::vline::sheet::ThemeKind::Light, 1600.0, 900.0, dpi);
            let layout = VLayout::build_with_font(&tree, 1600.0 * dpi, 900.0 * dpi, Some(&mut font)).unwrap();
            assert_eq!(layout.rects[&4].x - layout.rects[&3].x, 20.0 * dpi);
            tree.replay(&parse_ops("y\x1f4\x1fleft\x1f2px"));
            tree.resolve_native_styles_scaled(crate::vline::sheet::ThemeKind::Light, 1600.0, 900.0, dpi);
            assert_eq!(tree.get(4).unwrap().style.inset_calc[3], None);
            let layout = VLayout::build_with_font(&tree, 1600.0 * dpi, 900.0 * dpi, Some(&mut font)).unwrap();
            assert_eq!(layout.rects[&4].x - layout.rects[&3].x, 2.0 * dpi);
        }
    }

    #[test]
    fn generic_calc_insets_use_parent_padding_or_content_box_on_all_edges() {
        let mut font = FontSystem::new();
        for display in ["block", "flex"] {
            for position in ["absolute", "relative"] {
                for dpi in [1.0, 2.0] {
                    // CSS 语义：absolute 的包含块 = 最近定位祖先——本测试锁
                    // 「cb=父盒」的解析口径，父必须定位（relative）。
                    let parent_position = if position == "absolute" { "y\x1f2\x1fposition\x1frelative\x1e" } else { "" };
                    let raw = format!(
                        "c\x1f1\x1fROOT\x1ey\x1f1\x1fdisplay\x1fflex\x1ey\x1f1\x1falign-items\x1fflex-start\x1e\
                         c\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fdisplay\x1f{display}\x1e\
                         {parent_position}\
                         y\x1f2\x1fwidth\x1f120px\x1ey\x1f2\x1fheight\x1f80px\x1e\
                         y\x1f2\x1fpadding\x1f10px\x1ey\x1f2\x1fborder\x1f4px solid #000\x1e\
                         c\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-\x1ey\x1f3\x1fposition\x1f{position}\x1e\
                         y\x1f3\x1fwidth\x1f10px\x1ey\x1f3\x1fheight\x1f8px");
                    let mut base = Tree::product();
                    base.replay(&parse_ops(&raw));
                    base.resolve_native_styles_scaled(crate::vline::sheet::ThemeKind::Light, 1600.0, 900.0, dpi);
                    let baseline = VLayout::build_with_font(&base, 1600.0 * dpi, 900.0 * dpi, Some(&mut font)).unwrap();
                    for (edge, horizontal, negative) in [("top", false, false), ("right", true, true),
                        ("bottom", false, true), ("left", true, false)] {
                        let mut tree = base.clone();
                        tree.replay(&parse_ops(&format!("y\x1f3\x1f{edge}\x1fcalc(50% - 6px)")));
                        tree.resolve_native_styles_scaled(crate::vline::sheet::ThemeKind::Light, 1600.0, 900.0, dpi);
                        let layout = VLayout::build_with_font(&tree, 1600.0 * dpi, 900.0 * dpi, Some(&mut font)).unwrap();
                        let (parent, child) = (layout.rects[&2], layout.rects[&3]);
                        let basis = (if horizontal { parent.w } else { parent.h })
                            - (if position == "absolute" { 8.0 } else { 28.0 }) * dpi;
                        let inset = basis * 0.5 - 6.0 * dpi;
                        let actual = if position == "relative" {
                            let original = baseline.rects[&3];
                            if horizontal { child.x - original.x } else { child.y - original.y }
                        } else if horizontal {
                            if negative { parent.x + parent.w - 4.0 * dpi - child.x - child.w }
                            else { child.x - parent.x - 4.0 * dpi }
                        } else if negative {
                            parent.y + parent.h - 4.0 * dpi - child.y - child.h
                        } else { child.y - parent.y - 4.0 * dpi };
                        let want = if position == "relative" && negative { -inset } else { inset };
                        assert!((actual - want).abs() < 0.01,
                            "{display} {position} {edge} dpi={dpi}: actual={actual} want={want}, parent={parent:?} child={child:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn nested_calc_insets_recompute_child_against_resized_containing_block() {
        // 根 = 定位祖先（与真实作者页同结构）：absolute 链的包含块 = 根盒。
        let raw = [
            "c\x1f1\x1fROOT", "y\x1f1\x1fposition\x1frelative", "y\x1f1\x1fwidth\x1f120px", "y\x1f1\x1fheight\x1f80px",
            "c\x1f2\x1fdiv", "i\x1f2\x1f1\x1f-", "y\x1f2\x1fposition\x1fabsolute",
            "y\x1f2\x1fleft\x1fcalc(25% + 10px)", "y\x1f2\x1fright\x1f0", "y\x1f2\x1fheight\x1f40px",
            "c\x1f3\x1fdiv", "i\x1f3\x1f2\x1f-", "y\x1f3\x1fposition\x1fabsolute",
            "y\x1f3\x1fleft\x1fcalc(100% - 12px)", "y\x1f3\x1fwidth\x1f10px", "y\x1f3\x1fheight\x1f8px",
        ].join("\x1e");
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 1600.0, 900.0).unwrap();
        assert_eq!((layout.rects[&2].x, layout.rects[&2].w), (40.0, 80.0));
        assert_eq!(layout.rects[&3].x - layout.rects[&2].x, 68.0,
            "grandchild must use updated 80px parent, not first-pass 90px or viewport");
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
        let mut tree = Tree::product();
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
        let tree = Tree::product();
        assert!(VLayout::build(&tree, 800.0, 600.0).is_none());
    }

    /// A3.2：块级标签缺省纵排、inline/自定义标签仍横排；显式 display:flex 覆盖 UA 缺省。
    #[test]
    fn ua_default_display_blocks_and_inline_tags() {
        let raw = [
            "c\x1f1\x1fROOT",
            "y\x1f1\x1fwidth\x1f400px", "y\x1f1\x1fheight\x1f200px",
            // div 缺省 Block：容器内两个子块必须纵排
            "c\x1f2\x1fdiv", "i\x1f2\x1f1\x1f-",
            "y\x1f2\x1fwidth\x1f200px", "y\x1f2\x1fheight\x1f200px",
            "c\x1f3\x1fdiv", "i\x1f3\x1f2\x1f-",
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
        let mut tree = Tree::product();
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
            "c\x1f2\x1fdiv", "i\x1f2\x1f1\x1f-",
            "y\x1f2\x1fwidth\x1f100px", "y\x1f2\x1fheight\x1f100px",
            "y\x1f2\x1foverflow-y\x1fauto",
            "c\x1f3\x1fdiv", "i\x1f3\x1f2\x1f-", "y\x1f3\x1fwidth\x1f100px", "y\x1f3\x1fheight\x1f100px",
            "i\x1f4\x1f2\x1f-", "c\x1f4\x1fdiv", "y\x1f4\x1fwidth\x1f100px", "y\x1f4\x1fheight\x1f100px",
            "i\x1f5\x1f2\x1f-", "c\x1f5\x1fdiv", "y\x1f5\x1fwidth\x1f100px", "y\x1f5\x1fheight\x1f100px",
        ].join("\x1e");
        let mut tree = Tree::product();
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
        assert_eq!(layout.content_rect(2).unwrap().y, 0.0, "container content box stays at its viewport");
        assert_eq!(layout.content_rect(3).unwrap().y, -50.0, "paint content follows the scrolled border box");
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
            "c\x1f2\x1fdiv", "i\x1f2\x1f1\x1f-",
            "y\x1f2\x1fwidth\x1f100px", "y\x1f2\x1fheight\x1f100px",
            "y\x1f2\x1foverflow-y\x1fauto",
            "c\x1f3\x1fdiv", "i\x1f3\x1f2\x1f-",
            "y\x1f3\x1fwidth\x1f100px", "y\x1f3\x1fheight\x1f200px",
            "y\x1f3\x1foverflow-y\x1fauto",
            "c\x1f4\x1fdiv", "i\x1f4\x1f3\x1f-", "y\x1f4\x1fwidth\x1f100px", "y\x1f4\x1fheight\x1f400px",
        ].join("\x1e");
        let mut tree = Tree::product();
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
        assert_eq!(layout.content_rect(3).unwrap().y, -50.0);
        assert_eq!(layout.content_rect(4).unwrap().y, -100.0);
        assert!(!offsets.contains_key(&77), "陈旧偏移应清理");

        // 非滚动容器不登记、也不许残留偏移。
        let raw2 = [
            "c\x1f1\x1fROOT",
            "y\x1f1\x1fwidth\x1f100px", "y\x1f1\x1fheight\x1f100px",
            "c\x1f2\x1fdiv", "i\x1f2\x1f1\x1f-", "y\x1f2\x1fwidth\x1f100px", "y\x1f2\x1fheight\x1f100px",
        ].join("\x1e");
        let mut tree2 = Tree::product();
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
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 100.0, 100.0).expect("layout");
        let a = layout.rects[&2];
        let b = layout.rects[&4];
        assert!(!layout.rects.contains_key(&3), "注释不应有布局盒");
        assert_eq!(b.y - (a.y + a.h), 10.0, "两个盒子之间只有一份 gap");
    }

    #[test]
    fn empty_text_anchors_do_not_consume_grid_cells_or_flex_gaps() {
        for display in ["grid", "flex"] {
            for dpi in [1.0, 1.5, 2.0] {
                let raw = [
                    "c\x1f1\x1fROOT".to_string(), format!("y\x1f1\x1fdisplay\x1f{display}"),
                    "y\x1f1\x1fgrid-template-columns\x1frepeat(2, 40px)".into(),
                    "y\x1f1\x1fflex-direction\x1frow".into(),
                    "y\x1f1\x1fwidth\x1f100px".into(), "y\x1f1\x1fgap\x1f10px".into(),
                    "t\x1f2\x1f".into(), "i\x1f2\x1f1\x1f-".into(),
                    "c\x1f3\x1fdiv".into(), "y\x1f3\x1fwidth\x1f40px".into(), "y\x1f3\x1fheight\x1f20px".into(), "i\x1f3\x1f1\x1f-".into(),
                    "t\x1f4\x1f".into(), "i\x1f4\x1f1\x1f-".into(),
                    "c\x1f5\x1fdiv".into(), "y\x1f5\x1fwidth\x1f40px".into(), "y\x1f5\x1fheight\x1f20px".into(), "i\x1f5\x1f1\x1f-".into(),
                    "t\x1f6\x1f".into(), "i\x1f6\x1f1\x1f-".into(),
                ].join("\x1e");
                let mut tree = Tree::new();
                tree.replay(&parse_ops(&raw));
                tree.resolve_native_styles_scaled(crate::vline::sheet::ThemeKind::Light, 100.0, 80.0, dpi);
                let layout = VLayout::build(&tree, 100.0 * dpi, 80.0 * dpi).expect("layout");
                assert_eq!(layout.rects[&3].x, 0.0, "first real {display} item must start at column one dpi={dpi}");
                assert_eq!(layout.rects[&5].x, 50.0 * dpi, "only one gap between real {display} items dpi={dpi}");
                for anchor in [2, 4, 6] {
                    assert!(tree.get(anchor).is_some(), "anchor remains available for Vue insert/move");
                    assert!(!layout.rects.contains_key(&anchor), "empty anchor has no layout box");
                }
            }
        }
    }

    #[test]
    fn empty_text_can_become_visible_without_discarding_dom_identity() {
        let mut tree = Tree::new();
        tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ey\x1f1\x1fdisplay\x1fgrid\x1ey\x1f1\x1fgrid-template-columns\x1frepeat(2, 40px)\x1et\x1f2\x1f\x1ei\x1f2\x1f1\x1f-\x1ec\x1f3\x1fdiv\x1ey\x1f3\x1fwidth\x1f40px\x1ey\x1f3\x1fheight\x1f20px\x1ei\x1f3\x1f1\x1f-"));
        for value in ["", "文", "", " ", "\u{00a0}", ""] {
            tree.replay(&parse_ops(&format!("s\x1f2\x1f{value}")));
            let layout = VLayout::build(&tree, 100.0, 80.0).expect("layout");
            assert_eq!(tree.get(2).unwrap().text, value);
            assert_eq!(layout.rects.contains_key(&2), !value.is_empty(), "only truly empty text is skipped: {value:?}");
            assert_eq!(layout.rects[&3].x, if value.is_empty() { 0.0 } else { 40.0 });
        }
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
            "c\x1f2\x1fdiv", "i\x1f2\x1f1\x1f-",
            "i\x1f3\x1f1\x1f-", "c\x1f3\x1fdiv",
            "i\x1f4\x1f1\x1f-", "c\x1f4\x1fdiv",
        ]
        .join("\x1e");
        let mut tree = Tree::product();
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
            "c\x1f3\x1fdiv", "i\x1f3\x1f2\x1f-",
            "y\x1f3\x1fgrid-area\x1flabel", "s\x1f3\x1fName",
            "i\x1f4\x1f2\x1f-", "c\x1f4\x1fdiv",
            "y\x1f4\x1fgrid-area\x1fblank", "s\x1f4\x1fvalue",
            "i\x1f5\x1f2\x1f-", "c\x1f5\x1fdiv",
            "y\x1f5\x1fgrid-area\x1ffeedback", "s\x1f5\x1ferror",
        ]
        .join("\x1e");
        let mut tree = Tree::product();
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
        let mut tree = Tree::product();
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
        let mut tree = Tree::product();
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
        let mut tree = Tree::product();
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
        let mut tree2 = Tree::product();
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
            "c\x1f2\x1fdiv", "i\x1f2\x1f1\x1f-",
            "y\x1f2\x1fwidth\x1f10px", "y\x1f2\x1fheight\x1f10px",
        ]
        .join("\x1e");
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 30.0, 30.0).expect("layout");
        let r = layout.rects[&2];
        assert!((r.x - 10.0).abs() < 0.5, "显式 justify-content:center 仍生效，实测 {r:?}");
    }

    // CSS 盒语义的真实回归夹具：普通 style op -> Tree 解析/继承/DPI -> Taffy。
    // 全部使用无文字的固定盒，预期值来自 CSS 几何，不从实现或截图抄阈值。
    // static/fixed 包含块与含百分比的尺寸 calc 不在本批修复范围。
    fn css_box_fixture(
        nodes: &[(u32, u32, &[(&str, &str)])],
        dpi: f32,
        font: &mut FontSystem,
    ) -> VLayout {
        let mut ops = Vec::new();
        for &(id, parent, declarations) in nodes {
            let tag = if id == 1 { "ROOT" } else { "div" };
            ops.push(format!("c\x1f{id}\x1f{tag}"));
            if parent != 0 {
                ops.push(format!("i\x1f{id}\x1f{parent}\x1f-"));
            }
            for (key, value) in [
                ("display", "block"), ("box-sizing", "border-box"),
                // ROOT 的手写兜底为 column；夹具必须显式恢复 CSS flex 缺省 row。
                // 纵向 case 的声明在后，仍可覆盖为 column。
                ("flex-direction", "row"),
                // 夹具根 = 定位过的作者页祖先（与产品/通知/消息矩阵同结构）：
                // absolute 子节点的包含块 = 本根，而不是 ICB。
                ("position", "relative"),
                ("margin", "0"), ("padding", "0"), ("border", "0"),
                ("flex", "none"), ("min-width", "0"), ("min-height", "0"),
                ("font-size", "20px"),
            ] {
                ops.push(format!("y\x1f{id}\x1f{key}\x1f{value}"));
            }
            for &(key, value) in declarations {
                ops.push(format!("y\x1f{id}\x1f{key}\x1f{value}"));
            }
        }
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&ops.join("\x1e")));
        tree.resolve_native_styles_scaled(crate::vline::sheet::ThemeKind::Light, 800.0, 600.0, dpi);
        VLayout::build_with_font(&tree, 800.0 * dpi, 600.0 * dpi, Some(font))
            .expect("CSS box fixture must produce a real Taffy layout")
    }

    fn assert_css_box(layout: &VLayout, id: u32, expected: [f32; 4], dpi: f32, case: &str) {
        let rect = layout.rects.get(&id).expect("fixture node must have a box");
        for (axis, actual, logical) in [
            ("x", rect.x, expected[0]), ("y", rect.y, expected[1]),
            ("w", rect.w, expected[2]), ("h", rect.h, expected[3]),
        ] {
            let want = logical * dpi;
            assert!((actual - want).abs() < 0.01,
                "{case}: node={id} axis={axis} dpi={dpi} actual={actual} expected={want} rect={rect:?}");
        }
    }

    #[test]
    fn css_box_px_center_control_is_exact_at_all_dpis() {
        let mut font = FontSystem::new();
        for dpi in [1.0, 1.5, 2.0] {
            let layout = css_box_fixture(&[
                (1, 0, &[("width", "200px"), ("height", "100px"), ("display", "flex"),
                    ("justify-content", "center"), ("align-items", "center")]),
                (2, 1, &[("width", "20px"), ("height", "20px")]),
            ], dpi, &mut font);
            assert_css_box(&layout, 2, [90.0, 40.0, 20.0, 20.0], dpi, "px double-axis center control");
        }
    }

    #[test]
    fn css_box_auto_inline_margins_center_a_block() {
        let mut font = FontSystem::new();
        for dpi in [1.0, 1.5, 2.0] {
            let layout = css_box_fixture(&[
                (1, 0, &[("width", "300px"), ("height", "100px")]),
                (2, 1, &[("width", "100px"), ("height", "20px"), ("margin", "0 auto")]),
            ], dpi, &mut font);
            assert_css_box(&layout, 2, [100.0, 0.0, 100.0, 20.0], dpi, "block margin:0 auto");
        }
    }

    #[test]
    fn css_box_auto_margin_absorbs_flex_free_space() {
        let mut font = FontSystem::new();
        for dpi in [1.0, 1.5, 2.0] {
            let layout = css_box_fixture(&[
                (1, 0, &[("display", "flex"), ("width", "300px"), ("height", "100px"),
                    ("align-items", "flex-start")]),
                (2, 1, &[("width", "40px"), ("height", "20px")]),
                (3, 1, &[("width", "40px"), ("height", "20px"), ("margin-left", "auto")]),
            ], dpi, &mut font);
            assert_css_box(&layout, 3, [260.0, 0.0, 40.0, 20.0], dpi, "flex margin-left:auto");
        }
    }

    #[test]
    fn css_box_percentage_padding_resolves_every_edge_against_parent_width() {
        let mut font = FontSystem::new();
        for dpi in [1.0, 1.5, 2.0] {
            let layout = css_box_fixture(&[
                (1, 0, &[("width", "200px"), ("height", "200px")]),
                (2, 1, &[("width", "200px"), ("height", "160px"), ("padding", "10% 5% 15% 20%")]),
                (3, 2, &[("width", "100%"), ("height", "100%")]),
            ], dpi, &mut font);
            assert_css_box(&layout, 2, [0.0, 0.0, 200.0, 160.0], dpi, "percentage padding border box");
            assert_css_box(&layout, 3, [40.0, 20.0, 150.0, 110.0], dpi, "four percentage padding edges");
        }
    }

    #[test]
    fn css_box_percentage_margins_use_width_for_vertical_and_horizontal_edges() {
        let mut font = FontSystem::new();
        for dpi in [1.0, 1.5, 2.0] {
            let layout = css_box_fixture(&[
                (1, 0, &[("display", "flex"), ("flex-direction", "column"),
                    ("width", "200px"), ("height", "200px")]),
                (2, 1, &[("height", "20px"), ("margin", "10% 5% 15% 20%")]),
                (3, 1, &[("width", "10px"), ("height", "10px")]),
            ], dpi, &mut font);
            assert_css_box(&layout, 2, [40.0, 20.0, 150.0, 20.0], dpi, "percentage margin top/right/left");
            assert_css_box(&layout, 3, [0.0, 70.0, 10.0, 10.0], dpi, "percentage margin bottom");
        }
    }

    #[test]
    fn css_box_percentage_gap_keeps_row_and_column_axes_distinct() {
        let mut font = FontSystem::new();
        for dpi in [1.0, 1.5, 2.0] {
            let layout = css_box_fixture(&[
                (1, 0, &[("display", "flex"), ("flex-wrap", "wrap"), ("align-content", "flex-start"),
                    ("align-items", "flex-start"), ("width", "200px"), ("height", "100px"), ("gap", "10% 5%")]),
                (2, 1, &[("width", "90px"), ("height", "20px")]),
                (3, 1, &[("width", "90px"), ("height", "20px")]),
                (4, 1, &[("width", "90px"), ("height", "20px")]),
            ], dpi, &mut font);
            assert_css_box(&layout, 3, [100.0, 0.0, 90.0, 20.0], dpi, "column gap=5% of 200");
            assert_css_box(&layout, 4, [0.0, 30.0, 90.0, 20.0], dpi, "row gap=10% of 100");
        }
    }

    #[test]
    fn css_box_align_self_stretch_overrides_parent_center() {
        let mut font = FontSystem::new();
        for dpi in [1.0, 1.5, 2.0] {
            let layout = css_box_fixture(&[
                (1, 0, &[("display", "flex"), ("width", "200px"), ("height", "100px"),
                    ("justify-content", "center"), ("align-items", "center")]),
                (2, 1, &[("width", "20px"), ("align-self", "stretch")]),
                (3, 2, &[("width", "20px"), ("height", "20px")]),
            ], dpi, &mut font);
            assert_css_box(&layout, 2, [90.0, 0.0, 20.0, 100.0], dpi, "explicit self stretch");
        }
    }

    #[test]
    fn css_box_content_box_and_border_box_have_different_outer_sizes() {
        let mut font = FontSystem::new();
        for dpi in [1.0, 1.5, 2.0] {
            for (sizing, width, height) in [("border-box", 100.0, 40.0), ("content-box", 124.0, 64.0)] {
                let layout = css_box_fixture(&[
                    (1, 0, &[("width", "300px"), ("height", "200px")]),
                    (2, 1, &[("width", "100px"), ("height", "40px"), ("padding", "10px"),
                        ("border", "2px solid #000000"), ("box-sizing", sizing)]),
                ], dpi, &mut font);
                assert_css_box(&layout, 2, [0.0, 0.0, width, height], dpi, sizing);
            }
        }
    }

    #[test]
    fn css_box_four_border_widths_reach_taffy_without_first_edge_floor() {
        let mut font = FontSystem::new();
        for dpi in [1.0, 1.5, 2.0] {
            let layout = css_box_fixture(&[
                (1, 0, &[("width", "300px"), ("height", "200px")]),
                (2, 1, &[("width", "100px"), ("height", "60px"), ("border-width", "8px 2px 4px 6px")]),
                (3, 2, &[("width", "100%"), ("height", "100%")]),
            ], dpi, &mut font);
            assert_css_box(&layout, 3, [6.0, 8.0, 92.0, 48.0], dpi, "independent border widths");
        }
    }

    #[test]
    fn css_box_border_longhands_can_reduce_or_remove_shorthand_edges() {
        let mut font = FontSystem::new();
        for dpi in [1.0, 1.5, 2.0] {
            let layout = css_box_fixture(&[
                (1, 0, &[("width", "300px"), ("height", "200px")]),
                (2, 1, &[("width", "100px"), ("height", "60px"), ("border", "4px solid #000000"),
                    ("border-left", "0"), ("border-right-width", "2px"), ("border-top-width", "0")]),
                (3, 2, &[("width", "100%"), ("height", "100%")]),
            ], dpi, &mut font);
            assert_css_box(&layout, 3, [0.0, 0.0, 98.0, 56.0], dpi, "border edge overrides can decrease");
        }
    }

    #[test]
    fn css_box_em_padding_shorthand_and_longhand_obey_source_order() {
        let mut font = FontSystem::new();
        for dpi in [1.0, 1.5, 2.0] {
            for (first, second, y) in [
                (("padding", "1em"), ("padding-left", "2px"), 20.0),
                (("padding-left", "1em"), ("padding", "2px"), 2.0),
            ] {
                let layout = css_box_fixture(&[
                    (1, 0, &[("width", "300px"), ("height", "200px")]),
                    (2, 1, &[("width", "100px"), ("height", "80px"), first, second]),
                    (3, 2, &[("width", "10px"), ("height", "10px")]),
                ], dpi, &mut font);
                assert_css_box(&layout, 3, [2.0, y, 10.0, 10.0], dpi, "em padding declaration order");
            }
        }
    }

    #[test]
    fn css_box_em_margin_shorthand_and_longhand_obey_source_order() {
        let mut font = FontSystem::new();
        for dpi in [1.0, 1.5, 2.0] {
            for (first, second, y) in [
                (("margin", "1em"), ("margin-left", "2px"), 20.0),
                (("margin-left", "1em"), ("margin", "2px"), 2.0),
            ] {
                let layout = css_box_fixture(&[
                    (1, 0, &[("display", "flex"), ("align-items", "flex-start"),
                        ("width", "300px"), ("height", "200px")]),
                    (2, 1, &[("width", "10px"), ("height", "10px"), first, second]),
                ], dpi, &mut font);
                assert_css_box(&layout, 2, [2.0, y, 10.0, 10.0], dpi, "em margin declaration order");
            }
        }
    }

    #[test]
    fn css_box_multiple_flex_one_items_share_definite_space_equally() {
        let mut font = FontSystem::new();
        for dpi in [1.0, 1.5, 2.0] {
            let layout = css_box_fixture(&[
                (1, 0, &[("display", "flex"), ("align-items", "flex-start"),
                    ("width", "300px"), ("height", "100px")]),
                (2, 1, &[("flex", "1"), ("height", "20px")]),
                (3, 1, &[("flex", "1"), ("height", "20px")]),
                (4, 2, &[("width", "50px"), ("height", "20px")]),
                (5, 3, &[("width", "150px"), ("height", "20px")]),
            ], dpi, &mut font);
            assert_css_box(&layout, 2, [0.0, 0.0, 150.0, 20.0], dpi, "first flex:1 unequal content");
            assert_css_box(&layout, 3, [150.0, 0.0, 150.0, 20.0], dpi, "second flex:1 unequal content");
        }
    }

    #[test]
    fn css_box_author_rules_keep_percentage_padding_auto_margin_and_box_sizing() {
        use crate::vline::cssrules::{Key, StyleSheet, Viewport};
        let sheet = StyleSheet::parse(concat!(
            "0\t,,,\tbox-sizing\tborder-box\tmargin\t0\tpadding\t0\tborder\t0\n",
            "1000\t,,,fixture-root,,,\tdisplay\tblock\twidth\t300px\theight\t200px\n",
            "1000\t,,,fixture-card,,,\twidth\t100px\theight\t40px\tbox-sizing\tcontent-box\tpadding\t10%\tmargin\t0 auto\n",
            "1000\t,,,fixture-child,,,\twidth\t10px\theight\t10px\n",
        ));
        let vars = HashMap::new();
        let vp = Viewport { w: 800.0, h: 600.0 };
        let mut font = FontSystem::new();
        for dpi in [1.0, 1.5, 2.0] {
            let mut tree = Tree::product();
            tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ec\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-"));
            let mut path = Vec::new();
            for (id, class) in [(1, "fixture-root"), (2, "fixture-card"), (3, "fixture-child")] {
                path.push(Key::new("div", &[class]));
                let mut style = Style::default();
                assert!(sheet.apply_path_vp(&vars, &path, &mut style, vp) > 0);
                style.scale_all(dpi);
                tree.nodes[id].as_mut().unwrap().style = style;
            }
            let layout = VLayout::build_with_font(&tree, 800.0 * dpi, 600.0 * dpi, Some(&mut font)).unwrap();
            assert_css_box(&layout, 2, [70.0, 0.0, 160.0, 100.0], dpi, "author CSS content-box + percentage padding + auto margin");
            assert_css_box(&layout, 3, [100.0, 30.0, 10.0, 10.0], dpi, "author CSS resolved content origin");
        }
    }

    #[test]
    fn css_box_raw_tree_retains_legacy_border_box_without_css_resolution() {
        // 旧工具直接构造 Style/Taffy 树，不经过 CSS UA/global 规则；保留其旧缺省。
        let mut tree = Tree::product();
        tree.replay(&parse_ops(concat!(
            "c\x1f1\x1fROOT\x1ey\x1f1\x1fwidth\x1f300px\x1ey\x1f1\x1fheight\x1f200px\x1e",
            "c\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fflex\x1fnone\x1e",
            "y\x1f2\x1fwidth\x1f100px\x1ey\x1f2\x1fheight\x1f40px\x1e",
            "y\x1f2\x1fpadding\x1f10px\x1ey\x1f2\x1fborder\x1f2px solid #000000",
        )));
        let layout = VLayout::build(&tree, 800.0, 600.0).unwrap();
        assert_css_box(&layout, 2, [0.0, 0.0, 100.0, 40.0], 1.0, "legacy raw construction box-sizing");
    }

    #[test]
    fn batch30_flex_shorthand_auto_height_column_uses_content_basis() {
        let mut font = FontSystem::new();
        for dpi in [1.0, 1.5, 2.0] {
            for flex in ["1", "1 1"] {
                let layout = css_box_fixture(&[
                    (1, 0, &[("width", "800px"), ("height", "600px"), ("display", "flex"),
                        ("align-items", "center"), ("justify-content", "center")]),
                    (2, 1, &[("display", "flex"), ("flex-direction", "column"),
                        ("width", "200px"), ("border", "2px solid #000000")]),
                    (3, 2, &[("flex", flex), ("padding", "10px"), ("min-height", "auto")]),
                    (4, 3, &[("height", "40px")]),
                ], dpi, &mut font);
                assert_css_box(&layout, 2, [300.0, 268.0, 200.0, 64.0], dpi, "auto-height flex column owns full content");
                assert_css_box(&layout, 3, [302.0, 270.0, 196.0, 60.0], dpi, "omitted basis is 0%, indefinite resolves to content");
            }
            let explicit = css_box_fixture(&[
                (1, 0, &[("width", "800px"), ("height", "600px")]),
                (2, 1, &[("display", "flex"), ("flex-direction", "column"), ("width", "200px"),
                    ("height", "120px")]),
                (3, 2, &[("flex", "1"), ("height", "20px")]),
                (4, 2, &[("flex", "1"), ("height", "40px")]),
            ], dpi, &mut font);
            assert_css_box(&explicit, 3, [0.0, 0.0, 200.0, 60.0], dpi, "definite height still divides equally");
            assert_css_box(&explicit, 4, [0.0, 60.0, 200.0, 60.0], dpi, "definite height second share");
        }
    }

    #[test]
    fn batch30_intrinsic_hidden_growing_item_contributes_content() {
        let mut font = FontSystem::new();
        for dpi in [1.0, 1.5, 2.0] {
            let layout = css_box_fixture(&[
                (1, 0, &[("width", "800px"), ("height", "100px")]),
                (2, 1, &[("position", "absolute"), ("left", "0"), ("display", "flex")]),
                (3, 2, &[("width", "28px"), ("height", "20px")]),
                (4, 2, &[("flex", "1 1 0"), ("overflow", "hidden")]),
                (5, 4, &[("width", "120px"), ("height", "20px")]),
                (6, 2, &[("width", "64px"), ("height", "20px")]),
            ], dpi, &mut font);
            assert_css_box(&layout, 2, [0.0, 0.0, 212.0, 20.0], dpi,
                "hidden flex item must contribute its intrinsic 120px, not its zero basis");
            assert_css_box(&layout, 4, [28.0, 0.0, 120.0, 20.0], dpi,
                "hidden label must receive the measured content width");
        }
    }

    #[test]
    fn batch30_shrink_to_fit_keeps_min_max_width_and_author_basis() {
        let mut font = FontSystem::new();
        for (min, max, want) in [("0", "180px", 180.0), ("240px", "400px", 240.0),
            ("240px", "180px", 240.0)] {
            let layout = css_box_fixture(&[
                (1, 0, &[("width", "800px"), ("height", "100px")]),
                (2, 1, &[("position", "absolute"), ("left", "0"), ("display", "flex"),
                    ("min-width", min), ("max-width", max)]),
                (3, 2, &[("width", "28px"), ("height", "20px")]),
                (4, 2, &[("flex", "1 1 0"), ("overflow", "hidden")]),
                (5, 4, &[("width", "120px"), ("height", "20px")]),
                (6, 2, &[("width", "64px"), ("height", "20px")]),
            ], 1.0, &mut font);
            assert_css_box(&layout, 2, [0.0, 0.0, want, 20.0], 1.0,
                "absolute auto width must obey author min/max, with min winning conflicts");
            assert_css_box(&layout, 4, [28.0, 0.0, want - 92.0, 20.0], 1.0,
                "actual hidden flex item must still grow/shrink using author zero basis");
        }
    }

    #[test]
    fn batch30_nested_auto_width_uses_final_containing_block() {
        let mut font = FontSystem::new();
        for dpi in [1.0, 1.5, 2.0] {
            let layout = css_box_fixture(&[
                (1, 0, &[("width", "300px"), ("height", "100px")]),
                (2, 1, &[("position", "absolute"), ("left", "0"), ("display", "flex")]),
                (3, 2, &[("flex", "1 1 0")]),
                (4, 3, &[("width", "120px"), ("height", "20px")]),
                (5, 2, &[("position", "absolute"), ("left", "0"), ("top", "24px"),
                    ("display", "flex"), ("flex-wrap", "wrap")]),
                (6, 5, &[("width", "60px"), ("height", "20px")]),
                (7, 5, &[("width", "60px"), ("height", "20px")]),
            ], dpi, &mut font);
            assert_css_box(&layout, 2, [0.0, 0.0, 120.0, 20.0], dpi,
                "outer auto float must acquire its in-flow content width");
            assert_css_box(&layout, 5, [0.0, 24.0, 120.0, 20.0], dpi,
                "nested auto float must use final 120px parent, not freeze at min-content 60px");
        }
    }

    #[test]
    fn batch30_nested_auto_width_uses_calc_resized_ancestor() {
        let mut font = FontSystem::new();
        let layout = css_box_fixture(&[
            (1, 0, &[("width", "300px"), ("height", "100px")]),
            (2, 1, &[("position", "absolute"), ("left", "0"), ("display", "flex")]),
            (3, 2, &[("flex", "1 1 0")]),
            (4, 3, &[("width", "120px"), ("height", "20px")]),
            (5, 2, &[("position", "absolute"), ("left", "calc(0% + 20px)"),
                ("right", "0"), ("top", "24px"), ("height", "20px")]),
            (6, 5, &[("position", "absolute"), ("left", "0"),
                ("display", "flex"), ("flex-wrap", "wrap")]),
            (7, 6, &[("width", "60px"), ("height", "20px")]),
            (8, 6, &[("width", "60px"), ("height", "20px")]),
        ], 1.0, &mut font);
        assert_css_box(&layout, 5, [20.0, 24.0, 100.0, 20.0], 1.0,
            "calc stretch must use resolved outer 120px auto width");
        assert_css_box(&layout, 6, [20.0, 24.0, 100.0, 40.0], 1.0,
            "nested float must shrink to final 100px calc containing block");
    }

    #[test]
    fn batch30_percentage_padding_recomputes_after_calc() {
        let mut font = FontSystem::new();
        for dpi in [1.0, 1.5, 2.0] {
            let layout = css_box_fixture(&[
                (1, 0, &[("width", "120px"), ("height", "80px")]),
                (2, 1, &[("position", "absolute"), ("left", "calc(25% + 10px)"),
                    ("right", "0"), ("height", "40px")]),
                (3, 2, &[("width", "100%"), ("height", "100%"), ("padding", "10%")]),
                (4, 3, &[("width", "10px"), ("height", "8px")]),
            ], dpi, &mut font);
            assert_css_box(&layout, 2, [40.0, 0.0, 80.0, 40.0], dpi,
                "two insets must stretch auto width even when one is calc");
            assert_css_box(&layout, 4, [48.0, 8.0, 10.0, 8.0], dpi,
                "padding must be 10% of final 80px parent, not first-pass 90px");
            let content = layout.content_rects[&3];
            assert_eq!((content.w, content.h), (64.0 * dpi, 24.0 * dpi),
                "final content box must consume re-resolved padding");
        }
    }

    #[test]
    fn batch30_percentage_padding_recomputes_after_table() {
        let mut ops = Vec::new();
        for (id, parent, tag, declarations) in [
            (1, 0, "ROOT", vec![("width", "200px"), ("height", "100px")]),
            (2, 1, "table", vec![("width", "200px")]),
            (3, 2, "colgroup", vec![]),
            (4, 3, "col", vec![("width", "100px")]),
            (5, 3, "col", vec![("width", "100px")]),
            (6, 2, "tbody", vec![]),
            (7, 6, "tr", vec![("display", "flex")]),
            (8, 7, "td", vec![("width", "40px"), ("height", "40px")]),
            (9, 7, "td", vec![("width", "40px"), ("height", "40px")]),
            (10, 8, "div", vec![("width", "100%"), ("height", "100%"), ("padding", "10%")]),
            (11, 10, "div", vec![("width", "10px"), ("height", "8px")]),
        ] {
            ops.push(format!("c\x1f{id}\x1f{tag}"));
            if parent != 0 { ops.push(format!("i\x1f{id}\x1f{parent}\x1f-")); }
            for (key, value) in [("display", "block"), ("box-sizing", "border-box"),
                ("flex", "none"), ("min-width", "0"), ("min-height", "0"),
                ("margin", "0"), ("padding", "0"), ("border", "0")]
                .into_iter().chain(declarations) {
                ops.push(format!("y\x1f{id}\x1f{key}\x1f{value}"));
            }
        }
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&ops.join("\x1e")));
        let layout = VLayout::build(&tree, 200.0, 100.0).unwrap();
        assert_css_box(&layout, 8, [0.0, 0.0, 100.0, 40.0], 1.0, "col declaration must resize cell");
        assert_css_box(&layout, 11, [10.0, 10.0, 10.0, 8.0], 1.0,
            "padding must be 10% of final 100px cell, not first-pass 40px");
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
            "c\x1f2\x1fdiv", "i\x1f2\x1f1\x1f-", "y\x1f2\x1fposition\x1fabsolute",
            "c\x1f3\x1fdiv", "i\x1f3\x1f2\x1f-", "y\x1f3\x1fposition\x1fabsolute",
            // 面板
            "c\x1f4\x1fdiv", "i\x1f4\x1f3\x1f-",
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
        let mut tree = Tree::product();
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

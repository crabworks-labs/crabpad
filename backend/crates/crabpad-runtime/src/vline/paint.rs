//! 布局结果 → 绘制资产：背景、独立阴影、文本与图像及其层叠顺序。
//!
//! 纯函数（不持有 GPU 状态）：输入 Tree + VLayout + FontSystem（仅文本宽度测量），
//! 调用方把各资产流分别交给 Scene，再按 `order` 绘制。

use cosmic_text::{Align, Attrs, Buffer, Ellipsize, EllipsizeHeightLimit, Family, FontSystem, Metrics, Shaping, Weight, Wrap};

use crate::render::{QuadInstance, ShadowInstance};
use crate::vline::layout::{AbsRect, VLayout};
use crate::vline::style::{BoxShadow, DecorationLength, DecorationStyle, DisplayKind, OverflowKind, PositionKind, TextAlign, TextDecoration, TextOverflowKind, WhiteSpaceKind};
use crate::vline::tree::{Kind, Node, Tree};
use crate::vline::transform::{Affine, CurveMask, RoundedClip, RoundedShape};

/// 文本绘制项（自持 String——Scene::set_lines 需要借用，转换在调用方）
#[derive(Clone, Debug)]
pub struct TextDraw {
    pub text: String,
    pub origin: [f32; 2],
    pub color: [f32; 4],
    pub font_size: f32,
    pub line_height: f32,
    pub bold: bool,
    /// A.31：字体族回退列表（来自 `Style.font_family`，含继承）
    pub family: Vec<String>,
    pub shaped: Option<crate::render::ShapedRun>,
}

/// 图像绘制项（自持 String：图集键与解码请求都以 src 为准，与 `TextDraw` 同理）
#[derive(Clone, Debug)]
pub struct ImageDraw {
    pub src: String,
    /// 内容盒（物理像素帧坐标 [x,y,w,h]，已扣 border/padding）
    pub rect: [f32; 4],
    /// opacity 链乘数（`fs_img` 与采样 alpha 相乘）
    pub alpha: f32,
}

/// 宿主编辑中的单行表单控件（M3.3-lite）：焦点输入框的文本 / 光标 / IME 组合段。
/// 生命周期只在一帧内（compose 期由宿主状态构造），不进入控件树。
pub struct FormPaint<'a> {
    pub id: u32,
    pub text: &'a str,
    /// 字节偏移（钳到字符边界后使用）
    pub caret: usize,
    pub preedit: &'a str,
    pub caret_on: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PaintOp {
    Quad(usize),
    Shadow(usize),
    PushOpacity(f32),
    PopOpacity,
    PushTransform(super::transform::Affine),
    PopTransform,
    PushRoundedClip(super::transform::RoundedClip),
    PopRoundedClip,
    Text(usize),
    /// 第十一批：图像实例（索引 `Painted::images`）
    Image(usize),
    /// A3.3：scissor 状态（None = 撤销裁剪）；参数为帧坐标 [x,y,w,h]
    Clip(Option<[f32; 4]>),
}

#[derive(Clone, Debug, Default)]
pub struct Painted {
    pub quads: Vec<QuadInstance>,
    pub shadows: Vec<ShadowInstance>,
    pub texts: Vec<TextDraw>,
    pub images: Vec<ImageDraw>,
    pub order: Vec<PaintOp>,
    /// 层叠提升层在 `order` 里的起始下标（无提升层 = `order.len()`）。
    /// 合成方用它把 DOM 浮层拆到编辑器层**之后**并入——否则菜单/面板画得出来
    /// 却被编辑器的 current-line 色带与文本盖掉（热修 §3 真机症状）。
    pub raised_from: usize,
}

impl Painted {
    /// 按 `raised_from` 拆成（常规流, 提升层）两份独立绘制表：quads/texts/images
    /// 按引用重排并改写索引，两份互不重叠（合成时中间要插编辑器层）。
    pub fn split_raised(self) -> (Painted, Painted) {
        let cut = self.raised_from.min(self.order.len());
        let (base_ops, float_ops) = self.order.split_at(cut);
        let take = |ops: &[PaintOp], raised_from: usize| -> Painted {
            let mut qmap = vec![u32::MAX; self.quads.len()];
            let mut smap = vec![u32::MAX; self.shadows.len()];
            let mut tmap = vec![u32::MAX; self.texts.len()];
            let mut imap = vec![u32::MAX; self.images.len()];
            let mut out = Painted {
                quads: Vec::with_capacity(ops.len()),
                shadows: Vec::new(),
                texts: Vec::new(),
                images: Vec::new(),
                order: Vec::with_capacity(ops.len()),
                raised_from,
            };
            for op in ops {
                out.order.push(match *op {
                    PaintOp::Quad(i) => {
                        let mut k = qmap[i];
                        if k == u32::MAX {
                            k = out.quads.len() as u32;
                            qmap[i] = k;
                            out.quads.push(self.quads[i].clone());
                        }
                        PaintOp::Quad(k as usize)
                    }
                    PaintOp::Shadow(i) => {
                        let mut k = smap[i];
                        if k == u32::MAX {
                            k = out.shadows.len() as u32;
                            smap[i] = k;
                            out.shadows.push(self.shadows[i]);
                        }
                        PaintOp::Shadow(k as usize)
                    }
                    PaintOp::Text(i) => {
                        let mut k = tmap[i];
                        if k == u32::MAX {
                            k = out.texts.len() as u32;
                            tmap[i] = k;
                            out.texts.push(self.texts[i].clone());
                        }
                        PaintOp::Text(k as usize)
                    }
                    PaintOp::Image(i) => {
                        let mut k = imap[i];
                        if k == u32::MAX {
                            k = out.images.len() as u32;
                            imap[i] = k;
                            out.images.push(self.images[i].clone());
                        }
                        PaintOp::Image(k as usize)
                    }
                    PaintOp::PushOpacity(alpha) => PaintOp::PushOpacity(alpha),
                    PaintOp::PopOpacity => PaintOp::PopOpacity,
                    PaintOp::PushTransform(matrix) => PaintOp::PushTransform(matrix),
                    PaintOp::PopTransform => PaintOp::PopTransform,
                    PaintOp::PushRoundedClip(clip) => PaintOp::PushRoundedClip(clip),
                    PaintOp::PopRoundedClip => PaintOp::PopRoundedClip,
                    PaintOp::Clip(c) => PaintOp::Clip(c),
                });
            }
            out
        };
        (
            take(base_ops, base_ops.len()),
            take(float_ops, 0),
        )
    }
}


/// 默认文本样式（无 style.color / font-size 时的兜底）
pub const DEFAULT_TEXT: [f32; 4] = [0.85, 0.87, 0.92, 1.0];
pub const DEFAULT_FONT_SIZE: f32 = 24.0;

/// 背景/文本都按 DFS 先序收集（父在前 → 子盖在父上，天然 z-order），
/// 但**正 z-index / fixed 定位的子树**先摘出常规流，等全帧画完再按
/// (z, 声明序) 统一压到最上层——见 `Raised`。
/// `bold` 仅兜底入参（node.style.bold 优先）。
pub fn paint(tree: &Tree, layout: &VLayout, font: &mut FontSystem) -> Painted {
    paint_with_form(tree, layout, font, None)
}

/// 带表单编辑态的一帧（焦点输入框的 caret / preedit 由宿主绘制）。
pub fn paint_with_form(
    tree: &Tree,
    layout: &VLayout,
    font: &mut FontSystem,
    form: Option<&FormPaint>,
) -> Painted {
    paint_with_form_traced(tree, layout, font, form, None)
}

/// 同 [`paint_with_form`]，但可选回填**节点绘制区间**（`trace`）。
///
/// 为什么需要它：像素只能回答「看到了什么」，答不了「谁盖住了谁」；而按矩形反查
/// 节点会歧义（多层全屏底色 rect 完全相同——2026-11-03 菜单遮挡排查实测踩过：
/// 同一帧里 `.meeting-mode` 与 `.meeting-home` rect 一致，靠 rect 猜把结论带偏）。
/// 回填后可用 `trace_range_of` 直接比较两个节点的 `start` 判定前后。
///
/// 关掉时（`trace = None`）零额外开销：只多一个 `Option` 参数的判空。
pub fn paint_with_form_traced(
    tree: &Tree,
    layout: &VLayout,
    font: &mut FontSystem,
    form: Option<&FormPaint>,
    mut trace: Option<&mut PaintRanges>,
) -> Painted {
    let mut out = Painted::default();
    let Some(root) = tree.root else { return out };
    // 根节点恒为一个层叠上下文；`raised_from` 由 `paint_frame` 在**根 frame 的
    // 常规流画完时**登记（= 全局浮层层的起点，`split_raised` 依赖它）。
    paint_frame(
        tree,
        layout,
        font,
        root,
        1.0,
        None,
        true,
        trace.as_deref_mut(),
        &mut out,
        form,
    );
    coalesce_rounded_scopes(&mut out,trace.as_deref_mut());
    fold_single_quad_opacity(&mut out, trace);
    out
}

/// 合成遮罩快路径折叠：对顶层（无外层嵌套 opacity 组）且「`PushOpacity(a)` 仅包裹单个 `Quad(idx)`
/// 后立即 `PopOpacity`」的无重叠叶子节点，直接将透明度乘入 `QuadInstance` 的 alpha，
/// 消除一次离屏 RenderPass 切换与中间纹理分配。
fn fold_single_quad_opacity(out: &mut Painted, trace: Option<&mut PaintRanges>) {
    if out.order.len() < 3 || !out.order.iter().any(|op| matches!(op, PaintOp::PushOpacity(_))) {
        return;
    }
    let cut = out.raised_from.min(out.order.len());
    let mut keep = vec![true; out.order.len()];
    let mut folded = false;
    let mut opacity_depth = 0usize;
    let mut i = 0;
    while i < out.order.len() {
        if opacity_depth == 0 && i + 2 < out.order.len() {
            if let (PaintOp::PushOpacity(alpha), PaintOp::Quad(qi), PaintOp::PopOpacity) =
                (out.order[i], out.order[i + 1], out.order[i + 2])
            {
                // 不跨越 raised_from 分界，且该 quad 仅被此处引用一次
                let same_side = (i < cut) == (i + 2 < cut);
                if same_side && out.quads.get(qi).is_some()
                    && out.order.iter().filter(|op| matches!(op, PaintOp::Quad(k) if *k == qi)).count() == 1
                {
                    let q = &mut out.quads[qi];
                    q.color[3] *= alpha;
                    keep[i] = false;
                    keep[i + 2] = false;
                    folded = true;
                    i += 3;
                    continue;
                }
            }
        }
        match out.order[i] {
            PaintOp::PushOpacity(_) => opacity_depth += 1,
            PaintOp::PopOpacity => opacity_depth = opacity_depth.saturating_sub(1),
            _ => {}
        }
        i += 1;
    }
    if !folded { return; }
    let mut offsets = Vec::with_capacity(keep.len() + 1);
    offsets.push(0);
    for k in &keep { offsets.push(offsets.last().unwrap() + usize::from(*k)); }
    out.order = out.order.iter().zip(keep).filter_map(|(op, k)| k.then_some(*op)).collect();
    out.raised_from = offsets[cut];
    if let Some(trace) = trace {
        for (_, start, end) in trace.iter_mut() {
            *start = offsets[(*start).min(offsets.len() - 1)];
            *end = offsets[(*end).min(offsets.len() - 1)];
        }
    }
}

fn coalesce_rounded_scopes(out:&mut Painted,trace:Option<&mut PaintRanges>) {
    if !out.order.iter().any(|op|matches!(op,PaintOp::PushRoundedClip(_))) {return;}
    // No draw moves. Closing/reopening identical ancestor chains can collapse
    // from the outer pair inward; retain original offsets for traces and the editor split.
    let cut=out.raised_from.min(out.order.len());
    let mut keep=vec![true;out.order.len()];
    let mut stack=Vec::new();
    let mut retained=Vec::<(usize,Option<super::transform::RoundedClip>)>::new();
    for (index,op) in out.order.iter().enumerate() {
        match *op {
            PaintOp::PushRoundedClip(clip)=>{
                if retained.last().is_some_and(|(previous,closed)| *closed==Some(clip)
                    && (*previous<cut)==(index<cut)) {
                    let (previous,_)=retained.pop().unwrap();
                    keep[previous]=false;
                    keep[index]=false;
                } else {retained.push((index,None));}
                stack.push(clip);
            }
            PaintOp::PopRoundedClip=>retained.push((index,stack.pop())),
            _=>retained.push((index,None)),
        }
    }
    let mut offsets=Vec::with_capacity(keep.len()+1);
    offsets.push(0);
    for retained in &keep {offsets.push(offsets.last().unwrap()+usize::from(*retained));}
    out.order=out.order.iter().zip(keep).filter_map(|(op,keep)|keep.then_some(*op)).collect();
    out.raised_from=offsets[cut];
    if let Some(trace)=trace {
        for (_,start,end) in trace { *start=offsets[*start]; *end=offsets[*end]; }
    }
}

/// 从区间表里取同一节点可能出现的**最后一次**绘制区间；取 `end` 最大者 = 最终落笔位置。
pub fn trace_range_of(ranges: &PaintRanges, id: u32) -> Option<(usize, usize)> {
    ranges
        .iter()
        .filter(|(nid, _, _)| *nid == id)
        .map(|(_, s, e)| (*s, *e))
        .max_by_key(|(_, e)| *e)
}

/// 一个层叠上下文（CSS stacking context）。
///
/// **2026-11-03 起绘制与命中都按本结构走**，取代此前的「全局单层提升 + 排空式批次」
/// 近似。单层近似的两处失效实证：
///  ① `.meeting-mode`(z30) 的子节点 `.meeting-home`(z30) 被摘进下一轮批次，
///     在 z2024 的菜单之后才画 ⇒ 整片盖住菜单（「会议模式下菜单被遮住」）；
///  ② 只要有祖先显式建上下文（`z-index:0` + 定位 / `opacity<1` / `transform`），
///     其后代的高 z 也必须被**困在**该上下文里。
///
/// 判据（CSS 的子集，覆盖本项目 CSS 面）：
///  - `z-index` 已声明且（非 0 **或** 已定位）——`z-index:auto` 解析为 `None`，不建上下文；
///  - `opacity < 1`；
///  - 有非 none 的 `transform`（identity 也形成上下文）。
///
/// 未覆盖（登记为已知边界，勿当已完成）：`isolation`/`filter`/`clip-path`/`mix-blend-mode`、
/// flex/grid 项的非定位 z-index 差异。
pub fn creates_stacking_context(node: &Node) -> bool {
    if matches!(node.style.position, Some(PositionKind::Fixed | PositionKind::Sticky)) { return true; }
    let z = node.style.z_index;
    let positioned = node.style.position.is_some();
    if z.is_some_and(|z| z != 0 || positioned) {
        return true;
    }
    if node.style.opacity.is_some_and(|o| o < 1.0) {
        return true;
    }
    node.style.transform.is_some()
}

/// 一个 frame **直接拥有**的子上下文。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameCtx {
    pub z: i32,
    /// 文档序（本 frame 内 DFS 计数）——同 z 时按它稳定排序。
    pub seq: usize,
    pub id: u32,
}

/// 求 `frame_id` 这个上下文**直接拥有**的子上下文清单。
///
/// 「直接拥有」= 从 frame 的子树往下走，遇到第一个建上下文的节点就收下、**不再深入**
/// （它内部的后代归它自己管）。绘制与命中都调这一个函数 ⇒ 两处口径不可能分叉。
/// 返回顺序 = 文档序；调用方自行按 `(z, seq)` 排序。
pub fn frame_contexts(tree: &Tree, frame_id: u32) -> Vec<FrameCtx> {
    let mut out = Vec::new();
    let mut seq = 0usize;
    let Some(frame) = tree.get(frame_id) else { return out };
    // 显式栈保持文档序：压反序
    let mut stack: Vec<u32> = frame.children.iter().rev().copied().collect();
    while let Some(id) = stack.pop() {
        let Some(n) = tree.get(id) else { continue };
        seq += 1;
        if creates_stacking_context(n) {
            out.push(FrameCtx {
                z: n.style.z_index.unwrap_or(0),
                seq,
                id,
            });
            continue;
        }
        for c in n.children.iter().rev() {
            stack.push(*c);
        }
    }
    out
}

/// **布局期一次遍历**建「frame → 直接子上下文」表（按 `(z, seq)` 排好序）。
///
/// 为什么缓存在 `VLayout` 而不在 paint 里现算：paint 每帧先收集一遍、再遍历一遍，
/// 根 frame 等于走两趟树；上下文嵌套几层就再乘几趟（实测 shot-app-full
/// 9.9s → 22.8s）。缓存后绘制与命中都是单趟，且**两处共用同一份**（口径不分叉）。
///
/// 语义：`creates_stacking_context` 的节点成为新的 frame，它的后代归属它自己；
/// 其余后代继续归当前 frame。`seq` 用全局文档序（同 z 排序稳定）。
pub fn build_frame_contexts(
    tree: &Tree,
) -> std::collections::HashMap<u32, Vec<FrameCtx>> {
    let mut map: std::collections::HashMap<u32, Vec<FrameCtx>> =
        std::collections::HashMap::new();
    let Some(root) = tree.root else { return map };
    fn dfs(
        tree: &Tree,
        id: u32,
        frame: u32,
        map: &mut std::collections::HashMap<u32, Vec<FrameCtx>>,
        seq: &mut usize,
    ) {
        let Some(n) = tree.get(id) else { return };
        for &c in &n.children {
            *seq += 1;
            let Some(ch) = tree.get(c) else { continue };
            if creates_stacking_context(ch) {
                map.entry(frame).or_default().push(FrameCtx {
                    z: ch.style.z_index.unwrap_or(0),
                    seq: *seq,
                    id: c,
                });
                // 上下文自成 frame：它的后代归它
                dfs(tree, c, c, map, seq);
            } else {
                dfs(tree, c, frame, map, seq);
            }
        }
    }
    let mut seq = 0usize;
    dfs(tree, root, root, &mut map, &mut seq);
    for v in map.values_mut() {
        v.sort_by_key(|c| (c.z, c.seq));
    }
    map
}

/// 取某 frame 的直接子上下文（已按 `(z, 文档序)` 升序）；无则空切片。
pub fn contexts_of(layout: &VLayout, frame_id: u32) -> &[FrameCtx] {
    layout
        .frame_ctx
        .get(&frame_id)
        .map(|v| v.as_slice())
        .unwrap_or(&[])
}

/// 矩形**严格**相交（仅接触边不算——贴合边界的兄弟不遮挡任何像素）。
pub fn rects_overlap(a: AbsRect, b: AbsRect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

/// 「后画且严格相交」的节点清单——回答「谁可能盖住了 target」。
///
/// 判据用**绘制区间**而不是 z：区间是实际落笔顺序，跨 frame 也成立（子上下文的 z
/// 只在所属 frame 内比较，拿 z 跨 frame 比就是错的）。
/// 三条排除，各自都是一次误报源：
///  - 目标自己的**后代**：它们本就该画在目标之上（如在父层之后绘制的 z=1 装饰层）；
///  - **零面积**盒：`height:0` 的定位壳、空文本锚点不画任何像素；
///  - **早于/等于**目标落笔的节点（`start < target_end`）。
///
/// 返回 `(落笔下标, 节点 id)`，按落笔下标升序，最多 `limit` 条。
pub fn later_overlappers(
    tree: &Tree,
    ranges: &PaintRanges,
    rects: &std::collections::HashMap<u32, AbsRect>,
    target: u32,
    target_rect: AbsRect,
    target_end: usize,
    limit: usize,
) -> Vec<(usize, u32)> {
    // 同一节点可能被 walk 多次（不同上下文层），取最后一次落笔
    let mut last: std::collections::HashMap<u32, (usize, usize)> =
        std::collections::HashMap::new();
    for (id, s, e) in ranges {
        let slot = last.entry(*id).or_insert((*s, *e));
        if *e > slot.1 {
            *slot = (*s, *e);
        }
    }
    let is_descendant = |id: u32| -> bool {
        let mut cur = tree.get(id).and_then(|n| n.parent);
        while let Some(p) = cur {
            if p == target {
                return true;
            }
            cur = tree.get(p).and_then(|n| n.parent);
        }
        false
    };
    let mut out: Vec<(usize, u32)> = Vec::new();
    for (id, (s, _e)) in last {
        if id == target || s < target_end || is_descendant(id) {
            continue;
        }
        if let Some(r) = rects.get(&id) {
            if r.w <= 0.0 || r.h <= 0.0 {
                continue;
            }
            if rects_overlap(*r, target_rect) {
                out.push((s, id));
            }
        }
    }
    out.sort();
    out.truncate(limit);
    out
}

/// 从 frame 到某个子上下文**祖先链**上累积的（alpha 乘积, 裁剪区交集）。
/// 上下文被「摘出」常规流单独绘制时，祖先的 `opacity` 与 `overflow` 裁剪仍然生效。
///
/// **不含上下文自己**：它自身的 `opacity`/`overflow` 由 `walk_flow` 在绘制它时
/// 各乘/各收一次。含进去会把 opacity 平方（本轮实测：opacity:0.5 的按钮画成 0.25）。
pub fn frame_path_state(
    tree: &Tree,
    rects: &std::collections::HashMap<u32, AbsRect>,
    frame_id: u32,
    ctx_id: u32,
) -> (f32, Option<[f32; 4]>) {
    frame_path_state_from(tree, rects, frame_id, ctx_id, 1.0, None)
}

/// 进入嵌套 frame 时，当前 frame 之外的祖先状态也必须保留。
/// clip 要逐层求交，不能先算局部交集再覆盖外层。
fn frame_path_state_from(
    tree: &Tree,
    rects: &std::collections::HashMap<u32, AbsRect>,
    frame_id: u32,
    ctx_id: u32,
    mut alpha: f32,
    mut clip: Option<[f32; 4]>,
) -> (f32, Option<[f32; 4]>) {
    let chain = frame_path(tree, frame_id, ctx_id);
    // chain 顺序 = [ctx, …, frame]；反转后 = [frame, …, ctx]，**去掉末尾的 ctx**
    // （它自身的 opacity/overflow 由 walk_flow 绘制它时各乘/各收一次）。
    let stop = chain.len().saturating_sub(1);
    for id in chain.iter().rev().take(stop) {
        let Some(n) = tree.get(*id) else { continue };
        if let Some(r) = rects.get(id) {
            clip = child_clip_rect(n, *r, clip);
        }
        alpha *= n.style.opacity.unwrap_or(1.0);
    }
    (alpha, clip)
}

/// 路径上是否已被 `pointer-events:none` 覆盖（CSS 该属性继承）。
/// 命中侧要用它给子上下文恢复正确的继承值——上下文被「摘」出来单独命中时，
/// 祖先的 `pointer-events:none` 仍然有效。**不含上下文自己**（同理，避免重复）。
pub fn frame_path_pe_none(tree: &Tree, frame_id: u32, ctx_id: u32) -> bool {
    frame_path_pe_none_from(tree, frame_id, ctx_id, false)
}

fn frame_path_pe_none_from(tree: &Tree, frame_id: u32, ctx_id: u32, mut pe_none: bool) -> bool {
    let chain = frame_path(tree, frame_id, ctx_id);
    let stop = chain.len().saturating_sub(1);
    for id in chain.iter().rev().take(stop) {
        let Some(n) = tree.get(*id) else { continue };
        if let Some(p) = n.style.pointer_events {
            pe_none = p == crate::vline::style::PointerEvents::None;
        }
    }
    pe_none
}

/// 命中进入子 frame 的继承态，与绘制沿同一条祖先链取 clip。
/// pointer-events 可以被后代显式 auto 覆盖，不能把内外两段简单做 OR。
pub(crate) fn frame_path_input_state(
    tree: &Tree,
    rects: &std::collections::HashMap<u32, AbsRect>,
    frame_id: u32,
    ctx_id: u32,
    clip: Option<[f32; 4]>,
    pe_none: bool,
) -> (Option<[f32; 4]>, bool) {
    let (_, clip) = frame_path_state_from(tree, rects, frame_id, ctx_id, 1.0, clip);
    let pe_none = frame_path_pe_none_from(tree, frame_id, ctx_id, pe_none);
    (clip, pe_none)
}

/// frame → 目标节点的祖先链（含两端，frame 在最后）。
fn frame_path(tree: &Tree, frame_id: u32, target: u32) -> Vec<u32> {
    let mut chain: Vec<u32> = Vec::new();
    let mut cur = Some(target);
    while let Some(id) = cur {
        if id == frame_id {
            break;
        }
        chain.push(id);
        cur = tree.get(id).and_then(|n| n.parent);
    }
    chain.push(frame_id);
    chain
}

/// 一个 frame 内「非上下文」子节点的**绘制顺序**。
///
/// 层叠近似（同层内）：负 z < 常规流 < 绝对定位；同层按树序稳定。
/// 绘制按此顺序、命中取**逆序**（后画者先命中）——两处调同一个函数，口径不会分叉。
/// `skip` = 本 frame 直接拥有的非零 z 子上下文（零层上下文原位内联）。
pub fn flow_children(tree: &Tree, node: &Node, skip: &[u32]) -> Vec<u32> {
    let mut kids: Vec<(u8, i32, usize, u32)> = Vec::new();
    for (i, &c) in node.children.iter().enumerate() {
        if skip.contains(&c) {
            continue;
        }
        let Some(child) = tree.get(c) else {
            kids.push((1, 0, i, c));
            continue;
        };
        let z = child.style.z_index.unwrap_or(0);
        kids.push(if z < 0 {
            (0u8, z, i, c)
        } else if matches!(child.style.position, Some(PositionKind::Absolute | PositionKind::Fixed | PositionKind::Sticky)) {
            (2u8, 0, i, c)
        } else {
            (1u8, 0, i, c)
        });
    }
    kids.sort_by_key(|&(layer, z, i, _)| (layer, z, i));
    kids.into_iter().map(|(_, _, _, c)| c).collect()
}

/// 画一个层叠上下文：自身盒面 → 负 z 子上下文 → 常规流 → 正 z 子上下文。
///
/// 关键区分（2026-11-03 修正）：**建上下文 ≠ 提升**。
///  - `opacity<1` / `transform` / `z-index:0` 建的上下文只是「困住后代」，
///    它自己**仍按常规流位置绘制**（内联，见 `walk_inner` 对这类孩子的处理）；
///  - 只有 `z > 0` 的上下文才延后到常规流之后（= 浮层层，`raised_from` 之后）。
///
/// 若把内联上下文也延后，`opacity:0.5` 的普通元素会被抬到所有常规流内容之上
/// （`split_raised` 的 base 层直接空掉——本批单测 `split_raised_remaps_image_indices`
/// 抓到过）。
///
/// 负 z 在 `walk_inner` 的 frame 自身盒面之后落笔；与正层都使用同一祖先状态恢复。
#[allow(clippy::too_many_arguments)]
fn paint_frame(
    tree: &Tree,
    layout: &VLayout,
    font: &mut FontSystem,
    frame_id: u32,
    alpha: f32,
    clip: Option<[f32; 4]>,
    is_root: bool,
    mut trace: Option<&mut PaintRanges>,
    out: &mut Painted,
    form: Option<&FormPaint>,
) {
    let opacity = tree.get(frame_id).and_then(|node| node.style.opacity).unwrap_or(1.0);
    if opacity <= 0.0 || !layout.transform_visible(frame_id) {
        if is_root { out.raised_from = out.order.len(); }
        return;
    }
    let transform=layout.local_transform(tree,frame_id);
    if transform.inverse().is_none() {
        if is_root { out.raised_from=out.order.len(); }
        return;
    }
    let transformed=transform!=super::transform::Affine::IDENTITY;
    if transformed { out.order.push(PaintOp::PushTransform(transform)); }
    // PushTransform freezes the incoming clip in the parent coordinate space.
    // Child-local scissor changes no longer intersect it as if axes were equal.
    let clip=if transformed { None } else { clip };
    let grouped = opacity < 1.0;
    if grouped { out.order.push(PaintOp::PushOpacity(opacity)); }
    // 直接子上下文来自布局期缓存（已按 (z, 文档序) 排好序）
    let ctxs = contexts_of(layout, frame_id);
    // 非零 z 归所属 frame 调度；零层上下文仍由 walk 原位内联。
    let skip: Vec<u32> = ctxs.iter().filter(|c| c.z != 0).map(|c| c.id).collect();
    walk_flow(
        tree,
        layout,
        font,
        frame_id,
        alpha,
        clip,
        &skip,
        trace.as_deref_mut(),
        out,
        form,
    );
    if is_root {
        // 全局浮层层起点：此后画的全部是根 frame 的正 z 子上下文（及其后代）
        out.raised_from = out.order.len();
    }
    for c in ctxs.iter().filter(|c| c.z > 0) {
        paint_child_context(tree, layout, font, frame_id, c.id, alpha, clip, trace.as_deref_mut(), out, form);
    }
    if grouped { out.order.push(PaintOp::PopOpacity); }
    if transformed { out.order.push(PaintOp::PopTransform); }
    // A root composite/transform scope is atomic around the external editor layer.
    if is_root && (grouped || transformed) { out.raised_from=out.order.len(); }
}

#[allow(clippy::too_many_arguments)]
fn paint_child_context(
    tree: &Tree, layout: &VLayout, font: &mut FontSystem, frame: u32, child: u32,
    alpha: f32, clip: Option<[f32; 4]>, trace: Option<&mut PaintRanges>,
    out: &mut Painted, form: Option<&FormPaint>,
) {
    let rounded=frame_path(tree,frame,child).into_iter().rev().filter(|id|*id!=child)
        .filter_map(|id| rounded_clip(tree,layout,id)).collect::<Vec<_>>();
    for boundary in &rounded { out.order.push(PaintOp::PushRoundedClip(*boundary)); }
    let (_, inherited) = frame_path_state_from(tree, &layout.rects, frame, child, alpha, clip);
    // 摘出的正/负上下文都恢复同一条祖先裁剪链，画完还给所属 frame。
    if inherited != clip { out.order.push(PaintOp::Clip(inherited)); }
    paint_frame(tree, layout, font, child, alpha, inherited, false, trace, out, form);
    if inherited != clip { out.order.push(PaintOp::Clip(clip)); }
    for _ in rounded { out.order.push(PaintOp::PopRoundedClip); }
}

/// 子内容裁剪盒（A3.3）：`overflow-x/y` 任一轴 hidden/clip/scroll/auto 时，
/// CSS 的溢出裁剪区是**padding box**（不是 border box——否则边框会被内容盖住）。
/// 返回 `Some` 表示从本节点起子内容受该矩形约束；空矩形（宽或高 ≤0）会让整棵
/// 子树跳过（相当于 CSS 的 clip 后无可见内容）。
pub(crate) fn child_clip_rect(
    node: &Node,
    rect: AbsRect,
    inherited: Option<[f32; 4]>,
) -> Option<[f32; 4]> {
    let clips = |o: Option<OverflowKind>| {
        matches!(
            o,
            Some(OverflowKind::Hidden | OverflowKind::Clip | OverflowKind::Scroll | OverflowKind::Auto)
        )
    };
    if !clips(node.style.overflow_x) && !clips(node.style.overflow_y) {
        return inherited;
    }
    // 边宽口径与布局一致（单边简写只写 `border_edges.side`，`border` 简写两边都写）。
    // **padding 不属于裁剪区**：外阴影/焦点环画在子元素框外，若按 content box 裁，
    // 容器的 padding 会把子元素的溢出部分整段剪掉（用户报障：输入框聚焦环左侧
    // 一刀切，`.pad-body` 的 16px 左 padding 正好压在框缘上）。
    let edges = node.style.effective_border();
    let (left, top, right, bottom) = (edges.left, edges.top, edges.right, edges.bottom);
    let own = [
        rect.x + left,
        rect.y + top,
        (rect.w - left - right).max(0.0),
        (rect.h - top - bottom).max(0.0),
    ];
    Some(match inherited {
        None => own,
        Some(c) => intersect_rects(c, own).unwrap_or([0.0, 0.0, 0.0, 0.0]),
    })
}

pub(crate) fn rounded_clip(tree:&Tree,layout:&VLayout,id:u32) -> Option<super::transform::RoundedClip> {
    let node=tree.get(id)?;
    let rect=*layout.rects.get(&id)?;
    let boundary=child_clip_rect(node,rect,None)?;
    let edges = node.style.effective_border();
    let corners = node.style.resolved_corners([rect.w, rect.h])
        .inset([edges.top, edges.right, edges.bottom, edges.left], [boundary[2], boundary[3]]);
    (!corners.is_square()).then_some(super::transform::RoundedClip::shape(boundary, corners, layout.transform(id)))
}

fn intersect_rects(a: [f32; 4], b: [f32; 4]) -> Option<[f32; 4]> {
    let x0 = a[0].max(b[0]);
    let y0 = a[1].max(b[1]);
    let x1 = (a[0] + a[2]).min(b[0] + b[2]);
    let y1 = (a[1] + a[3]).min(b[1] + b[3]);
    if x1 <= x0 || y1 <= y0 {
        None
    } else {
        Some([x0, y0, x1 - x0, y1 - y0])
    }
}

/// 每个节点在 `order` 里占据的**绘制区间**（`start..end`，半开）。
/// 供闸门回答「谁盖住了谁」——矩形匹配会歧义（多层全屏底色 rect 相同），
/// 节点身份才唯一。区间粒度是「本节点及其后代」，比较两个节点的 `start`
/// 即可判定前后（后画者覆盖先画者）。
pub type PaintRanges = Vec<(u32, usize, usize)>;

/// 常规流遍历（**不跨越上下文边界**）：画本节点自身盒面与「非上下文后代」。
///
/// `skip` = 本 frame 直接拥有的子上下文（它们由 `paint_frame` 在常规流之后单独绘制，
/// 以保证子上下文的 z 不与 frame 外的东西比较）。`skip` 是升序小数组（上下文数量级
/// 通常 <64），用 `contains` 线性查找足够，省掉 HashSet 的构造开销。
#[allow(clippy::too_many_arguments)]
fn walk_flow(
    tree: &Tree,
    layout: &VLayout,
    font: &mut FontSystem,
    id: u32,
    alpha: f32,
    clip: Option<[f32; 4]>,
    skip: &[u32],
    mut trace: Option<&mut PaintRanges>,
    out: &mut Painted,
    form: Option<&FormPaint>,
) {
    let start = out.order.len();
    walk_inner(
        tree,
        layout,
        font,
        id,
        alpha,
        clip,
        skip,
        trace.as_deref_mut(),
        out,
        form,
    );
    if let Some(t) = trace {
        t.push((id, start, out.order.len()));
    }
}

#[allow(clippy::too_many_arguments)]
fn walk_inner(
    tree: &Tree,
    layout: &VLayout,
    font: &mut FontSystem,
    id: u32,
    alpha: f32,
    clip: Option<[f32; 4]>,
    skip: &[u32],
    mut trace: Option<&mut PaintRanges>,
    out: &mut Painted,
    form: Option<&FormPaint>,
) {
    let Some(node) = tree.get(id) else { return };
    if !layout.transform_visible(id) { return; }
    let Some(rect) = layout.rects.get(&id) else { return };
    // 零尺寸盒子自身不可见（vueuc 的 v-binder 定位壳就是 height:0），但 CSS
    // 的 overflow 默认可见——绝对定位的后代仍会溢出它照常绘制。只跳过自身
    // 盒面，不能连子树一起剪掉（浮层内容全挂在这类壳下面）。
    let self_paint = rect.w > 0.0 && rect.h > 0.0;
    let visible = node.style.visibility != Some(crate::vline::style::VisibilityKind::Hidden);
    // Context opacity is applied to its completed offscreen group, not each primitive.
    let edges = node.style.effective_border();
    let stroke = if edges.top == edges.right && edges.top == edges.bottom && edges.top == edges.left {
        edges.top.max(0.0).min(rect.w.min(rect.h) / 2.0)
    } else { 0.0 };
    let content = layout.content_rect(id).unwrap_or(*rect);
    let corners = node.style.resolved_corners([rect.w, rect.h]);
    let radius = corners.uniform_circle().unwrap_or(0.0);
    let outer = RoundedShape { rect: [rect.x, rect.y, rect.w, rect.h], corners };
    let padding_rect = [rect.x + edges.left, rect.y + edges.top,
        (rect.w - edges.left - edges.right).max(0.0), (rect.h - edges.top - edges.bottom).max(0.0)];
    let inner = RoundedShape { rect: padding_rect, corners: corners
        .inset([edges.top, edges.right, edges.bottom, edges.left], [padding_rect[2], padding_rect[3]]) };
    let complex_corners = corners.uniform_circle().is_none();
    let classes = node.prop("class").unwrap_or("");
    let has_class = |name: &str| classes.split_whitespace().any(|class| class == name);
    // 浮层投影**只认样式声明**：CSS 的 `box-shadow`（经 native-styles.tbl）与宿主
    // 合成浮层在 `sheet.rs` 里镜像的同一条声明。此前这里有一条按 class 硬编码的
    // 「手写光晕」兜底，等于同一个高度声明了两次、且绕开 DPI 缩放——已随 §14 的
    // 解析式阴影一并删除，`.menu-popup` 的阴影改由 sheet.rs 提供。
    if visible && self_paint {
        for sh in node.style.box_shadow.iter().rev() {
            if !sh.inset {
                if complex_corners { push_corner_shadow(out, outer, layout.transform(id), sh, alpha); }
                else { push_shadow(out, *rect, radius, sh, alpha); }
            }
        }
    }
    // 背景先画、边框后画（CSS 绘制顺序）。旧实现顺序相反且用「整块填边框色 +
    // 背景内缩覆盖」模拟边框：`background:transparent` 的元素没有覆盖层，整块
    // 变成边框色（查找面板「＋ 添加条件」渲染成灰条的真因，见 §15）。
    if visible && self_paint && let Some(mut c) = node.style.background {
        c[3] *= alpha;
        // `background:transparent` 不必产出实例（alpha 0 的实例对混合无影响）。
        if c[3] > 0.0 {
            let (x, y, w, h) = if stroke > 0.0 && node.style.border_color.is_some() {
                (rect.x + stroke, rect.y + stroke, rect.w - stroke * 2.0, rect.h - stroke * 2.0)
            } else { (rect.x, rect.y, rect.w, rect.h) };
            if complex_corners {
                let shape = if stroke > 0.0 && node.style.border_color.is_some() { inner } else { outer };
                push_corner_fill(out, shape, layout.transform(id), c);
            } else if has_class("modal-footer") && node.parent.and_then(|parent| tree.get(parent)).is_some_and(|parent| {
                parent.prop("class").unwrap_or("").split_whitespace().any(|class| class == "modal")
            }) {
                let bottom_radius = node.parent.and_then(|id| tree.get(id).zip(layout.rects.get(&id)))
                    .map(|(parent, rect)| parent.style.resolved_radius([rect.w, rect.h]) - parent.style.border_width).unwrap_or(0.0).max(0.0);
                let inner_x = x + 1.0;
                let inner_w = (w - 2.0).max(0.0);
                let inner_h = (h - 1.0).max(0.0);
                out.order.push(PaintOp::Quad(out.quads.len()));
                out.quads.push(QuadInstance::rounded(inner_x, y, inner_w, inner_h, bottom_radius, c));
                out.order.push(PaintOp::Quad(out.quads.len()));
                out.quads.push(QuadInstance::solid(inner_x, y, inner_w, inner_h.min(bottom_radius), c));
            } else {
                out.order.push(PaintOp::Quad(out.quads.len()));
                out.quads.push(QuadInstance::rounded(x, y, w, h, (radius - stroke).max(0.0), c));
            }
        }
    }
    if visible && self_paint {
        let padding = AbsRect {
            x: rect.x + edges.left,
            y: rect.y + edges.top,
            w: rect.w - edges.left - edges.right,
            h: rect.h - edges.top - edges.bottom,
        };
        // Uniform-radius approximation; unequal border edges are not elliptical corners.
        let inner_radius = (radius - edges.top.max(edges.right).max(edges.bottom).max(edges.left)).max(0.0);
        for sh in node.style.box_shadow.iter().rev().filter(|sh| sh.inset) {
            if complex_corners { push_corner_shadow(out, inner, layout.transform(id), sh, alpha); }
            else { push_inset_shadow(out, padding, inner_radius, sh, alpha); }
        }
    }
    let colors = node.style.effective_border_colors();
    let uniform_colors = colors.iter().all(|color| *color == colors[0]);
    let complex_border = complex_corners || (!corners.is_square() && (stroke == 0.0 || !uniform_colors));
    if visible && complex_border && outer.rect != inner.rect {
        paint_corner_border(out, outer, inner, layout.transform(id), colors, alpha);
    }
    if visible && !complex_border && stroke > 0.0 && uniform_colors {
        if let Some(mut c) = colors[0] {
            c[3] *= alpha;
            if c[3] > 0.0 {
                out.order.push(PaintOp::Quad(out.quads.len()));
                out.quads.push(QuadInstance::ring(rect.x, rect.y, rect.w, rect.h, radius, stroke, c));
            }
        }
    }

    if visible && !complex_border && (stroke == 0.0 || !uniform_colors) {
        for ((x, y, w, h), color) in [
            (rect.x, rect.y, rect.w, edges.top),
            (rect.x + rect.w - edges.right, rect.y + edges.top, edges.right, (rect.h - edges.top - edges.bottom).max(0.0)),
            (rect.x, rect.y + rect.h - edges.bottom, rect.w, edges.bottom),
            (rect.x, rect.y + edges.top, edges.left, (rect.h - edges.top - edges.bottom).max(0.0)),
        ].into_iter().zip(colors) {
            if let Some(mut color) = color {
                color[3] *= alpha;
                if w > 0.0 && h > 0.0 && color[3] > 0.0 {
                    out.order.push(PaintOp::Quad(out.quads.len()));
                    out.quads.push(QuadInstance::solid(x, y, w, h, color));
                }
            }
        }
    }
    // 负层属于最近的 frame：在它自身背景/边框之后、常规流内容之前落笔。
    for context in contexts_of(layout, id).iter().filter(|context| context.z < 0) {
        paint_child_context(tree, layout, font, id, context.id, alpha, clip, trace.as_deref_mut(), out, form);
    }
    let rounded=rounded_clip(tree,layout,id);
    if let Some(boundary)=rounded { out.order.push(PaintOp::PushRoundedClip(boundary)); }
    if node.tag == "svg" {
        crate::vline::svg::paint_svg(tree, id, *rect, alpha, out);
    }

    // Images keep their content-box viewport. External SVG uses the same ordered
    // geometry painter; only decoded rasters go through the image atlas.
    if visible && node.tag == "img" {
        if let Some(src) = node.prop("src") {
            if !src.is_empty() && content.w > 0.0 && content.h > 0.0 && alpha > 0.0 {
                let [w, h] = node.style.object_size([content.w, content.h]);
                let offset = node.style.object_position.resolve([content.w - w, content.h - h]);
                let target = AbsRect { x: content.x + offset[0], y: content.y + offset[1], w, h };
                let viewport = [content.x, content.y, content.w, content.h];
                let target_box = [target.x, target.y, target.w, target.h];
                if target_box.iter().all(|v| v.is_finite()) && w > 0.0 && h > 0.0 {
                    let cropped = target.x < content.x || target.y < content.y || target.x + w > content.x + content.w || target.y + h > content.y + content.h;
                    let asset = tree.images.asset(src);
                    let svg = asset.as_deref().and_then(|asset| match asset { crate::render::image::Asset::Svg { document, .. } => Some(document), _ => None });
                    let image_clip = if cropped || svg.is_some() {
                        Some(clip.map_or(viewport, |c| intersect_rects(c, viewport).unwrap_or([0.0; 4])))
                    } else { clip };
                    let image_corners = corners.inset([content.y-rect.y, rect.x+rect.w-content.x-content.w,
                        rect.y+rect.h-content.y-content.h, content.x-rect.x], [content.w, content.h]);
                    let mask = !image_corners.is_square() && rounded.is_none_or(|boundary|
                        boundary.rect != viewport || boundary.radii() != image_corners);
                    if mask { out.order.push(PaintOp::PushRoundedClip(RoundedClip::shape(viewport, image_corners, layout.transform(id)))); }
                    if image_clip != clip { out.order.push(PaintOp::Clip(image_clip)); }
                    if let Some(document) = svg { document.paint(target, alpha, out); }
                    else {
                        out.order.push(PaintOp::Image(out.images.len()));
                        out.images.push(ImageDraw { src: src.to_string(), rect: target_box, alpha });
                    }
                    if image_clip != clip { out.order.push(PaintOp::Clip(clip)); }
                    if mask { out.order.push(PaintOp::PopRoundedClip); }
                }
            }
        }
    }

    // M3.3-lite：input/textarea 的值面（原生控件不产生文本子节点）。
    // 值经 JS `__inputValue` 同步；焦点框另画 caret / IME 组合段。
    if visible && (node.tag == "input" || node.tag == "textarea") {
        if node.tag == "input" && node.prop("type") == Some("range") {
            paint_range(node, *rect, stroke, out);
        } else {
            paint_input(tree, id, node, content, tree.text_line_height(id), alpha, clip, font, form, out);
        }
    }

    // M3.2：select 右侧下拉箭头（原生控件由 UA 画，本渲染器无伪元素可用，
    // 直接补一个 ▾ 字形；宽度已在布局 measure 里预留 font_size*0.9）。
    if visible && node.tag == "select" {
        let font_size = node.style.font_size.unwrap_or(DEFAULT_FONT_SIZE).max(1.0);
        let line_height = tree.text_line_height(id);
        let mut color = node.style.color.unwrap_or(DEFAULT_TEXT);
        color[3] *= alpha;
        let family = node.style.font_family.clone().unwrap_or_default();
        let origin_x = content.x + content.w - font_size * 0.8;
        let origin_y = content.y + ((content.h - line_height) / 2.0).max(0.0);
        out.order.push(PaintOp::Text(out.texts.len()));
        out.texts.push(TextDraw {
            text: "▾".to_string(),
            origin: [origin_x, origin_y],
            color,
            font_size,
            line_height,
            bold: false,
            family,
            shaped: None,
        });
    }

    if visible && node.kind != Kind::Comment
        && !node.text.is_empty()
        && node.tag != "input"
        && node.tag != "textarea"
    {
        let font_size = node.style.font_size.unwrap_or(DEFAULT_FONT_SIZE).max(1.0);
        let line_height = tree.text_line_height(id);
        let mut color = node.style.color.unwrap_or(DEFAULT_TEXT);
        color[3] *= alpha;
        let bold = node.style.bold;
        // A.31：字体族（含继承）——渲染与测量必须用同一份，否则换字体后
        // 居中/右对齐会按旧字形宽度算偏移，文字跑到框外
        let family = node.style.font_family.clone().unwrap_or_default();
        let text_box = layout.text_rects.get(&id).copied().unwrap_or(content);
        let (content_x, content_y, content_w, content_h) = (text_box.x, text_box.y, text_box.w, text_box.h);
        if content_w > 0.0 && content_h > 0.0 {
            let wrap_width = layout.normal_text_width(id).unwrap_or(content_w);
            if let Some(mut buffer) = static_text_buffer(tree, id, font, Some(wrap_width)) {
                // First slice: horizontal overflow:hidden only. Clip/auto/scroll
                // keep clipping but do not opt into ellipsis implicitly.
                let ellipsis = node.style.white_space == Some(WhiteSpaceKind::NoWrap)
                    && node.style.text_overflow == Some(TextOverflowKind::Ellipsis)
                    && node.style.overflow_x == Some(OverflowKind::Hidden)
                    && buffer.layout_runs().any(|run| run.line_w > content_w);
                if ellipsis {
                    buffer.set_ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(1)));
                    buffer.shape_until_scroll(font, false);
                }
                let overflow_clip = child_clip_rect(node, *rect, clip);
                // Ellipsis constrains the inline content edge. Block-axis ink
                // retains the padding-box overflow rule (e.g. font overhang).
                let text_clip = if ellipsis {
                    overflow_clip.map(|c| intersect_rects(c, [content_x, c[1], content_w, c[3]])
                        .unwrap_or([0.0; 4]))
                } else { overflow_clip };
                let clipped = text_clip != clip;
                if clipped { out.order.push(PaintOp::Clip(text_clip)); }
                if !text_clip.is_some_and(|c| c[2] <= 0.0 || c[3] <= 0.0) {
                    paint_document_selection(tree, id, &buffer, text_box, alpha, out);
                    for run in buffer.layout_runs() {
                        if run.line_top >= content_h { break; }
                        if run.glyphs.is_empty() { continue; }
                        let offset = match node.style.text_align.unwrap_or(TextAlign::Left) {
                            TextAlign::Left => 0.0,
                            TextAlign::Center => ((content_w - run.line_w) / 2.0).max(0.0),
                            TextAlign::Right => (content_w - run.line_w).max(0.0),
                        };
                        let origin = [content_x + offset, content_y + run.line_top];
                        let baseline = run.line_y - run.line_top;
                        paint_text_decorations(tree, id, origin, baseline, run.glyphs, alpha, font,
                            TextDecoration::UNDERLINE | TextDecoration::OVERLINE, out);
                        out.order.push(PaintOp::Text(out.texts.len()));
                        out.texts.push(TextDraw {
                            text: run.text.to_string(), origin,
                            color, font_size, line_height, bold, family: family.clone(),
                            shaped: Some(crate::render::ShapedRun { glyphs: run.glyphs.to_vec(), baseline }),
                        });
                        paint_text_decorations(tree, id, origin, baseline, run.glyphs, alpha, font,
                            TextDecoration::LINE_THROUGH, out);
                    }
                }
                if clipped { out.order.push(PaintOp::Clip(clip)); }
            } else {
                let mut buffer = Buffer::new(font, Metrics::new(font_size, line_height));
                // 血训（R1-F）：绘制可用宽必须**略宽于测得的行宽**，否则测量与绘制
                // 的取整差会让 cosmo 在临界处折行（实测 title='CrabPad' 测宽 51.05px，
                // rect 宽 51.0px → 绘制按 51.0 折行，渲染成 'Crab' + 换行）。
                // 加 1px 容差：文本节点的 rect 宽本就是测量结果，不该再被当作硬约束；
                // 需要真正换行的容器（段落文本）由 Node 自身多行测量给出高，不受影响。
                buffer.set_size(Some(content_w + 1.0), None);
                buffer.set_text(&node.text, &attrs_for_style(&node.style), Shaping::Advanced, None);
                buffer.shape_until_scroll(font, false);
                paint_document_selection(tree, id, &buffer, text_box, alpha, out);
                let runs: Vec<(String, f32, crate::render::ShapedRun)> = buffer.layout_runs().filter_map(|run| {
                    let start = run.glyphs.iter().map(|g| g.start).min()?;
                    let end = run.glyphs.iter().map(|g| g.end).max()?;
                    run.text.get(start..end).map(|s| (s.to_string(), run.line_w, crate::render::ShapedRun {
                        glyphs: run.glyphs.to_vec(), baseline: run.line_y - run.line_top,
                    }))
                }).collect();
                let origin_y = content_y;
                for (row, (text, width, shaped)) in runs.into_iter().enumerate() {
                    if row as f32 * line_height >= content_h { break; }
                    let origin_x = match node.style.text_align.unwrap_or(TextAlign::Left) {
                        TextAlign::Left => content_x,
                        TextAlign::Center => content_x + ((content_w - width) / 2.0).max(0.0),
                        TextAlign::Right => content_x + (content_w - width).max(0.0),
                    };
                    let origin = [origin_x, origin_y + row as f32 * line_height];
                    paint_text_decorations(tree, id, origin, shaped.baseline, &shaped.glyphs, alpha, font,
                        TextDecoration::UNDERLINE | TextDecoration::OVERLINE, out);
                    out.order.push(PaintOp::Text(out.texts.len())); out.texts.push(TextDraw { text, origin, color, font_size, line_height, bold, family: family.clone(),
                        shaped: node.style.letter_spacing.filter(|spacing| *spacing != 0.0).map(|_| shaped.clone()) });
                    paint_text_decorations(tree, id, origin, shaped.baseline, &shaped.glyphs, alpha, font,
                        TextDecoration::LINE_THROUGH, out);
                }
            }
        }
    }

    // A3.3：子内容按本节点 overflow 收窄裁剪区。自身背景已按父级裁剪
    // 画完；direct block text above has its own restored content clip scope.
    let child_clip = child_clip_rect(node, *rect, clip);
    let empty = child_clip.is_some_and(|c| c[2] <= 0.0 || c[3] <= 0.0);
    if empty {
        if rounded.is_some() {out.order.push(PaintOp::PopRoundedClip);}
        if visible && self_paint { paint_outline(node, *rect, layout.transform(id), alpha, out); }
        return;
    }
    let clipped = child_clip != clip;
    if clipped {
        out.order.push(PaintOp::Clip(child_clip));
    }
    // 层叠模型（2026-11-03 升级为**上下文树**）：本函数只负责当前 frame 的常规流。
    //
    // 两类「建上下文」的孩子处理不同，别合并：
    //  ① **非零 z**（`skip` 里）：由所属 frame 调度，负层在自身盒面之后、
    //     常规流之前，正层在常规流之后；两者均按 (z, 文档序)。
    //  ② **零层上下文**（opacity<1 / transform / z-index:0+定位）：**原位内联**绘制，
    //     但以 `paint_frame` 进入，使其后代的 z 被围在它内部（CSS 语义：
    //     建上下文 ≠ 提升）。
    //
    // 历史（勿回退）：此前是「全局单层提升 + 排空式批次」——任何 z>0 的节点都被摘到
    // 全局顶层，后摘的进下一轮批次。两处实证失效：`.meeting-home`(z30，父层内部)
    // 被排到 z2024 的菜单之后整片盖住菜单；`z-index:0`+定位 / `opacity<1` / `transform`
    // 的容器内部高 z 也会逃逸出去。
    //
    // 同层内的排序仍是 CSS 近似：负 z < 常规流 < 绝对定位；同层按树序稳定。
    for c in flow_children(tree, node, skip) {
        let is_ctx = tree.get(c).is_some_and(creates_stacking_context);
        if is_ctx {
            paint_frame(
                tree,
                layout,
                font,
                c,
                alpha,
                child_clip,
                false,
                trace.as_deref_mut(),
                out,
                form,
            );
        } else {
            walk_flow(
                tree,
                layout,
                font,
                c,
                alpha,
                child_clip,
                skip,
                trace.as_deref_mut(),
                out,
                form,
            );
        }
    }
    if clipped {
        out.order.push(PaintOp::Clip(clip));
    }
    if rounded.is_some() {out.order.push(PaintOp::PopRoundedClip);}
    if visible && self_paint { paint_outline(node, *rect, layout.transform(id), alpha, out); }
}

fn paint_text_decorations(tree: &Tree, id: u32, origin: [f32; 2], baseline: f32,
    glyphs: &[cosmic_text::LayoutGlyph], alpha: f32, font: &mut FontSystem, mask: u8, out: &mut Painted) {
    let Some(first) = glyphs.first() else { return; };
    let Some(face) = font.get_font(first.font_id, first.font_weight) else { return; };
    let metrics = face.metrics();
    let left = glyphs.iter().flat_map(|glyph| [glyph.x, glyph.x + glyph.w]).fold(f32::INFINITY, f32::min);
    let right = glyphs.iter().flat_map(|glyph| [glyph.x, glyph.x + glyph.w]).fold(f32::NEG_INFINITY, f32::max);
    if !left.is_finite() || !right.is_finite() || right <= left { return; }
    let mut ancestor = Some(id);
    for _ in 0..128 {
        let Some(node) = ancestor.and_then(|id| tree.get(id)) else { break; };
        let decoration = &node.style.text_decoration;
        let lines = decoration.lines & mask;
        if lines != 0 {
            let size = node.style.font_size.unwrap_or(first.font_size).max(1.0);
            let scale = size / f32::from(metrics.units_per_em.max(1));
            let automatic = metrics.underline.map_or(size * 0.05, |line| line.thickness.abs() * scale).max(1.0);
            let thickness = decoration.thickness.resolve(size, automatic);
            let mut color = decoration.color.or(node.style.color).unwrap_or(DEFAULT_TEXT);
            color[3] *= alpha;
            if thickness.is_finite() && thickness > 0.0 && color[3] > 0.0 {
                let underline = metrics.underline.map_or(size * 0.1, |line| -line.offset * scale);
                let underline = node.style.underline_offset.unwrap_or(DecorationLength::Auto).resolve(size, underline);
                let strike = metrics.strikeout.map_or(-size * 0.3, |line| -line.offset * scale);
                for (line, offset) in [(TextDecoration::UNDERLINE, underline),
                    (TextDecoration::OVERLINE, -metrics.ascent * scale), (TextDecoration::LINE_THROUGH, strike)] {
                    if lines & line != 0 {
                        paint_decoration_pattern([origin[0] + left, origin[1] + baseline + offset, right - left, thickness],
                            decoration.style, color, out);
                    }
                }
            }
        }
        if node.tag == "input" || node.tag == "textarea"
            || matches!(node.style.position, Some(PositionKind::Absolute | PositionKind::Fixed)) { break; }
        ancestor = node.parent;
    }
}

fn paint_decoration_pattern(rect: [f32; 4], style: DecorationStyle, color: [f32; 4], out: &mut Painted) {
    let [x, y, width, thickness] = rect;
    if !rect.iter().all(|value| value.is_finite()) || width <= 0.0 || thickness <= 0.0 { return; }
    let mut push = |rect: [f32; 4], radius: f32| {
        out.order.push(PaintOp::Quad(out.quads.len()));
        out.quads.push(QuadInstance::rounded(rect[0], rect[1], rect[2], rect[3], radius, color));
    };
    match style {
        DecorationStyle::Solid => push(rect, 0.0),
        DecorationStyle::Double => {
            push(rect, 0.0);
            push([x, y + thickness * 2.0, width, thickness], 0.0);
        },
        DecorationStyle::Dotted | DecorationStyle::Dashed => {
            let segment = if style == DecorationStyle::Dotted { thickness } else { thickness * 3.0 };
            let period = segment + thickness;
            let count = (width / period).ceil().clamp(1.0, 4096.0) as usize;
            let step = period.max(width / count as f32);
            for index in 0..count {
                let offset = index as f32 * step;
                if offset >= width { break; }
                push([x + offset, y, segment.min(width - offset), thickness],
                    if style == DecorationStyle::Dotted { thickness * 0.5 } else { 0.0 });
            }
        },
        DecorationStyle::Wavy => {
            // A bounded column tessellation; it does not require another GPU stream.
            let count = (width / (thickness * 0.5).max(0.5)).ceil().clamp(1.0, 4096.0) as usize;
            let step = width / count as f32;
            let period = (thickness * 6.0).max(4.0);
            for index in 0..count {
                let offset = index as f32 * step;
                let wave = ((offset + step * 0.5) / period * std::f32::consts::TAU).sin() * thickness;
                push([x + offset, y + wave, step, thickness], 0.0);
            }
        },
    }
}

fn paint_outline(node: &Node, rect: AbsRect, transform: Affine, alpha: f32, out: &mut Painted) {
    let outline = &node.style.outline;
    if !outline.solid || outline.width <= 0.0 { return; }
    let offset = outline.offset.max(-rect.w.min(rect.h) / 2.0);
    let outside = offset + outline.width;
    let w = rect.w + outside * 2.0;
    let h = rect.h + outside * 2.0;
    if w <= 0.0 || h <= 0.0 { return; }
    let mut color = outline.color.or(node.style.color).unwrap_or(DEFAULT_TEXT);
    color[3] *= alpha;
    if color[3] <= 0.0 { return; }
    let corners = node.style.resolved_corners([rect.w, rect.h]);
    if let Some(owner_radius) = corners.uniform_circle() {
        let radius = if owner_radius > 0.0 { (owner_radius + outside).max(0.0) } else { 0.0 };
        out.order.push(PaintOp::Quad(out.quads.len()));
        out.quads.push(QuadInstance::ring(rect.x - outside, rect.y - outside, w, h, radius, outline.width, color));
    } else {
        let outer = RoundedShape { rect: [rect.x-outside, rect.y-outside, w, h], corners: corners.spread(outside, [w,h]) };
        let inner_rect = [rect.x-offset, rect.y-offset, (rect.w+offset*2.0).max(0.0), (rect.h+offset*2.0).max(0.0)];
        let inner = RoundedShape { rect: inner_rect, corners: corners.spread(offset, [inner_rect[2],inner_rect[3]]) };
        push_curve_effect(out, outer.rect, transform, CurveMask { caster: inner, owner: outer, blur: 0.0, inset: true, edge: None }, color);
    }
}

/// range 是原生数值控件，不走文本输入框：轨道 + 当前位置滑块。
fn paint_range(node: &Node, rect: AbsRect, stroke: f32, out: &mut Painted) {
    let value = node.prop("__inputValue").and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
    let min = node.prop("min").and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
    let max = node.prop("max").and_then(|v| v.parse::<f64>().ok()).unwrap_or(100.0);
    let fraction = if max > min { ((value - min) / (max - min)).clamp(0.0, 1.0) } else { 0.0 } as f32;
    let track_h = 4.0f32.min(rect.h / 2.0).max(1.0);
    let x = rect.x + stroke;
    let width = (rect.w - stroke * 2.0).max(0.0);
    let y = rect.y + (rect.h - track_h) / 2.0;
    let track = node.style.color.unwrap_or([0.55, 0.58, 0.64, 1.0]);
    let accent = [0.18, 0.44, 0.85, 1.0];
    out.order.push(PaintOp::Quad(out.quads.len()));
    out.quads.push(QuadInstance::solid(x, y, width, track_h, track));
    out.order.push(PaintOp::Quad(out.quads.len()));
    out.quads.push(QuadInstance::solid(x, y, width * fraction, track_h, accent));
    let thumb = 12.0f32.min(rect.h).max(4.0);
    let tx = x + fraction * (width - thumb).max(0.0);
    out.order.push(PaintOp::Quad(out.quads.len()));
    out.quads.push(QuadInstance::rounded(tx, rect.y + (rect.h - thumb) / 2.0, thumb, thumb, thumb / 2.0, accent));
}

/// input/textarea 的值面绘制（与命中、IME 共用文字几何）。
///
/// 值来源 = 焦点编辑态（宿主权威）或 `__inputValue`（JS 每次 take 同步）；
/// 空值回落 `placeholder`（降低不透明度以区分）。文本按内容盒裁剪，焦点态
/// 以 caret 为锚做横向卷动（长路径/长正则不把 caret 推出可视区）。
fn paint_input(
    tree: &Tree,
    id: u32,
    node: &Node,
    content: AbsRect,
    line_height: f32,
    alpha: f32,
    clip: Option<[f32; 4]>,
    font: &mut FontSystem,
    form: Option<&FormPaint>,
    out: &mut Painted,
) {
    let focused = form.filter(|f| f.id == id);
    let raw = match focused {
        Some(f) => f.text,
        None => node.prop("__inputValue").unwrap_or(""),
    };
    // IME 组合期（preedit 非空、尚未提交）也算「已有输入」：否则占位符会
    // 与控制段叠在一起，观感是「输入了文字但提示还在」。preedit 本身画在
    // caret 处（见下），这里只需让占位符让位。
    let composing = focused.is_some_and(|f| !f.preedit.is_empty());
    let placeholder = raw.is_empty() && !composing;
    let presentation = focused.map(|form| {
        let start = node.prop("__selectionStart").and_then(|value| value.parse::<usize>().ok()).unwrap_or(form.caret);
        let end = node.prop("__selectionEnd").and_then(|value| value.parse::<usize>().ok()).unwrap_or(form.caret);
        let preedit_caret = node.prop("__preeditCaret").and_then(|value| value.parse::<usize>().ok());
        let mut value = crate::input::TextPresentation::new(raw, (start, end), form.preedit, preedit_caret);
        if value.composition.is_none() && node.prop("__caretAffinity") == Some("before") { value.affinity = cosmic_text::Affinity::Before; }
        value
    });
    let display = if placeholder {
        node.prop("placeholder").unwrap_or("")
    } else {
        presentation.as_ref().map(|value| value.text.as_str()).unwrap_or(raw)
    };
    if display.is_empty() && focused.is_none() {
        return;
    }
    let font_size = node.style.font_size.unwrap_or(DEFAULT_FONT_SIZE).max(1.0);
    let mut color = node.style.color.unwrap_or(DEFAULT_TEXT);
    // 占位符色：样式表 `::placeholder` 声明优先（组件库用它隐藏原生占位符、
    // 由 placeholder 元素接管显示）；无声明才用「前景色 0.62 降透明」的缺省
    // 策略（各主题下均 ≥4.5:1；灰色常量会在深色底座失配）。
    if placeholder {
        color = node.style.placeholder_color.unwrap_or(color);
        if node.style.placeholder_color.is_none() {
            color[3] *= 0.62;
        }
    }
    color[3] *= alpha;
    let family = node.style.font_family.clone().unwrap_or_default();
    let (content_x, content_y, content_w, content_h) = (content.x, content.y, content.w, content.h);
    if content_w <= 0.0 || content_h <= 0.0 {
        return;
    }
    let affinity = presentation.as_ref().map(|value| value.affinity).unwrap_or(cosmic_text::Affinity::After);
    let mut geometry = crate::input::TextGeometry::with_tracking(font, display, [content_x, content_y, content_w, content_h],
        font_size, line_height, node.style.bold, &family, node.tag == "textarea", presentation.as_ref().map(|value| value.caret), affinity,
        node.style.letter_spacing.unwrap_or(0.0));
    if let Some(value) = &presentation {
        if let (Some(x), Some(y)) = (node.prop("__inputScrollX"), node.prop("__inputScrollY")) {
            if let (Ok(x), Ok(y)) = (x.parse::<f32>(), y.parse::<f32>()) { geometry.reveal(value.caret, value.affinity, [x, y]); }
        }
    }
    let own = [content_x, content_y, content_w, content_h];
    let input_clip = clip.map_or(own, |inherited| intersect_rects(inherited, own).unwrap_or([0.0; 4]));
    out.order.push(PaintOp::Clip(Some(input_clip)));
    if let Some(value) = &presentation {
        for [x, y, w, h] in geometry.selection(value.selection.0, value.selection.1) {
            out.order.push(PaintOp::Quad(out.quads.len()));
            out.quads.push(QuadInstance::solid(x, y, w, h, [0.16, 0.38, 0.95, 0.4 * alpha]));
        }
    }
    // 完全透明的占位符一个字形都不画（组件库隐藏原生占位符的形态）；
    // caret / 组合段仍照常绘制。
    let placeholder_invisible = placeholder && color[3] <= 0.0;
    for row in geometry.lines().iter().filter(|row| !row.text.is_empty()) {
        if placeholder_invisible { break; }
        paint_text_decorations(tree, id, row.origin, row.shaped.baseline, &row.shaped.glyphs, alpha, font,
            TextDecoration::UNDERLINE | TextDecoration::OVERLINE, out);
        out.order.push(PaintOp::Text(out.texts.len()));
        out.texts.push(TextDraw { text: row.text.clone(), origin: row.origin, color, font_size, line_height,
            bold: node.style.bold, family: family.clone(), shaped: Some(row.shaped.clone()) });
        paint_text_decorations(tree, id, row.origin, row.shaped.baseline, &row.shaped.glyphs, alpha, font,
            TextDecoration::LINE_THROUGH, out);
    }
    if let (Some(f), Some(value)) = (focused, &presentation) {
        // caret/组合段跟随**值文本**前景色，不跟随占位符声明色
        let value_color = node.style.color.unwrap_or(DEFAULT_TEXT);
        let [caret_x, caret_y] = geometry.caret_with_affinity(value.caret, value.affinity);
        if let Some((start, end)) = value.composition {
            for [x, y, w, h] in geometry.selection(start, end) {
                out.order.push(PaintOp::Quad(out.quads.len()));
                let mut ink = value_color;
                ink[3] *= alpha;
                out.quads.push(QuadInstance::solid(x, y + h - 1.0, w, 1.0, ink));
            }
        }
        if f.caret_on {
            out.order.push(PaintOp::Quad(out.quads.len()));
            out.quads.push(QuadInstance::solid(caret_x, caret_y, 2.0, line_height.min(content_h).max(1.0),
                [value_color[0], value_color[1], value_color[2], alpha.max(0.9)]));
        }
    }
    out.order.push(PaintOp::Clip(clip));
}

fn push_curve_effect(out: &mut Painted, bounds: [f32; 4], transform: Affine, effect: CurveMask, color: [f32; 4]) {
    if bounds[2] <= 0.0 || bounds[3] <= 0.0 || color[3] <= 0.0 { return; }
    let mut clip = RoundedClip::uniform(bounds, 0.0, transform);
    clip.effect = Some(effect);
    out.order.push(PaintOp::PushRoundedClip(clip));
    out.order.push(PaintOp::Quad(out.quads.len()));
    out.quads.push(QuadInstance::solid(bounds[0], bounds[1], bounds[2], bounds[3], color));
    out.order.push(PaintOp::PopRoundedClip);
}

fn push_corner_fill(out: &mut Painted, shape: RoundedShape, transform: Affine, color: [f32; 4]) {
    out.order.push(PaintOp::PushRoundedClip(RoundedClip::shape(shape.rect, shape.corners, transform)));
    out.order.push(PaintOp::Quad(out.quads.len()));
    out.quads.push(QuadInstance::solid(shape.rect[0], shape.rect[1], shape.rect[2], shape.rect[3], color));
    out.order.push(PaintOp::PopRoundedClip);
}

fn push_corner_shadow(out: &mut Painted, shape: RoundedShape, transform: Affine, shadow: &BoxShadow, alpha: f32) {
    let [x, y, w, h] = shape.rect;
    let spread = if shadow.inset { -shadow.spread } else { shadow.spread };
    let caster = [x + shadow.x - spread, y + shadow.y - spread, (w + spread*2.0).max(0.0), (h + spread*2.0).max(0.0)];
    let padding = shadow.blur.max(1.0);
    let bounds = if shadow.inset { shape.rect }
        else { [caster[0]-padding, caster[1]-padding, caster[2]+padding*2.0, caster[3]+padding*2.0] };
    let mut color = shadow.color;
    color[3] *= alpha;
    push_curve_effect(out, bounds, transform, CurveMask {
        caster: RoundedShape { rect: caster, corners: shape.corners.spread(spread, [caster[2], caster[3]]) },
        owner: shape, blur: shadow.blur.max(0.0), inset: shadow.inset, edge: None,
    }, color);
}

fn paint_corner_border(out: &mut Painted, outer: RoundedShape, inner: RoundedShape, transform: Affine,
    colors: [Option<[f32; 4]>; 4], alpha: f32) {
    let effect = CurveMask { caster: inner, owner: outer, blur: 0.0, inset: true, edge: None };
    if colors.iter().all(|color| *color == colors[0]) {
        if let Some(mut color) = colors[0] {
            color[3] *= alpha;
            push_curve_effect(out, outer.rect, transform, effect, color);
        }
    } else {
        // Each edge owns a disjoint wedge of the complete curved ring, not a
        // rectangular band that drops the arc between the inner and outer curves.
        for (edge, color) in colors.into_iter().enumerate() {
            if let Some(mut color) = color {
                color[3] *= alpha;
                push_curve_effect(out, outer.rect, transform,
                    CurveMask { edge: Some(edge as u8), ..effect }, color);
            }
        }
    }
}

/// One analytic shadow instance; the unshifted owner is a separate knockout mask.
/// Blur retains the bounded quadratic falloff, not full Gaussian CSS parity.
fn push_shadow(out: &mut Painted, rect: AbsRect, radius: f32, sh: &BoxShadow, alpha: f32) {
    let blur = sh.blur.max(0.0);
    let spread = sh.spread;
    if rect.w + spread * 2.0 <= 0.0 || rect.h + spread * 2.0 <= 0.0 {
        return;
    }
    let pad = blur.max(1.0);
    let mut color = sh.color;
    color[3] *= alpha;
    if color[3] <= 0.0 {
        return;
    }
    let caster = [rect.x + sh.x - spread, rect.y + sh.y - spread,
        rect.w + spread * 2.0, rect.h + spread * 2.0];
    out.order.push(PaintOp::Shadow(out.shadows.len()));
    out.shadows.push(ShadowInstance {
        rect: [caster[0] - pad, caster[1] - pad, caster[2] + pad * 2.0, caster[3] + pad * 2.0],
        color,
        caster,
        clip: [rect.x, rect.y, rect.w, rect.h],
        params: [shadow_radius(if radius > 0.0 { radius + spread } else { 0.0 }, caster[2], caster[3]), shadow_radius(radius, rect.w, rect.h), blur, 0.0],
    });
}

fn shadow_radius(radius: f32, width: f32, height: f32) -> f32 {
    radius.max(0.0).min(width.min(height).max(0.0) / 2.0)
}

fn push_inset_shadow(out: &mut Painted, padding: AbsRect, radius: f32, sh: &BoxShadow, alpha: f32) {
    if padding.w <= 0.0 || padding.h <= 0.0 {
        return;
    }
    let mut color = sh.color;
    color[3] *= alpha;
    if color[3] <= 0.0 {
        return;
    }
    let caster = [padding.x + sh.x + sh.spread, padding.y + sh.y + sh.spread,
        (padding.w - sh.spread * 2.0).max(0.0), (padding.h - sh.spread * 2.0).max(0.0)];
    let rect = [padding.x, padding.y, padding.w, padding.h];
    out.order.push(PaintOp::Shadow(out.shadows.len()));
    out.shadows.push(ShadowInstance {
        rect,
        color,
        caster,
        clip: rect,
        params: [shadow_radius(if radius > 0.0 { radius - sh.spread } else { 0.0 }, caster[2], caster[3]), shadow_radius(radius, padding.w, padding.h), sh.blur.max(0.0), 1.0],
    });
}

fn buffer_text(buffer: &Buffer) -> String {
    buffer.lines.iter().map(|line| format!("{}{}", line.text(), line.ending().as_str())).collect()
}

fn buffer_cursor(buffer: &Buffer, byte: usize) -> cosmic_text::Cursor {
    let mut offset = 0;
    for (index, line) in buffer.lines.iter().enumerate() {
        let end = offset + line.text().len();
        if byte <= end || byte < end + line.ending().as_str().len() || index + 1 == buffer.lines.len() {
            let mut at = byte.saturating_sub(offset).min(line.text().len());
            while !line.text().is_char_boundary(at) { at -= 1; }
            return cosmic_text::Cursor::new(index, at);
        }
        offset = end + line.ending().as_str().len();
    }
    cosmic_text::Cursor::default()
}

fn text_row_offset(align: TextAlign, width: f32, line_width: f32) -> f32 {
    match align {
        TextAlign::Left => 0.0,
        TextAlign::Center => ((width - line_width) / 2.0).max(0.0),
        TextAlign::Right => (width - line_width).max(0.0),
    }
}

fn buffer_selection(buffer: &Buffer, content: AbsRect, align: TextAlign, start: usize, end: usize) -> Vec<[f32; 4]> {
    if start == end { return Vec::new(); }
    let first = buffer_cursor(buffer, start.min(end));
    let last = buffer_cursor(buffer, start.max(end));
    let own = [content.x, content.y, content.w, content.h];
    let mut result = Vec::new();
    for run in buffer.layout_runs() {
        if run.line_i < first.line || run.line_i > last.line || run.line_top >= content.h { continue; }
        let origin = content.x + text_row_offset(align, content.w, run.line_w);
        for (x, width) in run.highlight(first, last) {
            if let Some(rect) = intersect_rects(own, [origin + x, content.y + run.line_top, width, run.line_height]) {
                result.push(rect);
            }
        }
    }
    result
}

fn paint_document_selection(tree: &Tree, id: u32, buffer: &Buffer, content: AbsRect, alpha: f32, out: &mut Painted) {
    if tree.used_user_select(id) == super::style::UserSelect::None { return; }
    let Some(node) = tree.get(id) else { return; };
    let Some((start, end)) = node.prop("__documentSelectionStart").and_then(|value| value.parse().ok())
        .zip(node.prop("__documentSelectionEnd").and_then(|value| value.parse().ok())) else { return; };
    for [x, y, w, h] in buffer_selection(buffer, content, node.style.text_align.unwrap_or(TextAlign::Left), start, end) {
        out.order.push(PaintOp::Quad(out.quads.len()));
        out.quads.push(QuadInstance::solid(x, y, w, h, [0.16, 0.38, 0.95, 0.4 * alpha]));
    }
}

/// Static selection uses the same full paragraph, tracking, width and alignment as paint.
/// It does not create anonymous inline line boxes or expose a browser DOM Range API.
pub struct StaticTextGeometry {
    buffer: Buffer,
    text: String,
    content: AbsRect,
    align: TextAlign,
}

impl StaticTextGeometry {
    pub fn text(&self) -> &str { &self.text }

    pub fn hit(&self, x: f32, y: f32) -> usize {
        let y = y - self.content.y;
        let run = self.buffer.layout_runs().find(|run| y >= run.line_top && y < run.line_top + run.line_height)
            .or_else(|| if y < 0.0 { self.buffer.layout_runs().next() } else { self.buffer.layout_runs().last() });
        let offset = run.map_or(0.0, |run| text_row_offset(self.align, self.content.w, run.line_w));
        let cursor = self.buffer.hit(x - self.content.x - offset, y).unwrap_or_default();
        self.buffer.lines.iter().take(cursor.line).map(|line| line.text().len() + line.ending().as_str().len()).sum::<usize>() + cursor.index
    }

    pub fn point(&self, byte: usize) -> [f32; 2] {
        let cursor = buffer_cursor(&self.buffer, byte);
        let position = self.buffer.layout_runs().filter(|run| run.line_i == cursor.line)
            .filter_map(|run| run.cursor_position(&cursor).map(|x| [
                self.content.x + text_row_offset(self.align, self.content.w, run.line_w) + x,
                self.content.y + run.line_top,
            ])).last();
        position.unwrap_or([self.content.x, self.content.y])
    }

    pub fn selection(&self, start: usize, end: usize) -> Vec<[f32; 4]> {
        buffer_selection(&self.buffer, self.content, self.align, start, end)
    }
}

pub fn static_text_geometry(tree: &Tree, layout: &VLayout, id: u32, font: &mut FontSystem) -> Option<StaticTextGeometry> {
    let node = tree.get(id)?;
    if node.text.is_empty() || node.kind == Kind::Comment || matches!(node.tag.as_str(), "input" | "textarea" | "select")
        || node.style.visibility == Some(super::style::VisibilityKind::Hidden) { return None; }
    let content = layout.text_rects.get(&id).copied().or_else(|| layout.content_rect(id))?;
    if content.w <= 0.0 || content.h <= 0.0 { return None; }
    let mut buffer = if let Some(buffer) = static_text_buffer(tree, id, font, Some(layout.normal_text_width(id).unwrap_or(content.w))) {
        buffer
    } else {
        let mut buffer = Buffer::new(font, Metrics::new(node.style.font_size.unwrap_or(DEFAULT_FONT_SIZE).max(1.0), tree.text_line_height(id)));
        buffer.set_size(Some(content.w + 1.0), None);
        buffer.set_text(&node.text, &attrs_for_style(&node.style), Shaping::Advanced, None);
        buffer.shape_until_scroll(font, false);
        buffer
    };
    if static_text_wrap(tree, id).is_some() && node.style.white_space == Some(WhiteSpaceKind::NoWrap)
        && node.style.text_overflow == Some(TextOverflowKind::Ellipsis)
        && node.style.overflow_x == Some(OverflowKind::Hidden)
        && buffer.layout_runs().any(|run| run.line_w > content.w) {
        buffer.set_ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(1)));
        buffer.shape_until_scroll(font, false);
    }
    let text = buffer_text(&buffer);
    Some(StaticTextGeometry { buffer, text, content, align: node.style.text_align.unwrap_or(TextAlign::Left) })
}

/// The bounded static owner policy is shared by measurement, painting and the
/// final layout-width metadata. No anonymous/text-child ownership is inferred.
pub(crate) fn static_text_wrap(tree: &Tree, id: u32) -> Option<Wrap> {
    let node = tree.get(id)?;
    let eligible = if node.kind == Kind::Text && matches!(node.style.white_space,
        Some(WhiteSpaceKind::Pre | WhiteSpaceKind::PreWrap | WhiteSpaceKind::PreLine)) {
        node.parent.and_then(|id| tree.get(id)).is_some_and(|parent| {
            let mut children = parent.children.iter().copied().filter(|id| tree.get(*id).is_some_and(|child|
                child.kind != Kind::Comment && !(child.kind == Kind::Text && child.text.is_empty())));
            parent.text.is_empty()
                && parent.style.display.unwrap_or_else(|| super::layout::default_display(&parent.tag)) == DisplayKind::Block
                && children.next() == Some(id) && children.next().is_none()
        })
    } else {
        node.kind == Kind::Element && node.style.display == Some(DisplayKind::Block)
            && !matches!(node.tag.as_str(), "input" | "textarea" | "select")
            && !node.children.iter().any(|id| tree.get(*id).is_some_and(|child| child.kind != Kind::Comment))
    };
    if !eligible { return None; }
    match node.style.white_space {
        None | Some(WhiteSpaceKind::Normal | WhiteSpaceKind::PreWrap | WhiteSpaceKind::PreLine) => {
            Some(if node.style.overflow_wrap_anywhere == Some(true) { Wrap::WordOrGlyph } else { Wrap::Word })
        }
        Some(WhiteSpaceKind::NoWrap | WhiteSpaceKind::Pre) => Some(Wrap::None),
    }
}

/// Prepare directly owned, explicitly block-displayed static text and the sole
/// preserved-whitespace text child of a block. Anonymous flex/grid text, mixed
/// child line boxes and form controls retain their separate ownership contracts.
/// Measure and paint call this same helper; intrinsic measurement never ellipsizes.
pub(crate) fn static_text_buffer(
    tree: &Tree, id: u32, font: &mut FontSystem, width: Option<f32>,
) -> Option<Buffer> {
    let wrap = static_text_wrap(tree, id)?;
    let node = tree.get(id)?;
    // CSS collapsible whitespace is NOT Unicode is_whitespace/split_whitespace:
    // preserve NBSP, narrow NBSP and other Unicode spaces. At this single-owner
    // block boundary leading/trailing collapsible spaces have no line-box ink.
    let preserve = matches!(node.style.white_space, Some(WhiteSpaceKind::Pre | WhiteSpaceKind::PreWrap));
    let preserve_lines = preserve || node.style.white_space == Some(WhiteSpaceKind::PreLine);
    let mut chars = node.text.chars().peekable();
    let mut text = String::with_capacity(node.text.len());
    let mut space = false;
    while let Some(ch) = chars.next() {
        let ch = if ch == '\r' {
            if chars.peek() == Some(&'\n') { chars.next(); }
            '\n'
        } else if ch == '\u{c}' { '\n' } else { ch };
        if preserve {
            text.push(ch);
        } else if ch == '\n' && preserve_lines {
            text.push('\n');
            space = false;
        } else if matches!(ch, ' ' | '\t' | '\n') {
            space = !text.is_empty() && !text.ends_with('\n');
        } else {
            if space { text.push(' '); }
            text.push(ch);
            space = false;
        }
    }
    let size = node.style.font_size.unwrap_or(13.0).max(1.0);
    let mut buffer = Buffer::new(font, Metrics::new(size, tree.text_line_height(id)));
    buffer.set_wrap(wrap);
    buffer.set_size(width, None);
    buffer.set_text(&text, &attrs_for_style(&node.style),
        Shaping::Advanced, Some(Align::Left));
    buffer.shape_until_scroll(font, false);
    Some(buffer)
}

/// A.31：`cosmic_text::Attrs` 构造（族列表取首个可用项——见 `render::scene::attrs_for`）。
/// `pub(crate)`：布局测量必须与绘制同源（`vline::layout` 的 measure 闭包）。
pub(crate) fn attrs_for_style(style: &crate::vline::style::Style) -> Attrs<'_> {
    let attrs = attrs_of(style.bold, style.font_family.as_deref().unwrap_or(&[]));
    let size = style.font_size.unwrap_or(13.0).max(1.0);
    match style.letter_spacing {
        Some(spacing) if spacing != 0.0 => attrs.letter_spacing(spacing / size),
        _ => attrs,
    }
}

pub(crate) fn attrs_of(bold: bool, family: &[String]) -> Attrs<'_> {
    let mut a = Attrs::new().weight(if bold { Weight::BOLD } else { Weight::NORMAL });
    if let Some(first) = family.first() {
        a = a.family(family_of(first));
    }
    a
}

/// CSS 族名 → `cosmic_text::Family`（与 `render::scene::family_of` 同判据）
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

/// 文本像素宽度（居中/右对齐用）——MVP 直接 shape 一次（场景行少，成本可忽略）
pub fn measure_text_width(
    font: &mut FontSystem,
    text: &str,
    font_size: f32,
    bold: bool,
) -> f32 {
    measure_text_width_family(font, text, font_size, bold, &[])
}

/// A.31：带字体族的测宽（居中/右对齐必须与实际绘制同族，否则文字偏移）
pub fn measure_text_width_family(
    font: &mut FontSystem,
    text: &str,
    font_size: f32,
    bold: bool,
    family: &[String],
) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let mut buf = Buffer::new(font, Metrics::new(font_size, font_size * 1.4));
    buf.set_size(Some(1.0e6), Some(font_size * 1.4));
    buf.set_text(
        text,
        &attrs_of(bold, family),
        Shaping::Advanced,
        None,
    );
    buf.shape_until_scroll(font, false);
    buf.layout_runs()
        .map(|run| run.line_w)
        .fold(0.0_f32, |a, b| a.max(b))
}

/// 供 Scene::set_lines 消费的借用行（调用方生命周期内有效）
pub fn to_line_spec<'a>(d: &'a TextDraw) -> crate::render::LineSpec<'a> {
    crate::render::LineSpec {
        text: &d.text,
        origin: d.origin,
        color: d.color,
        spans: &[],
        font_size: d.font_size,
        line_height: d.line_height,
        weight: if d.bold { Weight::BOLD } else { Weight::NORMAL },
        family: &d.family,
        shaped: d.shaped.as_ref(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vline::layout::VLayout;
    use crate::vline::tree::{parse_ops, Tree};

    fn demo_tree() -> Tree {
        // ROOT(800×600) → panel 居中 400×200 padding 20 → label(text=hi, color, 24px, center) + button(text=+1, bg)
        let raw = [
            "c\x1f1\x1fROOT",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1fpanel",
            "y\x1f2\x1fwidth\x1f400px",
            "y\x1f2\x1fheight\x1f200px",
            "y\x1f2\x1fbackground\x1f#101628",
            "y\x1f2\x1fjustifyContent\x1fcenter",
            "y\x1f2\x1falignItems\x1fcenter",
            "y\x1f2\x1fcolumnGap\x1f0px",
            "i\x1f3\x1f2\x1f-",
            "c\x1f3\x1flabel",
            "s\x1f3\x1f计数 0 ×2 = 0",
            "y\x1f3\x1fcolor\x1f#e8eaf2",
            "y\x1f3\x1ffontSize\x1f24px",
            "i\x1f4\x1f2\x1f-",
            "c\x1f4\x1fbutton",
            "s\x1f4\x1f+1",
            "p\x1f4\x1fonClick\x1f-",
            "y\x1f4\x1fwidth\x1f120px",
            "y\x1f4\x1fheight\x1f48px",
            "y\x1f4\x1fbackground\x1f#3b82f6",
            "y\x1f4\x1fcolor\x1f#ffffff",
            "y\x1f4\x1ffontSize\x1f18px",
            "y\x1f4\x1ftextAlign\x1fcenter",
        ]
        .join("\x1e");
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&raw));
        tree
    }

    /// 热修 §3 的真机故障面：菜单面板挂在 `.menubar` 带内（naive 化后是 follower
    /// 容器上的行内 `z-index:2000`，这里等价成一个正 z 子树），而标签栏/编辑器带
    /// **后声明且不透明** → 兄弟级排序救不了跨子树遮挡，整张菜单被盖掉。
    /// 规则 = 正 z-index 子树摘出父级、全帧画完再按 (z, 声明序) 压顶。
    fn stacking_tree() -> Tree {
        let raw = [
            "c\x1f1\x1fROOT",
            "y\x1f1\x1fwidth\x1f400px",
            "y\x1f1\x1fheight\x1f300px",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1fmenubar",
            "y\x1f2\x1fwidth\x1f400px",
            "y\x1f2\x1fheight\x1f50px",
            "i\x1f3\x1f2\x1f-",
            "c\x1f3\x1fdropdown",
            "y\x1f3\x1fposition\x1fabsolute",
            "y\x1f3\x1ftop\x1f40px",
            "y\x1f3\x1fleft\x1f20px",
            "y\x1f3\x1fwidth\x1f120px",
            "y\x1f3\x1fheight\x1f100px",
            "y\x1f3\x1fz-index\x1f60",
            "y\x1f3\x1fbackground\x1f#ff0000",
            "i\x1f4\x1f1\x1f-",
            "c\x1f4\x1ftabbar",
            "y\x1f4\x1fposition\x1fabsolute",
            "y\x1f4\x1ftop\x1f0px",
            "y\x1f4\x1fleft\x1f0px",
            "y\x1f4\x1fwidth\x1f400px",
            "y\x1f4\x1fheight\x1f300px",
            "y\x1f4\x1fbackground\x1f#00ff00",
        ]
        .join("\x1e");
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&raw));
        tree
    }

    fn quad_order_of(p: &Painted, color: [f32; 4]) -> Option<usize> {
        let qi = p.quads.iter().position(|q| q.color == color)?;
        p.order
            .iter()
            .position(|op| matches!(op, PaintOp::Quad(i) if *i as usize == qi))
    }

    #[test]
    fn positive_z_subtree_is_hoisted_above_later_opaque_bands() {
        let tree = stacking_tree();
        let layout = VLayout::build(&tree, 400.0, 300.0).expect("layout");
        let mut font = FontSystem::new();
        let p = paint(&tree, &layout, &mut font);
        let red = crate::vline::style::parse_color("#ff0000").unwrap();
        let green = crate::vline::style::parse_color("#00ff00").unwrap();
        let dd_at = quad_order_of(&p, red).expect("下拉底色在绘制序里");
        let band_at = quad_order_of(&p, green).expect("后带底色在绘制序里");
        assert!(
            dd_at > band_at,
            "正 z 的浮层必须压在全帧最后（dd #{dd_at} > band #{band_at}），否则真机就是「菜单看不见」"
        );
        assert!(
            dd_at >= p.raised_from,
            "提升层下标登记错误：{dd_at} 应 ≥ raised_from {}",
            p.raised_from
        );
    }

    /// 2026-11-03 真机根因锁（「打开会议模式再点菜单，菜单被遮住」）：
    /// 真实结构里会议层与其首页**都带 z-index:30**（`.meeting-mode` / `.meeting-home`），
    /// 菜单壳是另一棵子树里的 z-index:2024。
    ///
    /// 旧实现按「排空式批次」绘制：第一轮画 [meeting-mode(30), 菜单壳(2024)]，
    /// 而 walk(meeting-mode) 时又把子节点 meeting-home(30) 摘进**第二轮**批次
    /// ⇒ 它在菜单之后才画，把菜单整片盖掉（像素实证：面板 rect 有几何、有文本项，
    /// 画面上却只剩会议首页）。
    ///
    /// 正确口径（CSS stacking context）：已进入提升层的子树，其后代的 z-index
    /// 只在**本子树内部**排序，不逃逸到全局层级。
    ///
    /// 公共微型树：`nav > follower-container(z=2024) > panel(#ff0000)` 作为「外层浮层」，
    /// `editor > SCENE 容器 > 内部节点(z=5000, #0000ff)` 作为「被容纳的高 z」。
    /// 若内部 z 逃逸，它会画在外层浮层之后（错）；被容纳时外层浮层后画（对）。
    fn escape_scene(container_style: &[&str]) -> Tree {
        // 顺序必须是 **create → insert → 样式**（真实 JS op 流同序）。
        // 反序（insert 在 create 之前）时 `Op::Create` 重建节点会清掉 parent，
        // 而 `frame_path_state`（裁剪/透明度沿祖先累积）依赖 parent 链。
        let mut raw: Vec<String> = vec![
            "c\x1f1\x1fROOT".into(),
            "y\x1f1\x1fwidth\x1f400px".into(),
            "y\x1f1\x1fheight\x1f300px".into(),
            // 外层浮层（z=2024，先声明 → 文档序靠前）
            "c\x1f2\x1fdiv".into(),
            "i\x1f2\x1f1\x1f-".into(),
            "y\x1f2\x1fposition\x1fabsolute".into(),
            "y\x1f2\x1ftop\x1f0px".into(),
            "y\x1f2\x1fleft\x1f0px".into(),
            "y\x1f2\x1fwidth\x1f200px".into(),
            "y\x1f2\x1fheight\x1f200px".into(),
            "y\x1f2\x1fz-index\x1f2024".into(),
            "c\x1f3\x1fdiv".into(),
            "i\x1f3\x1f2\x1f-".into(),
            "y\x1f3\x1fposition\x1fabsolute".into(),
            "y\x1f3\x1ftop\x1f0px".into(),
            "y\x1f3\x1fleft\x1f0px".into(),
            "y\x1f3\x1fwidth\x1f200px".into(),
            "y\x1f3\x1fheight\x1f200px".into(),
            "y\x1f3\x1fbackground\x1f#ff0000".into(),
            // 场景容器（opacity / z:0 定位由入参决定）
            "c\x1f4\x1fdiv".into(),
            "i\x1f4\x1f1\x1f-".into(),
            "y\x1f4\x1fposition\x1fabsolute".into(),
            "y\x1f4\x1ftop\x1f50px".into(),
            "y\x1f4\x1fleft\x1f50px".into(),
            "y\x1f4\x1fwidth\x1f300px".into(),
            "y\x1f4\x1fheight\x1f250px".into(),
            "y\x1f4\x1fbackground\x1f#00ff00".into(),
        ];
        for s in container_style {
            raw.push(format!("y\x1f4\x1f{s}"));
        }
        // 容器内部的「高 z」节点（z=5000 远大于外层浮层的 2024）
        raw.extend([
            "c\x1f5\x1fdiv".to_string(),
            "i\x1f5\x1f4\x1f-".to_string(),
            "y\x1f5\x1fposition\x1fabsolute".to_string(),
            "y\x1f5\x1ftop\x1f0px".to_string(),
            "y\x1f5\x1fleft\x1f0px".to_string(),
            "y\x1f5\x1fwidth\x1f300px".to_string(),
            "y\x1f5\x1fheight\x1f250px".to_string(),
            "y\x1f5\x1fz-index\x1f5000".to_string(),
            "y\x1f5\x1fbackground\x1f#0000ff".to_string(),
        ]);
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&raw.join("\x1e")));
        tree
    }

    /// 断言：外层浮层（z2024）必须画在容器及其内部高 z 节点之上（内部 z 被容纳），
    /// 且落点命中必须与外层浮层一致（绘制与命中同源）。
    ///
    /// 按 **rect** 定位两个色块，不按颜色精确匹配：`opacity` 场景下 alpha 会被乘掉，
    /// 颜色不再等于字面量（按颜色找会把「还在画」误判成「没画」）。
    fn assert_contained(tree: Tree, what: &str) {
        let layout = VLayout::build(&tree, 400.0, 300.0).expect("layout");
        let mut font = FontSystem::new();
        let p = paint(&tree, &layout, &mut font);
        let at_rect = |x: f32, y: f32, w: f32, h: f32| -> Option<usize> {
            let qi = p.quads.iter().position(|q| {
                (q.rect[0] - x).abs() < 1.0
                    && (q.rect[1] - y).abs() < 1.0
                    && (q.rect[2] - w).abs() < 1.0
                    && (q.rect[3] - h).abs() < 1.0
            })?;
            p.order
                .iter()
                .position(|op| matches!(op, PaintOp::Quad(i) if *i == qi))
        };
        let outer_at = at_rect(0.0, 0.0, 200.0, 200.0).expect("外层浮层底色的绘制序");
        let inner_at = at_rect(50.0, 50.0, 300.0, 250.0).expect("内部高 z 底色的绘制序");
        assert!(
            outer_at > inner_at,
            "{what}：内部的 z=5000 逃逸出了容器（inner #{inner_at} ≥ outer #{outer_at}）——它会盖住外部的浮层"
        );
        // 命中同源：两色块重叠区（容器内）应命中外层浮层所在的子树根 #2
        let hit = layout.hit_test_deep(&tree, 80.0, 80.0).expect("重叠区有命中");
        let hit_node = tree.get(hit).unwrap();
        let mut chain_dbg = Vec::new();
        {
            let mut c = Some(hit);
            while let Some(id) = c {
                chain_dbg.push(id);
                c = tree.get(id).and_then(|n| n.parent);
            }
        }
        let inside_outer = chain_dbg.contains(&2);
        assert!(
            inside_outer,
            "{what}：命中 (#{hit} <{}>) 不在外层浮层子树内（链 {chain_dbg:?}）——绘制与命中不同源",
            hit_node.tag
        );
    }

    /// 未定位元素的 z-index 在 CSS 里不生效（不算上下文）——除非它自己是 flex/grid 项；
    /// 我们的实现取保守口径：z != 0 仍提升（历史行为），但 **z:0 + 定位**必须建上下文。
    #[test]
    fn z_zero_positioned_creates_context_and_contains_children() {
        assert_contained(escape_scene(&["z-index\x1f0"]), "z-index:0 + position:absolute");
    }

    /// `opacity < 1` 在 CSS 里创建层叠上下文（即使没有任何 z-index）。
    #[test]
    fn opacity_creates_context_and_contains_children() {
        assert_contained(escape_scene(&["opacity\x1f0.5"]), "opacity:0.5");
    }

    /// `transform` 在 CSS 里创建层叠上下文。
    #[test]
    fn transform_creates_context_and_contains_children() {
        assert_contained(escape_scene(&["transform\x1ftranslateX(0px)"]), "transform");
    }

    #[test]
    fn nested_z_inside_raised_subtree_does_not_escape_to_global() {
        // 树镜像（真实节点的 z 值）：
        //   ROOT
        //   ├── nav（无 z）
        //   │   └── follower-container(z=2024, 壳无背景)
        //   │       └── menu-panel(#ff0000)
        //   └── editor-area（无 z）
        //       └── meeting-mode(z=30, 蓝底)
        //           └── meeting-home(z=30, 绿底)
        let raw = [
            "c\x1f1\x1fROOT",
            "y\x1f1\x1fwidth\x1f400px",
            "y\x1f1\x1fheight\x1f300px",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1fnav",
            "y\x1f2\x1fposition\x1fabsolute",
            "y\x1f2\x1ftop\x1f0px",
            "y\x1f2\x1fleft\x1f0px",
            "y\x1f2\x1fwidth\x1f400px",
            "y\x1f2\x1fheight\x1f40px",
            "i\x1f3\x1f2\x1f-",
            "c\x1f3\x1fdiv",
            "y\x1f3\x1fposition\x1fabsolute",
            "y\x1f3\x1ftop\x1f40px",
            "y\x1f3\x1fleft\x1f20px",
            "y\x1f3\x1fwidth\x1f120px",
            "y\x1f3\x1fheight\x1f100px",
            "y\x1f3\x1fz-index\x1f2024",
            "i\x1f4\x1f3\x1f-",
            "c\x1f4\x1fdiv",
            "y\x1f4\x1fposition\x1fabsolute",
            "y\x1f4\x1ftop\x1f0px",
            "y\x1f4\x1fleft\x1f0px",
            "y\x1f4\x1fwidth\x1f120px",
            "y\x1f4\x1fheight\x1f100px",
            "y\x1f4\x1fbackground\x1f#ff0000",
            "i\x1f5\x1f1\x1f-",
            "c\x1f5\x1feditor",
            "y\x1f5\x1fposition\x1fabsolute",
            "y\x1f5\x1ftop\x1f0px",
            "y\x1f5\x1fleft\x1f0px",
            "y\x1f5\x1fwidth\x1f400px",
            "y\x1f5\x1fheight\x1f300px",
            "i\x1f6\x1f5\x1f-",
            "c\x1f6\x1fdiv",
            "y\x1f6\x1fposition\x1fabsolute",
            "y\x1f6\x1ftop\x1f0px",
            "y\x1f6\x1fleft\x1f0px",
            "y\x1f6\x1fwidth\x1f400px",
            "y\x1f6\x1fheight\x1f300px",
            "y\x1f6\x1fz-index\x1f30",
            "y\x1f6\x1fbackground\x1f#0000ff",
            "i\x1f7\x1f6\x1f-",
            "c\x1f7\x1fdiv",
            "y\x1f7\x1fposition\x1fabsolute",
            "y\x1f7\x1ftop\x1f0px",
            "y\x1f7\x1fleft\x1f0px",
            "y\x1f7\x1fwidth\x1f400px",
            "y\x1f7\x1fheight\x1f300px",
            "y\x1f7\x1fz-index\x1f30",
            "y\x1f7\x1fbackground\x1f#00ff00",
        ]
        .join("\x1e");
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 400.0, 300.0).expect("layout");
        let mut font = FontSystem::new();
        let p = paint(&tree, &layout, &mut font);
        let menu = crate::vline::style::parse_color("#ff0000").unwrap();
        let home = crate::vline::style::parse_color("#00ff00").unwrap();
        let meeting = crate::vline::style::parse_color("#0000ff").unwrap();
        let menu_at = quad_order_of(&p, menu).expect("菜单底色在绘制序里");
        let home_at = quad_order_of(&p, home).expect("会议首页底色在绘制序里");
        let meeting_at = quad_order_of(&p, meeting).expect("会议层底色在绘制序里");
        assert!(
            meeting_at < home_at,
            "会议层底垫必须先于其子节点首页（#{meeting_at} < #{home_at}）"
        );
        assert!(
            menu_at > home_at,
            "菜单(z2024)必须画在会议首页(z30，父层内部的 z)之上：menu #{menu_at} ≤ home #{home_at} 就是「会议模式下菜单被遮住」"
        );
        // 命中同口径：菜单区域内的落点必须命中菜单面板，不是会议首页
        let hit = layout
            .hit_test_deep(&tree, 80.0, 80.0)
            .expect("菜单面板处有命中");
        assert_eq!(
            hit, 4,
            "落点 (80,80) 在菜单面板内，应命中菜单面板(#4)，而不是会议首页"
        );
    }

    #[test]
    fn split_raised_separates_floats_from_base() {
        // 合成侧依赖此拆分：编辑器层由宿主自绘、夹在 chrome 底带与 DOM 浮层之间
        let tree = stacking_tree();
        let layout = VLayout::build(&tree, 400.0, 300.0).expect("layout");
        let mut font = FontSystem::new();
        let (base, floats) = paint(&tree, &layout, &mut font).split_raised();
        assert_eq!(base.quads.len(), 1, "底带 = tabbar（menubar 无底色不出 quad）");
        assert_eq!(floats.quads.len(), 1, "浮层 = 下拉一层");
        assert_eq!(floats.raised_from, 0, "浮层自身不再有提升层");
        assert_eq!(base.raised_from, base.order.len(), "底带无残余提升层");
        assert_eq!(
            floats.quads[0].color,
            crate::vline::style::parse_color("#ff0000").unwrap()
        );
    }

    /// 层叠上下文的判定（取代旧的 `stacks_above`「z>0 才提升」口径）。
    #[test]
    fn stacking_context_predicate_matrix() {
        let tree = stacking_tree();
        // z-index:60 + position:absolute → 建上下文
        assert!(
            creates_stacking_context(tree.get(3).unwrap()),
            "z-index:60 建上下文"
        );
        // 无 z-index、无定位 → 不建
        assert!(
            !creates_stacking_context(tree.get(2).unwrap()),
            "无 z-index 无定位 → 不建上下文"
        );
        let mut n = tree.get(4).unwrap().clone();
        // z:0 + 定位 → 建（这是旧实现漏掉的关键一格：子节点曾从这里逃逸）
        n.style.z_index = Some(0);
        n.style.position = Some(crate::vline::style::PositionKind::Absolute);
        assert!(
            creates_stacking_context(&n),
            "z-index:0 + 定位必须建上下文（CSS 语义，逃逸缺陷的入口）"
        );
        // z:0 但未定位 → 不建（CSS：z-index 只作用于已定位元素/flex 项）
        n.style.position = None;
        assert!(!creates_stacking_context(&n), "z-index:0 且未定位 → 不建");
        // 负 z + 定位 → 建（负 z 也在自己的上下文里排序）
        n.style.z_index = Some(-1);
        n.style.position = Some(crate::vline::style::PositionKind::Absolute);
        assert!(creates_stacking_context(&n), "z-index:-1 + 定位 → 建上下文");
        // opacity < 1 → 建
        let mut o = tree.get(2).unwrap().clone();
        o.style.opacity = Some(0.99);
        assert!(creates_stacking_context(&o), "opacity<1 建上下文");
        o.style.opacity = Some(1.0);
        assert!(!creates_stacking_context(&o), "opacity:1 不建");
        // transform → 建
        let mut t = tree.get(2).unwrap().clone();
        t.style.apply("transform", "translate(0,0)");
        assert!(creates_stacking_context(&t), "transform 建上下文");
    }

    #[test]
    fn paint_produces_quads_and_texts() {
        let tree = demo_tree();
        let layout = VLayout::build(&tree, 800.0, 600.0).expect("layout");
        let mut font = FontSystem::new();
        let p = paint(&tree, &layout, &mut font);

        // 2 个背景（panel + button）
        assert_eq!(p.quads.len(), 2, "panel 与 button 各一背景");
        // 2 段文本（label + button 文本）
        assert_eq!(p.texts.len(), 2);

        // panel 背景色
        assert_eq!(p.quads[0].color, crate::vline::style::parse_color("#101628").unwrap());
        // label 文本颜色与字号
        let label = &p.texts[0];
        assert_eq!(label.text, "计数 0 ×2 = 0");
        assert_eq!(label.color, crate::vline::style::parse_color("#e8eaf2").unwrap());
        assert_eq!(label.font_size, 24.0);
        // button 文本居中 → origin.x 应 > 内容区左（宽度测量 > 0）
        let btn = &p.texts[1];
        assert_eq!(btn.text, "+1");
        let btn_rect = layout.rects.get(&4).unwrap();
        let content_left = btn_rect.x + tree.get(4).unwrap().style.padding.left;
        assert!(
            btn.origin[0] > content_left,
            "textAlign:center 时文本起点应在内容区左缘右侧（{} > {}）",
            btn.origin[0],
            content_left
        );
        // 垂直居中：origin.y 应在内容区中部附近
        let content_h = btn_rect.h;
        let mid_y = btn_rect.y + (content_h - btn.font_size * 1.4) / 2.0;
        assert!((btn.origin[1] - mid_y).abs() < 0.01);
    }

    /// M3.3：input 的值/占位符/焦点 caret 全部由 paint 层产出。
    /// 旧实现只画 node.text，input 的 value 与 placeholder 从未上屏。
    #[test]
    fn input_paints_value_placeholder_and_focused_caret() {
        let raw = [
            "c\x1f1\x1fROOT",
            "y\x1f1\x1fwidth\x1f400px",
            "y\x1f1\x1fheight\x1f120px",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1finput",
            "p\x1f2\x1f__inputValue\x1fabc",
            "p\x1f2\x1fplaceholder\x1f搜索词",
            "y\x1f2\x1fwidth\x1f300px",
            "y\x1f2\x1fheight\x1f40px",
            "y\x1f2\x1fpadding\x1f0px 8px",
            "y\x1f2\x1ffontSize\x1f16px",
            "y\x1f2\x1fcolor\x1f#202020",
        ]
        .join("\x1e");
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 400.0, 120.0).expect("layout");
        let mut font = FontSystem::new();

        // 未聚焦：画 `__inputValue`
        let p = paint(&tree, &layout, &mut font);
        assert_eq!(p.texts.len(), 1);
        assert_eq!(p.texts[0].text, "abc");

        // 聚焦空值：画 placeholder，且 caret 存在（宽度 2）
        let caret = FormPaint { id: 2, text: "", caret: 0, preedit: "", caret_on: true };
        let p = paint_with_form(&tree, &layout, &mut font, Some(&caret));
        assert_eq!(p.texts.len(), 1);
        assert_eq!(p.texts[0].text, "搜索词");
        let caret_quad = p
            .quads
            .iter()
            .find(|q| q.rect[2] == 2.0)
            .expect("focused input must paint caret");
        assert!(caret_quad.rect[3] > 0.0);
        assert!(
            (caret_quad.color[3] - 1.0).abs() < 0.01,
            "caret 必须不透明可见"
        );

        // 输入后：画编辑态文本，caret 随 caret 偏移右移
        let typed = FormPaint { id: 2, text: "abc中", caret: "abc中".len(), preedit: "", caret_on: true };
        let p = paint_with_form(&tree, &layout, &mut font, Some(&typed));
        assert_eq!(p.texts[0].text, "abc中");
        let q = p.quads.iter().find(|q| q.rect[2] == 2.0).unwrap();
        let content_x = layout.rects.get(&2).unwrap().x + tree.get(2).unwrap().style.padding.left;
        assert!(q.rect[0] > content_x + 10.0, "caret 应落在已输入文本之后");

        // caret_on=false（闪烁暗相）不画 caret
        let off = FormPaint { id: 2, text: "abc中", caret: 4, preedit: "", caret_on: false };
        let p = paint_with_form(&tree, &layout, &mut font, Some(&off));
        assert!(p.quads.iter().all(|q| q.rect[2] != 2.0));

        // IME 组合期（text 空、preedit 非空）：占位符必须让位，只画组合段
        let composing = FormPaint { id: 2, text: "", caret: 0, preedit: "zhang", caret_on: true };
        let p = paint_with_form(&tree, &layout, &mut font, Some(&composing));
        assert!(
            p.texts.iter().all(|t| t.text != "搜索词"),
            "组合期不得再画 placeholder：{:?}",
            p.texts.iter().map(|t| &t.text).collect::<Vec<_>>()
        );
        assert_eq!(p.texts.len(), 1);
        assert_eq!(p.texts[0].text, "zhang");
    }

    /// `::placeholder` 的样式表声明通道：组件库用 `color: #0000` 隐藏原生占位符、
    /// 由自己的 placeholder 元素接管显示（naive Input 即此形态）。声明优先于
    /// 「0.62 降透明」的缺省策略；声明只影响占位符面，不影响值文本。
    #[test]
    fn placeholder_color_declaration_overrides_the_default_fade() {
        let build = |declared: Option<&str>| {
            let mut raw = vec![
                "c\x1f1\x1fROOT".to_string(),
                "y\x1f1\x1fwidth\x1f400px".to_string(),
                "y\x1f1\x1fheight\x1f80px".to_string(),
                "i\x1f2\x1f1\x1f-".to_string(),
                "c\x1f2\x1finput".to_string(),
                "p\x1f2\x1fplaceholder\x1f搜索词".to_string(),
                "y\x1f2\x1fwidth\x1f300px".to_string(),
                "y\x1f2\x1fheight\x1f40px".to_string(),
                "y\x1f2\x1fpadding\x1f0px 8px".to_string(),
                "y\x1f2\x1ffontSize\x1f16px".to_string(),
                "y\x1f2\x1fcolor\x1f#202020".to_string(),
            ];
            if let Some(value) = declared {
                raw.push(format!("y\x1f2\x1f__placeholder-color\x1f{value}"));
            }
            let mut tree = Tree::product();
            tree.replay(&parse_ops(&raw.join("\x1e")));
            tree
        };
        let focused = FormPaint { id: 2, text: "", caret: 0, preedit: "", caret_on: false };
        let mut font = FontSystem::new();

        // 上游形态：声明透明 ⇒ 原生占位符一个字形都不画。
        let tree = build(Some("#0000"));
        let layout = VLayout::build(&tree, 400.0, 80.0).expect("layout");
        let p = paint_with_form(&tree, &layout, &mut font, Some(&focused));
        assert!(p.texts.is_empty(), "declared transparent placeholder must paint no glyphs: {:?}",
            p.texts.iter().map(|t| &t.text).collect::<Vec<_>>());

        // 声明其它颜色 ⇒ 占位符按声明色原样画（不再叠 0.62）。
        let tree = build(Some("#ff0000"));
        let layout = VLayout::build(&tree, 400.0, 80.0).expect("layout");
        let p = paint_with_form(&tree, &layout, &mut font, Some(&focused));
        assert_eq!(p.texts.len(), 1);
        assert_eq!(p.texts[0].text, "搜索词");
        assert!(p.texts[0].color.iter().take(3).zip([1.0f32, 0.0, 0.0]).all(|(a, b)| (a - b).abs() < 0.01),
            "declared placeholder color must win: {:?}", p.texts[0].color);

        // 无声明 ⇒ 缺省 0.62 降透明不变（既有合同）。
        let tree = build(None);
        let layout = VLayout::build(&tree, 400.0, 80.0).expect("layout");
        let p = paint_with_form(&tree, &layout, &mut font, Some(&focused));
        assert_eq!(p.texts.len(), 1);
        assert!((p.texts[0].color[3] - 0.62).abs() < 0.01, "default placeholder fade: {:?}", p.texts[0].color);

        // 声明只影响占位符：值文本仍用前景色。
        let tree = build(Some("#0000"));
        let layout = VLayout::build(&tree, 400.0, 80.0).expect("layout");
        let typed = FormPaint { id: 2, text: "abc", caret: 3, preedit: "", caret_on: false };
        let p = paint_with_form(&tree, &layout, &mut font, Some(&typed));
        assert_eq!(p.texts.len(), 1);
        assert_eq!(p.texts[0].text, "abc");
        assert!(p.texts[0].color[3] > 0.9, "value text keeps the author color: {:?}", p.texts[0].color);
    }

    /// range 是原生数值控件：轨道 + 已播放段 + 滑块，位置随 `__inputValue`
    /// 相对 min/max 变化。锁两点：不再走文本输入框绘制（否则播放条显示成一行字），
    /// 且进度 0/50/100% 的滑块 x 单调右移。
    #[test]
    fn range_paints_track_progress_and_movable_thumb() {
        let build = |value: &str| {
            let raw = [
                "c1ROOT",
                "y1width400px",
                "y1height40px",
                "i21-",
                "c2input",
                "p2typerange",
                "p2min0",
                "p2max100",
                format!("p2__inputValue{value}").as_str(),
                "y2width300px",
                "y2height24px",
            ]
            .join("");
            let mut tree = Tree::product();
            tree.replay(&parse_ops(&raw));
            let layout = VLayout::build(&tree, 400.0, 40.0).expect("layout");
            let mut font = FontSystem::new();
            paint(&tree, &layout, &mut font)
        };
        let at0 = build("0");
        // 没有文本：range 不是输入框
        assert!(at0.texts.is_empty(), "range 不应绘制文本值");
        // 至少 3 个 quad：轨道 + 进度 + 滑块
        assert!(at0.quads.len() >= 3, "轨道/进度/滑块三件套: {}", at0.quads.len());
        let thumb_x = |p: &Painted| {
            // 滑块是正方形（等比），轨道是扁条
            p.quads
                .iter()
                .filter(|q| q.rect[3] >= 4.0 && (q.rect[2] - q.rect[3]).abs() < 0.01)
                .map(|q| q.rect[0])
                .fold(f32::MIN, f32::max)
        };
        let x0 = thumb_x(&at0);
        let x50 = thumb_x(&build("50"));
        let x100 = thumb_x(&build("100"));
        assert!(x0 < x50, "滑块随值右移：0%={x0} 50%={x50}");
        assert!(x50 < x100, "滑块随值右移：50%={x50} 100%={x100}");
    }

    #[test]
    fn text_center_alignment_uses_measurement() {
        let mut font = FontSystem::new();
        let w = measure_text_width(&mut font, "测试 abc", 24.0, false);
        assert!(w > 10.0, "中文+西文混排宽度应显著 > 0：{w}");
        let w2 = measure_text_width(&mut font, "测试 abc", 24.0, true);
        assert!(w2 >= w, "加粗宽度不应小于常规：{w2} vs {w}");
        assert_eq!(measure_text_width(&mut font, "", 24.0, false), 0.0);
    }

    fn css_text_fixture(tag: &str, declarations: &str) -> Tree {
        let mut raw = format!("c\x1f1\x1fROOT\x1ec\x1f2\x1f{tag}\x1ei\x1f2\x1f1\x1f-");
        if tag == "input" {
            raw.push_str("\x1ep\x1f2\x1f__inputValue\x1fCenter");
        } else {
            raw.push_str("\x1es\x1f2\x1fCenter");
        }
        for declaration in declarations.split(';') {
            if let Some((key, value)) = declaration.split_once(':') {
                raw.push_str(&format!("\x1ey\x1f2\x1f{}\x1f{}", key.trim(), value.trim()));
            }
        }
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&raw));
        tree.resolve_native_styles(crate::vline::sheet::ThemeKind::Light, 400.0, 300.0);
        tree
    }

    #[test]
    fn css_block_text_starts_at_content_top_not_vertical_center() {
        let tree = css_text_fixture("div", "display:block;width:200px;height:100px;box-sizing:border-box;padding:10px;border:2px solid #000;font-size:14px;line-height:20px");
        let mut font = FontSystem::new();
        let layout = VLayout::build_with_font(&tree, 400.0, 300.0, Some(&mut font)).unwrap();
        let painted = paint(&tree, &layout, &mut font);
        let text = painted.texts.iter().find(|text| text.text == "Center").unwrap();
        assert_eq!(text.origin, [12.0, 12.0], "ordinary block line box starts after top border+padding, not centered in the fixed height");
    }

    #[test]
    fn css_text_center_uses_asymmetric_content_box() {
        let tree = css_text_fixture("div", "display:block;width:200px;height:60px;box-sizing:border-box;padding:7px 13px 11px 19px;border:2px solid #000;font-size:14px;line-height:20px;text-align:center");
        let mut font = FontSystem::new();
        let layout = VLayout::build_with_font(&tree, 400.0, 300.0, Some(&mut font)).unwrap();
        let painted = paint(&tree, &layout, &mut font);
        let text = painted.texts.iter().find(|text| text.text == "Center").unwrap();
        let width = measure_text_width_family(&mut font, "Center", text.font_size, text.bold, &text.family);
        let expected_x = 21.0 + (164.0 - width) / 2.0;
        assert!((text.origin[0] - expected_x).abs() < 0.01, "actual={:?} expected_x={expected_x} content=[21,9,164,38]", text.origin);
        assert_eq!(text.origin[1], 9.0, "text-align:center changes inline alignment, not block-axis flow");
    }

    #[test]
    fn css_flex_anonymous_text_obeys_main_and_cross_alignment() {
        for direction in ["row", "column"] {
            for align in ["center", "flex-end"] {
                let tree = css_text_fixture("div", &format!("display:flex;flex-direction:{direction};justify-content:{align};align-items:{align};width:200px;height:60px;box-sizing:border-box;padding:7px 13px 11px 19px;border:2px solid #000;font-size:14px;line-height:20px"));
                let mut font = FontSystem::new();
                let layout = VLayout::build_with_font(&tree, 400.0, 300.0, Some(&mut font)).unwrap();
                let painted = paint(&tree, &layout, &mut font);
                let text = painted.texts.iter().find(|text| text.text == "Center").unwrap();
                let width = measure_text_width_family(&mut font, "Center", text.font_size, text.bold, &text.family);
                let factor = if align == "center" { 0.5 } else { 1.0 };
                let expected = [21.0 + (164.0 - width) * factor, 9.0 + 18.0 * factor];
                assert!((text.origin[0] - expected[0]).abs() < 0.01 && (text.origin[1] - expected[1]).abs() < 0.01,
                    "anonymous flex text direction={direction} align={align} actual={:?} expected={expected:?}", text.origin);
            }
        }
    }

    #[test]
    fn css_grid_anonymous_text_obeys_place_items() {
        let tree = css_text_fixture("div", "display:grid;place-items:center;width:200px;height:60px;box-sizing:border-box;padding:7px 13px 11px 19px;border:2px solid #000;font-size:14px;line-height:20px");
        let mut font = FontSystem::new();
        let layout = VLayout::build_with_font(&tree, 400.0, 300.0, Some(&mut font)).unwrap();
        let painted = paint(&tree, &layout, &mut font);
        let text = painted.texts.iter().find(|text| text.text == "Center").unwrap();
        let width = measure_text_width_family(&mut font, "Center", text.font_size, text.bold, &text.family);
        let expected = [21.0 + (164.0 - width) / 2.0, 18.0];
        assert!((text.origin[0] - expected[0]).abs() < 0.01 && (text.origin[1] - expected[1]).abs() < 0.01,
            "anonymous grid text actual={:?} expected={expected:?}", text.origin);
    }

    #[test]
    fn css_anonymous_text_reserves_space_next_to_element_children() {
        let mut tree = css_text_fixture("div", "display:flex;justify-content:center;align-items:center;gap:12px;width:200px;height:60px;font-size:14px;line-height:20px");
        tree.replay(&parse_ops("c\x1f3\x1fspan\x1ey\x1f3\x1fwidth\x1f30px\x1ey\x1f3\x1fheight\x1f20px\x1ei\x1f3\x1f2\x1f-"));
        tree.resolve_native_styles(crate::vline::sheet::ThemeKind::Light, 400.0, 300.0);
        let mut font = FontSystem::new();
        let layout = VLayout::build_with_font(&tree, 400.0, 300.0, Some(&mut font)).unwrap();
        let painted = paint(&tree, &layout, &mut font);
        let text = painted.texts.iter().find(|text| text.text == "Center").unwrap();
        let width = measure_text_width_family(&mut font, "Center", text.font_size, text.bold, &text.family);
        let sibling = layout.rects[&3];
        let expected = (200.0 - width - 12.0 - 30.0) / 2.0;
        assert!((text.origin[0] - expected).abs() <= 1.0 && (sibling.x - text.origin[0] - width - 12.0).abs() <= 1.0,
            "anonymous text must be a real layout item: text={:?} width={width} sibling={sibling:?} expected_x={expected}", text.origin);
    }

    #[test]
    fn css_anonymous_text_scrolls_with_its_container_content() {
        let mut tree = css_text_fixture("div", "display:flex;align-items:center;width:200px;height:60px;font-size:14px;line-height:20px");
        tree.replay(&parse_ops("c\x1f4\x1fdiv\x1ey\x1f4\x1fdisplay\x1fblock\x1ey\x1f4\x1fheight\x1f40px\x1ey\x1f4\x1foverflow-y\x1fauto\x1ei\x1f4\x1f1\x1f-\x1ei\x1f2\x1f4\x1f-"));
        tree.resolve_native_styles(crate::vline::sheet::ThemeKind::Light, 400.0, 300.0);
        let mut font = FontSystem::new();
        let mut layout = VLayout::build_with_font(&tree, 400.0, 300.0, Some(&mut font)).unwrap();
        let before = paint(&tree, &layout, &mut font).texts.into_iter().find(|text| text.text == "Center").unwrap();
        let mut offsets = std::collections::HashMap::from([(4, 10.0)]);
        layout.apply_scroll(&tree, &mut offsets);
        let after = paint(&tree, &layout, &mut font).texts.into_iter().find(|text| text.text == "Center").unwrap();
        assert_eq!(offsets[&4], 10.0, "fixture must really scroll");
        assert_eq!(after.origin[1], before.origin[1] - 10.0, "anonymous text and DOM boxes must consume the same scroll offset");
    }

    #[test]
    fn batch30_unitless_line_height_uses_each_descendants_font_size() {
        let mut font = FontSystem::new();
        for dpi in [1.0, 1.5, 2.0] {
            let mut tree = css_text_fixture("div", "display:block;width:200px;font-size:14px;line-height:1.6");
            tree.replay(&parse_ops("s\x1f2\x1f\x1ec\x1f3\x1fp\x1es\x1f3\x1fRatio\x1ey\x1f3\x1ffont-size\x1f20px\x1ei\x1f3\x1f2\x1f-"));
            tree.resolve_native_styles_scaled(crate::vline::sheet::ThemeKind::Light, 400.0, 300.0, dpi);
            let layout = VLayout::build_with_font(&tree, 400.0 * dpi, 300.0 * dpi, Some(&mut font)).unwrap();
            let painted = paint(&tree, &layout, &mut font);
            let text = painted.texts.iter().find(|text| text.text == "Ratio").unwrap();
            assert!((tree.text_line_height(2) - 22.4 * dpi).abs() < 0.01, "parent ratio dpi={dpi}");
            assert!((text.line_height - 32.0 * dpi).abs() < 0.01,
                "unitless inherited ratio must use child font: dpi={dpi} actual={}", text.line_height);
            assert!((layout.rects[&3].h - 32.0 * dpi).abs() <= 0.5, "measurement and paint share used height");
            tree.replay(&parse_ops("y\x1f2\x1fline-height\x1f36px"));
            tree.resolve_native_styles_scaled(crate::vline::sheet::ThemeKind::Light, 400.0, 300.0, dpi);
            assert!((tree.text_line_height(3) - 36.0 * dpi).abs() < 0.01, "length overrides ratio and inherits as length");
        }
    }

    #[test]
    fn batch30_em_line_height_inherits_a_length_not_a_ratio() {
        for dpi in [1.0, 1.5, 2.0] {
            let mut tree = css_text_fixture("div", "display:block;width:200px;line-height:1.5em;font-size:20px");
            tree.replay(&parse_ops("s\x1f2\x1f\x1ec\x1f3\x1fp\x1es\x1f3\x1fLength\x1ey\x1f3\x1ffont-size\x1f10px\x1ei\x1f3\x1f2\x1f-"));
            tree.resolve_native_styles_scaled(crate::vline::sheet::ThemeKind::Light, 400.0, 300.0, dpi);
            assert!((tree.text_line_height(2) - 30.0 * dpi).abs() < 0.01, "parent em dpi={dpi}");
            assert!((tree.text_line_height(3) - 30.0 * dpi).abs() < 0.01,
                "child inherits computed 30px, not a multiple of its own 10px font: dpi={dpi}");
        }
    }

    #[test]
    fn css_text_leaf_paint_inherits_the_measured_line_height() {
        let mut tree = css_text_fixture("div", "display:block;width:200px;height:60px;line-height:34px;font-size:14px");
        tree.nodes[2].as_mut().unwrap().text.clear();
        tree.replay(&parse_ops("t\x1f3\x1fCenter\x1ei\x1f3\x1f2\x1f-"));
        tree.resolve_native_styles(crate::vline::sheet::ThemeKind::Light, 400.0, 300.0);
        let mut font = FontSystem::new();
        let layout = VLayout::build_with_font(&tree, 400.0, 300.0, Some(&mut font)).unwrap();
        let painted = paint(&tree, &layout, &mut font);
        let text = painted.texts.iter().find(|text| text.text == "Center").unwrap();
        assert_eq!(text.line_height, 34.0, "measurement and paint must inherit the same line height");
    }

    #[test]
    fn css_input_single_line_still_centers_in_content_box() {
        let tree = css_text_fixture("input", "width:200px;height:60px;box-sizing:border-box;padding:7px 13px 11px 19px;border:2px solid #000;font-size:14px;line-height:20px");
        let mut font = FontSystem::new();
        let layout = VLayout::build_with_font(&tree, 400.0, 300.0, Some(&mut font)).unwrap();
        let painted = paint(&tree, &layout, &mut font);
        let text = painted.texts.iter().find(|text| text.text == "Center").unwrap();
        assert_eq!(text.origin, [21.0, 18.0], "single-line native input retains its separate UA-style vertical centering");
    }

    #[test]
    fn css_text_uses_individual_border_edges() {
        let tree = css_text_fixture("div", "display:block;width:200px;height:60px;box-sizing:border-box;padding:7px 13px 11px 19px;border-width:4px 1px 2px 3px;border-color:#000;font-size:14px;line-height:20px");
        let mut font = FontSystem::new();
        let layout = VLayout::build_with_font(&tree, 400.0, 300.0, Some(&mut font)).unwrap();
        let painted = paint(&tree, &layout, &mut font);
        let text = painted.texts.iter().find(|text| text.text == "Center").unwrap();
        assert_eq!(text.origin, [22.0, 11.0], "content origin uses left=3/top=4, not a uniform border maximum");
    }

    #[test]
    fn paint_order_keeps_overlay_above_prior_text() {
        let mut tree = Tree::product();
        tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fspan\x1es\x1f2\x1f底层文字\x1ey\x1f2\x1fheight\x1f30px\x1ei\x1f3\x1f1\x1f-\x1ec\x1f3\x1fdiv\x1ep\x1f3\x1fclass\x1fmsgbox-overlay"));
        tree.resolve_native_styles(crate::vline::sheet::ThemeKind::Light, 360.0, 240.0);
        let layout = VLayout::build(&tree, 360.0, 240.0).unwrap();
        let painted = paint(&tree, &layout, &mut FontSystem::new());
        let label = painted.order.iter().position(|op| matches!(op, PaintOp::Text(i) if painted.texts[*i].text == "底层文字")).unwrap();
        let overlay = painted.order.iter().position(|op| matches!(op, PaintOp::Quad(i) if painted.quads[*i].color[3] == 0.36)).unwrap();
        assert!(overlay > label, "modal overlay must cover content painted earlier");
    }

    fn context_state_tree(nodes: &[(u32, u32, &str)]) -> Tree {
        let mut raw = vec![
            "c\x1f1\x1fROOT".to_string(),
            "y\x1f1\x1fwidth\x1f120px".to_string(),
            "y\x1f1\x1fheight\x1f80px".to_string(),
        ];
        for (id, parent, style) in nodes {
            raw.push(format!("c\x1f{id}\x1fdiv"));
            raw.push(format!("i\x1f{id}\x1f{parent}\x1f-"));
            raw.push(format!("p\x1f{id}\x1fonClick\x1f-"));
            for declaration in style.split(';') {
                if let Some((name, value)) = declaration.split_once(':') {
                    raw.push(format!("y\x1f{id}\x1f{}\x1f{}", name.trim(), value.trim()));
                }
            }
        }
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&raw.join("\x1e")));
        tree
    }

    #[test]
    fn context_state_nested_positive_z_hits_the_last_painted_child() {
        let tree = context_state_tree(&[
            (2, 1, "position:absolute;left:0;top:0;width:60px;height:40px;z-index:1"),
            (3, 2, "position:absolute;left:0;top:0;width:60px;height:40px;z-index:20;background:#ff0000"),
            (4, 2, "position:absolute;left:0;top:0;width:60px;height:40px;z-index:10;background:#0000ff"),
        ]);
        let layout = VLayout::build(&tree, 120.0, 80.0).unwrap();
        let painted = paint(&tree, &layout, &mut FontSystem::new());
        let high = quad_order_of(&painted, [1.0, 0.0, 0.0, 1.0]).unwrap();
        let low = quad_order_of(&painted, [0.0, 0.0, 1.0, 1.0]).unwrap();
        assert!(high > low, "high z must actually paint last: high={high} low={low}");
        assert_eq!(layout.hit_test(&tree, 20.0, 20.0), Some(3), "click must follow nested frame paint order");
        assert_eq!(layout.hit_test_deep(&tree, 20.0, 20.0), Some(3), "hover must follow nested frame paint order");
    }

    #[test]
    fn context_state_inline_frames_inherit_clip_and_pointer_events() {
        for context in ["opacity:0.5", "transform:translateX(0px)", "position:relative;z-index:0"] {
            let clipped = format!("{context};width:50px;height:30px");
            let tree = context_state_tree(&[
                (2, 1, "width:50px;height:30px;overflow:hidden"),
                (3, 2, &clipped),
                (4, 3, "position:absolute;left:40px;top:0;width:30px;height:20px;z-index:1;background:#ff0000"),
            ]);
            let layout = VLayout::build(&tree, 120.0, 80.0).unwrap();
            assert_eq!(layout.hit_test(&tree, 45.0, 10.0), Some(4), "visible child remains clickable: {context}");
            assert_eq!(layout.hit_test(&tree, 60.0, 10.0), None, "clip must cross inline frame: {context}");
            assert_ne!(layout.hit_test_deep(&tree, 60.0, 10.0), Some(4), "clipped child cannot hover: {context}");

            let transparent = format!("{context};width:50px;height:30px");
            let mut tree = context_state_tree(&[
                (2, 1, "width:50px;height:30px;pointer-events:none"),
                (3, 2, &transparent),
                (4, 3, "position:absolute;left:0;top:0;width:30px;height:20px;z-index:1"),
            ]);
            let layout = VLayout::build(&tree, 120.0, 80.0).unwrap();
            assert_eq!(layout.hit_test(&tree, 10.0, 10.0), None, "pointer transparency must cross inline frame: {context}");
            assert_ne!(layout.hit_test_deep(&tree, 10.0, 10.0), Some(4));
            tree.replay(&parse_ops("y\x1f4\x1fpointer-events\x1fauto"));
            let layout = VLayout::build(&tree, 120.0, 80.0).unwrap();
            assert_eq!(layout.hit_test(&tree, 10.0, 10.0), Some(4), "explicit auto must reopen the child: {context}");
            assert_eq!(layout.hit_test_deep(&tree, 10.0, 10.0), Some(4));
        }
    }

    #[test]
    fn context_state_positive_frames_retain_outer_clip_and_pointer_events() {
        let mut tree = context_state_tree(&[
            (2, 1, "position:absolute;left:0;top:0;width:50px;height:30px;overflow:hidden;pointer-events:none"),
            (3, 2, "position:absolute;left:0;top:0;width:50px;height:30px;z-index:1"),
            (4, 3, "position:absolute;left:40px;top:0;width:30px;height:20px;z-index:10"),
        ]);
        let layout = VLayout::build(&tree, 120.0, 80.0).unwrap();
        assert_eq!(layout.hit_test(&tree, 45.0, 10.0), None, "outer pointer-events:none must survive two raised frames");
        tree.replay(&parse_ops("y\x1f4\x1fpointer-events\x1fauto"));
        let layout = VLayout::build(&tree, 120.0, 80.0).unwrap();
        assert_eq!(layout.hit_test(&tree, 45.0, 10.0), Some(4));
        assert_eq!(layout.hit_test(&tree, 60.0, 10.0), None, "outer clipping must survive two raised frames");
        assert_ne!(layout.hit_test_deep(&tree, 60.0, 10.0), Some(4));
    }

    #[test]
    fn context_state_disabled_frame_blocks_nested_click_but_not_hover() {
        let mut tree = context_state_tree(&[
            (2, 1, "position:absolute;left:0;top:0;width:50px;height:30px;z-index:1"),
            (3, 2, "position:absolute;left:0;top:0;width:30px;height:20px;z-index:2"),
        ]);
        tree.replay(&parse_ops("p\x1f2\x1fdisabled\x1ftrue"));
        let layout = VLayout::build(&tree, 120.0, 80.0).unwrap();
        assert_eq!(layout.hit_test(&tree, 10.0, 10.0), None, "entering a child frame must preserve the disabled parent blocker");
        assert_eq!(layout.hit_test_deep(&tree, 10.0, 10.0), Some(3), "disabled does not suppress hover geometry");
    }

    #[test]
    fn context_state_nested_raised_alpha_includes_every_ancestor_once() {
        let tree = context_state_tree(&[
            (2, 1, "position:absolute;left:0;top:0;width:60px;height:40px;opacity:0.5"),
            (3, 2, "position:absolute;left:0;top:0;width:60px;height:40px;z-index:1;opacity:0.5"),
            (4, 3, "position:absolute;left:0;top:0;width:30px;height:20px;z-index:10;opacity:0.5;background:#ff0000"),
        ]);
        let layout = VLayout::build(&tree, 120.0, 80.0).unwrap();
        let painted = paint(&tree, &layout, &mut FontSystem::new());
        let red_index = painted.quads.iter().position(|q| q.color[..3] == [1.0, 0.0, 0.0]).unwrap();
        let mut alpha = vec![1.0];
        let mut seen = false;
        for op in &painted.order {
            match *op {
                PaintOp::PushOpacity(value) => alpha.push(alpha.last().unwrap() * value),
                PaintOp::PopOpacity => { alpha.pop().expect("balanced opacity group"); }
                PaintOp::Quad(i) if i == red_index => {
                    assert_eq!(alpha.len(), 4);
                    assert_eq!(painted.quads[i].color[3] * alpha.last().unwrap(), 0.125,
                        "three ancestor/node factors once via nested composition");
                    seen = true;
                }
                _ => {}
            }
        }
        assert!(seen);
        assert_eq!(alpha, vec![1.0]);
    }

    #[test]
    fn opacity_root_and_raised_groups_remain_balanced_when_split() {
        for root_opacity in [false, true] {
            let mut tree = context_state_tree(&[
                (2, 1, "position:absolute;left:0;top:0;width:60px;height:40px;opacity:0.5;background:#ff0000"),
                (3, 1, "position:absolute;left:20px;top:0;width:40px;height:30px;z-index:10;opacity:0.5;background:#0000ff"),
            ]);
            if root_opacity { tree.nodes[1].as_mut().unwrap().style.opacity = Some(0.5); }
            let layout = VLayout::build(&tree, 120.0, 80.0).unwrap();
            let painted = paint(&tree, &layout, &mut FontSystem::new());
            let (base, floats) = painted.split_raised();
            for layer in [&base, &floats] {
                let mut depth = 0;
                for op in &layer.order {
                    match op {
                        PaintOp::PushOpacity(_) => depth += 1,
                        PaintOp::PopOpacity => { assert!(depth > 0); depth -= 1; }
                        _ => {}
                    }
                }
                assert_eq!(depth, 0);
            }
            if root_opacity { assert!(floats.order.is_empty(), "root group is atomic across host composition"); }
            else { assert!(!base.order.is_empty() && !floats.order.is_empty()); }
        }
    }

    #[test]
    fn context_state_raised_background_and_shadow_obey_ancestor_gpu_clip() {
        use crate::render::{Renderer, Scene, SceneDraw};
        let tree = context_state_tree(&[
            (2, 1, "position:absolute;left:0;top:0;width:50px;height:30px;overflow:hidden"),
            (3, 2, "position:absolute;left:40px;top:0;width:30px;height:20px;z-index:1;background:#ff0000;box-shadow:0 0 0 4px #000000"),
            (4, 1, "position:absolute;left:90px;top:0;width:20px;height:20px;z-index:2;background:#0000ff"),
        ]);
        let layout = VLayout::build(&tree, 120.0, 80.0).unwrap();
        let mut font = FontSystem::new();
        let painted = paint(&tree, &layout, &mut font);
        assert!(painted.texts.is_empty() && painted.images.is_empty());
        let mut renderer = Renderer::new_offscreen(120, 80);
        let mut scene = Scene::new(&mut font);
        let mut quads = vec![QuadInstance::solid(0.0, 0.0, 120.0, 80.0, [1.0; 4])];
        quads.extend(painted.quads);
        scene.set_background(&quads);
        scene.set_shadows(&painted.shadows);
        renderer.upload(&mut scene);
        let mut order = vec![SceneDraw::Quad(0)];
        order.extend(painted.order.iter().map(|op| match *op {
            PaintOp::Quad(i) => SceneDraw::Quad(i + 1),
            PaintOp::Shadow(i) => SceneDraw::Shadow(i),
            PaintOp::Clip(clip) => SceneDraw::Clip(clip),
            PaintOp::PushTransform(matrix) => SceneDraw::PushTransform(matrix), PaintOp::PopTransform => SceneDraw::PopTransform,
            PaintOp::PushRoundedClip(clip) => SceneDraw::PushRoundedClip(clip), PaintOp::PopRoundedClip => SceneDraw::PopRoundedClip,
            _ => unreachable!("empty-box fixture must emit only decoration and clips"),
        }));
        renderer.set_draw_order(order);
        renderer.ensure_offscreen();
        renderer.draw(renderer.offscreen_view());
        renderer.poll_wait();
        let (_, _, pixels) = renderer.read_offscreen();
        let at = |x: usize, y: usize| &pixels[(y * 120 + x) * 4..(y * 120 + x) * 4 + 3];
        assert_eq!(at(45, 10), &[255, 0, 0], "visible portion of raised child must paint");
        assert_eq!(at(60, 10), &[255, 255, 255], "raised background must be clipped outside ancestor");
        assert_eq!(at(72, 10), &[255, 255, 255], "raised shadow must be clipped outside ancestor");
        assert_eq!(at(95, 10), &[0, 0, 255], "next root sibling must not inherit the previous clip");
    }

    #[test]
    fn overflow_clip_uses_padding_box_and_resets_after_subtree() {
        let mut tree = Tree::product();
        tree.replay(&parse_ops(
            "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fdiv\x1ey\x1f2\x1fwidth\x1f100px\x1ey\x1f2\x1fheight\x1f100px\x1ey\x1f2\x1fpadding\x1f4px\x1ey\x1f2\x1foverflow\x1fhidden\x1ei\x1f3\x1f2\x1f-\x1ec\x1f3\x1fdiv\x1ey\x1f3\x1fwidth\x1f20px\x1ey\x1f3\x1fheight\x1f20px\x1ey\x1f3\x1fbackground\x1f#ff0000",
        ));
        // 无边框时 padding box == border box：padding 不参与裁剪内缩
        // （外阴影/焦点环画在子元素框外，按 content box 裁会把它们剪掉）。
        let layout = VLayout::build(&tree, 200.0, 200.0).unwrap();
        let p = paint(&tree, &layout, &mut FontSystem::new());
        let clip_at = p.order.iter().position(|op| matches!(op, PaintOp::Clip(Some(_)))).expect("overflow:hidden 必须产生裁剪");
        let PaintOp::Clip(Some(c)) = p.order[clip_at] else { unreachable!() };
        assert_eq!(c, [0.0, 0.0, 100.0, 100.0], "裁剪区是 padding box（padding 不进内缩量）");
        let quad_at = p.order.iter().position(|op| matches!(op, PaintOp::Quad(_))).expect("子节点背景");
        assert!(clip_at < quad_at, "裁剪指令必须先于子内容绘制");
        assert_eq!(p.order.last(), Some(&PaintOp::Clip(None)), "子树结束必须恢复外层裁剪");
    }

    #[test]
    fn overflow_clip_is_padding_box_not_content_box() {
        // 用户报障（2026-10-27）：新建参会人姓名框的聚焦环左侧一刀切——容器
        // `.pad-body` 的 16px 左 padding 曾被当成内缩量，裁剪边正好压在输入框
        // 左缘，画在框外的 3px 光圈整段剪掉。判据 = 裁剪区只内缩边框（1px）。
        let mut tree = Tree::product();
        tree.replay(&parse_ops(
            "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fdiv\x1ey\x1f2\x1fwidth\x1f200px\x1ey\x1f2\x1fheight\x1f200px\x1ey\x1f2\x1fpadding\x1f16px\x1ey\x1f2\x1fborder\x1f1px solid #ff0000\x1ey\x1f2\x1foverflow\x1fhidden\x1ei\x1f3\x1f2\x1f-\x1ec\x1f3\x1fdiv\x1ey\x1f3\x1fwidth\x1f20px\x1ey\x1f3\x1fheight\x1f20px\x1ey\x1f3\x1fbackground\x1f#00ff00",
        ));
        let layout = VLayout::build(&tree, 400.0, 400.0).unwrap();
        let p = paint(&tree, &layout, &mut FontSystem::new());
        let c = p
            .order
            .iter()
            .find_map(|op| match op {
                PaintOp::Clip(Some(c)) => Some(*c),
                _ => None,
            })
            .expect("overflow:hidden 必须产生裁剪");
        assert_eq!(
            c,
            [1.0, 1.0, 198.0, 198.0],
            "裁剪区 = padding box（边框内缘）；padding 不进内缩量"
        );
    }

    #[test]
    fn nested_overflow_clips_intersect_and_unwind_in_order() {
        let mut tree = Tree::product();
        tree.replay(&parse_ops(
            "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fdiv\x1ey\x1f2\x1fwidth\x1f120px\x1ey\x1f2\x1fheight\x1f120px\x1ey\x1f2\x1fpadding\x1f2px\x1ey\x1f2\x1foverflow\x1fhidden\x1ei\x1f3\x1f2\x1f-\x1ec\x1f3\x1fdiv\x1ey\x1f3\x1fwidth\x1f80px\x1ey\x1f3\x1fheight\x1f80px\x1ey\x1f3\x1fpadding\x1f3px\x1ey\x1f3\x1foverflow\x1fhidden\x1ei\x1f4\x1f3\x1f-\x1ec\x1f4\x1fdiv\x1ey\x1f4\x1fwidth\x1f10px\x1ey\x1f4\x1fheight\x1f10px\x1ey\x1f4\x1fbackground\x1f#00ff00",
        ));
        let layout = VLayout::build(&tree, 200.0, 200.0).unwrap();
        let p = paint(&tree, &layout, &mut FontSystem::new());
        let clips: Vec<Option<[f32; 4]>> = p
            .order
            .iter()
            .filter_map(|op| match op {
                PaintOp::Clip(c) => Some(*c),
                _ => None,
            })
            .collect();
        // 两层都无边框 ⇒ 各自 padding box == 自身 border box；内层盒落在
        // 外层 content 原点 (2,2)（Taffy 的 padding 偏移），交集从内层自身起算。
        let outer = [0.0, 0.0, 120.0, 120.0];
        let inner = [2.0, 2.0, 80.0, 80.0];
        assert_eq!(clips, vec![Some(outer), Some(inner), Some(outer), None], "嵌套裁剪 = 交集 + 逐层恢复");
    }

    #[test]
    fn overflow_clip_empty_padding_box_skips_children() {
        // padding box 为空 = 10px 边框吃光 20px 盒（padding 本身不再影响裁剪区）
        let mut tree = Tree::product();
        tree.replay(&parse_ops(
            "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fdiv\x1ey\x1f2\x1fwidth\x1f20px\x1ey\x1f2\x1fheight\x1f20px\x1ey\x1f2\x1fborder-width\x1f10px\x1ey\x1f2\x1foverflow\x1fhidden\x1ei\x1f3\x1f2\x1f-\x1ec\x1f3\x1fdiv\x1ey\x1f3\x1fwidth\x1f20px\x1ey\x1f3\x1fheight\x1f20px\x1ey\x1f3\x1fbackground\x1f#ff0000",
        ));
        let layout = VLayout::build(&tree, 200.0, 200.0).unwrap();
        let p = paint(&tree, &layout, &mut FontSystem::new());
        assert!(p.quads.is_empty(), "padding box 为空时子树应整体跳过: {:?}", p.order);
        assert!(!p.order.iter().any(|op| matches!(op, PaintOp::Clip(_))));
    }

    #[test]
    fn box_shadow_paints_one_analytic_quad_before_background() {
        let mut tree = Tree::product();
        tree.replay(&parse_ops(
            "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fdiv\x1ey\x1f2\x1fwidth\x1f100px\x1ey\x1f2\x1fheight\x1f50px\x1ey\x1f2\x1fborder-radius\x1f4px\x1ey\x1f2\x1fbackground\x1f#ffffff\x1ey\x1f2\x1fbox-shadow\x1f0 8px 24px rgba(0,0,0,0.5)",
        ));
        let layout = VLayout::build(&tree, 200.0, 200.0).unwrap();
        let p = paint(&tree, &layout, &mut FontSystem::new());
        assert_eq!((p.shadows.len(), p.quads.len()), (1, 1), "一条阴影 = 一个解析式实例 + 一个背景（旧近似是 4 层台阶）");
        let sh = &p.shadows[0];
        assert_eq!(sh.rect, [-24.0, -16.0, 148.0, 98.0], "真矩形平移 y=8 后四边外扩 blur=24");
        assert_eq!(sh.color, [0.0, 0.0, 0.0, 0.5], "满 alpha 交给着色器做空间衰减，不再按层摊薄");
        assert_eq!(sh.caster, [0.0, 8.0, 100.0, 50.0]);
        assert_eq!(sh.clip, [0.0, 0.0, 100.0, 50.0], "挖空的本体不随投影偏移");
        assert_eq!(sh.params, [4.0, 4.0, 24.0, 0.0]);
        assert_eq!([sh.caster[0] - sh.rect[0], sh.caster[1] - sh.rect[1]], [24.0, 24.0], "pad = blur");
        assert_eq!(p.quads[0].color, [1.0, 1.0, 1.0, 1.0], "背景在阴影之后绘制");
        assert_eq!(p.order, vec![PaintOp::Shadow(0), PaintOp::Quad(0)]);
    }

    #[test]
    fn box_shadow_spread_grows_the_true_rect_not_the_falloff() {
        // spread 与 blur 都会外扩 quad，但只有 blur 是衰减余量：着色器按 pad 反推
        // 的「真矩形」必须已经含 spread，否则 spread 越大阴影反而越细。
        let mut tree = Tree::product();
        tree.replay(&parse_ops(
            "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fdiv\x1ey\x1f2\x1fwidth\x1f100px\x1ey\x1f2\x1fheight\x1f50px\x1ey\x1f2\x1fborder-radius\x1f4px\x1ey\x1f2\x1fbox-shadow\x1f0 0 20px 6px rgba(0,0,0,0.5)",
        ));
        let layout = VLayout::build(&tree, 200.0, 200.0).unwrap();
        let p = paint(&tree, &layout, &mut FontSystem::new());
        assert_eq!(p.shadows.len(), 1);
        let sh = &p.shadows[0];
        assert_eq!(sh.rect, [-26.0, -26.0, 152.0, 102.0], "外扩 = spread 6 + pad 20");
        assert_eq!(sh.caster, [-6.0, -6.0, 112.0, 62.0]);
        assert_eq!(sh.params[0], 10.0, "真矩形圆角随 spread 一起长大：4 + 6");
        assert_eq!([sh.params[2], sh.caster[0] - sh.rect[0]], [20.0, 20.0], "pad 只吃 blur，不吃 spread");
    }

    #[test]
    fn box_shadow_negative_spread_contracts_without_changing_blur_padding() {
        for dpi in [1.0, 1.5, 2.0] {
            let mut tree = Tree::new();
            tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fwidth\x1f100px\x1ey\x1f2\x1fheight\x1f50px\x1ey\x1f2\x1fborder-radius\x1f8px\x1ey\x1f2\x1fbox-shadow\x1f0 0 20px -6px rgba(0,0,0,0.5)"));
            tree.resolve_native_styles_scaled_vars_state(
                crate::vline::sheet::ThemeKind::Light, 200.0, 200.0, dpi,
                &Default::default(), Default::default(),
            );
            let layout = VLayout::build(&tree, 200.0 * dpi, 200.0 * dpi).unwrap();
            let p = paint(&tree, &layout, &mut FontSystem::new());
            assert_eq!(p.shadows.len(), 1);
            let sh = &p.shadows[0];
            assert_eq!(sh.rect, [-14.0 * dpi, -14.0 * dpi, 128.0 * dpi, 78.0 * dpi], "dpi={dpi}: spread contracts the caster before blur padding");
            assert_eq!(sh.params, [2.0 * dpi, 8.0 * dpi, 20.0 * dpi, 0.0], "dpi={dpi}: signed spread changes radius, not blur");
            assert_eq!(sh.caster, [6.0 * dpi, 6.0 * dpi, 88.0 * dpi, 38.0 * dpi]);
            assert_eq!(sh.caster[0] - sh.rect[0], 20.0 * dpi, "dpi={dpi}: pad remains blur");
        }
    }

    #[test]
    fn box_shadow_fully_contracted_caster_emits_no_shadow_even_with_blur() {
        let rect = AbsRect { x: 30.0, y: 40.0, w: 100.0, h: 50.0 };
        for (spread, blur) in [(-25.0, 0.0), (-25.0, 20.0), (-30.0, 50.0)] {
            let mut out = Painted::default();
            let sh = BoxShadow { inset: false, x: 3.0, y: 7.0, blur, spread, color: [0.0, 0.0, 0.0, 0.5] };
            push_shadow(&mut out, rect, 4.0, &sh, 1.0);
            assert!(out.quads.is_empty() && out.shadows.is_empty() && out.order.is_empty(), "spread={spread} blur={blur}: a zero-area caster must not leave a blur-only phantom");
        }
    }

    #[test]
    fn shadow_split_raised_remaps_separate_stream_without_losing_order() {
        let first = ShadowInstance { rect: [1.0; 4], color: [0.5; 4], caster: [2.0; 4], clip: [3.0; 4], params: [4.0; 4] };
        let second = ShadowInstance { rect: [5.0; 4], ..first };
        let painted = Painted {
            shadows: vec![first, second],
            order: vec![PaintOp::Shadow(1), PaintOp::Clip(None), PaintOp::Shadow(0), PaintOp::Shadow(0)],
            raised_from: 2,
            ..Painted::default()
        };
        let (base, raised) = painted.split_raised();
        assert_eq!(base.shadows, vec![second]);
        assert_eq!(raised.shadows, vec![first]);
        assert_eq!(base.order, vec![PaintOp::Shadow(0), PaintOp::Clip(None)]);
        assert_eq!(raised.order, vec![PaintOp::Shadow(0), PaintOp::Shadow(0)]);
        assert_eq!((base.raised_from, raised.raised_from), (2, 0));
    }

    #[test]
    fn shadow_inset_geometry_uses_padding_box_and_clamps_collapsed_hole() {
        for dpi in [1.0, 1.5, 2.0] {
            let mut tree = Tree::new();
            tree.replay(&parse_ops(concat!(
                "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1e",
                "y\x1f2\x1fwidth\x1f100px\x1ey\x1f2\x1fheight\x1f50px\x1ey\x1f2\x1fpadding\x1f9px\x1e",
                "y\x1f2\x1fborder-top-width\x1f2px\x1ey\x1f2\x1fborder-right-width\x1f4px\x1e",
                "y\x1f2\x1fborder-bottom-width\x1f6px\x1ey\x1f2\x1fborder-left-width\x1f8px\x1e",
                "y\x1f2\x1fbox-shadow\x1finset 3px 5px 7px 100px #ff0000"
            )));
            tree.resolve_native_styles_scaled(crate::vline::sheet::ThemeKind::Light, 200.0, 200.0, dpi);
            let layout = VLayout::build(&tree, 200.0 * dpi, 200.0 * dpi).unwrap();
            let painted = paint(&tree, &layout, &mut FontSystem::new());
            let owner = layout.rects[&2];
            assert_eq!(painted.shadows.len(), 1);
            let sh = painted.shadows[0];
            let padding = [owner.x + 8.0 * dpi, owner.y + 2.0 * dpi, owner.w - 12.0 * dpi, owner.h - 8.0 * dpi];
            assert_eq!(sh.rect, padding);
            assert_eq!(sh.clip, padding);
            assert_eq!(sh.caster[2..], [0.0, 0.0]);
            assert_eq!(sh.params, [0.0, 0.0, 7.0 * dpi, 1.0]);
            assert!(sh.rect[2] > layout.content_rect(2).unwrap().w, "padding must not be subtracted twice");
        }
    }

    #[test]
    fn native_paint_consumes_border_radius_and_opacity() {
        let mut tree = Tree::product();
        tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fbutton\x1ep\x1f2\x1fclass\x1fbtn danger\x1es\x1f2\x1f确定\x1ey\x1f2\x1fopacity\x1f0.5"));
        tree.resolve_native_styles(crate::vline::sheet::ThemeKind::Light, 200.0, 100.0);
        let layout = VLayout::build(&tree, 200.0, 100.0).unwrap();
        let p = paint(&tree, &layout, &mut FontSystem::new());
        assert!(p.quads.iter().any(|q| q.uv[0] == -1.0 && q.uv[1] == 5.0), "背景圆角 = 外半径 - 边框宽");
        assert!(p.quads.iter().any(|q| q.uv[0] == -4.0 && q.uv[1] == 6.0 && q.uv[2] == 1.0), "边框 = 解析式环（外半径 6 / 宽 1）");
        assert!(p.quads.iter().any(|q| q.color[0] == 1.0 && q.color[3] == 1.0), "background is opaque inside the group");
        assert_eq!(p.texts[0].color[3], 1.0);
        let start = p.order.iter().position(|op| *op == PaintOp::PushOpacity(0.5)).expect("button opacity group");
        let end = p.order.iter().position(|op| *op == PaintOp::PopOpacity).expect("button opacity group end");
        assert!(start < end);
        assert!(p.order[start + 1..end].iter().any(|op| matches!(op, PaintOp::Text(0))));
        assert!(p.order[start + 1..end].iter().any(|op| matches!(op, PaintOp::Quad(i) if p.quads[*i].uv[0] == -1.0)));
    }

    /// §15 回归：`background:transparent` + `border:1px` 只能画出一圈边框。
    /// 旧实现「整块填边框色 + 背景内缩覆盖」在透明背景下没有覆盖层，整块变灰条
    /// （查找面板「＋ 添加条件」的真机症状）。原样类 `.find-add` 已随组件改用
    /// naive 删除，改用行内声明直接钉住 paint 行为。
    #[test]
    fn transparent_background_with_border_paints_only_ring() {
        let mut tree = Tree::product();
        tree.replay(&parse_ops(
            "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fbutton\x1fs\x1f2\x1f＋ 添加条件\x1ey\x1f2\x1fbackground\x1ftransparent\x1ey\x1f2\x1fborder\x1f1px solid #888888",
        ));
        let layout = VLayout::build(&tree, 600.0, 400.0).unwrap();
        let p = paint(&tree, &layout, &mut FontSystem::new());
        let ring = p.quads.iter().find(|q| q.uv[0] == -4.0).expect("边框环");
        assert_eq!(ring.uv[2], 1.0);
        assert!(
            !p.quads.iter().any(|q| q.rect == ring.rect && matches!(q.uv[0], -1.0 | 0.0) && q.color[3] > 0.0),
            "透明背景不得在边框矩形内产出实心填充：{:?}",
            p.quads
        );
    }

    #[test]
    fn native_text_wrap_matches_layout_and_zero_rect_does_not_paint() {
        let mut tree = Tree::product();
        tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fp\x1es\x1f2\x1f这是需要换行的中文消息，每一行都应留在内容区域。\x1ey\x1f2\x1fwidth\x1f65px\x1ei\x1f3\x1f1\x1f-\x1ec\x1f3\x1fspan\x1es\x1f3\x1f不能画出\x1ey\x1f3\x1fwidth\x1f0px\x1ey\x1f3\x1fheight\x1f0px"));
        tree.resolve_native_styles(crate::vline::sheet::ThemeKind::Light, 200.0, 200.0);
        let layout = VLayout::build(&tree, 200.0, 200.0).unwrap();
        let p = paint(&tree, &layout, &mut FontSystem::new());
        assert!(p.texts.len() > 2, "wrapped lines, not one overflowing string: {:?}", p.texts);
        assert!(!p.texts.iter().any(|d| d.text.contains("不能画出")));
        assert!(p.texts.windows(2).all(|pair| pair[1].origin[1] > pair[0].origin[1]));
        assert!(p.texts.iter().all(|d| measure_text_width(&mut FontSystem::new(), &d.text, d.font_size, d.bold) <= 66.0));
    }

    #[test]
    fn zero_size_shell_does_not_prune_its_overlay_children() {
        // 浮层定位壳（vueuc 的 `.v-binder-follower-container` = `height:0` +
        // 正 z-index）自身没有盒面可画，但 CSS `overflow` 默认可见——绝对定位
        // 的子树溢出它之后照常绘制。`walk` 早先对零 rect 直接 return，等于把
        // 整棵浮层剪掉：菜单几何算好了却一个像素都不出（--shot-ui naiveSelect
        // 白底 0 片的真因）。零盒只跳过**自身盒面**，不剪子树。
        let mut tree = Tree::product();
        tree.replay(&parse_ops(
            "c\x1f1\x1fROOT\
             \x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fOVL\
             \x1ey\x1f2\x1fposition\x1fabsolute\x1ey\x1f2\x1ftop\x1f0px\x1ey\x1f2\x1fleft\x1f0px\
             \x1ey\x1f2\x1fwidth\x1f200px\x1ey\x1f2\x1fheight\x1f0px\x1ey\x1f2\x1fz-index\x1f2000\
             \x1ei\x1f3\x1f2\x1f-\x1ec\x1f3\x1fmenu\
             \x1ey\x1f3\x1fposition\x1fabsolute\x1ey\x1f3\x1ftop\x1f40px\x1ey\x1f3\x1fleft\x1f20px\
             \x1ey\x1f3\x1fwidth\x1f120px\x1ey\x1f3\x1fheight\x1f80px\x1ey\x1f3\x1fbackground\x1f#ffffff",
        ));
        let layout = VLayout::build(&tree, 200.0, 200.0).unwrap();
        let p = paint(&tree, &layout, &mut FontSystem::new());
        let menu = p.quads.iter().find(|q| {
            q.rect
                .iter()
                .zip([20.0f32, 40.0, 120.0, 80.0])
                .all(|(got, want)| (got - want).abs() < 0.5)
        });
        assert!(menu.is_some(), "零盒壳的子树必须入画：{:?}", p.quads);
        assert!(
            p.quads.iter().all(|q| q.rect[2] > 0.0 && q.rect[3] > 0.0),
            "壳自身不产零尺寸盒面：{:?}",
            p.quads
        );
    }

    #[test]
    fn layout_measure_and_paint_use_same_font_family() {
        // 血训（M3.2）：layout 的 measure 闭包曾用**不带族**的 `Attrs`，而 paint 用
        // 族列表。两者量出的宽度不同 → rect 按窄的给、paint 按宽的折行，单行高的
        // 容器把第二行裁掉 = 下拉/菜单选项标签尾部消失
        // （实测 'Cascadia Mono' 量宽 171 / 绘制 185）。
        let mut tree = Tree::product();
        tree.replay(&parse_ops(
            "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1flabel\x1es\x1f2\x1fCascadia Mono\x1ey\x1f2\x1ffontFamily\x1fmonospace\x1ey\x1f2\x1ffontSize\x1f25px",
        ));
        let layout = VLayout::build(&tree, 400.0, 100.0).unwrap();
        let mut font = FontSystem::new();
        let p = paint(&tree, &layout, &mut font);
        assert_eq!(p.texts.len(), 1, "整段应一行画完（折行 = 测量与绘制不同源）");
        assert_eq!(p.texts[0].text, "Cascadia Mono", "文本不得被截尾");
        let rect_w = layout.rects.get(&2).unwrap().w;
        let need =
            measure_text_width_family(&mut font, "Cascadia Mono", 25.0, false, &["monospace".to_string()]);
        assert!(rect_w >= need, "rect 宽 {rect_w} 必须 ≥ 同族文本宽 {need}");
    }

    #[test]
    fn native_svg_path_produces_visible_colored_assets() {
        let mut tree = Tree::product();
        tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fsvg\x1ep\x1f2\x1fwidth\x1f48\x1ep\x1f2\x1fheight\x1f48\x1ep\x1f2\x1fviewBox\x1f0 0 24 24\x1ep\x1f2\x1ffill\x1fnone\x1ep\x1f2\x1fstroke\x1fcurrentColor\x1ep\x1f2\x1fstroke-width\x1f2\x1ep\x1f2\x1finnerHTML\x1f<path d=\"M4 4H20V20H4Z\"/>\x1ey\x1f2\x1fcolor\x1f#61afef"));
        tree.resolve_native_styles(crate::vline::sheet::ThemeKind::Light, 200.0, 100.0);
        let layout = VLayout::build(&tree, 200.0, 100.0).unwrap();
        let p = paint(&tree, &layout, &mut FontSystem::new());
        assert!(p.quads.len() >= 4, "each SVG path segment must produce a native stroke");
        assert!(p.quads.iter().skip(1).all(|q| q.uv[0] == -2.0 && q.color[2] > 0.9 && q.rect[2] > 0.0 && q.rect[3] > 0.0));
    }

    #[test]
    fn svg_inherited_paints_have_real_gpu_colors() {
        use crate::render::{Renderer, Scene, SceneDraw};
        let square = "<path d=\"M4 4H20V20H4Z\"/>";
        let cases: Vec<(&str, Vec<String>, (usize, usize), [u8; 3])> = vec![
            ("base-icon CSS fill", vec!["p\x1f2\x1fclass\x1fn-base-icon".into(), "y\x1f2\x1ffont-size\x1f24px".into()], (12, 12), [167, 167, 170]),
            ("local color with inherited currentColor", vec!["y\x1f2\x1ffill\x1fcurrentColor".into(), "y\x1f4\x1fcolor\x1f#63e2b7".into()], (12, 12), [99, 226, 183]),
            ("group fill overrides root none", vec!["p\x1f3\x1ffill\x1fnone".into(), "p\x1f4\x1ffill\x1fcurrentColor".into()], (12, 12), [167, 167, 170]),
            ("inline fill overrides presentation", vec!["p\x1f4\x1ffill\x1f#ff0000".into(), "y\x1f4\x1ffill\x1fcurrentColor".into()], (12, 12), [167, 167, 170]),
            ("path fill overrides inherited CSS", vec!["y\x1f2\x1ffill\x1fcurrentColor".into(), "p\x1f5\x1ffill\x1f#0000ff".into()], (12, 12), [0, 0, 255]),
            ("explicit inherit clears local fill", vec!["p\x1f3\x1ffill\x1fcurrentColor".into(), "y\x1f4\x1ffill\x1f#ff0000".into(), "y\x1f4\x1ffill\x1finherit".into()], (12, 12), [167, 167, 170]),
            ("opacity multiplies each level once", vec!["y\x1f2\x1ffill\x1fcurrentColor".into(), "y\x1f2\x1fopacity\x1f0.5".into(), "p\x1f4\x1fopacity\x1f0.5".into()], (12, 12), [96, 96, 101]),
            ("group stroke and width", vec!["p\x1f3\x1ffill\x1fnone".into(), "p\x1f4\x1fstroke\x1fcurrentColor".into(), "p\x1f4\x1fstroke-width\x1f4".into()], (4, 12), [167, 167, 170]),
            ("presentation rgba fill", vec!["p\x1f4\x1ffill\x1frgba(99,226,183,0.5)".into()], (12, 12), [86, 149, 131]),
            ("inherited fill opacity", vec!["y\x1f2\x1ffill\x1fcurrentColor".into(), "p\x1f4\x1ffill-opacity\x1f0.5".into()], (12, 12), [120, 120, 124]),
            ("SVG initial fill remains black", vec![], (12, 12), [0, 0, 0]),
            ("fill none remains empty", vec!["p\x1f3\x1ffill\x1fnone".into()], (12, 12), [72, 72, 78]),
            ("local CSS none overrides path attribute", vec!["p\x1f5\x1ffill\x1f#ff0000".into(), "y\x1f5\x1ffill\x1fnone".into()], (12, 12), [72, 72, 78]),
            ("CSS variables feed inherited fill", vec!["y\x1f2\x1f--icon-fill\x1f#63e2b7".into(), "y\x1f2\x1ffill\x1fvar(--icon-fill)".into()], (12, 12), [99, 226, 183]),
            ("sibling group paint does not leak", vec!["p\x1f3\x1ffill\x1fcurrentColor".into(), "p\x1f4\x1ffill\x1f#ff0000".into(), "p\x1f5\x1fd\x1fM2 4H10V20H2Z".into(), "c\x1f6\x1fpath".into(), "i\x1f6\x1f3\x1f-".into(), "p\x1f6\x1fd\x1fM14 4H22V20H14Z".into()], (18, 12), [167, 167, 170]),
            ("innerHTML sibling group paint does not leak", vec!["r\x1f4".into(), "p\x1f3\x1ffill\x1fcurrentColor".into(), "p\x1f3\x1finnerHTML\x1f<g fill=\"#ff0000\"><path d=\"M2 4H10V20H2Z\"/></g><path d=\"M14 4H22V20H14Z\"/>".into()], (18, 12), [167, 167, 170]),
            ("innerHTML nested fill", vec!["r\x1f4".into(), format!("p\x1f3\x1finnerHTML\x1f<g fill=\"none\"><g fill=\"currentColor\">{square}</g></g>")], (12, 12), [167, 167, 170]),
            ("innerHTML inline variables inherit", vec!["r\x1f4".into(), format!("p\x1f3\x1finnerHTML\x1f<g style=\"--ink:#63e2b7\"><g style=\"fill:var(--ink)\">{square}</g></g>")], (12, 12), [99, 226, 183]),
            ("innerHTML variables from host ancestor", vec!["r\x1f4".into(), "y\x1f2\x1f--ink\x1f#63e2b7".into(), format!("p\x1f3\x1finnerHTML\x1f<g style=\"fill:var(--ink)\">{square}</g>")], (12, 12), [99, 226, 183]),
            ("innerHTML variable alias stays at declaration", vec!["r\x1f4".into(), format!("p\x1f3\x1finnerHTML\x1f<g style=\"--base:#63e2b7;--ink:var(--base)\"><g style=\"--base:#0000ff;fill:var(--ink)\">{square}</g></g>")], (12, 12), [99, 226, 183]),
            ("innerHTML local color and alpha", vec!["r\x1f4".into(), format!("p\x1f3\x1finnerHTML\x1f<g fill=\"currentColor\" color=\"#63e2b7\" opacity=\"0.5\">{square}</g>")], (12, 12), [86, 149, 131]),
        ];
        let mut renderer = Renderer::new_offscreen(48, 48);
        let mut font = FontSystem::new();
        let mut scene = Scene::new(&mut font);
        let mut failures = Vec::new();
        for (name, extra, (x, y), expected) in cases {
            let mut tree = Tree::product();
            tree.replay(&parse_ops(concat!(
                "c\x1f1\x1fROOT\x1ey\x1f1\x1fwidth\x1f48px\x1ey\x1f1\x1fheight\x1f48px\x1ey\x1f1\x1fbackground\x1frgb(72,72,78)\x1ey\x1f1\x1fcolor\x1frgba(255,255,255,0.52)\x1e",
                "c\x1f2\x1fi\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fposition\x1fabsolute\x1ey\x1f2\x1fleft\x1f0\x1ey\x1f2\x1ftop\x1f0\x1ey\x1f2\x1fwidth\x1f24px\x1ey\x1f2\x1fheight\x1f24px\x1e",
                "c\x1f3\x1fsvg\x1ei\x1f3\x1f2\x1f-\x1ey\x1f3\x1fposition\x1fabsolute\x1ey\x1f3\x1fleft\x1f0\x1ey\x1f3\x1ftop\x1f0\x1ep\x1f3\x1fwidth\x1f24\x1ep\x1f3\x1fheight\x1f24\x1ep\x1f3\x1fviewBox\x1f0 0 24 24\x1e",
                "c\x1f4\x1fg\x1ei\x1f4\x1f3\x1f-\x1ec\x1f5\x1fpath\x1ei\x1f5\x1f4\x1f-\x1ep\x1f5\x1fd\x1fM4 4H20V20H4Z"
            )));
            tree.replay(&parse_ops(&extra.join("\x1e")));
            tree.resolve_native_styles(crate::vline::sheet::ThemeKind::Dark, 48.0, 48.0);
            let layout = VLayout::build(&tree, 48.0, 48.0).unwrap();
            let painted = paint(&tree, &layout, &mut font);
            assert!(painted.texts.is_empty() && painted.images.is_empty());
            scene.set_background(&painted.quads);
            renderer.upload(&mut scene);
            renderer.set_draw_order(painted.order.iter().map(|op| match *op {
                PaintOp::Quad(i) => SceneDraw::Quad(i),
                PaintOp::PushOpacity(alpha) => SceneDraw::PushOpacity(alpha),
                PaintOp::PopOpacity => SceneDraw::PopOpacity,
                PaintOp::Clip(clip) => SceneDraw::Clip(clip),
            PaintOp::PushTransform(matrix) => SceneDraw::PushTransform(matrix), PaintOp::PopTransform => SceneDraw::PopTransform,
            PaintOp::PushRoundedClip(clip) => SceneDraw::PushRoundedClip(clip), PaintOp::PopRoundedClip => SceneDraw::PopRoundedClip,
                _ => unreachable!("SVG fixture has no text or images"),
            }).collect());
            renderer.ensure_offscreen();
            renderer.draw(renderer.offscreen_view());
            renderer.poll_wait();
            let (_, _, pixels) = renderer.read_offscreen();
            let actual = &pixels[(y * 48 + x) * 4..(y * 48 + x) * 4 + 3];
            let ok = (0..3).all(|i| actual[i].abs_diff(expected[i]) <= 2);
            println!("svg-color: {name} {} pixel=({x},{y}) actual={actual:?} expected={expected:?} tolerance=2 frame=48x48", if ok { "PASS" } else { "FAIL" });
            if !ok { failures.push(name); }
        }
        assert!(failures.is_empty(), "SVG color failures: {failures:?}");
    }

    #[test]
    fn empty_tree_paints_nothing() {
        let tree = Tree::product();
        let layout = VLayout::build(&tree, 800.0, 600.0);
        let mut font = FontSystem::new();
        let p = match layout {
            Some(l) => paint(&tree, &l, &mut font),
            None => Painted::default(),
        };
        assert!(p.quads.is_empty() && p.texts.is_empty());
    }

    /// 第十一批 `<img>` 绘制项三条口径：① 盒 = **内容盒**（padding + border 内缩，
    /// 替换元素内容画在 content box 里）；② 零盒 / 无 src / opacity:0 都不产项；
    /// ③ 产出的项必须进绘制序。
    /// 注意这里**不**登记装载请求：未解码的 img 尺寸塌成 0，而本函数第 250 行对
    /// 零盒早退——请求若放这里就永远发不出去（自锁死），登记归 `tree::resolve_node_family`。
    #[test]
    fn img_paints_content_box_and_skips_empty_variants() {
        let raw = [
            "c\x1f1\x1fROOT",
            "y\x1f1\x1fwidth\x1f400px",
            "y\x1f1\x1fheight\x1f300px",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1fimg",
            "p\x1f2\x1fsrc\x1fdata:test/paint-a",
            "y\x1f2\x1fposition\x1fabsolute",
            "y\x1f2\x1ftop\x1f10px",
            "y\x1f2\x1fleft\x1f20px",
            "y\x1f2\x1fwidth\x1f64px",
            "y\x1f2\x1fheight\x1f32px",
            "y\x1f2\x1fpadding\x1f4px",
            "y\x1f2\x1fborder\x1f1px solid #808080",
            // 零宽盒（= 未解码的 img 的真实形状）→ 不产项
            "i\x1f3\x1f1\x1f-",
            "c\x1f3\x1fimg",
            "p\x1f3\x1fsrc\x1fdata:test/paint-b",
            "y\x1f3\x1fwidth\x1f0px",
            "y\x1f3\x1fheight\x1f20px",
            // 有盒无 src → 不产项
            "i\x1f4\x1f1\x1f-",
            "c\x1f4\x1fimg",
            "y\x1f4\x1fwidth\x1f20px",
            "y\x1f4\x1fheight\x1f20px",
            // opacity:0 → alpha 闸拦下（半透明仍要画，见 split_raised 测试）
            "i\x1f5\x1f1\x1f-",
            "c\x1f5\x1fimg",
            "p\x1f5\x1fsrc\x1fdata:test/paint-c",
            "y\x1f5\x1fwidth\x1f20px",
            "y\x1f5\x1fheight\x1f20px",
            "y\x1f5\x1fopacity\x1f0",
        ]
        .join("\x1e");
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 400.0, 300.0).expect("layout");
        let p = paint(&tree, &layout, &mut FontSystem::new());

        assert_eq!(p.images.len(), 1, "仅「有盒 + 有 src + 非全透明」产项: {:?}", p.images);
        let im = &p.images[0];
        assert_eq!(im.src, "data:test/paint-a");
        let r = layout.rects.get(&2).unwrap();
        assert_eq!(r.w, 64.0, "本引擎盒 = 边框盒（Taffy border-box）");
        assert_eq!(im.rect[0], r.x + 5.0, "x 内缩 padding 4 + border 1");
        assert_eq!(im.rect[1], r.y + 5.0);
        assert_eq!(im.rect[2], r.w - 10.0);
        assert_eq!(im.rect[3], r.h - 10.0);
        assert_eq!(im.alpha, 1.0);
        assert!(
            p.order.iter().any(|op| matches!(op, PaintOp::Image(0))),
            "图像必须进绘制序，否则实例装配了也没人画"
        );
    }

    /// 合成侧依赖：正 z-index 浮层里的 img 被 `split_raised` 摘出时，
    /// `PaintOp::Image` 的索引必须与 quads/texts 一同重映射到各自层内
    /// （越界即在 `set_draw_order` 处丢图或直接错位画别人的矩形）。
    #[test]
    fn split_raised_remaps_image_indices() {
        let raw = [
            "c\x1f1\x1fROOT",
            "y\x1f1\x1fwidth\x1f200px",
            "y\x1f1\x1fheight\x1f200px",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1fimg",
            "p\x1f2\x1fsrc\x1fbase.png",
            "y\x1f2\x1fwidth\x1f20px",
            "y\x1f2\x1fheight\x1f20px",
            "y\x1f2\x1fopacity\x1f0.5",
            "i\x1f3\x1f1\x1f-",
            "c\x1f3\x1fimg",
            "p\x1f3\x1fsrc\x1ffloat.png",
            "y\x1f3\x1fposition\x1fabsolute",
            "y\x1f3\x1ftop\x1f0px",
            "y\x1f3\x1fleft\x1f0px",
            "y\x1f3\x1fwidth\x1f30px",
            "y\x1f3\x1fheight\x1f30px",
            "y\x1f3\x1fz-index\x1f60",
        ]
        .join("\x1e");
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&raw));
        let layout = VLayout::build(&tree, 200.0, 200.0).expect("layout");
        let all = paint(&tree, &layout, &mut FontSystem::new());
        assert_eq!(all.images.len(), 2);

        let (base, floats) = all.split_raised();
        let in_range = |p: &Painted| {
            p.order.iter().all(|op| match *op {
                PaintOp::Image(i) => i < p.images.len(),
                _ => true,
            })
        };
        assert!(in_range(&base) && in_range(&floats), "重映射后的图像索引必须落在各自层内");
        assert_eq!(base.images.len(), 1);
        assert_eq!(base.images[0].src, "base.png");
        assert_eq!(base.images[0].alpha, 1.0, "image is opaque inside its group");
        assert_eq!(base.order, vec![PaintOp::PushOpacity(0.5), PaintOp::Image(0), PaintOp::PopOpacity]);
        assert_eq!(floats.images.len(), 1);
        let fi = floats
            .order
            .iter()
            .find_map(|op| match *op {
                PaintOp::Image(i) => Some(i),
                _ => None,
            })
            .expect("浮层保留图像 op");
        assert_eq!(floats.images[fi].src, "float.png");
    }

    #[test]
    fn single_quad_opacity_group_folds_into_quad_alpha() {
        let mut tree = Tree::new();
        tree.replay(&parse_ops(concat!(
            "c\x1f1\x1fROOT\x1ey\x1f1\x1fwidth\x1f100px\x1ey\x1f1\x1fheight\x1f100px\x1e",
            "c\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fwidth\x1f40px\x1ey\x1f2\x1fheight\x1f20px\x1e",
            "y\x1f2\x1fbackground\x1f#ff0000\x1ey\x1f2\x1fopacity\x1f0.5"
        )));
        let layout = VLayout::build(&tree, 100.0, 100.0).unwrap();
        let painted = paint(&tree, &layout, &mut FontSystem::new());
        assert!(!painted.order.iter().any(|op| matches!(op, PaintOp::PushOpacity(_) | PaintOp::PopOpacity)),
            "single leaf quad opacity should fold without offscreen pass");
        assert!(painted.quads.iter().any(|q| (q.color[0] - 1.0).abs() < 1e-4 && (q.color[3] - 0.5).abs() < 1e-4),
            "quad alpha should carry folded opacity 0.5");
    }
}

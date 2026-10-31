//! 布局结果 → 绘制资产：背景矩形（QuadInstance）+ 文本（TextDraw → LineSpec）。
//!
//! 纯函数（不持有 GPU 状态）：输入 Tree + VLayout + FontSystem（仅文本宽度测量），
//! 输出 Scene 消费前的两种资产。调用方（main.rs）负责 set_background/set_lines。

use cosmic_text::{Attrs, Buffer, Family, FontSystem, Metrics, Shaping, Weight};

use crate::render::QuadInstance;
use crate::vline::layout::{AbsRect, VLayout};
use crate::vline::style::{BoxShadow, OverflowKind, PositionKind, TextAlign};
use crate::vline::tree::{Kind, Node, Tree};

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
    Text(usize),
    /// 第十一批：图像实例（索引 `Painted::images`）
    Image(usize),
    /// A3.3：scissor 状态（None = 撤销裁剪）；参数为帧坐标 [x,y,w,h]
    Clip(Option<[f32; 4]>),
}

#[derive(Clone, Debug, Default)]
pub struct Painted {
    pub quads: Vec<QuadInstance>,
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
            let mut tmap = vec![u32::MAX; self.texts.len()];
            let mut imap = vec![u32::MAX; self.images.len()];
            let mut out = Painted {
                quads: Vec::with_capacity(ops.len()),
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
    let mut out = Painted::default();
    let Some(root) = tree.root else { return out };
    let mut raised: Vec<Raised> = Vec::new();
    walk(tree, layout, font, root, 1.0, None, &mut out, &mut raised, form);
    out.raised_from = out.order.len();
    // 浮层内部还能再浮（菜单上的 select 下拉）→ 排空式迭代，
    // 每轮按层叠序处理，新摘出的项留到下一轮。
    while !raised.is_empty() {
        let mut batch = std::mem::take(&mut raised);
        batch.sort_by_key(|r| (r.z, r.seq));
        for item in batch {
            walk(
                tree,
                layout,
                font,
                item.id,
                item.alpha,
                item.clip,
                &mut out,
                &mut raised,
                form,
            );
        }
    }
    out
}

/// 待提升的浮层子树（z 越大越靠上，同 z 按文档序）
struct Raised {
    z: i32,
    seq: usize,
    id: u32,
    alpha: f32,
    clip: Option<[f32; 4]>,
}

/// 该节点是否脱离常规流、提升到全局层叠顶层。
///
/// 判据取正 `z-index`（本项目里所有 `position: fixed` 浮层都自带 z-index
/// 120/150/200，`PositionKind` 无 fixed 变体，故不再单列定位轴）。
///
/// **paint 与 hit_test 必须同口径**（`layout::raised_topmost` 调的就是它）：
/// 只改绘制不改命中的话，浮层看着在最前、点下去却命中被它盖住的模态层。
pub fn stacks_above(node: &Node) -> bool {
    node.style.z_index.unwrap_or(0) > 0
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
    let stroke = node.style.border_width.max(0.0);
    let edges = node.style.border_edges;
    let left = stroke.max(edges.left);
    let top = stroke.max(edges.top);
    let right = stroke.max(edges.right);
    let bottom = stroke.max(edges.bottom);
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

fn walk(
    tree: &Tree,
    layout: &VLayout,
    font: &mut FontSystem,
    id: u32,
    alpha: f32,
    clip: Option<[f32; 4]>,
    out: &mut Painted,
    raised: &mut Vec<Raised>,
    form: Option<&FormPaint>,
) {
    let Some(node) = tree.get(id) else { return };
    let Some(rect) = layout.rects.get(&id) else { return };
    // 零尺寸盒子自身不可见（vueuc 的 v-binder 定位壳就是 height:0），但 CSS
    // 的 overflow 默认可见——绝对定位的后代仍会溢出它照常绘制。只跳过自身
    // 盒面，不能连子树一起剪掉（浮层内容全挂在这类壳下面）。
    let self_paint = rect.w > 0.0 && rect.h > 0.0;
    let alpha = alpha * node.style.opacity.unwrap_or(1.0);
    let stroke = node.style.border_width.max(0.0).min(rect.w.min(rect.h) / 2.0);
    let edges = node.style.border_edges;
    let radius = node.style.border_radius;
    let classes = node.prop("class").unwrap_or("");
    let has_class = |name: &str| classes.split_whitespace().any(|class| class == name);
    // 浮层投影**只认样式声明**：CSS 的 `box-shadow`（经 native-styles.tbl）与宿主
    // 合成浮层在 `sheet.rs` 里镜像的同一条声明。此前这里有一条按 class 硬编码的
    // 「手写光晕」兜底，等于同一个高度声明了两次、且绕开 DPI 缩放——已随 §14 的
    // 解析式阴影一并删除，`.menu-popup` 的阴影改由 sheet.rs 提供。
    if self_paint {
        for sh in node.style.box_shadow.iter().rev() {
            if !sh.inset {
                push_shadow(out, *rect, radius, sh, alpha);
            }
        }
    }
    // 背景先画、边框后画（CSS 绘制顺序）。旧实现顺序相反且用「整块填边框色 +
    // 背景内缩覆盖」模拟边框：`background:transparent` 的元素没有覆盖层，整块
    // 变成边框色（查找面板「＋ 添加条件」渲染成灰条的真因，见 §15）。
    if self_paint && let Some(mut c) = node.style.background {
        c[3] *= alpha;
        // `background:transparent` 不必产出实例（alpha 0 的实例对混合无影响）。
        if c[3] > 0.0 {
            let (x, y, w, h) = if stroke > 0.0 && node.style.border_color.is_some() {
                (rect.x + stroke, rect.y + stroke, rect.w - stroke * 2.0, rect.h - stroke * 2.0)
            } else { (rect.x, rect.y, rect.w, rect.h) };
            if has_class("modal-footer") && node.parent.and_then(|parent| tree.get(parent)).is_some_and(|parent| {
                parent.prop("class").unwrap_or("").split_whitespace().any(|class| class == "modal")
            }) {
                let bottom_radius = node.parent.and_then(|parent| tree.get(parent))
                    .map(|parent| parent.style.border_radius - parent.style.border_width).unwrap_or(0.0).max(0.0);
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
    if stroke > 0.0 {
        if let Some(mut c) = node.style.border_color {
            c[3] *= alpha;
            if c[3] > 0.0 {
                out.order.push(PaintOp::Quad(out.quads.len()));
                out.quads.push(QuadInstance::ring(rect.x, rect.y, rect.w, rect.h, radius, stroke, c));
            }
        }
    }

    if stroke == 0.0 {
        if let Some(mut c) = node.style.border_color {
            c[3] *= alpha;
            for (x, y, w, h) in [
                (rect.x, rect.y, rect.w, edges.top),
                (rect.x, rect.y + rect.h - edges.bottom, rect.w, edges.bottom),
                (rect.x, rect.y, edges.left, rect.h),
                (rect.x + rect.w - edges.right, rect.y, edges.right, rect.h),
            ] {
                if w > 0.0 && h > 0.0 { out.order.push(PaintOp::Quad(out.quads.len())); out.quads.push(QuadInstance::solid(x, y, w, h, c)); }
            }
        }
    }
    if node.tag == "svg" {
        let start = out.quads.len();
        crate::vline::svg::paint_svg(tree, id, *rect, alpha, &mut out.quads);
        out.order.extend((start..out.quads.len()).map(PaintOp::Quad));
    }

    // 第十一批：`<img>` → 图像层实例。尺寸由 `tree` 解析期给出（内禀尺寸或
    // width/height 属性/CSS），解码在后台线程（`render::image`），**未解码完的
    // 图本帧缺席**——与浏览器「到图才显示、到货即重排」一致。目标盒取内容盒
    // （CSS 的替换元素内容画在 content box 里），默认 `object-fit: fill` 语义
    // = 拉伸填满该盒（其余 fit 取值未实现）。
    if node.tag == "img" {
        if let Some(src) = node.prop("src") {
            let content_x = rect.x + node.style.padding.left + stroke;
            let content_y = rect.y + node.style.padding.top + stroke;
            let content_w = (rect.w
                - node.style.padding.left
                - node.style.padding.right
                - 2.0 * stroke)
                .max(0.0);
            let content_h = (rect.h
                - node.style.padding.top
                - node.style.padding.bottom
                - 2.0 * stroke)
                .max(0.0);
            if !src.is_empty() && content_w > 0.0 && content_h > 0.0 && alpha > 0.0 {
                out.order.push(PaintOp::Image(out.images.len()));
                out.images.push(ImageDraw {
                    src: src.to_string(),
                    rect: [content_x, content_y, content_w, content_h],
                    alpha,
                });
            }
        }
    }

    // M3.3-lite：input/textarea 的值面（原生控件不产生文本子节点）。
    // 值经 JS `__inputValue` 同步；焦点框另画 caret / IME 组合段。
    if node.tag == "input" || node.tag == "textarea" {
        if node.tag == "input" && node.prop("type") == Some("range") {
            paint_range(node, *rect, stroke, out);
        } else {
            paint_input(id, node, *rect, stroke, alpha, clip, font, form, out);
        }
    }

    // M3.2：select 右侧下拉箭头（原生控件由 UA 画，本渲染器无伪元素可用，
    // 直接补一个 ▾ 字形；宽度已在布局 measure 里预留 font_size*0.9）。
    if node.tag == "select" {
        let font_size = node.style.font_size.unwrap_or(DEFAULT_FONT_SIZE).max(1.0);
        let line_height = node.style.line_height.unwrap_or(font_size * 1.4).max(font_size);
        let mut color = node.style.color.unwrap_or(DEFAULT_TEXT);
        color[3] *= alpha;
        let family = node.style.font_family.clone().unwrap_or_default();
        let content_h = (rect.h - node.style.padding.top - node.style.padding.bottom - 2.0 * stroke).max(0.0);
        let origin_x = rect.x + rect.w - stroke - node.style.padding.right - font_size * 0.8;
        let origin_y = rect.y + node.style.padding.top + stroke + ((content_h - line_height) / 2.0).max(0.0);
        out.order.push(PaintOp::Text(out.texts.len()));
        out.texts.push(TextDraw {
            text: "▾".to_string(),
            origin: [origin_x, origin_y],
            color,
            font_size,
            line_height,
            bold: false,
            family,
        });
    }

    if node.kind != Kind::Comment
        && !node.text.is_empty()
        && node.tag != "input"
        && node.tag != "textarea"
    {
        let font_size = node.style.font_size.unwrap_or(DEFAULT_FONT_SIZE).max(1.0);
        let line_height = node.style.line_height.unwrap_or(font_size * 1.4).max(font_size);
        let mut color = node.style.color.unwrap_or(DEFAULT_TEXT);
        color[3] *= alpha;
        let bold = node.style.bold;
        // A.31：字体族（含继承）——渲染与测量必须用同一份，否则换字体后
        // 居中/右对齐会按旧字形宽度算偏移，文字跑到框外
        let family = node.style.font_family.clone().unwrap_or_default();
        let content_x = rect.x + node.style.padding.left + stroke;
        let content_y = rect.y + node.style.padding.top + stroke;
        let content_w = (rect.w - node.style.padding.left - node.style.padding.right - 2.0 * stroke).max(0.0);
        let content_h = (rect.h - node.style.padding.top - node.style.padding.bottom - 2.0 * stroke).max(0.0);
        if content_w > 0.0 && content_h > 0.0 {
            let mut buffer = Buffer::new(font, Metrics::new(font_size, line_height));
            // 血训（R1-F）：绘制可用宽必须**略宽于测得的行宽**，否则测量与绘制
            // 的取整差会让 cosmo 在临界处折行（实测 title='CrabPad' 测宽 51.05px，
            // rect 宽 51.0px → 绘制按 51.0 折行，渲染成 'Crab' + 换行）。
            // 加 1px 容差：文本节点的 rect 宽本就是测量结果，不该再被当作硬约束；
            // 需要真正换行的容器（段落文本）由 Node 自身多行测量给出高，不受影响。
            buffer.set_size(Some(content_w + 1.0), None);
            buffer.set_text(&node.text, &attrs_of(bold, &family), Shaping::Advanced, None);
            buffer.shape_until_scroll(font, false);
            let runs: Vec<(String, f32)> = buffer.layout_runs().filter_map(|run| {
                let start = run.glyphs.iter().map(|g| g.start).min()?;
                let end = run.glyphs.iter().map(|g| g.end).max()?;
                run.text.get(start..end).map(|s| (s.to_string(), run.line_w))
            }).collect();
            let text_height = runs.len() as f32 * line_height;
            let origin_y = content_y + ((content_h - text_height) / 2.0).max(0.0);
            for (row, (text, width)) in runs.into_iter().enumerate() {
                if row as f32 * line_height >= content_h { break; }
                let origin_x = match node.style.text_align.unwrap_or(TextAlign::Left) {
                    TextAlign::Left => content_x,
                    TextAlign::Center => content_x + ((content_w - width) / 2.0).max(0.0),
                    TextAlign::Right => content_x + (content_w - width).max(0.0),
                };
                out.order.push(PaintOp::Text(out.texts.len())); out.texts.push(TextDraw { text, origin: [origin_x, origin_y + row as f32 * line_height], color, font_size, line_height, bold, family: family.clone() });
            }
        }
    }

    // A3.3：子内容按本节点 overflow 收窄裁剪区。自身背景/文本已按父级裁剪
    // 画完（CSS 的 overflow 只裁内容，不裁自己的 border/background）。
    let child_clip = child_clip_rect(node, *rect, clip);
    let empty = child_clip.is_some_and(|c| c[2] <= 0.0 || c[3] <= 0.0);
    if empty {
        return;
    }
    let clipped = child_clip != clip;
    if clipped {
        out.order.push(PaintOp::Clip(child_clip));
    }
    // 热修 §3（真机「菜单弹窗不在最前端」根因）：**兄弟级排序救不了跨子树遮挡**。
    // 菜单面板（naive `.n-dropdown`，经 vueuc follower 的行内 `z-index` 浮起）挂在
    // `.menubar` 带内，标签栏与编辑区在**另一棵子树**里且自带不透明底色——两棵子树在
    // 更高层相遇，整张菜单被后声明的带盖住（探针实证：面板 rect 与全部菜单行都在树里、
    // 文本都进了绘制表，像素却糊在标签栏带底下。面板在 `.meeting-mode`(z30) 之下同一根因）
    // 规则：正 z-index 的子树**脱离父级**摘进 `raised`，等全帧画完再按
    // (z, 声明序) 统一压顶——CSS stacking 的单层近似（不建完整层叠上下文树）。
    // 其余仍是 CSS 近似：负 z-index < 常规流 < 绝对定位；同层按树序（稳定）。
    let mut kids: Vec<(u8, i32, usize, u32)> = Vec::new();
    for (i, &c) in node.children.iter().enumerate() {
        let Some(child) = tree.get(c) else {
            kids.push((1, 0, i, c));
            continue;
        };
        let z = child.style.z_index.unwrap_or(0);
        if stacks_above(child) {
            raised.push(Raised {
                z,
                seq: out.order.len(),
                id: c,
                alpha,
                clip: child_clip,
            });
            continue;
        }
        kids.push(if z < 0 {
            (0u8, z, i, c)
        } else if child.style.position == Some(PositionKind::Absolute) {
            (2u8, 0, i, c)
        } else {
            (1u8, 0, i, c)
        });
    }
    kids.sort_by_key(|&(layer, z, i, _)| (layer, z, i));
    for (_, _, _, c) in kids {
        walk(tree, layout, font, c, alpha, child_clip, out, raised, form);
    }
    if clipped {
        out.order.push(PaintOp::Clip(clip));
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

/// input/textarea 的单行值面绘制（M3.3-lite）。
///
/// 值来源 = 焦点编辑态（宿主权威）或 `__inputValue`（JS 每次 take 同步）；
/// 空值回落 `placeholder`（降低不透明度以区分）。文本按内容盒裁剪，焦点态
/// 以 caret 为锚做横向卷动（长路径/长正则不把 caret 推出可视区）。
fn paint_input(
    id: u32,
    node: &Node,
    rect: AbsRect,
    stroke: f32,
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
    let display = if placeholder {
        node.prop("placeholder").unwrap_or("")
    } else {
        raw
    };
    if display.is_empty() && focused.is_none() {
        return;
    }
    let font_size = node.style.font_size.unwrap_or(DEFAULT_FONT_SIZE).max(1.0);
    let line_height = node.style.line_height.unwrap_or(font_size * 1.4).max(font_size);
    let mut color = node.style.color.unwrap_or(DEFAULT_TEXT);
    // 占位符：同一前景色降 alpha（各主题下均 ≥4.5:1；灰色常量会在深色底座失配）
    if placeholder {
        color[3] *= 0.62;
    }
    color[3] *= alpha;
    let family = node.style.font_family.clone().unwrap_or_default();
    let content_x = rect.x + node.style.padding.left + stroke;
    let content_y = rect.y + node.style.padding.top + stroke;
    let content_w = (rect.w - node.style.padding.left - node.style.padding.right - 2.0 * stroke)
        .max(0.0);
    let content_h = (rect.h - node.style.padding.top - node.style.padding.bottom - 2.0 * stroke)
        .max(0.0);
    if content_w <= 0.0 || content_h <= 0.0 {
        return;
    }
    let full_w = crate::view::caret_x_family(
        font,
        display,
        display.len(),
        0.0,
        font_size,
        line_height,
        &family,
    );
    // caret 锚定的横向卷动：只让左侧溢出（右侧由内容盒裁剪兜底）
    let (mut caret_w, mut scroll) = (0.0f32, 0.0f32);
    if let Some(f) = focused {
        caret_w = crate::view::caret_x_family(
            font,
            f.text,
            f.caret.min(f.text.len()),
            0.0,
            font_size,
            line_height,
            &family,
        );
        if caret_w > content_w - 2.0 {
            scroll = caret_w - (content_w - 2.0);
        }
    }
    let clipped = full_w > content_w || scroll > 0.0;
    if clipped {
        out.order.push(PaintOp::Clip(Some([
            content_x,
            rect.y + stroke,
            content_w,
            (rect.h - 2.0 * stroke).max(0.0),
        ])));
    }
    let origin_y = content_y + ((content_h - line_height) / 2.0).max(0.0);
    if !display.is_empty() {
        out.order.push(PaintOp::Text(out.texts.len()));
        out.texts.push(TextDraw {
            text: display.to_string(),
            origin: [content_x - scroll, origin_y],
            color,
            font_size,
            line_height,
            bold: node.style.bold,
            family: family.clone(),
        });
    }
    if let Some(f) = focused {
        // IME 组合段：画在 caret 处（不重排后续文本，近似浏览器 preedit 观感）
        if !f.preedit.is_empty() {
            out.order.push(PaintOp::Text(out.texts.len()));
            out.texts.push(TextDraw {
                text: f.preedit.to_string(),
                origin: [content_x - scroll + caret_w, origin_y],
                color,
                font_size,
                line_height,
                bold: node.style.bold,
                family: family.clone(),
            });
        }
        if f.caret_on {
            let caret_h = line_height.min(content_h).max(1.0);
            let caret_x = content_x - scroll + caret_w;
            out.order.push(PaintOp::Quad(out.quads.len()));
            out.quads.push(QuadInstance::solid(
                caret_x,
                content_y + ((content_h - caret_h) / 2.0).max(0.0),
                2.0,
                caret_h,
                [color[0], color[1], color[2], alpha.max(0.9)],
            ));
        }
    }
    if clipped {
        out.order.push(PaintOp::Clip(clip));
    }
}

/// CSS `box-shadow`（非 inset）→ **一个**解析式模糊阴影 quad。
///
/// 真矩形 = 元素矩形平移 `(x,y)` 再四边外扩 `spread`；quad 再外扩 `pad` 留出衰减
/// 余量，着色器按 `pad` 反推真矩形。旧实现把 `blur` 摊成 4 层**实心**同心圆角矩形，
/// 200% DPI 下每层 ~12px 宽的硬台阶清晰可见——用户反馈的「弹窗背景太多层次、太丑」
/// 正是这几圈台阶，CSS 自始至终只声明了一条阴影。
fn push_shadow(out: &mut Painted, rect: AbsRect, radius: f32, sh: &BoxShadow, alpha: f32) {
    let blur = sh.blur.max(0.0);
    let spread = sh.spread.max(0.0);
    // 至少留 1px 余量：blur=0 的硬阴影在着色器里也有 0.5px 抗锯齿斜坡。
    let pad = blur.max(1.0);
    let mut color = sh.color;
    color[3] *= alpha;
    if color[3] <= 0.0 {
        return;
    }
    let grow = spread + pad;
    out.order.push(PaintOp::Quad(out.quads.len()));
    out.quads.push(QuadInstance::shadow(
        rect.x + sh.x - grow,
        rect.y + sh.y - grow,
        rect.w + grow * 2.0,
        rect.h + grow * 2.0,
        radius + spread,
        blur,
        pad,
        color,
    ));
}

/// A.31：`cosmic_text::Attrs` 构造（族列表取首个可用项——见 `render::scene::attrs_for`）。
/// `pub(crate)`：布局测量必须与绘制同源（`vline::layout` 的 measure 闭包）。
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
        let mut tree = Tree::new();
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
        let mut tree = Tree::new();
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

    #[test]
    fn stacks_above_only_positive_z_index() {
        let tree = stacking_tree();
        assert!(stacks_above(tree.get(3).unwrap()), "z-index:60 → 提升");
        assert!(!stacks_above(tree.get(2).unwrap()), "无 z-index → 不提升");
        assert!(
            !stacks_above(tree.get(4).unwrap()),
            "不透明后带没有 z → 不参与提升（它靠文档序盖住前面的兄弟）"
        );
        // 负 z-index 属常规流之下（CSS 近似），同样不得摘出
        let mut neg = tree.get(4).unwrap().clone();
        neg.style.z_index = Some(-1);
        assert!(!stacks_above(&neg), "z-index:-1 → 不提升");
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
        let mut tree = Tree::new();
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
            let mut tree = Tree::new();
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

    #[test]
    fn paint_order_keeps_overlay_above_prior_text() {
        let mut tree = Tree::new();
        tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fspan\x1es\x1f2\x1f底层文字\x1ey\x1f2\x1fheight\x1f30px\x1ei\x1f3\x1f1\x1f-\x1ec\x1f3\x1fdiv\x1ep\x1f3\x1fclass\x1fmsgbox-overlay"));
        tree.resolve_native_styles(crate::vline::sheet::ThemeKind::Light, 360.0, 240.0);
        let layout = VLayout::build(&tree, 360.0, 240.0).unwrap();
        let painted = paint(&tree, &layout, &mut FontSystem::new());
        let label = painted.order.iter().position(|op| matches!(op, PaintOp::Text(i) if painted.texts[*i].text == "底层文字")).unwrap();
        let overlay = painted.order.iter().position(|op| matches!(op, PaintOp::Quad(i) if painted.quads[*i].color[3] == 0.36)).unwrap();
        assert!(overlay > label, "modal overlay must cover content painted earlier");
    }

    #[test]
    fn overflow_clip_uses_padding_box_and_resets_after_subtree() {
        let mut tree = Tree::new();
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
        let mut tree = Tree::new();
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
        let mut tree = Tree::new();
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
        let mut tree = Tree::new();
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
        let mut tree = Tree::new();
        tree.replay(&parse_ops(
            "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fdiv\x1ey\x1f2\x1fwidth\x1f100px\x1ey\x1f2\x1fheight\x1f50px\x1ey\x1f2\x1fborder-radius\x1f4px\x1ey\x1f2\x1fbackground\x1f#ffffff\x1ey\x1f2\x1fbox-shadow\x1f0 8px 24px rgba(0,0,0,0.5)",
        ));
        let layout = VLayout::build(&tree, 200.0, 200.0).unwrap();
        let p = paint(&tree, &layout, &mut FontSystem::new());
        assert_eq!(p.quads.len(), 2, "一条阴影 = 一个解析式 quad + 一个背景（旧近似是 4 层台阶）");
        let sh = &p.quads[0];
        assert_eq!(sh.rect, [-24.0, -16.0, 148.0, 98.0], "真矩形平移 y=8 后四边外扩 blur=24");
        assert_eq!(sh.color, [0.0, 0.0, 0.0, 0.5], "满 alpha 交给着色器做空间衰减，不再按层摊薄");
        assert_eq!(sh.uv, [-3.0, 4.0, 24.0, 24.0], "shape = (阴影模式, 真矩形圆角, blur, pad)");
        assert_eq!(p.quads[1].color, [1.0, 1.0, 1.0, 1.0], "背景在阴影之后绘制");
        assert_eq!(p.order[1], PaintOp::Quad(1));
    }

    #[test]
    fn box_shadow_spread_grows_the_true_rect_not_the_falloff() {
        // spread 与 blur 都会外扩 quad，但只有 blur 是衰减余量：着色器按 pad 反推
        // 的「真矩形」必须已经含 spread，否则 spread 越大阴影反而越细。
        let mut tree = Tree::new();
        tree.replay(&parse_ops(
            "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fdiv\x1ey\x1f2\x1fwidth\x1f100px\x1ey\x1f2\x1fheight\x1f50px\x1ey\x1f2\x1fborder-radius\x1f4px\x1ey\x1f2\x1fbox-shadow\x1f0 0 20px 6px rgba(0,0,0,0.5)",
        ));
        let layout = VLayout::build(&tree, 200.0, 200.0).unwrap();
        let p = paint(&tree, &layout, &mut FontSystem::new());
        let sh = p.quads.iter().find(|q| q.uv[0] == -3.0).expect("阴影 quad");
        assert_eq!(sh.rect, [-26.0, -26.0, 152.0, 102.0], "外扩 = spread 6 + pad 20");
        assert_eq!(sh.uv[1], 10.0, "真矩形圆角随 spread 一起长大：4 + 6");
        assert_eq!([sh.uv[2], sh.uv[3]], [20.0, 20.0], "pad 只吃 blur，不吃 spread");
    }

    #[test]
    fn native_paint_consumes_border_radius_and_opacity() {
        let mut tree = Tree::new();
        tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fbutton\x1ep\x1f2\x1fclass\x1fbtn danger\x1es\x1f2\x1f确定\x1ey\x1f2\x1fopacity\x1f0.5"));
        tree.resolve_native_styles(crate::vline::sheet::ThemeKind::Light, 200.0, 100.0);
        let layout = VLayout::build(&tree, 200.0, 100.0).unwrap();
        let p = paint(&tree, &layout, &mut FontSystem::new());
        assert!(p.quads.iter().any(|q| q.uv[0] == -1.0 && q.uv[1] == 5.0), "背景圆角 = 外半径 - 边框宽");
        assert!(p.quads.iter().any(|q| q.uv[0] == -4.0 && q.uv[1] == 6.0 && q.uv[2] == 1.0), "边框 = 解析式环（外半径 6 / 宽 1）");
        assert!(p.quads.iter().any(|q| q.color[0] == 1.0 && q.color[3] == 0.5), "background opacity");
        assert_eq!(p.texts[0].color[3], 0.5);
    }

    /// §15 回归：`background:transparent` + `border:1px` 只能画出一圈边框。
    /// 旧实现「整块填边框色 + 背景内缩覆盖」在透明背景下没有覆盖层，整块变灰条
    /// （查找面板「＋ 添加条件」的真机症状）。原样类 `.find-add` 已随组件改用
    /// naive 删除，改用行内声明直接钉住 paint 行为。
    #[test]
    fn transparent_background_with_border_paints_only_ring() {
        let mut tree = Tree::new();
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
        let mut tree = Tree::new();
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
        let mut tree = Tree::new();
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
        let mut tree = Tree::new();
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
        let mut tree = Tree::new();
        tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fsvg\x1ep\x1f2\x1fwidth\x1f48\x1ep\x1f2\x1fheight\x1f48\x1ep\x1f2\x1fviewBox\x1f0 0 24 24\x1ep\x1f2\x1ffill\x1fnone\x1ep\x1f2\x1fstroke\x1fcurrentColor\x1ep\x1f2\x1fstroke-width\x1f2\x1ep\x1f2\x1finnerHTML\x1f<path d=\"M4 4H20V20H4Z\"/>\x1ey\x1f2\x1fcolor\x1f#61afef"));
        tree.resolve_native_styles(crate::vline::sheet::ThemeKind::Light, 200.0, 100.0);
        let layout = VLayout::build(&tree, 200.0, 100.0).unwrap();
        let p = paint(&tree, &layout, &mut FontSystem::new());
        assert!(p.quads.len() >= 4, "each SVG path segment must produce a native stroke");
        assert!(p.quads.iter().skip(1).all(|q| q.uv[0] == -2.0 && q.color[2] > 0.9 && q.rect[2] > 0.0 && q.rect[3] > 0.0));
    }

    #[test]
    fn empty_tree_paints_nothing() {
        let tree = Tree::new();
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
        let mut tree = Tree::new();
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
        let mut tree = Tree::new();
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
        assert!((base.images[0].alpha - 0.5).abs() < 1e-6, "父级 opacity 需乘进 alpha");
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
}

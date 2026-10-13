//! Taffy 0.14 布局集成：控件树 → taffy 节点 → compute_layout → 绝对 rects。
//!
//! 约定：taffy layout 的 location 是相对父 content box（含 padding 后）；
//! 本模块 DFS 累加得到绝对像素 rects（相对根 viewport），供 paint/事件回流用。

use std::collections::HashMap;
use cosmic_text::{Attrs, Buffer, FontSystem, Metrics, Shaping, Weight};
use taffy::prelude::*;
use taffy::{AvailableSpace, TaffyTree};

use crate::vline::style::{self, ContentAlign, FlexDir, ItemsAlign, Style};
use crate::vline::tree::Tree;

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
                    if node.text.is_empty() { return Size::ZERO; }
                    let size = node.style.font_size.unwrap_or(13.0).max(1.0);
                    let line = node.style.line_height.unwrap_or(size * 1.4).max(size);
                    let width = known.width.or_else(|| match available.width {
                        AvailableSpace::Definite(w) => Some(w),
                        _ => None,
                    });
                    let mut buffer = Buffer::new(&mut font_ref, Metrics::new(size, line));
                    buffer.set_size(width.filter(|w| *w > 0.0), None);
                    buffer.set_text(&node.text, &Attrs::new().weight(if node.style.bold { Weight::BOLD } else { Weight::NORMAL }), Shaping::Advanced, None);
                    buffer.shape_until_scroll(&mut font_ref, false);
                    let (mut max_width, mut rows) = (0.0_f32, 0usize);
                    for run in buffer.layout_runs() { max_width = max_width.max(run.line_w); rows += 1; }
                    Size { width: max_width.ceil() + 1.0, height: rows.max(1) as f32 * line }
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
        fn dfs(
            tree: &Tree,
            rects: &HashMap<u32, AbsRect>,
            id: u32,
            x: f32,
            y: f32,
        ) -> Hit {
            let Some(node) = tree.get(id) else { return Hit::Miss };
            let inside = rects.get(&id).is_some_and(|r| r.contains(x, y));
            if !inside { return Hit::Miss; }
            if node.prop("disabled") == Some("true") { return Hit::Blocked; }
            for &child in node.children.iter().rev() {
                match dfs(tree, rects, child, x, y) {
                    Hit::Miss => {},
                    hit => return hit,
                }
            }
            if node.clickable { return Hit::Target(id); }
            if node.prop("role") == Some("dialog") { return Hit::Blocked; }
            Hit::Miss
        }
        let root = tree.root?;
        match dfs(tree, &self.rects, root, x, y) {
            Hit::Target(id) => Some(id),
            Hit::Blocked | Hit::Miss => None,
        }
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
}

// ── 内部辅助 ──

fn create_nodes(
    taffy: &mut TaffyTree<u32>,
    tree: &Tree,
    id: u32,
    map: &mut HashMap<u32, NodeId>,
) -> Option<NodeId> {
    let node = tree.get(id)?;
    let style = to_taffy_style(&node.style);
    let tid = taffy.new_leaf_with_context(style, id).ok()?;
    map.insert(id, tid);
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
    let tid = map[&id];
    if !node.children.is_empty() {
        let cids: Vec<NodeId> = node.children.iter().map(|c| map[c]).collect();
        taffy.set_children(tid, &cids).ok()?;
    }
    for &c in &node.children {
        set_children(taffy, tree, c, map)?;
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

fn to_taffy_style(s: &Style) -> taffy::Style {
    use taffy::{
        AlignItems, Display, FlexDirection, JustifyContent, LengthPercentage,
        LengthPercentageAuto,
    };
    taffy::Style {
        display: Display::Flex,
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
        // align-self:flex-end（浮层右锚；控件层无绝对定位时的等价表达）
        align_self: if s.align_self_end {
            Some(taffy::AlignSelf::FLEX_END)
        } else {
            None
        },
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
    fn non_clickable_node_not_hit() {
        let raw = "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fpanel\x1ey\x1f2\x1fwidth\x1f800px\x1ey\x1f2\x1fheight\x1f600px";
        let mut tree = Tree::new();
        tree.replay(&parse_ops(raw));
        let layout = VLayout::build(&tree, 800.0, 600.0).expect("layout");
        assert_eq!(layout.hit_test(&tree, 400.0, 300.0), None,
            "无 onClick 的节点不得命中");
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

    /// 空树 → None
    #[test]
    fn empty_tree_returns_none() {
        let tree = Tree::new();
        assert!(VLayout::build(&tree, 800.0, 600.0).is_none());
    }
}

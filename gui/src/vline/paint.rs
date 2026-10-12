//! 布局结果 → 绘制资产：背景矩形（QuadInstance）+ 文本（TextDraw → LineSpec）。
//!
//! 纯函数（不持有 GPU 状态）：输入 Tree + VLayout + FontSystem（仅文本宽度测量），
//! 输出 Scene 消费前的两种资产。调用方（main.rs）负责 set_background/set_lines。

use cosmic_text::{Attrs, Buffer, FontSystem, Metrics, Shaping, Weight};

use crate::render::QuadInstance;
use crate::vline::layout::VLayout;
use crate::vline::style::TextAlign;
use crate::vline::tree::{Kind, Tree};

/// 文本绘制项（自持 String——Scene::set_lines 需要借用，转换在调用方）
#[derive(Clone, Debug)]
pub struct TextDraw {
    pub text: String,
    pub origin: [f32; 2],
    pub color: [f32; 4],
    pub font_size: f32,
    pub line_height: f32,
    pub bold: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaintOp { Quad(usize), Text(usize) }

#[derive(Clone, Debug, Default)]
pub struct Painted {
    pub quads: Vec<QuadInstance>,
    pub texts: Vec<TextDraw>,
    pub order: Vec<PaintOp>,
}


/// 默认文本样式（无 style.color / font-size 时的兜底）
pub const DEFAULT_TEXT: [f32; 4] = [0.85, 0.87, 0.92, 1.0];
pub const DEFAULT_FONT_SIZE: f32 = 24.0;

/// 背景/文本都按 DFS 先序收集（父在前 → 子盖在父上，天然 z-order）。
/// `bold` 仅兜底入参（node.style.bold 优先）。
pub fn paint(tree: &Tree, layout: &VLayout, font: &mut FontSystem) -> Painted {
    let mut out = Painted::default();
    let Some(root) = tree.root else { return out };
    walk(tree, layout, font, root, 1.0, &mut out);
    out
}

fn walk(tree: &Tree, layout: &VLayout, font: &mut FontSystem, id: u32, alpha: f32, out: &mut Painted) {
    let Some(node) = tree.get(id) else { return };
    let Some(rect) = layout.rects.get(&id) else { return };
    if rect.w <= 0.0 || rect.h <= 0.0 { return; }
    let alpha = alpha * node.style.opacity.unwrap_or(1.0);
    let stroke = node.style.border_width.max(0.0).min(rect.w.min(rect.h) / 2.0);
    let edges = node.style.border_edges;
    let radius = node.style.border_radius;
    let classes = node.prop("class").unwrap_or("");
    let has_class = |name: &str| classes.split_whitespace().any(|class| class == name);
    if has_class("modal") || has_class("msgbox") || has_class("menu-popup") {
        for (spread, opacity) in [(18.0, 0.04), (11.0, 0.08), (5.0, 0.12)] {
            out.order.push(PaintOp::Quad(out.quads.len()));
            out.quads.push(QuadInstance::rounded(
                rect.x - spread, rect.y - spread / 2.0,
                rect.w + 2.0 * spread, rect.h + spread * 1.5,
                radius + spread, [0.0, 0.0, 0.0, opacity * alpha],
            ));
        }
    }
    if stroke > 0.0 {
        if let Some(mut c) = node.style.border_color {
            c[3] *= alpha;
            out.order.push(PaintOp::Quad(out.quads.len())); out.quads.push(QuadInstance::rounded(rect.x, rect.y, rect.w, rect.h, radius, c));
        }
    }
    if let Some(mut c) = node.style.background {
        c[3] *= alpha;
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

    if node.kind != Kind::Comment && !node.text.is_empty() {
        let font_size = node.style.font_size.unwrap_or(DEFAULT_FONT_SIZE).max(1.0);
        let line_height = node.style.line_height.unwrap_or(font_size * 1.4).max(font_size);
        let mut color = node.style.color.unwrap_or(DEFAULT_TEXT);
        color[3] *= alpha;
        let bold = node.style.bold;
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
            buffer.set_text(&node.text, &Attrs::new().weight(if bold { Weight::BOLD } else { Weight::NORMAL }), Shaping::Advanced, None);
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
                out.order.push(PaintOp::Text(out.texts.len())); out.texts.push(TextDraw { text, origin: [origin_x, origin_y + row as f32 * line_height], color, font_size, line_height, bold });
            }
        }
    }

    for &c in &node.children {
        walk(tree, layout, font, c, alpha, out);
    }
}

/// 文本像素宽度（居中/右对齐用）——MVP 直接 shape 一次（场景行少，成本可忽略）
pub fn measure_text_width(
    font: &mut FontSystem,
    text: &str,
    font_size: f32,
    bold: bool,
) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let mut buf = Buffer::new(font, Metrics::new(font_size, font_size * 1.4));
    buf.set_size(Some(1.0e6), Some(font_size * 1.4));
    buf.set_text(
        text,
        &Attrs::new().weight(if bold { Weight::BOLD } else { Weight::NORMAL }),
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
    fn native_paint_consumes_border_radius_and_opacity() {
        let mut tree = Tree::new();
        tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fbutton\x1ep\x1f2\x1fclass\x1fbtn danger\x1es\x1f2\x1f确定\x1ey\x1f2\x1fopacity\x1f0.5"));
        tree.resolve_native_styles(crate::vline::sheet::ThemeKind::Light, 200.0, 100.0);
        let layout = VLayout::build(&tree, 200.0, 100.0).unwrap();
        let p = paint(&tree, &layout, &mut FontSystem::new());
        assert!(p.quads.iter().any(|q| q.uv[0] == -1.0 && q.uv[1] == 6.0), "rounded button asset");
        assert!(p.quads.iter().any(|q| q.color[0] == 1.0 && q.color[3] == 0.5), "background opacity");
        assert_eq!(p.texts[0].color[3], 0.5);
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
}

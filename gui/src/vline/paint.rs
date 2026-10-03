//! 布局结果 → 绘制资产：背景矩形（QuadInstance）+ 文本（TextDraw → LineSpec）。
//!
//! 纯函数（不持有 GPU 状态）：输入 Tree + VLayout + FontSystem（仅文本宽度测量），
//! 输出 Scene 消费前的两种资产。调用方（main.rs）负责 set_background/set_lines。

use cosmic_text::{Attrs, Buffer, FontSystem, Metrics, Shaping, Weight};

use crate::render::QuadInstance;
use crate::vline::layout::VLayout;
use crate::vline::style::{TextAlign};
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

#[derive(Clone, Debug, Default)]
pub struct Painted {
    pub quads: Vec<QuadInstance>,
    pub texts: Vec<TextDraw>,
}

/// 默认文本样式（无 style.color / font-size 时的兜底）
pub const DEFAULT_TEXT: [f32; 4] = [0.85, 0.87, 0.92, 1.0];
pub const DEFAULT_FONT_SIZE: f32 = 24.0;

/// 背景/文本都按 DFS 先序收集（父在前 → 子盖在父上，天然 z-order）。
/// `bold` 仅兜底入参（node.style.bold 优先）。
pub fn paint(tree: &Tree, layout: &VLayout, font: &mut FontSystem) -> Painted {
    let mut out = Painted::default();
    let Some(root) = tree.root else { return out };
    walk(tree, layout, font, root, &mut out);
    out
}

fn walk(tree: &Tree, layout: &VLayout, font: &mut FontSystem, id: u32, out: &mut Painted) {
    let Some(node) = tree.get(id) else { return };
    let Some(rect) = layout.rects.get(&id) else { return };

    // 1. 背景
    if let Some(c) = node.style.background {
        out.quads
            .push(QuadInstance::solid(rect.x, rect.y, rect.w, rect.h, c));
    }

    // 2. 文本（Text 节点与带文本的元素——setElementText 内容）
    if node.kind != Kind::Comment && !node.text.is_empty() {
        let font_size = node.style.font_size.unwrap_or(DEFAULT_FONT_SIZE);
        let line_height = font_size * 1.4;
        let color = node.style.color.unwrap_or(DEFAULT_TEXT);
        let bold = node.style.bold;
        let content_x = rect.x + node.style.padding.left;
        let content_y = rect.y + node.style.padding.top;
        let content_w = (rect.w - node.style.padding.left - node.style.padding.right).max(0.0);
        let content_h = (rect.h - node.style.padding.top - node.style.padding.bottom).max(0.0);

        // 垂直居中（内容区内）
        let origin_y = content_y + ((content_h - line_height) / 2.0).max(0.0);
        // 水平对齐：左/中/右
        let origin_x = match node.style.text_align.unwrap_or(TextAlign::Left) {
            TextAlign::Left => content_x,
            TextAlign::Center => {
                let tw = measure_text_width(font, &node.text, font_size, bold);
                content_x + ((content_w - tw) / 2.0).max(0.0)
            }
            TextAlign::Right => {
                let tw = measure_text_width(font, &node.text, font_size, bold);
                content_x + (content_w - tw).max(0.0)
            }
        };

        out.texts.push(TextDraw {
            text: node.text.clone(),
            origin: [origin_x, origin_y],
            color,
            font_size,
            line_height,
            bold,
        });
    }

    // 3. 子节点
    for &c in &node.children {
        walk(tree, layout, font, c, out);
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

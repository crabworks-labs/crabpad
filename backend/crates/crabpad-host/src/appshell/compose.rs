//! 编辑器视口、层合并和组件帧收敛。布局、绘制、命中沿用同一个解析结果。
use super::*;

mod frame;

pub(super) fn editor_rect_from(tree: &Tree, layout: &VLayout, w: u32, h: u32) -> Option<[f32; 4]> {
    let tabbar = tree.find_by_class("tabbar-row").or_else(|| tree.find_by_tag("tabbar"))?;
    if let Some(split) = tree.find_by_class("editor-split") {
        // AppFull 保活隐藏的 EditorHost。没有可见的主编辑盒就是没有编辑层；
        // 不能用仍然在场的标签栏宽度兜底，否则会画到分屏/全屏预览上。
        let host = subtree_first_with_class(tree, split, "editor-host-split")?;
        let id = subtree_first_with_class(tree, host, "editor-host")?;
        if tree.get(id)?.style.visibility == Some(crate::vline::style::VisibilityKind::Hidden) { return None; }
        let r = layout.visual_rect(id)?;
        let (x, y) = (r.x.max(0.0), r.y.max(0.0));
        let (right, bottom) = ((r.x + r.w).min(w as f32), (r.y + r.h).min(h as f32));
        return (right > x && bottom > y).then_some([x, y, right - x, bottom - y]);
    }
    if tree.find_by_class("app-shell").is_some() { return None; }
    // 旧 chrome 演示档无 EditorHost，保留原三带几何。
    let statusbar = tree.find_by_tag("statusbar").or_else(|| tree.find_by_tag("footer"))?;
    let tr = layout.rects.get(&tabbar)?;
    let sr = layout.rects.get(&statusbar)?;
    let top = tree.find_by_class("editor-stack").and_then(|id| layout.rects.get(&id))
        .map(|r| r.y).unwrap_or(tr.y + tr.h);
    let bottom = sr.y.min(h as f32);
    if bottom <= top { return None; }
    if tr.w <= 0.0 { return None; }
    let x = tr.x.max(0.0);
    let width = tr.w.min(w as f32 - x);
    if width <= 0.0 { return None; }
    Some([x, top, width, bottom - top])
}

fn merge_painted<'a>(
    bg: &mut Vec<QuadInstance>, shadows: &mut Vec<crate::render::ShadowInstance>,
    specs: &mut Vec<LineSpec<'a>>, imgs: &mut Vec<ImageDraw>, order: &mut Vec<SceneDraw>,
    painted: &'a Painted, stage: &mut (usize, usize, usize),
) {
    let (nq, nt, ni) = *stage;
    let ns = shadows.len();
    shadows.extend_from_slice(&painted.shadows);
    for q in &painted.quads { bg.push(*q); }
    for td in &painted.texts {
        specs.push(LineSpec {
            text: &td.text, origin: td.origin, color: td.color, spans: &[], font_size: td.font_size,
            line_height: td.line_height, weight: if td.bold { Weight::BOLD } else { Weight::NORMAL },
            family: &td.family, shaped: td.shaped.as_ref(),
        });
    }
    for im in &painted.images { imgs.push(im.clone()); }
    for op in &painted.order {
        order.push(match *op {
            PaintOp::Quad(i) => SceneDraw::Quad(nq + i as usize),
            PaintOp::Shadow(i) => SceneDraw::Shadow(ns + i),
            PaintOp::PushOpacity(alpha) => SceneDraw::PushOpacity(alpha),
            PaintOp::PopOpacity => SceneDraw::PopOpacity,
            PaintOp::PushTransform(matrix) => SceneDraw::PushTransform(matrix),
            PaintOp::PopTransform => SceneDraw::PopTransform,
            PaintOp::PushRoundedClip(clip) => SceneDraw::PushRoundedClip(clip),
            PaintOp::PopRoundedClip => SceneDraw::PopRoundedClip,
            PaintOp::Text(i) => SceneDraw::Text(nt + i as usize),
            PaintOp::Image(i) => SceneDraw::Image(ni + i as usize),
            PaintOp::Clip(c) => SceneDraw::Clip(c),
        });
    }
    *stage = (bg.len(), specs.len(), imgs.len());
}

pub(super) fn measure(font: &mut FontSystem, text: &str, font_size: f32, line_h: f32, family: &[String]) -> f32 {
    if text.is_empty() { return 0.0; }
    crate::view::caret_x_family(font, text, text.len(), 0.0, font_size, line_h, family)
}

pub(super) fn current_press_target(tree: &crate::vline::Tree, id: u32) -> bool {
    if !crate::input::PointerTracker::connected(tree, id) { return false; }
    tree.ancestors_inclusive(id).into_iter().all(|id| tree.get(id).is_some_and(|node| {
        !["disabled", "hidden", "inert"].iter().any(|key| node.prop(key).is_some_and(|value| value != "false"))
            && node.style.display != Some(crate::vline::style::DisplayKind::None)
    }))
}

/// 一次采样时刻覆盖几何和动画回调；最后一轮失效就不能发布陈旧命中副本。
pub(super) fn settle_component_frame(app: &mut VlineApp, font: &mut FontSystem, theme: ThemeKind,
    viewport: (f32, f32), dpi: f32, vars: &std::collections::HashMap<String, String>,
    pointer: crate::vline::tree::PointerState, now: Option<Instant>,
    scroll_x: &mut HashMap<u32, f32>, scroll_y: &mut HashMap<u32, f32>, ranges: &mut HashMap<u32, ScrollRange>,
) -> Result<(crate::vline::Tree, VLayout), String> {
    let (w, h) = (viewport.0 * dpi, viewport.1 * dpi);
    for _ in 0..8 {
        if app.sync_images() > 0 { continue; }
        let mut scroll = crabpad_runtime::scroll::ScrollState { x: std::mem::take(scroll_x), y: std::mem::take(scroll_y), ..Default::default() };
        let requested = scroll.consume_requests(app.tree_mut(), dpi);
        *scroll_x = scroll.x;
        *scroll_y = scroll.y;
        requested?;
        let mut tree = app.tree().clone();
        if app.resolve_frame_styles(&mut tree, theme, viewport.0, viewport.1, dpi, vars, pointer, now) > 0 { continue; }
        let mut layout = VLayout::build_with_font(&tree, w, h, Some(font)).ok_or_else(|| format!("layout failed frame={w}x{h}"))?;
        *ranges = layout.apply_scroll(&tree, scroll_y);
        layout.apply_scroll_x(&tree, scroll_x);
        if app.has_set_rects() {
            let feedback = app.frame_rects_json_at(&tree, &layout, w, h, dpi, now);
            if app.set_rects(&feedback) > 0 { continue; }
        }
        return Ok((tree, layout));
    }
    Err(format!("component callbacks did not settle after 8 rounds frame={w}x{h}"))
}

type ComposedLayers<'a> = (Vec<QuadInstance>, Vec<crate::render::ShadowInstance>, Vec<LineSpec<'a>>, Vec<ImageDraw>, Vec<SceneDraw>);

/// 常规 chrome → 已知视口内的编辑器 → chrome 浮层 → 宿主 overlay → 诊断 HUD。
pub(super) fn compose_layers<'a>(
    chrome_base: &'a Painted, chrome_floats: &'a Painted, plan: Option<&'a crate::surface::FramePlan>,
    overlay: Option<&'a Painted>, editor: Option<[f32; 4]>, diag: Option<&'a Painted>,
) -> ComposedLayers<'a> {
    let mut bg: Vec<QuadInstance> = Vec::new();
    let mut shadows = Vec::new();
    let mut specs: Vec<LineSpec<'a>> = Vec::new();
    let mut imgs: Vec<ImageDraw> = Vec::new();
    let mut order: Vec<SceneDraw> = Vec::new();
    let mut stage = (0usize, 0usize, 0usize);
    merge_painted(&mut bg, &mut shadows, &mut specs, &mut imgs, &mut order, chrome_base, &mut stage);
    if let (Some(p), Some(ed)) = (plan, editor) {
        let (ex, ey) = (ed[0], ed[1]);
        let nq = bg.len();
        let nt = specs.len();
        for q in &p.bg {
            let mut quad = *q;
            quad.rect[0] += ex;
            quad.rect[1] += ey;
            bg.push(quad);
        }
        for l in p.lines.iter().chain(p.gutter.iter()) {
            specs.push(LineSpec {
                text: &l.text, origin: [l.origin[0] + ex, l.origin[1] + ey], color: l.color,
                spans: &l.spans, font_size: l.font_size, line_height: l.line_height,
                weight: Weight::NORMAL, family: &l.family, shaped: None,
            });
        }
        order.push(SceneDraw::Clip(Some(ed)));
        for i in 0..p.bg.len() { order.push(SceneDraw::Quad(nq + i)); }
        for i in 0..(p.lines.len() + p.gutter.len()) { order.push(SceneDraw::Text(nt + i)); }
        order.push(SceneDraw::Clip(None));
        stage = (bg.len(), specs.len(), imgs.len());
    }
    merge_painted(&mut bg, &mut shadows, &mut specs, &mut imgs, &mut order, chrome_floats, &mut stage);
    if let Some(painted) = overlay { merge_painted(&mut bg, &mut shadows, &mut specs, &mut imgs, &mut order, painted, &mut stage); }
    if let Some(painted) = diag { merge_painted(&mut bg, &mut shadows, &mut specs, &mut imgs, &mut order, painted, &mut stage); }
    (bg, shadows, specs, imgs, order)
}

pub(super) fn frame_rgb(border: [u8; 3], text: [u8; 3]) -> [u8; 3] {
    const K: f32 = 0.45;
    let mix = |b: u8, t: u8| -> u8 { (b as f32 * (1.0 - K) + t as f32 * K).round().clamp(0.0, 255.0) as u8 };
    [mix(border[0], text[0]), mix(border[1], text[1]), mix(border[2], text[2])]
}

pub(super) fn frame_rgb_state(border: [u8; 3], text: [u8; 3], surface: [u8; 3], focused: bool) -> [u8; 3] {
    let frame = frame_rgb(border, text);
    if focused { return frame; }
    const K: f32 = 0.45;
    let mix = |f: u8, s: u8| -> u8 { (f as f32 * (1.0 - K) + s as f32 * K).round().clamp(0.0, 255.0) as u8 };
    [mix(frame[0], surface[0]), mix(frame[1], surface[1]), mix(frame[2], surface[2])]
}

pub(super) fn window_frame_quads(w: f32, h: f32, t: f32, color: [f32; 4]) -> Vec<QuadInstance> {
    if !(w > t * 2.0 && h > t * 2.0) { return Vec::new(); }
    vec![
        QuadInstance::solid(0.0, 0.0, w, t, color),
        QuadInstance::solid(0.0, h - t, w, t, color),
        QuadInstance::solid(0.0, 0.0, t, h, color),
        QuadInstance::solid(w - t, 0.0, t, h, color),
    ]
}

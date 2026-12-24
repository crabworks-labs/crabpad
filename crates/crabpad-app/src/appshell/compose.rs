//! 编辑器视口、层合并和组件帧收敛。布局、绘制、命中沿用同一个解析结果。
use super::*;

mod frame;

pub(super) use crabpad_runtime::compose::{
    drive_frozen_frames, merge_painted, settle_component_frame,
    settle_component_frame_timed, SettleTiming,
};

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ChromeFrameExtra {
    pub form_state: Option<(u32, String, usize, (usize, usize), bool, String, Option<usize>)>,
    pub log_selection: Option<(u32, u64, (u32, usize), (u32, usize))>,
}

pub(super) type ChromeFrameKey = crabpad_runtime::compose::FrameCacheKey<ChromeFrameExtra>;

pub(super) struct ChromeFrameCache {
    pub key: ChromeFrameKey,
    pub base: Painted,
    pub floats: Painted,
    pub editor: Option<[f32; 4]>,
    pub node_count: usize,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_chrome_frame_key(
    chrome: &VlineApp,
    theme: ThemeKind,
    viewport: (u32, u32),
    dpi: f32,
    vars: &std::collections::HashMap<String, String>,
    pointer: crate::vline::tree::PointerState,
    scroll_x: &HashMap<u32, f32>,
    scroll_y: &HashMap<u32, f32>,
    form_state: Option<(u32, String, usize, (usize, usize), bool, String, Option<usize>)>,
    log_selection: Option<(u32, u64, (u32, usize), (u32, usize))>,
) -> ChromeFrameKey {
    let mut vars_vec: Vec<(String, String)> = vars.iter().map(|(key, value)| (key.clone(), value.clone())).collect();
    vars_vec.sort_unstable();
    let mut scroll_x: Vec<(u32, u32)> = scroll_x.iter().map(|(&id, &value)| (id, value.to_bits())).collect();
    scroll_x.sort_unstable();
    let mut scroll_y: Vec<(u32, u32)> = scroll_y.iter().map(|(&id, &value)| (id, value.to_bits())).collect();
    scroll_y.sort_unstable();
    ChromeFrameKey {
        tree_revision: chrome.tree().revision(),
        theme,
        viewport,
        dpi_bits: dpi.to_bits(),
        vars: vars_vec,
        pointer,
        scroll_x,
        scroll_y,
        dark: chrome.tree().styles.dark,
        reduced_motion: chrome.tree().styles.reduced_motion,
        extra: ChromeFrameExtra { form_state, log_selection },
    }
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

// 无边框窗口的边框颜色与四条边：通用窗口外壳能力，由 SDK 持有（像素闸与此共用同一函数）。
pub(super) use crabpad_runtime::window::{frame_rgb_state, window_frame_quads};

//! 保留的渲染与编辑表面诊断模式；与产品入口分开，不参与默认整壳状态。
mod input;
mod window;
use super::*;
use input::*;

pub(super) struct Rect { pub(super) x: f32, pub(super) y: f32, pub(super) w: f32, pub(super) h: f32 }
pub(super) struct Split { pub(super) side: Rect, pub(super) main: Rect }

pub(super) fn split_layout(w: f32, h: f32, dpi: Dpi) -> Split {
    let mut tree = TaffyTree::<()>::new();
    let sidebar = tree.new_leaf(Style {
        size: Size { width: length(dpi.sidebar_w()), height: percent(1.0) }, ..Default::default()
    }).expect("leaf");
    let main = tree.new_leaf(Style { flex_grow: 1.0, ..Default::default() }).expect("leaf");
    let root = tree.new_with_children(Style {
        display: Display::Flex, flex_direction: FlexDirection::Row,
        size: Size { width: length(w), height: length(h) }, ..Default::default()
    }, &[sidebar, main]).expect("root");
    tree.compute_layout(root, Size { width: AvailableSpace::Definite(w), height: AvailableSpace::Definite(h) }).expect("layout");
    let s = *tree.layout(sidebar).expect("layout");
    let m = *tree.layout(main).expect("layout");
    let rect = |l: taffy::Layout| Rect { x: l.location.x, y: l.location.y, w: l.size.width, h: l.size.height };
    Split { side: rect(s), main: rect(m) }
}

pub(super) fn visible_lines(split: &Split, dpi: Dpi) -> usize {
    (((split.main.h - 2.0 * dpi.pad()) / dpi.line_h()).floor() as usize).max(1)
}

pub(super) struct ViewControls {
    on: bool,
    caret_line0: usize,
    selection: Vec<[f32; 4]>,
    caret_x: f32,
    preedit_w: Option<f32>,
    blink_on: bool,
    scrollbar: Option<ScrollGeom>,
    scroll_y: f32,
}

impl ViewControls {
    pub(super) fn off() -> Self {
        Self { on: false, caret_line0: 0, selection: Vec::new(), caret_x: 0.0, preedit_w: None,
            blink_on: false, scrollbar: None, scroll_y: 0.0 }
    }
}

const GUTTER_FG_U8: [u8; 4] = [0x74, 0x7C, 0x8A, 0xFF];
const SEL_U8: [u8; 4] = [49, 66, 98, 255];
const TRACK_U8: [u8; 4] = [30, 32, 38, 255];
const THUMB_U8: [u8; 4] = [80, 86, 100, 255];

#[allow(clippy::too_many_arguments)]
pub(super) fn frame_scene(scene: &mut Scene, queue: &wgpu::Queue, atlas: &mut GlyphAtlas,
    font: &mut FontSystem, swash: &mut SwashCache, split: &Split, lines: &[String], first_line: usize,
    frac_px: f32, doc_lines: usize, dpi: Dpi, controls: &ViewControls) {
    // specs 只装可见行；控件关闭时保持原基线几何。
    let gutter_x = split.main.x.round();
    let gutter_w = if controls.on { view::gutter_width(font, doc_lines + 1, dpi.font_size(), dpi.pad()) } else { 0.0 };
    let text_x = gutter_x + gutter_w + dpi.pad();
    let text_y = split.main.y.round() + dpi.pad();
    let color = f4(TEXT_U8);
    let ime_text = "IME 测试：";
    let ime_top = text_y + lines.len() as f32 * dpi.line_h() + dpi.ime_gap();
    let gutter_fg = f4(GUTTER_FG_U8);
    let accent = f4(ACCENT_U8);
    let (gutter_text_x, line_nos) = if controls.on {
        let digits = "0".repeat(doc_lines.to_string().len());
        let tx = gutter_x + gutter_w - dpi.pad() - measure(font, &digits, dpi);
        let nos: Vec<String> = (first_line + 1..=first_line + lines.len()).map(|i| i.to_string()).collect();
        (tx, nos)
    } else { (0.0, Vec::new()) };
    let mut specs: Vec<LineSpec> = Vec::with_capacity(lines.len() * 2 + 1);
    for (i, line) in lines.iter().enumerate() {
        let y = text_y + i as f32 * dpi.line_h() - frac_px;
        specs.push(LineSpec { text: line, origin: [text_x, y], color, spans: &[], font_size: dpi.font_size(),
            line_height: dpi.line_h(), weight: Weight::NORMAL, family: &[], shaped: None });
        if controls.on {
            specs.push(LineSpec { text: &line_nos[i], origin: [gutter_text_x, y],
                color: if first_line + i == controls.caret_line0 { accent } else { gutter_fg }, spans: &[],
                font_size: dpi.font_size(), line_height: dpi.line_h(), weight: Weight::NORMAL, family: &[], shaped: None });
        }
    }
    if !controls.on {
        specs.push(LineSpec { text: &ime_text, origin: [text_x, ime_top], color, spans: &[], font_size: dpi.font_size(),
            line_height: dpi.line_h(), weight: Weight::NORMAL, family: &[], shaped: None });
    }
    scene.set_lines(queue, font, swash, atlas, &specs);
    let mut bg: Vec<QuadInstance> = Vec::with_capacity(8);
    bg.push(QuadInstance::solid(split.side.x.round(), split.side.y.round(), split.side.w.round(), split.side.h.round(), f4(SIDE_U8)));
    if controls.on {
        bg.push(QuadInstance::solid(gutter_x, 0.0, gutter_w, split.side.h.round(), f4(SIDE_U8)));
        for r in &controls.selection { bg.push(QuadInstance::solid(r[0], r[1] - controls.scroll_y, r[2], r[3], f4(SEL_U8))); }
        let caret_top = text_y + controls.caret_line0 as f32 * dpi.line_h();
        if let Some(w) = controls.preedit_w {
            bg.push(QuadInstance::solid(controls.caret_x, caret_top + dpi.line_h() + 4.0 * dpi.scale - controls.scroll_y,
                w, 2.0 * dpi.scale, f4(ACCENT_U8)));
        }
        if controls.blink_on {
            bg.push(QuadInstance::solid(controls.caret_x, caret_top - controls.scroll_y, 2.0 * dpi.scale, dpi.line_h(), accent));
        }
        if let Some(sb) = &controls.scrollbar {
            bg.push(QuadInstance::solid(sb.track_x, sb.track_y, view::SCROLLBAR_W * dpi.scale, sb.track_h, f4(TRACK_U8)));
            bg.push(QuadInstance::solid(sb.track_x, sb.thumb_y, view::SCROLLBAR_W * dpi.scale, sb.thumb_h, f4(THUMB_U8)));
        }
    }
    scene.set_background(&bg);
}

fn measure(font: &mut FontSystem, text: &str, dpi: Dpi) -> f32 {
    if text.is_empty() { return 0.0; }
    let mut buffer = Buffer::new(font, Metrics::new(dpi.font_size(), dpi.line_h()));
    buffer.set_size(Some(1e6), Some(dpi.line_h()));
    buffer.set_text(text, &Attrs::new().weight(Weight::NORMAL), Shaping::Advanced, None);
    buffer.shape_until_scroll(font, false);
    buffer.layout_runs().flat_map(|r| r.glyphs).map(|g| g.w).sum()
}

pub(super) fn sample_doc(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("{:>3}| {}", i + 1, SAMPLE[i % SAMPLE.len()])).collect()
}

fn sample_text(n: usize) -> String {
    let mut s = String::with_capacity(n * 72);
    for i in 0..n { s.push_str(&format!("{:>3}| {}\n", i + 1, SAMPLE[i % SAMPLE.len()])); }
    s
}

pub(super) struct App {
    shot: Option<String>, dpi_arg: Option<f32>, controls_shot: bool, lines_arg: Option<usize>, gui: Option<GuiState>,
}

struct GuiState {
    window: std::sync::Arc<Window>, renderer: Renderer, scene: Scene, font: FontSystem, swash: SwashCache,
    ktx: RopeTxn, frame_done: bool, preedit: String, preedit_cursor: Option<usize>, dpi: Dpi,
    caret: Pos, anchor: Option<Pos>, dragging_selection: bool, dragging_thumb: bool, thumb_geom: Option<ScrollGeom>,
    scroll_y: f32, modifiers: ModifiersState, mouse: [f32; 2], blink_epoch: std::time::Instant,
}

impl App {
    pub(super) fn new(shot: Option<String>, dpi_arg: Option<f32>, controls_shot: bool, lines_arg: Option<usize>) -> Box<Self> {
        Box::new(Self { shot, dpi_arg, controls_shot, lines_arg, gui: None })
    }
}

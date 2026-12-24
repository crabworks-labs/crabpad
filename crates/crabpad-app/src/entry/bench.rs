//! 渲染管线性能诊断（离屏取景）。计数和门限保持原口径，不参与产品窗口状态。
//! 本模块自持一份最小的「侧栏 + 编辑区」离屏取景；早期那个自己开事件循环的演示窗口已删除，
//! 产品窗口一律经 SDK 的 RuntimeHost 启动。
use super::*;
use cosmic_text::{Attrs, Buffer, Metrics, Shaping};
use crate::render::GlyphAtlas;

const SAMPLE: [&str; 3] = [
    "CrabPad GUI 自研渲染 PoC — 第 M1 步",
    "中文 shaping 与字体回退验证：等宽代码 const x = 42; 与正文混排。",
    "The quick brown fox jumps over the lazy dog 0123456789 —— 2026。",
];
const SIDE_U8: [u8; 4] = [44, 48, 56, 255];
const TEXT_U8: [u8; 4] = [0xE6, 0xE6, 0xE6, 0xFF];
const ACCENT_U8: [u8; 4] = [0x6A, 0x9F, 0xFF, 0xFF];
const GUTTER_FG_U8: [u8; 4] = [0x74, 0x7C, 0x8A, 0xFF];
const SEL_U8: [u8; 4] = [49, 66, 98, 255];
const TRACK_U8: [u8; 4] = [30, 32, 38, 255];
const THUMB_U8: [u8; 4] = [80, 86, 100, 255];

struct Rect { x: f32, y: f32, w: f32, h: f32 }
struct Split { side: Rect, main: Rect }

/// 侧栏定宽、主区吃掉剩余宽度。曾经为这一步引入 Taffy，产品 host 因此不再直接依赖它。
fn split_layout(w: f32, h: f32, dpi: Dpi) -> Split {
    let sidebar_w = dpi.sidebar_w();
    Split {
        side: Rect { x: 0.0, y: 0.0, w: sidebar_w, h },
        main: Rect { x: sidebar_w, y: 0.0, w: (w - sidebar_w).max(0.0), h },
    }
}

fn visible_lines(split: &Split, dpi: Dpi) -> usize {
    (((split.main.h - 2.0 * dpi.pad()) / dpi.line_h()).floor() as usize).max(1)
}

struct ViewControls {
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
    fn off() -> Self {
        Self { on: false, caret_line0: 0, selection: Vec::new(), caret_x: 0.0, preedit_w: None,
            blink_on: false, scrollbar: None, scroll_y: 0.0 }
    }
}

#[allow(clippy::too_many_arguments)]
fn frame_scene(scene: &mut Scene, queue: &wgpu::Queue, atlas: &mut GlyphAtlas,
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

fn sample_doc(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("{:>3}| {}", i + 1, SAMPLE[i % SAMPLE.len()])).collect()
}

fn median_ms(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

fn bench_case(label: &str, w: u32, h: u32, scale: f32) -> BenchRow {
    let dpi = Dpi::new(scale);
    let mut font = FontSystem::new();
    let mut swash = SwashCache::new();
    let mut r = Renderer::new_offscreen(w, h);
    r.set_clear(f4(BASE_U8));
    let mut scene = Scene::new(&mut font);
    let split = split_layout(w as f32, h as f32, dpi);
    let mut doc = sample_doc(visible_lines(&split, dpi));
    r.ensure_offscreen();
    let view = r.offscreen_view().clone();
    let mut row = BenchRow { label: label.to_string(), lines: doc.len(), ..Default::default() };
    {
        let t0 = std::time::Instant::now();
        frame_scene(&mut scene, &r.queue, &mut r.atlas, &mut font, &mut swash, &split, &doc, 0, 0.0, doc.len(), dpi, &ViewControls::off());
        let st = r.upload(&mut scene);
        row.cold = t0.elapsed().as_secs_f64() * 1000.0;
        row.cold_up = st.upload_bytes;
        row.atlas_miss_cold = st.atlas_misses;
        row.slots = st.slots;
        row.used = st.used;
        let t1 = std::time::Instant::now();
        r.draw(&view);
        row.draw = t1.elapsed().as_secs_f64() * 1000.0;
        let t2 = std::time::Instant::now();
        r.poll_wait();
        row.gpu = t2.elapsed().as_secs_f64() * 1000.0;
    }
    {
        let mut cpu = Vec::new();
        let mut gpu = Vec::new();
        let mut shape = Vec::new();
        let mut upload = Vec::new();
        let mut encode = Vec::new();
        let mut up = 0u64;
        for _ in 0..3 {
            scene.invalidate();
            let t0 = std::time::Instant::now();
            frame_scene(&mut scene, &r.queue, &mut r.atlas, &mut font, &mut swash, &split, &doc, 0, 0.0, doc.len(), dpi, &ViewControls::off());
            shape.push(t0.elapsed().as_secs_f64() * 1000.0);
            let t1 = std::time::Instant::now();
            let st = r.upload(&mut scene);
            up = st.upload_bytes;
            upload.push(t1.elapsed().as_secs_f64() * 1000.0);
            let t2 = std::time::Instant::now();
            r.draw(&view);
            encode.push(t2.elapsed().as_secs_f64() * 1000.0);
            cpu.push(t0.elapsed().as_secs_f64() * 1000.0);
            let t3 = std::time::Instant::now();
            r.poll_wait();
            gpu.push(t3.elapsed().as_secs_f64() * 1000.0);
        }
        row.warm = median_ms(cpu);
        row.warm_gpu = median_ms(gpu);
        row.warm_up = up;
        row.warm_shape = median_ms(shape);
        row.warm_upload = median_ms(upload);
        row.warm_encode = median_ms(encode);
    }
    {
        let mut frames = Vec::new();
        for _ in 0..11 {
            let t0 = std::time::Instant::now();
            frame_scene(&mut scene, &r.queue, &mut r.atlas, &mut font, &mut swash, &split, &doc, 0, 0.0, doc.len(), dpi, &ViewControls::off());
            let st = r.upload(&mut scene);
            r.draw(&view);
            frames.push(t0.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(st.upload_bytes, 0, "稳态不应有实例回传");
            assert_eq!(st.shaped_lines, 0, "稳态不应重排行");
            assert_eq!(st.painted_lines, 0, "稳态不应重着色");
        }
        row.steady = median_ms(frames);
        r.poll_wait();
    }
    {
        let mut frames = Vec::new();
        let mut up = 0u64;
        let mut painted = 0u32;
        for _ in 0..5 {
            scene.invalidate_paint();
            let t0 = std::time::Instant::now();
            frame_scene(&mut scene, &r.queue, &mut r.atlas, &mut font, &mut swash, &split, &doc, 0, 0.0, doc.len(), dpi, &ViewControls::off());
            let st = r.upload(&mut scene);
            r.draw(&view);
            frames.push(t0.elapsed().as_secs_f64() * 1000.0);
            up = st.upload_bytes;
            painted = st.painted_lines;
            assert_eq!(st.shaped_lines, 0, "主题重铺不应重排行");
        }
        row.repaint = median_ms(frames);
        row.repaint_up = up;
        row.repaint_lines = painted;
        r.poll_wait();
    }
    {
        let mid = doc.len() / 2;
        let mut keys = Vec::new();
        for _ in 0..11 {
            doc[mid].push('好');
            let t0 = std::time::Instant::now();
            frame_scene(&mut scene, &r.queue, &mut r.atlas, &mut font, &mut swash, &split, &doc, 0, 0.0, doc.len(), dpi, &ViewControls::off());
            let st = r.upload(&mut scene);
            keys.push(t0.elapsed().as_secs_f64() * 1000.0);
            row.key_up = st.upload_bytes;
            r.draw(&view);
        }
        r.poll_wait();
        row.key = median_ms(keys);
    }
    {
        let mut v = Vec::new();
        for i in 0..11 {
            scene.scroll = [0.0, -137.0 - i as f32];
            let t0 = std::time::Instant::now();
            let st = r.upload(&mut scene);
            r.draw(&view);
            v.push(t0.elapsed().as_secs_f64() * 1000.0);
            row.scroll_up = st.upload_bytes;
            assert_eq!(st.upload_bytes, 0, "滚动不应回传实例");
            assert_eq!(st.dirty_slots, 0, "滚动不应有脏行回传");
        }
        r.poll_wait();
        row.scroll = median_ms(v);
        scene.scroll = [0.0, 0.0];
        r.upload(&mut scene);
    }
    {
        let target = doc.len() / 3;
        doc[target] = format!("长行性能观察：{}", "mingmingzhongwen".repeat(100));
        frame_scene(&mut scene, &r.queue, &mut r.atlas, &mut font, &mut swash, &split, &doc, 0, 0.0, doc.len(), dpi, &ViewControls::off());
        r.upload(&mut scene);
        r.draw(&view);
        let mut v = Vec::new();
        for _ in 0..7 {
            doc[target].push('长');
            let t0 = std::time::Instant::now();
            frame_scene(&mut scene, &r.queue, &mut r.atlas, &mut font, &mut swash, &split, &doc, 0, 0.0, doc.len(), dpi, &ViewControls::off());
            r.upload(&mut scene);
            v.push(t0.elapsed().as_secs_f64() * 1000.0);
            r.draw(&view);
        }
        r.poll_wait();
        row.longkey = median_ms(v);
    }
    row
}

#[derive(Default)]
struct BenchRow {
    label: String, lines: usize, slots: u32, used: u32,
    cold: f64, warm: f64, warm_gpu: f64, warm_shape: f64, warm_upload: f64, warm_encode: f64,
    repaint: f64, repaint_up: u64, repaint_lines: u32, steady: f64, key: f64, scroll: f64, longkey: f64,
    draw: f64, gpu: f64, cold_up: u64, warm_up: u64, key_up: u64, scroll_up: u64, atlas_miss_cold: u64,
}

pub(super) fn bench_v2() {
    let mut rows = Vec::new();
    for (label, w, h, scale) in [("960x560", 960u32, 560u32, 1.0f32), ("4k", 3840, 2160, 1.0), ("4k@150%", 3840, 2160, 1.5)] {
        rows.push(bench_case(label, w, h, scale));
    }
    for r in &rows {
        println!(
            "bench-v2: {} lines={} slots={} used={} | cold={:.2}ms(一次性) 稳态帧={:.3}ms 逐键={:.3}ms 滚动={:.3}ms 长行逐键={:.3}ms | 全量重排={:.2}ms（CPU shaping {:.2} + GPU 等待 {:.2}）主题重铺={:.2}ms",
            r.label, r.lines, r.slots, r.used, r.cold, r.steady, r.key, r.scroll, r.longkey, r.warm, r.warm_shape, r.warm_gpu, r.repaint,
        );
        println!(
            "bench-v2: {} 回传 = 冷 {}B / 全量重排 {}B / 主题重铺 {}B / 逐键 {}B / 滚动 {}B | 冷缺字形 {} 次 | 主题重铺行数 {}（其中重排 0）",
            r.label, r.cold_up, r.warm_up, r.repaint_up, r.key_up, r.scroll_up, r.atlas_miss_cold, r.repaint_lines,
        );
        let (limit, name) = if r.label == "4k" || r.label == "4k@150%" { (8.0, "4K<8ms") } else { (1.0, "960x560<1ms") };
        println!(
            "bench-v2: {} gate {name}（帧合成 = 场景+上传+编码，同 M1 compose+padded-copy 口径）| 稳态帧 {:.3}ms {} | 主题重铺 {:.2}ms {}",
            r.label, r.steady, verdict(r.steady, limit), r.repaint, verdict(r.repaint, limit),
        );
    }
    if rows.len() == 3 {
        println!(
            "bench-v2: gate 一次性路径（不进逐帧 gate）| 全量重排（字体/DPI 变更）960x560={:.2}ms 4k@100%={:.2}ms 4k@150%={:.2}ms | 冷启动（开文件/首帧）960x560={:.2}ms 4k@100%={:.2}ms 4k@150%={:.2}ms | M1 每帧基线 compose+padded-copy = 1.10ms / 22.4ms",
            rows[0].warm, rows[1].warm, rows[2].warm, rows[0].cold, rows[1].cold, rows[2].cold
        );
        println!(
            "bench-v2: gate linear-check 逐键(4k)/逐键(960x560) = {:.2}x | 逐键(4k@150%)/逐键(4k@100%) = {:.2}x | 长行逐键(4k)/长行(960x560) = {:.2}x（≈1 即成本与可见文本量/字号无关）",
            rows[1].key / rows[0].key, rows[2].key / rows[1].key, rows[1].longkey / rows[0].longkey
        );
    }
}

fn verdict(v: f64, limit: f64) -> &'static str { if v < limit { "PASS" } else { "FAIL" } }

//! 渲染管线性能诊断。计数和门限保持原口径，不参与产品窗口状态。
use super::*;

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

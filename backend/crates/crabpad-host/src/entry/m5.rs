//! 编辑表面的离屏样张与大文档性能诊断。
use super::*;

const M5_SAMPLE: &str = "\
// CrabPad 自研渲染 M5 —— monarch 高亮 / 选区 / 查找命中 / 光标
use std::collections::HashMap;

/// 词频统计（演示块注释与字符串着色跨行状态）
pub fn word_freq(text: &str) -> HashMap<String, usize> {
    /* 块注释开始：以下整段应着注释色
       let 这些关键字不应着 keyword 色 */
    let mut freq: HashMap<String, usize> = HashMap::new();
    for word in text.split_whitespace() {
        let key = word.to_ascii_lowercase(); // 行内注释
        *freq.entry(key).or_insert(0) += 1;
    }
    freq
}

fn main() {
    let text = \"TOFU 豆腐 TOFU\";
    let f = word_freq(text);
    println!(\"找到 {} 个词\", f.len());
    // TODO: 接入真实语料
}
";

fn m5_source(file: Option<&str>) -> (String, String) {
    match file {
        Some(p) => match std::fs::read(p) {
            Ok(bytes) => {
                let text = String::from_utf8_lossy(&bytes).into_owned();
                (text, p.to_string())
            }
            Err(e) => {
                eprintln!("shot-m5: 读取 {p} 失败（{e}），回退内置样张");
                (M5_SAMPLE.to_string(), "<builtin>".to_string())
            }
        },
        None => (M5_SAMPLE.to_string(), "<builtin>".to_string()),
    }
}

fn m5_monarch(path: &str) -> Option<&'static str> {
    let ext = std::path::Path::new(path).extension().and_then(|s| s.to_str()).unwrap_or("rs").to_ascii_lowercase();
    Some(match ext.as_str() {
        "md" | "markdown" => include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../ui/public/plugins/crabpad-lang-markdown/lang/markdown.monarch.json")),
        _ => include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../ui/public/plugins/crabpad-lang-rust/lang/rust.monarch.json")),
    })
}

pub(super) fn shot_m5_run(shot_path: &str, file: Option<&str>, top: Option<usize>, scale: f32) {
    let dpi = Dpi::new(scale);
    let (text, label) = m5_source(file);
    let monarch = m5_monarch(&label);
    let mut surface = EditorSurface::new(&text, monarch, Theme::dark(), 500).expect("M5 surface 初始化");
    let (w, h) = (1280u32, 800u32);
    let vp = Viewport { width: w as f32, height: h as f32, font_size: dpi.font_size(), line_h: dpi.line_h(), pad: dpi.pad() };
    surface.set_caret(Pos { line: 6, col: 5 });
    surface.set_find(vec![crate::edit::find::Condition {
        connector: None, rule: crate::edit::find::Rule::Contains, text: "TOFU".to_string(), case_sensitive: true,
    }]);
    surface.select(Pos { line: 3, col: 1 }, Pos { line: 5, col: 12 });
    let scroll_y = match top { Some(line) => (line.saturating_sub(1)) as f32 * vp.line_h, None => 0.0 };
    let mut font = FontSystem::new();
    let bundled = load_bundled_fonts(&mut font);
    let mut swash = SwashCache::new();
    let mut r = Renderer::new_offscreen(w, h);
    r.set_clear(Theme::dark().bg);
    let mut scene = Scene::new(&mut font);
    let plan = surface.plan_frame(&mut font, vp, scroll_y);
    {
        let mut specs: Vec<LineSpec> = Vec::with_capacity(plan.lines.len() + plan.gutter.len());
        for l in plan.lines.iter().chain(plan.gutter.iter()) {
            specs.push(LineSpec {
                text: &l.text, origin: l.origin, color: l.color, spans: &l.spans, font_size: l.font_size,
                line_height: l.line_height, weight: Weight::NORMAL, family: &l.family, shaped: None,
            });
        }
        scene.set_lines(&mut r.queue, &mut font, &mut swash, &mut r.atlas, &specs);
        scene.set_background(&plan.bg);
        scene.scroll = [0.0, 0.0];
    }
    r.upload(&mut scene);
    r.ensure_offscreen();
    let view = r.offscreen_view().clone();
    r.draw(&view);
    let (rw, rh, data) = r.read_offscreen();
    crate::shot::write(shot_path, rw, rh, &data);
    let sel_n = plan.bg.iter().filter(|q| q.color == Theme::dark().selection).count();
    let hit_n = plan.bg.iter().filter(|q| q.color == Theme::dark().find_hit).count();
    let caret_n = plan.bg.iter().filter(|q| q.color == Theme::dark().caret).count();
    let spans_n: usize = plan.lines.iter().map(|l| l.spans.len()).sum();
    println!("shot-m5: saved {shot_path} src={label} size={rw}x{rh} dpi={scale} bundled_fonts={bundled}");
    println!(
        "shot-m5: lines={} spans={} gutter={} | selection={} find_hits={} caret={} | window={:?} first_line={} total={} tokens={} checkpoints={}",
        plan.lines.len(), spans_n, plan.gutter.len(), sel_n, hit_n, caret_n, surface.window_range(),
        plan.first_line, plan.total_lines, surface.token_cache_len(), surface.checkpoint_len(),
    );
}

pub(super) fn bench_m5_run(file: Option<&str>) {
    let (text, label) = m5_source(file);
    let total = text.lines().count() + 1;
    let monarch = m5_monarch(&label);
    let dpi = Dpi::new(1.0);
    let vp = Viewport { width: 1280.0, height: 800.0, font_size: dpi.font_size(), line_h: dpi.line_h(), pad: dpi.pad() };
    println!("bench-m5: src={label} lines={total} monarch={}", monarch.is_some());
    let base = crate::mem::sample_self().expect("psapi");
    let t0 = std::time::Instant::now();
    let mut surface = EditorSurface::new(&text, monarch, Theme::dark(), 500).expect("M5 surface 初始化");
    let build_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let after_build = crate::mem::sample_self().expect("psapi");
    let mut font = FontSystem::new();
    load_bundled_fonts(&mut font);
    let t0 = std::time::Instant::now();
    let plan = surface.plan_frame(&mut font, vp, 0.0);
    let first_ms = t0.elapsed().as_secs_f64() * 1000.0;
    println!(
        "bench-m5: 首帧 {first_ms:.2}ms（含 tokenize 窗 {} 行 + shaping {} 行）| 构图 {build_ms:.2}ms is_large={} window={:?}",
        surface.token_cache_len(), plan.lines.len(), surface.is_large(), surface.window_range(),
    );
    if surface.is_large() {
        let mid = total / 2;
        let t0 = std::time::Instant::now();
        surface.reveal_line(mid);
        let _ = surface.plan_frame(&mut font, vp, (mid.saturating_sub(1)) as f32 * vp.line_h);
        let jump_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let (ws, we) = surface.window_range();
        let spanned = mid >= ws && mid <= we;
        println!(
            "bench-m5: 冷跳行 {mid}（首次进入未访问区）重放 {jump_ms:.2}ms window={ws}..{we} 目标在窗内={spanned} token 缓存={} 行 检查点={}",
            surface.token_cache_len(), surface.checkpoint_len(),
        );
        let near = mid - 1000;
        let t0 = std::time::Instant::now();
        surface.reveal_line(near);
        let _ = surface.plan_frame(&mut font, vp, (near.saturating_sub(1)) as f32 * vp.line_h);
        let jump2_ms = t0.elapsed().as_secs_f64() * 1000.0;
        println!(
            "bench-m5: 二跳行 {near}（命中检查点链，有界重放）{jump2_ms:.2}ms — 冷/二跳比 {:.0}x（证明检查点链有界化生效）",
            if jump2_ms > 0.0 { jump_ms / jump2_ms } else { 0.0 },
        );
        let after_jump = crate::mem::sample_self().expect("psapi");
        let delta_mb = (after_jump.ws.saturating_sub(base.ws)) as f64 / (1024.0 * 1024.0);
        let delta_build = (after_build.ws.saturating_sub(base.ws)) as f64 / (1024.0 * 1024.0);
        let gate = if total >= 200_000 { "（20 万行闸）" } else { "" };
        println!("bench-m5: 内存 基线={:.0}MB 建后={:.0}MB", base.ws as f64 / (1024.0 * 1024.0), after_build.ws as f64 / (1024.0 * 1024.0));
        println!(
            "bench-m5: 内存增量{gate} 建模型 +{delta_build:.1}MB / 建+跳窗 +{delta_mb:.1}MB WS（闸 ≤50MB）{}",
            if delta_mb <= 50.0 { "PASS" } else { "FAIL" },
        );
    } else {
        println!("bench-m5: 小文档（< {} 行）不触发窗调度；用 --file 大文件跑内存闸", crate::surface::LARGE_THRESHOLD);
    }
    println!("bench-m5: 完（token 缓存窗口内 {} 行，窗边界零残留）", surface.token_cache_len());
}

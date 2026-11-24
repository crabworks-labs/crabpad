//! 同源布局收敛与离屏帧。几何证据同时钉住请求、Rust 源和实际组件 bundle。
use super::*;

pub(super) fn settle_vline_rounds<T>(rounds: usize, mut next: impl FnMut() -> Result<(T, usize), String>) -> Result<T, String> {
    let mut changed = 0;
    for _ in 0..rounds {
        let (snapshot, ops) = next()?;
        changed = ops;
        if changed == 0 { return Ok(snapshot); }
    }
    Err(format!("尺寸未收敛：rounds={rounds} last_ops={changed} expected=0"))
}

pub(super) fn validate_layout_request(width: u32, height: u32, dpi: f32, case_id: &str, run_id: &str, source_hash: &str) -> Result<(), String> {
    if width == 0 || height == 0 || width > 8192 || height > 8192 || !dpi.is_finite() || !(0.25..=4.0).contains(&dpi) {
        return Err(format!("invalid layout viewport={width}x{height} dpi={dpi}"));
    }
    if case_id.is_empty() || run_id.is_empty() || source_hash.len() != 64 || !source_hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("layout requires case, run and SHA-256 source identity".into());
    }
    Ok(())
}

pub(super) fn layout_geometry_records(tree: &crate::vline::Tree, layout: &VLayout, dpi: f32) -> Result<Vec<serde_json::Value>, String> {
    if !dpi.is_finite() || dpi <= 0.0 { return Err(format!("invalid geometry dpi={dpi}")); }
    let mut ids = std::collections::BTreeMap::new();
    for (index, node) in tree.nodes.iter().enumerate() {
        let Some(node) = node else { continue };
        let Some(id) = node.prop("data-layout-id") else { continue };
        if id.is_empty() || ids.insert(id.to_string(), index as u32).is_some() {
            return Err(format!("duplicate or empty data-layout-id={id:?}"));
        }
    }
    if ids.is_empty() { return Err("layout contains no data-layout-id elements".into()); }
    let mut records = Vec::new();
    for (id, node_id) in ids {
        let rect = layout.rects.get(&node_id).ok_or_else(|| format!("missing rect id={id} node={node_id}"))?;
        let physical = [rect.x, rect.y, rect.w, rect.h];
        if physical.iter().any(|n| !n.is_finite()) || rect.w <= 0.0 || rect.h <= 0.0 {
            return Err(format!("invalid rect id={id} physical={physical:?}"));
        }
        let mut parent = tree.get(node_id).and_then(|n| n.parent);
        let mut parent_id = None;
        for _ in 0..tree.nodes.len() {
            let Some(p) = parent else { break };
            let Some(node) = tree.get(p) else { break };
            if let Some(name) = node.prop("data-layout-id") { parent_id = Some(name.to_string()); break; }
            parent = node.parent;
        }
        records.push(serde_json::json!({ "id": id, "parent": parent_id, "physical": physical, "css": physical.map(|n| n / dpi) }));
    }
    Ok(records)
}

pub(super) fn settle_vline(app: &mut VlineApp, font: &mut FontSystem, w: u32, h: u32) -> Result<(crate::vline::Tree, VLayout), String> {
    settle_vline_scaled(app, font, w as f32, h as f32, 1.0)
}

pub(super) fn settle_vline_scaled(app: &mut VlineApp, font: &mut FontSystem, width: f32, height: f32, dpi: f32) -> Result<(crate::vline::Tree, VLayout), String> {
    settle_vline_scaled_at(app, font, width, height, dpi, None)
}

pub(super) fn settle_vline_scaled_at(app: &mut VlineApp, font: &mut FontSystem, width: f32, height: f32, dpi: f32, now: Option<std::time::Instant>) -> Result<(crate::vline::Tree, VLayout), String> {
    if !dpi.is_finite() || dpi <= 0.0 || !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return Err(format!("invalid layout viewport={width}x{height} dpi={dpi}"));
    }
    let (w, h) = (width * dpi, height * dpi);
    let feedback = app.has_set_rects();
    app.sync_images();
    settle_vline_rounds(if feedback || now.is_some() { 6 } else { 1 }, || {
        let mut tree = app.tree().clone();
        let animated = app.resolve_frame_styles(&mut tree, ThemeKind::Dark, width, height, dpi, &Default::default(), Default::default(), now);
        let layout = VLayout::build_with_font(&tree, w, h, Some(&mut *font))
            .ok_or_else(|| format!("布局失败：root={:?} frame={w}x{h} dpi={dpi}", tree.root))?;
        let changed = if animated > 0 { animated } else if feedback {
            let feedback = app.frame_rects_json_at(&tree, &layout, w, h, dpi, now);
            app.set_rects(&feedback)
        } else { 0 };
        Ok(((tree, layout), changed))
    })
}

pub(super) fn validate_layout_source_seal(requested: &str, embedded: &str, bundle_seal: Option<&str>) -> Result<(), String> {
    let seal = bundle_seal.filter(|seal| !seal.is_empty()).ok_or_else(|| "layout fixture source seal missing from native bundle".to_string())?;
    if seal.len() != 64 || !seal.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return Err(format!("layout fixture source seal invalid: {seal:?}"));
    }
    if seal != requested || seal != embedded {
        return Err(format!("layout fixture source seal mismatch requested={requested} embedded={embedded} bundle={seal}"));
    }
    Ok(())
}

pub(super) fn layout_json_run(output: &str, case_id: &str, width: u32, height: u32, dpi: f32, run_id: &str, source_hash: &str) -> Result<(), String> {
    validate_layout_request(width, height, dpi, case_id, run_id, source_hash)?;
    let fixture_hash = crate::sha256::sha256_hex(include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../ui/src/scaffold/LayoutFixture.vue")));
    if source_hash != fixture_hash { return Err(format!("fixture source mismatch requested={source_hash} embedded={fixture_hash}")); }
    let path = std::path::Path::new(output);
    if output.is_empty() || path.exists() { return Err(format!("output missing or already exists: {}", path.display())); }
    let bundle_bytes = if let Some(assets) = PREVIEW_ASSETS.get() { assets.bundle.as_bytes().to_vec() } else {
        let bundle = find_ui_bundle();
        let bytes = std::fs::read(&bundle).map_err(|e| format!("bundle read: {e}"))?;
        if let Some(error) = crate::asset_manifest::verify_bundle(&bundle) { return Err(error); }
        bytes
    };
    let props = serde_json::json!({ "caseId": case_id }).to_string();
    let mut app = new_preview_scene(Some("LayoutFixture"), Some(&props));
    let bundle_seal = app.try_call_str_ret("__layoutSourceHash");
    validate_layout_source_seal(source_hash, &fixture_hash, bundle_seal.as_deref())?;
    let mut font = FontSystem::new();
    if load_bundled_fonts(&mut font) == 0 { return Err("bundled fonts missing; layout evidence is not certified".into()); }
    let (tree, layout) = settle_vline_scaled(&mut app, &mut font, width as f32, height as f32, dpi)?;
    let diag_text = app.diag();
    let diag: serde_json::Value = serde_json::from_str(&diag_text).map_err(|e| format!("layout diag invalid: {e} {diag_text}"))?;
    if diag["component"] != "LayoutFixture" || diag["error"] != "" || diag["warn"] != "" { return Err(format!("layout runtime error: {diag_text}")); }
    let records = layout_geometry_records(&tree, &layout, dpi)?;
    let result = serde_json::json!({
        "schemaVersion": 1, "runId": run_id, "caseId": case_id, "viewport": { "width": width, "height": height }, "dpi": dpi,
        "sourceHash": fixture_hash,
        "authorStylesHash": crate::sha256::sha256_hex(include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../crabpad-runtime/src/vline/native-styles.tbl"))),
        "nativeBundleHash": crate::sha256::sha256_hex(&bundle_bytes), "rects": records,
    });
    if let Some(parent) = path.parent() { std::fs::create_dir_all(parent).map_err(|e| format!("output parent: {e}"))?; }
    use std::io::Write;
    let bytes = serde_json::to_vec_pretty(&result).map_err(|e| format!("geometry JSON: {e}"))?;
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(path).map_err(|e| format!("create geometry: {e}"))?;
    file.write_all(&bytes).map_err(|e| format!("write geometry: {e}"))?;
    app.unmount();
    println!("layout-json: PASS case={case_id} dpi={dpi} elements={} output={}", records.len(), path.display());
    Ok(())
}

pub(super) fn frame_vline(app: &mut VlineApp, r: &mut Renderer, font: &mut FontSystem, swash: &mut SwashCache) -> (crate::vline::Tree, VLayout) {
    let (w, h) = r.size();
    let clock = app.host().frame_clock();
    let (tree, layout) = if clock.is_frozen() {
        let mut snapshot = None;
        for _ in 0..128 {
            app.pump_timers();
            let frame = settle_vline_scaled_at(app, font, w as f32, h as f32, 1.0, Some(clock.now()))
                .unwrap_or_else(|e| panic!("frame-vline: FAIL({e}) frame={w}x{h}"));
            if !app.frame_pending() { snapshot = Some(frame); break; }
            clock.advance(std::time::Duration::from_millis(16));
        }
        snapshot.unwrap_or_else(|| panic!("frame-vline: FAIL(phase did not finish in 128 driven frames) frame={w}x{h}"))
    } else { settle_vline(app, font, w, h).unwrap_or_else(|e| panic!("frame-vline: FAIL({e}) frame={w}x{h}")) };
    let painted = vpaint(&tree, &layout, font);
    let mut scene = Scene::new(font);
    let reqs = crate::render::take_requests();
    crate::render::image::load_sync_all(&reqs);
    let mut bg_quads: Vec<QuadInstance> = Vec::with_capacity(painted.quads.len());
    for q in &painted.quads { bg_quads.push(*q); }
    scene.set_background(&bg_quads);
    scene.set_shadows(&painted.shadows);
    let specs: Vec<LineSpec> = painted.texts.iter().map(|td| LineSpec {
        text: &td.text, origin: td.origin, color: td.color, spans: &[], font_size: td.font_size,
        line_height: td.line_height, weight: if td.bold { Weight::BOLD } else { Weight::NORMAL }, family: &td.family, shaped: td.shaped.as_ref(),
    }).collect();
    scene.set_lines(&r.queue, font, swash, &mut r.atlas, &specs);
    let sources = painted.images.iter().map(|image| image.src.as_str()).collect::<Vec<_>>();
    let slots = tree.images.present_at(&sources, None);
    let ispecs: Vec<ImageSpec> = painted.images.iter().zip(slots.iter()).map(|(im, slot)| ImageSpec {
        key: &slot.key, rect: im.rect, alpha: im.alpha, asset: slot.asset.as_deref(),
    }).collect();
    scene.set_images(&r.queue, &mut r.images, &ispecs);
    r.upload(&mut scene);
    r.set_draw_order(painted.order.iter().map(|op| match *op {
        PaintOp::Quad(i) => SceneDraw::Quad(i), PaintOp::Shadow(i) => SceneDraw::Shadow(i),
        PaintOp::PushOpacity(alpha) => SceneDraw::PushOpacity(alpha), PaintOp::PopOpacity => SceneDraw::PopOpacity,
        PaintOp::PushTransform(matrix) => SceneDraw::PushTransform(matrix), PaintOp::PopTransform => SceneDraw::PopTransform,
        PaintOp::PushRoundedClip(clip) => SceneDraw::PushRoundedClip(clip), PaintOp::PopRoundedClip => SceneDraw::PopRoundedClip,
        PaintOp::Text(i) => SceneDraw::Text(i), PaintOp::Image(i) => SceneDraw::Image(i), PaintOp::Clip(c) => SceneDraw::Clip(c),
    }).collect());
    r.ensure_offscreen();
    let view = r.offscreen_view().clone();
    r.draw(&view);
    r.poll_wait();
    (tree, layout)
}

pub(super) fn px_at(px: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * w + x) * 4) as usize;
    [px[i], px[i + 1], px[i + 2], px[i + 3]]
}

pub(super) fn frame_diff(px0: &[u8], px1: &[u8]) -> (usize, f32) {
    let n = px0.len().min(px1.len());
    let mut diff_px = 0usize;
    let mut max_delta = 0f32;
    for i in 0..n {
        let d0 = (px0[i] as i16 - px1[i] as i16).unsigned_abs();
        if d0 > 0 { diff_px += 1; max_delta = max_delta.max(d0 as f32); }
    }
    (diff_px, max_delta)
}

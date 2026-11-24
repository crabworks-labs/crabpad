//! 真实恢复候选 store 驱动的横幅交互与像素验收。
use super::*;

pub(super) fn scene_banner(out_prefix: &str) -> bool {
    let w = 960u32;
    let h = 560u32;
    let mut r = Renderer::new_offscreen(w, h);
    r.set_clear([0.063, 0.086, 0.094, 1.0]);
    let mut font = FontSystem::new();
    load_bundled_fonts(&mut font);
    let mut swash = SwashCache::new();
    let mut app = new_preview_scene(Some("RecoveryBanner"), None);
    frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (_rw, _rh, px0) = r.read_offscreen();
    let shot0 = format!("{out_prefix}-banner-0.png");
    crate::shot::write(&shot0, _rw, _rh, &px0);
    let (_nodes0, texts0) = app.tree().reachable();
    let recover_id = app.tree().clickable_by_text("逐个恢复");
    let dismiss_id = app.tree().clickable_by_text("忽略并清除");
    let dismiss_ops = match dismiss_id {
        Some(id) => app.tap_press(id, 0.0, 0.0).unwrap_or(0),
        None => 0,
    };
    frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (_rw, _rh, px1) = r.read_offscreen();
    let shot1 = format!("{out_prefix}-banner-1.png");
    crate::shot::write(&shot1, _rw, _rh, &px1);
    let (_nodes1, texts1) = app.tree().reachable();
    let diag = app.diag();
    app.unmount();
    let (diff01, _) = frame_diff(&px0, &px1);
    let find = |texts: &[String], needle: &str| texts.iter().any(|t| t.contains(needle));
    let ok1 = recover_id.is_some() && dismiss_id.is_some() && find(&texts0, "3 个文件");
    let ok2 = dismiss_ops > 0 && find(&texts1, "0 个文件") && !find(&texts1, "3 个文件");
    let amber = |p: &[u8]| p[0] > 235 && p[1] > 205 && p[2] < 235 && p[2] < p[0];
    let amber_px0 = px0.chunks_exact(4).filter(|p| amber(p)).count();
    let corner = px_at(&px0, _rw, 10, 10);
    let ok3 = diff01 > 0 && amber_px0 > 15_000 && amber(&corner);
    let diag_ok = diag.contains("\"component\":\"RecoveryBanner\"")
        && diag.contains("\"error\":\"\"")
        && diag.contains("\"warn\":\"\"");
    println!("shot-banner: texts={} [{}] -> [{}]", texts0.len(), texts0.join(" / "), texts1.join(" / "));
    println!("shot-banner: recover={recover_id:?} dismiss={dismiss_id:?} dismiss_ops={dismiss_ops} frames={shot0},{shot1} diff={diff01} amber_px={amber_px0} corner={corner:?} diag={}", diag.trim());
    let fail = !(ok1 && ok2 && ok3 && diag_ok);
    println!("shot-banner: node_assert={ok1}{ok2} pixel={ok3} diag={diag_ok} {}",
        if fail { "FAIL" } else { "PASS(RecoveryBanner 闭环)" });
    !fail
}

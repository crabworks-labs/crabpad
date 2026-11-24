//! AboutDialog 生命周期、回包数值、按钮在途状态和像素验收。
use super::*;

pub(super) fn scene_about(out_prefix: &str) -> bool {
    let w = 960u32;
    let h = 560u32;
    let mut r = Renderer::new_offscreen(w, h);
    r.set_clear([0.063, 0.086, 0.094, 1.0]);
    let mut font = FontSystem::new();
    load_bundled_fonts(&mut font);
    let mut swash = SwashCache::new();
    let mut app = new_preview_scene(Some("AboutDialog"), None);
    frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (_rw, _rh, px0) = r.read_offscreen();
    let shot0 = format!("{out_prefix}-about-0.png");
    crate::shot::write(&shot0, _rw, _rh, &px0);
    let (_n0, texts0) = app.tree().reachable();
    let diag0 = app.diag();
    let release_id = app.tree().clickable_by_text("释放内存");
    let release_ops = match release_id {
        Some(id) => app.tap_press(id, 0.0, 0.0).unwrap_or(0),
        None => 0,
    };
    frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (_rw, _rh, px1) = r.read_offscreen();
    let shot1 = format!("{out_prefix}-about-1.png");
    crate::shot::write(&shot1, _rw, _rh, &px1);
    let diag1 = app.diag();
    // disabled 属于外层 clickable，不属于按钮文字叶。
    let btn_disabled_busy = app.tree().clickable_by_text("释放内存")
        .and_then(|id| app.tree().get(id).map(|n| n.prop("disabled") == Some("true")))
        .unwrap_or(false);
    let tick_ops = app.call_void("memTick");
    frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (_rw, _rh, px2) = r.read_offscreen();
    let shot2 = format!("{out_prefix}-about-2.png");
    crate::shot::write(&shot2, _rw, _rh, &px2);
    let (_n2, texts2) = app.tree().reachable();
    let done_ops = app.call_void("memReleaseDone");
    frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (_rw, _rh, px3) = r.read_offscreen();
    let shot3 = format!("{out_prefix}-about-3.png");
    crate::shot::write(&shot3, _rw, _rh, &px3);
    let (_n3, texts3) = app.tree().reachable();
    let diag3 = app.diag();
    let close_id = app.tree().clickable_by_text("关闭");
    let close_ops = match close_id {
        Some(id) => app.tap_press(id, 0.0, 0.0).unwrap_or(0),
        None => 0,
    };
    let diag_close = app.diag();
    app.unmount();
    let diag_un = app.diag();
    let (diff12, _) = frame_diff(&px1, &px2);
    let (diff23, _) = frame_diff(&px2, &px3);
    let has = |texts: &[String], needle: &str| texts.iter().any(|t| t == needle);
    let ok1 = release_id.is_some()
        && has(&texts0, "关于 CrabPad")
        && has(&texts0, "CrabPad 1.0.0")
        && has(&texts0, "内存占用（实时刷新）")
        && has(&texts0, "读取中…")
        && has(&texts0, "释放内存")
        && has(&texts0, "清理缓存…")
        && has(&texts0, "关闭")
        && diag0.contains("\"setInterval\":1")
        && diag0.contains("\"releaseBusy\":false")
        && diag0.contains("\"aboutOpen\":true")
        && diag0.contains("\"memLoaded\":false");
    let ok2 = release_ops > 0 && btn_disabled_busy && diag1.contains("\"releaseBusy\":true");
    let ok3 = tick_ops > 0
        && has(&texts2, "117.7 MB") && has(&texts2, "223.7 MB")
        && has(&texts2, "329.7 MB") && has(&texts2, "435.6 MB")
        && has(&texts2, "447.4 MB") && has(&texts2, "659.3 MB")
        && has(&texts2, "界面引擎（3 个进程）") && !has(&texts2, "读取中…") && diff12 > 0;
    let ok4 = done_ops > 0 && has(&texts3, "94.2 MB") && has(&texts3, "189.6 MB")
        && has(&texts3, "569.8 MB") && diag3.contains("\"releaseBusy\":false") && diff23 > 0;
    let ok5 = close_id.is_some() && diag_close.contains("\"aboutOpen\":false");
    let ok6 = diag_un.contains("\"clearInterval\":1");
    let corner = px_at(&px2, _rw, 10, 10);
    let chrome_ok = (corner[0] as i32 - 20).abs() <= 4 && (corner[2] as i32 - 22).abs() <= 4;
    let card_center = px_at(&px2, _rw, 480, 100);
    let card_ok = (card_center[0] as i32 - 37).abs() <= 3 && (card_center[2] as i32 - 40).abs() <= 3;
    let card_bytes = px2.iter().filter(|&&v| (v as i32 - 37).abs() <= 1).count();
    let white_px = px2.chunks_exact(4).filter(|p| p[0] > 180 && p[1] > 180 && p[2] > 180).count();
    let ok7 = chrome_ok && card_ok && card_bytes > 150_000 && white_px >= 500;
    let diag_ok = diag0.contains("\"component\":\"AboutDialog\"")
        && diag0.contains("\"error\":\"\"") && diag0.contains("\"warn\":\"\"")
        && diag3.contains("\"error\":\"\"") && diag3.contains("\"warn\":\"\"");
    println!("shot-about: texts0={} [{}]", texts0.len(), texts0.join(" / "));
    println!("shot-about: texts2={} [{}]", texts2.len(), texts2.join(" / "));
    println!("shot-about: release_ops={release_ops} disable_busy={btn_disabled_busy} tick_ops={tick_ops} done_ops={done_ops} close_ops={close_ops} frames={shot0},{shot1},{shot2},{shot3} diff={diff12},{diff23}");
    println!("shot-about: unmount_diag={}", diag_un.trim());
    println!("shot-about: corner={corner:?} card={card_center:?} card_bytes={card_bytes} white_px={white_px}");
    let fail = !(ok1 && ok2 && ok3 && ok4 && ok5 && ok6 && ok7 && diag_ok);
    println!("shot-about: mount={ok1} busy={ok2} tick={ok3} done={ok4} close={ok5} unmount={ok6} pixel={ok7} diag={diag_ok} {}",
        if fail { "FAIL" } else { "PASS(AboutDialog 生命周期/回包闭环)" });
    !fail
}

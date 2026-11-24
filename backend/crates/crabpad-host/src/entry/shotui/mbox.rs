//! MessageBox 打开、点击、关闭及像素闭环。
use super::*;

pub(super) fn scene_mbox(out_prefix: &str) -> bool {
    let w = 960u32;
    let h = 560u32;
    let mut r = Renderer::new_offscreen(w, h);
    r.set_clear([0.063, 0.086, 0.094, 1.0]);
    let mut font = FontSystem::new();
    load_bundled_fonts(&mut font);
    let mut swash = SwashCache::new();
    let mut app = new_shot_scene(None, None);
    frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (_rw, _rh, px0) = r.read_offscreen();
    let shot0 = format!("{out_prefix}-0.png");
    crate::shot::write(&shot0, _rw, _rh, &px0);
    let (nodes0, texts0) = app.tree().reachable();
    // 首帧必须没有弹窗，不能以预建子树只改样式冒充 v-if。
    let frame0_no_dialog = app.tree().clickable_by_text("确定").is_none()
        && app.tree().clickable_by_text("取消").is_none();
    let open_ops = app.call_void("openConfirm");
    frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (_rw, _rh, px1) = r.read_offscreen();
    let shot1 = format!("{out_prefix}-1.png");
    crate::shot::write(&shot1, _rw, _rh, &px1);
    let (nodes1, texts1) = app.tree().reachable();
    let ok_id = app.tree().clickable_by_text("确定");
    let cancel_id = app.tree().clickable_by_text("取消");
    let diag_open = app.diag();
    let ok_ops = match ok_id {
        Some(id) => app.tap_press(id, 0.0, 0.0).unwrap_or(0),
        None => 0,
    };
    frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (_rw, _rh, px2) = r.read_offscreen();
    let shot2 = format!("{out_prefix}-2.png");
    crate::shot::write(&shot2, _rw, _rh, &px2);
    let (nodes2, texts2) = app.tree().reachable();
    let diag_close = app.diag();
    let (diff01, _) = frame_diff(&px0, &px1);
    let (diff12, _) = frame_diff(&px1, &px2);
    let ok1 = open_ops > 0 && ok_id.is_some() && cancel_id.is_some();
    let ok2 = nodes0 < nodes1
        && texts1.iter().any(|t| t == "警告")
        && texts1.iter().any(|t| t == "确定要删除所选文件吗？");
    let ok3 = ok_ops > 0 && nodes2 < nodes1 && texts2.is_empty();
    let overlay_pixels = px1.iter().filter(|&&v| v < 35).count();
    let card_pixels = px1.iter().filter(|&&v| (v as i32 - 37).abs() <= 1).count();
    // naive darkTheme 的 errorColor=#d03050，与卡片、遮罩、文字互斥。
    let danger_pixels = px1.chunks_exact(4).filter(|p| {
        (p[0] as i32 - 208).abs() <= 12 && (p[1] as i32 - 48).abs() <= 12 && (p[2] as i32 - 80).abs() <= 12
    }).count();
    let ok4 = diff01 > 0 && diff12 > 0
        && overlay_pixels > 1_000_000
        && card_pixels > 50_000
        && danger_pixels > 500;
    let diag_ok = diag_open.contains("\"open\":true") && diag_close.contains("\"open\":false");
    println!("shot-mbox: nodes={nodes0}->{nodes1}->{nodes2} texts={}->{}->{} [{}]",
        texts0.len(), texts1.len(), texts2.len(), texts1.join(" / "));
    println!("shot-mbox: open_ops={open_ops} ok={ok_id:?} cancel={cancel_id:?} close_ops={ok_ops}");
    println!("shot-mbox: frames={shot0},{shot1},{shot2} diff open={diff01} close={diff12} diag={} -> {}",
        diag_open.trim(), diag_close.trim());
    println!("shot-mbox: px overlay_bytes={overlay_pixels} card_bytes={card_pixels} danger_px={danger_pixels}");
    let fail = !(frame0_no_dialog && ok1 && ok2 && ok3 && ok4 && diag_ok);
    println!("shot-mbox: node_assert={ok1}{ok2}{ok3} pixel={ok4} diag={diag_ok} frame0_no_dialog={frame0_no_dialog} {}",
        if fail { "FAIL" } else { "PASS(MessageBox 闭环)" });
    !fail
}

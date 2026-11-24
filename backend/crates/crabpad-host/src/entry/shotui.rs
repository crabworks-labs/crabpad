//! 组件离屏验收编排；每个场景独立装载，终态由实际子判据计数。
mod about;
mod banner;
mod fileicon;
mod mbox;
mod scaffold;
use super::*;
use about::scene_about;
use banner::scene_banner;
use fileicon::scene_fileicon;
use mbox::scene_mbox;
use scaffold::scene_scaffold;
#[cfg(test)]
pub(super) use scaffold::{scaffold_color_pixels, scaffold_contains, scaffold_icon_color_ok,
    scaffold_message_geometry, scaffold_overlay_gone, scaffold_rect, scaffold_tap_class, scaffold_text};

pub(super) fn shot_vline_run(out_prefix: &str) {
    let w = 960u32;
    let h = 560u32;
    let mut r = Renderer::new_offscreen(w, h);
    r.set_clear([0.063, 0.086, 0.094, 1.0]);
    let mut font = FontSystem::new();
    load_bundled_fonts(&mut font);
    let mut swash = SwashCache::new();
    let bundle = find_vline_bundle();
    let mut app = VlineApp::new(&bundle);
    let btn_id = app.tree().first_clickable().unwrap_or(4);
    frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (rw, rh, px0) = r.read_offscreen();
    let shot0 = format!("{out_prefix}-0.png");
    crate::shot::write(&shot0, rw, rh, &px0);
    app.tap_press(btn_id, 0.0, 0.0);
    frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (rw2, rh2, px1) = r.read_offscreen();
    let shot1 = format!("{out_prefix}-1.png");
    crate::shot::write(&shot1, rw2, rh2, &px1);
    let (diff_px, max_delta) = frame_diff(&px0, &px1);
    // 按实际布局取 img 盒，同时验证内禀补全和 GPU 纹素，不能硬编码位置。
    let img_box = {
        let mut t = app.tree().clone();
        t.resolve_native_styles(ThemeKind::Dark, w as f32, h as f32);
        match (t.find_by_tag("img"), VLayout::build(&t, w as f32, h as f32)) {
            (Some(id), Some(l)) => l.rects.get(&id).map(|rc| (rc.x, rc.y, rc.w, rc.h)),
            _ => None,
        }
    };
    let img_px = img_box.and_then(|(x, y, bw, bh)| {
        let px = ((x + bw / 2.0) as usize, (y + bh / 2.0) as usize);
        if px.1 * rw2 as usize + px.0 >= (px1.len() / 4) { return None; }
        let at = &px1[(px.1 * rw2 as usize + px.0) * 4..(px.1 * rw2 as usize + px.0) * 4 + 4];
        Some([at[0], at[1], at[2], at[3]])
    });
    let img_ok = matches!(img_box, Some((_, _, bw, bh)) if (bw - 48.0).abs() < 0.01 && (bh - 48.0).abs() < 0.01)
        && img_px == Some([255, 0, 0, 255]);
    println!("shot-vline: frame0={shot0} frame1={shot1} btn_id={btn_id} geometry={rw}x{rh}->{rw2}x{rh2}");
    println!("shot-vline: diff_px={diff_px} max_delta={max_delta:.2} {}",
        if diff_px > 0 { "PASS(点击回流生效)" } else { "FAIL(两帧无差异)" });
    println!("shot-vline: img_box={img_box:?} img_px={img_px:?} {}",
        if img_ok { "PASS(img 解码像素上屏)" } else { "FAIL(img 未上屏)" });
    println!("shot-vline: tree_alive={}", app.tree().alive());
}

pub(super) fn shot_ui_run(out_prefix: &str, only: Option<&str>) {
    let mut pass = true;
    let mut ran: Vec<&str> = Vec::new();
    let mut failed: Vec<&str> = Vec::new();
    if only.is_none() || only == Some("mbox") {
        ran.push("mbox");
        if !scene_mbox(out_prefix) { pass = false; failed.push("mbox"); }
    }
    if only.is_none() || only == Some("banner") {
        ran.push("banner");
        if !scene_banner(out_prefix) { pass = false; failed.push("banner"); }
    }
    if only.is_none() || only == Some("fileicon") {
        ran.push("fileicon");
        if !scene_fileicon(out_prefix) { pass = false; failed.push("fileicon"); }
    }
    if only.is_none() || only == Some("about") {
        ran.push("about");
        if !scene_about(out_prefix) { pass = false; failed.push("about"); }
    }
    if only.is_none() || only == Some("naiveselect") {
        ran.push("naiveselect");
        if !scene_naiveselect(out_prefix) { pass = false; failed.push("naiveselect"); }
    }
    if only.is_none() || only == Some("scaffold") {
        ran.push("scaffold");
        if !scene_scaffold(out_prefix) { pass = false; failed.push("scaffold"); }
    }
    println!("shot-ui: scenes=[{}] failed=[{}] {}", ran.join(","), failed.join(","), if pass { "ALL PASS" } else { "FAIL" });
    if !pass { std::process::exit(1); }
}

fn scene_naiveselect(out_prefix: &str) -> bool {
    let w = 960u32;
    let h = 560u32;
    let mut r = Renderer::new_offscreen(w, h);
    r.set_clear([0.063, 0.086, 0.094, 1.0]);
    let mut font = FontSystem::new();
    load_bundled_fonts(&mut font);
    let mut swash = SwashCache::new();
    let mut app = new_preview_scene(Some("NaiveSelect"), None);
    frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (_rw, _rh, px) = r.read_offscreen();
    let shot0 = format!("{out_prefix}-naiveselect-0.png");
    crate::shot::write(&shot0, _rw, _rh, &px);
    let sel = app.tree().find_by_class("n-base-selection");
    let (_nodes, texts) = app.tree().reachable();
    let ok1 = sel.is_some();
    let ok2 = texts.iter().any(|t| t == "Consolas");
    let diag = app.diag();
    let diag_ok = diag.contains("\"error\":\"\"") && diag.contains("\"warn\":\"\"");
    println!("shot-naiveselect: sel={sel:?} label_ok={ok2} nodes={_nodes} frame={shot0} diag={}", diag.trim());
    let fail = !(ok1 && ok2 && diag_ok);
    println!("shot-naiveselect: assert={ok1}{ok2}{diag_ok} {}", if fail { "FAIL" } else { "PASS(naive 下拉 parity 基准)" });
    !fail
}

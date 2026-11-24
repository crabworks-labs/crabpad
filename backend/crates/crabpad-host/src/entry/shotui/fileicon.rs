//! FileIcon 属性换型与两帧颜色、字形像素验收。
use super::*;

pub(super) fn scene_fileicon(out_prefix: &str) -> bool {
    let w = 960u32;
    let h = 560u32;
    let mut r = Renderer::new_offscreen(w, h);
    r.set_clear([0.063, 0.086, 0.094, 1.0]);
    let mut font = FontSystem::new();
    load_bundled_fonts(&mut font);
    let mut swash = SwashCache::new();
    let mut app = new_preview_scene(Some("FileIcon"), Some(r#"{"name":"main.ts","size":16}"#));
    frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (_rw, _rh, px0) = r.read_offscreen();
    let shot0 = format!("{out_prefix}-fileicon-0.png");
    crate::shot::write(&shot0, _rw, _rh, &px0);
    let svg_id = app.tree().find_by_tag("svg");
    let svg0 = svg_id.and_then(|id| app.tree().get(id).cloned());
    let ok_ts = match &svg0 {
        Some(n) => {
            n.prop("viewBox") == Some("0 0 24 24")
                && n.prop("stroke-width") == Some("2")
                && n.prop("class") == Some("file-icon")
                && n.prop("innerHTML").map(|s| s.contains("M10 12.5")).unwrap_or(false)
                && n.style.color == crate::vline::style::parse_color("#61afef")
        }
        None => false,
    };
    let prop_ops = app.call_str("setProps", r#"{"name":"README"}"#);
    frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (_rw, _rh, px1) = r.read_offscreen();
    let shot1 = format!("{out_prefix}-fileicon-1.png");
    crate::shot::write(&shot1, _rw, _rh, &px1);
    let svg1 = app.tree().find_by_tag("svg").and_then(|id| app.tree().get(id).cloned());
    let ok_fallback = match &svg1 {
        Some(n) => {
            n.prop("innerHTML")
                .map(|s| s.contains("M14 2v5") && !s.contains("M10 12.5"))
                .unwrap_or(false)
                && n.style.color == crate::vline::style::parse_color("#6d8086")
        }
        None => false,
    };
    let (nodes, texts) = app.tree().reachable();
    let diag = app.diag();
    app.unmount();
    let ok1 = svg_id.is_some() && ok_ts;
    let ok2 = prop_ops > 0 && ok_fallback && texts.is_empty();
    let blue = |p: &[u8]| p[2] > p[0] + 40 && p[2] > 120;
    let gray = |p: &[u8]| p[2] > p[0] && p[2] - p[0] <= 40 && p[0] > 80 && p[0] < 140;
    let (blue0, gray0) = (px0.chunks_exact(4).filter(|p| blue(p)).count(), px0.chunks_exact(4).filter(|p| gray(p)).count());
    let (blue1, gray1) = (px1.chunks_exact(4).filter(|p| blue(p)).count(), px1.chunks_exact(4).filter(|p| gray(p)).count());
    let ok3 = blue0 >= 30 && gray0 < 5 && blue1 < 5 && gray1 >= 20;
    let diag_ok = diag.contains("\"component\":\"FileIcon\"")
        && diag.contains("\"error\":\"\"")
        && diag.contains("\"warn\":\"\"");
    println!("shot-fileicon: svg={svg_id:?} prop_ops={prop_ops} nodes={nodes} texts={} frames={shot0},{shot1}", texts.len());
    println!("shot-fileicon: ts_attrs={ok_ts} fallback={ok_fallback} blue={blue0}->{blue1} gray={gray0}->{gray1} diag={}", diag.trim());
    let fail = !(ok1 && ok2 && ok3 && diag_ok);
    println!("shot-fileicon: node_assert={ok1}{ok2} pixel={ok3} diag={diag_ok} {}",
        if fail { "FAIL" } else { "PASS(FileIcon 属性/回退/像素闭环)" });
    !fail
}

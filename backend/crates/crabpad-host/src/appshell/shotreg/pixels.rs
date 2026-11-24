//! 与渲染同源的分带、文字、字号、描边和阴影像素判据。
use super::*;

impl AppShell {
    pub(in crate::appshell) fn shot_assert(&self, name: &str, w: u32, h: u32, px: &[u8]) -> bool {
        if w == 0 || h == 0 {
            return false;
        }
        let at = |x: u32, y: u32| -> [u8; 3] {
            let i = ((y * w + x) * 4) as usize;
            [px[i], px[i + 1], px[i + 2]]
        };
        let want_bar = self.theme_var_rgb("--chrome");
        let surface = self.theme_var_rgb("--surface");
        let border = self.theme_var_rgb("--border");
        let near = |p: [u8; 3], want: [u8; 3]| -> bool {
            p.iter().zip(want.iter()).all(|(a, b)| (*a as i32 - *b as i32).abs() <= 18)
        };
        let band = at(w / 2, 4);
        let menubar_ok = near(band, want_bar);
        let b = at(w / 2, h - 6);
        let status_ok = near(b, want_bar);
        let text_on = |y0: u32, y1: u32, x0: u32, x1: u32, bg: [u8; 3]| {
            has_contrast_pixel(px, w, y0, y1, x0, x1, bg, 50)
        };
        let ed_rect = self.chrome.as_ref().zip(self.chrome_layout.as_ref())
            .and_then(|(c, l)| editor_rect_from(c.tree(), l, w, h));
        let (ed_x, ed_top) = ed_rect.map(|r| (r[0].max(0.0), r[1].max(0.0))).unwrap_or((0.0, 0.0));
        let frame = frame_rgb_state(border, self.theme_var_rgb("--text"), surface, self.window_focused);
        let edge_ok = near(at(0, h / 2), frame) && near(at(w / 2, 0), frame) && near(at(w / 2, h - 1), frame);
        let shadow_ramp_ok = || -> bool {
            let Some((row, edge)) = card_shadow_row(px, w, h, surface) else {
                println!("shot-app: {name} shadow ramp: 找不到卡片最宽行（卡片缺失或被裁）");
                return false;
            };
            let scrim = row[edge - 200];
            let (plateau, jump, len) = shadow_ramp_stats(&row, edge, scrim, 160);
            let drop = (scrim as i32 - row[edge - 5] as i32).abs();
            println!(
                "shot-app: {name} shadow ramp len={len} plateau={plateau} jump={jump} drop={drop} scrim={scrim}"
            );
            len >= 20 && plateau <= 10 && jump <= 3 && drop >= 6
        };
        match name {
            "base" => {
                let text_present = text_on(4, 100, 0, w / 2, want_bar);
                let (el, et) = (at(0, h / 2), at(w / 2, 0));
                println!("shot-app: frame edge={:?} top={:?} expect={:?}", el, et, frame);
                let ok = menubar_ok && status_ok && text_present && edge_ok;
                if !ok {
                    println!(
                        "shot-app: base FAIL menubar={menubar_ok}(got={band:?} want={want_bar:?}) \
                         status={status_ok}(got={b:?}) text={text_present} edge={edge_ok} \
                         (left={el:?} top={et:?} want={frame:?}) 尺寸={w}x{h}"
                    );
                }
                ok
            }
            "menu" => {
                let col = w * 2 / 5;
                let stop = h / 3;
                let mut popup_hit = false;
                for y in 60..stop {
                    let p = at(col, y);
                    if (p[0] as i32 - surface[0] as i32).abs() <= 12
                        && (p[1] as i32 - surface[1] as i32).abs() <= 12
                        && (p[2] as i32 - surface[2] as i32).abs() <= 12
                    {
                        popup_hit = true;
                        break;
                    }
                }
                let ok = menubar_ok && status_ok && popup_hit;
                if !ok {
                    println!(
                        "shot-app: menu FAIL menubar={menubar_ok} status={status_ok} \
                         popup={popup_hit} 采样列 x={col} y=[60,{stop}) \
                         末样={:?} expect_surface={surface:?} 尺寸={w}x{h}",
                        at(col, stop.saturating_sub(1))
                    );
                }
                ok
            }
            "dialog" => {
                let dim = |c: [u8; 3]| {
                    [(c[0] as f32 * 0.68).round() as u8, (c[1] as f32 * 0.68).round() as u8,
                        (c[2] as f32 * 0.68).round() as u8]
                };
                let x_left = ((w as f32 * 0.08) as u32).min(w.saturating_sub(1));
                let scrim = near(at(x_left, 4), dim(want_bar))
                    && near(at(x_left, h / 2), dim(surface)) && near(at(x_left, h - 6), dim(want_bar));
                let card = text_on(h / 8, h / 2, 0, w, surface);
                scrim && card && shadow_ramp_ok()
            }
            "dialog-hold" => true,
            "settings" => {
                let mut card_hit = false;
                for y in (h / 6)..(h * 5 / 6) {
                    let mut run = 0usize;
                    for x in 0..w {
                        let p = at(x, y);
                        if (p[0] as i32 - surface[0] as i32).abs() <= 12
                            && (p[1] as i32 - surface[1] as i32).abs() <= 12
                            && (p[2] as i32 - surface[2] as i32).abs() <= 12
                        {
                            run += 1;
                            if run >= 200 { card_hit = true; break; }
                        } else { run = 0; }
                    }
                    if card_hit { break; }
                }
                let text = text_on(h / 12, h, w / 8, w - w / 8, surface);
                card_hit && text && shadow_ramp_ok()
            }
            "settings-hold" | "find-frame" | "workspace-frame" => true,
            "find" => {
                let dpi = self.scale.dpi.max(0.25);
                let top = (44.0 * dpi).round() as u32 + 4;
                let mut card_hit = false;
                'find_panel: for y in top..(h / 2) {
                    let mut run = 0usize;
                    for x in (w / 2)..(w - 40) {
                        let p = at(x, y);
                        if (p[0] as i32 - surface[0] as i32).abs() <= 12
                            && (p[1] as i32 - surface[1] as i32).abs() <= 12
                            && (p[2] as i32 - surface[2] as i32).abs() <= 12
                        {
                            run += 1;
                            if run >= 100 { card_hit = true; break 'find_panel; }
                        } else { run = 0; }
                    }
                }
                let text = text_on(44, h / 3, w / 2, w - 40, surface);
                menubar_ok && status_ok && card_hit && text
            }
            "workspace" => {
                let s = self.scale.dpi.max(0.25);
                let pane = (240.0 * s).round() as u32;
                let top = (44.0 * s).round() as u32;
                let text = text_on(top, h - 30, 0, pane, surface);
                let mut edge = false;
                let lo = pane.saturating_sub((6.0 * s).round() as u32);
                let hi = pane + (6.0 * s).round() as u32;
                'outer: for x in lo..hi {
                    let mut run = 0u32;
                    for y in (top..(h - 40)).step_by(2) {
                        let p = at(x, y);
                        if (p[0] as i32 - border[0] as i32).abs() <= 10
                            && (p[1] as i32 - border[1] as i32).abs() <= 10
                            && (p[2] as i32 - border[2] as i32).abs() <= 10
                        {
                            run += 1;
                            if run >= 20 { edge = true; break 'outer; }
                        } else { run = 0; }
                    }
                }
                menubar_ok && status_ok && text && edge
            }
            "theme-light" | "theme-green" | "theme-dark" => {
                let want = match name {
                    "theme-light" => ThemeKind::Light,
                    "theme-green" => ThemeKind::Green,
                    _ => ThemeKind::Dark,
                };
                let dpi = self.scale.dpi.max(0.25);
                let to_u8 = |c: [f32; 4]| -> [u8; 3] {
                    [(c[0] * 255.0).round().clamp(0.0, 255.0) as u8,
                        (c[1] * 255.0).round().clamp(0.0, 255.0) as u8,
                        (c[2] * 255.0).round().clamp(0.0, 255.0) as u8]
                };
                let gx = ((ed_x + 8.0 * dpi) as u32).min(w.saturating_sub(1));
                let gy = ((ed_top + 180.0 * dpi) as u32).min(h.saturating_sub(1));
                let ed = self.editor_theme();
                let gutter = at(gx, gy);
                let kind_ok = self.theme_kind() == want;
                let gutter_ok = near(gutter, to_u8(ed.gutter_bg));
                println!(
                    "shot-app: theme_frame {name} kind={:?} menubar={band:?} status={b:?} gutter={gutter:?} expect_editor={:?}",
                    self.theme_kind(), to_u8(ed.gutter_bg)
                );
                menubar_ok && status_ok && kind_ok && gutter_ok
            }
            "fontsize-20" => {
                let dpi = self.scale.dpi.max(0.25);
                let metric_ok = (self.scale.font_size() - 20.0 * dpi).abs() <= 0.5
                    && (self.scale.line_h() - 30.0 * dpi).abs() <= 0.5;
                let ed = self.editor_theme();
                let to_u8 = |c: [f32; 4]| -> [u8; 3] {
                    [(c[0] * 255.0).round().clamp(0.0, 255.0) as u8,
                        (c[1] * 255.0).round().clamp(0.0, 255.0) as u8,
                        (c[2] * 255.0).round().clamp(0.0, 255.0) as u8]
                };
                let exact = |p: [u8; 3], want: [u8; 3]| -> bool {
                    p.iter().zip(want.iter()).all(|(a, b)| (*a as i32 - *b as i32).abs() <= 4)
                };
                let active = to_u8(ed.gutter_fg_active);
                let inactive = to_u8(ed.gutter_fg);
                let y0 = (ed_top as u32).saturating_add(self.scale.pad() as u32);
                let y1 = ((ed_top + 4.0 * self.scale.line_h()) as u32).min(h);
                let x0 = (ed_x as u32).min(w.saturating_sub(1));
                let x1 = ((ed_x + 24.0 * dpi) as u32).min(w);
                let (mut first_active, mut first_inactive) = (None, None);
                for y in y0..y1 {
                    for x in x0..x1 {
                        let p = at(x, y);
                        if first_active.is_none() && exact(p, active) { first_active = Some(y); }
                        if first_inactive.is_none() && exact(p, inactive) { first_inactive = Some(y); }
                    }
                }
                let spacing = match (first_active, first_inactive) {
                    (Some(a), Some(i)) => (i as f32 - a as f32).abs(),
                    _ => -1.0,
                };
                let glyph_ok = (spacing - self.scale.line_h()).abs() <= 2.0 * dpi.max(1.0);
                println!(
                    "shot-app: fontsize_frame fs={} lh={} dpi={dpi} gutter_dy={spacing} rows={first_active:?}/{first_inactive:?}",
                    self.scale.font_size(), self.scale.line_h()
                );
                metric_ok && glyph_ok && menubar_ok && status_ok
            }
            "fontsize-up" | "fontsize-down" => {
                let up = name == "fontsize-up";
                let Some(before) = self.shot.as_ref().and_then(|s| s.font_before) else {
                    println!("shot-app: fontsize_frame FAIL（点击前 fontSize 未记录）");
                    return false;
                };
                let want = if up { before + 1.0 } else { before - 1.0 };
                let dpi = self.scale.dpi.max(0.25);
                let disk = self.store.root()
                    .and_then(|r| std::fs::read_to_string(r.join("settings.json")).ok())
                    .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                    .and_then(|s| s.get("editor").and_then(|e| e.get("fontSize")).and_then(|v| v.as_f64()));
                let host = self.scale.font_size() as f64 / dpi as f64;
                let host_ok = (host - want).abs() <= 0.05;
                let disk_ok = disk == Some(want);
                println!("shot-app: fontsize_frame want={want} host={host_ok}({host}) disk={disk_ok}({disk:?})");
                host_ok && disk_ok
            }
            "drag-select" => {
                let sel = self.tabs.get(self.active).and_then(|t| t.surface.selection());
                let len = self.tabs.get(self.active).map(|t| t.surface.selection_text().chars().count()).unwrap_or(0);
                let ok = sel.is_some_and(|(s, _)| s.line == 1 && s.col <= 2) && len >= 5;
                println!("shot-app: drag_select_frame sel={sel:?} len={len}");
                ok
            }
            n if n.starts_with("menu-real-") => {
                let panel = self.chrome.as_ref().zip(self.chrome_layout.as_ref()).and_then(|(c, l)| {
                    let t = c.tree();
                    let dd = *t.node_ids_with_class("n-dropdown").first()?;
                    l.rects.get(&dd).copied().filter(|r| r.w > 1.0 && r.h > 1.0)
                });
                let row = self.chrome.as_ref().zip(self.chrome_layout.as_ref()).and_then(|(c, l)| {
                    let t = c.tree();
                    let dd = *t.node_ids_with_class("n-dropdown").first()?;
                    let id = subtree_first_with_class(t, dd, "n-dropdown-option-body")?;
                    l.rects.get(&id).copied().filter(|r| r.w > 1.0 && r.h > 1.0)
                });
                let item_ok = match (panel, row) {
                    (Some(p), Some(r)) => {
                        let bg = at(p.x.max(0.0) as u32, (p.y + 2.0).max(0.0) as u32);
                        let y0 = r.y.max(0.0) as u32;
                        let y1 = ((r.y + r.h) as u32).min(h);
                        let x0 = r.x.max(0.0) as u32;
                        let x1 = ((r.x + r.w) as u32).min(w);
                        y1 > y0 && x1 > x0 && text_on(y0, y1, x0, x1, bg)
                    }
                    _ => false,
                };
                menubar_ok && status_ok && item_ok
            }
            _ => true,
        }
    }
}

fn has_contrast_pixel(px: &[u8], w: u32, y0: u32, y1: u32, x0: u32, x1: u32, bg: [u8; 3], min_dev: i32) -> bool {
    for y in y0..y1.min(y0 + 400) {
        for x in x0..x1.min(x0 + 1200) {
            let i = ((y * w + x) * 4) as usize;
            let dev = (px[i] as i32 - bg[0] as i32).abs()
                .max((px[i + 1] as i32 - bg[1] as i32).abs())
                .max((px[i + 2] as i32 - bg[2] as i32).abs());
            if dev >= min_dev { return true; }
        }
    }
    false
}

pub(in crate::appshell) fn shadow_ramp_stats(row: &[u8], card_left: usize, scrim: u8, reach: usize) -> (usize, usize, usize) {
    let Some(mut x) = card_left.checked_sub(5) else { return (0, 0, 0); };
    if x == 0 { return (0, 0, 0); }
    let stop = x.saturating_sub(reach);
    let mut prev = row[x];
    let (mut plateau, mut run, mut jump, mut len) = (1usize, 1usize, 0usize, 0usize);
    x -= 1;
    while x > stop {
        let l = row[x];
        if (l as i32 - scrim as i32).abs() <= 1 { break; }
        jump = jump.max((l as i32 - prev as i32).abs() as usize);
        run = if l == prev { run + 1 } else { 1 };
        plateau = plateau.max(run);
        len += 1;
        prev = l;
        x -= 1;
    }
    (plateau, jump, len)
}

fn card_shadow_row(px: &[u8], w: u32, h: u32, surface: [u8; 3]) -> Option<(Vec<u8>, usize)> {
    let (mut best, mut best_rows) = (0usize, Vec::new());
    let mut rows: Vec<(Vec<u8>, usize, usize)> = Vec::new();
    for y in 0..h {
        let base = (y * w * 4) as usize;
        let row: Vec<u8> = px[base..base + (w as usize * 4)].chunks_exact(4)
            .map(|p| ((p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000) as u8).collect();
        let (mut run, mut start, mut run_best, mut at) = (0usize, 0usize, 0usize, 0usize);
        for x in 0..row.len() {
            let ok = [0usize, 1, 2].iter()
                .all(|k| (px[base + x * 4 + k] as i32 - surface[*k] as i32).abs() <= 8);
            if ok {
                if run == 0 { start = x; }
                run += 1;
                if run > run_best { run_best = run; at = start; }
            } else { run = 0; }
        }
        match run_best.cmp(&best) {
            std::cmp::Ordering::Greater => { best = run_best; best_rows = vec![rows.len()]; }
            std::cmp::Ordering::Equal if run_best > 0 => best_rows.push(rows.len()),
            _ => {}
        }
        rows.push((row, at, run_best));
    }
    if best < 200 || best_rows.is_empty() { return None; }
    let (row, at, _) = rows[best_rows[best_rows.len() / 2]].clone();
    if at < 210 { return None; }
    Some((row, at))
}

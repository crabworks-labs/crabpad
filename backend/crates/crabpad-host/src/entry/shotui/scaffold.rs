//! 单页面公开组件 API 的命中、状态、布局、计时器及像素验收。
use super::*;

pub(super) fn scene_scaffold(out_prefix: &str) -> bool {
    match std::panic::catch_unwind(|| scene_scaffold_inner(out_prefix)) {
        Ok(pass) => pass,
        Err(_) => {
            println!("shot-scaffold: FAIL(render/layout failure; see preceding diagnostic) frame=960x640");
            false
        }
    }
}

fn scene_scaffold_inner(out_prefix: &str) -> bool {
    let (w, h) = (960, 640);
    let mut r = Renderer::new_offscreen(w, h);
    r.set_clear([0.063, 0.086, 0.094, 1.0]);
    let mut font = FontSystem::new();
    load_bundled_fonts(&mut font);
    let mut swash = SwashCache::new();
    let mut app = new_shot_scene(Some("ScaffoldApp"), None);
    let mut checks = (0usize, 0usize);
    let mut snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (_, _, px0) = r.read_offscreen();
    crate::shot::write(&format!("{out_prefix}-scaffold-0.png"), w, h, &px0);
    let initial = [
        ("scaffold-count", "Count: 0"),
        ("scaffold-switch-state", "Enabled: no"),
        ("scaffold-selection", "Selection: Native"),
    ];
    for (class, want) in initial {
        let actual = scaffold_text(&snapshot.0, class);
        let rect = scaffold_rect(&snapshot, class);
        scaffold_check(&mut checks, class, actual == want && rect.is_some(),
            format!("actual={actual:?} expected={want:?} rect={rect:?} frame={w}x{h}"));
    }
    for class in ["scaffold-root", "scaffold-increment", "scaffold-switch", "scaffold-select", "scaffold-open"] {
        let rect = scaffold_rect(&snapshot, class);
        let valid = rect.is_some_and(|q| q.x >= 0.0 && q.y >= 0.0 && q.x + q.w <= w as f32 + 1.0 && q.y + q.h <= h as f32 + 1.0);
        scaffold_check(&mut checks, "geometry", valid,
            format!("class={class} actual={rect:?} expected=nonzero/in-viewport frame={w}x{h}"));
    }
    let tap = scaffold_tap_class(&mut app, &snapshot, "scaffold-increment");
    scaffold_check(&mut checks, "increment-hit", tap.is_ok(), format!("actual={tap:?} expected=target-subtree frame={w}x{h}"));
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (_, _, px1) = r.read_offscreen();
    let count = scaffold_text(&snapshot.0, "scaffold-count");
    let count_rect = scaffold_rect(&snapshot, "scaffold-count");
    let diff = count_rect.map(|q| scaffold_pixel_diff(&px0, &px1, w, h, q)).unwrap_or(0);
    scaffold_check(&mut checks, "increment-value", count == "Count: 1",
        format!("actual={count:?} expected=Count:1 rect={count_rect:?} frame={w}x{h}"));
    scaffold_check(&mut checks, "increment-pixels", diff > 0,
        format!("actual={diff} expected=>0 rect={count_rect:?} frame={w}x{h}"));
    let thumb_before = scaffold_rect(&snapshot, "n-switch__button");
    let tap = scaffold_tap_class(&mut app, &snapshot, "scaffold-switch");
    scaffold_check(&mut checks, "switch-hit", tap.is_ok(), format!("actual={tap:?} expected=target-subtree frame={w}x{h}"));
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let state = scaffold_text(&snapshot.0, "scaffold-switch-state");
    let checked = snapshot.0.find_by_class("scaffold-switch")
        .and_then(|id| snapshot.0.get(id)).and_then(|n| n.prop("aria-checked"));
    scaffold_check(&mut checks, "switch-state", state == "Enabled: yes" && checked == Some("true"),
        format!("actual={state:?} aria-checked={checked:?} expected=yes/true frame={w}x{h}"));
    let thumb_after = scaffold_rect(&snapshot, "n-switch__button");
    let moved = thumb_before.zip(thumb_after).is_some_and(|(a, b)| (b.x - a.x - 18.0).abs() <= 1.0 && (b.w - 18.0).abs() <= 1.0);
    scaffold_check(&mut checks, "switch-thumb", moved,
        format!("actual={thumb_before:?}->{thumb_after:?} expected=delta-x:18/thumb-width:18 frame={w}x{h}"));
    let (_, _, switched) = r.read_offscreen();
    let thumb_pixel = thumb_after.map(|q| px_at(&switched, w, (q.x + q.w * 0.5) as u32, (q.y + q.h * 0.5) as u32));
    let old_pixel = thumb_before.map(|q| px_at(&switched, w, (q.x + q.w * 0.5) as u32, (q.y + q.h * 0.5) as u32));
    let white = |p: [u8; 4]| p[0] > 225 && p[1] > 225 && p[2] > 225;
    let pixels = thumb_pixel.is_some_and(white) && old_pixel.is_some_and(|p| !white(p));
    scaffold_check(&mut checks, "switch-thumb-pixels", pixels,
        format!("actual_new={thumb_pixel:?} actual_old={old_pixel:?} expected=white-at-right/not-white-at-left frame={w}x{h}"));
    let tap = scaffold_tap_class(&mut app, &snapshot, "n-base-selection");
    scaffold_check(&mut checks, "select-open-hit", tap.is_ok(), format!("actual={tap:?} expected=target-subtree frame={w}x{h}"));
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let rows = snapshot.0.node_ids_with_class("n-base-select-option");
    let web = rows.iter().copied().find(|id| scaffold_node_text(&snapshot.0, *id).trim() == "Web" && snapshot.1.rects.contains_key(id));
    scaffold_check(&mut checks, "select-rows", web.is_some(),
        format!("actual_rows={} target={web:?} expected=Web-option-after-RO frame={w}x{h}", rows.len()));
    let (_, _, px2) = r.read_offscreen();
    crate::shot::write(&format!("{out_prefix}-scaffold-select.png"), w, h, &px2);
    let live_targets: Vec<(String, serde_json::Value)> = [
        ("increment", "scaffold-increment"), ("switch", "scaffold-switch"),
        ("select", "n-base-selection"), ("open", "scaffold-open"),
    ].into_iter().filter_map(|(name, class)| {
        let q = scaffold_rect(&snapshot, class)?;
        Some((name.to_string(), serde_json::json!([q.x + q.w * 0.5, q.y + q.h * 0.5])))
    }).collect();
    let mut live = serde_json::Map::from_iter(live_targets);
    live.insert("viewport".into(), serde_json::json!([w, h]));
    let mut regions = serde_json::Map::new();
    for (name, class) in [("count", "scaffold-count"), ("switchState", "scaffold-switch-state"), ("selection", "scaffold-selection"), ("switch", "scaffold-switch")] {
        if let Some(q) = scaffold_rect(&snapshot, class) {
            regions.insert(name.into(), serde_json::json!([q.x, q.y, q.w, q.h]));
        }
    }
    live.insert("regions".into(), regions.into());
    if let Some(q) = web.and_then(|id| snapshot.1.rects.get(&id)) {
        live.insert("option".into(), serde_json::json!([q.x + q.w * 0.5, q.y + q.h * 0.5]));
    }
    let tap = web.ok_or_else(|| "Web option missing".to_string()).and_then(|id| scaffold_tap_id(&mut app, &snapshot, id));
    scaffold_check(&mut checks, "select-option-hit", tap.is_ok(), format!("actual={tap:?} expected=Web-option frame={w}x{h}"));
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let choice = scaffold_text(&snapshot.0, "scaffold-selection");
    let label = scaffold_text(&snapshot.0, "n-base-selection");
    let menu_open = snapshot.0.node_ids_with_class("n-base-select-menu").iter().any(|id| snapshot.1.rects.get(id).is_some_and(|q| q.w > 0.0 && q.h > 0.0));
    scaffold_check(&mut checks, "select-value", choice == "Selection: Web" && label.contains("Web"),
        format!("actual={choice:?} label={label:?} expected=Selection:Web/Web frame={w}x{h}"));
    scaffold_check(&mut checks, "select-closed", !menu_open,
        format!("actual_menu_open={menu_open} expected=false(missing-or-display:none) frame={w}x{h}"));
    let (_, _, updated) = r.read_offscreen();
    crate::shot::write(&format!("{out_prefix}-scaffold-updated.png"), w, h, &updated);
    let tap = scaffold_tap_class(&mut app, &snapshot, "scaffold-open");
    scaffold_check(&mut checks, "overlay-open-hit", tap.is_ok(), format!("actual={tap:?} expected=target-subtree frame={w}x{h}"));
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let dialog = scaffold_rect(&snapshot, "scaffold-dialog");
    scaffold_check(&mut checks, "overlay-visible", dialog.is_some(),
        format!("actual={dialog:?} expected=nonzero-dialog frame={w}x{h}"));
    let (_, _, px3) = r.read_offscreen();
    crate::shot::write(&format!("{out_prefix}-scaffold-overlay.png"), w, h, &px3);
    let centered = dialog.is_some_and(|q| (q.w - 360.0).abs() <= 1.0
        && (q.x + q.w * 0.5 - w as f32 * 0.5).abs() <= 1.0
        && (q.y + q.h * 0.5 - h as f32 * 0.5).abs() <= 1.0);
    scaffold_check(&mut checks, "overlay-centered", centered,
        format!("actual={dialog:?} expected=width:360/center:480,320 frame={w}x{h}"));
    // 内容包围和背景独立断言，防止参照帧与活窗一起画错。
    for class in ["scaffold-dialog-title", "scaffold-dialog-description", "scaffold-close"] {
        let child = scaffold_rect(&snapshot, class);
        let contained = dialog.zip(child).is_some_and(|(outer, inner)| scaffold_contains(outer, inner));
        scaffold_check(&mut checks, "overlay-content-contained", contained,
            format!("class={class} card={dialog:?} actual={child:?} expected=fully-inside-card frame={w}x{h}"));
        let sample = dialog.zip(child).and_then(|(outer, inner)| {
            let point = (outer.x + 8.0, inner.y + inner.h * 0.5);
            (point.0 >= 0.0 && point.0 < w as f32 && point.1 >= 0.0 && point.1 < h as f32)
                .then(|| (point, px_at(&px3, w, point.0 as u32, point.1 as u32)))
        });
        let background = sample.is_some_and(|(_, pixel)| pixel[..3].iter().zip([24u8, 24, 28])
            .all(|(actual, expected)| actual.abs_diff(expected) <= 2));
        scaffold_check(&mut checks, "overlay-background-coverage", background,
            format!("class={class} actual={sample:?} expected=dark-card-rgb:24,24,28/tolerance:2 frame={w}x{h}"));
    }
    if let Some(q) = scaffold_rect(&snapshot, "scaffold-close") {
        live.insert("close".into(), serde_json::json!([q.x + q.w * 0.5, q.y + q.h * 0.5]));
    }
    let targets = format!("{out_prefix}-scaffold-targets.json");
    let saved = std::fs::write(&targets, serde_json::to_vec_pretty(&live).unwrap());
    scaffold_check(&mut checks, "live-targets", saved.is_ok() && live.len() == 8,
        format!("actual_keys={} write={saved:?} expected=8-target-fields path={targets} frame={w}x{h}", live.len()));
    let counter = scaffold_rect(&snapshot, "scaffold-increment");
    let blocked = counter.and_then(|q| snapshot.1.hit_test(&snapshot.0, q.x + q.w * 0.5, q.y + q.h * 0.5));
    let backdrop = snapshot.0.find_by_class("scaffold-backdrop");
    scaffold_check(&mut checks, "overlay-blocks-background", blocked.is_some() && blocked == backdrop,
        format!("actual_hit={blocked:?} expected_backdrop={backdrop:?} counter={counter:?} frame={w}x{h}"));
    let blocked_ops = counter.zip(blocked).and_then(|(q, id)| app.tap_press(id, q.x + q.w * 0.5, q.y + q.h * 0.5));
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let count = scaffold_text(&snapshot.0, "scaffold-count");
    scaffold_check(&mut checks, "overlay-background-click", count == "Count: 1" && scaffold_overlay_gone(&snapshot),
        format!("actual_count={count:?} ops={blocked_ops:?} expected=Count:1/backdrop-dismiss frame={w}x{h}"));
    let tap = scaffold_tap_class(&mut app, &snapshot, "scaffold-open");
    scaffold_check(&mut checks, "overlay-open-for-close", tap.is_ok(), format!("actual={tap:?} expected=open-button frame={w}x{h}"));
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let tap = scaffold_tap_class(&mut app, &snapshot, "scaffold-close");
    scaffold_check(&mut checks, "overlay-close-hit", tap.is_ok(), format!("actual={tap:?} expected=close-button frame={w}x{h}"));
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let count = scaffold_text(&snapshot.0, "scaffold-count");
    scaffold_check(&mut checks, "overlay-close", scaffold_overlay_gone(&snapshot) && count == "Count: 1",
        format!("actual_count={count:?} dialog={:?} expected=Count:1/no-dialog frame={w}x{h}", scaffold_rect(&snapshot, "scaffold-dialog")));
    let tap = scaffold_tap_class(&mut app, &snapshot, "scaffold-increment");
    scaffold_check(&mut checks, "background-restored-hit", tap.is_ok(), format!("actual={tap:?} expected=increment-button frame={w}x{h}"));
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let count = scaffold_text(&snapshot.0, "scaffold-count");
    scaffold_check(&mut checks, "background-restored-value", count == "Count: 2", format!("actual={count:?} expected=Count:2 frame={w}x{h}"));
    let tap = scaffold_tap_class(&mut app, &snapshot, "scaffold-open");
    scaffold_check(&mut checks, "overlay-reopen", tap.is_ok(), format!("actual={tap:?} expected=open-button frame={w}x{h}"));
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let dismiss = scaffold_rect(&snapshot, "scaffold-increment").ok_or_else(|| "counter rect missing".to_string()).and_then(|q| {
        let (x, y) = (q.x + q.w * 0.5, q.y + q.h * 0.5);
        let hit = snapshot.1.hit_test(&snapshot.0, x, y);
        if hit != snapshot.0.find_by_class("scaffold-backdrop") || hit.is_none() {
            return Err(format!("hit={hit:?} expected=backdrop point={x},{y}"));
        }
        Ok(app.tap_press(hit.unwrap(), x, y))
    });
    scaffold_check(&mut checks, "backdrop-hit", dismiss.is_ok(), format!("actual={dismiss:?} expected=backdrop frame={w}x{h}"));
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let count = scaffold_text(&snapshot.0, "scaffold-count");
    scaffold_check(&mut checks, "backdrop-dismiss", scaffold_overlay_gone(&snapshot) && count == "Count: 2",
        format!("actual_count={count:?} dialog={:?} expected=Count:2/no-dialog frame={w}x{h}", scaffold_rect(&snapshot, "scaffold-dialog")));
    let restored = scaffold_rect(&snapshot, "scaffold-increment").and_then(|q| snapshot.1.hit_test(&snapshot.0, q.x + q.w * 0.5, q.y + q.h * 0.5));
    let increment = snapshot.0.find_by_class("scaffold-increment");
    scaffold_check(&mut checks, "final-background-hit", restored.is_some() && restored == increment,
        format!("actual_hit={restored:?} expected_increment={increment:?} frame={w}x{h}"));
    let (_, _, px4) = r.read_offscreen();
    crate::shot::write(&format!("{out_prefix}-scaffold-final.png"), w, h, &px4);
    for (name, class) in [("delay", "scaffold-delay"), ("cancelDelay", "scaffold-delay-cancel")] {
        if let Some(q) = scaffold_rect(&snapshot, class) {
            live.insert(name.into(), serde_json::json!([q.x + q.w * 0.5, q.y + q.h * 0.5]));
        }
    }
    let timer_rect = scaffold_rect(&snapshot, "scaffold-delayed-count");
    if let Some(q) = timer_rect {
        if let Some(regions) = live.get_mut("regions").and_then(|value| value.as_object_mut()) {
            regions.insert("delayedCount".into(), serde_json::json!([q.x, q.y, q.w, q.h]));
        }
    }
    let saved = std::fs::write(&targets, serde_json::to_vec_pretty(&live).unwrap());
    scaffold_check(&mut checks, "timer-targets", saved.is_ok() && live.len() == 10 && timer_rect.is_some(),
        format!("keys={} write={saved:?} rect={timer_rect:?} expected=10-fields frame={w}x{h}", live.len()));
    let tap = scaffold_tap_class(&mut app, &snapshot, "scaffold-delay");
    let ops_free = tap.as_ref().is_ok_and(|result| result.ends_with(" ops=0"));
    let wait = app.timer_wait_ms();
    scaffold_check(&mut checks, "timer-arm", ops_free && app.has_pump_timers() && preview_timer_wait(&wait).is_some(),
        format!("actual={tap:?} wait={wait:?} expected=delay-button/ops:0/pending-deadline frame={w}x{h}"));
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let before = scaffold_text(&snapshot.0, "scaffold-delayed-count");
    scaffold_check(&mut checks, "timer-before", before == "Delayed: 0", format!("actual={before:?} expected=Delayed:0 frame={w}x{h}"));
    app.host().frame_clock().advance(std::time::Duration::from_millis(1050));
    app.pump_timers();
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (_, _, timed) = r.read_offscreen();
    let value = scaffold_text(&snapshot.0, "scaffold-delayed-count");
    let diff = timer_rect.map(|q| scaffold_pixel_diff(&px4, &timed, w, h, q)).unwrap_or(0);
    scaffold_check(&mut checks, "timer-fired", value == "Delayed: 1" && diff > 0,
        format!("actual={value:?} changed_pixels={diff} expected=Delayed:1/pixels>0 frame={w}x{h}"));
    crate::shot::write(&format!("{out_prefix}-scaffold-timer.png"), w, h, &timed);
    let arm = scaffold_tap_class(&mut app, &snapshot, "scaffold-delay");
    let cancel = scaffold_tap_class(&mut app, &snapshot, "scaffold-delay-cancel");
    app.host().frame_clock().advance(std::time::Duration::from_millis(1050));
    app.pump_timers();
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let value = scaffold_text(&snapshot.0, "scaffold-delayed-count");
    scaffold_check(&mut checks, "timer-cancel", arm.is_ok() && cancel.is_ok() && value == "Delayed: 1",
        format!("arm={arm:?} cancel={cancel:?} actual={value:?} expected=Delayed:1 frame={w}x{h}"));
    let (_, _, message_base) = r.read_offscreen();
    crate::shot::write(&format!("{out_prefix}-scaffold-message-base.png"), w, h, &message_base);
    if let Some(q) = scaffold_rect(&snapshot, "scaffold-message") {
        live.insert("message".into(), serde_json::json!([q.x + q.w * 0.5, q.y + q.h * 0.5]));
    }
    let tap = scaffold_tap_class(&mut app, &snapshot, "scaffold-message");
    scaffold_check(&mut checks, "message-trigger", tap.is_ok(), format!("actual={tap:?} expected=ordinary-button frame={w}x{h}"));
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let message_rect = scaffold_rect(&snapshot, "n-message");
    let message_text_rect = scaffold_rect(&snapshot, "n-message__content");
    let message_close_rect = scaffold_rect(&snapshot, "n-message__close");
    let label = scaffold_text(&snapshot.0, "n-message__content");
    let placed = scaffold_message_geometry(message_rect, message_text_rect, message_close_rect, w, h);
    scaffold_check(&mut checks, "message-geometry", placed && label == "Preview message 1",
        format!("rect={message_rect:?} text_rect={message_text_rect:?} close_rect={message_close_rect:?} text={label:?} expected=contained/top-right:12px/text:Preview-message-1 frame={w}x{h}"));
    let (_, _, message_open) = r.read_offscreen();
    // 独立 RGB 期望，不能让同一渲染器的错误参照互相证明。
    for (name, class, expected, minimum) in [
        ("messageSuccessIcon", "n-message__icon", [99, 226, 183], 100),
        ("messageCloseIcon", "n-message__close", [167, 167, 170], 10),
    ] {
        let icon = scaffold_svg(&snapshot, class);
        let color = icon.and_then(|(id, _)| snapshot.0.get(id)).and_then(|node| node.style.color);
        let sampled = icon.and_then(|(_, rect)| scaffold_color_pixels(&message_open, w, h, rect, expected));
        let ok = sampled.is_some_and(|(matched, black, total)| scaffold_icon_color_ok(matched, black, total, minimum));
        scaffold_check(&mut checks, name, ok,
            format!("svg={icon:?} computed_color={color:?} matched/black/total={sampled:?} expected=rgb{expected:?}/matched>={minimum}/coverage<=75%/black=0 tolerance=2 frame={w}x{h}"));
        if let Some((_, q)) = icon {
            if let Some(regions) = live.get_mut("regions").and_then(|value| value.as_object_mut()) {
                regions.insert(name.into(), serde_json::json!([q.x, q.y, q.w, q.h]));
            }
        }
    }
    let pixels = message_rect.map(|q| scaffold_pixel_diff(&message_base, &message_open, w, h, q)).unwrap_or(0);
    let area = message_rect.map(|q| (q.w * q.h) as usize).unwrap_or(0);
    let glyphs = message_text_rect.map(|q| {
        let mut count = 0;
        for y in q.y.max(0.0) as u32..(q.y + q.h).ceil().min(h as f32) as u32 {
            for x in q.x.max(0.0) as u32..(q.x + q.w).ceil().min(w as f32) as u32 {
                let p = px_at(&message_open, w, x, y);
                if p[0] > 130 && p[1] > 130 && p[2] > 130 { count += 1; }
            }
        }
        count
    }).unwrap_or(0);
    scaffold_check(&mut checks, "message-pixels", area > 0 && pixels > area / 2 && glyphs > 40,
        format!("changed={pixels}/{area} glyphs={glyphs} text_rect={message_text_rect:?} expected=changed>50%/bright-glyphs>40 frame={w}x{h}"));
    crate::shot::write(&format!("{out_prefix}-scaffold-message-open.png"), w, h, &message_open);
    if let Some(q) = message_rect {
        if let Some(regions) = live.get_mut("regions").and_then(|value| value.as_object_mut()) {
            regions.insert("message".into(), serde_json::json!([q.x, q.y, q.w, q.h]));
        }
    }
    if let Some(q) = message_close_rect {
        live.insert("messageClose".into(), serde_json::json!([q.x + q.w * 0.5, q.y + q.h * 0.5]));
    }
    let saved = std::fs::write(&targets, serde_json::to_vec_pretty(&live).unwrap());
    scaffold_check(&mut checks, "message-targets", saved.is_ok() && live.len() == 12 && message_rect.is_some() && message_close_rect.is_some(),
        format!("keys={} write={saved:?} close={message_close_rect:?} expected=12-fields/message-ROI frame={w}x{h}", live.len()));
    let hit = scaffold_rect(&snapshot, "scaffold-increment").and_then(|q| snapshot.1.hit_test(&snapshot.0, q.x + q.w * 0.5, q.y + q.h * 0.5));
    scaffold_check(&mut checks, "message-background-hit", hit.is_some() && hit == snapshot.0.find_by_class("scaffold-increment"),
        format!("actual={hit:?} expected=increment-not-message-container frame={w}x{h}"));
    app.host().frame_clock().advance(std::time::Duration::from_millis(2100));
    app.pump_timers();
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (_, _, message_closed) = r.read_offscreen();
    let remaining_pixels = message_rect.map(|q| scaffold_pixel_diff(&message_base, &message_closed, w, h, q)).unwrap_or(usize::MAX);
    let gone = snapshot.0.find_by_class("n-message-container").is_none();
    scaffold_check(&mut checks, "message-auto-close", gone && remaining_pixels == 0,
        format!("container_gone={gone} remaining_pixels={remaining_pixels} expected=true/0 frame={w}x{h}"));
    crate::shot::write(&format!("{out_prefix}-scaffold-message-closed.png"), w, h, &message_closed);
    let tap = scaffold_tap_class(&mut app, &snapshot, "scaffold-message");
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let close = scaffold_tap_class(&mut app, &snapshot, "n-message__close");
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    scaffold_check(&mut checks, "message-manual-close", tap.is_ok() && close.is_ok() && snapshot.0.find_by_class("n-message-container").is_none(),
        format!("trigger={tap:?} close={close:?} expected=message-gone frame={w}x{h}"));
    let diag = app.diag();
    let clean = diag.contains("\"component\":\"ScaffoldApp\"") && diag.contains("\"error\":\"\"") && diag.contains("\"warn\":\"\"");
    scaffold_check(&mut checks, "diag", clean, format!("actual={diag} expected=ScaffoldApp/no-error/no-warn frame={w}x{h}"));
    app.unmount();
    let remaining = app.timer_wait_ms();
    scaffold_check(&mut checks, "timer-unmount", remaining == "-1",
        format!("actual_wait={remaining:?} expected=-1(no-pending-work) frame={w}x{h}"));
    println!("shot-scaffold: checks={} failed={} {}(single-page author API)", checks.0, checks.1, if checks.1 == 0 { "PASS" } else { "FAIL" });
    checks.1 == 0
}

fn scaffold_check(checks: &mut (usize, usize), name: &str, ok: bool, detail: String) {
    checks.0 += 1;
    checks.1 += usize::from(!ok);
    println!("shot-scaffold: {name} {}({detail})", if ok { "PASS" } else { "FAIL" });
}

fn scaffold_node_text(tree: &crate::vline::Tree, id: u32) -> String {
    let Some(n) = tree.get(id) else { return String::new() };
    if n.kind == crate::vline::tree::Kind::Comment { return String::new() }
    let mut text = n.text.clone();
    for child in &n.children { text.push_str(&scaffold_node_text(tree, *child)); }
    text
}

pub(in crate::entry) fn scaffold_text(tree: &crate::vline::Tree, class: &str) -> String {
    tree.find_by_class(class).map(|id| scaffold_node_text(tree, id)).unwrap_or_default()
}

pub(in crate::entry) fn scaffold_rect(snapshot: &(crate::vline::Tree, VLayout), class: &str) -> Option<crate::vline::AbsRect> {
    let id = snapshot.0.find_by_class(class)?;
    snapshot.1.rects.get(&id).copied().filter(|q| q.w > 0.0 && q.h > 0.0)
}

pub(in crate::entry) fn scaffold_message_geometry(
    message: Option<crate::vline::AbsRect>, text: Option<crate::vline::AbsRect>,
    close: Option<crate::vline::AbsRect>, w: u32, h: u32,
) -> bool {
    let (Some(message), Some(text), Some(close)) = (message, text, close) else { return false };
    let viewport = crate::vline::AbsRect { x: 0.0, y: 0.0, w: w as f32, h: h as f32 };
    scaffold_contains(viewport, message) && scaffold_contains(message, text) && scaffold_contains(message, close)
        && message.w >= 150.0 && message.h >= 35.0 && message.x > w as f32 * 0.5
        && (message.x + message.w - (w as f32 - 12.0)).abs() <= 2.0 && (message.y - 12.0).abs() <= 2.0
}

pub(in crate::entry) fn scaffold_contains(outer: crate::vline::AbsRect, inner: crate::vline::AbsRect) -> bool {
    [outer.x, outer.y, outer.w, outer.h, inner.x, inner.y, inner.w, inner.h].iter().all(|v| v.is_finite())
        && outer.w > 0.0 && outer.h > 0.0 && inner.w > 0.0 && inner.h > 0.0
        && inner.x >= outer.x - 1.0 && inner.y >= outer.y - 1.0
        && inner.x + inner.w <= outer.x + outer.w + 1.0
        && inner.y + inner.h <= outer.y + outer.h + 1.0
}

pub(in crate::entry) fn scaffold_overlay_gone(snapshot: &(crate::vline::Tree, VLayout)) -> bool {
    ["scaffold-backdrop", "scaffold-dialog"].iter().all(|class| {
        snapshot.0.find_by_class(class).is_none_or(|id| {
            snapshot.0.get(id).is_some_and(|n| n.style.display == Some(crate::vline::style::DisplayKind::None))
        })
    })
}

pub(in crate::entry) fn scaffold_tap_class(app: &mut VlineApp, snapshot: &(crate::vline::Tree, VLayout), class: &str) -> Result<String, String> {
    let id = snapshot.0.find_by_class(class).ok_or_else(|| format!("missing class={class}"))?;
    scaffold_tap_id(app, snapshot, id)
}

fn scaffold_tap_id(app: &mut VlineApp, snapshot: &(crate::vline::Tree, VLayout), id: u32) -> Result<String, String> {
    let rect = snapshot.1.rects.get(&id).ok_or_else(|| format!("missing rect node={id}"))?;
    if rect.w <= 0.0 || rect.h <= 0.0 { return Err(format!("zero rect node={id} rect={rect:?}")); }
    let (x, y) = (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5);
    let hit = snapshot.1.hit_test(&snapshot.0, x, y).ok_or_else(|| format!("no hit target={id} rect={rect:?}"))?;
    let mut cur = Some(hit);
    while let Some(nid) = cur {
        if nid == id {
            let ops = app.tap_press(hit, x, y).ok_or_else(|| format!("no press-chain hit={hit}"))?;
            return Ok(format!("target={id} hit={hit} rect={rect:?} ops={ops}"));
        }
        cur = snapshot.0.get(nid).and_then(|n| n.parent);
    }
    Err(format!("hit={hit} outside target={id} rect={rect:?}"))
}

fn scaffold_svg(snapshot: &(crate::vline::Tree, VLayout), class: &str) -> Option<(u32, crate::vline::AbsRect)> {
    fn find(tree: &crate::vline::Tree, id: u32) -> Option<u32> {
        let node = tree.get(id)?;
        if node.tag == "svg" { return Some(id); }
        node.children.iter().find_map(|&child| find(tree, child))
    }
    let id = find(&snapshot.0, snapshot.0.find_by_class(class)?)?;
    let rect = snapshot.1.rects.get(&id).copied()?;
    Some((id, rect))
}

pub(in crate::entry) fn scaffold_icon_color_ok(matched: usize, black: usize, total: usize, minimum: usize) -> bool {
    matched >= minimum && matched <= total * 3 / 4 && black == 0
}

pub(in crate::entry) fn scaffold_color_pixels(pixels: &[u8], w: u32, h: u32, rect: crate::vline::AbsRect, expected: [u8; 3]) -> Option<(usize, usize, usize)> {
    if pixels.len() != w as usize * h as usize * 4
        || ![rect.x, rect.y, rect.w, rect.h].iter().all(|v| v.is_finite())
        || rect.x < 0.0 || rect.y < 0.0 || rect.w <= 0.0 || rect.h <= 0.0
        || rect.x + rect.w > w as f32 || rect.y + rect.h > h as f32 { return None; }
    let (mut matched, mut black, mut total) = (0, 0, 0);
    for y in rect.y.floor() as u32..(rect.y + rect.h).ceil() as u32 {
        for x in rect.x.floor() as u32..(rect.x + rect.w).ceil() as u32 {
            let p = px_at(pixels, w, x, y);
            matched += usize::from((0..3).all(|i| p[i].abs_diff(expected[i]) <= 2));
            black += usize::from(p[..3].iter().all(|&v| v <= 2));
            total += 1;
        }
    }
    Some((matched, black, total))
}

fn scaffold_pixel_diff(a: &[u8], b: &[u8], w: u32, h: u32, rect: crate::vline::AbsRect) -> usize {
    let mut changed = 0;
    for y in (rect.y.max(0.0) as u32)..((rect.y + rect.h).ceil().min(h as f32) as u32) {
        for x in (rect.x.max(0.0) as u32)..((rect.x + rect.w).ceil().min(w as f32) as u32) {
            let i = ((y * w + x) * 4) as usize;
            if a[i..i + 4] != b[i..i + 4] { changed += 1; }
        }
    }
    changed
}

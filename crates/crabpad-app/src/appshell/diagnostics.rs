//! 环境变量门控的活窗诊断和 F12 层叠 HUD；关闭时不改变业务或截图终态。
use super::*;

pub(super) static DIAG_BG_DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub(super) static DIAG_BG_SF_DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(super) fn diag_click_log(msg: &str) {
    use std::sync::OnceLock;
    static T0: OnceLock<std::time::Instant> = OnceLock::new();
    let t0 = T0.get_or_init(std::time::Instant::now);
    println!("diag-click: +{}ms {msg}", t0.elapsed().as_millis());
}

pub(super) fn diag_click_on() -> bool {
    std::env::var("CRABPAD_DIAG_CLICK").is_ok()
}

pub(super) fn maybe_diag_bg_search(app: &mut AppShell, root: &str) {
    use std::sync::atomic::Ordering;
    if DIAG_BG_DONE.swap(true, Ordering::SeqCst) { return; }
    let payload = serde_json::json!({
        "t": "searchInFiles", "root": root, "pattern": "CrabPad",
        "caseSensitive": false, "wholeWord": false, "filters": [],
    }).to_string();
    println!("diag-bg: 自检派发 searchInFiles(root={root}) 到桥入口");
    let out = app.bridge_command(&payload);
    println!("diag-bg: 桥入口返回 {}", match out {
        BridgeOutcome::Deferred => "Deferred（已交后台）".to_string(),
        BridgeOutcome::Silent => "Silent".to_string(),
        BridgeOutcome::Reply(_) => "Reply（同步回包）".to_string(),
        BridgeOutcome::Replies(v) => format!("Replies({})", v.len()),
    });
}

pub(super) fn maybe_diag_bg_searchfile(app: &mut AppShell, path: &str) {
    use std::sync::atomic::Ordering;
    if DIAG_BG_SF_DONE.swap(true, Ordering::SeqCst) { return; }
    let payload = serde_json::json!({
        "t": "searchFile", "seq": 99, "path": path, "encoding": "UTF-8",
        "conditions": [{ "connector": null, "rule": "contains", "text": "CrabPad", "caseSensitive": false }],
    }).to_string();
    println!("diag-bg-sf: 自检派发 searchFile(path={path}) 到桥入口（多包投递）");
    let out = app.bridge_command(&payload);
    println!("diag-bg-sf: 桥入口返回 {}", match out {
        BridgeOutcome::Deferred => "Deferred（已交后台，回包经 post_to_ui 逐条投递）".to_string(),
        BridgeOutcome::Silent => "Silent（conditions 非法被丢弃）".to_string(),
        BridgeOutcome::Reply(_) => "Reply（同步回包）".to_string(),
        BridgeOutcome::Replies(v) => format!("Replies({})", v.len()),
    });
}

pub(super) fn maybe_diag_store(app: &mut AppShell) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static DIAG_STORE_DONE: AtomicBool = AtomicBool::new(false);
    if std::env::var("CRABPAD_DIAG_STORE").is_err() || DIAG_STORE_DONE.swap(true, Ordering::SeqCst) { return; }
    let host_n = app.tabs.len();
    let host_path = app.tabs.get(app.active).and_then(|t| t.path.as_ref())
        .map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| "-".into());
    let host_lines = app.tabs.get(app.active).map(|t| t.surface.line_count()).unwrap_or(0);
    let (count, paths, active) = match app.chrome.as_mut() {
        Some(c) => (c.call_str_ret_arg("probeStore", "count"), c.call_str_ret_arg("probeStore", "paths"), c.call_str_ret_arg("probeStore", "active")),
        None => ("(无 chrome)".to_string(), "(无 chrome)".to_string(), "(无 chrome)".to_string()),
    };
    println!("diag-store: 宿主 tabs={host_n} active_path={host_path} 宿主行数={host_lines}");
    println!("diag-store: 前端 store count={count} paths={paths} active={active}");
}

/// 双向写入可见性检验单一 rope，完成后还原基线，不改用户文档。
pub(super) fn maybe_diag_rope(app: &mut AppShell) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static DIAG_ROPE_DONE: AtomicBool = AtomicBool::new(false);
    if std::env::var("CRABPAD_DIAG_ROPE").is_err() || DIAG_ROPE_DONE.swap(true, Ordering::SeqCst) { return; }
    let Some(tab) = app.tabs.get(app.active) else { println!("diag-rope: 无活动标签"); return; };
    let path = tab.path.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| "-".into());
    let host_before = tab.surface.text();
    let uris = match app.chrome.as_mut() {
        Some(c) => c.call_str_ret_arg("probeStore", "tabUris"),
        None => "(无 chrome)".to_string(),
    };
    let front_before = {
        let payload = serde_json::json!({ "path": path }).to_string();
        match app.chrome.as_mut() {
            Some(c) => c.call_str_ret_arg("probeTextOfPath", &payload),
            None => "(无 chrome)".to_string(),
        }
    };
    let registered = match app.chrome.as_ref() { Some(c) => c.kernel().borrow().registered_count(), None => 0 };
    println!("diag-rope: path={path} 登记数={registered}");
    println!("diag-rope: 前端标签 {uris}");
    println!("diag-rope: 基线一致={} (宿主 {} 字符 / 前端 {} 字符)",
        host_before == front_before, host_before.chars().count(), front_before.chars().count());
    const MARK_HOST: &str = "ZZHOSTWRITE";
    if let Some(t) = app.tabs.get_mut(app.active) {
        t.surface.set_caret(crate::edit::doc::Pos { line: 1, col: 1 });
        t.surface.insert_at_caret(MARK_HOST);
    }
    let payload = serde_json::json!({ "path": path }).to_string();
    let after_host_write = match app.chrome.as_mut() {
        Some(c) => c.call_str_ret_arg("probeTextOfPath", &payload), None => String::new(),
    };
    println!("diag-rope: 宿主写后 前端可见={} 前端前缀={:?}",
        after_host_write.starts_with(MARK_HOST), after_host_write.chars().take(24).collect::<String>());
    const MARK_FRONT: &str = "ZZFRONTWRITE";
    let wpayload = serde_json::json!({ "op": "setValue", "text": format!("{MARK_FRONT}{host_before}"), "path": path }).to_string();
    let w = match app.chrome.as_mut() {
        Some(c) => c.call_str_ret_arg("probeWrite", &wpayload), None => "(无 chrome)".to_string(),
    };
    let host_after_front = app.tabs[app.active].surface.text();
    println!("diag-rope: 前端写({w}) 宿主可见={} 宿主前缀={:?}",
        host_after_front.starts_with(MARK_FRONT), host_after_front.chars().take(24).collect::<String>());
    println!("diag-rope: 结论 同一份 rope={}", after_host_write.starts_with(MARK_HOST) && host_after_front.starts_with(MARK_FRONT));
    if let Some(t) = app.tabs.get_mut(app.active) {
        let d = t.surface.doc_handle();
        let mut d = d.borrow_mut();
        let len = d.len_chars();
        if len > 0 { d.remove(0..len); }
        if !host_before.is_empty() { d.insert(0, &host_before); }
    }
    let restored = app.tabs[app.active].surface.text() == host_before;
    println!("diag-rope: 已还原基线={restored}");
}

impl AppShell {
    pub(super) fn dump_frame_diag(&mut self) {
        let (w, h) = self.renderer.as_ref().map(|r| r.size()).unwrap_or((0, 0));
        println!("diag-frame: surface={w}x{h} scale={} windows={}", self.scale.dpi, self.frames);
        let diag = self.chrome.as_ref().map(|c| c.diag()).unwrap_or_default();
        println!("diag-frame: chrome_diag={diag}");
        let (Some(chrome), Some(layout)) = (self.chrome.as_ref(), self.chrome_layout.as_ref()) else {
            println!("diag-frame: 无 chrome/layout（compose 未成功）"); return;
        };
        println!("diag-frame: layout_dump {}", chrome.layout_dump(layout));
        if let Some(font) = self.font.as_mut() {
            let p = crate::vline::paint::paint(chrome.tree(), layout, font);
            let items: Vec<String> = p.texts.iter().take(40).map(|t| {
                format!("'{}'@{:.0},{:.0}", t.text.chars().take(16).collect::<String>(), t.origin[0], t.origin[1])
            }).collect();
            println!("diag-frame: text_dump {}", items.join(" | "));
        }
        let tree = chrome.tree();
        for cls in ["main-area", "tabbar-row", "editor-stack", "workspace-pane"] {
            let ids = tree.node_ids_with_class(cls);
            let rects: Vec<String> = ids.iter().filter_map(|id| layout.rects.get(id))
                .map(|r| format!("{:.0},{:.0} {:.0}x{:.0}", r.x, r.y, r.w, r.h)).collect();
            println!("diag-frame: class[{cls}] n={} rects={:?}", ids.len(), rects);
        }
    }
}

/// 活窗 HUD 复用绘制区间判据，截图档不启用。
#[allow(clippy::too_many_arguments)]
pub(super) fn diag_stacking_hud(
    tree: Option<&crate::vline::tree::Tree>, layout: &VLayout,
    ranges: &crate::vline::paint::PaintRanges, raised_from: usize,
    hover: Option<u32>, w: f32, dpi: f32,
) -> Option<Painted> {
    let tree = tree?;
    let mut out = Painted::default();
    let mut lines: Vec<(String, [f32; 4])> = Vec::new();
    let white = [0.94_f32, 0.96, 1.0, 1.0];
    let dim = [0.72_f32, 0.76, 0.84, 1.0];
    let warn = [1.0_f32, 0.55, 0.45, 1.0];
    let mut cover_rects: Vec<crate::vline::AbsRect> = Vec::new();
    lines.push(("STACKING HUD · F12 关闭".to_string(), [0.55, 0.86, 1.0, 1.0]));
    match hover {
        Some(id) => {
            let cls = tree.get(id).and_then(|n| n.prop("class")).unwrap_or("");
            let tag = tree.get(id).map(|n| n.tag.as_str()).unwrap_or("?");
            let rect = layout.rects.get(&id).copied();
            lines.push((format!("hover #{id} <{tag}> .{cls} @{}",
                rect.map(|r| format!("{:.0},{:.0} {:.0}x{:.0}", r.x, r.y, r.w, r.h)).unwrap_or_else(|| "-".into())), white));
            let mut chain: Vec<String> = Vec::new();
            let mut cur = Some(id);
            while let Some(nid) = cur {
                let Some(n) = tree.get(nid) else { break };
                if crate::vline::paint::creates_stacking_context(n) {
                    let c = n.prop("class").unwrap_or("");
                    chain.push(if c.is_empty() { format!("#{nid}") } else { format!("#{nid}.{c}") });
                }
                cur = n.parent;
            }
            chain.reverse();
            lines.push((format!("frame: {}", chain.join(" → ")), dim));
            match rect {
                Some(r) => match crate::vline::paint::trace_range_of(ranges, id) {
                    Some((s, e)) => {
                        lines.push((format!("paint [{s},{e}) · raised_from {raised_from}"), dim));
                        let covers = crate::vline::paint::later_overlappers(tree, ranges, &layout.rects, id, r, e, 3);
                        if covers.is_empty() { lines.push(("later∩: （无）".to_string(), dim)); }
                        else {
                            for (i, (cs, cid)) in covers.iter().enumerate() {
                                let cc = tree.get(*cid).and_then(|n| n.prop("class")).unwrap_or("");
                                let label = if i == 0 { "later∩" } else { "      " };
                                lines.push((format!("{label}: #{cid} .{cc} @{cs}"), warn));
                                if let Some(cr) = layout.rects.get(cid).copied() { cover_rects.push(cr); }
                            }
                        }
                        let (mx, my) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
                        match layout.hit_test_deep(tree, mx, my) {
                            Some(hid) => {
                                let mut c = Some(hid);
                                let mut inside = false;
                                while let Some(nid) = c {
                                    if nid == id { inside = true; break; }
                                    c = tree.get(nid).and_then(|n| n.parent);
                                }
                                let hc = tree.get(hid).and_then(|n| n.prop("class")).unwrap_or("");
                                lines.push((format!("hit #{hid} .{hc} {}", if inside { "（目标子树内）" } else { "⚠ 不在目标子树内" }), if inside { dim } else { warn }));
                            }
                            None => lines.push(("hit: （无）".to_string(), dim)),
                        }
                        out.order.push(crate::vline::paint::PaintOp::Quad(out.quads.len()));
                        out.quads.push(QuadInstance::ring(r.x, r.y, r.w, r.h, 0.0, 2.0 * dpi, [0.30, 0.85, 1.0, 0.95]));
                    }
                    None => lines.push(("paint: （未被绘制）".to_string(), warn)),
                },
                None => lines.push(("rect: （无布局矩形）".to_string(), warn)),
            }
        }
        None => lines.push(("hover: （指针不在窗口内）".to_string(), dim)),
    }
    for r in &cover_rects {
        out.order.push(crate::vline::paint::PaintOp::Quad(out.quads.len()));
        out.quads.push(QuadInstance::ring(r.x, r.y, r.w, r.h, 0.0, 1.5 * dpi, [1.0, 0.35, 0.32, 0.95]));
    }
    let fs = 13.0 * dpi;
    let lh = 19.0 * dpi;
    let pad = 12.0 * dpi;
    let text_w = |s: &str| -> f32 { s.chars().map(|c| if c.is_ascii() { fs * 0.56 } else { fs }).sum() };
    let panel_w = lines.iter().map(|(s, _)| text_w(s)).fold(0.0f32, f32::max).max(260.0 * dpi) + pad * 2.0;
    let panel_h = lines.len() as f32 * lh + pad * 2.0;
    let px = (w - panel_w - 10.0 * dpi).max(0.0);
    let py = 10.0 * dpi;
    out.order.push(crate::vline::paint::PaintOp::Quad(out.quads.len()));
    out.quads.push(QuadInstance::solid(px, py, panel_w, panel_h, [0.05, 0.06, 0.08, 0.90]));
    for (i, (text, color)) in lines.iter().enumerate() {
        out.order.push(crate::vline::paint::PaintOp::Text(out.texts.len()));
        out.texts.push(crate::vline::paint::TextDraw {
            text: text.clone(), origin: [px + pad, py + pad + i as f32 * lh], color: *color,
            font_size: fs, line_height: lh, bold: i == 0, family: Vec::new(), shaped: None,
        });
    }
    Some(out)
}

//! 层叠诊断：按节点身份与绘制区间报告后画相交层及中心点命中。

use super::check::{bundle_path, guard};
use super::Repo;
use crate::vline::layout::{AbsRect, VLayout};
use crate::vline::paint::{self, PaintRanges};
use crate::vline::sheet::ThemeKind;
use crate::vline::tree::{parse_ops, PointerState, Tree};
use std::collections::HashMap;

#[derive(Debug, Default)]
struct TargetReport {
    id: u32,
    class: String,
    rect: AbsRect,
    range: (usize, usize),
    frame_chain: Vec<u32>,
    overlappers: Vec<(usize, u32)>,
    hit: Option<u32>,
    hit_inside: bool,
}

use crate::vline::paint::later_overlappers as overlappers_of;
#[cfg(test)]
use crate::vline::paint::rects_overlap;

fn settle(host: &crate::vline::host::VlineHost, tree: &mut Tree, rounds: usize) {
    for _ in 0..rounds {
        let raw = host.take();
        let had_ops = !raw.is_empty();
        if had_ops {
            tree.replay(&parse_ops(&raw));
        }
        if host.drain_jobs() == 0 && !had_ops {
            break;
        }
    }
}

fn resolve(tree: &mut Tree, theme: ThemeKind, width: f32, height: f32, dpi: f32) {
    let mut vars = HashMap::new();
    vars.insert("--ui-font-size".to_string(), "13px".to_string());
    tree.resolve_native_styles_scaled_vars_state(
        theme,
        width / dpi,
        height / dpi,
        dpi,
        &vars,
        PointerState { hover: None, focus: None, active: None },
    );
}

fn class_of(tree: &Tree, id: u32) -> String {
    tree.get(id)
        .and_then(|n| n.prop("class"))
        .unwrap_or("")
        .to_string()
}

fn frame_chain_of(tree: &Tree, id: u32) -> Vec<u32> {
    let mut chain = Vec::new();
    let mut cur = Some(id);
    while let Some(nid) = cur {
        if let Some(n) = tree.get(nid) {
            if paint::creates_stacking_context(n) {
                chain.push(nid);
            }
            cur = n.parent;
        } else {
            break;
        }
    }
    chain.reverse();
    chain
}

fn fmt_rect(r: AbsRect) -> String {
    format!("{:.0},{:.0} {:.0}x{:.0}", r.x, r.y, r.w, r.h)
}

pub fn run(repo: &Repo, args: &[String]) -> i32 {
    let mut bundle = "app.cjs".to_string();
    let mut class: Option<String> = None;
    let mut theme = ThemeKind::Light;
    let mut dpi: f32 = 1.0;
    let mut width: f32 = 1280.0;
    let mut height: f32 = 800.0;
    let mut tap_class: Option<String> = None;
    let mut probe: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        let next = |i: &mut usize| -> Option<String> {
            *i += 1;
            args.get(*i).cloned()
        };
        match a {
            "--bundle" => {
                if let Some(v) = next(&mut i) { bundle = v; }
            }
            "--class" => {
                if let Some(v) = next(&mut i) { class = Some(v); }
            }
            "--theme" => {
                theme = match next(&mut i).unwrap_or_default().as_str() {
                    "dark" => ThemeKind::Dark,
                    "green" => ThemeKind::Green,
                    _ => ThemeKind::Light,
                };
            }
            "--dpi" => { dpi = next(&mut i).and_then(|v| v.parse().ok()).unwrap_or(1.0); }
            "--width" => { width = next(&mut i).and_then(|v| v.parse().ok()).unwrap_or(1280.0); }
            "--height" => { height = next(&mut i).and_then(|v| v.parse().ok()).unwrap_or(800.0); }
            "--tap" => {
                if let Some(v) = next(&mut i) { tap_class = Some(v); }
            }
            "--probe" => {
                if let Some(v) = next(&mut i) { probe = Some(v); }
            }
            other => {
                println!("✗ 未知参数 {other}");
                return 2;
            }
        }
        i += 1;
    }

    let path = match bundle_path(repo, &bundle) {
        Ok(p) => p,
        Err(e) => {
            println!("✗ {e}");
            return 1;
        }
    };
    let dpi = if dpi.is_finite() && dpi > 0.0 { dpi } else { 1.0 };
    println!(
        "stacking-report: bundle={} theme={:?} dpi={dpi} 视口={width}x{height}",
        bundle,
        theme
    );

    let built = guard(move || {
        let host = crate::vline::host::VlineHost::new_with(&path, None, Some("{}"));
        let mut tree = crabpad_app::vline::product_tree();
        tree.replay(&parse_ops(&host.take()));
        settle(&host, &mut tree, 8);
        resolve(&mut tree, theme, width, height, dpi);
        if let Some(spec) = probe.as_deref() {
            let (name, arg) = match spec.split_once(':') {
                Some((n, a)) => (n, a),
                None => (spec, ""),
            };
            let out = host.call_str_ret(name, arg);
            println!("probe {name}({arg}) -> {out}");
            settle(&host, &mut tree, 8);
            resolve(&mut tree, theme, width, height, dpi);
        }
        if let Some(cls) = tap_class.as_deref() {
            if let Some(id) = tree.find_by_class(cls) {
                let layout = VLayout::build_with_font(&tree, width, height, None);
                if let Some(r) = layout.as_ref().and_then(|l| l.rects.get(&id).copied()) {
                    let (cx, cy) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
                    host.tap(id, "mousedown", cx, cy);
                    host.tap(id, "click", cx, cy);
                    println!("tap .{cls} #{id} @({:.0},{:.0})", r.x + r.w * 0.5, r.y + r.h * 0.5);
                    settle(&host, &mut tree, 12);
                    resolve(&mut tree, theme, width, height, dpi);
                } else {
                    println!("⚠ .{cls} 无 rect，跳过 tap");
                }
            } else {
                println!("⚠ 找不到 .{cls}，跳过 tap");
            }
        }
        tree
    });
    let tree = match built {
        Ok(t) => t,
        Err(e) => {
            println!("✗ 装载失败：{e}");
            return 1;
        }
    };
    let Some(layout) = VLayout::build_with_font(&tree, width, height, None) else {
        println!("✗ 布局失败（树无根？）");
        return 1;
    };
    let mut ranges: PaintRanges = Vec::new();
    let mut font = cosmic_text::FontSystem::new();
    let painted = paint::paint_with_form_traced(
        &tree,
        &layout,
        &mut font,
        None,
        Some(&mut ranges),
    );
    let ctx_total: usize = layout.frame_ctx.values().map(|v| v.len()).sum();
    println!(
        "概要: 存活节点={} rect={} 上下文={} frame={} 绘制项={} raised_from={}",
        tree.alive(), layout.rects.len(), ctx_total, layout.frame_ctx.len(), painted.order.len(), painted.raised_from
    );
    println!("上下文树:");
    if let Some(root) = tree.root { print_frame_tree(&tree, &layout, root, 0, 12); }

    let Some(class) = class else { return 0; };
    let Some(target) = tree.find_by_class(&class) else {
        println!("✗ 找不到 .{class}（节点数={}）", tree.alive());
        return 1;
    };
    let Some(rect) = layout.rects.get(&target).copied() else {
        println!("✗ .{class} 无布局 rect（display:none 或未参与布局）");
        return 1;
    };
    let Some((start, end)) = paint::trace_range_of(&ranges, target) else {
        println!("✗ .{class} 没有任何绘制区间（未被绘制）");
        return 1;
    };
    let frame_chain = frame_chain_of(&tree, target);
    let overlappers = overlappers_of(&tree, &ranges, &layout.rects, target, rect, end, 8);
    let hit = layout.hit_test_deep(&tree, rect.x + rect.w * 0.5, rect.y + rect.h * 0.5);
    let hit_inside = hit.is_some_and(|h| {
        let mut cur = Some(h);
        while let Some(id) = cur {
            if id == target { return true; }
            cur = tree.get(id).and_then(|n| n.parent);
        }
        false
    });
    let rep = TargetReport { id: target, class: class.clone(), rect, range: (start, end), frame_chain, overlappers, hit, hit_inside };
    print_target_report(&tree, &layout, &rep);
    0
}

fn print_frame_tree(tree: &Tree, layout: &VLayout, frame: u32, depth: usize, max_depth: usize) {
    let ctxs = paint::contexts_of(layout, frame);
    if ctxs.is_empty() { return; }
    if depth > max_depth {
        println!("{}(… 更深层省略)", "  ".repeat(depth));
        return;
    }
    for c in ctxs {
        let cls = class_of(tree, c.id);
        let tag = tree.get(c.id).map(|n| n.tag.as_str()).unwrap_or("?");
        let r = layout.rects.get(&c.id).map(|r| fmt_rect(*r)).unwrap_or_else(|| "(无 rect)".into());
        let kind = if c.z > 0 { "[浮层]" } else { "[内联]" };
        println!(
            "{}├─ #{:<5} z={:<5} {kind} <{tag}> .{cls} @{r}",
            "  ".repeat(depth + 1), c.id, c.z
        );
        print_frame_tree(tree, layout, c.id, depth + 1, max_depth);
    }
}

fn print_target_report(tree: &Tree, layout: &VLayout, rep: &TargetReport) {
    println!("\n目标: #{} .{} @{}", rep.id, rep.class, fmt_rect(rep.rect));
    println!("  绘制区间: [{}, {})", rep.range.0, rep.range.1);
    let chain: Vec<String> = rep.frame_chain.iter().map(|id| {
        let cls = class_of(tree, *id);
        if cls.is_empty() { format!("#{id}") } else { format!("#{id}.{cls}") }
    }).collect();
    println!("  frame 链: {}", chain.join(" → "));
    if rep.overlappers.is_empty() {
        println!("  后画且相交: （无）—— 目标之上没有更晚绘制的东西");
    } else {
        println!("  后画且相交（可能是盖住它的那一层，按落笔顺序）:");
        for (start, id) in &rep.overlappers {
            let cls = class_of(tree, *id);
            let tag = tree.get(*id).map(|n| n.tag.as_str()).unwrap_or("?");
            let r = layout.rects.get(id).map(|r| fmt_rect(*r)).unwrap_or_else(|| "(无 rect)".into());
            println!("    @{start:<5} #{id:<5} <{tag}> .{cls} {r}");
        }
    }
    match rep.hit {
        Some(h) if rep.hit_inside => { println!("  中心点命中: #{h}（在目标子树内 ✓）"); }
        Some(h) => {
            let cls = class_of(tree, h);
            println!("  中心点命中: #{h} .{cls} ⚠ **不在目标子树内**——绘制与命中不同源，或目标被更晚的层盖住");
            let mut cur = Some(h);
            let mut chain = Vec::new();
            while let Some(id) = cur {
                let c = class_of(tree, id);
                chain.push(if c.is_empty() { format!("#{id}") } else { format!("#{id}.{c}") });
                cur = tree.get(id).and_then(|n| n.parent);
            }
            println!("  命中链: {}", chain.join(" ← "));
        }
        None => println!("  中心点命中: （无）—— 该点是 Blocked（disabled/dialog）或空"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> AbsRect { AbsRect { x, y, w, h } }

    #[test]
    fn overlap_is_strict() {
        assert!(!rects_overlap(rect(0.0, 0.0, 10.0, 10.0), rect(10.0, 0.0, 10.0, 10.0)));
        assert!(!rects_overlap(rect(0.0, 0.0, 10.0, 10.0), rect(20.0, 0.0, 10.0, 10.0)));
        assert!(rects_overlap(rect(0.0, 0.0, 100.0, 100.0), rect(50.0, 50.0, 10.0, 10.0)));
        assert!(rects_overlap(rect(0.0, 0.0, 100.0, 100.0), rect(99.5, 0.0, 10.0, 10.0)));
    }

    fn tiny_tree() -> Tree {
        let f = "\u{1f}";
        let o = "\u{1e}";
        let raw = [
            format!("c{f}1{f}ROOT"), format!("c{f}2{f}div"), format!("i{f}2{f}1{f}-"),
            format!("c{f}3{f}div"), format!("i{f}3{f}1{f}-"), format!("c{f}4{f}div"),
            format!("i{f}4{f}1{f}-"), format!("c{f}5{f}span"), format!("i{f}5{f}3{f}-"),
            format!("c{f}6{f}span"), format!("i{f}6{f}4{f}-"),
        ].join(o);
        let mut tree = crabpad_app::vline::product_tree();
        tree.replay(&parse_ops(&raw));
        tree
    }

    #[test]
    fn overlappers_only_keeps_later_and_overlapping() {
        let tree = tiny_tree();
        let mut rects: HashMap<u32, AbsRect> = HashMap::new();
        rects.insert(4, rect(0.0, 0.0, 100.0, 100.0));
        rects.insert(2, rect(0.0, 0.0, 100.0, 100.0));
        rects.insert(3, rect(10.0, 10.0, 50.0, 50.0));
        rects.insert(5, rect(20.0, 20.0, 10.0, 10.0));
        rects.insert(6, rect(0.0, 0.0, 100.0, 100.0));
        rects.insert(7, rect(200.0, 200.0, 10.0, 10.0));
        let ranges: PaintRanges = vec![(4, 0, 5), (2, 0, 3), (3, 5, 8), (5, 8, 9), (6, 9, 10), (7, 10, 11)];
        let got = overlappers_of(&tree, &ranges, &rects, 4, rect(0.0, 0.0, 100.0, 100.0), 5, 8);
        assert_eq!(got, vec![(5usize, 3u32), (8usize, 5u32)], "只保留 start≥end、矩形严格相交、且不是目标后代的节点（按落笔顺序）");
    }

    #[test]
    fn overlappers_takes_last_range_per_node() {
        let tree = tiny_tree();
        let mut rects: HashMap<u32, AbsRect> = HashMap::new();
        rects.insert(1, rect(0.0, 0.0, 10.0, 10.0));
        rects.insert(9, rect(0.0, 0.0, 10.0, 10.0));
        let ranges: PaintRanges = vec![(1, 0, 2), (9, 0, 1), (9, 10, 12)];
        let got = overlappers_of(&tree, &ranges, &rects, 1, rect(0.0, 0.0, 10.0, 10.0), 2, 8);
        assert_eq!(got, vec![(10usize, 9u32)], "取最后一次落笔（start=10）而不是第一次");
    }
}

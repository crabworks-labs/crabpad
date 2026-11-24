//! 窗口图标、对话框、工作区、查找与设置面板的结构和几何检查。
use super::*;

impl AppShell {
    pub(in crate::appshell) fn shot_window_icons_defect(&self, px: &[u8], w: u32) -> Option<String> {
        let chrome = self.chrome.as_ref()?;
        let layout = self.chrome_layout.as_ref()?;
        let id = chrome.tree().find_by_class("window-controls")?;
        let buttons: Vec<u32> = chrome.tree().get(id)?.children.iter().copied()
            .filter(|b| chrome.tree().get(*b).is_some_and(|n| n.tag == "button")).collect();
        if buttons.len() != 3 || w == 0 {
            return Some(format!("窗口按钮数量 {} ≠ 3", buttons.len()));
        }
        let at = |x: u32, y: u32| -> [u8; 3] {
            let i = ((y * w + x) * 4) as usize;
            [px[i], px[i + 1], px[i + 2]]
        };
        let ph = (px.len() / (w as usize * 4)) as u32;
        for (i, b) in buttons.iter().enumerate() {
            let r = match layout.rects.get(b) {
                Some(r) if r.w > 8.0 && r.h > 8.0 => *r,
                _ => return Some(format!("第 {} 个窗口按钮几何塌了", i + 1)),
            };
            let x0 = r.x.round().max(0.0) as u32;
            let x1 = (r.x + r.w).round().min(w as f32) as u32;
            let y0 = r.y.round().max(0.0) as u32 + 4;
            let y1 = ((r.y + r.h).round().max(0.0) as u32).min(ph).saturating_sub(4);
            let bg = at((x0 + 5).min(w - 1), y0);
            let (mut minx, mut maxx) = (u32::MAX, 0u32);
            for y in y0..y1 {
                for x in (x0 + 4)..x1.saturating_sub(4) {
                    let p = at(x, y);
                    let d = (p[0] as i32 - bg[0] as i32).abs()
                        + (p[1] as i32 - bg[1] as i32).abs() + (p[2] as i32 - bg[2] as i32).abs();
                    if d > 60 { minx = minx.min(x); maxx = maxx.max(x); }
                }
            }
            if minx == u32::MAX {
                return Some(format!("第 {} 个窗口按钮没有墨迹（图标未画）", i + 1));
            }
            let cx = (minx + maxx) as f32 / 2.0;
            let btn_c = r.x + r.w / 2.0;
            let dx = (cx - btn_c).abs();
            if dx > 2.0 {
                return Some(format!("第 {} 个按钮墨迹中心 {cx:.1} ≠ 按钮中心 {btn_c:.1}（dx={dx:.1}）", i + 1));
            }
        }
        None
    }

    pub(in crate::appshell) fn shot_dialog_scale_defect(&self) -> Option<String> {
        let (app, layout) = match (&self.overlay, self.overlay_layout.as_ref()) {
            (Some(Overlay::Dialog { app, .. }), Some(l)) => (app, l),
            _ => return Some("对话框接层未在场".into()),
        };
        let dpi = self.scale.dpi.max(0.25);
        let tree = app.tree();
        let Some(card) = tree.find_by_class("msgbox").and_then(|id| layout.rects.get(&id)) else {
            return Some("缺 `.msgbox` 卡片（MessageBox 未渲染/无 rect）".into());
        };
        let cap = layout.viewport.0 - 64.0 * dpi;
        let want_w = (400.0 * dpi).min(cap);
        if (card.w - want_w).abs() > 3.0 {
            return Some(format!(
                ".msgbox 物理宽 {:.1} 应为 {:.1}（逻辑 400 × dpi {dpi}，视口封顶 {cap:.1}）", card.w, want_w
            ));
        }
        if card.h < 1.0 { return Some(format!(".msgbox 高塌了 {:.1}", card.h)); }
        let Some(ov_id) = tree.find_by_class("msgbox-overlay") else {
            return Some("缺 `.msgbox-overlay` 遮罩层".into());
        };
        let Some(ov) = layout.rects.get(&ov_id) else { return Some("遮罩层没有布局 rect".into()); };
        let (w, h) = self.renderer.as_ref().map(|r| r.size()).unwrap_or((0, 0));
        if (ov.w - w as f32).abs() > 3.0 || (ov.h - h as f32).abs() > 3.0 {
            return Some(format!("遮罩层 {:.0}x{:.0} 未铺满窗口 {w}x{h}（`fixed; inset:0` 没兑现）", ov.w, ov.h));
        }
        println!("shot-app: dialog_scale 卡片={:.0}x{:.0} 遮罩={:.0}x{:.0} dpi={dpi}", card.w, card.h, ov.w, ov.h);
        None
    }

    pub(in crate::appshell) fn shot_workspace_dir(&self) -> Option<PathBuf> {
        let dir = self.shot.as_ref()?.dir.clone();
        let ws = Path::new(&dir).join("ws-fixture");
        std::fs::create_dir_all(ws.join("src")).ok()?;
        std::fs::create_dir_all(ws.join("docs")).ok()?;
        let _ = std::fs::write(ws.join("README.md"), "# CrabPad 工作区夹具\n");
        let _ = std::fs::write(ws.join("main.rs"), "fn main() {}\n");
        let _ = std::fs::write(ws.join("config.json"), "{}\n");
        let _ = std::fs::write(ws.join("src").join("lib.rs"), "// lib\n");
        let _ = std::fs::write(ws.join("docs").join("note.txt"), "note\n");
        Some(ws)
    }

    pub(in crate::appshell) fn shot_workspace_tree_defect(&self) -> Option<String> {
        let chrome = self.chrome.as_ref()?;
        let tree = chrome.tree();
        if tree.find_by_class("workspace-pane").is_none() { return Some("缺 .workspace-pane 节点".into()); }
        let rows = tree.node_ids_with_class("ws-node").len();
        if rows == 0 { return Some("侧栏无 ws-node 行（仍在加载态或目录列举未回包）".into()); }
        for want in ["ws-fixture", "src", "README.md", "config.json"] {
            if tree.find_by_text(want).is_none() { return Some(format!("侧栏缺文本 `{want}`（共 {rows} 行）")); }
        }
        if tree.find_by_class("ws-arrow").is_none() { return Some("目录行缺 .ws-arrow 展开箭头".into()); }
        let icons = tree.node_ids_with_class("file-icon");
        if icons.is_empty() { return Some("侧栏文件行缺 FileIcon 节点（.file-icon）".into()); }
        if let Some(l) = self.chrome_layout.as_ref() {
            let flat = icons.iter().filter(|id| l.rects.get(*id)
                .map(|r| r.w <= 0.0 || r.h <= 0.0).unwrap_or(true)).count();
            if flat > 0 {
                return Some(format!("{}/{} 个 .file-icon 布局尺寸为 0（图标节点在场但不绘制）", flat, icons.len()));
            }
            let mut painted = 0usize;
            let mut blank = 0usize;
            for id in icons.iter().filter(|id| tree.get(**id).is_some_and(|n| n.tag == "svg")) {
                let Some(rect) = l.rects.get(id) else { continue };
                let mut svg_paint = crate::vline::paint::Painted::default();
                crate::vline::svg::paint_svg(tree, *id, *rect, 1.0, &mut svg_paint);
                painted += 1;
                if svg_paint.quads.is_empty() { blank += 1; }
            }
            if painted == 0 { return Some(".file-icon 里没有一个是 <svg>（内置图标全被 img 分支吃掉）".into()); }
            if blank > 0 { return Some(format!("{blank}/{painted} 个 .file-icon svg 未产出任何描边 quad（图标空白）")); }
        }
        if tree.find_by_class("ws-status").is_some() { return Some("侧栏仍显示 .ws-status（加载中/错误/空态）".into()); }
        None
    }

    pub(in crate::appshell) fn shot_settings_geometry_defect(&self) -> Option<String> {
        let (chrome, layout) = match (self.chrome.as_ref(), self.chrome_layout.as_ref()) {
            (Some(c), Some(l)) => (c, l),
            _ => return Some("chrome/layout 未就绪".into()),
        };
        let tree = chrome.tree();
        let scale = self.scale.dpi.max(0.25);
        let rows = tree.node_ids_with_class("field-row");
        if rows.is_empty() { return Some("缺 .field-row 节点".into()); }
        let mut labels = 0usize;
        for &row in &rows {
            let Some(node) = tree.get(row) else { continue };
            for &child in &node.children {
                let Some(cn) = tree.get(child) else { continue };
                if cn.tag != "label" { continue; }
                let Some(rect) = layout.rects.get(&child) else { continue };
                let want = 64.0 * scale;
                if (rect.w - want).abs() > 1.0 {
                    return Some(format!("field-row#{row} label 宽 {:.1}px ≠ 定宽 {:.1}px（64 逻辑 @{scale}）", rect.w, want));
                }
                labels += 1;
            }
        }
        if labels == 0 { return Some(".field-row 内无 <label>（CSS 子选择器未落地）".into()); }
        let mut pills = 0usize;
        for &pill in &tree.node_ids_with_class("pill") {
            let Some(pn) = tree.get(pill) else { continue };
            let mut cur = pn.parent;
            let mut row = None;
            while let Some(id) = cur {
                if rows.contains(&id) { row = Some(id); break; }
                cur = tree.get(id).and_then(|n| n.parent);
            }
            let Some(row) = row else { continue };
            let Some(pr) = layout.rects.get(&pill) else { continue };
            let Some(rn) = tree.get(row) else { continue };
            let label = rn.children.iter().copied().find(|c| tree.get(*c).is_some_and(|n| n.tag == "label"));
            let Some(lr) = label.and_then(|id| layout.rects.get(&id)) else { continue };
            let dy = ((pr.y + pr.h / 2.0) - (lr.y + lr.h / 2.0)).abs();
            if dy > 2.0 * scale {
                return Some(format!("field-row#{row} pill 与 label 中心 y 差 {:.1}px > 2 逻辑 px", dy / scale));
            }
            pills += 1;
        }
        if pills == 0 { return Some("设置面板无 .pill（主题/行距控件未渲染）".into()); }
        None
    }

    pub(in crate::appshell) fn shot_case_upper_defect(&mut self) -> Option<String> {
        let Some(tab) = self.tabs.get(self.active) else { return Some("无活动标签（大小写动作无从作用）".into()); };
        let want = SHOT_CASE_TEXT.to_uppercase();
        let text = tab.surface.text();
        if text != want { return Some(format!("宿主文本={text:?} ≠ 期望 {want:?}（菜单动作未作用到选区）")); }
        let sel = tab.surface.selection_text();
        if sel != want { return Some(format!("选区文本={sel:?} ≠ {want:?}（转换后选区丢失，连续执行会失效）")); }
        None
    }

    pub(in crate::appshell) fn shot_find_geometry_defect(&mut self) -> Option<String> {
        let chrome = self.chrome.as_ref()?;
        let layout = self.chrome_layout.as_ref()?;
        let tree = chrome.tree();
        let id = match tree.find_by_class("find-panel") {
            Some(id) => id,
            None => return Some("缺 .find-panel 节点".into()),
        };
        let rect = match layout.rects.get(&id) {
            Some(r) => *r,
            None => return Some("find-panel 无布局 rect".into()),
        };
        let font = self.font.as_mut()?;
        let p = crate::vline::paint::paint(tree, layout, font);
        let inside: Vec<_> = p.texts.iter().filter(|t| rect.contains(t.origin[0], t.origin[1])).collect();
        if inside.is_empty() {
            return Some(format!("查找面板 rect {:.0},{:.0} {:.0}x{:.0} 内无文本落点", rect.x, rect.y, rect.w, rect.h));
        }
        let first = inside.iter().min_by(|a, b| a.origin[1].partial_cmp(&b.origin[1]).unwrap()).unwrap();
        if first.origin[1] < rect.y + rect.h * 0.1 {
            return Some(format!(
                "首行文本 y={:.1} 贴边/越界（面板 {:.0}..{:.0}）", first.origin[1], rect.y, rect.y + rect.h
            ));
        }
        println!(
            "shot-app: find_geometry panel={:.0},{:.0} {:.0}x{:.0} texts_inside={} first_y={:.0}",
            rect.x, rect.y, rect.w, rect.h, inside.len(), first.origin[1]
        );
        None
    }
}

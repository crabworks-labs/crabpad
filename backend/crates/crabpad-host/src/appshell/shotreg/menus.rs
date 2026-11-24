//! 真实菜单的几何、层叠、悬停与主题回流断言。
use super::*;

impl AppShell {
    pub(in crate::appshell) fn tap_menu_title(&mut self, idx: usize) -> bool {
        let ids = match self.chrome.as_ref() {
            Some(c) => c.tree().node_ids_with_class("menu-title"),
            None => return false,
        };
        let Some(id) = ids.get(idx).copied() else {
            println!("shot-app: menu_tap FAIL idx={idx}（`.menu-title` 缺位，共 {} 个）", ids.len());
            return false;
        };
        self.shot_menu_close_all();
        let Some(chrome) = self.chrome.as_mut() else { return false };
        let (cx, cy) = self.chrome_layout.as_ref().and_then(|l| l.rects.get(&id))
            .map(|r| (r.x + r.w / 2.0, r.y + r.h / 2.0)).unwrap_or((0.0, 0.0));
        let ops = chrome.tap_press(id, cx, cy).unwrap_or(0);
        self.drain_acts();
        println!("shot-app: menu_tap idx={idx} node={id} ops={ops}");
        true
    }

    pub(in crate::appshell) fn shot_menu_real_defect(&mut self, idx: usize) -> Option<String> {
        let Some(tree) = self.chrome_frame_tree() else { return Some("chrome 未就绪".into()); };
        let Some(layout) = self.chrome_layout.clone() else { return Some("chrome 布局未就绪".into()); };
        let dpi = self.scale.dpi.max(0.25);
        let Some(font) = self.font.as_mut() else { return Some("字体未就绪".into()); };
        let title_ids = tree.node_ids_with_class("menu-title");
        if title_ids.len() != REAL_MENU_TITLES.len() {
            return Some(format!("菜单标题应 {} 个，实测 {} 个", REAL_MENU_TITLES.len(), title_ids.len()));
        }
        for (i, id) in title_ids.iter().enumerate() {
            let got = subtree_text(&tree, *id);
            if got != REAL_MENU_TITLES[i] {
                return Some(format!("第 {} 个菜单标题应为 `{}`，实测 `{}`", i + 1, REAL_MENU_TITLES[i], got));
            }
        }
        // 标题内边距由作者层负责，不能只检查菜单开得出来。
        for id in &title_ids {
            let Some(outer) = layout.rects.get(id).copied() else {
                return Some(format!("菜单标题({id}) 无布局 rect"));
            };
            let Some(inner_id) = subtree_first_with_class(&tree, *id, "n-button__content") else {
                return Some(format!("菜单标题({id}) 内缺 `.n-button__content`"));
            };
            let Some(inner) = layout.rects.get(&inner_id).copied() else {
                return Some(format!("`.n-button__content`({inner_id}) 无布局 rect"));
            };
            if outer.w - inner.w < 16.0 * dpi {
                return Some(format!("菜单标题({id}) 横向内边距 {:.1} 逻辑 px 不足（盒 {:.1} − 内容 {:.1}，应 ≥16）",
                    (outer.w - inner.w) / dpi, outer.w / dpi, inner.w / dpi));
            }
            if outer.h - inner.h < 10.0 * dpi {
                return Some(format!("菜单标题({id}) 纵向内边距 {:.1} 逻辑 px 不足（盒 {:.1} − 内容 {:.1}，应 ≥10）",
                    (outer.h - inner.h) / dpi, outer.h / dpi, inner.h / dpi));
            }
        }
        let dd_ids = tree.node_ids_with_class("n-dropdown");
        if dd_ids.len() != 1 { return Some(format!("应恰有 1 个 `.n-dropdown`，实测 {}", dd_ids.len())); }
        let dd_id = dd_ids[0];
        let (Some(dd), Some(tr)) = (layout.rects.get(&dd_id), layout.rects.get(&title_ids[idx])) else {
            return Some("下拉或标题没有布局 rect".into());
        };
        const TOL: f32 = 2.0;
        if (dd.x - tr.x).abs() > TOL {
            return Some(format!("下拉左缘 {:.1} 未对齐标题左缘 {:.1}", dd.x, tr.x));
        }
        let gap = dd.y - (tr.y + tr.h);
        if gap < -TOL || gap > 24.0 * self.scale.dpi.max(0.25) {
            return Some(format!("下拉顶边 {:.1} 未锚在标题底缘 {:.1}（间隙 {:.1}）", dd.y, tr.y + tr.h, gap));
        }
        if dd.w < 1.0 || dd.h < 1.0 { return Some(format!("下拉尺寸塌了 {:.1}x{:.1}", dd.w, dd.h)); }
        let painted = crate::vline::paint::paint(&tree, &layout, font);
        let texts: Vec<&str> = painted.texts.iter().filter(|t| {
            t.origin[0] >= dd.x && t.origin[0] < dd.x + dd.w
                && t.origin[1] >= dd.y && t.origin[1] < dd.y + dd.h
        }).map(|t| t.text.as_str()).collect();
        let want = REAL_MENU_FIRST[idx];
        if !texts.iter().any(|s| *s == want) {
            let head: Vec<String> = texts.iter().take(6).map(|s| s.to_string()).collect();
            return Some(format!("第 {} 个菜单首项应为 `{want}`，下拉内前 6 项文本={head:?}", idx + 1));
        }
        let cx = dd.x + dd.w * 0.5;
        let cy = dd.y + 6.0;
        let mut dd_at: Option<usize> = None;
        for (oi, op) in painted.order.iter().enumerate() {
            let PaintOp::Quad(qi) = *op else { continue };
            let q = &painted.quads[qi];
            let covers = cx >= q.rect[0] && cx < q.rect[0] + q.rect[2]
                && cy >= q.rect[1] && cy < q.rect[1] + q.rect[3];
            if !covers { continue; }
            if q.rect[2] <= dd.w + 2.0 && q.rect[3] <= dd.h + 2.0 {
                if dd_at.is_none() { dd_at = Some(oi); }
            } else if dd_at.is_some() {
                return Some(format!("下拉被后画的 quad 盖住（#{oi} {:.0},{:.0} {:.0}x{:.0}）——层叠提升失效",
                    q.rect[0], q.rect[1], q.rect[2], q.rect[3]));
            }
        }
        let dd_at = match dd_at {
            Some(i) => i,
            None => {
                let dd_node = tree.get(dd_id);
                return Some(format!("下拉底色没进绘制序（面板未画出）dd={:.0},{:.0} {:.0}x{:.0} z={:?} raised_from={} order={}",
                    dd.x, dd.y, dd.w, dd.h, dd_node.map(|n| n.style.z_index).unwrap_or_default(),
                    painted.raised_from, painted.order.len()));
            }
        };
        let raised_ok = dd_at >= painted.raised_from;
        println!("shot-app: menu_real idx={idx} 标题=`{}` 锚点={:.0},{:.0} 面板={:.0}x{:.0} 首项=`{}` 绘制序#{dd_at}/{} raised={raised_ok}",
            REAL_MENU_TITLES[idx], dd.x, dd.y, dd.w, dd.h, want, painted.order.len());
        if !raised_ok {
            return Some(format!("z-index>0 的浮层没进提升层（#{dd_at} < raised_from={}）", painted.raised_from));
        }
        if idx == 0 {
            let hovered = tree.node_ids_with_class("n-dropdown-option-body--pending");
            if hovered.is_empty() {
                return Some("悬停高亮缺失：指针已置首行但没有任何 .n-dropdown-option-body--pending（mouseenter 派发/naive 悬停链断）".into());
            }
        }
        None
    }

    pub(in crate::appshell) fn shot_menu_hover_defect(&mut self) -> Option<String> {
        let (tx, ty) = {
            let chrome = self.chrome.as_ref()?;
            let layout = self.chrome_layout.as_ref()?;
            let id = chrome.tree().node_ids_with_class("menu-title").into_iter().next()?;
            let r = layout.rects.get(&id)?;
            (r.x + r.w / 2.0, r.y + r.h / 2.0)
        };
        self.shot_point(tx, ty);
        let switched = self.shot_has_dropdown("新建");
        self.shot_point(1080.0, 700.0);
        self.shot_advance_timers(MENU_CLOSE_GRACE_MS + 140);
        let closed = !self.shot_has_dropdown("新建");
        self.shot_point(tx, ty);
        let hover_opened = self.shot_has_dropdown("新建");
        let mut band = String::from("未测");
        if hover_opened {
            match self.shot_menu_band() {
                Some((nav_id, nav_bottom, dd_top, dd_x, dd_w)) => {
                    let px = dd_x + dd_w * 0.3;
                    let inside_band = dd_top - nav_bottom >= 2.0;
                    let probe_y = if inside_band { nav_bottom + 2.0 } else { (nav_bottom - 1.0).max(dd_top) };
                    self.shot_point(px, probe_y);
                    let open_in_band = self.shot_has_dropdown("新建");
                    self.shot_point(px, dd_top + 6.0);
                    self.shot_advance_timers(MENU_CLOSE_GRACE_MS + 140);
                    band = format!("inside_band={inside_band} open_in_band={open_in_band} survives={} nav_bottom={nav_bottom:.1} dd_top={dd_top:.1}",
                        open_in_band && self.shot_has_dropdown("新建") && self.shot_hover_under(nav_id));
                }
                None => band.push_str("（nav/面板 rect 缺位）"),
            }
        }
        let mut submenu_ok = false;
        let mut submenu_enter_ok = false;
        let mut submenu_pending = false;
        if hover_opened {
            if let Some((ws, row)) = self.shot_find_menu_has_sub("最近的工作区") {
                let dd_right = self.shot_dropdown_right();
                self.shot_point(row.0, row.1);
                self.shot_advance_timers(320);
                submenu_pending = self.chrome_frame_tree().is_some_and(|t| {
                    t.node_ids_with_class("n-dropdown-option-body--pending").into_iter()
                        .any(|id| is_descendant_of(&t, id, ws))
                });
                if let Some((sid, (sx, sy, sw, sh))) = self.shot_menu_submenu_rect(ws) {
                    let beside = dd_right.is_some_and(|r| sx >= r - 24.0);
                    self.shot_point(sx + sw / 2.0, sy + sh / 2.0);
                    submenu_ok = beside && self.shot_has_dropdown("新建");
                    submenu_enter_ok = self.shot_has_dropdown("新建") && self.shot_hover_under(sid);
                }
            }
        }
        self.shot_point(1080.0, 700.0);
        self.shot_advance_timers(MENU_CLOSE_GRACE_MS + 140);
        let closed_after_sub = !self.shot_has_dropdown("新建");
        let band_ok = band.starts_with("inside_band=") && band.contains("open_in_band=true") && band.contains("survives=true");
        if switched && closed && hover_opened && band_ok && submenu_pending
            && submenu_ok && submenu_enter_ok && closed_after_sub {
            None
        } else {
            Some(format!("hover_switch={switched} leave_close={closed} hover_open={hover_opened} band[{band}] submenu_pending={submenu_pending} submenu={submenu_ok} submenu_enter={submenu_enter_ok} leave_close_after_sub={closed_after_sub}"))
        }
    }

    fn shot_menu_band(&self) -> Option<(u32, f32, f32, f32, f32)> {
        let tree = self.chrome.as_ref()?.tree();
        let layout = self.chrome_layout.as_ref()?;
        let nav = *tree.node_ids_with_class("menubar").first()?;
        let nav_r = *layout.rects.get(&nav)?;
        let dd_id = *tree.node_ids_with_class("n-dropdown").first()?;
        let dd = *layout.rects.get(&dd_id)?;
        Some((nav, nav_r.y + nav_r.h, dd.y, dd.x, dd.w))
    }

    fn shot_menu_close_all(&mut self) {
        let Some(first) = (match self.chrome.as_ref() {
            Some(c) => c.tree().node_ids_with_class("menu-title").into_iter().next(),
            None => None,
        }) else { return; };
        let Some((tx, ty)) = self.chrome_layout.as_ref().and_then(|l| l.rects.get(&first))
            .map(|r| (r.x + r.w / 2.0, r.y + r.h / 2.0)) else { return; };
        self.shot_point(tx, ty);
        self.shot_point(1080.0, 700.0);
        self.shot_advance_timers(MENU_CLOSE_GRACE_MS + 140);
    }

    pub(in crate::appshell) fn shot_has_dropdown(&self, text: &str) -> bool {
        self.chrome.as_ref().is_some_and(|c| {
            !c.tree().node_ids_with_class("n-dropdown").is_empty() && c.tree().find_by_text(text).is_some()
        })
    }

    pub(super) fn shot_dropdown_right(&self) -> Option<f32> {
        let tree = self.chrome.as_ref()?.tree();
        let layout = self.chrome_layout.as_ref()?;
        let id = tree.node_ids_with_class("n-dropdown").first().copied()?;
        let r = layout.rects.get(&id)?;
        Some(r.x + r.w)
    }

    pub(in crate::appshell) fn shot_find_menu_has_sub(&self, text: &str) -> Option<(u32, (f32, f32))> {
        let tree = self.chrome_frame_tree()?;
        let layout = self.chrome_layout.as_ref()?;
        let row = tree.node_ids_with_class("n-dropdown-option").into_iter().find(|id| {
            subtree_text(&tree, *id).contains(text)
                && tree.node_ids_with_class("n-dropdown-option-body__suffix--has-submenu").into_iter()
                    .any(|s| is_descendant_of(&tree, s, *id))
        })?;
        let r = layout.rects.get(&row)?;
        Some((row, (r.x + r.w / 2.0, r.y + r.h / 2.0)))
    }

    pub(in crate::appshell) fn shot_menu_submenu_rect(&self, host: u32) -> Option<(u32, (f32, f32, f32, f32))> {
        let tree = self.chrome_frame_tree()?;
        let layout = self.chrome_layout.as_ref()?;
        let sub = {
            let tops: Vec<u32> = tree.node_ids_with_class("n-dropdown");
            tree.node_ids_with_class("n-dropdown-menu").into_iter().filter(|id| !tops.contains(id)).find(|id| {
                let mut cur = tree.get(*id).and_then(|n| n.parent);
                while let Some(p) = cur {
                    if p == host { return true; }
                    cur = tree.get(p).and_then(|n| n.parent);
                }
                false
            })?
        };
        let r = layout.rects.get(&sub)?;
        (r.w > 1.0 && r.h > 1.0).then_some((sub, (r.x, r.y, r.w, r.h)))
    }

    pub(super) fn shot_hover_under(&self, ancestor: u32) -> bool {
        let Some(chrome) = self.chrome.as_ref() else { return false };
        let tree = chrome.tree();
        let mut cur = self.hover;
        while let Some(id) = cur {
            if id == ancestor { return true; }
            cur = tree.get(id).and_then(|n| n.parent);
        }
        false
    }

    pub(in crate::appshell) fn shot_submenu_item_center(&self, text: &str) -> Option<(u32, (f32, f32))> {
        let tree = self.chrome_frame_tree()?;
        let layout = self.chrome_layout.as_ref()?;
        let tops: Vec<u32> = tree.node_ids_with_class("n-dropdown");
        for sub in tree.node_ids_with_class("n-dropdown-menu").into_iter().filter(|id| !tops.contains(id)) {
            for id in tree.node_ids_with_class("n-dropdown-option") {
                if !is_descendant_of(&tree, id, sub) { continue; }
                if option_label(&subtree_text(&tree, id)).contains(text) {
                    if let Some(r) = layout.rects.get(&id) { return Some((id, (r.x + r.w / 2.0, r.y + r.h / 2.0))); }
                }
            }
        }
        None
    }

    pub(in crate::appshell) fn shot_menu_item_center(&self, text: &str) -> Option<(u32, (f32, f32))> {
        let tree = self.chrome_frame_tree()?;
        let layout = self.chrome_layout.as_ref()?;
        for dd in tree.node_ids_with_class("n-dropdown") {
            for id in tree.node_ids_with_class("n-dropdown-option") {
                if !is_descendant_of(&tree, id, dd) { continue; }
                if option_label(&subtree_text(&tree, id)).contains(text) {
                    if let Some(r) = layout.rects.get(&id) { return Some((id, (r.x + r.w / 2.0, r.y + r.h / 2.0))); }
                }
            }
        }
        None
    }

    pub(in crate::appshell) fn shot_theme_submenu_defect(&self) -> Option<String> {
        let tree = self.chrome_frame_tree()?;
        let layout = self.chrome_layout.as_ref()?;
        if tree.node_ids_with_class("n-dropdown").is_empty() {
            return Some("视图下拉未展开（`.n-dropdown` 缺失）".into());
        }
        let row = tree.node_ids_with_class("n-dropdown-option").into_iter().find(|id| {
            subtree_text(&tree, *id).contains("主题")
                && tree.node_ids_with_class("n-dropdown-option-body__suffix--has-submenu").into_iter()
                    .any(|s| is_descendant_of(&tree, s, *id))
        });
        let Some(row) = row else { return Some("视图下拉里缺「主题」子菜单行（行内无 .…suffix--has-submenu）".into()); };
        let Some((sub_id, sub)) = self.shot_menu_submenu_rect(row) else {
            return Some(format!("「主题」子菜单无 rect（display:none 未展开）；hover={:?} 在「主题」行子树={}",
                self.hover, self.shot_hover_under(row)));
        };
        let mut items: Vec<(u32, String)> = Vec::new();
        for id in tree.node_ids_with_class("n-dropdown-option") {
            if is_descendant_of(&tree, id, sub_id) && layout.rects.contains_key(&id) {
                items.push((id, subtree_text(&tree, id)));
            }
        }
        for want in ["浅色", "护眼", "深色"] {
            if !items.iter().any(|(_, s)| option_label(s) == want) {
                let labels: Vec<&str> = items.iter().map(|(_, s)| s.as_str()).collect();
                return Some(format!("子菜单缺 `{want}` 项，实测={labels:?}"));
            }
        }
        if !self.shot_hover_under(row) {
            return Some(format!("指针已移入子菜单，但 hover={:?} 不在「主题」行子树（:hover 链断 ⇒ 子菜单会闪没）", self.hover));
        }
        println!("shot-app: theme_submenu sub=({:.0},{:.0} {:.0}x{:.0}) items={:?} hover={:?}",
            sub.0, sub.1, sub.2, sub.3, items.iter().map(|(_, s)| s.as_str()).collect::<Vec<_>>(), self.hover);
        None
    }

    pub(in crate::appshell) fn shot_theme_applied_defect(&mut self, w: u32, px: &[u8]) -> Option<String> {
        if self.theme_kind() != ThemeKind::Light {
            return Some(format!("宿主主题仍是 {:?}（settingsPut 未生效）", self.theme_kind()));
        }
        let js_theme = self.chrome.as_mut().map(|c| c.call_str_ret_arg("probeStore", "theme")).unwrap_or_default();
        if js_theme != "light" { return Some(format!("前端 store theme={js_theme:?} ≠ light")); }
        let live = self.chrome.as_ref().map(|c| c.tree())?;
        if !live.node_ids_with_class("n-dropdown").is_empty() || !live.node_ids_with_class("n-dropdown-menu").is_empty() {
            return Some("点击「浅色」后菜单/子菜单未收起".into());
        }
        let want = self.theme_var_rgb("--chrome");
        let idx = (((4 * w) + w / 2) * 4) as usize;
        if px.len() < idx + 3 { return Some(format!("帧数据不足（len={} < {}）", px.len(), idx + 3)); }
        let got = [px[idx], px[idx + 1], px[idx + 2]];
        let near = |p: [u8; 3]| p.iter().zip(want.iter()).all(|(a, b)| (*a as i32 - *b as i32).abs() <= 18);
        if !near(got) { return Some(format!("菜单栏底色 {got:?} ≠ light --chrome {want:?}（画面未换肤）")); }
        None
    }
}

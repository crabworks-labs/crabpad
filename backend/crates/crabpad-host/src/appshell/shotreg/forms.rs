//! 表单输入、渐进披露与设置滚动的宿主回归。
use super::*;

impl AppShell {
    pub(in crate::appshell) fn tap_sif_class(&mut self, class: &str) -> bool {
        let (id, cx, cy) = {
            let Some(chrome) = self.chrome.as_ref() else { return false };
            let t = chrome.tree();
            let Some(id) = t.node_ids_with_class(class).into_iter().next() else { return false };
            let Some(l) = self.chrome_layout.as_ref() else { return false };
            let Some(r) = l.rects.get(&id) else { return false };
            (id, r.x + r.w / 2.0, r.y + r.h / 2.0)
        };
        let Some(chrome) = self.chrome.as_mut() else { return false };
        let ops = chrome.tap_press(id, cx, cy).unwrap_or(0);
        self.drain_acts();
        println!("shot-app: sif_tap .{class} node={id} ops={ops}");
        true
    }

    pub(in crate::appshell) fn shot_sif_replace_defect(&mut self) -> Option<String> {
        let (replace, pattern, toggle_on) = {
            let tree = self.chrome.as_ref()?.tree();
            let replace = tree.node_ids_with_class("sif-replace").into_iter()
                .find(|id| tree.get(*id).is_some_and(|n| n.tag == "input"))?;
            let pattern = tree.node_ids_with_class("sif-pattern").into_iter()
                .find(|id| tree.get(*id).is_some_and(|n| n.tag == "input"))?;
            let toggle = tree.node_ids_with_class("sif-replace-toggle").into_iter().next()?;
            let on = tree.get(toggle)?.prop("class")
                .is_some_and(|c| c.split_whitespace().any(|k| k == "on"));
            (replace, pattern, on)
        };
        if !toggle_on { return Some("替换图标未进入 on 态".into()); }
        let l = self.chrome_layout.as_ref()?;
        let rp = *l.rects.get(&replace)?;
        let pp = *l.rects.get(&pattern)?;
        if rp.h < 1.0 { return Some("替换输入框高度塌陷".into()); }
        if rp.y < pp.y + pp.h - 0.5 {
            return Some(format!("替换行未排在查找行下方（替换 y={:.0}，查找底 {:.0}）", rp.y, pp.y + pp.h));
        }
        if let Some(f) = self.form.as_ref() {
            if f.id != replace { return Some(format!("焦点未转入替换框（{} != {replace}）", f.id)); }
        }
        let tree = self.chrome.as_ref()?.tree();
        if tree.find_by_class("sif-scope-edit").is_none() { return Some("范围编辑行未展开".into()); }
        for cls in ["sif-root", "sif-filters"] {
            let Some(id) = tree.node_ids_with_class(cls).into_iter()
                .find(|id| tree.get(*id).is_some_and(|n| n.tag == "input")) else {
                return Some(format!("缺少范围输入框 .{cls}"));
            };
            if l.rects.get(&id).map(|r| r.h).unwrap_or(0.0) < 1.0 {
                return Some(format!("范围输入框 .{cls} 高度塌陷"));
            }
        }
        None
    }

    pub(in crate::appshell) fn shot_sif_open_defect(&mut self) -> Option<String> {
        let pattern = {
            let t = self.chrome.as_ref()?.tree();
            t.node_ids_with_class("sif-pattern").into_iter()
                .find(|id| t.get(*id).is_some_and(|n| n.tag == "input"))?
        };
        let (panel_r, pat_r, stack_r) = {
            let t = self.chrome.as_ref()?.tree();
            let l = self.chrome_layout.as_ref()?;
            (*l.rects.get(&t.find_by_class("sif-panel")?)?, *l.rects.get(&pattern)?,
                *l.rects.get(&t.find_by_class("editor-stack")?)?)
        };
        if let Some(f) = self.form.as_ref() {
            if f.id != pattern { return Some(format!("表单焦点在 {} 而非查找输入框 {pattern}", f.id)); }
        } else {
            return Some("面板已打开但宿主没有表单焦点（caret 不会出现）".into());
        }
        let dpi = self.scale.dpi.max(0.25);
        if panel_r.w > 660.0 * dpi + 1.0 {
            return Some(format!("浮层宽度 {:.0} 过宽（上限 {:.0}）", panel_r.w, 660.0 * dpi));
        }
        if panel_r.x < stack_r.x - 0.5 || panel_r.x + panel_r.w > stack_r.x + stack_r.w + 0.5
            || panel_r.y < stack_r.y - 0.5 {
            return Some("浮层没有收在编辑区内".into());
        }
        {
            let tree = self.chrome.as_ref()?.tree();
            if tree.find_by_class("sif-replace").is_some() {
                return Some("替换行默认应隐藏（渐进披露）".into());
            }
            if tree.find_by_class("sif-replace-toggle").is_none() {
                return Some("缺少替换切换图标按钮".into());
            }
            {
                let l = self.chrome_layout.as_ref()?;
                let glass = tree.find_by_class("sif-glass")?;
                let svg = tree.get(glass)?.children.iter().copied()
                    .find(|id| tree.get(*id).is_some_and(|n| n.tag == "svg"))?;
                let rect = *l.rects.get(&svg)?;
                let mut painted = crate::vline::paint::Painted::default();
                crate::vline::svg::paint_svg(tree, svg, rect, 1.0, &mut painted);
                if painted.quads.is_empty() { return Some("查找图标未绘制（静态 SVG 属性通道断裂）".into()); }
            }
        }
        let editor_top = self.renderer.as_ref().and_then(|r| {
            let (rw, rh) = r.size();
            let c = self.chrome.as_ref()?;
            let l = self.chrome_layout.as_ref()?;
            editor_rect_from(c.tree(), l, rw, rh).map(|ed| ed[1])
        });
        if let Some(top) = editor_top {
            if (top - stack_r.y).abs() > 0.5 {
                return Some(format!("编辑器层顶缘 {top:.0} 未对齐 editor-stack 顶缘 {:.0}（浮层不应推挤编辑器）", stack_r.y));
            }
        }
        let snap = self.form.as_ref().map(|f| (f.id, f.input.text().to_string(), f.input.caret()))?;
        let fp = crate::vline::paint::FormPaint { id: snap.0, text: &snap.1, caret: snap.2, preedit: "", caret_on: true };
        let mut ranges = Vec::new();
        let painted = {
            let t = self.chrome.as_ref()?.tree();
            let l = self.chrome_layout.as_ref()?;
            let f = self.font.as_mut()?;
            crate::vline::paint::paint_with_form_traced(t, l, f, Some(&fp), Some(&mut ranges))
        };
        let inside = |x: f32, y: f32| {
            x >= panel_r.x && x <= panel_r.x + panel_r.w && y >= panel_r.y && y <= panel_r.y + panel_r.h
        };
        let text_ok = painted.texts.iter().any(|t| inside(t.origin[0], t.origin[1]));
        if !text_ok { return Some("查找面板内没有任何文本（placeholder 未上屏）".into()); }
        let caret_ok = shot_form_caret(&painted, &ranges, pattern).is_some_and(|rect| inside(rect[0], rect[1]));
        if !caret_ok { return Some("查找输入框没有 caret quad".into()); }
        if pat_r.w <= 0.0 || pat_r.h <= 0.0 { return Some("查找输入框几何塌陷".into()); }
        None
    }

    pub(in crate::appshell) fn shot_sif_typed_defect(&mut self) -> Option<String> {
        let expect = "tools";
        let form_text = self.form.as_ref().map(|f| f.input.text().to_string()).unwrap_or_default();
        if form_text != expect { return Some(format!("宿主 FormState='{form_text}' ≠ '{expect}'")); }
        let js = self.chrome.as_mut().map(|c| c.call_str_ret_arg("inputs", "")).unwrap_or_default();
        let arr: Vec<serde_json::Value> = serde_json::from_str(&js).unwrap_or_default();
        let hit = arr.iter().find(|v| v["className"].as_str().unwrap_or("").contains("sif-pattern"));
        let Some(hit) = hit else { return Some(format!("JS 探针找不到 .sif-pattern（快照 {js}）")); };
        let js_val = hit["value"].as_str().unwrap_or("");
        if js_val != expect {
            return Some(format!("JS input.value='{js_val}' ≠ '{expect}'（v-model 未同步；快照 {js}）"));
        }
        {
            let tree = self.chrome.as_ref()?.tree();
            let l = self.chrome_layout.as_ref()?;
            let panel = *l.rects.get(&tree.find_by_class("sif-panel")?)?;
            let go = tree.node_ids_with_class("n-button").into_iter().find(|id| {
                tree.get(*id).is_some_and(|n| n.tag == "button")
                    && l.rects.get(id).is_some_and(|r| panel.contains(r.x + 1.0, r.y + r.h / 2.0))
            });
            match go {
                Some(id) if tree.get(id).and_then(|n| n.prop("disabled")) == Some("true") => {
                    return Some("已输入查找词但「全部查找」仍为禁用态".into());
                }
                None => return Some("找不到「全部查找」按钮".into()),
                _ => {}
            }
        }
        let snap = self.form.as_ref().map(|f| (f.id, f.input.text().to_string(), f.input.caret()))?;
        let fp = crate::vline::paint::FormPaint { id: snap.0, text: &snap.1, caret: snap.2, preedit: "", caret_on: true };
        let mut ranges = Vec::new();
        let painted = {
            let t = self.chrome.as_ref()?.tree();
            let l = self.chrome_layout.as_ref()?;
            let f = self.font.as_mut()?;
            crate::vline::paint::paint_with_form_traced(t, l, f, Some(&fp), Some(&mut ranges))
        };
        if !painted.texts.iter().any(|t| t.text == expect) { return Some("paint 层没有画出键入文本".into()); }
        let content_x = {
            let t = self.chrome.as_ref()?.tree();
            let l = self.chrome_layout.as_ref()?;
            let n = t.get(snap.0)?;
            l.rects.get(&snap.0)?.x + n.style.padding.left + n.style.border_width
        };
        let caret = shot_form_caret(&painted, &ranges, snap.0);
        match caret {
            Some(rect) if rect[0] > content_x + 10.0 => {
                println!("shot-app: sif_caret node={} rect={rect:?} content_x={content_x:.1} range={:?}", snap.0, crate::vline::paint::trace_range_of(&ranges, snap.0));
                None
            }
            Some(rect) => Some(format!("caret x={:.1} 未跟随文本（内容左缘 {content_x:.1}）", rect[0])),
            None => Some(format!("键入后 caret 缺失或歧义（输入节点 {}）", snap.0)),
        }
    }

    pub(in crate::appshell) fn shot_sif_closed_defect(&mut self) -> Option<String> {
        let tree = self.chrome.as_ref()?.tree();
        if tree.find_by_class("sif-panel").is_some() { return Some("面板关闭后 .sif-panel 仍在树里".into()); }
        if tree.find_by_class("sif-layer").is_some() { return Some("面板关闭后 .sif-layer 仍在树里".into()); }
        if self.form.is_some() { return Some("面板关闭后表单焦点未清".into()); }
        None
    }

    pub(in crate::appshell) fn shot_settings_scroll_open_defect(&self) -> Option<String> {
        let tree = self.chrome.as_ref()?.tree();
        let layout = self.chrome_layout.as_ref()?;
        let body = tree.find_by_class("modal-body")?;
        let rect = layout.rects.get(&body)?;
        let range = self.chrome_scroll_ranges.get(&body)?;
        println!("shot-app: settings_scroll body={body} y={:.0} h={:.0} client={:.0} content={:.0} off={:.0}",
            rect.y, rect.h, range.client_h, range.content_h, self.chrome_scroll.get(&body).copied().unwrap_or(0.0));
        if range.content_h <= range.client_h + 1.0 {
            return Some(format!("设置内容未溢出（content {:.0} ≤ client {:.0}）", range.content_h, range.client_h));
        }
        if self.chrome_scroll.get(&body).copied().unwrap_or(0.0) > 0.5 { return Some("刚打开时偏移非 0".into()); }
        if tree.node_ids_with_class("settings-section").is_empty() { return Some("设置面板没有 .settings-section".into()); }
        None
    }

    pub(in crate::appshell) fn shot_settings_scrolled_defect(&self) -> Option<String> {
        // padding 必须取与 compose 同源的解析树。
        let tree = self.chrome_frame_tree()?;
        let layout = self.chrome_layout.as_ref()?;
        let body = tree.find_by_class("modal-body")?;
        let body_rect = *layout.rects.get(&body)?;
        let range = *self.chrome_scroll_ranges.get(&body)?;
        let off = self.chrome_scroll.get(&body).copied().unwrap_or(0.0);
        let max = (range.content_h - range.client_h).max(0.0);
        let pad = tree.get(body).map(|n| n.style.padding).unwrap_or_default();
        let view_top = body_rect.y + pad.top;
        let view_bottom = view_top + range.client_h;
        let sections = tree.node_ids_with_class("settings-section");
        let first = sections.first().and_then(|id| layout.rects.get(id)).copied();
        let last = sections.last().and_then(|id| layout.rects.get(id)).copied();
        let (Some(first), Some(last)) = (first, last) else { return Some("缺 .settings-section rect".into()); };
        println!("shot-app: settings_scrolled off={off:.0}/{max:.0} view=[{:.2},{:.2}] first_bottom={:.0} last=[{:.0},{:.0}]",
            view_top, view_bottom, first.y + first.h, last.y, last.y + last.h);
        if off <= 0.5 { return Some("滚轮后偏移仍为 0".into()); }
        if (off - max).abs() > 1.5 { return Some(format!("滚轮未到达内容底（off {off:.0} ≠ max {max:.0}）")); }
        if last.y + last.h > view_bottom + 2.0 {
            return Some(format!("末组尾部未对齐可视区底（last_bottom={:.0} > view_bottom={:.0}）", last.y + last.h, view_bottom));
        }
        if first.y + first.h > view_top + 0.5 {
            return Some(format!("首组未滚出上沿（first_bottom={:.0} > view_top={:.0}）", first.y + first.h, view_top));
        }
        None
    }
}

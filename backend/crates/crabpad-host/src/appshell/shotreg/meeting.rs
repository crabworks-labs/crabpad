//! 会议页面、输入回流、设置滚动和菜单层叠的截图断言。
use super::*;

impl AppShell {
    pub(in crate::appshell) fn shot_meeting_menu_defect(&mut self, px: &[u8]) -> Option<String> {
        let Some(tree) = self.chrome_frame_tree() else {
            return Some("chrome 未就绪".into());
        };
        let Some(layout) = self.chrome_layout.clone() else {
            return Some("chrome 布局未就绪".into());
        };
        let meeting = tree.find_by_class("meeting-mode")?;
        if layout.rects.get(&meeting).is_none() {
            return Some("会议层无布局 rect（meeting-mode 未展开）".into());
        }
        let dd_id = tree.node_ids_with_class("n-dropdown").first().copied()?;
        let Some(dr) = layout.rects.get(&dd_id).copied() else {
            return Some("菜单无布局 rect（tap 未展开下拉）".into());
        };
        let Some(font) = self.font.as_mut() else {
            return Some("字体未就绪".into());
        };
        let mut ranges: crate::vline::paint::PaintRanges = Vec::new();
        let painted = crate::vline::paint::paint_with_form_traced(
            &tree, &layout, font, None, Some(&mut ranges),
        );
        let panel = {
            let mut found = None;
            let mut stack = vec![dd_id];
            while let Some(id) = stack.pop() {
                if let Some(n) = tree.get(id) {
                    stack.extend(n.children.iter().copied());
                    if n.prop("class").is_some_and(|c| c.contains("n-dropdown-menu"))
                        && n.style.background.is_some()
                    {
                        found = Some(id);
                        break;
                    }
                }
            }
            found
        };
        let Some(panel) = panel else {
            return Some("菜单里找不到带底色的 `.n-dropdown-menu`（面板未进树）".into());
        };
        let meeting_content = tree
            .find_by_class("meeting-home")
            .or_else(|| tree.find_by_class("meeting-mode"));
        let Some(meeting_content) = meeting_content else {
            return Some("会议层内找不到内容节点（meeting-home / meeting-mode 都缺）".into());
        };
        let Some((panel_start, panel_end)) = crate::vline::paint::trace_range_of(&ranges, panel) else {
            return Some(format!("菜单面板 #{panel} 没有任何绘制区间（未被绘制）"));
        };
        let Some((content_start, content_end)) = crate::vline::paint::trace_range_of(&ranges, meeting_content) else {
            return Some(format!("会议内容 #{meeting_content} 没有任何绘制区间（未被绘制）"));
        };
        println!(
            "shot-app: meeting_menu 区间 菜单#{panel}=[{panel_start},{panel_end}) 会议内容#{meeting_content}=[{content_start},{content_end}) raised_from={} order_len={}",
            painted.raised_from, painted.order.len()
        );
        if panel_start < painted.raised_from {
            return Some(format!(
                "菜单面板没落进提升层（start={panel_start} < raised_from {}）", painted.raised_from
            ));
        }
        if panel_start <= content_start {
            return Some(format!(
                "菜单面板先于会议内容绘制（菜单 start={panel_start} ≤ 会议内容 start={content_start}）——后画的会议层整片盖住菜单，就是用户报的「菜单被遮住」"
            ));
        }
        // 两侧浅色背景相同，单点底色比较会假绿；墨迹与绘制区间互为旁证。
        let panel_bg = tree.get(panel).and_then(|n| n.style.background).map(|c| {
            [(c[0] * 255.0).round() as i32, (c[1] * 255.0).round() as i32, (c[2] * 255.0).round() as i32]
        });
        let (w, h) = self.renderer.as_ref()?.size();
        let x0 = (dr.x.max(0.0) as u32 + 3).min(w.saturating_sub(1));
        let x1 = ((dr.x + dr.w) as u32).saturating_sub(3).min(w.saturating_sub(1));
        let y0 = (dr.y.max(0.0) as u32 + 3).min(h.saturating_sub(1));
        let y1 = ((dr.y + dr.h) as u32).saturating_sub(3).min(h.saturating_sub(1));
        let mut ink = 0u32;
        for y in y0..=y1 {
            for x in x0..=x1 {
                let i = ((y * w + x) * 4) as usize;
                let p = [px[i] as i32, px[i + 1] as i32, px[i + 2] as i32];
                let far = match panel_bg {
                    Some(bg) => (p[0] - bg[0]).abs() > 30 || (p[1] - bg[1]).abs() > 30 || (p[2] - bg[2]).abs() > 30,
                    None => p.iter().any(|v| (v - 255).abs() > 30),
                };
                if far { ink += 1; }
            }
        }
        let text_inside = painted.order.iter().filter(|op| {
            if let PaintOp::Text(ti) = op {
                let t = &painted.texts[*ti];
                t.origin[0] >= dr.x && t.origin[0] < dr.x + dr.w
                    && t.origin[1] >= dr.y && t.origin[1] < dr.y + dr.h
            } else { false }
        }).count();
        println!(
            "shot-app: meeting_menu 墨迹 面板区域 x[{x0},{x1}] y[{y0},{y1}] ink={ink} 文本项={text_inside} panel_bg={panel_bg:?}"
        );
        if ink < 300 {
            return Some(format!(
                "菜单面板区域几乎没有墨迹（ink={ink} < 300，文本项={text_inside}）——面板没画出来或被会议层盖住"
            ));
        }
        None
    }

    pub(in crate::appshell) fn shot_meeting_settings_defect(&self) -> Option<String> {
        let Some(chrome) = self.chrome.as_ref() else {
            return Some("chrome 未就绪（会议设置弹窗无从检查）".into());
        };
        let Some(layout) = self.chrome_layout.as_ref() else {
            return Some("chrome 布局未就绪（会议设置弹窗无 rect）".into());
        };
        let tree = chrome.tree();
        let dpi = self.scale.dpi.max(0.25);
        let Some((vw, vh)) = self.renderer.as_ref().map(|r| r.size()) else {
            return Some("renderer 未就绪（取不到视口尺寸）".into());
        };
        let Some(dialog) = tree.find_by_class("ms-dialog") else {
            return Some("缺 .ms-dialog 节点（会议设置弹窗未渲染）".into());
        };
        let Some(r) = layout.rects.get(&dialog).copied() else {
            return Some(".ms-dialog 无布局 rect".into());
        };
        println!(
            "shot-app: meeting_settings dialog=({:.0},{:.0} {:.0}x{:.0}) 视口={vw}x{vh} dpi={dpi:.2}", r.x, r.y, r.w, r.h
        );
        if r.x < -0.5 || r.y < -0.5 || r.x + r.w > vw as f32 + 0.5 || r.y + r.h > vh as f32 + 0.5 {
            return Some(format!(
                "弹窗越出窗体：rect {:.1},{:.1} {:.1}x{:.1} / 视口 {vw}x{vh}（底边超出 {:.1} 物理 px，footer 被裁）",
                r.x, r.y, r.w, r.h, r.y + r.h - vh as f32
            ));
        }
        let Some(foot) = tree.find_by_class("ms-foot").and_then(|id| layout.rects.get(&id).copied()) else {
            return Some("缺 .ms-foot 或其 rect（footer 未渲染）".into());
        };
        if foot.y < r.y - 0.5 || foot.y + foot.h > r.y + r.h + 0.5 {
            return Some(format!(
                "footer 不在弹窗内：foot {:.1}..{:.1} / 弹窗 {:.1}..{:.1}（底部被卡片裁掉）",
                foot.y, foot.y + foot.h, r.y, r.y + r.h
            ));
        }
        if foot.y + foot.h > vh as f32 + 0.5 {
            return Some(format!("footer 落在视口外：底边 {:.1} > 视口高 {vh}", foot.y + foot.h));
        }
        let Some(panel) = tree.find_by_class("ms-panel") else {
            return Some("缺 .ms-panel 节点（正文面板未渲染）".into());
        };
        let Some(pr) = layout.rects.get(&panel).copied() else {
            return Some(".ms-panel 无布局 rect".into());
        };
        if pr.y + pr.h > foot.y + 0.5 {
            return Some(format!("面板底 {:.1} 越过 footer 顶 {:.1}（正文画进页脚带）", pr.y + pr.h, foot.y));
        }
        let Some(range) = self.chrome_scroll_ranges.get(&panel).copied() else {
            return Some("面板没有滚动范围（内容超长时被硬裁）".into());
        };
        println!(
            "shot-app: meeting_settings panel=({:.0}..{:.0}) footer=({:.0}..{:.0}) client={:.0} content={:.0}",
            pr.y, pr.y + pr.h, foot.y, foot.y + foot.h, range.client_h, range.content_h
        );
        if range.content_h <= range.client_h + 1.0 {
            return Some(format!(
                "面板内容未溢出（content {:.0} ≤ client {:.0}）——asr 页签应超长", range.content_h, range.client_h
            ));
        }
        if tree.find_by_class("n-select").is_none() {
            return Some("缺 .n-select 节点（会议设置下拉未走 naive AppSelect）".into());
        }
        let Some(ctrl) = tree.find_by_class("n-base-selection") else {
            return Some("缺 .n-base-selection（NSelect 未渲染选择器）".into());
        };
        let Some(cr) = layout.rects.get(&ctrl).copied() else {
            return Some(".n-base-selection 无布局 rect".into());
        };
        if cr.h < 30.0 * dpi - 1.0 {
            return Some(format!(
                ".n-base-selection 高 {:.1} < 30 逻辑 px（dpi {dpi:.2}，壳未接管控件尺寸）", cr.h
            ));
        }
        None
    }

    pub(in crate::appshell) fn shot_meeting_settings_scrolled_defect(&self) -> Option<String> {
        // padding 必须取解析副本，不能拿未套 CSS/DPI 的源码树算可视区。
        let Some(tree) = self.chrome_frame_tree() else {
            return Some("chrome 解析副本未就绪（会议设置滚动无从检查）".into());
        };
        let Some(layout) = self.chrome_layout.as_ref() else {
            return Some("chrome 布局未就绪（会议设置滚动无 rect）".into());
        };
        let Some((_vw, vh)) = self.renderer.as_ref().map(|r| r.size()) else {
            return Some("renderer 未就绪（取不到视口尺寸）".into());
        };
        let Some(foot) = tree.find_by_class("ms-foot").and_then(|id| layout.rects.get(&id).copied()) else {
            return Some("缺 .ms-foot 或其 rect".into());
        };
        if foot.y + foot.h > vh as f32 + 0.5 {
            return Some(format!("滚到底后 footer 出窗：底边 {:.1} > 视口高 {vh}", foot.y + foot.h));
        }
        let Some(panel) = tree.find_by_class("ms-panel") else {
            return Some("缺 .ms-panel 节点".into());
        };
        let Some(pr) = layout.rects.get(&panel).copied() else {
            return Some(".ms-panel 无布局 rect".into());
        };
        let Some(range) = self.chrome_scroll_ranges.get(&panel).copied() else {
            return Some("面板没有滚动范围".into());
        };
        let off = self.chrome_scroll.get(&panel).copied().unwrap_or(0.0);
        let max = (range.content_h - range.client_h).max(0.0);
        let pad = tree.get(panel).map(|n| n.style.padding).unwrap_or_default();
        let view_top = pr.y + pad.top;
        let view_bottom = view_top + range.client_h;
        let rows = tree.node_ids_with_class("ms-row");
        let Some(last) = rows.last().and_then(|id| layout.rects.get(id)).copied() else {
            return Some(format!("面板内没有 .ms-row（实测 {} 行）", rows.len()));
        };
        println!(
            "shot-app: meeting_settings_scrolled off={off:.0}/{max:.0} view=[{:.0},{:.0}] last_row=[{:.0},{:.0}] footer={:.0}..{:.0}",
            view_top, view_bottom, last.y, last.y + last.h, foot.y, foot.y + foot.h
        );
        if off <= 0.5 {
            return Some("滚轮后偏移仍为 0（事件没有落到面板）".into());
        }
        if (off - max).abs() > 1.5 {
            return Some(format!("滚轮未到内容底（off {off:.0} ≠ max {max:.0}）"));
        }
        if last.y + last.h > view_bottom + 2.0 {
            return Some(format!(
                "末行未进入可视区：last_bottom={:.1} > view_bottom={:.1}", last.y + last.h, view_bottom
            ));
        }
        if last.y < view_top - 0.5 {
            return Some(format!(
                "末行滚过可视区上沿：last_top={:.1} < view_top={:.1}", last.y, view_top
            ));
        }
        None
    }

    pub(in crate::appshell) fn shot_meeting_home_defect(&self) -> Option<String> {
        let Some(chrome) = self.chrome.as_ref() else {
            return Some("chrome 未就绪（会议首页无从检查）".into());
        };
        let Some(layout) = self.chrome_layout.as_ref() else {
            return Some("chrome 布局未就绪（会议首页无 rect）".into());
        };
        let tree = chrome.tree();
        let dpi = self.scale.dpi.max(0.25);
        let Some((vw, _vh)) = self.renderer.as_ref().map(|r| r.size()) else {
            return Some("renderer 未就绪（取不到视口尺寸）".into());
        };
        let Some(root) = tree.find_by_class("meeting-home") else {
            return Some("缺 .meeting-home 节点（会议模式未进入首页）".into());
        };
        let Some(rr) = layout.rects.get(&root).copied() else {
            return Some(".meeting-home 无布局 rect".into());
        };
        if (rr.w - vw as f32).abs() > 2.0 * dpi || rr.x.abs() > 2.0 * dpi {
            return Some(format!(".meeting-home rect x={:.1} w={:.1} ≠ 视口宽 {vw}（编辑区未铺满）", rr.x, rr.w));
        }
        let Some(head) = tree.find_by_class("mh-head").and_then(|id| layout.rects.get(&id).copied()) else {
            return Some("缺 .mh-head 或其 rect（页头未渲染）".into());
        };
        if head.h < 30.0 * dpi {
            return Some(format!(".mh-head 高 {:.1} 逻辑 px < 30（页头塌陷）", head.h / dpi));
        }
        let Some(search) = tree.find_by_class("mh-search-input").and_then(|id| layout.rects.get(&id).copied()) else {
            return Some("缺 .mh-search-input 或其 rect（搜索框不可点/不可输）".into());
        };
        if search.w < 160.0 * dpi || search.h < 18.0 * dpi {
            return Some(format!(
                ".mh-search-input {:.1}x{:.1} 逻辑 px 过小（应 ≥160x18）", search.w / dpi, search.h / dpi
            ));
        }
        let has_content = tree.find_by_class("mh-empty").is_some()
            || tree.find_by_class("mh-group").is_some() || tree.find_by_class("mh-results").is_some();
        if !has_content {
            return Some("首页列表既无空态也无分组（内容区空白）".into());
        }
        let limit = vw as f32 + 2.0 * dpi;
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            if let Some(n) = tree.get(id) {
                stack.extend(n.children.iter().copied());
                if let Some(r) = layout.rects.get(&id) {
                    if r.x + r.w > limit || r.x < -2.0 * dpi {
                        return Some(format!(
                            "横向溢出：节点 {id} class=\"{}\" rect x={:.1}..{:.1} 越出视口 0..{vw}",
                            n.prop("class").unwrap_or(""), r.x, r.x + r.w
                        ));
                    }
                }
            }
        }
        None
    }

    pub(in crate::appshell) fn shot_meeting_create_defect(&self) -> Option<String> {
        let Some(chrome) = self.chrome.as_ref() else {
            return Some("chrome 未就绪（新建弹窗无从检查）".into());
        };
        let Some(layout) = self.chrome_layout.as_ref() else {
            return Some("chrome 布局未就绪（新建弹窗无 rect）".into());
        };
        let tree = chrome.tree();
        let dpi = self.scale.dpi.max(0.25);
        let Some((vw, vh)) = self.renderer.as_ref().map(|r| r.size()) else {
            return Some("renderer 未就绪（取不到视口尺寸）".into());
        };
        let Some(dialog) = tree.find_by_class("mcd-dialog") else {
            return Some("缺 .mcd-dialog 节点（新建弹窗未渲染）".into());
        };
        let Some(r) = layout.rects.get(&dialog).copied() else {
            return Some(".mcd-dialog 无布局 rect".into());
        };
        if r.x < -0.5 || r.y < -0.5 || r.x + r.w > vw as f32 + 0.5 || r.y + r.h > vh as f32 + 0.5 {
            return Some(format!("弹窗越出窗体：rect {:.1},{:.1} {:.1}x{:.1} / 视口 {vw}x{vh}", r.x, r.y, r.w, r.h));
        }
        if r.y >= vh as f32 * 0.5 {
            return Some(format!("弹窗未顶部锚定：top={:.1} ≥ 窗高一半 {}（旧居中态）", r.y, vh / 2));
        }
        let want_w = (640.0 * dpi).min(vw as f32 - 48.0 * dpi);
        if (r.w - want_w).abs() > 2.0 * dpi {
            return Some(format!("弹窗宽 {:.1} 逻辑 px ≠ 期望 {:.1}（640 或视口-48）", r.w / dpi, want_w / dpi));
        }
        let want_x = (vw as f32 - r.w) / 2.0;
        if (r.x - want_x).abs() > 2.0 * dpi {
            return Some(format!("弹窗未水平居中：x={:.1} ≠ {:.1}", r.x, want_x));
        }
        let inner_w = r.w - 40.0 * dpi;
        let fields = tree.node_ids_with_class("mcd-field");
        if fields.len() < 2 {
            return Some(format!(".mcd-field 仅 {} 个（项目/标题字段未渲染）", fields.len()));
        }
        for id in fields {
            let Some(fr) = layout.rects.get(&id) else {
                return Some(format!(".mcd-field 节点 {id} 无 rect"));
            };
            if (fr.w - inner_w).abs() > 2.5 * dpi {
                return Some(format!(
                    ".mcd-field 宽 {:.1} ≠ 内容宽 {:.1}（旧 grid 隐式单列＝输入框挤成窄条）", fr.w / dpi, inner_w / dpi
                ));
            }
        }
        let Some(title) = tree.find_by_class("mcd-title-input").and_then(|id| layout.rects.get(&id).copied()) else {
            return Some("缺 .mcd-title-input 或其 rect（标题输入框不可输入）".into());
        };
        if title.h < 24.0 * dpi || title.w < inner_w - 2.0 * dpi {
            return Some(format!(
                "标题输入框 {:.1}x{:.1} 逻辑 px 过小（应撑满 {:.1} 宽且 ≥24 高）", title.w / dpi, title.h / dpi, inner_w / dpi
            ));
        }
        None
    }

    pub(in crate::appshell) fn shot_meeting_typed_defect(&mut self) -> Option<String> {
        let raw = self.chrome.as_mut().map(|c| c.call_str_ret_arg("probeMeeting", "state")).unwrap_or_default();
        let v: serde_json::Value = serde_json::from_str(&raw).unwrap_or(serde_json::Value::Null);
        let title = v.get("title").and_then(|x| x.as_str()).unwrap_or("");
        if title != SHOT_MEETING_TITLE {
            return Some(format!("store.title={title:?} ≠ 键入 {SHOT_MEETING_TITLE:?}（宿主编辑链未回写 v-model）"));
        }
        if v.get("create").and_then(|x| x.as_bool()) != Some(true) {
            return Some("新建弹窗意外关闭（本帧应在弹窗内显示键入文本）".into());
        }
        let form_text = self.form.as_ref().map(|f| f.input.text().to_string()).unwrap_or_default();
        if form_text != SHOT_MEETING_TITLE {
            return Some(format!("宿主 FormState={form_text:?} ≠ 键入值（焦点被抢走？）"));
        }
        let js = self.chrome.as_mut().map(|c| c.call_str_ret_arg("inputs", "")).unwrap_or_default();
        let arr: Vec<serde_json::Value> = serde_json::from_str(&js).unwrap_or_default();
        let hit = arr.iter().find(|x| x["className"].as_str().unwrap_or("").contains("mcd-title-input"));
        let Some(hit) = hit else {
            return Some(format!("JS 探针找不到 .mcd-title-input（快照 {js}）"));
        };
        let js_val = hit["value"].as_str().unwrap_or("");
        if js_val != SHOT_MEETING_TITLE {
            return Some(format!("JS input.value={js_val:?} ≠ 键入值（v-model 未同步）"));
        }
        let (tree, layout) = match (self.chrome.as_ref(), self.chrome_layout.as_ref()) {
            (Some(c), Some(l)) => (c.tree(), l),
            _ => return Some("chrome/layout 未就绪".into()),
        };
        let Some(id) = tree.find_by_class("mcd-title-input") else {
            return Some("树里找不到 .mcd-title-input（键入后节点消失）".into());
        };
        let Some(r) = layout.rects.get(&id).copied() else {
            return Some(".mcd-title-input 无 layout rect".into());
        };
        let dpi = self.scale.dpi.max(0.25);
        let Some(f) = self.font.as_mut() else {
            return Some("font ctx 未就绪（无法核对绘制层）".into());
        };
        let p = crate::vline::paint::paint(tree, layout, f);
        let painted = p.texts.iter().any(|t| {
            t.text == SHOT_MEETING_TITLE && t.origin[0] >= r.x - 1.0 && t.origin[0] <= r.x + r.w + 1.0
                && t.origin[1] >= r.y - 2.0 && t.origin[1] <= r.y + r.h + 2.0 * dpi
        });
        if !painted {
            return Some("绘制层没有画出键入文本（状态对但屏幕上看不见）".into());
        }
        None
    }

    pub(in crate::appshell) fn shot_meeting_workbench_defect(&self) -> Option<String> {
        let Some(chrome) = self.chrome.as_ref() else {
            return Some("chrome 未就绪（工作台无从检查）".into());
        };
        let Some(layout) = self.chrome_layout.as_ref() else {
            return Some("chrome 布局未就绪（工作台无 rect）".into());
        };
        let tree = chrome.tree();
        let dpi = self.scale.dpi.max(0.25);
        let Some((vw, vh)) = self.renderer.as_ref().map(|r| r.size()) else {
            return Some("renderer 未就绪（取不到视口尺寸）".into());
        };
        let Some(root) = tree.find_by_class("meeting-mode") else {
            return Some("缺 .meeting-mode 节点（工作台未渲染）".into());
        };
        let Some(top) = tree.find_by_class("mm-topbar").and_then(|id| layout.rects.get(&id).copied()) else {
            return Some("缺 .mm-topbar 或其 rect（工作台页头未渲染）".into());
        };
        if top.h < 40.0 * dpi {
            return Some(format!(".mm-topbar 高 {:.1} 逻辑 px < 40（页头塌陷）", top.h / dpi));
        }
        let Some(title) = tree.find_by_class("mm-title").and_then(|id| layout.rects.get(&id).copied()) else {
            return Some("缺 .mm-title 或其 rect（标题输入框不可点）".into());
        };
        if title.w < 120.0 * dpi || title.h < 24.0 * dpi {
            return Some(format!(".mm-title {:.1}x{:.1} 逻辑 px 过小（应 ≥120x24）", title.w / dpi, title.h / dpi));
        }
        let Some(body) = tree.find_by_class("mm-body").and_then(|id| layout.rects.get(&id).copied()) else {
            return Some("缺 .mm-body 或其 rect（双栏主体未渲染）".into());
        };
        let min_body_h = (vh as f32 * 0.4).max(200.0 * dpi);
        if body.h < min_body_h {
            return Some(format!(".mm-body 高 {:.1} < 期望下限 {:.1}（主体塌陷）", body.h, min_body_h));
        }
        let notes = tree.find_by_class("mm-notes").and_then(|id| layout.rects.get(&id).copied());
        let transcript = tree.find_by_class("mm-transcript").and_then(|id| layout.rects.get(&id).copied());
        let (Some(notes), Some(transcript)) = (notes, transcript) else {
            return Some("缺 .mm-notes / .mm-transcript 或其 rect（双栏未渲染）".into());
        };
        if notes.w < 200.0 * dpi || transcript.w < 200.0 * dpi {
            return Some(format!("双栏宽 {:.1}+{:.1} 逻辑 px（应各 ≥200，单栏被压扁）", notes.w / dpi, transcript.w / dpi));
        }
        if (notes.x + notes.w - transcript.x).abs() > 2.0 * dpi {
            return Some(format!("双栏未并排：笔记右缘 {:.1} ≠ 转写左缘 {:.1}", notes.x + notes.w, transcript.x));
        }
        if (notes.w + transcript.w - body.w).abs() > 2.0 * dpi {
            return Some(format!("双栏总宽 {:.1} ≠ 主体宽 {:.1}", notes.w + transcript.w, body.w));
        }
        let Some(np_input) = tree.find_by_class("np-input").and_then(|id| layout.rects.get(&id).copied()) else {
            return Some("缺 .np-input 或其 rect（笔记输入框不可点/不可输）".into());
        };
        if np_input.w < 120.0 * dpi || np_input.h < 24.0 * dpi {
            return Some(format!(".np-input {:.1}x{:.1} 逻辑 px 过小（应 ≥120x24）", np_input.w / dpi, np_input.h / dpi));
        }
        let limit = vw as f32 + 2.0 * dpi;
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            if let Some(n) = tree.get(id) {
                stack.extend(n.children.iter().copied());
                if let Some(r) = layout.rects.get(&id) {
                    if r.x + r.w > limit || r.x < -2.0 * dpi {
                        return Some(format!(
                            "横向溢出：节点 {id} class=\"{}\" rect x={:.1}..{:.1} 越出视口 0..{vw}",
                            n.prop("class").unwrap_or(""), r.x, r.x + r.w
                        ));
                    }
                }
            }
        }
        None
    }
}

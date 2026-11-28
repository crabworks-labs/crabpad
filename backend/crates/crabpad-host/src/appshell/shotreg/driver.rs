//! 当前帧采样结束后，沿真实宿主交互路径驱动下一帧。
use super::*;

impl AppShell {
    pub(in crate::appshell) fn shot_drive(&mut self, step: usize, el: &ActiveEventLoop) {
        let next = step + 1;
        if let Some(shot) = self.shot.as_mut() { shot.step = next; }
        if (18..=23).contains(&next) {
            if next == 18 {
                if let Some(chrome) = self.chrome.as_mut() {
                    let _ = chrome.call_str_ret_arg("probeUi", r#"["settingsOpen",false]"#);
                    let _ = chrome.sync();
                }
            }
            self.tap_menu_title(next - 18);
            if next == 18 {
                self.shot_relayout_chrome();
                let row = self.chrome.as_ref().and_then(|c| {
                    let layout = self.chrome_layout.as_ref()?;
                    c.tree().node_ids_with_class("n-dropdown-option-body").into_iter()
                        .find_map(|id| layout.rects.get(&id).map(|r| (id, *r)))
                });
                if let Some((_, r)) = row {
                    self.shot_point(r.x + r.w / 2.0, r.y + r.h / 2.0);
                } else {
                    println!("shot-app: menu_hover_row FAIL（菜单里没有带 rect 的选项行）");
                    if let Some(shot) = self.shot.as_mut() { shot.failures.push("menu-hover-row".to_string()); }
                }
            }
            self.request_redraw();
            return;
        }
        match next {
            1 => { self.open_menu(0); self.request_redraw(); }
            2 => {
                self.close_overlay();
                self.ask("shot", "这是一条冒烟确认消息。", false);
                self.request_redraw();
            }
            3 => {
                self.close_overlay();
                if let Some(chrome) = self.chrome.as_mut() {
                    let r = chrome.call_str_ret_arg("probeUi", r#"["openSettings"]"#);
                    println!("shot-app: open_settings -> {r}");
                    let _ = chrome.sync();
                }
                self.request_redraw();
            }
            4 => { self.request_redraw(); }
            5 => {
                if let Some(chrome) = self.chrome.as_mut() {
                    let _ = chrome.call_str_ret_arg("probeUi", r#"["settingsOpen",false]"#);
                }
                self.request_redraw();
            }
            6 => {
                if let Some(chrome) = self.chrome.as_mut() {
                    let r = chrome.call_str_ret_arg("probeUi", r#"["openFindPanel"]"#);
                    println!("shot-app: open_find -> {r}");
                }
                self.request_redraw();
            }
            7 => { self.request_redraw(); }
            8 => {
                if let Some(chrome) = self.chrome.as_mut() {
                    let _ = chrome.call_str_ret_arg("probeUi", r#"["findPanelVisible",false]"#);
                }
                if let Some(ws) = self.shot_workspace_dir() {
                    let reply = self.set_workspace_root(Some(&ws));
                    if let Some(chrome) = self.chrome.as_mut() {
                        let fired = chrome.push_host(&reply);
                        println!("shot-app: open_workspace -> {reply} fired={fired}");
                    }
                }
                self.request_redraw();
            }
            9 => {
                if let Some(err) = self.shot_workspace_tree_defect() {
                    println!("shot-app: workspace_tree FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() { shot.failures.push("workspace-tree".to_string()); }
                } else {
                    let rows = self.chrome.as_ref().map(|c| c.tree().node_ids_with_class("ws-node").len()).unwrap_or(0);
                    println!("shot-app: workspace_tree PASS ws-node rows={rows}");
                }
                self.request_redraw();
            }
            10 => {
                if let Some(chrome) = self.chrome.as_mut() {
                    let r = chrome.call_str_ret_arg("probeStore", "newTab");
                    println!("shot-app: probeStore(newTab) -> {r}");
                }
                self.request_redraw();
            }
            11 => {
                let _ = self.settings_put(&json!({"theme": "light"}));
                if let Some(chrome) = self.chrome.as_mut() {
                    let r = chrome.call_str_ret_arg("probeStore", r#"{"op":"setTheme","theme":"light"}"#);
                    println!("shot-app: theme store-sync -> {r}");
                }
                println!("shot-app: theme -> light (kind={:?})", self.theme_kind());
                self.request_redraw();
            }
            12 => {
                let _ = self.settings_put(&json!({"theme": "green"}));
                if let Some(chrome) = self.chrome.as_mut() {
                    let r = chrome.call_str_ret_arg("probeStore", r#"{"op":"setTheme","theme":"green"}"#);
                    println!("shot-app: theme store-sync -> {r}");
                }
                println!("shot-app: theme -> green (kind={:?})", self.theme_kind());
                self.request_redraw();
            }
            13 => {
                let _ = self.settings_put(&json!({"theme": "dark"}));
                if let Some(chrome) = self.chrome.as_mut() {
                    let r = chrome.call_str_ret_arg("probeStore", r#"{"op":"setTheme","theme":"dark"}"#);
                    println!("shot-app: theme store-sync -> {r}");
                }
                println!("shot-app: theme -> dark (kind={:?})", self.theme_kind());
                self.request_redraw();
            }
            14 => {
                if let Some(t) = self.tabs.get_mut(self.active) {
                    t.surface.set_caret(Pos { line: 1, col: 1 });
                    t.surface.insert_at_caret("L1\nL2");
                }
                let _ = self.settings_put(&json!({"fontSize": 20}));
                println!("shot-app: fontSize=20 -> fs={} lh={} dpi={}",
                    self.scale.font_size(), self.scale.line_h(), self.scale.dpi);
                self.request_redraw();
            }
            15 => {
                if let Some(chrome) = self.chrome.as_mut() {
                    let r = chrome.call_str_ret_arg("probeUi", r#"["openSettings"]"#);
                    println!("shot-app: reopen_settings -> {r}");
                }
                self.request_redraw();
            }
            16 => {
                let found = self.chrome.as_ref().and_then(|chrome| {
                    let layout = self.chrome_layout.as_ref()?;
                    chrome.tree().node_ids_with_class("n-base-selection").into_iter()
                        .find_map(|id| layout.rects.get(&id).copied().map(|r| (id, r)))
                });
                match found {
                    Some((id, _r)) => {
                        if let Some(chrome) = self.chrome.as_mut() {
                            let n = chrome.tap_press(id, 0.0, 0.0).unwrap_or(0);
                            println!("shot-app: picker_open tap selection={id} ops={n}");
                        }
                        // 选项行要等 ResizeObserver 收敛后，在下一帧点击。
                        self.shot_relayout_chrome();
                    }
                    None => {
                        let scan = self.chrome.as_ref().map(|c| {
                            let t = c.tree();
                            (t.node_ids_with_class("n-base-selection").len(), t.nodes.iter().flatten().count(),
                                self.chrome_layout.as_ref().map(|l| l.rects.len()))
                        });
                        println!("shot-app: picker_open FAIL（设置面板里没有带 rect 的 .n-base-selection）scan={scan:?}");
                        if let Some(shot) = self.shot.as_mut() { shot.failures.push("picker-no-select".to_string()); }
                    }
                }
                self.request_redraw();
            }
            17 => {
                let picked = self.chrome.as_ref().and_then(|chrome| {
                    let t = chrome.tree();
                    let cur_sel = t.node_ids_with_class("n-base-select-option--selected").first().copied()
                        .map(|sid| option_label(&subtree_text(&t, sid)));
                    t.node_ids_with_class("n-base-select-option").into_iter()
                        .find(|&row| {
                            let label = option_label(&subtree_text(&t, row));
                            cur_sel.as_ref().map(|cur| cur != &label).unwrap_or(true)
                        }).map(|row| (row, option_label(&subtree_text(&t, row))))
                });
                match picked {
                    Some((row_id, label)) => {
                        if let Some(shot) = self.shot.as_mut() { shot.pick_expect = Some(label.clone()); }
                        if let Some(chrome) = self.chrome.as_mut() {
                            let n = chrome.tap_press(row_id, 0.0, 0.0).unwrap_or(0);
                            println!("shot-app: picker_tap row={row_id} label='{label}' ops={n}");
                        }
                        self.drain_acts();
                        self.shot_relayout_chrome();
                    }
                    None => {
                        println!("shot-app: picker_tap FAIL（菜单里没有可选行）");
                        if let Some(shot) = self.shot.as_mut() { shot.failures.push("picker-row".to_string()); }
                    }
                }
                self.request_redraw();
            }
            24 => {
                let _ = self.pump_bridge();
                self.shot_point(1080.0, 700.0);
                if !self.shot_has_dropdown("新建") {
                    self.tap_menu_title(0);
                    self.shot_relayout_chrome();
                }
                if let Some((_, row)) = self.shot_find_menu_has_sub("最近的工作区") {
                    self.shot_point(row.0, row.1);
                    self.shot_advance_timers(320);
                } else {
                    println!("shot-app: menu_sub setup FAIL（文件菜单未展开或缺「最近的工作区」行）");
                }
                self.request_redraw();
            }
            25 => {
                self.shot_point(1080.0, 700.0);
                self.close_overlay();
                if let Some(chrome) = self.chrome.as_mut() {
                    let r = chrome.call_str_ret_arg("probeUi", r#"["openSearchFiles"]"#);
                    println!("shot-app: open_sif -> {r}");
                }
                self.request_redraw();
            }
            26 => {
                if self.form.is_some() && self.form_insert("tools") { self.commit_form_text(); }
                let text = self.form.as_ref().map(|f| f.input.text().to_string()).unwrap_or_default();
                println!("shot-app: sif_type -> '{text}'");
                self.request_redraw();
            }
            27 => {
                if !self.tap_sif_class("sif-replace-toggle") { println!("shot-app: sif_tap FAIL（替换图标未命中）"); }
                if !self.tap_sif_class("sif-scope-chip") { println!("shot-app: sif_tap FAIL（范围 chip 未命中）"); }
                self.request_redraw();
            }
            28 => {
                if let Some(chrome) = self.chrome.as_mut() {
                    let r = chrome.call_str_ret_arg("probeUi", r#"["searchFilesVisible",false]"#);
                    println!("shot-app: close_sif -> {r}");
                }
                self.request_redraw();
            }
            29 => {
                if let Some(chrome) = self.chrome.as_mut() {
                    let r = chrome.call_str_ret_arg("probeUi", r#"["openSettings"]"#);
                    println!("shot-app: open_settings_scroll -> {r}");
                }
                self.request_redraw();
            }
            30 => {
                let body = self.chrome_layout.as_ref().and_then(|l| {
                    self.chrome.as_ref().and_then(|c| c.tree().find_by_class("modal-body"))
                        .and_then(|id| l.rects.get(&id).copied().map(|r| (id, r)))
                });
                match body {
                    Some((body_id, r)) => {
                        self.shot_point(r.x + r.w * 0.5, r.y + r.h * 0.5);
                        let max = self.chrome_scroll_ranges.get(&body_id).map(|r| (r.content_h - r.client_h).max(0.0)).unwrap_or(0.0);
                        let mut consumed = false;
                        let mut ticks = 0;
                        for _ in 0..32 {
                            consumed = self.wheel_scroll(-60.0);
                            ticks += 1;
                            let off = self.chrome_scroll.get(&body_id).copied().unwrap_or(0.0);
                            if !consumed || off >= max - 0.5 { break; }
                        }
                        println!("shot-app: settings_wheel consumed={consumed} ticks={ticks} mouse={:?}", self.mouse);
                        if !consumed {
                            if let Some(shot) = self.shot.as_mut() { shot.failures.push("settings-wheel".to_string()); }
                        }
                    }
                    None => {
                        println!("shot-app: settings_wheel FAIL（缺 .modal-body rect）");
                        if let Some(shot) = self.shot.as_mut() { shot.failures.push("settings-wheel".to_string()); }
                    }
                }
                self.request_redraw();
            }
            31 => {
                if let Some(chrome) = self.chrome.as_mut() {
                    let r = chrome.call_str_ret_arg("probeUi", r#"["settingsOpen",false]"#);
                    println!("shot-app: settings_close_for_meeting -> {r}");
                }
                self.request_redraw();
            }
            32 => {
                if let Some(chrome) = self.chrome.as_mut() {
                    let r = chrome.call_str_ret_arg("probeMeeting", "open");
                    println!("shot-app: meeting_open -> {r}");
                }
                self.request_redraw();
            }
            33 => {
                if let Some(chrome) = self.chrome.as_mut() {
                    let r = chrome.call_str_ret_arg("probeMeeting", "create");
                    println!("shot-app: meeting_create -> {r}");
                }
                self.request_redraw();
            }
            34 => {
                let hit = self.chrome.as_ref().and_then(|c| c.tree().find_by_class("mcd-title-input"));
                let rect = hit.and_then(|id| {
                    self.chrome_layout.as_ref().and_then(|l| l.rects.get(&id).copied())
                });
                match (hit, rect) {
                    (Some(_), Some(r)) => {
                        self.shot_point(r.x + r.w * 0.5, r.y + r.h * 0.5);
                        self.on_mouse(ElementState::Pressed);
                        self.on_mouse(ElementState::Released);
                        let focused = self.form.is_some();
                        if focused && self.form_insert(SHOT_MEETING_TITLE) { self.commit_form_text(); }
                        let now = self.form.as_ref().map(|f| f.input.text().to_string()).unwrap_or_default();
                        println!("shot-app: meeting_type focused={focused} text='{now}'");
                        if !focused {
                            println!("shot-app: meeting_type FAIL（点击未激活 FormState，输入框不可输入）");
                            if let Some(shot) = self.shot.as_mut() { shot.failures.push("meeting-focus".to_string()); }
                        }
                    }
                    _ => {
                        println!("shot-app: meeting_type FAIL（缺 .mcd-title-input 或其 rect）");
                        if let Some(shot) = self.shot.as_mut() { shot.failures.push("meeting-focus".to_string()); }
                    }
                }
                self.request_redraw();
            }
            35 => {
                if let Some(chrome) = self.chrome.as_mut() {
                    let r = chrome.call_str_ret_arg("probeMeeting", "workbench");
                    println!("shot-app: meeting_workbench -> {r}");
                }
                self.request_redraw();
            }
            36 => {
                if let Some(chrome) = self.chrome.as_mut() {
                    let _ = chrome.call_str_ret_arg("probeMeeting", "list");
                    let _ = chrome.call_str_ret_arg("probeUi", r#"["closeMeetingMode"]"#);
                }
                if let Some(t) = self.tabs.get_mut(self.active) {
                    t.surface.replace_all(SHOT_CASE_TEXT);
                    t.surface.select(Pos { line: 1, col: 1 }, Pos { line: 1, col: SHOT_CASE_TEXT.chars().count() + 1 });
                }
                if let Some(chrome) = self.chrome.as_mut() {
                    let r = chrome.call_str_ret_arg("probeEditorAction", "editor.action.transformToUppercase");
                    println!("shot-app: case_action -> {r}");
                }
                self.request_redraw();
            }
            37 => {
                self.shot_point(1080.0, 700.0);
                if !self.shot_has_dropdown("预览") {
                    self.tap_menu_title(2);
                    self.shot_relayout_chrome();
                }
                match self.shot_find_menu_has_sub("主题") {
                    Some((row_id, row)) => {
                        self.shot_point(row.0, row.1);
                        self.shot_advance_timers(320);
                        match self.shot_menu_submenu_rect(row_id) {
                            Some((_, sub)) => { self.shot_point(sub.0 + sub.2 * 0.5, sub.1 + 18.0); }
                            None => println!("shot-app: theme_sub setup FAIL（悬停后子菜单仍无 rect）"),
                        }
                    }
                    None => println!("shot-app: theme_sub setup FAIL（视图菜单未展开或缺「主题」行）"),
                }
                self.request_redraw();
            }
            38 => {
                let target = self.shot_submenu_item_center("浅色");
                match target {
                    Some((id, (cx, cy))) => {
                        self.shot_point(cx, cy);
                        self.on_mouse(ElementState::Pressed);
                        self.on_mouse(ElementState::Released);
                        let theme = self.chrome.as_mut().map(|c| c.call_str_ret_arg("probeStore", "theme")).unwrap_or_default();
                        println!("shot-app: theme_click node={id} store_theme={theme}");
                        if theme != "light" {
                            println!("shot-app: theme_click FAIL（点击未触发 setTheme，store={theme}）");
                            if let Some(shot) = self.shot.as_mut() { shot.failures.push("theme-click".to_string()); }
                        }
                    }
                    None => {
                        println!("shot-app: theme_click FAIL（子菜单里没有可点的「浅色」行）");
                        if let Some(shot) = self.shot.as_mut() { shot.failures.push("theme-click".to_string()); }
                    }
                }
                self.request_redraw();
            }
            39 | 40 => {
                let up = next == 39;
                let item_text = if up { "字号增大" } else { "字号减小" };
                let before = self.chrome.as_mut().map(|c| c.call_str_ret_arg("probeStore", "settings")).unwrap_or_default();
                let before = serde_json::from_str::<serde_json::Value>(&before).ok()
                    .and_then(|s| s.get("fontSize").and_then(|v| v.as_f64()));
                if let Some(shot) = self.shot.as_mut() { shot.font_before = before; }
                println!("shot-app: fontsize_click item={item_text} before={before:?}");
                let Some(before) = before else {
                    println!("shot-app: fontsize_click FAIL（probeStore 读不到 fontSize）");
                    if let Some(shot) = self.shot.as_mut() { shot.failures.push("fontsize-click".to_string()); }
                    self.request_redraw();
                    return;
                };
                self.shot_point(1080.0, 700.0);
                if !self.shot_has_dropdown("预览") {
                    self.tap_menu_title(2);
                    self.shot_relayout_chrome();
                }
                let target = self.shot_menu_item_center(item_text);
                match target {
                    Some((id, (cx, cy))) => {
                        self.shot_point(cx, cy);
                        self.on_mouse(ElementState::Pressed);
                        self.on_mouse(ElementState::Released);
                        let raw = self.chrome.as_mut().map(|c| c.call_str_ret_arg("probeStore", "settings")).unwrap_or_default();
                        let now = serde_json::from_str::<serde_json::Value>(&raw).ok()
                            .and_then(|s| s.get("fontSize").and_then(|v| v.as_f64()));
                        let want = if up { before + 1.0 } else { before - 1.0 };
                        println!("shot-app: fontsize_click node={id} store={} want={want}", now.map(|v| v.to_string()).unwrap_or_default());
                        if now != Some(want) {
                            println!("shot-app: fontsize_click FAIL（点击未触发 bumpFontSize，store={now:?} 期望 {want}）");
                            if let Some(shot) = self.shot.as_mut() { shot.failures.push("fontsize-click".to_string()); }
                        }
                    }
                    None => {
                        println!("shot-app: fontsize_click FAIL（视图下拉里没有可点的「{item_text}」行）");
                        if let Some(shot) = self.shot.as_mut() { shot.failures.push("fontsize-click".to_string()); }
                    }
                }
                self.request_redraw();
            }
            41 => {
                let Some(rect) = self.editor_rect() else {
                    println!("shot-app: drag_select FAIL（无编辑区矩形）");
                    if let Some(shot) = self.shot.as_mut() { shot.failures.push("drag-select".to_string()); }
                    self.request_redraw();
                    return;
                };
                let [ex, ey, _, _] = rect;
                let pad = self.scale.pad();
                let lh = self.scale.line_h();
                if let Some(t) = self.tabs.get_mut(self.active) {
                    t.surface.replace_all(SHOT_CASE_TEXT);
                    t.surface.set_caret(Pos { line: 1, col: 1 });
                }
                let text_x = {
                    let nlines = self.tabs.get(self.active).map(|t| t.surface.line_count()).unwrap_or(1);
                    let family = self.active_font_family();
                    let f = self.font.as_mut().expect("font ready");
                    let gw = crate::view::gutter_width_family(f, nlines + 1, self.scale.font_size(), pad, &family);
                    ex + gw + pad
                };
                let y = ey + pad + lh * 0.5;
                let x0 = text_x + 2.0;
                self.shot_point(x0, y);
                self.on_mouse(ElementState::Pressed);
                for dx in [22.0f32, 44.0, 66.0] {
                    self.mouse = [x0 + dx, y];
                    let _ = self.drag_selection_tick();
                }
                self.on_mouse(ElementState::Released);
                let sel = self.tabs.get(self.active).and_then(|t| t.surface.selection());
                let sel_text = self.tabs.get(self.active).map(|t| t.surface.selection_text()).unwrap_or_default();
                let start_ok = sel.is_some_and(|(s, _)| s.line == 1 && s.col <= 2);
                let len = sel_text.chars().count();
                println!("shot-app: drag_select sel={sel:?} text={sel_text:?} len={len} start_ok={start_ok}");
                if !start_ok || len < 5 {
                    println!("shot-app: drag_select FAIL（锚点塌缩或选区过短：start_ok={start_ok} len={len}）");
                    if let Some(shot) = self.shot.as_mut() { shot.failures.push("drag-select".to_string()); }
                }
                self.request_redraw();
            }
            42 => {
                self.shot_point(1080.0, 700.0);
                if !self.shot_has_dropdown("预览") {
                    self.tap_menu_title(2);
                    self.shot_relayout_chrome();
                }
                let row = self.shot_find_menu_has_sub("主题");
                let Some((_, (rx, ry))) = row else {
                    println!("shot-app: gap_cross FAIL（视图下拉或缺「主题」行）");
                    if let Some(shot) = self.shot.as_mut() { shot.failures.push("menu-gap-cross".to_string()); }
                    self.request_redraw();
                    return;
                };
                self.shot_point(rx, ry);
                self.shot_advance_timers(320);
                let (_, (tx, ty)) = match self.shot_submenu_item_center("浅色") {
                    Some(d) => d,
                    None => {
                        println!("shot-app: gap_cross FAIL（悬停「主题」后子菜单仍无「浅色」项 rect）");
                        if let Some(shot) = self.shot.as_mut() { shot.failures.push("menu-gap-cross".to_string()); }
                        self.request_redraw();
                        return;
                    }
                };
                let dist = (tx - rx).abs().max((ty - ry).abs());
                let steps = ((dist / 4.0).ceil() as usize).max(1);
                let mut broken_at: Option<usize> = None;
                for i in 1..=steps {
                    let t = i as f32 / steps as f32;
                    let (px, py) = (rx + (tx - rx) * t, ry + (ty - ry) * t);
                    self.mouse = [px, py];
                    self.mouse_inside = true;
                    self.refresh_hover();
                    self.shot_relayout_chrome();
                    if !self.shot_has_dropdown("预览") {
                        let hit_desc = self.hover.map_or("None".to_string(), |id| {
                            self.chrome_hit_tree.as_ref().and_then(|tr| tr.get(id)).map(|n| {
                                format!("#{} <{} class={:?}>", id, n.tag, n.prop("class").unwrap_or(""))
                            }).unwrap_or_else(|| format!("#{id} (无节点)"))
                        });
                        println!("shot-app: gap_cross FAIL（第 {i}/{steps} 步 ({px:.0},{py:.0}) hover={hit_desc}——hover 链在中间点离开 nav）");
                        if let Some(shot) = self.shot.as_mut() { shot.failures.push("menu-gap-cross".to_string()); }
                        broken_at = Some(i);
                        break;
                    }
                }
                if broken_at.is_none() { println!("shot-app: gap_cross PASS（{steps} 步全程下拉未收）"); }
                self.request_redraw();
            }
            43 => {
                self.shot_point(1080.0, 700.0);
                if let Some(chrome) = self.chrome.as_mut() {
                    let r = chrome.call_str_ret_arg("probeUi", r#"["openSettings"]"#);
                    println!("shot-app: toggle_open -> {r}");
                }
                self.shot_relayout_chrome();
                let toggle = self.chrome_hit_tree.as_ref().and_then(|t| t.find_by_class("n-switch"));
                let Some(id) = toggle else {
                    println!("shot-app: toggle_click FAIL（设置面板里没有 .n-switch 节点）");
                    if let Some(shot) = self.shot.as_mut() { shot.failures.push("toggle-click".to_string()); }
                    self.request_redraw();
                    return;
                };
                let class_before = self.chrome_hit_tree.as_ref().and_then(|t| t.get(id))
                    .and_then(|n| n.prop("class")).unwrap_or_default().to_string();
                let Some(rect) = self.chrome_layout.as_ref().and_then(|l| l.rects.get(&id)).copied() else {
                    println!("shot-app: toggle_click FAIL（.n-switch 无布局 rect）");
                    if let Some(shot) = self.shot.as_mut() { shot.failures.push("toggle-click".to_string()); }
                    self.request_redraw();
                    return;
                };
                self.shot_point(rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
                self.on_mouse(ElementState::Pressed);
                self.on_mouse(ElementState::Released);
                self.shot_relayout_chrome();
                let class_after = self.chrome_hit_tree.as_ref().and_then(|t| t.get(id))
                    .and_then(|n| n.prop("class")).unwrap_or_default().to_string();
                let on = |c: &str| c.split_whitespace().any(|s| s == "n-switch--active");
                println!("shot-app: toggle_click node={id} before={class_before:?} after={class_after:?}");
                if on(&class_before) == on(&class_after) {
                    println!("shot-app: toggle_click FAIL（点击后 n-switch--active 未翻转）");
                    if let Some(shot) = self.shot.as_mut() { shot.failures.push("toggle-click".to_string()); }
                }
                self.request_redraw();
            }
            44 => {
                if let Some(chrome) = self.chrome.as_mut() {
                    let _ = chrome.call_str_ret_arg("probeUi", r#"["settingsOpen",false]"#);
                    let r = chrome.call_str_ret_arg("probeMeeting", "open");
                    println!("shot-app: meeting_settings_open -> {r}");
                }
                self.shot_relayout_chrome();
                let target = self.shot_button_center_by_text("会议设置").map(|(_, (cx, cy))| (cx, cy));
                match target {
                    Some((cx, cy)) => {
                        self.shot_point(cx, cy);
                        self.on_mouse(ElementState::Pressed);
                        self.on_mouse(ElementState::Released);
                        self.shot_relayout_chrome();
                        let mounted = self.chrome_hit_tree.as_ref().is_some_and(|t| t.find_by_class("ms-dialog").is_some());
                        println!("shot-app: meeting_settings_click mounted={mounted}");
                        if !mounted {
                            if let Some(shot) = self.shot.as_mut() { shot.failures.push("meeting-settings-open".to_string()); }
                        }
                    }
                    None => {
                        println!("shot-app: meeting_settings_click FAIL（找不到 label 含「会议设置」的 .n-button 或有 rect 的那颗）");
                        if let Some(shot) = self.shot.as_mut() { shot.failures.push("meeting-settings-open".to_string()); }
                    }
                }
                self.request_redraw();
            }
            45 => {
                let panel = self.chrome_layout.as_ref().and_then(|l| {
                    self.chrome.as_ref().and_then(|c| c.tree().find_by_class("ms-panel"))
                        .and_then(|id| l.rects.get(&id).copied().map(|r| (id, r)))
                });
                match panel {
                    Some((id, r)) => {
                        self.shot_point(r.x + r.w * 0.5, r.y + r.h * 0.5);
                        let max = self.chrome_scroll_ranges.get(&id).map(|r| (r.content_h - r.client_h).max(0.0)).unwrap_or(0.0);
                        let mut consumed = false;
                        let mut ticks = 0;
                        for _ in 0..40 {
                            consumed = self.wheel_scroll(-60.0);
                            ticks += 1;
                            let off = self.chrome_scroll.get(&id).copied().unwrap_or(0.0);
                            if !consumed || off >= max - 0.5 { break; }
                        }
                        println!("shot-app: meeting_settings_wheel consumed={consumed} ticks={ticks} max={max:.0} mouse={:?}", self.mouse);
                        if !consumed {
                            if let Some(shot) = self.shot.as_mut() { shot.failures.push("meeting-settings-wheel".to_string()); }
                        }
                    }
                    None => {
                        println!("shot-app: meeting_settings_wheel FAIL（缺 .ms-panel rect）");
                        if let Some(shot) = self.shot.as_mut() { shot.failures.push("meeting-settings-wheel".to_string()); }
                    }
                }
                self.request_redraw();
            }
            46 => {
                let cancel = self.shot_button_center_by_text("取消").map(|(_, (cx, cy))| (cx, cy));
                match cancel {
                    Some((cx, cy)) => {
                        self.shot_point(cx, cy);
                        self.on_mouse(ElementState::Pressed);
                        self.on_mouse(ElementState::Released);
                        self.shot_relayout_chrome();
                        let closed = self.chrome_hit_tree.as_ref().is_none_or(|t| t.find_by_class("ms-dialog").is_none());
                        println!("shot-app: meeting_menu_close_dialog closed={closed}");
                    }
                    None => println!("shot-app: meeting_menu_close_dialog FAIL（缺「取消」按钮）"),
                }
                let meeting_on = self.chrome_hit_tree.as_ref().is_some_and(|t| t.find_by_class("meeting-mode").is_some());
                if !meeting_on {
                    println!("shot-app: meeting_menu FAIL（关闭弹窗后会议层也没了，场景不成立）");
                    if let Some(shot) = self.shot.as_mut() { shot.failures.push("meeting-menu-scene".to_string()); }
                }
                let tapped = self.tap_menu_title(0);
                println!("shot-app: meeting_menu_tap tapped={tapped} meeting_on={meeting_on}");
                if !tapped {
                    if let Some(shot) = self.shot.as_mut() { shot.failures.push("meeting-menu-tap".to_string()); }
                }
                self.request_redraw();
            }
            47 => {
                if let Some(chrome) = self.chrome.as_mut() {
                    let _ = chrome.call_str_ret_arg("probeUi", r#"["settingsOpen",false]"#);
                    let r = chrome.call_str_ret_arg("probeMeeting", "closeCreate");
                    println!("shot-app: meeting_close -> {r}");
                }
                if STARTUP_OPENED.load(std::sync::atomic::Ordering::SeqCst) {
                    let raw = self.chrome.as_mut().map(|c| c.call_str_ret_arg("probeStore", "paths")).unwrap_or_default();
                    let paths: Vec<String> = serde_json::from_str::<Vec<serde_json::Value>>(&raw).unwrap_or_default()
                        .into_iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect();
                    let host: Vec<String> = self.tabs.iter().filter_map(|t| t.path.as_ref())
                        .map(|p| p.to_string_lossy().into_owned()).collect();
                    let hit = host.iter().any(|h| paths.iter().any(|p| p == h));
                    println!("shot-app: startup_tab 前端 paths={paths:?} 宿主文件标签={host:?}");
                    if !hit {
                        println!("shot-app: startup_tab FAIL（打开的文件未出现在前端 store＝fileOpened 未达）");
                        if let Some(shot) = self.shot.as_mut() { shot.failures.push("startup-tab".to_string()); }
                    }
                }
                // 必须证明行为同一性，而不只是两份内容恰好相等。
                if STARTUP_OPENED.load(std::sync::atomic::Ordering::SeqCst) {
                    let host_path = self.tabs.get(self.active).and_then(|t| t.path.as_ref())
                        .map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
                    let before = self.tabs[self.active].surface.text();
                    const PROBE: &str = "ZZROPEPROBE";
                    if let Some(t) = self.tabs.get_mut(self.active) {
                        t.surface.set_caret(Pos { line: 1, col: 1 });
                        t.surface.insert_at_caret(PROBE);
                    }
                    let payload = serde_json::json!({ "path": host_path }).to_string();
                    let front = self.chrome.as_mut().map(|c| c.call_str_ret_arg("probeTextOfPath", &payload)).unwrap_or_default();
                    let seen = front.starts_with(PROBE);
                    self.tabs[self.active].surface.undo();
                    let restored = self.tabs[self.active].surface.text() == before;
                    println!("shot-app: single_rope 宿主写入前端可见={seen} 已还原={restored} (宿主{}字符 前端{}字符)",
                        before.chars().count(), front.chars().count());
                    if !seen || !restored {
                        println!("shot-app: single_rope FAIL（宿主写入前端看不见＝两份 rope；或还原失败）");
                        if let Some(shot) = self.shot.as_mut() { shot.failures.push("single-rope".to_string()); }
                    }
                }
                maybe_diag_rope(self);
                maybe_diag_store(self);
                let fails = self.shot.as_ref().map(|s| s.failures.len()).unwrap_or(0);
                let diag = self.chrome.as_ref().map(|c| c.diag()).unwrap_or_default();
                let odiag = match &self.overlay { Some(Overlay::Dialog { app, .. }) => app.diag(), _ => String::new() };
                println!("shot-app: done fails={fails} plan={} chrome_diag={diag} overlay_diag={odiag} {}", APP_FULL_FRAMES.join(","),
                    if fails == 0 { "PASS(app-full 帧表全绿)" } else { "FAIL" });
                el.exit();
            }
            _ => {}
        }
    }
}

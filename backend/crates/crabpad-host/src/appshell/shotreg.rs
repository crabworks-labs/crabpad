//! 整壳截图回归：帧采样与终态判定；运行期状态仍由同一个 AppShell 持有。
use super::*;

mod driver;
mod forms;
mod meeting;
mod menus;
mod panels;
mod pixels;

#[cfg(test)]
pub(super) use pixels::shadow_ramp_stats;

pub(super) const SHOT_MEETING_TITLE: &str = "季度评审会";
pub(super) const SHOT_CASE_TEXT: &str = "hello World";

pub(super) struct ShotState {
    pub(super) dir: String,
    pub(super) step: usize,
    pub(super) failures: Vec<String>,
    pub(super) pick_expect: Option<String>,
    pub(super) font_before: Option<f64>,
}

impl AppShell {
    pub(super) fn shot_step(&mut self, el: &ActiveEventLoop) {
        let (step, dir) = match self.shot.as_ref() {
            Some(s) => (s.step, s.dir.clone()),
            None => return,
        };
        let (rw, rh, data) = self.renderer.as_mut().map(|r| {
            r.ensure_offscreen();
            let view = r.offscreen_view().clone();
            r.draw(&view);
            r.read_offscreen()
        }).unwrap_or((0, 0, Vec::new()));
        let name = match step {
            0 => "base",
            1 => "menu",
            2 => "dialog",
            3 => "dialog-hold",
            4 => "settings",
            5 => "settings-hold",
            6 => "find-frame",
            7 => "find",
            8 => "workspace-frame",
            9 => "workspace",
            10 => "tabs",
            11 => "theme-light",
            12 => "theme-green",
            13 => "theme-dark",
            14 => "fontsize-20",
            15 => "pick-frame",
            16 => "pick",
            17 => "pick-applied",
            18 => "menu-real-0",
            19 => "menu-real-1",
            20 => "menu-real-2",
            21 => "menu-real-3",
            22 => "menu-real-4",
            23 => "menu-real-5",
            24 => "menu-sub",
            25 => "sif-open",
            26 => "sif-typed",
            27 => "sif-replace",
            28 => "sif-closed",
            29 => "settings-open",
            30 => "settings-scrolled",
            31 => "meeting-entry",
            32 => "meeting-home",
            33 => "meeting-create",
            34 => "meeting-typed",
            35 => "meeting-workbench",
            36 => "case-upper",
            37 => "menu-theme-open",
            38 => "theme-light-applied",
            39 => "fontsize-up",
            40 => "fontsize-down",
            41 => "drag-select",
            42 => "menu-gap-cross",
            43 => "toggle-click",
            44 => "meeting-settings",
            45 => "meeting-settings-scrolled",
            46 => "meeting-menu",
            _ => "done",
        }.to_string();
        let path = format!("{}/app-{name}.png", dir.trim_end_matches('/'));
        crate::shot::write(&path, rw, rh, &data);
        let mut ok = self.shot_assert(&name, rw, rh, &data);
        if step == 0 {
            if let Some(err) = self.shot_window_icons_defect(&data, rw) {
                println!("shot-app: window_icons FAIL {err}");
                if let Some(shot) = self.shot.as_mut() {
                    shot.failures.push("window-icons".to_string());
                }
                ok = false;
            } else {
                println!("shot-app: window_icons PASS（三钮墨迹居中 ±2px）");
            }
            #[cfg(target_os = "windows")]
            {
                let scale = self.window.as_ref().map(|w| w.scale_factor()).unwrap_or(1.0);
                let (big, small) = crate::appicon::attached();
                let (need_big, need_small) = ((32.0 * scale).ceil() as u32, (16.0 * scale).ceil() as u32);
                println!("shot-app: taskbar_icon dpi={scale:.2} attached={big}/{small}px need>={need_big}/{need_small}px");
                let err = if (big, small) == (0, 0) {
                    Some("appicon::attach 未执行（任务栏退回 Shell 缓存档）".to_string())
                } else if big < need_big || small < need_small {
                    Some(format!("档位低于 DPI 槽位：big {big}<{need_big} 或 small {small}<{need_small}"))
                } else {
                    None
                };
                if let Some(err) = err {
                    println!("shot-app: taskbar_icon FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() {
                        shot.failures.push("taskbar-icon".to_string());
                    }
                    ok = false;
                } else {
                    println!("shot-app: taskbar_icon PASS（随 dpi 取档，Shell 只做缩小）");
                }
            }
        }
        if step == 10 {
            if let Some(chrome) = self.chrome.as_ref() {
                let t = chrome.tree();
                let bar = !t.node_ids_with_class("tabbar-row").is_empty();
                let tab_ids = t.node_ids_with_class("tab");
                let named = tab_ids.iter().any(|id| t.node_text(*id).contains("未命名"))
                    || t.find_by_text("未命名").is_some();
                println!("shot-app: tabs bar={bar} n_tab={} named={named}", tab_ids.len());
                let press_ok = match self.chrome_layout.as_ref() {
                    Some(l) => {
                        let editor_hit = editor_rect_from(t, l, rw, rh).and_then(|ed| {
                            l.hit_test(t, ed[0] + ed[2] / 2.0, ed[1] + ed[3] / 2.0)
                        });
                        let miss_editor = editor_rect_from(t, l, rw, rh).is_some() && editor_hit.is_none();
                        if let Some(id) = editor_hit {
                            println!("shot-app: press editor_hit={id} tag={} class={} events={:#x}",
                                t.get(id).map(|n| n.tag.as_str()).unwrap_or("missing"),
                                t.get(id).and_then(|n| n.prop("class")).unwrap_or(""),
                                t.get(id).map(|n| n.on).unwrap_or(0));
                        }
                        let title_press = t.find_by_class("menu-title")
                            .and_then(|id| l.rects.get(&id).copied())
                            .and_then(|r| l.hit_test(t, r.x + r.w / 2.0, r.y + r.h / 2.0))
                            .is_some_and(|id| t.press_event(id) == Some("mousedown"));
                        println!("shot-app: press miss_editor={miss_editor} title_mousedown={title_press}");
                        miss_editor && title_press
                    }
                    None => false,
                };
                ok = ok && bar && !tab_ids.is_empty() && named && press_ok;
            } else {
                ok = false;
            }
        }
        if step == 4 {
            if let Some(err) = self.shot_settings_geometry_defect() {
                println!("shot-app: settings_geometry FAIL {err}");
                if let Some(shot) = self.shot.as_mut() {
                    shot.failures.push("settings-geometry".to_string());
                }
                ok = false;
            } else {
                println!("shot-app: settings_geometry PASS");
            }
        }
        if step == 7 {
            if let Some(err) = self.shot_find_geometry_defect() {
                println!("shot-app: find_geometry FAIL {err}");
                if let Some(shot) = self.shot.as_mut() {
                    shot.failures.push("find-geometry".to_string());
                }
                ok = false;
            } else {
                println!("shot-app: find_geometry PASS");
            }
        }
        if step == 16 {
            let (popup, rows) = match self.chrome.as_ref() {
                Some(c) => {
                    let t = c.tree();
                    (!t.node_ids_with_class("n-base-select-menu").is_empty(),
                        t.node_ids_with_class("n-base-select-option").len())
                }
                None => (false, 0),
            };
            if !popup || rows < 2 {
                println!("shot-app: picker_open FAIL popup={popup} rows={rows}");
                if let Some(shot) = self.shot.as_mut() {
                    shot.failures.push("picker-open".to_string());
                }
                ok = false;
            } else {
                println!("shot-app: picker_open PASS rows={rows}");
            }
        }
        if step == 17 {
            let expect = self.shot.as_ref().and_then(|s| s.pick_expect.clone());
            let (now, open) = match self.chrome.as_ref() {
                Some(c) => {
                    let t = c.tree();
                    let now = t.find_by_class("n-base-selection")
                        .map(|id| option_label(&subtree_text(&t, id))).unwrap_or_default();
                    // naive 用 v-show 收起：在树内但 display:none 的菜单不是展开态。
                    let open = match t.find_by_class("n-base-select-menu") {
                        None => false,
                        Some(id) => t.get(id).map(|n| {
                            n.style.display != Some(crate::vline::style::DisplayKind::None)
                        }).unwrap_or(true),
                    };
                    (now, open)
                }
                None => (String::new(), false),
            };
            println!("shot-app: pick_applied expect={expect:?} now='{now}' menu_open={open}");
            if expect.as_ref().map(|label| label != &now).unwrap_or(true) || open {
                if let Some(shot) = self.shot.as_mut() {
                    shot.failures.push("picker-apply".to_string());
                }
                ok = false;
            }
        }
        if step == 2 {
            if let Some(err) = self.shot_dialog_scale_defect() {
                println!("shot-app: dialog_scale FAIL {err}");
                if let Some(shot) = self.shot.as_mut() {
                    shot.failures.push("dialog-scale".to_string());
                }
                ok = false;
            } else {
                println!("shot-app: dialog_scale PASS");
            }
        }
        if (18..24).contains(&step) {
            let idx = step - 18;
            if let Some(err) = self.shot_menu_real_defect(idx) {
                println!("shot-app: menu_real FAIL idx={idx} {err}");
                if let Some(shot) = self.shot.as_mut() {
                    shot.failures.push(format!("menu-real-{idx}"));
                }
                ok = false;
            } else {
                println!("shot-app: menu_real PASS idx={idx}");
            }
            if idx == 0 {
                let rows = self.chrome.as_ref().and_then(|c| {
                    let layout = self.chrome_layout.as_ref()?;
                    let rects: Vec<crate::vline::AbsRect> = c.tree()
                        .node_ids_with_class("n-dropdown-option-body").iter()
                        .filter_map(|id| layout.rects.get(id).copied()).collect();
                    (rects.len() >= 2).then_some(rects)
                });
                let dpi = self.scale.dpi.max(0.25);
                let _ = dpi;
                let sample = |r: crate::vline::AbsRect| -> Option<[i32; 3]> {
                    let xi = ((r.x + r.w / 2.0) as usize).min((rw as usize) - 1);
                    let yi = ((r.y + r.h / 2.0) as usize).min((rh as usize) - 1);
                    let i = (yi * rw as usize + xi) * 4;
                    Some([data[i] as i32, data[i + 1] as i32, data[i + 2] as i32])
                };
                let px_ok = rows.as_ref().and_then(|rects| {
                    match (sample(rects[0]), sample(rects[1])) {
                        (Some(a), Some(b)) => Some([
                            (a[0] - b[0]).abs(), (a[1] - b[1]).abs(), (a[2] - b[2]).abs(),
                        ]),
                        _ => None,
                    }
                }).map(|d| d[0] >= 3 || d[1] >= 3 || d[2] >= 3);
                match px_ok {
                    Some(true) => println!("shot-app: menu_hover_pixel PASS idx=0（hovered 行与非 hover 行底色已分离）"),
                    other => {
                        println!("shot-app: menu_hover_pixel FAIL idx=0 rows={:?} diff={other:?}（悬停行底色没变）", rows.is_some());
                        if let Some(shot) = self.shot.as_mut() {
                            shot.failures.push("menu-hover-pixel".to_string());
                        }
                        ok = false;
                    }
                }
            }
            if step == 23 {
                if let Some(err) = self.shot_menu_hover_defect() {
                    println!("shot-app: menu_hover FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() {
                        shot.failures.push("menu-hover".to_string());
                    }
                    ok = false;
                } else {
                    println!("shot-app: menu_hover PASS（悬停切换 + 移出关闭）");
                }
            }
        }
        if step == 24 {
            let host = self.shot_find_menu_has_sub("最近的工作区");
            let submenu = host.as_ref().and_then(|(id, _)| self.shot_menu_submenu_rect(*id));
            let dd_right = self.shot_dropdown_right();
            let sub_x = submenu.as_ref().map(|(_, r)| r.0);
            let geom_ok = matches!((sub_x, dd_right), (Some(sx), Some(r)) if sx >= r - 24.0);
            let hover_ok = host.as_ref().is_some_and(|(id, _)| self.shot_hover_under(*id));
            let has_dd = self.shot_has_dropdown("新建");
            let sub_ok = host.is_some() && geom_ok && hover_ok && has_dd;
            println!("shot-app: menu_sub PASS={sub_ok}");
            if !sub_ok {
                println!("shot-app: menu_sub 归因 host={} submenu={} sub_x={sub_x:?} dd_right={dd_right:?} 贴边={geom_ok} 悬停归属={hover_ok} hover={:?} 父下拉含新建={has_dd}",
                    host.map(|(_, (cx, cy))| format!("行@{cx:.0},{cy:.0}")).unwrap_or_else(|| "缺「最近的工作区」行".to_string()),
                    submenu.map(|(_, (x, y, w, h))| format!("{x:.0},{y:.0} {w:.0}x{h:.0}")).unwrap_or_else(|| "无 rect/尺寸未展开".to_string()),
                    self.hover);
                if let Some(shot) = self.shot.as_mut() {
                    shot.failures.push("menu-sub".to_string());
                }
                ok = false;
            }
        }
        if step == 25 {
            match self.shot_sif_open_defect() {
                Some(err) => {
                    println!("shot-app: sif_open FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() { shot.failures.push("sif-open".to_string()); }
                    ok = false;
                }
                None => println!("shot-app: sif_open PASS（面板可见 + focus + caret）"),
            }
        }
        if step == 26 {
            match self.shot_sif_typed_defect() {
                Some(err) => {
                    println!("shot-app: sif_typed FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() { shot.failures.push("sif-typed".to_string()); }
                    ok = false;
                }
                None => println!("shot-app: sif_typed PASS（宿主/JS/paint 三端一致）"),
            }
        }
        if step == 27 {
            match self.shot_sif_replace_defect() {
                Some(err) => {
                    println!("shot-app: sif_replace FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() { shot.failures.push("sif-replace".to_string()); }
                    ok = false;
                }
                None => println!("shot-app: sif_replace PASS（替换行/范围编辑展开 + 焦点转入 + 图标 on 态）"),
            }
        }
        if step == 28 {
            match self.shot_sif_closed_defect() {
                Some(err) => {
                    println!("shot-app: sif_closed FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() { shot.failures.push("sif-closed".to_string()); }
                    ok = false;
                }
                None => println!("shot-app: sif_closed PASS（面板/焦点已回收）"),
            }
        }
        if step == 29 {
            match self.shot_settings_scroll_open_defect() {
                Some(err) => {
                    println!("shot-app: settings_scroll_open FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() { shot.failures.push("settings-scroll-open".to_string()); }
                    ok = false;
                }
                None => println!("shot-app: settings_scroll_open PASS（溢出且偏移为 0）"),
            }
        }
        if step == 30 {
            match self.shot_settings_scrolled_defect() {
                Some(err) => {
                    println!("shot-app: settings_scrolled FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() { shot.failures.push("settings-scrolled".to_string()); }
                    ok = false;
                }
                None => println!("shot-app: settings_scrolled PASS（滚到内容底且末组尾部可见）"),
            }
        }
        if step == 32 {
            match self.shot_meeting_home_defect() {
                Some(err) => {
                    println!("shot-app: meeting_home FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() { shot.failures.push("meeting-home".to_string()); }
                    ok = false;
                }
                None => println!("shot-app: meeting_home PASS（铺满编辑区 + 页头/搜索框有 rect + 子树无横向溢出）"),
            }
        }
        if step == 33 {
            match self.shot_meeting_create_defect() {
                Some(err) => {
                    println!("shot-app: meeting_create FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() { shot.failures.push("meeting-create".to_string()); }
                    ok = false;
                }
                None => println!("shot-app: meeting_create PASS（弹窗在窗内 + 顶部锚定 + 字段撑满内容宽 + 标题输入框可命中）"),
            }
        }
        if step == 34 {
            match self.shot_meeting_typed_defect() {
                Some(err) => {
                    println!("shot-app: meeting_typed FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() { shot.failures.push("meeting-typed".to_string()); }
                    ok = false;
                }
                None => println!("shot-app: meeting_typed PASS（FormState/JS input.value/store/paint 四端一致）"),
            }
        }
        if step == 36 {
            match self.shot_case_upper_defect() {
                Some(err) => {
                    println!("shot-app: case_upper FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() { shot.failures.push("case-upper".to_string()); }
                    ok = false;
                }
                None => println!("shot-app: case_upper PASS（菜单动作链 → 宿主选区转换 + 选区保留）"),
            }
        }
        if step == 35 {
            match self.shot_meeting_workbench_defect() {
                Some(err) => {
                    println!("shot-app: meeting_workbench FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() { shot.failures.push("meeting-workbench".to_string()); }
                    ok = false;
                }
                None => println!("shot-app: meeting_workbench PASS（页头/标题输入框/双栏并排 + 笔记录入框 + 无横向溢出）"),
            }
        }
        if step == 37 {
            match self.shot_theme_submenu_defect() {
                Some(err) => {
                    println!("shot-app: theme_submenu FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() { shot.failures.push("theme-submenu".to_string()); }
                    ok = false;
                }
                None => println!("shot-app: theme_submenu PASS（指针进入子菜单后 :hover 链不断 + 三项齐全）"),
            }
        }
        if step == 38 {
            match self.shot_theme_applied_defect(rw, &data) {
                Some(err) => {
                    println!("shot-app: theme_applied FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() { shot.failures.push("theme-applied".to_string()); }
                    ok = false;
                }
                None => println!("shot-app: theme_applied PASS（点击「浅色」→ 菜单收起 + 宿主/前端/像素三端换肤）"),
            }
        }
        if step == 44 {
            match self.shot_meeting_settings_defect() {
                Some(err) => {
                    println!("shot-app: meeting_settings FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() { shot.failures.push("meeting-settings".to_string()); }
                    ok = false;
                }
                None => println!("shot-app: meeting_settings PASS（弹窗在窗内 + footer 完整可见 + 面板可滚动）"),
            }
        }
        if step == 45 {
            match self.shot_meeting_settings_scrolled_defect() {
                Some(err) => {
                    println!("shot-app: meeting_settings_scrolled FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() { shot.failures.push("meeting-settings-scrolled".to_string()); }
                    ok = false;
                }
                None => println!("shot-app: meeting_settings_scrolled PASS（滚到内容底 + 末行进入可视区 + footer 仍在窗内）"),
            }
        }
        if step == 46 {
            match self.shot_meeting_menu_defect(&data) {
                Some(err) => {
                    println!("shot-app: meeting_menu FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() { shot.failures.push("meeting-menu".to_string()); }
                    ok = false;
                }
                None => println!("shot-app: meeting_menu PASS（会议模式下菜单画在会议层之上）"),
            }
        }
        if !ok {
            if let Some(shot) = self.shot.as_mut() { shot.failures.push(name.clone()); }
        }
        println!("shot-app: {name} saved={path} assert={}", if ok { "PASS" } else { "FAIL" });
        if step == 0 || step == 4 || step == 7 || step == 10 {
            if let (Some(chrome), Some(layout)) = (self.chrome.as_ref(), self.chrome_layout.as_ref()) {
                println!("shot-app: layout_dump {}", chrome.layout_dump(layout));
                if let Some(font) = self.font.as_mut() {
                    let p = crate::vline::paint::paint(chrome.tree(), layout, font);
                    let items: Vec<String> = p.texts.iter().take(28).map(|t| {
                        format!("'{}'@{:.0},{:.0}", t.text.chars().take(16).collect::<String>(), t.origin[0], t.origin[1])
                    }).collect();
                    println!("shot-app: text_dump {}", items.join(" | "));
                }
            }
        }
        // 当前缓冲的断言完成后，驱动下一帧；不能把状态变更移到采样前。
        self.shot_drive(step, el);
    }

    // 绘制、测量和命中都沿 compose 的同一份解析副本与字体上下文。
    pub(in crate::appshell) fn chrome_frame_tree(&self) -> Option<crate::vline::tree::Tree> {
        let chrome = self.chrome.as_ref()?;
        let (w, h) = self.renderer.as_ref()?.size();
        let dpi = self.scale.dpi.max(0.25);
        let mut tree = chrome.tree().clone();
        tree.resolve_native_styles_scaled_vars_state(
            self.theme_kind(), w as f32 / dpi, h as f32 / dpi, dpi,
            &self.chrome_vars(), self.pointer_state(false),
        );
        Some(tree)
    }

    pub(in crate::appshell) fn shot_point(&mut self, x: f32, y: f32) {
        self.mouse = [x, y];
        self.mouse_inside = true;
        self.refresh_hover();
        self.shot_relayout_chrome();
    }

    pub(in crate::appshell) fn shot_relayout_chrome(&mut self) {
        if let Some(chrome) = self.chrome.as_mut() { let _ = chrome.sync(); }
        let (w, h) = self.renderer.as_ref().map(|r| r.size()).unwrap_or((0, 0));
        let dpi = self.scale.dpi.max(0.25);
        let Some(mut tree) = self.chrome_frame_tree() else { return };
        let Some(mut layout) = self.shot_build_layout(&tree) else { return };
        for _ in 0..6 {
            let ops = match self.chrome.as_mut() {
                Some(c) if c.has_set_rects() => c.set_rects(&layout.rects_json_at(w as f32, h as f32, dpi)),
                _ => 0,
            };
            if ops == 0 { break; }
            let Some(t) = self.chrome_frame_tree() else { break };
            tree = t;
            match self.shot_build_layout(&tree) {
                Some(l) => layout = l,
                None => return,
            }
        }
        self.chrome_layout = Some(layout);
        self.chrome_hit_tree = Some(tree);
    }

    pub(in crate::appshell) fn shot_advance_timers(&mut self, ms: u32) {
        if let Some(chrome) = self.chrome.as_mut() {
            if chrome.has_pump_timers() { chrome.call_str_ret_arg("advanceTimers", &ms.to_string()); }
        }
        self.shot_relayout_chrome();
    }

    fn shot_build_layout(&mut self, tree: &crate::vline::tree::Tree) -> Option<VLayout> {
        let (w, h) = self.renderer.as_ref().map(|r| r.size()).unwrap_or((0, 0));
        VLayout::build_with_font(tree, w as f32, h as f32, self.font.as_mut())
    }

    pub(in crate::appshell) fn shot_button_center_by_text(&self, text: &str) -> Option<(u32, (f32, f32))> {
        let tree = self.chrome_frame_tree()?;
        let layout = self.chrome_layout.as_ref()?;
        let id = tree.node_ids_with_class("n-button").into_iter()
            .find(|id| subtree_text(&tree, *id).contains(text))?;
        let r = layout.rects.get(&id)?;
        (r.w > 1.0 && r.h > 1.0).then(|| (id, (r.x + r.w / 2.0, r.y + r.h / 2.0)))
    }
}

pub(super) fn shot_form_caret(painted: &crate::vline::paint::Painted,
    ranges: &crate::vline::paint::PaintRanges, id: u32) -> Option<[f32; 4]> {
    let (start, end) = crate::vline::paint::trace_range_of(ranges, id)?;
    let mut candidates = painted.order.get(start..end)?.iter().filter_map(|op| {
        let crate::vline::paint::PaintOp::Quad(index) = *op else { return None };
        let q = painted.quads.get(index)?;
        (q.rect[2] == 2.0 && q.rect[3] > 2.0 && q.uv == [0.0; 4] && q.color[3] >= 0.9).then_some(q.rect)
    });
    let caret = candidates.next()?;
    candidates.next().is_none().then_some(caret)
}

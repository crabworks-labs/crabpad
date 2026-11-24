use super::*;

#[test]
fn bridge_settings_put_get_roundtrip() {
    let mut app = AppShell::new(None);
    let put = r#"{"t":"settingsPut","editor":{"fontSize":18,"theme":"green"}}"#;
    let r = bridge_cmd(&mut app, put).expect("settingsPut 应回 settingsLoaded");
    assert!(r.contains("settingsLoaded"), "r={r}");
    let r2 = bridge_cmd(&mut app, r#"{"t":"settingsGet"}"#).expect("settingsGet 应回包");
    assert!(r2.contains("\"fontSize\":18"), "r={r2}");
    assert!(r2.contains("\"theme\":\"green\""), "r={r2}");
}

#[test]
fn a29_settings_put_rethemes_open_tabs() {
    let mut app = AppShell::new(None);
    app.new_tab();
    assert_eq!(app.tabs[0].surface.theme().bg, Theme::light().bg,
        "缺省主题必须是 light（宿主 default_editor_settings 口径）");
    bridge_cmd(&mut app, r#"{"t":"settingsPut","editor":{"theme":"dark"}}"#)
        .expect("settingsPut 应回包");
    assert_eq!(app.tabs[0].surface.theme().bg, Theme::dark().bg,
        "切 dark 后已开标签底色必须变暗（否则设置是假开关）");
    bridge_cmd(&mut app, r#"{"t":"settingsPut","editor":{"theme":"green"}}"#)
        .expect("settingsPut 应回包");
    assert_eq!(app.tabs[0].surface.theme().bg, Theme::green().bg,
        "切 green 后已开标签底色必须变豆沙绿");
    bridge_cmd(&mut app, r#"{"t":"settingsPut","editor":{"theme":"light"}}"#)
        .expect("settingsPut 应回包");
    assert_eq!(app.tabs[0].surface.theme().bg, Theme::light().bg, "必须可切回 light 缺省");
}

#[test]
fn a29_retheme_covers_all_open_tabs() {
    let mut app = AppShell::new(None);
    app.new_tab();
    app.new_tab();
    app.new_tab();
    assert_eq!(app.tabs.len(), 3);
    bridge_cmd(&mut app, r#"{"t":"settingsPut","editor":{"theme":"light"}}"#)
        .expect("settingsPut 应回包");
    for (i, t) in app.tabs.iter().enumerate() {
        assert_eq!(t.surface.theme().bg, Theme::light().bg,
            "第 {i} 个标签必须一起换肤（只改激活标签 = 切标签后配色回弹）");
    }
}

#[test]
fn a29_theme_kind_and_editor_theme_agree() {
    use crate::vline::sheet::ThemeKind;
    let mut app = AppShell::new(None);
    assert_eq!(app.theme_kind(), ThemeKind::Light, "缺省 chrome 主题必须是 light");
    assert_eq!(app.editor_theme().bg, Theme::light().bg, "缺省编辑器底色必须是 light");
    assert_eq!(app.theme_name(), "light", "缺省主题名必须是 light");
    for (name, want_kind, want_name) in [
        ("light", ThemeKind::Light, "light"),
        ("green", ThemeKind::Green, "green"),
        ("dark", ThemeKind::Dark, "dark"),
        (" DARK ", ThemeKind::Dark, "dark"),
        ("unknown-theme", ThemeKind::Light, "light"),
        ("", ThemeKind::Light, "light"),
    ] {
        bridge_cmd(&mut app, &serde_json::json!({"t":"settingsPut","editor":{"theme":name}}).to_string())
            .expect("settingsPut 应回包");
        assert_eq!(app.theme_kind(), want_kind, "theme={name} 的 chrome 主题");
        assert_eq!(app.theme_name(), want_name, "theme={name} 的主题名");
        let want_bg = match want_kind {
            ThemeKind::Light => Theme::light().bg,
            ThemeKind::Green => Theme::green().bg,
            ThemeKind::Dark => Theme::dark().bg,
        };
        assert_eq!(app.editor_theme().bg, want_bg, "theme={name} 的编辑器底色必须与 chrome 主题同族");
    }
}

#[test]
fn a29_new_tab_inherits_current_theme() {
    let mut app = AppShell::new(None);
    bridge_cmd(&mut app, r#"{"t":"settingsPut","editor":{"theme":"dark"}}"#)
        .expect("settingsPut 应回包");
    app.new_tab();
    assert_eq!(app.tabs[0].surface.theme().bg, Theme::dark().bg,
        "切主题后新开的标签必须用新主题（make_surface 不得写死缺省）");
}

#[test]
fn a30_settings_put_updates_editor_metrics() {
    let mut app = AppShell::new(None);
    assert!((app.scale.font_size() - 14.0).abs() < 0.01, "缺省字号应来自设置 14");
    assert!((app.scale.line_h() - 21.0).abs() < 0.01, "缺省行高 = 14*1.5");
    bridge_cmd(&mut app, r#"{"t":"settingsPut","editor":{"fontSize":22}}"#)
        .expect("settingsPut 应回包");
    assert!((app.scale.font_size() - 22.0).abs() < 0.01,
        "改 fontSize 后正文字号必须变（否则是假开关），实际 {}", app.scale.font_size());
    assert!((app.scale.line_h() - 33.0).abs() < 0.01,
        "行高必须跟随字号重算，实际 {}", app.scale.line_h());
    bridge_cmd(&mut app, r#"{"t":"settingsPut","editor":{"lineHeight":2.0}}"#)
        .expect("settingsPut 应回包");
    assert!((app.scale.font_size() - 22.0).abs() < 0.01, "行距不改变字号");
    assert!((app.scale.line_h() - 44.0).abs() < 0.01,
        "改 lineHeight 后行高必须变，实际 {}", app.scale.line_h());
}

#[test]
fn a30_ui_font_size_reaches_chrome_css_var() {
    let mut app = AppShell::new(None);
    assert_eq!(app.chrome_vars().get("--ui-font-size").map(String::as_str), Some("13px"),
        "缺省界面字号应注入 13px");
    bridge_cmd(&mut app, r#"{"t":"settingsPut","editor":{"uiFontSize":17}}"#)
        .expect("settingsPut 应回包");
    assert_eq!(app.chrome_vars().get("--ui-font-size").map(String::as_str), Some("17px"),
        "改 uiFontSize 后必须注入新值（样式表 body 的 font-size:var(--ui-font-size) 消费它）");
}

#[test]
fn a30_ui_font_family_override() {
    let mut app = AppShell::new(None);
    assert!(app.chrome_vars().get("--ui-font").is_none(),
        "空 uiFontFamily 不应覆盖 --ui-font（保留样式表回退栈）");
    bridge_cmd(&mut app, r#"{"t":"settingsPut","editor":{"uiFontFamily":"Consolas"}}"#)
        .expect("settingsPut 应回包");
    let v = app.chrome_vars().get("--ui-font").cloned().unwrap_or_default();
    assert!(v.starts_with("'Consolas'"), "--ui-font 应把用户字体排最前: {v}");
    assert!(v.contains("Microsoft YaHei"), "仍须保留中文回退: {v}");
}

#[test]
fn a30_metric_clamps_dirty_settings() {
    let mut app = AppShell::new(None);
    for (raw, want) in [(999.0, 40.0f32), (1.0, 8.0), (-5.0, 8.0)] {
        bridge_cmd(&mut app, &serde_json::json!({"t":"settingsPut","editor":{"fontSize":raw}}).to_string())
            .expect("settingsPut 应回包");
        assert!((app.scale.font_size() - want).abs() < 0.01,
            "fontSize={raw} 应钳位到 {want}，实际 {}", app.scale.font_size());
    }
    for bad in [serde_json::json!("999"), serde_json::json!(true), serde_json::json!({"v": 1})] {
        bridge_cmd(&mut app, &serde_json::json!({"t":"settingsPut","editor":{"fontSize":bad}}).to_string())
            .expect("settingsPut 应回包");
        assert!((app.scale.font_size() - 14.0).abs() < 0.01,
            "fontSize 类型非法应回退缺省 14，实际 {}", app.scale.font_size());
    }
}

#[test]
fn a30_css_var_override_changes_resolved_font_size() {
    use crate::vline::Tree;
    let raw = "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fdiv\x1es\x1f2\x1fclass\x1fwrap";
    let mut tree = Tree::product();
    tree.replay(&crate::vline::parse_ops(raw));
    tree.resolve_native_styles_scaled(crate::vline::sheet::ThemeKind::Light, 800.0, 600.0, 1.0);
    let base = tree.get(2).and_then(|n| n.style.font_size).unwrap_or(0.0);
    assert!((base - 13.0).abs() < 0.01, "缺省继承字号应 13，实际 {base}");
    let mut vars = std::collections::HashMap::new();
    vars.insert("--ui-font-size".to_string(), "20px".to_string());
    tree.resolve_native_styles_scaled_vars(crate::vline::sheet::ThemeKind::Light, 800.0, 600.0, 1.0, &vars);
    let after = tree.get(2).and_then(|n| n.style.font_size).unwrap_or(0.0);
    assert!((after - 20.0).abs() < 0.01,
        "覆盖 --ui-font-size 后继承字号必须跟着变，实际 {after}");
}

#[test]
fn a31_settings_put_updates_editor_font_family() {
    let mut app = AppShell::new(None);
    app.new_tab();
    assert!(app.tabs[0].surface.font_family().is_empty(),
        "缺省不应注入任何字体族（保持 A.31 之前的画面）");
    bridge_cmd(&mut app, r#"{"t":"settingsPut","editor":{"fontFamily":"Consolas"}}"#)
        .expect("settingsPut 应回包");
    assert_eq!(app.tabs[0].surface.font_family(), ["Consolas".to_string(), "monospace".to_string()],
        "改 fontFamily 后已开标签的字体族必须变（否则是假开关）");
}

#[test]
fn a31_cjk_family_joins_fallback_list() {
    let mut app = AppShell::new(None);
    app.new_tab();
    bridge_cmd(&mut app, r#"{"t":"settingsPut","editor":{"fontFamily":"Consolas","cjkFontFamily":"Microsoft YaHei"}}"#)
        .expect("settingsPut 应回包");
    assert_eq!(app.tabs[0].surface.font_family(), [
        "Consolas".to_string(), "Microsoft YaHei".to_string(), "monospace".to_string()
    ], "西文族 + 中文族 + 泛型等宽，按 CSS 回退顺序排列");
}

#[test]
fn a31_new_tab_inherits_font_family() {
    let mut app = AppShell::new(None);
    bridge_cmd(&mut app, r#"{"t":"settingsPut","editor":{"fontFamily":"Cascadia Code"}}"#)
        .expect("settingsPut 应回包");
    app.new_tab();
    assert!(app.tabs[0].surface.font_family().iter().any(|f| f == "Cascadia Code"),
        "新开标签必须继承当前字体族，实际 {:?}", app.tabs[0].surface.font_family());
}

#[test]
fn a31_duplicate_family_deduped() {
    let mut app = AppShell::new(None);
    bridge_cmd(&mut app, r#"{"t":"settingsPut","editor":{"fontFamily":"Consolas","cjkFontFamily":"Consolas"}}"#)
        .expect("settingsPut 应回包");
    assert_eq!(app.editor_font_family(), ["Consolas".to_string(), "monospace".to_string()],
        "同名族只留一份，否则回退链里重复项毫无意义");
}

#[test]
fn a31_css_font_family_reaches_style() {
    use crate::vline::Tree;
    let raw = "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fdiv\x1es\x1f2\x1fclass\x1fwrap";
    let mut tree = Tree::product();
    tree.replay(&crate::vline::parse_ops(raw));
    tree.resolve_native_styles_scaled(crate::vline::sheet::ThemeKind::Light, 800.0, 600.0, 1.0);
    let fam = tree.get(2).and_then(|n| n.style.font_family.clone());
    assert!(fam.as_ref().is_some_and(|f| !f.is_empty()), "子节点必须继承 body 的字体族，实际 {fam:?}");
    assert!(fam.unwrap().iter().any(|f| f.contains("YaHei") || f == "sans-serif"),
        "body 的 font-family 回退值应含中文族或泛型无衬线");
}

#[test]
fn a31_ui_font_family_reaches_resolved_chrome_style() {
    use crate::vline::Tree;
    let raw = "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fdiv\x1es\x1f2\x1fclass\x1fwrap";
    let mut tree = Tree::product();
    tree.replay(&crate::vline::parse_ops(raw));
    let mut vars = std::collections::HashMap::new();
    vars.insert("--ui-font".to_string(), "'Consolas', 'Microsoft YaHei', sans-serif".to_string());
    tree.resolve_native_styles_scaled_vars(crate::vline::sheet::ThemeKind::Light, 800.0, 600.0, 1.0, &vars);
    let root = tree.get(1).and_then(|n| n.style.font_family.clone());
    let child = tree.get(2).and_then(|n| n.style.font_family.clone());
    assert_eq!(root.as_deref(),
        Some(["Consolas".to_string(), "Microsoft YaHei".to_string(), "sans-serif".to_string()].as_slice()),
        "uiFontFamily 必须进入根节点的解析后字体族");
    assert_eq!(child, root, "子节点必须继承根节点解析出的字体族（变量值正确但规则未消费 = 假开关）");
}

#[test]
fn bridge_settings_persist_across_instances() {
    let root = r4_root("settings");
    let mut app = r4_app(&root);
    let r = bridge_cmd(&mut app, r#"{"t":"settingsGet"}"#).unwrap();
    let v: serde_json::Value = serde_json::from_str(&r).unwrap();
    for k in ["fontFamily", "fontSize", "lineHeight", "theme", "wordWrap"] {
        assert!(v["editor"].get(k).is_some(), "缺省形状应含 {k}: {r}");
    }
    bridge_cmd(&mut app, r#"{"t":"settingsPut","editor":{"theme":"green"}}"#).unwrap();
    assert!(root.join("settings.json").is_file(), "settings.json 应落盘");
    let mut app2 = r4_app(&root);
    let r2 = bridge_cmd(&mut app2, r#"{"t":"settingsGet"}"#).unwrap();
    let v2: serde_json::Value = serde_json::from_str(&r2).unwrap();
    assert_eq!(v2["editor"]["theme"], "green", "跨实例应保持");
    assert!(v2["editor"].get("fontSize").is_some(), "缺省键应补齐: {r2}");
    std::fs::remove_dir_all(&root).ok();
}

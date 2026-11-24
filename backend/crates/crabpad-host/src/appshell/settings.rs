//! 编辑器设置到主题、字体与物理度量的宿主适配。
use super::*;

#[derive(Clone, Copy)]
pub(super) struct Scale {
    pub(super) dpi: f32,
    fs: f32,
    lh: f32,
    pad_px: f32,
    ui_fs: f32,
}

impl Scale {
    pub(super) fn dpi_only(dpi: f32) -> Self {
        Self::from_settings(dpi, &default_editor_settings())
    }

    pub(super) fn from_settings(dpi: f32, editor: &serde_json::Value) -> Self {
        let dpi = if dpi.is_finite() && dpi > 0.0 { dpi } else { 1.0 };
        let fs = match editor["fontSize"].as_f64() {
            Some(v) if v.is_finite() => (v as f32).clamp(8.0, 40.0),
            _ => 14.0,
        };
        let lhm = match editor["lineHeight"].as_f64() {
            Some(v) if v.is_finite() => (v as f32).clamp(1.0, 3.0),
            _ => 1.5,
        };
        let ui = match editor["uiFontSize"].as_f64() {
            Some(v) if v.is_finite() => (v as f32).clamp(9.0, 24.0),
            _ => 13.0,
        };
        Self { dpi, fs: fs * dpi, lh: fs * lhm * dpi, pad_px: 8.0 * dpi, ui_fs: ui }
    }

    pub(super) fn font_size(&self) -> f32 { self.fs }
    pub(super) fn line_h(&self) -> f32 { self.lh }
    pub(super) fn pad(&self) -> f32 { self.pad_px }
    pub(super) fn ui_font_size(&self) -> f32 { self.ui_fs }
}

pub(super) fn default_editor_settings() -> serde_json::Value {
    json!({
        "fontFamily": "", "fontSize": 14, "lineHeight": 1.5,
        "uiFontFamily": "", "uiFontSize": 13, "cjkFontFamily": "",
        "theme": "light", "wordWrap": false, "tabSize": 4,
        "autosaveSecs": 0, "largeFileMB": 32, "columnSelection": false, "locale": "zh-CN",
    })
}

pub(super) fn effective_dpi(window_dpi: f32) -> f32 {
    std::env::var("CRABPAD_FORCE_DPI").ok()
        .and_then(|s| s.trim().parse::<f32>().ok())
        .filter(|d| (0.25..=8.0).contains(d))
        .unwrap_or(window_dpi)
}

impl AppShell {
    pub(super) fn effective_settings(&self) -> serde_json::Value {
        let mut out = default_editor_settings();
        if let (Some(dst), Some(src)) = (out.as_object_mut(), self.store.editor().as_object()) {
            for (k, v) in src { dst.insert(k.clone(), v.clone()); }
        }
        out
    }

    pub(super) fn theme_kind(&self) -> ThemeKind {
        match self.effective_settings().get("theme").and_then(|v| v.as_str())
            .unwrap_or("light").trim().to_ascii_lowercase().as_str()
        {
            "dark" => ThemeKind::Dark,
            "green" => ThemeKind::Green,
            _ => ThemeKind::Light,
        }
    }

    pub(super) fn theme_name(&self) -> &'static str {
        crate::vline::Tree::theme_name(self.theme_kind())
    }

    pub(super) fn editor_theme(&self) -> Theme {
        match self.theme_kind() {
            ThemeKind::Light => Theme::light(),
            ThemeKind::Green => Theme::green(),
            ThemeKind::Dark => Theme::dark(),
        }
    }

    pub(super) fn editor_font_family(&self) -> Vec<String> {
        let s = self.effective_settings();
        let mut out: Vec<String> = Vec::new();
        for key in ["fontFamily", "cjkFontFamily"] {
            let v = s.get(key).and_then(|v| v.as_str()).unwrap_or("").trim();
            if v.is_empty() { continue; }
            let name = v.to_string();
            if !out.iter().any(|x| x.eq_ignore_ascii_case(&name)) { out.push(name); }
        }
        if out.is_empty() { return Vec::new(); }
        out.push("monospace".to_string());
        out
    }

    pub(super) fn active_font_family(&self) -> Vec<String> {
        self.tabs.get(self.active).map(|t| t.surface.font_family().to_vec()).unwrap_or_default()
    }

    pub(super) fn settings_get_reply(&self) -> String {
        json!({ "t": "settingsLoaded", "editor": self.effective_settings() }).to_string()
    }

    // 独立会议配置已有权威时，编辑器旧全量快照不得覆盖会议子树和迁移历史。
    pub(super) fn settings_put(&mut self, editor: &serde_json::Value) -> Option<PathBuf> {
        if !editor.is_object() { return None; }
        let old_root_key = self.meeting_root_key();
        let current = self.store.editor();
        let meeting_authority = current.get("meeting").is_some();
        let snapshot_keys = editor.as_object().map(|o| o.len()).unwrap_or(0);
        let mut merged = self.effective_settings();
        if let (Some(dst), Some(src)) = (merged.as_object_mut(), editor.as_object()) {
            for (k, v) in src {
                if k == "meetingStorageHistory"
                    || (matches!(k.as_str(), "meeting" | "meetingProfiles") && current.get(k).is_some())
                    || (k == "meetingStorageDir" && meeting_authority && snapshot_keys > 1)
                { continue; }
                dst.insert(k.clone(), v.clone());
            }
        }
        self.record_meeting_root_change(&mut merged);
        self.store.set_editor(&merged);
        self.store.persist();
        self.apply_render_settings();
        let new_root_key = self.meeting_root_key();
        if new_root_key == old_root_key { return None; }
        self.meeting_root()
    }

    pub(super) fn apply_render_settings(&mut self) {
        let editor_theme = self.editor_theme();
        self.scale = Scale::from_settings(self.scale.dpi, &self.effective_settings());
        let family = self.editor_font_family();
        for t in self.tabs.iter_mut() {
            t.surface.set_theme(editor_theme.clone());
            t.surface.set_font_family(family.clone());
        }
        self.push_state();
        self.request_redraw();
    }

    /// 设置覆盖在解析前一次算出，绘制、命中和拾取器共用同一变量表。
    pub(super) fn chrome_vars(&self) -> std::collections::HashMap<String, String> {
        let mut vars = std::collections::HashMap::new();
        let s = self.scale;
        vars.insert("--ui-font-size".to_string(), format!("{}px", s.ui_font_size()));
        let ui_family = self.effective_settings().get("uiFontFamily").and_then(|v| v.as_str())
            .unwrap_or("").trim().to_string();
        if !ui_family.is_empty() {
            vars.insert("--ui-font".to_string(), format!("'{}', 'Microsoft YaHei', 'Segoe UI', sans-serif", ui_family));
        }
        vars
    }

    pub(super) fn theme_var_rgb(&self, var: &str) -> [u8; 3] {
        let vp = crate::vline::cssrules::Viewport { w: 1.0, h: 1.0 };
        let vars = crate::vline::cssrules::StyleSheet::embedded().theme_vars_vp(self.theme_name(), vp);
        parse_hex_color(vars.get(var).map(String::as_str).unwrap_or(""))
    }
}

fn parse_hex_color(s: &str) -> [u8; 3] {
    let hex = |c: u8| -> Option<u32> {
        match c {
            b'0'..=b'9' => Some((c - b'0') as u32),
            b'a'..=b'f' => Some((c - b'a' + 10) as u32),
            b'A'..=b'F' => Some((c - b'A' + 10) as u32),
            _ => None,
        }
    };
    let b = s.as_bytes();
    let pair = |i: usize| -> Option<u8> {
        let hi = hex(*b.get(i)?)?;
        let lo = hex(*b.get(i + 1)?)?;
        Some((hi * 16 + lo) as u8)
    };
    match (pair(1), pair(3), pair(5)) {
        (Some(r), Some(g), Some(bl)) => [r, g, bl],
        _ => [0, 0, 0],
    }
}

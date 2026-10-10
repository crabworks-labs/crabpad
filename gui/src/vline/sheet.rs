//! Native V-line rules for the adapted Vue components. The visual values mirror ui/src/styles.css;
//! this is a finite typed registry, not a browser CSS parser.

use super::style::{parse_color, ContentAlign, Dim, FlexDir, Insets, ItemsAlign, Style, TextAlign};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeKind {
    Light,
    Dark,
    Green,
}

struct Palette {
    chrome: &'static str,
    surface: &'static str,
    text: &'static str,
    text2: &'static str,
    accent: &'static str,
    accent_fg: &'static str,
    border: &'static str,
}

impl ThemeKind {
    fn palette(self) -> Palette {
        match self {
            Self::Light => Palette { chrome: "#f5f5f7", surface: "#ffffff", text: "#1d1d1f", text2: "#86868b", accent: "#1d1d1f", accent_fg: "#ffffff", border: "#e8e8ed" },
            Self::Dark => Palette { chrome: "#1e1e20", surface: "#252528", text: "#e8e8ea", text2: "#98989d", accent: "#e8e8ea", accent_fg: "#1d1d1f", border: "#3a3a3d" },
            Self::Green => Palette { chrome: "#cfedd4", surface: "#c7edcc", text: "#1d1d1f", text2: "#5f6b61", accent: "#1d1d1f", accent_fg: "#ffffff", border: "#b5d6bc" },
        }
    }
}

fn rgb(value: &str) -> Option<[f32; 4]> { parse_color(value) }
fn edges(t: f32, r: f32, b: f32, l: f32) -> Insets { Insets { top: t, right: r, bottom: b, left: l } }

pub fn resolve(tag: &str, classes: &[&str], ancestors: &[&str], disabled: bool, theme: ThemeKind, viewport: (f32, f32)) -> Style {
    let p = theme.palette();
    let has = |c: &str| classes.contains(&c);
    let under = |c: &str| ancestors.contains(&c);
    let mut s = Style::default();
    if tag == "ROOT" {
        s.width = Some(Dim::Px(viewport.0));
        s.height = Some(Dim::Px(viewport.1));
        s.flex_direction = Some(FlexDir::Column);
        s.background = rgb(p.chrome);
        s.color = rgb(p.text);
        s.font_size = Some(13.0);
    }
    // overlay 层容器（App 骨架批次：菜单下拉/对话框独立 VlineApp 的挂载根）——
    // 视口定尺寸供 100% 子面板解析，但**无底色**（chrome/编辑器须透出）
    if tag == "OVL" {
        s.width = Some(Dim::Px(viewport.0));
        s.height = Some(Dim::Px(viewport.1));
        s.flex_direction = Some(FlexDir::Column);
        s.color = rgb(p.text);
        s.font_size = Some(13.0);
    }
    if matches!(tag, "h2" | "h3") { s.bold = true; }
    if tag == "h2" { s.font_size = Some(15.0); }
    if tag == "h3" { s.font_size = Some(12.0); }
    if has("modal-overlay") || has("msgbox-overlay") {
        s.width = Some(Dim::Px(viewport.0));
        s.height = Some(Dim::Px(viewport.1));
        s.flex_direction = Some(FlexDir::Row);
        s.align_items = Some(ItemsAlign::FlexStart);
        s.justify_content = Some(ContentAlign::Center);
        s.padding.top = (viewport.1 * 0.14).clamp(40.0, 200.0);
        s.background = Some([0.0, 0.0, 0.0, if has("msgbox-overlay") { 0.36 } else { 0.32 }]);
    }
    if has("modal") || has("msgbox") {
        s.width = Some(Dim::Px(if has("msgbox") { 400.0 } else { 680.0 }));
        s.max_width = Some(Dim::Px((viewport.0 - if has("msgbox") { 64.0 } else { 48.0 }).max(0.0)));
        s.max_height = Some(Dim::Px((viewport.1 - (viewport.1 * 0.14).clamp(40.0, 200.0) - 20.0).max(0.0)));
        s.flex_direction = Some(FlexDir::Column);
        s.background = rgb(p.surface);
        s.border_color = rgb(p.border);
        s.border_width = 1.0;
        s.border_radius = if has("msgbox") { 14.0 } else { 12.0 };
    }
    if has("modal-about") { s.width = Some(Dim::Px(460.0)); }
    if has("modal-header") { s.padding = edges(14.0, 20.0, 8.0, 20.0); }
    if has("modal-body") { s.padding = edges(2.0, 20.0, 12.0, 20.0); s.flex_direction = Some(FlexDir::Column); }
    if has("modal-footer") {
        s.padding = edges(12.0, 20.0, 12.0, 20.0);
        s.gap = [0.0, 10.0];
        s.justify_content = Some(ContentAlign::FlexEnd);
        s.background = rgb(p.chrome);
        s.border_color = rgb(p.border);
        s.border_edges = edges(1.0, 0.0, 0.0, 0.0);
    }
    if has("settings-section") { s.padding = edges(10.0, 0.0, 10.0, 0.0); s.flex_direction = Some(FlexDir::Column); }
    if has("about-desc") { s.color = rgb(p.text2); s.font_size = Some(11.0); s.padding.top = 2.0; }
    if has("about-mem-table") { s.width = Some(Dim::Percent(1.0)); s.margin.top = 8.0; s.flex_direction = Some(FlexDir::Column); }
    if matches!(tag, "thead" | "tbody") && under("about-mem-table") { s.width = Some(Dim::Percent(1.0)); s.flex_direction = Some(FlexDir::Column); }
    if tag == "tr" && under("about-mem-table") { s.width = Some(Dim::Percent(1.0)); }
    if matches!(tag, "th" | "td") && under("about-mem-table") {
        s.padding = edges(6.0, 8.0, 6.0, 8.0);
        s.border_edges = edges(0.0, 0.0, 1.0, 0.0);
        s.border_color = rgb(p.border);
        s.flex_grow = Some(1.0);
        s.flex_basis = Some(Dim::Px(0.0));
        if tag == "th" { s.color = rgb(p.text2); s.font_size = Some(11.0); s.bold = true; }
        if has("num") { s.text_align = Some(TextAlign::Right); }
    }
    if has("total") { s.bold = true; }
    if tag == "td" && under("total") && under("about-mem-table") {
        s.border_edges.top = 1.0;
    }
    if has("mem-error") { s.color = rgb(p.text2); s.text_align = Some(TextAlign::Center); }
    if has("msgbox-main") { s.align_items = Some(ItemsAlign::FlexStart); s.gap = [0.0, 14.0]; s.padding = edges(22.0, 20.0, 16.0, 22.0); }
    if has("msgbox-icon") {
        s.width = Some(Dim::Px(38.0)); s.height = Some(Dim::Px(38.0));
        s.border_radius = 19.0; s.flex_shrink = Some(0.0);
        s.align_items = Some(ItemsAlign::Center); s.justify_content = Some(ContentAlign::Center);
        if has("warn") { s.background = Some([196.0 / 255.0, 127.0 / 255.0, 23.0 / 255.0, 0.13]); s.color = rgb("#c47f17"); }
        if has("error") { s.background = Some([1.0, 59.0 / 255.0, 48.0 / 255.0, 0.1]); s.color = rgb("#ff3b30"); }
        if has("success") { s.background = Some([52.0 / 255.0, 199.0 / 255.0, 89.0 / 255.0, 0.13]); s.color = rgb("#2ea84f"); }
        if has("info") { s.background = Some([0.5, 0.5, 0.54, 0.12]); s.color = rgb(p.text); }
    }
    if tag == "svg" && under("msgbox-icon") { s.width = Some(Dim::Px(21.0)); s.height = Some(Dim::Px(21.0)); }
    if has("msgbox-text") { s.flex_grow = Some(1.0); s.min_width = Some(Dim::Px(0.0)); s.flex_direction = Some(FlexDir::Column); s.padding.top = 1.0; }
    if tag == "h2" && under("msgbox-text") { s.font_size = Some(14.0); s.margin.bottom = 4.0; }
    if tag == "p" && under("msgbox-text") { s.font_size = Some(13.0); s.color = rgb(p.text2); s.line_height = Some(20.15); }
    if has("msgbox-footer") { s.padding = edges(4.0, 18.0, 16.0, 18.0); s.gap = [0.0, 10.0]; s.justify_content = Some(ContentAlign::FlexEnd); }
    if has("btn") {
        s.min_height = Some(Dim::Px(if under("modal-footer") { 28.0 } else { 26.0 }));
        s.padding = edges(0.0, if under("modal-footer") { 14.0 } else { 12.0 }, 0.0, if under("modal-footer") { 14.0 } else { 12.0 });
        s.background = rgb(p.surface); s.color = rgb(p.text);
        s.font_size = Some(if under("modal-footer") { 13.0 } else { 12.0 });
        s.align_items = Some(ItemsAlign::Center); s.justify_content = Some(ContentAlign::Center);
        s.text_align = Some(TextAlign::Center);
        s.border_width = 1.0; s.border_color = rgb(p.border); s.border_radius = 6.0;
        s.flex_shrink = Some(0.0);
    }
    if has("btn") && has("primary") { s.background = rgb(p.accent); s.border_color = rgb(p.accent); s.color = rgb(p.accent_fg); }
    if has("btn") && has("danger") { s.background = rgb("#ff3b30"); s.border_color = rgb("#ff3b30"); s.color = rgb("#ffffff"); }
    if has("btn") && disabled { s.color = rgb(p.text2); s.opacity = Some(if under("modal-footer") { 0.5 } else { 1.0 }); }
    if has("recovery-banner") {
        s.width = Some(Dim::Percent(1.0)); s.align_items = Some(ItemsAlign::Center);
        s.gap = [0.0, 10.0]; s.flex_shrink = Some(0.0);
        s.padding = edges(6.0, 12.0, 6.0, 12.0);
        s.background = rgb("#fff3cd"); s.color = rgb("#7a5c00"); s.font_size = Some(12.0);
        s.border_color = rgb("#f1d878"); s.border_edges = edges(0.0, 0.0, 1.0, 0.0);
    }
    if has("recovery-text") { s.flex_grow = Some(1.0); s.min_width = Some(Dim::Px(0.0)); }
    // —— App 骨架批次 chrome 类（appshell.rs 的常驻 chrome / overlay 层）——
    if has("app-root") { s.background = rgb(p.chrome); s.color = rgb(p.text); }
    if has("app-menubar") {
        s.flex_direction = Some(FlexDir::Row);
        s.background = rgb(p.chrome);
        s.border_color = rgb(p.border);
        s.border_edges = edges(0.0, 0.0, 1.0, 0.0);
        s.flex_shrink = Some(0.0);
    }
    if has("app-menu-title") {
        s.color = rgb(p.text);
        s.flex_shrink = Some(0.0);
        if has("active") { s.background = rgb(p.border); }
    }
    if has("app-tabbar") {
        s.flex_direction = Some(FlexDir::Row);
        s.background = rgb(p.chrome);
        s.flex_shrink = Some(0.0);
    }
    if has("app-tab") {
        s.flex_direction = Some(FlexDir::Row);
        s.color = rgb(p.text2);
        s.flex_shrink = Some(0.0);
        if has("active") {
            s.background = rgb(p.surface);
            s.border_color = rgb(p.border);
            s.border_edges = edges(1.0, 1.0, 0.0, 1.0);
        }
    }
    if has("app-tab-label") { s.color = if under("active") { rgb(p.text) } else { rgb(p.text2) }; }
    if has("app-tab-close") { s.color = rgb(p.text2); s.align_items = Some(ItemsAlign::Center); s.justify_content = Some(ContentAlign::Center); }
    if has("app-editor-area") { s.background = Some([0.086, 0.094, 0.11, 1.0]); }
    if has("app-statusbar") {
        s.flex_direction = Some(FlexDir::Row);
        s.background = rgb(p.chrome);
        s.border_color = rgb(p.border);
        s.border_edges = edges(1.0, 0.0, 0.0, 0.0);
        s.flex_shrink = Some(0.0);
    }
    if has("app-status-seg") { s.color = rgb(p.text2); }
    if has("menu-overlay") {
        s.flex_direction = Some(FlexDir::Column);
        s.align_items = Some(ItemsAlign::FlexStart);
        // 透明接层：background 缺省 None（不产生 quad），点击落点只作 dismiss 判定
    }
    if has("menu-popup") {
        s.flex_direction = Some(FlexDir::Column);
        s.background = rgb(p.surface);
        s.border_color = rgb(p.border);
        s.border_width = 1.0;
        s.border_radius = 8.0;
    }
    if has("menu-sep") { s.background = rgb(p.border); }
    if has("menu-item") { s.flex_direction = Some(FlexDir::Row); s.color = rgb(p.text); }
    if has("dialog-root") { /* 透明容器：overlay 视口即 ROOT，无需自绘 */ }
    s
}

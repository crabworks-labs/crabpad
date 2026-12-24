//! Native V-line rules for the adapted Vue components. The visual values mirror the author
//! stylesheet compiled from `ui/src`; this is a finite typed registry, not a browser CSS parser.

use crabpad_runtime::vline::style::{
    parse_box_shadow, parse_color, ContentAlign, Dim, FlexDir, Insets, ItemsAlign, LineHeight, Style, TextAlign,
};

pub use crabpad_runtime::vline::sheet::ThemeKind;

struct Palette {
    chrome: &'static str,
    surface: &'static str,
    text: &'static str,
    text2: &'static str,
    accent: &'static str,
    accent_fg: &'static str,
    border: &'static str,
    /// `--shadow-menu` 原串照抄（`ui/src` 编出的 `author.tbl` 的 `:root` 三行）。宿主合成的
    /// 菜单浮层在 CSS 里没有规则，过去靠 paint 里硬编码的三层实心光晕 —— 同一个
    /// 高度两处口径、且不吃 DPI 缩放。现在改由这里出，走**同一个**
    /// `parse_box_shadow` + `scale_all`，与 JS 下拉面板逐字段同源（§14）。
    shadow_menu: &'static str,
}

fn palette(kind: ThemeKind) -> Palette {
    match kind {
        ThemeKind::Light => Palette { chrome: "#f5f5f7", surface: "#ffffff", text: "#1d1d1f", text2: "#86868b", accent: "#1d1d1f", accent_fg: "#ffffff", border: "#e8e8ed", shadow_menu: "0 0 0 1px rgba(0, 0, 0, 0.06), 0 2px 6px rgba(0, 0, 0, 0.10), 0 8px 24px rgba(0, 0, 0, 0.16)" },
        ThemeKind::Dark => Palette { chrome: "#1e1e20", surface: "#252528", text: "#e8e8ea", text2: "#98989d", accent: "#e8e8ea", accent_fg: "#1d1d1f", border: "#3a3a3d", shadow_menu: "0 8px 24px rgba(0, 0, 0, 0.5)" },
        ThemeKind::Green => Palette { chrome: "#cfedd4", surface: "#c7edcc", text: "#1d1d1f", text2: "#5f6b61", accent: "#1d1d1f", accent_fg: "#ffffff", border: "#b5d6bc", shadow_menu: "0 0 0 1px rgba(0, 0, 0, 0.06), 0 2px 6px rgba(0, 0, 0, 0.10), 0 8px 24px rgba(0, 0, 0, 0.16)" },
    }
}

/// chrome 底色（= ROOT quad 的 `background`）。宿主清屏色必须取这里而不是另写
/// 一份常量：首帧之前只有清屏色可见，两者不同源就会露出与界面不符的色块
/// （热修 §7 首屏底部黑条）。
/// palette 与本函数同文件、值都是字面十六进制，解析必成功。
pub fn chrome_background(kind: ThemeKind) -> [f32; 4] {
    parse_color(palette(kind).chrome).unwrap_or([0.0, 0.0, 0.0, 1.0])
}

fn rgb(value: &str) -> Option<[f32; 4]> { parse_color(value) }
fn edges(t: f32, r: f32, b: f32, l: f32) -> Insets { Insets { top: t, right: r, bottom: b, left: l } }

pub fn resolve(tag: &str, classes: &[&str], ancestors: &[&str], disabled: bool, theme: ThemeKind, viewport: (f32, f32)) -> Style {
    let p = palette(theme);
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

    // ---------- R1-F：真实 App.vue 的布局骨架 ----------
    //
    // 来源 = ui/src/styles.css（1180 行）的脊柱类，逐条对齐（非猜测）：
    //   .app-shell{flex column;height:100%}  .titlebar{flex row}
    //   .app-body{flex:1;flex row}  .editor-cols{flex:1;flex row}
    //   .editor-main{flex:1;flex column}  .editor-area{flex:1;flex column}
    //   .editor-stack{flex:1;flex column}  .editor-split{flex:1;flex row}
    //
    // 为什么必须显式补：sheet.rs 是手写受控规则（不解析 CSS），未登记的 class
    // 静默忽略 → taffy 拿不到 flex-direction/尺寸 → 整壳退化成纵向线性堆叠
    // （R1-E 出图实证：菜单/窗控/空态/状态栏全挤在一行）。
    if has("app-shell") {
        s.width = Some(Dim::Percent(1.0));
        s.height = Some(Dim::Percent(1.0));
        s.flex_direction = Some(FlexDir::Column);
        s.background = rgb(p.chrome);
    }
    if has("titlebar") {
        s.width = Some(Dim::Percent(1.0));
        s.flex_direction = Some(FlexDir::Row);
        s.align_items = Some(ItemsAlign::Center);
        // styles.css：.titlebar{min-height:44px; padding-left:16px; gap:8px;
        //                     background:var(--surface); border-bottom}
        s.height = Some(Dim::Px(44.0));
        s.min_height = Some(Dim::Px(44.0));
        s.padding = edges(0.0, 0.0, 0.0, 16.0);
        s.gap = [0.0, 8.0];
        s.flex_shrink = Some(0.0);
        s.background = rgb(p.surface);
        s.border_color = rgb(p.border);
        s.border_edges = edges(0.0, 0.0, 1.0, 0.0);
    }
    if has("title") {
        s.bold = true;
    }
    if has("drag-region") {
        // .titlebar .drag-region{flex:1;height:100%}
        s.flex_grow = Some(1.0);
        s.height = Some(Dim::Percent(1.0));
    }
    if has("window-controls") {
        s.flex_direction = Some(FlexDir::Row);
        s.height = Some(Dim::Percent(1.0));
        s.flex_shrink = Some(0.0);
    }
    // .window-controls button{width:46px;height:100%;居中;color:var(--text2);font-size:14px}
    if tag == "button" && under("window-controls") {
        s.width = Some(Dim::Px(46.0));
        s.height = Some(Dim::Percent(1.0));
        s.flex_shrink = Some(0.0);
        s.align_items = Some(ItemsAlign::Center);
        s.justify_content = Some(ContentAlign::Center);
        s.color = rgb(p.text2);
        s.font_size = Some(14.0);
    }
    if has("app-body") {
        s.width = Some(Dim::Percent(1.0));
        s.flex_grow = Some(1.0);
        s.min_height = Some(Dim::Px(0.0));
        s.flex_direction = Some(FlexDir::Row);
    }
    if has("editor-area") {
        s.flex_grow = Some(1.0);
        s.min_width = Some(Dim::Px(0.0));
        s.min_height = Some(Dim::Px(0.0));
        s.flex_direction = Some(FlexDir::Column);
    }
    if has("editor-cols") {
        s.flex_grow = Some(1.0);
        s.min_width = Some(Dim::Px(0.0));
        s.min_height = Some(Dim::Px(0.0));
        s.flex_direction = Some(FlexDir::Row);
    }
    if has("editor-main") {
        s.flex_grow = Some(1.0);
        s.min_width = Some(Dim::Px(0.0));
        s.min_height = Some(Dim::Px(0.0));
        s.flex_direction = Some(FlexDir::Column);
    }
    if has("editor-stack") {
        s.flex_grow = Some(1.0);
        s.min_height = Some(Dim::Px(0.0));
        s.flex_direction = Some(FlexDir::Column);
    }
    if has("editor-split") {
        s.flex_grow = Some(1.0);
        s.min_height = Some(Dim::Px(0.0));
        s.min_width = Some(Dim::Px(0.0));
        s.flex_direction = Some(FlexDir::Row);
    }
    if has("editor-host") {
        s.flex_grow = Some(1.0);
        s.min_width = Some(Dim::Px(0.0));
        s.height = Some(Dim::Percent(1.0));
    }
    if has("main-area") {
        // 空态（App.vue：docs.tabs.length === 0 时显示）
        s.flex_grow = Some(1.0);
        s.flex_direction = Some(FlexDir::Column);
        s.align_items = Some(ItemsAlign::Center);
        s.justify_content = Some(ContentAlign::Center);
        s.gap = [8.0, 0.0];
        s.color = rgb(p.text2);
    }
    if has("main-area-buttons") {
        s.flex_direction = Some(FlexDir::Row);
        s.gap = [0.0, 10.0];
        s.margin.top = 6.0;
    }
    if has("menubar") {
        s.flex_direction = Some(FlexDir::Row);
        s.align_items = Some(ItemsAlign::Center);
        s.height = Some(Dim::Percent(1.0));
        s.padding = edges(0.0, 2.0, 0.0, 2.0);
        s.flex_shrink = Some(0.0);
    }
    // 菜单标题的着色/间距**不在这层**：真实 MenuBar 的标题是 naive `AppButton text`，
    // 而 naive 的 `text` 变体按设计不给自己任何盒度量（`--n-padding`/`--n-height`/
    // `--n-border-radius` 全打 `initial`），所以间距与悬停/展开底色由 chrome 层的
    // `.menu-title` 族声明（2026-10-29 补回；§6.17 曾把整族摘掉 = 六个标题贴成一排）。
    // 这里仍不得声明 `color`/`background`：文字三态色走 naive 的行内 `--n-text-color*`。
    // 骨架档的标题走 `.app-menu-title`（下方）。
    // .titlebar .title{flex-shrink:0}——防标题换行（R1-F 出图：CrabPad 曾被折成两行）
    // flex:0 0 auto + 内容测宽：titlebar 是 flex row，仅声明 shrink:0 时 taffy 仍可能
    // 在父级空间计算阶段给出过窄可用宽 → cosmo 按窄宽折行。basis:Auto 明确「按内容」。
    if has("title") {
        s.flex_shrink = Some(0.0);
        s.flex_grow = Some(0.0);
        s.flex_basis = Some(Dim::Auto);
    }
    // .mi-shortcut/.mi-label（右键菜单行内部，ContextMenu.vue 仍在用）
    if has("mi-label") {
        s.flex_grow = Some(1.0);
    }
    if has("mi-shortcut") {
        s.flex_shrink = Some(0.0);
        s.margin.left = 24.0;
        s.color = rgb(p.text2);
    }
    if has("mi-check") {
        s.width = Some(Dim::Px(16.0));
        s.margin.right = 8.0;
        s.flex_shrink = Some(0.0);
    }
    if has("statusbar") {
        s.width = Some(Dim::Percent(1.0));
        s.flex_direction = Some(FlexDir::Row);
        s.align_items = Some(ItemsAlign::Center);
        s.height = Some(Dim::Px(24.0));
        s.flex_shrink = Some(0.0);
        s.padding = edges(0.0, 10.0, 0.0, 10.0);
        s.gap = [0.0, 14.0];
        s.background = rgb(p.chrome);
        s.color = rgb(p.text2);
        s.font_size = Some(11.0);
    }
    if has("sb-spacer") {
        s.flex_grow = Some(1.0);
    }
    if has("tabbar") || has("tab-strip") {
        s.width = Some(Dim::Percent(1.0));
        s.flex_direction = Some(FlexDir::Row);
        s.align_items = Some(ItemsAlign::FlexEnd);
        s.flex_shrink = Some(0.0);
        s.background = rgb(p.chrome);
    }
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
    // R2：设置面板表单行（styles.css .field-row{display:flex;align-items:center;
    // gap:12px;padding:6px 0}；.field-row>label{width:64px;flex-shrink:0}）
    if has("field-row") {
        s.flex_direction = Some(FlexDir::Row);
        s.align_items = Some(ItemsAlign::Center);
        s.gap = [0.0, 12.0];
        s.padding = edges(6.0, 0.0, 6.0, 0.0);
    }
    if has("hint") {
        s.color = rgb(p.text2);
        s.font_size = Some(11.0);
    }
    // 设置面板内的 <select> / <input>（.modal select / input[type=number]）
    if tag == "select" || tag == "option" {
        s.flex_shrink = Some(0.0);
    }
    if tag == "input" || tag == "select" {
        s.min_width = Some(Dim::Px(58.0));
    }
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
    if tag == "p" && under("msgbox-text") { s.font_size = Some(13.0); s.color = rgb(p.text2); s.line_height = Some(LineHeight::Px(20.15)); }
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
        s.box_shadow = parse_box_shadow(p.shadow_menu);
    }
    if has("menu-sep") { s.background = rgb(p.border); }
    if has("menu-item") { s.flex_direction = Some(FlexDir::Row); s.color = rgb(p.text); }
    if has("dialog-root") { /* 透明容器：overlay 视口即 ROOT，无需自绘 */ }

    // ---------- R3-B：查找面板（styles.css 623-710 逐条对齐） ----------
    //
    // 为什么必须补：真实 FindPanel 的 class 经 renderer-ops 正确到达控件层，
    // 但 sheet.rs 无对应规则 → taffy 拿不到尺寸 → 面板塌成 18px 高
    //（实证：find_probe #401=0,44 2160x18），画面看起来「什么都没渲染」。
    // 与 R1-F（真实 App.vue 脊柱类）同一类缺口。
    if has("find-panel") {
        // position:absolute;top:8px;right:12px; width:min(620,100%-24px);
        // max-height:100%-16px; flex column; gap:5px; padding:8px; surface 底
        s.width = Some(Dim::Px(620.0));
        s.max_width = Some(Dim::Px((viewport.0 - 24.0).max(0.0)));
        s.max_height = Some(Dim::Px((viewport.1 - 16.0).max(0.0)));
        s.flex_direction = Some(FlexDir::Column);
        s.flex_shrink = Some(0.0);
        s.gap = [5.0, 0.0];
        s.padding = edges(8.0, 8.0, 8.0, 8.0);
        s.background = rgb(p.surface);
        s.border_color = rgb(p.border);
        s.border_width = 1.0;
        s.border_radius = 10.0;
        // 绝对定位右上锚 → align-self:flex-end（控件层无绝对定位的等价表达）
        s.align_self = Some(ItemsAlign::FlexEnd);
    }
    // .find-cond{display:flex;align-items:center;gap:4px;min-width:0}
    if has("find-cond") {
        s.flex_direction = Some(FlexDir::Row);
        s.align_items = Some(ItemsAlign::Center);
        s.gap = [0.0, 4.0];
        s.width = Some(Dim::Percent(1.0));
    }
    // .find-conn{width:50px;height:28px;border} / .find-rule{width:82px;height:28px;border}
    if has("find-conn") {
        s.width = Some(Dim::Px(50.0));
        s.height = Some(Dim::Px(28.0));
        s.flex_shrink = Some(0.0);
        s.border_color = rgb(p.border);
        s.border_width = 1.0;
        s.border_radius = 6.0;
        s.background = rgb(p.chrome);
    }
    if has("find-rule") {
        s.width = Some(Dim::Px(82.0));
        s.height = Some(Dim::Px(28.0));
        s.flex_shrink = Some(0.0);
        s.border_color = rgb(p.border);
        s.border_width = 1.0;
        s.border_radius = 6.0;
        s.background = rgb(p.chrome);
    }
    // .find-field{flex:1;min-width:120px;height:28px;flex row;border}
    if has("find-field") {
        s.flex_grow = Some(1.0);
        s.min_width = Some(Dim::Px(120.0));
        s.height = Some(Dim::Px(28.0));
        s.flex_direction = Some(FlexDir::Row);
        s.align_items = Some(ItemsAlign::Center);
        s.gap = [0.0, 4.0];
        s.padding = edges(0.0, 3.0, 0.0, 7.0);
        s.border_color = rgb(p.border);
        s.border_width = 1.0;
        s.border_radius = 6.0;
        s.background = rgb(p.surface);
    }
    // .find-field .find-glass{width:14px;height:14px;color:var(--text2)}
    if has("find-glass") {
        s.width = Some(Dim::Px(14.0));
        s.height = Some(Dim::Px(14.0));
        s.flex_shrink = Some(0.0);
        s.color = rgb(p.text2);
    }
    // .find-count{color:var(--text2);flex-shrink:0}
    if has("find-count") {
        s.color = rgb(p.text2);
        s.font_size = Some(11.0);
        s.flex_shrink = Some(0.0);
    }
    // .find-inbtn{22x22;居中} / .find-icon-btn{26x26;居中}
    if has("find-inbtn") {
        s.width = Some(Dim::Px(22.0));
        s.height = Some(Dim::Px(22.0));
        s.flex_shrink = Some(0.0);
        s.align_items = Some(ItemsAlign::Center);
        s.justify_content = Some(ContentAlign::Center);
        s.border_radius = 5.0;
        s.color = rgb(p.text2);
    }
    if has("find-icon-btn") {
        s.width = Some(Dim::Px(26.0));
        s.height = Some(Dim::Px(26.0));
        s.flex_shrink = Some(0.0);
        s.align_items = Some(ItemsAlign::Center);
        s.justify_content = Some(ContentAlign::Center);
        s.border_radius = 6.0;
        s.color = rgb(p.text2);
    }
    // .find-field input[type=text]{flex:1;min-width:0;height:100%}
    if tag == "input" && under("find-field") {
        s.flex_grow = Some(1.0);
        s.min_width = Some(Dim::Px(0.0));
        s.height = Some(Dim::Percent(1.0));
    }
    // .find-progress / 进度条（大文件后台扫描进度行，styles.css 后续段）
    if has("find-progress") {
        s.flex_direction = Some(FlexDir::Row);
        s.align_items = Some(ItemsAlign::Center);
        s.gap = [0.0, 8.0];
        s.width = Some(Dim::Percent(1.0));
        s.padding = edges(4.0, 0.0, 4.0, 0.0);
    }
    if has("find-progress-label") {
        s.color = rgb(p.text2);
        s.font_size = Some(11.0);
    }
    if has("find-progress-track") {
        s.flex_grow = Some(1.0);
        s.height = Some(Dim::Px(4.0));
        s.background = rgb(p.border);
        s.border_radius = 2.0;
    }
    if has("find-progress-fill") {
        s.height = Some(Dim::Percent(1.0));
        s.background = rgb(p.accent);
        s.border_radius = 2.0;
    }
    if has("find-status") {
        s.color = rgb(p.text2);
        s.font_size = Some(11.0);
    }

    // ---------- R4：工作区侧栏 + 崩溃恢复横幅（styles.css 793-1050 逐条对齐） ----------
    //
    // 同 R1-F/R3-B 的同一类缺口：真实 WorkspacePane/RecoveryBanner 的 class 经
    // renderer-ops 正确到达控件层，但 sheet.rs 无规则 → taffy 无可用的宽度/方向
    // → 侧栏塌成 0 宽、横幅挤成一行文字。
    // 侧栏宽度 240 是**布局关键值**：editor-cols 是 flex row，缺 width/shrink:0
    // 时侧栏被 flex 压缩到内容宽（文件名宽度），目录树看起来「没有渲染」。
    if has("workspace-pane") {
        s.width = Some(Dim::Px(240.0));
        s.flex_shrink = Some(0.0);
        s.flex_direction = Some(FlexDir::Column);
        s.min_height = Some(Dim::Px(0.0));
        s.background = rgb(p.surface);
        s.border_color = rgb(p.border);
        s.border_edges = edges(0.0, 1.0, 0.0, 0.0);
    }
    // .workspace-head{min-height:35px; padding:0 8px 0 12px; border-bottom; flex row}
    if has("workspace-head") {
        s.flex_direction = Some(FlexDir::Row);
        s.align_items = Some(ItemsAlign::Center);
        s.gap = [0.0, 6.0];
        s.min_height = Some(Dim::Px(35.0));
        s.padding = edges(0.0, 8.0, 0.0, 12.0);
        s.flex_shrink = Some(0.0);
        s.border_color = rgb(p.border);
        s.border_edges = edges(0.0, 0.0, 1.0, 0.0);
    }
    // .workspace-root{flex:1;min-width:0;font-weight:600;ellipsis}
    if has("workspace-root") {
        s.flex_grow = Some(1.0);
        s.min_width = Some(Dim::Px(0.0));
        s.bold = true;
        s.font_size = Some(12.0);
        s.color = rgb(p.text);
    }
    // .workspace-body{flex:1;min-height:0;padding:4px 0}
    if has("workspace-body") {
        s.flex_grow = Some(1.0);
        s.min_height = Some(Dim::Px(0.0));
        s.flex_direction = Some(FlexDir::Column);
        s.padding = edges(4.0, 0.0, 4.0, 0.0);
    }
    // .ws-guide{flex:1;column;居中;gap:14px;padding:0 18px}
    if has("ws-guide") {
        s.flex_grow = Some(1.0);
        s.flex_direction = Some(FlexDir::Column);
        s.align_items = Some(ItemsAlign::Center);
        s.justify_content = Some(ContentAlign::Center);
        s.gap = [14.0, 0.0];
        s.padding = edges(0.0, 18.0, 0.0, 18.0);
    }
    // .ws-guide-text{color:var(--text2);font-size:12px;line-height:1.8}
    if has("ws-guide-text") {
        s.color = rgb(p.text2);
        s.font_size = Some(12.0);
        s.line_height = Some(LineHeight::Px(21.6));
        s.text_align = Some(TextAlign::Center);
    }
    // .ws-node{flex row; align center; gap:4px; min-height:24px; padding-right:8px;
    //          cursor:pointer; ellipsis}——paddingLeft 由组件 inline style 注入
    //          （8 + depth*16），故此处只给右内边距，不覆盖左侧。
    if has("ws-node") {
        s.flex_direction = Some(FlexDir::Row);
        s.align_items = Some(ItemsAlign::Center);
        s.gap = [0.0, 4.0];
        s.min_height = Some(Dim::Px(24.0));
        s.padding = edges(0.0, 8.0, 0.0, 8.0);
        s.flex_shrink = Some(0.0);
        s.color = rgb(p.text);
        s.font_size = Some(12.0);
    }
    // .ws-arrow{width:14px;flex-shrink:0;color:var(--text2);font-size:10px}
    if has("ws-arrow") {
        s.width = Some(Dim::Px(14.0));
        s.flex_shrink = Some(0.0);
        s.color = rgb(p.text2);
        s.font_size = Some(10.0);
    }
    // .file-icon{flex-shrink:0}（svg 的 width/height 来自组件属性，非样式）
    if has("file-icon") {
        s.flex_shrink = Some(0.0);
    }
    // .ws-name{overflow:hidden;text-overflow:ellipsis}
    if has("ws-name") {
        s.flex_grow = Some(1.0);
        s.min_width = Some(Dim::Px(0.0));
    }
    // .ws-status{padding:8px 12px;color:var(--text2);font-size:11px} / .ws-error{color:#d94849}
    if has("ws-status") {
        s.padding = edges(8.0, 12.0, 8.0, 12.0);
        s.color = rgb(p.text2);
        s.font_size = Some(11.0);
    }
    if has("ws-status") && has("ws-error") {
        s.color = rgb("#d94849");
    }
    // .ws-head-gear{width:22px;height:22px;居中;border-radius:5px;color:var(--text2);
    //               background:transparent;font-size:14px}
    if has("ws-head-gear") {
        s.width = Some(Dim::Px(22.0));
        s.height = Some(Dim::Px(22.0));
        s.flex_shrink = Some(0.0);
        s.align_items = Some(ItemsAlign::Center);
        s.justify_content = Some(ContentAlign::Center);
        s.border_radius = 5.0;
        s.color = rgb(p.text2);
        s.font_size = Some(14.0);
    }
    // .tabbar .tab-new{width:28px;height:28px;居中;border-radius:5px;flex-shrink:0;
    //                  color:var(--text2);font-size:15px}——+ / 工作区开关共用
    if has("tab-new") {
        s.width = Some(Dim::Px(28.0));
        s.height = Some(Dim::Px(28.0));
        s.flex_shrink = Some(0.0);
        s.align_items = Some(ItemsAlign::Center);
        s.justify_content = Some(ContentAlign::Center);
        s.border_radius = 5.0;
        s.color = rgb(p.text2);
        s.font_size = Some(15.0);
    }
    // .tabbar .tab-new.ws-toggle{position:relative}——点亮态必须可见（R4：工作区入口
    // 的可发现性由它承担；控件层用色差表达 on 态，不做 ::after 下划线伪元素）
    if has("ws-toggle") {
        s.color = rgb(p.text2);
        if has("on") {
            s.color = rgb(p.text);
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    /// R1-F 回归：真实 App.vue 的布局脊柱必须解析出 flex 语义。
    /// 未登记 = taffy 拿不到 flex-direction/尺寸 → 整壳退化成线性堆叠
    /// （R1-E 出图实证：菜单/窗控/空态/状态栏全挤一行）。
    #[test]
    fn app_shell_spine_resolves_flex() {
        let vp = (1080.0_f32, 720.0_f32);

        // .app-shell：纵向 + 撑满
        let s = resolve("div", &["app-shell"], &[], false, ThemeKind::Dark, vp);
        assert_eq!(s.flex_direction, Some(FlexDir::Column), "app-shell 应纵向");
        assert_eq!(s.height, Some(Dim::Percent(1.0)), "app-shell 应撑满高");

        // .titlebar：横向 + 44px + surface 底
        let s = resolve("header", &["titlebar"], &["app-shell"], false, ThemeKind::Dark, vp);
        assert_eq!(s.flex_direction, Some(FlexDir::Row), "titlebar 应横向");
        assert_eq!(s.min_height, Some(Dim::Px(44.0)), "titlebar 应 44px 高");
        assert_eq!(s.flex_shrink, Some(0.0), "titlebar 不应被压缩");

        // .app-body：吸收剩余高度
        let s = resolve("div", &["app-body"], &["app-shell"], false, ThemeKind::Dark, vp);
        assert_eq!(s.flex_grow, Some(1.0), "app-body 应吸收剩余高");
        assert_eq!(s.flex_direction, Some(FlexDir::Row));

        // .editor-area / .editor-stack / .editor-split：纵向链
        for cls in ["editor-area", "editor-stack", "editor-split"] {
            let s = resolve("div", &[cls], &[], false, ThemeKind::Dark, vp);
            assert_eq!(s.flex_grow, Some(1.0), "{cls} 应吸收剩余");
        }
        let s = resolve("div", &["editor-split"], &[], false, ThemeKind::Dark, vp);
        assert_eq!(s.flex_direction, Some(FlexDir::Row), "editor-split 应横向");

        // .statusbar：24px + 底部不压缩
        let s = resolve("footer", &["statusbar"], &[], false, ThemeKind::Dark, vp);
        assert_eq!(s.height, Some(Dim::Px(24.0)), "statusbar 应 24px");
        assert_eq!(s.flex_shrink, Some(0.0));

        // .sb-spacer 吸收剩余宽（右侧行列靠右）
        let s = resolve("span", &["sb-spacer"], &["statusbar"], false, ThemeKind::Dark, vp);
        assert_eq!(s.flex_grow, Some(1.0), "sb-spacer 应吸收剩余宽");
    }

    /// 窗控按钮：无 class 的裸 <button> 在 .window-controls 下应有 46px 宽
    /// （styles.css：.window-controls button{width:46px}）
    #[test]
    fn window_control_buttons_have_width() {
        let s = resolve(
            "button",
            &[],
            &["window-controls"],
            false,
            ThemeKind::Dark,
            (1080.0, 720.0),
        );
        assert_eq!(s.width, Some(Dim::Px(46.0)), "窗控按钮应 46px 宽");
        assert_eq!(s.flex_shrink, Some(0.0));
    }

    /// R4 回归：工作区侧栏必须解析出**固定 240 宽 + 不收缩 + 纵向**——三者缺一，
    /// editor-cols（flex row）就会把侧栏压成内容宽，目录树看起来「没渲染」。
    #[test]
    fn workspace_pane_resolves_fixed_width_and_column() {
        let vp = (1920.0_f32, 1080.0_f32);

        let s = resolve("aside", &["workspace-pane"], &["editor-cols"], false, ThemeKind::Dark, vp);
        assert_eq!(s.width, Some(Dim::Px(240.0)), "侧栏应固定 240 宽");
        assert_eq!(s.flex_shrink, Some(0.0), "侧栏不得被压缩");
        assert_eq!(s.flex_direction, Some(FlexDir::Column));
        assert_eq!(s.border_edges.right, 1.0, "右侧分隔线");

        // 头部 35px 且不压缩（与 tabbar-row 对齐）
        let s = resolve("div", &["workspace-head"], &["workspace-pane"], false, ThemeKind::Dark, vp);
        assert_eq!(s.flex_direction, Some(FlexDir::Row));
        assert_eq!(s.min_height, Some(Dim::Px(35.0)));
        assert_eq!(s.flex_shrink, Some(0.0));

        // 空态引导：纵向 + 撑开 + 居中
        let s = resolve("div", &["ws-guide"], &["workspace-pane"], false, ThemeKind::Dark, vp);
        assert_eq!(s.flex_grow, Some(1.0));
        assert_eq!(s.flex_direction, Some(FlexDir::Column));
        assert_eq!(s.justify_content, Some(ContentAlign::Center));

        // 目录行：24px 行高 + 纵向居中 + 不压缩（扁平化行数组逐行铺）
        let s = resolve("div", &["ws-node", "ws-dir"], &["workspace-body"], false, ThemeKind::Dark, vp);
        assert_eq!(s.min_height, Some(Dim::Px(24.0)));
        assert_eq!(s.flex_direction, Some(FlexDir::Row));
        assert_eq!(s.align_items, Some(ItemsAlign::Center));

        // 目录箭头固定 14 宽（防名字长短改变缩进）+ 文件图标不收缩
        let s = resolve("span", &["ws-arrow"], &["ws-node"], false, ThemeKind::Dark, vp);
        assert_eq!(s.width, Some(Dim::Px(14.0)));
        assert_eq!(s.flex_shrink, Some(0.0));
        let s = resolve("svg", &["file-icon"], &["ws-node"], false, ThemeKind::Dark, vp);
        assert_eq!(s.flex_shrink, Some(0.0), "图标不得被名字挤走");

        // 状态行与错误态颜色
        let s = resolve("div", &["ws-status"], &["workspace-body"], false, ThemeKind::Dark, vp);
        assert_eq!(s.color, crate::vline::style::parse_color("#98989d"));
        let s = resolve("div", &["ws-status", "ws-error"], &["workspace-body"], false, ThemeKind::Dark, vp);
        assert_eq!(s.color, crate::vline::style::parse_color("#d94849"), "错误态应转红");

        // 头部齿轮 ⚙：22x22 命中区不收缩
        let s = resolve("button", &["ws-head-gear"], &["workspace-head"], false, ThemeKind::Dark, vp);
        assert_eq!(s.width, Some(Dim::Px(22.0)));
        assert_eq!(s.height, Some(Dim::Px(22.0)));
        assert_eq!(s.flex_shrink, Some(0.0));

        // 标签行首开关：矩形 28x28；点亮态换色（工作区入口的可发现性）
        let off = resolve("button", &["tab-new", "icon-btn", "ws-toggle"], &["tabbar"], false, ThemeKind::Dark, vp);
        assert_eq!(off.width, Some(Dim::Px(28.0)));
        assert_eq!(off.height, Some(Dim::Px(28.0)));
        let on = resolve("button", &["tab-new", "icon-btn", "ws-toggle", "on"], &["tabbar"], false, ThemeKind::Dark, vp);
        assert_ne!(on.color, off.color, "点亮态应换色");
    }

    /// R4 回归：崩溃恢复横幅必须撑满宽 + 不收缩（否则被编辑区压扁成 0 高）
    #[test]
    fn recovery_banner_spans_width_and_text_grows() {
        let vp = (1920.0_f32, 1080.0_f32);
        let s = resolve("div", &["recovery-banner"], &["editor-main"], false, ThemeKind::Dark, vp);
        assert_eq!(s.width, Some(Dim::Percent(1.0)));
        assert_eq!(s.flex_shrink, Some(0.0));
        assert_eq!(s.align_items, Some(ItemsAlign::Center));
        assert_eq!(s.background, crate::vline::style::parse_color("#fff3cd"));

        // 文案吸收剩余宽 → 两个按钮靠右且不被压缩
        let s = resolve("span", &["recovery-text"], &["recovery-banner"], false, ThemeKind::Dark, vp);
        assert_eq!(s.flex_grow, Some(1.0));
        assert_eq!(s.min_width, Some(Dim::Px(0.0)));
    }

    /// 热修 §7 回归：宿主清屏色必须与 ROOT quad 的底色同源。
    /// 两处各写一份常量的现场是「首屏底部一条与界面不符的色带」——清屏色是
    /// 深色而 chrome 是浅色时，任何「只清了屏还没画内容」的帧都会露馅。
    #[test]
    fn chrome_background_matches_root_quad_and_is_never_black() {
        for kind in [ThemeKind::Light, ThemeKind::Dark, ThemeKind::Green] {
            let bg = chrome_background(kind);
            let root = resolve("ROOT", &[], &[], false, kind, (1080.0, 720.0));
            assert_eq!(root.background, Some(bg), "清屏色必须等于 ROOT 底色");
            assert_eq!(bg[3], 1.0, "底色必须不透明");
            assert!(bg.iter().any(|c| *c > 0.01), "缺省态不得是纯黑");
        }
        assert_eq!(Some(chrome_background(ThemeKind::Light)), parse_color("#f5f5f7"));
        assert_eq!(Some(chrome_background(ThemeKind::Green)), parse_color("#cfedd4"));
    }

    /// §14 血训：宿主合成浮层的投影要和 CSS 令牌**同源**。`.menu-popup` 在
    /// `ui/src` 里没有规则（菜单下拉是宿主自绘），值只能手抄进本文件；
    /// 规则表是 `build.rs` 用 SDK `crabpad-stylec` 从 `ui/src` 现编的（`AUTHOR_TABLE`），
    /// 这里直接读它比对——产品改 `--shadow-menu` 而 sheet.rs 忘了跟，当场红。
    #[test]
    fn menu_popup_shadow_matches_the_css_token() {
        let tbl = crate::vline::AUTHOR_TABLE;
        for (kind, attr) in [
            (ThemeKind::Light, None),
            (ThemeKind::Dark, Some("data-theme='dark'")),
            (ThemeKind::Green, Some("data-theme='green'")),
        ] {
            let row = tbl
                .lines()
                .filter(|l| l.contains(",,,,:root,,"))
                .find(|l| match attr {
                    None => !l.contains("data-theme"),
                    Some(a) => l.contains(a),
                })
                .unwrap_or_else(|| panic!("tbl 缺少 {kind:?} 的 :root 行"));
            let token = row
                .split('\t')
                .collect::<Vec<_>>()
                .windows(2)
                .find(|w| w[0] == "--shadow-menu")
                .map(|w| w[1].to_string())
                .unwrap_or_else(|| panic!("{kind:?} 的 :root 行没有 --shadow-menu"));
            let css = parse_box_shadow(&token);
            // 2026-10-31 菜单批：light/green 令牌改为三层（1px 定义环 + 贴合层 +
            // 悬浮层，白面板叠浅灰底上单层 α0.14 不可见）；dark 保持单层 0.5。
            // 层数下限 1 即可——锁的本意是「sheet 与 CSS 令牌不脱节」，层数随设计。
            assert!(
                !css.is_empty(),
                "CSS 令牌至少一条阴影：{token}"
            );
            let s = resolve("div", &["menu-popup"], &[], false, kind, (1080.0, 720.0));
            assert_eq!(
                s.box_shadow, css,
                "{kind:?} 的 .menu-popup 投影与 --shadow-menu 脱节（令牌 = {token}）"
            );
        }
    }

    #[test]
    fn product_embedded_table_parses_all_rules() {
        let s = super::super::product_stylesheet();
        assert!(s.len() > 600, "规则表应有数百条，实际 {}", s.len());
        assert!(!s.is_empty());
    }

    #[test]
    fn product_three_themes_resolve_distinctly() {
        let s = super::super::product_stylesheet();
        let light = s.theme_vars("light");
        let dark = s.theme_vars("dark");
        let green = s.theme_vars("green");
        assert_eq!(light.get("--surface").map(String::as_str), Some("#ffffff"));
        assert_eq!(dark.get("--surface").map(String::as_str), Some("#252528"));
        assert_eq!(green.get("--surface").map(String::as_str), Some("#c7edcc"));
        assert_ne!(light.get("--surface"), dark.get("--surface"));
        assert!(light.contains_key("--ui-font-size"));
        assert!(dark.contains_key("--ui-font-size"));
    }

    #[test]
    fn real_sheet_covers_previously_unimplemented_classes() {
        let s = super::super::product_stylesheet();
        for cls in [
            "tab", "tabbar-actions", "preview-toggle", "mm-capsule",
            "stepper", "keycap", "print-root",
            "preview-body", "mm-result-md", "sif-bar", "mh-phase-text", "mh-phase-dot",
        ] {
            let n = s.class_decl_count(cls);
            assert!(n > 0, "class `{cls}` 在规则表里应有声明，实际 0 条");
        }
    }

    #[test]
    fn real_sheet_rule_effectiveness_meets_target() {
        let s = super::super::product_stylesheet();
        let (ok, total) = s.rule_effectiveness();
        assert!(
            ok * 100 >= total * 95,
            "规则生效率 {ok}/{total} = {:.1}% < 95%；未认识属性: {:?}",
            ok as f32 * 100.0 / total as f32,
            s.unsupported_props()
        );
    }

    #[test]
    fn real_sheet_matches_child_combinator_over_ancestor_chain() {
        let s = super::super::product_stylesheet();
        let vars = s.theme_vars("dark");
        let path = [
            crabpad_runtime::vline::Key::new("div", &["app-shell"]),
            crabpad_runtime::vline::Key::new("div", &["titlebar"]),
        ];
        let mut st = Style::default();
        let n = s.apply_path_filtered(&vars, &path, &mut st);
        assert!(n > 0, "titlebar 应命中样式（真表内存在 .app-shell .titlebar 类规则）");
    }

    #[test]
    fn product_sheet_resolves_danger_button_class() {
        let raw = [
            "c\x1f1\x1fROOT",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1fbutton",
            "s\x1f2\x1f确定",
            "p\x1f2\x1fclass\x1fbtn danger",
        ]
        .join("\x1e");
        let mut tree = super::super::product_tree();
        tree.replay(&crabpad_runtime::vline::parse_ops(&raw));
        tree.resolve_native_styles(ThemeKind::Dark, 960.0, 560.0);
        let button = tree.get(2).expect("button");
        assert_eq!(button.style.background, Some([1.0, 59.0 / 255.0, 48.0 / 255.0, 1.0]));
        assert_eq!(button.style.color, Some([1.0, 1.0, 1.0, 1.0]));
        assert_eq!(button.style.min_height, Some(Dim::Px(26.0)));
        assert_eq!(button.style.border_radius, 6.0);
    }

    #[test]
    fn product_about_table_columns_and_narrow_modal_remain_within_viewport() {
        let raw = [
            "c\x1f1\x1fROOT", "c\x1f2\x1fdiv", "i\x1f2\x1f1\x1f-", "p\x1f2\x1fclass\x1fmodal-overlay",
            "c\x1f3\x1fdiv", "i\x1f3\x1f2\x1f-", "p\x1f3\x1fclass\x1fmodal modal-about",
            "c\x1f4\x1fdiv", "i\x1f4\x1f3\x1f-", "p\x1f4\x1fclass\x1fmodal-body",
            "i\x1f5\x1f4\x1f-", "c\x1f5\x1ftable", "p\x1f5\x1fclass\x1fabout-mem-table",
            "i\x1f6\x1f5\x1f-", "c\x1f6\x1ftbody",
            "i\x1f7\x1f6\x1f-", "c\x1f7\x1ftr",
            "i\x1f8\x1f7\x1f-", "c\x1f8\x1ftd", "s\x1f8\x1f主进程",
            "i\x1f9\x1f7\x1f-", "c\x1f9\x1ftd", "p\x1f9\x1fclass\x1fnum", "s\x1f9\x1f123 MB",
            "i\x1f10\x1f7\x1f-", "c\x1f10\x1ftd", "p\x1f10\x1fclass\x1fnum", "s\x1f10\x1f40 MB",
        ].join("\x1e");
        let mut tree = super::super::product_tree();
        tree.replay(&crabpad_runtime::vline::parse_ops(&raw));
        tree.resolve_native_styles(ThemeKind::Light, 360.0, 400.0);
        let layout = crabpad_runtime::vline::VLayout::build(&tree, 360.0, 400.0).unwrap();
        let dialog = layout.rects[&3];
        assert!(dialog.w <= 312.0 && dialog.x >= 0.0 && dialog.x + dialog.w <= 360.0, "{dialog:?}");
        let columns = [layout.rects[&8], layout.rects[&9], layout.rects[&10]];
        assert!(columns.iter().all(|col| col.w > 0.0));
        assert!(columns[0].x + columns[0].w <= columns[1].x + 1.0 && columns[1].x + columns[1].w <= columns[2].x + 1.0, "{columns:?}");
        assert!(columns[2].x + columns[2].w <= dialog.x + dialog.w, "{columns:?} {dialog:?}");
    }
}

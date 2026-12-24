//! CrabPad 宿主接线：共享 Vue 原生运行时 + 编辑内核与插件服务。
use std::path::Path;

pub mod host;
pub mod product_sheet;
#[cfg(test)]
mod tests;
pub use crabpad_runtime::vline::{cssrules, layout, paint, style, svg, tree};
pub use product_sheet as sheet;
pub use crabpad_runtime::vline::{AbsRect, Key, Painted, Style, StyleSet, StyleSheet, TextDraw, Tree, VLayout, parse_ops};
pub use host::VlineHost;

/// 产品唯一的 CSS 规则表：`ui/src` 由 SDK `crabpad-stylec` 同源编译，编译期落进
/// OUT_DIR（见 `build.rs`）。运行时优先吃包内 `author.tbl`（同一次编译的产物），
/// 没有包时才回落到这份编译期表——两处同源，不存在第三份签入副本。
pub const AUTHOR_TABLE: &str = include_str!(concat!(env!("OUT_DIR"), "/author.tbl"));

pub fn product_stylesheet() -> &'static StyleSheet {
    static S: std::sync::OnceLock<StyleSheet> = std::sync::OnceLock::new();
    S.get_or_init(|| {
        let external = crate::appshell::bundle_candidates("author.tbl")
            .into_iter()
            .find_map(|path| std::fs::read_to_string(path).ok())
            .filter(|raw| !raw.trim().is_empty());
        StyleSheet::parse(external.as_deref().unwrap_or(AUTHOR_TABLE))
    })
}

pub fn product_style_set() -> StyleSet {
    static SET: std::sync::OnceLock<StyleSet> = std::sync::OnceLock::new();
    SET.get_or_init(|| {
        StyleSet::with_sheets(
            std::sync::Arc::new(StyleSheet::default()),
            StyleSheet::naive_arc(),
            std::sync::Arc::new(product_stylesheet().clone()),
            std::sync::Arc::new(StyleSheet::default()),
        )
        .with_fallback(product_sheet::resolve)
        .with_scoped_components(true)
    })
    .clone()
}

pub fn product_tree() -> Tree {
    Tree::with_resources(
        product_style_set(),
        crabpad_runtime::render::image::legacy_context().clone(),
    )
}

type RuntimeApp = crabpad_runtime::vline::VlineApp<VlineHost>;

pub struct VlineApp {
    app: RuntimeApp,
}

impl std::ops::Deref for VlineApp {
    type Target = RuntimeApp;
    fn deref(&self) -> &Self::Target { &self.app }
}

impl std::ops::DerefMut for VlineApp {
    fn deref_mut(&mut self) -> &mut Self::Target { &mut self.app }
}

impl VlineApp {
    pub fn new(bundle: &Path) -> Self { Self::new_scene(bundle, None, None) }

    pub fn new_scene(bundle: &Path, component: Option<&str>, props_json: Option<&str>) -> Self {
        Self::mounted(VlineHost::new_with(bundle, component, props_json))
    }

    pub fn from_source(bundle: &str, component: Option<&str>, props_json: Option<&str>) -> Self {
        Self::mounted(VlineHost::from_source(bundle, component, props_json))
    }

    pub fn new_scene_with_clock(bundle: &Path, component: Option<&str>, props_json: Option<&str>,
        clock: crabpad_runtime::vline::host::FrameClock) -> Self {
        let host = VlineHost::new_no_mount_with_clock(bundle, clock);
        host.mount("mount", component.unwrap_or(""), props_json.unwrap_or(""));
        Self::mounted(host)
    }

    pub fn from_source_with_clock(bundle: &str, component: Option<&str>, props_json: Option<&str>,
        clock: crabpad_runtime::vline::host::FrameClock) -> Self {
        let host = VlineHost::from_source_with_clock(bundle, clock);
        host.mount("mount", component.unwrap_or(""), props_json.unwrap_or(""));
        Self::mounted(host)
    }

    fn mounted(host: VlineHost) -> Self {
        Self { app: RuntimeApp::mounted(host, product_tree()) }
    }

    pub fn new_overlay(bundle: &Path, component: &str, props_json: &str) -> Self {
        Self::mounted(VlineHost::new_overlay_entry(bundle, "mountOverlay", component, props_json))
    }

    pub fn kernel(&self) -> std::rc::Rc<std::cell::RefCell<crate::edit::KernelBridge>> {
        self.app.host().kernel()
    }

    pub(crate) fn install_asset_reader(&mut self, plugins: std::rc::Rc<crate::plugins::PluginRegistry>) {
        self.app.host().install_asset_reader(plugins);
    }

    pub fn layout_dump(&self, layout: &VLayout) -> String {
        let mut parts = Vec::new();
        for class in [
            "app-shell", "titlebar", "title", "menubar", "menu-title", "app-body", "editor-area", "main-area", "statusbar",
            "tabbar-row", "tabbar", "tab", "modal-overlay", "modal", "modal-body", "modal-footer", "field-row", "find-panel",
            "boot-veil", "boot-lockup", "boot-mark",
        ] {
            if let Some(rect) = self.tree().find_by_class(class).and_then(|id| layout.rects.get(&id)) {
                parts.push(format!("{class}={:.0},{:.0} {:.0}x{:.0}", rect.x, rect.y, rect.w, rect.h));
            }
        }
        for id in self.tree().node_ids_with_class("title") {
            if let Some(rect) = layout.rects.get(&id) {
                parts.push(format!("title#{id}='{}' rect={:.0}x{:.0}", self.tree().node_text(id), rect.w, rect.h));
            }
        }
        parts.join(" | ")
    }

    #[cfg(test)]
    pub fn host_mut_for_test(&mut self) -> &mut VlineHost { self.app.host_mut() }
}

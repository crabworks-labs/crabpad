//! Product adapter for the shared component runtime. Editor/plugin services stay here.
use std::path::Path;

pub mod host;
#[cfg(test)]
mod tests;
pub use crabpad_runtime::vline::{cssrules, layout, paint, style, svg, tree};
pub use crabpad_runtime::vline::product_sheet as sheet;
pub use crabpad_runtime::vline::{AbsRect, Key, Painted, Style, StyleSet, StyleSheet, TextDraw, Tree, VLayout, parse_ops};
pub use host::VlineHost;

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
        Self { app: RuntimeApp::mounted(host, Tree::product()) }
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

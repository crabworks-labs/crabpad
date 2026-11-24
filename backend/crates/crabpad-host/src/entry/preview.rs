//! 组件活窗口，命中与绘制消费同一份收敛快照。
mod window;
#[cfg(test)]
mod tests;
use super::*;

pub(super) fn normalize_vline_component(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "about" | "aboutdialog" => Some("AboutDialog"),
        "mbox" | "messagebox" | "message-box" => Some("MessageBox"),
        "banner" | "recoverybanner" | "recovery-banner" => Some("RecoveryBanner"),
        "fileicon" | "file-icon" | "icon" => Some("FileIcon"),
        "scaffold" | "scaffoldapp" => Some("ScaffoldApp"),
        _ => None,
    }
}

pub(super) fn preview_timer_wait(raw: &str) -> Option<std::time::Duration> {
    let ms: f64 = raw.trim().parse().ok()?;
    (ms.is_finite() && ms >= 0.0).then(|| {
        std::time::Duration::from_millis(ms.ceil().clamp(1.0, 2147483647.0) as u64)
    })
}

pub(super) struct VlineWindowApp {
    component: Option<String>,
    window: Option<std::sync::Arc<Window>>,
    renderer: Option<Renderer>,
    font: Option<FontSystem>,
    swash: Option<SwashCache>,
    app: Option<VlineApp>,
    layout: Option<VLayout>,
    hit_tree: Option<crate::vline::Tree>,
    last_mouse: [f32; 2],
    img_due: std::sync::Arc<std::sync::atomic::AtomicBool>,
    img_loader: Option<crate::render::ImageLoader>,
    animation_visible: bool,
    animation_visibility: crate::render::image::AnimationVisibility,
}

impl VlineWindowApp {
    pub(super) fn new(component: Option<&str>) -> Self {
        Self {
            component: component.map(|s| s.to_string()),
            window: None, renderer: None, font: None, swash: None, app: None,
            layout: None, hit_tree: None, last_mouse: [0.0; 2],
            img_due: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            img_loader: None, animation_visible: true, animation_visibility: Default::default(),
        }
    }

    fn window_title(&self) -> &str {
        match self.component.as_deref() {
            Some("MessageBox") => "MessageBox 弹窗 — CrabPad V 线",
            Some("AboutDialog") => "关于 CrabPad — V 线",
            Some("RecoveryBanner") => "恢复横幅 — CrabPad V 线",
            Some("FileIcon") => "文件图标 — CrabPad V 线",
            Some("ScaffoldApp") => "CrabPad component scaffold",
            Some(_) | None => "CrabPad V 线控件工具包",
        }
    }

    fn ensure_ready(&mut self) {
        if self.app.is_some() { return; }
        if let Some(ref comp) = self.component {
            let props = (comp == "FileIcon").then_some(r#"{"name":"main.ts","size":16}"#);
            let mut app = new_preview_scene(Some(comp), props);
            if comp == "MessageBox" { app.call_void("openConfirm"); }
            self.app = Some(app);
        } else {
            let bundle = find_vline_bundle();
            self.app = Some(VlineApp::new(&bundle));
        }
        self.rebuild_scene();
    }

    fn pump_preview_timers(&mut self) -> bool {
        let changed = self.app.as_mut().filter(|app| app.has_pump_timers())
            .is_some_and(|app| app.pump_timers() > 0);
        if changed { self.rebuild_scene(); }
        changed
    }

    fn css_animation_due(&self, now: std::time::Instant) -> bool {
        self.animation_visible && self.app.as_ref().and_then(|app| app.css_deadline()).is_some_and(|deadline| deadline <= now)
    }

    fn image_animation_due(&self, now: std::time::Instant) -> bool {
        self.animation_visible && self.app.as_ref().and_then(|app| app.tree().images.animation_deadline()).is_some_and(|deadline| deadline <= now)
    }

    fn set_animation_visible(&mut self, visible: bool) {
        self.animation_visible = visible;
        let now = std::time::Instant::now();
        if let Some(app) = &self.app { app.set_animation_visible(visible, now); }
        if !visible {
            if let Some(app) = &self.app { app.tree().images.present_at(&[], Some(now)); }
        } else {
            self.rebuild_scene();
            if let Some(window) = &self.window { window.request_redraw(); }
        }
    }

    fn rebuild_scene(&mut self) {
        if !self.animation_visible { return; }
        let Some(ref mut app) = self.app else { return };
        let Some(ref mut r) = self.renderer else { return };
        let Some(ref mut font) = self.font else { return };
        let Some(ref mut swash) = self.swash else { return };
        let (w, h) = r.size();
        let now = std::time::Instant::now();
        let (tree, layout) = match settle_vline_scaled_at(app, font, w as f32, h as f32, 1.0, Some(now)) {
            Ok(snapshot) => snapshot,
            Err(e) => {
                self.layout = None;
                self.hit_tree = None;
                eprintln!("vline-window: FAIL({e}) frame={w}x{h}");
                r.set_draw_order(Vec::new());
                return;
            }
        };
        let painted = vpaint(&tree, &layout, font);
        self.layout = Some(layout);
        self.hit_tree = Some(tree);
        let reqs = crate::render::take_requests();
        if !reqs.is_empty() {
            if let Some(loader) = &self.img_loader { loader.submit(&reqs); }
        }
        let mut scene = Scene::new(font);
        scene.set_background(&painted.quads);
        scene.set_shadows(&painted.shadows);
        let specs: Vec<LineSpec> = painted.texts.iter().map(|td| LineSpec {
            text: &td.text, origin: td.origin, color: td.color, spans: &[], font_size: td.font_size,
            line_height: td.line_height, weight: if td.bold { Weight::BOLD } else { Weight::NORMAL },
            family: &td.family, shaped: td.shaped.as_ref(),
        }).collect();
        scene.set_lines(&r.queue, font, swash, &mut r.atlas, &specs);
        let order = painted.order.iter().map(|op| match *op {
            PaintOp::Quad(i) => SceneDraw::Quad(i),
            PaintOp::Shadow(i) => SceneDraw::Shadow(i),
            PaintOp::PushOpacity(alpha) => SceneDraw::PushOpacity(alpha), PaintOp::PopOpacity => SceneDraw::PopOpacity,
            PaintOp::PushTransform(matrix) => SceneDraw::PushTransform(matrix), PaintOp::PopTransform => SceneDraw::PopTransform,
            PaintOp::PushRoundedClip(clip) => SceneDraw::PushRoundedClip(clip), PaintOp::PopRoundedClip => SceneDraw::PopRoundedClip,
            PaintOp::Text(i) => SceneDraw::Text(i),
            PaintOp::Image(i) => SceneDraw::Image(i),
            PaintOp::Clip(c) => SceneDraw::Clip(c),
        }).collect::<Vec<_>>();
        let rects = painted.images.iter().map(|image| image.rect).collect::<Vec<_>>();
        let visible = crate::render::image_visibility(&order, &rects, (w, h)).expect("image visibility");
        let sources = painted.images.iter().zip(&visible).map(|(image, visible)| if *visible { image.src.as_str() } else { "" }).collect::<Vec<_>>();
        let frames = app.tree().images.present_at(&sources, Some(now));
        let ispecs = painted.images.iter().zip(&frames).map(|(image, frame)| ImageSpec {
            key: &frame.key, rect: image.rect, alpha: image.alpha, asset: frame.asset.as_deref(),
        }).collect::<Vec<_>>();
        scene.set_images(&r.queue, &mut r.images, &ispecs);
        r.upload(&mut scene);
        r.set_draw_order(order);
    }
}

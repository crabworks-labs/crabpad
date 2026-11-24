//! 组件窗口事件与动画截止时间调度。
use super::*;

impl ApplicationHandler for VlineWindowApp {
    fn new_events(&mut self, _el: &ActiveEventLoop, cause: StartCause) {
        if self.animation_visible && matches!(cause, StartCause::ResumeTimeReached { .. }) {
            let changed = self.pump_preview_timers();
            let now = std::time::Instant::now();
            let animated = self.image_animation_due(now) || self.css_animation_due(now);
            if animated { self.rebuild_scene(); }
            if changed || animated {
                if let Some(window) = &self.window { window.request_redraw(); }
            }
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let wait = self.app.as_ref().filter(|app| app.has_pump_timers())
            .and_then(|app| preview_timer_wait(&app.timer_wait_ms()));
        let now = std::time::Instant::now();
        let timer = wait.map(|wait| now + wait);
        let image = self.app.as_ref().and_then(|app| app.tree().images.animation_deadline());
        let css = self.app.as_ref().and_then(|app| app.css_deadline());
        let deadline = self.animation_visible.then(|| timer.into_iter().chain(image).chain(css).min()).flatten();
        el.set_control_flow(deadline.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn resumed(&mut self, el: &ActiveEventLoop) {
        if let Some(window) = &self.window {
            window.request_redraw();
            return;
        }
        let window = std::sync::Arc::new(
            el.create_window(
                Window::default_attributes()
                    .with_inner_size(winit::dpi::PhysicalSize::new(1000, 700))
                    .with_title(self.window_title()),
            ).expect("vline window"),
        );
        let mut renderer = Renderer::new_windowed(window.clone());
        renderer.set_clear([0.063, 0.086, 0.094, 1.0]);
        let mut font = FontSystem::new();
        load_bundled_fonts(&mut font);
        self.renderer = Some(renderer);
        self.font = Some(font);
        self.swash = Some(SwashCache::new());
        self.img_loader = Some(crate::render::ImageLoader::spawn_with(window.clone(), self.img_due.clone()));
        window.request_redraw();
        self.window = Some(window);
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if self.window.as_ref().is_none_or(|window| window.id() != id) { return; }
        match event {
            WindowEvent::CloseRequested => {
                if let Some(app) = self.app.take() { app.unmount(); }
                el.exit();
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => {
                self.ensure_ready();
                let Some(ref tree) = self.hit_tree else { return };
                let Some(ref layout) = self.layout else { return };
                let (mx, my) = (self.last_mouse[0], self.last_mouse[1]);
                if let Some(id) = layout.hit_test(tree, mx, my) {
                    if let Some(ref mut app) = self.app {
                        let changed = app.tap_press(id, mx, my).unwrap_or(0);
                        if changed > 0 {
                            self.rebuild_scene();
                            if let Some(ref w) = self.window { w.request_redraw(); }
                        }
                    }
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.last_mouse = [position.x as f32, position.y as f32];
            }
            WindowEvent::RedrawRequested => {
                if !self.animation_visible { return; }
                if self.window.as_ref().is_some_and(|w| {
                    let size = w.inner_size();
                    size.width == 0 || size.height == 0
                }) { return; }
                self.ensure_ready();
                self.pump_preview_timers();
                if self.img_due.swap(false, std::sync::atomic::Ordering::AcqRel)
                    || self.image_animation_due(std::time::Instant::now())
                    || self.css_animation_due(std::time::Instant::now()) {
                    self.rebuild_scene();
                }
                if let Some(ref mut r) = self.renderer { let _ = r.draw_to_surface(); }
            }
            WindowEvent::Occluded(hidden) => {
                let visible = self.animation_visibility.set_occluded(hidden);
                self.set_animation_visible(visible);
            }
            WindowEvent::Resized(size) => {
                let visible = self.animation_visibility.set_size((size.width, size.height));
                if !visible { self.set_animation_visible(false); }
                if size.width == 0 || size.height == 0 { return; }
                self.animation_visible = visible;
                if let Some(app) = &self.app { app.set_animation_visible(visible, std::time::Instant::now()); }
                if let Some(ref mut r) = self.renderer {
                    r.resize(size.width, size.height);
                    self.rebuild_scene();
                    if let Some(window) = &self.window { window.request_redraw(); }
                }
            }
            _ => {}
        }
    }
}

use std::time::{Duration, Instant};
use crate::vline::Tree;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerKind { Over, Out, Enter, Leave, Move, Down, Up, Click, DoubleClick, ContextMenu, GotCapture, LostCapture, Cancel }

#[derive(Clone, Debug)]
pub struct PointerEvent {
    pub kind: PointerKind,
    pub target: u32,
    pub related: Option<u32>,
    pub button: i32,
    pub buttons: u16,
    pub detail: u32,
}

#[derive(Clone, Copy)]
struct Click { target: u32, at: Instant, position: (f32, f32), count: u32 }

pub struct PointerTracker {
    hover: Option<u32>,
    hover_path: Vec<u32>,
    captured: Option<u32>,
    pressed: Option<u32>,
    down_target: Option<u32>,
    prevent_mouse: bool,
    buttons: u16,
    position: (f32, f32),
    click: Option<Click>,
    double_click: Duration,
    click_distance: f32,
}

impl Default for PointerTracker {
    fn default() -> Self {
        Self { hover: None, hover_path: Vec::new(), captured: None, pressed: None, down_target: None, prevent_mouse: false, buttons: 0,
            position: (0.0, 0.0), click: None, double_click: Duration::from_millis(500), click_distance: 4.0 }
    }
}

fn path_to(tree: &Tree, id: u32) -> Vec<u32> {
    let mut path = Vec::new();
    let mut next = Some(id);
    while let Some(id) = next {
        if path.len() >= tree.nodes.len() || path.contains(&id) { return Vec::new(); }
        let Some(node) = tree.get(id) else { return Vec::new(); };
        path.push(id);
        if Some(id) == tree.root { return path; }
        next = node.parent;
        if !next.and_then(|parent| tree.get(parent)).is_some_and(|parent| parent.children.contains(&id)) { return Vec::new(); }
    }
    Vec::new()
}

impl PointerTracker {
    pub fn hover(&self) -> Option<u32> { self.hover }
    pub fn captured(&self) -> Option<u32> { self.captured }
    pub fn pressed(&self) -> Option<u32> { self.pressed }
    pub fn buttons(&self) -> u16 { self.buttons }
    pub fn mouse_suppressed(&self) -> bool { self.prevent_mouse }
    pub fn prevent_compatibility_mouse(&mut self) { self.prevent_mouse = true; }
    pub fn target(&self, hit: Option<u32>) -> Option<u32> { self.captured.or(hit) }
    pub fn connected(tree: &Tree, id: u32) -> bool { !path_to(tree, id).is_empty() }
    pub fn set_position(&mut self, position: (f32, f32)) { self.position = position; }

    fn click_count(&self, id: u32, now: Instant) -> u32 {
        self.click.filter(|previous| previous.target == id
            && now.saturating_duration_since(previous.at) <= self.double_click
            && (self.position.0 - previous.position.0).abs() <= self.click_distance
            && (self.position.1 - previous.position.1).abs() <= self.click_distance)
            .map_or(1, |previous| previous.count.saturating_add(1))
    }

    fn event(&self, kind: PointerKind, target: u32, related: Option<u32>, button: i32, detail: u32) -> PointerEvent {
        PointerEvent { kind, target, related, button, buttons: self.buttons, detail }
    }

    pub fn move_to(&mut self, tree: &Tree, hit: Option<u32>, position: (f32, f32)) -> Vec<PointerEvent> {
        self.position = position;
        let target = self.target(hit).filter(|id| !path_to(tree, *id).is_empty());
        let mut events = Vec::new();
        if target != self.hover {
            let old = self.hover;
            let path = target.map(|id| path_to(tree, id)).unwrap_or_default();
            if let Some(id) = old { events.push(self.event(PointerKind::Out, id, target, -1, 0)); }
            for &id in &self.hover_path {
                if !path.contains(&id) { events.push(self.event(PointerKind::Leave, id, target, -1, 0)); }
            }
            if let Some(id) = target { events.push(self.event(PointerKind::Over, id, old, -1, 0)); }
            for &id in path.iter().rev() {
                if !self.hover_path.contains(&id) { events.push(self.event(PointerKind::Enter, id, old, -1, 0)); }
            }
            self.hover = target;
            self.hover_path = path;
        }
        if let Some(id) = target { events.push(self.event(PointerKind::Move, id, None, -1, 0)); }
        events
    }

    pub fn press(&mut self, hit: Option<u32>, button: i32, buttons: u16) -> Option<PointerEvent> {
        let first = self.buttons == 0;
        self.buttons = buttons;
        let target = self.target(hit);
        if first { self.prevent_mouse = false; self.down_target = target; }
        if button == 0 { self.pressed = target; }
        target.map(|id| self.event(PointerKind::Down, id, None, button, if button == 0 { self.click_count(id, Instant::now()) } else { 1 }))
    }

    // The single-event API deliberately refuses transfer. The host must dispatch
    // release_capture(old) before accepting capture(new), including re-entrant handlers.
    pub fn capture(&mut self, tree: &Tree, id: u32) -> Option<PointerEvent> {
        if self.buttons == 0 || path_to(tree, id).is_empty() || self.captured.is_some() { return None; }
        self.captured = Some(id);
        Some(self.event(PointerKind::GotCapture, id, None, -1, 0))
    }

    pub fn release_capture(&mut self, id: u32) -> Option<PointerEvent> {
        if self.captured != Some(id) { return None; }
        self.captured = None;
        Some(self.event(PointerKind::LostCapture, id, None, -1, 0))
    }

    // Split release into delivery and defaults: up listeners can remove targets,
    // cancel the gesture, or request capture changes before activation is decided.
    pub fn release_phase(&mut self, tree: &Tree, hit: Option<u32>, button: i32, buttons: u16, now: Instant) -> Option<PointerEvent> {
        self.buttons = buttons;
        let up = self.target(hit).filter(|id| Self::connected(tree, *id))
            .map(|id| self.event(PointerKind::Up, id, None, button, if button == 0 { self.click_count(id, now) } else { 1 }));
        if button == 0 && up.as_ref().is_none_or(|up| self.pressed != Some(up.target)) { self.click = None; }
        if button == 0 && up.is_none() { self.pressed = None; }
        up
    }

    pub fn finish_release(&mut self, tree: &Tree, up: Option<&PointerEvent>, now: Instant) -> Vec<PointerEvent> {
        if up.is_none() && self.buttons == 0 { return self.cancel(); }
        let mut events = Vec::new();
        if let Some(up) = up {
            if Self::connected(tree, up.target) {
                if up.button == 0 && self.pressed == Some(up.target) {
                    self.click = Some(Click { target: up.target, at: now, position: self.position, count: up.detail });
                    events.push(self.event(PointerKind::Click, up.target, None, up.button, up.detail));
                    if up.detail == 2 { events.push(self.event(PointerKind::DoubleClick, up.target, None, up.button, up.detail)); }
                }
                if up.button == 2 { events.push(self.event(PointerKind::ContextMenu, up.target, None, up.button, 0)); }
            }
            if up.button == 0 { self.pressed = None; }
        }
        if self.buttons == 0 {
            self.pressed = None;
            self.down_target = None;
            self.prevent_mouse = false;
            if let Some(id) = self.captured.take() { events.push(self.event(PointerKind::LostCapture, id, None, -1, 0)); }
        }
        events
    }

    pub fn release(&mut self, tree: &Tree, hit: Option<u32>, button: i32, buttons: u16, now: Instant) -> Vec<PointerEvent> {
        let up = self.release_phase(tree, hit, button, buttons, now);
        let mut events: Vec<_> = up.iter().cloned().collect();
        events.extend(self.finish_release(tree, up.as_ref(), now));
        events
    }

    #[track_caller]
    pub fn cancel(&mut self) -> Vec<PointerEvent> {
        if std::env::var("CRABPAD_DIAG_POINTER").ok().as_deref() == Some("1") {
            let caller = std::panic::Location::caller();
            eprintln!("[pointer-diag] cancel cancel_caller={}:{}:{} buttons={} pressed={:?} down_target={:?} captured={:?} hover={:?} position={:?}",
                caller.file(), caller.line(), caller.column(), self.buttons, self.pressed, self.down_target,
                self.captured, self.hover, self.position);
        }
        self.buttons = 0;
        let target = self.captured.or(self.down_target).or(self.pressed);
        self.pressed = None;
        self.down_target = None;
        self.prevent_mouse = false;
        self.click = None;
        let mut events = Vec::new();
        if let Some(id) = target { events.push(self.event(PointerKind::Cancel, id, None, -1, 0)); }
        if let Some(id) = self.captured.take() { events.push(self.event(PointerKind::LostCapture, id, None, -1, 0)); }
        if let Some(id) = self.hover.take() { events.push(self.event(PointerKind::Out, id, None, -1, 0)); }
        for id in std::mem::take(&mut self.hover_path) { events.push(self.event(PointerKind::Leave, id, None, -1, 0)); }
        events
    }

    pub fn reconcile(&mut self, tree: &Tree) -> Vec<PointerEvent> {
        if [self.captured, self.pressed, self.down_target].into_iter().flatten().any(|id| !Self::connected(tree, id)) {
            return self.cancel();
        }
        if self.hover.is_some_and(|id| !Self::connected(tree, id)) { return self.move_to(tree, None, self.position); }
        Vec::new()
    }
}

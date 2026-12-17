use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::Path;

use super::{Tree, VlineHost, parse_ops};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
struct ImageReply {
    id: u32,
    request: u64,
    #[serde(flatten)]
    state: crate::render::image::ImageState,
}

pub struct VlineApp<H = VlineHost> {
    tree: Tree,
    host: H,
    image_replies: HashMap<u32, ImageReply>,
    transitions: RefCell<super::animation::TransitionTimeline>,
    animations: RefCell<super::animation::AnimationTimeline>,
    mounted: Cell<bool>,
    /// 上一次成功送达 JS `setRects` 的几何快照（完全一致时可直接跳过跨 QuickJS 边界调用）。
    last_rects_payload: Option<String>,
}

impl VlineApp<VlineHost> {
    pub fn new(bundle: &Path) -> Self { Self::new_scene(bundle, None, None) }

    pub fn new_scene(bundle: &Path, component: Option<&str>, props: Option<&str>) -> Self {
        Self::mounted(VlineHost::new_with(bundle, component, props), Tree::new())
    }

    pub fn from_source(bundle: &str, component: Option<&str>, props: Option<&str>) -> Self {
        Self::mounted(VlineHost::from_source(bundle, component, props), Tree::new())
    }
}

pub trait HostAccess {
    fn runtime(&self) -> &VlineHost;
}

impl HostAccess for VlineHost {
    fn runtime(&self) -> &VlineHost { self }
}

impl<H: HostAccess> VlineApp<H> {
    pub fn mounted(host: H, mut tree: Tree) -> Self {
        let raw = host.runtime().take();
        let count = tree.replay(&parse_ops(&raw));
        log_ops("mount", &raw, count);
        Self { tree, host, image_replies: HashMap::new(), transitions: RefCell::new(Default::default()), animations: RefCell::new(Default::default()), mounted: Cell::new(true), last_rects_payload: None }
    }

    pub fn host(&self) -> &H { &self.host }
    pub fn host_mut(&mut self) -> &mut H { &mut self.host }
    pub fn tree(&self) -> &Tree { &self.tree }
    pub fn tree_mut(&mut self) -> &mut Tree { &mut self.tree }

    pub fn css_deadline(&self) -> Option<std::time::Instant> {
        self.transitions.borrow().deadline().into_iter()
            .chain(self.animations.borrow().deadline()).min()
    }
    pub fn frame_pending(&self) -> bool {
        self.tree.nodes.iter().flatten().any(|node| node.prop("__nativeTransitionPhase").is_some())
            || self.transitions.borrow().has_finite_motion()
    }

    pub fn set_animation_visible(&self, visible: bool, now: std::time::Instant) {
        self.transitions.borrow_mut().set_visible(visible, now);
        self.animations.borrow_mut().set_visible(visible, now);
    }

    /// Returns callback ops, not applied CSS declarations. Nonzero invalidates
    /// this frame; the caller's bounded compose loop resolves the new tree again.
    pub fn resolve_frame_styles(&mut self, tree: &mut Tree, theme: super::sheet::ThemeKind,
        width: f32, height: f32, scale: f32, overrides: &HashMap<String, String>,
        pointer: super::tree::PointerState, now: Option<std::time::Instant>) -> usize {
        let Some(now) = now.filter(|_| self.mounted.get()) else {
            tree.resolve_native_styles_scaled_vars_state(theme, width, height, scale, overrides, pointer);
            return 0;
        };
        let (transition_events, animation_events) = {
            let (mut timeline, mut animations) = (self.transitions.borrow_mut(), self.animations.borrow_mut());
            tree.resolve_native_styles_scaled_vars_state_at(theme, width, height, scale, overrides, pointer,
                &mut timeline, &mut animations, now);
            (timeline.take_events(), animations.take_events())
        };
        let mut changed = 0;
        for event in &transition_events {
            if !crate::input::PointerTracker::connected(&self.tree, event.id()) { continue; }
            changed += self.deliver_event("transitionEvent", event);
        }
        for event in &animation_events {
            if !crate::input::PointerTracker::connected(&self.tree, event.id()) { continue; }
            changed += self.deliver_event("animationEvent", event);
        }
        changed
    }

    fn deliver_event<E: serde::Serialize>(&mut self, channel: &str, event: &E) -> usize {
        if !self.host.runtime().has_fn(channel) { return 0; }
        let json = match serde_json::to_string(event) { Ok(json) => json, Err(_) => return 0 };
        self.host.runtime().call_str(channel, &json);
        let raw = self.host.runtime().take();
        let count = self.tree.replay(&parse_ops(&raw));
        log_ops(channel, &raw, count);
        count
    }

    pub fn sync(&mut self) -> usize {
        let raw = self.host.runtime().take();
        let count = self.tree.replay(&parse_ops(&raw));
        if count > 0 { self.last_rects_payload = None; }
        log_ops("sync", &raw, count);
        count + self.sync_images()
    }

    /// A bounded UI-thread delivery pass. Callback ops are replayed before any
    /// subsequent layout; callbacks that change src wait for the next pass.
    pub fn sync_images(&mut self) -> usize {
        if !self.mounted.get() || !self.host.runtime().has_fn("imageState") { return 0; }
        let mut pending = self.tree.root.into_iter().collect::<Vec<_>>();
        let mut seen = HashSet::new();
        let mut images = HashSet::new();
        let mut replies = Vec::new();
        while let Some(id) = pending.pop() {
            if !seen.insert(id) { continue; }
            let Some(node) = self.tree.get(id) else { continue };
            pending.extend(node.children.iter().rev().copied());
            if node.tag != "img" { continue; }
            images.insert(id);
            let request = node.prop("__imageRequest").and_then(|value| value.parse::<u64>().ok()).unwrap_or(0);
            let state = self.tree.images.state(node.prop("src").unwrap_or(""));
            let reply = ImageReply { id, request, state };
            if self.image_replies.get(&id) != Some(&reply) { replies.push(reply); }
        }
        self.image_replies.retain(|id, _| images.contains(id));
        if replies.is_empty() { return 0; }
        let mut count = 0;
        for reply in replies {
            // Earlier image listeners may replace or remove this image through
            // Vue's microtask queue. Recheck after replaying each callback.
            let Some(node) = self.tree.get(reply.id).filter(|node| node.tag == "img") else { continue };
            let request = node.prop("__imageRequest").and_then(|value| value.parse::<u64>().ok()).unwrap_or(0);
            if request != reply.request { continue; }
            let state = self.tree.images.state(node.prop("src").unwrap_or(""));
            let reply = ImageReply { state, ..reply };
            if self.image_replies.get(&reply.id) == Some(&reply) { continue; }
            self.image_replies.insert(reply.id, reply.clone());
            self.host.runtime().call_str("imageState", &serde_json::to_string(&[reply]).expect("image metadata JSON"));
            let raw = self.host.runtime().take();
            let applied = self.tree.replay(&parse_ops(&raw));
            log_ops("images", &raw, applied);
            count += applied;
        }
        count
    }

    pub fn tap(&mut self, id: u32, event: &str, x: f32, y: f32) -> usize {
        self.host.runtime().tap(id, event, x, y);
        self.sync()
    }

    pub fn tap_press(&mut self, id: u32, x: f32, y: f32) -> Option<usize> {
        let chain = self.tree.press_chain(id);
        if chain.is_empty() { return None; }
        for event in chain { self.host.runtime().tap(id, event, x, y); }
        Some(self.sync())
    }

    pub fn tap_drag(&mut self, id: u32, event: &str, x: f32, y: f32, ratio: f32) -> usize {
        self.host.runtime().tap_drag(id, event, x, y, ratio);
        self.sync()
    }

    pub fn tap_batch(&mut self, events: &[(u32, &'static str)], x: f32, y: f32) -> usize {
        for (id, event) in events { self.host.runtime().tap(*id, event, x, y); }
        self.sync()
    }

    pub fn take_focus_request(&mut self) -> Option<u32> {
        self.sync();
        self.tree.take_focus_request()
    }

    pub fn call_void(&mut self, name: &str) -> usize {
        self.host.runtime().call_void(name);
        self.sync()
    }

    pub fn call_str(&mut self, name: &str, arg: &str) -> usize {
        self.host.runtime().call_str(name, arg);
        self.sync()
    }

    /// Extends existing geometry feedback with authoritative motion; no new
    /// bridge channel and no authored style values are synthesized in JavaScript.
    ///
    /// 直接拼装 JSON 字符串，避免原先 `rects_json_at` → `serde_json::from_str::<Value>` →
    /// `serde_json::to_string` 的整树二次序列化/反序列化开销。
    pub fn frame_rects_json_at(&self, tree: &Tree, layout: &super::VLayout,
        width: f32, height: f32, dpi: f32, now: Option<std::time::Instant>) -> String {
        use std::fmt::Write as _;
        let mut raw = layout.rects_json_at(width, height, dpi);
        if !raw.ends_with('}') { return raw; }
        raw.pop();
        raw.push_str(",\"frames\":{");
        let scale = if dpi.is_finite() && dpi > 0.0 { dpi } else { 1.0 };
        let (transitions, animations) = (self.transitions.borrow(), self.animations.borrow());
        let mut first = true;
        for &id in layout.rects.keys() {
            let Some(node) = tree.get(id).filter(|node| node.prop("__nativeFrameObserver") == Some("true")) else { continue };
            let transition = now.map(|time| transitions.motion_info(id, time)).unwrap_or_default();
            let animation = now.map(|time| animations.motion_info(id, time)).unwrap_or_default();
            let rect = layout.flow_rect(tree, id).unwrap_or(layout.rects[&id]);
            let transform = node.style.transform.as_ref().and_then(|transform| transform.resolve([rect.w, rect.h])).unwrap_or_default();
            let matrix = layout.transform(id).0;
            if let Ok(entry) = serde_json::to_string(&serde_json::json!({
                "transitions": transition, "animations": animation,
                "box": [rect.x / scale, rect.y / scale, rect.w / scale, rect.h / scale],
                "transform": [matrix[0], matrix[1], matrix[2], matrix[3], matrix[4] / scale, matrix[5] / scale],
                "ownTransform": [transform.0[0], transform.0[1], transform.0[2], transform.0[3], transform.0[4] / scale, transform.0[5] / scale],
            })) {
                if !first { raw.push(','); }
                first = false;
                let _ = write!(&mut raw, "\"{id}\":{entry}");
            }
        }
        raw.push_str("}}");
        raw
    }

    pub fn has_set_rects(&self) -> bool { self.host.runtime().has_fn("setRects") }
    pub fn set_rects(&mut self, json: &str) -> usize {
        if self.last_rects_payload.as_deref() == Some(json) {
            return 0;
        }
        let ops = self.call_str("setRects", json);
        if ops == 0 {
            self.last_rects_payload = Some(json.to_string());
        } else {
            self.last_rects_payload = None;
        }
        ops
    }
    pub fn has_pump_timers(&self) -> bool { self.host.runtime().has_fn("pumpTimers") }
    pub fn pump_timers(&mut self) -> usize { self.call_void("pumpTimers") }
    pub fn timer_wait_ms(&self) -> String { self.host.runtime().call_str_ret("timerWaitMs", "") }
    pub fn call_str_ret(&self, name: &str) -> String { self.host.runtime().call_str_ret(name, "") }

    pub fn try_call_str_ret(&mut self, name: &str) -> Option<String> {
        let result = self.host.runtime().try_call_str_ret(name);
        self.sync();
        result
    }

    pub fn call_str_ret_arg(&mut self, name: &str, arg: &str) -> String {
        let result = self.host.runtime().call_str_ret(name, arg);
        self.sync();
        result
    }

    pub fn diag(&self) -> String { self.host.runtime().diag() }
    pub fn unmount(&self) {
        self.mounted.set(false);
        *self.transitions.borrow_mut() = Default::default();
        *self.animations.borrow_mut() = Default::default();
        self.host.runtime().unmount();
    }
    pub fn take_outbound(&mut self) -> Vec<String> { self.host.runtime().take_outbound() }
    pub fn outbound_len(&self) -> usize { self.host.runtime().outbound_len() }

    pub fn push_host(&mut self, json: &str) -> usize {
        let count = self.host.runtime().push_host(json);
        self.sync();
        count
    }
}

fn log_ops(kind: &str, raw: &str, count: usize) {
    if count > 0 && cfg!(feature = "trace") {
        let preview: String = raw.chars().take(200).collect();
        eprintln!("[vline] {kind} ({count} ops): {preview}");
    }
}

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use cosmic_text::{FontSystem, SwashCache};
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, StartCause, WindowEvent, Ime, MouseScrollDelta};
use winit::keyboard::{Key, NamedKey, ModifiersState};
use crabpad_runtime::input::{FocusedInput, TextInput, Movement, InputAction, PointerTracker, PointerEvent, PointerKind};
use crabpad_runtime::input::file_drop::{FileEvent, FileReply};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};
use crabpad_runtime::package::PackageSnapshot;
use crabpad_runtime::dev::{DevEvent, DevRevision};
use crabpad_runtime::window::{
    WindowCommand, WindowCommandOutcome, WindowConfig, WindowStateSnapshot,
    create_configured_window, decode_window_icon_png, execute_window_command, parse_window_commands,
};
use crabpad_runtime::capabilities::{CapabilityPolicy, CommandRegistry};
use crabpad_runtime::host_api::{
    AppIdentity, HostAction, HostContext, KvStore, SystemHostPlatform, dispatch_host_request,
    parse_host_requests,
};
use crabpad_runtime::render::{ImageSpec, Renderer, Scene, SceneDraw};
use crabpad_runtime::render::image::{ImageContext, ImageLoader, Roots};
use crabpad_runtime::vline::{VlineApp, VlineHost, Tree, StyleSet, VLayout, paint::{self, PaintOp}, sheet::ThemeKind};

fn scene(app: &mut VlineApp, renderer: &mut Renderer, font: &mut FontSystem, swash: &mut SwashCache, scene: &mut Scene, dpi: f32, pointer: crabpad_runtime::vline::tree::PointerState, focused: Option<&mut FocusedInput>, scroll: &mut crabpad_runtime::scroll::ScrollState) -> Result<(Tree, VLayout), String> {
    scene_at(app, renderer, font, swash, scene, dpi, pointer, focused, scroll, None)
}

fn scene_at(app: &mut VlineApp, renderer: &mut Renderer, font: &mut FontSystem, swash: &mut SwashCache, scene: &mut Scene, dpi: f32, pointer: crabpad_runtime::vline::tree::PointerState, mut focused: Option<&mut FocusedInput>, scroll: &mut crabpad_runtime::scroll::ScrollState, now: Option<Instant>) -> Result<(Tree, VLayout), String> {
    for _ in 0..8 {
        if let Some(frame) = scene_pass(app, renderer, font, swash, scene, dpi, pointer, focused.as_deref_mut(), scroll, now)? {
            return Ok(frame);
        }
    }
    Err("component geometry did not settle in eight rounds".into())
}

// One geometry callback boundary. None means callback ops invalidated this pass;
// the live App must reconcile its existing tracker before taking another pass.
fn scene_pass(app: &mut VlineApp, renderer: &mut Renderer, font: &mut FontSystem, swash: &mut SwashCache, scene: &mut Scene, dpi: f32, pointer: crabpad_runtime::vline::tree::PointerState, mut focused: Option<&mut FocusedInput>, scroll: &mut crabpad_runtime::scroll::ScrollState, now: Option<Instant>) -> Result<Option<(Tree, VLayout)>, String> {
    let diagnostic = std::env::var("CRABPAD_DIAG_FRAME").ok().as_deref() == Some("1");
    let started = diagnostic.then(Instant::now);
    let (width, height) = renderer.size();
    if app.sync_images() > 0 { return Ok(None); }
    scroll.consume_requests(app.tree_mut(), dpi)?;
    let mut tree = app.tree().clone();
    if let Some(form) = focused.as_deref() {
        let (start, end) = form.input.selection();
        tree.apply(&crabpad_runtime::vline::tree::Op::PatchProp { id: form.id, key: "__selectionStart".into(), value: Some(start.to_string()) });
        tree.apply(&crabpad_runtime::vline::tree::Op::PatchProp { id: form.id, key: "__selectionEnd".into(), value: Some(end.to_string()) });
        tree.apply(&crabpad_runtime::vline::tree::Op::PatchProp { id: form.id, key: "__preeditCaret".into(), value: form.input.preedit_cursor().map(|(_, end)| end.to_string()) });
        tree.apply(&crabpad_runtime::vline::tree::Op::PatchProp { id: form.id, key: "__caretAffinity".into(), value: Some(if form.input.affinity() == cosmic_text::Affinity::Before { "before" } else { "after" }.into()) });
    }
    if app.resolve_frame_styles(&mut tree, ThemeKind::Light, width as f32 / dpi, height as f32 / dpi, dpi,
        &Default::default(), pointer, now) > 0 { return Ok(None); }
    let layout_started = diagnostic.then(Instant::now);
    let mut layout = VLayout::build_with_font(&tree, width as f32, height as f32, Some(font)).ok_or("component layout failed")?;
    scroll.apply(&tree, &mut layout);
    let layout_ms = layout_started.map(|at| at.elapsed().as_secs_f64() * 1000.0);
    let feedback_started = diagnostic.then(Instant::now);
    if app.has_set_rects() {
        let feedback = app.frame_rects_json_at(&tree, &layout, width as f32, height as f32, dpi, now);
        let ops = app.set_rects(&feedback);
        if diagnostic {
            eprintln!("[frame-diag] layoutMs={:.3} feedbackMs={:.3} callbackOps={ops} nodes={} dpi={dpi} viewport={width}x{height}",
                layout_ms.unwrap(), feedback_started.unwrap().elapsed().as_secs_f64() * 1000.0, tree.nodes.iter().flatten().count());
        }
        if ops > 0 { return Ok(None); }
    }
    let paint_started = diagnostic.then(Instant::now);
    if let Some(form) = focused.as_deref_mut() {
        if let (Some(node), Some(rect)) = (tree.get(form.id), layout.content_rect(form.id)) {
            let value = form.input.presentation();
            let mut geometry = crabpad_runtime::input::TextGeometry::with_tracking(font, &value.text, [rect.x, rect.y, rect.w, rect.h],
                node.style.font_size.unwrap_or(24.0), tree.text_line_height(form.id), node.style.bold,
                node.style.font_family.as_deref().unwrap_or(&[]), node.tag == "textarea", None, value.affinity,
                node.style.letter_spacing.unwrap_or(0.0));
            form.input.reveal(&mut geometry, &value);
            for (key, value) in [("__inputScrollX", geometry.scroll()[0]), ("__inputScrollY", geometry.scroll()[1])] {
                tree.apply(&crabpad_runtime::vline::tree::Op::PatchProp { id: form.id, key: key.into(), value: Some(value.to_string()) });
            }
        }
    }
    let form = focused.as_deref().map(|form| paint::FormPaint { id: form.id, text: form.input.text(), caret: form.input.caret(), preedit: form.input.preedit(), caret_on: true });
    let painted = paint::paint_with_form(&tree, &layout, font, form.as_ref());
    scene.set_background(&painted.quads);
    scene.set_shadows(&painted.shadows);
    let texts = painted.texts.iter().map(paint::to_line_spec).collect::<Vec<_>>();
    scene.set_lines(&renderer.queue, font, swash, &mut renderer.atlas, &texts);
    let order = painted.order.iter().map(|op| match *op {
        PaintOp::Quad(i) => SceneDraw::Quad(i), PaintOp::Text(i) => SceneDraw::Text(i),
        PaintOp::Shadow(i) => SceneDraw::Shadow(i),
        PaintOp::PushOpacity(alpha) => SceneDraw::PushOpacity(alpha), PaintOp::PopOpacity => SceneDraw::PopOpacity,
        PaintOp::PushTransform(matrix) => SceneDraw::PushTransform(matrix), PaintOp::PopTransform => SceneDraw::PopTransform,
        PaintOp::PushRoundedClip(clip) => SceneDraw::PushRoundedClip(clip), PaintOp::PopRoundedClip => SceneDraw::PopRoundedClip,
        PaintOp::Image(i) => SceneDraw::Image(i), PaintOp::Clip(clip) => SceneDraw::Clip(clip),
    }).collect::<Vec<_>>();
    let rects = painted.images.iter().map(|image| image.rect).collect::<Vec<_>>();
    let visible = crabpad_runtime::render::image_visibility(&order, &rects, (width, height))?;
    let sources = painted.images.iter().zip(&visible).map(|(image, visible)| if *visible { image.src.as_str() } else { "" }).collect::<Vec<_>>();
    let frames = tree.images.present_at(&sources, now);
    let images = painted.images.iter().zip(&frames).map(|(image, frame)| ImageSpec {
        key: &frame.key, rect: image.rect, alpha: image.alpha, asset: frame.asset.as_deref(),
    }).collect::<Vec<_>>();
    scene.set_images(&renderer.queue, &mut renderer.images, &images);
    renderer.upload(scene);
    renderer.set_draw_order(order);
    if diagnostic {
        let sliders = tree.node_ids_with_class("n-slider-handle-wrapper").into_iter().chain(tree.node_ids_with_class("n-slider-handle-indicator"))
            .map(|id| (id, tree.get(id).and_then(|node| node.prop("aria-valuenow")), layout.visual_rect(id))).collect::<Vec<_>>();
        eprintln!("[frame-diag] paintUploadMs={:.3} passMs={:.3} sliders={sliders:?}",
            paint_started.unwrap().elapsed().as_secs_f64() * 1000.0, started.unwrap().elapsed().as_secs_f64() * 1000.0);
    }
    let diagnostic = app.diag();
    let diagnostic: serde_json::Value = serde_json::from_str(&diagnostic).map_err(|e| e.to_string())?;
    if diagnostic["error"].as_str().is_some_and(|value| !value.is_empty()) { return Err(diagnostic.to_string()); }
    Ok(Some((tree, layout)))
}

fn node_flag(node: &crabpad_runtime::vline::tree::Node, name: &str) -> bool {
    node.prop(name).is_some_and(|value| value != "false")
}

fn window_config(package: &PackageSnapshot) -> Result<WindowConfig, String> {
    let config: serde_json::Value = package.files.get("native.config.json").map(|data| serde_json::from_slice(data))
        .transpose().map_err(|e| e.to_string())?.unwrap_or_default();
    WindowConfig::from_json_value(&config)
}

fn window_icon(package: &PackageSnapshot, config: &WindowConfig) -> Result<Option<winit::window::Icon>, String> {
    let Some(path) = config.icon.as_deref() else {
        return Ok(None);
    };
    let bytes = package
        .files
        .get(path)
        .ok_or_else(|| format!("missing window icon asset: {path}"))?;
    decode_window_icon_png(bytes).map(Some)
}

fn app_identity(package: &PackageSnapshot) -> Result<AppIdentity, String> {
    let config: serde_json::Value = package.files.get("native.config.json").map(|data| serde_json::from_slice(data))
        .transpose().map_err(|e| e.to_string())?.unwrap_or_default();
    AppIdentity::from_json_value(&config)
}

fn capabilities_policy(package: &PackageSnapshot) -> Result<CapabilityPolicy, String> {
    let config: serde_json::Value = package.files.get("native.config.json").map(|data| serde_json::from_slice(data))
        .transpose().map_err(|e| e.to_string())?.unwrap_or_default();
    CapabilityPolicy::from_json_value(&config)
}

fn media_styles(package:&PackageSnapshot,current:Option<&StyleSet>) -> Result<StyleSet,String> {
    let config:serde_json::Value=package.files.get("native.config.json").map(|data|serde_json::from_slice(data))
        .transpose().map_err(|error|error.to_string())?.unwrap_or_default();
    let mut styles=StyleSet::new("",&package.component_styles,&package.author_styles,"");
    styles.dark=match config["colorScheme"].as_str().unwrap_or("system") {
        "light"=>false,"dark"=>true,"system"=>current.is_some_and(|styles|styles.dark),
        value=>return Err(format!("invalid colorScheme: {value}; expected system/light/dark")),
    };
    styles.reduced_motion=match config["reducedMotion"].as_str().unwrap_or("system") {
        "reduce"=>true,"no-preference"=>false,"system"=>crabpad_runtime::platform::reduced_motion()?,
        value=>return Err(format!("invalid reducedMotion: {value}; expected system/reduce/no-preference")),
    };
    Ok(styles)
}

fn system_media(package:&PackageSnapshot) -> Result<[bool;2],String> {
    let config:serde_json::Value=package.files.get("native.config.json").map(|data|serde_json::from_slice(data))
        .transpose().map_err(|error|error.to_string())?.unwrap_or_default();
    Ok([config["colorScheme"].as_str().unwrap_or("system")=="system",config["reducedMotion"].as_str().unwrap_or("system")=="system"])
}

enum HostEvent {
    Dev(DevEvent),
    File(crabpad_runtime::input::file_drop::FileEvent),
    Picker(crabpad_runtime::input::file_picker::PickerEvent),
}

#[derive(Clone, Copy)]
struct PendingPicker {
    generation: u64,
    files_generation: u64,
    request: u64,
    target: u32,
    admitting: bool,
}

struct DocumentSelection {
    id: u32,
    input: TextInput,
}

struct SecondaryWindow {
    label: String,
    window: Arc<Window>,
    renderer: Renderer,
    app: VlineApp,
    scene: Scene,
    scroll: crabpad_runtime::scroll::ScrollState,
    snapshot: Option<(Tree, VLayout)>,
    pointer: (f32, f32),
    pointer_tracker: PointerTracker,
    title: String,
    always_on_top: bool,
    visible: bool,
    focused: bool,
    last_window_state_json: Option<String>,
}

struct App {
    app: VlineApp,
    font: FontSystem,
    swash: SwashCache,
    scene: Scene,
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    snapshot: Option<(Tree, VLayout)>,
    loader: Option<ImageLoader>,
    animation_visible: bool,
    animation_visibility: crabpad_runtime::render::image::AnimationVisibility,
    pointer: (f32, f32),
    pointer_tracker: PointerTracker,
    pointer_inside: bool,
    pointer_syncing: bool,
    keyboard_pressed: Option<u32>,
    selecting: bool,
    document_selection: Option<DocumentSelection>,
    file_worker: Option<crabpad_runtime::input::file_drop::FileWorker>,
    deferred_file_replies: Vec<(u64, FileReply)>,
    picker_worker: Option<crabpad_runtime::input::file_picker::PickerWorker>,
    pending_picker: Option<PendingPicker>,
    picker_request: u64,
    file_hover_target: Option<u32>,
    file_hover_active: bool,
    file_hover_accepted: bool,
    pending_file_paths: Vec<PathBuf>,
    pending_file_target: Option<(u32, [f32; 2])>,
    admitted_file_target: Option<(u64, u32, [f32; 2])>,
    title: String,
    size: (u32, u32),
    window_config: WindowConfig,
    window_icon: Option<winit::window::Icon>,
    app_identity: AppIdentity,
    capabilities: CapabilityPolicy,
    commands: CommandRegistry,
    launch_args: Vec<String>,
    package_root: Option<PathBuf>,
    package_snapshot: Option<Arc<PackageSnapshot>>,
    secondary_windows: HashMap<WindowId, SecondaryWindow>,
    window_labels: HashMap<String, WindowId>,
    window_focused: bool,
    window_always_on_top: bool,
    window_visible: bool,
    close_request_seq: u64,
    pending_close_request: Option<u64>,
    last_window_state_json: Option<String>,
    kv_store: KvStore,
    error: Option<String>,
    dev_error: Option<String>,
    script_hash: Option<String>,
    dev_revision: Option<DevRevision>,
    last_build: String,
    focus: Option<u32>,
    form: Option<FocusedInput>,
    modifiers: ModifiersState,
    scroll: crabpad_runtime::scroll::ScrollState,
    system_media: [bool;2],
    measurement_started: Option<Instant>,
    measured_input_events: u64,
    rendered_frames: u64,
    measured_wakeups: u64,
    measured_deadline_wakeups: u64,
    measured_next_deadline: Option<Instant>,
}

impl App {
    fn measure_event(&mut self, cause: StartCause) {
        if self.measurement_started.is_none() { return; }
        self.measured_wakeups += 1;
        if matches!(cause, StartCause::ResumeTimeReached { .. }) { self.measured_deadline_wakeups += 1; }
        if std::env::var("CRABPAD_DIAG_IDLE").ok().as_deref() == Some("1") {
            eprintln!("[idle-diag] wake cause={cause:?} elapsedMs={:.3} armed={:?}",
                self.measurement_started.unwrap().elapsed().as_secs_f64() * 1000.0, self.measured_next_deadline);
        }
    }

    fn measurement_input_record(&mut self, event: &WindowEvent) -> Option<serde_json::Value> {
        let kind = measurement_input_kind(event)?;
        let started = self.measurement_started?;
        self.measured_input_events = self.measured_input_events.checked_add(1).expect("native input counter overflow");
        Some(serde_json::json!({
            "schemaVersion": 1, "buildId": self.last_build, "sequence": self.measured_input_events,
            "elapsedMs": started.elapsed().as_secs_f64() * 1000.0, "kind": kind,
        }))
    }

    fn measurement_input_complete(&self) -> Option<serde_json::Value> {
        let started = self.measurement_started?;
        Some(serde_json::json!({
            "schemaVersion": 1, "buildId": self.last_build, "inputEvents": self.measured_input_events,
            "elapsedMs": started.elapsed().as_secs_f64() * 1000.0,
        }))
    }

    fn measurement_snapshot(&self, id: &str) -> Option<serde_json::Value> {
        let started = self.measurement_started?;
        if id.is_empty() || id.len() > 64
            || !id.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-._".contains(&byte)) { return None; }
        let now = Instant::now();
        let viewport = self.window.as_ref().map(|window| {
            let size = window.inner_size();
            serde_json::json!({ "width": size.width, "height": size.height, "dpi": window.scale_factor() })
        });
        let memory = self.app.host().rt.memory_usage();
        Some(serde_json::json!({
            "id": id, "buildId": self.last_build,
            "elapsedMs": now.duration_since(started).as_secs_f64() * 1000.0,
            "frames": self.rendered_frames, "wakeups": self.measured_wakeups,
            "deadlineWakeups": self.measured_deadline_wakeups,
            "inputEvents": self.measured_input_events,
            "nextDeadlineMs": self.measured_next_deadline.map(|at| at.saturating_duration_since(now).as_secs_f64() * 1000.0),
            "cssDeadlineMs": self.app.css_deadline().map(|at| at.saturating_duration_since(now).as_secs_f64() * 1000.0),
            "viewport": viewport,
            "resources": {
                "nodes": self.app.tree().nodes.iter().flatten().count(),
                "jsUsedBytes": memory.memory_used_size, "jsAllocatedBytes": memory.malloc_size,
                "jsObjects": memory.obj_count,
            },
        }))
    }

    fn pointer_style(&self) -> crabpad_runtime::vline::tree::PointerState {
        crabpad_runtime::vline::tree::PointerState {
            focus: self.focus,
            hover: self.pointer_tracker.hover(),
            active: self.pointer_tracker.pressed(),
        }
    }

    fn resolved_input_tree(&self) -> Tree {
        let mut tree = self.app.tree().clone();
        let dpi = self.window.as_ref().map(|window| window.scale_factor() as f32).unwrap_or(1.0);
        let size = self.renderer.as_ref().map(|renderer| renderer.size()).unwrap_or(self.size);
        tree.resolve_native_styles_scaled_vars_state(ThemeKind::Light, size.0 as f32 / dpi, size.1 as f32 / dpi, dpi,
            &Default::default(), self.pointer_style());
        tree
    }

    fn focusable_now(&self, id: u32) -> bool {
        crabpad_runtime::input::focusable(&self.resolved_input_tree(), id)
    }

    fn focus_node(&mut self, id: Option<u32>) {
        if id.is_some_and(|id| !self.focusable_now(id)) { return; }
        if self.focus == id { return; }
        self.keyboard_pressed = None;
        self.cancel_composition();
        let previous = self.focus.take();
        self.form = None;
        if let Some(previous) = previous {
            for kind in ["blur", "focusout"] {
                self.app.call_str_ret_arg("input", &serde_json::json!({ "id": previous, "type": kind, "relatedTargetId": id }).to_string());
            }
        }
        let id = id.filter(|id| self.focusable_now(*id));
        self.focus = id;
        self.form = id.and_then(|id| self.app.tree().get(id).filter(|node| crabpad_runtime::input::text_control(node))
            .map(|node| FocusedInput { id, input: TextInput::new(node.prop("__inputValue").or_else(|| node.prop("value")).unwrap_or("").to_string()) }));
        if self.form.is_some() { self.selecting = false; self.clear_document_selection(); }
        if let Some(id) = id {
            for kind in ["focus", "focusin"] {
                self.app.call_str_ret_arg("input", &serde_json::json!({ "id": id, "type": kind, "relatedTargetId": previous }).to_string());
            }
        }
        if let Some(window) = &self.window { window.set_ime_allowed(self.form_editable()); window.request_redraw(); }
    }

    fn tab_focus(&mut self, backwards: bool) {
        let tree = self.resolved_input_tree();
        let candidates = crabpad_runtime::input::tab_order(&tree);
        if candidates.is_empty() { self.focus_node(None); return; }
        let index = self.focus.and_then(|id| candidates.iter().position(|candidate| *candidate == id));
        let next = match (index, backwards) {
            (Some(0), true) | (None, true) => candidates.len() - 1,
            (Some(index), true) => index - 1,
            (Some(index), false) => (index + 1) % candidates.len(),
            (None, false) => 0,
        };
        self.focus_node(Some(candidates[next]));
    }

    fn form_editable(&self) -> bool {
        self.form.as_ref().and_then(|form| self.app.tree().get(form.id))
            .is_some_and(|node| !node_flag(node, "disabled") && !node_flag(node, "readonly") && !node_flag(node, "readOnly"))
    }

    fn commit_input(&mut self) {
        if let Some(form) = &self.form {
            let (start, end, direction) = form.input.selection_utf16();
            let payload = serde_json::json!({ "id": form.id, "text": form.input.text(), "composing": false, "type": "input",
                "selectionStart": start, "selectionEnd": end, "selectionDirection": direction });
            self.app.call_str_ret_arg("input", &payload.to_string());
        }
        if let Some(window) = &self.window { window.request_redraw(); }
    }

    fn publish_selection(&mut self) {
        if let Some(form) = &self.form {
            let (start, end, direction) = form.input.selection_utf16();
            self.app.call_str_ret_arg("input", &serde_json::json!({ "id": form.id, "type": "selection",
                "selectionStart": start, "selectionEnd": end, "selectionDirection": direction }).to_string());
        }
    }

    fn form_geometry(&mut self) -> Option<crabpad_runtime::input::TextGeometry> {
        let form = self.form.as_mut()?;
        let (tree, layout) = self.snapshot.as_ref()?;
        let node = tree.get(form.id)?;
        let rect = layout.content_rect(form.id)?;
        let value = form.input.presentation();
        let mut geometry = crabpad_runtime::input::TextGeometry::with_tracking(&mut self.font, &value.text, [rect.x, rect.y, rect.w, rect.h],
            node.style.font_size.unwrap_or(24.0), tree.text_line_height(form.id), node.style.bold,
            node.style.font_family.as_deref().unwrap_or(&[]), node.tag == "textarea", None, value.affinity,
                node.style.letter_spacing.unwrap_or(0.0));
        form.input.reveal(&mut geometry, &value);
        Some(geometry)
    }

    fn publish_document_selection(&mut self) {
        let payload = if let Some(selection) = &self.document_selection {
            let (start, end) = selection.input.selection();
            let (utf16_start, utf16_end, direction) = selection.input.selection_utf16();
            for (key, value) in [("__documentSelectionStart", start), ("__documentSelectionEnd", end)] {
                self.app.tree_mut().apply(&crabpad_runtime::vline::tree::Op::PatchProp {
                    id: selection.id, key: key.into(), value: Some(value.to_string()),
                });
            }
            serde_json::json!({ "id": selection.id, "type": "documentselection", "text": selection.input.selected_text(),
                "selectionStart": utf16_start, "selectionEnd": utf16_end, "selectionDirection": direction })
        } else {
            serde_json::json!({ "id": self.app.tree().root, "type": "documentselection", "text": "",
                "selectionStart": 0, "selectionEnd": 0, "selectionDirection": "none" })
        };
        self.app.call_str_ret_arg("input", &payload.to_string());
        if let Some(window) = &self.window { window.request_redraw(); }
    }

    fn clear_document_selection(&mut self) {
        let Some(selection) = self.document_selection.take() else { return; };
        for key in ["__documentSelectionStart", "__documentSelectionEnd"] {
            self.app.tree_mut().apply(&crabpad_runtime::vline::tree::Op::PatchProp { id: selection.id, key: key.into(), value: None });
        }
        self.publish_document_selection();
    }

    fn select_static_pointer(&mut self, extend: bool) {
        use crabpad_runtime::vline::style::UserSelect;
        let Some((tree, layout)) = self.snapshot.as_ref() else { return; };
        let existing = self.document_selection.as_ref().filter(|_| extend).map(|selection| selection.id);
        let id = existing.or_else(|| {
            let hit = layout.hit_test_deep(tree, self.pointer.0, self.pointer.1)?;
            let mut cursor = Some(hit);
            for _ in 0..tree.nodes.len() {
                let id = cursor?;
                let node = tree.get(id)?;
                if !node.text.is_empty() && !matches!(node.tag.as_str(), "input" | "textarea" | "select") { return Some(id); }
                cursor = node.parent;
            }
            None
        });
        let Some(id) = id else { self.clear_document_selection(); self.selecting = false; return; };
        if !PointerTracker::connected(self.app.tree(), id) || tree.used_user_select(id) == UserSelect::None {
            self.clear_document_selection(); self.selecting = false; return;
        }
        let Some(geometry) = paint::static_text_geometry(tree, layout, id, &mut self.font) else {
            self.clear_document_selection(); self.selecting = false; return;
        };
        let Some([x, y]) = layout.local_point(id, [self.pointer.0, self.pointer.1]) else { return; };
        let byte = geometry.hit(x, y);
        let text = geometry.text().to_string();
        let all = tree.used_user_select(id) == UserSelect::All;
        if self.document_selection.as_ref().is_none_or(|selection| selection.id != id || selection.input.text() != text) {
            self.clear_document_selection();
            self.document_selection = Some(DocumentSelection { id, input: TextInput::new(text) });
        }
        if let Some(selection) = self.document_selection.as_mut() {
            if all { selection.input.select(0, selection.input.text().len()); }
            else {
                let anchor = if extend && existing == Some(id) { selection.input.selection().0 } else { byte };
                selection.input.select(anchor, byte);
            }
        }
        self.selecting = true;
        self.publish_document_selection();
    }

    fn select_pointer(&mut self, extend: bool) {
        if self.form.is_none() { self.select_static_pointer(extend); return; }
        self.flush_composition_clear();
        if self.form.as_ref().is_some_and(|form| form.input.is_composing()) { return; }
        let Some(geometry) = self.form_geometry() else { return; };
        let Some(form)=&self.form else { return };
        let Some((_,layout))=&self.snapshot else { return };
        let Some([x,y])=layout.local_point(form.id,[self.pointer.0,self.pointer.1]) else { return };
        let (byte, affinity) = geometry.hit_position(x,y);
        if let Some(form) = &mut self.form {
            let anchor = if extend { form.input.selection().0 } else { byte };
            form.input.select_position(anchor, byte, affinity);
        }
        self.publish_selection();
        if let Some(window) = &self.window { window.request_redraw(); }
    }

    fn keyboard_click(&mut self, id: u32) {
        self.discard_picker_requests();
        let prevented = self.app.call_str_ret_arg("input", &serde_json::json!({ "id": id, "type": "click", "detail": 0,
            "nativeActivation": true, "button": 0, "buttons": 0, "clientX": 0, "clientY": 0, "ctrl": self.modifiers.control_key(),
            "shift": self.modifiers.shift_key(), "alt": self.modifiers.alt_key(), "meta": self.modifiers.super_key() }).to_string()) == "1";
        if prevented { self.discard_picker_requests(); } else { self.sync_picker_requests(); }
        if let Some(window) = &self.window { window.request_redraw(); }
    }

    fn key(&mut self, event: crabpad_runtime::input::KeyboardInput<'_>) {
        use crabpad_runtime::input::{key_name, key_code, key_location};
        self.flush_composition_clear();
        let Some(id) = self.focus.or(self.app.tree().root) else { return; };
        let Some(node) = self.app.tree().get(id) else { return; };
        if node_flag(node, "disabled") { self.keyboard_pressed = None; return; }
        let composing = self.form.as_ref().is_some_and(|form| form.input.is_composing());
        let payload = serde_json::json!({ "id": id, "type": if event.state == ElementState::Pressed { "keydown" } else { "keyup" },
            "key": key_name(event.key), "code": key_code(event.code), "location": key_location(event.location),
            "repeat": event.repeat, "composing": composing, "ctrl": self.modifiers.control_key(),
            "shift": self.modifiers.shift_key(), "alt": self.modifiers.alt_key(), "meta": self.modifiers.super_key() });
        let prevented = self.app.call_str_ret_arg("input", &payload.to_string()) == "1";
        if let Some(window) = &self.window { window.request_redraw(); }
        let space = matches!(event.key, Key::Named(NamedKey::Space)) || matches!(event.key, Key::Character(text) if text == " ");
        if event.state == ElementState::Released {
            if space {
                let pressed = self.keyboard_pressed.take();
                if !prevented && !composing && pressed == self.focus && pressed.is_some()
                    && self.focusable_now(id) && self.app.tree().get(id).is_some_and(|node|
                        node.tag == "button" || crabpad_runtime::input::checkable(node)) {
                    self.keyboard_click(id);
                }
            }
            return;
        }
        if prevented || composing { return; }
        if *event.key == Key::Named(NamedKey::Tab) { self.tab_focus(self.modifiers.shift_key()); return; }
        if self.form.is_none() && self.document_selection.is_some() && *event.key == Key::Named(NamedKey::Escape) {
            self.selecting = false;
            self.clear_document_selection();
            return;
        }
        if self.form.is_none() && self.document_selection.is_some() && self.modifiers.control_key() {
            if let Key::Character(text) = event.key {
                if text.eq_ignore_ascii_case("a") {
                    if let Some(selection) = self.document_selection.as_mut() { selection.input.select(0, selection.input.text().len()); }
                    self.publish_document_selection();
                    return;
                }
                if text.eq_ignore_ascii_case("c") {
                    if let Some(selection) = &self.document_selection {
                        if !selection.input.selected_text().is_empty() {
                            if let Err(error) = crabpad_runtime::platform::clipboard_set(selection.input.selected_text()) { eprintln!("clipboard: {error}"); }
                        }
                    }
                    return;
                }
            }
        }
        if self.focus != Some(id) { return; }
        let Some(node) = self.app.tree().get(id) else { return; };
        let disabled = node_flag(node, "disabled");
        let read_only = node_flag(node, "readonly") || node_flag(node, "readOnly");
        if disabled { return; }
        let ctrl = self.modifiers.control_key();
        let shift = self.modifiers.shift_key();
        if self.form.is_none() {
            if crabpad_runtime::input::checkable(node) {
                if space && !event.repeat { self.keyboard_pressed = Some(id); }
                else if !ctrl && !shift && !self.modifiers.alt_key() && !self.modifiers.super_key() {
                    let direction = match event.key {
                        Key::Named(NamedKey::ArrowRight) | Key::Named(NamedKey::ArrowDown) => Some(false),
                        Key::Named(NamedKey::ArrowLeft) | Key::Named(NamedKey::ArrowUp) => Some(true),
                        _ => None,
                    };
                    if let Some(backwards) = direction {
                        let peers = crabpad_runtime::input::radio_group(&self.resolved_input_tree(), id);
                        if let Some(index) = peers.iter().position(|peer| *peer == id) {
                            let next = if backwards { (index + peers.len() - 1) % peers.len() } else { (index + 1) % peers.len() };
                            let target = peers[next];
                            self.focus_node(Some(target));
                            if self.focus == Some(target) && self.focusable_now(target) { self.keyboard_click(target); }
                        }
                    }
                }
            } else if node.tag == "button" {
                if space && !event.repeat { self.keyboard_pressed = Some(id); }
                else if *event.key == Key::Named(NamedKey::Enter) { self.keyboard_click(id); }
            } else if node.tag == "a" && node.prop("href").is_some() && *event.key == Key::Named(NamedKey::Enter) {
                self.keyboard_click(id);
            }
            return;
        }
        let geometry = if matches!(event.key, Key::Named(NamedKey::ArrowUp) | Key::Named(NamedKey::ArrowDown)) { self.form_geometry() } else { None };
        let Some(form) = self.form.as_mut() else { return; };
        let mut changed = false;
        match event.key {
            Key::Named(NamedKey::ArrowLeft) => { form.input.move_caret(Movement::Left, shift); }
            Key::Named(NamedKey::ArrowRight) => { form.input.move_caret(Movement::Right, shift); }
            Key::Named(NamedKey::ArrowUp) => { if let Some(geometry) = &geometry { form.input.move_vertical(geometry, -1, shift); } }
            Key::Named(NamedKey::ArrowDown) => { if let Some(geometry) = &geometry { form.input.move_vertical(geometry, 1, shift); } }
            Key::Named(NamedKey::Home) => { form.input.move_caret(if ctrl { Movement::DocumentHome } else { Movement::Home }, shift); }
            Key::Named(NamedKey::End) => { form.input.move_caret(if ctrl { Movement::DocumentEnd } else { Movement::End }, shift); }
            Key::Named(NamedKey::Backspace) => changed = form.input.apply(InputAction::DeleteBackward, disabled, read_only),
            Key::Named(NamedKey::Delete) => changed = form.input.apply(InputAction::DeleteForward, disabled, read_only),
            Key::Named(NamedKey::Enter) if self.app.tree().get(id).is_some_and(|node| node.tag == "textarea") => changed = form.input.apply(InputAction::Insert("\n"), disabled, read_only),
            Key::Character(text) if ctrl && (text.eq_ignore_ascii_case("c") || text.eq_ignore_ascii_case("x")) => {
                if !form.input.selected_text().is_empty() {
                    match crabpad_runtime::platform::clipboard_set(form.input.selected_text()) {
                        Ok(()) if text.eq_ignore_ascii_case("x") => changed = form.input.apply(InputAction::Insert(""), disabled, read_only),
                        Ok(()) => {}, Err(error) => eprintln!("clipboard: {error}"),
                    }
                }
            }
            Key::Character(text) if ctrl && text.eq_ignore_ascii_case("v") && !read_only => {
                match crabpad_runtime::platform::clipboard_get() { Ok(text) => changed = form.input.apply(InputAction::Insert(&text), disabled, read_only), Err(error) => eprintln!("clipboard: {error}") }
            }
            Key::Character(text) if ctrl && text.eq_ignore_ascii_case("a") => form.input.select(0, form.input.text().len()),
            Key::Character(text) if ctrl && text.eq_ignore_ascii_case("z") => changed = form.input.apply(if shift { InputAction::Redo } else { InputAction::Undo }, disabled, read_only),
            Key::Character(text) if ctrl && text.eq_ignore_ascii_case("y") => changed = form.input.apply(InputAction::Redo, disabled, read_only),
            _ if !ctrl && !self.modifiers.alt_key() && !self.modifiers.super_key() => if let Some(text) = event.text.filter(|text| !text.chars().any(char::is_control)) {
                changed = form.input.apply(InputAction::Insert(text), disabled, read_only);
            },
            _ => {}
        }
        if changed { self.commit_input(); }
        else { self.publish_selection(); }
        if let Some(window) = &self.window { window.request_redraw(); }
    }

    fn picker_target_enabled(&self, target: u32) -> bool {
        let tree = self.app.tree();
        PointerTracker::connected(tree, target) && tree.get(target).is_some_and(|node|
            node.tag == "input" && node.prop("type").is_some_and(|value| value.eq_ignore_ascii_case("file")))
            && !tree.ancestors_inclusive(target).iter().any(|id| tree.get(*id)
                .is_some_and(|node| node_flag(node, "disabled") || node_flag(node, "inert")))
    }

    fn take_picker_requests(&mut self) -> Vec<(u32, String)> {
        let requests: Vec<_> = self.app.tree().nodes.iter().enumerate().filter_map(|(id, node)|
            node.as_ref().and_then(|node| node.prop("__filePickerRequest")).map(|raw| (id as u32, raw.to_string()))).collect();
        for (id, _) in &requests {
            self.app.tree_mut().apply(&crabpad_runtime::vline::tree::Op::PatchProp {
                id: *id, key: "__filePickerRequest".into(), value: None,
            });
        }
        requests
    }

    fn picker_reply(&mut self, request: u64, status: &str, error: Option<&str>, files: Option<&[crabpad_runtime::input::file_drop::DroppedFile]>) {
        let mut value = serde_json::json!({ "request": request, "status": status });
        if let Some(error) = error { value["error"] = error.into(); }
        if let Some(files) = files { value["files"] = serde_json::json!(files); }
        self.app.call_str_ret_arg("pickerResult", &value.to_string());
        self.sync_file_requests();
        if let Some(window) = &self.window { window.request_redraw(); }
    }

    fn discard_picker_requests(&mut self) {
        for (_, raw) in self.take_picker_requests() {
            if let Ok(request) = crabpad_runtime::input::file_picker::PickerRequest::parse(&raw) {
                self.picker_reply(request.request, "error", Some("file picking requires a synchronous native activation"), None);
            }
        }
    }

    fn sync_picker_requests(&mut self) {
        use crabpad_runtime::input::file_picker::{PickerOptions, PickerRequest};
        for (target, raw) in self.take_picker_requests() {
            let request = match PickerRequest::parse(&raw) {
                Ok(request) => request.request,
                Err(error) => { eprintln!("file picker: {error}"); continue; }
            };
            let result = (|| {
                if request <= self.picker_request { return Err("stale file picker request identity".to_string()); }
                self.picker_request = request;
                if self.dev_error.is_some() || !self.picker_target_enabled(target) { return Err("file picker input is unavailable or disabled".into()); }
                if self.pending_picker.is_some() || self.admitted_file_target.is_some() { return Err("file admission or picking is already in progress".into()); }
                let worker = self.picker_worker.as_ref().ok_or("native file picker worker is unavailable")?;
                let files_generation = self.file_worker.as_ref().ok_or("native file worker is unavailable")?.generation();
                let owner = if let Some(window) = &self.window { crabpad_runtime::platform::file_dialog_owner(window)? }
                    else { 0 };
                #[cfg(not(test))]
                if owner == 0 { return Err("native file dialog has no window owner".into()); }
                let node = self.app.tree().get(target).ok_or("native file picker input was removed")?;
                let options = PickerOptions::new(owner, node.prop("accept").unwrap_or(""), node_flag(node, "multiple"))?;
                worker.choose(request, target, options)?;
                Ok(PendingPicker { generation: worker.generation(), files_generation, request, target, admitting: false })
            })();
            match result {
                Ok(pending) => { self.pending_picker = Some(pending); self.cancel_pointer(); self.cancel_file_hover(); }
                Err(error) => { eprintln!("file picker: {error}"); self.picker_reply(request, "error", Some(&error), None); }
            }
        }
    }

    fn picker_event(&mut self, event: crabpad_runtime::input::file_picker::PickerEvent) {
        let Some(pending) = self.pending_picker.filter(|pending| pending.generation == event.generation
            && pending.request == event.request && pending.target == event.target && !pending.admitting) else { return; };
        if self.picker_worker.as_ref().is_none_or(|worker| worker.generation() != event.generation) { return; }
        let result = event.result.and_then(|paths| {
            if self.dev_error.is_some() || !self.picker_target_enabled(pending.target) { return Err("file picker input became unavailable".into()); }
            let Some(paths) = paths else { return Ok(false); };
            let worker = self.file_worker.as_ref().ok_or("native file worker is unavailable")?;
            if worker.generation() != pending.files_generation { return Err("file picker admission generation changed".into()); }
            worker.admit(pending.target, paths)?;
            Ok(true)
        });
        match result {
            Ok(true) => self.pending_picker = Some(PendingPicker { admitting: true, ..pending }),
            Ok(false) => { self.pending_picker = None; self.picker_reply(event.request, "cancel", None, None); }
            Err(error) => { self.pending_picker = None; self.picker_reply(event.request, "error", Some(&error), None); }
        }
    }

    fn file_target_enabled(&self, target: u32) -> bool {
        if !self.pointer_enabled(target) { return false; }
        let tree = self.resolved_input_tree();
        if tree.get(target).is_none_or(|node| node.style.visibility == Some(crabpad_runtime::vline::style::VisibilityKind::Hidden)) { return false; }
        !tree.ancestors_inclusive(target).iter().any(|id| tree.get(*id).is_some_and(|node|
            node.style.display == Some(crabpad_runtime::vline::style::DisplayKind::None)
                || node_flag(node, "hidden") || node_flag(node, "inert")))
    }

    fn file_drag_event(&mut self, target: u32, kind: &str, position: [f32; 2], files: &[crabpad_runtime::input::file_drop::DroppedFile]) -> bool {
        if !PointerTracker::connected(self.app.tree(), target) { return false; }
        let dpi = self.window.as_ref().map(|window| window.scale_factor() as f32).unwrap_or(1.0).max(f32::EPSILON);
        self.app.call_str_ret_arg("input", &serde_json::json!({ "id": target, "type": kind, "files": files,
            "clientX": position[0] / dpi, "clientY": position[1] / dpi,
            "ctrl": self.modifiers.control_key(), "shift": self.modifiers.shift_key(),
            "alt": self.modifiers.alt_key(), "meta": self.modifiers.super_key() }).to_string()) == "1"
    }

    fn sample_file_pointer(&mut self) -> bool {
        let Some(window) = &self.window else { return true; };
        let position = match crabpad_runtime::platform::cursor_in_client(window) {
            Ok(position) => position,
            Err(error) => {
                eprintln!("file drop: {error}");
                if let Some(target) = self.file_hover_target { self.file_drag_error(target, &error); }
                self.cancel_file_hover();
                return false;
            }
        };
        let size = window.inner_size();
        self.pointer = (position[0], position[1]);
        self.pointer_inside = position[0] >= 0.0 && position[1] >= 0.0 && position[0] < size.width as f32 && position[1] < size.height as f32;
        true
    }

    fn refresh_file_hover(&mut self) {
        if !self.file_hover_active || !self.sample_file_pointer() { return; }
        let target = self.pointer_hit().filter(|target| self.file_target_enabled(*target));
        let position = [self.pointer.0, self.pointer.1];
        if target != self.file_hover_target {
            if let Some(old) = self.file_hover_target.take() { self.file_drag_event(old, "dragleave", position, &[]); }
            self.file_hover_accepted = false;
            self.file_hover_target = target;
            if let Some(target) = target { self.file_drag_event(target, "dragenter", position, &[]); }
        }
        self.file_hover_accepted = target.is_some_and(|target| self.file_drag_event(target, "dragover", position, &[])
            && self.file_target_enabled(target));
        if let Some(window) = &self.window { window.request_redraw(); }
    }

    fn file_hover(&mut self, _: PathBuf) {
        if self.dev_error.is_some() { return; }
        self.file_hover_active = true;
        self.refresh_file_hover();
    }

    fn cancel_file_hover(&mut self) {
        if let Some(target) = self.file_hover_target.take() {
            self.file_drag_event(target, "dragleave", [self.pointer.0, self.pointer.1], &[]);
        }
        self.file_hover_active = false;
        self.file_hover_accepted = false;
        self.pending_file_paths.clear();
        self.pending_file_target = None;
    }

    fn file_drop(&mut self, path: PathBuf) {
        if self.dev_error.is_some() { self.cancel_file_hover(); return; }
        if self.admitted_file_target.is_some() || self.pending_picker.is_some() {
            let target = self.file_hover_target;
            self.cancel_file_hover();
            if let Some(target) = target { self.file_drag_error(target, "file snapshot admission is already in progress"); }
            return;
        }
        // winit delivers every path of one OS drop separately. Batch them until
        // about_to_wait; the accepted target/position are pinned before worker IO.
        if self.pending_file_target.is_none() {
            self.refresh_file_hover();
            let target = self.file_hover_target.filter(|target| self.file_hover_accepted && self.file_target_enabled(*target));
            let Some(target) = target else { self.cancel_file_hover(); return; };
            self.pending_file_target = Some((target, [self.pointer.0, self.pointer.1]));
        }
        self.pending_file_paths.push(path);
        if self.pending_file_paths.len() > crabpad_runtime::input::file_drop::MAX_DROP_FILES {
            let target = self.pending_file_target.map(|(target, _)| target);
            self.cancel_file_hover();
            eprintln!("file drop: file count limit exceeded");
            if let Some(target) = target { self.file_drag_error(target, "file count limit exceeded (32 files)"); }
        }
    }

    fn flush_file_drop(&mut self) {
        let paths = std::mem::take(&mut self.pending_file_paths);
        let target = self.pending_file_target.take();
        if paths.is_empty() { return; }
        self.cancel_file_hover();
        let Some((target, position)) = target.filter(|(target, _)| self.file_target_enabled(*target)) else { return; };
        let result = self.file_worker.as_ref().ok_or_else(|| "native file worker is unavailable".to_string())
            .and_then(|worker| worker.admit(target, paths).map(|_| worker.generation()));
        match result {
            Ok(generation) => self.admitted_file_target = Some((generation, target, position)),
            Err(error) => { eprintln!("file drop: {error}"); self.file_drag_error(target, &error); }
        }
    }

    fn file_drag_error(&mut self, target: u32, error: &str) {
        if PointerTracker::connected(self.app.tree(), target) {
            self.app.call_str_ret_arg("input", &serde_json::json!({ "id": target, "type": "fileerror", "error": error }).to_string());
        }
        if let Some(window) = &self.window { window.request_redraw(); }
    }

    fn file_event(&mut self, event: FileEvent) {
        let Some(current) = self.file_worker.as_ref().map(|worker| worker.generation()) else { return; };
        match event {
            FileEvent::Admitted { generation, target, files } => {
                if let Some(picker) = self.pending_picker.filter(|picker| picker.admitting
                    && picker.files_generation == generation && picker.target == target && generation == current) {
                    self.pending_picker = None;
                    match files {
                        Ok(files) if self.dev_error.is_none() && self.picker_target_enabled(target) => {
                            self.picker_reply(picker.request, "selected", None, Some(&files));
                        }
                        Ok(files) => {
                            let handles = files.into_iter().map(|file| file.handle).collect::<Vec<_>>();
                            if let Some(worker) = &self.file_worker {
                                if let Err(error) = worker.revoke(&handles) { eprintln!("file picker: {error}"); self.error = Some(error); }
                            }
                            self.picker_reply(picker.request, "error", Some("file picker input became unavailable before admission completed"), None);
                        }
                        Err(error) => self.picker_reply(picker.request, "error", Some(&error), None),
                    }
                    return;
                }
                let pending = self.admitted_file_target;
                if generation != current || pending.is_none_or(|(accepted, owner, _)| accepted != generation || owner != target) { return; }
                let (_, _, position) = self.admitted_file_target.take().unwrap();
                match files {
                    Ok(files) if self.dev_error.is_none() && self.file_target_enabled(target) => {
                        self.file_drag_event(target, "drop", position, &files);
                        self.sync_file_requests();
                    },
                    Ok(files) => {
                        let handles: Vec<_> = files.into_iter().map(|file| file.handle).collect();
                        if let Some(worker) = &self.file_worker {
                            if let Err(error) = worker.revoke(&handles) { eprintln!("file drop: {error}"); self.error = Some(error); }
                        }
                        self.file_drag_error(target, "accepted file target became unavailable before admission completed");
                    },
                    Err(error) => { eprintln!("file drop: {error}"); self.file_drag_error(target, &error); }
                }
            },
            FileEvent::Reply { generation, reply } if generation == current => {
                if self.dev_error.is_some() {
                    // Already acknowledged: the live VM will not ask for this result again.
                    self.deferred_file_replies.push((generation, reply));
                    return;
                }
                self.app.call_str_ret_arg("fileResult", &reply.json().to_string());
                self.sync_file_requests();
            },
            _ => {}
        }
        if let Some(window) = &self.window { window.request_redraw(); }
    }

    fn sync_file_requests(&mut self) {
        let requests: Vec<(u32, String)> = self.app.tree().nodes.iter().enumerate().filter_map(|(id, node)|
            node.as_ref().and_then(|node| node.prop("__fileRequest")).map(|raw| (id as u32, raw.to_string()))).collect();
        for (id, raw) in requests {
            self.app.tree_mut().apply(&crabpad_runtime::vline::tree::Op::PatchProp { id, key: "__fileRequest".into(), value: None });
            if Some(id) != self.app.tree().root { continue; }
            if raw.len() > 65_536 { eprintln!("file request: batch exceeds 64 KiB"); continue; }
            let values = match serde_json::from_str::<serde_json::Value>(&raw) {
                Ok(serde_json::Value::Array(values)) if !values.is_empty() && values.len() <= 64 => values,
                Ok(value @ serde_json::Value::Object(_)) => vec![value],
                _ => { eprintln!("file request: invalid or oversized request batch"); continue; }
            };
            let accepted: Vec<_> = values.iter().filter_map(|value| value["request"].as_u64())
                .filter(|request| *request > 0 && *request <= 9_007_199_254_740_991).collect();
            if self.app.host().has_fn("fileAck") {
                self.app.call_str_ret_arg("fileAck", &serde_json::json!(accepted).to_string());
            }
            for value in values {
                let request = match crabpad_runtime::input::file_drop::FileRequest::parse(&value.to_string()) {
                    Ok(request) => request, Err(error) => { eprintln!("file request: {error}"); continue; }
                };
                let result = self.file_worker.as_ref().ok_or_else(|| "native file worker is unavailable".to_string())
                    .and_then(|worker| worker.request(request.clone()));
                if let Err(error) = result {
                    let reply = crabpad_runtime::input::file_drop::FileReply { request: request.request, mode: request.mode, result: Err(error) };
                    self.app.call_str_ret_arg("fileResult", &reply.json().to_string());
                }
            }
        }
    }

    fn pointer_hit(&self) -> Option<u32> {
        if !self.pointer_inside { return None; }
        let (tree, layout) = self.snapshot.as_ref()?;
        let mut id = layout.hit_test_deep(tree, self.pointer.0, self.pointer.1)?;
        // Layout may hit a text leaf; DOM pointer events target the containing element.
        for _ in 0..tree.nodes.len() {
            let node = tree.get(id)?;
            if node.kind == crabpad_runtime::vline::tree::Kind::Element {
                return PointerTracker::connected(self.app.tree(), id).then_some(id);
            }
            id = node.parent?;
        }
        None
    }

    fn pointer_enabled(&self, id: u32) -> bool {
        let tree = self.app.tree();
        PointerTracker::connected(tree, id) && !tree.ancestors_inclusive(id).iter()
            .any(|id| tree.get(*id).is_some_and(|node| node_flag(node, "disabled")))
    }

    fn pointer_event(&mut self, event: &PointerEvent, kind: &str) -> bool {
        let dpi = self.window.as_ref().map(|window| window.scale_factor() as f32).unwrap_or(1.0);
        self.pointer_event_at_scale(event, kind, dpi)
    }

    fn pointer_event_at_scale(&mut self, event: &PointerEvent, kind: &str, dpi: f32) -> bool {
        let dpi = if dpi.is_finite() && dpi > 0.0 { dpi } else { 1.0 };
        let is_pointer = kind.starts_with("pointer") || kind.ends_with("pointercapture");
        let payload = serde_json::json!({ "id": event.target, "type": kind, "relatedTargetId": event.related,
            "nativeActivation": kind == "click",
            "pointerId": 1, "pointerType": "mouse", "isPrimary": true,
            "button": if !is_pointer && event.button == -1 { 0 } else { event.button }, "buttons": event.buttons,
            "detail": if is_pointer { 0 } else { event.detail },
            "clientX": self.pointer.0 / dpi, "clientY": self.pointer.1 / dpi,
            "ctrl": self.modifiers.control_key(), "shift": self.modifiers.shift_key(),
            "alt": self.modifiers.alt_key(), "meta": self.modifiers.super_key() });
        if kind == "click" { self.discard_picker_requests(); }
        let prevented = self.app.call_str_ret_arg("input", &payload.to_string()) == "1";
        if kind == "click" {
            if prevented { self.discard_picker_requests(); } else { self.sync_picker_requests(); }
        }
        prevented
    }

    fn dispatch_pointer(&mut self, event: &PointerEvent) -> bool {
        self.dispatch_pointer_phase(event, false)
    }

    fn dispatch_pointer_phase(&mut self, event: &PointerEvent, chord: bool) -> bool {
        let cleanup = matches!(event.kind, PointerKind::Cancel | PointerKind::LostCapture | PointerKind::Out | PointerKind::Leave);
        if !cleanup && !PointerTracker::connected(self.app.tree(), event.target) { return false; }
        let (pointer, mouse) = match event.kind {
            PointerKind::Over => ("pointerover", Some("mouseover")),
            PointerKind::Out => ("pointerout", Some("mouseout")),
            PointerKind::Enter => ("pointerenter", Some("mouseenter")),
            PointerKind::Leave => ("pointerleave", Some("mouseleave")),
            PointerKind::Move => ("pointermove", Some("mousemove")),
            PointerKind::Down => (if chord { "pointermove" } else { "pointerdown" }, Some("mousedown")),
            PointerKind::Up => (if event.buttons == 0 { "pointerup" } else { "pointermove" }, Some("mouseup")),
            PointerKind::Click => ("click", None),
            PointerKind::DoubleClick => ("dblclick", None),
            PointerKind::ContextMenu => ("contextmenu", None),
            PointerKind::GotCapture => ("gotpointercapture", None),
            PointerKind::LostCapture => ("lostpointercapture", None),
            PointerKind::Cancel => ("pointercancel", None),
        };
        let mut prevented = self.pointer_event(event, pointer);
        if pointer == "pointerdown" && prevented { self.pointer_tracker.prevent_compatibility_mouse(); }
        let boundary = matches!(event.kind, PointerKind::Over | PointerKind::Out | PointerKind::Enter | PointerKind::Leave);
        if let Some(mouse) = mouse.filter(|_| boundary || !self.pointer_tracker.mouse_suppressed()) {
            if cleanup || PointerTracker::connected(self.app.tree(), event.target) { prevented |= self.pointer_event(event, mouse); }
        }
        if let Some(window) = &self.window { window.request_redraw(); }
        prevented
    }

    fn pointer_motion_event(&mut self, event: &WindowEvent) -> bool {
        match event {
            WindowEvent::CursorMoved { position, .. } => self.move_pointer(Some((position.x as f32, position.y as f32))),
            WindowEvent::CursorEntered { .. } => self.move_pointer(Some(self.pointer)),
            WindowEvent::CursorLeft { .. } => self.move_pointer(None),
            _ => return false,
        }
        true
    }

    fn move_pointer(&mut self, position: Option<(f32, f32)>) {
        self.pointer_inside = position.is_some();
        if let Some(position) = position { self.pointer = position; }
        if self.dev_error.is_some() { return; }
        self.sync_pointer_capture();
        let hit = self.pointer_hit();
        let events = self.pointer_tracker.move_to(self.app.tree(), hit, self.pointer);
        let mut prevented = false;
        for event in &events {
            let canceled = self.dispatch_pointer(event);
            if event.kind == PointerKind::Move { prevented |= canceled; }
        }
        self.sync_pointer_capture();
        if self.selecting && !prevented { self.select_pointer(true); }
        if self.file_hover_active { self.refresh_file_hover(); }
        if let Some(window) = &self.window { window.request_redraw(); }
    }

    fn take_pointer_requests(&mut self) -> Vec<(u32, serde_json::Value)> {
        let mut requests: Vec<_> = self.app.tree().nodes.iter().enumerate().filter_map(|(id, node)|
            node.as_ref().and_then(|node| node.prop("__pointerCaptureRequest")).map(|raw| (id as u32, raw.to_string()))).collect();
        let mut parsed = Vec::new();
        for (id, raw) in requests.drain(..) {
            self.app.tree_mut().apply(&crabpad_runtime::vline::tree::Op::PatchProp { id, key: "__pointerCaptureRequest".into(), value: None });
            if let Ok(request) = serde_json::from_str::<serde_json::Value>(&raw) { parsed.push((id, request)); }
        }
        // One pointer has one pending override. JS supplies a monotonic sequence;
        // arena replay keeps only the latest prop per node, so keep only the newest
        // valid request across nodes too (set A, set B, release B must not revive A).
        let latest = parsed.iter().filter(|(_, request)| request["pointerId"].as_u64() == Some(1) && request["capture"].is_boolean())
            .filter_map(|(_, request)| request["sequence"].as_u64()).max();
        if let Some(latest) = latest { parsed.retain(|(_, request)| request["sequence"].as_u64() == Some(latest)); }
        parsed.sort_by_key(|(_, request)| request["sequence"].as_u64().unwrap_or(0));
        parsed
    }

    fn sync_pointer_capture(&mut self) {
        if self.pointer_syncing { return; }
        self.pointer_syncing = true;
        // A got/lost handler may request another owner. Bound the whole drain,
        // consume every private request, and fail closed instead of scheduling a loop.
        for _ in 0..8 {
            self.app.sync();
            let events = if [self.pointer_tracker.captured(), self.pointer_tracker.pressed()].into_iter().flatten()
                .any(|id| !self.pointer_enabled(id)) { self.pointer_tracker.cancel() }
                else { self.pointer_tracker.reconcile(self.app.tree()) };
            if events.iter().any(|event| event.kind == PointerKind::Cancel) { self.selecting = false; }
            for event in &events { self.dispatch_pointer(event); }
            let requests = self.take_pointer_requests();
            if requests.is_empty() { self.pointer_syncing = false; return; }
            for (id, request) in requests.into_iter().take(32) {
                let previous_capture = self.pointer_tracker.captured();
                if request["pointerId"].as_u64() != Some(1) { continue; }
                match request["capture"].as_bool() {
                    Some(true) if self.pointer_tracker.buttons() != 0 && self.pointer_enabled(id) => {
                        if self.pointer_tracker.captured() == Some(id) { continue; }
                        if let Some(old) = self.pointer_tracker.captured() {
                            if let Some(event) = self.pointer_tracker.release_capture(old) { self.dispatch_pointer(&event); }
                        }
                        if self.pointer_enabled(id) {
                            if let Some(event) = self.pointer_tracker.capture(self.app.tree(), id) { self.dispatch_pointer(&event); }
                        }
                    }
                    Some(false) => {
                        // Sequenced DOM requests carry the pending override, not
                        // the confirmed owner: release(B) after set(B) means null
                        // even while A is still confirmed. Legacy requests name id.
                        let owner = if request["sequence"].as_u64().is_some() { self.pointer_tracker.captured() } else { Some(id) };
                        if let Some(event) = owner.and_then(|owner| self.pointer_tracker.release_capture(owner)) { self.dispatch_pointer(&event); }
                    }
                    _ => {}
                }
                if self.pointer_tracker.captured() != previous_capture {
                    let hit = self.pointer_hit();
                    let events = self.pointer_tracker.move_to(self.app.tree(), hit, self.pointer);
                    for event in events.iter().filter(|event| event.kind != PointerKind::Move) { self.dispatch_pointer(event); }
                }
            }
        }
        eprintln!("pointer: capture requests did not settle in eight rounds; canceled mouse gesture");
        let events = self.pointer_tracker.cancel();
        self.selecting = false;
        for event in &events { self.dispatch_pointer(event); }
        self.take_pointer_requests();
        self.pointer_syncing = false;
    }

    #[track_caller]
    fn cancel_pointer(&mut self) {
        self.selecting = false;
        let events = self.pointer_tracker.cancel();
        for event in &events { self.dispatch_pointer(event); }
        self.take_pointer_requests();
        if let Some(window) = &self.window { window.request_redraw(); }
    }

    fn focus_target(&self, id: u32) -> Option<u32> {
        let tree = self.resolved_input_tree();
        let mut cursor = Some(id);
        while let Some(id) = cursor {
            let node = tree.get(id)?;
            if node_flag(node, "disabled") { return None; }
            if crabpad_runtime::input::focusable(&tree, id) { return Some(id); }
            cursor = node.parent;
        }
        None
    }

    fn mouse_input(&mut self, state: ElementState, button: MouseButton) {
        let (button, mask) = match button { MouseButton::Left => (0, 1), MouseButton::Middle => (1, 4),
            MouseButton::Right => (2, 2), MouseButton::Back => (3, 8), MouseButton::Forward => (4, 16), _ => return };
        let diag_release = state == ElementState::Released
            && std::env::var("CRABPAD_DIAG_POINTER").ok().as_deref() == Some("1");
        let pressed_before_sync = if diag_release { self.pointer_tracker.pressed() } else { None };
        self.sync_pointer_capture();
        self.pointer_tracker.set_position(self.pointer);
        let pointer_hit = self.pointer_hit();
        let hit = pointer_hit.filter(|id| self.pointer_enabled(*id));
        if diag_release {
            let dpi = self.window.as_ref().map(|window| window.scale_factor() as f32).unwrap_or(1.0);
            let snapshot_hit = self.snapshot.as_ref().and_then(|(tree, layout)| layout.hit_test_deep(tree, self.pointer.0, self.pointer.1));
            let pressed_displayed_rect = pressed_before_sync.and_then(|id| self.snapshot.as_ref().and_then(|(_, layout)| layout.rects.get(&id).copied()));
            let tree = self.app.tree();
            let pressed_connected = pressed_before_sync.map(|id| PointerTracker::connected(tree, id));
            let mut pressed_disabled_self_or_ancestors: Vec<_> = pressed_before_sync.into_iter()
                .flat_map(|id| tree.ancestors_inclusive(id)).filter(|id| tree.get(*id).is_some_and(|node| node_flag(node, "disabled"))).collect();
            pressed_disabled_self_or_ancestors.sort_unstable();
            eprintln!("[pointer-diag] release button={} pointer_inside={} physical_position={:?} dpi={:?} snapshot_present={} snapshot_hit={:?} pointer_hit={:?} final_hit={:?} pressed_before_sync={:?} pressed_after_sync={:?} pressed_displayed_rect={:?} pressed_connected={:?} pressed_disabled_self_or_ancestors={:?}",
                button, self.pointer_inside, self.pointer, dpi, self.snapshot.is_some(), snapshot_hit, pointer_hit, hit,
                pressed_before_sync, self.pointer_tracker.pressed(), pressed_displayed_rect, pressed_connected, pressed_disabled_self_or_ancestors);
        }
        let buttons = if state == ElementState::Pressed { self.pointer_tracker.buttons() | mask }
            else { self.pointer_tracker.buttons() & !mask };
        match state {
            ElementState::Pressed => {
                let chord = self.pointer_tracker.buttons() != 0;
                if let Some(event) = self.pointer_tracker.press(hit, button, buttons) {
                    let prevented = self.dispatch_pointer_phase(&event, chord);
                    self.sync_pointer_capture();
                    if button == 0 && !prevented && !self.pointer_tracker.mouse_suppressed()
                        && self.pointer_tracker.pressed() == Some(event.target) && self.pointer_enabled(event.target) {
                        self.focus_node(self.focus_target(event.target));
                        if self.form.is_some() { self.clear_document_selection(); }
                        self.selecting = self.form.is_some();
                        self.select_pointer(self.modifiers.shift_key());
                    }
                }
            }
            ElementState::Released => {
                let now = Instant::now();
                let up = self.pointer_tracker.release_phase(self.app.tree(), hit, button, buttons, now);
                let prevented = up.as_ref().is_some_and(|event| self.dispatch_pointer(event));
                if button == 0 {
                    if self.selecting && !prevented { self.select_pointer(true); }
                    self.selecting = false;
                }
                let events = self.pointer_tracker.finish_release(self.app.tree(), up.as_ref(), now);
                for event in &events {
                    if !matches!(event.kind, PointerKind::Click | PointerKind::DoubleClick | PointerKind::ContextMenu) || self.pointer_enabled(event.target) {
                        self.dispatch_pointer(event);
                    }
                }
                self.sync_pointer_capture();
                let hit = self.pointer_hit();
                let events = self.pointer_tracker.move_to(self.app.tree(), hit, self.pointer);
                for event in events.iter().filter(|event| event.kind != PointerKind::Move) { self.dispatch_pointer(event); }
            }
        }
        if let Some(window) = &self.window { window.request_redraw(); }
    }

    fn cancel_composition(&mut self) {
        if let Some(form) = &mut self.form {
            if form.input.end_composition() {
                self.app.call_str_ret_arg("input", &serde_json::json!({ "id": form.id, "type": "compositionend", "data": "", "text": form.input.text(), "composing": false }).to_string());
            }
        }
    }

    fn flush_composition_clear(&mut self) {
        if self.form.as_ref().is_some_and(|form| form.input.composition_cleared()) { self.cancel_composition(); }
    }

    fn ime(&mut self, event: Ime) {
        let diagnostic = std::env::var("CRABPAD_DIAG_IME").ok().as_deref() == Some("1");
        if diagnostic { eprintln!("[ime-diag] incoming={event:?} focus={:?} selection={:?} composing={:?}",
            self.focus, self.form.as_ref().map(|form| form.input.selection()), self.form.as_ref().map(|form| form.input.is_composing())); }
        match event {
            Ime::Preedit(text, cursor) if text.is_empty() || (self.form_editable() && self.dev_error.is_none()) => {
                if let Some(form) = &mut self.form {
                    let was_composing = form.input.is_composing();
                    form.input.set_preedit(&text, cursor);
                    // winit sends an empty preedit immediately before Commit. Defer cancellation to the end of this event batch.
                    if !text.is_empty() {
                        if !was_composing {
                            self.app.call_str_ret_arg("input", &serde_json::json!({ "id": form.id, "type": "compositionstart", "data": "", "composing": true }).to_string());
                        }
                        self.app.call_str_ret_arg("input", &serde_json::json!({ "id": form.id, "type": "compositionupdate", "data": text, "composing": true }).to_string());
                    }
                }
            }
            Ime::Commit(text) if self.form_editable() && self.dev_error.is_none() => {
                if let Some(form) = &mut self.form {
                    let was_composing = form.input.is_composing();
                    let changed = form.input.commit_composition(&text);
                    if was_composing {
                        self.app.call_str_ret_arg("input", &serde_json::json!({ "id": form.id, "type": "compositionend", "data": text, "text": form.input.text(), "composing": false }).to_string());
                    }
                    if changed { self.commit_input(); }
                }
            }
            Ime::Disabled => self.cancel_composition(),
            _ => {}
        }
        if let Some(window) = &self.window { window.request_redraw(); }
    }

    fn update(&mut self, root: PathBuf, package: PackageSnapshot) -> Result<(), String> {
        let revision = DevRevision::from_package(&package)?;
        self.dev_revision.as_ref().ok_or("development updates are disabled")?.validate_next(&revision)?;
        if package.build_id == self.last_build { return Err("stale development generation".into()); }
        let identity: serde_json::Value = serde_json::from_slice(package.files.get("dev.json").ok_or("missing development identity")?).map_err(|e| e.to_string())?;
        let script = identity["scriptHash"].as_str().ok_or("missing script identity")?.to_string();
        let next_window = window_config(&package)?;
        let next_icon = window_icon(&package, &next_window)?;
        let next_identity = app_identity(&package)?;
        let next_capabilities = capabilities_policy(&package)?;
        let next_store_dir = next_identity.data_dir()?;
        let title = next_window.title.clone();
        let size = next_window.size();
        let styles = media_styles(&package,Some(&self.app.tree().styles))?;
        let can_patch = self.script_hash.as_deref() == Some(&script);
        if can_patch {
            self.app.host().call_str_checked("devPatch", &identity["patches"].to_string())?;
            self.app.sync();
            let diagnostic: serde_json::Value = serde_json::from_str(&self.app.diag()).map_err(|e| e.to_string())?;
            if diagnostic["error"].as_str().is_some_and(|error| !error.is_empty()) { return Err(diagnostic.to_string()); }
            self.app.tree_mut().styles = styles;
            self.app.tree().images.set_roots(Roots { data_root: Some(root.clone()), exe_dir: Some(root.clone()) });
        } else {
            let images = ImageContext::new(Roots { data_root: Some(root.clone()), exe_dir: Some(root.clone()) });
            let tree = Tree::with_resources(styles, images);
            let host = VlineHost::try_from_source(&package.bundle)?;
            let diagnostic: serde_json::Value = serde_json::from_str(&host.call_str_checked("diag", "")?).map_err(|e| e.to_string())?;
            if diagnostic["error"].as_str().is_some_and(|error| !error.is_empty()) { return Err(diagnostic.to_string()); }
            let candidate = VlineApp::mounted(host, tree);
            self.cancel_pointer();
            self.cancel_file_hover();
            self.pending_file_paths.clear();
            self.pending_file_target = None;
            self.admitted_file_target = None;
            self.pending_picker = None;
            self.picker_request = 0;
            self.pending_close_request = None;
            self.last_window_state_json = None;
            if let Some(worker) = &self.picker_worker { worker.reset()?; }
            if let Some(worker) = &self.file_worker { worker.reset()?; }
            self.clear_document_selection();
            self.app.host().call_str_checked("unmount", "")?;
            self.loader.take();
            self.app.tree().images.invalidate();
            self.app = candidate;
            if let Some(window) = &self.window {
                let window = window.clone();
                self.loader = Some(ImageLoader::spawn_scoped(self.app.tree().images.clone(), move || window.request_redraw()));
            }
            self.pointer_tracker = PointerTracker::default();
            self.keyboard_pressed = None;
            self.selecting = false;
            self.focus = None;
            self.form = None;
            self.scroll = Default::default();
            self.snapshot = None;
        }
        if let Some(window) = &self.window {
            next_window.apply_live_update(&self.window_config, window, next_icon.clone());
        }
        self.system_media=system_media(&package)?;
        self.window_always_on_top = next_window.always_on_top;
        self.window_visible = next_window.visible;
        self.window_config = next_window;
        self.window_icon = next_icon;
        self.app_identity = next_identity;
        self.capabilities = next_capabilities;
        self.package_root = Some(root);
        self.package_snapshot = Some(Arc::new(package));
        if self.kv_store.path().parent() != Some(next_store_dir.as_path()) {
            self.kv_store = KvStore::new(next_store_dir);
        }
        self.title = title;
        self.size = size;
        self.push_window_state();
        self.script_hash = Some(script);
        self.dev_revision = Some(revision);
        self.last_build = self.package_snapshot.as_ref().unwrap().build_id.clone();
        self.dev_error = None;
        // A template repair keeps its waiters; a remount has reset the worker generation.
        for (generation, reply) in std::mem::take(&mut self.deferred_file_replies) {
            self.file_event(FileEvent::Reply { generation, reply });
        }
        println!("dev: APPLY build={} revision={} kind={}", self.last_build, self.dev_revision.as_ref().unwrap().revision, if can_patch { "patch" } else { "remount" });
        Ok(())
    }

    fn sync_focus(&mut self) {
        let clear_requests: Vec<u32> = self.app.tree().nodes.iter().enumerate().filter_map(|(id, node)|
            node.as_ref().filter(|node| node.prop("__clearDocumentSelectionRequest").is_some()).map(|_| id as u32)).collect();
        for id in clear_requests {
            self.app.tree_mut().apply(&crabpad_runtime::vline::tree::Op::PatchProp { id, key: "__clearDocumentSelectionRequest".into(), value: None });
            if Some(id) == self.app.tree().root { self.clear_document_selection(); }
        }
        if let Some(selection) = &self.document_selection {
            let tree = self.resolved_input_tree();
            let valid = PointerTracker::connected(self.app.tree(), selection.id)
                && tree.used_user_select(selection.id) != crabpad_runtime::vline::style::UserSelect::None
                && !tree.ancestors_inclusive(selection.id).iter().any(|id| tree.get(*id).is_some_and(|node|
                    node.style.display == Some(crabpad_runtime::vline::style::DisplayKind::None)
                        || node_flag(node, "hidden") || node_flag(node, "inert")))
                && self.snapshot.as_ref().and_then(|(_, layout)|
                    paint::static_text_geometry(&tree, layout, selection.id, &mut self.font))
                    .is_some_and(|geometry| geometry.text() == selection.input.text());
            if !valid { self.selecting = false; self.clear_document_selection(); }
        }
        if let Some(id) = self.app.take_focus_request() { self.focus_node(Some(id)); }
        let requests: Vec<u32> = self.app.tree().nodes.iter().enumerate().filter_map(|(id, node)|
            node.as_ref().filter(|node| node.prop("__blurRequest").is_some()).map(|_| id as u32)).collect();
        for id in requests {
            self.app.tree_mut().apply(&crabpad_runtime::vline::tree::Op::PatchProp { id, key: "__blurRequest".into(), value: None });
            if self.focus == Some(id) { self.focus_node(None); }
        }
        if self.focus.is_some_and(|id| !self.focusable_now(id)) { self.focus_node(None); }
        let selections: Vec<(u32, String)> = self.app.tree().nodes.iter().enumerate().filter_map(|(id, node)|
            node.as_ref().and_then(|node| node.prop("__selectionRequest")).map(|raw| (id as u32, raw.to_string()))).collect();
        for (id, raw) in selections {
            self.app.tree_mut().apply(&crabpad_runtime::vline::tree::Op::PatchProp { id, key: "__selectionRequest".into(), value: None });
            if raw.len() > 256 || !PointerTracker::connected(self.app.tree(), id) { continue; }
            let Ok(request) = serde_json::from_str::<serde_json::Value>(&raw) else { continue; };
            if !request.as_object().is_some_and(|object| object.len() == 3
                && object.keys().all(|key| matches!(key.as_str(), "start" | "end" | "direction"))) { continue; }
            let Some(start) = request["start"].as_u64().filter(|value| *value <= 9_007_199_254_740_991) else { continue; };
            let Some(end) = request["end"].as_u64().filter(|value| *value <= 9_007_199_254_740_991) else { continue; };
            let Some(direction) = request["direction"].as_str().filter(|value| matches!(*value, "none" | "forward" | "backward")) else { continue; };
            let Some(form) = self.form.as_mut().filter(|form| form.id == id && !form.input.is_composing()) else { continue; };
            form.input.select_utf16(start as usize, end as usize, direction);
            let (start, end, direction) = form.input.selection_utf16();
            self.app.call_str_ret_arg("input", &serde_json::json!({ "id": id, "type": "selection",
                "selectionStart": start, "selectionEnd": end, "selectionDirection": direction }).to_string());
        }
    }

    fn compose_frame(&mut self, dpi: f32) -> Result<(Tree, VLayout), String> {
        let now = Some(Instant::now());
        for _ in 0..8 {
            let pointer = self.pointer_style();
            let renderer = self.renderer.as_mut().ok_or("renderer missing")?;
            if let Some(frame) = scene_pass(&mut self.app, renderer, &mut self.font, &mut self.swash,
                &mut self.scene, dpi, pointer, self.form.as_mut(), &mut self.scroll, now)? {
                return Ok(frame);
            }
            // Geometry callbacks may remove/disable the press owner or an ancestor.
            // Dispatch cleanup (and replay its listener ops) before the next callback,
            // so a later reinsert cannot revive a gesture that already became invalid.
            self.sync_pointer_capture();
        }
        Err("component geometry did not settle in eight rounds".into())
    }

    fn set_occluded(&mut self, hidden: bool, now: Instant) {
        let visible = self.animation_visibility.set_occluded(hidden);
        self.set_animation_visible(visible, now);
    }

    fn set_window_size(&mut self, size: (u32, u32), now: Instant) {
        let visible = self.animation_visibility.set_size(size);
        self.set_animation_visible(visible, now);
    }

    fn set_animation_visible(&mut self, visible: bool, now: Instant) {
        self.animation_visible = visible;
        self.app.set_animation_visible(visible, now);
        if !visible { self.app.tree().images.present_at(&[], Some(now)); }
        else if let Some(window) = &self.window { window.request_redraw(); }
    }

    fn next_deadline(&self, now: Instant) -> Option<Instant> {
        if self.dev_error.is_some() || !self.animation_visible { return None; }
        let wait = self.app.timer_wait_ms().trim().parse::<f64>().unwrap_or(-1.0);
        if self.measurement_started.is_some() && std::env::var("CRABPAD_DIAG_IDLE").ok().as_deref() == Some("1") {
            let counts = self.app.host().ctx.with(|ctx| ctx.eval::<String, _>("JSON.stringify(globalThis.__vlineTimers || {})").unwrap_or_default());
            eprintln!("[idle-diag] sources elapsedMs={:.3} jsWaitMs={wait} css={:?} image={:?} fileHover={} timerCounts={counts}",
                self.measurement_started.unwrap().elapsed().as_secs_f64() * 1000.0, self.app.css_deadline(),
                self.app.tree().images.animation_deadline(), self.file_hover_active);
        }
        let timer = (wait.is_finite() && wait >= 0.0).then(|| now + Duration::from_millis(wait.ceil().clamp(1.0, 2147483647.0) as u64));
        let file_drag = self.file_hover_active.then(|| now + Duration::from_millis(16));
        timer.into_iter().chain(file_drag).chain(self.app.tree().images.animation_deadline()).chain(self.app.css_deadline()).min()
    }

    fn ime_cursor_area(&mut self, dpi: f32) -> Option<([i32; 2], [u32; 2])> {
        let form = self.form.as_ref()?;
        let (tree, layout) = self.snapshot.as_ref()?;
        let node = tree.get(form.id)?;
        let rect = layout.content_rects.get(&form.id)?;
        let presentation = form.input.presentation();
        let height = tree.text_line_height(form.id);
        let mut geometry = crabpad_runtime::input::TextGeometry::with_tracking(&mut self.font, &presentation.text,
            [rect.x, rect.y, rect.w, rect.h], node.style.font_size.unwrap_or(24.0), height, node.style.bold,
            node.style.font_family.as_deref().unwrap_or(&[]), node.tag == "textarea", None, presentation.affinity,
            node.style.letter_spacing.unwrap_or(0.0));
        geometry.reveal(presentation.caret, presentation.affinity, form.input.viewport_scroll());
        let [x, y] = geometry.caret_with_affinity(presentation.caret, presentation.affinity);
        let [x, y, w, h] = layout.transform(form.id).bounds([x, y, 2.0 * dpi, height.min(rect.h).max(1.0)]);
        // winit excludes this full caret rect; supplying its bottom adds another line.
        Some(([x.floor() as i32, y.floor() as i32], [w.ceil().max(1.0) as u32, h.ceil().max(1.0) as u32]))
    }

    fn redraw(&mut self) -> Result<(), String> {
        if !self.animation_visible { return Ok(()); }
        self.sync_focus();
        if self.dev_error.is_none() { self.app.pump_timers(); }
        self.sync_pointer_capture();
        self.sync_file_requests();
        if self.file_hover_active { self.refresh_file_hover(); }
        let window = self.window.as_ref().ok_or("window missing")?.clone();
        if let Some(error) = &self.dev_error {
            let renderer = self.renderer.as_mut().ok_or("renderer missing")?;
            let (width, height) = renderer.size();
            self.scene.set_background(&[crabpad_runtime::render::QuadInstance::solid(0.0, 0.0, width as f32, height as f32, [0.18, 0.035, 0.05, 1.0])]);
            self.scene.set_shadows(&[]);
            let message = format!("Build failed\n\n{error}");
            let lines = message.lines().take(26).enumerate().map(|(index, text)| crabpad_runtime::render::LineSpec {
                text, origin: [24.0, 24.0 + index as f32 * 22.0], color: [1.0, 0.9, 0.9, 1.0], spans: &[],
                font_size: 15.0, line_height: 22.0, weight: cosmic_text::Weight::NORMAL, family: &[], shaped: None,
            }).collect::<Vec<_>>();
            self.scene.set_lines(&renderer.queue, &mut self.font, &mut self.swash, &mut renderer.atlas, &lines);
            renderer.upload(&mut self.scene);
            renderer.set_draw_order(std::iter::once(SceneDraw::Quad(0)).chain((0..lines.len()).map(SceneDraw::Text)).collect());
            renderer.draw_to_surface();
            return Ok(());
        }
        let diagnostic = std::env::var("CRABPAD_DIAG_FRAME").ok().as_deref() == Some("1");
        let composed = diagnostic.then(Instant::now);
        self.snapshot = Some(self.compose_frame(window.scale_factor() as f32)?);
        let compose_ms = composed.map(|at| at.elapsed().as_secs_f64() * 1000.0);
        if let Some(loader) = &self.loader { loader.submit_requests(&self.app.tree().images.take_requests()); }
        if let Some((position, size)) = self.ime_cursor_area(window.scale_factor() as f32) {
            window.set_ime_cursor_area(winit::dpi::PhysicalPosition::new(position[0], position[1]),
                winit::dpi::PhysicalSize::new(size[0], size[1]));
        }
        let drawing = diagnostic.then(Instant::now);
        let presented=self.renderer.as_mut().ok_or("renderer missing")?.draw_to_surface();
        if diagnostic {
            eprintln!("[frame-diag] composeMs={:.3} drawPresentMs={:.3} presented={presented}",
                compose_ms.unwrap(), drawing.unwrap().elapsed().as_secs_f64() * 1000.0);
        }
        if presented && self.measurement_started.is_some() {
            self.rendered_frames+=1;
            if self.rendered_frames==1 {
                let elapsed=self.measurement_started.unwrap().elapsed().as_secs_f64()*1000.0;
                println!("native-measure: first-present ms={elapsed:.3} build={}",self.last_build);
            }
        }
        Ok(())
    }

    fn force_exit(&mut self, event_loop: &ActiveEventLoop) {
        self.pending_close_request = None;
        self.cancel_pointer();
        self.cancel_file_hover();
        self.app.unmount();
        self.loader.take();
        self.file_worker.take();
        self.picker_worker.take();
        event_loop.exit();
    }

    fn request_close(&mut self, event_loop: &ActiveEventLoop) {
        if self.dev_error.is_some() || !self.app.host().has_fn("windowEvent") {
            self.force_exit(event_loop);
            return;
        }
        if self.pending_close_request.is_some() {
            return;
        }
        self.close_request_seq = self.close_request_seq.saturating_add(1);
        let request_id = self.close_request_seq;
        let payload = serde_json::json!({ "type": "closeRequested", "requestId": request_id }).to_string();
        let outcome = self.app.call_str_ret_arg("windowEvent", &payload);
        match outcome.trim() {
            "prevent" => {
                if let Some(window) = &self.window { window.request_redraw(); }
            }
            "pending" => {
                self.pending_close_request = Some(request_id);
                if let Some(window) = &self.window { window.request_redraw(); }
            }
            _ => self.force_exit(event_loop),
        }
    }

    fn push_window_state(&mut self) {
        let Some(window) = &self.window else { return };
        if !self.app.host().has_fn("windowState") { return; }
        let snapshot = WindowStateSnapshot::capture(
            window,
            &self.title,
            self.window_always_on_top,
            self.window_visible,
            self.window_focused,
        );
        let Ok(json) = serde_json::to_string(&snapshot) else { return };
        if self.last_window_state_json.as_deref() == Some(json.as_str()) { return; }
        self.last_window_state_json = Some(json.clone());
        self.app.call_str("windowState", &json);
    }

    fn take_window_commands(&mut self) -> Result<Vec<WindowCommand>, String> {
        self.app.sync();
        let Some(root_id) = self.app.tree().root else { return Ok(Vec::new()); };
        let Some(raw) = self.app.tree().get(root_id).and_then(|node| node.prop("__windowCommands")).map(str::to_string) else {
            return Ok(Vec::new());
        };
        self.app.tree_mut().apply(&crabpad_runtime::vline::tree::Op::PatchProp {
            id: root_id,
            key: "__windowCommands".into(),
            value: None,
        });
        parse_window_commands(&raw)
    }

    fn sync_window_commands(&mut self, event_loop: Option<&ActiveEventLoop>) {
        if self.dev_error.is_some() { return; }
        let commands = match self.take_window_commands() {
            Ok(cmds) => cmds,
            Err(error) => {
                eprintln!("native: rejecting window commands: {error}");
                return;
            }
        };
        if commands.is_empty() { return; }
        let window_allowed = self.capabilities.allows_window_controls();
        let mut state_changed = false;
        let mut request_close = false;
        let mut force_exit = false;
        for cmd in &commands {
            if !window_allowed && !matches!(cmd, WindowCommand::CloseResponse { .. }) {
                eprintln!("native: permission denied: capability 'window' is not granted");
                continue;
            }
            if let Some(window) = self.window.clone() {
                match execute_window_command(
                    &window,
                    cmd,
                    &mut self.title,
                    &mut self.window_always_on_top,
                    &mut self.window_visible,
                ) {
                    WindowCommandOutcome::None => {}
                    WindowCommandOutcome::StateChanged => { state_changed = true; }
                    WindowCommandOutcome::RequestClose => { request_close = true; }
                    WindowCommandOutcome::ForceExit => { force_exit = true; break; }
                    WindowCommandOutcome::CloseResponse { request_id, allow } => {
                        if self.pending_close_request == Some(request_id) {
                            self.pending_close_request = None;
                            if allow { force_exit = true; break; }
                        }
                    }
                }
            } else {
                match cmd {
                    WindowCommand::SetTitle { title } => { self.title = title.clone(); }
                    WindowCommand::SetSize { width, height } => { self.size = (*width, *height); }
                    WindowCommand::SetAlwaysOnTop { always_on_top } => { self.window_always_on_top = *always_on_top; }
                    WindowCommand::Show => { self.window_visible = true; }
                    WindowCommand::Hide => { self.window_visible = false; }
                    WindowCommand::Close => { request_close = true; }
                    WindowCommand::Destroy => { force_exit = true; break; }
                    WindowCommand::CloseResponse { request_id, allow } => {
                        if self.pending_close_request == Some(*request_id) {
                            self.pending_close_request = None;
                            if *allow { force_exit = true; break; }
                        }
                    }
                    _ => {}
                }
            }
        }
        if force_exit {
            if let Some(el) = event_loop { self.force_exit(el); }
            return;
        }
        if request_close {
            if let Some(el) = event_loop { self.request_close(el); }
            return;
        }
        if state_changed {
            self.push_window_state();
            if let Some(window) = &self.window { window.request_redraw(); }
        }
    }

    fn open_window_labels(&self) -> Vec<String> {
        let mut labels = vec!["main".to_string()];
        let mut extra: Vec<String> = self.window_labels.keys().cloned().collect();
        extra.sort();
        labels.extend(extra);
        labels
    }

    fn deliver_event_envelope(&mut self, target: Option<&str>, source: &str, event: &str, payload: &serde_json::Value) {
        let envelope = serde_json::json!({
            "event": event,
            "source": source,
            "payload": payload,
        })
        .to_string();
        if target.is_none() || target == Some("main") {
            if self.app.host().has_fn("hostEvent") {
                self.app.call_str("hostEvent", &envelope);
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
        }
        let target_ids: Vec<WindowId> = match target {
            None => self.secondary_windows.keys().copied().collect(),
            Some("main") => Vec::new(),
            Some(label) => self.window_labels.get(label).copied().into_iter().collect(),
        };
        for id in target_ids {
            if let Some(sec) = self.secondary_windows.get_mut(&id) {
                if sec.app.host().has_fn("hostEvent") {
                    sec.app.call_str("hostEvent", &envelope);
                    sec.window.request_redraw();
                }
            }
        }
    }

    fn execute_host_actions(&mut self, actions: Vec<HostAction>, event_loop: Option<&ActiveEventLoop>) {
        for action in actions {
            match action {
                HostAction::EmitEvent { target, source, event, payload } => {
                    self.deliver_event_envelope(target.as_deref(), &source, &event, &payload);
                }
                HostAction::OpenWindow { label, config, route } => {
                    let Some(el) = event_loop else { continue };
                    let Some(pkg) = self.package_snapshot.clone() else { continue };
                    let Some(root) = self.package_root.clone() else { continue };
                    if self.window_labels.contains_key(&label) {
                        if let Some(id) = self.window_labels.get(&label).copied() {
                            if let Some(sec) = self.secondary_windows.get(&id) {
                                sec.window.focus_window();
                            }
                        }
                        continue;
                    }
                    let icon = window_icon(&pkg, &config).ok().flatten().or_else(|| self.window_icon.clone());
                    let Ok(win) = create_configured_window(el, &config, icon) else { continue };
                    let win = Arc::new(win);
                    let Ok(styles) = media_styles(&pkg, Some(&self.app.tree().styles)) else { continue };
                    let images = ImageContext::new(Roots { data_root: Some(root.clone()), exe_dir: Some(root) });
                    let tree = Tree::with_resources(styles, images);
                    let mount_props = serde_json::json!({
                        "windowLabel": label,
                        "route": route,
                    })
                    .to_string();
                    let host = VlineHost::from_source(&pkg.bundle, None, Some(&mount_props));
                    let mut vapp = VlineApp::mounted(host, tree);
                    let renderer = Renderer::new_windowed(win.clone());
                    let scene = Scene::new(&mut self.font);
                    let snapshot = WindowStateSnapshot::capture(
                        &win,
                        &config.title,
                        config.always_on_top,
                        config.visible,
                        true,
                    );
                    let mut last_state = None;
                    if vapp.host().has_fn("windowState") {
                        if let Ok(json) = serde_json::to_string(&snapshot) {
                            vapp.call_str("windowState", &json);
                            last_state = Some(json);
                        }
                    }
                    let id = win.id();
                    win.request_redraw();
                    self.window_labels.insert(label.clone(), id);
                    self.secondary_windows.insert(
                        id,
                        SecondaryWindow {
                            label,
                            window: win,
                            renderer,
                            app: vapp,
                            scene,
                            scroll: Default::default(),
                            snapshot: None,
                            pointer: (0.0, 0.0),
                            pointer_tracker: PointerTracker::default(),
                            title: config.title,
                            always_on_top: config.always_on_top,
                            visible: config.visible,
                            focused: true,
                            last_window_state_json: last_state,
                        },
                    );
                }
                HostAction::CloseWindow { label } => {
                    if label == "main" {
                        if let Some(el) = event_loop {
                            self.request_close(el);
                        }
                    } else if let Some(id) = self.window_labels.remove(&label) {
                        if let Some(sec) = self.secondary_windows.remove(&id) {
                            sec.app.unmount();
                        }
                    }
                }
                HostAction::FocusWindow { label } => {
                    if label == "main" {
                        if let Some(window) = &self.window {
                            window.focus_window();
                        }
                    } else if let Some(id) = self.window_labels.get(&label).copied() {
                        if let Some(sec) = self.secondary_windows.get(&id) {
                            sec.window.focus_window();
                        }
                    }
                }
            }
        }
    }

    fn sync_host_requests(&mut self, event_loop: Option<&ActiveEventLoop>) {
        if self.dev_error.is_some() { return; }
        self.app.sync();
        let Some(root_id) = self.app.tree().root else { return; };
        let Some(raw) = self.app.tree().get(root_id).and_then(|node| node.prop("__hostRequests")).map(str::to_string) else {
            return;
        };
        self.app.tree_mut().apply(&crabpad_runtime::vline::tree::Op::PatchProp {
            id: root_id,
            key: "__hostRequests".into(),
            value: None,
        });
        let requests = match parse_host_requests(&raw) {
            Ok(reqs) => reqs,
            Err(error) => {
                eprintln!("native: rejecting host requests: {error}");
                return;
            }
        };
        if requests.is_empty() { return; }
        let owner = self
            .window
            .as_ref()
            .and_then(|window| crabpad_runtime::platform::file_dialog_owner(window).ok())
            .unwrap_or(0);
        let open_windows = self.open_window_labels();
        let mut platform = SystemHostPlatform;
        let mut ctx = HostContext {
            identity: &self.app_identity,
            args: &self.launch_args,
            owner,
            window_label: "main",
            open_windows: &open_windows,
            capabilities: &self.capabilities,
            commands: &self.commands,
            store: &mut self.kv_store,
        };
        let mut responses = Vec::with_capacity(requests.len());
        let mut actions = Vec::new();
        for req in &requests {
            let outcome = dispatch_host_request(req, &mut ctx, &mut platform);
            responses.push(outcome.response);
            if let Some(action) = outcome.action {
                actions.push(action);
            }
        }
        if self.app.host().has_fn("hostResult") {
            if let Ok(json) = serde_json::to_string(&responses) {
                self.app.call_str("hostResult", &json);
                if let Some(window) = &self.window { window.request_redraw(); }
            }
        }
        if !actions.is_empty() {
            self.execute_host_actions(actions, event_loop);
        }
    }

    fn sync_secondary_windows(&mut self, event_loop: &ActiveEventLoop) {
        let ids: Vec<WindowId> = self.secondary_windows.keys().copied().collect();
        let mut actions = Vec::new();
        let mut close_ids = Vec::new();
        let open_windows = self.open_window_labels();
        let window_allowed = self.capabilities.allows_window_controls();
        for id in ids {
            let Some(sec) = self.secondary_windows.get_mut(&id) else { continue };
            sec.app.sync();
            if let Some(root_id) = sec.app.tree().root {
                if let Some(raw_cmds) = sec.app.tree().get(root_id).and_then(|n| n.prop("__windowCommands")).map(str::to_string) {
                    sec.app.tree_mut().apply(&crabpad_runtime::vline::tree::Op::PatchProp {
                        id: root_id,
                        key: "__windowCommands".into(),
                        value: None,
                    });
                    if let Ok(cmds) = parse_window_commands(&raw_cmds) {
                        let mut changed = false;
                        for cmd in &cmds {
                            if !window_allowed && !matches!(cmd, WindowCommand::CloseResponse { .. }) {
                                continue;
                            }
                            match execute_window_command(&sec.window, cmd, &mut sec.title, &mut sec.always_on_top, &mut sec.visible) {
                                WindowCommandOutcome::StateChanged => { changed = true; }
                                WindowCommandOutcome::RequestClose | WindowCommandOutcome::ForceExit => { close_ids.push(id); break; }
                                _ => {}
                            }
                        }
                        if changed {
                            let snap = WindowStateSnapshot::capture(&sec.window, &sec.title, sec.always_on_top, sec.visible, sec.focused);
                            if let Ok(json) = serde_json::to_string(&snap) {
                                if sec.last_window_state_json.as_deref() != Some(json.as_str()) && sec.app.host().has_fn("windowState") {
                                    sec.last_window_state_json = Some(json.clone());
                                    sec.app.call_str("windowState", &json);
                                }
                            }
                            sec.window.request_redraw();
                        }
                    }
                }
                if let Some(raw_reqs) = sec.app.tree().get(root_id).and_then(|n| n.prop("__hostRequests")).map(str::to_string) {
                    sec.app.tree_mut().apply(&crabpad_runtime::vline::tree::Op::PatchProp {
                        id: root_id,
                        key: "__hostRequests".into(),
                        value: None,
                    });
                    if let Ok(reqs) = parse_host_requests(&raw_reqs) {
                        let owner = crabpad_runtime::platform::file_dialog_owner(&sec.window).unwrap_or(0);
                        let mut platform = SystemHostPlatform;
                        let mut ctx = HostContext {
                            identity: &self.app_identity,
                            args: &self.launch_args,
                            owner,
                            window_label: &sec.label,
                            open_windows: &open_windows,
                            capabilities: &self.capabilities,
                            commands: &self.commands,
                            store: &mut self.kv_store,
                        };
                        let mut responses = Vec::with_capacity(reqs.len());
                        for req in &reqs {
                            let outcome = dispatch_host_request(req, &mut ctx, &mut platform);
                            responses.push(outcome.response);
                            if let Some(action) = outcome.action {
                                actions.push(action);
                            }
                        }
                        if sec.app.host().has_fn("hostResult") {
                            if let Ok(json) = serde_json::to_string(&responses) {
                                sec.app.call_str("hostResult", &json);
                                sec.window.request_redraw();
                            }
                        }
                    }
                }
            }
        }
        for id in close_ids {
            if let Some(sec) = self.secondary_windows.remove(&id) {
                self.window_labels.remove(&sec.label);
                sec.app.unmount();
            }
        }
        if !actions.is_empty() {
            self.execute_host_actions(actions, Some(event_loop));
        }
    }

    fn handle_secondary_window_event(&mut self, id: WindowId, event: WindowEvent) -> bool {
        if !self.secondary_windows.contains_key(&id) {
            return false;
        }
        match event {
            WindowEvent::CloseRequested => {
                if let Some(sec) = self.secondary_windows.remove(&id) {
                    self.window_labels.remove(&sec.label);
                    sec.app.unmount();
                }
            }
            WindowEvent::Resized(size) => {
                if let Some(sec) = self.secondary_windows.get_mut(&id) {
                    if size.width > 0 && size.height > 0 {
                        sec.renderer.resize(size.width, size.height);
                    }
                    let snap = WindowStateSnapshot::capture(&sec.window, &sec.title, sec.always_on_top, sec.visible, sec.focused);
                    if let Ok(json) = serde_json::to_string(&snap) {
                        if sec.last_window_state_json.as_deref() != Some(json.as_str()) && sec.app.host().has_fn("windowState") {
                            sec.last_window_state_json = Some(json.clone());
                            sec.app.call_str("windowState", &json);
                        }
                    }
                    sec.window.request_redraw();
                }
            }
            WindowEvent::Focused(focused) => {
                if let Some(sec) = self.secondary_windows.get_mut(&id) {
                    sec.focused = focused;
                    let snap = WindowStateSnapshot::capture(&sec.window, &sec.title, sec.always_on_top, sec.visible, sec.focused);
                    if let Ok(json) = serde_json::to_string(&snap) {
                        if sec.last_window_state_json.as_deref() != Some(json.as_str()) && sec.app.host().has_fn("windowState") {
                            sec.last_window_state_json = Some(json.clone());
                            sec.app.call_str("windowState", &json);
                        }
                    }
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                if let Some(sec) = self.secondary_windows.get_mut(&id) {
                    sec.pointer = (position.x as f32, position.y as f32);
                    sec.pointer_tracker.set_position(sec.pointer);
                    sec.window.request_redraw();
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if let Some(sec) = self.secondary_windows.get_mut(&id) {
                    if button == MouseButton::Left && state == ElementState::Released {
                        if let Some((tree, layout)) = &sec.snapshot {
                            if let Some(hit) = layout.hit_test_deep(tree, sec.pointer.0, sec.pointer.1) {
                                let dpi = sec.window.scale_factor() as f32;
                                sec.app.call_str_ret_arg("input", &serde_json::json!({
                                    "id": hit,
                                    "type": "click",
                                    "clientX": sec.pointer.0 / dpi,
                                    "clientY": sec.pointer.1 / dpi,
                                    "button": 0,
                                    "buttons": 0,
                                    "nativeActivation": true,
                                }).to_string());
                                sec.window.request_redraw();
                            }
                        }
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                if let Some(sec) = self.secondary_windows.get_mut(&id) {
                    sec.app.pump_timers();
                    let dpi = sec.window.scale_factor() as f32;
                    let pointer = crabpad_runtime::vline::tree::PointerState {
                        focus: None,
                        hover: sec.pointer_tracker.hover(),
                        active: sec.pointer_tracker.pressed(),
                    };
                    if let Ok(frame) = scene_at(
                        &mut sec.app,
                        &mut sec.renderer,
                        &mut self.font,
                        &mut self.swash,
                        &mut sec.scene,
                        dpi,
                        pointer,
                        None,
                        &mut sec.scroll,
                        Some(Instant::now()),
                    ) {
                        sec.snapshot = Some(frame);
                        sec.renderer.draw_to_surface();
                    }
                }
            }
            _ => {}
        }
        true
    }
}

// Diagnostic classification does not dispatch input or schedule work.
fn measurement_input_kind(event: &WindowEvent) -> Option<&'static str> {
    match event {
        WindowEvent::CursorEntered { .. } => Some("CursorEntered"),
        WindowEvent::CursorLeft { .. } => Some("CursorLeft"),
        WindowEvent::Focused(focused) => Some(if *focused { "Focused(true)" } else { "Focused(false)" }),
        WindowEvent::CursorMoved { .. } => Some("CursorMoved"),
        WindowEvent::MouseInput { .. } => Some("MouseInput"),
        WindowEvent::KeyboardInput { .. } => Some("KeyboardInput"),
        WindowEvent::MouseWheel { .. } => Some("MouseWheel"),
        WindowEvent::Touch(_) => Some("Touch"),
        WindowEvent::ModifiersChanged(_) => Some("ModifiersChanged"),
        WindowEvent::PinchGesture { .. } => Some("PinchGesture"),
        WindowEvent::PanGesture { .. } => Some("PanGesture"),
        WindowEvent::RotationGesture { .. } => Some("RotationGesture"),
        WindowEvent::DoubleTapGesture { .. } => Some("DoubleTapGesture"),
        WindowEvent::TouchpadPressure { .. } => Some("TouchpadPressure"),
        WindowEvent::HoveredFile(_) => Some("HoveredFile"),
        WindowEvent::HoveredFileCancelled => Some("HoveredFileCancelled"),
        WindowEvent::DroppedFile(_) => Some("DroppedFile"),
        WindowEvent::Ime(Ime::Commit(_)) => Some("ImeCommit"),
        WindowEvent::Ime(Ime::Preedit(_, _)) => Some("ImePreedit"),
        _ => None,
    }
}

fn diagnostic_native_event(event: &WindowEvent) -> bool {
    measurement_input_kind(event).is_some()
        || matches!(event, WindowEvent::CursorEntered { .. } | WindowEvent::CursorLeft { .. }
            | WindowEvent::Focused(_) | WindowEvent::RedrawRequested)
}

impl ApplicationHandler<HostEvent> for App {
    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: HostEvent) {
        match event {
            HostEvent::File(event) => { self.file_event(event); return; },
            HostEvent::Picker(event) => { self.picker_event(event); return; },
            HostEvent::Dev(DevEvent::Measure(id)) => {
                if let Some(snapshot) = self.measurement_snapshot(&id) { println!("native-measure: snapshot {snapshot}"); }
                return;
            }
            HostEvent::Dev(DevEvent::Update { root, snapshot }) => {
                if let Err(error) = self.update(root, snapshot) {
                    eprintln!("dev: REJECT {error}");
                    self.dev_error = Some(error);
                }
            }
            HostEvent::Dev(DevEvent::Error(error)) => { self.cancel_pointer(); self.cancel_file_hover(); self.dev_error = Some(error); }
            HostEvent::Dev(DevEvent::Close) => { self.cancel_pointer(); self.cancel_file_hover(); self.app.unmount(); self.loader.take(); self.file_worker.take(); self.picker_worker.take(); event_loop.exit(); return; }
        }
        if let Some(window) = &self.window { window.request_redraw(); }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() { return; }
        let window = Arc::new(create_configured_window(event_loop, &self.window_config, self.window_icon.clone()).expect("native window"));
        if self.system_media[0] { self.app.tree_mut().styles.dark=window.theme()==Some(winit::window::Theme::Dark); }
        self.renderer = Some(Renderer::new_windowed(window.clone()));
        let wake = window.clone();
        self.loader = Some(ImageLoader::spawn_scoped(self.app.tree().images.clone(), move || wake.request_redraw()));
        window.request_redraw();
        self.window = Some(window);
        self.push_window_state();
    }

    fn new_events(&mut self, _: &ActiveEventLoop, cause: StartCause) {
        self.measure_event(cause);
        if matches!(cause, StartCause::ResumeTimeReached { .. }) {
            if let Some(window) = &self.window { window.request_redraw(); }
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.flush_composition_clear();
        self.flush_file_drop();
        self.sync_file_requests();
        self.sync_window_commands(Some(event_loop));
        self.sync_host_requests(Some(event_loop));
        self.sync_secondary_windows(event_loop);
        self.discard_picker_requests();
        let deadline = self.next_deadline(Instant::now());
        if self.measurement_started.is_some() {
            if std::env::var("CRABPAD_DIAG_IDLE").ok().as_deref() == Some("1") && deadline != self.measured_next_deadline {
                eprintln!("[idle-diag] deadline elapsedMs={:.3} next={deadline:?}",
                    self.measurement_started.unwrap().elapsed().as_secs_f64() * 1000.0);
            }
            self.measured_next_deadline = deadline;
        }
        event_loop.set_control_flow(deadline.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, window_id: WindowId, event: WindowEvent) {
        if self.handle_secondary_window_event(window_id, event.clone()) {
            self.sync_secondary_windows(event_loop);
            return;
        }
        if let Some(record) = self.measurement_input_record(&event) {
            println!("native-measure: input {record}");
        }
        if std::env::var("CRABPAD_DIAG_POINTER").ok().as_deref() == Some("1")
            && diagnostic_native_event(&event) {
            let dpi = self.window.as_ref().map(|window| window.scale_factor() as f32).unwrap_or(1.0);
            eprintln!("[pointer-diag] incoming native_event={:?} pointer_inside={} physical_position={:?} dpi={:?} buttons={} pressed={:?} captured={:?} hover={:?} dom_focus={:?} snapshot_present={} dev_error_present={}",
                event, self.pointer_inside, self.pointer, dpi, self.pointer_tracker.buttons(), self.pointer_tracker.pressed(),
                self.pointer_tracker.captured(), self.pointer_tracker.hover(), self.focus, self.snapshot.is_some(), self.dev_error.is_some());
        }
        match event {
            WindowEvent::MouseWheel { delta, .. } if self.dev_error.is_none() => {
                let dpi = self.window.as_ref().map(|w| w.scale_factor() as f32).unwrap_or(1.0);
                let (mut x, mut y) = match delta { MouseScrollDelta::LineDelta(x, y) => (-x * 40.0 * dpi, -y * 40.0 * dpi), MouseScrollDelta::PixelDelta(p) => (-p.x as f32, -p.y as f32) };
                if self.modifiers.shift_key() && x == 0.0 { x = y; y = 0.0; }
                if let Some((tree, layout)) = &self.snapshot {
                    let id = layout.hit_test_deep(tree, self.pointer.0, self.pointer.1);
                    if self.scroll.wheel(tree, id, (x, y)) {
                        if let Some(window) = &self.window { window.request_redraw(); }
                    }
                }
            }
            WindowEvent::ModifiersChanged(modifiers) => self.modifiers = modifiers.state(),
            WindowEvent::KeyboardInput { event, .. } if self.dev_error.is_none() => self.key((&event).into()),
            WindowEvent::Ime(event) => self.ime(event),
            WindowEvent::HoveredFile(path) => self.file_hover(path),
            WindowEvent::HoveredFileCancelled => self.cancel_file_hover(),
            WindowEvent::DroppedFile(path) => self.file_drop(path),
            WindowEvent::CloseRequested => { self.request_close(event_loop); }
            event @ (WindowEvent::CursorMoved { .. } | WindowEvent::CursorEntered { .. } | WindowEvent::CursorLeft { .. }) => {
                self.pointer_motion_event(&event);
            }
            WindowEvent::Focused(focused) => {
                self.window_focused = focused;
                if !focused { self.cancel_pointer(); self.keyboard_pressed = None; self.cancel_composition(); }
                else if self.system_media[1] {
                    match crabpad_runtime::platform::reduced_motion() {
                        Ok(reduced) if reduced!=self.app.tree().styles.reduced_motion => {
                            self.app.tree_mut().styles.reduced_motion=reduced;
                            if let Some(window)=&self.window {window.request_redraw();}
                        },
                        Ok(_)=>{},Err(error)=>{self.error=Some(error);event_loop.exit();}
                    }
                }
                self.push_window_state();
            },
            WindowEvent::ThemeChanged(theme) if self.system_media[0] => {
                self.app.tree_mut().styles.dark=theme==winit::window::Theme::Dark;
                if let Some(window)=&self.window {window.request_redraw();}
            },
            WindowEvent::MouseInput { state, button, .. } if self.dev_error.is_none() => {
                self.mouse_input(state, button);
                self.sync_window_commands(Some(event_loop));
            }
            WindowEvent::Occluded(hidden) => self.set_occluded(hidden, Instant::now()),
            WindowEvent::Resized(size) => {
                self.set_window_size((size.width, size.height), Instant::now());
                if size.width > 0 && size.height > 0 {
                    if let Some(renderer) = &mut self.renderer { renderer.resize(size.width, size.height); }
                }
                self.push_window_state();
            }
            WindowEvent::RedrawRequested => if let Err(error) = self.redraw() { self.error = Some(error); event_loop.exit(); },
            _ => {}
        }
    }
}

fn run() -> Result<(), String> {
    let measurement_started=(std::env::var("CRABPAD_MEASURE").ok().as_deref()==Some("1")).then(Instant::now);
    let mut root = None;
    let mut check = false;
    let mut shot = None;
    let mut dev_pipe = false;
    let mut css_audit = None;
    let mut launch_args = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--audit-css" => css_audit = Some(args.next().ok_or("--audit-css requires a table path")?),
            "--root" => root = args.next().map(PathBuf::from),
            "--check" => check = true,
            "--dev-pipe" => dev_pipe = true,
            "--shot" => shot = args.next(),
            "--" => {
                launch_args.extend(args);
                break;
            }
            _ => return Err(format!("unknown argument: {arg}")),
        }
    }
    if let Some(file) = css_audit {
        if root.is_some() || check || shot.is_some() || dev_pipe { return Err("--audit-css cannot be combined with runtime modes".into()); }
        let source = std::fs::read_to_string(&file).map_err(|error| format!("{file}: {error}"))?;
        let report = crabpad_runtime::vline::diagnostics::audit(&source, &file)?;
        println!("{}", serde_json::to_string(&report).map_err(|error| error.to_string())?);
        return if report.failures == 0 { Ok(()) } else { Err(format!("CSS audit rejected {} declaration(s)", report.failures)) };
    }
    let root = root.unwrap_or(std::env::current_exe().map_err(|e| e.to_string())?.parent().ok_or("executable has no directory")?.to_path_buf());
    let package = PackageSnapshot::load(&root)?;
    let mut font = FontSystem::new();
    package.load_fonts(&mut font)?;
    let images = ImageContext::new(Roots { data_root: Some(root.clone()), exe_dir: Some(root.clone()) });
    let tree = Tree::with_resources(media_styles(&package,None)?, images);
    let host = VlineHost::from_source(&package.bundle, None, None);
    let mut app = VlineApp::mounted(host, tree);
    let win_cfg = window_config(&package)?;
    let win_icon = window_icon(&package, &win_cfg)?;
    let identity = app_identity(&package)?;
    let capabilities = capabilities_policy(&package)?;
    let kv_store = KvStore::new(identity.data_dir()?);
    let title = win_cfg.title.clone();
    let size = win_cfg.size();
    let window_always_on_top = win_cfg.always_on_top;
    let window_visible = win_cfg.visible;
    let mut swash = SwashCache::new();
    let mut canvas = Scene::new(&mut font);
    let mut scroll = crabpad_runtime::scroll::ScrollState::default();
    if check || shot.is_some() {
        let mut renderer = Renderer::new_offscreen(size.0, size.1);
        let mut decode_rounds = 0;
        let (_, layout) = loop {
            let frame = scene(&mut app, &mut renderer, &mut font, &mut swash, &mut canvas, 1.0, Default::default(), None, &mut scroll)?;
            let requests = app.tree().images.take_requests();
            if requests.is_empty() { break frame; }
            if decode_rounds == 8 {
                return Err(format!("image callbacks did not settle after {decode_rounds} decode rounds (pending={})", requests.len()));
            }
            for request in &requests { app.tree().images.load(request); }
            decode_rounds += 1;
        };
        if let Some(output) = shot {
            renderer.ensure_offscreen(); renderer.draw(renderer.offscreen_view()); renderer.poll_wait();
            let (w, h, pixels) = renderer.read_offscreen();
            let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(Path::new(&output)).map_err(|e| e.to_string())?;
            let mut encoder = png::Encoder::new(&mut file, w, h);
            encoder.set_color(png::ColorType::Rgba); encoder.set_depth(png::BitDepth::Eight);
            encoder.write_header().map_err(|e| e.to_string())?.write_image_data(&pixels).map_err(|e| e.to_string())?;
        }
        app.unmount();
        println!("native: PASS build={} nodes={} no-product-services", package.build_id, layout.rects.len());
        return Ok(());
    }
    let mut event_builder = EventLoop::<HostEvent>::with_user_event();
    #[cfg(windows)]
    { use winit::platform::windows::EventLoopBuilderExtWindows; event_builder.with_any_thread(true); }
    let event_loop = event_builder.build().map_err(|e| e.to_string())?;
    let script_hash = if dev_pipe {
        let identity: serde_json::Value = serde_json::from_slice(package.files.get("dev.json").ok_or("--dev-pipe requires a development build")?).map_err(|e| e.to_string())?;
        let proxy = event_loop.create_proxy();
        crabpad_runtime::dev::listen(root.parent().ok_or("development root has no parent")?.to_path_buf(), move |event| { let _ = proxy.send_event(HostEvent::Dev(event)); });
        Some(identity["scriptHash"].as_str().ok_or("development script identity missing")?.to_string())
    } else { None };
    let dev_revision = if dev_pipe { Some(DevRevision::from_package(&package)?) } else { None };
    let preferences=system_media(&package)?;
    let file_proxy = event_loop.create_proxy();
    let file_worker = crabpad_runtime::input::file_drop::FileWorker::spawn(move |event| { let _ = file_proxy.send_event(HostEvent::File(event)); });
    let picker_proxy = event_loop.create_proxy();
    let picker_worker = crabpad_runtime::input::file_picker::PickerWorker::spawn(
        |options| crabpad_runtime::platform::pick_files(&options),
        move |event| { let _ = picker_proxy.send_event(HostEvent::Picker(event)); });
    let mut window_app = App { app, font, swash, scene: canvas, window: None, renderer: None, snapshot: None, loader: None, animation_visible: true, animation_visibility: Default::default(),
        pointer: (0.0, 0.0), pointer_tracker: PointerTracker::default(), pointer_inside: true, pointer_syncing: false, keyboard_pressed: None, selecting: false, document_selection: None, file_worker: Some(file_worker), picker_worker: Some(picker_worker), pending_picker: None, picker_request: 0, file_hover_target: None, file_hover_active: false, file_hover_accepted: false,
            deferred_file_replies: Vec::new(), pending_file_paths: Vec::new(), pending_file_target: None, admitted_file_target: None, title, size, window_config: win_cfg, window_icon: win_icon, app_identity: identity, capabilities, commands: CommandRegistry::new(), launch_args, package_root: Some(root.clone()), package_snapshot: Some(Arc::new(package)), secondary_windows: HashMap::new(), window_labels: HashMap::new(), window_focused: true, window_always_on_top, window_visible, close_request_seq: 0, pending_close_request: None, last_window_state_json: None, kv_store, error: None,
        dev_error: None, script_hash, dev_revision, last_build: String::new(), focus: None, form: None, modifiers: ModifiersState::empty(), scroll, system_media:preferences, measurement_started, measured_input_events:0, rendered_frames:0, measured_wakeups:0, measured_deadline_wakeups:0, measured_next_deadline:None };
    window_app.last_build = window_app.package_snapshot.as_ref().unwrap().build_id.clone();
    if let Some(started) = window_app.measurement_started {
        let coverage = serde_json::json!({
            "schemaVersion": 1, "buildId": window_app.last_build,
            "elapsedMs": started.elapsed().as_secs_f64() * 1000.0,
            "diagnostics": std::env::var("CRABPAD_DIAG_POINTER").as_deref() == Ok("1"),
        });
        println!("native-measure: input-coverage {coverage}");
    }
    event_loop.run_app(&mut window_app).map_err(|e| e.to_string())?;
    if let Some(input) = window_app.measurement_input_complete() {
        println!("native-measure: input-complete {input}");
    }
    if let Some(started)=window_app.measurement_started {
        println!("native-measure: complete frames={} wakeups={} deadlineWakeups={} elapsedMs={:.3}",
            window_app.rendered_frames, window_app.measured_wakeups, window_app.measured_deadline_wakeups, started.elapsed().as_secs_f64()*1000.0);
    }
    match window_app.error { Some(error) => Err(error), None => Ok(()) }
}

fn main() {
    let result = std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(run).expect("native main thread").join();
    if let Err(error) = result.unwrap_or_else(|_| Err("native runtime panicked".into())) {
        eprintln!("native: FAIL {error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
#[path = "../../tests/support/paths.rs"]
mod paths;

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn measurement_input_diagnostics_cover_wheel_touch_and_pressure() {
        let device_id = winit::event::DeviceId::dummy();
        let events = [
            WindowEvent::MouseWheel { device_id, delta: MouseScrollDelta::LineDelta(0.0, 1.0), phase: winit::event::TouchPhase::Moved },
            WindowEvent::Touch(winit::event::Touch { device_id, phase: winit::event::TouchPhase::Moved,
                location: winit::dpi::PhysicalPosition::new(10.0, 10.0), force: None, id: 1 }),
            WindowEvent::TouchpadPressure { device_id, pressure: 0.5, stage: 1 },
        ];
        for event in events { assert!(diagnostic_native_event(&event), "missing native input provenance: {event:?}"); }
    }

    #[test]
    fn measurement_input_diagnostics_cover_ime_edits() {
        for event in [WindowEvent::Ime(Ime::Commit("unit".into())),
            WindowEvent::Ime(Ime::Preedit("unit".into(), Some((0, 4))))] {
            assert!(diagnostic_native_event(&event), "missing native IME edit provenance: {event:?}");
        }
    }

    #[test]
    fn measurement_input_diagnostics_cover_modifiers_and_gestures() {
        let device_id = winit::event::DeviceId::dummy();
        let events = [
            WindowEvent::ModifiersChanged(Default::default()),
            WindowEvent::PinchGesture { device_id, delta: 0.1, phase: winit::event::TouchPhase::Moved },
            WindowEvent::PanGesture { device_id, delta: winit::dpi::PhysicalPosition::new(1.0, 0.0), phase: winit::event::TouchPhase::Moved },
            WindowEvent::RotationGesture { device_id, delta: 1.0, phase: winit::event::TouchPhase::Moved },
            WindowEvent::DoubleTapGesture { device_id },
        ];
        for event in events { assert!(diagnostic_native_event(&event), "missing native gesture/modifier provenance: {event:?}"); }
    }

    #[test]
    fn measurement_input_diagnostics_cover_file_drag_lifecycle() {
        for event in [WindowEvent::HoveredFile(PathBuf::from("unit.txt")),
            WindowEvent::HoveredFileCancelled, WindowEvent::DroppedFile(PathBuf::from("unit.txt"))] {
            assert!(diagnostic_native_event(&event), "missing native file-drag provenance: {event:?}");
        }
    }

    #[test]
    fn measurement_input_diagnostics_preserve_existing_pointer_and_window_diagnostics() {
        let device_id = winit::event::DeviceId::dummy();
        let events = [WindowEvent::MouseInput { device_id, state: ElementState::Pressed, button: MouseButton::Left },
            WindowEvent::CursorMoved { device_id, position: winit::dpi::PhysicalPosition::new(10.0, 10.0) },
            WindowEvent::CursorEntered { device_id }, WindowEvent::CursorLeft { device_id },
            WindowEvent::Focused(true), WindowEvent::RedrawRequested];
        for event in events { assert!(diagnostic_native_event(&event), "existing diagnostic lost: {event:?}"); }
    }

    #[test]
    fn measurement_input_diagnostics_do_not_treat_ime_lifecycle_as_edit_input() {
        for event in [WindowEvent::Ime(Ime::Enabled), WindowEvent::Ime(Ime::Disabled)] {
            assert!(!diagnostic_native_event(&event), "system IME lifecycle is not an edit: {event:?}");
        }
    }

    #[test]
    fn measurement_event_counters_are_gated_and_do_not_change_the_idle_deadline() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let at = Instant::now();
            let mut app = state("globalThis.VLINE={mount(){return ''},take(){return ''},timerWaitMs(){return '-1'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}");
            let before = app.next_deadline(at);
            app.measure_event(StartCause::WaitCancelled { start: at, requested_resume: None });
            assert_eq!((app.measured_wakeups, app.measured_deadline_wakeups), (0, 0), "normal runtime has no telemetry work");
            app.measurement_started = Some(at);
            app.measure_event(StartCause::Init);
            app.measure_event(StartCause::WaitCancelled { start: at, requested_resume: None });
            app.measure_event(StartCause::ResumeTimeReached { start: at, requested_resume: at });
            app.measure_event(StartCause::Poll);
            assert_eq!((app.measured_wakeups, app.measured_deadline_wakeups), (4, 1));
            assert_eq!(app.next_deadline(at), before, "observing wakeups cannot introduce polling or redraw");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn measurement_snapshots_require_the_gate_and_preserve_idle_state() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = state("globalThis.VLINE={mount(){return ''},take(){return ''},timerWaitMs(){return '-1'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}");
            assert!(app.measurement_snapshot("idle-start").is_none(), "normal runtime cannot expose measurement snapshots");
            let started = Instant::now();
            app.measurement_started = Some(started);
            app.rendered_frames = 7;
            app.measured_wakeups = 12;
            app.measured_deadline_wakeups = 2;
            app.measured_input_events = 7;
            let before = (app.rendered_frames, app.measured_wakeups, app.measured_deadline_wakeups, app.measured_input_events, app.next_deadline(started));
            let snapshot = app.measurement_snapshot("idle-start").expect("gated real measurement snapshot");
            assert_eq!(snapshot["id"], "idle-start");
            assert_eq!(snapshot["buildId"], "A");
            assert_eq!(snapshot["frames"], 7);
            assert_eq!(snapshot["wakeups"], 12);
            assert_eq!(snapshot["deadlineWakeups"], 2);
            assert_eq!(snapshot["inputEvents"], 7);
            assert!(snapshot["elapsedMs"].as_f64().is_some_and(|value| value >= 0.0));
            assert_eq!(snapshot["nextDeadlineMs"], serde_json::Value::Null);
            assert_eq!(before, (app.rendered_frames, app.measured_wakeups, app.measured_deadline_wakeups, app.measured_input_events, app.next_deadline(started)),
                "observation cannot pump callbacks, redraw, increment counters or add a deadline");
            for invalid in ["", "../idle", "line\nbreak", &"x".repeat(65)] {
                assert!(app.measurement_snapshot(invalid).is_none(), "bounded snapshot identity: {invalid:?}");
            }
        }).unwrap().join().unwrap();
    }

    #[test]
    fn measurement_snapshots_do_not_execute_queued_author_jobs() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = state("globalThis.observedJobs=0;globalThis.VLINE={mount(){return ''},take(){return ''},timerWaitMs(){return '-1'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}");
            app.measurement_started = Some(Instant::now());
            app.app.host().ctx.with(|ctx| {
                ctx.eval::<(), _>("Promise.resolve().then(()=>{globalThis.observedJobs++})").unwrap();
            });
            let snapshot = app.measurement_snapshot("read-only").unwrap();
            let jobs = app.app.host().ctx.with(|ctx| ctx.eval::<u32, _>("globalThis.observedJobs").unwrap());
            assert_eq!(jobs, 0, "a read-only metric must not flush Vue/author microtasks");
            assert_eq!(snapshot["nextDeadlineMs"], serde_json::Value::Null);
            app.app.host().drain_jobs();
            assert_eq!(app.app.host().ctx.with(|ctx| ctx.eval::<u32, _>("globalThis.observedJobs").unwrap()), 1,
                "the existing runtime still executes the pending job at its actual pump boundary");
        }).unwrap().join().unwrap();
    }

    fn resolve_measurement_styles(app: &mut App, now: Instant) {
        let mut tree = app.app.tree().clone();
        assert_eq!(app.app.resolve_frame_styles(&mut tree, ThemeKind::Light, 960.0, 640.0, 1.0,
            &Default::default(), Default::default(), Some(now)), 0);
    }

    #[test]
    fn measurement_snapshots_do_not_confuse_idle_timer_or_drag_with_css() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = state("globalThis.VLINE={mount(){return ''},take(){return ''},timerWaitMs(){return '-1'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}");
            app.measurement_started = Some(Instant::now());
            let now = Instant::now() + Duration::from_secs(30);
            for (wait, drag) in [("-1", false), ("5", false), ("-1", true)] {
                app.app.host().ctx.with(|ctx| {
                    ctx.eval::<(), _>(format!("VLINE.timerWaitMs=()=>'{wait}'")).unwrap();
                });
                app.file_hover_active = drag;
                app.measured_next_deadline = app.next_deadline(now);
                let snapshot = app.measurement_snapshot("no-css").unwrap();
                assert!(snapshot.get("cssDeadlineMs").expect("every native snapshot must include explicit CSS deadline provenance").is_null(),
                    "timer wait={wait}, file drag={drag} cannot create CSS motion");
                assert_eq!(snapshot["nextDeadlineMs"].is_null(), wait == "-1" && !drag,
                    "the mixed scheduler is still independently observable");
                assert_eq!(app.app.css_deadline(), None);
            }
        }).unwrap().join().unwrap();
    }

    #[test]
    fn measurement_snapshots_separate_transition_clock_from_mixed_deadline() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = state("globalThis.VLINE={mount(){return ''},take(){return ''},timerWaitMs(){return '-1'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}");
            app.measurement_started = Some(Instant::now());
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fwidth\x1f20px\x1ey\x1f2\x1ftransition\x1fwidth 300ms linear"));
            let start = Instant::now() + Duration::from_secs(30);
            resolve_measurement_styles(&mut app, start);
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("y\x1f2\x1fwidth\x1f60px"));
            resolve_measurement_styles(&mut app, start);
            let css = app.app.css_deadline().expect("the real CSS transition must be active");
            let mixed = start + Duration::from_millis(1);
            assert!(css > mixed, "the control must distinguish CSS from an earlier unrelated wakeup");
            app.measured_next_deadline = Some(mixed);
            let snapshot = app.measurement_snapshot("transition-css").unwrap();
            let css_ms = snapshot.get("cssDeadlineMs").and_then(serde_json::Value::as_f64)
                .expect("active transition must serialize its actual CSS deadline");
            let mixed_ms = snapshot["nextDeadlineMs"].as_f64().unwrap();
            let expected_gap = css.duration_since(mixed).as_secs_f64() * 1000.0;
            assert!((css_ms - mixed_ms - expected_gap).abs() < 0.000001,
                "snapshot CSS and mixed deadlines must retain separate provenance on the same clock");
            assert_eq!(app.app.css_deadline(), Some(css), "reading the snapshot cannot advance CSS");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn measurement_snapshots_report_actual_keyframe_completion_as_idle_css() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = state("globalThis.VLINE={mount(){return ''},take(){return ''},timerWaitMs(){return '-1'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}");
            app.measurement_started = Some(Instant::now());
            app.app.tree_mut().styles = StyleSet::new("", "",
                "@cycle\t0\tbackground-color\t#000000\n@cycle\t10000\tbackground-color\t#ffffff\n", "");
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fbackground-color\x1f#101010\x1ey\x1f2\x1fanimation\x1fcycle 300ms linear 1"));
            let start = Instant::now() + Duration::from_secs(30);
            resolve_measurement_styles(&mut app, start);
            let css = app.app.css_deadline().expect("the real keyframe timeline must be active");
            app.measured_next_deadline = Some(start + Duration::from_millis(1));
            let snapshot = app.measurement_snapshot("keyframe-css").unwrap();
            assert!(snapshot.get("cssDeadlineMs").and_then(serde_json::Value::as_f64).is_some_and(|value| value > 0.0),
                "keyframes must expose their real CSS deadline");
            assert_eq!(app.app.css_deadline(), Some(css));
            resolve_measurement_styles(&mut app, start + Duration::from_millis(300));
            assert_eq!(app.app.css_deadline(), None, "completed keyframes return to idle CSS");
            let snapshot = app.measurement_snapshot("keyframe-done").unwrap();
            assert!(snapshot.get("cssDeadlineMs").expect("idle CSS must stay explicit").is_null());
            assert!(snapshot["nextDeadlineMs"].as_f64().is_some(), "a stale mixed wakeup cannot keep CSS active");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn measurement_snapshots_saturate_overdue_css_without_pumping_the_timeline() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = state("globalThis.observedJobs=0;globalThis.VLINE={mount(){return ''},take(){return ''},timerWaitMs(){return '-1'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}");
            app.measurement_started = Some(Instant::now());
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fwidth\x1f20px\x1ey\x1f2\x1ftransition\x1fwidth 300ms linear"));
            let start = Instant::now() - Duration::from_secs(1);
            resolve_measurement_styles(&mut app, start);
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("y\x1f2\x1fwidth\x1f60px"));
            resolve_measurement_styles(&mut app, start);
            let css = app.app.css_deadline().expect("overdue CSS is still pending before its actual frame pump");
            assert!(css < Instant::now());
            app.app.host().ctx.with(|ctx| { ctx.eval::<(), _>("Promise.resolve().then(()=>{observedJobs++})").unwrap(); });
            let snapshot = app.measurement_snapshot("css-overdue").unwrap();
            assert_eq!(snapshot.get("cssDeadlineMs").and_then(serde_json::Value::as_f64), Some(0.0),
                "an overdue deadline is zero, never negative, missing or fabricated idle");
            assert_eq!(app.app.css_deadline(), Some(css), "snapshot must not finish the transition");
            assert_eq!(app.app.host().ctx.with(|ctx| ctx.eval::<u32, _>("observedJobs").unwrap()), 0,
                "snapshot must not execute queued author work");
            assert_eq!((app.rendered_frames, app.measured_wakeups, app.measured_deadline_wakeups), (0, 0, 0));
        }).unwrap().join().unwrap();
    }

    #[test]
    fn fractional_timer_deadlines_remain_armed_without_external_input() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = state("globalThis.calls=0;globalThis.due=null;globalThis.VLINE={mount(){return ''},take(){return ''},timerWaitMs(){return String(due===null?-1:Math.max(0,due-__vlineNowMs()))},pumpTimers(){if(due!==null&&__vlineNowMs()>=due){calls++;due=null}},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}");
            let clock = app.app.host().frame_clock();
            clock.freeze();
            app.app.host().ctx.with(|ctx| { ctx.eval::<(), _>("due=__vlineNowMs()+0.5").unwrap(); });
            let now = clock.now();
            assert_eq!(app.next_deadline(now), Some(now + Duration::from_millis(1)),
                "fractional JavaScript wait must arm the native loop, not silently become idle");
            assert_eq!(app.app.pump_timers(), 0);
            assert_eq!(app.app.host().ctx.with(|ctx| ctx.eval::<u32, _>("calls").unwrap()), 0, "not before the real due time");
            clock.advance(Duration::from_millis(1));
            app.app.pump_timers();
            assert_eq!(app.app.host().ctx.with(|ctx| ctx.eval::<u32, _>("calls").unwrap()), 1, "deadline pump runs without any mouse/key event");
            assert_eq!(app.next_deadline(clock.now()), None, "completed timer returns to Wait");
            for (raw, expected) in [("0", Some(1)), ("0.5", Some(1)), ("25.25", Some(26)), (" 300.1 ", Some(301)),
                ("-1", None), ("", None), ("NaN", None), ("Infinity", None)] {
                app.app.host().ctx.with(|ctx| {
                    ctx.eval::<(), _>(format!("VLINE.timerWaitMs=()=>{}", serde_json::to_string(raw).unwrap())).unwrap();
                });
                assert_eq!(app.next_deadline(now).map(|at| at.duration_since(now).as_millis()), expected, "wait={raw:?}");
            }
        }).unwrap().join().unwrap();
    }

    #[test]
    fn measurement_snapshots_include_actual_native_nodes_and_quickjs_heap() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = state("globalThis.VLINE={mount(){return ''},take(){return ''},timerWaitMs(){return '-1'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}");
            app.measurement_started = Some(Instant::now());
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-"));
            let memory = app.app.host().rt.memory_usage();
            let snapshot = app.measurement_snapshot("hmr-before").unwrap();
            assert_eq!(snapshot["resources"]["nodes"], 2, "count actual retained native nodes");
            assert_eq!(snapshot["resources"]["jsUsedBytes"], memory.memory_used_size);
            assert_eq!(snapshot["resources"]["jsAllocatedBytes"], memory.malloc_size);
            assert_eq!(snapshot["resources"]["jsObjects"], memory.obj_count);
            assert!(snapshot["resources"]["jsUsedBytes"].as_i64().unwrap() > 0);
        }).unwrap().join().unwrap();
    }

    fn package(build: &str, revision: u64) -> PackageSnapshot {
        let identity = serde_json::json!({
            "sessionId": "test-session", "revision": revision,
            "scriptHash": "a".repeat(64), "patches": [],
        });
        PackageSnapshot { build_id: build.into(), bundle: String::new(), author_styles: String::new(), component_styles: String::new(),
            files: BTreeMap::from([("dev.json".into(), identity.to_string().into_bytes())]) }
    }

    #[test]
    fn measurement_input_records_are_gated_and_share_the_snapshot_clock() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut state = state("globalThis.VLINE={mount(){return ''},take(){return ''},timerWaitMs(){return '-1'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}");
            let event = WindowEvent::Ime(Ime::Commit("中文".into()));
            assert!(state.measurement_input_record(&event).is_none());
            assert!(state.measurement_input_complete().is_none());
            assert_eq!(state.measured_input_events, 0);
            state.measurement_started = Some(Instant::now() - Duration::from_millis(20));
            let first = state.measurement_input_record(&event).unwrap();
            let snapshot = state.measurement_snapshot("input-boundary").unwrap();
            let second = state.measurement_input_record(&WindowEvent::Ime(Ime::Preedit("中".into(), None))).unwrap();
            let complete = state.measurement_input_complete().unwrap();
            assert_eq!(first["buildId"], snapshot["buildId"]);
            assert_eq!(first["sequence"], 1);
            assert_eq!(snapshot["inputEvents"], 1, "the snapshot watermark must include every earlier input record");
            assert_eq!(second["sequence"], 2);
            assert_eq!(first["kind"], "ImeCommit");
            assert_eq!(second["kind"], "ImePreedit");
            assert_eq!(complete["inputEvents"], 2);
            assert!(first["elapsedMs"].as_f64().unwrap() >= 20.0);
            assert!(first["elapsedMs"].as_f64().unwrap() <= snapshot["elapsedMs"].as_f64().unwrap());
            assert!(snapshot["elapsedMs"].as_f64().unwrap() <= second["elapsedMs"].as_f64().unwrap());
            assert!(second["elapsedMs"].as_f64().unwrap() <= complete["elapsedMs"].as_f64().unwrap());
        }).unwrap().join().unwrap();
    }

    #[test]
    fn measurement_input_records_include_window_entry_exit_and_focus_changes() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let device_id = winit::event::DeviceId::dummy();
            let mut state = state(r#"globalThis.VLINE={mount(){return ''},take(){return ''},timerWaitMs(){return '-1'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}"#);
            state.measurement_started = Some(Instant::now());
            let events = [WindowEvent::CursorEntered { device_id }, WindowEvent::CursorLeft { device_id },
                WindowEvent::Focused(true), WindowEvent::Focused(false)];
            let expected = ["CursorEntered", "CursorLeft", "Focused(true)", "Focused(false)"];
            for (event, expected) in events.into_iter().zip(expected) {
                let record = state.measurement_input_record(&event)
                    .unwrap_or_else(|| panic!("window/focus input was not recorded: {event:?}"));
                assert_eq!(record["kind"], expected);
            }
            assert_eq!(state.measured_input_events, 4);
        }).unwrap().join().unwrap();
    }

    #[test]
    fn measurement_input_records_do_not_count_redraw_or_ime_lifecycle_as_input() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut state = state("globalThis.VLINE={mount(){return ''},take(){return ''},timerWaitMs(){return '-1'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}");
            state.measurement_started = Some(Instant::now());
            for event in [WindowEvent::RedrawRequested,
                WindowEvent::Ime(Ime::Enabled), WindowEvent::Ime(Ime::Disabled)] {
                assert!(state.measurement_input_record(&event).is_none());
            }
            assert_eq!(state.measured_input_events, 0);
            let record = state.measurement_input_record(&WindowEvent::HoveredFileCancelled).unwrap();
            assert_eq!(record["kind"], "HoveredFileCancelled");
            assert_eq!(record["sequence"], 1);
            assert_eq!(state.rendered_frames, 0);
            assert_eq!(state.measured_wakeups, 0);
            assert!(state.measured_next_deadline.is_none());
        }).unwrap().join().unwrap();
    }

    #[test]
    fn explicit_media_configuration_and_system_preferences_are_readable_and_validated() {
        let mut package=package("M",1);
        package.files.insert("native.config.json".into(),br#"{"colorScheme":"dark","reducedMotion":"reduce"}"#.to_vec());
        let styles=media_styles(&package,None).unwrap();
        assert!(styles.dark && styles.reduced_motion);
        assert_eq!(system_media(&package).unwrap(),[false,false]);
        for key in ["colorScheme","reducedMotion"] {
            package.files.insert("native.config.json".into(),serde_json::json!({key:"invalid"}).to_string().into_bytes());
            assert!(media_styles(&package,None).is_err(),"invalid {key} is not silently defaulted");
        }
        #[cfg(windows)]
        println!("native-media: Windows reduced motion={}",crabpad_runtime::platform::reduced_motion().unwrap());
    }

    fn state(source: &str) -> App {
        let mut font = FontSystem::new();
        let app = VlineApp::from_source(source, None, None);
        let scene = Scene::new(&mut font);
        App { app, font, swash: SwashCache::new(), scene, window: None, renderer: None, snapshot: None,
            loader: None, animation_visible: true, animation_visibility: Default::default(), pointer: (0.0, 0.0), pointer_tracker: PointerTracker::default(), pointer_inside: true, pointer_syncing: false, keyboard_pressed: None, selecting: false, document_selection: None, file_worker: None, picker_worker: None, pending_picker: None, picker_request: 0, file_hover_target: None, file_hover_active: false, file_hover_accepted: false,
            deferred_file_replies: Vec::new(), pending_file_paths: Vec::new(), pending_file_target: None, admitted_file_target: None, title: String::new(), size: (960, 640), window_config: WindowConfig::default(), window_icon: None, app_identity: AppIdentity::default(), capabilities: CapabilityPolicy::allow_all(), commands: CommandRegistry::new(), launch_args: Vec::new(), package_root: None, package_snapshot: None, secondary_windows: HashMap::new(), window_labels: HashMap::new(), window_focused: true, window_always_on_top: false, window_visible: true, close_request_seq: 0, pending_close_request: None, last_window_state_json: None, kv_store: KvStore::new(paths::scratch().join(format!("crabpad-native-unit-store-{}", std::process::id()))), error: None,
            dev_error: None, script_hash: Some("a".repeat(64)), dev_revision: Some(DevRevision { session_id: "test-session".into(), revision: 1 }),
            last_build: "A".into(), focus: None, form: None, modifiers: ModifiersState::empty(), scroll: Default::default(), system_media:[false,false], measurement_started:None, measured_input_events:0, rendered_frames:0, measured_wakeups:0, measured_deadline_wakeups:0, measured_next_deadline:None }
    }

    #[test]
    fn css_keyframe_frames_drive_native_pixels_and_deadlines_without_js_timers() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            use crabpad_runtime::vline::parse_ops;
            let mut state = state("globalThis.VLINE={mount(){return ''},take(){return ''},timerWaitMs(){return '-1'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}");
            state.app.tree_mut().styles = crabpad_runtime::vline::cssrules::StyleSet::new("", "",
                "@cycle\t0\tbackground-color\t#000000\n@cycle\t10000\tbackground-color\t#ffffff\n", "");
            state.app.tree_mut().replay(&parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fposition\x1fabsolute\x1ey\x1f2\x1fwidth\x1f20px\x1ey\x1f2\x1fheight\x1f20px\x1ey\x1f2\x1fbackground-color\x1f#101010\x1ey\x1f2\x1fanimation\x1fcycle 200ms linear 2"));
            let mut renderer = Renderer::new_offscreen(60, 40);
            let start = Instant::now();
            for (ms, shade) in [(0, 0i32), (50, 64), (100, 128), (150, 191), (200, 0), (300, 128), (400, 16), (500, 16)] {
                let time = start + Duration::from_millis(ms);
                scene_at(&mut state.app, &mut renderer, &mut state.font, &mut state.swash, &mut state.scene,
                    1.0, Default::default(), None, &mut state.scroll, Some(time)).unwrap();
                renderer.ensure_offscreen(); renderer.draw(renderer.offscreen_view()); renderer.poll_wait();
                let (width, _, pixels) = renderer.read_offscreen();
                let at = (10 * width as usize + 10) * 4;
                assert!(pixels[at..at + 3].iter().all(|channel| (*channel as i32 - shade).abs() <= 1),
                    "keyframe frame {ms}ms actual={:?} expected={shade}", &pixels[at..at + 4]);
                if ms < 400 { assert!(state.next_deadline(time).is_some_and(|at| at > time && at <= time + Duration::from_millis(17))); }
                else { assert_eq!(state.next_deadline(time), None, "fill-less animation ends into idle at {ms}ms"); }
                assert_eq!(state.app.sync(), 0, "no Vue timer or op is needed to advance keyframes");
            }
        }).unwrap().join().unwrap();
    }

    #[test]
    fn css_transition_frames_drive_native_pixels_geometry_and_deadlines_without_js_timers() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            use crabpad_runtime::vline::parse_ops;
            let mut state = state("globalThis.VLINE={mount(){return ''},take(){return ''},timerWaitMs(){return '-1'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}");
            state.app.tree_mut().replay(&parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fposition\x1fabsolute\x1ey\x1f2\x1fwidth\x1f20px\x1ey\x1f2\x1fheight\x1f20px\x1ey\x1f2\x1fbackground-color\x1f#000000\x1ey\x1f2\x1ftransition\x1fwidth 100ms linear, background-color 100ms linear"));
            let mut renderer = Renderer::new_offscreen(80, 40);
            let start = Instant::now();
            scene_at(&mut state.app, &mut renderer, &mut state.font, &mut state.swash, &mut state.scene,
                1.0, Default::default(), None, &mut state.scroll, Some(start)).unwrap();
            state.app.tree_mut().replay(&parse_ops("y\x1f2\x1fwidth\x1f60px\x1ey\x1f2\x1fbackground-color\x1f#ffffff"));
            for (ms, expected_width, shade) in [(0, 20.0, 0i32), (50, 40.0, 128), (100, 60.0, 255)] {
                let time = start + Duration::from_millis(ms);
                let (tree, layout) = scene_at(&mut state.app, &mut renderer, &mut state.font, &mut state.swash, &mut state.scene,
                    1.0, Default::default(), None, &mut state.scroll, Some(time)).unwrap();
                assert_eq!(layout.rects[&2].w, expected_width, "native transition geometry at {ms}ms");
                assert_eq!(layout.hit_test_deep(&tree, expected_width - 1.0, 10.0), Some(2));
                assert_ne!(layout.hit_test_deep(&tree, expected_width + 1.0, 10.0), Some(2));
                renderer.ensure_offscreen(); renderer.draw(renderer.offscreen_view()); renderer.poll_wait();
                let (width, _, pixels) = renderer.read_offscreen();
                let at = (10 * width as usize + 10) * 4;
                assert!(pixels[at..at + 3].iter().all(|channel| (*channel as i32 - shade).abs() <= 1),
                    "native transition {ms}ms actual={:?} expected={shade}", &pixels[at..at + 4]);
                if ms < 100 { assert!(state.next_deadline(time).is_some_and(|at| at > time && at <= time + Duration::from_millis(17))); }
                else { assert_eq!(state.next_deadline(time), None); }
                assert_eq!(state.app.sync(), 0, "no Vue timer or op is needed to advance CSS");
            }
        }).unwrap().join().unwrap();
    }

    #[test]
    fn image_completion_replays_before_scene_without_geometry_callback() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let source = r#"
                let ops='c\x1f1\x1fROOT\x1ec\x1f2\x1fimg\x1ei\x1f2\x1f1\x1f-\x1ep\x1f2\x1fsrc\x1ffixture\x1ep\x1f2\x1f__imageRequest\x1f1\x1ec\x1f3\x1flabel\x1ei\x1f3\x1f1\x1f-\x1es\x1f3\x1fwaiting';
                globalThis.VLINE={mount(){return ''},take(){const value=ops;ops='';return value},
                  imageState(json){for(const state of JSON.parse(json)){if(state.status==='ready'){ops+='s\x1f3\x1fready\x1er\x1f2\x1e'}}return ''},
                  diag(){return '{"error":"","warn":""}'},unmount(){return ''}};
            "#;
            let mut state = state(source);
            state.app.tree().images.note("fixture");
            let request = state.app.tree().images.take_requests().pop().unwrap();
            assert!(state.app.tree().images.complete(&request, Ok(crabpad_runtime::render::image::Asset::Raster {
                w: 1, h: 1, rgba: Arc::from([255, 0, 0, 255]),
            })));
            state.renderer = Some(Renderer::new_offscreen(100, 100));
            let (tree, layout) = state.compose_frame(1.0).unwrap();
            assert_eq!(tree.get(3).unwrap().text, "ready", "image callback must reach the presented snapshot");
            assert!(tree.get(2).is_none() && !layout.rects.contains_key(&2), "image removed in load callback must not be presented");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn animation_frames_redraw_without_js_ops_and_hidden_images_disarm_deadlines() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            use crabpad_runtime::render::image::{Asset, ImageFrame};
            use crabpad_runtime::vline::parse_ops;
            let mut state = state("globalThis.VLINE={mount(){return ''},take(){return ''},timerWaitMs(){return '-1'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}");
            state.app.tree_mut().replay(&parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1fimg\x1ei\x1f2\x1f1\x1f-\x1ep\x1f2\x1fsrc\x1fanimated\x1ey\x1f2\x1fwidth\x1f20px\x1ey\x1f2\x1fheight\x1f20px"));
            let context = state.app.tree().images.clone();
            context.note("animated");
            let request = context.take_requests().pop().unwrap();
            context.complete(&request, Ok(Asset::Animated { w: 1, h: 1, natural: [1, 1], plays: Some(1),
                frames: [[255, 0, 0, 255], [0, 255, 0, 255]].into_iter().map(|color| ImageFrame { rgba: Arc::from(color), duration_ms: 30 }).collect() }));
            let mut renderer = Renderer::new_offscreen(50, 50);
            let start = Instant::now();
            for (ms, wanted) in [(0, [255, 0, 0, 255]), (30, [0, 255, 0, 255]), (60, [0, 255, 0, 255])] {
                let time = start + Duration::from_millis(ms);
                scene_at(&mut state.app, &mut renderer, &mut state.font, &mut state.swash, &mut state.scene,
                    1.0, Default::default(), None, &mut state.scroll, Some(time)).unwrap();
                renderer.ensure_offscreen(); renderer.draw(renderer.offscreen_view()); renderer.poll_wait();
                let (width, _, pixels) = renderer.read_offscreen();
                let at = (10 * width as usize + 10) * 4;
                assert_eq!(&pixels[at..at + 4], &wanted, "animation host elapsed={ms}");
                assert_eq!(state.next_deadline(time), if ms < 60 { Some(start + Duration::from_millis(ms + 30)) } else { None });
                assert_eq!(state.app.sync(), 0, "clock-driven redraw cannot require Vue mutation ops");
            }
            context.invalidate();
            context.note("animated");
            let request = context.take_requests().pop().unwrap();
            context.complete(&request, Ok(Asset::Animated { w: 1, h: 1, natural: [1, 1], plays: None,
                frames: [[255, 0, 0, 255], [0, 255, 0, 255]].into_iter().map(|color| ImageFrame { rgba: Arc::from(color), duration_ms: 30 }).collect() }));
            scene_at(&mut state.app, &mut renderer, &mut state.font, &mut state.swash, &mut state.scene,
                1.0, Default::default(), None, &mut state.scroll, Some(start)).unwrap();
            assert!(state.next_deadline(start).is_some());
            state.app.tree_mut().replay(&parse_ops("y\x1f2\x1fdisplay\x1fnone"));
            scene_at(&mut state.app, &mut renderer, &mut state.font, &mut state.swash, &mut state.scene,
                1.0, Default::default(), None, &mut state.scroll, Some(start + Duration::from_millis(10))).unwrap();
            assert_eq!(state.next_deadline(start + Duration::from_millis(10)), None);
        }).unwrap().join().unwrap();
    }

    #[test]
    fn hidden_native_window_pauses_image_clock_and_restores_without_catchup() {
        use crabpad_runtime::render::image::{Asset, ImageFrame};
        let mut state = state("globalThis.VLINE={mount(){return ''},take(){return ''},timerWaitMs(){return '500'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}");
        let context = state.app.tree().images.clone();
        context.note("animation");
        let request = context.take_requests().pop().unwrap();
        context.complete(&request, Ok(Asset::Animated { w: 1, h: 1, natural: [1, 1], plays: None,
            frames: [[255, 0, 0, 255], [0, 255, 0, 255]].into_iter().map(|color| ImageFrame { rgba: Arc::from(color), duration_ms: 30 }).collect() }));
        let start = Instant::now();
        context.present_at(&["animation"], Some(start));
        state.set_animation_visible(false, start + Duration::from_millis(10));
        assert_eq!(context.animation_deadline(), None);
        assert_eq!(state.next_deadline(start + Duration::from_secs(2)), None, "minimized/occluded window cannot keep a timer redraw loop");
        state.set_animation_visible(true, start + Duration::from_secs(2));
        context.present_at(&["animation"], Some(start + Duration::from_secs(2)));
        assert_eq!(state.next_deadline(start + Duration::from_secs(2)), Some(start + Duration::from_millis(2020)));
    }

    #[test]
    fn occluded_native_window_does_not_resume_on_a_nonzero_resize() {
        let mut state = state("globalThis.VLINE={mount(){return ''},take(){return ''},timerWaitMs(){return '30'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}");
        let now = Instant::now();
        state.set_occluded(true, now);
        state.set_window_size((320, 240), now);
        assert_eq!(state.next_deadline(now), None, "resize is not proof the occlusion ended");
        state.set_occluded(false, now);
        assert_eq!(state.next_deadline(now), Some(now + Duration::from_millis(30)));
        state.set_window_size((0, 0), now);
        state.set_occluded(false, now);
        assert_eq!(state.next_deadline(now), None, "unoccluded does not make a zero-sized surface drawable");
        state.set_window_size((320, 240), now);
        assert_eq!(state.next_deadline(now), Some(now + Duration::from_millis(30)));
    }

    fn mouse_state() -> App {
        let source = "let events=[];globalThis.VLINE={mount(){return ''},take(){return ''},input(json){const e=JSON.parse(json);events.push(e);return (e.type==='mousedown' && globalThis.preventDown) || e.type===globalThis.preventType ? '1' : '0'},tap(id,json){events.push({id,...JSON.parse(json)});return 1},events(){return JSON.stringify(events)},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}";
        let mut state = state(source);
        state.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1fbutton\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fwidth\x1f100px\x1ey\x1f2\x1fheight\x1f40px"));
        let tree = state.app.tree().clone();
        let layout = VLayout::build_with_font(&tree, 300.0, 120.0, Some(&mut state.font)).unwrap();
        state.snapshot = Some((tree, layout));
        state.pointer = (10.0, 10.0);
        state
    }

    #[test]
    fn mouse_dispatches_deep_target_without_a_direct_press_listener() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut state = mouse_state();
            state.mouse_input(ElementState::Pressed, MouseButton::Left);
            state.mouse_input(ElementState::Released, MouseButton::Left);
            let events: Vec<serde_json::Value> = serde_json::from_str(&state.app.call_str_ret_arg("events", "")).unwrap();
            let presses: Vec<_> = events.iter().filter(|event| ["mousedown", "mouseup", "click"].contains(&event["type"].as_str().unwrap_or(""))).collect();
            assert_eq!(presses.iter().map(|event| event["type"].as_str().unwrap()).collect::<Vec<_>>(), ["mousedown", "mouseup", "click"], "capture-only/window delegated listeners still require a real target event");
            assert!(presses.iter().all(|event| event["id"] == 2));
        }).unwrap().join().unwrap();
    }

    #[test]
    fn mouse_default_focus_respects_prevent_default() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut state = mouse_state();
            state.app.host().ctx.with(|ctx| ctx.globals().set("preventDown", true).unwrap());
            state.mouse_input(ElementState::Pressed, MouseButton::Left);
            assert_eq!(state.focus, None, "mousedown preventDefault must suppress the default focus change");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn right_mouse_dispatches_context_menu_with_button_and_modifiers() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut state = mouse_state();
            state.modifiers = ModifiersState::SHIFT | ModifiersState::CONTROL;
            state.mouse_input(ElementState::Pressed, MouseButton::Right);
            state.mouse_input(ElementState::Released, MouseButton::Right);
            let events: Vec<serde_json::Value> = serde_json::from_str(&state.app.call_str_ret_arg("events", "")).unwrap();
            let menu = events.iter().find(|event| event["type"] == "contextmenu").expect("right release dispatches contextmenu");
            assert_eq!(menu["button"], 2);
            assert_eq!(menu["buttons"], 0);
            assert_eq!(menu["ctrl"], true);
            assert_eq!(menu["shift"], true);
            assert!(!events.iter().any(|event| event["type"] == "click"));
        }).unwrap().join().unwrap();
    }

    fn keyboard_state() -> App {
        let source = "let events=[];globalThis.VLINE={mount(){return ''},take(){return ''},input(json){const e=JSON.parse(json);events.push(e);return e.type==='keydown' && globalThis.preventKey===e.key ? '1' : '0'},tap(id,json){events.push({id,...JSON.parse(json)});return 1},events(){return JSON.stringify(events)},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}";
        let mut app = state(source);
        app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1finput\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fwidth\x1f120px\x1ey\x1f2\x1fheight\x1f40px\x1ec\x1f3\x1fbutton\x1ei\x1f3\x1f1\x1f-\x1ey\x1f3\x1fwidth\x1f120px\x1ey\x1f3\x1fheight\x1f40px"));
        let tree = app.app.tree().clone();
        let layout = VLayout::build_with_font(&tree, 300.0, 120.0, Some(&mut app.font)).unwrap();
        app.snapshot = Some((tree, layout));
        app.focus_node(Some(2));
        app
    }

    fn send_key(app: &mut App, key: Key, state: ElementState, text: Option<&str>, repeat: bool) {
        let code = winit::keyboard::PhysicalKey::Code(winit::keyboard::KeyCode::KeyA);
        app.key(crabpad_runtime::input::KeyboardInput { key: &key, code: &code, text, state, repeat,
            location: winit::keyboard::KeyLocation::Standard });
    }

    #[test]
    fn keyboard_tab_is_dispatched_before_its_cancellable_default_focus_move() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = keyboard_state();
            app.app.host().ctx.with(|ctx| ctx.globals().set("preventKey", "Tab").unwrap());
            send_key(&mut app, Key::Named(NamedKey::Tab), ElementState::Pressed, None, false);
            assert_eq!(app.focus, Some(2), "keydown preventDefault must stop Tab before focus changes");
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            assert!(events.iter().any(|event| event["type"] == "keydown" && event["key"] == "Tab" && event["id"] == 2));
            app.app.host().ctx.with(|ctx| ctx.globals().set("preventKey", "").unwrap());
            send_key(&mut app, Key::Named(NamedKey::Tab), ElementState::Pressed, None, false);
            assert_eq!(app.focus, Some(3));
            send_key(&mut app, Key::Named(NamedKey::Tab), ElementState::Released, None, false);
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            assert_eq!(events.last().unwrap()["type"], "keyup");
            assert_eq!(events.last().unwrap()["id"], 3, "Tab keyup targets the newly focused control");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn keyboard_keyup_and_metadata_do_not_apply_editing_twice() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = keyboard_state();
            app.modifiers = ModifiersState::SUPER;
            send_key(&mut app, Key::Named(NamedKey::F2), ElementState::Pressed, None, true);
            send_key(&mut app, Key::Named(NamedKey::F2), ElementState::Released, None, false);
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            let keys: Vec<_> = events.iter().filter(|event| event["key"] == "F2").collect();
            assert_eq!(keys.len(), 2, "both keyboard phases must be delivered");
            assert_eq!(keys[0]["code"], "KeyA");
            assert_eq!(keys[0]["meta"], true);
            assert_eq!(keys[0]["repeat"], true);
            assert_eq!(keys[1]["type"], "keyup");
            app.modifiers = ModifiersState::empty();
            send_key(&mut app, Key::Character("你".into()), ElementState::Pressed, Some("你"), false);
            send_key(&mut app, Key::Character("你".into()), ElementState::Released, Some("你"), false);
            assert_eq!(app.form.as_ref().unwrap().input.text(), "你");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn keyboard_composition_metadata_and_shortcuts_do_not_insert_control_text() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = keyboard_state();
            app.form.as_mut().unwrap().input.set_preedit("ni", Some((2, 2)));
            send_key(&mut app, Key::Named(NamedKey::ArrowLeft), ElementState::Pressed, None, false);
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            assert_eq!(events.last().unwrap()["composing"], true);
            app.cancel_composition();
            app.modifiers = ModifiersState::SUPER;
            send_key(&mut app, Key::Character("q".into()), ElementState::Pressed, Some("q"), false);
            app.modifiers = ModifiersState::empty();
            send_key(&mut app, Key::Named(NamedKey::Escape), ElementState::Pressed, Some("\u{1b}"), false);
            assert_eq!(app.form.as_ref().unwrap().input.text(), "", "Meta shortcuts and Escape are not printable input");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn checkable_input_focus_never_creates_a_text_editor_or_accepts_printable_input() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            for kind in ["radio", "checkbox", "range", "button", "file"] {
                let mut app = keyboard_state();
                app.focus_node(None);
                app.app.tree_mut().apply(&crabpad_runtime::vline::tree::Op::PatchProp { id: 2, key: "type".into(), value: Some(kind.into()) });
                app.focus_node(Some(2));
                assert!(app.form.is_none(), "input type={kind} must not acquire text or IME ownership");
                send_key(&mut app, Key::Character("X".into()), ElementState::Pressed, Some("X"), false);
                let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
                assert!(!events.iter().any(|event| event["type"] == "input"), "input type={kind} cannot accept text edits");
            }
        }).unwrap().join().unwrap();
    }

    #[test]
    fn checkable_input_space_activates_once_on_release_and_respects_cancellation() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            for kind in ["radio", "checkbox"] {
                let mut app = keyboard_state();
                app.focus_node(None);
                app.app.tree_mut().apply(&crabpad_runtime::vline::tree::Op::PatchProp { id: 2, key: "type".into(), value: Some(kind.into()) });
                app.focus_node(Some(2));
                send_key(&mut app, Key::Named(NamedKey::Space), ElementState::Pressed, Some(" "), false);
                let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
                assert!(!events.iter().any(|event| event["type"] == "click"), "{kind} Space waits for release");
                send_key(&mut app, Key::Named(NamedKey::Space), ElementState::Pressed, Some(" "), true);
                send_key(&mut app, Key::Named(NamedKey::Space), ElementState::Released, None, false);
                let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
                assert_eq!(events.iter().filter(|event| event["type"] == "click" && event["id"] == 2).count(), 1, "{kind} Space activates exactly once");
                app.app.host().ctx.with(|ctx| ctx.globals().set("preventKey", " ").unwrap());
                send_key(&mut app, Key::Named(NamedKey::Space), ElementState::Pressed, Some(" "), false);
                send_key(&mut app, Key::Named(NamedKey::Space), ElementState::Released, None, false);
                let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
                assert_eq!(events.iter().filter(|event| event["type"] == "click" && event["id"] == 2).count(), 1, "{kind} canceled keydown does not activate");
            }
        }).unwrap().join().unwrap();
    }

    #[test]
    fn checkable_radio_arrows_move_focus_and_click_only_a_named_eligible_peer() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = keyboard_state();
            app.focus_node(None);
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops(concat!(
                "p\x1f2\x1ftype\x1fradio\x1ep\x1f2\x1fname\x1fchoice\x1e",
                "c\x1f4\x1finput\x1ei\x1f4\x1f1\x1f-\x1ep\x1f4\x1ftype\x1fradio\x1ep\x1f4\x1fname\x1fchoice\x1ep\x1f4\x1fdisabled\x1ftrue\x1e",
                "c\x1f5\x1finput\x1ei\x1f5\x1f1\x1f-\x1ep\x1f5\x1ftype\x1fradio\x1ep\x1f5\x1fname\x1fchoice\x1e",
                "c\x1f6\x1fform\x1ei\x1f6\x1f1\x1f-\x1ec\x1f7\x1finput\x1ei\x1f7\x1f6\x1f-\x1ep\x1f7\x1ftype\x1fradio\x1ep\x1f7\x1fname\x1fchoice"
            )));
            app.focus_node(Some(2));
            send_key(&mut app, Key::Named(NamedKey::ArrowRight), ElementState::Pressed, None, false);
            assert_eq!(app.focus, Some(5), "radio navigation skips disabled peers and another form owner");
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            assert!(events.iter().any(|event| event["type"] == "click" && event["id"] == 5 && event["detail"] == 0));
            send_key(&mut app, Key::Named(NamedKey::ArrowDown), ElementState::Pressed, None, false);
            assert_eq!(app.focus, Some(2), "named radio navigation wraps in DOM order");
            app.app.host().ctx.with(|ctx| ctx.globals().set("preventKey", "ArrowLeft").unwrap());
            send_key(&mut app, Key::Named(NamedKey::ArrowLeft), ElementState::Pressed, None, false);
            assert_eq!(app.focus, Some(2), "preventDefault cancels both focus and activation");
            app.app.host().ctx.with(|ctx| ctx.globals().set("preventKey", "").unwrap());
            app.app.tree_mut().apply(&crabpad_runtime::vline::tree::Op::PatchProp { id: 2, key: "name".into(), value: None });
            send_key(&mut app, Key::Named(NamedKey::ArrowRight), ElementState::Pressed, None, false);
            assert_eq!(app.focus, Some(2), "unnamed radios do not infer a group from framework classes");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn keyboard_button_space_activates_on_release_and_never_on_plain_div() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = keyboard_state();
            app.focus_node(Some(3));
            send_key(&mut app, Key::Named(NamedKey::Space), ElementState::Pressed, Some(" "), false);
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            assert!(!events.iter().any(|event| event["type"] == "click"), "Space activates a button on release, not press");
            send_key(&mut app, Key::Named(NamedKey::Space), ElementState::Released, None, false);
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            assert_eq!(events.iter().filter(|event| event["type"] == "click").count(), 1);
            assert_eq!(events.last().unwrap()["detail"], 0, "keyboard click must not pretend to be a pointer click");
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("c\x1f4\x1fdiv\x1ei\x1f4\x1f1\x1f-\x1ep\x1f4\x1ftabindex\x1f0"));
            app.focus_node(Some(4));
            send_key(&mut app, Key::Named(NamedKey::Enter), ElementState::Pressed, None, false);
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            assert!(!events.iter().any(|event| event["type"] == "click" && event["id"] == 4), "a focusable div has no built-in activation");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn focus_host_skips_css_hidden_and_orders_positive_tabindex_before_zero() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = keyboard_state();
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops(concat!(
                "y\x1f2\x1fvisibility\x1fhidden\x1e",
                "c\x1f4\x1fbutton\x1ei\x1f4\x1f1\x1f-\x1ep\x1f4\x1ftabIndex\x1f1\x1e",
                "c\x1f5\x1fbutton\x1ei\x1f5\x1f1\x1f-\x1ep\x1f5\x1ftabindex\x1f1"
            )));
            let mut tree = app.app.tree().clone();
            tree.resolve_native_styles(ThemeKind::Light, 300.0, 120.0);
            let layout = VLayout::build_with_font(&tree, 300.0, 120.0, Some(&mut app.font)).unwrap();
            app.snapshot = Some((tree, layout));
            app.focus_node(None);
            app.tab_focus(false);
            assert_eq!(app.focus, Some(4), "positive tabindex must precede normal DOM order and hidden input");
            app.tab_focus(false);
            assert_eq!(app.focus, Some(5));
            app.tab_focus(false);
            assert_eq!(app.focus, Some(3));
            app.focus_node(Some(2));
            assert_eq!(app.focus, Some(3), "invalid programmatic focus is a no-op, not a blur");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn focus_host_dispatches_non_bubbling_and_bubbling_focus_events_with_related_target() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = keyboard_state();
            app.focus_node(Some(3));
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            let focus: Vec<_> = events.iter().filter(|event| ["blur", "focusout", "focus", "focusin"].contains(&event["type"].as_str().unwrap_or(""))).collect();
            assert_eq!(focus.iter().map(|event| event["type"].as_str().unwrap()).collect::<Vec<_>>(), ["focus", "focusin", "blur", "focusout", "focus", "focusin"]);
            assert_eq!(focus[2]["relatedTargetId"], 3);
            assert_eq!(focus[4]["relatedTargetId"], 2);
        }).unwrap().join().unwrap();
    }

    #[test]
    fn focus_host_uses_current_css_when_a_node_becomes_visible() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = keyboard_state();
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("y\x1f3\x1fdisplay\x1fnone"));
            let mut tree = app.app.tree().clone();
            tree.resolve_native_styles(ThemeKind::Light, 300.0, 120.0);
            let layout = VLayout::build_with_font(&tree, 300.0, 120.0, Some(&mut app.font)).unwrap();
            app.snapshot = Some((tree, layout));
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("y\x1f3\x1fdisplay\x1fblock"));
            app.focus_node(Some(3));
            assert_eq!(app.focus, Some(3), "focus after showing a control cannot rely on the previous hidden snapshot");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn focus_host_processes_blur_request_and_disabled_or_hidden_focus_cleanup() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = keyboard_state();
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("p\x1f2\x1f__blurRequest\x1f1"));
            app.sync_focus();
            assert_eq!(app.focus, None, "a blur request must be consumed by the focus authority");
            app.focus_node(Some(3));
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("y\x1f3\x1fvisibility\x1fhidden"));
            app.sync_focus();
            assert_eq!(app.focus, None, "hidden focused nodes cannot retain keyboard or IME ownership");
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("y\x1f3\x1fvisibility\x1fvisible"));
            app.focus_node(Some(3));
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("p\x1f3\x1fdisabled\x1ftrue"));
            app.sync_focus();
            assert_eq!(app.focus, None, "disabled controls lose focus");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn focus_style_uses_the_same_resolved_state_as_the_rendered_frame() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = keyboard_state();
            app.app.tree_mut().styles = StyleSet::new("", "", "10\t,input,,,:focus,,\tbackground\t#123456\n", "");
            let mut renderer = Renderer::new_offscreen(300, 120);
            let (tree, _) = scene(&mut app.app, &mut renderer, &mut app.font, &mut app.swash, &mut app.scene,
                1.0, crabpad_runtime::vline::tree::PointerState { focus: app.focus, hover: None, active: None }, app.form.as_mut(), &mut app.scroll).unwrap();
            assert_eq!(tree.get(2).unwrap().style.background, Some([18.0/255.0, 52.0/255.0, 86.0/255.0, 1.0]),
                "focused input must use :focus when paint resolves its CSS");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn focus_style_is_rendered_for_buttons_without_a_text_input() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = keyboard_state();
            app.app.tree_mut().styles = StyleSet::new("", "", "10\t,button,,,:focus,,\tbackground\t#123456\n", "");
            app.focus_node(Some(3));
            let mut renderer = Renderer::new_offscreen(300, 120);
            let (tree, _) = scene(&mut app.app, &mut renderer, &mut app.font, &mut app.swash, &mut app.scene,
                1.0, crabpad_runtime::vline::tree::PointerState { focus: app.focus, hover: None, active: None }, app.form.as_mut(), &mut app.scroll).unwrap();
            assert_eq!(tree.get(3).unwrap().style.background, Some([18.0/255.0, 52.0/255.0, 86.0/255.0, 1.0]),
                "button focus cannot depend on a form caret existing");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn selection_host_normalizes_requests_and_publishes_utf16_offsets() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = keyboard_state();
            app.form.as_mut().unwrap().input = TextInput::new("A😀e\u{301}Z".into());
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("p\x1f2\x1f__selectionRequest\x1f{\"start\":1,\"end\":3,\"direction\":\"backward\"}"));
            app.sync_focus();
            assert_eq!(app.form.as_ref().unwrap().input.selected_text(), "😀", "selection requests must reach the native editing state");
            assert_eq!(app.form.as_ref().unwrap().input.caret(), 1);
            assert_eq!(app.app.tree().get(2).unwrap().prop("__selectionRequest"), None, "request is consumed once");
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            let event = events.last().unwrap();
            assert_eq!(event["type"], "selection");
            assert_eq!(event["selectionStart"], 1);
            assert_eq!(event["selectionEnd"], 3);
            assert_eq!(event["selectionDirection"], "backward");
            app.form.as_mut().unwrap().input.insert("你");
            app.commit_input();
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            let event = events.last().unwrap();
            assert_eq!(event["type"], "input");
            assert_eq!(event["text"], "A你e\u{301}Z");
            assert_eq!(event["selectionStart"], 2, "input listener sees post-edit DOM selection");
            assert_eq!(event["selectionEnd"], 2);
        }).unwrap().join().unwrap();
    }

    #[test]
    fn selection_requests_are_consumed_for_invalid_unfocused_and_composing_targets() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = keyboard_state();
            app.form.as_mut().unwrap().input = TextInput::new("A😀e\u{301}Z".into());
            for raw in ["null", "{}", r#"{"start":-1,"end":3,"direction":"none"}"#,
                r#"{"start":1,"end":3,"direction":"invalid"}"#, r#"{"start":1,"end":3,"direction":"backward","unknown":true}"#] {
                let before = app.form.as_ref().unwrap().input.selection();
                app.app.tree_mut().apply(&crabpad_runtime::vline::tree::Op::PatchProp { id: 2, key: "__selectionRequest".into(), value: Some(raw.into()) });
                app.sync_focus();
                assert_eq!(app.form.as_ref().unwrap().input.selection(), before, "invalid request {raw}");
                assert!(app.app.tree().get(2).unwrap().prop("__selectionRequest").is_none());
            }
            app.app.tree_mut().apply(&crabpad_runtime::vline::tree::Op::PatchProp { id: 3, key: "__selectionRequest".into(), value: Some(r#"{"start":0,"end":1,"direction":"none"}"#.into()) });
            app.sync_focus();
            assert!(app.app.tree().get(3).unwrap().prop("__selectionRequest").is_none());
            app.form.as_mut().unwrap().input.set_preedit("ni", Some((2, 2)));
            let before = app.form.as_ref().unwrap().input.selection();
            app.app.tree_mut().apply(&crabpad_runtime::vline::tree::Op::PatchProp { id: 2, key: "__selectionRequest".into(), value: Some(r#"{"start":1,"end":3,"direction":"backward"}"#.into()) });
            app.sync_focus();
            assert_eq!(app.form.as_ref().unwrap().input.selection(), before, "composition remains separate");
            assert_eq!(app.form.as_ref().unwrap().input.preedit(), "ni");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn selection_keyboard_and_pointer_echoes_update_offsets_without_input_edits() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = keyboard_state();
            app.form.as_mut().unwrap().input = TextInput::new("A😀e\u{301}Z".into());
            app.modifiers = ModifiersState::SHIFT;
            send_key(&mut app, Key::Named(NamedKey::ArrowLeft), ElementState::Pressed, None, false);
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret("events")).unwrap();
            let selection = events.last().unwrap();
            assert_eq!(selection["type"], "selection");
            assert_eq!(selection["selectionStart"], 5);
            assert_eq!(selection["selectionEnd"], 6);
            assert_eq!(selection["selectionDirection"], "backward");
            assert!(!events.iter().any(|event| event["type"] == "input"), "caret movement is not a value edit");
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("p\x1f2\x1freadonly\x1ftrue\x1ep\x1f2\x1f__selectionRequest\x1f{\"start\":1,\"end\":3,\"direction\":\"forward\"}"));
            app.sync_focus();
            assert_eq!(app.form.as_ref().unwrap().input.selected_text(), "😀", "readonly still permits selection");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn pointer_host_cursor_reentry_reactivates_stationary_hit_before_the_next_press() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = mouse_state();
            let device_id = winit::event::DeviceId::dummy();
            app.pointer_motion_event(&WindowEvent::CursorMoved { device_id, position: winit::dpi::PhysicalPosition::new(10.0, 10.0) });
            assert_eq!(app.pointer_hit(), Some(2));
            app.pointer_motion_event(&WindowEvent::CursorLeft { device_id });
            assert_eq!(app.pointer_hit(), None);
            app.pointer_motion_event(&WindowEvent::CursorEntered { device_id });
            assert_eq!(app.pointer_hit(), Some(2), "entering at the same coordinate must not wait for a new CursorMoved event");
            app.mouse_input(ElementState::Pressed, MouseButton::Left);
            app.mouse_input(ElementState::Released, MouseButton::Left);
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret("events")).unwrap();
            assert_eq!(events.iter().filter(|event| event["type"] == "click").count(), 1);
            assert!(!app.pointer_motion_event(&WindowEvent::Focused(true)), "focus restoration is not cursor entry");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn pointer_host_hover_routes_move_enter_leave_and_coordinates() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = mouse_state();
            app.move_pointer(Some((10.0, 10.0)));
            app.move_pointer(Some((200.0, 10.0)));
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            assert!(events.iter().any(|event| event["type"] == "pointerenter" && event["id"] == 2));
            assert!(events.iter().any(|event| event["type"] == "mouseenter" && event["id"] == 2));
            assert!(events.iter().any(|event| event["type"] == "mouseleave" && event["id"] == 2));
            assert!(events.iter().any(|event| event["type"] == "pointermove" && event["pointerId"] == 1 && event["clientX"] == 10.0));
        }).unwrap().join().unwrap();
    }

    #[test]
    fn pointer_host_capture_delivers_mouseup_outside_and_cleans_on_cancel() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = mouse_state();
            app.mouse_input(ElementState::Pressed, MouseButton::Left);
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("p\x1f2\x1f__pointerCaptureRequest\x1f{\"pointerId\":1,\"capture\":true}"));
            app.sync_pointer_capture();
            app.move_pointer(Some((200.0, 10.0)));
            app.mouse_input(ElementState::Released, MouseButton::Left);
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            assert!(events.iter().any(|event| event["type"] == "gotpointercapture" && event["id"] == 2));
            assert!(events.iter().any(|event| event["type"] == "mouseup" && event["id"] == 2 && event["clientX"] == 200.0));
            assert!(events.iter().any(|event| event["type"] == "lostpointercapture" && event["id"] == 2));
            app.move_pointer(Some((10.0, 10.0)));
            app.mouse_input(ElementState::Pressed, MouseButton::Left);
            app.cancel_pointer();
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            assert!(events.iter().any(|event| event["type"] == "pointercancel"));
        }).unwrap().join().unwrap();
    }

    #[test]
    fn pointer_host_default_order_preserves_click_but_canceled_down_cannot_focus() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            for prevent in ["", "mousedown", "pointerdown"] {
                let mut app = mouse_state();
                app.app.host().ctx.with(|ctx| ctx.globals().set("preventType", prevent).unwrap());
                app.mouse_input(ElementState::Pressed, MouseButton::Left);
                app.mouse_input(ElementState::Released, MouseButton::Left);
                let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
                let phases: Vec<_> = events.iter().filter_map(|event| event["type"].as_str())
                    .filter(|kind| ["pointerdown", "mousedown", "focus", "pointerup", "mouseup", "click"].contains(kind)).collect();
                let expected: &[&str] = match prevent {
                    "pointerdown" => &["pointerdown", "pointerup", "click"],
                    "mousedown" => &["pointerdown", "mousedown", "pointerup", "mouseup", "click"],
                    _ => &["pointerdown", "mousedown", "focus", "pointerup", "mouseup", "click"],
                };
                assert_eq!(phases, expected, "DOM cancellation only suppresses the relevant defaults/compatibility events: {prevent}");
                assert_eq!(app.focus, if prevent.is_empty() { Some(2) } else { None });
            }
        }).unwrap().join().unwrap();
    }

    #[test]
    fn pointer_host_capture_transfer_is_lost_then_got_and_private_requests_are_consumed() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = mouse_state();
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("c\x1f3\x1fbutton\x1ei\x1f3\x1f1\x1f-"));
            app.mouse_input(ElementState::Pressed, MouseButton::Left);
            for id in [2, 3] {
                app.app.tree_mut().apply(&crabpad_runtime::vline::tree::Op::PatchProp { id, key: "__pointerCaptureRequest".into(),
                    value: Some("{\"pointerId\":1,\"capture\":true}".into()) });
                app.sync_pointer_capture();
                assert_eq!(app.app.tree().get(id).unwrap().prop("__pointerCaptureRequest"), None);
            }
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            let capture: Vec<_> = events.iter().filter(|event| event["type"].as_str().is_some_and(|kind| kind.ends_with("pointercapture")))
                .map(|event| (event["type"].as_str().unwrap(), event["id"].as_u64().unwrap())).collect();
            assert_eq!(capture, [("gotpointercapture", 2), ("lostpointercapture", 2), ("gotpointercapture", 3)]);
            app.move_pointer(None);
            app.mouse_input(ElementState::Released, MouseButton::Left);
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            assert!(events.iter().any(|event| event["type"] == "pointerup" && event["id"] == 3));
            assert!(events.iter().any(|event| event["type"] == "lostpointercapture" && event["id"] == 3));
        }).unwrap().join().unwrap();
    }

    #[test]
    fn pointer_host_hover_style_resolves_on_the_draw_tree_and_clears_on_cancel() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = mouse_state();
            app.app.tree_mut().styles = StyleSet::new("", "", "10\t,button,,,:hover,,\tbackground\t#123456\n", "");
            app.move_pointer(Some((10.0, 10.0)));
            assert_eq!(app.resolved_input_tree().get(2).unwrap().style.background,
                Some([18.0/255.0, 52.0/255.0, 86.0/255.0, 1.0]), "hover state must reach CSS resolution");
            app.cancel_pointer();
            assert_eq!(app.resolved_input_tree().get(2).unwrap().style.background, None);
        }).unwrap().join().unwrap();
    }

    fn active_state() -> App {
        let mut app = state(r#"
            let pending = [];
            const events = [];
            const emit = (...fields) => pending.push(fields.join('\x1f'));
            globalThis.VLINE = {
                mount() {
                    for (const [id, tag, cls, parent] of [[1,'ROOT','press-root',null],
                        [2,'div','press-surface',1], [3,'button','press-target',2], [4,'button','other-target',1]]) {
                        emit('c',id,tag); emit('p',id,'class',cls);
                        if (parent !== null) emit('i',id,parent,'-');
                    }
                    return '';
                },
                take() { const ops = pending.join('\x1e'); pending = []; return ops; },
                input(json) { const event = JSON.parse(json); events.push(event); return event.type === globalThis.preventType ? '1' : '0'; },
                mutate(mode) {
                    if (mode === 'remove') emit('r',3);
                    if (mode === 'disable') emit('p',3,'disabled','true');
                    if (mode === 'disable-parent') emit('p',2,'disabled','');
                    if (mode === 'capture-other') emit('p',4,'__pointerCaptureRequest','{"pointerId":1,"capture":true}');
                    if (mode === 'reinsert') { emit('c',3,'button'); emit('p',3,'class','press-target'); emit('i',3,2,'-'); }
                    if (mode === 'move-within-pass') { emit('r',3); emit('i',3,2,'-'); }
                    if (mode === 'unrelated') emit('p',4,'title','geometry callback');
                    return '';
                },
                events() { return JSON.stringify(events); },
                diag() { return '{"error":"","warn":""}'; },
                unmount() { return ''; }
            };
        "#);
        app.app.tree_mut().styles = StyleSet::new("", "", concat!(
            "1\t,body,,,,,\tdisplay\tflex\tflex-direction\trow\n",
            "10\t,,,press-surface,,,\twidth\t100px\theight\t40px\n",
            "1\t,button,,,,,\twidth\t100px\theight\t40px\n",
            "20\t,,,press-root,:active,,\tbackground\t#123456\n",
            "20\t,,,press-surface,:active,,\tbackground\t#123456\n",
            "20\t,,,press-target,:active,,\tbackground\t#123456\n",
            "20\t,,,other-target,:active,,\tbackground\t#123456\n",
            "20\t,,,other-target,:hover,,\topacity\t0.5\n",
            "20\t,,,press-target,:focus,,\tcolor\t#654321\n",
        ), "");
        let tree = app.resolved_input_tree();
        let layout = VLayout::build_with_font(&tree, 300.0, 120.0, Some(&mut app.font)).unwrap();
        app.snapshot = Some((tree, layout));
        app.move_pointer(Some((10.0, 10.0)));
        assert_eq!(app.pointer_hit(), Some(3), "fixture must hit the real pressed element");
        app
    }

    fn assert_active_background(tree: &Tree, id: u32, active: bool) {
        assert_eq!(tree.get(id).unwrap().style.background,
            if active { crabpad_runtime::vline::style::parse_color("#123456") } else { None },
            "node {id}: expected active={active}");
    }

    #[test]
    fn pointer_host_active_tracks_primary_hold_not_current_hover_or_focus() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = active_state();
            app.mouse_input(ElementState::Pressed, MouseButton::Left);
            assert_eq!(app.pointer_tracker.pressed(), Some(3));
            app.move_pointer(Some((110.0, 10.0)));
            assert_eq!(app.pointer_tracker.hover(), Some(4), "hover must move independently of the press owner");
            let held = app.resolved_input_tree();
            for id in [1, 2, 3] { assert_active_background(&held, id, true); }
            assert_active_background(&held, 4, false);
            assert_eq!(held.get(4).unwrap().style.opacity, Some(0.5));
            assert_eq!(held.get(3).unwrap().style.color, crabpad_runtime::vline::style::parse_color("#654321"));
            app.mouse_input(ElementState::Released, MouseButton::Left);
            let released = app.resolved_input_tree();
            for id in [1, 2, 3, 4] { assert_active_background(&released, id, false); }
            assert_eq!(released.get(4).unwrap().style.opacity, Some(0.5), "up must not erase hover");
            assert_eq!(app.focus, Some(3), "up must not erase focus");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn pointer_host_active_reaches_redraw_scene_and_clears_on_up_or_focus_cancel() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut renderer = Renderer::new_offscreen(300, 120);
            for cancel in [false, true] {
                let mut app = active_state();
                app.mouse_input(ElementState::Pressed, MouseButton::Left);
                for held in [true, false] {
                    if !held {
                        // WindowEvent::Focused(false) already calls this same cancellation method.
                        if cancel { app.cancel_pointer(); }
                        else { app.mouse_input(ElementState::Released, MouseButton::Left); }
                    }
                    let pointer = app.pointer_style();
                    let (tree, _) = scene(&mut app.app, &mut renderer, &mut app.font, &mut app.swash,
                        &mut app.scene, 1.0, pointer, app.form.as_mut(), &mut app.scroll).unwrap();
                    for id in [1, 2, 3] { assert_active_background(&tree, id, held); }
                    assert_active_background(&tree, 4, false);
                }
            }
        }).unwrap().join().unwrap();
    }

    fn arm_active_geometry_callback(app: &mut App, mode: &str) {
        app.app.host().ctx.with(|ctx| {
            ctx.globals().set("geometryMode", mode).unwrap();
            ctx.eval::<(), _>(r#"
                const geometrySamples = [];
                const recordGeometryInput = VLINE.input;
                VLINE.input = json => {
                    const event = JSON.parse(json);
                    if (geometryMode === 'cleanup-mutation' && event.type === 'pointercancel') VLINE.mutate('unrelated');
                    return recordGeometryInput(json);
                };
                VLINE.setRects = json => {
                    const data = JSON.parse(json);
                    const history = JSON.parse(VLINE.events());
                    geometrySamples.push({ hasPressedRect: !!data.rects['3'],
                        cancels: history.filter(e => e.type === 'pointercancel').length,
                        lost: history.filter(e => e.type === 'lostpointercapture').length });
                    const count = geometrySamples.length;
                    if (count === 1) VLINE.mutate(geometryMode === 'remove-reinsert' ? 'remove' : geometryMode === 'cleanup-mutation' ? 'disable' : geometryMode);
                    if (count === 2 && geometryMode === 'remove-reinsert') VLINE.mutate('reinsert');
                    if (geometryMode === 'never-settle') VLINE.mutate('unrelated');
                    return '';
                };
                VLINE.geometrySamples = () => JSON.stringify(geometrySamples);
            "#).unwrap();
        });
    }

    fn active_geometry_frame(app: &mut App) -> Result<(Tree, VLayout), String> {
        app.compose_frame(1.0)
    }

    fn assert_active_geometry_invalidation(mode: &'static str) {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(move || {
            let mut app = active_state();
            app.mouse_input(ElementState::Pressed, MouseButton::Left);
            app.app.call_str_ret_arg("mutate", "capture-other");
            app.sync_pointer_capture();
            assert_eq!(app.pointer_tracker.pressed(), Some(3));
            assert_eq!(app.pointer_tracker.captured(), Some(4));
            arm_active_geometry_callback(&mut app, mode);
            app.renderer = Some(Renderer::new_offscreen(300, 120));
            let (tree, _) = active_geometry_frame(&mut app).unwrap();
            let samples: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("geometrySamples", "")).unwrap();
            assert!(samples.len() >= 2 && samples.len() <= 8, "must execute actual bounded setRects passes: {samples:?}");
            assert_eq!(samples[0]["hasPressedRect"], true, "callback must observe the actual held target's geometry");
            match mode {
                "disable" => assert_eq!(tree.get(3).unwrap().prop("disabled"), Some("true")),
                "disable-parent" => assert_eq!(tree.get(2).unwrap().prop("disabled"), Some("")),
                "remove" => assert!(tree.get(3).is_none()),
                "remove-reinsert" => {
                    assert!(tree.get(3).is_some());
                    assert_eq!(samples[1]["hasPressedRect"], false, "second geometry pass must observe real removal before reinsertion");
                }
                "cleanup-mutation" => assert_eq!(tree.get(4).unwrap().prop("title"), Some("geometry callback"),
                    "cancel-listener changes must be in the frame before publication"),
                _ => unreachable!(),
            }
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            let terminal: Vec<_> = events.iter().filter_map(|event| event["type"].as_str())
                .filter(|kind| ["pointercancel", "lostpointercapture", "pointerup", "click"].contains(kind)).collect();
            let active_ids: Vec<_> = [1, 2, 3, 4].into_iter().filter(|id| tree.get(*id).is_some_and(|node|
                node.style.background == crabpad_runtime::vline::style::parse_color("#123456"))).collect();
            eprintln!("active geometry {mode}: samples={samples:?} active={active_ids:?} pressed={:?} capture={:?} buttons={} terminal={terminal:?}",
                app.pointer_tracker.pressed(), app.pointer_tracker.captured(), app.pointer_tracker.buttons());
            assert!(active_ids.is_empty(), "{mode}: frame must not publish stale :active on target or ancestors");
            assert_eq!(app.pointer_tracker.pressed(), None, "{mode}: invalid gesture must end without another OS input");
            assert_eq!(app.pointer_tracker.captured(), None);
            assert_eq!(app.pointer_tracker.buttons(), 0);
            assert_eq!(terminal, ["pointercancel", "lostpointercapture"], "cleanup dispatch order must stay cancellation then capture loss, once");
            assert_eq!(samples[1]["cancels"], 1, "cancel must precede the next setRects callback, including reinsertion");
            assert_eq!(samples[1]["lost"], 1);
        }).unwrap().join().unwrap();
    }

    #[test]
    fn pointer_host_active_geometry_callback_disable_cleans_before_publication() {
        assert_active_geometry_invalidation("disable");
    }

    #[test]
    fn pointer_host_active_geometry_callback_disabled_ancestor_cleans_before_publication() {
        assert_active_geometry_invalidation("disable-parent");
    }

    #[test]
    fn pointer_host_active_geometry_callback_removal_cleans_before_publication() {
        assert_active_geometry_invalidation("remove");
    }

    #[test]
    fn pointer_host_active_geometry_callback_remove_then_reinsert_cannot_revive_press() {
        assert_active_geometry_invalidation("remove-reinsert");
    }

    #[test]
    fn pointer_host_active_geometry_callback_cleanup_listener_updates_the_same_frame() {
        assert_active_geometry_invalidation("cleanup-mutation");
    }

    #[test]
    fn pointer_host_active_geometry_callback_controls_keep_a_connected_hold() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut renderer = Some(Renderer::new_offscreen(300, 120));
            for mode in ["", "unrelated", "move-within-pass"] {
                let mut app = active_state();
                app.renderer = renderer.take();
                app.mouse_input(ElementState::Pressed, MouseButton::Left);
                arm_active_geometry_callback(&mut app, mode);
                let (tree, _) = active_geometry_frame(&mut app).unwrap();
                for id in [1, 2, 3] { assert_active_background(&tree, id, true); }
                assert_eq!(app.pointer_tracker.pressed(), Some(3), "same callback remove+insert is a connected DOM move: {mode}");
                assert_eq!(app.pointer_tracker.buttons(), 1);
                let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
                assert!(!events.iter().any(|event| event["type"] == "pointercancel"), "valid hold must not be canceled: {mode}");
                renderer = app.renderer.take();
            }
        }).unwrap().join().unwrap();
    }

    #[test]
    fn pointer_host_active_geometry_callback_settling_remains_bounded() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut renderer = Some(Renderer::new_offscreen(300, 120));
            for live in [true, false] {
                let mut app = active_state();
                app.renderer = renderer.take();
                app.mouse_input(ElementState::Pressed, MouseButton::Left);
                arm_active_geometry_callback(&mut app, "never-settle");
                let result = if live { active_geometry_frame(&mut app) } else {
                    let pointer = app.pointer_style();
                    scene(&mut app.app, app.renderer.as_mut().unwrap(), &mut app.font, &mut app.swash,
                        &mut app.scene, 1.0, pointer, app.form.as_mut(), &mut app.scroll)
                };
                let error = result.err().expect("unbounded callback must not yield a frame");
                assert_eq!(error, "component geometry did not settle in eight rounds");
                let samples: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("geometrySamples", "")).unwrap();
                assert_eq!(samples.len(), 8, "do not multiply the existing geometry settle budget: live={live}");
                renderer = app.renderer.take();
            }
        }).unwrap().join().unwrap();
    }

    #[test]
    fn pointer_host_active_clears_when_pressed_target_is_removed_or_disabled() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            for mutation in ["remove", "disable", "disable-parent"] {
                let mut app = active_state();
                app.mouse_input(ElementState::Pressed, MouseButton::Left);
                assert_active_background(&app.resolved_input_tree(), 2, true);
                app.app.call_str_ret_arg("mutate", mutation);
                app.sync_pointer_capture();
                assert_eq!(app.pointer_tracker.pressed(), None, "gesture cleanup after {mutation}");
                let tree = app.resolved_input_tree();
                for id in [1, 2, 4] { assert_active_background(&tree, id, false); }
                if tree.get(3).is_some() { assert_active_background(&tree, 3, false); }
                let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
                assert!(events.iter().any(|event| event["type"] == "pointercancel"), "{mutation} must cancel the real gesture");
            }
        }).unwrap().join().unwrap();
    }

    #[test]
    fn pointer_host_active_never_follows_nonprimary_or_disabled_presses() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            for (button, mutation) in [(MouseButton::Right, ""), (MouseButton::Middle, ""),
                (MouseButton::Left, "disable"), (MouseButton::Left, "disable-parent")] {
                let mut app = active_state();
                if !mutation.is_empty() { app.app.call_str_ret_arg("mutate", mutation); }
                app.mouse_input(ElementState::Pressed, button);
                assert_eq!(app.pointer_tracker.pressed(), None);
                assert_eq!(app.pointer_tracker.hover(), Some(3), "disabled/right-only must not erase hover");
                let tree = app.resolved_input_tree();
                for id in [1, 2, 3, 4] { assert_active_background(&tree, id, false); }
                app.mouse_input(ElementState::Released, button);
                for id in [1, 2, 3, 4] { assert_active_background(&app.resolved_input_tree(), id, false); }
            }
        }).unwrap().join().unwrap();
    }

    #[test]
    fn pointer_host_active_survives_prevented_pointerdown_until_real_cancel() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = active_state();
            app.app.host().ctx.with(|ctx| ctx.globals().set("preventType", "pointerdown").unwrap());
            app.mouse_input(ElementState::Pressed, MouseButton::Left);
            assert!(app.pointer_tracker.mouse_suppressed());
            assert_eq!(app.focus, None);
            assert_eq!(app.pointer_tracker.pressed(), Some(3));
            for id in [1, 2, 3] { assert_active_background(&app.resolved_input_tree(), id, true); }
            app.cancel_pointer();
            for id in [1, 2, 3, 4] { assert_active_background(&app.resolved_input_tree(), id, false); }
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            assert!(events.iter().any(|event| event["type"] == "pointerdown"));
            assert!(events.iter().any(|event| event["type"] == "pointercancel"));
            assert!(!events.iter().any(|event| event["type"] == "mousedown"));
        }).unwrap().join().unwrap();
    }

    #[test]
    fn pointer_host_active_ends_on_primary_release_even_with_another_button_down() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = active_state();
            app.mouse_input(ElementState::Pressed, MouseButton::Right);
            assert_active_background(&app.resolved_input_tree(), 3, false);
            app.mouse_input(ElementState::Pressed, MouseButton::Left);
            assert_active_background(&app.resolved_input_tree(), 3, true);
            app.mouse_input(ElementState::Released, MouseButton::Left);
            assert_eq!(app.pointer_tracker.buttons(), 2);
            for id in [1, 2, 3, 4] { assert_active_background(&app.resolved_input_tree(), id, false); }
            app.mouse_input(ElementState::Released, MouseButton::Right);
        }).unwrap().join().unwrap();
    }

    #[test]
    fn pointer_host_active_follows_pressed_not_transferred_capture() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = active_state();
            app.mouse_input(ElementState::Pressed, MouseButton::Left);
            app.app.call_str_ret_arg("mutate", "capture-other");
            app.sync_pointer_capture();
            assert_eq!(app.pointer_tracker.captured(), Some(4));
            assert_eq!(app.pointer_tracker.hover(), Some(4));
            for id in [1, 2, 3] { assert_active_background(&app.resolved_input_tree(), id, true); }
            assert_active_background(&app.resolved_input_tree(), 4, false);
            app.mouse_input(ElementState::Released, MouseButton::Left);
            for id in [1, 2, 3, 4] { assert_active_background(&app.resolved_input_tree(), id, false); }
        }).unwrap().join().unwrap();
    }

    #[test]
    fn pointer_host_release_after_detach_or_cancel_does_not_click_a_stale_snapshot() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            for detach in [false, true] {
                let mut app = mouse_state();
                app.mouse_input(ElementState::Pressed, MouseButton::Left);
                if detach { app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("r\x1f2")); }
                else { app.cancel_pointer(); }
                app.mouse_input(ElementState::Released, MouseButton::Left);
                let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
                assert!(!events.iter().any(|event| event["type"] == "click"), "removed/canceled press must not activate from the previous frame: detach={detach}");
                assert!(events.iter().any(|event| event["type"] == "pointercancel"));
            }
        }).unwrap().join().unwrap();
    }

    #[test]
    fn pointer_host_click_after_focus_loss_does_not_need_a_cursor_move() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = mouse_state();
            app.mouse_input(ElementState::Pressed, MouseButton::Left);
            app.cancel_pointer();
            app.mouse_input(ElementState::Pressed, MouseButton::Left);
            app.mouse_input(ElementState::Released, MouseButton::Left);
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            assert_eq!(events.iter().filter(|event| event["type"] == "click").count(), 1,
                "focus cancellation must not pretend the physical cursor left the window");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn pointer_host_hover_uses_element_targets_even_on_text_and_disabled_controls() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = mouse_state();
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("t\x1f3\x1ftext\x1ei\x1f3\x1f2\x1f-"));
            let tree = app.app.tree().clone();
            let mut layout = VLayout::build_with_font(&tree, 300.0, 120.0, Some(&mut app.font)).unwrap();
            layout.rects.insert(3, crabpad_runtime::vline::AbsRect { x:0.0, y:0.0, w:80.0, h:30.0 });
            app.snapshot = Some((tree, layout));
            app.move_pointer(Some((10.0, 10.0)));
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            assert!(events.iter().any(|event| event["type"] == "pointermove" && event["id"] == 2), "native text hit must target its DOM element");
            assert!(!events.iter().any(|event| event["id"] == 3), "text nodes are not pointer event targets");
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("p\x1f2\x1fdisabled\x1ftrue"));
            app.move_pointer(Some((10.0, 10.0)));
            assert_eq!(app.pointer_tracker.hover(), Some(2), ":disabled does not imply not :hover");
            app.mouse_input(ElementState::Pressed, MouseButton::Left);
            app.mouse_input(ElementState::Released, MouseButton::Left);
            assert_eq!(app.focus, None);
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            assert!(!events.iter().any(|event| event["type"] == "click"));
        }).unwrap().join().unwrap();
    }

    #[test]
    fn pointer_host_reentrant_capture_requests_are_bounded_and_consumed() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = mouse_state();
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("c\x1f3\x1fbutton\x1ei\x1f3\x1f1\x1f-"));
            app.mouse_input(ElementState::Pressed, MouseButton::Left);
            app.app.host().ctx.with(|ctx| ctx.eval::<(), _>(r#"
                let pending = '';
                const recordInput = VLINE.input;
                VLINE.input = json => {
                    const e = JSON.parse(json);
                    if (e.type === 'gotpointercapture') pending += `p\x1f${e.id===2?3:2}\x1f__pointerCaptureRequest\x1f{"pointerId":1,"capture":true}\x1e`;
                    return recordInput(json);
                };
                VLINE.take = () => { const ops = pending; pending = ''; return ops; };
            "#).unwrap());
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("p\x1f2\x1f__pointerCaptureRequest\x1f{\"pointerId\":1,\"capture\":true}"));
            app.sync_pointer_capture();
            assert_eq!(app.pointer_tracker.captured(), None);
            assert_eq!(app.pointer_tracker.buttons(), 0);
            assert!(app.take_pointer_requests().is_empty());
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            assert!(events.len() < 100, "capture loop must fail closed, not grow without bound");
            assert!(events.iter().any(|event| event["type"] == "pointercancel"));
            app.sync_pointer_capture();
            assert_eq!(app.app.call_str_ret_arg("events", ""), serde_json::to_string(&events).unwrap());
        }).unwrap().join().unwrap();
    }

    #[test]
    fn pointer_host_hover_removal_cannot_deliver_later_motion_to_a_detached_node() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = mouse_state();
            app.app.host().ctx.with(|ctx| ctx.eval::<(), _>(r#"
                let pending = '';
                const recordInput = VLINE.input;
                VLINE.input = json => { const e=JSON.parse(json); if(e.type==='pointerover' && e.id===2) pending='r\x1f2'; return recordInput(json); };
                VLINE.take = () => { const ops=pending; pending=''; return ops; };
            "#).unwrap());
            app.move_pointer(Some((10.0, 10.0)));
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            assert!(!events.iter().any(|event| event["type"] == "pointermove" && event["id"] == 2), "precomputed boundary events must not outlive a handler removing their target");
            assert_eq!(app.pointer_tracker.hover(), None);
        }).unwrap().join().unwrap();
    }

    #[test]
    fn pointer_host_capture_changes_refresh_hover_without_a_physical_move() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = mouse_state();
            app.move_pointer(Some((10.0, 10.0)));
            app.mouse_input(ElementState::Pressed, MouseButton::Left);
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("p\x1f2\x1f__pointerCaptureRequest\x1f{\"pointerId\":1,\"capture\":true}"));
            app.sync_pointer_capture();
            app.move_pointer(Some((200.0, 10.0)));
            assert_eq!(app.pointer_tracker.hover(), Some(2));
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("p\x1f2\x1f__pointerCaptureRequest\x1f{\"pointerId\":1,\"capture\":false}"));
            app.sync_pointer_capture();
            assert_ne!(app.pointer_tracker.hover(), Some(2), "releasing capture must reconcile hover at the current physical point");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn pointer_host_capture_request_order_and_mouse_payload_use_logical_pixels() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = mouse_state();
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("c\x1f3\x1fbutton\x1ei\x1f3\x1f1\x1f-"));
            app.mouse_input(ElementState::Pressed, MouseButton::Left);
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops(concat!(
                "p\x1f3\x1f__pointerCaptureRequest\x1f{\"pointerId\":1,\"capture\":true,\"sequence\":1}\x1e",
                "p\x1f2\x1f__pointerCaptureRequest\x1f{\"pointerId\":1,\"capture\":true,\"sequence\":2}"
            )));
            app.sync_pointer_capture();
            assert_eq!(app.pointer_tracker.captured(), Some(2), "cross-node capture order is request sequence, not arena ID");
            app.pointer = (30.0, 14.0);
            app.modifiers = ModifiersState::CONTROL | ModifiersState::SHIFT | ModifiersState::ALT | ModifiersState::SUPER;
            let event = app.pointer_tracker.move_to(app.app.tree(), Some(3), app.pointer).pop().unwrap();
            app.pointer_event_at_scale(&event, "pointermove", 2.0);
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            let event = events.last().unwrap();
            assert_eq!(event["clientX"], 15.0); assert_eq!(event["clientY"], 7.0);
            assert_eq!(event["id"], 2); assert_eq!(event["pointerId"], 1); assert_eq!(event["pointerType"], "mouse");
            assert_eq!(event["buttons"], 1); assert_eq!(event["button"], -1); assert_eq!(event["detail"], 0);
            for modifier in ["ctrl", "shift", "alt", "meta"] { assert_eq!(event[modifier], true); }
        }).unwrap().join().unwrap();
    }

    #[test]
    fn pointer_host_up_removal_cancels_activation_and_capture_without_default_focus_edits() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = mouse_state();
            app.mouse_input(ElementState::Pressed, MouseButton::Left);
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("p\x1f2\x1f__pointerCaptureRequest\x1f{\"pointerId\":1,\"capture\":true}"));
            app.sync_pointer_capture();
            app.app.host().ctx.with(|ctx| ctx.eval::<(), _>(r#"
                let pending = '';
                const recordInput = VLINE.input;
                VLINE.input = json => { const e=JSON.parse(json); if(e.type==='pointerup') pending='r\x1f2'; return recordInput(json); };
                VLINE.take = () => { const ops=pending; pending=''; return ops; };
            "#).unwrap());
            app.mouse_input(ElementState::Released, MouseButton::Left);
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            assert!(!events.iter().any(|event| event["type"] == "click"));
            assert!(events.iter().any(|event| event["type"] == "lostpointercapture"));
            assert_eq!(app.pointer_tracker.captured(), None);
            assert_eq!(app.pointer_tracker.pressed(), None);
        }).unwrap().join().unwrap();
    }

    #[test]
    fn pointer_host_pending_capture_cancellation_does_not_restore_a_superseded_request() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = mouse_state();
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("c\x1f3\x1fbutton\x1ei\x1f3\x1f1\x1f-"));
            app.mouse_input(ElementState::Pressed, MouseButton::Left);
            // set(A), set(B), release(B) in one handler: B's latest prop replaces
            // its set request, but A must not be resurrected by arena replay.
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops(concat!(
                "p\x1f2\x1f__pointerCaptureRequest\x1f{\"pointerId\":1,\"capture\":true,\"sequence\":1}\x1e",
                "p\x1f3\x1f__pointerCaptureRequest\x1f{\"pointerId\":1,\"capture\":false,\"sequence\":3}"
            )));
            app.sync_pointer_capture();
            assert_eq!(app.pointer_tracker.captured(), None, "the newest pending capture override wins before host confirmation");
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            assert!(!events.iter().any(|event| event["type"] == "gotpointercapture"));
        }).unwrap().join().unwrap();
    }

    #[test]
    fn pointer_host_chorded_mouse_buttons_have_one_pointer_down_and_up() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = mouse_state();
            app.mouse_input(ElementState::Pressed, MouseButton::Left);
            app.mouse_input(ElementState::Pressed, MouseButton::Right);
            app.mouse_input(ElementState::Released, MouseButton::Left);
            app.mouse_input(ElementState::Released, MouseButton::Right);
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            let pointer: Vec<_> = events.iter().filter(|event| ["pointerdown", "pointermove", "pointerup"].contains(&event["type"].as_str().unwrap_or("")))
                .map(|event| (event["type"].as_str().unwrap(), event["buttons"].as_u64().unwrap())).collect();
            assert_eq!(pointer, [("pointerdown",1), ("pointermove",3), ("pointermove",2), ("pointerup",0)],
                "one mouse device is one pointer; button chords are pointermove plus compatibility mouse phases");
            assert_eq!(events.iter().filter(|event| event["type"] == "mousedown").count(), 2);
            assert_eq!(events.iter().filter(|event| event["type"] == "mouseup").count(), 2);
        }).unwrap().join().unwrap();
    }

    #[test]
    fn pointer_host_selection_drag_delivers_captured_motion_before_cancellable_selection_default() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = mouse_state();
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops(concat!(
                "r\x1f2\x1ec\x1f2\x1ftextarea\x1ei\x1f2\x1f1\x1f-\x1e",
                "y\x1f2\x1fwidth\x1f180px\x1ey\x1f2\x1fheight\x1f80px\x1e",
                "y\x1f2\x1ffont-size\x1f16px\x1ey\x1f2\x1fline-height\x1f20px\x1e",
                "p\x1f2\x1f__inputValue\x1fab\ncd"
            )));
            let tree = app.app.tree().clone();
            let layout = VLayout::build_with_font(&tree, 300.0, 120.0, Some(&mut app.font)).unwrap();
            app.snapshot = Some((tree, layout));
            app.move_pointer(Some((0.0, 30.0)));
            app.mouse_input(ElementState::Pressed, MouseButton::Left);
            assert!(app.selecting);
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("p\x1f2\x1f__pointerCaptureRequest\x1f{\"pointerId\":1,\"capture\":true}"));
            app.sync_pointer_capture();
            let start = app.form.as_ref().unwrap().input.selection();
            app.app.host().ctx.with(|ctx| ctx.globals().set("preventType", "pointermove").unwrap());
            app.move_pointer(Some((200.0, 30.0)));
            assert_eq!(app.form.as_ref().unwrap().input.selection(), start, "canceled pointermove suppresses drag-selection default");
            app.app.host().ctx.with(|ctx| ctx.globals().set("preventType", "").unwrap());
            app.move_pointer(Some((200.0, 30.0)));
            assert_eq!(app.form.as_ref().unwrap().input.selected_text(), "cd");
            app.mouse_input(ElementState::Released, MouseButton::Left);
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            assert!(events.iter().any(|event| event["type"] == "pointermove" && event["id"] == 2 && event["clientX"] == 200.0));
            assert!(events.iter().any(|event| event["type"] == "mousemove" && event["id"] == 2 && event["clientX"] == 200.0));
            assert!(events.iter().any(|event| event["type"] == "mouseup" && event["id"] == 2));
            assert!(!app.selecting);
        }).unwrap().join().unwrap();
    }

    #[test]
    fn pointer_host_remount_notifies_capture_loss_before_old_runtime_unmount() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = mouse_state();
            app.mouse_input(ElementState::Pressed, MouseButton::Left);
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("p\x1f2\x1f__pointerCaptureRequest\x1f{\"pointerId\":1,\"capture\":true}"));
            app.sync_pointer_capture();
            app.app.host().ctx.with(|ctx| ctx.eval::<(), _>(r#"
                let canceled=false, lost=false;
                const recordInput=VLINE.input;
                VLINE.input=json=>{const e=JSON.parse(json); canceled ||= e.type==='pointercancel'; lost ||= e.type==='lostpointercapture'; return recordInput(json)};
                VLINE.unmount=()=>{if(!canceled || !lost) throw Error('capture-was-not-released-before-unmount'); return ''};
            "#).unwrap());
            let mut next = package("B", 2);
            next.bundle = "globalThis.VLINE={mount(){return ''},take(){return ''},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}".into();
            let mut identity: serde_json::Value = serde_json::from_slice(&next.files["dev.json"]).unwrap();
            identity["scriptHash"] = serde_json::Value::String("b".repeat(64));
            next.files.insert("dev.json".into(), identity.to_string().into_bytes());
            app.update(std::env::current_dir().unwrap().join("B"), next).unwrap();
            assert_eq!(app.pointer_tracker.captured(), None);
            assert_eq!(app.pointer_tracker.pressed(), None);
            assert_eq!(app.pointer_tracker.hover(), None);
            assert_eq!(app.pointer_tracker.buttons(), 0);
        }).unwrap().join().unwrap();
    }

    #[test]
    fn pointer_host_outside_release_closes_js_pointer_lifecycle_without_fake_capture_delivery() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = mouse_state();
            app.app.host().ctx.with(|ctx| ctx.eval::<(), _>(r#"
                let active=false;
                const recordInput=VLINE.input;
                VLINE.input=json=>{const e=JSON.parse(json); if(e.type==='pointerdown') active=true; if(e.type==='pointerup'||e.type==='pointercancel') active=false; return recordInput(json)};
                VLINE.active=()=>String(active);
            "#).unwrap());
            app.mouse_input(ElementState::Pressed, MouseButton::Left);
            app.move_pointer(None);
            app.mouse_input(ElementState::Released, MouseButton::Left);
            assert_eq!(app.app.call_str_ret_arg("active", ""), "false", "JS capture eligibility must end even with no hit target");
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            assert!(!events.iter().any(|event| event["type"] == "click"));
            assert!(!events.iter().any(|event| event["type"] == "mouseup" && event["id"] == 2), "outside delivery to old target requires capture");
            assert_eq!(app.pointer_tracker.buttons(), 0);
        }).unwrap().join().unwrap();
    }

    #[test]
    fn pointer_host_capture_sync_does_not_resume_timers_behind_a_development_error() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = mouse_state();
            app.app.host().ctx.with(|ctx| ctx.eval::<(), _>("let ticks=0;VLINE.pumpTimers=()=>{ticks++};VLINE.ticks=()=>String(ticks)").unwrap());
            app.dev_error = Some("build failed".into());
            assert!(app.redraw().is_err(), "fixture intentionally has no live window");
            assert_eq!(app.app.call_str_ret_arg("ticks", ""), "0", "capture synchronization must preserve the existing development-error timer pause");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn pointer_host_review_cancel_pending_transfer_releases_the_confirmed_owner() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = mouse_state();
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("c\x1f3\x1fbutton\x1ei\x1f3\x1f1\x1f-"));
            app.mouse_input(ElementState::Pressed, MouseButton::Left);
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops(
                "p\x1f2\x1f__pointerCaptureRequest\x1f{\"pointerId\":1,\"capture\":true,\"sequence\":1}"));
            app.sync_pointer_capture();
            assert_eq!(app.pointer_tracker.captured(), Some(2));
            // A is confirmed; one handler requests B, then cancels that pending
            // override. The latest B prop survives replay, but the override is null.
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops(concat!(
                "p\x1f3\x1f__pointerCaptureRequest\x1f{\"pointerId\":1,\"capture\":true,\"sequence\":2}\x1e",
                "p\x1f3\x1f__pointerCaptureRequest\x1f{\"pointerId\":1,\"capture\":false,\"sequence\":3}"
            )));
            app.sync_pointer_capture();
            assert_eq!(app.pointer_tracker.captured(), None, "canceling pending B must clear the override, not leave confirmed A captured");
            assert_eq!(app.app.tree().get(3).unwrap().prop("__pointerCaptureRequest"), None);
            app.move_pointer(Some((200.0, 10.0)));
            app.mouse_input(ElementState::Released, MouseButton::Left);
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            assert_eq!(events.iter().filter(|event| event["type"] == "lostpointercapture" && event["id"] == 2).count(), 1);
            assert!(!events.iter().any(|event| event["type"] == "gotpointercapture" && event["id"] == 3));
            assert!(!events.iter().any(|event| ["pointermove", "pointerup", "mouseup"].contains(&event["type"].as_str().unwrap_or(""))
                && event["id"] == 2 && event["clientX"] == 200.0), "outside events must no longer route to A");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn pointer_host_review_canceled_right_first_chord_cannot_focus_or_select() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = keyboard_state();
            app.focus_node(None);
            app.pointer = (10.0, 10.0);
            app.app.host().ctx.with(|ctx| ctx.eval::<(), _>(r#"
                const recordInput=VLINE.input;
                VLINE.input=json=>{const e=JSON.parse(json); const result=recordInput(json); return e.type==='pointerdown' && e.button===2 ? '1' : result};
            "#).unwrap());
            app.mouse_input(ElementState::Pressed, MouseButton::Right);
            assert!(app.pointer_tracker.mouse_suppressed());
            app.mouse_input(ElementState::Pressed, MouseButton::Left);
            assert_eq!(app.focus, None, "the canceled initial pointerdown suppresses defaults across later mouse chords");
            assert!(!app.selecting, "suppressed compatibility mousedown cannot start selection");
            assert!(app.form.is_none());
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            assert!(events.iter().any(|event| event["type"] == "pointermove" && event["button"] == 0 && event["buttons"] == 3));
            assert!(!events.iter().any(|event| event["type"] == "mousedown"));
            app.mouse_input(ElementState::Released, MouseButton::Left);
            app.mouse_input(ElementState::Released, MouseButton::Right);
            assert!(!app.pointer_tracker.mouse_suppressed());
            app.mouse_input(ElementState::Pressed, MouseButton::Left);
            assert_eq!(app.focus, Some(2), "a later independent gesture can use its normal focus default");
            assert!(app.selecting);
            app.mouse_input(ElementState::Released, MouseButton::Left);
        }).unwrap().join().unwrap();
    }

    #[test]
    fn development_rejects_replayed_generation_after_a_newer_update() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let source = "globalThis.VLINE={mount(){return ''},take(){return ''},devPatch(){return ''},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}";
            let mut state = state(source);
            let root = std::env::current_dir().unwrap();
            state.update(root.join("B"), package("B", 2)).unwrap();
            assert!(state.update(root.join("A"), package("A", 1)).is_err(), "A -> B -> A must reject the stale update");
            assert_eq!(state.last_build, "B", "a rejected update must keep the accepted generation");
            state.app.unmount();
        }).unwrap().join().unwrap();
    }

    #[test]
    fn development_patch_error_is_returned_without_accepting_the_revision() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let source = "globalThis.VLINE={mount(){return ''},take(){return ''},devPatch(){throw Error('invalid-patch')},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}";
            let mut state = state(source);
            let result = state.update(std::env::current_dir().unwrap().join("B"), package("B", 2));
            assert!(result.unwrap_err().contains("invalid-patch"));
            assert_eq!(state.last_build, "A");
            assert_eq!(state.dev_revision.as_ref().unwrap().revision, 1);
            state.app.unmount();
        }).unwrap().join().unwrap();
    }

    #[test]
    fn pointer_selection_uses_the_focused_multiline_layout() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let source = "globalThis.VLINE={mount(){return ''},take(){return ''},input(){return '0'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}";
            let mut state = state(source);
            let mut tree = Tree::new();
            tree.replay(&crabpad_runtime::vline::parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1ftextarea\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fwidth\x1f180px\x1ey\x1f2\x1fheight\x1f80px\x1ey\x1f2\x1ffont-size\x1f16px\x1ey\x1f2\x1fline-height\x1f20px"));
            let layout = VLayout::build_with_font(&tree, 300.0, 120.0, Some(&mut state.font)).unwrap();
            state.snapshot = Some((tree, layout));
            state.form = Some(FocusedInput { id: 2, input: TextInput::new("ab\ncd".into()) });
            state.pointer = (0.0, 30.0);
            state.select_pointer(false);
            assert_eq!(state.form.as_ref().unwrap().input.caret(), 3);
            state.pointer = (170.0, 30.0);
            state.select_pointer(true);
            assert_eq!(state.form.as_ref().unwrap().input.selected_text(), "cd");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn pointer_selection_inverse_maps_the_presented_affine_textarea() {
        std::thread::Builder::new().stack_size(32*1024*1024).spawn(|| {
            let source="globalThis.VLINE={mount(){return ''},take(){return ''},input(){return '0'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}";
            for dpi in [1.0,1.5,2.0] {
                let mut state=state(source);
                let mut tree=Tree::new();
                tree.replay(&crabpad_runtime::vline::parse_ops(concat!(
                    "c\x1f1\x1fROOT\x1ec\x1f2\x1ftextarea\x1ei\x1f2\x1f1\x1f-\x1e",
                    "y\x1f2\x1fposition\x1fabsolute\x1ey\x1f2\x1fleft\x1f100px\x1ey\x1f2\x1ftop\x1f40px\x1ey\x1f2\x1fwidth\x1f180px\x1ey\x1f2\x1fheight\x1f80px\x1ey\x1f2\x1ffont-size\x1f16px\x1ey\x1f2\x1fline-height\x1f20px\x1ey\x1f2\x1ftransform\x1frotate(90deg)\x1ey\x1f2\x1ftransform-origin\x1f0 0"
                )));
                tree.resolve_native_styles_scaled(ThemeKind::Light,400.0,300.0,dpi);
                let layout=VLayout::build_with_font(&tree,400.0*dpi,300.0*dpi,Some(&mut state.font)).unwrap();
                state.snapshot=Some((tree,layout));
                state.form=Some(FocusedInput {id:2,input:TextInput::new("ab\ncd".into())});
                state.pointer=(70.0*dpi,40.0*dpi);
                state.select_pointer(false);
                assert_eq!(state.form.as_ref().unwrap().input.caret(),3,"rotated second-row start dpi={dpi}");
                state.pointer=(70.0*dpi,210.0*dpi);
                state.select_pointer(true);
                assert_eq!(state.form.as_ref().unwrap().input.selected_text(),"cd","rotated selection dpi={dpi}");
            }
        }).unwrap().join().unwrap();
    }

    #[test]
    fn ime_cursor_area_starts_at_the_shaped_caret_and_excludes_exactly_one_line() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            for dpi in [1.0, 1.5, 2.0] {
                let mut app = keyboard_state();
                let mut tree = app.app.tree().clone();
                tree.replay(&crabpad_runtime::vline::parse_ops(concat!(
                    "y\x1f2\x1ffont-size\x1f14px\x1ey\x1f2\x1fline-height\x1f20px\x1e",
                    "y\x1f2\x1fpadding\x1f4px\x1ey\x1f2\x1ftransform\x1ftranslate(10px,12px)"
                )));
                tree.resolve_native_styles_scaled(ThemeKind::Light, 300.0, 120.0, dpi);
                let layout = VLayout::build_with_font(&tree, 300.0 * dpi, 120.0 * dpi, Some(&mut app.font)).unwrap();
                app.snapshot = Some((tree, layout));
                let rect = app.snapshot.as_ref().unwrap().1.content_rect(2).unwrap();
                let height = app.snapshot.as_ref().unwrap().0.text_line_height(2);
                let area = app.ime_cursor_area(dpi).expect("editable input has a shaped caret area");
                assert_eq!(area.0, [rect.x.floor() as i32, (rect.y + ((rect.h - height) / 2.0).max(0.0)).floor() as i32],
                    "IME exclusion begins at the caret top, not one extra line below; pure translation is already in the content rect, dpi={dpi}");
                assert_eq!(area.1, [(2.0 * dpi).ceil() as u32, height.ceil() as u32], "logical caret width scales once, dpi={dpi}");
            }
        }).unwrap().join().unwrap();
    }

    #[test]
    fn composition_cancel_clears_preedit_even_after_readonly_disables_editing() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let source = "globalThis.VLINE={mount(){return ''},take(){return ''},input(){return '0'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}";
            let mut state = state(source);
            state.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1finput\x1ei\x1f2\x1f1\x1f-\x1ep\x1f2\x1freadonly\x1ftrue"));
            let mut input = TextInput::new("value".into());
            input.set_preedit("ni", Some((2, 2)));
            state.form = Some(FocusedInput { id: 2, input });
            state.ime(Ime::Preedit(String::new(), None));
            assert_eq!(state.form.as_ref().unwrap().input.preedit(), "");
            state.form.as_mut().unwrap().input.set_preedit("ni", Some((2, 2)));
            state.ime(Ime::Disabled);
            assert_eq!(state.form.as_ref().unwrap().input.preedit(), "");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn composition_commit_emits_one_end_with_the_committed_value() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let source = "let events=[];globalThis.VLINE={mount(){return ''},take(){return ''},input(json){events.push(JSON.parse(json));return '0'},events(){return JSON.stringify(events)},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}";
            let mut state = state(source);
            state.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1finput\x1ei\x1f2\x1f1\x1f-"));
            let mut input = TextInput::new("abc".into());
            input.select(1, 2);
            state.form = Some(FocusedInput { id: 2, input });
            state.ime(Ime::Preedit("ni".into(), Some((2, 2))));
            assert_eq!(state.form.as_ref().unwrap().input.text(), "abc");
            state.ime(Ime::Preedit(String::new(), None));
            state.ime(Ime::Commit("你".into()));
            state.ime(Ime::Disabled);
            let events: Vec<serde_json::Value> = serde_json::from_str(&state.app.call_str_ret_arg("events", "")).unwrap();
            let ends: Vec<_> = events.iter().filter(|event| event["type"] == "compositionend").collect();
            assert_eq!(ends.len(), 1, "winit clears preedit before commit; that must not emit a separate end: {events:?}");
            assert_eq!(ends[0]["data"], "你");
            assert_eq!(ends[0]["text"], "a你c", "compositionend must observe the committed value");
            assert_eq!(events.iter().filter(|event| event["type"] == "compositionstart").count(), 1);
            assert_eq!(events.iter().filter(|event| event["type"] == "input").count(), 1);
            assert_eq!(events.last().unwrap()["text"], "a你c");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn idle_ime_disable_does_not_emit_an_orphan_composition_end() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let source = "let events=[];globalThis.VLINE={mount(){return ''},take(){return ''},input(json){events.push(JSON.parse(json));return '0'},events(){return JSON.stringify(events)},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}";
            let mut state = state(source);
            state.form = Some(FocusedInput { id: 2, input: TextInput::new("value".into()) });
            state.ime(Ime::Disabled);
            state.ime(Ime::Disabled);
            assert_eq!(state.app.call_str_ret_arg("events", ""), "[]", "disable with no active composition is not an end event");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn cleared_preedit_cancels_once_at_the_end_of_the_event_batch() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let source = "let events=[];globalThis.VLINE={mount(){return ''},take(){return ''},input(json){events.push(JSON.parse(json));return '0'},events(){return JSON.stringify(events)},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}";
            let mut state = state(source);
            state.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1finput\x1ei\x1f2\x1f1\x1f-"));
            state.form = Some(FocusedInput { id: 2, input: TextInput::new("value".into()) });
            state.ime(Ime::Preedit("ni".into(), Some((2, 2))));
            state.ime(Ime::Preedit(String::new(), None));
            assert!(state.form.as_ref().unwrap().input.is_composing(), "cleared preedit may be followed by a commit in the same batch");
            state.flush_composition_clear();
            state.flush_composition_clear();
            state.ime(Ime::Disabled);
            let events: Vec<serde_json::Value> = serde_json::from_str(&state.app.call_str_ret_arg("events", "")).unwrap();
            assert_eq!(events.iter().filter(|event| event["type"] == "compositionend").count(), 1);
            assert!(!events.iter().any(|event| event["type"] == "input"), "cancel does not mutate v-model");
            assert_eq!(state.form.as_ref().unwrap().input.text(), "value");
            assert!(!state.form.as_ref().unwrap().input.is_composing());
        }).unwrap().join().unwrap();
    }

    #[test]
    fn stationary_click_after_scrolling_does_not_create_a_selection() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let source = "globalThis.VLINE={mount(){return ''},take(){return ''},input(){return '0'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}";
            let mut state = state(source);
            let mut tree = Tree::new();
            tree.replay(&crabpad_runtime::vline::parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1ftextarea\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fwidth\x1f180px\x1ey\x1f2\x1fheight\x1f40px\x1ey\x1f2\x1ffont-size\x1f16px\x1ey\x1f2\x1fline-height\x1f20px"));
            let layout = VLayout::build_with_font(&tree, 300.0, 120.0, Some(&mut state.font)).unwrap();
            state.snapshot = Some((tree, layout));
            state.form = Some(FocusedInput { id: 2, input: TextInput::new("ab\ncd\nef".into()) });
            state.pointer = (1.0, 10.0);
            state.select_pointer(false);
            let pressed = state.form.as_ref().unwrap().input.caret();
            assert_eq!(pressed, 3);
            state.select_pointer(true);
            assert_eq!(state.form.as_ref().unwrap().input.selection(), (pressed, pressed), "mouseup at the same point must use the same scrolled text geometry");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn development_update_consumes_new_window_configuration() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let source = "globalThis.VLINE={mount(){return ''},take(){return ''},devPatch(){return ''},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}";
            let mut state = state(source);
            let mut next = package("B", 2);
            next.files.insert("native.config.json".into(), br#"{"title":"new title","width":720,"height":480}"#.to_vec());
            state.update(std::env::current_dir().unwrap().join("B"), next).unwrap();
            assert_eq!(state.title, "new title");
            assert_eq!(state.size, (720, 480));
            state.app.unmount();
        }).unwrap().join().unwrap();
    }

    #[test]
    fn development_update_consumes_structured_window_configuration() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let source = "globalThis.VLINE={mount(){return ''},take(){return ''},devPatch(){return ''},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}";
            let mut state = state(source);
            let mut next = package("B", 2);
            next.files.insert(
                "native.config.json".into(),
                br#"{"title":"old","window":{"title":"Shell","width":1280,"height":720,"minWidth":640,"decorations":false,"alwaysOnTop":true,"visible":false,"center":true}}"#.to_vec(),
            );
            state.update(std::env::current_dir().unwrap().join("B"), next).unwrap();
            assert_eq!(state.title, "Shell");
            assert_eq!(state.size, (1280, 720));
            assert_eq!(state.window_config.min_width, Some(640));
            assert!(!state.window_config.decorations);
            assert!(state.window_always_on_top);
            assert!(!state.window_visible);
            assert!(state.window_config.center);
            state.app.unmount();
        }).unwrap().join().unwrap();
    }

    #[test]
    fn window_commands_update_host_state_and_reject_malformed_payload() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let source = r#"
                let ops = 'c\x1f1\x1fROOT\x1ep\x1f1\x1f__windowCommands\x1f[{"op":"setTitle","title":"Dynamic"},{"op":"setSize","width":1024,"height":768},{"op":"setAlwaysOnTop","alwaysOnTop":true},{"op":"hide"}]';
                globalThis.VLINE = {
                    mount() { return '' },
                    take() { const out = ops; ops = ''; return out },
                    diag() { return '{"error":"","warn":""}' },
                    unmount() { return '' }
                };
            "#;
            let mut app = state(source);
            app.sync_window_commands(None);
            assert_eq!(app.title, "Dynamic");
            assert_eq!(app.size, (1024, 768));
            assert!(app.window_always_on_top);
            assert!(!app.window_visible);
            assert!(app.app.tree().get(1).unwrap().prop("__windowCommands").is_none());

            // Malformed command batch must be rejected without mutating host state.
            app.app.tree_mut().apply(&crabpad_runtime::vline::tree::Op::PatchProp {
                id: 1,
                key: "__windowCommands".into(),
                value: Some(r#"[{"op":"setSize","width":10,"height":10}]"#.into()),
            });
            app.sync_window_commands(None);
            assert_eq!(app.size, (1024, 768));
            app.app.unmount();
        }).unwrap().join().unwrap();
    }

    #[test]
    fn host_requests_roundtrip_store_persistence() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let source = r#"
                let ops = 'c\x1f1\x1fROOT\x1ep\x1f1\x1f__hostRequests\x1f[{"id":1,"method":"store.set","params":{"key":"lang","value":"zh-CN"}},{"id":2,"method":"store.get","params":{"key":"lang"}}]';
                let lastResults = '';
                globalThis.VLINE = {
                    mount() { return '' },
                    take() { const out = ops; ops = ''; return out },
                    hostResult(json) { lastResults = json; return '' },
                    readResults() { return lastResults },
                    diag() { return '{"error":"","warn":""}' },
                    unmount() { return '' }
                };
            "#;
            let mut app = state(source);
            let dir = paths::scratch().join(format!(
                "crabpad-native-host-rpc-{}-{}",
                std::process::id(),
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
            ));
            app.kv_store = KvStore::new(dir.clone());
            app.sync_host_requests(None);
            let raw = app.app.call_str_ret("readResults");
            let results: serde_json::Value = serde_json::from_str(&raw).expect("hostResult JSON");
            assert_eq!(results[0]["id"], 1);
            assert_eq!(results[0]["ok"], true);
            assert_eq!(results[1]["id"], 2);
            assert_eq!(results[1]["ok"], true);
            assert_eq!(results[1]["result"], "zh-CN");
            app.app.unmount();
            let _ = std::fs::remove_dir_all(&dir);
        }).unwrap().join().unwrap();
    }

    #[test]
    fn capabilities_event_bus_and_custom_commands_roundtrip() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let source = r#"
                let ops = 'c\x1f1\x1fROOT\x1ep\x1f1\x1f__hostRequests\x1f[{"id":1,"method":"math.sum","params":{"a":4,"b":6}},{"id":2,"method":"store.get","params":{"key":"secret"}},{"id":3,"method":"events.emit","params":{"event":"app:ping","payload":{"n":7}}}]';
                let lastResults = '';
                let lastEvent = '';
                globalThis.VLINE = {
                    mount() { return '' },
                    take() { const out = ops; ops = ''; return out },
                    hostResult(json) { lastResults = json; return '' },
                    hostEvent(json) { lastEvent = json; return '' },
                    readResults() { return lastResults },
                    readEvent() { return lastEvent },
                    diag() { return '{"error":"","warn":""}' },
                    unmount() { return '' }
                };
            "#;
            let mut app = state(source);
            app.capabilities = CapabilityPolicy::from_grants(["events", "invoke:math"]).unwrap();
            app.commands
                .register("math.sum", |p| {
                    Ok(serde_json::json!(p["a"].as_i64().unwrap_or(0) + p["b"].as_i64().unwrap_or(0)))
                })
                .unwrap();
            app.sync_host_requests(None);
            let results: serde_json::Value = serde_json::from_str(&app.app.call_str_ret("readResults")).unwrap();
            assert_eq!(results[0]["ok"], true);
            assert_eq!(results[0]["result"], 10);
            assert_eq!(results[1]["ok"], false);
            assert!(results[1]["error"].as_str().unwrap().contains("permission denied"));
            assert_eq!(results[2]["ok"], true);

            let event: serde_json::Value = serde_json::from_str(&app.app.call_str_ret("readEvent")).unwrap();
            assert_eq!(event["event"], "app:ping");
            assert_eq!(event["source"], "main");
            assert_eq!(event["payload"]["n"], 7);

            // Restricted policy without 'window' grant must block runtime window mutations.
            app.title = "Locked".into();
            app.app.tree_mut().apply(&crabpad_runtime::vline::tree::Op::PatchProp {
                id: 1,
                key: "__windowCommands".into(),
                value: Some(r#"[{"op":"setTitle","title":"Hacked"}]"#.into()),
            });
            app.sync_window_commands(None);
            assert_eq!(app.title, "Locked");

            app.app.unmount();
        }).unwrap().join().unwrap();
    }

    #[test]
    fn development_remount_error_preserves_the_previous_runtime() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let source = "globalThis.VLINE={mount(){return ''},take(){return ''},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){throw Error('old-runtime-was-unmounted')}}";
            let mut state = state(source);
            let mut next = package("B", 2);
            next.bundle = "throw Error('bad-author-module')".into();
            let mut identity: serde_json::Value = serde_json::from_slice(&next.files["dev.json"]).unwrap();
            identity["scriptHash"] = serde_json::Value::String("b".repeat(64));
            next.files.insert("dev.json".into(), identity.to_string().into_bytes());
            let result = state.update(std::env::current_dir().unwrap().join("B"), next);
            assert!(result.unwrap_err().contains("bad-author-module"));
            assert_eq!(state.last_build, "A");
            assert_eq!(state.app.diag(), "{\"error\":\"\",\"warn\":\"\"}");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn user_select_all_static_text_click_reaches_the_native_selection_default() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = mouse_state();
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops(concat!(
                "r\x1f2\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1e",
                "y\x1f2\x1fdisplay\x1fblock\x1ey\x1f2\x1fwidth\x1f180px\x1ey\x1f2\x1fheight\x1f60px\x1e",
                "y\x1f2\x1ffont-size\x1f20px\x1ey\x1f2\x1fline-height\x1f24px\x1e",
                "y\x1f2\x1fuser-select\x1fall\x1es\x1f2\x1fA😀e\u{301}你Z"
            )));
            let mut tree = app.app.tree().clone();
            tree.resolve_native_styles(ThemeKind::Light, 300.0, 120.0);
            let layout = VLayout::build_with_font(&tree, 300.0, 120.0, Some(&mut app.font)).unwrap();
            app.snapshot = Some((tree, layout));
            app.pointer = (10.0, 10.0);
            app.mouse_input(ElementState::Pressed, MouseButton::Left);
            app.mouse_input(ElementState::Released, MouseButton::Left);
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            let selected = events.iter().rev().find(|event| event["type"] == "documentselection")
                .expect("a static text click must have an actual host selection/copy consumer");
            assert_eq!(selected["text"], "A😀e\u{301}你Z");
            assert_eq!(app.focus, None, "static selection does not pretend the div is an editable input");
            assert!(app.form.is_none());
        }).unwrap().join().unwrap();
    }

    #[test]
    fn user_select_clear_request_is_consumed_once_and_only_changes_static_selection() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = mouse_state();
            let mut input = TextInput::new("Selectable".into());
            input.select(0, input.text().len());
            app.document_selection = Some(DocumentSelection { id: 2, input });
            app.publish_document_selection();
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("p\x1f1\x1f__clearDocumentSelectionRequest\x1f1"));
            app.sync_focus();
            assert!(app.document_selection.is_none(), "author clear requests must reach the host authority");
            assert!(app.app.tree().get(1).unwrap().prop("__clearDocumentSelectionRequest").is_none());
            assert!(app.app.tree().get(2).unwrap().prop("__documentSelectionStart").is_none());
            assert!(app.form.is_none(), "static clear requests do not create or mutate an editable form");
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            assert_eq!(events.last().unwrap()["text"], "");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn user_select_static_text_mutation_and_escape_revoke_the_copied_range() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = mouse_state();
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops(concat!(
                "r\x1f2\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1e",
                "y\x1f2\x1fdisplay\x1fblock\x1ey\x1f2\x1fwidth\x1f180px\x1ey\x1f2\x1fheight\x1f60px\x1e",
                "y\x1f2\x1fuser-select\x1fall\x1es\x1f2\x1fOriginal"
            )));
            let mut tree = app.app.tree().clone();
            tree.resolve_native_styles(ThemeKind::Light, 300.0, 120.0);
            let layout = VLayout::build_with_font(&tree, 300.0, 120.0, Some(&mut app.font)).unwrap();
            app.snapshot = Some((tree, layout));
            app.mouse_input(ElementState::Pressed, MouseButton::Left);
            app.mouse_input(ElementState::Released, MouseButton::Left);
            assert_eq!(app.document_selection.as_ref().unwrap().input.selected_text(), "Original");
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("s\x1f2\x1fChanged"));
            app.sync_focus();
            assert!(app.document_selection.is_none(), "a text mutation must not keep copying the old paragraph");
            assert!(app.app.tree().get(2).unwrap().prop("__documentSelectionStart").is_none());
            let mut input = TextInput::new("Changed".into());
            input.select(0, 7);
            app.document_selection = Some(DocumentSelection { id: 2, input });
            send_key(&mut app, Key::Named(NamedKey::Escape), ElementState::Pressed, None, false);
            assert!(app.document_selection.is_none(), "Escape clears static selection even with no editable focus");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn user_select_static_ctrl_a_keeps_the_div_unfocused_and_selects_its_whole_shaped_text() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = mouse_state();
            let mut input = TextInput::new("A😀e\u{301}你Z".into());
            input.select(1, 5);
            app.document_selection = Some(DocumentSelection { id: 2, input });
            app.modifiers = ModifiersState::CONTROL;
            send_key(&mut app, Key::Character("a".into()), ElementState::Pressed, None, false);
            assert_eq!(app.document_selection.as_ref().unwrap().input.selected_text(), "A😀e\u{301}你Z",
                "static keyboard defaults are not gated by editable focus");
            assert!(app.form.is_none());
            assert_eq!(app.focus, None);
        }).unwrap().join().unwrap();
    }

    #[test]
    fn file_picker_native_click_consumes_only_the_current_activation_request() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = state(r#"
                let pending=[], replies=[];
                globalThis.VLINE={
                    mount(){pending.push('c\x1f1\x1fROOT','c\x1f2\x1finput','p\x1f2\x1ftype\x1ffile','i\x1f2\x1f1\x1f-');return ''},
                    take(){const value=pending.join('\x1e');pending=[];return value},
                    input(raw){if(JSON.parse(raw).type==='click')pending.push('p\x1f2\x1f__filePickerRequest\x1f{"request":1}');return '0'},
                    pickerResult(raw){replies.push(JSON.parse(raw));return ''},
                    pickerReplies(){return JSON.stringify(replies)},diag(){return '{"error":"","warn":""}'},unmount(){return ''}
                };
            "#);
            app.keyboard_click(2);
            assert!(app.app.tree().get(2).unwrap().prop("__filePickerRequest").is_none(),
                "a native activation must consume the picker request before returning, even when the worker is unavailable");
            let replies: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret("pickerReplies")).unwrap();
            assert_eq!(replies.len(), 1, "unavailable picker needs one explicit error, not a silent inert click");
            assert_eq!(replies[0]["status"], "error");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn file_drop_host_accepts_only_prevented_dragover_and_delivers_worker_results_to_the_same_target() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            use crabpad_runtime::input::file_drop::{FileWorker, FileEvent};
            let root = std::env::temp_dir().join(format!("native-host-drop-{}-{}", std::process::id(),
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
            std::fs::create_dir(&root).unwrap();
            let file = root.join("会议.txt");
            std::fs::write(&file, "Hi 会议").unwrap();
            let mut app = mouse_state();
            app.app.host().ctx.with(|ctx| ctx.eval::<(), _>(r#"
                const recordInput = VLINE.input;
                let reply = null;
                VLINE.input = json => { const value = JSON.parse(json); const result = recordInput(json); return value.type === 'dragover' ? '1' : result; };
                VLINE.fileResult = json => { reply = JSON.parse(json); return ''; };
                VLINE.fileReply = () => JSON.stringify(reply);
            "#).unwrap());
            let (send, receive) = std::sync::mpsc::channel();
            app.file_worker = Some(FileWorker::spawn(move |event| { send.send(event).unwrap(); }));
            app.file_hover(file.clone());
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            assert!(events.iter().any(|event| event["type"] == "dragenter" && event["id"] == 2), "file hover must reach the component");
            assert!(events.iter().any(|event| event["type"] == "dragover" && event["files"].as_array().unwrap().is_empty()), "hover cannot expose file handles");
            app.file_drop(file);
            app.flush_file_drop();
            let event = receive.recv_timeout(Duration::from_secs(5)).unwrap();
            let FileEvent::Admitted { generation, target, files } = event else { panic!("expected admission") };
            assert_eq!(target, 2);
            let files = files.unwrap();
            let handle = files[0].handle.clone();
            app.file_event(FileEvent::Admitted { generation, target, files: Ok(files) });
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            let drop = events.iter().find(|event| event["type"] == "drop").unwrap();
            assert_eq!(drop["id"], 2);
            assert_eq!(drop["files"][0]["name"], "会议.txt");
            assert!(drop["files"][0].get("path").is_none());
            assert!(!drop.to_string().contains(root.to_str().unwrap()));
            let request = serde_json::json!({ "request": 1, "handle": handle, "mode": "text" }).to_string();
            app.app.tree_mut().apply(&crabpad_runtime::vline::tree::Op::PatchProp { id: 1, key: "__fileRequest".into(), value: Some(request) });
            app.sync_file_requests();
            assert!(app.app.tree().get(1).unwrap().prop("__fileRequest").is_none());
            app.file_event(receive.recv_timeout(Duration::from_secs(5)).unwrap());
            let reply: serde_json::Value = serde_json::from_str(&app.app.call_str_ret_arg("fileReply", "")).unwrap();
            assert_eq!(reply["text"], "Hi 会议");
            assert_eq!(reply["ok"], true);
            app.file_worker.take();
            std::fs::remove_dir_all(root).unwrap();
        }).unwrap().join().unwrap();
    }

    #[test]
    fn user_select_programmatic_editable_focus_revokes_the_previous_static_range() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = keyboard_state();
            app.focus_node(None);
            let mut input = TextInput::new("Selectable".into());
            input.select(0, input.text().len());
            app.document_selection = Some(DocumentSelection { id: 3, input });
            app.publish_document_selection();
            app.focus_node(Some(2));
            assert!(app.document_selection.is_none(), "programmatic input focus cannot leave two simultaneous selection authorities");
            assert!(app.form.is_some());
            assert!(app.app.tree().get(3).unwrap().prop("__documentSelectionEnd").is_none());
        }).unwrap().join().unwrap();
    }

    #[test]
    fn development_file_reply_during_error_settles_once_after_same_runtime_recovers() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            use crabpad_runtime::input::file_drop::{FileEvent, FileReply, FileWorker};
            let root = Path::new(env!("CARGO_MANIFEST_DIR"));
            let path = root.join("README.md");
            let expected = std::fs::read_to_string(&path).unwrap();
            let mut app = mouse_state();
            app.app.host().ctx.with(|ctx| ctx.eval::<(), _>(r#"
                let ack=[], receipts=[], outcomes=[], yes, no;
                new Promise((resolve,reject)=>{yes=resolve;no=reject}).then(v=>outcomes.push(v),e=>outcomes.push(e));
                VLINE.fileAck=json=>{ack.push(...JSON.parse(json));return ''};
                VLINE.fileResult=json=>{const r=JSON.parse(json);receipts.push(r.request);r.ok?yes(r.text):no(r.error);return ''};
                VLINE.fileStatus=()=>JSON.stringify([ack,receipts,outcomes]);
                VLINE.devPatch=()=>'';
            "#).unwrap());
            let status = |app: &App| serde_json::from_str::<serde_json::Value>(&app.app.call_str_ret("fileStatus")).unwrap();
            let (send, receive) = std::sync::mpsc::channel();
            let (resume, pause) = std::sync::mpsc::channel();
            app.file_worker = Some(FileWorker::spawn(move |event| {
                let admitted = matches!(&event, FileEvent::Admitted { .. });
                send.send(event).unwrap();
                if admitted { pause.recv_timeout(Duration::from_secs(5)).unwrap(); }
            }));
            app.file_worker.as_ref().unwrap().admit(2, vec![path]).unwrap();
            let FileEvent::Admitted { generation, files: Ok(files), .. } = receive.recv_timeout(Duration::from_secs(5)).unwrap()
                else { panic!("expected local file admission") };
            let read = serde_json::json!({"request": 1, "handle": files[0].handle, "mode": "text"});
            app.app.tree_mut().apply(&crabpad_runtime::vline::tree::Op::PatchProp {
                id: 1, key: "__fileRequest".into(), value: Some(read.to_string()),
            });
            app.sync_file_requests();
            assert_eq!(status(&app), serde_json::json!([[1], [], []]), "admission is not a terminal response");
            app.dev_error = Some("template build failed".into());
            resume.send(()).unwrap(); // The worker can only read after the error page is active.
            app.file_event(FileEvent::Reply { generation: generation - 1, reply: FileReply {
                request: 1, mode: "text".into(), result: Ok("obsolete".into()),
            } });
            app.file_event(receive.recv_timeout(Duration::from_secs(5)).expect("accepted local read must finish"));
            assert_eq!(status(&app), serde_json::json!([[1], [], []]), "do not run the author continuation behind the error page");
            app.update(root.into(), package("B", 2)).unwrap();
            let settled = serde_json::json!([[1], [1], [expected]]);
            assert_eq!(status(&app), settled, "the original request must receive its own text exactly once");
            app.update(root.into(), package("C", 3)).unwrap();
            assert_eq!(status(&app), settled, "another template patch must not replay the result");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn file_drop_host_consumes_one_bounded_request_batch_without_losing_concurrent_reads() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = mouse_state();
            app.app.host().ctx.with(|ctx| ctx.eval::<(), _>(r#"
                let fileReplies=[];
                VLINE.fileResult=json=>{fileReplies.push(JSON.parse(json));return ''};
                VLINE.fileReplies=()=>JSON.stringify(fileReplies);
            "#).unwrap());
            let (send, receive) = std::sync::mpsc::channel();
            app.file_worker = Some(crabpad_runtime::input::file_drop::FileWorker::spawn(move |event| { send.send(event).unwrap(); }));
            let requests = serde_json::json!([
                {"request":1,"handle":"drop-1-1-1","mode":"text"},
                {"request":2,"handle":"drop-1-1-1","mode":"bytes"}
            ]);
            app.app.tree_mut().apply(&crabpad_runtime::vline::tree::Op::PatchProp { id: 1, key: "__fileRequest".into(), value: Some(requests.to_string()) });
            app.sync_file_requests();
            assert!(app.app.tree().get(1).unwrap().prop("__fileRequest").is_none());
            for _ in 0..2 {
                let event = receive.recv_timeout(Duration::from_secs(5)).expect("every request in a single take must receive its own worker reply");
                app.file_event(event);
            }
            let replies: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("fileReplies", "")).unwrap();
            assert_eq!(replies.iter().map(|reply| reply["request"].as_u64().unwrap()).collect::<Vec<_>>(), [1, 2]);
            assert!(replies.iter().all(|reply| reply["ok"] == false), "unadmitted handles reject individually, not a silent batch skip");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn file_drop_host_unaccepted_drag_does_not_queue_disk_work_or_publish_a_handle() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = mouse_state();
            let (send, receive) = std::sync::mpsc::channel();
            app.file_worker = Some(crabpad_runtime::input::file_drop::FileWorker::spawn(move |event| { send.send(event).unwrap(); }));
            app.file_hover(PathBuf::from("C:/not-admitted.txt"));
            app.file_drop(PathBuf::from("C:/not-admitted.txt"));
            app.flush_file_drop();
            assert!(receive.recv_timeout(Duration::from_millis(100)).is_err(), "no accepted dragover means no filesystem admission");
            assert!(app.pending_file_paths.is_empty());
            assert!(app.admitted_file_target.is_none());
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            assert!(!events.iter().any(|event| event["type"] == "drop"));
        }).unwrap().join().unwrap();
    }

    #[test]
    fn file_drop_position_polling_is_temporary_and_stops_after_cancel_or_occlusion() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = mouse_state();
            app.app.host().ctx.with(|ctx| ctx.eval::<(), _>("VLINE.timerWaitMs=()=>'-1'").unwrap());
            let now = Instant::now();
            assert_eq!(app.next_deadline(now), None, "an idle author page has no file polling deadline");
            app.file_hover(PathBuf::from("C:/hover-only.txt"));
            assert!(app.next_deadline(now).is_some_and(|at| at > now && at <= now + Duration::from_millis(17)),
                "winit's Windows file hover needs a bounded cursor sampling deadline");
            app.cancel_file_hover();
            assert_eq!(app.next_deadline(now), None, "cancel must return the message loop to Wait");
            app.file_hover(PathBuf::from("C:/hover-only.txt"));
            app.set_occluded(true, now);
            assert_eq!(app.next_deadline(now), None, "a hidden surface cannot keep polling file positions");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn file_drop_os_cancel_discards_every_path_of_the_unflushed_batch() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = mouse_state();
            app.app.host().ctx.with(|ctx| ctx.globals().set("preventType", "dragover").unwrap());
            app.file_hover(PathBuf::from("C:/hover-only.txt"));
            app.file_drop(PathBuf::from("C:/first.txt"));
            app.file_drop(PathBuf::from("C:/second.txt"));
            assert_eq!(app.pending_file_paths.len(), 2);
            app.cancel_file_hover();
            assert!(app.pending_file_paths.is_empty(), "OS cancellation must not admit an already queued partial batch");
            assert!(app.pending_file_target.is_none());
            assert!(!app.file_hover_active);
        }).unwrap().join().unwrap();
    }

    #[test]
    fn file_drop_count_overflow_has_a_component_error_and_never_admits_a_tail_batch() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = mouse_state();
            app.app.host().ctx.with(|ctx| ctx.globals().set("preventType", "dragover").unwrap());
            app.file_hover(PathBuf::from("C:/hover-only.txt"));
            for index in 0..34 { app.file_drop(PathBuf::from(format!("C:/file-{index}.txt"))); }
            assert!(app.pending_file_paths.is_empty(), "count overflow rejects the entire OS batch, not only its first 33 files");
            assert!(app.pending_file_target.is_none());
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            let error = events.iter().find(|event| event["type"] == "fileerror")
                .expect("the component needs the same count-limit failure as stderr");
            assert!(error["error"].as_str().unwrap().contains("count limit"));
            assert!(!events.iter().any(|event| event["type"] == "drop"));
        }).unwrap().join().unwrap();
    }

    #[test]
    fn file_drop_rejected_new_target_revokes_only_its_new_handles_not_an_earlier_drop() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            use crabpad_runtime::input::file_drop::{FileWorker, FileEvent, FileRequest};
            let mut app = mouse_state();
            app.app.host().ctx.with(|ctx| ctx.globals().set("preventType", "dragover").unwrap());
            let root = std::env::temp_dir().join(format!("drop-revoke-{}-{}", std::process::id(),
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
            std::fs::create_dir(&root).unwrap();
            let first = root.join("first.txt");
            let second = root.join("second.txt");
            std::fs::write(&first, b"keep earlier snapshot").unwrap();
            std::fs::write(&second, b"never publish this snapshot").unwrap();
            let (send, receive) = std::sync::mpsc::channel();
            app.file_worker = Some(FileWorker::spawn(move |event| { send.send(event).unwrap(); }));
            let mut handles = Vec::new();
            for (index, path) in [first, second].into_iter().enumerate() {
                app.file_hover(path.clone());
                app.file_drop(path);
                app.flush_file_drop();
                let event = receive.recv_timeout(Duration::from_secs(5)).unwrap();
                let FileEvent::Admitted { files: Ok(files), .. } = &event else { panic!("expected file snapshot admission") };
                handles.push(files[0].handle.clone());
                if index == 1 { app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("y\x1f2\x1fdisplay\x1fnone")); }
                app.file_event(event);
            }
            let worker = app.file_worker.as_ref().unwrap();
            worker.request(FileRequest { request: 7, handle: handles[0].clone(), mode: "text".into() }).unwrap();
            let FileEvent::Reply { reply, .. } = receive.recv_timeout(Duration::from_secs(5)).unwrap() else { panic!("expected retained snapshot reply") };
            assert_eq!(reply.json()["text"], "keep earlier snapshot", "a hidden new target cannot revoke a previously delivered file");
            worker.request(FileRequest { request: 8, handle: handles[1].clone(), mode: "text".into() }).unwrap();
            let FileEvent::Reply { reply, .. } = receive.recv_timeout(Duration::from_secs(5)).unwrap() else { panic!("expected rejected snapshot reply") };
            assert_eq!(reply.json()["ok"], false, "a rejected admission cannot leave an unpublished readable handle behind");
            app.file_worker.take();
            std::fs::remove_dir_all(root).unwrap();
        }).unwrap().join().unwrap();
    }

    #[test]
    fn file_drop_host_hidden_target_cannot_receive_a_previously_admitted_drop() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = mouse_state();
            app.file_worker = Some(crabpad_runtime::input::file_drop::FileWorker::spawn(|_| {}));
            let generation = app.file_worker.as_ref().unwrap().generation();
            app.admitted_file_target = Some((generation, 2, [10.0, 10.0]));
            app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("y\x1f2\x1fdisplay\x1fnone"));
            app.file_event(crabpad_runtime::input::file_drop::FileEvent::Admitted { generation, target: 2,
                files: Ok(vec![crabpad_runtime::input::file_drop::DroppedFile { handle: "drop-1-1-1".into(),
                    name: "notes.txt".into(), size: 0, last_modified: 0, mime: "text/plain".into() }]) });
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            assert!(!events.iter().any(|event| event["type"] == "drop"), "current CSS visibility must be checked after background admission");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn user_select_static_drag_inverse_maps_the_presented_scrolled_transformed_text_at_each_dpi() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            for dpi in [1.0, 1.5, 2.0] {
                let mut app = mouse_state();
                app.app.tree_mut().replay(&crabpad_runtime::vline::parse_ops(concat!(
                    "r\x1f2\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1e",
                    "y\x1f2\x1fdisplay\x1fblock\x1ey\x1f2\x1fwidth\x1f180px\x1ey\x1f2\x1fheight\x1f80px\x1e",
                    "y\x1f2\x1ffont-size\x1f20px\x1ey\x1f2\x1fline-height\x1f24px\x1e",
                    "y\x1f2\x1fwhite-space\x1fpre-wrap\x1ey\x1f2\x1fuser-select\x1ftext\x1e",
                    "y\x1f2\x1ftransform\x1frotate(12deg)\x1ey\x1f2\x1ftransform-origin\x1f0 0\x1es\x1f2\x1fA😀\n你e\u{301}Z"
                )));
                let mut tree = app.app.tree().clone();
                tree.resolve_native_styles_scaled(ThemeKind::Light, 300.0, 200.0, dpi);
                let mut layout = VLayout::build_with_font(&tree, 300.0*dpi, 200.0*dpi, Some(&mut app.font)).unwrap();
                for map in [&mut layout.rects, &mut layout.content_rects, &mut layout.text_rects] {
                    if let Some(rect) = map.get_mut(&2) { rect.y -= 10.0*dpi; }
                }
                let geometry = paint::static_text_geometry(&tree, &layout, 2, &mut app.font).unwrap();
                let start = geometry.point(6);
                let end = geometry.point(12);
                let start = layout.transform(2).point([start[0] + 0.1*dpi, start[1] + 6.0*dpi]);
                let end = layout.transform(2).point([end[0] + 0.1*dpi, end[1] + 6.0*dpi]);
                app.snapshot = Some((tree, layout));
                app.move_pointer(Some((start[0], start[1])));
                app.mouse_input(ElementState::Pressed, MouseButton::Left);
                app.move_pointer(Some((end[0], end[1])));
                app.mouse_input(ElementState::Released, MouseButton::Left);
                assert_eq!(app.document_selection.as_ref().unwrap().input.selected_text(), "你e\u{301}",
                    "static text selection uses the same inverse-affine and visual rows dpi={dpi}");
                assert!(app.form.is_none());
            }
        }).unwrap().join().unwrap();
    }

    #[test]
    #[ignore = "requires the sealed native-file-author fixture generated by packages/crabpad-sdk/tests/runtime/native-file-author.test.cjs"]
    fn file_drop_real_vue_lifecycle_reaches_gpu_and_releases_each_snapshot() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            use crabpad_runtime::input::file_drop::{FileWorker, FileEvent, FileRequest};
            let root = paths::scratch().join("native-file-author-fixture");
            let package = PackageSnapshot::load(&root).unwrap();
            let source = std::str::from_utf8(&package.files["lifecycle.cjs"]).unwrap();
            let mut app = state(source);
            package.load_fonts(&mut app.font).unwrap();
            app.app.tree_mut().styles = StyleSet::new("", "", std::str::from_utf8(&package.files["lifecycle.tbl"]).unwrap(), "");
            app.size = (360, 180);
            app.renderer = Some(Renderer::new_offscreen(360, 180));
            app.snapshot = Some(app.compose_frame(1.0).unwrap());
            let zone = app.app.tree().nodes.iter().enumerate().find_map(|(id, node)| node.as_ref()
                .filter(|node| node.prop("data-probe") == Some("files")).map(|_| id as u32)).unwrap();
            let rect = app.snapshot.as_ref().unwrap().1.rects[&zone];
            app.pointer = (rect.x + 8.0, rect.y + 8.0);
            let (send, receive) = std::sync::mpsc::channel();
            app.file_worker = Some(FileWorker::spawn(move |event| { send.send(event).unwrap(); }));
            let paths = [root.join("fixtures/drop.txt"), root.join("fixtures/second.txt")];
            app.file_hover(paths[0].clone());
            assert!(app.file_hover_accepted, "real Vue dragover.prevent authorizes the worker");
            for path in &paths { app.file_drop(path.clone()); }
            app.flush_file_drop();
            let event = receive.recv_timeout(Duration::from_secs(5)).unwrap();
            let FileEvent::Admitted { files: Ok(files), .. } = &event else { panic!("expected atomic file admission") };
            assert_eq!(files.len(), 2);
            let handles: Vec<_> = files.iter().map(|file| file.handle.clone()).collect();
            for path in &paths { std::fs::write(path, b"changed after worker admission").unwrap(); }
            app.file_event(event);
            let mut replies = 0;
            loop {
                let probe: serde_json::Value = serde_json::from_str(&app.app.call_str_ret_arg("fileProbe", "")).unwrap();
                if probe["phase"] == "complete" { break; }
                assert!(replies < 12, "file lifecycle did not settle: {probe}");
                let event = receive.recv_timeout(Duration::from_secs(5)).expect("every admitted read or release needs a host reply");
                assert!(matches!(event, FileEvent::Reply { .. }));
                replies += 1;
                app.file_event(event);
                app.snapshot = Some(app.compose_frame(1.0).unwrap());
            }
            assert_eq!(replies, 6, "four concurrent reads and two releases execute once, including across geometry drains");
            let probe: serde_json::Value = serde_json::from_str(&app.app.call_str_ret_arg("fileProbe", "")).unwrap();
            assert_eq!(probe["copied"], serde_json::json!(["Hi 会议", "second snapshot"]));
            assert_eq!(probe["bytes"], serde_json::json!(["Hi 会议".as_bytes(), b"second snapshot"]));
            assert_eq!(probe["names"], serde_json::json!(["drop.txt", "second.txt"]));
            for key in ["released", "protectedMode", "immutable"] { assert_eq!(probe[key], true, "{key}: {probe}"); }
            assert_eq!(probe["error"], "");
            for (index, handle) in handles.into_iter().enumerate() {
                app.file_worker.as_ref().unwrap().request(FileRequest { request: 100 + index as u64, handle, mode: "text".into() }).unwrap();
                let FileEvent::Reply { reply, .. } = receive.recv_timeout(Duration::from_secs(5)).unwrap() else { panic!("expected revoked file reply") };
                assert_eq!(reply.json()["ok"], false, "release is enforced in Rust, not only by the JS facade");
            }
            for dpi in [1.0, 1.5, 2.0] {
                app.renderer.as_mut().unwrap().resize((360.0 * dpi) as u32, (180.0 * dpi) as u32);
                let (tree, layout) = app.compose_frame(dpi).unwrap();
                let painted = paint::paint(&tree, &layout, &mut app.font);
                assert!(painted.texts.iter().any(|text| text.text.contains("Hi 会议")), "the asynchronous Vue result reaches paint dpi={dpi}");
                let renderer = app.renderer.as_mut().unwrap();
                renderer.ensure_offscreen();
                renderer.draw(renderer.offscreen_view());
                renderer.poll_wait();
                let (w, h, pixels) = renderer.read_offscreen();
                let rect = layout.rects[&zone];
                let mut panel = 0;
                let mut border = 0;
                let mut glyphs = 0;
                for (index, pixel) in pixels.chunks_exact(4).enumerate() {
                    if !rect.contains((index % w as usize) as f32, (index / w as usize) as f32) || pixel[3] <= 240 { continue; }
                    if pixel[0].abs_diff(230) <= 2 && pixel[1].abs_diff(244) <= 2 && pixel[2].abs_diff(255) <= 2 { panel += 1; }
                    if pixel[0].abs_diff(36) <= 2 && pixel[1].abs_diff(102) <= 2 && pixel[2].abs_diff(181) <= 2 { border += 1; }
                    if pixel[0] < 70 && pixel[1] < 100 && pixel[2] < 120
                        && pixel[2].saturating_sub(pixel[0]) >= 20 && pixel[1].saturating_sub(pixel[0]) >= 8 { glyphs += 1; }
                }
                let output = root.join(format!("lifecycle-{dpi}-final.png"));
                let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(output).unwrap();
                let mut encoder = png::Encoder::new(&mut file, w, h);
                encoder.set_color(png::ColorType::Rgba); encoder.set_depth(png::BitDepth::Eight);
                encoder.write_header().unwrap().write_image_data(&pixels).unwrap();
                assert!(panel > (12_000.0 * dpi * dpi) as usize,
                    "author panel must reach GPU dpi={dpi} panel={panel} expected>{} frame={w}x{h}; dark clear pixels are not text evidence", (12_000.0 * dpi * dpi) as usize);
                assert!(border > (400.0 * dpi * dpi) as usize,
                    "author border must reach GPU dpi={dpi} border={border} expected>{} frame={w}x{h}", (400.0 * dpi * dpi) as usize);
                assert!(glyphs > (40.0 * dpi * dpi) as usize,
                    "author text must reach GPU dpi={dpi} glyphs={glyphs} expected>{} frame={w}x{h}; neutral clear pixels are not glyphs", (40.0 * dpi * dpi) as usize);
                println!("file-drop-author: PASS dpi={dpi} replies={replies} glyphs={glyphs} panel={panel} border={border} frame={w}x{h}");
            }
            assert_eq!(serde_json::from_str::<serde_json::Value>(&app.app.diag()).unwrap()["error"], "");
            app.app.unmount();
            app.file_worker.take();
            println!("file-drop-author: PASS QuickJS/Vue/host-batch/snapshot/release/GPU/unmount");
        }).unwrap().join().unwrap();
    }

    #[test]
    #[ignore = "requires the sealed picker author fixture generated by packages/crabpad-sdk/tests/runtime/native-file-author.test.cjs"]
    fn file_picker_real_vue_author_reads_snapshots_and_returns_to_idle() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            use crabpad_runtime::input::{file_picker::PickerWorker, file_drop::{FileWorker, FileEvent}};
            let root = paths::scratch().join("native-file-picker-author-fixture");
            let package = PackageSnapshot::load(&root).unwrap();
            let source = std::str::from_utf8(&package.files["picker.cjs"]).unwrap();
            let mut app = state(source);
            package.load_fonts(&mut app.font).unwrap();
            app.app.tree_mut().styles = StyleSet::new("", "", std::str::from_utf8(&package.files["picker.tbl"]).unwrap(), "");
            app.size = (360, 180);
            app.renderer = Some(Renderer::new_offscreen(360, 180));
            app.snapshot = Some(app.compose_frame(1.0).unwrap());
            let open = app.app.tree().nodes.iter().enumerate().find_map(|(id, node)| node.as_ref()
                .filter(|node| node.prop("data-probe") == Some("picker-open")).map(|_| id as u32)).unwrap();
            let input = app.app.tree().nodes.iter().enumerate().find_map(|(id, node)| node.as_ref()
                .filter(|node| node.prop("data-probe") == Some("picker-input")).map(|_| id as u32)).unwrap();
            assert!(!app.snapshot.as_ref().unwrap().1.rects.contains_key(&input), "hidden file input must not consume a layout box");
            let paths = vec![root.join("fixtures/picked.txt"), root.join("fixtures/picked-second.md")];
            let selected = paths.clone();
            let (picker_send, picker_receive) = std::sync::mpsc::channel();
            let mut choices = 0;
            app.picker_worker = Some(PickerWorker::spawn(move |options| {
                assert_eq!(options.patterns, ["*.txt", "*.md"]);
                assert!(options.multiple);
                choices += 1;
                Ok((choices == 1).then(|| selected.clone()))
            }, move |event| { picker_send.send(event).unwrap(); }));
            let (send, receive) = std::sync::mpsc::channel();
            app.file_worker = Some(FileWorker::spawn(move |event| { send.send(event).unwrap(); }));
            let rect = app.snapshot.as_ref().unwrap().1.visual_rect(open).unwrap();
            app.move_pointer(Some((rect.x + rect.w / 2.0, rect.y + rect.h / 2.0)));
            app.mouse_input(ElementState::Pressed, MouseButton::Left);
            app.mouse_input(ElementState::Released, MouseButton::Left);
            assert!(app.pending_picker.is_some(), "ordinary Vue input.click() must reach the native worker in the click event");
            app.picker_event(picker_receive.recv_timeout(Duration::from_secs(5)).unwrap());
            let event = receive.recv_timeout(Duration::from_secs(5)).unwrap();
            let FileEvent::Admitted { files: Ok(files), .. } = &event else { panic!("expected picked snapshot admission") };
            assert_eq!(files.len(), 2);
            for path in &paths { std::fs::write(path, b"changed after picker snapshot").unwrap(); }
            app.file_event(event);
            let mut replies = 0;
            loop {
                let value: serde_json::Value = serde_json::from_str(&app.app.call_str_ret("pickerProbe")).unwrap();
                if value["phase"] == "complete" { break; }
                assert!(replies < 8, "picker asynchronous author did not settle: {value}");
                app.file_event(receive.recv_timeout(Duration::from_secs(5)).unwrap());
                app.snapshot = Some(app.compose_frame(1.0).unwrap());
                replies += 1;
            }
            assert_eq!(replies, 6, "four reads and two acknowledged releases");
            let value: serde_json::Value = serde_json::from_str(&app.app.call_str_ret("pickerProbe")).unwrap();
            assert_eq!(value["copies"], serde_json::json!(["Picked 会议", "picked second snapshot"]));
            assert_eq!(value["names"], serde_json::json!(["picked.txt", "picked-second.md"]));
            assert_eq!(value["releases"], 2);
            assert_eq!(value["events"], serde_json::json!(["input", "change"]));
            assert_eq!(value["paths"], false);
            assert!(app.form.is_none(), "picking does not create a text editor for input[type=file]");
            for dpi in [1.0, 1.5, 2.0] {
                app.renderer.as_mut().unwrap().resize((360.0 * dpi) as u32, (180.0 * dpi) as u32);
                let (tree, layout) = app.compose_frame(dpi).unwrap();
                assert!(paint::paint(&tree, &layout, &mut app.font).texts.iter().any(|row| row.text.contains("Picked 会议")), "picker result reaches native text dpi={dpi}");
                let renderer = app.renderer.as_mut().unwrap();
                renderer.ensure_offscreen(); renderer.draw(renderer.offscreen_view()); renderer.poll_wait();
                let (w, h, pixels) = renderer.read_offscreen();
                let mut encoder = png::Encoder::new(std::fs::OpenOptions::new().write(true).create_new(true)
                    .open(root.join(format!("picker-{dpi}-final.png"))).unwrap(), w, h);
                encoder.set_color(png::ColorType::Rgba); encoder.set_depth(png::BitDepth::Eight);
                encoder.write_header().unwrap().write_image_data(&pixels).unwrap();
                let ink = pixels.chunks_exact(4).filter(|pixel| pixel[0] < 40 && pixel[1] > 24 && pixel[1] < 55 && pixel[2] > 40 && pixel[2] < 80).count();
                assert!(ink > (20.0 * dpi * dpi) as usize, "picked text must actually reach GPU dpi={dpi} ink={ink} frame={w}x{h}");
            }
            let previous_value = value["value"].clone();
            app.keyboard_click(open);
            app.picker_event(picker_receive.recv_timeout(Duration::from_secs(5)).unwrap());
            let value: serde_json::Value = serde_json::from_str(&app.app.call_str_ret("pickerProbe")).unwrap();
            assert_eq!(value["value"], previous_value, "cancel retains the previous selected metadata");
            assert_eq!(value["events"], serde_json::json!(["input", "change", "cancel"]));
            assert!(app.pending_picker.is_none());
            assert_eq!(app.next_deadline(Instant::now()), None, "completed picker/read work leaves no polling deadline");
            assert_eq!(app.app.diag(), r#"{"error":"","warn":""}"#);
            app.app.unmount(); app.file_worker.take(); app.picker_worker.take();
            println!("file-picker-author: PASS QuickJS/Vue/native-click/worker/snapshot/release/GPU/cancel/idle/unmount");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn file_drop_backpressure_returns_each_queue_failure_and_never_silently_skips_a_request() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = mouse_state();
            app.app.host().ctx.with(|ctx| ctx.eval::<(), _>(r#"
                let fileReplies=[],fileAccepted=[];
                VLINE.fileAck=json=>{fileAccepted.push(...JSON.parse(json));return ''};
                VLINE.fileResult=json=>{fileReplies.push(JSON.parse(json));return ''};
                VLINE.fileReplies=()=>JSON.stringify(fileReplies);
                VLINE.fileAccepted=()=>JSON.stringify(fileAccepted);
            "#).unwrap());
            let (send, receive) = std::sync::mpsc::channel();
            app.file_worker = Some(crabpad_runtime::input::file_drop::FileWorker::spawn(move |event| { send.send(event).unwrap(); }));
            let requests: Vec<_> = (1..=64).map(|request| serde_json::json!({ "request": request, "handle": "drop-1-1-1", "mode": "text" })).collect();
            app.app.tree_mut().apply(&crabpad_runtime::vline::tree::Op::PatchProp { id: 1, key: "__fileRequest".into(), value: Some(serde_json::json!(requests).to_string()) });
            app.sync_file_requests();
            loop {
                let replies: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("fileReplies", "")).unwrap();
                if replies.len() == 64 { break; }
                app.file_event(receive.recv_timeout(Duration::from_secs(5)).expect("queued or refused requests each complete explicitly"));
            }
            let replies: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("fileReplies", "")).unwrap();
            let mut ids: Vec<_> = replies.iter().map(|reply| reply["request"].as_u64().unwrap()).collect();
            ids.sort_unstable();
            assert_eq!(ids, (1..=64).collect::<Vec<_>>());
            assert!(replies.iter().all(|reply| reply["ok"] == false && reply["error"].as_str().is_some_and(|error| !error.is_empty())));
            let accepted: Vec<u64> = serde_json::from_str(&app.app.call_str_ret_arg("fileAccepted", "")).unwrap();
            assert_eq!(accepted, (1..=64).collect::<Vec<_>>());
        }).unwrap().join().unwrap();
    }

    #[test]
    fn file_drop_retirement_cancels_only_the_new_drag_and_never_reuses_old_hover_or_pointer_capture() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = mouse_state();
            app.app.host().ctx.with(|ctx| ctx.globals().set("preventType", "dragover").unwrap());
            app.file_hover(PathBuf::from("C:/hover-only.txt"));
            app.app.tree_mut().apply(&crabpad_runtime::vline::tree::Op::PatchProp { id: 2, key: "inert".into(), value: Some("".into()) });
            app.refresh_file_hover();
            assert!(!app.file_hover_accepted);
            assert!(app.file_hover_target.is_none());
            app.cancel_file_hover();
            app.app.tree_mut().apply(&crabpad_runtime::vline::tree::Op::PatchProp { id: 2, key: "inert".into(), value: None });
            app.file_hover(PathBuf::from("C:/hover-only.txt"));
            let mut tree = app.app.tree().clone();
            let layout = VLayout::build_with_font(&tree, 300.0, 120.0, Some(&mut app.font)).unwrap();
            assert!(app.file_hover_accepted);
            app.pointer_tracker.press(Some(2), 0, 1);
            app.pointer_tracker.capture(&tree, 2);
            app.pointer = (290.0, 110.0);
            app.snapshot = Some((std::mem::take(&mut tree), layout));
            app.refresh_file_hover();
            assert!(app.file_hover_target != Some(2), "a file drag must hit the displayed target, not an unrelated pointer-capture owner");
            app.cancel_file_hover();
            assert!(app.pending_file_paths.is_empty());
        }).unwrap().join().unwrap();
    }

    #[test]
    fn file_drop_busy_admission_reports_and_retires_a_second_os_drag() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = mouse_state();
            app.app.host().ctx.with(|ctx| ctx.globals().set("preventType", "dragover").unwrap());
            app.file_hover(PathBuf::from("C:/second.txt"));
            app.admitted_file_target = Some((1, 2, [10.0, 10.0]));
            app.file_drop(PathBuf::from("C:/second.txt"));
            assert!(!app.file_hover_active, "a refused second OS drop must not leave permanent hover polling");
            assert!(app.pending_file_paths.is_empty());
            assert_eq!(app.admitted_file_target, Some((1, 2, [10.0, 10.0])), "the first admission retains its identity");
            let events: Vec<serde_json::Value> = serde_json::from_str(&app.app.call_str_ret_arg("events", "")).unwrap();
            assert!(events.iter().any(|event| event["type"] == "fileerror" && event["error"].as_str().is_some_and(|error| error.contains("in progress"))),
                "a refused drop needs readable component attribution");
        }).unwrap().join().unwrap();
    }

    #[test]
    fn file_drop_remount_retires_queued_admission_and_cannot_deliver_into_the_next_runtime() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            use crabpad_runtime::input::file_drop::{FileWorker, FileEvent, FileReply, DroppedFile};
            let mut app = mouse_state();
            app.file_worker = Some(FileWorker::spawn(|_| {}));
            let generation = app.file_worker.as_ref().unwrap().generation();
            app.admitted_file_target = Some((generation, 2, [10.0, 10.0]));
            let old_reply = || FileEvent::Reply { generation, reply: FileReply {
                request: 1, mode: "text".into(), result: Ok("old content".into()),
            } };
            app.dev_error = Some("build failed".into());
            app.file_event(old_reply());
            let mut next = package("B", 2);
            next.bundle = "let events=[];globalThis.VLINE={mount(){return ''},take(){return ''},input(json){events.push(JSON.parse(json));return '0'},fileResult(json){events.push(JSON.parse(json));return ''},events(){return JSON.stringify(events)},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}".into();
            let mut identity: serde_json::Value = serde_json::from_slice(&next.files["dev.json"]).unwrap();
            identity["scriptHash"] = serde_json::Value::String("b".repeat(64));
            next.files.insert("dev.json".into(), identity.to_string().into_bytes());
            let scratch = paths::scratch();
            app.update(scratch.join("new-generation"), next).unwrap();
            assert_ne!(app.file_worker.as_ref().unwrap().generation(), generation);
            app.file_event(old_reply());
            app.file_event(FileEvent::Admitted { generation, target: 2, files: Ok(vec![DroppedFile {
                handle: "drop-1-1-1".into(), name: "old.txt".into(), size: 0, last_modified: 0, mime: "text/plain".into(),
            }]) });
            assert_eq!(app.app.call_str_ret_arg("events", ""), "[]", "old file callbacks cannot enter a remounted author component");
            assert!(app.admitted_file_target.is_none());
        }).unwrap().join().unwrap();
    }
}

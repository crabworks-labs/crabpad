//! CrabPad 窗口会话与宿主接线。业务实现来自独立 crate，界面状态只在这里持有一份。
//! 几何、绘制与命中消费同一份解析树；桥回包先确认设置，再发起后台迁移。

mod background;
mod bridge;
mod chrome;
mod compose;
mod diagnostics;
mod documents;
mod events;
mod input;
mod meeting_host;
mod resources;
mod scheduler;
mod settings;
mod shotreg;
mod workspace;

#[cfg(test)]
mod tests;

use std::cell::OnceCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use cosmic_text::{FontSystem, SwashCache, Weight};
use serde_json::json;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
#[cfg(target_os = "windows")]
use winit::platform::windows::{CornerPreference, EventLoopBuilderExtWindows, WindowExtWindows};
use winit::window::{Window, WindowId};

use crate::appio;
use crate::appstore::AppStore;
use crate::edit::doc::{EditorKernelDoc, Pos};
use crate::edit::nav::{self, Nav};
use crate::render::{ImageSpec, LineSpec, QuadInstance, Renderer, Scene, SceneDraw, Theme};
use crate::surface::{EditorSurface, Viewport, LARGE_WINDOW};
use crate::vline::layout::{ScrollRange, VLayout};
use crate::vline::tree::Tree;
use crate::vline::paint::{paint as vpaint, ImageDraw, Painted, PaintOp};
use crate::vline::sheet::{chrome_background, ThemeKind};
use crate::vline::VlineApp;

use background::*;
use chrome::*;
use compose::*;
use diagnostics::*;
use documents::*;
use input::*;
use meeting_host::*;
use resources::*;
use scheduler::*;
use settings::*;
use shotreg::ShotState;
#[cfg(test)]
use shotreg::{shot_form_caret, shadow_ramp_stats};

pub use background::{BgEvent, post_to_ui, set_bg_proxy, spawn_bg};
pub use resources::bundle_candidates;

/// 一个文档标签持有完整编辑会话；大文件标签只持有当前窗口，禁止整文件保存。
struct DocTab {
    id: u64,
    surface: EditorSurface,
    path: Option<PathBuf>,
    encoding: String,
    bom: bool,
    dirty: bool,
    scroll_y: f32,
    large_total_lines: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ChromeMode {
    Placeholder,
    RealTriple,
    AppFull,
}

enum BridgeOutcome {
    Reply(String),
    Replies(Vec<String>),
    Silent,
    Deferred,
}

enum Overlay {
    Menu { app: VlineApp },
    Picker { app: VlineApp, select_id: u32 },
    Dialog { app: VlineApp, tag: String },
}

impl Overlay {
    fn app(&self) -> &VlineApp {
        match self {
            Overlay::Menu { app } => app,
            Overlay::Picker { app, .. } => app,
            Overlay::Dialog { app, .. } => app,
        }
    }
}

pub struct AppShell {
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    font: Option<FontSystem>,
    swash: Option<SwashCache>,
    chrome: Option<VlineApp>,
    chrome_layout: Option<VLayout>,
    // CSS 状态只在解析副本上；不能拿 live 树命中浮层。
    chrome_hit_tree: Option<Tree>,
    chrome_cache: Option<ChromeFrameCache>,
    overlay: Option<Overlay>,
    tabs: Vec<DocTab>,
    active: usize,
    active_model_handle: Option<u32>,
    next_tab_id: u64,
    pending: Option<PendingAction>,
    force_exit: bool,
    preedit: String,
    preedit_cursor: Option<usize>,
    scale: Scale,
    dragging_selection: bool,
    log_selection: Option<LogSelection>,
    dragging_thumb: bool,
    range_drag: Option<RangeDrag>,
    thumb_geom: Option<crate::view::ScrollGeom>,
    modifiers: ModifiersState,
    mouse: [f32; 2],
    mouse_inside: bool,
    hover: Option<u32>,
    hover_chain: Vec<u32>,
    active_target: Option<u32>,
    os_cursor: Option<winit::window::CursorIcon>,
    diag_stacking: bool,
    hover_overlay: Option<u32>,
    focus: Option<u32>,
    form: Option<FormState>,
    overlay_layout: Option<VLayout>,
    overlay_hit_tree: Option<Tree>,
    chrome_scroll: HashMap<u32, f32>,
    chrome_scroll_x: HashMap<u32, f32>,
    chrome_scroll_ranges: HashMap<u32, ScrollRange>,
    overlay_scroll: HashMap<u32, f32>,
    overlay_scroll_x: HashMap<u32, f32>,
    overlay_scroll_ranges: HashMap<u32, ScrollRange>,
    sched: FrameScheduler,
    editor_focus: bool,
    window_focused: bool,
    window_title: String,
    window_always_on_top: bool,
    window_visible: bool,
    last_window_state_json: Option<String>,
    sdk_identity: crabpad_runtime::host_api::AppIdentity,
    sdk_capabilities: crabpad_runtime::capabilities::CapabilityPolicy,
    sdk_commands: crabpad_runtime::capabilities::CommandRegistry,
    sdk_kv_store: crabpad_runtime::host_api::KvStore,
    blink_active_sent: bool,
    blink_anchor: Arc<std::sync::atomic::AtomicU64>,
    blink_due: Arc<std::sync::atomic::AtomicBool>,
    blink_tx: Option<std::sync::mpsc::Sender<bool>>,
    timer_due: Arc<std::sync::atomic::AtomicBool>,
    timer_tx: Option<std::sync::mpsc::Sender<u64>>,
    img_due: Arc<std::sync::atomic::AtomicBool>,
    img_loader: Option<crate::render::ImageLoader>,
    animation_visible: bool,
    animation_visibility: crate::render::image::AnimationVisibility,
    blink_force: bool,
    shot: Option<ShotState>,
    chrome_mode: ChromeMode,
    pending_session: Option<String>,
    store: AppStore,
    plugins: OnceCell<Rc<crate::plugins::PluginRegistry>>,
    workspace_root: Option<String>,
    log_book: Arc<std::sync::Mutex<crabpad_workspace::logs::LogBook>>,
    log_task: Option<(u64, Arc<std::sync::atomic::AtomicBool>)>,
    meeting_mode: bool,
    meeting: Option<crate::meeting::MeetingSession>,
    meeting_dir: Option<PathBuf>,
    meeting_seq: u64,
    recording: Option<crate::meeting::asr::capture::Recorder>,
    capture_generation: u64,
    playback: Option<crate::meeting::asr::playback::Player>,
    playback_generation: u64,
    meeting_clock_last: i64,
    meeting_clock_ticks: u64,
    // pump_bridge 投递设置回包后才 flush；忙位或活跃会议挡下时仍保留目标。
    pending_auto_migrate: Option<PathBuf>,
    diag_frame: bool,
    frames: u32,
    boot_hidden: bool,
    boot_veil: bool,
    boot_reveal_started: bool,
    boot_fade_done: Arc<std::sync::atomic::AtomicBool>,
}

enum PendingAction {
    CloseTab(u64),
    Exit,
}

impl AppShell {
    pub fn new(shot_dir: Option<String>) -> Box<Self> {
        let store = match &shot_dir {
            Some(dir) => {
                let root = PathBuf::from(dir).join("data-root");
                let _ = std::fs::remove_dir_all(&root);
                AppStore::at(Some(root))
            }
            None => {
                if cfg!(test) { AppStore::in_memory() } else { AppStore::load() }
            }
        };
        let sdk_identity = crabpad_runtime::host_api::AppIdentity {
            identifier: "com.crabpad.editor".into(),
            name: "CrabPad".into(),
            version: env!("CARGO_PKG_VERSION").into(),
        };
        let sdk_store_dir = store
            .root()
            .map(|p| p.join("sdk"))
            .unwrap_or_else(|| crate::paths::target_dir().join("tmp/crabpad-sdk-store"));
        Box::new(Self {
            window: None,
            renderer: None,
            font: None,
            swash: None,
            chrome: None,
            chrome_layout: None,
            chrome_hit_tree: None,
            chrome_cache: None,
            overlay: None,
            tabs: Vec::new(),
            active: 0,
            active_model_handle: None,
            next_tab_id: 1,
            pending: None,
            force_exit: false,
            preedit: String::new(),
            preedit_cursor: None,
            scale: Scale::dpi_only(1.0),
            dragging_selection: false,
            log_selection: None,
            dragging_thumb: false,
            range_drag: None,
            thumb_geom: None,
            modifiers: ModifiersState::empty(),
            mouse: [0.0; 2],
            mouse_inside: false,
            hover: None,
            hover_overlay: None,
            hover_chain: Vec::new(),
            active_target: None,
            os_cursor: None,
            diag_stacking: std::env::var("CRABPAD_DIAG_STACKING").map(|v| v == "1").unwrap_or(false),
            focus: None,
            form: None,
            overlay_layout: None,
            overlay_hit_tree: None,
            chrome_scroll: HashMap::new(),
            chrome_scroll_x: HashMap::new(),
            chrome_scroll_ranges: HashMap::new(),
            overlay_scroll: HashMap::new(),
            overlay_scroll_x: HashMap::new(),
            overlay_scroll_ranges: HashMap::new(),
            sched: FrameScheduler::default(),
            editor_focus: false,
            window_focused: true,
            window_title: "CrabPad".into(),
            window_always_on_top: false,
            window_visible: true,
            last_window_state_json: None,
            sdk_identity,
            sdk_capabilities: crabpad_runtime::capabilities::CapabilityPolicy::allow_all(),
            sdk_commands: crabpad_runtime::capabilities::CommandRegistry::new(),
            sdk_kv_store: crabpad_runtime::host_api::KvStore::new(sdk_store_dir),
            blink_active_sent: false,
            blink_anchor: Arc::new(std::sync::atomic::AtomicU64::new(blink_now_ms())),
            blink_due: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            blink_tx: None,
            timer_due: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            timer_tx: None,
            img_due: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            img_loader: None,
            animation_visible: true,
            animation_visibility: Default::default(),
            blink_force: std::env::var("CRABPAD_DIAG_BLINK").is_ok(),
            store,
            shot: shot_dir.map(|dir| ShotState {
                dir,
                step: 0,
                failures: Vec::new(),
                pick_expect: None,
                font_before: None,
            }),
            plugins: OnceCell::new(),
            chrome_mode: ChromeMode::Placeholder,
            pending_session: None,
            workspace_root: None,
            log_book: Arc::new(std::sync::Mutex::new(Default::default())),
            log_task: None,
            meeting_mode: false,
            meeting: None,
            meeting_dir: None,
            meeting_seq: 0,
            recording: None,
            capture_generation: 0,
            playback: None,
            playback_generation: 0,
            meeting_clock_last: 0,
            meeting_clock_ticks: 0,
            pending_auto_migrate: None,
            diag_frame: false,
            frames: 0,
            boot_hidden: false,
            boot_veil: false,
            boot_reveal_started: false,
            boot_fade_done: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        })
    }

    pub fn with_real_chrome(mut self: Box<Self>) -> Box<Self> {
        self.chrome_mode = ChromeMode::RealTriple;
        self
    }

    pub fn with_app_full(mut self: Box<Self>) -> Box<Self> {
        self.chrome_mode = ChromeMode::AppFull;
        self
    }

    pub fn with_store(mut self: Box<Self>, store: AppStore) -> Box<Self> {
        self.store = store;
        self.plugins = OnceCell::new();
        self
    }

    fn plugins_rc(&self) -> &Rc<crate::plugins::PluginRegistry> {
        self.plugins.get_or_init(|| {
            Rc::new(crate::plugins::PluginRegistry::load_at(
                plugin_system_root_at(crate::appstore::exe_dir().as_deref()),
                self.store.root().map(|r| r.join("plugins")),
                |id| self.store.plugin_enabled(id),
            ))
        })
    }

    fn plugins(&self) -> &crate::plugins::PluginRegistry { self.plugins_rc() }

    pub fn with_frame_diag(mut self: Box<Self>) -> Box<Self> {
        self.diag_frame = true;
        self
    }
}

static STARTUP_FILE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
static STARTUP_OPENED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_startup_file(path: String) {
    if let Ok(mut g) = STARTUP_FILE.lock() { *g = Some(path); }
}

fn take_startup_file() -> Option<String> { STARTUP_FILE.lock().ok().and_then(|mut g| g.take()) }

pub fn run_app(shot_dir: Option<String>, diag_frame: bool) {
    let mut app = AppShell::new(shot_dir);
    if diag_frame { app = app.with_frame_diag(); }
    let event_loop = EventLoop::<BgEvent>::with_user_event().with_any_thread(true).build().expect("event loop");
    set_bg_proxy(event_loop.create_proxy());
    let _ = crate::meeting::asr::init(Arc::new(|msg: String| post_to_ui(msg)));
    event_loop.run_app(&mut app).expect("run app");
}

pub fn run_app_real_chrome(shot_dir: Option<String>, diag_frame: bool) {
    let mut app = AppShell::new(shot_dir).with_real_chrome();
    if diag_frame { app = app.with_frame_diag(); }
    let event_loop = EventLoop::<BgEvent>::with_user_event().with_any_thread(true).build().expect("event loop");
    set_bg_proxy(event_loop.create_proxy());
    let _ = crate::meeting::asr::init(Arc::new(|msg: String| post_to_ui(msg)));
    event_loop.run_app(&mut app).expect("run app");
}

pub fn run_app_full(shot_dir: Option<String>, diag_frame: bool) {
    let mut app = AppShell::new(shot_dir).with_app_full();
    if diag_frame { app = app.with_frame_diag(); }
    let event_loop = EventLoop::<BgEvent>::with_user_event().with_any_thread(true).build().expect("event loop");
    set_bg_proxy(event_loop.create_proxy());
    let _ = crate::meeting::asr::init(Arc::new(|msg: String| post_to_ui(msg)));
    event_loop.run_app(&mut app).expect("run app");
}

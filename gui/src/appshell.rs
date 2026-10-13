//! App 骨架批次（E5）：新架构 CrabPad app——winit 窗口 + QuickJS×Vue chrome
//!（菜单栏/标签栏/状态栏，app-bundle）+ EditorSurface 编辑表面（多标签会话）+
//! Rust 宿主服务（appio：文件对话框/编码读写/剪贴板）。零 WebView2。
//!
//! 架构对应（AGENTS.md 约定 10「前端只展示，业务在宿主」的 V 线形态）：
//! - chrome = 展示 + 交互编排（QuickJS×Vue；事件经 act 队列回流，菜单开合等
//!   纯 UI 态归 JS）
//! - 业务 = 全在 Rust（DocTab 会话/文件 IO/编码/剪贴板），经 setProps 推送状态
//! - overlay 层（菜单下拉/对话框）= 独立 VlineApp（独立 QuickJS runtime），
//!   沿用 --shot-ui 场景隔离模式；绘制顺序 = 编辑器 → chrome → overlay
//!
//! 几何权威：chrome 树 tabbar/statusbar 标签节点的 layout rect 推导编辑器视口
//!（单一来源——chrome 改高度无需改 Rust 常量）。

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use cosmic_text::{FontSystem, SwashCache, Weight};
use serde_json::json;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
#[cfg(target_os = "windows")]
use winit::platform::windows::EventLoopBuilderExtWindows;
use winit::window::{Window, WindowId};

use crate::appio;
use crate::edit::doc::Pos;
use crate::edit::nav::{self, Nav};
use crate::render::{LineSpec, QuadInstance, Renderer, Scene, SceneDraw, Theme};
use crate::surface::{EditorSurface, Viewport, LARGE_WINDOW};
use crate::vline::layout::VLayout;
use crate::vline::tree::Tree;
use crate::vline::paint::{paint as vpaint, Painted, PaintOp};
use crate::vline::sheet::ThemeKind;
use crate::vline::VlineApp;

/// 编辑器度量（物理像素；M5 管线参数化——app 用正文字号而非 demo 大字）
#[derive(Clone, Copy)]
struct Scale(f32);
impl Scale {
    fn font_size(&self) -> f32 {
        15.0 * self.0
    }
    fn line_h(&self) -> f32 {
        25.0 * self.0
    }
    fn pad(&self) -> f32 {
        8.0 * self.0
    }
}

/// 编辑器设置缺省（宿主权威；字段名镜像老架构 EditorSettings 主子集，
/// R2 接真实 settings.rs 后此处退化为缺省常量）
fn default_editor_settings() -> serde_json::Value {
    serde_json::json!({
        "fontFamily": "",
        "fontSize": 14,
        "lineHeight": 1.5,
        "uiFontFamily": "",
        "uiFontSize": 13,
        "theme": "dark",
        "wordWrap": false,
        "tabSize": 4,
        "autosaveSecs": 0,
        "largeFileMB": 32,
        "columnSelection": false,
        "locale": "zh-CN",
    })
}

/// 一个文档标签 = 完整编辑会话（surface 含 rope/事务/lexer/窗口调度/光标/选区）
struct DocTab {
    id: u64,
    surface: EditorSurface,
    path: Option<PathBuf>,
    /// 探测/指定编码（保存原样写回；「转为指定编码」改变此值）
    encoding: String,
    /// 是否写 BOM（BOM 可见可控，语义同老架构：内存标志 + 置脏，随下次保存落盘）
    bom: bool,
    dirty: bool,
    scroll_y: f32,
    /// 本标签正等待「另存为」对话框回填路径（桥 fileSaveAs 对账用）
    pending_save_as: bool,
}

/// chrome 档位（R1：占位 → 真实三件套 → 真实 App.vue 整壳）
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ChromeMode {
    /// App 骨架期的 JS 占位三件套（app-bundle）——回归基线
    Placeholder,
    /// 真实 MenuBar/TabBar/StatusBar（chrome-bundle，R1-C 手写壳）
    RealTriple,
    /// 真实 App.vue 整壳（app-full-bundle，R1-D/E）——壳层接线全复用
    AppFull,
}

/// 桥命令处理结果（pump_bridge 消费）
enum BridgeOutcome {
    /// 回一条宿主消息给 JS
    Reply(String),
    /// 无回包（fire-and-forget 命令，如 sessionSave）
    Silent,
}

impl DocTab {
    fn title(&self) -> String {
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "未命名".into())
    }
    fn ext(&self) -> String {
        self.path
            .as_ref()
            .and_then(|p| p.extension())
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default()
    }
}

/// overlay 层（菜单下拉 / 对话框）——每层独立 VlineApp
enum Overlay {
    Menu { app: VlineApp },
    Dialog { app: VlineApp, tag: String },
}

/// 扩展名 → monarch 语言（K4 高亮；16 内置语言的 app 侧映射；大小写不敏感）
fn monarch_name(ext: &str) -> Option<&'static str> {
    let lower = ext.to_ascii_lowercase();
    let ext = lower.as_str();
    Some(match ext {
        "rs" => "rust",
        "go" => "go",
        "java" => "java",
        "c" | "h" | "cpp" | "hpp" | "cc" | "cxx" => "cpp",
        "cs" => "csharp",
        "py" => "python",
        "php" => "php",
        "lua" => "lua",
        "sql" => "sql",
        "xml" | "svg" | "xaml" | "csproj" | "vcxproj" => "xml",
        "md" | "markdown" => "markdown",
        "ini" | "cfg" | "conf" | "toml" => "ini",
        "yml" | "yaml" => "yaml",
        "bat" | "cmd" => "bat",
        "ps1" | "psm1" => "powershell",
        "sh" | "bash" | "zsh" => "shell",
        _ => return None,
    })
}

/// monarch 插件目录名（按语言名）
fn monarch_plugin(name: &str) -> &'static str {
    match name {
        "rust" | "go" | "java" | "cpp" | "csharp" | "python" | "php" | "lua" => {
            "crabpad-lang-code"
        }
        "ini" | "yaml" => "crabpad-lang-config",
        "markdown" => "crabpad-lang-markdown",
        "sql" => "crabpad-lang-sql",
        "xml" => "crabpad-lang-xml",
        "bat" | "powershell" | "shell" => "crabpad-lang-shell",
        _ => "crabpad-lang-code",
    }
}

/// 语言显示名（状态栏）
fn lang_display(monarch: &str) -> &'static str {
    match monarch {
        "rust" => "Rust",
        "go" => "Go",
        "java" => "Java",
        "cpp" => "C++",
        "csharp" => "C#",
        "python" => "Python",
        "php" => "PHP",
        "lua" => "Lua",
        "sql" => "SQL",
        "xml" => "XML",
        "markdown" => "Markdown",
        "ini" => "Ini",
        "yaml" => "YAML",
        "bat" => "Batch",
        "powershell" => "PowerShell",
        "shell" => "Shell",
        _ => "",
    }
}

/// monarch JSON 加载：exe 同目录 lang\ 优先（发行包布局），仓库 ui/public/plugins
/// 回退（开发构建）。缺文件 = 该语言无高亮（不致命）。
fn load_monarch(name: &str) -> Option<String> {
    let file = format!("{name}.monarch.json");
    let rel = Path::new(monarch_plugin(name)).join("lang").join(&file);
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
    {
        candidates.push(dir.join("lang").join(&file));
    }
    candidates.push(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../ui/public/plugins")
            .join(&rel),
    );
    for c in &candidates {
        if let Ok(s) = std::fs::read_to_string(c) {
            return Some(s);
        }
    }
    None
}

fn app_bundle_path() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("app-bundle.cjs");
    let candidates = [
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("app-bundle.cjs"))),
        Some(manifest),
    ];
    for p in candidates.into_iter().flatten() {
        if p.exists() {
            return p;
        }
    }
    panic!("app-bundle.cjs 缺失（先跑 node tools/build-ui.cjs）");
}

/// 真实整壳 bundle（R1-D/E）：真实 App.vue + 真 stores + monaco shim + 内核桥。
/// 与 app_bundle_path / chrome_bundle_path 同解析序。
fn app_full_bundle_path() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("app-full-bundle.cjs");
    let candidates = [
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("app-full-bundle.cjs"))),
        Some(manifest),
    ];
    for p in candidates.into_iter().flatten() {
        if p.exists() {
            return p;
        }
    }
    panic!("app-full-bundle.cjs 缺失（先跑 node tools/build-ui.cjs）");
}

/// 真实 chrome bundle（R1-C）：真实 MenuBar/TabBar/StatusBar + 真 stores + monaco shim。
/// 与 app_bundle_path 同解析序（exe 同目录 → CARGO_MANIFEST_DIR）。
fn chrome_bundle_path() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("chrome-bundle.cjs");
    let candidates = [
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("chrome-bundle.cjs"))),
        Some(manifest),
    ];
    for p in candidates.into_iter().flatten() {
        if p.exists() {
            return p;
        }
    }
    panic!("chrome-bundle.cjs 缺失（先跑 node tools/build-ui.cjs）");
}

/// 菜单定义（Rust 权威——overlay 弹出层由宿主装载；chrome JS 侧 menus 数组
/// 仅驱动标题文案，两份表以本表为对账基准）
fn menu_items(idx: usize) -> serde_json::Value {
    let items: &[serde_json::Value] = match idx {
        0 => &[
            json!({"label": "新建", "action": "file.new", "shortcut": "Ctrl+N"}),
            json!({"label": "打开…", "action": "file.open", "shortcut": "Ctrl+O"}),
            json!({"sep": true}),
            json!({"label": "保存", "action": "file.save", "shortcut": "Ctrl+S"}),
            json!({"label": "另存为…", "action": "file.saveAs", "shortcut": "Ctrl+Shift+S"}),
            json!({"sep": true}),
            json!({"label": "退出", "action": "app.exit", "shortcut": "Alt+F4"}),
        ],
        1 => &[
            json!({"label": "撤销", "action": "edit.undo", "shortcut": "Ctrl+Z"}),
            json!({"label": "重做", "action": "edit.redo", "shortcut": "Ctrl+Y"}),
            json!({"sep": true}),
            json!({"label": "剪切", "action": "edit.cut", "shortcut": "Ctrl+X"}),
            json!({"label": "复制", "action": "edit.copy", "shortcut": "Ctrl+C"}),
            json!({"label": "粘贴", "action": "edit.paste", "shortcut": "Ctrl+V"}),
        ],
        _ => &[json!({"label": "关于 CrabPad", "action": "help.about", "shortcut": ""})],
    };
    json!(items)
}

/// 编辑器视口推导（chrome 树 tabbar/statusbar rect；单一几何权威）
fn editor_rect_from(tree: &Tree, layout: &VLayout, w: u32, h: u32) -> Option<[f32; 4]> {
    // R1-F：真实 App.vue 用的 tag 是原生 HTML（header/footer/div），
    // 而 App 骨架期的占位 chrome 用合成 tag（menubar/tabbar/statusbar）。
    // 两种都认，兼容三档 chrome（Placeholder / RealTriple / AppFull）。
    let tag_of = |names: &[&str]| -> Option<u32> {
        names.iter().find_map(|n| tree.find_by_tag(n))
    };
    // 上边界：标签条（真实 App.vue 里 TabBar 在 .editor-main 内，用类定位；
    // 此处退化为 titlebar 底 —— 编辑器视口上限）
    let tabbar = tag_of(&["tabbar", "header"]);
    let statusbar = tag_of(&["statusbar", "footer"]);
    let tabbar = tabbar?;
    let statusbar = statusbar?;
    let tr = layout.rects.get(&tabbar)?;
    let sr = layout.rects.get(&statusbar)?;
    let top = tr.y + tr.h;
    let bottom = sr.y.min(h as f32);
    if bottom <= top {
        return None;
    }
    Some([0.0, top, w as f32, bottom - top])
}

/// 排干一个 VlineApp 的 act 队列
fn drain(app: &VlineApp) -> Vec<(String, String)> {
    let s = app.call_str_ret("drainActs");
    serde_json::from_str::<Vec<serde_json::Value>>(&s)
        .map(|v| {
            v.into_iter()
                .map(|o| {
                    (
                        o["name"].as_str().unwrap_or("").to_string(),
                        o.get("arg").and_then(|a| a.as_str()).unwrap_or("").to_string(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

/// 已 painted 层并入合成缓冲（quad/text 槽位偏移续排）
fn merge_painted<'a>(
    bg: &mut Vec<QuadInstance>,
    specs: &mut Vec<LineSpec<'a>>,
    order: &mut Vec<SceneDraw>,
    painted: &'a Painted,
    stage: &mut (usize, usize),
) {
    let (nq, nt) = *stage;
    for q in &painted.quads {
        bg.push(*q);
    }
    for td in &painted.texts {
        specs.push(LineSpec {
            text: &td.text,
            origin: td.origin,
            color: td.color,
            spans: &[],
            font_size: td.font_size,
            line_height: td.line_height,
            weight: if td.bold { Weight::BOLD } else { Weight::NORMAL },
        });
    }
    for op in &painted.order {
        order.push(match *op {
            PaintOp::Quad(i) => SceneDraw::Quad(nq + i as usize),
            PaintOp::Text(i) => SceneDraw::Text(nt + i as usize),
        });
    }
    *stage = (bg.len(), specs.len());
}

fn measure(font: &mut FontSystem, text: &str, font_size: f32, line_h: f32) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let mut buffer = cosmic_text::Buffer::new(font, cosmic_text::Metrics::new(font_size, line_h));
    buffer.set_size(Some(1e6), Some(line_h));
    buffer.set_text(text, &cosmic_text::Attrs::new(), cosmic_text::Shaping::Advanced, None);
    buffer.shape_until_scroll(font, false);
    buffer.layout_runs().flat_map(|r| r.glyphs).map(|g| g.w).sum()
}

/// 随包字体兜底（与 main.rs load_bundled_fonts 同语义；独立副本避免 bin 依赖）
fn load_bundled_fonts(font: &mut FontSystem) -> usize {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()));
    let candidates = [
        exe_dir.map(|d| d.join("fonts")),
        Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets").join("fonts")),
    ];
    let mut loaded = 0usize;
    for dir in candidates.into_iter().flatten() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        let mut files: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        files.sort();
        for path in files {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if matches!(ext.as_str(), "ttf" | "otf" | "ttc") {
                if let Ok(bytes) = std::fs::read(&path) {
                    font.db_mut().load_font_data(bytes);
                    loaded += 1;
                }
            }
        }
        if loaded > 0 {
            break;
        }
    }
    loaded
}

fn write_bmp(path: &str, w: u32, h: u32, px: &[u8]) {
    use std::io::Write;
    if let Some(parent) = Path::new(path).parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).expect("create screenshot directory");
    }
    let mut out = Vec::with_capacity(54 + px.len());
    let row = w * 4;
    let data_size = row * h;
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(54 + data_size).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes()); // BITMAPINFOHEADER
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(h as i32).to_le_bytes()); // 正高 = bottom-up
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    out.extend_from_slice(&data_size.to_le_bytes());
    out.extend_from_slice(&2835u32.to_le_bytes());
    out.extend_from_slice(&2835u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    for yy in (0..h).rev() {
        for xx in 0..w as usize {
            let i = (yy as usize * w as usize + xx) * 4;
            out.extend_from_slice(&[px[i + 2], px[i + 1], px[i], 255]);
        }
    }
    std::fs::File::create(path)
        .and_then(|mut f| f.write_all(&out))
        .expect("write bmp");
}

/// AppShell：窗口 app 状态机
pub struct AppShell {
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    font: Option<FontSystem>,
    swash: Option<SwashCache>,
    chrome: Option<VlineApp>,
    /// compose 期缓存的 chrome layout（editor_rect 消费）
    chrome_layout: Option<VLayout>,
    overlay: Option<Overlay>,
    tabs: Vec<DocTab>,
    active: usize,
    next_tab_id: u64,
    /// 等待确认回调的动作（answer 事件对账）
    pending: Option<PendingAction>,
    force_exit: bool,
    // —— 编辑器输入态（窗口 demo GuiState 口径）——
    preedit: String,
    preedit_cursor: Option<usize>,
    scale: Scale,
    dragging_selection: bool,
    dragging_thumb: bool,
    thumb_geom: Option<crate::view::ScrollGeom>,
    modifiers: ModifiersState,
    mouse: [f32; 2],
    blink_epoch: Instant,
    /// --shot-app 脚本态
    shot: Option<ShotState>,
    /// chrome 档位（占位三件套 / 真实三件套 / 真实 App.vue 整壳）
    chrome_mode: ChromeMode,
    // —— 桥通道（R1）——
    /// 编辑器设置（宿主权威；settingsGet/Put 往返。R2 接真实 settings.rs 持久化）
    settings: serde_json::Value,
    /// 最近一次 sessionSave 原文（R3 接真实 session.rs 落盘）
    pending_session: Option<String>,
}

enum PendingAction {
    CloseTab(u64),
    Exit,
}

/// --shot-app 脚本态（base → menu → dialog 三帧）
struct ShotState {
    dir: String,
    step: usize,
    failures: Vec<String>,
}

impl AppShell {
    pub fn new(shot_dir: Option<String>) -> Box<Self> {
        Box::new(Self {
            window: None,
            renderer: None,
            font: None,
            swash: None,
            chrome: None,
            chrome_layout: None,
            overlay: None,
            tabs: Vec::new(),
            active: 0,
            next_tab_id: 1,
            pending: None,
            force_exit: false,
            preedit: String::new(),
            preedit_cursor: None,
            scale: Scale(1.0),
            dragging_selection: false,
            dragging_thumb: false,
            thumb_geom: None,
            modifiers: ModifiersState::empty(),
            mouse: [0.0; 2],
            blink_epoch: Instant::now(),
            shot: shot_dir.map(|dir| ShotState { dir, step: 0, failures: Vec::new() }),
            chrome_mode: ChromeMode::Placeholder,
            settings: default_editor_settings(),
            pending_session: None,
        })
    }

    /// R1-C：切到真实三件套 chrome
    pub fn with_real_chrome(mut self: Box<Self>) -> Box<Self> {
        self.chrome_mode = ChromeMode::RealTriple;
        self
    }

    /// R1-D/E：切到真实 App.vue 整壳
    pub fn with_app_full(mut self: Box<Self>) -> Box<Self> {
        self.chrome_mode = ChromeMode::AppFull;
        self
    }

    /// 设置回包（老架构 settingsLoaded 线形：{t:'settingsLoaded', editor:{...}}）
    fn settings_get_reply(&self) -> String {
        serde_json::json!({
            "t": "settingsLoaded",
            "editor": self.settings,
        })
        .to_string()
    }

    /// 设置写入（宿主权威；白名单清洗留 R2 接真实 settings.rs）
    fn settings_put(&mut self, editor: &serde_json::Value) {
        if editor.is_object() {
            self.settings = editor.clone();
        }
    }

    // ---------- 标签会话 ----------

    fn make_surface(&self, text: &str, ext: &str) -> EditorSurface {
        let monarch = monarch_name(ext).and_then(load_monarch);
        EditorSurface::new(text, monarch.as_deref(), Theme::dark(), LARGE_WINDOW)
            .unwrap_or_else(|e| panic!("monarch 编译失败: {e}"))
    }

    fn new_tab(&mut self) {
        let surface = self.make_surface("", "");
        self.tabs.push(DocTab {
            id: self.next_tab_id,
            surface,
            path: None,
            encoding: "UTF-8".to_string(),
            bom: false,
            dirty: false,
            scroll_y: 0.0,
            pending_save_as: false,
        });
        self.next_tab_id += 1;
        self.active = self.tabs.len() - 1;
    }

    fn open_path(&mut self, path: &Path) -> Result<(), String> {
        let meta = std::fs::metadata(path).map_err(|e| format!("无法读取文件元数据：{e}"))?;
        if meta.len() > appio::MAX_OPEN_BYTES {
            return Err(format!(
                "文件过大（{} MB > 上限 {} MB）",
                meta.len() / 1024 / 1024,
                appio::MAX_OPEN_BYTES / 1024 / 1024
            ));
        }
        let bytes = std::fs::read(path).map_err(|e| format!("读取失败：{e}"))?;
        let (text, encoding) = appio::detect_and_decode(&bytes);
        // BOM 可见可控：探测结果随标签落位（BOM 菜单据此判可用性）
        let bom = bytes.starts_with(&[0xEF, 0xBB, 0xBF])
            || bytes.starts_with(&[0xFF, 0xFE])
            || bytes.starts_with(&[0xFE, 0xFF]);
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let surface = self.make_surface(&text, &ext);
        // 已打开同路径 = 复用标签（主产品同语义）
        if let Some(idx) = self.tabs.iter().position(|t| t.path.as_deref() == Some(path)) {
            self.tabs[idx].surface = surface;
            self.tabs[idx].encoding = encoding.to_string();
            self.tabs[idx].bom = bom;
            self.tabs[idx].dirty = false;
            self.tabs[idx].scroll_y = 0.0;
            self.active = idx;
        } else {
            self.tabs.push(DocTab {
                id: self.next_tab_id,
                surface,
                path: Some(path.to_path_buf()),
                encoding: encoding.to_string(),
                bom,
                dirty: false,
                scroll_y: 0.0,
                pending_save_as: false,
            });
            self.next_tab_id += 1;
            self.active = self.tabs.len() - 1;
        }
        Ok(())
    }

    fn close_tab(&mut self, id: u64) {
        if let Some(idx) = self.tabs.iter().position(|t| t.id == id) {
            self.tabs.remove(idx);
            if self.tabs.is_empty() {
                self.new_tab();
            } else {
                self.active = self.active.min(self.tabs.len() - 1);
            }
        }
    }

    fn save_active(&mut self) -> Result<(), String> {
        let path = self.tabs.get(self.active).and_then(|t| t.path.clone());
        let Some(path) = path else {
            return self.action_save_as();
        };
        let text = self.tabs[self.active].surface.text();
        let enc = self.tabs[self.active].encoding.clone();
        let bom = self.tabs[self.active].bom;
        // BOM 位显式化——血训：无 BOM 的 UTF-8 原样保存曾被塞 BOM（老架构 f856759 修过）
        let bytes = appio::save_encode_with_bom(&text, &enc, bom);
        std::fs::write(&path, bytes).map_err(|e| format!("写入失败：{e}"))?;
        self.tabs[self.active].dirty = false;
        Ok(())
    }

    fn action_save_as(&mut self) -> Result<(), String> {
        let default_name = self.tabs.get(self.active).map(|t| t.title()).unwrap_or_default();
        let Some(path) = appio::save_dialog(&default_name) else {
            return Ok(());
        };
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.path = Some(path);
        }
        self.save_active()
    }

    // ---------- chrome 状态推送 ----------

    fn push_state(&mut self) {
        let tabs: Vec<_> = self
            .tabs
            .iter()
            .map(|t| {
                json!({
                    "id": t.id,
                    "title": t.title(),
                    "ext": t.ext(),
                    "dirty": t.dirty,
                })
            })
            .collect();
        let (lines, ln, col, enc, path, lang) = match self.tabs.get(self.active) {
            Some(t) => {
                let monarch = monarch_name(&t.ext()).unwrap_or("");
                (
                    t.surface.line_count(),
                    t.surface.caret_line(),
                    t.surface.caret_col(),
                    t.encoding.as_str(),
                    t.path
                        .as_ref()
                        .map(|p| p.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    if monarch.is_empty() { "" } else { lang_display(monarch) },
                )
            }
            None => (0usize, 1usize, 1usize, "UTF-8", String::new(), ""),
        };
        let state = json!({
            "tabs": tabs,
            "activeId": self.tabs.get(self.active).map(|t| t.id).unwrap_or(0),
            "status": { "path": path, "lines": lines, "ln": ln, "col": col, "enc": enc, "lang": lang },
            "scale": self.scale.0,
        });
        if let Some(chrome) = self.chrome.as_mut() {
            chrome.call_str("setProps", &state.to_string());
        }
        let title = match self.tabs.get(self.active) {
            Some(t) => format!("{}{} — CrabPad", t.title(), if t.dirty { " •" } else { "" }),
            None => "CrabPad".into(),
        };
        if let Some(w) = &self.window {
            w.set_title(&title);
        }
    }

    // ---------- overlay ----------

    fn open_menu(&mut self, idx: usize) {
        // 标题节点矩形（chrome 树 label 文本定位）→ 弹出层锚点；
        // 弹出层 = 独立 VlineApp（菜单 item 表 Rust 权威）
        let Some(chrome) = self.chrome.as_ref() else { return };
        let Some(ref renderer) = self.renderer else { return };
        let (w, h) = renderer.size();
        let mut tree = chrome.tree().clone();
        tree.resolve_native_styles(ThemeKind::Dark, w as f32, h as f32);
        let layout = match VLayout::build(&tree, w as f32, h as f32) {
            Some(l) => l,
            None => return,
        };
        let names = ["文件", "编辑", "帮助"];
        let name = names.get(idx).copied().unwrap_or("文件");
        // 锚点 = 标题**面板**（文本节点的父；文本 rect 底缘在 menubar 带内，
        // 直接用会让弹层压住 menubar 下缘）
        let (x, y) = tree
            .find_by_text(name)
            .and_then(|id| tree.get(id).and_then(|n| n.parent))
            .and_then(|pid| layout.rects.get(&pid))
            .map(|r| (r.x - 4.0, r.y + r.h))
            .unwrap_or((8.0, 28.0 * self.scale.0));
        let props = json!({ "menu": { "items": menu_items(idx) }, "x": x, "y": y, "scale": self.scale.0 });
        let bundle = app_bundle_path();
        let app = VlineApp::new_overlay(&bundle, "menu", &props.to_string());
        self.overlay = Some(Overlay::Menu { app });
    }

    fn close_overlay(&mut self) {
        if let Some(Overlay::Menu { app }) = self.overlay.take() {
            app.unmount();
        }
    }

    fn ask(&mut self, tag: &str, message: &str, danger: bool) {
        let props = json!({ "kind": "confirm" });
        let bundle = app_bundle_path();
        let app = VlineApp::new_overlay(&bundle, "dialog", &props.to_string());
        self.overlay = Some(Overlay::Dialog { app, tag: tag.to_string() });
        let payload = json!({ "tag": tag, "message": message, "danger": danger });
        if let Some(Overlay::Dialog { app, .. }) = self.overlay.as_mut() {
            app.call_str("ask", &payload.to_string());
            app.sync();
        }
    }

    fn open_about(&mut self) {
        let props = json!({ "kind": "about" });
        let bundle = app_bundle_path();
        let app = VlineApp::new_overlay(&bundle, "dialog", &props.to_string());
        self.overlay = Some(Overlay::Dialog { app, tag: "about".into() });
    }

    /// 错误弹窗（宿主服务失败通道）
    fn alert(&mut self, message: &str) {
        let props = json!({ "kind": "confirm" });
        let bundle = app_bundle_path();
        let app = VlineApp::new_overlay(&bundle, "dialog", &props.to_string());
        self.overlay = Some(Overlay::Dialog { app, tag: "error".into() });
        let payload = json!({ "tag": "error", "message": message, "isConfirm": false });
        if let Some(Overlay::Dialog { app, .. }) = self.overlay.as_mut() {
            app.call_str("ask", &payload.to_string());
            app.sync();
        }
    }

    // ---------- 事件回流 ----------

    /// 排干 chrome + overlay 的 act 队列并逐条处理
    fn drain_acts(&mut self) {
        // overlay 先（answer/dismiss 优先）
        if let Some(overlay) = self.overlay.take() {
            let acts = match &overlay {
                Overlay::Menu { app } => drain(app),
                Overlay::Dialog { app, .. } => drain(app),
            };
            let tag_owned = match &overlay {
                Overlay::Dialog { tag, .. } => Some(tag.clone()),
                _ => None,
            };
            let mut keep: Option<Overlay> = Some(overlay);
            for (name, arg) in acts {
                match name.as_str() {
                    "answer" => {
                        let ok = arg.contains("\"ok\":true");
                        if let Some(tag) = tag_owned.clone() {
                            if tag != "error" {
                                self.on_answer(&tag, ok);
                            }
                        }
                        keep = None; // 弹窗结算即撤层
                    }
                    "about.closed" => keep = None,
                    "menu.item" => {
                        if let Ok(o) = serde_json::from_str::<serde_json::Value>(&arg) {
                            let action = o["action"].as_str().unwrap_or("").to_string();
                            keep = None; // 选中即收
                            self.dispatch(&action);
                        }
                    }
                    "menu.dismiss" => keep = None,
                    _ => {}
                }
            }
            self.overlay = keep;
        }
        let acts = match self.chrome.as_ref() {
            Some(c) => drain(c),
            None => Vec::new(),
        };
        let mut state_dirty = false;
        for (name, arg) in acts {
            match name.as_str() {
                "menu.open" => {
                    if let Ok(o) = serde_json::from_str::<serde_json::Value>(&arg) {
                        let idx = o["index"].as_u64().unwrap_or(0) as usize;
                        self.open_menu(idx);
                    }
                }
                "menu.close" => self.close_overlay(),
                "tab.switch" => {
                    if let Ok(o) = serde_json::from_str::<serde_json::Value>(&arg) {
                        if let Some(id) = o["id"].as_u64() {
                            if let Some(idx) = self.tabs.iter().position(|t| t.id == id) {
                                self.active = idx;
                                state_dirty = true;
                            }
                        }
                    }
                }
                "tab.close" => {
                    if let Ok(o) = serde_json::from_str::<serde_json::Value>(&arg) {
                        if let Some(id) = o["id"].as_u64() {
                            self.request_close_tab(id);
                            state_dirty = true;
                        }
                    }
                }
                _ => {}
            }
        }
        if state_dirty {
            self.push_state();
        }
    }

    // ---------- 桥通道（R1）：JS chrome.webview.postMessage ↔ 宿主命令 ----------

    /// 排空 chrome 出站队列并把每条桥消息派发到宿主命令处理，回包经 push_host
    /// 送回落 JS（真实 client.ts 的 onHostMessage 链 → stores 消费）。
    ///
    /// 与 drain_acts 的分工：drain_acts 走的是 App 骨架期的「act 名 + 字符串参数」
    /// 私有通道（菜单开合/标签点击）；本函数走**真实桥协议**（{t:...} 白名单），
    /// 是 R2+ 各域命令的统一入口。
    ///
    /// 返回处理的消息数（>0 表示 JS 侧有桥请求）。
    fn pump_bridge(&mut self) -> usize {
        let Some(chrome) = self.chrome.as_mut() else {
            return 0;
        };
        let msgs = chrome.take_outbound();
        if msgs.is_empty() {
            return 0;
        }
        let mut replies: Vec<String> = Vec::new();
        for raw in &msgs {
            match self.bridge_command(raw) {
                BridgeOutcome::Reply(json) => replies.push(json),
                BridgeOutcome::Silent => {}
            }
        }
        // 回包统一投递（push_host 内部派发 + sync）
        if let Some(chrome) = self.chrome.as_mut() {
            for r in &replies {
                chrome.push_host(r);
            }
        }
        msgs.len()
    }

    /// 桥命令派发（入站白名单）。R1 先落文件域七条 + init 握手；
    /// 未知命令静默忽略（与老架构 parse_inbound 的白名单外语义一致，
    /// 且**不 panic**——JS 侧新增命令不得打死宿主）。
    fn bridge_command(&mut self, raw: &str) -> BridgeOutcome {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(raw) else {
            return BridgeOutcome::Silent;
        };
        let Some(t) = v["t"].as_str() else {
            return BridgeOutcome::Silent;
        };
        match t {
            // 握手：前端 Init 后发 ready，宿主回 init（老架构 outbound_init 线形）
            "ready" => BridgeOutcome::Reply(r#"{"t":"init","ok":true}"#.to_string()),
            // 打开文件：带 path 直接开；不带 path 需弹系统对话框
            "fileOpen" => {
                let path = v["path"].as_str().filter(|s| !s.is_empty());
                match path {
                    Some(p) => {
                        let p = PathBuf::from(p);
                        match self.open_path(&p) {
                            Ok(()) => {
                                self.push_state();
                                BridgeOutcome::Silent
                            }
                            Err(e) => BridgeOutcome::Reply(
                                serde_json::json!({
                                    "t": "fileIOError",
                                    "op": "open",
                                    "path": p.to_string_lossy(),
                                    "message": e,
                                })
                                .to_string(),
                            ),
                        }
                    }
                    // 无 path：宿主侧弹对话框（UI 线程语义同老架构「臂内先弹窗」）
                    None => match appio::open_dialog() {
                        Some(p) => match self.open_path(&p) {
                            Ok(()) => {
                                self.push_state();
                                BridgeOutcome::Silent
                            }
                            Err(e) => BridgeOutcome::Reply(
                                serde_json::json!({
                                    "t": "fileIOError",
                                    "op": "open",
                                    "path": p.to_string_lossy(),
                                    "message": e,
                                })
                                .to_string(),
                            ),
                        },
                        None => BridgeOutcome::Reply(r#"{"t":"fileOpenCancelled"}"#.to_string()),
                    },
                }
            }
            // 保存：path + text（老架构由前端给全量文本）
            "fileSave" => {
                let path = v["path"].as_str().unwrap_or("").to_string();
                let text = v["text"].as_str().unwrap_or("").to_string();
                let encoding = v["encoding"].as_str().unwrap_or("UTF-8").to_string();
                let bom = v["bom"].as_bool();
                if path.is_empty() {
                    return BridgeOutcome::Reply(
                        r#"{"t":"fileSaveMissing","path":""}"#.to_string(),
                    );
                }
                let bytes = match bom {
                    Some(b) => appio::save_encode_with_bom(&text, &encoding, b),
                    None => appio::save_encode(&text, &encoding),
                };
                match std::fs::write(&path, &bytes) {
                    Ok(()) => {
                        // 落盘成功 → 清脏 + 回 fileSaved（前端按 path 对账）
                        if let Some(t) = self
                            .tabs
                            .iter_mut()
                            .find(|t| t.path.as_ref().is_some_and(|p| p == Path::new(&path)))
                        {
                            t.dirty = false;
                            t.encoding = encoding.clone();
                            if let Some(b) = bom {
                                t.bom = b;
                            }
                        }
                        self.push_state();
                        BridgeOutcome::Reply(
                            serde_json::json!({
                                "t": "fileSaved",
                                "path": path,
                                "encoding": encoding,
                            })
                            .to_string(),
                        )
                    }
                    Err(e) => BridgeOutcome::Reply(
                        serde_json::json!({
                            "t": "fileIOError",
                            "op": "save",
                            "path": path,
                            "message": format!("写入失败：{e}"),
                        })
                        .to_string(),
                    ),
                }
            }
            // 另存为：宿主弹保存对话框 → 写盘 → 回 fileSaved
            "fileSaveAs" => {
                let text = v["text"].as_str().unwrap_or("").to_string();
                let encoding = v["encoding"].as_str().unwrap_or("UTF-8").to_string();
                let bom = v["bom"].as_bool();
                match appio::save_dialog("未命名.txt") {
                    Some(p) => {
                        let bytes = match bom {
                            Some(b) => appio::save_encode_with_bom(&text, &encoding, b),
                            None => appio::save_encode(&text, &encoding),
                        };
                        match std::fs::write(&p, &bytes) {
                            Ok(()) => {
                                let path = p.to_string_lossy().to_string();
                                if let Some(t) = self.tabs.iter_mut().find(|t| t.pending_save_as) {
                                    t.path = Some(p.clone());
                                    t.dirty = false;
                                    t.encoding = encoding.clone();
                                    t.pending_save_as = false;
                                }
                                self.push_state();
                                BridgeOutcome::Reply(
                                    serde_json::json!({
                                        "t": "fileSaved",
                                        "path": path,
                                        "encoding": encoding,
                                    })
                                    .to_string(),
                                )
                            }
                            Err(e) => BridgeOutcome::Reply(
                                serde_json::json!({
                                    "t": "fileIOError",
                                    "op": "saveAs",
                                    "path": p.to_string_lossy(),
                                    "message": format!("写入失败：{e}"),
                                })
                                .to_string(),
                            ),
                        }
                    }
                    None => BridgeOutcome::Reply(r#"{"t":"fileOpenCancelled"}"#.to_string()),
                }
            }
            // 设置读取（R1 用 appio 侧简化存储；R2 接真实 settings.rs）
            "settingsGet" => BridgeOutcome::Reply(self.settings_get_reply()),
            // 设置写入
            "settingsPut" => {
                self.settings_put(&v["editor"]);
                BridgeOutcome::Reply(self.settings_get_reply())
            }
            // 最近文件（R1 回空表；R3 接真实 recent 存储）
            "recentFiles" => {
                BridgeOutcome::Reply(r#"{"t":"recentFiles","files":[]}"#.to_string())
            }
            // 会话保存（fire-and-forget，老架构不回包）
            "sessionSave" => {
                self.pending_session = Some(raw.to_string());
                BridgeOutcome::Silent
            }
            _ => BridgeOutcome::Silent,
        }
    }

    fn on_answer(&mut self, _tag: &str, ok: bool) {
        match (self.pending.take(), ok) {
            (Some(PendingAction::CloseTab(id)), true) => {
                self.close_tab(id);
                self.push_state();
            }
            (Some(PendingAction::Exit), true) => {
                self.force_exit = true;
            }
            _ => {}
        }
    }

    fn request_close_tab(&mut self, id: u64) {
        let (dirty, title) = match self.tabs.iter().find(|t| t.id == id) {
            Some(t) => (t.dirty, t.title()),
            None => return,
        };
        if !dirty {
            self.close_tab(id);
            self.push_state();
            return;
        }
        self.pending = Some(PendingAction::CloseTab(id));
        self.ask(
            &format!("close:{id}"),
            &format!("「{title}」有未保存的修改，关闭将丢弃。"),
            true,
        );
    }

    fn request_exit(&mut self) -> bool {
        let dirty_count = self.tabs.iter().filter(|t| t.dirty).count();
        if dirty_count > 0 {
            self.pending = Some(PendingAction::Exit);
            self.ask(
                "exit",
                &format!("有 {dirty_count} 个未保存的标签，退出将丢弃未保存的修改。"),
                true,
            );
            false
        } else {
            true
        }
    }

    // ---------- 动作分发 ----------

    fn dispatch(&mut self, action: &str) {
        let result: Result<(), String> = match action {
            "file.new" => {
                self.new_tab();
                Ok(())
            }
            "file.open" => match appio::open_dialog() {
                Some(path) => self.open_path(&path),
                None => Ok(()),
            },
            "file.save" => self.save_active(),
            "file.saveAs" => self.action_save_as(),
            "app.exit" => {
                if self.request_exit() {
                    self.force_exit = true;
                }
                Ok(())
            }
            "edit.undo" => {
                if let Some(t) = self.tabs.get_mut(self.active) {
                    t.surface.undo();
                }
                Ok(())
            }
            "edit.redo" => {
                if let Some(t) = self.tabs.get_mut(self.active) {
                    t.surface.redo();
                }
                Ok(())
            }
            "edit.copy" => {
                let sel = self
                    .tabs
                    .get(self.active)
                    .map(|t| t.surface.selection_text())
                    .unwrap_or_default();
                if !sel.is_empty() {
                    appio::clipboard_set(&sel);
                }
                Ok(())
            }
            "edit.cut" => {
                let sel = self
                    .tabs
                    .get(self.active)
                    .map(|t| t.surface.selection_text())
                    .unwrap_or_default();
                if !sel.is_empty() {
                    appio::clipboard_set(&sel);
                    if let Some(t) = self.tabs.get_mut(self.active) {
                        if t.surface.delete_selection() {
                            t.dirty = true;
                        }
                    }
                }
                Ok(())
            }
            "edit.paste" => {
                if let Some(text) = appio::clipboard_get() {
                    if let Some(t) = self.tabs.get_mut(self.active) {
                        t.surface.replace_selection(&text);
                        t.dirty = true;
                    }
                }
                Ok(())
            }
            "help.about" => {
                self.open_about();
                Ok(())
            }
            _ => Ok(()),
        };
        if let Err(e) = result {
            self.alert(&e);
        }
        self.push_state();
        self.request_redraw();
    }

    fn request_redraw(&mut self) {
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    // ---------- 几何 ----------

    /// 编辑器视口（chrome 树 tabbar 底缘 → statusbar 顶缘推导；compose 期缓存 layout）
    fn editor_rect(&self) -> Option<[f32; 4]> {
        let chrome = self.chrome.as_ref()?;
        let layout = self.chrome_layout.as_ref()?;
        let (w, h) = self.renderer.as_ref()?.size();
        editor_rect_from(chrome.tree(), layout, w, h)
    }

    fn content_height(&self) -> f32 {
        let lines = self
            .tabs
            .get(self.active)
            .map(|t| t.surface.line_count())
            .unwrap_or(0) as f32;
        lines * self.scale.line_h() + 2.0 * self.scale.pad()
    }

    fn clamp_scroll_to_caret(&mut self) {
        let Some(rect) = self.editor_rect() else { return };
        let [_, _ey, _, eh] = rect;
        let lh = self.scale.line_h();
        let pad = self.scale.pad();
        let caret_line = self
            .tabs
            .get(self.active)
            .map(|t| t.surface.caret_line())
            .unwrap_or(1);
        let caret_top = pad + (caret_line.saturating_sub(1)) as f32 * lh;
        let content_h = self.content_height();
        let Some(tab) = self.tabs.get_mut(self.active) else { return };
        if caret_top - tab.scroll_y < 0.0 {
            tab.scroll_y = caret_top - pad;
        } else if caret_top + lh - tab.scroll_y > eh - pad {
            tab.scroll_y = caret_top + lh - (eh - pad);
        }
        tab.scroll_y = crate::view::clamp_scroll(tab.scroll_y, eh, content_h);
    }

    /// IME 候选窗锚定（编辑区偏移 + 组合段内偏移）
    fn sync_ime_area(&mut self) {
        let Some(rect) = self.editor_rect() else { return };
        let [ex, ey, _, _] = rect;
        let lh = self.scale.line_h();
        let pad = self.scale.pad();
        let (caret_line, caret_col, nlines) = match self.tabs.get(self.active) {
            Some(t) => (
                t.surface.caret_line(),
                t.surface.caret_col(),
                t.surface.line_count(),
            ),
            None => return,
        };
        let line_text = self
            .tabs
            .get(self.active)
            .map(|t| t.surface.caret_line_text())
            .unwrap_or_default();
        let cb = nav::byte_of_col(&line_text, caret_col);
        let scroll_y = self
            .tabs
            .get(self.active)
            .map(|t| t.scroll_y)
            .unwrap_or(0.0);
        let gutter_w = {
            let f = self.font.as_mut().expect("font ready");
            crate::view::gutter_width(f, nlines + 1, self.scale.font_size(), pad)
        };
        let text_x = ex + gutter_w + pad;
        let mut cx = {
            let f = self.font.as_mut().expect("font ready");
            crate::view::caret_x(f, &line_text, cb, text_x, self.scale.font_size(), lh)
        };
        if !self.preedit.is_empty() {
            let pre_at = self
                .preedit_cursor
                .unwrap_or(self.preedit.len())
                .min(self.preedit.len());
            let f = self.font.as_mut().expect("font ready");
            cx += measure(f, &self.preedit[..pre_at], self.scale.font_size(), lh);
        }
        let caret_y = ey + pad + (caret_line.saturating_sub(1)) as f32 * lh - scroll_y;
        if let Some(w) = &self.window {
            w.set_ime_cursor_area(
                winit::dpi::PhysicalPosition::new(
                    cx as i32,
                    (caret_y + 6.0 * self.scale.0) as i32,
                ),
                winit::dpi::PhysicalSize::new(2u32, lh as u32),
            );
        }
    }

    /// 鼠标命中 → 文档 Pos（编辑区偏移感知）
    fn hit_caret_at(&mut self, x: f32, y: f32) -> Pos {
        let Some(rect) = self.editor_rect() else {
            return Pos { line: 1, col: 1 };
        };
        let [ex, ey, _, _] = rect;
        let pad = self.scale.pad();
        let lh = self.scale.line_h();
        let nlines = self
            .tabs
            .get(self.active)
            .map(|t| t.surface.line_count())
            .unwrap_or(1);
        let text_owned = self
            .tabs
            .get(self.active)
            .map(|t| t.surface.line_str(0.max(1)))
            .unwrap_or_default();
        let _ = text_owned;
        let gutter_w = {
            let f = self.font.as_mut().expect("font ready");
            crate::view::gutter_width(f, nlines + 1, self.scale.font_size(), pad)
        };
        let text_x = ex + gutter_w + pad;
        let text_y = ey + pad;
        let scroll_y = self
            .tabs
            .get(self.active)
            .map(|t| t.scroll_y)
            .unwrap_or(0.0);
        let rel = y - text_y + scroll_y;
        let line0 = if rel < 0.0 {
            0
        } else {
            ((rel / lh).floor() as usize).min(nlines.saturating_sub(1))
        };
        let text = self
            .tabs
            .get(self.active)
            .map(|t| t.surface.line_str(line0 + 1))
            .unwrap_or_default();
        let byte = {
            let f = self.font.as_mut().expect("font ready");
            crate::view::byte_at_x(f, &text, x, text_x, self.scale.font_size(), lh)
        };
        Pos { line: line0 + 1, col: nav::col_of_byte(&text, byte) }
    }

    // ---------- 帧合成 ----------

    fn compose(&mut self) {
        // 一次性解构需要的字段（借用不相交）
        let AppShell {
            renderer,
            font,
            swash,
            chrome,
            chrome_layout,
            overlay,
            tabs,
            active,
            scale,
            blink_epoch,
            ..
        } = self;
        let Some(renderer) = renderer else { return };
        let Some(font) = font else { return };
        let Some(swash) = swash else { return };
        let Some(chrome) = chrome else { return };
        let (w, h) = renderer.size();
        let mut scene = Scene::new(font);

        // 1) chrome：解析副本 → layout → paint
        let mut tree = chrome.tree().clone();
        tree.resolve_native_styles(ThemeKind::Dark, w as f32, h as f32);
        let layout = match VLayout::build_with_font(&tree, w as f32, h as f32, Some(font)) {
            Some(l) => l,
            None => return,
        };
        *chrome_layout = Some(layout.clone());
        let chrome_painted = vpaint(&tree, &layout, font);

        // 2) overlay
        let mut overlay_painted: Option<Painted> = None;
        if let Some(ov) = overlay {
            let app = match ov {
                Overlay::Menu { app } => app,
                Overlay::Dialog { app, .. } => app,
            };
            let mut otree = app.tree().clone();
            otree.resolve_native_styles(ThemeKind::Dark, w as f32, h as f32);
            if let Some(olayout) =
                VLayout::build_with_font(&otree, w as f32, h as f32, Some(font))
            {
                overlay_painted = Some(vpaint(&otree, &olayout, font));
            }
        }

        // 3) 编辑器 plan（视口相对坐标 → 合成时平移到编辑区原点）
        let editor = editor_rect_from(chrome.tree(), &layout, w, h)
            .unwrap_or([0.0, 0.0, w as f32, h as f32]);
        let mut plan = None;
        if let Some(tab) = tabs.get_mut(*active) {
            let vp = Viewport {
                width: editor[2],
                height: editor[3],
                font_size: scale.font_size(),
                line_h: scale.line_h(),
                pad: scale.pad(),
            };
            tab.surface.blink_on = blink_epoch.elapsed().as_millis() / 500 % 2 == 0;
            plan = Some(tab.surface.plan_frame(font, vp, tab.scroll_y));
        }

        // 4) 合并：bg/lines/order = chrome（含 ROOT 全屏底垫）→ 编辑器（平移）→ overlay。
        // 顺序要害：chrome ROOT quad 不透明铺满整窗，必须垫底；编辑器内容只在
        // 自己的 rect 内（与三带不重叠）；overlay 最后（遮罩须盖住一切）。
        let (bg, specs, order) =
            compose_layers(&chrome_painted, plan.as_ref(), overlay_painted.as_ref(), editor);
        scene.set_background(&bg);
        scene.set_lines(&renderer.queue, font, swash, &mut renderer.atlas, &specs);
        scene.scroll = [0.0, 0.0];
        renderer.set_draw_order(order);
        renderer.upload(&mut scene);
        renderer.draw_to_surface();
    }
}

/// 三层合成（纯函数，headless 可测）：chrome → 编辑器 plan（平移到编辑区原点）
/// → overlay，产出背景 quads / 文本槽位 / 绘制序。
///
/// **stage 纪律**：每层并入后推进槽位基-offset——漏推 = 后层 quads/texts 错位
/// 映射到前层槽位（弹层行丢失教训：编辑器层并入后未推进，overlay 文本全部
/// 映射到编辑器槽位，画面只见一行）。
fn compose_layers<'a>(
    chrome: &'a Painted,
    plan: Option<&'a crate::surface::FramePlan>,
    overlay: Option<&'a Painted>,
    editor: [f32; 4],
) -> (Vec<QuadInstance>, Vec<LineSpec<'a>>, Vec<SceneDraw>) {
    let mut bg: Vec<QuadInstance> = Vec::new();
    let mut specs: Vec<LineSpec<'a>> = Vec::new();
    let mut order: Vec<SceneDraw> = Vec::new();
    let mut stage = (0usize, 0usize);
    merge_painted(&mut bg, &mut specs, &mut order, chrome, &mut stage);
    let (ex, ey) = (editor[0], editor[1]);
    if let Some(p) = plan {
        let nq = bg.len();
        let nt = specs.len();
        for q in &p.bg {
            let mut quad = *q;
            quad.rect[0] += ex;
            quad.rect[1] += ey;
            bg.push(quad);
        }
        for l in p.lines.iter().chain(p.gutter.iter()) {
            specs.push(LineSpec {
                text: &l.text,
                origin: [l.origin[0] + ex, l.origin[1] + ey],
                color: l.color,
                spans: &l.spans,
                font_size: l.font_size,
                line_height: l.line_height,
                weight: Weight::NORMAL,
            });
        }
        for i in 0..p.bg.len() {
            order.push(SceneDraw::Quad(nq + i as usize));
        }
        for i in 0..(p.lines.len() + p.gutter.len()) {
            order.push(SceneDraw::Text(nt + i as usize));
        }
        stage = (bg.len(), specs.len());
    }
    if let Some(painted) = overlay {
        merge_painted(&mut bg, &mut specs, &mut order, painted, &mut stage);
    }
    (bg, specs, order)
}

impl ApplicationHandler for AppShell {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if let Some(window) = &self.window {
            window.request_redraw();
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("CrabPad")
            .with_inner_size(winit::dpi::LogicalSize::new(1080.0, 720.0));
        let window = Arc::new(el.create_window(attrs).expect("app window"));
        window.set_ime_allowed(true);
        let mut renderer = Renderer::new_windowed(window.clone());
        renderer.set_clear([0.12, 0.12, 0.13, 1.0]);
        let mut font = FontSystem::new();
        load_bundled_fonts(&mut font);
        self.scale = Scale(window.scale_factor() as f32);
        self.swash = Some(SwashCache::new());
        self.font = Some(font);
        self.renderer = Some(renderer);
        self.window = Some(window.clone());

        // chrome 常驻装载（初始状态：一个空白标签）
        self.new_tab();
        let scale = self.scale.0;
        // chrome 装载三档：
        //   app-full（R1-D/E）真实 App.vue 整壳 —— 壳层接线全复用
        //   chrome-real（R1-C）真实三件套（手写壳）—— 中间态，保留作对照
        //  缺省（App 骨架期）JS 占位三件套 —— 回归基线
        let chrome = match self.chrome_mode {
            ChromeMode::AppFull => {
                let bundle = app_full_bundle_path();
                VlineApp::new_scene(&bundle, None, Some(&json!({ "scale": scale }).to_string()))
            }
            ChromeMode::RealTriple => {
                let bundle = chrome_bundle_path();
                VlineApp::new_scene(&bundle, None, Some(&json!({ "scale": scale }).to_string()))
            }
            ChromeMode::Placeholder => {
                let bundle = app_bundle_path();
                VlineApp::new_scene(&bundle, None, Some(&json!({ "scale": scale }).to_string()))
            }
        };
        self.chrome = Some(chrome);
        self.push_state();

        // --shot-app 不需要闪烁驱动（脚本按步出图）
        if self.shot.is_none() {
            let blink_window = window.clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_millis(100));
                blink_window.request_redraw();
            });
        }
        window.request_redraw();
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if self.window.as_ref().is_none_or(|w| w.id() != id) {
            return;
        }
        if self.force_exit {
            el.exit();
            return;
        }
        match event {
            WindowEvent::CloseRequested => {
                if self.request_exit() {
                    el.exit();
                }
            }
            WindowEvent::Ime(Ime::Enabled) => self.sync_ime_area(),
            WindowEvent::Ime(Ime::Preedit(text, cursor)) => {
                self.preedit = text;
                self.preedit_cursor = cursor.map(|(s, _)| s);
                self.sync_ime_area();
                self.request_redraw();
            }
            WindowEvent::Ime(Ime::Commit(text)) => {
                self.preedit.clear();
                self.preedit_cursor = None;
                if let Some(t) = self.tabs.get_mut(self.active) {
                    t.surface.replace_selection(&text);
                    t.dirty = true;
                }
                self.sync_ime_area();
                self.clamp_scroll_to_caret();
                self.push_state();
                self.request_redraw();
            }
            WindowEvent::Ime(Ime::Disabled) => {
                // 上屏后 TSF 可能自动关闭 IME——立即重开保持常开（SP1 教训）
                self.preedit.clear();
                self.preedit_cursor = None;
                if let Some(w) = &self.window {
                    w.set_ime_allowed(true);
                }
                self.sync_ime_area();
                self.request_redraw();
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed {
                    self.on_key(&event, el);
                }
            }
            WindowEvent::ModifiersChanged(m) => {
                self.modifiers = m.state();
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.mouse = [position.x as f32, position.y as f32];
                let mut changed = false;
                if self.dragging_selection {
                    if let Some(rect) = self.editor_rect() {
                        let [_, ey, _, eh] = rect;
                        let lh = self.scale.line_h();
                        let pad = self.scale.pad();
                        let margin = lh;
                        let content_h = self.content_height();
                        let c = self.hit_caret_at(self.mouse[0], self.mouse[1]);
                        if let Some(tab) = self.tabs.get_mut(self.active) {
                            if self.mouse[1] < ey + pad + margin {
                                tab.scroll_y =
                                    crate::view::clamp_scroll(tab.scroll_y - lh, eh, content_h);
                                changed = true;
                            } else if self.mouse[1] > ey + eh - pad - margin {
                                tab.scroll_y =
                                    crate::view::clamp_scroll(tab.scroll_y + lh, eh, content_h);
                                changed = true;
                            }
                            let anchor = tab.surface.caret();
                            tab.surface.select(anchor, c);
                        }
                    }
                } else if self.dragging_thumb {
                    if let (Some(geom), Some(rect)) = (self.thumb_geom, self.editor_rect()) {
                        let [_, ey, _, eh] = rect;
                        let content_h = self.content_height();
                        if let Some(tab) = self.tabs.get_mut(self.active) {
                            tab.scroll_y = crate::view::scroll_from_pointer(
                                self.mouse[1] - ey,
                                &geom,
                                eh,
                                content_h,
                            );
                        }
                        changed = true;
                    }
                }
                if changed {
                    self.request_redraw();
                }
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                self.on_mouse(state);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y * 3.0,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / self.scale.line_h(),
                };
                if let Some(rect) = self.editor_rect() {
                    let [_, _, _, eh] = rect;
                    let content_h = self.content_height();
                    if let Some(tab) = self.tabs.get_mut(self.active) {
                        tab.scroll_y = crate::view::clamp_scroll(
                            tab.scroll_y - lines * self.scale.line_h(),
                            eh,
                            content_h,
                        );
                    }
                }
                self.request_redraw();
            }
            WindowEvent::Resized(size) => {
                if size.width == 0 || size.height == 0 {
                    return;
                }
                if let Some(r) = self.renderer.as_mut() {
                    r.resize(size.width, size.height);
                }
                self.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.scale = Scale(scale_factor as f32);
                self.push_state();
                self.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                let (w, h) = match self.renderer.as_ref() {
                    Some(r) => r.size(),
                    None => return,
                };
                if w == 0 || h == 0 {
                    return;
                }
                // 桥通道先于 act 排空（JS 侧桥请求可能改标签/状态，先落地再收敛视图）
                let _bridged = self.pump_bridge();
                self.drain_acts();
                self.compose();
                if self.shot.is_some() {
                    self.shot_step(el);
                }
            }
            _ => {}
        }
        if self.force_exit {
            el.exit();
        }
    }
}

impl AppShell {
    fn on_key(&mut self, event: &winit::event::KeyEvent, el: &ActiveEventLoop) {
        let ctrl = self.modifiers.control_key();
        let shift = self.modifiers.shift_key();
        // overlay 打开时：Escape 收层/取消弹窗
        if let Key::Named(NamedKey::Escape) = &event.logical_key {
            match self.overlay.take() {
                Some(Overlay::Menu { app }) => app.unmount(),
                Some(Overlay::Dialog { mut app, .. }) => {
                    app.call_void("esc");
                    app.sync();
                    self.drain_acts();
                }
                None => {}
            }
            self.request_redraw();
            return;
        }
        // 全局快捷键（chrome/编辑器共用；与菜单 action 同通道）
        if ctrl {
            if let Key::Character(c) = &event.logical_key {
                let action = if c.eq_ignore_ascii_case("n") {
                    Some("file.new")
                } else if c.eq_ignore_ascii_case("o") {
                    Some("file.open")
                } else if c.eq_ignore_ascii_case("s") {
                    if shift {
                        Some("file.saveAs")
                    } else {
                        Some("file.save")
                    }
                } else if c.eq_ignore_ascii_case("z") && !shift {
                    Some("edit.undo")
                } else if c.eq_ignore_ascii_case("y")
                    || (c.eq_ignore_ascii_case("z") && shift)
                {
                    Some("edit.redo")
                } else if c.eq_ignore_ascii_case("c") {
                    Some("edit.copy")
                } else if c.eq_ignore_ascii_case("x") {
                    Some("edit.cut")
                } else if c.eq_ignore_ascii_case("v") {
                    Some("edit.paste")
                } else {
                    None
                };
                if let Some(action) = action {
                    let was_exit = action == "app.exit";
                    self.dispatch(action);
                    if was_exit && self.force_exit {
                        el.exit();
                    }
                    return;
                }
            }
        }
        // 编辑键（窗口 demo GuiState 口径；导航统一走 surface.move_caret_nav）
        let mut edited = false;
        match &event.logical_key {
            Key::Named(NamedKey::Backspace) => {
                if let Some(t) = self.tabs.get_mut(self.active) {
                    if t.surface.delete_backward_at_caret() {
                        t.dirty = true;
                        edited = true;
                    }
                }
            }
            Key::Named(NamedKey::Enter) => {
                if let Some(t) = self.tabs.get_mut(self.active) {
                    t.surface.replace_selection("\n");
                    t.dirty = true;
                    edited = true;
                }
            }
            Key::Named(NamedKey::ArrowLeft) => self.key_nav(Nav::Left),
            Key::Named(NamedKey::ArrowRight) => self.key_nav(Nav::Right),
            Key::Named(NamedKey::ArrowUp) => self.key_nav(Nav::Up),
            Key::Named(NamedKey::ArrowDown) => self.key_nav(Nav::Down),
            Key::Named(NamedKey::Home) => self.key_nav(Nav::Home),
            Key::Named(NamedKey::End) => self.key_nav(Nav::End),
            Key::Named(_) => {}
            _ => {
                if self.preedit.is_empty() {
                    if let Some(text) = &event.text {
                        if let Some(t) = self.tabs.get_mut(self.active) {
                            t.surface.replace_selection(text.as_str());
                            t.dirty = true;
                            edited = true;
                        }
                    }
                }
            }
        }
        if edited {
            self.sync_ime_area();
            self.clamp_scroll_to_caret();
            self.push_state();
            self.request_redraw();
        }
    }

    fn key_nav(&mut self, nav: Nav) {
        let extend = self.modifiers.shift_key();
        if let Some(t) = self.tabs.get_mut(self.active) {
            t.surface.move_caret_nav(nav, extend);
        }
        self.blink_epoch = Instant::now();
        self.clamp_scroll_to_caret();
        self.push_state();
        self.request_redraw();
    }

    fn on_mouse(&mut self, state: ElementState) {
        let (mx, my) = (self.mouse[0], self.mouse[1]);
        match state {
            ElementState::Pressed => {
                // 路由 1：overlay（全屏接层最高优先；Dialog 漏点吞掉不穿透）
                if let Some(overlay) = self.overlay.as_mut() {
                    let (app, is_menu) = match overlay {
                        Overlay::Menu { app } => (app, true),
                        Overlay::Dialog { app, .. } => (app, false),
                    };
                    let (w, h) = self
                        .renderer
                        .as_ref()
                        .map(|r| r.size())
                        .unwrap_or((0, 0));
                    let mut tree = app.tree().clone();
                    tree.resolve_native_styles(ThemeKind::Dark, w as f32, h as f32);
                    if let Some(layout) = VLayout::build(&tree, w as f32, h as f32) {
                        if let Some(hit) = layout.hit_test(&tree, mx, my) {
                            app.tap(hit);
                            app.sync();
                            self.drain_acts();
                            self.request_redraw();
                            return;
                        }
                    }
                    if !is_menu {
                        // 模态对话：接层漏点不穿透（防背后误编辑）
                        return;
                    }
                    // 菜单接层漏点（理论不可达——接层全屏可点）→ 收层继续
                    self.close_overlay();
                }
                // 路由 2：chrome（菜单标题/标签/关闭钮）
                if let Some(chrome) = self.chrome.as_mut() {
                    let (w, h) = self
                        .renderer
                        .as_ref()
                        .map(|r| r.size())
                        .unwrap_or((0, 0));
                    let mut tree = chrome.tree().clone();
                    tree.resolve_native_styles(ThemeKind::Dark, w as f32, h as f32);
                    if let Some(layout) = VLayout::build(&tree, w as f32, h as f32) {
                        if let Some(hit) = layout.hit_test(&tree, mx, my) {
                            chrome.tap(hit);
                            chrome.sync();
                            self.drain_acts();
                            self.request_redraw();
                            return;
                        }
                    }
                }
                // 路由 3：编辑器（滚动条 / 行号 / 正文）
                let Some(rect) = self.editor_rect() else { return };
                let [ex, ey, ew, eh] = rect;
                if mx < ex || my < ey || my > ey + eh {
                    return;
                }
                let pad = self.scale.pad();
                let track_x = ex + ew - crate::view::SCROLLBAR_W * self.scale.0 - 2.0;
                let (ty0, th) = (ey + pad, eh - 2.0 * pad);
                let content_h = self.content_height();
                let scroll_y = self
                    .tabs
                    .get(self.active)
                    .map(|t| t.scroll_y)
                    .unwrap_or(0.0);
                if mx >= track_x {
                    if let Some(sb) =
                        crate::view::scrollbar(track_x, ty0, th, content_h, eh, scroll_y)
                    {
                        let slack = 6.0;
                        if my >= sb.thumb_y - slack && my <= sb.thumb_y + sb.thumb_h + slack {
                            self.dragging_thumb = true;
                            self.thumb_geom = Some(sb);
                        } else {
                            let page = eh * 0.8;
                            let target = if my < sb.thumb_y {
                                scroll_y - page
                            } else {
                                scroll_y + page
                            };
                            if let Some(t) = self.tabs.get_mut(self.active) {
                                t.scroll_y = crate::view::clamp_scroll(target, eh, content_h);
                            }
                        }
                        self.request_redraw();
                    }
                    return;
                }
                let gutter_w = {
                    let nlines = self
                        .tabs
                        .get(self.active)
                        .map(|t| t.surface.line_count())
                        .unwrap_or(1);
                    let f = self.font.as_mut().expect("font ready");
                    crate::view::gutter_width(f, nlines + 1, self.scale.font_size(), pad)
                };
                if mx >= ex && mx < ex + gutter_w {
                    // 点击行号 = 光标到行首（Shift 扩选）
                    let lh = self.scale.line_h();
                    let total = self
                        .tabs
                        .get(self.active)
                        .map(|t| t.surface.line_count())
                        .unwrap_or(1);
                    let rel = my - (ey + pad) + scroll_y;
                    let line0 = if rel < 0.0 {
                        0
                    } else {
                        ((rel / lh).floor() as usize).min(total.saturating_sub(1))
                    };
                    let pos = Pos { line: line0 + 1, col: 1 };
                    if let Some(t) = self.tabs.get_mut(self.active) {
                        if self.modifiers.shift_key() {
                            let anchor = t.surface.caret();
                            t.surface.select(anchor, pos);
                        } else {
                            t.surface.set_caret(pos);
                        }
                    }
                    self.blink_epoch = Instant::now();
                    self.push_state();
                    self.request_redraw();
                } else if mx < track_x {
                    // 正文 = 光标落位 + 进入拖选
                    let c = self.hit_caret_at(mx, my);
                    if let Some(t) = self.tabs.get_mut(self.active) {
                        if self.modifiers.shift_key() {
                            let anchor = t.surface.caret();
                            t.surface.select(anchor, c);
                        } else {
                            t.surface.set_caret(c);
                        }
                    }
                    self.dragging_selection = true;
                    self.blink_epoch = Instant::now();
                    self.push_state();
                    self.request_redraw();
                }
            }
            ElementState::Released => {
                self.dragging_selection = false;
                self.dragging_thumb = false;
                self.thumb_geom = None;
            }
        }
    }

    // ---------- --shot-app 脚本 ----------

    fn shot_step(&mut self, el: &ActiveEventLoop) {
        let (step, dir) = match self.shot.as_ref() {
            Some(s) => (s.step, s.dir.clone()),
            None => return,
        };
        // compose 已完成，回读离屏
        let (rw, rh, data) = self
            .renderer
            .as_mut()
            .map(|r| {
                r.ensure_offscreen();
                let view = r.offscreen_view().clone();
                r.draw(&view);
                r.read_offscreen()
            })
            .unwrap_or((0, 0, Vec::new()));
        let name = match step {
            0 => "base",
            1 => "menu",
            2 => "dialog",
            3 => "dialog-hold",
            4 => "settings",
            5 => "settings-hold",
            6 => "find-frame",
            7 => "find",
            _ => "done",
        }
        .to_string();
        let path = format!("{}/app-{name}.bmp", dir.trim_end_matches('/'));
        write_bmp(&path, rw, rh, &data);
        let ok = self.shot_assert(&name, rw, rh, &data);
        if !ok {
            if let Some(shot) = self.shot.as_mut() {
                shot.failures.push(name.clone());
            }
        }
        println!(
            "shot-app: {name} saved={path} assert={}",
            if ok { "PASS" } else { "FAIL" }
        );
        // R1-F 诊断：base 帧后 dump 关键节点的 layout rect（三带几何真值）。
        // 像素目检只能看出「叠在一起」，rect 才能定位是谁的宽度/高度塌了。
        if step == 0 {
            if let (Some(chrome), Some(layout)) = (self.chrome.as_ref(), self.chrome_layout.as_ref())
            {
                println!("shot-app: layout_dump {}", chrome.layout_dump(layout));
                // 文本落点（R1-F：布局正确但文本糊成一团时，看 origin 判归属）
                if let Some(font) = self.font.as_mut() {
                    let p = crate::vline::paint::paint(chrome.tree(), layout, font);
                    let items: Vec<String> = p
                        .texts
                        .iter()
                        .take(28)
                        .map(|t| {
                            format!(
                                "'{}'@{:.0},{:.0}",
                                t.text.chars().take(16).collect::<String>(),
                                t.origin[0],
                                t.origin[1]
                            )
                        })
                        .collect();
                    println!("shot-app: text_dump {}", items.join(" | "));
                }
            }
        }
        let next = step + 1;
        if let Some(shot) = self.shot.as_mut() {
            shot.step = next;
        }
        match next {
            1 => {
                self.open_menu(0);
                self.request_redraw();
            }
            2 => {
                self.close_overlay();
                self.ask("shot", "这是一条冒烟确认消息。", false);
                self.request_redraw();
            }
            3 => {
                // R2：本步收弹窗 + 打开真实设置面板（App.vue v-if="ui.settingsOpen"）。
                //
                // 时序要害：compose() 跑在 shot_step() **之前**（RedrawRequested 顺序），
                // 且 bmp 在 shot_step 里回读→本步的改动映在**下一帧**。故 step3 的帧
                // 仍是弹窗画面（命名 "settings" 保留为过渡帧），step4 才是面板画面。
                //
                // probeUi 有返回值（'ok'/错误串）→ 用 call_str_ret_arg；用 call_str
                // （按 Undefined 接）会 FromJs panic（本轮实证）。
                self.close_overlay();
                if let Some(chrome) = self.chrome.as_mut() {
                    let r = chrome.call_str_ret_arg("probeUi", r#"["openSettings"]"#);
                    println!("shot-app: open_settings -> {r}");
                    let _ = chrome.sync();
                }
                self.request_redraw();
            }
            4 => {
                // 第 4 帧 = "settings"：设置面板画面。
                // 本步**不做状态变更**——shot_assert 用的是本帧缓冲，变更会与断言口径
                // 打架（R3 实证：step4 同时收面板导致该帧断言失败）。变更放下一步。
                self.request_redraw();
            }
            5 => {
                // 第 5 帧 = "settings-hold"（过渡）：本步收设置面板，
                // 映在下一帧。ui store 只有 openSettings 没有 closeSettings——
                // 直接赋属性（probeUi 对非函数成员走赋值分支）。
                if let Some(chrome) = self.chrome.as_mut() {
                    let _ = chrome.call_str_ret_arg("probeUi", r#"["settingsOpen",false]"#);
                }
                self.request_redraw();
            }
            6 => {
                // 第 6 帧 = "find-frame"（过渡）：本步打开真实查找面板，映在下一帧
                if let Some(chrome) = self.chrome.as_mut() {
                    let r = chrome.call_str_ret_arg("probeUi", r#"["openFindPanel"]"#);
                    println!("shot-app: open_find -> {r}");
                }
                self.request_redraw();
            }
            7 => {
                // 第 7 帧 = "find"：查找面板画面
                self.request_redraw();
            }
            _ => {
                let fails = self.shot.as_ref().map(|s| s.failures.len()).unwrap_or(0);
                let diag = self.chrome.as_ref().map(|c| c.diag()).unwrap_or_default();
                let odiag = match &self.overlay {
                    Some(Overlay::Dialog { app, .. }) => app.diag(),
                    _ => String::new(),
                };
                println!(
                    "shot-app: done fails={fails} chrome_diag={diag} overlay_diag={odiag} {}",
                    if fails == 0 {
                        "PASS(App 骨架四帧)"
                    } else {
                        "FAIL"
                    }
                );
                el.exit();
            }
        }
    }

    /// 帧像素断言（结构级：分带底色 / 弹出层 / 遮罩；阈值宽容防字形差）
    fn shot_assert(&self, name: &str, w: u32, h: u32, px: &[u8]) -> bool {
        if w == 0 || h == 0 {
            return false;
        }
        let at = |x: u32, y: u32| -> [u8; 3] {
            let i = ((y * w + x) * 4) as usize;
            [px[i], px[i + 1], px[i + 2]]
        };
        // chrome 分带取色：menubar/statusbar 底 ≈ #1e1e20（30,30,32）
        let band = at(w / 2, 4);
        let menubar_ok = (band[0] as i32 - 30).abs() <= 18 && (band[1] as i32 - 30).abs() <= 18;
        let b = at(w / 2, h - 6);
        let status_ok = (b[0] as i32 - 30).abs() <= 18 && (b[1] as i32 - 30).abs() <= 18;
        match name {
            "base" => {
                // menubar 带有文本（亮像素扫描，跨 DPI 兼容——文本笔画亮度 >140）
                let text_present = has_bright_pixel(px, w, 4, 100, 0, w / 2);
                menubar_ok && status_ok && text_present
            }
            "menu" => {
                // 弹出面板底色 #252528（37）在 menubar 下方出现
                let mut popup_hit = false;
                for y in 60..(h / 3) {
                    let p = at(w * 2 / 5, y);
                    if (p[0] as i32 - 37).abs() <= 10 && (p[1] as i32 - 37).abs() <= 10 {
                        popup_hit = true;
                        break;
                    }
                }
                menubar_ok && status_ok && popup_hit
            }
            "dialog" => {
                // 遮罩生效：弹窗卡片/按钮（亮色）出现在上半区
                let card = has_bright_pixel(px, w, h / 8, h * 3 / 8, w / 3, w * 2 / 3);
                menubar_ok && status_ok && card
            }
            "dialog-hold" => {
                // 过渡帧（弹窗画面）——不强制断言
                true
            }
            "settings" => {
                // 第 4 帧：真实设置面板（modal 卡片 surface 色 + 面板内文本）；
                // 且弹窗应已收起（下半区不再有亮色遮罩卡片）
                let mut card_hit = false;
                for y in (h / 6)..(h * 2 / 3) {
                    let p = at(w / 2, y);
                    if (p[0] as i32 - 37).abs() <= 12 && (p[1] as i32 - 37).abs() <= 12 {
                        card_hit = true;
                        break;
                    }
                }
                let text = has_bright_pixel(px, w, h / 5, h * 3 / 5, w / 3, w * 2 / 3);
                menubar_ok && status_ok && card_hit && text
            }
            "settings-hold" | "find-frame" => {
                // 过渡帧：不强制断言（画面处于两个面板交接的中间态）
                true
            }
            "find" => {
                // 第 7 帧：真实查找面板（IDEA 式浮层，锚定编辑区右上）。
                // 实测口径：面板起点 y≈50（titlebar 44 之下）、底色 #262628(38)。
                let mut card_hit = false;
                for y in 44..(h / 2) {
                    for x in (w / 2)..(w - 40) {
                        let p = at(x, y);
                        if (p[0] as i32 - 38).abs() <= 12 && (p[1] as i32 - 38).abs() <= 12 {
                            card_hit = true;
                            break;
                        }
                    }
                    if card_hit {
                        break;
                    }
                }
                let text = has_bright_pixel(px, w, 44, h / 3, w / 2, w - 40);
                menubar_ok && status_ok && card_hit && text
            }
            _ => true,
        }
    }
}

/// 区域内是否存在亮像素（文本笔画/亮色控件；阈值 140 容忍抗锯齿灰边）
fn has_bright_pixel(px: &[u8], w: u32, y0: u32, y1: u32, x0: u32, x1: u32) -> bool {
    for y in y0..y1.min(y0 + 400) {
        for x in x0..x1.min(x0 + 1200) {
            let i = ((y * w + x) * 4) as usize;
            if px[i] > 140 || px[i + 1] > 140 {
                return true;
            }
        }
    }
    false
}

/// --app / --shot-app 入口（独立线程调用：QuickJS 解析 ~178KB bundle 需 >1MB 栈）
pub fn run_app(shot_dir: Option<String>) {
    let mut app = AppShell::new(shot_dir);
    let event_loop = EventLoop::builder()
        .with_any_thread(true)
        .build()
        .expect("event loop");
    event_loop.run_app(&mut app).expect("run app");
}

/// R1-C：真实三件套 chrome 模式的 app 入口（--chrome-real）
pub fn run_app_real_chrome(shot_dir: Option<String>) {
    let mut app = AppShell::new(shot_dir).with_real_chrome();
    let event_loop = EventLoop::builder()
        .with_any_thread(true)
        .build()
        .expect("event loop");
    event_loop.run_app(&mut app).expect("run app");
}

/// R1-D/E：真实 App.vue 整壳模式的 app 入口（--app-full）
pub fn run_app_full(shot_dir: Option<String>) {
    let mut app = AppShell::new(shot_dir).with_app_full();
    let event_loop = EventLoop::builder()
        .with_any_thread(true)
        .build()
        .expect("event loop");
    event_loop.run_app(&mut app).expect("run app");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monarch_ext_table() {
        assert_eq!(monarch_name("rs"), Some("rust"));
        assert_eq!(monarch_name("MD"), Some("markdown"));
        assert_eq!(monarch_name("yml"), Some("yaml"));
        assert_eq!(monarch_name("exe"), None);
        assert_eq!(monarch_plugin("rust"), "crabpad-lang-code");
        assert_eq!(monarch_plugin("powershell"), "crabpad-lang-shell");
        assert_eq!(lang_display("rust"), "Rust");
    }

    #[test]
    fn menu_items_shapes() {
        for idx in 0..3 {
            let v = menu_items(idx);
            let arr = v.as_array().expect("array");
            assert!(!arr.is_empty());
            for it in arr {
                if it.get("sep").is_none() {
                    assert!(it["action"].as_str().is_some_and(|s| !s.is_empty()));
                    assert!(it["label"].as_str().is_some_and(|s| !s.is_empty()));
                }
            }
        }
    }

    /// 回归（弹层行丢失教训）：compose_layers 三层并入的槽位/绘制序映射——
    /// 编辑器层并入后 stage 必须推进，否则 overlay quads/texts 错位映射到
    /// 编辑器槽位（现场：菜单弹层七行只见一行）。
    #[test]
    fn compose_layers_order_mapping() {
        // chrome 层：2 quads + 2 texts（order 交替）
        let chrome = Painted {
            quads: vec![QuadInstance::solid(0.0, 0.0, 100.0, 30.0, [0.1; 4])],
            texts: vec![
                crate::vline::paint::TextDraw {
                    text: "文件".into(),
                    origin: [10.0, 5.0],
                    color: [1.0; 4],
                    font_size: 25.0,
                    line_height: 35.0,
                    bold: false,
                },
                crate::vline::paint::TextDraw {
                    text: "编辑".into(),
                    origin: [60.0, 5.0],
                    color: [1.0; 4],
                    font_size: 25.0,
                    line_height: 35.0,
                    bold: false,
                },
            ],
            order: vec![PaintOp::Quad(0), PaintOp::Text(0), PaintOp::Text(1)],
        };
        // 编辑器层：1 quad + 1 text（gutter）
        let plan = crate::surface::FramePlan {
            lines: vec![crate::surface::LineOwned {
                text: "hello".into(),
                origin: [20.0, 8.0],
                color: [1.0; 4],
                spans: Vec::new(),
                font_size: 30.0,
                line_height: 50.0,
            }],
            gutter: Vec::new(),
            bg: vec![QuadInstance::solid(0.0, 0.0, 40.0, 600.0, [0.2; 4])],
            first_line: 1,
            total_lines: 1,
        };
        // overlay：1 quad + 1 text
        let overlay = Painted {
            quads: vec![QuadInstance::solid(8.0, 56.0, 180.0, 200.0, [0.3; 4])],
            texts: vec![crate::vline::paint::TextDraw {
                text: "新建".into(),
                origin: [20.0, 70.0],
                color: [1.0; 4],
                font_size: 25.0,
                line_height: 35.0,
                bold: false,
            }],
            order: vec![PaintOp::Quad(0), PaintOp::Text(0)],
        };

        let (bg, specs, order) =
            compose_layers(&chrome, Some(&plan), Some(&overlay), [0.0, 30.0, 800.0, 600.0]);

        // 槽位：chrome 2 + editor 1 + overlay 1 = 4；quads：1+1+1 = 3
        assert_eq!(specs.len(), 4, "chrome2+editor1+overlay1");
        assert_eq!(bg.len(), 3);
        // 编辑器行平移到编辑区原点（y +30）
        assert_eq!(specs[2].origin, [20.0, 38.0]);
        // overlay 文本槽位 = chrome2 + editor1 = 3（stage 漏推时错位到 2）
        assert_eq!(specs[3].text, "新建");
        // 绘制序：chrome(Q0,T0,T1) → editor(Q1,T2) → overlay(Q2,T3)
        assert_eq!(
            order,
            vec![
                SceneDraw::Quad(0),
                SceneDraw::Text(0),
                SceneDraw::Text(1),
                SceneDraw::Quad(1),
                SceneDraw::Text(2),
                SceneDraw::Quad(2),
                SceneDraw::Text(3),
            ]
        );
    }

    /// 宿主服务层：open_path 编码探测/标题/复用标签 + save_active 原编码写回
    ///（headless——AppShell::new(None) 无窗口即可驱动会话层）。
    #[test]
    fn open_save_encoding_roundtrip() {
        let dir = std::env::temp_dir().join(format!("crabpad-app-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let gbk_path = dir.join("gbk.txt");
        let utf8_path = dir.join("utf8.md");
        std::fs::write(&gbk_path, appio::save_encode("中文内容
第二行", "GBK")).unwrap();
        std::fs::write(&utf8_path, "# 标题

正文 UTF-8".as_bytes()).unwrap();

        let mut app = AppShell::new(None);
        app.open_path(&gbk_path).expect("open gbk");
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(app.tabs[0].encoding, "GBK");
        assert_eq!(app.tabs[0].title(), "gbk.txt");
        assert_eq!(app.tabs[0].ext(), "txt");
        assert!(!app.tabs[0].dirty);
        assert_eq!(app.tabs[0].surface.text(), "中文内容
第二行");
        assert_eq!(app.active, 0);

        app.open_path(&utf8_path).expect("open utf8");
        assert_eq!(app.tabs.len(), 2);
        assert_eq!(app.active, 1);
        assert_eq!(app.tabs[1].encoding, "UTF-8");

        // 同路径重开 = 复用标签（不新增）
        app.open_path(&utf8_path).expect("reopen utf8");
        assert_eq!(app.tabs.len(), 2);

        // 编辑置脏 + 保存原编码写回（GBK 不转码）
        app.tabs[0].surface.replace_selection("追加");
        app.tabs[0].dirty = true;
        app.active = 0;
        app.save_active().expect("save");
        let (text, enc) = appio::detect_and_decode(&std::fs::read(&gbk_path).unwrap());
        assert_eq!(enc, "GBK");
        assert!(text.contains("追加"), "text={text}");
        assert!(!app.tabs[0].dirty);

        // 关闭全部标签 → 自动补空白标签
        let id_gbk = app.tabs.iter().find(|t| t.path == Some(gbk_path.clone())).map(|t| t.id).unwrap();
        let id_utf8 = app.tabs.iter().find(|t| t.path == Some(utf8_path.clone())).map(|t| t.id).unwrap();
        app.close_tab(id_utf8);
        app.close_tab(id_gbk);
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(app.tabs[0].title(), "未命名");

        std::fs::remove_dir_all(&dir).ok();
    }

    // ---------- 桥通道集成（R1：真实 bundle × AppShell::bridge_command） ----------

    /// 宿主侧桥命令直调（不经窗口——bridge_command 是纯宿主逻辑）
    fn bridge_cmd(app: &mut AppShell, raw: &str) -> Option<String> {
        match app.bridge_command(raw) {
            BridgeOutcome::Reply(s) => Some(s),
            BridgeOutcome::Silent => None,
        }
    }

    /// ready → init 握手（前端 Init 后的第一条消息）
    #[test]
    fn bridge_ready_replies_init() {
        let mut app = AppShell::new(None);
        let r = bridge_cmd(&mut app, r#"{"t":"ready"}"#).expect("ready 应回包");
        assert_eq!(r, r#"{"t":"init","ok":true}"#);
    }

    /// fileOpen（带 path）→ 开标签且状态推进；宿主不再回包（前端靠 setProps 收敛）
    #[test]
    fn bridge_file_open_with_path_opens_tab() {
        let dir = std::env::temp_dir().join(format!("crabpad-br-open-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("hello.txt");
        std::fs::write(&p, "桥通道内容").unwrap();

        let mut app = AppShell::new(None);
        let raw = serde_json::json!({ "t": "fileOpen", "path": p.to_string_lossy() }).to_string();
        let r = bridge_cmd(&mut app, &raw);
        assert!(r.is_none(), "成功打开不回包（老架构语义）");
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(app.tabs[0].title(), "hello.txt");
        assert_eq!(app.tabs[0].surface.text(), "桥通道内容");
        assert!(!app.tabs[0].dirty);

        std::fs::remove_dir_all(&dir).ok();
    }

    /// fileOpen 打开不存在的文件 → fileIOError（不 panic、标签数不变）
    #[test]
    fn bridge_file_open_missing_reports_error() {
        let mut app = AppShell::new(None);
        let before = app.tabs.len();
        let r = bridge_cmd(
            &mut app,
            r#"{"t":"fileOpen","path":"C:\\__crabpad_no_such_file__.txt"}"#,
        )
        .expect("应回 fileIOError");
        assert!(r.contains("fileIOError"), "r={r}");
        assert!(r.contains("\"op\":\"open\""), "r={r}");
        assert_eq!(app.tabs.len(), before, "失败不应新增标签");
    }

    /// fileSave 全链路：写盘 + 清脏 + 回 fileSaved（前端按 path 对账）
    #[test]
    fn bridge_file_save_writes_and_clears_dirty() {
        let dir = std::env::temp_dir().join(format!("crabpad-br-save-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("out.txt");

        let mut app = AppShell::new(None);
        // 先开个未保存标签，模拟前端编辑后保存
        app.new_tab();
        let raw = serde_json::json!({
            "t": "fileSave",
            "path": p.to_string_lossy(),
            "text": "保存的正文",
            "encoding": "UTF-8",
        })
        .to_string();
        let r = bridge_cmd(&mut app, &raw).expect("应回 fileSaved");
        assert!(r.contains("fileSaved"), "r={r}");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "保存的正文");
        // 盘上应为无 BOM 的纯 UTF-8（血训：无 BOM 文件保存不得被塞 BOM）
        let bytes = std::fs::read(&p).unwrap();
        assert!(!bytes.starts_with(&[0xEF, 0xBB, 0xBF]), "不应写入 BOM");

        std::fs::remove_dir_all(&dir).ok();
    }

    /// fileSave 显式 bom=true → 写 BOM 头（BOM 可见可控语义）
    #[test]
    fn bridge_file_save_with_explicit_bom_writes_header() {
        let dir = std::env::temp_dir().join(format!("crabpad-br-bom-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("bom.txt");

        let mut app = AppShell::new(None);
        let raw = serde_json::json!({
            "t": "fileSave",
            "path": p.to_string_lossy(),
            "text": "带 BOM",
            "encoding": "UTF-8",
            "bom": true,
        })
        .to_string();
        let _ = bridge_cmd(&mut app, &raw).expect("应回包");
        let bytes = std::fs::read(&p).unwrap();
        assert!(bytes.starts_with(&[0xEF, 0xBB, 0xBF]), "应写入 BOM");
        // 且回读探测必须仍识别为 UTF-8 BOM（round-trip 一致）
        let (text, enc) = appio::detect_and_decode(&bytes);
        assert_eq!(enc, "UTF-8 BOM");
        assert_eq!(text, "带 BOM");

        std::fs::remove_dir_all(&dir).ok();
    }

    /// fileSave 缺 path → fileSaveMissing（前端确认后带 force 重发）
    #[test]
    fn bridge_file_save_without_path_reports_missing() {
        let mut app = AppShell::new(None);
        let r = bridge_cmd(&mut app, r#"{"t":"fileSave","path":"","text":"x"}"#)
            .expect("应回 fileSaveMissing");
        assert!(r.contains("fileSaveMissing"), "r={r}");
    }

    /// settingsPut → settingsGet 往返（宿主权威，值不丢失）
    #[test]
    fn bridge_settings_put_get_roundtrip() {
        let mut app = AppShell::new(None);
        let put = r#"{"t":"settingsPut","editor":{"fontSize":18,"theme":"green"}}"#;
        let r = bridge_cmd(&mut app, put).expect("settingsPut 应回 settingsLoaded");
        assert!(r.contains("settingsLoaded"), "r={r}");
        let r2 = bridge_cmd(&mut app, r#"{"t":"settingsGet"}"#).expect("settingsGet 应回包");
        assert!(r2.contains("\"fontSize\":18"), "r={r2}");
        assert!(r2.contains("\"theme\":\"green\""), "r={r2}");
    }

    /// 未知命令静默忽略（白名单外语义；不得 panic——JS 新增命令不打死宿主）
    #[test]
    fn bridge_unknown_command_is_silent() {
        let mut app = AppShell::new(None);
        assert!(bridge_cmd(&mut app, r#"{"t":"definitelyNotACommand"}"#).is_none());
        assert!(bridge_cmd(&mut app, r#"{"noT":1}"#).is_none());
        assert!(bridge_cmd(&mut app, "not json at all").is_none());
    }

    /// sessionSave 落暂存且不回包（fire-and-forget；老架构不回包）
    #[test]
    fn bridge_session_save_is_fire_and_forget() {
        let mut app = AppShell::new(None);
        let raw = r#"{"t":"sessionSave","tabs":[{"path":"C:\\a.txt","dirty":false}],"active":0}"#;
        assert!(bridge_cmd(&mut app, raw).is_none(), "不应回包");
        assert!(app.pending_session.is_some(), "应暂存快照");
    }

    /// recentFiles 回空表（R1 占位；R3 接真实存储）
    #[test]
    fn bridge_recent_files_replies_empty_list() {
        let mut app = AppShell::new(None);
        let r = bridge_cmd(&mut app, r#"{"t":"recentFiles"}"#).expect("应回包");
        assert!(r.contains("recentFiles"), "r={r}");
        assert!(r.contains("\"files\":[]"), "r={r}");
    }

    /// **端到端**：真实 app-bundle 经 chrome.webview.postMessage 发出的命令，
    /// 能被 AppShell 的桥泵取出并处理，回包经 push_host 落到 JS 监听器。
    ///
    /// 这是 R1 的核心验收——不是「两侧各自单测绿」，而是**真产物 × 真链路**往返
    /// （血训：单端补字段/镜像端漏透传，两端单测都绿仍全绿，只有真链路能暴露）。
    #[test]
    fn bridge_end_to_end_real_bundle_roundtrip() {
        let bundle = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("app-bundle.cjs");
        assert!(bundle.exists(), "app-bundle.cjs 缺失（先跑 node tools/build-ui.cjs）");
        let mut chrome = VlineApp::new(&bundle);

        // JS 侧：装监听器（收宿主回包）+ 经真实 shim 发一条桥命令
        //（模拟组件调 sendReady；不走 call_str——pushHost 有返回值不是 void 面）
        {
            let host = chrome.host_mut_for_test();
            host.ctx.with(|ctx| {
                let _ = ctx.eval::<(), _>(
                    "globalThis.__recv = [];\
                     chrome.webview.addEventListener('message', function (ev) { __recv.push(ev.data) });\
                     chrome.webview.postMessage({t:'ready'});"
                        .as_bytes()
                        .to_vec(),
                );
            });
        }

        // 宿主侧：泵桥 → 处理 ready → 回 init → 派发给 JS
        let msgs = chrome.take_outbound();
        assert_eq!(msgs.len(), 1, "应取到 1 条出站消息: {msgs:?}");
        assert!(msgs[0].contains("\"t\":\"ready\""), "msg={}", msgs[0]);

        let mut app = AppShell::new(None);
        let reply = bridge_cmd(&mut app, &msgs[0]).expect("ready 应回 init");
        let fired = chrome.push_host(&reply);
        assert_eq!(fired, 1, "回包应派发到 JS 监听器");

        // JS 侧确认真的收到了（对象形态）
        let seen: String = {
            let host = chrome.host_mut_for_test();
            host.ctx.with(|ctx| {
                ctx.eval::<String, _>(
                    "JSON.stringify(__recv)".as_bytes().to_vec(),
                )
                .unwrap_or_default()
            })
        };
        assert!(seen.contains("\"t\":\"init\""), "JS 应收到 init: {seen}");
        assert!(seen.contains("\"ok\":true"), "JS 应收到 ok:true: {seen}");
    }
}

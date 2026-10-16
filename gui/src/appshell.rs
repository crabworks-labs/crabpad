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
use crate::appstore::AppStore;
use crate::edit::doc::{EditorKernelDoc, Pos};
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
    /// A.18 大文件窗口模式：`Some(total_lines)` = 本标签 surface 只持有**当前窗口**，
    /// 文件真行数在此。此类标签**禁止 fileSave 落盘**（宿主只有一窗文本，
    /// 落盘会截断文件——老架构 Ctrl+S 在大文件标签上就有这个隐患，本实现不复制）。
    large_total_lines: Option<usize>,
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
    /// 回多条（顺序投递）：ready → init + sessionRestore + recoveryCandidates 同族
    Replies(Vec<String>),
    /// 无回包（fire-and-forget 命令，如 sessionSave）
    Silent,
    /// 已交给后台线程，回包稍后经事件循环唤醒投递（A.14）
    Deferred,
}

// ───────────────────────── A.14 后台线程 → UI 线程回包 ─────────────────────────
//
// 老架构 2026-09-15「编辑器域命令后台化」用 `spawn_bg(name, work)` + `post_to_ui`
// 队列把 13 条同步命令移出 UI 消息循环线程（否则搜大仓/弹对话框会卡消息泵）。
// 新架构此前没有对应物，A.12/A.13 的跨文件查找替换只能同步跑在 UI 线程并用时间闸
// 兜底（会冻 UI ~1.5s，且 `searchCancel` 结构上不可能生效——扫描期间 UI 线程收不到
// 取消消息）。本轮补上：
//
//   后台线程 ──push──> BG_OUTBOX ──send_event 唤醒──> user_event 在 UI 线程 drain
//                                                        └─> chrome.push_host(js)
//
// 设计要点：**事件只当唤醒提示，出站消息以 BG_OUTBOX 为准**（即使 proxy 未建、
// 事件被合并、或单测路径没有事件循环，下一次 pump_bridge 仍会把消息捞出来投递，
// 不会丢包）。同理 `spawn_bg` 无 proxy 时不静默丢弃工作结果。

/// 唤醒事件（载荷留在 outbox，事件本身只负责把事件循环叫醒）
#[derive(Debug, Clone, Copy)]
pub enum BgEvent {
    Wake,
}

static BG_PROXY: std::sync::Mutex<Option<winit::event_loop::EventLoopProxy<BgEvent>>> =
    std::sync::Mutex::new(None);
/// 后台线程产出的出站消息（UI 线程 drain 后经 chrome.push_host 投给 JS）
static BG_OUTBOX: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
/// 在途**大文件流式查找**的活动序号（老架构 `main.rs` 的 `SEARCH_SEQ`）：
/// `searchFile` 登记 seq，每个事件先比「是否仍为活动查询」，`searchCancel` 置 0
/// 使一切在途查询失效（旧查询在下一个检查点静默退出、**不回任何包**）。
/// 注意：老架构的 `searchCancel` **只**作用于这里，不作用于 searchInFiles
/// （`host::search_in_files` 签名里没有取消位）——A.14 曾把它接到 searchInFiles 上，
/// A.15 已纠偏。
static SEARCH_SEQ: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
/// 诊断自检一次性开关（`CRABPAD_DIAG_BG_SEARCH=<目录>`）
static DIAG_BG_DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A.15：`CRABPAD_DIAG_BG_SEARCHFILE=<文件>` 的一次性开关（多包投递自检）
static DIAG_BG_SF_DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 入口点在 `run_app*` 里建好事件循环后登记（进程级单例）。
pub fn set_bg_proxy(proxy: winit::event_loop::EventLoopProxy<BgEvent>) {
    if let Ok(mut g) = BG_PROXY.lock() {
        *g = Some(proxy);
    }
}

/// 后台执行 + 回包投递。`work` 在独立命名线程里跑，产出文本入 outbox 并唤醒事件循环。
/// 无事件循环（单测）时同步执行——结果仍入 outbox，可由 `drain_bg_outbox` 取出。
/// 入 outbox。空串是「本次工作已用 `post_to_ui` 逐条投递完毕」的哨兵，不入队
/// （事件型命令如 searchFile 会先投递若干 progress/批次，最后无独立终包）。
fn bg_enqueue(s: String) {
    if s.is_empty() {
        return;
    }
    if let Ok(mut q) = BG_OUTBOX.lock() {
        q.push(s);
    }
}

/// 后台线程向 UI 线程投递**一条**出站消息（老架构 `post_to_ui` 同名能力）。
/// 事件型命令在工作闭包内直接调用它上送中间消息（如 searchFile 的进度与命中批次）。
pub fn post_to_ui(msg: String) {
    if msg.is_empty() {
        return;
    }
    bg_enqueue(msg);
    let wake = BG_PROXY.lock().ok().and_then(|g| g.clone());
    if let Some(p) = wake {
        let _ = p.send_event(BgEvent::Wake);
    }
}

pub fn spawn_bg<F>(name: &str, work: F) -> bool
where
    F: FnOnce() -> String + Send + 'static,
{
    let proxy = BG_PROXY.lock().ok().and_then(|g| g.clone());
    let diag = std::env::var("CRABPAD_DIAG_BRIDGE").is_ok();
    let Some(p) = proxy else {
        if diag {
            println!("diag-bg: 无事件循环 → 同步执行[{name}]（单测路径）");
        }
        bg_enqueue(work());
        return false;
    };
    // work 先进槽：`Builder::spawn` 在启动失败时会**吞掉**闭包，放槽里才能在
    // 失败路径把它取回来同步跑（宁可慢，也不能丢命令）。
    let slot = std::sync::Arc::new(std::sync::Mutex::new(Some(work)));
    let slot_thread = slot.clone();
    let owned = name.to_string();
    let spawned = std::thread::Builder::new()
        .name(owned.clone())
        .spawn(move || {
            let job = slot_thread.lock().ok().and_then(|mut g| g.take());
            let Some(job) = job else { return };
            let out = job();
            let n = out.len();
            bg_enqueue(out);
            if diag {
                println!("diag-bg: 线程[{owned}] 产出 {n} 字节 → 入 outbox + 唤醒事件循环");
            }
            let _ = p.send_event(BgEvent::Wake);
        });
    match spawned {
        Ok(_) => true,
        Err(e) => {
            if diag {
                println!("diag-bg: 线程[{name}] 启动失败 {e} → 退化同步");
            }
            let job = slot.lock().ok().and_then(|mut g| g.take());
            if let Some(job) = job {
                bg_enqueue(job());
            }
            false
        }
    }
}

/// 取出（并清空）后台待投递消息。
fn drain_bg_outbox() -> Vec<String> {
    BG_OUTBOX
        .lock()
        .map(|mut q| std::mem::take(&mut *q))
        .unwrap_or_default()
}

/// A.18：后台回包投递的**宿主侧前处理**——`linesRead` 到达时把该窗口装进对应大文件
/// 标签的 `EditorSurface`（宿主编辑视口与前端 model 共用同一份 rope，A.17），
/// 再把消息投给 JS。
///
/// 为什么放在投递点而不是 readLines 臂里：`readLines` 走 `spawn_bg`（后台线程），
/// 而 `EditorSurface` 归 UI 线程所有；回包在此处回到 UI 线程，是唯一的合法时机。
fn deliver_bg(app: &mut AppShell) -> usize {
    let Some(chrome) = app.chrome.as_mut() else {
        return 0;
    };
    let msgs = drain_bg_outbox();
    let mut n = 0usize;
    for m in &msgs {
        // linesRead → 装窗（仅大文件标签；普通标签收到属异常，忽略）
        apply_lines_read(&mut app.tabs, m);
        chrome.push_host(m);
        n += 1;
    }
    n
}

/// 把一条 `linesRead` 出站包装进对应大文件标签的 `EditorSurface`（纯数据变换，
/// 独立成函数以便单测直接覆盖分支——`deliver_bg` 需要 chrome，单测构造不了）。
///
/// 返回是否真的装了窗（诊断/测试用）。
fn apply_lines_read(tabs: &mut [DocTab], msg: &str) -> bool {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(msg) else {
        return false;
    };
    if v["t"].as_str() != Some("linesRead") {
        return false;
    }
    let path = v["path"].as_str().unwrap_or("");
    let start = v["startLine"].as_u64().unwrap_or(1) as usize;
    let total = v["totalLines"].as_u64().unwrap_or(0) as usize;
    let text = v["text"].as_str().unwrap_or("");
    let Some(tab) = tabs.iter_mut().find(|t| {
        t.path
            .as_deref()
            .map(|p| p.to_string_lossy() == path)
            .unwrap_or(false)
    }) else {
        return false;
    };
    // 只对大文件标签装窗：普通标签的模型是全文，装窗会把文档替换成 500 行
    if tab.large_total_lines.is_none() {
        return false;
    }
    tab.surface.set_window(start, total, text);
    tab.large_total_lines = Some(total.max(1));
    true
}

/// 诊断自检：`CRABPAD_DIAG_BG_SEARCH=<目录>` 时，往真实桥入口发一条 searchInFiles，
/// 走「后台线程 → 唤醒 → user_event → push_host」全链路并把每一步留痕。
fn maybe_diag_bg_search(app: &mut AppShell, root: &str) {
    use std::sync::atomic::Ordering;
    if DIAG_BG_DONE.swap(true, Ordering::SeqCst) {
        return;
    }
    let payload = serde_json::json!({
        "t": "searchInFiles",
        "root": root,
        "pattern": "CrabPad",
        "caseSensitive": false,
        "wholeWord": false,
        "filters": [],
    })
    .to_string();
    println!("diag-bg: 自检派发 searchInFiles(root={root}) 到桥入口");
    let out = app.bridge_command(&payload);
    println!(
        "diag-bg: 桥入口返回 {}",
        match out {
            BridgeOutcome::Deferred => "Deferred（已交后台）".to_string(),
            BridgeOutcome::Silent => "Silent".to_string(),
            BridgeOutcome::Reply(_) => "Reply（同步回包）".to_string(),
            BridgeOutcome::Replies(v) => format!("Replies({})", v.len()),
        }
    );
}

/// A.15 诊断自检：`CRABPAD_DIAG_BG_SEARCHFILE=<文件路径>` 时，往真实桥入口发一条
/// `searchFile`，验证**多包**后台投递全链路（`post_to_ui` × N → 唤醒 → user_event
/// → 逐条 push_host）。A.14 自检只覆盖单包（searchInFiles 只回一条），本轮新增的
/// 进度/命中批次是「一次工作产出多条消息」，必须单独实证——否则「outbox 逐条投递」
/// 这条不变式就只在单测同步兜底路径上被验证过。
/// 命中用 `CrabPad`（与 A.14 自检同一关键词，便于对照）。
fn maybe_diag_bg_searchfile(app: &mut AppShell, path: &str) {
    use std::sync::atomic::Ordering;
    if DIAG_BG_SF_DONE.swap(true, Ordering::SeqCst) {
        return;
    }
    let payload = serde_json::json!({
        "t": "searchFile",
        "seq": 99,
        "path": path,
        "encoding": "UTF-8",
        "conditions": [{ "connector": null, "rule": "contains", "text": "CrabPad", "caseSensitive": false }],
    })
    .to_string();
    println!("diag-bg-sf: 自检派发 searchFile(path={path}) 到桥入口（多包投递）");
    let out = app.bridge_command(&payload);
    println!(
        "diag-bg-sf: 桥入口返回 {}",
        match out {
            BridgeOutcome::Deferred => "Deferred（已交后台，回包经 post_to_ui 逐条投递）".to_string(),
            BridgeOutcome::Silent => "Silent（conditions 非法被丢弃）".to_string(),
            BridgeOutcome::Reply(_) => "Reply（同步回包）".to_string(),
            BridgeOutcome::Replies(v) => format!("Replies({})", v.len()),
        }
    );
}

/// A.16 自检：**「打开文件 → 前端标签」链路是否接通**——对照宿主 `self.tabs` 与
/// 真实前端 store（`VLINE.probeStore`，app-full-entry.js 暴露的真实 store 面）。
///
/// 动机（读码推出的疑点，用实测裁决）：`app-full-entry.js:172-175` 的 `setProps`
/// 是**空实现**，注释写「App.vue 不需要宿主 props（状态全走真实 store + 桥协议）」；
/// 而宿主 `push_state()` 只发 `setProps`，`open_path()`/`fileOpen` 臂**不发**
/// `fileOpened`。若两者都成立，前端 store 的标签数会恒为 0 —— 即宿主 `EditorSurface`
/// 在画文件内容，但真实外壳（标签栏/状态栏/查找面板）不知道有文件被打开。
/// 本钩子只查不改（probeStore 是只读查询），零行为改动。
fn maybe_diag_store(app: &mut AppShell) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static DIAG_STORE_DONE: AtomicBool = AtomicBool::new(false);
    if std::env::var("CRABPAD_DIAG_STORE").is_err() || DIAG_STORE_DONE.swap(true, Ordering::SeqCst) {
        return;
    }
    let host_n = app.tabs.len();
    let host_path = app
        .tabs
        .get(app.active)
        .and_then(|t| t.path.as_ref())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "-".into());
    let host_lines = app
        .tabs
        .get(app.active)
        .map(|t| t.surface.line_count())
        .unwrap_or(0);
    let (count, paths, active) = match app.chrome.as_mut() {
        Some(c) => (
            c.call_str_ret_arg("probeStore", "count"),
            c.call_str_ret_arg("probeStore", "paths"),
            c.call_str_ret_arg("probeStore", "active"),
        ),
        None => (
            "(无 chrome)".to_string(),
            "(无 chrome)".to_string(),
            "(无 chrome)".to_string(),
        ),
    };
    println!("diag-store: 宿主 tabs={host_n} active_path={host_path} 宿主行数={host_lines}");
    println!("diag-store: 前端 store count={count} paths={paths} active={active}");
}

/// A.17 自检：**前端 model 与宿主编辑视口是否共用同一份 rope**（单一文本权威）。
///
/// 四步实证（缺任一步都不足以证明「同一份」）：
/// 1. 基线：前端 `model.getValue()` 与宿主 `surface.text()` 一致；
/// 2. 宿主写：宿主侧插入文本 → 前端读到的**立刻**变化（不是靠回包/同步）；
/// 3. 前端写：前端 `model.setValue()` → 宿主 `surface.text()` 立刻变化；
/// 4. 反证：若两者各持一份 rope，第 2/3 步必失败（本钩子就是为抓住这一点）。
///
/// 只查不改：第 2/3 步的写入在自检结束后**还原**为基线文本。
fn maybe_diag_rope(app: &mut AppShell) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static DIAG_ROPE_DONE: AtomicBool = AtomicBool::new(false);
    if std::env::var("CRABPAD_DIAG_ROPE").is_err() || DIAG_ROPE_DONE.swap(true, Ordering::SeqCst) {
        return;
    }
    let Some(tab) = app.tabs.get(app.active) else {
        println!("diag-rope: 无活动标签");
        return;
    };
    let path = tab
        .path
        .as_ref()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "-".into());
    let host_before = tab.surface.text();
    let uris = match app.chrome.as_mut() {
        Some(c) => c.call_str_ret_arg("probeStore", "tabUris"),
        None => "(无 chrome)".to_string(),
    };
    let front_before = {
        let payload = serde_json::json!({ "path": path }).to_string();
        match app.chrome.as_mut() {
            Some(c) => c.call_str_ret_arg("probeTextOfPath", &payload),
            None => "(无 chrome)".to_string(),
        }
    };
    let registered = match app.chrome.as_ref() {
        Some(c) => c.kernel().borrow().registered_count(),
        None => 0,
    };
    println!("diag-rope: path={path} 登记数={registered}");
    println!("diag-rope: 前端标签 {uris}");
    println!(
        "diag-rope: 基线一致={} (宿主 {} 字符 / 前端 {} 字符)",
        host_before == front_before,
        host_before.chars().count(),
        front_before.chars().count()
    );

    // 步骤 2：宿主写 → 前端读（标记 A）
    const MARK_HOST: &str = "ZZHOSTWRITE";
    if let Some(t) = app.tabs.get_mut(app.active) {
        t.surface.set_caret(crate::edit::doc::Pos { line: 1, col: 1 });
        t.surface.insert_at_caret(MARK_HOST);
    }
    let payload = serde_json::json!({ "path": path }).to_string();
    let after_host_write = match app.chrome.as_mut() {
        Some(c) => c.call_str_ret_arg("probeTextOfPath", &payload),
        None => String::new(),
    };
    println!(
        "diag-rope: 宿主写后 前端可见={} 前端前缀={:?}",
        after_host_write.starts_with(MARK_HOST),
        after_host_write.chars().take(24).collect::<String>()
    );

    // 步骤 3：前端写 → 宿主读（标记 B，与 A 不同 → 不会把步骤 2 的结果误当证据）
    const MARK_FRONT: &str = "ZZFRONTWRITE";
    let wpayload = serde_json::json!({
        "op": "setValue",
        "text": format!("{MARK_FRONT}{host_before}"),
        "path": path
    })
    .to_string();
    let w = match app.chrome.as_mut() {
        Some(c) => c.call_str_ret_arg("probeWrite", &wpayload),
        None => "(无 chrome)".to_string(),
    };
    let host_after_front = app.tabs[app.active].surface.text();
    println!(
        "diag-rope: 前端写({w}) 宿主可见={} 宿主前缀={:?}",
        host_after_front.starts_with(MARK_FRONT),
        host_after_front.chars().take(24).collect::<String>()
    );
    println!(
        "diag-rope: 结论 同一份 rope={}",
        after_host_write.starts_with(MARK_HOST) && host_after_front.starts_with(MARK_FRONT)
    );

    // 还原基线（自检不改用户文档）
    if let Some(t) = app.tabs.get_mut(app.active) {
        let d = t.surface.doc_handle();
        let mut d = d.borrow_mut();
        let len = d.len_chars();
        if len > 0 {
            d.remove(0..len);
        }
        if !host_before.is_empty() {
            d.insert(0, &host_before);
        }
    }
    let restored = app.tabs[app.active].surface.text() == host_before;
    println!("diag-rope: 已还原基线={restored}");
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

/// 宿主「纯文本识别名」——**逐字照抄老 `lang.rs::Format::name` 的五个值**
/// （Plain/Markdown/Json/Log/Sql，见 src/lang.rs:126-149）。
///
/// 为什么不用本文件的 `lang_display`（那套按 monarch 名给 Rust/XML/YAML…）：
/// 前端 `ui/src/stores/documents.ts:200-206` 的语义是「宿主只报『纯文本』时，
/// 用**插件语言名**升级状态栏显示」。若宿主对 .rs/.xml 直接报 "Rust"/"XML"，
/// 前端就不再走插件专名分支（老架构里这些正是靠「纯文本」升级出来的），
/// 显示名会与老版漂移。故此处严格复刻老口径。
pub(crate) fn file_format_display(ext: &str) -> &'static str {
    match ext.to_ascii_lowercase().as_str() {
        "md" | "markdown" => "Markdown",
        "json" | "jsonc" => "JSON",
        "log" => "Log",
        "sql" => "SQL",
        _ => "纯文本",
    }
}

/// 文件打开出站（老 `src/bridge.rs::outbound_file_opened` 同线形）。
///
/// A.16：真实前端 store（标签栏/状态栏/会话快照）`只`认这条消息——
/// `open_path` 此前只更新宿主自身 `tabs`/`EditorSurface` 并调 `push_state()`，
/// 而 app-full 的 `setProps` 是空实现（gui/app-full-entry.js:172-175），
/// 故前端始终不知道有文件被打开（实测：宿主 tabs=2 而前端 store count=0）。
fn outbound_file_opened(path: &str, text: &str, encoding: &str, format: &str, bom: bool) -> String {
    serde_json::json!({
        "t": "fileOpened",
        "path": path,
        "text": text,
        "encoding": encoding,
        "format": format,
        "bom": bom,
    })
    .to_string()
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

/// 新架构零音频栈：录音/采集类命令的如实失败文案（老架构 `start_capture` Err 同路径）。
/// 有意写进回包 error 字段（不静默丢包）——老架构这几条命令恒有回包，前端在对账。
const MEETING_NO_AUDIO: &str = "本构建未包含录音组件（新架构无音频采集栈）";

/// 新架构零 ASR 栈：段级重转/重转类命令的失败文案（**逐字沿用老架构 `http.rs`
/// `asr_transcribe` 未配置态文案**，与老架构未配置同一条失败路径）
const MEETING_NO_ASR: &str = "ASR 未配置（设置 → 会议纪要，填写服务地址与密钥）";

/// 新架构零 LLM 调用面：总结/段级翻译的失败文案（**逐字沿用老架构 `http.rs`
/// `llm_summarize`/`llm_translate` 未配置态文案**）
const MEETING_NO_LLM: &str = "LLM 未配置（设置 → 会议纪要，填写服务地址与模型名）";

/// 会议录音合并并发门控（老 `MEETING_AUDIO_MERGE_BUSY` 同语义：同会话同时只跑一个）
static MEETING_MERGE_BUSY: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// 纪要生成并发门控（老 `MEETING_SUMMARY_BUSY` 同语义：受理 ≠ 完成）
static MEETING_SUMMARY_BUSY: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// 入站会议 id 解析（老 `bridge.rs::parse_meeting_id` 同口径：trim + 非空 + 长度上限
/// + 拒路径分隔符与 `..`）。非法 = 整条命令静默丢弃（与老架构 parse_inbound 失败同语义）
fn meeting_inbound_id(v: &serde_json::Value) -> Option<String> {
    let id = v
        .get("meetingId")
        .and_then(serde_json::Value::as_str)?
        .trim();
    if id.is_empty()
        || id.chars().count() > crate::meeting::MEETING_ID_MAX
        || id.contains(['/', '\\'])
        || id.contains("..")
    {
        return None;
    }
    Some(id.to_string())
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
    /// 最近一次 sessionSave 原文（诊断留痕；真实落盘见 store/session.json）
    pending_session: Option<String>,
    /// R4：应用数据根持久化（settings.json / session.json / backup\ / 最近工作区）
    store: AppStore,
    /// R4：当前工作区根（工作区侧栏 WorkspacePane 的数据源；None = 未打开）
    workspace_root: Option<String>,
    // —— A.21 会议域（老架构 meeting.rs / meeting_host.rs 的非音频切面移植）——
    /// 会议模式开关（meetingModeOn / meetingModeOff）
    meeting_mode: bool,
    /// 当前打开的会议会话（None = 无会话；状态机与回包快照的权威源）
    meeting: Option<crate::meeting::MeetingSession>,
    /// 当前会话目录（notes/minutes/recordings 落点；meetingRename 改此路径）
    meeting_dir: Option<PathBuf>,
    /// 会议事件序号（会话内单调递增防乱序；建会时归零，同老 MEETING_SEQ）
    meeting_seq: u64,
    /// `--diag-frame`：**真实窗口档**第 3 帧后 dump chrome 布局/文本/JS diag 并退出。
    /// 存在理由（R4 实证）：`--shot-app-full` 走离屏、窗口档走交换链，两者**会分叉**
    /// ——空态引导在离屏帧里有、在真实窗口里没有。没有这个探针，截图回归会把
    /// 窗口档的真实缺口盖住（断言全绿但用户看到一块纯黑）。
    diag_frame: bool,
    /// 窗口档已合成帧数（diag 计数）
    frames: u32,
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
            store: match &shot_dir {
                // 截图回归隔离：数据根落在 shot 目录（否则 R4 的工作区/最近文件/
                // 会话快照会写进开发者真实的 %APPDATA%\CrabPad）。
                // **每轮从干净状态起**：R4 实证——上一轮写入的最近工作区会被
                // init_sequence 自动恢复，frame0 就带侧栏，截图基线不再确定。
                Some(dir) => {
                    let root = PathBuf::from(dir).join("data-root");
                    let _ = std::fs::remove_dir_all(&root);
                    AppStore::at(Some(root))
                }
                // 单测态绝不触盘（真实 %APPDATA%\CrabPad 不得被测试写入）：
                // cfg!(test) 在 lib 测试构建为 true → 无根实例；bin 构建为 false → 真实数据根。
                // 需要真实落盘的 appshell 单测走 with_store(AppStore::at(临时目录))。
                None => {
                    if cfg!(test) {
                        AppStore::in_memory()
                    } else {
                        AppStore::load()
                    }
                }
            },
            shot: shot_dir.map(|dir| ShotState { dir, step: 0, failures: Vec::new() }),
            chrome_mode: ChromeMode::Placeholder,
            pending_session: None,
            workspace_root: None,
            meeting_mode: false,
            meeting: None,
            meeting_dir: None,
            meeting_seq: 0,
            diag_frame: false,
            frames: 0,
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

    /// R4：注入指定数据根（单测 / 冒烟沙箱用；真实运行走 AppStore::load）
    pub fn with_store(mut self: Box<Self>, store: AppStore) -> Box<Self> {
        self.store = store;
        self
    }

    /// `--diag-frame`：真实窗口档帧诊断（第 3 帧后 dump 并退出）
    pub fn with_frame_diag(mut self: Box<Self>) -> Box<Self> {
        self.diag_frame = true;
        self
    }

    /// 当前生效编辑器设置：缺省表 ⊕ 落盘 settings.json 的 editor 子树
    /// （前端拿到的必须是**完整形状**——缺键会让 SettingsDialog 的 v-model 打到
    ///  undefined；老架构由前端兜底缺省，V 线口径改由宿主补齐，语义等价）
    fn effective_settings(&self) -> serde_json::Value {
        let mut out = default_editor_settings();
        if let (Some(dst), Some(src)) = (out.as_object_mut(), self.store.editor().as_object()) {
            for (k, v) in src {
                dst.insert(k.clone(), v.clone());
            }
        }
        out
    }

    /// 打开成功后的出站消息（老 `outbound_file_opened` 线形；`None` = 当前标签无路径）。
    ///
    /// 文本取**宿主 `EditorSurface`**（真实编辑缓冲：宿主键盘/编辑命令都改它，见
    /// `t.surface.delete_backward_at_caret/replace_selection` 等调用点），不是前端
    /// 回传的文本——与 `fileSave` 臂的落盘口径保持一致（A.16）。
    fn file_opened_message(&self) -> Option<String> {
        let t = self.tabs.get(self.active)?;
        let path = t.path.as_ref()?.to_string_lossy().into_owned();
        // A.18 大文件窗口模式：改发 fileLarge（前端 openLargeFromHost 只认这条，
        // 收到后按需 readLines 分窗加载；发 fileOpened 会把整窗当全文载入）
        if t.large_total_lines.is_some() {
            let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            return Some(crate::large::outbound_file_large(
                &path,
                size,
                &t.encoding,
                file_format_display(&t.ext()),
                t.bom,
            ));
        }
        Some(outbound_file_opened(
            &path,
            &t.surface.text(),
            &t.encoding,
            file_format_display(&t.ext()),
            t.bom,
        ))
    }

    /// 设置回包（老架构 settingsLoaded 线形：{t:'settingsLoaded', editor:{...}}）
    fn settings_get_reply(&self) -> String {
        serde_json::json!({
            "t": "settingsLoaded",
            "editor": self.effective_settings(),
        })
        .to_string()
    }

    /// 设置写入（宿主权威）：合并当前值 → 落盘 settings.json（editor 子树）
    fn settings_put(&mut self, editor: &serde_json::Value) {
        if !editor.is_object() {
            return;
        }
        let mut merged = self.effective_settings();
        if let (Some(dst), Some(src)) = (merged.as_object_mut(), editor.as_object()) {
            for (k, v) in src {
                dst.insert(k.clone(), v.clone());
            }
        }
        self.store.set_editor(&merged);
        self.store.persist();
    }

    // ---------- 标签会话 ----------

    /// A.17 单一 rope：把标签的 Surface rope 按路径登记进 chrome 的内核桥 →
    /// 前端 `createModel(text, lang, uri)` 命中同 URI 时**绑定同一份 rope**，
    /// 从此前端 model 与宿主编辑视口读写同一文本（不再各持一份副本）。
    /// 无 path（未保存标签）不登记：前端建模型时走独立 rope。
    fn register_tab_rope(&mut self, tab_index: usize) {
        let Some(chrome) = self.chrome.as_ref() else {
            return;
        };
        let kb = chrome.kernel();
        let Some(tab) = self.tabs.get(tab_index) else {
            return;
        };
        let Some(path) = tab.path.clone() else {
            return;
        };
        kb.borrow_mut()
            .register(&path.to_string_lossy(), tab.surface.doc_handle());
    }

    /// 撤登记（标签关闭 / 路径变更前调用）
    fn unregister_tab_rope(&mut self, path: &Path) {
        if let Some(chrome) = self.chrome.as_ref() {
            chrome.kernel().borrow_mut().unregister(&path.to_string_lossy());
        }
    }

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
            large_total_lines: None,
        });
        self.next_tab_id += 1;
        self.active = self.tabs.len() - 1;
    }

    fn open_path(&mut self, path: &Path) -> Result<(), String> {
        let meta = std::fs::metadata(path).map_err(|e| format!("无法读取文件元数据：{e}"))?;
        // A.18 大文件分流（照抄老架构 flow_open 判据）：超阈值不整体读入，走只读窗口模式
        // ——64KB 嗅探（编码 + 格式），UTF-16 拒绝（多字节切行不安全，老架构同口径），
        // 首个窗口就地载入（宿主立即可画；前端 fileLarge 后的 readLines 幂等重载同窗）。
        if meta.len() > appio::MAX_OPEN_BYTES {
            let info = crate::large::sniff_large(&path.to_string_lossy())?;
            if info.encoding.starts_with("UTF-16") {
                return Err("大文件模式暂不支持 UTF-16 编码".to_string());
            }
            let w = crate::large::read_lines(
                &path.to_string_lossy(),
                Some(&info.encoding),
                1,
                LARGE_WINDOW as u64,
            )?;
            let ext = path
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            let monarch = monarch_name(&ext).and_then(load_monarch);
            let surface = EditorSurface::new_windowed(
                &w.text,
                w.total_lines as usize,
                1,
                monarch.as_deref(),
                Theme::dark(),
                LARGE_WINDOW,
            )
            .unwrap_or_else(|e| panic!("monarch 编译失败: {e}"));
            self.store.push_recent_file(&path.to_string_lossy());
            self.store.persist();
            let total = w.total_lines as usize;
            let enc = info.encoding.clone();
            if let Some(idx) = self.tabs.iter().position(|t| t.path.as_deref() == Some(path)) {
                self.tabs[idx].surface = surface;
                self.tabs[idx].encoding = enc;
                self.tabs[idx].bom = info.bom;
                self.tabs[idx].dirty = false;
                self.tabs[idx].scroll_y = 0.0;
                self.tabs[idx].large_total_lines = Some(total);
                self.active = idx;
                self.register_tab_rope(idx);
            } else {
                self.tabs.push(DocTab {
                    id: self.next_tab_id,
                    surface,
                    path: Some(path.to_path_buf()),
                    encoding: enc,
                    bom: info.bom,
                    dirty: false,
                    scroll_y: 0.0,
                    pending_save_as: false,
                    large_total_lines: Some(total),
                });
                self.next_tab_id += 1;
                self.active = self.tabs.len() - 1;
                self.register_tab_rope(self.active);
            }
            return Ok(());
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
        // R4：打开即记入最近文件（置顶去重截断 ≤10，settings.json recent 子树）
        self.store.push_recent_file(&path.to_string_lossy());
        self.store.persist();
        // 已打开同路径 = 复用标签（主产品同语义）
        if let Some(idx) = self.tabs.iter().position(|t| t.path.as_deref() == Some(path)) {
            self.tabs[idx].surface = surface;
            self.tabs[idx].encoding = encoding.to_string();
            self.tabs[idx].bom = bom;
            self.tabs[idx].dirty = false;
            self.tabs[idx].scroll_y = 0.0;
            self.active = idx;
            self.register_tab_rope(idx);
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
                large_total_lines: None,
            });
            self.next_tab_id += 1;
            self.active = self.tabs.len() - 1;
            self.register_tab_rope(self.active);
        }
        Ok(())
    }

    /// 按指定编码重读磁盘文件并把宿主标签落地（fileReinterpret 宿主侧）。
    /// 返回 (新文本, bom)。小文档语义：同一份 rope 原地改写（A.17 前端 model
    /// 仍绑同一句柄）；大文件标签拒绝（只读窗口不可整体重读，纵深防御）。
    fn reinterpret_path(&mut self, path: &Path, encoding: &str) -> Result<(String, bool), String> {
        if let Some(t) = self.tabs.iter().find(|t| t.path.as_deref() == Some(path)) {
            if t.large_total_lines.is_some() {
                return Err("大文件只读窗口模式不支持按编码重读".to_string());
            }
        }
        let (text, bom) =
            appio::read_file_as(&path.to_string_lossy(), encoding, appio::MAX_OPEN_BYTES)?;
        if let Some(idx) = self.tabs.iter().position(|t| t.path.as_deref() == Some(path)) {
            self.tabs[idx].surface.replace_all(&text);
            self.tabs[idx].encoding = encoding.to_string();
            self.tabs[idx].bom = bom;
            self.tabs[idx].dirty = true; // 重读 = 内容按新编码解释，随下次保存以新编码落盘
            self.tabs[idx].scroll_y = 0.0;
        }
        Ok((text, bom))
    }

    fn close_tab(&mut self, id: u64) {
        if let Some(idx) = self.tabs.iter().position(|t| t.id == id) {
            if let Some(p) = self.tabs[idx].path.clone() {
                self.unregister_tab_rope(&p);
            }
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
        let old = self.tabs.get(self.active).and_then(|t| t.path.clone());
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.path = Some(path);
        }
        // A.17：路径变更 → 旧登记作废、新路径登记同一份 rope（前端 saveAs 后
        // 仍与视口共用文本）
        if let Some(old) = old {
            self.unregister_tab_rope(&old);
        }
        let idx = self.active;
        self.register_tab_rope(idx);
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
        let dpi = self.scale.0.max(0.25);
        tree.resolve_native_styles_scaled(ThemeKind::Dark, w as f32 / dpi, h as f32 / dpi, dpi);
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
                BridgeOutcome::Replies(mut list) => replies.append(&mut list),
                // 后台化命令：回包不在本次消息里（Deferred），由后台线程产出后
                // 经 outbox 投递；Silent 本就不回包。
                BridgeOutcome::Silent | BridgeOutcome::Deferred => {}
            }
        }
        // 回包统一投递（push_host 内部派发 + sync），顺带清掉后台线程已产出的消息
        // （user_event 是主投递路径；这里兜底，防事件被合并/无 proxy 时丢包）
        if let Some(chrome) = self.chrome.as_mut() {
            for r in &replies {
                chrome.push_host(r);
            }
        }
        let n_bg = deliver_bg(self);
        if n_bg > 0 && std::env::var("CRABPAD_DIAG_BRIDGE").is_ok() {
            println!("diag-bg: pump_bridge 兜底投递 {n_bg} 条后台回包");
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
            //
            // 老架构在 WebHost Init 后一次性下发 init → sessionRestore →
            // workspaceRoot（上次工作区）→ recoveryCandidates → 启动文件；V 线没有
            // 「WebHost Init」这个时刻（App.vue onMounted 发 ready），故在此**同序回多包**
            // ——前端 onHostMessage 的分支与老架构逐条对应，零改动。
            "ready" => {
                let mut out = self.init_sequence();
                // 启动文件：Init 回包之后开（老架构 STARTUP_OPEN 同序）。前端 App.vue
                // 的三段 ready 门控会把先到的 fileOpened 排队，放行后冲刷；焦点仲裁
                // 由既有 resolveRestoredActiveIndex（ui/src 未改）负责，故此处不需
                // 与 sessionRestore 抢顺序。
                if let Some(p) = take_startup_file() {
                    let path = PathBuf::from(&p);
                    match self.open_path(&path) {
                        Ok(()) => {
                            self.push_state();
                            // A.16：真实前端 store（标签栏/状态栏/会话快照）只认 fileOpened
                            // —— setProps 在 app-full 是空实现，故必须显式推这条。
                            if let Some(m) = self.file_opened_message() {
                                out.push(m);
                            }
                            STARTUP_OPENED.store(true, std::sync::atomic::Ordering::SeqCst);
                            if std::env::var("CRABPAD_DIAG_BRIDGE").is_ok() {
                                println!("diag-bridge: startup-file opened -> {p}");
                            }
                        }
                        Err(e) => {
                            out.push(
                                serde_json::json!({
                                    "t": "fileIOError",
                                    "op": "open",
                                    "path": p,
                                    "error": e,
                                })
                                .to_string(),
                            );
                            if std::env::var("CRABPAD_DIAG_BRIDGE").is_ok() {
                                println!("diag-bridge: startup-file FAILED -> {p}: {e}");
                            }
                        }
                    }
                }
                BridgeOutcome::Replies(out)
            }
            // 打开文件：带 path 直接开；不带 path 需弹系统对话框
            "fileOpen" => {
                let path = v["path"].as_str().filter(|s| !s.is_empty());
                match path {
                    Some(p) => {
                        let p = PathBuf::from(p);
                        match self.open_path(&p) {
                            Ok(()) => {
                                self.push_state();
                                match self.file_opened_message() {
                                    Some(m) => BridgeOutcome::Reply(m),
                                    None => BridgeOutcome::Silent,
                                }
                            }
                            Err(e) => BridgeOutcome::Reply(
                                serde_json::json!({
                                    "t": "fileIOError",
                                    "op": "open",
                                    "path": p.to_string_lossy(),
                                    "error": e,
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
                                match self.file_opened_message() {
                                    Some(m) => BridgeOutcome::Reply(m),
                                    None => BridgeOutcome::Silent,
                                }
                            }
                            Err(e) => BridgeOutcome::Reply(
                                serde_json::json!({
                                    "t": "fileIOError",
                                    "op": "open",
                                    "path": p.to_string_lossy(),
                                    "error": e,
                                })
                                .to_string(),
                            ),
                        },
                        None => BridgeOutcome::Reply(r#"{"t":"fileOpenCancelled"}"#.to_string()),
                    },
                }
            }
            // 保存：path + text（老架构由前端给全量文本；本架构宿主另有权威副本，见下）
            "fileSave" => {
                let path = v["path"].as_str().unwrap_or("").to_string();
                // A.16：**宿主持有权威文本**——前端 model 走独立的 `__kb` rope
                // （gui/src/vline/host.rs:375 每个 VlineApp 新建一个 KernelBridge），
                // 与 EditorSurface 的 EditorKernelDoc 无任何连接点；宿主侧输入只改
                // `EditorSurface`。若照老架构拿前端回传文本落盘，用户刚敲的内容会被
                // 内核里的陈旧副本覆盖（静默丢数据）。故有同路径宿主标签时以宿主
                // 文本落盘，无（单测 / 纯前端未保存标签）才沿用前端文本。
                let mut text = v["text"].as_str().unwrap_or("").to_string();
                let mut is_large_tab = false;
                if let Some(t) = self
                    .tabs
                    .iter()
                    .find(|t| t.path.as_ref().is_some_and(|p| p == Path::new(&path)))
                {
                    text = t.surface.text();
                    is_large_tab = t.large_total_lines.is_some();
                }
                // A.18：大文件标签**拒绝整文件落盘**——宿主持有的只是**当前窗口**
                // （500 行），按它写盘会把文件截断成一窗。老架构此处无守卫：Ctrl+S
                // 在大文件标签上发出 `fileSave{text: <窗口>}`，前端 `saveActive` 也没有
                // large 门控（`ui/src/stores/documents.ts:730`），即**老架构存在这条
                // 静默截断路径**。本实现有意不复制该缺陷（偏离已在台账登记）：
                // 大文件的编辑走 `writeSlice`（原子写回区间），`fileSave` 明示拒绝。
                if is_large_tab {
                    return BridgeOutcome::Reply(
                        serde_json::json!({
                            "t": "fileIOError",
                            "op": "save",
                            "path": path,
                            "error": "大文件为只读窗口模式，不支持整文件保存；请使用区间写回",
                        })
                        .to_string(),
                    );
                }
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
                        // R4：文件已比备份新 → 单清该路径备份（备份使命完成，
                        // 否则下次启动会误报「崩溃恢复候选」）
                        crate::appstore::clear_for(self.store.root(), &path);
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
                            "error": format!("写入失败：{e}"),
                        })
                        .to_string(),
                    ),
                }
            }
            // 另存为：宿主弹保存对话框 → 写盘 → 回 fileSaved
            "fileSaveAs" => {
                // A.16：源文本同 fileSave——宿主持有权威文本时以宿主为准
                let mut text = v["text"].as_str().unwrap_or("").to_string();
                if let Some(t) = self
                    .tabs
                    .iter()
                    .find(|t| t.pending_save_as)
                    .or_else(|| self.tabs.get(self.active))
                {
                    text = t.surface.text();
                }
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
                                // R4：新路径落盘成功 → 单清该路径备份（同 fileSave）
                                crate::appstore::clear_for(self.store.root(), &path);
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
                                    "error": format!("写入失败：{e}"),
                                })
                                .to_string(),
                            ),
                        }
                    }
                    None => BridgeOutcome::Reply(r#"{"t":"fileOpenCancelled"}"#.to_string()),
                }
            }
            // 按指定编码重读（「以…重读」乱码修复入口；不做自动检测，老架构
            // flow_reinterpret 同语义）。前端 encRules.canReinterpret 已拒大文件/切片
            // 标签，宿主侧 reinterpret_path 再拒大文件作纵深防御。
            "fileReinterpret" => {
                let path = v["path"].as_str().filter(|s| !s.is_empty()).unwrap_or("");
                let encoding = v["encoding"].as_str().filter(|s| !s.is_empty()).unwrap_or("");
                if path.is_empty() {
                    return BridgeOutcome::Reply(
                        serde_json::json!({
                            "t": "fileIOError",
                            "op": "reinterpret",
                            "path": "",
                            "error": "缺少路径",
                        })
                        .to_string(),
                    );
                }
                match self.reinterpret_path(Path::new(path), encoding) {
                    Ok((text, bom)) => {
                        let ext = Path::new(path)
                            .extension()
                            .map(|e| e.to_string_lossy().to_ascii_lowercase())
                            .unwrap_or_default();
                        self.push_state();
                        BridgeOutcome::Reply(
                            serde_json::json!({
                                "t": "fileReopened",
                                "path": path,
                                "text": text,
                                "encoding": encoding,
                                "format": file_format_display(&ext),
                                "bom": bom,
                            })
                            .to_string(),
                        )
                    }
                    Err(e) => BridgeOutcome::Reply(
                        serde_json::json!({
                            "t": "fileIOError",
                            "op": "reinterpret",
                            "path": path,
                            "error": e,
                        })
                        .to_string(),
                    ),
                }
            }
            // 设置读取（R1 用 appio 侧简化存储；R2 接真实 settings.rs）
            "settingsGet" => BridgeOutcome::Reply(self.settings_get_reply()),
            // 设置写入
            "settingsPut" => {
                self.settings_put(&v["editor"]);
                BridgeOutcome::Reply(self.settings_get_reply())
            }
            // 最近文件（真实持久化：settings.json 的 recent 子树）
            "recentFiles" => BridgeOutcome::Reply(
                serde_json::json!({
                    "t": "recentFiles",
                    "files": self.store.recent_files(),
                })
                .to_string(),
            ),
            // 会话保存（落盘 session.json；老架构 fire-and-forget 不回包）
            "sessionSave" => {
                let v: serde_json::Value = serde_json::from_str(raw).unwrap_or_default();
                crate::appstore::save_session(self.store.root(), &v);
                self.pending_session = Some(raw.to_string());
                BridgeOutcome::Silent
            }
            // —— R4 工作区域（P4：文件夹工作区 + 侧栏懒加载 + 最近工作区/别名）——
            //
            // workspaceOpen：宿主弹目录对话框 → 设置根 → workspaceRoot 回包
            "workspaceOpen" => {
                let picked = appio::open_dir_dialog("选择工作区文件夹");
                BridgeOutcome::Reply(self.set_workspace_root(picked.as_deref()))
            }
            // workspaceOpenPath：直接打开指定目录（最近工作区子菜单；目录不存在 → path null）
            "workspaceOpenPath" => {
                let path = v["path"].as_str().unwrap_or("").trim().to_string();
                let picked = if path.is_empty() || !appio::dir_exists(&path) {
                    None
                } else {
                    Some(PathBuf::from(&path))
                };
                BridgeOutcome::Reply(self.set_workspace_root(picked.as_deref()))
            }
            // workspaceList：列一层目录（侧栏懒加载展开）
            "workspaceList" => {
                let path = v["path"].as_str().unwrap_or("").trim().to_string();
                if path.is_empty() {
                    BridgeOutcome::Silent
                } else {
                    let reply = if appio::dir_exists(&path) {
                        crate::appstore::workspace_entries_reply(&path)
                    } else {
                        serde_json::json!({
                            "t": "workspaceEntries",
                            "path": path,
                            "entries": [],
                            "error": "目录不存在或不可访问",
                        })
                        .to_string()
                    };
                    BridgeOutcome::Reply(reply)
                }
            }
            // recentWorkspaces：最近工作区 + 别名
            "recentWorkspaces" => BridgeOutcome::Reply(self.store.recent_workspaces_reply()),
            // workspaceRemove：仅删记录（不影响当前工作区），静默也回最新列表
            "workspaceRemove" => {
                let path = v["path"].as_str().unwrap_or("").trim().to_string();
                if !path.is_empty() {
                    self.store.remove_recent_workspace(&path);
                    self.store.persist();
                }
                BridgeOutcome::Reply(self.store.recent_workspaces_reply())
            }
            // workspaceAliasSet：设置/清除别名（未在最近列表 = 无操作），静默仍回列表
            "workspaceAliasSet" => {
                let path = v["path"].as_str().unwrap_or("").trim().to_string();
                let alias = v["alias"].as_str().unwrap_or("");
                if !path.is_empty() {
                    if self.store.set_workspace_alias(&path, alias) {
                        self.store.persist();
                    }
                }
                BridgeOutcome::Reply(self.store.recent_workspaces_reply())
            }
            // —— R4 会话/备份恢复域（P3 Task 5）——
            //
            // backupSave：定时备份（自动保存 tick 附带；仅脏且有路径标签）
            "backupSave" => {
                if let Some(arr) = v["tabs"].as_array() {
                    for t in arr {
                        let (Some(path), Some(text)) = (t["path"].as_str(), t["text"].as_str())
                        else {
                            continue;
                        };
                        if !path.is_empty() {
                            crate::appstore::write_backup(self.store.root(), path, text);
                        }
                    }
                }
                BridgeOutcome::Silent
            }
            // readBackup：读回备份文本（恢复流程）
            "readBackup" => {
                let path = v["path"].as_str().unwrap_or("").to_string();
                if path.is_empty() {
                    return BridgeOutcome::Silent;
                }
                match crate::appstore::read_backup(self.store.root(), &path) {
                    Ok(text) => BridgeOutcome::Reply(
                        serde_json::json!({ "t": "backupContent", "path": path, "text": text })
                            .to_string(),
                    ),
                    Err(e) => BridgeOutcome::Reply(
                        serde_json::json!({
                            "t": "backupContent",
                            "path": path,
                            "text": "",
                            "error": e,
                        })
                        .to_string(),
                    ),
                }
            }
            // clearBackups：横幅「忽略并清除」
            "clearBackups" => {
                crate::appstore::clear_all(self.store.root());
                BridgeOutcome::Silent
            }
            // R6/A.8 窗口控制四命令。老架构走 Win32（WM_NCLBUTTONDOWN+HTCAPTION 拖拽 /
            // ShowWindow 最小化·最大化 / WM_CLOSE 关窗），新架构走 winit 同语义 API。
            // **缺口实证**：ui/src/App.vue:557-558 的 – / □ 按钮、:106 标题栏拖拽、
            // bridge/client.ts:57 的 ✕，此前四条全落进 `_ => Silent` —— 静默无效
            // （点最小化/最大化没反应、拖标题栏不动、自绘 ✕ 关不掉窗口）。
            "windowMin" => {
                if let Some(w) = self.window.clone() {
                    w.set_minimized(true);
                }
                BridgeOutcome::Silent
            }
            "windowMax" => {
                if let Some(w) = self.window.clone() {
                    let maxed = w.is_maximized();
                    w.set_maximized(!maxed);
                }
                BridgeOutcome::Silent
            }
            "windowClose" => {
                // 复用菜单退出的同一条路径（request_exit 内含会议进行中守卫等既有语义），
                // 保证 ✕ 与「文件→退出」行为一致，不各写一份。
                if self.request_exit() {
                    self.force_exit = true;
                }
                BridgeOutcome::Silent
            }
            "windowDrag" => {
                if let Some(w) = self.window.clone() {
                    let _ = w.drag_window();
                }
                BridgeOutcome::Silent
            }
            // R6/A.10 pluginList：**能力如实的回包**，目的是拆掉启动门控上的 2s 停顿。
            //
            // 缺口实证：`ui/src/plugins/host.ts:77-95` 在**有宿主**时发 pluginList 并
            // `setTimeout(..., 2000)` 等回包（无宿主才走立即空列表的短路），而
            // `App.vue` 的 ready 门控 await 这个 init → 新架构此前从无该臂，**每次启动
            // 白等满 2s** 才冲刷排队中的 sessionRestore/启动文件（观感即「打开文件慢/没
            // 反应」，与 EditorHost 桩注释里记的那类静默缺失同族）。
            //
            // 语义取舍：新架构尚无插件系统（无 plugins.rs、无 main.js 执行面——见
            // §4-C 待决），故 plugins 返回空表、pluginsDir 返回 null（与 host.ts 自身
            // 退化路径同形），**不谎报一个用户放了插件也无效的目录**。插件发现/装载/
            // 执行仍属「未对齐」，本条只对齐「有问必答」这一契约。
            "pluginList" => {
                // 桥臂留痕开关（CRABPAD_DIAG_BRIDGE=1）：用于证明某条入站命令在**真实
                // App.vue 初始化序列**里被走到并当场回包（本条的判据 = ready 门控不再走满
                // host.ts 的 2000ms 超时闸）。默认关闭，窗口档无控制台时不做无谓 IO。
                if std::env::var("CRABPAD_DIAG_BRIDGE").is_ok() {
                    println!("diag-bridge: pluginList -> pluginListResult(空清单, 即时应答)");
                }
                BridgeOutcome::Reply(
                    serde_json::json!({
                        "t": "pluginListResult",
                        "plugins": [],
                        "pluginsDir": serde_json::Value::Null,
                    })
                    .to_string(),
                )
            }
            // R6/A.12+A.14 跨文件查找（P4 工作区级）：**后台线程**执行（老架构
            // 2026-09-15「编辑器域命令后台化」同款整改），回包经事件循环唤醒投递。
            // `SEARCH_LOCK` = 老架构 SEARCH_IN_FILES_LOCK：查找与替换互斥（回包无
            // reqId，靠串行保证「先请求先回包」，防旧结果覆写新结果）。
            // A.15 纠偏：老架构**不**让 searchCancel 取消本命令（`search_in_files`
            // 无取消位、SearchCancel 臂只动 SEARCH_SEQ）——A.14 曾把两者接反，现改回
            // 「本命令不可取消」（传恒 false 位，函数保留以便将来接真正的中断）。
            "searchInFiles" => {
                let payload = v.clone();
                spawn_bg("search-in-files", move || {
                    let _g = crate::workspace_find::SEARCH_LOCK
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    crate::workspace_find::reply_from_payload_cancellable(
                        &payload,
                        &crate::workspace_find::Caps::default(),
                        &std::sync::atomic::AtomicBool::new(false),
                    )
                });
                BridgeOutcome::Deferred
            }
            // 取消在途**大文件流式查找**（老架构 SearchCancel = SEARCH_SEQ.store(0)：
            // 使一切在途 searchFile 查询失效，扫描线程下个检查点静默退出、不回包）
            "searchCancel" => {
                SEARCH_SEQ.store(0, std::sync::atomic::Ordering::Release);
                if std::env::var("CRABPAD_DIAG_BRIDGE").is_ok() {
                    println!("diag-bridge: searchCancel -> SEARCH_SEQ=0（在途 searchFile 失效）");
                }
                BridgeOutcome::Silent
            }
            // R6/A.13+A.14 跨文件替换（P4）：同样后台执行（写盘更要离开 UI 线程）。
            // 语义镜像老架构 host::replace_in_files：部分成功（逐文件 errors 不中断）、
            // 写盘前经既有崩溃备份通道留底（appstore::write_backup = 老架构
            // backup::write_backup 的新架构对应物）、原编码 + BOM 标志回写。
            "replaceInFiles" => {
                // 根目录取成 owned（后台闭包须 'static，不能借 self）
                let store_root = self.store.root().map(|p| p.to_path_buf());
                let payload = v.clone();
                spawn_bg("replace-in-files", move || {
                    let _g = crate::workspace_find::SEARCH_LOCK
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    crate::workspace_find::replace_from_payload(
                        &payload,
                        &crate::workspace_find::Caps::default(),
                        &|p: &str, t: &str| {
                            crate::appstore::write_backup(store_root.as_deref(), p, t)
                        },
                    )
                });
                BridgeOutcome::Deferred
            }
            // ---- A.15 大文件模式 / 图片域（老架构 6 条命令）----
            // readLines / writeSlice / searchFile / searchFileExtract / readImage 在老架构
            // 2026-09-15 整改里均已后台化（`spawn_bg` + `post_to_ui`）；imagePaste 老架构
            // **有意留同步**（百 KB 级毫秒耗时无收益），本实现照做。
            // 大文件行窗口读取：前端按 fileLarge 嗅探出的 encoding 传回
            "readLines" => {
                let path = v["path"].as_str().unwrap_or("").to_string();
                let encoding = v["encoding"].as_str().map(|s| s.to_string());
                let start = v["startLine"].as_u64().unwrap_or(1);
                let count = v["count"].as_u64().unwrap_or(500);
                spawn_bg("read-lines", move || {
                    match crate::large::read_lines(&path, encoding.as_deref(), start, count) {
                        Ok(w) => crate::large::outbound_lines_read(
                            &path,
                            w.start_line,
                            w.count,
                            w.total_lines,
                            &w.text,
                        ),
                        Err(e) => crate::large::outbound_file_io_error("readLines", &e),
                    }
                });
                BridgeOutcome::Deferred
            }
            // 大文件切片写回（原子替换 [startLine, endLine]）
            "writeSlice" => {
                let path = v["path"].as_str().unwrap_or("").to_string();
                let encoding = v["encoding"].as_str().map(|s| s.to_string());
                let start = v["startLine"].as_u64().unwrap_or(1);
                let end = v["endLine"].as_u64().unwrap_or(1);
                let total_before = v["totalLinesBefore"].as_u64().unwrap_or(0);
                let text = v["text"].as_str().unwrap_or("").to_string();
                spawn_bg("write-slice", move || {
                    match crate::large::write_slice(
                        &path,
                        encoding.as_deref(),
                        start,
                        end,
                        total_before,
                        &text,
                    ) {
                        Ok(total) => crate::large::outbound_slice_saved(&path, total),
                        Err(e) => crate::large::outbound_file_io_error("slice", &e),
                    }
                });
                BridgeOutcome::Deferred
            }
            // 大文件流式全文查找：seq 登记活动序号 + 逐事件投递进度/批次
            // （与老 `main.rs` SearchFile 臂同构：每事件先比失效；被取代则静默退出不回包）
            "searchFile" => {
                let path = v["path"].as_str().unwrap_or("").to_string();
                let encoding = v["encoding"].as_str().map(|s| s.to_string());
                let seq = v["seq"].as_i64().unwrap_or(0);
                match crate::large::parse_conditions(&v) {
                    Ok(conds) => {
                        SEARCH_SEQ.store(seq, std::sync::atomic::Ordering::Release);
                        spawn_bg("search-file", move || {
                            let p_ev = path.clone();
                            let mut on_event = move |ev: crate::large::SearchEvent| -> bool {
                                if SEARCH_SEQ.load(std::sync::atomic::Ordering::Acquire) != seq {
                                    return false; // 被新查询/取消取代：立即停扫
                                }
                                match ev {
                                    crate::large::SearchEvent::Progress {
                                        scanned,
                                        hits,
                                        scanned_bytes,
                                        total_bytes,
                                    } => post_to_ui(crate::large::outbound_search_progress(
                                        &p_ev,
                                        seq,
                                        scanned,
                                        hits,
                                        scanned_bytes,
                                        total_bytes,
                                    )),
                                    crate::large::SearchEvent::Batch(lines) => post_to_ui(
                                        crate::large::outbound_search_result(
                                            &p_ev, seq, &lines, false, false,
                                        ),
                                    ),
                                }
                                true
                            };
                            let outcome = crate::large::search_file(
                                &path,
                                encoding.as_deref(),
                                &conds,
                                &mut on_event,
                            );
                            // 终包/错误仅在仍为活动查询时回送（取消路径静默退出）
                            if SEARCH_SEQ.load(std::sync::atomic::Ordering::Acquire) != seq {
                                return String::new();
                            }
                            match outcome {
                                Ok(crate::large::SearchOutcome::Done { rest, truncated }) => {
                                    crate::large::outbound_search_result(
                                        &path, seq, &rest, truncated, true,
                                    )
                                }
                                Ok(crate::large::SearchOutcome::Cancelled) => String::new(),
                                // 老架构 op = "search"（不是 "searchFile"）
                                Err(e) => {
                                    post_to_ui(crate::large::outbound_file_io_error("search", &e));
                                    String::new()
                                }
                            }
                        });
                        BridgeOutcome::Deferred
                    }
                    // 条件非法 = 老架构 parse_inbound 失败 → 整条命令静默丢弃（不回包）
                    Err(e) => {
                        if std::env::var("CRABPAD_DIAG_BRIDGE").is_ok() {
                            println!("diag-bridge: searchFile 条件非法，静默丢弃：{e}");
                        }
                        BridgeOutcome::Silent
                    }
                }
            }
            // 命中行提取（查找面板「导出命中行」）；老架构 op = "extract"
            "searchFileExtract" => {
                let path = v["path"].as_str().unwrap_or("").to_string();
                let encoding = v["encoding"].as_str().map(|s| s.to_string());
                match crate::large::parse_conditions(&v) {
                    Ok(conds) => {
                        spawn_bg("search-extract", move || {
                            match crate::large::extract_matched_lines(
                                &path,
                                encoding.as_deref(),
                                &conds,
                            ) {
                                Ok(r) => crate::large::outbound_search_extract_result(
                                    &path, &r.text, r.hits, r.truncated,
                                ),
                                Err(e) => crate::large::outbound_file_io_error("extract", &e),
                            }
                        });
                        BridgeOutcome::Deferred
                    }
                    Err(e) => {
                        if std::env::var("CRABPAD_DIAG_BRIDGE").is_ok() {
                            println!("diag-bridge: searchFileExtract 条件非法，静默丢弃：{e}");
                        }
                        BridgeOutcome::Silent
                    }
                }
            }
            // 读取本地图片 → data URL（Markdown 预览；扩展名白名单 + 8MB 上限）
            "readImage" => {
                let path = v["path"].as_str().unwrap_or("").to_string();
                spawn_bg("read-image", move || match crate::large::read_image(&path) {
                    Ok(url) => crate::large::outbound_image_data(&path, &url, None),
                    Err(e) => crate::large::outbound_image_data(&path, "", Some(&e)),
                });
                BridgeOutcome::Deferred
            }
            // 截图粘贴：老架构**有意留同步**（同 UI 线程，毫秒级）；未保存标签直接失败提示
            "imagePaste" => {
                let data = v["dataBase64"].as_str().unwrap_or("").to_string();
                let md_path = v["mdPath"].as_str().map(|s| s.to_string());
                match md_path {
                    None => BridgeOutcome::Reply(crate::large::outbound_image_paste_failed(
                        "请先保存文件，再粘贴截图",
                    )),
                    Some(md) => BridgeOutcome::Reply(
                        match crate::large::save_pasted_image(&md, &data) {
                            Ok(rel) => crate::large::outbound_image_pasted(&rel),
                            Err(e) => crate::large::outbound_image_paste_failed(&e),
                        },
                    ),
                }
            }
            // ---- A.20 格式化 / 运行命令 / 内存监控 / 缓存与便携 / 插件管理 / 目录选择 / 对比选文件（13 条命令） ----
            // formatTextReq：按 (format, action) 分派纯函数格式化（JSON/JSONC、SQL、Markdown、XML），
            // 后台线程执行、reqId 多路复用回包 formatTextResp（老架构 main.rs::FormatTextReq 同口径）
            "formatTextReq" => {
                let req_id = match v.get("reqId").and_then(serde_json::Value::as_i64) {
                    Some(id) if id > 0 => id,
                    _ => return BridgeOutcome::Silent,
                };
                let format = match v.get("format").and_then(serde_json::Value::as_str) {
                    Some(f @ ("json" | "sql" | "markdown" | "xml")) => f.to_string(),
                    _ => return BridgeOutcome::Silent,
                };
                let action = match v.get("action").and_then(serde_json::Value::as_str) {
                    Some(a @ ("format" | "minify" | "escape" | "unescape")) => a.to_string(),
                    _ => return BridgeOutcome::Silent,
                };
                if matches!(action.as_str(), "minify" | "escape" | "unescape") && format != "json" {
                    return BridgeOutcome::Silent;
                }
                let Some(text) = v.get("text").and_then(serde_json::Value::as_str).map(str::to_string) else {
                    return BridgeOutcome::Silent;
                };
                spawn_bg("format-text", move || {
                    match crate::format::dispatch_format(&format, &action, &text) {
                        Ok(formatted) => serde_json::json!({
                            "t": "formatTextResp",
                            "reqId": req_id,
                            "text": formatted,
                        })
                        .to_string(),
                        Err(e) => serde_json::json!({
                            "t": "formatTextResp",
                            "reqId": req_id,
                            "text": "",
                            "error": e,
                        })
                        .to_string(),
                    }
                });
                BridgeOutcome::Deferred
            }
            // pickFolder：通用目录选择（FindInFiles / MeetingSettings 等调用；取消回 path=null）
            "pickFolder" => {
                let picked = appio::open_dir_dialog("选择文件夹")
                    .map(|p| p.to_string_lossy().into_owned());
                BridgeOutcome::Reply(
                    serde_json::json!({ "t": "folderPicked", "path": picked }).to_string(),
                )
            }
            // diffPick：选择对比目标文件（UI 线程弹窗，读盘解码回 diffLoaded / diffCancelled / fileIOError(op="diff")）
            "diffPick" => {
                let picked = match v
                    .get("path")
                    .and_then(serde_json::Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    Some(p) => Some(std::path::PathBuf::from(p)),
                    None => appio::open_dialog(),
                };
                match picked {
                    None => BridgeOutcome::Reply(r#"{"t":"diffCancelled"}"#.to_string()),
                    Some(p) => {
                        let path_str = p.to_string_lossy().into_owned();
                        spawn_bg("diff-pick", move || {
                            let meta = match std::fs::metadata(&path_str) {
                                Ok(m) => m,
                                Err(e) => {
                                    return serde_json::json!({
                                        "t": "fileIOError",
                                        "op": "diff",
                                        "error": format!("无法读取文件元数据：{e}"),
                                    })
                                    .to_string();
                                }
                            };
                            if meta.len() > appio::MAX_OPEN_BYTES {
                                return serde_json::json!({
                                    "t": "fileIOError",
                                    "op": "diff",
                                    "error": format!("文件过大（>{} MB），不支持对比", appio::MAX_OPEN_BYTES / 1024 / 1024),
                                })
                                .to_string();
                            }
                            match std::fs::read(&path_str) {
                                Ok(bytes) => {
                                    let (text, enc) = appio::detect_and_decode(&bytes);
                                    let encoding = if enc == "UTF-8 BOM" { "UTF-8" } else { enc };
                                    let ext = Path::new(&path_str)
                                        .extension()
                                        .map(|e| e.to_string_lossy().to_ascii_lowercase())
                                        .unwrap_or_default();
                                    let format = file_format_display(&ext);
                                    serde_json::json!({
                                        "t": "diffLoaded",
                                        "path": path_str,
                                        "text": text,
                                        "encoding": encoding,
                                        "format": format,
                                    })
                                    .to_string()
                                }
                                Err(e) => serde_json::json!({
                                    "t": "fileIOError",
                                    "op": "diff",
                                    "error": format!("读取失败：{e}"),
                                })
                                .to_string(),
                            }
                        });
                        BridgeOutcome::Deferred
                    }
                }
            }
            // runCommand：分离启动外部命令（CreateProcessW + DETACHED_PROCESS）
            "runCommand" => {
                let Some(cmd) = v
                    .get("command")
                    .and_then(serde_json::Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                else {
                    return BridgeOutcome::Silent;
                };
                match appio::run_command_detached(cmd) {
                    Ok(()) => BridgeOutcome::Reply(
                        serde_json::json!({ "t": "runCommandResult", "ok": true }).to_string(),
                    ),
                    Err(e) => BridgeOutcome::Reply(
                        serde_json::json!({ "t": "runCommandResult", "ok": false, "error": e })
                            .to_string(),
                    ),
                }
            }
            // memInfo：关于对话框内存监控（新架构零 WebView2 子进程，web*=0）
            "memInfo" => match crate::mem::sample_self() {
                Some(m) => BridgeOutcome::Reply(
                    serde_json::json!({
                        "t": "memInfoResult",
                        "hostWS": m.ws,
                        "hostPriv": m.priv_bytes,
                        "webWS": 0,
                        "webPriv": 0,
                        "webProcCount": 0,
                    })
                    .to_string(),
                ),
                None => BridgeOutcome::Reply(
                    serde_json::json!({
                        "t": "memInfoResult",
                        "error": "无法读取当前进程内存快照",
                    })
                    .to_string(),
                ),
            },
            // memRelease：修剪本进程工作集（EmptyWorkingSet）
            "memRelease" => {
                let (released, failed) = crate::mem::release_working_sets();
                BridgeOutcome::Reply(
                    serde_json::json!({
                        "t": "memReleaseResult",
                        "ok": true,
                        "releasedProc": released,
                        "failedProc": failed,
                    })
                    .to_string(),
                )
            }
            // cacheInfo：缓存目录路径、体积（后台统计，上限 5 万文件）、便携状态、重启提示
            "cacheInfo" => {
                let udf_path = self.store.cache_udf_path();
                let active_dir = self.store.active_udf();
                let portable = crate::appstore::is_portable();
                let restart_needed = udf_path.is_some();
                spawn_bg("cache-info", move || {
                    let size_bytes = active_dir
                        .as_deref()
                        .and_then(|d| crate::appstore::dir_size_capped(d, 50_000))
                        .map(|n| n as i64)
                        .unwrap_or(-1);
                    serde_json::json!({
                        "t": "cacheInfoResult",
                        "udfPath": udf_path,
                        "sizeBytes": size_bytes,
                        "portable": portable,
                        "restartNeeded": restart_needed,
                    })
                    .to_string()
                });
                BridgeOutcome::Deferred
            }
            // cacheSetUdf：校验非便携 + 绝对路径 + 可写探测 → 写入 settings.cache.udfPath
            "cacheSetUdf" => {
                let Some(path) = v
                    .get("path")
                    .and_then(serde_json::Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                else {
                    return BridgeOutcome::Silent;
                };
                if crate::appstore::is_portable() {
                    return BridgeOutcome::Reply(
                        serde_json::json!({
                            "t": "cacheSetDone",
                            "restartNeeded": false,
                            "error": "便携模式下缓存位置固定为程序目录 Data\\Cache",
                        })
                        .to_string(),
                    );
                }
                let p = Path::new(path);
                if !p.is_absolute() {
                    return BridgeOutcome::Reply(
                        serde_json::json!({
                            "t": "cacheSetDone",
                            "restartNeeded": false,
                            "error": "缓存位置须为绝对路径",
                        })
                        .to_string(),
                    );
                }
                if let Err(e) = crate::appstore::probe_writable(p) {
                    return BridgeOutcome::Reply(
                        serde_json::json!({
                            "t": "cacheSetDone",
                            "restartNeeded": false,
                            "error": e,
                        })
                        .to_string(),
                    );
                }
                self.store.set_cache_udf_path(Some(path));
                self.store.persist();
                BridgeOutcome::Reply(
                    serde_json::json!({ "t": "cacheSetDone", "restartNeeded": true }).to_string(),
                )
            }
            // cacheBrowse：浏览选择缓存目录
            "cacheBrowse" => {
                let picked = appio::open_dir_dialog("选择缓存目录")
                    .map(|p| p.to_string_lossy().into_owned());
                BridgeOutcome::Reply(
                    serde_json::json!({ "t": "cachePicked", "path": picked }).to_string(),
                )
            }
            // cacheClean：标记下次启动清理缓存
            "cacheClean" => {
                self.store.set_cache_clean_on_exit(true);
                self.store.persist();
                BridgeOutcome::Reply(r#"{"t":"cacheCleanScheduled"}"#.to_string())
            }
            // portableSet：切换便携模式（迁移 settings/session/backup/plugins + 维护 portable.marker）
            "portableSet" => {
                let Some(enabled) = v.get("enabled").and_then(serde_json::Value::as_bool) else {
                    return BridgeOutcome::Silent;
                };
                let res = if let Some(root) = self.store.root() {
                    crate::appstore::set_portable_at(root, Some(root), enabled)
                } else {
                    crate::appstore::set_portable(enabled)
                };
                match res {
                    Ok(()) => BridgeOutcome::Reply(
                        serde_json::json!({ "t": "portableSetDone", "restartNeeded": true })
                            .to_string(),
                    ),
                    Err(e) => BridgeOutcome::Reply(
                        serde_json::json!({
                            "t": "portableSetDone",
                            "restartNeeded": false,
                            "error": e,
                        })
                        .to_string(),
                    ),
                }
            }
            // pluginSetEnabled：启用/禁用插件（校验 id 合法性，写入 settings.plugins.enabled）
            "pluginSetEnabled" => {
                let Some(id) = v.get("id").and_then(serde_json::Value::as_str) else {
                    return BridgeOutcome::Silent;
                };
                if !crate::appstore::is_valid_plugin_id(id) {
                    return BridgeOutcome::Silent;
                }
                let Some(enabled) = v.get("enabled").and_then(serde_json::Value::as_bool) else {
                    return BridgeOutcome::Silent;
                };
                self.store.set_plugin_enabled(id, enabled);
                self.store.persist();
                BridgeOutcome::Reply(
                    serde_json::json!({ "t": "pluginSetEnabledResult", "ok": true }).to_string(),
                )
            }
            // pluginUninstall：卸载用户插件（校验 id、拒系统内置插件、删 plugins/<id> 目录）
            "pluginUninstall" => {
                let Some(id) = v.get("id").and_then(serde_json::Value::as_str) else {
                    return BridgeOutcome::Silent;
                };
                if !crate::appstore::is_valid_plugin_id(id) {
                    return BridgeOutcome::Silent;
                }
                let res = match self.store.root() {
                    Some(root) => crate::appstore::remove_plugin_dir(&root.join("plugins"), id),
                    None => Err("无法定位数据目录".to_string()),
                };
                match res {
                    Ok(()) => BridgeOutcome::Reply(
                        serde_json::json!({ "t": "pluginUninstallResult", "ok": true }).to_string(),
                    ),
                    Err(e) => BridgeOutcome::Reply(
                        serde_json::json!({
                            "t": "pluginUninstallResult",
                            "ok": false,
                            "error": e,
                        })
                        .to_string(),
                    ),
                }
            }
            // ---- A.21 会议域（会话骨架 16 条：模式开关 / 草稿建会 / 状态机 / 状态·历史 / 打开 / 改名 / 录音开关）----
            //
            // 设计取舍（台账 §1.4）：新架构零音频栈、零 ASR、零 LLM，故本轮只移植老架构
            // 会议域中**与音频/ASR/LLM/DB 无关**的会话骨架（模型 + 三级存储树 + 状态机 +
            // 落盘恢复 + 历史扫描 + 打开 + 改名）。录音/转写类命令按老架构**同一条失败
            // 路径**如实回包（绝不静默丢包——老架构这几条恒有回包，前端在等对账）。
            "meetingModeOn" => {
                self.meeting_mode = true;
                BridgeOutcome::Reply(self.meeting_action("modeOn", true, None))
            }
            "meetingModeOff" => {
                self.meeting_mode = false;
                BridgeOutcome::Reply(self.meeting_action("modeOff", true, None))
            }
            // meetingCreateDraft：建草稿会（分配三级目录 + meeting.json 落盘，不启动计时）
            "meetingCreateDraft" => {
                let project = v
                    .get("project")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .trim();
                if project.chars().count() > crate::meeting::MEETING_PROJECT_MAX {
                    return BridgeOutcome::Silent;
                }
                let Some(title) = v
                    .get("title")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                else {
                    return BridgeOutcome::Silent;
                };
                if title.is_empty() || title.chars().count() > crate::meeting::MEETING_TITLE_MAX {
                    return BridgeOutcome::Silent;
                }
                let Ok(participants) = crate::meeting::parse_participants(v.get("participants"))
                else {
                    return BridgeOutcome::Silent;
                };
                BridgeOutcome::Reply(self.meeting_create_draft(project, title, participants))
            }
            // meetingStartDraft：草稿 → recording + 开录音（本构建录音不可用 → 老架构
            // 「录音启动失败」同一条路径：ok:true + error + error 事件）
            "meetingStartDraft" => match meeting_inbound_id(&v) {
                Some(id) => self.meeting_start_draft(&id),
                None => BridgeOutcome::Silent,
            },
            "meetingUpdateParticipants" => {
                let Some(id) = meeting_inbound_id(&v) else {
                    return BridgeOutcome::Silent;
                };
                let Ok(participants) = crate::meeting::parse_participants(v.get("participants"))
                else {
                    return BridgeOutcome::Silent;
                };
                BridgeOutcome::Reply(self.meeting_update_participants(&id, participants))
            }
            "meetingPause" => self.meeting_ev(crate::meeting::MeetingEv::Pause, "pause"),
            "meetingResume" => self.meeting_ev(crate::meeting::MeetingEv::Resume, "resume"),
            "meetingStop" => self.meeting_ev(crate::meeting::MeetingEv::Stop, "stop"),
            "meetingCancel" => self.meeting_ev(crate::meeting::MeetingEv::Cancel, "cancel"),
            // meetingStatus：事件丢失兜底轮询的对账源（无会话 = idle 全零，仍回包）
            "meetingStatus" => BridgeOutcome::Reply(self.meeting_status_reply()),
            // meetingNotes：手工记录镜像落盘（notes.md 原子写；结束后仍受理）
            "meetingNotes" => {
                let Some(text) = v.get("text").and_then(serde_json::Value::as_str) else {
                    return BridgeOutcome::Silent;
                };
                BridgeOutcome::Reply(self.meeting_notes(text))
            }
            // meetingList：历史列表（最新优先，含 done/cancelled 供查看纪要/回放）
            "meetingList" => BridgeOutcome::Reply(self.meeting_list_reply()),
            // meetingOpen：历史进入/恢复（载入会话 + 转写/笔记/纪要快照一次下发）
            "meetingOpen" => {
                let Some(id) = v
                    .get("id")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                else {
                    return BridgeOutcome::Silent;
                };
                if id.is_empty() || id.chars().count() > crate::meeting::MEETING_ID_MAX {
                    return BridgeOutcome::Silent;
                }
                self.meeting_open(id)
            }
            // meetingRename：主题 → 会话目录名（消毒 + 同层冲突去重；幂等 ok）
            "meetingRename" => {
                let Some(title) = v.get("title").and_then(serde_json::Value::as_str) else {
                    return BridgeOutcome::Silent;
                };
                BridgeOutcome::Reply(self.meeting_rename(title))
            }
            // meetingRecordOn：本构建无采集管线 → 阶段/目录前置与老架构同文案，
            // 「采集启动失败」缺席如实回报（老架构 start_capture Err 同路径）
            "meetingRecordOn" => BridgeOutcome::Reply(self.meeting_record_on()),
            // meetingRecordOff：未在录 → 幂等 ok（与老架构 handle=None 分支同语义）
            "meetingRecordOff" => {
                BridgeOutcome::Reply(self.meeting_action("recordOff", true, None))
            }
            // ---- A.22 会议域第二批：转写段改写 / 归档 / 定位 / 录音合并 / 检索 / 段级 LLM·ASR 面 ----
            // meetingUpdateTranscript（M3 确认整理）：按 seq 改说话人/正文，失败占位段
            // 经人工修正即转正；回包 + transcript 事件收口（前端草稿以事件为准）
            "meetingUpdateTranscript" => {
                let Some(seq) = v.get("seq").and_then(serde_json::Value::as_u64) else {
                    return BridgeOutcome::Silent;
                };
                let (Some(speaker), Some(text)) = (
                    v.get("speaker").and_then(serde_json::Value::as_str),
                    v.get("text").and_then(serde_json::Value::as_str),
                ) else {
                    return BridgeOutcome::Silent;
                };
                let Ok(seq) = u32::try_from(seq) else {
                    return BridgeOutcome::Silent;
                };
                self.meeting_update_transcript(seq, speaker, text)
            }
            // meetingArchive（M4）：未完结/草稿会话直接落 cancelled（崩溃残留亦可归档）。
            // id 为**纯字符串比对**（老 parse_inbound 只查键在不在，不消毒不截断）——
            // 不参与任何路径拼接，故无需 meetingId 白名单；查不到即「会话不存在或已结束」
            "meetingArchive" => {
                let Some(id) = v.get("id").and_then(serde_json::Value::as_str) else {
                    return BridgeOutcome::Silent;
                };
                self.meeting_archive(id)
            }
            // meetingReveal（M4）：资源管理器定位会话产物（纯文件名 + 目录内二次校验）
            "meetingReveal" => {
                let Some(name) = v.get("name").and_then(serde_json::Value::as_str) else {
                    return BridgeOutcome::Silent;
                };
                BridgeOutcome::Reply(self.meeting_reveal(name))
            }
            // meetingAudioMerge（会议详情「总录音回放」）：切片按序合并为完整录音
            "meetingAudioMerge" => BridgeOutcome::Reply(self.meeting_audio_merge()),
            // meetingSearch（Task 7）：lexical 走纯 Rust 词法扫描；semantic/hybrid
            // 按老架构同形显式降级（不伪造向量结果、不退化为静默丢包）
            "meetingSearch" => {
                let Some(query) = v.get("query").and_then(serde_json::Value::as_str) else {
                    return BridgeOutcome::Silent;
                };
                let Some(mode) = v.get("mode").and_then(serde_json::Value::as_str) else {
                    return BridgeOutcome::Silent;
                };
                if !matches!(mode, "lexical" | "semantic" | "hybrid") {
                    return BridgeOutcome::Silent;
                }
                let project = v.get("project").and_then(serde_json::Value::as_str);
                let limit = v.get("limit").and_then(serde_json::Value::as_u64);
                BridgeOutcome::Reply(self.meeting_search(query, mode, project, limit))
            }
            // meetingRetrySeg（单段重转）：守卫链与老架构逐条一致；本构建无 ASR 栈
            // ⇒ 走到「ASR 未配置」老文案（与老架构未配置态同一条失败路径）
            "meetingRetrySeg" => {
                let (Some(id), Some(seq)) = (
                    meeting_inbound_id(&v),
                    v.get("seq").and_then(serde_json::Value::as_u64),
                ) else {
                    return BridgeOutcome::Silent;
                };
                let Ok(seq) = u32::try_from(seq) else {
                    return BridgeOutcome::Silent;
                };
                BridgeOutcome::Reply(self.meeting_retry_seg(&id, seq))
            }
            // meetingTranslateSeg（段级翻译）：守卫链逐条一致；本构建无 LLM 配置面
            "meetingTranslateSeg" => {
                let (Some(id), Some(seq)) = (
                    meeting_inbound_id(&v),
                    v.get("seq").and_then(serde_json::Value::as_u64),
                ) else {
                    return BridgeOutcome::Silent;
                };
                let Ok(seq) = u32::try_from(seq) else {
                    return BridgeOutcome::Silent;
                };
                BridgeOutcome::Reply(self.meeting_translate_seg(&id, seq))
            }
            // meetingSummarize（M3 LLM 双源总结）：笔记/标题/参会人落盘这半边与老架构
            // 逐字一致（含 busy 门控）；LLM 调用半边缺席 ⇒ 回老架构「LLM 未配置」失败包
            "meetingSummarize" => {
                let Some(text) = v.get("text").and_then(serde_json::Value::as_str) else {
                    return BridgeOutcome::Silent;
                };
                let title = v.get("title").and_then(serde_json::Value::as_str);
                let participants = match v.get("participants") {
                    None | Some(serde_json::Value::Null) => None,
                    Some(serde_json::Value::Array(list)) => {
                        let mut names = Vec::with_capacity(list.len());
                        for item in list {
                            match item.as_str() {
                                Some(s) => names.push(s.to_string()),
                                None => return BridgeOutcome::Silent,
                            }
                        }
                        Some(names)
                    }
                    Some(_) => return BridgeOutcome::Silent,
                };
                self.meeting_summarize(text, title, participants)
            }
            _ => BridgeOutcome::Silent,
        }
    }

    /* ---------- A.21 会议域助手（老 meeting_host.rs flow_meeting_* 的同序移植） ---------- */

    /// 会议存储根：`editor.meetingStorageDir`（设置→存储自定义，非空生效）>
    /// `<数据根>\meetings`（缺省）。老架构另有一层 SQLite 配置库（M6 起权威）与
    /// 迁移历史多根；新架构无配置库、无迁移史 ⇒ 单根（台账 §1.4 登记）。
    fn meeting_root(&self) -> Option<PathBuf> {
        let custom = self
            .store
            .editor()
            .get("meetingStorageDir")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(PathBuf::from);
        custom.or_else(|| self.store.root().map(|r| r.join("meetings")))
    }

    /// 会议动作统一回包：state/seconds 取当前会话快照（前端据此对账本地计时）。
    /// 无会话 = idle/0 —— 与老 `meeting_reply_action` 同口径（含失败时补「操作失败」）
    fn meeting_action(&self, action: &str, ok: bool, error: Option<&str>) -> String {
        match self.meeting.as_ref() {
            Some(s) => crate::meeting::out_action_result(
                action,
                s.phase.as_str(),
                s.elapsed_secs(crate::meeting::now_unix()),
                if ok { error } else { error.or(Some("操作失败")) },
            ),
            None => crate::meeting::out_action_result(action, "idle", 0, error),
        }
    }

    /// 会议事件（seq 会话内单调递增；老 `meeting_push_event` 同语义）
    fn meeting_event(&mut self, kind: &str, payload: serde_json::Value) -> String {
        self.meeting_seq += 1;
        crate::meeting::out_event(self.meeting_seq, kind, payload)
    }

    /// 当前会话落盘（错误上抛给调用方转 actionResult）
    fn meeting_save(&self) -> Result<(), String> {
        match (self.meeting_dir.as_deref(), self.meeting.as_ref()) {
            (Some(dir), Some(s)) => crate::meeting::save_session_atomic(dir, s),
            _ => Ok(()),
        }
    }

    /// meetingCreateDraft（老 `flow_meeting_create_draft` 同序）：活跃会议拒绝 →
    /// 存储根 → 三级目录独占分配 → meeting.json 原子落盘 → 内存发布
    fn meeting_create_draft(
        &mut self,
        project: &str,
        title: &str,
        participants: Vec<crate::meeting::Participant>,
    ) -> String {
        if self
            .meeting
            .as_ref()
            .map(|s| s.phase.is_active())
            .unwrap_or(false)
        {
            return crate::meeting::out_create_result(
                None,
                None,
                None,
                Some("已有进行中的会议，请先结束或取消"),
            );
        }
        let Some(root) = self.meeting_root() else {
            return crate::meeting::out_create_result(None, None, None, Some("存储根不可用"));
        };
        let (y, m, d, hh, mm, ss) = crate::meeting::local_now_parts();
        let base_id = crate::meeting::stamp_str(y, m, d, hh, mm, ss);
        let date = crate::meeting::date_str(y, m, d);
        let (dir, id) = match crate::meeting::allocate_session_dir(&root, project, &date, &base_id) {
            Ok(v) => v,
            Err(e) => return crate::meeting::out_create_result(None, None, None, Some(&e)),
        };
        let session = crate::meeting::MeetingSession::create_draft(
            id.clone(),
            crate::meeting::sanitize_component(project),
            title.to_string(),
            participants,
            crate::meeting::now_unix(),
        );
        if let Err(e) = crate::meeting::save_session_atomic(&dir, &session) {
            // 落盘失败回滚刚分配的空目录（老架构同做法，不留半截会话）
            let _ = std::fs::remove_dir(&dir);
            return crate::meeting::out_create_result(None, None, None, Some(&e));
        }
        self.meeting_seq = 0;
        self.meeting = Some(session);
        self.meeting_dir = Some(dir.clone());
        crate::meeting::out_create_result(
            Some(&id),
            Some(dir.to_string_lossy().as_ref()),
            Some("draft"),
            None,
        )
    }

    /// meetingStartDraft：草稿 → recording 落盘 + stateChanged + 开录音。
    /// 本构建无采集管线 ⇒ 走老架构「录音启动失败」同一条路径：`ok:true` + `error`
    /// 文案 + `error` 事件，**阶段不回退**（老架构 flow_meeting_start_draft 亦如此）。
    fn meeting_start_draft(&mut self, meeting_id: &str) -> BridgeOutcome {
        let Some(dir) = self.meeting_dir.clone() else {
            return BridgeOutcome::Reply(self.meeting_action("start", false, Some("会话目录缺失")));
        };
        let updated = match crate::meeting::prepare_start_draft(
            self.meeting.as_ref(),
            meeting_id,
            crate::meeting::now_unix(),
        ) {
            Ok(u) => u,
            Err(e) => return BridgeOutcome::Reply(self.meeting_action("start", false, Some(&e))),
        };
        if let Err(e) = crate::meeting::save_session_atomic(&dir, &updated) {
            return BridgeOutcome::Reply(self.meeting_action("start", false, Some(&e)));
        }
        if self.meeting.as_ref().map(|s| s.id.as_str()) != Some(meeting_id) {
            return BridgeOutcome::Reply(self.meeting_action(
                "start",
                false,
                Some("打开的会议已变化"),
            ));
        }
        self.meeting = Some(updated);
        let mut out = vec![self.meeting_event(
            "stateChanged",
            serde_json::json!({"state":"recording","meetingId":meeting_id}),
        )];
        out.push(self.meeting_event(
            "error",
            serde_json::json!({ "error": MEETING_NO_AUDIO }),
        ));
        out.push(self.meeting_action("start", true, Some(MEETING_NO_AUDIO)));
        BridgeOutcome::Replies(out)
    }

    /// meetingUpdateParticipants（老 `flow_meeting_update_participants` 同序）
    fn meeting_update_participants(
        &mut self,
        meeting_id: &str,
        participants: Vec<crate::meeting::Participant>,
    ) -> String {
        let Some(dir) = self.meeting_dir.clone() else {
            return self.meeting_action("updateParticipants", false, Some("会话目录缺失"));
        };
        let updated = match self.meeting.as_ref() {
            None => {
                return self.meeting_action("updateParticipants", false, Some("无打开的会议"))
            }
            Some(current) => {
                if current.id != meeting_id {
                    return self.meeting_action(
                        "updateParticipants",
                        false,
                        Some("会议标识不匹配"),
                    );
                }
                let mut u = current.clone();
                u.participants = participants;
                u
            }
        };
        if let Err(e) = crate::meeting::save_session_atomic(&dir, &updated) {
            return self.meeting_action("updateParticipants", false, Some(&e));
        }
        if self.meeting.as_ref().map(|s| s.id.as_str()) != Some(meeting_id) {
            return self.meeting_action("updateParticipants", false, Some("打开的会议已变化"));
        }
        self.meeting = Some(updated);
        self.meeting_action("updateParticipants", true, None)
    }

    /// pause / resume / stop / cancel 共用（老 `flow_meeting_ev`）：状态机转移 →
    /// meeting.json 落盘 → stateChanged 事件。本构建无采集、无待转写 ⇒ Stop 后
    /// 立即 Finish（等价老架构「纯手工记录」分支：`finish_meeting_now`）。
    fn meeting_ev(&mut self, ev: crate::meeting::MeetingEv, action: &str) -> BridgeOutcome {
        let now = crate::meeting::now_unix();
        let Some(session) = self.meeting.as_mut() else {
            return BridgeOutcome::Reply(self.meeting_action(action, false, Some("无进行中的会议")));
        };
        match crate::meeting::advance(session, ev, now) {
            crate::meeting::MeetingOut::Error(e) => {
                BridgeOutcome::Reply(self.meeting_action(action, false, Some(&e)))
            }
            crate::meeting::MeetingOut::StateChanged(phase) => {
                if let Err(e) = self.meeting_save() {
                    return BridgeOutcome::Reply(self.meeting_action(action, false, Some(&e)));
                }
                let mut out = vec![self.meeting_event(
                    "stateChanged",
                    serde_json::json!({ "state": phase.as_str() }),
                )];
                if phase == crate::meeting::Phase::Stopping {
                    let finished = match self.meeting.as_mut() {
                        Some(s) => {
                            crate::meeting::advance(s, crate::meeting::MeetingEv::Finish, now)
                        }
                        None => crate::meeting::MeetingOut::Error("无会话".into()),
                    };
                    if let crate::meeting::MeetingOut::StateChanged(done) = finished {
                        if let Err(e) = self.meeting_save() {
                            return BridgeOutcome::Reply(
                                self.meeting_action(action, false, Some(&e)),
                            );
                        }
                        out.push(self.meeting_event(
                            "stateChanged",
                            serde_json::json!({ "state": done.as_str() }),
                        ));
                    }
                }
                out.push(self.meeting_action(action, true, None));
                BridgeOutcome::Replies(out)
            }
        }
    }

    /// meetingStatus：事件丢失兜底轮询的对账源（无会话 = idle 全零，仍回包）。
    /// `localEngine.bundled/running` 恒 false、`llmConfigured` 恒 false —— 本构建
    /// 无 ASR/LLM 栈，如实上报（老架构缺省键容忍语义下前端按「未就绪」展示）
    fn meeting_status_reply(&self) -> String {
        match self.meeting.as_ref() {
            Some(s) => {
                let transcripts: Vec<serde_json::Value> = s
                    .transcripts
                    .iter()
                    .map(crate::meeting::TranscriptPara::to_json)
                    .collect();
                let participants: Vec<serde_json::Value> = s
                    .participants
                    .iter()
                    .map(crate::meeting::Participant::to_json)
                    .collect();
                let recordings = self
                    .meeting_dir
                    .as_deref()
                    .map(crate::meeting::recordings)
                    .unwrap_or_default();
                crate::meeting::out_status_result(
                    s.phase.as_str(),
                    s.elapsed_secs(crate::meeting::now_unix()),
                    s.chunks_done,
                    s.chunks_total,
                    s.last_transcript.as_deref(),
                    &serde_json::json!(transcripts),
                    &serde_json::json!(participants),
                    s.created_at,
                    &serde_json::json!(recordings),
                    &crate::meeting::local_engine_status(),
                    false,
                )
            }
            None => crate::meeting::out_status_result(
                "idle",
                0,
                0,
                0,
                None,
                &serde_json::json!([]),
                &serde_json::json!([]),
                0,
                &serde_json::json!([]),
                &crate::meeting::local_engine_status(),
                false,
            ),
        }
    }

    /// meetingNotes：手工记录镜像落盘（结束后仍受理，仅要求会话目录存在）
    fn meeting_notes(&self, text: &str) -> String {
        match self.meeting_dir.as_deref() {
            Some(dir) => match crate::meeting::save_notes(dir, text) {
                Ok(()) => self.meeting_action("notes", true, None),
                Err(e) => self.meeting_action("notes", false, Some(&e)),
            },
            None => self.meeting_action("notes", false, Some("无进行中的会议")),
        }
    }

    /// meetingList：历史列表（最新优先，含 done/cancelled —— 供「查看纪要/回放」）
    fn meeting_list_reply(&self) -> String {
        let Some(root) = self.meeting_root() else {
            return crate::meeting::out_list_result(&serde_json::json!([]));
        };
        let sessions: Vec<serde_json::Value> = crate::meeting::find_sessions(&root, false)
            .iter()
            .map(|(dir, s)| {
                serde_json::json!({
                    "id": s.id, "phase": s.phase.as_str(), "title": s.title,
                    "project": s.project, "startedUnix": s.started_unix,
                    "endedUnix": s.ended_unix,
                    "chunksDone": s.chunks_done, "chunksTotal": s.chunks_total,
                    "participants": s.participants.iter()
                        .map(crate::meeting::Participant::to_json).collect::<Vec<_>>(),
                    "recordings": crate::meeting::recordings(dir),
                    "hasMinutes": dir.join("minutes.md").is_file(),
                    "dir": dir.to_string_lossy(),
                    "draft": s.phase == crate::meeting::Phase::Draft,
                    "createdAt": s.created_at,
                })
            })
            .collect();
        crate::meeting::out_list_result(&serde_json::json!(sessions))
    }

    /// meetingOpen：历史进入/恢复——载入会话 + 转写/笔记/纪要快照一次下发。
    /// 已有活跃会话时拒绝（防列表误入第二会话挂起管线）。
    /// **单次取锁快照再序列化**：老架构曾因同一实参列表多次取 MEETING 自锁死（P0）。
    fn meeting_open(&mut self, id: &str) -> BridgeOutcome {
        let fail = |error: &str| {
            crate::meeting::out_open_result(
                "",
                "",
                "",
                0,
                "",
                None,
                &serde_json::json!([]),
                &serde_json::json!([]),
                0,
                &serde_json::json!([]),
                Some(error),
            )
        };
        if self
            .meeting
            .as_ref()
            .map(|s| s.phase.is_active())
            .unwrap_or(false)
        {
            return BridgeOutcome::Reply(fail("已有进行中的会议，请先结束或退出"));
        }
        let Some(root) = self.meeting_root() else {
            return BridgeOutcome::Reply(fail("存储根不可用"));
        };
        let Some((dir, mut s)) = crate::meeting::find_session_by_id(&root, id) else {
            return BridgeOutcome::Reply(fail("会话不存在"));
        };
        let seconds = s.elapsed_secs(s.ended_unix.unwrap_or_else(crate::meeting::now_unix));
        let transcripts: Vec<serde_json::Value> = s
            .transcripts
            .iter()
            .map(crate::meeting::TranscriptPara::to_json)
            .collect();
        let notes = crate::meeting::load_notes(&dir);
        let minutes = crate::meeting::load_minutes(&dir);
        let recordings = crate::meeting::recordings(&dir);
        // 未完结会话：切片序号续号（老架构另按 WAV 时长排队重转；本构建无切片 ⇒ 恒 0）
        if s.phase.is_active() {
            s.chunk_seq = recordings
                .iter()
                .filter_map(|n| crate::meeting::parse_chunk_seq(n))
                .max()
                .unwrap_or(0);
        }
        let _ = crate::meeting::save_session_atomic(&dir, &s);
        let phase = s.phase.as_str().to_string();
        let participants: Vec<serde_json::Value> = s
            .participants
            .iter()
            .map(crate::meeting::Participant::to_json)
            .collect();
        let created_at = s.created_at;
        self.meeting = Some(s);
        self.meeting_dir = Some(dir.clone());
        let event = self.meeting_event("stateChanged", serde_json::json!({ "state": phase }));
        BridgeOutcome::Replies(vec![
            event,
            crate::meeting::out_open_result(
                id,
                &dir.to_string_lossy(),
                &phase,
                seconds,
                &notes,
                minutes.as_deref(),
                &serde_json::json!(transcripts),
                &serde_json::json!(participants),
                created_at,
                &serde_json::json!(recordings),
                None,
            ),
        ])
    }

    /// meetingRename：主题 → 会话目录名（消毒 + 同层冲突去重；空标题/同名 = 幂等 ok）。
    /// 活跃会话亦可改名（切片/落盘均经 meeting_dir 动态取目录，无悬垂句柄窗口）。
    fn meeting_rename(&mut self, title: &str) -> String {
        let Some(dir) = self.meeting_dir.clone() else {
            return self.meeting_action("rename", false, Some("无打开的会议"));
        };
        let Some(parent) = dir.parent().map(Path::to_path_buf) else {
            return self.meeting_action("rename", false, Some("会话目录异常"));
        };
        let current = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let Some(target) =
            crate::meeting::rename_target(&current, title, &|n: &str| parent.join(n).exists())
        else {
            return self.meeting_action("rename", true, None);
        };
        match std::fs::rename(&dir, parent.join(&target)) {
            Ok(()) => {
                let new_dir = parent.join(&target);
                self.meeting_dir = Some(new_dir.clone());
                if let Some(s) = self.meeting.as_ref() {
                    if let Err(e) = crate::meeting::save_session_atomic(&new_dir, s) {
                        return self.meeting_action("rename", false, Some(&e));
                    }
                }
                self.meeting_action("rename", true, None)
            }
            Err(e) => self.meeting_action("rename", false, Some(&format!("重命名失败: {e}"))),
        }
    }

    /// meetingRecordOn：阶段/目录前置与老架构同文案；采集启动缺席如实回报
    /// （等价老架构 `meeting_audio::start_capture` Err 分支）
    fn meeting_record_on(&self) -> String {
        let phase = self
            .meeting
            .as_ref()
            .map(|s| s.phase)
            .unwrap_or(crate::meeting::Phase::Idle);
        if phase != crate::meeting::Phase::Recording {
            return self.meeting_action("recordOn", false, Some("仅进行中的会议可开录音"));
        }
        if self.meeting_dir.is_none() {
            return self.meeting_action("recordOn", false, Some("会话目录缺失"));
        }
        self.meeting_action("recordOn", false, Some(MEETING_NO_AUDIO))
    }

    /* ---------- A.22 会议域助手（第二批） ---------- */

    /// meetingUpdateTranscript（老 `flow_meeting_update_transcript` 同序）：改段 →
    /// 落盘 → 复核会话未变 → transcript 事件（前端以事件收口草稿）
    fn meeting_update_transcript(&mut self, seq: u32, speaker: &str, text: &str) -> BridgeOutcome {
        let Some(dir) = self.meeting_dir.clone() else {
            return BridgeOutcome::Reply(self.meeting_action(
                "updateTranscript",
                false,
                Some("无进行中的会议"),
            ));
        };
        let updated = match self.meeting.as_ref() {
            None => {
                return BridgeOutcome::Reply(self.meeting_action(
                    "updateTranscript",
                    false,
                    Some("无进行中的会议"),
                ))
            }
            Some(current) => {
                let mut u = current.clone();
                if !crate::meeting::update_transcript(&mut u, seq, speaker, text) {
                    return BridgeOutcome::Reply(self.meeting_action(
                        "updateTranscript",
                        false,
                        Some("转写段不存在"),
                    ));
                }
                u
            }
        };
        if let Err(e) = crate::meeting::save_session_atomic(&dir, &updated) {
            return BridgeOutcome::Reply(self.meeting_action("updateTranscript", false, Some(&e)));
        }
        if self.meeting.as_ref().map(|s| s.id.as_str()) != Some(updated.id.as_str()) {
            return BridgeOutcome::Reply(self.meeting_action(
                "updateTranscript",
                false,
                Some("打开的会议已变化"),
            ));
        }
        self.meeting = Some(updated);
        let payload = match self.meeting.as_ref().and_then(|s| {
            s.transcripts.iter().find(|p| p.seq == seq)
        }) {
            Some(p) => p.to_json(),
            None => serde_json::json!({}),
        };
        let event = self.meeting_event("transcript", payload);
        BridgeOutcome::Replies(vec![
            event,
            self.meeting_action("updateTranscript", true, None),
        ])
    }

    /// meetingArchive（老 `flow_meeting_archive` 同序）：仅草稿/未完结可归档
    /// （`archive_disposition` 语义：已完成/已取消 → 「会话不存在或已结束」）；
    /// 目标即当前会话时先重读盘上最新版本再落 cancelled，避免覆盖并发写入
    fn meeting_archive(&mut self, id: &str) -> BridgeOutcome {
        let Some(root) = self.meeting_root() else {
            return BridgeOutcome::Reply(self.meeting_action(
                "archive",
                false,
                Some("存储根不可用"),
            ));
        };
        let Some((dir, mut s)) = crate::meeting::find_session_by_id(&root, id) else {
            return BridgeOutcome::Reply(self.meeting_action(
                "archive",
                false,
                Some("会话不存在或已结束"),
            ));
        };
        if s.phase != crate::meeting::Phase::Draft && !s.phase.is_active() {
            return BridgeOutcome::Reply(self.meeting_action(
                "archive",
                false,
                Some("会话不存在或已结束"),
            ));
        }
        let is_current = self.meeting.as_ref().map(|m| m.id.as_str()) == Some(id);
        if is_current {
            if let Ok(latest) = crate::meeting::load_session(&dir) {
                s = latest;
            }
        }
        s.phase = crate::meeting::Phase::Cancelled;
        s.ended_unix = Some(crate::meeting::now_unix());
        if let Err(e) = crate::meeting::save_session_atomic(&dir, &s) {
            return BridgeOutcome::Reply(self.meeting_action("archive", false, Some(&e)));
        }
        let mut out = Vec::new();
        if is_current {
            self.meeting = Some(s);
            self.meeting_dir = Some(dir);
            out.push(self.meeting_event(
                "stateChanged",
                serde_json::json!({"state":"cancelled","meetingId":id}),
            ));
        }
        out.push(self.meeting_action("archive", true, None));
        BridgeOutcome::Replies(out)
    }

    /// meetingReveal（老 `flow_meeting_reveal` 同序）：纯文件名 + canonicalize 双重
    /// 校验（拒相对路径逃逸/符号链接越出），文件须已存在
    fn meeting_reveal(&self, name: &str) -> String {
        if name.is_empty() || name.contains('\\') || name.contains('/') || name.contains("..") {
            return self.meeting_action("reveal", false, Some("非法文件名"));
        }
        let Some(dir) = self.meeting_dir.clone() else {
            return self.meeting_action("reveal", false, Some("无进行中的会议"));
        };
        let dir_canon = match std::fs::canonicalize(&dir) {
            Ok(p) => p,
            Err(e) => {
                return self.meeting_action(
                    "reveal",
                    false,
                    Some(&format!("会话目录不可解析: {e}")),
                )
            }
        };
        let path = dir_canon.join(name);
        match std::fs::canonicalize(&path) {
            Ok(p) if p.parent() == Some(dir_canon.as_path()) && p.is_file() => {
                appio::reveal_in_explorer(&p.to_string_lossy());
                self.meeting_action("reveal", true, None)
            }
            _ => self.meeting_action("reveal", false, Some("文件不存在或越出会话目录")),
        }
    }

    /// meetingAudioMerge（老 `flow_meeting_audio_merge` 同序）：并发合并门控 +
    /// 合并产物落会话目录（`recording-full.wav`，非 `chunk-NNN` 命名故不污染切片账目）
    fn meeting_audio_merge(&self) -> String {
        let (Some(dir), Some(s)) = (self.meeting_dir.as_ref(), self.meeting.as_ref()) else {
            return crate::meeting::out_audio_merge_result("", Some("无打开的会议"));
        };
        if MEETING_MERGE_BUSY.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return crate::meeting::out_audio_merge_result(&s.id, Some("正在合并录音，请稍候"));
        }
        let reply = match crate::meeting::merge_full_recording(dir) {
            Ok(_) => crate::meeting::out_audio_merge_result(&s.id, None),
            Err(e) => crate::meeting::out_audio_merge_result(
                &s.id,
                Some(&format!("录音合并失败: {e}")),
            ),
        };
        MEETING_MERGE_BUSY.store(false, std::sync::atomic::Ordering::SeqCst);
        reply
    }

    /// meetingSearch（老 `flow_meeting_search` 同形）：semantic 显式降级（无向量索引，
    /// 不伪造结果）；hybrid 按 lexical 执行并标 degraded；lexical 走纯 Rust 词法扫描
    fn meeting_search(
        &self,
        query: &str,
        mode: &str,
        project: Option<&str>,
        limit: Option<u64>,
    ) -> String {
        if mode == "semantic" {
            return crate::meeting::out_search_result(
                query,
                mode,
                &serde_json::json!([]),
                true,
                Some("CapabilityUnavailable: 语义检索未启用（无向量索引）"),
            );
        }
        let limit = limit.unwrap_or(50).clamp(1, 200) as usize;
        let Some(root) = self.meeting_root() else {
            return crate::meeting::out_search_result(
                query,
                mode,
                &serde_json::json!([]),
                true,
                Some("存储根不可用，已降级本地检索"),
            );
        };
        let items: Vec<serde_json::Value> = crate::meeting::search_sessions(&root, query, project, limit)
            .iter()
            .map(crate::meeting::SearchItem::to_json)
            .collect();
        let degraded_note = if mode == "hybrid" {
            Some("hybrid 语义部分未启用，已按 lexical 执行")
        } else {
            None
        };
        crate::meeting::out_search_result(
            query,
            mode,
            &serde_json::json!(items),
            degraded_note.is_some(),
            degraded_note,
        )
    }

    /// meetingRetrySeg（老 `flow_meeting_retry_seg` 守卫链逐条移植）：无会话 →
    /// 「无打开的会议」；切片文件缺失 → 「音频切片不存在，无法重转」；会话已换 →
    /// 「打开的会议已变化」；该段已成功 → 「该段已转写成功」。
    /// 前置全过后本构建无 ASR 栈 ⇒ 回老架构「ASR 未配置」文案（同一条失败路径）
    fn meeting_retry_seg(&self, meeting_id: &str, seq: u32) -> String {
        let Some(dir) = self.meeting_dir.clone() else {
            return self.meeting_action("retrySeg", false, Some("无打开的会议"));
        };
        if !dir.join(crate::meeting::chunk_name(seq)).is_file() {
            return self.meeting_action("retrySeg", false, Some("音频切片不存在，无法重转"));
        }
        let Some(cur) = self.meeting.as_ref() else {
            return self.meeting_action("retrySeg", false, Some("无打开的会议"));
        };
        if cur.id != meeting_id {
            return self.meeting_action("retrySeg", false, Some("打开的会议已变化"));
        }
        if cur.transcripts.iter().any(|p| p.seq == seq && p.ok) {
            return self.meeting_action("retrySeg", false, Some("该段已转写成功"));
        }
        self.meeting_action("retrySeg", false, Some(MEETING_NO_ASR))
    }

    /// meetingTranslateSeg（老 `flow_meeting_translate_seg` 守卫链逐条移植）。
    /// 本构建无会议设置面 ⇒ `translateLang` 恒 `off`（老架构缺省值），故默认态下
    /// 与老架构逐字同包；即便配置面补上，LLM 调用面仍缺席 ⇒ 回「LLM 未配置」文案
    fn meeting_translate_seg(&self, meeting_id: &str, seq: u32) -> String {
        let target = self
            .meeting_translate_lang()
            .unwrap_or_else(|| "off".to_string());
        if target != "zh" && target != "en" {
            return self.meeting_action(
                "translateSeg",
                false,
                Some("未开启翻译（会议设置 → 纪要生成 → 译文语言）"),
            );
        }
        let Some(_dir) = self.meeting_dir.clone() else {
            return self.meeting_action("translateSeg", false, Some("无打开的会议"));
        };
        let Some(cur) = self.meeting.as_ref() else {
            return self.meeting_action("translateSeg", false, Some("无打开的会议"));
        };
        if cur.id != meeting_id {
            return self.meeting_action("translateSeg", false, Some("打开的会议已变化"));
        }
        let Some(p) = cur.transcripts.iter().find(|p| p.seq == seq) else {
            return self.meeting_action("translateSeg", false, Some("转写段不存在"));
        };
        if !p.ok {
            return self.meeting_action("translateSeg", false, Some("该段转写失败，请先重试转写"));
        }
        if p.text.trim().is_empty() {
            return self.meeting_action("translateSeg", false, Some("该段无正文可翻译"));
        }
        self.meeting_action("translateSeg", false, Some(MEETING_NO_LLM))
    }

    /// 译文目标语言（会议设置面；本构建无配置库 ⇒ None = 老架构缺省 `off`）。
    /// A.23 落地会议设置后此函数改读设置子树，守卫链与回包形状不变
    fn meeting_translate_lang(&self) -> Option<String> {
        self.store
            .editor()
            .get("meeting")
            .and_then(|m| m.get("translateLang"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_string)
    }

    /// meetingSummarize（老 `flow_meeting_summarize` 前置半段逐字移植）：busy 门控 →
    /// 无会话/目录 → 笔记落盘 + 标题/参会人覆盖落盘 → （老架构在此起 LLM 线程）。
    /// 本构建无 LLM 调用面 ⇒ 回老架构「LLM 未配置」同形失败包（`meetingSummaryResult`
    /// `ok:false` + error），笔记与元信息**已生效**——与老架构未配置态行为一致
    fn meeting_summarize(
        &mut self,
        notes: &str,
        title: Option<&str>,
        participants: Option<Vec<String>>,
    ) -> BridgeOutcome {
        if MEETING_SUMMARY_BUSY.swap(true, std::sync::atomic::Ordering::AcqRel) {
            return BridgeOutcome::Reply(self.meeting_action(
                "summarize",
                false,
                Some("纪要正在生成，请等待完成"),
            ));
        }
        let result = (|| -> Result<(PathBuf, crate::meeting::MeetingSession), String> {
            let dir = self.meeting_dir.clone().ok_or("无进行中的会议")?;
            let current = self.meeting.as_ref().ok_or("无进行中的会议")?;
            let mut snapshot = current.clone();
            if let Some(title) = title {
                snapshot.title = title.to_string();
            }
            if let Some(names) = participants {
                snapshot.participants = names
                    .into_iter()
                    .map(|name| crate::meeting::Participant {
                        name,
                        organization: String::new(),
                        title: String::new(),
                        contact: String::new(),
                    })
                    .collect();
            }
            crate::meeting::save_notes(&dir, notes)?;
            crate::meeting::save_session_atomic(&dir, &snapshot)?;
            Ok((dir, snapshot))
        })();
        let (_dir, session) = match result {
            Ok(pair) => pair,
            Err(e) => {
                MEETING_SUMMARY_BUSY.store(false, std::sync::atomic::Ordering::Release);
                return BridgeOutcome::Reply(self.meeting_action("summarize", false, Some(&e)));
            }
        };
        self.meeting = Some(session.clone());
        MEETING_SUMMARY_BUSY.store(false, std::sync::atomic::Ordering::Release);
        BridgeOutcome::Reply(crate::meeting::out_summary_result(
            &session.id,
            None,
            None,
            Some(MEETING_NO_LLM),
        ))
    }

    /// 启动下发序列（对齐老架构 Init 后的同序多包）：
    /// init → sessionRestore → workspaceRoot（上次工作区仍在才发）→ recoveryCandidates
    fn init_sequence(&self) -> Vec<String> {
        let mut out = vec![r#"{"t":"init","ok":true}"#.to_string()];
        let session = crate::appstore::load_session(self.store.root());
        out.push(
            serde_json::json!({ "t": "sessionRestore", "session": session }).to_string(),
        );
        // 上次工作区自动恢复：目录仍存在才复用 workspaceRoot 回包展开侧栏
        // （老架构 main.rs 同判据：不写回 settings，避免启动写盘）
        if let Some((path, _)) = self.store.recent_workspaces().first() {
            if appio::dir_exists(path) {
                out.push(serde_json::json!({ "t": "workspaceRoot", "path": path }).to_string());
            }
        }
        if let Some(reply) = crate::appstore::recovery_candidates_reply(self.store.root()) {
            out.push(reply);
        }
        out
    }

    /// 设置工作区根并经 workspaceRoot 回包（老架构 outbound_workspace_root 线形：
    /// path = null 表示取消/目录不存在）。成功时置顶最近工作区并落盘。
    fn set_workspace_root(&mut self, picked: Option<&Path>) -> String {
        match picked {
            Some(p) => {
                let s = p.to_string_lossy().into_owned();
                self.workspace_root = Some(s.clone());
                self.store.push_recent_workspace(&s);
                self.store.persist();
                serde_json::json!({ "t": "workspaceRoot", "path": s }).to_string()
            }
            None => {
                self.workspace_root = None;
                serde_json::json!({ "t": "workspaceRoot", "path": serde_json::Value::Null })
                    .to_string()
            }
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
                Some(path) => match self.open_path(&path) {
                    Ok(()) => {
                        self.push_state();
                        // A.16：原生动作档（非桥臂）同样要通知真实前端 store 建标签
                        let m = self.file_opened_message();
                        if let (Some(c), Some(m)) = (self.chrome.as_mut(), m) {
                            c.push_host(&m);
                        }
                        Ok(())
                    }
                    Err(e) => Err(e),
                },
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
        // DPI：样式表 Px 是逻辑值，视口是物理像素——按 scale 换算，否则整个
        // chrome 在 200% 缩放下只有一半大小（R5 根因，见 Style::scale_all）
        let dpi = scale.0.max(0.25);
        let (lw, lh) = (w as f32 / dpi, h as f32 / dpi);
        let mut tree = chrome.tree().clone();
        tree.resolve_native_styles_scaled(ThemeKind::Dark, lw, lh, dpi);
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
            otree.resolve_native_styles_scaled(ThemeKind::Dark, lw, lh, dpi);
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

impl ApplicationHandler<BgEvent> for AppShell {
    /// A.14：后台线程唤醒 → 在 UI 线程把 outbox 里的回包投给 JS，并请求重绘，
    /// 让 JS 侧派发与上屏不必等下一个输入事件（空闲事件循环本来会一直阻塞）。
    fn user_event(&mut self, _el: &ActiveEventLoop, _event: BgEvent) {
        let posted = deliver_bg(self);
        if std::env::var("CRABPAD_DIAG_BRIDGE").is_ok() {
            println!("diag-bg: user_event 唤醒 → 投递 {posted} 条回包给 JS");
        }
        if posted > 0 {
            if let Some(w) = self.window.as_ref() {
                w.request_redraw();
            }
        }
    }

    fn resumed(&mut self, el: &ActiveEventLoop) {
        if let Some(window) = &self.window {
            window.request_redraw();
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("CrabPad")
            // R6/A.8：**无边框**。老架构即「无边框圆角窗口 + 自绘标题栏」，而
            // App.vue 本就自绘标题栏（– / □ / ✕ / 拖拽全在 JS 侧发桥命令）。
            // 此前用缺省 attributes（带系统边框）→ 系统标题栏与自绘标题栏
            // **双层并存**，观感与老架构不一致。
            // 取舍：winit 无边框窗口仍持有 WS_THICKFRAME（可缩放），边缘缩放保持
            // 原生；拖拽由 JS 标题栏手势 → windowDrag → window.drag_window()，
            // 与四条窗口命令**必须同一增量落地**——否则无边框窗口既不能拖也不能关。
            .with_decorations(false)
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
        // A.14 诊断自检（仅 CRABPAD_DIAG_BG_SEARCH 设置时跑一次）：往真实桥入口
        // 发一条 searchInFiles，验证「后台线程 → 唤醒 → user_event → push_host」
        // 全链路。默认不设置该变量 → 行为零变化（十一帧基线不受扰）。
        if let Ok(root) = std::env::var("CRABPAD_DIAG_BG_SEARCH") {
            maybe_diag_bg_search(self, &root);
        }
        // A.15 多包投递自检（仅 CRABPAD_DIAG_BG_SEARCHFILE 设置时跑一次）
        if let Ok(f) = std::env::var("CRABPAD_DIAG_BG_SEARCHFILE") {
            maybe_diag_bg_searchfile(self, &f);
        }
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
                } else if self.diag_frame {
                    self.frames += 1;
                    if self.frames >= 3 {
                        self.dump_frame_diag();
                        el.exit();
                    }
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
                    let dpi = self.scale.0.max(0.25);
                    tree.resolve_native_styles_scaled(ThemeKind::Dark, w as f32 / dpi, h as f32 / dpi, dpi);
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
                    let dpi = self.scale.0.max(0.25);
                    tree.resolve_native_styles_scaled(ThemeKind::Dark, w as f32 / dpi, h as f32 / dpi, dpi);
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
            8 => "workspace-frame",
            9 => "workspace",
            10 => "tabs",
            _ => "done",
        }
        .to_string();
        let path = format!("{}/app-{name}.bmp", dir.trim_end_matches('/'));
        write_bmp(&path, rw, rh, &data);
        let mut ok = self.shot_assert(&name, rw, rh, &data);
        // 第 11 帧（"tabs"）：结构级断言——标签栏真的落地了。
        // 为何另立一帧：此前十帧全程 0 标签，`.tab`/`.tabbar-actions`/`preview-toggle`
        // 等规则**没有作用对象**，导致 R6/A.3 的 CSS 层实测只改了 150 px，咬合面被误判。
        if step == 10 {
            if let Some(chrome) = self.chrome.as_ref() {
                let t = chrome.tree();
                let bar = !t.node_ids_with_class("tabbar-row").is_empty();
                let tab_ids = t.node_ids_with_class("tab");
                let named = tab_ids
                    .iter()
                    .any(|id| t.node_text(*id).contains("未命名"))
                    || t.find_by_text("未命名").is_some();
                println!(
                    "shot-app: tabs bar={bar} n_tab={} named={named}",
                    tab_ids.len()
                );
                ok = ok && bar && !tab_ids.is_empty() && named;
            } else {
                ok = false;
            }
        }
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
        // R6/A.5：第 11 帧（tabs）也 dump——标签栏带只在该帧存在，CSS 层与手写
        // 注册表的几何差异要读 rect 才判得清（styles.css 声明
        // `.tabbar-row{min-height:34px}` → 逻辑 34 → 物理 68 @scale2）。
        if step == 0 || step == 10 {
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
                // 第 7 帧 = "find"：查找面板画面。
                // 本步**不动状态**——arm 是「下一帧」的预告，改状态会与当前帧断言打架。
                self.request_redraw();
            }
            8 => {
                // 第 8 帧 = "workspace-frame"（过渡）：本步收查找面板 + 打开真实工作区，
                // 映在下一帧。
                //
                // 走宿主真实线形而非 probeUi 直设 store：set_workspace_root 产出
                // workspaceRoot 回包（老架构 outbound_workspace_root 同款），push_host
                // 后 App.vue 的 onHostMessage 置 ui.workspaceRoot + 展开侧栏，
                // WorkspacePane 的 watch 立刻发真实 workspaceList 桥命令——
                // 下一帧 pump_bridge 落 workspaceEntries。即侧栏内容是真目录真链路。
                if let Some(chrome) = self.chrome.as_mut() {
                    let _ = chrome.call_str_ret_arg("probeUi", r#"["findPanelVisible",false]"#);
                }
                if let Some(ws) = self.shot_workspace_dir() {
                    let reply = self.set_workspace_root(Some(&ws));
                    if let Some(chrome) = self.chrome.as_mut() {
                        let fired = chrome.push_host(&reply);
                        println!("shot-app: open_workspace -> {reply} fired={fired}");
                    }
                }
                self.request_redraw();
            }
            9 => {
                // 第 9 帧 = "workspace"：工作区侧栏画面。
                //
                // **双端对账**（R3 血训）：像素断言只能证明「左列有字」，
                // 「永远停在加载中…」也能骗过它。故此处直查 Rust 控件树真值——
                // 必须有 ws-node 行、目录箭头、以及真夹具的文件名文本。
                if let Some(err) = self.shot_workspace_tree_defect() {
                    println!("shot-app: workspace_tree FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() {
                        shot.failures.push("workspace-tree".to_string());
                    }
                } else {
                    let rows = self
                        .chrome
                        .as_ref()
                        .map(|c| c.tree().node_ids_with_class("ws-node").len())
                        .unwrap_or(0);
                    println!("shot-app: workspace_tree PASS ws-node rows={rows}");
                }
                self.request_redraw();
            }
            10 => {
                // 空态 → 标签栏迁移。走 **check-chrome.cjs 已验的那个真实 store 面**
                // （VLINE.probeStore）：newTab() → docs.tabs 变更 → Vue 重渲染 →
                // TabBar（`v-if="docs.tabs.length > 0"`）出现 → ops 回流改 Rust 树。
                // 注：newTab 内部 appendTab 是 async（await loadMonaco），故建标签与
                // 出图要分两拍——本臂建标签，帧 10 出图（R1-B 血训）。
                if let Some(chrome) = self.chrome.as_mut() {
                    let r = chrome.call_str_ret_arg("probeStore", "newTab");
                    println!("shot-app: probeStore(newTab) -> {r}");
                }
                self.request_redraw();
            }
            _ => {
                // A.16 回归锁：启动文件档（`--file` / 双击）**必须**在前端真实 store 里
                // 建出标签。十一帧此前只断言 chrome/覆盖层外观，从不校验这条链路，
                // 以致「宿主打开了文件但前端 store 恒为空」长期无人发现。
                if STARTUP_OPENED.load(std::sync::atomic::Ordering::SeqCst) {
                    let raw = self
                        .chrome
                        .as_mut()
                        .map(|c| c.call_str_ret_arg("probeStore", "paths"))
                        .unwrap_or_default();
                    let paths: Vec<String> = serde_json::from_str::<Vec<serde_json::Value>>(&raw)
                        .unwrap_or_default()
                        .into_iter()
                        .filter_map(|v| v.as_str().map(|s| s.to_string()))
                        .collect();
                    let host: Vec<String> = self
                        .tabs
                        .iter()
                        .filter_map(|t| t.path.as_ref())
                        .map(|p| p.to_string_lossy().into_owned())
                        .collect();
                    let hit = host.iter().any(|h| paths.iter().any(|p| p == h));
                    println!("shot-app: startup_tab 前端 paths={paths:?} 宿主文件标签={host:?}");
                    if !hit {
                        println!(
                            "shot-app: startup_tab FAIL（打开的文件未出现在前端 store＝fileOpened 未达）"
                        );
                        if let Some(shot) = self.shot.as_mut() {
                            shot.failures.push("startup-tab".to_string());
                        }
                    }
                }
                // A.17 回归锁（单一 rope）：**不能**只比「前端文本 == 宿主文本」——
                // 反证实测：不登记时前端会自建一份**内容相同**的 rope，相等断言恒真
                // （等于不会失败的断言）。故改判**行为同一性**：宿主写入 → 前端该路径
                // 的 model 必须立刻看见 → 宿主 undo 还原。缺登记/缺 URI 立刻红。
                if STARTUP_OPENED.load(std::sync::atomic::Ordering::SeqCst) {
                    let host_path = self
                        .tabs
                        .get(self.active)
                        .and_then(|t| t.path.as_ref())
                        .map(|p| p.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let before = self.tabs[self.active].surface.text();
                    const PROBE: &str = "ZZROPEPROBE";
                    if let Some(t) = self.tabs.get_mut(self.active) {
                        t.surface.set_caret(Pos { line: 1, col: 1 });
                        t.surface.insert_at_caret(PROBE);
                    }
                    let payload = serde_json::json!({ "path": host_path }).to_string();
                    let front = self
                        .chrome
                        .as_mut()
                        .map(|c| c.call_str_ret_arg("probeTextOfPath", &payload))
                        .unwrap_or_default();
                    let seen = front.starts_with(PROBE);
                    // 还原（走 txn undo，保持 undo 栈语义：一次插入 + 一次撤销）
                    self.tabs[self.active].surface.undo();
                    let restored = self.tabs[self.active].surface.text() == before;
                    println!(
                        "shot-app: single_rope 宿主写入前端可见={seen} 已还原={restored} (宿主{}字符 前端{}字符)",
                        before.chars().count(),
                        front.chars().count()
                    );
                    if !seen || !restored {
                        println!(
                            "shot-app: single_rope FAIL（宿主写入前端看不见＝两份 rope；或还原失败）"
                        );
                        if let Some(shot) = self.shot.as_mut() {
                            shot.failures.push("single-rope".to_string());
                        }
                    }
                }
                maybe_diag_rope(self);
                maybe_diag_store(self);
                let fails = self.shot.as_ref().map(|s| s.failures.len()).unwrap_or(0);
                let diag = self.chrome.as_ref().map(|c| c.diag()).unwrap_or_default();
                let odiag = match &self.overlay {
                    Some(Overlay::Dialog { app, .. }) => app.diag(),
                    _ => String::new(),
                };
                println!(
                    "shot-app: done fails={fails} chrome_diag={diag} overlay_diag={odiag} {}",
                    if fails == 0 {
                        "PASS(App 骨架十一帧)"
                    } else {
                        "FAIL"
                    }
                );
                el.exit();
            }
        }
    }

    /// R4：截图回归的工作区夹具——真实的 src/ + docs/ 子目录与三类文件
    /// （目录箭头 / 文件类型图标 / 大小写名序都要真目录才验得出）。
    /// 建一次即可（幂等）；落在 shot 目录内，与数据根隔离同域。
    fn shot_workspace_dir(&self) -> Option<PathBuf> {
        let dir = self.shot.as_ref()?.dir.clone();
        let ws = Path::new(&dir).join("ws-fixture");
        std::fs::create_dir_all(ws.join("src")).ok()?;
        std::fs::create_dir_all(ws.join("docs")).ok()?;
        let _ = std::fs::write(ws.join("README.md"), "# CrabPad 工作区夹具\n");
        let _ = std::fs::write(ws.join("main.rs"), "fn main() {}\n");
        let _ = std::fs::write(ws.join("config.json"), "{}\n");
        let _ = std::fs::write(ws.join("src").join("lib.rs"), "// lib\n");
        let _ = std::fs::write(ws.join("docs").join("note.txt"), "note\n");
        Some(ws)
    }

    /// R4 截图回归的**双端对账**：直查 Rust 控件树里工作区侧栏的真值。
    /// 返回 Some(缺陷描述) = 侧栏没真正落地（典型：卡在 ws-status「加载中…」）。
    fn shot_workspace_tree_defect(&self) -> Option<String> {
        let chrome = self.chrome.as_ref()?;
        let tree = chrome.tree();
        if tree.find_by_class("workspace-pane").is_none() {
            return Some("缺 .workspace-pane 节点".into());
        }
        let rows = tree.node_ids_with_class("ws-node").len();
        if rows == 0 {
            return Some("侧栏无 ws-node 行（仍在加载态或目录列举未回包）".into());
        }
        // 夹具文件名/目录名必须作为文本节点真实存在
        for want in ["ws-fixture", "src", "README.md", "config.json"] {
            if tree.find_by_text(want).is_none() {
                return Some(format!("侧栏缺文本 `{want}`（共 {rows} 行）"));
            }
        }
        if tree.find_by_class("ws-arrow").is_none() {
            return Some("目录行缺 .ws-arrow 展开箭头".into());
        }
        if tree.find_by_class("ws-status").is_some() {
            return Some("侧栏仍显示 .ws-status（加载中/错误/空态）".into());
        }
        None
    }

    /// 窗口档帧诊断（`--diag-frame`）：把离屏 `--shot-app` 第 0 帧那套 dump 用在
    /// **真实窗口**上——布局 rect / 文本落点 / JS diag / 三带几何。用于回答
    /// 「离屏断言绿 ≠ 窗口对」这类分叉（R4：空态引导只在离屏帧里）。
    fn dump_frame_diag(&mut self) {
        let (w, h) = self.renderer.as_ref().map(|r| r.size()).unwrap_or((0, 0));
        println!("diag-frame: surface={w}x{h} scale={} windows={}", self.scale.0, self.frames);
        let diag = self.chrome.as_ref().map(|c| c.diag()).unwrap_or_default();
        println!("diag-frame: chrome_diag={diag}");
        let (Some(chrome), Some(layout)) = (self.chrome.as_ref(), self.chrome_layout.as_ref()) else {
            println!("diag-frame: 无 chrome/layout（compose 未成功）");
            return;
        };
        println!("diag-frame: layout_dump {}", chrome.layout_dump(layout));
        if let Some(font) = self.font.as_mut() {
            let p = crate::vline::paint::paint(chrome.tree(), layout, font);
            let items: Vec<String> = p
                .texts
                .iter()
                .take(40)
                .map(|t| {
                    format!(
                        "'{}'@{:.0},{:.0}",
                        t.text.chars().take(16).collect::<String>(),
                        t.origin[0],
                        t.origin[1]
                    )
                })
                .collect();
            println!("diag-frame: text_dump {}", items.join(" | "));
        }
        // 关键容器是否在场（空态 main-area / 标签栏 / 编辑器 rect）
        let tree = chrome.tree();
        for cls in ["main-area", "tabbar-row", "editor-stack", "workspace-pane"] {
            let ids = tree.node_ids_with_class(cls);
            let rects: Vec<String> = ids
                .iter()
                .filter_map(|id| layout.rects.get(id))
                .map(|r| format!("{:.0},{:.0} {:.0}x{:.0}", r.x, r.y, r.w, r.h))
                .collect();
            println!("diag-frame: class[{cls}] n={} rects={:?}", ids.len(), rects);
        }
    }

    /// 帧像素断言（结构级：分带底色 / 弹出层 / 遮罩；阈值宽容防字形差）
    fn shot_assert(&self, name: &str, w: u32, h: u32, px: &[u8]) -> bool {        if w == 0 || h == 0 {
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
                // 遮罩生效：背景被 scrim 压暗（(w/2,3h/4) 处比无遮罩的 #1e1e1e
                // 更暗），且上半区有卡片亮文本。**位置无关**判据——DPI 缩放后
                // 卡片落点会变，写死像素带会把「面板正常但跑到别处」误判为失败
                // （R5 血训：dialog/settings/workspace 三帧因此假红）。
                let scrim = at(w / 2, h * 3 / 4).iter().max().copied().unwrap_or(255) <= 26;
                let card = has_bright_pixel(px, w, h / 8, h / 2, 0, w);
                menubar_ok && status_ok && scrim && card
            }
            "dialog-hold" => {
                // 过渡帧（弹窗画面）——不强制断言
                true
            }
            "settings" => {
                // 第 4 帧：真实设置面板（modal 卡片 surface 色 + 面板内文本）。
                // 判据改为**位置无关**：任一水平行存在 ≥200px 的连续 surface 段
                // （卡片本体）+ 标题栏下方有亮文本。DPI 缩放后卡片宽度/落点都变
                // （680 逻辑 → 1360 物理），写死 x=w/2 采样列会被卡片边缘错过。
                let mut card_hit = false;
                for y in (h / 6)..(h * 5 / 6) {
                    let mut run = 0usize;
                    for x in 0..w {
                        let p = at(x, y);
                        if (p[0] as i32 - 37).abs() <= 12 && (p[1] as i32 - 37).abs() <= 12 {
                            run += 1;
                            if run >= 200 {
                                card_hit = true;
                                break;
                            }
                        } else {
                            run = 0;
                        }
                    }
                    if card_hit {
                        break;
                    }
                }
                let text = has_bright_pixel(px, w, h / 12, h, w / 8, w - w / 8);
                menubar_ok && status_ok && card_hit && text
            }
            "settings-hold" | "find-frame" | "workspace-frame" => {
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
            "workspace" => {
                // 第 9 帧：真实工作区侧栏（WorkspacePane）。
                // 结构判据（不靠模糊色块近似）：
                //  1. 侧栏列内存在亮文本（根名 / src / README.md …）
                //  2. 侧栏右缘存在整条分隔线（side border #3a3a3d = 58,58,61）
                //  3. 侧栏右侧（编辑器区）无侧栏文本侵入——确为定宽未塌未扩
                // **DPI 感知**：定宽 240 是逻辑值，物理宽 = 240*scale（R5 血训：
                // 写死 236..246 在 200% 缩放下永远扫不到 480 处的分隔线）
                let s = self.scale.0.max(0.25);
                let pane = (240.0 * s).round() as u32;
                let top = (44.0 * s).round() as u32;
                let text = has_bright_pixel(px, w, top, h - 30, 0, pane);
                let mut edge = false;
                let lo = pane.saturating_sub((6.0 * s).round() as u32);
                let hi = pane + (6.0 * s).round() as u32;
                'outer: for x in lo..hi {
                    let mut run = 0u32;
                    for y in (top..(h - 40)).step_by(2) {
                        let p = at(x, y);
                        if (p[0] as i32 - 58).abs() <= 10
                            && (p[1] as i32 - 58).abs() <= 10
                            && (p[2] as i32 - 61).abs() <= 10
                        {
                            run += 1;
                            if run >= 20 {
                                edge = true;
                                break 'outer;
                            }
                        } else {
                            run = 0;
                        }
                    }
                }
                // 分隔线落在定宽处即证明侧栏未塌未扩（不再额外扫右侧文本：
                // 空文档下编辑区本就有居中的空态引导文字，扫右侧会误判为侵入）
                menubar_ok && status_ok && text && edge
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
pub fn run_app(shot_dir: Option<String>, diag_frame: bool) {
    let mut app = AppShell::new(shot_dir);
    if diag_frame {
        app = app.with_frame_diag();
    }
    // A.14：带用户事件的事件循环（后台线程用它唤醒 UI 线程投递回包）
    let event_loop = EventLoop::<BgEvent>::with_user_event()
        .with_any_thread(true)
        .build()
        .expect("event loop");
    set_bg_proxy(event_loop.create_proxy());
    event_loop.run_app(&mut app).expect("run app");
}

/// R1-C：真实三件套 chrome 模式的 app 入口（--chrome-real）
pub fn run_app_real_chrome(shot_dir: Option<String>, diag_frame: bool) {
    let mut app = AppShell::new(shot_dir).with_real_chrome();
    if diag_frame {
        app = app.with_frame_diag();
    }
    // A.14：带用户事件的事件循环（后台线程用它唤醒 UI 线程投递回包）
    let event_loop = EventLoop::<BgEvent>::with_user_event()
        .with_any_thread(true)
        .build()
        .expect("event loop");
    set_bg_proxy(event_loop.create_proxy());
    event_loop.run_app(&mut app).expect("run app");
}

/// R1-D/E：真实 App.vue 整壳模式的 app 入口（--app-full）
/// 启动文件（台账 §1.2b）：老架构用 STARTUP_OPEN 同模式——进程启动时把
/// 「双击/命令行带进来的那个文件」暂存于此，等 JS 发来 `ready`（Init）后由
/// 宿主侧读取并推 `fileOpened`。之所以不复用入口表签名 `fn(Option<String>, bool)`
/// 的参数：那一格在 shot 档已被 shot_dir 占用，语义会打架。
static STARTUP_FILE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// A.16：启动文件是否打开成功。截图回归的「标签链路」断言据此启用——十一帧
/// 此前从不校验「打开文件后前端 store 是否真有标签」，本 bug 正是从那里溜过。
static STARTUP_OPENED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 由 main.rs 在分发到 app 档之前调用（`--file <路径>` 或裸位置参数）。
pub fn set_startup_file(path: String) {
    if let Ok(mut g) = STARTUP_FILE.lock() {
        *g = Some(path);
    }
}

/// 取走启动文件（一次性：ready 只处理一次，避免重连/重挂载重复开标签）。
fn take_startup_file() -> Option<String> {
    STARTUP_FILE.lock().ok().and_then(|mut g| g.take())
}

pub fn run_app_full(shot_dir: Option<String>, diag_frame: bool) {
    let mut app = AppShell::new(shot_dir).with_app_full();
    if diag_frame {
        app = app.with_frame_diag();
    }
    // A.14：带用户事件的事件循环（后台线程用它唤醒 UI 线程投递回包）
    let event_loop = EventLoop::<BgEvent>::with_user_event()
        .with_any_thread(true)
        .build()
        .expect("event loop");
    set_bg_proxy(event_loop.create_proxy());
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

    /// 宿主侧桥命令直调的**全部**回包（Replies 多包场景：ready → init + sessionRestore
    /// + workspaceRoot + recoveryCandidates）
    ///
    /// 串行化（A.16）：`BG_OUTBOX` 是**进程级**全局，后台化命令的回包都落在那里，
    /// 而 cargo 默认并行跑测试——谁先 `drain_bg_outbox()` 谁拿走全部条目。A.15 的
    /// 多包投递测试因此**整套跑偶发拿到空列表、单独跑却全绿**（本轮新增测试改变
    /// 时序后稳定复现）。凡经桥的测试统一在此串行，锁中毒也照样放行（否则一个
    /// 失败会级联毒死后续测试，掩盖真实结论）。
    static BG_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn bridge_cmds(app: &mut AppShell, raw: &str) -> Vec<String> {
        let _guard = BG_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        match app.bridge_command(raw) {
            BridgeOutcome::Reply(s) => vec![s],
            BridgeOutcome::Replies(v) => v,
            BridgeOutcome::Silent => Vec::new(),
            // A.14 后台化命令：单测进程里没有事件循环，spawn_bg 走同步兜底并把
            // 回包放进 outbox —— 这里顺势取出来，等价于「等后台回包」。
            BridgeOutcome::Deferred => drain_bg_outbox(),
        }
    }

    /// 首个回包（单包命令用）
    fn bridge_cmd(app: &mut AppShell, raw: &str) -> Option<String> {
        bridge_cmds(app, raw).into_iter().next()
    }

    /// ready → init 握手（前端 Init 后的第一条消息）
    #[test]
    fn bridge_ready_replies_init() {
        let mut app = AppShell::new(None);
        let r = bridge_cmd(&mut app, r#"{"t":"ready"}"#).expect("ready 应回包");
        assert_eq!(r, r#"{"t":"init","ok":true}"#);
    }

    /// fileOpen（带 path）→ 开标签 + **回 fileOpened**（A.16 语义变更）。
    /// 此前本档断言「成功打开不回包（老架构语义）」——那条前提在新架构不成立：
    /// app-full 的 `setProps` 是空实现，前端真实 store 只认 `fileOpened`，
    /// 不回包就等于「宿主开了文件而外壳不知道」（实测 count=0）。
    #[test]
    fn bridge_file_open_with_path_opens_tab_and_reports_file_opened() {
        let dir = std::env::temp_dir().join(format!("crabpad-br-open-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("hello.txt");
        std::fs::write(&p, "桥通道内容").unwrap();

        let mut app = AppShell::new(None);
        let raw = serde_json::json!({ "t": "fileOpen", "path": p.to_string_lossy() }).to_string();
        let r = bridge_cmd(&mut app, &raw).expect("A.16：成功打开必须回 fileOpened");
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(app.tabs[0].title(), "hello.txt");
        assert_eq!(app.tabs[0].surface.text(), "桥通道内容");
        assert!(!app.tabs[0].dirty);

        // 出站线形（老 outbound_file_opened 六键）
        let v: serde_json::Value = serde_json::from_str(&r).unwrap();
        assert_eq!(v["t"], "fileOpened");
        assert_eq!(v["path"], p.to_string_lossy().as_ref());
        assert_eq!(v["text"], "桥通道内容", "文本取宿主 EditorSurface 权威副本");
        assert_eq!(v["encoding"], "UTF-8");
        assert_eq!(v["format"], "纯文本", "老 lang.rs 五值口径：.txt → 纯文本");
        assert_eq!(v["bom"], false);

        std::fs::remove_dir_all(&dir).ok();
    }

    /// A.16：宿主「纯文本识别名」必须逐字复刻老 `lang.rs::Format::name` 五值——
    /// 前端 `documents.ts:200-206` 只在 `format === '纯文本'` 时才用插件语言名升级
    /// 状态栏显示，故 .rs/.xml 之类**不能**在这里报 "Rust"/"XML"。
    #[test]
    fn file_format_display_matches_legacy_five_names() {
        assert_eq!(file_format_display("md"), "Markdown");
        assert_eq!(file_format_display("MD"), "Markdown");
        assert_eq!(file_format_display("markdown"), "Markdown");
        assert_eq!(file_format_display("json"), "JSON");
        assert_eq!(file_format_display("jsonc"), "JSON");
        assert_eq!(file_format_display("log"), "Log");
        assert_eq!(file_format_display("sql"), "SQL");
        // 其余一律「纯文本」（含老架构同样归 Plain 的 txt，以及 Rust/XML/YAML 等）
        for ext in ["txt", "rs", "xml", "yaml", "toml", "unknown", ""] {
            assert_eq!(file_format_display(ext), "纯文本", "ext={ext}");
        }
    }

    /// A.16：`file_opened_message` 反映宿主权威文本与老口径 format（.md → Markdown）
    #[test]
    fn file_opened_message_carries_host_text_and_format() {
        let dir = std::env::temp_dir().join(format!("crabpad-fom-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("doc.md");
        std::fs::write(&p, "# 标题\n正文").unwrap();

        let mut app = AppShell::new(None);
        assert!(app.file_opened_message().is_none(), "空白标签无路径 → 不发");
        app.open_path(&p).unwrap();
        let v: serde_json::Value = serde_json::from_str(&app.file_opened_message().unwrap()).unwrap();
        assert_eq!(v["t"], "fileOpened");
        assert_eq!(v["format"], "Markdown");
        assert_eq!(v["text"], "# 标题\n正文");

        // 宿主侧编辑后，出站文本必须跟着走（前端 store 与宿主同一份文本）
        app.tabs[app.active].surface.select(Pos { line: 1, col: 1 }, Pos { line: 1, col: 1 });
        app.tabs[app.active].surface.replace_selection("插入");
        let v2: serde_json::Value =
            serde_json::from_str(&app.file_opened_message().unwrap()).unwrap();
        assert!(v2["text"].as_str().unwrap().contains("插入"), "v2={v2}");

        std::fs::remove_dir_all(&dir).ok();
    }

    /// A.16 防丢数据：前端 model 走独立的 `__kb` rope（与 EditorSurface 无连接），
    /// 宿主侧输入只改 EditorSurface —— 若 fileSave 照老架构用**前端回传文本**落盘，
    /// 用户刚敲的内容会被内核里的陈旧副本覆盖。故有同路径宿主标签时以宿主文本为准。
    #[test]
    fn bridge_file_save_prefers_host_surface_over_stale_frontend_text() {
        let dir = std::env::temp_dir().join(format!("crabpad-save-auth-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("auth.txt");
        std::fs::write(&p, "原始").unwrap();

        let mut app = AppShell::new(None);
        app.open_path(&p).unwrap();
        // 宿主侧编辑（等价用户敲键盘：宿主键盘路径只改 EditorSurface）
        app.tabs[app.active].surface.select(Pos { line: 1, col: 1 }, Pos { line: 1, col: 1 });
        app.tabs[app.active].surface.replace_selection("新输入");
        assert_eq!(app.tabs[app.active].surface.text(), "新输入原始");

        // 前端发来的 text 是**陈旧**副本（内核 rope 未跟随宿主编辑）
        let raw = serde_json::json!({
            "t": "fileSave",
            "path": p.to_string_lossy(),
            "text": "原始",
            "encoding": "UTF-8",
            "bom": false,
        })
        .to_string();
        let r = bridge_cmd(&mut app, &raw).expect("应回 fileSaved");
        assert!(r.contains("fileSaved"), "r={r}");
        let on_disk = std::fs::read_to_string(&p).unwrap();
        assert_eq!(on_disk, "新输入原始", "落盘必须是宿主权威文本，不能被陈旧副本覆盖");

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

    // ---------- A.18 大文件模式桥通道测试 ----------

    /// A.18：超阈值文件 open_path → 走大文件窗口路径：
    /// - 回 fileLarge（而非 fileOpened）
    /// - 标签打 large_total_lines
    /// - surface 只持有首个窗口文本（非全文）
    #[test]
    fn bridge_file_open_large_emits_file_large_and_marks_tab() {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("crabpad-large-open-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("big.log");
        // 构造 > MAX_OPEN_BYTES（32MB）的文件；用重复块快速写
        {
            let mut f = std::fs::File::create(&p).unwrap();
            let chunk = vec![b'x'; 1024];
            // 33MB
            for _ in 0..(33 * 1024) {
                let _ = f.write_all(&chunk);
            }
        }
        assert!(std::fs::metadata(&p).unwrap().len() > appio::MAX_OPEN_BYTES);

        let mut app = AppShell::new(None);
        let raw = serde_json::json!({ "t": "fileOpen", "path": p.to_string_lossy() }).to_string();
        let r = bridge_cmd(&mut app, &raw).expect("大文件打开应回 fileLarge");

        assert_eq!(app.tabs.len(), 1);
        let t = &app.tabs[0];
        assert!(t.large_total_lines.is_some(), "须标记为大文件标签");
        // 表面持有的是窗口（<=500 行），不是 33MB 全文
        let surf_lines = t.surface.line_count();
        assert!(surf_lines <= LARGE_WINDOW, "surface 只应持有窗口，实际行={surf_lines}");
        // 出站必须是 fileLarge
        let v: serde_json::Value = serde_json::from_str(&r).unwrap();
        assert_eq!(v["t"], "fileLarge");
        assert_eq!(v["path"], p.to_string_lossy().as_ref());
        assert!(v["sizeBytes"].as_u64().unwrap() > appio::MAX_OPEN_BYTES);
        assert_eq!(v.get("text"), None, "fileLarge 不带全文 text");

        std::fs::remove_dir_all(&dir).ok();
    }

    /// A.18：大文件标签 fileSave 须拒绝（避免把一窗文本当全文截断文件）。
    /// 老架构此处无守卫（潜在截断 bug），本实现有意拒绝并说明走 writeSlice。
    #[test]
    fn bridge_file_save_on_large_tab_refuses() {
        let mut app = AppShell::new(None);
        // 手工造一个大文件标签（不真开 32MB 文件）
        let p = std::path::PathBuf::from("C:\\fake\\big.log");
        let surf = EditorSurface::new("window line 1\nwindow line 2", None, Theme::dark(), LARGE_WINDOW)
            .expect("surf");
        app.tabs.push(DocTab {
            id: 1,
            surface: surf,
            path: Some(p.clone()),
            encoding: "UTF-8".into(),
            bom: false,
            dirty: false,
            scroll_y: 0.0,
            pending_save_as: false,
            large_total_lines: Some(12345),
        });
        app.active = 0;

        let raw = serde_json::json!({
            "t": "fileSave",
            "path": p.to_string_lossy(),
            "text": "window line 1\nwindow line 2",
            "encoding": "UTF-8",
            "bom": false
        })
        .to_string();
        let r = bridge_cmd(&mut app, &raw).expect("应回 fileIOError");
        let v: serde_json::Value = serde_json::from_str(&r).unwrap();
        assert_eq!(v["t"], "fileIOError");
        assert_eq!(v["op"], "save");
        assert!(v["error"].as_str().unwrap().contains("大文件"), "错误须说明大文件只读窗口");

        // 确认没有落盘（这里路径是假的，关键是命令被拒绝）
    }

    /// A.18：apply_lines_read 纯函数单测（不依赖 chrome）：
    /// 只有打了大文件标记的标签才会把窗口装进 surface。
    #[test]
    fn apply_lines_read_only_affects_large_tabs() {
        let mut tabs: Vec<DocTab> = Vec::new();
        // 小标签
        let small = EditorSurface::new("small\ncontent", None, Theme::dark(), LARGE_WINDOW).unwrap();
        tabs.push(DocTab {
            id: 1,
            surface: small,
            path: Some(std::path::PathBuf::from("C:\\a.txt")),
            encoding: "UTF-8".into(),
            bom: false,
            dirty: false,
            scroll_y: 0.0,
            pending_save_as: false,
            large_total_lines: None,
        });
        // 大标签
        let big = EditorSurface::new("old window", None, Theme::dark(), LARGE_WINDOW).unwrap();
        tabs.push(DocTab {
            id: 2,
            surface: big,
            path: Some(std::path::PathBuf::from("C:\\big.log")),
            encoding: "UTF-8".into(),
            bom: false,
            dirty: false,
            scroll_y: 0.0,
            pending_save_as: false,
            large_total_lines: Some(10000),
        });

        let msg = r#"{"t":"linesRead","path":"C:\\big.log","startLine":10,"count":2,"totalLines":10000,"text":"n1\nn2"}"#;
        let did = apply_lines_read(&mut tabs, msg);
        assert!(did);
        // 大标签的 surface 现在是新窗口
        assert_eq!(tabs[1].surface.text(), "n1\nn2");
        assert_eq!(tabs[1].large_total_lines, Some(10000));
        // 小标签不受影响
        assert_eq!(tabs[0].surface.text(), "small\ncontent");
        assert!(tabs[0].large_total_lines.is_none());
    }

    /// A.18：连续 readLines 换窗应正确更新同一大文件标签的 surface（多窗场景）。
    #[test]
    fn apply_lines_read_updates_window_on_subsequent_reads() {
        let mut tabs: Vec<DocTab> = Vec::new();
        let s = EditorSurface::new("init", None, Theme::dark(), LARGE_WINDOW).unwrap();
        tabs.push(DocTab {
            id: 99,
            surface: s,
            path: Some(std::path::PathBuf::from("C:\\huge.txt")),
            encoding: "UTF-8".into(),
            bom: false,
            dirty: false,
            scroll_y: 0.0,
            pending_save_as: false,
            large_total_lines: Some(50000),
        });

        let m1 = r#"{"t":"linesRead","path":"C:\\huge.txt","startLine":1,"count":2,"totalLines":50000,"text":"a\nb"}"#;
        assert!(apply_lines_read(&mut tabs, m1));
        assert_eq!(tabs[0].surface.text(), "a\nb");
        assert_eq!(tabs[0].large_total_lines, Some(50000));

        let m2 = r#"{"t":"linesRead","path":"C:\\huge.txt","startLine":100,"count":3,"totalLines":50000,"text":"x\ny\nz"}"#;
        assert!(apply_lines_read(&mut tabs, m2));
        assert_eq!(tabs[0].surface.text(), "x\ny\nz");
        assert_eq!(tabs[0].large_total_lines, Some(50000));
    }

    // ---------- fileReinterpret（按指定编码重读） ----------

    /// fileReinterpret：以目标编码重读字节重新解释（乱码修复往返），回包形状对齐老
    /// `fileReopened`（六键），且宿主标签编码/BOM/文本同步落地（单绳原地改写）。
    #[test]
    fn bridge_file_reinterpret_rereads_and_updates_tab() {
        let dir = std::env::temp_dir().join(format!("crabpad-reint-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("enc.txt");
        std::fs::write(&p, "中文").unwrap(); // UTF-8

        let mut app = AppShell::new(None);
        app.open_path(&p).unwrap();
        assert_eq!(app.tabs[0].encoding, "UTF-8");
        assert_eq!(app.tabs[0].surface.text(), "中文");

        // 按 GBK 重读：UTF-8 字节被 GBK 解释 → 文本变化，编码标签落 GBK
        let raw = serde_json::json!({
            "t": "fileReinterpret", "path": p.to_string_lossy(), "encoding": "GBK",
        })
        .to_string();
        let r = bridge_cmd(&mut app, &raw).expect("fileReinterpret 应回 fileReopened");
        let v: serde_json::Value = serde_json::from_str(&r).unwrap();
        assert_eq!(v["t"], "fileReopened");
        assert_eq!(v["path"], p.to_string_lossy().as_ref());
        assert_eq!(v["encoding"], "GBK");
        assert_eq!(v["format"], "纯文本");
        assert_eq!(v["bom"], false);
        let gbktxt = v["text"].as_str().unwrap().to_string();
        assert_ne!(gbktxt, "中文", "GBK 解释下必乱码，v={v}");
        assert_eq!(app.tabs[0].encoding, "GBK");
        assert_eq!(app.tabs[0].surface.text(), gbktxt, "宿主 surface 与回包同文");

        // 再按 UTF-8 重读：回到原文
        let raw2 = serde_json::json!({
            "t": "fileReinterpret", "path": p.to_string_lossy(), "encoding": "UTF-8",
        })
        .to_string();
        let r2 = bridge_cmd(&mut app, &raw2).expect("回 UTF-8");
        let v2: serde_json::Value = serde_json::from_str(&r2).unwrap();
        assert_eq!(v2["text"], "中文");
        assert_eq!(app.tabs[0].encoding, "UTF-8");
        assert_eq!(app.tabs[0].surface.text(), "中文");

        // 不支持编码 → fileIOError op=reinterpret
        let raw3 = serde_json::json!({
            "t": "fileReinterpret", "path": p.to_string_lossy(), "encoding": "BOGUS",
        })
        .to_string();
        let r3 = bridge_cmd(&mut app, &raw3).expect("应回错误包");
        let v3: serde_json::Value = serde_json::from_str(&r3).unwrap();
        assert_eq!(v3["t"], "fileIOError");
        assert_eq!(v3["op"], "reinterpret");
        assert!(v3["error"].as_str().unwrap_or("").contains("不支持的编码"), "v3={v3}");

        std::fs::remove_dir_all(&dir).ok();
    }

    /// fileReinterpret 大文件标签拒绝（只读窗口不可整体重读；前端 canReinterpret
    /// 已拒，宿主 reinterpret_path 纵深防御再拒一层）。
    #[test]
    fn bridge_file_reinterpret_refuses_large_tab() {
        let mut app = AppShell::new(None);
        let p = std::path::PathBuf::from("C:\\fake\\big.log");
        let surf = EditorSurface::new("window", None, Theme::dark(), LARGE_WINDOW).unwrap();
        app.tabs.push(DocTab {
            id: 1,
            surface: surf,
            path: Some(p.clone()),
            encoding: "UTF-8".into(),
            bom: false,
            dirty: false,
            scroll_y: 0.0,
            pending_save_as: false,
            large_total_lines: Some(12345),
        });
        app.active = 0;

        let raw = serde_json::json!({
            "t": "fileReinterpret", "path": p.to_string_lossy(), "encoding": "GBK",
        })
        .to_string();
        let r = bridge_cmd(&mut app, &raw).expect("应回 fileIOError");
        let v: serde_json::Value = serde_json::from_str(&r).unwrap();
        assert_eq!(v["t"], "fileIOError");
        assert_eq!(v["op"], "reinterpret");
        assert!(v["error"].as_str().unwrap().contains("只读窗口"), "v={v}");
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

    // ---------- R4：工作区域 + 会话/备份恢复域（真实数据根注入） ----------

    /// R4 测试数据根（临时目录；绝不触真实 %APPDATA%\CrabPad）
    fn r4_root(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("crabpad-r4-{tag}-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn r4_app(root: &Path) -> Box<AppShell> {
        AppShell::new(None).with_store(AppStore::at(Some(root.to_path_buf())))
    }

    /// ready 多包同序：init → sessionRestore → workspaceRoot（上次工作区仍在）
    /// → recoveryCandidates；这是老架构 Init 后一次性下发的 V 线对应物
    #[test]
    fn bridge_ready_emits_init_session_workspace_and_recovery() {
        let root = r4_root("ready");
        let ws = root.join("wsroot");
        std::fs::create_dir_all(&ws).unwrap();
        let file = root.join("doc.md");
        std::fs::write(&file, "old").unwrap();
        // 原文件 mtime 拨到 10 秒前，bak 才「更新」
        {
            let f = std::fs::File::options().write(true).open(&file).unwrap();
            f.set_times(
                std::fs::FileTimes::new()
                    .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(10)),
            )
            .unwrap();
        }
        crate::appstore::save_session(
            Some(&root),
            &json!({"tabs": [{"path": "C:/a.md", "text": "内容", "dirty": true}], "active": 0}),
        );
        crate::appstore::write_backup(Some(&root), &file.to_string_lossy(), "recovered");
        // 预置最近工作区（含存在的 wsroot 与不存在的 ghost）
        {
            let mut st = AppStore::at(Some(root.clone()));
            st.push_recent_workspace("Z:\\ghost\\nope");
            st.push_recent_workspace(&ws.to_string_lossy());
            st.persist();
        }

        let mut app = r4_app(&root);
        let replies = bridge_cmds(&mut app, r#"{"t":"ready"}"#);
        assert_eq!(replies.len(), 4, "应同序回四包: {replies:?}");
        assert_eq!(replies[0], r#"{"t":"init","ok":true}"#);
        let s: serde_json::Value = serde_json::from_str(&replies[1]).unwrap();
        assert_eq!(s["t"], "sessionRestore");
        assert_eq!(s["session"]["tabs"][0]["text"], "内容");
        let w: serde_json::Value = serde_json::from_str(&replies[2]).unwrap();
        assert_eq!(w["t"], "workspaceRoot");
        assert_eq!(w["path"], ws.to_string_lossy().as_ref(), "最新且存在的应恢复");
        let rc: serde_json::Value = serde_json::from_str(&replies[3]).unwrap();
        assert_eq!(rc["t"], "recoveryCandidates");
        assert_eq!(rc["files"][0]["path"], file.to_string_lossy().as_ref());
        assert!(rc["files"][0]["bak"].as_str().unwrap().ends_with(".bak"));

        // 无候选 + 无会话 + 无工作区 → 只回 init + sessionRestore(null)
        let bare = r4_root("ready_bare");
        let mut app2 = r4_app(&bare);
        let r2 = bridge_cmds(&mut app2, r#"{"t":"ready"}"#);
        assert_eq!(r2.len(), 2, "无候选/无工作区应只两包: {r2:?}");
        assert_eq!(r2[0], r#"{"t":"init","ok":true}"#);
        let s2: serde_json::Value = serde_json::from_str(&r2[1]).unwrap();
        assert_eq!(s2["session"], serde_json::Value::Null, "无会话应 null");

        std::fs::remove_dir_all(&root).ok();
        std::fs::remove_dir_all(&bare).ok();
    }

    /// workspaceList → workspaceEntries（目录优先名序）；目录不存在回 error 且 entries 空
    #[test]
    fn bridge_workspace_list_entries_and_missing_error() {
        let root = r4_root("wslist");
        let ws = root.join("ws");
        std::fs::create_dir_all(ws.join("sub")).unwrap();
        std::fs::write(ws.join("b.txt"), "bb").unwrap();
        std::fs::write(ws.join("A.md"), "a").unwrap();

        let mut app = r4_app(&root);
        let raw = serde_json::json!({ "t": "workspaceList", "path": ws.to_string_lossy() })
            .to_string();
        let v: serde_json::Value = serde_json::from_str(&bridge_cmd(&mut app, &raw).unwrap()).unwrap();
        assert_eq!(v["t"], "workspaceEntries");
        assert_eq!(v["path"], ws.to_string_lossy().as_ref());
        let names: Vec<&str> = v["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, vec!["sub", "A.md", "b.txt"], "目录优先再名序");
        assert_eq!(v["entries"][0]["dir"], true);
        assert_eq!(v["entries"][2]["size"], 2);
        assert!(v.get("error").is_none());

        let miss = serde_json::json!({ "t": "workspaceList", "path": root.join("nope").to_string_lossy() })
            .to_string();
        let v2: serde_json::Value =
            serde_json::from_str(&bridge_cmd(&mut app, &miss).unwrap()).unwrap();
        assert_eq!(v2["entries"].as_array().unwrap().len(), 0);
        assert!(v2["error"].as_str().unwrap().contains("不存在"));

        // 空 path 静默
        assert!(bridge_cmd(&mut app, r#"{"t":"workspaceList","path":"  "}"#).is_none());

        std::fs::remove_dir_all(&root).ok();
    }

    /// workspaceOpenPath：存在的目录 → workspaceRoot + 置顶最近工作区（落盘）；
    /// 不存在 → path null 且不改最近列表
    #[test]
    fn bridge_workspace_open_path_sets_root_and_records_recent() {
        let root = r4_root("wsopen");
        let ws = root.join("proj");
        std::fs::create_dir_all(&ws).unwrap();

        let mut app = r4_app(&root);
        let raw = serde_json::json!({ "t": "workspaceOpenPath", "path": ws.to_string_lossy() })
            .to_string();
        let v: serde_json::Value = serde_json::from_str(&bridge_cmd(&mut app, &raw).unwrap()).unwrap();
        assert_eq!(v["t"], "workspaceRoot");
        assert_eq!(v["path"], ws.to_string_lossy().as_ref());
        assert_eq!(app.workspace_root.as_deref(), Some(ws.to_string_lossy().as_ref()));

        // 落盘可读回（真实 settings.json）
        let st = AppStore::at(Some(root.clone()));
        assert_eq!(
            st.recent_workspaces().first().map(|(p, _)| p.as_str()),
            Some(ws.to_string_lossy().as_ref()),
            "应置顶最近工作区"
        );

        // 不存在的目录 → null，且最近列表不变
        let ghost = serde_json::json!({ "t": "workspaceOpenPath", "path": "Z:\\ghost\\nope" })
            .to_string();
        let v2: serde_json::Value =
            serde_json::from_str(&bridge_cmd(&mut app, &ghost).unwrap()).unwrap();
        assert_eq!(v2["path"], serde_json::Value::Null);
        assert!(app.workspace_root.is_none());
        assert_eq!(AppStore::at(Some(root.clone())).recent_workspaces().len(), 1);

        std::fs::remove_dir_all(&root).ok();
    }

    /// 最近工作区：列表回包线形 / 移除 / 别名设置（含未在列表无操作）
    #[test]
    fn bridge_recent_workspaces_remove_and_alias() {
        let root = r4_root("wsrecent");
        {
            let mut st = AppStore::at(Some(root.clone()));
            st.push_recent_workspace("D:\\a");
            st.push_recent_workspace("D:\\b");
            st.persist();
        }
        let mut app = r4_app(&root);

        let v: serde_json::Value =
            serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"recentWorkspaces"}"#).unwrap())
                .unwrap();
        assert_eq!(v["t"], "recentWorkspacesList");
        let paths: Vec<&str> = v["paths"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p.as_str().unwrap())
            .collect();
        assert_eq!(paths, vec!["D:\\b", "D:\\a"], "最新置顶");
        assert!(v.get("aliases").is_none(), "无别名应省略键（前端缺省 undefined）");

        // 别名设置 → 回包带 aliases 映射并落盘
        let raw = serde_json::json!({ "t": "workspaceAliasSet", "path": "D:\\b", "alias": " 乙项目 " })
            .to_string();
        let v: serde_json::Value = serde_json::from_str(&bridge_cmd(&mut app, &raw).unwrap()).unwrap();
        assert_eq!(v["aliases"]["D:\\b"], "乙项目", "别名应 trim 后回包");
        assert_eq!(
            AppStore::at(Some(root.clone())).recent_workspaces()[0].1.as_deref(),
            Some("乙项目"),
            "别名应落盘"
        );

        // 未在列表 → 静默（仅回最新列表，不新增条目也不新增别名）
        let raw = serde_json::json!({ "t": "workspaceAliasSet", "path": "D:\\never", "alias": "x" })
            .to_string();
        let v: serde_json::Value = serde_json::from_str(&bridge_cmd(&mut app, &raw).unwrap()).unwrap();
        assert_eq!(v["paths"].as_array().unwrap().len(), 2, "未在列表不应新增条目");
        assert!(
            v["aliases"].get("D:\\never").is_none(),
            "未在列表不应新增别名: {v}"
        );
        assert_eq!(v["aliases"]["D:\\b"], "乙项目", "既有别名应保留");

        // 移除（大小写不敏感）→ 回包只余一条
        let raw = serde_json::json!({ "t": "workspaceRemove", "path": "d:\\B" }).to_string();
        let v: serde_json::Value = serde_json::from_str(&bridge_cmd(&mut app, &raw).unwrap()).unwrap();
        let paths: Vec<&str> = v["paths"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p.as_str().unwrap())
            .collect();
        assert_eq!(paths, vec!["D:\\a"]);

        std::fs::remove_dir_all(&root).ok();
    }

    /// 备份链路：backupSave 落盘 → readBackup 读回 → clearBackups 全清；
    /// fileSave 成功单清该路径备份（否则下次启动误报崩溃候选）
    #[test]
    fn bridge_backup_save_read_clear_and_save_clears() {
        let root = r4_root("backup");
        let docdir = r4_root("backup_doc");
        let f = docdir.join("a.md");
        std::fs::write(&f, "disk-old").unwrap();
        {
            let fh = std::fs::File::options().write(true).open(&f).unwrap();
            fh.set_times(
                std::fs::FileTimes::new()
                    .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(10)),
            )
            .unwrap();
        }
        let fpath = f.to_string_lossy().into_owned();

        let mut app = r4_app(&root);
        let raw = serde_json::json!({
            "t": "backupSave",
            "tabs": [{ "path": fpath, "text": "内存草稿" }],
        })
        .to_string();
        assert!(bridge_cmd(&mut app, &raw).is_none(), "backupSave 不回包");
        assert_eq!(
            crate::appstore::list_recoverable(Some(&root)).len(),
            1,
            "应产生崩溃恢复候选"
        );

        let raw = serde_json::json!({ "t": "readBackup", "path": fpath }).to_string();
        let v: serde_json::Value = serde_json::from_str(&bridge_cmd(&mut app, &raw).unwrap()).unwrap();
        assert_eq!(v["t"], "backupContent");
        assert_eq!(v["text"], "内存草稿");
        assert!(v.get("error").is_none());

        // 缺备份 → 回包带 error（前端弹「恢复失败」）
        let raw = serde_json::json!({ "t": "readBackup", "path": "Z:\\nope.md" }).to_string();
        let v: serde_json::Value = serde_json::from_str(&bridge_cmd(&mut app, &raw).unwrap()).unwrap();
        assert_eq!(v["text"], "");
        assert!(v["error"].as_str().unwrap().contains("未找到"));

        // fileSave 成功 → 单清该路径备份
        let raw = serde_json::json!({
            "t": "fileSave",
            "path": fpath,
            "text": "保存后的内容",
            "encoding": "UTF-8",
            "bom": false,
        })
        .to_string();
        let v: serde_json::Value = serde_json::from_str(&bridge_cmd(&mut app, &raw).unwrap()).unwrap();
        assert_eq!(v["t"], "fileSaved");
        assert!(
            crate::appstore::list_recoverable(Some(&root)).is_empty(),
            "保存成功后不应再有该路径候选"
        );

        // clearBackups：全清
        crate::appstore::write_backup(Some(&root), &fpath, "again");
        assert_eq!(crate::appstore::list_recoverable(Some(&root)).len(), 1);
        assert!(bridge_cmd(&mut app, r#"{"t":"clearBackups"}"#).is_none());
        assert!(crate::appstore::list_recoverable(Some(&root)).is_empty());

        std::fs::remove_dir_all(&root).ok();
        std::fs::remove_dir_all(&docdir).ok();
    }

    /// sessionSave 真实落盘（不触盘形态下只暂存）+ 会话往返：
    /// 有根应用 → session.json 生成；下次启动的 init_sequence 读回
    #[test]
    fn bridge_session_save_persists_and_ready_restores() {
        let root = r4_root("session");
        {
            let mut app = r4_app(&root);
            let raw = json!({
                "t": "sessionSave",
                "tabs": [
                    {"path": "C:/a.md", "text": "已保存的草稿", "encoding": "GBK", "format": "Markdown", "dirty": true, "bom": true},
                    {"path": null, "text": "未保存临时", "dirty": true},
                ],
                "active": 1,
            })
            .to_string();
            assert!(bridge_cmd(&mut app, &raw).is_none(), "sessionSave 不回包");
            assert!(app.pending_session.is_some(), "应暂存原文（诊断留痕）");
        }
        assert!(root.join("session.json").is_file(), "session.json 应落盘");

        // 下次启动：ready 序列带回会话（BOM 位/编码/active 不漂移）
        let mut app2 = r4_app(&root);
        let replies = bridge_cmds(&mut app2, r#"{"t":"ready"}"#);
        let s: serde_json::Value = serde_json::from_str(&replies[1]).unwrap();
        assert_eq!(s["t"], "sessionRestore");
        assert_eq!(s["session"]["tabs"][0]["bom"], true);
        assert_eq!(s["session"]["tabs"][0]["encoding"], "GBK");
        assert_eq!(s["session"]["tabs"][0]["text"], "已保存的草稿");
        assert_eq!(s["session"]["tabs"][1]["path"], serde_json::Value::Null);
        assert_eq!(s["session"]["active"], 1);

        std::fs::remove_dir_all(&root).ok();
    }

    /// settingsPut/Get 真实落盘：写入 → 读回 → 跨实例保持；
    /// 缺省表补齐（前端拿到的 editor 必须是完整形状）
    #[test]
    fn bridge_settings_persist_across_instances() {
        let root = r4_root("settings");

        let mut app = r4_app(&root);
        let r = bridge_cmd(&mut app, r#"{"t":"settingsGet"}"#).unwrap();
        let v: serde_json::Value = serde_json::from_str(&r).unwrap();
        for k in ["fontFamily", "fontSize", "lineHeight", "theme", "wordWrap"] {
            assert!(v["editor"].get(k).is_some(), "缺省形状应含 {k}: {r}");
        }

        bridge_cmd(&mut app, r#"{"t":"settingsPut","editor":{"theme":"green"}}"#).unwrap();
        assert!(root.join("settings.json").is_file(), "settings.json 应落盘");

        // 新实例（模拟重启）应读回
        let mut app2 = r4_app(&root);
        let r2 = bridge_cmd(&mut app2, r#"{"t":"settingsGet"}"#).unwrap();
        let v2: serde_json::Value = serde_json::from_str(&r2).unwrap();
        assert_eq!(v2["editor"]["theme"], "green", "跨实例应保持");
        // 部分写入不应抹掉其它缺省键
        assert!(v2["editor"].get("fontSize").is_some(), "缺省键应补齐: {r2}");

        std::fs::remove_dir_all(&root).ok();
    }

    /// recentFiles 真实持久化：打开文件 → 置顶记录；回包按 recent 顺序
    #[test]
    fn bridge_recent_files_records_opened() {
        let root = r4_root("recentfiles");
        let docs = r4_root("recentfiles_docs");
        let a = docs.join("a.txt");
        let b = docs.join("b.txt");
        std::fs::write(&a, "a").unwrap();
        std::fs::write(&b, "b").unwrap();

        let mut app = r4_app(&root);
        for p in [&a, &b] {
            let raw = json!({ "t": "fileOpen", "path": p.to_string_lossy() }).to_string();
            // A.16：成功打开回 fileOpened（此前是 Silent——前端 store 因此恒为空）
            let r = bridge_cmd(&mut app, &raw).expect("fileOpen 成功应回 fileOpened");
            assert!(r.contains("\"t\":\"fileOpened\""), "r={r}");
        }
        let v: serde_json::Value =
            serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"recentFiles"}"#).unwrap()).unwrap();
        let files: Vec<&str> = v["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f.as_str().unwrap())
            .collect();
        assert_eq!(
            files,
            vec![b.to_string_lossy().as_ref(), a.to_string_lossy().as_ref()],
            "最新打开的应置顶"
        );

        std::fs::remove_dir_all(&root).ok();
        std::fs::remove_dir_all(&docs).ok();
    }

    // ───────────── A.15 大文件/图片域桥命令（后台化命令经 outbox 回流） ─────────────

    /// readLines → linesRead：窗口字段逐一对齐（startLine/count/totalLines/text）
    #[test]
    fn bridge_read_lines_returns_window() {
        let dir = std::env::temp_dir().join(format!("crabpad-br-rl-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("big.txt");
        std::fs::write(&p, "l1\nl2\nl3\nl4\nl5\n").unwrap();

        let mut app = AppShell::new(None);
        let raw = json!({
            "t": "readLines", "path": p.to_string_lossy(),
            "encoding": "UTF-8", "startLine": 2, "count": 2,
        })
        .to_string();
        let msgs = bridge_cmds(&mut app, &raw);
        assert_eq!(msgs.len(), 1, "readLines 恰一回包: {msgs:?}");
        let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
        assert_eq!(v["t"], "linesRead");
        assert_eq!(v["startLine"].as_u64(), Some(2));
        assert_eq!(v["count"].as_u64(), Some(2));
        assert_eq!(v["totalLines"].as_u64(), Some(5));
        assert_eq!(v["text"], "l2\nl3");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// writeSlice → sliceSaved（新总行数），写回后 readLines 复核内容
    #[test]
    fn bridge_write_slice_round_trip() {
        let dir = std::env::temp_dir().join(format!("crabpad-br-ws-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("big.txt");
        std::fs::write(&p, "l1\nl2\nl3\nl4\nl5\n").unwrap();

        let mut app = AppShell::new(None);
        let raw = json!({
            "t": "writeSlice", "path": p.to_string_lossy(), "encoding": "UTF-8",
            "startLine": 2, "endLine": 3, "totalLinesBefore": 5, "text": "X\nY\nZ",
        })
        .to_string();
        let msgs = bridge_cmds(&mut app, &raw);
        assert_eq!(msgs.len(), 1, "writeSlice 恰一回包: {msgs:?}");
        let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
        assert_eq!(v["t"], "sliceSaved");
        assert_eq!(v["totalLines"].as_u64(), Some(6), "5 - 2 + 3");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "l1\nX\nY\nZ\nl4\nl5\n");

        // 行数不符 → fileIOError（op=slice，前端 FileIOErrorMessage 的键名是 error）
        let bad = json!({
            "t": "writeSlice", "path": p.to_string_lossy(), "encoding": "UTF-8",
            "startLine": 1, "endLine": 1, "totalLinesBefore": 999, "text": "q",
        })
        .to_string();
        let emsgs = bridge_cmds(&mut app, &bad);
        assert_eq!(emsgs.len(), 1);
        let ev: serde_json::Value = serde_json::from_str(&emsgs[0]).unwrap();
        assert_eq!(ev["t"], "fileIOError");
        assert_eq!(ev["op"], "slice");
        assert!(ev["error"].as_str().unwrap().contains("行数已变化"), "{ev}");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// searchFile → 首命中急送批次 + 终包（done=true 带 rest），全程经 outbox
    #[test]
    fn bridge_search_file_streams_batches_then_done() {
        let dir = std::env::temp_dir().join(format!("crabpad-br-sf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("big.log");
        let mut body = String::new();
        for i in 1..=50u64 {
            if i % 10 == 0 {
                body.push_str(&format!("ERROR line {i}\n"));
            } else {
                body.push_str(&format!("ok line {i}\n"));
            }
        }
        std::fs::write(&p, &body).unwrap();

        let mut app = AppShell::new(None);
        let raw = json!({
            "t": "searchFile", "seq": 7, "path": p.to_string_lossy(), "encoding": "UTF-8",
            "conditions": [{ "connector": null, "rule": "contains", "text": "ERROR", "caseSensitive": false }],
        })
        .to_string();
        let msgs = bridge_cmds(&mut app, &raw);
        assert!(msgs.len() >= 2, "首命中急送 + 终包 ≥ 2 条: {msgs:?}");
        let first: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
        assert_eq!(first["t"], "searchResult");
        assert_eq!(first["done"].as_bool(), Some(false));
        assert_eq!(first["seq"].as_i64(), Some(7));
        assert_eq!(first["lines"].as_array().unwrap().len(), 1, "首命中单条急送");
        let last: serde_json::Value = serde_json::from_str(msgs.last().unwrap()).unwrap();
        assert_eq!(last["done"].as_bool(), Some(true));
        assert_eq!(last["truncated"].as_bool(), Some(false));
        // 全量命中 = 各批次 + 终包 rest 拼接 = {10,20,30,40,50}
        let mut all: Vec<u64> = Vec::new();
        for m in &msgs {
            let v: serde_json::Value = serde_json::from_str(m).unwrap();
            if v["t"] == "searchResult" {
                all.extend(v["lines"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap()));
            }
        }
        all.sort_unstable();
        assert_eq!(all, vec![10, 20, 30, 40, 50]);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// searchCancel 不回包（老架构语义：置失效位即静默）；searchFileExtract → 全文命中行
    #[test]
    fn bridge_search_cancel_silent_and_extract_full_lines() {
        let dir = std::env::temp_dir().join(format!("crabpad-br-se-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("big.log");
        std::fs::write(&p, "hit 甲\nmiss\nhit 乙\n").unwrap();

        let mut app = AppShell::new(None);
        assert!(bridge_cmds(&mut app, r#"{"t":"searchCancel"}"#).is_empty(), "searchCancel 不回包");

        let raw = json!({
            "t": "searchFileExtract", "path": p.to_string_lossy(), "encoding": "UTF-8",
            "conditions": [{ "connector": null, "rule": "contains", "text": "hit", "caseSensitive": false }],
        })
        .to_string();
        let msgs = bridge_cmds(&mut app, &raw);
        assert_eq!(msgs.len(), 1);
        let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
        assert_eq!(v["t"], "searchExtractResult");
        assert_eq!(v["text"], "hit 甲\nhit 乙");
        assert_eq!(v["hits"].as_u64(), Some(2));
        assert_eq!(v["truncated"].as_bool(), Some(false));

        // 条件非法 → 静默丢弃（老架构 parse_inbound 失败即丢包）
        let bad = json!({
            "t": "searchFile", "seq": 1, "path": p.to_string_lossy(), "encoding": "UTF-8",
            "conditions": [{ "rule": "regex", "text": "x" }],
        })
        .to_string();
        assert!(bridge_cmds(&mut app, &bad).is_empty(), "非法 conditions 不回包");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// readImage → imageData（data URL / error）；imagePaste → imagePasted / imagePasteFailed
    #[test]
    fn bridge_read_image_and_image_paste() {
        let dir = std::env::temp_dir().join(format!("crabpad-br-img-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("i.png");
        std::fs::write(&png, [0x89u8, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]).unwrap();
        let md = dir.join("doc.md");
        std::fs::write(&md, "# x").unwrap();

        let mut app = AppShell::new(None);
        let raw = json!({ "t": "readImage", "path": png.to_string_lossy() }).to_string();
        let msgs = bridge_cmds(&mut app, &raw);
        assert_eq!(msgs.len(), 1);
        let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
        assert_eq!(v["t"], "imageData");
        assert!(v["dataUrl"].as_str().unwrap().starts_with("data:image/png;base64,"), "{v}");
        assert!(v.get("error").is_none(), "成功不带 error 键");

        let miss = json!({ "t": "readImage", "path": dir.join("nope.png").to_string_lossy() }).to_string();
        let emsgs = bridge_cmds(&mut app, &miss);
        let ev: serde_json::Value = serde_json::from_str(&emsgs[0]).unwrap();
        assert_eq!(ev["dataUrl"], "");
        assert!(ev["error"].as_str().unwrap().contains("无法读取"), "{ev}");

        // imagePaste：mdPath=null → 失败提示；正常 → assets/截图-… 落盘并回相对路径
        let nullmd = json!({ "t": "imagePaste", "dataBase64": "AAAA", "mdPath": null }).to_string();
        let nmsgs = bridge_cmds(&mut app, &nullmd);
        let nv: serde_json::Value = serde_json::from_str(&nmsgs[0]).unwrap();
        assert_eq!(nv["t"], "imagePasteFailed");
        assert!(nv["error"].as_str().unwrap().contains("先保存"), "{nv}");

        let b64 = crate::large::base64_encode(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]);
        let ok = json!({ "t": "imagePaste", "dataBase64": b64, "mdPath": md.to_string_lossy() }).to_string();
        let omsgs = bridge_cmds(&mut app, &ok);
        let ov: serde_json::Value = serde_json::from_str(&omsgs[0]).unwrap();
        assert_eq!(ov["t"], "imagePasted");
        let rel = ov["path"].as_str().unwrap();
        assert!(rel.starts_with("assets/") && rel.ends_with(".png"), "{rel}");
        assert!(dir.join(rel.replace('/', "\\")).exists(), "落盘文件应存在");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A.20：formatTextReq（JSON/JSONC/SQL/Markdown/XML + 错误回包 + 非法请求静默丢弃）
    #[test]
    fn bridge_format_text_req_all_formats_and_guards() {
        let mut app = AppShell::new(None);

        // JSON format
        let msgs = bridge_cmds(
            &mut app,
            &json!({"t": "formatTextReq", "reqId": 11, "format": "json", "action": "format", "text": "{\"a\":1}"}).to_string(),
        );
        assert_eq!(msgs.len(), 1);
        let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
        assert_eq!(v["t"], "formatTextResp");
        assert_eq!(v["reqId"], 11);
        assert_eq!(v["text"], "{\n  \"a\": 1\n}");
        assert!(v.get("error").is_none());

        // JSON minify / escape / unescape
        let msgs = bridge_cmds(
            &mut app,
            &json!({"t": "formatTextReq", "reqId": 12, "format": "json", "action": "escape", "text": "{\n  \"a\": 1\n}"}).to_string(),
        );
        let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
        assert_eq!(v["text"], r#""{\"a\":1}""#);

        // SQL format
        let msgs = bridge_cmds(
            &mut app,
            &json!({"t": "formatTextReq", "reqId": 13, "format": "sql", "action": "format", "text": "select a from t where x=1"}).to_string(),
        );
        let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
        assert_eq!(v["text"], "SELECT a\nFROM t\nWHERE x = 1");

        //语法错误 → formatTextResp 带 error 且 text=""
        let msgs = bridge_cmds(
            &mut app,
            &json!({"t": "formatTextReq", "reqId": 14, "format": "xml", "action": "format", "text": "<a/><b>"}).to_string(),
        );
        let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
        assert_eq!(v["reqId"], 14);
        assert_eq!(v["text"], "");
        assert!(v["error"].as_str().unwrap().contains("XML"));

        // 非法请求（reqId<=0 或 sql+minify）→ 静默丢弃
        assert!(bridge_cmds(
            &mut app,
            &json!({"t": "formatTextReq", "reqId": 0, "format": "json", "action": "format", "text": "{}"}).to_string()
        )
        .is_empty());
        assert!(bridge_cmds(
            &mut app,
            &json!({"t": "formatTextReq", "reqId": 15, "format": "sql", "action": "minify", "text": "select 1"}).to_string()
        )
        .is_empty());
    }

    /// A.20：memInfo / memRelease / runCommand / diffPick / cache* / portableSet / plugin* 端到端桥契约
    #[test]
    fn bridge_mem_run_diff_cache_portable_plugin_contracts() {
        let dir = std::env::temp_dir().join(format!("crabpad-br-a20-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = AppShell::new(None).with_store(crate::appstore::AppStore::at(Some(dir.clone())));

        // memInfo & memRelease
        let msgs = bridge_cmds(&mut app, r#"{"t":"memInfo"}"#);
        let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
        assert_eq!(v["t"], "memInfoResult");
        assert!(v["hostWS"].as_u64().unwrap() > 0);
        assert_eq!(v["webWS"], 0);
        assert_eq!(v["webProcCount"], 0);

        let msgs = bridge_cmds(&mut app, r#"{"t":"memRelease"}"#);
        let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
        assert_eq!(v["t"], "memReleaseResult");
        assert_eq!(v["ok"], true);
        assert_eq!(v["releasedProc"], 1);

        // runCommand：空命令静默；不存在命令回 ok=false + error
        assert!(bridge_cmds(&mut app, r#"{"t":"runCommand","command":"   "}"#).is_empty());
        let msgs = bridge_cmds(
            &mut app,
            r#"{"t":"runCommand","command":"Z:\\nonexistent_crabpad_bin_999.exe"}"#,
        );
        let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
        assert_eq!(v["t"], "runCommandResult");
        assert_eq!(v["ok"], false);
        assert!(v["error"].as_str().unwrap().contains("无法启动命令"));

        // diffPick（注入路径免模态弹窗）
        let diff_file = dir.join("cmp.json");
        std::fs::write(&diff_file, r#"{"k":1}"#).unwrap();
        let msgs = bridge_cmds(
            &mut app,
            &json!({"t": "diffPick", "path": diff_file.to_string_lossy()}).to_string(),
        );
        let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
        assert_eq!(v["t"], "diffLoaded");
        assert_eq!(v["text"], r#"{"k":1}"#);
        assert_eq!(v["format"], "JSON");

        // cacheSetUdf / cacheInfo / cacheClean / portableSet
        let msgs = bridge_cmds(&mut app, r#"{"t":"cacheSetUdf","path":"relative/path"}"#);
        let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
        assert_eq!(v["t"], "cacheSetDone");
        assert_eq!(v["restartNeeded"], false);
        assert!(v["error"].as_str().unwrap().contains("绝对路径"));

        let custom_udf = dir.join("my_cache");
        let msgs = bridge_cmds(
            &mut app,
            &json!({"t": "cacheSetUdf", "path": custom_udf.to_string_lossy()}).to_string(),
        );
        let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
        assert_eq!(v["t"], "cacheSetDone");
        assert_eq!(v["restartNeeded"], true);

        let msgs = bridge_cmds(&mut app, r#"{"t":"cacheInfo"}"#);
        let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
        assert_eq!(v["t"], "cacheInfoResult");
        assert_eq!(
            v["udfPath"].as_str(),
            Some(custom_udf.to_string_lossy().as_ref())
        );
        assert_eq!(v["sizeBytes"], 0);

        let msgs = bridge_cmds(&mut app, r#"{"t":"cacheClean"}"#);
        let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
        assert_eq!(v["t"], "cacheCleanScheduled");
        assert!(app.store.cache_clean_on_exit());

        let msgs = bridge_cmds(&mut app, r#"{"t":"portableSet","enabled":true}"#);
        let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
        assert_eq!(v["t"], "portableSetDone");
        assert_eq!(v["restartNeeded"], true);

        // pluginSetEnabled / pluginUninstall
        assert!(bridge_cmds(&mut app, r#"{"t":"pluginSetEnabled","id":"../bad","enabled":false}"#).is_empty());
        let msgs = bridge_cmds(
            &mut app,
            r#"{"t":"pluginSetEnabled","id":"crabpad-lang-json","enabled":false}"#,
        );
        let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
        assert_eq!(v["t"], "pluginSetEnabledResult");
        assert_eq!(v["ok"], true);
        assert!(!app.store.plugin_enabled("crabpad-lang-json"));

        // 系统内置插件不可卸载
        let msgs = bridge_cmds(
            &mut app,
            r#"{"t":"pluginUninstall","id":"crabpad-lang-json"}"#,
        );
        let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
        assert_eq!(v["t"], "pluginUninstallResult");
        assert_eq!(v["ok"], false);
        assert!(v["error"].as_str().unwrap().contains("系统内置插件"));

        // 用户插件目录卸载成功
        let user_plg = dir.join("plugins").join("crabpad-user-demo");
        std::fs::create_dir_all(&user_plg).unwrap();
        let msgs = bridge_cmds(
            &mut app,
            r#"{"t":"pluginUninstall","id":"crabpad-user-demo"}"#,
        );
        let v: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
        assert_eq!(v["t"], "pluginUninstallResult");
        assert_eq!(v["ok"], true);
        assert!(!user_plg.exists());

        std::fs::remove_dir_all(&dir).ok();
    }

    // ---------- A.21 会议域桥契约（16 条命令端到端） ----------

    /// 会议域全链路：模式开关 → 草稿建会 → 状态/笔记/参会人 → 启动（本构建录音
    /// 缺席走老失败路径）→ 暂停/继续/结束 → 改名 → 列表 → 打开；外加非法入站
    /// 静默丢包（负向）。用临时目录作 AppStore 根，绝不触真实 %APPDATA%\CrabPad。
    #[test]
    fn bridge_meeting_session_lifecycle_end_to_end() {
        let dir = std::env::temp_dir().join(format!(
            "crabpad-ash-meeting-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = AppShell::new(None).with_store(AppStore::at(Some(dir.clone())));

        // 模式开关（老架构 modeOn/modeOff 恒回 actionResult）
        let v: serde_json::Value =
            serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingModeOn"}"#).unwrap()).unwrap();
        assert_eq!(v["t"], "meetingActionResult");
        assert_eq!(v["action"], "modeOn");
        assert_eq!(v["ok"], true);
        assert_eq!(v["state"], "idle");
        assert_eq!(v["seconds"], 0);
        assert!(v.get("error").is_none(), "成功包不带 error 键");

        // 建草稿会：三级目录 + meeting.json 落盘 + phase=draft
        let create = r#"{"t":"meetingCreateDraft","project":"研发部","title":"周会","participants":[{"name":"张三","organization":"研发部","title":"经理","contact":"138"}]}"#;
        let v: serde_json::Value = serde_json::from_str(&bridge_cmd(&mut app, create).unwrap()).unwrap();
        assert_eq!(v["t"], "meetingCreateResult");
        assert_eq!(v["ok"], true);
        assert_eq!(v["phase"], "draft");
        let id = v["meetingId"].as_str().unwrap().to_string();
        let session_dir = PathBuf::from(v["dir"].as_str().unwrap());
        assert!(session_dir.is_dir());
        // 三级树：<根>\meetings\<项目>\<yyyymmdd>\<yyyymmdd-HHMMSS>
        assert_eq!(session_dir.file_name().unwrap().to_string_lossy(), id);
        assert_eq!(
            session_dir.parent().unwrap().file_name().unwrap().to_string_lossy().len(),
            8,
            "日期层为 8 位"
        );
        assert_eq!(
            session_dir.parent().unwrap().parent().unwrap().file_name().unwrap().to_string_lossy(),
            "研发部"
        );
        assert_eq!(session_dir.parent().unwrap().parent().unwrap().parent().unwrap().file_name().unwrap().to_string_lossy(), "meetings");
        let disk = crate::meeting::load_session(&session_dir).unwrap();
        assert_eq!(disk.phase, crate::meeting::Phase::Draft);
        assert_eq!(disk.participants.len(), 1);

        // 草稿阶段 status：draft/0 秒；localEngine 与 llmConfigured 如实 false
        let v: serde_json::Value =
            serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingStatus"}"#).unwrap()).unwrap();
        assert_eq!(v["t"], "meetingStatusResult");
        assert_eq!(v["state"], "draft");
        assert_eq!(v["seconds"], 0);
        assert_eq!(v["chunksDone"], 0);
        assert_eq!(v["localEngine"]["bundled"], false);
        assert_eq!(v["localEngine"]["running"], false);
        assert_eq!(v["llmConfigured"], false);
        assert_eq!(v["participants"][0]["name"], "张三");

        // 笔记落盘（notes.md 原子写）
        let v: serde_json::Value = serde_json::from_str(
            &bridge_cmd(&mut app, r#"{"t":"meetingNotes","text":"要点一"}"#).unwrap(),
        )
        .unwrap();
        assert_eq!(v["action"], "notes");
        assert_eq!(v["ok"], true);
        assert_eq!(crate::meeting::load_notes(&session_dir), "要点一");

        // 参会人更新（幂等 ok）
        let patch = format!(
            r#"{{"t":"meetingUpdateParticipants","meetingId":"{id}","participants":[{{"name":"李四","organization":"","title":"","contact":""}}]}}"#
        );
        let v: serde_json::Value = serde_json::from_str(&bridge_cmd(&mut app, &patch).unwrap()).unwrap();
        assert_eq!(v["action"], "updateParticipants");
        assert_eq!(v["ok"], true);
        assert_eq!(crate::meeting::load_session(&session_dir).unwrap().participants[0].name, "李四");

        // 草稿不可暂停（状态机拒绝 → ok:false + 明示阶段）
        let v: serde_json::Value =
            serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingPause"}"#).unwrap()).unwrap();
        assert_eq!(v["ok"], false);
        assert_eq!(v["state"], "draft");
        assert_eq!(v["error"], "状态机拒绝 pause 于 draft 阶段");

        // 启动草稿：stateChanged(recording) + error 事件 + actionResult 失败包
        // （老架构录音启动失败同一条线形：builder 由 error 在场推导 ok:false）
        let start = format!(r#"{{"t":"meetingStartDraft","meetingId":"{id}"}}"#);
        let msgs = bridge_cmds(&mut app, &start);
        assert_eq!(msgs.len(), 3, "stateChanged + error 事件 + 动作回包：{msgs:?}");
        let ev0: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
        assert_eq!(ev0["t"], "meetingEvent");
        assert_eq!(ev0["kind"], "stateChanged");
        assert_eq!(ev0["payload"]["state"], "recording");
        assert_eq!(ev0["payload"]["meetingId"], id);
        assert_eq!(ev0["seq"], 1);
        let ev1: serde_json::Value = serde_json::from_str(&msgs[1]).unwrap();
        assert_eq!(ev1["kind"], "error");
        assert!(ev1["payload"]["error"].as_str().unwrap().contains("录音组件"));
        let act: serde_json::Value = serde_json::from_str(&msgs[2]).unwrap();
        assert_eq!(act["action"], "start");
        assert_eq!(act["ok"], false);
        assert_eq!(act["state"], "recording", "阶段不回退（老架构同）");
        assert_eq!(crate::meeting::load_session(&session_dir).unwrap().phase, crate::meeting::Phase::Recording);

        // 录音开关：recordOn 前置通过但采集缺席如实回报；recordOff 幂等 ok
        let v: serde_json::Value =
            serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingRecordOn"}"#).unwrap()).unwrap();
        assert_eq!(v["action"], "recordOn");
        assert_eq!(v["ok"], false);
        assert!(v["error"].as_str().unwrap().contains("录音组件"));
        let v: serde_json::Value =
            serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingRecordOff"}"#).unwrap()).unwrap();
        assert_eq!(v["action"], "recordOff");
        assert_eq!(v["ok"], true);

        // 暂停 → 继续 → 结束（无采集/无待转写 ⇒ Stop 后立即 done，与老 M1 同）。
        // 注意：状态机命令回**多包**（stateChanged 事件在前、动作回包在后），
        // 断言动作回包须取末包（首包是事件，没有 ok 键——测试助手曾踩此坑）
        let msgs = bridge_cmds(&mut app, r#"{"t":"meetingPause"}"#);
        let ev: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
        assert_eq!(ev["kind"], "stateChanged");
        assert_eq!(ev["payload"]["state"], "paused");
        let v: serde_json::Value = serde_json::from_str(msgs.last().unwrap()).unwrap();
        assert_eq!(v["t"], "meetingActionResult");
        assert_eq!(v["ok"], true);
        assert_eq!(v["state"], "paused");
        let msgs = bridge_cmds(&mut app, r#"{"t":"meetingResume"}"#);
        let v: serde_json::Value = serde_json::from_str(msgs.last().unwrap()).unwrap();
        assert_eq!(v["state"], "recording");
        let msgs = bridge_cmds(&mut app, r#"{"t":"meetingStop"}"#);
        let states: Vec<String> = msgs
            .iter()
            .filter_map(|m| serde_json::from_str::<serde_json::Value>(m).ok())
            .filter(|v| v["t"] == "meetingEvent")
            .map(|v| v["payload"]["state"].as_str().unwrap_or("").to_string())
            .collect();
        assert_eq!(states, vec!["stopping".to_string(), "done".to_string()]);
        let last: serde_json::Value = serde_json::from_str(msgs.last().unwrap()).unwrap();
        assert_eq!(last["t"], "meetingActionResult");
        assert_eq!(last["action"], "stop");
        assert_eq!(last["state"], "done");
        assert_eq!(last["ok"], true);
        assert!(crate::meeting::load_session(&session_dir).unwrap().ended_unix.is_some());

        // 改名 = 目录名（meeting.json 随目录迁移）
        let v: serde_json::Value =
            serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingRename","title":"季度复盘"}"#).unwrap())
                .unwrap();
        assert_eq!(v["action"], "rename");
        assert_eq!(v["ok"], true);
        let renamed = session_dir.parent().unwrap().join("季度复盘");
        assert!(renamed.is_dir(), "目录已改名");
        assert!(!session_dir.exists());
        assert_eq!(crate::meeting::load_session(&renamed).unwrap().phase, crate::meeting::Phase::Done);
        // 空标题/同名 = 幂等 ok（不误建目录）
        let v: serde_json::Value =
            serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingRename","title":"季度复盘"}"#).unwrap())
                .unwrap();
        assert_eq!(v["ok"], true);

        // 列表：一条，含 hasMinutes/draft/recordings/createdAt 全键
        let v: serde_json::Value =
            serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingList"}"#).unwrap()).unwrap();
        assert_eq!(v["t"], "meetingListResult");
        assert_eq!(v["sessions"].as_array().unwrap().len(), 1);
        let row = &v["sessions"][0];
        assert_eq!(row["id"], id);
        assert_eq!(row["title"], "周会", "rename 改目录名不改 meeting.json title（老架构同）");
        assert_eq!(row["phase"], "done");
        assert_eq!(row["hasMinutes"], false);
        assert_eq!(row["draft"], false);
        assert!(row["recordings"].as_array().unwrap().is_empty());
        assert!(row["createdAt"].as_i64().unwrap() > 0);

        // 打开历史会话：stateChanged 事件 + 快照回包（含 notes 内容、minutes=null）
        let open = format!(r#"{{"t":"meetingOpen","id":"{id}"}}"#);
        let msgs = bridge_cmds(&mut app, &open);
        assert_eq!(msgs.len(), 2, "stateChanged + openResult：{msgs:?}");
        let ev: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
        assert_eq!(ev["kind"], "stateChanged");
        assert_eq!(ev["payload"]["state"], "done");
        let op: serde_json::Value = serde_json::from_str(&msgs[1]).unwrap();
        assert_eq!(op["t"], "meetingOpenResult");
        assert_eq!(op["ok"], true);
        assert_eq!(op["meetingId"], id);
        assert_eq!(op["phase"], "done");
        assert_eq!(op["notes"], "要点一");
        assert!(op["minutes"].is_null(), "无纪要 = null（前端协议已归一缺省键）");
        assert_eq!(op["participants"][0]["name"], "李四");
        assert!(op["seconds"].as_i64().unwrap() >= 0);

        std::fs::remove_dir_all(&dir).ok();
    }

    /// 负向：非法入站一律**静默丢包**（与老 `parse_inbound` 失败同语义），
    /// 绝不回半成品包；打开不存在会话回 ok:false。
    #[test]
    fn bridge_meeting_rejects_malformed_inbound_silently() {
        let dir = std::env::temp_dir().join(format!(
            "crabpad-ash-meeting-neg-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = AppShell::new(None).with_store(AppStore::at(Some(dir.clone())));

        // 缺 title / title 空白 / title 超长 / 字符串参会人（老架构有回归单测钉死拒字符串）
        assert!(bridge_cmds(&mut app, r#"{"t":"meetingCreateDraft","project":"p"}"#).is_empty());
        assert!(bridge_cmds(&mut app, r#"{"t":"meetingCreateDraft","project":"p","title":"   ","participants":[]}"#).is_empty());
        let long_title = "x".repeat(crate::meeting::MEETING_TITLE_MAX + 1);
        assert!(bridge_cmds(
            &mut app,
            &format!(r#"{{"t":"meetingCreateDraft","project":"p","title":"{long_title}","participants":[]}}"#)
        )
        .is_empty());
        assert!(bridge_cmds(
            &mut app,
            r#"{"t":"meetingCreateDraft","project":"p","title":"x","participants":["legacy"]}"#
        )
        .is_empty());
        // meetingId 非法（空 / 含 `..` / 含路径分隔符）→ 丢包
        assert!(bridge_cmds(&mut app, r#"{"t":"meetingStartDraft","meetingId":"  "}"#).is_empty());
        assert!(bridge_cmds(&mut app, r#"{"t":"meetingStartDraft","meetingId":"a..b"}"#).is_empty());
        assert!(bridge_cmds(&mut app, r#"{"t":"meetingStartDraft","meetingId":"a\\b"}"#).is_empty());
        assert!(bridge_cmds(&mut app, r#"{"t":"meetingStartDraft"}"#).is_empty());
        // meetingNotes 缺 text → 丢包
        assert!(bridge_cmds(&mut app, r#"{"t":"meetingNotes"}"#).is_empty());
        // meetingOpen 空 id → 丢包；不存在 id → 如实 ok:false
        assert!(bridge_cmds(&mut app, r#"{"t":"meetingOpen","id":"  "}"#).is_empty());
        let v: serde_json::Value =
            serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingOpen","id":"nope"}"#).unwrap())
                .unwrap();
        assert_eq!(v["t"], "meetingOpenResult");
        assert_eq!(v["ok"], false);
        assert_eq!(v["error"], "会话不存在");
        // 无会话时的动作回包：state=idle/seconds=0，错误文案与老架构一致
        let v: serde_json::Value =
            serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingPause"}"#).unwrap()).unwrap();
        assert_eq!(v["ok"], false);
        assert_eq!(v["state"], "idle");
        assert_eq!(v["seconds"], 0);
        assert_eq!(v["error"], "无进行中的会议");
        let v: serde_json::Value =
            serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingNotes","text":"x"}"#).unwrap())
                .unwrap();
        assert_eq!(v["error"], "无进行中的会议");
        // 未开会时 recordOn 拒绝（老架构同文案），recordOff 幂等 ok
        let v: serde_json::Value =
            serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingRecordOn"}"#).unwrap()).unwrap();
        assert_eq!(v["error"], "仅进行中的会议可开录音");

        std::fs::remove_dir_all(&dir).ok();
    }

    // ---------- A.22 会议域第二批桥契约（转写段改写 / 归档 / 定位 / 合并 / 检索 / LLM·ASR 面） ----------

    /// 第二批 8 条命令端到端：建会→启动→（注入转写段）→归档→打开→改段→定位（负向）
    /// →合并（负向 + 正向）→检索（lexical/semantic）→重转段守卫链→译段守卫链→总结前置半段。
    /// **`meetingReveal` 成功路径不在此测**：它会真起一个资源管理器窗口（有副作用），
    /// 故单测只覆盖纯函数式守卫与失败分支；成功路径依赖 `appio::reveal_in_explorer`
    /// （与老 `ffi::reveal_in_explorer` 同形：ShellExecuteW + /select）。
    #[test]
    fn bridge_meeting_a22_commands_end_to_end() {
        let dir = std::env::temp_dir().join(format!(
            "crabpad-ash-meeting-a22-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = AppShell::new(None).with_store(AppStore::at(Some(dir.clone())));

        let create = r#"{"t":"meetingCreateDraft","project":"研发部","title":"周会","participants":[{"name":"张三","organization":"研发部","title":"经理","contact":"138"}]}"#;
        let v: serde_json::Value = serde_json::from_str(&bridge_cmd(&mut app, create).unwrap()).unwrap();
        let id = v["meetingId"].as_str().unwrap().to_string();
        let session_dir = PathBuf::from(v["dir"].as_str().unwrap());
        let start = format!(r#"{{"t":"meetingStartDraft","meetingId":"{id}"}}"#);
        bridge_cmds(&mut app, &start);
        assert_eq!(
            crate::meeting::load_session(&session_dir).unwrap().phase,
            crate::meeting::Phase::Recording
        );

        // 注入转写段（模拟一次真实转写产物）：seq=1 成功、seq=2 失败占位且带旧译文
        {
            let mut s = crate::meeting::load_session(&session_dir).unwrap();
            s.transcripts.push(crate::meeting::TranscriptPara {
                seq: 1,
                speaker: "张三".into(),
                text: "讨论了缓存穿透的优化方案".into(),
                t0: 65,
                t1: 70,
                ok: true,
                translation: None,
            });
            s.transcripts.push(crate::meeting::TranscriptPara {
                seq: 2,
                speaker: "?".into(),
                text: String::new(),
                t0: 70,
                t1: 80,
                ok: false,
                translation: Some("stale".into()),
            });
            crate::meeting::save_session_atomic(&session_dir, &s).unwrap();
            crate::meeting::save_notes(&session_dir, "[01:05] ● 缓存命中率需提升").unwrap();
        }

        // meetingArchive：归档进行中会话 → cancelled + 落盘 + stateChanged 事件
        let arch = format!(r#"{{"t":"meetingArchive","id":"{id}"}}"#);
        let msgs = bridge_cmds(&mut app, &arch);
        assert_eq!(msgs.len(), 2, "stateChanged + actionResult：{msgs:?}");
        let ev: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
        assert_eq!(ev["kind"], "stateChanged");
        assert_eq!(ev["payload"]["state"], "cancelled");
        assert_eq!(ev["payload"]["meetingId"], id);
        let v: serde_json::Value = serde_json::from_str(msgs.last().unwrap()).unwrap();
        assert_eq!(v["t"], "meetingActionResult");
        assert_eq!(v["action"], "archive");
        assert_eq!(v["ok"], true);
        let archived = crate::meeting::load_session(&session_dir).unwrap();
        assert_eq!(archived.phase, crate::meeting::Phase::Cancelled);
        assert!(archived.ended_unix.is_some(), "归档同时落结束时刻");
        // 重复归档已终结会话 → 「会话不存在或已结束」（老 archive_disposition 同语义）
        let v: serde_json::Value = serde_json::from_str(&bridge_cmd(&mut app, &arch).unwrap()).unwrap();
        assert_eq!(v["ok"], false);
        assert_eq!(v["error"], "会话不存在或已结束");
        // 不存在的 id → 同文案
        let v: serde_json::Value =
            serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingArchive","id":"nope"}"#).unwrap()).unwrap();
        assert_eq!(v["error"], "会话不存在或已结束");

        // meetingOpen 载入（已终结，非活跃 → 允许）后进入工作台态
        let open = format!(r#"{{"t":"meetingOpen","id":"{id}"}}"#);
        let msgs = bridge_cmds(&mut app, &open);
        let op: serde_json::Value = serde_json::from_str(msgs.last().unwrap()).unwrap();
        assert_eq!(op["ok"], true);
        assert_eq!(op["phase"], "cancelled");
        assert_eq!(op["transcripts"].as_array().unwrap().len(), 2);
        assert_eq!(op["notes"], "[01:05] ● 缓存命中率需提升");

        // meetingUpdateTranscript：改段成功 → transcript 事件 + 回包；translation 清空
        let upd = r#"{"t":"meetingUpdateTranscript","seq":2,"speaker":"李四","text":"补充：缓存改造列入下季度"}"#;
        let msgs = bridge_cmds(&mut app, upd);
        assert_eq!(msgs.len(), 2, "事件 + 动作回包：{msgs:?}");
        let ev: serde_json::Value = serde_json::from_str(&msgs[0]).unwrap();
        assert_eq!(ev["kind"], "transcript");
        assert_eq!(ev["payload"]["seq"], 2);
        assert_eq!(ev["payload"]["speaker"], "李四");
        assert_eq!(ev["payload"]["ok"], true, "人工修正后失败占位转正");
        assert!(ev["payload"]["translation"].is_null(), "正文改写清空旧译文");
        let v: serde_json::Value = serde_json::from_str(msgs.last().unwrap()).unwrap();
        assert_eq!(v["action"], "updateTranscript");
        assert_eq!(v["ok"], true);
        let on_disk = crate::meeting::load_session(&session_dir).unwrap();
        assert_eq!(on_disk.transcripts[1].text, "补充：缓存改造列入下季度");
        assert!(on_disk.transcripts[1].ok);
        // 不存在的 seq → 「转写段不存在」
        let v: serde_json::Value = serde_json::from_str(
            &bridge_cmd(&mut app, r#"{"t":"meetingUpdateTranscript","seq":99,"speaker":"a","text":"b"}"#).unwrap(),
        )
        .unwrap();
        assert_eq!(v["ok"], false);
        assert_eq!(v["error"], "转写段不存在");

        // meetingReveal 守卫：非法名 / 不存在文件（成功路径见测试文档注释）
        let v: serde_json::Value = serde_json::from_str(
            &bridge_cmd(&mut app, r#"{"t":"meetingReveal","name":"a/b.md"}"#).unwrap(),
        )
        .unwrap();
        assert_eq!(v["action"], "reveal");
        assert_eq!(v["error"], "非法文件名");
        for bad in [r#"{"t":"meetingReveal","name":"..\\x.md"}"#, r#"{"t":"meetingReveal","name":"nope.md"}"#] {
            let v: serde_json::Value =
                serde_json::from_str(&bridge_cmd(&mut app, bad).unwrap()).unwrap();
            assert_eq!(v["ok"], false, "{bad}");
        }
        let v: serde_json::Value =
            serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingReveal","name":"nope.md"}"#).unwrap()).unwrap();
        assert_eq!(v["error"], "文件不存在或越出会话目录");

        // meetingAudioMerge：无切片 → 失败包（meetingId 仍带）；补齐两片 → ok + 产物落盘
        let v: serde_json::Value =
            serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingAudioMerge"}"#).unwrap()).unwrap();
        assert_eq!(v["t"], "meetingAudioMergeResult");
        assert_eq!(v["meetingId"], id);
        assert_eq!(v["ok"], false);
        assert!(v["error"].as_str().unwrap().contains("无录音切片"), "实际: {}", v["error"]);
        std::fs::write(
            session_dir.join("chunk-001.wav"),
            crate::meeting::build_wav(&vec![1u8; 3200]),
        )
        .unwrap();
        std::fs::write(
            session_dir.join("chunk-002.wav"),
            crate::meeting::build_wav(&vec![2u8; 3200]),
        )
        .unwrap();
        let v: serde_json::Value =
            serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingAudioMerge"}"#).unwrap()).unwrap();
        assert_eq!(v["ok"], true);
        assert!(v.get("error").is_none());
        let full = session_dir.join(crate::meeting::FULL_RECORDING_NAME);
        assert!(full.is_file(), "合并产物落会话目录");
        assert_eq!(
            crate::meeting::wav_duration_ms(&std::fs::read(&full).unwrap()),
            Some(200)
        );

        // meetingSearch：lexical 命中 notes/transcript；semantic 显式降级
        let v: serde_json::Value = serde_json::from_str(
            &bridge_cmd(&mut app, r#"{"t":"meetingSearch","query":"缓存","mode":"lexical"}"#).unwrap(),
        )
        .unwrap();
        assert_eq!(v["t"], "meetingSearchResult");
        assert_eq!(v["query"], "缓存");
        assert_eq!(v["mode"], "lexical");
        assert_eq!(v["degraded"], false);
        let kinds: Vec<String> = v["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["kind"].as_str().unwrap_or("").to_string())
            .collect();
        assert!(kinds.contains(&"notes".to_string()), "{kinds:?}");
        assert!(kinds.contains(&"transcript".to_string()), "{kinds:?}");
        let v: serde_json::Value = serde_json::from_str(
            &bridge_cmd(&mut app, r#"{"t":"meetingSearch","query":"缓存","mode":"semantic"}"#).unwrap(),
        )
        .unwrap();
        assert_eq!(v["degraded"], true);
        assert_eq!(v["items"].as_array().unwrap().len(), 0);
        assert!(v["error"].as_str().unwrap().contains("CapabilityUnavailable"));
        let v: serde_json::Value = serde_json::from_str(
            &bridge_cmd(&mut app, r#"{"t":"meetingSearch","query":"缓存","mode":"hybrid","limit":1}"#).unwrap(),
        )
        .unwrap();
        assert_eq!(v["degraded"], true, "hybrid 语义部分未启用 → 按 lexical 执行并标降级");
        assert_eq!(v["items"].as_array().unwrap().len(), 1, "limit 生效");
        assert!(v["error"].as_str().unwrap().contains("hybrid"));

        // meetingRetrySeg 守卫链：seq=1 已有切片且 ok → 「该段已转写成功」
        let v: serde_json::Value = serde_json::from_str(
            &bridge_cmd(&mut app, &format!(r#"{{"t":"meetingRetrySeg","meetingId":"{id}","seq":1}}"#)).unwrap(),
        )
        .unwrap();
        assert_eq!(v["action"], "retrySeg");
        assert_eq!(v["ok"], false);
        assert_eq!(v["error"], "该段已转写成功");
        // 无切片 → 「音频切片不存在，无法重转」（先于段状态判定，与老架构同序）
        let v: serde_json::Value = serde_json::from_str(
            &bridge_cmd(&mut app, &format!(r#"{{"t":"meetingRetrySeg","meetingId":"{id}","seq":999}}"#)).unwrap(),
        )
        .unwrap();
        assert_eq!(v["error"], "音频切片不存在，无法重转");
        // 片在、段存在但为失败占位 → 本构建无 ASR 栈 ⇒ 老「ASR 未配置」文案
        std::fs::write(
            session_dir.join("chunk-003.wav"),
            crate::meeting::build_wav(&vec![3u8; 3200]),
        )
        .unwrap();
        {
            let mut s = crate::meeting::load_session(&session_dir).unwrap();
            s.transcripts.push(crate::meeting::TranscriptPara {
                seq: 3,
                speaker: "?".into(),
                text: String::new(),
                t0: 80,
                t1: 90,
                ok: false,
                translation: None,
            });
            crate::meeting::save_session_atomic(&session_dir, &s).unwrap();
        }
        // 内存态刷新（重新打开以载入刚注入的段）
        bridge_cmds(&mut app, &open);
        let v: serde_json::Value = serde_json::from_str(
            &bridge_cmd(&mut app, &format!(r#"{{"t":"meetingRetrySeg","meetingId":"{id}","seq":3}}"#)).unwrap(),
        )
        .unwrap();
        assert_eq!(v["ok"], false);
        assert_eq!(v["error"], "ASR 未配置（设置 → 会议纪要，填写服务地址与密钥）");
        // 会话不匹配 → 「打开的会议已变化」
        let v: serde_json::Value = serde_json::from_str(
            &bridge_cmd(&mut app, &format!(r#"{{"t":"meetingRetrySeg","meetingId":"other","seq":3}}"#)).unwrap(),
        )
        .unwrap();
        assert_eq!(v["error"], "打开的会议已变化");

        // meetingTranslateSeg：本构建无设置面 ⇒ translateLang 恒 off（老架构缺省）
        // ⇒ 与老架构默认态逐字同包
        let v: serde_json::Value = serde_json::from_str(
            &bridge_cmd(&mut app, &format!(r#"{{"t":"meetingTranslateSeg","meetingId":"{id}","seq":1}}"#)).unwrap(),
        )
        .unwrap();
        assert_eq!(v["action"], "translateSeg");
        assert_eq!(v["ok"], false);
        assert_eq!(v["error"], "未开启翻译（会议设置 → 纪要生成 → 译文语言）");

        // meetingSummarize：前置半段全落地（笔记 + 标题/参会人覆盖落盘）→ LLM 失败包
        let sum = r#"{"t":"meetingSummarize","text":"要点一\n要点二","title":"季度复盘","participants":["王五","赵六"]}"#;
        let v: serde_json::Value = serde_json::from_str(&bridge_cmd(&mut app, sum).unwrap()).unwrap();
        assert_eq!(v["t"], "meetingSummaryResult");
        assert_eq!(v["meetingId"], id);
        assert_eq!(v["ok"], false);
        assert!(v["error"].as_str().unwrap().contains("LLM 未配置"));
        assert!(v.get("markdown").is_none() && v.get("path").is_none());
        let after = crate::meeting::load_session(&session_dir).unwrap();
        assert_eq!(after.title, "季度复盘", "标题覆盖落盘（老架构同）");
        assert_eq!(
            after.participants.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            vec!["王五", "赵六"],
            "参会人按名单整体替换"
        );
        assert_eq!(crate::meeting::load_notes(&session_dir), "要点一\n要点二");
        // 无会话时总结 → actionResult 失败（老架构前置失败走动作回包而非 summaryResult）
        app.meeting = None;
        app.meeting_dir = None;
        let v: serde_json::Value = serde_json::from_str(&bridge_cmd(&mut app, sum).unwrap()).unwrap();
        assert_eq!(v["t"], "meetingActionResult");
        assert_eq!(v["action"], "summarize");
        assert_eq!(v["error"], "无进行中的会议");

        std::fs::remove_dir_all(&dir).ok();
    }

    /// A.22 负向：非法入站仍静默丢包（含 seq 超界/类型错、mode 白名单外、
    /// participants 非字符串数组、archive 非法 id）
    #[test]
    fn bridge_meeting_a22_rejects_malformed_inbound_silently() {
        let dir = std::env::temp_dir().join(format!(
            "crabpad-ash-meeting-a22neg-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = AppShell::new(None).with_store(AppStore::at(Some(dir.clone())));

        // updateTranscript：缺 seq / 缺 speaker / 缺 text / seq 超 u32 / seq 为字符串
        assert!(bridge_cmds(&mut app, r#"{"t":"meetingUpdateTranscript","speaker":"a","text":"b"}"#).is_empty());
        assert!(bridge_cmds(&mut app, r#"{"t":"meetingUpdateTranscript","seq":1,"text":"b"}"#).is_empty());
        assert!(bridge_cmds(&mut app, r#"{"t":"meetingUpdateTranscript","seq":1,"speaker":"a"}"#).is_empty());
        assert!(bridge_cmds(&mut app, r#"{"t":"meetingUpdateTranscript","seq":4294967296,"speaker":"a","text":"b"}"#).is_empty());
        assert!(bridge_cmds(&mut app, r#"{"t":"meetingUpdateTranscript","seq":"1","speaker":"a","text":"b"}"#).is_empty());
        // archive：缺 id 静默丢包（老 parse_inbound 同）；**有** id 但不合法/不存在
        // 不丢包——老架构对 id 零校验，查不到即「会话不存在或已结束」
        assert!(bridge_cmds(&mut app, r#"{"t":"meetingArchive"}"#).is_empty());
        assert!(bridge_cmds(&mut app, r#"{"t":"meetingArchive","id":123}"#).is_empty());
        for odd in [r#"{"t":"meetingArchive","id":"  "}"#, r#"{"t":"meetingArchive","id":"a..b"}"#] {
            let v: serde_json::Value =
                serde_json::from_str(&bridge_cmd(&mut app, odd).unwrap()).unwrap();
            assert_eq!(v["action"], "archive", "{odd}");
            assert_eq!(v["ok"], false, "{odd}");
            assert_eq!(v["error"], "会话不存在或已结束", "{odd}");
        }
        // reveal：缺 name（空落在守卫里而非丢包）
        assert!(bridge_cmds(&mut app, r#"{"t":"meetingReveal"}"#).is_empty());
        // search：缺 query / 缺 mode / mode 白名单外
        assert!(bridge_cmds(&mut app, r#"{"t":"meetingSearch","mode":"lexical"}"#).is_empty());
        assert!(bridge_cmds(&mut app, r#"{"t":"meetingSearch","query":"x"}"#).is_empty());
        assert!(bridge_cmds(&mut app, r#"{"t":"meetingSearch","query":"x","mode":"vector"}"#).is_empty());
        // retrySeg / translateSeg：缺 meetingId 或 seq
        assert!(bridge_cmds(&mut app, r#"{"t":"meetingRetrySeg","seq":1}"#).is_empty());
        assert!(bridge_cmds(&mut app, r#"{"t":"meetingRetrySeg","meetingId":"m"}"#).is_empty());
        assert!(bridge_cmds(&mut app, r#"{"t":"meetingTranslateSeg","seq":1}"#).is_empty());
        assert!(bridge_cmds(&mut app, r#"{"t":"meetingTranslateSeg","meetingId":"m"}"#).is_empty());
        // summarize：缺 text / participants 非字符串数组
        assert!(bridge_cmds(&mut app, r#"{"t":"meetingSummarize"}"#).is_empty());
        assert!(bridge_cmds(&mut app, r#"{"t":"meetingSummarize","text":"x","participants":"王五"}"#).is_empty());
        assert!(bridge_cmds(&mut app, r#"{"t":"meetingSummarize","text":"x","participants":[1,2]}"#).is_empty());
        // 无会话时的守卫文案（有回包，不静默）
        let v: serde_json::Value = serde_json::from_str(
            &bridge_cmd(&mut app, r#"{"t":"meetingUpdateTranscript","seq":1,"speaker":"a","text":"b"}"#).unwrap(),
        )
        .unwrap();
        assert_eq!(v["error"], "无进行中的会议");
        let v: serde_json::Value =
            serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingAudioMerge"}"#).unwrap()).unwrap();
        assert_eq!(v["error"], "无打开的会议");
        // retrySeg：超长 meetingId 被白名单挡下（静默）；合法 id 无会话 → 守卫文案
        assert!(bridge_cmds(
            &mut app,
            &format!(
                r#"{{"t":"meetingRetrySeg","meetingId":"{}","seq":1}}"#,
                "x".repeat(200)
            )
        )
        .is_empty());
        assert!(bridge_cmds(&mut app, r#"{"t":"meetingRetrySeg","meetingId":"a..b","seq":1}"#).is_empty());
        let v: serde_json::Value = serde_json::from_str(
            &bridge_cmd(&mut app, r#"{"t":"meetingRetrySeg","meetingId":"m1","seq":1}"#).unwrap(),
        )
        .unwrap();
        assert_eq!(v["error"], "无打开的会议");
        let v: serde_json::Value = serde_json::from_str(
            &bridge_cmd(&mut app, r#"{"t":"meetingTranslateSeg","meetingId":"m","seq":1}"#).unwrap(),
        )
        .unwrap();
        assert_eq!(v["error"], "未开启翻译（会议设置 → 纪要生成 → 译文语言）");
        let v: serde_json::Value =
            serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingReveal","name":"x.md"}"#).unwrap()).unwrap();
        assert_eq!(v["error"], "无进行中的会议");

        std::fs::remove_dir_all(&dir).ok();
    }
}

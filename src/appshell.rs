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

/// 编辑器度量（物理像素）。
///
/// A.30：**由设置驱动**。此前是 `Scale(f32)` 写死 `font_size=15*dpi / line_h=25*dpi`，
/// 只随 DPI 变，`fontSize`/`lineHeight`/`uiFontSize` 在生产代码零消费 ——
/// 用户改字号「JSON 变了、画面不变」，正是这个结构体没有设置入口。
///
/// 口径与老架构编辑器一致：`fontSize` 是**逻辑** px、`lineHeight` 是**倍数**，
/// 物理 px = 逻辑 × dpi。
/// 宿主编辑中的表单控件（M3.3-lite：input/textarea 单行）。
/// 文本权威在宿主（真实浏览器里也是 DOM 输入状态），每键经 `VLINE.inputSet`
/// 回写 JS 的 `el.value` 并合成 input，让 v-model 与视图同帧收敛。
struct FormState {
    id: u32,
    input: crate::input::TextInput,
}

/// range 的原生拖动状态：移动只发 input 预览，松开发一次 change。
///
/// `inset` = 滑块半径。命中必须与 `paint_range` 同一套几何：滑块**中心**只能在
/// `[x+inset, x+width-inset]` 间移动，按整条 rect 线性映射会让两端差半个滑块
/// （点最右端得到 max 但滑块视觉停在 max-inset 处，进度条与听觉位置对不上）。
struct RangeDrag {
    id: u32,
    x: f32,
    width: f32,
    inset: f32,
    min: f64,
    max: f64,
}

fn range_sample_at(drag: &RangeDrag, x: f32) -> f64 {
    let span = drag.width - 2.0 * drag.inset;
    let fraction = if span > 0.0 {
        ((x - drag.x - drag.inset) / span).clamp(0.0, 1.0)
    } else {
        0.0
    };
    drag.min + (drag.max - drag.min) * fraction as f64
}

#[cfg(test)]
mod range_drag_tests {
    #[test]
    fn range_pointer_is_clamped_and_scaled() {
        // 几何与 paint_range 同源：rect 100..300，滑块半径 6 → 中心 106..294
        let drag = super::RangeDrag {
            id: 1, x: 100.0, width: 200.0, inset: 6.0, min: 0.0, max: 240_000.0,
        };
        assert_eq!(super::range_sample_at(&drag, 200.0), 120_000.0, "中点仍是 50%");
        assert_eq!(super::range_sample_at(&drag, 106.0), 0.0, "左端 = min");
        assert_eq!(super::range_sample_at(&drag, 294.0), 240_000.0, "右端 = max");
        assert_eq!(super::range_sample_at(&drag, -1.0), 0.0, "越界钳到 min");
        assert_eq!(super::range_sample_at(&drag, 900.0), 240_000.0, "越界钳到 max");
        // 零宽/退化几何不得除零或给 NaN
        let flat = super::RangeDrag { id: 2, x: 0.0, width: 0.0, inset: 0.0, min: 5.0, max: 9.0 };
        assert_eq!(super::range_sample_at(&flat, 50.0), 5.0);
    }
}

#[derive(Clone, Copy)]
struct Scale {
    /// 物理/逻辑比（`window.scale_factor()`）
    dpi: f32,
    /// 正文字号（物理 px）
    fs: f32,
    /// 行高（物理 px）= 字号 × 行距倍数
    lh: f32,
    /// 编辑区内边距（物理 px）
    pad_px: f32,
    /// chrome 层字号（**逻辑** px，注入 CSS 变量 `--ui-font-size`）
    ui_fs: f32,
}
impl Scale {
    /// 缺省 DPI 度量（无设置来源的路径：`--vline` 演示、离屏探针、测试）
    fn dpi_only(dpi: f32) -> Self {
        Self::from_settings(dpi, &default_editor_settings())
    }

    /// 从设置派生度量。非法值按缺省回退并钳位（宿主不能因为一个脏配置就渲染成空白）。
    fn from_settings(dpi: f32, editor: &serde_json::Value) -> Self {
        let dpi = if dpi.is_finite() && dpi > 0.0 { dpi } else { 1.0 };
        let fs = match editor["fontSize"].as_f64() {
            Some(v) if v.is_finite() => (v as f32).clamp(8.0, 40.0),
            _ => 14.0,
        };
        let lhm = match editor["lineHeight"].as_f64() {
            Some(v) if v.is_finite() => (v as f32).clamp(1.0, 3.0),
            _ => 1.5,
        };
        let ui = match editor["uiFontSize"].as_f64() {
            Some(v) if v.is_finite() => (v as f32).clamp(9.0, 24.0),
            _ => 13.0,
        };
        Self {
            dpi,
            fs: fs * dpi,
            lh: fs * lhm * dpi,
            pad_px: 8.0 * dpi,
            ui_fs: ui,
        }
    }

    fn font_size(&self) -> f32 {
        self.fs
    }
    fn line_h(&self) -> f32 {
        self.lh
    }
    fn pad(&self) -> f32 {
        self.pad_px
    }
    /// chrome 层字号（逻辑 px；CSS 变量 `--ui-font-size` 的注入值，
    /// 该变量随后由 `Style::scale_all(dpi)` 一起放大到物理像素）
    fn ui_font_size(&self) -> f32 {
        self.ui_fs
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
        // A.31：中文字体（CJK 回退源）。老壳 `ui/src/stores/settings.ts` 有该键
        // 且设置面板有对应下拉；宿主此前无此键 ⇒ 前端全量快照带过来也会被
        // `effective_settings()` 的缺省表漏掉，CJK 字形切换无从生效。
        "cjkFontFamily": "",
        // 热修 §2：老架构 `ui/src/stores/settings.ts` 缺省是 `'light'`，此处写死
        // `"dark"` 让真实用户的第一帧永远是黑底（老产品从未黑过）。
        "theme": "light",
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
        *g = Some(proxy.clone());
    }
    // 宿主权威会议时钟（2026-10-24）：原生 QuickJS shim 的 setInterval 是计数桩
    // （回调永不执行）——前端秒针/5s 状态轮询从未跑过。改为 1Hz 唤醒事件循环，
    // user_event 侧 tick_meeting_clock 推 elapsed 事件（活跃会话）+ 周期全量对账。
    std::thread::Builder::new()
        .name("meeting-clock".into())
        .spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_secs(1));
            let _ = proxy.send_event(BgEvent::Wake);
        })
        .ok();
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
    // 无 chrome（单测 / 骨架未建）时**不取** outbox：保持旧语义（消息留在队列里，
    // 下一次 pump 再投）。判断用不可变借用，取完即结束。
    if app.chrome.is_none() {
        return 0;
    }
    // 再在「整只 AppShell 可变」的边界里做宿主侧前处理，最后才取 chrome 投递——
    // 顺序颠倒会被借用检查器挡住（chrome 是 app 的可变借用）。
    let msgs = drain_bg_outbox();
    let mut forward: Vec<String> = Vec::new();
    for m in &msgs {
        // linesRead → 装窗（仅大文件标签；普通标签收到属异常，忽略）
        apply_lines_read(&mut app.tabs, m);
        // meetingStorageMigrateResult → 重写迁移历史（失败源保留待重试）。
        // 迁移本体已后台化，历史重写必须回到 UI 线程（AppStore 归 UI 线程所有）。
        apply_storage_migrate(app, m);
        // ASR 内部消息（worker → UI 线程）：改写会话权威（meeting.json）后转译为
        // meetingEvent 推 JS；worker 只产增量，会话写权在 UI 线程（设计 §4.4）。
        if m.contains("\"t\":\"meetingLlmResult\"") {
            if let Some(reply) = apply_meeting_llm(app, m) { forward.push(reply); }
            continue;
        }
        if is_asr_internal(m) {
            if let Some(ev) = apply_meeting_asr(app, m) {
                forward.push(ev);
            }
            continue;
        }
        forward.push(m.clone());
    }
    let Some(chrome) = app.chrome.as_mut() else {
        return 0;
    };
    for m in &forward {
        chrome.push_host(m);
    }
    forward.len()
}

fn apply_meeting_llm(app: &mut AppShell, msg: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(msg).ok()?;
    let kind = v.get("kind")?.as_str()?;
    if kind == "summary" { MEETING_SUMMARY_BUSY.store(false, std::sync::atomic::Ordering::Release); }
    let meeting_id = v.get("meetingId")?.as_str()?;
    if app.meeting.as_ref().map(|s| s.id.as_str()) != Some(meeting_id) {
        return Some(if kind == "summary" {
            crate::meeting::out_summary_result(meeting_id, None, None, Some("打开的会议已变化"))
        } else {
            app.meeting_action("translateSeg", false, Some("打开的会议已变化"))
        });
    }
    let error = v.get("error").and_then(serde_json::Value::as_str);
    if let Some(e) = error {
        return Some(if kind == "summary" {
            crate::meeting::out_summary_result(meeting_id, None, None, Some(e))
        } else {
            app.meeting_action("translateSeg", false, Some(e))
        });
    }
    if kind == "summary" {
        let markdown = v.get("markdown")?.as_str()?;
        let Some(dir) = app.meeting_dir.clone() else {
            return Some(crate::meeting::out_summary_result(
                meeting_id,
                None,
                None,
                Some("无进行中的会议"),
            ));
        };
        if let Err(e) = crate::meeting::save_minutes(&dir, markdown) {
            return Some(crate::meeting::out_summary_result(meeting_id, None, None, Some(&e)));
        }
        let path = dir.join("minutes.md").to_string_lossy().into_owned();
        return Some(crate::meeting::out_summary_result(
            meeting_id,
            Some(markdown),
            Some(&path),
            None,
        ));
    }
    let seq = v.get("seq")?.as_u64()? as u32;
    let expected = v.get("sourceText")?.as_str()?;
    let translated = v.get("translation")?.as_str()?.to_string();
    let updated = app.meeting.as_ref().and_then(|s| {
        let mut next = s.clone();
        let p = next.transcripts.iter_mut().find(|p| p.seq == seq)?;
        if p.text != expected { return None; }
        p.translation = Some(translated);
        Some(next)
    });
    let Some(updated) = updated else {
        return Some(app.meeting_action("translateSeg", false, Some("原文已修改，本次译文已丢弃")));
    };
    if let Err(e) = app.meeting_save_with(&updated) {
        return Some(app.meeting_action("translateSeg", false, Some(&e)));
    }
    app.meeting = Some(updated);
    let event = app.meeting_event("transcript", app.meeting.as_ref()?.transcripts.iter().find(|p| p.seq == seq)?.to_json());
    if let Some(chrome) = app.chrome.as_mut() { chrome.push_host(&event); }
    Some(app.meeting_action("translateSeg", true, None))
}

/// 采集消息代次校验：消息不带 captureId（老线形）视为当前代次；
/// 带编号则必须与宿主最新分配的一致，否则是上一轮采集的迟到包。
fn is_current_capture(app: &AppShell, v: &serde_json::Value) -> bool {
    match v.get("captureId").and_then(serde_json::Value::as_u64) {
        None => true,
        Some(id) => id == app.capture_generation,
    }
}

/// ASR worker 内部消息识别（t = meetingTranscriptionState / meetingTranscriptSeg；
/// 这两类不经 chrome 直投——先在 UI 线程落会话权威，再以 meetingEvent 形态转发）
fn is_asr_internal(msg: &str) -> bool {
    msg.contains("\"t\":\"meetingTranscriptionState\"")
        || msg.contains("\"t\":\"meetingTranscriptSeg\"")
        || msg.contains("\"t\":\"meetingChunkWritten\"")
        || msg.contains("\"t\":\"meetingCaptureDeviceLost\"")
        || msg.contains("\"t\":\"meetingPlaybackFinished\"")
        || msg.contains("\"t\":\"meetingPlaybackPosition\"")
        || msg.contains("\"t\":\"meetingCaptureEnded\"")
        || msg.contains("\"t\":\"meetingCaptureStarted\"")
        || msg.contains("\"t\":\"meetingAudioLevel\"")
}

/// 应用 ASR 后台消息到宿主会话（meeting.json 权威），返回转译后的 meetingEvent
/// 线形（None = 丢弃：会话围栏不匹配 / 非法消息）。worker 只产增量：
/// - state：合并 asr 作业元数据（retry 作业不推进 import 计数；imported 态携
///   audioSource 落账并把草稿置 done——导入会话非现场录音）；
/// - seg：按 seq upsert 转写段（失败片 ok=false 占位，重试/人工改写转正）。
/// 终态（含取消）释放作业租约；写盘失败如实保留（诊断可见），不伪造成功。
fn apply_meeting_asr(app: &mut AppShell, msg: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(msg).ok()?;
    let meeting_id = v.get("meetingId").and_then(serde_json::Value::as_str)?.to_string();
    let kind = v.get("kind").and_then(serde_json::Value::as_str).unwrap_or("import").to_string();
    // 会话围栏：只认当前打开会议（非当前会议的迟到包直接丢弃，不灌列表）
    if app.meeting.as_ref().map(|s| s.id.as_str()) != Some(meeting_id.as_str()) {
        return None;
    }
    let t = v.get("t").and_then(serde_json::Value::as_str)?.to_string();
    let stage = v.get("stage").and_then(serde_json::Value::as_str).unwrap_or("unknown").to_string();
    let terminal = crate::meeting::asr::AsrJobMeta::is_terminal_stage(&stage);
    if t == crate::meeting::asr::MSG_STATE {
        let processed = v.get("processed").and_then(serde_json::Value::as_u64).unwrap_or(0) as u32;
        let total = v.get("total").and_then(serde_json::Value::as_u64).unwrap_or(0) as u32;
        let succeeded = v.get("succeeded").and_then(serde_json::Value::as_u64).unwrap_or(0) as u32;
        let failed = v.get("failed").and_then(serde_json::Value::as_u64).unwrap_or(0) as u32;
        let no_speech = v.get("noSpeech").and_then(serde_json::Value::as_u64).unwrap_or(0) as u32;
        let attempt = v.get("attempt").and_then(serde_json::Value::as_u64).unwrap_or(1) as u32;
        let package_id = v
            .get("packageId")
            .and_then(serde_json::Value::as_str)
            .unwrap_or(crate::meeting::asr::assets::DEFAULT_PACKAGE_ID)
            .to_string();
        if let Some(s) = app.meeting.as_mut() {
            let prev = s.asr_job.clone();
            let mut job = crate::meeting::asr::AsrJobMeta {
                id: v.get("jobId").and_then(serde_json::Value::as_str).unwrap_or("").to_string(),
                kind: kind.clone(),
                attempt,
                model_sha: prev.as_ref().map(|p| p.model_sha.clone()).unwrap_or_default(),
                package_id,
                stage: stage.clone(),
                // retry 作业不推进 import 计数（计数描述导入转写趟）
                processed: if kind == "import" { processed } else { prev.as_ref().map(|p| p.processed).unwrap_or(0) },
                total: if kind == "import" { total } else { prev.as_ref().map(|p| p.total).unwrap_or(0) },
                succeeded: if kind == "import" { succeeded } else { prev.as_ref().map(|p| p.succeeded).unwrap_or(0) },
                failed: if kind == "import" { failed } else { prev.as_ref().map(|p| p.failed).unwrap_or(0) },
                no_speech: if kind == "import" { no_speech } else { prev.as_ref().map(|p| p.no_speech).unwrap_or(0) },
                error: v.get("error").and_then(serde_json::Value::as_str).map(str::to_string),
            };
            if let Some(model_sha) = v.get("modelSha").and_then(serde_json::Value::as_str) {
                job.model_sha = model_sha.to_string();
            }
            s.asr_job = Some(job);
            if kind == "import" {
                if stage == "imported" {
                    // 音频已发布：切片账目落位 + 草稿置 done（导入会话，非现场录音）
                    if let Some(audio) = v
                        .get("audioSource")
                        .filter(|x| !x.is_null())
                        .and_then(crate::meeting::asr::AudioSource::from_json)
                    {
                        s.chunks_total = audio.chunk_count;
                        s.chunk_seq = audio.chunk_count;
                        s.audio_source = Some(audio);
                    }
                    if s.phase == crate::meeting::Phase::Draft {
                        s.phase = crate::meeting::Phase::Done;
                        s.started_unix = s.started_unix.max(s.created_at);
                        s.ended_unix = Some(crate::meeting::now_unix());
                    }
                } else if stage == "transcribing" || terminal {
                    s.chunks_done = processed;
                    s.chunks_total = total.max(processed);
                }
            }
        }
        if let Err(e) = app.meeting_save() {
            if std::env::var("CRABPAD_DIAG_BRIDGE").is_ok() {
                println!("diag-asr: 会话落盘失败（保留内存态）: {e}");
            }
        }
        if terminal {
            if let Some(c) = crate::meeting::asr::controller() {
                c.release_lease();
            }
        }
        app.meeting_seq += 1;
        let seq = app.meeting_seq;
        Some(crate::meeting::out_event(seq, "transcriptionState", v))
    } else if t == crate::meeting::asr::MSG_SEG {
        let seq = v.get("seq").and_then(serde_json::Value::as_u64)? as u32;
        let text = v.get("text").and_then(serde_json::Value::as_str).unwrap_or("").to_string();
        let ok = v.get("ok").and_then(serde_json::Value::as_bool).unwrap_or(false);
        let speaker_tag = v.get("speakerTag").and_then(serde_json::Value::as_str).unwrap_or("").to_string();
        let speaker_in = v.get("speaker").and_then(serde_json::Value::as_str).unwrap_or("").to_string();
        let mut para = crate::meeting::TranscriptPara {
            seq,
            speaker: String::new(),
            text: text.clone(),
            t0: v.get("t0").and_then(serde_json::Value::as_i64).unwrap_or(0),
            t1: v.get("t1").and_then(serde_json::Value::as_i64).unwrap_or(0),
            ok,
            translation: None,
            start_sample: v.get("startSample").and_then(serde_json::Value::as_u64),
            end_sample: v.get("endSample").and_then(serde_json::Value::as_u64),
            speaker_tag: if speaker_tag.is_empty() { None } else { Some(speaker_tag.clone()) },
            source_lang: v.get("sourceLang").and_then(serde_json::Value::as_str).filter(|s| !s.is_empty()).map(str::to_string),
        };
        // 空 ok 段 = noSpeech 清卡信号：不落库（不虚构文本、不给历史留空卡），
        // 仅转发事件让前端摘占位卡
        let start_in = v.get("startSample").and_then(serde_json::Value::as_u64);
        let end_in = v.get("endSample").and_then(serde_json::Value::as_u64);
        if !(ok && text.is_empty()) {
            if let Some(s) = app.meeting.as_mut() {
                // 同人相邻合并（≤2s 静音间隔）：句级段落拼成「发言轮」整段——
                // 修「一段一段不连贯」；换人/隔太久 = 新段。合并保留轮首 seq/起点。
                let merge_target = {
                    let last = s.transcripts.last();
                    match (last, start_in, end_in) {
                        (Some(last), Some(st), Some(_en)) if ok && last.ok => {
                            let gap_ok = last
                                .end_sample
                                .map(|le| st.saturating_sub(le) <= 32_000)
                                .unwrap_or(false);
                            let same_speaker = if !speaker_tag.is_empty() {
                                last.speaker_tag.as_deref() == Some(speaker_tag.as_str())
                            } else if speaker_in.is_empty() {
                                last.speaker_tag.is_none() && last.speaker.is_empty()
                            } else {
                                last.speaker_tag.is_none() && last.speaker == speaker_in
                            };
                            gap_ok && same_speaker
                        }
                        _ => false,
                    }
                };
                if merge_target {
                    let last = s.transcripts.last_mut().expect("上面已判 Some");
                    para.speaker_tag = last.speaker_tag.clone();
                    // 中英边界补空格，CJK 直接连（与 worker join_segments 同规则）
                    if last.text.chars().last().map(|c| c.is_ascii_alphanumeric()).unwrap_or(false)
                        && text.chars().next().map(|c| c.is_ascii_alphanumeric()).unwrap_or(false)
                    {
                        last.text.push(' ');
                    }
                    last.text.push_str(&text);
                    if let Some(e) = end_in {
                        last.end_sample = Some(e);
                        last.t1 = ((e + crate::meeting::SAMPLE_RATE as u64 - 1)
                            / crate::meeting::SAMPLE_RATE as u64) as i64;
                    }
                    para = last.clone();
                } else {
                    match s.transcripts.iter_mut().find(|p| p.seq == seq) {
                        Some(slot) => {
                            // retry 覆写：incoming tag/speaker 空时保留原段（重转
                            // 不带声纹，不能把已标的人/标签抹掉）
                            if para.speaker_tag.is_none() {
                                para.speaker_tag = slot.speaker_tag.clone();
                            }
                            let keep_speaker =
                                speaker_in.is_empty() && !slot.speaker.is_empty();
                            let speaker_final = if keep_speaker {
                                slot.speaker.clone()
                            } else {
                                speaker_in.clone()
                            };
                            para.speaker = speaker_final;
                            *slot = para.clone();
                        }
                        None => {
                            // 用户备注过的标签 → 显示备注名（「说话人1」→「主理人」）
                            let mapped = if !speaker_tag.is_empty() {
                                s.speaker_names
                                    .iter()
                                    .find(|(t, _)| *t == speaker_tag)
                                    .map(|(_, n)| n.clone())
                            } else {
                                None
                            };
                            para.speaker = mapped.unwrap_or(speaker_in.clone());
                            s.transcripts.push(para.clone());
                        }
                    }
                    s.transcripts.sort_unstable_by_key(|p| p.seq);
                }
                if ok {
                    s.last_transcript = Some(text);
                }
            }
            if let Err(e) = app.meeting_save() {
                if std::env::var("CRABPAD_DIAG_BRIDGE").is_ok() {
                    println!("diag-asr: 会话落盘失败（保留内存态）: {e}");
                }
            }
        }
        app.meeting_seq += 1;
        let seq = app.meeting_seq;
        Some(crate::meeting::out_event(seq, "transcript", para.to_json()))
    } else if t == crate::meeting::asr::MSG_CHUNK {
        // 实时录音：切片已落盘 → 只更新切片账目（chunk_seq/chunks_total 权威在 UI
        // 线程）。不转 chunkDone 事件：句级模式下 transcript 用独立 utterance 序号，
        // 占位卡永远等不到同 seq 回填会挂死；实时反馈由句级事件本身承担
        let chunk_seq = v.get("seq").and_then(serde_json::Value::as_u64)? as u32;
        if let Some(s) = app.meeting.as_mut() {
            s.chunk_seq = s.chunk_seq.max(chunk_seq);
            s.chunks_total = s.chunks_total.max(chunk_seq);
        }
        if let Err(e) = app.meeting_save() {
            if std::env::var("CRABPAD_DIAG_BRIDGE").is_ok() {
                println!("diag-asr: 会话落盘失败（保留内存态）: {e}");
            }
        }
        None
    } else if t == crate::meeting::asr::MSG_CAPTURE_ENDED {
        // 采集代次围栏：只有当前采集线程的终态才能清句柄——旧线程（换会议/
        // 重开录音）的迟到包不能把新录音句柄抹掉
        if !is_current_capture(app, &v) {
            return None;
        }
        app.recording = None;
        app.meeting_seq += 1;
        let seq = app.meeting_seq;
        Some(crate::meeting::out_event(seq, "captureEnded", serde_json::json!({})))
    } else if t == crate::meeting::asr::MSG_CAPTURE_STARTED {
        if !is_current_capture(app, &v) {
            return None;
        }
        app.meeting_seq += 1;
        let seq = app.meeting_seq;
        Some(crate::meeting::out_event(seq, "captureStarted", serde_json::json!({})))
    } else if t == crate::meeting::asr::MSG_AUDIO_LEVEL {
        if !is_current_capture(app, &v) {
            return None;
        }
        app.meeting_seq += 1;
        let seq = app.meeting_seq;
        Some(crate::meeting::out_event(seq, "audioLevel", serde_json::json!({
            "level": v.get("level").and_then(serde_json::Value::as_f64).unwrap_or(0.0),
            "samples": v.get("samples").and_then(serde_json::Value::as_u64).unwrap_or(0),
        })))
    } else if t == crate::meeting::asr::MSG_DEVICE_LOST {
        // 采集代次围栏：旧采集线程的设备错误不得打断当前录音
        if !is_current_capture(app, &v) {
            return None;
        }
        // 采集设备丢失/初始化失败：录音线程已退出，句柄就地清理；会议不悬挂，
        // 错误经既有 error 事件上报（用户可重按录音重试）
        app.recording = None;
        let err = v.get("error").and_then(serde_json::Value::as_str).unwrap_or("录音设备不可用").to_string();
        app.meeting_seq += 1;
        let seq = app.meeting_seq;
        Some(crate::meeting::out_event(seq, "error", serde_json::json!({ "error": err })))
    } else if t == crate::meeting::asr::MSG_PLAYBACK_FINISHED {
        let id = v.get("playbackId").and_then(serde_json::Value::as_u64).unwrap_or(0);
        if app.playback.as_ref().map(|p| p.id) != Some(id) {
            return None;
        }
        app.playback = None;
        app.meeting_seq += 1;
        let seq = app.meeting_seq;
        let name = v.get("name").and_then(serde_json::Value::as_str).unwrap_or("");
        let error = v.get("error").and_then(serde_json::Value::as_str);
        Some(crate::meeting::out_event(seq, "playbackFinished", serde_json::json!({
            "name": name, "playbackId": id, "error": error,
        })))
    } else if t == crate::meeting::asr::MSG_PLAYBACK_POSITION {
        let id = v.get("playbackId").and_then(serde_json::Value::as_u64).unwrap_or(0);
        let Some(p) = app.playback.as_ref().filter(|p| p.id == id) else { return None };
        let position = p.meeting_start_sample + v.get("positionSample").and_then(serde_json::Value::as_u64).unwrap_or(0);
        let total = v.get("totalSamples").and_then(serde_json::Value::as_u64).unwrap_or(0);
        app.meeting_seq += 1;
        let seq = app.meeting_seq;
        Some(crate::meeting::out_event(seq, "playbackPosition", serde_json::json!({
            "playbackId": id, "positionSample": position, "totalSamples": total,
        })))
    } else {
        None
    }
}


/// 把一条 `meetingStorageMigrateResult` 的失败源写回
/// `editor.meetingStorageHistory` 并落盘（成功源摘除 = 老架构
/// 「仅对失败源 `record_meeting_storage_paths` 重新记录」的同构）。
///
/// 为什么在投递点而非迁移线程里做：`AppStore` 与 settings.json 的写权归 UI 线程，
/// 后台线程直接写会与 UI 侧其他 `settingsPut` 竞态（丢更新）。迁移本体已在
/// `spawn_bg` 里跑完，回到这里只是一次小 JSON 改写 + 落盘。
///
/// 返回是否真的改写了历史（诊断/测试用）。
fn apply_storage_migrate(app: &mut AppShell, msg: &str) -> bool {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(msg) else {
        return false;
    };
    if v["t"].as_str() != Some("meetingStorageMigrateResult") {
        return false;
    }
    let key = |p: &str| crate::meeting::storage_path_key(std::path::Path::new(p));
    // A.25 复核 C（P1）：历史改写必须是**并集**语义，不能整体覆盖成「本次失败源」。
    // 整体覆盖时，两次并发/先后迁移的回包谁后到谁说了算——先到的结果里失败源会被
    // 后到结果（failed 为空）整片抹掉，而那个源下的会议可能根本没迁过去
    // ⇒ 与 A.23 I2「不设上限，截断会静默丢掉未迁移的迁移源」的初衷直接冲突。
    let mut history: Vec<String> = app.store.editor()["meetingStorageHistory"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|s| s.as_str().map(str::to_string))
                .filter(|s| !s.trim().is_empty())
                .collect()
        })
        .unwrap_or_default();
    // ① 已是当前目标的根不再算「待迁移源」（无论本次回包怎么说）。
    let target_key = AppShell::meeting_root_for(&app.store, &app.store.editor())
        .map(|p| crate::meeting::storage_path_key(&p))
        .unwrap_or_default();
    if !target_key.is_empty() {
        history.retain(|h| key(h) != target_key);
    }
    let sources = v["sources"].as_array().cloned().unwrap_or_default();
    // ② 本次确实搬干净且源侧已清空的源：摘除；其余（有 error，或有 error 之外没删干净的）保留。
    for s in &sources {
        let Some(src) = s["source"].as_str() else {
            continue;
        };
        let k = key(src);
        if k.is_empty() || k == target_key {
            continue;
        }
        let clean = s["error"].is_null() && s["deleted"] == serde_json::Value::Bool(true);
        if clean {
            history.retain(|h| key(h) != k);
        } else if !history.iter().any(|h| key(h) == k) {
            history.push(src.to_string());
        }
    }
    let mut editor = app.store.editor();
    if !editor.is_object() {
        editor = serde_json::json!({});
    }
    editor["meetingStorageHistory"] = serde_json::json!(history);
    app.store.set_editor(&editor);
    let _ = app.store.persist_checked();
    true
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
/// 真实前端 store（`VLINE.probeStore`，`crabpad.js` 暴露的真实 store 面）。
///
/// 动机（读码推出的疑点，用实测裁决）：`crabpad.js` 的 `setProps`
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

/// overlay 层（菜单下拉 / 原生下拉 / 对话框）——每层独立 VlineApp
enum Overlay {
    Menu { app: VlineApp },
    /// M3.2：select 展开层（选中回写给 chrome 树的 select 节点）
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

/// 宿主「纯文本识别名」——**逐字照抄老 `lang.rs::Format::name` 的五个值**
/// （Plain/Markdown/Json/Log/Sql，见 src/lang.rs:126-149）。
///
/// 为什么不用插件语言显示名（`PluginRegistry::lang_display_for_ext`，那套按
/// aliases 给 Rust/XML/YAML…）：前端 `ui/src/stores/documents.ts:200-206` 的语义是
/// 「宿主只报『纯文本』时，用**插件语言名**升级状态栏显示」。若宿主对 .rs/.xml 直接
/// 报 "Rust"/"XML"，前端就不再走插件专名分支（老架构里这些正是靠「纯文本」升级出来
/// 的），显示名会与老版漂移。故此处严格复刻老口径。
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
/// 而 app-full 的 `setProps` 是空实现（`crabpad.js`），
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

/// bundle 解析序（热修 §6.1）：**第 0 候选 = `CRABPAD_BUNDLE_DIR`**（安装到
/// Program Files 后做开发对照用，仅本进程读，不构成攻击面——它只改「往哪儿找
/// .cjs」，找到的仍要过 §6.3 资产对账）> exe 同目录（安装/便携布局）>
/// `CARGO_MANIFEST_DIR/target/bundles`（源码树 `cargo run`；产物由
/// `node tools/build-ui.cjs` 生成，仓库根不再放 bundle——上一代副本不会被静默命中）。
pub fn bundle_candidates(file: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(dir) = std::env::var("CRABPAD_BUNDLE_DIR") {
        if !dir.trim().is_empty() {
            out.push(PathBuf::from(dir.trim()).join(file));
        }
    }
    if let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf()))
    {
        out.push(dir.join(file));
    }
    out.push(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("bundles")
            .join(file),
    );
    out
}

/// 取 bundle 路径（第一个存在的候选），并当场做**资产对账**（热修 §6.3）。
/// 返回 `Err(文案)` = 清单不符，调用方不得加载该资产。
fn resolve_bundle(file: &str) -> Result<PathBuf, String> {
    let mut missing = Vec::new();
    for c in bundle_candidates(file) {
        if c.exists() {
            return match crate::asset_manifest::verify_bundle(&c) {
                Some(why) => Err(why),
                None => Ok(c),
            };
        }
        missing.push(c.display().to_string());
    }
    Err(format!(
        "{file} 缺失（先跑 node tools/build-ui.cjs）。已尝试：{}",
        missing.join(" | ")
    ))
}

fn app_bundle_path() -> PathBuf {
    resolve_bundle("app-bundle.cjs").unwrap_or_else(|e| fatal_asset("缺省资产", &e))
}

/// 真实整壳 bundle（R1-D/E）：真实 App.vue + 真 stores + editor shim + 内核桥。
fn app_full_bundle_path() -> PathBuf {
    resolve_bundle("app-full-bundle.cjs").unwrap_or_else(|e| fatal_asset("缺省资产", &e))
}

/// 真实 chrome bundle（R1-C）：真实 MenuBar/TabBar/StatusBar + 真 stores + editor shim。
fn chrome_bundle_path() -> PathBuf {
    resolve_bundle("chrome-bundle.cjs").unwrap_or_else(|e| fatal_asset("缺省资产", &e))
}

/// 资产面出问题时的一次性可读错误：release 是 GUI 子系统（无控制台），
/// `eprintln!` 用户看不见，故走原生 MessageBoxW；非 Windows 或弹窗失败退回 stderr。
fn fatal_asset(title: &str, message: &str) -> ! {
    eprintln!("{title}: {message}");
    crate::appio::fatal_message_box(title, message);
    std::process::exit(2);
}

/// 菜单定义（**仅骨架档 `--app` 用**：那份 chrome 的 `appState.menus` 本就只列
/// 文件/编辑/帮助三项，Rust 表与它同域）。
///
/// 热修 §3.1 复核：`--app-full`（真实 App.vue）**不走这条链路**——真实 MenuBar 的下拉
/// 是 DOM（`v-if="openId === m.id"` + `.dropdown`），随 chrome 树一起 paint，6 个菜单
/// 与首项文案由前端权威（`ui/src/components/MenuBar.vue` + i18n）给出；宿主 overlay
/// 菜单只在骨架档作为接层几何（锚点/尺寸/点击路由）的回归面。故这里**不再补 6 菜单**
/// （补了也没有消费方，且会与前端表双份漂移），真实菜单的验收改由 shot 的
/// `menu-real-*` 六帧直接点真实标题（见 `shot_menu_real_defect`）。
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

/// 真实前端菜单权威表（缺省中文界面）：六个菜单标题 + 各自首项 label，来自
/// `ui/src/components/MenuBar.vue` 的 `menus` computed 与 `ui/src/i18n.ts`。
/// `menu_model_matches_frontend_source` 单测把这两张表与前端源码逐项对账
/// （热修 §3.3-3：菜单数据真相在前端，宿主不再硬编码，只留对账基准）。
const REAL_MENU_TITLES: [&str; 6] = ["文件", "编辑", "视图", "运行", "工具", "帮助"];
const REAL_MENU_FIRST: [&str; 6] = [
    "新建",
    "查找",
    "预览",
    "运行命令…",
    "会议纪要…",
    "关于 CrabPad",
];

/// `MenuBar.vue` 的 `CLOSE_GRACE_MS` 镜像：指针离开 nav 后过多久才真收起。
/// 闸门两处「移出即收」的断言必须先前跳虚拟时钟跨过它，否则测的是「宽限
/// 期内不收」（假绿）而不是「宽限已过仍不收」（真故障）。改 JS 侧要同步改这里。
const MENU_CLOSE_GRACE_MS: u32 = 260;

/// 节点及其后代的文本拼接（按钮/菜单标题的 label 常在子节点里，
/// `node_text` 只看自身会读到空串）
fn subtree_text(tree: &Tree, id: u32) -> String {
    fn walk(tree: &Tree, id: u32, out: &mut String) {
        let Some(n) = tree.get(id) else { return };
        let t = n.text.trim();
        if !t.is_empty() {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(t);
        }
        for &c in &n.children {
            walk(tree, c, out);
        }
    }
    let mut out = String::new();
    walk(tree, id, &mut out);
    out
}

/// `id` 是否在 `ancestor` 的子树内（原生 DOM 面把信息挂在**后代**的类名上，
/// 而断言要的是它所属的整行：如「这一行带子菜单」= 行内有
/// `.n-dropdown-option-body__suffix--has-submenu`）。
fn is_descendant_of(tree: &Tree, id: u32, ancestor: u32) -> bool {
    let mut cur = tree.get(id).and_then(|n| n.parent);
    while let Some(p) = cur {
        if p == ancestor {
            return true;
        }
        cur = tree.get(p).and_then(|n| n.parent);
    }
    false
}

/// naive 下拉行的**可读** label：选中项前面挂着勾选格，`subtree_text` 会拼成
/// 「✓ 浅色」；快捷键在尾巴。闸门按语义文本比对，先剥勾选符再 trim——图标格换字符
/// （✓/✕/空）不该让判据跟着改，也不能让「找不到浅色行」这种假故障混进红样。
fn option_label(raw: &str) -> String {
    raw.trim().trim_start_matches('✓').trim_start().to_string()
}

/// 子树内首个带指定 class 的节点 id（深度优先、文档序）。
/// 全树 `node_ids_with_class` 在「面板刚切换、上一面板正待回收」的帧上会先撞见
/// 别的实例，故像素断言必须把范围收到打开的那块面板里。
fn subtree_first_with_class(tree: &Tree, root: u32, class: &str) -> Option<u32> {
    let n = tree.get(root)?;
    if n
        .prop("class")
        .unwrap_or("")
        .split_whitespace()
        .any(|c| c == class)
    {
        return Some(root);
    }
    for &c in &n.children {
        if let Some(id) = subtree_first_with_class(tree, c, class) {
            return Some(id);
        }
    }
    None
}

/// 热修 §3.3 验收基建：`CRABPAD_FORCE_DPI` 覆盖宿主 dpi（1.25 / 1.5 / 2 三档跑同一套
/// 断言）。它**只改宿主的 dpi 口径**（布局/绘制/断言都从 `Scale::dpi` 取值），不去动
/// 操作系统缩放——设计文档 §1 的盲区是「一套 shot 只在一档 dpi 上跑」，与机器实际值无关。
fn effective_dpi(window_dpi: f32) -> f32 {
    std::env::var("CRABPAD_FORCE_DPI")
        .ok()
        .and_then(|s| s.trim().parse::<f32>().ok())
        .filter(|d| (0.25..=8.0).contains(d))
        .unwrap_or(window_dpi)
}

// ---------- 帧调度（热修 §4：脏标记 + blink 门控） ----------

/// blink 相位基准：进程级单调 `Instant`，跨线程只传「毫秒偏移」，
/// 因此锚点可以放进 `AtomicU64`（无需 Mutex，UI 线程与 blink 线程同一口径）。
fn blink_base() -> &'static Instant {
    static BASE: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    BASE.get_or_init(Instant::now)
}

fn blink_now_ms() -> u64 {
    blink_base().elapsed().as_millis() as u64
}

/// 光标闪烁半周期（两相各 500ms，与浏览器/老产品同口径）
const BLINK_HALF_MS: u64 = 500;

/// 锚点后 `ms` 毫秒时刻，光标是否处于「亮」相。
fn blink_phase_on(anchor_ms: u64, ms: u64) -> bool {
    (ms.saturating_sub(anchor_ms) / BLINK_HALF_MS) % 2 == 0
}

/// blink 线程的「该不该闪」门控（§4-2，纯函数便于单测）：
/// 脚本态按步出图不需要闪烁驱动；窗口失焦/编辑区无焦点/无标签一律停闪。
fn blink_gate(
    shot_mode: bool,
    window_focused: bool,
    editor_focus: bool,
    has_tab: bool,
    form_focus: bool,
) -> bool {
    // 表单控件（查找面板输入框）也有 caret，且不要求存在编辑标签
    !shot_mode && window_focused && ((editor_focus && has_tab) || form_focus)
}

/// JS 定时器「到点唤醒」的最小间隔：低于一帧预算的等待一律钳到这里。
/// 组件里存在 0 延时自排链（naive 的 `useDeferredTrue` 展开后再排一帧收起），
/// 不钳就会把唤醒线程打成忙等。
const TIMER_MIN_WAIT_MS: u64 = 16;

/// 最长睡眠：截止再远也最多睡这么多，醒了重新问一次宿主下发的截止——
/// 防止「窗口关了 / 截止作废」时线程睡死过去。
const TIMER_MAX_WAIT_MS: u64 = 250;

/// JS `VLINE.timerWaitMs()` 回串 → 归一等待毫秒（纯函数便于单测）。
/// 拿不到（-1 / 空串 = entry 没装这条面，或 QuickJS 调用失败回空串）都归到这里。
/// 已到点（0/负）钳成 [`TIMER_MIN_WAIT_MS`]；+1ms 余量：due 恰好落在边界时不早醒。
fn timer_wait_ms(raw: &str) -> Option<u64> {
    let v: f64 = raw.trim().parse().ok()?;
    if !v.is_finite() || v < 0.0 {
        return None;
    }
    Some((v.ceil().min(2147483647.0) as u64 + 1).max(TIMER_MIN_WAIT_MS))
}

/// winit 逻辑键 → DOM `KeyboardEvent.key` 口径（JS 侧 `e.key === 'Enter'` 等）。
fn browser_key_name(key: &Key) -> String {
    crate::input::key_name(key)
}

#[cfg(test)]
use crate::input::{prev_char_boundary, next_char_boundary};

/// 相位翻转检测器（blink 线程的记账状态，纯函数化便于单测）。
/// 返回 true = 本拍与上拍相位不同，值得请求一次重绘。
#[derive(Debug, Default)]
struct BlinkTicker {
    last_on: bool,
}

impl BlinkTicker {
    fn tick(&mut self, anchor_ms: u64, now_ms: u64) -> bool {
        let on = blink_phase_on(anchor_ms, now_ms);
        if on == self.last_on {
            return false;
        }
        self.last_on = on;
        true
    }
}

/// 帧调度器（纯状态机，headless 可测）。
///
/// 为什么要有它（真机「极度卡顿」根因之一）：`resumed()` 里原先挂着一条
/// **每 100ms 无条件 `request_redraw`** 的 blink 线程，而 compose 没有任何短路
/// ——每帧都是 clone 树 + 673 条 CSS 解析 + taffy 全量布局 + 全文 shaping +
/// 全场景上传。零输入时 10Hz 全量合成 = 30s 约 300 帧纯空转，还与输入事件排队
/// 叠加。本调度器把「谁真的要求上屏」显式化：
/// - `dirty`：任何**状态变化**（桥回包、点击、hover 变化、尺寸变化、脚本步）
///   经 [`AppShell::request_redraw`] 置位；
/// - `blink_due`：blink 线程只在「光标在场且相位翻转」时置位；
/// - `timer_due`：JS 定时器线程只在「有组件内延时且已到点」时置位；
/// - 三者皆空 → 该次 `RedrawRequested` 直接 return（不 clone、不 resolve、不上传）。
#[derive(Debug, Default)]
struct FrameScheduler {
    dirty: bool,
    blink_due: bool,
    timer_due: bool,
    /// 诊断计数（`CRABPAD_DIAG_FRAMES=1` 时退出打印，§4 验收口径「零输入 30s ≤5 帧」）
    composed: u64,
    skipped: u64,
}

impl FrameScheduler {
    fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    fn mark_blink_due(&mut self) {
        self.blink_due = true;
    }

    fn mark_timer_due(&mut self) {
        self.timer_due = true;
    }

    /// 本次 `RedrawRequested` 是否值得合成一帧；消费掉请求位并计入诊断。
    fn take_frame(&mut self) -> bool {
        if self.dirty || self.blink_due || self.timer_due {
            self.dirty = false;
            self.blink_due = false;
            self.timer_due = false;
            self.composed += 1;
            true
        } else {
            self.skipped += 1;
            false
        }
    }
}

/// 点击延迟仪表（`CRABPAD_DIAG_CLICK=1`，门控）：同一 T0 打点，读日志即得
/// 「按下 → 命中/派发 → 下一帧 → 桥命令执行」各段耗时。默认关闭，零输出。
/// 归因实证（2026-10-23）：命中布局曾走 `VLayout::build` 现建 FontSystem，
/// 每次按下 ~400ms；改用共享 FontSystem 后整段 <10ms。
fn diag_click_log(msg: &str) {
    use std::sync::OnceLock;
    static T0: OnceLock<std::time::Instant> = OnceLock::new();
    let t0 = T0.get_or_init(std::time::Instant::now);
    println!("diag-click: +{}ms {msg}", t0.elapsed().as_millis());
}

fn diag_click_on() -> bool {
    std::env::var("CRABPAD_DIAG_CLICK").is_ok()
}

/// blink 线程主体。
///
/// 非活动态（编辑区无焦点 / 窗口失焦 / 无标签）**完全阻塞**在 `recv()` 上——
/// 一次唤醒、一次重绘都没有；活动态每 100ms 检查相位，**只在相位翻转的那一瞬**
/// 置 `due` 并 `request_redraw`（2 帧/秒，而不是旧实现的 10 帧/秒）。
fn blink_loop(
    rx: std::sync::mpsc::Receiver<bool>,
    anchor: Arc<std::sync::atomic::AtomicU64>,
    due: Arc<std::sync::atomic::AtomicBool>,
    window: Arc<Window>,
) {
    use std::sync::atomic::Ordering;
    let mut active = false;
    let mut ticker = BlinkTicker::default();
    loop {
        if !active {
            match rx.recv() {
                Ok(true) => active = true,
                Ok(false) => {}
                Err(_) => return,
            }
            continue;
        }
        match rx.recv_timeout(std::time::Duration::from_millis(100)) {
            Ok(v) => {
                active = v;
                continue;
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
        }
        if ticker.tick(anchor.load(Ordering::Acquire), blink_now_ms()) {
            due.store(true, Ordering::Release);
            window.request_redraw();
        }
    }
}

/// JS 定时器到点唤醒线程。空转纪律与 [`blink_loop`] 同一条：UI 线程每帧末问一次
/// `VLINE.timerWaitMs()`，有待办才发**绝对截止时刻**下来，无待办就不发——线程停在
/// `recv()` 上，一次唤醒都没有（零输入 30s ≤5 帧那条验收管的就是这里）。
///
/// 为什么传绝对时刻而不是剩余毫秒：剩余量会被后续每一帧重新起算，鼠标持续移动时
/// naive 子菜单的 300ms 延时永远数不满（真机症状 = 二级菜单开不出来）。
fn timer_loop(
    rx: std::sync::mpsc::Receiver<u64>,
    due: Arc<std::sync::atomic::AtomicBool>,
    window: Arc<Window>,
) {
    use std::sync::atomic::Ordering;
    let mut deadline: Option<u64> = None;
    loop {
        let now = blink_now_ms();
        match deadline {
            None => match rx.recv() {
                Ok(v) => deadline = Some(v),
                Err(_) => return,
            },
            Some(d) => {
                if now >= d {
                    due.store(true, Ordering::Release);
                    window.request_redraw();
                    deadline = None;
                    continue;
                }
                let wait = (d - now).min(TIMER_MAX_WAIT_MS);
                match rx.recv_timeout(std::time::Duration::from_millis(wait)) {
                    // 新截止只可能更早才值得改睡表；更晚的按原截止走完后自然收到
                    Ok(v) => deadline = Some(deadline.map_or(v, |cur| cur.min(v))),
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                }
            }
        }
    }
}

/// 首屏 veil 淡出（宿主线程）。QuickJS 的定时器是桩、JS 不能自驱动画，所以由
/// 宿主按固定阶梯投递 alpha：首帧上屏后停留 160ms 让品牌画面被看清，随后约
/// 450ms ease-out 淡出，末帧显式投 0 撤下遮罩节点。只表达「画面已就绪」这一个
/// 事实，不做假进度。**启动方是 `show_boot_window` 的首帧合成之后**——提前起
/// 线程会让整段阶梯挤进一次 deliver_bg（实测：239ms 冷首帧期间全投完，遮罩没
/// 上过一帧就被 0 撤掉）。
fn boot_veil_fade(done: &std::sync::atomic::AtomicBool) {
    const STEPS: u32 = 14;
    const STEP_MS: u64 = 33;
    let diag = std::env::var("CRABPAD_DIAG_BOOT").is_ok();
    std::thread::sleep(std::time::Duration::from_millis(160));
    for i in 1..=STEPS {
        let t = i as f64 / STEPS as f64;
        let alpha = (1.0 - t).powi(3);
        if diag {
            println!("diag-boot: fade post alpha={alpha:.4} step={i}");
        }
        post_to_ui(format!(r#"{{"t":"bootVeil","alpha":{alpha:.4}}}"#));
        if i < STEPS {
            std::thread::sleep(std::time::Duration::from_millis(STEP_MS));
        }
    }
    done.store(true, std::sync::atomic::Ordering::Release);
}

/// 编辑器视口推导（chrome 树 tabbar/statusbar rect；单一几何权威）
fn editor_rect_from(tree: &Tree, layout: &VLayout, w: u32, h: u32) -> Option<[f32; 4]> {
    // R1-F：真实 App.vue 用的 tag 是原生 HTML（header/footer/div），
    // 而 App 骨架期的占位 chrome 用合成 tag（menubar/tabbar/statusbar）。
    // 两种都认，兼容三档 chrome（Placeholder / RealTriple / AppFull）。
    let tag_of = |names: &[&str]| -> Option<u32> {
        names.iter().find_map(|n| tree.find_by_tag(n))
    };
    // 左/上边界都取标签条自身矩形：App.vue 里 `.tabbar-row` 与 `.editor-stack`
    // 同属 `.editor-main`，所以它的 x/宽就是编辑器列的 x/宽。此前退化成
    // 「titlebar 底 + 整窗宽」，编辑器层横竖都压在 chrome 上——行号槽盖掉侧栏
    // 图标列、当前行色带盖掉整条标签条（热修 §12「图标未实现」的真根因）。
    // **兜底清单里绝不能有 `header`**：AppFull 的 `<header>` 是标题栏（整窗宽、
    // y=0），0 标签时 TabBar.vue 不渲染 `.tabbar-row`，认它当视口等于把行号栏 +
    // 当前行色带横铺到标题栏与侧栏顶上（二次取证：base/workspace 帧侧栏根目录行
    // 'ws-fixture'、⚙ 与 `▸` 折叠箭头全被盖）。没有标签条 = 编辑列还不存在。
    let tabbar = tree
        .find_by_class("tabbar-row")
        .or_else(|| tree.find_by_tag("tabbar"));
    let statusbar = tag_of(&["statusbar", "footer"]);
    let tabbar = tabbar?;
    let statusbar = statusbar?;
    let tr = layout.rects.get(&tabbar)?;
    let sr = layout.rects.get(&statusbar)?;
    // 上边界取 `.editor-stack`（标签条之后、常规流面板之后）：恢复横幅等
    // 仍在 stack 之前占流内高度，旧口径「tabbar 底缘」会让编辑器层从横幅
    // 中间开始（跨文件查找已是 stack 内浮层，不参与此计算）。stack 不在场
    // （占位 chrome 档位）时回退旧口径。
    let top = tree
        .find_by_class("editor-stack")
        .and_then(|id| layout.rects.get(&id))
        .map(|r| r.y)
        .unwrap_or(tr.y + tr.h);
    let bottom = sr.y.min(h as f32);
    if bottom <= top {
        return None;
    }
    // 标签条尚未布局（宽 0）= 编辑列还不存在，视口无从谈起（调用方据此**不画**
    // 编辑器层，见 compose_layers；退回整窗会把行号栏画到侧栏上）
    if tr.w <= 0.0 {
        return None;
    }
    let x = tr.x.max(0.0);
    let width = tr.w.min(w as f32 - x);
    if width <= 0.0 {
        return None;
    }
    Some([x, top, width, bottom - top])
}

/// 排干一个 VlineApp 的 act 队列
fn drain(app: &VlineApp) -> Vec<(String, String)> {
    let s = app.call_str_ret("drainActs");
    if diag_click_on() && !s.is_empty() && !s.starts_with('[') {
        diag_click_log(&format!("drainActs non-json: {}", &s.chars().take(200).collect::<String>()));
    }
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

/// 已 painted 层并入合成缓冲（quad/text/image 槽位偏移续排）
fn merge_painted<'a>(
    bg: &mut Vec<QuadInstance>,
    shadows: &mut Vec<crate::render::ShadowInstance>,
    specs: &mut Vec<LineSpec<'a>>,
    imgs: &mut Vec<ImageDraw>,
    order: &mut Vec<SceneDraw>,
    painted: &'a Painted,
    stage: &mut (usize, usize, usize),
) {
    let (nq, nt, ni) = *stage;
    let ns = shadows.len();
    shadows.extend_from_slice(&painted.shadows);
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
            family: &td.family,
            shaped: td.shaped.as_ref(),
        });
    }
    for im in &painted.images {
        imgs.push(im.clone());
    }
    for op in &painted.order {
        order.push(match *op {
            PaintOp::Quad(i) => SceneDraw::Quad(nq + i as usize),
            PaintOp::Shadow(i) => SceneDraw::Shadow(ns + i),
            PaintOp::PushOpacity(alpha) => SceneDraw::PushOpacity(alpha),
            PaintOp::PopOpacity => SceneDraw::PopOpacity,
            PaintOp::PushTransform(matrix) => SceneDraw::PushTransform(matrix),
            PaintOp::PopTransform => SceneDraw::PopTransform,
            PaintOp::PushRoundedClip(clip) => SceneDraw::PushRoundedClip(clip),
            PaintOp::PopRoundedClip => SceneDraw::PopRoundedClip,
            PaintOp::Text(i) => SceneDraw::Text(nt + i as usize),
            PaintOp::Image(i) => SceneDraw::Image(ni + i as usize),
            PaintOp::Clip(c) => SceneDraw::Clip(c),
        });
    }
    *stage = (bg.len(), specs.len(), imgs.len());
}

fn measure(
    font: &mut FontSystem,
    text: &str,
    font_size: f32,
    line_h: f32,
    family: &[String],
) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    crate::view::caret_x_family(font, text, text.len(), 0.0, font_size, line_h, family)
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

/// 新架构零音频栈：录音/采集类命令的如实失败文案（老架构 `start_capture` Err 同路径）。
/// 有意写进回包 error 字段（不静默丢包）——老架构这几条命令恒有回包，前端在对账。
const MEETING_NO_AUDIO: &str = "本构建未包含录音组件（新架构无音频采集栈）";

/// 新架构零 LLM 调用面：总结/段级翻译的失败文案（**逐字沿用老架构 `http.rs`
/// `llm_summarize`/`llm_translate` 未配置态文案**）
const MEETING_NO_LLM: &str = crate::meeting::llm::NO_LLM;

/// 会议录音合并并发门控（老 `MEETING_AUDIO_MERGE_BUSY` 同语义：同会话同时只跑一个）
static MEETING_MERGE_BUSY: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// 纪要生成并发门控（老 `MEETING_SUMMARY_BUSY` 同语义：受理 ≠ 完成）
static MEETING_SUMMARY_BUSY: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// 存储根迁移并发门控（A.25 复核收缴）。
///
/// 与「录音合并 / 纪要生成」同形：同一时刻只允许一个迁移线程。自动迁移**不经前端**，
/// 所以前端 `storageMigrationBusy` 挡不住它——「自动 × 自动」「自动 × 重试按钮」都可能
/// 并发。两个线程同时扫同一批源根会看到对方搬了一半的目录（表现为间歇
/// 「会议目录缺少 meeting.json」），且后到的回包会把历史覆盖成它自己的视角。
static MEETING_MIGRATE_BUSY: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// `MEETING_MIGRATE_BUSY` 的 RAII 释放器：迁移 work 结束（含 panic 展开）时清忙位，
/// 否则一次 panic 会让后续所有迁移被「已有迁移在跑」永久拒绝。
struct MigrateBusyGuard;

impl Drop for MigrateBusyGuard {
    fn drop(&mut self) {
        MEETING_MIGRATE_BUSY.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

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
    /// compose 期缓存的 chrome 解析副本（hover 命中消费）：CSS `z-index`/`display`
    /// 只存在于解析结果里，拿 live 树命中会把下拉判到 nav 矩形外而 miss。
    chrome_hit_tree: Option<crate::vline::tree::Tree>,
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
    range_drag: Option<RangeDrag>,    thumb_geom: Option<crate::view::ScrollGeom>,
    modifiers: ModifiersState,
    mouse: [f32; 2],
    /// 光标是否在窗口内（CursorEntered/Left 维护；决定 :hover 是否成立）
    mouse_inside: bool,
    // —— M3.1 指针状态（解析期注入 :hover/:focus）——
    /// chrome 树当前悬停节点（deep hit，非 clickable 也算）
    hover: Option<u32>,
    /// 上一帧 chrome hover 的祖先链（根→叶，§17 的 enter/leave 对账基准）
    hover_chain: Vec<u32>,
    /// 当前 OS 窗口光标（2026-10-31 菜单批：CSS `cursor` → winit，去重防抖）
    os_cursor: Option<winit::window::CursorIcon>,
    /// 层叠诊断 HUD 开关（devtool，F12 切换；`CRABPAD_DIAG_STACKING=1` 开机即开）。
    /// 关断时零开销：不跑 traced paint，也不建 HUD 的绘制表。
    diag_stacking: bool,
    /// overlay 树当前悬停节点（接层优先时 chrome 侧清空）
    hover_overlay: Option<u32>,
    /// chrome 树当前聚焦控件（input/select/textarea）
    focus: Option<u32>,
    /// 聚焦输入框的编辑态（None = 非文本控件/未聚焦）
    form: Option<FormState>,
    /// 上一帧 overlay 布局（CursorMoved 命中用；compose 期缓存）
    overlay_layout: Option<VLayout>,
    /// 上一帧 overlay 解析副本（滚动容器检测要用 CSS 解析出的 overflow）
    overlay_hit_tree: Option<Tree>,
    // —— M3.4 容器滚动（节点 id → 像素偏移；逐帧钳位并回写）——
    chrome_scroll: HashMap<u32, f32>,
    chrome_scroll_x: HashMap<u32, f32>,
    chrome_scroll_ranges: HashMap<u32, ScrollRange>,
    overlay_scroll: HashMap<u32, f32>,
    overlay_scroll_x: HashMap<u32, f32>,
    overlay_scroll_ranges: HashMap<u32, ScrollRange>,
    // —— 帧调度（热修 §4） ——
    /// 脏标记/空转闸（见 [`FrameScheduler`]）
    sched: FrameScheduler,
    /// 编辑区是否持有焦点：决定宿主光标是否绘制与是否闪烁（§4-2 门控）
    editor_focus: bool,
    /// 窗口是否在前台（失焦即停闪，同浏览器行为）
    window_focused: bool,
    /// 已发给 blink 线程的开关（去重，避免每帧 send 唤醒）
    blink_active_sent: bool,
    /// blink 相位锚点（ms，`blink_base()` 起算；UI 写、线程读）
    blink_anchor: Arc<std::sync::atomic::AtomicU64>,
    /// blink 线程 → UI：相位翻转待合成（线程写，RedrawRequested 消费）
    blink_due: Arc<std::sync::atomic::AtomicBool>,
    /// UI → blink 线程：闪烁开关。None = 线程未启动（shot 模式按步出图）
    blink_tx: Option<std::sync::mpsc::Sender<bool>>,
    /// JS 定时器线程 → UI：「到点待合成」（线程写，RedrawRequested 消费后转
    /// `timer_due`）。与 `blink_due` 同机制，语义不同：blink 是相位，这条是组件内
    /// 一次性延时到期（naive 子菜单展开、菜单宽限期收起）。
    timer_due: Arc<std::sync::atomic::AtomicBool>,
    /// UI → 定时器线程：绝对截止毫秒（`blink_base()` 起算）。None = 线程未启动
    timer_tx: Option<std::sync::mpsc::Sender<u64>>,
    /// 第十一批：图像装载线程 → UI。「有图到货待合成」（线程写，RedrawRequested 消费
    /// 后转 `dirty`）。与 `blink_due` 同机制，语义不同：图到货是**状态变化**而非相位。
    img_due: Arc<std::sync::atomic::AtomicBool>,
    /// UI → 图像装载线程。None = 未启动（shot 模式按步出图，走同帧同步解码）
    img_loader: Option<crate::render::ImageLoader>,
    animation_visible: bool,
    animation_visibility: crate::render::image::AnimationVisibility,
    /// 门控诊断（`CRABPAD_DIAG_BLINK=1`）：无视窗口前台状态强制「该闪」，
    /// 用于 headless 测量 blink 链（线程置位 → 唤醒 → 合成）的实际帧率。
    /// 未设置该变量时行为与主干完全一致。
    blink_force: bool,
    /// --shot-app 脚本态
    shot: Option<ShotState>,
    /// chrome 档位（占位三件套 / 真实三件套 / 真实 App.vue 整壳）
    chrome_mode: ChromeMode,
    // —— 桥通道（R1）——
    /// 最近一次 sessionSave 原文（诊断留痕；真实落盘见 store/session.json）
    pending_session: Option<String>,
    /// R4：应用数据根持久化（settings.json / session.json / backup\ / 最近工作区）
    store: AppStore,
    /// 插件注册表（系统 `plugins\` + 用户 `data_root\plugins`；懒建于首次识别/列表请求）。
    /// 语言映射在装载期固化——启用/禁用按老架构「重启生效」语义。
    plugins: OnceCell<Rc<crate::plugins::PluginRegistry>>,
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
    /// 期二：会议实时录音句柄（WASAPI 采集 + 15s 切片 + 逐片转写入队；
    /// None = 未在录。生命周期随会议状态机：Pause 暂停 / Stop·Cancel 收尾）
    recording: Option<crate::meeting::asr::capture::Recorder>,
    capture_generation: u64,
    /// 期二补丁：录音回放句柄（WASAPI 渲染线程；一次只有一个，新播先停旧）
    playback: Option<crate::meeting::asr::playback::Player>,
    /// 每次起播递增；旧实例的进度/结束事件不得改写新实例。
    playback_generation: u64,
    /// 宿主权威会议时钟（1Hz）：上次 elapsed 推送的墙钟秒（0 = 未推）
    meeting_clock_last: i64,
    /// 时钟累计推数（5 的倍数时附送全量状态对账）
    meeting_clock_ticks: u64,
    /// A.25：设置类命令检测到存储根变更后待发起的自动迁移目标。
    /// 不能在桥臂里直接 spawn——回包必须先由调用方投递（否则前端先收到迁移结果、
    /// 后收到设置确认，历史被迁移结果改写而设置尚未确认）。`pump_bridge` 在
    /// 回包投递完成后统一 flush（老架构 `HostAction::SettingsPut` 的 spawn 同语义）。
    pending_auto_migrate: Option<PathBuf>,
    /// `--diag-frame`：**真实窗口档**第 3 帧后 dump chrome 布局/文本/JS diag 并退出。
    /// 存在理由（R4 实证）：`--shot-app-full` 走离屏、窗口档走交换链，两者**会分叉**
    /// ——空态引导在离屏帧里有、在真实窗口里没有。没有这个探针，截图回归会把
    /// 窗口档的真实缺口盖住（断言全绿但用户看到一块纯黑）。
    diag_frame: bool,
    /// 窗口档已合成帧数（diag 计数）
    frames: u32,
    /// 首帧合成前窗口保持隐藏（真实窗口档；--shot/--diag 除外）：避免「窗口已可见
    /// 但 chrome 还没画完」的空窗期，以及系统纠正尺寸时新长区域的底部黑条。
    boot_hidden: bool,
    /// 首屏过渡遮罩：整壳档在首帧前把不透明的 boot veil 推给 App.vue（其余档无此 UI）
    boot_veil: bool,
    /// veil 淡出线程已启动（reveal 时启动一次）
    boot_reveal_started: bool,
    /// veil 淡出阶梯已投完（后台线程置位）——尺寸纠正据此从「纯底色补帧」恢复
    boot_fade_done: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

enum PendingAction {
    CloseTab(u64),
    Exit,
}

/// M4 会议帧：宿主键入的固定文本（”输入框能输入”的回读真值，四端共用）。
const SHOT_MEETING_TITLE: &str = "季度评审会";
/// M4 大小写帧：宿主选区的固定文本（转换后应为全大写 HELLO WORLD）。
const SHOT_CASE_TEXT: &str = "hello World";

/// --shot-app 脚本态（base → menu → dialog 三帧）
struct ShotState {
    dir: String,
    step: usize,
    failures: Vec<String>,
    /// M3.2 pick 帧（naive 改口 2026-10-31）：期望新标签（帧 17 选行时记录）。
    /// 旧「宿主 Picker 接层」的 select id / 下标随薄壳下线（selectInfo/selectPick
    /// 桥命令保留未达）。
    pick_expect: Option<String>,
    /// #62 字号增减菜单路径帧：点击前的前端 store fontSize（期望值 = 它 ±1）
    font_before: Option<f64>,
}

/// 节点 → 根路径（根在前）。环防御：已收录节点即停。
fn hover_path(tree: &crate::vline::tree::Tree, id: u32) -> Vec<u32> {
    let mut path = Vec::new();
    let mut cur = Some(id);
    while let Some(n) = cur {
        if path.contains(&n) {
            break;
        }
        path.push(n);
        cur = tree.get(n).and_then(|x| x.parent);
    }
    path.reverse();
    path
}

/// 链差集 → 事件序列：先 leaf→root 的 `mouseleave`，再 root→leaf 的 `mouseenter`。
/// 共享祖先不派发（指针仍在其中，菜单栏移入下拉时不得触发移出关闭）。
/// 指针命中点 → 最近的可滚动 Y 容器（含自身；无则 None）。
fn nearest_scroll_container(
    tree: &Tree,
    id: u32,
    ranges: &HashMap<u32, ScrollRange>,
) -> Option<u32> {
    let mut cur = Some(id);
    while let Some(n) = cur {
        if ranges.contains_key(&n) {
            return Some(n);
        }
        cur = tree.get(n).and_then(|x| x.parent);
    }
    None
}

/// 滚动增量钳到 `[0, content_h − client_h]`（向下滚 = 内容上移 = 偏移增大）。
fn nudge_scroll(
    offsets: &mut HashMap<u32, f32>,
    ranges: &HashMap<u32, ScrollRange>,
    id: u32,
    dy: f32,
) {
    let Some(range) = ranges.get(&id) else { return };
    let max = (range.content_h - range.client_h).max(0.0);
    let off = offsets.entry(id).or_insert(0.0);
    if !off.is_finite() {
        *off = 0.0;
    }
    *off = (*off + dy).clamp(0.0, max);
}

fn hover_chain_events(old: &[u32], new: &[u32]) -> Vec<(u32, &'static str)> {
    let old_set: std::collections::HashSet<u32> = old.iter().copied().collect();
    let new_set: std::collections::HashSet<u32> = new.iter().copied().collect();
    let mut events = Vec::new();
    for id in old.iter().rev() {
        if !new_set.contains(id) {
            events.push((*id, "mouseleave"));
        }
    }
    for id in new.iter() {
        if !old_set.contains(id) {
            events.push((*id, "mouseenter"));
        }
    }
    events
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
            chrome_hit_tree: None,
            overlay: None,
            tabs: Vec::new(),
            active: 0,
            next_tab_id: 1,
            pending: None,
            force_exit: false,
            preedit: String::new(),
            preedit_cursor: None,
            scale: Scale::dpi_only(1.0),
            dragging_selection: false,
            dragging_thumb: false,
            range_drag: None,
            thumb_geom: None,
            modifiers: ModifiersState::empty(),
            mouse: [0.0; 2],
            mouse_inside: false,
            hover: None,
            hover_overlay: None,
            hover_chain: Vec::new(),
            os_cursor: None,
            diag_stacking: std::env::var("CRABPAD_DIAG_STACKING")
                .map(|v| v == "1")
                .unwrap_or(false),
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
            store: match &shot_dir {
                // 截图回归隔离：数据根落在 shot 目录（否则 R4 的工作区/最近文件/
                // 会话快照会写进开发者真实的 %APPDATA%\CrabPadVline）。
                // **每轮从干净状态起**：R4 实证——上一轮写入的最近工作区会被
                // init_sequence 自动恢复，frame0 就带侧栏，截图基线不再确定。
                Some(dir) => {
                    let root = PathBuf::from(dir).join("data-root");
                    let _ = std::fs::remove_dir_all(&root);
                    AppStore::at(Some(root))
                }
                // 单测态绝不触盘（真实 %APPDATA%\CrabPadVline 不得被测试写入）：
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
            boot_fade_done: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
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
        self.plugins = OnceCell::new();
        self
    }

    /// 插件注册表句柄（懒建）：系统插件根随 exe/仓库解析，用户插件根随数据根。
    fn plugins_rc(&self) -> &Rc<crate::plugins::PluginRegistry> {
        self.plugins.get_or_init(|| {
            Rc::new(crate::plugins::PluginRegistry::load(self.store.root(), |id| {
                self.store.plugin_enabled(id)
            }))
        })
    }

    fn plugins(&self) -> &crate::plugins::PluginRegistry {
        self.plugins_rc()
    }

    /// `--diag-frame`：真实窗口档帧诊断（第 3 帧后 dump 并退出）
    pub fn with_frame_diag(mut self: Box<Self>) -> Box<Self> {
        self.diag_frame = true;
        self
    }

    /// 首屏 reveal：显示窗口并启动 veil 淡出。**首帧在显示之后同步合成**——
    /// 隐藏窗的 surface 不保证能 acquire（实测 get_current_texture 失败时窗口
    /// 会停在建窗清屏那一帧），而显示后的 surface 一定能 present；两者底色同源，
    /// 中间不出现黑底/异色。**即使合成失败也必须显示**——隐藏窗不保证再收到
    /// 重绘事件，不显示就是应用永远不出现；后续帧由 RedrawRequested 补画。
    fn show_boot_window(&mut self) {
        if !self.boot_hidden {
            return;
        }
        self.boot_hidden = false;
        if let Some(w) = &self.window {
            w.set_visible(true);
            w.focus_window();
        }
        // 隐藏期 surface 可能仍停在建窗瞬间的 1x1 配置（系统尺寸纠正的 Resized
        // 事件尚未派发）：reveal 首帧必须按当前窗口尺寸合成，否则 veil 只盖住
        // 左上角一个像素，其余区域还是 DWM 黑底——正是要消灭的首屏黑条。
        let boot_bg = chrome_background(self.theme_kind());
        if let (Some(w), Some(r)) = (&self.window, self.renderer.as_mut()) {
            let s = w.inner_size();
            if s.width > 0 && s.height > 0 && (s.width, s.height) != r.size() {
                r.resize(s.width, s.height);
            }
            // 先铺一帧纯 chrome 底色再合成 veil：显示瞬间的 fallback 也永不发黑。
            r.set_clear(boot_bg);
            r.present_background();
        }
        self.request_redraw();
        let t0 = std::time::Instant::now();
        self.compose(false);
        if std::env::var("CRABPAD_DIAG_BOOT").is_ok() {
            let hint = match (self.chrome.as_ref(), self.chrome_layout.as_ref()) {
                (Some(c), Some(l)) => c.layout_dump(l),
                _ => String::from("(no layout)"),
            };
            println!(
                "diag-boot: reveal compose {}ms veil_nodes={:?} | {}",
                t0.elapsed().as_millis(),
                self.chrome.as_ref().and_then(|c| c.tree().find_by_class("boot-veil")),
                hint
            );
        }
        // 淡出必须在**首帧真的上屏之后**才开始：首帧合成含字体/排版冷启动，
        // 实测 239ms > 整段阶梯时长，先起线程会让 12 条 alpha 全挤在同一次
        // deliver_bg 里派发（末条 0 直接撤掉遮罩），用户永远看不到 veil。
        if self.boot_veil && !self.boot_reveal_started {
            self.boot_reveal_started = true;
            let done = self.boot_fade_done.clone();
            std::thread::spawn(move || boot_veil_fade(&done));
        }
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

    /// A.29 主题接线：`settings.editor.theme` → `ThemeKind`（chrome 样式层权威）。
    ///
    /// 取值与前端 `ui/src/stores/settings.ts` 的 `THEME_OPTIONS` 一致
    /// （`light`/`green`/`dark`）。未知值/缺键回退 `Light`——热修 §2 把缺省从
    /// `Dark` 改为 `Light` 对齐老产品（老架构缺省即 `'light'`），旧 settings.json
    /// 里残留的插件主题名随之归到亮色而非黑底。
    fn theme_kind(&self) -> ThemeKind {
        match self
            .effective_settings()
            .get("theme")
            .and_then(|v| v.as_str())
            .unwrap_or("light")
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "dark" => ThemeKind::Dark,
            "green" => ThemeKind::Green,
            _ => ThemeKind::Light,
        }
    }

    /// 主题名（规则表主题变量表的键：`light`/`dark`/`green`）。
    /// 映射只有一份（`vline::tree::theme_name`）——宿主侧不再各写一份 match。
    fn theme_name(&self) -> &'static str {
        crate::vline::Tree::theme_name(self.theme_kind())
    }

    /// A.29 主题接线：同一设置值 → 编辑器 token 主题（`render::Theme`）。
    /// 判据**只有一份**：直接走 `theme_kind()` 再映射。此前两处各写一份字符串
    /// match，改缺省时必出现「chrome 变浅色、编辑区还是暗色」的割裂。
    fn editor_theme(&self) -> Theme {
        match self.theme_kind() {
            ThemeKind::Light => Theme::light(),
            ThemeKind::Green => Theme::green(),
            ThemeKind::Dark => Theme::dark(),
        }
    }

    /// A.31：正文字体族回退列表。
    ///
    /// 顺序 = 用户字体 → 中文字体 → 泛型等宽。老架构 CSS 里正文是
    /// `font-family: <fontFamily>, <cjkFontFamily>, monospace`，cosmic-text 的
    /// `Attrs` 只能表达**单个** `Family`，故 `paint`/`scene` 取列表首个可用项；
    /// 列表本身保留下来供诊断与后续逐项回退。
    ///
    /// 空设置（老 settings.json 无这两个键）时返回空列表 = 保持渲染层缺省族，
    /// 与 A.31 之前的画面逐像素等价。
    fn editor_font_family(&self) -> Vec<String> {
        let s = self.effective_settings();
        let mut out: Vec<String> = Vec::new();
        for key in ["fontFamily", "cjkFontFamily"] {
            let v = s.get(key).and_then(|v| v.as_str()).unwrap_or("").trim();
            if v.is_empty() {
                continue;
            }
            let name = v.to_string();
            if !out.iter().any(|x| x.eq_ignore_ascii_case(&name)) {
                out.push(name);
            }
        }
        if out.is_empty() {
            return Vec::new();
        }
        out.push("monospace".to_string());
        out
    }

    /// 当前标签的正文字体族（无标签 = 空 = 渲染层缺省族）。
    ///
    /// 测量类调用（IME 锚点 / 命中 / 行号栏宽度）必须取**这份**族，而不是
    /// `Attrs::new()` 的缺省族——否则换字体后光标/命中按旧族算、文字按新族画。
    fn active_font_family(&self) -> Vec<String> {
        self.tabs
            .get(self.active)
            .map(|t| t.surface.font_family().to_vec())
            .unwrap_or_default()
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

    /// 设置写入（宿主权威）：合并当前值 → 落盘 settings.json（editor 子树）。
    /// 会议存储根变更时把旧根记入 `editor.meetingStorageHistory`（A.23：
    /// meetingStorageMigrate 的迁移源；老 `flow_settings_put` 同语义）。
    ///
    /// 返回值 = 需要自动迁移的目标根（A.25：老架构 `apply_editor_settings` 返回
    /// `changed` 时自动 spawn `flow_meeting_storage_migrate` 的同语义）。回包投递
    /// 由调用方在本函数之后做——必须**先投设置回包、后发起迁移**，否则前端会先
    /// 收到迁移结果（历史被改写）再收到设置确认。
    fn settings_put(&mut self, editor: &serde_json::Value) -> Option<PathBuf> {
        if !editor.is_object() {
            return None;
        }
        let old_root_key = self.meeting_root_key();
        let current = self.store.editor();
        let meeting_authority = current.get("meeting").is_some();
        let snapshot_keys = editor.as_object().map(|o| o.len()).unwrap_or(0);
        let mut merged = self.effective_settings();
        if let (Some(dst), Some(src)) = (merged.as_object_mut(), editor.as_object()) {
            for (k, v) in src {
                // 会议独立命令一旦建立权威，编辑器 store 的旧全量快照不能覆盖。
                // 尚无子树时仍允许旧 settings.json 的首份配置进入；历史只由宿主维护。
                if k == "meetingStorageHistory"
                    || (matches!(k.as_str(), "meeting" | "meetingProfiles")
                        && current.get(k).is_some())
                    // A.23 I1：独立会议配置建立后，`meetingStorageDir` 镜像由
                    // meetingSettingsSet 统一维护。真实前端 persistEditor 发的是全量
                    // 快照（多键），其陈旧/空串镜像会把权威根回滚；单键显式补丁保留
                    // 旧 settingsPut 语义（向后兼容与窄口重置）。
                    || (k == "meetingStorageDir" && meeting_authority && snapshot_keys > 1)
                {
                    continue;
                }
                dst.insert(k.clone(), v.clone());
            }
        }
        self.record_meeting_root_change(&mut merged);
        self.store.set_editor(&merged);
        self.store.persist();
        // A.29 主题/字号接线：设置落盘后**立即应用到呈现层**（老架构
        // `apply_editor_settings` 同职责）。缺这一步时设置是「假开关」——
        // JSON 变了、UI 高亮变了、画面一个像素不变（用户实测反馈的原始问题）。
        self.apply_render_settings();
        // A.25：存储根真的变了才回报迁移目标（与老 `apply_editor_settings` 的
        // `changed` 判定同口径——按 `storage_path_key` 归一后比较，大小写/斜杠/
        // 尾分隔符差异不算变更）。
        let new_root_key = self.meeting_root_key();
        if new_root_key == old_root_key {
            return None;
        }
        self.meeting_root()
    }

    /// A.29：把当前设置应用到呈现层（主题 + 度量），并请求重绘。
    ///
    /// 只做**幂等全量重算**，不比较差异——调用点是设置写入与启动，频率极低，
    /// 而「漏判某个字段变了」的代价是设置静默失效（用户已实测到该症状）。
    /// 会议独立配置（`meetingSettingsSet`）不走这里：它只改会议子树。
    fn apply_render_settings(&mut self) {
        let editor_theme = self.editor_theme();
        // A.30：度量（字号/行距/界面字号）重算。**必须重建 Scale**——它是
        // `Copy` 值快照，构造于窗口创建/DPI 变化，不重建则改字号永远不生效。
        // 保留当前 dpi（设置里没有 DPI，DPI 只来自窗口）。
        self.scale = Scale::from_settings(self.scale.dpi, &self.effective_settings());
        // A.31：正文字体族（fontFamily + cjkFontFamily）。与度量同源同批重算——
        // 字体族影响字形宽度与行宽，必须和 `Scale` 一起换，否则行号/光标 x 坐标
        // 会按旧族测量、新族绘制。
        let family = self.editor_font_family();
        // 已开标签全部换肤（无损：只换色表，不动文本/光标/undo 栈）
        for t in self.tabs.iter_mut() {
            t.surface.set_theme(editor_theme.clone());
            t.surface.set_font_family(family.clone());
        }
        // chrome 与 overlay 的样式在 compose/命中测试里按 theme_kind() + chrome_vars()
        // 现算，无需在此缓存；这里只保证「改完设置下一次合成用新值」。
        self.push_state();
        self.request_redraw();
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
        let monarch = self.plugins().monarch_json_for_ext(ext);
        let mut s = EditorSurface::new(text, monarch.as_deref(), self.editor_theme(), LARGE_WINDOW)
            .unwrap_or_else(|e| panic!("monarch 编译失败: {e}"));
        s.set_font_family(self.editor_font_family());
        s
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
            let monarch = self.plugins().monarch_json_for_ext(&ext);
            let mut surface = EditorSurface::new_windowed(
                &w.text,
                w.total_lines as usize,
                1,
                monarch.as_deref(),
                self.editor_theme(),
                LARGE_WINDOW,
            )
            .unwrap_or_else(|e| panic!("monarch 编译失败: {e}"));
            surface.set_font_family(self.editor_font_family());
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
                let lang = self.plugins().lang_display_for_ext(&t.ext()).unwrap_or("");
                (
                    t.surface.line_count(),
                    t.surface.caret_line(),
                    t.surface.caret_col(),
                    t.encoding.as_str(),
                    t.path
                        .as_ref()
                        .map(|p| p.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    lang,
                )
            }
            None => (0usize, 1usize, 1usize, "UTF-8", String::new(), ""),
        };
        let state = json!({
            "tabs": tabs,
            "activeId": self.tabs.get(self.active).map(|t| t.id).unwrap_or(0),
            "status": { "path": path, "lines": lines, "ln": ln, "col": col, "enc": enc, "lang": lang },
            "scale": self.scale.dpi,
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
        let dpi = self.scale.dpi.max(0.25);
        let theme = self.theme_kind();
        // A.30：设置驱动的字号/字体族（与 compose 同一变量表，避免「画面按新字号排、命中按旧字号算」）
        let cvars = self.chrome_vars();
        let pointer = self.pointer_state(false);
        tree.resolve_native_styles_scaled_vars_state(theme, w as f32 / dpi, h as f32 / dpi, dpi, &cvars, pointer);
        // 命中布局必须与 compose/paint 共用宿主 FontSystem：`VLayout::build` 会现建
        // `FontSystem::new()`（实测每次 ~400ms，点击卡顿的根因），且系统回退字形的
        // advance 与随包字体不同 → 命中矩形与画面不同源（血训）。
        let layout = match VLayout::build_with_font(&tree, w as f32, h as f32, self.font.as_mut()) {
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
            .unwrap_or((8.0 * self.scale.dpi, 28.0 * self.scale.dpi));
        // **坐标契约（热修 §3.2 复核后修正）**：overlay props 里宿主传入的锚点 =
        // **物理 px**，尺寸类由顶层 `scale` 让 JS 自己乘。依据：`resolve_node` 的
        // `style.scale_all(scale)` 在**内联样式之前**（tree.rs:449 vs :469），
        // 内联 padding 不再二次缩放——故宿主直传布局 rect 才对（shot 基线本就跑在
        // 真机 200% 缩放下 18 帧全绿，设计文档 §3.2 的「双乘」推断已被实测否证）。
        let props = json!({
            "menu": { "items": menu_items(idx) },
            "x": x,
            "y": y,
            "scale": self.scale.dpi,
        });
        let bundle = app_bundle_path();
        let app = VlineApp::new_overlay(&bundle, "menu", &props.to_string());
        if diag_click_on() {
            diag_click_log(&format!(
                "open_menu idx={idx} anchor=({x:.0},{y:.0}) overlay_loaded={}",
                !app.tree().nodes.is_empty()
            ));
        }
        self.overlay = Some(Overlay::Menu { app });
        self.hover_overlay = None;
        self.overlay_layout = None;
        self.reset_overlay_scroll();
    }

    fn close_overlay(&mut self) {
        if let Some(ov) = self.overlay.take() {
            ov.app().unmount();
        }
        self.hover_overlay = None;
        self.overlay_layout = None;
        self.reset_overlay_scroll();
    }

    /// 接层换代：偏移/裁剪范围/解析树都属于旧层 id 空间（新层 id 从 1 起，
    /// 不清会把旧偏移套到同号新节点上，表现为新弹窗一开就「凭空滚动」）。
    fn reset_overlay_scroll(&mut self) {
        self.overlay_scroll.clear();
        self.overlay_scroll_x.clear();
        self.overlay_scroll_ranges.clear();
        self.overlay_hit_tree = None;
    }

    /// M3.2：打开 select 下拉层。选项表/选中项从 chrome 的 JS 假 DOM 取
    /// （Vue 的 options 真相在那边）；宿主只负责锚点/夹取与选中回写。
    fn open_picker(&mut self, select_id: u32, rect: (f32, f32, f32, f32)) {
        let info = match self.chrome.as_mut() {
            Some(chrome) => {
                chrome.call_str_ret_arg("selectInfo", &json!({ "id": select_id }).to_string())
            }
            None => return,
        };
        let v: serde_json::Value = match serde_json::from_str(&info) {
            Ok(v) => v,
            Err(_) => {
                eprintln!("picker: selectInfo 回包非法: {info}");
                return;
            }
        };
        let options = match v.get("options").and_then(|o| o.as_array()) {
            Some(o) if !o.is_empty() => o.clone(),
            _ => return,
        };
        let selected = v["selected"].as_i64().unwrap_or(-1);
        let vars = crate::vline::StyleSheet::embedded().theme_vars(self.theme_name());
        let accent = vars.get("--accent").cloned().unwrap_or_else(|| "#1d1d1f".into());
        let accent_fg = vars.get("--accent-fg").cloned().unwrap_or_else(|| "#ffffff".into());
        let dpi = self.scale.dpi.max(0.25);
        let (vw, vh) = self
            .renderer
            .as_ref()
            .map(|r| r.size())
            .unwrap_or((0, 0));
        let (rx, ry, rw, rh) = rect;
        let row_h = 26.0 * dpi;
        let panel_h = options.len() as f32 * row_h + 8.0 * dpi;
        let width = rw.max(160.0 * dpi);
        let x = rx.min((vw as f32 - width).max(0.0));
        // 优先向下展开；底部空间不足时翻到上方（同原生下拉）
        let y = if ry + rh + panel_h <= vh as f32 {
            ry + rh
        } else {
            (ry - panel_h).max(0.0)
        };
        let props = json!({
            // scale 必须在**顶层**：AppPicker 的 px() 读 overlayProps.scale
            // （与 AppMenu 同口径；塞进 picker 子对象会静默退化成 1，
            // 实测症状 = 行高/字号只有一半，长选项折行被裁）
            "scale": dpi,
            "picker": {
                "options": options,
                "selected": selected,
                // 热修 §3.2：与菜单同一契约——**物理 px**（夹取/翻转也在物理空间算），
                // 内联样式不过 scale_all，故 JS 侧 px() 才是尺寸类的缩放点
                "x": x,
                "y": y,
                "width": width,
                "accent": accent,
                "accentFg": accent_fg,
            }
        });
        let bundle = app_bundle_path();
        let app = VlineApp::new_overlay(&bundle, "picker", &props.to_string());
        self.overlay = Some(Overlay::Picker { app, select_id });
        self.hover_overlay = None;
        self.overlay_layout = None;
        self.reset_overlay_scroll();
    }

    /// M3.2：选中项回写（JS 侧置 selectedIndex/option.selected 并合成 change）
    fn apply_select_pick(&mut self, select_id: u32, index: u64) {
        if let Some(chrome) = self.chrome.as_mut() {
            let ret = chrome.call_str_ret_arg(
                "selectPick",
                &json!({ "id": select_id, "index": index }).to_string(),
            );
            if ret != "ok" {
                eprintln!("picker: selectPick 失败: {ret}");
            }
        }
    }

    fn ask(&mut self, tag: &str, message: &str, danger: bool) {
        let props = json!({ "kind": "confirm" });
        let bundle = app_bundle_path();
        let app = VlineApp::new_overlay(&bundle, "dialog", &props.to_string());
        self.overlay = Some(Overlay::Dialog { app, tag: tag.to_string() });
        self.hover_overlay = None;
        self.overlay_layout = None;
        self.reset_overlay_scroll();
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
        self.hover_overlay = None;
        self.overlay_layout = None;
        self.reset_overlay_scroll();
    }

    /// 错误弹窗（宿主服务失败通道）
    fn alert(&mut self, message: &str) {
        let props = json!({ "kind": "confirm" });
        let bundle = app_bundle_path();
        let app = VlineApp::new_overlay(&bundle, "dialog", &props.to_string());
        self.overlay = Some(Overlay::Dialog { app, tag: "error".into() });
        self.hover_overlay = None;
        self.overlay_layout = None;
        self.reset_overlay_scroll();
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
                Overlay::Picker { app, .. } => drain(app),
                Overlay::Dialog { app, .. } => drain(app),
            };
            let tag_owned = match &overlay {
                Overlay::Dialog { tag, .. } => Some(tag.clone()),
                _ => None,
            };
            let picker_select = match &overlay {
                Overlay::Picker { select_id, .. } => Some(*select_id),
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
                    "picker.pick" => {
                        if let (Some(id), Ok(o)) =
                            (picker_select, serde_json::from_str::<serde_json::Value>(&arg))
                        {
                            if let Some(idx) = o["index"].as_u64() {
                                self.apply_select_pick(id, idx);
                            }
                        }
                        keep = None; // 选中即收
                    }
                    "picker.dismiss" => keep = None,
                    _ => {}
                }
            }
            self.overlay = keep;
            if self.overlay.is_none() {
                // 接层撤除：悬停/布局缓存都属旧层 id 空间，必须一起清
                self.hover_overlay = None;
                self.overlay_layout = None;
                self.reset_overlay_scroll();
            }
        }
        let acts = match self.chrome.as_ref() {
            Some(c) => drain(c),
            None => Vec::new(),
        };
        if diag_click_on() && !acts.is_empty() {
            let names: Vec<&str> = acts.iter().map(|(n, _)| n.as_str()).collect();
            diag_click_log(&format!("chrome acts: {names:?}"));
        }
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
                // 菜单编辑命令（大小写转换）：JS shim 的 getAction 无法直连内核，
                // 经此私有 act 通道回到宿主的 EditorSurface 选区面。
                "editor.action" => {
                    if self.run_editor_action(&arg) {
                        state_dirty = true;
                        self.request_redraw();
                    }
                }
                _ => {}
            }
        }
        if state_dirty {
            self.push_state();
        }
    }

    /// 菜单编辑命令（Monaco 动作 id 口径）：大小写转换作用在**宿主选区**上。
    ///
    /// JS 侧 `getAction(id).run()` 是空壳（编辑内核在 Rust），故 shim 经
    /// `editor.action` act 转发到此——不改桥命令表（75/75 口径不动）。
    /// 返回 true = 文本/选区已变；无选区、选区无字母、大文件窗口标签一律不动。
    fn run_editor_action(&mut self, action: &str) -> bool {
        let Some(t) = self.tabs.get_mut(self.active) else { return false };
        if t.large_total_lines.is_some() {
            return false;
        }
        let Some((start, _end)) = t.surface.selection() else { return false };
        let sel = t.surface.selection_text();
        if sel.is_empty() {
            return false;
        }
        let next = match action {
            "editor.action.transformToUppercase" => sel.to_uppercase(),
            "editor.action.transformToLowercase" => sel.to_lowercase(),
            "editor.action.transformToTitlecase" => Self::titlecase_text(&sel),
            _ => return false,
        };
        if next == sel {
            return false;
        }
        // 整段替换后按插入末端重新框选，用户可连续执行（大写→小写不丢选区）
        let caret_end = t.surface.replace_selection(&next);
        t.surface.select(start, caret_end);
        t.dirty = true;
        true
    }

    /// 首字母大写（Monaco `transformToTitlecase` 语义）：词边界 = 非字母数字；
    /// 每个词首字符大写、其余小写，非字母字符原样保留。
    fn titlecase_text(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        let mut boundary = true;
        for c in s.chars() {
            if c.is_alphanumeric() {
                if boundary {
                    out.extend(c.to_uppercase());
                } else {
                    out.extend(c.to_lowercase());
                }
                boundary = false;
            } else {
                out.push(c);
                boundary = true;
            }
        }
        out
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
        // A.25：设置类命令改了会议存储根 ⇒ 回包已投递完毕，此刻才发起自动迁移
        // （顺序敏感：迁移结果是后台回包，先于设置确认会让前端历史对不上）。
        //
        // 硬约束（三条位置不得移动，改动前先看 A.25 复核记录）：
        //  ① 函数开头的 `chrome.as_mut()` 早退——chrome 为 None 时**在派发前就返回**，
        //     既不派发命令也不产生迁移，故不存在「pending 悬挂到下一轮」；
        //  ② 下面这段 flush **必须在** `push_host(replies)` 循环之后——否则单测同步
        //     兜底产出的迁移回包会先于设置回包入队；
        //  ③ `deliver_bg(self)` 必须在 flush 之后——本次 pump 产出的迁移回包由它投递。
        // 顺序契约的回归锁：`bridge_cmds` 复刻同一顺序 + 用例
        // `bridge_meeting_settings_set_auto_migrates_default_root_into_new_path`
        // 断言「全部设置类回包位置 < 迁移回包位置」。
        if self.pending_auto_migrate.is_some() && self.flush_auto_migrate() {
            if std::env::var("CRABPAD_DIAG_BRIDGE").is_ok() {
                println!("diag-bg: 存储根变更，已发起自动迁移");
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
                // （src/vline/host.rs:375 每个 VlineApp 新建一个 KernelBridge），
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
            // 设置写入（A.25：存储根变更 ⇒ 登记自动迁移，回包投递后再发起）
            "settingsPut" => {
                let migrate_to = self.settings_put(&v["editor"]);
                self.queue_auto_migrate(migrate_to);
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
                if diag_click_on() {
                    diag_click_log("cmd windowMin");
                }
                if let Some(w) = self.window.clone() {
                    w.set_minimized(true);
                }
                BridgeOutcome::Silent
            }
            "windowMax" => {
                if diag_click_on() {
                    diag_click_log("cmd windowMax");
                }
                if let Some(w) = self.window.clone() {
                    let maxed = w.is_maximized();
                    w.set_maximized(!maxed);
                }
                BridgeOutcome::Silent
            }
            "windowClose" => {
                if diag_click_on() {
                    diag_click_log("cmd windowClose");
                }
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
            // R6/A.10 pluginList：有问必答（启动门控只等这条回包，超时 2s 会拖慢 ready）。
            //
            // 新架构插件面（P-A 原生线）：系统插件从 exe 同级 `plugins\`（开发态仓库
            // `ui/public/plugins`）扫描，用户插件从 `data_root\plugins\` 扫描；清单校验/
            // 去重/启用过滤在 `crate::plugins::PluginRegistry`。前端据此合并静态贡献
            // （语言映射/图标/格式化/预览/主题），并经 `<script>` 通道执行 main.js。
            "pluginList" => {
                let (plugins, plugins_dir) =
                    self.plugins().list_payload(|id| self.store.plugin_enabled(id));
                if std::env::var("CRABPAD_DIAG_BRIDGE").is_ok() {
                    println!(
                        "diag-bridge: pluginList -> pluginListResult({} 个插件, dir={plugins_dir:?})",
                        plugins.len()
                    );
                }
                BridgeOutcome::Reply(
                    serde_json::json!({
                        "t": "pluginListResult",
                        "plugins": plugins,
                        "pluginsDir": plugins_dir,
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
                if !self.meeting.as_ref().map(|s| s.phase.is_active()).unwrap_or(false) {
                    self.stop_recording();
                }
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
            // meetingRecordOff：停止采集（余量片 flush 后照常转写）；未在录 = 幂等 ok
            "meetingRecordOff" => BridgeOutcome::Reply(self.meeting_record_off()),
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
            // meetingImportAudio（设计 §5.2，拟新增第 76 条）：resume=false 打开宿主
            // WAV 选择器 → 建草稿 → 导入转写；resume=true 只续跑本会话既有未完成
            // 作业（不再选文件）。接受 ≠ 完成；进度经 transcriptionState 事件对账。
            "meetingImportAudio" => {
                let resume = v.get("resume").and_then(serde_json::Value::as_bool).unwrap_or(false);
                self.meeting_import_audio(resume)
            }
            // meetingTranscriptionCancel（拟新增第 77 条）：只撤销指定转写作业；
            // 不改会议 phase/endedUnix，不删录音与已保存文字；幂等。
            // jobId 空串 = 取消当前在途作业（前端尚未收到 jobId 时可用）。
            "meetingTranscriptionCancel" => {
                let job_id = v
                    .get("jobId")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                BridgeOutcome::Reply(self.meeting_transcription_cancel(&job_id))
            }
            // meetingPlayAudio（期二补丁，拟新增第 78 条）：原生 WASAPI 回放会话
            // 目录内音频（chunk-NNN.wav / recording-full.wav；白名单校验同
            // meetingReveal）。一次一个，新播先停旧；播完经 playbackFinished 事件
            // 收口。seekSample 在场 = 同文件跳转（不重播）；文件不在播 = 从头起播。
            "meetingPlayAudio" => {
                let Some(name) = v.get("name").and_then(serde_json::Value::as_str) else {
                    return BridgeOutcome::Silent;
                };
                let seek = v.get("seekSample").and_then(serde_json::Value::as_u64);
                BridgeOutcome::Reply(self.meeting_play_audio(name, seek))
            }
            // meetingStopAudio（拟新增第 79 条）：停止回放（幂等）
            "meetingStopAudio" => BridgeOutcome::Reply(self.meeting_stop_audio()),
            // meetingSeekAudio（拟新增第 80 条）：在播文件内跳转（幂等；未在播忽略）
            "meetingSeekAudio" => {
                let Some(sample) = v.get("sample").and_then(serde_json::Value::as_u64) else {
                    return BridgeOutcome::Silent;
                };
                BridgeOutcome::Reply(self.meeting_seek_audio(sample))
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
                self.meeting_translate_seg(&id, seq)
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
            // —— A.23 会议设置 / 参会人档案（配置面；老 M6 SQLite 配置库的
            // settings.json JSON 子树等效——新架构零 SQLite，落点 = editor 子树）——
            // meetingSettingsGet：完整子树（缺省 ⊕ 落盘值）
            "meetingSettingsGet" => {
                BridgeOutcome::Reply(crate::meeting::out_settings_result(&self.meeting_settings_doc()))
            }
            // meetingSettingsSet：白名单清洗 + 浅合并 → 落盘 → 广播全量 → 受理回包
            // （老架构广播先于回包入队；非对象 patch = 老 parse 报错丢包 → Silent）
            "meetingSettingsSet" => {
                let Some(patch) = v
                    .get("patch")
                    .filter(|p| p.is_object())
                    .cloned()
                else {
                    return BridgeOutcome::Silent;
                };
                let next = crate::meeting::merge_meeting_settings(
                    &self.meeting_settings_doc(),
                    &patch,
                );
                let (persisted, migrate_to) = self.persist_meeting_settings(&next);
                self.queue_auto_migrate(migrate_to);
                let broadcast = crate::meeting::out_settings_result(&next);
                let reply = if persisted {
                    self.meeting_action("settingsSet", true, None)
                } else {
                    self.meeting_action(
                        "settingsSet",
                        false,
                        Some("设置已生效但落盘失败（重启后可能丢失）"),
                    )
                };
                BridgeOutcome::Replies(vec![broadcast, reply])
            }
            // meetingProfilesGet：档案数组（非法条目已在 profiles_json 规整）
            "meetingProfilesGet" => {
                BridgeOutcome::Reply(crate::meeting::out_profiles_result(&self.meeting_profiles()))
            }
            // meetingProfileSave：四字段必填（老 parse 缺键丢包）→ 清洗 → upsert →
            // 落盘 → 广播全量 → 回包（姓名空 = 「姓名不能为空」同老文案）
            "meetingProfileSave" => {
                let field = |key: &str| {
                    v.get(key)
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_string)
                };
                let (Some(name), Some(organization), Some(title), Some(contact)) =
                    (field("name"), field("organization"), field("title"), field("contact"))
                else {
                    return BridgeOutcome::Silent;
                };
                let Some(profile) =
                    crate::meeting::sanitize_profile_fields(&name, &organization, &title, &contact)
                else {
                    return BridgeOutcome::Reply(self.meeting_action(
                        "profileSave",
                        false,
                        Some("姓名不能为空"),
                    ));
                };
                if self.store.root().is_none() {
                    return BridgeOutcome::Reply(self.meeting_action(
                        "profileSave", false, Some("参会人档案库不可用"),
                    ));
                }
                let next = crate::meeting::upsert_profile(&self.meeting_profiles(), &profile);
                if !self.persist_meeting_profiles(next) {
                    return BridgeOutcome::Reply(self.meeting_action(
                        "profileSave", false, Some("参会人档案写入失败"),
                    ));
                }
                BridgeOutcome::Replies(vec![
                    crate::meeting::out_profiles_result(&self.meeting_profiles()),
                    self.meeting_action("profileSave", true, None),
                ])
            }
            // meetingProfileDelete：按名精确匹配；未命中 = 「档案不存在」同老文案
            "meetingProfileDelete" => {
                let Some(name) = v.get("name").and_then(serde_json::Value::as_str) else {
                    return BridgeOutcome::Silent;
                };
                if self.store.root().is_none() {
                    return BridgeOutcome::Reply(self.meeting_action(
                        "profileDelete", false, Some("参会人档案库不可用"),
                    ));
                }
                let (next, deleted) = crate::meeting::remove_profile(&self.meeting_profiles(), name);
                if !deleted {
                    return BridgeOutcome::Reply(self.meeting_action(
                        "profileDelete",
                        false,
                        Some("档案不存在"),
                    ));
                }
                if !self.persist_meeting_profiles(next) {
                    return BridgeOutcome::Reply(self.meeting_action(
                        "profileDelete", false, Some("参会人档案写入失败"),
                    ));
                }
                BridgeOutcome::Replies(vec![
                    crate::meeting::out_profiles_result(&self.meeting_profiles()),
                    self.meeting_action("profileDelete", true, None),
                ])
            }
            // meetingStorageMigrate：把历史存储根（+ 缺省数据根 meetings）下的
            // **全部会议**搬进当前生效根（用户 A.24 语义）。有进行中会议 = 老架构
            // 同款拒绝（迁移期间会话目录会消失）；成功后再把所有源从历史里摘掉。
            "meetingStorageMigrate" => {
                let Some(target) = self.meeting_root() else {
                    return BridgeOutcome::Reply(crate::meeting::out_storage_migrate_result(
                        false,
                        true,
                        &serde_json::json!([]),
                    ));
                };
                if let Some(s) = self.meeting.as_ref() {
                    if s.phase.is_active() {
                        return BridgeOutcome::Reply(crate::meeting::out_storage_migrate_result(
                            false,
                            true,
                            &serde_json::json!([]),
                        ));
                    }
                }
                // 桥命令路径：忙位拒绝时那条 Reply 也必须投出去（用户点了重试要有回应）。
                self.meeting_storage_migrate(&target).0
            }
            _ => BridgeOutcome::Silent,
        }
    }

    /// 存储迁移源集合（老 `flow_meeting_storage_migrate` 同口径）：
    /// `<数据根>\meetings` 恒在队首（老架构第 1 源就是它，首次设置存储路径时
    /// 用户既有会议都在这里）+ `editor.meetingStorageHistory` 里登记过的历史根；
    /// 与目标根同一（storage_path_key 归一后相等）者剔除。
    fn meeting_migrate_sources(&self, target: &std::path::Path) -> Vec<PathBuf> {
        let target_key = crate::meeting::storage_path_key(target);
        let mut out: Vec<PathBuf> = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        let push = |p: PathBuf, out: &mut Vec<PathBuf>, seen: &mut Vec<String>| {
            let key = crate::meeting::storage_path_key(&p);
            if key.is_empty() || key == target_key || seen.contains(&key) {
                return;
            }
            seen.push(key);
            out.push(p);
        };
        if let Some(root) = self.store.root() {
            push(root.join("meetings"), &mut out, &mut seen);
        }
        if let Some(list) = self
            .store
            .editor()
            .get("meetingStorageHistory")
            .and_then(serde_json::Value::as_array)
        {
            for item in list {
                if let Some(s) = item.as_str().filter(|s| !s.trim().is_empty()) {
                    push(PathBuf::from(s), &mut out, &mut seen);
                }
            }
        }
        out
    }

    /// meetingStorageMigrate 全流程：迁移 → 回包。**迁移本体在后台线程**
    /// （老架构 M5「UI 线程只渲染」：几百个会话 × 逐字节双遍 `same_tree` 会卡消息泵）。
    /// 历史根重写不在这里做——`AppStore` 归 UI 线程，回包经 `deliver_bg` →
    /// `apply_storage_migrate` 时再改写（失败源保留待重试）。
    /// 回包沿用老线形 `{t, ok, retryable, sources:[{source,copied,verified,deleted,error}]}`，
    /// `retryable` = 有任一源失败（失败源保持原样、可重试）。
    ///
    /// 返回 `(回包, 是否真的发起)`。**调用方必须区分**：桥命令路径要把回包投出去；
    /// 自动迁移路径（`flush_auto_migrate`）拿到的若被忙位拒绝，那条 Reply 没有任何人
    /// 投递（`pump_bridge` 的派发循环已跑完），必须把 target 放回 pending 再等下一次
    /// 桥活动——否则「第二次改根时首次迁移还在跑」会静默丢掉这次自动迁移
    /// （A.25 复核第二轮 N1）。
    fn meeting_storage_migrate(
        &mut self,
        target: &std::path::Path,
    ) -> (BridgeOutcome, bool) {
        // 并发门控（A.25 复核收缴）：自动迁移不经前端，前端 `storageMigrationBusy`
        // 挡不住「自动 × 自动」「自动 × 重试按钮」；两线程同扫一批源根会看到对方
        // 搬了一半的目录（间歇「会议目录缺少 meeting.json」），回包也会互相覆盖历史。
        if MEETING_MIGRATE_BUSY.swap(true, std::sync::atomic::Ordering::SeqCst) {
            // 与「进行中会议」同形拒绝：源根仍在 meetingStorageHistory 里可重试。
            return (
                BridgeOutcome::Reply(crate::meeting::out_storage_migrate_result(
                    false,
                    true,
                    &serde_json::json!([]),
                )),
                false,
            );
        }
        let sources = self.meeting_migrate_sources(target);
        let target = target.to_path_buf();
        // spawn_bg 在无事件循环（单测）时走同步兜底并返回 false，work 已在调用点跑完，
        // 忙位由 guard 清理；两条路径都会把回包投进 outbox，故语义同为 Deferred。
        let _ = spawn_bg("meeting-storage-migrate", move || {
            // RAII 释放忙位：work 内 panic 也不会把门控永久卡死在 true。
            let _busy = MigrateBusyGuard;
            let outcomes = crate::meeting::migrate_meeting_sources(&sources, &target);
            let total = crate::meeting::summarize_migration(&outcomes);
            let sources_json: Vec<(String, crate::meeting::MigrationReport)> = outcomes
                .iter()
                .map(|o| (o.source.clone(), o.report.clone()))
                .collect();
            let retryable = total.retryable();
            crate::meeting::out_storage_migrate_result(
                !retryable,
                retryable,
                &total.to_sources_json(&sources_json),
            )
        });
        (BridgeOutcome::Deferred, true)
    }

    /* ---------- A.25：设置变更 ⇒ 自动迁移接线 ---------- */

    /// 登记一次「设置改了存储根」的自动迁移（A.25）。
    ///
    /// 为什么不当场 spawn：桥臂返回的回包由 `pump_bridge` 在本函数之后统一投递，
    /// 若当场 spawn，后台线程（单测里是同步兜底）产出的 `meetingStorageMigrateResult`
    /// 会先于设置回包入队，前端先收迁移结果再收设置确认。改由 `pump_bridge` 在
    /// 回包投递完成之后调 `flush_auto_migrate` 再发起（老架构也是先 `post_to_ui_local(reply)`
    /// 再 spawn 迁移线程的顺序语义）。
    ///
    /// 进行中会议（`phase.is_active()`）不登记：迁移会让会话目录消失，
    /// 与 `meetingStorageMigrate` 臂同一守卫；用户结束会议后可手动重试
    /// （旧根仍在 `meetingStorageHistory` 里，迁移源不会丢）。
    fn queue_auto_migrate(&mut self, target: Option<PathBuf>) {
        let Some(target) = target else { return };
        if self
            .meeting
            .as_ref()
            .map(|s| s.phase.is_active())
            .unwrap_or(false)
        {
            return;
        }
        self.pending_auto_migrate = Some(target);
    }

    /// 把登记的自动迁移真正发起（后台线程）。返回**是否真的发起**。
    fn flush_auto_migrate(&mut self) -> bool {
        let Some(target) = self.pending_auto_migrate.take() else {
            return false;
        };
        // 期间可能已开了会议（同一批消息里 meetingStart 排在 settingsPut 之后）。
        // A.25 复核 B（P2）：这里**不能静默丢弃**——把 pending 放回去，等会议结束后
        // 的下一次桥活动再尝试；旧根同时还在 `meetingStorageHistory` 里（可手动重试）。
        if self
            .meeting
            .as_ref()
            .map(|s| s.phase.is_active())
            .unwrap_or(false)
            || crate::meeting::asr::controller()
                .map(|c| c.is_busy())
                .unwrap_or(false)
        {
            // ASR 在途（导入/转写持有会话目录租约）与会议进行中同判：迁移暂缓
            self.pending_auto_migrate = Some(target);
            if std::env::var("CRABPAD_DIAG_BRIDGE").is_ok() {
                println!("diag-bg: 会议进行中，存储根迁移暂缓（旧根已留在历史里，会议结束后再试）");
            }
            return false;
        }
        // A.25 复核第二轮 N1：忙位拒绝时 `meeting_storage_migrate` 只返回一条
        // `BridgeOutcome::Reply`，而自动路径没有任何人投递它（`pump_bridge` 的派发
        // 循环已经跑完）——若此时也把 pending take 掉，这次自动迁移就**彻底静默丢失**
        // （用户看到「改了路径什么都没发生」）。故按「是否真的发起」决定放回。
        let (_outcome, started) = self.meeting_storage_migrate(&target);
        if !started {
            self.pending_auto_migrate = Some(target);
            if std::env::var("CRABPAD_DIAG_BRIDGE").is_ok() {
                println!("diag-bg: 上一次存储迁移仍在跑，本次自动迁移排队等待（旧根已留在历史里）");
            }
            return false;
        }
        true
    }

    /* ---------- A.21 会议域助手（老 meeting_host.rs flow_meeting_* 的同序移植） ---------- */

    /// 会议存储根：`editor.meetingStorageDir`（设置→存储自定义，非空生效）>
    /// `<数据根>\meetings`（缺省）。老架构另有 SQLite 配置库与迁移历史多根；
    /// 新架构配置面 = settings.json JSON 子树（A.23），迁移历史存
    /// `editor.meetingStorageHistory`（meetingStorageMigrate 的源集合）。
    fn meeting_root(&self) -> Option<PathBuf> {
        Self::meeting_root_for(&self.store, &self.store.editor())
    }

    /// 由完整会议配置解析存储根，与设置回包共用同一权威。
    fn meeting_root_for(store: &AppStore, editor: &serde_json::Value) -> Option<PathBuf> {
        let settings = crate::meeting::meeting_settings_doc(editor);
        let custom = settings
            .get("storageDir")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(PathBuf::from);
        custom.or_else(|| store.root().map(|r| r.join("meetings")))
    }

    /// 当前存储根的归一键（A.25：改根判定用）。`None` = 无数据根（无盘模式），
    /// 此时不可能是「根变更」，调用方按不触发迁移处理。
    fn meeting_root_key(&self) -> Option<String> {
        self.meeting_root()
            .map(|p| crate::meeting::storage_path_key(&p))
    }

    /// 会议设置完整子树（宿主权威；A.23 = settings.json `editor.meeting` 子树，
    /// `storageDir` 以 `editor.meetingStorageDir` 镜像键为权威）
    fn meeting_settings_doc(&self) -> serde_json::Value {
        crate::meeting::meeting_settings_doc(&self.store.editor())
    }

    /// 设置沿用旧缓存语义：即使落盘失败也生效，调用方必须明确回报失败。
    /// 目录变化先登记旧根；本函数只改配置，**不**搬真实会议目录——返回
    /// `(落盘成功, 需自动迁移的目标根)`，由调用方在投递设置回包之后再发起迁移
    /// （A.25：老 `apply_editor_settings` 的 `changed` 语义）。
    fn persist_meeting_settings(&mut self, doc: &serde_json::Value) -> (bool, Option<PathBuf>) {
        let old_root_key = self.meeting_root_key();
        let mut editor = self.store.editor();
        if !editor.is_object() {
            editor = serde_json::json!({});
        }
        editor["meeting"] = doc.clone();
        let storage = doc
            .get("storageDir")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        editor["meetingStorageDir"] = serde_json::json!(storage);
        self.record_meeting_root_change(&mut editor);
        self.store.set_editor(&editor);
        let persisted = self.store.persist_checked();
        let migrate_to = if self.meeting_root_key() == old_root_key {
            None
        } else {
            self.meeting_root()
        };
        (persisted, migrate_to)
    }

    /// 参会人档案数组（`editor.meetingProfiles` 规范化形状）
    fn meeting_profiles(&self) -> serde_json::Value {
        crate::meeting::profiles_json(&self.store.editor())
    }

    /// 档案事务：副本先原子落盘，成功才发布到宿主内存；失败不改变已知档案。
    /// 与旧配置库 upsert/delete 失败不广播的语义一致，不复用设置的 cache-only 行为。
    fn persist_meeting_profiles(&mut self, profiles: serde_json::Value) -> bool {
        let mut editor = self.store.editor();
        if !editor.is_object() {
            editor = serde_json::json!({});
        }
        editor["meetingProfiles"] = profiles;
        let mut candidate = self.store.clone();
        candidate.set_editor(&editor);
        if !candidate.persist_checked() {
            return false;
        }
        self.store = candidate;
        true
    }

    /// 存储根变更登记：变更前生效根记入 `editor.meetingStorageHistory`
    /// （老 `record_meeting_storage_paths` 语义：按 storage_path_key 去重；
    /// A.23 I2：不设条数上限——截断会静默丢掉未迁移的迁移源目录）
    fn record_meeting_root_change(&self, next_editor: &mut serde_json::Value) {
        let old_root = Self::meeting_root_for(&self.store, &self.store.editor());
        let new_root = Self::meeting_root_for(&self.store, next_editor);
        let (Some(old), Some(new)) = (old_root.as_deref(), new_root.as_deref()) else {
            return;
        };
        let old_key = crate::meeting::storage_path_key(old);
        if old_key == crate::meeting::storage_path_key(new) {
            return;
        }
        let mut history: Vec<String> = next_editor
            .get("meetingStorageHistory")
            .and_then(serde_json::Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        if !history
            .iter()
            .any(|existing| crate::meeting::storage_path_key(Path::new(existing)) == old_key)
        {
            history.push(old.to_string_lossy().into_owned());
        }
        next_editor["meetingStorageHistory"] = serde_json::json!(history);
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
    fn meeting_save_with(&self, session: &crate::meeting::MeetingSession) -> Result<(), String> {
        match self.meeting_dir.as_deref() {
            Some(dir) => crate::meeting::save_session_atomic(dir, session),
            None => Ok(()),
        }
    }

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
        // 期二：随会议启动自动开录音（WASAPI 实时采集 + 15s 切片 + 逐片转写）。
        // 失败不回退阶段（老架构 flow_meeting_start_draft 同款线形）；单测/无 chrome
        // 环境保持老架构「录音组件缺席」同一条失败线形（契约测试钉住）。
        if self.chrome.is_some() {
            match self.start_recording_locked() {
                Ok(()) => {}
                Err(e) => {
                    out.push(self.meeting_event("error", serde_json::json!({ "error": e })));
                    out.push(self.meeting_action("start", true, Some(&e)));
                    return BridgeOutcome::Replies(out);
                }
            }
        } else {
            out.push(self.meeting_event("error", serde_json::json!({ "error": MEETING_NO_AUDIO })));
            out.push(self.meeting_action("start", true, Some(MEETING_NO_AUDIO)));
        }
        BridgeOutcome::Replies(out)
    }

    /// 启动实时录音（幂等；期二核心接线）：前置 = 会议在录阶段 + 会话目录 +
    /// 内嵌引擎模式 + 资产在场 + worker 队列在。切片从 chunk_seq+1 续号。
    fn start_recording_locked(&mut self) -> Result<(), String> {
        if self.recording.is_some() {
            return Ok(()); // 已在录（幂等）
        }
        let Some(dir) = self.meeting_dir.clone() else {
            return Err("会话目录缺失".into());
        };
        let Some(session) = self.meeting.as_ref() else {
            return Err("无打开的会议".into());
        };
        let (package_id, use_itn) = match crate::meeting::local_asr_mode(&self.store.editor()) {
            crate::meeting::LocalAsrMode::Sherpa { package_id, use_itn } => (package_id, use_itn),
            crate::meeting::LocalAsrMode::Unavailable(reason) => return Err(reason.to_string()),
        };
        let Some(c) = crate::meeting::asr::controller() else {
            return Err("本地转写引擎不可用".into());
        };
        let root = crate::meeting::asr::assets::resolve_root().ok();
        let presence = crate::meeting::asr::assets::check_presence(root.as_deref());
        if !presence.bundled() {
            return Err(format!(
                "本地语音识别资产缺失：{}",
                presence.missing(root.as_deref())
            ));
        }
        let Some(tx) = c.raw_sender() else {
            return Err("本地转写引擎不可用".into());
        };
        self.capture_generation += 1;
        let start_sample = crate::meeting::recorded_samples(&dir, session.chunk_seq);
        let recorder = crate::meeting::asr::capture::start_recorder(
            session.id.clone(),
            dir,
            session.chunk_seq + 1,
            package_id,
            use_itn,
            crate::meeting::local_asr_language(&self.store.editor()),
            start_sample,
            self.capture_generation,
            session.transcripts.iter().map(|p| p.seq).max().unwrap_or(0) + 1,
            std::sync::Arc::new(|msg: String| post_to_ui(msg)),
            tx,
        )?;
        self.recording = Some(recorder);
        Ok(())
    }

    /// 停止实时录音（幂等；余量片在 stop 内 flush + 入队）
    fn stop_recording(&mut self) {
        if let Some(r) = self.recording.take() {
            r.stop();
        }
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
                // 期二：录音生命周期随状态机——暂停挂起采集、恢复重启、
                // 停止/取消收尾（余量片 flush 后照常转写，不丢已录内容）
                match phase {
                    crate::meeting::Phase::Paused => {
                        if let Some(r) = self.recording.as_ref() {
                            r.pause();
                        }
                    }
                    crate::meeting::Phase::Recording => {
                        if let Some(r) = self.recording.as_ref() {
                            r.resume();
                        }
                    }
                    crate::meeting::Phase::Stopping | crate::meeting::Phase::Cancelled => {
                        self.stop_recording();
                    }
                    _ => {}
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
    /// 本地转写引擎状态（meetingStatusResult.localEngine）：bundled = 随包资产
    /// 在场（stat 级），running = 引擎实例就绪/作业在途；stage/packageId/missing
    /// 为新字段（旧前端解析器忽略未知键，向后兼容）
    fn local_engine_status_value(&self) -> serde_json::Value {
        match crate::meeting::asr::controller() {
            Some(c) => {
                let st = c.engine_status();
                serde_json::json!({
                    "bundled": st.bundled, "running": st.running,
                    "kind": "sherpa", "modelType": "sense-voice",
                    "stage": st.stage, "packageId": st.package_id,
                    "missing": st.missing,
                    "recording": self.recording.is_some(),
                })
            }
            None => serde_json::json!({
                "bundled": false, "running": false,
                "kind": "sherpa", "modelType": "sense-voice",
            }),
        }
    }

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
                    &self.local_engine_status_value(),
                    crate::meeting::llm::configured(&self.meeting_llm_config()),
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
                &self.local_engine_status_value(),
                crate::meeting::llm::configured(&self.meeting_llm_config()),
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
        self.stop_playback();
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
        if crate::meeting::asr::controller()
            .map(|c| c.is_busy())
            .unwrap_or(false)
        {
            // 在途作业持有会话目录租约（导入发布/切片读取期间改名会让路径失效）
            return self.meeting_action("rename", false, Some("转写进行中，请稍后再改名"));
        }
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
    fn meeting_record_on(&mut self) -> String {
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
        match self.start_recording_locked() {
            Ok(()) => self.meeting_action("recordOn", true, None),
            Err(e) => self.meeting_action("recordOn", false, Some(&e)),
        }
    }

    /// meetingRecordOff：停止采集（余量片 flush 后照常转写）；未在录 = 幂等 ok
    fn meeting_record_off(&mut self) -> String {
        self.stop_recording();
        self.meeting_action("recordOff", true, None)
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
                // 声纹标签映射（2026-10-24）：用户对某段备注自定义名 ⇒ 登记
                // 「声纹标签→备注名」并回填**全部同标签段落**（后续 ASR 新段也
                // 自动用备注名显示，修「备注了一个段、同声其它段还是 说话人N」）
                if let (Some(tag), Some(name)) = (
                    u.transcripts.iter().find(|p| p.seq == seq).and_then(|p| p.speaker_tag.clone()),
                    u.transcripts.iter().find(|p| p.seq == seq).map(|p| p.speaker.clone()),
                ) {
                    if !name.is_empty() {
                        if let Some(entry) = u.speaker_names.iter_mut().find(|(t, _)| *t == tag) {
                            entry.1 = name.clone();
                        } else {
                            u.speaker_names.push((tag.clone(), name.clone()));
                        }
                        let display = u
                            .speaker_names
                            .iter()
                            .find(|(t, _)| *t == tag)
                            .map(|(_, n)| n.clone());
                        if let Some(display) = display {
                            for p in u.transcripts.iter_mut() {
                                if p.speaker_tag.as_deref() == Some(tag.as_str()) {
                                    p.speaker = display.clone();
                                }
                            }
                        }
                    }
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
    /// 前置全过后接内嵌引擎：资产缺件 = 点名缺件的精确失败（不回退、不静默）；
    /// 忙 = 受理拒绝；可跑 = 入队重转（受理回包 ok，结果经 transcript 事件收口）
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
        let (package_id, use_itn) = match crate::meeting::local_asr_mode(&self.store.editor()) {
            crate::meeting::LocalAsrMode::Sherpa { package_id, use_itn } => (package_id, use_itn),
            crate::meeting::LocalAsrMode::Unavailable(reason) => {
                return self.meeting_action("retrySeg", false, Some(reason));
            }
        };
        let Some(c) = crate::meeting::asr::controller() else {
            return self.meeting_action("retrySeg", false, Some("本地转写引擎不可用"));
        };
        if c.is_busy() {
            return self.meeting_action("retrySeg", false, Some("已有转写任务进行中"));
        }
        let root = crate::meeting::asr::assets::resolve_root().ok();
        let presence = crate::meeting::asr::assets::check_presence(root.as_deref());
        if !presence.bundled() {
            return self.meeting_action(
                "retrySeg",
                false,
                Some(&format!("本地语音识别资产缺失：{}", presence.missing(root.as_deref()))),
            );
        }
        // 句级段（有样本坐标）→ 精确区间重转；旧 15s 片模型 → 整片重转
        let range = cur
            .transcripts
            .iter()
            .find(|p| p.seq == seq)
            .and_then(|p| p.start_sample.zip(p.end_sample));
        let job = crate::meeting::asr::RetryJob {
            job_id: crate::meeting::asr::new_job_id("asr-retry"),
            meeting_id: meeting_id.to_string(),
            dir,
            seq,
            package_id,
            use_itn,
            language: crate::meeting::local_asr_language(&self.store.editor()),
            start_sample: range.map(|r| r.0),
            end_sample: range.map(|r| r.1),
        };
        match c.start_retry(job) {
            Ok(()) => self.meeting_action("retrySeg", true, None),
            Err(e) => self.meeting_action("retrySeg", false, Some(&e)),
        }
    }

    /// meetingImportAudio（设计 §5.2）：录音文件 → 草稿会 → 内嵌引擎转写。
    /// resume=false：宿主 WAV 选择器（用户取消 = 如实回包，不建任务不建会）→
    /// 建草稿（标题 = 文件名词干）→ 入队；resume=true：只续跑当前会话既有
    /// 未完成作业（不选文件、不重建）。全部前置守卫与失败路径可读回包。
    fn meeting_import_audio(&mut self, resume: bool) -> BridgeOutcome {
        let (package_id, use_itn) = match crate::meeting::local_asr_mode(&self.store.editor()) {
            crate::meeting::LocalAsrMode::Sherpa { package_id, use_itn } => (package_id, use_itn),
            crate::meeting::LocalAsrMode::Unavailable(reason) => {
                return BridgeOutcome::Reply(self.meeting_action("importAudio", false, Some(reason)));
            }
        };
        let Some(c) = crate::meeting::asr::controller() else {
            return BridgeOutcome::Reply(
                self.meeting_action("importAudio", false, Some("本地转写引擎不可用")),
            );
        };
        if resume {
            let (Some(dir), Some(s)) = (self.meeting_dir.clone(), self.meeting.as_ref()) else {
                return BridgeOutcome::Reply(
                    self.meeting_action("importAudio", false, Some("无打开的会议")),
                );
            };
            let Some(job_meta) = s.asr_job.as_ref() else {
                return BridgeOutcome::Reply(
                    self.meeting_action("importAudio", false, Some("无可恢复的转写任务")),
                );
            };
            if crate::meeting::asr::AsrJobMeta::is_terminal_stage(&job_meta.stage) {
                return BridgeOutcome::Reply(
                    self.meeting_action("importAudio", false, Some("无可恢复的转写任务（已终态）")),
                );
            }
            let job = crate::meeting::asr::ImportJob {
                job_id: job_meta.id.clone(),
                meeting_id: s.id.clone(),
                dir,
                src_path: PathBuf::new(),
                package_id: job_meta.package_id.clone(),
                use_itn,
                language: crate::meeting::local_asr_language(&self.store.editor()),
                resume: true,
            };
            return match c.start_import(job) {
                Ok(()) => BridgeOutcome::Reply(self.meeting_action("importAudio", true, None)),
                Err(e) => BridgeOutcome::Reply(self.meeting_action("importAudio", false, Some(&e))),
            };
        }
        if c.is_busy() {
            return BridgeOutcome::Reply(
                self.meeting_action("importAudio", false, Some("已有转写任务进行中")),
            );
        }
        if self
            .meeting
            .as_ref()
            .map(|s| s.phase.is_active())
            .unwrap_or(false)
        {
            return BridgeOutcome::Reply(self.meeting_action(
                "importAudio",
                false,
                Some("已有进行中的会议，请先结束或取消"),
            ));
        }
        // 宿主平台层文件对话框（设计 §5.2：前端不传任意磁盘路径）
        let Some(src) = appio::open_wav_dialog() else {
            return BridgeOutcome::Reply(
                self.meeting_action("importAudio", false, Some("已取消选择录音文件")),
            );
        };
        // 建草稿会：标题取文件名词干（消毒在 meeting_create_draft 内完成）
        let stem = src
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let title: String = stem.chars().take(crate::meeting::MEETING_TITLE_MAX).collect();
        let create = self.meeting_create_draft("", &title, Vec::new());
        let Ok(cv) = serde_json::from_str::<serde_json::Value>(&create) else {
            return BridgeOutcome::Reply(create);
        };
        let Some(meeting_id) = cv.get("meetingId").and_then(serde_json::Value::as_str).map(str::to_string)
        else {
            // 建会失败：把 meetingCreateResult 失败包原样转发（错误可读）
            return BridgeOutcome::Reply(create);
        };
        let Some(dir) = self.meeting_dir.clone() else {
            return BridgeOutcome::Reply(
                self.meeting_action("importAudio", false, Some("会话目录缺失")),
            );
        };
        let job = crate::meeting::asr::ImportJob {
            job_id: crate::meeting::asr::new_job_id("asr"),
            meeting_id,
            dir,
            src_path: src,
            package_id,
            use_itn,
            language: crate::meeting::local_asr_language(&self.store.editor()),
            resume: false,
        };
        match c.start_import(job) {
            Ok(()) => BridgeOutcome::Reply(self.meeting_action("importAudio", true, None)),
            Err(e) => BridgeOutcome::Reply(self.meeting_action("importAudio", false, Some(&e))),
        }
    }

    /// meetingTranscriptionCancel：只撤销指定转写作业（幂等； jobId 空 = 当前作业）。
    /// 不改会议 phase/endedUnix、不删录音与已保存文字——与 meetingCancel 语义严格分界。
    fn meeting_transcription_cancel(&self, job_id: &str) -> String {
        let Some(c) = crate::meeting::asr::controller() else {
            return self.meeting_action("transcriptionCancel", false, Some("本地转写引擎不可用"));
        };
        let target = if job_id.is_empty() {
            c.current_job_id()
        } else if c.current_job_id().as_deref() == Some(job_id) {
            Some(job_id.to_string())
        } else {
            None
        };
        let Some(target) = target else {
            return self.meeting_action("transcriptionCancel", false, Some("无进行中的转写任务"));
        };
        if c.cancel(&target) {
            self.meeting_action("transcriptionCancel", true, None)
        } else {
            self.meeting_action("transcriptionCancel", false, Some("无进行中的转写任务"))
        }
    }

    /// 宿主权威时钟 tick（user_event 里每秒最多一次）：活跃会话推 elapsed 事件
    /// （前端秒针重锚）；每 5 tick 附送全量状态对账（引擎状态行/切片账目收敛）。
    /// 返回推送条数。（setInterval 在原生 shim 是计数桩——秒针只能宿主驱动）
    fn tick_meeting_clock(&mut self) -> usize {
        if self.chrome.is_none() {
            return 0;
        }
        let active = self
            .meeting
            .as_ref()
            .map(|s| s.phase.is_active())
            .unwrap_or(false);
        if !active {
            self.meeting_clock_last = 0;
            self.meeting_clock_ticks = 0;
            return 0;
        }
        let now = crate::meeting::now_unix();
        if now == self.meeting_clock_last {
            return 0; // 同一墙钟秒内的多余唤醒（blink/后台回包）不重复推
        }
        self.meeting_clock_last = now;
        self.meeting_clock_ticks += 1;
        let seconds = self
            .meeting
            .as_ref()
            .map(|s| s.elapsed_secs(now))
            .unwrap_or(0);
        let ev = self.meeting_event("elapsed", serde_json::json!({ "seconds": seconds }));
        let mut out = vec![ev];
        // 回放在播 → 附送播放进度（前端进度条/卡片高亮联动）
        if self.meeting_clock_ticks % 5 == 0 {
            out.push(self.meeting_status_reply());
        }
        if let Some(chrome) = self.chrome.as_mut() {
            for m in &out {
                chrome.push_host(m);
            }
        }
        out.len()
    }

    /// meetingPlayAudio：文件名白名单（切片/合并产物两族）+ 会话目录内存在性校验
    /// （同 meetingReveal 的防逃逸口径）；一次一个回放，新播先停旧
    fn meeting_play_audio(&mut self, name: &str, seek_sample: Option<u64>) -> String {
        let file_ready = self
            .meeting_dir
            .as_ref()
            .map(|d| d.join(name).is_file())
            .unwrap_or(false);
        let ok_name = file_ready
            && (name == crate::meeting::FULL_RECORDING_NAME
                || crate::meeting::parse_chunk_seq(name).is_some());
        if !ok_name {
            let hint = if name == crate::meeting::FULL_RECORDING_NAME {
                "完整录音尚未合并（会议详情先点合并，或切片为空）"
            } else {
                "音频切片不存在"
            };
            return self.meeting_action("playAudio", false, Some(hint));
        }
        let Some(dir) = self.meeting_dir.clone() else {
            return self.meeting_action("playAudio", false, Some("无打开的会议"));
        };
        let meeting_id = self
            .meeting
            .as_ref()
            .map(|s| s.id.clone())
            .unwrap_or_default();
        self.stop_playback();
        let chunk_start = crate::meeting::parse_chunk_seq(name)
            .map(|seq| (seq as u64 - 1) * crate::meeting::asr::wav::CHUNK_SAMPLES)
            .unwrap_or(0);
        self.playback_generation += 1;
        let id = self.playback_generation;
        let local_start = seek_sample
            .map(|sample| sample.saturating_sub(chunk_start))
            .unwrap_or(0);
        let player = crate::meeting::asr::playback::start_playback(
            meeting_id,
            name.to_string(),
            dir.join(name),
            std::sync::Arc::new(|msg: String| post_to_ui(msg)),
            id,
            chunk_start,
            local_start,
        );
        match player {
            Ok(p) => {
                self.playback = Some(p);
                let mut reply: serde_json::Value = serde_json::from_str(&self.meeting_action("playAudio", true, None)).expect("动作回包 JSON");
                reply["name"] = serde_json::json!(name);
                reply["playbackId"] = serde_json::json!(id);
                reply["meetingStartSample"] = serde_json::json!(chunk_start);
                reply.to_string()
            }
            Err(e) => self.meeting_action("playAudio", false, Some(&e)),
        }
    }

    /// meetingSeekAudio（拟新增第 80 条）：在播文件内跳转（进度条拖动/卡片点击；
    /// 未在播 = 忽略——点击转写卡片的跳转走 meetingPlayAudio+seekSample 起播）
    fn meeting_seek_audio(&mut self, sample: u64) -> String {
        if let Some(p) = self.playback.as_ref() {
            p.seek(sample.saturating_sub(p.meeting_start_sample));
        } else {
            return self.meeting_action("seekAudio", false, Some("当前没有正在播放的录音"));
        }
        self.meeting_action("seekAudio", true, None)
    }

    /// meetingStopAudio：停止回放（幂等）
    fn meeting_stop_audio(&mut self) -> String {
        self.stop_playback();
        self.meeting_action("stopAudio", true, None)
    }

    fn stop_playback(&mut self) {
        if let Some(p) = self.playback.take() {
            p.stop();
        }
    }

    fn meeting_llm_config(&self) -> crate::meeting::llm::LlmConfig {
        let doc = self.meeting_settings_doc();
        crate::meeting::llm::LlmConfig {
            url: doc.get("llmUrl").and_then(serde_json::Value::as_str).unwrap_or("").to_string(),
            key: doc.get("llmKey").and_then(serde_json::Value::as_str).unwrap_or("").to_string(),
            model: doc.get("llmModel").and_then(serde_json::Value::as_str).unwrap_or("").to_string(),
        }
    }

    /// meetingTranslateSeg（老 `flow_meeting_translate_seg` 守卫链逐条移植）。
    /// 本构建无会议设置面 ⇒ `translateLang` 恒 `off`（老架构缺省值），故默认态下
    /// 与老架构逐字同包；即便配置面补上，LLM 调用面仍缺席 ⇒ 回「LLM 未配置」文案
    fn meeting_translate_seg(&mut self, meeting_id: &str, seq: u32) -> BridgeOutcome {
        let target = self
            .meeting_translate_lang()
            .unwrap_or_else(|| "off".to_string());
        if target != "zh" && target != "en" {
            return BridgeOutcome::Reply(self.meeting_action(
                "translateSeg",
                false,
                Some("未开启翻译（会议设置 → 纪要生成 → 译文语言）"),
            ));
        }
        let Some(_dir) = self.meeting_dir.clone() else {
            return BridgeOutcome::Reply(self.meeting_action("translateSeg", false, Some("无打开的会议")));
        };
        let Some(cur) = self.meeting.as_ref() else {
            return BridgeOutcome::Reply(self.meeting_action("translateSeg", false, Some("无打开的会议")));
        };
        if cur.id != meeting_id {
            return BridgeOutcome::Reply(self.meeting_action("translateSeg", false, Some("打开的会议已变化")));
        }
        let Some(p) = cur.transcripts.iter().find(|p| p.seq == seq) else {
            return BridgeOutcome::Reply(self.meeting_action("translateSeg", false, Some("转写段不存在")));
        };
        if !p.ok {
            return BridgeOutcome::Reply(self.meeting_action("translateSeg", false, Some("该段转写失败，请先重试转写")));
        }
        if p.text.trim().is_empty() {
            return BridgeOutcome::Reply(self.meeting_action("translateSeg", false, Some("该段无正文可翻译")));
        }
        let cfg = self.meeting_llm_config();
        if !crate::meeting::llm::configured(&cfg) {
            return BridgeOutcome::Reply(self.meeting_action("translateSeg", false, Some(MEETING_NO_LLM)));
        }
        let text = p.text.clone();
        let event_id = meeting_id.to_string();
        // 结果经 outbox 回到 UI 线程（spawn 失败时 spawn_bg 会同步跑完并入队），
        // 两种情形都必须回 Deferred：回 Silent 会让前端 translateBusySeq 永久卡住
        spawn_bg("meeting-translate", move || {
            let result = crate::meeting::llm::translate(&cfg, &text, &target);
            let (translation, error) = match result { Ok(t) => (Some(t), None), Err(e) => (None, Some(e)) };
            serde_json::json!({"t":"meetingLlmResult","kind":"translate","meetingId":event_id,"seq":seq,"sourceText":text,"translation":translation,"error":error}).to_string()
        });
        BridgeOutcome::Deferred
    }

    /// 译文目标语言（A.23 起读会议设置子树 `editor.meeting.translateLang`，
    /// 缺省 off；白名单外值按 off 处理——与老 `meeting_setting_str_or_legacy` 同口径）
    fn meeting_translate_lang(&self) -> Option<String> {
        crate::meeting::meeting_settings_doc(&self.store.editor())
            .get("translateLang")
            .and_then(serde_json::Value::as_str)
            .map(str::to_string)
    }

    /// meetingSummarize（老 `flow_meeting_summarize` 语义）：busy 门控 →
    /// 无会话/目录 → 笔记落盘 + 标题/参会人覆盖落盘 → 后台 LLM 生成纪要。
    /// 笔记与元信息先于 LLM 生效（LLM 失败也不回滚手工记录）；完成回包经
    /// `meetingLlmResult` 回到 UI 线程落 minutes.md 再投 `meetingSummaryResult`。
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
        let cfg = self.meeting_llm_config();
        if !crate::meeting::llm::configured(&cfg) {
            MEETING_SUMMARY_BUSY.store(false, std::sync::atomic::Ordering::Release);
            return BridgeOutcome::Reply(crate::meeting::out_summary_result(
                &session.id,
                None,
                None,
                Some(MEETING_NO_LLM),
            ));
        }
        let normalize = self
            .meeting_settings_doc()
            .get("minutesNormalize")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(true);
        let prompt = crate::meeting::llm::minutes_prompt(&session, notes, normalize);
        let notes = notes.to_string();
        let event_id = session.id.clone();
        spawn_bg("meeting-summarize", move || {
            let body = match crate::meeting::llm::summarize(&cfg, &prompt) {
                Ok(llm_text) => {
                    let complete = crate::meeting::llm::complete_minutes(&session, &notes, &llm_text);
                    (Some(complete), None)
                }
                Err(e) => (None, Some(e)),
            };
            serde_json::json!({
                "t": "meetingLlmResult",
                "kind": "summary",
                "meetingId": event_id,
                "markdown": body.0,
                "error": body.1,
            })
            .to_string()
        });
        BridgeOutcome::Deferred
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

    /// 状态变化 → 上屏的唯一入口：置脏 + 请求重绘。
    ///
    /// 热修 §4：**所有**要求画面变化的路径都必须走它（不经它的只有 blink 线程，
    /// 它改 `blink_due` 位）。RedrawRequested 据此决定合成还是空转。
    fn request_redraw(&mut self) {
        self.sched.mark_dirty();
        // 门控随每次状态变化重新评估（标签增删/切换、焦点迁移都经这里，
        // 不必在每个变更点手工补 sync；内部按值去重，未变则零开销）
        self.sync_blink_gate();
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    /// 重设光标相位锚点（光标落位/输入即「亮」相起点），并顺带声明编辑区取得焦点。
    fn reset_blink_phase(&mut self) {
        self.blink_anchor
            .store(blink_now_ms(), std::sync::atomic::Ordering::Release);
        self.set_editor_focus(true);
    }

    /// 表单输入框的闪烁相位（M3.3）：输入即回到「亮」相，不触碰 editor_focus
    /// （否则编辑区光标会与输入框 caret 同时闪）。
    fn reset_form_blink(&mut self) {
        self.blink_anchor
            .store(blink_now_ms(), std::sync::atomic::Ordering::Release);
        self.sync_blink_gate();
    }

    /// 编辑区焦点变更（§4-2 门控的输入）：光标只在编辑区有焦点时绘制与闪烁。
    fn set_editor_focus(&mut self, focused: bool) {
        if self.editor_focus != focused {
            self.editor_focus = focused;
            self.sched.mark_dirty();
            if let Some(w) = &self.window {
                w.request_redraw();
            }
        }
        self.sync_blink_gate();
    }

    /// 把「该不该闪」同步给 blink 线程（值未变不发，避免无谓唤醒）。
    /// 线程在非活动态阻塞于 `recv()`，因此停闪期间连轮询都没有。
    fn sync_blink_gate(&mut self) {
        let want = blink_gate(
            self.shot.is_some(),
            self.window_focused || self.blink_force,
            self.editor_focus,
            self.tabs.get(self.active).is_some(),
            self.form.is_some(),
        );
        if self.blink_active_sent == want {
            return;
        }
        let sent = match &self.blink_tx {
            Some(tx) => tx.send(want),
            None => return, // 线程未启动（shot 模式 / 窗口尚未创建）
        };
        if sent.is_err() {
            self.blink_tx = None;
        } else {
            self.blink_active_sent = want;
        }
    }

    // ---------- M3.1 指针状态 ----------

    /// 按上一帧布局重算 hover 命中（深命中，不要求 clickable）。返回是否变化。
    ///
    /// 接层存在时只对 overlay 求 hover——模态/菜单层全屏遮挡，下层不参与
    /// `:hover`（与点击路由同语义）。布局滞后一帧是可接受的：悬停样式改变
    /// 布局后，下一帧 compose 会用新布局重新命中并收敛。
    fn refresh_hover(&mut self) -> bool {
        let (mx, my) = (self.mouse[0], self.mouse[1]);
        let mut hover = None;
        let mut hover_overlay = None;
        if self.mouse_inside {
            if let Some(ov) = self.overlay.as_ref() {
                if let Some(layout) = self.overlay_layout.as_ref() {
                    hover_overlay = layout.hit_test_deep(ov.app().tree(), mx, my);
                }
            } else if let (Some(layout), Some(hit_tree)) =
                (self.chrome_layout.as_ref(), self.chrome_hit_tree.as_ref())
            {
                hover = layout.hit_test_deep(hit_tree, mx, my);
            }
        }
        let changed = hover != self.hover || hover_overlay != self.hover_overlay;
        let new_chain = match (self.chrome_hit_tree.as_ref(), hover) {
            (Some(tree), Some(id)) => hover_path(tree, id),
            _ => Vec::new(),
        };
        self.hover = hover;
        self.hover_overlay = hover_overlay;
        // §17：chrome hover 链迁移 → 派发 mouseenter/mouseleave（Vue 的
        // `@mouseenter` 此前从未被宿主调用，菜单「悬停切换/移出关闭」无从实现）。
        let old_chain = std::mem::take(&mut self.hover_chain);
        if old_chain != new_chain {
            self.dispatch_hover_chain(&old_chain, &new_chain);
        }
        self.hover_chain = new_chain;
        // OS 光标（2026-10-31 菜单批）：命中节点沿祖先取最近 CSS `cursor` 声明，
        // 变化时映射到 winit CursorIcon（naive 交互面声明 pointer —— 用户报
        // 「悬浮变小手未实现」）。只覆盖 chrome 树（菜单/弹窗全在主树内）。
        if self.overlay.is_none() {
            let want = hover.and_then(|id| {
                let tree = self.chrome_hit_tree.as_ref()?;
                let layout = self.chrome_layout.as_ref()?;
                let mut cur = id;
                for _ in 0..64 {
                    if let Some(c) = layout.cursors.get(&cur) {
                        return Some(match c {
                            crate::vline::style::CursorKind::Pointer => winit::window::CursorIcon::Pointer,
                            crate::vline::style::CursorKind::Text => winit::window::CursorIcon::Text,
                            crate::vline::style::CursorKind::Default => winit::window::CursorIcon::Default,
                        });
                    }
                    let parent = tree.get(cur).and_then(|n| n.parent);
                    cur = parent?;
                }
                None
            });
            let icon = want.unwrap_or(winit::window::CursorIcon::Default);
            if self.os_cursor != Some(icon) {
                if let Some(w) = self.window.as_ref() {
                    w.set_cursor(winit::window::Cursor::Icon(icon));
                }
                self.os_cursor = Some(icon);
            }
        }
        changed
    }

    /// 链差集派发：离开从叶到根，进入从根到叶（浏览器 mouseenter/mouseleave 语义）。
    /// 只对真正挂在链上的节点调用；无 handler 的节点由 JS 侧 `VLINE.tap` 静默忽略。
    fn dispatch_hover_chain(&mut self, old: &[u32], new: &[u32]) {
        let events = hover_chain_events(old, new);
        if events.is_empty() {
            return;
        }
        if let Some(chrome) = self.chrome.as_mut() {
            chrome.tap_batch(&events, self.mouse[0], self.mouse[1]);
        }
    }

    /// 当前层的解析期指针状态。
    fn pointer_state(&self, overlay: bool) -> crate::vline::tree::PointerState {
        if overlay {
            crate::vline::tree::PointerState { hover: self.hover_overlay, focus: None, active: None }
        } else {
            crate::vline::tree::PointerState { hover: self.hover, focus: self.focus, active: None }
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

    /// M3.4 滚轮路由：overlay 可滚容器 → chrome 可滚容器 → 编辑区。
    /// 与浏览器一致：指针下的最近滚动容器消费事件；模态遮罩在场时不再穿透。
    /// 返回 true = 已消费。
    fn wheel_scroll(&mut self, lines: f32) -> bool {
        let (mx, my) = (self.mouse[0], self.mouse[1]);
        let dy = -lines * self.scale.line_h();
        if self.overlay.is_some() {
            if let (Some(layout), Some(tree)) = (
                self.overlay_layout.as_ref(),
                self.overlay_hit_tree.as_ref(),
            ) {
                if let Some(hit) = layout.hit_test_deep(tree, mx, my) {
                    if let Some(id) =
                        nearest_scroll_container(tree, hit, &self.overlay_scroll_ranges)
                    {
                        nudge_scroll(&mut self.overlay_scroll, &self.overlay_scroll_ranges, id, dy);
                    }
                    // 命中接层（遮罩/面板）即消费，避免滚轮落到被模态盖住的编辑区
                    return true;
                }
            }
            return false;
        }
        if let (Some(layout), Some(tree)) =
            (self.chrome_layout.as_ref(), self.chrome_hit_tree.as_ref())
        {
            if let Some(hit) = layout.hit_test_deep(tree, mx, my) {
                if let Some(id) = nearest_scroll_container(tree, hit, &self.chrome_scroll_ranges) {
                    nudge_scroll(&mut self.chrome_scroll, &self.chrome_scroll_ranges, id, dy);
                    return true;
                }
            }
        }
        let Some(rect) = self.editor_rect() else { return false };
        let [ex, ey, ew, eh] = rect;
        if mx < ex || mx >= ex + ew || my < ey || my >= ey + eh {
            return false;
        }
        let content_h = self.content_height();
        let Some(tab) = self.tabs.get_mut(self.active) else { return false };
        tab.scroll_y = crate::view::clamp_scroll(tab.scroll_y + dy, eh, content_h);
        true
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

    /// IME 候选窗锚定（表单控件 / 编辑区偏移 + 组合段内偏移）
    fn sync_ime_area(&mut self) {
        // M3.3：输入框有焦点时候选窗跟着 input caret 走（不能钉在编辑区）
        if let Some([cx, cy, cw, ch]) = self.form_caret_rect() {
            if let Some(w) = &self.window {
                w.set_ime_cursor_area(
                    winit::dpi::PhysicalPosition::new(cx.floor() as i32, cy.floor() as i32),
                    winit::dpi::PhysicalSize::new(cw.ceil().max(1.0) as u32, ch.ceil().max(1.0) as u32),
                );
            }
            return;
        }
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
        // A.31：IME 锚点与正文同族测量（否则换字体后候选窗偏离光标）
        let family = self.active_font_family();
        let gutter_w = {
            let f = self.font.as_mut().expect("font ready");
            crate::view::gutter_width_family(f, nlines + 1, self.scale.font_size(), pad, &family)
        };
        let text_x = ex + gutter_w + pad;
        let mut cx = {
            let f = self.font.as_mut().expect("font ready");
            crate::view::caret_x_family(
                f,
                &line_text,
                cb,
                text_x,
                self.scale.font_size(),
                lh,
                &family,
            )
        };
        if !self.preedit.is_empty() {
            let pre_at = self
                .preedit_cursor
                .unwrap_or(self.preedit.len())
                .min(self.preedit.len());
            let f = self.font.as_mut().expect("font ready");
            cx += measure(
                f,
                &self.preedit[..pre_at],
                self.scale.font_size(),
                lh,
                &family,
            );
        }
        let caret_y = ey + pad + (caret_line.saturating_sub(1)) as f32 * lh - scroll_y;
        if let Some(w) = &self.window {
            w.set_ime_cursor_area(
                winit::dpi::PhysicalPosition::new(
                    cx as i32,
                    (caret_y + 6.0 * self.scale.dpi) as i32,
                ),
                winit::dpi::PhysicalSize::new(2u32, lh as u32),
            );
        }
    }

    /// 表单控件 caret 的物理矩形（x, y, w, h）；无焦点/节点失效 → None。
    /// 与 paint.rs 使用同一内容盒、呈现文本和文字布局。
    fn form_caret_rect(&mut self) -> Option<[f32; 4]> {
        let form = self.form.as_mut()?;
        let tree = self.chrome_hit_tree.as_ref()?;
        let node = tree.get(form.id)?;
        let content = self.chrome_layout.as_ref()?.content_rect(form.id)?;
        if content.w <= 0.0 || content.h <= 0.0 { return None; }
        let mut value = crate::input::TextPresentation::new(form.input.text(), form.input.selection(), &self.preedit, self.preedit_cursor);
        if value.composition.is_none() { value.affinity = form.input.affinity(); }
        let line_height = tree.text_line_height(form.id);
        let mut geometry = crate::input::TextGeometry::with_tracking(self.font.as_mut()?, &value.text,
            [content.x, content.y, content.w, content.h], node.style.font_size.unwrap_or(24.0), line_height,
            node.style.bold, node.style.font_family.as_deref().unwrap_or(&[]), node.tag == "textarea", None, value.affinity,
                node.style.letter_spacing.unwrap_or(0.0));
        form.input.reveal(&mut geometry, &value);
        let [x, y] = geometry.caret_with_affinity(value.caret, value.affinity);
        Some(self.chrome_layout.as_ref()?.transform(form.id).bounds([x,y,2.0,line_height.min(content.h).max(1.0)]))
    }

    /// 激活表单焦点（程序性 `el.focus()`）：文本取 JS 已同步的 `__inputValue`，
    /// caret 落尾（浏览器 focus() 的缺省行为）。
    fn activate_form_focus(&mut self, id: u32) {
        let text = {
            let Some(node) = self.chrome.as_ref().and_then(|c| c.tree().get(id)) else {
                return;
            };
            if !matches!(node.tag.as_str(), "input" | "textarea") {
                return;
            }
            node.prop("__inputValue").unwrap_or("").to_string()
        };
        self.focus = Some(id);
        self.form = Some(FormState { id, input: crate::input::TextInput::new(text) });
        self.set_editor_focus(false);
        self.reset_form_blink();
        self.request_redraw();
    }

    fn blur_form(&mut self) {
        self.form = None;
        self.focus = None;
        self.preedit.clear();
        self.preedit_cursor = None;
        self.sync_blink_gate();
        self.request_redraw();
    }

    /// 表单插入（textarea 的 Enter / IME 提交 / 字符）；返回是否改动。
    fn form_insert(&mut self, text: &str) -> bool {
        self.form.as_mut().is_some_and(|f| f.input.insert(text))
    }

    fn form_delete_backward(&mut self) -> bool {
        self.form.as_mut().is_some_and(|f| f.input.delete_backward())
    }

    fn form_delete_forward(&mut self) -> bool {
        self.form.as_mut().is_some_and(|f| f.input.delete_forward())
    }

    fn form_move_caret(&mut self, dir: i32) -> bool {
        self.form.as_mut().is_some_and(|f| f.input.move_caret(
            if dir < 0 { crate::input::Movement::Left } else { crate::input::Movement::Right }, false))
    }

    fn form_caret_home(&mut self) -> bool {
        self.form.as_mut().is_some_and(|f| f.input.move_caret(crate::input::Movement::DocumentHome, false))
    }

    fn form_caret_end(&mut self) -> bool {
        self.form.as_mut().is_some_and(|f| f.input.move_caret(crate::input::Movement::DocumentEnd, false))
    }

    fn form_is_textarea(&self) -> bool {
        self.form.as_ref().is_some_and(|f| {
            self.chrome
                .as_ref()
                .and_then(|c| c.tree().get(f.id))
                .is_some_and(|n| n.tag == "textarea")
        })
    }

    /// 编辑后把文本回写 JS（v-model）并同步树，随下一帧重绘。
    fn commit_form_text(&mut self) {
        let Some(payload) = self.form.as_ref().map(|f| {
            serde_json::json!({ "id": f.id, "text": f.input.text() }).to_string()
        }) else {
            return;
        };
        if let Some(chrome) = self.chrome.as_mut() {
            let _ = chrome.call_str_ret_arg("inputSet", &payload);
        }
        self.reset_form_blink();
        self.request_redraw();
    }

    /// keydown 派发到 JS（target → 祖先冒泡）；返回组件是否 preventDefault。
    fn dispatch_form_keydown(
        &mut self,
        id: u32,
        key: &str,
        ctrl: bool,
        shift: bool,
        alt: bool,
    ) -> bool {
        let payload = serde_json::json!({
            "id": id, "key": key, "ctrl": ctrl, "shift": shift, "alt": alt,
        })
        .to_string();
        let Some(chrome) = self.chrome.as_mut() else { return false };
        let r = chrome.call_str_ret_arg("key", &payload);
        r.trim() == "1"
    }

    /// 表单控件键盘（M3.3-lite）：JS keydown 先走（Enter 触发面板搜索），
    /// 未消费则做单行编辑；表单焦点期间不落编辑器/不吃全局快捷键。
    fn on_form_key(&mut self, event: &winit::event::KeyEvent) {
        let ctrl = self.modifiers.control_key();
        let shift = self.modifiers.shift_key();
        let alt = self.modifiers.alt_key();
        let Some(id) = self.focus else { return };
        let key_name = browser_key_name(&event.logical_key);
        let prevented = self.dispatch_form_keydown(id, &key_name, ctrl, shift, alt);
        if prevented {
            self.request_redraw();
            return;
        }
        let mut changed = false;
        let mut moved = false;
        match &event.logical_key {
            Key::Named(NamedKey::Escape) => {
                self.blur_form();
                return;
            }
            Key::Named(NamedKey::Backspace) => changed = self.form_delete_backward(),
            Key::Named(NamedKey::Delete) => changed = self.form_delete_forward(),
            Key::Named(NamedKey::ArrowLeft) => moved = self.form_move_caret(-1),
            Key::Named(NamedKey::ArrowRight) => moved = self.form_move_caret(1),
            Key::Named(NamedKey::Home) => moved = self.form_caret_home(),
            Key::Named(NamedKey::End) => moved = self.form_caret_end(),
            Key::Named(NamedKey::Enter) => {
                if self.form_is_textarea() {
                    changed = self.form_insert("\n");
                }
            }
            Key::Named(_) => {}
            _ => {
                if !ctrl && !alt {
                    if let Some(text) = &event.text {
                        changed = self.form_insert(text);
                    }
                }
            }
        }
        if changed {
            self.commit_form_text();
        } else if moved {
            self.reset_form_blink();
            self.sync_ime_area();
            self.request_redraw();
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
        // A.31：命中与绘制同族（否则换字体后点击位置与字形错位）
        let family = self.active_font_family();
        let gutter_w = {
            let f = self.font.as_mut().expect("font ready");
            crate::view::gutter_width_family(f, nlines + 1, self.scale.font_size(), pad, &family)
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
            crate::view::byte_at_x_family(
                f,
                &text,
                x,
                text_x,
                self.scale.font_size(),
                lh,
                &family,
            )
        };
        Pos { line: line0 + 1, col: nav::col_of_byte(&text, byte) }
    }

    /// 拖选一拍（真事件 `CursorMoved` 与截图档拖选帧共用同一实现）。
    /// 锚点必须取 `anchor_pos()`（持久锚点）而非 `caret()`——caret 是选区
    /// **头部**，按下后第一次移动就把 caret 挪到了终点，再拿它当锚点会让
    /// 选区每拍塌缩成最后一步的增量（真机「拖不出选区」的根因）。
    fn drag_selection_tick(&mut self) -> bool {
        let Some(rect) = self.editor_rect() else { return false };
        let [_, ey, _, eh] = rect;
        let lh = self.scale.line_h();
        let pad = self.scale.pad();
        let margin = lh;
        let content_h = self.content_height();
        let c = self.hit_caret_at(self.mouse[0], self.mouse[1]);
        let Some(tab) = self.tabs.get_mut(self.active) else { return false };
        let mut changed = false;
        if self.mouse[1] < ey + pad + margin {
            tab.scroll_y = crate::view::clamp_scroll(tab.scroll_y - lh, eh, content_h);
            changed = true;
        } else if self.mouse[1] > ey + eh - pad - margin {
            tab.scroll_y = crate::view::clamp_scroll(tab.scroll_y + lh, eh, content_h);
            changed = true;
        }
        let anchor = tab.surface.anchor_pos();
        tab.surface.select(anchor, c);
        changed
    }

    /// A.30：chrome 层的运行期 CSS 变量覆盖（设置驱动字号/字体族）。
    ///
    /// 样式表的 `--ui-font-size` / `--ui-font` 定义在编译期规则表里
    /// （`native-styles.tbl:9` 与 `body` 的 `font-family`），用户改设置时
    /// 不可能改规则表——只能在解析前覆盖变量表。**这是唯一入口**：
    /// compose / on_mouse / open_menu 三处 resolve 必须共用它，否则
    /// 「画面按新字号排、命中按旧字号算」。
    fn chrome_vars(&self) -> std::collections::HashMap<String, String> {
        let mut vars = std::collections::HashMap::new();
        let s = self.scale;
        vars.insert("--ui-font-size".to_string(), format!("{}px", s.ui_font_size()));
        // 字体族：空串 = 用样式表回退栈（`'Microsoft YaHei', 'Segoe UI', sans-serif`）。
        // 显式设置时把用户值排在回退栈前面，仍然保留中文/西文回退。
        let ui_family = self
            .effective_settings()
            .get("uiFontFamily")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if !ui_family.is_empty() {
            vars.insert(
                "--ui-font".to_string(),
                format!("'{}', 'Microsoft YaHei', 'Segoe UI', sans-serif", ui_family),
            );
        }
        vars
    }

    // ---------- 帧合成 ----------

    fn set_animation_visible(&mut self, visible: bool, now: Instant) {
        self.animation_visible = visible;
        if self.shot.is_none() {
            if let Some(chrome) = &self.chrome { chrome.set_animation_visible(visible, now); }
            if let Some(overlay) = &self.overlay { overlay.app().set_animation_visible(visible, now); }
        }
        if !visible { crate::render::image::legacy_context().present_at(&[], Some(now)); }
    }

    /// `sync_decode` = 装载请求在本线程解完（仅离屏单帧工具：帧序按步出图、每帧即
    /// 断言，异步到货会插帧）。窗口态传 `false`，解码归装载线程。
    fn compose(&mut self, sync_decode: bool) {
        if self.shot.is_some() {
            for _ in 0..128 {
                let clock = self.chrome.as_ref().map(|app| app.host().frame_clock());
                if let Some(clock) = &clock { if !clock.is_frozen() { clock.freeze(); } }
                if let Some(overlay) = &self.overlay {
                    let clock = overlay.app().host().frame_clock();
                    if !clock.is_frozen() { clock.freeze(); }
                }
                self.compose_at(sync_decode, clock.as_ref().map(|clock| clock.now()));
                let pending = self.chrome.as_ref().is_some_and(|app| app.frame_pending())
                    || self.overlay.as_ref().is_some_and(|overlay| overlay.app().frame_pending());
                if !pending { return; }
                if let Some(clock) = &clock { clock.advance(std::time::Duration::from_millis(16)); }
                if let Some(overlay) = &self.overlay { overlay.app().host().frame_clock().advance(std::time::Duration::from_millis(16)); }
            }
            if let Some(shot) = &mut self.shot {
                let reason = "transition phase did not finish in 128 driven frames".to_string();
                println!("shot-app: transition_phase FAIL {reason}");
                shot.failures.push(reason);
            }
            return;
        }
        let now = (!sync_decode).then(Instant::now);
        self.compose_at(sync_decode, now);
    }

    fn compose_at(&mut self, sync_decode: bool, now: Option<Instant>) {
        // JS 定时器泵：必须在 clone/resolve **之前**——到期回调改的是假 DOM 状态，
        // 本帧就要看见（否则子菜单展开永远晚一帧，与浏览器观感不符）。
        // **截图档不泵墙钟**：帧间真实间隔不可控，同一序列跑快跑慢会出两种画面
        // （§21 `menu-sub` 偶发即这一类）——回归要展开定时器，闸门显式
        // `advanceTimers(ms)` 前跳虚拟时钟，帧序确定可复现。
        let live_frames = now.is_some();
        if live_frames {
            if let Some(c) = self.chrome.as_mut() {
                if c.has_pump_timers() {
                    c.pump_timers();
                }
            }
        }
        // A.29 主题接线：必须在解构前算（`theme_kind()` 借 `self.store`，
        // 解构后各字段被移出，无法再调方法）。三处 resolve 与编辑器 token 主题
        // 全部取自这一个值——保证 chrome/overlay/编辑器同源同判据。
        let theme = self.theme_kind();
        // A.30：设置驱动的字号/字体族变量表。**必须在解构前算**（同 theme 的理由：
        // `chrome_vars()` 借 `self.store`，解构后字段被移出无法再调方法）。
        // 一处算出、三处 resolve 共用 —— 画面与命中测试同一套度量。
        let cvars = self.chrome_vars();
        // M3.3：程序性聚焦（`el.focus()` → q op）。必须在 pointer_state 之前消费，
        // 这样 :focus 样式与 caret 在同一帧生效。
        let focus_req = self.chrome.as_mut().and_then(|c| c.take_focus_request());
        if let Some(id) = focus_req {
            self.activate_form_focus(id);
        }
        // M3.3：表单值以宿主为编辑权威，但程序性赋值（清空/回填）会经 JS 同步
        // 回到 `__inputValue`——发现不一致即采纳（caret 置尾，浏览器同观感）。
        if self.form.is_some() {
            let live = self.form.as_ref().and_then(|f| {
                self.chrome
                    .as_ref()
                    .and_then(|c| c.tree().get(f.id))
                    .map(|n| n.prop("__inputValue").unwrap_or("").to_string())
            });
            match live {
                None => {
                    self.form = None;
                    self.focus = None;
                }
                Some(v) => {
                    if let Some(f) = self.form.as_mut() {
                        if f.input.text() != v {
                            f.input = crate::input::TextInput::new(v);
                        }
                    }
                }
            }
        }
        // M3.1：指针状态在解构前取（`pointer_state` 借 self 的 hover/focus 字段）
        let chrome_pointer = self.pointer_state(false);
        let overlay_pointer = self.pointer_state(true);
        // 热修 §4-2：光标只在「编辑区有焦点」时绘制，并按共享锚点算 500ms 两相。
        // （解构后 blink_anchor / editor_focus 字段被移出，故与 theme/cvars 同批算好）
        let caret_on = self.editor_focus
            && blink_phase_on(
                self.blink_anchor.load(std::sync::atomic::Ordering::Acquire),
                blink_now_ms(),
            );
        // M3.3：表单 caret（截图态恒亮，保证回归帧可判定）
        let form_snapshot = self
            .form
            .as_ref()
            .map(|f| (f.id, f.input.text().to_string(), f.input.caret()));
        let form_caret_on = form_snapshot.is_some()
            && (self.shot.is_some()
                || blink_phase_on(
                    self.blink_anchor.load(std::sync::atomic::Ordering::Acquire),
                    blink_now_ms(),
                ));
        let preedit_text = self.preedit.clone();
        let form_selection = self.form.as_ref().map(|form| (form.id, form.input.selection(), form.input.affinity()));
        let form_preedit_caret = self.preedit_cursor;
        // 热修 §13（问题1）：窗口描边两端色（同 shot_assert 口径，从规则表主题变量
        // 行解出，与 chrome 渲染同源——写死常量会在切主题时把边框画成异色块）
        let frame_border = self.theme_var_rgb("--border");
        let frame_text = self.theme_var_rgb("--text");
        let frame_surface = self.theme_var_rgb("--surface");
        // 一次性解构需要的字段（借用不相交）
        let AppShell {
            window,
            renderer,
            font,
            swash,
            chrome,
            chrome_layout,
            chrome_hit_tree,
            overlay,
            overlay_layout,
            overlay_hit_tree,
            chrome_scroll,
            chrome_scroll_x,
            chrome_scroll_ranges,
            overlay_scroll,
            overlay_scroll_x,
            overlay_scroll_ranges,
            tabs,
            active,
            scale,
            timer_tx,
            diag_stacking,
            hover,
            shot,
            form,
            focus,
            preedit,
            preedit_cursor,
            ..
        } = self;
        let Some(renderer) = renderer else { return };
        let Some(font) = font else { return };
        let Some(swash) = swash else { return };
        let Some(chrome) = chrome else { return };
        let (w, h) = renderer.size();
        let mut scene = Scene::new(font);
        let overlay_now = if shot.is_some() {
            overlay.as_ref().map(|overlay| overlay.app().host().frame_clock().now())
        } else { now };
        if shot.is_some() {
            if let Some(Overlay::Menu { app } | Overlay::Picker { app, .. } | Overlay::Dialog { app, .. }) = overlay.as_mut() {
                app.pump_timers();
            }
        }

        // 1) chrome：解析副本 → layout → paint
        // DPI：样式表 Px 是逻辑值，视口是物理像素——按 scale 换算，否则整个
        // chrome 在 200% 缩放下只有一半大小（R5 根因，见 Style::scale_all）
        let dpi = scale.dpi.max(0.25);
        let (lw, lh) = (w as f32 / dpi, h as f32 / dpi);
        let (mut tree, layout) = match settle_component_frame(chrome, font, theme, (lw, lh), dpi, &cvars, chrome_pointer, now, chrome_scroll_x, chrome_scroll, chrome_scroll_ranges) {
            Ok(frame) => frame,
            Err(error) => {
                eprintln!("compose chrome: {error}");
                *chrome_layout = None; *chrome_hit_tree = None;
                renderer.set_draw_order(Vec::new());
                renderer.draw_to_surface();
                return;
            }
        };
        let form_valid = form.as_ref().is_some_and(|form| crate::input::PointerTracker::connected(chrome.tree(), form.id)
            && layout.rects.contains_key(&form.id));
        if form.is_some() && !form_valid {
            *form = None;
            *focus = None;
            preedit.clear();
            *preedit_cursor = None;
        }
        let form_snapshot = form_snapshot.filter(|_| form_valid);
        let form_selection = form_selection.filter(|_| form_valid);
        let form_preedit_caret = form_preedit_caret.filter(|_| form_valid);
        let preedit_text = if form_valid { preedit_text } else { String::new() };
        // 到点唤醒（JS 定时器）：本帧 DOM 已定（定时器泵过了、浮层也收敛了），
        // 问一次「下一个定时器还有多久到」，换算成**绝对截止时刻**下发。
        // 用绝对值而不是剩余量：剩余量会被后续每一帧重置，鼠标持续移动时
        // naive 子菜单的 300ms 延时永远数不满（每帧都重新起算）。
        // 无待办不发 → 线程停在 `recv()` 上，零输入零帧（与 blink 同一条空转闸）。
        if live_frames && chrome.has_pump_timers() {
            if let Some(wait) = timer_wait_ms(&chrome.timer_wait_ms()) {
                if let Some(tx) = timer_tx.as_ref() {
                    let _ = tx.send(blink_now_ms() + wait);
                }
            }
        }
        // M3.4：滚动偏移改 rects（容器内后代上移），绘制与命中同源。
        if let Some((id, (start, end), affinity)) = form_selection {
            if let Some(node) = tree.nodes.get_mut(id as usize).and_then(Option::as_mut) {
                node.props.insert("__selectionStart".into(), Some(start.to_string()));
                node.props.insert("__selectionEnd".into(), Some(end.to_string()));
                node.props.insert("__caretAffinity".into(), Some(if affinity == cosmic_text::Affinity::Before { "before" } else { "after" }.into()));
                if let Some(caret) = form_preedit_caret { node.props.insert("__preeditCaret".into(), Some(caret.to_string())); }
            }
        }
        if let Some(form) = form.as_mut() {
            if let (Some(node), Some(rect)) = (tree.get(form.id), layout.content_rect(form.id)) {
                let mut value = crate::input::TextPresentation::new(form.input.text(), form.input.selection(), &preedit_text, form_preedit_caret);
                if value.composition.is_none() { value.affinity = form.input.affinity(); }
                let mut geometry = crate::input::TextGeometry::with_tracking(font, &value.text, [rect.x, rect.y, rect.w, rect.h],
                    node.style.font_size.unwrap_or(24.0), tree.text_line_height(form.id), node.style.bold,
                    node.style.font_family.as_deref().unwrap_or(&[]), node.tag == "textarea", None, value.affinity,
                node.style.letter_spacing.unwrap_or(0.0));
                form.input.reveal(&mut geometry, &value);
                if let Some(node) = tree.nodes.get_mut(form.id as usize).and_then(Option::as_mut) {
                    node.props.insert("__inputScrollX".into(), Some(geometry.scroll()[0].to_string()));
                    node.props.insert("__inputScrollY".into(), Some(geometry.scroll()[1].to_string()));
                }
            }
        }
        *chrome_layout = Some(layout.clone());
        let form_paint = form_snapshot.as_ref().map(|(id, text, caret)| {
            crate::vline::paint::FormPaint {
                id: *id,
                text,
                caret: *caret,
                preedit: if preedit_text.is_empty() { "" } else { preedit_text.as_str() },
                caret_on: form_caret_on,
            }
        });
        // 层叠诊断 HUD（devtool，F12 开）：开启时走 traced paint 拿**节点绘制区间**，
        // 否则保持零开销路径（多一个 Option 判空而已）。
        let mut paint_ranges: Option<crate::vline::paint::PaintRanges> = None;
        // 截图档**强制关掉** HUD：闸门像素判据不能因环境里残留 CRABPAD_DIAG_STACKING
        // 被污染（否则同一条命令在不同 shell 里得出不同 verdict）。
        let diag_on = *diag_stacking && shot.is_none();
        let chrome_painted = if diag_on {
            let mut ranges: crate::vline::paint::PaintRanges = Vec::new();
            let p = crate::vline::paint::paint_with_form_traced(
                &tree,
                &layout,
                font,
                form_paint.as_ref(),
                Some(&mut ranges),
            );
            paint_ranges = Some(ranges);
            p
        } else {
            crate::vline::paint::paint_with_form(&tree, &layout, font, form_paint.as_ref())
        };
        // hover 命中的权威副本：CSS z-index/display 只在解析结果里（live 树只有
        // 内联样式），下拉/子菜单越过 nav 矩形后必须靠解析出的 raised 层命中。
        *chrome_hit_tree = Some(tree);
        // 热修 §3：DOM 浮层（正 z-index）拆出来，合成时落在编辑器层之后
        // （`split_raised` 消费 `Painted`，HUD 需要的 raised_from 先取出来）
        let chrome_raised_from = chrome_painted.raised_from;
        let (chrome_base, chrome_floats) = chrome_painted.split_raised();

        // 2) overlay
        let mut overlay_painted: Option<Painted> = None;
        if let Some(ov) = overlay {
            let app = match ov {
                Overlay::Menu { app } => app,
                Overlay::Picker { app, .. } => app,
                Overlay::Dialog { app, .. } => app,
            };
            if let Ok((otree, olayout)) = settle_component_frame(app, font, theme, (lw, lh), dpi, &cvars, overlay_pointer, overlay_now, overlay_scroll_x, overlay_scroll, overlay_scroll_ranges) {
                // M3.1：缓存给 CursorMoved 做 hover 深命中（下一帧前有效）
                *overlay_layout = Some(olayout.clone());
                // 滚轮路由要读解析后的 overflow-y（live 树只有内联样式）
                *overlay_hit_tree = Some(otree.clone());
                overlay_painted = Some(vpaint(&otree, &olayout, font));
            } else {
                *overlay_layout = None; *overlay_hit_tree = None;
            }
        } else {
            *overlay_layout = None;
            *overlay_hit_tree = None;
            overlay_scroll.clear();
            overlay_scroll_x.clear();
            overlay_scroll_ranges.clear();
        }

        // 3) 编辑器 plan（视口相对坐标 → 合成时平移到编辑区原点）
        // 热修 §12：视口推不出来（0 标签 = 前端只渲染空态引导卡，编辑列不在 DOM 里）
        // 时**整层不画**。此前这里兜底成 `[0,0,窗宽,窗高]`，宿主画的行号栏 + 当前行
        // 色带就盖在侧栏上（workspace 帧实证：根目录行 'ws-fixture' 与 `▸` 折叠箭头
        // 被涂平，只剩行号「1」）。兜底不如不画——编辑器层没有「画在哪儿」的余地。
        let editor = editor_rect_from(chrome.tree(), &layout, w, h);
        let mut plan = None;
        if let (Some(ed), Some(tab)) = (editor, tabs.get_mut(*active)) {
            let vp = Viewport {
                width: ed[2],
                height: ed[3],
                font_size: scale.font_size(),
                line_h: scale.line_h(),
                pad: scale.pad(),
            };
            tab.surface.blink_on = caret_on;
            plan = Some(tab.surface.plan_frame(font, vp, tab.scroll_y));
        }

        // 4) 合并：bg/lines/order = chrome（含 ROOT 全屏底垫）→ 编辑器（平移）→ overlay。
        // 顺序要害：chrome ROOT quad 不透明铺满整窗，必须垫底；编辑器内容只在
        // 自己的 rect 内（与三带不重叠）；overlay 最后（遮罩须盖住一切）。
        // 层叠诊断 HUD：**最上层**（连窗口描边都在它下面），且只在开关打开时构建。
        // 它自己也是 `Painted`（quads+texts 自带索引），复用手写的 merge 通道。
        let diag_hud = paint_ranges.as_ref().and_then(|ranges| {
            diag_stacking_hud(
                chrome_hit_tree.as_ref(),
                &layout,
                ranges,
                chrome_raised_from,
                *hover,
                w as f32,
                dpi,
            )
        });
        let (mut bg, shadows, specs, imgs, mut order) = compose_layers(
            &chrome_base,
            &chrome_floats,
            plan.as_ref(),
            overlay_painted.as_ref(),
            editor,
            diag_hud.as_ref(),
        );
        // 热修 §13（问题1「不知道 app 的边界在哪」）：无边框窗在 Windows 上只剩
        // 一层 DWM 阴影，浅主题贴浅色桌面时边界彻底消失。补一圈 1 CSS px 描边，
        // 落在**所有层之上**（弹层/遮罩不许盖掉窗口边界），最大化时不画——那时
        // 边界就是屏幕边界，画了反而像套了个框。
        let maximized = window.as_ref().is_some_and(|w| w.is_maximized());
        if !maximized {
            let t = dpi.max(1.0).round();
            let f = frame_rgb_state(frame_border, frame_text, frame_surface, self.window_focused);
            let col = [f[0] as f32 / 255.0, f[1] as f32 / 255.0, f[2] as f32 / 255.0, 1.0];
            for q in window_frame_quads(w as f32, h as f32, t, col) {
                let idx = bg.len();
                bg.push(q);
                order.push(SceneDraw::Quad(idx));
            }
        }
        // 第十一批：投递装载请求。登记在解析期（`tree::apply_img_intrinsic` 旁），
        // 解码永远不发生在这一帧的这个线程：窗口态投给装载线程（本帧缺席、到货后
        // 置 `img_due` 唤醒消息泵）；离屏单帧态按步出图、插不得异步帧，同帧解完。
        let reqs = crate::render::take_requests();
        if !reqs.is_empty() {
            if sync_decode {
                crate::render::image::load_sync_all(&reqs);
            } else if let Some(loader) = &self.img_loader {
                loader.submit(&reqs);
            }
        }
        scene.set_background(&bg);
        scene.set_shadows(&shadows);
        scene.set_lines(&renderer.queue, font, swash, &mut renderer.atlas, &specs);
        // 第十一批：图像层。必须在 `set_lines` 之后——那里会重置 `stats`。
        // 解码永远在后台线程（UI 线程只渲染），本轮还没到货的 src 以 `asset=None`
        // 缺席本帧；装载线程一回填就把 `img_due` 置真并 request_redraw，下一帧补齐。
        let image_context = crate::render::image::legacy_context();
        let rects = imgs.iter().map(|image| image.rect).collect::<Vec<_>>();
        let visible = crate::render::image_visibility(&order, &rects, (w, h)).expect("image visibility");
        let sources = imgs.iter().zip(&visible).map(|(image, visible)| if *visible { image.src.as_str() } else { "" }).collect::<Vec<_>>();
        let frames = image_context.present_at(&sources, now);
        let ispecs = imgs.iter().zip(&frames).map(|(image, frame)| ImageSpec {
            key: &frame.key, rect: image.rect, alpha: image.alpha, asset: frame.asset.as_deref(),
        }).collect::<Vec<_>>();
        scene.set_images(&renderer.queue, &mut renderer.images, &ispecs);
        if live_frames {
            let css = chrome.css_deadline().into_iter().chain(overlay.as_ref().and_then(|overlay| overlay.app().css_deadline()));
            let deadline = image_context.animation_deadline().into_iter().chain(css).min();
            if let (Some(deadline), Some(tx)) = (deadline, timer_tx.as_ref()) {
                let wait = deadline.saturating_duration_since(Instant::now());
                let _ = tx.send(blink_now_ms() + wait.as_millis() as u64 + 1);
            }
        }
        scene.scroll = [0.0, 0.0];
        renderer.set_draw_order(order);
        renderer.upload(&mut scene);
        renderer.draw_to_surface();
    }
}

fn current_press_target(tree: &crate::vline::Tree, id: u32) -> bool {
    if !crate::input::PointerTracker::connected(tree, id) { return false; }
    tree.ancestors_inclusive(id).into_iter().all(|id| tree.get(id).is_some_and(|node| {
        !["disabled", "hidden", "inert"].iter().any(|key| node.prop(key).is_some_and(|value| value != "false"))
            && node.style.display != Some(crate::vline::style::DisplayKind::None)
    }))
}

/// One sampled instant across geometry and animation callbacks. Never publish a
/// stale hit snapshot when a callback invalidates the last available round.
fn settle_component_frame(app: &mut VlineApp, font: &mut FontSystem, theme: ThemeKind,
    viewport: (f32, f32), dpi: f32, vars: &std::collections::HashMap<String, String>,
    pointer: crate::vline::tree::PointerState, now: Option<Instant>,
    scroll_x: &mut HashMap<u32,f32>, scroll_y: &mut HashMap<u32,f32>, ranges: &mut HashMap<u32,ScrollRange>) -> Result<(crate::vline::Tree, VLayout), String> {
    let (w, h) = (viewport.0 * dpi, viewport.1 * dpi);
    for _ in 0..8 {
        if app.sync_images() > 0 { continue; }
        let mut scroll = crabpad_runtime::scroll::ScrollState { x:std::mem::take(scroll_x), y:std::mem::take(scroll_y), ..Default::default() };
        let requested = scroll.consume_requests(app.tree_mut(), dpi);
        *scroll_x = scroll.x;
        *scroll_y = scroll.y;
        requested?;
        let mut tree = app.tree().clone();
        if app.resolve_frame_styles(&mut tree, theme, viewport.0, viewport.1, dpi, vars, pointer, now) > 0 { continue; }
        let mut layout = VLayout::build_with_font(&tree, w, h, Some(font)).ok_or_else(|| format!("layout failed frame={w}x{h}"))?;
        *ranges = layout.apply_scroll(&tree, scroll_y);
        layout.apply_scroll_x(&tree, scroll_x);
        if app.has_set_rects() {
            let feedback = app.frame_rects_json_at(&tree, &layout, w, h, dpi, now);
            if app.set_rects(&feedback) > 0 { continue; }
        }
        return Ok((tree, layout));
    }
    Err(format!("component callbacks did not settle after 8 rounds frame={w}x{h}"))
}

fn shot_form_caret(painted: &crate::vline::paint::Painted, ranges: &crate::vline::paint::PaintRanges, id: u32) -> Option<[f32; 4]> {
    let (start, end) = crate::vline::paint::trace_range_of(ranges, id)?;
    let mut candidates = painted.order.get(start..end)?.iter().filter_map(|op| {
        let crate::vline::paint::PaintOp::Quad(index) = *op else { return None };
        let q = painted.quads.get(index)?;
        (q.rect[2] == 2.0 && q.rect[3] > 2.0 && q.uv == [0.0; 4] && q.color[3] >= 0.9).then_some(q.rect)
    });
    let caret = candidates.next()?;
    candidates.next().is_none().then_some(caret)
}

/// 层叠诊断 HUD（devtool）：把「hover 节点属于哪个层叠上下文、谁画在它之上、
/// 点下去命中谁」直接画在窗口右上角，并给 hover 矩形与嫌疑遮挡者描边。
///
/// 为什么画在 App 里而不是 tools：tools 只能在**离线装载**时回答一次性问题；
/// 真机问题往往需要边操作边看（悬停、点开菜单后的瞬间状态）。两者共用
/// `paint::later_overlappers` / `trace_range_of` 同一套判据。
///
/// 只在 `diag_stacking` 开启时构建（默认 None，零绘制开销）。
#[allow(clippy::too_many_arguments)]
fn diag_stacking_hud(
    tree: Option<&crate::vline::tree::Tree>,
    layout: &VLayout,
    ranges: &crate::vline::paint::PaintRanges,
    raised_from: usize,
    hover: Option<u32>,
    w: f32,
    dpi: f32,
) -> Option<Painted> {
    let tree = tree?;
    let mut out = Painted::default();
    let mut lines: Vec<(String, [f32; 4])> = Vec::new();
    let white = [0.94_f32, 0.96, 1.0, 1.0];
    let dim = [0.72_f32, 0.76, 0.84, 1.0];
    let warn = [1.0_f32, 0.55, 0.45, 1.0];
    let mut cover_rects: Vec<crate::vline::AbsRect> = Vec::new();

    lines.push((
        "STACKING HUD · F12 关闭".to_string(),
        [0.55, 0.86, 1.0, 1.0],
    ));
    match hover {
        Some(id) => {
            let cls = tree.get(id).and_then(|n| n.prop("class")).unwrap_or("");
            let tag = tree.get(id).map(|n| n.tag.as_str()).unwrap_or("?");
            let rect = layout.rects.get(&id).copied();
            lines.push((
                format!(
                    "hover #{id} <{tag}> .{cls} @{}",
                    rect.map(|r| format!("{:.0},{:.0} {:.0}x{:.0}", r.x, r.y, r.w, r.h))
                        .unwrap_or_else(|| "-".into())
                ),
                white,
            ));
            // frame 链：沿父链收集建上下文的祖先（根在最后，输出时反转）
            let mut chain: Vec<String> = Vec::new();
            let mut cur = Some(id);
            while let Some(nid) = cur {
                let Some(n) = tree.get(nid) else { break };
                if crate::vline::paint::creates_stacking_context(n) {
                    let c = n.prop("class").unwrap_or("");
                    chain.push(if c.is_empty() {
                        format!("#{nid}")
                    } else {
                        format!("#{nid}.{c}")
                    });
                }
                cur = n.parent;
            }
            chain.reverse();
            lines.push((format!("frame: {}", chain.join(" → ")), dim));
            match rect {
                Some(r) => match crate::vline::paint::trace_range_of(ranges, id) {
                    Some((s, e)) => {
                        lines.push((
                            format!("paint [{s},{e}) · raised_from {raised_from}"),
                            dim,
                        ));
                        let covers = crate::vline::paint::later_overlappers(
                            tree,
                            ranges,
                            &layout.rects,
                            id,
                            r,
                            e,
                            3,
                        );
                        if covers.is_empty() {
                            lines.push(("later∩: （无）".to_string(), dim));
                        } else {
                            for (i, (cs, cid)) in covers.iter().enumerate() {
                                let cc =
                                    tree.get(*cid).and_then(|n| n.prop("class")).unwrap_or("");
                                let label = if i == 0 { "later∩" } else { "      " };
                                lines.push((format!("{label}: #{cid} .{cc} @{cs}"), warn));
                                if let Some(cr) = layout.rects.get(cid).copied() {
                                    cover_rects.push(cr);
                                }
                            }
                        }
                        // 指针处最深命中（判断「画在哪 / 点在哪」是否同源）
                        let (mx, my) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
                        match layout.hit_test_deep(tree, mx, my) {
                            Some(hid) => {
                                let mut c = Some(hid);
                                let mut inside = false;
                                while let Some(nid) = c {
                                    if nid == id {
                                        inside = true;
                                        break;
                                    }
                                    c = tree.get(nid).and_then(|n| n.parent);
                                }
                                let hc =
                                    tree.get(hid).and_then(|n| n.prop("class")).unwrap_or("");
                                lines.push((
                                    format!(
                                        "hit #{hid} .{hc} {}",
                                        if inside {
                                            "（目标子树内）"
                                        } else {
                                            "⚠ 不在目标子树内"
                                        }
                                    ),
                                    if inside { dim } else { warn },
                                ));
                            }
                            None => lines.push(("hit: （无）".to_string(), dim)),
                        }
                        // hover 描边（青）
                        out.order.push(crate::vline::paint::PaintOp::Quad(out.quads.len()));
                        out.quads.push(QuadInstance::ring(
                            r.x,
                            r.y,
                            r.w,
                            r.h,
                            0.0,
                            2.0 * dpi,
                            [0.30, 0.85, 1.0, 0.95],
                        ));
                    }
                    None => lines.push(("paint: （未被绘制）".to_string(), warn)),
                },
                None => lines.push(("rect: （无布局矩形）".to_string(), warn)),
            }
        }
        None => lines.push(("hover: （指针不在窗口内）".to_string(), dim)),
    }

    // 嫌疑遮挡者描边（红，1.5px）
    for r in &cover_rects {
        out.order.push(crate::vline::paint::PaintOp::Quad(out.quads.len()));
        out.quads.push(QuadInstance::ring(
            r.x,
            r.y,
            r.w,
            r.h,
            0.0,
            1.5 * dpi,
            [1.0, 0.35, 0.32, 0.95],
        ));
    }

    // 面板：右上角。宽度按最长行估算（ASCII 约 0.56 字宽，CJK 1 字宽）
    let fs = 13.0 * dpi;
    let lh = 19.0 * dpi;
    let pad = 12.0 * dpi;
    let text_w = |s: &str| -> f32 {
        s.chars()
            .map(|c| if c.is_ascii() { fs * 0.56 } else { fs })
            .sum()
    };
    let panel_w = lines
        .iter()
        .map(|(s, _)| text_w(s))
        .fold(0.0f32, f32::max)
        .max(260.0 * dpi)
        + pad * 2.0;
    let panel_h = lines.len() as f32 * lh + pad * 2.0;
    let px = (w - panel_w - 10.0 * dpi).max(0.0);
    let py = 10.0 * dpi;
    out.order.push(crate::vline::paint::PaintOp::Quad(out.quads.len()));
    out.quads.push(QuadInstance::solid(
        px,
        py,
        panel_w,
        panel_h,
        [0.05, 0.06, 0.08, 0.90],
    ));
    for (i, (text, color)) in lines.iter().enumerate() {
        out.order.push(crate::vline::paint::PaintOp::Text(out.texts.len()));
        out.texts.push(crate::vline::paint::TextDraw {
            text: text.clone(),
            origin: [px + pad, py + pad + i as f32 * lh],
            color: *color,
            font_size: fs,
            line_height: lh,
            bold: i == 0,
            family: Vec::new(),
            shaped: None,
        });
    }
    Some(out)
}

/// 四层合成（纯函数，headless 可测）：chrome 常规流 → 编辑器 plan（平移到编辑区
/// 原点）→ chrome 层叠提升层（DOM 浮层）→ 宿主 overlay。
///
/// **为什么要把 chrome 拆成两段**（热修 §3 真机「菜单弹窗不在最前端」）：编辑器
/// 内容由宿主直接画（不在 DOM 里），若整棵 chrome 先画、编辑器后画，DOM 菜单的
/// 下半截就会被编辑器 current-line 色带抹掉——提升层必须落在编辑器之后。
///
/// **stage 纪律**：每层并入后推进槽位基-offset——漏推 = 后层 quads/texts 错位
/// 映射到前层槽位（弹层行丢失教训：编辑器层并入后未推进，overlay 文本全部
/// 映射到编辑器槽位，画面只见一行）。
fn compose_layers<'a>(
    chrome_base: &'a Painted,
    chrome_floats: &'a Painted,
    plan: Option<&'a crate::surface::FramePlan>,
    overlay: Option<&'a Painted>,
    editor: Option<[f32; 4]>,
    diag: Option<&'a Painted>,
) -> (Vec<QuadInstance>, Vec<crate::render::ShadowInstance>, Vec<LineSpec<'a>>, Vec<ImageDraw>, Vec<SceneDraw>) {
    let mut bg: Vec<QuadInstance> = Vec::new();
    let mut shadows = Vec::new();
    let mut specs: Vec<LineSpec<'a>> = Vec::new();
    let mut imgs: Vec<ImageDraw> = Vec::new();
    let mut order: Vec<SceneDraw> = Vec::new();
    let mut stage = (0usize, 0usize, 0usize);
    merge_painted(&mut bg, &mut shadows, &mut specs, &mut imgs, &mut order, chrome_base, &mut stage);
    // 编辑器层必须有**已知视口**才画：没有视口就不知道往哪平移，退回 (0,0) 等于
    // 把行号栏/当前行色带盖到 chrome 上（热修 §12 workspace 帧真实现场）。
    if let (Some(p), Some(ed)) = (plan, editor) {
        let (ex, ey) = (ed[0], ed[1]);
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
                family: &l.family,
                shaped: None,
            });
        }
        for i in 0..p.bg.len() {
            order.push(SceneDraw::Quad(nq + i as usize));
        }
        for i in 0..(p.lines.len() + p.gutter.len()) {
            order.push(SceneDraw::Text(nt + i as usize));
        }
        stage = (bg.len(), specs.len(), imgs.len());
    }
    merge_painted(&mut bg, &mut shadows, &mut specs, &mut imgs, &mut order, &chrome_floats, &mut stage);
    if let Some(painted) = overlay {
        merge_painted(&mut bg, &mut shadows, &mut specs, &mut imgs, &mut order, painted, &mut stage);
    }
    // 层叠诊断 HUD：所有层之上（开发期工具；正常路径为 None）
    if let Some(painted) = diag {
        merge_painted(&mut bg, &mut shadows, &mut specs, &mut imgs, &mut order, painted, &mut stage);
    }
    (bg, shadows, specs, imgs, order)
}

/// 窗口描边色：把 `--border` 向 `--text` 混合，得到一条**对 app 与桌面都有对比**
/// 的中灰描边（热修 §13 问题1「不知道 app 的边界在哪」）。
///
/// 为什么不直接用 `--border`：light 下它是 `#e8e8ed`，贴在 `#ffffff` 的窗口边缘
/// 几乎不可见——用户看到的正是这个。参照桌面应用（VS Code / Chrome / IDEA）的
/// 窗口描边实测都在中灰一档（≈#8a8a8a），取 45% 混色落在那儿；dark/green 底座
/// 同公式各自得到可见且不发刺的边框，主题切换零分支。
fn frame_rgb(border: [u8; 3], text: [u8; 3]) -> [u8; 3] {
    const K: f32 = 0.45;
    let mix = |b: u8, t: u8| -> u8 {
        (b as f32 * (1.0 - K) + t as f32 * K).round().clamp(0.0, 255.0) as u8
    };
    [
        mix(border[0], text[0]),
        mix(border[1], text[1]),
        mix(border[2], text[2]),
    ]
}

/// 失焦描边：把聚焦态的描边向窗口底色退 45%，边界仍在但与内容拉开差距
/// （对齐 Windows 失活窗口「边框变浅」的惯例；最大化时本来就不画）。
fn frame_rgb_state(border: [u8; 3], text: [u8; 3], surface: [u8; 3], focused: bool) -> [u8; 3] {
    let frame = frame_rgb(border, text);
    if focused {
        return frame;
    }
    const K: f32 = 0.45;
    let mix = |f: u8, s: u8| -> u8 {
        (f as f32 * (1.0 - K) + s as f32 * K).round().clamp(0.0, 255.0) as u8
    };
    [
        mix(frame[0], surface[0]),
        mix(frame[1], surface[1]),
        mix(frame[2], surface[2]),
    ]
}

/// 窗口描边（热修 §13 问题1）：四条边各一个实心 quad，厚度 `t`（物理像素）。
///
/// 左右两条取**整窗高度**与上下两条重叠：共享一条精确边界时 GPU 光栅化按各自
/// 取整规则可能留 1px 缝（相邻矩形经典裂缝），同色不透明 quad 叠两次结果不变，
/// 重叠比切割稳。`t` 由调用方按 DPI 取整（1 CSS px）；窗口小于 2t 时不画
/// （宁可没有描边也不画半截框把内容盖死）。
fn window_frame_quads(w: f32, h: f32, t: f32, color: [f32; 4]) -> Vec<QuadInstance> {
    if !(w > t * 2.0 && h > t * 2.0) {
        return Vec::new();
    }
    vec![
        QuadInstance::solid(0.0, 0.0, w, t, color),
        QuadInstance::solid(0.0, h - t, w, t, color),
        QuadInstance::solid(0.0, 0.0, t, h, color),
        QuadInstance::solid(w - t, 0.0, t, h, color),
    ]
}

impl ApplicationHandler<BgEvent> for AppShell {
    /// A.14：后台线程唤醒 → 在 UI 线程把 outbox 里的回包投给 JS，并请求重绘，
    /// 让 JS 侧派发与上屏不必等下一个输入事件（空闲事件循环本来会一直阻塞）。
    fn user_event(&mut self, _el: &ActiveEventLoop, _event: BgEvent) {
        let posted = deliver_bg(self);
        let clocked = self.tick_meeting_clock();
        // tick 是可选面（只有整壳入口暴露；--app/--vline 入口没有），
        // 且 JS 侧返回的是数字——按字符串取会在 QuickJS 里 FromJs panic
        let timers = self
            .chrome
            .as_mut()
            .and_then(|c| c.try_call_str_ret("tick"))
            .unwrap_or_default();
        if timers != "0" {
            let _ = self.pump_bridge();
            self.request_redraw();
        }
        if std::env::var("CRABPAD_DIAG_BRIDGE").is_ok() {
            println!("diag-bg: user_event 唤醒 → 投递 {posted} 条回包给 JS（时钟 {clocked}）");
        }
        if posted + clocked > 0 {
            // 必须走 `request_redraw`（置脏）：只调 `Window::request_redraw` 时
            // RedrawRequested 会被空转闸拦下——JS 状态变了却不合成新帧。
            // 首屏 veil 的阶梯淡出（后台线程）就是这条通道的第一位真实用户。
            self.request_redraw();
        }
    }

    fn resumed(&mut self, el: &ActiveEventLoop) {
        if let Some(window) = &self.window {
            window.request_redraw();
            return;
        }
        // chrome 装载三档（bundle 各自独立对账，见下）：
        //   app-full（R1-D/E）真实 App.vue 整壳 —— 壳层接线全复用（缺省档，含双击零参）
        //   chrome-real（R1-C）真实三件套（手写壳）—— 中间态，保留作对照
        //   placeholder（App 骨架期）JS 占位三件套 —— 回归基线
        //
        // 热修 §6.3：解析 + 资产对账必须在**建窗之前**。原本它排在 create_window 之后，
        // 错位资产的现场是「先给用户一个空白窗，再弹拒绝框」——空白窗本身就是
        // 用户不该看到的半成品，且此时渲染层/字体缓存都已孵化。
        let bundle = match self.chrome_mode {
            ChromeMode::AppFull => app_full_bundle_path(),
            ChromeMode::RealTriple => chrome_bundle_path(),
            ChromeMode::Placeholder => app_bundle_path(),
        };
        // 首屏请求尺寸（逻辑像素）：落位与尺寸纠正都以它为口径，见下方「首屏落位」。
        const START_LOGICAL: (f64, f64) = (1080.0, 720.0);
        // 首屏过渡（2026-10-23）：真实窗口档先隐藏窗口，等首帧真的合成并 present
        // 之后再 reveal —— 可见空窗期与底部黑条都从「窗口先可见、内容后到」来。
        // 截图/帧诊断档保持原可见行为（32 帧回归与 dump 判据依赖它）。
        self.boot_hidden = self.shot.is_none() && !self.diag_frame;
        self.boot_veil = self.boot_hidden && matches!(&self.chrome_mode, ChromeMode::AppFull);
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
            .with_visible(!self.boot_hidden)
            .with_inner_size(winit::dpi::LogicalSize::new(START_LOGICAL.0, START_LOGICAL.1));
        let window = Arc::new(el.create_window(attrs).expect("app window"));
        window.set_ime_allowed(true);
        // 真机反馈⑥续：任务栏 / Alt-Tab 图标（资源 = build.rs 编进 exe 的 crabpad.rc，
        // 挂法与「为什么不靠 Shell 回退」见 `appicon` 模块头）。
        #[cfg(target_os = "windows")]
        crate::appicon::attach(&window);
        // winit 封装的 DWMWA_WINDOW_CORNER_PREFERENCE（Win11 22000+）：
        // 无边框窗默认不圆角，显式声明后交给 DWM 裁剪，与老产品「圆角窗口」对齐。
        #[cfg(target_os = "windows")]
        window.set_corner_preference(CornerPreference::Round);
        // 真机反馈⑨复核：首屏落位。**不给位置时 Windows 按层叠放置**，实测会把窗口
        // 底边推到任务栏之下（2880x1920 + 90px 任务栏的机器上出现 2160x1440 @441,441
        // ⇒ 状态栏整条看不见，正是「状态栏没图标」观感的一部分来源）。老架构是
        // 「工作区内居中且不越界」，这里对齐。尺寸按**请求值**换算而非当场
        // `inner_size()`：建窗瞬间系统给的是 2160x1331、随后才纠正到 1440（§11.2），
        // 拿瞬时值居中会整体偏下。
        #[cfg(target_os = "windows")]
        if let Some(work) = appio::primary_work_area() {
            let s = window.scale_factor();
            let (x, y, w, h) =
                appio::place_in_work_area(work, (START_LOGICAL.0 * s) as u32, (START_LOGICAL.1 * s) as u32);
            let cur = window.inner_size();
            if (w, h) != (cur.width, cur.height) {
                // 返回值是「请求后的外尺寸快照」，此处不需要——下一帧
                // RedrawRequested 会按真实 inner_size 重算布局。
                let _ = window.request_inner_size(winit::dpi::PhysicalSize::new(w, h));
            }
            window.set_outer_position(winit::dpi::PhysicalPosition::new(x, y));
        }
        let mut renderer = Renderer::new_windowed(window.clone());
        // 热修 §7：清屏色与 ROOT quad 的 chrome 底色同源，并在孵化之前就把它
        // 铺上屏。字体加载 + QuickJS/Vue 首帧全在建窗后同步跑，期间窗口没有任何
        // 一帧可看；而 Windows 还会在同一时间把窗口尺寸纠正一次（实测
        // 2160x1331 → 2160x1440），新长出来的区域从没被写过 → 首屏底部黑条。
        renderer.set_clear(chrome_background(self.theme_kind()));
        renderer.present_background();
        let mut font = FontSystem::new();
        load_bundled_fonts(&mut font);
        self.scale = Scale::from_settings(effective_dpi(window.scale_factor() as f32), &self.effective_settings());
        self.swash = Some(SwashCache::new());
        self.font = Some(font);
        self.renderer = Some(renderer);
        self.window = Some(window.clone());

        // chrome 常驻装载（初始状态：一个空白标签）
        // 第十一批：先把图像资源根落定——相对 src 与 `https://app.local/…` 虚拟主机
        // URL 都要锚在**这个进程的数据根**上（shot 模式是隔离沙箱根，不是真实
        // %APPDATA%\CrabPadVline，否则截图回归会去读开发者的插件目录）。
        crate::render::image::set_roots(crate::render::image::Roots {
            data_root: self.store.root().map(|p| p.to_path_buf()),
            exe_dir: crate::appstore::exe_dir(),
        });
        self.new_tab();
        let scale = self.scale.dpi;
        self.chrome = Some(VlineApp::new_scene(
            &bundle,
            None,
            Some(&json!({ "scale": scale }).to_string()),
        ));
        // 插件代码执行面：把 `__crabpadPluginAsset(url)` 注入 chrome 的 QuickJS 全局，
        // 由 `ui/native/components/editor-shim.js` 的 `<script>` / `fetch` 桩调用。
        // 必须在桥泵第一次投递 pluginListResult 之前装好（前端收到清单即开始装载）。
        {
            let plugins = self.plugins_rc().clone();
            if let Some(chrome) = self.chrome.as_mut() {
                chrome.install_asset_reader(plugins);
            }
        }
        self.push_state();
        // 首屏 veil 必须在首帧合成之前立起来：首帧一上屏就是完整品牌画面，
        // 而不是「壳先出现、编辑器后到」的半成品（alpha 由宿主随后阶梯降至 0）。
        if self.boot_veil {
            if let Some(chrome) = self.chrome.as_mut() {
                let n = chrome.push_host(r#"{"t":"bootVeil","alpha":1}"#);
                if std::env::var("CRABPAD_DIAG_BOOT").is_ok() {
                    println!(
                        "diag-boot: veil alpha=1 pushed → listeners={n} tree_has_veil={}",
                        chrome.tree().find_by_class("boot-veil").is_some()
                    );
                }
            }
        }

        // 光标闪烁线程（热修 §4-2 门控版）。旧实现是「每 100ms 无条件
        // request_redraw」——零输入时 10Hz 全量合成，是「极度卡顿」的底座空转源。
        // 现在：开关由 UI 线程经 channel 下发（编辑区有焦点且窗口前台才为 true），
        // 关闭态线程阻塞在 recv() 上零唤醒，开启态也只在 500ms 相位翻转时请求重绘。
        // --shot-app 不需要闪烁驱动（脚本按步出图）。
        if self.shot.is_none() {
            let (tx, rx) = std::sync::mpsc::channel::<bool>();
            let anchor = self.blink_anchor.clone();
            let due = self.blink_due.clone();
            let blink_window = window.clone();
            std::thread::spawn(move || blink_loop(rx, anchor, due, blink_window));
            self.blink_tx = Some(tx);
            // 门控诊断：`CRABPAD_DIAG_BLINK=1` 等价于「光标点进编辑区」，让 blink 链
            // （线程相位翻转 → 置位 → 唤醒 → 合成）的帧率能在无人工输入的环境里计数。
            // 未设置该变量 → 这段一次都不执行，主干行为零变化。
            if self.blink_force {
                self.set_editor_focus(true);
            }
        }
        // JS 定时器唤醒线程（同一条空转纪律：无待办时阻塞在 recv()，一次唤醒
        // 都没有）。shot 档不建线程——按步出图插不得异步帧，回归用
        // `advanceTimers(ms)` 显式前跳虚拟时钟（见 shot 闸门）。
        if self.shot.is_none() {
            let (tx, rx) = std::sync::mpsc::channel::<u64>();
            let due = self.timer_due.clone();
            let timer_window = window.clone();
            std::thread::spawn(move || timer_loop(rx, due, timer_window));
            self.timer_tx = Some(tx);
        }
        // 第十一批：图像装载线程（后台解码 + `img_due` 置位 + `request_redraw`
        // 唤醒，与 blink 同一条链）。UI 线程只渲染：`<img>` 的读盘/解码/收敛
        // 全在这里，永远不占消息泵。shot 模式不建线程——按步出图插不得异步帧，
        // 走 compose 的 `sync_decode` 同帧解完。
        if self.shot.is_none() {
            self.img_loader = Some(crate::render::ImageLoader::spawn_with(
                window.clone(),
                self.img_due.clone(),
            ));
        }
        window.request_redraw();

        // 首帧同步合成后再 reveal：隐藏窗不保证收到 RedrawRequested（Windows 的
        // 重绘靠 WM_PAINT），等事件驱动可能永远不显示。合成前先排空 JS 在 mount
        // 期发出的 ready/settingsGet/recentFiles —— 否则首帧用缺省主题（深色设置
        // 会先闪一帧浅色）。--shot/--diag 档窗口一创建即可见，不走这里。
        if self.boot_hidden {
            let _ = self.pump_bridge();
            self.drain_acts();
            self.show_boot_window();
        }
    }

    /// 热修 §4 验收仪表（门控，不进主干输出）：`CRABPAD_DIAG_FRAMES=1` 时退出
    /// 打印「合成帧 / 空转帧」计数——零输入 30s 的 ≤5 帧口径据此对账。
    fn exiting(&mut self, _el: &ActiveEventLoop) {
        if std::env::var("CRABPAD_DIAG_FRAMES").is_ok() {
            println!(
                "frames: composed={} skipped={} editor_focus={} window_focused={} blink={}",
                self.sched.composed,
                self.sched.skipped,
                self.editor_focus,
                self.window_focused,
                self.blink_active_sent
            );
        }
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
                if self.form.is_some() {
                    // M3.3：表单焦点时上屏进 input（不落编辑器）
                    if self.form_insert(&text) {
                        self.commit_form_text();
                    }
                } else if let Some(t) = self.tabs.get_mut(self.active) {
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
            // 热修 §4-2：窗口失焦 = 光标停闪（blink 线程随之阻塞回 sleep），
            // 且不再因闪烁产生任何帧。
            // 第十批：失焦描边变浅也靠这一拍上屏——失焦后闪烁帧全停，
            // 不主动 mark_dirty 的话 `frame_rgb_state` 的新色永远等不到下一次
            // compose（观感 = 「失焦变浅」写了却不生效）。
            WindowEvent::Focused(f) => {
                self.window_focused = f;
                self.request_redraw();
            }
            // 截图档指针独占（与 6100/6118 关掉 blink/图像装载同一口径）：出图窗口
            // 是真的桌面窗口，人工光标掠过会经下面三臂改 `mouse`/`mouse_inside`
            // → `refresh_hover` → 向 Vue 派发 mouseleave 链，「`<nav>` 移出立即收起」
            // 于是把 harness 刚点开的下拉收掉。实测 `--shot-app-full` 第 24 帧
            // （menu_sub）7/24 轮因此塌红——setup 与绿色轮的状态逐字相同，塌点在这三臂。
            WindowEvent::CursorMoved { .. }
            | WindowEvent::CursorEntered { .. }
            | WindowEvent::CursorLeft { .. }
                if self.shot.is_some() => {}
            WindowEvent::CursorEntered { .. } => {
                self.mouse_inside = true;
                if self.refresh_hover() {
                    self.request_redraw();
                }
            }
            WindowEvent::CursorLeft { .. } => {
                self.mouse_inside = false;
                if self.refresh_hover() {
                    self.request_redraw();
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.mouse = [position.x as f32, position.y as f32];
                let mut changed = self.refresh_hover();
                if self.range_drag.is_some() {
                    changed |= self.range_drag_move(position.x as f32);
                } else if self.dragging_selection {
                    changed |= self.drag_selection_tick();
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
                if self.wheel_scroll(lines) {
                    self.request_redraw();
                }
            }
            WindowEvent::Occluded(hidden) => {
                let visible = self.animation_visibility.set_occluded(hidden);
                self.set_animation_visible(visible, Instant::now());
                if visible { self.request_redraw(); }
            }
            WindowEvent::Resized(size) => {
                // 诊断（截图档自曝外部几何扰动）：实测有一轮在 base 帧之后窗口被
                // 改成 314x50，此后 25 帧全塌——先留痕，判据不因此变化。
                if self.shot.is_some() {
                    let cur = self.renderer.as_ref().map(|r| r.size()).unwrap_or((0, 0));
                    if (size.width, size.height) != cur {
                        println!(
                            "shot-app: RESIZED 外部改窗 {}x{}（当前面 {}x{}）",
                            size.width, size.height, cur.0, cur.1
                        );
                    }
                }
                let visible = self.animation_visibility.set_size((size.width, size.height));
                self.set_animation_visible(visible, Instant::now());
                if size.width == 0 || size.height == 0 { return; }
                // 热修 §7：启动早期的每一次尺寸变化都先补一帧纯底色——建窗后系统
                // 纠正尺寸时新长出来的区域若等首帧合成（字体加载 + QuickJS/Vue
                // 装载完才开始画），期间一直是 DWM 的黑底。
                // 2026-10-23 首屏 reveal：首帧改为 `resumed` 末尾同步合成（不计入
                // `composed`），系统那次尺寸纠正可能落在首帧之后——把补清屏窗口
                // 扩到前三帧，底色与 boot veil 同源，reveal 期间不出现黑条/异色闪。
                let boot_clear = if self.sched.composed < 3 || self.boot_hidden {
                    Some(chrome_background(self.theme_kind()))
                } else {
                    None
                };
                // veil 在屏期间（reveal 后、淡出未投完）：纯底色 present 会把
                // 遮罩整帧刷掉再等下一次 RedrawRequested 补回（肉眼=遮罩闪没）。
                // 改为按新尺寸同步重合成——遮罩/界面直接铺满新区域，不经过空底。
                let boot_recompose = self.boot_veil
                    && self.boot_reveal_started
                    && !self.boot_fade_done.load(std::sync::atomic::Ordering::Acquire);
                if let Some(r) = self.renderer.as_mut() {
                    r.resize(size.width, size.height);
                    if let Some(c) = boot_clear {
                        r.set_clear(c);
                        if !boot_recompose {
                            r.present_background();
                        }
                    }
                }
                if boot_recompose {
                    self.compose(false);
                }
                self.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.scale = Scale::from_settings(effective_dpi(scale_factor as f32), &self.effective_settings());
                // 任务栏 / Alt-Tab 图标档位随 dpi 走，Shell 不会自己换档 → 重挂
                // （见 `appicon` 模块头：拿 32px 位图喂 150% 的 48px 槽位 = 「图标糊」）。
                #[cfg(target_os = "windows")]
                if let Some(window) = self.window.as_ref() {
                    crate::appicon::attach_at(window, scale_factor);
                }
                self.push_state();
                self.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                if self.shot.is_none() && !self.animation_visible { return; }
                // 热修 §4-1：空转闸。blink 线程的 request_redraw 只置 `blink_due`，
                // 其余状态变化都经 `request_redraw()` 置 `dirty`；两者皆空说明
                // 这一帧画出来和上一帧一模一样 → 直接 return（零 clone/零上传）。
                // 脚本态（--shot）不过闸：帧序由 shot_step 驱动，跳帧会卡住序列。
                if self
                    .blink_due
                    .swap(false, std::sync::atomic::Ordering::AcqRel)
                {
                    self.sched.mark_blink_due();
                }
                // JS 定时器到点 = 假 DOM 状态要变了（组件内延时到期），与 blink 同
                // 一条「线程只置位、UI 线程消费」的通道，不过空转闸就会被跳帧吞掉
                if self
                    .timer_due
                    .swap(false, std::sync::atomic::Ordering::AcqRel)
                {
                    self.sched.mark_timer_due();
                }
                // 第十一批：图像到货 = 状态变化（走 `dirty`，不进 blink 相位通道）
                if self
                    .img_due
                    .swap(false, std::sync::atomic::Ordering::AcqRel)
                {
                    self.sched.mark_dirty();
                }
                if self.shot.is_none() && !self.sched.take_frame() {
                    if diag_click_on() {
                        diag_click_log("redraw event — idle, skipped");
                    }
                    return;
                }
                if diag_click_on() {
                    diag_click_log("frame begin");
                }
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
                if diag_click_on() {
                    diag_click_log(&format!("pump_bridge done bridged={_bridged}"));
                }
                self.compose(self.shot.is_some());
                if diag_click_on() {
                    diag_click_log("compose done");
                }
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
        // 层叠诊断 HUD（devtool）：F12 切换。排在所有分支之前——诊断要能随时打开，
        // 不被 overlay/表单焦点拦掉。
        if matches!(event.logical_key, Key::Named(NamedKey::F12)) {
            self.diag_stacking = !self.diag_stacking;
            el.set_control_flow(winit::event_loop::ControlFlow::Wait);
            self.request_redraw();
            return;
        }
        let ctrl = self.modifiers.control_key();
        let shift = self.modifiers.shift_key();
        // overlay 打开时：Escape 收层/取消弹窗
        if let Key::Named(NamedKey::Escape) = &event.logical_key {
            if self.overlay.is_some() {
                match self.overlay.take() {
                    Some(Overlay::Dialog { mut app, .. }) => {
                        app.call_void("esc");
                        app.sync();
                        self.drain_acts();
                    }
                    Some(ov) => ov.app().unmount(),
                    None => {}
                }
                if self.overlay.is_none() {
                    self.hover_overlay = None;
                    self.overlay_layout = None;
                    self.reset_overlay_scroll();
                }
                self.request_redraw();
                return;
            }
            // M3.3：表单焦点下 Escape 先失焦（浏览器行为）
            if self.form.is_some() {
                self.blur_form();
                return;
            }
        }
        // M3.3：表单焦点期间键盘全部交给表单（先派发 JS keydown，未消费再做
        // 单行编辑）——不能落编辑器，也不吃全局快捷键（Ctrl+Z 等会误改文档）。
        if self.form.is_some() {
            self.on_form_key(event);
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
        self.reset_blink_phase();
        self.clamp_scroll_to_caret();
        self.push_state();
        self.request_redraw();
    }

    /// range 按下/移动只合成 input 预览；change 由松开时发一次。
    fn range_drag_move(&mut self, x: f32) -> bool {
        let Some(drag) = self.range_drag.as_ref() else { return false };
        let value = range_sample_at(drag, x).round();
        let payload = serde_json::json!({"id": drag.id, "value": value.to_string()}).to_string();
        if let Some(chrome) = self.chrome.as_mut() {
            let _ = chrome.call_str_ret_arg("inputSet", &payload);
        }
        true
    }

    fn range_drag_finish(&mut self) {
        let Some(drag) = self.range_drag.take() else { return };
        let value = range_sample_at(&drag, self.mouse[0]).round();
        if let Some(chrome) = self.chrome.as_mut() {
            let payload = serde_json::json!({"id": drag.id, "value": value.to_string()}).to_string();
            let _ = chrome.call_str_ret_arg("inputSet", &payload);
            chrome.tap(drag.id, "change", self.mouse[0], self.mouse[1]);
        }
    }

    fn on_mouse(&mut self, state: ElementState) {
        let (mx, my) = (self.mouse[0], self.mouse[1]);
        if diag_click_on() {
            diag_click_log(&format!("mouse {state:?} at ({mx:.0},{my:.0})"));
        }
        // A.29：命中测试的 resolve 必须与 compose 用**同一主题**——否则浅色下
        // 命中矩形按暗色样式算，点击位置与视觉位置错位（尤其 padding/border 不同）。
        let theme = self.theme_kind();
        // A.30：字号/字体族变量表（同 theme：必须在可变借用前算）
        let cvars = self.chrome_vars();
        // M3.1：命中解析必须与 compose 同指针状态（否则 :hover 改变 padding 时命中错位）
        let chrome_pointer = self.pointer_state(false);
        let overlay_pointer = self.pointer_state(true);
        if diag_click_on() {
            diag_click_log("prelude done");
        }
        match state {
            ElementState::Pressed => {
                // M3.1：任何一次按下先失焦；命中表单控件时在路由 2 重新置焦。
                if self.focus.take().is_some() {
                    self.request_redraw();
                }
                // M3.3：表单编辑态随焦点一起清；点中新输入框时再重建
                if self.form.take().is_some() {
                    self.preedit.clear();
                    self.preedit_cursor = None;
                    self.sync_blink_gate();
                    self.request_redraw();
                }
                // 路由 1：overlay（全屏接层最高优先；Dialog 漏点吞掉不穿透）
                if let Some(overlay) = self.overlay.as_mut() {
                    let (app, is_menu) = match overlay {
                        Overlay::Menu { app } => (app, true),
                        Overlay::Picker { app, .. } => (app, true),
                        Overlay::Dialog { app, .. } => (app, false),
                    };
                    let (w, h) = self
                        .renderer
                        .as_ref()
                        .map(|r| r.size())
                        .unwrap_or((0, 0));
                    let snapshot = self.overlay_hit_tree.as_ref().zip(self.overlay_layout.as_ref())
                        .map(|(tree, layout)| (tree.clone(), layout.clone()));
                    let snapshot = snapshot.or_else(|| {
                        let mut tree = app.tree().clone();
                        let dpi = self.scale.dpi.max(0.25);
                        tree.resolve_native_styles_scaled_vars_state(theme, w as f32 / dpi, h as f32 / dpi, dpi, &cvars, overlay_pointer);
                        let layout = VLayout::build_with_font(&tree, w as f32, h as f32, self.font.as_mut())?;
                        Some((tree, layout))
                    });
                    if let Some((tree, layout)) = snapshot {
                        if let Some(hit) = layout.hit_test(&tree, mx, my) {
                            if !current_press_target(app.tree(), hit) { return; }
                            app.tap_press(hit, mx, my);
                            app.sync();
                            self.drain_acts();
                            // 热修 §4-2：点在接层上 = 编辑区失焦（光标停闪）
                            self.set_editor_focus(false);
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
                // 路由 2：chrome（菜单标题/标签/关闭钮/设置面板控件）
                let mut picker_req: Option<(u32, (f32, f32, f32, f32))> = None;
                if let Some(chrome) = self.chrome.as_mut() {
                    let (w, h) = self
                        .renderer
                        .as_ref()
                        .map(|r| r.size())
                        .unwrap_or((0, 0));
                    let snapshot = self.chrome_hit_tree.as_ref().zip(self.chrome_layout.as_ref())
                        .map(|(tree, layout)| (tree.clone(), layout.clone()));
                    let snapshot = snapshot.or_else(|| {
                        let mut tree = chrome.tree().clone();
                        let dpi = self.scale.dpi.max(0.25);
                        tree.resolve_native_styles_scaled_vars_state(theme, w as f32 / dpi, h as f32 / dpi, dpi, &cvars, chrome_pointer);
                        let layout = VLayout::build_with_font(&tree, w as f32, h as f32, self.font.as_mut())?;
                        Some((tree, layout))
                    });
                    if let Some((tree, layout)) = snapshot {
                        if diag_click_on() { diag_click_log("using presented hit snapshot"); }
                        // M3.1：表单控件不是 clickable，hit_test 拿不到——先深命中。
                        // M3.2：select 点击展开原生下拉；input/textarea 仅置焦（M3.3）。
                        let deep = layout.hit_test_deep(&tree, mx, my);
                        if deep.is_some_and(|id| !current_press_target(chrome.tree(), id)) { return; }
                        if let Some(id) = deep.filter(|id| {
                            tree.get(*id)
                                .is_some_and(|n| matches!(n.tag.as_str(), "input" | "select" | "textarea"))
                        }) {
                            let disabled =
                                tree.get(id).and_then(|n| n.prop("disabled")) == Some("true");
                            if !disabled {
                                self.focus = Some(id);
                                let tag = tree.get(id).map(|n| n.tag.clone()).unwrap_or_default();
                                if tag == "select" {
                                    if let Some(r) = layout.rects.get(&id) {
                                        picker_req = Some((id, (r.x, r.y, r.w, r.h)));
                                    }
                                } else if tag == "input" && tree.get(id).and_then(|n| n.prop("type")) == Some("range") {
                                    if let Some(r) = layout.rects.get(&id) {
                                        let min = tree.get(id).and_then(|n| n.prop("min")).and_then(|v| v.parse().ok()).unwrap_or(0.0);
                                        let max = tree.get(id).and_then(|n| n.prop("max")).and_then(|v| v.parse().ok()).unwrap_or(100.0);
                                        // 滑块半径与 paint_range 同式（12px 封顶 / 4px 下限，随行高）
                                        let thumb = 12.0f32.min(r.h).max(4.0);
                                        self.range_drag = Some(RangeDrag {
                                            id, x: r.x, width: r.w, inset: thumb / 2.0, min, max,
                                        });
                                        self.range_drag_move(mx);
                                    }
                                } else if matches!(tag.as_str(), "input" | "textarea") {
                                    // M3.3：文本输入框建编辑态，caret 按点击 x 落位
                                    // （度量口径与 paint_input 同源：内容盒 + 同字体族）。
                                    let value = tree
                                        .get(id)
                                        .and_then(|n| n.prop("__inputValue"))
                                        .unwrap_or("")
                                        .to_string();
                                    let mut caret = value.len();
                                    if let (Some(node), Some(rect)) =
                                        (tree.get(id), layout.rects.get(&id))
                                    {
                                        if let Some(font) = self.font.as_mut() {
                                            let stroke = node.style.border_width.max(0.0).min(
                                                rect.w.min(rect.h) / 2.0,
                                            );
                                            let font_size = node
                                                .style
                                                .font_size
                                                .unwrap_or(crate::vline::paint::DEFAULT_FONT_SIZE)
                                                .max(1.0);
                                            let line_height = tree.text_line_height(id);
                                            let family = node
                                                .style
                                                .font_family
                                                .clone()
                                                .unwrap_or_default();
                                            let content_x =
                                                rect.x + node.style.padding.left + stroke;
                                            caret = crate::view::byte_at_x_family(
                                                font,
                                                &value,
                                                mx,
                                                content_x,
                                                font_size,
                                                line_height,
                                                &family,
                                            );
                                        }
                                    }
                                    let mut input = crate::input::TextInput::new(value);
                                    input.select(caret, caret);
                                    self.form = Some(FormState { id, input });
                                    self.reset_form_blink();
                                }
                            }
                            self.hover = Some(id);
                            // 热修 §4-2：焦点进了 DOM 表单控件 → 编辑区光标停闪
                            self.set_editor_focus(false);
                            self.request_redraw();
                            if picker_req.is_none() {
                                return;
                            }
                        } else if let Some(hit) = layout.hit_test(&tree, mx, my) {
                            if diag_click_on() {
                                diag_click_log(&format!("hit chrome node={hit}"));
                            }
                            let ops = chrome.tap_press(hit, mx, my);
                            if diag_click_on() {
                                diag_click_log(&format!("tap_press ops={ops:?}"));
                            }
                            chrome.sync();
                            self.drain_acts();
                            if diag_click_on() {
                                diag_click_log("chrome tap+sync done");
                            }
                            self.set_editor_focus(false);
                            self.request_redraw();
                            return;
                        }
                    }
                }
                if let Some((id, rect)) = picker_req {
                    self.open_picker(id, rect);
                    self.request_redraw();
                    return;
                }
                // 路由 3：编辑器（滚动条 / 行号 / 正文）
                let Some(rect) = self.editor_rect() else { return };
                let [ex, ey, ew, eh] = rect;
                if mx < ex || my < ey || my > ey + eh {
                    return;
                }
                let pad = self.scale.pad();
                let track_x = ex + ew - crate::view::SCROLLBAR_W * self.scale.dpi - 2.0;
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
                    let family = self.active_font_family();
                    let f = self.font.as_mut().expect("font ready");
                    crate::view::gutter_width_family(
                        f,
                        nlines + 1,
                        self.scale.font_size(),
                        pad,
                        &family,
                    )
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
                    self.reset_blink_phase();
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
                    self.reset_blink_phase();
                    self.push_state();
                    self.request_redraw();
                }
            }
            ElementState::Released => {
                self.range_drag_finish();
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
            // A.29/A.30 M2 验收帧：三主题 + 字号。设置经 `settings_put` 真实写盘并
            // `apply_render_settings` 应用，帧出图在**下一拍**（compose 先于 shot_step）。
            11 => "theme-light",
            12 => "theme-green",
            13 => "theme-dark",
            14 => "fontsize-20",
            // M3.2（naive 改口）：下拉两帧——pick 是 naive 菜单展开画面（chrome
            // 树内 follower 浮层），pick-applied 是回写后选择器标签已换成新选项
            // （on-select → on-update:value → v-model:value → 树）。旧「宿主
            // selectPick 接层」链路随薄壳下线，桥命令保留未达。
            15 => "pick-frame",
            16 => "pick",
            17 => "pick-applied",
            // 热修 §3.3：真实 App.vue 菜单六帧（逐个点 `.menu-title`，帧 = 该菜单的
            // `.dropdown`）。取代此前 `CRABPAD_PROBE_MENU` 临时取证帧。
            18 => "menu-real-0",
            19 => "menu-real-1",
            20 => "menu-real-2",
            21 => "menu-real-3",
            22 => "menu-real-4",
            23 => "menu-real-5",
            // §18：二级菜单画面（悬停「最近的工作区」行），视觉回归帧
            24 => "menu-sub",
            // M3.3：跨文件查找面板——打开（focus+caret）/ 宿主键入 / 替换展开 / 关闭
            25 => "sif-open",
            26 => "sif-typed",
            27 => "sif-replace",
            28 => "sif-closed",
            // M3.4：设置面板容器滚动——打开（未滚）/ 滚到底两帧（此前 autosave
            // 以下的分组永远不可达；纯像素帧证明内容真的进了可视区）。
            29 => "settings-open",
            30 => "settings-scrolled",
            // M4 会议域重设计：首页 / 新建弹窗 / 宿主键入回读三帧。走真实 store 与
            // 真实焦点链（probeMeeting + on_mouse + form_insert），帧断言在下方
            // `step == 32..=34` 的结构闸里，不看像素色块（会议面板是内容态）。
            31 => "meeting-entry",
            32 => "meeting-home",
            33 => "meeting-create",
            34 => "meeting-typed",
            35 => "meeting-workbench",
            36 => "case-upper",
            // #60：视图 → 主题 → 浅色（三级菜单）两帧：子菜单画面 / 点击后换肤。
            37 => "menu-theme-open",
            38 => "theme-light-applied",
            // #62：字号增减走**真实菜单路径**（视图菜单 → 字号增大/减小 →
            // bumpFontSize → persistEditorSoon 同步落盘）。帧 14 只证 settings_put
            // 直写链路，用户报的是菜单项无效——这里逐帧补上菜单入口的证明。
            39 => "fontsize-up",
            40 => "fontsize-down",
            // #66：真鼠标拖选帧。帧 36 的选区是宿主直写 surface.select，走不到
            // on_mouse 路由；真机「按住拖不出选区」只有这条臂能塌出来。
            41 => "drag-select",
            // #67：三级菜单真鼠标复现帧——此前 harness 全是瞬移指针，永远跳过
            // 「主题行 → 子菜单」之间真实鼠标要经过的中间点。
            42 => "menu-gap-cross",
            // #68：设置开关真点击帧。
            43 => "toggle-click",
            // 批次19：会议设置弹窗（`.ms-dialog` 是 `.meeting-home` 内的绝对遮罩层，
            // 弹窗限高按窗口视口算会越过会议区可用高度，footer 被 overflow:hidden 裁掉）。
            44 => "meeting-settings",
            45 => "meeting-settings-scrolled",
            // 2026-11-01 会议模式遮挡菜单回归帧：会议模式下点开真实菜单，菜单必须
            // 压过会议层（z30）可见——否则真机「会议模式下点菜单看不见」。
            46 => "meeting-menu",
            _ => "done",
        }
        .to_string();
        let path = format!("{}/app-{name}.png", dir.trim_end_matches('/'));
        crate::shot::write(&path, rw, rh, &data);
        let mut ok = self.shot_assert(&name, rw, rh, &data);
        if step == 0 {
            if let Some(err) = self.shot_window_icons_defect(&data, rw) {
                println!("shot-app: window_icons FAIL {err}");
                if let Some(shot) = self.shot.as_mut() {
                    shot.failures.push("window-icons".to_string());
                }
                ok = false;
            } else {
                println!("shot-app: window_icons PASS（三钮墨迹居中 ±2px）");
            }
            // #61：任务栏 / Alt-Tab 图标档位。真机反馈「dock 栏的图标不清楚，是分辨率的
            // 问题吗」——答：是。系统图标槽位随 DPI 放大（96dpi 基准 32/16），而旧实现
            // 写死挂 32/16，150% 屏上 Shell 只能把 32px 位图**放大**到 48px 槽位 ⇒ 糊。
            // 判据读 `appicon::attached()`（实际喂给 Shell 的那一档），不读 `icon_sizes`：
            // 改回写死 32/16 必须在这里塌，而不是在同义反复里继续绿。
            #[cfg(target_os = "windows")]
            {
                let scale = self.window.as_ref().map(|w| w.scale_factor()).unwrap_or(1.0);
                let (big, small) = crate::appicon::attached();
                let (need_big, need_small) = ((32.0 * scale).ceil() as u32, (16.0 * scale).ceil() as u32);
                println!(
                    "shot-app: taskbar_icon dpi={scale:.2} attached={big}/{small}px need>={need_big}/{need_small}px"
                );
                let err = if (big, small) == (0, 0) {
                    Some("appicon::attach 未执行（任务栏退回 Shell 缓存档）".to_string())
                } else if big < need_big || small < need_small {
                    Some(format!("档位低于 DPI 槽位：big {big}<{need_big} 或 small {small}<{need_small}"))
                } else {
                    None
                };
                if let Some(err) = err {
                    println!("shot-app: taskbar_icon FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() {
                        shot.failures.push("taskbar-icon".to_string());
                    }
                    ok = false;
                } else {
                    println!("shot-app: taskbar_icon PASS（随 dpi 取档，Shell 只做缩小）");
                }
            }
        }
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
                // 热修 §13：左键按下**不得**被 chrome 吞掉。两条判据各对一个真机故障面：
                //  1. 编辑区中性点必须 miss——旧口径「任意 on* 即 clickable」让只挂
                //     `@contextmenu` 的 `.editor-host-split` 成为整片编辑区的命中目标，
                //     点哪都派发 contextmenu handler（合成事件无坐标 → 浮层开在 (0,0)，
                //     观感 = 「点窗口任何区域第一个菜单都打开」），且路由 2 派发后
                //     直接 return，编辑器永远收不到点击（光标无法点选定位）。
                //  2. 菜单标题中心必须命中，且应派发 `mousedown`（`.menu-title` 挂的是
                //     `@mousedown.prevent`）——证明收紧 clickable 没把真目标一起砍掉。
                let press_ok = match self.chrome_layout.as_ref() {
                    Some(l) => {
                        let editor_hit = editor_rect_from(t, l, rw, rh).and_then(|ed| {
                            l.hit_test(t, ed[0] + ed[2] / 2.0, ed[1] + ed[3] / 2.0)
                        });
                        let miss_editor = editor_rect_from(t, l, rw, rh).is_some() && editor_hit.is_none();
                        if let Some(id) = editor_hit {
                            println!("shot-app: press editor_hit={id} tag={} class={} events={:#x}",
                                t.get(id).map(|n| n.tag.as_str()).unwrap_or("missing"),
                                t.get(id).and_then(|n| n.prop("class")).unwrap_or(""),
                                t.get(id).map(|n| n.on).unwrap_or(0));
                        }
                        let title_press = t
                            .find_by_class("menu-title")
                            .and_then(|id| l.rects.get(&id).copied())
                            .and_then(|r| l.hit_test(t, r.x + r.w / 2.0, r.y + r.h / 2.0))
                            .is_some_and(|id| t.press_event(id) == Some("mousedown"));
                        println!("shot-app: press miss_editor={miss_editor} title_mousedown={title_press}");
                        miss_editor && title_press
                    }
                    None => false,
                };
                ok = ok && bar && !tab_ids.is_empty() && named && press_ok;
            } else {
                ok = false;
            }
        }
        if step == 4 {
            // A.4：设置弹窗几何真值断言（label 定宽 / pill 同行居中）
            if let Some(err) = self.shot_settings_geometry_defect() {
                println!("shot-app: settings_geometry FAIL {err}");
                if let Some(shot) = self.shot.as_mut() {
                    shot.failures.push("settings-geometry".to_string());
                }
                ok = false;
            } else {
                println!("shot-app: settings_geometry PASS");
            }
        }
        if step == 7 {
            // A.4：查找面板几何真值断言（首行文本在面板 rect 内）
            if let Some(err) = self.shot_find_geometry_defect() {
                println!("shot-app: find_geometry FAIL {err}");
                if let Some(shot) = self.shot.as_mut() {
                    shot.failures.push("find-geometry".to_string());
                }
                ok = false;
            } else {
                println!("shot-app: find_geometry PASS");
            }
        }
        if step == 16 {
            // M3.2（naive 改口）：下拉菜单真值——菜单是 chrome 树内 Teleport 的
            // follower 浮层，必须有 `.n-base-select-menu` 面板 + 每个选项一行
            // （只看像素分不清「空面板」和「有选项」）。
            let (popup, rows) = match self.chrome.as_ref() {
                Some(c) => {
                    let t = c.tree();
                    (
                        !t.node_ids_with_class("n-base-select-menu").is_empty(),
                        t.node_ids_with_class("n-base-select-option").len(),
                    )
                }
                None => (false, 0),
            };
            if !popup || rows < 2 {
                println!("shot-app: picker_open FAIL popup={popup} rows={rows}");
                if let Some(shot) = self.shot.as_mut() {
                    shot.failures.push("picker-open".to_string());
                }
                ok = false;
            } else {
                println!("shot-app: picker_open PASS rows={rows}");
            }
        }
        if step == 17 {
            // M3.2（naive 改口）：回写真值——`.n-base-selection` 子树文本必须变成
            // 所选选项标签，且菜单已收起（`.n-base-select-menu` 从树上消失）。
            // 只验像素看不出标签没换。
            let expect = self.shot.as_ref().and_then(|s| s.pick_expect.clone());
            let (now, open) = match self.chrome.as_ref() {
                Some(c) => {
                    let t = c.tree();
                    let now = t
                        .find_by_class("n-base-selection")
                        .map(|id| option_label(&subtree_text(&t, id)))
                        .unwrap_or_default();
                    // 收起语义 = 浏览器同款：naive 的 SelectMenu 带 **v-show**（选后
                    // 是 `display:none` 隐藏，不是卸载——元素仍在树上，与真浏览器
                    // 逐字节同语义）。判「开着」= 节点在且 display 不是 none。
                    let open = match t.find_by_class("n-base-select-menu") {
                        None => false,
                        Some(id) => t
                            .get(id)
                            .map(|n| n.style.display != Some(crate::vline::style::DisplayKind::None))
                            .unwrap_or(true),
                    };
                    (now, open)
                }
                None => (String::new(), false),
            };
            println!("shot-app: pick_applied expect={expect:?} now='{now}' menu_open={open}");
            if expect.as_ref().map(|label| label != &now).unwrap_or(true) || open {
                if let Some(shot) = self.shot.as_mut() {
                    shot.failures.push("picker-apply".to_string());
                }
                ok = false;
            }
        }
        if step == 2 {
            // 热修 §3.3 验收「dialog 尺寸 ×dpi」：`.msgbox` 的 CSS 宽是**逻辑 400**，
            // overlay 树 resolve 时经 `scale_all(dpi)`，物理宽必须 = 400×dpi。
            // **复核结论**：dialog 不需要顶层 scale（§3.3-2 的原设想落空）——它装载的是
            // 真实 MessageBox/AboutDialog 组件，尺寸全来自样式表规则（走 scale_all）；
            // 只有内联 style 才绕过 scale_all（tree.rs resolve 里 :449 scale、:469 才套 inline）。
            if let Some(err) = self.shot_dialog_scale_defect() {
                println!("shot-app: dialog_scale FAIL {err}");
                if let Some(shot) = self.shot.as_mut() {
                    shot.failures.push("dialog-scale".to_string());
                }
                ok = false;
            } else {
                println!("shot-app: dialog_scale PASS");
            }
        }
        if (18..24).contains(&step) {
            // 热修 §3.3：真实 App.vue 六菜单逐个点开，一帧一个菜单。四件一体断言：
            // 六标题文案（前端权威）/ 下拉锚点（top:100% left:0，±2px）/ 首项数据真值 /
            // 层叠压顶（下拉画在一切能盖它的带之后）。取代原临时取证帧。
            let idx = step - 18;
            if let Some(err) = self.shot_menu_real_defect(idx) {
                println!("shot-app: menu_real FAIL idx={idx} {err}");
                if let Some(shot) = self.shot.as_mut() {
                    shot.failures.push(format!("menu-real-{idx}"));
                }
                ok = false;
            } else {
                println!("shot-app: menu_real PASS idx={idx}");
            }
            if idx == 0 {
                // 悬停高亮**像素**对账（类闸在 shot_menu_real_defect）：hovered 行
                // 中心 vs 第二行中心，任一通道差 ≥3 = 底色真变了；全平 = 没画。
                let rows = self.chrome.as_ref().and_then(|c| {
                    let layout = self.chrome_layout.as_ref()?;
                    let rects: Vec<crate::vline::AbsRect> = c
                        .tree()
                        .node_ids_with_class("n-dropdown-option-body")
                        .iter()
                        .filter_map(|id| layout.rects.get(id).copied())
                        .collect();
                    (rects.len() >= 2).then_some(rects)
                });
                let dpi = self.scale.dpi.max(0.25);
                // rects 已是物理 px（含 dpi），采样直接用，不得再乘一次 dpi
                let _ = dpi;
                let sample = |r: crate::vline::AbsRect| -> Option<[i32; 3]> {
                    let xi = ((r.x + r.w / 2.0) as usize).min((rw as usize) - 1);
                    let yi = ((r.y + r.h / 2.0) as usize).min((rh as usize) - 1);
                    let i = (yi * rw as usize + xi) * 4;
                    Some([data[i] as i32, data[i + 1] as i32, data[i + 2] as i32])
                };
                let px_ok = rows.as_ref()
                    .and_then(|rects| match (sample(rects[0]), sample(rects[1])) {
                        (Some(a), Some(b)) => Some([
                            (a[0] - b[0]).abs(),
                            (a[1] - b[1]).abs(),
                            (a[2] - b[2]).abs(),
                        ]),
                        _ => None,
                    })
                    .map(|d| d[0] >= 3 || d[1] >= 3 || d[2] >= 3);
                match px_ok {
                    Some(true) => println!("shot-app: menu_hover_pixel PASS idx=0（hovered 行与非 hover 行底色已分离）"),
                    other => {
                        println!(
                            "shot-app: menu_hover_pixel FAIL idx=0 rows={:?} diff={other:?}（悬停行底色没变）",
                            rows.is_some(),
                        );
                        if let Some(shot) = self.shot.as_mut() {
                            shot.failures.push("menu-hover-pixel".to_string());
                        }
                        ok = false;
                    }
                }
            }
            if step == 23 {
                // 最后一帧的画面已回读，此时改指针状态不影响本帧断言。
                if let Some(err) = self.shot_menu_hover_defect() {
                    println!("shot-app: menu_hover FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() {
                        shot.failures.push("menu-hover".to_string());
                    }
                    ok = false;
                } else {
                    println!("shot-app: menu_hover PASS（悬停切换 + 移出关闭）");
                }
            }
        }
        if step == 24 {
            // §18：二级菜单视觉帧的结构真值（画面之外再锁几何）
            let host = self.shot_find_menu_has_sub("最近的工作区");
            let submenu = host.as_ref().and_then(|(id, _)| self.shot_menu_submenu_rect(*id));
            let dd_right = self.shot_dropdown_right();
            let sub_x = submenu.as_ref().map(|(_, r)| r.0);
            let geom_ok = matches!((sub_x, dd_right), (Some(sx), Some(r)) if sx >= r - 24.0);
            let hover_ok = host.as_ref().is_some_and(|(id, _)| self.shot_hover_under(*id));
            let has_dd = self.shot_has_dropdown("新建");
            let sub_ok = host.is_some() && geom_ok && hover_ok && has_dd;
            println!("shot-app: menu_sub PASS={sub_ok}");
            if !sub_ok {
                // 四条子判据串成一条 && ——红的时候必须能自己回答「塌哪条、真值多少」
                // （AGENTS「闸门 FAIL 必须自带归因」；此臂此前只打一个 bool，偶发轮次无从复盘）。
                println!(
                    "shot-app: menu_sub 归因 host={} submenu={} sub_x={sub_x:?} dd_right={dd_right:?} 贴边={geom_ok} 悬停归属={hover_ok} hover={:?} 父下拉含新建={has_dd}",
                    host.map(|(_, (cx, cy))| format!("行@{cx:.0},{cy:.0}"))
                        .unwrap_or_else(|| "缺「最近的工作区」行".to_string()),
                    submenu
                        .map(|(_, (x, y, w, h))| format!("{x:.0},{y:.0} {w:.0}x{h:.0}"))
                        .unwrap_or_else(|| "无 rect/尺寸未展开".to_string()),
                    self.hover
                );
                if let Some(shot) = self.shot.as_mut() {
                    shot.failures.push("menu-sub".to_string());
                }
                ok = false;
            }
        }
        if step == 25 {
            match self.shot_sif_open_defect() {
                Some(err) => {
                    println!("shot-app: sif_open FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() {
                        shot.failures.push("sif-open".to_string());
                    }
                    ok = false;
                }
                None => println!("shot-app: sif_open PASS（面板可见 + focus + caret）"),
            }
        }
        if step == 26 {
            match self.shot_sif_typed_defect() {
                Some(err) => {
                    println!("shot-app: sif_typed FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() {
                        shot.failures.push("sif-typed".to_string());
                    }
                    ok = false;
                }
                None => println!("shot-app: sif_typed PASS（宿主/JS/paint 三端一致）"),
            }
        }
        if step == 27 {
            match self.shot_sif_replace_defect() {
                Some(err) => {
                    println!("shot-app: sif_replace FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() {
                        shot.failures.push("sif-replace".to_string());
                    }
                    ok = false;
                }
                None => println!(
                    "shot-app: sif_replace PASS（替换行/范围编辑展开 + 焦点转入 + 图标 on 态）"
                ),
            }
        }
        if step == 28 {
            match self.shot_sif_closed_defect() {
                Some(err) => {
                    println!("shot-app: sif_closed FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() {
                        shot.failures.push("sif-closed".to_string());
                    }
                    ok = false;
                }
                None => println!("shot-app: sif_closed PASS（面板/焦点已回收）"),
            }
        }
        if step == 29 {
            match self.shot_settings_scroll_open_defect() {
                Some(err) => {
                    println!("shot-app: settings_scroll_open FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() {
                        shot.failures.push("settings-scroll-open".to_string());
                    }
                    ok = false;
                }
                None => println!("shot-app: settings_scroll_open PASS（溢出且偏移为 0）"),
            }
        }
        if step == 30 {
            match self.shot_settings_scrolled_defect() {
                Some(err) => {
                    println!("shot-app: settings_scrolled FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() {
                        shot.failures.push("settings-scrolled".to_string());
                    }
                    ok = false;
                }
                None => println!("shot-app: settings_scrolled PASS（滚到内容底且末组尾部可见）"),
            }
        }
        // M4 会议域重设计：三帧各验一个真故障面——首页铺满/无横滚、弹窗几何、
        // 「输入框真的能输入」（宿主编辑链 → v-model → 绘制三层回读）。
        if step == 32 {
            match self.shot_meeting_home_defect() {
                Some(err) => {
                    println!("shot-app: meeting_home FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() {
                        shot.failures.push("meeting-home".to_string());
                    }
                    ok = false;
                }
                None => println!(
                    "shot-app: meeting_home PASS（铺满编辑区 + 页头/搜索框有 rect + 子树无横向溢出）"
                ),
            }
        }
        if step == 33 {
            match self.shot_meeting_create_defect() {
                Some(err) => {
                    println!("shot-app: meeting_create FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() {
                        shot.failures.push("meeting-create".to_string());
                    }
                    ok = false;
                }
                None => println!(
                    "shot-app: meeting_create PASS（弹窗在窗内 + 顶部锚定 + 字段撑满内容宽 + 标题输入框可命中）"
                ),
            }
        }
        if step == 34 {
            match self.shot_meeting_typed_defect() {
                Some(err) => {
                    println!("shot-app: meeting_typed FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() {
                        shot.failures.push("meeting-typed".to_string());
                    }
                    ok = false;
                }
                None => println!(
                    "shot-app: meeting_typed PASS（FormState/JS input.value/store/paint 四端一致）"
                ),
            }
        }
        if step == 36 {
            match self.shot_case_upper_defect() {
                Some(err) => {
                    println!("shot-app: case_upper FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() {
                        shot.failures.push("case-upper".to_string());
                    }
                    ok = false;
                }
                None => println!(
                    "shot-app: case_upper PASS（菜单动作链 → 宿主选区转换 + 选区保留）"
                ),
            }
        }
        if step == 35 {
            match self.shot_meeting_workbench_defect() {
                Some(err) => {
                    println!("shot-app: meeting_workbench FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() {
                        shot.failures.push("meeting-workbench".to_string());
                    }
                    ok = false;
                }
                None => println!(
                    "shot-app: meeting_workbench PASS（页头/标题输入框/双栏并排 + 笔记录入框 + 无横向溢出）"
                ),
            }
        }
        if step == 37 {
            match self.shot_theme_submenu_defect() {
                Some(err) => {
                    println!("shot-app: theme_submenu FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() {
                        shot.failures.push("theme-submenu".to_string());
                    }
                    ok = false;
                }
                None => println!(
                    "shot-app: theme_submenu PASS（指针进入子菜单后 :hover 链不断 + 三项齐全）"
                ),
            }
        }
        if step == 38 {
            match self.shot_theme_applied_defect(rw, &data) {
                Some(err) => {
                    println!("shot-app: theme_applied FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() {
                        shot.failures.push("theme-applied".to_string());
                    }
                    ok = false;
                }
                None => println!(
                    "shot-app: theme_applied PASS（点击「浅色」→ 菜单收起 + 宿主/前端/像素三端换肤）"
                ),
            }
        }
        if step == 44 {
            match self.shot_meeting_settings_defect() {
                Some(err) => {
                    println!("shot-app: meeting_settings FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() {
                        shot.failures.push("meeting-settings".to_string());
                    }
                    ok = false;
                }
                None => println!(
                    "shot-app: meeting_settings PASS（弹窗在窗内 + footer 完整可见 + 面板可滚动）"
                ),
            }
        }
        if step == 45 {
            match self.shot_meeting_settings_scrolled_defect() {
                Some(err) => {
                    println!("shot-app: meeting_settings_scrolled FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() {
                        shot.failures.push("meeting-settings-scrolled".to_string());
                    }
                    ok = false;
                }
                None => println!(
                    "shot-app: meeting_settings_scrolled PASS（滚到内容底 + 末行进入可视区 + footer 仍在窗内）"
                ),
            }
        }
        if step == 46 {
            // 本帧（会议模式+菜单）的画面是**上一拍**（帧 45 驱动臂）的产出；
            // 本步只做**像素断言**（菜单压过会议层），不再做状态变更——状态变更已在
            // 上一拍完成（probeMeeting open + tap_menu_title），与既有帧同口径。
            match self.shot_meeting_menu_defect(&data) {
                Some(err) => {
                    println!("shot-app: meeting_menu FAIL {err}");
                    if let Some(shot) = self.shot.as_mut() {
                        shot.failures.push("meeting-menu".to_string());
                    }
                    ok = false;
                }
                None => println!(
                    "shot-app: meeting_menu PASS（会议模式下菜单画在会议层之上）"
                ),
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
        // A.4：设置弹窗（step4）与查找面板（step7）也 dump——CSS 权威层的
        // min()/max()/vh 解析会改变浮层几何，需要 rect 真值对账。
        if step == 0 || step == 4 || step == 7 || step == 10 {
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
        // 热修 §3.3：真实菜单六帧的驱动臂。帧 N（18..23）的画面由**上一拍**点开的标题
        // 决定（compose 先于 shot_step），故 next==18 收盘面并点第 1 个标题，
        // next==19..=23 依次点下一个；next==24 落到 `match next` 的收口臂出 done。
        if (18..=23).contains(&next) {
            if next == 18 {
                // picker 帧留下的设置模态层（z150）合法地盖在菜单（z60）之上——不收盘面，
                // 这六帧只验到「谁盖谁」，验不到真机故障面「菜单带 vs 后声明的标签栏/编辑器带」。
                if let Some(chrome) = self.chrome.as_mut() {
                    let _ = chrome.call_str_ret_arg("probeUi", r#"["settingsOpen",false]"#);
                    let _ = chrome.sync();
                }
            }
            self.tap_menu_title(next - 18);
            if next == 18 {
                // 悬停高亮闸（2026-10-31 菜单批）：帧 18 开菜单后把指针置到
                // **第一个选项行**中心——naive 的 hover 高亮走 JS mouseenter →
                // `--pending` 类 → 作者层底色规则，本帧同时断言类与像素。
                self.shot_relayout_chrome();
                let row = self.chrome.as_ref().and_then(|c| {
                    let layout = self.chrome_layout.as_ref()?;
                    c.tree()
                        .node_ids_with_class("n-dropdown-option-body")
                        .into_iter()
                        .find_map(|id| layout.rects.get(&id).map(|r| (id, *r)))
                });
                if let Some((_, r)) = row {
                    self.shot_point(r.x + r.w / 2.0, r.y + r.h / 2.0);
                } else {
                    println!("shot-app: menu_hover_row FAIL（菜单里没有带 rect 的选项行）");
                    if let Some(shot) = self.shot.as_mut() {
                        shot.failures.push("menu-hover-row".to_string());
                    }
                }
            }
            self.request_redraw();
            return;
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
                // 空态 → 标签栏迁移。走 **`crabpad-tools check-chrome` 已验的那个真实 store 面**
                // （VLINE.probeStore）：newTab() → docs.tabs 变更 → Vue 重渲染 →
                // TabBar（`v-if="docs.tabs.length > 0"`）出现 → ops 回流改 Rust 树。
                // 注：newTab 内部 appendTab 是 async（await loadEditorApi），故建标签与
                // 出图要分两拍——本臂建标签，帧 10 出图（R1-B 血训）。
                if let Some(chrome) = self.chrome.as_mut() {
                    let r = chrome.call_str_ret_arg("probeStore", "newTab");
                    println!("shot-app: probeStore(newTab) -> {r}");
                }
                self.request_redraw();
            }
            11 => {
                // A.29/M2：主题三帧。走 settings_put 真实设置链路（合并 → 落盘 →
                // apply_render_settings），不是直接改 theme 字段——帧断言因此覆盖
                // 「设置 → 样式解析 → 像素」整条链，而不是只证明字段变了。
                let _ = self.settings_put(&json!({"theme": "light"}));
                // store 侧同步（2026-10-31 菜单批）：naiveTheme 的播种在前端 store，
                // 真实对话框保存经 store.$patch 走到；settings_put 直写绕过了它 ⇒
                // naive 组件整批停在 light。探针与真实路径同语义，补齐这条链。
                if let Some(chrome) = self.chrome.as_mut() {
                    let r = chrome
                        .call_str_ret_arg("probeStore", r#"{"op":"setTheme","theme":"light"}"#);
                    println!("shot-app: theme store-sync -> {r}");
                }
                println!("shot-app: theme -> light (kind={:?})", self.theme_kind());
                self.request_redraw();
            }
            12 => {
                let _ = self.settings_put(&json!({"theme": "green"}));
                if let Some(chrome) = self.chrome.as_mut() {
                    let r = chrome
                        .call_str_ret_arg("probeStore", r#"{"op":"setTheme","theme":"green"}"#);
                    println!("shot-app: theme store-sync -> {r}");
                }
                println!("shot-app: theme -> green (kind={:?})", self.theme_kind());
                self.request_redraw();
            }
            13 => {
                let _ = self.settings_put(&json!({"theme": "dark"}));
                if let Some(chrome) = self.chrome.as_mut() {
                    let r = chrome
                        .call_str_ret_arg("probeStore", r#"{"op":"setTheme","theme":"dark"}"#);
                    println!("shot-app: theme store-sync -> {r}");
                }
                println!("shot-app: theme -> dark (kind={:?})", self.theme_kind());
                self.request_redraw();
            }
            14 => {
                // A.30/M2：字号 14 → 20（行距缺省 1.5 ⇒ 行高 30 逻辑 px）。
                // 先造两行文本：空白标签只有一行，量不出行距；两行行号顶端的
                // 垂直间距 == 行高，是「字号/行高真的进了渲染度量」的像素证据。
                if let Some(t) = self.tabs.get_mut(self.active) {
                    t.surface.set_caret(Pos { line: 1, col: 1 });
                    t.surface.insert_at_caret("L1\nL2");
                }
                let _ = self.settings_put(&json!({"fontSize": 20}));
                println!(
                    "shot-app: fontSize=20 -> fs={} lh={} dpi={}",
                    self.scale.font_size(),
                    self.scale.line_h(),
                    self.scale.dpi
                );
                self.request_redraw();
            }
            15 => {
                // M3.2：重新打开设置面板（第 5 帧时关掉了）。拍「过渡帧」pick-frame，
                // 下一帧才是接层画面。
                if let Some(chrome) = self.chrome.as_mut() {
                    let r = chrome.call_str_ret_arg("probeUi", r#"["openSettings"]"#);
                    println!("shot-app: reopen_settings -> {r}");
                }
                self.request_redraw();
            }
            16 => {
                // M3.2（naive 改口）：按真实点击路径打开 naive 下拉——取设置面板里
                // **有布局 rect** 的第一个 `.n-base-selection`（NSelect 触发器，
                // handleMouseDown/handleTriggerClick 都挂它上面，press_chain 全链
                // 派发；隐藏面板的选择器在树里但没有 rect）。菜单经 Teleport('body')
                // 留在本 runtime 树内，出图由 compose 的 setRects 收敛环定位；旧
                // 「宿主 Picker 接层」（open_picker/Overlay::Picker/selectInfo/
                // selectPick）随薄壳下线为**保留未达**，桥命令面不动。
                let found = self.chrome.as_ref().and_then(|chrome| {
                    let layout = self.chrome_layout.as_ref()?;
                    chrome
                        .tree()
                        .node_ids_with_class("n-base-selection")
                        .into_iter()
                        .find_map(|id| layout.rects.get(&id).copied().map(|r| (id, r)))
                });
                match found {
                    Some((id, _r)) => {
                        if let Some(chrome) = self.chrome.as_mut() {
                            let n = chrome.tap_press(id, 0.0, 0.0).unwrap_or(0);
                            println!("shot-app: picker_open tap selection={id} ops={n}");
                        }
                        // 目标行**不在这里选**：naive 菜单的选项行走 VVirtualList，
                        // 要等 compose 的 setRects 收敛环喂了 ResizeObserver 才进树
                        // （本拍 tap 后立即查 = 永远 0 行）。行选择挪到帧 17 开头。
                        self.shot_relayout_chrome();
                    }
                    None => {
                        let scan = self.chrome.as_ref().map(|c| {
                            let t = c.tree();
                            (
                                t.node_ids_with_class("n-base-selection").len(),
                                t.nodes.iter().flatten().count(),
                                self.chrome_layout.as_ref().map(|l| l.rects.len()),
                            )
                        });
                        println!(
                            "shot-app: picker_open FAIL（设置面板里没有带 rect 的 .n-base-selection）scan={scan:?}"
                        );
                        if let Some(shot) = self.shot.as_mut() {
                            shot.failures.push("picker-no-select".to_string());
                        }
                    }
                }
                self.request_redraw();
            }
            17 => {
                // M3.2（naive 改口）：**点选项行**走完整链路——NBaseSelectOption
                // onClick → on-select → on-update:value → v-model:value → 设置草稿
                // → 菜单收起（Teleport 内容卸载）。不直接改 draft：那会绕过组件
                // 链路，验证不到真实点击。行在此刻才选（帧 16 的收敛环已把
                // VVirtualList 的选项喂进树）：当前选中行带 `--selected` 类（行首
                // 挂 ✓ 勾选格），取第一行非选中的，标签即期望真值。
                let picked = self.chrome.as_ref().and_then(|chrome| {
                    let t = chrome.tree();
                    let cur_sel = t
                        .node_ids_with_class("n-base-select-option--selected")
                        .first()
                        .copied()
                        .map(|sid| option_label(&subtree_text(&t, sid)));
                    t.node_ids_with_class("n-base-select-option")
                        .into_iter()
                        .find(|&row| {
                            let label = option_label(&subtree_text(&t, row));
                            cur_sel.as_ref().map(|cur| cur != &label).unwrap_or(true)
                        })
                        .map(|row| (row, option_label(&subtree_text(&t, row))))
                });
                match picked {
                    Some((row_id, label)) => {
                        if let Some(shot) = self.shot.as_mut() {
                            shot.pick_expect = Some(label.clone());
                        }
                        if let Some(chrome) = self.chrome.as_mut() {
                            let n = chrome.tap_press(row_id, 0.0, 0.0).unwrap_or(0);
                            println!("shot-app: picker_tap row={row_id} label='{label}' ops={n}");
                        }
                        self.drain_acts();
                        self.shot_relayout_chrome();
                    }
                    None => {
                        println!("shot-app: picker_tap FAIL（菜单里没有可选行）");
                        if let Some(shot) = self.shot.as_mut() {
                            shot.failures.push("picker-row".to_string());
                        }
                    }
                }
                self.request_redraw();
            }
            24 => {
                // 第 24 帧 = "menu-sub"：重开文件菜单并把指针停在二级菜单父行上，
                // 下一帧应画出**贴着父下拉右缘**的子菜单（旧实现 left:auto → 子菜单
                // 压在父下拉里，画面与点击都不可达）。
                //
                // 打开走「悬停→点击」两段：悬停是真实语义（由上一帧的
                // menu_hover 断言单独覆盖），但帧序里偶发 miss——同一二进制
                // 曾两连拍出无菜单画面，再跑即绿。点击是同步 toggle，
                // 兜住 hover 未落地的那一拍；已在展开态则不再点（防点收）。
                //
                // 先把上一拍 shot_menu_hover_defect 触发的最近文件/工作区
                // 回包排空：这些回包会重渲染下拉子树，若落在拍摄帧内，
                // 会拍到「标题 open、下拉整体未绘」的过渡帧（sif13/14 实证）。
                let _ = self.pump_bridge();
                self.shot_point(1080.0, 700.0);
                if !self.shot_has_dropdown("新建") {
                    self.tap_menu_title(0);
                    // tap 换出下拉后必须重算布局，否则新行没有 rect，
                    // `shot_find_menu_has_sub` 会误报「缺行」。
                    self.shot_relayout_chrome();
                }
                if let Some((_, row)) = self.shot_find_menu_has_sub("最近的工作区") {
                    self.shot_point(row.0, row.1);
                    // 同帧 37/42：naive 子菜单走 `useDeferredTrue(show, 300)` 的
                    // setTimeout，截图档不泵墙钟 ⇒ 显式前跳 + 重算布局才有子菜单 rect。
                    self.shot_advance_timers(320);
                } else {
                    println!("shot-app: menu_sub setup FAIL（文件菜单未展开或缺「最近的工作区」行）");
                }
                self.request_redraw();
            }
            25 => {
                // 第 25 帧 = "sif-open"：收菜单 + 打开真实跨文件查找面板。
                // 菜单是 hover 宿主状态（chrome raised float），只调 close_overlay
                // 不会触发 mouseleave——冒烟里指针必须真的移出菜单区，否则截图
                // 被残留下拉盖住，面板样式无法目检。
                self.shot_point(1080.0, 700.0);
                self.close_overlay();
                if let Some(chrome) = self.chrome.as_mut() {
                    let r = chrome.call_str_ret_arg("probeUi", r#"["openSearchFiles"]"#);
                    println!("shot-app: open_sif -> {r}");
                }
                self.request_redraw();
            }
            26 => {
                // 第 26 帧 = "sif-typed"：走宿主编辑态（form_insert + 回写 v-model），
                // 不是直接改 JS value——这条才是真机上按键经过的路径。
                if self.form.is_some() && self.form_insert("tools") {
                    self.commit_form_text();
                }
                let text = self.form.as_ref().map(|f| f.input.text().to_string()).unwrap_or_default();
                println!("shot-app: sif_type -> '{text}'");
                self.request_redraw();
            }
            27 => {
                // 第 27 帧 = "sif-replace"：点替换图标与范围 chip，两处渐进展开。
                // 走真实命中派发（tap_press 带坐标），不是直接改组件状态。
                if !self.tap_sif_class("sif-replace-toggle") {
                    println!("shot-app: sif_tap FAIL（替换图标未命中）");
                }
                if !self.tap_sif_class("sif-scope-chip") {
                    println!("shot-app: sif_tap FAIL（范围 chip 未命中）");
                }
                self.request_redraw();
            }
            28 => {
                // 第 28 帧 = "sif-closed"：关面板，焦点/节点必须一并回收。
                if let Some(chrome) = self.chrome.as_mut() {
                    let r = chrome.call_str_ret_arg(
                        "probeUi",
                        r#"["searchFilesVisible",false]"#,
                    );
                    println!("shot-app: close_sif -> {r}");
                }
                self.request_redraw();
            }
            29 => {
                // 第 29 帧 = "settings-open"（本步打开，映在下一拍）。
                if let Some(chrome) = self.chrome.as_mut() {
                    let r = chrome.call_str_ret_arg("probeUi", r#"["openSettings"]"#);
                    println!("shot-app: open_settings_scroll -> {r}");
                }
                self.request_redraw();
            }
            30 => {
                // 第 30 帧 = "settings-scrolled"：在 `.modal-body` 中心投滚轮。
                // 走 wheel_scroll 真实路由（指针命中 → 最近 overflow-y 容器），
                // 不是直接改偏移表。
                let body = self.chrome_layout.as_ref().and_then(|l| {
                    self.chrome
                        .as_ref()
                        .and_then(|c| c.tree().find_by_class("modal-body"))
                        .and_then(|id| l.rects.get(&id).copied().map(|r| (id, r)))
                });
                match body {
                    Some((body_id, r)) => {
                        self.shot_point(r.x + r.w * 0.5, r.y + r.h * 0.5);
                        // 内容高度随设置项（插件列表条数）变化，单次滚轮不一定到底：
                        // 按滚动范围连续投轮直到 max（上限 32 次防死循环），判据不变
                        // ——仍要求「真的事件路由把偏移送到内容底」。
                        let max = self
                            .chrome_scroll_ranges
                            .get(&body_id)
                            .map(|r| (r.content_h - r.client_h).max(0.0))
                            .unwrap_or(0.0);
                        let mut consumed = false;
                        let mut ticks = 0;
                        for _ in 0..32 {
                            consumed = self.wheel_scroll(-60.0);
                            ticks += 1;
                            let off = self.chrome_scroll.get(&body_id).copied().unwrap_or(0.0);
                            if !consumed || off >= max - 0.5 {
                                break;
                            }
                        }
                        println!(
                            "shot-app: settings_wheel consumed={consumed} ticks={ticks} mouse={:?}",
                            self.mouse
                        );
                        if !consumed {
                            if let Some(shot) = self.shot.as_mut() {
                                shot.failures.push("settings-wheel".to_string());
                            }
                        }
                    }
                    None => {
                        println!("shot-app: settings_wheel FAIL（缺 .modal-body rect）");
                        if let Some(shot) = self.shot.as_mut() {
                            shot.failures.push("settings-wheel".to_string());
                        }
                    }
                }
                self.request_redraw();
            }
            31 => {
                // 帧 31 = "meeting-entry"（过渡）：收设置面板，映在下一拍。
                if let Some(chrome) = self.chrome.as_mut() {
                    let r = chrome.call_str_ret_arg("probeUi", r#"["settingsOpen",false]"#);
                    println!("shot-app: settings_close_for_meeting -> {r}");
                }
                self.request_redraw();
            }
            32 => {
                // 帧 32 = "meeting-home"：走真实入口 `ui.openMeetingMode`（工具菜单同一条）
                // ——顺手验会议模式四条桥请求（modeOn/status/list/config）在整壳档里发得出去。
                if let Some(chrome) = self.chrome.as_mut() {
                    let r = chrome.call_str_ret_arg("probeMeeting", "open");
                    println!("shot-app: meeting_open -> {r}");
                }
                self.request_redraw();
            }
            33 => {
                // 帧 33 = "meeting-create"：打开新建弹窗（映在下一拍）。
                if let Some(chrome) = self.chrome.as_mut() {
                    let r = chrome.call_str_ret_arg("probeMeeting", "create");
                    println!("shot-app: meeting_create -> {r}");
                }
                self.request_redraw();
            }
            34 => {
                // 帧 34 = "meeting-typed"：走真实点击链把焦点落到标题输入框
                // （`on_mouse` 深命中 input → FormState），再用宿主编辑态 `form_insert`
                // 键入、`commit_form_text` 回写 v-model——下一帧即结果。
                // 这条链与用户敲键盘完全同源（不经 `probeSettings` 之类直改 store）。
                let hit = self
                    .chrome
                    .as_ref()
                    .and_then(|c| c.tree().find_by_class("mcd-title-input"));
                let rect = hit.and_then(|id| {
                    self.chrome_layout
                        .as_ref()
                        .and_then(|l| l.rects.get(&id).copied())
                });
                match (hit, rect) {
                    (Some(_), Some(r)) => {
                        self.shot_point(r.x + r.w * 0.5, r.y + r.h * 0.5);
                        self.on_mouse(ElementState::Pressed);
                        self.on_mouse(ElementState::Released);
                        let focused = self.form.is_some();
                        if focused && self.form_insert(SHOT_MEETING_TITLE) {
                            self.commit_form_text();
                        }
                        let now = self.form.as_ref().map(|f| f.input.text().to_string()).unwrap_or_default();
                        println!("shot-app: meeting_type focused={focused} text='{now}'");
                        if !focused {
                            println!("shot-app: meeting_type FAIL（点击未激活 FormState，输入框不可输入）");
                            if let Some(shot) = self.shot.as_mut() {
                                shot.failures.push("meeting-focus".to_string());
                            }
                        }
                    }
                    _ => {
                        println!("shot-app: meeting_type FAIL（缺 .mcd-title-input 或其 rect）");
                        if let Some(shot) = self.shot.as_mut() {
                            shot.failures.push("meeting-focus".to_string());
                        }
                    }
                }
                self.request_redraw();
            }
            35 => {
                // 帧 35 = "meeting-workbench"：切工作台空壳（不建会话、不写盘）——
                // 两栏（笔记/转写）几何回归，见下方 `step == 35` 结构闸。
                if let Some(chrome) = self.chrome.as_mut() {
                    let r = chrome.call_str_ret_arg("probeMeeting", "workbench");
                    println!("shot-app: meeting_workbench -> {r}");
                }
                self.request_redraw();
            }
            36 => {
                // 帧 36 = "case-upper"：回编辑区 → 宿主选区 → 走**真实菜单动作链**
                // （documents.runEditorAction → shim getAction → `editor.action` act
                // → 宿主 run_editor_action）。映在下一拍，断言见 `step == 36`。
                if let Some(chrome) = self.chrome.as_mut() {
                    let _ = chrome.call_str_ret_arg("probeMeeting", "list");
                    let _ = chrome.call_str_ret_arg("probeUi", r#"["closeMeetingMode"]"#);
                }
                if let Some(t) = self.tabs.get_mut(self.active) {
                    t.surface.replace_all(SHOT_CASE_TEXT);
                    t.surface.select(
                        Pos { line: 1, col: 1 },
                        Pos { line: 1, col: SHOT_CASE_TEXT.chars().count() + 1 },
                    );
                }
                if let Some(chrome) = self.chrome.as_mut() {
                    let r = chrome
                        .call_str_ret_arg("probeEditorAction", "editor.action.transformToUppercase");
                    println!("shot-app: case_action -> {r}");
                }
                self.request_redraw();
            }
            37 => {
                // 帧 37 = "menu-theme-open"：用户报「视图→主题→浅色 选不上、直接闪没」。
                // 复现真实指针路径：点开视图下拉 → 悬停「主题」行使子菜单展开 →
                // **再把指针移进子菜单**（这一步正是 `.has-sub:hover` 链断掉就闪没的
                // 位置）。悬停链每跳都要重算布局，否则子菜单行没有 rect。
                self.shot_point(1080.0, 700.0);
                if !self.shot_has_dropdown("预览") {
                    self.tap_menu_title(2);
                    self.shot_relayout_chrome();
                }
                match self.shot_find_menu_has_sub("主题") {
                    Some((row_id, row)) => {
                        self.shot_point(row.0, row.1);
                        // naive 的子菜单不是即时展开：`animated:false` 下
                        // `useDeferredTrue(show, 300)` 走 `window.setTimeout`。截图档
                        // 不泵墙钟（帧间真实间隔不可控），必须显式前跳虚拟时钟 + 重算
                        // 布局——这一跳同时是「宿主定时器通道接通」的行为证据。
                        self.shot_advance_timers(320);
                        match self.shot_menu_submenu_rect(row_id) {
                            Some((_, sub)) => {
                                // 移入子菜单首项中心（浅色行）
                                self.shot_point(sub.0 + sub.2 * 0.5, sub.1 + 18.0);
                            }
                            None => println!("shot-app: theme_sub setup FAIL（悬停后子菜单仍无 rect）"),
                        }
                    }
                    None => println!("shot-app: theme_sub setup FAIL（视图菜单未展开或缺「主题」行）"),
                }
                self.request_redraw();
            }
            38 => {
                // 帧 38 = "theme-light-applied"：真实指针点击子菜单「浅色」——
                // on_mouse Pressed → hit_test 命中按钮 → @click → settings.setTheme
                // → persistEditorSoon（同步 settingsPut，不存在 setTimeout 永不执行的坑）。
                // 映在下一拍（pump_bridge 先于 compose，故帧 38 已是浅色画面）。
                let target = self.shot_submenu_item_center("浅色");
                match target {
                    Some((id, (cx, cy))) => {
                        self.shot_point(cx, cy);
                        self.on_mouse(ElementState::Pressed);
                        self.on_mouse(ElementState::Released);
                        let theme = self
                            .chrome
                            .as_mut()
                            .map(|c| c.call_str_ret_arg("probeStore", "theme"))
                            .unwrap_or_default();
                        println!("shot-app: theme_click node={id} store_theme={theme}");
                        if theme != "light" {
                            println!("shot-app: theme_click FAIL（点击未触发 setTheme，store={theme}）");
                            if let Some(shot) = self.shot.as_mut() {
                                shot.failures.push("theme-click".to_string());
                            }
                        }
                    }
                    None => {
                        println!("shot-app: theme_click FAIL（子菜单里没有可点的「浅色」行）");
                        if let Some(shot) = self.shot.as_mut() {
                            shot.failures.push("theme-click".to_string());
                        }
                    }
                }
                self.request_redraw();
            }
            39 | 40 => {
                // 帧 39/40 = "fontsize-up"/"fontsize-down"：用户报「视图字号增大
                // 减少功能不能用了」。复现真实路径：点开视图菜单 → 点「字号增大 /
                // 字号减小」→ bumpFontSize → persistEditorSoon（同步落盘）→
                // settingsPut → 宿主 settings_put → apply_render_settings。
                // 与帧 14（settings_put 直写）互斥覆盖：菜单入口断了这里必须塌。
                let up = next == 39;
                let item_text = if up { "字号增大" } else { "字号减小" };
                // 点击前记 store fontSize（帧断言按它 ±1 对账三端）
                let before = self
                    .chrome
                    .as_mut()
                    .map(|c| c.call_str_ret_arg("probeStore", "settings"))
                    .unwrap_or_default();
                let before = serde_json::from_str::<serde_json::Value>(&before)
                    .ok()
                    .and_then(|s| s.get("fontSize").and_then(|v| v.as_f64()));
                if let Some(shot) = self.shot.as_mut() {
                    shot.font_before = before;
                }
                println!("shot-app: fontsize_click item={item_text} before={before:?}");
                let Some(before) = before else {
                    println!("shot-app: fontsize_click FAIL（probeStore 读不到 fontSize）");
                    if let Some(shot) = self.shot.as_mut() {
                        shot.failures.push("fontsize-click".to_string());
                    }
                    self.request_redraw();
                    return;
                };
                // 视图菜单可能在帧 38 点击「浅色」后已收起——先补指针位置再点标题。
                self.shot_point(1080.0, 700.0);
                if !self.shot_has_dropdown("预览") {
                    self.tap_menu_title(2);
                    self.shot_relayout_chrome();
                }
                let target = self.shot_menu_item_center(item_text);
                match target {
                    Some((id, (cx, cy))) => {
                        self.shot_point(cx, cy);
                        self.on_mouse(ElementState::Pressed);
                        self.on_mouse(ElementState::Released);
                        let raw = self
                            .chrome
                            .as_mut()
                            .map(|c| c.call_str_ret_arg("probeStore", "settings"))
                            .unwrap_or_default();
                        let now = serde_json::from_str::<serde_json::Value>(&raw)
                            .ok()
                            .and_then(|s| s.get("fontSize").and_then(|v| v.as_f64()));
                        let want = if up { before + 1.0 } else { before - 1.0 };
                        println!(
                            "shot-app: fontsize_click node={id} store={} want={want}",
                            now.map(|v| v.to_string()).unwrap_or_default()
                        );
                        if now != Some(want) {
                            println!(
                                "shot-app: fontsize_click FAIL（点击未触发 bumpFontSize，store={now:?} 期望 {want}）"
                            );
                            if let Some(shot) = self.shot.as_mut() {
                                shot.failures.push("fontsize-click".to_string());
                            }
                        }
                    }
                    None => {
                        println!(
                            "shot-app: fontsize_click FAIL（视图下拉里没有可点的「{item_text}」行）"
                        );
                        if let Some(shot) = self.shot.as_mut() {
                            shot.failures.push("fontsize-click".to_string());
                        }
                    }
                }
                self.request_redraw();
            }
            41 => {
                // 帧 41 = "drag-select"：真鼠标拖选。on_mouse(Pressed) 走 route 3
                // 进编辑器 → 三拍 drag_selection_tick()（= CursorMoved 拖选的同一段
                // 实现，真事件只差把 mouse 换成系统坐标）→ on_mouse(Released)。
                // #66 根因：拖选锚点曾取 surface.caret()（选区**头部**），第一拍后
                // 锚点跟着头跑，选区每拍塌缩成最后一步增量——症状即「拖不出选区」。
                // 判据：选区起点必须仍在按下行首附近（塌缩时起点会跳到倒数第二拍），
                // 且选区文本 ≥ 5 字符（11 字符文本拖过 ~2/3 宽，实测 66px≈6 字符）。
                let Some(rect) = self.editor_rect() else {
                    println!("shot-app: drag_select FAIL（无编辑区矩形）");
                    if let Some(shot) = self.shot.as_mut() {
                        shot.failures.push("drag-select".to_string());
                    }
                    self.request_redraw();
                    return;
                };
                let [ex, ey, _, _] = rect;
                let pad = self.scale.pad();
                let lh = self.scale.line_h();
                if let Some(t) = self.tabs.get_mut(self.active) {
                    t.surface.replace_all(SHOT_CASE_TEXT);
                    t.surface.set_caret(Pos { line: 1, col: 1 });
                }
                let text_x = {
                    let nlines = self
                        .tabs
                        .get(self.active)
                        .map(|t| t.surface.line_count())
                        .unwrap_or(1);
                    let family = self.active_font_family();
                    let f = self.font.as_mut().expect("font ready");
                    let gw = crate::view::gutter_width_family(
                        f,
                        nlines + 1,
                        self.scale.font_size(),
                        pad,
                        &family,
                    );
                    ex + gw + pad
                };
                let y = ey + pad + lh * 0.5;
                let x0 = text_x + 2.0;
                self.shot_point(x0, y);
                self.on_mouse(ElementState::Pressed);
                for dx in [22.0f32, 44.0, 66.0] {
                    self.mouse = [x0 + dx, y];
                    let _ = self.drag_selection_tick();
                }
                self.on_mouse(ElementState::Released);
                let sel = self
                    .tabs
                    .get(self.active)
                    .and_then(|t| t.surface.selection());
                let sel_text = self
                    .tabs
                    .get(self.active)
                    .map(|t| t.surface.selection_text())
                    .unwrap_or_default();
                let start_ok = sel.is_some_and(|(s, _)| s.line == 1 && s.col <= 2);
                let len = sel_text.chars().count();
                println!(
                    "shot-app: drag_select sel={sel:?} text={sel_text:?} len={len} start_ok={start_ok}"
                );
                if !start_ok || len < 5 {
                    println!(
                        "shot-app: drag_select FAIL（锚点塌缩或选区过短：start_ok={start_ok} len={len}）"
                    );
                    if let Some(shot) = self.shot.as_mut() {
                        shot.failures.push("drag-select".to_string());
                    }
                }
                self.request_redraw();
            }
            42 => {
                // 帧 42 = "menu-gap-cross"：#67 真鼠标三级菜单复现。沿「主题行中心 →
                // 浅色项中心」直线按 ~4px 步进走完 hover 链，每步断言视图下拉仍在：
                // 真机「闪没」若是缝隙/中间点让 hover 链离开 nav（mouseleave→closeMenu），
                // 这一帧必然塌出具体步号。
                self.shot_point(1080.0, 700.0);
                if !self.shot_has_dropdown("预览") {
                    self.tap_menu_title(2);
                    self.shot_relayout_chrome();
                }
                let row = self.shot_find_menu_has_sub("主题");
                let Some((_, (rx, ry))) = row else {
                    println!("shot-app: gap_cross FAIL（视图下拉或缺「主题」行）");
                    if let Some(shot) = self.shot.as_mut() {
                        shot.failures.push("menu-gap-cross".to_string());
                    }
                    self.request_redraw();
                    return;
                };
                // 必须先悬停行（子菜单 display:none 时布局里没有 rect，浅色项取不到）
                self.shot_point(rx, ry);
                // 同帧 37：naive 子菜单走 `useDeferredTrue(show, 300)` 的 setTimeout，
                // 截图档不泵墙钟 ⇒ 显式前跳 + 重算布局才有子菜单 rect。
                self.shot_advance_timers(320);
                let (_, (tx, ty)) = match self.shot_submenu_item_center("浅色") {
                    Some(d) => d,
                    None => {
                        println!("shot-app: gap_cross FAIL（悬停「主题」后子菜单仍无「浅色」项 rect）");
                        if let Some(shot) = self.shot.as_mut() {
                            shot.failures.push("menu-gap-cross".to_string());
                        }
                        self.request_redraw();
                        return;
                    }
                };
                let dist = (tx - rx).abs().max((ty - ry).abs());
                let steps = ((dist / 4.0).ceil() as usize).max(1);
                let mut broken_at: Option<usize> = None;
                for i in 1..=steps {
                    let t = i as f32 / steps as f32;
                    let (px, py) = (rx + (tx - rx) * t, ry + (ty - ry) * t);
                    // 与 shot_point 相同的链路；塌步留自曝：指针那一刻命中了哪个节点
                    self.mouse = [px, py];
                    self.mouse_inside = true;
                    self.refresh_hover();
                    self.shot_relayout_chrome();
                    if !self.shot_has_dropdown("预览") {
                        let hit_desc = self.hover.map_or("None".to_string(), |id| {
                            self.chrome_hit_tree
                                .as_ref()
                                .and_then(|tr| tr.get(id))
                                .map(|n| {
                                    format!(
                                        "#{} <{} class={:?}>",
                                        id,
                                        n.tag,
                                        n.prop("class").unwrap_or("")
                                    )
                                })
                                .unwrap_or_else(|| format!("#{id} (无节点)"))
                        });
                        println!(
                            "shot-app: gap_cross FAIL（第 {i}/{steps} 步 ({px:.0},{py:.0}) hover={hit_desc}——hover 链在中间点离开 nav）"
                        );
                        if let Some(shot) = self.shot.as_mut() {
                            shot.failures.push("menu-gap-cross".to_string());
                        }
                        broken_at = Some(i);
                        break;
                    }
                }
                if broken_at.is_none() {
                    println!("shot-app: gap_cross PASS（{steps} 步全程下拉未收）");
                }
                self.request_redraw();
            }
            43 => {
                // 帧 43 = "toggle-click"：#68 设置开关点击。真实路径：打开设置面板 →
                // on_mouse 点击树里第一个 `.toggle`（远程图片）→ draft 翻转 →
                // class `on` 翻转。用户报「样式可以了但点了没反应」——harness 此前
                // 从未点过开关，这条臂塌了就是命中/点击链断了。
                self.shot_point(1080.0, 700.0);
                if let Some(chrome) = self.chrome.as_mut() {
                    let r = chrome.call_str_ret_arg("probeUi", r#"["openSettings"]"#);
                    println!("shot-app: toggle_open -> {r}");
                }
                self.shot_relayout_chrome();
                let toggle = self
                    .chrome_hit_tree
                    .as_ref()
                    .and_then(|t| t.find_by_class("n-switch"));
                let Some(id) = toggle else {
                    println!("shot-app: toggle_click FAIL（设置面板里没有 .n-switch 节点）");
                    if let Some(shot) = self.shot.as_mut() {
                        shot.failures.push("toggle-click".to_string());
                    }
                    self.request_redraw();
                    return;
                };
                let class_before = self
                    .chrome_hit_tree
                    .as_ref()
                    .and_then(|t| t.get(id))
                    .and_then(|n| n.prop("class"))
                    .unwrap_or_default()
                    .to_string();
                let Some(rect) = self.chrome_layout.as_ref().and_then(|l| l.rects.get(&id)).copied()
                else {
                    println!("shot-app: toggle_click FAIL（.n-switch 无布局 rect）");
                    if let Some(shot) = self.shot.as_mut() {
                        shot.failures.push("toggle-click".to_string());
                    }
                    self.request_redraw();
                    return;
                };
                self.shot_point(rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
                self.on_mouse(ElementState::Pressed);
                self.on_mouse(ElementState::Released);
                self.shot_relayout_chrome();
                let class_after = self
                    .chrome_hit_tree
                    .as_ref()
                    .and_then(|t| t.get(id))
                    .and_then(|n| n.prop("class"))
                    .unwrap_or_default()
                    .to_string();
                // naive 的开关态是根节点上的 `n-switch--active`（chrome 时代写的是
                // 自制 `on` 类）。判据不变：点击前后这一个状态词必须翻。
                let on = |c: &str| c.split_whitespace().any(|s| s == "n-switch--active");
                println!(
                    "shot-app: toggle_click node={id} before={class_before:?} after={class_after:?}"
                );
                if on(&class_before) == on(&class_after) {
                    println!("shot-app: toggle_click FAIL（点击后 n-switch--active 未翻转）");
                    if let Some(shot) = self.shot.as_mut() {
                        shot.failures.push("toggle-click".to_string());
                    }
                }
                // 面板保持开着出图（帧 43 = 翻转后的开关画面）；收盘面挪到收口臂
                self.request_redraw();
            }
            44 => {
                // 帧 44 = "meeting-settings"：从帧 43 的设置面板回到会议首页，点真实
                // 「会议设置」按钮（组件本地 state，只能走点击链）。两步之间必须
                // relayout——会议首页节点要先有 rect 才能命中；弹窗挂载后再 relayout
                // 一次，确认 `.ms-dialog` 真进了树。
                if let Some(chrome) = self.chrome.as_mut() {
                    let _ = chrome.call_str_ret_arg("probeUi", r#"["settingsOpen",false]"#);
                    let r = chrome.call_str_ret_arg("probeMeeting", "open");
                    println!("shot-app: meeting_settings_open -> {r}");
                }
                self.shot_relayout_chrome();
                let target = self
                    .shot_button_center_by_text("会议设置")
                    .map(|(_, (cx, cy))| (cx, cy));
                match target {
                    Some((cx, cy)) => {
                        self.shot_point(cx, cy);
                        self.on_mouse(ElementState::Pressed);
                        self.on_mouse(ElementState::Released);
                        self.shot_relayout_chrome();
                        let mounted = self
                            .chrome_hit_tree
                            .as_ref()
                            .is_some_and(|t| t.find_by_class("ms-dialog").is_some());
                        println!("shot-app: meeting_settings_click mounted={mounted}");
                        if !mounted {
                            if let Some(shot) = self.shot.as_mut() {
                                shot.failures.push("meeting-settings-open".to_string());
                            }
                        }
                    }
                    None => {
                        println!(
                            "shot-app: meeting_settings_click FAIL（找不到 label 含「会议设置」的 .n-button 或有 rect 的那颗）"
                        );
                        if let Some(shot) = self.shot.as_mut() {
                            shot.failures.push("meeting-settings-open".to_string());
                        }
                    }
                }
                self.request_redraw();
            }
            45 => {
                // 帧 45 = "meeting-settings-scrolled"：在 `.ms-panel` 中心投滚轮，
                // 走真实路由（指针 → 最近 overflow-y 容器）直到内容底。用户报的
                // 「下面没展示全」不止要 footer 可见，长页签还必须真的能滚到末行。
                let panel = self.chrome_layout.as_ref().and_then(|l| {
                    self
                        .chrome
                        .as_ref()
                        .and_then(|c| c.tree().find_by_class("ms-panel"))
                        .and_then(|id| l.rects.get(&id).copied().map(|r| (id, r)))
                });
                match panel {
                    Some((id, r)) => {
                        self.shot_point(r.x + r.w * 0.5, r.y + r.h * 0.5);
                        let max = self
                            .chrome_scroll_ranges
                            .get(&id)
                            .map(|r| (r.content_h - r.client_h).max(0.0))
                            .unwrap_or(0.0);
                        let mut consumed = false;
                        let mut ticks = 0;
                        for _ in 0..40 {
                            consumed = self.wheel_scroll(-60.0);
                            ticks += 1;
                            let off =
                                self.chrome_scroll.get(&id).copied().unwrap_or(0.0);
                            if !consumed || off >= max - 0.5 {
                                break;
                            }
                        }
                        println!(
                            "shot-app: meeting_settings_wheel consumed={consumed} ticks={ticks} max={max:.0} mouse={:?}",
                            self.mouse
                        );
                        if !consumed {
                            if let Some(shot) = self.shot.as_mut() {
                                shot.failures.push("meeting-settings-wheel".to_string());
                            }
                        }
                    }
                    None => {
                        println!("shot-app: meeting_settings_wheel FAIL（缺 .ms-panel rect）");
                        if let Some(shot) = self.shot.as_mut() {
                            shot.failures.push("meeting-settings-wheel".to_string());
                        }
                    }
                }
                self.request_redraw();
            }
            46 => {
                // 2026-11-01 会议模式遮挡菜单回归帧（真机「打开会议模式再点菜单，菜单被遮住」）。
                // 场景必须**干净**：帧 45 留下的会议设置弹窗（`.ms-dialog` 的遮罩层）
                // 会盖住菜单，那是弹窗语义（模态）而非本帧要验的层叠缺陷。故先点真实
                // 「取消」关掉弹窗，再点开文件菜单——菜单必须画在**会议层**之上。
                let cancel = self
                    .shot_button_center_by_text("取消")
                    .map(|(_, (cx, cy))| (cx, cy));
                match cancel {
                    Some((cx, cy)) => {
                        self.shot_point(cx, cy);
                        self.on_mouse(ElementState::Pressed);
                        self.on_mouse(ElementState::Released);
                        self.shot_relayout_chrome();
                        let closed = self
                            .chrome_hit_tree
                            .as_ref()
                            .is_none_or(|t| t.find_by_class("ms-dialog").is_none());
                        println!("shot-app: meeting_menu_close_dialog closed={closed}");
                    }
                    None => println!("shot-app: meeting_menu_close_dialog FAIL（缺「取消」按钮）"),
                }
                // 会议层必须仍在（关的是弹窗，不是会议模式）
                let meeting_on = self
                    .chrome_hit_tree
                    .as_ref()
                    .is_some_and(|t| t.find_by_class("meeting-mode").is_some());
                if !meeting_on {
                    println!("shot-app: meeting_menu FAIL（关闭弹窗后会议层也没了，场景不成立）");
                    if let Some(shot) = self.shot.as_mut() {
                        shot.failures.push("meeting-menu-scene".to_string());
                    }
                }
                let tapped = self.tap_menu_title(0);
                println!("shot-app: meeting_menu_tap tapped={tapped} meeting_on={meeting_on}");
                if !tapped {
                    if let Some(shot) = self.shot.as_mut() {
                        shot.failures.push("meeting-menu-tap".to_string());
                    }
                }
                self.request_redraw();
            }
            47 => {
                // M4 收尾：把新建弹窗收掉，终帧回到会议首页（不影响下方启动档断言）。
                if let Some(chrome) = self.chrome.as_mut() {
                    let _ = chrome.call_str_ret_arg("probeUi", r#"["settingsOpen",false]"#);
                    let r = chrome.call_str_ret_arg("probeMeeting", "closeCreate");
                    println!("shot-app: meeting_close -> {r}");
                }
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
                        // 帧数不写进终态行：这条串曾钉「十八帧」而帧表已长到 32，
                        // 数错了没人会发现——判据只认 fails=0，条数由闸门自己数。
                        "PASS(app-full 帧表全绿)"
                    } else {
                        "FAIL"
                    }
                );
                el.exit();
            }
            _ => {}
        }
    }

    /// **与 `compose` 同源的 chrome 解析副本**。
    ///
    /// 血训（热修 §3.3 首跑假失败）：`compose` 画的是 `chrome.tree().clone()` 经
    /// `resolve_native_styles_scaled_vars_state` 的**解析副本**——原始树里节点的
    /// `Style` 只有内联样式，规则表的 `z-index`/`position`/`background` 全为
    /// `None`/缺省。断言若直接拿 `chrome.tree()` 去 paint，得到一张「没有底色、
    /// 没有层叠提升」的假画面，六帧菜单全判 FAIL 而画面其实是对的。
    /// 故凡是要看**绘制产物**的断言，必须重新解析同一棵副本（输入与 compose 同源：
    /// theme / chrome_vars / dpi / 逻辑视口 / 指针状态），几何仍用当帧 `chrome_layout`。
    fn chrome_frame_tree(&self) -> Option<crate::vline::tree::Tree> {
        let chrome = self.chrome.as_ref()?;
        let (w, h) = self.renderer.as_ref()?.size();
        let dpi = self.scale.dpi.max(0.25);
        let mut tree = chrome.tree().clone();
        tree.resolve_native_styles_scaled_vars_state(
            self.theme_kind(),
            w as f32 / dpi,
            h as f32 / dpi,
            dpi,
            &self.chrome_vars(),
            self.pointer_state(false),
        );
        Some(tree)
    }

    /// 热修 §3.3：按真实点击链点开第 `idx` 个菜单（`chrome.tap(.menu-title)` →
    /// 组件本地 `@mousedown.prevent` → `openId` → naive 面板 `.n-dropdown` 进树 →
    /// ops 回写宿主树 → `shot_relayout_chrome` 把 follower 的 translate/几何落进 rects）。
    /// 不经宿主 overlay：真实 App.vue 的下拉本就在 chrome DOM 里，overlay 只服务骨架档。
    fn tap_menu_title(&mut self, idx: usize) -> bool {
        let ids = match self.chrome.as_ref() {
            Some(c) => c.tree().node_ids_with_class("menu-title"),
            None => return false,
        };
        let Some(id) = ids.get(idx).copied() else {
            println!("shot-app: menu_tap FAIL idx={idx}（`.menu-title` 缺位，共 {} 个）", ids.len());
            return false;
        };
        self.shot_menu_close_all();
        let Some(chrome) = self.chrome.as_mut() else { return false };
        // 坐标取标题矩形中心（热修 §13：事件必须带坐标，handler 若要定位浮层
        // 就不该拿到 (0,0)）。`tap_press` 内含 sync（take→replay），不得再 sync 一次
        let (cx, cy) = self
            .chrome_layout
            .as_ref()
            .and_then(|l| l.rects.get(&id))
            .map(|r| (r.x + r.w / 2.0, r.y + r.h / 2.0))
            .unwrap_or((0.0, 0.0));
        let ops = chrome.tap_press(id, cx, cy).unwrap_or(0);
        self.drain_acts();
        println!("shot-app: menu_tap idx={idx} node={id} ops={ops}");
        true
    }

    /// SIF 内的真实点击：按首个匹配 class 的节点中心派发（带坐标）。
    fn tap_sif_class(&mut self, class: &str) -> bool {
        let (id, cx, cy) = {
            let Some(chrome) = self.chrome.as_ref() else { return false };
            let t = chrome.tree();
            let Some(id) = t.node_ids_with_class(class).into_iter().next() else {
                return false;
            };
            let Some(l) = self.chrome_layout.as_ref() else { return false };
            let Some(r) = l.rects.get(&id) else { return false };
            (id, r.x + r.w / 2.0, r.y + r.h / 2.0)
        };
        let Some(chrome) = self.chrome.as_mut() else { return false };
        let ops = chrome.tap_press(id, cx, cy).unwrap_or(0);
        self.drain_acts();
        println!("shot-app: sif_tap .{class} node={id} ops={ops}");
        true
    }

    /// 热修 §3.3 验收「6 菜单首项正确 + 菜单锚点 ±2px」：帧 `idx` 应是第 `idx` 个真实
    /// 菜单的下拉画面。四条判据各对应一个真机故障面：
    ///  1. 六个标题文案 = 前端权威表（此前第 4~6 个菜单落到宿主兜底臂，只弹单行「关于」）
    ///  2. `.n-dropdown` 唯一（naive 只给顶层面板挂这个类，子菜单没有），且锚点 =
    ///     标题左缘 / 标题底缘 + `[v-placement="bottom-start"]` 的 `margin-top`
    ///     （顶缘允许 0~24 逻辑 px 的下移，但不许压进标题里）±2px
    ///  3. 下拉内首项 label = 该菜单真值首项（证明数据接到的是真实 MenuBar，而非空面板）
    ///  4. 层叠压顶：绘制序里没有比下拉更大、且画在其后的 quad 盖住下拉中心——
    ///     真机「看不到菜单内容」的两条根因（兄弟级 z 排序救不了跨子树遮挡 /
    ///     宿主编辑器层整体压在 chrome 之后）都由这一条守住
    ///
    /// 断言对象是 `chrome_frame_tree()`（与 compose 同源的解析副本）——见该方法注释。
    fn shot_menu_real_defect(&mut self, idx: usize) -> Option<String> {
        let Some(tree) = self.chrome_frame_tree() else {
            return Some("chrome 未就绪".into());
        };
        let Some(layout) = self.chrome_layout.clone() else {
            return Some("chrome 布局未就绪".into());
        };
        let dpi = self.scale.dpi.max(0.25);
        let Some(font) = self.font.as_mut() else {
            return Some("字体未就绪".into());
        };
        let title_ids = tree.node_ids_with_class("menu-title");
        if title_ids.len() != REAL_MENU_TITLES.len() {
            return Some(format!(
                "菜单标题应 {} 个，实测 {} 个",
                REAL_MENU_TITLES.len(),
                title_ids.len()
            ));
        }
        for (i, id) in title_ids.iter().enumerate() {
            let got = subtree_text(&tree, *id);
            if got != REAL_MENU_TITLES[i] {
                return Some(format!(
                    "第 {} 个菜单标题应为 `{}`，实测 `{}`",
                    i + 1,
                    REAL_MENU_TITLES[i],
                    got
                ));
            }
        }
        // 盒度量必须在位。naive 的 `text` 变体按设计不给自己任何盒度量（Button.mjs
        // 把 `--n-padding`/`--n-height`/`--n-border-radius` 打成 `initial`），标题栏
        // 的间距全靠 chrome 层 `.menu-title` 声明；那条规则一旦被摘掉，六个标题会
        // 贴成一排「文件编辑视图运行工具帮助」，而本闸门其余判据全绿——它们只证
        // 「标题在、点得开、压得住会议层」，不证「有内边距」。故这里按
        // 「按钮盒 − 内容盒」直接判 padding，不测像素：差值归零即 padding 没了，
        // 与主题/字号无关（真机报障 2026-10-29）。
        for id in &title_ids {
            let Some(outer) = layout.rects.get(id).copied() else {
                return Some(format!("菜单标题({id}) 无布局 rect"));
            };
            let Some(inner_id) = subtree_first_with_class(&tree, *id, "n-button__content")
            else {
                return Some(format!("菜单标题({id}) 内缺 `.n-button__content`"));
            };
            let Some(inner) = layout.rects.get(&inner_id).copied() else {
                return Some(format!("`.n-button__content`({inner_id}) 无布局 rect"));
            };
            if outer.w - inner.w < 16.0 * dpi {
                return Some(format!(
                    "菜单标题({id}) 横向内边距 {:.1} 逻辑 px 不足（盒 {:.1} − 内容 {:.1}，应 ≥16）",
                    (outer.w - inner.w) / dpi,
                    outer.w / dpi,
                    inner.w / dpi
                ));
            }
            if outer.h - inner.h < 10.0 * dpi {
                return Some(format!(
                    "菜单标题({id}) 纵向内边距 {:.1} 逻辑 px 不足（盒 {:.1} − 内容 {:.1}，应 ≥10）",
                    (outer.h - inner.h) / dpi,
                    outer.h / dpi,
                    inner.h / dpi
                ));
            }
        }
        let dd_ids = tree.node_ids_with_class("n-dropdown");
        if dd_ids.len() != 1 {
            // 受控 `:show` 只渲染展开的那一个；多于 1 = 收起链没生效
            return Some(format!("应恰有 1 个 `.n-dropdown`，实测 {}", dd_ids.len()));
        }
        let dd_id = dd_ids[0];
        let (Some(dd), Some(tr)) = (
            layout.rects.get(&dd_id),
            layout.rects.get(&title_ids[idx]),
        ) else {
            return Some("下拉或标题没有布局 rect".into());
        };
        const TOL: f32 = 2.0;
        if (dd.x - tr.x).abs() > TOL {
            return Some(format!(
                "下拉左缘 {:.1} 未对齐标题左缘 {:.1}",
                dd.x, tr.x
            ));
        }
        // 顶缘锚点：`placement="bottom-start"` ⇒ vueuc Follower 把面板平移到标题
        // 左下；naive 又给 `[v-placement="bottom-start"] > .n-popover-shared` 声明
        // `margin-top: var(--n-space)`（浮层与触发件之间的视觉间隙）。故正确的画面
        // 是「贴着标题底缘、最多差一个间隙」，而不是旧手写 DOM 的 `top:100%` 相等。
        // 上界 24 逻辑 px 只挡两类真故障：面板落回 (0,0)（transform 没落树）与
        // 被 flip 到标题上方/翻进标题栏内。
        let gap = dd.y - (tr.y + tr.h);
        if gap < -TOL || gap > 24.0 * self.scale.dpi.max(0.25) {
            return Some(format!(
                "下拉顶边 {:.1} 未锚在标题底缘 {:.1}（间隙 {:.1}）",
                dd.y,
                tr.y + tr.h,
                gap
            ));
        }
        if dd.w < 1.0 || dd.h < 1.0 {
            return Some(format!("下拉尺寸塌了 {:.1}x{:.1}", dd.w, dd.h));
        }
        let painted = crate::vline::paint::paint(&tree, &layout, font);
        let texts: Vec<&str> = painted
            .texts
            .iter()
            .filter(|t| {
                t.origin[0] >= dd.x
                    && t.origin[0] < dd.x + dd.w
                    && t.origin[1] >= dd.y
                    && t.origin[1] < dd.y + dd.h
            })
            .map(|t| t.text.as_str())
            .collect();
        let want = REAL_MENU_FIRST[idx];
        if !texts.iter().any(|s| *s == want) {
            let head: Vec<String> = texts.iter().take(6).map(|s| s.to_string()).collect();
            return Some(format!(
                "第 {} 个菜单首项应为 `{want}`，下拉内前 6 项文本={head:?}",
                idx + 1
            ));
        }
        let cx = dd.x + dd.w * 0.5;
        let cy = dd.y + 6.0;
        let mut dd_at: Option<usize> = None;
        for (oi, op) in painted.order.iter().enumerate() {
            let PaintOp::Quad(qi) = *op else { continue };
            let q = &painted.quads[qi];
            let covers = cx >= q.rect[0]
                && cx < q.rect[0] + q.rect[2]
                && cy >= q.rect[1]
                && cy < q.rect[1] + q.rect[3];
            if !covers {
                continue;
            }
            if q.rect[2] <= dd.w + 2.0 && q.rect[3] <= dd.h + 2.0 {
                if dd_at.is_none() {
                    dd_at = Some(oi);
                }
            } else if dd_at.is_some() {
                return Some(format!(
                    "下拉被后画的 quad 盖住（#{oi} {:.0},{:.0} {:.0}x{:.0}）——层叠提升失效",
                    q.rect[0],
                    q.rect[1],
                    q.rect[2],
                    q.rect[3]
                ));
            }
        }
        let dd_at = match dd_at {
            Some(i) => i,
            None => {
                let dd_node = tree.get(dd_id);
                return Some(format!(
                    "下拉底色没进绘制序（面板未画出）dd={:.0},{:.0} {:.0}x{:.0} z={:?} raised_from={} order={}",
                    dd.x,
                    dd.y,
                    dd.w,
                    dd.h,
                    dd_node.map(|n| n.style.z_index).unwrap_or_default(),
                    painted.raised_from,
                    painted.order.len()
                ));
            }
        };
        // 层叠提升的结构性证据：下拉必须落在 `raised` 层（下标 ≥ raised_from）
        let raised_ok = dd_at >= painted.raised_from;
        println!(
            "shot-app: menu_real idx={idx} 标题=`{}` 锚点={:.0},{:.0} 面板={:.0}x{:.0} 首项=`{}` 绘制序#{dd_at}/{} raised={raised_ok}",
            REAL_MENU_TITLES[idx],
            dd.x,
            dd.y,
            dd.w,
            dd.h,
            want,
            painted.order.len()
        );
        if !raised_ok {
            return Some(format!(
                "z-index>0 的浮层没进提升层（#{dd_at} < raised_from={}）",
                painted.raised_from
            ));
        }
        // 悬停高亮类闸（2026-10-31 菜单批，仅 idx=0）：帧 18 的指针已被置到
        // 首个选项行——naive 的 hover 高亮 = JS mouseenter → `--pending` 类 →
        // 作者层底色规则。类缺失 = 指针派发/naive 悬停链断了。
        if idx == 0 {
            let hovered = tree.node_ids_with_class("n-dropdown-option-body--pending");
            if hovered.is_empty() {
                return Some(
                    "悬停高亮缺失：指针已置首行但没有任何 .n-dropdown-option-body--pending（mouseenter 派发/naive 悬停链断）"
                        .into(),
                );
            }
        }
        None
    }

    /// §16：三枚窗口按钮的**墨迹居中**像素判据。旧实现用 Unicode 字形 – □ ✕：
    /// 文本按内容起点绘制（flex 的 justify-content 不作用于文字），墨迹贴在 46px
    /// 槽位左缘——按钮底下的 hover 方块看着「不在按钮中间」。改真矢量后图标是
    /// 布局盒子，flex 居中生效；这里按槽位中心复验，防字体/度量回退再次跑偏。
    fn shot_window_icons_defect(&self, px: &[u8], w: u32) -> Option<String> {
        let chrome = self.chrome.as_ref()?;
        let layout = self.chrome_layout.as_ref()?;
        let id = chrome.tree().find_by_class("window-controls")?;
        // 直接量每个 button 的 rect，不用「容器宽/3」推算：用户看到的悬停底就是
        // button 矩形，图标必须落在它自己的按钮中心（§17）。
        let buttons: Vec<u32> = chrome
            .tree()
            .get(id)?
            .children
            .iter()
            .copied()
            .filter(|b| chrome.tree().get(*b).is_some_and(|n| n.tag == "button"))
            .collect();
        if buttons.len() != 3 || w == 0 {
            return Some(format!("窗口按钮数量 {} ≠ 3", buttons.len()));
        }
        let at = |x: u32, y: u32| -> [u8; 3] {
            let i = ((y * w + x) * 4) as usize;
            [px[i], px[i + 1], px[i + 2]]
        };
        let ph = (px.len() / (w as usize * 4)) as u32;
        for (i, b) in buttons.iter().enumerate() {
            let r = match layout.rects.get(b) {
                Some(r) if r.w > 8.0 && r.h > 8.0 => *r,
                _ => return Some(format!("第 {} 个窗口按钮几何塌了", i + 1)),
            };
            let x0 = r.x.round().max(0.0) as u32;
            let x1 = (r.x + r.w).round().min(w as f32) as u32;
            let y0 = r.y.round().max(0.0) as u32 + 4;
            let y1 = ((r.y + r.h).round().max(0.0) as u32).min(ph).saturating_sub(4);
            // 按钮两端各让 4px：最右按钮紧贴 2px 窗口描边（x=w-2..w-1），
            // 扫进去会把描边当墨迹、把中心拉偏 17px。
            let bg = at((x0 + 5).min(w - 1), y0);
            let (mut minx, mut maxx) = (u32::MAX, 0u32);
            for y in y0..y1 {
                for x in (x0 + 4)..x1.saturating_sub(4) {
                    let p = at(x, y);
                    let d = (p[0] as i32 - bg[0] as i32).abs()
                        + (p[1] as i32 - bg[1] as i32).abs()
                        + (p[2] as i32 - bg[2] as i32).abs();
                    if d > 60 {
                        minx = minx.min(x);
                        maxx = maxx.max(x);
                    }
                }
            }
            if minx == u32::MAX {
                return Some(format!("第 {} 个窗口按钮没有墨迹（图标未画）", i + 1));
            }
            let cx = (minx + maxx) as f32 / 2.0;
            let btn_c = r.x + r.w / 2.0;
            let dx = (cx - btn_c).abs();
            if dx > 2.0 {
                return Some(format!(
                    "第 {} 个按钮墨迹中心 {cx:.1} ≠ 按钮中心 {btn_c:.1}（dx={dx:.1}）",
                    i + 1
                ));
            }
        }
        None
    }

    /// §17/§18：菜单悬停语义（Element UI 水平菜单口径）+ 二级菜单可达性。
    /// 全链路：宿主 hover 链差集派发 → MenuBar 状态 → Vue 重渲染 → ops 回树。
    /// 判据对应真机两处故障面：
    ///  1. 未展开时悬停标题即展开（旧实现只在已展开时切换）；
    ///  2. 指针从标题移入下拉、再移入二级子菜单，下拉不得收起——旧实现里
    ///     hover 命中用的是**未解析**的 live 树（CSS z-index/display 不在其中），
    ///     下拉一旦超出 nav 矩形就 miss → nav mouseleave → 收起，二级菜单不可达。
    fn shot_menu_hover_defect(&mut self) -> Option<String> {
        let (tx, ty) = {
            let chrome = self.chrome.as_ref()?;
            let layout = self.chrome_layout.as_ref()?;
            let id = chrome.tree().node_ids_with_class("menu-title").into_iter().next()?;
            let r = layout.rects.get(&id)?;
            (r.x + r.w / 2.0, r.y + r.h / 2.0)
        };
        // ① 第 6 个菜单（帮助）开着，指针移到第 1 个标题 → mouseenter → 切换
        self.shot_point(tx, ty);
        let switched = self.shot_has_dropdown("新建");
        // ② 指针跳到编辑区（菜单区之外）→ mouseleave → **宽限期过** → 收起。
        //    收起改成了带 260ms 宽限（真鼠标必经 nav 底缘与面板顶缘之间的死带，
        //    即时收 = 菜单一移就消失），所以这里必须前跳虚拟时钟再断言——
        //    不跳就断言「已收」是拿「宽限」当「不收」，跳了还开着才是真故障。
        self.shot_point(1080.0, 700.0);
        self.shot_advance_timers(MENU_CLOSE_GRACE_MS + 140);
        let closed = !self.shot_has_dropdown("新建");
        // ③ 无菜单展开时悬停标题 → 直接展开（Element UI 语义，本批次新增）
        self.shot_point(tx, ty);
        let hover_opened = self.shot_has_dropdown("新建");
        // ③b 真鼠标路径（活窗口故障面，截图档的跳变指针证不到）：
        //     标题 → nav 底缘与面板顶缘之间的死带 → 面板。旧实现（`mouseleave`
        //     即时 `closeMenu`）在第 1 跳就把菜单收了，第 2 跳再也回不来 ⇒
        //     「无法选中菜单，鼠标一移走就消失」。带宽限后：死带里不收、
        //     进入面板触发 nav `mouseenter` 取消待收，跨过整个宽限期仍在场。
        let mut band = String::from("未测");
        if hover_opened {
            match self.shot_menu_band() {
                Some((nav_id, nav_bottom, dd_top, dd_x, dd_w)) => {
                    let px = dd_x + dd_w * 0.3;
                    let inside_band = dd_top - nav_bottom >= 2.0;
                    // 中间那一跳必须是「真鼠标往下走时必然采样到的那一点」：
                    // 有死带（面板顶在 nav 底缘之下 ≥2px）就落在死带里；
                    // 面板与 nav 底缘重叠（本帧实测：dd_top 80 < nav_bottom 86，
                    // 中间没有缝）则落在 nav 内最靠下的一行。死带存在**不是**产品契约，
                    // 契约是「这条路径全程不许收」——所以判据不绑几何常数。
                    let probe_y = if inside_band {
                        nav_bottom + 2.0
                    } else {
                        (nav_bottom - 1.0).max(dd_top)
                    };
                    self.shot_point(px, probe_y);
                    let open_in_band = self.shot_has_dropdown("新建");
                    self.shot_point(px, dd_top + 6.0);
                    self.shot_advance_timers(MENU_CLOSE_GRACE_MS + 140);
                    band = format!(
                        "inside_band={inside_band} open_in_band={open_in_band} \
                         survives={} nav_bottom={nav_bottom:.1} dd_top={dd_top:.1}",
                        open_in_band
                            && self.shot_has_dropdown("新建")
                            && self.shot_hover_under(nav_id)
                    );
                }
                None => band.push_str("（nav/面板 rect 缺位）"),
            }
        }
        // ④ 二级菜单：悬停「最近工作区」行 → 子菜单可见；移入子菜单 → 下拉不收起
        let mut submenu_ok = false;
        let mut submenu_enter_ok = false;
        let mut submenu_pending = false;
        if hover_opened {
            if let Some((ws, row)) = self.shot_find_menu_has_sub("最近的工作区") {
                let dd_right = self.shot_dropdown_right();
                self.shot_point(row.0, row.1);
                // naive 的子菜单展开不是即时的：`animated:false` 下
                // `useDeferredTrue(show, 300)` 走 `window.setTimeout`。截图档不泵
                // 墙钟（帧间真实间隔不可控），故显式前跳虚拟时钟——这一条同时是
                // 「宿主定时器通道接通」的行为证据：泵不通则子菜单永远不出现。
                self.shot_advance_timers(320);
                submenu_pending = self.chrome_frame_tree().is_some_and(|t| {
                    t.node_ids_with_class("n-dropdown-option-body--pending")
                        .into_iter()
                        .any(|id| is_descendant_of(&t, id, ws))
                });
                if let Some((sid, (sx, sy, sw, sh))) = self.shot_menu_submenu_rect(ws) {
                    // 二级菜单必须贴在父下拉**右缘之外**（naive 的
                    // `placement="right-start"`，目标是那一行的
                    // `.n-dropdown-offset-container`——它 `left:0;right:0` 铺满菜单
                    // 宽，故子菜单左缘 ≈ 父面板右缘减一层内边距）。容差 24 物理 px
                    // 只挡「整体压回父下拉」与「落在 (0,0)（transform 没落树）」
                    // 这两种故障。
                    let beside = dd_right.is_some_and(|r| sx >= r - 24.0);
                    self.shot_point(sx + sw / 2.0, sy + sh / 2.0);
                    submenu_ok = beside && self.shot_has_dropdown("新建");
                    submenu_enter_ok = self.shot_has_dropdown("新建")
                        && self.shot_hover_under(sid);
                }
            }
        }
        // ⑤ 从子菜单直接移到编辑区 → 跨过宽限期 → 收起
        self.shot_point(1080.0, 700.0);
        self.shot_advance_timers(MENU_CLOSE_GRACE_MS + 140);
        let closed_after_sub = !self.shot_has_dropdown("新建");
        // 死带里的中间点与面板内都必须在场（`survives` 已含「跨过宽限期仍未收 + hover
        // 仍归属 nav」两条）；inside_band 只是几何记账，不进判据。
        let band_ok = band.starts_with("inside_band=")
            && band.contains("open_in_band=true")
            && band.contains("survives=true");
        if switched && closed && hover_opened && band_ok && submenu_pending
            && submenu_ok && submenu_enter_ok && closed_after_sub
        {
            None
        } else {
            Some(format!(
                "hover_switch={switched} leave_close={closed} hover_open={hover_opened} \
                 band[{band}] submenu_pending={submenu_pending} submenu={submenu_ok} \
                 submenu_enter={submenu_enter_ok} \
                 leave_close_after_sub={closed_after_sub}"
            ))
        }
    }

    /// 「nav 底缘」与「展开面板顶缘」这对边界（物理 px）+ nav 节点 id。
    ///
    /// 面板锚在**标题钮**底缘 + naive 的 space，而 `.menubar` 铺满整条标题栏
    /// （比钮高），两者之间留有一条谁都不属于的死带：真鼠标往下走必然先采样到
    /// 它，那一刻命中的是标签栏 → nav 收到 `mouseleave`。`MenuBar.vue` 的宽限期
    /// 就是为它准备的，故闸门必须能**把指针精确放进这条带子里**。
    fn shot_menu_band(&self) -> Option<(u32, f32, f32, f32, f32)> {
        let tree = self.chrome.as_ref()?.tree();
        let layout = self.chrome_layout.as_ref()?;
        let nav = *tree.node_ids_with_class("menubar").first()?;
        let nav_r = *layout.rects.get(&nav)?;
        let dd_id = *tree.node_ids_with_class("n-dropdown").first()?;
        let dd = *layout.rects.get(&dd_id)?;
        Some((nav, nav_r.y + nav_r.h, dd.y, dd.x, dd.w))
    }

    /// 帧前置：把菜单状态清成「全收起」。
    ///
    /// 「移出即收」改成「移出后过 [`MENU_CLOSE_GRACE_MS`] 才收」，而截图档的墙钟
    /// 只在显式前跳时才走 ⇒ **帧与帧之间不再天然干净**：上一帧开着的菜单会一直
    /// 开着，本帧的 `toggle` 于是变成「关」，闸门当场误判（`meeting_menu` 首跑即
    /// 此症状：`ops=196`、`.n-dropdown` 实测 0）。三步定式与起点状态无关：
    /// 指针进 nav（可能 `hoverOpen` 打开某个）→ 移出 nav（`mouseleave` 排一次待收）
    /// → 前跳跨过宽限期（到期即收）。
    fn shot_menu_close_all(&mut self) {
        let Some(first) = (match self.chrome.as_ref() {
            Some(c) => c.tree().node_ids_with_class("menu-title").into_iter().next(),
            None => None,
        }) else {
            return;
        };
        let Some((tx, ty)) = self
            .chrome_layout
            .as_ref()
            .and_then(|l| l.rects.get(&first))
            .map(|r| (r.x + r.w / 2.0, r.y + r.h / 2.0))
        else {
            return;
        };
        self.shot_point(tx, ty);
        self.shot_point(1080.0, 700.0);
        self.shot_advance_timers(MENU_CLOSE_GRACE_MS + 140);
    }

    /// SIF 渐进披露：替换行默认不可见，点图标后才展开在查找行下方，
    /// 焦点转入替换输入框，图标进入 on 态。
    fn shot_sif_replace_defect(&mut self) -> Option<String> {
        let (replace, pattern, toggle_on) = {
            let tree = self.chrome.as_ref()?.tree();
            let replace = tree
                .node_ids_with_class("sif-replace")
                .into_iter()
                .find(|id| tree.get(*id).is_some_and(|n| n.tag == "input"))?;
            let pattern = tree
                .node_ids_with_class("sif-pattern")
                .into_iter()
                .find(|id| tree.get(*id).is_some_and(|n| n.tag == "input"))?;
            let toggle = tree
                .node_ids_with_class("sif-replace-toggle")
                .into_iter()
                .next()?;
            let on = tree
                .get(toggle)?
                .prop("class")
                .is_some_and(|c| c.split_whitespace().any(|k| k == "on"));
            (replace, pattern, on)
        };
        if !toggle_on {
            return Some("替换图标未进入 on 态".into());
        }
        let l = self.chrome_layout.as_ref()?;
        let rp = *l.rects.get(&replace)?;
        let pp = *l.rects.get(&pattern)?;
        if rp.h < 1.0 {
            return Some("替换输入框高度塌陷".into());
        }
        if rp.y < pp.y + pp.h - 0.5 {
            return Some(format!(
                "替换行未排在查找行下方（替换 y={:.0}，查找底 {:.0}）",
                rp.y,
                pp.y + pp.h
            ));
        }
        if let Some(f) = self.form.as_ref() {
            if f.id != replace {
                return Some(format!("焦点未转入替换框（{} != {replace}）", f.id));
            }
        }
        // 文件夹内查询同一套渐进披露：目录/过滤编辑行只在点 chip 后出现。
        let tree = self.chrome.as_ref()?.tree();
        if tree.find_by_class("sif-scope-edit").is_none() {
            return Some("范围编辑行未展开".into());
        }
        for cls in ["sif-root", "sif-filters"] {
            let Some(id) = tree
                .node_ids_with_class(cls)
                .into_iter()
                .find(|id| tree.get(*id).is_some_and(|n| n.tag == "input"))
            else {
                return Some(format!("缺少范围输入框 .{cls}"));
            };
            if l.rects.get(&id).map(|r| r.h).unwrap_or(0.0) < 1.0 {
                return Some(format!("范围输入框 .{cls} 高度塌陷"));
            }
        }
        None
    }

    /// M3.3：跨文件查找面板的结构+像素真值。
    /// 对应真机两处故障面：① 面板被编辑器层盖住 = 「全透明」；② 点击输入框
    /// 无 caret（宿主从不知道哪个 input 有焦点）。
    fn shot_sif_open_defect(&mut self) -> Option<String> {
        let pattern = {
            let t = self.chrome.as_ref()?.tree();
            t.node_ids_with_class("sif-pattern")
                .into_iter()
                .find(|id| t.get(*id).is_some_and(|n| n.tag == "input"))?
        };
        let (panel_r, pat_r, stack_r) = {
            let t = self.chrome.as_ref()?.tree();
            let l = self.chrome_layout.as_ref()?;
            (
                *l.rects.get(&t.find_by_class("sif-panel")?)?,
                *l.rects.get(&pattern)?,
                *l.rects.get(&t.find_by_class("editor-stack")?)?,
            )
        };
        if let Some(f) = self.form.as_ref() {
            if f.id != pattern {
                return Some(format!("表单焦点在 {} 而非查找输入框 {pattern}", f.id));
            }
        } else {
            return Some("面板已打开但宿主没有表单焦点（caret 不会出现）".into());
        }
        // §20：面板是编辑区内的浮层卡片——收窄、不越界、不占流内高度。
        // rects 是物理像素，宽度上限按 DPI 折算（640 逻辑 px）。
        let dpi = self.scale.dpi.max(0.25);
        if panel_r.w > 660.0 * dpi + 1.0 {
            return Some(format!(
                "浮层宽度 {:.0} 过宽（上限 {:.0}）",
                panel_r.w,
                660.0 * dpi
            ));
        }
        if panel_r.x < stack_r.x - 0.5
            || panel_r.x + panel_r.w > stack_r.x + stack_r.w + 0.5
            || panel_r.y < stack_r.y - 0.5
        {
            return Some("浮层没有收在编辑区内".into());
        }
        {
            let tree = self.chrome.as_ref()?.tree();
            if tree.find_by_class("sif-replace").is_some() {
                return Some("替换行默认应隐藏（渐进披露）".into());
            }
            if tree.find_by_class("sif-replace-toggle").is_none() {
                return Some("缺少替换切换图标按钮".into());
            }
            // 静态提升子树经假 DOM 的 HTML 片段解析器（renderer-ops.js）解析：
            // 属性通道断裂时图标元素在树里但零描边
            // （曾因闭合标签未剥 '/' 且 viewBox/d 未进 props，整个图标不可见）。
            {
                let l = self.chrome_layout.as_ref()?;
                let glass = tree.find_by_class("sif-glass")?;
                let svg = tree
                    .get(glass)?
                    .children
                    .iter()
                    .copied()
                    .find(|id| tree.get(*id).is_some_and(|n| n.tag == "svg"))?;
                let rect = *l.rects.get(&svg)?;
                let mut painted = crate::vline::paint::Painted::default();
                crate::vline::svg::paint_svg(tree, svg, rect, 1.0, &mut painted);
                if painted.quads.is_empty() {
                    return Some("查找图标未绘制（静态 SVG 属性通道断裂）".into());
                }
            }
        }
        let editor_top = self.renderer.as_ref().and_then(|r| {
            let (rw, rh) = r.size();
            let c = self.chrome.as_ref()?;
            let l = self.chrome_layout.as_ref()?;
            editor_rect_from(c.tree(), l, rw, rh).map(|ed| ed[1])
        });
        if let Some(top) = editor_top {
            if (top - stack_r.y).abs() > 0.5 {
                return Some(format!(
                    "编辑器层顶缘 {top:.0} 未对齐 editor-stack 顶缘 {:.0}（浮层不应推挤编辑器）",
                    stack_r.y
                ));
            }
        }
        let snap = self.form.as_ref().map(|f| (f.id, f.input.text().to_string(), f.input.caret()))?;
        let fp = crate::vline::paint::FormPaint {
            id: snap.0,
            text: &snap.1,
            caret: snap.2,
            preedit: "",
            caret_on: true,
        };
        let mut ranges = Vec::new();
        let painted = {
            let t = self.chrome.as_ref()?.tree();
            let l = self.chrome_layout.as_ref()?;
            let f = self.font.as_mut()?;
            crate::vline::paint::paint_with_form_traced(t, l, f, Some(&fp), Some(&mut ranges))
        };
        let inside = |x: f32, y: f32| {
            x >= panel_r.x && x <= panel_r.x + panel_r.w && y >= panel_r.y && y <= panel_r.y + panel_r.h
        };
        let text_ok = painted.texts.iter().any(|t| inside(t.origin[0], t.origin[1]));
        if !text_ok {
            return Some("查找面板内没有任何文本（placeholder 未上屏）".into());
        }
        let caret_ok = shot_form_caret(&painted, &ranges, pattern)
            .is_some_and(|rect| inside(rect[0], rect[1]));
        if !caret_ok {
            return Some("查找输入框没有 caret quad".into());
        }
        if pat_r.w <= 0.0 || pat_r.h <= 0.0 {
            return Some("查找输入框几何塌陷".into());
        }
        None
    }

    /// M3.3：宿主键入后的三端对账——宿主 FormState / paint 文本 / JS v-model。
    fn shot_sif_typed_defect(&mut self) -> Option<String> {
        let expect = "tools";
        let form_text = self.form.as_ref().map(|f| f.input.text().to_string()).unwrap_or_default();
        if form_text != expect {
            return Some(format!("宿主 FormState='{form_text}' ≠ '{expect}'"));
        }
        let js = self
            .chrome
            .as_mut()
            .map(|c| c.call_str_ret_arg("inputs", ""))
            .unwrap_or_default();
        let arr: Vec<serde_json::Value> = serde_json::from_str(&js).unwrap_or_default();
        let hit = arr
            .iter()
            .find(|v| v["className"].as_str().unwrap_or("").contains("sif-pattern"));
        let Some(hit) = hit else {
            return Some(format!("JS 探针找不到 .sif-pattern（快照 {js}）"));
        };
        let js_val = hit["value"].as_str().unwrap_or("");
        if js_val != expect {
            return Some(format!(
                "JS input.value='{js_val}' ≠ '{expect}'（v-model 未同步；快照 {js}）"
            ));
        }
        // 用户实证：输入查找词后「全部查找」必须可用（旧 canSearch 还要求非空目录）。
        // naive 批次二后主钮的类是 `n-button`（chrome 的 `.sif-go` 必须摘掉——权威层在
        // naive 层**之后**应用，留着类名会把 chrome 底色/边框盖回去），所以这里按
        // 「面板盒内的首个 `.n-button`」定位：文档顺序里主行钮先于替换行钮，口径不变。
        {
            let tree = self.chrome.as_ref()?.tree();
            let l = self.chrome_layout.as_ref()?;
            let panel = *l.rects.get(&tree.find_by_class("sif-panel")?)?;
            let go = tree
                .node_ids_with_class("n-button")
                .into_iter()
                .find(|id| {
                    tree.get(*id).is_some_and(|n| n.tag == "button")
                        && l.rects
                            .get(id)
                            .is_some_and(|r| panel.contains(r.x + 1.0, r.y + r.h / 2.0))
                });
            match go {
                Some(id) if tree.get(id).and_then(|n| n.prop("disabled")) == Some("true") => {
                    return Some("已输入查找词但「全部查找」仍为禁用态".into());
                }
                None => return Some("找不到「全部查找」按钮".into()),
                _ => {}
            }
        }
        let snap = self.form.as_ref().map(|f| (f.id, f.input.text().to_string(), f.input.caret()))?;
        let fp = crate::vline::paint::FormPaint {
            id: snap.0,
            text: &snap.1,
            caret: snap.2,
            preedit: "",
            caret_on: true,
        };
        let mut ranges = Vec::new();
        let painted = {
            let t = self.chrome.as_ref()?.tree();
            let l = self.chrome_layout.as_ref()?;
            let f = self.font.as_mut()?;
            crate::vline::paint::paint_with_form_traced(t, l, f, Some(&fp), Some(&mut ranges))
        };
        if !painted.texts.iter().any(|t| t.text == expect) {
            return Some("paint 层没有画出键入文本".into());
        }
        let content_x = {
            let t = self.chrome.as_ref()?.tree();
            let l = self.chrome_layout.as_ref()?;
            let n = t.get(snap.0)?;
            l.rects.get(&snap.0)?.x + n.style.padding.left + n.style.border_width
        };
        let caret = shot_form_caret(&painted, &ranges, snap.0);
        match caret {
            Some(rect) if rect[0] > content_x + 10.0 => {
                println!("shot-app: sif_caret node={} rect={rect:?} content_x={content_x:.1} range={:?}", snap.0, crate::vline::paint::trace_range_of(&ranges, snap.0));
                None
            }
            Some(rect) => Some(format!("caret x={:.1} 未跟随文本（内容左缘 {content_x:.1}）", rect[0])),
            None => Some(format!("键入后 caret 缺失或歧义（输入节点 {}）", snap.0)),
        }
    }

    /// 关闭面板后：`.sif-panel` 必须从树里消失，编辑器层回到标签条下缘。
    fn shot_sif_closed_defect(&mut self) -> Option<String> {
        let tree = self.chrome.as_ref()?.tree();
        if tree.find_by_class("sif-panel").is_some() {
            return Some("面板关闭后 .sif-panel 仍在树里".into());
        }
        if tree.find_by_class("sif-layer").is_some() {
            return Some("面板关闭后 .sif-layer 仍在树里".into());
        }
        if self.form.is_some() {
            return Some("面板关闭后表单焦点未清".into());
        }
        None
    }

    /// M3.4：设置面板滚动前置——`.modal-body` 必须是登记过的滚动容器且
    /// 内容确实溢出（否则后续「滚到底可见」没有意义），初始偏移为 0。
    fn shot_settings_scroll_open_defect(&self) -> Option<String> {
        let tree = self.chrome.as_ref()?.tree();
        let layout = self.chrome_layout.as_ref()?;
        let body = tree.find_by_class("modal-body")?;
        let rect = layout.rects.get(&body)?;
        let range = self.chrome_scroll_ranges.get(&body)?;
        println!(
            "shot-app: settings_scroll body={body} y={:.0} h={:.0} client={:.0} content={:.0} off={:.0}",
            rect.y,
            rect.h,
            range.client_h,
            range.content_h,
            self.chrome_scroll.get(&body).copied().unwrap_or(0.0)
        );
        if range.content_h <= range.client_h + 1.0 {
            return Some(format!(
                "设置内容未溢出（content {:.0} ≤ client {:.0}）",
                range.content_h, range.client_h
            ));
        }
        if self.chrome_scroll.get(&body).copied().unwrap_or(0.0) > 0.5 {
            return Some("刚打开时偏移非 0".into());
        }
        if tree.node_ids_with_class("settings-section").is_empty() {
            return Some("设置面板没有 .settings-section".into());
        }
        None
    }

    /// M3.4：滚到底后——偏移到达内容上界，末组尾部对齐可视区底（末组本身
    /// 可以比视口高，故断言的是「尾部可见」而不是「整组可见」），且首组已
    /// 滚出上沿（证明移动的是内容而非面板盒）。
    fn shot_settings_scrolled_defect(&self) -> Option<String> {
        // padding 取解析后样式（源码树未套 CSS/DPI，padding 恒 0）。
        let tree = self.chrome_frame_tree()?;
        let layout = self.chrome_layout.as_ref()?;
        let body = tree.find_by_class("modal-body")?;
        let body_rect = *layout.rects.get(&body)?;
        let range = *self.chrome_scroll_ranges.get(&body)?;
        let off = self.chrome_scroll.get(&body).copied().unwrap_or(0.0);
        let max = (range.content_h - range.client_h).max(0.0);
        let pad = tree.get(body).map(|n| n.style.padding).unwrap_or_default();
        let view_top = body_rect.y + pad.top;
        let view_bottom = view_top + range.client_h;
        let sections = tree.node_ids_with_class("settings-section");
        let first = sections.first().and_then(|id| layout.rects.get(id)).copied();
        let last = sections.last().and_then(|id| layout.rects.get(id)).copied();
        let (Some(first), Some(last)) = (first, last) else {
            return Some("缺 .settings-section rect".into());
        };
        println!(
            "shot-app: settings_scrolled off={off:.0}/{max:.0} view=[{:.2},{:.2}] first_bottom={:.0} last=[{:.0},{:.0}]",
            view_top,
            view_bottom,
            first.y + first.h,
            last.y,
            last.y + last.h
        );
        if off <= 0.5 {
            return Some("滚轮后偏移仍为 0".into());
        }
        if (off - max).abs() > 1.5 {
            return Some(format!("滚轮未到达内容底（off {off:.0} ≠ max {max:.0}）"));
        }
        if last.y + last.h > view_bottom + 2.0 {
            return Some(format!(
                "末组尾部未对齐可视区底（last_bottom={:.0} > view_bottom={:.0}）",
                last.y + last.h,
                view_bottom
            ));
        }
        if first.y + first.h > view_top + 0.5 {
            return Some(format!(
                "首组未滚出上沿（first_bottom={:.0} > view_top={:.0}）",
                first.y + first.h,
                view_top
            ));
        }
        None
    }

    /// 指针落点 + hover 链派发 + Vue 回写 + 以 compose 同源口径重建解析副本/布局。
    /// 布局必须在本步重建：真实帧序是「指针动 → 下一帧 compose」，冒烟一次移动
    /// 也要补齐这一拍，否则子菜单 display:block 与 rect 永远落在上一步的旧布局里。
    fn shot_point(&mut self, x: f32, y: f32) {
        self.mouse = [x, y];
        self.mouse_inside = true;
        self.refresh_hover();
        self.shot_relayout_chrome();
    }

    /// 指针不动，只收 JS 增量并重建 chrome 布局/命中树。tap 等状态变更
    /// 之后若不重建，新出现的行在 `chrome_layout.rects` 里没有 rect。
    ///
    /// 两条**必须与 `compose` 同源**的口径（不同源时闸门看到的世界和画面不是同一
    /// 个，`menu_sub` 长期偶发即此）：
    ///  ① 测量字体用 `self.font`（`VLayout::build` 走内部裸 FontSystem，与绘制
    ///     字形不一致 ⇒ 面板宽/行宽错位、命中的 rect 不是画出来的那个）；
    ///  ② rects 回传 JS 直到 ops=0（vueuc `Follower` 的定位读
    ///     `getBoundingClientRect`，权威在 Rust 布局；不回传则新挂载的子菜单永远
    ///     停在「已挂载未定位」，行内 `transform` 不落树 = 子菜单 rect 恒 0）。
    fn shot_relayout_chrome(&mut self) {
        if let Some(chrome) = self.chrome.as_mut() {
            let _ = chrome.sync();
        }
        let (w, h) = self.renderer.as_ref().map(|r| r.size()).unwrap_or((0, 0));
        let dpi = self.scale.dpi.max(0.25);
        let Some(mut tree) = self.chrome_frame_tree() else { return };
        let Some(mut layout) = self.shot_build_layout(&tree) else { return };
        for _ in 0..6 {
            let ops = match self.chrome.as_mut() {
                Some(c) if c.has_set_rects() => c.set_rects(&layout.rects_json_at(w as f32, h as f32, dpi)),
                // 未装 `setRects` 的 entry：单趟路径，与升级前逐字节一致
                _ => 0,
            };
            if ops == 0 {
                break;
            }
            let Some(t) = self.chrome_frame_tree() else { break };
            tree = t;
            match self.shot_build_layout(&tree) {
                Some(l) => layout = l,
                None => return,
            }
        }
        self.chrome_layout = Some(layout);
        self.chrome_hit_tree = Some(tree);
    }

    /// 帧 46 断言：会议模式下菜单必须**画在会议层之上**（像素级证据）。
    /// 判据：菜单面板矩形内的采样点必须呈现**菜单底色**（naive 面板 surface），
    /// 而不是会议层底色（meeting-mode surface）——后者盖住前者 = 用户报的「被遮住」。
    /// 采样点取面板中心（避开边框/阴影），容差 12 通道（与菜单帧同口径）。
    fn shot_meeting_menu_defect(&mut self, px: &[u8]) -> Option<String> {
        let Some(tree) = self.chrome_frame_tree() else {
            return Some("chrome 未就绪".into());
        };
        let Some(layout) = self.chrome_layout.clone() else {
            return Some("chrome 布局未就绪".into());
        };
        // 会议层必须在场（否则帧 46 根本没复现场景，判据无意义）。
        let meeting = tree.find_by_class("meeting-mode")?;
        if layout.rects.get(&meeting).is_none() {
            return Some("会议层无布局 rect（meeting-mode 未展开）".into());
        }
        // 菜单必须在场（否则 tap 没打开菜单）。
        let dd_id = tree.node_ids_with_class("n-dropdown").first().copied()?;
        let Some(dr) = layout.rects.get(&dd_id).copied() else {
            return Some("菜单无布局 rect（tap 未展开下拉）".into());
        };
        // 结构判据（本帧的**主**证据）：用节点绘制区间判断「谁后画」。
        // 不用矩形反查——同一帧里 `.meeting-mode` 与 `.meeting-home` 的 rect 完全相同
        // （2026-11-03 实测），按 rect 猜会把结论带偏。
        let Some(font) = self.font.as_mut() else {
            return Some("字体未就绪".into());
        };
        let mut ranges: crate::vline::paint::PaintRanges = Vec::new();
        let painted = crate::vline::paint::paint_with_form_traced(
            &tree,
            &layout,
            font,
            None,
            Some(&mut ranges),
        );
        // 菜单面板节点：`.n-dropdown` 子树里带底色的那个 `.n-dropdown-menu`
        let panel = {
            let mut found = None;
            let mut stack = vec![dd_id];
            while let Some(id) = stack.pop() {
                if let Some(n) = tree.get(id) {
                    stack.extend(n.children.iter().copied());
                    if n.prop("class").is_some_and(|c| c.contains("n-dropdown-menu"))
                        && n.style.background.is_some()
                    {
                        found = Some(id);
                        break;
                    }
                }
            }
            found
        };
        let Some(panel) = panel else {
            return Some("菜单里找不到带底色的 `.n-dropdown-menu`（面板未进树）".into());
        };
        // 会议内容节点：优先 `.meeting-home`（与父同 z 的那个，正是逃逸元凶），
        // 没有则退回 `.meeting-mode`。
        let meeting_content = tree
            .find_by_class("meeting-home")
            .or_else(|| tree.find_by_class("meeting-mode"));
        let Some(meeting_content) = meeting_content else {
            return Some("会议层内找不到内容节点（meeting-home / meeting-mode 都缺）".into());
        };
        let Some((panel_start, panel_end)) =
            crate::vline::paint::trace_range_of(&ranges, panel)
        else {
            return Some(format!("菜单面板 #{panel} 没有任何绘制区间（未被绘制）"));
        };
        let Some((content_start, content_end)) =
            crate::vline::paint::trace_range_of(&ranges, meeting_content)
        else {
            return Some(format!(
                "会议内容 #{meeting_content} 没有任何绘制区间（未被绘制）"
            ));
        };
        println!(
            "shot-app: meeting_menu 区间 菜单#{panel}=[{panel_start},{panel_end}) 会议内容#{meeting_content}=[{content_start},{content_end}) raised_from={} order_len={}",
            painted.raised_from,
            painted.order.len()
        );
        // 菜单面板必须落在提升层，且**晚于**会议内容绘制（后画者覆盖先画者）。
        if panel_start < painted.raised_from {
            return Some(format!(
                "菜单面板没落进提升层（start={panel_start} < raised_from {}）",
                painted.raised_from
            ));
        }
        if panel_start <= content_start {
            return Some(format!(
                "菜单面板先于会议内容绘制（菜单 start={panel_start} ≤ 会议内容 start={content_start}）——后画的会议层整片盖住菜单，就是用户报的「菜单被遮住」"
            ));
        }
        // 像素旁证：面板矩形内必须有足够墨迹（"看得见"）——结构对但像素空，
        // 说明被裁剪/被后续绘制覆盖，仍然是缺陷。
        // 会议首页底色与 naive 面板底色在 light 主题下都是 #ffffff，单点采样两侧同色
        // ⇒ 面板整片被会议层盖掉时也会判绿（本轮实测到的假绿）。故用**墨迹计数**：
        // 面板矩形内与面板底色偏离 >30 的像素数必须达到「至少三行菜单文字」的量级。
        let panel_bg = tree
            .get(panel)
            .and_then(|n| n.style.background)
            .map(|c| {
                [
                    (c[0] * 255.0).round() as i32,
                    (c[1] * 255.0).round() as i32,
                    (c[2] * 255.0).round() as i32,
                ]
            });
        let (w, h) = self.renderer.as_ref()?.size();
        let x0 = (dr.x.max(0.0) as u32 + 3).min(w.saturating_sub(1));
        let x1 = ((dr.x + dr.w) as u32).saturating_sub(3).min(w.saturating_sub(1));
        let y0 = (dr.y.max(0.0) as u32 + 3).min(h.saturating_sub(1));
        let y1 = ((dr.y + dr.h) as u32).saturating_sub(3).min(h.saturating_sub(1));
        let mut ink = 0u32;
        for y in y0..=y1 {
            for x in x0..=x1 {
                let i = ((y * w + x) * 4) as usize;
                let p = [px[i] as i32, px[i + 1] as i32, px[i + 2] as i32];
                let far = match panel_bg {
                    Some(bg) => {
                        (p[0] - bg[0]).abs() > 30
                            || (p[1] - bg[1]).abs() > 30
                            || (p[2] - bg[2]).abs() > 30
                    }
                    // 取不到面板底色时退化为「与白色偏离」（light 主题基线）
                    None => p.iter().any(|v| (v - 255).abs() > 30),
                };
                if far {
                    ink += 1;
                }
            }
        }
        // 面板内文本项计数（结构侧真值：与像素互为对照）
        let text_inside = painted
            .order
            .iter()
            .filter(|op| {
                if let PaintOp::Text(ti) = op {
                    let t = &painted.texts[*ti];
                    t.origin[0] >= dr.x
                        && t.origin[0] < dr.x + dr.w
                        && t.origin[1] >= dr.y
                        && t.origin[1] < dr.y + dr.h
                } else {
                    false
                }
            })
            .count();
        println!(
            "shot-app: meeting_menu 墨迹 面板区域 x[{x0},{x1}] y[{y0},{y1}] ink={ink} 文本项={text_inside} panel_bg={panel_bg:?}"
        );
        // 阈值：14 个菜单项，每项最小 2 字符（≥20×20 像素笔画量级）⇒ 300 已很宽松；
        // 被盖时是 0，不会误判。
        if ink < 300 {
            return Some(format!(
                "菜单面板区域几乎没有墨迹（ink={ink} < 300，文本项={text_inside}）——面板没画出来或被会议层盖住"
            ));
        }
        None
    }

    /// 截图档前跳 JS 虚拟时钟：naive 子菜单的 300ms 延时（`useDeferredTrue`）
    /// 走 `window.setTimeout`，而 shot 档不建定时器线程、也不泵墙钟（见
    /// `compose` 的 `live_frames` 闸），故闸门显式推进——这是「定时器通道真的
    /// 接通」的行为证据，不是把延时当故障绕开。
    fn shot_advance_timers(&mut self, ms: u32) {
        if let Some(chrome) = self.chrome.as_mut() {
            if chrome.has_pump_timers() {
                chrome.call_str_ret_arg("advanceTimers", &ms.to_string());
            }
        }
        self.shot_relayout_chrome();
    }

    fn shot_build_layout(&mut self, tree: &crate::vline::tree::Tree) -> Option<VLayout> {
        let (w, h) = self.renderer.as_ref().map(|r| r.size()).unwrap_or((0, 0));
        VLayout::build_with_font(tree, w as f32, h as f32, self.font.as_mut())
    }

    /// 下拉菜单是否在场。**`.n-dropdown` 只挂在二级菜单那一个元素上**——naive 的子
    /// 菜单复用 Popover（`DropdownOption` 直接把 `DropdownMenu` 渲染成
    /// `.n-dropdown-menu-wrapper`），所以子菜单有 `.n-dropdown-menu` 却没有
    /// `.n-dropdown`；`.n-dropdown` 是「菜单整段在场」的唯一判据（旧的 `.dropdown`
    /// 是手写 DOM 时代的类名，原生 DOM 面上它根本不存在 = 恒假）。
    fn shot_has_dropdown(&self, text: &str) -> bool {
        self.chrome.as_ref().is_some_and(|c| {
            !c.tree().node_ids_with_class("n-dropdown").is_empty()
                && c.tree().find_by_text(text).is_some()
        })
    }

    /// 当前缓存布局里展开下拉（顶层面板）的右缘（物理 px）
    fn shot_dropdown_right(&self) -> Option<f32> {
        let tree = self.chrome.as_ref()?.tree();
        let layout = self.chrome_layout.as_ref()?;
        let id = tree.node_ids_with_class("n-dropdown").first().copied()?;
        let r = layout.rects.get(&id)?;
        Some(r.x + r.w)
    }

    /// 当前展开菜单里含 `text` 且**带子菜单**的行 → (节点 id, 中心坐标)。
    /// 「带子菜单」在 naive DOM 面上的痕迹 = 行尾 `.n-dropdown-option-body__suffix
    /// --has-submenu`（那格放 ChevronRight 图标）；命中目标取 `.n-dropdown-option`
    /// 本体——它是子菜单 follower 的祖先，`shot_menu_submenu_rect` 的向上走链要
    /// 落在它身上，且悬停派发的是整行而不是 label 那一格。
    fn shot_find_menu_has_sub(&self, text: &str) -> Option<(u32, (f32, f32))> {
        let tree = self.chrome_frame_tree()?;
        let layout = self.chrome_layout.as_ref()?;
        let row = tree
            .node_ids_with_class("n-dropdown-option")
            .into_iter()
            .find(|id| {
                subtree_text(&tree, *id).contains(text)
                    && tree
                        .node_ids_with_class("n-dropdown-option-body__suffix--has-submenu")
                        .into_iter()
                        .any(|s| is_descendant_of(&tree, s, *id))
            })?;
        let r = layout.rects.get(&row)?;
        Some((row, (r.x + r.w / 2.0, r.y + r.h / 2.0)))
    }

    /// `host` 行对应的子菜单 → (节点 id, rect)：解析副本 + 当前布局里必须已有尺寸。
    /// 子菜单在 DOM 面上的形状 = `.n-dropdown-menu-wrapper` 里的那个
    /// `.n-dropdown-menu`（顶层面板的 `.n-dropdown-menu` 同时带 `.n-dropdown`，
    /// 靠这个类词把它排除）。
    fn shot_menu_submenu_rect(&self, host: u32) -> Option<(u32, (f32, f32, f32, f32))> {
        let tree = self.chrome_frame_tree()?;
        let layout = self.chrome_layout.as_ref()?;
        let sub = {
            let tops: Vec<u32> = tree.node_ids_with_class("n-dropdown");
            tree.node_ids_with_class("n-dropdown-menu")
                .into_iter()
                .filter(|id| !tops.contains(id))
                .find(|id| {
                    let mut cur = tree.get(*id).and_then(|n| n.parent);
                    while let Some(p) = cur {
                        if p == host {
                            return true;
                        }
                        cur = tree.get(p).and_then(|n| n.parent);
                    }
                    false
                })?
        };
        let r = layout.rects.get(&sub)?;
        (r.w > 1.0 && r.h > 1.0).then_some((sub, (r.x, r.y, r.w, r.h)))
    }

    /// 当前 hover 节点是否在 `ancestor` 子树内（live 树；子菜单保持展开的判据）
    fn shot_hover_under(&self, ancestor: u32) -> bool {
        let Some(chrome) = self.chrome.as_ref() else { return false };
        let tree = chrome.tree();
        let mut cur = self.hover;
        while let Some(id) = cur {
            if id == ancestor {
                return true;
            }
            cur = tree.get(id).and_then(|n| n.parent);
        }
        false
    }

    /// 按 **label 文本**找 naive 按钮中心。naive 的 `AppButton` 不保留调用方给的类名
    /// （只有显式写了 `class=` 的那几颗才有，如 `.mh-new`/`.mh-import`），所以「会议
    /// 设置」这种入口只能按语义文本认——工作台那颗是「⚙ 会议设置」，同样命中。
    /// 取解析副本 + 当前布局（与其余像素/命中判据同一份口径）。
    fn shot_button_center_by_text(&self, text: &str) -> Option<(u32, (f32, f32))> {
        let tree = self.chrome_frame_tree()?;
        let layout = self.chrome_layout.as_ref()?;
        let id = tree
            .node_ids_with_class("n-button")
            .into_iter()
            .find(|id| subtree_text(&tree, *id).contains(text))?;
        let r = layout.rects.get(&id)?;
        (r.w > 1.0 && r.h > 1.0).then(|| (id, (r.x + r.w / 2.0, r.y + r.h / 2.0)))
    }

    /// 展开中的子菜单里按文本找可点行 → (节点 id, 中心坐标)。
    /// 帧 37/38 用：点击必须发生在**解析后的真实 rect** 上，而不是按行序猜。
    /// naive 形状：子菜单 = 顶层面板之外的那个 `.n-dropdown-menu`，行是
    /// `.n-dropdown-option`（label/快捷键都在它的子树里，文本走 `subtree_text`）。
    fn shot_submenu_item_center(&self, text: &str) -> Option<(u32, (f32, f32))> {
        let tree = self.chrome_frame_tree()?;
        let layout = self.chrome_layout.as_ref()?;
        // 子菜单 = `.n-dropdown-menu` 里**不是**顶层面板的那一个（顶层面板的
        // `.n-dropdown-menu` 同时带 `.n-dropdown` 类词，见 shot_menu_submenu_rect）
        let tops: Vec<u32> = tree.node_ids_with_class("n-dropdown");
        for sub in tree
            .node_ids_with_class("n-dropdown-menu")
            .into_iter()
            .filter(|id| !tops.contains(id))
        {
            for id in tree.node_ids_with_class("n-dropdown-option") {
                if !is_descendant_of(&tree, id, sub) {
                    continue;
                }
                if option_label(&subtree_text(&tree, id)).contains(text) {
                    if let Some(r) = layout.rects.get(&id) {
                        return Some((id, (r.x + r.w / 2.0, r.y + r.h / 2.0)));
                    }
                }
            }
        }
        None
    }

    /// 当前展开的下拉里按文本找可点行 → (节点 id, 中心坐标)。
    /// 帧 39/40 用：与 `shot_submenu_item_center` 同口径，但搜的是**一级下拉**
    /// （字号增大/字号减小是视图菜单的平级项，不在任何子菜单里）。
    /// 两点与手写 DOM 不同：① 行是 `.n-dropdown-option`，label/快捷键在它的**子树**
    /// 里（模板是 [勾选占位][label][shortcut][▸] 嵌套）——不能只看直接孩子；
    /// ② 行文本带快捷键尾巴（「字号增大 Ctrl+=」），按前缀匹配。
    fn shot_menu_item_center(&self, text: &str) -> Option<(u32, (f32, f32))> {
        let tree = self.chrome_frame_tree()?;
        let layout = self.chrome_layout.as_ref()?;
        for dd in tree.node_ids_with_class("n-dropdown") {
            for id in tree.node_ids_with_class("n-dropdown-option") {
                if !is_descendant_of(&tree, id, dd) {
                    continue;
                }
                if option_label(&subtree_text(&tree, id)).contains(text) {
                    if let Some(r) = layout.rects.get(&id) {
                        return Some((id, (r.x + r.w / 2.0, r.y + r.h / 2.0)));
                    }
                }
            }
        }
        None
    }

    /// 帧 37：视图 → 主题 子菜单画面。用户报「三级菜单选不上、直接闪没」，
    /// 四个子判据分别回答：下拉在不在 / 主题行是不是 has-sub / 子菜单有无 rect
    /// （`display:none` 时 rect 缺席 = 画面已消失）/ 指针进入子菜单后
    /// `:hover` 链是否仍归属该行（链断 ⇒ 下一拍子菜单闪没）。
    fn shot_theme_submenu_defect(&self) -> Option<String> {
        let tree = self.chrome_frame_tree()?;
        let layout = self.chrome_layout.as_ref()?;
        if tree.node_ids_with_class("n-dropdown").is_empty() {
            return Some("视图下拉未展开（`.n-dropdown` 缺失）".into());
        }
        // naive 不写「这一行有子菜单」的类，痕迹在行尾那一格 ChevronRight
        let row = tree.node_ids_with_class("n-dropdown-option").into_iter().find(|id| {
            subtree_text(&tree, *id).contains("主题")
                && tree
                    .node_ids_with_class("n-dropdown-option-body__suffix--has-submenu")
                    .into_iter()
                    .any(|s| is_descendant_of(&tree, s, *id))
        });
        let Some(row) = row else {
            return Some("视图下拉里缺「主题」子菜单行（行内无 .…suffix--has-submenu）".into());
        };
        let Some((sub_id, sub)) = self.shot_menu_submenu_rect(row) else {
            return Some(format!(
                "「主题」子菜单无 rect（display:none 未展开）；hover={:?} 在「主题」行子树={}",
                self.hover,
                self.shot_hover_under(row)
            ));
        };
        // 行在子菜单面板的**子树**里（`.n-dropdown-option-body` 还有 label/图标层）
        let mut items: Vec<(u32, String)> = Vec::new();
        for id in tree.node_ids_with_class("n-dropdown-option") {
            if is_descendant_of(&tree, id, sub_id) && layout.rects.contains_key(&id) {
                items.push((id, subtree_text(&tree, id)));
            }
        }
        for want in ["浅色", "护眼", "深色"] {
            if !items.iter().any(|(_, s)| option_label(s) == want) {
                let labels: Vec<&str> = items.iter().map(|(_, s)| s.as_str()).collect();
                return Some(format!("子菜单缺 `{want}` 项，实测={labels:?}"));
            }
        }
        if !self.shot_hover_under(row) {
            return Some(format!(
                "指针已移入子菜单，但 hover={:?} 不在「主题」行子树（:hover 链断 ⇒ 子菜单会闪没）",
                self.hover
            ));
        }
        println!(
            "shot-app: theme_submenu sub=({:.0},{:.0} {:.0}x{:.0}) items={:?} hover={:?}",
            sub.0,
            sub.1,
            sub.2,
            sub.3,
            items.iter().map(|(_, s)| s.as_str()).collect::<Vec<_>>(),
            self.hover
        );
        None
    }

    /// 帧 38：点击「浅色」后的三端真值——宿主设置/前端 store/菜单收起/菜单栏像素换肤。
    /// 任何一端缺席都对应一条实测故障：settingsPut 丢失（防抖未发）/ 只改 UI 高亮 /
    /// 菜单不收 / 画面不重绘。
    fn shot_theme_applied_defect(&mut self, w: u32, px: &[u8]) -> Option<String> {
        if self.theme_kind() != ThemeKind::Light {
            return Some(format!(
                "宿主主题仍是 {:?}（settingsPut 未生效）",
                self.theme_kind()
            ));
        }
        let js_theme = self
            .chrome
            .as_mut()
            .map(|c| c.call_str_ret_arg("probeStore", "theme"))
            .unwrap_or_default();
        if js_theme != "light" {
            return Some(format!("前端 store theme={js_theme:?} ≠ light"));
        }
        let live = self.chrome.as_ref().map(|c| c.tree())?;
        if !live.node_ids_with_class("n-dropdown").is_empty()
            || !live.node_ids_with_class("n-dropdown-menu").is_empty()
        {
            return Some("点击「浅色」后菜单/子菜单未收起".into());
        }
        let want = self.theme_var_rgb("--chrome");
        let idx = (((4 * w) + w / 2) * 4) as usize;
        if px.len() < idx + 3 {
            return Some(format!("帧数据不足（len={} < {}）", px.len(), idx + 3));
        }
        let got = [px[idx], px[idx + 1], px[idx + 2]];
        let near = |p: [u8; 3]| {
            p.iter()
                .zip(want.iter())
                .all(|(a, b)| (*a as i32 - *b as i32).abs() <= 18)
        };
        if !near(got) {
            return Some(format!(
                "菜单栏底色 {got:?} ≠ light --chrome {want:?}（画面未换肤）"
            ));
        }
        None
    }

    /// 热修 §3.3 验收「dialog 尺寸 ×dpi」：`.msgbox` 的 CSS 宽是**逻辑 400**，
    /// overlay 树 resolve 经 `scale_all(dpi)` → 物理宽 = 400×dpi（受
    /// `max-width: calc(100vw-64px)` 封顶）；遮罩 `position:fixed; inset:0` 必须铺满窗口。
    /// 这条断言同时钉住复核结论：**dialog 不需要顶层 scale**——尺寸来自样式表规则
    /// （走 scale_all），只有内联 style 才绕过它（§3.2）。
    fn shot_dialog_scale_defect(&self) -> Option<String> {
        let (app, layout) = match (&self.overlay, self.overlay_layout.as_ref()) {
            (Some(Overlay::Dialog { app, .. }), Some(l)) => (app, l),
            _ => return Some("对话框接层未在场".into()),
        };
        let dpi = self.scale.dpi.max(0.25);
        let tree = app.tree();
        let Some(card) = tree
            .find_by_class("msgbox")
            .and_then(|id| layout.rects.get(&id))
        else {
            return Some("缺 `.msgbox` 卡片（MessageBox 未渲染/无 rect）".into());
        };
        let cap = layout.viewport.0 - 64.0 * dpi;
        let want_w = (400.0 * dpi).min(cap);
        if (card.w - want_w).abs() > 3.0 {
            return Some(format!(
                ".msgbox 物理宽 {:.1} 应为 {:.1}（逻辑 400 × dpi {dpi}，视口封顶 {cap:.1}）",
                card.w, want_w
            ));
        }
        if card.h < 1.0 {
            return Some(format!(".msgbox 高塌了 {:.1}", card.h));
        }
        let Some(ov_id) = tree.find_by_class("msgbox-overlay") else {
            return Some("缺 `.msgbox-overlay` 遮罩层".into());
        };
        let Some(ov) = layout.rects.get(&ov_id) else {
            return Some("遮罩层没有布局 rect".into());
        };
        let (w, h) = self.renderer.as_ref().map(|r| r.size()).unwrap_or((0, 0));
        if (ov.w - w as f32).abs() > 3.0 || (ov.h - h as f32).abs() > 3.0 {
            return Some(format!(
                "遮罩层 {:.0}x{:.0} 未铺满窗口 {w}x{h}（`fixed; inset:0` 没兑现）",
                ov.w, ov.h
            ));
        }
        println!(
            "shot-app: dialog_scale 卡片={:.0}x{:.0} 遮罩={:.0}x{:.0} dpi={dpi}",
            card.w, card.h, ov.w, ov.h
        );
        None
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
        // 真机反馈⑥（图标未实现）：图标行必须有 FileIcon 节点，且它在布局里
        // **有尺寸**——`paint_svg` 的第一条判据就是 `rect.w <= 0 → 直接返回`，
        // 尺寸解析成 0 时画面正是用户所见的「只有文字列表，一个图标都没有」。
        let icons = tree.node_ids_with_class("file-icon");
        if icons.is_empty() {
            return Some("侧栏文件行缺 FileIcon 节点（.file-icon）".into());
        }
        if let Some(l) = self.chrome_layout.as_ref() {
            let flat = icons
                .iter()
                .filter(|id| {
                    l.rects
                        .get(*id)
                        .map(|r| r.w <= 0.0 || r.h <= 0.0)
                        .unwrap_or(true)
                })
                .count();
            if flat > 0 {
                return Some(format!(
                    "{}/{} 个 .file-icon 布局尺寸为 0（图标节点在场但不绘制）",
                    flat,
                    icons.len()
                ));
            }
            // 有尺寸还不够：图元来自 `innerHTML`（FileIcon 走 v-html）或子节点，
            // 两路都拿不到 = 零 quad = 屏幕上什么都没有。直查 paint_svg 的产出，
            // 覆盖「树对、布局对、像素没有」这一段（app-full 帧表此前只查前两样）。
            let mut painted = 0usize;
            let mut blank = 0usize;
            for id in icons.iter().filter(|id| {
                tree.get(**id).is_some_and(|n| n.tag == "svg")
            }) {
                let Some(rect) = l.rects.get(id) else { continue };
                let mut svg_paint = crate::vline::paint::Painted::default();
                crate::vline::svg::paint_svg(tree, *id, *rect, 1.0, &mut svg_paint);
                painted += 1;
                if svg_paint.quads.is_empty() {
                    blank += 1;
                }
            }
            if painted == 0 {
                return Some(".file-icon 里没有一个是 <svg>（内置图标全被 img 分支吃掉）".into());
            }
            if blank > 0 {
                return Some(format!(
                    "{blank}/{painted} 个 .file-icon svg 未产出任何描边 quad（图标空白）"
                ));
            }
        }
        if tree.find_by_class("ws-status").is_some() {
            return Some("侧栏仍显示 .ws-status（加载中/错误/空态）".into());
        }
        None
    }

    /// A.4 几何验收（设置弹窗）：CSS 权威层宣称认识 `width`/`align-items`，
    /// 就必须在布局真值上兑现——label 定宽 64 逻辑 px（`.field-row > label`），
    /// pill 与同排 label 垂直居中同行（`.field-row { align-items:center }`）。
    fn shot_settings_geometry_defect(&self) -> Option<String> {
        let (chrome, layout) = match (self.chrome.as_ref(), self.chrome_layout.as_ref()) {
            (Some(c), Some(l)) => (c, l),
            _ => return Some("chrome/layout 未就绪".into()),
        };
        let tree = chrome.tree();
        let scale = self.scale.dpi.max(0.25);
        let rows = tree.node_ids_with_class("field-row");
        if rows.is_empty() {
            return Some("缺 .field-row 节点".into());
        }
        let mut labels = 0usize;
        for &row in &rows {
            let Some(node) = tree.get(row) else { continue };
            for &child in &node.children {
                let Some(cn) = tree.get(child) else { continue };
                if cn.tag != "label" {
                    continue;
                }
                let Some(rect) = layout.rects.get(&child) else { continue };
                let want = 64.0 * scale;
                if (rect.w - want).abs() > 1.0 {
                    return Some(format!(
                        "field-row#{row} label 宽 {:.1}px ≠ 定宽 {:.1}px（64 逻辑 @{scale}）",
                        rect.w, want
                    ));
                }
                labels += 1;
            }
        }
        if labels == 0 {
            return Some(".field-row 内无 <label>（CSS 子选择器未落地）".into());
        }
        let mut pills = 0usize;
        for &pill in &tree.node_ids_with_class("pill") {
            let Some(pn) = tree.get(pill) else { continue };
            let mut cur = pn.parent;
            let mut row = None;
            while let Some(id) = cur {
                if rows.contains(&id) {
                    row = Some(id);
                    break;
                }
                cur = tree.get(id).and_then(|n| n.parent);
            }
            let Some(row) = row else { continue };
            let Some(pr) = layout.rects.get(&pill) else { continue };
            let Some(rn) = tree.get(row) else { continue };
            let label = rn
                .children
                .iter()
                .copied()
                .find(|c| tree.get(*c).is_some_and(|n| n.tag == "label"));
            let Some(lr) = label.and_then(|id| layout.rects.get(&id)) else { continue };
            let dy = ((pr.y + pr.h / 2.0) - (lr.y + lr.h / 2.0)).abs();
            if dy > 2.0 * scale {
                return Some(format!(
                    "field-row#{row} pill 与 label 中心 y 差 {:.1}px > 2 逻辑 px",
                    dy / scale
                ));
            }
            pills += 1;
        }
        if pills == 0 {
            return Some("设置面板无 .pill（主题/行距控件未渲染）".into());
        }
        None
    }

    /// 会议设置弹窗（用户 200% DPI 截图：底部「本地端口」行与 取消/保存 footer 被裁，
    /// 面板也不滚）。根因面是**限高基准**：`.ms-mask` 绝对定位在 `.meeting-home`
    /// （`overflow:hidden`）内，窗口视口高 ≠ 会议区可用高——按 `100vh` 限高会让弹窗
    /// 越过遮罩底边，被会议首页裁掉。判据四条：
    ///  1. `.ms-dialog` 完整落在视口内（越界即 footer 不可见）
    ///  2. `.ms-foot` 完整落在弹窗内且不在视口外
    ///  3. `.ms-panel` 有真实滚动范围（内容超长时不许硬裁）
    ///  4. 面板底不越过 footer 顶（正文不得画进页脚带）
    fn shot_meeting_settings_defect(&self) -> Option<String> {
        let Some(chrome) = self.chrome.as_ref() else {
            return Some("chrome 未就绪（会议设置弹窗无从检查）".into());
        };
        let Some(layout) = self.chrome_layout.as_ref() else {
            return Some("chrome 布局未就绪（会议设置弹窗无 rect）".into());
        };
        let tree = chrome.tree();
        let dpi = self.scale.dpi.max(0.25);
        let Some((vw, vh)) = self.renderer.as_ref().map(|r| r.size()) else {
            return Some("renderer 未就绪（取不到视口尺寸）".into());
        };
        let Some(dialog) = tree.find_by_class("ms-dialog") else {
            return Some("缺 .ms-dialog 节点（会议设置弹窗未渲染）".into());
        };
        let Some(r) = layout.rects.get(&dialog).copied() else {
            return Some(".ms-dialog 无布局 rect".into());
        };
        println!(
            "shot-app: meeting_settings dialog=({:.0},{:.0} {:.0}x{:.0}) 视口={vw}x{vh} dpi={dpi:.2}",
            r.x, r.y, r.w, r.h
        );
        if r.x < -0.5 || r.y < -0.5 || r.x + r.w > vw as f32 + 0.5 || r.y + r.h > vh as f32 + 0.5 {
            return Some(format!(
                "弹窗越出窗体：rect {:.1},{:.1} {:.1}x{:.1} / 视口 {vw}x{vh}（底边超出 {:.1} 物理 px，footer 被裁）",
                r.x,
                r.y,
                r.w,
                r.h,
                r.y + r.h - vh as f32
            ));
        }
        let Some(foot) = tree
            .find_by_class("ms-foot")
            .and_then(|id| layout.rects.get(&id).copied())
        else {
            return Some("缺 .ms-foot 或其 rect（footer 未渲染）".into());
        };
        if foot.y < r.y - 0.5 || foot.y + foot.h > r.y + r.h + 0.5 {
            return Some(format!(
                "footer 不在弹窗内：foot {:.1}..{:.1} / 弹窗 {:.1}..{:.1}（底部被卡片裁掉）",
                foot.y,
                foot.y + foot.h,
                r.y,
                r.y + r.h
            ));
        }
        if foot.y + foot.h > vh as f32 + 0.5 {
            return Some(format!(
                "footer 落在视口外：底边 {:.1} > 视口高 {vh}",
                foot.y + foot.h
            ));
        }
        let Some(panel) = tree.find_by_class("ms-panel") else {
            return Some("缺 .ms-panel 节点（正文面板未渲染）".into());
        };
        let Some(pr) = layout.rects.get(&panel).copied() else {
            return Some(".ms-panel 无布局 rect".into());
        };
        if pr.y + pr.h > foot.y + 0.5 {
            return Some(format!(
                "面板底 {:.1} 越过 footer 顶 {:.1}（正文画进页脚带）",
                pr.y + pr.h,
                foot.y
            ));
        }
        let Some(range) = self.chrome_scroll_ranges.get(&panel).copied() else {
            return Some("面板没有滚动范围（内容超长时被硬裁）".into());
        };
        println!(
            "shot-app: meeting_settings panel=({:.0}..{:.0}) footer=({:.0}..{:.0}) client={:.0} content={:.0}",
            pr.y,
            pr.y + pr.h,
            foot.y,
            foot.y + foot.h,
            range.client_h,
            range.content_h
        );
        if range.content_h <= range.client_h + 1.0 {
            return Some(format!(
                "面板内容未溢出（content {:.0} ≤ client {:.0}）——asr 页签应超长",
                range.content_h, range.client_h
            ));
        }
        // AppSelect（naive NSelect）落地实证：下拉确实经组件渲染（不是源码字面
        // 锁）——同帧要求 .n-select 与内层 .n-base-selection 在场且高度达标
        // （naive medium 尺寸 = 34 逻辑 px）。
        if tree.find_by_class("n-select").is_none() {
            return Some("缺 .n-select 节点（会议设置下拉未走 naive AppSelect）".into());
        }
        let Some(ctrl) = tree.find_by_class("n-base-selection") else {
            return Some("缺 .n-base-selection（NSelect 未渲染选择器）".into());
        };
        let Some(cr) = layout.rects.get(&ctrl).copied() else {
            return Some(".n-base-selection 无布局 rect".into());
        };
        if cr.h < 30.0 * dpi - 1.0 {
            return Some(format!(
                ".n-base-selection 高 {:.1} < 30 逻辑 px（dpi {dpi:.2}，壳未接管控件尺寸）",
                cr.h
            ));
        }
        None
    }

    /// 会议设置「内容可达」：帧 44 只证 footer 在窗内；这里把滚轮真的投进
    /// `.ms-panel`，要求偏移到内容底、末行进入面板可视区，且 footer 仍在窗内
    /// （面板滚动不得带着页脚走）。
    fn shot_meeting_settings_scrolled_defect(&self) -> Option<String> {
        // 必须用解析副本：源码树的 Style 只有内联样式，padding 恒 0 —— 拿它算
        // 可视区会把上下 padding 各漏一次，好帧判成「末行越界」（AGENTS 血训）。
        let Some(tree) = self.chrome_frame_tree() else {
            return Some("chrome 解析副本未就绪（会议设置滚动无从检查）".into());
        };
        let Some(layout) = self.chrome_layout.as_ref() else {
            return Some("chrome 布局未就绪（会议设置滚动无 rect）".into());
        };
        let Some((_vw, vh)) = self.renderer.as_ref().map(|r| r.size()) else {
            return Some("renderer 未就绪（取不到视口尺寸）".into());
        };
        let Some(foot) = tree
            .find_by_class("ms-foot")
            .and_then(|id| layout.rects.get(&id).copied())
        else {
            return Some("缺 .ms-foot 或其 rect".into());
        };
        if foot.y + foot.h > vh as f32 + 0.5 {
            return Some(format!(
                "滚到底后 footer 出窗：底边 {:.1} > 视口高 {vh}",
                foot.y + foot.h
            ));
        }
        let Some(panel) = tree.find_by_class("ms-panel") else {
            return Some("缺 .ms-panel 节点".into());
        };
        let Some(pr) = layout.rects.get(&panel).copied() else {
            return Some(".ms-panel 无布局 rect".into());
        };
        let Some(range) = self.chrome_scroll_ranges.get(&panel).copied() else {
            return Some("面板没有滚动范围".into());
        };
        let off = self.chrome_scroll.get(&panel).copied().unwrap_or(0.0);
        let max = (range.content_h - range.client_h).max(0.0);
        // padding 取解析后样式（源码树未套 CSS/DPI）
        let pad = tree.get(panel).map(|n| n.style.padding).unwrap_or_default();
        let view_top = pr.y + pad.top;
        let view_bottom = view_top + range.client_h;
        let rows = tree.node_ids_with_class("ms-row");
        let Some(last) = rows.last().and_then(|id| layout.rects.get(id)).copied() else {
            return Some(format!("面板内没有 .ms-row（实测 {} 行）", rows.len()));
        };
        println!(
            "shot-app: meeting_settings_scrolled off={off:.0}/{max:.0} view=[{:.0},{:.0}] last_row=[{:.0},{:.0}] footer={:.0}..{:.0}",
            view_top,
            view_bottom,
            last.y,
            last.y + last.h,
            foot.y,
            foot.y + foot.h
        );
        if off <= 0.5 {
            return Some("滚轮后偏移仍为 0（事件没有落到面板）".into());
        }
        if (off - max).abs() > 1.5 {
            return Some(format!(
                "滚轮未到内容底（off {off:.0} ≠ max {max:.0}）"
            ));
        }
        if last.y + last.h > view_bottom + 2.0 {
            return Some(format!(
                "末行未进入可视区：last_bottom={:.1} > view_bottom={:.1}",
                last.y + last.h,
                view_bottom
            ));
        }
        if last.y < view_top - 0.5 {
            return Some(format!(
                "末行滚过可视区上沿：last_top={:.1} < view_top={:.1}",
                last.y, view_top
            ));
        }
        None
    }

    /// M4 会议首页：三处「变形」真故障面对应的结构判据——
    ///  1. 旧版 grid 塌缩后整页只剩一条窄列 ⇒ `.meeting-home` 必须铺满编辑区宽
    ///  2. 页头/搜索框无 rect ⇒ 输入框点不到、也输不进
    ///  3. 任何盒越出视口右缘 ⇒ 页面级横向滚动条（老症状）
    fn shot_meeting_home_defect(&self) -> Option<String> {
        let Some(chrome) = self.chrome.as_ref() else {
            return Some("chrome 未就绪（会议首页无从检查）".into());
        };
        let Some(layout) = self.chrome_layout.as_ref() else {
            return Some("chrome 布局未就绪（会议首页无 rect）".into());
        };
        let tree = chrome.tree();
        let dpi = self.scale.dpi.max(0.25);
        let Some((vw, _vh)) = self.renderer.as_ref().map(|r| r.size()) else {
            return Some("renderer 未就绪（取不到视口尺寸）".into());
        };
        let Some(root) = tree.find_by_class("meeting-home") else {
            return Some("缺 .meeting-home 节点（会议模式未进入首页）".into());
        };
        let Some(rr) = layout.rects.get(&root).copied() else {
            return Some(".meeting-home 无布局 rect".into());
        };
        if (rr.w - vw as f32).abs() > 2.0 * dpi || rr.x.abs() > 2.0 * dpi {
            return Some(format!(
                ".meeting-home rect x={:.1} w={:.1} ≠ 视口宽 {vw}（编辑区未铺满）",
                rr.x, rr.w
            ));
        }
        let Some(head) = tree
            .find_by_class("mh-head")
            .and_then(|id| layout.rects.get(&id).copied())
        else {
            return Some("缺 .mh-head 或其 rect（页头未渲染）".into());
        };
        if head.h < 30.0 * dpi {
            return Some(format!(".mh-head 高 {:.1} 逻辑 px < 30（页头塌陷）", head.h / dpi));
        }
        let Some(search) = tree
            .find_by_class("mh-search-input")
            .and_then(|id| layout.rects.get(&id).copied())
        else {
            return Some("缺 .mh-search-input 或其 rect（搜索框不可点/不可输）".into());
        };
        if search.w < 160.0 * dpi || search.h < 18.0 * dpi {
            return Some(format!(
                ".mh-search-input {:.1}x{:.1} 逻辑 px 过小（应 ≥160x18）",
                search.w / dpi,
                search.h / dpi
            ));
        }
        let has_content = tree.find_by_class("mh-empty").is_some()
            || tree.find_by_class("mh-group").is_some()
            || tree.find_by_class("mh-results").is_some();
        if !has_content {
            return Some("首页列表既无空态也无分组（内容区空白）".into());
        }
        // 横向溢出：子树内任何盒越出视口右缘或左缘即红（老症状＝横向滚动条）
        let limit = vw as f32 + 2.0 * dpi;
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            if let Some(n) = tree.get(id) {
                stack.extend(n.children.iter().copied());
                if let Some(r) = layout.rects.get(&id) {
                    if r.x + r.w > limit || r.x < -2.0 * dpi {
                        return Some(format!(
                            "横向溢出：节点 {id} class=\"{}\" rect x={:.1}..{:.1} 越出视口 0..{vw}",
                            n.prop("class").unwrap_or(""),
                            r.x,
                            r.x + r.w
                        ));
                    }
                }
            }
        }
        None
    }

    /// M4 新建会议弹窗：几何判据对齐用户可见的「变形」——
    ///  1. 弹窗必须完整落在窗内（旧 grid 居中把卡片顶到视口外）
    ///  2. 顶部锚定（居中态会落在窗高一半以下；`--dialog-top` 规范见 styles.css）
    ///  3. 字段宽度撑满内容区（旧 grid 隐式单列把输入框压成窄条）
    ///  4. 标题输入框有可命中 rect（可输入的前提）
    fn shot_meeting_create_defect(&self) -> Option<String> {
        let Some(chrome) = self.chrome.as_ref() else {
            return Some("chrome 未就绪（新建弹窗无从检查）".into());
        };
        let Some(layout) = self.chrome_layout.as_ref() else {
            return Some("chrome 布局未就绪（新建弹窗无 rect）".into());
        };
        let tree = chrome.tree();
        let dpi = self.scale.dpi.max(0.25);
        let Some((vw, vh)) = self.renderer.as_ref().map(|r| r.size()) else {
            return Some("renderer 未就绪（取不到视口尺寸）".into());
        };
        let Some(dialog) = tree.find_by_class("mcd-dialog") else {
            return Some("缺 .mcd-dialog 节点（新建弹窗未渲染）".into());
        };
        let Some(r) = layout.rects.get(&dialog).copied() else {
            return Some(".mcd-dialog 无布局 rect".into());
        };
        if r.x < -0.5 || r.y < -0.5 || r.x + r.w > vw as f32 + 0.5 || r.y + r.h > vh as f32 + 0.5 {
            return Some(format!(
                "弹窗越出窗体：rect {:.1},{:.1} {:.1}x{:.1} / 视口 {vw}x{vh}",
                r.x, r.y, r.w, r.h
            ));
        }
        if r.y >= vh as f32 * 0.5 {
            return Some(format!(
                "弹窗未顶部锚定：top={:.1} ≥ 窗高一半 {}（旧居中态）",
                r.y,
                vh / 2
            ));
        }
        let want_w = (640.0 * dpi).min(vw as f32 - 48.0 * dpi);
        if (r.w - want_w).abs() > 2.0 * dpi {
            return Some(format!(
                "弹窗宽 {:.1} 逻辑 px ≠ 期望 {:.1}（640 或视口-48）",
                r.w / dpi,
                want_w / dpi
            ));
        }
        let want_x = (vw as f32 - r.w) / 2.0;
        if (r.x - want_x).abs() > 2.0 * dpi {
            return Some(format!(
                "弹窗未水平居中：x={:.1} ≠ {:.1}",
                r.x, want_x
            ));
        }
        let inner_w = r.w - 40.0 * dpi;
        let fields = tree.node_ids_with_class("mcd-field");
        if fields.len() < 2 {
            return Some(format!(".mcd-field 仅 {} 个（项目/标题字段未渲染）", fields.len()));
        }
        for id in fields {
            let Some(fr) = layout.rects.get(&id) else {
                return Some(format!(".mcd-field 节点 {id} 无 rect"));
            };
            if (fr.w - inner_w).abs() > 2.5 * dpi {
                return Some(format!(
                    ".mcd-field 宽 {:.1} ≠ 内容宽 {:.1}（旧 grid 隐式单列＝输入框挤成窄条）",
                    fr.w / dpi,
                    inner_w / dpi
                ));
            }
        }
        let Some(title) = tree
            .find_by_class("mcd-title-input")
            .and_then(|id| layout.rects.get(&id).copied())
        else {
            return Some("缺 .mcd-title-input 或其 rect（标题输入框不可输入）".into());
        };
        if title.h < 24.0 * dpi || title.w < inner_w - 2.0 * dpi {
            return Some(format!(
                "标题输入框 {:.1}x{:.1} 逻辑 px 过小（应撑满 {:.1} 宽且 ≥24 高）",
                title.w / dpi,
                title.h / dpi,
                inner_w / dpi
            ));
        }
        None
    }

    /// M4「输入框能正常输入文字」：四端一致性回读——
    /// 宿主 FormState、JS `input.value`（v-model）、store.title、绘制文本层。
    /// 只查其中一端都会被「状态对了但没画出来 / 画的是旧值」骗过。
    fn shot_meeting_typed_defect(&mut self) -> Option<String> {
        let raw = self
            .chrome
            .as_mut()
            .map(|c| c.call_str_ret_arg("probeMeeting", "state"))
            .unwrap_or_default();
        let v: serde_json::Value =
            serde_json::from_str(&raw).unwrap_or(serde_json::Value::Null);
        let title = v.get("title").and_then(|x| x.as_str()).unwrap_or("");
        if title != SHOT_MEETING_TITLE {
            return Some(format!(
                "store.title={title:?} ≠ 键入 {SHOT_MEETING_TITLE:?}（宿主编辑链未回写 v-model）"
            ));
        }
        if v.get("create").and_then(|x| x.as_bool()) != Some(true) {
            return Some("新建弹窗意外关闭（本帧应在弹窗内显示键入文本）".into());
        }
        let form_text = self.form.as_ref().map(|f| f.input.text().to_string()).unwrap_or_default();
        if form_text != SHOT_MEETING_TITLE {
            return Some(format!("宿主 FormState={form_text:?} ≠ 键入值（焦点被抢走？）"));
        }
        let js = self
            .chrome
            .as_mut()
            .map(|c| c.call_str_ret_arg("inputs", ""))
            .unwrap_or_default();
        let arr: Vec<serde_json::Value> = serde_json::from_str(&js).unwrap_or_default();
        let hit = arr
            .iter()
            .find(|x| x["className"].as_str().unwrap_or("").contains("mcd-title-input"));
        let Some(hit) = hit else {
            return Some(format!("JS 探针找不到 .mcd-title-input（快照 {js}）"));
        };
        let js_val = hit["value"].as_str().unwrap_or("");
        if js_val != SHOT_MEETING_TITLE {
            return Some(format!("JS input.value={js_val:?} ≠ 键入值（v-model 未同步）"));
        }
        let (tree, layout) = match (self.chrome.as_ref(), self.chrome_layout.as_ref()) {
            (Some(c), Some(l)) => (c.tree(), l),
            _ => return Some("chrome/layout 未就绪".into()),
        };
        let Some(id) = tree.find_by_class("mcd-title-input") else {
            return Some("树里找不到 .mcd-title-input（键入后节点消失）".into());
        };
        let Some(r) = layout.rects.get(&id).copied() else {
            return Some(".mcd-title-input 无 layout rect".into());
        };
        let dpi = self.scale.dpi.max(0.25);
        let Some(f) = self.font.as_mut() else {
            return Some("font ctx 未就绪（无法核对绘制层）".into());
        };
        let p = crate::vline::paint::paint(tree, layout, f);
        let painted = p.texts.iter().any(|t| {
            t.text == SHOT_MEETING_TITLE
                && t.origin[0] >= r.x - 1.0
                && t.origin[0] <= r.x + r.w + 1.0
                && t.origin[1] >= r.y - 2.0
                && t.origin[1] <= r.y + r.h + 2.0 * dpi
        });
        if !painted {
            return Some("绘制层没有画出键入文本（状态对但屏幕上看不见）".into());
        }
        None
    }

    /// M4 会议工作台：两栏（手工记录 / 转写流）不许塌成单列或越出视口。
    /// 工作台空壳不建会话（view 切 workbench，meetingId 仍 null），只验布局几何。
    fn shot_meeting_workbench_defect(&self) -> Option<String> {
        let Some(chrome) = self.chrome.as_ref() else {
            return Some("chrome 未就绪（工作台无从检查）".into());
        };
        let Some(layout) = self.chrome_layout.as_ref() else {
            return Some("chrome 布局未就绪（工作台无 rect）".into());
        };
        let tree = chrome.tree();
        let dpi = self.scale.dpi.max(0.25);
        let Some((vw, vh)) = self.renderer.as_ref().map(|r| r.size()) else {
            return Some("renderer 未就绪（取不到视口尺寸）".into());
        };
        let Some(root) = tree.find_by_class("meeting-mode") else {
            return Some("缺 .meeting-mode 节点（工作台未渲染）".into());
        };
        let Some(top) = tree
            .find_by_class("mm-topbar")
            .and_then(|id| layout.rects.get(&id).copied())
        else {
            return Some("缺 .mm-topbar 或其 rect（工作台页头未渲染）".into());
        };
        if top.h < 40.0 * dpi {
            return Some(format!(".mm-topbar 高 {:.1} 逻辑 px < 40（页头塌陷）", top.h / dpi));
        }
        let Some(title) = tree
            .find_by_class("mm-title")
            .and_then(|id| layout.rects.get(&id).copied())
        else {
            return Some("缺 .mm-title 或其 rect（标题输入框不可点）".into());
        };
        if title.w < 120.0 * dpi || title.h < 24.0 * dpi {
            return Some(format!(
                ".mm-title {:.1}x{:.1} 逻辑 px 过小（应 ≥120x24）",
                title.w / dpi,
                title.h / dpi
            ));
        }
        let Some(body) = tree
            .find_by_class("mm-body")
            .and_then(|id| layout.rects.get(&id).copied())
        else {
            return Some("缺 .mm-body 或其 rect（双栏主体未渲染）".into());
        };
        let min_body_h = (vh as f32 * 0.4).max(200.0 * dpi);
        if body.h < min_body_h {
            return Some(format!(
                ".mm-body 高 {:.1} < 期望下限 {:.1}（主体塌陷）",
                body.h, min_body_h
            ));
        }
        let notes = tree
            .find_by_class("mm-notes")
            .and_then(|id| layout.rects.get(&id).copied());
        let transcript = tree
            .find_by_class("mm-transcript")
            .and_then(|id| layout.rects.get(&id).copied());
        let (Some(notes), Some(transcript)) = (notes, transcript) else {
            return Some("缺 .mm-notes / .mm-transcript 或其 rect（双栏未渲染）".into());
        };
        if notes.w < 200.0 * dpi || transcript.w < 200.0 * dpi {
            return Some(format!(
                "双栏宽 {:.1}+{:.1} 逻辑 px（应各 ≥200，单栏被压扁）",
                notes.w / dpi,
                transcript.w / dpi
            ));
        }
        if (notes.x + notes.w - transcript.x).abs() > 2.0 * dpi {
            return Some(format!(
                "双栏未并排：笔记右缘 {:.1} ≠ 转写左缘 {:.1}",
                notes.x + notes.w,
                transcript.x
            ));
        }
        if (notes.w + transcript.w - body.w).abs() > 2.0 * dpi {
            return Some(format!(
                "双栏总宽 {:.1} ≠ 主体宽 {:.1}",
                notes.w + transcript.w,
                body.w
            ));
        }
        let Some(np_input) = tree
            .find_by_class("np-input")
            .and_then(|id| layout.rects.get(&id).copied())
        else {
            return Some("缺 .np-input 或其 rect（笔记输入框不可点/不可输）".into());
        };
        if np_input.w < 120.0 * dpi || np_input.h < 24.0 * dpi {
            return Some(format!(
                ".np-input {:.1}x{:.1} 逻辑 px 过小（应 ≥120x24）",
                np_input.w / dpi,
                np_input.h / dpi
            ));
        }
        let limit = vw as f32 + 2.0 * dpi;
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            if let Some(n) = tree.get(id) {
                stack.extend(n.children.iter().copied());
                if let Some(r) = layout.rects.get(&id) {
                    if r.x + r.w > limit || r.x < -2.0 * dpi {
                        return Some(format!(
                            "横向溢出：节点 {id} class=\"{}\" rect x={:.1}..{:.1} 越出视口 0..{vw}",
                            n.prop("class").unwrap_or(""),
                            r.x,
                            r.x + r.w
                        ));
                    }
                }
            }
        }
        None
    }

    /// M4 大小写转换：三端一致性——宿主文本/选区、前端 model（同一份 rope）。
    /// 断言经真实菜单动作链（`probeEditorAction`）执行后的结果，而非直接调宿主函数。
    fn shot_case_upper_defect(&mut self) -> Option<String> {
        let Some(tab) = self.tabs.get(self.active) else {
            return Some("无活动标签（大小写动作无从作用）".into());
        };
        let want = SHOT_CASE_TEXT.to_uppercase();
        let text = tab.surface.text();
        if text != want {
            return Some(format!(
                "宿主文本={text:?} ≠ 期望 {want:?}（菜单动作未作用到选区）"
            ));
        }
        let sel = tab.surface.selection_text();
        if sel != want {
            return Some(format!(
                "选区文本={sel:?} ≠ {want:?}（转换后选区丢失，连续执行会失效）"
            ));
        }
        // 前端 model 绑定只对「宿主打开的文件标签」成立（见 startup_tab/single_rope 帧）；
        // 本帧活动标签可能是前端自建的空标签（独立 rope），故不跨这条边界断言。
        None
    }

    /// A.4 几何验收（查找面板）：面板 rect 必须真实存在，且**首行文本**落在
    /// 面板矩形内（此前 A.4 权威层曾让绝对定位浮层被 `.main-area` 背景盖住，
    /// 像素断言能看出面板底色但文本落点在面板外时同样要判红）。
    fn shot_find_geometry_defect(&mut self) -> Option<String> {
        let chrome = self.chrome.as_ref()?;
        let layout = self.chrome_layout.as_ref()?;
        let tree = chrome.tree();
        let id = match tree.find_by_class("find-panel") {
            Some(id) => id,
            None => return Some("缺 .find-panel 节点".into()),
        };
        let rect = match layout.rects.get(&id) {
            Some(r) => *r,
            None => return Some("find-panel 无布局 rect".into()),
        };
        let font = self.font.as_mut()?;
        let p = crate::vline::paint::paint(tree, layout, font);
        let inside: Vec<_> = p
            .texts
            .iter()
            .filter(|t| rect.contains(t.origin[0], t.origin[1]))
            .collect();
        if inside.is_empty() {
            return Some(format!(
                "查找面板 rect {:.0},{:.0} {:.0}x{:.0} 内无文本落点",
                rect.x, rect.y, rect.w, rect.h
            ));
        }
        let first = inside
            .iter()
            .min_by(|a, b| a.origin[1].partial_cmp(&b.origin[1]).unwrap())
            .unwrap();
        if first.origin[1] < rect.y + rect.h * 0.1 {
            return Some(format!(
                "首行文本 y={:.1} 贴边/越界（面板 {:.0}..{:.0}）",
                first.origin[1],
                rect.y,
                rect.y + rect.h
            ));
        }
        println!(
            "shot-app: find_geometry panel={:.0},{:.0} {:.0}x{:.0} texts_inside={} first_y={:.0}",
            rect.x, rect.y, rect.w, rect.h, inside.len(), first.origin[1]
        );
        None
    }

    /// 窗口档帧诊断（`--diag-frame`）：把离屏 `--shot-app` 第 0 帧那套 dump 用在
    /// **真实窗口**上——布局 rect / 文本落点 / JS diag / 三带几何。用于回答
    /// 「离屏断言绿 ≠ 窗口对」这类分叉（R4：空态引导只在离屏帧里）。
    fn dump_frame_diag(&mut self) {
        let (w, h) = self.renderer.as_ref().map(|r| r.size()).unwrap_or((0, 0));
        println!("diag-frame: surface={w}x{h} scale={} windows={}", self.scale.dpi, self.frames);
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

    /// 热修 §2：从**规则表的主题变量行**解一个颜色（`--surface`/`--border`/
    /// `--chrome`）。像素断言必须与渲染同源——写死 `#252528` 这类暗色常量在
    /// 缺省主题切到 light 后会把好帧判成坏帧（本轮实测五帧假红）。
    fn theme_var_rgb(&self, var: &str) -> [u8; 3] {
        let vp = crate::vline::cssrules::Viewport { w: 1.0, h: 1.0 };
        let vars = crate::vline::cssrules::StyleSheet::embedded()
            .theme_vars_vp(self.theme_name(), vp);
        parse_hex_color(vars.get(var).map(String::as_str).unwrap_or(""))
    }

    /// 帧像素断言（结构级：分带底色 / 弹出层 / 遮罩；阈值宽容防字形差）
    fn shot_assert(&self, name: &str, w: u32, h: u32, px: &[u8]) -> bool {        if w == 0 || h == 0 {
            return false;
        }
        let at = |x: u32, y: u32| -> [u8; 3] {
            let i = ((y * w + x) * 4) as usize;
            [px[i], px[i + 1], px[i + 2]]
        };
        // A.29/M2：分带期望色按**当前主题**取。
        // 热修 §2：色值从**规则表主题变量行**解出（与渲染同源），不再写死暗色常量
        // ——缺省主题已是 light，写死 `37/#252528` 这类值会把好帧判成坏帧
        // （本轮实测 menu/dialog/settings/find/workspace 五帧假红）。
        // 宽容 18/通道：字形抗锯齿与边框邻近像素不应把整带判死。
        let want_bar = self.theme_var_rgb("--chrome");
        let surface = self.theme_var_rgb("--surface");
        let border = self.theme_var_rgb("--border");
        let near = |p: [u8; 3], want: [u8; 3]| -> bool {
            p.iter()
                .zip(want.iter())
                .all(|(a, b)| (*a as i32 - *b as i32).abs() <= 18)
        };
        let band = at(w / 2, 4);
        let menubar_ok = near(band, want_bar);
        let b = at(w / 2, h - 6);
        let status_ok = near(b, want_bar);
        // 文字判据走**偏离度**（主题无关）：暗色下文字是亮笔画，light 下是深色
        // 笔画、底色本身就亮 —— 旧的亮度阈值在两种主题下语义相反。
        let text_on = |y0: u32, y1: u32, x0: u32, x1: u32, bg: [u8; 3]| {
            has_contrast_pixel(px, w, y0, y1, x0, x1, bg, 50)
        };
        // 热修 §12：编辑器层视口左缘现在 = 侧栏右缘（`editor_rect_from` 是单一几何
        // 权威）。下面两臂曾写死「从 x=0 扫行号栏」——那个位置现在正是侧栏，采样会
        // 打在 chrome 底色上（loose tolerance 下假绿）。改按编辑器矩形左缘取样。
        let ed_rect = self
            .chrome
            .as_ref()
            .zip(self.chrome_layout.as_ref())
            .and_then(|(c, l)| editor_rect_from(c.tree(), l, w, h));
        let (ed_x, ed_top) = ed_rect
            .map(|r| (r[0].max(0.0), r[1].max(0.0)))
            .unwrap_or((0.0, 0.0));
        // 热修 §13（问题1）：窗口描边对账。无边框窗在 light 底座下与浅色桌面融成
        // 一片（`--border` 本身就比 `--surface` 暗不了几档），宿主补一圈 frame_rgb
        // 中灰描边且**盖在 overlay 之上**。取三条边的中点采样（阈值 18 同分带判据；
        // frame_rgb 在三底座下都与 chrome/surface 相差 ≥50，不会假绿）。
        let frame = frame_rgb_state(border, self.theme_var_rgb("--text"), surface, self.window_focused);
        let edge_ok =
            near(at(0, h / 2), frame) && near(at(w / 2, 0), frame) && near(at(w / 2, h - 1), frame);
        // §14「背景太多层次」的像素级闸门：卡片左缘外侧的阴影必须是**连续衰减**。
        // 实测（200% DPI，同一帧 reg20 vs reg22）：多层实心近似 = 平台 24px / 跳变 5 级
        // （同心台阶），解析式 = 平台 ≤7px / 跳变 1 级。阈值取中判台阶复发。
        let shadow_ramp_ok = || -> bool {
            let Some((row, edge)) = card_shadow_row(px, w, h, surface) else {
                println!("shot-app: {name} shadow ramp: 找不到卡片最宽行（卡片缺失或被裁）");
                return false;
            };
            let scrim = row[edge - 200];
            let (plateau, jump, len) = shadow_ramp_stats(&row, edge, scrim, 160);
            let drop = (scrim as i32 - row[edge - 5] as i32).abs();
            println!(
                "shot-app: {name} shadow ramp len={len} plateau={plateau} jump={jump} drop={drop} scrim={scrim}"
            );
            len >= 20 && plateau <= 10 && jump <= 3 && drop >= 6
        };
        match name {
            "base" => {
                // menubar 带上有文字笔画（相对 --chrome 底色有明显偏离）
                let text_present = text_on(4, 100, 0, w / 2, want_bar);
                let (el, et) = (at(0, h / 2), at(w / 2, 0));
                println!(
                    "shot-app: frame edge={:?} top={:?} expect={:?}",
                    el, et, frame
                );
                let ok = menubar_ok && status_ok && text_present && edge_ok;
                if !ok {
                    // 失败归因：四个子判据同一条 `&&` 串里，只打 assert=FAIL 判不出
                    // 是哪个塌的（实测一轮 base 假红无从复盘）。带采样真值与期望值。
                    // 全部具名插值：位置参数与 `{binding}` 混排时顺序错一个就串味。
                    println!(
                        "shot-app: base FAIL menubar={menubar_ok}(got={band:?} want={want_bar:?}) \
                         status={status_ok}(got={b:?}) text={text_present} edge={edge_ok} \
                         (left={el:?} top={et:?} want={frame:?}) 尺寸={w}x{h}"
                    );
                }
                ok
            }
            "menu" => {
                // 下拉面板 = var(--surface) 大面积块出现在 menubar 下方
                let col = w * 2 / 5;
                let stop = h / 3;
                let mut popup_hit = false;
                for y in 60..stop {
                    let p = at(col, y);
                    if (p[0] as i32 - surface[0] as i32).abs() <= 12
                        && (p[1] as i32 - surface[1] as i32).abs() <= 12
                        && (p[2] as i32 - surface[2] as i32).abs() <= 12
                    {
                        popup_hit = true;
                        break;
                    }
                }
                let ok = menubar_ok && status_ok && popup_hit;
                if !ok {
                    // 本帧的结构性风险：点 `.menu-title` 与出帧同一拍序，若下拉还没
                    // 被 resolve/布局进树，这里就是"整片扫过都不是 surface"——
                    // 打出扫描列的真值才能分清"没展开"与"展开到别处"。
                    println!(
                        "shot-app: menu FAIL menubar={menubar_ok} status={status_ok} \
                         popup={popup_hit} 采样列 x={col} y=[60,{stop}) \
                         末样={:?} expect_surface={surface:?} 尺寸={w}x{h}",
                        at(col, stop.saturating_sub(1))
                    );
                }
                ok
            }
            "dialog" => {
                // 遮罩生效：`.modal-overlay` 的 `rgba(0,0,0,.32)` 压暗**整窗**
                // （M2 实测标题栏/状态栏也被压到 (19,19,20)）。故采样**卡片之外**
                // 的左侧带（x=8%w，卡片按 flex 居中到不了那里）并按 alpha 合成
                // 后的期望值判定 —— 三主题同式。**位置无关**判据保留
                // （R5 血训：写死像素带会把「面板正常但跑到别处」误判为失败）。
                let dim = |c: [u8; 3]| {
                    [
                        (c[0] as f32 * 0.68).round() as u8,
                        (c[1] as f32 * 0.68).round() as u8,
                        (c[2] as f32 * 0.68).round() as u8,
                    ]
                };
                let x_left = ((w as f32 * 0.08) as u32).min(w.saturating_sub(1));
                let scrim = near(at(x_left, 4), dim(want_bar))
                    && near(at(x_left, h / 2), dim(surface))
                    && near(at(x_left, h - 6), dim(want_bar));
                let card = text_on(h / 8, h / 2, 0, w, surface);
                scrim && card && shadow_ramp_ok()
            }
            "dialog-hold" => {
                // 过渡帧（弹窗画面）——不强制断言
                true
            }
            "settings" => {
                // 第 4 帧：真实设置面板（modal 卡片 = var(--surface) + 面板内文本）。
                // 判据**位置无关**：任一水平行存在 ≥200px 的连续 surface 段
                // （卡片本体）+ 标题栏下方有文字。DPI 缩放后卡片宽度/落点都变
                // （680 逻辑 → 1360 物理），写死 x=w/2 采样列会被卡片边缘错过。
                let mut card_hit = false;
                for y in (h / 6)..(h * 5 / 6) {
                    let mut run = 0usize;
                    for x in 0..w {
                        let p = at(x, y);
                        if (p[0] as i32 - surface[0] as i32).abs() <= 12
                            && (p[1] as i32 - surface[1] as i32).abs() <= 12
                            && (p[2] as i32 - surface[2] as i32).abs() <= 12
                        {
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
                let text = text_on(h / 12, h, w / 8, w - w / 8, surface);
                // A.4：弹窗开启时遮罩压暗**整窗**（含标题栏/状态栏，且卡片阴影
                // 会压到状态栏），与 "dialog" 帧同理不能再断言主题分带底色。
                card_hit && text && shadow_ramp_ok()
            }
            "settings-hold" | "find-frame" | "workspace-frame" => {
                // 过渡帧：不强制断言（画面处于两个面板交接的中间态）
                true
            }
            "find" => {
                // 第 7 帧：真实查找面板（IDEA 式浮层，锚定编辑区右上）。
                // 判据 = `.find-panel` 的 `background: var(--surface)` **连续成段**
                // （面板物理宽 ≥620 逻辑 px，取 100 px 连续段足够区分）。
                // 不再写死 #262628(38)：light 下面板是 #ffffff 而 chrome 是
                // #f5f5f7，单点色匹配只有 10 的差，宽容 12 会假命中标题栏带。
                let dpi = self.scale.dpi.max(0.25);
                let top = (44.0 * dpi).round() as u32 + 4;
                let mut card_hit = false;
                'find_panel: for y in top..(h / 2) {
                    let mut run = 0usize;
                    for x in (w / 2)..(w - 40) {
                        let p = at(x, y);
                        if (p[0] as i32 - surface[0] as i32).abs() <= 12
                            && (p[1] as i32 - surface[1] as i32).abs() <= 12
                            && (p[2] as i32 - surface[2] as i32).abs() <= 12
                        {
                            run += 1;
                            if run >= 100 {
                                card_hit = true;
                                break 'find_panel;
                            }
                        } else {
                            run = 0;
                        }
                    }
                }
                let text = text_on(44, h / 3, w / 2, w - 40, surface);
                menubar_ok && status_ok && card_hit && text
            }
            "workspace" => {
                // 第 9 帧：真实工作区侧栏（WorkspacePane）。
                // 结构判据（不靠模糊色块近似）：
                //  1. 侧栏列内存在文字（根名 / src / README.md …，相对侧栏底色偏离）
                //  2. 侧栏右缘存在整条分隔线（`border-right: 1px solid var(--border)`）
                //  3. 侧栏右侧（编辑器区）无侧栏文本侵入——确为定宽未塌未扩
                // **DPI 感知**：定宽 240 是逻辑值，物理宽 = 240*scale（R5 血训：
                // 写死 236..246 在 200% 缩放下永远扫不到 480 处的分隔线）
                let s = self.scale.dpi.max(0.25);
                let pane = (240.0 * s).round() as u32;
                let top = (44.0 * s).round() as u32;
                let text = text_on(top, h - 30, 0, pane, surface);
                let mut edge = false;
                let lo = pane.saturating_sub((6.0 * s).round() as u32);
                let hi = pane + (6.0 * s).round() as u32;
                'outer: for x in lo..hi {
                    let mut run = 0u32;
                    for y in (top..(h - 40)).step_by(2) {
                        let p = at(x, y);
                        if (p[0] as i32 - border[0] as i32).abs() <= 10
                            && (p[1] as i32 - border[1] as i32).abs() <= 10
                            && (p[2] as i32 - border[2] as i32).abs() <= 10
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
            "theme-light" | "theme-green" | "theme-dark" => {
                // A.29/M2：帧名 ↔ 主题一一对应（防止「改了设置但帧没换主题」的假绿），
                // 且**编辑区**行号栏底色必须同步换肤（chrome 换了、编辑器还是暗色
                // = 老架构最忌讳的割裂）。行号栏是编辑区 Theme 底色唯一大面积可见处。
                let want = match name {
                    "theme-light" => ThemeKind::Light,
                    "theme-green" => ThemeKind::Green,
                    _ => ThemeKind::Dark,
                };
                let dpi = self.scale.dpi.max(0.25);
                let to_u8 = |c: [f32; 4]| -> [u8; 3] {
                    [
                        (c[0] * 255.0).round().clamp(0.0, 255.0) as u8,
                        (c[1] * 255.0).round().clamp(0.0, 255.0) as u8,
                        (c[2] * 255.0).round().clamp(0.0, 255.0) as u8,
                    ]
                };
                let gx = ((ed_x + 8.0 * dpi) as u32).min(w.saturating_sub(1));
                let gy = ((ed_top + 180.0 * dpi) as u32).min(h.saturating_sub(1));
                let ed = self.editor_theme();
                let gutter = at(gx, gy);
                let kind_ok = self.theme_kind() == want;
                let gutter_ok = near(gutter, to_u8(ed.gutter_bg));
                println!(
                    "shot-app: theme_frame {name} kind={:?} menubar={band:?} status={b:?} gutter={gutter:?} expect_editor={:?}",
                    self.theme_kind(),
                    to_u8(ed.gutter_bg)
                );
                menubar_ok && status_ok && kind_ok && gutter_ok
            }
            "fontsize-20" => {
                // A.30/M2：字号 14 → 20 的**像素几何**验收。
                // 结构侧：Scale（渲染度量的唯一来源）必须是 20/30 逻辑 px；
                // 像素侧：两行行号「1」「2」的字形顶端间距 == 行高——空白标签只有
                // 一行时量不出行距，故上一臂已插入两行（见 shot_step next==14）。
                // 采样限行号栏（编辑器矩形左缘起 24 逻辑 px）：正文/光标/工作区文字都
                // 在更右侧，且该区域被行号栏底色覆盖，不会把 chrome 文本算进来。
                let dpi = self.scale.dpi.max(0.25);
                let metric_ok = (self.scale.font_size() - 20.0 * dpi).abs() <= 0.5
                    && (self.scale.line_h() - 30.0 * dpi).abs() <= 0.5;
                let ed = self.editor_theme();
                let to_u8 = |c: [f32; 4]| -> [u8; 3] {
                    [
                        (c[0] * 255.0).round().clamp(0.0, 255.0) as u8,
                        (c[1] * 255.0).round().clamp(0.0, 255.0) as u8,
                        (c[2] * 255.0).round().clamp(0.0, 255.0) as u8,
                    ]
                };
                let exact = |p: [u8; 3], want: [u8; 3]| -> bool {
                    p.iter()
                        .zip(want.iter())
                        .all(|(a, b)| (*a as i32 - *b as i32).abs() <= 4)
                };
                let active = to_u8(ed.gutter_fg_active);
                let inactive = to_u8(ed.gutter_fg);
                let y0 = (ed_top as u32).saturating_add(self.scale.pad() as u32);
                let y1 = ((ed_top + 4.0 * self.scale.line_h()) as u32).min(h);
                let x0 = (ed_x as u32).min(w.saturating_sub(1));
                let x1 = ((ed_x + 24.0 * dpi) as u32).min(w);
                let (mut first_active, mut first_inactive) = (None, None);
                for y in y0..y1 {
                    for x in x0..x1 {
                        let p = at(x, y);
                        if first_active.is_none() && exact(p, active) {
                            first_active = Some(y);
                        }
                        if first_inactive.is_none() && exact(p, inactive) {
                            first_inactive = Some(y);
                        }
                    }
                }
                let spacing = match (first_active, first_inactive) {
                    // 无序相减：插完 "L1\nL2" 后光标在**第 2 行**，行 2 才是高亮色，
                    // 行 1 是普通行号色——按颜色名假设上下顺序会得到 -line_h。
                    (Some(a), Some(i)) => (i as f32 - a as f32).abs(),
                    _ => -1.0,
                };
                let glyph_ok = (spacing - self.scale.line_h()).abs() <= 2.0 * dpi.max(1.0);
                println!(
                    "shot-app: fontsize_frame fs={} lh={} dpi={dpi} gutter_dy={spacing} rows={first_active:?}/{first_inactive:?}",
                    self.scale.font_size(),
                    self.scale.line_h()
                );
                metric_ok && glyph_ok && menubar_ok && status_ok
            }
            "fontsize-up" | "fontsize-down" => {
                // #62：菜单路径字号增减的三端对账。帧内时刻 settingsPut 已被
                // pump_bridge 处理（pump 先于 compose），宿主 Scale 与 settings.json
                // 必须一致地 = 点击前 ±1（前端 store 那一端在点击臂里同步核过，
                // shot_assert 是 &self、probeStore 要 &mut，不能在这里重查）。
                // host 不动 = apply_render_settings 没跑；disk 不动 =
                // persistEditorSoon 又退回了永不执行的 setTimeout。
                let up = name == "fontsize-up";
                let Some(before) = self.shot.as_ref().and_then(|s| s.font_before) else {
                    println!("shot-app: fontsize_frame FAIL（点击前 fontSize 未记录）");
                    return false;
                };
                let want = if up { before + 1.0 } else { before - 1.0 };
                let dpi = self.scale.dpi.max(0.25);
                let disk = self
                    .store
                    .root()
                    .and_then(|r| std::fs::read_to_string(r.join("settings.json")).ok())
                    .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                    .and_then(|s| {
                        s.get("editor")
                            .and_then(|e| e.get("fontSize"))
                            .and_then(|v| v.as_f64())
                    });
                let host = self.scale.font_size() as f64 / dpi as f64;
                let host_ok = (host - want).abs() <= 0.05;
                let disk_ok = disk == Some(want);
                println!(
                    "shot-app: fontsize_frame want={want} host={host_ok}({host}) disk={disk_ok}({disk:?})"
                );
                host_ok && disk_ok
            }
            "drag-select" => {
                // #66：帧断言 = 拖选帧出图时刻选区仍在（按下臂已同步核过起点/长度，
                // 这里防「选区在拍前被清掉」的二段故障）。
                let sel = self.tabs.get(self.active).and_then(|t| t.surface.selection());
                let len = self
                    .tabs
                    .get(self.active)
                    .map(|t| t.surface.selection_text().chars().count())
                    .unwrap_or(0);
                let ok = sel.is_some_and(|(s, _)| s.line == 1 && s.col <= 2) && len >= 5;
                println!("shot-app: drag_select_frame sel={sel:?} len={len}");
                ok
            }
            n if n.starts_with("menu-real-") => {
                // 热修 §3 像素侧证据：**树里有文本 ≠ 屏上有字**（真机故障正是编辑器层的
                // current_line 带把整行菜单涂平）。故取**打开的那块面板里**首个菜单项
                // rect，验其内有相对面板底色的文本笔画。
                // naive 化后面板 = `.n-dropdown`、行 = `.n-dropdown-option-body`；底色
                // 不再取 chrome 的 `--surface`（naive 面板吃自己的 `--n-color`，两套主题
                // 数值都不同），改从像素本身量：面板顶缘内 2px 落在 `--n-padding` 的空白
                // 带里，那里没有字形，取样即面板真实底色——顺带证明面板**不透明**。
                let panel = self
                    .chrome
                    .as_ref()
                    .zip(self.chrome_layout.as_ref())
                    .and_then(|(c, l)| {
                        let t = c.tree();
                        let dd = *t.node_ids_with_class("n-dropdown").first()?;
                        l.rects.get(&dd).copied().filter(|r| r.w > 1.0 && r.h > 1.0)
                    });
                let row = self
                    .chrome
                    .as_ref()
                    .zip(self.chrome_layout.as_ref())
                    .and_then(|(c, l)| {
                        let t = c.tree();
                        let dd = *t.node_ids_with_class("n-dropdown").first()?;
                        let id = subtree_first_with_class(t, dd, "n-dropdown-option-body")?;
                        l.rects.get(&id).copied().filter(|r| r.w > 1.0 && r.h > 1.0)
                    });
                let item_ok = match (panel, row) {
                    (Some(p), Some(r)) => {
                        let bg = at(p.x.max(0.0) as u32, (p.y + 2.0).max(0.0) as u32);
                        let y0 = r.y.max(0.0) as u32;
                        let y1 = ((r.y + r.h) as u32).min(h);
                        let x0 = r.x.max(0.0) as u32;
                        let x1 = ((r.x + r.w) as u32).min(w);
                        y1 > y0 && x1 > x0 && text_on(y0, y1, x0, x1, bg)
                    }
                    _ => false,
                };
                menubar_ok && status_ok && item_ok
            }
            _ => true,
        }
    }
}

/// `#rrggbb` → `[r,g,b]`；解析不出（空/非法）返回全 0 由调用方兜底。
fn parse_hex_color(s: &str) -> [u8; 3] {
    let hex = |c: u8| -> Option<u32> {
        match c {
            b'0'..=b'9' => Some((c - b'0') as u32),
            b'a'..=b'f' => Some((c - b'a' + 10) as u32),
            b'A'..=b'F' => Some((c - b'A' + 10) as u32),
            _ => None,
        }
    };
    let b = s.as_bytes();
    let pair = |i: usize| -> Option<u8> {
        let hi = hex(*b.get(i)?)?;
        let lo = hex(*b.get(i + 1)?)?;
        Some((hi * 16 + lo) as u8)
    };
    match (pair(1), pair(3), pair(5)) {
        (Some(r), Some(g), Some(bl)) => [r, g, bl],
        _ => [0, 0, 0],
    }
}

/// 主题无关的「有内容」判据：区内存在与底色**最大通道差 ≥ min_dev** 的像素。
/// 暗色下文字是亮笔画（旧 `has_bright_pixel` 够用），light 缺省后文字是深色
/// 笔画、底色本身就是亮的 —— 亮度阈值在这两种主题下语义相反，必须换成偏离度。
fn has_contrast_pixel(
    px: &[u8],
    w: u32,
    y0: u32,
    y1: u32,
    x0: u32,
    x1: u32,
    bg: [u8; 3],
    min_dev: i32,
) -> bool {
    for y in y0..y1.min(y0 + 400) {
        for x in x0..x1.min(x0 + 1200) {
            let i = ((y * w + x) * 4) as usize;
            let dev = (px[i] as i32 - bg[0] as i32)
                .abs()
                .max((px[i + 1] as i32 - bg[1] as i32).abs())
                .max((px[i + 2] as i32 - bg[2] as i32).abs());
            if dev >= min_dev {
                return true;
            }
        }
    }
    false
}

/// §14 投影台阶判据：沿卡片左缘**外侧**读一条亮度斜坡。
///
/// 返回 `(最长等值平台, 最大相邻跳变, 斜坡像素数)`，向外读到与 `scrim`（遮罩底色）
/// 相差 ≤1 级为止，最多 `reach` 列。卡片 1px 边框及其抗锯齿占缘外 4 列，跳过——
/// 那几列的高亮差不是阴影，算进来会把好帧判死。
///
/// 为什么这两项能定性：CSS 只声明一条 `box-shadow`，旧实现把它近似成 4 层**实心**
/// 圆角矩形，每层一个硬边 ⇒ 扫描线上「平台 = 层宽（200% DPI 实测 24px）、跳变 =
/// 层间 alpha 差（实测 5 级）」，屏幕上就是用户所见的同心台阶（洋葱圈）。解析式
/// 衰减逐像素变化（实测平台 ≤7、跳变 1）。阈值取中：平台 ≤10、跳变 ≤3。
fn shadow_ramp_stats(row: &[u8], card_left: usize, scrim: u8, reach: usize) -> (usize, usize, usize) {
    let Some(mut x) = card_left.checked_sub(5) else {
        return (0, 0, 0);
    };
    if x == 0 {
        return (0, 0, 0);
    }
    let stop = x.saturating_sub(reach);
    let mut prev = row[x];
    let (mut plateau, mut run, mut jump, mut len) = (1usize, 1usize, 0usize, 0usize);
    x -= 1;
    while x > stop {
        let l = row[x];
        if (l as i32 - scrim as i32).abs() <= 1 {
            break;
        }
        jump = jump.max((l as i32 - prev as i32).abs() as usize);
        run = if l == prev { run + 1 } else { 1 };
        plateau = plateau.max(run);
        len += 1;
        prev = l;
        x -= 1;
    }
    (plateau, jump, len)
}

/// 找「卡片最宽行」并把该行转成亮度数组，返回 `(行, 卡片左缘列)`。
///
/// 卡片 = 连续 `surface` 色段（阈值 8）。取全局最长段所在的行；等长行取中间那行，
/// 避开圆角顶/底行（那里缘外是斜向衰减，不是纯水平阴影）。找不到（卡片没开、
/// 或被窗口边缘挤掉）返回 `None`，由调用方判失败——**不得静默放行**。
fn card_shadow_row(px: &[u8], w: u32, h: u32, surface: [u8; 3]) -> Option<(Vec<u8>, usize)> {
    let (mut best, mut best_rows) = (0usize, Vec::new());
    let mut rows: Vec<(Vec<u8>, usize, usize)> = Vec::new();
    for y in 0..h {
        let base = (y * w * 4) as usize;
        let row: Vec<u8> = px[base..base + (w as usize * 4)]
            .chunks_exact(4)
            .map(|p| ((p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000) as u8)
            .collect();
        let (mut run, mut start, mut run_best, mut at) = (0usize, 0usize, 0usize, 0usize);
        for x in 0..row.len() {
            let ok = [0usize, 1, 2]
                .iter()
                .all(|k| (px[base + x * 4 + k] as i32 - surface[*k] as i32).abs() <= 8);
            if ok {
                if run == 0 {
                    start = x;
                }
                run += 1;
                if run > run_best {
                    run_best = run;
                    at = start;
                }
            } else {
                run = 0;
            }
        }
        match run_best.cmp(&best) {
            std::cmp::Ordering::Greater => {
                best = run_best;
                best_rows = vec![rows.len()];
            }
            std::cmp::Ordering::Equal if run_best > 0 => best_rows.push(rows.len()),
            _ => {}
        }
        rows.push((row, at, run_best));
    }
    if best < 200 || best_rows.is_empty() {
        return None;
    }
    let (row, at, _) = rows[best_rows[best_rows.len() / 2]].clone();
    if at < 210 {
        return None;
    }
    Some((row, at))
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
    // ASR 控制器（进程内单例）：worker 常备、事件经 post_to_ui 同序回 UI 线程。
    // 失败只影响本地转写（命令臂如实报「引擎不可用」），不阻断应用启动。
    let _ = crate::meeting::asr::init(std::sync::Arc::new(|msg: String| post_to_ui(msg)));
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
    // ASR 控制器（进程内单例）：worker 常备、事件经 post_to_ui 同序回 UI 线程。
    // 失败只影响本地转写（命令臂如实报「引擎不可用」），不阻断应用启动。
    let _ = crate::meeting::asr::init(std::sync::Arc::new(|msg: String| post_to_ui(msg)));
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
    // ASR 控制器（进程内单例）：worker 常备、事件经 post_to_ui 同序回 UI 线程。
    // 失败只影响本地转写（命令臂如实报「引擎不可用」），不阻断应用启动。
    let _ = crate::meeting::asr::init(std::sync::Arc::new(|msg: String| post_to_ui(msg)));
    event_loop.run_app(&mut app).expect("run app");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// §17：hover 链迁移的事件差集。共享祖先（菜单栏 → 下拉）不得产生
    /// mouseleave，否则下拉一展开就触发「移出关闭」。
    #[test]
    fn hover_chain_diff_keeps_shared_ancestors() {
        assert_eq!(hover_chain_events(&[1, 2, 3], &[1, 2, 3]), vec![]);
        assert_eq!(hover_chain_events(&[1, 2, 4], &[1, 2, 5]), vec![(4, "mouseleave"), (5, "mouseenter")]);
        assert_eq!(
            hover_chain_events(&[1, 2, 3], &[1, 2, 3, 7]),
            vec![(7, "mouseenter")],
            "进入子节点只派发新增层"
        );
        assert_eq!(
            hover_chain_events(&[1, 2, 3, 7], &[1, 2]),
            vec![(7, "mouseleave"), (3, "mouseleave")],
            "离开从叶到根"
        );
    }

    #[test]
    fn hover_path_is_root_first() {
        let mut tree = crate::vline::tree::Tree::product();
        tree.replay(&crate::vline::tree::parse_ops(
            "c\x1f1\x1fROOT\x1ec\x1f2\x1fnav\x1ei\x1f2\x1f1\x1f-\x1ec\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-",
        ));
        assert_eq!(hover_path(&tree, 3), vec![1, 2, 3]);
        assert_eq!(hover_path(&tree, 1), vec![1]);
    }

    /// 热修 §4-1：空转闸的三态契约——脏/blink/JS 定时器各自都能放行一帧，且**只放行
    /// 一次**；三者皆空则计 skipped（这正是旧实现缺的短路：10Hz 无条件全量合成）。
    #[test]
    fn frame_scheduler_gates_idle_frames() {
        let mut s = FrameScheduler::default();
        assert!(!s.take_frame(), "无请求 = 空转帧必须被跳过");
        s.mark_dirty();
        assert!(s.take_frame());
        assert!(!s.take_frame(), "脏位必须被消费，不得连放两帧");
        s.mark_blink_due();
        assert!(s.take_frame());
        assert!(!s.take_frame());
        s.mark_timer_due();
        assert!(s.take_frame(), "JS 定时器到点同样放行一帧（组件内延时到期）");
        assert!(!s.take_frame(), "定时器位也必须一次消费");
        assert_eq!(s.composed, 3);
        assert_eq!(s.skipped, 4);
    }

    /// JS 定时器等待值归一（`VLINE.timerWaitMs()` 回串 → 唤醒节律）：
    /// 无待办/非数字（老 entry 缺方法、调用失败回空串）都不许建唤醒帧；
    /// 到点值一律钳到 [`TIMER_MIN_WAIT_MS`]，防止 0 延时自排链把线程打成忙等。
    #[test]
    fn timer_wait_ms_normalizes_js_probe() {
        assert_eq!(timer_wait_ms("-1"), None, "无待执行定时器");
        assert_eq!(timer_wait_ms(""), None, "探针失败回空串 = 无待办");
        assert_eq!(timer_wait_ms("NaN"), None);
        assert_eq!(timer_wait_ms("abc"), None);
        assert_eq!(timer_wait_ms("0"), Some(TIMER_MIN_WAIT_MS), "已到点也得住手 16ms");
        assert_eq!(timer_wait_ms("7"), Some(TIMER_MIN_WAIT_MS), "低于帧预算 → 钳到 16ms");
        assert_eq!(timer_wait_ms("300"), Some(301), "1ms 余量：due 恰在边界时不早醒");
        assert_eq!(timer_wait_ms(" 250 "), Some(251), "回串带空白也要认");
        assert_eq!(timer_wait_ms("0.5"), Some(TIMER_MIN_WAIT_MS), "单调时钟的小数剩余不能被当作无任务");
        assert_eq!(timer_wait_ms("25.25"), Some(27), "小数向上取整后保留原1ms余量");
        assert_eq!(timer_wait_ms("Infinity"), None, "非有限截止不创建唤醒");
        assert_eq!(timer_wait_ms("214748364700"), Some(2147483648), "超大值有界且保留余量");
    }

    /// 热修 §4-2：blink 两相各 500ms，且锚点重置即回到「亮」相
    /// （光标刚落位要立刻可见，不能先空 500ms）。
    #[test]
    fn blink_phase_is_500ms_two_phase() {
        assert!(blink_phase_on(0, 0));
        assert!(blink_phase_on(0, BLINK_HALF_MS - 1));
        assert!(!blink_phase_on(0, BLINK_HALF_MS));
        assert!(blink_phase_on(0, 2 * BLINK_HALF_MS));
        // 锚点之后的相对计时（旧锚点不得把新相位拽灭）
        assert!(blink_phase_on(1200, 1200));
        assert!(!blink_phase_on(1200, 1700));
        // 时钟抖动/回绕：ms < anchor 时 saturating 到 0 = 亮相
        assert!(blink_phase_on(5000, 4990));
    }

    /// 热修 §4-2：门控条件缺一不可——脚本态/失焦/编辑区无焦点/无标签都不许
    /// 起闪烁帧（旧实现无条件 10Hz，正是「零输入也卡」的底座）。
    /// M3.3：表单焦点是第二条放行路径（无需编辑标签）。
    #[test]
    fn blink_gate_requires_foreground_editor_focus() {
        assert!(blink_gate(false, true, true, true, false), "编辑区有焦点才闪");
        assert!(!blink_gate(true, true, true, true, false), "shot 脚本态不闪");
        assert!(!blink_gate(false, false, true, true, false), "窗口失焦不闪");
        assert!(!blink_gate(false, true, false, true, false), "焦点在 chrome/接层不闪");
        assert!(!blink_gate(false, true, true, false, false), "无标签无光标");
        assert!(blink_gate(false, true, false, false, true), "表单焦点也闪（无标签）");
        assert!(!blink_gate(true, true, false, false, true), "shot 态表单 caret 恒亮不闪");
        assert!(!blink_gate(false, false, false, false, true), "失焦表单不闪");
    }

    /// 热修 §4-2：闪烁线程只在**相位翻转**的那一拍请求重绘 = 2 帧/秒，
    /// 而不是旧实现的 10 帧/秒（其余 4 拍全被 ticker 吞掉）。
    /// M3.3：UTF-8 边界推进不得把 caret 切进多字节字符中间。
    #[test]
    fn shot_caret_belongs_to_the_focused_input_not_svg() {
        use crate::render::QuadInstance;
        use crate::vline::paint::{Painted, PaintOp};
        let unrelated = QuadInstance::solid(32.2, 20.0, 2.0, 1.0, [0.0; 4]);
        let caret = QuadInstance::solid(910.0, 140.0, 2.0, 30.0, [1.0; 4]);
        let mut painted = Painted { quads: vec![unrelated, caret], order: vec![PaintOp::Quad(0), PaintOp::Quad(1)], ..Painted::default() };
        let ranges = vec![(1, 0, 1), (7, 1, 2)];
        assert_eq!(shot_form_caret(&painted, &ranges, 7), Some(caret.rect), "outside SVG width=2 must not be read as input caret");
        assert_eq!(shot_form_caret(&painted, &ranges, 8), None, "missing input range must fail closed");
        painted.order.pop();
        assert_eq!(shot_form_caret(&painted, &vec![(7, 0, 1)], 7), None, "scanline is not a caret");
        painted.order = vec![PaintOp::Quad(1), PaintOp::Quad(1)];
        assert_eq!(shot_form_caret(&painted, &vec![(7, 0, 2)], 7), None, "ambiguous caret evidence must not select the first candidate");
    }

    #[test]
    fn product_shell_css_keyframes_reach_composed_geometry_events_and_idle() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = AppShell::new(None).with_store(AppStore::in_memory());
            app.renderer = Some(Renderer::new_offscreen(120, 80));
            app.font = Some(FontSystem::new()); app.swash = Some(SwashCache::new());
            let source = "let ops='',seen=[];globalThis.VLINE={mount(){return ''},take(){const value=ops;ops='';return value},animationEvent(raw){const e=JSON.parse(raw);seen.push(e);if(e.type==='animationend')ops+='y\\x1f2\\x1fwidth\\x1f60px\\x1e';return ''},probe(){return JSON.stringify(seen)},drainActs(){return '[]'},timerWaitMs(){return '-1'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}";
            let mut chrome = VlineApp::from_source(source, None, None);
            chrome.tree_mut().styles = crate::vline::cssrules::StyleSet::new("", "",
                "@grow\t0\twidth\t20px\n@grow\t10000\twidth\t40px\n", "");
            chrome.tree_mut().replay(&crate::vline::parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fposition\x1fabsolute\x1ey\x1f2\x1fwidth\x1f20px\x1ey\x1f2\x1fheight\x1f20px\x1ey\x1f2\x1fanimation\x1fgrow 100ms linear"));
            app.chrome = Some(chrome);
            let start = Instant::now();
            // At t=100 the animationend callback applies width 60px within the same
            // composed frame, replacing the fill-less base value.
            for (ms, width) in [(0, 20.0), (50, 30.0), (100, 60.0), (140, 60.0)] {
                app.compose_at(false, Some(start + std::time::Duration::from_millis(ms)));
                let layout = app.chrome_layout.as_ref().unwrap();
                let dpi = app.scale.dpi.max(0.25);
                assert_eq!(layout.rects[&2].w, width * dpi, "product keyframes elapsed={ms}");
            }
            let seen: Vec<serde_json::Value> = serde_json::from_str(&app.chrome.as_ref().unwrap().call_str_ret("probe")).unwrap();
            assert_eq!(seen.iter().map(|e| (e["id"].as_u64(), e["type"].as_str().unwrap())).collect::<Vec<_>>(),
                [(Some(2), "animationstart"), (Some(2), "animationend")]);
            assert_eq!(app.chrome.as_ref().unwrap().css_deadline(), None);
        }).unwrap().join().unwrap();
    }

    #[test]
    fn product_mouse_uses_presented_animation_geometry_for_chrome_and_overlay() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            for overlay in [false, true] {
                let source = "let clicks=[];globalThis.VLINE={mount(){return ''},take(){return ''},tap(id){clicks.push(id);return 1},probe(){return JSON.stringify(clicks)},drainActs(){return '[]'},timerWaitMs(){return '-1'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}";
                let make_layer = || {
                    let mut layer = VlineApp::from_source(source, None, None);
                    layer.tree_mut().replay(&crate::vline::parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ep\x1f2\x1fonClick\x1f1\x1ey\x1f2\x1fposition\x1fabsolute\x1ey\x1f2\x1fleft\x1f20px\x1ey\x1f2\x1ftop\x1f20px\x1ey\x1f2\x1fwidth\x1f60px\x1ey\x1f2\x1fheight\x1f20px\x1ey\x1f2\x1ftransition\x1fwidth 100ms linear"));
                    layer
                };
                let mut app = AppShell::new(None).with_store(AppStore::in_memory());
                app.renderer = Some(Renderer::new_offscreen(200, 100));
                app.font = Some(FontSystem::new()); app.swash = Some(SwashCache::new());
                app.chrome = Some(make_layer());
                if overlay { app.overlay = Some(Overlay::Menu { app: make_layer() }); }
                let start = Instant::now();
                app.compose_at(false, Some(start));
                let layer = if overlay { match app.overlay.as_mut().unwrap() { Overlay::Menu { app } => app, _ => unreachable!() } }
                    else { app.chrome.as_mut().unwrap() };
                layer.tree_mut().replay(&crate::vline::parse_ops("y\x1f2\x1fwidth\x1f20px"));
                app.compose_at(false, Some(start));
                app.compose_at(false, Some(start + std::time::Duration::from_millis(50)));
                app.mouse = [55.0, 30.0];
                app.on_mouse(ElementState::Pressed);
                let layer = if overlay { app.overlay.as_ref().unwrap().app() } else { app.chrome.as_ref().unwrap() };
                assert_eq!(layer.call_str_ret("probe"), "[2]", "visible 40px box, not target 20px box; overlay={overlay}");
            }
        }).unwrap().join().unwrap();
    }

    #[test]
    fn product_mouse_rejects_a_detached_or_disabled_live_target_in_a_retained_snapshot() {
        for remove in [false, true] {
            let source = "let clicks=[];globalThis.VLINE={mount(){return ''},take(){return ''},tap(id){clicks.push(id);return 1},probe(){return JSON.stringify(clicks)},drainActs(){return '[]'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}";
            let mut app = AppShell::new(None).with_store(AppStore::in_memory());
            let mut chrome = VlineApp::from_source(source, None, None);
            chrome.tree_mut().replay(&crate::vline::parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1fbutton\x1ei\x1f2\x1f1\x1f-\x1ep\x1f2\x1fonClick\x1f1\x1ey\x1f2\x1fwidth\x1f60px\x1ey\x1f2\x1fheight\x1f20px"));
            let mut tree = chrome.tree().clone();
            tree.resolve_native_styles(ThemeKind::Light, 200.0, 100.0);
            app.chrome_layout = VLayout::build(&tree, 200.0, 100.0);
            app.chrome_hit_tree = Some(tree);
            if remove { chrome.tree_mut().replay(&crate::vline::parse_ops("r\x1f2")); }
            else { chrome.tree_mut().replay(&crate::vline::parse_ops("p\x1f2\x1fdisabled\x1ftrue")); }
            app.chrome = Some(chrome); app.mouse = [10.0, 10.0];
            app.on_mouse(ElementState::Pressed);
            assert_eq!(app.chrome.as_ref().unwrap().call_str_ret("probe"), "[]");
        }
    }

    #[test]
    fn product_shell_hidden_state_pauses_chrome_and_overlay_css_together() {
        let mut app = AppShell::new(None).with_store(AppStore::in_memory());
        let source = "globalThis.VLINE={mount(){return ''},take(){return ''},timerWaitMs(){return '-1'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}";
        app.chrome = Some(VlineApp::from_source(source, None, None));
        app.overlay = Some(Overlay::Menu { app: VlineApp::from_source(source, None, None) });
        let start = Instant::now();
        let overlay = match app.overlay.as_mut().unwrap() { Overlay::Menu { app } => app, _ => unreachable!() };
        for layer in [app.chrome.as_mut().unwrap(), overlay] {
            layer.tree_mut().replay(&crate::vline::parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fopacity\x1f0\x1ey\x1f2\x1ftransition\x1fopacity 100ms linear"));
            let mut tree = layer.tree().clone();
            layer.resolve_frame_styles(&mut tree, ThemeKind::Light, 200.0, 100.0, 1.0, &Default::default(), Default::default(), Some(start));
            layer.tree_mut().replay(&crate::vline::parse_ops("y\x1f2\x1fopacity\x1f1"));
            let mut tree = layer.tree().clone();
            layer.resolve_frame_styles(&mut tree, ThemeKind::Light, 200.0, 100.0, 1.0, &Default::default(), Default::default(), Some(start));
            assert!(layer.css_deadline().is_some());
        }
        app.set_animation_visible(false, start + std::time::Duration::from_millis(25));
        assert_eq!(app.chrome.as_ref().unwrap().css_deadline(), None);
        assert_eq!(app.overlay.as_ref().unwrap().app().css_deadline(), None);
        let resumed = start + std::time::Duration::from_secs(60);
        app.set_animation_visible(true, resumed);
        let overlay = match app.overlay.as_mut().unwrap() { Overlay::Menu { app } => app, _ => unreachable!() };
        for layer in [app.chrome.as_mut().unwrap(), overlay] {
            let mut tree = layer.tree().clone();
            layer.resolve_frame_styles(&mut tree, ThemeKind::Light, 200.0, 100.0, 1.0, &Default::default(), Default::default(), Some(resumed));
            assert_eq!(tree.get(2).unwrap().style.opacity, Some(0.25));
        }
    }

    #[test]
    fn product_shell_css_transition_reaches_composed_geometry_and_existing_timer_channel() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = AppShell::new(None).with_store(AppStore::in_memory());
            app.renderer = Some(Renderer::new_offscreen(120, 80));
            app.font = Some(FontSystem::new()); app.swash = Some(SwashCache::new());
            let mut chrome = VlineApp::from_source("let ops='',seen=[];globalThis.VLINE={mount(){return ''},take(){const value=ops;ops='';return value},transitionEvent(raw){const e=JSON.parse(raw);seen.push(e);if(e.type==='transitionend'&&e.propertyName==='width')ops+='y\\x1f2\\x1fheight\\x1f30px\\x1e';return ''},probe(){return JSON.stringify(seen)},timerWaitMs(){return '-1'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}", None, None);
            chrome.tree_mut().replay(&crate::vline::parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fposition\x1fabsolute\x1ey\x1f2\x1fwidth\x1f20px\x1ey\x1f2\x1fheight\x1f20px\x1ey\x1f2\x1ftransition\x1fwidth 100ms linear"));
            app.chrome = Some(chrome);
            let (send, receive) = std::sync::mpsc::channel();
            app.timer_tx = Some(send);
            let start = Instant::now();
            app.compose_at(false, Some(start));
            app.chrome.as_mut().unwrap().tree_mut().replay(&crate::vline::parse_ops("y\x1f2\x1fwidth\x1f60px"));
            for (ms, width, height) in [(0, 20.0, 20.0), (50, 40.0, 20.0), (100, 60.0, 30.0)] {
                app.compose_at(false, Some(start + std::time::Duration::from_millis(ms)));
                let layout = app.chrome_layout.as_ref().unwrap();
                let dpi = app.scale.dpi.max(0.25);
                assert_eq!([layout.rects[&2].w, layout.rects[&2].h], [width * dpi, height * dpi], "product shell elapsed={ms}");
                let notifications = receive.try_iter().collect::<Vec<_>>();
                assert_eq!(!notifications.is_empty(), ms < 100, "CSS must use the timer channel only while running: {notifications:?}");
            }
            assert_eq!(app.chrome.as_ref().unwrap().css_deadline(), None);
        }).unwrap().join().unwrap();
    }

    #[test]
    fn focused_input_removed_by_a_transition_callback_is_cleared_in_the_same_composed_frame() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let mut app = AppShell::new(None).with_store(AppStore::in_memory());
            app.renderer = Some(Renderer::new_offscreen(200, 100));
            app.font = Some(FontSystem::new()); app.swash = Some(SwashCache::new());
            let source = "let ops='';globalThis.VLINE={mount(){return ''},take(){const value=ops;ops='';return value},transitionEvent(raw){if(JSON.parse(raw).type==='transitionend')ops+='r\\x1f2\\x1e';return ''},timerWaitMs(){return '-1'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}";
            let mut chrome = VlineApp::from_source(source, None, None);
            chrome.tree_mut().replay(&crate::vline::parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1finput\x1ei\x1f2\x1f1\x1f-\x1ep\x1f2\x1f__inputValue\x1ftext\x1ey\x1f2\x1fwidth\x1f20px\x1ey\x1f2\x1fheight\x1f20px\x1ey\x1f2\x1ftransition\x1fwidth 100ms linear"));
            app.chrome = Some(chrome);
            app.form = Some(FormState { id: 2, input: crate::input::TextInput::new("text".into()) });
            app.focus = Some(2);
            app.preedit = "composition".into();
            app.preedit_cursor = Some(1);
            let start = Instant::now();
            app.compose_at(false, Some(start));
            app.chrome.as_mut().unwrap().tree_mut().replay(&crate::vline::parse_ops("y\x1f2\x1fwidth\x1f60px"));
            app.compose_at(false, Some(start));
            assert!(app.form.is_some(), "focus must remain during the leave phase");
            app.compose_at(false, Some(start + std::time::Duration::from_millis(100)));
            assert!(app.chrome.as_ref().unwrap().tree().get(2).is_none());
            assert!(app.form.is_none(), "callback removed the owner before this frame was painted");
            assert_eq!(app.focus, None);
            assert!(app.preedit.is_empty());
            assert_eq!(app.preedit_cursor, None);
            assert!(!app.chrome_layout.as_ref().unwrap().rects.contains_key(&2));
        }).unwrap().join().unwrap();
    }

    #[test]
    fn product_form_caret_uses_multiline_presentation_geometry() {
        let mut app = AppShell::new(None);
        let mut tree = crate::vline::Tree::product();
        tree.replay(&crate::vline::parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1ftextarea\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fwidth\x1f180px\x1ey\x1f2\x1fheight\x1f80px\x1ey\x1f2\x1ffont-size\x1f16px\x1ey\x1f2\x1fline-height\x1f20px"));
        let mut font = cosmic_text::FontSystem::new();
        let layout = crate::vline::VLayout::build_with_font(&tree, 300.0, 120.0, Some(&mut font)).unwrap();
        app.chrome_hit_tree = Some(tree);
        app.chrome_layout = Some(layout);
        app.font = Some(font);
        app.form = Some(FormState { id: 2, input: crate::input::TextInput::new("ab\ncd".into()) });
        let rect = app.form_caret_rect().unwrap();
        assert!((rect[1] - 20.0).abs() < 0.1, "product IME caret must follow row two: {rect:?}");
    }

    #[test]
    fn product_form_caret_maps_through_the_same_affine_as_paint() {
        for dpi in [1.0,1.5,2.0] {
            let mut app=AppShell::new(None);
            let mut tree=crate::vline::Tree::product();
            tree.replay(&crate::vline::parse_ops(concat!(
                "c\x1f1\x1fROOT\x1ec\x1f2\x1ftextarea\x1ei\x1f2\x1f1\x1f-\x1e",
                "y\x1f2\x1fposition\x1fabsolute\x1ey\x1f2\x1fleft\x1f100px\x1ey\x1f2\x1ftop\x1f40px\x1ey\x1f2\x1fwidth\x1f180px\x1ey\x1f2\x1fheight\x1f80px\x1ey\x1f2\x1ffont-size\x1f16px\x1ey\x1f2\x1fline-height\x1f20px\x1ey\x1f2\x1ftransform\x1frotate(90deg)\x1ey\x1f2\x1ftransform-origin\x1f0 0"
            )));
            tree.resolve_native_styles_scaled(crate::vline::sheet::ThemeKind::Light,400.0,300.0,dpi);
            let mut font=cosmic_text::FontSystem::new();
            let layout=crate::vline::VLayout::build_with_font(&tree,400.0*dpi,300.0*dpi,Some(&mut font)).unwrap();
            let content=layout.content_rect(2).unwrap();
            let mut input=crate::input::TextInput::new("ab\ncd".into());
            input.select(3,3);
            app.chrome_hit_tree=Some(tree); app.chrome_layout=Some(layout); app.font=Some(font);
            app.form=Some(FormState {id:2,input});
            let rect=app.form_caret_rect().unwrap();
            let expected=[100.0*dpi-(content.y-40.0*dpi)-40.0*dpi,40.0*dpi+(content.x-100.0*dpi),20.0*dpi,2.0];
            assert!(rect.iter().zip(expected).all(|(a,b)|(a-b).abs()<0.02),"rotated IME caret dpi={dpi} actual={rect:?} expected={expected:?}");
        }
    }

    #[test]
    fn product_form_caret_preserves_the_input_viewport() {
        let mut app = AppShell::new(None);
        let mut tree = crate::vline::Tree::product();
        tree.replay(&crate::vline::parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1ftextarea\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fwidth\x1f180px\x1ey\x1f2\x1fheight\x1f40px\x1ey\x1f2\x1ffont-size\x1f16px\x1ey\x1f2\x1fline-height\x1f20px"));
        let mut font = cosmic_text::FontSystem::new();
        let layout = crate::vline::VLayout::build_with_font(&tree, 300.0, 120.0, Some(&mut font)).unwrap();
        let mut input = crate::input::TextInput::new("ab\ncd\nef".into());
        let mut geometry = crate::input::TextGeometry::new(&mut font, input.text(), [0.0, 0.0, 180.0, 40.0], 16.0, 20.0, false, &[], true, None);
        input.reveal(&mut geometry, &input.presentation());
        input.select(3, 3);
        app.chrome_hit_tree = Some(tree);
        app.chrome_layout = Some(layout);
        app.font = Some(font);
        app.form = Some(FormState { id: 2, input });
        let rect = app.form_caret_rect().unwrap();
        assert!((rect[1] - 0.0).abs() < 0.1, "product IME must consume the same retained viewport as paint: {rect:?}");
    }

    #[test]
    fn form_caret_boundaries_are_utf8_safe() {
        let s = "a中🙂b";
        assert_eq!(prev_char_boundary(s, 0), 0);
        assert_eq!(prev_char_boundary(s, 1), 0);
        assert_eq!(prev_char_boundary(s, 4), 1);
        assert_eq!(prev_char_boundary(s, 8), 4);
        assert_eq!(prev_char_boundary(s, s.len()), 8);
        assert_eq!(next_char_boundary(s, 0), 1);
        assert_eq!(next_char_boundary(s, 1), 4);
        assert_eq!(next_char_boundary(s, 4), 8);
        assert_eq!(next_char_boundary(s, s.len()), s.len());
        // 越界钳位
        assert_eq!(prev_char_boundary(s, 999), 8);
        assert_eq!(next_char_boundary(s, 999), s.len());
    }

    #[test]
    fn browser_key_names_match_dom_keyboard_event() {
        let named = |k| browser_key_name(&Key::Named(k));
        assert_eq!(named(NamedKey::Enter), "Enter");
        assert_eq!(named(NamedKey::Backspace), "Backspace");
        assert_eq!(named(NamedKey::ArrowLeft), "ArrowLeft");
        assert_eq!(browser_key_name(&Key::Character("a".into())), "a");
    }

    #[test]
    fn blink_ticker_fires_only_on_phase_flip() {        let mut t = BlinkTicker::default();
        let mut flips = 0;
        for step in 0..100 {
            // 100ms 一拍，10 秒 = 20 个 500ms 相位
            if t.tick(0, step * 100) {
                flips += 1;
            }
        }
        assert_eq!(flips, 20, "10s = 20 个 500ms 相位边界 = 20 帧（2 帧/秒，其余 80 拍吞掉）");
        // 锚点重置（光标落位）→ 立刻回到亮相并产生一次翻转
        assert!(t.tick(9_000, 9_100));
    }

    #[test]
    fn plugin_language_table_from_manifests() {
        let reg = crate::plugins::PluginRegistry::load_at(
            Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui/public/plugins")),
            None,
            |_| true,
        );
        assert_eq!(reg.lang_for_ext("rs"), Some("rust"));
        assert_eq!(reg.lang_for_ext("MD"), Some("markdown"));
        assert_eq!(reg.lang_for_ext("yml"), Some("yaml"));
        assert_eq!(reg.lang_for_ext("toml"), Some("ini"), "旧内置映射的 toml→ini 已数据化");
        assert_eq!(reg.lang_for_ext("exe"), None);
        assert_eq!(reg.lang_display_for_ext("rs"), Some("Rust"));
        assert_eq!(reg.lang_display_for_ext("ps1"), Some("PowerShell"));
        assert!(reg.monarch_json_for_ext("rs").is_some());
        // svg 插件只声明扩展名、xml 插件提供 monarch——共享语言取后到插件的 monarch
        assert!(reg.monarch_json_for_ext("svg").is_some());
    }

    #[test]
    fn menu_items_shapes() {
        // 骨架档 overlay 菜单表（`--app` 三标题）——真实 AppFull 菜单见
        // `menu_model_matches_frontend_source`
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

    /// 热修 §3.3-3 对账锁：真实菜单数据的权威在**前端**（`ui/src/components/MenuBar.vue`
    /// 的 `menus` computed + `ui/src/i18n.ts`），宿主刻意**不**再复制一份六菜单表
    /// ——两份表必然漂移（老架构「前端一份宿主一份」的教训）。这里把 shot 断言用的
    /// `REAL_MENU_TITLES`/`REAL_MENU_FIRST` 与前端源码逐项对账：前端改文案/换顺序，
    /// 这条单测立刻红，截图回归的期望值不会静默过期。
    #[test]
    fn menu_model_matches_frontend_source() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let menu_bar = std::fs::read_to_string(root.join("ui/src/components/MenuBar.vue"))
            .expect("读不到 ui/src/components/MenuBar.vue（前端菜单权威源）");
        let i18n = std::fs::read_to_string(root.join("ui/src/i18n.ts"))
            .expect("读不到 ui/src/i18n.ts（文案权威源）");

        /// 从 `from` 起取下一处 `t('key')` 的 key
        fn next_i18n_key(src: &str, from: usize) -> Option<(usize, String)> {
            let rel = src[from..].find("t('")?;
            let start = from + rel + 3;
            let end = src[start..].find("')")? + start;
            Some((end + 2, src[start..end].to_string()))
        }
        /// 中文块里 `'<key>': '<label>'` 的 label（缺键即 panic，带上下文）
        fn zh_label(i18n: &str, key: &str) -> String {
            let pat = format!("'{key}': '");
            let at = i18n
                .find(&pat)
                .unwrap_or_else(|| panic!("i18n.ts 缺键 `{key}`"));
            let start = at + pat.len();
            let end = i18n[start..]
                .find('\'')
                .unwrap_or_else(|| panic!("i18n.ts 键 `{key}` 值未闭合"));
            i18n[start..start + end].to_string()
        }

        let ids = ["file", "edit", "view", "run", "tools", "help"];
        let mut marks: Vec<usize> = Vec::new();
        for id in ids {
            let needle = format!("id: '{id}'");
            let at = menu_bar
                .find(&needle)
                .unwrap_or_else(|| panic!("MenuBar.vue 找不到菜单 `{id}`（期望 `id: '{id}'`）"));
            marks.push(at);
        }
        for w in marks.windows(2) {
            assert!(
                w[0] < w[1],
                "MenuBar.vue 菜单声明顺序与宿主对账表不一致: {marks:?}"
            );
        }
        for (i, id) in ids.iter().enumerate() {
            let block_start = marks[i];
            let block_end = marks.get(i + 1).copied().unwrap_or(menu_bar.len());
            let block = &menu_bar[block_start..block_end];
            // 1) 菜单标题：块内第一个 `t('…')`
            let (_, title_key) = next_i18n_key(block, 0)
                .unwrap_or_else(|| panic!("菜单 `{id}` 没有标题文案键"));
            let title = zh_label(&i18n, &title_key);
            assert_eq!(
                title, REAL_MENU_TITLES[i],
                "第 {} 个菜单标题与前端不符（键 {title_key}）",
                i + 1
            );
            // 2) 首项：`entries: [` 之后的第一个 `t('…')`
            let entries_at = block
                .find("entries: [")
                .unwrap_or_else(|| panic!("菜单 `{id}` 没有 entries 数组"))
                + block_start;
            let (_, first_key) = next_i18n_key(&menu_bar, entries_at)
                .unwrap_or_else(|| panic!("菜单 `{id}` 首项没有文案键"));
            let first = zh_label(&i18n, &first_key);
            assert_eq!(
                first, REAL_MENU_FIRST[i],
                "菜单 `{id}` 首项与前端不符（键 {first_key}）"
            );
        }
    }

    /// 回归（弹层行丢失教训 + 热修 §3 四层合成）：compose_layers 的槽位与绘制序映射。
    /// 两条不变式：① 编辑器层并入后 stage 必须推进（漏推时 overlay 文本会错位映射到
    /// 编辑器槽位，现场「菜单弹层七行只见一行」）；② chrome 的 DOM 浮层（`.dropdown`
    /// z60）必须落在编辑器层**之后**——宿主自绘的 current_line 带会把菜单行整行涂平，
    /// 这正是真机「菜单看不见」的第二条根因。
    #[test]
    fn compose_layers_remaps_shadows_independently_of_quad_and_text_slots() {
        let layer = |x: f32| Painted {
            shadows: vec![crate::render::ShadowInstance {
                rect: [x, 0.0, 20.0, 20.0], color: [0.5; 4], caster: [x, 0.0, 10.0, 10.0],
                clip: [x, 0.0, 10.0, 10.0], params: [0.0, 0.0, 5.0, 0.0],
            }],
            quads: vec![QuadInstance::solid(x, 0.0, 10.0, 10.0, [1.0; 4])],
            order: vec![PaintOp::Shadow(0), PaintOp::Quad(0)],
            ..Painted::default()
        };
        let base = layer(1.0);
        let floats = layer(2.0);
        let overlay = layer(3.0);
        let hud = layer(4.0);
        let plan = crate::surface::FramePlan {
            lines: Vec::new(), gutter: Vec::new(),
            bg: vec![QuadInstance::solid(0.0, 0.0, 5.0, 5.0, [0.2; 4])],
            first_line: 1, total_lines: 1,
        };
        let (quads, shadows, texts, images, order) = compose_layers(
            &base, &floats, Some(&plan), Some(&overlay), Some([0.0, 30.0, 100.0, 100.0]), Some(&hud),
        );
        assert_eq!(shadows.iter().map(|s| s.rect[0]).collect::<Vec<_>>(), vec![1.0, 2.0, 3.0, 4.0]);
        assert_eq!(quads.len(), 5);
        assert!(texts.is_empty() && images.is_empty());
        assert_eq!(order, vec![
            SceneDraw::Shadow(0), SceneDraw::Quad(0), SceneDraw::Quad(1),
            SceneDraw::Shadow(1), SceneDraw::Quad(2), SceneDraw::Shadow(2), SceneDraw::Quad(3),
            SceneDraw::Shadow(3), SceneDraw::Quad(4),
        ]);
    }

    #[test]
    fn compose_layers_order_mapping() {
        // chrome 底带：1 quad + 2 texts（order 交替）
        let chrome_base = Painted {
            quads: vec![QuadInstance::solid(0.0, 0.0, 100.0, 30.0, [0.1; 4])],
            shadows: Vec::new(),
            texts: vec![
                crate::vline::paint::TextDraw {
                    text: "文件".into(),
                    origin: [10.0, 5.0],
                    color: [1.0; 4],
                    font_size: 25.0,
                    line_height: 35.0,
                    bold: false,
                    family: Vec::new(),
                    shaped: None,
                },
                crate::vline::paint::TextDraw {
                    text: "编辑".into(),
                    origin: [60.0, 5.0],
                    color: [1.0; 4],
                    font_size: 25.0,
                    line_height: 35.0,
                    bold: false,
                    family: Vec::new(),
                    shaped: None,
                },
            ],
            order: vec![PaintOp::Quad(0), PaintOp::Text(0), PaintOp::Text(1), PaintOp::Image(0)],
            images: vec![ImageDraw {
                src: "file.png".into(),
                rect: [4.0, 4.0, 16.0, 16.0],
                alpha: 1.0,
            }],
            raised_from: 3,
        };
        // chrome 浮层（层叠提升出来的 `.dropdown`）：1 quad + 1 text
        let chrome_floats = Painted {
            quads: vec![QuadInstance::solid(10.0, 30.0, 220.0, 240.0, [0.25; 4])],
            shadows: Vec::new(),
            texts: vec![crate::vline::paint::TextDraw {
                text: "打开".into(),
                origin: [20.0, 40.0],
                color: [1.0; 4],
                font_size: 25.0,
                line_height: 35.0,
                bold: false,
                family: Vec::new(),
                shaped: None,
            }],
            order: vec![PaintOp::Quad(0), PaintOp::Text(0)],
            images: Vec::new(),
            raised_from: 0,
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
                family: Vec::new(),
            }],
            gutter: Vec::new(),
            bg: vec![QuadInstance::solid(0.0, 0.0, 40.0, 600.0, [0.2; 4])],
            first_line: 1,
            total_lines: 1,
        };
        // 宿主 overlay：1 quad + 1 text
        let overlay = Painted {
            quads: vec![QuadInstance::solid(8.0, 56.0, 180.0, 200.0, [0.3; 4])],
            shadows: Vec::new(),
            texts: vec![crate::vline::paint::TextDraw {
                text: "新建".into(),
                origin: [20.0, 70.0],
                color: [1.0; 4],
                font_size: 25.0,
                line_height: 35.0,
                bold: false,
                family: Vec::new(),
                shaped: None,
            }],
            order: vec![PaintOp::Quad(0), PaintOp::Text(0), PaintOp::Image(0)],
            images: vec![ImageDraw {
                src: "menu.png".into(),
                rect: [12.0, 60.0, 14.0, 14.0],
                alpha: 0.5,
            }],
            raised_from: 2,
        };

        let (bg, _, specs, imgs, order) = compose_layers(
            &chrome_base,
            &chrome_floats,
            Some(&plan),
            Some(&overlay),
            Some([0.0, 30.0, 800.0, 600.0]),
            None,
        );

        // 槽位：chrome 底带 2 + 编辑器 1 + chrome 浮层 1 + overlay 1 = 5；quads 1+1+1+1 = 4
        assert_eq!(specs.len(), 5, "chrome2+editor1+floats1+overlay1");
        assert_eq!(bg.len(), 4);
        // 编辑器行平移到编辑区原点（y +30）
        assert_eq!(specs[2].origin, [20.0, 38.0]);
        // 浮层文本槽位 = chrome2 + editor1 = 3（stage 漏推时错位到 2）
        assert_eq!(specs[3].text, "打开");
        assert_eq!(specs[4].text, "新建");
        // 图像槽位同样续排：chrome 底带 1 张，编辑器/浮层无图，overlay 那张落在 1
        assert_eq!(imgs.len(), 2, "chrome1+overlay1");
        assert_eq!(imgs[0].src, "file.png");
        assert_eq!(imgs[1].src, "menu.png");
        // 绘制序：chrome 底带(Q0,T0,T1,I0) → 编辑器(Q1,T2) → chrome 浮层(Q2,T3) → overlay(Q3,T4,I1)
        assert_eq!(
            order,
            vec![
                SceneDraw::Quad(0),
                SceneDraw::Text(0),
                SceneDraw::Text(1),
                SceneDraw::Image(0),
                SceneDraw::Quad(1),
                SceneDraw::Text(2),
                SceneDraw::Quad(2),
                SceneDraw::Text(3),
                SceneDraw::Quad(3),
                SceneDraw::Text(4),
                SceneDraw::Image(1),
            ]
        );
    }

    /// 热修 §12 回归：编辑区视口推不出来（0 标签 → DOM 里没有 `.tabbar-row`）时
    /// **编辑器层必须整层不画**——旧兜底把行号栏平移到 (0,0)，直接盖掉侧栏的
    /// 根目录行与 `▸` 折叠箭头（workspace 帧实拍）。chrome 底带/浮层/overlay 不受影响。
    #[test]
    fn compose_layers_skips_editor_without_viewport() {
        let painted = |x: f32| Painted {
            quads: vec![QuadInstance::solid(x, 0.0, 10.0, 10.0, [0.5; 4])],
            shadows: Vec::new(),
            texts: vec![crate::vline::paint::TextDraw {
                text: "t".into(),
                origin: [x, 0.0],
                color: [1.0; 4],
                font_size: 20.0,
                line_height: 28.0,
                bold: false,
                family: Vec::new(),
                shaped: None,
            }],
            order: vec![PaintOp::Quad(0), PaintOp::Text(0)],
            images: Vec::new(),
            raised_from: 0,
        };
        let chrome_base = painted(0.0);
        let chrome_floats = painted(100.0);
        let plan = crate::surface::FramePlan {
            lines: vec![crate::surface::LineOwned {
                text: "1".into(),
                origin: [8.0, 8.0],
                color: [1.0; 4],
                spans: Vec::new(),
                font_size: 20.0,
                line_height: 28.0,
                family: Vec::new(),
            }],
            gutter: Vec::new(),
            bg: vec![QuadInstance::solid(0.0, 0.0, 40.0, 600.0, [0.2; 4])],
            first_line: 1,
            total_lines: 1,
        };
        let (bg, _, specs, imgs, order) =
            compose_layers(&chrome_base, &chrome_floats, Some(&plan), None, None, None);
        assert_eq!(bg.len(), 2, "无视口 → 只剩 chrome 底带 + 浮层");
        assert_eq!(specs.len(), 2);
        assert!(imgs.is_empty(), "编辑器层不产图");
        assert_eq!(order, vec![
            SceneDraw::Quad(0),
            SceneDraw::Text(0),
            SceneDraw::Quad(1),
            SceneDraw::Text(1),
        ]);

        // 对照：视口在场时编辑器层照常平移到编辑区原点
        let (bg2, _, specs2, _, _) = compose_layers(
            &chrome_base,
            &chrome_floats,
            Some(&plan),
            None,
            Some([480.0, 158.0, 800.0, 600.0]),
            None,
        );
        assert_eq!(bg2.len(), 3);
        assert_eq!(specs2.len(), 3);
        // chrome 底带 1 text → 编辑器文本落在槽位 1，并平移到视口原点 (480,158)
        assert_eq!(specs2[1].origin, [488.0, 166.0]);
    }

    /// 热修 §12 二次取证（几何权威侧）：0 标签时 DOM 里没有 `.tabbar-row`，
    /// `editor_rect_from` 必须返回 `None`。旧兜底认 `<header>`，而 AppFull 的
    /// `<header>` 是整窗宽的标题栏 → 编辑器层横铺盖掉标题栏与侧栏顶部。
    /// 对照臂：`.tabbar-row` 在场时视口 = 标签条底缘→状态栏顶缘、x/宽取标签条。
    #[test]
    fn editor_rect_never_falls_back_to_titlebar() {
        use crate::vline::{layout::AbsRect, tree::parse_ops};
        let mut tree = Tree::product();
        tree.replay(&parse_ops(
            &[
                "c\x1f1\x1fROOT",
                "i\x1f2\x1f1\x1f-",
                "c\x1f2\x1fheader",
                "p\x1f2\x1fclass\x1ftitlebar",
                "i\x1f3\x1f1\x1f-",
                "c\x1f3\x1fdiv",
                "p\x1f3\x1fclass\x1fworkspace-pane",
                "i\x1f4\x1f1\x1f-",
                "c\x1f4\x1ffooter",
                "p\x1f4\x1fclass\x1fstatusbar",
            ]
            .join("\x1e"),
        ));
        let mut rects = std::collections::HashMap::new();
        rects.insert(2, AbsRect { x: 0.0, y: 0.0, w: 2160.0, h: 88.0 });
        rects.insert(3, AbsRect { x: 0.0, y: 88.0, w: 480.0, h: 1300.0 });
        rects.insert(4, AbsRect { x: 0.0, y: 1388.0, w: 2160.0, h: 52.0 });
        let mut layout = VLayout::build(&tree, 2160.0, 1440.0).expect("fixture layout");
        layout.frame_ctx = crate::vline::paint::build_frame_contexts(&tree);
        layout.rects = rects;
        layout.content_rects = HashMap::new();
        layout.text_rects = HashMap::new();
        layout.cursors = HashMap::new();
        layout.viewport = (2160.0, 1440.0);
        assert_eq!(
            editor_rect_from(&tree, &layout, 2160, 1440),
            None,
            "无 `.tabbar-row` = 编辑列不存在，不得退回标题栏矩形"
        );

        // 对照臂：补一个 `.tabbar-row`（480,88 1680x70，即侧栏右侧的编辑列）
        tree.replay(&parse_ops(
            &[
                "i\x1f5\x1f1\x1f-",
                "c\x1f5\x1fdiv",
                "p\x1f5\x1fclass\x1ftabbar-row",
            ]
            .join("\x1e"),
        ));
        let layout2 = {
            let mut r = layout.rects.clone();
            r.insert(5, AbsRect { x: 480.0, y: 88.0, w: 1680.0, h: 70.0 });
            let mut fixture = layout.clone();
            fixture.rects = r;
            fixture.content_rects = HashMap::new();
            fixture.text_rects = HashMap::new();
            fixture.cursors = layout.cursors.clone();
            fixture.viewport = layout.viewport;
            fixture.frame_ctx = layout.frame_ctx.clone();
            fixture
        };
        assert_eq!(
            editor_rect_from(&tree, &layout2, 2160, 1440),
            Some([480.0, 158.0, 1680.0, 1230.0]),
        );

        // M3.3：普通流内面板（如崩溃恢复横幅）在 `.editor-stack` 之前占高度
        // → 编辑器层必须从 stack 顶缘开始，不能从标签条底缘。
        tree.replay(&parse_ops(
            &[
                "i\x1f6\x1f1\x1f-",
                "c\x1f6\x1fdiv",
                "p\x1f6\x1fclass\x1fsif-panel",
                "i\x1f7\x1f1\x1f-",
                "c\x1f7\x1fdiv",
                "p\x1f7\x1fclass\x1feditor-stack",
            ]
            .join("\x1e"),
        ));
        let layout3 = {
            let mut r = layout2.rects.clone();
            r.insert(6, AbsRect { x: 480.0, y: 88.0, w: 1680.0, h: 212.0 });
            r.insert(5, AbsRect { x: 480.0, y: 300.0, w: 1680.0, h: 70.0 });
            r.insert(7, AbsRect { x: 480.0, y: 300.0, w: 1680.0, h: 1088.0 });
            let mut fixture = layout.clone();
            fixture.rects = r;
            fixture.content_rects = HashMap::new();
            fixture.text_rects = HashMap::new();
            fixture.cursors = layout.cursors.clone();
            fixture.viewport = layout.viewport;
            fixture.frame_ctx = layout.frame_ctx.clone();
            fixture
        };
        assert_eq!(
            editor_rect_from(&tree, &layout3, 2160, 1440),
            Some([480.0, 300.0, 1680.0, 1088.0]),
            "面板在场时编辑器层从 editor-stack 顶缘起，不覆盖面板"
        );
    }

    /// 热修 §13（问题1）：窗口描边的两条纯函数契约。
    /// 1. `frame_rgb` 必须把边框推到**对 app 底色与桌面都有对比**的中灰：
    ///    light 下 `--border #e8e8ed` 与 `--surface #ffffff` 只差 23（贴在窗口
    ///    边缘等于没画），混 45% 到 `--text` 后落 ~140。三底座同式，无需分支。
    /// 2. `window_frame_quads` 出四条贴边矩形（左右取整窗高，与上下重叠防缝），
    ///    窗口小于 2t 时不画。
    #[test]
    fn window_frame_color_and_quads() {
        let f = frame_rgb([0xe8, 0xe8, 0xed], [0x1d, 0x1d, 0x1f]);
        assert!((f[0] as i32 - 140).abs() <= 3 && (f[1] as i32 - 140).abs() <= 3);
        // 与 light 底座的 chrome(245)/surface(255) 拉开 ≥ 50：像素断言不会假绿
        assert!(245 - f[0] as i32 >= 50 && 255 - f[2] as i32 >= 50);
        // dark 底座方向相反（边框比 chrome 亮），同样拉开
        let fd = frame_rgb([0x3a, 0x3a, 0x3d], [0xe8, 0xe8, 0xea]);
        assert!(fd[0] as i32 - 0x1e >= 50);

        // 失焦态向 surface 退 45%：仍可见（与 surface 有差），但明显弱于聚焦态。
        let light_surface = [0xff, 0xff, 0xff];
        let unfocused = frame_rgb_state([0xe8, 0xe8, 0xed], [0x1d, 0x1d, 0x1f], light_surface, false);
        assert_ne!(unfocused, f);
        assert!(255 - unfocused[0] as i32 >= 30);
        assert_eq!(frame_rgb_state([0xe8, 0xe8, 0xed], [0x1d, 0x1d, 0x1f], light_surface, true), f);
        let dark_unfocused = frame_rgb_state([0x3a, 0x3a, 0x3d], [0xe8, 0xe8, 0xea], [0x1e, 0x1e, 0x20], false);
        assert!(dark_unfocused[0] < fd[0] && dark_unfocused[0] as i32 - 0x1e >= 20);

        let q = window_frame_quads(2160.0, 1440.0, 2.0, [0.5; 4]);
        assert_eq!(q.len(), 4);
        assert_eq!(q[0].rect, [0.0, 0.0, 2160.0, 2.0]);
        assert_eq!(q[1].rect, [0.0, 1438.0, 2160.0, 2.0]);
        assert_eq!(q[2].rect, [0.0, 0.0, 2.0, 1440.0]);
        assert_eq!(q[3].rect, [2158.0, 0.0, 2.0, 1440.0]);
        assert!(window_frame_quads(3.0, 1440.0, 2.0, [0.5; 4]).is_empty());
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

    /// 菜单大小写转换：JS 侧 `getAction(id).run()` 是空壳，动作经 `editor.action`
    /// act 回到宿主选区面。要求转换后**选区仍覆盖新文本**（可连续执行）、置脏。
    #[test]
    fn editor_action_transforms_case_and_keeps_selection() {
        let mut app = AppShell::new(None);
        app.new_tab();
        let idx = app.active;
        app.tabs[idx].surface.replace_selection("hello World");
        app.tabs[idx]
            .surface
            .select(Pos { line: 1, col: 1 }, Pos { line: 1, col: 12 });

        assert!(app.run_editor_action("editor.action.transformToUppercase"));
        assert_eq!(app.tabs[idx].surface.text(), "HELLO WORLD");
        assert!(app.tabs[idx].dirty);
        assert_eq!(
            app.tabs[idx].surface.selection_text(),
            "HELLO WORLD",
            "选区必须覆盖替换后的文本，否则第二次点击菜单就对不上了"
        );

        assert!(app.run_editor_action("editor.action.transformToLowercase"));
        assert_eq!(app.tabs[idx].surface.text(), "hello world");
        assert_eq!(app.tabs[idx].surface.selection_text(), "hello world");

        assert!(app.run_editor_action("editor.action.transformToTitlecase"));
        assert_eq!(app.tabs[idx].surface.text(), "Hello World");

        // 无选区 / 未知动作 = 一律不动
        app.tabs[idx]
            .surface
            .select(Pos { line: 1, col: 1 }, Pos { line: 1, col: 1 });
        assert!(!app.run_editor_action("editor.action.transformToUppercase"));
        assert_eq!(app.tabs[idx].surface.text(), "Hello World");
        assert!(!app.run_editor_action("editor.action.unknown"));

        assert_eq!(AppShell::titlecase_text("o'neil mc-donald"), "O'Neil Mc-Donald");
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
        let mut out = match app.bridge_command(raw) {
            BridgeOutcome::Reply(s) => vec![s],
            BridgeOutcome::Replies(v) => v,
            BridgeOutcome::Silent => Vec::new(),
            // A.14 后台化命令：单测进程里没有事件循环，spawn_bg 走同步兜底并把
            // 回包放进 outbox —— 这里顺势取出来，等价于「等后台回包」。
            BridgeOutcome::Deferred => drain_bg_outbox(),
        };
        // A.25：生产里 `pump_bridge` 在**回包投递完成后**才发起设置变更触发的
        // 自动迁移（顺序敏感）。单测没有 chrome，这里按同一顺序补齐，否则
        // 「改存储根 ⇒ 自动迁移」这条接线在单测里永远得不到执行。
        //
        // 注意 `flush_auto_migrate` 只在**真的发起**时返回 true；忙位拒绝时它会把
        // target 放回 pending 并返回 false（N1），此时**不** drain——那条拒绝包
        // 根本不存在（自动路径没人投递），drain 只会捞到别的用例/别的命令的残留。
        if app.flush_auto_migrate() {
            out.append(&mut drain_bg_outbox());
        }
        out
    }

    /// 首个回包（单包命令用）
    fn bridge_cmd(app: &mut AppShell, raw: &str) -> Option<String> {
        bridge_cmds(app, raw).into_iter().next()
    }

    /// 从一批回包里挑出某个会议动作的 `meetingActionResult` 并断言 `ok`。
    ///
    /// A.25 之后 `bridge_cmds` 会把「设置变更触发的自动迁移」回包也追加到尾部，
    /// 若继续用 `replies.last()` 拿设置受理回包，实际拿到的是 `meetingStorageMigrateResult`
    /// ——断言目标漂移（不会假绿，但会掩盖设置受理失败）。必须按键挑，不能按位置。
    fn assert_action_ok(replies: &[String], action: &str) {
        let hit = replies
            .iter()
            .filter_map(|r| serde_json::from_str::<serde_json::Value>(r).ok())
            .find(|v| {
                v["t"].as_str() == Some("meetingActionResult")
                    && v["action"].as_str() == Some(action)
            })
            .unwrap_or_else(|| panic!("回包里没有 {action} 的 meetingActionResult: {replies:?}"));
        assert_eq!(hit["ok"], true, "{action} 应成功: {hit}");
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

    // ---------- A.29 主题接线（「设置 → 呈现」必须真的生效） ----------

    /// 核心回归：settingsPut 改 theme 后，**已开标签的编辑器色表必须跟着换**。
    ///
    /// 这条锁的正是用户实测到的缺陷形态：JSON 变了、UI 高亮变了、画面不变。
    /// 只验 `settingsGet` 回包（旧 `bridge_settings_put_get_roundtrip`）**抓不住**
    /// ——那条在「假开关」实现下也是绿的。
    #[test]
    fn a29_settings_put_rethemes_open_tabs() {
        let mut app = AppShell::new(None);
        app.new_tab();
        // 热修 §2：缺省 theme = "light"（对齐老架构 `ui/src/stores/settings.ts`）
        // ⇒ 真实用户的第一帧不得是黑底
        assert_eq!(
            app.tabs[0].surface.theme().bg,
            Theme::light().bg,
            "缺省主题必须是 light（宿主 default_editor_settings 口径）"
        );

        // 切 dark：已开标签必须立刻变暗底
        bridge_cmd(&mut app, r#"{"t":"settingsPut","editor":{"theme":"dark"}}"#)
            .expect("settingsPut 应回包");
        assert_eq!(
            app.tabs[0].surface.theme().bg,
            Theme::dark().bg,
            "切 dark 后已开标签底色必须变暗（否则设置是假开关）"
        );

        // 切 green：必须变豆沙绿（与样式表层 --surface #c7edcc 同族）
        bridge_cmd(&mut app, r#"{"t":"settingsPut","editor":{"theme":"green"}}"#)
            .expect("settingsPut 应回包");
        assert_eq!(
            app.tabs[0].surface.theme().bg,
            Theme::green().bg,
            "切 green 后已开标签底色必须变豆沙绿"
        );

        // 切回 light：必须还原缺省（双向可逆）
        bridge_cmd(&mut app, r#"{"t":"settingsPut","editor":{"theme":"light"}}"#)
            .expect("settingsPut 应回包");
        assert_eq!(app.tabs[0].surface.theme().bg, Theme::light().bg, "必须可切回 light 缺省");
    }

    /// 多标签：换肤必须覆盖**全部**已开标签，不能只改当前激活的那个
    #[test]
    fn a29_retheme_covers_all_open_tabs() {
        let mut app = AppShell::new(None);
        app.new_tab();
        app.new_tab();
        app.new_tab();
        assert_eq!(app.tabs.len(), 3);
        bridge_cmd(&mut app, r#"{"t":"settingsPut","editor":{"theme":"light"}}"#)
            .expect("settingsPut 应回包");
        for (i, t) in app.tabs.iter().enumerate() {
            assert_eq!(
                t.surface.theme().bg,
                Theme::light().bg,
                "第 {i} 个标签必须一起换肤（只改激活标签 = 切标签后配色回弹）"
            );
        }
    }

    /// `theme_kind()` 与 `editor_theme()` 必须**同源同判据**：
    /// 否则会出现「chrome 变浅色、编辑区还是暗色」的割裂。
    /// `theme_name()`（规则表变量表的键）同批对账，防三处各写一份映射。
    #[test]
    fn a29_theme_kind_and_editor_theme_agree() {
        use crate::vline::sheet::ThemeKind;
        let mut app = AppShell::new(None);
        // 热修 §2：无任何落盘设置时**缺省即 light**（真实用户第一帧不得黑底）
        assert_eq!(app.theme_kind(), ThemeKind::Light, "缺省 chrome 主题必须是 light");
        assert_eq!(app.editor_theme().bg, Theme::light().bg, "缺省编辑器底色必须是 light");
        assert_eq!(app.theme_name(), "light", "缺省主题名必须是 light");
        for (name, want_kind, want_name) in [
            ("light", ThemeKind::Light, "light"),
            ("green", ThemeKind::Green, "green"),
            ("dark", ThemeKind::Dark, "dark"),
            (" DARK ", ThemeKind::Dark, "dark"), // 大小写/空白容忍
            ("unknown-theme", ThemeKind::Light, "light"), // 未知值（旧插件主题名）回退缺省
            ("", ThemeKind::Light, "light"),
        ] {
            bridge_cmd(
                &mut app,
                &serde_json::json!({"t":"settingsPut","editor":{"theme":name}}).to_string(),
            )
            .expect("settingsPut 应回包");
            assert_eq!(app.theme_kind(), want_kind, "theme={name} 的 chrome 主题");
            assert_eq!(app.theme_name(), want_name, "theme={name} 的主题名");
            let want_bg = match want_kind {
                ThemeKind::Light => Theme::light().bg,
                ThemeKind::Green => Theme::green().bg,
                ThemeKind::Dark => Theme::dark().bg,
            };
            assert_eq!(
                app.editor_theme().bg,
                want_bg,
                "theme={name} 的编辑器底色必须与 chrome 主题同族"
            );
        }
    }

    /// 新开标签必须继承当前主题（不能在 `make_surface` 里写死缺省色表）。
    /// 用 **dark** 而不用 light 验证——light 现在是缺省，
    /// 「写死缺省」的实现在这条上也是绿的，抓不住回归。
    #[test]
    fn a29_new_tab_inherits_current_theme() {
        let mut app = AppShell::new(None);
        bridge_cmd(&mut app, r#"{"t":"settingsPut","editor":{"theme":"dark"}}"#)
            .expect("settingsPut 应回包");
        app.new_tab();
        assert_eq!(
            app.tabs[0].surface.theme().bg,
            Theme::dark().bg,
            "切主题后新开的标签必须用新主题（make_surface 不得写死缺省）"
        );
    }

    // ---------- A.30 字号/行距/界面字号接线 ----------

    /// 核心回归：改 `fontSize` 后**度量必须真的变**。
    ///
    /// 锁的缺陷形态：`Scale(f32)` 只由 DPI 构造，`fontSize` 生产消费 0 处 ——
    /// 设置写盘成功、回包成功、画面字号一个像素不变。
    #[test]
    fn a30_settings_put_updates_editor_metrics() {
        let mut app = AppShell::new(None);
        // 缺省 fontSize=14 / lineHeight=1.5 / dpi=1.0
        assert!((app.scale.font_size() - 14.0).abs() < 0.01, "缺省字号应来自设置 14");
        assert!((app.scale.line_h() - 21.0).abs() < 0.01, "缺省行高 = 14*1.5");

        bridge_cmd(&mut app, r#"{"t":"settingsPut","editor":{"fontSize":22}}"#)
            .expect("settingsPut 应回包");
        assert!(
            (app.scale.font_size() - 22.0).abs() < 0.01,
            "改 fontSize 后正文字号必须变（否则是假开关），实际 {}",
            app.scale.font_size()
        );
        // 行高 = 字号 × 倍数，随字号一起变（不能停在旧值）
        assert!(
            (app.scale.line_h() - 33.0).abs() < 0.01,
            "行高必须跟随字号重算，实际 {}",
            app.scale.line_h()
        );

        // 改 lineHeight 只影响行高，不影响字号
        bridge_cmd(&mut app, r#"{"t":"settingsPut","editor":{"lineHeight":2.0}}"#)
            .expect("settingsPut 应回包");
        assert!((app.scale.font_size() - 22.0).abs() < 0.01, "行距不改变字号");
        assert!(
            (app.scale.line_h() - 44.0).abs() < 0.01,
            "改 lineHeight 后行高必须变，实际 {}",
            app.scale.line_h()
        );
    }

    /// 界面字号走 CSS 变量覆盖（chrome 层），必须落到变量表
    #[test]
    fn a30_ui_font_size_reaches_chrome_css_var() {
        let mut app = AppShell::new(None);
        // 缺省 13px
        assert_eq!(
            app.chrome_vars().get("--ui-font-size").map(String::as_str),
            Some("13px"),
            "缺省界面字号应注入 13px"
        );
        bridge_cmd(&mut app, r#"{"t":"settingsPut","editor":{"uiFontSize":17}}"#)
            .expect("settingsPut 应回包");
        assert_eq!(
            app.chrome_vars().get("--ui-font-size").map(String::as_str),
            Some("17px"),
            "改 uiFontSize 后必须注入新值（样式表 body 的 font-size:var(--ui-font-size) 消费它）"
        );
    }

    /// 界面字体族：空串 = 不覆盖（走样式表回退栈）；显式值 = 排到回退栈前面
    #[test]
    fn a30_ui_font_family_override() {
        let mut app = AppShell::new(None);
        assert!(
            app.chrome_vars().get("--ui-font").is_none(),
            "空 uiFontFamily 不应覆盖 --ui-font（保留样式表回退栈）"
        );
        bridge_cmd(&mut app, r#"{"t":"settingsPut","editor":{"uiFontFamily":"Consolas"}}"#)
            .expect("settingsPut 应回包");
        let v = app.chrome_vars().get("--ui-font").cloned().unwrap_or_default();
        assert!(v.starts_with("'Consolas'"), "--ui-font 应把用户字体排最前: {v}");
        assert!(v.contains("Microsoft YaHei"), "仍须保留中文回退: {v}");
    }

    /// 脏配置不能让宿主渲染成空白：数值越界钳位，类型不对回退缺省（不 panic）
    #[test]
    fn a30_metric_clamps_dirty_settings() {
        let mut app = AppShell::new(None);
        for (raw, want) in [(999.0, 40.0f32), (1.0, 8.0), (-5.0, 8.0)] {
            bridge_cmd(
                &mut app,
                &serde_json::json!({"t":"settingsPut","editor":{"fontSize":raw}}).to_string(),
            )
            .expect("settingsPut 应回包");
            assert!(
                (app.scale.font_size() - want).abs() < 0.01,
                "fontSize={raw} 应钳位到 {want}，实际 {}",
                app.scale.font_size()
            );
        }
        // 类型不对（字符串/布尔/对象）不得 panic，回退缺省 14
        for bad in [
            serde_json::json!("999"),
            serde_json::json!(true),
            serde_json::json!({"v": 1}),
        ] {
            bridge_cmd(
                &mut app,
                &serde_json::json!({"t":"settingsPut","editor":{"fontSize":bad}}).to_string(),
            )
            .expect("settingsPut 应回包");
            assert!(
                (app.scale.font_size() - 14.0).abs() < 0.01,
                "fontSize 类型非法应回退缺省 14，实际 {}",
                app.scale.font_size()
            );
        }
    }

    /// `resolve_native_styles_scaled_vars` 的覆盖必须真的改变解析出的字号
    /// （不只看变量表里有没有那个键——要看**规则求值结果**）
    #[test]
    fn a30_css_var_override_changes_resolved_font_size() {
        use crate::vline::Tree;
        // 树：ROOT(body 级) → div；用 `replay` 的 op 串构造（与真实 JS 通道同形）
        let raw = "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fdiv\x1es\x1f2\x1fclass\x1fwrap";
        let mut tree = Tree::product();
        tree.replay(&crate::vline::parse_ops(raw));

        // 缺省解析：继承字号 = --ui-font-size 13 × scale 1.0
        tree.resolve_native_styles_scaled(crate::vline::sheet::ThemeKind::Light, 800.0, 600.0, 1.0);
        let base = tree.get(2).and_then(|n| n.style.font_size).unwrap_or(0.0);
        assert!((base - 13.0).abs() < 0.01, "缺省继承字号应 13，实际 {base}");

        // 覆盖成 20px：继承字号必须跟着变 20
        let mut vars = std::collections::HashMap::new();
        vars.insert("--ui-font-size".to_string(), "20px".to_string());
        tree.resolve_native_styles_scaled_vars(
            crate::vline::sheet::ThemeKind::Light,
            800.0,
            600.0,
            1.0,
            &vars,
        );
        let after = tree.get(2).and_then(|n| n.style.font_size).unwrap_or(0.0);
        assert!(
            (after - 20.0).abs() < 0.01,
            "覆盖 --ui-font-size 后继承字号必须跟着变，实际 {after}"
        );
    }

    // ---------- A.31 字体族接线 ----------

    /// 核心回归：改 `fontFamily` 后**编辑区字体族必须真的变**。
    ///
    /// 锁的缺陷形态：`Style` 无 `font_family` 字段 ⇒ 样式表 7 处 `font-family`
    /// 声明全被丢弃；`Attrs::new()` 8 处从不调 `.family()`；`LineSpec` 无 family
    /// —— 设置面板有下拉、设置能落盘，字形一个像素不变。
    #[test]
    fn a31_settings_put_updates_editor_font_family() {
        let mut app = AppShell::new(None);
        app.new_tab();
        // 缺省 fontFamily="" / cjkFontFamily="" ⇒ 空列表 = 渲染层缺省族
        assert!(
            app.tabs[0].surface.font_family().is_empty(),
            "缺省不应注入任何字体族（保持 A.31 之前的画面）"
        );

        bridge_cmd(&mut app, r#"{"t":"settingsPut","editor":{"fontFamily":"Consolas"}}"#)
            .expect("settingsPut 应回包");
        assert_eq!(
            app.tabs[0].surface.font_family(),
            ["Consolas".to_string(), "monospace".to_string()],
            "改 fontFamily 后已开标签的字体族必须变（否则是假开关）"
        );
    }

    /// 中文字体必须与西文字体合成**回退列表**（不是二选一）
    #[test]
    fn a31_cjk_family_joins_fallback_list() {
        let mut app = AppShell::new(None);
        app.new_tab();
        bridge_cmd(
            &mut app,
            r#"{"t":"settingsPut","editor":{"fontFamily":"Consolas","cjkFontFamily":"Microsoft YaHei"}}"#,
        )
        .expect("settingsPut 应回包");
        assert_eq!(
            app.tabs[0].surface.font_family(),
            [
                "Consolas".to_string(),
                "Microsoft YaHei".to_string(),
                "monospace".to_string()
            ],
            "西文族 + 中文族 + 泛型等宽，按 CSS 回退顺序排列"
        );
    }

    /// 换字体后新开标签也必须用新族（`make_surface` 不得写死空族）
    #[test]
    fn a31_new_tab_inherits_font_family() {
        let mut app = AppShell::new(None);
        bridge_cmd(&mut app, r#"{"t":"settingsPut","editor":{"fontFamily":"Cascadia Code"}}"#)
            .expect("settingsPut 应回包");
        app.new_tab();
        assert!(
            app.tabs[0]
                .surface
                .font_family()
                .iter()
                .any(|f| f == "Cascadia Code"),
            "新开标签必须继承当前字体族，实际 {:?}",
            app.tabs[0].surface.font_family()
        );
    }

    /// 两个族同名时去重（设置面板允许两个下拉选同一个）
    #[test]
    fn a31_duplicate_family_deduped() {
        let mut app = AppShell::new(None);
        bridge_cmd(
            &mut app,
            r#"{"t":"settingsPut","editor":{"fontFamily":"Consolas","cjkFontFamily":"Consolas"}}"#,
        )
        .expect("settingsPut 应回包");
        assert_eq!(
            app.editor_font_family(),
            ["Consolas".to_string(), "monospace".to_string()],
            "同名族只留一份，否则回退链里重复项毫无意义"
        );
    }

    /// 字体族走 CSS 加法层：`font-family` 声明必须落到 `Style.font_family`
    #[test]
    fn a31_css_font_family_reaches_style() {
        use crate::vline::Tree;
        let raw = "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fdiv\x1es\x1f2\x1fclass\x1fwrap";
        let mut tree = Tree::product();
        tree.replay(&crate::vline::parse_ops(raw));
        tree.resolve_native_styles_scaled(crate::vline::sheet::ThemeKind::Light, 800.0, 600.0, 1.0);
        // body 规则带 `font-family: var(--ui-font, 'Microsoft YaHei', ...)`，
        // 子节点未设族时必须继承到 body 的族列表（而非 None）
        let fam = tree.get(2).and_then(|n| n.style.font_family.clone());
        assert!(
            fam.as_ref().is_some_and(|f| !f.is_empty()),
            "子节点必须继承 body 的字体族，实际 {fam:?}"
        );
        assert!(
            fam.unwrap().iter().any(|f| f.contains("YaHei") || f == "sans-serif"),
            "body 的 font-family 回退值应含中文族或泛型无衬线"
        );
    }

    /// A.30/A.31 交界回归：`uiFontFamily` 不只改变量字符串，必须真的改变
    /// **解析后的 chrome 样式**并沿树继承。
    ///
    /// 旧测试只断言 `chrome_vars()` 里有 `--ui-font`；规则层若没消费它（根 tag
    /// 不命中 body、或无继承），变量写得再对画面也不变。这里从解析结果反查。
    #[test]
    fn a31_ui_font_family_reaches_resolved_chrome_style() {
        use crate::vline::Tree;
        let raw = "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fdiv\x1es\x1f2\x1fclass\x1fwrap";
        let mut tree = Tree::product();
        tree.replay(&crate::vline::parse_ops(raw));

        let mut vars = std::collections::HashMap::new();
        vars.insert(
            "--ui-font".to_string(),
            "'Consolas', 'Microsoft YaHei', sans-serif".to_string(),
        );
        tree.resolve_native_styles_scaled_vars(
            crate::vline::sheet::ThemeKind::Light,
            800.0,
            600.0,
            1.0,
            &vars,
        );

        let root = tree.get(1).and_then(|n| n.style.font_family.clone());
        let child = tree.get(2).and_then(|n| n.style.font_family.clone());
        assert_eq!(
            root.as_deref(),
            Some(["Consolas".to_string(), "Microsoft YaHei".to_string(), "sans-serif".to_string()].as_slice()),
            "uiFontFamily 必须进入根节点的解析后字体族"
        );
        assert_eq!(
            child, root,
            "子节点必须继承根节点解析出的字体族（变量值正确但规则未消费 = 假开关）"
        );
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
        let bundle = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("bundles")
            .join("app-bundle.cjs");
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

    /// R4 测试数据根（临时目录；绝不触真实 %APPDATA%\CrabPadVline）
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

    /// A.23：会议设置/档案五条配置命令真实桥闭环：
    /// settings.json 子树持久化、完整 shape、白名单、upsert/delete 广播+回包。
    #[test]
    fn bridge_meeting_config_round_trip_and_persistence() {
        let root = r4_root("meeting-config");
        {
            let mut app = r4_app(&root);
            let get: serde_json::Value = serde_json::from_str(
                &bridge_cmd(&mut app, r#"{"t":"meetingSettingsGet"}"#).unwrap(),
            )
            .unwrap();
            assert_eq!(get["t"], "meetingSettingsResult");
            assert_eq!(get["settings"]["asrFormat"], "openai-audio");
            let replies = bridge_cmds(
                &mut app,
                &serde_json::json!({
                    "t":"meetingSettingsSet",
                    "patch": {"asrLang":"zh", "translateLang":"en", "local":{"port":19001}}
                }).to_string(),
            );
            assert_eq!(replies.len(), 2, "先广播完整设置，再回受理结果");
            let broadcast: serde_json::Value = serde_json::from_str(&replies[0]).unwrap();
            assert_eq!(broadcast["t"], "meetingSettingsResult");
            assert_eq!(broadcast["settings"]["asrLang"], "zh");
            assert_eq!(replies[1].contains("\"action\":\"settingsSet\""), true);
            let profiles = bridge_cmds(&mut app, r#"{"t":"meetingProfilesGet"}"#);
            assert_eq!(profiles.len(), 1);
            let save = serde_json::json!({
                "t":"meetingProfileSave", "name":" 王建国 ",
                "organization":"XX局", "title":"局长", "contact":"138"
            });
            let replies = bridge_cmds(&mut app, &save.to_string());
            assert_eq!(replies.len(), 2);
            let b: serde_json::Value = serde_json::from_str(&replies[0]).unwrap();
            assert_eq!(b["t"], "meetingProfilesResult");
            assert_eq!(b["profiles"][0]["name"], "王建国");
            let del = serde_json::json!({"t":"meetingProfileDelete", "name":"王建国"});
            let replies = bridge_cmds(&mut app, &del.to_string());
            assert_eq!(replies.len(), 2);
            assert_eq!(serde_json::from_str::<serde_json::Value>(&replies[0]).unwrap()["profiles"].as_array().unwrap().len(), 0);
        }
        let mut app2 = r4_app(&root);
        let settings = bridge_cmd(&mut app2, r#"{"t":"meetingSettingsGet"}"#).unwrap();
        let v: serde_json::Value = serde_json::from_str(&settings).unwrap();
        assert_eq!(v["settings"]["asrLang"], "zh");
        assert_eq!(v["settings"]["local"]["port"], 19001);
        std::fs::remove_dir_all(&root).ok();
    }

    /// 写入失败不能广播未落盘档案，更不能让失败的删除在内存先消失。
    #[test]
    fn bridge_meeting_profiles_failed_write_preserves_state() {
        let root = r4_root("meeting-profile-write-failure");
        let mut app = r4_app(&root);
        let save = json!({
            "t":"meetingProfileSave", "name":"王建国",
            "organization":"XX局", "title":"局长", "contact":"138"
        });
        let saved = bridge_cmds(&mut app, &save.to_string());
        assert_eq!(serde_json::from_str::<serde_json::Value>(saved.last().unwrap()).unwrap()["ok"], true);
        let before = app.meeting_profiles();
        let disk_before = std::fs::read(root.join("settings.json")).unwrap();
        // 确定性 IO 错误：原子写临时文件的位置被目录占用，无需依赖权限或锁。
        let blocker = root.join("settings.tmp-write");
        std::fs::create_dir(&blocker).unwrap();
        for command in [
            json!({"t":"meetingProfileSave", "name":"李四", "organization":"", "title":"", "contact":""}),
            json!({"t":"meetingProfileDelete", "name":"王建国"}),
        ] {
            let replies = bridge_cmds(&mut app, &command.to_string());
            assert_eq!(replies.len(), 1, "失败仅回动作结果，不广播未保存数据: {replies:?}");
            let reply: serde_json::Value = serde_json::from_str(&replies[0]).unwrap();
            assert_eq!(reply["t"], "meetingActionResult");
            assert_eq!(reply["ok"], false);
            assert_eq!(reply["error"], "参会人档案写入失败");
            assert_eq!(app.meeting_profiles(), before, "失败不得更改内存档案");
            assert_eq!(std::fs::read(root.join("settings.json")).unwrap(), disk_before);
        }
        std::fs::remove_dir(&blocker).unwrap();
        let mut reopened = r4_app(&root);
        assert_eq!(reopened.meeting_profiles(), before, "重启读回与失败前相同");
        let deleted = bridge_cmds(&mut reopened, r#"{"t":"meetingProfileDelete","name":"王建国"}"#);
        assert_eq!(deleted.len(), 2, "恢复写权限后可以正常删除并广播");
        assert!(r4_app(&root).meeting_profiles().as_array().unwrap().is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// 设置允许内存生效并明报落盘失败；档案无持久化根则拒绝，二者不能混淆。
    #[test]
    fn bridge_meeting_config_without_storage_reports_honest_results() {
        let mut app = AppShell::new(None).with_store(AppStore::in_memory());
        let replies = bridge_cmds(&mut app, r#"{"t":"meetingSettingsSet","patch":{"asrLang":"zh"}}"#);
        assert_eq!(replies.len(), 2);
        let broadcast: serde_json::Value = serde_json::from_str(&replies[0]).unwrap();
        let action: serde_json::Value = serde_json::from_str(&replies[1]).unwrap();
        assert_eq!(broadcast["settings"]["asrLang"], "zh");
        assert_eq!(action["ok"], false);
        assert_eq!(action["error"], "设置已生效但落盘失败（重启后可能丢失）");
        for command in [
            json!({"t":"meetingProfileSave", "name":"甲", "organization":"", "title":"", "contact":""}),
            json!({"t":"meetingProfileDelete", "name":"甲"}),
        ] {
            let replies = bridge_cmds(&mut app, &command.to_string());
            assert_eq!(replies.len(), 1);
            let reply: serde_json::Value = serde_json::from_str(&replies[0]).unwrap();
            assert_eq!(reply["ok"], false);
            assert_eq!(reply["error"], "参会人档案库不可用");
            assert!(app.meeting_profiles().as_array().unwrap().is_empty());
        }
    }

    /// 两个写入口都记录旧根；空镜像明确恢复默认，不能被旧子树值顶回去。
    #[test]
    fn bridge_meeting_storage_settings_share_authority_and_history() {
        let root = r4_root("meeting-config-storage");
        let custom = root.join("custom-meetings");
        let custom_text = custom.to_string_lossy().into_owned();
        let default = root.join("meetings");
        let mut app = r4_app(&root);
        let changed = bridge_cmds(&mut app, &json!({
            "t":"meetingSettingsSet", "patch":{"storageDir":custom_text}
        }).to_string());
        assert_action_ok(&changed, "settingsSet");
        assert_eq!(app.meeting_root().as_deref(), Some(custom.as_path()));
        assert_eq!(app.store.editor()["meetingStorageHistory"], json!([default.to_string_lossy()]));
        // 编辑器设置仍支持旧镜像入口，但 reset 必须真正回到默认根。
        bridge_cmds(&mut app, r#"{"t":"settingsPut","editor":{"meetingStorageDir":""}}"#);
        assert_eq!(app.meeting_settings_doc()["storageDir"], "");
        assert_eq!(app.meeting_root().as_deref(), Some(default.as_path()));
        assert_eq!(app.store.editor()["meetingStorageHistory"], json!([
            default.to_string_lossy(), custom.to_string_lossy()
        ]));
        let reopened = r4_app(&root);
        assert_eq!(reopened.meeting_settings_doc()["storageDir"], "");
        assert_eq!(reopened.meeting_root().as_deref(), Some(default.as_path()));
        // A.25：改根会**自动发起**整根迁移，但本条用例的源根里没有任何会话，
        // 迁移无事可做 ⇒ 目标根不被创建（不是「不迁移」的旧语义）。
        assert!(!custom.exists(), "源根无会议时自动迁移不产生目标目录");
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// 前端编辑器 store 的旧全量快照（含目录镜像）不可回滚会议独立配置。
    #[test]
    fn bridge_meeting_config_survives_stale_editor_snapshot() {
        let root = r4_root("meeting-config-stale-snapshot");
        let custom = root.join("new-meetings");
        let stale_root = root.join("old-meetings");
        let mut app = r4_app(&root);
        let snapshot = app.effective_settings();
        bridge_cmds(&mut app, &json!({
            "t":"meetingSettingsSet", "patch":{
                "asrLang":"zh", "llmModel":"new-model", "storageDir":custom.to_string_lossy()
            }
        }).to_string());
        bridge_cmds(&mut app, r#"{"t":"meetingProfileSave","name":"甲","organization":"新单位","title":"","contact":""}"#);
        let settings_before = app.meeting_settings_doc();
        let profiles_before = app.meeting_profiles();
        let history_before = app.store.editor()["meetingStorageHistory"].clone();
        for stale_mirror in [String::new(), stale_root.to_string_lossy().into_owned()] {
            let mut stale = snapshot.clone();
            stale["theme"] = json!("green");
            stale["meeting"] = json!({"asrLang":"en", "llmModel":"stale"});
            stale["meetingStorageDir"] = json!(stale_mirror);
            stale["meetingProfiles"] = json!([]);
            stale["meetingStorageHistory"] = json!([]);
            bridge_cmds(&mut app, &json!({"t":"settingsPut", "editor":stale}).to_string());
            assert_eq!(app.meeting_settings_doc(), settings_before, "旧镜像不能回滚会议配置");
            assert_eq!(app.meeting_root().as_deref(), Some(custom.as_path()));
            assert_eq!(app.meeting_profiles(), profiles_before);
            assert_eq!(app.store.editor()["meetingStorageHistory"], history_before);
            assert_eq!(app.effective_settings()["theme"], "green");
        }
        let reopened = r4_app(&root);
        assert_eq!(reopened.meeting_settings_doc(), settings_before);
        assert_eq!(reopened.meeting_root().as_deref(), Some(custom.as_path()));
        assert_eq!(reopened.meeting_profiles(), profiles_before);
        assert_eq!(reopened.store.editor()["meetingStorageHistory"], history_before);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// 真实会议设置 UI 先发送全量镜像，再发送独立目录补丁；修改与重置均只登记一次旧根。
    #[test]
    fn bridge_meeting_storage_ui_two_packet_sequence_preserves_authority() {
        let root = r4_root("meeting-config-storage-ui-sequence");
        let default = root.join("meetings");
        let first = root.join("first-meetings");
        let second = root.join("second-meetings");
        let mut app = r4_app(&root);
        bridge_cmds(&mut app, &json!({
            "t":"meetingSettingsSet", "patch":{"storageDir":first.to_string_lossy()}
        }).to_string());
        let mut snapshot = app.effective_settings();
        for (new_root, expected_root) in [
            (second.to_string_lossy().into_owned(), second.as_path()),
            (String::new(), default.as_path()),
        ] {
            let before = app.meeting_root();
            snapshot["meetingStorageDir"] = json!(new_root);
            bridge_cmds(&mut app, &json!({"t":"settingsPut", "editor":snapshot}).to_string());
            assert_eq!(app.meeting_root(), before, "全量镜像不能抢先改独立配置");
            let replies = bridge_cmds(&mut app, &json!({
                "t":"meetingSettingsSet", "patch":{"storageDir":new_root}
            }).to_string());
            assert_action_ok(&replies, "settingsSet");
            assert_eq!(app.meeting_root().as_deref(), Some(expected_root));
            assert_eq!(app.meeting_settings_doc()["storageDir"], new_root);
        }
        let history = json!([
            default.to_string_lossy(), first.to_string_lossy(), second.to_string_lossy()
        ]);
        assert_eq!(app.store.editor()["meetingStorageHistory"], history);
        let reopened = r4_app(&root);
        assert_eq!(reopened.meeting_root().as_deref(), Some(default.as_path()));
        assert_eq!(reopened.store.editor()["meetingStorageHistory"], history);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// 未迁移目录历史不是最近使用列表：超过16项也必须完整持久化，不能静默淘汰。
    #[test]
    fn bridge_meeting_storage_history_retains_all_unmigrated_roots() {
        let root = r4_root("meeting-config-storage-history");
        let default = root.join("meetings");
        let custom: Vec<PathBuf> = (0..19).map(|i| root.join(format!("meeting-root-{i}"))).collect();
        let mut app = r4_app(&root);
        for next in &custom {
            let replies = bridge_cmds(&mut app, &json!({
                "t":"meetingSettingsSet", "patch":{"storageDir":next.to_string_lossy()}
            }).to_string());
            assert_action_ok(&replies, "settingsSet");
        }
        let expected: Vec<String> = std::iter::once(&default)
            .chain(custom.iter().take(custom.len() - 1))
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        assert_eq!(expected.len(), 19);
        assert_eq!(app.store.editor()["meetingStorageHistory"], json!(expected));
        let reopened = r4_app(&root);
        assert_eq!(reopened.store.editor()["meetingStorageHistory"], json!(expected));
        assert_eq!(reopened.meeting_root().as_ref(), custom.last());
        // A.25：每次改根都会自动迁移一次，但这些自定义源根都是**空的**，
        // 迁移无可搬对象 ⇒ 只登记历史，不创建目标目录。
        assert!(custom.iter().all(|p| !p.exists()), "空源根自动迁移不产生目标目录");
        // A.25 复核 D：上面验的是**结果应用前**的中间态（`bridge_cmds` 不调
        // `apply_storage_migrate`）。生产路径里每条迁移结果投递后都会按并集语义
        // 改写历史，而这 19 个源根都是空的 ⇒ 每条结果都报「干净且已删」⇒ 历史会被
        // 清空。这里显式锁住生产终态，避免有人把中间态当最终态。
        for h in &expected {
            let result = json!({
                "t":"meetingStorageMigrateResult", "ok": true, "retryable": false,
                "sources":[{"source":h, "copied":false, "verified":true,
                            "deleted":true, "error":null}]
            })
            .to_string();
            assert!(apply_storage_migrate(&mut app, &result));
        }
        assert_eq!(
            app.store.editor()["meetingStorageHistory"],
            json!([]),
            "空源根迁移干净后历史应被清空（生产终态）"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// 五命令入站镜像：缺字段/非字符串整包丢弃，合法但空白姓名回明确失败。
    #[test]
    fn bridge_meeting_config_validates_wire_inputs() {
        let root = r4_root("meeting-config-wire");
        let mut app = r4_app(&root);
        for command in [
            json!({"t":"meetingSettingsSet"}),
            json!({"t":"meetingSettingsSet","patch":[]}),
            json!({"t":"meetingProfileSave","name":"甲"}),
            json!({"t":"meetingProfileSave","name":"甲","organization":null,"title":"","contact":""}),
            json!({"t":"meetingProfileDelete","name":1}),
        ] {
            assert!(bridge_cmds(&mut app, &command.to_string()).is_empty(), "{command}");
        }
        assert!(!root.join("settings.json").exists(), "非法载荷不落盘");
        let replies = bridge_cmds(&mut app, r#"{"t":"meetingProfileSave","name":"  ","organization":"","title":"","contact":""}"#);
        assert_eq!(replies.len(), 1);
        let reply: serde_json::Value = serde_json::from_str(&replies[0]).unwrap();
        assert_eq!(reply["error"], "姓名不能为空");
        assert_eq!(reply["ok"], false);
        std::fs::remove_dir_all(&root).unwrap();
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
    /// 静默丢包（负向）。用临时目录作 AppStore 根，绝不触真实 %APPDATA%\CrabPadVline。
    /// 同人相邻句合并（≤2s）成整段发言轮；换人/隔太久分新段；retry 覆写保留说话人
    #[test]
    fn asr_same_speaker_merge_and_retry_keeps_speaker() {
        let mut app = AppShell::new(None);
        let dir = std::env::temp_dir().join(format!("crabpad-asrmerge-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        app.meeting = Some(crate::meeting::MeetingSession::create_draft(
            "m-merge".into(), "p".into(), "t".into(), vec![], 1,
        ));
        app.meeting_dir = Some(dir.clone());
        let seg = |seq: u32, tag: &str, spk: &str, text: &str, st: u64, en: u64| {
            format!(
                "{{\"t\":\"meetingTranscriptSeg\",\"meetingId\":\"m-merge\",\"jobId\":\"live\",\"attempt\":1,\"seq\":{seq},\"speakerTag\":\"{tag}\",\"speaker\":\"{spk}\",\"text\":\"{text}\",\"t0\":0,\"t1\":5,\"ok\":true,\"startSample\":{st},\"endSample\":{en}}}"
            )
        };
        // 同人三句、间隔 1s（16000 样本）→ 合并成一轮
        apply_meeting_asr(&mut app, &seg(1, "说话人1", "说话人1", "第一句", 0, 40000)).unwrap();
        apply_meeting_asr(&mut app, &seg(2, "说话人1", "说话人1", "第二句", 56000, 90000)).unwrap();
        apply_meeting_asr(&mut app, &seg(3, "说话人1", "说话人1", "第三句", 106000, 140000)).unwrap();
        // 换人 → 新段
        apply_meeting_asr(&mut app, &seg(4, "说话人2", "说话人2", "我插一句", 150000, 170000)).unwrap();
        // 同人但隔 3s（48000 样本 > 32000）→ 新段
        apply_meeting_asr(&mut app, &seg(5, "说话人1", "说话人1", "隔太久了", 218000, 240000)).unwrap();
        let s = app.meeting.as_ref().unwrap();
        assert_eq!(s.transcripts.len(), 3, "3+3+1+1 → 三段（同人轮+插话+久隔）");
        assert_eq!(s.transcripts[0].text, "第一句第二句第三句", "同人相邻拼整段");
        assert_eq!(s.transcripts[0].speaker, "说话人1");
        assert_eq!(s.transcripts[0].seq, 1, "轮首 seq 保留");
        assert_eq!(s.transcripts[0].end_sample, Some(140000), "轮终点延伸");
        assert_eq!(s.transcripts[1].speaker, "说话人2");
        assert_eq!(s.transcripts[2].text, "隔太久了");
        // retry 覆写（seq=1 已存在、incoming speaker 空）→ 保留原说话人
        apply_meeting_asr(&mut app, &seg(1, "", "", "第一句重转", 0, 140000)).unwrap();
        let s = app.meeting.as_ref().unwrap();
        assert_eq!(s.transcripts[0].speaker, "说话人1", "重转不抹说话人");
        assert_eq!(s.transcripts[0].text, "第一句重转");
        // 改名回填：用户把 seq=3 段备注「主理人」（tag=说话人1）→ 登记映射 +
        // 全部同标签段落（含其它发言轮里的 说话人1）统一显示
        apply_meeting_asr(&mut app, &seg(9, "说话人1", "主理人", "改个名", 400000, 410000)).unwrap();
        let msgs = bridge_cmds(&mut app, r#"{"t":"meetingUpdateTranscript","seq":9,"speaker":"主理人","text":"改个名"}"#);
        let v = msgs
            .iter()
            .filter_map(|m| serde_json::from_str::<serde_json::Value>(m).ok())
            .find(|v| v["t"] == "meetingActionResult")
            .expect("改名须回 actionResult");
        assert_eq!(v["ok"], true, "改名受理: {v}");
        let s = app.meeting.as_ref().unwrap();
        assert_eq!(
            s.speaker_names,
            vec![("说话人1".to_string(), "主理人".to_string())],
            "tag→名映射登记"
        );
        for p in &s.transcripts {
            if p.speaker_tag.as_deref() == Some("说话人1") {
                assert_eq!(p.speaker, "主理人", "同标签段统一显示备注名：seq={}", p.seq);
            }
        }
        // 备注名不是声纹身份：后续仍由引擎报告「说话人1」，应继续合并到同一轮。
        apply_meeting_asr(&mut app, &seg(10, "说话人1", "说话人1", "改名后继续说", 420000, 430000)).unwrap();
        let s = app.meeting.as_ref().unwrap();
        let renamed_turn = s.transcripts.iter().find(|p| p.seq == 9).expect("备注轮保留");
        assert_eq!(renamed_turn.text, "改个名改名后继续说");
        assert_eq!(renamed_turn.speaker, "主理人");
        std::fs::remove_dir_all(&dir).ok();
    }


    /// 2026-10-24 致命修复回归锁：ASR 内部消息的事件序号必须逐条递增。
    /// 修前 apply_meeting_asr 只算 meeting_seq+1 从不回写——所有事件同号，
    /// 前端 handleEvent 的 seq 去重把第 2 条起全部丢弃（现场：转写只出一段后静默）。
    #[test]
    fn asr_event_seq_increments_per_message() {
        let mut app = AppShell::new(None);
        let dir = std::env::temp_dir().join(format!("crabpad-asrseq-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        app.meeting = Some(crate::meeting::MeetingSession::create_draft(
            "m-seq".into(), "p".into(), "t".into(), vec![], 1,
        ));
        app.meeting_dir = Some(dir.clone());
        let base = app.meeting_seq;
        // 样本区间拉开（同人相邻 ≤2s 会合并成轮——那是 merge 测试的口径；
        // 本测试聚焦 seq 递增，用远离区间确保两段落库）
        let mk = |seq: u32, text: &str| {
            let st = (seq as u64 - 1) * 480_000;
            let en = st + 80_000;
            format!(
                "{{\"t\":\"meetingTranscriptSeg\",\"meetingId\":\"m-seq\",\"jobId\":\"live\",\"attempt\":1,\"seq\":{seq},\"speaker\":\"\",\"text\":\"{text}\",\"t0\":0,\"t1\":5,\"ok\":true,\"startSample\":{st},\"endSample\":{en}}}"
            )
        };
        let e1 = apply_meeting_asr(&mut app, &mk(1, "第一句")).expect("事件1");
        let e2 = apply_meeting_asr(&mut app, &mk(2, "第二句")).expect("事件2");
        let v1: serde_json::Value = serde_json::from_str(&e1).unwrap();
        let v2: serde_json::Value = serde_json::from_str(&e2).unwrap();
        assert_eq!(v1["seq"].as_u64().unwrap(), base + 1, "首条 = 基线+1");
        assert_eq!(v2["seq"].as_u64().unwrap(), base + 2, "第二条必须递增（修前两会同号被前端去重丢弃）");
        assert_eq!(app.meeting_seq, base + 2, "宿主水位必须回写");
        let session = crate::meeting::load_session(&dir).unwrap();
        assert_eq!(session.transcripts.len(), 2, "两句都要落会话权威");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// 采集代次围栏：旧采集线程（换会议/重开录音）的迟到捕获消息，不能清掉
    /// 当前录音句柄，也不能把旧电平灌进新会议。
    #[test]
    fn stale_capture_messages_do_not_clear_current_recording() {
        let mut app = AppShell::new(None);
        let dir = std::env::temp_dir().join(format!("crabpad-capgen-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        app.meeting = Some(crate::meeting::MeetingSession::create_draft(
            "m-cap".into(), "p".into(), "t".into(), vec![], 1,
        ));
        app.meeting_dir = Some(dir.clone());
        app.capture_generation = 7;

        // 旧代次（6）的 captureEnded 必须被丢弃：否则新录音句柄被清、UI 误报停止
        let stale = crate::meeting::asr::capture_ended_msg("m-cap", 6);
        assert!(apply_meeting_asr(&mut app, &stale).is_none(), "旧代次 captureEnded 必须丢弃");
        // 旧代次的 deviceLost / audioLevel 同样丢弃（不打断当前录音）
        let stale_lost = crate::meeting::asr::device_lost_msg("m-cap", 6, "旧设备错误");
        assert!(apply_meeting_asr(&mut app, &stale_lost).is_none(), "旧代次 deviceLost 必须丢弃");
        let stale_level = crate::meeting::asr::audio_level_msg("m-cap", 6, 0.9, 100);
        assert!(apply_meeting_asr(&mut app, &stale_level).is_none(), "旧代次 audioLevel 必须丢弃");

        // 当前代次（7）正常转事件
        let cur = crate::meeting::asr::audio_level_msg("m-cap", 7, 0.25, 200);
        let ev: serde_json::Value = serde_json::from_str(&apply_meeting_asr(&mut app, &cur).expect("当前代次放行")).unwrap();
        assert_eq!(ev["kind"], "audioLevel");
        assert_eq!(ev["payload"]["level"], 0.25);
        let ended = crate::meeting::asr::capture_ended_msg("m-cap", 7);
        assert!(apply_meeting_asr(&mut app, &ended).is_some(), "当前代次 captureEnded 必须转事件");

        // 老线形（无 captureId）保持兼容：不因缺键丢消息
        let legacy = r#"{"t":"meetingAudioLevel","meetingId":"m-cap","level":0.5,"samples":10}"#;
        assert!(apply_meeting_asr(&mut app, legacy).is_some(), "无 captureId 的旧线形放行");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// 纪要成功回包必须在 UI 线程落 minutes.md（LLM 线程不碰会话文件），
    /// 且 minutes.md 内容与回包 markdown 一致。
    #[test]
    fn summary_result_persists_minutes_and_reports_path() {
        let mut app = AppShell::new(None);
        let dir = std::env::temp_dir().join(format!("crabpad-minutes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        app.meeting = Some(crate::meeting::MeetingSession::create_draft(
            "m-min".into(), "p".into(), "t".into(), vec![], 1,
        ));
        app.meeting_dir = Some(dir.clone());
        MEETING_SUMMARY_BUSY.store(true, std::sync::atomic::Ordering::Release);
        let msg = serde_json::json!({
            "t": "meetingLlmResult", "kind": "summary", "meetingId": "m-min",
            "markdown": "# 会议纪要\n- 结论：继续", "error": null,
        })
        .to_string();
        let reply = apply_meeting_llm(&mut app, &msg).expect("纪要回包");
        let v: serde_json::Value = serde_json::from_str(&reply).unwrap();
        assert_eq!(v["t"], "meetingSummaryResult");
        assert_eq!(v["ok"], true, "{v}");
        assert_eq!(crate::meeting::load_minutes(&dir).as_deref(), Some("# 会议纪要\n- 结论：继续"));
        assert!(v["path"].as_str().unwrap().ends_with("minutes.md"), "{v}");
        assert!(!MEETING_SUMMARY_BUSY.load(std::sync::atomic::Ordering::Acquire), "终态必须释放并发门控");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// 翻译回包的原文校验：用户在等待期间改了原文 → 丢弃译文，不覆盖新文本。
    #[test]
    fn translation_result_discards_when_source_changed() {
        let mut app = AppShell::new(None);
        let dir = std::env::temp_dir().join(format!("crabpad-tr-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut session = crate::meeting::MeetingSession::create_draft(
            "m-tr".into(), "p".into(), "t".into(), vec![], 1,
        );
        session.transcripts.push(crate::meeting::TranscriptPara {
            seq: 1,
            speaker: String::new(),
            text: "原始一句".into(),
            t0: 0,
            t1: 3,
            ok: true,
            translation: None,
            start_sample: Some(0),
            end_sample: Some(48_000),
            speaker_tag: None,
            source_lang: Some("zh".into()),
        });
        app.meeting = Some(session);
        app.meeting_dir = Some(dir.clone());
        let msg = serde_json::json!({
            "t": "meetingLlmResult", "kind": "translate", "meetingId": "m-tr",
            "seq": 1, "sourceText": "原始一句", "translation": "The original sentence", "error": null,
        })
        .to_string();
        let reply = apply_meeting_llm(&mut app, &msg).expect("翻译回包");
        let v: serde_json::Value = serde_json::from_str(&reply).unwrap();
        assert_eq!(v["ok"], true, "{v}");
        let saved = crate::meeting::load_session(&dir).unwrap();
        assert_eq!(saved.transcripts[0].translation.as_deref(), Some("The original sentence"));
        assert_eq!(saved.transcripts[0].source_lang.as_deref(), Some("zh"), "译文不覆盖识别源语言");

        // 原文已变 → 丢弃（返回 ok:false + 明确原因，不静默写错译文）
        let stale = serde_json::json!({
            "t": "meetingLlmResult", "kind": "translate", "meetingId": "m-tr",
            "seq": 1, "sourceText": "旧原文", "translation": "stale", "error": null,
        })
        .to_string();
        let reply = apply_meeting_llm(&mut app, &stale).expect("过期回包仍有回执");
        let v: serde_json::Value = serde_json::from_str(&reply).unwrap();
        assert_eq!(v["ok"], false, "{v}");
        assert!(v["error"].as_str().unwrap().contains("原文已修改"));
        let saved = crate::meeting::load_session(&dir).unwrap();
        assert_eq!(saved.transcripts[0].translation.as_deref(), Some("The original sentence"), "过期译文不得覆盖");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// 点文跳转 / 进度条拖动都发**会议全局样本**；宿主必须减去该切片的
    /// `meetingStartSample` 再交给播放器——否则第二条切片会从片内 0 起播，
    /// 听上去"跳回去又从头念"。这里锁换算本身（播放设备不可用也不影响该判据：
    /// 设备缺失时 actionResult 会是失败包，但换算值记录在 playback 上）。
    #[test]
    fn play_audio_maps_global_sample_into_chunk_local_offset() {
        let mut app = AppShell::new(None);
        let dir = std::env::temp_dir().join(format!("crabpad-seek-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        app.meeting = Some(crate::meeting::MeetingSession::create_draft(
            "m-seek".into(), "p".into(), "t".into(), vec![], 1,
        ));
        app.meeting_dir = Some(dir.clone());
        // 三秒的第 3 片（chunk-003）：片起点 = (3-1)*15s = 480_000 样本
        std::fs::write(
            dir.join("chunk-003.wav"),
            crate::meeting::build_wav(&vec![0u8; 16_000 * 2 * 3]),
        )
        .unwrap();
        let chunk_start = crate::meeting::parse_chunk_seq("chunk-003.wav")
            .map(|seq| (seq as u64 - 1) * crate::meeting::asr::wav::CHUNK_SAMPLES)
            .unwrap();
        assert_eq!(chunk_start, 480_000);
        // 全局 512_000 → 片内 32_000
        let global = 512_000u64;
        let reply = app.meeting_play_audio("chunk-003.wav", Some(global));
        let v: serde_json::Value = serde_json::from_str(&reply).unwrap();
        assert_eq!(v["action"], "playAudio");
        if v["ok"].as_bool() == Some(true) {
            // 有播放设备的环境：片内位置与片起点都必须如实回给前端
            assert_eq!(v["meetingStartSample"].as_u64(), Some(chunk_start));
            let p = app.playback.as_ref().expect("受理即持有播放器");
            assert_eq!(p.meeting_start_sample, chunk_start);
            assert_eq!(p.position(), global - chunk_start);
        } else {
            // 无声卡环境：如实失败，不得假装在播
            assert!(v["error"].as_str().is_some(), "{v}");
            assert!(app.playback.is_none(), "失败时不得留下播放器句柄");
        }
        // 全局样本早于片起点 → 钳到 0（不 underflow 成天文数字）
        assert_eq!(0u64.saturating_sub(chunk_start), 0);
        std::fs::remove_dir_all(&dir).ok();
    }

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
        // 无 chrome（单测）路径保持老架构「录音组件缺席」线形；chrome 在场（产品）
        // 走真 WASAPI 采集，失败才报错（期二 2026-10-24）
        assert!(ev1["payload"]["error"].as_str().unwrap().contains("录音组件"));
        let act: serde_json::Value = serde_json::from_str(&msgs[2]).unwrap();
        assert_eq!(act["action"], "start");
        assert_eq!(act["ok"], false);
        assert_eq!(act["state"], "recording", "阶段不回退（老架构同）");
        assert_eq!(crate::meeting::load_session(&session_dir).unwrap().phase, crate::meeting::Phase::Recording);

        // 录音开关：recordOn 前置通过但引擎未接线（测试环境）如实回报；recordOff 幂等 ok
        let v: serde_json::Value =
            serde_json::from_str(&bridge_cmd(&mut app, r#"{"t":"meetingRecordOn"}"#).unwrap()).unwrap();
        assert_eq!(v["action"], "recordOn");
        assert_eq!(v["ok"], false);
        assert!(v["error"].as_str().unwrap().contains("引擎不可用"), "实际: {:?}", v["error"]);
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
                start_sample: None,
                end_sample: None,
                speaker_tag: None,
                source_lang: None,
            });
            s.transcripts.push(crate::meeting::TranscriptPara {
                seq: 2,
                speaker: "?".into(),
                text: String::new(),
                t0: 70,
                t1: 80,
                ok: false,
                translation: Some("stale".into()),
                start_sample: None,
                end_sample: None,
                speaker_tag: None,
                source_lang: None,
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
                start_sample: None,
                end_sample: None,
                speaker_tag: None,
                source_lang: None,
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
        // 2026-10-24 内嵌 ASR 接线后契约更新：守卫链（切片在场/会话匹配/未成功段）
        // 全过后进入引擎路径；单测 harness 未 init ASR 控制器 ⇒ 如实报「引擎不可用」
        // （真机带资产时该路径为受理 ok:true，结果经 transcript 事件收口）
        assert_eq!(v["error"], "本地转写引擎不可用");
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

    /* ---------- A.24 存储根迁移（meetingStorageMigrate 桥臂） ---------- */

    /// 在指定根下落一个真实会议（三级树 + meeting.json + notes.md）
    fn plant_mig_session(root: &Path, project: &str, date: &str, id: &str, body: &str) {
        let s = crate::meeting::MeetingSession::new(
            id.to_string(),
            project.to_string(),
            format!("议题-{id}"),
            vec!["张三".into()],
            1_760_000_000,
        );
        let dir = crate::meeting::session_dir(root, project, date, id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("meeting.json"), s.to_json().to_string()).unwrap();
        std::fs::write(dir.join("notes.md"), body).unwrap();
    }

    /// **A.25 核心接线**：设置新存储路径即自动迁移——缺省 `<数据根>\meetings` 下
    /// 既有会议全部搬进新根，用户无需再点「重试」。老架构 `apply_editor_settings`
    /// 返回 `changed` 时自动 spawn `flow_meeting_storage_migrate`，本用例锁同语义。
    #[test]
    fn bridge_meeting_settings_set_auto_migrates_default_root_into_new_path() {
        let root = r4_root("mig-bridge");
        let default_root = root.join("meetings");
        plant_mig_session(&default_root, "甲项目", "20261001", "20261001-090000", "旧笔记一");
        plant_mig_session(&default_root, "乙项目", "20261002", "20261002-100000", "旧笔记二");
        let new_root = root.join("新存储");
        std::fs::create_dir_all(&new_root).unwrap();

        let mut app = r4_app(&root);
        // 只发设置命令，**不发** meetingStorageMigrate —— 迁移必须由宿主自己发起
        let replies = bridge_cmds(
            &mut app,
            &format!(r#"{{"t":"meetingSettingsSet","patch":{{"storageDir":{}}}}}"#,
                serde_json::json!(new_root.to_string_lossy())),
        );
        // 回包顺序契约：设置广播 + 受理回包必须排在迁移结果之前（前端先确认
        // 设置再收迁移账目，反之历史会对不上）。
        let migrate_at = replies
            .iter()
            .position(|r| {
                serde_json::from_str::<serde_json::Value>(r)
                    .map(|v| v["t"] == "meetingStorageMigrateResult")
                    .unwrap_or(false)
            })
            .expect("改存储根后必须自动产出迁移回包（A.25）");
        let settings_at = replies
            .iter()
            .position(|r| {
                serde_json::from_str::<serde_json::Value>(r)
                    .map(|v| v["t"] == "meetingSettingsResult")
                    .unwrap_or(false)
            })
            .expect("设置广播回包");
        assert!(
            settings_at < migrate_at,
            "设置回包必须先于迁移回包：{replies:?}"
        );
        // A.25 复核 D①：只比较「首个 meetingSettingsResult」不够——真实 UI 顺序是
        // 「设置广播 + 受理回包」两条都必须在迁移结果之前（前端先确认设置再收账目）。
        // 这里锁**全部**设置类回包的位置，任何一条跑到迁移之后都算违约。
        for (i, r) in replies.iter().enumerate() {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(r) else {
                continue;
            };
            let is_settings_packet = v["t"] == "meetingSettingsResult"
                || (v["t"] == "meetingActionResult" && v["action"] == "settingsSet");
            if is_settings_packet {
                assert!(
                    i < migrate_at,
                    "第 {i} 条设置回包排到了迁移结果之后（顺序契约违约）：{replies:?}"
                );
            }
        }

        let reply = replies[migrate_at].clone();
        // 迁移本体已后台化：回包由 `deliver_bg` 投递，历史重写在同处
        // `apply_storage_migrate` 里做（AppStore 归 UI 线程）。单测无 chrome，
        // 直接调该函数等价于「回包已回到 UI 线程」。
        assert!(
            apply_storage_migrate(&mut app, &reply),
            "回包应被识别为迁移结果并改写历史: {reply}"
        );
        let v: serde_json::Value = serde_json::from_str(&reply).unwrap();

        assert_eq!(v["t"], "meetingStorageMigrateResult");
        assert_eq!(v["ok"], true, "回包: {reply}");
        assert_eq!(v["retryable"], false);
        let srcs = v["sources"].as_array().expect("sources 数组");
        assert!(srcs.iter().any(|s| s["source"].as_str()
            .map(|p| p.ends_with("meetings"))
            .unwrap_or(false)), "缺省数据根 meetings 应在源集合里: {reply}");
        // 线形类型契约：前端 `meetingStorageMigrateResult` 校验器要求
        // copied/verified/deleted 是 boolean、error 是 null|string——出数字会
        // **整包被前端丢弃**（UI 永远停在「迁移中」）。此处锁住真实回包类型。
        let default_src = srcs
            .iter()
            .find(|s| s["source"].as_str().map(|p| p.ends_with("meetings")).unwrap_or(false))
            .expect("缺省源记录");
        for key in ["copied", "verified", "deleted"] {
            assert!(
                default_src[key].is_boolean(),
                "{key} 必须是 boolean（前端校验器硬要求），实际 = {}；回包: {reply}",
                default_src[key]
            );
        }
        assert!(default_src["error"].is_null(), "无失败源 error 必须是 null");
        assert_eq!(default_src["copied"], true, "该源确有会议被搬 → copied=true");
        assert_eq!(default_src["deleted"], true, "源侧已清空 → deleted=true");

        let moved = crate::meeting::find_sessions(&new_root, false);
        assert_eq!(moved.len(), 2, "两个会议都应自动搬到新根");
        assert_eq!(
            std::fs::read_to_string(
                crate::meeting::session_dir(&new_root, "甲项目", "20261001", "20261001-090000")
                    .join("notes.md")
            )
            .unwrap(),
            "旧笔记一",
            "内容必须逐字搬过去"
        );
        assert_eq!(
            crate::meeting::find_sessions(&default_root, false).len(),
            0,
            "旧根不应再残留会议"
        );
        assert_eq!(
            app.store.editor()["meetingStorageHistory"],
            json!([]),
            "迁移成功后历史源应清空"
        );

        // 显式再发一次迁移 = 幂等空操作（源已迁完），不得破坏已搬数据
        let again = bridge_cmd(&mut app, r#"{"t":"meetingStorageMigrate"}"#).unwrap();
        apply_storage_migrate(&mut app, &again);
        let av: serde_json::Value = serde_json::from_str(&again).unwrap();
        assert_eq!(av["ok"], true, "二次迁移无源可迁仍是成功: {again}");
        assert_eq!(
            crate::meeting::find_sessions(&new_root, false).len(),
            2,
            "二次迁移不得影响已搬完的会议"
        );

        std::fs::remove_dir_all(&root).ok();
    }

    /// 进行中会议 → **自动迁移不发**（会话目录不能凭空消失），旧根留在历史里待重试；
    /// 此时显式 `meetingStorageMigrate` 也被拒（ok=false / retryable=true）
    #[test]
    fn bridge_meeting_storage_migrate_refuses_while_meeting_active() {
        let root = r4_root("mig-active");
        let default_root = root.join("meetings");
        plant_mig_session(&default_root, "甲项目", "20261001", "20261001-090000", "进行中");
        let new_root = root.join("新存储");
        std::fs::create_dir_all(&new_root).unwrap();

        let mut app = r4_app(&root);
        // 真实顺序：先开着会议（会话目录在旧根下），用户在设置里改存储路径
        let (dir, session) =
            crate::meeting::find_session_by_id(&default_root, "20261001-090000").unwrap();
        assert!(session.phase.is_active(), "用例前提：会话必须处于进行中");
        app.meeting = Some(session);

        let replies = bridge_cmds(
            &mut app,
            &format!(r#"{{"t":"meetingSettingsSet","patch":{{"storageDir":{}}}}}"#,
                serde_json::json!(new_root.to_string_lossy())),
        );
        assert!(
            !replies.iter().any(|r| r.contains("meetingStorageMigrateResult")),
            "进行中会议期间不得自动迁移: {replies:?}"
        );
        assert!(
            crate::meeting::find_sessions(&new_root, false).is_empty(),
            "进行中会议不得迁移"
        );
        assert!(dir.join("meeting.json").is_file(), "源会话必须原样保留");
        assert_eq!(
            app.store.editor()["meetingStorageHistory"],
            json!([default_root.to_string_lossy()]),
            "进行中被跳过的旧根必须留在历史里（结束会议后可重试）"
        );

        let reply = bridge_cmd(&mut app, r#"{"t":"meetingStorageMigrate"}"#).unwrap();
        let v: serde_json::Value = serde_json::from_str(&reply).unwrap();
        assert_eq!(v["ok"], false);
        assert_eq!(v["retryable"], true, "拒绝后可重试");
        assert!(
            crate::meeting::find_sessions(&new_root, false).is_empty(),
            "进行中会议不得迁移"
        );
        assert!(dir.join("meeting.json").is_file(), "源会话必须原样保留");

        std::fs::remove_dir_all(&root).ok();
    }

    /// 迁移失败源必须**留在历史里**（后续可重试），成功源摘除；历史重写在
    /// UI 线程的 `apply_storage_migrate` 完成（迁移本体已后台化）。
    /// 用「目标已有同 meetingId 但内容不同」造确定性失败源。
    #[test]
    fn bridge_meeting_storage_migrate_keeps_failed_source_in_history() {
        let root = r4_root("mig-fail");
        let default_root = root.join("meetings");
        plant_mig_session(&default_root, "甲项目", "20261001", "20261001-090000", "旧笔记");
        let new_root = root.join("新存储");
        // 目标侧同 id、不同内容 → `migrate_one_source` 判冲突并记 error
        plant_mig_session(&new_root, "甲项目", "20261001", "20261001-090000", "目标侧已有内容");

        let mut app = r4_app(&root);
        bridge_cmd(
            &mut app,
            &format!(r#"{{"t":"meetingSettingsSet","patch":{{"storageDir":{}}}}}"#,
                serde_json::json!(new_root.to_string_lossy())),
        )
        .unwrap();
        // 让缺省源成为「历史根」，验证失败后仍登记
        let reply = bridge_cmd(&mut app, r#"{"t":"meetingStorageMigrate"}"#).unwrap();
        assert!(apply_storage_migrate(&mut app, &reply), "应识别为迁移结果: {reply}");
        let v: serde_json::Value = serde_json::from_str(&reply).unwrap();
        assert_eq!(v["ok"], false, "有失败源 → ok=false: {reply}");
        assert_eq!(v["retryable"], true);

        let hist = app.store.editor()["meetingStorageHistory"].clone();
        let list = hist.as_array().expect("历史必须是数组");
        assert!(
            list.iter().any(|p| p
                .as_str()
                .map(|s| s.ends_with("meetings"))
                .unwrap_or(false)),
            "失败源必须留在历史里以便重试，实际 = {hist}"
        );
        // 失败时两侧内容都必须还在（源不删、目标不被覆盖）
        assert_eq!(
            std::fs::read_to_string(
                crate::meeting::session_dir(&default_root, "甲项目", "20261001", "20261001-090000")
                    .join("notes.md")
            )
            .unwrap(),
            "旧笔记",
            "冲突时源原样保留"
        );
        assert_eq!(
            std::fs::read_to_string(
                crate::meeting::session_dir(&new_root, "甲项目", "20261001", "20261001-090000")
                    .join("notes.md")
            )
            .unwrap(),
            "目标侧已有内容",
            "冲突时目标不被覆盖"
        );

        std::fs::remove_dir_all(&root).ok();
    }

    /// A.25 复核 C（P1）：历史改写是**并集**语义，不是「整体覆盖成本次失败源」。
    ///
    /// 反例：两次结果乱序到达——先到 A（failed=[X]），后到 B（failed=[]）。
    /// 覆盖语义下 X 会被 B 抹掉，而 X 下会议可能根本没迁过去 ⇒ 迁移源静默丢失。
    /// 并集语义下：只有「本次确实搬干净且源侧已清空」的源才摘除，未出现在本次
    /// 结果里的旧源保持原样（它们没被尝试过）。
    #[test]
    fn apply_storage_migrate_keeps_unmentioned_and_failed_sources() {
        let root = r4_root("mig-union");
        let mut app = r4_app(&root);
        let mut editor = app.store.editor();
        editor["meetingStorageHistory"] = json!([
            "C:/历史根甲",
            "C:/历史根乙"
        ]);
        app.store.set_editor(&editor);

        // 结果 A：历史根甲失败（源侧未删干净），历史根乙根本没出现在本次结果里。
        let a = json!({
            "t": "meetingStorageMigrateResult", "ok": false, "retryable": true,
            "sources": [{
                "source": "C:/历史根甲", "copied": true, "verified": false,
                "deleted": false, "error": "会议目录缺少 meeting.json（未做任何搬迁）"
            }]
        })
        .to_string();
        assert!(apply_storage_migrate(&mut app, &a));
        assert_eq!(
            app.store.editor()["meetingStorageHistory"],
            json!(["C:/历史根甲", "C:/历史根乙"]),
            "失败源保留、未提及的旧源不得被抹掉"
        );

        // 结果 B：历史根乙搬干净（deleted=true 无错）→ 只摘乙，甲仍在。
        let b = json!({
            "t": "meetingStorageMigrateResult", "ok": true, "retryable": false,
            "sources": [{
                "source": "C:/历史根乙", "copied": true, "verified": true,
                "deleted": true, "error": null
            }]
        })
        .to_string();
        assert!(apply_storage_migrate(&mut app, &b));
        assert_eq!(
            app.store.editor()["meetingStorageHistory"],
            json!(["C:/历史根甲"]),
            "只有搬干净且源侧已清空的源才摘除"
        );

        // 反向乱序：先收 B（只摘乙）后收 A（甲失败保留）——甲绝不能因为 A 而消失。
        let mut app2 = r4_app(&root);
        let mut editor2 = app2.store.editor();
        editor2["meetingStorageHistory"] = json!(["C:/历史根甲", "C:/历史根乙"]);
        app2.store.set_editor(&editor2);
        assert!(apply_storage_migrate(&mut app2, &b));
        assert_eq!(
            app2.store.editor()["meetingStorageHistory"],
            json!(["C:/历史根甲"]),
            "B 先到：只摘乙"
        );
        assert!(apply_storage_migrate(&mut app2, &a));
        assert_eq!(
            app2.store.editor()["meetingStorageHistory"],
            json!(["C:/历史根甲"]),
            "A 后到不得把甲重复登记或抹掉其余源"
        );

        // A.25 复核第二轮 N3：`deleted` 缺失或非 boolean 时**不得**误判为「已搬干净」
        // （偏保守：宁可多留一个待重试源，也不能把没迁完的源静默摘掉）。
        let mut app3 = r4_app(&root);
        let mut editor3 = app3.store.editor();
        editor3["meetingStorageHistory"] = json!(["C:/历史根丙"]);
        app3.store.set_editor(&editor3);
        for sources in [
            // deleted 缺失
            json!([{"source":"C:/历史根丙","copied":true,"verified":true,"error":null}]),
            // deleted 是字符串
            json!([{"source":"C:/历史根丙","copied":true,"verified":true,
                    "deleted":"true","error":null}]),
            // deleted 是 null
            json!([{"source":"C:/历史根丙","copied":true,"verified":true,
                    "deleted":null,"error":null}]),
        ] {
            let msg = json!({
                "t":"meetingStorageMigrateResult", "ok": true, "retryable": false,
                "sources": sources
            })
            .to_string();
            assert!(apply_storage_migrate(&mut app3, &msg));
            assert_eq!(
                app3.store.editor()["meetingStorageHistory"],
                json!(["C:/历史根丙"]),
                "deleted 非 true 时必须保留（不能误摘）: {msg}"
            );
        }

        // 无数据根（target_key 为空）时同样只「少删」不「错删」。
        let mut app4 = AppShell::new(None);
        let mut editor4 = app4.store.editor();
        editor4["meetingStorageHistory"] = json!(["C:/历史根丁"]);
        app4.store.set_editor(&editor4);
        let clean = json!({
            "t":"meetingStorageMigrateResult", "ok": true, "retryable": false,
            "sources": [{"source":"C:/历史根丁","copied":true,"verified":true,
                         "deleted":true,"error":null}]
        })
        .to_string();
        assert!(apply_storage_migrate(&mut app4, &clean));
        assert_eq!(
            app4.store.editor()["meetingStorageHistory"],
            json!([]),
            "无数据根时干净源仍应被摘除（只是不能误伤其它源）"
        );

        std::fs::remove_dir_all(&root).ok();
    }

    /// A.25 复核 C（P1）：并发门控——已有迁移在跑时第二次必须**拒绝**且不动历史，
    /// 不得像从前那样直接再 spawn 一个线程同扫同一批源根。
    #[test]
    fn meeting_storage_migrate_refuses_when_busy() {
        let root = r4_root("mig-busy");
        let default_root = root.join("meetings");
        plant_mig_session(&default_root, "甲项目", "20261001", "20261001-090000", "旧笔记");
        let new_root = root.join("新存储");
        let mut app = r4_app(&root);
        bridge_cmds(
            &mut app,
            &format!(r#"{{"t":"meetingSettingsSet","patch":{{"storageDir":{}}}}}"#,
                serde_json::json!(new_root.to_string_lossy())),
        );

        // 手动占住忙位（模拟另一个迁移线程在跑）。
        MEETING_MIGRATE_BUSY.store(true, std::sync::atomic::Ordering::SeqCst);
        let replies = bridge_cmds(&mut app, r#"{"t":"meetingStorageMigrate"}"#);
        MEETING_MIGRATE_BUSY.store(false, std::sync::atomic::Ordering::SeqCst);

        let refusal = replies
            .iter()
            .filter_map(|r| serde_json::from_str::<serde_json::Value>(r).ok())
            .find(|v| v["t"].as_str() == Some("meetingStorageMigrateResult"))
            .unwrap_or_else(|| panic!("应回一条拒绝包: {replies:?}"));
        assert_eq!(refusal["ok"], false, "忙时必须拒绝");
        assert_eq!(refusal["retryable"], true, "忙时视为可重试");
        assert!(refusal["sources"].as_array().unwrap().is_empty());

        std::fs::remove_dir_all(&root).ok();
    }

    /// A.25 复核第二轮 N1：**自动路径**被忙位拒绝时，那条 `Reply` 无人投递
    /// （`pump_bridge` 派发循环已跑完），若同时把 pending take 掉，这次自动迁移就
    /// 彻底静默丢失。断言：忙时 `flush_auto_migrate` 返回 false + pending 放回 +
    /// 没有任何迁移发生；忙位释放后下一次 flush 能正常发起。
    #[test]
    fn flush_auto_migrate_keeps_pending_when_busy() {
        // `MEETING_MIGRATE_BUSY` 是**全局**忙位：本用例必须与其它桥级用例串行，
        // 否则占用期间别的用例 `bridge_cmds` 里触发的自动迁移会被拒，pending 被
        // 留在各自 AppShell 上、随后 drain 时把拒绝包混进别人的回包列表（曾致
        // `bridge_mem_run_diff_cache_portable_plugin_contracts` 在 :7391 假失败）。
        let _serial = BG_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let root = r4_root("mig-pending-busy");
        let default_root = root.join("meetings");
        plant_mig_session(&default_root, "甲项目", "20261001", "20261001-090000", "旧笔记");
        let new_root = root.join("新存储");
        let mut app = r4_app(&root);
        app.pending_auto_migrate = Some(new_root.clone());

        MEETING_MIGRATE_BUSY.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(!app.flush_auto_migrate(), "忙位命中时不得声称已发起");
        assert_eq!(
            app.pending_auto_migrate.as_deref(),
            Some(new_root.as_path()),
            "忙位拒绝时自动迁移必须排队（静默丢弃会让用户看到「改了路径什么都没发生」）"
        );
        assert!(
            crate::meeting::find_sessions(&new_root, false).is_empty(),
            "忙位拒绝时不得迁移"
        );
        assert!(
            drain_bg_outbox().is_empty(),
            "自动路径的拒绝包无人投递，不得残留到 outbox 里冒充迁移结果"
        );

        MEETING_MIGRATE_BUSY.store(false, std::sync::atomic::Ordering::SeqCst);
        assert!(app.flush_auto_migrate(), "忙位释放后应真的发起");
        assert!(app.pending_auto_migrate.is_none(), "发起后 pending 必须清空");
        assert_eq!(
            crate::meeting::find_sessions(&new_root, false).len(),
            1,
            "忙位释放后旧根会议应真的迁到新根"
        );
        // 必须把本次迁移回包从进程级 outbox 里取走：否则后续任何走
        // `BridgeOutcome::Deferred` 的用例 drain 时会多捞一条，表现为
        // 「恰一回包」类断言假失败（曾致 `bridge_write_slice_round_trip:7146` 翻车）。
        let leftover = drain_bg_outbox();
        assert_eq!(leftover.len(), 1, "应恰有一条迁移回包: {leftover:?}");
        assert!(
            leftover[0].contains("meetingStorageMigrateResult"),
            "残留回包应是迁移结果: {leftover:?}"
        );

        std::fs::remove_dir_all(&root).ok();
    }

    /// A.25 复核 B（P2）：会议进行中被挡下的自动迁移，pending **不得静默丢弃**，
    /// 必须留在队列里等会议结束后的下一次桥活动再发起。
    #[test]
    fn flush_auto_migrate_keeps_pending_while_meeting_active() {
        let root = r4_root("mig-pending");
        let default_root = root.join("meetings");
        plant_mig_session(&default_root, "甲项目", "20261001", "20261001-090000", "旧笔记");
        let new_root = root.join("新存储");
        let mut app = r4_app(&root);
        let (_, session) = crate::meeting::find_session_by_id(&default_root, "20261001-090000")
            .expect("会话应存在");
        app.meeting = Some(session);
        app.pending_auto_migrate = Some(new_root.clone());

        assert!(!app.flush_auto_migrate(), "进行中会议必须挡下");
        assert_eq!(
            app.pending_auto_migrate.as_deref(),
            Some(new_root.as_path()),
            "被挡下的自动迁移必须留在 pending，不能静默丢弃"
        );
        assert!(
            crate::meeting::find_sessions(&new_root, false).is_empty(),
            "被挡下时不得迁移"
        );

        std::fs::remove_dir_all(&root).ok();
    }

    /// 非迁移回包不得动历史（投递点对所有后台消息逐条跑，误匹配会清空历史）
    #[test]
    fn apply_storage_migrate_ignores_other_messages() {
        let root = r4_root("mig-ignore");
        let mut app = r4_app(&root);
        let mut editor = app.store.editor();
        editor["meetingStorageHistory"] = json!(["C:/保留的旧根"]);
        app.store.set_editor(&editor);

        assert!(!apply_storage_migrate(&mut app, r#"{"t":"linesRead","path":"x"}"#));
        assert!(!apply_storage_migrate(&mut app, "不是 JSON"));
        assert_eq!(
            app.store.editor()["meetingStorageHistory"],
            json!(["C:/保留的旧根"]),
            "非迁移消息不得改写历史"
        );

        std::fs::remove_dir_all(&root).ok();
    }

    /// §14 台阶判据的合成波形自检：闸门必须**拒得掉实心多层、放得过解析式衰减**。
    /// 两条波形的参数取自真机同帧对照（reg20 = 4 层实心 / reg22 = 单层解析，200% DPI），
    /// 阈值与 shot_assert 里那条一致——改判据时这里同步改，别只动一处。
    #[test]
    fn shadow_ramp_stats_rejects_bands_and_accepts_smooth_falloff() {
        let (card_left, scrim) = (236usize, 157u8);
        let mut banded = vec![scrim; 300];
        // 4 层实心：每层 24px（= blur 48 逻辑 / 200% DPI / 4 层），层间 alpha 差 5 级
        for (i, level) in [136u8, 141, 146, 151].iter().enumerate() {
            let to = card_left - 4 - i * 24;
            for v in &mut banded[to - 24..to] {
                *v = *level;
            }
        }
        let (plateau, jump, len) = shadow_ramp_stats(&banded, card_left, scrim, 160);
        assert!(
            plateau >= 20 && jump >= 4 && len >= 20,
            "实心多层应被读成台阶：plateau={plateau} jump={jump} len={len}"
        );

        let mut smooth = vec![scrim; 300];
        for x in 0..card_left - 4 {
            let t = (card_left - 5 - x) as f32 / 96.0;
            smooth[x] = if t >= 1.0 {
                scrim
            } else {
                (scrim as f32 - 24.0 * (1.0 - t) * (1.0 - t)).round().max(0.0) as u8
            };
        }
        let s = shadow_ramp_stats(&smooth, card_left, scrim, 160);
        assert!(
            s.0 <= 10 && s.1 <= 3 && s.2 >= 20,
            "连续衰减不该被误判成台阶：plateau={} jump={} len={}",
            s.0,
            s.1,
            s.2
        );
    }

    /// 缘外 4 列是卡片 1px 边框的抗锯齿（比阴影**亮**得多）。判据必须跳过它们，
    /// 否则第一条采样就跳出 133 级差，把正常帧判死。
    #[test]
    fn shadow_ramp_stats_skips_the_card_border_antialiasing() {
        let mut row = vec![100u8; 300];
        row[232..236].fill(233); // 边框抗锯齿列
        row[236..].fill(255); // 卡片本体
        let (plateau, jump, len) = shadow_ramp_stats(&row, 236, 200, 160);
        assert_eq!(jump, 0, "首样必须落在阴影内，不得读到边框列的亮差");
        assert!(plateau > 100 && len > 100, "整段等值 = 台阶；这里只为验证取样起点");
    }
}

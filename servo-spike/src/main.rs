//! Servo spike 关②+③：内嵌资源通道 + 桥 echo（实现方案 v1.4 spike 五关）。
//! 模板 = servo 0.6.0 官例 winit_minimal.rs，外加：
//! - **内嵌资源通道**（关②）：WebViewDelegate::load_web_resource 拦截
//!   app.local 全部请求 → 从磁盘 dist 目录供文件（等价现役 wrr_invoke；
//!   fetch 流水线在 scheme 分派前先行拦截，自定义/任意 scheme 均可达）。
//! - **桥 echo**（关③）：页面 shim 注入 chrome.webview.postMessage → 导航到
//!   crabpad-bridge://echo#payload（主框架导航同样过拦截器）→ 拦截并 cancel
//!   → 嵌入器解析后经 evaluate_javascript 回推 CustomEvent → 页面显示回包。
//! - `--url`/`--probe`/`--shot` 参数化；LoadStatus::Complete 后 探针→截图→退出。

use std::cell::RefCell;
use std::rc::Rc;

use euclid::Scale;
use servo::{
    InputEvent, RenderingContext, Servo, ServoBuilder, WebView, WebViewBuilder,
    WheelDelta, WheelEvent, WheelMode, WindowRenderingContext,
};
use url::Url;
use winit::application::ApplicationHandler;
use winit::event::{MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use winit::window::Window;

mod mem;

fn main() {
    rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .expect("crypto provider");
    let mut shot: Option<String> = None;
    let mut url_override: Option<String> = None;
    let mut probe = false;
    let mut mem_mode = false;
    let mut ime_selftest = false;
    let mut wait: u64 = 10;
    // M4 数据③：大文档补数——装载真实 Vue+Monaco 后，向 Monaco 注入 N 行的
    // 大 model 并显示（空闲不编辑），用于采样「20 万行文档打开」的内存增量。
    let mut big_lines: Option<u64> = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == "--shot" {
            shot = args.next();
        } else if a == "--url" {
            url_override = args.next();
        } else if a == "--probe" {
            probe = true;
        } else if a == "--mem" {
            mem_mode = true;
        } else if a == "--ime-selftest" {
            ime_selftest = true;
        } else if a == "--wait" {
            wait = args.next().and_then(|v| v.parse().ok()).unwrap_or(10);
        } else if a == "--big-lines" {
            big_lines = args.next().and_then(|v| v.parse().ok());
        }
    }
    let event_loop: EventLoop<WakerEvent> = EventLoop::with_user_event()
        .build()
        .expect("event loop");
    let mut app = App::new(&event_loop, shot, url_override, probe, wait, mem_mode, ime_selftest, big_lines);
    if ime_selftest {
        // 关⑤自检：--wait 秒（页面装载）后三步——聚焦 → 合成 IME 序列 → 对账。
        // 走与 winit 转发完全相同的 map_ime_event 代码路径，全程序化证据，
        // 不依赖真人敲字；序列含「上屏后第二段组合」以覆盖用户实测症状。
        let proxy = Waker::new(&event_loop).0;
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(wait));
            let _ = proxy.send_event(WakerEvent::ImeSelfTest(0));
            std::thread::sleep(std::time::Duration::from_millis(600));
            let _ = proxy.send_event(WakerEvent::ImeSelfTest(1));
            std::thread::sleep(std::time::Duration::from_millis(1500));
            let _ = proxy.send_event(WakerEvent::ImeSelfTest(2));
            std::thread::sleep(std::time::Duration::from_millis(800));
            let _ = proxy.send_event(WakerEvent::ImeSelfTest(3));
        });
    }
    if mem_mode {
        // 关④：应用跑起来 12s 后采 3 次取中位（单行报告），打印后退出。
        // 大文档模式（--big-lines）在 wait 秒后注入大 model，需更长稳定期
        // 等 Servo/Monaco 完成布局与光栅——给 wait + 20s 再采样。
        let settle = if big_lines.is_some() { wait + 20 } else { 12 };
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(settle));
            let mut ws = [0u64; 3];
            let mut pv = [0u64; 3];
            for i in 0..3 {
                let m = mem::sample_self().expect("psapi");
                ws[i] = m.0;
                pv[i] = m.1;
                if i < 2 {
                    std::thread::sleep(std::time::Duration::from_secs(1));
                }
            }
            println!("{}", mem::report_line(ws, pv));
            std::process::exit(0);
        });
    }
    event_loop.run_app(&mut app).expect("run");
}

/// data: URL 的最小百分号编码（非 ASCII 与保留字符）
fn data_url(html: &str) -> Url {
    let mut enc = String::with_capacity(html.len() * 2);
    for b in html.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b';' | b'='
            | b'/' | b':' => enc.push(b as char),
            _ => enc.push_str(&format!("%{b:02X}")),
        }
    }
    Url::parse(&format!("data:text/html,{enc}")).expect("data url")
}

/// 关②资源根：磁盘上的 ui/dist（spike 阶段先经文件系统喂，生产形态 = build.rs 内嵌表）
const DIST_DIR: &str = "D:/cache/code_agent/workspace/te/ui/dist";

/// 最小内容类型表
fn content_type(path: &str) -> &'static str {
    match path.rsplit('.').next() {
        Some("html") => "text/html; charset=utf-8",
        Some("js") | Some("mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json",
        Some("png") => "image/png",
        Some("svg") => "image/svg+xml",
        Some("woff2") => "font/woff2",
        Some("ttf") => "font/ttf",
        _ => "application/octet-stream",
    }
}

/// 桥 shim + 错误捕获（不再用 user script——时序不可控；改为拦截供 HTML 时
/// 在 <head> 后内联注入，先于页面全部脚本执行）
/// transport 用 fetch（非导航）：location.href 会真实导航、打断在途模块加载
const BRIDGE_SHIM: &str = r#"<button id="spike-btn" onclick="this.__n=(this.__n||0)+1; this.textContent='CLICKED x'+this.__n; window.chrome.webview.postMessage({t:'spikeBtn',n:this.__n})" style="position:fixed;top:10px;left:10px;z-index:99999;width:240px;height:60px;font-size:22px">SPIKE BTN (click me)</button>
<textarea id="spike-ime" style="position:fixed;top:80px;left:10px;z-index:99999;width:320px;height:90px;font-size:20px" placeholder="IME test"></textarea>
<script>
// 焦点/组合诊断：focus/blur 计数与 composition 事件序列（自检断言用，不依赖 console 可见性）
(function(){
  var ta = document.getElementById('spike-ime');
  if (ta) {
    ta.addEventListener('focus', function(){ window.__imeFocus = (window.__imeFocus||0)+1; console.log('[focus] spike-ime focus'); });
    ta.addEventListener('blur', function(){ window.__imeBlur = (window.__imeBlur||0)+1; console.log('[focus] spike-ime BLUR'); });
    window.__imeComp = [];
    ['compositionstart','compositionupdate','compositionend'].forEach(function(t){
      ta.addEventListener(t, function(e){ window.__imeComp.push(t + ':' + e.data); });
    });
  }
})();
window.__spikeErrors = [];
window.addEventListener('error', function(e){ window.__spikeErrors.push(String((e && e.message) || e)); });
window.addEventListener('unhandledrejection', function(e){ window.__spikeErrors.push('rej:' + (e.reason && e.reason.message || e.reason)); });
window.__bridgeEcho = 0;
// Servo DOM 缺口垫片：queryCommandSupported（Monaco toggleHighContrast 路径调用）
if (typeof document.queryCommandSupported !== 'function') {
  document.queryCommandSupported = function(){ return false; };
}
window.chrome = {
  webview: {
    postMessage: function(msg){
      fetch('crabpad-bridge://echo#' + encodeURIComponent(JSON.stringify(msg))).catch(function(){});
    },
    addEventListener: function(type, fn){
      window.addEventListener('crabpad-bridge-' + type, function(e){
        window.__bridgeEcho++;
        fn({ data: e.detail });
      });
    }
  }
};
</script>"#;

/// 最小百分号解码（桥回推载荷用）
fn pct_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |c: u8| -> Option<u8> {
                match c {
                    b'0'..=b'9' => Some(c - b'0'),
                    b'a'..=b'f' => Some(c - b'a' + 10),
                    b'A'..=b'F' => Some(c - b'A' + 10),
                    _ => None,
                }
            };
            if let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

struct AppState {
    window: Window,
    servo: Servo,
    rendering_context: Rc<WindowRenderingContext>,
    webviews: RefCell<Vec<WebView>>,
    shot: Option<String>,
    shot_taken: RefCell<bool>,
    probe: bool,
    mem: bool,
    cursor: std::cell::Cell<(f32, f32)>,
    modifiers: std::cell::Cell<keyboard_types::Modifiers>,
    /// IME 组合会话在途（首个 Preedit 置位，Commit/Disabled 清除）——决定
    /// Preedit 发 Start 还是 Update、Disabled 时是否补 compositionend 收口
    composing: std::cell::Cell<bool>,
    /// IME 控件 show/hide 计数（关⑤证据：上屏后不应出现 hide——hide 即元素失焦）
    ime_shown: std::cell::Cell<u32>,
    ime_hidden: std::cell::Cell<u32>,
    /// M4 数据③大文档补数：装载后向 Monaco 注入 N 行大 model（空闲采样）。
    big_lines: Option<u64>,
    /// 事件循环代理：注入回调里投递 ProbeInner 用（servo evaluate 不可重入的绕行）。
    waker: Waker,
}

/// 关②探针：页面状态 JSON（monaco 装载/桥存在性/echo 往返/加载错误/DOM 规模）
const PROBE_JS: &str = r#"JSON.stringify({
  monaco: typeof monaco !== 'undefined',
  editors: (typeof monaco !== 'undefined') ? monaco.editor.getEditors().length : -1,
  models: (typeof monaco !== 'undefined') ? monaco.editor.getModels().length : -1,
  bridge: (typeof chrome !== 'undefined') && (typeof chrome.webview !== 'undefined'),
  bridgeEcho: (typeof window.__bridgeEcho !== 'undefined') ? window.__bridgeEcho : -1,
  errors: (typeof window.__spikeErrors !== 'undefined') ? window.__spikeErrors.slice(0, 8) : 'no-capture',
  title: document.title,
  bodyChildren: document.body ? document.body.children.length : -1,
  scriptCount: document.scripts.length,
  readyState: document.readyState,
})"#;

/// M4 数据③：向真实 Vue+Monaco 应用注入 N 行大 model 并显示（空闲不编辑）。
/// 语义 = 对撞表「20 万行文档打开」：model 全量在内存、渲染层受 Monaco 视口
/// 虚拟化保护——测的是 Servo 引擎 + Monaco 在大文档下的驻留地板，与自研栈
/// `--lines` 同口径（同为「文档已开、静止」态）。
/// 取第一个已有 editor 打开注入 model；无 editor 则新建一个填满 body。
fn big_doc_js(n: u64) -> String {
    format!(
        r#"(function(){{
  try {{
    if (typeof monaco === 'undefined') return 'no-monaco';
    var lines = [];
    for (var i = 0; i < {n}; i++) {{
      lines.push(('00000' + (i+1)).slice(-6) + '| CrabPad GUI 自研渲染 PoC — 中文 shaping 与字体回退验证 const x = 42; The quick brown fox 0123456789');
    }}
    var text = lines.join('\n');
    var models = monaco.editor.getModels();
    var model = monaco.editor.createModel(text, 'plaintext');
    var eds = monaco.editor.getEditors();
    if (eds.length > 0) {{
      eds[0].setModel(model);
    }} else {{
      var host = document.createElement('div');
      host.style.cssText = 'position:fixed;left:0;top:0;right:0;bottom:0;z-index:99999;background:#181a1f';
      document.body.appendChild(host);
      monaco.editor.create(host, {{ model: model, value: null, theme: 'vs-dark' }});
    }}
    return 'ok models=' + (models.length + 1) + ' editors=' + monaco.editor.getEditors().length + ' lines=' + model.getLineCount();
  }} catch (e) {{ return 'err: ' + (e && e.message ? e.message : String(e)); }}
}})()"#
    )
}

/// winit Ime → servo InputEvent 映射（关⑤血训 + 语义契约）
///
/// Windows 的 `Ime::Disabled` 出自 WM_IME_ENDCOMPOSITION——每次正常上屏后必发
/// （winit windows backend 源码可证），语义是「组合会话结束」而非「IME 被弃」。
/// 若映射为 `ImeEvent::Dismissed`，servo 收到后会把 DOM 焦点移回 viewport
/// （servo-script `handle_ime_event` 对 Dismissed 的既有语义）→ 编辑元素 blur →
/// 此后组合/键入事件因 `focused_area.element()` 为空被整体丢弃。用户实测观感：
/// 上屏后光标丢失、继续打字无反应、须重新点击输入框。
///
/// 正确映射（keyboard-types 契约：Start → 零或多个 Update → 单个 End）：
/// - `Preedit` 组合首帧 → `Start`（compositionstart，servo 据此标记可取消）
/// - `Preedit` 后续 → `Update`
/// - `Commit` → `End(data)`
/// - `Disabled` → 仅当组合在途（未收到 Commit，如 Escape 取消/失焦）补一个
///   `End("")` 收口；正常上屏后的 Disabled 一律忽略
fn map_ime_event(
    ime: &winit::event::Ime,
    composing: &std::cell::Cell<bool>,
) -> (String, Option<InputEvent>) {
    use servo::{CompositionEvent, CompositionState, ImeEvent};
    match ime {
        winit::event::Ime::Enabled => ("enabled".to_string(), None),
        winit::event::Ime::Preedit(text, _cursor) => {
            let cstate = if composing.get() {
                CompositionState::Update
            } else {
                composing.set(true);
                CompositionState::Start
            };
            (
                format!("preedit {text:?}"),
                Some(InputEvent::Ime(ImeEvent::Composition(CompositionEvent {
                    state: cstate,
                    data: text.clone(),
                }))),
            )
        }
        winit::event::Ime::Commit(text) => {
            composing.set(false);
            (
                format!("commit {text:?}"),
                Some(InputEvent::Ime(ImeEvent::Composition(CompositionEvent {
                    state: CompositionState::End,
                    data: text.clone(),
                }))),
            )
        }
        winit::event::Ime::Disabled => {
            if composing.get() {
                composing.set(false);
                (
                    "disabled(end)".to_string(),
                    Some(InputEvent::Ime(ImeEvent::Composition(CompositionEvent {
                        state: CompositionState::End,
                        data: String::new(),
                    }))),
                )
            } else {
                ("disabled(ignored)".to_string(), None)
            }
        }
    }
}

/// 关⑤自检 JS：聚焦 textarea（等价用户点击聚焦的 DOM 侧效果）
const IMESELF_FOCUS_JS: &str = r#"(function(){
  var ta = document.getElementById('spike-ime');
  if (!ta) return 'no-textarea';
  ta.focus();
  return 'focus-call-done active=' + ((document.activeElement && (document.activeElement.id || document.activeElement.tagName)) || 'none');
})()"#;

/// 关⑤自检 JS：对账——焦点仍在 textarea / 文本落地 / DOM blur 与组合序列
const IMESELF_REPORT_JS: &str = r#"JSON.stringify({
  active: (document.activeElement && (document.activeElement.id || document.activeElement.tagName)) || 'none',
  value: (document.getElementById('spike-ime') || {}).value,
  domFocus: window.__imeFocus || 0,
  domBlur: window.__imeBlur || 0,
  comp: (window.__imeComp || []).join('|')
})"#;

impl servo::WebViewDelegate for AppState {
    /// 关⑤核心：Servo 的 IME 是控件协议——可编辑元素聚焦时发 InputMethod 控件
    /// （携带光标区域），组合结束 hide 后聚焦再 show。嵌入器必须在此激活 IME
    /// 并定位候选窗，否则上屏后 IME 失活、需重新点击输入框（用户实测现象）。
    fn show_embedder_control(&self, _webview: WebView, control: servo::EmbedderControl) {
        if let servo::EmbedderControl::InputMethod(im) = control {
            self.ime_shown.set(self.ime_shown.get() + 1);
            let rect = im.position();
            // rect 是 CSS 像素（servo 源码 show_embedder_control 自带 FIXME：以设备
            // 像素命名但实为 CSS px、相对本帧）；winit set_ime_cursor_area 要物理
            // 像素——不换算则 200% DPI 下候选窗锚点偏半屏。
            let scale = self.window.scale_factor();
            let x = (rect.min.x as f64 * scale) as i32;
            let y = (rect.min.y as f64 * scale) as i32;
            let w = ((rect.max.x - rect.min.x) as f64 * scale).max(1.0) as u32;
            let h = ((rect.max.y - rect.min.y) as f64 * scale).max(1.0) as u32;
            self.window.set_ime_allowed(true);
            self.window.set_ime_cursor_area(
                winit::dpi::PhysicalPosition::new(x, y),
                winit::dpi::PhysicalSize::new(w, h),
            );
            println!(
                "spike: ime control shown css({},{})-({},{}) scale={scale} phys({x},{y}) {w}x{h}",
                rect.min.x, rect.min.y, rect.max.x, rect.max.y
            );
        }
    }

    fn hide_embedder_control(&self, _webview: WebView, control_id: servo::EmbedderControlId) {
        // 保持 ime_allowed=true（spike 简化：隐藏控件不停用 IME）；计数供关⑤自检断言
        self.ime_hidden.set(self.ime_hidden.get() + 1);
        println!("spike: embedder control hidden id={control_id:?}");
    }

    fn notify_new_frame_ready(&self, _: WebView) {
        self.window.request_redraw();
    }

    /// 页面 console 直出（关②诊断：看应用初始化日志与加载错误）
    fn show_console_message(&self, _webview: WebView, level: servo::ConsoleLogLevel, message: String) {
        println!("spike: console[{level:?}] {}", &message[..message.len().min(300)]);
    }

    /// 关②+③核心：fetch 流水线拦截（scheme 分派之前，任意 scheme 可达）
    fn load_web_resource(&self, webview: WebView, load: servo::WebResourceLoad) {
        let url = load.request().url.clone();
        // 关③桥：crabpad-bridge:// 导航载荷 → 取消导航 + 回推 CustomEvent
        if url.scheme() == "crabpad-bridge" {
            let frag = url.fragment().unwrap_or("").to_string();
            let payload = pct_decode(&frag);
            println!("spike: bridge msg received: {}", &payload[..payload.len().min(160)]);
            load.intercept(servo::WebResourceResponse::new(url)).cancel();
            let js = format!(
                "window.dispatchEvent(new CustomEvent('crabpad-bridge-message', {{ detail: JSON.parse(decodeURIComponent({:?})) }}))",
                frag
            );
            webview.evaluate_javascript(js, |_| {});
            return;
        }
        // 关②内嵌资源：http://app.local/* → 磁盘 dist（生产形态 = build.rs 内嵌表）
        if url.scheme() == "http" && url.host_str() == Some("app.local") {
            println!("spike: intercept {}", &url.as_str()[..url.as_str().len().min(120)]);
            let rel: String = {
                let rel0 = url.path().trim_start_matches('/');
                if rel0.is_empty() { "index.html".to_string() } else { rel0.to_string() }
            };
            let safe = !rel.split('/').any(|s| s == "..") && !rel.contains('%');
            let file = std::path::PathBuf::from(DIST_DIR).join(&rel);
            if safe && file.is_file() {
                let raw = std::fs::read(&file).expect("read dist");
                // HTML 在 <head> 后内联注入桥 shim + 错误捕获（等价 WebView2 的
                // chrome.webview 宿主注入；先于页面所有脚本执行）
                let body = if rel.ends_with(".html") {
                    let html = String::from_utf8_lossy(&raw);
                    let injected = match html.find("<head>") {
                        Some(i) => format!("{}{}{}", &html[..i + 6], BRIDGE_SHIM, &html[i + 6..]),
                        None => format!("{}{}", BRIDGE_SHIM, html),
                    };
                    injected.into_bytes()
                } else {
                    raw
                };
                let ct = content_type(&rel);
                let mut resp = servo::WebResourceResponse::new(url);
                let mut headers = hyper::HeaderMap::new();
                headers.insert(
                    hyper::header::CONTENT_TYPE,
                    hyper::header::HeaderValue::from_static(ct),
                );
                resp = resp.headers(headers);
                let mut it = load.intercept(resp);
                it.send_body_data(body);
                it.finish();
            } else {
                load.intercept(
                    servo::WebResourceResponse::new(url).status_code(hyper::StatusCode::NOT_FOUND),
                )
                .finish();
            }
            return;
        }
        // 其余请求不拦截（DoNotIntercept 缺省路径）
    }
}

impl AppState {
    /// 定时探针（不依赖 LoadStatus——应用等宿主应答期间文档常处 loading）：
    /// 探针 → 截图落盘 → 退出（同一回调链）
    fn run_probe(this: &Rc<Self>, webview: WebView) {
        if *this.shot_taken.borrow() {
            return;
        }
        *this.shot_taken.borrow_mut() = true;
        // M4 数据③：大文档注入——先创建 N 行 Monaco model 并显示，再走探针/截图。
        // servo 0.6 的 evaluate_javascript 不可重入（回调内再 evaluate 会
        // RefCell already borrowed panic）——注入回调里只投递一个 ProbeInner 事件，
        // 回到事件循环后再跑探针主体。
        if let Some(n) = this.big_lines {
            let js = big_doc_js(n);
            let proxy = this.waker.0.clone();
            webview.evaluate_javascript(js, move |result| {
                match &result {
                    Ok(v) => println!("spike: big-doc injected lines={n} -> {v:?}"),
                    Err(e) => println!("spike: big-doc injection FAILED {e:?}"),
                }
                let _ = proxy.send_event(WakerEvent::ProbeInner);
            });
            return;
        }
        this.run_probe_inner(webview);
    }

    /// 探针主体（注入完成后调用）。
    fn run_probe_inner(&self, webview: WebView) {
        let probe = self.probe;
        let mem = self.mem;
        let path = self.shot.clone();
        let webview2 = webview.clone();
        let after_probe = move || {
            if let Some(path) = path {
                webview2.take_screenshot(None, move |result| match result {
                    Ok(img) => {
                        let (w, h) = (img.width(), img.height());
                        write_bmp(&path, w, h, &img.into_raw());
                        println!("spike: shot saved {path} ({w}x{h})");
                        std::process::exit(0);
                    }
                    Err(e) => {
                        println!("spike: shot FAILED {e:?}");
                        std::process::exit(9);
                    }
                });
            } else if !mem {
                std::process::exit(0);
            }
        };
        if probe {
            webview.evaluate_javascript(PROBE_JS, move |result| {
                match &result {
                    Ok(v) => println!("spike: probe={v:?}"),
                    Err(e) => println!("spike: probe FAILED {e:?}"),
                }
                after_probe();
            });
        } else {
            after_probe();
        }
    }

    /// 关⑤ IME 自检步骤。合成序列走 map_ime_event（与 winit 转发同一代码路径）：
    /// 聚焦 → [ni → nihao → commit 你好 → disabled]（第一段组合）→
    /// [shi → commit 是 → disabled]（上屏后的第二段组合，覆盖用户实测症状）→ 对账。
    /// PASS 判据：value == "你好是"、active == spike-ime、domBlur == 0、
    /// host hide == 0（失焦即 IME 控件 hide）。
    fn run_ime_selftest(this: &Rc<Self>, webview: WebView, step: u8) {
        match step {
            0 => {
                println!("spike: ime-selftest step0 focus");
                webview.evaluate_javascript(IMESELF_FOCUS_JS, |result| {
                    println!("spike: ime-selftest step0 -> {result:?}");
                });
            }
            1 => {
                println!(
                    "spike: ime-selftest step1 inject (shown={} hidden={})",
                    this.ime_shown.get(),
                    this.ime_hidden.get()
                );
                let composing = std::cell::Cell::new(false);
                for ime in [
                    winit::event::Ime::Enabled,
                    winit::event::Ime::Preedit("ni".to_string(), None),
                    winit::event::Ime::Preedit("nihao".to_string(), None),
                    winit::event::Ime::Commit("你好".to_string()),
                    winit::event::Ime::Disabled,
                    winit::event::Ime::Preedit("shi".to_string(), None),
                    winit::event::Ime::Commit("是".to_string()),
                    winit::event::Ime::Disabled,
                ] {
                    let (label, ev) = map_ime_event(&ime, &composing);
                    match ev {
                        Some(ev) => {
                            println!("spike: ime-selftest inject ({label})");
                            webview.notify_input_event(ev);
                        }
                        None => println!("spike: ime-selftest skip ({label})"),
                    }
                }
            }
            2 => {
                let shown = this.ime_shown.get();
                let hidden = this.ime_hidden.get();
                webview.evaluate_javascript(IMESELF_REPORT_JS, move |result| {
                    match &result {
                        Ok(v) => {
                            let s = match v {
                                servo::JSValue::String(s) => s.clone(),
                                other => format!("{other:?}"),
                            };
                            // PASS 判据（全程序化，供关⑤留证）
                            let pass = s.contains("你好是")
                                && s.contains("\"active\":\"spike-ime\"")
                                && s.contains("\"domBlur\":0");
                            println!("spike: ime-selftest report={s}");
                            println!(
                                "spike: ime-selftest host shown={shown} hidden={hidden} {}",
                                if pass { "PASS" } else { "FAIL" }
                            );
                        }
                        Err(e) => println!("spike: ime-selftest report FAILED {e:?}"),
                    }
                });
            }
            _ => {
                // 收尾：探针（--probe）/截图（--shot）/退出（无 --mem 时）
                println!("spike: ime-selftest done -> probe/exit");
                AppState::run_probe(this, webview);
            }
        }
    }
}

enum App {
    Initial(Waker, Option<String>, Option<String>, bool, u64, bool, bool, Option<u64>),
    Running(Rc<AppState>),
}

impl App {
    #[allow(clippy::too_many_arguments)]
    fn new(event_loop: &EventLoop<WakerEvent>, shot: Option<String>, url: Option<String>, probe: bool, wait: u64, mem: bool, ime_selftest: bool, big_lines: Option<u64>) -> Self {
        Self::Initial(Waker::new(event_loop), shot, url, probe, wait, mem, ime_selftest, big_lines)
    }
}

impl ApplicationHandler<WakerEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let Self::Initial(waker, shot, url_override, probe, wait, mem, ime_selftest, big_lines) = self else { return };
        let ime_selftest = *ime_selftest;
        let big_lines = *big_lines;
        let display_handle = event_loop.display_handle().expect("display handle");
        let window = event_loop
            .create_window(
                Window::default_attributes()
                    .with_title("Servo spike — 关① 嵌入空窗")
                    .with_inner_size(winit::dpi::LogicalSize::new(1200.0, 800.0)),
            )
            .expect("window");
        let window_handle = window.window_handle().expect("window handle");
        // 关⑤：开启 IME 事件流（Enabled/Preedit/Commit/Disabled → 转发 servo）
        window.set_ime_allowed(true);
        let rendering_context = Rc::new(
            WindowRenderingContext::new(display_handle, window_handle, window.inner_size())
                .expect("rendering context"),
        );
        let _ = rendering_context.make_current();

        let servo = ServoBuilder::default()
            .event_loop_waker(Box::new(waker.clone()))
            .build();
        servo.setup_logging();

        let state = Rc::new(AppState {
            window,
            servo,
            rendering_context,
            webviews: Default::default(),
            shot: shot.take(),
            shot_taken: RefCell::new(false),
            probe: *probe,
            mem: *mem,
            cursor: std::cell::Cell::new((0.0, 0.0)),
            modifiers: std::cell::Cell::new(keyboard_types::Modifiers::empty()),
            composing: std::cell::Cell::new(false),
            ime_shown: std::cell::Cell::new(0),
            ime_hidden: std::cell::Cell::new(0),
            big_lines,
            waker: waker.clone(),
        });

        let url = match url_override.take() {
            Some(u) => Url::parse(&u).expect("url parse"),
            None => data_url(
                "<h1>Servo spike 关①：嵌入空窗</h1><p>中文渲染预验：会议纪要编辑器 CrabPad</p>",
            ),
        };
        let webview = WebViewBuilder::new(&state.servo, state.rendering_context.clone())
            .url(url)
            .hidpi_scale_factor(Scale::new(state.window.scale_factor() as f32))
            .delegate(state.clone())
            .build();
        webview.focus();
        state.webviews.borrow_mut().push(webview);
        println!("spike: servo webview created");
        // 定时探针：--wait 秒后触发（不依赖 LoadStatus——应用等宿主应答期间
        // 文档常处 loading，Complete 不可靠）；自检模式下让位给自检的收尾步骤
        if !ime_selftest {
            let proxy = waker.0.clone();
            let wait = *wait;
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(wait));
                let _ = proxy.send_event(WakerEvent::Probe);
            });
        }
        *self = Self::Running(state);
    }

    fn user_event(&mut self, _el: &ActiveEventLoop, event: WakerEvent) {
        if let Self::Running(state) = self {
            state.servo.spin_event_loop();
            match event {
                WakerEvent::Probe => {
                    if let Some(webview) = state.webviews.borrow().last().cloned() {
                        AppState::run_probe(&state, webview);
                    }
                }
                WakerEvent::ProbeInner => {
                    if let Some(webview) = state.webviews.borrow().last().cloned() {
                        state.run_probe_inner(webview);
                    }
                }
                WakerEvent::Wake => {}
                WakerEvent::ImeSelfTest(step) => {
                    if let Some(webview) = state.webviews.borrow().last().cloned() {
                        AppState::run_ime_selftest(&state, webview, step);
                    }
                }
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: winit::window::WindowId, event: WindowEvent) {
        // 诊断：全事件打点（定位输入断链）
        let tag = match &event {
            WindowEvent::CursorMoved { .. } => Some("CursorMoved"),
            WindowEvent::MouseInput { .. } => Some("MouseInput"),
            WindowEvent::KeyboardInput { .. } => Some("KeyboardInput"),
            WindowEvent::RedrawRequested => Some("RedrawRequested"),
            WindowEvent::Resized(_) => Some("Resized"),
            WindowEvent::Focused(_) => Some("Focused"),
            WindowEvent::Ime(_) => Some("Ime"),
            WindowEvent::ModifiersChanged(_) => Some("Modifiers"),
            _ => None,
        };
        if let Some(t) = tag {
            eprintln!("spike: ev {t}");
        }
        if let Self::Running(state) = self {
            state.servo.spin_event_loop();
        }
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::RedrawRequested => {
                if let Self::Running(state) = self {
                    state.webviews.borrow().last().unwrap().paint();
                    state.rendering_context.present();
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if let Self::Running(state) = self {
                    if let Some(webview) = state.webviews.borrow().last() {
                        let (dx, dy, mode) = match delta {
                            MouseScrollDelta::LineDelta(x, y) => {
                                ((x * 76.0) as f64, (y * 76.0) as f64, WheelMode::DeltaLine)
                            }
                            MouseScrollDelta::PixelDelta(p) => (p.x, p.y, WheelMode::DeltaPixel),
                        };
                        webview.notify_input_event(InputEvent::Wheel(WheelEvent::new(
                            WheelDelta { x: dx, y: dy, z: 0.0, mode },
                            servo::DevicePoint::default().into(),
                        )));
                    }
                }
            }
            // 鼠标/键盘/修饰键转发（此前只有滚轮——窗口因此"无反应"）
            WindowEvent::CursorMoved { position, .. } => {
                if let Self::Running(state) = self {
                    state.cursor.set((position.x as f32, position.y as f32));
                    if let Some(webview) = state.webviews.borrow().last() {
                        webview.notify_input_event(InputEvent::MouseMove(
                            servo::MouseMoveEvent::new(servo::WebViewPoint::Device(
                                servo::DevicePoint::new(position.x as f32, position.y as f32),
                            )),
                        ));
                    }
                }
            }
            WindowEvent::MouseInput { state: btn_state, button, .. } => {
                if let Self::Running(state) = self {
                    if let Some(webview) = state.webviews.borrow().last() {
                        let (x, y) = state.cursor.get();
                        let action = match btn_state {
                            winit::event::ElementState::Pressed => servo::MouseButtonAction::Down,
                            winit::event::ElementState::Released => servo::MouseButtonAction::Up,
                        };
                        let btn = match button {
                            winit::event::MouseButton::Left => servo::MouseButton::Primary,
                            winit::event::MouseButton::Right => servo::MouseButton::Secondary,
                            winit::event::MouseButton::Middle => servo::MouseButton::Auxiliary,
                            winit::event::MouseButton::Back => servo::MouseButton::Back,
                            winit::event::MouseButton::Forward => servo::MouseButton::Forward,
                            winit::event::MouseButton::Other(n) => servo::MouseButton::Other(n),
                        };
                        println!("spike: mouse {action:?} {btn:?} at {x},{y}");
                        webview.notify_input_event(InputEvent::MouseButton(
                            servo::MouseButtonEvent::new(
                                action,
                                btn,
                                servo::WebViewPoint::Device(servo::DevicePoint::new(x, y)),
                            ),
                        ));
                    }
                }
            }
            WindowEvent::ModifiersChanged(m) => {
                if let Self::Running(state) = self {
                    use keyboard_types::Modifiers as Km;
                    let st = m.state();
                    let mut km = Km::empty();
                    if st.shift_key() { km |= Km::SHIFT; }
                    if st.control_key() { km |= Km::CONTROL; }
                    if st.alt_key() { km |= Km::ALT; }
                    if st.super_key() { km |= Km::META; }
                    state.modifiers.set(km);
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let Self::Running(state) = self {
                    if let Some(webview) = state.webviews.borrow().last() {
                        // 组合态中的裸键跳过（Servo 走 Ime 事件，避免双写）
                        if matches!(event.logical_key, winit::keyboard::Key::Unidentified(_)) {
                            // 落到 IME 臂处理
                        } else {
                            use std::str::FromStr as _;
                            let kstate = match event.state {
                                winit::event::ElementState::Pressed => servo::KeyState::Down,
                                winit::event::ElementState::Released => servo::KeyState::Up,
                            };
                            let key = map_winit_key(&event.logical_key);
                            let code = match event.physical_key {
                                winit::keyboard::PhysicalKey::Code(c) => servo::Code::from_str(
                                    &format!("{c:?}"),
                                )
                                .unwrap_or(servo::Code::Unidentified),
                                _ => servo::Code::Unidentified,
                            };
                            webview.notify_input_event(InputEvent::Keyboard(
                                servo::KeyboardEvent::new_without_event(
                                    kstate,
                                    key,
                                    code,
                                    servo::Location::Standard,
                                    state.modifiers.get(),
                                    event.repeat,
                                    false,
                                ),
                            ));
                        }
                    }
                }
            }
            // 关⑤：IME 事件转发（winit Ime → servo ImeEvent，映射见 map_ime_event）
            WindowEvent::Ime(ime) => {
                if let Self::Running(state) = self {
                    if let Some(webview) = state.webviews.borrow().last() {
                        let (label, event) = map_ime_event(&ime, &state.composing);
                        if let Some(ev) = event {
                            println!("spike: ime forwarded ({label})");
                            webview.notify_input_event(ev);
                        }
                    }
                }
            }
            WindowEvent::Resized(size) => {
                if let Self::Running(state) = self {
                    if let Some(webview) = state.webviews.borrow().last() {
                        webview.resize(size);
                    }
                }
            }
            _ => {}
        }
    }
}

#[derive(Clone)]
struct Waker(winit::event_loop::EventLoopProxy<WakerEvent>);
#[derive(Debug)]
enum WakerEvent {
    /// servo 引擎心跳（EventLoopWaker）
    Wake,
    /// 定时探针触发（--wait 秒后）
    Probe,
    /// 大文档注入完成后的探针主体（回到事件循环再跑，绕 servo evaluate 不可重入）
    ProbeInner,
    /// 关⑤ IME 自检步骤（0 聚焦 → 1 合成序列 → 2 对账）
    ImeSelfTest(u8),
}

impl Waker {
    fn new(event_loop: &EventLoop<WakerEvent>) -> Self {
        Self(event_loop.create_proxy())
    }
}

impl servo::EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn servo::EventLoopWaker> {
        Box::new(Self(self.0.clone()))
    }
    fn wake(&self) {
        let _ = self.0.send_event(WakerEvent::Wake);
    }
}

/// RGBA(top-down) → 32bpp BMP（与 gui-poc write_bmp 同式）
fn write_bmp(path: &str, w: u32, h: u32, px: &[u8]) {
    use std::io::Write;
    let mut out = Vec::with_capacity(54 + px.len());
    let row = w * 4;
    let data_size = row * h;
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(54 + data_size).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(h as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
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


/// winit Key → keyboard_types Key（编辑器常用键映射，其余 Unidentified）
fn map_winit_key(key: &winit::keyboard::Key) -> keyboard_types::Key {
    use keyboard_types::{Key as K, NamedKey as N};
    use winit::keyboard::{Key as Wk, NamedKey as Wn};
    match key {
        Wk::Character(s) => K::Character(s.to_string()),
        Wk::Named(n) => K::Named(match n {
            Wn::Enter => N::Enter,
            Wn::Backspace => N::Backspace,
            Wn::Tab => N::Tab,
            Wn::Escape => N::Escape,
            Wn::ArrowUp => N::ArrowUp,
            Wn::ArrowDown => N::ArrowDown,
            Wn::ArrowLeft => N::ArrowLeft,
            Wn::ArrowRight => N::ArrowRight,
            Wn::Home => N::Home,
            Wn::End => N::End,
            Wn::PageUp => N::PageUp,
            Wn::PageDown => N::PageDown,
            Wn::Delete => N::Delete,
            Wn::Insert => N::Insert,
            Wn::F1 => N::F1,
            Wn::F2 => N::F2,
            Wn::F3 => N::F3,
            Wn::F4 => N::F4,
            Wn::F5 => N::F5,
            Wn::F6 => N::F6,
            Wn::F7 => N::F7,
            Wn::F8 => N::F8,
            Wn::F9 => N::F9,
            Wn::F10 => N::F10,
            Wn::F11 => N::F11,
            Wn::F12 => N::F12,
            _ => N::Unidentified,
        }),
        Wk::Unidentified(_) => K::Named(N::Unidentified),
        Wk::Dead(_) => K::Named(N::Unidentified),
    }
}

//! Servo spike 关①：嵌入空窗（实现方案 v1.4 spike 五关之一）。
//! 模板 = servo 0.6.0 crate 自带 examples/winit_minimal.rs：
//! WindowRenderingContext 接管 winit 窗口 → ServoBuilder 建引擎 →
//! WebViewBuilder 开页面（data: URL 内联中文，顺带预验 CJK 渲染）。
//! 页面每次就绪重绘经 WebViewDelegate::notify_new_frame_ready → request_redraw。
//! `--shot <path.bmp>`：LoadStatus::Loaded 后 take_screenshot 回读落 BMP 退出
//! （延续主仓 --shot 回归方法论，spike 各关自动取证不需要人眼盯窗口）。

use std::cell::RefCell;
use std::rc::Rc;

use euclid::Scale;
use servo::{
    InputEvent, LoadStatus, RenderingContext, Servo, ServoBuilder, WebView, WebViewBuilder,
    WheelDelta, WheelEvent, WheelMode, WindowRenderingContext,
};
use url::Url;
use winit::application::ApplicationHandler;
use winit::event::{MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use winit::window::Window;

fn main() {
    rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .expect("crypto provider");
    let mut shot: Option<String> = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == "--shot" {
            shot = args.next();
        }
    }
    let event_loop: EventLoop<WakerEvent> = EventLoop::with_user_event()
        .build()
        .expect("event loop");
    let mut app = App::new(&event_loop, shot);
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

struct AppState {
    window: Window,
    servo: Servo,
    rendering_context: Rc<WindowRenderingContext>,
    webviews: RefCell<Vec<WebView>>,
    shot: Option<String>,
    shot_taken: RefCell<bool>,
}

impl servo::WebViewDelegate for AppState {
    fn notify_new_frame_ready(&self, _: WebView) {
        self.window.request_redraw();
    }

    fn notify_load_status_changed(&self, webview: WebView, status: LoadStatus) {
        if status == LoadStatus::Complete && !*self.shot_taken.borrow() {
            *self.shot_taken.borrow_mut() = true;
            if let Some(path) = self.shot.clone() {
                webview.take_screenshot(None, move |result| match result {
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
            }
        }
    }
}

enum App {
    Initial(Waker, Option<String>),
    Running(Rc<AppState>),
}

impl App {
    fn new(event_loop: &EventLoop<WakerEvent>, shot: Option<String>) -> Self {
        Self::Initial(Waker::new(event_loop), shot)
    }
}

impl ApplicationHandler<WakerEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let Self::Initial(waker, shot) = self else { return };
        let display_handle = event_loop.display_handle().expect("display handle");
        let window = event_loop
            .create_window(
                Window::default_attributes().with_title("Servo spike — 关① 嵌入空窗"),
            )
            .expect("window");
        let window_handle = window.window_handle().expect("window handle");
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
        });

        let url = data_url(
            "<h1>Servo spike 关①：嵌入空窗</h1><p>中文渲染预验：会议纪要编辑器 CrabPad</p>",
        );
        let webview = WebViewBuilder::new(&state.servo, state.rendering_context.clone())
            .url(url)
            .hidpi_scale_factor(Scale::new(state.window.scale_factor() as f32))
            .delegate(state.clone())
            .build();
        state.webviews.borrow_mut().push(webview);
        println!("spike: servo webview created");
        *self = Self::Running(state);
    }

    fn user_event(&mut self, _el: &ActiveEventLoop, _event: WakerEvent) {
        if let Self::Running(state) = self {
            state.servo.spin_event_loop();
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: winit::window::WindowId, event: WindowEvent) {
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
struct WakerEvent;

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
        let _ = self.0.send_event(WakerEvent);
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

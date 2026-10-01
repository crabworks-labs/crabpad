//! embed-poc：E5 议题 1「宿主循环整合」b-原形态 spike。
//!
//! 验证：手写 Win32 宿主（主线程 GetMessageW，模拟 CrabPad 宿主壳）与
//! 自研栈编辑器（独立线程自有 winit loop + wgpu）同进程共存——
//!   1. WS_CHILD 子窗（with_parent_window）嵌入宿主客户区，wgpu surface 正常渲染
//!   2. 宿主 WM_SIZE 驱动子窗几何同步（chrome 顶条 60px / 状态底条 40px / 中央编辑区）
//!   3. 焦点在宿主区 / 编辑器子窗间切换（winit Focused 事件到达）
//!   4. 编辑器键盘输入与 IME 事件到达（中文输入人工冒烟）
//!   5. 退出协调：宿主关窗 → PostMessage(WM_CLOSE) → winit exit → 线程 join
//!
//! winit 0.30 事实（源码查证）：pump_app_events 仅 macOS 实现——Windows 上
//! 「同线程混合泵」不可用，故编辑器 loop 必须独立线程（b-原）。

use std::sync::atomic::{AtomicIsize, Ordering};
use std::thread::JoinHandle;

use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, Ime, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::platform::windows::EventLoopBuilderExtWindows;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle, Win32WindowHandle};
use winit::window::{Window, WindowAttributes};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, EndPaint, PAINTSTRUCT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging as winm;

/// 宿主 HWND（宿主线程写、编辑器线程读）
static HOST_HWND: AtomicIsize = AtomicIsize::new(0);
/// 编辑器子窗 HWND（编辑器线程写、宿主线程读；0 = 未就绪）
static CHILD_HWND: AtomicIsize = AtomicIsize::new(0);
/// 编辑器线程起点（resumed 延迟观测用）
static T0: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// 布局：chrome 顶条 60px + 状态底条 40px，中央给编辑器子窗
const CHROME_TOP: i32 = 60;
const STATUS_BOTTOM: i32 = 40;

fn main() {
    println!("=== embed-poc：宿主 GetMessageW（主线程）+ 编辑器子窗独立 winit 线程 ===");
    let hwnd = create_host_window();
    if hwnd.is_null() {
        panic!("宿主窗口创建失败");
    }
    HOST_HWND.store(hwnd as isize, Ordering::SeqCst);
    println!("[host] 宿主窗口就绪");
    // 自查：窗口真实存在性与可见性（排查外部枚举不到的问题）
    unsafe {
        let mut title = [0u16; 64];
        let tl = winm::GetWindowTextW(hwnd, title.as_mut_ptr(), 64);
        let mut cls = [0u16; 64];
        let cl = winm::GetClassNameW(hwnd, cls.as_mut_ptr(), 64);
        let vis = winm::IsWindowVisible(hwnd);
        let t: String = String::from_utf16_lossy(&title[..tl.max(0) as usize]);
        let c: String = String::from_utf16_lossy(&cls[..cl.max(0) as usize]);
        println!("[host] self-check title=\"{t}\" class=\"{c}\" visible={vis}");
    }

    let handle: JoinHandle<()> = std::thread::Builder::new()
        .name("editor-loop".into())
        .spawn(editor_thread)
        .expect("spawn editor thread");

    // 编辑器子窗自治布局（resumed 内自按宿主客户区 SetWindowPos），宿主无需轮询等待；
    // 直接进消息循环（CrabPad 同款：GetMessageW + DispatchMessageW）
    let mut msg: winm::MSG = unsafe { std::mem::zeroed() };
    unsafe {
        while winm::GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            winm::TranslateMessage(&msg);
            winm::DispatchMessageW(&msg);
        }
    }
    let joined = handle.join().is_ok();
    println!(
        "[host] 编辑器线程 join={}（退出协调 {}）",
        joined,
        if joined { "OK" } else { "FAIL" }
    );
    println!("=== embed-poc 结束（渲染/焦点/输入/IME 请对照运行期日志人工确认）===");
}

fn create_host_window() -> HWND {
    unsafe {
        let hinstance = GetModuleHandleW(std::ptr::null());
        let class_name: Vec<u16> = "EmbedHostClass\0".encode_utf16().collect();
        let bg = CreateSolidBrush(0x00F0_F0F0); // 浅灰 chrome 区底色（COLORREF BGR）
        let wc = winm::WNDCLASSW {
            style: winm::CS_HREDRAW | winm::CS_VREDRAW,
            lpfnWndProc: Some(host_wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: std::ptr::null_mut(),
            hCursor: winm::LoadCursorW(std::ptr::null_mut(), winm::IDC_ARROW),
            hbrBackground: bg,
            lpszMenuName: std::ptr::null(),
            lpszClassName: class_name.as_ptr(),
        };
        if winm::RegisterClassW(&wc) == 0 {
            return std::ptr::null_mut();
        }
        let title: Vec<u16> = "embed-poc host\0".encode_utf16().collect();
        winm::CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            winm::WS_OVERLAPPEDWINDOW | winm::WS_VISIBLE,
            winm::CW_USEDEFAULT,
            winm::CW_USEDEFAULT,
            900,
            640,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinstance,
            std::ptr::null(),
        )
    }
}

unsafe extern "system" fn host_wndproc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    match msg {
        winm::WM_SIZE => {
            let cw = (lp & 0xFFFF) as i32;
            let ch = ((lp >> 16) & 0xFFFF) as i32;
            if cw > 0 && ch > 0 {
                sync_child_geometry(hwnd, &format!("WM_SIZE {cw}x{ch}"));
            }
            0
        }
        winm::WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            let _ = hdc;
            EndPaint(hwnd, &ps);
            0
        }
        winm::WM_DESTROY => {
            let child = CHILD_HWND.load(Ordering::SeqCst);
            if child != 0 {
                winm::PostMessageW(child as HWND, winm::WM_CLOSE, 0, 0);
                println!("[host] WM_DESTROY → 子窗已通知退出");
            }
            winm::PostQuitMessage(0);
            0
        }
        _ => unsafe { winm::DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// 宿主驱动编辑器子窗几何（跨线程 SetWindowPos：目标线程收 WM_WINDOWPOSCHANGED，
/// winit 转成 Resized 事件）
unsafe fn sync_child_geometry(host: HWND, why: &str) {
    let child = CHILD_HWND.load(Ordering::SeqCst);
    if child == 0 {
        println!("[host] 几何同步跳过（{why}）：子窗 HWND 未就绪");
        return;
    }
    let mut rc: RECT = std::mem::zeroed();
    if winm::GetClientRect(host, &mut rc) == 0 {
        return;
    }
    let cw = rc.right - rc.left;
    let ch = rc.bottom - rc.top;
    winm::SetWindowPos(
        child as HWND,
        std::ptr::null_mut(),
        0,
        CHROME_TOP,
        cw,
        ch - CHROME_TOP - STATUS_BOTTOM,
        winm::SWP_NOZORDER,
    );
    println!("[host] 几何同步（{why}）→ 子窗 0,{CHROME_TOP} {cw}x{}", ch - CHROME_TOP - STATUS_BOTTOM);
}

// ---------------- 编辑器（自研栈形态：独立线程自有 winit loop + wgpu） ----------------

struct EditorApp {
    window: Option<std::sync::Arc<Window>>,
    gpu: Option<Gpu>,
    color_idx: usize,
}

struct Gpu {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
}

const CLEAR_COLORS: &[[f64; 4]] = &[
    // 深蓝（编辑器默认）/ 深绿 / 暗红——按键 R/G/B 切换证明输入链路
    [0.10, 0.16, 0.28, 1.0],
    [0.10, 0.28, 0.16, 1.0],
    [0.30, 0.12, 0.12, 1.0],
];

fn editor_thread() {
    T0.set(std::time::Instant::now()).ok();
    let el = EventLoop::builder()
        .with_any_thread(true)
        .build()
        .expect("winit event loop（非主线程）");
    println!(
        "[editor] EventLoop build 耗时 {:.1}s",
        T0.get().unwrap().elapsed().as_secs_f64()
    );
    let mut app = EditorApp { window: None, gpu: None, color_idx: 0 };
    el.run_app(&mut app).expect("run_app");
    println!("[editor] winit loop 退出，编辑器线程结束");
}

impl EditorApp {
    fn render(&mut self) {
        let (Some(win), Some(gpu)) = (self.window.as_ref(), self.gpu.as_mut()) else {
            return;
        };
        let frame = match gpu.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) => f,
            wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            _ => return,
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut enc = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let color = CLEAR_COLORS[self.color_idx % CLEAR_COLORS.len()];
            let _pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: color[0],
                            g: color[1],
                            b: color[2],
                            a: color[3],
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        }
        gpu.queue.submit([enc.finish()]);
        gpu.queue.present(frame);
        let _ = win;
    }
}

impl ApplicationHandler for EditorApp {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        let host = HOST_HWND.load(Ordering::SeqCst);
        assert!(host != 0, "宿主 HWND 未就绪");
        // WS_CHILD 子窗：父 = 宿主 HWND（winit 0.30 with_parent_window，rwh_06 Win32 句柄）
        let handle = Win32WindowHandle::new(
            std::num::NonZeroIsize::new(host).expect("hwnd 非零"),
        );
        // 对照开关：EMBED=0 走顶层窗口（甄别 Vulkan+WS_CHILD 怪癖 vs 渲染代码问题）
        let embed = std::env::var("EMBED").map(|v| v != "0").unwrap_or(true);
        // SAFETY：父 HWND 由宿主线程在本线程 spawn 前创建，存活期覆盖子窗生命周期
        let base = Window::default_attributes()
            .with_title("editor-child")
            .with_inner_size(LogicalSize::new(400u32, 300u32));
        let attrs: WindowAttributes = if embed {
            unsafe { base.with_decorations(false).with_parent_window(Some(RawWindowHandle::Win32(handle))) }
        } else {
            base.with_decorations(true)
        };
        let win = el.create_window(attrs).expect("编辑器子窗");
        println!(
            "[editor] resumed t={:.1}s（create_window 完成）",
            T0.get().map(|t| t.elapsed().as_secs_f64()).unwrap_or(0.0)
        );
        // 子窗 HWND 回报宿主（后续 WM_SIZE 几何同步依赖）+ 编辑器线程自治布局
        //（不依赖宿主轮询时序——按宿主客户区一次 SetWindowPos）
        let child_hwnd: isize = if let RawWindowHandle::Win32(h) =
            win.window_handle().unwrap().as_raw()
        {
            let v = h.hwnd.get();
            CHILD_HWND.store(v, Ordering::SeqCst);
            v
        } else {
            0
        };
        let host = HOST_HWND.load(Ordering::SeqCst) as HWND;
        let mut rc: RECT = unsafe { std::mem::zeroed() };
        unsafe {
            if embed && child_hwnd != 0 && winm::GetClientRect(host, &mut rc) != 0 {
                let cw = rc.right - rc.left;
                let ch = rc.bottom - rc.top;
                winm::SetWindowPos(
                    child_hwnd as HWND,
                    std::ptr::null_mut(),
                    0,
                    CHROME_TOP,
                    cw,
                    ch - CHROME_TOP - STATUS_BOTTOM,
                    winm::SWP_NOZORDER,
                );
                println!("[editor] 自治布局 0,{CHROME_TOP} {cw}x{}", ch - CHROME_TOP - STATUS_BOTTOM);
            }
        }
        println!("[editor] 子窗创建成功（WS_CHILD 嵌入宿主）");

        // wgpu 初始化（与 gui Renderer::new_windowed 同姿势，Vulkan）
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::VULKAN,
            flags: wgpu::InstanceFlags::default(),
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
            backend_options: wgpu::BackendOptions::default(),
            display: None,
        });
        let window = std::sync::Arc::new(win);
        let surface = instance.create_surface(window.clone()).expect("surface");
        // 沙箱环境佐证：打印可用 adapter（lavapipe/llvmpipe = 软件 Vulkan；远程会话 GPU 不合成）
        let adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::VULKAN));
        for a in adapters {
            let info = a.get_info();
            println!("[editor] Vulkan adapter: {} ({:?})", info.name, info.device_type);
        }
        if unsafe { winm::GetSystemMetrics(winm::SM_REMOTESESSION) } != 0 {
            println!("[editor] !! 远程/沙箱会话（SM_REMOTESESSION≠0）：GPU 呈现合成可能受限");
        }
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            force_fallback_adapter: false,
            compatible_surface: Some(&surface),
            apply_limit_buckets: false,
        }))
        .expect("adapter");
        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("embed-poc"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default(),
                experimental_features: wgpu::ExperimentalFeatures::default(),
                memory_hints: wgpu::MemoryHints::MemoryUsage,
                trace: wgpu::Trace::Off,
            },
        ))
        .expect("device");
        let caps = surface.get_capabilities(&adapter);
        let (w, h): (u32, u32) = window.inner_size().into();
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: caps.formats[0],
            width: w.max(1),
            height: h.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode: caps.alpha_modes[0],
            color_space: wgpu::SurfaceColorSpace::default(),
            view_formats: vec![],
        };
        surface.configure(&device, &config);
        self.gpu = Some(Gpu { surface, device, queue, config });
        self.window = Some(window);
        self.render();
        println!("[editor] wgpu surface 就绪，首帧已出");
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: winit::window::WindowId, event: WindowEvent) {
        match event {
            WindowEvent::Resized(size) => {
                if let Some(gpu) = self.gpu.as_mut() {
                    gpu.config.width = size.width.max(1);
                    gpu.config.height = size.height.max(1);
                    gpu.surface.configure(&gpu.device, &gpu.config);
                    self.render();
                }
            }
            WindowEvent::RedrawRequested => self.render(),
            WindowEvent::Focused(f) => println!("[editor] Focused={f}（焦点切换到达）"),
            WindowEvent::CursorEntered { .. } => println!("[editor] 鼠标进入子窗"),
            WindowEvent::MouseInput { state, .. } => {
                if state == ElementState::Pressed {
                    println!("[editor] 鼠标点击到达");
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed {
                    if let PhysicalKey::Code(code) = event.physical_key {
                        match code {
                            KeyCode::KeyR => self.color_idx = 2,
                            KeyCode::KeyG => self.color_idx = 1,
                            KeyCode::KeyB => self.color_idx = 0,
                            _ => {}
                        }
                        println!("[editor] 键盘 {code:?}");
                        if let Some(w) = self.window.as_ref() {
                            w.request_redraw();
                        }
                    }
                }
            }
            WindowEvent::Ime(Ime::Commit(s)) => println!("[editor] IME 提交: {s}"),
            WindowEvent::Ime(Ime::Preedit(s, _)) => {
                if !s.is_empty() {
                    println!("[editor] IME 组词: {s}");
                }
            }
            WindowEvent::CloseRequested => {
                println!("[editor] CloseRequested → exit");
                el.exit();
            }
            _ => {}
        }
    }
}

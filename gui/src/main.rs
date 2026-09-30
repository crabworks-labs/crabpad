//! GUI 渲染自研 M1（路线设计 §5，分支 gui/renderer-poc）：
//! winit 窗口 + wgpu surface + cosmic-text 中文/西文混排 + Taffy 分栏。
//! 管线 = CPU 合成整帧（背景/分栏矩形/文字 src-over 混合）→ 单纹理上传 →
//! 全屏三角形采样。M1 刻意不上 glyph atlas/实例化管线（M2 再上），先把
//! 「受控栈端到端跑通 + 中文渲染质量 + 内存底账」钉住。
//! `--shot <path.bmp>`：渲染一帧回读落 BMP 后退出（延续主仓 --shot 回归方法论）。
//! `--mem`：M2.0 测量学模式——照常起窗口渲染 M1 场景，启动稳定 5s 后采样
//! 3 次（间隔 1s）取中位，打印 mem-report 单行报告后退出（见 mem.rs 口径说明）。
//!
//! cosmic-text 0.19 渲染配方（Buffer::draw 已删）：layout_runs() →
//! glyph.physical(offset, scale) → SwashCache::get_image(cache_key) →
//! 按 img.placement 混合 img.data（RGBA 直 alpha）。

use cosmic_text::{Attrs, Buffer, Color, FontSystem, Metrics, Shaping, SwashCache, Weight};
use gui_poc::ime::ImeState;
use taffy::prelude::*;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, Ime, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::{Window, WindowId};

fn main() {
    let mut shot: Option<String> = None;
    let mut mem_mode = false;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == "--shot" {
            shot = args.next();
        } else if a == "--mem" {
            mem_mode = true;
        }
    }
    let mut app = App::new(shot);
    let event_loop = EventLoop::new().expect("event loop");
    if mem_mode {
        std::thread::spawn(move || {
            // 启动稳定 5s（自进程起点计，与方案 §3 M2.0 节律一致）→ 3 次采样取中位。
            // 报告打印后直接 process::exit：wgpu 30/winit 0.30 在 Windows 的退出
            // 析构路径有概率段错误（实测约 1/3），测量工具的收口必须确定性。
            std::thread::sleep(std::time::Duration::from_secs(5));
            let mut ws = [0u64; 3];
            let mut pv = [0u64; 3];
            for i in 0..3 {
                let m = gui_poc::mem::sample_self().expect("psapi sample");
                ws[i] = m.ws;
                pv[i] = m.priv_bytes;
                if i < 2 {
                    std::thread::sleep(std::time::Duration::from_secs(1));
                }
            }
            println!("{}", gui_poc::mem::report_line(ws, pv));
            std::process::exit(0);
        });
    }
    event_loop.run_app(&mut app).expect("run");
}

/// CPU 帧缓冲（RGBA8，top-down）：背景/分栏/文字全部在此合成
struct Frame {
    w: u32,
    h: u32,
    px: Vec<u8>,
}

impl Frame {
    fn new(w: u32, h: u32, bg: [u8; 4]) -> Self {
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..w * h {
            px.extend_from_slice(&bg);
        }
        Self { w, h, px }
    }

    /// 不透明矩形填充（分栏底色）
    fn fill_rect(&mut self, x: i32, y: i32, w: u32, h: u32, c: [u8; 4]) {
        let x0 = x.max(0) as u32;
        let y0 = y.max(0) as u32;
        let x1 = (x0 + w).min(self.w);
        let y1 = (y0 + h).min(self.h);
        let count = (x1 - x0) as usize;
        for yy in y0..y1 {
            let row = ((yy * self.w + x0) * 4) as usize;
            for px in self.px[row..row + count * 4].chunks_exact_mut(4) {
                px.copy_from_slice(&c);
            }
        }
    }

    /// 文字覆盖混合（src-over：out = src*a + dst*(1-a)）
    fn blend_rect(&mut self, x: i32, y: i32, w: u32, h: u32, c: Color) {
        let ca = c.a() as u32;
        if ca == 0 {
            return;
        }
        let x0 = x.max(0) as u32;
        let y0 = y.max(0) as u32;
        let x1 = (x0 + w).min(self.w);
        let y1 = (y0 + h).min(self.h);
        let (cr, cg, cb) = (c.r() as u32, c.g() as u32, c.b() as u32);
        for yy in y0..y1 {
            let row = ((yy * self.w + x0) * 4) as usize;
            for xx in x0..x1 {
                let off = row + (xx - x0) as usize * 4;
                let p = &mut self.px[off..off + 4];
                let (dr, dg, db, da) = (p[0] as u32, p[1] as u32, p[2] as u32, p[3] as u32);
                p[0] = ((cr * ca + dr * (255 - ca)) / 255) as u8;
                p[1] = ((cg * ca + dg * (255 - ca)) / 255) as u8;
                p[2] = ((cb * ca + db * (255 - ca)) / 255) as u8;
                p[3] = ((255 * ca + da * (255 - ca)) / 255) as u8;
            }
        }
    }
}

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    /// 上传的合成帧（纹理 + 绑定组）；纹理带 COPY_SRC 供 --shot 回读
    frame_tex: Option<(wgpu::Texture, wgpu::BindGroup)>,
}

impl Gpu {
    fn new(window: std::sync::Arc<Window>) -> Self {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::all(),
            flags: wgpu::InstanceFlags::default(),
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
            backend_options: wgpu::BackendOptions::default(),
            display: None,
        });
        // winit 0.30 Window = Arc 克隆体：clone 出所有权 → Surface<'static>
        let surface = instance.create_surface(window.clone()).expect("surface");
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            force_fallback_adapter: false,
            compatible_surface: Some(&surface),
            apply_limit_buckets: false,
        }))
        .expect("adapter");
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                label: Some("gui-poc"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default(),
                experimental_features: wgpu::ExperimentalFeatures::default(),
                memory_hints: wgpu::MemoryHints::default(),
                trace: wgpu::Trace::Off,
        }))
        .expect("device");
        let (width, height): (u32, u32) = window.inner_size().into();
        let caps = surface.get_capabilities(&adapter);
        // 非 sRGB 格式优先：CPU 合成的是显示值，避免二次 OETF 亮化
        let pick = |f: wgpu::TextureFormat| {
            !matches!(
                f,
                wgpu::TextureFormat::Rgba8UnormSrgb | wgpu::TextureFormat::Bgra8UnormSrgb
            )
        };
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| pick(*f))
            .unwrap_or(caps.formats[0]);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space: wgpu::SurfaceColorSpace::default(),
            width: width.max(1),
            height: height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
        };
        surface.configure(&device, &config);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fs-triangle"),
            source: wgpu::ShaderSource::Wgsl(include_str!("tri.wgsl").into()),
        });
        let bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("frame"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("main"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("blit"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: config.format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("frame"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            device,
            queue,
            surface,
            config,
            pipeline,
            bind_group_layout,
            sampler,
            frame_tex: None,
        }
    }

    fn resize(&mut self, w: u32, h: u32) {
        self.config.width = w.max(1);
        self.config.height = h.max(1);
        self.surface.configure(&self.device, &self.config);
        self.frame_tex = None;
    }

    /// CPU 合成帧 → 纹理上传（恒 RGBA8Unorm：格式是语义位序，采样到
    /// Bgra target 时 GPU 自动按语义重排，无需手动换字节）
    fn upload_frame(&mut self, frame: &Frame) {
        let tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("frame"),
            size: wgpu::Extent3d {
                width: frame.w,
                height: frame.h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        // 每行 256 对齐的暂存拷贝
        let bytes_per_row = (frame.w * 4).next_multiple_of(256) as usize;
        let mut padded = vec![0u8; bytes_per_row * frame.h as usize];
        for row in 0..frame.h as usize {
            let src = &frame.px[row * frame.w as usize * 4..(row + 1) * frame.w as usize * 4];
            padded[row * bytes_per_row..row * bytes_per_row + src.len()].copy_from_slice(src);
        }
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &padded,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bytes_per_row as u32),
                rows_per_image: Some(frame.h),
            },
            wgpu::Extent3d {
                width: frame.w,
                height: frame.h,
                depth_or_array_layers: 1,
            },
        );
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("frame"),
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        self.frame_tex = Some((tex, bind));
    }

    fn render(&mut self) {
        let Some((_tex, bind)) = self.frame_tex.as_ref() else {
            return;
        };
        // wgpu 30：get_current_texture 返回枚举；present 移交 queue
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(st) => st,
            wgpu::CurrentSurfaceTexture::Suboptimal(st) => st,
            _ => return, // Timeout/Occluded/Outdated/Lost：本帧跳过（Resized 会重配）
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("draw") });
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("main"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, bind, &[]);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit([enc.finish()]);
        self.queue.present(frame);
    }

    /// --shot：回读上传的合成帧（CPU 字节序 RGBA）
    fn read_frame(&self) -> (u32, u32, Vec<u8>) {
        let (tex, _bind) = self.frame_tex.as_ref().expect("frame tex");
        let (w, h) = (self.config.width, self.config.height);
        let bytes_per_row = (w * 4).next_multiple_of(256) as usize;
        let staging = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("shot"),
            size: (bytes_per_row * h as usize) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("copy") });
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row as u32),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([enc.finish()]);
        let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let done2 = done.clone();
        staging
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| {
                if r.is_ok() {
                    done2.store(true, std::sync::atomic::Ordering::SeqCst);
                }
            });
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        assert!(
            done.load(std::sync::atomic::Ordering::SeqCst),
            "map not ready after wait"
        );
        let padded = staging
            .get_mapped_range(..)
            .expect("mapped")
            .to_vec();
        staging.unmap();
        // 剔除行对齐 padding
        let mut out = vec![0u8; (w * h * 4) as usize];
        for row in 0..h as usize {
            let src = &padded[row * bytes_per_row..row * bytes_per_row + w as usize * 4];
            out[row * w as usize * 4..(row + 1) * w as usize * 4].copy_from_slice(src);
        }
        (w, h, out)
    }
}

/// 文本样张（M1 固定：中文/西文/标点混排，验证 shaping 与字体回退）
const SAMPLE: &str = "CrabPad GUI 自研渲染 PoC — 第 M1 步\n\
                      中文 shaping 与字体回退验证：等宽代码 const x = 42; 与正文混排。\n\
                      The quick brown fox jumps over the lazy dog 0123456789 —— 2026。";

fn compose(frame: &mut Frame, font: &mut FontSystem, swash: &mut SwashCache, ime: &ImeState) {
    // Taffy 分栏：左栏固定 220px，右栏自适应
    let mut tree = TaffyTree::<()>::new();
    let sidebar = tree
        .new_leaf(Style {
            size: Size {
                width: length(220.0),
                height: percent(1.0),
            },
            ..Default::default()
        })
        .expect("leaf");
    let main = tree
        .new_leaf(Style {
            flex_grow: 1.0, // 占据分栏剩余宽度（否则 auto 宽 = 0，逐字换行）
            ..Default::default()
        })
        .expect("leaf");
    let root = tree
        .new_with_children(
            Style {
                display: Display::Flex,
                flex_direction: FlexDirection::Row,
                size: Size {
                    width: length(frame.w as f32),
                    height: length(frame.h as f32),
                },
                ..Default::default()
            },
            &[sidebar, main],
        )
        .expect("root");
    tree.compute_layout(
        root,
        Size {
            width: AvailableSpace::Definite(frame.w as f32),
            height: AvailableSpace::Definite(frame.h as f32),
        },
    )
    .expect("layout");
    let side = *tree.layout(sidebar).expect("layout");
    let mainl = *tree.layout(main).expect("layout");

    frame.fill_rect(0, 0, frame.w, frame.h, [24, 26, 31, 255]); // 深底
    frame.fill_rect(
        side.location.x.round() as i32,
        side.location.y.round() as i32,
        side.size.width.round() as u32,
        side.size.height.round() as u32,
        [44, 48, 56, 255],
    );

    // 文字：右栏内 24px 混排（layout_runs + SwashCache 光栅化）
    let mut buffer = Buffer::new(
        font,
        Metrics {
            font_size: 24.0,
            line_height: 34.0,
        },
    );
    buffer.set_size(Some(mainl.size.width - 48.0), Some(mainl.size.height - 48.0));
    buffer.set_text(
        SAMPLE,
        &Attrs::new().weight(Weight::NORMAL),
        Shaping::Advanced,
        None,
    );
    buffer.shape_until_scroll(font, false);
    let ox = mainl.location.x.round() + 24.0;
    let oy = mainl.location.y.round() + 24.0;
    let default_color = Color::rgba(0xE6, 0xE6, 0xE6, 0xFF);
    for run in buffer.layout_runs() {
        for glyph in run.glyphs {
            let color = glyph.color_opt.unwrap_or(default_color);
            let physical = glyph.physical((ox, oy + run.line_y), 1.0);
            // with_pixels：官方像素通道（Mask=1B 覆盖率 / Color=RGBA 自动分派，
            // 坐标已按基线向上位图约定折算），回调给 (物理x偏移, 物理y偏移, 色)
            swash.with_pixels(font, physical.cache_key, color, |px, py, c| {
                frame.blend_rect(physical.x + px, physical.y + py, 1, 1, c);
            });
        }
    }

    // SP1 IME spike 行：样张下方，组合段（preedit）加下划线内联渲染
    let ime_baseline = oy + 34.0 * 3.0 + 40.0;
    let line = if ime.preedit.is_empty() {
        ime.prefix_line()
    } else {
        format!("{}▸{}◂", ime.prefix_line(), ime.preedit)
    };
    let mut buf2 = Buffer::new(font, Metrics { font_size: 24.0, line_height: 34.0 });
    buf2.set_size(Some(mainl.size.width - 48.0), Some(68.0));
    buf2.set_text(&line, &Attrs::new().weight(Weight::NORMAL), Shaping::Advanced, None);
    buf2.shape_until_scroll(font, false);
    for run in buf2.layout_runs() {
        for glyph in run.glyphs {
            let color = glyph.color_opt.unwrap_or(default_color);
            let physical = glyph.physical((ox, ime_baseline + run.line_y - 34.0), 1.0);
            swash.with_pixels(font, physical.cache_key, color, |px, py, c| {
                frame.blend_rect(physical.x + px, physical.y + py, 1, 1, c);
            });
        }
    }
    if !ime.preedit.is_empty() {
        let w_pre = measure(font, &format!("{}▸", ime.prefix_line()));
        let w_mid = measure(font, &ime.preedit);
        frame.fill_rect(
            (ox + w_pre) as i32,
            (ime_baseline + 4.0) as i32,
            w_mid as u32,
            2,
            [0x6A, 0x9F, 0xFF, 0xFF],
        );
    }
}

/// 文本宽度测量（shaping 后逐字形 advance 求和），IME 下划线/候选窗锚定用
fn measure(font: &mut FontSystem, text: &str) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let mut buffer = Buffer::new(font, Metrics { font_size: 24.0, line_height: 34.0 });
    buffer.set_size(Some(1e6), Some(34.0));
    buffer.set_text(text, &Attrs::new().weight(Weight::NORMAL), Shaping::Advanced, None);
    buffer.shape_until_scroll(font, false);
    buffer.layout_runs().flat_map(|r| r.glyphs).map(|g| g.w).sum()
}

/// IME 候选窗锚点（物理像素）：组合段内光标处；无组合态则取已上屏文本末尾。
/// 坐标复用 compose 的固定分栏（侧栏 220 + 内边距 24），ime 行基线 = 样张三行后。
fn ime_caret(font: &mut FontSystem, ime: &ImeState) -> (f32, f32) {
    let ox = 220.0 + 24.0;
    let baseline = 24.0 + 34.0 * 3.0 + 40.0;
    let w_pre = measure(font, &format!("{}▸", ime.prefix_line()));
    let caret = ime.caret_byte_pos();
    let w_mid = measure(font, ime.preedit.get(..caret).unwrap_or(&ime.preedit));
    (ox + w_pre + w_mid, baseline)
}

/// 把 IME 候选窗锚定到组合光标处（物理像素；winit 内部换算 DIP）
fn sync_ime_area(g: &mut GuiState) {
    let (cx, cy) = ime_caret(&mut g.font, &g.ime);
    g.window.set_ime_cursor_area(
        winit::dpi::PhysicalPosition::new(cx as i32, (cy + 6.0) as i32),
        winit::dpi::PhysicalSize::new(2u32, 34u32),
    );
}

fn write_bmp(path: &str, w: u32, h: u32, px: &[u8]) {
    use std::io::Write;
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
    out.extend_from_slice(&2835u32.to_le_bytes()); // 72dpi
    out.extend_from_slice(&2835u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    // RGBA(top-down) → BGR 行（bottom-up）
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

struct App {
    shot: Option<String>,
    gui: Option<GuiState>,
}

struct GuiState {
    window: std::sync::Arc<Window>,
    gpu: Gpu,
    font: FontSystem,
    swash: SwashCache,
    frame_done: bool,
    ime: ImeState,
}

impl App {
    fn new(shot: Option<String>) -> Box<Self> {
        Box::new(Self { shot, gui: None })
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        let attrs = Window::default_attributes()
            .with_title("CrabPad GUI PoC — M1")
            .with_inner_size(winit::dpi::LogicalSize::new(960.0, 560.0));
        let window = std::sync::Arc::new(el.create_window(attrs).expect("window"));
        window.set_ime_allowed(true); // SP1：开启 IME 事件流（Enabled/Preedit/Commit/Disabled）
        let gpu = Gpu::new(window.clone());
        self.gui = Some(GuiState {
            window,
            gpu,
            font: FontSystem::new(),
            swash: SwashCache::new(),
            frame_done: false,
            ime: ImeState::default(),
        });
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(g) = self.gui.as_mut() else { return };
        if id != g.window.id() {
            return;
        }
        match event {
            WindowEvent::CloseRequested => el.exit(),
            // SP1：IME 事件流——组合态/上屏/光标锚定
            WindowEvent::Ime(Ime::Enabled) => {
                eprintln!("ime: enabled");
                sync_ime_area(g);
            }
            WindowEvent::Ime(Ime::Preedit(text, cursor)) => {
                g.ime.set_preedit(&text, cursor);
                sync_ime_area(g);
                g.frame_done = false;
                g.window.request_redraw();
            }
            WindowEvent::Ime(Ime::Commit(text)) => {
                eprintln!("ime: commit {text:?}");
                g.ime.commit(&text);
                sync_ime_area(g); // 上屏后锚点跟到已提交文本尾，否则下次组合候选窗丢失
                g.frame_done = false;
                g.window.request_redraw();
            }
            WindowEvent::Ime(Ime::Disabled) => {
                // 上屏后 TSF 可能自动关闭 IME（表现为"要再点一下才能输入"）——
                // 立即重新允许并同步锚点，保持 IME 常开
                eprintln!("ime: disabled -> re-allow");
                g.ime.clear_preedit();
                g.window.set_ime_allowed(true);
                sync_ime_area(g);
                g.frame_done = false;
                g.window.request_redraw();
            }
            // 直打字符（无组合态时）+ Backspace
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed {
                    use winit::keyboard::{Key, NamedKey};
                    let mut changed = false;
                    match &event.logical_key {
                        Key::Named(NamedKey::Backspace) => {
                            g.ime.backspace();
                            changed = true;
                        }
                        Key::Named(_) => {}
                        _ => {
                            if g.ime.preedit.is_empty() {
                                if let Some(t) = &event.text {
                                    g.ime.commit(t.as_str());
                                    changed = true;
                                }
                            }
                        }
                    }
                    if changed {
                        sync_ime_area(g);
                        g.frame_done = false;
                        g.window.request_redraw();
                    }
                }
            }
            WindowEvent::Resized(size) => {
                g.gpu.resize(size.width, size.height);
                g.frame_done = false;
                g.window.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                if g.frame_done {
                    return;
                }
                let (w, h): (u32, u32) = g.window.inner_size().into();
                let mut frame = Frame::new(w.max(1), h.max(1), [24, 26, 31, 255]);
                compose(&mut frame, &mut g.font, &mut g.swash, &g.ime);
                g.gpu.upload_frame(&frame);
                g.gpu.render();
                g.frame_done = true;
                if let Some(path) = self.shot.clone() {
                    let (rw, rh, data) = g.gpu.read_frame();
                    write_bmp(&path, rw, rh, &data);
                    println!("shot: saved {path}");
                    el.exit();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _el: &ActiveEventLoop) {
        if let Some(g) = self.gui.as_mut() {
            if !g.frame_done {
                g.window.request_redraw();
            }
        }
    }
}

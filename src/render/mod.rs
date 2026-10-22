//! M2.1 管线 v2：背景层 / 文本层 / 图像层三个实例化 quad 管线 + 字形图集 + 图像图集。
//!
//! 与 M1 的差别（性能动机见设计规格 §5 M2.1）：
//! - M1 = 整帧 CPU 合成（每字形逐像素 blend）→ 全帧 padded 拷贝 → 单纹理 blit；
//! - v2 = 场景层只产出实例（背景矩形 + 字形 quad + 图像 quad），脏行才回传；
//!   字形位图进图集只光栅化一次；滚动 = 16B uniform 平移，实例零重建。
//! 光标/选区/下划线等都只是背景层矩形，未来控件层直接复用同一实例格式。
//!
//! 三层共享一套 bind group layout（uniform + 字形图集 + 最近邻采样器 +
//! 图像图集 + 线性采样器）与同一实例格式（48B），差异只在 fragment 入口与
//! blend：背景不透明直写，文本/图像预乘 src-over。图像层用线性过滤——
//! 图会被缩放（字形不会），uv 已在 CPU 侧内缩半纹素以免插到相邻条目。

mod atlas;
pub mod image;
mod scene;
pub mod theme;

pub use atlas::{GlyphAtlas, ATLAS_SIZE};
pub use image::{
    asset_of, intrinsic_of, note_src, take_requests, Asset, ImageAtlas, ImageLoader, IMG_ATLAS_SIZE,
};
pub use scene::{
    instances_to_bytes, push_instances, ImageSpec, LineSpec, QuadInstance, Scene, SceneStats,
    MIN_LINE_CAPACITY,
};
pub use theme::Theme;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SceneDraw {
    Quad(usize),
    Text(usize),
    /// 第十一批：图像实例（索引图像层缓冲），与 Quad/Text 同层叠序交错绘制
    Image(usize),
    /// A3.3：GPU scissor 状态切换（None = 撤销裁剪）。矩形为帧坐标 [x,y,w,h]，
    /// 绘制时钳到目标尺寸；空矩形表示其后的绘制全部跳过。
    Clip(Option<[f32; 4]>),
}

/// 帧坐标 clip → wgpu scissor（像素整数、钳在目标内）。
/// 返回 None = 空裁剪（其后绘制应全部跳过，scissor 不能设 0 宽高）。
///
/// 取整方向：左/上 `floor`、右/下 `ceil`——宁可多画 1px 也不要在半像素
/// 边界把内容切掉一条（文本 origin 与矩形边常在不同舍入方向上）。
fn scissor_rect(clip: [f32; 4], width: u32, height: u32) -> Option<(u32, u32, u32, u32)> {
    let x0 = clip[0].max(0.0).floor();
    let y0 = clip[1].max(0.0).floor();
    let x1 = (clip[0] + clip[2]).min(width as f32).ceil();
    let y1 = (clip[1] + clip[3]).min(height as f32).ceil();
    if !(x1 > x0 && y1 > y0) {
        return None;
    }
    Some((x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32))
}

use std::sync::Arc;
use std::time::Instant;

use wgpu::{
    BindGroupLayoutEntry, BindingType, BlendComponent, BlendFactor, BlendOperation, BlendState,
    BufferBindingType, BufferDescriptor, BufferUsages, ColorTargetState, ColorWrites,
    CommandEncoderDescriptor, DeviceDescriptor, FragmentState, InstanceDescriptor, LoadOp,
    MultisampleState, Operations, PipelineCompilationOptions, PipelineLayoutDescriptor,
    PrimitiveState, RenderPassColorAttachment, RenderPassDescriptor, RenderPipelineDescriptor,
    RequestAdapterOptions, SamplerBindingType, SamplerDescriptor, ShaderModuleDescriptor,
    ShaderSource, ShaderStages, StoreOp, SurfaceColorSpace, SurfaceConfiguration, TextureFormat,
    TextureSampleType, TextureUsages, TextureViewDimension, VertexState, VertexStepMode,
};

const INSTANCE_ATTRS: [wgpu::VertexAttribute; 3] =
    wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4];

/// 每帧统计（gate 出数与诊断）。
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameStats {
    pub lines: u32,
    pub slots: u32,
    pub used: u32,
    pub shaped_lines: u32,
    /// 只重着色（零 shaping）的行数
    pub painted_lines: u32,
    pub dirty_slots: u32,
    pub upload_bytes: u64,
    pub full_upload: bool,
    pub bg_quads: u32,
    pub atlas_hits: u64,
    pub atlas_misses: u64,
    pub atlas_resets: u64,
    /// 本帧图像层实例数
    pub img_quads: u32,
    /// 图像页内已占字节（内存底账）
    pub img_atlas_bytes: u32,
    pub img_uploads: u64,
}

#[derive(Clone, Copy, PartialEq)]
struct Uniforms {
    viewport: [f32; 2],
    offset: [f32; 2],
}

fn uniform_bytes(u: &Uniforms) -> [u8; 16] {
    let mut b = [0u8; 16];
    for (i, v) in u.viewport.iter().chain(u.offset.iter()).enumerate() {
        b[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    b
}

pub struct Renderer {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    surface: Option<wgpu::Surface<'static>>,
    config: SurfaceConfiguration,
    bg_pipeline: wgpu::RenderPipeline,
    text_pipeline: wgpu::RenderPipeline,
    img_pipeline: wgpu::RenderPipeline,
    uniform_buf: wgpu::Buffer,
    uniform_bg_buf: wgpu::Buffer,
    uniform_last: Option<(Uniforms, Uniforms)>,
    bind_group: wgpu::BindGroup,
    bind_group_bg: wgpu::BindGroup,
    pub atlas: GlyphAtlas,
    /// 图像图集（解码位图的 GPU 侧副本；与字形图集分开——过滤方式与生命周期都不同）
    pub images: ImageAtlas,
    line_buf: Option<wgpu::Buffer>,
    line_capacity: u32,
    line_draw: u32,
    line_needs_full: bool,
    bg_buf: Option<wgpu::Buffer>,
    bg_capacity: u32,
    bg_draw: u32,
    img_buf: Option<wgpu::Buffer>,
    img_capacity: u32,
    img_draw: u32,
    draw_order: Option<Vec<SceneDraw>>,
    text_ranges: Vec<(u32, u32)>,
    offscreen: Option<(wgpu::Texture, wgpu::TextureView)>,
    /// 实例序列化复用缓冲（避免每帧/每键分配）
    upload_scratch: Vec<u8>,
    clear: wgpu::Color,
}

impl Renderer {
    /// 窗口路径：surface 按非 sRGB 优先（CPU/图集色彩都不经二次 OETF）。
    pub fn new_windowed(window: Arc<winit::window::Window>) -> Self {
        let instance = wgpu::Instance::new(InstanceDescriptor {
            backends: wgpu::Backends::all(),
            flags: wgpu::InstanceFlags::default(),
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
            backend_options: wgpu::BackendOptions::default(),
            display: None,
        });
        let surface = instance.create_surface(window.clone()).expect("surface");
        let adapter = pollster::block_on(instance.request_adapter(&RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            force_fallback_adapter: false,
            compatible_surface: Some(&surface),
            apply_limit_buckets: false,
        }))
        .expect("adapter");
        let (device, queue) = Self::device(&adapter);
        let (width, height): (u32, u32) = window.inner_size().into();
        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| {
                !matches!(
                    f,
                    TextureFormat::Rgba8UnormSrgb | TextureFormat::Bgra8UnormSrgb
                )
            })
            .unwrap_or(caps.formats[0]);
        let config = SurfaceConfiguration {
            usage: TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space: SurfaceColorSpace::default(),
            width: width.max(1),
            height: height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
        };
        surface.configure(&device, &config);
        let mut r = Self::build(device, queue, format);
        r.surface = Some(surface);
        r
    }

    /// 离屏路径（--bench / --shot 回读）：同一套管线，Rgba8Unorm 目标。
    pub fn new_offscreen(width: u32, height: u32) -> Self {
        let instance = wgpu::Instance::new(InstanceDescriptor {
            backends: wgpu::Backends::all(),
            flags: wgpu::InstanceFlags::default(),
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
            backend_options: wgpu::BackendOptions::default(),
            display: None,
        });
        let adapter = pollster::block_on(instance.request_adapter(&RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        }))
        .expect("adapter");
        let (device, queue) = Self::device(&adapter);
        let mut r = Self::build(device, queue, TextureFormat::Rgba8Unorm);
        r.config.width = width.max(1);
        r.config.height = height.max(1);
        r
    }

    fn device(adapter: &wgpu::Adapter) -> (wgpu::Device, wgpu::Queue) {
        pollster::block_on(adapter.request_device(&DeviceDescriptor {
            label: Some("gui-poc-v2"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            experimental_features: wgpu::ExperimentalFeatures::default(),
            // M4 底盘削减：省内存分配策略（staging buffer 复用激进回收）
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            trace: wgpu::Trace::Off,
        }))
        .expect("device")
    }

    fn build(device: wgpu::Device, queue: wgpu::Queue, format: TextureFormat) -> Self {
        let atlas = GlyphAtlas::new(&device);
        let images = ImageAtlas::new(&device);
        let sampler = device.create_sampler(&SamplerDescriptor {
            label: Some("atlas"),
            // 最近邻：图集按整数字形矩形 1:1 对齐，采样点落在 texel 中心 → 逐像素一致
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        // 图像层用线性过滤：`<img>` 的目标盒与位图尺寸通常不等（CSS 缩放），
        // 最近邻会把细节打成马赛克；uv 已在 CPU 侧内缩半纹素，插值越不出条目边界。
        let img_sampler = device.create_sampler(&SamplerDescriptor {
            label: Some("image-atlas"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        // 两层各一份 uniform：文本层带 scroll（平移），背景层恒 0 偏移
        // （chrome 不随滚动移动；同布局两份绑定组，代价 = 16B + 一次 set_bind_group）
        let mk_uniform = |label: &str| {
            device.create_buffer(&BufferDescriptor {
                label: Some(label),
                size: 16,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let uniform_buf = mk_uniform("uniforms-text");
        let uniform_bg_buf = mk_uniform("uniforms-bg");
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene"),
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::VERTEX,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: true },
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 2,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(SamplerBindingType::Filtering),
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 3,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: true },
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 4,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let mk_group = |buf: &wgpu::Buffer| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("scene"),
                layout: &bind_group_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(atlas.view()),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(images.view()),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::Sampler(&img_sampler),
                    },
                ],
            })
        };
        let bind_group = mk_group(&uniform_buf);
        let bind_group_bg = mk_group(&uniform_bg_buf);
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("quad"),
            source: ShaderSource::Wgsl(include_str!("quad.wgsl").into()),
        });
        let layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("scene"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let vertex = VertexState {
            module: &shader,
            entry_point: Some("vs"),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: QuadInstance::STRIDE as u64,
                step_mode: VertexStepMode::Instance,
                attributes: &INSTANCE_ATTRS,
            })],
            compilation_options: PipelineCompilationOptions::default(),
        };
        let make = |label: &str, fs: &str, blend: Option<BlendState>| {
            device.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: vertex.clone(),
                fragment: Some(FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    targets: &[Some(ColorTargetState {
                        format,
                        blend,
                        write_mask: ColorWrites::ALL,
                    })],
                    compilation_options: PipelineCompilationOptions::default(),
                }),
                primitive: PrimitiveState::default(),
                depth_stencil: None,
                multisample: MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let bg_pipeline = make("quad-bg", "fs_bg", Some(BlendState {
            color: BlendComponent { src_factor: BlendFactor::One, dst_factor: BlendFactor::OneMinusSrcAlpha, operation: BlendOperation::Add },
            alpha: BlendComponent { src_factor: BlendFactor::One, dst_factor: BlendFactor::OneMinusSrcAlpha, operation: BlendOperation::Add },
        }));
        // 预乘 src-over：fs_text 输出 (rgb*a, a)，与 M1 直 alpha CPU blend 数学等价
        let text_pipeline = make(
            "quad-text",
            "fs_text",
            Some(BlendState {
                color: BlendComponent {
                    src_factor: BlendFactor::One,
                    dst_factor: BlendFactor::OneMinusSrcAlpha,
                    operation: BlendOperation::Add,
                },
                alpha: BlendComponent {
                    src_factor: BlendFactor::One,
                    dst_factor: BlendFactor::OneMinusSrcAlpha,
                    operation: BlendOperation::Add,
                },
            }),
        );
        // 图像层与文本层同一混合态（fs_img 也输出预乘），只是采样源换成图像图集
        let img_pipeline = make(
            "quad-img",
            "fs_img",
            Some(BlendState {
                color: BlendComponent {
                    src_factor: BlendFactor::One,
                    dst_factor: BlendFactor::OneMinusSrcAlpha,
                    operation: BlendOperation::Add,
                },
                alpha: BlendComponent {
                    src_factor: BlendFactor::One,
                    dst_factor: BlendFactor::OneMinusSrcAlpha,
                    operation: BlendOperation::Add,
                },
            }),
        );
        Self {
            device,
            queue,
            surface: None,
            config: SurfaceConfiguration {
                usage: TextureUsages::RENDER_ATTACHMENT,
                format,
                color_space: SurfaceColorSpace::default(),
                width: 1,
                height: 1,
                present_mode: wgpu::PresentMode::Fifo,
                desired_maximum_frame_latency: 2,
                alpha_mode: wgpu::CompositeAlphaMode::Auto,
                view_formats: vec![],
            },
            bg_pipeline,
            text_pipeline,
            img_pipeline,
            uniform_buf,
            uniform_bg_buf,
            uniform_last: None,
            bind_group,
            bind_group_bg,
            atlas,
            images,
            line_buf: None,
            line_capacity: 0,
            line_draw: 0,
            line_needs_full: true,
            bg_buf: None,
            bg_capacity: 0,
            bg_draw: 0,
            img_buf: None,
            img_capacity: 0,
            img_draw: 0,
            draw_order: None,
            text_ranges: Vec::new(),
            offscreen: None,
            upload_scratch: Vec::new(),
            clear: wgpu::Color {
                r: 0.094,
                g: 0.102,
                b: 0.122,
                a: 1.0,
            },
        }
    }

    pub fn resize(&mut self, w: u32, h: u32) {
        self.config.width = w.max(1);
        self.config.height = h.max(1);
        if let Some(s) = &self.surface {
            s.configure(&self.device, &self.config);
        }
        self.offscreen = None;
    }

    pub fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    pub fn set_draw_order(&mut self, order: Vec<SceneDraw>) {
        self.draw_order = Some(order);
    }

    pub fn set_clear(&mut self, c: [f32; 4]) {
        self.clear = wgpu::Color {
            r: c[0] as f64,
            g: c[1] as f64,
            b: c[2] as f64,
            a: c[3] as f64,
        };
    }

    /// 场景 → GPU：脏行/整块实例回传 + 背景层 + uniform（滚动）更新。
    /// 字形 shaping/光栅化在 `Scene::set_lines` 阶段完成，这里只做上传与编码。
    /// 返回本帧 CPU 侧统计（不含 GPU 执行时间）。
    pub fn upload(&mut self, scene: &mut Scene) -> FrameStats {
        let at = Instant::now();
        let mut st = FrameStats::default();

        // 行槽位缓冲（容量不足 → 重建 + 强制全量）。
        // 分配容量与绘制数分离：wgpu 不允许零尺寸缓冲故容量下限 1，
        // 但 draw 必须用真实槽位数——否则清空全部行后仍会把旧缓冲
        // 头部的残留字形画出来（有行 → 空 → 有行 场景复现）。
        let total = scene.total_slots();
        let capacity = total.max(1);
        if self.line_capacity < capacity {
            self.line_capacity = capacity;
            self.line_buf = Some(self.device.create_buffer(&BufferDescriptor {
                label: Some("line-instances"),
                size: self.line_capacity as u64 * QuadInstance::STRIDE as u64,
                usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
            self.line_needs_full = true;
        }
        let scene_layout_dirty = scene.take_layout_dirty();
        let full = self.line_needs_full || scene_layout_dirty;
        // 序列化复用同一 scratch（避免每次分配；脏行路径最坏 3KB/行）
        let mut scratch = std::mem::take(&mut self.upload_scratch);
        {
            let buf = self.line_buf.as_ref().expect("line buf");
            if full {
                scratch.clear();
                scratch.reserve(scene.total_slots() as usize * QuadInstance::STRIDE);
                for slot in scene.lines.iter() {
                    push_instances(&mut scratch, &slot.instances);
                }
                if !scratch.is_empty() {
                    self.queue.write_buffer(buf, 0, &scratch);
                }
                st.upload_bytes += scratch.len() as u64;
                st.full_upload = true;
                self.line_needs_full = false;
                scene.clear_dirty();
            } else {
                for (i, slot) in scene.lines.iter().enumerate() {
                    if !scene.is_dirty(i) || slot.instances.is_empty() {
                        continue;
                    }
                    scratch.clear();
                    push_instances(&mut scratch, &slot.instances);
                    self.queue.write_buffer(
                        buf,
                        slot.offset as u64 * QuadInstance::STRIDE as u64,
                        &scratch,
                    );
                    st.upload_bytes += scratch.len() as u64;
                    st.dirty_slots += 1;
                }
                scene.clear_dirty();
            }
        }
        self.line_draw = total;
        self.text_ranges.clear();
        self.text_ranges.extend(scene.lines.iter().map(|line| (line.offset, line.offset + line.used)));

        // 背景层
        if scene.take_bg_dirty() {
            let n = scene.bg().len();
            if self.bg_capacity < n as u32 {
                self.bg_capacity = n as u32;
                self.bg_buf = Some(self.device.create_buffer(&BufferDescriptor {
                    label: Some("bg-instances"),
                    size: (self.bg_capacity.max(1) as u64) * QuadInstance::STRIDE as u64,
                    usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
            }
            if n > 0 {
                let bytes = instances_to_bytes(scene.bg());
                self.queue
                    .write_buffer(self.bg_buf.as_ref().expect("bg buf"), 0, &bytes);
                st.upload_bytes += bytes.len() as u64;
            }
            st.bg_quads = n as u32;
            self.bg_draw = n as u32;
        }

        // 图像层（第十一批）：与背景层同款「整块重传、仅变化时才传」。图数量级是
        // 个位到几十（图标/截图），既不需要行级脏区间，也不值得为其加复杂度。
        if scene.take_img_dirty() {
            let n = scene.img().len();
            if self.img_capacity < n as u32 {
                self.img_capacity = n as u32;
                self.img_buf = Some(self.device.create_buffer(&BufferDescriptor {
                    label: Some("img-instances"),
                    size: (self.img_capacity.max(1) as u64) * QuadInstance::STRIDE as u64,
                    usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
            }
            if n > 0 {
                let bytes = instances_to_bytes(scene.img());
                self.queue
                    .write_buffer(self.img_buf.as_ref().expect("img buf"), 0, &bytes);
                st.upload_bytes += bytes.len() as u64;
            }
            st.img_quads = n as u32;
            self.img_draw = n as u32;
        }

        // uniform：视口 + 整层平移。文本层吃 scroll（滚动 = 16B 平移），
        // 背景层（chrome）恒 0 偏移——两者各一份，同布局两份绑定组
        let viewport = [self.config.width as f32, self.config.height as f32];
        let u_text = Uniforms {
            viewport,
            offset: scene.scroll,
        };
        let u_bg = Uniforms {
            viewport,
            offset: [0.0, 0.0],
        };
        if self.uniform_last != Some((u_text, u_bg)) {
            self.queue
                .write_buffer(&self.uniform_buf, 0, &uniform_bytes(&u_text));
            self.queue
                .write_buffer(&self.uniform_bg_buf, 0, &uniform_bytes(&u_bg));
            self.uniform_last = Some((u_text, u_bg));
        }

        self.upload_scratch = scratch;

        st.lines = scene.stats.lines;
        st.slots = scene.stats.slots;
        st.used = scene.stats.used;
        st.shaped_lines = scene.stats.shaped_lines;
        st.painted_lines = scene.stats.painted_lines;
        st.atlas_hits = self.atlas.hits;
        st.atlas_misses = self.atlas.misses;
        st.atlas_resets = self.atlas.resets;
        st.upload_bytes += self.atlas.bytes_uploaded;
        st.img_uploads = self.images.uploads;
        st.img_atlas_bytes = self.images.used_bytes() as u32;
        let _ = at.elapsed();
        st
    }

    /// 单个 render pass 内按 `draw_order` 交错三层（背景 / 文本 / 图像）并提交。
    pub fn draw(&self, view: &wgpu::TextureView) {
        let mut enc = self
            .device
            .create_command_encoder(&CommandEncoderDescriptor { label: Some("scene") });
        {
            let mut pass = enc.begin_render_pass(&RenderPassDescriptor {
                label: Some("scene"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(self.clear),
                        store: StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let (vw, vh) = (self.config.width, self.config.height);
            // A3.3：scissor 状态随 Clip op 切换；None = 空裁剪（跳过绘制）。
            // 初始态 = 全屏（render pass 缺省 scissor 即全屏，无需显式设置）。
            let mut scissor: Option<(u32, u32, u32, u32)> = Some((0, 0, vw, vh));
            if let Some(order) = &self.draw_order {
                let mut last = None;
                for item in order {
                    if let SceneDraw::Clip(clip) = *item {
                        let next = match clip {
                            None => Some((0, 0, vw, vh)),
                            Some(r) => scissor_rect(r, vw, vh),
                        };
                        if next != scissor {
                            if let Some((x, y, w, h)) = next {
                                pass.set_scissor_rect(x, y, w, h);
                            }
                            scissor = next;
                        }
                        continue;
                    }
                    if scissor.is_none() {
                        continue;
                    }
                    let (layer, range) = match *item {
                        SceneDraw::Quad(i) if i < self.bg_draw as usize => (0, i as u32..i as u32 + 1),
                        SceneDraw::Text(i) => match self.text_ranges.get(i) {
                            Some(&(start, end)) if end > start => (1, start..end),
                            _ => continue,
                        },
                        SceneDraw::Image(i) if i < self.img_draw as usize => {
                            (2, i as u32..i as u32 + 1)
                        }
                        _ => continue,
                    };
                    if last != Some(layer) {
                        // 层 → (实例缓冲, 绑定组, 管线)。图像层与背景层共用 0 偏移
                        // uniform（chrome 与宿主层都不靠 uniform 滚动，滚动已进 rects）。
                        let (buf, bind, pipeline) = match layer {
                            0 => (self.bg_buf.as_ref(), &self.bind_group_bg, &self.bg_pipeline),
                            2 => (self.img_buf.as_ref(), &self.bind_group_bg, &self.img_pipeline),
                            _ => (self.line_buf.as_ref(), &self.bind_group, &self.text_pipeline),
                        };
                        let Some(buf) = buf else { continue };
                        pass.set_bind_group(0, bind, &[]);
                        pass.set_pipeline(pipeline);
                        pass.set_vertex_buffer(0, buf.slice(..));
                        last = Some(layer);
                    }
                    pass.draw(0..6, range);
                }
            } else {
                if let Some(bg) = &self.bg_buf {
                    if self.bg_draw > 0 {
                        pass.set_bind_group(0, &self.bind_group_bg, &[]);
                        pass.set_pipeline(&self.bg_pipeline);
                        pass.set_vertex_buffer(0, bg.slice(..));
                        pass.draw(0..6, 0..self.bg_draw);
                    }
                }
                if let Some(img) = &self.img_buf {
                    if self.img_draw > 0 {
                        pass.set_bind_group(0, &self.bind_group_bg, &[]);
                        pass.set_pipeline(&self.img_pipeline);
                        pass.set_vertex_buffer(0, img.slice(..));
                        pass.draw(0..6, 0..self.img_draw);
                    }
                }
                if let Some(ln) = &self.line_buf {
                    if self.line_draw > 0 {
                        pass.set_bind_group(0, &self.bind_group, &[]);
                        pass.set_pipeline(&self.text_pipeline);
                        pass.set_vertex_buffer(0, ln.slice(..));
                        pass.draw(0..6, 0..self.line_draw);
                    }
                }
            }
        }
        self.queue.submit([enc.finish()]);
    }

    /// 渲染到窗口（surface）。返回 false = 该帧跳过（Resized 会重配）。
    pub fn draw_to_surface(&mut self) -> bool {
        let Some(surface) = &self.surface else {
            return false;
        };
        let frame = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) => f,
            wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            _ => return false,
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        self.draw(&view);
        self.queue.present(frame);
        true
    }

    /// 只清屏的一帧（热修 §7：启动期与首帧前的尺寸修正）。
    ///
    /// 为什么不复用 `draw_to_surface`：那条路径会把上一帧的场景再画一遍，而这里
    /// 要的恰恰是「什么都不画，只把整块表面刷成底色」——窗口刚被系统纠正尺寸时，
    /// 新长出来的区域从没被写过，DWM 重定向表面在那里显示纯黑。
    pub fn present_background(&mut self) -> bool {
        let Some(surface) = &self.surface else {
            return false;
        };
        let frame = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) => f,
            wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            _ => return false,
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut enc = self
            .device
            .create_command_encoder(&CommandEncoderDescriptor { label: Some("bg-only") });
        {
            let _pass = enc.begin_render_pass(&RenderPassDescriptor {
                label: Some("bg-only"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(self.clear),
                        store: StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        }
        self.queue.submit([enc.finish()]);
        self.queue.present(frame);
        true
    }

    /// 离屏目标（--shot / gate 出数）：同尺寸重建，带 COPY_SRC 供回读。
    /// 离屏目标：格式必须与管线目标一致（`--shot` 在窗口渲染器上复用本管线，
    /// 窗口格式在多数机器上是 Bgra8Unorm——曾因固定 Rgba8 触发 wgpu 校验失败）。
    pub fn ensure_offscreen(&mut self) {
        let (w, h) = (self.config.width, self.config.height);
        let format = self.config.format;
        let stale = match &self.offscreen {
            Some((t, _)) => t.width() != w || t.height() != h,
            None => true,
        };
        if stale {
            let tex = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("offscreen"),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            self.offscreen = Some((tex, view));
        }
    }

    pub fn offscreen_view(&self) -> &wgpu::TextureView {
        &self.offscreen.as_ref().expect("offscreen").1
    }

    /// 回读离屏目标（恒 RGBA8 紧凑行：Bgra 目标读回后就地换序，调用方不必关心格式）。
    pub fn read_offscreen(&self) -> (u32, u32, Vec<u8>) {
        let (w, h) = (self.config.width, self.config.height);
        let (tex, _) = self.offscreen.as_ref().expect("offscreen");
        let bytes_per_row = (w * 4).next_multiple_of(256) as usize;
        let staging = self.device.create_buffer(&BufferDescriptor {
            label: Some("shot-staging"),
            size: (bytes_per_row * h as usize) as u64,
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = self.device.create_command_encoder(&CommandEncoderDescriptor {
            label: Some("shot-copy"),
        });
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
        let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let done2 = done.clone();
        staging.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            if r.is_ok() {
                done2.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        });
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        assert!(
            done.load(std::sync::atomic::Ordering::SeqCst),
            "map not ready after wait"
        );
        let padded = staging.get_mapped_range(..).expect("mapped").to_vec();
        staging.unmap();
        let mut out = vec![0u8; (w * h * 4) as usize];
        let swap = self.config.format == TextureFormat::Bgra8Unorm;
        for row in 0..h as usize {
            let src = &padded[row * bytes_per_row..row * bytes_per_row + w as usize * 4];
            let dst = &mut out[row as usize * w as usize * 4..(row as usize + 1) * w as usize * 4];
            dst.copy_from_slice(src);
            if swap {
                for px in dst.chunks_exact_mut(4) {
                    px.swap(0, 2);
                }
            }
        }
        (w, h, out)
    }

    /// GPU 侧执行时间（提交后同步等待）：gate 出数的「帧合成」含 GPU 项。
    pub fn poll_wait(&self) {
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
    }
}

#[cfg(test)]
mod tests {
    use super::scene::MAX_REBUILD_PASSES;
    use super::*;
    use cosmic_text::{FontSystem, SwashCache, Weight};

    fn spec<'a>(text: &'a str, y: f32, color: [f32; 4], font_size: f32) -> LineSpec<'a> {
        LineSpec {
            text,
            origin: [0.0, y],
            color,
            spans: &[],
            font_size,
            line_height: font_size * 1.4,
            weight: Weight::NORMAL,
            family: &[],
        }
    }

    #[test]
    fn background_alpha_is_composited_over_existing_pixels() {
        let mut r = Renderer::new_offscreen(32, 32);
        let mut font = FontSystem::new();
        let mut scene = Scene::new(&mut font);
        scene.set_background(&[
            QuadInstance::solid(0.0, 0.0, 32.0, 32.0, [1.0; 4]),
            QuadInstance::solid(0.0, 0.0, 32.0, 32.0, [0.0, 0.0, 0.0, 0.36]),
        ]);
        r.upload(&mut scene); r.ensure_offscreen(); r.draw(r.offscreen_view()); r.poll_wait();
        let (_, _, pixels) = r.read_offscreen();
        assert!((pixels[0] as i32 - 163).abs() <= 1, "alpha overlay must not paint black: {:?}", &pixels[..4]);
        assert_eq!(pixels[3], 255);
    }

    #[test]
    fn scissor_rect_clamps_rounds_and_rejects_empty() {
        assert_eq!(scissor_rect([0.0, 0.0, 16.0, 16.0], 32, 32), Some((0, 0, 16, 16)));
        // 越界：钳进目标
        assert_eq!(scissor_rect([-4.0, -4.0, 12.0, 12.0], 32, 32), Some((0, 0, 8, 8)));
        assert_eq!(scissor_rect([20.0, 20.0, 100.0, 100.0], 32, 32), Some((20, 20, 12, 12)));
        // 半像素：左/上 floor、右/下 ceil
        assert_eq!(scissor_rect([1.5, 2.5, 3.0, 4.0], 32, 32), Some((1, 2, 4, 5)));
        // 完全在外 / 零面积 → 空裁剪（scissor 不允许 0 宽高）
        assert_eq!(scissor_rect([40.0, 0.0, 8.0, 8.0], 32, 32), None);
        assert_eq!(scissor_rect([0.0, 0.0, 0.0, 8.0], 32, 32), None);
    }

    /// A3.3：Clip op 真正作用于 GPU 光栅化——裁剪外像素保持底色，
    /// Clip(None) 恢复全屏，第二段裁剪独立生效。
    #[test]
    fn scissor_clips_quads_and_clip_none_restores_full_target() {
        let mut r = Renderer::new_offscreen(32, 32);
        let mut font = FontSystem::new();
        let mut scene = Scene::new(&mut font);
        scene.set_background(&[
            QuadInstance::solid(0.0, 0.0, 32.0, 32.0, [1.0, 0.0, 0.0, 1.0]),
            QuadInstance::solid(0.0, 0.0, 32.0, 32.0, [0.0, 1.0, 0.0, 1.0]),
            QuadInstance::solid(0.0, 0.0, 32.0, 32.0, [0.0, 0.0, 1.0, 1.0]),
        ]);
        r.upload(&mut scene);
        r.set_draw_order(vec![
            SceneDraw::Quad(0),
            SceneDraw::Clip(Some([0.0, 0.0, 16.0, 16.0])),
            SceneDraw::Quad(1),
            SceneDraw::Clip(None),
            SceneDraw::Clip(Some([16.0, 16.0, 16.0, 16.0])),
            SceneDraw::Quad(2),
        ]);
        r.ensure_offscreen();
        r.draw(r.offscreen_view());
        r.poll_wait();
        let (_, _, pixels) = r.read_offscreen();
        let at = |x: usize, y: usize| &pixels[(y * 32 + x) * 4..(y * 32 + x) * 4 + 3];
        assert_eq!(at(8, 8), &[0, 255, 0], "左上裁剪区内应被绿色覆盖");
        assert_eq!(at(24, 8), &[255, 0, 0], "裁剪区外必须保持底色");
        assert_eq!(at(8, 24), &[255, 0, 0], "裁剪区外必须保持底色");
        assert_eq!(at(24, 24), &[0, 0, 255], "第二段裁剪独立生效");
    }

    #[test]
    fn ordered_draw_uses_each_lines_full_glyph_range_and_covers_earlier_text() {
        let mut r = Renderer::new_offscreen(192, 100);
        let mut font = FontSystem::new();
        let mut swash = SwashCache::new();
        let mut scene = Scene::new(&mut font);
        scene.set_background(&[
            QuadInstance::solid(0.0, 0.0, 192.0, 100.0, [1.0; 4]),
            QuadInstance::solid(0.0, 0.0, 192.0, 100.0, [1.0, 1.0, 1.0, 0.5]),
        ]);
        let lines = [
            spec("MMMM", 0.0, [0.0, 0.0, 0.0, 1.0], 32.0),
            spec("WWWW", 48.0, [0.0, 0.0, 0.0, 1.0], 32.0),
        ];
        scene.set_lines(&r.queue, &mut font, &mut swash, &mut r.atlas, &lines);
        r.upload(&mut scene);
        assert!(r.text_ranges[0].1 - r.text_ranges[0].0 >= 4);
        assert!(r.text_ranges[1].0 >= MIN_LINE_CAPACITY);
        r.set_draw_order(vec![SceneDraw::Quad(0), SceneDraw::Text(0), SceneDraw::Quad(1), SceneDraw::Text(1)]);
        r.ensure_offscreen();
        r.draw(r.offscreen_view());
        r.poll_wait();
        let (_, _, pixels) = r.read_offscreen();
        let dark_pixels = |from: usize, to: usize| {
            (from..to).flat_map(|y| (0..135).map(move |x| (y * 192 + x) * 4))
                .filter(|&at| pixels[at] < 80).count()
        };
        let first = dark_pixels(5, 43);
        let second = dark_pixels(50, 96);
        assert_eq!(first, 0, "earlier text must be covered by the translucent overlay");
        assert!(second > 80, "later text must draw every glyph from its actual slot offset: {second}");
    }

    #[test]
    fn rounded_quad_preserves_corner_and_paints_center() {
        let mut r = Renderer::new_offscreen(32, 32);
        let mut font = FontSystem::new();
        let mut scene = Scene::new(&mut font);
        scene.set_background(&[
            QuadInstance::solid(0.0, 0.0, 32.0, 32.0, [1.0; 4]),
            QuadInstance::rounded(2.0, 2.0, 28.0, 28.0, 10.0, [1.0, 0.0, 0.0, 1.0]),
        ]);
        r.upload(&mut scene); r.ensure_offscreen(); r.draw(r.offscreen_view()); r.poll_wait();
        let (_, _, pixels) = r.read_offscreen();
        let at = |x: usize, y: usize| &pixels[(y * 32 + x) * 4..(y * 32 + x) * 4 + 4];
        assert_eq!(at(2, 2), &[255, 255, 255, 255]);
        assert_eq!(at(16, 16), &[255, 0, 0, 255]);
    }

    /// 回归（M2.1 终审）：首帧全透明（alpha=0）不得把空 shaping 产物登记进
    /// 缓存——颜色不进 text_sig，之后仅改回不透明时必须零重排直接着色出字。
    #[test]
    fn transparent_then_visible_repaints_without_reshaping() {
        let mut r = Renderer::new_offscreen(64, 64);
        let mut font = FontSystem::new();
        let mut swash = SwashCache::new();
        let mut scene = Scene::new(&mut font);

        let invisible = [spec("Hi 你好", 0.0, [1.0, 1.0, 1.0, 0.0], 24.0)];
        scene.set_lines(&r.queue, &mut font, &mut swash, &mut r.atlas, &invisible);
        let shaped_used = scene.stats.used;
        assert!(shaped_used > 0, "透明文本也必须照常 shaping（产物供改色复用）");

        let visible = [spec("Hi 你好", 0.0, [1.0, 1.0, 1.0, 1.0], 24.0)];
        scene.set_lines(&r.queue, &mut font, &mut swash, &mut r.atlas, &visible);
        assert_eq!(scene.stats.used, shaped_used, "改色后字形数不得变化");
        assert_eq!(scene.stats.shaped_lines, 0, "纯改色不得重排");
        assert_eq!(scene.stats.painted_lines, 1, "纯改色只应重着色");
    }

    /// 回归（M2.1 终审）：有行 → 清空 → 再有行，绘制实例数必须跟随场景真实
    /// 槽位数——不能把「分配下限 1 槽」当成待绘制实例（旧字形残留上屏）。
    #[test]
    fn cleared_scene_draws_zero_instances() {
        let mut r = Renderer::new_offscreen(64, 64);
        let mut font = FontSystem::new();
        let mut swash = SwashCache::new();
        let mut scene = Scene::new(&mut font);

        let one = [spec("alpha", 0.0, [1.0; 4], 24.0)];
        scene.set_lines(&r.queue, &mut font, &mut swash, &mut r.atlas, &one);
        r.upload(&mut scene);
        assert!(r.line_draw > 0, "有行时必须绘制行槽位");

        scene.set_lines(&r.queue, &mut font, &mut swash, &mut r.atlas, &[]);
        r.upload(&mut scene);
        assert_eq!(r.line_draw, 0, "场景清空后不得绘制任何实例");

        scene.set_lines(&r.queue, &mut font, &mut swash, &mut r.atlas, &one);
        r.upload(&mut scene);
        assert!(r.line_draw > 0, "恢复有行时必须重新绘制");
    }

    /// 回归（M2.1 终审）：一页图集装不下当前场景时，重排循环必须在上限处
    /// 收口画空帧（绝不带失效 uv 上屏）；场景缩小后必须自愈恢复。
    #[test]
    fn atlas_overflow_falls_back_to_empty_frame() {
        let r = Renderer::new_offscreen(64, 64);
        let mut tiny = GlyphAtlas::new_sized(&r.device, 64);
        let mut font = FontSystem::new();
        let mut swash = SwashCache::new();
        let mut scene = Scene::new(&mut font);

        // 6 个互异 40px 汉字：位图约 36~42px 见方，64² 页至多放 1 个
        // → 每轮重排必触发整页重置 → 超上限兜底
        let texts: Vec<String> = (0..6u32)
            .map(|i| char::from_u32(0x4E00 + i).unwrap().to_string())
            .collect();
        let specs: Vec<LineSpec> = texts
            .iter()
            .enumerate()
            .map(|(i, t)| spec(t, i as f32 * 56.0, [1.0; 4], 40.0))
            .collect();
        scene.set_lines(&r.queue, &mut font, &mut swash, &mut tiny, &specs);
        assert!(scene.stats.overflow, "64px 页装不下 6 个 40px 字形，必须识别溢出");
        assert!(
            scene.stats.atlas_resets >= MAX_REBUILD_PASSES as u64,
            "溢出前应按上限重试（resets={}）",
            scene.stats.atlas_resets
        );
        assert_eq!(scene.stats.used, 0, "溢出兜底必须画空帧（零可见字形）");

        // 场景缩小后自愈：单个 24px 字形能装进 64² 页
        let small = [spec("一", 0.0, [1.0; 4], 24.0)];
        scene.set_lines(&r.queue, &mut font, &mut swash, &mut tiny, &small);
        assert!(!scene.stats.overflow, "场景缩小后不得再溢出");
        assert!(scene.stats.used > 0, "场景缩小后必须恢复渲染");
    }

    /// M5：行内 span 着色——span 变化只触发重着色（零重排），且字形颜色
    /// 按 span 区间映射（`fn` 走关键字色、其余走正文色）。
    #[test]
    fn inline_spans_recolor_without_reshaping() {
        let mut r = Renderer::new_offscreen(128, 64);
        let mut font = FontSystem::new();
        let mut swash = SwashCache::new();
        let mut scene = Scene::new(&mut font);
        let base = [1.0; 4];
        let kw = [0.4, 0.6, 1.0, 1.0];
        let spans: [(usize, [f32; 4]); 1] = [(0, kw)];

        let s0 = [LineSpec {
            text: "fn main",
            origin: [0.0, 0.0],
            color: base,
            spans: &spans,
            font_size: 24.0,
            line_height: 34.0,
            weight: Weight::NORMAL,
            family: &[],
        }];
        scene.set_lines(&r.queue, &mut font, &mut swash, &mut r.atlas, &s0);
        assert_eq!(scene.stats.shaped_lines, 1);
        // 首个字形（'f'，byte0=0）应走 span 色 kw；空格之后（byte0≥3）走 base
        let first_line = &scene.lines[0];
        let shaped: Vec<(usize, [f32; 4])> = first_line
            .shaped
            .iter()
            .map(|q| {
                let idx = spans.partition_point(|(s, _)| *s <= q.byte0);
                (q.byte0, if idx == 0 { base } else { spans[idx - 1].1 })
            })
            .collect();
        let colors: Vec<[f32; 4]> = first_line.instances[..first_line.used as usize]
            .iter()
            .map(|q| q.color)
            .collect();
        for ((byte0, want), got) in shaped.iter().zip(colors.iter()) {
            assert_eq!(got, want, "byte0={byte0} 着色错误");
        }
        // span(0, kw) 覆盖整行 → 全部字形 kw
        assert!(colors.iter().all(|c| *c == kw), "单 span 覆盖整行");

        // 只改 span（keyword 只覆盖 "fn"，3 起正文色）→ 零重排、重着色
        let spans2: [(usize, [f32; 4]); 2] = [(0, kw), (3, base)];
        let s1 = [LineSpec {
            text: "fn main",
            origin: [0.0, 0.0],
            color: base,
            spans: &spans2,
            font_size: 24.0,
            line_height: 34.0,
            weight: Weight::NORMAL,
            family: &[],
        }];
        scene.set_lines(&r.queue, &mut font, &mut swash, &mut r.atlas, &s1);
        assert_eq!(scene.stats.shaped_lines, 0, "span 变化不得触发重排");
        assert_eq!(scene.stats.painted_lines, 1);
        let first_line = &scene.lines[0];
        let mut saw_kw = false;
        let mut saw_base = false;
        for (i, q) in first_line.shaped.iter().enumerate() {
            let got = first_line.instances[i].color;
            if q.byte0 < 3 {
                assert_eq!(got, kw, "byte0<3 应为关键字色");
                saw_kw = true;
            } else {
                assert_eq!(got, base, "byte0≥3 应回退正文色");
                saw_base = true;
            }
        }
        assert!(saw_kw && saw_base, "行内应同时出现 span 色与正文色");
    }

    fn raster(w: u32, h: u32, px: [u8; 4]) -> crate::render::Asset {
        let mut buf = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..(w * h) {
            buf.extend_from_slice(&px);
        }
        crate::render::Asset::Raster { w, h, rgba: std::sync::Arc::from(buf) }
    }

    /// 第十一批 `fs_img` 上屏实证：图像层的实例索引独立于背景/文本层，采样取的是
    /// 图像图集（不是字形图集），预乘 src-over 与半透明合成按口径生效。
    #[test]
    fn img_layer_paints_atlased_pixels_and_blends() {
        let mut r = Renderer::new_offscreen(32, 16);
        let mut font = FontSystem::new();
        let mut scene = Scene::new(&mut font);
        scene.set_background(&[QuadInstance::solid(0.0, 0.0, 32.0, 16.0, [1.0; 4])]);
        let red = raster(4, 4, [255, 0, 0, 255]);
        let half = raster(4, 4, [255, 0, 0, 128]);
        let specs = [
            ImageSpec { key: "red", rect: [0.0, 0.0, 16.0, 16.0], alpha: 1.0, asset: Some(&red) },
            ImageSpec {
                key: "half",
                rect: [16.0, 0.0, 16.0, 16.0],
                alpha: 1.0,
                asset: Some(&half),
            },
        ];
        scene.set_images(&r.queue, &mut r.images, &specs);
        assert_eq!(scene.stats.images, 2);
        r.upload(&mut scene);
        assert_eq!(r.img_draw, 2);
        r.set_draw_order(vec![
            SceneDraw::Quad(0),
            SceneDraw::Image(0),
            SceneDraw::Image(1),
        ]);
        r.ensure_offscreen();
        r.draw(r.offscreen_view());
        r.poll_wait();
        let (_, _, pixels) = r.read_offscreen();
        let at = |x: usize, y: usize| &pixels[(y * 32 + x) * 4..(y * 32 + x) * 4 + 4];
        assert_eq!(at(8, 8), &[255, 0, 0, 255], "左半必须是不透明红的真实纹素");
        let g = at(24, 8)[1] as i32;
        assert!((g - 128).abs() <= 1, "右半 alpha=0.5 的红应把白底压到 ~(255,128): {:?}", &pixels[(8 * 32 + 24) * 4..(8 * 32 + 24) * 4 + 4]);
        // 两张图各占一页内一格：图集只上传两次、无回收
        assert_eq!(r.images.uploads, 2);
        assert_eq!(r.images.evictions, 0);
    }

    /// 第十一批缺席口径：**装不进页的图与未解码的图都跳过，绝不带失效 uv 上屏**，
    /// 也不得为它们反复整页重置；清空场景后待绘制实例必须归零（不留陈旧图）。
    #[test]
    fn img_layer_skips_missing_and_unfittable_then_clears() {
        let mut r = Renderer::new_offscreen(16, 16);
        let mut font = FontSystem::new();
        let mut scene = Scene::new(&mut font);
        let ok = raster(2, 2, [0, 255, 0, 255]);
        let wide = raster(8_192, 1, [0, 0, 0, 255]);
        scene.set_images(
            &r.queue,
            &mut r.images,
            &[
                ImageSpec { key: "ok", rect: [0.0, 0.0, 8.0, 8.0], alpha: 1.0, asset: Some(&ok) },
                // 未解码到货（paint 已产盒、解码还在路上）
                ImageSpec { key: "pending", rect: [0.0, 8.0, 8.0, 8.0], alpha: 1.0, asset: None },
                // 边超页宽：装箱永远失败
                ImageSpec { key: "wide", rect: [8.0, 0.0, 8.0, 8.0], alpha: 1.0, asset: Some(&wide) },
            ],
        );
        assert_eq!(scene.stats.images, 1, "只有真能装箱的图才产实例");
        assert!(!scene.stats.img_overflow, "单张可容纳时不得误判溢出");
        assert_eq!(r.images.resets, 0, "装不进的图不得触发整页重置");
        r.upload(&mut scene);
        assert_eq!(r.img_draw, 1);

        scene.set_images(&r.queue, &mut r.images, &[]);
        r.upload(&mut scene);
        assert_eq!(r.img_draw, 0, "场景清空后不得绘制任何图像实例");
    }
}

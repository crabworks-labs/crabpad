//! 背景 / 文本 / 图像使用 48B quad 实例；阴影使用独立 80B 实例流。
//! 各流共享字形/图像图集绑定和显式层叠绘制顺序。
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
pub mod shot;
pub mod theme;
mod transform;
use transform::{TransformPlan, UNIFORM_BYTES};

pub use atlas::{GlyphAtlas, ATLAS_SIZE};
pub use image::{
    asset_of, intrinsic_of, note_src, take_requests, Asset, ImageAtlas, ImageLoader, IMG_ATLAS_SIZE,
};
pub use scene::{
    instances_to_bytes, push_instances, push_shadow_instances, ImageSpec, LineSpec, QuadInstance,
    Scene, SceneStats, ShadowInstance, ShapedRun, MIN_LINE_CAPACITY,
};
pub use theme::Theme;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SceneDraw {
    Quad(usize),
    Shadow(usize),
    PushOpacity(f32),
    PopOpacity,
    PushTransform(crate::vline::transform::Affine),
    PopTransform,
    PushRoundedClip(crate::vline::transform::RoundedClip),
    PopRoundedClip,
    Text(usize),
    /// 第十一批：图像实例（索引图像层缓冲），与 Quad/Text 同层叠序交错绘制
    Image(usize),
    /// A3.3：GPU scissor 状态切换（None = 撤销裁剪）。矩形为帧坐标 [x,y,w,h]，
    /// 绘制时钳到目标尺寸；空矩形表示其后的绘制全部跳过。
    Clip(Option<[f32; 4]>),
}

/// Conservative image visibility for animation deadlines. It shares the draw
/// transform/scissor plan; overlapping opaque siblings are not an occlusion oracle.
pub fn image_visibility(order: &[SceneDraw], rects: &[[f32; 4]], viewport: (u32, u32)) -> Result<Vec<bool>, String> {
    let plan = TransformPlan::new(order)?;
    let viewport = [0.0, 0.0, viewport.0 as f32, viewport.1 as f32];
    let mut visible = vec![false; rects.len()];
    let mut opacity = 1.0;
    let mut mask = None;
    let mut stack = Vec::new();
    for (index, item) in order.iter().enumerate() {
        match *item {
            SceneDraw::PushOpacity(alpha) => {
                if !alpha.is_finite() || !(0.0..=1.0).contains(&alpha) { return Err("invalid image visibility opacity".into()); }
                stack.push((opacity, mask));
                opacity *= alpha;
            }
            SceneDraw::PushRoundedClip(clip) => {
                stack.push((opacity, mask));
                let bounds = clip.transform.bounds(clip.rect);
                mask = Some(mask.map_or(bounds, |old| clipped_bounds(old, bounds).unwrap_or([0.0; 4])));
            }
            SceneDraw::PopOpacity | SceneDraw::PopRoundedClip => {
                (opacity, mask) = stack.pop().ok_or("image visibility scope missing")?;
            }
            SceneDraw::Image(image) => {
                let rect = *rects.get(image).ok_or("image visibility index missing")?;
                let state = plan.state(index);
                if opacity <= 0.0 || state.empty || visible_bounds(rect).is_none() { continue; }
                let mut bounds = clipped_bounds(state.matrix.bounds(rect), viewport);
                if let Some(clip) = state.clip { bounds = bounds.and_then(|rect| clipped_bounds(rect, clip)); }
                if let Some(mask) = mask { bounds = bounds.and_then(|rect| clipped_bounds(rect, mask)); }
                visible[image] |= bounds.is_some();
            }
            _ => {}
        }
    }
    Ok(visible)
}

/// 帧坐标 clip → wgpu scissor（像素整数、钳在目标内）。
/// 返回 None = 空裁剪（其后绘制应全部跳过，scissor 不能设 0 宽高）。
///
/// 取整方向：左/上 `floor`、右/下 `ceil`——宁可多画 1px 也不要在半像素
/// 边界把内容切掉一条（文本 origin 与矩形边常在不同舍入方向上）。
fn scissor_rect(clip: [f32; 4], width: u32, height: u32, origin: [f32; 2]) -> Option<(u32, u32, u32, u32)> {
    // Round endpoints in frame coordinates before subtracting the integer layer
    // origin: (10.6f32 + 0.4) and ((10.6f32 - 10.0) + 0.4) round differently.
    let x0 = (clip[0].floor() - origin[0]).max(0.0);
    let y0 = (clip[1].floor() - origin[1]).max(0.0);
    let x1 = ((clip[0] + clip[2]).ceil() - origin[0]).min(width as f32);
    let y1 = ((clip[1] + clip[3]).ceil() - origin[1]).min(height as f32);
    if !(x1 > x0 && y1 > y0) {
        return None;
    }
    Some((x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32))
}

use std::cell::RefCell;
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
const SHADOW_ATTRS: [wgpu::VertexAttribute; 5] =
    wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4];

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
    /// Counts actual glyph visits in the bounds scan, not upload size or time.
    #[cfg(test)]
    text_bounds_glyphs: usize,
}

#[derive(Clone, Copy, PartialEq)]
struct Uniforms {
    viewport: [f32; 2],
    offset: [f32; 2],
    origin: [f32; 2],
}

fn uniform_bytes(u: &Uniforms) -> [u8; 32] {
    let mut b = [0u8; 32];
    for (i, v) in u.viewport.iter().chain(u.offset.iter()).chain(u.origin.iter()).enumerate() {
        b[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    b
}

const MAX_OPACITY_DEPTH: usize = 32;
const MAX_OPACITY_BYTES: u64 = 64 * 1024 * 1024;

struct OpacityTarget {
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    size: (u32, u32),
}

#[derive(Clone, Copy)]
struct OpacityGroup {
    end: usize,
    depth: usize,
    alpha: f32,
    bounds: Option<[f32; 4]>,
    clip: Option<[f32; 4]>,
    mask: Option<crate::vline::transform::RoundedClip>,
}

#[derive(Clone, Copy)]
struct LayerSpace {
    origin: [f32; 2],
    size: (u32, u32),
}

impl LayerSpace {
    /// Planning and drawing share the outward-rounded GPU clip. Layer origins
    /// are integer pixels, so translating into a child preserves that coverage.
    fn scissor(self, clip: Option<[f32; 4]>) -> Option<(u32, u32, u32, u32)> {
        match clip {
            None => Some((0, 0, self.size.0, self.size.1)),
            Some(r) => scissor_rect(r, self.size.0, self.size.1, self.origin),
        }
    }
}

struct TransformBindings {
    _buffers: Vec<wgpu::Buffer>,
    groups: Vec<wgpu::BindGroup>,
}

struct LayerBindings {
    _text_uniform: wgpu::Buffer,
    _background_uniform: wgpu::Buffer,
    text: wgpu::BindGroup,
    background: wgpu::BindGroup,
}

fn visible_bounds(rect: [f32; 4]) -> Option<[f32; 4]> {
    (rect.iter().all(|v| v.is_finite()) && rect[2] > 0.0 && rect[3] > 0.0).then_some(rect)
}

fn union_bounds(a: Option<[f32; 4]>, b: Option<[f32; 4]>) -> Option<[f32; 4]> {
    match (a, b) {
        (Some(a), Some(b)) => {
            let x = a[0].min(b[0]);
            let y = a[1].min(b[1]);
            Some([x, y, (a[0] + a[2]).max(b[0] + b[2]) - x, (a[1] + a[3]).max(b[1] + b[3]) - y])
        }
        (a, b) => a.or(b),
    }
}

fn clipped_bounds(rect: [f32; 4], clip: [f32; 4]) -> Option<[f32; 4]> {
    let x = rect[0].max(clip[0]);
    let y = rect[1].max(clip[1]);
    let right = (rect[0] + rect[2]).min(clip[0] + clip[2]);
    let bottom = (rect[1] + rect[3]).min(clip[1] + clip[3]);
    (right > x && bottom > y).then_some([x, y, right - x, bottom - y])
}

/// Plan the per-depth texture pool without allocating GPU resources. Charge the
/// actual storage format (not the render-attachment bandwidth cost); RGBA16F is
/// 8 B/texel while RGBA8 is 4 B/texel. Surface and scene formats stay unchanged.
fn opacity_target_sizes(
    groups: &[Option<OpacityGroup>], format: TextureFormat, limit: u32,
) -> Result<Vec<(u32, u32)>, String> {
    let mut sizes = Vec::<(u32, u32)>::new();
    for group in groups.iter().flatten().filter(|group| group.alpha > 0.0) {
        let Some(bounds) = group.bounds else { continue };
        sizes.resize(sizes.len().max(group.depth + 1), (1, 1));
        sizes[group.depth].0 = sizes[group.depth].0.max(bounds[2] as u32);
        sizes[group.depth].1 = sizes[group.depth].1.max(bounds[3] as u32);
    }
    if let Some(&(width, height)) = sizes.iter().find(|&&(w, h)| w > limit || h > limit) {
        return Err(format!("opacity target dimension exceeds limit: size={width}x{height} limit={limit}"));
    }
    let block_bytes = format.block_copy_size(None)
        .ok_or_else(|| format!("opacity target format has no storage footprint: {format:?}"))? as u64;
    let (block_width, block_height) = format.block_dimensions();
    let bytes = sizes.iter().try_fold(0u64, |bytes, &(width, height)| {
        let blocks = (width.div_ceil(block_width) as u64)
            .checked_mul(height.div_ceil(block_height) as u64)?;
        bytes.checked_add(blocks.checked_mul(block_bytes)?)
    }).ok_or_else(|| format!("opacity target budget accounting overflow: format={format:?}"))?;
    if bytes > MAX_OPACITY_BYTES {
        return Err(format!("opacity targets exceed budget: format={format:?} bytes={bytes} limit={MAX_OPACITY_BYTES}"));
    }
    Ok(sizes)
}

pub struct Renderer {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    surface: Option<wgpu::Surface<'static>>,
    config: SurfaceConfiguration,
    bg_pipeline: wgpu::RenderPipeline,
    shadow_pipeline: wgpu::RenderPipeline,
    text_pipeline: wgpu::RenderPipeline,
    img_pipeline: wgpu::RenderPipeline,
    opacity_pipeline: wgpu::RenderPipeline,
    opacity_layout: wgpu::BindGroupLayout,
    transform_layout: wgpu::BindGroupLayout,
    _identity_transform_buffer: wgpu::Buffer,
    identity_transform: wgpu::BindGroup,
    transform_plan: Option<TransformPlan>,
    transform_bindings: Option<TransformBindings>,
    scene_layout: wgpu::BindGroupLayout,
    text_sampler: wgpu::Sampler,
    image_sampler: wgpu::Sampler,
    opacity_targets: RefCell<Vec<OpacityTarget>>,
    bg_bounds: Vec<[f32; 4]>,
    text_bounds: Vec<Option<[f32; 4]>>,
    shadow_bounds: Vec<[f32; 4]>,
    image_bounds: Vec<[f32; 4]>,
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
    shadow_buf: Option<wgpu::Buffer>,
    shadow_capacity: u32,
    shadow_draw: u32,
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
    /// 进程内复用同一个 `Instance` / `Adapter`，避免多线程并行创建/销毁 Vulkan ICD 实例时
    /// 在 Windows 驱动层偶发 `adapter: NotFound`，同时省去重复物理设备枚举开销。
    pub fn new_offscreen(width: u32, height: u32) -> Self {
        static OFFSCREEN_ADAPTER: std::sync::OnceLock<(wgpu::Instance, wgpu::Adapter)> = std::sync::OnceLock::new();
        let (_, adapter) = OFFSCREEN_ADAPTER.get_or_init(|| {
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
            (instance, adapter)
        });
        let (device, queue) = Self::device(adapter);
        let mut r = Self::build(device, queue, TextureFormat::Rgba8Unorm);
        r.config.width = width.max(1);
        r.config.height = height.max(1);
        r
    }

    fn device(adapter: &wgpu::Adapter) -> (wgpu::Device, wgpu::Queue) {
        pollster::block_on(adapter.request_device(&DeviceDescriptor {
            label: Some("crabpad-v2"),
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
                size: 32,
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
        let transform_layout=device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label:Some("transform"), entries:&[BindGroupLayoutEntry {
                binding:0, visibility:ShaderStages::VERTEX_FRAGMENT,
                ty:BindingType::Buffer { ty:BufferBindingType::Uniform,has_dynamic_offset:false,min_binding_size:None },count:None,
            }],
        });
        let identity_transform_buffer=device.create_buffer(&BufferDescriptor {
            label:Some("identity-transform"),size:UNIFORM_BYTES as u64,usage:BufferUsages::UNIFORM|BufferUsages::COPY_DST,mapped_at_creation:false,
        });
        let identity_plan=TransformPlan::new(&[]).expect("identity transform");
        queue.write_buffer(&identity_transform_buffer,0,&identity_plan.states[0].bytes());
        let identity_transform=device.create_bind_group(&wgpu::BindGroupDescriptor {
            label:Some("identity-transform"),layout:&transform_layout,
            entries:&[wgpu::BindGroupEntry { binding:0,resource:identity_transform_buffer.as_entire_binding() }],
        });
        let layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("scene"),
            bind_group_layouts: &[Some(&bind_group_layout),Some(&transform_layout)],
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
        let make = |label: &str, fs: &str, vertex: &VertexState<'_>, blend: Option<BlendState>| {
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
        let bg_pipeline = make("quad-bg", "fs_bg", &vertex, Some(BlendState {
            color: BlendComponent { src_factor: BlendFactor::One, dst_factor: BlendFactor::OneMinusSrcAlpha, operation: BlendOperation::Add },
            alpha: BlendComponent { src_factor: BlendFactor::One, dst_factor: BlendFactor::OneMinusSrcAlpha, operation: BlendOperation::Add },
        }));
        // 阴影使用独立 80B 流；三种 48B quad 管线的顶点格式保持不变。
        let shadow_vertex = VertexState {
            module: &shader,
            entry_point: Some("vs_shadow"),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: ShadowInstance::STRIDE as u64,
                step_mode: VertexStepMode::Instance,
                attributes: &SHADOW_ATTRS,
            })],
            compilation_options: PipelineCompilationOptions::default(),
        };
        let shadow_pipeline = make("shadow", "fs_shadow", &shadow_vertex, Some(BlendState {
            color: BlendComponent { src_factor: BlendFactor::One, dst_factor: BlendFactor::OneMinusSrcAlpha, operation: BlendOperation::Add },
            alpha: BlendComponent { src_factor: BlendFactor::One, dst_factor: BlendFactor::OneMinusSrcAlpha, operation: BlendOperation::Add },
        }));
        // 预乘 src-over：fs_text 输出 (rgb*a, a)，与 M1 直 alpha CPU blend 数学等价
        let text_vertex=VertexState {entry_point:Some("vs_text"),..vertex.clone()};
        let text_pipeline = make(
            "quad-text",
            "fs_text",
            &text_vertex,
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
            &vertex,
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
        let opacity_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("opacity-layer"),
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0, visibility: ShaderStages::VERTEX_FRAGMENT,
                    ty: BindingType::Buffer { ty: BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None,
                },
                BindGroupLayoutEntry {
                    binding: 1, visibility: ShaderStages::VERTEX_FRAGMENT,
                    ty: BindingType::Texture { sample_type: TextureSampleType::Float { filterable: true }, view_dimension: TextureViewDimension::D2, multisampled: false }, count: None,
                },
                BindGroupLayoutEntry {
                    binding: 2, visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(SamplerBindingType::Filtering), count: None,
                },
            ],
        });
        let opacity_pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("opacity-layer"), bind_group_layouts: &[Some(&bind_group_layout),Some(&transform_layout),Some(&opacity_layout)], immediate_size: 0,
        });
        let opacity_pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("opacity-layer"), layout: Some(&opacity_pipeline_layout),
            vertex: VertexState { module: &shader, entry_point: Some("vs_layer"), buffers: &[], compilation_options: PipelineCompilationOptions::default() },
            fragment: Some(FragmentState {
                module: &shader, entry_point: Some("fs_layer"),
                targets: &[Some(ColorTargetState {
                    format,
                    blend: Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: ColorWrites::ALL,
                })],
                compilation_options: PipelineCompilationOptions::default(),
            }),
            primitive: PrimitiveState::default(), depth_stencil: None, multisample: MultisampleState::default(), multiview_mask: None, cache: None,
        });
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
            shadow_pipeline,
            text_pipeline,
            img_pipeline,
            opacity_pipeline,
            opacity_layout,
            transform_layout,
            _identity_transform_buffer:identity_transform_buffer,
            identity_transform,
            transform_plan:None,
            transform_bindings:None,
            scene_layout: bind_group_layout,
            text_sampler: sampler,
            image_sampler: img_sampler,
            opacity_targets: RefCell::new(Vec::new()),
            bg_bounds: Vec::new(),
            text_bounds: Vec::new(),
            shadow_bounds: Vec::new(),
            image_bounds: Vec::new(),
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
            shadow_buf: None,
            shadow_capacity: 0,
            shadow_draw: 0,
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
        if self.draw_order.as_ref()==Some(&order) { return; }
        self.transform_plan=order.iter().any(|op|matches!(op,SceneDraw::PushTransform(_)|SceneDraw::PopTransform))
            .then(||TransformPlan::new(&order).unwrap_or_else(|error|panic!("transform composition: {error}")));
        self.transform_bindings=self.transform_plan.as_ref().map(|plan| {
            let mut buffers=Vec::with_capacity(plan.states.len());
            let mut groups=Vec::with_capacity(plan.states.len());
            for state in &plan.states {
                let buffer=self.device.create_buffer(&BufferDescriptor {
                    label:Some("transform-state"),size:UNIFORM_BYTES as u64,
                    usage:BufferUsages::UNIFORM|BufferUsages::COPY_DST,mapped_at_creation:false,
                });
                self.queue.write_buffer(&buffer,0,&state.bytes());
                groups.push(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label:Some("transform-state"),layout:&self.transform_layout,
                    entries:&[wgpu::BindGroupEntry { binding:0,resource:buffer.as_entire_binding() }],
                }));
                buffers.push(buffer);
            }
            TransformBindings { _buffers:buffers,groups }
        });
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
        // Cache in lockstep with the line upload, before it consumes dirty flags.
        // Keep all lines ready even without groups: set_draw_order may follow upload.
        self.text_ranges.resize(scene.lines.len(), (0, 0));
        self.text_bounds.resize(scene.lines.len(), None);
        for (i, line) in scene.lines.iter().enumerate() {
            if !full && !scene.is_dirty(i) { continue; }
            self.text_ranges[i] = (line.offset, line.offset + line.used);
            self.text_bounds[i] = line.instances[..line.used as usize].iter().inspect(|_| {
                #[cfg(test)]
                { st.text_bounds_glyphs += 1; }
            }).filter(|quad| quad.color[3] > 0.0)
                .filter_map(|quad| visible_bounds(quad.rect)).fold(None, |bounds, rect| union_bounds(bounds, Some(rect)));
        }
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

        // 背景层
        if scene.take_bg_dirty() {
            self.bg_bounds = scene.bg().iter().map(|quad| if quad.color[3] > 0.0 { quad.rect } else { [0.0; 4] }).collect();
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

        // 独立阴影流：清空时也更新 draw 数，保留容量不等于保留上一帧的墨迹。
        if scene.take_shadow_dirty() {
            self.shadow_bounds = scene.shadows().iter().map(|shadow| if shadow.color[3] > 0.0 { shadow.rect } else { [0.0; 4] }).collect();
            let n = scene.shadows().len() as u32;
            if self.shadow_capacity < n {
                self.shadow_capacity = n;
                self.shadow_buf = Some(self.device.create_buffer(&BufferDescriptor {
                    label: Some("shadow-instances"),
                    size: self.shadow_capacity as u64 * ShadowInstance::STRIDE as u64,
                    usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
            }
            if n > 0 {
                scratch.clear();
                push_shadow_instances(&mut scratch, scene.shadows());
                self.queue.write_buffer(self.shadow_buf.as_ref().expect("shadow buf"), 0, &scratch);
                st.upload_bytes += scratch.len() as u64;
            }
            self.shadow_draw = n;
        }

        // 图像层（第十一批）：与背景层同款「整块重传、仅变化时才传」。图数量级是
        // 个位到几十（图标/截图），既不需要行级脏区间，也不值得为其加复杂度。
        if scene.take_img_dirty() {
            self.image_bounds = scene.img().iter().map(|quad| if quad.color[3] > 0.0 { quad.rect } else { [0.0; 4] }).collect();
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
            origin:[0.0;2],
        };
        let u_bg = Uniforms {
            viewport,
            offset: [0.0, 0.0],
            origin:[0.0;2],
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

    fn item_bounds(&self, item: SceneDraw) -> Option<[f32; 4]> {
        match item {
            SceneDraw::Quad(i) => self.bg_bounds.get(i).copied().and_then(visible_bounds),
            SceneDraw::Shadow(i) => self.shadow_bounds.get(i).copied().and_then(visible_bounds),
            SceneDraw::Image(i) => self.image_bounds.get(i).copied().and_then(visible_bounds),
            SceneDraw::Text(i) => self.text_bounds.get(i).copied().flatten().map(|mut rect| {
                let offset = self.uniform_last.map(|(text, _)| text.offset).unwrap_or([0.0; 2]);
                rect[0] += offset[0];
                rect[1] += offset[1];
                rect
            }),
            _ => None,
        }
    }

    fn opacity_groups(&self, order: &[SceneDraw]) -> Result<Vec<Option<OpacityGroup>>, String> {
        let mut groups = vec![None; order.len()];
        let mut stack: Vec<(usize, OpacityGroup)> = Vec::new();
        let mut clip = None;
        let space = LayerSpace { origin: [0.0; 2], size: self.size() };
        let mut count = 0;
        for (index, &item) in order.iter().enumerate() {
            if let Some(plan)=&self.transform_plan { clip=plan.state(index).clip; }
            match item {
                SceneDraw::PushOpacity(_) | SceneDraw::PushRoundedClip(_) => {
                    let (alpha,mask)=match item {
                        SceneDraw::PushOpacity(alpha)=>(alpha,None),
                        SceneDraw::PushRoundedClip(mask)=>{
                            let finite_shape = |shape: crate::vline::transform::RoundedShape| shape.rect.iter()
                                .chain(shape.corners.0.iter().flatten()).all(|value| value.is_finite())
                                && shape.corners.0.iter().flatten().all(|value| *value >= 0.0);
                            if !finite_shape(crate::vline::transform::RoundedShape { rect: mask.rect, corners: mask.radii() })
                                || mask.effect.is_some_and(|effect| !finite_shape(effect.caster) || !finite_shape(effect.owner)
                                    || !effect.blur.is_finite() || effect.blur < 0.0)
                                || mask.transform.inverse().is_none() { return Err(format!("invalid rounded clip at draw {index}")); }
                            (1.0,Some(mask))
                        }
                        _=>unreachable!(),
                    };
                    if !alpha.is_finite() || !(0.0..=1.0).contains(&alpha) || stack.len() >= MAX_OPACITY_DEPTH {
                        return Err(format!("invalid opacity/depth at draw {index}"));
                    }
                    count += 1;
                    if count > 4096 { return Err("opacity group count exceeds 4096".into()); }
                    let alpha = if stack.last().is_some_and(|(_, parent)| parent.alpha == 0.0) { 0.0 } else { alpha };
                    stack.push((index, OpacityGroup { end: 0, depth: stack.len(), alpha, bounds: None, clip,mask }));
                }
                SceneDraw::PopOpacity | SceneDraw::PopRoundedClip => {
                    let Some((start, mut group)) = stack.pop() else { return Err(format!("unmatched opacity end at draw {index}")); };
                    if group.mask.is_some()!=matches!(item,SceneDraw::PopRoundedClip) { return Err(format!("crossed composite scope at draw {index}")); }
                    group.end = index;
                    if let Some(mask)=group.mask {
                        let bounds=mask.transform.bounds(mask.rect);
                        group.bounds=group.bounds.and_then(|rect|clipped_bounds(rect,bounds));
                    }
                    group.bounds = group.bounds.map(|rect| {
                        let x = rect[0].floor();
                        let y = rect[1].floor();
                        [x, y, (rect[0] + rect[2]).ceil() - x, (rect[1] + rect[3]).ceil() - y]
                    });
                    groups[start] = Some(group);
                    if group.alpha > 0.0 {
                        if let Some((_, parent)) = stack.last_mut() { parent.bounds = union_bounds(parent.bounds, group.bounds); }
                    }
                    clip = group.clip;
                }
                SceneDraw::Clip(next) => {
                    if next.is_some_and(|rect| !rect.iter().all(|v| v.is_finite())) { return Err(format!("nonfinite clip at draw {index}")); }
                    if self.transform_plan.is_none() { clip = next; }
                }
                _ => {
                    if let Some((_, group)) = stack.last_mut() {
                        let state=self.transform_plan.as_ref().map(|plan|plan.state(index));
                        let bounds = (!state.is_some_and(|state|state.empty)).then(||space.scissor(clip)).flatten().and_then(|(x, y, w, h)| {
                            self.item_bounds(item).and_then(|mut rect| {
                                if matches!(item,SceneDraw::Text(_)) && state.is_some_and(|state|!state.matrix.is_translation()) {
                                    rect=[rect[0]-0.5,rect[1]-0.5,rect[2]+1.0,rect[3]+1.0];
                                }
                                let rect=state.map_or(rect,|state|state.matrix.bounds(rect));
                                clipped_bounds(rect, [x as f32, y as f32, w as f32, h as f32])
                            })
                        });
                        group.bounds = union_bounds(group.bounds, bounds);
                    }
                }
            }
        }
        if !stack.is_empty() { return Err("unclosed opacity group".into()); }
        Ok(groups)
    }

    fn opacity_views(&self, groups: &[Option<OpacityGroup>]) -> Result<Vec<wgpu::TextureView>, String> {
        let sizes = opacity_target_sizes(groups, self.config.format, self.device.limits().max_texture_dimension_2d)?;
        let mut pool = self.opacity_targets.borrow_mut();
        pool.truncate(sizes.len());
        for (index, &(width, height)) in sizes.iter().enumerate() {
            if pool.get(index).is_some_and(|target| target.size == (width, height)) { continue; }
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("opacity-target"),
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2,
                format: self.config.format, usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            let target = OpacityTarget { _texture: texture, view, size: (width, height) };
            if index < pool.len() { pool[index] = target; } else { pool.push(target); }
        }
        Ok(pool.iter().map(|target| target.view.clone()).collect())
    }

    fn layer_bindings(&self, space: LayerSpace) -> LayerBindings {
        let make = |label: &str, offset: [f32; 2]| {
            let buffer = self.device.create_buffer(&BufferDescriptor {
                label: Some(label), size: 32, usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST, mapped_at_creation: false,
            });
            self.queue.write_buffer(&buffer, 0, &uniform_bytes(&Uniforms {
                viewport: [space.size.0 as f32, space.size.1 as f32], offset, origin:space.origin,
            }));
            let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label), layout: &self.scene_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(self.atlas.view()) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.text_sampler) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(self.images.view()) },
                    wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(&self.image_sampler) },
                ],
            });
            (buffer, bind)
        };
        let scroll = self.uniform_last.map(|(text, _)| text.offset).unwrap_or([0.0; 2]);
        let (text_uniform, text) = make("opacity-text", scroll);
        let (background_uniform, background) = make("opacity-background", [0.0;2]);
        LayerBindings { _text_uniform: text_uniform, _background_uniform: background_uniform, text, background }
    }

    fn encode_items(&self, pass: &mut wgpu::RenderPass<'_>, order: &[SceneDraw], clip: &mut Option<[f32; 4]>, space: LayerSpace, bindings: Option<&LayerBindings>, start:usize) {
        pass.set_viewport(0.0, 0.0, space.size.0 as f32, space.size.1 as f32, 0.0, 1.0);
        let mut current = space.scissor(*clip);
        if let Some((x, y, w, h)) = current { pass.set_scissor_rect(x, y, w, h); }
        pass.set_bind_group(1,&self.identity_transform,&[]);
        let mut last = None;
        let mut transform_id=None;
        for (offset,&item) in order.iter().enumerate() {
            if let (Some(plan),Some(groups))=(&self.transform_plan,&self.transform_bindings) {
                let id=plan.ids[start+offset];
                if transform_id!=Some(id) {
                    let state=&plan.states[id];
                    *clip=state.clip;
                    let next=if state.empty {None} else {space.scissor(state.clip)};
                    if next!=current {
                        if let Some((x,y,w,h))=next { pass.set_scissor_rect(x,y,w,h); }
                        current=next;
                    }
                    pass.set_bind_group(1,&groups.groups[id],&[]);
                    transform_id=Some(id);
                }
            } else if let SceneDraw::Clip(next) = item {
                *clip = next;
                let next = space.scissor(next);
                if next != current {
                    if let Some((x, y, w, h)) = next { pass.set_scissor_rect(x, y, w, h); }
                    current = next;
                }
                continue;
            }
            if matches!(item,SceneDraw::Clip(_)|SceneDraw::PushTransform(_)|SceneDraw::PopTransform) { continue; }
            if current.is_none() { continue; }
            let (layer, range) = match item {
                SceneDraw::Quad(i) if i < self.bg_draw as usize => (0, i as u32..i as u32 + 1),
                SceneDraw::Shadow(i) if i < self.shadow_draw as usize => (3, i as u32..i as u32 + 1),
                SceneDraw::Text(i) => match self.text_ranges.get(i) {
                    Some(&(start, end)) if end > start => (1, start..end), _ => continue,
                },
                SceneDraw::Image(i) if i < self.img_draw as usize => (2, i as u32..i as u32 + 1),
                SceneDraw::PushOpacity(_) | SceneDraw::PopOpacity | SceneDraw::PushRoundedClip(_) | SceneDraw::PopRoundedClip => panic!("opacity markers reached primitive pass"),
                _ => continue,
            };
            if last != Some(layer) {
                let background = bindings.map(|b| &b.background).unwrap_or(&self.bind_group_bg);
                let text = bindings.map(|b| &b.text).unwrap_or(&self.bind_group);
                let (buffer, bind, pipeline) = match layer {
                    0 => (self.bg_buf.as_ref(), background, &self.bg_pipeline),
                    2 => (self.img_buf.as_ref(), background, &self.img_pipeline),
                    3 => (self.shadow_buf.as_ref(), background, &self.shadow_pipeline),
                    _ => (self.line_buf.as_ref(), text, &self.text_pipeline),
                };
                let Some(buffer) = buffer else { continue };
                pass.set_bind_group(0, bind, &[]);
                pass.set_pipeline(pipeline);
                pass.set_vertex_buffer(0, buffer.slice(..));
                last = Some(layer);
            }
            pass.draw(0..6, range);
        }
    }

    fn draw_segment(&self, view: &wgpu::TextureView, space: LayerSpace, bindings: Option<&LayerBindings>, order: &[SceneDraw], clip: &mut Option<[f32; 4]>, clear: Option<wgpu::Color>, start:usize) {
        if order.is_empty() && clear.is_none() { return; }
        let mut encoder = self.device.create_command_encoder(&CommandEncoderDescriptor { label: Some("opacity-segment") });
        {
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("opacity-segment"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view, depth_slice: None, resolve_target: None,
                    ops: Operations { load: clear.map_or(LoadOp::Load, LoadOp::Clear), store: StoreOp::Store },
                })],
                depth_stencil_attachment: None, timestamp_writes: None, occlusion_query_set: None, multiview_mask: None,
            });
            self.encode_items(&mut pass, order, clip, space, bindings,start);
        }
        self.queue.submit([encoder.finish()]);
    }

    fn composite_layer(&self, parent: &wgpu::TextureView, source: &wgpu::TextureView, space: LayerSpace, bounds: [f32; 4], alpha: f32, mask:Option<crate::vline::transform::RoundedClip>) {
        let buffer = self.device.create_buffer(&BufferDescriptor {
            label: Some("opacity-composite"), size: 192, usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST, mapped_at_creation: false,
        });
        let mut values = vec![bounds[0] - space.origin[0], bounds[1] - space.origin[1], bounds[2], bounds[3], space.size.0 as f32, space.size.1 as f32, alpha, 0.0,
            space.origin[0],space.origin[1],0.0,0.0];
        if let Some(mask) = mask {
            let [a,b,c,d,e,f] = mask.transform.inverse().expect("validated rounded clip").0;
            let shape = crate::vline::transform::RoundedShape { rect: mask.rect, corners: mask.radii() };
            let (caster, owner, mode, blur) = mask.effect.map_or((shape, shape, 0.0, 0.0), |effect|
                (effect.caster, effect.owner, effect.edge.map_or(if effect.inset { 2.0 } else { 1.0 },
                    |edge| 3.0 + f32::from(edge)), effect.blur));
            values.extend(caster.rect);
            values.extend([a,c,e,0.0,b,d,f,0.0,mask.radius,1.0,mode,blur]);
            values.extend(caster.corners.0.into_iter().flatten());
            values.extend(owner.rect);
            values.extend(owner.corners.0.into_iter().flatten());
        } else { values.extend([0.0; 36]); }
        let bytes: Vec<_> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        self.queue.write_buffer(&buffer, 0, &bytes);
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("opacity-composite"), layout: &self.opacity_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(source) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.text_sampler) },
            ],
        });
        let mut encoder = self.device.create_command_encoder(&CommandEncoderDescriptor { label: Some("opacity-composite") });
        {
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("opacity-composite"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: parent, depth_slice: None, resolve_target: None,
                    ops: Operations { load: LoadOp::Load, store: StoreOp::Store },
                })],
                depth_stencil_attachment: None, timestamp_writes: None, occlusion_query_set: None, multiview_mask: None,
            });
            pass.set_viewport(0.0, 0.0, space.size.0 as f32, space.size.1 as f32, 0.0, 1.0);
            pass.set_pipeline(&self.opacity_pipeline);
            pass.set_bind_group(0, &self.bind_group_bg, &[]);
            pass.set_bind_group(1, &self.identity_transform, &[]);
            pass.set_bind_group(2, &bind, &[]);
            pass.draw(0..6, 0..1);
        }
        self.queue.submit([encoder.finish()]);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_group_level(&self, view: &wgpu::TextureView, space: LayerSpace, bindings: Option<&LayerBindings>, order: &[SceneDraw], groups: &[Option<OpacityGroup>], views: &[wgpu::TextureView], range: std::ops::Range<usize>, mut clip: Option<[f32; 4]>, clear: wgpu::Color) {
        let mut clear = Some(clear);
        let mut start = range.start;
        let mut index = start;
        while index < range.end {
            if let Some(group) = groups[index] {
                self.draw_segment(view, space, bindings, &order[start..index], &mut clip, clear.take(),start);
                if group.alpha > 0.0 {
                    if let Some(bounds) = group.bounds {
                        let child = &views[group.depth];
                        let child_space = LayerSpace { origin: [bounds[0], bounds[1]], size: (bounds[2] as u32, bounds[3] as u32) };
                        let child_bindings = self.layer_bindings(child_space);
                        self.draw_group_level(child, child_space, Some(&child_bindings), order, groups, views, index + 1..group.end, group.clip, wgpu::Color::TRANSPARENT);
                        self.composite_layer(view, child, space, bounds, group.alpha,group.mask);
                    }
                }
                clip = group.clip;
                index = group.end + 1;
                start = index;
            } else { index += 1; }
        }
        self.draw_segment(view, space, bindings, &order[start..range.end], &mut clip, clear,start);
    }

    /// 按显式层叠序交错各实例流。含阴影时必须提供顺序，不能从流推测 inset 的位置。
    pub fn draw(&self, view: &wgpu::TextureView) {
        assert!(self.shadow_draw == 0 || self.draw_order.is_some(),
            "shadow rendering requires an explicit draw order");
        if let Some(order) = &self.draw_order {
            if order.iter().any(|item| matches!(item, SceneDraw::PushOpacity(_) | SceneDraw::PopOpacity | SceneDraw::PushRoundedClip(_) | SceneDraw::PopRoundedClip)) {
                let groups = self.opacity_groups(order).unwrap_or_else(|error| panic!("opacity composition: {error}"));
                let views = self.opacity_views(&groups).unwrap_or_else(|error| panic!("opacity composition: {error}"));
                self.draw_group_level(view, LayerSpace { origin: [0.0; 2], size: self.size() }, None,
                    order, &groups, &views, 0..order.len(), None, self.clear);
                return;
            }
        }
        self.opacity_targets.borrow_mut().clear();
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
            if let Some(order) = &self.draw_order {
                self.encode_items(&mut pass, order, &mut None,
                    LayerSpace { origin: [0.0; 2], size: self.size() }, None,0);
            } else {
                pass.set_bind_group(1,&self.identity_transform,&[]);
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

    #[test]
    fn rounded_clip_pool_releases_after_scope_removal_and_keeps_square_fast_path() {
        use crate::vline::transform::{Affine,RoundedClip};
        let mut renderer=Renderer::new_offscreen(32,32);
        renderer.set_clear([0.0;4]); renderer.ensure_offscreen();
        let mut font=FontSystem::new(); let mut scene=Scene::new(&mut font);
        scene.set_background(&[QuadInstance::solid(0.0,0.0,32.0,32.0,[0.0,0.0,1.0,1.0])]);
        renderer.upload(&mut scene);
        let mask=RoundedClip::uniform([2.0,2.0,28.0,28.0],10.0,Affine::IDENTITY);
        for masked in [true,false,true,false] {
            renderer.set_draw_order(if masked {vec![SceneDraw::PushRoundedClip(mask),SceneDraw::Quad(0),SceneDraw::PopRoundedClip]}
                else {vec![SceneDraw::Clip(Some(mask.rect)),SceneDraw::Quad(0)]});
            renderer.draw(renderer.offscreen_view()); renderer.poll_wait();
            assert_eq!(renderer.opacity_targets.borrow().len(),usize::from(masked));
            assert!(renderer.transform_bindings.is_none(),"rounded-only scopes do not allocate affine state bindings");
            let (_,_,pixels)=renderer.read_offscreen();
            let corner=&pixels[(3*32+3)*4..(3*32+3)*4+4];
            assert_eq!(corner,if masked {&[0,0,0,0]} else {&[0,0,255,255]},"mask removal must restore square content");
        }
        for depth in [32usize,33] {
            let mut order=vec![SceneDraw::PushRoundedClip(mask);depth];
            order.push(SceneDraw::Quad(0));
            order.extend(vec![SceneDraw::PopRoundedClip;depth]);
            assert_eq!(renderer.opacity_groups(&order).is_ok(),depth==32,"mask depth bound {depth}");
        }
        assert!(renderer.opacity_groups(&[SceneDraw::PushRoundedClip(mask),SceneDraw::PopOpacity]).is_err());
    }

    #[test]
    fn shadow_serialization_preserves_quad_stride_and_attribute_offsets() {
        let shadow = ShadowInstance {
            rect: [1.0, 2.0, 3.0, 4.0], color: [5.0, 6.0, 7.0, 8.0],
            caster: [9.0, 10.0, 11.0, 12.0], clip: [13.0, 14.0, 15.0, 16.0],
            params: [17.0, 18.0, 19.0, 20.0],
        };
        let mut bytes = Vec::new();
        push_shadow_instances(&mut bytes, &[shadow]);
        assert_eq!(bytes.len(), 80);
        assert_eq!(std::mem::size_of::<ShadowInstance>(), 80);
        for (index, chunk) in bytes.chunks_exact(4).enumerate() {
            assert_eq!(f32::from_le_bytes(chunk.try_into().unwrap()), index as f32 + 1.0);
        }
        for (index, attribute) in SHADOW_ATTRS.iter().enumerate() {
            assert_eq!(attribute.offset, index as u64 * 16);
            assert_eq!(attribute.shader_location, index as u32);
            assert_eq!(attribute.format, wgpu::VertexFormat::Float32x4);
        }
        let quad = QuadInstance::image([1.0, 2.0, 3.0, 4.0], 0.5, [0.1, 0.2, 0.3, 0.4]);
        assert_eq!(QuadInstance::STRIDE, 48);
        assert_eq!(std::mem::size_of::<QuadInstance>(), 48);
        assert_eq!(instances_to_bytes(&[quad]).len(), 48);
        assert_eq!(INSTANCE_ATTRS.iter().map(|a| a.offset).collect::<Vec<_>>(), vec![0, 16, 32]);
    }

    #[test]
    fn shadow_scene_upload_clears_draw_count_and_restores_pixels() {
        let mut renderer = Renderer::new_offscreen(32, 24);
        renderer.set_clear([0.0; 4]);
        renderer.set_draw_order(vec![SceneDraw::Shadow(0)]);
        renderer.ensure_offscreen();
        let mut font = FontSystem::new();
        let mut scene = Scene::new(&mut font);
        let shadow = ShadowInstance {
            rect: [2.0, 2.0, 28.0, 20.0], color: [1.0, 0.0, 0.0, 0.5],
            caster: [0.0; 4], clip: [2.0, 2.0, 28.0, 20.0], params: [0.0, 0.0, 0.0, 1.0],
        };
        for present in [true, false, true] {
            scene.set_shadows(if present { std::slice::from_ref(&shadow) } else { &[] });
            let stats = renderer.upload(&mut scene);
            assert_eq!(renderer.shadow_draw, u32::from(present));
            assert_eq!(scene.shadows().len(), usize::from(present));
            assert_eq!(stats.upload_bytes, if present { 80 } else { 0 });
            assert_eq!(renderer.upload(&mut scene).upload_bytes, 0, "unchanged shadows must not upload");
            renderer.draw(renderer.offscreen_view());
            renderer.poll_wait();
            let (width, _, pixels) = renderer.read_offscreen();
            let at = (10 * width as usize + 16) * 4;
            let expected = if present { [128, 0, 0, 128] } else { [0; 4] };
            assert_eq!(&pixels[at..at + 4], &expected, "present={present}");
        }
    }

    #[test]
    #[should_panic(expected = "shadow rendering requires an explicit draw order")]
    fn shadow_without_draw_order_fails_before_rendering() {
        let mut renderer = Renderer::new_offscreen(8, 8);
        let mut scene = Scene::new(&mut FontSystem::new());
        scene.set_shadows(&[ShadowInstance {
            rect: [0.0, 0.0, 8.0, 8.0], color: [1.0; 4], caster: [0.0; 4],
            clip: [0.0, 0.0, 8.0, 8.0], params: [0.0, 0.0, 0.0, 1.0],
        }]);
        renderer.upload(&mut scene);
        renderer.ensure_offscreen();
        renderer.draw(renderer.offscreen_view());
    }

    #[test]
    fn opacity_fractional_clip_gpu_matches_ungrouped_scissor() {
        let mut renderer = Renderer::new_offscreen(40, 40);
        renderer.set_clear([0.0; 4]);
        renderer.ensure_offscreen();
        let mut scene = Scene::new(&mut FontSystem::new());
        let mut failures = Vec::new();
        for (name, rect, clip, witness) in [
            ("leading-x", [0.0, 0.0, 10.625, 16.0], [10.75, 0.0, 16.0, 16.0], Some((10, 8))),
            ("leading-y", [0.0, 0.0, 16.0, 10.625], [0.0, 10.75, 16.0, 16.0], Some((8, 10))),
            ("leading-xy", [0.0, 0.0, 10.625, 10.625], [10.75, 10.75, 16.0, 16.0], Some((10, 10))),
            ("trailing-x", [10.375, 0.0, 12.0, 16.0], [0.0, 0.0, 10.25, 16.0], Some((10, 8))),
            ("trailing-y", [0.0, 10.375, 16.0, 12.0], [0.0, 0.0, 16.0, 10.25], Some((8, 10))),
            ("negative-clip", [10.375, 0.0, 10.0, 10.625], [-4.25, -5.25, 14.5, 16.0], Some((10, 8))),
            ("viewport-right", [0.0, 0.0, 39.625, 16.0], [39.75, -2.5, 16.0, 50.0], Some((39, 8))),
            ("viewport-corner", [-2.0, -2.0, 41.625, 41.625], [39.75, 39.75, 20.0, 20.0], Some((39, 39))),
            ("outside-negative", [0.0, 0.0, 40.0, 40.0], [-20.5, -10.5, 10.0, 10.0], None),
            ("outside-viewport", [0.0, 0.0, 40.0, 40.0], [40.25, 0.0, 5.0, 16.0], None),
        ] {
            scene.set_background(&[QuadInstance::solid(rect[0], rect[1], rect[2], rect[3], [1.0, 0.0, 0.0, 1.0])]);
            renderer.upload(&mut scene);
            renderer.set_draw_order(vec![SceneDraw::Clip(Some(clip)), SceneDraw::Quad(0)]);
            renderer.draw(renderer.offscreen_view());
            renderer.poll_wait();
            let (_, _, original) = renderer.read_offscreen();
            let offset = witness.map(|(x, y)| (y * 40 + x) * 4);
            if let Some(offset) = offset {
                assert_eq!(&original[offset..offset + 4], &[255, 0, 0, 255],
                    "{name}: ungrouped scissor must admit the witness pixel, rect={rect:?} clip={clip:?}");
            } else {
                assert!(original.iter().all(|&value| value == 0), "{name}: off-viewport control must be empty");
            }
            for (inherited, alpha) in [(false, 0.5), (true, 0.5), (false, 1.0), (true, 1.0)] {
                let order = if inherited {
                    vec![SceneDraw::Clip(Some(clip)), SceneDraw::PushOpacity(alpha), SceneDraw::Quad(0), SceneDraw::PopOpacity]
                } else {
                    vec![SceneDraw::PushOpacity(alpha), SceneDraw::Clip(Some(clip)), SceneDraw::Quad(0), SceneDraw::PopOpacity]
                };
                renderer.set_draw_order(order);
                renderer.draw(renderer.offscreen_view());
                renderer.poll_wait();
                let (_, _, actual) = renderer.read_offscreen();
                let mismatches = actual.iter().zip(&original).filter(|(actual, original)| {
                    actual.abs_diff((**original as f32 * alpha).round() as u8) > 1
                }).count();
                let channel = (255.0 * alpha).round() as u8;
                println!("fractional-clip {name} inherited={inherited} alpha={alpha} rect={rect:?} clip={clip:?} witness={witness:?} original={:?} actual={:?} expected={:?} channel_mismatches={mismatches} frame=40x40",
                    offset.map(|i| &original[i..i + 4]), offset.map(|i| &actual[i..i + 4]),
                    witness.map(|_| [channel, 0, 0, channel]));
                if mismatches != 0 { failures.push((name, inherited, alpha, mismatches)); }
            }
        }
        assert!(failures.is_empty(), "grouping must preserve outward-rounded GPU scissor coverage: {failures:?}");
    }

    #[test]
    fn opacity_fractional_clip_nested_gpu_keeps_edge_and_other_ink() {
        let mut renderer = Renderer::new_offscreen(40, 32);
        renderer.set_clear([0.0; 4]);
        renderer.ensure_offscreen();
        let mut scene = Scene::new(&mut FontSystem::new());
        scene.set_background(&[
            QuadInstance::solid(0.0, 0.0, 10.625, 16.0, [1.0, 0.0, 0.0, 1.0]),
            QuadInstance::solid(20.25, 4.25, 5.0, 8.0, [0.0, 1.0, 0.0, 1.0]),
        ]);
        renderer.upload(&mut scene);
        let items = vec![SceneDraw::Clip(Some([10.75, -2.25, 16.0, 22.0])), SceneDraw::Quad(0), SceneDraw::Quad(1)];
        renderer.set_draw_order(items.clone());
        renderer.draw(renderer.offscreen_view());
        renderer.poll_wait();
        let (_, _, original) = renderer.read_offscreen();
        assert_eq!(&original[(8 * 40 + 10) * 4..(8 * 40 + 10) * 4 + 4], &[255, 0, 0, 255]);
        assert_eq!(&original[(8 * 40 + 22) * 4..(8 * 40 + 22) * 4 + 4], &[0, 255, 0, 255]);
        let mut grouped = vec![SceneDraw::PushOpacity(0.5), SceneDraw::PushOpacity(0.5)];
        grouped.extend(items);
        grouped.extend([SceneDraw::PopOpacity, SceneDraw::PopOpacity]);
        renderer.set_draw_order(grouped);
        renderer.draw(renderer.offscreen_view());
        renderer.poll_wait();
        let (_, _, actual) = renderer.read_offscreen();
        let mismatches = actual.iter().zip(&original).filter(|(actual, original)| {
            actual.abs_diff((**original as f32 * 0.25).round() as u8) > 1
        }).count();
        println!("fractional-clip nested visible-sibling edge_actual={:?} edge_expected=[64,0,0,64] channel_mismatches={mismatches} frame=40x32",
            &actual[(8 * 40 + 10) * 4..(8 * 40 + 10) * 4 + 4]);
        assert_eq!(mismatches, 0, "a nonempty nested layer must also retain the rounded clip edge");
    }

    #[test]
    fn opacity_decimal_clip_rounds_in_frame_before_layer_translation() {
        let mut renderer = Renderer::new_offscreen(40, 40);
        renderer.set_clear([0.0; 4]);
        renderer.ensure_offscreen();
        let mut scene = Scene::new(&mut FontSystem::new());
        let mut failures = Vec::new();
        for (name, clip, sibling, edge, outside) in [
            ("x", [10.6, 0.0, 0.4, 16.0], [20.0, 0.0, 2.0, 2.0], (10, 8), (11, 8)),
            ("y", [0.0, 10.6, 16.0, 0.4], [0.0, 20.0, 2.0, 2.0], (8, 10), (8, 11)),
        ] {
            scene.set_background(&[
                QuadInstance::solid(0.0, 0.0, 16.0, 16.0, [1.0, 0.0, 0.0, 1.0]),
                QuadInstance::solid(sibling[0], sibling[1], sibling[2], sibling[3], [0.0, 1.0, 0.0, 1.0]),
            ]);
            renderer.upload(&mut scene);
            let items = vec![SceneDraw::Clip(Some(clip)), SceneDraw::Quad(0), SceneDraw::Clip(None), SceneDraw::Quad(1)];
            renderer.set_draw_order(items.clone());
            renderer.draw(renderer.offscreen_view());
            renderer.poll_wait();
            let (_, _, original) = renderer.read_offscreen();
            let edge = (edge.1 * 40 + edge.0) * 4;
            let outside = (outside.1 * 40 + outside.0) * 4;
            assert_eq!(&original[edge..edge + 4], &[255, 0, 0, 255]);
            assert_eq!(&original[outside..outside + 4], &[0; 4]);
            for depth in [1, 2] {
                let mut order = vec![SceneDraw::PushOpacity(0.5); depth];
                order.extend(items.iter().copied());
                order.extend(vec![SceneDraw::PopOpacity; depth]);
                renderer.set_draw_order(order);
                renderer.draw(renderer.offscreen_view());
                renderer.poll_wait();
                let (_, _, actual) = renderer.read_offscreen();
                let alpha = 0.5f32.powi(depth as i32);
                let mismatches = actual.iter().zip(&original).filter(|(a, b)| {
                    a.abs_diff((**b as f32 * alpha).round() as u8) > 1
                }).count();
                println!("decimal-clip axis={name} depth={depth} clip={clip:?} outside_actual={:?} expected=[0,0,0,0] mismatches={mismatches} frame=40x40", &actual[outside..outside + 4]);
                if mismatches != 0 { failures.push((name, depth, mismatches)); }
            }
        }
        assert!(failures.is_empty(), "decimal clip endpoints changed after layer translation: {failures:?}");
    }

    #[test]
    fn opacity_text_bounds_scan_only_dirty_or_relaid_out_glyphs() {
        let mut renderer = Renderer::new_offscreen(320, 160);
        let mut font = FontSystem::new();
        let mut swash = SwashCache::new();
        let mut scene = Scene::new(&mut font);
        let mut lines = vec![
            spec("Bounds cache", 8.0, [0.0, 1.0, 0.0, 1.0], 18.0),
            spec("Second line", 48.0, [1.0, 0.0, 0.0, 1.0], 18.0),
        ];
        scene.set_lines(&renderer.queue, &mut font, &mut swash, &mut renderer.atlas, &lines);
        let mut counts = Vec::new();
        let used = |scene: &Scene| scene.lines.iter().map(|line| line.used as usize).sum::<usize>();
        assert!(used(&scene) > 0, "work-count fixture must contain real glyphs");
        counts.push(("initial-full", renderer.upload(&mut scene).text_bounds_glyphs, used(&scene)));
        let first_bounds = renderer.text_bounds.clone();
        counts.push(("clean-no-order", renderer.upload(&mut scene).text_bounds_glyphs, 0));
        scene.scroll = [7.0, -3.0];
        counts.push(("scroll-only", renderer.upload(&mut scene).text_bounds_glyphs, 0));
        assert_eq!(renderer.text_bounds, first_bounds, "scroll belongs to uniforms, not cached glyph bounds");
        let mut moved = first_bounds[0].expect("first line bounds");
        moved[0] += 7.0;
        moved[1] -= 3.0;
        assert_eq!(renderer.item_bounds(SceneDraw::Text(0)), Some(moved));

        // New groups may be installed after a clean upload; old order is not a cache key.
        renderer.set_draw_order(vec![SceneDraw::PushOpacity(0.5), SceneDraw::Text(0), SceneDraw::PopOpacity]);
        assert!(renderer.opacity_groups(renderer.draw_order.as_ref().unwrap()).unwrap()[0].unwrap().bounds.is_some());
        counts.push(("clean-grouped", renderer.upload(&mut scene).text_bounds_glyphs, 0));
        lines[1].text = "Edited";
        scene.set_lines(&renderer.queue, &mut font, &mut swash, &mut renderer.atlas, &lines);
        assert_eq!(scene.stats.shaped_lines, 1);
        let changed = renderer.upload(&mut scene);
        assert!(!changed.full_upload, "within-capacity edit stays on the dirty-line path");
        counts.push(("one-line-edit", changed.text_bounds_glyphs, scene.lines[1].used as usize));
        assert_eq!(renderer.text_bounds[0], first_bounds[0]);

        lines[1].color[3] = 0.0;
        scene.set_lines(&renderer.queue, &mut font, &mut swash, &mut renderer.atlas, &lines);
        assert_eq!((scene.stats.shaped_lines, scene.stats.painted_lines), (0, 1));
        counts.push(("alpha-hide", renderer.upload(&mut scene).text_bounds_glyphs, scene.lines[1].used as usize));
        assert_eq!(renderer.text_bounds[1], None);
        lines[1].color[3] = 1.0;
        scene.set_lines(&renderer.queue, &mut font, &mut swash, &mut renderer.atlas, &lines);
        assert_eq!((scene.stats.shaped_lines, scene.stats.painted_lines), (0, 1));
        counts.push(("alpha-restore", renderer.upload(&mut scene).text_bounds_glyphs, scene.lines[1].used as usize));
        assert!(renderer.text_bounds[1].is_some());

        lines[0].origin = [13.0, 16.0];
        scene.set_lines(&renderer.queue, &mut font, &mut swash, &mut renderer.atlas, &lines);
        counts.push(("origin-change", renderer.upload(&mut scene).text_bounds_glyphs, scene.lines[0].used as usize));
        assert_ne!(renderer.text_bounds[0], first_bounds[0]);
        let long = "W".repeat(MIN_LINE_CAPACITY as usize + 5);
        lines[0].text = &long;
        scene.set_lines(&renderer.queue, &mut font, &mut swash, &mut renderer.atlas, &lines);
        let grown = renderer.upload(&mut scene);
        assert!(grown.full_upload);
        assert!(renderer.text_ranges[1].0 > MIN_LINE_CAPACITY, "slot growth must move the next line range");
        counts.push(("layout-growth", grown.text_bounds_glyphs, used(&scene)));
        lines.truncate(1);
        scene.set_lines(&renderer.queue, &mut font, &mut swash, &mut renderer.atlas, &lines);
        let shortened = renderer.upload(&mut scene);
        assert!(shortened.full_upload);
        assert_eq!((renderer.text_bounds.len(), renderer.text_ranges.len()), (1, 1));
        counts.push(("line-count-shrink", shortened.text_bounds_glyphs, used(&scene)));
        scene.set_lines(&renderer.queue, &mut font, &mut swash, &mut renderer.atlas, &[]);
        counts.push(("empty", renderer.upload(&mut scene).text_bounds_glyphs, 0));
        assert!(renderer.text_bounds.is_empty() && renderer.text_ranges.is_empty());
        counts.push(("empty-clean", renderer.upload(&mut scene).text_bounds_glyphs, 0));
        scene.set_lines(&renderer.queue, &mut font, &mut swash, &mut renderer.atlas, &lines);
        counts.push(("restore", renderer.upload(&mut scene).text_bounds_glyphs, used(&scene)));
        assert_eq!(renderer.text_bounds.len(), 1);
        assert!(renderer.text_bounds[0].is_some());
        for (name, actual, expected) in &counts {
            println!("glyph-bounds {name}: visited={actual} expected={expected}");
        }
        let failures: Vec<_> = counts.iter().filter(|(_, actual, expected)| actual != expected).collect();
        assert!(failures.is_empty(), "glyph bounds must follow the upload dirty cache: {failures:?}");
    }

    #[test]
    fn opacity_cached_bounds_keep_live_text_image_shadow_and_late_order_pixels() {
        let mut renderer = Renderer::new_offscreen(224, 112);
        renderer.set_clear([0.0; 4]);
        renderer.ensure_offscreen();
        let mut font = FontSystem::new();
        let mut swash = SwashCache::new();
        let mut scene = Scene::new(&mut font);
        let image = raster(2, 2, [255, 0, 0, 128]);
        // No-group -> group after upload, scroll-only, repaint-only alpha, changed
        // origins/counts, then empty/have/empty. No second shaping or draw path.
        for (step, present, alpha, scroll, x, second) in [
            ("empty-initial", false, 1.0, [0.0, 0.0], 0.0, false),
            ("first-live", true, 1.0, [0.0, 0.0], 6.0, false),
            ("scroll-only", true, 1.0, [7.0, -3.0], 6.0, false),
            ("alpha-zero", true, 0.0, [7.0, -3.0], 6.0, false),
            ("alpha-restored", true, 1.0, [7.0, -3.0], 6.0, false),
            ("moved-two-lines", true, 1.0, [7.0, -3.0], 24.0, true),
            ("one-line", true, 1.0, [7.0, -3.0], 24.0, false),
            ("empty", false, 1.0, [0.0, 0.0], 0.0, false),
            ("have-again", true, 1.0, [0.0, 0.0], 12.0, true),
            ("empty-final", false, 1.0, [0.0, 0.0], 0.0, false),
        ] {
            let mut lines = Vec::new();
            if present {
                let mut line = spec("Live bounds", 10.0, [0.0, 1.0, 0.0, alpha], 18.0);
                line.origin[0] = x;
                lines.push(line);
                if second { lines.push(spec("Second", 42.0, [0.0, 1.0, 0.0, alpha], 18.0)); }
            }
            scene.set_lines(&renderer.queue, &mut font, &mut swash, &mut renderer.atlas, &lines);
            scene.scroll = scroll;
            let images = if present {
                vec![ImageSpec { key: "r6-live", rect: [4.0 + x, 80.0, 10.0, 10.0], alpha: 1.0, asset: Some(&image) }]
            } else { Vec::new() };
            scene.set_images(&renderer.queue, &mut renderer.images, &images);
            let shadows = if present { vec![ShadowInstance {
                rect: [184.0, 74.0, 24.0, 22.0], color: [0.0, 0.0, 1.0, 0.5],
                caster: [0.0; 4], clip: [184.0, 74.0, 24.0, 22.0], params: [0.0, 0.0, 0.0, 1.0],
            }] } else { Vec::new() };
            scene.set_shadows(&shadows);
            renderer.set_draw_order(Vec::new());
            renderer.upload(&mut scene);
            let mut items = Vec::new();
            if present {
                items.extend([SceneDraw::Image(0), SceneDraw::Shadow(0)]);
                items.extend((0..lines.len()).rev().map(SceneDraw::Text));
            }
            renderer.set_draw_order(items.clone());
            renderer.draw(renderer.offscreen_view());
            renderer.poll_wait();
            let (_, _, original) = renderer.read_offscreen();
            assert_eq!(original.chunks_exact(4).any(|pixel| pixel[1] > 0), present && alpha > 0.0, "{step}: text control");
            assert_eq!(original.chunks_exact(4).any(|pixel| pixel[0] > 0), present, "{step}: image control");
            assert_eq!(original.chunks_exact(4).any(|pixel| pixel[2] > 0), present, "{step}: shadow control");
            let mut grouped = vec![SceneDraw::PushOpacity(0.5)];
            grouped.extend(items);
            grouped.push(SceneDraw::PopOpacity);
            renderer.set_draw_order(grouped);
            renderer.draw(renderer.offscreen_view());
            renderer.poll_wait();
            let (_, _, actual) = renderer.read_offscreen();
            for (index, (&actual, &original)) in actual.iter().zip(&original).enumerate() {
                let expected = (original as f32 * 0.5).round() as u8;
                assert!(actual.abs_diff(expected) <= 1,
                    "{step}: cached grouped channel {index} actual={actual} expected={expected} frame=224x112");
            }
            assert_eq!(renderer.opacity_targets.borrow().is_empty(), !present, "{step}: no stale group bounds");
        }
    }

    #[test]
    fn opacity_balanced_depth_boundary_allows_32_rejects_33() {
        let renderer = Renderer::new_offscreen(16, 16);
        let nested = |depth| {
            let mut order = vec![SceneDraw::PushOpacity(0.5); depth];
            order.extend(std::iter::repeat_n(SceneDraw::PopOpacity, depth));
            order
        };
        let allowed = renderer.opacity_groups(&nested(32)).expect("32 balanced nested groups are allowed");
        assert_eq!(allowed.iter().flatten().count(), 32);
        assert_eq!(allowed.iter().flatten().map(|group| group.depth).max(), Some(31));
        let result = renderer.opacity_groups(&nested(33));
        let error = result.err().expect("33 balanced nested groups must fail for depth, not balance");
        println!("balanced-depth allowed=32 rejected=33 error={error}");
        assert!(error.contains("depth") && error.contains("draw 32"), "depth attribution: {error}");
        assert!(!error.contains("unclosed") && !error.contains("unmatched") && !error.contains("count"));
    }

    #[test]
    fn opacity_balanced_count_boundary_allows_4096_rejects_4097() {
        let renderer = Renderer::new_offscreen(16, 16);
        let siblings = |count| {
            (0..count).flat_map(|_| [SceneDraw::PushOpacity(0.5), SceneDraw::PopOpacity]).collect::<Vec<_>>()
        };
        let allowed = renderer.opacity_groups(&siblings(4096)).expect("4096 balanced sibling groups are allowed");
        assert_eq!(allowed.iter().flatten().count(), 4096);
        assert!(allowed.iter().flatten().all(|group| group.depth == 0 && group.bounds.is_none()));
        let result = renderer.opacity_groups(&siblings(4097));
        let error = result.err().expect("4097 balanced siblings must fail for count, not depth/balance");
        println!("balanced-count allowed=4096 rejected=4097 error={error}");
        assert_eq!(error, "opacity group count exceeds 4096");
    }

    #[test]
    fn opacity_groups_validate_balance_values_and_depth_before_drawing() {
        let renderer = Renderer::new_offscreen(16, 16);
        for order in [
            vec![SceneDraw::PopOpacity],
            vec![SceneDraw::PushOpacity(0.5)],
            vec![SceneDraw::PushOpacity(f32::NAN), SceneDraw::PopOpacity],
            vec![SceneDraw::PushOpacity(f32::INFINITY), SceneDraw::PopOpacity],
            vec![SceneDraw::PushOpacity(f32::NEG_INFINITY), SceneDraw::PopOpacity],
            vec![SceneDraw::PushOpacity(-0.1), SceneDraw::PopOpacity],
            vec![SceneDraw::PushOpacity(1.1), SceneDraw::PopOpacity],
            // Unclosed-order control only; the balanced depth witness is separate.
            vec![SceneDraw::PushOpacity(0.5); MAX_OPACITY_DEPTH + 1],
            vec![SceneDraw::Clip(Some([f32::NAN, 0.0, 1.0, 1.0]))],
        ] {
            assert!(renderer.opacity_groups(&order).is_err(), "invalid group order: {order:?}");
        }
        assert!(renderer.opacity_groups(&[SceneDraw::PushOpacity(1.0), SceneDraw::PopOpacity]).is_ok());
    }

    #[test]
    fn opacity_zero_ancestor_and_empty_groups_do_not_allocate_textures() {
        let mut renderer = Renderer::new_offscreen(64, 64);
        let mut scene = Scene::new(&mut FontSystem::new());
        scene.set_background(&[QuadInstance::solid(10.0, 10.0, 40.0, 40.0, [1.0; 4])]);
        renderer.upload(&mut scene);
        let groups = renderer.opacity_groups(&[
            SceneDraw::PushOpacity(0.0), SceneDraw::PushOpacity(0.5), SceneDraw::Quad(0),
            SceneDraw::PopOpacity, SceneDraw::PopOpacity,
            SceneDraw::PushOpacity(0.5), SceneDraw::PopOpacity,
        ]).unwrap();
        assert!(renderer.opacity_views(&groups).unwrap().is_empty(), "no visible group ink, no targets");
        assert!(renderer.opacity_targets.borrow().is_empty());
    }

    fn opacity_budget_groups(sizes: &[(u32, u32)]) -> Vec<Option<OpacityGroup>> {
        sizes.iter().enumerate().map(|(depth, &(width, height))| Some(OpacityGroup {
            end: 0, depth, alpha: 0.5, bounds: Some([0.0, 0.0, width as f32, height as f32]), clip: None, mask:None,
        })).collect()
    }

    #[test]
    fn opacity_target_budget_rgba8_exact_and_one_texel_over() {
        for format in [TextureFormat::Rgba8Unorm, TextureFormat::Bgra8Unorm, TextureFormat::Rgba8UnormSrgb] {
            let exact = [(4096, 4096)];
            assert_eq!(opacity_target_sizes(&opacity_budget_groups(&exact), format, 8192).unwrap(), exact);
            let over = [(4096, 4096), (1, 1)];
            let error = opacity_target_sizes(&opacity_budget_groups(&over), format, 8192).unwrap_err();
            println!("opacity-budget format={format:?} exact_bytes=67108864 over_bytes=67108868 error={error}");
            assert!(error.contains("budget") && error.contains("67108868"), "one-texel attribution: {error}");
            // Accumulation, not just a per-texture cap.
            let split = [(4096, 2048), (4096, 2048)];
            assert_eq!(opacity_target_sizes(&opacity_budget_groups(&split), format, 8192).unwrap(), split);
            let split_over = [(4096, 2048), (4096, 2048), (1, 1)];
            assert!(opacity_target_sizes(&opacity_budget_groups(&split_over), format, 8192).unwrap_err().contains("67108868"));
        }
    }

    #[test]
    fn opacity_target_budget_wide_formats_use_actual_texel_bytes() {
        for (format, height, bytes_per_texel) in [
            (TextureFormat::Rgba16Float, 2048, 8),
            (TextureFormat::Rgba32Float, 1024, 16),
        ] {
            let exact = [(4096, height)];
            assert_eq!(opacity_target_sizes(&opacity_budget_groups(&exact), format, 8192).unwrap(), exact);
            let over = [(4096, height), (1, 1)];
            let result = opacity_target_sizes(&opacity_budget_groups(&over), format, 8192);
            let expected_bytes = 64 * 1024 * 1024 + bytes_per_texel;
            println!("opacity-budget format={format:?} one_texel_over={expected_bytes} result={result:?}");
            let error = result.expect_err("wide-format 64MiB plus one texel must be rejected before GPU allocation");
            assert!(error.contains("budget") && error.contains(&expected_bytes.to_string()), "actual-format attribution: {error}");
        }
    }

    #[test]
    fn opacity_target_budget_rgba16_rejects_rgba8_sized_layer() {
        let groups = opacity_budget_groups(&[(4096, 4096)]);
        let result = opacity_target_sizes(&groups, TextureFormat::Rgba16Float, 8192);
        println!("opacity-budget Rgba16Float 4096x4096 actual_bytes=134217728 result={result:?}");
        let error = result.expect_err("RGBA16Float 4096x4096 is 128MiB, not 64MiB");
        assert!(error.contains("budget") && error.contains("134217728"));
    }

    #[test]
    fn opacity_target_budget_dimension_is_separate_from_bytes() {
        for format in [TextureFormat::Rgba8Unorm, TextureFormat::Rgba16Float] {
            assert_eq!(opacity_target_sizes(&opacity_budget_groups(&[(8192, 1)]), format, 8192).unwrap(), [(8192, 1)]);
            let result = opacity_target_sizes(&opacity_budget_groups(&[(8193, 1)]), format, 8192);
            println!("opacity-dimension format={format:?} dimensions=8193x1 limit=8192 result={result:?}");
            let error = result.unwrap_err();
            assert!(error.contains("dimension") && error.contains("8193") && error.contains("8192"),
                "dimension-only failure must not be disguised as a byte-budget failure: {error}");
        }
    }

    #[test]
    fn opacity_pool_budget_and_have_empty_have_lifecycle() {
        let mut renderer = Renderer::new_offscreen(48, 32);
        renderer.set_clear([0.0; 4]);
        renderer.ensure_offscreen();
        let mut font = FontSystem::new();
        let mut scene = Scene::new(&mut font);
        scene.set_background(&[QuadInstance::solid(4.0, 6.0, 12.0, 8.0, [1.0, 0.0, 0.0, 1.0])]);
        renderer.upload(&mut scene);
        let order = vec![SceneDraw::PushOpacity(0.5), SceneDraw::Quad(0), SceneDraw::PopOpacity];
        for present in [true, false, true] {
            renderer.set_draw_order(if present { order.clone() } else { Vec::new() });
            renderer.draw(renderer.offscreen_view());
            renderer.poll_wait();
            let (_, _, pixels) = renderer.read_offscreen();
            let pixel = &pixels[(10 * 48 + 10) * 4..(10 * 48 + 10) * 4 + 4];
            assert_eq!(pixel, if present { &[128, 0, 0, 128] } else { &[0; 4] });
            let pool = renderer.opacity_targets.borrow();
            assert_eq!(pool.len(), usize::from(present));
            if present { assert_eq!(pool[0].size, (12, 8), "allocate ink extent, not whole viewport"); }
        }
        let impossible = vec![Some(OpacityGroup { end: 1, depth: 0, alpha: 0.5, bounds: Some([0.0, 0.0, 8192.0, 8192.0]), clip: None, mask:None })];
        assert!(renderer.opacity_views(&impossible).unwrap_err().contains("budget"));
    }

    #[test]
    fn opacity_sibling_reuse_never_samples_previous_larger_layer() {
        let mut renderer = Renderer::new_offscreen(80, 40);
        renderer.set_clear([0.0; 4]);
        renderer.ensure_offscreen();
        let mut scene = Scene::new(&mut FontSystem::new());
        scene.set_background(&[
            QuadInstance::solid(0.0, 0.0, 30.0, 30.0, [1.0, 0.0, 0.0, 1.0]),
            QuadInstance::solid(45.0, 10.0, 10.0, 10.0, [0.0, 0.0, 1.0, 1.0]),
        ]);
        renderer.upload(&mut scene);
        renderer.set_draw_order(vec![
            SceneDraw::PushOpacity(0.5), SceneDraw::Quad(0), SceneDraw::PopOpacity,
            SceneDraw::PushOpacity(0.5), SceneDraw::Quad(1), SceneDraw::PopOpacity,
        ]);
        renderer.draw(renderer.offscreen_view());
        renderer.poll_wait();
        let (_, _, pixels) = renderer.read_offscreen();
        let at = |x: usize, y: usize| &pixels[(y * 80 + x) * 4..(y * 80 + x) * 4 + 4];
        assert_eq!(at(10, 10), &[128, 0, 0, 128]);
        assert_eq!(at(50, 15), &[0, 0, 128, 128]);
        assert_eq!(at(60, 15), &[0; 4]);
        assert_eq!(renderer.opacity_targets.borrow()[0].size, (30, 30));
    }

    #[test]
    fn opacity_images_and_scrolled_text_preserve_premultiplied_pixels() {
        let mut renderer = Renderer::new_offscreen(128, 64);
        renderer.set_clear([0.0; 4]);
        renderer.ensure_offscreen();
        let mut font = FontSystem::new();
        let mut swash = SwashCache::new();
        let mut scene = Scene::new(&mut font);
        let mut text = spec("Opacity", 14.0, [0.0, 1.0, 0.0, 1.0], 18.0);
        text.origin[0] = 20.0;
        scene.set_lines(&renderer.queue, &mut font, &mut swash, &mut renderer.atlas, &[text]);
        scene.scroll = [7.0, -3.0];
        let image = raster(2, 2, [255, 0, 0, 128]);
        scene.set_images(&renderer.queue, &mut renderer.images, &[
            ImageSpec { key: "opacity-raster", rect: [3.0, 42.0, 10.0, 10.0], alpha: 1.0, asset: Some(&image) },
        ]);
        renderer.upload(&mut scene);
        let items = vec![SceneDraw::Image(0), SceneDraw::Text(0)];
        renderer.set_draw_order(items.clone());
        renderer.draw(renderer.offscreen_view());
        renderer.poll_wait();
        let (_, _, before) = renderer.read_offscreen();
        assert!(before.chunks_exact(4).any(|p| p[1] > 0), "text control must contain ink");
        let mut grouped = vec![SceneDraw::PushOpacity(0.5)];
        grouped.extend(items);
        grouped.push(SceneDraw::PopOpacity);
        renderer.set_draw_order(grouped);
        renderer.draw(renderer.offscreen_view());
        renderer.poll_wait();
        let (_, _, after) = renderer.read_offscreen();
        for (index, (&actual, &original)) in after.iter().zip(&before).enumerate() {
            let expected = (original as f32 * 0.5).round() as u8;
            assert!(actual.abs_diff(expected) <= 1, "premultiplied channel {index}: actual={actual}, expected={expected}");
        }
        assert_eq!(&after[(46 * 128 + 6) * 4..(46 * 128 + 6) * 4 + 4], &[64, 0, 0, 64]);
    }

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
            shaped: None,
        }
    }

    fn shaped_run(font: &mut FontSystem, text: &str) -> ShapedRun {
        use cosmic_text::{Attrs, Buffer, Metrics, Shaping};
        let mut buffer = Buffer::new(font, Metrics::new(24.0, 34.0));
        buffer.set_size(Some(256.0), Some(34.0));
        buffer.set_text(text, &Attrs::new(), Shaping::Advanced, None);
        buffer.shape_until_scroll(font, false);
        let run = buffer.layout_runs().next().unwrap();
        ShapedRun { glyphs: run.glyphs.to_vec(), baseline: run.line_y }
    }

    #[test]
    fn preshaped_run_reuses_cached_glyphs_and_recolors_without_rasterizing() {
        let mut r = Renderer::new_offscreen(256, 96);
        let mut font = FontSystem::new();
        let mut swash = SwashCache::new();
        let mut scene = Scene::new(&mut font);
        let run = shaped_run(&mut font, "Hi");
        let mut line = spec("Hi", 0.0, [1.0; 4], 24.0);
        line.shaped = Some(&run);
        scene.set_lines(&r.queue, &mut font, &mut swash, &mut r.atlas, std::slice::from_ref(&line));
        let before = scene.lines[0].shaped.clone();
        assert!(before.len() >= 2, "fixture must contain real glyphs");

        scene.set_lines(&r.queue, &mut font, &mut swash, &mut r.atlas, std::slice::from_ref(&line));
        assert_eq!(scene.stats.shaped_lines, 0, "identical supplied glyphs must reuse the cache");
        assert_eq!(scene.stats.painted_lines, 0);
        line.color = [0.2, 0.5, 0.8, 0.4];
        scene.set_lines(&r.queue, &mut font, &mut swash, &mut r.atlas, &[line]);
        assert_eq!(scene.stats.shaped_lines, 0, "theme changes must not rasterize the same glyphs");
        assert_eq!(scene.stats.painted_lines, 1);
        assert_eq!(scene.lines[0].shaped, before);
        assert!(scene.lines[0].instances[..before.len()].iter().all(|quad| quad.color == [0.2, 0.5, 0.8, 0.4]));
    }

    #[test]
    fn preshaped_run_origin_and_baseline_changes_move_the_cached_glyphs() {
        let mut r = Renderer::new_offscreen(256, 96);
        let mut font = FontSystem::new();
        let mut swash = SwashCache::new();
        let mut scene = Scene::new(&mut font);
        let mut run = shaped_run(&mut font, "Hi");
        let mut previous = Vec::<scene::ShapedQuad>::new();
        for (origin, baseline_delta, expected) in [([0.0, 0.0], 0.0, [0.0, 0.0]), ([11.0, 7.0], 0.0, [11.0, 7.0]), ([11.0, 7.0], 5.0, [0.0, 5.0])] {
            run.baseline += baseline_delta;
            let mut line = spec("Hi", origin[1], [1.0; 4], 24.0);
            line.origin = origin;
            line.shaped = Some(&run);
            scene.set_lines(&r.queue, &mut font, &mut swash, &mut r.atlas, &[line]);
            assert_eq!(scene.stats.shaped_lines, 1, "geometry change must invalidate the glyph cache");
            assert!(!scene.lines[0].shaped.is_empty());
            if !previous.is_empty() {
                assert_eq!(scene.lines[0].shaped.len(), previous.len());
                for (after, before) in scene.lines[0].shaped.iter().zip(&previous) {
                    assert_eq!([after.rect[0] - before.rect[0], after.rect[1] - before.rect[1]], expected);
                    assert_eq!(&after.rect[2..], &before.rect[2..]);
                }
            }
            previous = scene.lines[0].shaped.clone();
        }
    }

    #[test]
    fn preshaped_run_glyph_positions_and_colors_are_part_of_cache_identity() {
        let mut r = Renderer::new_offscreen(256, 96);
        let mut font = FontSystem::new();
        let mut swash = SwashCache::new();
        let mut scene = Scene::new(&mut font);
        let run = shaped_run(&mut font, "Hi");
        let mut line = spec("unchanged logical text", 0.0, [1.0; 4], 24.0);
        line.shaped = Some(&run);
        scene.set_lines(&r.queue, &mut font, &mut swash, &mut r.atlas, &[line]);
        let original = scene.lines[0].shaped.clone();
        let mut changed = run.clone();
        changed.glyphs[0].x += 9.0;
        changed.glyphs[0].color_opt = Some(cosmic_text::Color::rgb(255, 0, 0));
        let mut line = spec("unchanged logical text", 0.0, [1.0; 4], 24.0);
        line.shaped = Some(&changed);
        scene.set_lines(&r.queue, &mut font, &mut swash, &mut r.atlas, &[line]);
        assert_eq!(scene.stats.shaped_lines, 1, "same text must not hide supplied glyph changes");
        assert_eq!(scene.lines[0].shaped[0].rect[0] - original[0].rect[0], 9.0);
        assert_eq!(&scene.lines[0].shaped[1..], &original[1..]);
        assert_eq!(scene.lines[0].instances[0].color, [1.0, 0.0, 0.0, 1.0]);

        changed.glyphs[0].color_opt = Some(cosmic_text::Color::rgb(0, 255, 0));
        let mut line = spec("unchanged logical text", 0.0, [1.0; 4], 24.0);
        line.shaped = Some(&changed);
        scene.set_lines(&r.queue, &mut font, &mut swash, &mut r.atlas, &[line]);
        assert_eq!(scene.lines[0].instances[0].color, [0.0, 1.0, 0.0, 1.0], "a color-only glyph update must not keep the prior override");
    }

    #[test]
    fn preshaped_run_is_consumed_instead_of_reshaping_its_text() {
        let mut r = Renderer::new_offscreen(256, 96);
        let mut font = FontSystem::new();
        let mut swash = SwashCache::new();
        let mut scene = Scene::new(&mut font);
        let wide = shaped_run(&mut font, "WW");
        let narrow = shaped_run(&mut font, "ii");
        let mut line = spec("same text", 0.0, [1.0; 4], 24.0);
        line.shaped = Some(&wide);
        scene.set_lines(&r.queue, &mut font, &mut swash, &mut r.atlas, &[line]);
        let before = scene.lines[0].shaped.clone();
        let mut line = spec("same text", 0.0, [1.0; 4], 24.0);
        line.shaped = Some(&narrow);
        scene.set_lines(&r.queue, &mut font, &mut swash, &mut r.atlas, &[line]);
        assert_eq!(scene.stats.shaped_lines, 1);
        assert_eq!(before.len(), 2);
        assert_eq!(scene.lines[0].shaped.len(), 2);
        assert!(scene.lines[0].shaped[1].rect[0] < before[1].rect[0], "new glyph advances must replace the cached shape, not re-shape the unchanged text");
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
        let scissor_rect = |clip, width, height| super::scissor_rect(clip, width, height, [0.0; 2]);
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
            shaped: None,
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
            shaped: None,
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
        assert_eq!(r.img_draw, 3, "draw slots preserve the original image indices");
        assert_eq!(&scene.img()[1..], &[QuadInstance::EMPTY; 2], "missing images cannot carry geometry or UVs");
        r.set_clear([0.0; 4]);
        r.set_draw_order(vec![SceneDraw::Image(0), SceneDraw::Image(1), SceneDraw::Image(2)]);
        r.ensure_offscreen(); r.draw(r.offscreen_view()); r.poll_wait();
        let (_, _, pixels) = r.read_offscreen();
        for (index, pixel) in pixels.chunks_exact(4).enumerate() {
            let expected = if index % 16 < 8 && index / 16 < 8 { [0, 255, 0, 255] } else { [0; 4] };
            assert_eq!(pixel, expected, "only the ready image paints: pixel={index}");
        }

        scene.set_images(&r.queue, &mut r.images, &[]);
        r.upload(&mut scene);
        assert_eq!(r.img_draw, 0, "场景清空后不得绘制任何图像实例");
    }
}

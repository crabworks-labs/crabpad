//! M2.1 字形图集：etagere 货架装箱 + 单张 RGBA8 页。
//!
//! - 缓存键 = `cosmic_text::CacheKey`（font_id/glyph_id/font_size_bits/subpixel bin/weight）
//!   → 与 M1 的逐像素光栅化同一键，位图逐字节一致（视觉零漂移）。
//! - 每字形只光栅化一次（miss），此后全命中；条目 = 归一化 uv + 位图相对笔位置偏移。
//! - 图集满 → 整页重置（generation 递增 → 场景层全量重铺）。16MB 页对编辑器字形量级
//!   余量极大（千级字形 × 32²×4B ≈ 4MB），重置只会在极端混排下发生。
//! - 掩码字形（`SwashContent::Mask`）统一转成 RGBA8 (255,255,255,coverage)，
//!   采样后乘实例色 → 与 M1 的 CPU src-over 数学等价。

use std::collections::HashMap;

use cosmic_text::{CacheKey, FontSystem, SwashCache, SwashContent, SwashImage};
use etagere::{size2, AtlasAllocator};
use wgpu::{
    Extent3d, Origin3d, Queue, TexelCopyBufferLayout, TexelCopyTextureInfo, Texture,
    TextureAspect, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages, TextureView,
};

/// 图集边长（像素）。2048²×4B = 16MB。
pub const ATLAS_SIZE: u32 = 2048;

/// 图集内的一个字形条目。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AtlasEntry {
    /// 归一化采样矩形 u0,v0,u1,v1（整数像素矩形，最近邻采样 → 无 bleed）
    pub uv: [f32; 4],
    /// 位图左上角相对笔位置（physical）的偏移 = (placement.left, -placement.top)
    pub offset: [i32; 2],
    /// 位图像素尺寸（0×0 = 空白字形，如空格）
    pub size: [u32; 2],
}

pub struct GlyphAtlas {
    texture: Texture,
    view: TextureView,
    allocator: AtlasAllocator,
    entries: HashMap<CacheKey, AtlasEntry>,
    /// 页边长（像素）。生产恒等于 `ATLAS_SIZE`；测试可缩小以确定性触发重置路径。
    size: u32,
    /// 每次整页重置递增；场景层据此强制全量重铺（旧 uv 已失效）
    generation: u64,
    pub hits: u64,
    pub misses: u64,
    pub resets: u64,
    pub bytes_uploaded: u64,
}

impl GlyphAtlas {
    pub fn new(device: &wgpu::Device) -> Self {
        Self::with_size(device, ATLAS_SIZE)
    }

    /// 测试用小图集：确定性触发整页重置/溢出兜底（生产路径恒走 `new`）。
    #[cfg(test)]
    pub(crate) fn new_sized(device: &wgpu::Device, size: u32) -> Self {
        Self::with_size(device, size)
    }

    fn with_size(device: &wgpu::Device, size: u32) -> Self {
        let texture = device.create_texture(&TextureDescriptor {
            label: Some("glyph-atlas"),
            size: Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8Unorm,
            usage: TextureUsages::COPY_DST | TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        Self {
            texture,
            view,
            allocator: AtlasAllocator::new(size2(size as i32, size as i32)),
            entries: HashMap::new(),
            size,
            generation: 0,
            hits: 0,
            misses: 0,
            resets: 0,
            bytes_uploaded: 0,
        }
    }

    pub fn view(&self) -> &TextureView {
        &self.view
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn clear_stats(&mut self) {
        self.hits = 0;
        self.misses = 0;
        self.resets = 0;
        self.bytes_uploaded = 0;
    }

    /// 取（或光栅化并上传）一个字形条目。`None` = 该字形无法入图集（防御性跳过）。
    pub fn entry(
        &mut self,
        queue: &Queue,
        font_system: &mut FontSystem,
        swash: &mut SwashCache,
        key: CacheKey,
    ) -> Option<AtlasEntry> {
        if let Some(e) = self.entries.get(&key) {
            self.hits += 1;
            return Some(*e);
        }
        self.misses += 1;
        let image = swash.get_image_uncached(font_system, key)?;
        let (w, h) = (image.placement.width, image.placement.height);
        // 空白字形（空格/零宽）不占图集，登记零矩形
        if w == 0 || h == 0 {
            let e = AtlasEntry {
                uv: [0.0; 4],
                offset: [image.placement.left, -image.placement.top],
                size: [0, 0],
            };
            self.entries.insert(key, e);
            return Some(e);
        }
        if w > self.size || h > self.size {
            return None;
        }
        let rgba = raster_to_rgba(&image)?;
        let entry = match self.upload_entry(queue, w, h, &rgba, image.placement.left, image.placement.top) {
            Some(e) => e,
            None => {
                // 图集满：整页重置后重试（保留纹理对象，旧区无人引用即可）
                self.reset();
                self.upload_entry(queue, w, h, &rgba, image.placement.left, image.placement.top)?
            }
        };
        self.entries.insert(key, entry);
        Some(entry)
    }

    fn upload_entry(
        &mut self,
        queue: &Queue,
        w: u32,
        h: u32,
        rgba: &[u8],
        left: i32,
        top: i32,
    ) -> Option<AtlasEntry> {
        let alloc = self.allocator.allocate(size2(w as i32, h as i32))?;
        let (x, y) = (alloc.rectangle.min.x, alloc.rectangle.min.y);
        queue.write_texture(
            TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: Origin3d {
                    x: x as u32,
                    y: y as u32,
                    z: 0,
                },
                aspect: TextureAspect::All,
            },
            rgba,
            TexelCopyBufferLayout {
                offset: 0,
                // 紧凑行距（wgpu 30 的 write_texture 无 256 字节行对齐要求）
                bytes_per_row: Some(w * 4),
                rows_per_image: Some(h),
            },
            Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        self.bytes_uploaded += (w * h * 4) as u64;
        let inv = 1.0 / self.size as f32;
        Some(AtlasEntry {
            uv: [
                x as f32 * inv,
                y as f32 * inv,
                (x + w as i32) as f32 * inv,
                (y + h as i32) as f32 * inv,
            ],
            offset: [left, -top],
            size: [w, h],
        })
    }

    /// 整页重置：清键表 + 重置装箱器 + generation 递增（纹理内容自然被后续上传覆盖）。
    fn reset(&mut self) {
        self.entries.clear();
        self.allocator = AtlasAllocator::new(size2(self.size as i32, self.size as i32));
        self.generation += 1;
        self.resets += 1;
    }
}

/// swash 位图 → RGBA8：掩码转 (255,255,255,coverage)；彩色位图原样。
/// `SwashContent::SubpixelMask` 不会出现（光栅化固定 `Format::Alpha`），防御性拒绝。
pub fn raster_to_rgba(image: &SwashImage) -> Option<Vec<u8>> {
    let w = image.placement.width as usize;
    let h = image.placement.height as usize;
    match image.content {
        SwashContent::Mask => {
            if image.data.len() < w * h {
                return None;
            }
            let mut out = Vec::with_capacity(w * h * 4);
            for &a in &image.data[..w * h] {
                out.extend_from_slice(&[255, 255, 255, a]);
            }
            Some(out)
        }
        SwashContent::Color => {
            if image.data.len() < w * h * 4 {
                return None;
            }
            Some(image.data[..w * h * 4].to_vec())
        }
        SwashContent::SubpixelMask => None,
    }
}

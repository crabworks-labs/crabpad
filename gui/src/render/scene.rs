//! 场景层（CPU 侧）：行槽位表 + 脏行集合 + 背景层。
//!
//! 设计要点（M2.1 路线 §5「分层 + 行级 dirty 重铺」）：
//! - 每行固定容量槽位（`MIN_LINE_CAPACITY` 起，按需翻倍、单调不缩）：
//!   行内字形数变化只写本行槽位区间，后续行实例**不动**；
//!   行数/容量变化才让偏移整体平移 → `layout_dirty`（整块重传一次）。
//! - 未用槽位填退化 quad（rect 全 0 → 六顶点同点 → 零片元），
//!   免去每帧重建实例数组，也让「一个 draw call 覆盖全部行」成立。
//! - 两级签名：**文本签名**（文本/原点/字号/行高/字重）命中即跳过 shaping，
//!   复用上次的 `ShapedQuad` 缓存；**着色签名**（颜色）命中即跳过重着色。
//!   于是主题/配色切换 = 只重建实例（零 shaping），只有字体/DPI/文本变更才
//!   走重排——每帧只对真正变化的行做 CPU 工作（与文档总行数无关：屏外行
//!   根本不进场景）。
//! - 滚动 = uniform offset 平移，实例零重建零上传（见 `scroll`）。

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use cosmic_text::{Attrs, Buffer, FontSystem, Metrics, Shaping, SwashCache, Weight};
use wgpu::Queue;

use super::atlas::GlyphAtlas;

/// 行槽位最小容量（字形数）。
pub const MIN_LINE_CAPACITY: u32 = 64;

/// 图集重置后整轮重排的重试上限。一轮内 generation 必须稳定，否则该轮产出的
/// uv 全部失效；超过上限仍稳定不下来 = 一页装不下当前可见字形集（极端混排/
/// 超大字号），宁可画空帧也不把失效 uv 送 GPU（采到复用区域 = 花屏）。
pub(crate) const MAX_REBUILD_PASSES: u32 = 4;

/// 实例格式（48B，与 `quad.wgsl` 的 `VsIn` 逐字段对齐）。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QuadInstance {
    /// 物理像素矩形 x,y,w,h（帧坐标，左上原点）
    pub rect: [f32; 4],
    /// 直 alpha RGBA（背景层 = 最终色；文本层 = 乘数）
    pub color: [f32; 4],
    /// Atlas UV for text; background uses a negative first value to select a native shape.
    pub uv: [f32; 4],
}

impl QuadInstance {
    pub const STRIDE: usize = 48;
    pub const EMPTY: Self = Self {
        rect: [0.0; 4],
        color: [0.0; 4],
        uv: [0.0; 4],
    };

    /// 纯色矩形（背景层）
    pub fn solid(x: f32, y: f32, w: f32, h: f32, color: [f32; 4]) -> Self {
        Self {
            rect: [x, y, w, h],
            color,
            uv: [0.0; 4],
        }
    }

    pub fn rounded(x: f32, y: f32, w: f32, h: f32, radius: f32, color: [f32; 4]) -> Self {
        Self { rect: [x, y, w, h], color, uv: [-1.0, radius.max(0.0).min(w.min(h) / 2.0), 0.0, 0.0] }
    }
}

// 实例格式与着色器契约：48 字节，改动即两处同步
const _: () = assert!(std::mem::size_of::<QuadInstance>() == QuadInstance::STRIDE);

/// 实例数组 → 字节流（显式小端序列化，零 unsafe、零额外依赖）。
pub fn instances_to_bytes(list: &[QuadInstance]) -> Vec<u8> {
    let mut out = Vec::with_capacity(list.len() * QuadInstance::STRIDE);
    push_instances(&mut out, list);
    out
}

pub fn push_instances(out: &mut Vec<u8>, list: &[QuadInstance]) {
    for q in list {
        for v in q.rect.iter().chain(q.color.iter()).chain(q.uv.iter()) {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
}

/// 一行文本的场景描述（全部物理像素 / 帧坐标）。
pub struct LineSpec<'a> {
    pub text: &'a str,
    /// 行盒左上角
    pub origin: [f32; 2],
    /// 字形默认色（span 覆盖之外的兜底）
    pub color: [f32; 4],
    /// 行内着色 span：`(起始字节, 颜色)`，按起始字节升序；每个 span 生效至
    /// 下一 span 起点或行尾（M5 语法高亮通道）。span 不参与 shaping——
    /// 着色变化只触发重着色（paint_sig），零重排。
    pub spans: &'a [(usize, [f32; 4])],
    pub font_size: f32,
    pub line_height: f32,
    pub weight: Weight,
}

impl<'a> LineSpec<'a> {
    pub fn new(text: &'a str, origin: [f32; 2], color: [f32; 4]) -> Self {
        Self {
            text,
            origin,
            color,
            spans: &[],
            font_size: 24.0,
            line_height: 34.0,
            weight: Weight::NORMAL,
        }
    }
}

/// shaping 输入签名（不含颜色：颜色不参与 shaping 产物）
fn text_sig(spec: &LineSpec<'_>) -> u64 {
    let mut h = DefaultHasher::new();
    spec.text.hash(&mut h);
    for v in spec.origin {
        v.to_bits().hash(&mut h);
    }
    spec.font_size.to_bits().hash(&mut h);
    spec.line_height.to_bits().hash(&mut h);
    spec.weight.0.hash(&mut h);
    h.finish()
}

/// 着色签名（颜色 + span 序列：变了只重建实例，不必重排）
fn paint_sig(spec: &LineSpec<'_>) -> u64 {
    let mut h = DefaultHasher::new();
    for v in spec.color {
        v.to_bits().hash(&mut h);
    }
    for (start, c) in spec.spans {
        start.hash(&mut h);
        for v in c {
            v.to_bits().hash(&mut h);
        }
    }
    h.finish()
}

/// 一次 shaping 的产物（与颜色无关）：矩形 + 图集 uv + 字形起点字节
/// （`byte0` 供 colorize 按 span 映射着色——span 变化零重排）。
/// 颜色切换时由它重建 `QuadInstance` → 零 shaping。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ShapedQuad {
    pub(crate) rect: [f32; 4],
    pub(crate) uv: [f32; 4],
    /// 字形在行文本中的起点字节（cosmic glyph.start；span 着色映射键）
    pub(crate) byte0: usize,
    /// 字形自带色（`Attrs` 颜色 span；缺省用行色 / span 色）
    pub(crate) color_override: Option<[f32; 4]>,
}

/// 一行的槽位（`instances` 长度恒等于 `capacity`，`used` 之外为退化 quad）。
pub(crate) struct LineSlot {
    /// 文本签名是否有效（false = 需要重排）
    has_text: bool,
    text_sig: u64,
    /// 着色签名是否有效（false = 需要重着色）
    has_paint: bool,
    paint_sig: u64,
    pub(crate) capacity: u32,
    pub(crate) used: u32,
    pub(crate) offset: u32,
    /// shaping 缓存（长度 = `used`）
    pub(crate) shaped: Vec<ShapedQuad>,
    pub(crate) instances: Vec<QuadInstance>,
}

impl LineSlot {
    fn empty() -> Self {
        Self {
            has_text: false,
            text_sig: 0,
            has_paint: false,
            paint_sig: 0,
            capacity: 0,
            used: 0,
            offset: 0,
            shaped: Vec::new(),
            instances: Vec::new(),
        }
    }

    /// 由 shaping 缓存 + 行色/span 序列重建实例数组（`used` 之外退化填充）。
    /// 逐字形查 span：起点字节落在 `[span.start, 下一 span.start)` → span 色，
    /// 否则行色；`spans` 必须按起点升序。
    fn colorize(&mut self, color: [f32; 4], spans: &[(usize, [f32; 4])]) {
        let prev_used = self.used;
        let used = self.shaped.len() as u32;
        for (i, q) in self.shaped.iter().enumerate() {
            let c = q.color_override.unwrap_or_else(|| {
                let idx = spans.partition_point(|(start, _)| *start <= q.byte0);
                match idx {
                    0 => color,
                    n => spans[n - 1].1,
                }
            });
            self.instances[i] = QuadInstance {
                rect: q.rect,
                color: c,
                uv: q.uv,
            };
        }
        if (used as usize) < prev_used as usize {
            self.instances[used as usize..prev_used as usize].fill(QuadInstance::EMPTY);
        }
        self.used = used;
    }
}

/// 每帧场景统计（`--bench` 与诊断输出用）。
#[derive(Clone, Copy, Debug, Default)]
pub struct SceneStats {
    pub lines: u32,
    pub slots: u32,
    pub used: u32,
    /// 本帧实际重排（shaping）的行数
    pub shaped_lines: u32,
    /// 本帧只重着色（零 shaping）的行数
    pub painted_lines: u32,
    /// 本帧需回传的行槽位数
    pub dirty_slots: u32,
    /// 本帧回传字节数（渲染器填）
    pub upload_bytes: u64,
    pub full_upload: bool,
    pub bg_quads: u32,
    pub atlas_hits: u64,
    pub atlas_misses: u64,
    pub atlas_resets: u64,
    /// 图集重置导致的重排轮数（>0 = 本帧重来了一遍）
    pub rebuild_passes: u32,
    /// 重排超上限仍触发图集重置 = 一页装不下当前场景 → 本帧画空（不送失效 uv）
    pub overflow: bool,
}

pub struct Scene {
    pub(crate) lines: Vec<LineSlot>,
    dirty: Vec<bool>,
    layout_dirty: bool,
    bg: Vec<QuadInstance>,
    bg_dirty: bool,
    /// 整层平移（物理像素）：滚动时只改 uniform，实例不动
    pub scroll: [f32; 2],
    pub stats: SceneStats,
    buffer: Buffer,
    scratch: Vec<ShapedQuad>,
}

impl Scene {
    pub fn new(font_system: &mut FontSystem) -> Self {
        Self {
            lines: Vec::new(),
            dirty: Vec::new(),
            layout_dirty: true,
            bg: Vec::new(),
            bg_dirty: true,
            scroll: [0.0, 0.0],
            stats: SceneStats::default(),
            buffer: Buffer::new(font_system, Metrics::new(24.0, 34.0)),
            scratch: Vec::new(),
        }
    }

    /// 重建（或复用）行槽位。仅变化的行做 shaping；图集重置则整轮重来。
    /// 重试超过 `MAX_REBUILD_PASSES` 仍触发重置 = 一页装不下当前场景：
    /// 清掉本轮全部 shaping 产物画空帧（`stats.overflow`），下帧自然重试——
    /// 绝不把失效 uv 送 GPU。
    pub fn set_lines(
        &mut self,
        queue: &Queue,
        font_system: &mut FontSystem,
        swash: &mut SwashCache,
        atlas: &mut GlyphAtlas,
        specs: &[LineSpec<'_>],
    ) {
        atlas.clear_stats();
        self.stats = SceneStats {
            lines: specs.len() as u32,
            ..Default::default()
        };
        let mut passes = 0u32;
        let overflow = loop {
            let gen_before = atlas.generation();
            self.rebuild_pass(queue, font_system, swash, atlas, specs);
            if atlas.generation() == gen_before {
                break false; // 本轮全程无重置：所有 uv 同属当前页，有效
            }
            passes += 1;
            if passes >= MAX_REBUILD_PASSES {
                break true; // 一页装不下当前场景：画空帧兜底
            }
            // 图集在重排中途被重置：先前的 uv 已失效 → 全部重排一遍
            for (i, slot) in self.lines.iter_mut().enumerate() {
                slot.has_text = false;
                slot.has_paint = false;
                if let Some(d) = self.dirty.get_mut(i) {
                    *d = true;
                }
            }
        };
        if overflow {
            // 丢弃全部 shaping 产物（含失效 uv），实例全退化 → 文本层零片元。
            // 保持 has_text=false：下一帧 set_lines 会重试（场景缩小后即可恢复）。
            for (i, slot) in self.lines.iter_mut().enumerate() {
                slot.shaped.clear();
                slot.colorize([0.0; 4], &[]);
                slot.has_text = false;
                slot.has_paint = false;
                if let Some(d) = self.dirty.get_mut(i) {
                    *d = true;
                }
            }
        }
        self.stats.rebuild_passes = passes;
        self.stats.overflow = overflow;
        self.stats.slots = self.lines.iter().map(|l| l.capacity).sum();
        self.stats.used = self.lines.iter().map(|l| l.used).sum();
        self.stats.atlas_hits = atlas.hits;
        self.stats.atlas_misses = atlas.misses;
        self.stats.atlas_resets = atlas.resets;
    }

    fn rebuild_pass(
        &mut self,
        queue: &Queue,
        font_system: &mut FontSystem,
        swash: &mut SwashCache,
        atlas: &mut GlyphAtlas,
        specs: &[LineSpec<'_>],
    ) {
        // 字段级拆分借用：buffer 与 lines 需要同时可变
        let Self {
            lines,
            dirty,
            layout_dirty,
            buffer,
            scratch,
            stats,
            ..
        } = self;

        if lines.len() != specs.len() {
            lines.truncate(specs.len());
            while lines.len() < specs.len() {
                lines.push(LineSlot::empty());
            }
            dirty.resize(specs.len(), true);
            *layout_dirty = true;
        }

        for (i, spec) in specs.iter().enumerate() {
            let tsig = text_sig(spec);
            let psig = paint_sig(spec);
            let slot = &mut lines[i];
            let text_changed = !(slot.has_text && slot.text_sig == tsig);
            if text_changed {
                shape_line(buffer, font_system, swash, atlas, queue, spec, scratch);
                // 容量单调增长（翻倍到 ≥ 需要值，下限 MIN_LINE_CAPACITY）；增长令
                // 后续行偏移平移 → layout_dirty 整块重传
                let used = scratch.len() as u32;
                let mut capacity = slot.capacity.max(MIN_LINE_CAPACITY);
                while capacity < used {
                    capacity *= 2;
                }
                if capacity != slot.capacity {
                    slot.instances.clear();
                    slot.instances.resize(capacity as usize, QuadInstance::EMPTY);
                    slot.capacity = capacity;
                    *layout_dirty = true;
                }
                slot.shaped.clear();
                slot.shaped.extend_from_slice(scratch);
                slot.text_sig = tsig;
                slot.has_text = true;
                stats.shaped_lines += 1;
            }
            // 重着色：颜色变（或刚重排过）→ 由 shaping 缓存重建实例
            if text_changed || !(slot.has_paint && slot.paint_sig == psig) {
                slot.colorize(spec.color, spec.spans);
                slot.paint_sig = psig;
                slot.has_paint = true;
                dirty[i] = true;
                stats.dirty_slots += 1;
                stats.upload_bytes += slot.capacity as u64 * QuadInstance::STRIDE as u64;
                if !text_changed {
                    stats.painted_lines += 1;
                }
            }
        }

        // 偏移重算（行数/容量变化时）
        let mut offset = 0u32;
        for slot in lines.iter_mut() {
            if slot.offset != offset {
                slot.offset = offset;
                *layout_dirty = true;
            }
            offset += slot.capacity;
        }
    }

    /// 全部行作废（下次 `set_lines` 全量重排）：字体/DPI 变更用（文本/字号变了，
    /// shaping 缓存必然失效）。颜色切换不必走这里——`set_lines` 的着色签名自会命中。
    pub fn invalidate(&mut self) {
        for (i, slot) in self.lines.iter_mut().enumerate() {
            slot.has_text = false;
            slot.has_paint = false;
            if let Some(d) = self.dirty.get_mut(i) {
                *d = true;
            }
        }
    }

    /// 只作废着色（保留 shaping 缓存）：强制重铺颜色而零重排（gate 口径用）
    pub fn invalidate_paint(&mut self) {
        for (i, slot) in self.lines.iter_mut().enumerate() {
            slot.has_paint = false;
            if let Some(d) = self.dirty.get_mut(i) {
                *d = true;
            }
        }
    }

    /// 背景层（纯色矩形集合）。内容不变则不动（光标闪烁/下划线这类逐帧变动才触发上传）。
    pub fn set_background(&mut self, quads: &[QuadInstance]) {
        if self.bg.len() == quads.len() && self.bg.iter().zip(quads).all(|(a, b)| a == b) {
            return;
        }
        self.bg.clear();
        self.bg.extend_from_slice(quads);
        self.bg_dirty = true;
    }

    pub fn bg(&self) -> &[QuadInstance] {
        &self.bg
    }

    pub fn take_bg_dirty(&mut self) -> bool {
        std::mem::take(&mut self.bg_dirty)
    }

    pub(crate) fn take_layout_dirty(&mut self) -> bool {
        std::mem::take(&mut self.layout_dirty)
    }

    pub(crate) fn clear_dirty(&mut self) {
        self.dirty.iter_mut().for_each(|d| *d = false);
    }

    pub(crate) fn is_dirty(&self, i: usize) -> bool {
        self.dirty.get(i).copied().unwrap_or(false)
    }

    /// 槽位实例总数（= GPU 实例缓冲容量）
    pub fn total_slots(&self) -> u32 {
        self.lines.iter().map(|l| l.capacity).sum()
    }
}

/// 单行 shaping → 字形 quad 形状（图集条目缺则现光栅化；**不着色**）。
/// 每个字形矩形 = 整数物理像素：`physical()` 给出笔位置整数分量，
/// 位图偏移按 `placement.left/-top` 折算——与 M1 的逐像素混合同一套坐标，
/// 因此图集采样（最近邻、整数矩形）与 M1 输出逐像素一致。
fn shape_line(
    buffer: &mut Buffer,
    font_system: &mut FontSystem,
    swash: &mut SwashCache,
    atlas: &mut GlyphAtlas,
    queue: &Queue,
    spec: &LineSpec<'_>,
    out: &mut Vec<ShapedQuad>,
) {
    out.clear();
    // 只对空文本早退：颜色（含 alpha=0 全透明）不参与 text_sig，
    // 若按颜色早退会把空 shaping 产物登记成「已排」——之后只把颜色改回
    // 不透明时命中签名不重排，文字永久消失（颜色只应影响 colorize）。
    if spec.text.is_empty() {
        return;
    }
    buffer.set_metrics(Metrics::new(spec.font_size, spec.line_height));
    // 行内不换行（宽度给足）；行切分由上层文档模型负责
    buffer.set_size(Some(1.0e6), Some(spec.line_height));
    buffer.set_text(
        spec.text,
        &Attrs::new().weight(spec.weight),
        Shaping::Advanced,
        None,
    );
    buffer.shape_until_scroll(font_system, false);
    let [ox, oy] = spec.origin;
    for run in buffer.layout_runs() {
        for glyph in run.glyphs {
            let physical = glyph.physical((ox, oy + run.line_y), 1.0);
            let Some(entry) = atlas.entry(queue, font_system, swash, physical.cache_key) else {
                continue;
            };
            if entry.size[0] == 0 || entry.size[1] == 0 {
                continue; // 空白字形（空格等）
            }
            let color_override = glyph.color_opt.map(|c| {
                [
                    c.r() as f32 / 255.0,
                    c.g() as f32 / 255.0,
                    c.b() as f32 / 255.0,
                    c.a() as f32 / 255.0,
                ]
            });
            out.push(ShapedQuad {
                rect: [
                    (physical.x + entry.offset[0]) as f32,
                    (physical.y + entry.offset[1]) as f32,
                    entry.size[0] as f32,
                    entry.size[1] as f32,
                ],
                uv: entry.uv,
                byte0: glyph.start,
                color_override,
            });
        }
    }
}

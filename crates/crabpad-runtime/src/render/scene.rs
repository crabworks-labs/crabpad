//! 场景层（CPU 侧）：行槽位表 + 脏行集合 + 背景层 + 图像层。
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

use cosmic_text::{Attrs, Buffer, Family, FontSystem, LayoutGlyph, Metrics, Shaping, SwashCache, Weight};
use wgpu::Queue;

use super::atlas::GlyphAtlas;
use super::image::{Asset, ImageAtlas};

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

    /// 解析式圆角边框环（uv[0] = -4）：着色器按 SDF 只画外沿 `stroke` 宽的环。
    /// 取代旧「整块填边框色 + 背景内缩覆盖」——那套做法在背景为 `transparent`
    /// 时会把整块染成边框色（查找弹窗「＋ 添加条件」灰条的真因，见 §15）。
    pub fn ring(x: f32, y: f32, w: f32, h: f32, radius: f32, stroke: f32, color: [f32; 4]) -> Self {
        let half = w.min(h) / 2.0;
        Self {
            rect: [x, y, w, h],
            color,
            uv: [-4.0, radius.max(0.0).min(half), stroke.max(0.0).min(half), 0.0],
        }
    }

    /// 解析式圆角矩形投影。`rect` 覆盖「真矩形外扩 `pad`」，着色器把真矩形还原为
    /// quad 内缩 `pad` 后的 SDF，对外距离做连续衰减 ⇒ 一条阴影只有一个实例，
    /// 台阶在数学上不存在（旧的多层实心近似在 200% DPI 下清晰可见，见 §14）。
    pub fn shadow(
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        blur: f32,
        pad: f32,
        color: [f32; 4],
    ) -> Self {
        let inner = (w - pad * 2.0).min(h - pad * 2.0).max(0.0) / 2.0;
        Self {
            rect: [x, y, w, h],
            color,
            uv: [-3.0, radius.max(0.0).min(inner), blur.max(0.5), pad.max(0.0)],
        }
    }

    /// 图像层实例：`rect` = 目标盒（物理像素帧坐标），`uv` = 图像图集子矩形。
    /// `color.rgb` 恒 1（不 tint），`color.a` = 元素 opacity 链——`fs_img` 把
    /// 采样 alpha 与之相乘后预乘输出。
    pub fn image(rect: [f32; 4], alpha: f32, uv: [f32; 4]) -> Self {
        Self {
            rect,
            color: [1.0, 1.0, 1.0, alpha],
            uv,
        }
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

/// Analytic shadows have independent caster/hole and owner geometry. Keeping this
/// stream separate is essential: glyph/image slots retain their 48-byte format.
/// All rectangles are physical frame coordinates; radii are uniform circular ones.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowInstance {
    /// Raster bounds (outer caster plus blur padding, or inset padding box).
    pub rect: [f32; 4],
    pub color: [f32; 4],
    /// Outer caster or inset hole. A collapsed inset hole has a zero axis.
    pub caster: [f32; 4],
    /// Original unshifted owner border box (outer) or padding box (inset).
    pub clip: [f32; 4],
    /// [caster radius, clip radius, blur, inset (0 outer / 1 inset)].
    pub params: [f32; 4],
}

impl ShadowInstance {
    pub const STRIDE: usize = 80;
}

const _: () = assert!(std::mem::size_of::<ShadowInstance>() == ShadowInstance::STRIDE);

/// Explicit little-endian serialization, matching the five shadow vertex attributes.
pub fn push_shadow_instances(out: &mut Vec<u8>, list: &[ShadowInstance]) {
    for shadow in list {
        for v in shadow.rect.iter().chain(shadow.color.iter()).chain(shadow.caster.iter())
            .chain(shadow.clip.iter()).chain(shadow.params.iter()) {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
}

/// 已布局的一行字形。保留段落方向与换行布局，后续绘制不再从字符串重新塑形。
#[derive(Clone, Debug)]
pub struct ShapedRun {
    pub glyphs: Vec<LayoutGlyph>,
    /// 相对行盒顶部的基线（物理像素）。
    pub baseline: f32,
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
    /// A.31：字体族回退列表（CSS `font-family` 语义）。空 = `SansSerif` 缺省。
    ///
    /// 逐项尝试是 CSS 的既定语义：只取第一项会在字体缺失时静默退化成无衬线，
    /// 用户设了「Consolas」却看不到等宽效果还查不出原因。
    pub family: &'a [String],
    pub shaped: Option<&'a ShapedRun>,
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
            family: &[],
            shaped: None,
        }
    }
}

/// 一张图像的场景描述（全部物理像素 / 帧坐标）。
///
/// `asset` 由调用方从图像存储取（`None` = 尚未解码完 → 本帧跳过，与浏览器的
/// 「图未到不占位」一致）；`key` 是图集装箱键（= `<img src>` 原文），同一 key
/// 在页内只占一份，多实例复用同一条目。
pub struct ImageSpec<'a> {
    pub key: &'a str,
    pub rect: [f32; 4],
    pub alpha: f32,
    pub asset: Option<&'a Asset>,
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
    // A.31：字体族影响字形宽度/行宽，必须进 shaping 签名——否则换字体后
    // 签名不变，场景判「已排」不重排，画面永远停在旧字形。
    spec.family.hash(&mut h);
    spec.shaped.is_some().hash(&mut h);
    if let Some(run) = spec.shaped {
        run.baseline.to_bits().hash(&mut h);
        run.glyphs.len().hash(&mut h);
        for glyph in &run.glyphs {
            let physical = glyph.physical((spec.origin[0], spec.origin[1] + run.baseline), 1.0);
            physical.cache_key.hash(&mut h);
            physical.x.hash(&mut h);
            physical.y.hash(&mut h);
            glyph.start.hash(&mut h);
            glyph.end.hash(&mut h);
            glyph.color_opt.map(|color| color.0).hash(&mut h);
        }
    }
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
    /// 本帧图像层实例数（未解码 / 装不进页的图不计）
    pub images: u32,
    /// 图像页装不下当前可见图集 → 本帧不画图像层（同 `overflow` 纪律）
    pub img_overflow: bool,
}

pub struct Scene {
    pub(crate) lines: Vec<LineSlot>,
    dirty: Vec<bool>,
    layout_dirty: bool,
    bg: Vec<QuadInstance>,
    bg_dirty: bool,
    shadows: Vec<ShadowInstance>,
    shadow_dirty: bool,
    img: Vec<QuadInstance>,
    img_dirty: bool,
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
            shadows: Vec::new(),
            shadow_dirty: true,
            img: Vec::new(),
            img_dirty: true,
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

    pub fn set_shadows(&mut self, shadows: &[ShadowInstance]) {
        if self.shadows == shadows {
            return;
        }
        self.shadows.clear();
        self.shadows.extend_from_slice(shadows);
        self.shadow_dirty = true;
    }

    pub fn shadows(&self) -> &[ShadowInstance] {
        &self.shadows
    }

    pub(crate) fn take_shadow_dirty(&mut self) -> bool {
        std::mem::take(&mut self.shadow_dirty)
    }

    /// 图像层：每张就绪图解箱进图像图集取采样矩形 → 实例。
    ///
    /// 纪律与 `set_lines` 同源，但判据多一条：**本轮装箱的键必须全部仍在页内**。
    /// 可见图集超出页容量时装箱会 LRU 回收先前条目（回收不 bump `generation`），
    /// 那些实例的 uv 就指向了可能被复用的区域——宁可本帧不画图像层，也绝不把
    /// 这种 uv 送 GPU（`stats.img_overflow`，下帧重试）。
    /// 必须在 `set_lines` **之后**调用：`set_lines` 会整份重置 `stats`。
    pub fn set_images(&mut self, queue: &Queue, atlas: &mut ImageAtlas, specs: &[ImageSpec<'_>]) {
        atlas.clear_stats();
        let mut passes = 0u32;
        let (quads, overflow) = loop {
            let gen_before = atlas.generation();
            // Draw order refers to spec indices, including images still loading.
            // Empty slots must not move a later image into another node's state.
            let mut out = vec![QuadInstance::EMPTY; specs.len()];
            let mut packed: Vec<&str> = Vec::with_capacity(specs.len());
            for (index, s) in specs.iter().enumerate() {
                let Some(asset) = s.asset else { continue };
                let (w, h) = asset.dims();
                // 永远放不进页的图直接跳过：为它重置整页只会让全层反复重铺。
                if !atlas.fits(w, h) {
                    continue;
                }
                let Some(uv) = atlas.entry(queue, s.key, asset) else { continue };
                packed.push(s.key);
                out[index] = QuadInstance::image(s.rect, s.alpha, uv);
            }
            let stable =
                atlas.generation() == gen_before && atlas.retains(packed.iter().copied());
            if stable {
                break (out, false);
            }
            passes += 1;
            if passes >= MAX_REBUILD_PASSES {
                break (Vec::new(), true);
            }
        };
        self.stats.images = quads.iter().filter(|quad| quad.rect[2] > 0.0 && quad.rect[3] > 0.0).count() as u32;
        self.stats.img_overflow = overflow;
        if self.img.len() == quads.len() && self.img.iter().zip(&quads).all(|(a, b)| a == b) {
            return;
        }
        self.img = quads;
        self.img_dirty = true;
    }

    pub fn img(&self) -> &[QuadInstance] {
        &self.img
    }

    pub(crate) fn take_img_dirty(&mut self) -> bool {
        std::mem::take(&mut self.img_dirty)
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

/// A.31：把 CSS 族列表映射成 `cosmic_text::Attrs`。
///
/// 语义说明（**必须如此**）：`cosmic_text` 的 `Attrs` 只能表达**一个** `Family`，
/// 没有 CSS 那种「逐项回退」的列表。故这里取**首个可用项**：
/// 泛型族（`serif`/`sans-serif`/`monospace`/…）映射到对应变体，具体字体名走
/// `Family::Name`。字体名不存在时 `cosmic_text` 自身会退到系统缺省，与 CSS
/// 回退到下一项的效果近似——但**不是**严格等价，故族列表本身仍要保留在
/// `Style.font_family` 里（未来换渲染层时可无损升级）。
fn attrs_for(weight: Weight, family: &[String]) -> Attrs<'_> {
    let mut a = Attrs::new().weight(weight);
    if let Some(first) = family.first() {
        a = a.family(family_of(first));
    }
    a
}

/// CSS 族名 → `cosmic_text::Family`
fn family_of(name: &str) -> Family<'_> {
    match name.trim().to_ascii_lowercase().as_str() {
        "serif" => Family::Serif,
        "sans-serif" => Family::SansSerif,
        "cursive" => Family::Cursive,
        "fantasy" => Family::Fantasy,
        "monospace" => Family::Monospace,
        // 非泛型：按字面名查（cosmic_text 内部做系统字体族匹配）
        _ => Family::Name(name),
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
    if let Some(run) = spec.shaped {
        raster_glyphs(&run.glyphs, spec.origin, run.baseline, font_system, swash, atlas, queue, out);
        return;
    }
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
        &attrs_for(spec.weight, spec.family),
        Shaping::Advanced,
        None,
    );
    buffer.shape_until_scroll(font_system, false);
    for run in buffer.layout_runs() {
        raster_glyphs(run.glyphs, spec.origin, run.line_y, font_system, swash, atlas, queue, out);
    }
}

fn raster_glyphs(
    glyphs: &[LayoutGlyph], origin: [f32; 2], baseline: f32, font_system: &mut FontSystem,
    swash: &mut SwashCache, atlas: &mut GlyphAtlas, queue: &Queue, out: &mut Vec<ShapedQuad>,
) {
    let [ox, oy] = origin;
    for glyph in glyphs {
        let physical = glyph.physical((ox, oy + baseline), 1.0);
        let Some(entry) = atlas.entry(queue, font_system, swash, physical.cache_key) else {
            continue;
        };
        if entry.size[0] == 0 || entry.size[1] == 0 {
            continue;
        }
        let color_override = glyph.color_opt.map(|c| [
            c.r() as f32 / 255.0, c.g() as f32 / 255.0,
            c.b() as f32 / 255.0, c.a() as f32 / 255.0,
        ]);
        out.push(ShapedQuad {
            rect: [(physical.x + entry.offset[0]) as f32, (physical.y + entry.offset[1]) as f32,
                entry.size[0] as f32, entry.size[1] as f32],
            uv: entry.uv,
            byte0: glyph.start,
            color_override,
        });
    }
}

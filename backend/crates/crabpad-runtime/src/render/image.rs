//! 第十一批 `<img>` 纹理通道：src 解析 → 解码 → 位图存储 → 图像图集 → 后台装载。
//!
//! 分工与纪律：
//! - **解码不在 UI 线程**（项目硬约定「UI 线程只渲染」）。UI 侧只做两件事：绘制/布局
//!   时 `note_src(src)` 登记需求、每帧 `take_requests()` 交给 [`ImageLoader`] 的后台线程；
//!   后台线程解码完写入全局存储并 `request_redraw()` 唤醒（与 blink 线程同一手法）。
//! - **存储是进程级单例**（同 `cssrules::StyleSheet::embedded()` 的先例）：布局
//!   （内禀尺寸回退）与绘制（纹理 uv）都要读同一份，而这两处都是纯函数签名，
//!   把 `&ImageStore` 一路穿进去要改 layout/paint/appshell + 几十处测试调用点，
//!   收益为零。锁只在 UI 线程与解码线程各持一瞬，不争用。
//! - **三道闸长在宿主侧**：读盘字节数、解码宽高与像素总量、入图集单边长。用户拖进来
//!   的图不可信（解压炸弹是这类通道的经典攻击面），且每个码库的限额语义不同，
//!   所以「解码前自查 + 解码时传库限额」两道都要有。
//! - 图集 = 一张 RGBA8 页 + etagere 装箱（照抄字形图集骨架），差别是条目按 src 字符串
//!   键控、可回收（LRU `deallocate`），且采样用 **linear**——所以 uv 要向纹素中心内缩
//!   半格，否则缩放时相邻图的内容会渗进来（bleed）。

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use etagere::{size2, AtlasAllocator};
use wgpu::{
    Extent3d, Origin3d, Queue, TexelCopyBufferLayout, TexelCopyTextureInfo, Texture,
    TextureAspect, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages, TextureView,
};

/// 读盘上限（对齐编辑器文本通道的 `appio::MAX_OPEN_BYTES`）。
pub const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;
/// 单边解码上限（先自查后传库，防解压炸弹）。
pub const MAX_EDGE: u32 = 4096;
/// 像素总量上限（12M 像素 × 4B = 48MB 峰值解码缓冲）。
pub const MAX_PIXELS: u64 = 12_000_000;
/// 解码位图存储预算：超出按最久未用淘汰。
pub const MAX_STORE_BYTES: usize = 64 * 1024 * 1024;
/// Eager animation storage is bounded separately from decoder scratch memory.
pub const MAX_IMAGE_FRAMES: usize = 256;
pub const MAX_ANIMATION_BYTES: usize = 32 * 1024 * 1024;
pub const MIN_IMAGE_FRAME_MS: u32 = 20;
/// 单图入图集边长上限：超出先降采样。1024² 的一张图占图集页（2048²）的四分之一，
/// 再多就会把其他图挤光——大图本来也是缩着显示，降采样视觉无损。
pub const MAX_ATLAS_SIDE: u32 = 1024;
/// 图集页边长。
pub const IMG_ATLAS_SIZE: u32 = 2048;
/// `data:` URL 载荷字符上限（64MB base64 ≈ 48MB 图，远超任何合理内联图；
/// 解码闸只能保护解码阶段，保护不了「先把 64MB 字符串解成字节」这一步）。
pub const MAX_DATA_URL_CHARS: usize = 64 * 1024 * 1024;
/// 外部 SVG 文本上限（矢量图纸本就只有 KB 量级；`<path>` 数据塞满 1MB 已是恶意）。
pub const MAX_SVG_BYTES: usize = 1024 * 1024;

/// 可解码的图像格式（按魔数判定，不看扩展名——扩展名会骗人，魔数不会）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg,
    Gif,
    WebP,
    /// 外部 SVG（插件 `file:` 图标）。光栅码库解不了它，走矢量绘制通道。
    Svg,
}

/// 解码产物。`Raster` 已归一为 RGBA8 且边长 ≤ `MAX_ATLAS_SIDE`；`Svg` 保留源标记
/// 与视图盒供诊断，绘制消费后台解析的有限几何，不在 UI 线程解析路径或读取资源。
#[derive(Clone, Debug)]
pub enum Asset {
    Raster { w: u32, h: u32, rgba: Arc<[u8]> },
    ScaledRaster { w: u32, h: u32, natural: [u32; 2], rgba: Arc<[u8]> },
    Animated { w: u32, h: u32, natural: [u32; 2], frames: Vec<ImageFrame>, plays: Option<u32> },
    Svg { markup: Arc<str>, view: [f32; 4], document: Arc<crate::vline::svg::ImageDocument> },
}

#[derive(Clone, Debug)]
pub struct ImageFrame {
    pub rgba: Arc<[u8]>,
    pub duration_ms: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct AnimationVisibility {
    occluded: bool,
    nonzero: bool,
}

impl Default for AnimationVisibility {
    fn default() -> Self { Self { occluded: false, nonzero: true } }
}

impl AnimationVisibility {
    pub fn visible(&self) -> bool { !self.occluded && self.nonzero }
    pub fn set_occluded(&mut self, hidden: bool) -> bool {
        self.occluded = hidden;
        self.visible()
    }
    pub fn set_size(&mut self, size: (u32, u32)) -> bool {
        self.nonzero = size.0 > 0 && size.1 > 0;
        self.visible()
    }
}

/// One frame selected atomically with its atlas identity; missing images keep their slot.
#[derive(Clone, Debug)]
pub struct ImagePresentation {
    pub key: String,
    pub asset: Option<Arc<Asset>>,
}

impl Asset {
    pub fn dims(&self) -> (u32, u32) {
        match self {
            Asset::Raster { w, h, .. } | Asset::ScaledRaster { w, h, .. } | Asset::Animated { w, h, .. } => (*w, *h),
            Asset::Svg { document, .. } => document.dims(),
        }
    }
    pub fn natural_size(&self) -> (u32, u32) {
        match self { Asset::ScaledRaster { natural, .. } | Asset::Animated { natural, .. } => (natural[0], natural[1]), _ => self.dims() }
    }

    fn raster(&self) -> Option<(u32, u32, &Arc<[u8]>)> {
        match self {
            Asset::Raster { w, h, rgba } | Asset::ScaledRaster { w, h, rgba, .. } => Some((*w, *h, rgba)),
            Asset::Animated { w, h, frames, .. } => frames.first().map(|frame| (*w, *h, &frame.rgba)),
            Asset::Svg { .. } => None,
        }
    }

    /// 存储预算包括 SVG 源标记和预解析几何。
    pub fn bytes(&self) -> usize {
        match self {
            Asset::Raster { rgba, .. } | Asset::ScaledRaster { rgba, .. } => rgba.len(),
            Asset::Animated { frames, .. } => frames.iter().map(|frame| frame.rgba.len() + std::mem::size_of::<ImageFrame>()).sum(),
            Asset::Svg { markup, document, .. } => markup.len() + document.bytes(),
        }
    }
}

/// 解码闸（纯函数注入，便于测试用小值触发拒绝分支）。
#[derive(Clone, Copy, Debug)]
pub struct Caps {
    pub max_edge: u32,
    pub max_pixels: u64,
}

pub const CAPS: Caps = Caps { max_edge: MAX_EDGE, max_pixels: MAX_PIXELS };

// ---------------------------------------------------------------------------
// 魔数嗅探
// ---------------------------------------------------------------------------

/// 按魔数判格式。`None` = 不是已知图像（扩展名不参与判断）。
pub fn sniff(bytes: &[u8]) -> Option<Format> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(Format::Png);
    }
    if bytes.starts_with(b"\xff\xd8\xff") {
        return Some(Format::Jpeg);
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some(Format::Gif);
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some(Format::WebP);
    }
    // SVG 没有魔数：文本资源，根元素必须是 `<svg`（允许前置 BOM/空白/XML 声明/注释）。
    if is_svg_text(bytes) {
        return Some(Format::Svg);
    }
    None
}

fn is_svg_text(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(4096)];
    let Ok(text) = std::str::from_utf8(head) else { return false };
    let text = text.trim_start_matches('\u{feff}');
    let Some(at) = text.find("<svg") else { return false };
    // `<svg` 之前只允许 XML 声明、注释与空白；出现别的标签就不是 SVG 文档
    let before = text[..at].trim();
    before.is_empty()
        || before.ends_with("?>")
        || before.ends_with("-->")
}

// ---------------------------------------------------------------------------
// base64 / 百分号解码 / src 解析
// ---------------------------------------------------------------------------

/// 手写 base64（标准表 + URL-safe 字母表，容忍换行/空白与缺失填充）。
///
/// 为什么不用现成 crate：全项目只有 `data:` URL 这一处需要解码，几百字节的数据，
/// 为它加依赖不划算（且违反「新增依赖先确认」）。
pub fn b64_decode(s: &str) -> Option<Vec<u8>> {
    fn val(c: u8) -> Option<u64> {
        match c {
            b'A'..=b'Z' => Some(u64::from(c - b'A')),
            b'a'..=b'z' => Some(u64::from(c - b'a') + 26),
            b'0'..=b'9' => Some(u64::from(c - b'0') + 52),
            b'+' | b'-' => Some(62),
            b'/' | b'_' => Some(63),
            _ => None,
        }
    }
    let mut out = Vec::with_capacity(s.len() / 4 * 3 + 3);
    let mut acc: u64 = 0;
    let mut bits = 0u32;
    for &c in s.as_bytes() {
        if c == b'=' || c == b'\n' || c == b'\r' || c == b' ' || c == b'\t' {
            continue;
        }
        let v = val(c)?;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// 百分号解码（`data:` 的非 base64 分支与 `file:///`/URL 路径共用）。
/// 非法转义按字面保留——路径里的裸 `%` 是合法的 Windows 文件名字符。
pub fn pct_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = &bytes[i + 1..i + 3];
            if let (Some(h), Some(l)) = (hex_str(hex[0]), hex_str(hex[1])) {
                out.push(h << 4 | l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_str(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// 资源根：`src` 里的相对/虚拟主机路径要锚在真实磁盘位置上。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Roots {
    pub data_root: Option<PathBuf>,
    pub exe_dir: Option<PathBuf>,
}

/// 解析后的来源。`Inline` = `data:` URL 自带字节；`File` = 磁盘路径。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolved {
    Inline(Vec<u8>),
    File(PathBuf),
}

/// 把 `<img src>` 的字符串解析成可读取的来源。
///
/// 支持的形态（覆盖前端真实产出）：
/// - `data:<mime>;base64,...` 与 `data:image/svg+xml,<百分号转义>`（内联图/截图粘贴）
/// - 绝对路径：`C:\dir\a.png`、`\\host\share\a.png`、`/dir/a.png`
/// - `file:///C:/dir/a.png`
/// - 宿主虚拟主机 URL：`https://app.local/plugins/<id>/icons/x.svg` —— 老架构里
///   `app.local` 由 WebHost 映射到磁盘，本渲染器没有 WebHost，映射规则在此重建：
///   取 host 之后的路径段，依次试 `数据根\`、`exe\assets\`、`exe\`（插件确实落盘在
///   `<数据根>\plugins\`，与 `appstore::remove_plugin_dir` 同一目录约定）。
/// - 相对裸路径（`images/a.png`）同样按上述三候选解析。
///
/// **scheme 走白名单**（data/file/http/https）：任意 scheme 都能变成磁盘路径的话，
/// `ftp://host/a.png` 这类就会被静默解释成 `<数据根>\a.png`，读错文件且不报错。
/// `http(s)` 只认宿主虚拟主机 `app.local`（老架构 WebHost 的磁盘映射），其余外网
/// host 一律拒绝——本渲染器不联网，把 `https://cdn…/a.png` 当本地文件读是错误行为。
/// 返回 `None` = 无法解析（空串、白名单外 scheme/主机、`..` 逃逸、URL 无路径段）。
pub fn resolve_src(raw: &str, roots: &Roots) -> Option<Resolved> {
    let src = raw.trim();
    if src.is_empty() {
        return None;
    }
    let Some(scheme) = scheme_of(src) else {
        // 无 scheme（含 `C:\` 盘符形态）→ 按路径处理。只切查询段：`#` 在 Windows
        // 文件名里合法（`a#1.png`），裸路径不该把它当片段丢掉。
        return relative_to_file(cut_query(src), roots);
    };
    let rest = &src[scheme.len() + 1..];
    match scheme.to_ascii_lowercase().as_str() {
        "data" => resolve_data_url(rest),
        "file" => {
            let path = path_from_file_url(rest)?;
            Some(Resolved::File(absolute_or_base(&path, roots)?))
        }
        "http" | "https" => {
            let after_host = rest.trim_start_matches('/');
            let host_end = after_host.find('/').unwrap_or(after_host.len());
            // 只认老架构的宿主虚拟主机；外网 host 不做本地降级
            if !after_host[..host_end].eq_ignore_ascii_case("app.local") {
                return None;
            }
            let path = after_host.get(host_end + 1..)?;
            if path.is_empty() {
                return None;
            }
            relative_to_file(cut_fragment(cut_query(path)), roots)
        }
        // 白名单外的合法 scheme：拒绝而不是降级成路径
        _ => None,
    }
}

/// 切掉 `?` 之后的查询段（`?` 对 Windows 文件名非法，出现即一定是 URL 参数）。
fn cut_query(s: &str) -> &str {
    match s.find('?') {
        Some(i) => &s[..i],
        None => s,
    }
}

/// 切掉 `#` 之后的片段段（URL 形态专用）。
fn cut_fragment(s: &str) -> &str {
    match s.find('#') {
        Some(i) => &s[..i],
        None => s,
    }
}

/// 语法层的 scheme 识别（不做白名单判断，返回原文大小写）。
///
/// 两条规则：`data:` 的载荷紧跟 MIME（形如 `data:image/png;base64,…`，没有 `//`），
/// 其余 scheme 要求 `xyz://` 网络形态；首段长度 >1 是为了避开 `C:\dir` 盘符。
/// 返回 `None` = 没有 scheme（相对路径、绝对路径、UNC）。
fn scheme_of(src: &str) -> Option<&str> {
    let at = src.find(':')?;
    let head = &src[..at];
    if head.len() < 2 || !head.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    if !head.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) {
        return None;
    }
    if head.eq_ignore_ascii_case("data") || src[at + 1..].starts_with("//") {
        Some(head)
    } else {
        None
    }
}

/// `file:` 之后的部分 → 路径文本（剥 `//host/`，只接受空 host 与 localhost）。
fn path_from_file_url(rest: &str) -> Option<String> {
    let body = if let Some(tail) = rest.strip_prefix("//") {
        let (host, path) = match tail.find('/') {
            Some(i) => (&tail[..i], &tail[i + 1..]),
            None => return None,
        };
        if !(host.is_empty() || host.eq_ignore_ascii_case("localhost")) {
            return None;
        }
        path
    } else {
        rest.strip_prefix('/')?
    };
    if body.is_empty() {
        return None;
    }
    Some(pct_decode(cut_fragment(cut_query(body))))
}

fn relative_to_file(rel: &str, roots: &Roots) -> Option<Resolved> {
    let path = absolute_or_base(&pct_decode(rel), roots)?;
    Some(Resolved::File(path))
}

/// 路径文本 → 绝对路径。相对路径按候选基目录取第一个真实存在的文件；
/// 全都不存在时回落「数据根 + 相对路径」，让后台线程给出一次可读的 not-found。
fn absolute_or_base(text: &str, roots: &Roots) -> Option<PathBuf> {
    let normalized = text.replace('/', &std::path::MAIN_SEPARATOR.to_string());
    let p = Path::new(&normalized);
    if p.is_absolute() {
        return Some(p.to_path_buf());
    }
    if p.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return None;
    }
    let bases = candidate_bases(roots);
    if bases.is_empty() {
        return None;
    }
    for base in &bases {
        let hit = base.join(p);
        if hit.is_file() {
            return Some(hit);
        }
    }
    Some(bases[0].join(p))
}

fn resolve_data_url(rest: &str) -> Option<Resolved> {
    let (meta, payload) = rest.split_once(',')?;
    if payload.len() > MAX_DATA_URL_CHARS {
        return None;
    }
    if meta.rsplit(';').next().unwrap_or("").eq_ignore_ascii_case("base64") {
        return b64_decode(payload).filter(|b| !b.is_empty()).map(Resolved::Inline);
    }
    let bytes = pct_decode(payload).into_bytes();
    if bytes.is_empty() {
        return None;
    }
    Some(Resolved::Inline(bytes))
}

/// 候选基目录：数据根 > `exe\assets` > exe 同目录（外置资源布局，见打包批次约定）。
pub fn candidate_bases(roots: &Roots) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(d) = &roots.data_root {
        out.push(d.clone());
    }
    if let Some(e) = &roots.exe_dir {
        out.push(e.join("assets"));
        out.push(e.clone());
    }
    out
}

// ---------------------------------------------------------------------------
// 解码
// ---------------------------------------------------------------------------

/// 尺寸闸：单边与像素总量双查（`checked_mul` 防 32 位溢出绕过）。
pub fn check_dims(w: u32, h: u32, caps: Caps) -> Result<(), String> {
    if w == 0 || h == 0 {
        return Err("空图像".into());
    }
    if w > caps.max_edge || h > caps.max_edge {
        return Err(format!("尺寸超上限 {}×{}（限 {}px）", w, h, caps.max_edge));
    }
    let px = u64::from(w) * u64::from(h);
    if px > caps.max_pixels {
        return Err(format!("像素总量 {} 超上限 {}", px, caps.max_pixels));
    }
    Ok(())
}

/// 字节 → 解码产物（不查盘、不降采样）。
pub fn decode(bytes: &[u8], fmt: Format, caps: Caps) -> Result<Asset, String> {
    match fmt {
        Format::Png => decode_png(bytes, caps),
        Format::Jpeg => decode_jpeg(bytes, caps),
        Format::Gif => decode_gif(bytes, caps),
        Format::WebP => decode_webp(bytes, caps),
        Format::Svg => {
            let asset = decode_svg(bytes)?;
            let (w, h) = asset.dims();
            check_dims(w, h, caps).map_err(|e| format!("SVG: {e}"))?;
            Ok(asset)
        },
    }
}

fn decode_png(bytes: &[u8], caps: Caps) -> Result<Asset, String> {
    let mut d = png::Decoder::new_with_limits(
        Cursor::new(bytes),
        png::Limits { bytes: (caps.max_pixels * 4) as usize },
    );
    // EXPAND：调色板→RGB、<8bit 灰度→8bit、tRNS→alpha；STRIP_16：16bit→8bit。
    // 于是输出只剩四种 8bit 颜色族，后面的归一化只要覆盖它们。
    d.set_transformations(png::Transformations::normalize_to_color8());
    let mut r = d.read_info().map_err(|e| format!("PNG 头: {e}"))?;
    let info = r.info();
    check_dims(info.width, info.height, caps)?;
    let (w, h) = (info.width, info.height);
    let size = r.output_buffer_size().ok_or("PNG 输出尺寸溢出")?;
    let mut buf = vec![0u8; size];
    let out = r.next_frame(&mut buf).map_err(|e| format!("PNG 数据: {e}"))?;
    let need = out.buffer_size();
    if buf.len() < need {
        return Err("PNG 输出缓冲不足".into());
    }
    Ok(Asset::Raster { w, h, rgba: Arc::from(png_to_rgba(&buf[..need], out.color_type, out.bit_depth, w, h)?) })
}

/// 8bit 输出族 → RGBA8。
fn png_to_rgba(src: &[u8], ct: png::ColorType, bd: png::BitDepth, w: u32, h: u32) -> Result<Vec<u8>, String> {
    use png::ColorType as C;
    if bd != png::BitDepth::Eight {
        return Err(format!("PNG 位深 {:?} 未归一", bd));
    }
    let n = (w * h) as usize;
    let mut out = vec![0u8; n * 4];
    match ct {
        C::Rgba => {
            if src.len() < n * 4 {
                return Err("PNG RGBA 长度不足".into());
            }
            out.copy_from_slice(&src[..n * 4]);
        }
        C::Rgb => {
            if src.len() < n * 3 {
                return Err("PNG RGB 长度不足".into());
            }
            for (i, o) in out.chunks_exact_mut(4).enumerate() {
                o[..3].copy_from_slice(&src[i * 3..i * 3 + 3]);
                o[3] = 255;
            }
        }
        C::Grayscale => {
            if src.len() < n {
                return Err("PNG 灰度长度不足".into());
            }
            for (i, o) in out.chunks_exact_mut(4).enumerate() {
                let g = src[i];
                o[0] = g;
                o[1] = g;
                o[2] = g;
                o[3] = 255;
            }
        }
        C::GrayscaleAlpha => {
            if src.len() < n * 2 {
                return Err("PNG 灰度+alpha 长度不足".into());
            }
            for (i, o) in out.chunks_exact_mut(4).enumerate() {
                let g = src[i * 2];
                o[0] = g;
                o[1] = g;
                o[2] = g;
                o[3] = src[i * 2 + 1];
            }
        }
        // EXPAND 已把 Indexed 展开成 Rgb/Rgba；剩下的只可能是未覆盖的编码族
        C::Indexed => return Err(format!("PNG 颜色族 {ct:?} 不支持")),
    }
    Ok(out)
}

fn jpeg_orientation(exif: Option<&[u8]>) -> Result<u16, String> {
    let Some(bytes) = exif else { return Ok(1) };
    let little = match bytes.get(..2) {
        Some(b"II") => true, Some(b"MM") => false,
        _ => return Err("JPEG EXIF: invalid byte order".into()),
    };
    let short = |at: usize| -> Result<u16, String> {
        let end = at.checked_add(2).ok_or("JPEG EXIF: offset overflow")?;
        let data = bytes.get(at..end).ok_or("JPEG EXIF: truncated SHORT")?;
        Ok(if little { u16::from_le_bytes([data[0], data[1]]) } else { u16::from_be_bytes([data[0], data[1]]) })
    };
    let long = |at: usize| -> Result<u32, String> {
        let end = at.checked_add(4).ok_or("JPEG EXIF: offset overflow")?;
        let data: [u8; 4] = bytes.get(at..end).ok_or("JPEG EXIF: truncated LONG")?.try_into().unwrap();
        Ok(if little { u32::from_le_bytes(data) } else { u32::from_be_bytes(data) })
    };
    if short(2)? != 42 { return Err("JPEG EXIF: invalid TIFF header".into()); }
    let ifd = usize::try_from(long(4)?).map_err(|_| "JPEG EXIF: IFD offset overflow")?;
    if ifd == 0 { return Ok(1); }
    if ifd < 8 { return Err("JPEG EXIF: IFD overlaps TIFF header".into()); }
    let count = usize::from(short(ifd)?);
    let start = ifd.checked_add(2).ok_or("JPEG EXIF: IFD offset overflow")?;
    let end = count.checked_mul(12).and_then(|len| start.checked_add(len)).and_then(|end| end.checked_add(4))
        .ok_or("JPEG EXIF: IFD length overflow")?;
    if end > bytes.len() { return Err("JPEG EXIF: truncated IFD entries".into()); }
    let mut orientation = None;
    for entry in bytes[start..end - 4].chunks_exact(12) {
        let word = |at| if little { u16::from_le_bytes([entry[at], entry[at + 1]]) } else { u16::from_be_bytes([entry[at], entry[at + 1]]) };
        if word(0) != 0x0112 { continue; }
        let count = if little { u32::from_le_bytes(entry[4..8].try_into().unwrap()) } else { u32::from_be_bytes(entry[4..8].try_into().unwrap()) };
        if orientation.is_some() || word(2) != 3 || count != 1 || !(1..=8).contains(&word(8)) {
            return Err("JPEG EXIF: orientation requires one unique SHORT in 1..=8".into());
        }
        orientation = Some(word(8));
    }
    // IFD1 describes a thumbnail; its orientation must not rotate the main image.
    Ok(orientation.unwrap_or(1))
}

fn decode_jpeg(bytes: &[u8], caps: Caps) -> Result<Asset, String> {
    // `zune_core` 经 `zune_jpeg` 的公开重导出取用（它只是 zune-jpeg 的直接依赖，
    // 不是本项目的依赖——避免为一个 options 结构体再加一条 Cargo 依赖边）
    use zune_jpeg::zune_core;
    let opts = zune_core::options::DecoderOptions::default()
        .jpeg_set_out_colorspace(zune_core::colorspace::ColorSpace::RGBA)
        .set_max_width(caps.max_edge as usize)
        .set_max_height(caps.max_edge as usize);
    let mut dec =
        zune_jpeg::JpegDecoder::new_with_options(zune_core::bytestream::ZCursor::new(bytes), opts);
    dec.decode_headers().map_err(|e| format!("JPEG 头: {e:?}"))?;
    let info = dec.info().ok_or("JPEG 头未解出")?;
    check_dims(u32::from(info.width), u32::from(info.height), caps)?;
    let orientation = jpeg_orientation(dec.exif().map(Vec::as_slice))?;
    let mut data = dec.decode().map_err(|e| format!("JPEG 数据: {e:?}"))?;
    let n = usize::from(info.width) * usize::from(info.height);
    if data.len() < n * 4 {
        return Err("JPEG 输出长度不足".into());
    }
    data.truncate(n * 4);
    let (w, h) = (u32::from(info.width), u32::from(info.height));
    if orientation == 1 { return Ok(Asset::Raster { w, h, rgba: Arc::from(data) }); }
    let (dw, dh) = if orientation >= 5 { (h, w) } else { (w, h) };
    let mut rgba = vec![0; data.len()];
    for y in 0..h {
        for x in 0..w {
            let (dx, dy) = match orientation {
                2 => (w - 1 - x, y), 3 => (w - 1 - x, h - 1 - y), 4 => (x, h - 1 - y),
                5 => (y, x), 6 => (h - 1 - y, x), 7 => (h - 1 - y, w - 1 - x), 8 => (y, w - 1 - x),
                _ => unreachable!("validated EXIF orientation"),
            };
            let source = (y as usize * w as usize + x as usize) * 4;
            let target = (dy as usize * dw as usize + dx as usize) * 4;
            rgba[target..target + 4].copy_from_slice(&data[source..source + 4]);
        }
    }
    drop(data);
    Ok(Asset::Raster { w: dw, h: dh, rgba: Arc::from(rgba) })
}

fn animation_budget(format: &str, frames: usize, bytes: usize) -> Result<(), String> {
    if frames > MAX_IMAGE_FRAMES {
        return Err(format!("{format} animation frame count {frames} exceeds {MAX_IMAGE_FRAMES}"));
    }
    if bytes > MAX_ANIMATION_BYTES {
        return Err(format!("{format} animation bytes {bytes} exceeds {MAX_ANIMATION_BYTES}"));
    }
    Ok(())
}

fn animated_asset(w: u32, h: u32, mut frames: Vec<ImageFrame>, plays: Option<u32>) -> Asset {
    if frames.len() == 1 { return Asset::Raster { w, h, rgba: frames.pop().unwrap().rgba }; }
    Asset::Animated { w, h, natural: [w, h], frames, plays }
}

fn decode_webp(bytes: &[u8], caps: Caps) -> Result<Asset, String> {
    let mut dec = image_webp::WebPDecoder::new(Cursor::new(bytes)).map_err(|e| format!("WebP 头: {e}"))?;
    let (w, h) = dec.dimensions();
    check_dims(w, h, caps)?;
    dec.set_memory_limit((caps.max_pixels * 4) as usize);
    let size = dec.output_buffer_size().ok_or("WebP 输出尺寸溢出")?;
    let animated = dec.is_animated();
    let count = if animated { dec.num_frames() as usize } else { 1 };
    if count == 0 { return Err("WebP animation has no frames".into()); }
    if animated {
        dec.set_background_color([0; 4]).map_err(|e| format!("WebP animation background: {e}"))?;
        if count > 1 { animation_budget("WebP", count, (w as usize * h as usize * 4).checked_mul(count).ok_or("WebP animation bytes overflow")?)?; }
    }
    let plays = if animated { match dec.loop_count() {
        image_webp::LoopCount::Forever => None,
        image_webp::LoopCount::Times(times) => Some(u32::from(times.get())),
    }} else { Some(1) };
    let mut frames = Vec::with_capacity(count);
    for _ in 0..count {
        let mut buf = vec![0u8; size];
        let duration = if animated { dec.read_frame(&mut buf).map_err(|e| format!("WebP frame: {e}"))? }
            else { dec.read_image(&mut buf).map_err(|e| format!("WebP 数据: {e}"))?; 0 };
        let rgba = if dec.has_alpha() { buf } else {
            let mut rgba = vec![0u8; w as usize * h as usize * 4];
            for (target, source) in rgba.chunks_exact_mut(4).zip(buf.chunks_exact(3)) {
                target[..3].copy_from_slice(source);
                target[3] = 255;
            }
            rgba
        };
        frames.push(ImageFrame { rgba: Arc::from(rgba), duration_ms: duration.max(MIN_IMAGE_FRAME_MS) });
    }
    Ok(animated_asset(w, h, frames, plays))
}

/// Frames are composited against the logical screen before leaving the worker.
/// Transparent pixels preserve the canvas; background disposal clears to transparent.
fn decode_gif(bytes: &[u8], caps: Caps) -> Result<Asset, String> {
    let mut opts = gif::DecodeOptions::new();
    opts.set_color_output(gif::ColorOutput::RGBA);
    opts.check_frame_consistency(true);
    opts.set_memory_limit(gif::MemoryLimit::Bytes(
        std::num::NonZeroU64::new(caps.max_pixels * 4).ok_or("GIF 限额非法")?,
    ));
    let mut dec = opts.read_info(Cursor::new(bytes)).map_err(|e| format!("GIF 头: {e}"))?;
    let (w, h) = (u32::from(dec.width()), u32::from(dec.height()));
    check_dims(w, h, caps)?;
    let size = w as usize * h as usize * 4;
    let mut canvas = Vec::new();
    let mut frames = Vec::new();
    while let Some(frame) = dec.next_frame_info().map_err(|e| format!("GIF frame: {e}"))? {
        let (fw, fh, left, top, delay, disposal) = (u32::from(frame.width), u32::from(frame.height),
            u32::from(frame.left), u32::from(frame.top), u32::from(frame.delay), frame.dispose);
        if fw == 0 || fh == 0 || left + fw > w || top + fh > h { return Err("GIF frame outside logical screen".into()); }
        if !frames.is_empty() { animation_budget("GIF", frames.len() + 1, size.checked_mul(frames.len() + 1).ok_or("GIF animation bytes overflow")?)?; }
        if canvas.is_empty() { canvas.resize(size, 0); }
        let mut buf = vec![0u8; dec.buffer_size()];
        dec.read_into_buffer(&mut buf).map_err(|e| format!("GIF 数据: {e}"))?;
        if buf.len() != fw as usize * fh as usize * 4 { return Err("GIF frame output length mismatch".into()); }
        let previous = (disposal == gif::DisposalMethod::Previous).then(|| canvas.clone());
        for y in 0..fh {
            for x in 0..fw {
                let source = (y as usize * fw as usize + x as usize) * 4;
                if buf[source + 3] == 0 { continue; }
                let target = ((top + y) as usize * w as usize + (left + x) as usize) * 4;
                canvas[target..target + 4].copy_from_slice(&buf[source..source + 4]);
            }
        }
        frames.push(ImageFrame { rgba: Arc::from(canvas.as_slice()), duration_ms: (delay * 10).max(MIN_IMAGE_FRAME_MS) });
        if let Some(previous) = previous { canvas = previous; }
        else if disposal == gif::DisposalMethod::Background {
            for y in top..top + fh {
                let start = (y as usize * w as usize + left as usize) * 4;
                canvas[start..start + fw as usize * 4].fill(0);
            }
        }
    }
    if frames.is_empty() { return Err("GIF 无帧".into()); }
    let plays = match dec.repeat() { gif::Repeat::Infinite => None, gif::Repeat::Finite(repeats) => Some(u32::from(repeats) + 1) };
    Ok(animated_asset(w, h, frames, plays))
}

/// 外部 SVG 在后台解析；诊断保留源标记，绘制只消费已检查的几何。
fn decode_svg(bytes: &[u8]) -> Result<Asset, String> {
    if bytes.len() > MAX_SVG_BYTES { return Err("SVG 字节超上限".into()); }
    let text = std::str::from_utf8(bytes).map_err(|_| "SVG 不是 UTF-8".to_string())?;
    let document = Arc::new(crate::vline::svg::ImageDocument::parse(text)?);
    let Some(start) = text.find("<svg") else { return Err("SVG 缺根元素".into()) };
    let root_open = &text[start..];
    let tag_end = root_open.find('>').ok_or("SVG 根元素未闭合")?;
    let root_tag = &root_open[..tag_end + 1];
    let inner_from = start + tag_end + 1;
    // 自闭合根（`<svg/>`）与尾部缺失都按空内容处理
    let inner = if root_tag.trim_end().ends_with("/>") {
        ""
    } else {
        let tail = &text[inner_from..];
        match tail.rfind("</svg") {
            Some(i) => &tail[..i],
            None => tail,
        }
    };
    if inner.len() > 64 * 1024 {
        return Err("SVG 内容过大".into());
    }
    Ok(Asset::Svg { markup: Arc::from(inner), view: document.view(), document })
}

/// 从根标签文本取视图盒：`viewBox`（SVG 属性名大小写敏感）优先，其次 `width`/`height`，
/// 都没有则回 24×24（Lucide 系图标约定，与 `vline::svg::paint_svg` 的缺省同源）。
pub fn svg_viewbox(root_tag: &str) -> [f32; 4] {
    if let Some(v) = svg_attr(root_tag, "viewBox").or_else(|| svg_attr(root_tag, "viewbox")) {
        let nums: Vec<f32> = v.split(|c: char| c == ',' || c.is_whitespace()).filter(|s| !s.is_empty()).filter_map(|s| s.parse().ok()).collect();
        if nums.len() == 4 && nums[2] > 0.0 && nums[3] > 0.0 {
            return [nums[0], nums[1], nums[2], nums[3]];
        }
    }
    let w = svg_attr(root_tag, "width").and_then(|v| v.trim_end_matches("px").parse::<f32>().ok());
    let h = svg_attr(root_tag, "height").and_then(|v| v.trim_end_matches("px").parse::<f32>().ok());
    match (w, h) {
        (Some(w), Some(h)) if w > 0.0 && h > 0.0 => [0.0, 0.0, w, h],
        _ => [0.0, 0.0, 24.0, 24.0],
    }
}

/// 简易属性取值：`name="value"`（同 `vline::svg::attribute` 的口径，够用且零依赖）。
pub fn svg_attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut i = 0;
    let b = tag.as_bytes();
    let n = name.as_bytes();
    while i + n.len() < b.len() {
        if &b[i..i + n.len()] == n
            && (i == 0 || !b[i - 1].is_ascii_alphanumeric() && b[i - 1] != b'-')
            && matches!(b.get(i + n.len()), Some(b'=') | Some(b' ') | Some(b'\t') | Some(b'\n'))
        {
            let after = &tag[i + n.len()..];
            let Some(rest) = after.strip_prefix('=') else { i += 1; continue };
            let rest = rest.trim_start();
            let quote = rest.as_bytes().first().copied()?;
            if quote != b'"' && quote != b'\'' {
                return None;
            }
            let body = &rest[1..];
            let end = body.find(quote as char)?;
            return Some(&body[..end]);
        }
        i += 1;
    }
    None
}

// ---------------------------------------------------------------------------
// 降采样（入图集前的尺寸收敛）
// ---------------------------------------------------------------------------

/// 等比收缩到方框内（绝不放大）。
pub fn fit_within(w: u32, h: u32, max_side: u32) -> (u32, u32) {
    if w == 0 || h == 0 {
        return (0, 0);
    }
    let longest = w.max(h);
    if longest <= max_side {
        return (w, h);
    }
    let scale = max_side as f64 / longest as f64;
    let nw = ((w as f64 * scale).round() as u32).max(1);
    let nh = ((h as f64 * scale).round() as u32).max(1);
    (nw, nh)
}

/// 把解码产物收敛到图集可容纳的尺寸（超 `MAX_ATLAS_SIDE` 才重采样，其余原样）。
pub fn fit_asset(asset: Asset, max_side: u32) -> Asset {
    if let Asset::Animated { w, h, natural, frames, plays } = asset {
        let (dw, dh) = fit_within(w, h, max_side);
        if (dw, dh) == (w, h) { return Asset::Animated { w, h, natural, frames, plays }; }
        let frames = frames.into_iter().map(|frame| ImageFrame {
            rgba: Arc::from(resample_area(&frame.rgba, w, h, dw, dh)), duration_ms: frame.duration_ms,
        }).collect();
        return Asset::Animated { w: dw, h: dh, natural, frames, plays };
    }
    let Some((w, h, rgba)) = asset.raster() else { return asset };
    let (dw, dh) = fit_within(w, h, max_side);
    if (dw, dh) == (w, h) { return asset; }
    let natural = asset.natural_size();
    Asset::ScaledRaster { w: dw, h: dh, natural: [natural.0, natural.1], rgba: Arc::from(resample_area(rgba, w, h, dw, dh)) }
}

/// 面积（盒式）重采样，**预乘空间**累加后回除 alpha。
///
/// 为什么预乘：解码输出是直通 RGBA，全透明像素的 RGB 常是黑的；直接逐通道平均会把
/// 黑边渗进图标描边的半透明边缘（缩小时一圈灰黑色晕）。预乘累加再回除是这类
/// alpha 边缘唯一不失真的廉价做法。
pub fn resample_area(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    if sw == 0 || sh == 0 || dw == 0 || dh == 0 {
        return Vec::new();
    }
    let mut out = vec![0u8; (dw * dh) as usize * 4];
    let sx = sw as f64 / dw as f64;
    let sy = sh as f64 / dh as f64;
    // 一个输出像素覆盖的源面积（255 域 alpha 的分母）
    let wsum = (sx * sy).max(f64::EPSILON);
    for oy in 0..dh {
        let y0 = (oy as f64 * sy).floor() as u32;
        let y1 = (((oy + 1) as f64 * sy).ceil() as u32).min(sh);
        let y_top = oy as f64 * sy;
        let y_bot = ((oy + 1) as f64 * sy).min(sh as f64);
        for ox in 0..dw {
            let x0 = (ox as f64 * sx).floor() as u32;
            let x1 = (((ox + 1) as f64 * sx).ceil() as u32).min(sw);
            let x_left = ox as f64 * sx;
            let x_right = ((ox + 1) as f64 * sx).min(sw as f64);
            let mut pr = 0f64;
            let mut pg = 0f64;
            let mut pb = 0f64;
            let mut pa = 0f64;
            for syi in y0..y1 {
                let wy = (syi as f64 + 1.0).min(y_bot) - (syi as f64).max(y_top);
                if wy <= 0.0 {
                    continue;
                }
                let row = syi as usize * sw as usize;
                for sxi in x0..x1 {
                    let wx = (sxi as f64 + 1.0).min(x_right) - (sxi as f64).max(x_left);
                    if wx <= 0.0 {
                        continue;
                    }
                    let wgt = wx * wy;
                    let i = (row + sxi as usize) * 4;
                    if i + 4 > src.len() {
                        continue;
                    }
                    let a = src[i + 3] as f64;
                    pr += src[i] as f64 * a * wgt;
                    pg += src[i + 1] as f64 * a * wgt;
                    pb += src[i + 2] as f64 * a * wgt;
                    pa += a * wgt;
                }
            }
            let o = (oy as usize * dw as usize + ox as usize) * 4;
            if pa <= 0.0 {
                out[o..o + 4].copy_from_slice(&[0, 0, 0, 0]);
                continue;
            }
            // 预乘回除：pr/pa 得到的是「非透明像素的平均色」，不受全透明黑边污染
            let inv = 1.0 / pa;
            out[o] = (pr * inv).round().clamp(0.0, 255.0) as u8;
            out[o + 1] = (pg * inv).round().clamp(0.0, 255.0) as u8;
            out[o + 2] = (pb * inv).round().clamp(0.0, 255.0) as u8;
            out[o + 3] = (pa / wsum).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

// ---------------------------------------------------------------------------
// 装载管线（无窗口依赖，可单测）
// ---------------------------------------------------------------------------

/// 一步到位：src → 字节 → 嗅探 → 解码 → 收敛到图集尺寸。
/// 任何环节失败都返回可读原因（只进 `Slot::Failed` 的诊断字段，不弹 UI）。
pub fn load_asset(raw: &str, roots: &Roots, caps: Caps) -> Result<Asset, String> {
    let resolved = resolve_src(raw, roots).ok_or_else(|| format!("无法解析 src: {raw}"))?;
    let bytes = match resolved {
        Resolved::Inline(b) => b,
        Resolved::File(p) => read_bounded(&p, MAX_FILE_BYTES)?,
    };
    let fmt = sniff(&bytes).ok_or_else(|| format!("不是可解码的图像: {raw}"))?;
    let asset = decode(&bytes, fmt, caps)?;
    Ok(fit_asset(asset, MAX_ATLAS_SIDE))
}

pub fn read_bounded(path: &Path, max: u64) -> Result<Vec<u8>, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("读盘失败 {}: {e}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("不是文件: {}", path.display()));
    }
    if meta.len() > max {
        return Err(format!("文件 {} 字节超上限 {}", meta.len(), max));
    }
    std::fs::read(path).map_err(|e| format!("读取失败 {}: {e}", path.display()))
}

// ---------------------------------------------------------------------------
// 解码位图存储（进程级）
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotState {
    Pending,
    Ready,
    Failed,
}

#[derive(Clone, Debug)]
struct Slot {
    state: SlotState,
    asset: Option<Arc<Asset>>,
    err: Option<String>,
    last_use: u64,
}

/// src → 解码产物。三态：待解码（已入队）/ 就绪 / 失败（不重复尝试）。
///
/// 失败也占位是**有意的**：前端每次重渲染都会把同一张图的 `src` 再推一遍，
/// 没有 Failed 槽就意味着每个坏图都无限重复「解析→读盘→解码」，磁盘与 CPU 白烧。
/// Progress belongs to the decoded resource, not each painted copy of the same src.
#[derive(Default)]
struct ImagePlayback {
    elapsed: Duration,
    running: Option<Instant>,
}

impl ImagePlayback {
    fn pause(&mut self, now: Instant) {
        if let Some(start) = self.running.take() {
            self.elapsed = self.elapsed.saturating_add(now.saturating_duration_since(start));
        }
    }

    fn sample(&mut self, now: Instant, frames: &[ImageFrame], plays: Option<u32>) -> (usize, Option<Duration>) {
        let start = *self.running.get_or_insert(now);
        let elapsed = self.elapsed.saturating_add(now.saturating_duration_since(start));
        let cycle = frames.iter().fold(Duration::ZERO, |sum, frame|
            sum.saturating_add(Duration::from_millis(u64::from(frame.duration_ms.max(MIN_IMAGE_FRAME_MS)))));
        if frames.len() < 2 || cycle.is_zero() { return (0, None); }
        if plays.is_some_and(|plays| elapsed >= cycle.saturating_mul(plays)) { return (frames.len() - 1, None); }
        let mut phase = Duration::from_nanos((elapsed.as_nanos() % cycle.as_nanos()) as u64);
        for (index, frame) in frames.iter().enumerate() {
            let duration = Duration::from_millis(u64::from(frame.duration_ms.max(MIN_IMAGE_FRAME_MS)));
            if phase < duration { return (index, Some(duration - phase)); }
            phase -= duration;
        }
        (frames.len() - 1, None)
    }
}

pub struct ImageStore {
    slots: HashMap<String, Slot>,
    playback: HashMap<String, ImagePlayback>,
    animation_deadline: Option<Instant>,
    queue: VecDeque<String>,
    queued: HashSet<String>,
    roots: Roots,
    generation: u64,
    used: usize,
    budget: usize,
    clock: u64,
    pub ready: u64,
    pub failed: u64,
    pub evictions: u64,
}

impl ImageStore {
    pub fn new(roots: Roots) -> Self {
        Self {
            slots: HashMap::new(),
            playback: HashMap::new(),
            animation_deadline: None,
            queue: VecDeque::new(),
            queued: HashSet::new(),
            roots,
            generation: 0,
            used: 0,
            budget: MAX_STORE_BYTES,
            clock: 0,
            ready: 0,
            failed: 0,
            evictions: 0,
        }
    }

    pub fn roots(&self) -> &Roots {
        &self.roots
    }

    pub fn set_roots(&mut self, roots: Roots) {
        if self.roots != roots {
            self.clear();
            self.roots = roots;
        }
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn used_bytes(&self) -> usize {
        self.used
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub fn state_of(&self, src: &str) -> Option<SlotState> {
        self.slots.get(src).map(|s| s.state)
    }

    /// 登记一次使用。**只有从未登记过的 src 才返回 true**（= 需要后台解码）；
    /// Pending/Failed 都静默，Ready 只刷新 LRU 时标。
    pub fn note(&mut self, src: &str) -> bool {
        self.clock += 1;
        if let Some(slot) = self.slots.get_mut(src) {
            slot.last_use = self.clock;
            return false;
        }
        self.slots.insert(
            src.to_string(),
            Slot { state: SlotState::Pending, asset: None, err: None, last_use: self.clock },
        );
        if self.queued.insert(src.to_string()) {
            self.queue.push_back(src.to_string());
        }
        true
    }

    pub fn take_requests(&mut self) -> Vec<String> {
        self.queued.clear();
        self.queue.drain(..).collect()
    }

    /// 后台线程回填结果。成功按预算淘汰最久未用条目后入表。
    pub fn insert(&mut self, src: String, res: Result<Asset, String>) {
        self.playback.remove(&src);
        if let Some(previous) = self.slots.remove(&src).and_then(|slot| slot.asset) {
            self.used -= previous.bytes();
        }
        self.clock += 1;
        match res {
            Ok(asset) => {
                let size = asset.bytes();
                // 单张就超预算：不收（收了下一张必把它踢掉，等于白解码）
                if size > self.budget {
                    self.failed += 1;
                    self.slots.insert(
                        src,
                        Slot {
                            state: SlotState::Failed,
                            asset: None,
                            err: Some(format!("单图 {} 字节超存储预算 {}", size, self.budget)),
                            last_use: self.clock,
                        },
                    );
                    return;
                }
                while self.used + size > self.budget {
                    match self.evict_lru(&src) {
                        Some(freed) => {
                            self.used -= freed;
                            self.evictions += 1;
                        }
                        None => break,
                    }
                }
                self.used += size;
                self.ready += 1;
                self.slots.insert(
                    src.clone(),
                    Slot {
                        state: SlotState::Ready,
                        asset: Some(Arc::new(asset)),
                        err: None,
                        last_use: self.clock,
                    },
                );
            }
            Err(err) => {
                self.failed += 1;
                self.slots.insert(
                    src,
                    Slot { state: SlotState::Failed, asset: None, err: Some(err), last_use: self.clock },
                );
            }
        }
    }

    /// 淘汰一个最久未用的就绪条目，返回释放字节；`None` = 无可淘汰。
    /// 失败/在途条目不参与（它们不占位，且重跑只会浪费 CPU）。
    fn evict_lru(&mut self, keep: &str) -> Option<usize> {
        let mut best: Option<(u64, String)> = None;
        for (k, s) in &self.slots {
            if s.state != SlotState::Ready || k.as_str() == keep {
                continue;
            }
            match &best {
                Some((t, _)) if *t <= s.last_use => {}
                _ => best = Some((s.last_use, k.clone())),
            }
        }
        let (_, key) = best?;
        self.playback.remove(&key);
        self.slots.remove(&key).and_then(|s| s.asset).map(|a| a.bytes())
    }

    pub fn asset(&mut self, src: &str) -> Option<Arc<Asset>> {
        let clock = {
            self.clock += 1;
            self.clock
        };
        let slot = self.slots.get_mut(src)?;
        slot.last_use = clock;
        slot.asset.clone()
    }

    /// 布局使用原始尺寸，不随图集降采样变化；SVG 使用声明的视口尺寸。
    pub fn intrinsic(&mut self, src: &str) -> Option<(u32, u32)> {
        self.asset(src).map(|a| a.natural_size())
    }

    pub fn error_of(&self, src: &str) -> Option<&str> {
        self.slots.get(src).and_then(|s| s.err.as_deref())
    }

    /// 测试/沙箱隔离用：清全部内容（跨测试共享全局时必须显式调）。
    pub fn clear(&mut self) {
        self.generation = self.generation.checked_add(1).expect("image generation exhausted");
        self.slots.clear();
        self.playback.clear();
        self.animation_deadline = None;
        self.queue.clear();
        self.queued.clear();
        self.used = 0;
    }
}

/// Immutable metadata copied to the UI while holding the image store lock once.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub(crate) struct ImageState {
    pub generation: String,
    pub status: &'static str,
    pub width: u32,
    pub height: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// A resource scope shared by snapshots of one runtime, never by unrelated runtimes.
#[derive(Clone)]
pub struct ImageContext {
    inner: Arc<ImageContextInner>,
}

struct ImageContextInner {
    id: u64,
    store: Mutex<ImageStore>,
}

impl std::fmt::Debug for ImageContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImageContext").field("id", &self.inner.id).finish_non_exhaustive()
    }
}

/// Roots and generation are captured when work leaves the UI, not when decoding finishes.
#[derive(Clone, Debug)]
pub struct ImageRequest {
    owner: u64,
    generation: u64,
    roots: Roots,
    src: String,
}

impl ImageRequest {
    pub fn src(&self) -> &str { &self.src }
}

impl Default for ImageContext {
    fn default() -> Self { Self::new(Roots::default()) }
}

impl ImageContext {
    pub fn new(roots: Roots) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        assert_ne!(id, 0, "image context identity exhausted");
        Self { inner: Arc::new(ImageContextInner { id, store: Mutex::new(ImageStore::new(roots)) }) }
    }

    pub fn roots(&self) -> Roots {
        self.inner.store.lock().expect("image store lock").roots().clone()
    }

    pub fn set_roots(&self, roots: Roots) {
        self.inner.store.lock().expect("image store lock").set_roots(roots);
    }

    pub fn invalidate(&self) {
        self.inner.store.lock().expect("image store lock").clear();
    }

    pub fn note(&self, src: &str) -> bool {
        self.inner.store.lock().expect("image store lock").note(src)
    }

    pub fn asset(&self, src: &str) -> Option<Arc<Asset>> {
        self.inner.store.lock().expect("image store lock").asset(src)
    }

    pub fn intrinsic(&self, src: &str) -> Option<(u32, u32)> {
        self.inner.store.lock().expect("image store lock").intrinsic(src)
    }

    pub(crate) fn state(&self, src: &str) -> ImageState {
        let store = self.inner.store.lock().expect("image store lock");
        let generation = format!("{}:{}", self.inner.id, store.generation());
        let slot = store.slots.get(src);
        let status = if src.is_empty() { "empty" } else { match slot.map(|slot| slot.state) {
            Some(SlotState::Ready) => "ready", Some(SlotState::Failed) => "failed", _ => "pending",
        }};
        let (width, height) = slot.and_then(|slot| slot.asset.as_ref()).map(|asset| asset.natural_size()).unwrap_or((0, 0));
        ImageState { generation, status, width, height, error: slot.and_then(|slot| slot.err.clone()) }
    }

    pub fn error(&self, src: &str) -> Option<String> {
        self.inner.store.lock().expect("image store lock").error_of(src).map(str::to_owned)
    }

    pub fn used_bytes(&self) -> usize {
        self.inner.store.lock().expect("image store lock").used_bytes()
    }

    pub fn cache_key(&self, src: &str) -> String {
        let generation = self.inner.store.lock().expect("image store lock").generation();
        format!("{}:{generation}:static:{src}", self.inner.id)
    }

    /// Call once for the final visible source set of a window. None samples frame
    /// zero for offscreen tools without advancing or changing a live timeline.
    pub fn present_at(&self, sources: &[&str], now: Option<Instant>) -> Vec<ImagePresentation> {
        let mut store = self.inner.store.lock().expect("image store lock");
        if let Some(now) = now {
            let visible = sources.iter().copied().collect::<HashSet<_>>();
            for (source, playback) in &mut store.playback {
                if !visible.contains(source.as_str()) { playback.pause(now); }
            }
            store.animation_deadline = None;
        }
        let mut presentations = Vec::with_capacity(sources.len());
        for src in sources {
            let mut key = format!("{}:{}:static:{src}", self.inner.id, store.generation());
            let asset = store.asset(src).map(|asset| {
                let Asset::Animated { w, h, natural, frames, plays } = &*asset else { return asset };
                if frames.is_empty() { return asset; }
                let (index, remaining) = now.map_or((0, None), |now| store.playback.entry((*src).to_string()).or_default().sample(now, frames, *plays));
                if let (Some(now), Some(remaining)) = (now, remaining) {
                    if let Some(deadline) = now.checked_add(remaining) {
                        store.animation_deadline = Some(store.animation_deadline.map_or(deadline, |old| old.min(deadline)));
                    }
                }
                key = format!("{}:{}:frame:{index}:{src}", self.inner.id, store.generation());
                Arc::new(Asset::ScaledRaster { w: *w, h: *h, natural: *natural, rgba: frames[index].rgba.clone() })
            });
            presentations.push(ImagePresentation { key, asset });
        }
        presentations
    }

    pub fn animation_deadline(&self) -> Option<Instant> {
        self.inner.store.lock().expect("image store lock").animation_deadline
    }

    pub fn take_requests(&self) -> Vec<ImageRequest> {
        let mut store = self.inner.store.lock().expect("image store lock");
        let generation = store.generation();
        let roots = store.roots().clone();
        store.take_requests().into_iter().map(|src| ImageRequest {
            owner: self.inner.id, generation, roots: roots.clone(), src,
        }).collect()
    }

    pub fn complete(&self, request: &ImageRequest, result: Result<Asset, String>) -> bool {
        if request.owner != self.inner.id { return false; }
        let mut store = self.inner.store.lock().expect("image store lock");
        if request.generation != store.generation() || store.state_of(&request.src) != Some(SlotState::Pending) {
            return false;
        }
        store.insert(request.src.clone(), result);
        true
    }

    pub fn load(&self, request: &ImageRequest) -> bool {
        {
            let store = self.inner.store.lock().expect("image store lock");
            if request.owner != self.inner.id || request.generation != store.generation() {
                return false;
            }
        }
        self.complete(request, load_asset(&request.src, &request.roots, CAPS))
    }

    /// Deterministic offscreen tools only; live windows submit to ImageLoader.
    pub fn load_pending_sync(&self) -> usize {
        self.take_requests().iter().filter(|request| self.load(request)).count()
    }
}

/// Product compatibility scope. Standalone runtimes own their ImageContext instead.
static STORE: OnceLock<ImageContext> = OnceLock::new();

pub fn legacy_context() -> &'static ImageContext {
    STORE.get_or_init(ImageContext::default)
}

pub fn store() -> &'static Mutex<ImageStore> {
    &legacy_context().inner.store
}

/// Hosts inject roots explicitly; the shared runtime never infers product paths.
pub fn current_roots() -> Roots { legacy_context().roots() }

pub fn note_src(src: &str) -> bool { legacy_context().note(src) }

pub fn take_requests() -> Vec<String> {
    store().lock().expect("image store lock").take_requests()
}

pub fn asset_of(src: &str) -> Option<Arc<Asset>> { legacy_context().asset(src) }

pub fn intrinsic_of(src: &str) -> Option<(u32, u32)> { legacy_context().intrinsic(src) }

pub fn put_asset(src: &str, res: Result<Asset, String>) {
    store().lock().expect("image store lock").insert(src.to_string(), res);
}

pub fn set_roots(roots: Roots) { legacy_context().set_roots(roots); }

/// Offscreen product compatibility path. Decoding in a live UI thread is forbidden.
pub fn load_sync_all(srcs: &[String]) {
    let context = legacy_context();
    let requests = {
        let mut store = store().lock().expect("image store lock");
        let generation = store.generation();
        let roots = store.roots().clone();
        srcs.iter().map(|src| {
            store.note(src);
            ImageRequest { owner: context.inner.id, generation, roots: roots.clone(), src: src.clone() }
        }).collect::<Vec<_>>()
    };
    for request in requests { context.load(&request); }
}

pub fn clear_store() { legacy_context().invalidate(); }

/// 全局登记队列（`note_src` → `take_requests`）是**进程级**状态：断言或排空它的
/// 测试必须彼此串行，否则一个测试登记的 src 会被另一个测试的 `take_requests`
/// 当成自己的请求（先例：`appshell` 的 `BG_TEST_LOCK`）。
#[doc(hidden)]
pub static IMG_GLOBAL_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

// ---------------------------------------------------------------------------
// 图像图集（GPU 侧）
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct ImgEntry {
    uv: [f32; 4],
    id: etagere::AllocId,
    bytes: u32,
    last_use: u64,
}

/// 单张 RGBA8 页 + 装箱；条目按 src 键控，LRU 可回收（`deallocate` 归还货架）。
///
/// 与字形图集的两处关键差别：
/// 1. **采样是 linear**（图会被缩放，字形不会）→ uv 取纹素中心（+0.5/-0.5），
///    相邻条目边界不被采到，无需留 padding；
/// 2. 条目有回收，字形页只有整页重置——一张 1024² 的截图若永久占位，
///    翻页浏览图片时页会迅速耗尽。
pub struct ImageAtlas {
    texture: Texture,
    view: TextureView,
    allocator: AtlasAllocator,
    entries: HashMap<String, ImgEntry>,
    size: u32,
    used: usize,
    clock: u64,
    generation: u64,
    pub hits: u64,
    pub uploads: u64,
    pub evictions: u64,
    pub resets: u64,
}

impl ImageAtlas {
    pub fn new(device: &wgpu::Device) -> Self {
        Self::with_size(device, IMG_ATLAS_SIZE)
    }

    /// 测试用小页：确定性触发回收/整页重置路径。
    pub fn with_size(device: &wgpu::Device, size: u32) -> Self {
        let texture = device.create_texture(&TextureDescriptor {
            label: Some("image-atlas"),
            size: Extent3d { width: size, height: size, depth_or_array_layers: 1 },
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
            used: 0,
            clock: 0,
            generation: 0,
            hits: 0,
            uploads: 0,
            evictions: 0,
            resets: 0,
        }
    }

    pub fn view(&self) -> &TextureView {
        &self.view
    }

    /// 页变更代号：任何整页重置都会递增，场景层据此强制重铺（旧 uv 失效）。
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn clear_stats(&mut self) {
        self.hits = 0;
        self.uploads = 0;
        self.evictions = 0;
        self.resets = 0;
    }

    /// 页内已占字节（内存底账采样点）。
    pub fn used_bytes(&self) -> usize {
        self.used
    }

    /// 单张图是否**有可能**放进本页（边长不超页）。调用方据此先行跳过绝对装不进
    /// 的图——否则每张都会走「装箱失败 → 清空全页 → 还是失败」，让整层反复重铺。
    pub fn fits(&self, w: u32, h: u32) -> bool {
        w != 0 && h != 0 && w <= self.size && h <= self.size
    }

    /// 本轮装箱的键是否全部仍在页内。`false` = 期间有条目被 LRU 回收过，其矩形
    /// 区域可能已分配给别的图 → 这些实例的 uv 不能再上屏（场景层据此重铺或放弃）。
    /// 回收不 bump `generation`（只有整页重置才 bump），所以这一判据是必需的补充。
    pub fn retains<'a>(&self, mut keys: impl Iterator<Item = &'a str>) -> bool {
        keys.all(|k| self.entries.contains_key(k))
    }

    /// 取（或装箱上传）一张图的归一化采样矩形。`None` = 放不进页（跳过绘制）。
    pub fn entry(&mut self, queue: &Queue, key: &str, asset: &Asset) -> Option<[f32; 4]> {
        let (w, h, rgba) = asset.raster()?;
        let (w, h) = (&w, &h);
        self.clock += 1;
        let clock = self.clock;
        if let Some(e) = self.entries.get_mut(key) {
            e.last_use = clock;
            self.hits += 1;
            return Some(e.uv);
        }
        if *w == 0 || *h == 0 || *w > self.size || *h > self.size {
            return None;
        }
        let bytes = w * h * 4;
        // 装箱失败 → 先按 LRU 回收，再试；仍失败 → 整页重置（本渲染器一次画不了
        // 几张图，重置的代价只是重新上传，比丢画面便宜）。
        let mut alloc = self.allocator.allocate(size2(*w as i32, *h as i32));
        let mut attempts = 0;
        while alloc.is_none() && attempts < 32 {
            attempts += 1;
            if !self.evict_one(key) {
                break;
            }
            alloc = self.allocator.allocate(size2(*w as i32, *h as i32));
        }
        let alloc = match alloc {
            Some(a) => a,
            None => {
                self.reset();
                self.allocator.allocate(size2(*w as i32, *h as i32))?
            }
        };
        let (x, y) = (alloc.rectangle.min.x, alloc.rectangle.min.y);
        queue.write_texture(
            TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: Origin3d { x: x as u32, y: y as u32, z: 0 },
                aspect: TextureAspect::All,
            },
            rgba,
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: Some(*h),
            },
            Extent3d { width: *w, height: *h, depth_or_array_layers: 1 },
        );
        self.used += bytes as usize;
        self.uploads += 1;
        let inv = 1.0 / self.size as f32;
        // 纹素中心内缩半格：linear 过滤在边界会向相邻纹素插值，缩进后插不到别人的图。
        let uv = [
            (x as f32 + 0.5) * inv,
            (y as f32 + 0.5) * inv,
            (x as f32 + *w as f32 - 0.5) * inv,
            (y as f32 + *h as f32 - 0.5) * inv,
        ];
        self.entries.insert(
            key.to_string(),
            ImgEntry { uv, id: alloc.id, bytes, last_use: clock },
        );
        Some(uv)
    }

    /// 淘汰一个最久未用的条目（不碰 `keep`），归还货架空间。
    fn evict_one(&mut self, keep: &str) -> bool {
        let mut best: Option<(u64, String)> = None;
        for (k, e) in &self.entries {
            if k.as_str() == keep {
                continue;
            }
            match &best {
                Some((t, _)) if *t <= e.last_use => {}
                _ => best = Some((e.last_use, k.clone())),
            }
        }
        let Some((_, key)) = best else { return false };
        match self.entries.remove(&key) {
            Some(e) => {
                self.allocator.deallocate(e.id);
                self.used -= e.bytes as usize;
                self.evictions += 1;
                true
            }
            None => false,
        }
    }

    fn reset(&mut self) {
        self.entries.clear();
        self.allocator = AtlasAllocator::new(size2(self.size as i32, self.size as i32));
        self.used = 0;
        self.generation += 1;
        self.resets += 1;
    }
}

// ---------------------------------------------------------------------------
// 后台装载线程
// ---------------------------------------------------------------------------

/// 单线程图像装载器：UI 线程只投递 src，解码与读盘都在工作线程。
///
/// 单线程而非每图一线：编辑器里一次渲染整页文件树会同时出现几十张图标，
/// 每图起线程 = 几十次磁盘寻道 + 几十次全局锁争用；一条队列串行反而更快，
/// 且完成顺序稳定（先投先得，不会后到的图标先显示）。
pub struct ImageLoader {
    tx: std::sync::mpsc::Sender<ImageRequest>,
    context: ImageContext,
    alive: Arc<AtomicBool>,
}

impl ImageLoader {
    pub fn spawn(window: Arc<winit::window::Window>) -> ImageLoader {
        Self::spawn_with(window, Arc::new(AtomicBool::new(false)))
    }

    pub fn spawn_with(window: Arc<winit::window::Window>, due: Arc<AtomicBool>) -> ImageLoader {
        Self::spawn_scoped(legacy_context().clone(), move || {
            due.store(true, Ordering::Release);
            window.request_redraw();
        })
    }

    pub fn spawn_scoped(context: ImageContext, wake: impl Fn() + Send + 'static) -> ImageLoader {
        let (tx, rx) = std::sync::mpsc::channel::<ImageRequest>();
        let alive = Arc::new(AtomicBool::new(true));
        let active = alive.clone();
        let worker = context.clone();
        std::thread::Builder::new()
            .name("crabpad-img".to_string())
            .spawn(move || {
                while let Ok(request) = rx.recv() {
                    if !active.load(Ordering::Acquire) { return; }
                    {
                        let store = worker.inner.store.lock().expect("image store lock");
                        if request.owner != worker.inner.id || request.generation != store.generation() {
                            continue;
                        }
                    }
                    let result = load_asset(&request.src, &request.roots, CAPS);
                    if !active.load(Ordering::Acquire) { return; }
                    if worker.complete(&request, result) { wake(); }
                }
            })
            .expect("图像装载线程启动失败");
        ImageLoader { tx, context, alive }
    }

    pub fn submit_requests(&self, requests: &[ImageRequest]) {
        for request in requests {
            if request.owner == self.context.inner.id {
                self.tx.send(request.clone()).expect("image worker stopped");
            }
        }
    }

    /// Product compatibility: capture roots/generation before queuing the strings.
    pub fn submit(&self, srcs: &[String]) {
        let requests = {
            let store = self.context.inner.store.lock().expect("image store lock");
            srcs.iter().map(|src| ImageRequest {
                owner: self.context.inner.id, generation: store.generation(),
                roots: store.roots().clone(), src: src.clone(),
            }).collect::<Vec<_>>()
        };
        self.submit_requests(&requests);
    }
}

impl Drop for ImageLoader {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2×2 RGBA 测试图（左上红不透明 / 右上绿半透明 / 左下蓝透明 / 右下白）
    fn swatch() -> Vec<u8> {
        let mut v = Vec::with_capacity(16);
        v.extend_from_slice(&[220, 40, 40, 255]);
        v.extend_from_slice(&[40, 180, 60, 128]);
        v.extend_from_slice(&[30, 60, 200, 0]);
        v.extend_from_slice(&[250, 250, 250, 255]);
        v
    }

    fn png_bytes() -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        {
            let mut enc = png::Encoder::new(&mut out, 2, 2);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&swatch()).unwrap();
        }
        out.into_inner()
    }

    fn gif_bytes() -> Vec<u8> {
        // 2 色调色板 + 索引帧（编码器只吃索引，RGBA 由解码侧展开）
        let palette = vec![220, 40, 40, 250, 250, 250];
        let mut cur = Cursor::new(Vec::new());
        {
            let mut enc = gif::Encoder::new(&mut cur, 2, 2, &palette).unwrap();
            let mut frame = gif::Frame::default();
            frame.width = 2;
            frame.height = 2;
            frame.buffer = std::borrow::Cow::Owned(vec![0, 1, 1, 0]);
            enc.write_frame(&frame).unwrap();
        }
        cur.into_inner()
    }

    fn webp_bytes(alpha: bool) -> Vec<u8> {
        let mut cur = Cursor::new(Vec::new());
        {
            let enc = image_webp::WebPEncoder::new(&mut cur);
            if alpha {
                enc.encode(&swatch(), 2, 2, image_webp::ColorType::Rgba8).unwrap();
            } else {
                let rgb: Vec<u8> = swatch().chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
                enc.encode(&rgb, 2, 2, image_webp::ColorType::Rgb8).unwrap();
            }
        }
        cur.into_inner()
    }

    fn b64(bytes: &[u8]) -> String {
        const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut s = String::new();
        for ch in bytes.chunks(3) {
            let b = [ch[0], *ch.get(1).unwrap_or(&0), *ch.get(2).unwrap_or(&0)];
            let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
            s.push(T[(n >> 18 & 63) as usize] as char);
            s.push(T[(n >> 12 & 63) as usize] as char);
            s.push(if ch.len() > 1 { T[(n >> 6 & 63) as usize] as char } else { '=' });
            s.push(if ch.len() > 2 { T[(n & 63) as usize] as char } else { '=' });
        }
        s
    }

    #[test]
    fn sniffs_by_magic_not_extension() {
        assert_eq!(sniff(&png_bytes()), Some(Format::Png));
        assert_eq!(sniff(&gif_bytes()), Some(Format::Gif));
        assert_eq!(sniff(&webp_bytes(true)), Some(Format::WebP));
        assert_eq!(sniff(b"\xff\xd8\xff\xe0abc"), Some(Format::Jpeg));
        assert_eq!(sniff(b"not an image"), None);
        assert_eq!(sniff(br#"<?xml version="1.0"?><svg viewBox="0 0 24 24"><path/></svg>"#), Some(Format::Svg));
        assert_eq!(sniff(b"<html><svg x></svg></html>"), None);
    }

    #[test]
    fn decodes_png_to_rgba8() {
        let got = decode(&png_bytes(), Format::Png, CAPS).unwrap();
        let Asset::Raster { w, h, rgba } = got else { panic!("应为光栅图") };
        assert_eq!((w, h), (2, 2));
        assert_eq!(&rgba[..], &swatch()[..]);
    }

    #[test]
    fn decodes_gif_first_frame_rgba() {
        let got = decode(&gif_bytes(), Format::Gif, CAPS).unwrap();
        let Asset::Raster { w, h, rgba } = got else { panic!("应为光栅图") };
        assert_eq!((w, h), (2, 2));
        assert_eq!(&rgba[..4], &[220, 40, 40, 255]);
        assert_eq!(&rgba[4..8], &[250, 250, 250, 255]);
    }

    #[test]
    fn decodes_webp_with_and_without_alpha() {
        let a = decode(&webp_bytes(true), Format::WebP, CAPS).unwrap();
        let Asset::Raster { rgba: ra, w, h } = a else { panic!("应为光栅图") };
        assert_eq!((w, h), (2, 2));
        assert_eq!(&ra[..], &swatch()[..]);
        let b = decode(&webp_bytes(false), Format::WebP, CAPS).unwrap();
        let Asset::Raster { rgba: rb, .. } = b else { panic!("应为光栅图") };
        assert_eq!(&rb[0..4], &[220, 40, 40, 255], "不透明 WebP 补 255 alpha");
    }

    /// 16×16 baseline JFIF（左半红 / 右半绿，质量 100），由系统绘图库离线生成后内联：
    /// zune-jpeg 只有解码器，测试图必须自带字节。
    const JPEG_FIXTURE: &str = "/9j/4AAQSkZJRgABAQEAYABgAAD/2wBDAAEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEB\
    AQEBAQEBAQEBAQEBAQEBAQEBAQH/2wBDAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEB\
    AQEBAQEBAQEBAQEBAQEBAQEBAQH/wAARCAAQABADASIAAhEBAxEB/8QAHwAAAQUBAQEBAQEAAAAAAAAAAAECAwQFBgcI\
    CQoL/8QAtRAAAgEDAwIEAwUFBAQAAAF9AQIDAAQRBRIhMUEGE1FhByJxFDKBkaEII0KxwRVS0fAkM2JyggkKFhcYGRol\
    JicoKSo0NTY3ODk6Q0RFRkdISUpTVFVWV1hZWmNkZWZnaGlqc3R1dnd4eXqDhIWGh4iJipKTlJWWl5iZmqKjpKWmp6ip\
    qrKztLW2t7i5usLDxMXGx8jJytLT1NXW19jZ2uHi4+Tl5ufo6erx8vP09fb3+Pn6/8QAHwEAAwEBAQEBAQEBAQAAAAAA\
    AAECAwQFBgcICQoL/8QAtREAAgECBAQDBAcFBAQAAQJ3AAECAxEEBSExBhJBUQdhcRMiMoEIFEKRobHBCSMzUvAVYnLR\
    ChYkNOEl8RcYGRomJygpKjU2Nzg5OkNERUZHSElKU1RVVldYWVpjZGVmZ2hpanN0dXZ3eHl6goOEhYaHiImKkpOUlZaX\
    mJmaoqOkpaanqKmqsrO0tba3uLm6wsPExcbHyMnK0tPU1dbX2Nna4uPk5ebn6Onq8vP09fb3+Pn6/9oADAMBAAIRAxEAP\
    wD876+8K+D6+8K/z3zb/mH/AO4v/uM/eP8ASIP+cQP+9gP/AICZ/9k=";

    #[test]
    fn decodes_embedded_jpeg_fixture() {
        // zune-jpeg 只有解码器，测试图用系统绘图库离线生成后内联为 base64
        //（顺带把 base64 通道也验了）。左右两半纯色。
        let bytes = b64_decode(JPEG_FIXTURE).expect("fixture 是合法 base64");
        assert_eq!(sniff(&bytes), Some(Format::Jpeg));
        let got = decode(&bytes, Format::Jpeg, CAPS).unwrap();
        let Asset::Raster { w, h, rgba } = got else { panic!("应为光栅图") };
        assert_eq!((w, h), (16, 16));
        assert_eq!(rgba.len(), 16 * 16 * 4);
        // JPEG 是有损的且 fixture 带 4:2:0 色度二次采样：只断言色相方向，取半区中心
        let px = |x: u32, y: u32| {
            let i = ((y * w + x) as usize) * 4;
            (rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3])
        };
        let (r, g, b, a) = px(3, 8);
        assert!(r > g && r > b && a == 255, "左半应为红: {:?}", (r, g, b, a));
        let (r, g, b, a) = px(12, 8);
        assert!(g > r && g > b && a == 255, "右半应为绿: {:?}", (r, g, b, a));
    }

    #[test]
    fn dimension_caps_reject_before_decode() {
        assert!(check_dims(0, 10, CAPS).is_err());
        assert!(check_dims(MAX_EDGE + 1, 10, CAPS).is_err());
        assert!(check_dims(5000, 5000, CAPS).is_err(), "单边合规但总量超限也要拦");
        assert!(check_dims(2048, 2048, CAPS).is_ok());
        let err = decode(&png_bytes(), Format::Png, Caps { max_edge: 1, max_pixels: 1 }).unwrap_err();
        assert!(err.contains("超上限") || err.contains("PNG"), "实际: {err}");
    }

    #[test]
    fn parses_data_urls_base64_and_percent() {
        let roots = Roots::default();
        let raw = format!("data:image/png;base64,{}", b64(&png_bytes()));
        let Resolved::Inline(bytes) = resolve_src(&raw, &roots).unwrap() else { panic!("data 应为内联") };
        assert_eq!(bytes, png_bytes());
        // URL-safe 字母表 + 空白也要能吃
        let std = b64(&[0xfb, 0xff, 0x00, 0x10]);
        let urlsafe: String = std.replace('+', "-").replace('/', "_");
        assert_eq!(b64_decode(&urlsafe).unwrap(), vec![0xfb, 0xff, 0x00, 0x10]);
        assert_eq!(b64_decode("a b\n c=").unwrap(), b64_decode("abc").unwrap());
        assert_eq!(b64_decode("abc!"), None, "非法字符必须拒绝而不是静默跳过");
        let raw2 = "data:image/svg+xml,%3Csvg%20viewBox%3D%220%200%2024%2024%22%3E%3Crect%2F%3E%3C%2Fsvg%3E";
        let Resolved::Inline(b2) = resolve_src(raw2, &roots).unwrap() else { panic!("应为内联") };
        assert_eq!(std::str::from_utf8(&b2).unwrap(), r#"<svg viewBox="0 0 24 24"><rect/></svg>"#);
        assert_eq!(sniff(&b2), Some(Format::Svg));
    }

    #[test]
    fn resolves_url_and_paths_against_roots() {
        let dir = std::env::temp_dir().join(format!("crabpad-img-src-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("plugins").join("crabpad-lang-toml").join("icons")).unwrap();
        let icon = dir.join("plugins").join("crabpad-lang-toml").join("icons").join("toml.svg");
        std::fs::write(&icon, b"<svg viewBox=\"0 0 24 24\"><rect/></svg>").unwrap();
        let roots = Roots { data_root: Some(dir.clone()), exe_dir: Some(dir.clone()) };

        // 老架构的 app.local 虚拟主机 → 数据根下真实文件
        let raw = "https://app.local/plugins/crabpad-lang-toml/icons/toml.svg";
        let got = resolve_src(raw, &roots).unwrap();
        assert_eq!(got, Resolved::File(icon.clone()), "虚拟主机 URL 必须映射到磁盘");

        // 裸相对路径同样按候选基解析
        assert_eq!(
            resolve_src("plugins/crabpad-lang-toml/icons/toml.svg", &roots),
            Some(Resolved::File(icon.clone()))
        );
        // 反斜杠与查询串
        assert_eq!(
            resolve_src(r"plugins\crabpad-lang-toml\icons\toml.svg?v=2", &roots),
            Some(Resolved::File(icon.clone()))
        );
        // `..` 逃逸拒绝
        assert_eq!(resolve_src("../outside.png", &roots), None);
        // 未知 scheme 拒绝（不得静默变成本地路径）
        assert_eq!(resolve_src("ftp://host/a.png", &roots), None);
        // 外网 host 拒绝（本渲染器不联网，降级读盘是错误行为）
        assert_eq!(resolve_src("https://cdn.example.com/img/a.png", &roots), None);
        assert_eq!(resolve_src("https://app.local", &roots), None, "无路径段的 URL");
        // 绝对路径直通
        let abs = icon.display().to_string();
        assert_eq!(resolve_src(&abs, &roots), Some(Resolved::File(PathBuf::from(&icon))));
        // 一步到位的管线也能跑（data URL 不碰盘）
        let raw2 = format!("data:image/gif;base64,{}", b64(&gif_bytes()));
        let asset = load_asset(&raw2, &roots, CAPS).unwrap();
        assert_eq!(asset.dims(), (2, 2));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_svg_root_attrs_and_inner() {
        let text = r#"<?xml version="1.0"?><svg xmlns="x" viewBox="0 0 32 16" fill="none"><path d="M0 0"/><circle/></svg>"#;
        let got = decode(text.as_bytes(), Format::Svg, CAPS).unwrap();
        let Asset::Svg { markup, view, .. } = got else { panic!("应为 SVG") };
        assert_eq!(view, [0.0, 0.0, 32.0, 16.0]);
        assert!(markup.contains("<path d=\"M0 0\"/>"), "实际: {markup}");
        assert_eq!(svg_viewbox(r#"<svg width="24" height="24">"#), [0.0, 0.0, 24.0, 24.0]);
        assert_eq!(svg_viewbox(r#"<svg width="1.5em">"#), [0.0, 0.0, 24.0, 24.0], "无法定宽 → 回 24");
        assert_eq!(svg_attr(r#"<svg stroke-width="2">"#, "stroke-width"), Some("2"));
        assert_eq!(svg_attr(r#"<svg width="24">"#, "th"), None, "属性名必须整词匹配");
        // 自闭合根 → 空内容而非崩溃
        let Asset::Svg { markup, .. } = decode(br#"<svg/>"#, Format::Svg, CAPS).unwrap() else { panic!() };
        assert_eq!(&markup[..], "");
    }

    #[test]
    fn fits_and_resamples_preserving_aspect_and_alpha_edges() {
        assert_eq!(fit_within(900, 600, 1024), (900, 600), "小于上限不放大");
        assert_eq!(fit_within(4000, 1000, 1000), (1000, 250));
        assert_eq!(fit_within(3, 3, 1), (1, 1));

        // 4×4 → 2×2：左上半不透明红、右下半全透明黑。
        // 预乘累加下，半红半透明的均值仍是「红」而非被黑拉暗 → 断言 R 保持高值。
        let mut src = vec![0u8; 4 * 4 * 4];
        for i in 0..4 {
            let px = &mut src[i * 4..i * 4 + 4];
            px.copy_from_slice(&[200, 30, 30, 255]);
        }
        for i in 4..8 {
            let px = &mut src[i * 4..i * 4 + 4];
            px.copy_from_slice(&[0, 0, 0, 0]);
        }
        let out = resample_area(&src, 4, 4, 2, 2);
        assert_eq!(out.len(), 2 * 2 * 4);
        let (r, g, b, a) = (out[0], out[1], out[2], out[3]);
        assert_eq!((r, g, b), (200, 30, 30), "红边不得被透明黑拉暗: {:?}", (r, g, b, a));
        assert_eq!(a, 128, "半透明均值 alpha");
        assert_eq!(&out[12..16], &[0, 0, 0, 0], "全透明块保持全透明");
    }

    #[test]
    fn fit_asset_downscales_only_raster() {
        let big = Asset::Raster {
            w: 2048,
            h: 1024,
            rgba: Arc::from(vec![7u8; 2048 * 1024 * 4]),
        };
        let small = fit_asset(big.clone(), 1024);
        assert_eq!(small.dims(), (1024, 512));
        assert_eq!(small.bytes(), 1024 * 512 * 4);
        let svg = decode_svg(br#"<svg viewBox="0 0 2048 2048"><rect/></svg>"#).unwrap();
        assert!(matches!(fit_asset(svg, 1024), Asset::Svg { .. }), "SVG 不参与重采样");
    }

    #[test]
    fn store_notes_once_fails_loudly_once_and_evicts_lru() {
        let mut s = ImageStore::new(Roots::default());
        // 首次登记 → 需要解码；再次登记 → 静默
        assert!(s.note("a.png"));
        assert!(!s.note("a.png"));
        assert_eq!(s.take_requests(), vec!["a.png".to_string()]);
        assert!(s.take_requests().is_empty());

        s.insert("a.png".into(), Ok(Asset::Raster { w: 1, h: 1, rgba: Arc::from(vec![0u8; 4]) }));
        assert_eq!(s.state_of("a.png"), Some(SlotState::Ready));
        assert_eq!(s.intrinsic("a.png"), Some((1, 1)));

        // 失败图不重复入队（否则坏图每帧重解码）
        s.insert("bad.png".into(), Err("不是图像".into()));
        assert_eq!(s.state_of("bad.png"), Some(SlotState::Failed));
        assert_eq!(s.error_of("bad.png"), Some("不是图像"));
        assert!(!s.note("bad.png"));
        assert!(s.take_requests().is_empty());

        // 预算淘汰：每张 1000B、预算 2500B → 放三张必须淘汰最久未用的一张
        s.budget = 2500;
        s.insert("k1".into(), Ok(raster_of(1000)));
        s.insert("k2".into(), Ok(raster_of(1000)));
        s.note("k1"); // k1 变最新 → k2 成为最久未用
        s.insert("k3".into(), Ok(raster_of(1000)));
        assert_eq!(s.state_of("k2"), None, "最久未用的 k2 应被淘汰");
        assert!(s.state_of("k1").is_some() && s.state_of("k3").is_some());
        assert!(s.used_bytes() <= 2500);
        assert!(s.evictions >= 1);

        // 单图超预算 → 直接判失败（不占位也不反复淘汰）
        s.insert("huge".into(), Ok(raster_of(9000)));
        assert_eq!(s.state_of("huge"), Some(SlotState::Failed));
    }

    fn raster_of(len: usize) -> Asset {
        Asset::Raster { w: 1, h: 1, rgba: Arc::from(vec![0u8; len]) }
    }

    #[test]
    fn global_store_round_trips_a_decoded_data_url() {
        // 全局请求队列是进程级状态：`clear_store`/`take_requests` 必须与其它走
        // 全局通道的测试（`tree::img_*`）互斥，否则各自的断言会捞到别人的 src。
        let _serial = super::IMG_GLOBAL_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let key = "data:test/roundtrip";
        clear_store();
        assert!(note_src(key));
        assert_eq!(take_requests(), vec![key.to_string()]);
        let raw = format!("data:image/png;base64,{}", b64(&png_bytes()));
        // 走真实管线：src 解析 → 嗅探 → 解码 → 回填
        put_asset(key, load_asset(&raw, &Roots::default(), CAPS));
        assert_eq!(asset_of(key).map(|a| a.dims()), Some((2, 2)));
        // 全局通道只登记一次
        assert!(!note_src(key));
    }

    #[test]
    fn atlas_pages_sample_at_texel_centers_and_reclaims() {
        let Some((device, queue)) = test_device() else { return };
        let mut atlas = ImageAtlas::with_size(&device, 64);
        let small = Asset::Raster { w: 4, h: 4, rgba: Arc::from(vec![9u8; 4 * 4 * 4]) };
        let uv = atlas.entry(&queue, "a", &small).expect("首传成功");
        assert!(uv[0] > 0.0 && uv[2] < 1.0, "uv 必须内缩半格: {uv:?}");
        assert_eq!((uv[2] - uv[0]) * 64.0, 3.0, "纹素中心跨度 = w-1");
        let gen0 = atlas.generation();
        // 命中不重传
        assert_eq!(atlas.entry(&queue, "a", &small), Some(uv));
        assert_eq!(atlas.uploads, 1);
        assert_eq!(atlas.hits, 1);
        assert_eq!(atlas.generation(), gen0);
        // 放不下超大图 → None（不 panic）
        let huge = Asset::Raster { w: 128, h: 2, rgba: Arc::from(vec![0u8; 128 * 2 * 4]) };
        assert_eq!(atlas.entry(&queue, "huge", &huge), None);
        // 页满 → LRU 回收/重置仍要能拿到 uv
        for i in 0..64 {
            let k = format!("k{i}");
            let a = Asset::Raster { w: 24, h: 24, rgba: Arc::from(vec![i as u8; 24 * 24 * 4]) };
            assert!(atlas.entry(&queue, &k, &a).is_some(), "第 {i} 张必须仍能装箱");
        }
        assert!(atlas.evictions + atlas.resets > 0, "满载必有回收或重置");
        assert!(atlas.generation() >= gen0);
        // SVG 不参与图集
        let svg = decode_svg(br#"<svg viewBox="0 0 8 8"><rect/></svg>"#).unwrap();
        assert_eq!(atlas.entry(&queue, "s", &svg), None);
    }

    /// 端到端（第十一批）：真实 PNG 字节 → data URL 解析 → 解码 → 图集上传 →
    /// GPU 采样上屏，一条链走到底。取 **1×1** 色板：uv 内缩半格使单纹素条目退化
    /// 成常量采样，于是目标盒内每一像素都必须逐位等于该纹素——链路上任何一环
    /// （键归一、装箱、uv、预乘混合、实例缓冲）出错都会在这里现形。
    #[test]
    fn decoded_png_flows_from_data_url_to_gpu_pixels() {
        let mut out = Cursor::new(Vec::new());
        {
            let mut enc = png::Encoder::new(&mut out, 1, 1);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header().unwrap().write_image_data(&[255, 0, 0, 255]).unwrap();
        }
        let src = format!("data:image/png;base64,{}", b64(&out.into_inner()));
        let asset = load_asset(&src, &Roots::default(), CAPS).expect("data URL PNG 解码");
        assert_eq!(asset.dims(), (1, 1));

        let mut r = crate::render::Renderer::new_offscreen(8, 8);
        let mut font = cosmic_text::FontSystem::new();
        let mut scene = crate::render::Scene::new(&mut font);
        scene.set_background(&[crate::render::QuadInstance::solid(
            0.0,
            0.0,
            8.0,
            8.0,
            [0.0, 0.0, 1.0, 1.0],
        )]);
        let spec = crate::render::ImageSpec {
            key: &src,
            rect: [0.0, 0.0, 8.0, 8.0],
            alpha: 1.0,
            asset: Some(&asset),
        };
        scene.set_images(&r.queue, &mut r.images, &[spec]);
        assert_eq!(scene.stats.images, 1, "解码结果必须真装进图集");
        assert_eq!(r.images.uploads, 1, "首见即上传一次");
        r.upload(&mut scene);
        r.set_draw_order(vec![
            crate::render::SceneDraw::Quad(0),
            crate::render::SceneDraw::Image(0),
        ]);
        r.ensure_offscreen();
        r.draw(r.offscreen_view());
        r.poll_wait();
        let (_, _, px) = r.read_offscreen();
        for (i, chunk) in px.chunks_exact(4).enumerate() {
            assert_eq!(chunk, [255, 0, 0, 255], "像素 {i}：PNG 纹素必须原样上屏，蓝底不得残留");
        }
    }

    fn test_device() -> Option<(wgpu::Device, wgpu::Queue)> {
        let instance = wgpu::Instance::default();
        let adapter =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
                .expect("测试环境需有可适配的 GPU（同既有渲染测试）");
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("img-test"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::downlevel_defaults(),
            experimental_features: wgpu::ExperimentalFeatures::default(),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            trace: wgpu::Trace::Off,
        }))
        .ok()?;
        Some((device, queue))
    }

    #[test]
    fn jpeg_fixture_is_self_consistent_base64() {
        let bytes = b64_decode(JPEG_FIXTURE).unwrap();
        assert!(bytes.starts_with(&[0xff, 0xd8, 0xff]), "JPEG fixture 魔数不符");
        assert!(bytes.len() > 100);
    }
}

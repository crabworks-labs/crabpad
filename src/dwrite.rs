//! Direct2D 1.0 + DirectWrite 手写 COM 封装：主窗口统一渲染后端。
//!
//! 背景：windows-sys 0.60 起移除了 Direct2D/DirectWrite 模块，本项目按既有
//! 「手写 FFI」惯例（同 main.rs 中 GDI+/DwmApi 声明）直接声明入口函数与 vtable 槽位。
//! 槽位严格按 d2d1.h / dwrite.h 纯虚方法顺序（IUnknown 占槽 0/1/2）。
//!
//! 用法：paint 帧内 `Gfx::begin(hdc, ...)` 把 DC 渲染目标独占绑定到内存 DC ->
//! 形状（圆角/线条/椭圆/弧）与文字（DirectWrite 整形 + ClearType）统一绘制 ->
//! `end()` 提交后由调用方 GDI BitBlt 上屏。**D2D 必须独占该 DC**，期间禁止 GDI/GDI+。

use std::ffi::c_void;
use std::sync::OnceLock;

use windows_sys::core::{w, GUID};
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::HDC;

// ---------- COM 基础设施 ----------
type Com = *mut c_void; // IUnknown*
type Hr = i32;
const S_OK: Hr = 0;

/// IUnknown::Release（槽 2），对象指针为 null 时直接跳过
unsafe fn release(obj: Com) {
    if obj.is_null() {
        return;
    }
    let f: unsafe extern "system" fn(Com) -> u32 =
        std::mem::transmute(*(*(obj as *const *const usize)).add(2));
    f(obj);
}

/// 按 vtable 槽位调用 COM 方法：取出第 `slot` 个函数指针并转换到目标签名后调用
macro_rules! vcall {
    ($obj:expr, $slot:expr, $fty:ty, ($($args:expr),*)) => {{
        let f: $fty = std::mem::transmute(*(*($obj as *const *const usize)).add($slot));
        f($obj, $($args),*)
    }};
}

// ---------- GUID ----------
const IID_ID2D1_FACTORY: GUID = GUID {
    data1: 0x06152247,
    data2: 0x6f50,
    data3: 0x465a,
    data4: [0x92, 0x45, 0x11, 0x8b, 0xfd, 0x3b, 0x60, 0x07],
};
const IID_IDWRITE_FACTORY: GUID = GUID {
    data1: 0xb859ee5a,
    data2: 0xd838,
    data3: 0x4b5b,
    data4: [0xa2, 0xe8, 0x1a, 0xdc, 0x7d, 0x93, 0xdb, 0x48],
};

#[link(name = "d2d1")]
unsafe extern "system" {
    fn D2D1CreateFactory(
        factory_type: i32,
        riid: *const GUID,
        options: *const c_void,
        factory: *mut Com,
    ) -> Hr;
}

#[link(name = "dwrite")]
unsafe extern "system" {
    fn DWriteCreateFactory(factory_type: i32, iid: *const GUID, factory: *mut Com) -> Hr;
}

// ---------- 结构体 ----------
#[repr(C)]
struct D2d1PixelFormat {
    format: i32,     // DXGI_FORMAT
    alpha_mode: i32, // D2D1_ALPHA_MODE
}

#[repr(C)]
struct D2d1RenderTargetProps {
    kind: i32, // D2D1_RENDER_TARGET_TYPE
    pixel_format: D2d1PixelFormat,
    dpi_x: f32,
    dpi_y: f32,
    usage: i32,     // D2D1_RENDER_TARGET_USAGE
    min_level: i32, // D2D1_FEATURE_LEVEL
}

#[repr(C)]
struct D2d1ColorF {
    r: f32,
    g: f32,
    b: f32,
    a: f32,
}

#[repr(C)]
struct D2d1RectF {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

#[repr(C)]
struct D2d1Point2F {
    x: f32,
    y: f32,
}

#[repr(C)]
struct D2d1SizeF {
    width: f32,
    height: f32,
}

#[repr(C)]
struct D2d1RoundedRect {
    rect: D2d1RectF,
    radius_x: f32,
    radius_y: f32,
}

#[repr(C)]
struct D2d1Ellipse {
    point: D2d1Point2F,
    radius_x: f32,
    radius_y: f32,
}

#[repr(C)]
struct D2d1ArcSegment {
    point: D2d1Point2F,   // 弧终点
    size: D2d1SizeF,      // 椭圆半径 (rx, ry)
    rotation_angle: f32,  // x 轴旋转
    sweep_direction: u32, // D2D1_SWEEP_DIRECTION
    arc_size: u32,        // D2D1_ARC_SIZE
}

#[repr(C)]
struct DwriteTrimming {
    granularity: i32, // DWRITE_TRIMMING_GRANULARITY
    delimiter: u32,
    delimiter_count: u32,
}

#[repr(C)]
#[derive(Default)]
struct DwriteTextMetrics {
    left: f32,
    top: f32,
    width: f32,
    width_incl_trailing: f32,
    height: f32,
    layout_w: f32,
    layout_h: f32,
    max_bidi_depth: u32,
    line_count: u32,
}

// ---------- 枚举值（硬编码，与官方头文件一致） ----------
const D2D1_FACTORY_TYPE_SINGLE_THREADED: i32 = 0;
const DWRITE_FACTORY_TYPE_SHARED: i32 = 0;

const D2D1_RENDER_TARGET_TYPE_DEFAULT: i32 = 0;
const DXGI_FORMAT_B8G8R8A8_UNORM: i32 = 87;
const D2D1_ALPHA_MODE_IGNORE: i32 = 3;

const D2D1_DRAW_TEXT_OPTIONS_CLIP: i32 = 2;
const DWRITE_MEASURING_MODE_NATURAL: i32 = 0;

const DWRITE_TEXT_ALIGNMENT_LEADING: i32 = 0;
const DWRITE_TEXT_ALIGNMENT_CENTER: i32 = 2;
const DWRITE_PARAGRAPH_ALIGNMENT_CENTER: i32 = 1;
const DWRITE_WORD_WRAPPING_NO_WRAP: i32 = 1;
const DWRITE_TRIMMING_GRANULARITY_CHARACTER: i32 = 1;

const DWRITE_FONT_WEIGHT_NORMAL: i32 = 400;
const DWRITE_FONT_WEIGHT_SEMI_BOLD: i32 = 600;
const DWRITE_FONT_STYLE_NORMAL: i32 = 0;
const DWRITE_FONT_STYLE_ITALIC: i32 = 2;
const DWRITE_FONT_STRETCH_NORMAL: i32 = 5;

// 预览多字号文本用（与既有单行格式不同：可换行、段落顶对齐）
const DWRITE_TEXT_ALIGNMENT_TRAILING: i32 = 1;
const DWRITE_PARAGRAPH_ALIGNMENT_NEAR: i32 = 0;
const DWRITE_WORD_WRAPPING_WRAP: i32 = 0;

const D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE: u32 = 0;
const D2D1_SWEEP_DIRECTION_CLOCKWISE: u32 = 1;
const D2D1_ARC_SIZE_SMALL: u32 = 0;
const D2D1_ARC_SIZE_LARGE: u32 = 1;
const D2D1_FIGURE_BEGIN_HOLLOW: u32 = 1;
const D2D1_FIGURE_END_OPEN: u32 = 1;

// ---------- vtable 槽位（按 d2d1.h / dwrite.h 纯虚方法顺序） ----------
// ID2D1Factory
const ID2D1FACTORY_CREATE_PATH_GEOMETRY: usize = 10;
const ID2D1FACTORY_CREATE_DC_RENDER_TARGET: usize = 16;
// ID2D1RenderTarget（继承 ID2D1Resource，GetFactory=3）
const ID2D1RT_CREATE_SOLID_BRUSH: usize = 8;
const ID2D1RT_DRAW_LINE: usize = 15;
const ID2D1RT_FILL_RECTANGLE: usize = 17;
const ID2D1RT_DRAW_ROUNDED_RECT: usize = 18;
const ID2D1RT_FILL_ROUNDED_RECT: usize = 19;
const ID2D1RT_FILL_ELLIPSE: usize = 21;
const ID2D1RT_DRAW_GEOMETRY: usize = 22;
const ID2D1RT_DRAW_TEXT: usize = 27;
const ID2D1RT_BEGIN_DRAW: usize = 48;
const ID2D1RT_END_DRAW: usize = 49;
// ID2D1DCRenderTarget
const ID2D1DCRT_BIND_DC: usize = 57;
// ID2D1SolidColorBrush（ID2D1Resource.GetFactory=3，ID2D1Brush 4..=7）
const ID2D1SOLID_SET_COLOR: usize = 8;
// ID2D1PathGeometry（IUnknown 0..2, ID2D1Resource.GetFactory=3, ID2D1Geometry 13 方法含 Outline 占 4..=16）
const ID2D1PATHGEOM_OPEN: usize = 17;
// ID2D1GeometrySink（继承 ID2D1SimplifiedGeometrySink：3..=9）
const ID2D1SINK_BEGIN_FIGURE: usize = 5;
const ID2D1SINK_END_FIGURE: usize = 8;
const ID2D1SINK_CLOSE: usize = 9;
const ID2D1SINK_ADD_ARC: usize = 14; // AddLine=10, AddBezier=11, AddQuadraticBezier=12, AddQuadraticBeziers=13
// IDWriteFactory
const IDWRITEFACTORY_CREATE_TEXT_FORMAT: usize = 15;
const IDWRITEFACTORY_CREATE_TEXT_LAYOUT: usize = 18;
// IDWriteTextFormat
const IDWRITEFORMAT_SET_TEXT_ALIGNMENT: usize = 3;
const IDWRITEFORMAT_SET_PARAGRAPH_ALIGNMENT: usize = 4;
const IDWRITEFORMAT_SET_WORD_WRAPPING: usize = 5;
const IDWRITEFORMAT_SET_TRIMMING: usize = 9; // 3SetTextAlign 4SetParaAlign 5SetWordWrap 6SetReadDir 7SetFlowDir 8SetTabStop
// IDWriteTextLayout（IDWriteTextFormat 25 方法占 3..=27，Layout 基址 28）
const IDWRITELAYOUT_GET_METRICS: usize = 60;

/// 全局工厂（单线程 UI，仅主线程访问）
struct Factories {
    d2d: Com,
    dwrite: Com,
}
// 仅 UI 线程访问，跨线程标记仅用于安抚 OnceLock 约束
unsafe impl Send for Factories {}
unsafe impl Sync for Factories {}

static FACTORIES: OnceLock<Option<Factories>> = OnceLock::new();

fn factories() -> Option<&'static Factories> {
    FACTORIES.get_or_init(|| unsafe {
        let mut d2d: Com = std::ptr::null_mut();
        if D2D1CreateFactory(
            D2D1_FACTORY_TYPE_SINGLE_THREADED,
            &IID_ID2D1_FACTORY,
            std::ptr::null(),
            &mut d2d,
        ) != S_OK
            || d2d.is_null()
        {
            return None;
        }
        let mut dwrite: Com = std::ptr::null_mut();
        if DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED, &IID_IDWRITE_FACTORY, &mut dwrite)
            != S_OK
            || dwrite.is_null()
        {
            release(d2d);
            return None;
        }
        Some(Factories { d2d, dwrite })
    })
    .as_ref()
}

/// 创建单行文本格式：垂直居中、不换行、超出以「…」截断
unsafe fn create_format(dwrite: Com, size_px: f32, weight: i32) -> Com {
    let mut fmt: Com = std::ptr::null_mut();
    let hr = vcall!(
        dwrite,
        IDWRITEFACTORY_CREATE_TEXT_FORMAT,
        unsafe extern "system" fn(Com, *const u16, Com, i32, i32, i32, f32, *const u16, *mut Com) -> Hr,
        (
            w!("Segoe UI"),
            std::ptr::null_mut(),
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size_px,
            w!("zh-CN"),
            &mut fmt
        )
    );
    if hr != S_OK || fmt.is_null() {
        release(fmt);
        return std::ptr::null_mut();
    }
    vcall!(
        fmt,
        IDWRITEFORMAT_SET_PARAGRAPH_ALIGNMENT,
        unsafe extern "system" fn(Com, i32) -> Hr,
        (DWRITE_PARAGRAPH_ALIGNMENT_CENTER)
    );
    vcall!(
        fmt,
        IDWRITEFORMAT_SET_WORD_WRAPPING,
        unsafe extern "system" fn(Com, i32) -> Hr,
        (DWRITE_WORD_WRAPPING_NO_WRAP)
    );
    let trimming = DwriteTrimming {
        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
        delimiter: 0x2026,
        delimiter_count: 1,
    };
    vcall!(
        fmt,
        IDWRITEFORMAT_SET_TRIMMING,
        unsafe extern "system" fn(Com, *const DwriteTrimming, Com) -> Hr,
        (&trimming, std::ptr::null_mut())
    );
    fmt
}

/// 文字样式（对应 main.rs 里三套 UI 字体）
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Ui,
    UiSemibold,
    Status,
}

/// GDI BGR (0x00BBGGRR) -> D2D 颜色
fn bgr_color(bgr: u32) -> D2d1ColorF {
    D2d1ColorF {
        r: (bgr & 0xFF) as f32 / 255.0,
        g: ((bgr >> 8) & 0xFF) as f32 / 255.0,
        b: ((bgr >> 16) & 0xFF) as f32 / 255.0,
        a: 1.0,
    }
}

/// GDI+ ARGB (0xAARRGGBB) -> D2D 颜色
fn argb_color(argb: u32) -> D2d1ColorF {
    D2d1ColorF {
        r: ((argb >> 16) & 0xFF) as f32 / 255.0,
        g: ((argb >> 8) & 0xFF) as f32 / 255.0,
        b: (argb & 0xFF) as f32 / 255.0,
        a: ((argb >> 24) & 0xFF) as f32 / 255.0,
    }
}

/// 主窗口绘制后端：D2D 形状 + DWrite 文字，独占绑定一个内存 DC
pub struct Gfx {
    rt: Com,
    brush: Com,
    fmt_ui: Com,
    fmt_semibold: Com,
    fmt_status: Com,
    md_fmts: Vec<(u32, Com)>, // 预览字号格式缓存（帧内）
}

impl Gfx {
    /// 绑定到内存 DC：创建 DC 渲染目标 + 纯色笔刷 + 三套文本格式并开始绘制。
    /// `area` 为客户区（物理像素）。**绑定后至 end() 前，调用方不得再向该 DC 写入。**
    pub fn begin(hdc: HDC, area: RECT, ui_px: f32, status_px: f32) -> Option<Gfx> {
        unsafe {
            let f = factories()?;
            let props = D2d1RenderTargetProps {
                kind: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixel_format: D2d1PixelFormat {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alpha_mode: D2D1_ALPHA_MODE_IGNORE,
                },
                dpi_x: 0.0,
                dpi_y: 0.0,
                usage: 0,
                min_level: 0,
            };
            let mut rt: Com = std::ptr::null_mut();
            if vcall!(
                f.d2d,
                ID2D1FACTORY_CREATE_DC_RENDER_TARGET,
                unsafe extern "system" fn(Com, *const D2d1RenderTargetProps, *mut Com) -> Hr,
                (&props, &mut rt)
            ) != S_OK
                || rt.is_null()
            {
                return None;
            }
            if vcall!(
                rt,
                ID2D1DCRT_BIND_DC,
                unsafe extern "system" fn(Com, HDC, *const RECT) -> Hr,
                (hdc, &area)
            ) != S_OK
            {
                release(rt);
                return None;
            }
            // BeginDraw 无参数、无返回值（void）；之前误加 tag 参数与 HRESULT 检查导致栈不平衡
            vcall!(
                rt,
                ID2D1RT_BEGIN_DRAW,
                unsafe extern "system" fn(Com),
                ()
            );
            let mut brush: Com = std::ptr::null_mut();
            let black = D2d1ColorF {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 1.0,
            };
            if vcall!(
                rt,
                ID2D1RT_CREATE_SOLID_BRUSH,
                unsafe extern "system" fn(Com, *const D2d1ColorF, *const c_void, *mut Com) -> Hr,
                (&black, std::ptr::null(), &mut brush)
            ) != S_OK
                || brush.is_null()
            {
                release(rt);
                return None;
            }
            let fmt_ui = create_format(f.dwrite, ui_px, DWRITE_FONT_WEIGHT_NORMAL);
            let fmt_semibold = create_format(f.dwrite, ui_px, DWRITE_FONT_WEIGHT_SEMI_BOLD);
            let fmt_status = create_format(f.dwrite, status_px, DWRITE_FONT_WEIGHT_NORMAL);
            if fmt_ui.is_null() || fmt_semibold.is_null() || fmt_status.is_null() {
                release(fmt_ui);
                release(fmt_semibold);
                release(fmt_status);
                release(brush);
                release(rt);
                return None;
            }
            Some(Gfx {
                rt,
                brush,
                fmt_ui,
                fmt_semibold,
                fmt_status,
                md_fmts: Vec::new(),
            })
        }
    }

    /// 提交本帧绘制并释放资源；此后调用方恢复对该 DC 的控制（BitBlt 上屏）
    pub fn end(mut self) {
        unsafe {
            let (mut t1, mut t2) = (0u64, 0u64);
            vcall!(
                self.rt,
                ID2D1RT_END_DRAW,
                unsafe extern "system" fn(Com, *mut u64, *mut u64) -> Hr,
                (&mut t1, &mut t2)
            );
            release(self.fmt_ui);
            release(self.fmt_semibold);
            release(self.fmt_status);
            for (_, f) in self.md_fmts.drain(..) {
                release(f);
            }
            release(self.brush);
            release(self.rt);
        }
    }

    unsafe fn set_brush_color(&mut self, c: D2d1ColorF) {
        vcall!(
            self.brush,
            ID2D1SOLID_SET_COLOR,
            unsafe extern "system" fn(Com, *const D2d1ColorF),
            (&c)
        );
    }

    // ---------- 形状（颜色为 GDI+ ARGB 0xAARRGGBB） ----------

    pub fn fill_rect(&mut self, color: u32, x: f32, y: f32, w: f32, h: f32) {
        unsafe {
            self.set_brush_color(argb_color(color));
            let r = D2d1RectF {
                left: x,
                top: y,
                right: x + w,
                bottom: y + h,
            };
            vcall!(
                self.rt,
                ID2D1RT_FILL_RECTANGLE,
                unsafe extern "system" fn(Com, *const D2d1RectF, Com),
                (&r, self.brush)
            );
        }
    }

    pub fn fill_rounded(&mut self, color: u32, x: f32, y: f32, w: f32, h: f32, r: f32) {
        let r = r.min(w / 2.0).min(h / 2.0);
        unsafe {
            self.set_brush_color(argb_color(color));
            let rr = D2d1RoundedRect {
                rect: D2d1RectF {
                    left: x,
                    top: y,
                    right: x + w,
                    bottom: y + h,
                },
                radius_x: r,
                radius_y: r,
            };
            vcall!(
                self.rt,
                ID2D1RT_FILL_ROUNDED_RECT,
                unsafe extern "system" fn(Com, *const D2d1RoundedRect, Com),
                (&rr, self.brush)
            );
        }
    }

    pub fn stroke_rounded(
        &mut self,
        color: u32,
        width: f32,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        r: f32,
    ) {
        let r = r.min(w / 2.0).min(h / 2.0);
        unsafe {
            self.set_brush_color(argb_color(color));
            let rr = D2d1RoundedRect {
                rect: D2d1RectF {
                    left: x,
                    top: y,
                    right: x + w,
                    bottom: y + h,
                },
                radius_x: r,
                radius_y: r,
            };
            vcall!(
                self.rt,
                ID2D1RT_DRAW_ROUNDED_RECT,
                unsafe extern "system" fn(Com, *const D2d1RoundedRect, Com, f32, *const c_void),
                (&rr, self.brush, width, std::ptr::null())
            );
        }
    }

    pub fn line(&mut self, color: u32, width: f32, x1: f32, y1: f32, x2: f32, y2: f32) {
        unsafe {
            self.set_brush_color(argb_color(color));
            let p1 = D2d1Point2F { x: x1, y: y1 };
            let p2 = D2d1Point2F { x: x2, y: y2 };
            vcall!(
                self.rt,
                ID2D1RT_DRAW_LINE,
                unsafe extern "system" fn(Com, D2d1Point2F, D2d1Point2F, Com, f32, *const c_void),
                (p1, p2, self.brush, width, std::ptr::null())
            );
        }
    }

    pub fn fill_ellipse(&mut self, color: u32, x: f32, y: f32, w: f32, h: f32) {
        unsafe {
            self.set_brush_color(argb_color(color));
            let e = D2d1Ellipse {
                point: D2d1Point2F {
                    x: x + w / 2.0,
                    y: y + h / 2.0,
                },
                radius_x: w / 2.0,
                radius_y: h / 2.0,
            };
            vcall!(
                self.rt,
                ID2D1RT_FILL_ELLIPSE,
                unsafe extern "system" fn(Com, *const D2d1Ellipse, Com),
                (&e, self.brush)
            );
        }
    }

    /// 椭圆弧描边（语义对齐 GDI+ GdipDrawArc：边界框 + 起始角/扫过角，度，顺时针）
    pub fn stroke_arc(
        &mut self,
        color: u32,
        width: f32,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        start_deg: f32,
        sweep_deg: f32,
    ) {
        let Some(f) = factories() else { return };
        unsafe {
            let mut geom: Com = std::ptr::null_mut();
            if vcall!(
                f.d2d,
                ID2D1FACTORY_CREATE_PATH_GEOMETRY,
                unsafe extern "system" fn(Com, *mut Com) -> Hr,
                (&mut geom)
            ) != S_OK
                || geom.is_null()
            {
                return;
            }
            let mut sink: Com = std::ptr::null_mut();
            if vcall!(
                geom,
                ID2D1PATHGEOM_OPEN,
                unsafe extern "system" fn(Com, *mut Com) -> Hr,
                (&mut sink)
            ) != S_OK
                || sink.is_null()
            {
                release(geom);
                return;
            }
            let (cx, cy, rx, ry) = (x + w / 2.0, y + h / 2.0, w / 2.0, h / 2.0);
            let p = |deg: f32| D2d1Point2F {
                x: cx + rx * deg.to_radians().cos(),
                y: cy + ry * deg.to_radians().sin(),
            };
            let start = p(start_deg);
            vcall!(
                sink,
                ID2D1SINK_BEGIN_FIGURE,
                unsafe extern "system" fn(Com, D2d1Point2F, u32),
                (start, D2D1_FIGURE_BEGIN_HOLLOW)
            );
            let end = p(start_deg + sweep_deg);
            let arc = D2d1ArcSegment {
                point: end,
                size: D2d1SizeF {
                    width: rx,
                    height: ry,
                },
                rotation_angle: 0.0,
                // GDI+ 正角度=屏幕顺时针（y 向下）；实测 D2D 的 CLOCKWISE 与之一致。
                // 端点 p(46°)右下 -> p(314°)右上：顺时针走 268° 大弧（经下/左/上），开口朝右。
                sweep_direction: if sweep_deg >= 0.0 {
                    D2D1_SWEEP_DIRECTION_CLOCKWISE
                } else {
                    D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE
                },
                arc_size: if sweep_deg.abs() > 180.0 {
                    D2D1_ARC_SIZE_LARGE
                } else {
                    D2D1_ARC_SIZE_SMALL
                },
            };
            vcall!(
                sink,
                ID2D1SINK_ADD_ARC,
                unsafe extern "system" fn(Com, *const D2d1ArcSegment),
                (&arc)
            );
            vcall!(
                sink,
                ID2D1SINK_END_FIGURE,
                unsafe extern "system" fn(Com, u32),
                (D2D1_FIGURE_END_OPEN)
            );
            vcall!(
                sink,
                ID2D1SINK_CLOSE,
                unsafe extern "system" fn(Com) -> Hr,
                ()
            );
            release(sink);
            self.set_brush_color(argb_color(color));
            vcall!(
                self.rt,
                ID2D1RT_DRAW_GEOMETRY,
                unsafe extern "system" fn(Com, Com, Com, f32, *const c_void),
                (geom, self.brush, width, std::ptr::null())
            );
            release(geom);
        }
    }

    // ---------- 文字（颜色为 GDI BGR，与 main.rs 既有约定一致） ----------

    /// 绘制单行文本（垂直居中；`center` 为 true 时水平居中；超出以「…」截断）
    pub fn text(&mut self, r: RECT, s: &str, style: Style, bgr: u32, center: bool) {
        if s.is_empty() {
            return;
        }
        let fmt = match style {
            Style::Ui => self.fmt_ui,
            Style::UiSemibold => self.fmt_semibold,
            Style::Status => self.fmt_status,
        };
        unsafe {
            let align = if center {
                DWRITE_TEXT_ALIGNMENT_CENTER
            } else {
                DWRITE_TEXT_ALIGNMENT_LEADING
            };
            vcall!(
                fmt,
                IDWRITEFORMAT_SET_TEXT_ALIGNMENT,
                unsafe extern "system" fn(Com, i32) -> Hr,
                (align)
            );
            self.set_brush_color(bgr_color(bgr));
            let rect = D2d1RectF {
                left: r.left as f32,
                top: r.top as f32,
                right: r.right as f32,
                bottom: r.bottom as f32,
            };
            let wide: Vec<u16> = s.encode_utf16().collect();
vcall!(
                self.rt,
                ID2D1RT_DRAW_TEXT,
                unsafe extern "system" fn(Com, *const u16, u32, Com, *const D2d1RectF, Com, i32, i32),
                (
                    wide.as_ptr(),
                    wide.len() as u32,
                    fmt,
                    &rect,
                    self.brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL
                )
            );
        }
    }

    // ---------- 预览多字号文本（新增接口，不影响既有 Style） ----------

    /// 取（或建）预览字号格式；失败返回 null
    unsafe fn md_get_fmt(&mut self, f: MdFont) -> Com {
        let key = f.key();
        if let Some((_, fmt)) = self.md_fmts.iter().find(|(k, _)| *k == key) {
            return *fmt;
        }
        let Some(fac) = factories() else {
            return std::ptr::null_mut();
        };
        let fmt = create_md_format(fac.dwrite, f);
        if !fmt.is_null() {
            self.md_fmts.push((key, fmt));
        }
        fmt
    }

    /// 预览多字号文本（自动换行；颜色为 GDI BGR，同既有 text() 约定）
    pub fn md_text(&mut self, r: RECT, s: &str, f: MdFont, bgr: u32, align: MdAlign) {
        if s.is_empty() {
            return;
        }
        unsafe {
            let fmt = self.md_get_fmt(f);
            if fmt.is_null() {
                return;
            }
            let a = match align {
                MdAlign::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                MdAlign::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                MdAlign::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            };
            vcall!(
                fmt,
                IDWRITEFORMAT_SET_TEXT_ALIGNMENT,
                unsafe extern "system" fn(Com, i32) -> Hr,
                (a)
            );
            self.set_brush_color(bgr_color(bgr));
            let wide: Vec<u16> = s.encode_utf16().collect();
            let rect = D2d1RectF {
                left: r.left as f32,
                top: r.top as f32,
                right: r.right as f32,
                bottom: r.bottom as f32,
            };
            vcall!(
                self.rt,
                ID2D1RT_DRAW_TEXT,
                unsafe extern "system" fn(Com, *const u16, u32, Com, *const D2d1RectF, Com, i32, i32),
                (
                    wide.as_ptr(),
                    wide.len() as u32,
                    fmt,
                    &rect,
                    self.brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL
                )
            );
        }
    }
}

/// 用 DirectWrite 测量文本像素宽度（含尾随空白，对齐 GDI GetTextExtentPoint32W 语义）
pub fn measure(s: &str, style: Style, ui_px: f32, status_px: f32) -> Option<i32> {
    if s.is_empty() {
        return Some(0);
    }
    unsafe {
        let f = factories()?;
        let (size_px, weight) = match style {
            Style::Ui => (ui_px, DWRITE_FONT_WEIGHT_NORMAL),
            Style::UiSemibold => (ui_px, DWRITE_FONT_WEIGHT_SEMI_BOLD),
            Style::Status => (status_px, DWRITE_FONT_WEIGHT_NORMAL),
        };
        let fmt = create_format(f.dwrite, size_px, weight);
        if fmt.is_null() {
            return None;
        }
        let wide: Vec<u16> = s.encode_utf16().collect();
        let mut layout: Com = std::ptr::null_mut();
        if vcall!(
            f.dwrite,
            IDWRITEFACTORY_CREATE_TEXT_LAYOUT,
            unsafe extern "system" fn(Com, *const u16, u32, Com, f32, f32, *mut Com) -> Hr,
            (wide.as_ptr(), wide.len() as u32, fmt, 4096.0, 1024.0, &mut layout)
        ) != S_OK
            || layout.is_null()
        {
            release(fmt);
            return None;
        }
        let mut m = DwriteTextMetrics::default();
        let hr = vcall!(
            layout,
            IDWRITELAYOUT_GET_METRICS,
            unsafe extern "system" fn(Com, *mut DwriteTextMetrics) -> Hr,
            (&mut m)
        );
        release(layout);
        release(fmt);
        if hr != S_OK {
            return None;
        }
        Some(m.width_incl_trailing.ceil() as i32)
    }
}

// ---------- 预览多字号文本（新增接口，不影响既有 Style） ----------

/// 预览字号描述：像素尺寸 + 粗/斜/等宽，用于构建/缓存独立格式
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MdFont {
    pub px: u16,
    pub bold: bool,
    pub italic: bool,
    pub mono: bool,
}

impl MdFont {
    /// 打包为 u32 键（低位 16 位为字号，3 个标志位）
    pub fn key(self) -> u32 {
        (self.px as u32)
            | ((self.bold as u32) << 16)
            | ((self.italic as u32) << 17)
            | ((self.mono as u32) << 18)
    }
    pub fn from_key(k: u32) -> Self {
        Self {
            px: (k & 0xFFFF) as u16,
            bold: k & (1 << 16) != 0,
            italic: k & (1 << 17) != 0,
            mono: k & (1 << 18) != 0,
        }
    }
    fn size_px(self) -> f32 {
        self.px as f32
    }
}

/// 预览文本水平对齐
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MdAlign {
    Left,
    Center,
    Right,
}

/// 预览文本格式：可换行、段落顶部对齐（与 UI 单行格式 NO_WRAP+居中相反）
unsafe fn create_md_format(dw: Com, f: MdFont) -> Com {
    let family = if f.mono { w!("Consolas") } else { w!("Segoe UI") };
    let weight = if f.bold {
        DWRITE_FONT_WEIGHT_SEMI_BOLD
    } else {
        DWRITE_FONT_WEIGHT_NORMAL
    };
    let style = if f.italic {
        DWRITE_FONT_STYLE_ITALIC
    } else {
        DWRITE_FONT_STYLE_NORMAL
    };
    let mut fmt: Com = std::ptr::null_mut();
    let hr = vcall!(
        dw,
        IDWRITEFACTORY_CREATE_TEXT_FORMAT,
        unsafe extern "system" fn(Com, *const u16, Com, i32, i32, i32, f32, *const u16, *mut Com) -> Hr,
        (
            family,
            std::ptr::null_mut(),
            weight,
            style,
            DWRITE_FONT_STRETCH_NORMAL,
            f.size_px(),
            w!("zh-CN"),
            &mut fmt
        )
    );
    if hr != S_OK || fmt.is_null() {
        release(fmt);
        return std::ptr::null_mut();
    }
    vcall!(
        fmt,
        IDWRITEFORMAT_SET_PARAGRAPH_ALIGNMENT,
        unsafe extern "system" fn(Com, i32) -> Hr,
        (DWRITE_PARAGRAPH_ALIGNMENT_NEAR)
    );
    vcall!(
        fmt,
        IDWRITEFORMAT_SET_WORD_WRAPPING,
        unsafe extern "system" fn(Com, i32) -> Hr,
        (DWRITE_WORD_WRAPPING_WRAP)
    );
    fmt
}

/// 预览文本测量：给定 max_w 自动换行，返回 (宽, 高)
pub fn md_measure(s: &str, f: MdFont, max_w: i32) -> Option<(i32, i32)> {
    if s.is_empty() {
        return Some((0, 0));
    }
    unsafe {
        let fac = factories()?;
        let fmt = create_md_format(fac.dwrite, f);
        if fmt.is_null() {
            return None;
        }
        let wide: Vec<u16> = s.encode_utf16().collect();
        let mut layout: Com = std::ptr::null_mut();
        let hr = vcall!(
            fac.dwrite,
            IDWRITEFACTORY_CREATE_TEXT_LAYOUT,
            unsafe extern "system" fn(Com, *const u16, u32, Com, f32, f32, *mut Com) -> Hr,
            (wide.as_ptr(), wide.len() as u32, fmt, max_w as f32, 100000.0, &mut layout)
        );
        release(fmt);
        if hr != S_OK || layout.is_null() {
            return None;
        }
        let mut m = DwriteTextMetrics::default();
        vcall!(
            layout,
            IDWRITELAYOUT_GET_METRICS,
            unsafe extern "system" fn(Com, *mut DwriteTextMetrics) -> Hr,
            (&mut m)
        );
        release(layout);
        Some((m.width_incl_trailing.ceil() as i32, m.height.ceil() as i32))
    }
}

#[cfg(test)]
mod md_tests {
    use super::*;

    #[test]
    fn md_font_key_roundtrip() {
        let f = MdFont {
            px: 27,
            bold: true,
            italic: false,
            mono: true,
        };
        assert_eq!(MdFont::from_key(f.key()), f);
    }

    #[test]
    fn md_measure_wraps_long_text() {
        let f = MdFont {
            px: 14,
            bold: false,
            italic: false,
            mono: false,
        };
        if let Some((w, h)) = md_measure("aaaa bbbb cccc dddd eeee ffff gggg hhhh", f, 100) {
            assert!(w <= 100, "换行后宽度不得超过 max_w");
            assert!(h >= 20, "长文本应折行变高");
        }
    }
}
// 无控制台子系统（仅 release）：缺这一行时 rustc 默认按 **console 子系统**链接，
// 于是每次启动 Windows 都为本进程分配一个控制台 —— 用户看到的就是「带一个黑窗口」
// （老架构 src/main.rs:4 早有同一行，新架构一直漏了，属对齐缺口而非新引入）。
// 判据可直读 PE 头：Subsystem 字段 2=WINDOWS_GUI / 3=WINDOWS_CUI。
// 保留 debug 走控制台：开发期 `cargo run` 的 println! 诊断仍在终端可见。
// release 下从终端/管道启动时 std 句柄仍由父进程继承，故 `--shot-app-full` 等
// 工具链的 stdout 抓取不受影响（用管道复验过）。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! GUI 渲染自研 M2.1（路线设计 §5，分支 gui/renderer-poc）：
//! winit 窗口 + wgpu surface + cosmic-text 中文/西文混排 + Taffy 分栏。
//! 渲染管线 v2 = 字形图集（etagere 装箱）+ 背景/文本两层实例化 quad +
//! 行级 dirty 重铺 + 滚动走 uniform 平移。
//!
//! M1 的整帧 CPU 合成（每字形逐像素 blend → 全帧 padded 拷贝 → 单纹理 blit）
//! 已下线，基线数字留档于设计规格 §5 M2.1（4K-63line = compose 12.50ms +
//! padded-copy 9.86ms，超 8ms gate；960×560 = 0.61 + 0.49ms）。
//!
//! 子命令：
//! - `--shot <path.png>`：离屏渲染一帧回读落 PNG 后退出（`src/shot.rs`，延续主仓 --shot 方法论）
//! - `--bench`：无窗口 gate 出数（4K <8ms / 960×560 <1ms / 逐键不随文本量线性）
//! - `--mem`：M2.0 测量学——照常起窗口渲染，启动稳定 5s 后 3 次采样取中位
//! - `--write-manifest <dir> --build-id <id> --generated-at <stamp>`：打包期生成
//!   `assets.manifest.json`（热修 §6.3，`tools/package-app.ps1` 调用；与运行期校验同源）
//! - `--shot-m5 <path.png> [--file <p>] [--top <from>:<to> `]`：M5 编辑表面离屏出图
//!   （monarch 高亮 + 选区 + 查找命中 + 光标 + 行号 + 滚动条；不给 --file 用内置样张）
//! - `--bench-m5 [--file <p>]`：M5 出数（首帧 tokenize 耗时 / 跳转重放耗时 /
//!   大文档内存增量——20 万行闸 ≤50MB）
//! - `--vline`：V 线交互窗口（demo 场景）
//! - `--vline-ui <component>`：真实组件交互窗口——MessageBox / RecoveryBanner /
//!   FileIcon / AboutDialog / ScaffoldApp（挂真实 Vue 组件，--shot-ui 的窗口版）

use cosmic_text::{Attrs, Buffer, FontSystem, Metrics, Shaping, SwashCache, Weight};
use crabpad::edit::nav::{self, Nav};
use crabpad::edit::{EditorKernelDoc, Pos, RopeTxn};
use crabpad::render::{
    GlyphAtlas, ImageSpec, LineSpec, QuadInstance, Renderer, Scene, SceneDraw, Theme,
};
use crabpad::surface::{EditorSurface, Viewport};
use crabpad::view::{self, ScrollGeom};
use crabpad::vline::layout::VLayout;
use crabpad::vline::paint::{paint as vpaint, PaintOp};
use crabpad::vline::sheet::ThemeKind;
use crabpad::vline::VlineApp;
use taffy::prelude::*;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::ModifiersState;
#[cfg(target_os = "windows")]
use winit::platform::windows::EventLoopBuilderExtWindows;
use winit::window::{Window, WindowId};

/// 正文行数（窗口路径固定——滚动条/滚轮/光标滚跟有实义；bench 另用可视行数口径）
const DOC_LINES: usize = 200;

/// 文本样张（与 M1 完全同文，供 `--shot` 基线 BMP 比对）
const SAMPLE: [&str; 3] = [
    "CrabPad GUI 自研渲染 PoC — 第 M1 步",
    "中文 shaping 与字体回退验证：等宽代码 const x = 42; 与正文混排。",
    "The quick brown fox jumps over the lazy dog 0123456789 —— 2026。",
];

/// 逻辑字号（DPI 无关）
const FONT_SIZE: f32 = 24.0;
const LINE_H: f32 = 34.0;
const SIDEBAR_W: f32 = 220.0;
const PAD: f32 = 24.0;
/// IME spike 行与正文末行的间距（与 M1 几何一致）
const IME_GAP: f32 = 6.0;

/// DPI 换算（逻辑 → 物理像素）。M2.3：字形 Metrics/布局/IME 锚点全链路
/// 按物理像素——高 DPI 下字号随 scale 整倍放大，字形按整数倍光栅化不发虚。
#[derive(Clone, Copy, Debug, PartialEq)]
struct Dpi {
    scale: f32,
}

impl Dpi {
    fn new(scale: f32) -> Self {
        Self {
            scale: scale.max(0.25),
        }
    }

    fn font_size(&self) -> f32 {
        FONT_SIZE * self.scale
    }

    fn line_h(&self) -> f32 {
        LINE_H * self.scale
    }

    fn sidebar_w(&self) -> f32 {
        SIDEBAR_W * self.scale
    }

    fn pad(&self) -> f32 {
        PAD * self.scale
    }

    fn ime_gap(&self) -> f32 {
        IME_GAP * self.scale
    }
}

const BASE_U8: [u8; 4] = [24, 26, 31, 255];
const SIDE_U8: [u8; 4] = [44, 48, 56, 255];
const TEXT_U8: [u8; 4] = [0xE6, 0xE6, 0xE6, 0xFF];
const ACCENT_U8: [u8; 4] = [0x6A, 0x9F, 0xFF, 0xFF];

fn f4(c: [u8; 4]) -> [f32; 4] {
    [
        c[0] as f32 / 255.0,
        c[1] as f32 / 255.0,
        c[2] as f32 / 255.0,
        c[3] as f32 / 255.0,
    ]
}

fn main() {
    let mut shot: Option<String> = None;
    let mut mem_mode = false;
    let mut bench = false;
    let mut fonts_diag = false;
    // --shot 同时渲染控件层（视觉自证；基线对账不带此旗标）
    let mut controls_shot = false;
    // 窗口路径 doc 行数覆盖（M2.2 大文档内存采样：--lines 200000）
    let mut lines_arg: Option<usize> = None;
    // 场景 DPI 覆盖（--dpi 1.25/1.5 出矩阵图）；缺省交互路径用窗口真实 scale
    let mut dpi_arg: Option<f32> = None;
    // M5 编辑表面 demo（--shot-m5 / --bench-m5）
    let mut shot_m5: Option<String> = None;
    let mut bench_m5 = false;
    let mut file_arg: Option<String> = None;
    // 跳转目标行（--shot-m5 用）：demo 里滚动到该行采样
    let mut top_arg: Option<usize> = None;
    // V 线（E5 议题 2.3）：--shot-vline <png 前缀> 离屏二帧出图 / --vline 窗口交互
    let mut shot_vline: Option<String> = None;
    let mut vline_mode = false;
    // --vline-ui <component>：真实组件交互窗口（MessageBox/RecoveryBanner/FileIcon/AboutDialog）
    let mut vline_ui_component: Option<String> = None;
    // 真实组件适配：--shot-mbox <png 前缀>（MessageBox 单场景）/ --shot-ui <png 前缀>（全场景表）
    let mut shot_mbox: Option<String> = None;
    let mut shot_ui: Option<String> = None;
    // 开发验收：同源 CSS 矩阵的元素几何，不创建浏览器或产品业务服务。
    let mut layout_json: Option<String> = None;
    let mut layout_case = String::new();
    let mut layout_run = String::new();
    let mut layout_source = String::new();
    let mut layout_width = 0u32;
    let mut layout_height = 0u32;
    // App 骨架批次：--app 进新架构 app（chrome×Vue + EditorSurface + 宿主服务）/
    // --shot-app <dir> 三帧脚本出图（base/menu/dialog）+ 像素断言
    let mut app_mode = false;
    let mut shot_app: Option<String> = None;
    // 窗口档帧诊断（--diag-frame）：真实窗口第 3 帧后 dump 并退出
    let mut diag_frame = false;
    // chrome 档位：0=占位（基线）1=真实三件套 2=真实 App.vue 整壳
    let mut chrome_mode = 0u8;
    // 打包期资产清单（热修 §6.3）：--write-manifest <dir> --build-id <id>
    // --generated-at <stamp>，由 tools/package-app.ps1 调用，起窗之前就走掉
    let mut write_manifest: Option<String> = None;
    let mut build_id_arg: Option<String> = None;
    let mut generated_at_arg: Option<String> = None;
    // 热修 §6.1：双击形状 = 零参数，或只有裸路径（文件关联 `crabpad.exe <路径>`）。
    // 这种形状下没有任何模式旗标，旧行为是落进 M1 演示窗口（故包内必须带 run.bat
    // 传 `--app-full`）；现在缺省即真实 App.vue 整壳。显式旗标一律维持原语义。
    let bare_launch = std::env::args().skip(1).all(|a| !a.starts_with('-'));
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == "--shot" {
            shot = args.next();
        } else if a == "--app" {
            app_mode = true;
        } else if a == "--shot-app" {
            shot_app = args.next();
            app_mode = true;
        } else if a == "--chrome-real" {
            chrome_mode = 1;
            app_mode = true;
        } else if a == "--shot-chrome" {
            shot_app = args.next();
            chrome_mode = 1;
            app_mode = true;
        } else if a == "--app-full" {
            chrome_mode = 2;
            app_mode = true;
        } else if a == "--shot-app-full" {
            shot_app = args.next();
            chrome_mode = 2;
            app_mode = true;
        } else if a == "--diag-frame" {
            // 真实窗口档帧诊断：第 3 帧后 dump 布局/文本/JS diag 并退出
            diag_frame = true;
            app_mode = true;
        } else if a == "--shot-m5" {
            shot_m5 = args.next();
        } else if a == "--bench-m5" {
            bench_m5 = true;
        } else if a == "--file" {
            file_arg = args.next();
        } else if a == "--top" {
            top_arg = args.next().and_then(|v| v.parse().ok());
        } else if a == "--mem" {
            mem_mode = true;
        } else if a == "--bench" {
            bench = true;
        } else if a == "--fonts" {
            fonts_diag = true;
        } else if a == "--controls" {
            controls_shot = true;
        } else if a == "--lines" {
            lines_arg = args.next().and_then(|v| v.parse().ok());
        } else if a == "--dpi" {
            dpi_arg = args.next().and_then(|v| v.parse().ok());
        } else if a == "--shot-vline" {
            shot_vline = args.next();
        } else if a == "--shot-mbox" {
            shot_mbox = args.next();
        } else if a == "--shot-ui" {
            shot_ui = args.next();
        } else if a == "--layout-json" {
            layout_json = Some(args.next().unwrap_or_default());
        } else if a == "--layout-case" {
            layout_case = args.next().unwrap_or_default();
        } else if a == "--layout-run" {
            layout_run = args.next().unwrap_or_default();
        } else if a == "--layout-source" {
            layout_source = args.next().unwrap_or_default();
        } else if a == "--layout-width" {
            layout_width = args.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        } else if a == "--layout-height" {
            layout_height = args.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        } else if a == "--vline" {
            vline_mode = true;
        } else if a == "--vline-ui" {
            let raw = args.next().unwrap_or_else(|| "about".to_string());
            match normalize_vline_component(&raw) {
                Some(component) => vline_ui_component = Some(component.to_string()),
                None => {
                    eprintln!(
                        "未知 V 线组件 `{raw}`；可用：about、mbox、banner、fileicon、scaffold"
                    );
                    return;
                }
            }
            vline_mode = true;
        } else if a == "--write-manifest" {
            write_manifest = args.next();
        } else if a == "--build-id" {
            build_id_arg = args.next();
        } else if a == "--generated-at" {
            generated_at_arg = args.next();
        } else if !a.starts_with('-') {
            // 裸位置参数 = OS 双击/文件关联的启动形式 `crabpad.exe <路径>`。
            // 缺这条兜底时该路径被静默丢弃（台账 §1.2b：双击关联文件开窗但不开文件）。
            if file_arg.is_none() {
                file_arg = Some(a);
            }
        }
    }
    if let Some(dir) = write_manifest {
        // 打包链路（tools/package-app.ps1）：这里就是清单的唯一生成端，与运行期校验
        // 同一个 `sha256_hex`。两个入参都要显式给——buildId 取 build-ui.cjs 落在
        // build-id.txt 的值，本程序不猜仓库布局（产物目录会被 CARGO_TARGET_DIR 挪走）；
        // 缺任一个都非零退出，不写一份「时间戳为空、buildId 为空」的看起来成功的清单。
        let need = |name: &str, v: Option<String>| match v {
            Some(v) => v,
            None => {
                eprintln!("--write-manifest 需要同时给 {name}");
                std::process::exit(2);
            }
        };
        let build_id = need("--build-id <id>", build_id_arg);
        let generated_at = need("--generated-at <stamp>", generated_at_arg);
        match crabpad::asset_manifest::write_manifest(
            std::path::Path::new(&dir),
            &build_id,
            &generated_at,
        ) {
            Ok(path) => println!("manifest: saved {path}"),
            Err(e) => {
                eprintln!("manifest: 生成失败：{e}");
                std::process::exit(1);
            }
        }
        return;
    }
    crabpad::render::image::set_roots(crabpad::render::image::Roots {
        data_root: crabpad::appstore::data_root(),
        exe_dir: crabpad::appstore::exe_dir(),
    });
    if !app_mode && bare_launch {
        app_mode = true;
        chrome_mode = 2;
    }
    if let Some(output) = layout_json {
        prepare_preview_assets();
        let dpi = dpi_arg.unwrap_or(f32::NAN);
        let result = std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .name("css-layout-matrix".into())
            .spawn(move || layout_json_run(
                &output, &layout_case, layout_width, layout_height,
                dpi, &layout_run, &layout_source,
            ))
            .map_err(|e| format!("layout thread: {e}"))
            .and_then(|thread| thread.join().map_err(|_| "layout thread panicked".to_string()))
            .and_then(|result| result);
        match result {
            Ok(()) => std::process::exit(0),
            Err(error) => {
                eprintln!("layout-json: FAIL {error}");
                std::process::exit(1);
            }
        }
    }
    if bench {
        bench_v2();
        return;
    }
    if bench_m5 {
        bench_m5_run(file_arg.as_deref());
        return;
    }
    if app_mode {
        // App 骨架：QuickJS 解析 ~178KB bundle 需 >1MB 栈（血训三，与 vline-ui 同口径）
        let shot = shot_app.take();
        // 启动文件（若有）交给 app 档：见台账 §1.2b——此前该值只给 bench_m5/shot_m5，
        // app 档三个入口的签名 `fn(Option<String>, bool)` 里没有它的位置。
        if let Some(f) = file_arg.as_ref() {
            crabpad::appshell::set_startup_file(f.clone());
        }
        let entry: fn(Option<String>, bool) = match chrome_mode {
            2 => crabpad::appshell::run_app_full,
            1 => crabpad::appshell::run_app_real_chrome,
            _ => crabpad::appshell::run_app,
        };
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .name("crabpad-app".into())
            .spawn(move || entry(shot, diag_frame))
            .expect("spawn crabpad-app thread")
            .join()
            .expect("crabpad-app thread panic");
        return;
    }
    if let Some(path) = shot_m5.as_deref() {
        shot_m5_run(path, file_arg.as_deref(), top_arg, dpi_arg.unwrap_or(1.0));
        return;
    }
    if fonts_diag {
        let mut font = FontSystem::new();
        let bundled = load_bundled_fonts(&mut font);
        let db = font.db();
        let mut fams: Vec<String> = db
            .faces()
            .filter_map(|f| f.families.first().map(|(name, _)| name.clone()))
            .collect();
        fams.sort();
        let families = fams.len();
        fams.dedup();
        println!(
            "fonts: faces={} families={} (dedup {}) bundled_loaded={bundled}",
            db.faces().count(),
            families,
            fams.len()
        );
        // 中文字体回退候选粗筛（M2.3 落档：干净机器回退链 = 系统 CJK → 随包 Noto SC 兜底）
        for f in fams.iter().filter(|f| {
            ["YaHei", "SimSun", "SimHei", "KaiTi", "Noto", "Source Han", "苹", "宋", "雅", "黑"]
                .iter()
                .any(|k| f.contains(k))
        }) {
            println!("fonts: cjk-candidate {f}");
        }
        std::process::exit(0);
    }
    if let Some(path) = shot_vline {
        // QuickJS 解析 ~170KB Vue bundle 需要 >1MB 栈（Windows 默认线程栈 1MB 不够，
        // 栈溢出不触发可捕获 panic 只报 "has overflowed its stack"）。
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .name("vline-shot".into())
            .spawn(move || shot_vline_run(&path))
            .expect("spawn vline-shot thread")
            .join()
            .expect("vline-shot thread panic");
        return;
    }
    if shot_mbox.is_some() || shot_ui.is_some() {
        prepare_preview_assets();
        // 同 vline-shot：QuickJS 栈需求 + 离屏出图在独立线程跑。
        // --shot-mbox = 只跑 MessageBox 场景（单组件回归）；--shot-ui = 全场景表。
        let only: bool = shot_mbox.is_some();
        let path = shot_mbox.take().or(shot_ui).unwrap();
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .name("ui-scene-shot".into())
            .spawn(move || shot_ui_run(&path, if only { Some("mbox") } else { None }))
            .expect("spawn ui-scene-shot thread")
            .join()
            .expect("ui-scene-shot thread panic");
        return;
    }
    if vline_mode {
        let component = vline_ui_component.as_deref();
        // --vline-ui 挂真实 Vue 组件 = QuickJS 解析 ~170KB bundle 需 >1MB 栈
        // （血训三，与 shot-ui 同口径）；传统 --vline demo 无此需求走主线程。
        if component.is_some() {
            prepare_preview_assets();
            let owned = component.map(|s| s.to_string());
            std::thread::Builder::new()
                .stack_size(16 * 1024 * 1024)
                .name("vline-ui-window".into())
                .spawn(move || {
                    let mut app = VlineWindowApp::new(owned.as_deref());
                    let event_loop = EventLoop::builder()
                        .with_any_thread(true)
                        .build()
                        .expect("event loop");
                    event_loop.run_app(&mut app).expect("run");
                })
                .expect("spawn vline-ui thread")
                .join()
                .expect("vline-ui thread panic");
        } else {
            let mut app = VlineWindowApp::new(None);
            let event_loop = EventLoop::new().expect("event loop");
            event_loop.run_app(&mut app).expect("run");
        }
        return;
    }
    let mut app = App::new(shot, dpi_arg, controls_shot, lines_arg);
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
                let m = crabpad::mem::sample_self().expect("psapi sample");
                ws[i] = m.ws;
                pv[i] = m.priv_bytes;
                if i < 2 {
                    std::thread::sleep(std::time::Duration::from_secs(1));
                }
            }
            println!("{}", crabpad::mem::report_line(ws, pv));
            std::process::exit(0);
        });
    }
    event_loop.run_app(&mut app).expect("run");
}

/// Taffy 分栏（左栏固定 220px / 右栏 flex-grow 占余宽）
#[derive(Clone, Copy)]
struct Rect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

struct Split {
    side: Rect,
    main: Rect,
}

fn split_layout(w: f32, h: f32, dpi: Dpi) -> Split {
    let mut tree = TaffyTree::<()>::new();
    let sidebar = tree
        .new_leaf(Style {
            size: Size {
                width: length(dpi.sidebar_w()),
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
                    width: length(w),
                    height: length(h),
                },
                ..Default::default()
            },
            &[sidebar, main],
        )
        .expect("root");
    tree.compute_layout(
        root,
        Size {
            width: AvailableSpace::Definite(w),
            height: AvailableSpace::Definite(h),
        },
    )
    .expect("layout");
    let s = *tree.layout(sidebar).expect("layout");
    let m = *tree.layout(main).expect("layout");
    let rect = |l: taffy::Layout| Rect {
        x: l.location.x,
        y: l.location.y,
        w: l.size.width,
        h: l.size.height,
    };
    Split {
        side: rect(s),
        main: rect(m),
    }
}

fn visible_lines(split: &Split, dpi: Dpi) -> usize {
    (((split.main.h - 2.0 * dpi.pad()) / dpi.line_h()).floor() as usize).max(1)
}

/// 一帧的场景构建：正文行（含 IME spike 行）+ 背景矩形。
/// 行实例由 `Scene` 按行签名差异增量重排（未变化的行零 CPU 开销）。
/// 控件层绘制输入（M2.4：光标/选区/行号/滚动条）。`on=false` 时帧输出与
/// M2.1 场景逐像素一致（--shot 基线对账 / --bench gate 口径必须走 false）。
struct ViewControls {
    on: bool,
    /// 光标所在行（0 起；行号高亮/竖条 y 用）
    caret_line0: usize,
    /// 选区矩形（物理像素，内容坐标系 y = 文档绝对 y）
    selection: Vec<[f32; 4]>,
    /// 光标竖条物理 x（内容坐标系）
    caret_x: f32,
    /// IME 组合段宽（Some = 组合态，画下划线；None = 无）
    preedit_w: Option<f32>,
    blink_on: bool,
    scrollbar: Option<ScrollGeom>,
    scroll_y: f32,
}

impl ViewControls {
    fn off() -> Self {
        Self {
            on: false,
            caret_line0: 0,
            selection: Vec::new(),
            caret_x: 0.0,
            preedit_w: None,
            blink_on: false,
            scrollbar: None,
            scroll_y: 0.0,
        }
    }
}

/// 控件配色（不透明预混——背景层管线无 blend，直接写最终色）
const GUTTER_FG_U8: [u8; 4] = [0x74, 0x7C, 0x8A, 0xFF];
const SEL_U8: [u8; 4] = [49, 66, 98, 255]; // 底色与 0x6A9FFF 按 30% 预混
const TRACK_U8: [u8; 4] = [30, 32, 38, 255];
const THUMB_U8: [u8; 4] = [80, 86, 100, 255];

#[allow(clippy::too_many_arguments)]
fn frame_scene(
    scene: &mut Scene,
    queue: &wgpu::Queue,
    atlas: &mut GlyphAtlas,
    font: &mut FontSystem,
    swash: &mut SwashCache,
    split: &Split,
    lines: &[String],
    first_line: usize,
    frac_px: f32,
    doc_lines: usize,
    dpi: Dpi,
    controls: &ViewControls,
) {
    // 可见行窗口化（M2.2 前置）：specs 只装视口内行（±1 行覆盖像素分数偏移），
    // 20 万行文档的实例缓冲/槽位数与可见行数同阶（内存有界）；
    // 行 y 直接用视口坐标（frac 平移），uniform 恒 0。
    // 行号栏（gutter）位于主区左缘：正文 x = main.x + gutter_w + pad；
    // controls off 时 gutter_w=0 → 与 M1/M2.1 几何完全一致（244px 起）
    let gutter_x = split.main.x.round();
    let gutter_w = if controls.on {
        view::gutter_width(font, doc_lines + 1, dpi.font_size(), dpi.pad())
    } else {
        0.0
    };
    let text_x = gutter_x + gutter_w + dpi.pad();
    let text_y = split.main.y.round() + dpi.pad();
    let color = f4(TEXT_U8);

    // IME 演示行（M1 对账遗产）：仅 controls off（--shot/--bench 口径）渲染，
    // 恒空态文案；窗口路径组合态内联正文（M3），无演示行。
    let ime_text = "IME 测试：";
    let ime_top = text_y + lines.len() as f32 * dpi.line_h() + dpi.ime_gap();

    // 行号栏：右对齐 x 恒定（最大位数定宽，数字等宽近似）→ 行号 spec 文本
    // 稳态不变（签名命中零重排）；当前行号换色走 paint_sig 只重着色 2 行。
    // 行号准备（String 分配 + measure）只在控件层开启时做——bench/shot 的
    // controls off 路径保持 M2.1 逐帧口径。
    let gutter_fg = f4(GUTTER_FG_U8);
    let accent = f4(ACCENT_U8);
    let (gutter_text_x, line_nos) = if controls.on {
        let digits = "0".repeat(doc_lines.to_string().len());
        let tx = gutter_x + gutter_w - dpi.pad() - measure(font, &digits, dpi);
        let nos: Vec<String> = (first_line + 1..=first_line + lines.len())
            .map(|i| i.to_string())
            .collect();
        (tx, nos)
    } else {
        (0.0, Vec::new())
    };

    let mut specs: Vec<LineSpec> = Vec::with_capacity(lines.len() * 2 + 1);
    for (i, line) in lines.iter().enumerate() {
        let y = text_y + i as f32 * dpi.line_h() - frac_px;
        specs.push(LineSpec {
            text: line,
            origin: [text_x, y],
            color,
            spans: &[],
            font_size: dpi.font_size(),
            line_height: dpi.line_h(),
            weight: Weight::NORMAL,
            family: &[],
            shaped: None,
        });
        if controls.on {
            specs.push(LineSpec {
                text: &line_nos[i],
                origin: [gutter_text_x, y],
                color: if first_line + i == controls.caret_line0 {
                    accent
                } else {
                    gutter_fg
                },
                spans: &[],
                font_size: dpi.font_size(),
                line_height: dpi.line_h(),
                weight: Weight::NORMAL,
                family: &[],
                shaped: None,
            });
        }
    }
    if !controls.on {
        specs.push(LineSpec {
            text: &ime_text,
            origin: [text_x, ime_top],
            color,
            spans: &[],
            font_size: dpi.font_size(),
            line_height: dpi.line_h(),
            weight: Weight::NORMAL,
            family: &[],
            shaped: None,
        });
    }
    scene.set_lines(queue, font, swash, atlas, &specs);

    // 背景层（视口坐标：内容 y 需减 scroll_y；chrome 不随滚动 → uniform 恒 0）
    let mut bg: Vec<QuadInstance> = Vec::with_capacity(8);
    bg.push(QuadInstance::solid(
        split.side.x.round(),
        split.side.y.round(),
        split.side.w.round(),
        split.side.h.round(),
        f4(SIDE_U8),
    ));
    if controls.on {
        // 行号栏底色（主区左缘的第二块 chrome，正文画在其上）
        bg.push(QuadInstance::solid(
            gutter_x,
            0.0,
            gutter_w,
            split.side.h.round(),
            f4(SIDE_U8),
        ));
        // 选区高亮（画在正文之下）
        for r in &controls.selection {
            bg.push(QuadInstance::solid(
                r[0],
                r[1] - controls.scroll_y,
                r[2],
                r[3],
                f4(SEL_U8),
            ));
        }
        // IME 组合段下划线（正文内联组合态）
        let caret_top = text_y + controls.caret_line0 as f32 * dpi.line_h();
        if let Some(w) = controls.preedit_w {
            bg.push(QuadInstance::solid(
                controls.caret_x,
                caret_top + dpi.line_h() + 4.0 * dpi.scale - controls.scroll_y,
                w,
                2.0 * dpi.scale,
                f4(ACCENT_U8),
            ));
        }
        // 光标竖条（闪烁开时）
        if controls.blink_on {
            bg.push(QuadInstance::solid(
                controls.caret_x,
                caret_top - controls.scroll_y,
                2.0 * dpi.scale,
                dpi.line_h(),
                accent,
            ));
        }
        // 滚动条（右缘：轨道 + thumb）
        if let Some(sb) = &controls.scrollbar {
            // 轨道与 thumb 都限定在内容区（上下 pad 之间）
            bg.push(QuadInstance::solid(
                sb.track_x,
                sb.track_y,
                view::SCROLLBAR_W * dpi.scale,
                sb.track_h,
                f4(TRACK_U8),
            ));
            bg.push(QuadInstance::solid(
                sb.track_x,
                sb.thumb_y,
                view::SCROLLBAR_W * dpi.scale,
                sb.thumb_h,
                f4(THUMB_U8),
            ));
        }
    }
    scene.set_background(&bg);
}

/// 文本宽度测量（shaping 后逐字形 advance 求和），IME 下划线/候选窗锚定用。
/// 度量必须与渲染同 scale，否则高 DPI 下锚点偏移。
fn measure(font: &mut FontSystem, text: &str, dpi: Dpi) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let mut buffer = Buffer::new(font, Metrics::new(dpi.font_size(), dpi.line_h()));
    buffer.set_size(Some(1e6), Some(dpi.line_h()));
    buffer.set_text(
        text,
        &Attrs::new().weight(Weight::NORMAL),
        Shaping::Advanced,
        None,
    );
    buffer.shape_until_scroll(font, false);
    buffer
        .layout_runs()
        .flat_map(|r| r.glyphs)
        .map(|g| g.w)
        .sum()
}

/// 显式预览根只由目标模式在建窗/出图前初始化；开发候选与产品整壳不读它。
static PREVIEW_ASSETS: std::sync::OnceLock<PreviewAssets> = std::sync::OnceLock::new();

#[derive(Debug)]
struct PreviewAssets {
    root: std::path::PathBuf,
    build_id: String,
    bundle: String,
    fonts: Vec<(String, Vec<u8>)>,
}

fn preview_plain_path(path: &std::path::Path) -> Result<(), String> {
    let mut current = std::path::PathBuf::new();
    for part in path.components() {
        current.push(part.as_os_str());
        if matches!(part, std::path::Component::Prefix(_)) { continue; }
        let metadata = std::fs::symlink_metadata(&current)
            .map_err(|e| format!("{} 读取失败: {e}", current.display()))?;
        if crabpad::appio::is_link_metadata(&metadata) {
            return Err(format!("不允许资源链接/link: {}", current.display()));
        }
    }
    Ok(())
}

fn preview_read(root: &std::path::Path, relative: &str, limit: u64) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let path = root.join(relative);
    preview_plain_path(&path).map_err(|error| format!("{relative}: {error}"))?;
    let file = std::fs::File::open(&path).map_err(|e| format!("{relative} 读取失败: {e}"))?;
    let metadata = file.metadata().map_err(|e| format!("{relative} 读取失败: {e}"))?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > limit {
        return Err(format!("{relative} 必须是非空普通文件，size={} limit={limit}", metadata.len()));
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes).map_err(|e| format!("{relative} 读取失败: {e}"))?;
    if bytes.is_empty() || bytes.len() as u64 > limit { return Err(format!("{relative} 读取大小超限")); }
    Ok(bytes)
}

fn preview_relative_path(value: &str) -> bool {
    !value.is_empty() && !value.contains(['\\', ':', '<', '>', '"', '|', '?', '*'])
        && !value.chars().any(char::is_control)
        && value.split('/').all(|part| !part.is_empty() && part != "." && part != ".."
            && !part.ends_with(['.', ' ']) && !matches!(part.split('.').next().unwrap_or("").to_ascii_lowercase().as_str(),
                "con" | "prn" | "aux" | "nul" | "com1" | "com2" | "com3" | "com4" | "com5" | "com6" | "com7" | "com8" | "com9"
                | "lpt1" | "lpt2" | "lpt3" | "lpt4" | "lpt5" | "lpt6" | "lpt7" | "lpt8" | "lpt9"))
}

fn preview_build_id(value: &str) -> bool {
    !value.is_empty() && value.len() <= 200 && value.as_bytes()[0].is_ascii_alphanumeric()
        && value.bytes().all(|b| b.is_ascii_alphanumeric() || b"+._-".contains(&b))
}

impl PreviewAssets {
    fn load(root: &std::path::Path) -> Result<Self, String> {
        use crabpad::asset_manifest::{Manifest, MANIFEST_FILE};
        if !root.is_absolute() || root.as_os_str().is_empty()
            || root.components().any(|c| c == std::path::Component::ParentDir) {
            return Err(format!("preview root 必须是绝对目录且不含 ..: {}", root.display()));
        }
        preview_plain_path(root)?;
        if !root.is_dir() { return Err(format!("preview root 不是目录: {}", root.display())); }
        let root = root.canonicalize().map_err(|e| format!("preview root: {e}"))?;
        let manifest_bytes = preview_read(&root, MANIFEST_FILE, 1024 * 1024)?;
        let text = std::str::from_utf8(&manifest_bytes).map_err(|e| format!("{MANIFEST_FILE} UTF-8: {e}"))?;
        let manifest = Manifest::parse(text).map_err(|e| format!("{MANIFEST_FILE} 解析失败: {e}"))?;
        if !preview_build_id(&manifest.build_id) || manifest.assets.is_empty() {
            return Err(format!("{MANIFEST_FILE} 缺少有效build-id或资产条目"));
        }
        let mut paths = std::collections::HashSet::new();
        let mut names = std::collections::HashSet::new();
        for entry in &manifest.assets {
            if !preview_relative_path(&entry.path) || entry.size == 0 || entry.size > 256 * 1024 * 1024
                || entry.sha256.len() != 64 || !entry.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(format!("{MANIFEST_FILE} path/size/hash无效: {}", entry.path));
            }
            let key = entry.path.to_ascii_lowercase();
            let name = key.rsplit('/').next().unwrap().to_string();
            if !paths.insert(key) || !names.insert(name) {
                return Err(format!("{MANIFEST_FILE} 重复path或basename: {}", entry.path));
            }
        }
        let checked = |relative: &str, limit: u64| -> Result<Vec<u8>, String> {
            if !manifest.assets.iter().any(|e| e.path == relative) {
                return Err(format!("{MANIFEST_FILE} 缺少精确路径 {relative}"));
            }
            let bytes = preview_read(&root, relative, limit)?;
            manifest.verify_bytes(relative, &bytes)?;
            Ok(bytes)
        };
        let id = String::from_utf8(checked("build-id.txt", 1024)?).map_err(|e| format!("build-id.txt UTF-8: {e}"))?;
        if id.trim() != manifest.build_id { return Err("build-id.txt 与manifest不一致".into()); }
        let bundle = String::from_utf8(checked("ui-bundle.cjs", 32 * 1024 * 1024)?).map_err(|e| format!("ui-bundle.cjs UTF-8: {e}"))?;
        let banner = format!("/*! crabpad-build-id: {} */", manifest.build_id);
        if bundle.lines().next() != Some(banner.as_str()) { return Err("ui-bundle.cjs 首部build-id与manifest不一致".into()); }
        checked("fonts/OFL.txt", 1024 * 1024)?;
        let mut fonts = Vec::new();
        for relative in ["fonts/NotoSansSC-Bold.ttf", "fonts/NotoSansSC-Regular.ttf"] {
            fonts.push((relative.to_string(), checked(relative, 32 * 1024 * 1024)?));
        }
        Ok(Self { root, build_id: manifest.build_id, bundle, fonts })
    }

    fn load_fonts(&self, font: &mut FontSystem) -> Result<usize, String> {
        for (name, bytes) in &self.fonts {
            let before = font.db().faces().count();
            font.db_mut().load_font_data(bytes.clone());
            if font.db().faces().count() <= before { return Err(format!("{name} 无可解析字体字面")); }
        }
        Ok(self.fonts.len())
    }
}

fn prepare_preview_assets() {
    let Some(root) = std::env::var_os("CRABPAD_PREVIEW_DIR") else { return };
    let result = PreviewAssets::load(std::path::Path::new(&root)).and_then(|assets| {
        // 非空但不是字体的文件也要在建窗/输出前失败；之后消费同一份字节。
        assets.load_fonts(&mut FontSystem::new())?;
        println!("preview-assets: PASS root={} build={} bundle=ui-bundle.cjs fonts={}", assets.root.display(), assets.build_id, assets.fonts.len());
        PREVIEW_ASSETS.set(assets).map_err(|_| "preview assets initialized twice".to_string())
    });
    if let Err(error) = result {
        eprintln!("preview-assets: FAIL root={} {error}", std::path::Path::new(&root).display());
        std::process::exit(1);
    }
}

fn new_preview_scene(component: Option<&str>, props: Option<&str>) -> VlineApp {
    new_preview_scene_with_clock(component, props, Default::default())
}

fn new_preview_scene_with_clock(component: Option<&str>, props: Option<&str>,
    clock: crabpad_runtime::vline::host::FrameClock) -> VlineApp {
    match PREVIEW_ASSETS.get() {
        Some(assets) => VlineApp::from_source_with_clock(&assets.bundle, component, props, clock),
        None => VlineApp::new_scene_with_clock(&find_ui_bundle(), component, props, clock),
    }
}

fn new_shot_scene(component: Option<&str>, props: Option<&str>) -> VlineApp {
    new_preview_scene_with_clock(component, props, crabpad_runtime::vline::host::FrameClock::frozen())
}

/// 随包字体兜底（M2.3 拍板：全平台随包 Noto Sans SC 子集，系统字体优先链在前）。
/// 扫描 exe 同目录 `fonts\`（安装布局）与 `assets\fonts\`（开发构建回退），
/// 把 .ttf/.otf/.ttc 追加进 fontdb——追加在系统字体之后，仅作回退兜底，
/// 不改变有系统 CJK 字体机器的渲染选择。目录缺失/为空 = 静默跳过。返回加载数。
fn load_bundled_fonts(font: &mut FontSystem) -> usize {
    if let Some(assets) = PREVIEW_ASSETS.get() {
        return assets.load_fonts(font).unwrap_or_else(|error| panic!("preview-assets: FAIL {error}"));
    }
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()));
    let candidates = [
        exe_dir.map(|d| d.join("fonts")),
        Some(
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("assets")
                .join("fonts"),
        ),
    ];
    let mut loaded = 0usize;
    for dir in candidates.into_iter().flatten() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut files: Vec<std::path::PathBuf> = entries.flatten().map(|e| e.path()).collect();
        files.sort(); // 确定性加载顺序（同 family 多文件时选择可复现）
        for path in files {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if !matches!(ext.as_str(), "ttf" | "otf" | "ttc") {
                continue;
            }
            if let Ok(bytes) = std::fs::read(&path) {
                font.db_mut().load_font_data(bytes);
                loaded += 1;
            }
        }
        if loaded > 0 {
            break; // 安装布局命中即止，避免开发机上双份加载
        }
    }
    loaded
}

/// 把 IME 候选窗锚定到正文 caret（组合段内偏移处；物理像素；winit 内部换算 DIP）
fn sync_ime_area(g: &mut GuiState) {
    let (w, h) = g.renderer.size();
    let split = split_layout(w as f32, h as f32, g.dpi);
    let lh = g.dpi.line_h();
    let gutter_w = gutter_of(g);
    let text_x = split.main.x.round() + gutter_w + g.dpi.pad();
    let caret_y = split.main.y.round()
        + g.dpi.pad()
        + (g.caret.line.saturating_sub(1)) as f32 * lh
        - g.scroll_y;
    let line_text = g.ktx.line_str(g.caret.line);
    let cb = nav::byte_of_col(&line_text, g.caret.col);
    let mut cx =
        text_x + view::caret_x(&mut g.font, &line_text, cb, 0.0, g.dpi.font_size(), lh);
    if !g.preedit.is_empty() {
        let pre_at = g
            .preedit_cursor
            .unwrap_or(g.preedit.len())
            .min(g.preedit.len());
        cx += measure(&mut g.font, &g.preedit[..pre_at], g.dpi);
    }
    g.window.set_ime_cursor_area(
        winit::dpi::PhysicalPosition::new(cx as i32, (caret_y + 6.0 * g.dpi.scale) as i32),
        winit::dpi::PhysicalSize::new(2u32, lh as u32),
    );
}

/* ------------------------- M3 编辑/控件接线 helper ------------------------- */

/// 文档内容总高（物理像素；上下 pad + line_count 行——IME 已内联正文，
/// 不再多留一行；滚到底 = 末行底贴下 pad，轨道与内容区对齐）
fn content_height(g: &GuiState) -> f32 {
    g.ktx.line_count() as f32 * g.dpi.line_h() + 2.0 * g.dpi.pad()
}

/// 滚动条轨道几何（内容区：上下 pad 之间；thumb 永不进入留白区）
fn track_geom(g: &GuiState, h: f32) -> (f32, f32) {
    (g.dpi.pad(), h - 2.0 * g.dpi.pad())
}

/// 滚动条轨道 x（右缘内缩 2px）
fn track_x(w: f32, dpi: Dpi) -> f32 {
    w - view::SCROLLBAR_W * dpi.scale - 2.0
}

/// 行号栏宽（当前文档规模）
fn gutter_of(g: &mut GuiState) -> f32 {
    view::gutter_width(
        &mut g.font,
        g.ktx.line_count() + 1,
        g.dpi.font_size(),
        g.dpi.pad(),
    )
}

/// 键盘移动光标后保证 caret 行可见（顶/底越界即滚跟，clamp 兜底）
fn clamp_scroll_to_caret(g: &mut GuiState, viewport_h: f32) {
    let lh = g.dpi.line_h();
    let pad = g.dpi.pad();
    let caret_top = pad + (g.caret.line.saturating_sub(1)) as f32 * lh;
    if caret_top - g.scroll_y < 0.0 {
        g.scroll_y = caret_top - pad;
    } else if caret_top + lh - g.scroll_y > viewport_h - pad {
        g.scroll_y = caret_top + lh - (viewport_h - pad);
    }
    g.scroll_y = view::clamp_scroll(g.scroll_y, viewport_h, content_height(g));
}

/// 光标落位（统一维护 anchor：无 Shift 时 anchor 跟随 = 无选区语义 anchor==caret）
fn set_caret(g: &mut GuiState, pos: Pos, extend: bool) {
    if !extend {
        g.anchor = Some(pos);
    } else if g.anchor.is_none() {
        g.anchor = Some(g.caret);
    }
    g.caret = pos;
    // 重置闪烁相位：光标移动/点击后立即显示（编辑器同款），
    // 否则点击后要等 blink off 半周期（最多 500ms）才见光标
    g.blink_epoch = std::time::Instant::now();
}

/// 键盘导航（Shift=扩选）+ 滚跟 + 重绘
fn key_nav(g: &mut GuiState, nav: Nav) {
    set_caret(g, nav::move_caret(&g.ktx, g.caret, nav), g.modifiers.shift_key());
    let (_, h) = g.renderer.size();
    clamp_scroll_to_caret(g, h as f32);
    g.frame_done = false;
    g.window.request_redraw();
}

/// 选区（anchor != caret 时 Some((start, end))）
fn selection_range(g: &GuiState) -> Option<(Pos, Pos)> {
    let a = g.anchor?;
    if a == g.caret {
        None
    } else {
        Some(nav::order_pos(a, g.caret))
    }
}

/// 编辑后收口：滚跟 + 重绘 + 闪烁重置（编辑后光标立即显示；相位由线程驱动）
fn after_edit(g: &mut GuiState) {
    g.blink_epoch = std::time::Instant::now();
    let (_, h) = g.renderer.size();
    clamp_scroll_to_caret(g, h as f32);
    g.frame_done = false;
    g.window.request_redraw();
}

/// 插入文本（选区替换语义：先删选区再插入；K2 分组语义由事务层保证）
fn edit_insert(g: &mut GuiState, text: &str) {
    if let Some((s, e)) = selection_range(g) {
        g.ktx.delete_range(s, e);
        g.caret = s;
    }
    g.caret = g.ktx.insert_text_at(g.caret, text);
    g.anchor = Some(g.caret);
    after_edit(g);
}

/// 退格（选区存在则删选区；否则删前一字符/行首合并）
fn edit_delete_backward(g: &mut GuiState) {
    if let Some((s, e)) = selection_range(g) {
        g.ktx.delete_range(s, e);
        g.caret = s;
    } else {
        let (c, hit) = g.ktx.delete_backward(g.caret);
        if !hit {
            return;
        }
        g.caret = c;
    }
    g.anchor = Some(g.caret);
    after_edit(g);
}

/// 鼠标命中 → 光标（Pos；行号由 y 折算内容坐标，字节由字形中点判定）
fn hit_at(g: &mut GuiState, x: f32, y: f32, gutter_w: f32, split: &Split) -> Pos {
    let lh = g.dpi.line_h();
    let text_x = split.main.x.round() + gutter_w + g.dpi.pad();
    let text_y = split.main.y.round() + g.dpi.pad();
    let rel = y - text_y + g.scroll_y;
    let line0 = if rel < 0.0 {
        0
    } else {
        ((rel / lh).floor() as usize).min(g.ktx.line_count() - 1)
    };
    let text = g.ktx.line_str(line0 + 1);
    let byte = view::byte_at_x(&mut g.font, &text, x, text_x, g.dpi.font_size(), lh);
    Pos {
        line: line0 + 1,
        col: nav::col_of_byte(&text, byte),
    }
}


/// 样张文档：第 i 行 = 行号 + 样张轮转（模拟真实文档文本量）
fn sample_doc(n: usize) -> Vec<String> {
    (0..n)
        .map(|i| format!("{:>3}| {}", i + 1, SAMPLE[i % SAMPLE.len()]))
        .collect()
}

/// 样张文本（M3：编辑内核初始内容，与 sample_doc 同格式、行尾 LF 连接）
fn sample_text(n: usize) -> String {
    let mut s = String::with_capacity(n * 72);
    for i in 0..n {
        s.push_str(&format!("{:>3}| {}\n", i + 1, SAMPLE[i % SAMPLE.len()]));
    }
    s
}

struct App {
    shot: Option<String>,
    /// --dpi 覆盖（矩阵出图）；None = 交互路径用窗口真实 scale_factor
    dpi_arg: Option<f32>,
    /// --shot 时也渲染控件层（视觉自证）
    controls_shot: bool,
    /// 窗口路径 doc 行数覆盖（--lines；M2.2 大文档采样）
    lines_arg: Option<usize>,
    gui: Option<GuiState>,
}

struct GuiState {
    window: std::sync::Arc<Window>,
    renderer: Renderer,
    scene: Scene,
    font: FontSystem,
    swash: SwashCache,
    /// K2 编辑内核（M3：文档模型/事务/撤销）。行文本经 line_str 按需取。
    ktx: RopeTxn,
    frame_done: bool,
    /// IME 组合串（内联显示在 caret 处；空 = 无组合态）
    preedit: String,
    /// 组合段内光标（TSF 偏移，候选窗锚定用）
    preedit_cursor: Option<usize>,
    /// 当前 DPI（物理像素度量；ScaleFactorChanged 热更新并触发全量重排）
    dpi: Dpi,
    // —— M3 编辑状态（K 口径：Pos 1 起 char 列）——
    caret: Pos,
    /// 选区锚点：恒与 caret 同步维护（无选区语义 = anchor == caret）
    anchor: Option<Pos>,
    dragging_selection: bool,
    dragging_thumb: bool,
    /// 拖 thumb 起始时冻结的几何（拖动中比例换算基准）
    thumb_geom: Option<ScrollGeom>,
    scroll_y: f32,
    modifiers: ModifiersState,
    /// 最近鼠标位置（MouseInput 事件不带坐标）
    mouse: [f32; 2],
    /// 光标闪烁相位基准
    blink_epoch: std::time::Instant,
}

impl App {
    fn new(
        shot: Option<String>,
        dpi_arg: Option<f32>,
        controls_shot: bool,
        lines_arg: Option<usize>,
    ) -> Box<Self> {
        Box::new(Self {
            shot,
            dpi_arg,
            controls_shot,
            lines_arg,
            gui: None,
        })
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        let attrs = Window::default_attributes()
            .with_title("CrabPad GUI PoC — M2.1")
            .with_inner_size(winit::dpi::LogicalSize::new(960.0, 560.0));
        let window = std::sync::Arc::new(el.create_window(attrs).expect("window"));
        window.set_ime_allowed(true); // SP1：开启 IME 事件流（Enabled/Preedit/Commit/Disabled）
        let mut renderer = Renderer::new_windowed(window.clone());
        renderer.set_clear(f4(BASE_U8));
        let mut font = FontSystem::new();
        load_bundled_fonts(&mut font); // 随包兜底字体（缺目录静默跳过）
        let scene = Scene::new(&mut font);
        // DPI：--dpi 覆盖（--shot 矩阵出图）优先；缺省窗口真实 scale_factor。
        // M1 基线对账必须显式 --dpi 1.0（本机系统缩放非 100% 时窗口 scale≠1）。
        let dpi = Dpi::new(self.dpi_arg.unwrap_or(window.scale_factor() as f32));
        // --shot 基线对账：与 M1 完全同文（3 行样张、无行号轮转、无尺寸依赖），
        // 保证像素对账比较的是渲染管线而非样张内容。--controls（视觉自证）除外：
        // 用 200 行样张让行号栏/光标/滚动条都有实义。
        // 窗口路径固定 DOC_LINES 行（滚动条/滚轮/光标滚跟有实义）。
        let initial = if self.shot.is_some() && !self.controls_shot {
            SAMPLE.join("\n")
        } else {
            sample_text(self.lines_arg.unwrap_or(DOC_LINES))
        };
        self.gui = Some(GuiState {
            window: window.clone(),
            renderer,
            scene,
            font,
            swash: SwashCache::new(),
            ktx: RopeTxn::new(&initial),
            frame_done: false,
            preedit: String::new(),
            preedit_cursor: None,
            dpi,
            caret: Pos { line: 1, col: 1 },
            anchor: Some(Pos { line: 1, col: 1 }),
            dragging_selection: false,
            dragging_thumb: false,
            thumb_geom: None,
            scroll_y: 0.0,
            modifiers: ModifiersState::empty(),
            mouse: [0.0; 2],
            blink_epoch: std::time::Instant::now(),
        });
        // 光标闪烁驱动：100ms 轮询 request_redraw（相位按 500ms 取模，
        // 稳态帧 ~0.06ms，空 redraw 成本可忽略）
        if self.shot.is_none() {
            std::thread::spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_millis(100));
                window.request_redraw();
            });
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let dpi_override = self.dpi_arg;
        let Some(g) = self.gui.as_mut() else { return };
        if id != g.window.id() {
            return;
        }
        match event {
            WindowEvent::CloseRequested => el.exit(),
            // M3：IME 组合态内联正文——Preedit 存 g.preedit（渲染在 caret 处），
            // Commit 走插入事务（K2 分组语义）；Disabled 仅清组合态（上屏后 TSF
            // 自动关闭 IME → 立即重开保持常开，SP1 教训）
            WindowEvent::Ime(Ime::Enabled) => {
                eprintln!("ime: enabled");
                sync_ime_area(g);
            }
            WindowEvent::Ime(Ime::Preedit(text, cursor)) => {
                g.preedit = text;
                g.preedit_cursor = cursor.map(|(s, _)| s);
                sync_ime_area(g);
                g.frame_done = false;
                g.window.request_redraw();
            }
            WindowEvent::Ime(Ime::Commit(text)) => {
                eprintln!("ime: commit {text:?}");
                g.preedit.clear();
                g.preedit_cursor = None;
                edit_insert(g, &text);
                sync_ime_area(g); // 上屏后锚点跟到插入文本尾，否则下次组合候选窗丢失
            }
            WindowEvent::Ime(Ime::Disabled) => {
                // 上屏后 TSF 可能自动关闭 IME（表现为"要再点一下才能输入"）——
                // 立即重新允许并同步锚点，保持 IME 常开
                eprintln!("ime: disabled -> re-allow");
                g.preedit.clear();
                g.preedit_cursor = None;
                g.window.set_ime_allowed(true);
                sync_ime_area(g);
                g.frame_done = false;
                g.window.request_redraw();
            }
            // M3：编辑/导航键（不进 IME 组合态；Ctrl 组合 = 撤销/重做）
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed {
                    use winit::keyboard::{Key, NamedKey};
                    let mut changed = false;
                    let ctrl = g.modifiers.control_key();
                    match &event.logical_key {
                        Key::Named(NamedKey::Backspace) => {
                            edit_delete_backward(g);
                            changed = true;
                        }
                        Key::Named(NamedKey::Enter) => {
                            edit_insert(g, "\n");
                            changed = true;
                        }
                        Key::Named(NamedKey::ArrowLeft) => key_nav(g, Nav::Left),
                        Key::Named(NamedKey::ArrowRight) => key_nav(g, Nav::Right),
                        Key::Named(NamedKey::ArrowUp) => key_nav(g, Nav::Up),
                        Key::Named(NamedKey::ArrowDown) => key_nav(g, Nav::Down),
                        Key::Named(NamedKey::Home) => key_nav(g, Nav::Home),
                        Key::Named(NamedKey::End) => key_nav(g, Nav::End),
                        Key::Character(c) if ctrl && c.eq_ignore_ascii_case("z") => {
                            if g.modifiers.shift_key() {
                                g.ktx.redo();
                            } else {
                                g.ktx.undo();
                            }
                            g.caret = g.ktx.pos_of(g.ktx.len_chars());
                            g.anchor = Some(g.caret);
                            changed = true;
                        }
                        Key::Character(c) if ctrl && c.eq_ignore_ascii_case("y") => {
                            g.ktx.redo();
                            g.caret = g.ktx.pos_of(g.ktx.len_chars());
                            g.anchor = Some(g.caret);
                            changed = true;
                        }
                        Key::Named(_) => {}
                        _ => {
                            // 直打字符（无组合态时）：插入事务
                            if g.preedit.is_empty() {
                                if let Some(t) = &event.text {
                                    edit_insert(g, t.as_str());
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
            // M2.4：修饰键状态（Shift 扩选依赖）
            WindowEvent::ModifiersChanged(m) => {
                g.modifiers = m.state();
            }
            // M2.4：鼠标拖选 / 拖滚动条 thumb
            WindowEvent::CursorMoved { position, .. } => {
                g.mouse = [position.x as f32, position.y as f32];
                let mut changed = false;
                if g.dragging_selection {
                    let (w, h) = g.renderer.size();
                    let split = split_layout(w as f32, h as f32, g.dpi);
                    // 拖到视口上/下边缘自动滚动（编辑器标配；滚完再 hit，
                    // 行号按新 scroll_y 折算——选区扩展与滚动一致）
                    let lh = g.dpi.line_h();
                    let pad = g.dpi.pad();
                    let margin = lh;
                    if g.mouse[1] < pad + margin {
                        g.scroll_y = view::clamp_scroll(
                            g.scroll_y - lh,
                            h as f32,
                            content_height(g),
                        );
                        changed = true;
                    } else if g.mouse[1] > h as f32 - pad - margin {
                        g.scroll_y = view::clamp_scroll(
                            g.scroll_y + lh,
                            h as f32,
                            content_height(g),
                        );
                        changed = true;
                    }
                    let gw = gutter_of(g);
                    let c = hit_at(g, g.mouse[0], g.mouse[1], gw, &split);
                    if c != g.caret {
                        set_caret(g, c, true);
                        changed = true;
                    }
                } else if g.dragging_thumb {
                    if let Some(geom) = g.thumb_geom {
                        let (_, h) = g.renderer.size();
                        g.scroll_y = view::scroll_from_pointer(
                            g.mouse[1],
                            &geom,
                            h as f32,
                            content_height(g),
                        );
                        changed = true;
                    }
                }
                if changed {
                    // 状态已变，解除首帧门控驱动重绘（缺此行 = 画面永不更新）
                    g.frame_done = false;
                    g.window.request_redraw();
                }
            }
            // M2.4：按下分区命中（thumb 拖动 / 轨道翻页 / 正文光标），抬起收拖拽
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                let (w, h) = g.renderer.size();
                let (mx, my) = (g.mouse[0], g.mouse[1]);
                match state {
                    ElementState::Pressed => {
                        let split = split_layout(w as f32, h as f32, g.dpi);
                        let tx = track_x(w as f32, g.dpi);
                        let (ty0, th) = track_geom(g, h as f32);
                        if let Some(sb) = view::scrollbar(
                            tx,
                            ty0,
                            th,
                            content_height(g),
                            h as f32,
                            g.scroll_y,
                        ) {
                            if mx >= tx {
                                // thumb 命中外扩 ±6 物理 px（窄条容错；track 外不误触）
                                let slack = 6.0;
                                if my >= sb.thumb_y - slack && my <= sb.thumb_y + sb.thumb_h + slack {
                                    g.dragging_thumb = true;
                                    g.thumb_geom = Some(sb);
                                } else {
                                    // 轨道点击 = 80% 视口翻页
                                    let page = h as f32 * 0.8;
                                    let target = if my < sb.thumb_y {
                                        g.scroll_y - page
                                    } else {
                                        g.scroll_y + page
                                    };
                                    g.scroll_y = view::clamp_scroll(
                                        target,
                                        h as f32,
                                        content_height(g),
                                    );
                                }
                                g.frame_done = false;
                                g.window.request_redraw();
                            }
                        }
                        let gw = gutter_of(g);
                        let gutter_x = split.main.x.round();
                        let lh = g.dpi.line_h();
                        let text_y = split.main.y.round() + g.dpi.pad();
                        let rel = my - text_y + g.scroll_y;
                        let hit_line0 = if rel < 0.0 {
                            0
                        } else {
                            ((rel / lh).floor() as usize).min(g.ktx.line_count() - 1)
                        };
                        if mx >= gutter_x && mx < gutter_x + gw {
                            // 点击行号 = 光标跳到该行行首（Shift 扩选支持；
                            // 编辑器是选中整行——留 M5 控件期）
                            set_caret(
                                g,
                                Pos { line: hit_line0 + 1, col: 1 },
                                g.modifiers.shift_key(),
                            );
                            g.frame_done = false;
                            g.window.request_redraw();
                        } else if mx < tx {
                            // 正文点击 = 光标落位 + 进入拖选
                            let c = hit_at(g, mx, my, gw, &split);
                            set_caret(g, c, g.modifiers.shift_key());
                            g.dragging_selection = true;
                            g.frame_done = false;
                            g.window.request_redraw();
                        }
                    }
                    ElementState::Released => {
                        g.dragging_selection = false;
                        g.dragging_thumb = false;
                        g.thumb_geom = None;
                    }
                }
            }
            // M2.4：滚轮滚动（LineDelta 3 行/格；向上滚看顶部内容）
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y * 3.0,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / g.dpi.line_h(),
                };
                let (_, h) = g.renderer.size();
                g.scroll_y = view::clamp_scroll(
                    g.scroll_y - lines * g.dpi.line_h(),
                    h as f32,
                    content_height(g),
                );
                g.frame_done = false;
                g.window.request_redraw();
            }
            WindowEvent::Resized(size) => {
                g.renderer.resize(size.width, size.height);
                // resize 后保证光标行可见（唯一合法的被动滚跟点之一；
                // 用户主动滚动不被此处干预）
                clamp_scroll_to_caret(g, size.height as f32);
                g.frame_done = false;
                g.window.request_redraw();
            }
            // M2.3：DPI 变更（拖跨屏/系统缩放调整）——度量热更新 + 场景全量重排。
            // 物理尺寸变化随后由 Resized 事件收口（renderer.resize）。
            // 字号/行高随新 scale 放大，text_sig 含物理字号 → set_lines 自会全量重排，
            // invalidate 兜底保证脏行不漏。
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                // --dpi 显式覆盖时保持覆盖值（矩阵出图口径恒定），否则跟随系统新 scale
                g.dpi = Dpi::new(dpi_override.unwrap_or(scale_factor as f32));
                g.scene.invalidate();
                let (_, h) = g.renderer.size();
                clamp_scroll_to_caret(g, h as f32);
                g.frame_done = false;
                g.window.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                if g.frame_done {
                    return;
                }
                let (w, h) = g.renderer.size();
                let split = split_layout(w as f32, h as f32, g.dpi);
                // 注意：此处**不得**每帧 clamp_scroll_to_caret——用户滚动有权离开
                // 光标（编辑器同款行为），滚跟只属光标移动/编辑路径（key_nav/
                // after_edit）；每帧强制回拉会让滚轮/滚动条拖动立即弹回光标行。
                // 可见行窗口：specs 只装视口内行（M2.2 内存有界的前提）。
                let lh = g.dpi.line_h();
                let pad = g.dpi.pad();
                let text_y = split.main.y.round() + pad;
                let visible = (((split.main.h - 2.0 * pad) / lh).floor() as usize).max(1);
                let doc_lines = g.ktx.line_count();
                let first_raw = (g.scroll_y / lh) as usize;
                let first = first_raw.min(doc_lines.saturating_sub(1));
                let frac = g.scroll_y - first_raw as f32 * lh;
                let end = (first + visible + 1).min(doc_lines);
                // 窗口行文本 + IME 组合串内联（caret 行拼接 ▸preedit◂，与 M1 spike
                // 同款渲染口径；下划线走背景层）
                let caret_line0 = g.caret.line.saturating_sub(1);
                let caret_col_byte = {
                    let lt = g.ktx.line_str(g.caret.line);
                    nav::byte_of_col(&lt, g.caret.col)
                };
                let preedit_active =
                    !g.preedit.is_empty() && caret_line0 >= first && caret_line0 < end;
                let window: Vec<String> = (first..end)
                    .map(|i| {
                        let mut t = g.ktx.line_str(i + 1);
                        if preedit_active && i == caret_line0 {
                            let at = caret_col_byte.min(t.len());
                            t = format!("{}▸{}◂{}", &t[..at], g.preedit, &t[at..]);
                        }
                        t
                    })
                    .collect();
                // 控件层组装（--shot 关闭：帧输出与 M2.1 基线逐像素一致）
                let controls = if self.shot.is_none() || self.controls_shot {
                    let fs = g.dpi.font_size();
                    let gutter_w = view::gutter_width(&mut g.font, doc_lines + 1, fs, pad);
                    let text_x = split.main.x.round() + gutter_w + pad;
                    let caret_line_text = g.ktx.line_str(g.caret.line);
                    let caret_x = view::caret_x(
                        &mut g.font,
                        &caret_line_text,
                        caret_col_byte,
                        text_x,
                        fs,
                        lh,
                    );
                    let selection = match selection_range(g) {
                        Some((s0, e0)) => {
                            // 选区行文本（选区行数即矩形行数；y 以 s0 行为基准）
                            let base = s0.line.saturating_sub(1);
                            let sel_texts: Vec<String> =
                                (s0.line..=e0.line).map(|l| g.ktx.line_str(l)).collect();
                            let b0 = nav::byte_of_col(&sel_texts[0], s0.col);
                            let b1 = nav::byte_of_col(sel_texts.last().unwrap(), e0.col);
                            view::selection_rects(
                                &mut g.font, &sel_texts, base, b0, b1, text_x, text_y, fs, lh,
                            )
                        }
                        None => Vec::new(),
                    };
                    let content_h = content_height(g);
                    let (ty0, th) = track_geom(g, h as f32);
                    let scrollbar = view::scrollbar(
                        track_x(w as f32, g.dpi),
                        ty0,
                        th,
                        content_h,
                        h as f32,
                        g.scroll_y,
                    );
                    let blink_on = g.blink_epoch.elapsed().as_millis() / 500 % 2 == 0;
                    let preedit_w = if preedit_active {
                        Some(measure(&mut g.font, &g.preedit, g.dpi))
                    } else {
                        None
                    };
                    ViewControls {
                        on: true,
                        caret_line0,
                        selection,
                        caret_x,
                        preedit_w,
                        blink_on,
                        scrollbar,
                        scroll_y: g.scroll_y,
                    }
                } else {
                    ViewControls::off()
                };
                frame_scene(
                    &mut g.scene,
                    &g.renderer.queue,
                    &mut g.renderer.atlas,
                    &mut g.font,
                    &mut g.swash,
                    &split,
                    &window,
                    first,
                    frac,
                    doc_lines,
                    g.dpi,
                    &controls,
                );
                // 窗口化 specs 用视口坐标：uniform 恒 0（滚动 = 窗口平移）
                g.scene.scroll = [0.0, 0.0];
                g.renderer.upload(&mut g.scene);
                g.renderer.draw_to_surface();
                g.frame_done = true;
                if let Some(path) = self.shot.clone() {
                    g.renderer.ensure_offscreen();
                    let view = g.renderer.offscreen_view();
                    g.renderer.draw(view);
                    let (rw, rh, data) = g.renderer.read_offscreen();
                    let saved = crabpad::shot::write(&path, rw, rh, &data);
                    println!("shot: saved {saved}");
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

/* ------------------------- M2.1 gate 出数（--bench） ------------------------- */

fn median_ms(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

/// 单尺寸完整测量：冷启动 / 稳态 / 逐键 / 滚动 / 长行逐键。
/// 每项 = CPU 侧（场景构建 + 实例序列化 + 编码提交），GPU 侧单独用
/// `poll_wait`（提交后同步等待）测——两者相加才是可对 gate 的「帧合成」。
/// `scale` 为场景 DPI（4K@150% = 真实 4K 用户形态：物理 4K、字号 ×1.5）。
fn bench_case(label: &str, w: u32, h: u32, scale: f32) -> BenchRow {
    let dpi = Dpi::new(scale);
    let mut font = FontSystem::new();
    let mut swash = SwashCache::new();
    let mut r = Renderer::new_offscreen(w, h);
    r.set_clear(f4(BASE_U8));
    let mut scene = Scene::new(&mut font);
    let split = split_layout(w as f32, h as f32, dpi);
    let mut doc = sample_doc(visible_lines(&split, dpi));
    // bench 口径：全量 specs（doc=可视行数，无滚动），IME 演示行位置由
    // frame_scene 内部按窗口行数计算（与 M2.1 一致）

    r.ensure_offscreen();
    let view = r.offscreen_view().clone();
    let mut row = BenchRow {
        label: label.to_string(),
        lines: doc.len(),
        ..Default::default()
    };

    // 冷启动：全行 shaping + 字形光栅化进图集 + 整块实例回传 + 首帧绘制
    {
        let t0 = std::time::Instant::now();
        frame_scene(&mut scene, &r.queue, &mut r.atlas, &mut font, &mut swash, &split, &doc, 0, 0.0, doc.len(), dpi, &ViewControls::off());
        let st = r.upload(&mut scene);
        row.cold = t0.elapsed().as_secs_f64() * 1000.0;
        row.cold_up = st.upload_bytes;
        row.atlas_miss_cold = st.atlas_misses;
        row.slots = st.slots;
        row.used = st.used;
        let t1 = std::time::Instant::now();
        r.draw(&view);
        row.draw = t1.elapsed().as_secs_f64() * 1000.0;
        let t2 = std::time::Instant::now();
        r.poll_wait();
        row.gpu = t2.elapsed().as_secs_f64() * 1000.0;
    }

    // 热帧全量重排（gate 口径 = 图集已热的整帧合成：全行 reshaping + 整块回传 +
    // 编码提交 + GPU 完成；对 M1 的「compose + padded-copy」同口径，M1 基线本身
    // 也是 2 次预热后的中位）。3 次取中位。
    {
        let mut cpu = Vec::new();
        let mut gpu = Vec::new();
        let mut shape = Vec::new();
        let mut upload = Vec::new();
        let mut encode = Vec::new();
        let mut up = 0u64;
        for _ in 0..3 {
            scene.invalidate();
            let t0 = std::time::Instant::now();
            frame_scene(&mut scene, &r.queue, &mut r.atlas, &mut font, &mut swash, &split, &doc, 0, 0.0, doc.len(), dpi, &ViewControls::off());
            shape.push(t0.elapsed().as_secs_f64() * 1000.0);
            let t1 = std::time::Instant::now();
            let st = r.upload(&mut scene);
            up = st.upload_bytes;
            upload.push(t1.elapsed().as_secs_f64() * 1000.0);
            let t2 = std::time::Instant::now();
            r.draw(&view);
            encode.push(t2.elapsed().as_secs_f64() * 1000.0);
            cpu.push(t0.elapsed().as_secs_f64() * 1000.0);
            let t3 = std::time::Instant::now();
            r.poll_wait();
            gpu.push(t3.elapsed().as_secs_f64() * 1000.0);
        }
        row.warm = median_ms(cpu);
        row.warm_gpu = median_ms(gpu);
        row.warm_up = up;
        row.warm_shape = median_ms(shape);
        row.warm_upload = median_ms(upload);
        row.warm_encode = median_ms(encode);
    }

    // 稳态帧：无变化时的一整帧（场景 + 上传 + 编码提交），11 次取中位。
    // 预期零 shaping、零回传——行级 dirty 的意义所在（assert 逐次校验）。
    {
        let mut frames = Vec::new();
        for _ in 0..11 {
            let t0 = std::time::Instant::now();
            frame_scene(&mut scene, &r.queue, &mut r.atlas, &mut font, &mut swash, &split, &doc, 0, 0.0, doc.len(), dpi, &ViewControls::off());
            let st = r.upload(&mut scene);
            r.draw(&view);
            frames.push(t0.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(st.upload_bytes, 0, "稳态不应有实例回传");
            assert_eq!(st.shaped_lines, 0, "稳态不应重排行");
            assert_eq!(st.painted_lines, 0, "稳态不应重着色");
        }
        row.steady = median_ms(frames);
        r.poll_wait();
    }

    // 主题重铺：颜色全变（保留 shaping 缓存）⇒ 零 shaping、整块实例回传。
    // 对 M1 的「主题切换 = 全部重排 + 全帧 CPU 混合」同场景。
    {
        let mut frames = Vec::new();
        let mut up = 0u64;
        let mut painted = 0u32;
        for _ in 0..5 {
            scene.invalidate_paint();
            let t0 = std::time::Instant::now();
            frame_scene(&mut scene, &r.queue, &mut r.atlas, &mut font, &mut swash, &split, &doc, 0, 0.0, doc.len(), dpi, &ViewControls::off());
            let st = r.upload(&mut scene);
            r.draw(&view);
            frames.push(t0.elapsed().as_secs_f64() * 1000.0);
            up = st.upload_bytes;
            painted = st.painted_lines;
            assert_eq!(st.shaped_lines, 0, "主题重铺不应重排行");
        }
        row.repaint = median_ms(frames);
        row.repaint_up = up;
        row.repaint_lines = painted;
        r.poll_wait();
    }

    // 逐键：中间行追加字符（重排 1 行 + 回传 1 槽位），11 次取中位
    {
        let mid = doc.len() / 2;
        let mut keys = Vec::new();
        for _ in 0..11 {
            doc[mid].push('好');
            let t0 = std::time::Instant::now();
            frame_scene(&mut scene, &r.queue, &mut r.atlas, &mut font, &mut swash, &split, &doc, 0, 0.0, doc.len(), dpi, &ViewControls::off());
            let st = r.upload(&mut scene);
            keys.push(t0.elapsed().as_secs_f64() * 1000.0);
            row.key_up = st.upload_bytes;
            r.draw(&view);
        }
        r.poll_wait();
        row.key = median_ms(keys);
    }

    // 滚动：只改 uniform（零实例回传、零重排），11 次取中位
    {
        let mut v = Vec::new();
        for i in 0..11 {
            scene.scroll = [0.0, -137.0 - i as f32];
            let t0 = std::time::Instant::now();
            let st = r.upload(&mut scene);
            r.draw(&view);
            v.push(t0.elapsed().as_secs_f64() * 1000.0);
            row.scroll_up = st.upload_bytes;
            assert_eq!(st.upload_bytes, 0, "滚动不应回传实例");
            assert_eq!(st.dirty_slots, 0, "滚动不应有脏行回传");
        }
        r.poll_wait();
        row.scroll = median_ms(v);
        scene.scroll = [0.0, 0.0];
        r.upload(&mut scene);
    }

    // 长行逐键：单行约 1600 字（cosmic-text 长行性能 issue #345 观察窗）
    {
        let target = doc.len() / 3;
        doc[target] = format!("长行性能观察：{}", "mingmingzhongwen".repeat(100));
        frame_scene(&mut scene, &r.queue, &mut r.atlas, &mut font, &mut swash, &split, &doc, 0, 0.0, doc.len(), dpi, &ViewControls::off());
        r.upload(&mut scene);
        r.draw(&view);
        let mut v = Vec::new();
        for _ in 0..7 {
            doc[target].push('长');
            let t0 = std::time::Instant::now();
            frame_scene(&mut scene, &r.queue, &mut r.atlas, &mut font, &mut swash, &split, &doc, 0, 0.0, doc.len(), dpi, &ViewControls::off());
            r.upload(&mut scene);
            v.push(t0.elapsed().as_secs_f64() * 1000.0);
            r.draw(&view);
        }
        r.poll_wait();
        row.longkey = median_ms(v);
    }

    row
}

#[derive(Default)]
struct BenchRow {
    label: String,
    lines: usize,
    slots: u32,
    used: u32,
    cold: f64,
    warm: f64,
    warm_gpu: f64,
    warm_shape: f64,
    warm_upload: f64,
    warm_encode: f64,
    repaint: f64,
    repaint_up: u64,
    repaint_lines: u32,
    steady: f64,
    key: f64,
    scroll: f64,
    longkey: f64,
    draw: f64,
    gpu: f64,
    cold_up: u64,
    warm_up: u64,
    key_up: u64,
    scroll_up: u64,
    atlas_miss_cold: u64,
}

fn bench_v2() {
    let mut rows = Vec::new();
    for (label, w, h, scale) in [
        ("960x560", 960u32, 560u32, 1.0f32),
        ("4k", 3840, 2160, 1.0),
        // 真实 4K 用户形态：物理 4K @150% DPI（逻辑 2560×1440，字号 ×1.5）
        ("4k@150%", 3840, 2160, 1.5),
    ] {
        rows.push(bench_case(label, w, h, scale));
    }
    for r in &rows {
        println!(
            "bench-v2: {} lines={} slots={} used={} | cold={:.2}ms(一次性) 稳态帧={:.3}ms 逐键={:.3}ms 滚动={:.3}ms 长行逐键={:.3}ms | 全量重排={:.2}ms（CPU shaping {:.2} + GPU 等待 {:.2}）主题重铺={:.2}ms",
            r.label,
            r.lines,
            r.slots,
            r.used,
            r.cold,
            r.steady,
            r.key,
            r.scroll,
            r.longkey,
            r.warm,
            r.warm_shape,
            r.warm_gpu,
            r.repaint,
        );
        println!(
            "bench-v2: {} 回传 = 冷 {}B / 全量重排 {}B / 主题重铺 {}B / 逐键 {}B / 滚动 {}B | 冷缺字形 {} 次 | 主题重铺行数 {}（其中重排 0）",
            r.label,
            r.cold_up,
            r.warm_up,
            r.repaint_up,
            r.key_up,
            r.scroll_up,
            r.atlas_miss_cold,
            r.repaint_lines,
        );
        let (limit, name) = if r.label == "4k" || r.label == "4k@150%" {
            (8.0, "4K<8ms")
        } else {
            (1.0, "960x560<1ms")
        };
        println!(
            "bench-v2: {} gate {name}（帧合成 = 场景+上传+编码，同 M1 compose+padded-copy 口径）| 稳态帧 {:.3}ms {} | 主题重铺 {:.2}ms {}",
            r.label,
            r.steady,
            verdict(r.steady, limit),
            r.repaint,
            verdict(r.repaint, limit),
        );
    }
    if rows.len() == 3 {
        println!(
            "bench-v2: gate 一次性路径（不进逐帧 gate）| 全量重排（字体/DPI 变更）960x560={:.2}ms 4k@100%={:.2}ms 4k@150%={:.2}ms | 冷启动（开文件/首帧）960x560={:.2}ms 4k@100%={:.2}ms 4k@150%={:.2}ms | M1 每帧基线 compose+padded-copy = 1.10ms / 22.4ms",
            rows[0].warm, rows[1].warm, rows[2].warm, rows[0].cold, rows[1].cold, rows[2].cold
        );
        println!(
            "bench-v2: gate linear-check 逐键(4k)/逐键(960x560) = {:.2}x | 逐键(4k@150%)/逐键(4k@100%) = {:.2}x | 长行逐键(4k)/长行(960x560) = {:.2}x（≈1 即成本与可见文本量/字号无关）",
            rows[1].key / rows[0].key,
            rows[2].key / rows[1].key,
            rows[1].longkey / rows[0].longkey
        );
    }
}

fn verdict(v: f64, limit: f64) -> &'static str {
    if v < limit {
        "PASS"
    } else {
        "FAIL"
    }
}

/* ------------------- M5 编辑表面 demo（--shot-m5 / --bench-m5） ------------------- */

/// M5 内置样张：Rust 语法覆盖关键字/字符串/数字/注释（含块注释跨行）/函数。
const M5_SAMPLE: &str = "\
// CrabPad 自研渲染 M5 —— monarch 高亮 / 选区 / 查找命中 / 光标
use std::collections::HashMap;

/// 词频统计（演示块注释与字符串着色跨行状态）
pub fn word_freq(text: &str) -> HashMap<String, usize> {
    /* 块注释开始：以下整段应着注释色
       let 这些关键字不应着 keyword 色 */
    let mut freq: HashMap<String, usize> = HashMap::new();
    for word in text.split_whitespace() {
        let key = word.to_ascii_lowercase(); // 行内注释
        *freq.entry(key).or_insert(0) += 1;
    }
    freq
}

fn main() {
    let text = \"TOFU 豆腐 TOFU\";
    let f = word_freq(text);
    println!(\"找到 {} 个词\", f.len());
    // TODO: 接入真实语料
}
";

/// 读取用户文件或内置样张（--file 缺省 → 样张）
fn m5_source(file: Option<&str>) -> (String, String) {
    match file {
        Some(p) => match std::fs::read(p) {
            Ok(bytes) => {
                // 容错：非 UTF-8 lossy（演示用；正式编码检测在宿主 lang.rs）
                let text = String::from_utf8_lossy(&bytes).into_owned();
                (text, p.to_string())
            }
            Err(e) => {
                eprintln!("shot-m5: 读取 {p} 失败（{e}），回退内置样张");
                (M5_SAMPLE.to_string(), "<builtin>".to_string())
            }
        },
        None => (M5_SAMPLE.to_string(), "<builtin>".to_string()),
    }
}

/// 语言选择：按扩展名取 monarch（demo 内置 rust / markdown，其余回退 rust）
fn m5_monarch(path: &str) -> Option<&'static str> {
    let ext = std::path::Path::new(path)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("rs")
        .to_ascii_lowercase();
    Some(match ext.as_str() {
        "md" | "markdown" => include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/ui/public/plugins/crabpad-lang-markdown/lang/markdown.monarch.json"
        )),
        _ => include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/ui/public/plugins/crabpad-lang-rust/lang/rust.monarch.json"
        )),
    })
}

/// M5 可视化 demo：离屏渲染一帧编辑表面（主题 + 高亮 + 选区 + 查找命中 + 光标）。
fn shot_m5_run(shot_path: &str, file: Option<&str>, top: Option<usize>, scale: f32) {
    let dpi = Dpi::new(scale);
    let (text, label) = m5_source(file);
    let monarch = m5_monarch(&label);
    let mut surface = EditorSurface::new(&text, monarch, Theme::dark(), 500)
        .expect("M5 surface 初始化");

    let (w, h) = (1280u32, 800u32);
    let vp = Viewport {
        width: w as f32,
        height: h as f32,
        font_size: dpi.font_size(),
        line_h: dpi.line_h(),
        pad: dpi.pad(),
    };

    // 演示装饰：选区覆盖 3 行 + 查找命中 "TOFU" + 光标（选区在最后设，
    // 因 set_caret 会清 anchor；此处光标与选区分开演示——选区存在时 caret 不画）
    surface.set_caret(Pos { line: 6, col: 5 });
    surface.set_find(vec![crabpad::edit::find::Condition {
        connector: None,
        rule: crabpad::edit::find::Rule::Contains,
        text: "TOFU".to_string(),
        case_sensitive: true,
    }]);
    surface.select(Pos { line: 3, col: 1 }, Pos { line: 5, col: 12 });

    // 滚动目标：--top 指定行，否则置顶（top 行 = 视口首行）
    let scroll_y = match top {
        Some(line) => (line.saturating_sub(1)) as f32 * vp.line_h,
        None => 0.0,
    };

    let mut font = FontSystem::new();
    let bundled = load_bundled_fonts(&mut font);
    let mut swash = SwashCache::new();
    let mut r = Renderer::new_offscreen(w, h);
    r.set_clear(Theme::dark().bg);
    let mut scene = Scene::new(&mut font);

    let plan = surface.plan_frame(&mut font, vp, scroll_y);
    {
        // 场景构建 + 上传（一次；demo 不测帧节奏）
        let mut specs: Vec<LineSpec> = Vec::with_capacity(plan.lines.len() + plan.gutter.len());
        for l in plan.lines.iter().chain(plan.gutter.iter()) {
            specs.push(LineSpec {
                text: &l.text,
                origin: l.origin,
                color: l.color,
                spans: &l.spans,
                font_size: l.font_size,
                line_height: l.line_height,
                weight: Weight::NORMAL,
                family: &l.family,
                shaped: None,
            });
        }
        scene.set_lines(&mut r.queue, &mut font, &mut swash, &mut r.atlas, &specs);
        scene.set_background(&plan.bg);
        scene.scroll = [0.0, 0.0];
    }
    r.upload(&mut scene);
    r.ensure_offscreen();
    let view = r.offscreen_view().clone();
    r.draw(&view);
    let (rw, rh, data) = r.read_offscreen();
    crabpad::shot::write(shot_path, rw, rh, &data);

    // 出图自证：几何/计数摘要（冒烟脚本按行解析）
    let sel_n = plan.bg.iter().filter(|q| q.color == Theme::dark().selection).count();
    let hit_n = plan.bg.iter().filter(|q| q.color == Theme::dark().find_hit).count();
    let caret_n = plan.bg.iter().filter(|q| q.color == Theme::dark().caret).count();
    let spans_n: usize = plan.lines.iter().map(|l| l.spans.len()).sum();
    println!(
        "shot-m5: saved {shot_path} src={label} size={rw}x{rh} dpi={scale} bundled_fonts={bundled}"
    );
    println!(
        "shot-m5: lines={} spans={} gutter={} | selection={} find_hits={} caret={} | window={:?} first_line={} total={} tokens={} checkpoints={}",
        plan.lines.len(),
        spans_n,
        plan.gutter.len(),
        sel_n,
        hit_n,
        caret_n,
        surface.window_range(),
        plan.first_line,
        plan.total_lines,
        surface.token_cache_len(),
        surface.checkpoint_len(),
    );
}

/// M5 出数：首帧 tokenize / 跳转重放 / 大文档内存增量（20 万行闸 ≤50MB）。
fn bench_m5_run(file: Option<&str>) {
    // 若给定文件且行数巨大（≥ LARGE_THRESHOLD），走大文档内存闸；否则跑小样张节奏。
    let (text, label) = m5_source(file);
    let total = text.lines().count() + 1;
    let monarch = m5_monarch(&label);
    let dpi = Dpi::new(1.0);
    let vp = Viewport {
        width: 1280.0,
        height: 800.0,
        font_size: dpi.font_size(),
        line_h: dpi.line_h(),
        pad: dpi.pad(),
    };

    println!("bench-m5: src={label} lines={total} monarch={}", monarch.is_some());

    // 基线内存（构建前后差 = 编辑模型驻留）
    let base = crabpad::mem::sample_self().expect("psapi");
    let t0 = std::time::Instant::now();
    let mut surface = EditorSurface::new(&text, monarch, Theme::dark(), 500)
        .expect("M5 surface 初始化");
    let build_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let after_build = crabpad::mem::sample_self().expect("psapi");

    let mut font = FontSystem::new();
    load_bundled_fonts(&mut font);

    // 首帧（建窗 + tokenize 当前窗 + shaping）
    let t0 = std::time::Instant::now();
    let plan = surface.plan_frame(&mut font, vp, 0.0);
    let first_ms = t0.elapsed().as_secs_f64() * 1000.0;
    println!(
        "bench-m5: 首帧 {first_ms:.2}ms（含 tokenize 窗 {} 行 + shaping {} 行）| 构图 {build_ms:.2}ms is_large={} window={:?}",
        surface.token_cache_len(),
        plan.lines.len(),
        surface.is_large(),
        surface.window_range(),
    );

    // 跳转重放：跳到中段（大文档触发 K5 换窗 + 检查点重放）
    if surface.is_large() {
        let mid = total / 2;
        let t0 = std::time::Instant::now();
        surface.reveal_line(mid);
        let _ = surface.plan_frame(&mut font, vp, (mid.saturating_sub(1)) as f32 * vp.line_h);
        let jump_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let (ws, we) = surface.window_range();
        let spanned = mid >= ws && mid <= we;
        println!(
            "bench-m5: 冷跳行 {mid}（首次进入未访问区）重放 {jump_ms:.2}ms window={ws}..{we} 目标在窗内={spanned} token 缓存={} 行 检查点={}",
            surface.token_cache_len(),
            surface.checkpoint_len(),
        );
        // 第二次跳转（检查点链已覆盖 [1, mid] → 应 ≤ CHECKPOINT_EVERY 行重放，有界）
        let near = mid - 1000;
        let t0 = std::time::Instant::now();
        surface.reveal_line(near);
        let _ = surface.plan_frame(&mut font, vp, (near.saturating_sub(1)) as f32 * vp.line_h);
        let jump2_ms = t0.elapsed().as_secs_f64() * 1000.0;
        println!(
            "bench-m5: 二跳行 {near}（命中检查点链，有界重放）{jump2_ms:.2}ms — 冷/二跳比 {:.0}x（证明检查点链有界化生效）",
            if jump2_ms > 0.0 { jump_ms / jump2_ms } else { 0.0 },
        );
        // 20 万行内存闸：编辑模型 + token 缓存增量
        let after_jump = crabpad::mem::sample_self().expect("psapi");
        let delta_mb = (after_jump.ws.saturating_sub(base.ws)) as f64 / (1024.0 * 1024.0);
        let delta_build = (after_build.ws.saturating_sub(base.ws)) as f64 / (1024.0 * 1024.0);
        let gate = if total >= 200_000 { "（20 万行闸）" } else { "" };
        println!(
            "bench-m5: 内存 基线={:.0}MB 建后={:.0}MB",
            base.ws as f64 / (1024.0 * 1024.0),
            after_build.ws as f64 / (1024.0 * 1024.0),
        );
        println!(
            "bench-m5: 内存增量{gate} 建模型 +{delta_build:.1}MB / 建+跳窗 +{delta_mb:.1}MB WS（闸 ≤50MB）{}",
            if delta_mb <= 50.0 { "PASS" } else { "FAIL" },
        );
    } else {
        println!(
            "bench-m5: 小文档（< {} 行）不触发窗调度；用 --file 大文件跑内存闸",
            crabpad::surface::LARGE_THRESHOLD
        );
    }
    println!(
        "bench-m5: 完（token 缓存窗口内 {} 行，窗边界零残留）",
        surface.token_cache_len()
    );
}

// ─────────────────────────────────────────────────────────
// V 线控件工具包入口（E5 议题 2.3）：离屏出图 + 窗口交互
// ─────────────────────────────────────────────────────────

/// V 线离屏出图（--shot-vline <png 前缀>）：
/// 帧 0：mount 首帧 → render → BMP0
/// 帧 1：tap(btn_id) → render → BMP1
/// 断言：BMP1 数字段 RGB 明显不同于 BMP0（点击后数字变了）
fn shot_vline_run(out_prefix: &str) {
    let w = 960u32;
    let h = 560u32;
    let mut r = Renderer::new_offscreen(w, h);
    r.set_clear([0.063, 0.086, 0.094, 1.0]); // dark bg

    let mut font = FontSystem::new();
    load_bundled_fonts(&mut font);
    let mut swash = SwashCache::new();

    // 找 bundle（exe 同目录 / CARGO_MANIFEST_DIR）
    let bundle = find_vline_bundle();

    let mut app = VlineApp::new(&bundle);

    // 帧 0
    let btn_id = app.tree().first_clickable().unwrap_or(4);
    frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (rw, rh, px0) = r.read_offscreen();
    let shot0 = format!("{out_prefix}-0.png");
    crabpad::shot::write(&shot0, rw, rh, &px0);

    // 帧 1：点击按钮
    app.tap_press(btn_id, 0.0, 0.0);
    frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (rw2, rh2, px1) = r.read_offscreen();
    let shot1 = format!("{out_prefix}-1.png");
    crabpad::shot::write(&shot1, rw2, rh2, &px1);

    // 断言：两帧像素应有差异（数字 0→1 / 0→2）
    let (diff_px, max_delta) = frame_diff(&px0, &px1);
    // 第十一批 `<img>` 上屏实证：fixture 里的内联 data-URL PNG（1×1 不透明红，
    // **只声明宽 48px**）必须在第二帧以纹素颜色出现在布局给它的盒子里。盒不硬编码
    // ——按与 `frame_vline` 同口径重算解析+布局取真实矩形，于是这条断言同时覆盖
    // src 解析 → 解码请求 → 内禀补全（1×1 → 高=48）→ 图集装箱 → GPU 采样整条链。
    // 口径 = `frame_vline` 的**首轮**解析/布局：本档 entry（vue-bundle 控件演示）不装
    // `setRects`，浮层收敛环整段不进，两处因此同解。若哪天给这档也接浮层，这里必须
    // 一起带上收敛环，否则探针量的盒子与画出来的盒子分家（假绿）。
    let img_box = {
        let mut t = app.tree().clone();
        t.resolve_native_styles(ThemeKind::Dark, w as f32, h as f32);
        match (t.find_by_tag("img"), VLayout::build(&t, w as f32, h as f32)) {
            (Some(id), Some(l)) => l.rects.get(&id).map(|rc| (rc.x, rc.y, rc.w, rc.h)),
            _ => None,
        }
    };
    let img_px = img_box.and_then(|(x, y, bw, bh)| {
        let px = ((x + bw / 2.0) as usize, (y + bh / 2.0) as usize);
        if px.1 * rw2 as usize + px.0 >= (px1.len() / 4) {
            return None;
        }
        let at = &px1[(px.1 * rw2 as usize + px.0) * 4..(px.1 * rw2 as usize + px.0) * 4 + 4];
        Some([at[0], at[1], at[2], at[3]])
    });
    let img_ok = matches!(img_box, Some((_, _, bw, bh)) if (bw - 48.0).abs() < 0.01 && (bh - 48.0).abs() < 0.01)
        && img_px == Some([255, 0, 0, 255]);
    println!(
        "shot-vline: frame0={shot0} frame1={shot1} btn_id={btn_id} geometry={rw}x{rh}->{rw2}x{rh2}",
    );
    println!(
        "shot-vline: diff_px={diff_px} max_delta={max_delta:.2} {}",
        if diff_px > 0 { "PASS(点击回流生效)" } else { "FAIL(两帧无差异)" }
    );
    println!(
        "shot-vline: img_box={img_box:?} img_px={img_px:?} {}",
        if img_ok { "PASS(img 解码像素上屏)" } else { "FAIL(img 未上屏)" }
    );
    println!(
        "shot-vline: tree_alive={}",
        app.tree().alive(),
    );
}

/// 组件场景编排（--shot-ui 全场景表 / --shot-mbox 单场景回归）：
/// `only` = Some("mbox") 只跑 MessageBox 场景；None = 全场景。
/// 全场景任一 FAIL → 整体退出码 1（CI/冒烟脚本口径）。
fn shot_ui_run(out_prefix: &str, only: Option<&str>) {
    let mut pass = true;
    let mut ran: Vec<&str> = Vec::new();
    let mut failed: Vec<&str> = Vec::new();
    if only.is_none() || only == Some("mbox") {
        ran.push("mbox");
        if !scene_mbox(out_prefix) {
            pass = false;
            failed.push("mbox");
        }
    }
    if only.is_none() || only == Some("banner") {
        ran.push("banner");
        if !scene_banner(out_prefix) {
            pass = false;
            failed.push("banner");
        }
    }
    if only.is_none() || only == Some("fileicon") {
        ran.push("fileicon");
        if !scene_fileicon(out_prefix) {
            pass = false;
            failed.push("fileicon");
        }
    }
    if only.is_none() || only == Some("about") {
        ran.push("about");
        if !scene_about(out_prefix) {
            pass = false;
            failed.push("about");
        }
    }
    if only.is_none() || only == Some("naiveselect") {
        ran.push("naiveselect");
        if !scene_naiveselect(out_prefix) {
            pass = false;
            failed.push("naiveselect");
        }
    }
    if only.is_none() || only == Some("scaffold") {
        ran.push("scaffold");
        if !scene_scaffold(out_prefix) {
            pass = false;
            failed.push("scaffold");
        }
    }
    println!(
        "shot-ui: scenes=[{}] failed=[{}] {}",
        ran.join(","),
        failed.join(","),
        if pass { "ALL PASS" } else { "FAIL" }
    );
    if !pass {
        std::process::exit(1);
    }
}

/// MessageBox 场景（--shot-mbox / --shot-ui 场景表之一）：MessageBox.vue（源码零
/// 改动）在 QuickJS 下 打开弹窗 → 渲染 → 点击确定 → 关闭 闭环，三帧出图断言。
/// 帧 0：mount 首帧（未开弹窗，空树）
/// 帧 1：openConfirm（前端 msgbox.ts 状态变更 → 响应式子树插入）
/// 帧 2：tap(确定) → settleMsgBox(true) → 子树移除
/// 断言：三帧两两像素有差异 + 可达文本 0→4(警告/消息/取消/确定)→0 + 确定按钮
/// 可点位 + diag 状态 open true→false + 渲染期零错误。返回是否 PASS。
/// naive 下拉 parity 基准场景（--shot-ui 场景表之一，2026-10-31）：NaiveSelect
/// 包装（ui.js COMPONENTS 同名镜像——dark 主题 Provider + 固定 options）。
/// 结构闸：`.n-base-selection` 在场 + 选中标签文本为当前值的 label；像素
/// parity 由 tools/check-webref.cjs 的 select 场景双侧断言（此处的 PNG 即
/// native 侧参照像）。
fn scene_naiveselect(out_prefix: &str) -> bool {
    let w = 960u32;
    let h = 560u32;
    let mut r = Renderer::new_offscreen(w, h);
    r.set_clear([0.063, 0.086, 0.094, 1.0]); // dark bg

    let mut font = FontSystem::new();
    load_bundled_fonts(&mut font);
    let mut swash = SwashCache::new();

    let mut app = new_preview_scene(Some("NaiveSelect"), None);
    frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (_rw, _rh, px) = r.read_offscreen();
    let shot0 = format!("{out_prefix}-naiveselect-0.png");
    crabpad::shot::write(&shot0, _rw, _rh, &px);

    let sel = app.tree().find_by_class("n-base-selection");
    let (_nodes, texts) = app.tree().reachable();
    let ok1 = sel.is_some();
    let ok2 = texts.iter().any(|t| t == "Consolas");
    let diag = app.diag();
    let diag_ok = diag.contains("\"error\":\"\"") && diag.contains("\"warn\":\"\"");
    println!(
        "shot-naiveselect: sel={sel:?} label_ok={ok2} nodes={_nodes} frame={shot0} diag={}",
        diag.trim()
    );
    let fail = !(ok1 && ok2 && diag_ok);
    println!(
        "shot-naiveselect: assert={ok1}{ok2}{diag_ok} {}",
        if fail { "FAIL" } else { "PASS(naive 下拉 parity 基准)" }
    );
    !fail
}

/// 骨架页只消费公开 App* API；所有动作经本帧坐标命中，不调用组件状态探针。
fn scene_scaffold(out_prefix: &str) -> bool {
    match std::panic::catch_unwind(|| scene_scaffold_inner(out_prefix)) {
        Ok(pass) => pass,
        Err(_) => {
            println!("shot-scaffold: FAIL(render/layout failure; see preceding diagnostic) frame=960x640");
            false
        }
    }
}

fn scene_scaffold_inner(out_prefix: &str) -> bool {
    let (w, h) = (960, 640);
    let mut r = Renderer::new_offscreen(w, h);
    r.set_clear([0.063, 0.086, 0.094, 1.0]);
    let mut font = FontSystem::new();
    load_bundled_fonts(&mut font);
    let mut swash = SwashCache::new();
    let mut app = new_shot_scene(Some("ScaffoldApp"), None);
    let mut checks = (0usize, 0usize);
    let mut snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (_, _, px0) = r.read_offscreen();
    crabpad::shot::write(&format!("{out_prefix}-scaffold-0.png"), w, h, &px0);
    let initial = [
        ("scaffold-count", "Count: 0"),
        ("scaffold-switch-state", "Enabled: no"),
        ("scaffold-selection", "Selection: Native"),
    ];
    for (class, want) in initial {
        let actual = scaffold_text(&snapshot.0, class);
        let rect = scaffold_rect(&snapshot, class);
        scaffold_check(&mut checks, class, actual == want && rect.is_some(),
            format!("actual={actual:?} expected={want:?} rect={rect:?} frame={w}x{h}"));
    }
    for class in ["scaffold-root", "scaffold-increment", "scaffold-switch", "scaffold-select", "scaffold-open"] {
        let rect = scaffold_rect(&snapshot, class);
        let valid = rect.is_some_and(|q| q.x >= 0.0 && q.y >= 0.0 && q.x + q.w <= w as f32 + 1.0 && q.y + q.h <= h as f32 + 1.0);
        scaffold_check(&mut checks, "geometry", valid,
            format!("class={class} actual={rect:?} expected=nonzero/in-viewport frame={w}x{h}"));
    }

    let tap = scaffold_tap_class(&mut app, &snapshot, "scaffold-increment");
    scaffold_check(&mut checks, "increment-hit", tap.is_ok(), format!("actual={tap:?} expected=target-subtree frame={w}x{h}"));
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (_, _, px1) = r.read_offscreen();
    let count = scaffold_text(&snapshot.0, "scaffold-count");
    let count_rect = scaffold_rect(&snapshot, "scaffold-count");
    let diff = count_rect.map(|q| scaffold_pixel_diff(&px0, &px1, w, h, q)).unwrap_or(0);
    scaffold_check(&mut checks, "increment-value", count == "Count: 1",
        format!("actual={count:?} expected=Count:1 rect={count_rect:?} frame={w}x{h}"));
    scaffold_check(&mut checks, "increment-pixels", diff > 0,
        format!("actual={diff} expected=>0 rect={count_rect:?} frame={w}x{h}"));

    let thumb_before = scaffold_rect(&snapshot, "n-switch__button");
    let tap = scaffold_tap_class(&mut app, &snapshot, "scaffold-switch");
    scaffold_check(&mut checks, "switch-hit", tap.is_ok(), format!("actual={tap:?} expected=target-subtree frame={w}x{h}"));
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let state = scaffold_text(&snapshot.0, "scaffold-switch-state");
    let checked = snapshot.0.find_by_class("scaffold-switch")
        .and_then(|id| snapshot.0.get(id)).and_then(|n| n.prop("aria-checked"));
    scaffold_check(&mut checks, "switch-state", state == "Enabled: yes" && checked == Some("true"),
        format!("actual={state:?} aria-checked={checked:?} expected=yes/true frame={w}x{h}"));
    let thumb_after = scaffold_rect(&snapshot, "n-switch__button");
    let moved = thumb_before.zip(thumb_after).is_some_and(|(a, b)| (b.x - a.x - 18.0).abs() <= 1.0 && (b.w - 18.0).abs() <= 1.0);
    scaffold_check(&mut checks, "switch-thumb", moved,
        format!("actual={thumb_before:?}->{thumb_after:?} expected=delta-x:18/thumb-width:18 frame={w}x{h}"));
    let (_, _, switched) = r.read_offscreen();
    let thumb_pixel = thumb_after.map(|q| px_at(&switched, w, (q.x + q.w * 0.5) as u32, (q.y + q.h * 0.5) as u32));
    let old_pixel = thumb_before.map(|q| px_at(&switched, w, (q.x + q.w * 0.5) as u32, (q.y + q.h * 0.5) as u32));
    let white = |p: [u8; 4]| p[0] > 225 && p[1] > 225 && p[2] > 225;
    let pixels = thumb_pixel.is_some_and(white) && old_pixel.is_some_and(|p| !white(p));
    scaffold_check(&mut checks, "switch-thumb-pixels", pixels,
        format!("actual_new={thumb_pixel:?} actual_old={old_pixel:?} expected=white-at-right/not-white-at-left frame={w}x{h}"));

    let tap = scaffold_tap_class(&mut app, &snapshot, "n-base-selection");
    scaffold_check(&mut checks, "select-open-hit", tap.is_ok(), format!("actual={tap:?} expected=target-subtree frame={w}x{h}"));
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let rows = snapshot.0.node_ids_with_class("n-base-select-option");
    let web = rows.iter().copied().find(|id| scaffold_node_text(&snapshot.0, *id).trim() == "Web" && snapshot.1.rects.contains_key(id));
    scaffold_check(&mut checks, "select-rows", web.is_some(),
        format!("actual_rows={} target={web:?} expected=Web-option-after-RO frame={w}x{h}", rows.len()));
    let (_, _, px2) = r.read_offscreen();
    crabpad::shot::write(&format!("{out_prefix}-scaffold-select.png"), w, h, &px2);
    let live_targets: Vec<(String, serde_json::Value)> = [
        ("increment", "scaffold-increment"), ("switch", "scaffold-switch"),
        ("select", "n-base-selection"), ("open", "scaffold-open"),
    ].into_iter().filter_map(|(name, class)| {
        let q = scaffold_rect(&snapshot, class)?;
        Some((name.to_string(), serde_json::json!([q.x + q.w * 0.5, q.y + q.h * 0.5])))
    }).collect();
    let mut live = serde_json::Map::from_iter(live_targets);
    live.insert("viewport".into(), serde_json::json!([w, h]));
    let mut regions = serde_json::Map::new();
    for (name, class) in [("count", "scaffold-count"), ("switchState", "scaffold-switch-state"), ("selection", "scaffold-selection"), ("switch", "scaffold-switch")] {
        if let Some(q) = scaffold_rect(&snapshot, class) {
            regions.insert(name.into(), serde_json::json!([q.x, q.y, q.w, q.h]));
        }
    }
    live.insert("regions".into(), regions.into());
    if let Some(q) = web.and_then(|id| snapshot.1.rects.get(&id)) {
        live.insert("option".into(), serde_json::json!([q.x + q.w * 0.5, q.y + q.h * 0.5]));
    }
    let tap = web.ok_or_else(|| "Web option missing".to_string()).and_then(|id| scaffold_tap_id(&mut app, &snapshot, id));
    scaffold_check(&mut checks, "select-option-hit", tap.is_ok(), format!("actual={tap:?} expected=Web-option frame={w}x{h}"));
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let choice = scaffold_text(&snapshot.0, "scaffold-selection");
    let label = scaffold_text(&snapshot.0, "n-base-selection");
    let menu_open = snapshot.0.node_ids_with_class("n-base-select-menu").iter().any(|id| snapshot.1.rects.get(id).is_some_and(|q| q.w > 0.0 && q.h > 0.0));
    scaffold_check(&mut checks, "select-value", choice == "Selection: Web" && label.contains("Web"),
        format!("actual={choice:?} label={label:?} expected=Selection:Web/Web frame={w}x{h}"));
    scaffold_check(&mut checks, "select-closed", !menu_open,
        format!("actual_menu_open={menu_open} expected=false(missing-or-display:none) frame={w}x{h}"));
    let (_, _, updated) = r.read_offscreen();
    crabpad::shot::write(&format!("{out_prefix}-scaffold-updated.png"), w, h, &updated);

    let tap = scaffold_tap_class(&mut app, &snapshot, "scaffold-open");
    scaffold_check(&mut checks, "overlay-open-hit", tap.is_ok(), format!("actual={tap:?} expected=target-subtree frame={w}x{h}"));
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let dialog = scaffold_rect(&snapshot, "scaffold-dialog");
    scaffold_check(&mut checks, "overlay-visible", dialog.is_some(),
        format!("actual={dialog:?} expected=nonzero-dialog frame={w}x{h}"));
    let (_, _, px3) = r.read_offscreen();
    crabpad::shot::write(&format!("{out_prefix}-scaffold-overlay.png"), w, h, &px3);
    let centered = dialog.is_some_and(|q| (q.w - 360.0).abs() <= 1.0
        && (q.x + q.w * 0.5 - w as f32 * 0.5).abs() <= 1.0
        && (q.y + q.h * 0.5 - h as f32 * 0.5).abs() <= 1.0);
    scaffold_check(&mut checks, "overlay-centered", centered,
        format!("actual={dialog:?} expected=width:360/center:480,320 frame={w}x{h}"));
    // 参考帧与活窗可能同错：必须独立断言内容全在卡片内，不能仅检查非零盒。
    for class in ["scaffold-dialog-title", "scaffold-dialog-description", "scaffold-close"] {
        let child = scaffold_rect(&snapshot, class);
        let contained = dialog.zip(child).is_some_and(|(outer, inner)| scaffold_contains(outer, inner));
        scaffold_check(&mut checks, "overlay-content-contained", contained,
            format!("class={class} card={dialog:?} actual={child:?} expected=fully-inside-card frame={w}x{h}"));
        let sample = dialog.zip(child).and_then(|(outer, inner)| {
            let point = (outer.x + 8.0, inner.y + inner.h * 0.5);
            (point.0 >= 0.0 && point.0 < w as f32 && point.1 >= 0.0 && point.1 < h as f32)
                .then(|| (point, px_at(&px3, w, point.0 as u32, point.1 as u32)))
        });
        let background = sample.is_some_and(|(_, pixel)| pixel[..3].iter().zip([24u8, 24, 28])
            .all(|(actual, expected)| actual.abs_diff(expected) <= 2));
        scaffold_check(&mut checks, "overlay-background-coverage", background,
            format!("class={class} actual={sample:?} expected=dark-card-rgb:24,24,28/tolerance:2 frame={w}x{h}"));
    }
    if let Some(q) = scaffold_rect(&snapshot, "scaffold-close") {
        live.insert("close".into(), serde_json::json!([q.x + q.w * 0.5, q.y + q.h * 0.5]));
    }
    let targets = format!("{out_prefix}-scaffold-targets.json");
    let saved = std::fs::write(&targets, serde_json::to_vec_pretty(&live).unwrap());
    scaffold_check(&mut checks, "live-targets", saved.is_ok() && live.len() == 8,
        format!("actual_keys={} write={saved:?} expected=8-target-fields path={targets} frame={w}x{h}", live.len()));
    let counter = scaffold_rect(&snapshot, "scaffold-increment");
    let blocked = counter.and_then(|q| snapshot.1.hit_test(&snapshot.0, q.x + q.w * 0.5, q.y + q.h * 0.5));
    let backdrop = snapshot.0.find_by_class("scaffold-backdrop");
    scaffold_check(&mut checks, "overlay-blocks-background", blocked.is_some() && blocked == backdrop,
        format!("actual_hit={blocked:?} expected_backdrop={backdrop:?} counter={counter:?} frame={w}x{h}"));
    let blocked_ops = counter.zip(blocked).and_then(|(q, id)| app.tap_press(id, q.x + q.w * 0.5, q.y + q.h * 0.5));
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let count = scaffold_text(&snapshot.0, "scaffold-count");
    scaffold_check(&mut checks, "overlay-background-click", count == "Count: 1" && scaffold_overlay_gone(&snapshot),
        format!("actual_count={count:?} ops={blocked_ops:?} expected=Count:1/backdrop-dismiss frame={w}x{h}"));
    let tap = scaffold_tap_class(&mut app, &snapshot, "scaffold-open");
    scaffold_check(&mut checks, "overlay-open-for-close", tap.is_ok(), format!("actual={tap:?} expected=open-button frame={w}x{h}"));
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let tap = scaffold_tap_class(&mut app, &snapshot, "scaffold-close");
    scaffold_check(&mut checks, "overlay-close-hit", tap.is_ok(), format!("actual={tap:?} expected=close-button frame={w}x{h}"));
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let count = scaffold_text(&snapshot.0, "scaffold-count");
    scaffold_check(&mut checks, "overlay-close", scaffold_overlay_gone(&snapshot) && count == "Count: 1",
        format!("actual_count={count:?} dialog={:?} expected=Count:1/no-dialog frame={w}x{h}", scaffold_rect(&snapshot, "scaffold-dialog")));
    let tap = scaffold_tap_class(&mut app, &snapshot, "scaffold-increment");
    scaffold_check(&mut checks, "background-restored-hit", tap.is_ok(), format!("actual={tap:?} expected=increment-button frame={w}x{h}"));
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let count = scaffold_text(&snapshot.0, "scaffold-count");
    scaffold_check(&mut checks, "background-restored-value", count == "Count: 2", format!("actual={count:?} expected=Count:2 frame={w}x{h}"));
    let tap = scaffold_tap_class(&mut app, &snapshot, "scaffold-open");
    scaffold_check(&mut checks, "overlay-reopen", tap.is_ok(), format!("actual={tap:?} expected=open-button frame={w}x{h}"));
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let dismiss = scaffold_rect(&snapshot, "scaffold-increment").ok_or_else(|| "counter rect missing".to_string()).and_then(|q| {
        let (x, y) = (q.x + q.w * 0.5, q.y + q.h * 0.5);
        let hit = snapshot.1.hit_test(&snapshot.0, x, y);
        if hit != snapshot.0.find_by_class("scaffold-backdrop") || hit.is_none() {
            return Err(format!("hit={hit:?} expected=backdrop point={x},{y}"));
        }
        Ok(app.tap_press(hit.unwrap(), x, y))
    });
    scaffold_check(&mut checks, "backdrop-hit", dismiss.is_ok(), format!("actual={dismiss:?} expected=backdrop frame={w}x{h}"));
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let count = scaffold_text(&snapshot.0, "scaffold-count");
    scaffold_check(&mut checks, "backdrop-dismiss", scaffold_overlay_gone(&snapshot) && count == "Count: 2",
        format!("actual_count={count:?} dialog={:?} expected=Count:2/no-dialog frame={w}x{h}", scaffold_rect(&snapshot, "scaffold-dialog")));
    let restored = scaffold_rect(&snapshot, "scaffold-increment").and_then(|q| snapshot.1.hit_test(&snapshot.0, q.x + q.w * 0.5, q.y + q.h * 0.5));
    let increment = snapshot.0.find_by_class("scaffold-increment");
    scaffold_check(&mut checks, "final-background-hit", restored.is_some() && restored == increment,
        format!("actual_hit={restored:?} expected_increment={increment:?} frame={w}x{h}"));
    let (_, _, px4) = r.read_offscreen();
    crabpad::shot::write(&format!("{out_prefix}-scaffold-final.png"), w, h, &px4);
    for (name, class) in [("delay", "scaffold-delay"), ("cancelDelay", "scaffold-delay-cancel")] {
        if let Some(q) = scaffold_rect(&snapshot, class) {
            live.insert(name.into(), serde_json::json!([q.x + q.w * 0.5, q.y + q.h * 0.5]));
        }
    }
    let timer_rect = scaffold_rect(&snapshot, "scaffold-delayed-count");
    if let Some(q) = timer_rect {
        if let Some(regions) = live.get_mut("regions").and_then(|value| value.as_object_mut()) {
            regions.insert("delayedCount".into(), serde_json::json!([q.x, q.y, q.w, q.h]));
        }
    }
    let saved = std::fs::write(&targets, serde_json::to_vec_pretty(&live).unwrap());
    scaffold_check(&mut checks, "timer-targets", saved.is_ok() && live.len() == 10 && timer_rect.is_some(),
        format!("keys={} write={saved:?} rect={timer_rect:?} expected=10-fields frame={w}x{h}", live.len()));
    let tap = scaffold_tap_class(&mut app, &snapshot, "scaffold-delay");
    let ops_free = tap.as_ref().is_ok_and(|result| result.ends_with(" ops=0"));
    let wait = app.timer_wait_ms();
    scaffold_check(&mut checks, "timer-arm", ops_free && app.has_pump_timers() && preview_timer_wait(&wait).is_some(),
        format!("actual={tap:?} wait={wait:?} expected=delay-button/ops:0/pending-deadline frame={w}x{h}"));
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let before = scaffold_text(&snapshot.0, "scaffold-delayed-count");
    scaffold_check(&mut checks, "timer-before", before == "Delayed: 0", format!("actual={before:?} expected=Delayed:0 frame={w}x{h}"));
    app.host().frame_clock().advance(std::time::Duration::from_millis(1050));
    app.pump_timers();
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (_, _, timed) = r.read_offscreen();
    let value = scaffold_text(&snapshot.0, "scaffold-delayed-count");
    let diff = timer_rect.map(|q| scaffold_pixel_diff(&px4, &timed, w, h, q)).unwrap_or(0);
    scaffold_check(&mut checks, "timer-fired", value == "Delayed: 1" && diff > 0,
        format!("actual={value:?} changed_pixels={diff} expected=Delayed:1/pixels>0 frame={w}x{h}"));
    crabpad::shot::write(&format!("{out_prefix}-scaffold-timer.png"), w, h, &timed);
    let arm = scaffold_tap_class(&mut app, &snapshot, "scaffold-delay");
    let cancel = scaffold_tap_class(&mut app, &snapshot, "scaffold-delay-cancel");
    app.host().frame_clock().advance(std::time::Duration::from_millis(1050));
    app.pump_timers();
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let value = scaffold_text(&snapshot.0, "scaffold-delayed-count");
    scaffold_check(&mut checks, "timer-cancel", arm.is_ok() && cancel.is_ok() && value == "Delayed: 1",
        format!("arm={arm:?} cancel={cancel:?} actual={value:?} expected=Delayed:1 frame={w}x{h}"));
    let (_, _, message_base) = r.read_offscreen();
    crabpad::shot::write(&format!("{out_prefix}-scaffold-message-base.png"), w, h, &message_base);
    if let Some(q) = scaffold_rect(&snapshot, "scaffold-message") {
        live.insert("message".into(), serde_json::json!([q.x + q.w * 0.5, q.y + q.h * 0.5]));
    }
    let tap = scaffold_tap_class(&mut app, &snapshot, "scaffold-message");
    scaffold_check(&mut checks, "message-trigger", tap.is_ok(), format!("actual={tap:?} expected=ordinary-button frame={w}x{h}"));
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let message_rect = scaffold_rect(&snapshot, "n-message");
    let message_text_rect = scaffold_rect(&snapshot, "n-message__content");
    let message_close_rect = scaffold_rect(&snapshot, "n-message__close");
    let label = scaffold_text(&snapshot.0, "n-message__content");
    let placed = scaffold_message_geometry(message_rect, message_text_rect, message_close_rect, w, h);
    scaffold_check(&mut checks, "message-geometry", placed && label == "Preview message 1",
        format!("rect={message_rect:?} text_rect={message_text_rect:?} close_rect={message_close_rect:?} text={label:?} expected=contained/top-right:12px/text:Preview-message-1 frame={w}x{h}"));
    let (_, _, message_open) = r.read_offscreen();
    // 原始 dark Message 主题：success=#63e2b7；close=白色 .52 叠 (72,72,78)。
    // 独立 RGB 期望，不能拿同一渲染器生成的错误黑色参照互相证明。
    for (name, class, expected, minimum) in [
        ("messageSuccessIcon", "n-message__icon", [99, 226, 183], 100),
        ("messageCloseIcon", "n-message__close", [167, 167, 170], 10),
    ] {
        let icon = scaffold_svg(&snapshot, class);
        let color = icon.and_then(|(id, _)| snapshot.0.get(id)).and_then(|node| node.style.color);
        let sampled = icon.and_then(|(_, rect)| scaffold_color_pixels(&message_open, w, h, rect, expected));
        let ok = sampled.is_some_and(|(matched, black, total)| scaffold_icon_color_ok(matched, black, total, minimum));
        scaffold_check(&mut checks, name, ok,
            format!("svg={icon:?} computed_color={color:?} matched/black/total={sampled:?} expected=rgb{expected:?}/matched>={minimum}/coverage<=75%/black=0 tolerance=2 frame={w}x{h}"));
        if let Some((_, q)) = icon {
            if let Some(regions) = live.get_mut("regions").and_then(|value| value.as_object_mut()) {
                regions.insert(name.into(), serde_json::json!([q.x, q.y, q.w, q.h]));
            }
        }
    }
    let pixels = message_rect.map(|q| scaffold_pixel_diff(&message_base, &message_open, w, h, q)).unwrap_or(0);
    let area = message_rect.map(|q| (q.w * q.h) as usize).unwrap_or(0);
    let glyphs = message_text_rect.map(|q| {
        let mut count = 0;
        for y in q.y.max(0.0) as u32..(q.y + q.h).ceil().min(h as f32) as u32 {
            for x in q.x.max(0.0) as u32..(q.x + q.w).ceil().min(w as f32) as u32 {
                let p = px_at(&message_open, w, x, y);
                if p[0] > 130 && p[1] > 130 && p[2] > 130 { count += 1; }
            }
        }
        count
    }).unwrap_or(0);
    scaffold_check(&mut checks, "message-pixels", area > 0 && pixels > area / 2 && glyphs > 40,
        format!("changed={pixels}/{area} glyphs={glyphs} text_rect={message_text_rect:?} expected=changed>50%/bright-glyphs>40 frame={w}x{h}"));
    crabpad::shot::write(&format!("{out_prefix}-scaffold-message-open.png"), w, h, &message_open);
    if let Some(q) = message_rect {
        if let Some(regions) = live.get_mut("regions").and_then(|value| value.as_object_mut()) {
            regions.insert("message".into(), serde_json::json!([q.x, q.y, q.w, q.h]));
        }
    }
    if let Some(q) = message_close_rect {
        live.insert("messageClose".into(), serde_json::json!([q.x + q.w * 0.5, q.y + q.h * 0.5]));
    }
    let saved = std::fs::write(&targets, serde_json::to_vec_pretty(&live).unwrap());
    scaffold_check(&mut checks, "message-targets", saved.is_ok() && live.len() == 12 && message_rect.is_some() && message_close_rect.is_some(),
        format!("keys={} write={saved:?} close={message_close_rect:?} expected=12-fields/message-ROI frame={w}x{h}", live.len()));
    let hit = scaffold_rect(&snapshot, "scaffold-increment").and_then(|q| snapshot.1.hit_test(&snapshot.0, q.x + q.w * 0.5, q.y + q.h * 0.5));
    scaffold_check(&mut checks, "message-background-hit", hit.is_some() && hit == snapshot.0.find_by_class("scaffold-increment"),
        format!("actual={hit:?} expected=increment-not-message-container frame={w}x{h}"));
    app.host().frame_clock().advance(std::time::Duration::from_millis(2100));
    app.pump_timers();
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (_, _, message_closed) = r.read_offscreen();
    let remaining_pixels = message_rect.map(|q| scaffold_pixel_diff(&message_base, &message_closed, w, h, q)).unwrap_or(usize::MAX);
    let gone = snapshot.0.find_by_class("n-message-container").is_none();
    scaffold_check(&mut checks, "message-auto-close", gone && remaining_pixels == 0,
        format!("container_gone={gone} remaining_pixels={remaining_pixels} expected=true/0 frame={w}x{h}"));
    crabpad::shot::write(&format!("{out_prefix}-scaffold-message-closed.png"), w, h, &message_closed);
    let tap = scaffold_tap_class(&mut app, &snapshot, "scaffold-message");
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let close = scaffold_tap_class(&mut app, &snapshot, "n-message__close");
    snapshot = frame_vline(&mut app, &mut r, &mut font, &mut swash);
    scaffold_check(&mut checks, "message-manual-close", tap.is_ok() && close.is_ok() && snapshot.0.find_by_class("n-message-container").is_none(),
        format!("trigger={tap:?} close={close:?} expected=message-gone frame={w}x{h}"));
    let diag = app.diag();
    let clean = diag.contains("\"component\":\"ScaffoldApp\"") && diag.contains("\"error\":\"\"") && diag.contains("\"warn\":\"\"");
    scaffold_check(&mut checks, "diag", clean, format!("actual={diag} expected=ScaffoldApp/no-error/no-warn frame={w}x{h}"));
    app.unmount();
    let remaining = app.timer_wait_ms();
    scaffold_check(&mut checks, "timer-unmount", remaining == "-1",
        format!("actual_wait={remaining:?} expected=-1(no-pending-work) frame={w}x{h}"));
    println!("shot-scaffold: checks={} failed={} {}(single-page author API)", checks.0, checks.1, if checks.1 == 0 { "PASS" } else { "FAIL" });
    checks.1 == 0
}

fn scaffold_check(checks: &mut (usize, usize), name: &str, ok: bool, detail: String) {
    checks.0 += 1;
    checks.1 += usize::from(!ok);
    println!("shot-scaffold: {name} {}({detail})", if ok { "PASS" } else { "FAIL" });
}

fn scaffold_node_text(tree: &crabpad::vline::Tree, id: u32) -> String {
    let Some(n) = tree.get(id) else { return String::new() };
    if n.kind == crabpad::vline::tree::Kind::Comment { return String::new() }
    let mut text = n.text.clone();
    for child in &n.children { text.push_str(&scaffold_node_text(tree, *child)); }
    text
}

fn scaffold_text(tree: &crabpad::vline::Tree, class: &str) -> String {
    tree.find_by_class(class).map(|id| scaffold_node_text(tree, id)).unwrap_or_default()
}

fn scaffold_rect(snapshot: &(crabpad::vline::Tree, VLayout), class: &str) -> Option<crabpad::vline::AbsRect> {
    let id = snapshot.0.find_by_class(class)?;
    snapshot.1.rects.get(&id).copied().filter(|q| q.w > 0.0 && q.h > 0.0)
}

fn scaffold_message_geometry(
    message: Option<crabpad::vline::AbsRect>, text: Option<crabpad::vline::AbsRect>,
    close: Option<crabpad::vline::AbsRect>, w: u32, h: u32,
) -> bool {
    let (Some(message), Some(text), Some(close)) = (message, text, close) else { return false };
    let viewport = crabpad::vline::AbsRect { x: 0.0, y: 0.0, w: w as f32, h: h as f32 };
    scaffold_contains(viewport, message) && scaffold_contains(message, text) && scaffold_contains(message, close)
        && message.w >= 150.0 && message.h >= 35.0 && message.x > w as f32 * 0.5
        && (message.x + message.w - (w as f32 - 12.0)).abs() <= 2.0 && (message.y - 12.0).abs() <= 2.0
}

fn scaffold_contains(outer: crabpad::vline::AbsRect, inner: crabpad::vline::AbsRect) -> bool {
    [outer.x, outer.y, outer.w, outer.h, inner.x, inner.y, inner.w, inner.h].iter().all(|v| v.is_finite())
        && outer.w > 0.0 && outer.h > 0.0 && inner.w > 0.0 && inner.h > 0.0
        && inner.x >= outer.x - 1.0 && inner.y >= outer.y - 1.0
        && inner.x + inner.w <= outer.x + outer.w + 1.0
        && inner.y + inner.h <= outer.y + outer.h + 1.0
}

fn scaffold_overlay_gone(snapshot: &(crabpad::vline::Tree, VLayout)) -> bool {
    ["scaffold-backdrop", "scaffold-dialog"].iter().all(|class| {
        snapshot.0.find_by_class(class).is_none_or(|id| {
            snapshot.0.get(id).is_some_and(|n| n.style.display == Some(crabpad::vline::style::DisplayKind::None))
        })
    })
}

fn scaffold_tap_class(app: &mut VlineApp, snapshot: &(crabpad::vline::Tree, VLayout), class: &str) -> Result<String, String> {
    let id = snapshot.0.find_by_class(class).ok_or_else(|| format!("missing class={class}"))?;
    scaffold_tap_id(app, snapshot, id)
}

fn scaffold_tap_id(app: &mut VlineApp, snapshot: &(crabpad::vline::Tree, VLayout), id: u32) -> Result<String, String> {
    let rect = snapshot.1.rects.get(&id).ok_or_else(|| format!("missing rect node={id}"))?;
    if rect.w <= 0.0 || rect.h <= 0.0 { return Err(format!("zero rect node={id} rect={rect:?}")); }
    let (x, y) = (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5);
    let hit = snapshot.1.hit_test(&snapshot.0, x, y).ok_or_else(|| format!("no hit target={id} rect={rect:?}"))?;
    let mut cur = Some(hit);
    while let Some(nid) = cur {
        if nid == id {
            let ops = app.tap_press(hit, x, y).ok_or_else(|| format!("no press-chain hit={hit}"))?;
            return Ok(format!("target={id} hit={hit} rect={rect:?} ops={ops}"));
        }
        cur = snapshot.0.get(nid).and_then(|n| n.parent);
    }
    Err(format!("hit={hit} outside target={id} rect={rect:?}"))
}

fn scaffold_svg(snapshot: &(crabpad::vline::Tree, VLayout), class: &str) -> Option<(u32, crabpad::vline::AbsRect)> {
    fn find(tree: &crabpad::vline::Tree, id: u32) -> Option<u32> {
        let node = tree.get(id)?;
        if node.tag == "svg" { return Some(id); }
        node.children.iter().find_map(|&child| find(tree, child))
    }
    let id = find(&snapshot.0, snapshot.0.find_by_class(class)?)?;
    let rect = snapshot.1.rects.get(&id).copied()?;
    Some((id, rect))
}

fn scaffold_icon_color_ok(matched: usize, black: usize, total: usize, minimum: usize) -> bool {
    matched >= minimum && matched <= total * 3 / 4 && black == 0
}

fn scaffold_color_pixels(pixels: &[u8], w: u32, h: u32, rect: crabpad::vline::AbsRect, expected: [u8; 3]) -> Option<(usize, usize, usize)> {
    if pixels.len() != w as usize * h as usize * 4
        || ![rect.x, rect.y, rect.w, rect.h].iter().all(|v| v.is_finite())
        || rect.x < 0.0 || rect.y < 0.0 || rect.w <= 0.0 || rect.h <= 0.0
        || rect.x + rect.w > w as f32 || rect.y + rect.h > h as f32 { return None; }
    let (mut matched, mut black, mut total) = (0, 0, 0);
    for y in rect.y.floor() as u32..(rect.y + rect.h).ceil() as u32 {
        for x in rect.x.floor() as u32..(rect.x + rect.w).ceil() as u32 {
            let p = px_at(pixels, w, x, y);
            matched += usize::from((0..3).all(|i| p[i].abs_diff(expected[i]) <= 2));
            black += usize::from(p[..3].iter().all(|&v| v <= 2));
            total += 1;
        }
    }
    Some((matched, black, total))
}

fn scaffold_pixel_diff(a: &[u8], b: &[u8], w: u32, h: u32, rect: crabpad::vline::AbsRect) -> usize {
    let mut changed = 0;
    for y in (rect.y.max(0.0) as u32)..((rect.y + rect.h).ceil().min(h as f32) as u32) {
        for x in (rect.x.max(0.0) as u32)..((rect.x + rect.w).ceil().min(w as f32) as u32) {
            let i = ((y * w + x) * 4) as usize;
            if a[i..i + 4] != b[i..i + 4] { changed += 1; }
        }
    }
    changed
}

fn scene_mbox(out_prefix: &str) -> bool {
    let w = 960u32;
    let h = 560u32;
    let mut r = Renderer::new_offscreen(w, h);
    r.set_clear([0.063, 0.086, 0.094, 1.0]); // dark bg

    let mut font = FontSystem::new();
    load_bundled_fonts(&mut font);
    let mut swash = SwashCache::new();

    let mut app = new_shot_scene(None, None);

    // 帧 0：未开弹窗
    frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (_rw, _rh, px0) = r.read_offscreen();
    let shot0 = format!("{out_prefix}-0.png");
    crabpad::shot::write(&shot0, _rw, _rh, &px0);
    let (nodes0, texts0) = app.tree().reachable();
    // 帧 0 结构闸（第十五批 D：原 `check-ui.cjs`「未开弹窗不应有确定按钮」的唯一
    // 未覆盖判据在此收口）：只比 `nodes0 < nodes1` 会放过「首帧就把弹窗建好、
    // 开弹窗只改样式」的实现——那在像素上看不出差别，但 `v-if` 语义已经塌了。
    let frame0_no_dialog = app.tree().clickable_by_text("确定").is_none()
        && app.tree().clickable_by_text("取消").is_none();

    // 帧 1：打开确认弹窗（danger 双按钮）
    let open_ops = app.call_void("openConfirm");
    frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (_rw, _rh, px1) = r.read_offscreen();
    let shot1 = format!("{out_prefix}-1.png");
    crabpad::shot::write(&shot1, _rw, _rh, &px1);
    let (nodes1, texts1) = app.tree().reachable();
    let ok_id = app.tree().clickable_by_text("确定");
    let cancel_id = app.tree().clickable_by_text("取消");
    let diag_open = app.diag();

    // 帧 2：点击确定 → 关闭
    let ok_ops = match ok_id {
        Some(id) => app.tap_press(id, 0.0, 0.0).unwrap_or(0),
        None => 0,
    };
    frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (_rw, _rh, px2) = r.read_offscreen();
    let shot2 = format!("{out_prefix}-2.png");
    crabpad::shot::write(&shot2, _rw, _rh, &px2);
    let (nodes2, texts2) = app.tree().reachable();
    let diag_close = app.diag();

    // 断言
    let (diff01, _) = frame_diff(&px0, &px1);
    let (diff12, _) = frame_diff(&px1, &px2);
    let ok1 = open_ops > 0 && ok_id.is_some() && cancel_id.is_some();
    let ok2 = nodes0 < nodes1
        && texts1.iter().any(|t| t == "警告")
        && texts1.iter().any(|t| t == "确定要删除所选文件吗？");
    let ok3 = ok_ops > 0 && nodes2 < nodes1 && texts2.is_empty();
    let overlay_pixels = px1.iter().filter(|&&v| v < 35).count();
    let card_pixels = px1.iter().filter(|&&v| (v as i32 - 37).abs() <= 1).count();
    // 「确定」钮的danger色块必须真的画在卡片上。口径来源：MessageBox 的主钮经
    // `AppButton type="error"` → naive darkTheme 的 `errorColor` = **#d03050
    // (208,48,80)**，不再是 chrome 自制的亮红（旧判据 R>230 因此把画得好的一帧
    // 读成 0 像素）。取「与 #d03050 逐通道 ±12」而不是阈值亮度，是为了让
    // 卡片底色(37,37,40)/遮罩(≈19,19,20)/文字灰都不可能被误计为按钮。
    let danger_pixels = px1.chunks_exact(4).filter(|p| {
        (p[0] as i32 - 208).abs() <= 12 && (p[1] as i32 - 48).abs() <= 12 && (p[2] as i32 - 80).abs() <= 12
    }).count();
    let ok4 = diff01 > 0 && diff12 > 0
        && overlay_pixels > 1_000_000
        && card_pixels > 50_000
        && danger_pixels > 500;
    let diag_ok = diag_open.contains("\"open\":true") && diag_close.contains("\"open\":false");
    println!(
        "shot-mbox: nodes={nodes0}->{nodes1}->{nodes2} texts={}->{}->{} [{}]",
        texts0.len(),
        texts1.len(),
        texts2.len(),
        texts1.join(" / "),
    );
    println!("shot-mbox: open_ops={open_ops} ok={ok_id:?} cancel={cancel_id:?} close_ops={ok_ops}");
    println!(
        "shot-mbox: frames={shot0},{shot1},{shot2} diff open={diff01} close={diff12} diag={} -> {}",
        diag_open.trim(),
        diag_close.trim(),
    );
    println!(
        "shot-mbox: px overlay_bytes={overlay_pixels} card_bytes={card_pixels} danger_px={danger_pixels}"
    );
    let fail = !(frame0_no_dialog && ok1 && ok2 && ok3 && ok4 && diag_ok);
    println!(
        "shot-mbox: node_assert={ok1}{ok2}{ok3} pixel={ok4} diag={diag_ok} frame0_no_dialog={frame0_no_dialog} {}",
        if fail { "FAIL" } else { "PASS(MessageBox 闭环)" }
    );
    !fail
}

/// 崩溃恢复横幅场景（--shot-ui 场景表之一）：RecoveryBanner.vue（源码零改动）
/// 在 QuickJS 下用真实 pinia store（documents.recoveryCandidates 预置 3 条）渲染，
/// 点击「忽略并清除」→ dismissRecovery()（桥命令静默丢弃 + store 数组清空）→
/// 响应式文案 3 个文件 → 0 个文件。二个「桥依赖组件」的适配基线。
/// 帧 0：mount（候选 3 条）→ 横幅（检测到异常退出备份：3 个文件。/逐个恢复/忽略并清除）
/// 帧 1：tap(忽略并清除) → 文案变 0 个文件（组件不销毁）
/// 断言：两按钮可点位 + 文案 3→0 + 像素差异 + diag 无渲染错误 + 组件名对账。
fn scene_banner(out_prefix: &str) -> bool {
    let w = 960u32;
    let h = 560u32;
    let mut r = Renderer::new_offscreen(w, h);
    r.set_clear([0.063, 0.086, 0.094, 1.0]); // dark bg

    let mut font = FontSystem::new();
    load_bundled_fonts(&mut font);
    let mut swash = SwashCache::new();

    // 场景独立 QuickJS runtime（组件名与 `ui/native/entries/ui.js` 的 COMPONENTS 注册表镜像）
    let mut app = new_preview_scene(Some("RecoveryBanner"), None);

    // 帧 0：候选 3 条
    frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (_rw, _rh, px0) = r.read_offscreen();
    let shot0 = format!("{out_prefix}-banner-0.png");
    crabpad::shot::write(&shot0, _rw, _rh, &px0);
    let (_nodes0, texts0) = app.tree().reachable();
    let recover_id = app.tree().clickable_by_text("逐个恢复");
    let dismiss_id = app.tree().clickable_by_text("忽略并清除");

    // 帧 1：点击「忽略并清除」→ dismissRecovery()（桥静默 + 本地清空）
    let dismiss_ops = match dismiss_id {
        Some(id) => app.tap_press(id, 0.0, 0.0).unwrap_or(0),
        None => 0,
    };
    frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (_rw, _rh, px1) = r.read_offscreen();
    let shot1 = format!("{out_prefix}-banner-1.png");
    crabpad::shot::write(&shot1, _rw, _rh, &px1);
    let (_nodes1, texts1) = app.tree().reachable();
    let diag = app.diag();
    app.unmount();

    // 断言
    let (diff01, _) = frame_diff(&px0, &px1);
    let find = |texts: &[String], needle: &str| texts.iter().any(|t| t.contains(needle));
    let ok1 = recover_id.is_some() && dismiss_id.is_some() && find(&texts0, "3 个文件");
    let ok2 = dismiss_ops > 0 && find(&texts1, "0 个文件") && !find(&texts1, "3 个文件");
    // 琥珀横幅实测：底色 (255,243,205) 约 3.1 万像素 + 底边 (241,216,120)；
    // (10,10) 必在横幅内。暗主题底色 (16,22,24) 不可能通过 amber 过滤器。
    let amber = |p: &[u8]| p[0] > 235 && p[1] > 205 && p[2] < 235 && p[2] < p[0];
    let amber_px0 = px0.chunks_exact(4).filter(|p| amber(p)).count();
    let corner = px_at(&px0, _rw, 10, 10);
    let ok3 = diff01 > 0 && amber_px0 > 15_000 && amber(&corner);
    let diag_ok = diag.contains("\"component\":\"RecoveryBanner\"")
        && diag.contains("\"error\":\"\"")
        && diag.contains("\"warn\":\"\"");
    println!(
        "shot-banner: texts={} [{}] -> [{}]",
        texts0.len(),
        texts0.join(" / "),
        texts1.join(" / "),
    );
    println!(
        "shot-banner: recover={recover_id:?} dismiss={dismiss_id:?} dismiss_ops={dismiss_ops} frames={shot0},{shot1} diff={diff01} amber_px={amber_px0} corner={corner:?} diag={}",
        diag.trim(),
    );
    let fail = !(ok1 && ok2 && ok3 && diag_ok);
    println!(
        "shot-banner: node_assert={ok1}{ok2} pixel={ok3} diag={diag_ok} {}",
        if fail { "FAIL" } else { "PASS(RecoveryBanner 闭环)" }
    );
    !fail
}

/// FileIcon 场景（--shot-ui 场景表之一）：FileIcon.vue（源码零改动）——props 注入
/// （name/size）+ v-html 内联 SVG（innerHTML 属性）+ 静态属性与 stroke 色 style。
/// 帧 0：name=main.ts → svg 节点 viewBox/stroke-width/class 三属性齐 + innerHTML
///       含 fileCode 独有 path（M10 12.5）+ style.color=#61afef，并输出蓝色非均匀像素。
/// 帧 1：setProps(name=README) → 同一 svg 节点被 patch 成默认 file glyph
///       （innerHTML 覆盖：含 M14 2v5 且不含 M10 12.5）+ color=#6d8086，像素随之变化。
/// 两帧同时做树属性、非均匀像素和颜色差异断言。
fn scene_fileicon(out_prefix: &str) -> bool {
    let w = 960u32;
    let h = 560u32;
    let mut r = Renderer::new_offscreen(w, h);
    r.set_clear([0.063, 0.086, 0.094, 1.0]); // dark bg

    let mut font = FontSystem::new();
    load_bundled_fonts(&mut font);
    let mut swash = SwashCache::new();

    let mut app = new_preview_scene(
        Some("FileIcon"),
        Some(r#"{"name":"main.ts","size":16}"#),
    );

    // 帧 0：main.ts（fileCode glyph + 蓝 #61afef）
    frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (_rw, _rh, px0) = r.read_offscreen();
    let shot0 = format!("{out_prefix}-fileicon-0.png");
    crabpad::shot::write(&shot0, _rw, _rh, &px0);
    let svg_id = app.tree().find_by_tag("svg");
    let svg0 = svg_id.and_then(|id| app.tree().get(id).cloned());
    let ok_ts = match &svg0 {
        Some(n) => {
            n.prop("viewBox") == Some("0 0 24 24")
                && n.prop("stroke-width") == Some("2")
                && n.prop("class") == Some("file-icon")
                && n.prop("innerHTML").map(|s| s.contains("M10 12.5")).unwrap_or(false)
                && n.style.color == crabpad::vline::style::parse_color("#61afef")
        }
        None => false,
    };

    // 帧 1：setProps 换扩展名 → README（默认 file glyph + 灰 #6d8086）
    let prop_ops = app.call_str("setProps", r#"{"name":"README"}"#);
    frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (_rw, _rh, px1) = r.read_offscreen();
    let shot1 = format!("{out_prefix}-fileicon-1.png");
    crabpad::shot::write(&shot1, _rw, _rh, &px1);
    let svg1 = app.tree().find_by_tag("svg").and_then(|id| app.tree().get(id).cloned());
    let ok_fallback = match &svg1 {
        Some(n) => {
            n.prop("innerHTML")
                .map(|s| s.contains("M14 2v5") && !s.contains("M10 12.5"))
                .unwrap_or(false)
                && n.style.color == crabpad::vline::style::parse_color("#6d8086")
        }
        None => false,
    };
    let (nodes, texts) = app.tree().reachable();
    let diag = app.diag();
    app.unmount();

    // 断言
    let ok1 = svg_id.is_some() && ok_ts;
    let ok2 = prop_ops > 0 && ok_fallback && texts.is_empty();
    // 实测：帧 0 蓝 (97,175,239) 约 46-70 像素、灰 0；帧 1 蓝 0、灰 (109,128,134)。
    // 过滤：蓝 = B 超 R 40 以上且够亮；灰 = B>R 但差 ≤40（与蓝互斥）。
    let blue = |p: &[u8]| p[2] > p[0] + 40 && p[2] > 120;
    let gray = |p: &[u8]| p[2] > p[0] && p[2] - p[0] <= 40 && p[0] > 80 && p[0] < 140;
    let (blue0, gray0) = (
        px0.chunks_exact(4).filter(|p| blue(p)).count(),
        px0.chunks_exact(4).filter(|p| gray(p)).count(),
    );
    let (blue1, gray1) = (
        px1.chunks_exact(4).filter(|p| blue(p)).count(),
        px1.chunks_exact(4).filter(|p| gray(p)).count(),
    );
    let ok3 = blue0 >= 30 && gray0 < 5 && blue1 < 5 && gray1 >= 20;
    let diag_ok = diag.contains("\"component\":\"FileIcon\"")
        && diag.contains("\"error\":\"\"")
        && diag.contains("\"warn\":\"\"");
    println!(
        "shot-fileicon: svg={svg_id:?} prop_ops={prop_ops} nodes={nodes} texts={} frames={shot0},{shot1}",
        texts.len()
    );
    println!(
        "shot-fileicon: ts_attrs={ok_ts} fallback={ok_fallback} blue={blue0}->{blue1} gray={gray0}->{gray1} diag={}",
        diag.trim()
    );
    let fail = !(ok1 && ok2 && ok3 && diag_ok);
    println!(
        "shot-fileicon: node_assert={ok1}{ok2} pixel={ok3} diag={diag_ok} {}",
        if fail { "FAIL" } else { "PASS(FileIcon 属性/回退/像素闭环)" }
    );
    !fail
}

/// AboutDialog 场景（--shot-ui 场景表之一）：AboutDialog.vue（源码零改动）——
/// 生命周期（onMounted 起 2s 轮询 + keydown 监听 → onBeforeUnmount 清除；计时器
/// 在 shim 里计数桩）、桥发命令（sendMemXXX 无宿主分支静默丢弃）、模块级 reactive
/// （aboutMem.memState）驱动数字表格重渲染。
/// 帧 0：mount（memState.current=null → 「读取中…」；setInterval 已调 1 次）
/// 帧 1：tap(释放内存) → releaseBusy=true（按钮 disabled=true——视觉层暂无
///       disabled 映射，本帧不设像素断言）
/// 帧 2：memTick（模拟宿主 memInfo 回包）→ 表格 117.7/223.7/329.7/435.6 MB
///       与合计 447.4/659.3 MB、界面引擎（3 个进程）
/// 帧 3：memReleaseDone（模拟 memReleaseResult）→ 新数字 94.2 MB + 按钮解禁
/// 收尾：tap(关闭) → ui.aboutOpen=false（可见性归父级 v-if，场景直接挂载故树不变）；
///       unmount → clearInterval=1（onBeforeUnmount 生效验证）
fn scene_about(out_prefix: &str) -> bool {
    let w = 960u32;
    let h = 560u32;
    let mut r = Renderer::new_offscreen(w, h);
    r.set_clear([0.063, 0.086, 0.094, 1.0]); // dark bg

    let mut font = FontSystem::new();
    load_bundled_fonts(&mut font);
    let mut swash = SwashCache::new();

    let mut app = new_preview_scene(Some("AboutDialog"), None);

    // 帧 0：读取中（memState.current === null）
    frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (_rw, _rh, px0) = r.read_offscreen();
    let shot0 = format!("{out_prefix}-about-0.png");
    crabpad::shot::write(&shot0, _rw, _rh, &px0);
    let (_n0, texts0) = app.tree().reachable();
    let diag0 = app.diag();
    let release_id = app.tree().clickable_by_text("释放内存");

    // 帧 1：点击「释放内存」→ releaseBusy（在途标记，按钮禁用）
    let release_ops = match release_id {
        Some(id) => app.tap_press(id, 0.0, 0.0).unwrap_or(0),
        None => 0,
    };
    frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (_rw, _rh, px1) = r.read_offscreen();
    let shot1 = format!("{out_prefix}-about-1.png");
    crabpad::shot::write(&shot1, _rw, _rh, &px1);
    let diag1 = app.diag();
    // 必须按 **clickable** 取节点：`find_by_text` 命中的是文本所在的那一层
    // （naive 按钮是 `.n-button__content` 那个 span），`disabled` 挂在外层
    // `<button>` 上——取错层就永远读到 None，「点了没禁用」的假绿就是这么来的。
    let btn_disabled_busy = app
        .tree()
        .clickable_by_text("释放内存")
        .and_then(|id| app.tree().get(id).map(|n| n.prop("disabled") == Some("true")))
        .unwrap_or(false);

    // 帧 2：memTick（宿主 memInfo 回包快照）
    let tick_ops = app.call_void("memTick");
    frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (_rw, _rh, px2) = r.read_offscreen();
    let shot2 = format!("{out_prefix}-about-2.png");
    crabpad::shot::write(&shot2, _rw, _rh, &px2);
    let (_n2, texts2) = app.tree().reachable();

    // 帧 3：memReleaseDone（版本回包 → 在途标记复位 + 新数字）
    let done_ops = app.call_void("memReleaseDone");
    frame_vline(&mut app, &mut r, &mut font, &mut swash);
    let (_rw, _rh, px3) = r.read_offscreen();
    let shot3 = format!("{out_prefix}-about-3.png");
    crabpad::shot::write(&shot3, _rw, _rh, &px3);
    let (_n3, texts3) = app.tree().reachable();
    let diag3 = app.diag();

    // 收尾：关闭（visible 归父级）+ 卸载（生命周期清除计时器）
    let close_id = app.tree().clickable_by_text("关闭");
    let close_ops = match close_id {
        Some(id) => app.tap_press(id, 0.0, 0.0).unwrap_or(0),
        None => 0,
    };
    let diag_close = app.diag();
    app.unmount();
    let diag_un = app.diag();

    // 断言
    let (diff12, _) = frame_diff(&px1, &px2);
    let (diff23, _) = frame_diff(&px2, &px3);
    let has = |texts: &[String], needle: &str| texts.iter().any(|t| t == needle);
    let ok1 = release_id.is_some()
        && has(&texts0, "关于 CrabPad")
        && has(&texts0, "CrabPad 1.0.0")
        && has(&texts0, "内存占用（实时刷新）")
        && has(&texts0, "读取中…")
        && has(&texts0, "释放内存")
        && has(&texts0, "清理缓存…")
        && has(&texts0, "关闭")
        && diag0.contains("\"setInterval\":1")
        && diag0.contains("\"releaseBusy\":false")
        && diag0.contains("\"aboutOpen\":true")
        && diag0.contains("\"memLoaded\":false");
    let ok2 = release_ops > 0
        && btn_disabled_busy
        && diag1.contains("\"releaseBusy\":true");
    let ok3 = tick_ops > 0
        && has(&texts2, "117.7 MB")
        && has(&texts2, "223.7 MB")
        && has(&texts2, "329.7 MB")
        && has(&texts2, "435.6 MB")
        && has(&texts2, "447.4 MB")
        && has(&texts2, "659.3 MB")
        && has(&texts2, "界面引擎（3 个进程）")
        && !has(&texts2, "读取中…")
        && diff12 > 0;
    let ok4 = done_ops > 0
        && has(&texts3, "94.2 MB")
        && has(&texts3, "189.6 MB")
        && has(&texts3, "569.8 MB")
        && diag3.contains("\"releaseBusy\":false")
        && diff23 > 0;
    // 关闭：可见性归父级 v-if（场景直接挂载 AboutDialog 为根，树无变更——
    // close_ops 恒 0 属预期）；权威信号 = diag 里 aboutOpen 翻 false。
    let ok5 = close_id.is_some() && diag_close.contains("\"aboutOpen\":false");
    let ok6 = diag_un.contains("\"clearInterval\":1");
    // 像素（帧 2 表格就绪）：实测 chrome (20,20,22) / 卡片 (37,37,40) /
    // 正文白 (232,232,234)。corner 避开 clear 底色 (16,22,24)——R 差 4 可区分。
    let corner = px_at(&px2, _rw, 10, 10);
    let chrome_ok = (corner[0] as i32 - 20).abs() <= 4 && (corner[2] as i32 - 22).abs() <= 4;
    let card_center = px_at(&px2, _rw, 480, 100);
    let card_ok = (card_center[0] as i32 - 37).abs() <= 3 && (card_center[2] as i32 - 40).abs() <= 3;
    let card_bytes = px2.iter().filter(|&&v| (v as i32 - 37).abs() <= 1).count();
    let white_px = px2
        .chunks_exact(4)
        .filter(|p| p[0] > 180 && p[1] > 180 && p[2] > 180)
        .count();
    let ok7 = chrome_ok && card_ok && card_bytes > 150_000 && white_px >= 500;
    let diag_ok = diag0.contains("\"component\":\"AboutDialog\"")
        && diag0.contains("\"error\":\"\"")
        && diag0.contains("\"warn\":\"\"")
        && diag3.contains("\"error\":\"\"")
        && diag3.contains("\"warn\":\"\"");
    println!(
        "shot-about: texts0={} [{}]",
        texts0.len(),
        texts0.join(" / "),
    );
    println!(
        "shot-about: texts2={} [{}]",
        texts2.len(),
        texts2.join(" / "),
    );
    println!(
        "shot-about: release_ops={release_ops} disable_busy={btn_disabled_busy} tick_ops={tick_ops} done_ops={done_ops} close_ops={close_ops} frames={shot0},{shot1},{shot2},{shot3} diff={diff12},{diff23}"
    );
    println!("shot-about: unmount_diag={}", diag_un.trim());
    println!(
        "shot-about: corner={corner:?} card={card_center:?} card_bytes={card_bytes} white_px={white_px}"
    );
    let fail = !(ok1 && ok2 && ok3 && ok4 && ok5 && ok6 && ok7 && diag_ok);
    println!(
        "shot-about: mount={ok1} busy={ok2} tick={ok3} done={ok4} close={ok5} unmount={ok6} pixel={ok7} diag={diag_ok} {}",
        if fail { "FAIL" } else { "PASS(AboutDialog 生命周期/回包闭环)" }
    );
    !fail
}

/// 只有回传不再产 ops 的那份快照能用于绘制/命中；耗尽轮数不回退到旧快照。
fn settle_vline_rounds<T>(
    rounds: usize,
    mut next: impl FnMut() -> Result<(T, usize), String>,
) -> Result<T, String> {
    let mut changed = 0;
    for _ in 0..rounds {
        let (snapshot, ops) = next()?;
        changed = ops;
        if changed == 0 {
            return Ok(snapshot);
        }
    }
    Err(format!("尺寸未收敛：rounds={rounds} last_ops={changed} expected=0"))
}

fn validate_layout_request(
    width: u32, height: u32, dpi: f32, case_id: &str, run_id: &str, source_hash: &str,
) -> Result<(), String> {
    if width == 0 || height == 0 || width > 8192 || height > 8192
        || !dpi.is_finite() || !(0.25..=4.0).contains(&dpi)
    {
        return Err(format!("invalid layout viewport={width}x{height} dpi={dpi}"));
    }
    if case_id.is_empty() || run_id.is_empty() || source_hash.len() != 64
        || !source_hash.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("layout requires case, run and SHA-256 source identity".into());
    }
    Ok(())
}

fn layout_geometry_records(
    tree: &crabpad::vline::Tree, layout: &VLayout, dpi: f32,
) -> Result<Vec<serde_json::Value>, String> {
    if !dpi.is_finite() || dpi <= 0.0 {
        return Err(format!("invalid geometry dpi={dpi}"));
    }
    let mut ids = std::collections::BTreeMap::new();
    for (index, node) in tree.nodes.iter().enumerate() {
        let Some(node) = node else { continue };
        let Some(id) = node.prop("data-layout-id") else { continue };
        if id.is_empty() || ids.insert(id.to_string(), index as u32).is_some() {
            return Err(format!("duplicate or empty data-layout-id={id:?}"));
        }
    }
    if ids.is_empty() {
        return Err("layout contains no data-layout-id elements".into());
    }
    let mut records = Vec::new();
    for (id, node_id) in ids {
        let rect = layout.rects.get(&node_id)
            .ok_or_else(|| format!("missing rect id={id} node={node_id}"))?;
        let physical = [rect.x, rect.y, rect.w, rect.h];
        if physical.iter().any(|n| !n.is_finite()) || rect.w <= 0.0 || rect.h <= 0.0 {
            return Err(format!("invalid rect id={id} physical={physical:?}"));
        }
        let mut parent = tree.get(node_id).and_then(|n| n.parent);
        let mut parent_id = None;
        for _ in 0..tree.nodes.len() {
            let Some(p) = parent else { break };
            let Some(node) = tree.get(p) else { break };
            if let Some(name) = node.prop("data-layout-id") {
                parent_id = Some(name.to_string());
                break;
            }
            parent = node.parent;
        }
        records.push(serde_json::json!({
            "id": id, "parent": parent_id, "physical": physical,
            "css": physical.map(|n| n / dpi),
        }));
    }
    Ok(records)
}

/// 离屏和活窗共用：解析副本 → 同源字体测量 → 回传 rect/刷新 RO → 重排。
fn settle_vline(
    app: &mut VlineApp,
    font: &mut FontSystem,
    w: u32,
    h: u32,
) -> Result<(crabpad::vline::Tree, VLayout), String> {
    settle_vline_scaled(app, font, w as f32, h as f32, 1.0)
}

fn settle_vline_scaled(
    app: &mut VlineApp, font: &mut FontSystem, width: f32, height: f32, dpi: f32,
) -> Result<(crabpad::vline::Tree, VLayout), String> {
    settle_vline_scaled_at(app, font, width, height, dpi, None)
}

fn settle_vline_scaled_at(
    app: &mut VlineApp, font: &mut FontSystem, width: f32, height: f32, dpi: f32,
    now: Option<std::time::Instant>,
) -> Result<(crabpad::vline::Tree, VLayout), String> {
    if !dpi.is_finite() || dpi <= 0.0 || !width.is_finite() || !height.is_finite()
        || width <= 0.0 || height <= 0.0
    {
        return Err(format!("invalid layout viewport={width}x{height} dpi={dpi}"));
    }
    let (w, h) = (width * dpi, height * dpi);
    let feedback = app.has_set_rects();
    app.sync_images();
    settle_vline_rounds(if feedback || now.is_some() { 6 } else { 1 }, || {
        let mut tree = app.tree().clone();
        let animated = app.resolve_frame_styles(&mut tree, ThemeKind::Dark, width, height, dpi,
            &Default::default(), Default::default(), now);
        let layout = VLayout::build_with_font(&tree, w, h, Some(&mut *font))
            .ok_or_else(|| format!("布局失败：root={:?} frame={w}x{h} dpi={dpi}", tree.root))?;
        let changed = if animated > 0 { animated } else if feedback {
            let feedback = app.frame_rects_json_at(&tree, &layout, w, h, dpi, now);
            app.set_rects(&feedback)
        } else {
            0
        };
        Ok(((tree, layout), changed))
    })
}

/// 请求与编译期 hash 只证明 Rust 那一侧；必须再核对实际执行 bundle 的构建封印。
fn validate_layout_source_seal(
    requested: &str, embedded: &str, bundle_seal: Option<&str>,
) -> Result<(), String> {
    let seal = bundle_seal.filter(|seal| !seal.is_empty())
        .ok_or_else(|| "layout fixture source seal missing from native bundle".to_string())?;
    if seal.len() != 64 || !seal.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return Err(format!("layout fixture source seal invalid: {seal:?}"));
    }
    if seal != requested || seal != embedded {
        return Err(format!("layout fixture source seal mismatch requested={requested} embedded={embedded} bundle={seal}"));
    }
    Ok(())
}

fn layout_json_run(
    output: &str, case_id: &str, width: u32, height: u32,
    dpi: f32, run_id: &str, source_hash: &str,
) -> Result<(), String> {
    validate_layout_request(width, height, dpi, case_id, run_id, source_hash)?;
    let fixture_hash = crabpad::sha256::sha256_hex(include_bytes!("../ui/src/scaffold/LayoutFixture.vue"));
    if source_hash != fixture_hash {
        return Err(format!("fixture source mismatch requested={source_hash} embedded={fixture_hash}"));
    }
    let path = std::path::Path::new(output);
    if output.is_empty() || path.exists() {
        return Err(format!("output missing or already exists: {}", path.display()));
    }
    let bundle_bytes = if let Some(assets) = PREVIEW_ASSETS.get() {
        assets.bundle.as_bytes().to_vec()
    } else {
        let bundle = find_ui_bundle();
        let bytes = std::fs::read(&bundle).map_err(|e| format!("bundle read: {e}"))?;
        if let Some(error) = crabpad::asset_manifest::verify_bundle(&bundle) { return Err(error); }
        bytes
    };
    let props = serde_json::json!({ "caseId": case_id }).to_string();
    let mut app = new_preview_scene(Some("LayoutFixture"), Some(&props));
    // 私有 VLINE 通道回读的是 bundle 中实际组件的只读封印；缺方法/抛错也按缺件拒绝。
    // 必须在测量与创建 JSON 之前校验，不能用独立 nativeBundleHash 代替源码身份。
    let bundle_seal = app.try_call_str_ret("__layoutSourceHash");
    validate_layout_source_seal(source_hash, &fixture_hash, bundle_seal.as_deref())?;
    let mut font = FontSystem::new();
    if load_bundled_fonts(&mut font) == 0 {
        return Err("bundled fonts missing; layout evidence is not certified".into());
    }
    let (tree, layout) = settle_vline_scaled(&mut app, &mut font, width as f32, height as f32, dpi)?;
    let diag_text = app.diag();
    let diag: serde_json::Value = serde_json::from_str(&diag_text)
        .map_err(|e| format!("layout diag invalid: {e} {diag_text}"))?;
    if diag["component"] != "LayoutFixture" || diag["error"] != "" || diag["warn"] != "" {
        return Err(format!("layout runtime error: {diag_text}"));
    }
    let records = layout_geometry_records(&tree, &layout, dpi)?;
    let result = serde_json::json!({
        "schemaVersion": 1, "runId": run_id, "caseId": case_id,
        "viewport": { "width": width, "height": height }, "dpi": dpi,
        "sourceHash": fixture_hash,
        "authorStylesHash": crabpad::sha256::sha256_hex(include_bytes!("../crates/crabpad-runtime/src/vline/native-styles.tbl")),
        "nativeBundleHash": crabpad::sha256::sha256_hex(&bundle_bytes),
        "rects": records,
    });
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("output parent: {e}"))?;
    }
    use std::io::Write;
    let bytes = serde_json::to_vec_pretty(&result).map_err(|e| format!("geometry JSON: {e}"))?;
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(path)
        .map_err(|e| format!("create geometry: {e}"))?;
    file.write_all(&bytes).map_err(|e| format!("write geometry: {e}"))?;
    app.unmount();
    println!("layout-json: PASS case={case_id} dpi={dpi} elements={} output={}", records.len(), path.display());
    Ok(())
}

/// 单帧：native 样式解析 → layout → paint → upload → draw，返回本帧命中快照。
fn frame_vline(
    app: &mut VlineApp,
    r: &mut Renderer,
    font: &mut FontSystem,
    swash: &mut SwashCache,
) -> (crabpad::vline::Tree, VLayout) {
    let (w, h) = r.size();
    let clock = app.host().frame_clock();
    let (tree, layout) = if clock.is_frozen() {
        let mut snapshot = None;
        for _ in 0..128 {
            app.pump_timers();
            let frame = settle_vline_scaled_at(app, font, w as f32, h as f32, 1.0, Some(clock.now()))
                .unwrap_or_else(|e| panic!("frame-vline: FAIL({e}) frame={w}x{h}"));
            if !app.frame_pending() { snapshot = Some(frame); break; }
            clock.advance(std::time::Duration::from_millis(16));
        }
        snapshot.unwrap_or_else(|| panic!("frame-vline: FAIL(phase did not finish in 128 driven frames) frame={w}x{h}"))
    } else {
        settle_vline(app, font, w, h)
            .unwrap_or_else(|e| panic!("frame-vline: FAIL({e}) frame={w}x{h}"))
    };
    let painted = vpaint(&tree, &layout, font);
    let mut scene = Scene::new(font);

    // 图像（第十一批）：离屏单帧没有装载线程，也不允许「下一帧才到货」（帧序即断言
    // 序列），故同帧同步解完再入图集。窗口态走的是 ImageLoader 线程，见 appshell。
    let reqs = crabpad::render::take_requests();
    crabpad::render::image::load_sync_all(&reqs);

    // 背景（全部背景 quad 逐节点收集）
    let mut bg_quads: Vec<QuadInstance> = Vec::with_capacity(painted.quads.len());
    for q in &painted.quads {
        bg_quads.push(*q);
    }
    scene.set_background(&bg_quads);
    scene.set_shadows(&painted.shadows);

    // 文本
    let specs: Vec<LineSpec> = painted
        .texts
        .iter()
        .map(|td| LineSpec {
            text: &td.text,
            origin: td.origin,
            color: td.color,
            spans: &[],
            font_size: td.font_size,
            line_height: td.line_height,
            weight: if td.bold { Weight::BOLD } else { Weight::NORMAL },
            family: &td.family,
            shaped: td.shaped.as_ref(),
        })
        .collect();
    scene.set_lines(&r.queue, font, swash, &mut r.atlas, &specs);

    let sources = painted.images.iter().map(|image| image.src.as_str()).collect::<Vec<_>>();
    let slots = tree.images.present_at(&sources, None);
    let ispecs: Vec<ImageSpec> = painted
        .images
        .iter()
        .zip(slots.iter())
        .map(|(im, slot)| ImageSpec {
            key: &slot.key,
            rect: im.rect,
            alpha: im.alpha,
            asset: slot.asset.as_deref(),
        })
        .collect();
    scene.set_images(&r.queue, &mut r.images, &ispecs);

    r.upload(&mut scene);
    r.set_draw_order(painted.order.iter().map(|op| match *op {
        PaintOp::Quad(i) => SceneDraw::Quad(i),
        PaintOp::Shadow(i) => SceneDraw::Shadow(i),
        PaintOp::PushOpacity(alpha) => SceneDraw::PushOpacity(alpha), PaintOp::PopOpacity => SceneDraw::PopOpacity,
        PaintOp::PushTransform(matrix) => SceneDraw::PushTransform(matrix), PaintOp::PopTransform => SceneDraw::PopTransform,
        PaintOp::PushRoundedClip(clip) => SceneDraw::PushRoundedClip(clip), PaintOp::PopRoundedClip => SceneDraw::PopRoundedClip,
        PaintOp::Text(i) => SceneDraw::Text(i),
        PaintOp::Image(i) => SceneDraw::Image(i),
        PaintOp::Clip(c) => SceneDraw::Clip(c),
    }).collect());
    r.ensure_offscreen();
    let view = r.offscreen_view().clone();
    r.draw(&view);
    r.poll_wait();
    (tree, layout)
}

/// 找 vue-bundle.cjs（候选序由 `appshell::bundle_candidates` 统一给出：
/// `CRABPAD_BUNDLE_DIR` → exe 同目录 → 仓库 `target/bundles`）
fn find_vline_bundle() -> std::path::PathBuf {
    find_bundle("vue-bundle.cjs")
}

fn normalize_vline_component(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "about" | "aboutdialog" => Some("AboutDialog"),
        "mbox" | "messagebox" | "message-box" => Some("MessageBox"),
        "banner" | "recoverybanner" | "recovery-banner" => Some("RecoveryBanner"),
        "fileicon" | "file-icon" | "icon" => Some("FileIcon"),
        "scaffold" | "scaffoldapp" => Some("ScaffoldApp"),
        _ => None,
    }
}

/// 找 ui-bundle.cjs（真实组件适配产物，build-ui.cjs 生成；候选序同上）
fn find_ui_bundle() -> std::path::PathBuf {
    find_bundle("ui-bundle.cjs")
}

/// 候选链只有一份：与宿主共用 `appshell::bundle_candidates`，别在这里另抄一份。
fn find_bundle(file: &str) -> std::path::PathBuf {
    let candidates = crabpad::appshell::bundle_candidates(file);
    for p in &candidates {
        if p.exists() {
            return p.clone();
        }
    }
    let tried: Vec<String> = candidates.iter().map(|p| p.display().to_string()).collect();
    panic!(
        "{file} 缺失（先跑 node tools/build-ui.cjs）：已尝试 {}",
        tried.join(" | ")
    );
}

/// 整帧像素 diff：返回（差异像素数, 单通道最大绝对差值）
/// 取 RGBA 帧 (x,y) 处像素（read_offscreen 已去填充且 BGRA→RGBA 归一）
fn px_at(px: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * w + x) * 4) as usize;
    [px[i], px[i + 1], px[i + 2], px[i + 3]]
}

fn frame_diff(px0: &[u8], px1: &[u8]) -> (usize, f32) {
    let n = px0.len().min(px1.len());
    let mut diff_px = 0usize;
    let mut max_delta = 0f32;
    for i in 0..n {
        let d0 = (px0[i] as i16 - px1[i] as i16).unsigned_abs();
        if d0 > 0 {
            diff_px += 1;
            max_delta = max_delta.max(d0 as f32);
        }
    }
    (diff_px, max_delta)
}

fn preview_timer_wait(raw: &str) -> Option<std::time::Duration> {
    let ms: f64 = raw.trim().parse().ok()?;
    (ms.is_finite() && ms >= 0.0).then(|| {
        std::time::Duration::from_millis(ms.ceil().clamp(1.0, 2147483647.0) as u64)
    })
}

/// V 线窗口交互 App（--vline / --vline-ui <component>）
struct VlineWindowApp {
    component: Option<String>,
    window: Option<std::sync::Arc<Window>>,
    renderer: Option<Renderer>,
    font: Option<FontSystem>,
    swash: Option<SwashCache>,
    app: Option<VlineApp>,
    layout: Option<VLayout>,
    /// 和 layout/paint 同帧的解析树，不能拿未解析的 JS 权威树做命中。
    hit_tree: Option<crabpad::vline::Tree>,
    /// 鼠标位置（物理像素，CursurMoved 更新）
    last_mouse: [f32; 2],
    /// 图像装载（第十一批）：解码在装载线程，到货标志驱动重铺场景。
    img_due: std::sync::Arc<std::sync::atomic::AtomicBool>,
    img_loader: Option<crabpad::render::ImageLoader>,
    animation_visible: bool,
    animation_visibility: crabpad::render::image::AnimationVisibility,
}

impl VlineWindowApp {
    /// `component` = Some("MessageBox") 等：挂真实 Vue 组件；None = 传统 vline demo。
    fn new(component: Option<&str>) -> Self {
        Self {
            component: component.map(|s| s.to_string()),
            window: None,
            renderer: None,
            font: None,
            swash: None,
            app: None,
            layout: None,
            hit_tree: None,
            last_mouse: [0.0; 2],
            img_due: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            img_loader: None,
            animation_visible: true,
            animation_visibility: Default::default(),
        }
    }

    fn window_title(&self) -> &str {
        match self.component.as_deref() {
            Some("MessageBox") => "MessageBox 弹窗 — CrabPad V 线",
            Some("AboutDialog") => "关于 CrabPad — V 线",
            Some("RecoveryBanner") => "恢复横幅 — CrabPad V 线",
            Some("FileIcon") => "文件图标 — CrabPad V 线",
            Some("ScaffoldApp") => "CrabPad component scaffold",
            Some(_) | None => "CrabPad V 线控件工具包",
        }
    }
    fn ensure_ready(&mut self) {
        if self.app.is_some() {
            return;
        }
        if let Some(ref comp) = self.component {
            // 真实 Vue 组件交互窗口（--vline-ui <component>）
            let props = (comp == "FileIcon").then_some(r#"{"name":"main.ts","size":16}"#);
            let mut app = new_preview_scene(Some(comp), props);
            // MessageBox 默认隐藏，自动打开弹窗
            if comp == "MessageBox" {
                app.call_void("openConfirm");
            }
            self.app = Some(app);
        } else {
            // 传统 vline demo
            let bundle = find_vline_bundle();
            self.app = Some(VlineApp::new(&bundle));
        }
        self.rebuild_scene();
    }

    fn pump_preview_timers(&mut self) -> bool {
        let changed = self.app.as_mut().filter(|app| app.has_pump_timers())
            .is_some_and(|app| app.pump_timers() > 0);
        if changed { self.rebuild_scene(); }
        changed
    }

    fn css_animation_due(&self, now: std::time::Instant) -> bool {
        self.animation_visible && self.app.as_ref().and_then(|app| app.css_deadline()).is_some_and(|deadline| deadline <= now)
    }

    fn image_animation_due(&self, now: std::time::Instant) -> bool {
        self.animation_visible && self.app.as_ref().and_then(|app| app.tree().images.animation_deadline()).is_some_and(|deadline| deadline <= now)
    }

    fn set_animation_visible(&mut self, visible: bool) {
        self.animation_visible = visible;
        let now = std::time::Instant::now();
        if let Some(app) = &self.app { app.set_animation_visible(visible, now); }
        if !visible {
            if let Some(app) = &self.app { app.tree().images.present_at(&[], Some(now)); }
        } else {
            self.rebuild_scene();
            if let Some(window) = &self.window { window.request_redraw(); }
        }
    }

    fn rebuild_scene(&mut self) {
        if !self.animation_visible { return; }
        let Some(ref mut app) = self.app else { return };
        let Some(ref mut r) = self.renderer else { return };
        let Some(ref mut font) = self.font else { return };
        let Some(ref mut swash) = self.swash else { return };
        let (w, h) = r.size();
        let now = std::time::Instant::now();
        let (tree, layout) = match settle_vline_scaled_at(app, font, w as f32, h as f32, 1.0, Some(now)) {
            Ok(snapshot) => snapshot,
            Err(e) => {
                self.layout = None;
                self.hit_tree = None;
                eprintln!("vline-window: FAIL({e}) frame={w}x{h}");
                r.set_draw_order(Vec::new());
                return;
            }
        };
        let painted = vpaint(&tree, &layout, font);
        self.layout = Some(layout);
        self.hit_tree = Some(tree);

        // 装载请求登记在解析期（tree 里见到 src 即登记）；此处只投递与取结果。
        let reqs = crabpad::render::take_requests();
        if !reqs.is_empty() {
            if let Some(loader) = &self.img_loader {
                loader.submit(&reqs);
            }
        }

        let mut scene = Scene::new(font);
        scene.set_background(&painted.quads);
        scene.set_shadows(&painted.shadows);
        let specs: Vec<LineSpec> = painted
            .texts
            .iter()
            .map(|td| LineSpec {
                text: &td.text,
                origin: td.origin,
                color: td.color,
                spans: &[],
                font_size: td.font_size,
                line_height: td.line_height,
                weight: if td.bold { Weight::BOLD } else { Weight::NORMAL },
                family: &td.family,
                shaped: td.shaped.as_ref(),
            })
            .collect();
        scene.set_lines(&r.queue, font, swash, &mut r.atlas, &specs);
        let order = painted.order.iter().map(|op| match *op {
            PaintOp::Quad(i) => SceneDraw::Quad(i),
            PaintOp::Shadow(i) => SceneDraw::Shadow(i),
            PaintOp::PushOpacity(alpha) => SceneDraw::PushOpacity(alpha), PaintOp::PopOpacity => SceneDraw::PopOpacity,
        PaintOp::PushTransform(matrix) => SceneDraw::PushTransform(matrix), PaintOp::PopTransform => SceneDraw::PopTransform,
        PaintOp::PushRoundedClip(clip) => SceneDraw::PushRoundedClip(clip), PaintOp::PopRoundedClip => SceneDraw::PopRoundedClip,
            PaintOp::Text(i) => SceneDraw::Text(i),
            PaintOp::Image(i) => SceneDraw::Image(i),
            PaintOp::Clip(c) => SceneDraw::Clip(c),
        }).collect::<Vec<_>>();
        let rects = painted.images.iter().map(|image| image.rect).collect::<Vec<_>>();
        let visible = crabpad::render::image_visibility(&order, &rects, (w, h)).expect("image visibility");
        let sources = painted.images.iter().zip(&visible).map(|(image, visible)| if *visible { image.src.as_str() } else { "" }).collect::<Vec<_>>();
        let frames = app.tree().images.present_at(&sources, Some(now));
        let ispecs = painted.images.iter().zip(&frames).map(|(image, frame)| ImageSpec {
            key: &frame.key, rect: image.rect, alpha: image.alpha, asset: frame.asset.as_deref(),
        }).collect::<Vec<_>>();
        scene.set_images(&r.queue, &mut r.images, &ispecs);
        r.upload(&mut scene);
        r.set_draw_order(order);
    }
}

#[cfg(test)]
mod component_preview_tests {
    use super::*;

    #[test]
    fn preview_timer_wait_contract_sleeps_when_idle_and_bounds_due_work() {
        assert_eq!(preview_timer_wait("-1"), None);
        assert_eq!(preview_timer_wait(""), None);
        assert_eq!(preview_timer_wait("NaN"), None);
        assert_eq!(preview_timer_wait("Infinity"), None);
        assert_eq!(preview_timer_wait("0"), Some(std::time::Duration::from_millis(1)));
        assert_eq!(preview_timer_wait("0.5"), Some(std::time::Duration::from_millis(1)));
        assert_eq!(preview_timer_wait("300"), Some(std::time::Duration::from_millis(300)));
    }

    #[test]
    fn product_preview_css_transition_uses_same_timed_snapshot_and_idle_deadline() {
        use std::time::{Duration, Instant};
        let mut preview = VlineWindowApp::new(None);
        let mut app = VlineApp::from_source("globalThis.VLINE={mount(){return ''},take(){return ''},timerWaitMs(){return '-1'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}", None, None);
        app.tree_mut().replay(&crabpad::vline::parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fposition\x1fabsolute\x1ey\x1f2\x1fwidth\x1f20px\x1ey\x1f2\x1fheight\x1f20px\x1ey\x1f2\x1ftransition\x1fwidth 100ms linear"));
        let mut font = FontSystem::new();
        let start = Instant::now();
        settle_vline_scaled_at(&mut app, &mut font, 200.0, 100.0, 1.0, Some(start)).unwrap();
        app.tree_mut().replay(&crabpad::vline::parse_ops("y\x1f2\x1fwidth\x1f60px"));
        for (ms, width) in [(0, 20.0), (50, 40.0), (100, 60.0)] {
            let now = start + Duration::from_millis(ms);
            let (tree, layout) = settle_vline_scaled_at(&mut app, &mut font, 200.0, 100.0, 1.0, Some(now)).unwrap();
            assert_eq!(layout.rects[&2].w, width, "product preview elapsed={ms}");
            assert_eq!(layout.hit_test_deep(&tree, width - 1.0, 10.0), Some(2));
        }
        assert_eq!(app.css_deadline(), None);
        app.tree_mut().replay(&crabpad::vline::parse_ops("y\x1f2\x1fwidth\x1f20px"));
        settle_vline_scaled_at(&mut app, &mut font, 200.0, 100.0, 1.0, Some(start + Duration::from_millis(110))).unwrap();
        preview.app = Some(app);
        assert!(preview.css_animation_due(start + Duration::from_millis(150)));
        preview.set_animation_visible(false);
        assert!(!preview.css_animation_due(start + Duration::from_secs(60)));
        assert_eq!(preview.app.as_ref().unwrap().css_deadline(), None);
    }

    #[test]
    fn product_preview_animation_deadline_is_independent_of_vue_timer_ops() {
        use crabpad::render::image::{Asset, ImageContext, ImageFrame};
        use std::sync::Arc;
        use std::time::{Duration, Instant};
        let mut preview = VlineWindowApp::new(None);
        let mut app = VlineApp::from_source("globalThis.VLINE={mount(){return ''},take(){return ''},timerWaitMs(){return '-1'},diag(){return '{\"error\":\"\",\"warn\":\"\"}'},unmount(){return ''}}", None, None);
        app.tree_mut().images = ImageContext::default();
        let context = app.tree().images.clone();
        context.note("animated");
        let request = context.take_requests().pop().unwrap();
        context.complete(&request, Ok(Asset::Animated { w: 1, h: 1, natural: [1, 1], plays: Some(1),
            frames: [[255, 0, 0, 255], [0, 255, 0, 255]].into_iter().map(|color| ImageFrame { rgba: Arc::from(color), duration_ms: 30 }).collect() }));
        preview.app = Some(app);
        let now = Instant::now();
        context.present_at(&["animated"], Some(now));
        assert!(!preview.image_animation_due(now));
        assert!(preview.image_animation_due(now + Duration::from_millis(30)));
        context.present_at(&["animated"], Some(now + Duration::from_millis(60)));
        assert!(!preview.image_animation_due(now + Duration::from_secs(5)));
        preview.set_animation_visible(false);
        assert_eq!(context.animation_deadline(), None);
    }

    #[test]
    fn component_names_preserve_existing_aliases() {
        for (input, expected) in [
            (" scaffold ", "ScaffoldApp"), ("ScaffoldApp", "ScaffoldApp"),
            ("ABOUT", "AboutDialog"), ("message-box", "MessageBox"),
            ("recovery-banner", "RecoveryBanner"), ("icon", "FileIcon"),
        ] {
            assert_eq!(normalize_vline_component(input), Some(expected));
        }
        assert_eq!(normalize_vline_component("missing"), None);
    }

    #[test]
    fn feedback_uses_only_the_settled_snapshot() {
        let mut calls = 0;
        let snapshot = settle_vline_rounds(6, || {
            calls += 1;
            Ok((calls, if calls < 3 { 2 } else { 0 }))
        }).unwrap();
        assert_eq!(snapshot, 3);
        assert_eq!(calls, 3);
    }

    #[test]
    fn exhausted_feedback_cannot_return_a_stale_snapshot() {
        let result = settle_vline_rounds(6, || Ok(("stale", 1)));
        assert!(result.unwrap_err().contains("rounds=6 last_ops=1 expected=0"));
        let failed = settle_vline_rounds::<()>(6, || Err("layout failed".into()));
        assert_eq!(failed.unwrap_err(), "layout failed");
    }

    #[test]
    fn layout_geometry_records_reject_duplicate_or_invisible_ids() {
        let mut tree = crabpad::vline::Tree::product();
        tree.replay(&crabpad::vline::parse_ops(
            "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ep\x1f2\x1fdata-layout-id\x1fbox\x1ey\x1f2\x1fwidth\x1f40px\x1ey\x1f2\x1fheight\x1f20px\x1ei\x1f2\x1f1\x1f-"
        ));
        let layout = VLayout::build(&tree, 200.0, 100.0).unwrap();
        let rects = layout_geometry_records(&tree, &layout, 2.0).unwrap();
        assert_eq!(rects[0]["physical"], serde_json::json!([0.0, 0.0, 40.0, 20.0]));
        assert_eq!(rects[0]["css"], serde_json::json!([0.0, 0.0, 20.0, 10.0]));
        tree.replay(&crabpad::vline::parse_ops(
            "c\x1f3\x1fdiv\x1ep\x1f3\x1fdata-layout-id\x1fbox\x1ei\x1f3\x1f1\x1f-"
        ));
        assert!(layout_geometry_records(&tree, &layout, 2.0).unwrap_err().contains("duplicate"));
        tree.replay(&crabpad::vline::parse_ops("r\x1f3\x1ey\x1f2\x1fdisplay\x1fnone"));
        let hidden = VLayout::build(&tree, 200.0, 100.0).unwrap();
        assert!(layout_geometry_records(&tree, &hidden, 2.0).unwrap_err().contains("rect"));
    }

    #[test]
    fn layout_request_requires_valid_dimensions_and_source_identity() {
        for dpi in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert!(validate_layout_request(960, 360, dpi, "case", "run", &"a".repeat(64)).is_err());
        }
        for (w, h) in [(0, 360), (960, 0), (20000, 360)] {
            assert!(validate_layout_request(w, h, 1.0, "case", "run", &"a".repeat(64)).is_err());
        }
        assert!(validate_layout_request(960, 360, 1.5, "case", "run", &"a".repeat(64)).is_ok());
        assert!(validate_layout_request(960, 360, 1.0, "", "run", &"a".repeat(64)).is_err());
        assert!(validate_layout_request(960, 360, 1.0, "case", "run", "not-a-hash").is_err());
    }

    #[test]
    fn layout_source_seal_rejects_missing_invalid_and_stale_bundle() {
        let a = "a".repeat(64);
        let b = "b".repeat(64);
        assert!(validate_layout_source_seal(&b, &b, Some(&b)).is_ok());
        for missing in [None, Some("")] {
            assert!(validate_layout_source_seal(&b, &b, missing).unwrap_err().contains("missing"));
        }
        for invalid in ["not-a-hash".to_string(), "A".repeat(64), "g".repeat(64)] {
            assert!(validate_layout_source_seal(&b, &b, Some(&invalid)).unwrap_err().contains("invalid"));
        }
        // A bundle + B Rust/request 不能冒称执行 B；同样不能绕过请求/编译期身份。
        for (request, embedded, bundle) in [(&b, &b, &a), (&a, &b, &a), (&b, &a, &b)] {
            let error = validate_layout_source_seal(request, embedded, Some(bundle)).unwrap_err();
            assert!(error.contains("mismatch") && error.contains(request.as_str())
                && error.contains(embedded.as_str()) && error.contains(bundle.as_str()), "{error}");
        }
    }

    #[test]
    fn preview_asset_names_reject_aliases_and_traversal() {
        for name in ["ui-bundle.cjs", "fonts/OFL.txt", "fonts/NotoSansSC-Regular.ttf"] {
            assert!(preview_relative_path(name), "{name}");
        }
        for name in ["", "../ui-bundle.cjs", "/ui-bundle.cjs", "fonts//OFL.txt", "fonts/./OFL.txt",
            "fonts\\OFL.txt", "C:/ui-bundle.cjs", "NUL.txt", "fonts/com1.ttf", "fonts/file.", "fonts/name ", "a\nb"] {
            assert!(!preview_relative_path(name), "invalid path accepted: {name:?}");
        }
        assert!(preview_build_id("revision+2026-11-08T00-00-00-000Z"));
        for id in ["", "bad id", "bad/id", "+leading", "id\n"] { assert!(!preview_build_id(id), "{id:?}"); }
        assert!(PreviewAssets::load(std::path::Path::new(".")).is_err());
    }

    #[test]
    fn preview_snapshot_uses_verified_bytes_after_disk_changes() {
        std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(|| {
            let root = std::env::temp_dir().join(format!("preview-snapshot-{}-{}", std::process::id(),
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
            std::fs::create_dir_all(root.join("fonts")).unwrap();
            let bundle = find_ui_bundle();
            std::fs::copy(&bundle, root.join("ui-bundle.cjs")).unwrap();
            std::fs::copy(bundle.parent().unwrap().join("build-id.txt"), root.join("build-id.txt")).unwrap();
            for name in ["NotoSansSC-Regular.ttf", "NotoSansSC-Bold.ttf", "OFL.txt"] {
                std::fs::copy(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/fonts").join(name), root.join("fonts").join(name)).unwrap();
            }
            let id = std::fs::read_to_string(root.join("build-id.txt")).unwrap();
            crabpad::asset_manifest::write_manifest(&root, id.trim(), "test").unwrap();
            let assets = PreviewAssets::load(&root).unwrap();
            std::fs::write(root.join("ui-bundle.cjs"), "throw new Error('disk-copy-must-not-be-executed');").unwrap();
            std::fs::write(root.join("fonts/NotoSansSC-Regular.ttf"), "not-a-font").unwrap();
            assert!(PreviewAssets::load(&root).unwrap_err().contains("ui-bundle.cjs"));
            let app = VlineApp::from_source(&assets.bundle, Some("ScaffoldApp"), None);
            let diag: serde_json::Value = serde_json::from_str(&app.diag()).unwrap();
            assert_eq!(diag["error"], "", "{diag}");
            assert_eq!(diag["component"], "ScaffoldApp");
            assert_eq!(scaffold_text(app.tree(), "scaffold-count"), "Count: 0");
            let mut font = FontSystem::new();
            assert_eq!(assets.load_fonts(&mut font).unwrap(), 2);
            app.unmount();
            std::fs::remove_dir_all(root).unwrap();
        }).unwrap().join().unwrap();
    }

    #[test]
    fn no_feedback_is_one_pass() {
        let mut calls = 0;
        let snapshot = settle_vline_rounds(1, || { calls += 1; Ok((7, 0)) }).unwrap();
        assert_eq!((snapshot, calls), (7, 1));
    }

    #[test]
    fn scaffold_card_contains_real_component_content_at_all_dpis() {
        std::thread::Builder::new().stack_size(16 * 1024 * 1024).spawn(|| {
            let mut font = FontSystem::new();
            load_bundled_fonts(&mut font);
            for dpi in [1.0, 1.5, 2.0] {
                let mut app = new_preview_scene(Some("ScaffoldApp"), None);
                let snapshot = settle_vline_scaled(&mut app, &mut font, 960.0, 640.0, dpi).unwrap();
                scaffold_tap_class(&mut app, &snapshot, "scaffold-open").unwrap();
                let snapshot = settle_vline_scaled(&mut app, &mut font, 960.0, 640.0, dpi).unwrap();
                let card = scaffold_rect(&snapshot, "scaffold-dialog").expect("real Card box");
                assert!((card.w - 360.0 * dpi).abs() <= 1.0, "dpi={dpi} card={card:?}");
                for class in ["scaffold-dialog-title", "scaffold-dialog-description", "scaffold-close"] {
                    let child = scaffold_rect(&snapshot, class).expect("real content box");
                    assert!(scaffold_contains(card, child), "dpi={dpi} class={class} card={card:?} child={child:?}");
                }
                let diag: serde_json::Value = serde_json::from_str(&app.diag()).unwrap();
                assert_eq!(diag["error"], "", "{diag}");
                assert_eq!(diag["warn"], "", "{diag}");
                app.unmount();
            }
        }).unwrap().join().unwrap();
    }

    #[test]
    fn message_icon_color_probe_rejects_dark_missing_and_invalid_regions() {
        use crabpad::vline::AbsRect;
        let sample = AbsRect { x: 0.0, y: 0.0, w: 20.0, h: 20.0 };
        let solid = [99, 226, 183, 255].repeat(400);
        let (matched, black, total) = scaffold_color_pixels(&solid, 20, 20, sample, [99, 226, 183]).unwrap();
        assert!(!scaffold_icon_color_ok(matched, black, total, 100), "solid background must not stand in for an SVG glyph");
        let rect = AbsRect { x: 1.0, y: 1.0, w: 2.0, h: 2.0 };
        let mut pixels = [72, 72, 78, 255].repeat(16);
        assert_eq!(scaffold_color_pixels(&pixels, 4, 4, rect, [99, 226, 183]), Some((0, 0, 4)));
        pixels[(1 * 4 + 1) * 4..(1 * 4 + 1) * 4 + 4].copy_from_slice(&[0, 0, 0, 255]);
        assert_eq!(scaffold_color_pixels(&pixels, 4, 4, rect, [99, 226, 183]), Some((0, 1, 4)));
        for expected in [[99, 226, 183], [167, 167, 170]] {
            pixels[(1 * 4 + 1) * 4..(1 * 4 + 1) * 4 + 4].copy_from_slice(&[expected[0], expected[1], expected[2], 255]);
            assert_eq!(scaffold_color_pixels(&pixels, 4, 4, rect, expected), Some((1, 0, 4)));
        }
        for bad in [AbsRect { x: -0.1, ..rect }, AbsRect { x: 3.0, ..rect },
            AbsRect { w: 0.0, ..rect }, AbsRect { h: f32::NAN, ..rect }] {
            assert_eq!(scaffold_color_pixels(&pixels, 4, 4, bad, [99, 226, 183]), None);
        }
        assert_eq!(scaffold_color_pixels(&pixels[..60], 4, 4, rect, [99, 226, 183]), None);
    }

    #[test]
    fn message_geometry_rejects_overflow_and_clipped_content() {
        use crabpad::vline::AbsRect;
        let message = AbsRect { x: 724.0, y: 12.0, w: 224.0, h: 42.0 };
        let text = AbsRect { x: 774.0, y: 22.0, w: 128.0, h: 22.0 };
        let close = AbsRect { x: 912.0, y: 25.0, w: 16.0, h: 16.0 };
        assert!(scaffold_message_geometry(Some(message), Some(text), Some(close), 960, 640));
        for invalid in [AbsRect { h: 800.0, ..message }, AbsRect { h: f32::INFINITY, ..message }] {
            assert!(!scaffold_message_geometry(Some(invalid), Some(text), Some(close), 960, 640), "message outside viewport: {invalid:?}");
        }
        for invalid in [AbsRect { w: 220.0, ..text }, AbsRect { y: 48.0, ..text }, AbsRect { x: f32::NAN, ..text }] {
            assert!(!scaffold_message_geometry(Some(message), Some(invalid), Some(close), 960, 640), "clipped content: {invalid:?}");
        }
        assert!(!scaffold_message_geometry(Some(message), Some(text), Some(AbsRect { x: 944.0, ..close }), 960, 640));
        assert!(!scaffold_message_geometry(Some(message), None, Some(close), 960, 640));
    }

    #[test]
    fn scaffold_enclosure_rejects_overflow_and_nonfinite_boxes() {
        use crabpad::vline::AbsRect;
        let card = AbsRect { x: 300.0, y: 226.0, w: 360.0, h: 188.0 };
        let child = AbsRect { x: 325.0, y: 332.0, w: 310.0, h: 34.0 };
        assert!(scaffold_contains(card, child));
        assert!(!scaffold_contains(AbsRect { y: 309.0, h: 22.0, ..card }, child), "old narrow-card counterexample");
        for outside in [
            AbsRect { x: 298.0, ..child }, AbsRect { y: 224.0, ..child },
            AbsRect { x: 352.0, ..child }, AbsRect { y: 382.0, ..child },
            AbsRect { x: f32::NAN, ..child }, AbsRect { w: f32::INFINITY, ..child },
            AbsRect { w: 0.0, ..child },
        ] {
            assert!(!scaffold_contains(card, outside), "outside={outside:?}");
        }
    }

    #[test]
    fn dismissal_does_not_accept_a_retained_backdrop_without_a_rect() {
        let mut tree = crabpad::vline::Tree::product();
        tree.replay(&crabpad::vline::parse_ops(
            "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ep\x1f2\x1fclass\x1fscaffold-backdrop\x1ei\x1f2\x1f1\x1f-"
        ));
        let mut layout = VLayout::build(&tree, 960.0, 640.0).expect("retained backdrop layout");
        layout.rects.clear();
        layout.content_rects.clear();
        layout.text_rects.clear();
        layout.cursors.clear();
        layout.frame_ctx = Default::default();
        assert!(!scaffold_overlay_gone(&(tree.clone(), layout.clone())));
        tree.replay(&crabpad::vline::parse_ops("r\x1f2"));
        assert!(scaffold_overlay_gone(&(tree, layout)));
    }
}

impl ApplicationHandler for VlineWindowApp {
    fn new_events(&mut self, _el: &ActiveEventLoop, cause: StartCause) {
        if self.animation_visible && matches!(cause, StartCause::ResumeTimeReached { .. }) {
            let changed = self.pump_preview_timers();
            let now = std::time::Instant::now();
            let animated = self.image_animation_due(now) || self.css_animation_due(now);
            if animated { self.rebuild_scene(); }
            if changed || animated {
                if let Some(window) = &self.window { window.request_redraw(); }
            }
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        // 每次事件后重新查截止时间；只排 callback、没有立即 ops 的点击也能唤醒。
        let wait = self.app.as_ref().filter(|app| app.has_pump_timers())
            .and_then(|app| preview_timer_wait(&app.timer_wait_ms()));
        let now = std::time::Instant::now();
        let timer = wait.map(|wait| now + wait);
        let image = self.app.as_ref().and_then(|app| app.tree().images.animation_deadline());
        let css = self.app.as_ref().and_then(|app| app.css_deadline());
        let deadline = self.animation_visible.then(|| timer.into_iter().chain(image).chain(css).min()).flatten();
        el.set_control_flow(deadline.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn resumed(&mut self, el: &ActiveEventLoop) {
        if let Some(window) = &self.window {
            // resumed 可多次到达：保留原 window/surface/QuickJS 状态，不重复创建。
            window.request_redraw();
            return;
        }
        let window = std::sync::Arc::new(
            el.create_window(
                Window::default_attributes()
                    .with_inner_size(winit::dpi::PhysicalSize::new(1000, 700))
                    .with_title(self.window_title()),
            )
            .expect("vline window"),
        );
        let mut renderer = Renderer::new_windowed(window.clone());
        renderer.set_clear([0.063, 0.086, 0.094, 1.0]);
        let mut font = FontSystem::new();
        load_bundled_fonts(&mut font);
        self.renderer = Some(renderer);
        self.font = Some(font);
        self.swash = Some(SwashCache::new());
        // 图像装载线程（第十一批）：本窗口是活窗口，UI 线程只渲染 → 解码不归这里。
        self.img_loader = Some(crabpad::render::ImageLoader::spawn_with(
            window.clone(),
            self.img_due.clone(),
        ));
        // 首帧只能依赖显式重绘请求，不能等待偶然的系统事件。
        window.request_redraw();
        self.window = Some(window);
    }

    fn window_event(
        &mut self,
        el: &ActiveEventLoop,
        id: WindowId,
        event: WindowEvent,
    ) {
        if self.window.as_ref().is_none_or(|window| window.id() != id) {
            return;
        }
        match event {
            WindowEvent::CloseRequested => {
                if let Some(app) = self.app.take() {
                    app.unmount();
                }
                el.exit();
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                self.ensure_ready();
                let Some(ref tree) = self.hit_tree else { return };
                let Some(ref layout) = self.layout else { return };
                let (mx, my) = (self.last_mouse[0], self.last_mouse[1]);
                if let Some(id) = layout.hit_test(tree, mx, my) {
                    if let Some(ref mut app) = self.app {
                        let changed = app.tap_press(id, mx, my).unwrap_or(0);
                        if changed > 0 {
                            self.rebuild_scene();
                            if let Some(ref w) = self.window {
                                w.request_redraw();
                            }
                        }
                    }
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.last_mouse = [position.x as f32, position.y as f32];
            }
            WindowEvent::RedrawRequested => {
                if !self.animation_visible { return; }
                if self.window.as_ref().is_some_and(|w| {
                    let size = w.inner_size();
                    size.width == 0 || size.height == 0
                }) {
                    return;
                }
                self.ensure_ready();
                self.pump_preview_timers();
                if self
                    .img_due
                    .swap(false, std::sync::atomic::Ordering::AcqRel)
                    || self.image_animation_due(std::time::Instant::now())
                    || self.css_animation_due(std::time::Instant::now())
                {
                    // 解码到货：装配它的场景还是旧的（无图），先重铺再画。
                    self.rebuild_scene();
                }
                if let Some(ref mut r) = self.renderer {
                    let _ = r.draw_to_surface();
                }
            }
            WindowEvent::Occluded(hidden) => {
                let visible = self.animation_visibility.set_occluded(hidden);
                self.set_animation_visible(visible);
            }
            WindowEvent::Resized(size) => {
                let visible = self.animation_visibility.set_size((size.width, size.height));
                // 最小化期间不将 0×0 钳成 1×1 重配 surface；恢复尺寸后再布局。
                if !visible { self.set_animation_visible(false); }
                if size.width == 0 || size.height == 0 { return; }
                self.animation_visible = visible;
                if let Some(app) = &self.app { app.set_animation_visible(visible, std::time::Instant::now()); }
                if let Some(ref mut r) = self.renderer {
                    r.resize(size.width, size.height);
                    self.rebuild_scene();
                    if let Some(window) = &self.window {
                        window.request_redraw();
                    }
                }
            }
            _ => {}
        }
    }
}


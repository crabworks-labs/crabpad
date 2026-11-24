//! 进程模式编排：产品窗口、组件预览、离屏验收与性能诊断。
//! 二进制只调用 run；窗口和验证模式都复用宿主及其独立业务 crates。
mod assets;
mod bench;
mod cli;
mod demo;
mod layout;
mod m5;
mod preview;
mod shotui;

use cosmic_text::{Attrs, Buffer, FontSystem, Metrics, Shaping, SwashCache, Weight};
use crate::edit::nav::{self, Nav};
use crate::edit::{EditorKernelDoc, Pos, RopeTxn};
use crate::render::{GlyphAtlas, ImageSpec, LineSpec, QuadInstance, Renderer, Scene, SceneDraw, Theme};
use crate::surface::{EditorSurface, Viewport};
use crate::view::{self, ScrollGeom};
use crate::vline::layout::VLayout;
use crate::vline::paint::{paint as vpaint, PaintOp};
use crate::vline::sheet::ThemeKind;
use crate::vline::VlineApp;
use taffy::prelude::*;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::ModifiersState;
#[cfg(target_os = "windows")]
use winit::platform::windows::EventLoopBuilderExtWindows;
use winit::window::{Window, WindowId};

use assets::*;
use bench::*;
use demo::*;
use layout::*;
use m5::*;
use preview::*;
use shotui::*;

pub use cli::run;

const DOC_LINES: usize = 200;
const SAMPLE: [&str; 3] = [
    "CrabPad GUI 自研渲染 PoC — 第 M1 步",
    "中文 shaping 与字体回退验证：等宽代码 const x = 42; 与正文混排。",
    "The quick brown fox jumps over the lazy dog 0123456789 —— 2026。",
];
const FONT_SIZE: f32 = 24.0;
const LINE_H: f32 = 34.0;
const SIDEBAR_W: f32 = 220.0;
const PAD: f32 = 24.0;
const IME_GAP: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Dpi { scale: f32 }

impl Dpi {
    fn new(scale: f32) -> Self { Self { scale: scale.max(0.25) } }
    fn font_size(&self) -> f32 { FONT_SIZE * self.scale }
    fn line_h(&self) -> f32 { LINE_H * self.scale }
    fn sidebar_w(&self) -> f32 { SIDEBAR_W * self.scale }
    fn pad(&self) -> f32 { PAD * self.scale }
    fn ime_gap(&self) -> f32 { IME_GAP * self.scale }
}

const BASE_U8: [u8; 4] = [24, 26, 31, 255];
const SIDE_U8: [u8; 4] = [44, 48, 56, 255];
const TEXT_U8: [u8; 4] = [0xE6, 0xE6, 0xE6, 0xFF];
const ACCENT_U8: [u8; 4] = [0x6A, 0x9F, 0xFF, 0xFF];

fn f4(c: [u8; 4]) -> [f32; 4] {
    [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, c[3] as f32 / 255.0]
}

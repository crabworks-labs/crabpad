//! 产品进程模式编排：CrabPad 应用整壳窗口（经 SDK `AppHost` 启动）与编辑器离屏性能基准。
mod bench;
mod cli;
mod m5;

use cosmic_text::{FontSystem, SwashCache, Weight};
use crate::appshell::load_bundled_fonts;
use crate::edit::Pos;
use crate::render::{LineSpec, QuadInstance, Renderer, Scene, Theme};
use crate::surface::{EditorSurface, Viewport};
use crate::view::{self, ScrollGeom};

use bench::*;
use m5::*;

pub use cli::run;

const FONT_SIZE: f32 = 24.0;
const LINE_H: f32 = 34.0;
const SIDEBAR_W: f32 = 220.0;
const PAD: f32 = 24.0;
const IME_GAP: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Dpi {
    scale: f32,
}

impl Dpi {
    fn new(scale: f32) -> Self {
        Self { scale: scale.max(0.25) }
    }
    fn font_size(&self) -> f32 { FONT_SIZE * self.scale }
    fn line_h(&self) -> f32 { LINE_H * self.scale }
    fn sidebar_w(&self) -> f32 { SIDEBAR_W * self.scale }
    fn pad(&self) -> f32 { PAD * self.scale }
    fn ime_gap(&self) -> f32 { IME_GAP * self.scale }
}

const BASE_U8: [u8; 4] = [24, 26, 31, 255];

fn f4(c: [u8; 4]) -> [f32; 4] {
    [
        c[0] as f32 / 255.0,
        c[1] as f32 / 255.0,
        c[2] as f32 / 255.0,
        c[3] as f32 / 255.0,
    ]
}

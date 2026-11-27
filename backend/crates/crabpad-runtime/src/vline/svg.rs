//! Finite SVG paint adapter for the inline Lucide glyphs used by the adapted Vue components.
//! It accepts only geometry and attributes needed by FileIcon and MessageBox; it never loads URLs.
//!
//! 支持 `fill`：路径/矩形/圆/椭圆/多边形的扫描线填充（物理像素行），
//! 颜色接受 `none`/`currentColor`/十六进制/rgb(a)/少量命名色；默认按
//! SVG 规范（无 fill 声明 = 黑，无 stroke 声明 = 无描边）。计算样式保留
//! 逐节点 fill/stroke 继承；innerHTML 的有界组栈只消费展示属性与 inline 样式，
//! 内部 opacity 组使用与 HTML 相同的有序离屏合成，不实现外部资源或 SVG 滤镜。

use crate::render::QuadInstance;
use super::{layout::AbsRect, paint::{Painted, PaintOp}, style::{Style, SvgPaint}, tree::Tree};

type Point = (f32, f32);

fn attribute<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
    let bytes = tag.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') { i += 1; }
        let start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && !matches!(bytes[i], b'=' | b'/') { i += 1; }
        let name = &tag[start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() { i += 1; }
        if bytes.get(i) != Some(&b'=') { continue; }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() { i += 1; }
        let quote = *bytes.get(i)?;
        if quote != b'\'' && quote != b'"' {
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() { i += 1; }
            continue;
        }
        i += 1;
        let value = i;
        while i < bytes.len() && bytes[i] != quote { i += 1; }
        if i == bytes.len() { return None; }
        let end = i;
        i += 1;
        if name == key { return Some(&tag[value..end]); }
    }
    None
}

fn tokens(path: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut start = None;
    let chars: Vec<char> = path.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c.is_ascii_alphabetic() {
            if let Some(s) = start.take() { out.push(chars[s..i].iter().collect()); }
            out.push(c.to_string());
        } else if c.is_ascii_digit() || c == '.' || c == '-' || c == '+' {
            if c == '-' || c == '+' || (c == '.' && start.is_some() && chars[start.unwrap()..i].contains(&'.')) {
                if let Some(s) = start.take() { out.push(chars[s..i].iter().collect()); }
            }
            start.get_or_insert(i);
        } else if let Some(s) = start.take() { out.push(chars[s..i].iter().collect()); }
    }
    if let Some(s) = start { out.push(chars[s..].iter().collect()); }
    out
}

/// 一条已展平的子路径（曲线/弧按 16 段折线近似，与描边同源）。
#[derive(Debug)]
struct Polyline {
    points: Vec<Point>,
    closed: bool,
}

fn draw_segment(a: Point, b: Point, thickness: f32, rect: AbsRect, view: [f32; 4], color: [f32; 4], out: &mut Vec<QuadInstance>) {
    let scale_x = rect.w / view[2];
    let scale_y = rect.h / view[3];
    let start = (rect.x + (a.0 - view[0]) * scale_x, rect.y + (a.1 - view[1]) * scale_y);
    let end = (rect.x + (b.0 - view[0]) * scale_x, rect.y + (b.1 - view[1]) * scale_y);
    let width = thickness * scale_x.min(scale_y).max(0.1);
    let dx = end.0 - start.0;
    let dy = end.1 - start.1;
    let x = start.0.min(end.0) - width / 2.0;
    let y = start.1.min(end.1) - width / 2.0;
    out.push(QuadInstance {
        rect: [x, y, dx.abs() + width, dy.abs() + width],
        color,
        uv: [-2.0, dx, dy, width / 2.0],
    });
}

fn push_point(polys: &mut Vec<Polyline>, cur: Option<usize>, p: Point) {
    if let Some(i) = cur {
        polys[i].points.push(p);
    } else {
        polys.push(Polyline { points: vec![p], closed: false });
    }
}

fn flatten_path(d: &str) -> Vec<Polyline> {
    let parts = tokens(d);
    let mut polys: Vec<Polyline> = Vec::new();
    let mut cur: Option<usize> = None;
    let mut at = 0;
    let mut command = 'M';
    let mut pos = (0.0, 0.0);
    let mut subpath = pos;
    let mut control = pos;
    let mut previous_command = ' ';
    while at < parts.len() {
        if parts[at].len() == 1 && parts[at].as_bytes()[0].is_ascii_alphabetic() {
            command = parts[at].chars().next().unwrap();
            at += 1;
            if command == 'z' || command == 'Z' {
                if let Some(i) = cur {
                    polys[i].closed = true;
                }
                pos = subpath;
                previous_command = command;
                continue;
            }
        }
        let arity = match command.to_ascii_uppercase() {
            'M' | 'L' | 'T' => 2, 'H' | 'V' => 1, 'Q' | 'S' => 4, 'C' => 6, 'A' => 7, _ => break,
        };
        if at + arity > parts.len() { break; }
        let mut nums = Vec::with_capacity(arity);
        for token in &parts[at..at + arity] {
            if let Ok(v) = token.parse::<f32>() { nums.push(v); }
        }
        if nums.len() != arity { break; }
        at += arity;
        let rel = command.is_ascii_lowercase();
        let pt = |x: f32, y: f32| if rel { (pos.0 + x, pos.1 + y) } else { (x, y) };
        let next = match command.to_ascii_uppercase() {
            'M' | 'L' | 'T' => pt(nums[0], nums[1]),
            'H' => (if rel { pos.0 + nums[0] } else { nums[0] }, pos.1),
            'V' => (pos.0, if rel { pos.1 + nums[0] } else { nums[0] }),
            'Q' | 'S' => pt(nums[2], nums[3]),
            'C' => pt(nums[4], nums[5]),
            'A' => pt(nums[5], nums[6]),
            _ => break,
        };
        match command.to_ascii_uppercase() {
            'M' => {
                subpath = next;
                polys.push(Polyline { points: vec![next], closed: false });
                cur = Some(polys.len() - 1);
                command = if rel { 'l' } else { 'L' };
            }
            'L' => push_point(&mut polys, cur, next),
            'H' | 'V' => push_point(&mut polys, cur, next),
            'C' => {
                let c1 = pt(nums[0], nums[1]);
                let c2 = pt(nums[2], nums[3]);
                for i in 1..=16 {
                    let t = i as f32 / 16.0;
                    let u = 1.0 - t;
                    push_point(&mut polys, cur, (
                        u*u*u*pos.0 + 3.0*u*u*t*c1.0 + 3.0*u*t*t*c2.0 + t*t*t*next.0,
                        u*u*u*pos.1 + 3.0*u*u*t*c1.1 + 3.0*u*t*t*c2.1 + t*t*t*next.1,
                    ));
                }
                control = c2;
            }
            'Q' | 'S' | 'T' => {
                let reflected = (2.0*pos.0 - control.0, 2.0*pos.1 - control.1);
                let c = if command.eq_ignore_ascii_case(&'Q') {
                    pt(nums[0], nums[1])
                } else if matches!(previous_command.to_ascii_uppercase(), 'Q' | 'S' | 'T' | 'C') {
                    reflected
                } else {
                    pos
                };
                for i in 1..=16 {
                    let t = i as f32 / 16.0;
                    let u = 1.0 - t;
                    push_point(&mut polys, cur, (
                        u*u*pos.0 + 2.0*u*t*c.0 + t*t*next.0,
                        u*u*pos.1 + 2.0*u*t*c.1 + t*t*next.1,
                    ));
                }
                control = c;
            }
            'A' => {
                let (mut rx, mut ry) = (nums[0].abs(), nums[1].abs());
                if rx < 0.001 || ry < 0.001 {
                    push_point(&mut polys, cur, next);
                } else {
                    let phi = nums[2].to_radians();
                    let (sin, cos) = phi.sin_cos();
                    let dx = (pos.0 - next.0) / 2.0;
                    let dy = (pos.1 - next.1) / 2.0;
                    let (xp, yp) = (cos*dx + sin*dy, -sin*dx + cos*dy);
                    let lambda = xp*xp/(rx*rx) + yp*yp/(ry*ry);
                    if lambda > 1.0 { let scale = lambda.sqrt(); rx *= scale; ry *= scale; }
                    let factor = ((rx*rx*ry*ry - rx*rx*yp*yp - ry*ry*xp*xp) / (rx*rx*yp*yp + ry*ry*xp*xp).max(0.00001)).max(0.0).sqrt()
                        * if (nums[3] >= 0.5) == (nums[4] >= 0.5) { -1.0 } else { 1.0 };
                    let (cxp, cyp) = (factor*rx*yp/ry, -factor*ry*xp/rx);
                    let center = (cos*cxp - sin*cyp + (pos.0 + next.0)/2.0, sin*cxp + cos*cyp + (pos.1 + next.1)/2.0);
                    let angle = |u: Point, v: Point| (u.0*v.1 - u.1*v.0).atan2(u.0*v.0 + u.1*v.1);
                    let first = ((xp - cxp)/rx, (yp - cyp)/ry);
                    let last = ((-xp - cxp)/rx, (-yp - cyp)/ry);
                    let start = angle((1.0, 0.0), first);
                    let mut sweep = angle(first, last);
                    if nums[4] < 0.5 && sweep > 0.0 { sweep -= std::f32::consts::TAU; }
                    if nums[4] >= 0.5 && sweep < 0.0 { sweep += std::f32::consts::TAU; }
                    for i in 1..=16 {
                        let (s, c) = (start + sweep * (i as f32 / 16.0)).sin_cos();
                        push_point(&mut polys, cur, (center.0 + cos*rx*c - sin*ry*s, center.1 + sin*rx*c + cos*ry*s));
                    }
                }
            }
            _ => push_point(&mut polys, cur, next),
        }
        previous_command = command;
        pos = next;
    }
    polys
}

fn stroke_polyline(poly: &Polyline, thickness: f32, rect: AbsRect, view: [f32; 4], color: [f32; 4], out: &mut Vec<QuadInstance>) {
    if poly.points.len() < 2 {
        return;
    }
    for pair in poly.points.windows(2) {
        draw_segment(pair[0], pair[1], thickness, rect, view, color, out);
    }
    if poly.closed {
        if let (Some(&first), Some(&last)) = (poly.points.first(), poly.points.last()) {
            draw_segment(last, first, thickness, rect, view, color, out);
        }
    }
}

/// 扫描线填充（偶奇规则）：每个物理像素行按边交点配对出一个实心 quad。
/// 图标尺寸下单条路径 ≤ 48 行，代价可忽略；不做水平抗锯齿（2x DPI 下不可见）。
fn fill_polylines(polys: &[Polyline], rect: AbsRect, view: [f32; 4], color: [f32; 4], out: &mut Vec<QuadInstance>) {
    if color[3] <= 0.0 {
        return;
    }
    let scale_x = rect.w / view[2];
    let scale_y = rect.h / view[3];
    let dev = |p: Point| (rect.x + (p.0 - view[0]) * scale_x, rect.y + (p.1 - view[1]) * scale_y);
    let mut edges: Vec<(Point, Point)> = Vec::new();
    for poly in polys {
        if poly.points.len() < 2 {
            continue;
        }
        let pts: Vec<Point> = poly.points.iter().map(|&p| dev(p)).collect();
        for i in 0..pts.len() {
            edges.push((pts[i], pts[(i + 1) % pts.len()]));
        }
    }
    if edges.is_empty() {
        return;
    }
    let top = edges.iter().map(|(a, b)| a.1.min(b.1)).fold(f32::INFINITY, f32::min).max(rect.y);
    let bottom = edges.iter().map(|(a, b)| a.1.max(b.1)).fold(f32::NEG_INFINITY, f32::max).min(rect.y + rect.h);
    if bottom <= top {
        return;
    }
    let y0 = top.floor().max(rect.y.floor()) as i32;
    let y1 = bottom.ceil().min(rect.y + rect.h) as i32;
    for yi in y0..y1 {
        let y = yi as f32 + 0.5;
        let mut xs: Vec<f32> = Vec::new();
        for &(a, b) in &edges {
            let (ya, yb) = (a.1, b.1);
            if (ya <= y && y < yb) || (yb <= y && y < ya) {
                let t = (y - ya) / (yb - ya);
                xs.push(a.0 + (b.0 - a.0) * t);
            }
        }
        xs.sort_by(f32::total_cmp);
        for pair in xs.chunks_exact(2) {
            let x0 = pair[0].max(rect.x);
            let x1 = pair[1].min(rect.x + rect.w);
            if x1 - x0 > 0.01 {
                out.push(QuadInstance::solid(x0, yi as f32, x1 - x0, 1.0, color));
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct PaintState {
    color: [f32; 4],
    fill: SvgPaint,
    stroke: SvgPaint,
    thickness: f32,
    fill_opacity: f32,
    stroke_opacity: f32,
    alpha: f32,
    visible: bool,
}

impl Default for PaintState {
    fn default() -> Self {
        Self { color: [0.0, 0.0, 0.0, 1.0], fill: SvgPaint::Color([0.0, 0.0, 0.0, 1.0]),
            stroke: SvgPaint::None, thickness: 1.0, fill_opacity: 1.0, stroke_opacity: 1.0, alpha: 1.0, visible: true }
    }
}

impl PaintState {
    fn styled(self, style: &Style, alpha: f32) -> Self {
        Self { color: style.color.unwrap_or(self.color), fill: style.fill.unwrap_or(self.fill),
            stroke: style.stroke.unwrap_or(self.stroke), thickness: style.stroke_width.unwrap_or(self.thickness),
            fill_opacity: style.fill_opacity.unwrap_or(self.fill_opacity),
            stroke_opacity: style.stroke_opacity.unwrap_or(self.stroke_opacity), alpha,
            visible: style.visibility.map_or(self.visible, |value| value == super::style::VisibilityKind::Visible) }
    }

    fn markup(self, tag: &str, inherited: &std::collections::HashMap<String, String>) -> (Self, std::collections::HashMap<String, String>, f32) {
        let mut style = Style::default();
        let mut vars = inherited.clone();
        for key in ["color", "fill", "stroke", "stroke-width", "fill-opacity", "stroke-opacity", "opacity", "visibility"] {
            if let Some(value) = attribute(tag, key) { style.apply(key, value); }
        }
        if let Some(inline) = attribute(tag, "style") {
            let declarations: Vec<_> = inline.split(';').filter_map(|item| item.split_once(':'))
                .map(|(key, value)| (key.trim(), value.trim())).collect();
            for &(key, value) in &declarations {
                if key.starts_with("--") { vars.insert(key.to_string(), value.to_string()); }
            }
            let declared = vars.clone();
            for &(key, _) in &declarations {
                if key.starts_with("--") {
                    if let Some(value) = declared.get(key).and_then(|value| super::cssrules::resolve_value(&declared, value)) {
                        vars.insert(key.to_string(), value);
                    }
                }
            }
            for &(key, value) in &declarations {
                if key.starts_with("--") { continue; }
                if let Some(value) = super::cssrules::resolve_value(&vars, value) { style.apply(key, &value); }
            }
        }
        (self.styled(&style, self.alpha), vars, style.opacity.unwrap_or(1.0))
    }
}

fn point_list(value: &str) -> Vec<Point> {
    let nums: Vec<f32> = value
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter_map(|s| s.parse().ok())
        .collect();
    nums.chunks_exact(2).map(|p| (p[0], p[1])).collect()
}

fn element_geometry<'a>(kind: &str, get: impl Fn(&str) -> Option<&'a str>, round_rects: bool) -> Vec<Polyline> {
    let number = |key: &str| get(key).and_then(|v| v.parse::<f32>().ok());
    let num = |key: &str| number(key).unwrap_or(0.0);
    match kind {
        "path" => get("d").map(flatten_path).unwrap_or_default(),
        "circle" | "ellipse" => {
            let (cx, cy) = (num("cx"), num("cy"));
            let (rx, ry) = if kind == "circle" { (num("r"), num("r")) } else { (num("rx"), num("ry")) };
            let mut points = Vec::with_capacity(48);
            for i in 0..48 {
                let a = std::f32::consts::TAU * i as f32 / 48.0;
                points.push((cx + rx * a.cos(), cy + ry * a.sin()));
            }
            vec![Polyline { points, closed: true }]
        }
        "rect" => {
            let (x, y, w, h) = (num("x"), num("y"), num("width"), num("height"));
            let (rx, ry) = if round_rects {
                let rx = number("rx");
                let ry = number("ry");
                (rx.or(ry).unwrap_or(0.0).min(w / 2.0), ry.or(rx).unwrap_or(0.0).min(h / 2.0))
            } else {
                (0.0, 0.0)
            };
            let mut points = if rx > 0.0 && ry > 0.0 {
                // Walk the ellipse at each corner. The segments between corners are the straight edges.
                let centers = [(x + w - rx, y + ry), (x + w - rx, y + h - ry),
                    (x + rx, y + h - ry), (x + rx, y + ry)];
                let mut rounded = Vec::with_capacity(53);
                for (corner, (cx, cy)) in centers.into_iter().enumerate() {
                    for step in 0..=12 {
                        let angle = (corner as f32 - 1.0 + step as f32 / 12.0) * std::f32::consts::FRAC_PI_2;
                        rounded.push((cx + rx * angle.cos(), cy + ry * angle.sin()));
                    }
                }
                rounded
            } else {
                vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)]
            };
            points.push(points[0]);
            vec![Polyline { points, closed: true }]
        }
        "line" => {
            let points = vec![(num("x1"), num("y1")), (num("x2"), num("y2"))];
            vec![Polyline { points, closed: false }]
        }
        "polyline" | "polygon" => get("points")
            .map(|v| vec![Polyline { points: point_list(v), closed: kind == "polygon" }])
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn paint_geometry(polys: &[Polyline], can_fill: bool, state: PaintState, rect: AbsRect, view: [f32; 4], out: &mut Vec<QuadInstance>) {
    if !state.visible { return; }
    if can_fill {
        if let Some(fill) = state.fill.color(state.color, state.alpha * state.fill_opacity) {
            fill_polylines(polys, rect, view, fill, out);
        }
    }
    if let Some(stroke) = state.stroke.color(state.color, state.alpha * state.stroke_opacity) {
        for poly in polys {
            stroke_polyline(poly, state.thickness, rect, view, stroke, out);
        }
    }
}

fn paint_element<'a>(kind: &str, get: impl Fn(&str) -> Option<&'a str>, state: PaintState, rect: AbsRect, view: [f32; 4], out: &mut Vec<QuadInstance>) {
    if state.visible { paint_geometry(&element_geometry(kind, get, false), kind != "line", state, rect, view, out); }
}

fn paint_ordered_element<'a>(
    kind: &str, get: impl Fn(&str) -> Option<&'a str>, state: PaintState,
    rect: AbsRect, view: [f32; 4], out: &mut Painted,
) {
    let start = out.quads.len();
    paint_element(kind, get, state, rect, view, &mut out.quads);
    out.order.extend((start..out.quads.len()).map(PaintOp::Quad));
}

#[derive(Debug)]
enum ImageOp {
    PushOpacity(f32),
    PopOpacity,
    Shape { polys: Vec<Polyline>, fill: bool, state: PaintState },
}

/// External images are parsed on the image worker. They share the inline geometry
/// and ordered painter, but never inherit the embedding document's CSS or URLs.
#[derive(Debug)]
pub struct ImageDocument {
    view: [f32; 4],
    size: [f32; 2],
    align: [f32; 2],
    slice: Option<bool>,
    commands: Vec<ImageOp>,
    bytes: usize,
}

fn image_error(reason: &str) -> String { format!("SVG: {reason}") }

fn image_number(value: &str, length: bool) -> Result<f32, String> {
    let value = if length { value.trim().strip_suffix("px").unwrap_or(value.trim()) } else { value.trim() };
    value.parse::<f32>().ok().filter(|n| n.is_finite() && n.abs() <= 1_000_000.0)
        .ok_or_else(|| image_error(&format!("invalid or unsupported number {value:?}")))
}

fn image_attributes(tag: &str) -> Result<(&str, Vec<(&str, &str)>), String> {
    let name_end = tag.find(char::is_whitespace).unwrap_or(tag.len());
    let name = &tag[..name_end];
    if name.is_empty() || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-') {
        return Err(image_error("invalid element name"));
    }
    let mut rest = &tag[name_end..];
    let mut attrs = Vec::new();
    while !rest.trim().is_empty() {
        if !rest.starts_with(char::is_whitespace) { return Err(image_error("attributes need whitespace")); }
        rest = rest.trim_start();
        let end = rest.find(|c: char| c.is_whitespace() || c == '=').ok_or_else(|| image_error("attribute lacks a value"))?;
        let key = &rest[..end];
        if key.is_empty() || !key.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b':')) {
            return Err(image_error("invalid attribute name"));
        }
        rest = rest[end..].trim_start().strip_prefix('=').ok_or_else(|| image_error("attribute lacks '='"))?.trim_start();
        let quote = rest.chars().next().filter(|c| matches!(c, '\'' | '"')).ok_or_else(|| image_error("attribute must be quoted"))?;
        rest = &rest[1..];
        let end = rest.find(quote).ok_or_else(|| image_error("unclosed attribute"))?;
        let value = &rest[..end];
        if attrs.iter().any(|(name, _)| *name == key) || value.contains('<') {
            return Err(image_error("duplicate or malformed attribute"));
        }
        attrs.push((key, value));
        rest = &rest[end + 1..];
    }
    Ok((name, attrs))
}

fn image_paint_value(key: &str, value: &str) -> Result<(), String> {
    let ok = match key {
        "fill" | "stroke" => SvgPaint::parse(value).is_some_and(|paint| match paint {
            SvgPaint::Color(color) => color.iter().all(|v| v.is_finite()), _ => true,
        }),
        "color" => super::style::parse_color(value).is_some_and(|color| color.iter().all(|v| v.is_finite())) || value == "currentColor",
        "stroke-width" => image_number(value, true).is_ok_and(|n| n >= 0.0),
        "opacity" => image_number(value, false).is_ok(),
        "fill-opacity" | "stroke-opacity" => image_number(value.trim_end_matches('%'), false).is_ok(),
        "visibility" => matches!(value, "visible" | "hidden"),
        "display" => matches!(value, "inline" | "none"),
        _ => false,
    };
    if ok { Ok(()) } else { Err(image_error(&format!("unsupported {key}: {value}"))) }
}

fn image_path(value: &str) -> Result<(), String> {
    if !value.bytes().all(|c| c.is_ascii_alphanumeric() || c.is_ascii_whitespace() || matches!(c, b',' | b'.' | b'-' | b'+')) {
        return Err(image_error("invalid path punctuation"));
    }
    let parts = tokens(value);
    if parts.len() > 1024 { return Err(image_error("path token limit exceeded (1024)")); }
    let mut at = 0;
    let mut command = None;
    let mut started = false;
    while at < parts.len() {
        if parts[at].len() == 1 && parts[at].as_bytes()[0].is_ascii_alphabetic() {
            let next = parts[at].chars().next().unwrap();
            if !matches!(next.to_ascii_uppercase(), 'M' | 'L' | 'H' | 'V' | 'C' | 'Q' | 'A' | 'Z') {
                return Err(image_error(&format!("unsupported path command {next}")));
            }
            if !started && !next.eq_ignore_ascii_case(&'M') { return Err(image_error("path must start with moveto")); }
            command = Some(next);
            at += 1;
            if next.eq_ignore_ascii_case(&'Z') { command = None; continue; }
        }
        let current = command.ok_or_else(|| image_error("path requires a command"))?;
        let count = match current.to_ascii_uppercase() { 'M' | 'L' => 2, 'H' | 'V' => 1, 'Q' => 4, 'C' => 6, 'A' => 7, _ => unreachable!() };
        let args = parts.get(at..at + count).ok_or_else(|| image_error("incomplete path arguments"))?;
        let values = args.iter().map(|v| image_number(v, false)).collect::<Result<Vec<_>, _>>()?;
        if current.eq_ignore_ascii_case(&'A') && (!matches!(values[3], 0.0 | 1.0) || !matches!(values[4], 0.0 | 1.0)) {
            return Err(image_error("arc flags must be zero or one"));
        }
        at += count;
        started = true;
    }
    Ok(())
}

impl ImageDocument {
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        if text.len() > 64 * 1024 { return Err(image_error("document limit exceeded (64KiB)")); }
        let mut result = Self { view: [0.0, 0.0, 24.0, 24.0], size: [24.0; 2], align: [0.5; 2], slice: Some(false), commands: Vec::new(), bytes: text.len() };
        let mut stack: Vec<(&str, PaintState, std::collections::HashMap<String, String>, bool, bool)> = Vec::new();
        let mut rest = text.trim_start_matches('\u{feff}');
        let (mut root_seen, mut root_closed, mut elements, mut points) = (false, false, 0usize, 0usize);
        while !rest.trim().is_empty() {
            rest = rest.trim_start();
            if let Some(comment) = rest.strip_prefix("<!--") {
                let end = comment.find("-->").ok_or_else(|| image_error("unclosed comment"))?;
                rest = &comment[end + 3..];
                continue;
            }
            if !root_seen && rest.starts_with("<?xml ") {
                let end = rest.find("?>").ok_or_else(|| image_error("unclosed XML declaration"))?;
                rest = &rest[end + 2..];
                continue;
            }
            if !rest.starts_with('<') {
                let end = rest.find('<').ok_or_else(|| image_error("text outside closed root"))?;
                if !stack.last().is_some_and(|entry| matches!(entry.0, "title" | "desc")) {
                    return Err(image_error("text elements are unsupported"));
                }
                rest = &rest[end..];
                continue;
            }
            let mut quote = None;
            let end = rest.char_indices().skip(1).find_map(|(i, c)| {
                if let Some(q) = quote { if c == q { quote = None; } }
                else if matches!(c, '\'' | '"') { quote = Some(c); }
                else if c == '>' { return Some(i); }
                None
            }).ok_or_else(|| image_error("unclosed tag"))?;
            let tag = rest[1..end].trim();
            rest = &rest[end + 1..];
            if let Some(name) = tag.strip_prefix('/') {
                let parent = stack.pop().ok_or_else(|| image_error("unexpected closing tag"))?;
                if parent.0 != name.trim() { return Err(image_error("mismatched closing tag")); }
                if parent.3 { result.commands.push(ImageOp::PopOpacity); }
                if stack.is_empty() { root_closed = true; }
                continue;
            }
            if root_closed { return Err(image_error("multiple root elements")); }
            let paired = !tag.ends_with('/');
            let open = tag.strip_suffix('/').unwrap_or(tag).trim_end();
            let (kind, attrs) = image_attributes(open)?;
            if !root_seen && kind != "svg" { return Err(image_error("root must be svg")); }
            if root_seen && kind == "svg" { return Err(image_error("nested svg viewports are unsupported")); }
            if !matches!(kind, "svg" | "g" | "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" | "title" | "desc") {
                return Err(image_error(&format!("unsupported element {kind}")));
            }
            if stack.last().is_some_and(|entry| !matches!(entry.0, "svg" | "g")) {
                return Err(image_error("child elements require an svg or g container"));
            }
            elements += 1;
            if elements > 128 || stack.len() >= 8 { return Err(image_error("element/depth limit exceeded (128/8)")); }
            let get = |key: &str| attrs.iter().find(|(name, _)| *name == key).map(|(_, value)| *value);
            let mut vars = stack.last().map(|entry| entry.2.clone()).unwrap_or_default();
            let inline = get("style").unwrap_or("").split(';').filter(|part| !part.trim().is_empty())
                .map(|part| part.split_once(':').map(|(k, v)| (k.trim(), v.trim())).ok_or_else(|| image_error("malformed inline style")))
                .collect::<Result<Vec<_>, _>>()?;
            for &(key, value) in &inline { if key.starts_with("--") { vars.insert(key.to_string(), value.to_string()); } }
            for &(key, value) in &attrs {
                match key {
                    "style" | "id" | "class" | "role" | "aria-label" | "aria-hidden" => {},
                    "xmlns" | "xmlns:xlink" | "version" if kind == "svg" => {},
                    "viewBox" | "preserveAspectRatio" if kind == "svg" => {},
                    "fill" | "stroke" | "color" | "stroke-width" | "fill-opacity" | "stroke-opacity" | "opacity" | "visibility" | "display" => image_paint_value(key, value)?,
                    "d" if kind == "path" => image_path(value)?,
                    "points" if matches!(kind, "polyline" | "polygon") => {
                        let nums = value.split(|c: char| c == ',' || c.is_whitespace()).filter(|s| !s.is_empty())
                            .map(|v| image_number(v, false)).collect::<Result<Vec<_>, _>>()?;
                        if nums.len() % 2 != 0 || nums.len() > 2048 { return Err(image_error("invalid or excessive point list")); }
                    },
                    "x" | "y" | "width" | "height" | "x1" | "x2" | "y1" | "y2" | "cx" | "cy" | "r" | "rx" | "ry" => {
                        let allowed = match kind {
                            "svg" => matches!(key, "width" | "height"),
                            "rect" => matches!(key, "x" | "y" | "width" | "height" | "rx" | "ry"),
                            "circle" => matches!(key, "cx" | "cy" | "r"),
                            "ellipse" => matches!(key, "cx" | "cy" | "rx" | "ry"),
                            "line" => matches!(key, "x1" | "x2" | "y1" | "y2"),
                            _ => false,
                        };
                        let number = image_number(value, kind == "svg")?;
                        if !allowed || (matches!(key, "width" | "height" | "r" | "rx" | "ry") && number < 0.0) {
                            return Err(image_error(&format!("unsupported {kind} attribute {key}")));
                        }
                    },
                    _ => return Err(image_error(&format!("unsupported attribute {key}"))),
                }
            }
            for &(key, value) in &inline {
                if key.starts_with("--") { continue; }
                let value = super::cssrules::resolve_value(&vars, value).ok_or_else(|| image_error("unresolved style variable"))?;
                image_paint_value(key, &value)?;
            }
            if !root_seen {
                root_seen = true;
                if let Some(view) = get("viewBox") {
                    let nums = view.split(|c: char| c == ',' || c.is_whitespace()).filter(|s| !s.is_empty())
                        .map(|v| image_number(v, false)).collect::<Result<Vec<_>, _>>()?;
                    if nums.len() != 4 || nums[2] <= 0.0 || nums[3] <= 0.0 { return Err(image_error("invalid viewBox")); }
                    result.view.copy_from_slice(&nums);
                }
                let width = get("width").map(|v| image_number(v, true)).transpose()?;
                let height = get("height").map(|v| image_number(v, true)).transpose()?;
                if get("viewBox").is_none() { result.view = [0.0, 0.0, width.unwrap_or(24.0), height.unwrap_or(24.0)]; }
                let ratio = result.view[2] / result.view[3];
                result.size = match (width, height) {
                    (Some(w), Some(h)) => [w, h], (Some(w), None) => [w, w / ratio],
                    (None, Some(h)) => [h * ratio, h], (None, None) => [result.view[2], result.view[3]],
                };
                if !result.size.iter().all(|n| n.is_finite() && *n > 0.0) { return Err(image_error("empty or nonfinite viewport")); }
                if let Some(aspect) = get("preserveAspectRatio") {
                    let parts = aspect.split_whitespace().collect::<Vec<_>>();
                    if parts.as_slice() == ["none"] { result.slice = None; }
                    else {
                        let first = parts.first().copied().unwrap_or("");
                        let x = match first.get(..4) { Some("xMin") => 0.0, Some("xMid") => 0.5, Some("xMax") => 1.0, _ => return Err(image_error("unsupported preserveAspectRatio alignment")) };
                        let y = match first.get(4..) { Some("YMin") => 0.0, Some("YMid") => 0.5, Some("YMax") => 1.0, _ => return Err(image_error("unsupported preserveAspectRatio alignment")) };
                        result.align = [x, y];
                        result.slice = match parts.as_slice() { [_] | [_, "meet"] => Some(false), [_, "slice"] => Some(true), _ => return Err(image_error("unsupported preserveAspectRatio mode")) };
                    }
                }
            }
            let parent = stack.last().map(|entry| entry.1).unwrap_or_default();
            let (mut state, vars, opacity) = parent.markup(open, &vars);
            let display = inline.iter().rev().find(|(key, _)| *key == "display").map(|(_, value)| *value).or_else(|| get("display"));
            let display = display.and_then(|value| super::cssrules::resolve_value(&vars, value));
            let blocked = stack.last().is_some_and(|entry| entry.4) || opacity <= 0.0 || display.as_deref() == Some("none") || matches!(kind, "title" | "desc");
            if blocked { state.visible = false; }
            let grouped = !blocked && opacity < 1.0;
            if grouped { result.commands.push(ImageOp::PushOpacity(opacity)); }
            let polys = element_geometry(kind, get, true);
            points += polys.iter().map(|p| p.points.len()).sum::<usize>();
            if points > 8192 || polys.iter().flat_map(|p| &p.points).any(|(x, y)| !x.is_finite() || !y.is_finite()) {
                return Err(image_error("geometry limit exceeded or nonfinite path"));
            }
            if !polys.is_empty() && !blocked { result.commands.push(ImageOp::Shape { polys, fill: kind != "line", state }); }
            if paired { stack.push((kind, state, vars, grouped, blocked)); }
            else {
                if grouped { result.commands.push(ImageOp::PopOpacity); }
                if kind == "svg" { root_closed = true; }
            }
        }
        if !root_seen || !root_closed || !stack.is_empty() { return Err(image_error("unclosed or missing root")); }
        result.bytes += points * std::mem::size_of::<Point>() + result.commands.len() * std::mem::size_of::<ImageOp>();
        Ok(result)
    }

    pub fn dims(&self) -> (u32, u32) { (self.size[0].ceil() as u32, self.size[1].ceil() as u32) }
    pub(crate) fn view(&self) -> [f32; 4] { self.view }
    pub(crate) fn bytes(&self) -> usize { self.bytes }

    pub(crate) fn paint(&self, mut rect: AbsRect, alpha: f32, out: &mut Painted) {
        if let Some(slice) = self.slice {
            let sx = rect.w / self.view[2];
            let sy = rect.h / self.view[3];
            let scale = if slice { sx.max(sy) } else { sx.min(sy) };
            let (w, h) = (self.view[2] * scale, self.view[3] * scale);
            rect.x += (rect.w - w) * self.align[0]; rect.y += (rect.h - h) * self.align[1];
            rect.w = w; rect.h = h;
        }
        if alpha < 1.0 { out.order.push(PaintOp::PushOpacity(alpha)); }
        for command in &self.commands {
            match command {
                ImageOp::PushOpacity(a) => out.order.push(PaintOp::PushOpacity(*a)),
                ImageOp::PopOpacity => out.order.push(PaintOp::PopOpacity),
                ImageOp::Shape { polys, fill, state } => {
                    let start = out.quads.len();
                    paint_geometry(polys, *fill, *state, rect, self.view, &mut out.quads);
                    out.order.extend((start..out.quads.len()).map(PaintOp::Quad));
                },
            }
        }
        if alpha < 1.0 { out.order.push(PaintOp::PopOpacity); }
    }
}

pub fn paint_svg(tree: &Tree, id: u32, rect: AbsRect, alpha: f32, out: &mut Painted) {
    let Some(node) = tree.get(id) else { return };
    if rect.w <= 0.0 || rect.h <= 0.0 || alpha <= 0.0 { return; }
    let coords: Vec<f32> = node.prop("viewBox").unwrap_or("0 0 24 24").split_whitespace().filter_map(|s| s.parse().ok()).collect();
    let view = if coords.len() == 4 && coords[2] > 0.0 && coords[3] > 0.0 { [coords[0], coords[1], coords[2], coords[3]] } else { [0.0, 0.0, 24.0, 24.0] };
    // The caller owns the SVG root's CSS opacity. Internal g/shape opacity is
    // emitted here, surrounding both fill and stroke instead of coloring each quad.
    let grouped = alpha < 1.0;
    if grouped { out.order.push(PaintOp::PushOpacity(alpha)); }
    let state = PaintState::default().styled(&node.style, 1.0);
    if let Some(markup) = node.prop("innerHTML").filter(|html| html.len() <= 8192) {
        let mut stack = vec![("svg", state, node.svg_vars.clone().unwrap_or_default(), false)];
        let mut skip_depth = 0usize;
        for item in markup.split('<').skip(1).take(128) {
            let tag = item.split('>').next().unwrap_or("").trim();
            if tag.starts_with('!') || tag.starts_with('?') { continue; }
            if let Some(close) = tag.strip_prefix('/') {
                if skip_depth > 0 { skip_depth -= 1; continue; }
                if stack.len() > 1 && stack.last().is_some_and(|(kind, _, _, _)| *kind == close.trim()) {
                    if stack.pop().unwrap().3 { out.order.push(PaintOp::PopOpacity); }
                }
                continue;
            }
            let kind = tag.split_whitespace().next().unwrap_or("").trim_end_matches('/');
            let paired = !tag.ends_with('/');
            if skip_depth > 0 || stack.len() > 8 {
                if paired { skip_depth += 1; }
                continue;
            }
            let parent = stack.last().unwrap();
            let (current, vars, opacity) = parent.1.markup(tag, &parent.2);
            if opacity <= 0.0 {
                if paired { skip_depth += 1; }
                continue;
            }
            let grouped = opacity < 1.0;
            if grouped { out.order.push(PaintOp::PushOpacity(opacity)); }
            paint_ordered_element(kind, |key| attribute(tag, key), current, rect, view, out);
            if paired { stack.push((kind, current, vars, grouped)); }
            else if grouped { out.order.push(PaintOp::PopOpacity); }
        }
        // Truncation/malformed closing tags cannot leave a renderer group open.
        for (_, _, _, grouped) in stack.into_iter().skip(1).rev() {
            if grouped { out.order.push(PaintOp::PopOpacity); }
        }
    }
    fn children(tree: &Tree, id: u32, depth: usize, count: &mut usize, state: PaintState, rect: AbsRect, view: [f32; 4], out: &mut Painted) {
        if depth > 8 || *count >= 64 { return; }
        let Some(node) = tree.get(id) else { return };
        for &child in &node.children {
            if *count >= 64 { return; }
            *count += 1;
            if let Some(shape) = tree.get(child) {
                let opacity = shape.style.opacity.unwrap_or(1.0);
                if opacity <= 0.0 || shape.style.display == Some(super::style::DisplayKind::None) { continue; }
                let current = state.styled(&shape.style, state.alpha);
                let grouped = opacity < 1.0;
                if grouped { out.order.push(PaintOp::PushOpacity(opacity)); }
                paint_ordered_element(&shape.tag, |key| shape.prop(key), current, rect, view, out);
                children(tree, child, depth + 1, count, current, rect, view, out);
                if grouped { out.order.push(PaintOp::PopOpacity); }
            }
        }
    }
    children(tree, id, 0, &mut 0, state, rect, view, out);
    if grouped { out.order.push(PaintOp::PopOpacity); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presentation_attribute_names_do_not_alias_suffixes_or_quoted_values() {
        let tag = "g fill-opacity=\"0.5\" stroke-width='4' style=\"color:#fff;fill:none\" fill='currentColor'";
        assert_eq!(attribute(tag, "opacity"), None);
        assert_eq!(attribute(tag, "width"), None);
        assert_eq!(attribute(tag, "fill-opacity"), Some("0.5"));
        assert_eq!(attribute(tag, "stroke-width"), Some("4"));
        assert_eq!(attribute(tag, "fill"), Some("currentColor"));
        assert_eq!(attribute("path data-note=\"fill='red'\" fill = \"blue\"", "fill"), Some("blue"));
    }

    #[test]
    fn path_tokenization_supports_compact_lucide_commands() {
        assert_eq!(tokens("M14 2v5a1 1 0 0 0 1 1h5"), ["M","14","2","v","5","a","1","1","0","0","0","1","1","h","5"]);
        assert_eq!(tokens("m8.4 12.4 2.5 2.5 4.7-5.2"), ["m","8.4","12.4","2.5","2.5","4.7","-5.2"]);
    }

    #[test]
    fn flatten_path_keeps_subpaths_and_closing() {
        let polys = flatten_path("M4 4H20V20H4Z");
        assert_eq!(polys.len(), 1);
        assert!(polys[0].closed);
        assert_eq!(polys[0].points, vec![(4.0, 4.0), (20.0, 4.0), (20.0, 20.0), (4.0, 20.0)]);
        let two = flatten_path("M0 0L10 0ZM20 20L30 20");
        assert_eq!(two.len(), 2);
        assert_eq!(two[0].points.len(), 2);
        assert!(!two[1].closed);
    }

    #[test]
    fn fill_scanlines_cover_a_closed_square() {
        let rect = AbsRect { x: 0.0, y: 0.0, w: 24.0, h: 24.0 };
        let mut out = Vec::new();
        fill_polylines(&flatten_path("M4 4H20V20H4Z"), rect, [0.0, 0.0, 24.0, 24.0], [1.0, 0.0, 0.0, 1.0], &mut out);
        assert_eq!(out.len(), 16, "16px 高的方块应产生 16 条扫描线");
        assert!(out.iter().all(|q| q.uv[0] == 0.0 && q.rect[2] > 15.0 && q.rect[3] == 1.0));
        assert_eq!(out[0].rect[1], 4.0);
    }

    #[test]
    fn fill_even_odd_leaves_a_hole() {
        let rect = AbsRect { x: 0.0, y: 0.0, w: 24.0, h: 24.0 };
        let mut out = Vec::new();
        fill_polylines(&flatten_path("M2 2H22V22H2ZM8 8H16V16H8Z"), rect, [0.0, 0.0, 24.0, 24.0], [0.0, 1.0, 0.0, 1.0], &mut out);
        let mid: Vec<_> = out.iter().filter(|q| q.rect[1] == 12.0).collect();
        assert_eq!(mid.len(), 2, "中间行应被内层方形切成两段");
        assert!(mid[0].rect[0] < 8.0 && mid[1].rect[0] > 15.0);
        assert!(out.iter().any(|q| q.rect[1] == 3.0 && q.rect[2] > 19.0));
    }

    #[test]
    fn svg_colors_follow_attributes_and_inheritance() {
        let color = |value, current, alpha| SvgPaint::parse(value).and_then(|p| p.color(current, alpha));
        assert_eq!(color("none", [1.0; 4], 1.0), None);
        assert_eq!(color("currentColor", [0.2, 0.4, 0.6, 0.5], 0.5), Some([0.2, 0.4, 0.6, 0.25]));
        assert_eq!(color("#f00", [0.0; 4], 0.5), Some([1.0, 0.0, 0.0, 0.5]));
        assert_eq!(color("#336699", [0.0; 4], 1.0).map(|c| c[2] > 0.5), Some(true));
        assert_eq!(color("rgba(255,255,255,0.52)", [0.0; 4], 0.5), Some([1.0, 1.0, 1.0, 0.26]));
        assert_eq!(color("not-a-color", [0.0; 4], 1.0), None);
    }

    #[test]
    fn paint_element_inherits_fill_and_skips_stroke_none() {
        let rect = AbsRect { x: 0.0, y: 0.0, w: 24.0, h: 24.0 };
        let mut out = Vec::new();
        let state = PaintState { color: [0.3, 0.6, 0.9, 1.0], fill: SvgPaint::CurrentColor,
            stroke: SvgPaint::CurrentColor, ..PaintState::default() }.markup("path stroke=\"none\"", &Default::default()).0;
        paint_element("path", |key| (key == "d").then_some("M4 4H20V20H4Z"), state,
            rect, [0.0, 0.0, 24.0, 24.0], &mut out);
        assert!(!out.is_empty());
        assert!(out.iter().all(|q| q.uv[0] == 0.0), "stroke=none 时不应产生描边");
        assert!(out.iter().all(|q| q.color == [0.3, 0.6, 0.9, 1.0]));
    }

    #[test]
    fn paint_element_fill_none_keeps_stroke() {
        let rect = AbsRect { x: 0.0, y: 0.0, w: 24.0, h: 24.0 };
        let mut out = Vec::new();
        let state = PaintState { color: [0.3, 0.6, 0.9, 1.0], stroke: SvgPaint::CurrentColor,
            ..PaintState::default() }.markup("path fill=\"none\"", &Default::default()).0;
        paint_element("path", |key| (key == "d").then_some("M4 4H20V20H4Z"), state,
            rect, [0.0, 0.0, 24.0, 24.0], &mut out);
        assert!(!out.is_empty());
        assert!(out.iter().all(|q| q.uv[0] == -2.0), "fill=none 时只应产生描边");
    }
}

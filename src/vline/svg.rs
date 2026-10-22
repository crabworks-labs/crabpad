//! Finite SVG paint adapter for the inline Lucide glyphs used by the adapted Vue components.
//! It accepts only geometry and attributes needed by FileIcon and MessageBox; it never loads URLs.
//!
//! 支持 `fill`：路径/矩形/圆/椭圆/多边形的扫描线填充（物理像素行），
//! 颜色接受 `none`/`currentColor`/`#rgb`/`#rrggbb`/少量命名色；默认按
//! SVG 规范（无 fill 声明 = 黑，无 stroke 声明 = 无描边）。真实 UI 的
//! Lucide 图标仍走 `fill="none" stroke="currentColor"`，行为不变。

use crate::render::QuadInstance;
use super::{layout::AbsRect, tree::Tree};

type Point = (f32, f32);

fn attribute<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
    let start = tag.find(&format!("{key}=\""))? + key.len() + 2;
    let rest = &tag[start..];
    Some(&rest[..rest.find('"')?])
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

fn parse_hex(hex: &str) -> Option<([f32; 3], f32)> {
    let channel = |s: &str| u8::from_str_radix(s, 16).ok().map(|v| v as f32 / 255.0);
    match hex.len() {
        3 | 4 => {
            let r = channel(&hex[0..1].repeat(2))?;
            let g = channel(&hex[1..2].repeat(2))?;
            let b = channel(&hex[2..3].repeat(2))?;
            let a = if hex.len() == 4 { channel(&hex[3..4].repeat(2))? } else { 1.0 };
            Some(([r, g, b], a))
        }
        6 | 8 => {
            let r = channel(&hex[0..2])?;
            let g = channel(&hex[2..4])?;
            let b = channel(&hex[4..6])?;
            let a = if hex.len() == 8 { channel(&hex[6..8])? } else { 1.0 };
            Some(([r, g, b], a))
        }
        _ => None,
    }
}

fn svg_color(value: &str, current: [f32; 4], alpha: f32) -> Option<[f32; 4]> {
    let v = value.trim();
    if v.eq_ignore_ascii_case("none") || v.eq_ignore_ascii_case("transparent") {
        return None;
    }
    if v.eq_ignore_ascii_case("currentColor") {
        return Some(current);
    }
    if let Some(hex) = v.strip_prefix('#') {
        let ([r, g, b], a) = parse_hex(hex)?;
        return Some([r, g, b, a * alpha]);
    }
    let named = match v.to_ascii_lowercase().as_str() {
        "black" => [0.0, 0.0, 0.0],
        "white" => [1.0, 1.0, 1.0],
        "red" => [1.0, 0.0, 0.0],
        "green" => [0.0, 0.5, 0.0],
        "blue" => [0.0, 0.0, 1.0],
        "gray" | "grey" => [0.5, 0.5, 0.5],
        _ => return None,
    };
    Some([named[0], named[1], named[2], alpha])
}

fn point_list(value: &str) -> Vec<Point> {
    let nums: Vec<f32> = value
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter_map(|s| s.parse().ok())
        .collect();
    nums.chunks_exact(2).map(|p| (p[0], p[1])).collect()
}

fn paint_element<'a>(
    kind: &str,
    get: impl Fn(&str) -> Option<&'a str>,
    fill_default: &str,
    stroke_default: &str,
    stroke_width_default: f32,
    rect: AbsRect,
    view: [f32; 4],
    color: [f32; 4],
    alpha: f32,
    out: &mut Vec<QuadInstance>,
) {
    let num = |key: &str| get(key).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
    let thickness = get("stroke-width").and_then(|v| v.parse().ok()).unwrap_or(stroke_width_default);
    let fill = svg_color(get("fill").unwrap_or(fill_default), color, alpha);
    let stroke = svg_color(get("stroke").unwrap_or(stroke_default), color, alpha);
    let polys: Vec<Polyline> = match kind {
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
            let mut points = vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)];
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
        _ => return,
    };
    if kind != "line" {
        if let Some(fill) = fill {
            fill_polylines(&polys, rect, view, fill, out);
        }
    }
    if let Some(stroke) = stroke {
        for poly in &polys {
            stroke_polyline(poly, thickness, rect, view, stroke, out);
        }
    }
}

pub fn paint_svg(tree: &Tree, id: u32, rect: AbsRect, alpha: f32, out: &mut Vec<QuadInstance>) {
    let Some(node) = tree.get(id) else { return };
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return;
    }
    let coords: Vec<f32> = node.prop("viewBox").unwrap_or("0 0 24 24").split_whitespace().filter_map(|s| s.parse().ok()).collect();
    let view = if coords.len() == 4 && coords[2] > 0.0 && coords[3] > 0.0 { [coords[0], coords[1], coords[2], coords[3]] } else { [0.0, 0.0, 24.0, 24.0] };
    let mut color = node.style.color.unwrap_or([0.0, 0.0, 0.0, 1.0]);
    color[3] *= alpha;
    let fill = node.prop("fill").unwrap_or("black");
    let stroke = node.prop("stroke").unwrap_or("none");
    let thickness = node.prop("stroke-width").and_then(|s| s.parse().ok()).unwrap_or(2.0);
    if let Some(markup) = node.prop("innerHTML").filter(|html| html.len() <= 8192) {
        for item in markup.split('<').skip(1).take(64) {
            let tag = item.split('>').next().unwrap_or("");
            let kind = tag.split_whitespace().next().unwrap_or("").trim_end_matches('/');
            paint_element(kind, |key| attribute(tag, key), fill, stroke, thickness, rect, view, color, alpha, out);
        }
    }
    fn children(tree: &Tree, id: u32, depth: usize, count: &mut usize, fill: &str, stroke: &str, thickness: f32, rect: AbsRect, view: [f32; 4], color: [f32; 4], alpha: f32, out: &mut Vec<QuadInstance>) {
        if depth > 8 || *count >= 64 { return; }
        let Some(node) = tree.get(id) else { return };
        for &child in &node.children {
            if *count >= 64 { return; }
            *count += 1;
            if let Some(shape) = tree.get(child) {
                paint_element(&shape.tag, |key| shape.prop(key), fill, stroke, thickness, rect, view, color, alpha, out);
                children(tree, child, depth + 1, count, fill, stroke, thickness, rect, view, color, alpha, out);
            }
        }
    }
    children(tree, id, 0, &mut 0, fill, stroke, thickness, rect, view, color, alpha, out);
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(svg_color("none", [1.0, 1.0, 1.0, 1.0], 1.0), None);
        assert_eq!(svg_color("currentColor", [0.2, 0.4, 0.6, 0.5], 1.0), Some([0.2, 0.4, 0.6, 0.5]));
        assert_eq!(svg_color("#f00", [0.0; 4], 0.5), Some([1.0, 0.0, 0.0, 0.5]));
        assert_eq!(svg_color("#336699", [0.0; 4], 1.0).map(|c| c[2] > 0.5), Some(true));
        assert_eq!(svg_color("not-a-color", [0.0; 4], 1.0), None);
    }

    #[test]
    fn paint_element_inherits_fill_and_skips_stroke_none() {
        let rect = AbsRect { x: 0.0, y: 0.0, w: 24.0, h: 24.0 };
        let mut out = Vec::new();
        paint_element(
            "path",
            |key| match key {
                "d" => Some("M4 4H20V20H4Z"),
                "stroke" => Some("none"),
                _ => None,
            },
            "currentColor",
            "currentColor",
            2.0,
            rect,
            [0.0, 0.0, 24.0, 24.0],
            [0.3, 0.6, 0.9, 1.0],
            1.0,
            &mut out,
        );
        assert!(!out.is_empty());
        assert!(out.iter().all(|q| q.uv[0] == 0.0), "stroke=none 时不应产生描边");
        assert!(out.iter().all(|q| q.color == [0.3, 0.6, 0.9, 1.0]));
    }

    #[test]
    fn paint_element_fill_none_keeps_stroke() {
        let rect = AbsRect { x: 0.0, y: 0.0, w: 24.0, h: 24.0 };
        let mut out = Vec::new();
        paint_element(
            "path",
            |key| match key {
                "d" => Some("M4 4H20V20H4Z"),
                "fill" => Some("none"),
                _ => None,
            },
            "black",
            "currentColor",
            2.0,
            rect,
            [0.0, 0.0, 24.0, 24.0],
            [0.3, 0.6, 0.9, 1.0],
            1.0,
            &mut out,
        );
        assert!(!out.is_empty());
        assert!(out.iter().all(|q| q.uv[0] == -2.0), "fill=none 时只应产生描边");
    }
}

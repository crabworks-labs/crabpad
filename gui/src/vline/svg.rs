//! Finite SVG stroke adapter for the inline Lucide glyphs used by the adapted Vue components.
//! It accepts only geometry and attributes needed by FileIcon and MessageBox; it never loads URLs.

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

fn curve<F: Fn(f32) -> Point>(from: Point, point: F, thickness: f32, rect: AbsRect, view: [f32; 4], color: [f32; 4], out: &mut Vec<QuadInstance>) -> Point {
    let mut previous = from;
    for i in 1..=16 {
        let next = point(i as f32 / 16.0);
        draw_segment(previous, next, thickness, rect, view, color, out);
        previous = next;
    }
    previous
}

fn paint_path(d: &str, thickness: f32, rect: AbsRect, view: [f32; 4], color: [f32; 4], out: &mut Vec<QuadInstance>) {
    let parts = tokens(d);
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
                draw_segment(pos, subpath, thickness, rect, view, color, out);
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
            'M' => { subpath = next; command = if rel { 'l' } else { 'L' }; }
            'C' => {
                let c1 = pt(nums[0], nums[1]); let c2 = pt(nums[2], nums[3]);
                curve(pos, |t| { let u = 1.0 - t; (u*u*u*pos.0 + 3.0*u*u*t*c1.0 + 3.0*u*t*t*c2.0 + t*t*t*next.0, u*u*u*pos.1 + 3.0*u*u*t*c1.1 + 3.0*u*t*t*c2.1 + t*t*t*next.1) }, thickness, rect, view, color, out);
                control = c2;
            }
            'Q' | 'S' | 'T' => {
                let reflected = (2.0*pos.0 - control.0, 2.0*pos.1 - control.1);
                let c = if command.eq_ignore_ascii_case(&'Q') { pt(nums[0], nums[1]) } else if matches!(previous_command.to_ascii_uppercase(), 'Q' | 'S' | 'T' | 'C') { reflected } else { pos };
                let end = if command.eq_ignore_ascii_case(&'S') { next } else { next };
                curve(pos, |t| { let u = 1.0 - t; (u*u*pos.0 + 2.0*u*t*c.0 + t*t*end.0, u*u*pos.1 + 2.0*u*t*c.1 + t*t*end.1) }, thickness, rect, view, color, out);
                control = c;
            }
            'A' => {
                // SVG elliptical arc endpoint conversion, bounded to the icon-size practical range.
                let (mut rx, mut ry) = (nums[0].abs(), nums[1].abs());
                if rx < 0.001 || ry < 0.001 { draw_segment(pos, next, thickness, rect, view, color, out); }
                else {
                    let phi = nums[2].to_radians(); let (sin, cos) = phi.sin_cos();
                    let dx = (pos.0 - next.0) / 2.0; let dy = (pos.1 - next.1) / 2.0;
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
                    curve(pos, |t| { let (s, c) = (start + sweep*t).sin_cos(); (center.0 + cos*rx*c - sin*ry*s, center.1 + sin*rx*c + cos*ry*s) }, thickness, rect, view, color, out);
                }
            }
            _ => draw_segment(pos, next, thickness, rect, view, color, out),
        }
        previous_command = command;
        pos = next;
    }
}

fn paint_element<'a>(kind: &str, get: impl Fn(&str) -> Option<&'a str>, thickness: f32, rect: AbsRect, view: [f32; 4], color: [f32; 4], out: &mut Vec<QuadInstance>) {
    let num = |key: &str| get(key).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
    let thickness = get("stroke-width").and_then(|v| v.parse().ok()).unwrap_or(thickness);
    match kind {
        "path" => if let Some(d) = get("d") { paint_path(d, thickness, rect, view, color, out); },
        "circle" | "ellipse" => {
            let (cx, cy) = (num("cx"), num("cy"));
            let (rx, ry) = if kind == "circle" { (num("r"), num("r")) } else { (num("rx"), num("ry")) };
            for i in 0..32 {
                let a = std::f32::consts::TAU * i as f32 / 32.0;
                let b = std::f32::consts::TAU * (i+1) as f32 / 32.0;
                draw_segment((cx+rx*a.cos(), cy+ry*a.sin()), (cx+rx*b.cos(), cy+ry*b.sin()), thickness, rect, view, color, out);
            }
        }
        "rect" => {
            let (x, y, w, h) = (num("x"), num("y"), num("width"), num("height"));
            let corners = [(x,y),(x+w,y),(x+w,y+h),(x,y+h),(x,y)];
            for pair in corners.windows(2) { draw_segment(pair[0], pair[1], thickness, rect, view, color, out); }
        }
        _ => {}
    }
}

pub fn paint_svg(tree: &Tree, id: u32, rect: AbsRect, alpha: f32, out: &mut Vec<QuadInstance>) {
    let Some(node) = tree.get(id) else { return };
    if rect.w <= 0.0 || rect.h <= 0.0 { return; }
    let coords: Vec<f32> = node.prop("viewBox").unwrap_or("0 0 24 24").split_whitespace().filter_map(|s| s.parse().ok()).collect();
    let view = if coords.len() == 4 && coords[2] > 0.0 && coords[3] > 0.0 { [coords[0], coords[1], coords[2], coords[3]] } else { [0.0, 0.0, 24.0, 24.0] };
    let mut color = node.style.color.unwrap_or([0.0, 0.0, 0.0, 1.0]);
    color[3] *= alpha;
    let thickness = node.prop("stroke-width").and_then(|s| s.parse().ok()).unwrap_or(2.0);
    if let Some(markup) = node.prop("innerHTML").filter(|html| html.len() <= 8192) {
        for item in markup.split('<').skip(1).take(64) {
            let tag = item.split('>').next().unwrap_or("");
            let kind = tag.split_whitespace().next().unwrap_or("").trim_end_matches('/');
            paint_element(kind, |key| attribute(tag, key), thickness, rect, view, color, out);
        }
    }
    fn children(tree: &Tree, id: u32, depth: usize, count: &mut usize, thickness: f32, rect: AbsRect, view: [f32; 4], color: [f32; 4], out: &mut Vec<QuadInstance>) {
        if depth > 8 || *count >= 64 { return; }
        let Some(node) = tree.get(id) else { return };
        for &child in &node.children {
            if *count >= 64 { return; }
            *count += 1;
            if let Some(shape) = tree.get(child) {
                paint_element(&shape.tag, |key| shape.prop(key), thickness, rect, view, color, out);
                children(tree, child, depth + 1, count, thickness, rect, view, color, out);
            }
        }
    }
    children(tree, id, 0, &mut 0, thickness, rect, view, color, out);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn path_tokenization_supports_compact_lucide_commands() {
        assert_eq!(tokens("M14 2v5a1 1 0 0 0 1 1h5"), ["M","14","2","v","5","a","1","1","0","0","0","1","1","h","5"]);
        assert_eq!(tokens("m8.4 12.4 2.5 2.5 4.7-5.2"), ["m","8.4","12.4","2.5","2.5","4.7","-5.2"]);
    }
}

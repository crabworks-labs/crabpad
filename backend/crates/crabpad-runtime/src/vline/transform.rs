//! CSS 2D transforms. Matrix multiplication follows CSS column-vector order.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine(pub [f32; 6]);

impl Default for Affine { fn default() -> Self { Self::IDENTITY } }

impl Affine {
    pub fn interpolate(self, to: Self, progress: f64) -> Option<Self> {
        if !progress.is_finite() { return None; }
        let mut from = Decomposed::new(self)?;
        let mut to_parts = Decomposed::new(to)?;
        if progress == 0.0 { return Some(self); }
        if progress == 1.0 { return Some(to); }
        if (from.scale[0] < 0.0 && to_parts.scale[1] < 0.0) || (from.scale[1] < 0.0 && to_parts.scale[0] < 0.0) {
            from.scale = from.scale.map(|value| -value);
            from.angle += if from.angle < 0.0 { std::f64::consts::PI } else { -std::f64::consts::PI };
        }
        let tau = std::f64::consts::TAU;
        from.angle %= tau; to_parts.angle %= tau;
        if (from.angle - to_parts.angle).abs() > std::f64::consts::PI {
            if from.angle > to_parts.angle { from.angle -= tau; } else { to_parts.angle -= tau; }
        }
        let mix = |a: f64, b: f64| a + (b - a) * progress;
        let scale = std::array::from_fn::<_, 2, _>(|i| mix(from.scale[i], to_parts.scale[i]));
        let remainder = std::array::from_fn::<_, 4, _>(|i| mix(from.remainder[i], to_parts.remainder[i]));
        let (sin, cos) = mix(from.angle, to_parts.angle).sin_cos();
        let [a, b, c, d] = remainder;
        let result = Self([
            (a * cos + c * sin) * scale[0], (b * cos + d * sin) * scale[0],
            (c * cos - a * sin) * scale[1], (d * cos - b * sin) * scale[1],
            mix(from.translation[0], to_parts.translation[0]), mix(from.translation[1], to_parts.translation[1]),
        ].map(|value| value as f32));
        result.0.iter().all(|value| value.is_finite()).then_some(result)
    }
    pub const IDENTITY: Self = Self([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    pub fn translation(x: f32, y: f32) -> Self { Self([1.0, 0.0, 0.0, 1.0, x, y]) }
    pub fn is_translation(self) -> bool { self.0[..4] == [1.0,0.0,0.0,1.0] }
    pub fn about(self, point: [f32; 2]) -> Self {
        Self::translation(point[0],point[1]).concat(self).concat(Self::translation(-point[0],-point[1]))
    }
    pub fn concat(self, rhs: Self) -> Self {
        let [a,b,c,d,e,f] = self.0;
        let [g,h,i,j,k,l] = rhs.0;
        Self([a*g+c*h, b*g+d*h, a*i+c*j, b*i+d*j, a*k+c*l+e, b*k+d*l+f])
    }
    pub fn point(self, [x,y]: [f32; 2]) -> [f32; 2] {
        let [a,b,c,d,e,f] = self.0;
        [a*x+c*y+e, b*x+d*y+f]
    }
    pub fn inverse(self) -> Option<Self> {
        if !self.0.iter().all(|v| v.is_finite()) { return None; }
        let [a,b,c,d,e,f] = self.0.map(f64::from);
        let det = a*d-b*c;
        if det == 0.0 { return None; }
        let out = Self([d/det,-b/det,-c/det,a/det,(c*f-d*e)/det,(b*e-a*f)/det].map(|v| v as f32));
        out.0.iter().all(|v| v.is_finite()).then_some(out)
    }
    pub fn bounds(self, [x,y,w,h]: [f32; 4]) -> [f32; 4] {
        let points = [[x,y],[x+w,y],[x,y+h],[x+w,y+h]].map(|p| self.point(p));
        let min = [points.iter().map(|p|p[0]).fold(f32::INFINITY,f32::min),
            points.iter().map(|p|p[1]).fold(f32::INFINITY,f32::min)];
        let max = [points.iter().map(|p|p[0]).fold(f32::NEG_INFINITY,f32::max),
            points.iter().map(|p|p[1]).fold(f32::NEG_INFINITY,f32::max)];
        [min[0],min[1],max[0]-min[0],max[1]-min[1]]
    }
}

// CSS Transforms' signed-axis decomposition: M = remainder * rotation * scale,
// with translation retained in frame coordinates. Singular endpoints are discrete.
struct Decomposed {
    translation: [f64; 2],
    scale: [f64; 2],
    angle: f64,
    remainder: [f64; 4],
}

impl Decomposed {
    fn new(matrix: Affine) -> Option<Self> {
        if !matrix.0.iter().all(|value| value.is_finite()) { return None; }
        let [mut a, mut b, mut c, mut d, x, y] = matrix.0.map(f64::from);
        let determinant = a * d - b * c;
        if determinant == 0.0 { return None; }
        let mut scale = [a.hypot(b), c.hypot(d)];
        if determinant < 0.0 { if a < d { scale[0] = -scale[0]; } else { scale[1] = -scale[1]; } }
        a /= scale[0]; b /= scale[0]; c /= scale[1]; d /= scale[1];
        let angle = b.atan2(a);
        let (sin, cos) = angle.sin_cos();
        let remainder = [cos * a - sin * c, cos * b - sin * d, sin * a + cos * c, sin * b + cos * d];
        Some(Self { translation: [x, y], scale, angle, remainder })
    }
}

/// Used CSS corner radii, ordered top-left, top-right, bottom-right, bottom-left.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CornerRadii(pub [[f32; 2]; 4]);

impl CornerRadii {
    pub fn uniform(radius: f32) -> Self { Self([[radius.max(0.0); 2]; 4]) }
    pub fn normalize(self, [width, height]: [f32; 2]) -> Self {
        let mut scale = 1.0_f32;
        for (side, sum) in [(width, self.0[0][0] + self.0[1][0]), (width, self.0[3][0] + self.0[2][0]),
            (height, self.0[0][1] + self.0[3][1]), (height, self.0[1][1] + self.0[2][1])] {
            if sum > 0.0 { scale = scale.min(side.max(0.0) / sum); }
        }
        Self(self.0.map(|corner| corner.map(|radius| (radius * scale).max(0.0))))
    }
    pub fn uniform_circle(self) -> Option<f32> {
        self.0.iter().all(|corner| *corner == [self.0[0][0]; 2]).then_some(self.0[0][0])
    }
    pub fn is_square(self) -> bool { self.0.iter().all(|corner| corner[0] <= 0.0 || corner[1] <= 0.0) }
    pub fn inset(self, [top, right, bottom, left]: [f32; 4], size: [f32; 2]) -> Self {
        let widths = [[left, top], [right, top], [right, bottom], [left, bottom]];
        Self(std::array::from_fn(|corner| std::array::from_fn(|axis|
            (self.0[corner][axis] - widths[corner][axis]).max(0.0)))).normalize(size)
    }
    pub fn spread(self, amount: f32, size: [f32; 2]) -> Self {
        Self(self.0.map(|corner| corner.map(|radius| if radius > 0.0 { (radius + amount).max(0.0) } else { 0.0 }))).normalize(size)
    }
    pub fn contains(self, rect: [f32; 4], [x, y]: [f32; 2]) -> bool {
        if x < rect[0] || y < rect[1] || x >= rect[0] + rect[2] || y >= rect[1] + rect[3] { return false; }
        let point = [x - rect[0], y - rect[1]];
        for (i, [rx, ry]) in self.0.into_iter().enumerate() {
            if rx <= 0.0 || ry <= 0.0 { continue; }
            let left = i == 0 || i == 3;
            let top = i < 2;
            let dx = if left { point[0] } else { rect[2] - point[0] };
            let dy = if top { point[1] } else { rect[3] - point[1] };
            if dx < rx && dy < ry && ((dx - rx) / rx).powi(2) + ((dy - ry) / ry).powi(2) > 1.0 { return false; }
        }
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoundedShape {
    pub rect: [f32; 4],
    pub corners: CornerRadii,
}

/// A caster and an independent knockout/owner. Blur keeps the existing bounded falloff.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CurveMask {
    pub caster: RoundedShape,
    pub owner: RoundedShape,
    pub blur: f32,
    pub inset: bool,
    pub edge: Option<u8>,
}

/// A clipping/compositing boundary frozen in frame space, independent of later transforms.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoundedClip {
    pub rect: [f32; 4],
    pub radius: f32,
    pub transform: Affine,
    pub corners: Option<CornerRadii>,
    pub effect: Option<CurveMask>,
}

impl RoundedClip {
    pub fn uniform(rect: [f32; 4], radius: f32, transform: Affine) -> Self {
        Self { rect, radius, transform, corners: None, effect: None }
    }
    pub fn shape(rect: [f32; 4], corners: CornerRadii, transform: Affine) -> Self {
        Self { rect, radius: corners.uniform_circle().unwrap_or(0.0), transform, corners: Some(corners), effect: None }
    }
    pub fn radii(self) -> CornerRadii { self.corners.unwrap_or_else(|| CornerRadii::uniform(self.radius)) }
    pub fn contains(self, point: [f32; 2]) -> bool { self.radii().contains(self.rect, point) }
    pub fn contains_local(rect: [f32; 4], radius: f32, point: [f32; 2]) -> bool {
        CornerRadii::uniform(radius.min(rect[2].min(rect[3]) * 0.5)).contains(rect, point)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Length { Px(f32), Percent(f32), Mixed { px: f32, percent: f32 } }

impl Length {
    fn parse(value: &str) -> Option<Self> {
        let value = value.to_ascii_lowercase();
        if value.starts_with("calc(") {
            let terms = super::style::parse_calc_inset(&value)?;
            return Some(if terms.percent == 0.0 { Self::Px(terms.px) } else if terms.px == 0.0 { Self::Percent(terms.percent) }
                else { Self::Mixed { px: terms.px, percent: terms.percent } });
        }
        if let Some(number) = value.strip_suffix("px") { return number_value(number).map(Self::Px); }
        if let Some(number) = value.strip_suffix('%') { return number_value(number).map(|v| Self::Percent(v / 100.0)); }
        (number_value(&value)? == 0.0).then_some(Self::Px(0.0))
    }
    fn resolve(self, axis: f32) -> f32 {
        match self { Self::Px(v) => v, Self::Percent(v) => v * axis, Self::Mixed { px, percent } => px + percent * axis }
    }
    fn scale(&mut self, dpi: f32) {
        match self { Self::Px(v) | Self::Mixed { px: v, .. } => *v *= dpi, Self::Percent(_) => {} }
    }
    fn interpolate(self, to: Self, progress: f64) -> Option<Self> {
        let parts = |value| match value { Self::Px(v) => [v, 0.0], Self::Percent(v) => [0.0, v], Self::Mixed { px, percent } => [px, percent] };
        let (a, b) = (parts(self), parts(to));
        let px = mix_number(a[0], b[0], progress)?;
        let percent = mix_number(a[1], b[1], progress)?;
        Some(if percent == 0.0 { Self::Px(px) } else if px == 0.0 { Self::Percent(percent) } else { Self::Mixed { px, percent } })
    }
}

fn mix_number(a: f32, b: f32, progress: f64) -> Option<f32> {
    let result = (f64::from(a) + (f64::from(b) - f64::from(a)) * progress) as f32;
    result.is_finite().then_some(result)
}

fn number_value(value: &str) -> Option<f32> { value.parse::<f32>().ok().filter(|v|v.is_finite()) }
fn angle(value: &str) -> Option<f32> {
    let value = value.to_ascii_lowercase();
    for (unit, factor) in [("deg",std::f32::consts::PI/180.0),("grad",std::f32::consts::PI/200.0),
        ("rad",1.0),("turn",std::f32::consts::TAU)] {
        if let Some(n) = value.strip_suffix(unit) {
            let result = number_value(n)?*factor;
            return result.is_finite().then_some(result);
        }
    }
    (number_value(&value)? == 0.0).then_some(0.0)
}

#[derive(Clone, Debug, PartialEq)]
enum TransformOp {
    Translate([Length; 2]), Scale([f32; 2]), Rotate(f32), Skew([f32; 2]), SkewX(f32), SkewY(f32), Matrix(Affine),
    Interpolated { from: Box<Transform>, to: Box<Transform>, progress: f64 },
}

impl TransformOp {
    fn identity(&self) -> Self {
        match self {
            Self::Translate(_) => Self::Translate([Length::Px(0.0); 2]), Self::Scale(_) => Self::Scale([1.0; 2]),
            Self::Rotate(_) => Self::Rotate(0.0), Self::Skew(_) => Self::Skew([0.0; 2]),
            Self::SkewX(_) => Self::SkewX(0.0), Self::SkewY(_) => Self::SkewY(0.0), _ => Self::Matrix(Affine::IDENTITY),
        }
    }
    fn interpolate(&self, to: &Self, progress: f64) -> Option<Self> {
        Some(match (self, to) {
            (Self::Translate(a), Self::Translate(b)) => Self::Translate([a[0].interpolate(b[0], progress)?, a[1].interpolate(b[1], progress)?]),
            (Self::Scale(a), Self::Scale(b)) => Self::Scale([mix_number(a[0], b[0], progress)?, mix_number(a[1], b[1], progress)?]),
            (Self::Rotate(a), Self::Rotate(b)) => Self::Rotate(mix_number(*a, *b, progress)?),
            (Self::Skew(a), Self::Skew(b)) => Self::Skew([mix_number(a[0], b[0], progress)?, mix_number(a[1], b[1], progress)?]),
            (Self::SkewX(a), Self::SkewX(b)) => Self::SkewX(mix_number(*a, *b, progress)?),
            (Self::SkewY(a), Self::SkewY(b)) => Self::SkewY(mix_number(*a, *b, progress)?),
            (Self::Matrix(a), Self::Matrix(b)) => Self::Matrix(a.interpolate(*b, progress)?),
            _ => return None,
        })
    }
    fn matrix(&self, size: [f32; 2]) -> Option<Affine> {
        Some(match self {
            Self::Translate([x, y]) => Affine::translation(x.resolve(size[0]), y.resolve(size[1])),
            Self::Scale([x, y]) => Affine([*x, 0.0, 0.0, *y, 0.0, 0.0]),
            Self::Rotate(angle) => { let (sin, cos) = angle.sin_cos(); Affine([cos, sin, -sin, cos, 0.0, 0.0]) },
            Self::Skew([x, y]) => Affine([1.0, y.tan(), x.tan(), 1.0, 0.0, 0.0]),
            Self::SkewX(x) => Affine([1.0, 0.0, x.tan(), 1.0, 0.0, 0.0]),
            Self::SkewY(y) => Affine([1.0, y.tan(), 0.0, 1.0, 0.0, 0.0]),
            Self::Matrix(matrix) => *matrix,
            Self::Interpolated { from, to, progress } => {
                let (a, b) = (from.resolve(size)?, to.resolve(size)?);
                a.interpolate(b, *progress).unwrap_or(if *progress < 0.5 { a } else { b })
            },
        })
    }
    fn complexity(&self) -> (usize, usize) {
        match self {
            Self::Interpolated { from, to, .. } => {
                let (a, b) = (from.complexity(), to.complexity());
                (1 + a.0 + b.0, 1 + a.1.max(b.1))
            },
            _ => (1, 1),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Transform(Vec<TransformOp>);

impl Transform {
    pub fn interpolate(&self, to: &Self, progress: f64) -> Option<Self> {
        if !progress.is_finite() { return None; }
        if progress == 0.0 { return Some(self.clone()); }
        if progress == 1.0 { return Some(to.clone()); }
        let (a, b) = (self.complexity(), to.complexity());
        if a.0 + b.0 > 1024 || a.1.max(b.1) >= 16 { return None; }
        let mut result = Vec::new();
        for i in 0..self.0.len().max(to.0.len()) {
            let a = self.0.get(i).cloned().unwrap_or_else(|| to.0[i].identity());
            let b = to.0.get(i).cloned().unwrap_or_else(|| self.0[i].identity());
            if std::mem::discriminant(&a) == std::mem::discriminant(&b) && !matches!(a, TransformOp::Interpolated { .. }) {
                result.push(a.interpolate(&b, progress)?);
            } else {
                result.push(TransformOp::Interpolated {
                    from: Box::new(Self(self.0.get(i..).unwrap_or(&[]).to_vec())),
                    to: Box::new(Self(to.0.get(i..).unwrap_or(&[]).to_vec())), progress,
                });
                break;
            }
        }
        Some(Self(result))
    }

    fn complexity(&self) -> (usize, usize) {
        self.0.iter().fold((0, 0), |(count, depth), op| {
            let (n, d) = op.complexity(); (count + n, depth.max(d))
        })
    }
    pub fn parse(value: &str) -> Result<Option<Self>, &'static str> {
        let mut rest = value.trim();
        if rest.eq_ignore_ascii_case("none") { return Ok(None); }
        if rest.is_empty() || rest.len() > 8192 { return Err("empty or oversized transform"); }
        let mut operations = Vec::new();
        while !rest.is_empty() {
            if operations.len() >= 128 { return Err("transform list exceeds 128 functions"); }
            let open = rest.find('(').ok_or("expected transform function")?;
            let name = &rest[..open];
            if name.is_empty() || !name.bytes().all(|c|c.is_ascii_alphanumeric()) { return Err("invalid transform function name"); }
            let mut depth = 0usize;
            let close = rest.char_indices().skip_while(|(i, _)| *i < open).find_map(|(i, ch)| {
                match ch { '(' => depth += 1, ')' => { depth -= 1; if depth == 0 { return Some(i); } }, _ => {} }
                None
            }).ok_or("unclosed transform function")?;
            let args: Vec<_> = rest[open+1..close].split(',').map(str::trim).collect();
            let op = Self::function(&name.to_ascii_lowercase(),&args).ok_or("invalid or unsupported 2D transform")?;
            operations.push(op);
            rest = rest[close+1..].trim_start();
        }
        Ok(Some(Self(operations)))
    }

    fn function(name: &str, args: &[&str]) -> Option<TransformOp> {
        let matrix = |values| Some(TransformOp::Matrix(Affine(values)));
        let n = |i| number_value(*args.get(i)?);
        let a = |i| angle(*args.get(i)?);
        let length = |i| Length::parse(*args.get(i)?);
        let zero = Length::Px(0.0);
        match name {
            "translate" if (1..=2).contains(&args.len()) => Some(TransformOp::Translate([length(0)?,if args.len()==2 {length(1)?} else {zero}])),
            "translatex" if args.len()==1 => Some(TransformOp::Translate([length(0)?,zero])),
            "translatey" if args.len()==1 => Some(TransformOp::Translate([zero,length(0)?])),
            // Planar 3D translation is equivalent; nonzero z is not approximated.
            "translate3d" if args.len()==3 && length(2)?==zero => Some(TransformOp::Translate([length(0)?,length(1)?])),
            "scale" if (1..=2).contains(&args.len()) => Some(TransformOp::Scale([n(0)?, if args.len()==2 {n(1)?} else {n(0)?}])),
            "scalex" if args.len()==1 => Some(TransformOp::Scale([n(0)?, 1.0])),
            "scaley" if args.len()==1 => Some(TransformOp::Scale([1.0, n(0)?])),
            "rotate" if args.len()==1 => Some(TransformOp::Rotate(a(0)?)),
            "skew" if (1..=2).contains(&args.len()) => Some(TransformOp::Skew([a(0)?, if args.len()==2 {a(1)?} else {0.0}])),
            "skewx" if args.len()==1 => Some(TransformOp::SkewX(a(0)?)),
            "skewy" if args.len()==1 => Some(TransformOp::SkewY(a(0)?)),
            "matrix" if args.len()==6 => matrix([n(0)?,n(1)?,n(2)?,n(3)?,n(4)?,n(5)?]),
            _ => None,
        }
    }

    pub fn resolve(&self, size: [f32; 2]) -> Option<Affine> {
        let mut out=Affine::IDENTITY;
        for op in &self.0 {
            out=out.concat(op.matrix(size)?);
            if !out.0.iter().all(|v|v.is_finite()) { return None; }
        }
        Some(out)
    }

    pub fn scale_lengths(&mut self, dpi: f32) {
        for op in &mut self.0 {
            match op {
                TransformOp::Translate(values) => values.iter_mut().for_each(|v|v.scale(dpi)),
                TransformOp::Matrix(matrix) => { matrix.0[4]*=dpi; matrix.0[5]*=dpi; }
                TransformOp::Interpolated { from, to, .. } => { from.scale_lengths(dpi); to.scale_lengths(dpi); }
                _ => {}
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TransformOrigin([Length; 2]);

impl Default for TransformOrigin { fn default() -> Self { Self([Length::Percent(0.5);2]) } }
impl TransformOrigin {
    pub fn interpolate(self, to: Self, progress: f64) -> Option<Self> {
        Some(Self([self.0[0].interpolate(to.0[0], progress)?, self.0[1].interpolate(to.0[1], progress)?]))
    }
    pub fn parse(value: &str) -> Option<Self> {
        let value=value.to_ascii_lowercase();
        let mut parts: Vec<_>=value.split_whitespace().collect();
        if parts.len()==3 {
            if Length::parse(parts.pop()?)?!=Length::Px(0.0) { return None; }
        }
        let horizontal=|v| match v { "left"=>Some(Length::Percent(0.0)),"center"=>Some(Length::Percent(0.5)),"right"=>Some(Length::Percent(1.0)),_=>Length::parse(v) };
        let vertical=|v| match v { "top"=>Some(Length::Percent(0.0)),"center"=>Some(Length::Percent(0.5)),"bottom"=>Some(Length::Percent(1.0)),_=>Length::parse(v) };
        match parts.as_slice() {
            [v] if matches!(*v,"top"|"bottom") => Some(Self([Length::Percent(0.5),vertical(v)?])),
            [v] => Some(Self([horizontal(v)?,Length::Percent(0.5)])),
            [x,y] if matches!(*x,"top"|"bottom") || matches!(*y,"left"|"right") => Some(Self([horizontal(y)?,vertical(x)?])),
            [x,y] => Some(Self([horizontal(x)?,vertical(y)?])),
            _=>None,
        }
    }
    pub fn resolve(self, size: [f32; 2]) -> [f32; 2] { [self.0[0].resolve(size[0]),self.0[1].resolve(size[1])] }
    pub fn scale_lengths(&mut self, dpi: f32) { self.0.iter_mut().for_each(|v|v.scale(dpi)); }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(actual: &[f32], expected: &[f32]) {
        assert_eq!(actual.len(), expected.len());
        assert!(actual.iter().zip(expected).all(|(a,b)| (a-b).abs() < 0.0001), "actual={actual:?} expected={expected:?}");
    }

    #[test]
    fn affine_order_inverse_and_four_corner_bounds() {
        let translation = Affine::translation(10.0,5.0);
        let rotation = Affine([0.0,1.0,-1.0,0.0,0.0,0.0]);
        close(&translation.concat(rotation).point([2.0,3.0]), &[7.0,7.0]);
        close(&rotation.concat(translation).point([2.0,3.0]), &[-8.0,12.0]);
        let matrix = Affine([2.0,1.0,0.5,3.0,-4.0,7.0]);
        close(&matrix.inverse().unwrap().point(matrix.point([13.0,-2.0])), &[13.0,-2.0]);
        close(&rotation.bounds([5.0,6.0,7.0,8.0]), &[-14.0,5.0,8.0,7.0]);
        assert!(Affine([0.0,0.0,0.0,1.0,2.0,3.0]).inverse().is_none());
        assert!(Affine([1.0,0.0,0.0,f32::NAN,0.0,0.0]).inverse().is_none());
        assert!(Affine([1e-10,0.0,0.0,1e-10,0.0,0.0]).inverse().is_some(), "small nonsingular scale is not zero");
    }

    #[test]
    fn transform_lists_keep_order_units_percentages_and_matrix_translation_dpi() {
        for (css, point) in [
            ("translate(10px,5px) translateX(7px)", [19.0,8.0]),
            ("translate(10px,5px) rotate(90deg)", [7.0,7.0]),
            ("rotate(.25turn) translate(10px,5px)", [-8.0,12.0]),
            ("rotate(100grad)", [-3.0,2.0]),
            ("rotate(1.57079632679rad)", [-3.0,2.0]),
            ("scale(2,3)", [4.0,9.0]),
            ("scaleX(-2) scaleY(.5)", [-4.0,1.5]),
            ("skew(45deg,0deg)", [5.0,3.0]),
            ("skewY(45deg)", [2.0,5.0]),
            ("matrix(1,.5,.5,1,5,2)", [8.5,6.0]),
            ("translate3d(10px,5px,0)", [12.0,8.0]),
        ] {
            let transform=Transform::parse(css).unwrap().unwrap();
            close(&transform.resolve([100.0,50.0]).unwrap().point([2.0,3.0]), &point);
        }
        let mut transform=Transform::parse("scale(2) translate(10px,-50%) matrix(1,0,0,1,5,2)").unwrap().unwrap();
        transform.scale_lengths(2.0);
        close(&transform.resolve([200.0,100.0]).unwrap().point([4.0,6.0]), &[68.0,-80.0]);
        assert_eq!(Transform::parse("NONE"),Ok(None));
        assert!(Transform::parse("translate(0)").unwrap().is_some(), "identity declaration still creates a context");
        assert!(Transform::parse("scale(0)").unwrap().unwrap().resolve([1.0,1.0]).unwrap().inverse().is_none());
    }

    #[test]
    fn transform_rejects_the_whole_invalid_or_unsupported_list_and_has_a_bound() {
        for css in ["", "translate(1)", "translate(1px,)", "rotate(2)", "scale(2) garbage", "none scale(1)",
            "translate(1px) rotateX(30deg)", "translate3d(1px,2px,3px)", "perspective(100px)",
            "translate(1px 2px)", "translate (2px)", "scale(NaN)", "matrix(1,0,0,1,1e40,0)",
            "rotate(0) junk(1)", "translate(calc(10% * 2))", "scale()", "skew(0,,0)", "rotate(0))"] {
            assert!(Transform::parse(css).is_err(), "must reject whole declaration: {css}");
        }
        assert!(Transform::parse(&"scale(1) ".repeat(128)).is_ok());
        assert!(Transform::parse(&"scale(1) ".repeat(129)).is_err());
        assert!(Transform::parse("scale(1e30) scale(1e30)").unwrap().unwrap().resolve([1.0,1.0]).is_none());
    }

    #[test]
    fn transform_origin_axis_keywords_percentages_and_pixel_dpi() {
        for (css, expected) in [("center",[50.0,25.0]),("left",[0.0,25.0]),("top",[50.0,0.0]),
            ("right bottom",[100.0,50.0]),("bottom right",[100.0,50.0]),("top center",[50.0,0.0]),
            ("25% 10px",[25.0,10.0]),("10px",[10.0,25.0]),("0 0 0px",[0.0,0.0])] {
            close(&TransformOrigin::parse(css).unwrap().resolve([100.0,50.0]),&expected);
        }
        let mut origin=TransformOrigin::parse("25% 10px").unwrap();
        origin.scale_lengths(2.0);
        close(&origin.resolve([200.0,100.0]), &[50.0,20.0]);
        for css in ["", "left right", "top bottom", "0 0 2px", "NaNpx 0", "50% auto", "1 2"] {
            assert!(TransformOrigin::parse(css).is_none(), "invalid origin {css}");
        }
    }
}

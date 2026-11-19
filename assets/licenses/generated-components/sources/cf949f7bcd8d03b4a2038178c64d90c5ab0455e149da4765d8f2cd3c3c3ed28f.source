//! Bounded CSS timing declarations shared by native transitions and keyframes.

use std::collections::{BTreeMap, HashSet};
use std::time::{Duration, Instant};
use super::style::{BoxShadow, CalcInset, Dim, LineHeight, Style};

const MAX_ITEMS: usize = 32;
const MAX_TIME_MS: f64 = 86_400_000.0;
const FRAME_TIME: Duration = Duration::from_nanos(16_666_667);

/// Per-instance state, in logical CSS units. Resolving a frame only writes its clone.
#[derive(Default)]
pub struct TransitionTimeline {
    nodes: BTreeMap<u32, NodeTransitions>,
    seen: HashSet<u32>,
    deadline: Option<Instant>,
    events: Vec<TransitionEvent>,
    paused: Option<Instant>,
}

struct NodeTransitions {
    values: Vec<Value>,
    running: BTreeMap<Property, Running>,
}

#[derive(Clone, Copy)]
struct Timing {
    duration_ms: f64,
    delay_ms: f64,
    easing: Easing,
}

#[derive(Clone)]
struct Running {
    from: Value,
    to: Value,
    reverse_start: Value,
    factor: f64,
    start: Instant,
    timing: Timing,
    started: bool,
}

impl Running {
    fn event(&self, id: u32, property: Property, kind: &'static str, elapsed_ms: f64) -> TransitionEvent {
        TransitionEvent { id, kind, property_name: property.name(), elapsed_time: elapsed_ms / 1000.0 }
    }
    fn initial_elapsed(&self) -> f64 { (-self.timing.delay_ms).clamp(0.0, self.timing.duration_ms) }
    fn active_elapsed(&self, now: Instant) -> f64 {
        (self.elapsed_ms(now) - self.timing.delay_ms).clamp(0.0, self.timing.duration_ms)
    }
    fn advance(&mut self, id: u32, property: Property, now: Instant, events: &mut Vec<TransitionEvent>) -> bool {
        if !self.started && self.elapsed_ms(now) >= self.timing.delay_ms {
            events.push(self.event(id, property, "transitionstart", self.initial_elapsed()));
            self.started = true;
        }
        if now < self.end() { return false; }
        events.push(self.event(id, property, "transitionend", self.timing.duration_ms));
        true
    }
    fn elapsed_ms(&self, now: Instant) -> f64 { now.saturating_duration_since(self.start).as_secs_f64() * 1000.0 }
    fn end(&self) -> Instant { self.start + Duration::from_secs_f64((self.timing.duration_ms + self.timing.delay_ms).max(0.0) / 1000.0) }
    fn progress(&self, now: Instant) -> f64 {
        let elapsed = self.elapsed_ms(now) - self.timing.delay_ms;
        if elapsed < 0.0 { return 0.0; }
        if self.timing.duration_ms == 0.0 { return 1.0; }
        self.timing.easing.value((elapsed / self.timing.duration_ms).clamp(0.0, 1.0))
    }
    fn value(&self, now: Instant) -> Value {
        if self.elapsed_ms(now) < self.timing.delay_ms { return self.from.clone(); }
        if now >= self.end() { return self.to.clone(); }
        self.from.interpolate(&self.to, self.progress(now)).unwrap_or_else(|| self.to.clone())
    }
    fn deadline(&self, now: Instant) -> Instant {
        if self.elapsed_ms(now) < self.timing.delay_ms {
            self.start + Duration::from_secs_f64(self.timing.delay_ms / 1000.0)
        } else { (now + FRAME_TIME).min(self.end()) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Property {
    Opacity, Color, BackgroundColor, BorderColor(u8), OutlineColor, FontSize, LineHeight, LetterSpacing,
    Width, Height, MinWidth, MinHeight, MaxWidth, MaxHeight, FlexBasis, FlexGrow, FlexShrink,
    Margin(u8), Padding(u8), Gap(u8), Inset(u8), BorderWidth(u8), BorderRadius(u8), OutlineWidth, OutlineOffset, BoxShadow,
    Transform, TransformOrigin,
}

impl Property {
    const ALL: [Self; 47] = [Self::Opacity, Self::Color, Self::BackgroundColor,
        Self::BorderColor(0), Self::BorderColor(1), Self::BorderColor(2), Self::BorderColor(3), Self::OutlineColor,
        Self::FontSize, Self::LineHeight, Self::LetterSpacing, Self::Width, Self::Height, Self::MinWidth, Self::MinHeight,
        Self::MaxWidth, Self::MaxHeight, Self::FlexBasis, Self::FlexGrow, Self::FlexShrink,
        Self::Margin(0), Self::Margin(1), Self::Margin(2), Self::Margin(3),
        Self::Padding(0), Self::Padding(1), Self::Padding(2), Self::Padding(3), Self::Gap(0), Self::Gap(1),
        Self::Inset(0), Self::Inset(1), Self::Inset(2), Self::Inset(3),
        Self::BorderWidth(0), Self::BorderWidth(1), Self::BorderWidth(2), Self::BorderWidth(3),
        Self::BorderRadius(0), Self::BorderRadius(1), Self::BorderRadius(2), Self::BorderRadius(3),
        Self::OutlineWidth, Self::OutlineOffset, Self::BoxShadow, Self::Transform, Self::TransformOrigin];
    fn name(self) -> &'static str {
        match self {
            Self::Opacity => "opacity", Self::Color => "color", Self::BackgroundColor => "background-color",
            Self::BorderColor(edge) => ["border-top-color", "border-right-color", "border-bottom-color", "border-left-color"][edge as usize],
            Self::OutlineColor => "outline-color",
            Self::FontSize => "font-size", Self::LineHeight => "line-height", Self::LetterSpacing => "letter-spacing",
            Self::Width => "width", Self::Height => "height", Self::MinWidth => "min-width", Self::MinHeight => "min-height",
            Self::MaxWidth => "max-width", Self::MaxHeight => "max-height", Self::FlexBasis => "flex-basis",
            Self::FlexGrow => "flex-grow", Self::FlexShrink => "flex-shrink",
            Self::BorderRadius(corner) => ["border-top-left-radius", "border-top-right-radius", "border-bottom-right-radius", "border-bottom-left-radius"][corner as usize],
            Self::Transform => "transform", Self::TransformOrigin => "transform-origin",
            Self::OutlineWidth => "outline-width", Self::OutlineOffset => "outline-offset", Self::BoxShadow => "box-shadow",
            Self::Margin(edge) => ["margin-top", "margin-right", "margin-bottom", "margin-left"][edge as usize],
            Self::Padding(edge) => ["padding-top", "padding-right", "padding-bottom", "padding-left"][edge as usize],
            Self::Gap(axis) => ["row-gap", "column-gap"][axis as usize],
            Self::Inset(edge) => ["top", "right", "bottom", "left"][edge as usize],
            Self::BorderWidth(edge) => ["border-top-width", "border-right-width", "border-bottom-width", "border-left-width"][edge as usize],
        }
    }
    fn matches(self, name: &str) -> bool {
        name == "all" || name == self.name() || match self {
            Self::BackgroundColor => name == "background", Self::Margin(_) => name == "margin", Self::Padding(_) => name == "padding",
            Self::Gap(_) => name == "gap", Self::Inset(_) => name == "inset", Self::FontSize | Self::LineHeight => name == "font",
            Self::BorderColor(edge) => name == "border" || name == "border-color"
                || name == ["border-top", "border-right", "border-bottom", "border-left"][edge as usize],
            Self::BorderWidth(edge) => name == "border" || name == "border-width"
                || name == ["border-top", "border-right", "border-bottom", "border-left"][edge as usize],
            Self::BorderRadius(_) => name == "border-radius",
            Self::OutlineColor | Self::OutlineWidth => name == "outline",
            Self::FlexBasis | Self::FlexGrow | Self::FlexShrink => name == "flex", _ => false,
        }
    }
    fn size_index(self) -> Option<usize> {
        match self { Self::Width => Some(0), Self::Height => Some(1), Self::MinWidth => Some(2),
            Self::MinHeight => Some(3), Self::MaxWidth => Some(4), Self::MaxHeight => Some(5), _ => None }
    }

    fn value(self, style: &Style) -> Value {
        if let Some(math) = self.size_index().and_then(|index| style.size_math[index].as_ref()) {
            return Value::Math(math.clone());
        }
        match self {
            Self::Opacity => Value::Number(style.opacity.unwrap_or(1.0)),
            Self::Color => Value::Color(style.color.unwrap_or(super::paint::DEFAULT_TEXT)),
            Self::BackgroundColor => Value::Color(style.background.unwrap_or([0.0; 4])),
            Self::BorderColor(edge) => Value::Color(style.effective_border_colors()[edge as usize].unwrap_or(super::paint::DEFAULT_TEXT)),
            Self::OutlineColor => Value::Color(style.outline.color.or(style.color).unwrap_or(super::paint::DEFAULT_TEXT)),
            Self::FontSize => Value::Px(style.font_size.unwrap_or(13.0)),
            Self::LetterSpacing => Value::Px(style.letter_spacing.unwrap_or(0.0)),
            Self::LineHeight => match style.line_height {
                Some(LineHeight::Px(v)) => Value::Px(v), Some(LineHeight::Number(v)) => Value::Number(v), _ => Value::Unresolved,
            },
            Self::Width | Self::Height => {
                let axis = usize::from(self == Self::Height);
                style.size_calc[axis].map(Value::Inset).unwrap_or_else(||
                    Value::dimension(if axis == 0 { style.width } else { style.height }.unwrap_or(Dim::Auto)))
            },
            Self::MinWidth => Value::dimension(style.min_width.unwrap_or(Dim::Auto)),
            Self::MinHeight => Value::dimension(style.min_height.unwrap_or(Dim::Auto)),
            Self::MaxWidth => Value::dimension(style.max_width.unwrap_or(Dim::Auto)),
            Self::MaxHeight => Value::dimension(style.max_height.unwrap_or(Dim::Auto)),
            Self::FlexBasis => Value::dimension(style.flex_basis.unwrap_or(Dim::Auto)),
            Self::FlexGrow => Value::Number(style.flex_grow.unwrap_or(0.0)), Self::FlexShrink => Value::Number(style.flex_shrink.unwrap_or(1.0)),
            Self::Margin(edge) => Value::dimension(style.margin_value(edge as usize)),
            Self::Padding(edge) => Value::dimension(style.padding_value(edge as usize)),
            Self::Gap(axis) => Value::dimension(style.gap_value(axis as usize)),
            Self::Inset(edge) => match style.inset_calc[edge as usize] {
                Some(value) => Value::Inset(value),
                None => match style.inset[edge as usize] {
                    Some(Dim::Px(px)) => Value::Inset(CalcInset { px, percent: 0.0 }),
                    Some(Dim::Percent(percent)) => Value::Inset(CalcInset { px: 0.0, percent }), _ => Value::Unresolved,
                },
            },
            Self::BorderWidth(edge) => { let b = style.effective_border(); Value::Px([b.top, b.right, b.bottom, b.left][edge as usize]) },
            Self::BorderRadius(corner) => Value::Radius(style.corner_value(corner as usize)), Self::OutlineWidth => Value::Px(style.outline.width),
            Self::Transform => Value::Transform(style.transform.clone().unwrap_or_default()),
            Self::TransformOrigin => Value::Origin(style.transform_origin),
            Self::OutlineOffset => Value::Px(style.outline.offset), Self::BoxShadow => Value::Shadows(style.box_shadow.clone()),
        }
    }
    fn apply(self, value: &Value, style: &mut Style) {
        if let Some(index) = self.size_index() {
            if let Value::Math(math) = value {
                style.size_math[index] = Some(math.clone());
                if index < 2 { style.size_calc[index] = None; }
                return;
            }
            if matches!(value, Value::Px(_) | Value::Percent(_) | Value::Inset(_)) { style.size_math[index] = None; }
        }
        match (self, value) {
            (Self::Opacity, Value::Number(v)) => style.opacity = Some(v.clamp(0.0, 1.0)),
            (Self::Color, Value::Color(v)) => style.color = Some(v.map(|n| n.clamp(0.0, 1.0))),
            (Self::BackgroundColor, Value::Color(v)) => style.background = Some(v.map(|n| n.clamp(0.0, 1.0))),
            (Self::BorderColor(edge), Value::Color(v)) => style.set_border_color(Some(edge as usize), Some(v.map(|n| n.clamp(0.0, 1.0)))),
            (Self::OutlineColor, Value::Color(v)) => style.outline.color = Some(v.map(|n| n.clamp(0.0, 1.0))),
            (Self::FontSize, Value::Px(v)) => style.font_size = Some(v.max(0.0)),
            (Self::LetterSpacing, Value::Px(v)) => style.letter_spacing = Some(*v),
            (Self::LineHeight, Value::Px(v)) => style.line_height = Some(LineHeight::Px(v.max(0.0))),
            (Self::LineHeight, Value::Number(v)) => style.line_height = Some(LineHeight::Number(v.max(0.0))),
            (Self::FlexGrow, Value::Number(v)) => style.flex_grow = Some(v.max(0.0)),
            (Self::FlexShrink, Value::Number(v)) => style.flex_shrink = Some(v.max(0.0)),
            (Self::BorderRadius(corner), Value::Radius(value)) => style.set_corner_value(corner as usize, *value),
            (Self::BorderWidth(edge), Value::Px(v)) => style.set_border_edge(edge as usize, v.max(0.0)),
            (Self::OutlineWidth, Value::Px(v)) => style.outline.width = v.max(0.0),
            (Self::OutlineOffset, Value::Px(v)) => style.outline.offset = *v,
            (Self::Transform, Value::Transform(value)) => style.transform = Some(value.clone()),
            (Self::TransformOrigin, Value::Origin(value)) => style.transform_origin = *value,
            (Self::BoxShadow, Value::Shadows(shadows)) => style.box_shadow = shadows.clone(),
            (Self::Width | Self::Height, Value::Inset(value)) => {
                let axis = usize::from(self == Self::Height);
                style.size_calc[axis] = Some(*value);
                if axis == 0 { style.width = Some(Dim::Percent(value.percent)); }
                else { style.height = Some(Dim::Percent(value.percent)); }
            },
            (Self::Inset(edge), Value::Inset(value)) => {
                let edge = edge as usize;
                if value.percent == 0.0 { style.inset[edge] = Some(Dim::Px(value.px)); style.inset_calc[edge] = None; }
                else if value.px == 0.0 { style.inset[edge] = Some(Dim::Percent(value.percent)); style.inset_calc[edge] = None; }
                else { style.inset[edge] = Some(Dim::Percent(value.percent)); style.inset_calc[edge] = Some(*value); }
            },
            (_, Value::Px(v) | Value::Percent(v)) => {
                let v = if matches!(self, Self::Margin(_)) { *v } else { v.max(0.0) };
                let dim = if matches!(value, Value::Px(_)) { Dim::Px(v) } else { Dim::Percent(v) };
                let px = if matches!(value, Value::Px(_)) { v } else { 0.0 };
                match self {
                    Self::Width => { style.width = Some(dim); style.size_calc[0] = None; },
                    Self::Height => { style.height = Some(dim); style.size_calc[1] = None; },
                    Self::MinWidth => style.min_width = Some(dim), Self::MinHeight => style.min_height = Some(dim),
                    Self::MaxWidth => style.max_width = Some(dim), Self::MaxHeight => style.max_height = Some(dim),
                    Self::FlexBasis => style.flex_basis = Some(dim),
                    Self::Margin(edge) | Self::Padding(edge) => {
                        let (values, legacy) = if matches!(self, Self::Padding(_)) {
                            (&mut style.padding_values, &mut style.padding)
                        } else { (&mut style.margin_values, &mut style.margin) };
                        values[edge as usize] = Some(dim);
                        match edge { 0 => legacy.top = px, 1 => legacy.right = px, 2 => legacy.bottom = px, _ => legacy.left = px }
                    },
                    Self::Gap(axis) => { style.gap_values[axis as usize] = Some(dim); style.gap[axis as usize] = px; },
                    _ => {}
                }
            },
            _ => {}
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Value {
    Number(f32), Px(f32), Percent(f32), Color([f32; 4]), Inset(CalcInset), Math(super::style::SizeMath), Shadows(Vec<BoxShadow>),
    Transform(super::transform::Transform), Origin(super::transform::TransformOrigin), Radius(super::style::CornerRadius), Unresolved,
}

impl Value {
    fn dimension(value: Dim) -> Self {
        match value { Dim::Px(v) => Self::Px(v), Dim::Percent(v) => Self::Percent(v), Dim::Auto => Self::Unresolved }
    }
    fn length_math(&self) -> Option<super::style::SizeMath> {
        use super::style::SizeMath;
        match self {
            Self::Math(value) => Some(value.clone()),
            Self::Px(value) => Some(SizeMath::Length(CalcInset { px: *value, percent: 0.0 })),
            Self::Percent(value) => Some(SizeMath::Length(CalcInset { px: 0.0, percent: *value })),
            Self::Inset(value) => Some(SizeMath::Length(*value)),
            _ => None,
        }
    }
    fn interpolate(&self, to: &Self, progress: f64) -> Option<Self> {
        if matches!(self, Self::Math(_)) || matches!(to, Self::Math(_)) {
            return Some(Self::Math(self.length_math()?.interpolate(&to.length_math()?, progress)?));
        }
        let mix = |a: f32, b: f32| {
            let value = (f64::from(a) + (f64::from(b) - f64::from(a)) * progress) as f32;
            value.is_finite().then_some(value)
        };
        Some(match (self, to) {
            (Self::Transform(a), Self::Transform(b)) => Self::Transform(a.interpolate(b, progress)?),
            (Self::Origin(a), Self::Origin(b)) => Self::Origin(a.interpolate(*b, progress)?),
            (Self::Radius(a), Self::Radius(b)) => Self::Radius(super::style::CornerRadius([
                CalcInset { px: mix(a.0[0].px, b.0[0].px)?.max(0.0), percent: mix(a.0[0].percent, b.0[0].percent)?.max(0.0) },
                CalcInset { px: mix(a.0[1].px, b.0[1].px)?.max(0.0), percent: mix(a.0[1].percent, b.0[1].percent)?.max(0.0) },
            ])),
            (Self::Number(a), Self::Number(b)) => Self::Number(mix(*a, *b)?),
            (Self::Px(a), Self::Px(b)) => Self::Px(mix(*a, *b)?),
            (Self::Percent(a), Self::Percent(b)) => Self::Percent(mix(*a, *b)?),
            (Self::Inset(a), Self::Inset(b)) => Self::Inset(CalcInset { px: mix(a.px, b.px)?, percent: mix(a.percent, b.percent)? }),
            (Self::Color(a), Self::Color(b)) => {
                let alpha = mix(a[3], b[3])?;
                let mut out = [0.0, 0.0, 0.0, alpha];
                if alpha > 0.0 { for i in 0..3 { out[i] = mix(a[i] * a[3], b[i] * b[3])? / alpha; } }
                if !out.iter().all(|v| v.is_finite()) { return None; }
                Self::Color(out)
            },
            (Self::Shadows(a), Self::Shadows(b)) => {
                let mut result = Vec::new();
                for i in 0..a.len().max(b.len()) {
                    let inset = a.get(i).or_else(|| b.get(i))?.inset;
                    let empty = BoxShadow { inset, x: 0.0, y: 0.0, blur: 0.0, spread: 0.0, color: [0.0; 4] };
                    let (a, b) = (a.get(i).unwrap_or(&empty), b.get(i).unwrap_or(&empty));
                    if a.inset != b.inset { return None; }
                    let Self::Color(color) = Self::Color(a.color).interpolate(&Self::Color(b.color), progress)? else { return None };
                    result.push(BoxShadow { inset, x: mix(a.x, b.x)?, y: mix(a.y, b.y)?, blur: mix(a.blur, b.blur)?.max(0.0),
                        spread: mix(a.spread, b.spread)?, color: color.map(|n| n.clamp(0.0, 1.0)) });
                }
                Self::Shadows(result)
            },
            _ => return None,
        })
    }
}

pub(crate) struct Presentation(Vec<(Property, Value)>);

impl Presentation {
    pub(crate) fn font_size(&self) -> Option<f32> {
        self.0.iter().find_map(|(property, value)| match (property, value) {
            (Property::FontSize, Value::Px(v)) => Some(v.max(0.0)), _ => None,
        })
    }
    pub(crate) fn is_empty(&self) -> bool { self.0.is_empty() }
    pub(crate) fn apply(&self, style: &mut Style) {
        for (property, value) in &self.0 { property.apply(value, style); }
    }
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct TransitionEvent {
    pub id: u32,
    #[serde(rename = "type")]
    pub kind: &'static str,
    #[serde(rename = "propertyName")]
    pub property_name: &'static str,
    #[serde(rename = "elapsedTime")]
    pub elapsed_time: f64,
}

impl TransitionEvent {
    pub fn id(&self) -> u32 { self.id }
}

/// Remaining native motion time; null means paused or indefinite, not zero.
#[derive(Clone, Debug, serde::Serialize)]
pub(crate) struct MotionInfo {
    name: String,
    #[serde(rename = "remainingMs")]
    remaining_ms: Option<f64>,
}

impl TransitionTimeline {
    pub(crate) fn motion_info(&self, id: u32, now: Instant) -> Vec<MotionInfo> {
        self.nodes.get(&id).into_iter().flat_map(|node| &node.running).map(|(property, running)| MotionInfo {
            name: property.name().to_string(),
            remaining_ms: self.paused.is_none().then(|| running.end().saturating_duration_since(now).as_secs_f64() * 1000.0),
        }).collect()
    }
    pub fn take_events(&mut self) -> Vec<TransitionEvent> { std::mem::take(&mut self.events) }
    pub fn set_visible(&mut self, visible: bool, now: Instant) {
        if !visible {
            self.paused.get_or_insert(now);
            self.deadline = None;
        } else if let Some(paused) = self.paused.take() {
            let elapsed = now.saturating_duration_since(paused);
            for node in self.nodes.values_mut() {
                for animation in node.running.values_mut() { animation.start += elapsed; }
            }
            self.deadline = self.nodes.values().any(|node| !node.running.is_empty()).then_some(now);
        }
    }
    pub fn deadline(&self) -> Option<Instant> { self.deadline }
    pub(crate) fn has_finite_motion(&self) -> bool {
        self.paused.is_none() && self.nodes.values().any(|node| !node.running.is_empty())
    }
    pub(crate) fn begin(&mut self, now: Instant) -> Instant {
        self.seen.clear(); self.deadline = None;
        self.paused.unwrap_or(now)
    }
    pub(crate) fn finish(&mut self, now: Instant) {
        let events = &mut self.events;
        self.nodes.retain(|id, node| {
            if self.seen.contains(id) { return true; }
            for (property, animation) in &node.running {
                events.push(animation.event(*id, *property, "transitioncancel", animation.active_elapsed(now)));
            }
            false
        });
        if self.paused.is_some() { self.deadline = None; }
    }

    pub(crate) fn present(&mut self, id: u32, target: &Style, now: Instant, rendered: bool) -> Presentation {
        if !rendered { return Presentation(Vec::new()); }
        self.seen.insert(id);
        let values = Property::ALL.iter().map(|property| property.value(target)).collect::<Vec<_>>();
        let Some(node) = self.nodes.get_mut(&id) else {
            self.nodes.insert(id, NodeTransitions { values, running: BTreeMap::new() });
            return Presentation(Vec::new());
        };
        let mut output = Vec::new();
        for (index, property) in Property::ALL.into_iter().enumerate() {
            let value = &values[index];
            let previous = &node.values[index];
            let mut running = node.running.remove(&property);
            if running.as_mut().is_some_and(|animation| animation.advance(id, property, now, &mut self.events)) {
                running = None;
            }
            let timing = target.transition.timing(property);
            if timing.is_none() {
                if let Some(animation) = running.take() {
                    self.events.push(animation.event(id, property, "transitioncancel", animation.active_elapsed(now)));
                }
            }
            if running.as_ref().is_some_and(|animation| &animation.to == value) {
                // Timing changes alone do not restart an existing transition.
            } else if previous != value {
                let current = running.as_ref().map_or_else(|| previous.clone(), |animation| animation.value(now));
                let next = timing.filter(|timing| timing.duration_ms + timing.delay_ms > 0.0)
                    .filter(|_| &current != value && current.interpolate(value, 0.5).is_some());
                if let Some(animation) = &running {
                    self.events.push(animation.event(id, property, "transitioncancel", animation.active_elapsed(now)));
                }
                running = next.map(|mut timing| {
                    let (factor, reverse_start) = match &running {
                        Some(old) if &old.reverse_start == value => {
                            ((old.progress(now) * old.factor + 1.0 - old.factor).abs().clamp(0.0, 1.0), old.to.clone())
                        },
                        _ => (1.0, current.clone()),
                    };
                    timing.duration_ms *= factor;
                    if timing.delay_ms < 0.0 { timing.delay_ms *= factor; }
                    let mut animation = Running { from: current, to: value.clone(), reverse_start, factor, start: now, timing, started: false };
                    self.events.push(animation.event(id, property, "transitionrun", animation.initial_elapsed()));
                    animation.advance(id, property, now, &mut self.events);
                    animation
                });
            }
            if let Some(animation) = running.filter(|animation| animation.end() > now) {
                output.push((property, animation.value(now)));
                let deadline = animation.deadline(now);
                self.deadline = Some(self.deadline.map_or(deadline, |old| old.min(deadline)));
                node.running.insert(property, animation);
            }
        }
        node.values = values;
        Presentation(output)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepPosition { Start, End, Both, None }

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Easing {
    Linear,
    Cubic([f64; 4]),
    Steps(u32, StepPosition),
}

impl Default for Easing { fn default() -> Self { Self::Cubic([0.25, 0.1, 0.25, 1.0]) } }

impl Easing {
    pub fn value(self, progress: f64) -> f64 {
        let progress = if progress.is_finite() { progress.clamp(0.0, 1.0) } else { 0.0 };
        match self {
            Self::Linear => progress,
            Self::Cubic([x1, y1, x2, y2]) => {
                if progress == 0.0 || progress == 1.0 { return progress; }
                let curve = |t: f64, a: f64, b: f64| 3.0 * (1.0 - t).powi(2) * t * a + 3.0 * (1.0 - t) * t * t * b + t * t * t;
                let (mut low, mut high) = (0.0, 1.0);
                for _ in 0..40 {
                    let t = (low + high) * 0.5;
                    if curve(t, x1, x2) < progress { low = t; } else { high = t; }
                }
                curve((low + high) * 0.5, y1, y2)
            }
            Self::Steps(count, position) => {
                let mut step = (progress * f64::from(count)).floor();
                if matches!(position, StepPosition::Start | StepPosition::Both) { step += 1.0; }
                let jumps = match position { StepPosition::None => count - 1, StepPosition::Both => count + 1, _ => count };
                (step / f64::from(jumps)).clamp(0.0, 1.0)
            }
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        let value = value.trim().to_ascii_lowercase();
        match value.as_str() {
            "linear" => return Some(Self::Linear),
            "ease" => return Some(Self::default()),
            "ease-in" => return Some(Self::Cubic([0.42, 0.0, 1.0, 1.0])),
            "ease-out" => return Some(Self::Cubic([0.0, 0.0, 0.58, 1.0])),
            "ease-in-out" => return Some(Self::Cubic([0.42, 0.0, 0.58, 1.0])),
            "step-start" => return Some(Self::Steps(1, StepPosition::Start)),
            "step-end" => return Some(Self::Steps(1, StepPosition::End)),
            _ => {}
        }
        if let Some(args) = value.strip_prefix("cubic-bezier(").and_then(|s| s.strip_suffix(')')) {
            let values = args.split(',').map(|s| s.trim().parse::<f64>().ok().filter(|v| v.is_finite())).collect::<Option<Vec<_>>>()?;
            let values: [f64; 4] = values.try_into().ok()?;
            return ((0.0..=1.0).contains(&values[0]) && (0.0..=1.0).contains(&values[2])).then_some(Self::Cubic(values));
        }
        let args = value.strip_prefix("steps(")?.strip_suffix(')')?.split(',').map(str::trim).collect::<Vec<_>>();
        if args.is_empty() || args.len() > 2 { return None; }
        let count = args[0].parse::<u32>().ok().filter(|n| (1..=1_000_000).contains(n))?;
        let position = match args.get(1).copied().unwrap_or("end") {
            "start" | "jump-start" => StepPosition::Start, "end" | "jump-end" => StepPosition::End,
            "jump-both" => StepPosition::Both, "jump-none" if count > 1 => StepPosition::None, _ => return None,
        };
        Some(Self::Steps(count, position))
    }
}

/// Lists are repeated to animation-property length at use, not at parse time.
#[derive(Clone, Debug, PartialEq)]
pub struct Animation {
    pub names: Vec<String>,
    pub durations_ms: Vec<f64>,
    pub delays_ms: Vec<f64>,
    pub easings: Vec<Easing>,
    pub iterations: Vec<f64>,
    pub directions: Vec<Direction>,
    pub fill_modes: Vec<FillMode>,
    pub play_states: Vec<PlayState>,
    inherit: [bool; 8],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction { Normal, Reverse, Alternate, AlternateReverse }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillMode { None, Forwards, Backwards, Both }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayState { Running, Paused }

const MAX_ITERATIONS: f64 = 1_000_000.0;

/// Compiled `@keyframes` definitions for one resolve pass. Later definitions
/// replace earlier ones (CSS same-name semantics); stops sort stably by progress.
#[derive(Default, Clone)]
pub struct KeyframeSet {
    defs: std::collections::BTreeMap<String, std::sync::Arc<CompiledKeyframes>>,
}

#[derive(Default)]
pub struct CompiledKeyframes {
    /// Sorted by progress (basis points); each entry lists the properties that
    /// stop declares with their parsed values (shorthands expanded).
    stops: Vec<(u32, Vec<(Property, Value)>)>,
    easings: BTreeMap<u32, Easing>,
    unresolved: Option<std::sync::Arc<Vec<(u32, Vec<(String, String)>)>>>,
}

impl CompiledKeyframes {
    fn compile(stops: &[(u32, Vec<(String, String)>)], vars: &std::collections::HashMap<String, String>,
        viewport: Option<super::cssrules::Viewport>) -> Self {
        let mut compiled = Self::default();
        for (progress, decls) in stops.iter().take(1024).filter(|(progress, _)| *progress <= 10000) {
            let mut style = Style::default();
            let mut properties = Vec::new();
            for (key, value) in decls.iter().take(256) {
                let Some(value) = super::cssrules::resolve_value_vp(vars, value, viewport, None) else { continue; };
                if key == "animation-timing-function" {
                    if let Some(easing) = Easing::parse(&value) { compiled.easings.insert(*progress, easing); }
                } else if style.apply(key, &value) {
                    for property in KeyframeSet::properties_for_decl(key) {
                        if !properties.contains(&property) { properties.push(property); }
                    }
                }
            }
            let entries = properties.into_iter().map(|property| (property, property.value(&style))).collect();
            compiled.stops.push((*progress, entries));
        }
        compiled.stops.sort_by_key(|(progress, _)| *progress);
        compiled
    }
}

impl KeyframeSet {
    /// Declared name → animated properties (engine shorthand expansions included).
    /// Unknown names contribute nothing; `opacity: 1` still counts as declared.
    fn properties_for_decl(name: &str) -> Vec<Property> {
        match name {
            "opacity" => vec![Property::Opacity],
            "color" => vec![Property::Color],
            "background" | "background-color" => vec![Property::BackgroundColor],
            "border-color" => Property::ALL.iter().filter(|p| matches!(p, Property::BorderColor(_))).copied().collect(),
            "border-top-color" => vec![Property::BorderColor(0)], "border-right-color" => vec![Property::BorderColor(1)],
            "border-bottom-color" => vec![Property::BorderColor(2)], "border-left-color" => vec![Property::BorderColor(3)],
            "outline-color" => vec![Property::OutlineColor],
            "font-size" => vec![Property::FontSize],
            "line-height" => vec![Property::LineHeight],
            "letter-spacing" => vec![Property::LetterSpacing],
            "width" => vec![Property::Width], "height" => vec![Property::Height],
            "min-width" => vec![Property::MinWidth], "min-height" => vec![Property::MinHeight],
            "max-width" => vec![Property::MaxWidth], "max-height" => vec![Property::MaxHeight],
            "flex-basis" => vec![Property::FlexBasis], "flex-grow" => vec![Property::FlexGrow],
            "flex-shrink" => vec![Property::FlexShrink],
            "margin" => Property::ALL.iter().filter(|p| matches!(p, Property::Margin(_))).copied().collect(),
            "padding" => Property::ALL.iter().filter(|p| matches!(p, Property::Padding(_))).copied().collect(),
            "gap" => vec![Property::Gap(0), Property::Gap(1)],
            "row-gap" => vec![Property::Gap(0)], "column-gap" => vec![Property::Gap(1)],
            "inset" => Property::ALL.iter().filter(|p| matches!(p, Property::Inset(_))).copied().collect(),
            "top" => vec![Property::Inset(0)], "right" => vec![Property::Inset(1)],
            "bottom" => vec![Property::Inset(2)], "left" => vec![Property::Inset(3)],
            "border-width" | "border" => Property::ALL.iter().filter(|p| matches!(p, Property::BorderWidth(_))).copied().collect(),
            "border-top-width" | "border-top" => vec![Property::BorderWidth(0)],
            "border-right-width" | "border-right" => vec![Property::BorderWidth(1)],
            "border-bottom-width" | "border-bottom" => vec![Property::BorderWidth(2)],
            "border-left-width" | "border-left" => vec![Property::BorderWidth(3)],
            "border-radius" => Property::ALL.iter().filter(|property| matches!(property, Property::BorderRadius(_))).copied().collect(),
            "border-top-left-radius" => vec![Property::BorderRadius(0)], "border-top-right-radius" => vec![Property::BorderRadius(1)],
            "border-bottom-right-radius" => vec![Property::BorderRadius(2)], "border-bottom-left-radius" => vec![Property::BorderRadius(3)],
            "outline" | "outline-width" => vec![Property::OutlineWidth],
            "outline-offset" => vec![Property::OutlineOffset],
            "box-shadow" => vec![Property::BoxShadow],
            "transform" => vec![Property::Transform],
            "transform-origin" => vec![Property::TransformOrigin],
            _ => Vec::new(),
        }
    }

    pub fn insert(&mut self, name: &str, stops: &[(u32, Vec<(String, String)>)]) {
        let mut compiled = CompiledKeyframes::compile(stops, &Default::default(), None);
        let contextual = stops.iter().any(|(_, decls)| decls.iter().any(|(_, value)|
            value.contains("var(") || value.contains("vw") || value.contains("vh")));
        if contextual { compiled.unresolved = Some(std::sync::Arc::new(stops.to_vec())); }
        if compiled.unresolved.is_none() && compiled.stops.iter().all(|(_, entries)| entries.is_empty()) {
            self.defs.remove(name);
            return;
        }
        self.defs.insert(name.to_string(), std::sync::Arc::new(compiled));
    }

    pub(crate) fn for_environment(&self, names: &[String], vars: &std::collections::HashMap<String, String>,
        viewport: super::cssrules::Viewport) -> Option<Self> {
        let active = || names.iter().take(MAX_ITEMS).filter_map(|name| self.defs.get_key_value(name));
        if !active().any(|(_, compiled)| compiled.unresolved.is_some()) { return None; }
        Some(Self { defs: active().map(|(name, compiled)| {
            let compiled = match &compiled.unresolved {
                Some(stops) => std::sync::Arc::new(CompiledKeyframes::compile(stops, vars, Some(viewport))),
                None => compiled.clone(),
            };
            (name.clone(), compiled)
        }).collect() })
    }

    pub fn get(&self, name: &str) -> Option<&CompiledKeyframes> { self.defs.get(name).map(|v| &**v) }
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct AnimationEvent {
    pub id: u32,
    #[serde(rename = "type")]
    pub kind: &'static str,
    #[serde(rename = "animationName")]
    pub animation_name: String,
    #[serde(rename = "elapsedTime")]
    pub elapsed_time: f64,
}

impl AnimationEvent {
    pub fn id(&self) -> u32 { self.id }
}

#[derive(Clone)]
struct RunningAnimation {
    name: String,
    start: Instant,
    duration_ms: f64,
    delay_ms: f64,
    iterations: f64,
    direction: Direction,
    fill: FillMode,
    easing: Easing,
    started: bool,
    ended: bool,
    iterations_fired: u32,
    frozen: Option<Instant>,
}

impl RunningAnimation {
    fn elapsed_ms(&self, now: Instant) -> f64 {
        (self.frozen.unwrap_or(now)).saturating_duration_since(self.start).as_secs_f64() * 1000.0
    }
    fn active_ms(&self, now: Instant) -> f64 { self.elapsed_ms(now) - self.delay_ms }
    fn total_ms(&self) -> f64 {
        if self.duration_ms <= 0.0 { 0.0 } else { self.duration_ms * self.iterations }
    }
    fn iteration_of(&self, active: f64) -> u32 { (active / self.duration_ms).floor().max(0.0) as u32 }
    fn fire(&self, id: u32, kind: &'static str, elapsed_ms: f64, events: &mut Vec<AnimationEvent>) {
        events.push(AnimationEvent { id, kind, animation_name: self.name.clone(), elapsed_time: elapsed_ms / 1000.0 });
    }
    fn deadline(&self, now: Instant, active: f64) -> Instant {
        let remaining = if active < 0.0 { -active } else { (self.total_ms() - active).min(FRAME_TIME.as_secs_f64() * 1000.0) };
        now + Duration::from_secs_f64(remaining.max(0.0) / 1000.0)
    }
    fn sample_progress(&self, iteration: u32, progress: f64) -> f64 {
        let parity = iteration % 2 == 0;
        match self.direction {
            Direction::Normal => progress,
            Direction::Reverse => 1.0 - progress,
            Direction::Alternate => if parity { progress } else { 1.0 - progress },
            Direction::AlternateReverse => if parity { 1.0 - progress } else { progress },
        }
    }
}

#[derive(Default)]
pub struct AnimationTimeline {
    nodes: BTreeMap<u32, Vec<RunningAnimation>>,
    seen: HashSet<u32>,
    deadline: Option<Instant>,
    events: Vec<AnimationEvent>,
    paused: Option<Instant>,
}

impl AnimationTimeline {
    pub(crate) fn motion_info(&self, id: u32, now: Instant) -> Vec<MotionInfo> {
        self.nodes.get(&id).into_iter().flatten().filter(|animation| !animation.ended).map(|animation| {
            let remaining = animation.total_ms() - animation.active_ms(now);
            MotionInfo { name: animation.name.clone(), remaining_ms: (self.paused.is_none()
                && animation.frozen.is_none() && remaining.is_finite()).then(|| remaining.max(0.0)) }
        }).collect()
    }
    pub fn take_events(&mut self) -> Vec<AnimationEvent> { std::mem::take(&mut self.events) }
    pub fn set_visible(&mut self, visible: bool, now: Instant) {
        if !visible {
            self.paused.get_or_insert(now);
            self.deadline = None;
        } else if let Some(paused) = self.paused.take() {
            let elapsed = now.saturating_duration_since(paused);
            for node in self.nodes.values_mut() {
                for animation in node.iter_mut() {
                    animation.start += elapsed;
                    if let Some(frozen) = animation.frozen.as_mut() { *frozen += elapsed; }
                }
            }
            self.deadline = self.nodes.values().any(|node| node.iter().any(|a| !a.ended)).then_some(now);
        }
    }
    pub fn deadline(&self) -> Option<Instant> { self.deadline }
    pub(crate) fn begin(&mut self, now: Instant) -> Instant {
        self.seen.clear(); self.deadline = None;
        self.paused.unwrap_or(now)
    }
    pub(crate) fn finish(&mut self, now: Instant) {
        let events = &mut self.events;
        self.nodes.retain(|id, node| {
            if self.seen.contains(id) { return true; }
            for animation in node.iter().filter(|a| !a.ended) {
                let active = animation.active_ms(now).clamp(0.0, animation.total_ms());
                animation.fire(*id, "animationcancel", active, events);
            }
            false
        });
        if self.paused.is_some() { self.deadline = None; }
    }
    pub(crate) fn present(&mut self, id: u32, target: &Style, keyframes: &KeyframeSet, now: Instant, rendered: bool) -> Presentation {
        if !rendered { return Presentation(Vec::new()); }
        self.seen.insert(id);
        let mut entries = self.nodes.remove(&id).unwrap_or_default();
        let mut running = Vec::new();
        // CSS matches names from the end, consuming the last matching old
        // animation; list order may change without changing playback identity.
        for ordinal in (0..target.animation.names.len().min(MAX_ITEMS)).rev() {
            let name = &target.animation.names[ordinal];
            if name == "none" || keyframes.get(name).is_none() { continue; }
            let Some(parameters) = RunningAnimation::seed(name, now, target, ordinal) else { continue; };
            let previous = entries.iter().rposition(|old| old.name == *name).map(|index| entries.remove(index));
            let mut animation = previous.unwrap_or_else(|| parameters.clone());
            animation.duration_ms = parameters.duration_ms;
            animation.delay_ms = parameters.delay_ms;
            animation.iterations = parameters.iterations;
            animation.direction = parameters.direction;
            animation.fill = parameters.fill;
            animation.easing = parameters.easing;
            let paused = cycle(&target.animation.play_states, ordinal).copied() == Some(PlayState::Paused);
            match (paused, animation.frozen) {
                (true, None) => animation.frozen = Some(now),
                (false, Some(frozen)) => { animation.start += now.saturating_duration_since(frozen); animation.frozen = None; }
                _ => {}
            }
            running.push(animation);
        }
        for old in entries.iter().filter(|old| !old.ended) {
            old.fire(id, "animationcancel", old.active_ms(now).clamp(0.0, old.total_ms()), &mut self.events);
        }
        running.reverse();
        let mut output = Vec::new();
        for animation in &mut running {
            let active = animation.active_ms(now);
            let total = animation.total_ms();
            let ended = active >= total;
            if active < 0.0 { animation.started = false; animation.iterations_fired = 0; }
            if !animation.started && active >= 0.0 {
                animation.fire(id, "animationstart", (-animation.delay_ms).clamp(0.0, total), &mut self.events);
                animation.started = true;
                animation.iterations_fired = animation.iteration_of((-animation.delay_ms).max(0.0));
            }
            if animation.started && animation.duration_ms > 0.0 && active >= 0.0 {
                let last = animation.iteration_of(active).min(if animation.iterations.is_finite() {
                    (animation.iterations.ceil() as u32).saturating_sub(1)
                } else { u32::MAX });
                // A delayed frame skips presentation frames, not iteration
                // identities. Catch-up events are capped and explicitly coalesced.
                let first = animation.iterations_fired.saturating_add(1);
                let count = last.saturating_sub(animation.iterations_fired).min(256);
                for offset in 0..count {
                    let iteration = if offset + 1 == count { last } else { first + offset };
                    animation.fire(id, "animationiteration", f64::from(iteration) * animation.duration_ms, &mut self.events);
                }
                animation.iterations_fired = last;
            }
            if ended && !animation.ended {
                animation.fire(id, "animationend", total, &mut self.events);
            }
            animation.ended = ended;
            if !ended && animation.frozen.is_none() {
                let deadline = animation.deadline(now, active);
                self.deadline = Some(self.deadline.map_or(deadline, |old| old.min(deadline)));
            }
            let progress = if active < 0.0 {
                animation.fill_backwards().then(|| animation.sample_progress(0, 0.0))
            } else if ended {
                matches!(animation.fill, FillMode::Forwards | FillMode::Both).then(|| {
                    let fraction = animation.iterations.fract();
                    let last = if animation.iterations.is_finite() && animation.iterations > 0.0 {
                        (animation.iterations.ceil() as u32).saturating_sub(1)
                    } else { 0 };
                    animation.sample_progress(last, if fraction > 0.0 { fraction } else { 1.0 })
                })
            } else {
                let iteration = animation.iteration_of(active);
                let local = (active / animation.duration_ms).rem_euclid(1.0);
                Some(animation.sample_progress(iteration, local))
            };
            if let Some(progress) = progress {
                sample_keyframes(keyframes.get(&animation.name).expect("checked definition"), target,
                    progress, animation, &mut output);
            }
        }
        self.nodes.insert(id, running);
        Presentation(output)
    }
}

fn cycle<T>(values: &[T], ordinal: usize) -> Option<&T> {
    (!values.is_empty()).then(|| &values[ordinal % values.len()])
}

impl RunningAnimation {
    fn fill_backwards(&self) -> bool { matches!(self.fill, FillMode::Backwards | FillMode::Both) }
    fn seed(name: &str, now: Instant, target: &Style, ordinal: usize) -> Option<Self> {
        let parameter = |values: &[f64]| cycle(values, ordinal).copied();
        let duration_ms = parameter(&target.animation.durations_ms)?;
        let delay_ms = parameter(&target.animation.delays_ms)?;
        let iterations = parameter(&target.animation.iterations)?;
        if !duration_ms.is_finite() || !(0.0..=MAX_TIME_MS).contains(&duration_ms)
            || !delay_ms.is_finite() || delay_ms.abs() > MAX_TIME_MS
            || !(iterations == f64::INFINITY || iterations.is_finite() && (0.0..=MAX_ITERATIONS).contains(&iterations)) { return None; }
        Some(RunningAnimation { name: name.to_string(), start: now, duration_ms, delay_ms, iterations,
            direction: cycle(&target.animation.directions, ordinal).copied()?,
            fill: cycle(&target.animation.fill_modes, ordinal).copied()?,
            easing: cycle(&target.animation.easings, ordinal).copied()?,
            started: false, ended: false, iterations_fired: 0, frozen: None })
    }
}

fn sample_keyframes(compiled: &CompiledKeyframes, target: &Style, progress: f64,
    animation: &RunningAnimation, output: &mut Vec<(Property, Value)>) {
    let want = ((progress.clamp(0.0, 1.0)) * 10000.0).round() as u32;
    for property in Property::ALL {
        let mut points: Vec<(u32, Value)> = Vec::new();
        for (progress, entries) in &compiled.stops {
            for (declared, value) in entries {
                if *declared != property { continue; }
                match points.iter_mut().find(|(p, _)| p == progress) {
                    Some(slot) => slot.1 = value.clone(),
                    None => points.push((*progress, value.clone())),
                }
            }
        }
        if points.is_empty() { continue; }
        points.sort_by_key(|(progress, _)| *progress);
        if points.first().is_some_and(|(progress, _)| *progress > 0) {
            points.insert(0, (0, property.value(target)));
        }
        if points.last().is_some_and(|(progress, _)| *progress < 10000) {
            points.push((10000, property.value(target)));
        }
        let index = points.partition_point(|(progress, _)| *progress < want).max(1);
        let (a, b) = if points[index - 1].0 == want || points[index].0 == want {
            let exact = if points[index - 1].0 == want { &points[index - 1] } else { &points[index] };
            output.push((property, exact.1.clone()));
            continue;
        } else {
            (&points[index - 1], &points[index.min(points.len() - 1)])
        };
        let span = (b.0 - a.0).max(1) as f64;
        let local = ((want - a.0) as f64 / span).clamp(0.0, 1.0);
        let eased = compiled.easings.get(&a.0).copied().unwrap_or(animation.easing).value(local);
        let value = a.1.interpolate(&b.1, eased).unwrap_or(if eased < 0.5 { a.1.clone() } else { b.1.clone() });
        if let Some(slot) = output.iter_mut().find(|(p, _)| p == &property) { slot.1 = value; }
        else { output.push((property, value)); }
    }
}

impl Default for Animation {
    fn default() -> Self {
        Self { names: vec!["none".into()], durations_ms: vec![0.0], delays_ms: vec![0.0],
            easings: vec![Easing::default()], iterations: vec![1.0], directions: vec![Direction::Normal],
            fill_modes: vec![FillMode::None], play_states: vec![PlayState::Running], inherit: [false; 8] }
    }
}

impl Animation {
    fn part(key: &str) -> Option<usize> {
        match key {
            "animation" => None,
            "animation-name" => Some(0), "animation-duration" => Some(1), "animation-delay" => Some(2),
            "animation-timing-function" => Some(3), "animation-iteration-count" => Some(4),
            "animation-direction" => Some(5), "animation-fill-mode" => Some(6), "animation-play-state" => Some(7),
            _ => None,
        }
    }

    pub fn apply(&mut self, key: &str, value: &str) -> bool {
        if key != "animation" && Self::part(key).is_none() { return false; }
        let value = value.trim();
        if Self::part(key).is_none() {
            let keyword = value.to_ascii_lowercase();
            if matches!(keyword.as_str(), "initial" | "unset") {
                *self = Self::default();
                return true;
            }
            if keyword == "inherit" {
                self.inherit = [true; 8];
                return true;
            }
            return self.apply_shorthand(value);
        }
        let part = Self::part(key).unwrap();
        let original = value;
        let value = value.to_ascii_lowercase();
        if matches!(value.as_str(), "initial" | "unset" | "inherit") {
            let mut reset = Self::default();
            reset.inherit = [value == "inherit"; 8];
            if part == 0 { self.names = reset.names; } else if part == 1 { self.durations_ms = reset.durations_ms; }
            else if part == 2 { self.delays_ms = reset.delays_ms; } else if part == 3 { self.easings = reset.easings; }
            else if part == 4 { self.iterations = reset.iterations; } else if part == 5 { self.directions = reset.directions; }
            else if part == 6 { self.fill_modes = reset.fill_modes; } else { self.play_states = reset.play_states; }
            self.inherit[part] = reset.inherit[part];
            return true;
        }
        let Some(items) = split(if part == 0 { original } else { &value }, false) else { return false };
        let mut next = self.clone();
        let ok = match part {
            0 => {
                if !items.iter().all(|s| s.eq_ignore_ascii_case("none") || identifier(s)) { return false; }
                next.names = items.iter().map(|s| if s.eq_ignore_ascii_case("none") { "none".into() } else { (*s).to_string() }).collect();
                true
            }
            1 | 2 => {
                let Some(times) = items.iter().map(|s| time_ms(s, part == 2)).collect::<Option<Vec<_>>>() else { return false };
                if part == 1 { next.durations_ms = times; } else { next.delays_ms = times; }
                true
            }
            3 => {
                let Some(easings) = items.iter().map(|s| Easing::parse(s)).collect::<Option<Vec<_>>>() else { return false };
                next.easings = easings;
                true
            }
            4 => {
                let Some(counts) = items.iter().map(|s| if *s == "infinite" { Some(f64::INFINITY) }
                    else { s.parse::<f64>().ok().filter(|n| n.is_finite() && (0.0..=MAX_ITERATIONS).contains(n)) }
                ).collect::<Option<Vec<_>>>() else { return false };
                next.iterations = counts;
                true
            }
            5 => {
                let Some(directions) = items.iter().map(|s| match *s {
                    "normal" => Some(Direction::Normal), "reverse" => Some(Direction::Reverse),
                    "alternate" => Some(Direction::Alternate), "alternate-reverse" => Some(Direction::AlternateReverse), _ => None,
                }).collect::<Option<Vec<_>>>() else { return false };
                next.directions = directions;
                true
            }
            6 => {
                let Some(fills) = items.iter().map(|s| match *s {
                    "none" => Some(FillMode::None), "forwards" => Some(FillMode::Forwards),
                    "backwards" => Some(FillMode::Backwards), "both" => Some(FillMode::Both), _ => None,
                }).collect::<Option<Vec<_>>>() else { return false };
                next.fill_modes = fills;
                true
            }
            _ => {
                let Some(states) = items.iter().map(|s| match *s {
                    "running" => Some(PlayState::Running), "paused" => Some(PlayState::Paused), _ => None,
                }).collect::<Option<Vec<_>>>() else { return false };
                next.play_states = states;
                true
            }
        };
        if !ok { return false; }
        next.inherit[part] = false;
        *self = next;
        true
    }

    /// Times require s/ms units; unitless zero belongs to iteration-count.
    fn apply_shorthand(&mut self, value: &str) -> bool {
        let Some(items) = split(value, false) else { return false };
        let mut next = Self::default();
        next.names.clear(); next.durations_ms.clear(); next.delays_ms.clear(); next.easings.clear();
        next.iterations.clear(); next.directions.clear(); next.fill_modes.clear(); next.play_states.clear();
        for item in items {
            let Some(tokens) = split(item, true) else { return false };
            let (mut name, mut duration, mut delay, mut easing, mut iteration, mut direction, mut fill, mut state)
                = (None, None, None, None, None, None, None, None);
            let mut name_count = 0usize;
            for original in tokens {
                let token = original.to_ascii_lowercase();
                let token = token.as_str();
                if let Some(time) = time_ms(token, true) {
                    if time < 0.0 && duration.is_some() && delay.is_none() { delay = Some(time); }
                    else if time < 0.0 { return false; }
                    else if duration.is_none() { duration = Some(time); }
                    else if delay.is_none() { delay = Some(time); }
                    else { return false; }
                } else if token == "infinite" {
                    if iteration.replace(f64::INFINITY).is_some() { return false; }
                } else if let Some(count) = token.parse::<f64>().ok().filter(|n| n.is_finite() && (0.0..=MAX_ITERATIONS).contains(n)) {
                    if iteration.replace(count).is_some() { return false; }
                } else if let Some(curve) = Easing::parse(token) {
                    if easing.replace(curve).is_some() { return false; }
                } else if let Some(d) = match token {
                    "normal" => Some(Direction::Normal), "reverse" => Some(Direction::Reverse),
                    "alternate" => Some(Direction::Alternate), "alternate-reverse" => Some(Direction::AlternateReverse), _ => None,
                } {
                    if direction.replace(d).is_some() { return false; }
                } else if let Some(f) = match token {
                    "forwards" => Some(FillMode::Forwards), "backwards" => Some(FillMode::Backwards),
                    "both" => Some(FillMode::Both), _ => None,
                } {
                    if fill.replace(f).is_some() { return false; }
                } else if let Some(s) = match token {
                    "running" => Some(PlayState::Running), "paused" => Some(PlayState::Paused), _ => None,
                } {
                    if state.replace(s).is_some() { return false; }
                } else if (identifier(token) || token == "none") && name.is_none() {
                    name = Some(if token == "none" { token.to_string() } else { original.to_string() });
                    name_count += 1;
                } else {
                    return false;
                }
            }
            if name_count != usize::from(name.is_some()) { return false; }
            next.names.push(name.unwrap_or_else(|| "none".into()));
            next.durations_ms.push(duration.unwrap_or(0.0));
            next.delays_ms.push(delay.unwrap_or(0.0));
            next.easings.push(easing.unwrap_or_default());
            next.iterations.push(iteration.unwrap_or(1.0));
            next.directions.push(direction.unwrap_or(Direction::Normal));
            next.fill_modes.push(fill.unwrap_or(FillMode::None));
            next.play_states.push(state.unwrap_or(PlayState::Running));
        }
        *self = next;
        true
    }

    pub(crate) fn resolve_inheritance(&mut self, parent: Option<&Self>) {
        let Some(parent) = parent else { self.inherit = [false; 8]; return; };
        if self.inherit[0] { self.names = parent.names.clone(); }
        if self.inherit[1] { self.durations_ms = parent.durations_ms.clone(); }
        if self.inherit[2] { self.delays_ms = parent.delays_ms.clone(); }
        if self.inherit[3] { self.easings = parent.easings.clone(); }
        if self.inherit[4] { self.iterations = parent.iterations.clone(); }
        if self.inherit[5] { self.directions = parent.directions.clone(); }
        if self.inherit[6] { self.fill_modes = parent.fill_modes.clone(); }
        if self.inherit[7] { self.play_states = parent.play_states.clone(); }
        self.inherit = [false; 8];
    }
}

/// Lists are repeated to transition-property length at use, not at parse time.
#[derive(Clone, Debug, PartialEq)]
pub struct Transition {
    pub properties: Vec<String>,
    pub durations_ms: Vec<f64>,
    pub delays_ms: Vec<f64>,
    pub easings: Vec<Easing>,
    inherit: [bool; 4],
}

impl Default for Transition {
    fn default() -> Self {
        Self { properties: vec!["all".into()], durations_ms: vec![0.0], delays_ms: vec![0.0], easings: vec![Easing::default()], inherit: [false; 4] }
    }
}

impl Transition {
    fn timing(&self, property: Property) -> Option<Timing> {
        let index = self.properties.iter().rposition(|name| property.matches(name))?;
        if self.durations_ms.is_empty() || self.delays_ms.is_empty() || self.easings.is_empty() { return None; }
        let duration_ms = self.durations_ms[index % self.durations_ms.len()];
        let delay_ms = self.delays_ms[index % self.delays_ms.len()];
        if !duration_ms.is_finite() || !delay_ms.is_finite() || !(0.0..=MAX_TIME_MS).contains(&duration_ms) || delay_ms.abs() > MAX_TIME_MS { return None; }
        Some(Timing { duration_ms, delay_ms, easing: self.easings[index % self.easings.len()] })
    }

    pub fn apply(&mut self, key: &str, value: &str) -> bool {
        let part = match key {
            "transition" => None, "transition-property" => Some(0), "transition-duration" => Some(1),
            "transition-delay" => Some(2), "transition-timing-function" => Some(3), _ => return false,
        };
        let value = value.trim().to_ascii_lowercase();
        if matches!(value.as_str(), "initial" | "unset" | "inherit") {
            let mut reset = Self::default();
            reset.inherit = [value == "inherit"; 4];
            self.copy_part(&reset, part);
            return true;
        }
        let Some(items) = split(&value, false) else { return false };
        let mut next = self.clone();
        if let Some(part) = part {
            match part {
                0 => {
                    if !items.iter().all(|s| identifier(s) || *s == "none") || items.len() > 1 && items.contains(&"none") { return false; }
                    next.properties = items.iter().map(|s| (*s).to_string()).collect();
                }
                1 | 2 => {
                    let Some(times) = items.iter().map(|s| time_ms(s, part == 2)).collect::<Option<Vec<_>>>() else { return false };
                    if part == 1 { next.durations_ms = times; } else { next.delays_ms = times; }
                }
                3 => {
                    let Some(easings) = items.iter().map(|s| Easing::parse(s)).collect::<Option<Vec<_>>>() else { return false };
                    next.easings = easings;
                }
                _ => unreachable!(),
            }
            next.inherit[part] = false;
        } else {
            next = Self::default();
            next.properties.clear(); next.durations_ms.clear(); next.delays_ms.clear(); next.easings.clear();
            if value == "none" { next = Self::default(); next.properties = vec!["none".into()]; }
            else {
                for item in items {
                    let Some(tokens) = split(item, true) else { return false };
                    let (mut property, mut duration, mut delay, mut easing) = (None, None, None, None);
                    for token in tokens {
                        if let Some(time) = time_ms(token, true) {
                            if duration.is_none() { if time < 0.0 { return false; } duration = Some(time); }
                            else if delay.is_none() { delay = Some(time); }
                            else { return false; }
                        } else if let Some(curve) = Easing::parse(token) {
                            if easing.replace(curve).is_some() { return false; }
                        } else if (identifier(token) || token == "none") && property.is_none() { property = Some(token.to_string()); }
                        else { return false; }
                    }
                    next.properties.push(property.unwrap_or_else(|| "all".into()));
                    next.durations_ms.push(duration.unwrap_or(0.0));
                    next.delays_ms.push(delay.unwrap_or(0.0));
                    next.easings.push(easing.unwrap_or_default());
                }
                if next.properties.len() > 1 && next.properties.iter().any(|name| name == "none") { return false; }
            }
        }
        *self = next;
        true
    }

    fn copy_part(&mut self, other: &Self, part: Option<usize>) {
        match part {
            None => { *self = other.clone(); return; }
            Some(0) => self.properties = other.properties.clone(), Some(1) => self.durations_ms = other.durations_ms.clone(),
            Some(2) => self.delays_ms = other.delays_ms.clone(), Some(3) => self.easings = other.easings.clone(), _ => unreachable!(),
        }
        let part = part.unwrap();
        self.inherit[part] = other.inherit[part];
    }

    pub(crate) fn resolve_inheritance(&mut self, parent: Option<&Self>) {
        for part in 0..4 {
            if self.inherit[part] { self.copy_part(parent.unwrap_or(&Self::default()), Some(part)); }
        }
        self.inherit.fill(false);
    }
}

fn time_ms(value: &str, signed: bool) -> Option<f64> {
    let (number, scale) = if let Some(number) = value.strip_suffix("ms") { (number, 1.0) }
        else { (value.strip_suffix('s')?, 1000.0) };
    let result = number.parse::<f64>().ok()? * scale;
    (result.is_finite() && result.abs() <= MAX_TIME_MS && (signed || result >= 0.0)).then_some(result)
}

fn identifier(value: &str) -> bool {
    !matches!(value, "none" | "initial" | "unset" | "inherit" | "revert" | "revert-layer" | "default")
        && value.as_bytes().first().is_some_and(|b| b.is_ascii_alphabetic() || matches!(*b, b'_' | b'-'))
        && value.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn split(value: &str, whitespace: bool) -> Option<Vec<&str>> {
    if value.is_empty() || value.len() > 8192 { return None; }
    let (mut start, mut depth) = (0, 0u8);
    let mut result = Vec::new();
    for (index, byte) in value.bytes().enumerate() {
        match byte { b'(' => { depth = depth.checked_add(1)?; if depth > 1 { return None; } }, b')' => depth = depth.checked_sub(1)?, _ => {} }
        if depth == 0 && if whitespace { byte.is_ascii_whitespace() } else { byte == b',' } {
            let item = value[start..index].trim();
            if item.is_empty() && !whitespace { return None; }
            if !item.is_empty() { result.push(item); }
            if result.len() >= MAX_ITEMS { return None; }
            start = index + 1;
        }
    }
    if depth != 0 { return None; }
    let item = value[start..].trim();
    if item.is_empty() { return None; }
    result.push(item);
    Some(result)
}

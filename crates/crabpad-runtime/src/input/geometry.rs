use cosmic_text::{Affinity, Attrs, Buffer, Cursor, Family, FontSystem, Metrics, Shaping, Weight, Wrap};

#[derive(Clone, Debug)]
pub struct TextRow {
    pub text: String,
    pub origin: [f32; 2],
    pub shaped: crate::render::ShapedRun,
}

pub struct TextGeometry {
    buffer: Buffer,
    offsets: Vec<usize>,
    origin: [f32; 2],
    content: [f32; 4],
    scroll: [f32; 2],
    line_height: f32,
    multiline: bool,
    rows: Vec<TextRow>,
}

impl TextGeometry {
    pub fn new(font: &mut FontSystem, text: &str, content: [f32; 4], font_size: f32, line_height: f32,
        bold: bool, family: &[String], multiline: bool, caret: Option<usize>) -> Self {
        Self::with_affinity(font, text, content, font_size, line_height, bold, family, multiline, caret, Affinity::After)
    }

    pub fn with_affinity(font: &mut FontSystem, text: &str, content: [f32; 4], font_size: f32, line_height: f32,
        bold: bool, family: &[String], multiline: bool, caret: Option<usize>, affinity: Affinity) -> Self {
        Self::with_tracking(font, text, content, font_size, line_height, bold, family, multiline, caret, affinity, 0.0)
    }

    pub fn with_tracking(font: &mut FontSystem, text: &str, content: [f32; 4], font_size: f32, line_height: f32,
        bold: bool, family: &[String], multiline: bool, caret: Option<usize>, affinity: Affinity, letter_spacing: f32) -> Self {
        let font_size = font_size.max(1.0);
        let line_height = line_height.max(1.0);
        let mut buffer = Buffer::new(font, Metrics::new(font_size, line_height));
        let family = family.first().map(|name| match name.as_str() {
            "monospace" => Family::Monospace, "serif" => Family::Serif, "sans-serif" => Family::SansSerif,
            _ => Family::Name(name),
        }).unwrap_or(Family::SansSerif);
        let attrs = Attrs::new().family(family).weight(if bold { Weight::BOLD } else { Weight::NORMAL });
        let attrs = if letter_spacing.is_finite() && letter_spacing != 0.0 { attrs.letter_spacing(letter_spacing / font_size) } else { attrs };
        buffer.set_wrap(if multiline { Wrap::WordOrGlyph } else { Wrap::None });
        buffer.set_size(if multiline { Some(content[2].max(1.0)) } else { None }, None);
        buffer.set_text(text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(font, false);
        let mut total = 0;
        let offsets = buffer.lines.iter().map(|line| {
            let start = total;
            total += line.text().len() + line.ending().as_str().len();
            start
        }).collect();
        let mut result = Self { buffer, offsets, content, origin: [content[0], content[1] + if multiline { 0.0 } else { ((content[3] - line_height) / 2.0).max(0.0) }],
            scroll: [0.0; 2], line_height, multiline, rows: Vec::new() };
        if let Some(caret) = caret { result.reveal(caret, affinity, [0.0; 2]); }
        result.rows = result.buffer.layout_runs().map(|run| {
            let start = run.glyphs.iter().map(|glyph| glyph.start).min().unwrap_or(0);
            let end = run.glyphs.iter().map(|glyph| glyph.end).max().unwrap_or(start);
            TextRow { text: run.text[start..end].to_string(), origin: [result.origin[0], result.origin[1] + run.line_top],
                shaped: crate::render::ShapedRun { glyphs: run.glyphs.to_vec(), baseline: run.line_y - run.line_top } }
        }).collect();
        result
    }

    fn cursor(&self, byte: usize) -> Cursor {
        let index = self.offsets.partition_point(|start| *start <= byte).saturating_sub(1);
        let line = &self.buffer.lines[index];
        let mut byte = byte.saturating_sub(self.offsets[index]).min(line.text().len());
        while !line.text().is_char_boundary(byte) { byte -= 1; }
        Cursor::new(index, byte)
    }

    fn cursor_point(&self, cursor: Cursor) -> Option<(f32, f32)> {
        let mut matches = self.buffer.layout_runs().filter(|run| {
            if run.line_i != cursor.line { return false; }
            let start = run.glyphs.iter().map(|glyph| glyph.start).min().unwrap_or(0);
            let end = run.glyphs.iter().map(|glyph| glyph.end).max().unwrap_or(0);
            start <= cursor.index && cursor.index <= end
        }).filter_map(|run| run.cursor_position(&cursor).map(|x| (x, run.line_top)));
        if cursor.affinity == Affinity::Before { matches.next() } else { matches.last() }
    }

    pub fn reveal(&mut self, byte: usize, affinity: Affinity, previous: [f32; 2]) {
        let mut cursor = self.cursor(byte);
        cursor.affinity = affinity;
        let (x, y) = self.cursor_point(cursor).unwrap_or((0.0, 0.0));
        let width = (self.content[2] - 2.0).max(0.0);
        let height = (self.content[3] - self.line_height).max(0.0);
        let max_x = self.buffer.layout_runs().map(|run| run.line_w).fold(0.0, f32::max);
        let max_y = self.buffer.layout_runs().map(|run| run.line_top).fold(0.0, f32::max);
        let limits = [(max_x - width).max(0.0), if self.multiline { (max_y - height).max(0.0) } else { 0.0 }];
        let mut next = previous.map(|value| if value.is_finite() { value.max(0.0) } else { 0.0 });
        for (axis, position, available) in [(0, x, width), (1, y, height)] {
            next[axis] = next[axis].min(limits[axis]);
            if position < next[axis] { next[axis] = position.max(0.0); }
            else if position > next[axis] + available { next[axis] = (position - available).min(limits[axis]); }
        }
        let delta = [self.scroll[0] - next[0], self.scroll[1] - next[1]];
        self.origin[0] += delta[0]; self.origin[1] += delta[1];
        for row in &mut self.rows { row.origin[0] += delta[0]; row.origin[1] += delta[1]; }
        self.scroll = next;
    }

    pub fn caret(&self, byte: usize) -> [f32; 2] { self.caret_with_affinity(byte, Affinity::After) }

    pub fn caret_with_affinity(&self, byte: usize, affinity: Affinity) -> [f32; 2] {
        let mut cursor = self.cursor(byte);
        cursor.affinity = affinity;
        let (x, y) = self.cursor_point(cursor).unwrap_or((0.0, 0.0));
        [self.origin[0] + x, self.origin[1] + y]
    }

    pub fn hit(&self, x: f32, y: f32) -> usize { self.hit_position(x, y).0 }

    pub fn hit_position(&self, x: f32, y: f32) -> (usize, Affinity) {
        let cursor = self.buffer.hit(x - self.origin[0], y - self.origin[1]).unwrap_or_default();
        (self.offsets[cursor.line] + cursor.index, cursor.affinity)
    }

    pub fn vertical(&self, byte: usize, direction: i32, preferred_x: f32) -> usize {
        self.vertical_position(byte, Affinity::After, direction, preferred_x).0
    }

    pub fn vertical_position(&self, byte: usize, affinity: Affinity, direction: i32, preferred_x: f32) -> (usize, Affinity) {
        let caret = self.caret_with_affinity(byte, affinity);
        self.hit_position(preferred_x, caret[1] + (direction as f32 + 0.5) * self.line_height)
    }

    pub fn selection(&self, start: usize, end: usize) -> Vec<[f32; 4]> {
        if start == end { return Vec::new(); }
        let first = self.cursor(start.min(end));
        let last = self.cursor(start.max(end));
        let mut result = Vec::new();
        for run in self.buffer.layout_runs() {
            if run.line_i < first.line || run.line_i > last.line { continue; }
            for (x, width) in run.highlight(first, last) {
                if let Some(rect) = self.clip([self.origin[0] + x, self.origin[1] + run.line_top, width, run.line_height]) { result.push(rect); }
            }
            let end_of_line = run.glyphs.iter().map(|glyph| glyph.end).max().unwrap_or(0);
            if run.line_i < last.line && end_of_line == run.text.len() {
                let x = self.origin[0] + run.cursor_position(&Cursor::new(run.line_i, run.text.len())).unwrap_or(0.0);
                if let Some(rect) = self.clip([x, self.origin[1] + run.line_top, 2.0, run.line_height]) {
                    if let Some(previous) = result.last_mut().filter(|previous| (previous[1] - rect[1]).abs() < 0.01 && (previous[0] + previous[2] - rect[0]).abs() < 0.01) {
                        previous[2] += rect[2];
                    } else { result.push(rect); }
                }
            }
        }
        result
    }

    fn clip(&self, rect: [f32; 4]) -> Option<[f32; 4]> {
        let [x, y, w, h] = self.content;
        let left = x.max(rect[0]); let top = y.max(rect[1]);
        let right = (x + w).min(rect[0] + rect[2]); let bottom = (y + h).min(rect[1] + rect[3]);
        (right > left && bottom > top).then_some([left, top, right - left, bottom - top])
    }

    pub fn lines(&self) -> &[TextRow] { &self.rows }
    pub fn scroll(&self) -> [f32; 2] { self.scroll }
}

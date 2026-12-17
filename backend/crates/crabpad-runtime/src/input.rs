mod geometry;
mod keyboard;
mod focus;
mod pointer;
pub mod file_drop;
pub mod file_picker;
pub use geometry::{TextGeometry, TextRow};
pub use keyboard::{KeyboardInput, key_name, key_code, key_location};
pub use focus::{focusable, tab_order, tab_index, text_control, checkable, radio_group};
pub use pointer::{PointerTracker, PointerKind, PointerEvent};

/// 双宿主（`crabpad-host` 与 `crabpad-native`）共享的输入与焦点会话状态机。
/// 统一托管表单焦点、IME 组合态、`:active` 按下目标与节点卸载/不可见时的清理，
/// 消除双宿主各写一份校验与状态同步逻辑的漂移。
#[derive(Clone, Debug, Default)]
pub struct InputSession {
    pub focus: Option<u32>,
    pub active: Option<u32>,
    pub form: Option<FocusedInput>,
}

impl InputSession {
    pub fn pointer_state(&self, hover: Option<u32>) -> crate::vline::tree::PointerState {
        crate::vline::tree::PointerState {
            hover,
            focus: self.focus,
            active: self.active,
        }
    }

    pub fn set_active(&mut self, target: Option<u32>) -> bool {
        if self.active == target { return false; }
        self.active = target;
        true
    }

    pub fn clear_active(&mut self) -> bool {
        self.set_active(None)
    }

    /// 帧前同步：若当前表单节点已从树上卸载则清空焦点；若受控 `__inputValue` 变化则同步文本。
    pub fn sync_form_with_tree(&mut self, tree: &crate::vline::Tree) {
        let Some(id) = self.form.as_ref().map(|f| f.id) else { return };
        match tree.get(id).map(|n| n.prop("__inputValue").unwrap_or("").to_string()) {
            None => {
                self.form = None;
                self.focus = None;
            }
            Some(v) => {
                if let Some(f) = self.form.as_mut() {
                    if f.input.text() != v {
                        f.input = TextInput::new(v);
                    }
                }
            }
        }
    }

    /// 布局后校验：若表单节点不再连通或已不可见（无 layout rect），立即清理焦点与表单态。
    pub fn validate_layout(&mut self, tree: &crate::vline::Tree, layout: &crate::vline::VLayout) -> bool {
        let valid = self.form.as_ref().is_some_and(|form| {
            PointerTracker::connected(tree, form.id) && layout.rects.contains_key(&form.id)
        });
        if self.form.is_some() && !valid {
            self.form = None;
            self.focus = None;
        }
        valid
    }
}

#[derive(Clone, Debug)]
pub struct FocusedInput { pub id: u32, pub input: TextInput }

pub struct TextPresentation {
    pub text: String,
    pub caret: usize,
    pub selection: (usize, usize),
    pub composition: Option<(usize, usize)>,
    pub affinity: cosmic_text::Affinity,
}

impl TextPresentation {
    pub fn new(text: &str, selection: (usize, usize), preedit: &str, preedit_caret: Option<usize>) -> Self {
        let anchor = grapheme_offset(text, selection.0, None);
        let caret = grapheme_offset(text, selection.1, None);
        if preedit.is_empty() {
            return Self { text: text.into(), caret, selection: (anchor, caret), composition: None, affinity: cosmic_text::Affinity::After };
        }
        let (start, end) = (anchor.min(caret), anchor.max(caret));
        let mut display = text.to_string();
        display.replace_range(start..end, preedit);
        let caret = start + boundary(preedit, preedit_caret.unwrap_or(preedit.len()));
        Self { text: display, caret, selection: (caret, caret), composition: Some((start, start + preedit.len())), affinity: cosmic_text::Affinity::After }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Snapshot { text: String, anchor: usize, caret: usize, affinity: cosmic_text::Affinity }

#[derive(Clone, Copy, Debug)]
pub enum Movement { Left, Right, Home, End, DocumentHome, DocumentEnd }

pub enum InputAction<'a> {
    Insert(&'a str), DeleteBackward, DeleteForward, Undo, Redo,
}

#[derive(Clone, Debug)]
pub struct TextInput {
    state: Snapshot,
    preedit: String,
    preedit_cursor: Option<(usize, usize)>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    preferred_x: Option<f32>,
    viewport_scroll: [f32; 2],
    composing: bool,
    composition_cleared: bool,
}

fn boundary(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) { at -= 1; }
    at
}

pub fn prev_char_boundary(text: &str, at: usize) -> usize {
    boundary(text, at.min(text.len()).saturating_sub(1))
}

pub fn next_char_boundary(text: &str, at: usize) -> usize {
    let mut next = at.min(text.len());
    if next < text.len() { next += 1; }
    while next < text.len() && !text.is_char_boundary(next) { next += 1; }
    next
}

thread_local! {
    // Previous/Next only segment text; an empty font database avoids system-font IO here.
    static SEGMENT_FONT: std::cell::RefCell<cosmic_text::FontSystem> = std::cell::RefCell::new(
        cosmic_text::FontSystem::new_with_locale_and_db("en-US".into(), Default::default())
    );
}

fn grapheme_offset(text: &str, at: usize, motion: Option<cosmic_text::Motion>) -> usize {
    use cosmic_text::{Attrs, Buffer, Cursor, Metrics, Motion, Shaping};
    let mut buffer = Buffer::new_empty(Metrics::new(1.0, 1.0));
    buffer.set_text(text, &Attrs::new(), Shaping::Advanced, None);
    let at = boundary(text, at);
    let mut offset = 0;
    let mut cursor = Cursor::new(0, 0);
    for (index, line) in buffer.lines.iter().enumerate() {
        let end = offset + line.text().len();
        cursor = Cursor::new(index, at.saturating_sub(offset).min(line.text().len()));
        // A byte inside a multi-byte line ending belongs to the preceding line end,
        // not the next line start. Use the same endings as geometry's Buffer.
        if at <= end || at < end + line.ending().as_str().len() || index + 1 == buffer.lines.len() { break; }
        offset = end + line.ending().as_str().len();
    }
    SEGMENT_FONT.with(|font| {
        let mut font = font.borrow_mut();
        if cursor.index < buffer.lines[cursor.line].text().len() {
            let after = Cursor::new(cursor.line, cursor.index + 1);
            cursor = buffer.cursor_motion(&mut font, after, None, Motion::Previous).unwrap().0;
        }
        if let Some(motion) = motion {
            cursor = buffer.cursor_motion(&mut font, cursor, None, motion).unwrap().0;
        }
        buffer.lines.iter().take(cursor.line).map(|line| line.text().len() + line.ending().as_str().len()).sum::<usize>() + cursor.index
    })
}

impl TextInput {
    pub fn new(text: String) -> Self {
        let caret = text.len();
        Self { state: Snapshot { text, anchor: caret, caret, affinity: cosmic_text::Affinity::After }, preedit: String::new(), preedit_cursor: None, undo: Vec::new(), redo: Vec::new(), preferred_x: None, viewport_scroll: [0.0; 2], composing: false, composition_cleared: false }
    }
    pub fn text(&self) -> &str { &self.state.text }
    pub fn caret(&self) -> usize { self.state.caret }
    pub fn affinity(&self) -> cosmic_text::Affinity { self.state.affinity }
    pub fn selection(&self) -> (usize, usize) { (self.state.anchor, self.state.caret) }
    pub fn preedit(&self) -> &str { &self.preedit }
    pub fn is_composing(&self) -> bool { self.composing }
    pub fn composition_cleared(&self) -> bool { self.composition_cleared }
    pub fn end_composition(&mut self) -> bool {
        let active = self.composing;
        self.composing = false; self.composition_cleared = false;
        self.preedit.clear(); self.preedit_cursor = None;
        active
    }
    pub fn preedit_cursor(&self) -> Option<(usize, usize)> { self.preedit_cursor }
    pub fn viewport_scroll(&self) -> [f32; 2] { self.viewport_scroll }
    pub fn reveal(&mut self, geometry: &mut TextGeometry, value: &TextPresentation) {
        geometry.reveal(value.caret, value.affinity, self.viewport_scroll);
        self.viewport_scroll = geometry.scroll();
    }
    pub fn presentation(&self) -> TextPresentation {
        let mut value = TextPresentation::new(self.text(), self.selection(), self.preedit(), self.preedit_cursor.map(|(_, end)| end));
        if value.composition.is_none() { value.affinity = self.affinity(); }
        value
    }
    pub fn select(&mut self, anchor: usize, caret: usize) {
        self.preferred_x = None;
        self.state.anchor = grapheme_offset(&self.state.text, anchor, None);
        self.state.caret = grapheme_offset(&self.state.text, caret, None);
        self.state.affinity = cosmic_text::Affinity::After;
    }
    pub fn select_utf16(&mut self, start: usize, end: usize, direction: &str) {
        fn byte_at(text: &str, units: usize) -> usize {
            let mut seen = 0;
            for (byte, ch) in text.char_indices() {
                if seen + ch.len_utf16() > units { return byte; }
                seen += ch.len_utf16();
            }
            text.len()
        }
        let start = byte_at(self.text(), start.min(end));
        let end = byte_at(self.text(), end);
        if direction == "backward" { self.select(end, start); }
        else { self.select(start, end); }
    }

    pub fn selection_utf16(&self) -> (usize, usize, &'static str) {
        let (start, end) = self.range();
        let direction = if start == end { "none" } else if self.state.anchor > self.state.caret { "backward" } else { "forward" };
        (self.text()[..start].encode_utf16().count(), self.text()[..end].encode_utf16().count(), direction)
    }

    pub fn select_position(&mut self, anchor: usize, caret: usize, affinity: cosmic_text::Affinity) {
        self.select(anchor, caret);
        self.state.affinity = affinity;
    }
    pub fn selected_text(&self) -> &str {
        let (start, end) = self.range();
        &self.state.text[start..end]
    }
    fn range(&self) -> (usize, usize) { (self.state.anchor.min(self.state.caret), self.state.anchor.max(self.state.caret)) }
    fn remember(&mut self) {
        if self.undo.len() >= 128 { self.undo.remove(0); }
        self.undo.push(self.state.clone()); self.redo.clear();
    }
    fn replace(&mut self, start: usize, end: usize, text: &str) -> bool {
        if start == end && text.is_empty() { return false; }
        self.remember();
        self.preferred_x = None;
        self.state.text.replace_range(start..end, text);
        let desired = start + text.len();
        let floor = grapheme_offset(&self.state.text, desired, None);
        self.state.caret = if floor == desired { desired }
            else { grapheme_offset(&self.state.text, floor, Some(cosmic_text::Motion::Next)) };
        self.state.anchor = self.state.caret;
        self.state.affinity = cosmic_text::Affinity::After;
        true
    }
    pub fn apply(&mut self, action: InputAction<'_>, disabled: bool, read_only: bool) -> bool {
        if disabled || read_only { return false; }
        match action {
            InputAction::Insert(text) => self.insert(text),
            InputAction::DeleteBackward => self.delete_backward(),
            InputAction::DeleteForward => self.delete_forward(),
            InputAction::Undo => self.undo(),
            InputAction::Redo => self.redo(),
        }
    }

    pub fn insert(&mut self, text: &str) -> bool {
        let (start, end) = self.range();
        self.replace(start, end, text)
    }
    pub fn delete_backward(&mut self) -> bool {
        let (mut start, end) = self.range();
        if start == end { start = grapheme_offset(&self.state.text, start, Some(cosmic_text::Motion::Previous)); }
        self.replace(start, end, "")
    }
    pub fn delete_forward(&mut self) -> bool {
        let (start, mut end) = self.range();
        if start == end { end = grapheme_offset(&self.state.text, end, Some(cosmic_text::Motion::Next)); }
        self.replace(start, end, "")
    }
    pub fn move_caret(&mut self, movement: Movement, extend: bool) -> bool {
        self.preferred_x = None;
        let old = self.selection();
        let caret = self.state.caret;
        let next = match movement {
            Movement::Left if !extend && self.state.anchor != caret => self.range().0,
            Movement::Right if !extend && self.state.anchor != caret => self.range().1,
            Movement::Left => grapheme_offset(&self.state.text, caret, Some(cosmic_text::Motion::Previous)),
            Movement::Right => grapheme_offset(&self.state.text, caret, Some(cosmic_text::Motion::Next)),
            Movement::Home => grapheme_offset(&self.state.text, caret, Some(cosmic_text::Motion::Home)),
            Movement::End => grapheme_offset(&self.state.text, caret, Some(cosmic_text::Motion::End)),
            Movement::DocumentHome => 0,
            Movement::DocumentEnd => self.state.text.len(),
        };
        self.state.caret = next;
        self.state.affinity = if matches!(movement, Movement::Left | Movement::End | Movement::DocumentEnd) { cosmic_text::Affinity::Before } else { cosmic_text::Affinity::After };
        if !extend { self.state.anchor = next; }
        old != self.selection()
    }
    pub fn move_vertical(&mut self, geometry: &TextGeometry, direction: i32, extend: bool) -> bool {
        let old = self.selection();
        let x = self.preferred_x.unwrap_or_else(|| geometry.caret_with_affinity(self.caret(), self.affinity())[0]);
        let (byte, affinity) = geometry.vertical_position(self.caret(), self.affinity(), direction, x);
        self.state.caret = grapheme_offset(self.text(), byte, None);
        self.state.affinity = affinity;
        if !extend { self.state.anchor = self.state.caret; }
        self.preferred_x = Some(x);
        old != self.selection()
    }

    pub fn set_preedit(&mut self, text: &str, cursor: Option<(usize, usize)>) {
        self.preedit = text.into();
        self.preedit_cursor = cursor.map(|(start, end)| (boundary(text, start), boundary(text, end)));
        if !text.is_empty() { self.composing = true; }
        self.composition_cleared = self.composing && text.is_empty();
    }
    pub fn commit_composition(&mut self, text: &str) -> bool {
        self.end_composition(); !text.is_empty() && self.insert(text)
    }
    pub fn undo(&mut self) -> bool {
        let Some(state) = self.undo.pop() else { return false; };
        self.redo.push(std::mem::replace(&mut self.state, state));
        self.preferred_x = None;
        self.end_composition(); true
    }
    pub fn redo(&mut self) -> bool {
        let Some(state) = self.redo.pop() else { return false; };
        self.undo.push(std::mem::replace(&mut self.state, state));
        self.preferred_x = None;
        self.end_composition(); true
    }
}

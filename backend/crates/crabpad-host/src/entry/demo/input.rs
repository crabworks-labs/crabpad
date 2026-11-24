//! 診斷編輯窗口的光標、選區與 IME 接線。
use super::*;

pub(super) fn sync_ime_area(g: &mut GuiState) {
    let (w, h) = g.renderer.size();
    let split = split_layout(w as f32, h as f32, g.dpi);
    let lh = g.dpi.line_h();
    let gutter_w = gutter_of(g);
    let text_x = split.main.x.round() + gutter_w + g.dpi.pad();
    let caret_y = split.main.y.round() + g.dpi.pad() + (g.caret.line.saturating_sub(1)) as f32 * lh - g.scroll_y;
    let line_text = g.ktx.line_str(g.caret.line);
    let cb = nav::byte_of_col(&line_text, g.caret.col);
    let mut cx = text_x + view::caret_x(&mut g.font, &line_text, cb, 0.0, g.dpi.font_size(), lh);
    if !g.preedit.is_empty() {
        let pre_at = g.preedit_cursor.unwrap_or(g.preedit.len()).min(g.preedit.len());
        cx += measure(&mut g.font, &g.preedit[..pre_at], g.dpi);
    }
    g.window.set_ime_cursor_area(
        winit::dpi::PhysicalPosition::new(cx as i32, (caret_y + 6.0 * g.dpi.scale) as i32),
        winit::dpi::PhysicalSize::new(2u32, lh as u32),
    );
}

pub(super) fn content_height(g: &GuiState) -> f32 {
    g.ktx.line_count() as f32 * g.dpi.line_h() + 2.0 * g.dpi.pad()
}

pub(super) fn track_geom(g: &GuiState, h: f32) -> (f32, f32) {
    (g.dpi.pad(), h - 2.0 * g.dpi.pad())
}

pub(super) fn track_x(w: f32, dpi: Dpi) -> f32 { w - view::SCROLLBAR_W * dpi.scale - 2.0 }

pub(super) fn gutter_of(g: &mut GuiState) -> f32 {
    view::gutter_width(&mut g.font, g.ktx.line_count() + 1, g.dpi.font_size(), g.dpi.pad())
}

pub(super) fn clamp_scroll_to_caret(g: &mut GuiState, viewport_h: f32) {
    let lh = g.dpi.line_h();
    let pad = g.dpi.pad();
    let caret_top = pad + (g.caret.line.saturating_sub(1)) as f32 * lh;
    if caret_top - g.scroll_y < 0.0 { g.scroll_y = caret_top - pad; }
    else if caret_top + lh - g.scroll_y > viewport_h - pad { g.scroll_y = caret_top + lh - (viewport_h - pad); }
    g.scroll_y = view::clamp_scroll(g.scroll_y, viewport_h, content_height(g));
}

pub(super) fn set_caret(g: &mut GuiState, pos: Pos, extend: bool) {
    if !extend { g.anchor = Some(pos); }
    else if g.anchor.is_none() { g.anchor = Some(g.caret); }
    g.caret = pos;
    g.blink_epoch = std::time::Instant::now();
}

pub(super) fn key_nav(g: &mut GuiState, nav: Nav) {
    set_caret(g, nav::move_caret(&g.ktx, g.caret, nav), g.modifiers.shift_key());
    let (_, h) = g.renderer.size();
    clamp_scroll_to_caret(g, h as f32);
    g.frame_done = false;
    g.window.request_redraw();
}

pub(super) fn selection_range(g: &GuiState) -> Option<(Pos, Pos)> {
    let a = g.anchor?;
    if a == g.caret { None } else { Some(nav::order_pos(a, g.caret)) }
}

fn after_edit(g: &mut GuiState) {
    g.blink_epoch = std::time::Instant::now();
    let (_, h) = g.renderer.size();
    clamp_scroll_to_caret(g, h as f32);
    g.frame_done = false;
    g.window.request_redraw();
}

pub(super) fn edit_insert(g: &mut GuiState, text: &str) {
    if let Some((s, e)) = selection_range(g) { g.ktx.delete_range(s, e); g.caret = s; }
    g.caret = g.ktx.insert_text_at(g.caret, text);
    g.anchor = Some(g.caret);
    after_edit(g);
}

pub(super) fn edit_delete_backward(g: &mut GuiState) {
    if let Some((s, e)) = selection_range(g) { g.ktx.delete_range(s, e); g.caret = s; }
    else {
        let (c, hit) = g.ktx.delete_backward(g.caret);
        if !hit { return; }
        g.caret = c;
    }
    g.anchor = Some(g.caret);
    after_edit(g);
}

pub(super) fn hit_at(g: &mut GuiState, x: f32, y: f32, gutter_w: f32, split: &Split) -> Pos {
    let lh = g.dpi.line_h();
    let text_x = split.main.x.round() + gutter_w + g.dpi.pad();
    let text_y = split.main.y.round() + g.dpi.pad();
    let rel = y - text_y + g.scroll_y;
    let line0 = if rel < 0.0 { 0 } else { ((rel / lh).floor() as usize).min(g.ktx.line_count() - 1) };
    let text = g.ktx.line_str(line0 + 1);
    let byte = view::byte_at_x(&mut g.font, &text, x, text_x, g.dpi.font_size(), lh);
    Pos { line: line0 + 1, col: nav::col_of_byte(&text, byte) }
}

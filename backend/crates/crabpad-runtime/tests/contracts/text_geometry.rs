use crabpad_runtime::input::TextGeometry;
use cosmic_text::FontSystem;

#[test]
fn multiline_caret_hit_and_selection_share_shaped_rows() {
    let mut font = FontSystem::new();
    let geometry = TextGeometry::new(&mut font, "ab\ncd", [0.0, 0.0, 180.0, 80.0], 16.0, 20.0, false, &[], true, Some(5));
    let caret = geometry.caret(5);
    assert!((caret[1] - 20.0).abs() < 0.1);
    assert_eq!(geometry.hit(caret[0], caret[1] + 10.0), 5);
    assert_eq!(geometry.selection(1, 5).len(), 2);
    assert_eq!(geometry.lines().iter().map(|line| line.text.as_str()).collect::<Vec<_>>(), ["ab", "cd"]);
}

#[test]
fn wrapping_and_vertical_scroll_keep_caret_inside_content() {
    let mut font = FontSystem::new();
    let text = "long words wrap within a narrow textarea with several lines";
    let geometry = TextGeometry::new(&mut font, text, [8.0, 12.0, 95.0, 40.0], 16.0, 20.0, false, &[], true, Some(text.len()));
    let caret = geometry.caret(text.len());
    assert!((12.0..=32.0).contains(&caret[1]), "visible caret: {caret:?}");
    assert!(geometry.scroll()[1] > 0.0);
    assert_eq!(geometry.hit(caret[0] + 1.0, caret[1] + 10.0), text.len());
}

#[test]
fn soft_wrap_hit_keeps_the_visual_row_at_a_shared_byte_boundary() {
    let mut font = FontSystem::new();
    let geometry = TextGeometry::new(&mut font, "abcdefgh", [0.0, 0.0, 28.0, 160.0], 16.0, 20.0, false, &["monospace".into()], true, None);
    let row = &geometry.lines()[1];
    let (byte, affinity) = geometry.hit_position(row.origin[0] + 0.1, row.origin[1] + 10.0);
    assert!((geometry.caret_with_affinity(byte, affinity)[1] - row.origin[1]).abs() < 0.1, "row-two start must not jump to the first row end");
    let first = &geometry.lines()[0];
    let (same_byte, before) = geometry.hit_position(27.0, first.origin[1] + 10.0);
    assert_eq!(byte, same_byte, "visual boundary shares one logical byte");
    assert_ne!(affinity, before);
    assert!((geometry.caret_with_affinity(same_byte, before)[1] - first.origin[1]).abs() < 0.1, "row-one end keeps its own affinity");
}

#[test]
fn revealing_a_visible_caret_preserves_scroll_and_clamps_after_content_shrinks() {
    let mut font = FontSystem::new();
    let mut geometry = TextGeometry::new(&mut font, "ab\ncd\nef", [0.0, 0.0, 180.0, 40.0], 16.0, 20.0, false, &[], true, Some(8));
    let scroll = geometry.scroll();
    assert_eq!(scroll, [0.0, 20.0]);
    geometry.reveal(3, cosmic_text::Affinity::After, scroll);
    assert_eq!(geometry.scroll(), scroll, "a visible caret must not reset the viewport");
    assert_eq!(geometry.hit(1.0, 10.0), 3);
    geometry.reveal(0, cosmic_text::Affinity::After, scroll);
    assert_eq!(geometry.scroll(), [0.0, 0.0], "an offscreen caret scrolls just enough to become visible");
    let mut shorter = TextGeometry::new(&mut font, "ab", [0.0, 0.0, 180.0, 40.0], 16.0, 20.0, false, &[], true, None);
    shorter.reveal(2, cosmic_text::Affinity::After, scroll);
    assert_eq!(shorter.scroll(), [0.0, 0.0], "a shortened input cannot retain a blank scrolled viewport");
}

#[test]
fn single_line_and_vertical_navigation_preserve_visual_x() {
    let mut font = FontSystem::new();
    let geometry = TextGeometry::new(&mut font, "iiiiiiii\nWWWWWWWW", [0.0, 0.0, 300.0, 60.0], 16.0, 20.0, false, &[], true, Some(6));
    let x = geometry.caret(6)[0];
    let byte = geometry.vertical(6, 1, x);
    assert!(byte > 8 && byte < 15, "down must keep x rather than character column: byte={byte}");
    assert_eq!(geometry.vertical(byte, -1, x), 6);
    let single = TextGeometry::new(&mut font, "text", [0.0, 0.0, 120.0, 40.0], 16.0, 20.0, false, &[], false, Some(4));
    assert!((single.caret(4)[1] - 10.0).abs() < 0.1, "input remains vertically centered");
}

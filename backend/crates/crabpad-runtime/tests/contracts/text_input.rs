use crabpad_runtime::input::{TextInput, Movement};

#[test]
fn unicode_selection_replace_and_undo_are_lossless() {
    let mut input = TextInput::new("a你🙂b".into());
    input.select(1, 8);
    input.insert("中");
    assert_eq!(input.text(), "a中b");
    assert_eq!(input.selection(), (4, 4));
    assert!(input.undo());
    assert_eq!(input.text(), "a你🙂b");
    assert_eq!(input.selection(), (1, 8));
    assert!(input.redo());
    assert_eq!(input.text(), "a中b");
}

#[test]
fn movement_and_delete_never_split_utf8() {
    let mut input = TextInput::new("你🙂".into());
    input.move_caret(Movement::Left, false);
    assert_eq!(input.selection(), (3, 3));
    input.delete_backward();
    assert_eq!(input.text(), "🙂");
    assert_eq!(input.selection(), (0, 0));
    input.move_caret(Movement::End, true);
    assert_eq!(input.selected_text(), "🙂");
    input.delete_forward();
    assert_eq!(input.text(), "");
}

#[test]
fn undo_delete_restores_the_original_collapsed_caret() {
    let mut input = TextInput::new("a你🙂b".into());
    input.select(4, 4);
    input.delete_backward();
    assert_eq!(input.text(), "a🙂b");
    input.undo();
    assert_eq!(input.text(), "a你🙂b");
    assert_eq!(input.selection(), (4, 4));
    input.delete_forward();
    input.undo();
    assert_eq!(input.selection(), (4, 4));
}

#[test]
fn empty_composition_commit_cancels_without_deleting_selected_text() {
    let mut input = TextInput::new("a你🙂b".into());
    input.select(1, 8);
    input.set_preedit("hao", Some((3, 3)));
    assert!(!input.commit_composition(""), "an empty IME commit cancels rather than replaces the selection");
    assert_eq!(input.text(), "a你🙂b");
    assert_eq!(input.selection(), (1, 8));
    assert!(!input.is_composing());
    assert_eq!(input.preedit(), "");
    assert!(!input.undo(), "canceling composition must not add an edit transaction");
}

#[test]
fn composition_stays_separate_until_commit() {
    let mut input = TextInput::new("abc".into());
    input.select(1, 2);
    input.set_preedit("拼音", Some((3, 6)));
    assert_eq!(input.text(), "abc");
    assert_eq!(input.preedit(), "拼音");
    input.commit_composition("字");
    assert_eq!(input.text(), "a字c");
    assert_eq!(input.preedit(), "");
    assert!(input.undo());
    assert_eq!(input.text(), "abc");
}

#[test]
fn movement_and_deletion_keep_extended_graphemes_whole() {
    for cluster in ["e\u{301}", "👨‍👩‍👧‍👦", "🇨🇳", "👍🏽"] {
        let text = format!("a{cluster}b");
        let end = 1 + cluster.len();
        let mut input = TextInput::new(text.clone());
        input.select(end, end);
        input.move_caret(Movement::Left, false);
        assert_eq!(input.caret(), 1, "Left must move over all of {cluster:?}");
        input.move_caret(Movement::Right, false);
        assert_eq!(input.caret(), end);
        input.delete_backward();
        assert_eq!(input.text(), "ab", "Backspace must delete the whole grapheme {cluster:?}");
        input.undo();
        assert_eq!(input.text(), text);
        assert_eq!(input.selection(), (end, end));
        input.select(1, 1);
        input.delete_forward();
        assert_eq!(input.text(), "ab", "Delete must delete the whole grapheme {cluster:?}");
    }
}

#[test]
fn vertical_motion_keeps_preferred_visual_x_until_horizontal_movement() {
    let mut font = cosmic_text::FontSystem::new();
    let mut input = TextInput::new("iiiiiiii\nW\niiiiiiii".into());
    input.select(6, 6);
    let geometry = crabpad_runtime::input::TextGeometry::new(&mut font, input.text(), [0.0, 0.0, 300.0, 80.0], 16.0, 20.0, false, &[], true, Some(6));
    input.move_vertical(&geometry, 1, false);
    input.move_vertical(&geometry, 1, true);
    assert_eq!(input.caret(), 17, "short middle row must not replace preferred x");
    assert!(!input.selected_text().is_empty());
    input.move_caret(Movement::Left, false);
    let before = input.caret();
    input.move_vertical(&geometry, -1, false);
    assert!(input.caret() < before);
}

#[test]
fn edit_actions_preserve_readonly_selection_and_reject_disabled_default_edits() {
    use crabpad_runtime::input::InputAction;
    let mut input = TextInput::new("locked".into());
    input.select(0, 6);
    assert!(!input.apply(InputAction::Insert("changed"), false, true));
    assert!(!input.apply(InputAction::DeleteBackward, false, true));
    assert!(!input.apply(InputAction::DeleteForward, true, false));
    assert_eq!(input.text(), "locked");
    assert_eq!(input.selected_text(), "locked");
    assert!(input.apply(InputAction::Insert("new"), false, false));
    assert!(!input.apply(InputAction::Undo, true, false));
    assert!(input.apply(InputAction::Undo, false, false));
    assert_eq!(input.text(), "locked");
}

#[test]
fn removing_a_newline_repositions_caret_after_the_newly_joined_grapheme() {
    let mut input = TextInput::new("e\n\u{301}".into());
    input.select(2, 2);
    input.delete_backward();
    assert_eq!(input.text(), "e\u{301}");
    assert_eq!(input.caret(), input.text().len(), "join must not leave caret inside the new grapheme");
    input.delete_backward();
    assert_eq!(input.text(), "", "second delete must not leave an orphan combining mark");
    assert!(input.undo());
    assert_eq!(input.text(), "e\u{301}");
}

#[test]
fn multiline_home_end_respects_line_and_selection_direction() {
    let mut input = TextInput::new("first\n第二行\nlast".into());
    input.select(12, 12);
    input.move_caret(Movement::Home, false);
    assert_eq!(input.selection(), (6, 6));
    input.move_caret(Movement::End, true);
    assert_eq!(input.selected_text(), "第二行");
}

#[test]
fn crlf_end_then_delete_removes_the_line_ending_not_the_next_character() {
    let mut input = TextInput::new("a\r\nb".into());
    input.move_caret(Movement::DocumentHome, false);
    input.move_caret(Movement::End, false);
    let end = input.caret();
    input.delete_forward();
    println!("CRLF DocumentHome/End/DeleteForward: end={end}, text={:?}, caret={}", input.text(), input.caret());
    assert_eq!((end, input.text()), (1, "ab"), "End must stop before the entire CRLF, and Delete must join lines without eating b");
    assert!(input.undo());
    assert_eq!((input.text(), input.selection()), ("a\r\nb", (1, 1)));
    assert!(input.redo());
    assert_eq!(input.text(), "ab");
}

#[test]
fn line_endings_share_home_end_arrow_and_delete_boundaries() {
    for ending in ["\r\n", "\r", "\n"] {
        let text = format!("a{ending}b{ending}");
        let second = 1 + ending.len();
        let mut input = TextInput::new(text.clone());
        input.move_caret(Movement::DocumentHome, false);
        input.move_caret(Movement::End, false);
        println!("line ending {ending:?}: first End={}, expected=1", input.caret());
        assert_eq!(input.caret(), 1, "End before {ending:?}");
        input.move_caret(Movement::Right, false);
        assert_eq!(input.caret(), second, "Right crosses the entire {ending:?}");
        input.move_caret(Movement::Left, false);
        assert_eq!(input.caret(), 1, "Left crosses the entire {ending:?}");
        input.move_caret(Movement::Right, false);
        input.move_caret(Movement::End, true);
        assert_eq!(input.selected_text(), "b");
        input.move_caret(Movement::Home, false);
        assert_eq!(input.caret(), second, "Home after {ending:?}");
        input.delete_backward();
        assert_eq!(input.text(), format!("ab{ending}"), "Backspace removes {ending:?} atomically");
        assert!(input.undo());
        assert_eq!(input.text(), text, "undo preserves exact newline bytes");
        input.move_caret(Movement::DocumentEnd, false);
        input.move_caret(Movement::Home, false);
        assert_eq!(input.caret(), text.len(), "trailing {ending:?} creates an empty final line");
        input.move_caret(Movement::Left, true);
        assert_eq!(input.selected_text(), ending);
        input.delete_forward();
        assert_eq!(input.text(), format!("a{ending}b"));
    }
}

#[test]
fn selection_clamps_crlf_and_extended_graphemes_to_their_start() {
    for cluster in ["\r\n", "e\u{301}", "👨‍👩‍👧‍👦", "🇨🇳", "👍🏽"] {
        let text = format!("a{cluster}b");
        for byte in 1..1 + cluster.len() {
            let mut input = TextInput::new(text.clone());
            input.select(byte, byte);
            assert_eq!(input.selection(), (1, 1), "selection inside {cluster:?} at byte={byte}");
            input.delete_forward();
            assert_eq!(input.text(), "ab", "selection/delete inside {cluster:?}");
        }
    }
}

#[test]
fn inserted_and_composed_newlines_are_not_normalized() {
    let text = "a\r\nb\rc\n";
    let mut input = TextInput::new(String::new());
    input.insert(text);
    assert_eq!(input.text().as_bytes(), text.as_bytes());
    assert!(input.undo());
    input.set_preedit(text, Some((text.len(), text.len())));
    assert_eq!(input.presentation().text.as_bytes(), text.as_bytes());
    input.commit_composition(text);
    assert_eq!(input.text().as_bytes(), text.as_bytes());
    assert!(input.undo());
    assert_eq!(input.text(), "");
}

#[test]
fn presentation_selection_uses_the_same_crlf_and_grapheme_clamping() {
    use crabpad_runtime::input::TextPresentation;
    for cluster in ["\r\n", "e\u{301}", "👨‍👩‍👧‍👦"] {
        let text = format!("a{cluster}b");
        let inside = 1 + cluster.len() - 1;
        let value = TextPresentation::new(&text, (inside, 1 + cluster.len()), "X", None);
        assert_eq!(value.text, "aXb", "preedit must replace a whole {cluster:?}, not leave part of it behind");
        assert_eq!(value.caret, 2);
        assert_eq!(value.composition, Some((1, 2)));
    }
}

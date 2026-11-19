use winit::event::ElementState;
use winit::keyboard::{Key, KeyCode, KeyLocation, NamedKey, NativeKey, PhysicalKey};
use crabpad_runtime::input::{key_name, key_code, key_location, KeyboardInput};

#[test]
fn logical_keys_use_dom_names_instead_of_debug_wrappers() {
    for (key, expected) in [
        (Key::Named(NamedKey::Space), " "),
        (Key::Named(NamedKey::Super), "Meta"),
        (Key::Named(NamedKey::Control), "Control"),
        (Key::Named(NamedKey::F2), "F2"),
        (Key::Named(NamedKey::ArrowDown), "ArrowDown"),
        (Key::Dead(Some('^')), "Dead"),
        (Key::Unidentified(NativeKey::Unidentified), "Unidentified"),
        (Key::Character("你".into()), "你"),
    ] {
        assert_eq!(key_name(&key), expected);
    }
}

#[test]
fn dom_selection_offsets_use_utf16_and_keep_whole_graphemes() {
    let mut input = crabpad_runtime::input::TextInput::new("A😀e\u{301}Z".into());
    input.select_utf16(1, 3, "backward");
    assert_eq!(input.selected_text(), "😀");
    assert_eq!(input.selection(), (5, 1));
    assert_eq!(input.selection_utf16(), (1, 3, "backward"));
    input.select_utf16(2, 4, "forward");
    assert_eq!(input.selection_utf16(), (1, 3, "forward"), "split surrogate/combining offsets normalize to whole graphemes");
    input.select_utf16(100, 100, "none");
    assert_eq!(input.selection_utf16(), (6, 6, "none"));
    input.select_utf16(5, 1, "none");
    assert_eq!(input.selection_utf16(), (1, 1, "none"), "end before start collapses at end");
}

#[test]
fn physical_keys_and_location_follow_dom_keyboard_contract() {
    assert_eq!(key_code(&PhysicalKey::Code(KeyCode::SuperLeft)), "MetaLeft");
    assert_eq!(key_code(&PhysicalKey::Code(KeyCode::SuperRight)), "MetaRight");
    assert_eq!(key_code(&PhysicalKey::Code(KeyCode::KeyA)), "KeyA");
    assert_eq!(key_code(&PhysicalKey::Code(KeyCode::NumpadEnter)), "NumpadEnter");
    for (location, expected) in [(KeyLocation::Standard, 0), (KeyLocation::Left, 1), (KeyLocation::Right, 2), (KeyLocation::Numpad, 3)] {
        assert_eq!(key_location(location), expected);
    }
    let key = Key::Named(NamedKey::Enter);
    let code = PhysicalKey::Code(KeyCode::NumpadEnter);
    let event = KeyboardInput { key: &key, code: &code, text: Some("\r"), state: ElementState::Released, repeat: false, location: KeyLocation::Numpad };
    assert_eq!(event.state, ElementState::Released);
    assert_eq!(key_code(event.code), "NumpadEnter");
}

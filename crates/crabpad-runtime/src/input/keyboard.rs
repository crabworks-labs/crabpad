use winit::event::{ElementState, KeyEvent};
use winit::keyboard::{Key, KeyCode, KeyLocation, NamedKey, PhysicalKey};

pub struct KeyboardInput<'a> {
    pub key: &'a Key,
    pub code: &'a PhysicalKey,
    pub text: Option<&'a str>,
    pub state: ElementState,
    pub repeat: bool,
    pub location: KeyLocation,
}

impl<'a> From<&'a KeyEvent> for KeyboardInput<'a> {
    fn from(event: &'a KeyEvent) -> Self {
        Self { key: &event.logical_key, code: &event.physical_key, text: event.text.as_deref(),
            state: event.state, repeat: event.repeat, location: event.location }
    }
}

pub fn key_name(key: &Key) -> String {
    match key {
        Key::Character(text) => text.to_string(),
        Key::Named(NamedKey::Space) => " ".into(),
        Key::Named(NamedKey::Super) => "Meta".into(),
        Key::Named(key) => format!("{key:?}"),
        Key::Dead(_) => "Dead".into(),
        Key::Unidentified(_) => "Unidentified".into(),
    }
}

pub fn key_code(key: &PhysicalKey) -> String {
    match key {
        PhysicalKey::Code(KeyCode::SuperLeft) => "MetaLeft".into(),
        PhysicalKey::Code(KeyCode::SuperRight) => "MetaRight".into(),
        PhysicalKey::Code(code) => format!("{code:?}"),
        PhysicalKey::Unidentified(_) => String::new(),
    }
}

pub fn key_location(location: KeyLocation) -> u8 {
    match location { KeyLocation::Standard => 0, KeyLocation::Left => 1, KeyLocation::Right => 2, KeyLocation::Numpad => 3 }
}

use super::should_route_key_to_ime;
use solor::{
    keyboard::{Key, KeyEvent, KeyState, NamedKey},
    pointer::Modifiers,
};

fn key_event(key: Key, modifiers: Modifiers) -> KeyEvent {
    KeyEvent {
        key,
        state: KeyState::Down,
        repeat: false,
        modifiers,
    }
}

#[test]
fn password_ime_suppression_routes_only_when_ime_enabled() {
    let char_key = key_event(Key::Character('a'), Modifiers::default());
    assert!(should_route_key_to_ime(true, true, false, &char_key, false));
    assert!(!should_route_key_to_ime(
        true, false, false, &char_key, false
    ));
    assert!(!should_route_key_to_ime(
        false, true, false, &char_key, false
    ));
    assert!(!should_route_key_to_ime(true, true, false, &char_key, true));

    let cmd_key = key_event(
        Key::Character('c'),
        Modifiers {
            meta: true,
            ..Modifiers::default()
        },
    );
    assert!(!should_route_key_to_ime(true, true, false, &cmd_key, false));

    let enter_key = key_event(Key::Named(NamedKey::Enter), Modifiers::default());
    assert!(!should_route_key_to_ime(
        true, true, false, &enter_key, false
    ));
    assert!(should_route_key_to_ime(true, true, true, &enter_key, false));
    assert!(!should_route_key_to_ime(
        true, false, true, &enter_key, false
    ));
}

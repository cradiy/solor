use super::*;

#[test]
fn maps_standard_keys_and_command_shortcuts() {
    let cmd_c = translate_key(0x06, "c", "c", 1 << 20, KeyState::Down).expect("Cmd+C");
    assert_eq!(cmd_c.key, Key::Character('c'));
    assert_eq!(cmd_c.physical_key, PhysicalKey::KeyC);
    assert!(cmd_c.modifiers.meta);
    assert!(!cmd_c.modifiers.control);
    assert_eq!(cmd_c.state, KeyState::Down);

    let enter = translate_key(0x28, "\r", "\r", 0, KeyState::Down).expect("Enter");
    assert_eq!(enter.key, Key::Named(NamedKey::Enter));
    assert_eq!(enter.physical_key, PhysicalKey::Enter);

    let arrow_left =
        translate_key(0x50, "\u{F702}", "\u{F702}", 1 << 17, KeyState::Down).expect("Shift+Left");
    assert_eq!(arrow_left.key, Key::Named(NamedKey::ArrowLeft));
    assert_eq!(arrow_left.physical_key, PhysicalKey::ArrowLeft);
    assert!(arrow_left.modifiers.shift);

    let backspace = translate_key(0x2A, "", "", 0, KeyState::Up).expect("Backspace");
    assert_eq!(backspace.key, Key::Named(NamedKey::Backspace));
    assert_eq!(backspace.state, KeyState::Up);
}

#[test]
fn falls_back_to_hid_letter_when_uikit_characters_are_control_codes() {
    let ctrl_a = translate_key(0x04, "\u{0001}", "", 1 << 18, KeyState::Down).expect("Ctrl+A");
    assert_eq!(ctrl_a.key, Key::Character('a'));
    assert_eq!(ctrl_a.physical_key, PhysicalKey::KeyA);
    assert!(ctrl_a.modifiers.control);
}

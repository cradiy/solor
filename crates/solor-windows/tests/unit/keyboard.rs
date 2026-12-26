use super::*;

#[test]
fn shift_changes_during_repeat_do_not_change_the_key_released() {
    let mut keyboard = Keyboard::default();
    let shift = Modifiers {
        shift: true,
        ..Default::default()
    };
    let key = 2 << 16;
    let press = keyboard
        .event(WM_CHAR, b'1' as u16, key, Modifiers::default(), |_| None)
        .unwrap();
    let repeated = keyboard
        .event(WM_CHAR, b'!' as u16, key | 1 << 30, shift, |_| None)
        .unwrap();
    let release = keyboard
        .event(WM_KEYUP, VK_1, key, shift, |_| None)
        .unwrap();
    assert_eq!(press.key, Key::Digit1);
    assert_eq!(repeated.key, Key::Character('!'));
    assert!(repeated.repeat);
    assert_eq!(release.key, press.key);
    assert_eq!(release.physical_key, PhysicalKey::Digit1);
    assert_eq!(release.state, KeyState::Up);
}

#[test]
fn translated_input_emits_one_press_per_printable_scalar() {
    let mut keyboard = Keyboard::default();
    let mut press = |msg, code| {
        keyboard
            .event(msg, code, 0, Modifiers::default(), |_| None)
            .map(|event| event.key)
    };
    assert_eq!(press(WM_KEYDOWN, VK_RETURN), Some(Key::Enter));
    assert_eq!(press(WM_CHAR, 13), None);
    assert_eq!(press(WM_KEYDOWN, VK_A), None);
    assert_eq!(press(WM_CHAR, b'a' as u16), Some(Key::Character('a')));
    assert_eq!(press(WM_CHAR, 0xd83d), None);
    assert_eq!(press(WM_CHAR, 0xde00), Some(Key::Character('\u{1f600}')));
}

use super::*;

#[test]
fn maps_utf16_ranges_across_ascii_cjk_and_emoji() {
    // "Hi " (3 UTF-16) + "😀" (2 UTF-16, 4 UTF-8) + "中文" (2 UTF-16, 6 UTF-8)
    let doc = ImeDocument {
        parts: ["Hi 😀", "中文", "!"],
        selection: 7..13, // covers "中文"
    };
    assert_eq!(doc.utf16_len_total(), 8);
    assert_eq!(doc.selected_utf16_range(), 5..7);
    assert_eq!(doc.marked_utf16_range(), Some(5..7));
    assert_eq!(doc.substring_utf16(3..7), "😀中文");
    assert_eq!(doc.utf16_to_utf8_offset(5), 7);
    assert_eq!(doc.utf16_to_utf8_offset(7), 13);
}

#[test]
fn converts_utf16_marked_selection_to_utf8_boundaries() {
    let text = "a😀b";
    // 'a' = 1 UTF-16 (0..1), '😀' = 2 UTF-16 (1..5), 'b' = 1 UTF-16 (5..6)
    assert_eq!(utf16_range_to_utf8(text, 1, 2), 1..5);
    assert_eq!(utf16_range_to_utf8(text, 3, 1), 5..6);
    assert_eq!(utf16_range_to_utf8(text, 99, 5), 6..6);
}

#[test]
fn maps_keyboard_purpose_and_return_key_codes() {
    assert_eq!(keyboard_type_code(TextInputPurpose::Email), 7);
    assert_eq!(keyboard_type_code(TextInputPurpose::Url), 3);
    assert_eq!(
        keyboard_type_code(TextInputPurpose::Number {
            decimal: true,
            signed: false,
        }),
        8
    );
    assert_eq!(
        return_key_type_code(Some(TextInputAction::Search), TextInputMode::SingleLine),
        6
    );
    assert_eq!(return_key_type_code(None, TextInputMode::Multiline), 0);
}

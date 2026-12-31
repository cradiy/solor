//! UTF-16 document coordinate mapping and UIKit `UITextInput` position/range objects for IME.
use solor::text::{TextInputAction, TextInputMode, TextInputPurpose};
use std::ops::Range;

/// The displayed prefix, marked text, and suffix sharing UIKit's UTF-16 document coordinates.
pub(crate) struct ImeDocument<'a> {
    pub(crate) parts: [&'a str; 3],
    pub(crate) selection: Range<usize>,
}

impl ImeDocument<'_> {
    /// Total document length in UTF-16 code units.
    pub(crate) fn utf16_len_total(&self) -> usize {
        self.parts
            .iter()
            .map(|part| part.encode_utf16().count())
            .sum()
    }

    /// Selected range in UTF-16 code units.
    pub(crate) fn selected_utf16_range(&self) -> Range<usize> {
        let start = self.utf16_len_bytes(0..self.selection.start);
        start..start + self.utf16_len_bytes(self.selection.clone())
    }

    /// Marked (preedit) range in UTF-16 code units, if a composition is active.
    pub(crate) fn marked_utf16_range(&self) -> Option<Range<usize>> {
        let [prefix, marked, _] = self.parts;
        if marked.is_empty() {
            return None;
        }
        let start = prefix.encode_utf16().count();
        Some(start..start + marked.encode_utf16().count())
    }

    /// Extracts text covered by a UTF-16 range.
    pub(crate) fn substring_utf16(&self, range: Range<usize>) -> String {
        if range.is_empty() {
            return String::new();
        }
        let mut units = 0;
        let mut result = String::new();
        for part in self.parts {
            for ch in part.chars() {
                let next = units + ch.len_utf16();
                if next > range.start && units < range.end {
                    result.push(ch);
                }
                units = next;
                if units >= range.end {
                    return result;
                }
            }
        }
        result
    }

    /// Converts a UTF-16 offset into a valid UTF-8 byte offset within the concatenated document.
    pub(crate) fn utf16_to_utf8_offset(&self, target_units: usize) -> usize {
        let mut units = 0;
        let mut bytes = 0;
        for part in self.parts {
            for ch in part.chars() {
                let ch_units = ch.len_utf16();
                if units + ch_units > target_units {
                    return bytes;
                }
                units += ch_units;
                bytes += ch.len_utf8();
            }
        }
        bytes
    }

    fn utf16_len_bytes(&self, mut bytes: Range<usize>) -> usize {
        let mut units = 0;
        for part in self.parts {
            if bytes.is_empty() {
                break;
            }
            let range = bytes.start.min(part.len())..bytes.end.min(part.len());
            units += part[range].encode_utf16().count();
            bytes = bytes.start.saturating_sub(part.len())..bytes.end.saturating_sub(part.len());
        }
        units
    }
}

/// Converts a UTF-16 range inside `text` to a UTF-8 byte range, clamped to char boundaries.
pub(crate) fn utf16_range_to_utf8(
    text: &str,
    start_units: usize,
    len_units: usize,
) -> Range<usize> {
    let end_units = start_units.saturating_add(len_units);
    let mut units = 0;
    let mut start_byte = None;
    let mut end_byte = None;
    for (byte_idx, ch) in text.char_indices() {
        if start_byte.is_none() && units >= start_units {
            start_byte = Some(byte_idx);
        }
        if end_byte.is_none() && units >= end_units {
            end_byte = Some(byte_idx);
            break;
        }
        units += ch.len_utf16();
    }
    let len = text.len();
    let s = start_byte.unwrap_or(len);
    let e = end_byte.unwrap_or(len).max(s);
    s..e
}

/// Maps Solor [`TextInputPurpose`] into a UIKit `UIKeyboardType` integer tag.
pub(crate) fn keyboard_type_code(purpose: TextInputPurpose) -> isize {
    match purpose {
        TextInputPurpose::Text => 0,  // UIKeyboardTypeDefault
        TextInputPurpose::Email => 7, // UIKeyboardTypeEmailAddress
        TextInputPurpose::Url => 3,   // UIKeyboardTypeURL
        TextInputPurpose::Phone => 5, // UIKeyboardTypePhonePad
        TextInputPurpose::Number { decimal: true, .. } => 8, // UIKeyboardTypeDecimalPad
        TextInputPurpose::Number { signed: true, .. } => 2, // UIKeyboardTypeNumbersAndPunctuation
        TextInputPurpose::Number { .. } => 4, // UIKeyboardTypeNumberPad
    }
}

/// Maps Solor [`TextInputAction`] and [`TextInputMode`] into a UIKit `UIReturnKeyType` integer tag.
pub(crate) fn return_key_type_code(action: Option<TextInputAction>, mode: TextInputMode) -> isize {
    if mode == TextInputMode::Multiline && action.is_none() {
        return 0; // UIReturnKeyDefault
    }
    match action {
        Some(TextInputAction::Done) => 9,     // UIReturnKeyDone
        Some(TextInputAction::Go) => 1,       // UIReturnKeyGo
        Some(TextInputAction::Search) => 6,   // UIReturnKeySearch
        Some(TextInputAction::Send) => 7,     // UIReturnKeySend
        Some(TextInputAction::Next) => 4,     // UIReturnKeyNext
        Some(TextInputAction::Previous) => 0, // UIReturnKeyDefault
        None => 0,                            // UIReturnKeyDefault
    }
}

#[cfg(target_os = "ios")]
pub(crate) use native::{SolorTextPosition, SolorTextRange};

#[cfg(target_os = "ios")]
mod native {
    use objc2::{
        DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained,
    };
    use objc2_ui_kit::{UITextPosition, UITextRange};

    pub(crate) struct PosIvars {
        pub(crate) offset: usize,
    }

    define_class!(
        #[unsafe(super(UITextPosition))]
        #[thread_kind = MainThreadOnly]
        #[ivars = PosIvars]
        #[name = "SolorTextPosition"]
        pub(crate) struct SolorTextPosition;
    );

    impl SolorTextPosition {
        pub(crate) fn new(offset: usize, mtm: MainThreadMarker) -> Retained<Self> {
            let this = mtm.alloc::<Self>().set_ivars(PosIvars { offset });
            #[allow(unsafe_code)]
            // SAFETY: `UITextPosition::init` initializes a fresh text position on the main thread.
            unsafe {
                msg_send![super(this), init]
            }
        }

        pub(crate) fn offset(&self) -> usize {
            self.ivars().offset
        }
    }

    pub(crate) struct RangeIvars {
        pub(crate) start: usize,
        pub(crate) end: usize,
    }

    define_class!(
        #[unsafe(super(UITextRange))]
        #[thread_kind = MainThreadOnly]
        #[ivars = RangeIvars]
        #[name = "SolorTextRange"]
        pub(crate) struct SolorTextRange;

        impl SolorTextRange {
            #[unsafe(method_id(start))]
            fn start(&self) -> Retained<UITextPosition> {
                let mtm = MainThreadMarker::from(self);
                Retained::into_super(SolorTextPosition::new(self.ivars().start, mtm))
            }

            #[unsafe(method_id(end))]
            fn end(&self) -> Retained<UITextPosition> {
                let mtm = MainThreadMarker::from(self);
                Retained::into_super(SolorTextPosition::new(self.ivars().end, mtm))
            }

            #[unsafe(method(isEmpty))]
            fn is_empty(&self) -> bool {
                self.ivars().start == self.ivars().end
            }
        }
    );

    impl SolorTextRange {
        pub(crate) fn new(start: usize, end: usize, mtm: MainThreadMarker) -> Retained<Self> {
            let (start, end) = if start <= end {
                (start, end)
            } else {
                (end, start)
            };
            let this = mtm.alloc::<Self>().set_ivars(RangeIvars { start, end });
            #[allow(unsafe_code)]
            // SAFETY: `UITextRange::init` initializes a fresh text range on the main thread.
            unsafe {
                msg_send![super(this), init]
            }
        }

        pub(crate) fn offsets(&self) -> (usize, usize) {
            (self.ivars().start, self.ivars().end)
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/ime.rs"]
mod tests;

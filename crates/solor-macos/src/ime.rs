use std::ops::Range;

/// The displayed prefix, marked text and suffix share AppKit's document coordinates.
pub(crate) struct Document<'a> {
    pub(crate) parts: [&'a str; 3],
    pub(crate) selection: Range<usize>,
}

impl Document<'_> {
    pub(crate) fn selected_range(&self) -> Range<usize> {
        let start = self.utf16_len(0..self.selection.start);
        start..start + self.utf16_len(self.selection.clone())
    }

    fn utf16_len(&self, mut bytes: Range<usize>) -> usize {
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

    pub(crate) fn marked_range(&self) -> Option<Range<usize>> {
        let [prefix, marked, _] = self.parts;
        if marked.is_empty() {
            return None;
        }
        let start = prefix.encode_utf16().count();
        Some(start..start + marked.encode_utf16().count())
    }

    pub(crate) fn substring(&self, range: Range<usize>) -> Option<(String, Range<usize>)> {
        if range.is_empty() {
            return None;
        }
        let mut units = 0;
        let mut actual_start = None;
        let mut result = String::new();
        for part in self.parts {
            for ch in part.chars() {
                let next = units + ch.len_utf16();
                if next > range.start {
                    actual_start.get_or_insert(units);
                    result.push(ch);
                }
                units = next;
                if units >= range.end {
                    break;
                }
            }
            if units >= range.end {
                break;
            }
        }
        Some((result, actual_start?..units))
    }
}

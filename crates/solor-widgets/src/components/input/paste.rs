use anyhow::Result;
use solor::text::StyledText;
use std::ops::Range;

/// Rebase source byte ranges after newline normalization and max-length truncation.
pub(super) fn fit(fragment: StyledText, text: String, multiline: bool) -> Result<StyledText> {
    if fragment.text() == text {
        return Ok(fragment);
    }
    let mut runs = fragment.runs().cloned().unwrap_or_default();
    let mut removed = Vec::new();
    let mut was_cr = false;
    for (i, ch) in fragment.text().char_indices() {
        if i - removed.len() >= text.len() {
            break;
        }
        if (!multiline && matches!(ch, '\r' | '\n')) || (multiline && was_cr && ch == '\n') {
            removed.push(i);
        }
        was_cr = ch == '\r';
    }
    let map = |pos| text.len().min(pos - removed.partition_point(|&i| i < pos));
    let rebase = |r: &mut Range<usize>| {
        *r = map(r.start)..map(r.end);
        r.start < r.end
    };
    runs.fonts.retain_mut(|r| rebase(&mut r.range));
    for layer in [
        &mut runs.foregrounds,
        &mut runs.backgrounds,
        &mut runs.underlines,
        &mut runs.strikethroughs,
    ] {
        layer.retain_mut(|r| rebase(&mut r.range));
    }
    StyledText::new(text, runs)
}

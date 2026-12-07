//! AppKit text queries use UTF-16 offsets in the composed document.
#[path = "../src/ime.rs"]
mod ime;

use ime::Document;

#[test]
fn long_multilingual_selection_is_document_relative() {
    let prefix = "中文🌍".repeat(600);
    let selected = "字".repeat(1600);
    let text = format!("{prefix}{selected}尾");
    let doc = Document {
        parts: [&text, "", ""],
        selection: prefix.len()..prefix.len() + selected.len(),
    };
    assert_eq!(doc.selected_range(), 2400..4000);
    assert_eq!(doc.substring(2400..4000), Some((selected, 2400..4000)));
    assert_eq!(doc.substring(4000..4010), Some(("尾".into(), 4000..4001)));
    assert_eq!(doc.substring(4010..4012), None);
    assert_eq!(doc.marked_range(), None);
}

#[test]
fn marked_text_and_selection_share_the_substring_coordinates() {
    let prefix = "中".repeat(1500);
    let doc = Document {
        parts: [&prefix, "🌍拼", "音"],
        selection: prefix.len() + "🌍".len()..prefix.len() + "🌍拼".len(),
    };
    assert_eq!(doc.selected_range(), 1502..1503);
    assert_eq!(doc.marked_range(), Some(1500..1503));
    assert_eq!(
        doc.substring(1499..1504),
        Some(("中🌍拼音".into(), 1499..1504))
    );
    assert_eq!(doc.substring(1501..1502), Some(("🌍".into(), 1500..1502)));
}

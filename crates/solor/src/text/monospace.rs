//! Skip fixed-pitch faces that cannot contribute glyphs to a CJK shaping run.
use std::cell::OnceCell;

use cosmic_text::{Attrs, Buffer, Family, fontdb::Database};
use read_fonts::{
    FontRef, TableProvider, collections::IntSet, tables::cmap::CmapIterLimits, types::GlyphId,
};
use unicode_bidi::{BidiDataSource, HardcodedBidiData};
use unicode_script::{Script, UnicodeScript};

#[derive(Default)]
pub(super) struct Coverage {
    index: OnceCell<Option<FontCoverage>>,
}

struct FontCoverage {
    fixed: IntSet<u32>,
    brackets: IntSet<u32>,
    ascii_weights: Vec<cosmic_text::Weight>,
}

impl FontCoverage {
    fn collect(db: &Database) -> Option<Self> {
        let mut fixed = IntSet::empty();
        let mut ascii_weights = Vec::new();
        let mut primary_has_ascii = true;
        let primary = db.family_name(&Family::Monospace);
        for face in db.faces() {
            let is_primary = face.families.iter().any(|(name, _)| name == primary);
            if !face.monospaced && !is_primary {
                continue;
            }
            db.with_face_data(face.id, |data, index| {
                let font = FontRef::from_index(data, index).ok()?;
                let (_, _, map) = font.cmap().ok()?.best_subtable()?;
                if face.monospaced {
                    fixed.extend(
                        map.iter_with_limits(CmapIterLimits::default())
                            .map(|(cp, _)| cp),
                    );
                }
                if is_primary {
                    primary_has_ascii &= (b'!'..=b'~').all(|cp| {
                        map.map_codepoint(u32::from(cp))
                            .is_some_and(|id| id != GlyphId::NOTDEF)
                    });
                    if !ascii_weights.contains(&face.weight) {
                        ascii_weights.push(face.weight);
                    }
                }
                Some(())
            })??;
        }
        // Either half of a pair may be used when shaping mirrored text.
        let brackets = fixed
            .iter()
            .filter_map(char::from_u32)
            .filter_map(bracket_pair)
            .collect();
        // All primary faces must cover printable ASCII, including mirrored punctuation.
        if !primary_has_ascii {
            ascii_weights.clear();
        }
        Some(Self {
            fixed,
            brackets,
            ascii_weights,
        })
    }

    fn can_skip(&self, word: &str, primary_has_ascii: bool) -> bool {
        word.chars().any(is_han_or_kana)
            && word.chars().all(|ch| {
                if ch.is_ascii() {
                    return primary_has_ascii && ch.is_ascii_graphic();
                }
                if self.fixed.contains(ch as u32) {
                    return false;
                }
                match ch.script() {
                    // Compatibility ideographs can shape through their unified equivalents.
                    Script::Han => {
                        !matches!(ch, '\u{f900}'..='\u{faff}' | '\u{2f800}'..='\u{2fa1f}')
                    }
                    // Voiced kana can shape through the base and a combining sound mark.
                    Script::Hiragana | Script::Katakana => {
                        !self.fixed.contains(0x3099) && !self.fixed.contains(0x309a)
                    }
                    Script::Common => {
                        bracket_pair(ch).is_some_and(|pair| !self.brackets.contains(pair))
                    }
                    _ => false,
                }
            })
    }
}

impl Coverage {
    pub(super) fn apply(&self, db: &Database, buffer: &mut Buffer, attrs: &Attrs<'_>) {
        for line in &mut buffer.lines {
            let text = line.text();
            if text.is_ascii() || !text.chars().any(is_han_or_kana) {
                continue;
            }
            let Some(index) = self.index.get_or_init(|| FontCoverage::collect(db)) else {
                return;
            };
            // Named and generic matching can diverge when the requested weight is absent.
            let primary_has_ascii = index.ascii_weights.contains(&attrs.weight);
            // Keep each shaping run intact, including characters supplied by its primary face.
            let named = attrs
                .clone()
                .family(Family::Name(db.family_name(&Family::Monospace)));
            let mut spans = None;
            let mut start = 0;
            for (end, _) in unicode_linebreak::linebreaks(text) {
                let word = text[start..end].trim_end_matches(char::is_whitespace);
                if index.can_skip(word, primary_has_ascii) {
                    spans
                        .get_or_insert_with(|| line.attrs_list().clone())
                        .add_span(start..start + word.len(), &named);
                }
                start = end;
            }
            if let Some(spans) = spans {
                line.set_attrs_list(spans);
            }
        }
    }
}

fn bracket_pair(ch: char) -> Option<u32> {
    HardcodedBidiData
        .bidi_matched_opening_bracket(ch)
        .map(|pair| pair.opening as u32)
}

fn is_han_or_kana(ch: char) -> bool {
    matches!(
        ch.script(),
        Script::Han | Script::Hiragana | Script::Katakana
    )
}

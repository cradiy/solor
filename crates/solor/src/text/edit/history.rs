use super::{TextFormat, TextInputState, TextRuns, TextSelection};
use std::{collections::VecDeque, sync::Arc};

#[derive(Debug)]
struct Snapshot {
    text: Arc<String>,
    runs: Option<Arc<TextRuns>>,
    selection: TextSelection,
    typing: Option<Box<TextFormat>>,
}

impl Snapshot {
    fn capture(editor: &TextInputState) -> Self {
        Self {
            text: editor.text.clone(),
            runs: editor.runs.clone(),
            selection: editor.selection,
            typing: editor.typing.clone(),
        }
    }

    fn bytes(&self) -> usize {
        let mut size = self.text.len();
        if let Some(r) = &self.runs {
            size += std::mem::size_of_val(r.fonts.as_slice());
            for layer in [
                &r.foregrounds,
                &r.backgrounds,
                &r.underlines,
                &r.strikethroughs,
            ] {
                size += std::mem::size_of_val(layer.as_slice());
            }
        }
        size
    }
}

#[derive(Debug, Default)]
pub(super) struct History {
    undo: VecDeque<Snapshot>,
    redo: Vec<Snapshot>,
    bytes: usize,
    group: Option<(Kind, TextSelection)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Insert,
    Delete,
    Separate,
}

impl History {
    fn push(&mut self, snapshot: Snapshot) {
        self.bytes += snapshot.bytes();
        self.undo.push_back(snapshot);
        while self.undo.len() > 1 && (self.undo.len() > 100 || self.bytes > 1024 * 1024) {
            self.bytes -= self.undo.pop_front().unwrap().bytes();
        }
    }
}

impl TextInputState {
    pub(super) fn end_typing(&mut self) {
        self.typing = None;
        if let Some(history) = &mut self.history {
            history.group = None;
        }
    }

    /// Enables undo and redo for committed edits and typing styles. Disabling drops the history.
    pub fn set_history_enabled(&mut self, enabled: bool) {
        if enabled {
            self.history.get_or_insert_with(Default::default);
        } else {
            self.history = None;
        }
    }

    /// Groups the supplied edits into a single undo step, separate from adjacent typing.
    pub fn edit_transaction<T>(&mut self, edit: impl FnOnce(&mut Self) -> T) -> T {
        self.track(Kind::Separate, edit)
    }

    pub(super) fn track<T>(&mut self, kind: Kind, edit: impl FnOnce(&mut Self) -> T) -> T {
        let Some(mut history) = self.history.take() else {
            return edit(self);
        };
        let revision = self.text_revision;
        let continues = kind != Kind::Separate
            && history.group == Some((kind, self.selection))
            && self.selection.range().is_empty();
        let before = (!continues).then(|| Snapshot::capture(self));
        let result = edit(self);
        if revision != self.text_revision
            || before.as_ref().is_some_and(|s| {
                let same_runs = match (&s.runs, &self.runs) {
                    (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a == b,
                    (None, None) => true,
                    _ => false,
                };
                !same_runs || s.typing != self.typing
            })
        {
            if let Some(before) = before {
                history.push(before);
            }
            history.redo.clear();
            history.group = Some((kind, self.selection));
        }
        self.history = Some(history);
        result
    }

    /// Restores the previous committed edit and its directed selection.
    pub fn undo(&mut self) -> bool {
        self.replay(false)
    }

    /// Reapplies the next undone edit and its directed selection.
    pub fn redo(&mut self) -> bool {
        self.replay(true)
    }

    fn replay(&mut self, forward: bool) -> bool {
        if self.preedit.is_some() {
            return false;
        }
        let Some(mut h) = self.history.take() else {
            return false;
        };
        let snapshot = if forward {
            h.redo.pop()
        } else {
            h.undo.pop_back()
        };
        let changed = snapshot.is_some();
        if let Some(s) = snapshot {
            let current = Snapshot::capture(self);
            if forward {
                h.push(current);
            } else {
                h.bytes -= s.bytes();
                h.redo.push(current);
            }
            self.runs = s.runs;
            if !Arc::ptr_eq(&self.text, &s.text) && self.text != s.text {
                self.text = s.text;
                self.text_revision = super::next_text_revision();
                self.rebuild_masked_text();
            }
            self.selection = s.selection;
            self.typing = s.typing;
            self.cancel_preedit();
            h.group = None;
        }
        self.history = Some(h);
        changed
    }
}

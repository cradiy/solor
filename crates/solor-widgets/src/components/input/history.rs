//! Coalesced undo and redo history for text input components.
use std::{collections::VecDeque, num::NonZeroU64};

use solor::text::{TextInputState, TextSelection};

const MAX_HISTORY_ENTRIES: usize = 100;
const MAX_HISTORY_BYTES: usize = 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HistorySnapshot {
    pub text: String,
    pub selection: TextSelection,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EditKind {
    Insert,
    Delete,
    Other,
}

#[derive(Debug, Default)]
pub(crate) struct InputHistory {
    undo: VecDeque<HistorySnapshot>,
    redo: Vec<HistorySnapshot>,
    total_bytes: usize,
    group: Option<(EditKind, NonZeroU64, TextSelection)>,
}

impl From<&TextInputState> for HistorySnapshot {
    fn from(state: &TextInputState) -> Self {
        Self {
            text: state.text().to_owned(),
            selection: state.selection(),
        }
    }
}

impl InputHistory {
    pub(crate) fn edit(
        &mut self,
        state: &mut TextInputState,
        kind: EditKind,
        coalesce: bool,
        edit: impl FnOnce(&mut TextInputState),
    ) -> bool {
        let revision = state.text_revision();
        let continues = coalesce && self.group == Some((kind, revision, state.selection()));
        let before = (!continues).then(|| HistorySnapshot::from(&*state));
        edit(state);
        if revision == state.text_revision() {
            return false;
        }
        self.redo.clear();
        if let Some(before) = before {
            self.push_undo(before);
        }
        self.group = coalesce.then(|| (kind, state.text_revision(), state.selection()));
        true
    }

    fn push_undo(&mut self, snapshot: HistorySnapshot) {
        self.total_bytes += snapshot.text.len();
        self.undo.push_back(snapshot);
        while self.undo.len() > MAX_HISTORY_ENTRIES
            || (self.total_bytes > MAX_HISTORY_BYTES && self.undo.len() > 1)
        {
            if let Some(evicted) = self.undo.pop_front() {
                self.total_bytes -= evicted.text.len();
            }
        }
    }

    pub(crate) fn undo(&mut self, current: &TextInputState) -> Option<HistorySnapshot> {
        let target = self.undo.pop_back()?;
        self.group = None;
        self.total_bytes -= target.text.len();
        self.redo.push(current.into());
        Some(target)
    }

    pub(crate) fn redo(&mut self, current: &TextInputState) -> Option<HistorySnapshot> {
        let target = self.redo.pop()?;
        self.group = None;
        self.push_undo(current.into());
        Some(target)
    }
}

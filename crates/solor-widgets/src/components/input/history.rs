//! Coalesced undo and redo history for text input components.
use std::collections::VecDeque;

use solor::text::TextSelection;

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

impl EditKind {
    pub(crate) fn coalesces_with(self, next: Self) -> bool {
        matches!(
            (self, next),
            (Self::Insert, Self::Insert) | (Self::Delete, Self::Delete)
        )
    }
}

#[derive(Debug, Default)]
pub(crate) struct InputHistory {
    undo: VecDeque<(HistorySnapshot, EditKind)>,
    redo: Vec<HistorySnapshot>,
    total_bytes: usize,
}

impl InputHistory {
    pub(crate) fn record_before_edit(
        &mut self,
        snapshot: HistorySnapshot,
        kind: EditKind,
        coalesce: bool,
    ) {
        self.redo.clear();

        if coalesce
            && kind != EditKind::Other
            && let Some((_, last_kind)) = self.undo.back()
            && last_kind.coalesces_with(kind)
        {
            return;
        }

        let entry_bytes = snapshot.text.len();
        self.total_bytes += entry_bytes;
        self.undo.push_back((snapshot, kind));

        while self.undo.len() > MAX_HISTORY_ENTRIES
            || (self.total_bytes > MAX_HISTORY_BYTES && self.undo.len() > 1)
        {
            if let Some((evicted, _)) = self.undo.pop_front() {
                self.total_bytes = self.total_bytes.saturating_sub(evicted.text.len());
            }
        }
    }

    pub(crate) fn undo(&mut self, current: HistorySnapshot) -> Option<HistorySnapshot> {
        let (target, _) = self.undo.pop_back()?;
        self.total_bytes = self.total_bytes.saturating_sub(target.text.len());
        self.redo.push(current);
        Some(target)
    }

    pub(crate) fn redo(&mut self, current: HistorySnapshot) -> Option<HistorySnapshot> {
        let target = self.redo.pop()?;
        self.total_bytes += current.text.len();
        self.undo.push_back((current, EditKind::Other));
        while self.undo.len() > MAX_HISTORY_ENTRIES
            || (self.total_bytes > MAX_HISTORY_BYTES && self.undo.len() > 1)
        {
            if let Some((evicted, _)) = self.undo.pop_front() {
                self.total_bytes = self.total_bytes.saturating_sub(evicted.text.len());
            }
        }
        Some(target)
    }
}

//! Interactive widget state flags and compound state selectors.
use std::{collections::BTreeSet, ops::BitAnd};

/// Interactive state flags matched against style-patch state rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum State {
    /// Pointer is hovering over the interactive control.
    Hovered,
    /// Control is actively pressed via pointer or keyboard activation key.
    Pressed,
    /// Control has keyboard focus and should present a focus-visible indicator.
    FocusVisible,
    /// Control is disabled and ignores user interaction.
    Disabled,
    /// Control is toggled or actively selected.
    Selected,
    /// Control represents a mixed/indeterminate selection state.
    Indeterminate,
    /// Control holds an invalid value or failed validation.
    Invalid,
}

/// Set of required [`State`] flags matched simultaneously against a control's live state.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct StateSelector(pub BTreeSet<State>);

impl StateSelector {
    /// Creates an empty state selector.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` if no state flags are present in this selector.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Returns `true` when every state required by `required` is active in `self`.
    pub fn contains(&self, required: &Self) -> bool {
        required.0.is_subset(&self.0)
    }
}

impl From<State> for StateSelector {
    fn from(value: State) -> Self {
        Self(BTreeSet::from([value]))
    }
}

impl BitAnd for State {
    type Output = StateSelector;

    fn bitand(self, rhs: Self) -> Self::Output {
        StateSelector(BTreeSet::from([self, rhs]))
    }
}

impl BitAnd<State> for StateSelector {
    type Output = Self;

    fn bitand(mut self, rhs: State) -> Self {
        self.0.insert(rhs);
        self
    }
}

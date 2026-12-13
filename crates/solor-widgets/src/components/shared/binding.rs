use solor::{
    Context, ReadContext, SharedString, Signal,
    keyboard::{Key, Shortcut},
    style::Property,
};

#[derive(Clone)]
enum SelectionSource {
    Fixed(Option<SharedString>),
    Signal(Signal<Option<SharedString>>),
    Property(Property<Option<SharedString>>),
    ValueSignal(Signal<SharedString>),
    ValueProperty(Property<SharedString>),
}

/// Reactive optional string selection passed to [`super::Segmented::new`] and [`super::Tabs::new`].
#[derive(Clone)]
pub struct SelectionValue(SelectionSource);

impl SelectionValue {
    pub(crate) fn read(&self, r: &ReadContext<'_>) -> anyhow::Result<Option<SharedString>> {
        match &self.0 {
            SelectionSource::Fixed(value) => Ok(value.clone()),
            SelectionSource::Signal(sig) => Ok(r.read(*sig)?.clone()),
            SelectionSource::Property(prop) => Ok(r.read_prop(prop)?),
            SelectionSource::ValueSignal(sig) => Ok(Some(r.read(*sig)?.clone())),
            SelectionSource::ValueProperty(prop) => Ok(Some(r.read_prop(prop)?)),
        }
    }

    pub(crate) fn read_in(&self, cx: &Context<'_>) -> anyhow::Result<Option<SharedString>> {
        match &self.0 {
            SelectionSource::Fixed(value) => Ok(value.clone()),
            SelectionSource::Signal(sig) => Ok(cx.read(*sig)?.clone()),
            SelectionSource::Property(prop) => prop.read_in(cx),
            SelectionSource::ValueSignal(sig) => Ok(Some(cx.read(*sig)?.clone())),
            SelectionSource::ValueProperty(prop) => prop.read_in(cx).map(Some),
        }
    }

    pub(crate) fn write(&self, value: Option<SharedString>, cx: &mut Context<'_>) {
        match &self.0 {
            SelectionSource::Signal(sig) => {
                let _ = cx.set(*sig, value);
            }
            SelectionSource::ValueSignal(sig) => {
                if let Some(v) = value {
                    let _ = cx.set(*sig, v);
                }
            }
            SelectionSource::Fixed(_)
            | SelectionSource::Property(_)
            | SelectionSource::ValueProperty(_) => {}
        }
    }
}

/// Reactive or read-only value binding supporting automatic two-way updates on [`Signal<T>`].
#[derive(Clone)]
pub enum ValueBinding<T: Clone + PartialEq + 'static> {
    /// Two-way bound signal automatically updated by user interaction before `on_change` fires.
    TwoWay(Signal<T>),
    /// Read-only reactive property or constant value (never mutated directly by the widget).
    ReadOnly(Property<T>),
}

impl<T: Clone + PartialEq + 'static> ValueBinding<T> {
    pub(crate) fn into_parts(self) -> (Property<T>, Option<Signal<T>>) {
        match self {
            Self::TwoWay(sig) => (Property::from_signal(sig, T::clone), Some(sig)),
            Self::ReadOnly(prop) => (prop, None),
        }
    }
}

/// Conversions into a [`ValueBinding<T>`] (`Signal<T>` binds two-way; `T` and `Property<T>` bind read-only).
pub trait IntoValueBinding<T: Clone + PartialEq + 'static> {
    /// Converts `self` into a value binding.
    fn into_value_binding(self) -> ValueBinding<T>;
}

impl<T: Clone + PartialEq + 'static> IntoValueBinding<T> for ValueBinding<T> {
    fn into_value_binding(self) -> ValueBinding<T> {
        self
    }
}

impl<T: Clone + PartialEq + 'static> IntoValueBinding<T> for Signal<T> {
    fn into_value_binding(self) -> ValueBinding<T> {
        ValueBinding::TwoWay(self)
    }
}

impl<T: Clone + PartialEq + 'static> IntoValueBinding<T> for Property<T> {
    fn into_value_binding(self) -> ValueBinding<T> {
        ValueBinding::ReadOnly(self)
    }
}

impl IntoValueBinding<bool> for bool {
    fn into_value_binding(self) -> ValueBinding<bool> {
        ValueBinding::ReadOnly(Property::from(self))
    }
}

impl IntoValueBinding<f64> for f64 {
    fn into_value_binding(self) -> ValueBinding<f64> {
        ValueBinding::ReadOnly(Property::from(self))
    }
}

/// Conversions into a reactive [`SelectionValue`].
pub trait IntoSelectionValue {
    /// Converts `self` into a reactive optional selection value.
    fn into_selection_value(self) -> SelectionValue;
}

impl IntoSelectionValue for SelectionValue {
    fn into_selection_value(self) -> SelectionValue {
        self
    }
}

impl IntoSelectionValue for Option<SharedString> {
    fn into_selection_value(self) -> SelectionValue {
        SelectionValue(SelectionSource::Fixed(self))
    }
}

impl IntoSelectionValue for Option<&'static str> {
    fn into_selection_value(self) -> SelectionValue {
        SelectionValue(SelectionSource::Fixed(self.map(SharedString::from)))
    }
}

impl IntoSelectionValue for Option<String> {
    fn into_selection_value(self) -> SelectionValue {
        SelectionValue(SelectionSource::Fixed(self.map(SharedString::from)))
    }
}

impl IntoSelectionValue for Signal<Option<SharedString>> {
    fn into_selection_value(self) -> SelectionValue {
        SelectionValue(SelectionSource::Signal(self))
    }
}

impl IntoSelectionValue for Property<Option<SharedString>> {
    fn into_selection_value(self) -> SelectionValue {
        SelectionValue(SelectionSource::Property(self))
    }
}

impl IntoSelectionValue for SharedString {
    fn into_selection_value(self) -> SelectionValue {
        SelectionValue(SelectionSource::Fixed(Some(self)))
    }
}

impl IntoSelectionValue for &str {
    fn into_selection_value(self) -> SelectionValue {
        SelectionValue(SelectionSource::Fixed(Some(SharedString::from(
            self.to_owned(),
        ))))
    }
}

impl IntoSelectionValue for String {
    fn into_selection_value(self) -> SelectionValue {
        SelectionValue(SelectionSource::Fixed(Some(SharedString::from(self))))
    }
}

impl IntoSelectionValue for Signal<SharedString> {
    fn into_selection_value(self) -> SelectionValue {
        SelectionValue(SelectionSource::ValueSignal(self))
    }
}

impl IntoSelectionValue for Property<SharedString> {
    fn into_selection_value(self) -> SelectionValue {
        SelectionValue(SelectionSource::ValueProperty(self))
    }
}

/// Standard keyboard shortcut context names attached to interactive widgets.
pub mod key_context {
    /// Context attached to modal [`crate::Dialog`] and [`crate::AlertDialog`] surfaces.
    pub const DIALOG: &str = "Dialog";
    /// Context attached to [`crate::Drawer`] surfaces.
    pub const DRAWER: &str = "Drawer";
    /// Context attached to [`crate::Popover`] panels.
    pub const POPOVER: &str = "Popover";
    /// Context attached to [`crate::DropdownMenu`] and [`crate::ContextMenu`] panels.
    pub const MENU: &str = "Menu";
    /// Context attached to [`crate::Select`] triggers and popups.
    pub const SELECT: &str = "Select";
    /// Context attached to single-line [`crate::TextInput`] editors.
    pub const TEXT_INPUT: &str = "TextInput";
    /// Context attached to multi-line [`crate::TextArea`] editors.
    pub const TEXT_AREA: &str = "TextArea";
    /// Context attached to [`crate::Tabs`] containers.
    pub const TABS: &str = "Tabs";
    /// Context attached to [`crate::TabStrip`] containers.
    pub const TAB_STRIP: &str = "TabStrip";
    /// Context attached to [`crate::CommandPalette`] surfaces.
    pub const COMMAND_PALETTE: &str = "CommandPalette";
    /// Context attached to [`crate::Combobox`] inputs and popups.
    pub const COMBOBOX: &str = "Combobox";
    /// Context attached to [`crate::TreeView`] hierarchical lists.
    pub const TREE_VIEW: &str = "TreeView";
    /// Context attached to [`crate::NumberInput`] numeric spin inputs.
    pub const NUMBER_INPUT: &str = "NumberInput";
    /// Context attached to [`crate::TagsInput`] multi-value tag editors.
    pub const TAGS_INPUT: &str = "TagsInput";
    /// Context attached to [`crate::Table`] virtualized data tables.
    pub const TABLE: &str = "Table";
}

/// Display-only keyboard shortcut hint accepting either static/reactive text or a platform-formatted [`Shortcut`].
#[derive(Clone, Debug)]
pub enum ShortcutHint {
    /// Explicit static or reactive hint text.
    Text(Property<SharedString>),
    /// Typed shortcut formatted dynamically using the active host modifier policy (`Cmd+` vs `Ctrl+`).
    Key(Shortcut),
}

impl ShortcutHint {
    /// Converts this hint into a display property, formatting [`Self::Key`] against the active modifier policy.
    pub(crate) fn to_property(&self) -> Property<SharedString> {
        match self {
            Self::Text(prop) => prop.clone(),
            Self::Key(shortcut) => SharedString::from(shortcut.to_string()).into(),
        }
    }
}

impl From<Shortcut> for ShortcutHint {
    fn from(shortcut: Shortcut) -> Self {
        Self::Key(shortcut)
    }
}

impl From<Key> for ShortcutHint {
    fn from(key: Key) -> Self {
        Self::Key(Shortcut::from(key))
    }
}

impl From<&'static str> for ShortcutHint {
    fn from(text: &'static str) -> Self {
        Self::Text(text.into())
    }
}

impl From<String> for ShortcutHint {
    fn from(text: String) -> Self {
        Self::Text(text.into())
    }
}

impl From<SharedString> for ShortcutHint {
    fn from(text: SharedString) -> Self {
        Self::Text(text.into())
    }
}

impl From<Signal<SharedString>> for ShortcutHint {
    fn from(signal: Signal<SharedString>) -> Self {
        Self::Text(signal.into())
    }
}

impl From<Property<SharedString>> for ShortcutHint {
    fn from(prop: Property<SharedString>) -> Self {
        Self::Text(prop)
    }
}

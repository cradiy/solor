//! Pill-adaptive [`SearchBar`] widget styled through the `"search_bar"` recipe.
//!
//! The bar is a [`TextInput`] resolved from the `"search_bar"` recipe instead of `"input"`, so
//! editing, IME composition, selection, clipboard, undo, focus handling, and the clear button
//! behave exactly like every other single-line field. The bar only contributes its shape, a
//! leading search icon, and an optional trailing slot. Neutral renders a 40px bordered field;
//! Material 3 renders a 56dp full-pill `surface_container_high` bar.
use std::rc::Rc;

use anyhow::Result;
use solor::{
    AnyElement, Context, FocusHandle, IntoElement, Render, SharedString, Signal, px,
    style::Property, text::TextInputState,
};

use super::TextInput;
use crate::{icon::WidgetIcons, theme::ThemeRuntime};

type ChangeCallback = Rc<dyn Fn(&str, &mut Context<'_>) -> Result<()>>;
type SlotBuilder = Rc<dyn Fn(&mut Context<'_>) -> AnyElement>;

/// Leading search icon size shared by both design packs.
const SEARCH_ICON_SIZE: f32 = 18.0;

/// Search bar widget adapting to the active design pack (`"search_bar"` recipe).
pub struct SearchBar {
    state: Signal<TextInputState>,
    placeholder: Property<SharedString>,
    disabled: Property<bool>,
    trailing: Option<SlotBuilder>,
    on_change: Option<ChangeCallback>,
    on_submit: Option<ChangeCallback>,
    focus_handle: Option<FocusHandle>,
    auto_focus: bool,
    icons: WidgetIcons,
    theme: Option<ThemeRuntime>,
}

impl SearchBar {
    /// Creates a search bar bound to `state`.
    pub fn new(state: Signal<TextInputState>) -> Self {
        Self {
            state,
            placeholder: Property::from(SharedString::from_static("Search")),
            disabled: Property::from(false),
            trailing: None,
            on_change: None,
            on_submit: None,
            focus_handle: None,
            auto_focus: false,
            icons: WidgetIcons::default(),
            theme: None,
        }
    }

    /// Sets the placeholder text displayed while the search query is empty.
    pub fn placeholder(mut self, text: impl Into<Property<SharedString>>) -> Self {
        self.placeholder = text.into();
        self
    }

    /// Disables editing and pointer interaction reactively.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Sets a trailing slot builder (for example an avatar or filter button).
    pub fn trailing<E: IntoElement>(
        mut self,
        slot: impl Fn(&mut Context<'_>) -> E + 'static,
    ) -> Self {
        self.trailing = Some(Rc::new(move |cx| slot(cx).into_element()));
        self
    }

    /// Registers a callback invoked whenever the search query changes.
    pub fn on_change(mut self, f: impl Fn(&str, &mut Context<'_>) -> Result<()> + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }

    /// Registers a callback invoked when the user presses Enter to submit the query.
    pub fn on_submit(mut self, f: impl Fn(&str, &mut Context<'_>) -> Result<()> + 'static) -> Self {
        self.on_submit = Some(Rc::new(f));
        self
    }

    /// Uses an externally owned focus handle so callers can focus the bar programmatically.
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    /// Requests keyboard focus when the bar mounts.
    pub fn auto_focus(mut self, enabled: bool) -> Self {
        self.auto_focus = enabled;
        self
    }

    /// Overrides the search and clear icons used by this bar.
    pub fn icons(mut self, icons: WidgetIcons) -> Self {
        self.icons = icons;
        self
    }

    /// Binds this search bar to an explicit [`ThemeRuntime`].
    pub fn theme(mut self, theme: ThemeRuntime) -> Self {
        self.theme = Some(theme);
        self
    }
}

impl Render for SearchBar {
    fn render(self, _cx: &mut Context<'_>) -> impl IntoElement {
        let mut input = TextInput::new(self.state)
            .recipe("search_bar")
            .search_icon_sized(px(SEARCH_ICON_SIZE))
            .clearable(true)
            .full_width(true)
            .placeholder(self.placeholder)
            .disabled(self.disabled)
            .auto_focus(self.auto_focus)
            .icons(self.icons);
        if let Some(handle) = self.focus_handle {
            input = input.focus_handle(handle);
        }
        if let Some(theme) = self.theme {
            input = input.theme(theme);
        }
        if let Some(cb) = self.on_change {
            input = input.on_change(move |value, cx| cb(value, cx));
        }
        if let Some(cb) = self.on_submit {
            input = input.on_submit(move |value, cx| cb(value, cx));
        }
        if let Some(slot) = self.trailing {
            input = input.trailing(move |cx| slot(cx));
        }
        input
    }
}

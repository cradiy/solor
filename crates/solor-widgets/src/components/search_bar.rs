//! Pill-adaptive [`SearchBar`] widget built on [`TextInput`] with the `"search_bar"` variant.
//!
//! Because `SearchBar` delegates directly to [`TextInput`], editing, IME composition, selection,
//! clipboard, undo, focus handling, and the clear button behave like every other single-line
//! field while inheriting the active [`crate::WidgetTheme`]'s `"search_bar"` variant and
//! supporting direct [`solor::Styled`] overrides, [`.style_with`](Self::style_with),
//! [`.style_with_cx`](Self::style_with_cx), and [`.decorate`](Self::decorate).
use std::rc::Rc;

use anyhow::Result;
use solor::{
    AnyElement, Context, Div, FocusHandle, IntoElement, ReadContext, Render, SharedString, Signal,
    StyleRefinement, Styled, px, style::Property, text::TextInputState,
};

use super::TextInput;
use crate::{
    appearance::{InputState, InputStyle, WidgetThemeRuntime},
    icon::WidgetIcons,
};

type ChangeCallback = Rc<dyn Fn(&str, &mut Context<'_>) -> Result<()>>;
type SlotBuilder = Rc<dyn Fn(&mut Context<'_>) -> AnyElement>;
type StyleCustomizer = Rc<dyn Fn(&mut InputStyle, InputState, &ReadContext<'_>) -> Result<()>>;
type SearchBarDecorator = Box<dyn FnOnce(Div, Signal<InputState>, &mut Context<'_>) -> Div>;

/// Leading search icon size shared across themes.
const SEARCH_ICON_SIZE: f32 = 18.0;

/// Search bar widget adapting to the active [`crate::WidgetTheme`] (`"search_bar"` variant).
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
    theme: Option<WidgetThemeRuntime>,
    user_style: Option<Box<StyleRefinement>>,
    style_customizer: Option<StyleCustomizer>,
    decorator: Option<SearchBarDecorator>,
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
            user_style: None,
            style_customizer: None,
            decorator: None,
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

    /// Binds this search bar to an explicit [`WidgetThemeRuntime`].
    pub fn theme(mut self, theme: WidgetThemeRuntime) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Customizes the resolved [`InputStyle`] per interaction state in pure Rust.
    pub fn style_with(mut self, customize: impl Fn(&mut InputStyle, InputState) + 'static) -> Self {
        self.style_customizer = Some(Rc::new(move |style, state, _| {
            customize(style, state);
            Ok(())
        }));
        self
    }

    /// Reactive variant of [`Self::style_with`] with access to [`ReadContext`].
    pub fn style_with_cx(
        mut self,
        customize: impl Fn(&mut InputStyle, InputState, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_customizer = Some(Rc::new(customize));
        self
    }

    /// Attaches a structural or custom-paint decorator to the rendered search bar frame.
    pub fn decorate(
        mut self,
        decorate: impl FnOnce(Div, Signal<InputState>, &mut Context<'_>) -> Div + 'static,
    ) -> Self {
        self.decorator = Some(Box::new(decorate));
        self
    }
}

impl Styled for SearchBar {
    fn style(&mut self) -> &mut StyleRefinement {
        self.user_style.get_or_insert_with(Default::default)
    }
}

impl Render for SearchBar {
    fn render(self, _cx: &mut Context<'_>) -> impl IntoElement {
        let mut input = TextInput::new(self.state)
            .variant("search_bar")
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
        if let Some(user_style) = self.user_style {
            input.style().refine(&user_style);
        }
        if let Some(custom) = self.style_customizer {
            input = input.style_with_cx(move |style, state, r| custom(style, state, r));
        }
        if let Some(decorate) = self.decorator {
            input = input.decorate(decorate);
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

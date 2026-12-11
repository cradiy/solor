//! Adornment and slot types for [`super::TextInput`] and [`super::TextArea`].
use std::rc::Rc;

use anyhow::Result;
use solor::{AnyElement, Context, Pixels, SharedString, style::Property};

use crate::icon::IconSource;

/// Shared slot closure used for custom `.leading(...)` and `.trailing(...)` elements.
pub type InputSlot = Rc<dyn Fn(&mut Context<'_>) -> AnyElement>;

pub(crate) type AdornmentPressCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;

/// Configured prefix or suffix adornment attached to [`super::TextInput`] or [`super::TextArea`].
#[derive(Clone)]
pub(crate) enum InputAdornment {
    Slot(InputSlot),
    Icon {
        icon: IconSource,
        size: Option<Pixels>,
    },
    /// Configured search icon (`WidgetIcons::search` or built-in), optionally sized.
    SearchIcon {
        size: Option<Pixels>,
    },
    Action {
        icon: IconSource,
        label: Property<SharedString>,
        on_click: AdornmentPressCallback,
    },
}

//! Themeable, highly customizable widgets for Solor.

pub mod appearance;
pub mod components;
pub mod icon;
pub mod interaction;
pub mod scrollbar;
pub mod style;

pub use appearance::*;
pub use components::*;
pub use icon::*;
pub use interaction::*;
pub use jiff;
pub use scrollbar::*;
pub use solor::{Checked, TextRangeFragment, TextSelectionHandle, TextSelectionSnapshot};
pub use style::*;

/// Convenient imports for building themed and customizable widgets.
pub mod prelude {
    pub use crate::appearance::*;
    pub use crate::components::*;
    pub use crate::icon::*;
    pub use crate::interaction::*;
    pub use crate::scrollbar::*;
    pub use crate::style::*;
    pub use solor::{Checked, TextRangeFragment, TextSelectionHandle, TextSelectionSnapshot};
}

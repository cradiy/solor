//! Single-line [`TextInput`] and resizable multiline [`TextArea`] widgets.

mod adornment;
mod field;
mod paste;
mod resize;

pub use adornment::InputSlot;
pub use field::{InputPart, InputValidation, TextArea, TextInput, TextInputMode};
pub use resize::{ResizeLimits, TextAreaResize};

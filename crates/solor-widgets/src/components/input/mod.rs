//! Single-line [`TextInput`] and resizable multiline [`TextArea`] widgets.

mod adornment;
mod field;
mod history;
mod resize;

pub use adornment::InputSlot;
pub use field::{InputPart, InputValidation, TextArea, TextInput, TextInputMode};
pub use resize::{ResizeLimits, TextAreaResize};

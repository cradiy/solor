//! Interactive styled UI components built on Solor primitives.

pub mod button;
pub mod checkbox;
pub mod input;
pub mod radio;
mod shared;
pub mod switch;

pub use button::{Button, ButtonPart};
pub use checkbox::{Checkbox, CheckboxPart, IntoCheckedProperty};
pub use input::{
    InputPart, InputSlot, InputValidation, ResizeLimits, TextArea, TextAreaResize, TextInput,
    TextInputMode,
};
pub use radio::{IntoRadioSelection, RadioGroup, RadioOption, RadioPart, RadioSelection};
pub use switch::{Switch, SwitchContent, SwitchPart};

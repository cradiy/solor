//! Interactive styled UI components built on Solor primitives.

pub mod button;
pub mod checkbox;
pub mod input;
pub mod menu;
pub mod progress;
pub mod radio;
pub mod segmented;
pub mod select;
mod shared;
pub mod slider;
pub mod switch;
pub mod tabs;

pub use button::{Button, ButtonPart};
pub use checkbox::{Checkbox, CheckboxPart, IntoCheckedProperty};
pub use input::{
    InputPart, InputSlot, InputValidation, ResizeLimits, TextArea, TextAreaResize, TextInput,
    TextInputMode,
};
pub use menu::{ContextMenu, DropdownMenu, MenuItem, MenuPart, MenuTrigger};
pub use progress::{IntoProgressValue, Progress, ProgressPart, ProgressShape, ProgressValue};
pub use radio::{IntoRadioSelection, RadioGroup, RadioOption, RadioPart, RadioSelection};
pub use segmented::{Segment, Segmented, SegmentedPart};
pub use select::{Select, SelectOption, SelectPart};
pub use shared::{IntoSelectionValue, SelectionValue};
pub use slider::{InvalidSliderRange, Slider, SliderPart, SliderRange};
pub use switch::{Switch, SwitchContent, SwitchPart};
pub use tabs::{Tab, Tabs, TabsPart};

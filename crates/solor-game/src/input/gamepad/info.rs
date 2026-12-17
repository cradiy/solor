use super::{GamepadButton, GamepadStick};
use gilrs::{Axis, Gamepad};
use solor::SharedString;

/// A suggested button legend for control prompts. Bindings always use physical positions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GamepadLayout {
    /// Position-based labels for controllers without a recognized legend.
    #[default]
    Generic,
    /// Xbox-style face buttons and triggers.
    Xbox,
    /// Nintendo Switch-style face buttons and triggers.
    Nintendo,
    /// PlayStation-style face buttons and triggers.
    PlayStation,
}

impl GamepadLayout {
    fn detect(vendor: Option<u16>, name: &str) -> Self {
        match vendor {
            Some(0x057e) => return Self::Nintendo,
            Some(0x054c) => return Self::PlayStation,
            Some(0x045e) => return Self::Xbox,
            _ => {}
        }
        let name = name.to_ascii_lowercase();
        let word = |token| {
            name.split(|c: char| !c.is_ascii_alphanumeric())
                .any(|part| part == token)
        };
        if name.contains("xbox") || name.contains("xinput") {
            Self::Xbox
        } else if word("switch") || name.contains("joy-con") {
            Self::Nintendo
        } else if ["playstation", "dualshock", "dualsense"]
            .iter()
            .any(|s| name.contains(s))
            || ["ps3", "ps4", "ps5"].into_iter().any(word)
        {
            Self::PlayStation
        } else {
            Self::Generic
        }
    }

    /// Conventional label for a physical button on this layout.
    pub fn label(self, button: GamepadButton) -> &'static str {
        use GamepadButton::*;
        let legend = |generic, xbox, nintendo, playstation| match self {
            Self::Generic => generic,
            Self::Xbox => xbox,
            Self::Nintendo => nintendo,
            Self::PlayStation => playstation,
        };
        match button {
            South => legend("South", "A", "B", "Cross"),
            East => legend("East", "B", "A", "Circle"),
            West => legend("West", "X", "Y", "Square"),
            North => legend("North", "Y", "X", "Triangle"),
            LeftTrigger => legend("Left bumper", "LB", "L", "L1"),
            RightTrigger => legend("Right bumper", "RB", "R", "R1"),
            LeftTrigger2 => legend("Left trigger", "LT", "ZL", "L2"),
            RightTrigger2 => legend("Right trigger", "RT", "ZR", "R2"),
            Select => legend("Select", "View", "−", "Share"),
            Start => legend("Start", "Menu", "+", "Options"),
            Mode => legend("Home", "Xbox", "Home", "PS"),
            LeftThumb => "L3",
            RightThumb => "R3",
            DPadUp => "D-pad up",
            DPadDown => "D-pad down",
            DPadLeft => "D-pad left",
            DPadRight => "D-pad right",
            C => "C",
            Z => "Z",
            Unknown => "Unknown",
        }
    }
}

/// Device identity and mapped controls reported by the input backend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GamepadInfo {
    /// Mapped device name or the system name when no mapping name is available.
    pub name: SharedString,
    /// USB vendor identifier, when reported.
    pub vendor_id: Option<u16>,
    /// Vendor-assigned product identifier, when reported.
    pub product_id: Option<u16>,
    /// Suggested legend inferred from the vendor and controller name.
    pub layout: GamepadLayout,
    buttons: u32,
    left_stick: bool,
    right_stick: bool,
}

const BUTTONS: [GamepadButton; 19] = {
    use GamepadButton::*;
    [
        South,
        East,
        West,
        North,
        LeftTrigger,
        RightTrigger,
        LeftTrigger2,
        RightTrigger2,
        Select,
        Start,
        Mode,
        LeftThumb,
        RightThumb,
        DPadUp,
        DPadDown,
        DPadLeft,
        DPadRight,
        C,
        Z,
    ]
};

impl GamepadInfo {
    pub(super) fn read(pad: &Gamepad<'_>) -> Self {
        Self::from_mapping(
            pad.name(),
            pad.vendor_id(),
            pad.product_id(),
            |button| pad.button_code(button).is_some(),
            |axis| pad.axis_code(axis).is_some(),
        )
    }

    pub(super) fn from_mapping(
        name: &str,
        vendor_id: Option<u16>,
        product_id: Option<u16>,
        button: impl Fn(GamepadButton) -> bool,
        axis: impl Fn(Axis) -> bool,
    ) -> Self {
        use GamepadButton::*;
        let mut buttons = 0;
        for (index, key) in BUTTONS.into_iter().enumerate() {
            let mapped = button(key)
                || match key {
                    DPadLeft | DPadRight => axis(Axis::DPadX),
                    DPadUp | DPadDown => axis(Axis::DPadY),
                    _ => false,
                };
            if mapped {
                buttons |= 1 << index;
            }
        }
        Self {
            name: name.into(),
            vendor_id,
            product_id,
            layout: GamepadLayout::detect(vendor_id, name),
            buttons,
            left_stick: axis(Axis::LeftStickX) && axis(Axis::LeftStickY),
            right_stick: axis(Axis::RightStickX) && axis(Axis::RightStickY),
        }
    }

    /// Whether the current mapping exposes this button, including a hat-based D-pad.
    pub fn has_button(&self, button: GamepadButton) -> bool {
        BUTTONS
            .iter()
            .position(|&b| b == button)
            .is_some_and(|index| self.buttons & (1 << index) != 0)
    }

    /// First mapped button in preference order, for prompts matching
    /// [`GameView::bind_first_available`](crate::GameView::bind_first_available).
    pub fn first_button(&self, buttons: &[GamepadButton]) -> Option<GamepadButton> {
        buttons
            .iter()
            .copied()
            .find(|&button| self.has_button(button))
    }

    /// First stick in preference order with both axes mapped.
    pub fn first_stick(&self, sticks: [GamepadStick; 2]) -> Option<GamepadStick> {
        sticks.into_iter().find(|&stick| self.has_stick(stick))
    }

    /// Whether both axes of this stick are mapped.
    pub fn has_stick(&self, stick: GamepadStick) -> bool {
        match stick {
            GamepadStick::Left => self.left_stick,
            GamepadStick::Right => self.right_stick,
        }
    }
}

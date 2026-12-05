use solor::{
    layout::Origin,
    pointer::{
        Modifiers, PointerButton, PointerId, PointerInput, PointerKind, PointerSample, ScrollDelta,
    },
};

// Touch IDs occupy the lower 32 bits.
pub(super) const CURSOR: PointerId = PointerId(u64::MAX);
const BUTTONS: [(i32, PointerButton); 5] = [
    (1, PointerButton::Primary),
    (2, PointerButton::Secondary),
    (4, PointerButton::Middle),
    (8, PointerButton::Other(8)),
    (16, PointerButton::Other(16)),
];

pub(super) enum Action {
    Move,
    Buttons(i32),
    Scroll(ScrollDelta),
    Leave,
    Cancel,
}

impl Action {
    pub(super) fn from_android(action: i32, buttons: i32, scroll: ScrollDelta) -> Option<Self> {
        // MotionEvent actionMasked values from the Android input API.
        match action {
            0 | 1 | 11 | 12 => Some(Self::Buttons(buttons)),
            2 | 7 | 9 => Some(Self::Move),
            3 => Some(Self::Cancel),
            8 => Some(Self::Scroll(scroll)),
            10 => Some(Self::Leave),
            _ => None,
        }
    }
}

#[derive(Default)]
pub(super) struct Mouse {
    device: Option<i32>,
    buttons: i32,
    hovered: bool,
}

impl Mouse {
    pub(super) fn hovered(&self) -> bool {
        self.hovered
    }

    pub(super) fn cancel(&mut self) -> Option<PointerInput> {
        let needs_cancel = self.hovered || self.buttons != 0;
        *self = Self::default();
        needs_cancel.then_some(PointerInput::Cancel(CURSOR))
    }

    pub(super) fn input(
        &mut self,
        device: i32,
        action: Action,
        position: Origin,
        modifiers: Modifiers,
        mut emit: impl FnMut(PointerInput) -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        match action {
            Action::Cancel | Action::Leave if self.device != Some(device) => return Ok(()),
            Action::Cancel => return self.cancel().map_or(Ok(()), emit),
            Action::Leave => {
                if std::mem::take(&mut self.hovered) {
                    emit(PointerInput::Leave(CURSOR))?;
                }
                return Ok(());
            }
            Action::Scroll(delta) if delta == ScrollDelta::default() => return Ok(()),
            _ => {}
        }

        if self.device != Some(device) {
            if let Some(event) = self.cancel() {
                emit(event)?;
            }
            self.device = Some(device);
        }
        let sample = PointerSample {
            id: CURSOR,
            kind: PointerKind::Mouse,
            position,
            modifiers,
        };
        match action {
            Action::Move => {
                self.hovered = true;
                emit(PointerInput::Move(sample))
            }
            Action::Scroll(delta) => {
                self.hovered = true;
                emit(PointerInput::Scroll(sample, delta))
            }
            Action::Buttons(buttons) => self.update_buttons(buttons, sample, emit),
            Action::Leave | Action::Cancel => Ok(()),
        }
    }

    fn update_buttons(
        &mut self,
        buttons: i32,
        sample: PointerSample,
        mut emit: impl FnMut(PointerInput) -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        // ACTION_DOWN/UP and ACTION_BUTTON_PRESS/RELEASE can repeat the same state.
        let buttons = buttons & 31;
        let previous = std::mem::replace(&mut self.buttons, buttons);
        if previous != buttons {
            self.hovered = true;
        }
        for (bit, button) in BUTTONS {
            if previous & !buttons & bit != 0 {
                emit(PointerInput::Up(sample, button))?;
            }
        }
        for (bit, button) in BUTTONS {
            if buttons & !previous & bit != 0 {
                emit(PointerInput::Down(sample, button))?;
            }
        }
        Ok(())
    }
}

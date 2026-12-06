use super::{Preedit, TextInputState};
use crate::{Context, Instance, Signal, Ui, ViewId, pointer::Handlers, state::Runtime};
use anyhow::Result;

/// Entry semantics exposed to platform input methods.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TextInputMode {
    /// A single line, with an action key instead of a line break.
    #[default]
    SingleLine,
    /// Multiple lines, allowing line breaks on Enter.
    Multiline,
    /// A secret password field that withholds surrounding text and defaults IME off.
    Password,
}

/// A keyboard layout hint for the platform's input method.
///
/// Solor accepts the same edits for every purpose. The system keyboard decides
/// which keys it provides.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TextInputPurpose {
    /// General text entry.
    #[default]
    Text,
    /// An email address.
    Email,
    /// A web address.
    Url,
    /// A telephone number.
    Phone,
    /// A numeric value.
    Number {
        /// Requests a decimal separator key.
        decimal: bool,
        /// Requests a sign key.
        signed: bool,
    },
}

/// An action offered by the focused editor to the system keyboard.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextInputAction {
    /// Completes editing the field.
    Done,
    /// Opens a destination using the entered text.
    Go,
    /// Searches for the entered text.
    Search,
    /// Sends the entered text.
    Send,
    /// Advances to a field selected by the application.
    Next,
    /// Returns to a field selected by the application.
    Previous,
}

type TextInputActionCallback = Box<dyn Fn(&mut Context<'_>) -> Result<()>>;

pub(crate) struct TextInputActionHandler {
    pub(crate) action: TextInputAction,
    pub(crate) callback: TextInputActionCallback,
}

#[derive(Clone)]
pub(crate) struct TextInputBinding {
    pub(crate) state: Signal<TextInputState>,
    pub(crate) purpose: TextInputPurpose,
    pub(crate) mode: TextInputMode,
    pub(crate) ime_enabled: crate::style::Property<bool>,
}

/// Text edits delivered by the host to a view's focused input.
#[derive(Debug)]
pub enum TextInputEvent {
    /// Replace the committed selection and end composition.
    Commit(String),
    /// Remove UTF-8 bytes on either side of the selection.
    DeleteSurrounding {
        /// Bytes preceding the selection.
        before: usize,
        /// Bytes following the selection.
        after: usize,
    },
    /// Update provisional text. Empty text cancels composition.
    Preedit(Preedit),
}

impl Instance {
    fn focused_text_input_handlers(&self) -> Option<&Handlers> {
        let handlers = self
            .bodies
            .get(&self.effective_focus()?)?
            .handlers
            .as_deref()?;
        handlers.text_input.as_ref()?;
        Some(handlers)
    }

    pub(crate) fn text_input_binding(&self) -> Option<&TextInputBinding> {
        self.focused_text_input_handlers()?.text_input.as_ref()
    }

    pub(crate) fn text_input_action(&self) -> Option<TextInputAction> {
        Some(
            self.focused_text_input_handlers()?
                .text_input_action
                .as_ref()?
                .action,
        )
    }

    pub(crate) fn text_input_signal(&self) -> Option<Signal<TextInputState>> {
        self.text_input_binding().map(|input| input.state)
    }

    pub(crate) fn cancel_focused_preedit(&self, state: &mut Runtime<()>) {
        if let Some(input) = self.text_input_signal()
            && state.read(input).is_ok_and(|s| s.preedit().is_some())
        {
            state
                .update_in_place(input, TextInputState::cancel_preedit)
                .expect("borrowed live text input");
        }
    }
}

impl Ui {
    pub(crate) fn edit_text_input(
        &mut self,
        view: ViewId,
        session: u64,
        edit: impl FnOnce(&mut TextInputState) -> Result<bool>,
    ) -> Result<bool> {
        let (instance, state) = self.instance_and_state(view)?;
        let Some(input) = instance.text_input_signal() else {
            return Ok(false);
        };
        if instance.focus_generation.get() != session {
            return Ok(false);
        }
        state.update_in_place(input, edit)?
    }

    /// Identifies the uninterrupted focus session of the view's current text editor.
    pub fn text_input_session(&self, view: ViewId) -> Result<Option<u64>> {
        let instance = self.instance(view)?;
        Ok(instance
            .text_input_signal()
            .map(|_| instance.focus_generation.get()))
    }

    /// Returns the focused editor's keyboard hint, if the view has one.
    pub fn text_input_purpose(&self, view: ViewId) -> Result<Option<TextInputPurpose>> {
        Ok(self
            .instance(view)?
            .text_input_binding()
            .map(|input| input.purpose))
    }

    /// Returns whether the focused editor requests multiline text entry.
    pub fn text_input_multiline(&self, view: ViewId) -> Result<bool> {
        Ok(self
            .instance(view)?
            .text_input_binding()
            .is_some_and(|input| input.mode == TextInputMode::Multiline))
    }

    /// Returns the focused editor's entry mode, if the view has a focused text field.
    pub fn text_input_mode(&self, view: ViewId) -> Result<Option<TextInputMode>> {
        Ok(self
            .instance(view)?
            .text_input_binding()
            .map(|input| input.mode))
    }

    /// Returns whether the focused editor currently allows input-method composition.
    pub fn text_input_ime_enabled(&self, view: ViewId) -> Result<bool> {
        let Some(binding) = self.instance(view)?.text_input_binding() else {
            return Ok(false);
        };
        let state = self.state.try_borrow()?;
        binding.ime_enabled.read(&state)
    }

    /// Returns the software keyboard action of the matching focus session.
    pub fn text_input_action(&self, view: ViewId, session: u64) -> Result<Option<TextInputAction>> {
        let instance = self.instance(view)?;
        if instance.focus_generation.get() != session {
            return Ok(None);
        }
        Ok(instance.text_input_action())
    }

    /// Borrows the current editing state for a synchronous host query.
    pub fn focused_text_input(&mut self, view: ViewId) -> Result<Option<&TextInputState>> {
        let (instance, state) = self.instance_and_state(view)?;
        Ok(instance
            .text_input_signal()
            .map(|s| state.read(s))
            .transpose()?)
    }

    /// Applies an edit to the focused input. Returns false when the view has no input target.
    pub fn dispatch_text_input(&mut self, view: ViewId, event: TextInputEvent) -> Result<bool> {
        let (instance, state) = self.instance_and_state(view)?;
        let Some(binding) = instance.text_input_binding() else {
            return Ok(false);
        };
        let input = binding.state;
        let mode = binding.mode;
        let ime_enabled = binding.ime_enabled.read(state)?;
        match event {
            TextInputEvent::DeleteSurrounding { before, after } => {
                if mode == TextInputMode::Password || !ime_enabled {
                    return Ok(false);
                }
                state.update_in_place(input, |s| s.delete_surrounding(before, after))??
            }
            TextInputEvent::Commit(text) => state.update_in_place(input, |s| s.commit(&text))?,
            TextInputEvent::Preedit(preedit) => {
                if !preedit.text.is_empty() && !ime_enabled {
                    return Ok(false);
                }
                if let Some(selection) = preedit.selection {
                    selection.validate(&preedit.text)?;
                }
                state.update_in_place(input, |s| s.replace_preedit(preedit))?;
            }
        }
        Ok(true)
    }
}

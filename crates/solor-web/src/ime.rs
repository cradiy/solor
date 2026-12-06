use super::{BrowserResult, Listener, State, dispatch};
use solor::{
    platform::{WindowEvent, WindowHandler},
    text::{CaretBounds, MAX_TEXT_BYTES, Preedit, TextInputEvent, TextInputPurpose, TextSelection},
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use wasm_bindgen::{JsCast, JsError, closure::Closure};
use web_sys::{
    CompositionEvent, DomRect, Event, FocusOptions, HtmlCanvasElement, HtmlElement,
    HtmlTextAreaElement, InputEvent,
};

pub(super) struct Ime {
    pub element: HtmlTextAreaElement,
    pub(super) session: Option<u64>,
    input_mode: &'static str,
    multiline: bool,
    composition: Option<u64>,
    anchor: Option<[f64; 3]>,
}

impl Ime {
    pub fn new(canvas: &HtmlCanvasElement) -> BrowserResult<Self> {
        let document = canvas
            .owner_document()
            .ok_or_else(|| JsError::new("canvas has no document for text input"))?;
        let element: HtmlTextAreaElement = document.create_element("textarea")?.dyn_into()?;
        element.set_tab_index(-1);
        element.set_spellcheck(false);
        element.set_attribute("autocomplete", "off")?;
        element.set_attribute("autocapitalize", "off")?;
        element.set_attribute("aria-label", "Text input")?;
        element.set_attribute(
            "style",
            "all: initial; position: fixed; top: 0; left: 0; width: 1px; height: 1px; opacity: 0; pointer-events: none; overflow: hidden;",
        )?;
        if canvas.parent_node().is_some() {
            canvas.after_with_node_1(element.as_ref())?;
        } else {
            document
                .body()
                .ok_or_else(|| JsError::new("document has no body for text input"))?
                .append_child(element.as_ref())?;
        }
        Ok(Self {
            element,
            session: None,
            input_mode: "text",
            multiline: false,
            composition: None,
            anchor: None,
        })
    }

    pub fn is_composing(&self) -> bool {
        self.composition.is_some()
    }

    fn position(&mut self, rect: &DomRect, caret: CaretBounds) -> BrowserResult<()> {
        let height = f64::from(caret.size.height).max(1.);
        let anchor = [
            rect.left() + f64::from(caret.origin.x),
            rect.top() + f64::from(caret.origin.y),
            height,
        ];
        if self.anchor != Some(anchor) {
            let [left, top, height] = anchor.map(|value| format!("{value}px"));
            let style = self.element.style();
            style.set_property("left", &left)?;
            style.set_property("top", &top)?;
            style.set_property("height", &height)?;
            style.set_property("font-size", &height)?;
            style.set_property("line-height", &height)?;
            self.anchor = Some(anchor);
        }
        Ok(())
    }
}

impl Drop for Ime {
    fn drop(&mut self) {
        self.element.remove();
    }
}

pub(super) struct FocusRequest {
    pub(super) reset: Option<HtmlCanvasElement>,
    pub(super) target: HtmlElement,
    pub(super) suppress: Option<Rc<Cell<bool>>>,
}

impl FocusRequest {
    pub fn apply(self) {
        let options = FocusOptions::new();
        options.set_prevent_scroll(true);
        if let Some(suppress) = &self.suppress {
            suppress.set(true);
        }
        // Synchronous DOM focus events may reenter the host. The dispatcher's
        // mutable view borrow has already been released.
        if let Some(canvas) = self.reset {
            let _ = canvas.focus_with_options(&options);
        }
        if let Err(error) = self.target.focus_with_options(&options) {
            web_sys::console::warn_1(&error);
        }
        if let Some(suppress) = self.suppress {
            suppress.set(false);
        }
    }
}

pub(super) fn listen(
    state: &Rc<RefCell<State>>,
    listeners: &mut Vec<Listener>,
) -> BrowserResult<()> {
    let element = state.borrow().ime.element.clone();
    for name in ["compositionstart", "compositionupdate", "compositionend"] {
        let state = Rc::downgrade(state);
        let callback = Closure::new(move |event: Event| {
            if let Some(event) = event.dyn_ref::<CompositionEvent>() {
                dispatch(&state, |state| state.composition(name, event));
            }
        });
        listeners.push(Listener::new(element.as_ref(), name, callback)?);
    }
    let input = Rc::downgrade(state);
    let callback = Closure::new(move |event: Event| {
        if let Some(event) = event.dyn_ref::<InputEvent>() {
            dispatch(&input, |state| state.dom_input(event));
        }
    });
    listeners.push(Listener::new(element.as_ref(), "input", callback)?);

    let scroll = Rc::downgrade(state);
    let callback = Closure::new(move |_: Event| {
        dispatch(&scroll, |state| {
            let rect = state.canvas.get_bounding_client_rect();
            state.a11y.position(&rect)?;
            if state.ime.session.is_some() {
                state.position_ime(&rect)?;
            }
            Ok(())
        });
    });
    listeners.push(Listener::new(
        state.borrow().window.as_ref(),
        "scroll",
        callback,
    )?);
    Ok(())
}

impl State {
    pub(super) fn sync_ime(&mut self) -> BrowserResult<Option<FocusRequest>> {
        let session = if self.keyboard_focused && self.mounted.text_input_ime_enabled() {
            self.mounted.text_input_session()
        } else {
            None
        };
        let previous = self.ime.session;
        if previous == session {
            return Ok(None);
        }
        let input_mode = match session
            .map(|_| self.mounted.text_input_purpose())
            .unwrap_or_default()
        {
            TextInputPurpose::Text => "text",
            TextInputPurpose::Email => "email",
            TextInputPurpose::Url => "url",
            TextInputPurpose::Phone => "tel",
            TextInputPurpose::Number { decimal: true, .. } => "decimal",
            TextInputPurpose::Number { .. } => "numeric",
        };
        let mode_changed = self.ime.input_mode != input_mode;
        if mode_changed {
            self.ime.element.set_attribute("inputmode", input_mode)?;
            self.ime.input_mode = input_mode;
        }
        let multiline = session.is_some() && self.mounted.text_input_multiline();
        let multiline_changed = self.ime.multiline != multiline;
        if multiline_changed {
            if multiline {
                self.ime.element.set_attribute("enterkeyhint", "enter")?;
            } else {
                self.ime.element.remove_attribute("enterkeyhint")?;
            }
            self.ime.multiline = multiline;
        }
        self.ime.session = session;
        let reset = self.ime.composition.take().is_some()
            || (previous.is_some() && (mode_changed || multiline_changed));
        self.ime.element.set_value("");
        Ok(if session.is_some() {
            Some(FocusRequest {
                reset: reset.then(|| self.canvas.clone()),
                target: self.ime.element.clone().into(),
                suppress: None,
            })
        } else if self.keyboard_focused
            && self.canvas.owner_document().is_some_and(|document| {
                document.active_element().as_ref() == Some(self.ime.element.as_ref())
            })
        {
            let a11y_target = self
                .a11y
                .focused_dom_target()
                .and_then(|el| el.dyn_into::<HtmlElement>().ok());
            let suppress = a11y_target
                .is_some()
                .then(|| self.a11y.focus_suppress_handle());
            let target = a11y_target.unwrap_or_else(|| self.canvas.clone().into());
            // An unconsumed Tab proceeds from the canvas in document tab order.
            Some(FocusRequest {
                reset: None,
                target,
                suppress,
            })
        } else {
            None
        })
    }

    pub(super) fn position_ime(&mut self, rect: &DomRect) -> BrowserResult<()> {
        if self.ime.session.is_some()
            && let Some(caret) = self.mounted.caret_bounds()
        {
            self.ime.position(rect, caret)?;
        }
        Ok(())
    }

    fn composition(&mut self, name: &str, event: &CompositionEvent) -> BrowserResult<()> {
        let Some(session) = self.mounted.text_input_session() else {
            return Ok(());
        };
        if self.ime.session != Some(session) {
            return Ok(());
        }
        match name {
            "compositionstart" => {
                self.ime.composition = Some(session);
                Ok(())
            }
            "compositionupdate" if self.ime.composition == Some(session) => {
                let text = event.data().unwrap_or_default();
                if self.edit_fits(&text) {
                    let selection = Some(TextSelection::caret(text.len()));
                    self.input_event(WindowEvent::TextInput(TextInputEvent::Preedit(Preedit {
                        text,
                        selection,
                    })))?;
                }
                Ok(())
            }
            "compositionend" if self.ime.composition == Some(session) => {
                self.ime.composition = None;
                self.ime.element.set_value("");
                let text = event.data().unwrap_or_default();
                let edit = if !text.is_empty() && self.edit_fits(&text) {
                    TextInputEvent::Commit(text)
                } else {
                    TextInputEvent::Preedit(Preedit {
                        text: String::new(),
                        selection: None,
                    })
                };
                self.input_event(WindowEvent::TextInput(edit))
            }
            _ => Ok(()),
        }
    }

    fn dom_input(&mut self, event: &InputEvent) -> BrowserResult<()> {
        if self.ime.is_composing() || event.is_composing() {
            return Ok(());
        }
        let text = match event.input_type().as_str() {
            "insertText" | "insertReplacementText" => {
                event.data().unwrap_or_else(|| self.ime.element.value())
            }
            "insertLineBreak" | "insertParagraph" if self.ime.multiline => "\n".into(),
            _ => String::new(),
        };
        self.ime.element.set_value("");
        if self.ime.session.is_some()
            && self.mounted.text_input_session() == self.ime.session
            && !text.is_empty()
            && self.edit_fits(&text)
        {
            self.input_event(WindowEvent::TextInput(TextInputEvent::Commit(text)))?;
        }
        Ok(())
    }

    fn edit_fits(&mut self, text: &str) -> bool {
        self.mounted
            .surrounding_text(MAX_TEXT_BYTES)
            .is_some_and(|surrounding| {
                let retained = surrounding.text().len() - surrounding.selection().range().len();
                text.len() <= MAX_TEXT_BYTES - retained
            })
    }
}

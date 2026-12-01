use super::{BrowserResult, Listener, State, dispatch, js_error};
use solor::{layout::Origin, platform::WindowEvent, px};
use solor_io::web::selected_file;
use std::{cell::RefCell, rc::Rc};
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::{DragEvent, Event, HtmlCanvasElement};

pub(super) fn listen(
    canvas: &HtmlCanvasElement,
    state: &Rc<RefCell<State>>,
    listeners: &mut Vec<Listener>,
) -> BrowserResult<()> {
    for name in ["dragenter", "dragover", "dragleave", "drop"] {
        let state = Rc::downgrade(state);
        let callback = Closure::new(move |event: Event| {
            if let Some(event) = event.dyn_ref::<DragEvent>() {
                dispatch(&state, |state| state.file_drag(name, event));
            }
        });
        listeners.push(Listener::new(canvas.as_ref(), name, callback)?);
    }
    Ok(())
}

impl State {
    pub(super) fn update_file_drop_hover(&mut self) -> BrowserResult<()> {
        let target = self
            .file_drag
            .and_then(|position| self.mounted.file_handle_drop_target(position));
        let previous = std::mem::replace(&mut self.file_drop_hover, target);
        if previous != target {
            for (target, hovered) in [(previous, false), (target, true)] {
                if let Some(target) = target {
                    self.input_event(WindowEvent::FileDropHover { target, hovered })?;
                }
            }
        }
        Ok(())
    }

    fn file_drag(&mut self, name: &str, event: &DragEvent) -> BrowserResult<()> {
        if name == "dragleave" {
            self.file_drag = None;
            return self.update_file_drop_hover();
        }
        let Some(transfer) = event.data_transfer() else {
            return Ok(());
        };
        if !transfer.types().iter().any(|kind| kind == "Files") {
            return Ok(());
        }
        // Keep dropping a file on the canvas from navigating away from the view.
        event.prevent_default();
        let rect = self.canvas.get_bounding_client_rect();
        let position = Origin {
            x: px((f64::from(event.client_x()) - rect.left()) as f32),
            y: px((f64::from(event.client_y()) - rect.top()) as f32),
        };
        if name != "drop" {
            self.file_drag = Some(position);
            self.update_file_drop_hover()?;
            transfer.set_drop_effect(if self.file_drop_hover.is_some() {
                "copy"
            } else {
                "none"
            });
            return Ok(());
        }
        let target = self.mounted.file_handle_drop_target(position);
        self.file_drag = None;
        self.update_file_drop_hover()?;
        if let Some(target) = target
            && let Some(files) = transfer.files()
        {
            let files: Vec<_> = (0..files.length())
                .filter_map(|index| files.get(index))
                .filter_map(|file| match selected_file(file) {
                    Ok(file) => Some(file),
                    Err(error) => {
                        web_sys::console::warn_1(&js_error(error));
                        None
                    }
                })
                .collect();
            if !files.is_empty() {
                self.mounted
                    .drop_file_handles(target, &files)
                    .map_err(js_error)?;
                self.schedule_redraw()?;
            }
        }
        Ok(())
    }
}

//! Native Linux AT-SPI2 bridge backed by [`accesskit_unix`].

use super::{WindowView, wake::EventWake};
use anyhow::Result;
use solor_accesskit::Translator;
use std::{
    sync::{Arc, Mutex},
    task::Wake,
};

#[cfg(test)]
const ROOT_NODE_ID: accesskit::NodeId = accesskit::NodeId(0);

#[derive(Default)]
struct PendingEvents {
    activated: bool,
    deactivated: bool,
    actions: Vec<accesskit::ActionRequest>,
}

struct ActivationBridge {
    pending: Arc<Mutex<PendingEvents>>,
    wake: Arc<EventWake>,
}

impl accesskit::ActivationHandler for ActivationBridge {
    fn request_initial_tree(&mut self) -> Option<accesskit::TreeUpdate> {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        pending.activated = true;
        pending.deactivated = false;
        drop(pending);
        self.wake.wake_by_ref();
        None
    }
}

struct ActionBridge {
    pending: Arc<Mutex<PendingEvents>>,
    wake: Arc<EventWake>,
}

impl accesskit::ActionHandler for ActionBridge {
    fn do_action(&mut self, request: accesskit::ActionRequest) {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        pending.actions.push(request);
        drop(pending);
        self.wake.wake_by_ref();
    }
}

struct DeactivationBridge {
    pending: Arc<Mutex<PendingEvents>>,
    wake: Arc<EventWake>,
}

impl accesskit::DeactivationHandler for DeactivationBridge {
    fn deactivate_accessibility(&mut self) {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        pending.deactivated = true;
        pending.activated = false;
        pending.actions.clear();
        drop(pending);
        self.wake.wake_by_ref();
    }
}

/// Manages one Wayland window's connection to [`accesskit_unix::Adapter`].
pub(super) struct AccessibilityBridge {
    adapter: Option<accesskit_unix::Adapter>,
    pending: Arc<Mutex<PendingEvents>>,
    translator: Translator,
    active: bool,
    focused: bool,
    #[cfg(test)]
    emitted: Vec<accesskit::TreeUpdate>,
}

impl AccessibilityBridge {
    pub(super) fn new(title: Option<String>, wake: Arc<EventWake>, connect_atspi: bool) -> Self {
        let pending = Arc::new(Mutex::new(PendingEvents::default()));
        let adapter = connect_atspi.then(|| {
            accesskit_unix::Adapter::new(
                ActivationBridge {
                    pending: Arc::clone(&pending),
                    wake: Arc::clone(&wake),
                },
                ActionBridge {
                    pending: Arc::clone(&pending),
                    wake: Arc::clone(&wake),
                },
                DeactivationBridge {
                    pending: Arc::clone(&pending),
                    wake,
                },
            )
        });
        Self {
            adapter,
            pending,
            translator: Translator::new(title),
            active: false,
            focused: false,
            #[cfg(test)]
            emitted: Vec::new(),
        }
    }

    pub(super) fn is_active(&self) -> bool {
        self.active
    }

    pub(super) fn set_window_focus(&mut self, focused: bool) {
        self.focused = focused;
        if let Some(adapter) = &mut self.adapter {
            adapter.update_window_focus_state(focused);
        }
    }

    fn emit_update(&mut self, update: accesskit::TreeUpdate) {
        #[cfg(test)]
        self.emitted.push(update.clone());
        if let Some(adapter) = &mut self.adapter {
            adapter.update_if_active(|| update);
        }
    }

    pub(super) fn sync(
        &mut self,
        view: &mut WindowView,
        scale_120: u32,
        title_update: Option<String>,
    ) -> Result<bool> {
        let scale = f64::from(scale_120.max(1)) / 120.0;
        let events = {
            let mut lock = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::take(&mut *lock)
        };
        let mut redraw = false;

        if events.deactivated {
            self.active = false;
            self.translator.clear();
            view.set_semantics_enabled(false)?;
        }

        let mut sent_initial = false;
        if let Some(title) = title_update
            && self.translator.set_title(Some(title))
            && self.active
            && !events.activated
            && let Some(update) = self.translator.build_root_title_update(scale)
        {
            self.emit_update(update);
        }

        if events.activated {
            self.active = true;
            if let Some(tree) = view.semantic_tree()? {
                let update = self.translator.build_initial(tree, scale);
                self.emit_update(update);
                if let Some(adapter) = &mut self.adapter {
                    adapter.update_window_focus_state(self.focused);
                }
                sent_initial = true;
            }
        }

        for request in events.actions {
            if let Some((target, action)) = self.translator.translate_action(&request)
                && view.dispatch_semantic_action(target, action)?
            {
                redraw = true;
            }
        }

        if self.active
            && !sent_initial
            && let Some(sem_update) = view.take_semantic_updates()?
        {
            let ak_update = self.translator.build_incremental(sem_update, scale);
            self.emit_update(ak_update);
        }

        Ok(redraw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wayland::wake::EventWake;
    use solor::{
        Checked, Role, SemanticAction, SemanticActionKind, SemanticHandle, SharedString, Styled,
        Ui, ViewFrame, component, div,
        layout::Size,
        platform::{Presentation, UiWindow, ViewRenderer},
        px,
        raster::{DeviceSize, RasterFrame, RasterScale, Rgba8},
        text,
        text::{TextInputState, TextSelection},
        uniform_list,
    };
    use std::cell::Cell;
    use std::rc::Rc;

    struct NullShmRenderer;

    impl ViewRenderer for NullShmRenderer {
        type Target = Rgba8;

        fn render(
            &mut self,
            _frame: ViewFrame,
            _size: Size,
            _scale: RasterScale,
            _reset: bool,
        ) -> Result<<Rgba8 as Presentation>::Frame<'_>> {
            Ok(RasterFrame {
                size: DeviceSize {
                    width: 1,
                    height: 1,
                },
                rgba: &[0, 0, 0, 0],
                damage: Default::default(),
                request_callback: false,
            })
        }
    }

    fn pump_frame(view: &mut WindowView, size: Size, scale_120: u32) -> Result<()> {
        let scale = RasterScale(f64::from(scale_120) / 120.0);
        match view {
            WindowView::Shm(handler, _) => {
                let _ = handler.frame(size, scale)?;
                handler.frame_submitted()?;
            }
            #[cfg(feature = "gpu")]
            WindowView::Gpu(..) => unreachable!(),
        }
        Ok(())
    }

    #[test]
    fn initial_tree_and_incremental_diff_translate_roles_bounds_relations_and_redaction()
    -> Result<()> {
        let mut ui = Ui::new();
        let label = ui.context().signal(SharedString::from_static("Volume"));
        let checked = ui.context().signal(Checked::Mixed);
        let value = ui.context().signal(42.0_f64);
        let secret = ui.context().signal(TextInputState::new("hunter2"));
        let show_panel = ui.context().signal(true);
        let label_handle = SemanticHandle::new();
        let panel_handle = SemanticHandle::new();

        let ui_window = UiWindow::with_renderer(
            ui,
            component(move |_| {
                div()
                    .size(px(200.0))
                    .child(
                        div()
                            .role(Role::Heading)
                            .level(2)
                            .track_semantics(label_handle)
                            .child(text(label)),
                    )
                    .child(
                        div()
                            .role(Role::Button)
                            .label("Action")
                            .controls(panel_handle)
                            .labelled_by(label_handle)
                            .focusable()
                            .on_click(move |cx| {
                                cx.set(checked, Checked::Checked)?;
                                cx.set(value, 75.0)
                            }),
                    )
                    .child(div().role(Role::CheckBox).checked(checked).focusable())
                    .child(
                        div()
                            .role(Role::Slider)
                            .numeric_value(value)
                            .value_range(0.0, 100.0)
                            .value_step(5.0)
                            .semantic_actions([SemanticActionKind::SetNumericValue])
                            .on_semantic_action(move |action, cx| {
                                if let SemanticAction::SetNumericValue(v) = action {
                                    cx.set(value, *v)?;
                                    Ok(true)
                                } else {
                                    Ok(false)
                                }
                            }),
                    )
                    .child(
                        uniform_list(3_usize, px(20.0), |idx| {
                            div().h(px(20.0)).child(text(format!("Item {idx}")))
                        })
                        .h(px(40.0))
                        .w(px(100.0)),
                    )
                    .child(
                        div()
                            .role(Role::PasswordInput)
                            .text_input(secret)
                            .child(text(secret)),
                    )
                    .child_when(show_panel, move || {
                        div().role(Role::TabPanel).track_semantics(panel_handle)
                    })
            }),
            NullShmRenderer,
        )?;
        let mut view = WindowView::Shm(Box::new(ui_window), None);
        pump_frame(
            &mut view,
            Size {
                width: px(200.0),
                height: px(200.0),
            },
            240,
        )?;

        let wake = EventWake::new()?;
        let mut bridge = AccessibilityBridge::new(Some("Demo App".into()), wake, false);
        bridge.pending.lock().unwrap().activated = true;
        bridge.sync(&mut view, 240, None)?;

        assert_eq!(bridge.emitted.len(), 1);
        let init = &bridge.emitted[0];
        assert_eq!(init.tree.as_ref().unwrap().root, ROOT_NODE_ID);

        let root_ak = init
            .nodes
            .iter()
            .find(|(id, _)| *id == ROOT_NODE_ID)
            .map(|(_, n)| n)
            .expect("root node");
        assert_eq!(root_ak.label(), Some("Demo App"));
        assert_eq!(
            root_ak.bounds(),
            Some(accesskit::Rect::new(0.0, 0.0, 400.0, 400.0))
        );

        let heading_ak = init
            .nodes
            .iter()
            .find(|(_, n)| n.role() == accesskit::Role::Heading)
            .map(|(id, n)| (*id, n))
            .expect("heading");
        assert_eq!(heading_ak.1.level(), Some(2));
        let heading_label_ak = init
            .nodes
            .iter()
            .find(|(_, n)| n.role() == accesskit::Role::Label && n.value() == Some("Volume"))
            .map(|(_, n)| n)
            .expect("heading child label mapped to AccessKit value");
        assert_eq!(heading_label_ak.label(), None);

        let button_ak = init
            .nodes
            .iter()
            .find(|(_, n)| n.role() == accesskit::Role::Button)
            .map(|(id, n)| (*id, n))
            .expect("button");
        assert_eq!(button_ak.1.labelled_by(), &[heading_ak.0]);
        assert_eq!(button_ak.1.controls().len(), 1);

        let checkbox_ak = init
            .nodes
            .iter()
            .find(|(_, n)| n.role() == accesskit::Role::CheckBox)
            .map(|(_, n)| n)
            .expect("checkbox");
        assert_eq!(checkbox_ak.toggled(), Some(accesskit::Toggled::Mixed));

        let pw_ak = init
            .nodes
            .iter()
            .find(|(_, n)| n.role() == accesskit::Role::PasswordInput)
            .map(|(_, n)| n)
            .expect("password");
        assert_eq!(pw_ak.value(), None);

        let list_ak = init
            .nodes
            .iter()
            .find(|(_, n)| n.role() == accesskit::Role::List)
            .map(|(_, n)| n)
            .expect("list");
        assert_eq!(list_ak.size_of_set(), Some(3));

        // Trigger button click via AccessKit ActionRequest -> incremental TreeUpdate reuses IDs.
        let panel_id = button_ak.1.controls()[0];
        let panel_sem_id = bridge.translator.node(panel_id).unwrap().id;
        bridge
            .pending
            .lock()
            .unwrap()
            .actions
            .push(accesskit::ActionRequest {
                action: accesskit::Action::Click,
                target_tree: accesskit::TreeId::ROOT,
                target_node: button_ak.0,
                data: None,
            });
        let redraw = bridge.sync(&mut view, 240, None)?;
        assert!(redraw);
        assert_eq!(bridge.emitted.len(), 2);
        let diff = &bridge.emitted[1];
        assert!(diff.tree.is_none());
        let updated_cb = diff
            .nodes
            .iter()
            .find(|(_, n)| n.role() == accesskit::Role::CheckBox)
            .map(|(_, n)| n)
            .expect("checkbox updated");
        assert_eq!(updated_cb.toggled(), Some(accesskit::Toggled::True));
        assert_eq!(bridge.translator.node(panel_id).unwrap().id, panel_sem_id);

        Ok(())
    }

    #[test]
    fn text_input_selection_and_text_runs_round_trip_through_accesskit() -> Result<()> {
        let mut ui = Ui::new();
        let input = ui.context().signal(TextInputState::new("café world"));
        let ui_window = UiWindow::with_renderer(
            ui,
            component(move |_| {
                div().size(px(240.0)).child(
                    div()
                        .w(px(240.0))
                        .h(px(60.0))
                        .text_input(input)
                        .child(text(input)),
                )
            }),
            NullShmRenderer,
        )?;
        let mut view = WindowView::Shm(Box::new(ui_window), None);
        pump_frame(
            &mut view,
            Size {
                width: px(240.0),
                height: px(60.0),
            },
            120,
        )?;

        let wake = EventWake::new()?;
        let mut bridge = AccessibilityBridge::new(None, wake, false);
        bridge.pending.lock().unwrap().activated = true;
        bridge.sync(&mut view, 120, None)?;

        let init = &bridge.emitted[0];
        let (run_ak_id, run_ak) = init
            .nodes
            .iter()
            .find(|(_, n)| n.role() == accesskit::Role::TextRun)
            .map(|(id, n)| (*id, n))
            .expect("TextRun node");
        assert_eq!(run_ak.value(), Some("café world"));
        assert_eq!(run_ak.character_lengths().len(), 10);
        assert_eq!(run_ak.word_starts(), &[0, 4, 5]);

        let (input_ak_id, input_ak) = init
            .nodes
            .iter()
            .find(|(_, n)| n.role() == accesskit::Role::TextInput)
            .map(|(id, n)| (*id, n))
            .expect("TextInput node");
        let sel = input_ak.text_selection().expect("initial selection");
        assert_eq!(sel.anchor.node, run_ak_id);
        assert_eq!(sel.focus.character_index, 10);

        // Select "café" (0..4 chars -> 0..5 UTF-8 bytes) via SetTextSelection targeting TextRun.
        bridge
            .pending
            .lock()
            .unwrap()
            .actions
            .push(accesskit::ActionRequest {
                action: accesskit::Action::SetTextSelection,
                target_tree: accesskit::TreeId::ROOT,
                target_node: run_ak_id,
                data: Some(accesskit::ActionData::SetTextSelection(
                    accesskit::TextSelection {
                        anchor: accesskit::TextPosition {
                            node: run_ak_id,
                            character_index: 0,
                        },
                        focus: accesskit::TextPosition {
                            node: run_ak_id,
                            character_index: 4,
                        },
                    },
                )),
            });
        assert!(bridge.sync(&mut view, 120, None)?);
        let updated = &bridge.emitted[1];
        let updated_input = updated
            .nodes
            .iter()
            .find(|(id, _)| *id == input_ak_id)
            .map(|(_, n)| n)
            .expect("TextInput re-emitted with updated selection");
        assert_eq!(
            updated_input.text_selection(),
            Some(&accesskit::TextSelection {
                anchor: accesskit::TextPosition {
                    node: run_ak_id,
                    character_index: 0,
                },
                focus: accesskit::TextPosition {
                    node: run_ak_id,
                    character_index: 4,
                },
            })
        );
        assert_eq!(
            bridge.translator.node(input_ak_id).unwrap().text_selection,
            Some(TextSelection { anchor: 0, head: 5 })
        );
        Ok(())
    }

    #[test]
    fn bridge_lazy_activation_action_dispatch_title_update_and_deactivation() -> Result<()> {
        let mut ui = Ui::new();
        let volume = ui.context().signal(10.0_f64);
        let clicks = Rc::new(Cell::new(0_usize));
        let click_counter = Rc::clone(&clicks);

        let ui_window = UiWindow::with_renderer(
            ui,
            component(move |_| {
                div()
                    .size(px(150.0))
                    .child(
                        div()
                            .role(Role::Button)
                            .label("Boost")
                            .focusable()
                            .on_click(move |_| {
                                click_counter.set(click_counter.get() + 1);
                                Ok(())
                            }),
                    )
                    .child(
                        div()
                            .role(Role::Slider)
                            .numeric_value(volume)
                            .value_range(0.0, 100.0)
                            .semantic_actions([SemanticActionKind::SetNumericValue])
                            .on_semantic_action(move |action, cx| {
                                if let SemanticAction::SetNumericValue(next) = action {
                                    cx.set(volume, *next)?;
                                    Ok(true)
                                } else {
                                    Ok(false)
                                }
                            }),
                    )
            }),
            NullShmRenderer,
        )?;
        let mut view = WindowView::Shm(Box::new(ui_window), None);
        pump_frame(
            &mut view,
            Size {
                width: px(150.0),
                height: px(150.0),
            },
            120,
        )?;

        let wake = EventWake::new()?;
        let mut bridge = AccessibilityBridge::new(Some("Initial Title".into()), wake, false);

        // Inactive bridge emits nothing and keeps UiWindow semantics disabled.
        assert!(!bridge.sync(&mut view, 120, None)?);
        assert!(!bridge.is_active());
        assert!(bridge.emitted.is_empty());
        assert!(view.take_semantic_updates()?.is_none());

        // Activate -> baseline TreeUpdate emitted.
        bridge.pending.lock().unwrap().activated = true;
        bridge.sync(&mut view, 120, None)?;
        assert!(bridge.is_active());
        assert_eq!(bridge.emitted.len(), 1);
        let init = &bridge.emitted[0];
        let btn_ak = init
            .nodes
            .iter()
            .find(|(_, n)| n.role() == accesskit::Role::Button)
            .map(|(id, _)| *id)
            .unwrap();
        let slider_ak = init
            .nodes
            .iter()
            .find(|(_, n)| n.role() == accesskit::Role::Slider)
            .map(|(id, _)| *id)
            .unwrap();

        // Incoming Click + SetNumericValue dispatch back into UiWindow.
        {
            let mut lock = bridge.pending.lock().unwrap();
            lock.actions.push(accesskit::ActionRequest {
                action: accesskit::Action::Click,
                target_tree: accesskit::TreeId::ROOT,
                target_node: btn_ak,
                data: None,
            });
            lock.actions.push(accesskit::ActionRequest {
                action: accesskit::Action::SetValue,
                target_tree: accesskit::TreeId::ROOT,
                target_node: slider_ak,
                data: Some(accesskit::ActionData::NumericValue(88.0)),
            });
        }
        assert!(bridge.sync(&mut view, 120, None)?);
        assert_eq!(clicks.get(), 1);
        let diff = bridge.emitted.last().unwrap();
        let updated_slider = diff
            .nodes
            .iter()
            .find(|(id, _)| *id == slider_ak)
            .map(|(_, n)| n)
            .unwrap();
        assert_eq!(updated_slider.numeric_value(), Some(88.0));

        // Title change emits root update.
        bridge.sync(&mut view, 120, Some("Renamed Window".into()))?;
        let title_update = bridge.emitted.last().unwrap();
        assert_eq!(title_update.nodes[0].0, ROOT_NODE_ID);
        assert_eq!(title_update.nodes[0].1.label(), Some("Renamed Window"));

        // Deactivate clears state and disables UiWindow semantics again.
        bridge.pending.lock().unwrap().deactivated = true;
        bridge.sync(&mut view, 120, None)?;
        assert!(!bridge.is_active());
        assert!(bridge.translator.node(ROOT_NODE_ID).is_none());
        assert!(view.take_semantic_updates()?.is_none());
        Ok(())
    }
}

//! System Back routing for mounted views.

use crate::{
    Context, Element, Instance, Node, NodeId, Ui, ViewId, state::Runtime, style::Property,
};
use anyhow::{Context as _, Result};

/// Screen edge where a system Back gesture began.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackEdge {
    /// Left edge of the display.
    Left,
    /// Right edge of the display.
    Right,
}

/// System navigation input. Only a commit should change navigation history.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BackEvent {
    /// Begin previewing the destination.
    Started {
        /// Absent for input without a screen edge.
        edge: Option<BackEdge>,
    },
    /// Update a preview. Progress can decrease as the finger moves back.
    Progress {
        /// Fraction of the gesture in the range 0 to 1.
        progress: f32,
    },
    /// Restore the current page.
    Cancelled,
    /// Navigate once. Buttons and hosts without previews send this event alone.
    Committed,
}

/// An active interactive Back preview, ending at commit or cancellation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BackGesture {
    /// Starting edge reported by the system, if any.
    pub edge: Option<BackEdge>,
    /// Fraction of the preview, from zero to one.
    pub progress: f32,
    /// Signed displacement from touch-down in logical pixels. System Back
    /// gestures can report progress without exposing a pointer position.
    pub offset: Option<crate::layout::Origin>,
}

#[derive(Clone, Copy)]
pub(crate) struct BackDrag {
    pub direction: [f32; 2],
    pub offset: crate::layout::Origin,
}

type Callback = Box<dyn Fn(BackEvent, Option<BackDrag>, bool, &mut Context<'_>) -> Result<()>>;

pub(crate) struct Handler {
    enabled: Property<bool>,
    pub(crate) swipe: Option<crate::PageDrag>,
    callback: Callback,
}

impl<E: Element> Node<E> {
    /// Handles system Back while visible, interactive and enabled. The most recently
    /// mounted enabled handler wins after overlays. Disable it at the navigation root
    /// to let the host perform its default Back action.
    pub fn on_back(
        self,
        enabled: impl Into<Property<bool>>,
        handler: impl Fn(BackEvent, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_back_with_swipe(enabled.into(), None, move |event, _, _, cx| {
            handler(event, cx)
        })
    }

    pub(crate) fn on_back_with_swipe(
        mut self,
        enabled: Property<bool>,
        swipe: Option<crate::PageDrag>,
        handler: impl Fn(BackEvent, Option<BackDrag>, bool, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.handlers.get_or_insert_with(Default::default).back = Some(Box::new(Handler {
            enabled,
            swipe,
            callback: Box::new(handler),
        }));
        self
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Host,
    Overlay(NodeId),
    Handler(NodeId),
    Blocked,
}

#[derive(Default)]
pub(super) struct Routing {
    pub(super) nodes: Vec<NodeId>,
    preview: Option<Target>,
}

impl Instance {
    pub(crate) fn can_swipe_back(&self, owner: NodeId, state: &Runtime<()>) -> Result<bool> {
        Ok(self.back.preview.is_none() && self.back_target(state)? == Target::Handler(owner))
    }

    fn back_target(&self, state: &Runtime<()>) -> Result<Target> {
        if let Some(overlay) = self.back_overlay() {
            return Ok(
                if overlay.dismiss_on_escape && overlay.on_dismiss.is_some() {
                    Target::Overlay(overlay.slot_node)
                } else {
                    Target::Blocked
                },
            );
        }
        for &id in self.back.nodes.iter().rev() {
            let body = &self.bodies[&id];
            if body.visible
                && !body.disabled
                && !body.back_inert
                && let Some(handler) = body.handlers.as_ref().and_then(|h| h.back.as_ref())
                && handler.enabled.read(state)?
            {
                return Ok(Target::Handler(id));
            }
        }
        Ok(Target::Host)
    }
}

impl Ui {
    /// Whether this view needs the host to intercept system Back.
    pub fn handles_back(&self, view: ViewId) -> Result<bool> {
        let instance = self
            .instances
            .get(&view)
            .context("view is no longer mounted")?;
        let state = self.state.try_borrow()?;
        Ok(instance.back.preview.is_some() || instance.back_target(&state)? != Target::Host)
    }

    /// Delivers a system Back event. A committed event returns false at the navigation root.
    pub fn dispatch_back(&mut self, view: ViewId, event: BackEvent) -> Result<bool> {
        if matches!(event, BackEvent::Started { .. } | BackEvent::Committed)
            && let Some(id) = self
                .instances
                .get_mut(&view)
                .and_then(|instance| instance.pointer.interrupt_back_swipe(event))
        {
            self.dispatch_pointer(view, crate::pointer::PointerInput::Cancel(id))?;
        }
        self.route_back(view, event, None)
    }

    pub(crate) fn route_back(
        &mut self,
        view: ViewId,
        event: BackEvent,
        drag: Option<BackDrag>,
    ) -> Result<bool> {
        self.flush()?;
        let instance = self
            .instances
            .get_mut(&view)
            .context("view is no longer mounted")?;
        let state = self.state.get_mut();
        let current = instance.back_target(state)?;
        let preview = &mut instance.back.preview;
        let finishes_preview =
            preview.is_some() && matches!(event, BackEvent::Committed | BackEvent::Cancelled);
        let captured = match event {
            BackEvent::Started { .. } => {
                *preview = Some(current);
                current
            }
            BackEvent::Progress { .. } => {
                let Some(owner) = *preview else {
                    return Ok(false);
                };
                owner
            }
            BackEvent::Cancelled => {
                let Some(owner) = preview.take() else {
                    return Ok(false);
                };
                owner
            }
            BackEvent::Committed => preview.take().unwrap_or(current),
        };
        // A gesture cannot transfer to an underlying page when its owner disappears.
        let event = if current != captured {
            if preview.is_some() {
                *preview = Some(Target::Blocked);
            }
            BackEvent::Cancelled
        } else {
            event
        };
        match captured {
            Target::Host => return Ok(current != captured),
            Target::Overlay(_) if event == BackEvent::Committed => {
                self.dismiss_top_overlay(view)?;
            }
            Target::Handler(id) => {
                if let Some(body) = instance.bodies.get_mut(&id)
                    && let Some(handler) = body.handlers.as_ref().and_then(|h| h.back.as_ref())
                {
                    let mut request = None;
                    (handler.callback)(
                        event,
                        drag,
                        finishes_preview,
                        &mut Context {
                            focus: Some(
                                instance
                                    .pointer
                                    .callback_focus(instance.focused, &mut request),
                            ),
                            tasks: &self.tasks,
                            engine: &self.engine,
                            state,
                            owned: Some(&mut body.owned),
                        },
                    )?;
                    instance.apply_focus_request(request, state, &self.engine, &self.tasks);
                }
            }
            _ => {}
        }
        self.flush()?;
        Ok(true)
    }
}

use crate::{Context, Element, Instance, Node, state::Runtime};
use anyhow::{Context as _, Result};
use std::{
    num::NonZeroU64,
    sync::atomic::{AtomicU64, Ordering},
};

/// Identifies a focus target without retaining its mounted element.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FocusHandle(NonZeroU64);

impl FocusHandle {
    /// Creates an independent handle for use with `track_focus`.
    pub fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .expect("focus handle IDs exhausted");
        Self(NonZeroU64::new(id).expect("focus handle IDs start at one"))
    }
}

impl Default for FocusHandle {
    fn default() -> Self {
        Self::new()
    }
}

impl<E: Element> Node<E> {
    /// Runs when this element receives keyboard focus, including when its window regains it.
    /// Multiple calls run in registration order.
    pub fn on_focus(mut self, handler: impl Fn(&mut Context<'_>) -> Result<()> + 'static) -> Self {
        let slot = &mut self.handlers.get_or_insert_with(Default::default).focus;
        *slot = match slot.take() {
            Some(prev) => Some(Box::new(move |cx| {
                prev(cx)?;
                handler(cx)
            })),
            None => Some(Box::new(handler)),
        };
        self
    }

    /// Runs when focus-visible status changes on this element (`true` on visible focus entry,
    /// `false` when blurred, clicked with pointer, or window loses keyboard focus).
    /// Multiple calls run in registration order.
    pub fn on_focus_visible(
        mut self,
        handler: impl Fn(bool, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        let slot = &mut self
            .handlers
            .get_or_insert_with(Default::default)
            .focus_visible;
        *slot = match slot.take() {
            Some(prev) => Some(Box::new(move |visible, cx| {
                prev(visible, cx)?;
                handler(visible, cx)
            })),
            None => Some(Box::new(handler)),
        };
        self
    }

    /// Runs when focus enters or leaves this element or any of its descendants.
    /// Multiple calls run in registration order.
    pub fn on_focus_within(
        mut self,
        handler: impl Fn(bool, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        let slot = &mut self
            .handlers
            .get_or_insert_with(Default::default)
            .focus_within;
        *slot = match slot.take() {
            Some(prev) => Some(Box::new(move |within, cx| {
                prev(within, cx)?;
                handler(within, cx)
            })),
            None => Some(Box::new(handler)),
        };
        self
    }

    /// Runs when focus-visible enters or leaves this element or any of its descendants.
    /// Multiple calls run in registration order.
    pub fn on_focus_within_visible(
        mut self,
        handler: impl Fn(bool, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        let slot = &mut self
            .handlers
            .get_or_insert_with(Default::default)
            .focus_within_visible;
        *slot = match slot.take() {
            Some(prev) => Some(Box::new(move |within, cx| {
                prev(within, cx)?;
                handler(within, cx)
            })),
            None => Some(Box::new(handler)),
        };
        self
    }

    /// Runs when keyboard focus leaves this element or its window.
    /// Multiple calls run in registration order.
    pub fn on_blur(mut self, handler: impl Fn(&mut Context<'_>) -> Result<()> + 'static) -> Self {
        let slot = &mut self.handlers.get_or_insert_with(Default::default).blur;
        *slot = match slot.take() {
            Some(prev) => Some(Box::new(move |cx| {
                prev(cx)?;
                handler(cx)
            })),
            None => Some(Box::new(handler)),
        };
        self
    }

    /// Associates this focusable element with a handle. A view can mount one target per handle.
    pub fn track_focus(mut self, handle: FocusHandle) -> Self {
        self.handlers
            .get_or_insert_with(Default::default)
            .focus_handle = Some(handle);
        self.focusable()
    }

    /// Returns the focus handle already attached to this element via [`Self::track_focus`], if any.
    pub fn focus_handle(&self) -> Option<FocusHandle> {
        self.handlers.as_deref().and_then(|h| h.focus_handle)
    }
}

pub(crate) struct CallbackFocus<'a> {
    pub(crate) request: &'a mut Option<FocusHandle>,
    pub(crate) target: Option<(crate::NodeId, &'a crate::pointer::PointerFrame)>,
}

impl Context<'_> {
    /// Returns the current focus target's border box in view-local logical pixels.
    /// Returns `None` outside a view callback or when the accepted frame has no box for that target.
    pub fn focused_bounds(&self) -> Option<crate::platform::SurfaceRect> {
        let (node, frame) = self.focus.as_ref()?.target?;
        frame.bounds(node)
    }

    /// Requests logical focus from a view callback. A mounted target enabled or
    /// revealed by the same update can receive focus when the bindings settle.
    pub fn focus(&mut self, handle: FocusHandle) -> Result<()> {
        *self
            .focus
            .as_mut()
            .context("focus requires a view callback")?
            .request = Some(handle);
        Ok(())
    }

    /// Moves the caret vertically by `delta_lines` visual lines in the shaped text field,
    /// returning the preserved horizontal coordinate if a target visual line existed.
    pub fn move_caret_vertical(
        &mut self,
        source: crate::Signal<crate::text::TextInputState>,
        delta_lines: isize,
        extend: bool,
        preferred_x: Option<f32>,
    ) -> Result<Option<f32>> {
        let Some((node, frame)) = self.focus.as_ref().and_then(|focus| focus.target) else {
            return Ok(None);
        };
        self.state.update_in_place(source, |input| {
            frame.move_text_input_vertical(node, source, input, delta_lines, extend, preferred_x)
        })?
    }
}

impl Instance {
    pub(super) fn focus_target(
        &mut self,
        handle: FocusHandle,
        state: &Runtime<()>,
    ) -> Option<crate::NodeId> {
        self.pending_focus_request = None;
        let id = *self.focus_targets.get(&handle)?;
        if self.bodies.get(&id)?.can_focus() {
            return Some(id);
        }
        if state.pending_count() > 0 {
            self.pending_focus_request = Some(id);
        }
        None
    }

    pub(crate) fn apply_focus_request(
        &mut self,
        request: Option<FocusHandle>,
        state: &mut Runtime<()>,
        engine: &crate::TextSystem,
        tasks: &crate::Tasks,
    ) -> bool {
        if let Some(id) = request.and_then(|handle| self.focus_target(handle, state)) {
            self.set_focus(Some(id), true, state, engine, tasks);
            return true;
        }
        false
    }
}

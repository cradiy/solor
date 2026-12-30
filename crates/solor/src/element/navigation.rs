use super::{AnyElement, Div, IntoElement, div};
use crate::{
    BackEdge, BackEvent, BackGesture, Context, Signal, SignalVec, SnapshotTransition,
    SnapshotTransitionSpec, Styled, snapshot_transition,
    style::{Display, Property},
};
use anyhow::Result;
use std::{cell::Cell, rc::Rc, time::Duration};

/// Finger direction required to start a Back drag. Once accepted, the page
/// follows the finger on both axes until release or cancellation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PageDrag {
    /// From left to right.
    #[default]
    Right,
    /// From right to left.
    Left,
    /// From bottom to top.
    Up,
    /// From top to bottom.
    Down,
    /// Either horizontal direction.
    Horizontal,
    /// Either vertical direction.
    Vertical,
    /// Any initial direction, including diagonals.
    Free,
}

/// The change being animated between two pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavigationAction {
    /// Open a new page.
    Push,
    /// Substitute the top page without increasing the depth.
    Replace,
    /// Reveal an earlier page. A predictive gesture supplies its starting edge.
    Pop {
        /// Absent for programmatic navigation and button presses.
        edge: Option<BackEdge>,
        /// Whether the transition starts under the finger before Back commits.
        interactive: bool,
    },
}

#[derive(Clone, Copy)]
struct Gesture {
    edge: Option<BackEdge>,
    duration: Duration,
    start: f32,
    preview_limit: f32,
}

struct Motion<R> {
    snapshot: SnapshotTransition,
    effect: Box<dyn Fn(NavigationAction) -> SnapshotTransitionSpec>,
    visible: Signal<Signal<R>>,
    block_back: Signal<bool>,
    gesture: Cell<Option<(Signal<R>, Gesture)>>,
}

/// A nonempty stack of routes. Each push owns a distinct page, even for equal routes.
pub struct NavigationStack<R> {
    pages: SignalVec<R>,
    drag_back: Option<PageDrag>,
    follow_left: bool,
    follow_right: bool,
    preview: Signal<Option<BackGesture>>,
    motion: Option<Signal<Rc<Motion<R>>>>,
}

impl<R> Copy for NavigationStack<R> {}
impl<R> Clone for NavigationStack<R> {
    fn clone(&self) -> Self {
        *self
    }
}

impl Context<'_> {
    /// Creates a stack in the current scope. Own it above the pages it controls.
    pub fn navigation_stack<R: 'static>(&mut self, root: R) -> NavigationStack<R> {
        NavigationStack {
            pages: self.signal_vec([root]),
            motion: None,
            drag_back: None,
            follow_left: true,
            follow_right: true,
            preview: self.signal(None),
        }
    }

    /// Creates a stack with a custom transition per navigation action. Mount a single
    /// host for this stack. A zero duration skips both capture and animation.
    pub fn navigation_stack_with_transition<R: 'static>(
        &mut self,
        root: R,
        effect: impl Fn(NavigationAction) -> SnapshotTransitionSpec + 'static,
    ) -> NavigationStack<R> {
        let mut stack = self.navigation_stack(root);
        let snapshot = SnapshotTransition::create(self, true);
        let visible = self.signal(stack.top(self).expect("new stack has a root"));
        let active = snapshot.active_signal();
        let order = stack.pages.order;
        // Keep destination-page `.on_back` handlers active during committed transitions
        // (`visible == top`), while blocking them during interactive Back preview / rollback
        // (`visible != top`) so the previewed page cannot hijack the stack's ongoing gesture.
        let block_back = self
            .derived(move |cx| {
                Ok(*cx.read(active)? && cx.read(order)?.last() != Some(cx.read(visible)?))
            })
            .expect("new stack signals live in scope");
        let motion = Motion {
            snapshot,
            effect: Box::new(effect),
            visible,
            block_back,
            gesture: Cell::new(None),
        };
        stack.motion = Some(self.signal(Rc::new(motion)));
        stack
    }
}

impl<R: 'static> NavigationStack<R> {
    fn top(self, cx: &Context<'_>) -> Result<Signal<R>> {
        let pages = self.pages.items(cx)?;
        Ok(pages[pages.len() - 1])
    }

    /// Borrows the active route, including changes made before the next layout.
    pub fn current<'a>(self, cx: &'a Context<'_>) -> Result<&'a R> {
        cx.read(self.top(cx)?)
    }

    /// The destination of a one-page Back action, if there is one.
    pub fn previous<'a>(self, cx: &'a Context<'_>) -> Result<Option<&'a R>> {
        let pages = self.pages.items(cx)?;
        pages
            .iter()
            .rev()
            .nth(1)
            .map(|&page| cx.read(page))
            .transpose()
    }

    /// Tracks the gesture while `current` and `previous` still identify the two pages.
    pub fn back_gesture(self) -> Signal<Option<BackGesture>> {
        self.preview
    }

    /// Whether Back can reveal a previous page.
    pub fn can_pop(self) -> Property<bool> {
        self.pages.order.map(|pages| pages.len() > 1)
    }

    /// Opens a new page, keeping earlier pages mounted.
    pub fn push(self, route: R, cx: &mut Context<'_>) -> Result<()> {
        self.pages.push(route, cx)?;
        self.animate(NavigationAction::Push, cx)
    }

    /// Replaces just the current page, including its local state.
    pub fn replace(self, route: R, cx: &mut Context<'_>) -> Result<()> {
        let len = self.pages.items(cx)?.len();
        self.pages.splice(len - 1..len, [route], cx)?;
        self.animate(NavigationAction::Replace, cx)
    }

    /// Returns to the previous page. At the root this does nothing.
    pub fn pop(self, cx: &mut Context<'_>) -> Result<()> {
        self.pop_from(None, cx)
    }

    fn pop_from(self, edge: Option<BackEdge>, cx: &mut Context<'_>) -> Result<()> {
        let len = self.pages.items(cx)?.len();
        if len > 1 {
            self.pages.remove(len - 1, cx)?;
            self.animate(
                NavigationAction::Pop {
                    edge,
                    interactive: false,
                },
                cx,
            )?;
        }
        Ok(())
    }

    /// Removes all pages above the root in one update.
    pub fn pop_to_root(self, cx: &mut Context<'_>) -> Result<()> {
        let len = self.pages.items(cx)?.len();
        if len > 1 {
            self.pages.splice(1..len, [], cx)?;
            self.animate(
                NavigationAction::Pop {
                    edge: None,
                    interactive: false,
                },
                cx,
            )?;
        }
        Ok(())
    }

    fn animate(self, action: NavigationAction, cx: &mut Context<'_>) -> Result<()> {
        cx.set(self.preview, None)?;
        let Some(handle) = self.motion else {
            return Ok(());
        };
        let motion = cx.read(handle)?.clone();
        motion.gesture.take();
        let top = self.top(cx)?;
        let visible = motion.visible;
        motion
            .snapshot
            .start(cx, (motion.effect)(action), move |cx| cx.set(visible, top))
    }

    fn back(
        self,
        event: BackEvent,
        drag: Option<crate::back::BackDrag>,
        finishes_preview: bool,
        cx: &mut Context<'_>,
    ) -> Result<()> {
        // A stack mutation ends the preview even if it later restores the same top page.
        if finishes_preview && cx.read(self.preview)?.is_none() {
            return Ok(());
        }
        let preview = match event {
            BackEvent::Started { edge } => Some(BackGesture {
                edge,
                progress: 0.,
                offset: drag.map(|_| crate::layout::Origin::default()),
            }),
            BackEvent::Progress { progress } => {
                let Some(mut gesture) = *cx.read(self.preview)? else {
                    return Ok(());
                };
                if !progress.is_finite() {
                    return Ok(());
                }
                gesture.progress = progress.clamp(0., 1.);
                gesture.offset = drag.map(|d| d.offset);
                Some(gesture)
            }
            BackEvent::Committed | BackEvent::Cancelled => None,
        };
        cx.set(self.preview, preview)?;
        if let Some(handle) = self.motion {
            let motion = cx.read(handle)?.clone();
            motion.back(self, event, drag.map(|d| d.direction), cx)
        } else if event == BackEvent::Committed {
            self.pop(cx)
        } else {
            Ok(())
        }
    }

    /// Both edges preview by default. Set `follow` to false to wait for commit.
    /// Both report progress through [`Self::back_gesture`] regardless of this setting.
    #[must_use]
    pub fn follow_back_gesture(mut self, edge: BackEdge, follow: bool) -> Self {
        match edge {
            BackEdge::Left => self.follow_left = follow,
            BackEdge::Right => self.follow_right = follow,
        }
        self
    }

    /// Enables one-finger Back drags. Scrollers keep their own axes and custom
    /// pans get first refusal. Use `.touch_pan_exclude(true)` to reserve a subtree.
    #[must_use]
    pub fn drag_back(mut self, start: PageDrag) -> Self {
        self.drag_back = Some(start);
        self
    }

    /// Builds each page once on attachment. The top page receives system Back.
    /// Give the host a viewport and use `.flex_1()` for content that fills it.
    pub fn host<E: IntoElement + 'static>(self, build: impl Fn(&R) -> E + 'static) -> Div {
        let Some(handle) = self.motion else {
            return self.content(None, build);
        };
        div()
            .items_stretch()
            .child(AnyElement(Box::new(move |target, cx, units| {
                let motion = cx.read(handle)?.clone();
                let snapshot = motion.snapshot.clone();
                anyhow::ensure!(
                    !snapshot.inner.mounted.get(),
                    "animated navigation host already mounted"
                );
                snapshot.cancel(cx)?;
                motion.gesture.take();
                cx.set(motion.visible, self.top(cx)?)?;
                let content = self
                    .content(Some(motion.visible), build)
                    .flex_1()
                    .inert_with_back_policy(snapshot.active_signal(), motion.block_back);
                let host = snapshot_transition(snapshot, content).on_back_with_swipe(
                    self.can_pop(),
                    self.drag_back,
                    move |event, drag, finishes_preview, cx| {
                        self.back(event, drag, finishes_preview, cx)
                    },
                );
                (host.into_element().0)(target, cx, units)
            })))
    }

    fn content<E: IntoElement + 'static>(
        self,
        visible: Option<Signal<Signal<R>>>,
        build: impl Fn(&R) -> E + 'static,
    ) -> Div {
        let build = Rc::new(build);
        div()
            .overflow_hidden()
            .keyed_children(self.pages, move |page| {
                let build = build.clone();
                let content = AnyElement(Box::new(move |target, cx, units| {
                    let child = build(cx.read(page)?).into_element();
                    (child.0)(target, cx, units)
                }));
                let shown = match visible {
                    Some(active) => active.map(move |id| *id == page),
                    None => self
                        .pages
                        .order
                        .map(move |pages| pages.last() == Some(&page)),
                };
                let mut slot =
                    div().w_full().h_full().items_stretch().display(
                        shown.map(|show| if show { Display::Block } else { Display::None }),
                    );
                if visible.is_none() {
                    slot = slot.on_back_with_swipe(
                        self.can_pop(),
                        self.drag_back,
                        move |event, drag, finishes_preview, cx| {
                            self.back(event, drag, finishes_preview, cx)
                        },
                    );
                }
                slot.child(content)
            })
    }
}

impl<R: 'static> Motion<R> {
    fn back(
        &self,
        stack: NavigationStack<R>,
        event: BackEvent,
        direction: Option<[f32; 2]>,
        cx: &mut Context<'_>,
    ) -> Result<()> {
        let pages = stack.pages.items(cx)?;
        let len = pages.len();
        let top = pages[len - 1];
        let visible = self.visible;
        match event {
            BackEvent::Started { edge } => {
                let mut gesture = Gesture {
                    edge,
                    duration: Duration::ZERO,
                    start: 0.,
                    preview_limit: 1.,
                };
                let follow = match edge {
                    Some(BackEdge::Left) => stack.follow_left,
                    Some(BackEdge::Right) => stack.follow_right,
                    None => direction.is_some(),
                };
                if follow && len > 1 {
                    let spec = (self.effect)(NavigationAction::Pop {
                        edge,
                        interactive: true,
                    });
                    gesture.duration = spec.duration;
                    gesture.preview_limit = spec.back_preview_limit;
                    if !gesture.duration.is_zero() {
                        let previous = pages[len - 2];
                        // During rollback the live subtree is still the destination.
                        // Recapturing it would put the same page on both sides.
                        if *cx.read(visible)? == previous && self.snapshot.is_active() {
                            gesture.start = self.snapshot.replay_interactive(cx, spec)?;
                        } else {
                            self.snapshot
                                .start_interactive(cx, spec, move |cx| cx.set(visible, previous))?;
                        }
                    }
                }
                self.gesture.set(Some((top, gesture)));
            }
            BackEvent::Progress { progress } => {
                if let Some((owner, gesture)) = self.gesture.get()
                    && owner == top
                    && !gesture.duration.is_zero()
                    && progress.is_finite()
                {
                    self.snapshot.set_drag_progress(
                        cx,
                        gesture.start
                            + progress.clamp(0., 1.) * (gesture.preview_limit - gesture.start),
                        direction,
                    )?;
                }
            }
            BackEvent::Committed | BackEvent::Cancelled => {
                let commit = event == BackEvent::Committed;
                let Some((owner, Gesture { edge, duration, .. })) = self.gesture.take() else {
                    return if commit { stack.pop(cx) } else { Ok(()) };
                };
                if top != owner {
                    return Ok(());
                }
                if duration.is_zero()
                    || !self.snapshot.is_active()
                    || self.snapshot.has_pending_capture()
                {
                    let had_pending = self.snapshot.has_pending_capture();
                    self.snapshot.discard_pending();
                    return if commit {
                        stack.pop_from(edge, cx)
                    } else if duration.is_zero() {
                        Ok(())
                    } else if !self.snapshot.is_active() {
                        cx.set(visible, top)
                    } else if had_pending {
                        // A pending capture never committed `visible = previous`, so leave
                        // any earlier transition undisturbed.
                        Ok(())
                    } else {
                        cx.set(visible, top)
                    };
                }
                let progress = *cx.read(self.snapshot.progress_signal())?;
                if commit {
                    stack.pages.remove(len - 1, cx)?;
                    self.snapshot.finish(cx, duration.mul_f32(1. - progress))?;
                } else {
                    self.snapshot
                        .revert(cx, duration.mul_f32(progress), move |cx| {
                            cx.set(visible, top)
                        })?;
                }
            }
        }
        Ok(())
    }
}

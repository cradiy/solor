//! Count, dot, or short status [`Badge`] with optional drag-to-dismiss elastic tether,
//! plus the [`Badged`] corner overlay wrapper.
mod motion;
mod paint;

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use anyhow::Result;
use solor::{
    AnyElement, Context, Div, Instant, IntoElement, Length, Pixels, ReadContext, SharedString,
    Signal, Styled, component, div,
    pointer::PointerId,
    px,
    semantics::Role,
    style::{Background, BorderStyle, Cursor, PointerEvents, Property, StyleRefinement, Transform},
    text,
};

use motion::{DragState, Vec2};

use crate::{
    appearance::{BadgeSpec, BadgeStyle, WidgetThemeRuntime, resolve_widget_theme},
    style::ControlSize,
};

type DismissCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;
type BadgeStyleFn = Rc<dyn Fn(&mut BadgeStyle)>;
type BadgeStyleCxFn = Rc<dyn Fn(&mut BadgeStyle, &ReadContext<'_>) -> Result<()>>;
type BadgeDecoratorFn = Rc<dyn Fn(Div, Signal<BadgeStyle>) -> Div>;

const DEFAULT_DISMISS_THRESHOLD: f32 = 72.0;

/// Content displayed inside a [`Badge`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BadgeContent {
    /// Numeric counter badge (formats values above `count_limit` as `"{limit}+"`).
    Count(u64),
    /// Compact circular status dot.
    Dot,
    /// Short single-line status label.
    Text(SharedString),
}

/// Anchor corner used by [`Badged`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BadgeCorner {
    /// Upper-left corner of the wrapped content.
    TopLeft,
    /// Upper-right corner of the wrapped content (default).
    #[default]
    TopRight,
    /// Lower-left corner of the wrapped content.
    BottomLeft,
    /// Lower-right corner of the wrapped content.
    BottomRight,
}

/// Formats `content` using `limit` and `show_zero`, returning `None` when hidden or `Dot`.
pub fn format_badge_content(
    content: &BadgeContent,
    limit: Option<u64>,
    show_zero: bool,
) -> Option<SharedString> {
    match content {
        BadgeContent::Count(value) => {
            if *value == 0 && !show_zero {
                None
            } else {
                Some(match limit {
                    Some(max) if *value > max => SharedString::from(format!("{max}+")),
                    _ => SharedString::from(value.to_string()),
                })
            }
        }
        BadgeContent::Text(text) => (!text.is_empty()).then(|| text.clone()),
        BadgeContent::Dot => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct MotionFrame {
    offset_x: f32,
    offset_y: f32,
    opacity: f32,
    dismissing: bool,
    active: bool,
    dismissed: bool,
}

impl Default for MotionFrame {
    fn default() -> Self {
        Self {
            offset_x: 0.0,
            offset_y: 0.0,
            opacity: 1.0,
            dismissing: false,
            active: false,
            dismissed: false,
        }
    }
}

struct HandleInner {
    epoch: Instant,
    drag: DragState,
    active_pointer: Option<PointerId>,
    hidden_epoch: u64,
    dismissed_epoch: Option<u64>,
    dragging_sig: Signal<bool>,
    dismissed_sig: Signal<bool>,
    frame_sig: Signal<MotionFrame>,
}

impl HandleInner {
    fn now(&self) -> Duration {
        self.epoch.elapsed()
    }

    fn sync_signals(&self, cx: &mut Context<'_>, now: Duration) -> Result<Option<u64>> {
        let visual = self.drag.visual(now);
        let completion = visual.completion;
        let dismissed = self.drag.is_dismissed();
        let dragging = self.drag.is_dragging();
        let frame = MotionFrame {
            offset_x: visual.offset.x,
            offset_y: visual.offset.y,
            opacity: visual.opacity,
            dismissing: visual.dismissing,
            active: visual.active,
            dismissed,
        };
        cx.set(self.dragging_sig, dragging)?;
        cx.set(self.dismissed_sig, dismissed)?;
        cx.set(self.frame_sig, frame)?;
        Ok(completion)
    }

    fn reset_for_hidden_content(&mut self) {
        self.hidden_epoch = self.hidden_epoch.wrapping_add(1);
        self.dismissed_epoch = None;
        self.active_pointer = None;
        self.drag.reset();
    }
}

/// Shared control handle for inspecting drag/dismiss state or programmatically resetting a [`Badge`].
#[derive(Clone)]
pub struct BadgeHandle {
    inner: Rc<RefCell<HandleInner>>,
}

impl BadgeHandle {
    /// Creates a new [`BadgeHandle`] bound to signals inside the current component scope.
    pub fn new(cx: &mut Context<'_>) -> Self {
        Self {
            inner: Rc::new(RefCell::new(HandleInner {
                epoch: Instant::now(),
                drag: DragState::default(),
                active_pointer: None,
                hidden_epoch: 0,
                dismissed_epoch: None,
                dragging_sig: cx.signal(false),
                dismissed_sig: cx.signal(false),
                frame_sig: cx.signal(MotionFrame::default()),
            })),
        }
    }

    /// Returns whether the attached [`Badge`] is currently dismissed.
    pub fn is_dismissed(&self, r: &ReadContext<'_>) -> Result<bool> {
        let dismissed = *r.read(self.dismissed_signal())?;
        let inner = self.inner.borrow();
        Ok(dismissed && inner.dismissed_epoch == Some(inner.hidden_epoch))
    }

    /// Returns whether the user is currently dragging the attached [`Badge`].
    pub fn is_dragging(&self, r: &ReadContext<'_>) -> Result<bool> {
        Ok(*r.read(self.dragging_signal())?)
    }

    /// Returns a reactive signal tracking whether the badge is dismissed.
    pub fn dismissed_signal(&self) -> Signal<bool> {
        self.inner.borrow().dismissed_sig
    }

    /// Returns a reactive signal tracking whether the badge is being dragged.
    pub fn dragging_signal(&self) -> Signal<bool> {
        self.inner.borrow().dragging_sig
    }

    /// Restores the badge at its anchor without changing its content or emitting `on_dismiss`.
    pub fn reset(&self, cx: &mut Context<'_>) -> Result<()> {
        let mut inner = self.inner.borrow_mut();
        inner.active_pointer = None;
        inner.dismissed_epoch = None;
        inner.drag.reset();
        let now = inner.now();
        inner.sync_signals(cx, now)?;
        Ok(())
    }
}

/// Conversions into a reactive or static [`Badge`] content source accepted by [`Badge::new`].
pub trait IntoBadgeContent {
    /// Converts `self` into a badge content source.
    fn into_badge_content(self) -> BadgeContentSource;
}

impl IntoBadgeContent for BadgeContent {
    fn into_badge_content(self) -> BadgeContentSource {
        BadgeContentSource::Fixed(self)
    }
}

impl IntoBadgeContent for Signal<BadgeContent> {
    fn into_badge_content(self) -> BadgeContentSource {
        BadgeContentSource::Signal(self)
    }
}

/// Conversions into a reactive or static count source accepted by [`Badge::count`].
pub trait IntoBadgeCount {
    /// Converts `self` into a badge content source representing a numeric count.
    fn into_badge_count(self) -> BadgeContentSource;
}

impl IntoBadgeCount for u64 {
    fn into_badge_count(self) -> BadgeContentSource {
        BadgeContentSource::FixedCount(self)
    }
}

impl IntoBadgeCount for usize {
    fn into_badge_count(self) -> BadgeContentSource {
        BadgeContentSource::FixedCount(self as u64)
    }
}

impl IntoBadgeCount for Signal<u64> {
    fn into_badge_count(self) -> BadgeContentSource {
        BadgeContentSource::SignalCountU64(self)
    }
}

impl IntoBadgeCount for Signal<usize> {
    fn into_badge_count(self) -> BadgeContentSource {
        BadgeContentSource::SignalCountUsize(self)
    }
}

impl IntoBadgeCount for Property<usize> {
    fn into_badge_count(self) -> BadgeContentSource {
        BadgeContentSource::PropertyCountUsize(self)
    }
}

#[derive(Clone)]
#[doc(hidden)]
pub enum BadgeContentSource {
    Fixed(BadgeContent),
    Signal(Signal<BadgeContent>),
    FixedCount(u64),
    SignalCountU64(Signal<u64>),
    SignalCountUsize(Signal<usize>),
    PropertyCountUsize(Property<usize>),
    Text(Property<SharedString>),
    Dot,
}

impl BadgeContentSource {
    fn read(&self, r: &ReadContext<'_>) -> Result<BadgeContent> {
        match self {
            Self::Fixed(content) => Ok(content.clone()),
            Self::Signal(sig) => Ok(r.read(*sig)?.clone()),
            Self::FixedCount(value) => Ok(BadgeContent::Count(*value)),
            Self::SignalCountU64(sig) => Ok(BadgeContent::Count(*r.read(*sig)?)),
            Self::SignalCountUsize(sig) => Ok(BadgeContent::Count(*r.read(*sig)? as u64)),
            Self::PropertyCountUsize(prop) => Ok(BadgeContent::Count(r.read_prop(prop)? as u64)),
            Self::Text(prop) => Ok(BadgeContent::Text(r.read_prop(prop)?)),
            Self::Dot => Ok(BadgeContent::Dot),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct PillVisual {
    style: BadgeStyle,
    is_dot: bool,
}

/// A count, dot, or short status label with optional drag-to-dismiss interaction.
pub struct Badge {
    content: BadgeContentSource,
    limit: Option<u64>,
    show_zero: bool,
    dismissible: bool,
    threshold: Pixels,
    animated: bool,
    on_dismiss: Option<DismissCallback>,
    handle: Option<BadgeHandle>,
    variant: Option<String>,
    size: ControlSize,
    accessible_label: Option<Property<SharedString>>,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_override: Option<BadgeStyleFn>,
    style_cx_override: Option<BadgeStyleCxFn>,
    decorator: Option<BadgeDecoratorFn>,
}

impl Badge {
    /// Creates a [`Badge`] displaying reactive or fixed [`BadgeContent`].
    pub fn new(content: impl IntoBadgeContent) -> Self {
        Self {
            content: content.into_badge_content(),
            limit: Some(99),
            show_zero: false,
            dismissible: false,
            threshold: px(DEFAULT_DISMISS_THRESHOLD),
            animated: true,
            on_dismiss: None,
            handle: None,
            variant: None,
            size: ControlSize::Md,
            accessible_label: None,
            theme: None,
            user_style: StyleRefinement::default(),
            style_override: None,
            style_cx_override: None,
            decorator: None,
        }
    }

    /// Creates a numeric counter [`Badge`].
    pub fn count(count: impl IntoBadgeCount) -> Self {
        Self {
            content: count.into_badge_count(),
            ..Self::new(BadgeContent::Dot)
        }
    }

    /// Creates a compact circular dot [`Badge`].
    pub fn dot() -> Self {
        Self {
            content: BadgeContentSource::Dot,
            ..Self::new(BadgeContent::Dot)
        }
    }

    /// Creates a short single-line text [`Badge`].
    pub fn text(label: impl Into<Property<SharedString>>) -> Self {
        Self {
            content: BadgeContentSource::Text(label.into()),
            ..Self::new(BadgeContent::Dot)
        }
    }

    /// Caps numeric counts above `limit` as `"{limit}+"`; `None` renders the full count (default `Some(99)`).
    pub fn count_limit(mut self, limit: Option<u64>) -> Self {
        self.limit = limit;
        self
    }

    /// Shows `Count(0)` badges when `true` (`false` by default).
    pub fn show_zero(mut self, show: bool) -> Self {
        self.show_zero = show;
        self
    }

    /// Enables drag-to-dismiss interaction with elastic tether and damped-spring snapback.
    pub fn dismissible(mut self, enabled: bool) -> Self {
        self.dismissible = enabled;
        self
    }

    /// Sets the drag distance threshold required to trigger dismissal (default `72px`).
    pub fn dismiss_threshold(mut self, threshold: Pixels) -> Self {
        let raw = threshold.get();
        self.threshold = if raw.is_finite() {
            px(raw.max(1.0))
        } else {
            px(DEFAULT_DISMISS_THRESHOLD)
        };
        self
    }

    /// Controls whether dismiss/snapback motion animates (`true` by default).
    pub fn animated(mut self, enabled: bool) -> Self {
        self.animated = enabled;
        self
    }

    /// Invoked after a drag-to-dismiss completes.
    pub fn on_dismiss(
        mut self,
        callback: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_dismiss = Some(Rc::new(callback));
        self
    }

    /// Attaches an external [`BadgeHandle`] for observing drag/dismiss state or calling [`BadgeHandle::reset`].
    pub fn handle(mut self, handle: BadgeHandle) -> Self {
        self.handle = Some(handle);
        self
    }

    /// Selects a named semantic variant (`"error"`, `"primary"`, `"accent"`, `"success"`, `"warning"`, `"info"`, `"neutral"`).
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        self.variant = Some(name.into());
        self
    }

    /// Selects a preset control size (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Sets an accessible label exposed on [`Role::Status`].
    pub fn label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Binds an explicit [`WidgetThemeRuntime`] instead of reading from context.
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Customizes the resolved [`BadgeStyle`] in pure Rust.
    pub fn style_with(mut self, f: impl Fn(&mut BadgeStyle) + 'static) -> Self {
        self.style_override = Some(Rc::new(f));
        self
    }

    /// Customizes the resolved [`BadgeStyle`] with reactive [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut BadgeStyle, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_cx_override = Some(Rc::new(f));
        self
    }

    /// Applies a structural or custom-paint decorator to the badge pill [`Div`].
    pub fn decorate(mut self, f: impl Fn(Div, Signal<BadgeStyle>) -> Div + 'static) -> Self {
        self.decorator = Some(Rc::new(f));
        self
    }
}

impl Styled for Badge {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl IntoElement for Badge {
    fn into_element(self) -> AnyElement {
        component(move |cx| {
            let theme_runtime = resolve_widget_theme(cx, self.theme);
            let variant = self.variant;
            let size = self.size;
            let custom_style = self.style_override;
            let custom_style_cx = self.style_cx_override;

            let visual = cx
                .derived(move |r| {
                    let spec = BadgeSpec {
                        variant: variant.as_deref(),
                        size,
                    };
                    let mut resolved = match theme_runtime {
                        Some(rt) => r.read(rt.state_signal())?.theme.badge_style(spec),
                        None => BadgeStyle::unstyled(spec),
                    };
                    if let Some(f) = &custom_style {
                        f(&mut resolved);
                    }
                    if let Some(f) = &custom_style_cx {
                        f(&mut resolved, r)?;
                    }
                    Ok(resolved)
                })
                .expect("badge visual");

            let animations_enabled = cx
                .derived(move |r| match theme_runtime {
                    Some(rt) => Ok(!r.read(rt.state_signal())?.reduced_motion),
                    None => Ok(true),
                })
                .expect("badge animations enabled");

            let handle = self.handle.unwrap_or_else(|| BadgeHandle::new(cx));
            let content_source = self.content;
            let limit = self.limit;
            let show_zero = self.show_zero;

            let content_sig = cx
                .derived(move |r| content_source.read(r))
                .expect("badge content");

            let content_visible = cx
                .derived(move |r| {
                    let content = r.read(content_sig)?;
                    Ok(match content {
                        BadgeContent::Count(value) => *value != 0 || show_zero,
                        BadgeContent::Text(text) => !text.is_empty(),
                        BadgeContent::Dot => true,
                    })
                })
                .expect("badge content visibility");

            let is_dot = cx
                .derived(move |r| Ok(*r.read(content_sig)? == BadgeContent::Dot))
                .expect("badge is_dot");

            let label_sig = cx
                .derived(move |r| {
                    let content = r.read(content_sig)?;
                    Ok(format_badge_content(content, limit, show_zero).unwrap_or_default())
                })
                .expect("badge label");

            let has_text = cx
                .derived(move |r| {
                    let content = r.read(content_sig)?;
                    Ok(format_badge_content(content, limit, show_zero).is_some())
                })
                .expect("badge has_text");

            let pill_visual = cx
                .derived(move |r| {
                    Ok(PillVisual {
                        style: r.read(visual)?.clone(),
                        is_dot: *r.read(is_dot)?,
                    })
                })
                .expect("badge pill visual");

            // Reset drag/dismiss state whenever content becomes hidden (e.g. count hits 0).
            let _content_sub = cx
                .subscribe(content_visible, {
                    let handle = handle.clone();
                    let was_visible = Rc::new(Cell::new(true));
                    move |&visible| {
                        if !visible && was_visible.get() {
                            handle.inner.borrow_mut().reset_for_hidden_content();
                        }
                        was_visible.set(visible);
                    }
                })
                .expect("badge content subscription");

            let frame_sig = handle.inner.borrow().frame_sig;
            let dragging_sig = handle.dragging_signal();
            let dismissed_sig = handle.dismissed_signal();
            let is_visible = cx
                .derived({
                    let handle = handle.clone();
                    move |r| {
                        let visible = *r.read(content_visible)?;
                        if !visible {
                            return Ok(false);
                        }
                        let dismissed = *r.read(dismissed_sig)?;
                        let inner = handle.inner.borrow();
                        let dismissed_now =
                            dismissed && inner.dismissed_epoch == Some(inner.hidden_epoch);
                        Ok(!dismissed_now)
                    }
                })
                .expect("badge visibility");
            let effective_frame = cx
                .derived({
                    let handle = handle.clone();
                    move |r| {
                        let _ = r.read(content_visible)?;
                        let frame = *r.read(frame_sig)?;
                        let inner = handle.inner.borrow();
                        if inner.dismissed_epoch.is_none() && frame.dismissed {
                            Ok(MotionFrame::default())
                        } else {
                            Ok(frame)
                        }
                    }
                })
                .expect("badge effective frame");
            let motion_active = cx
                .derived(move |r| Ok(r.read(effective_frame)?.active))
                .expect("badge motion active");

            let threshold = self.threshold.get();
            let animated = self.animated;
            let dismissible = self.dismissible;
            let on_dismiss = self.on_dismiss;
            let a11y_label = self.accessible_label;
            let user_style = self.user_style;
            let decorator = self.decorator;

            let finish_if_needed = {
                let handle = handle.clone();
                let on_dismiss = on_dismiss.clone();
                Rc::new(move |id: u64, cx: &mut Context<'_>| -> Result<()> {
                    let dismissed = {
                        let mut inner = handle.inner.borrow_mut();
                        let dismissed = inner.drag.finish(id);
                        if dismissed {
                            inner.dismissed_epoch = Some(inner.hidden_epoch);
                        }
                        let now = inner.now();
                        inner.sync_signals(cx, now)?;
                        dismissed
                    };
                    if dismissed && let Some(cb) = &on_dismiss {
                        cb(cx)?;
                    }
                    Ok(())
                })
            };

            let has_backdrop = cx
                .derived(move |r| Ok(r.read(visual)?.backdrop.is_some()))
                .expect("badge backdrop visibility");

            let build_body = {
                let handle = handle.clone();
                let finish_if_needed = Rc::clone(&finish_if_needed);
                move || {
                    let mut pill = div()
                        .relative()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .flex_shrink(0.0)
                        .bind_base_style(pill_visual, true, |pv, s| {
                            let v = &pv.style;
                            let s = s
                                .rounded(v.radius)
                                .bg(Background::Fixed(v.bg.clone()))
                                .border(v.border_width)
                                .border_style(if v.border_width.get() > 0.0 {
                                    v.border_style
                                } else {
                                    BorderStyle::None
                                })
                                .border_fill(v.border_fill.clone())
                                .shadow(Rc::clone(&v.shadows));
                            if pv.is_dot {
                                s.w(v.dot_size).min_w(v.dot_size).h(v.dot_size).px(px(0.0))
                            } else {
                                s.w(Length::Auto)
                                    .min_w(v.min_width)
                                    .h(v.height)
                                    .px(v.padding_x)
                            }
                        })
                        .role(Role::Status)
                        .child_when(has_backdrop, move || {
                            div()
                                .absolute()
                                .inset(px(0.0))
                                .pointer_events(PointerEvents::None)
                                .paint(move |paint_cx| {
                                    let style = paint_cx.read(visual)?;
                                    if let Some(backdrop) = &style.backdrop {
                                        backdrop.paint(paint_cx)?;
                                    }
                                    Ok(())
                                })
                        });

                    if let Some(a11y) = a11y_label.clone() {
                        pill = pill.label(a11y);
                    }

                    let text_user_style = user_style.clone();
                    pill = pill.child_when(has_text, move || {
                        let mut lbl = text(label_sig).whitespace_nowrap().bind_base_style(
                            visual,
                            true,
                            |v, s| {
                                s.text_size(v.font_size)
                                    .font_weight(v.font_weight)
                                    .text_color(v.label_color)
                            },
                        );
                        lbl.style().refine_text(&text_user_style);
                        lbl
                    });

                    if dismissible {
                        let cursor_prop = Property::from_signal(dragging_sig, |&dragging| {
                            if dragging {
                                Cursor::Grabbing
                            } else {
                                Cursor::Grab
                            }
                        });
                        let down_handle = handle.clone();
                        let move_handle = handle.clone();
                        let up_handle = handle.clone();
                        let cancel_handle = handle.clone();
                        let up_finish = Rc::clone(&finish_if_needed);
                        let cancel_finish = Rc::clone(&finish_if_needed);

                        pill = pill
                            .cursor(cursor_prop)
                            .on_pointer_down(move |event, cx| {
                                if !event.is_primary_action() {
                                    return Ok(());
                                }
                                cx.capture_pointer();
                                let mut inner = down_handle.inner.borrow_mut();
                                let now = inner.now();
                                let pos = Vec2::new(
                                    event.sample.position.x.get(),
                                    event.sample.position.y.get(),
                                );
                                inner.active_pointer = Some(event.pointer_id());
                                inner.drag.start(pos, now);
                                inner.sync_signals(cx, now)?;
                                Ok(())
                            })
                            .on_pointer_move(move |event, cx| {
                                let mut inner = move_handle.inner.borrow_mut();
                                if inner.active_pointer != Some(event.pointer_id()) {
                                    return Ok(());
                                }
                                let now = inner.now();
                                let pos = Vec2::new(
                                    event.sample.position.x.get(),
                                    event.sample.position.y.get(),
                                );
                                inner.drag.move_to(pos, now);
                                inner.sync_signals(cx, now)?;
                                Ok(())
                            })
                            .on_pointer_up(move |event, cx| {
                                if !event.is_primary_action() {
                                    return Ok(());
                                }
                                let completion = {
                                    let mut inner = up_handle.inner.borrow_mut();
                                    if inner.active_pointer != Some(event.pointer_id()) {
                                        return Ok(());
                                    }
                                    inner.active_pointer = None;
                                    let now = inner.now();
                                    let pos = Vec2::new(
                                        event.sample.position.x.get(),
                                        event.sample.position.y.get(),
                                    );
                                    let anim = animated && *cx.read(animations_enabled)?;
                                    inner.drag.release(pos, threshold, now, anim);
                                    inner.sync_signals(cx, now)?
                                };
                                if let Some(id) = completion {
                                    up_finish(id, cx)?;
                                }
                                Ok(())
                            })
                            .on_pointer_cancel(move |pointer_id, cx| {
                                let completion = {
                                    let mut inner = cancel_handle.inner.borrow_mut();
                                    if inner.active_pointer != Some(pointer_id) {
                                        return Ok(());
                                    }
                                    inner.active_pointer = None;
                                    let now = inner.now();
                                    let anim = animated && *cx.read(animations_enabled)?;
                                    inner.drag.cancel(now, anim);
                                    inner.sync_signals(cx, now)?
                                };
                                if let Some(id) = completion {
                                    cancel_finish(id, cx)?;
                                }
                                Ok(())
                            });
                    } else {
                        pill = pill.pointer_events(PointerEvents::None);
                    }

                    if let Some(dec) = &decorator {
                        pill = dec(pill, visual);
                    }
                    pill.style().refine(&user_style);

                    let transform_prop = Property::from_signal(effective_frame, |frame| {
                        if frame.offset_x.abs() < 0.01 && frame.offset_y.abs() < 0.01 {
                            Rc::from([])
                        } else {
                            Rc::from([Transform::Translate(
                                px(frame.offset_x).into(),
                                px(frame.offset_y).into(),
                            )])
                        }
                    });
                    let opacity_prop =
                        Property::from_signal(effective_frame, |frame| frame.opacity);

                    let mut moving = div()
                        .flex()
                        .flex_shrink(0.0)
                        .transform(transform_prop)
                        .opacity(opacity_prop)
                        .on_frame_when(motion_active, {
                            let handle = handle.clone();
                            let finish_if_needed = Rc::clone(&finish_if_needed);
                            move |_, cx| {
                                let completion = {
                                    let inner = handle.inner.borrow_mut();
                                    let now = inner.now();
                                    inner.sync_signals(cx, now)?
                                };
                                if let Some(id) = completion {
                                    finish_if_needed(id, cx)?;
                                }
                                Ok(())
                            }
                        })
                        .child(pill);

                    if !dismissible {
                        moving = moving.pointer_events(PointerEvents::None);
                    }

                    let mut anchor = div().relative().flex().flex_shrink(0.0).child(moving);
                    if dismissible {
                        anchor = anchor.paint(move |paint_cx| {
                            let frame = *paint_cx.read(effective_frame)?;
                            if frame.dismissing || frame.dismissed {
                                return Ok(());
                            }
                            let v = paint_cx.read(visual)?;
                            paint::paint_elastic_tether(
                                paint_cx,
                                Vec2::new(frame.offset_x, frame.offset_y),
                                threshold,
                                v.bg.clone(),
                            )
                        });
                    } else {
                        anchor = anchor.pointer_events(PointerEvents::None);
                    }
                    anchor
                }
            };

            let mut container = div()
                .flex()
                .flex_shrink(0.0)
                .child_when(is_visible, build_body);
            if !dismissible {
                container = container.pointer_events(PointerEvents::None);
            }
            container.into_element()
        })
        .into_element()
    }
}

/// Attaches a [`Badge`] over a corner of `content` without altering `content`'s layout or focus order.
pub struct Badged {
    content: AnyElement,
    badge: AnyElement,
    corner: BadgeCorner,
    offset: (Pixels, Pixels),
}

impl Badged {
    /// Wraps `content` and overlays `badge` at [`BadgeCorner::TopRight`] with default `(-6, -6)` outset.
    pub fn new(content: impl IntoElement, badge: impl IntoElement) -> Self {
        Self {
            content: content.into_element(),
            badge: badge.into_element(),
            corner: BadgeCorner::TopRight,
            offset: (px(-6.0), px(-6.0)),
        }
    }

    /// Selects which corner anchors the badge.
    pub fn corner(mut self, corner: BadgeCorner) -> Self {
        self.corner = corner;
        self
    }

    /// Insets from the selected edges. Negative values move the badge outward.
    pub fn offset(mut self, x: Pixels, y: Pixels) -> Self {
        self.offset = (x, y);
        self
    }
}

impl IntoElement for Badged {
    fn into_element(self) -> AnyElement {
        let (ox, oy) = self.offset;
        let marker = div().absolute().child(self.badge);
        let marker = match self.corner {
            BadgeCorner::TopLeft => marker.top(oy).left(ox),
            BadgeCorner::TopRight => marker.top(oy).right(ox),
            BadgeCorner::BottomLeft => marker.bottom(oy).left(ox),
            BadgeCorner::BottomRight => marker.bottom(oy).right(ox),
        };
        div()
            .relative()
            .flex()
            .flex_shrink(0.0)
            .child(self.content)
            .child(marker)
            .into_element()
    }
}

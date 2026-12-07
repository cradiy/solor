//! Count, dot, or short status [`Badge`] with optional drag-to-dismiss elastic tether,
//! plus the [`Badged`] corner overlay wrapper.
mod motion;
mod paint;

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Fill, IntoElement, Length, Pixels, ReadContext, Rgba,
    SharedString, Signal, Styled, component, div,
    pointer::PointerId,
    px, rgb,
    semantics::Role,
    style::{Background, BorderStyle, Cursor, PointerEvents, Property, Transform},
    text,
};

use motion::{DragState, Vec2};

use super::shared::{
    build_resolve_context, read_dynamic_style, resolve_material_mode, resolved_color, resolved_px,
    validate_component_style,
};
use crate::{
    style::{MaterialMode, Part, PartName, StateSelector, StylePatch, WidgetStyled},
    theme::{
        ControlSize, MaterialPreference, ResolveContext, StyleError, ThemeRuntime, ThemeScope,
        resolve_runtime, resolve_scope_stack,
    },
};

type DismissCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;

const BADGE_PARTS: &[&str] = &["label"];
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

/// Sub-part selectors exposed by [`Badge`] through [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BadgePart {
    /// Text or numeric counter rendered inside non-dot badges.
    Label,
}

impl Part for BadgePart {
    fn name(&self) -> &str {
        match self {
            Self::Label => "label",
        }
    }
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
        if *cx.read(self.dragging_sig)? != dragging {
            cx.set(self.dragging_sig, dragging)?;
        }
        if *cx.read(self.dismissed_sig)? != dismissed {
            cx.set(self.dismissed_sig, dismissed)?;
        }
        if *cx.read(self.frame_sig)? != frame {
            cx.set(self.frame_sig, frame)?;
        }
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
struct BadgeVisual {
    min_width: Length,
    height: Pixels,
    dot_size: Pixels,
    padding_x: Pixels,
    radius: AbsoluteLength,
    bg: Fill,
    border_width: Pixels,
    border_style: BorderStyle,
    border_fill: Fill,
    label_fg: Rgba,
    font_size: Pixels,
    font_weight: u16,
    animations_enabled: bool,
    error: Option<StyleError>,
}

impl BadgeVisual {
    fn error_fallback(error: StyleError) -> Self {
        let err = rgb(0xb91c1c);
        Self {
            min_width: px(20.0).into(),
            height: px(20.0),
            dot_size: px(8.0),
            padding_x: px(6.0),
            radius: px(999.0).into(),
            bg: Fill::Solid(err),
            border_width: px(0.0),
            border_style: BorderStyle::Solid,
            border_fill: Fill::Solid(err),
            label_fg: rgb(0xffffff),
            font_size: px(11.0),
            font_weight: 600,
            animations_enabled: false,
            error: Some(error),
        }
    }
}

fn badge_size_layer(size: Option<ControlSize>) -> Option<StylePatch> {
    let size = size?;
    let (height, pad_x, font_size) = match size {
        ControlSize::Sm => (px(16.0), px(5.0), px(10.0)),
        ControlSize::Md => (px(20.0), px(6.0), px(11.0)),
        ControlSize::Lg => (px(24.0), px(8.0), px(12.0)),
    };
    Some(
        StylePatch::default()
            .min_w(height)
            .h(height)
            .px(pad_x)
            .text_size(font_size)
            .part(PartName("label".into()), move |s| s.text_size(font_size)),
    )
}

fn dot_extent_for_size(size: Option<ControlSize>) -> Pixels {
    match size {
        Some(ControlSize::Sm) => px(6.0),
        None | Some(ControlSize::Md) => px(8.0),
        Some(ControlSize::Lg) => px(10.0),
    }
}

#[derive(Clone)]
struct BadgeStyleContext {
    runtime: ThemeRuntime,
    ancestor_scopes: Rc<[ThemeScope]>,
    instance_scopes: Vec<ThemeScope>,
    variant: Option<String>,
    size: Option<ControlSize>,
    instance_patch: StylePatch,
    dynamic_patch: Option<Signal<StylePatch>>,
    material_pref: MaterialPreference,
}

fn compute_badge_visual(r: &ReadContext<'_>, style_cx: &BadgeStyleContext) -> Result<BadgeVisual> {
    let state = r.read(style_cx.runtime.state_signal())?;
    let material_mode = resolve_material_mode(r, style_cx.runtime, style_cx.material_pref)?;
    let dynamic_style = read_dynamic_style(r, style_cx.dynamic_patch)?;

    let build = || -> Result<BadgeVisual, StyleError> {
        let recipe = state.styles.recipe("badge")?;
        let context =
            build_resolve_context(state, &style_cx.ancestor_scopes, &style_cx.instance_scopes)?;
        style_cx.instance_patch.validate(&context, BADGE_PARTS)?;
        if let Some(dynamic) = &dynamic_style {
            dynamic.validate(&context, BADGE_PARTS)?;
        }

        let size_layer = badge_size_layer(style_cx.size);
        let mut extra_layers: Vec<&StylePatch> = Vec::with_capacity(2);
        if let Some(size) = &size_layer {
            extra_layers.push(size);
        }
        let (layer_top, extra_slice) = if let Some(dynamic) = dynamic_style {
            extra_layers.push(&style_cx.instance_patch);
            (dynamic, extra_layers)
        } else {
            (style_cx.instance_patch.clone(), extra_layers)
        };

        let variant = style_cx.variant.as_deref();
        let states = StateSelector::default();
        let root = recipe.resolve(
            variant,
            material_mode,
            &extra_slice,
            &layer_top,
            &context,
            &states,
            None,
        )?;
        let label = recipe.resolve(
            variant,
            material_mode,
            &extra_slice,
            &layer_top,
            &context,
            &states,
            Some("label"),
        )?;

        let label_fg = label
            .foreground
            .value()
            .copied()
            .unwrap_or_else(|| resolved_color(&root.foreground, rgb(0xffffff)));
        let font_size = label
            .font_size
            .value()
            .copied()
            .unwrap_or_else(|| resolved_px(&root.font_size, 11.0));
        let font_weight = label.font_weight.or(root.font_weight).unwrap_or(600);

        Ok(BadgeVisual {
            min_width: root
                .min_width
                .value()
                .or_else(|| root.width.value())
                .copied()
                .map_or(px(20.0).into(), Length::from),
            height: resolved_px(&root.height, 20.0),
            dot_size: dot_extent_for_size(style_cx.size),
            padding_x: resolved_px(&root.padding_left, 6.0),
            radius: resolved_px(&root.radius, 999.0).into(),
            bg: Fill::from(resolved_color(&root.background, rgb(0x1677ff))),
            border_width: resolved_px(&root.border_width, 0.0),
            border_style: root.border_style.unwrap_or(BorderStyle::Solid),
            border_fill: Fill::from(resolved_color(&root.border_color, Rgba::new(0, 0, 0, 0))),
            label_fg,
            font_size,
            font_weight,
            animations_enabled: !state.reduced_motion,
            error: None,
        })
    };

    Ok(build().unwrap_or_else(BadgeVisual::error_fallback))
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
    size: Option<ControlSize>,
    accessible_label: Option<Property<SharedString>>,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    material: MaterialPreference,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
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
            size: None,
            accessible_label: None,
            scopes: Vec::new(),
            theme: None,
            material: MaterialPreference::Follow,
            style: StylePatch::default(),
            dynamic_style: None,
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

    /// Selects a named `"badge"` recipe variant (`"success"`, `"warning"`, `"error"`, `"info"`, `"accent"`, `"neutral"`).
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        self.variant = Some(name.into());
        self
    }

    /// Selects a preset control size (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = Some(size);
        self
    }

    /// Sets an accessible label exposed on [`Role::Status`].
    pub fn label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Attaches an additional [`ThemeScope`] to this badge instance.
    pub fn scope(mut self, scope: ThemeScope) -> Self {
        self.scopes.push(scope);
        self
    }

    /// Binds an explicit [`ThemeRuntime`] instead of reading from context.
    pub fn theme(mut self, runtime: ThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Pins this badge to a fixed [`MaterialMode`].
    pub fn material_mode(mut self, mode: MaterialMode) -> Self {
        self.material = MaterialPreference::Fixed(mode);
        self
    }

    /// Binds a reactive `Option<MaterialMode>` signal (`None` follows global material).
    pub fn material_mode_signal(mut self, signal: Signal<Option<MaterialMode>>) -> Self {
        self.material = MaterialPreference::Dynamic(signal);
        self
    }

    /// Binds a reactive [`StylePatch`] signal merged on top of instance overrides.
    pub fn dynamic_style(mut self, style: Signal<StylePatch>) -> Self {
        self.dynamic_style = Some(style);
        self
    }

    /// Validates this badge's variant, part overrides, and theme token references.
    pub fn validate(
        &self,
        context: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> std::result::Result<(), StyleError> {
        validate_component_style(
            context,
            styles,
            "badge",
            BADGE_PARTS,
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl WidgetStyled for Badge {
    type Part = BadgePart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

impl IntoElement for Badge {
    fn into_element(self) -> AnyElement {
        component(move |cx| {
            let runtime = resolve_runtime(cx, self.theme);
            let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
            let style_cx = Rc::new(BadgeStyleContext {
                runtime,
                ancestor_scopes,
                instance_scopes: self.scopes,
                variant: self.variant,
                size: self.size,
                instance_patch: self.style,
                dynamic_patch: self.dynamic_style,
                material_pref: self.material,
            });
            let visual = cx
                .derived({
                    let style_cx = Rc::clone(&style_cx);
                    move |r| compute_badge_visual(r, &style_cx)
                })
                .expect("badge visual");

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

            let pill_w = cx
                .derived(move |r| {
                    let v = r.read(visual)?;
                    Ok(if *r.read(is_dot)? {
                        Length::from(v.dot_size)
                    } else {
                        Length::Auto
                    })
                })
                .expect("pill_w");
            let pill_min_w = cx
                .derived(move |r| {
                    let v = r.read(visual)?;
                    Ok(if *r.read(is_dot)? {
                        Length::from(v.dot_size)
                    } else {
                        v.min_width
                    })
                })
                .expect("pill_min_w");
            let pill_h = cx
                .derived(move |r| {
                    let v = r.read(visual)?;
                    Ok(Length::from(if *r.read(is_dot)? {
                        v.dot_size
                    } else {
                        v.height
                    }))
                })
                .expect("pill_h");
            let pill_px = cx
                .derived(move |r| {
                    let v = r.read(visual)?;
                    Ok(AbsoluteLength::from(if *r.read(is_dot)? {
                        px(0.0)
                    } else {
                        v.padding_x
                    }))
                })
                .expect("pill_px");

            let build_body = {
                let handle = handle.clone();
                let finish_if_needed = Rc::clone(&finish_if_needed);
                move || {
                    let mut pill = div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .flex_shrink(0.0)
                        .rounded(Property::from_signal(visual, |v| v.radius))
                        .bg(Property::from_signal(visual, |v| {
                            Background::Fixed(v.bg.clone())
                        }))
                        .border(Property::from_signal(visual, |v| {
                            AbsoluteLength::from(v.border_width)
                        }))
                        .border_style(Property::from_signal(visual, |v| v.border_style))
                        .border_fill(Property::from_signal(visual, |v| v.border_fill.clone()))
                        .role(Role::Status)
                        .w(pill_w)
                        .min_w(pill_min_w)
                        .h(pill_h)
                        .px(pill_px);

                    if let Some(a11y) = a11y_label.clone() {
                        pill = pill.label(a11y);
                    }

                    pill = pill.child_when(has_text, move || {
                        text(label_sig)
                            .whitespace_nowrap()
                            .text_size(Property::from_signal(visual, |v| {
                                AbsoluteLength::from(v.font_size)
                            }))
                            .font_weight(Property::from_signal(visual, |v| v.font_weight))
                            .text_color(Property::from_signal(visual, |v| v.label_fg))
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
                                    let anim = animated && cx.read(visual)?.animations_enabled;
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
                                    let anim = animated && cx.read(visual)?.animations_enabled;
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

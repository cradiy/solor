//! Accessible collapsible [`Disclosure`] panel and [`Accordion`] group widgets.
use std::{cell::RefCell, rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Div, FocusHandle, IntoElement, Length, Pixels,
    ReadContext, Render, Rgba, SemanticHandle, SharedString, Signal, StyleRefinement, Styled,
    Transition, TransitionProperty, div,
    layout::Size,
    px,
    semantics::{Role, SemanticAction, SemanticActionKind},
    style::{Background, BorderStyle, Display, Property, Transform},
    text,
};

use super::shared::ValueTransition;
use crate::{
    Interactive, Pressable, RovingFocus, RovingItem, RovingOrientation,
    appearance::{
        AccordionItemStyle, AccordionSpec, AccordionStyle, DisclosureSpec, DisclosureState,
        DisclosureStyle, UnstyledTheme, WidgetTheme, WidgetThemeRuntime, attach_surface_backdrop,
        resolve_widget_theme,
    },
    icon::{BuiltinIcon, IconContext, IconSource, WidgetIcons, resolve_icons},
    style::ControlSize,
};

type OpenChangeCallback = Rc<dyn Fn(bool, &mut Context<'_>) -> Result<()>>;
type AccordionChangeCallback = Rc<dyn Fn(&[SharedString], &mut Context<'_>) -> Result<()>>;
type DisclosureStyleHook =
    Rc<dyn Fn(&mut DisclosureStyle, DisclosureState, &ReadContext<'_>) -> Result<()>>;
type AccordionStyleHook = Rc<dyn Fn(&mut AccordionStyle, &ReadContext<'_>) -> Result<()>>;
type AccordionItemStyleHook =
    Rc<dyn Fn(&mut AccordionItemStyle, DisclosureState, &ReadContext<'_>) -> Result<()>>;
type ContainerDecorator = Box<dyn FnOnce(Div, &mut Context<'_>) -> Result<AnyElement>>;

/// Placement of the expand/collapse chevron indicator in a [`Disclosure`] or [`Accordion`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ChevronPlacement {
    /// Place the chevron on the leading edge of the header (rotates `0° -> 90°` by default).
    Leading,
    /// Place the chevron on the trailing edge of the header (rotates `0° -> 180°` by default).
    #[default]
    Trailing,
    /// Omit the chevron indicator entirely.
    None,
}

/// Expansion policy for an [`Accordion`] group.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AccordionMode {
    /// Only one item may remain open at a time.
    #[default]
    Single,
    /// Multiple items may be expanded concurrently.
    Multiple,
}

#[derive(Clone, Debug, PartialEq)]
struct ChevronVisual {
    size: Length,
    fg: Rgba,
}

fn default_chevron_spec(
    placement: ChevronPlacement,
    custom_icon: Option<&IconSource>,
    icons: &WidgetIcons,
) -> Option<(IconSource, f32)> {
    match placement {
        ChevronPlacement::None => None,
        ChevronPlacement::Leading => Some((
            custom_icon
                .cloned()
                .unwrap_or_else(|| icons.resolve(BuiltinIcon::ChevronRight)),
            90.0,
        )),
        ChevronPlacement::Trailing => Some((
            custom_icon
                .cloned()
                .unwrap_or_else(|| icons.resolve(BuiltinIcon::ChevronDown)),
            180.0,
        )),
    }
}

fn chevron_transform_for_progress(progress: f32, max_angle_deg: f32) -> Rc<[Transform]> {
    let deg = progress.clamp(0.0, 1.0) * max_angle_deg;
    if deg.abs() > 1e-3 {
        Rc::from([Transform::RotateDegrees(deg)])
    } else {
        Rc::from([])
    }
}

fn trigger_bottom_radius(
    open: bool,
    flatten_when_open: bool,
    trigger_radius: Pixels,
) -> AbsoluteLength {
    AbsoluteLength::from(if open && flatten_when_open {
        px(0.0)
    } else {
        trigger_radius
    })
}

fn step_chevron_frame(
    now: Duration,
    is_open: bool,
    anim_pos: Signal<f32>,
    anim_state: &RefCell<ValueTransition>,
    duration: Duration,
    cx: &mut Context<'_>,
) -> Result<()> {
    let target = if is_open { 1.0_f32 } else { 0.0_f32 };
    let current = *cx.read(anim_pos)?;
    let next = anim_state.borrow_mut().step(now, current, target, duration);
    cx.set(anim_pos, next)
}

fn render_chevron_badge(
    icon: IconSource,
    max_angle_deg: f32,
    chevron_visual: Signal<ChevronVisual>,
    is_open: Signal<bool>,
    animations_enabled: Signal<bool>,
    transition_duration: Duration,
    cx: &mut Context<'_>,
) -> solor::Div {
    let initially_open = *cx.read(is_open).unwrap_or(&false);
    let initial_pos = if initially_open { 1.0_f32 } else { 0.0_f32 };
    let anim_pos = cx.signal(initial_pos);
    let anim_state = Rc::new(RefCell::new(ValueTransition::new(initial_pos)));

    let anim_needs_tick = cx
        .derived(move |r| {
            if !*r.read(animations_enabled)? {
                return Ok(false);
            }
            let target = if *r.read(is_open)? { 1.0 } else { 0.0 };
            Ok((*r.read(anim_pos)? - target).abs() > 1e-3)
        })
        .expect("chevron anim tick signal");

    let transforms = cx
        .derived(move |r| {
            let progress = if *r.read(animations_enabled)? {
                *r.read(anim_pos)?
            } else if *r.read(is_open)? {
                1.0
            } else {
                0.0
            };
            Ok(chevron_transform_for_progress(progress, max_angle_deg))
        })
        .expect("chevron transforms signal");

    let chevron_fg = cx
        .derived(move |r| Ok(r.read(chevron_visual)?.fg))
        .expect("chevron fg signal");
    let icon_cx = IconContext {
        size: Property::from_signal(chevron_visual, |v| v.size),
        color: chevron_fg,
    };

    div()
        .w(Property::from_signal(chevron_visual, |v| v.size))
        .h(Property::from_signal(chevron_visual, |v| v.size))
        .flex()
        .flex_shrink(0.0)
        .items_center()
        .justify_center()
        .transform(Property::from_signal(transforms, |t| t.clone()))
        .on_frame_when(anim_needs_tick, move |now, cx| {
            let open = *cx.read(is_open)?;
            step_chevron_frame(now, open, anim_pos, &anim_state, transition_duration, cx)
        })
        .child(icon.render(&icon_cx, cx))
}

fn attach_expand_collapse_semantics(
    trigger: solor::Div,
    is_open: Signal<bool>,
    disabled_sig: Signal<bool>,
    trigger_sem: SemanticHandle,
    content_sem: SemanticHandle,
    set_open: impl Fn(bool, &mut Context<'_>) -> Result<()> + 'static,
) -> solor::Div {
    trigger
        .role(Role::Button)
        .expanded(Property::from_signal(is_open, |&v| v))
        .track_semantics(trigger_sem)
        .controls(content_sem)
        .semantic_actions([
            SemanticActionKind::Click,
            SemanticActionKind::Expand,
            SemanticActionKind::Collapse,
        ])
        .on_semantic_action(move |action, cx| {
            if *cx.read(disabled_sig)? {
                return Ok(false);
            }
            match action {
                SemanticAction::Expand => {
                    set_open(true, cx)?;
                    Ok(true)
                }
                SemanticAction::Collapse => {
                    set_open(false, cx)?;
                    Ok(true)
                }
                _ => Ok(false),
            }
        })
}

fn timing_for_runtime(
    runtime: Option<WidgetThemeRuntime>,
    duration: Duration,
    cx: &Context<'_>,
) -> Transition {
    let reduced = runtime
        .and_then(|rt| cx.read(rt.state_signal()).ok().map(|s| s.reduced_motion))
        .unwrap_or(false);
    let effective = if reduced { Duration::ZERO } else { duration };
    Transition::new(effective).ease_out()
}

fn apply_accordion_toggle(
    current: &[SharedString],
    value: &SharedString,
    desired: Option<bool>,
    mode: AccordionMode,
    collapsible: bool,
) -> Option<Vec<SharedString>> {
    let is_open = current.iter().any(|v| v == value);
    let target_open = desired.unwrap_or(!is_open);
    if target_open == is_open {
        return None;
    }

    if target_open {
        return Some(match mode {
            AccordionMode::Single => vec![value.clone()],
            AccordionMode::Multiple => {
                let mut next = current.to_vec();
                next.push(value.clone());
                next
            }
        });
    }

    if !collapsible && current.len() <= 1 {
        return None;
    }

    Some(
        current
            .iter()
            .filter(|v| *v != value)
            .cloned()
            .collect::<Vec<_>>(),
    )
}

fn normalize_uncontrolled_expanded(
    defaults: Vec<SharedString>,
    items: &[AccordionItem],
    disabled_flags: &[bool],
    mode: AccordionMode,
    collapsible: bool,
) -> Vec<SharedString> {
    let mut out = Vec::new();
    for val in defaults {
        if out.iter().any(|existing| existing == &val) {
            continue;
        }
        if let Some(pos) = items.iter().position(|item| item.value == val)
            && !disabled_flags.get(pos).copied().unwrap_or(false)
        {
            out.push(val);
            if mode == AccordionMode::Single {
                break;
            }
        }
    }

    if !collapsible
        && out.is_empty()
        && let Some(first_enabled) = items
            .iter()
            .enumerate()
            .find(|(idx, _)| !disabled_flags.get(*idx).copied().unwrap_or(false))
            .map(|(_, item)| item.value.clone())
    {
        out.push(first_enabled);
    }

    out
}

/// Standalone collapsible header and content region with animated chevron indicator.
pub struct Disclosure {
    title: Property<SharedString>,
    content: AnyElement,
    default_open: bool,
    open: Option<Signal<bool>>,
    on_open_change: Option<OpenChangeCallback>,
    disabled: Property<bool>,
    icon: Option<IconSource>,
    chevron_icon: Option<IconSource>,
    chevron_placement: ChevronPlacement,
    extra: Option<AnyElement>,
    variant: Option<String>,
    size: ControlSize,
    focus_handle: Option<FocusHandle>,
    accessible_label: Option<Property<SharedString>>,
    transition_duration: Duration,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_hook: Option<DisclosureStyleHook>,
    decorator: Option<ContainerDecorator>,
}

impl Disclosure {
    /// Creates a disclosure widget displaying `title` above collapsible `content`.
    pub fn new(title: impl Into<Property<SharedString>>, content: impl IntoElement) -> Self {
        Self {
            title: title.into(),
            content: content.into_element(),
            default_open: false,
            open: None,
            on_open_change: None,
            disabled: false.into(),
            icon: None,
            chevron_icon: None,
            chevron_placement: ChevronPlacement::Leading,
            extra: None,
            variant: None,
            size: ControlSize::Md,
            focus_handle: None,
            accessible_label: None,
            transition_duration: Duration::from_millis(160),
            theme: None,
            user_style: StyleRefinement::default(),
            style_hook: None,
            decorator: None,
        }
    }

    /// Sets the initial open state when uncontrolled (default: `false`).
    pub fn default_open(mut self, open: bool) -> Self {
        self.default_open = open;
        self
    }

    /// Binds a controlled/two-way `Signal<bool>` tracking whether the disclosure is open.
    pub fn open(mut self, open: Signal<bool>) -> Self {
        self.open = Some(open);
        self
    }

    /// Registers a callback invoked when user interaction toggles open state.
    pub fn on_open_change(
        mut self,
        handler: impl Fn(bool, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_open_change = Some(Rc::new(handler));
        self
    }

    /// Disables user interaction when `true`.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Places a leading icon before [`Self::title`].
    pub fn icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Overrides the chevron indicator icon.
    pub fn chevron_icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.chevron_icon = Some(icon.into());
        self
    }

    /// Selects chevron placement (`Leading` by default on [`Disclosure`]).
    pub fn chevron_placement(mut self, placement: ChevronPlacement) -> Self {
        self.chevron_placement = placement;
        self
    }

    /// Places a trailing header accessory element (such as a badge or metadata label).
    pub fn extra(mut self, extra: impl IntoElement) -> Self {
        self.extra = Some(extra.into_element());
        self
    }

    /// Selects a named variant (`"default"`, `"ghost"`, or `"card"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Selects a preset control size (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Attaches an explicit [`FocusHandle`] to the disclosure trigger button.
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    /// Overrides the accessible label exposed on the trigger button.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Sets the transition and chevron rotation duration (`Duration::ZERO` snaps immediately).
    pub fn transition_duration(mut self, duration: Duration) -> Self {
        self.transition_duration = duration;
        self
    }

    /// Overrides the [`WidgetThemeRuntime`] instead of inheriting from [`crate::provide_widget_theme`].
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Customizes the resolved [`DisclosureStyle`] for the current [`DisclosureState`].
    pub fn style_with(
        mut self,
        f: impl Fn(&mut DisclosureStyle, DisclosureState) + 'static,
    ) -> Self {
        self.style_hook = Some(Rc::new(move |style, state, _| {
            f(style, state);
            Ok(())
        }));
        self
    }

    /// Customizes the resolved [`DisclosureStyle`] with reactive [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut DisclosureStyle, DisclosureState, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_hook = Some(Rc::new(f));
        self
    }

    /// Wraps or replaces the built root [`Div`] before returning it.
    pub fn decorate(
        mut self,
        f: impl FnOnce(Div, &mut Context<'_>) -> Result<AnyElement> + 'static,
    ) -> Self {
        self.decorator = Some(Box::new(f));
        self
    }
}

impl Styled for Disclosure {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for Disclosure {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_widget_theme(cx, self.theme);
        let icons = resolve_icons(cx, &WidgetIcons::default());

        let open_sig = self.open.unwrap_or_else(|| cx.signal(self.default_open));
        let hovered = cx.signal(false);
        let pressed = cx.signal(false);
        let focus_visible = cx.signal(false);

        let disabled_prop = self.disabled;
        let disabled_sig = cx
            .derived({
                let disabled_prop = disabled_prop.clone();
                move |r| Ok(r.read_prop(&disabled_prop)?)
            })
            .expect("disclosure disabled signal");

        let variant = self.variant;
        let size = self.size;
        let style_hook = self.style_hook;
        let visual = cx
            .derived(move |r| {
                let disabled = *r.read(disabled_sig)?;
                let state = DisclosureState {
                    open: *r.read(open_sig)?,
                    hovered: !disabled && *r.read(hovered)?,
                    pressed: !disabled && *r.read(pressed)?,
                    focused: !disabled && *r.read(focus_visible)?,
                    disabled,
                };
                let spec = DisclosureSpec {
                    variant: variant.as_deref(),
                    size,
                };
                let mut style = match runtime {
                    Some(rt) => r
                        .read(rt.state_signal())?
                        .theme
                        .disclosure_style(spec, state),
                    None => UnstyledTheme.disclosure_style(spec, state),
                };
                if let Some(hook) = &style_hook {
                    hook(&mut style, state, r)?;
                }
                Ok(style)
            })
            .expect("disclosure visual signal");

        let transition_duration = self.transition_duration;
        let initial_touch = runtime
            .and_then(|rt| cx.read(rt.state_signal()).ok().map(|s| s.touch_min_target))
            .unwrap_or_else(|| px(44.0));
        let timing = timing_for_runtime(runtime, transition_duration, cx);

        let animations_enabled = cx
            .derived(move |r| {
                if transition_duration.is_zero() {
                    return Ok(false);
                }
                let reduced = match runtime {
                    Some(rt) => r.read(rt.state_signal())?.reduced_motion,
                    None => false,
                };
                Ok(!reduced)
            })
            .expect("disclosure animations_enabled");

        let chevron_visual = cx
            .derived(move |r| {
                let v = r.read(visual)?;
                Ok(ChevronVisual {
                    size: Length::from(v.chevron_size),
                    fg: v.chevron_fg,
                })
            })
            .expect("disclosure chevron visual");

        let on_open_change = self.on_open_change;
        let set_open: OpenChangeCallback = Rc::new(move |next: bool, cx: &mut Context<'_>| {
            if *cx.read(disabled_sig)? {
                return Ok(());
            }
            let cur = *cx.read(open_sig)?;
            if cur != next {
                cx.set(open_sig, next)?;
                if let Some(cb) = &on_open_change {
                    cb(next, cx)?;
                }
            }
            Ok(())
        });

        let trigger_sem = SemanticHandle::new();
        let content_sem = SemanticHandle::new();
        let trigger_label = self.accessible_label.unwrap_or_else(|| self.title.clone());

        let press_behavior = Pressable::new({
            let set_open = Rc::clone(&set_open);
            move |cx| {
                let next = !*cx.read(open_sig)?;
                set_open(next, cx)
            }
        })
        .pressed_signal(pressed);

        let chevron_node =
            default_chevron_spec(self.chevron_placement, self.chevron_icon.as_ref(), &icons).map(
                |(chevron_icon, max_deg)| {
                    render_chevron_badge(
                        chevron_icon,
                        max_deg,
                        chevron_visual,
                        open_sig,
                        animations_enabled,
                        transition_duration,
                        cx,
                    )
                },
            );

        let trigger_bottom_r = cx
            .derived(move |r| {
                let v = r.read(visual)?;
                Ok(trigger_bottom_radius(
                    *r.read(open_sig)?,
                    v.flatten_trigger_bottom_when_open,
                    v.trigger_radius,
                ))
            })
            .expect("disclosure trigger bottom radius");

        let mut trigger = div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .min_h(Property::from_signal(visual, |v| {
                Length::from(v.trigger_height)
            }))
            .pl(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.trigger_padding_x)
            }))
            .pr(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.trigger_padding_x)
            }))
            .gap(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.trigger_gap)
            }))
            .rounded_tl(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.trigger_radius)
            }))
            .rounded_tr(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.trigger_radius)
            }))
            .rounded_bl(Property::from_signal(trigger_bottom_r, |&r| r))
            .rounded_br(Property::from_signal(trigger_bottom_r, |&r| r))
            .bg(Property::from_signal(visual, |v| {
                Background::Fixed(v.trigger_bg.clone())
            }))
            .opacity(Property::from_signal(visual, |v| v.trigger_opacity))
            .cursor(Property::from_signal(visual, |v| v.trigger_cursor))
            .outline_style(Property::from_signal(visual, |v| v.focus_ring.style))
            .outline_width(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.focus_ring.width)
            }))
            .outline_offset(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.focus_ring.offset)
            }))
            .outline_color(Property::from_signal(visual, |v| v.focus_ring.color))
            .transition(
                [
                    TransitionProperty::BackgroundColor,
                    TransitionProperty::Opacity,
                ],
                timing,
            )
            .touch_min_size(Size {
                width: initial_touch,
                height: initial_touch,
            })
            .disabled(disabled_prop)
            .label(trigger_label)
            .pressable(press_behavior)
            .on_hover(move |entered, cx| cx.set(hovered, entered))
            .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
            .on_blur(move |cx| cx.set(focus_visible, false));

        if let Some(handle) = self.focus_handle {
            trigger = trigger.track_focus(handle);
        }

        trigger = attach_expand_collapse_semantics(
            trigger,
            open_sig,
            disabled_sig,
            trigger_sem,
            content_sem,
            move |next, cx| set_open(next, cx),
        );

        let mut leading_chevron = None;
        let mut trailing_chevron = None;
        match self.chevron_placement {
            ChevronPlacement::Leading => leading_chevron = chevron_node,
            ChevronPlacement::Trailing => trailing_chevron = chevron_node,
            ChevronPlacement::None => {}
        }

        if let Some(chev) = leading_chevron {
            trigger = trigger.child(chev);
        }

        if let Some(icon) = self.icon {
            let icon_fg = cx
                .derived(move |r| Ok(r.read(visual)?.icon_fg))
                .expect("disclosure icon_fg");
            let icon_cx = IconContext {
                size: Property::from_signal(visual, |v| Length::from(v.icon_size)),
                color: icon_fg,
            };
            trigger = trigger.child(icon.render(&icon_cx, cx));
        }

        trigger = trigger.child(
            div().flex_1().min_w(px(0.0)).child(
                text(self.title)
                    .text_color(Property::from_signal(visual, |v| v.title_fg))
                    .text_size(Property::from_signal(visual, |v| {
                        AbsoluteLength::from(v.title_font_size)
                    }))
                    .font_weight(Property::from_signal(visual, |v| v.title_font_weight)),
            ),
        );

        if let Some(extra) = self.extra {
            trigger = trigger.child(extra);
        }
        if let Some(chev) = trailing_chevron {
            trigger = trigger.child(chev);
        }

        let content_border_w = cx
            .derived(move |r| {
                let c = r.read(visual)?.content_divider_color;
                Ok(AbsoluteLength::from(if c.alpha > 0 {
                    px(1.0)
                } else {
                    px(0.0)
                }))
            })
            .expect("disclosure content divider width");

        let region = div()
            .w_full()
            .flex_col()
            .items_stretch()
            .display(Property::from_signal(open_sig, |&open| {
                if open { Display::Flex } else { Display::None }
            }))
            .border_t(Property::from_signal(content_border_w, |&w| w))
            .border_top_style(BorderStyle::Solid)
            .border_top_color(Property::from_signal(visual, |v| v.content_divider_color))
            .pl(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.content_padding_x)
            }))
            .pr(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.content_padding_x)
            }))
            .pt(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.content_padding_y)
            }))
            .pb(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.content_padding_y)
            }))
            .bg(Property::from_signal(visual, |v| {
                Background::Fixed(v.content_bg.clone())
            }))
            .text_color(Property::from_signal(visual, |v| v.content_fg))
            .text_size(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.content_font_size)
            }))
            .role(Role::Region)
            .track_semantics(content_sem)
            .labelled_by(trigger_sem)
            .child(self.content);

        let mut root = div()
            .w_full()
            .flex()
            .flex_col()
            .items_stretch()
            .bind_base_style(visual, true, |v, s| {
                s.gap(v.root_gap)
                    .rounded(v.root_radius)
                    .bg(Background::Fixed(v.root_bg.clone()))
                    .border(v.root_border_width)
                    .border_style(v.root_border_style)
                    .border_color(v.root_border_color)
                    .shadow(v.root_shadows.clone())
            });
        root = attach_surface_backdrop(root, visual, |v| v.root_backdrop.as_ref(), cx)
            .child(trigger)
            .child(region);
        root.style().refine(&self.user_style);

        if let Some(decorator) = self.decorator {
            return decorator(root, cx).unwrap_or_else(|_| div().w(px(0.0)).into_element());
        }
        root.into_element()
    }
}

/// Single collapsible section belonging to an [`Accordion`].
pub struct AccordionItem {
    /// Unique identifier included in [`Accordion`]'s expanded values list.
    pub value: SharedString,
    /// Primary title displayed inside the item header trigger.
    pub title: Property<SharedString>,
    /// Optional secondary subtitle displayed beneath [`Self::title`].
    pub subtitle: Option<Property<SharedString>>,
    /// Optional leading icon displayed before the header text.
    pub icon: Option<IconSource>,
    /// Disables user interaction and roving focus stops on this item.
    pub disabled: Property<bool>,
    extra: Option<AnyElement>,
    content: AnyElement,
}

impl AccordionItem {
    /// Creates an enabled accordion section identified by `value`.
    pub fn new(
        value: impl Into<SharedString>,
        title: impl Into<Property<SharedString>>,
        content: impl IntoElement,
    ) -> Self {
        Self {
            value: value.into(),
            title: title.into(),
            subtitle: None,
            icon: None,
            disabled: false.into(),
            extra: None,
            content: content.into_element(),
        }
    }

    /// Displays secondary descriptive text beneath [`Self::title`].
    pub fn subtitle(mut self, subtitle: impl Into<Property<SharedString>>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// Places a leading icon before [`Self::title`].
    pub fn icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Marks this individual section as disabled.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Places a trailing header accessory element (such as a badge or count).
    pub fn extra(mut self, extra: impl IntoElement) -> Self {
        self.extra = Some(extra.into_element());
        self
    }
}

/// Vertical stack of collapsible [`AccordionItem`] sections with roving keyboard focus.
pub struct Accordion {
    items: Vec<AccordionItem>,
    mode: AccordionMode,
    collapsible: bool,
    default_expanded: Vec<SharedString>,
    expanded_values: Option<Signal<Vec<SharedString>>>,
    on_change: Option<AccordionChangeCallback>,
    chevron_placement: ChevronPlacement,
    chevron_icon: Option<IconSource>,
    variant: Option<String>,
    size: ControlSize,
    focus_handles: Vec<Option<FocusHandle>>,
    accessible_label: Option<Property<SharedString>>,
    transition_duration: Duration,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_hook: Option<AccordionStyleHook>,
    item_style_hook: Option<AccordionItemStyleHook>,
    decorator: Option<ContainerDecorator>,
}

impl Accordion {
    /// Creates a vertical accordion displaying `items`.
    pub fn new(items: impl IntoIterator<Item = AccordionItem>) -> Self {
        let items: Vec<AccordionItem> = items.into_iter().collect();
        let focus_handles = vec![None; items.len()];
        Self {
            items,
            mode: AccordionMode::Single,
            collapsible: true,
            default_expanded: Vec::new(),
            expanded_values: None,
            on_change: None,
            chevron_placement: ChevronPlacement::Trailing,
            chevron_icon: None,
            variant: None,
            size: ControlSize::Md,
            focus_handles,
            accessible_label: None,
            transition_duration: Duration::from_millis(160),
            theme: None,
            user_style: StyleRefinement::default(),
            style_hook: None,
            item_style_hook: None,
            decorator: None,
        }
    }

    /// Selects single-item or multi-item expansion mode (default: [`AccordionMode::Single`]).
    pub fn mode(mut self, mode: AccordionMode) -> Self {
        self.mode = mode;
        self
    }

    /// Controls whether the last remaining open item may be collapsed (default: `true`).
    pub fn collapsible(mut self, collapsible: bool) -> Self {
        self.collapsible = collapsible;
        self
    }

    /// Sets the initially expanded item values when uncontrolled.
    pub fn default_expanded(
        mut self,
        values: impl IntoIterator<Item = impl Into<SharedString>>,
    ) -> Self {
        self.default_expanded = values.into_iter().map(Into::into).collect();
        self
    }

    /// Binds a controlled/two-way signal storing currently expanded item values.
    pub fn expanded_values(mut self, expanded: Signal<Vec<SharedString>>) -> Self {
        self.expanded_values = Some(expanded);
        self
    }

    /// Registers a callback invoked with the updated slice of expanded item values.
    pub fn on_change(
        mut self,
        handler: impl Fn(&[SharedString], &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    /// Selects chevron placement across section headers (`Trailing` by default on [`Accordion`]).
    pub fn chevron_placement(mut self, placement: ChevronPlacement) -> Self {
        self.chevron_placement = placement;
        self
    }

    /// Overrides the chevron indicator icon for all items.
    pub fn chevron_icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.chevron_icon = Some(icon.into());
        self
    }

    /// Selects a named variant (`"default"`, `"bordered"`, `"card"`, or `"ghost"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Selects a preset control size (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Attaches an explicit [`FocusHandle`] to a specific item trigger by index.
    pub fn item_focus_handle(mut self, index: usize, handle: FocusHandle) -> Self {
        if let Some(slot) = self.focus_handles.get_mut(index) {
            *slot = Some(handle);
        }
        self
    }

    /// Sets the accessible label on the [`Role::Group`] accordion container.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Sets the transition and chevron rotation duration (`Duration::ZERO` snaps immediately).
    pub fn transition_duration(mut self, duration: Duration) -> Self {
        self.transition_duration = duration;
        self
    }

    /// Overrides the [`WidgetThemeRuntime`] instead of inheriting from [`crate::provide_widget_theme`].
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Customizes the resolved [`AccordionStyle`] container chrome.
    pub fn style_with(mut self, f: impl Fn(&mut AccordionStyle) + 'static) -> Self {
        self.style_hook = Some(Rc::new(move |style, _| {
            f(style);
            Ok(())
        }));
        self
    }

    /// Customizes the resolved [`AccordionStyle`] with reactive [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut AccordionStyle, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_hook = Some(Rc::new(f));
        self
    }

    /// Customizes each resolved [`AccordionItemStyle`] for its [`DisclosureState`].
    pub fn item_style_with(
        mut self,
        f: impl Fn(&mut AccordionItemStyle, DisclosureState) + 'static,
    ) -> Self {
        self.item_style_hook = Some(Rc::new(move |style, state, _| {
            f(style, state);
            Ok(())
        }));
        self
    }

    /// Wraps or replaces the built root [`Div`] before returning it.
    pub fn decorate(
        mut self,
        f: impl FnOnce(Div, &mut Context<'_>) -> Result<AnyElement> + 'static,
    ) -> Self {
        self.decorator = Some(Box::new(f));
        self
    }
}

impl Styled for Accordion {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for Accordion {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_widget_theme(cx, self.theme);
        let icons = resolve_icons(cx, &WidgetIcons::default());

        let variant = self.variant;
        let size = self.size;
        let style_hook = self.style_hook;
        let root_visual = cx
            .derived({
                let variant = variant.clone();
                move |r| {
                    let spec = AccordionSpec {
                        variant: variant.as_deref(),
                        size,
                    };
                    let mut style = match runtime {
                        Some(rt) => r.read(rt.state_signal())?.theme.accordion_style(spec),
                        None => UnstyledTheme.accordion_style(spec),
                    };
                    if let Some(hook) = &style_hook {
                        hook(&mut style, r)?;
                    }
                    Ok(style)
                }
            })
            .expect("accordion root visual signal");

        let item_count = self.items.len();
        let initial_disabled: Vec<bool> = self
            .items
            .iter()
            .map(|item| item.disabled.read_in(cx).unwrap_or(false))
            .collect();
        let initial_expanded = normalize_uncontrolled_expanded(
            self.default_expanded,
            &self.items,
            &initial_disabled,
            self.mode,
            self.collapsible,
        );
        let expanded_sig = self
            .expanded_values
            .unwrap_or_else(|| cx.signal(initial_expanded));

        let initial_focused = {
            let expanded_snapshot = cx.read(expanded_sig).cloned().unwrap_or_default();
            self.items
                .iter()
                .enumerate()
                .find(|(idx, item)| {
                    !initial_disabled.get(*idx).copied().unwrap_or(false)
                        && expanded_snapshot.iter().any(|v| v == &item.value)
                })
                .or_else(|| {
                    self.items
                        .iter()
                        .enumerate()
                        .find(|(idx, _)| !initial_disabled.get(*idx).copied().unwrap_or(false))
                })
                .map(|(idx, _)| idx)
                .unwrap_or(0)
        };
        let focused_index = cx.signal(initial_focused);

        let disabled_props: Rc<[Property<bool>]> = self
            .items
            .iter()
            .map(|item| item.disabled.clone())
            .collect();
        let effective_active = cx
            .derived({
                let disabled_props = Rc::clone(&disabled_props);
                move |r| {
                    let fb = *r.read(focused_index)?;
                    if let Some(prop) = disabled_props.get(fb)
                        && !r.read_prop(prop)?
                    {
                        return Ok(fb);
                    }
                    for (idx, prop) in disabled_props.iter().enumerate() {
                        if !r.read_prop(prop)? {
                            return Ok(idx);
                        }
                    }
                    Ok(0)
                }
            })
            .expect("accordion effective active focus index");

        let roving = RovingFocus::new(effective_active, move |target_index, cx| {
            cx.set(focused_index, target_index)
        })
        .orientation(RovingOrientation::Vertical)
        .loop_navigation(true)
        .home_end(true);

        let transition_duration = self.transition_duration;
        let timing = timing_for_runtime(runtime, transition_duration, cx);
        let initial_touch = runtime
            .and_then(|rt| cx.read(rt.state_signal()).ok().map(|s| s.touch_min_target))
            .unwrap_or_else(|| px(44.0));
        let animations_enabled = cx
            .derived(move |r| {
                if transition_duration.is_zero() {
                    return Ok(false);
                }
                let reduced = match runtime {
                    Some(rt) => r.read(rt.state_signal())?.reduced_motion,
                    None => false,
                };
                Ok(!reduced)
            })
            .expect("accordion animations_enabled");

        let mode = self.mode;
        let collapsible = self.collapsible;
        let on_change = self.on_change;
        let item_style_hook = self.item_style_hook;

        let mut container = div()
            .w_full()
            .flex()
            .flex_col()
            .items_stretch()
            .bind_base_style(root_visual, true, |v, s| {
                s.gap(v.gap)
                    .rounded(v.radius)
                    .bg(Background::Fixed(v.bg.clone()))
                    .border(v.border_width)
                    .border_style(v.border_style)
                    .border_color(v.border_color)
            })
            .role(Role::Group);
        container = attach_surface_backdrop(container, root_visual, |v| v.backdrop.as_ref(), cx);

        if let Some(label) = self.accessible_label {
            container = container.label(label);
        }

        for (index, item) in self.items.into_iter().enumerate() {
            let value = item.value;
            let hovered = cx.signal(false);
            let pressed = cx.signal(false);
            let focus_visible = cx.signal(false);
            let disabled_prop = item.disabled;
            let disabled_sig = cx
                .derived({
                    let disabled_prop = disabled_prop.clone();
                    move |r| Ok(r.read_prop(&disabled_prop)?)
                })
                .expect("accordion item disabled signal");

            let is_open = cx
                .derived({
                    let value = value.clone();
                    move |r| Ok(r.read(expanded_sig)?.iter().any(|v| v == &value))
                })
                .expect("accordion item open signal");

            let visual = cx
                .derived({
                    let variant = variant.clone();
                    let item_style_hook = item_style_hook.clone();
                    move |r| {
                        let disabled = *r.read(disabled_sig)?;
                        let state = DisclosureState {
                            open: *r.read(is_open)?,
                            hovered: !disabled && *r.read(hovered)?,
                            pressed: !disabled && *r.read(pressed)?,
                            focused: !disabled && *r.read(focus_visible)?,
                            disabled,
                        };
                        let spec = AccordionSpec {
                            variant: variant.as_deref(),
                            size,
                        };
                        let mut style = match runtime {
                            Some(rt) => r
                                .read(rt.state_signal())?
                                .theme
                                .accordion_item_style(spec, state),
                            None => UnstyledTheme.accordion_item_style(spec, state),
                        };
                        if let Some(hook) = &item_style_hook {
                            hook(&mut style, state, r)?;
                        }
                        Ok(style)
                    }
                })
                .expect("accordion item visual signal");

            let chevron_visual = cx
                .derived(move |r| {
                    let v = r.read(visual)?;
                    Ok(ChevronVisual {
                        size: Length::from(v.chevron_size),
                        fg: v.chevron_fg,
                    })
                })
                .expect("accordion item chevron visual");

            let toggle_item: OpenChangeCallback = {
                let value = value.clone();
                let on_change = on_change.clone();
                Rc::new(move |desired_open: bool, cx: &mut Context<'_>| {
                    if *cx.read(disabled_sig)? {
                        return Ok(());
                    }
                    let current = cx.read(expanded_sig)?.clone();
                    if let Some(next) = apply_accordion_toggle(
                        &current,
                        &value,
                        Some(desired_open),
                        mode,
                        collapsible,
                    ) {
                        cx.set(expanded_sig, next.clone())?;
                        if let Some(cb) = &on_change {
                            cb(&next, cx)?;
                        }
                    }
                    Ok(())
                })
            };

            let trigger_sem = SemanticHandle::new();
            let content_sem = SemanticHandle::new();

            let press_behavior = Pressable::new({
                let toggle_item = Rc::clone(&toggle_item);
                move |cx| {
                    if *cx.read(disabled_sig)? {
                        return Ok(());
                    }
                    cx.set(focused_index, index)?;
                    let next_open = !*cx.read(is_open)?;
                    toggle_item(next_open, cx)
                }
            })
            .pressed_signal(pressed);

            let mut roving_item = RovingItem::new(index).disabled(disabled_prop);
            if let Some(Some(handle)) = self.focus_handles.get(index) {
                roving_item = roving_item.handle(*handle);
            }

            let chevron_node =
                default_chevron_spec(self.chevron_placement, self.chevron_icon.as_ref(), &icons)
                    .map(|(chevron_icon, max_deg)| {
                        render_chevron_badge(
                            chevron_icon,
                            max_deg,
                            chevron_visual,
                            is_open,
                            animations_enabled,
                            transition_duration,
                            cx,
                        )
                    });

            let trigger_bottom_r = cx
                .derived(move |r| {
                    let v = r.read(visual)?;
                    Ok(trigger_bottom_radius(
                        *r.read(is_open)?,
                        v.flatten_trigger_bottom_when_open,
                        v.trigger_radius,
                    ))
                })
                .expect("accordion trigger bottom radius");

            let mut trigger = div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .min_h(Property::from_signal(visual, |v| {
                    Length::from(v.trigger_height)
                }))
                .pl(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.trigger_padding_x)
                }))
                .pr(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.trigger_padding_x)
                }))
                .gap(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.trigger_gap)
                }))
                .rounded_tl(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.trigger_radius)
                }))
                .rounded_tr(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.trigger_radius)
                }))
                .rounded_bl(Property::from_signal(trigger_bottom_r, |&r| r))
                .rounded_br(Property::from_signal(trigger_bottom_r, |&r| r))
                .bg(Property::from_signal(visual, |v| {
                    Background::Fixed(v.trigger_bg.clone())
                }))
                .opacity(Property::from_signal(visual, |v| v.trigger_opacity))
                .cursor(Property::from_signal(visual, |v| v.trigger_cursor))
                .outline_style(Property::from_signal(visual, |v| v.focus_ring.style))
                .outline_width(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.focus_ring.width)
                }))
                .outline_offset(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.focus_ring.offset)
                }))
                .outline_color(Property::from_signal(visual, |v| v.focus_ring.color))
                .transition(
                    [
                        TransitionProperty::BackgroundColor,
                        TransitionProperty::Opacity,
                    ],
                    timing,
                )
                .touch_min_size(Size {
                    width: initial_touch,
                    height: initial_touch,
                })
                .label(item.title.clone())
                .pressable(press_behavior)
                .roving_item(&roving, roving_item)
                .on_hover(move |entered, cx| cx.set(hovered, entered))
                .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
                .on_blur(move |cx| cx.set(focus_visible, false));

            trigger = attach_expand_collapse_semantics(
                trigger,
                is_open,
                disabled_sig,
                trigger_sem,
                content_sem,
                move |next, cx| toggle_item(next, cx),
            );

            let mut leading_chevron = None;
            let mut trailing_chevron = None;
            match self.chevron_placement {
                ChevronPlacement::Leading => leading_chevron = chevron_node,
                ChevronPlacement::Trailing => trailing_chevron = chevron_node,
                ChevronPlacement::None => {}
            }

            if let Some(chev) = leading_chevron {
                trigger = trigger.child(chev);
            }

            if let Some(icon) = item.icon {
                let icon_fg = cx
                    .derived(move |r| Ok(r.read(visual)?.icon_fg))
                    .expect("accordion icon_fg");
                let icon_cx = IconContext {
                    size: Property::from_signal(visual, |v| Length::from(v.icon_size)),
                    color: icon_fg,
                };
                trigger = trigger.child(icon.render(&icon_cx, cx));
            }

            let mut text_col = div()
                .flex()
                .flex_1()
                .min_w(px(0.0))
                .flex_col()
                .gap(px(2.0))
                .child(
                    text(item.title)
                        .text_color(Property::from_signal(visual, |v| v.title_fg))
                        .text_size(Property::from_signal(visual, |v| {
                            AbsoluteLength::from(v.title_font_size)
                        }))
                        .font_weight(Property::from_signal(visual, |v| v.title_font_weight)),
                );

            if let Some(subtitle) = item.subtitle {
                text_col = text_col.child(
                    text(subtitle)
                        .text_color(Property::from_signal(visual, |v| v.content_fg))
                        .text_size(Property::from_signal(visual, |v| {
                            AbsoluteLength::from(v.content_font_size)
                        })),
                );
            }

            trigger = trigger.child(text_col);

            if let Some(extra) = item.extra {
                trigger = trigger.child(extra);
            }
            if let Some(chev) = trailing_chevron {
                trigger = trigger.child(chev);
            }

            let region = div()
                .w_full()
                .flex_col()
                .items_stretch()
                .display(Property::from_signal(is_open, |&open| {
                    if open { Display::Flex } else { Display::None }
                }))
                .pl(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.content_padding_x)
                }))
                .pr(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.content_padding_x)
                }))
                .pt(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.content_padding_y)
                }))
                .pb(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.content_padding_y)
                }))
                .bg(Property::from_signal(visual, |v| {
                    Background::Fixed(v.content_bg.clone())
                }))
                .text_color(Property::from_signal(visual, |v| v.content_fg))
                .text_size(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.content_font_size)
                }))
                .role(Role::Region)
                .track_semantics(content_sem)
                .labelled_by(trigger_sem)
                .child(item.content);

            let is_last = index + 1 == item_count;
            let bottom_border = cx
                .derived(move |r| {
                    let v = r.read(visual)?;
                    if v.item_border_width.get() > 0.0 {
                        return Ok((v.item_border_width, v.item_border_style));
                    }
                    let rv = r.read(root_visual)?;
                    if is_last && rv.hide_last_divider {
                        return Ok((px(0.0), BorderStyle::None));
                    }
                    if v.item_divider_width.get() > 0.0 {
                        Ok((v.item_divider_width, BorderStyle::Solid))
                    } else {
                        Ok((px(0.0), BorderStyle::None))
                    }
                })
                .expect("accordion item bottom border");

            let mut item_box = div()
                .w_full()
                .flex()
                .flex_col()
                .items_stretch()
                .rounded(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.item_radius)
                }))
                .bg(Property::from_signal(visual, |v| {
                    Background::Fixed(v.item_bg.clone())
                }))
                .border(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.item_border_width)
                }))
                .border_style(Property::from_signal(visual, |v| v.item_border_style))
                .border_color(Property::from_signal(visual, |v| v.item_border_color))
                .border_b(Property::from_signal(bottom_border, |(w, _)| {
                    AbsoluteLength::from(*w)
                }))
                .border_bottom_style(Property::from_signal(bottom_border, |(_, st)| *st))
                .shadow(Property::from_signal(visual, |v| v.item_shadows.clone()));
            item_box = attach_surface_backdrop(item_box, visual, |v| v.item_backdrop.as_ref(), cx)
                .child(trigger)
                .child(region);

            container = container.child(item_box);
        }

        container.style().refine(&self.user_style);
        if let Some(decorator) = self.decorator {
            return decorator(container, cx).unwrap_or_else(|_| div().w(px(0.0)).into_element());
        }
        container.into_element()
    }
}

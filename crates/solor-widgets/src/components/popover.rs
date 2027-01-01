//! Anchored floating content popover ([`Popover`]) for filters, forms, and inspector cards.
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use crate::{Interactive, Pressable};
use anyhow::Result;
use solor::{
    AnchorHandle, AnchorOptions, AnyElement, Context, Div, Fill, FocusHandle, IntoElement, Length,
    Overlay, OverlayAlignment, OverlayPlacement, ParentElement, Pixels, ReadContext, Render, Rgba,
    ScrollHandle, SharedString, Signal, Styled, Transition, TransitionProperty, component, div,
    keyboard::{Key, NamedKey},
    percent,
    platform::SurfaceRect,
    px,
    semantics::Role,
    style::{Background, BorderStyle, Cursor, PointerEvents, Property, StyleRefinement, Transform},
    text,
};

use super::{
    Button, ThemedScrollbar,
    shared::{
        EntranceMotion, PopupMorphSpring, PopupMorphTarget, PopupOpeningMode, key_context,
        paint_morphed_surface_chrome, placement_entrance_transform, relative_trigger_box,
    },
};
use crate::{
    appearance::{
        FocusRingStyle, PopoverSpec, PopoverStyle, WidgetThemeRuntime, resolve_widget_theme,
    },
    icon::{BuiltinIcon, IconContext, IconSource, WidgetIcons, resolve_icons},
    style::ControlSize,
};

type OpenChangeCallback = Rc<dyn Fn(bool, &mut Context<'_>) -> Result<()>>;
type TriggerFactory = Box<dyn FnOnce(PopoverTrigger) -> AnyElement>;
type ContentFactory = Rc<dyn Fn(PopoverTrigger) -> AnyElement>;
type PopoverStyleFn = Rc<dyn Fn(&mut PopoverStyle)>;
type PopoverStyleCxFn = Rc<dyn Fn(&mut PopoverStyle, &ReadContext<'_>) -> Result<()>>;
type PopoverDecoratorFn = Rc<dyn Fn(Div, &mut Context<'_>) -> Div>;

/// Handle passed to [`Popover`] trigger and content builders to inspect or update open state.
#[derive(Clone)]
pub struct PopoverTrigger {
    effective_open: Signal<bool>,
    set_open: OpenChangeCallback,
}

impl PopoverTrigger {
    /// Returns the reactive boolean signal indicating whether the popover is currently open.
    pub fn open(&self) -> Signal<bool> {
        self.effective_open
    }

    /// Opens the popover if closed or closes it if open.
    pub fn toggle(&self, cx: &mut Context<'_>) -> Result<()> {
        let cur = *cx.read(self.effective_open)?;
        (self.set_open)(!cur, cx)
    }

    /// Opens the popover.
    pub fn open_popover(&self, cx: &mut Context<'_>) -> Result<()> {
        (self.set_open)(true, cx)
    }

    /// Closes the popover.
    pub fn close(&self, cx: &mut Context<'_>) -> Result<()> {
        (self.set_open)(false, cx)
    }
}

#[derive(Clone, Debug, PartialEq)]
struct PopoverVisual {
    style: PopoverStyle,
    focus_ring: FocusRingStyle,
    animations_enabled: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct PopoverCloseVisual {
    size: Pixels,
    radius: Pixels,
    bg: Fill,
    fg: Rgba,
    focus_ring: FocusRingStyle,
}

enum PopoverTriggerKind {
    Default {
        label: Property<SharedString>,
        variant: Option<String>,
        icon: Option<IconSource>,
    },
    Custom(RefCell<Option<TriggerFactory>>),
}

/// Anchored floating popover displaying rich interactive content near its trigger.
pub struct Popover {
    trigger: PopoverTriggerKind,
    content: ContentFactory,
    title: Option<Property<SharedString>>,
    description: Option<Property<SharedString>>,
    show_close_button: bool,
    placement: OverlayPlacement,
    alignment: OverlayAlignment,
    gap: Pixels,
    max_width: Pixels,
    max_height: Pixels,
    open: Option<Signal<bool>>,
    on_open_change: Option<OpenChangeCallback>,
    close_on_escape: bool,
    close_on_outside_click: bool,
    consume_outside_click: bool,
    disabled: Property<bool>,
    size: Option<ControlSize>,
    variant: Option<String>,
    icons: WidgetIcons,
    accessible_label: Option<Property<SharedString>>,
    focus_handle: Option<FocusHandle>,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_override: Option<PopoverStyleFn>,
    style_cx_override: Option<PopoverStyleCxFn>,
    decorator: Option<PopoverDecoratorFn>,
    transition_duration: Duration,
}

impl Popover {
    /// Creates a popover with a built-in [`Button`] trigger displaying `label`.
    pub fn new<T: IntoElement>(
        label: impl Into<Property<SharedString>>,
        content: impl Fn(PopoverTrigger) -> T + 'static,
    ) -> Self {
        Self::with_trigger(
            PopoverTriggerKind::Default {
                label: label.into(),
                variant: None,
                icon: None,
            },
            content,
        )
    }

    /// Creates a popover driven by a caller-supplied trigger element constructed with [`PopoverTrigger`].
    pub fn custom<T: IntoElement, C: IntoElement>(
        trigger: impl FnOnce(PopoverTrigger) -> T + 'static,
        content: impl Fn(PopoverTrigger) -> C + 'static,
    ) -> Self {
        let boxed: TriggerFactory = Box::new(move |handle| trigger(handle).into_element());
        Self::with_trigger(
            PopoverTriggerKind::Custom(RefCell::new(Some(boxed))),
            content,
        )
    }

    fn with_trigger<C: IntoElement>(
        trigger: PopoverTriggerKind,
        content: impl Fn(PopoverTrigger) -> C + 'static,
    ) -> Self {
        Self {
            trigger,
            content: Rc::new(move |handle| content(handle).into_element()),
            title: None,
            description: None,
            show_close_button: false,
            placement: OverlayPlacement::Below,
            alignment: OverlayAlignment::Start,
            gap: px(6.0),
            max_width: px(360.0),
            max_height: px(420.0),
            open: None,
            on_open_change: None,
            close_on_escape: true,
            close_on_outside_click: true,
            consume_outside_click: true,
            disabled: false.into(),
            size: None,
            variant: None,
            icons: WidgetIcons::default(),
            accessible_label: None,
            focus_handle: None,
            theme: None,
            user_style: StyleRefinement::default(),
            style_override: None,
            style_cx_override: None,
            decorator: None,
            transition_duration: Duration::from_millis(120),
        }
    }

    /// Selects the recipe variant passed to the built-in trigger [`Button`] (ignored by [`Self::custom`]).
    pub fn trigger_variant(mut self, variant: impl Into<String>) -> Self {
        if let PopoverTriggerKind::Default { variant: slot, .. } = &mut self.trigger {
            *slot = Some(variant.into());
        }
        self
    }

    /// Places a leading icon on the built-in trigger [`Button`] (ignored by [`Self::custom`]).
    pub fn trigger_icon(mut self, icon: impl Into<IconSource>) -> Self {
        if let PopoverTriggerKind::Default { icon: slot, .. } = &mut self.trigger {
            *slot = Some(icon.into());
        }
        self
    }

    /// Sets an optional header title displayed at the top of the popover.
    pub fn title(mut self, title: impl Into<Property<SharedString>>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Sets an optional descriptive subtitle displayed under [`Self::title`].
    pub fn description(mut self, description: impl Into<Property<SharedString>>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Controls whether a top-right dismiss button is shown inside the popover (`false` by default).
    pub fn show_close_button(mut self, show: bool) -> Self {
        self.show_close_button = show;
        self
    }

    /// Sets the preferred side of the trigger where the popover opens (`Below` by default).
    pub fn placement(mut self, placement: OverlayPlacement) -> Self {
        self.placement = placement;
        self
    }

    /// Sets cross-axis alignment against the trigger edge (`Start` by default).
    pub fn alignment(mut self, alignment: OverlayAlignment) -> Self {
        self.alignment = alignment;
        self
    }

    /// Sets spacing between the trigger and the popover along the placement axis (`6px` by default).
    pub fn gap(mut self, gap: Pixels) -> Self {
        self.gap = gap.max(px(0.0));
        self
    }

    /// Sets the maximum width of the popover panel (`360px` by default).
    pub fn max_width(mut self, width: Pixels) -> Self {
        self.max_width = width.max(px(120.0));
        self
    }

    /// Sets the maximum height of the popover panel before scrolling (`420px` by default).
    pub fn max_height(mut self, height: Pixels) -> Self {
        self.max_height = height.max(px(80.0));
        self
    }

    /// Binds an external boolean signal controlling whether the popover is open.
    pub fn open(mut self, open: Signal<bool>) -> Self {
        self.open = Some(open);
        self
    }

    /// Registers a callback invoked whenever user interaction opens or closes the popover.
    pub fn on_open_change(
        mut self,
        handler: impl Fn(bool, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_open_change = Some(Rc::new(handler));
        self
    }

    /// Controls whether pressing `Escape` dismisses the popover (`true` by default).
    pub fn close_on_escape(mut self, close: bool) -> Self {
        self.close_on_escape = close;
        self
    }

    /// Controls whether clicking outside the popover dismisses it (`true` by default).
    pub fn close_on_outside_click(mut self, close: bool) -> Self {
        self.close_on_outside_click = close;
        self
    }

    /// Controls whether an outside click that dismisses the popover is consumed (`true` by default).
    pub fn consume_outside_click(mut self, consume: bool) -> Self {
        self.consume_outside_click = consume;
        self
    }

    /// Controls whether the built-in trigger ignores user interaction.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Applies a [`ControlSize`] density layer (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = Some(size);
        self
    }

    /// Selects a named variant (`"default"` or `"compact"`).
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        self.variant = Some(name.into());
        self
    }

    /// Overrides the [`WidgetThemeRuntime`] instead of reading the nearest ancestor
    /// [`crate::provide_widget_theme`].
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Customizes the resolved [`PopoverStyle`] in pure Rust.
    pub fn style_with(mut self, f: impl Fn(&mut PopoverStyle) + 'static) -> Self {
        self.style_override = Some(Rc::new(f));
        self
    }

    /// Customizes the resolved [`PopoverStyle`] with reactive [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut PopoverStyle, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_cx_override = Some(Rc::new(f));
        self
    }

    /// Applies a structural or custom-paint decorator to the floating popover panel [`Div`].
    pub fn decorate(mut self, f: impl Fn(Div, &mut Context<'_>) -> Div + 'static) -> Self {
        self.decorator = Some(Rc::new(f));
        self
    }

    /// Overrides hover/open state transition duration.
    pub fn transition_duration(mut self, duration: Duration) -> Self {
        self.transition_duration = duration;
        self
    }

    /// Overrides built-in icons (close button glyph).
    pub fn icons(mut self, icons: WidgetIcons) -> Self {
        self.icons = icons;
        self
    }

    /// Sets an explicit accessible label on the floating popover surface.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Attaches an external [`FocusHandle`] to the built-in trigger button.
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }
}

impl Styled for Popover {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for Popover {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_runtime = resolve_widget_theme(cx, self.theme);
        let resolved_icons = Rc::new(resolve_icons(cx, &self.icons));
        let variant: Option<Rc<str>> = self.variant.map(Rc::from);
        let size = self.size.unwrap_or(ControlSize::Md);
        let style_override = self.style_override;
        let style_cx_override = self.style_cx_override;
        let decorator = self.decorator;
        let user_style = Rc::new(self.user_style);

        let internal_open = cx.signal(false);
        let effective_open = self.open.unwrap_or(internal_open);
        let on_open_change = self.on_open_change;
        let set_open: OpenChangeCallback = Rc::new(move |next, cx| {
            let cur = *cx.read(effective_open)?;
            if cur != next {
                cx.set(effective_open, next)?;
                if let Some(cb) = &on_open_change {
                    cb(next, cx)?;
                }
            }
            Ok(())
        });

        let trigger_handle = PopoverTrigger {
            effective_open,
            set_open: Rc::clone(&set_open),
        };

        let anchor = AnchorHandle::new();
        let disabled_prop = self.disabled;
        let title = self.title;
        let description = self.description;
        let show_close_button = self.show_close_button;
        let max_width = self.max_width;
        let max_height = self.max_height;
        let transition_duration = self.transition_duration;
        let placement = self.placement;
        let alignment = self.alignment;
        let content_factory = self.content;

        let default_label: Property<SharedString> = match &self.trigger {
            PopoverTriggerKind::Default { label, .. } => label.clone(),
            PopoverTriggerKind::Custom(_) => SharedString::from("Popover").into(),
        };
        let panel_label = self
            .accessible_label
            .or_else(|| title.clone())
            .unwrap_or(default_label);

        let exiting = cx.signal(false);
        let trigger_bounds: Rc<Cell<Option<SurfaceRect>>> = Rc::new(Cell::new(None));
        let trigger_fx = cx.signal((1.0_f32, 0.0_f32, 0.0_f32));
        let mounted = cx
            .derived(move |r| {
                let is_open = *r.read(effective_open)?;
                let is_exiting = *r.read(exiting)?;
                Ok(is_open || is_exiting)
            })
            .expect("popover mounted");

        let popup_overlay = Overlay::new(Property::from_signal(mounted, |&v| v), {
            let resolved_icons = Rc::clone(&resolved_icons);
            let set_open = Rc::clone(&set_open);
            let trigger_handle = trigger_handle.clone();
            let trigger_bounds = Rc::clone(&trigger_bounds);
            move || {
                let variant = variant.clone();
                let style_override = style_override.clone();
                let style_cx_override = style_cx_override.clone();
                let decorator = decorator.clone();
                let user_style = Rc::clone(&user_style);
                let resolved_icons = Rc::clone(&resolved_icons);
                let set_open = Rc::clone(&set_open);
                let trigger_handle = trigger_handle.clone();
                let content_factory = Rc::clone(&content_factory);
                let title = title.clone();
                let description = description.clone();
                let panel_label = panel_label.clone();
                let trigger_bounds = Rc::clone(&trigger_bounds);

                component(move |cx| {
                    let focus_visible = cx.signal(false);
                    let visual = cx
                        .derived(move |r| {
                            let is_focus = *r.read(focus_visible)?;
                            let spec = PopoverSpec {
                                variant: variant.as_deref(),
                                size,
                            };
                            let (mut resolved, reduced) = match theme_runtime {
                                Some(rt) => {
                                    let st = r.read(rt.state_signal())?;
                                    (st.theme.popover_style(spec), st.reduced_motion)
                                }
                                None => (PopoverStyle::unstyled(spec), false),
                            };
                            if let Some(f) = &style_override {
                                f(&mut resolved);
                            }
                            if let Some(f) = &style_cx_override {
                                f(&mut resolved, r)?;
                            }
                            let focus_ring = if is_focus {
                                resolved.focus_ring
                            } else {
                                FocusRingStyle::NONE
                            };
                            Ok(PopoverVisual {
                                style: resolved,
                                focus_ring,
                                animations_enabled: !reduced && !transition_duration.is_zero(),
                            })
                        })
                        .expect("popover visual");

                    let (use_spring, animations_enabled) = {
                        let initial = cx.read(visual).expect("popover visual");
                        (initial.style.spring_motion, initial.animations_enabled)
                    };
                    let timing = if animations_enabled {
                        transition_duration
                    } else {
                        Duration::ZERO
                    };
                    let entrance =
                        (!use_spring).then(|| EntranceMotion::new(cx, animations_enabled, timing));
                    let spring = use_spring.then(|| {
                        PopupMorphSpring::new(
                            cx,
                            effective_open,
                            exiting,
                            Some(trigger_fx),
                            PopupOpeningMode::Morph,
                            animations_enabled,
                        )
                    });
                    let panel_bounds: Rc<Cell<Option<SurfaceRect>>> = Rc::new(Cell::new(None));

                    let scroll_handle = ScrollHandle::new();

                    let mut panel = div()
                        .max_w(max_width)
                        .max_h(max_height)
                        .relative()
                        .pointer_events(Property::from_signal(effective_open, |&o| {
                            if o {
                                PointerEvents::Auto
                            } else {
                                PointerEvents::None
                            }
                        }))
                        .bind_base_style(visual, true, move |v, s| {
                            let st = &v.style;
                            let mut styled = s
                                .min_w(st.min_width)
                                .rounded(st.radius)
                                .border(st.border_width)
                                .border_style(if st.border_width.get() > 0.0 {
                                    st.border_style
                                } else {
                                    BorderStyle::None
                                })
                                .border_color(if use_spring {
                                    solor::rgba(0)
                                } else {
                                    st.border_color
                                })
                                .bg(Background::Fixed(if use_spring {
                                    solor::Fill::Solid(solor::rgba(0))
                                } else {
                                    st.bg.clone()
                                }))
                                .outline_style(v.focus_ring.style)
                                .outline_width(v.focus_ring.width)
                                .outline_offset(v.focus_ring.offset)
                                .outline_color(v.focus_ring.color);
                            if !use_spring {
                                styled = styled.shadow(Rc::clone(&st.shadows));
                            }
                            styled
                        })
                        .flex()
                        .flex_col()
                        .items_stretch()
                        .focusable()
                        .auto_focus()
                        .key_context(key_context::POPOVER)
                        .role(Role::Dialog)
                        .label(panel_label)
                        .on_focus_visible(move |vis, cx| cx.set(focus_visible, vis))
                        .on_blur(move |cx| cx.set(focus_visible, false));
                    if let Some(sp) = spring.clone() {
                        let sample_sig = sp.sample();
                        let panel_bounds_paint = Rc::clone(&panel_bounds);
                        let trigger_bounds_paint = Rc::clone(&trigger_bounds);
                        let panel_bounds_step = Rc::clone(&panel_bounds);
                        let trigger_bounds_step = Rc::clone(&trigger_bounds);
                        panel = panel
                            .paint(move |paint_cx| {
                                let pb = paint_cx.view_bounds();
                                panel_bounds_paint.set(Some(pb));
                                let v = paint_cx.read(visual)?;
                                let sample = *paint_cx.read(sample_sig)?;
                                let (panel_box, trig_box) = relative_trigger_box(
                                    pb,
                                    trigger_bounds_paint.get(),
                                    placement,
                                    alignment,
                                );
                                let geom =
                                    sample.evaluate(panel_box, trig_box, v.style.radius.get());
                                paint_morphed_surface_chrome(
                                    paint_cx,
                                    geom.origin,
                                    geom.size,
                                    px(geom.radius),
                                    &v.style.shadows,
                                    geom.shadow_fade,
                                    &v.style.bg,
                                    v.style.border_width,
                                    v.style.border_style,
                                    v.style.border_color,
                                    geom.glass_fade,
                                    |cx| {
                                        if let Some(backdrop) = &v.style.backdrop {
                                            backdrop.paint_in_morphed(
                                                cx,
                                                geom.origin,
                                                geom.size,
                                                Some(geom.shader_radius),
                                                None,
                                                geom.glass_fade,
                                            )?;
                                        }
                                        Ok(())
                                    },
                                )
                            })
                            .on_frame_when(sp.needs_tick(cx), move |now, cx| {
                                let r = cx.read(visual)?.style.radius.get();
                                sp.step(
                                    now,
                                    PopupMorphTarget {
                                        panel: panel_bounds_step.get(),
                                        trigger: trigger_bounds_step.get(),
                                        placement,
                                        alignment,
                                        panel_radius: r,
                                    },
                                    cx,
                                )
                            });
                    } else if let Some(ent) = entrance {
                        panel = panel
                            .opacity(Property::from_signal(ent.progress(), |&p| p))
                            .transform(Property::from_signal(ent.progress(), move |&p| {
                                placement_entrance_transform(placement, p, 6.0)
                            }))
                            .on_frame_when(ent.active(), move |now, cx| ent.step(now, cx));
                        panel = crate::appearance::attach_surface_backdrop(
                            panel,
                            visual,
                            |v| v.style.backdrop.as_ref(),
                            cx,
                        );
                    }

                    let mut viewport = div()
                        .flex()
                        .flex_col()
                        .items_stretch()
                        .flex_1()
                        .min_h(px(0.0))
                        .overflow_y_scroll()
                        .track_scroll(&scroll_handle)
                        .bind_base_style(visual, true, |v, s| {
                            let st = &v.style;
                            s.pt(st.padding.top)
                                .pb(st.padding.bottom)
                                .pl(st.padding.left)
                                .pr(st.padding.right)
                                .gap(st.gap)
                        });
                    if let Some(sp) = spring {
                        let pose_sig = sp.content_pose();
                        let active_sig = sp.active();
                        let content_tr = cx
                            .derived(move |r| {
                                if !*r.read(active_sig)? {
                                    Ok(Rc::from([]))
                                } else {
                                    let (tx, ty, sx, sy, _) = *r.read(pose_sig)?;
                                    Ok(Rc::from([
                                        Transform::Translate(px(tx).into(), px(ty).into()),
                                        Transform::Scale(sx, sy),
                                    ]))
                                }
                            })
                            .expect("popover content transform");
                        viewport = viewport
                            .transform_origin_x(percent(50.0))
                            .transform_origin_y(percent(50.0))
                            .opacity(Property::from_signal(pose_sig, |&(_, _, _, _, op)| op))
                            .transform(Property::from_signal(content_tr, Clone::clone));
                    }

                    let has_header = title.is_some() || description.is_some() || show_close_button;
                    if has_header {
                        let mut text_col = div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.0))
                            .bind_base_style(visual, true, |v, s| s.gap(v.style.header_gap));
                        if let Some(title_prop) = title {
                            text_col = text_col.child(text(title_prop).bind_base_style(
                                visual,
                                true,
                                |v, s| {
                                    let st = &v.style;
                                    s.text_size(st.title_size)
                                        .font_weight(st.title_weight)
                                        .text_color(st.title_color)
                                },
                            ));
                        }
                        if let Some(desc_prop) = description {
                            text_col = text_col.child(text(desc_prop).bind_base_style(
                                visual,
                                true,
                                |v, s| {
                                    let st = &v.style;
                                    s.text_size(st.description_size)
                                        .font_weight(st.description_weight)
                                        .text_color(st.description_color)
                                },
                            ));
                        }

                        let mut header_row = div()
                            .flex()
                            .items_start()
                            .justify_between()
                            .gap(px(10.0))
                            .flex_shrink(0.0)
                            .child(text_col);

                        if show_close_button {
                            let close_hovered = cx.signal(false);
                            let close_pressed = cx.signal(false);
                            let close_focus_visible = cx.signal(false);
                            let close_visual = cx
                                .derived(move |r| {
                                    let st = &r.read(visual)?.style;
                                    let hov = *r.read(close_hovered)?;
                                    let prs = *r.read(close_pressed)?;
                                    let foc = *r.read(close_focus_visible)?;
                                    Ok(PopoverCloseVisual {
                                        size: st.close_size,
                                        radius: st.close_radius,
                                        bg: Fill::Solid(if prs {
                                            st.close_press_bg
                                        } else if hov {
                                            st.close_hover_bg
                                        } else {
                                            st.close_bg
                                        }),
                                        fg: if hov || prs {
                                            st.close_hover_fg
                                        } else {
                                            st.close_fg
                                        },
                                        focus_ring: if foc {
                                            st.close_focus_ring
                                        } else {
                                            FocusRingStyle::NONE
                                        },
                                    })
                                })
                                .expect("popover close visual");
                            let icon_fg = cx
                                .derived(move |r| Ok(r.read(close_visual)?.fg))
                                .expect("popover close icon color");
                            let clear_icon = resolved_icons.resolve(BuiltinIcon::Clear).render(
                                &IconContext {
                                    size: Length::from(px(13.0)).into(),
                                    color: icon_fg,
                                },
                                cx,
                            );
                            let press_close = Pressable::new({
                                let set_open = Rc::clone(&set_open);
                                move |cx| set_open(false, cx)
                            })
                            .pressed_signal(close_pressed);

                            header_row = header_row.child(
                                div()
                                    .bind_base_style(close_visual, true, |v, s| {
                                        s.w(v.size)
                                            .h(v.size)
                                            .rounded(v.radius)
                                            .bg(Background::Fixed(v.bg.clone()))
                                            .outline_style(v.focus_ring.style)
                                            .outline_width(v.focus_ring.width)
                                            .outline_offset(v.focus_ring.offset)
                                            .outline_color(v.focus_ring.color)
                                    })
                                    .cursor(Cursor::Pointer)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .flex_shrink(0.0)
                                    .transition(
                                        [TransitionProperty::BackgroundColor],
                                        Transition::new(timing),
                                    )
                                    .role(Role::Button)
                                    .label("Close")
                                    .pressable(press_close)
                                    .on_hover(move |entered, cx| cx.set(close_hovered, entered))
                                    .on_focus_visible(move |vis, cx| {
                                        cx.set(close_focus_visible, vis)
                                    })
                                    .on_blur(move |cx| cx.set(close_focus_visible, false))
                                    .child(clear_icon),
                            );
                        }

                        viewport = viewport.child(header_row);
                    }

                    viewport = viewport.child(
                        div()
                            .flex()
                            .flex_col()
                            .items_stretch()
                            .bind_base_style(visual, true, |v, s| s.gap(v.style.body_gap))
                            .text_color(Property::from_signal(visual, |v| v.style.body_color))
                            .child(content_factory(trigger_handle)),
                    );

                    panel = panel.child(viewport).child(
                        ThemedScrollbar::vertical(&scroll_handle)
                            .variant("thin")
                            .overlay_vertical(px(4.0), px(4.0), px(2.0)),
                    );

                    if let Some(decorator) = decorator {
                        panel = decorator(panel, cx);
                    }
                    panel.style().refine(&user_style);
                    panel
                })
            }
        })
        .anchored(
            anchor,
            AnchorOptions::new()
                .placement(self.placement)
                .alignment(self.alignment)
                .gap(self.gap)
                .viewport_padding(px(8.0))
                .flip(true)
                .clamp(true),
        )
        .restore_focus(true)
        .dismiss_on_escape(self.close_on_escape)
        .dismiss_on_outside_pointer(self.close_on_outside_click)
        .consume_outside_pointer(self.consume_outside_click)
        .on_dismiss({
            let set_open = Rc::clone(&set_open);
            move |cx| set_open(false, cx)
        });

        let trigger_el = match self.trigger {
            PopoverTriggerKind::Default {
                label,
                variant,
                icon,
            } => {
                let mut button = Button::new(label)
                    .disabled(disabled_prop.clone())
                    .selected(Property::from_signal(effective_open, |&open| open))
                    .expanded(Property::from_signal(effective_open, |&open| open))
                    .transition_duration(self.transition_duration)
                    .popup_handoff(trigger_fx)
                    .on_key_down({
                        let disabled_prop = disabled_prop.clone();
                        let set_open = Rc::clone(&set_open);
                        move |event, cx| {
                            if disabled_prop.read_in(cx)? || *cx.read(effective_open)? {
                                return Ok(());
                            }
                            if matches!(
                                event.key,
                                Key::Named(NamedKey::ArrowDown | NamedKey::ArrowUp)
                            ) {
                                set_open(true, cx)?;
                                cx.prevent_default();
                            }
                            Ok(())
                        }
                    })
                    .on_press({
                        let set_open = Rc::clone(&set_open);
                        let disabled_prop = disabled_prop.clone();
                        move |cx| {
                            if disabled_prop.read_in(cx)? {
                                return Ok(());
                            }
                            let cur = *cx.read(effective_open)?;
                            set_open(!cur, cx)
                        }
                    });
                if let Some(handle) = self.focus_handle {
                    button = button.focus_handle(handle);
                }
                if let Some(size) = self.size {
                    button = button.size(size);
                }
                if let Some(variant) = variant {
                    button = button.variant(variant);
                }
                if let Some(icon) = icon {
                    button = button.icon(icon);
                }
                button.into_element()
            }
            PopoverTriggerKind::Custom(make) => {
                let func = make.borrow_mut().take().expect("popover custom trigger");
                div()
                    .opacity(Property::from_signal(trigger_fx, |&(vis, _, _)| {
                        vis.clamp(0.0, 1.0)
                    }))
                    .child(func(trigger_handle))
                    .into_element()
            }
        };

        div()
            .flex()
            .items_center()
            .flex_shrink(0.0)
            .track_anchor(anchor)
            .paint(move |paint_cx| {
                trigger_bounds.set(Some(paint_cx.view_bounds()));
                Ok(())
            })
            .child(trigger_el)
            .overlay(popup_overlay)
    }
}

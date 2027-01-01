//! Connected [`ButtonGroup`] and [`SplitButton`] widgets styled through [`crate::WidgetTheme`].
use std::{cell::RefCell, rc::Rc, time::Duration};

use crate::{Interactive, Pressable};
use anyhow::Result;
use solor::{
    Context, Div, Fill, IntoElement, Length, ReadContext, Render, SharedString, Signal, Styled,
    Transition, TransitionProperty, div,
    layout::Origin,
    px,
    semantics::Role,
    style::{Background, BorderStyle, Cursor, PointerEvents, Property, StyleRefinement},
    text,
};

use super::{
    interaction::LazyFeedback,
    shared::{
        FrameClock, IntoValueBinding, SPRING_BUTTON_PRESS_IN, SPRING_BUTTON_PRESS_OUT,
        SPRING_HOVER_X, SPRING_HOVER_Y, SpringState, ValueBinding,
    },
};
use crate::{
    appearance::{
        ButtonGroupChrome, ButtonGroupItemStyle, ButtonGroupSlot, ButtonGroupSpec,
        ButtonGroupState, WidgetThemeRuntime, resolve_widget_theme,
    },
    icon::{BuiltinIcon, IconContext, IconSource, WidgetIcons, resolve_icons},
    style::ControlSize,
};

type ChangeCallback<T> = Rc<dyn Fn(&T, &mut Context<'_>) -> Result<()>>;
type OpenChangeCallback = Rc<dyn Fn(bool, &mut Context<'_>) -> Result<()>>;
type PressCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;
type GroupItemStyleFn = Rc<dyn Fn(&mut ButtonGroupItemStyle, ButtonGroupState)>;
type GroupItemStyleCxFn =
    Rc<dyn Fn(&mut ButtonGroupItemStyle, ButtonGroupState, &ReadContext<'_>) -> Result<()>>;
type GroupDecoratorFn = Box<dyn FnOnce(Div, &mut Context<'_>) -> Div>;

/// A single item inside a [`ButtonGroup`].
#[derive(Clone)]
pub struct ButtonGroupItem<T> {
    value: T,
    label: Property<SharedString>,
    icon: Option<IconSource>,
    disabled: bool,
}

impl<T> ButtonGroupItem<T> {
    /// Creates a new button group item with its selection `value` and visible `label`.
    pub fn new(value: T, label: impl Into<Property<SharedString>>) -> Self {
        Self {
            value,
            label: label.into(),
            icon: None,
            disabled: false,
        }
    }

    /// Adds a leading monochrome icon to this item.
    pub fn icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Marks this item as non-interactive.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// Connected single-choice toggle button group styled by [`crate::WidgetTheme`].
pub struct ButtonGroup<T: Clone + PartialEq + 'static> {
    selected: Signal<T>,
    items: Vec<ButtonGroupItem<T>>,
    variant: Option<String>,
    selected_variant: Option<String>,
    size: ControlSize,
    disabled: Property<bool>,
    on_change: Option<ChangeCallback<T>>,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    item_override: Option<GroupItemStyleFn>,
    item_cx_override: Option<GroupItemStyleCxFn>,
    decorator: Option<GroupDecoratorFn>,
}

impl<T: Clone + PartialEq + 'static> ButtonGroup<T> {
    /// Creates a connected button group bound to `selected`.
    pub fn new(selected: Signal<T>, items: impl IntoIterator<Item = ButtonGroupItem<T>>) -> Self {
        Self {
            selected,
            items: items.into_iter().collect(),
            variant: None,
            selected_variant: None,
            size: ControlSize::Md,
            disabled: Property::from(false),
            on_change: None,
            theme: None,
            user_style: StyleRefinement::default(),
            item_override: None,
            item_cx_override: None,
            decorator: None,
        }
    }

    /// Selects the variant used for unselected items (defaults to theme default).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Selects the variant used for the selected item (defaults to theme default).
    pub fn selected_variant(mut self, variant: impl Into<String>) -> Self {
        self.selected_variant = Some(variant.into());
        self
    }

    /// Sets the [`ControlSize`] preset applied to every item in the group.
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Disables the entire button group reactively.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Registers a callback invoked whenever the user selects a new item.
    pub fn on_change(mut self, f: impl Fn(&T, &mut Context<'_>) -> Result<()> + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }

    /// Binds this button group to an explicit [`WidgetThemeRuntime`].
    pub fn theme(mut self, theme: WidgetThemeRuntime) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Customizes each segment's [`ButtonGroupItemStyle`] based on live [`ButtonGroupState`].
    pub fn style_with(
        mut self,
        f: impl Fn(&mut ButtonGroupItemStyle, ButtonGroupState) + 'static,
    ) -> Self {
        self.item_override = Some(Rc::new(f));
        self
    }

    /// Customizes each segment's [`ButtonGroupItemStyle`] with reactive [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut ButtonGroupItemStyle, ButtonGroupState, &ReadContext<'_>) -> Result<()>
        + 'static,
    ) -> Self {
        self.item_cx_override = Some(Rc::new(f));
        self
    }

    /// Applies a structural or custom-paint decorator to the group row [`Div`].
    pub fn decorate(mut self, f: impl FnOnce(Div, &mut Context<'_>) -> Div + 'static) -> Self {
        self.decorator = Some(Box::new(f));
        self
    }
}

impl<T: Clone + PartialEq + 'static> Styled for ButtonGroup<T> {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl<T: Clone + PartialEq + 'static> Render for ButtonGroup<T> {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_runtime = resolve_widget_theme(cx, self.theme);
        let count = self.items.len();
        let group_chrome = cx
            .derived(move |r| match theme_runtime {
                Some(rt) => Ok(r.read(rt.state_signal())?.theme.button_group_chrome()),
                None => Ok(ButtonGroupChrome::unstyled()),
            })
            .expect("button group chrome");

        let reduced_motion = theme_runtime
            .and_then(|rt| cx.read(rt.state_signal()).ok().map(|s| s.reduced_motion))
            .unwrap_or(false);

        struct GroupJellyState {
            grow_x: SpringState,
            grow_y: SpringState,
            press: SpringState,
            clock: FrameClock,
        }
        let has_backdrop = cx
            .derived(move |r| Ok(r.read(group_chrome)?.backdrop.is_some()))
            .expect("button group backdrop visibility");
        let has_separator = cx
            .derived(move |r| Ok(r.read(group_chrome)?.separator_height.get() > 0.0))
            .expect("button group separator visibility");
        let group_hovered = cx.signal(false);
        let jelly_pose = cx.signal((1.0_f32, 1.0_f32));
        let jelly_active = cx.signal(false);
        let jelly_settled_for = cx.signal((false, false));
        let jelly_state = Rc::new(RefCell::new(GroupJellyState {
            grow_x: SpringState::settled(0.0),
            grow_y: SpringState::settled(0.0),
            press: SpringState::settled(0.0),
            clock: FrameClock::default(),
        }));

        let mut row = div()
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .bind_base_style(group_chrome, true, |c, s| {
                s.gap(c.gap)
                    .pt(c.padding.top)
                    .pr(c.padding.right)
                    .pb(c.padding.bottom)
                    .pl(c.padding.left)
                    .rounded(c.radius)
                    .bg(Background::Fixed(c.bg.clone()))
                    .shadow(Rc::clone(&c.shadows))
            })
            .role(Role::Group)
            .on_hover(move |entered, cx| cx.set(group_hovered, entered))
            .child_when(has_backdrop, move || {
                div()
                    .absolute()
                    .inset(px(0.0))
                    .pointer_events(PointerEvents::None)
                    .paint(move |paint_cx| {
                        let chrome = paint_cx.read(group_chrome)?;
                        if let Some(backdrop) = &chrome.backdrop {
                            if backdrop.motion.is_some() {
                                let (sx, sy) = *paint_cx.read(jelly_pose)?;
                                backdrop.paint_in_transformed(
                                    paint_cx,
                                    Origin::default(),
                                    paint_cx.size,
                                    backdrop.scale * sx,
                                    backdrop.scale_y.unwrap_or(backdrop.scale) * sy,
                                    None,
                                    1.0,
                                )?;
                            } else {
                                backdrop.paint(paint_cx)?;
                            }
                        }
                        Ok(())
                    })
            });

        let unselected_variant: Option<Rc<str>> = self.variant.map(Rc::from);
        let active_variant: Option<Rc<str>> = self.selected_variant.map(Rc::from);
        let size = self.size;
        let item_override = self.item_override;
        let item_cx_override = self.item_cx_override;
        let mut item_pressed_sigs = Vec::with_capacity(count);
        let mut item_disabled_sigs = Vec::with_capacity(count);

        for (index, item) in self.items.into_iter().enumerate() {
            let slot = if count <= 1 {
                ButtonGroupSlot::Single
            } else if index == 0 {
                ButtonGroupSlot::First
            } else if index + 1 == count {
                ButtonGroupSlot::Last
            } else {
                ButtonGroupSlot::Middle
            };

            let hovered = cx.signal(false);
            let pressed = cx.signal(false);
            let focus_visible = cx.signal(false);
            item_pressed_sigs.push(pressed);

            let selected_sig = self.selected;
            let item_value = item.value.clone();
            let item_disabled = item.disabled;
            let group_disabled = self.disabled.clone();
            let is_selected = cx
                .derived(move |r| Ok(*r.read(selected_sig)? == item_value))
                .expect("button group selected signal");
            let is_disabled = cx
                .derived(move |r| Ok(item_disabled || r.read_prop(&group_disabled)?))
                .expect("button group disabled signal");
            item_disabled_sigs.push(is_disabled);

            let visual = cx
                .derived({
                    let unselected_variant = unselected_variant.clone();
                    let active_variant = active_variant.clone();
                    let item_override = item_override.clone();
                    let item_cx_override = item_cx_override.clone();
                    move |r| {
                        let sel = *r.read(is_selected)?;
                        let dis = *r.read(is_disabled)?;
                        let st = ButtonGroupState {
                            selected: sel,
                            hovered: !dis && *r.read(hovered)?,
                            pressed: !dis && *r.read(pressed)?,
                            focused: !dis && *r.read(focus_visible)?,
                            disabled: dis,
                        };
                        let variant = if sel {
                            active_variant.as_deref()
                        } else {
                            unselected_variant.as_deref()
                        };
                        let spec = ButtonGroupSpec {
                            variant,
                            size,
                            connected_group: true,
                            slot,
                        };
                        let (mut resolved, reduced) = match theme_runtime {
                            Some(rt) => {
                                let state = r.read(rt.state_signal())?;
                                (
                                    state.theme.button_group_item_style(spec, st),
                                    state.reduced_motion,
                                )
                            }
                            None => (ButtonGroupItemStyle::unstyled(spec, st), false),
                        };
                        if reduced {
                            resolved.feedback.animations_enabled = false;
                        }
                        if dis {
                            resolved.feedback.state_opacity = 0.0;
                            resolved.feedback.ripple = None;
                        }
                        if let Some(f) = &item_override {
                            f(&mut resolved, st);
                        }
                        if let Some(f) = &item_cx_override {
                            f(&mut resolved, st, r)?;
                        }
                        Ok(resolved)
                    }
                })
                .expect("button group segment visual");

            let initial = cx.read(visual).expect("segment visual").clone();
            let feedback = LazyFeedback::new(cx);
            let feedback_down = feedback.clone();

            let timing = if !reduced_motion {
                Transition::new(Duration::from_millis(150)).ease_out()
            } else {
                Transition::new(Duration::ZERO)
            };
            let shape_timing = if !reduced_motion {
                initial.shape_transition.unwrap_or(timing)
            } else {
                Transition::new(Duration::ZERO)
            };

            let on_change = self.on_change.clone();
            let click_value = item.value.clone();
            let label = item.label.clone();

            let press_behavior = Pressable::new(move |cx| {
                if *cx.read(is_disabled)? {
                    return Ok(());
                }
                if *cx.read(selected_sig)? != click_value {
                    cx.set(selected_sig, click_value.clone())?;
                    if let Some(cb) = &on_change {
                        cb(&click_value, cx)?;
                    }
                }
                Ok(())
            })
            .pressed_signal(pressed);

            let mut seg = div()
                .relative()
                .overflow_hidden()
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .bind_base_style(visual, true, |v, s| {
                    s.ml(v.collapse_offset)
                        .z_index(v.z_index)
                        .h(v.height)
                        .px(v.padding_x)
                        .gap(v.gap)
                        .bg(Background::Fixed(v.bg.clone()))
                        .border(v.border_width)
                        .border_style(if v.border_width.get() > 0.0 {
                            v.border_style
                        } else {
                            BorderStyle::None
                        })
                        .border_color(v.border_color)
                        .shadow(Rc::clone(&v.shadows))
                        .opacity(v.opacity)
                        .outline_style(v.focus_ring.style)
                        .outline_width(v.focus_ring.width)
                        .outline_offset(v.focus_ring.offset)
                        .outline_color(v.focus_ring.color)
                        .rounded_tl(v.radius.top_left)
                        .rounded_tr(v.radius.top_right)
                        .rounded_br(v.radius.bottom_right)
                        .rounded_bl(v.radius.bottom_left)
                })
                .cursor(Property::from_signal(is_disabled, |d| {
                    if *d {
                        Cursor::NotAllowed
                    } else {
                        Cursor::Pointer
                    }
                }))
                .role(Role::Button)
                .label(label.clone())
                .disabled(Property::from_signal(is_disabled, |d| *d))
                .tab_stop(Property::from_signal(is_disabled, |d| !*d))
                .transition(
                    [
                        TransitionProperty::BackgroundColor,
                        TransitionProperty::BorderColor,
                        TransitionProperty::Opacity,
                        TransitionProperty::BoxShadow,
                    ],
                    timing,
                )
                .transition([TransitionProperty::BorderRadius], shape_timing)
                .on_hover(move |entered, cx| cx.set(hovered, entered))
                .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
                .on_pointer_down(move |event, cx| {
                    if event.is_primary_action() {
                        let spec = cx.read(visual)?.feedback;
                        feedback_down.begin(spec, Some(event.local_position()), cx)?;
                    }
                    Ok(())
                })
                .pressable(press_behavior);

            seg = feedback.attach(
                seg,
                visual,
                |v| v.feedback,
                move |cx| Ok(*cx.read(pressed)?),
                cx,
            );

            if let Some(icon) = item.icon {
                let icon_fg = cx
                    .derived(move |r| Ok(r.read(visual)?.fg))
                    .expect("button group icon fg");
                let icon_ctx = IconContext {
                    size: Property::from(Length::from(px(18.0))),
                    color: icon_fg,
                };
                seg = seg.child(icon.render(&icon_ctx, cx));
            }

            seg = seg.child(
                text(label)
                    .whitespace_nowrap()
                    .bind_base_style(visual, true, |v, s| {
                        s.text_color(v.fg)
                            .text_size(v.font_size)
                            .font_weight(v.font_weight)
                    })
                    .transition([TransitionProperty::TextColor], timing),
            );

            if index > 0 {
                row = row.child_when(has_separator, move || {
                    div()
                        .flex_shrink(0.0)
                        .w(px(1.0))
                        .pointer_events(PointerEvents::None)
                        .bind_base_style(group_chrome, true, |c, s| {
                            s.h(c.separator_height)
                                .bg(Background::Fixed(Fill::Solid(c.separator_color)))
                        })
                });
            }
            row = row.child(seg);
        }

        let any_item_pressed = cx
            .derived(move |r| {
                for &sig in &item_pressed_sigs {
                    if *r.read(sig)? {
                        return Ok(true);
                    }
                }
                Ok(false)
            })
            .expect("button group any pressed");
        let all_disabled = cx
            .derived(move |r| {
                if item_disabled_sigs.is_empty() {
                    return Ok(true);
                }
                for &sig in &item_disabled_sigs {
                    if !*r.read(sig)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            })
            .expect("button group all disabled");
        let jelly_needs_tick = cx
            .derived(move |r| {
                if reduced_motion || *r.read(all_disabled)? {
                    return Ok(false);
                }
                if r.read(group_chrome)?
                    .backdrop
                    .as_ref()
                    .and_then(|b| b.motion)
                    .is_none()
                {
                    return Ok(false);
                }
                let hov = *r.read(group_hovered)?;
                let prs = *r.read(any_item_pressed)?;
                Ok(*r.read(jelly_active)? || (hov || prs, prs) != *r.read(jelly_settled_for)?)
            })
            .expect("button group jelly tick");

        row = row.on_frame_when(jelly_needs_tick, move |now, cx| {
            let Some(motion) = cx
                .read(group_chrome)?
                .backdrop
                .as_ref()
                .and_then(|b| b.motion)
            else {
                jelly_state.borrow_mut().clock.reset();
                cx.set(jelly_pose, (1.0, 1.0))?;
                cx.set(jelly_active, false)?;
                return Ok(());
            };
            let dis = *cx.read(all_disabled)?;
            let prs = !dis && *cx.read(any_item_pressed)?;
            let hov = !dis && *cx.read(group_hovered)? && !prs;
            let target_hov = if hov { 1.0 } else { 0.0 };
            let target_prs = if prs { 1.0 } else { 0.0 };
            let mut st = jelly_state.borrow_mut();
            let dt = st.clock.dt(now);
            if prs {
                st.grow_x.snap(0.0);
                st.grow_y.snap(0.0);
            }
            let ax = st
                .grow_x
                .step(target_hov, SPRING_HOVER_X.0, SPRING_HOVER_X.1, dt);
            let ay = st
                .grow_y
                .step(target_hov, SPRING_HOVER_Y.0, SPRING_HOVER_Y.1, dt);
            let press_sp = if prs {
                SPRING_BUTTON_PRESS_IN
            } else {
                SPRING_BUTTON_PRESS_OUT
            };
            let ap = st.press.step(target_prs, press_sp.0, press_sp.1, dt);
            let moving = ax || ay || ap;
            let hover_gate = (1.0 - st.press.value.clamp(0.0, 1.0)).max(0.0);
            let sx = (1.0
                + (motion.hover_scale_x - 1.0) * st.grow_x.value * hover_gate
                + (motion.press_scale - 1.0).max(0.0) * st.press.value)
                .clamp(0.85, 1.35);
            let sy = (1.0
                + (motion.hover_scale_y - 1.0) * st.grow_y.value * hover_gate
                + (motion.press_scale - 1.0).max(0.0) * st.press.value)
                .clamp(0.85, 1.35);
            if !moving {
                st.clock.reset();
            }
            drop(st);
            cx.set(jelly_pose, (sx, sy))?;
            if !moving {
                cx.set(
                    jelly_settled_for,
                    (!dis && (*cx.read(group_hovered)? || prs), prs),
                )?;
            }
            cx.set(jelly_active, moving)
        });

        if let Some(decorator) = self.decorator {
            row = decorator(row, cx);
        }
        row.style().refine(&self.user_style);
        row
    }
}

/// Split button pairing a leading primary action with a trailing menu trigger, styled by
/// [`crate::WidgetTheme`].
pub struct SplitButton {
    label: Property<SharedString>,
    menu_label: Property<SharedString>,
    icon: Option<IconSource>,
    variant: Option<String>,
    size: ControlSize,
    disabled: Property<bool>,
    open: ValueBinding<bool>,
    on_press: Option<PressCallback>,
    on_menu_press: Option<PressCallback>,
    on_open_change: Option<OpenChangeCallback>,
    icons: WidgetIcons,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    item_override: Option<GroupItemStyleFn>,
    item_cx_override: Option<GroupItemStyleCxFn>,
    decorator: Option<GroupDecoratorFn>,
}

impl SplitButton {
    /// Creates a split button with the leading action `label`.
    pub fn new(label: impl Into<Property<SharedString>>) -> Self {
        Self {
            label: label.into(),
            menu_label: Property::from(SharedString::from_static("More options")),
            icon: None,
            variant: None,
            size: ControlSize::Md,
            disabled: Property::from(false),
            open: false.into_value_binding(),
            on_press: None,
            on_menu_press: None,
            on_open_change: None,
            icons: WidgetIcons::default(),
            theme: None,
            user_style: StyleRefinement::default(),
            item_override: None,
            item_cx_override: None,
            decorator: None,
        }
    }

    /// Adds a leading monochrome icon to the primary action half.
    pub fn icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Sets the accessible label announced for the trailing menu trigger button.
    pub fn menu_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.menu_label = label.into();
        self
    }

    /// Selects the button variant shared by both halves (defaults to `"primary"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Sets the [`ControlSize`] preset for both halves.
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Disables both halves of the split button reactively.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Reflects whether the associated menu is currently open (`Signal<bool>` toggles two-way automatically).
    pub fn open(mut self, open: impl IntoValueBinding<bool>) -> Self {
        self.open = open.into_value_binding();
        self
    }

    /// Registers the callback invoked when the leading primary action is activated.
    pub fn on_press(mut self, f: impl Fn(&mut Context<'_>) -> Result<()> + 'static) -> Self {
        self.on_press = Some(Rc::new(f));
        self
    }

    /// Registers the callback invoked when the trailing menu trigger is activated.
    pub fn on_menu_press(mut self, f: impl Fn(&mut Context<'_>) -> Result<()> + 'static) -> Self {
        self.on_menu_press = Some(Rc::new(f));
        self
    }

    /// Registers a notification invoked with the toggled open state when [`Self::open`] is bound.
    pub fn on_open_change(
        mut self,
        f: impl Fn(bool, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_open_change = Some(Rc::new(f));
        self
    }

    /// Binds this split button to an explicit [`WidgetThemeRuntime`].
    pub fn theme(mut self, theme: WidgetThemeRuntime) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Customizes each half's [`ButtonGroupItemStyle`] based on live [`ButtonGroupState`].
    pub fn style_with(
        mut self,
        f: impl Fn(&mut ButtonGroupItemStyle, ButtonGroupState) + 'static,
    ) -> Self {
        self.item_override = Some(Rc::new(f));
        self
    }

    /// Customizes each half's [`ButtonGroupItemStyle`] with reactive [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut ButtonGroupItemStyle, ButtonGroupState, &ReadContext<'_>) -> Result<()>
        + 'static,
    ) -> Self {
        self.item_cx_override = Some(Rc::new(f));
        self
    }

    /// Applies a structural or custom-paint decorator to the split button container [`Div`].
    pub fn decorate(mut self, f: impl FnOnce(Div, &mut Context<'_>) -> Div + 'static) -> Self {
        self.decorator = Some(Box::new(f));
        self
    }
}

impl Styled for SplitButton {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for SplitButton {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_runtime = resolve_widget_theme(cx, self.theme);
        let resolved_icons = resolve_icons(cx, &self.icons);
        let variant_name: Rc<str> = self.variant.unwrap_or_else(|| "primary".to_string()).into();
        let size = self.size;
        let item_override = self.item_override;
        let item_cx_override = self.item_cx_override;

        let group_chrome = cx
            .derived(move |r| match theme_runtime {
                Some(rt) => Ok(r.read(rt.state_signal())?.theme.button_group_chrome()),
                None => Ok(ButtonGroupChrome::unstyled()),
            })
            .expect("split button group chrome");

        let reduced_motion = theme_runtime
            .and_then(|rt| cx.read(rt.state_signal()).ok().map(|s| s.reduced_motion))
            .unwrap_or(false);

        // Leading primary action half
        let lead_hovered = cx.signal(false);
        let lead_pressed = cx.signal(false);
        let lead_focus = cx.signal(false);
        let lead_disabled = self.disabled.clone();
        let lead_visual = cx
            .derived({
                let variant_name = Rc::clone(&variant_name);
                let item_override = item_override.clone();
                let item_cx_override = item_cx_override.clone();
                move |r| {
                    let dis = r.read_prop(&lead_disabled)?;
                    let st = ButtonGroupState {
                        selected: false,
                        hovered: !dis && *r.read(lead_hovered)?,
                        pressed: !dis && *r.read(lead_pressed)?,
                        focused: !dis && *r.read(lead_focus)?,
                        disabled: dis,
                    };
                    let spec = ButtonGroupSpec {
                        variant: Some(variant_name.as_ref()),
                        size,
                        connected_group: false,
                        slot: ButtonGroupSlot::First,
                    };
                    let (mut resolved, reduced) = match theme_runtime {
                        Some(rt) => {
                            let state = r.read(rt.state_signal())?;
                            (
                                state.theme.button_group_item_style(spec, st),
                                state.reduced_motion,
                            )
                        }
                        None => (ButtonGroupItemStyle::unstyled(spec, st), false),
                    };
                    if reduced {
                        resolved.feedback.animations_enabled = false;
                    }
                    if dis {
                        resolved.feedback.state_opacity = 0.0;
                        resolved.feedback.ripple = None;
                    }
                    if let Some(f) = &item_override {
                        f(&mut resolved, st);
                    }
                    if let Some(f) = &item_cx_override {
                        f(&mut resolved, st, r)?;
                    }
                    Ok(resolved)
                }
            })
            .expect("split button leading visual");

        let lead_initial = cx.read(lead_visual).expect("lead visual").clone();
        let lead_feedback = LazyFeedback::new(cx);
        let lead_feedback_down = lead_feedback.clone();

        let timing = if !reduced_motion {
            Transition::new(Duration::from_millis(150)).ease_out()
        } else {
            Transition::new(Duration::ZERO)
        };
        let shape_timing = if !reduced_motion {
            lead_initial.shape_transition.unwrap_or(timing)
        } else {
            Transition::new(Duration::ZERO)
        };

        let on_press = self.on_press;
        let disabled_for_lead = self.disabled.clone();
        let lead_press = Pressable::new(move |cx| {
            if disabled_for_lead.read_in(cx)? {
                return Ok(());
            }
            if let Some(cb) = &on_press {
                cb(cx)?;
            }
            Ok(())
        })
        .pressed_signal(lead_pressed);

        let mut leading = div()
            .relative()
            .overflow_hidden()
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .bind_base_style(lead_visual, true, |v, s| {
                s.z_index(v.z_index)
                    .h(v.height)
                    .px(v.padding_x)
                    .gap(v.gap)
                    .bg(Background::Fixed(v.bg.clone()))
                    .border(v.border_width)
                    .border_style(if v.border_width.get() > 0.0 {
                        v.border_style
                    } else {
                        BorderStyle::None
                    })
                    .border_color(v.border_color)
                    .shadow(Rc::clone(&v.shadows))
                    .opacity(v.opacity)
                    .outline_style(v.focus_ring.style)
                    .outline_width(v.focus_ring.width)
                    .outline_offset(v.focus_ring.offset)
                    .outline_color(v.focus_ring.color)
                    .rounded_tl(v.radius.top_left)
                    .rounded_tr(v.radius.top_right)
                    .rounded_br(v.radius.bottom_right)
                    .rounded_bl(v.radius.bottom_left)
            })
            .cursor(self.disabled.clone().map(|d| {
                if d {
                    Cursor::NotAllowed
                } else {
                    Cursor::Pointer
                }
            }))
            .role(Role::Button)
            .label(self.label.clone())
            .disabled(self.disabled.clone())
            .tab_stop(self.disabled.clone().map(|d| !d))
            .transition(
                [
                    TransitionProperty::BackgroundColor,
                    TransitionProperty::BorderColor,
                    TransitionProperty::Opacity,
                    TransitionProperty::BoxShadow,
                ],
                timing,
            )
            .transition([TransitionProperty::BorderRadius], shape_timing)
            .on_hover(move |entered, cx| cx.set(lead_hovered, entered))
            .on_focus_visible(move |visible, cx| cx.set(lead_focus, visible))
            .on_pointer_down(move |event, cx| {
                if event.is_primary_action() {
                    let spec = cx.read(lead_visual)?.feedback;
                    lead_feedback_down.begin(spec, Some(event.local_position()), cx)?;
                }
                Ok(())
            })
            .pressable(lead_press);

        leading = lead_feedback.attach(
            leading,
            lead_visual,
            |v| v.feedback,
            move |cx| Ok(*cx.read(lead_pressed)?),
            cx,
        );

        if let Some(icon) = self.icon {
            let icon_fg = cx
                .derived(move |r| Ok(r.read(lead_visual)?.fg))
                .expect("split button icon fg");
            let icon_ctx = IconContext {
                size: Property::from(Length::from(px(18.0))),
                color: icon_fg,
            };
            leading = leading.child(icon.render(&icon_ctx, cx));
        }

        let mut lead_label = text(self.label)
            .whitespace_nowrap()
            .bind_base_style(lead_visual, true, |v, s| {
                s.text_color(v.fg)
                    .text_size(v.font_size)
                    .font_weight(v.font_weight)
            })
            .transition([TransitionProperty::TextColor], timing);
        lead_label.style().refine_text(&self.user_style);
        leading = leading.child(lead_label);

        // Trailing chevron trigger half
        let trail_hovered = cx.signal(false);
        let trail_pressed = cx.signal(false);
        let trail_focus = cx.signal(false);
        let trail_disabled = self.disabled.clone();
        let (open_prop, open_writer) = self.open.into_parts();
        let trail_open = open_prop.clone();
        let trail_visual = cx
            .derived(move |r| {
                let dis = r.read_prop(&trail_disabled)?;
                let is_open = r.read_prop(&trail_open)?;
                let st = ButtonGroupState {
                    selected: is_open,
                    hovered: !dis && *r.read(trail_hovered)?,
                    pressed: !dis && *r.read(trail_pressed)?,
                    focused: !dis && *r.read(trail_focus)?,
                    disabled: dis,
                };
                let spec = ButtonGroupSpec {
                    variant: Some(variant_name.as_ref()),
                    size,
                    connected_group: false,
                    slot: ButtonGroupSlot::Last,
                };
                let (mut resolved, reduced) = match theme_runtime {
                    Some(rt) => {
                        let state = r.read(rt.state_signal())?;
                        (
                            state.theme.button_group_item_style(spec, st),
                            state.reduced_motion,
                        )
                    }
                    None => (ButtonGroupItemStyle::unstyled(spec, st), false),
                };
                if reduced {
                    resolved.feedback.animations_enabled = false;
                }
                if dis {
                    resolved.feedback.state_opacity = 0.0;
                    resolved.feedback.ripple = None;
                }
                if let Some(f) = &item_override {
                    f(&mut resolved, st);
                }
                if let Some(f) = &item_cx_override {
                    f(&mut resolved, st, r)?;
                }
                Ok(resolved)
            })
            .expect("split button trailing visual");

        let trail_feedback = LazyFeedback::new(cx);
        let trail_feedback_down = trail_feedback.clone();

        let is_open_sig = cx
            .derived({
                let open = open_prop;
                move |r| Ok(r.read_prop(&open)?)
            })
            .expect("split button open signal");
        let is_closed_sig = cx
            .derived(move |r| Ok(!*r.read(is_open_sig)?))
            .expect("split button closed signal");
        let show_divider = cx
            .derived(move |r| Ok(r.read(trail_visual)?.show_inner_divider))
            .expect("split button divider signal");
        let chevron_fg = cx
            .derived(move |r| Ok(r.read(trail_visual)?.fg))
            .expect("split button chevron fg");
        let chevron_down = resolved_icons.resolve(BuiltinIcon::ChevronDown);
        let chevron_up = resolved_icons.resolve(BuiltinIcon::ChevronUp);

        let on_menu_press = self.on_menu_press;
        let on_open_change = self.on_open_change;
        let disabled_for_trail = self.disabled.clone();
        let trail_press = Pressable::new(move |cx| {
            if disabled_for_trail.read_in(cx)? {
                return Ok(());
            }
            let next = !*cx.read(is_open_sig)?;
            if on_menu_press.is_none()
                && let Some(sig) = open_writer
            {
                let _ = cx.set(sig, next);
            }
            if let Some(cb) = &on_open_change {
                cb(next, cx)?;
            }
            if let Some(cb) = &on_menu_press {
                cb(cx)?;
            }
            Ok(())
        })
        .pressed_signal(trail_pressed);

        let mut trailing = div()
            .relative()
            .overflow_hidden()
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .bind_base_style(trail_visual, true, |v, s| {
                s.ml(v.collapse_offset)
                    .z_index(v.z_index)
                    .h(v.height)
                    .w(v.trigger_width)
                    .bg(Background::Fixed(v.bg.clone()))
                    .border(v.border_width)
                    .border_style(if v.border_width.get() > 0.0 {
                        v.border_style
                    } else {
                        BorderStyle::None
                    })
                    .border_color(v.border_color)
                    .shadow(Rc::clone(&v.shadows))
                    .opacity(v.opacity)
                    .outline_style(v.focus_ring.style)
                    .outline_width(v.focus_ring.width)
                    .outline_offset(v.focus_ring.offset)
                    .outline_color(v.focus_ring.color)
                    .rounded_tl(v.radius.top_left)
                    .rounded_tr(v.radius.top_right)
                    .rounded_br(v.radius.bottom_right)
                    .rounded_bl(v.radius.bottom_left)
            })
            .cursor(self.disabled.clone().map(|d| {
                if d {
                    Cursor::NotAllowed
                } else {
                    Cursor::Pointer
                }
            }))
            .role(Role::Button)
            .label(self.menu_label)
            .disabled(self.disabled.clone())
            .tab_stop(self.disabled.map(|d| !d))
            .transition(
                [
                    TransitionProperty::BackgroundColor,
                    TransitionProperty::BorderColor,
                    TransitionProperty::Opacity,
                    TransitionProperty::BoxShadow,
                ],
                timing,
            )
            .transition([TransitionProperty::BorderRadius], shape_timing)
            .on_hover(move |entered, cx| cx.set(trail_hovered, entered))
            .on_focus_visible(move |visible, cx| cx.set(trail_focus, visible))
            .on_pointer_down(move |event, cx| {
                if event.is_primary_action() {
                    let spec = cx.read(trail_visual)?.feedback;
                    trail_feedback_down.begin(spec, Some(event.local_position()), cx)?;
                }
                Ok(())
            })
            .pressable(trail_press);

        trailing = trail_feedback.attach(
            trailing,
            trail_visual,
            |v| v.feedback,
            move |cx| Ok(*cx.read(trail_pressed)?),
            cx,
        );

        trailing = trailing
            .child_when(show_divider, move || {
                div()
                    .absolute()
                    .left(px(0.0))
                    .top(px(0.0))
                    .bottom(px(0.0))
                    .bind_base_style(trail_visual, true, |v, s| {
                        s.w(v.divider_width)
                            .bg(Background::Fixed(Fill::Solid(v.divider_color)))
                    })
                    .pointer_events(PointerEvents::None)
            })
            .child_when(is_closed_sig, move || {
                let icon = chevron_down.clone();
                let icon_ctx = IconContext {
                    size: Property::from(Length::from(px(15.0))),
                    color: chevron_fg,
                };
                solor::component(move |cx| icon.render(&icon_ctx, cx))
            })
            .child_when(is_open_sig, move || {
                let icon = chevron_up.clone();
                let icon_ctx = IconContext {
                    size: Property::from(Length::from(px(15.0))),
                    color: chevron_fg,
                };
                solor::component(move |cx| icon.render(&icon_ctx, cx))
            });

        let mut root = div()
            .flex()
            .flex_row()
            .items_center()
            .bind_base_style(group_chrome, true, |c, s| s.gap(c.gap))
            .role(Role::Group)
            .child(leading)
            .child(trailing);

        if let Some(decorator) = self.decorator {
            root = decorator(root, cx);
        }
        root.style().refine(&self.user_style);
        root
    }
}

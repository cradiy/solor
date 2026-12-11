//! Connected [`ButtonGroup`] and [`SplitButton`] widgets styled through the `"button"` and
//! `"button_group"` recipes.
//!
//! Visual properties (fill, ink, typography, shadows, focus ring, state layer, and ripple) resolve
//! from the active `"button"` recipe overlaid with `"button_group"`'s `"item"` part, while segment
//! spacing, outer group corners, inner segment corners, and split-button divider strokes resolve
//! from `"button_group"`.
use std::{rc::Rc, time::Duration};

use crate::{Interactive, Pressable};
use anyhow::Result;
use solor::{
    AbsoluteLength, Context, Fill, IntoElement, Length, Pixels, ReadContext, Render, Rgba,
    SharedString, Signal, Styled, Transition, TransitionProperty, div, px, rgb,
    semantics::Role,
    style::{Background, BorderStyle, BoxShadow, Cursor, PointerEvents, Property},
    text,
};

use super::{
    interaction::{FeedbackLayer, FeedbackSpec},
    shared::{
        IntoValueBinding, ValueBinding, build_resolve_context, focus_ring_from,
        resolve_with_layers, resolved_color, resolved_px,
    },
};
use crate::{
    icon::{BuiltinIcon, IconContext, IconSource, WidgetIcons, resolve_icons},
    style::{ControlSize, Resolved, State, StateSelector, StylePatch},
    theme::{ThemeRuntime, ThemeScope, resolve_runtime, resolve_scope_stack},
};

type ChangeCallback<T> = Rc<dyn Fn(&T, &mut Context<'_>) -> Result<()>>;
type OpenChangeCallback = Rc<dyn Fn(bool, &mut Context<'_>) -> Result<()>>;
type PressCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;

/// Position of a segment within a connected button row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SegmentSlot {
    Single,
    First,
    Middle,
    Last,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct GroupChrome {
    gap: Pixels,
    divider_width: Pixels,
    divider_color: Rgba,
}

#[derive(Clone, Debug, PartialEq)]
struct SegmentVisual {
    height: Pixels,
    trigger_width: Pixels,
    padding_x: Pixels,
    gap: Pixels,
    bg: Fill,
    fg: Rgba,
    font_size: Pixels,
    font_weight: u16,
    border_width: Pixels,
    border_style: BorderStyle,
    border_color: Rgba,
    shadows: Rc<[BoxShadow]>,
    opacity: f32,
    outline_style: BorderStyle,
    outline_width: AbsoluteLength,
    outline_offset: AbsoluteLength,
    outline_color: Rgba,
    radius_tl: AbsoluteLength,
    radius_tr: AbsoluteLength,
    radius_br: AbsoluteLength,
    radius_bl: AbsoluteLength,
    collapse_offset: Length,
    z_index: i32,
    show_inner_divider: bool,
    divider_width: Pixels,
    divider_color: Rgba,
    feedback: FeedbackSpec,
    animations_enabled: bool,
}

fn compute_group_chrome(
    r: &ReadContext<'_>,
    runtime: ThemeRuntime,
    ancestor_scopes: &[ThemeScope],
) -> Result<GroupChrome> {
    let state = r.read(runtime.state_signal())?;
    let fallback = GroupChrome {
        gap: px(0.0),
        divider_width: px(1.0),
        divider_color: Rgba::new(255, 255, 255, 72),
    };
    let (Ok(group_recipe), Ok(ctx)) = (
        state.styles.recipe("button_group"),
        build_resolve_context(state, ancestor_scopes, &[]),
    ) else {
        return Ok(fallback);
    };
    let empty = StylePatch::default();
    let sel = StateSelector::default();
    let Ok(root) = resolve_with_layers(group_recipe, None, None, &empty, None, &ctx, &sel, None)
    else {
        return Ok(fallback);
    };
    let div_part = resolve_with_layers(
        group_recipe,
        None,
        None,
        &empty,
        None,
        &ctx,
        &sel,
        Some("divider"),
    )
    .unwrap_or_default();
    Ok(GroupChrome {
        gap: resolved_px(&root.gap, 0.0),
        divider_width: resolved_px(&div_part.width, 1.0),
        divider_color: resolved_color(&div_part.background, Rgba::new(255, 255, 255, 72)),
    })
}

#[allow(clippy::too_many_arguments)]
fn compute_segment_visual(
    r: &ReadContext<'_>,
    runtime: ThemeRuntime,
    ancestor_scopes: &[ThemeScope],
    variant: Option<&str>,
    apply_group_item_fill: bool,
    size: Option<ControlSize>,
    slot: SegmentSlot,
    selected_or_open: bool,
    hovered: bool,
    pressed: bool,
    focus_visible: bool,
    disabled: bool,
) -> Result<SegmentVisual> {
    let state = r.read(runtime.state_signal())?;
    let btn_recipe = state.styles.recipe("button");
    let context = build_resolve_context(state, ancestor_scopes, &[]);

    let fallback = SegmentVisual {
        height: px(34.0),
        trigger_width: px(34.0),
        padding_x: px(14.0),
        gap: px(6.0),
        bg: Fill::Solid(rgb(0xffffff)),
        fg: rgb(0x1f2328),
        font_size: px(13.5),
        font_weight: 500,
        border_width: px(1.0),
        border_style: BorderStyle::Solid,
        border_color: rgb(0xdadce0),
        shadows: Rc::from([]),
        opacity: if disabled { 0.45 } else { 1.0 },
        outline_style: BorderStyle::None,
        outline_width: px(0.0).into(),
        outline_offset: px(0.0).into(),
        outline_color: Rgba::new(0, 0, 0, 0),
        radius_tl: px(8.0).into(),
        radius_tr: px(8.0).into(),
        radius_br: px(8.0).into(),
        radius_bl: px(8.0).into(),
        collapse_offset: Length::from(px(0.0)),
        z_index: 0,
        show_inner_divider: false,
        divider_width: px(1.0),
        divider_color: Rgba::new(255, 255, 255, 72),
        feedback: FeedbackSpec::default(),
        animations_enabled: !state.reduced_motion && !disabled,
    };

    let (Ok(recipe), Ok(context)) = (btn_recipe, context) else {
        return Ok(fallback);
    };

    let effective_variant = variant.filter(|v| recipe.variants.contains_key(*v));
    let size_layer = recipe.size(size);
    let empty_patch = StylePatch::default();

    let mut rest_states = StateSelector::default();
    if disabled {
        rest_states.0.insert(State::Disabled);
    }
    let mut active_states = rest_states.clone();
    if !disabled {
        if hovered {
            active_states.0.insert(State::Hovered);
        }
        if pressed {
            active_states.0.insert(State::Pressed);
        }
        if focus_visible {
            active_states.0.insert(State::FocusVisible);
        }
    }

    let Ok(rest) = resolve_with_layers(
        recipe,
        effective_variant,
        size_layer,
        &empty_patch,
        None,
        &context,
        &rest_states,
        None,
    ) else {
        return Ok(fallback);
    };
    let Ok(mut root) = resolve_with_layers(
        recipe,
        effective_variant,
        size_layer,
        &empty_patch,
        None,
        &context,
        &active_states,
        None,
    ) else {
        return Ok(fallback);
    };

    let mut group_gap = 0.0_f32;
    let btn_rest_radius = resolved_px(&rest.radius, 8.0).get();
    let mut outer_r = btn_rest_radius;
    let mut inner_r = 0.0_f32;
    let mut trigger_extra = 0.0_f32;
    let mut divider_width = px(1.0);
    let mut divider_color = Rgba::new(255, 255, 255, 72);

    if let Ok(group_recipe) = state.styles.recipe("button_group") {
        let mut item_states = active_states.clone();
        if selected_or_open {
            item_states.0.insert(State::Selected);
        }
        let group_size = group_recipe.size(size);
        if let Ok(g_root) = resolve_with_layers(
            group_recipe,
            None,
            group_size,
            &empty_patch,
            None,
            &context,
            &item_states,
            None,
        ) {
            group_gap = resolved_px(&g_root.gap, 0.0).get();
            outer_r = resolved_px(&g_root.radius, btn_rest_radius).get();
        }
        if let Ok(g_item) = resolve_with_layers(
            group_recipe,
            None,
            group_size,
            &empty_patch,
            None,
            &context,
            &item_states,
            Some("item"),
        ) {
            inner_r = resolved_px(&g_item.radius, 0.0).get();
            trigger_extra = resolved_px(&g_item.min_width, 0.0).get();
            if apply_group_item_fill {
                if !matches!(g_item.background, Resolved::Unset) {
                    root.background = g_item.background;
                }
                if !matches!(g_item.foreground, Resolved::Unset) {
                    root.foreground = g_item.foreground;
                }
                if !matches!(g_item.border_width, Resolved::Unset) {
                    root.border_width = g_item.border_width;
                }
                if !matches!(g_item.border_color, Resolved::Unset) {
                    root.border_color = g_item.border_color;
                }
                if !matches!(g_item.state_layer_color, Resolved::Unset) {
                    root.state_layer_color = g_item.state_layer_color;
                }
                if !matches!(g_item.shadows, Resolved::Unset) {
                    root.shadows = g_item.shadows;
                }
            }
        }
        if let Ok(g_div) = resolve_with_layers(
            group_recipe,
            None,
            group_size,
            &empty_patch,
            None,
            &context,
            &rest_states,
            Some("divider"),
        ) {
            divider_width = resolved_px(&g_div.width, 1.0);
            divider_color = resolved_color(&g_div.background, divider_color);
        }
    }

    let height = resolved_px(&root.height, 34.0);
    let trigger_width = height + px(trigger_extra);
    let padding_x = resolved_px(&root.padding_left, 14.0);
    let gap = resolved_px(&root.gap, 6.0);

    let (tl, tr, br, bl) = match slot {
        SegmentSlot::Single => (outer_r, outer_r, outer_r, outer_r),
        SegmentSlot::First => {
            let out = if selected_or_open && inner_r > 0.0 {
                inner_r.min(outer_r)
            } else {
                outer_r
            };
            (out, inner_r, inner_r, out)
        }
        SegmentSlot::Middle => (inner_r, inner_r, inner_r, inner_r),
        SegmentSlot::Last => {
            let out = if selected_or_open && inner_r > 0.0 {
                inner_r.min(outer_r)
            } else {
                outer_r
            };
            (inner_r, out, out, inner_r)
        }
    };

    let bg = Fill::Solid(resolved_color(&root.background, rgb(0xffffff)));
    let fg = resolved_color(&root.foreground, rgb(0x1f2328));
    let font_size = resolved_px(&root.font_size, 13.5);
    let font_weight = root.font_weight.unwrap_or(500);
    let border_width = resolved_px(&root.border_width, 0.0);
    let border_style = root.border_style.unwrap_or(BorderStyle::Solid);
    let border_color = resolved_color(&root.border_color, Rgba::new(0, 0, 0, 0));
    let shadows: Rc<[BoxShadow]> = match &root.shadows {
        Resolved::Value(list) => Rc::clone(list),
        Resolved::Clear | Resolved::Unset => Rc::from([]),
    };
    let opacity = match root.opacity {
        Resolved::Value(o) => o,
        Resolved::Clear | Resolved::Unset => {
            if disabled {
                0.45
            } else {
                1.0
            }
        }
    };
    let (outline_style, outline_width, outline_offset, outline_color) =
        focus_ring_from(focus_visible, disabled, &root);

    let flush_joined = group_gap <= 0.0 && matches!(slot, SegmentSlot::Middle | SegmentSlot::Last);
    let collapse_offset = if flush_joined && border_width.get() > 0.0 {
        Length::from(px(-border_width.get()))
    } else {
        Length::from(px(0.0))
    };
    let z_index = if focus_visible {
        3
    } else if selected_or_open {
        2
    } else if hovered || pressed {
        1
    } else {
        0
    };
    let show_inner_divider = flush_joined && border_color.alpha == 0 && divider_width.get() > 0.0;

    let animations_enabled = !state.reduced_motion && !disabled;
    let state_layer_color = resolved_color(&root.state_layer_color, Rgba::new(0, 0, 0, 0));
    let state_layer_opacity = match root.state_layer_opacity {
        Resolved::Value(o) => o,
        Resolved::Clear | Resolved::Unset => 0.0,
    };
    let feedback = FeedbackSpec {
        color: state_layer_color,
        state_opacity: if disabled { 0.0 } else { state_layer_opacity },
        ripple: if disabled { None } else { root.ripple },
        radius: px(inner_r.min(outer_r)).into(),
        animations_enabled,
    };

    Ok(SegmentVisual {
        height,
        trigger_width,
        padding_x,
        gap,
        bg,
        fg,
        font_size,
        font_weight,
        border_width,
        border_style,
        border_color,
        shadows,
        opacity,
        outline_style,
        outline_width,
        outline_offset,
        outline_color,
        radius_tl: px(tl).into(),
        radius_tr: px(tr).into(),
        radius_br: px(br).into(),
        radius_bl: px(bl).into(),
        collapse_offset,
        z_index,
        show_inner_divider,
        divider_width,
        divider_color,
        feedback,
        animations_enabled,
    })
}

/// A single item inside a [`ButtonGroup`].
#[derive(Clone)]
pub struct ButtonGroupItem<T> {
    value: T,
    label: SharedString,
    icon: Option<IconSource>,
    disabled: bool,
}

impl<T> ButtonGroupItem<T> {
    /// Creates a new button group item with its selection `value` and visible `label`.
    pub fn new(value: T, label: impl Into<SharedString>) -> Self {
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

/// Connected single-choice toggle button group styled by the `"button"` and `"button_group"` recipes.
pub struct ButtonGroup<T: Clone + PartialEq + 'static> {
    selected: Signal<T>,
    items: Vec<ButtonGroupItem<T>>,
    variant: Option<String>,
    selected_variant: Option<String>,
    size: Option<ControlSize>,
    disabled: Property<bool>,
    on_change: Option<ChangeCallback<T>>,
    theme: Option<ThemeRuntime>,
}

impl<T: Clone + PartialEq + 'static> ButtonGroup<T> {
    /// Creates a connected button group bound to `selected`.
    pub fn new(selected: Signal<T>, items: impl IntoIterator<Item = ButtonGroupItem<T>>) -> Self {
        Self {
            selected,
            items: items.into_iter().collect(),
            variant: None,
            selected_variant: None,
            size: None,
            disabled: Property::from(false),
            on_change: None,
            theme: None,
        }
    }

    /// Selects the `"button"` recipe variant used for unselected items (defaults to `"secondary"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Selects the `"button"` recipe variant used for the selected item (defaults to `"primary"`).
    pub fn selected_variant(mut self, variant: impl Into<String>) -> Self {
        self.selected_variant = Some(variant.into());
        self
    }

    /// Sets the [`ControlSize`] preset applied to every item in the group.
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = Some(size);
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

    /// Binds this button group to an explicit [`ThemeRuntime`].
    pub fn theme(mut self, theme: ThemeRuntime) -> Self {
        self.theme = Some(theme);
        self
    }
}

impl<T: Clone + PartialEq + 'static> Render for ButtonGroup<T> {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let count = self.items.len();
        let scopes_group = Rc::clone(&ancestor_scopes);
        let group_chrome = cx
            .derived(move |r| compute_group_chrome(r, runtime, &scopes_group))
            .expect("button group chrome");

        let mut row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(Property::from_signal(group_chrome, |c| {
                AbsoluteLength::from(c.gap)
            }))
            .role(Role::Group);

        for (index, item) in self.items.into_iter().enumerate() {
            let slot = if count <= 1 {
                SegmentSlot::Single
            } else if index == 0 {
                SegmentSlot::First
            } else if index + 1 == count {
                SegmentSlot::Last
            } else {
                SegmentSlot::Middle
            };

            let hovered = cx.signal(false);
            let pressed = cx.signal(false);
            let focus_visible = cx.signal(false);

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

            let custom_unselected = self.variant.is_some();
            let custom_selected = self.selected_variant.is_some();
            let unselected_variant = self
                .variant
                .clone()
                .unwrap_or_else(|| "secondary".to_string());
            let active_variant = self
                .selected_variant
                .clone()
                .unwrap_or_else(|| "primary".to_string());
            let scopes = Rc::clone(&ancestor_scopes);
            let size = self.size;

            let visual = cx
                .derived(move |r| {
                    let sel = *r.read(is_selected)?;
                    let dis = *r.read(is_disabled)?;
                    let hov = *r.read(hovered)?;
                    let prs = *r.read(pressed)?;
                    let foc = *r.read(focus_visible)?;
                    let (variant, apply_group_fill) = if sel {
                        (Some(active_variant.as_str()), !custom_selected)
                    } else {
                        (Some(unselected_variant.as_str()), !custom_unselected)
                    };
                    compute_segment_visual(
                        r,
                        runtime,
                        &scopes,
                        variant,
                        apply_group_fill,
                        size,
                        slot,
                        sel,
                        hov,
                        prs,
                        foc,
                        dis,
                    )
                })
                .expect("button group segment visual");

            let initial = cx.read(visual).expect("segment visual").clone();
            let feedback_spec = cx.derived(move |r| Ok(r.read(visual)?.feedback)).ok();
            let feedback =
                feedback_spec.and_then(|spec| FeedbackLayer::mount(cx, spec, pressed).ok());

            let timing = if initial.animations_enabled {
                Transition::new(Duration::from_millis(150)).ease_out()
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
                .ml(Property::from_signal(visual, |v| v.collapse_offset))
                .z_index(Property::from_signal(visual, |v| v.z_index))
                .h(Property::from_signal(visual, |v| Length::from(v.height)))
                .px(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.padding_x)
                }))
                .gap(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.gap)
                }))
                .bg(Property::from_signal(visual, |v| {
                    Background::Fixed(v.bg.clone())
                }))
                .border(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.border_width)
                }))
                .border_style(Property::from_signal(visual, |v| v.border_style))
                .border_color(Property::from_signal(visual, |v| v.border_color))
                .shadow(Property::from_signal(visual, |v| Rc::clone(&v.shadows)))
                .opacity(Property::from_signal(visual, |v| v.opacity))
                .outline_style(Property::from_signal(visual, |v| v.outline_style))
                .outline_width(Property::from_signal(visual, |v| v.outline_width))
                .outline_offset(Property::from_signal(visual, |v| v.outline_offset))
                .outline_color(Property::from_signal(visual, |v| v.outline_color))
                .rounded_tl(Property::from_signal(visual, |v| v.radius_tl))
                .rounded_tr(Property::from_signal(visual, |v| v.radius_tr))
                .rounded_br(Property::from_signal(visual, |v| v.radius_br))
                .rounded_bl(Property::from_signal(visual, |v| v.radius_bl))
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
                        TransitionProperty::BorderRadius,
                        TransitionProperty::BackgroundColor,
                        TransitionProperty::BorderColor,
                        TransitionProperty::Opacity,
                        TransitionProperty::BoxShadow,
                    ],
                    timing,
                )
                .on_hover(move |entered, cx| cx.set(hovered, entered))
                .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
                .pressable(press_behavior);

            if let Some(layer) = feedback {
                seg = layer.attach_pointer(seg);
                seg = layer.attach_layers(seg, initial.animations_enabled);
            }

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
                    .text_color(Property::from_signal(visual, |v| v.fg))
                    .text_size(Property::from_signal(visual, |v| {
                        AbsoluteLength::from(v.font_size)
                    }))
                    .font_weight(Property::from_signal(visual, |v| v.font_weight))
                    .transition([TransitionProperty::TextColor], timing),
            );

            row = row.child(seg);
        }

        row
    }
}

/// Split button pairing a leading primary action with a trailing menu trigger, styled by the
/// `"button"` and `"button_group"` recipes.
pub struct SplitButton {
    label: Property<SharedString>,
    menu_label: Property<SharedString>,
    icon: Option<IconSource>,
    variant: Option<String>,
    size: Option<ControlSize>,
    disabled: Property<bool>,
    open: ValueBinding<bool>,
    on_press: Option<PressCallback>,
    on_menu_press: Option<PressCallback>,
    on_open_change: Option<OpenChangeCallback>,
    icons: WidgetIcons,
    theme: Option<ThemeRuntime>,
}

impl SplitButton {
    /// Creates a split button with the leading action `label`.
    pub fn new(label: impl Into<Property<SharedString>>) -> Self {
        Self {
            label: label.into(),
            menu_label: Property::from(SharedString::from_static("More options")),
            icon: None,
            variant: None,
            size: None,
            disabled: Property::from(false),
            open: false.into_value_binding(),
            on_press: None,
            on_menu_press: None,
            on_open_change: None,
            icons: WidgetIcons::default(),
            theme: None,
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

    /// Selects the `"button"` recipe variant shared by both halves (defaults to `"primary"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Sets the [`ControlSize`] preset for both halves.
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = Some(size);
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

    /// Binds this split button to an explicit [`ThemeRuntime`].
    pub fn theme(mut self, theme: ThemeRuntime) -> Self {
        self.theme = Some(theme);
        self
    }
}

impl Render for SplitButton {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let resolved_icons = resolve_icons(cx, &self.icons);
        let variant_name = self.variant.unwrap_or_else(|| "primary".to_string());
        let size = self.size;
        let scopes_group = Rc::clone(&ancestor_scopes);
        let group_chrome = cx
            .derived(move |r| compute_group_chrome(r, runtime, &scopes_group))
            .expect("split button group chrome");

        // Leading primary action half
        let lead_hovered = cx.signal(false);
        let lead_pressed = cx.signal(false);
        let lead_focus = cx.signal(false);
        let lead_disabled = self.disabled.clone();
        let lead_variant = variant_name.clone();
        let lead_scopes = Rc::clone(&ancestor_scopes);
        let lead_visual = cx
            .derived(move |r| {
                let dis = r.read_prop(&lead_disabled)?;
                compute_segment_visual(
                    r,
                    runtime,
                    &lead_scopes,
                    Some(lead_variant.as_str()),
                    false,
                    size,
                    SegmentSlot::First,
                    false,
                    *r.read(lead_hovered)?,
                    *r.read(lead_pressed)?,
                    *r.read(lead_focus)?,
                    dis,
                )
            })
            .expect("split button leading visual");

        let lead_initial = cx.read(lead_visual).expect("lead visual").clone();
        let lead_feedback_spec = cx.derived(move |r| Ok(r.read(lead_visual)?.feedback)).ok();
        let lead_feedback =
            lead_feedback_spec.and_then(|spec| FeedbackLayer::mount(cx, spec, lead_pressed).ok());

        let timing = if lead_initial.animations_enabled {
            Transition::new(Duration::from_millis(150)).ease_out()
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
            .z_index(Property::from_signal(lead_visual, |v| v.z_index))
            .h(Property::from_signal(lead_visual, |v| {
                Length::from(v.height)
            }))
            .px(Property::from_signal(lead_visual, |v| {
                AbsoluteLength::from(v.padding_x)
            }))
            .gap(Property::from_signal(lead_visual, |v| {
                AbsoluteLength::from(v.gap)
            }))
            .bg(Property::from_signal(lead_visual, |v| {
                Background::Fixed(v.bg.clone())
            }))
            .border(Property::from_signal(lead_visual, |v| {
                AbsoluteLength::from(v.border_width)
            }))
            .border_style(Property::from_signal(lead_visual, |v| v.border_style))
            .border_color(Property::from_signal(lead_visual, |v| v.border_color))
            .shadow(Property::from_signal(lead_visual, |v| {
                Rc::clone(&v.shadows)
            }))
            .opacity(Property::from_signal(lead_visual, |v| v.opacity))
            .outline_style(Property::from_signal(lead_visual, |v| v.outline_style))
            .outline_width(Property::from_signal(lead_visual, |v| v.outline_width))
            .outline_offset(Property::from_signal(lead_visual, |v| v.outline_offset))
            .outline_color(Property::from_signal(lead_visual, |v| v.outline_color))
            .rounded_tl(Property::from_signal(lead_visual, |v| v.radius_tl))
            .rounded_tr(Property::from_signal(lead_visual, |v| v.radius_tr))
            .rounded_br(Property::from_signal(lead_visual, |v| v.radius_br))
            .rounded_bl(Property::from_signal(lead_visual, |v| v.radius_bl))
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
                    TransitionProperty::BorderRadius,
                    TransitionProperty::BackgroundColor,
                    TransitionProperty::BorderColor,
                    TransitionProperty::Opacity,
                    TransitionProperty::BoxShadow,
                ],
                timing,
            )
            .on_hover(move |entered, cx| cx.set(lead_hovered, entered))
            .on_focus_visible(move |visible, cx| cx.set(lead_focus, visible))
            .pressable(lead_press);

        if let Some(layer) = lead_feedback {
            leading = layer.attach_pointer(leading);
            leading = layer.attach_layers(leading, lead_initial.animations_enabled);
        }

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

        leading = leading.child(
            text(self.label)
                .whitespace_nowrap()
                .text_color(Property::from_signal(lead_visual, |v| v.fg))
                .text_size(Property::from_signal(lead_visual, |v| {
                    AbsoluteLength::from(v.font_size)
                }))
                .font_weight(Property::from_signal(lead_visual, |v| v.font_weight))
                .transition([TransitionProperty::TextColor], timing),
        );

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
                compute_segment_visual(
                    r,
                    runtime,
                    &ancestor_scopes,
                    Some(variant_name.as_str()),
                    false,
                    size,
                    SegmentSlot::Last,
                    is_open,
                    *r.read(trail_hovered)?,
                    *r.read(trail_pressed)?,
                    *r.read(trail_focus)?,
                    dis,
                )
            })
            .expect("split button trailing visual");

        let trail_feedback_spec = cx.derived(move |r| Ok(r.read(trail_visual)?.feedback)).ok();
        let trail_feedback =
            trail_feedback_spec.and_then(|spec| FeedbackLayer::mount(cx, spec, trail_pressed).ok());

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
            .ml(Property::from_signal(trail_visual, |v| v.collapse_offset))
            .z_index(Property::from_signal(trail_visual, |v| v.z_index))
            .h(Property::from_signal(trail_visual, |v| {
                Length::from(v.height)
            }))
            .w(Property::from_signal(trail_visual, |v| {
                Length::from(v.trigger_width)
            }))
            .bg(Property::from_signal(trail_visual, |v| {
                Background::Fixed(v.bg.clone())
            }))
            .border(Property::from_signal(trail_visual, |v| {
                AbsoluteLength::from(v.border_width)
            }))
            .border_style(Property::from_signal(trail_visual, |v| v.border_style))
            .border_color(Property::from_signal(trail_visual, |v| v.border_color))
            .shadow(Property::from_signal(trail_visual, |v| {
                Rc::clone(&v.shadows)
            }))
            .opacity(Property::from_signal(trail_visual, |v| v.opacity))
            .outline_style(Property::from_signal(trail_visual, |v| v.outline_style))
            .outline_width(Property::from_signal(trail_visual, |v| v.outline_width))
            .outline_offset(Property::from_signal(trail_visual, |v| v.outline_offset))
            .outline_color(Property::from_signal(trail_visual, |v| v.outline_color))
            .rounded_tl(Property::from_signal(trail_visual, |v| v.radius_tl))
            .rounded_tr(Property::from_signal(trail_visual, |v| v.radius_tr))
            .rounded_br(Property::from_signal(trail_visual, |v| v.radius_br))
            .rounded_bl(Property::from_signal(trail_visual, |v| v.radius_bl))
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
                    TransitionProperty::BorderRadius,
                    TransitionProperty::BackgroundColor,
                    TransitionProperty::BorderColor,
                    TransitionProperty::Opacity,
                    TransitionProperty::BoxShadow,
                ],
                timing,
            )
            .on_hover(move |entered, cx| cx.set(trail_hovered, entered))
            .on_focus_visible(move |visible, cx| cx.set(trail_focus, visible))
            .pressable(trail_press);

        if let Some(layer) = trail_feedback {
            trailing = layer.attach_pointer(trailing);
            trailing = layer.attach_layers(trailing, lead_initial.animations_enabled);
        }

        trailing = trailing
            .child_when(show_divider, move || {
                div()
                    .absolute()
                    .left(px(0.0))
                    .top(px(0.0))
                    .bottom(px(0.0))
                    .w(Property::from_signal(trail_visual, |v| {
                        Length::from(v.divider_width)
                    }))
                    .bg(Property::from_signal(trail_visual, |v| {
                        Background::Fixed(Fill::Solid(v.divider_color))
                    }))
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

        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(Property::from_signal(group_chrome, |c| {
                AbsoluteLength::from(c.gap)
            }))
            .role(Role::Group)
            .child(leading)
            .child(trailing)
    }
}

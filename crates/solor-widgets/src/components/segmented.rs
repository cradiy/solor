//! Equal-width, sliding-indicator [`Segmented`] selection widget.
use std::{cell::RefCell, rc::Rc, time::Duration};

use crate::{Interactive, Pressable, RovingFocus, RovingItem, RovingOrientation};
use anyhow::Result;
use solor::{
    AbsoluteLength, Context, Fill, FocusHandle, IntoElement, Length, Pixels, ReadContext, Render,
    Rgba, SharedString, Signal, Styled, Transition, TransitionProperty, div,
    layout::{Origin, Size},
    percent, px, rgb,
    semantics::{Checked, Orientation, Role},
    style::{Background, BorderStyle, BoxShadow, Corners, Cursor, Property},
    text,
};

use super::shared::{
    IntoSelectionValue, PatchValidationCache, SelectionValue, ValueTransition,
    build_resolve_context, build_state_selector, focus_ring_from, read_dynamic_style,
    resolve_with_layers, resolved_color, resolved_opacity, resolved_px, resolved_shadows,
    validate_component_style,
};
use crate::{
    icon::{IconContext, IconSource},
    style::{ControlSize, Part, Resolved, StylePatch, WidgetStyled},
    theme::{
        ResolveContext, StyleError, ThemeRuntime, ThemeScope, resolve_runtime, resolve_scope_stack,
    },
};

type ChangeCallback = Rc<dyn Fn(SharedString, &mut Context<'_>) -> Result<()>>;

/// Choice entry inside a [`Segmented`] control.
#[derive(Clone, Debug)]
pub struct Segment {
    /// Unique value emitted when this segment becomes active.
    pub value: SharedString,
    /// Display and accessible label for this segment.
    pub label: SharedString,
    /// Optional icon rendered before (or instead of) the text label.
    pub icon: Option<IconSource>,
    /// Whether the visible text label is rendered (`false` keeps `label` for accessibility).
    pub show_label: bool,
    /// Disables interaction and navigation for this individual segment.
    pub disabled: bool,
}

impl Segment {
    /// Creates an enabled segment with `value` and display `label`.
    pub fn new(value: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            icon: None,
            show_label: true,
            disabled: false,
        }
    }

    /// Adds a leading icon rendered alongside [`Self::label`].
    pub fn icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Configures this segment as icon-only while preserving [`Self::label`] as accessible text.
    pub fn icon_only(mut self, icon: impl Into<IconSource>) -> Self {
        self.icon = Some(icon.into());
        self.show_label = false;
        self
    }

    /// Marks this individual segment as disabled.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// Sub-part selectors exposed by [`Segmented`] through [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SegmentedPart {
    /// Equal-width selectable option slot.
    Item,
    /// Sliding active pill indicator behind the selected item.
    Indicator,
    /// Optional icon inside a segment item.
    Icon,
}

impl Part for SegmentedPart {
    fn name(&self) -> &str {
        match self {
            Self::Item => "item",
            Self::Indicator => "indicator",
            Self::Icon => "icon",
        }
    }
}

#[derive(Clone)]
struct SegmentedStyleConfig {
    runtime: ThemeRuntime,
    ancestor_scopes: Rc<[ThemeScope]>,
    instance_scopes: Vec<ThemeScope>,
    variant: Option<String>,
    size: Option<ControlSize>,
    instance_patch: StylePatch,
    validation_cache: PatchValidationCache,
    dynamic_patch: Option<Signal<StylePatch>>,
    full_width: bool,
    transition_duration: Duration,
}

#[derive(Clone, Debug, PartialEq)]
struct SegmentedRootVisual {
    width: Length,
    height: Length,
    padding_x: AbsoluteLength,
    padding_y: AbsoluteLength,
    radius: AbsoluteLength,
    bg: Fill,
    border_width: AbsoluteLength,
    border_style: BorderStyle,
    border_color: Rgba,
    divider_width: f32,
    opacity: f32,
    indicator_bg: Fill,
    indicator_radius: f32,
    indicator_shadows: Rc<[BoxShadow]>,
    animations_enabled: bool,
}

impl SegmentedRootVisual {
    fn error_fallback(full_width: bool) -> Self {
        Self {
            width: if full_width {
                percent(100.0)
            } else {
                Length::from(px(300.0))
            },
            height: Length::from(px(38.0)),
            padding_x: px(4.0).into(),
            padding_y: px(4.0).into(),
            radius: px(999.0).into(),
            bg: Fill::Solid(rgb(0xe9ecf1)),
            border_width: px(0.0).into(),
            border_style: BorderStyle::None,
            border_color: Rgba::new(0, 0, 0, 0),
            divider_width: 0.0,
            opacity: 1.0,
            indicator_bg: Fill::Solid(rgb(0xffffff)),
            indicator_radius: 999.0,
            indicator_shadows: Rc::from([]),
            animations_enabled: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct SegmentItemVisual {
    padding_x: AbsoluteLength,
    gap: AbsoluteLength,
    radius_tl: AbsoluteLength,
    radius_tr: AbsoluteLength,
    radius_br: AbsoluteLength,
    radius_bl: AbsoluteLength,
    bg: Rgba,
    fg: Rgba,
    font_size: AbsoluteLength,
    font_weight: u16,
    icon_size: Length,
    icon_fg: Rgba,
    outline_style: BorderStyle,
    outline_width: AbsoluteLength,
    outline_offset: AbsoluteLength,
    outline_color: Rgba,
    cursor: Cursor,
    touch_min_target: Pixels,
}

impl SegmentItemVisual {
    fn error_fallback() -> Self {
        Self {
            padding_x: px(10.0).into(),
            gap: px(6.0).into(),
            radius_tl: px(999.0).into(),
            radius_tr: px(999.0).into(),
            radius_br: px(999.0).into(),
            radius_bl: px(999.0).into(),
            bg: Rgba::new(0, 0, 0, 0),
            fg: rgb(0xb91c1c),
            font_size: px(14.0).into(),
            font_weight: 500,
            icon_size: px(15.0).into(),
            icon_fg: rgb(0xb91c1c),
            outline_style: BorderStyle::None,
            outline_width: px(0.0).into(),
            outline_offset: px(0.0).into(),
            outline_color: Rgba::new(0, 0, 0, 0),
            cursor: Cursor::Default,
            touch_min_target: px(44.0),
        }
    }
}

fn compute_segmented_root(
    r: &ReadContext<'_>,
    cfg: &SegmentedStyleConfig,
    group_disabled: bool,
) -> Result<SegmentedRootVisual> {
    let state = r.read(cfg.runtime.state_signal())?;
    let dynamic_style = read_dynamic_style(r, cfg.dynamic_patch)?;

    let build = || -> std::result::Result<SegmentedRootVisual, StyleError> {
        let recipe = state.styles.recipe("segmented")?;
        let part_names = ["item", "indicator", "icon"];
        if recipe
            .parts
            .iter()
            .any(|part| !part_names.contains(&part.as_str()))
        {
            return Err(StyleError::new(
                "segmented.parts",
                "unsupported segmented part",
            ));
        }

        let context = build_resolve_context(state, &cfg.ancestor_scopes, &cfg.instance_scopes)?;
        cfg.validation_cache.validate(
            state.revision,
            &cfg.instance_patch,
            &context,
            &part_names,
        )?;
        if let Some(dynamic) = dynamic_style {
            dynamic.validate(&context, &part_names)?;
        }

        let states = build_state_selector(group_disabled, false, false, false, false, false);
        let variant = cfg.variant.as_deref();
        let size_layer = recipe.size(cfg.size);
        let root = resolve_with_layers(
            recipe,
            variant,
            size_layer,
            &cfg.instance_patch,
            dynamic_style,
            &context,
            &states,
            None,
        )?;
        let indicator = resolve_with_layers(
            recipe,
            variant,
            size_layer,
            &cfg.instance_patch,
            dynamic_style,
            &context,
            &states,
            Some("indicator"),
        )?;

        let fill_of = |gradient: &Option<crate::style::ResolvedGradient>, bg, default| {
            if let Some(grad) = gradient {
                Fill::Gradient(grad.to_solor(0.0))
            } else {
                Fill::Solid(resolved_color(bg, default))
            }
        };

        let width = if cfg.full_width {
            percent(100.0)
        } else {
            match root.width {
                Resolved::Value(v) => Length::from(v),
                _ => Length::from(px(300.0)),
            }
        };

        let border_px = resolved_px(&root.border_width, 0.0);
        let border_color = resolved_color(&root.border_color, Rgba::new(0, 0, 0, 0));
        let border_style = if border_px.get() > 0.0 && border_color.alpha > 0 {
            root.border_style.unwrap_or(BorderStyle::Solid)
        } else {
            BorderStyle::None
        };

        Ok(SegmentedRootVisual {
            width,
            height: match root.height {
                Resolved::Value(v) => Length::from(v),
                _ => Length::from(px(38.0)),
            },
            padding_x: resolved_px(&root.padding_left, 4.0).into(),
            padding_y: resolved_px(&root.padding_top, 4.0).into(),
            radius: resolved_px(&root.radius, 999.0).into(),
            bg: fill_of(
                &root.background_gradient,
                &root.background,
                Rgba::new(233, 236, 241, 255),
            ),
            border_width: border_px.into(),
            border_style,
            border_color,
            divider_width: if border_style != BorderStyle::None {
                border_px.get()
            } else {
                0.0
            },
            opacity: resolved_opacity(&root.opacity, 1.0),
            indicator_bg: fill_of(
                &indicator.background_gradient,
                &indicator.background,
                Rgba::new(255, 255, 255, 255),
            ),
            indicator_radius: resolved_px(&indicator.radius, 999.0).get().max(0.0),
            indicator_shadows: resolved_shadows(&indicator.shadows),
            animations_enabled: !state.reduced_motion
                && !cfg.transition_duration.is_zero()
                && !group_disabled,
        })
    };

    Ok(build().unwrap_or_else(|err| {
        log::warn!("Segmented style error: {err}");
        SegmentedRootVisual::error_fallback(cfg.full_width)
    }))
}

#[allow(clippy::too_many_arguments)]
fn compute_segment_item(
    r: &ReadContext<'_>,
    cfg: &SegmentedStyleConfig,
    index: usize,
    count: usize,
    disabled_sig: Signal<bool>,
    selected_sig: Signal<bool>,
    hovered: Signal<bool>,
    pressed: Signal<bool>,
    focus_visible: Signal<bool>,
) -> Result<SegmentItemVisual> {
    let state = r.read(cfg.runtime.state_signal())?;
    let disabled = *r.read(disabled_sig)?;
    let selected = *r.read(selected_sig)?;
    let is_hovered = !disabled && *r.read(hovered)?;
    let is_pressed = !disabled && *r.read(pressed)?;
    let is_focus_visible = !disabled && *r.read(focus_visible)?;
    let dynamic_style = read_dynamic_style(r, cfg.dynamic_patch)?;

    let build = || -> std::result::Result<SegmentItemVisual, StyleError> {
        let recipe = state.styles.recipe("segmented")?;
        let context = build_resolve_context(state, &cfg.ancestor_scopes, &cfg.instance_scopes)?;
        let states = build_state_selector(
            disabled,
            is_hovered,
            is_pressed,
            is_focus_visible,
            selected,
            false,
        );

        let variant = cfg.variant.as_deref();
        let size_layer = recipe.size(cfg.size);
        let root = resolve_with_layers(
            recipe,
            variant,
            size_layer,
            &cfg.instance_patch,
            dynamic_style,
            &context,
            &states,
            None,
        )?;
        let item = resolve_with_layers(
            recipe,
            variant,
            size_layer,
            &cfg.instance_patch,
            dynamic_style,
            &context,
            &states,
            Some("item"),
        )?;
        let icon = resolve_with_layers(
            recipe,
            variant,
            size_layer,
            &cfg.instance_patch,
            dynamic_style,
            &context,
            &states,
            Some("icon"),
        )?;

        let root_fg = resolved_color(&root.foreground, Rgba::new(32, 33, 38, 255));
        let fg = resolved_color(&item.foreground, root_fg);
        let root_font_size = resolved_px(&root.font_size, 14.0);
        let root_font_weight = root.font_weight.unwrap_or(500);
        let icon_extent = match icon.width {
            Resolved::Value(v) => v,
            _ => px(15.0),
        };
        let (outline_style, outline_width, outline_offset, outline_color) =
            focus_ring_from(is_focus_visible, disabled, &item);

        let border_px = resolved_px(&root.border_width, 0.0);
        let border_color = resolved_color(&root.border_color, Rgba::new(0, 0, 0, 0));
        let has_dividers = border_px.get() > 0.0
            && border_color.alpha > 0
            && root.border_style.unwrap_or(BorderStyle::Solid) != BorderStyle::None
            && count > 1;
        let item_radius: AbsoluteLength = resolved_px(&item.radius, 999.0).into();
        let zero_radius: AbsoluteLength = px(0.0).into();
        let (left_r, right_r) = if has_dividers {
            (
                if index == 0 { item_radius } else { zero_radius },
                if index + 1 == count {
                    item_radius
                } else {
                    zero_radius
                },
            )
        } else {
            (item_radius, item_radius)
        };

        Ok(SegmentItemVisual {
            padding_x: resolved_px(&item.padding_left, 10.0).into(),
            gap: resolved_px(&item.gap, 6.0).into(),
            radius_tl: left_r,
            radius_tr: right_r,
            radius_br: right_r,
            radius_bl: left_r,
            bg: resolved_color(&item.background, Rgba::new(0, 0, 0, 0)),
            fg,
            font_size: resolved_px(&item.font_size, root_font_size.get()).into(),
            font_weight: item.font_weight.unwrap_or(root_font_weight),
            icon_size: Length::from(icon_extent),
            icon_fg: resolved_color(&icon.foreground, fg),
            outline_style,
            outline_width,
            outline_offset,
            outline_color,
            cursor: if disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            touch_min_target: state.touch_min_target,
        })
    };

    Ok(build().unwrap_or_else(|_| SegmentItemVisual::error_fallback()))
}

/// Equal-width horizontal segmented control with single-Tab roving focus and animated pill indicator.
pub struct Segmented {
    segments: Vec<Segment>,
    selected: SelectionValue,
    accessible_label: Option<Property<SharedString>>,
    disabled: Property<bool>,
    on_change: Option<ChangeCallback>,
    full_width: bool,
    variant: Option<String>,
    size: Option<ControlSize>,
    focus_handles: Vec<Option<FocusHandle>>,
    transition_duration: Duration,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
}

impl Segmented {
    /// Creates a segmented control presenting `segments` bound to `selected`.
    pub fn new(
        segments: impl IntoIterator<Item = Segment>,
        selected: impl IntoSelectionValue,
    ) -> Self {
        let segments: Vec<Segment> = segments.into_iter().collect();
        let focus_handles = vec![None; segments.len()];
        Self {
            segments,
            selected: selected.into_selection_value(),
            accessible_label: None,
            disabled: false.into(),
            on_change: None,
            full_width: false,
            variant: None,
            size: None,
            focus_handles,
            transition_duration: Duration::from_millis(160),
            scopes: Vec::new(),
            theme: None,
            style: StylePatch::default(),
            dynamic_style: None,
        }
    }

    /// Sets the callback invoked when clicking or arrow-navigating selects a segment value.
    pub fn on_change(
        mut self,
        callback: impl Fn(SharedString, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(callback));
        self
    }

    /// Disables all segments in the control.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Sets an accessible group label on the control container.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Expands the control to fill `100%` of its container width.
    pub fn full_width(mut self, full_width: bool) -> Self {
        self.full_width = full_width;
        self
    }

    /// Selects a named recipe variant.
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Selects a preset control size (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = Some(size);
        self
    }

    /// Attaches an explicit [`FocusHandle`] for a specific segment index.
    pub fn option_focus_handle(mut self, index: usize, handle: FocusHandle) -> Self {
        if let Some(slot) = self.focus_handles.get_mut(index) {
            *slot = Some(handle);
        }
        self
    }

    /// Sets the sliding pill indicator duration (`Duration::ZERO` snaps immediately).
    pub fn transition_duration(mut self, duration: Duration) -> Self {
        self.transition_duration = duration;
        self
    }

    /// Pushes an instance-level [`ThemeScope`] override.
    pub fn scope(mut self, scope: ThemeScope) -> Self {
        self.scopes.push(scope);
        self
    }

    /// Overrides the [`ThemeRuntime`] instead of reading the nearest ancestor [`crate::provide_theme`].
    pub fn theme(mut self, runtime: ThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Attaches a live reactive [`StylePatch`] signal layered above static overrides.
    pub fn dynamic_style(mut self, patch: Signal<StylePatch>) -> Self {
        self.dynamic_style = Some(patch);
        self
    }

    /// Validates this segmented control's scopes, instance style patch, and optional variant.
    pub fn validate(
        &self,
        context: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> std::result::Result<(), StyleError> {
        validate_component_style(
            context,
            styles,
            "segmented",
            &["item", "indicator", "icon"],
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl WidgetStyled for Segmented {
    type Part = SegmentedPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

impl Render for Segmented {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let cfg = Rc::new(SegmentedStyleConfig {
            runtime,
            ancestor_scopes,
            instance_scopes: self.scopes,
            variant: self.variant,
            size: self.size,
            instance_patch: self.style,
            validation_cache: PatchValidationCache::default(),
            dynamic_patch: self.dynamic_style,
            full_width: self.full_width,
            transition_duration: self.transition_duration,
        });

        let selected_prop = self.selected;
        let selected_writer = selected_prop.clone();
        let selected_sig = cx
            .derived(move |r| selected_prop.read(r))
            .expect("segmented selected signal");

        let group_disabled_prop = self.disabled;
        let group_disabled_sig = cx
            .derived({
                let group_disabled_prop = group_disabled_prop.clone();
                move |r| Ok(r.read_prop(&group_disabled_prop)?)
            })
            .expect("segmented disabled signal");

        let segment_meta: Rc<[(SharedString, bool)]> = self
            .segments
            .iter()
            .map(|seg| (seg.value.clone(), seg.disabled))
            .collect();

        let selected_index = cx
            .derived({
                let segment_meta = Rc::clone(&segment_meta);
                move |r| {
                    let cur = r.read(selected_sig)?;
                    Ok(cur
                        .as_ref()
                        .and_then(|val| segment_meta.iter().position(|(v, _)| v == val)))
                }
            })
            .expect("segmented selected index signal");

        let root_visual = cx
            .derived({
                let cfg = Rc::clone(&cfg);
                move |r| compute_segmented_root(r, &cfg, *r.read(group_disabled_sig)?)
            })
            .expect("segmented root visual signal");

        let initial_index = cx.read(selected_index).ok().and_then(|v| *v).unwrap_or(0) as f32;
        let anim_index = cx.signal(initial_index);
        let anim_needs_tick = cx
            .derived(move |r| {
                let rv = r.read(root_visual)?;
                let Some(target) = *r.read(selected_index)? else {
                    return Ok(false);
                };
                Ok(rv.animations_enabled && (*r.read(anim_index)? - target as f32).abs() > 1e-3)
            })
            .expect("segmented anim tick signal");

        let initial_reduced_motion = cx
            .read(runtime.state_signal())
            .map(|s| s.reduced_motion)
            .unwrap_or(false);
        let timing_duration = if initial_reduced_motion {
            Duration::ZERO
        } else {
            self.transition_duration
        };
        let timing = Transition::new(timing_duration).ease_out();

        let first_enabled = self
            .segments
            .iter()
            .position(|seg| !seg.disabled)
            .unwrap_or(0);
        let fallback_active = cx.signal(first_enabled);
        let effective_active = cx
            .derived({
                let segment_meta = Rc::clone(&segment_meta);
                move |r| {
                    let current = r.read(selected_sig)?;
                    if let Some(val) = current.as_ref()
                        && let Some(idx) = segment_meta
                            .iter()
                            .position(|(opt_val, opt_disabled)| !*opt_disabled && opt_val == val)
                    {
                        return Ok(idx);
                    }
                    let fb = *r.read(fallback_active)?;
                    if segment_meta.get(fb).is_some_and(|(_, dis)| !*dis) {
                        return Ok(fb);
                    }
                    Ok(segment_meta.iter().position(|(_, dis)| !*dis).unwrap_or(0))
                }
            })
            .expect("segmented effective active index signal");

        let on_change = self.on_change;
        let roving = RovingFocus::new(effective_active, {
            let segment_meta = Rc::clone(&segment_meta);
            let on_change = on_change.clone();
            let selected_writer = selected_writer.clone();
            move |target_index, cx| {
                cx.set(fallback_active, target_index)?;
                if *cx.read(group_disabled_sig)? {
                    return Ok(());
                }
                let Some((val, seg_disabled)) = segment_meta.get(target_index) else {
                    return Ok(());
                };
                if *seg_disabled {
                    return Ok(());
                }
                let already = cx.read(selected_sig)?.as_ref() == Some(val);
                if !already {
                    selected_writer.write(Some(val.clone()), cx);
                    if let Some(cb) = &on_change {
                        cb(val.clone(), cx)?;
                    }
                }
                Ok(())
            }
        })
        .orientation(RovingOrientation::Horizontal)
        .loop_navigation(true)
        .home_end(true);

        let slide_state = Rc::new(RefCell::new(ValueTransition::new(initial_index)));
        let count = self.segments.len();

        let mut container = div()
            .flex()
            .flex_row()
            .flex_shrink(0.0)
            .items_stretch()
            .w(Property::from_signal(root_visual, |v| v.width))
            .h(Property::from_signal(root_visual, |v| v.height))
            .pl(Property::from_signal(root_visual, |v| v.padding_x))
            .pr(Property::from_signal(root_visual, |v| v.padding_x))
            .pt(Property::from_signal(root_visual, |v| v.padding_y))
            .pb(Property::from_signal(root_visual, |v| v.padding_y))
            .rounded(Property::from_signal(root_visual, |v| v.radius))
            .bg(Property::from_signal(root_visual, |v| {
                Background::Fixed(v.bg.clone())
            }))
            .border(Property::from_signal(root_visual, |v| v.border_width))
            .border_style(Property::from_signal(root_visual, |v| v.border_style))
            .border_color(Property::from_signal(root_visual, |v| v.border_color))
            .opacity(Property::from_signal(root_visual, |v| v.opacity))
            .transition([TransitionProperty::Opacity], timing)
            .role(Role::Group)
            .orientation(Orientation::Horizontal)
            .on_frame_when(anim_needs_tick, move |now, cx| {
                let Some(target_idx) = *cx.read(selected_index)? else {
                    return Ok(());
                };
                let target = target_idx as f32;
                let current = *cx.read(anim_index)?;
                let next = slide_state
                    .borrow_mut()
                    .step(now, current, target, timing_duration);
                cx.set(anim_index, next)
            })
            .paint(move |paint_cx| {
                if count == 0 {
                    return Ok(());
                }
                let rv = paint_cx.read(root_visual)?.clone();
                let w = paint_cx.size.width.get();
                let h = paint_cx.size.height.get();
                if w <= 0.0 || h <= 0.0 {
                    return Ok(());
                }
                let slot_w = w / (count as f32);
                if let Some(target_idx) = *paint_cx.read(selected_index)? {
                    let pos = if rv.animations_enabled {
                        *paint_cx.read(anim_index)?
                    } else {
                        target_idx as f32
                    };
                    let ind_origin = Origin {
                        x: px(slot_w * pos),
                        y: px(0.0),
                    };
                    let ind_size = Size {
                        width: px(slot_w),
                        height: px(h),
                    };
                    let outer_r = rv.indicator_radius.min(h * 0.5);
                    let ind_radii = if rv.divider_width > 0.0 && count > 1 {
                        let left_r = outer_r * (1.0 - pos.clamp(0.0, 1.0));
                        let right_r = outer_r * (1.0 - ((count - 1) as f32 - pos).clamp(0.0, 1.0));
                        Corners {
                            top_left: px(left_r),
                            top_right: px(right_r),
                            bottom_right: px(right_r),
                            bottom_left: px(left_r),
                        }
                    } else {
                        Corners::all(px(outer_r))
                    };
                    for shadow in rv.indicator_shadows.iter().filter(|s| !s.inset) {
                        paint_cx.paint_shadow(ind_origin, ind_size, ind_radii, *shadow)?;
                    }
                    paint_cx.fill_rounded_rect(ind_origin, ind_size, ind_radii, rv.indicator_bg)?;
                    for shadow in rv.indicator_shadows.iter().filter(|s| s.inset) {
                        paint_cx.paint_shadow(ind_origin, ind_size, ind_radii, *shadow)?;
                    }
                }
                if rv.divider_width > 0.0 && rv.border_color.alpha > 0 {
                    for split in 1..count {
                        let x = (slot_w * split as f32 - rv.divider_width * 0.5).round();
                        paint_cx.fill_rounded_rect(
                            Origin {
                                x: px(x),
                                y: px(0.0),
                            },
                            Size {
                                width: px(rv.divider_width),
                                height: px(h),
                            },
                            Corners::all(px(0.0)),
                            Fill::Solid(rv.border_color),
                        )?;
                    }
                }
                Ok(())
            });

        if let Some(a11y_label) = self.accessible_label {
            container = container.label(a11y_label);
        }

        for (index, segment) in self.segments.into_iter().enumerate() {
            let hovered = cx.signal(false);
            let pressed = cx.signal(false);
            let focus_visible = cx.signal(false);

            let seg_value = segment.value;
            let seg_disabled = segment.disabled;
            let item_disabled_prop: Property<bool> = if seg_disabled {
                true.into()
            } else {
                group_disabled_prop.clone()
            };
            let item_disabled_sig = cx
                .derived({
                    let item_disabled_prop = item_disabled_prop.clone();
                    move |r| Ok(r.read_prop(&item_disabled_prop)?)
                })
                .expect("segmented item disabled signal");

            let is_selected = cx
                .derived({
                    let seg_value = seg_value.clone();
                    move |r| Ok(r.read(selected_sig)?.as_ref() == Some(&seg_value))
                })
                .expect("segmented item selected signal");

            let visual = cx
                .derived({
                    let cfg = Rc::clone(&cfg);
                    move |r| {
                        compute_segment_item(
                            r,
                            &cfg,
                            index,
                            count,
                            item_disabled_sig,
                            is_selected,
                            hovered,
                            pressed,
                            focus_visible,
                        )
                    }
                })
                .expect("segmented item visual signal");

            let initial_touch = cx
                .read(visual)
                .map(|v| v.touch_min_target)
                .unwrap_or_else(|_| px(44.0));

            let press_behavior = Pressable::new({
                let on_change = on_change.clone();
                let seg_value = seg_value.clone();
                let selected_writer = selected_writer.clone();
                move |cx| {
                    if *cx.read(item_disabled_sig)? {
                        return Ok(());
                    }
                    cx.set(fallback_active, index)?;
                    let already = cx.read(selected_sig)?.as_ref() == Some(&seg_value);
                    if !already {
                        selected_writer.write(Some(seg_value.clone()), cx);
                        if let Some(cb) = &on_change {
                            cb(seg_value.clone(), cx)?;
                        }
                    }
                    Ok(())
                }
            })
            .pressed_signal(pressed);

            let mut roving_item = RovingItem::new(index).disabled(item_disabled_prop);
            if let Some(Some(handle)) = self.focus_handles.get(index) {
                roving_item = roving_item.handle(*handle);
            }

            let mut item = div()
                .flex()
                .flex_row()
                .flex_1()
                .min_w(px(0.0))
                .items_center()
                .justify_center()
                .pl(Property::from_signal(visual, |v| v.padding_x))
                .pr(Property::from_signal(visual, |v| v.padding_x))
                .gap(Property::from_signal(visual, |v| v.gap))
                .rounded_tl(Property::from_signal(visual, |v| v.radius_tl))
                .rounded_tr(Property::from_signal(visual, |v| v.radius_tr))
                .rounded_br(Property::from_signal(visual, |v| v.radius_br))
                .rounded_bl(Property::from_signal(visual, |v| v.radius_bl))
                .bg(Property::from_signal(visual, |v| {
                    Background::Fixed(Fill::Solid(v.bg))
                }))
                .outline_style(Property::from_signal(visual, |v| v.outline_style))
                .outline_width(Property::from_signal(visual, |v| v.outline_width))
                .outline_offset(Property::from_signal(visual, |v| v.outline_offset))
                .outline_color(Property::from_signal(visual, |v| v.outline_color))
                .cursor(Property::from_signal(visual, |v| v.cursor))
                .role(Role::Radio)
                .checked(Property::from_signal(is_selected, |s| Checked::from(*s)))
                .selected(Property::from_signal(is_selected, |s| *s))
                .label(segment.label.clone())
                .touch_min_size(Size {
                    width: initial_touch,
                    height: initial_touch,
                })
                .pressable(press_behavior)
                .roving_item(&roving, roving_item)
                .on_hover(move |entered, cx| cx.set(hovered, entered))
                .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
                .on_blur(move |cx| cx.set(focus_visible, false));

            if let Some(icon) = segment.icon {
                let icon_fg = cx
                    .derived(move |r| Ok(r.read(visual)?.icon_fg))
                    .expect("segmented icon_fg");
                let icon_cx = IconContext {
                    size: Property::from_signal(visual, |v| v.icon_size),
                    color: icon_fg,
                };
                item = item.child(icon.render(&icon_cx, cx));
            }

            if segment.show_label {
                item = item.child(
                    text(segment.label)
                        .whitespace_nowrap()
                        .text_color(Property::from_signal(visual, |v| v.fg))
                        .text_size(Property::from_signal(visual, |v| v.font_size))
                        .font_weight(Property::from_signal(visual, |v| v.font_weight)),
                );
            }

            container = container.child(item);
        }

        container
    }
}

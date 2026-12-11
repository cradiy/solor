//! Core editing logic and styled components for [`TextInput`] and [`TextArea`].
use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
    rc::Rc,
    time::Duration,
};

use crate::{Interactive, Pressable, scrollbar};
use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Fill, FocusHandle, IntoElement, Length, Pixels,
    ReadContext, Render, Rgba, ScrollHandle, SharedString, Signal, Styled, Transition,
    TransitionProperty, div,
    keyboard::{Key, KeyDownContext, KeyEvent, NamedKey},
    layout::{Origin, Size},
    percent, px, rgb,
    semantics::Role,
    style::{Background, BorderStyle, Cursor, PointerEvents, Property, WhiteSpace},
    text,
    text::{CaretMove, TextInputAction, TextInputPurpose, TextInputState, TextSelection},
};

use super::super::shared::key_context;
use crate::{
    icon::{BuiltinIcon, IconContext, IconSource, WidgetIcons, resolve_icons},
    style::{
        BorderMotion, ControlSize, FieldChrome, LabelPlacement, Part, Resolved, ResolvedGradient,
        State, StateSelector, StylePatch, WidgetStyled,
    },
    theme::{
        ResolveContext, StyleError, ThemeRuntime, ThemeScope, resolve_runtime, resolve_scope_stack,
    },
};

use super::{
    adornment::InputAdornment,
    resize::{ResizeLimits, ResizeTracker, ResizedSize, TextAreaResize},
};
use crate::components::shared::{
    PatchValidationCache, build_resolve_context, read_dynamic_style, resolve_with_layers,
};

type ChangeCallback = Rc<dyn Fn(&str, &mut Context<'_>) -> Result<()>>;
type SubmitCallback = Rc<dyn Fn(&str, &mut Context<'_>) -> Result<()>>;
type PressCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;

/// Sub-part selectors exposed by [`TextInput`] and [`TextArea`] through [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InputPart {
    /// Floating label rendered inside the field at rest and above it when focused or non-empty.
    Label,
    /// Placeholder text rendered when the field is empty and not composing IME input.
    Placeholder,
    /// Focused insertion caret (`text_color` controls caret color, `w` controls caret width).
    Caret,
    /// Selection highlight fill (`bg` controls selection background color).
    Selection,
    /// Trailing clear or password visibility toggle button.
    ActionButton,
    /// Bottom-right drag handle rendered by [`TextArea`] when resizing is enabled.
    ResizeHandle,
    /// Vertical scrollbar rendered inside [`TextArea`].
    Scrollbar,
}

impl Part for InputPart {
    fn name(&self) -> &str {
        match self {
            Self::Label => "label",
            Self::Placeholder => "placeholder",
            Self::Caret => "caret",
            Self::Selection => "selection",
            Self::ActionButton => "action_button",
            Self::ResizeHandle => "resize_handle",
            Self::Scrollbar => "scrollbar",
        }
    }
}

/// Operating mode for [`TextInput`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextInputMode {
    /// Single-line plain text input.
    #[default]
    Text,
    /// Single-line masked password input.
    Password,
}

/// Optional validation helper passed cleanly when composing forms.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InputValidation {
    /// Whether the field is currently in an invalid state (activates `"invalid"` recipe variant).
    pub invalid: bool,
    /// Optional descriptive error message paired with the invalid state.
    pub message: Option<SharedString>,
}

impl InputValidation {
    /// Marks the input as valid with no error message.
    pub fn valid() -> Self {
        Self::default()
    }

    /// Marks the input as invalid with a descriptive message.
    pub fn invalid(message: impl Into<SharedString>) -> Self {
        Self {
            invalid: true,
            message: Some(message.into()),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct InputVisual {
    width: Length,
    height: Length,
    min_width: Length,
    min_height: Length,
    padding_top: Pixels,
    padding_right: Pixels,
    padding_bottom: Pixels,
    padding_left: Pixels,
    gap: Pixels,
    radius: AbsoluteLength,
    bottom_radius: AbsoluteLength,
    indicator_height: Pixels,
    indicator_bg: Rgba,
    label_fg: Rgba,
    label_notch_bg: Rgba,
    label_font_size: Pixels,
    label_font_weight: u16,
    label_placement: LabelPlacement,
    is_outlined: bool,
    box_height: Pixels,
    bg: Fill,
    fg: Rgba,
    font_size: Pixels,
    line_height: Pixels,
    font_weight: u16,
    border_width: Pixels,
    border_style: BorderStyle,
    border_fill: Fill,
    border_flow: Option<(ResolvedGradient, f32)>,
    opacity: f32,
    outline_style: BorderStyle,
    outline_width: AbsoluteLength,
    outline_offset: AbsoluteLength,
    outline_color: Rgba,
    placeholder_fg: Rgba,
    caret_fg: Rgba,
    caret_width: Pixels,
    selection_bg: Rgba,
    action_fg: Rgba,
    action_hover_bg: Rgba,
    action_hover_fg: Rgba,
    action_radius: Pixels,
    resize_fg: Rgba,
    resize_active_fg: Rgba,
    scrollbar_thumb: Rgba,
    scrollbar_thumb_hover: Rgba,
    scrollbar_thumb_drag: Rgba,
    scrollbar_track_hover: Rgba,
    touch_min_target: Pixels,
    animations_enabled: bool,
    default_outer_width: Pixels,
    error: Option<StyleError>,
}

fn default_line_height(size: Pixels) -> Pixels {
    size * std::f32::consts::GOLDEN_RATIO
}

impl InputVisual {
    fn error_fallback(error: StyleError, multiline: bool) -> Self {
        let err = rgb(0xb91c1c);
        Self {
            width: px(if multiline { 320.0 } else { 240.0 }).into(),
            height: if multiline {
                Length::Auto
            } else {
                px(34.0).into()
            },
            min_width: px(120.0).into(),
            min_height: Length::Auto,
            padding_top: px(if multiline { 8.0 } else { 0.0 }),
            padding_right: px(12.0),
            padding_bottom: px(if multiline { 8.0 } else { 0.0 }),
            padding_left: px(12.0),
            gap: px(8.0),
            radius: px(8.0).into(),
            bottom_radius: px(8.0).into(),
            indicator_height: px(0.0),
            indicator_bg: Rgba::new(0, 0, 0, 0),
            label_fg: rgb(0x626c7b),
            label_notch_bg: rgb(0xffffff),
            label_font_size: px(12.5),
            label_font_weight: 500,
            label_placement: LabelPlacement::Outside,
            is_outlined: true,
            box_height: px(34.0),
            bg: Fill::Solid(rgb(0xffffff)),
            fg: rgb(0x202126),
            font_size: px(14.0),
            line_height: default_line_height(px(14.0)),
            font_weight: 400,
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_fill: Fill::Solid(err),
            border_flow: None,
            opacity: 1.0,
            outline_style: BorderStyle::None,
            outline_width: px(0.0).into(),
            outline_offset: px(0.0).into(),
            outline_color: Rgba::new(0, 0, 0, 0),
            placeholder_fg: rgb(0x626c7b),
            caret_fg: err,
            caret_width: px(1.5),
            selection_bg: Rgba::new(185, 28, 28, 48),
            action_fg: rgb(0x626c7b),
            action_hover_bg: rgb(0xe9ecf1),
            action_hover_fg: rgb(0x202126),
            action_radius: px(6.0),
            resize_fg: rgb(0x626c7b),
            resize_active_fg: err,
            scrollbar_thumb: Rgba::new(120, 128, 140, 115),
            scrollbar_thumb_hover: Rgba::new(120, 128, 140, 185),
            scrollbar_thumb_drag: err,
            scrollbar_track_hover: Rgba::new(120, 128, 140, 38),
            touch_min_target: px(44.0),
            animations_enabled: false,
            default_outer_width: px(if multiline { 320.0 } else { 240.0 }),
            error: Some(error),
        }
    }
}

fn resolved_color(value: &Resolved<Rgba>, fallback: Rgba) -> Rgba {
    match value {
        Resolved::Value(c) => *c,
        Resolved::Clear => Rgba::new(0, 0, 0, 0),
        Resolved::Unset => fallback,
    }
}

fn resolved_px(value: &Resolved<Pixels>, fallback: f32) -> Pixels {
    match value {
        Resolved::Value(v) => *v,
        Resolved::Clear => px(0.0),
        Resolved::Unset => px(fallback),
    }
}

fn resolved_length(value: &Resolved<Pixels>) -> Length {
    match value {
        Resolved::Value(v) => Length::from(*v),
        Resolved::Clear | Resolved::Unset => Length::Auto,
    }
}

#[derive(Clone)]
struct VisualSpec {
    recipe_name: &'static str,
    multiline: bool,
    rows: usize,
    ancestor_scopes: Rc<[ThemeScope]>,
    instance_scopes: Vec<ThemeScope>,
    variant: Option<String>,
    size: Option<ControlSize>,
    instance_patch: StylePatch,
    validation_cache: PatchValidationCache,
    dynamic_patch: Option<Signal<StylePatch>>,
    disabled_prop: Property<bool>,
    invalid_prop: Property<bool>,
    hovered: Signal<bool>,
    focused: Signal<bool>,
    focus_visible: Signal<bool>,
    full_width: bool,
    transition_duration: Duration,
}

#[allow(clippy::too_many_arguments)]
fn compute_input_visual(
    r: &ReadContext<'_>,
    runtime: ThemeRuntime,
    spec: &VisualSpec,
) -> Result<InputVisual> {
    let state = r.read(runtime.state_signal())?;
    let disabled = r.read_prop(&spec.disabled_prop)?;
    let is_invalid = r.read_prop(&spec.invalid_prop)?;
    let is_hovered = !disabled && *r.read(spec.hovered)?;
    let is_focused = !disabled && *r.read(spec.focused)?;
    let is_focus_visible = !disabled && (*r.read(spec.focus_visible)? || is_focused);

    let explicit_invalid_variant = spec.variant.as_deref() == Some("invalid");
    let effective_variant = if explicit_invalid_variant {
        None
    } else {
        spec.variant.as_deref()
    };
    let is_invalid = is_invalid || explicit_invalid_variant;

    let dynamic_style = read_dynamic_style(r, spec.dynamic_patch)?;

    let build = || -> Result<InputVisual, StyleError> {
        let recipe = state.styles.recipe(spec.recipe_name)?;
        let size_layer = recipe.size(spec.size);
        let expected_parts: &[&str] = if spec.multiline {
            &[
                "label",
                "placeholder",
                "caret",
                "selection",
                "action_button",
                "resize_handle",
                "scrollbar",
                "indicator",
            ]
        } else {
            &[
                "label",
                "placeholder",
                "caret",
                "selection",
                "action_button",
                "indicator",
            ]
        };
        let allowed: BTreeSet<&str> = expected_parts.iter().copied().collect();
        if recipe.parts.iter().any(|p| !allowed.contains(p.as_str())) {
            return Err(StyleError::new(
                format!("{}.parts", spec.recipe_name),
                "unsupported input part",
            ));
        }

        let context = build_resolve_context(state, &spec.ancestor_scopes, &spec.instance_scopes)?;
        spec.validation_cache.validate(
            state.revision,
            &spec.instance_patch,
            &context,
            expected_parts,
        )?;
        if let Some(dynamic) = dynamic_style {
            dynamic.validate(&context, expected_parts)?;
        }

        let mut states = StateSelector::default();
        if disabled {
            states.0.insert(State::Disabled);
        } else {
            if is_hovered {
                states.0.insert(State::Hovered);
            }
            if is_focus_visible {
                states.0.insert(State::FocusVisible);
            }
            if is_invalid {
                states.0.insert(State::Invalid);
            }
        }

        let resolve_part = |part: Option<&str>, sel: &StateSelector| {
            resolve_with_layers(
                recipe,
                effective_variant,
                size_layer,
                &spec.instance_patch,
                dynamic_style,
                &context,
                sel,
                part,
            )
        };

        let root = resolve_part(None, &states)?;
        let placeholder = resolve_part(Some("placeholder"), &states)?;
        let caret = resolve_part(Some("caret"), &states)?;
        let selection = resolve_part(Some("selection"), &states)?;
        let action_resting = resolve_part(Some("action_button"), &StateSelector::default())?;
        let mut hover_states = StateSelector::default();
        hover_states.0.insert(State::Hovered);
        let action_hovered = resolve_part(Some("action_button"), &hover_states)?;

        let (
            resize_fg,
            resize_active_fg,
            scrollbar_thumb,
            scrollbar_thumb_hover,
            scrollbar_thumb_drag,
            scrollbar_track_hover,
        ) = if spec.multiline {
            let resize_rest = resolve_part(Some("resize_handle"), &StateSelector::default())?;
            let resize_hover = resolve_part(Some("resize_handle"), &hover_states)?;
            let mut pressed_states = StateSelector::default();
            pressed_states.0.insert(State::Pressed);
            let sb_rest = resolve_part(Some("scrollbar"), &StateSelector::default())?;
            let sb_hover = resolve_part(Some("scrollbar"), &hover_states)?;
            let sb_pressed = resolve_part(Some("scrollbar"), &pressed_states)?;
            let rest_fg = resolved_color(&resize_rest.foreground, rgb(0x626c7b));
            let sb_thumb = resolved_color(&sb_rest.foreground, Rgba::new(120, 128, 140, 115));
            let sb_thumb_hover = resolved_color(&sb_hover.foreground, sb_thumb);
            (
                rest_fg,
                resolved_color(&resize_hover.foreground, rest_fg),
                sb_thumb,
                sb_thumb_hover,
                resolved_color(&sb_pressed.foreground, sb_thumb_hover),
                resolved_color(&sb_hover.background, Rgba::new(120, 128, 140, 38)),
            )
        } else {
            let muted = rgb(0x626c7b);
            (
                muted,
                muted,
                Rgba::new(120, 128, 140, 115),
                Rgba::new(120, 128, 140, 185),
                rgb(0x1677ff),
                Rgba::new(120, 128, 140, 38),
            )
        };

        let transparent = Rgba::new(0, 0, 0, 0);
        let animations_enabled =
            !state.reduced_motion && !spec.transition_duration.is_zero() && !disabled;
        let bg = if let Some(gradient) = &root.background_gradient {
            Fill::Gradient(gradient.to_solor(0.0))
        } else {
            Fill::Solid(resolved_color(&root.background, rgb(0xffffff)))
        };
        let mut border_flow = None;
        let border_fill = if let Some(gradient) = &root.border_gradient {
            if let Some(BorderMotion::Flow { seconds_per_cycle }) = root.border_motion
                && animations_enabled
                && resolved_px(&root.border_width, 0.0) > px(0.0)
            {
                border_flow = Some((gradient.clone(), seconds_per_cycle));
            }
            Fill::Gradient(gradient.to_solor(0.0))
        } else {
            Fill::Solid(resolved_color(&root.border_color, rgb(0xd9d9d9)))
        };

        let fg = resolved_color(&root.foreground, rgb(0x202126));
        let font_size = resolved_px(&root.font_size, 14.0);
        let line_height = default_line_height(font_size);
        let font_weight = root.font_weight.unwrap_or(400);
        let border_width = resolved_px(&root.border_width, 1.0);
        let padding_top = resolved_px(&root.padding_top, if spec.multiline { 8.0 } else { 0.0 });
        let padding_right = resolved_px(&root.padding_right, 12.0);
        let padding_bottom =
            resolved_px(&root.padding_bottom, if spec.multiline { 8.0 } else { 0.0 });
        let padding_left = resolved_px(&root.padding_left, 12.0);

        let height = if spec.multiline {
            match root.height {
                Resolved::Value(h) => Length::from(h),
                Resolved::Clear | Resolved::Unset => {
                    let rows = spec.rows.max(1) as f32;
                    let total =
                        line_height * rows + padding_top + padding_bottom + border_width * 2.0;
                    Length::from(total)
                }
            }
        } else {
            resolved_length(&root.height)
        };

        let (indicator_height, indicator_bg) = if recipe.parts.contains("indicator") {
            let ind = resolve_part(Some("indicator"), &states)?;
            (
                resolved_px(&ind.height, 0.0),
                resolved_color(&ind.background, transparent),
            )
        } else {
            (px(0.0), transparent)
        };
        let chrome = root
            .field_chrome
            .unwrap_or(if indicator_height.get() > 0.0 {
                FieldChrome::Filled
            } else {
                FieldChrome::Outlined
            });
        let is_outlined = chrome == FieldChrome::Outlined;
        let label_placement = root.label_placement.unwrap_or(LabelPlacement::Outside);
        let placeholder_fg = resolved_color(&placeholder.foreground, rgb(0x626c7b));
        let (label_fg, label_notch_bg, label_font_size, label_font_weight) =
            if recipe.parts.contains("label") {
                let lbl = resolve_part(Some("label"), &states)?;
                (
                    resolved_color(&lbl.foreground, placeholder_fg),
                    resolved_color(&lbl.background, transparent),
                    resolved_px(&lbl.font_size, 12.5),
                    lbl.font_weight.unwrap_or(500),
                )
            } else {
                (
                    placeholder_fg,
                    match &bg {
                        Fill::Solid(c) if c.alpha > 0 => *c,
                        _ => rgb(0xffffff),
                    },
                    px(12.5),
                    500,
                )
            };

        let (outline_style, outline_width, outline_offset, outline_color) =
            if is_focus_visible && !disabled {
                let ring_width = resolved_px(&root.focus_ring_width, 2.0);
                if ring_width.get() > 0.0 {
                    let ring_color =
                        resolved_color(&root.focus_ring_color, Rgba::new(40, 102, 199, 255));
                    let ring_offset = resolved_px(&root.focus_ring_offset, 1.0);
                    (
                        BorderStyle::Solid,
                        ring_width.into(),
                        ring_offset.into(),
                        ring_color,
                    )
                } else {
                    (
                        BorderStyle::None,
                        px(0.0).into(),
                        px(0.0).into(),
                        transparent,
                    )
                }
            } else {
                (
                    BorderStyle::None,
                    px(0.0).into(),
                    px(0.0).into(),
                    transparent,
                )
            };

        let opacity = match root.opacity {
            Resolved::Value(v) => v,
            Resolved::Clear | Resolved::Unset => 1.0,
        };

        let width = if spec.full_width {
            percent(100.0)
        } else {
            resolved_length(&root.width)
        };

        let action_fg = resolved_color(&action_resting.foreground, rgb(0x626c7b));
        let default_outer_width =
            resolved_px(&root.width, if spec.multiline { 320.0 } else { 240.0 });

        Ok(InputVisual {
            width,
            height,
            min_width: resolved_length(&root.min_width),
            min_height: resolved_length(&root.min_height),
            padding_top,
            padding_right,
            padding_bottom,
            padding_left,
            gap: resolved_px(&root.gap, 8.0),
            radius: resolved_px(&root.radius, 8.0).into(),
            bottom_radius: if chrome == FieldChrome::Filled {
                px(0.0).into()
            } else {
                resolved_px(&root.radius, 8.0).into()
            },
            indicator_height,
            indicator_bg,
            label_fg,
            label_notch_bg,
            label_font_size,
            label_font_weight,
            label_placement,
            is_outlined,
            box_height: resolved_px(&root.height, 34.0),
            bg,
            fg,
            font_size,
            line_height,
            font_weight,
            border_width,
            border_style: root.border_style.unwrap_or(BorderStyle::Solid),
            border_fill,
            border_flow,
            opacity,
            outline_style,
            outline_width,
            outline_offset,
            outline_color,
            placeholder_fg,
            caret_fg: resolved_color(&caret.foreground, rgb(0x1677ff)),
            caret_width: resolved_px(&caret.width, 1.5).max(px(0.5)),
            selection_bg: resolved_color(&selection.background, Rgba::new(22, 119, 255, 56)),
            action_fg,
            action_hover_bg: resolved_color(&action_hovered.background, rgb(0xe9ecf1)),
            action_hover_fg: resolved_color(&action_hovered.foreground, fg),
            action_radius: resolved_px(&action_resting.radius, 6.0),
            resize_fg,
            resize_active_fg,
            scrollbar_thumb,
            scrollbar_thumb_hover,
            scrollbar_thumb_drag,
            scrollbar_track_hover,
            touch_min_target: state.touch_min_target,
            animations_enabled,
            default_outer_width,
            error: None,
        })
    };

    Ok(match build() {
        Ok(v) => v,
        Err(error) => {
            log::warn!("Input style error ({}): {error}", spec.recipe_name);
            InputVisual::error_fallback(error, spec.multiline)
        }
    })
}

#[derive(Clone)]
struct KeyHandlerConfig {
    state: Signal<TextInputState>,
    multiline: bool,
    disabled_prop: Property<bool>,
    read_only_prop: Property<bool>,
    edit_blocked: Signal<bool>,
    max_length: Option<usize>,
    preferred_x: Rc<Cell<Option<f32>>>,
    on_change: Option<ChangeCallback>,
    on_submit: Option<SubmitCallback>,
}

fn sanitize_for_mode(raw: &str, multiline: bool) -> String {
    if multiline {
        raw.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        raw.chars().filter(|c| *c != '\r' && *c != '\n').collect()
    }
}

fn clamp_insertion(
    current: &str,
    selection: TextSelection,
    inserted: &str,
    max_length: Option<usize>,
) -> String {
    let Some(limit) = max_length else {
        return inserted.to_owned();
    };
    let range = selection.range();
    let current_chars = current.chars().count();
    let replaced_chars = current[range].chars().count();
    let remaining = limit.saturating_sub(current_chars.saturating_sub(replaced_chars));
    inserted.chars().take(remaining).collect()
}

fn apply_committed_edit(
    cx: &mut Context<'_>,
    cfg: &KeyHandlerConfig,
    coalesce: bool,
    edit: impl FnOnce(&mut TextInputState),
) -> Result<()> {
    let changed = cx.update_in_place(cfg.state, |s| {
        let before = s.text_revision();
        if coalesce {
            edit(s)
        } else {
            s.edit_transaction(edit)
        }
        before != s.text_revision()
    })?;
    if changed && let Some(cb) = &cfg.on_change {
        let after = cx.read(cfg.state)?.text().to_owned();
        cb(&after, cx)?;
    }
    Ok(())
}

fn insert_text(
    cx: &mut Context<'_>,
    cfg: &KeyHandlerConfig,
    raw: &str,
    coalesce: bool,
) -> Result<()> {
    let text = sanitize_for_mode(raw, cfg.multiline);
    if text.is_empty() {
        return Ok(());
    }
    let state = cx.read(cfg.state)?;
    let bounded = clamp_insertion(state.text(), state.selection(), &text, cfg.max_length);
    if bounded.is_empty() && state.selection().range().is_empty() {
        return Ok(());
    }
    apply_committed_edit(cx, cfg, coalesce, |s| s.commit(&bounded))
}

fn handle_paste(cx: &mut KeyDownContext<'_>, cfg: &KeyHandlerConfig) -> Result<()> {
    let cfg = cfg.clone();
    cx.paste_styled(move |content, cx| {
        if *cx.read(cfg.edit_blocked)? || cx.read(cfg.state)?.preedit().is_some() {
            return Ok(());
        }
        cfg.preferred_x.set(None);
        match content {
            solor::clipboard::ClipboardText::Plain(text) => insert_text(cx, &cfg, &text, false),
            solor::clipboard::ClipboardText::Styled(fragment) => {
                let state = cx.read(cfg.state)?;
                let normalized = sanitize_for_mode(fragment.text(), cfg.multiline);
                if normalized.is_empty() {
                    return Ok(());
                }
                let text =
                    clamp_insertion(state.text(), state.selection(), &normalized, cfg.max_length);
                let fragment = super::paste::fit(fragment, text, cfg.multiline)?;
                apply_committed_edit(cx, &cfg, false, |s| s.commit_styled(&fragment))
            }
        }
    })
}

fn handle_key_down(
    event: &KeyEvent,
    cx: &mut KeyDownContext<'_>,
    cfg: &KeyHandlerConfig,
) -> Result<()> {
    if cfg.disabled_prop.read_in(cx)? {
        return Ok(());
    }
    if cx.read(cfg.state)?.preedit().is_some() {
        return Ok(());
    }
    let read_only = cfg.read_only_prop.read_in(cx)?;
    let is_masked = cx.read(cfg.state)?.is_masked();
    let mods = event.modifiers;

    let secondary_shortcut = mods.is_secondary_shortcut();
    let word_jump = mods.is_word_modifier();
    let line_jump = mods.is_line_modifier();

    if secondary_shortcut
        && !matches!(
            event.key,
            Key::ArrowLeft
                | Key::ArrowRight
                | Key::ArrowUp
                | Key::ArrowDown
                | Key::Backspace
                | Key::Delete
        )
    {
        let normalized_key = match &event.key {
            Key::Character(ch) => Key::Character(ch.to_ascii_lowercase()),
            other => other.clone(),
        };
        match normalized_key {
            Key::Character('a') if !mods.shift => {
                cfg.preferred_x.set(None);
                cx.update_in_place(cfg.state, TextInputState::select_all)?;
            }
            Key::Character(ch @ ('c' | 'x')) if !mods.shift => {
                if !is_masked {
                    let selected = cx.read(cfg.state)?.selected_styled_text();
                    if !selected.text().is_empty() {
                        let write = if selected.runs().is_some() {
                            cx.clipboard().write_styled(selected.clone())
                        } else {
                            cx.clipboard().write_text_async(selected.text())
                        };
                        if ch == 'x' && !read_only {
                            let cfg = cfg.clone();
                            let state = cx.read(cfg.state)?;
                            let selection = state.selection();
                            let revision = state.text_revision();
                            cx.after_clipboard_write(write, move |cx| {
                                let state = cx.read(cfg.state)?;
                                if state.text_revision() == revision
                                    && state.selection() == selection
                                    && state.preedit().is_none()
                                    && !state.is_masked()
                                    && state.selected_styled_text() == selected
                                    && !*cx.read(cfg.edit_blocked)?
                                {
                                    cfg.preferred_x.set(None);
                                    apply_committed_edit(cx, &cfg, false, |s| s.commit(""))?;
                                }
                                Ok(())
                            })?;
                        } else {
                            cx.spawn(move |_| write);
                        }
                    }
                }
            }
            Key::Character('v') if !mods.shift => {
                if !read_only {
                    cfg.preferred_x.set(None);
                    handle_paste(cx, cfg)?;
                }
            }
            Key::Character(ch @ ('z' | 'y')) if !mods.shift || ch == 'z' => {
                if !read_only {
                    cfg.preferred_x.set(None);
                    let changed = cx.update_in_place(cfg.state, |s| {
                        let before = s.text_revision();
                        if mods.shift || ch == 'y' {
                            s.redo();
                        } else {
                            s.undo();
                        }
                        before != s.text_revision()
                    })?;
                    if changed && let Some(cb) = &cfg.on_change {
                        let value = cx.read(cfg.state)?.text().to_owned();
                        cb(&value, cx)?;
                    }
                }
            }
            Key::Named(NamedKey::Enter) if cfg.multiline => {
                if let Some(cb) = &cfg.on_submit {
                    let current = cx.read(cfg.state)?.text().to_owned();
                    cb(&current, cx)?;
                }
            }
            Key::Named(NamedKey::Home) => {
                cfg.preferred_x.set(None);
                cx.update_in_place(cfg.state, |s| {
                    if mods.shift {
                        s.extend_selection(CaretMove::Start);
                    } else {
                        s.move_caret(CaretMove::Start);
                    }
                })?;
            }
            Key::Named(NamedKey::End) => {
                cfg.preferred_x.set(None);
                cx.update_in_place(cfg.state, |s| {
                    if mods.shift {
                        s.extend_selection(CaretMove::End);
                    } else {
                        s.move_caret(CaretMove::End);
                    }
                })?;
            }
            _ => return Ok(()),
        }
        cx.prevent_default();
        return Ok(());
    }

    match &event.key {
        Key::Character(ch) if !mods.control && !mods.meta && !mods.alt && !ch.is_control() => {
            if !read_only {
                cfg.preferred_x.set(None);
                let mut buf = [0; 4];
                insert_text(cx, cfg, ch.encode_utf8(&mut buf), true)?;
            }
        }
        Key::Text(value)
            if !mods.control && !mods.meta && !mods.alt && !value.chars().any(char::is_control) =>
        {
            if !read_only {
                cfg.preferred_x.set(None);
                insert_text(cx, cfg, value, true)?;
            }
        }
        Key::Named(NamedKey::Enter) if !mods.control && !mods.meta && !mods.alt => {
            if cfg.multiline {
                if !read_only {
                    cfg.preferred_x.set(None);
                    insert_text(cx, cfg, "\n", false)?;
                }
            } else if let Some(cb) = &cfg.on_submit {
                let current = cx.read(cfg.state)?.text().to_owned();
                cb(&current, cx)?;
            } else {
                return Ok(());
            }
        }
        Key::Named(NamedKey::ArrowUp) if line_jump => {
            cfg.preferred_x.set(None);
            cx.update_in_place(cfg.state, |s| {
                if mods.shift {
                    s.extend_selection(CaretMove::Start);
                } else {
                    s.move_caret(CaretMove::Start);
                }
            })?;
        }
        Key::Named(NamedKey::ArrowDown) if line_jump => {
            cfg.preferred_x.set(None);
            cx.update_in_place(cfg.state, |s| {
                if mods.shift {
                    s.extend_selection(CaretMove::End);
                } else {
                    s.move_caret(CaretMove::End);
                }
            })?;
        }
        Key::Named(NamedKey::ArrowUp)
            if cfg.multiline && !mods.control && !mods.meta && !mods.alt =>
        {
            let prev = cfg.preferred_x.get();
            if let Some(next_x) = cx.move_caret_vertical(cfg.state, -1, mods.shift, prev)? {
                cfg.preferred_x.set(Some(next_x));
            } else {
                cx.update_in_place(cfg.state, |s| {
                    if mods.shift {
                        s.extend_selection(CaretMove::Start);
                    } else {
                        s.move_caret(CaretMove::Start);
                    }
                })?;
            }
        }
        Key::Named(NamedKey::ArrowDown)
            if cfg.multiline && !mods.control && !mods.meta && !mods.alt =>
        {
            let prev = cfg.preferred_x.get();
            if let Some(next_x) = cx.move_caret_vertical(cfg.state, 1, mods.shift, prev)? {
                cfg.preferred_x.set(Some(next_x));
            } else {
                cx.update_in_place(cfg.state, |s| {
                    if mods.shift {
                        s.extend_selection(CaretMove::End);
                    } else {
                        s.move_caret(CaretMove::End);
                    }
                })?;
            }
        }
        &Key::ArrowLeft | &Key::ArrowRight
            if line_jump || word_jump || (!mods.control && !mods.meta && !mods.alt) =>
        {
            cfg.preferred_x.set(None);
            let movement = match event.key {
                Key::ArrowLeft if line_jump => {
                    if cfg.multiline {
                        CaretMove::LineStart
                    } else {
                        CaretMove::Start
                    }
                }
                Key::ArrowRight if line_jump => {
                    if cfg.multiline {
                        CaretMove::LineEnd
                    } else {
                        CaretMove::End
                    }
                }
                Key::ArrowLeft if word_jump => CaretMove::PreviousWord,
                Key::ArrowRight if word_jump => CaretMove::NextWord,
                Key::ArrowLeft => CaretMove::Previous,
                _ => CaretMove::Next,
            };
            cx.update_in_place(cfg.state, |s| {
                if mods.shift {
                    s.extend_selection(movement);
                } else {
                    s.move_caret(movement);
                }
            })?;
        }
        &Key::Home | &Key::End if !mods.control && !mods.meta && !mods.alt => {
            cfg.preferred_x.set(None);
            let movement = match event.key {
                Key::Home => {
                    if cfg.multiline {
                        CaretMove::LineStart
                    } else {
                        CaretMove::Start
                    }
                }
                _ => {
                    if cfg.multiline {
                        CaretMove::LineEnd
                    } else {
                        CaretMove::End
                    }
                }
            };
            cx.update_in_place(cfg.state, |s| {
                if mods.shift {
                    s.extend_selection(movement);
                } else {
                    s.move_caret(movement);
                }
            })?;
        }
        &Key::Backspace if line_jump || word_jump || (!mods.control && !mods.meta && !mods.alt) => {
            if !read_only {
                cfg.preferred_x.set(None);
                apply_committed_edit(cx, cfg, !word_jump && !line_jump, |s| {
                    if s.selection().range().is_empty() {
                        if line_jump {
                            s.extend_selection(if cfg.multiline {
                                CaretMove::LineStart
                            } else {
                                CaretMove::Start
                            });
                        } else if word_jump {
                            s.extend_selection(CaretMove::PreviousWord);
                        }
                    }
                    s.backspace();
                })?;
            }
        }
        &Key::Delete if line_jump || word_jump || (!mods.control && !mods.meta && !mods.alt) => {
            if !read_only {
                cfg.preferred_x.set(None);
                apply_committed_edit(cx, cfg, !word_jump && !line_jump, |s| {
                    if s.selection().range().is_empty() {
                        if line_jump {
                            s.extend_selection(if cfg.multiline {
                                CaretMove::LineEnd
                            } else {
                                CaretMove::End
                            });
                        } else if word_jump {
                            s.extend_selection(CaretMove::NextWord);
                        }
                    }
                    s.delete_forward();
                })?;
            }
        }
        _ => return Ok(()),
    }

    cx.prevent_default();
    Ok(())
}

fn clear_input_state(
    cx: &mut Context<'_>,
    state: Signal<TextInputState>,
    preferred_x: &Rc<Cell<Option<f32>>>,
    on_change: &Option<ChangeCallback>,
    focus_handle: FocusHandle,
) -> Result<()> {
    preferred_x.set(None);
    if !cx.read(state)?.text().is_empty() {
        cx.update_in_place(state, |s| {
            s.edit_transaction(|s| {
                s.select_all();
                s.commit("");
            })
        })?;
        if let Some(cb) = on_change {
            cb("", cx)?;
        }
    }
    cx.focus(focus_handle)
}

/// Customizable single-line text or password input widget (`"input"` recipe).
pub struct TextInput {
    state: Signal<TextInputState>,
    recipe: &'static str,
    mode: TextInputMode,
    floating_label: Option<Property<SharedString>>,
    placeholder: Property<SharedString>,
    accessible_label: Option<Property<SharedString>>,
    disabled: Property<bool>,
    read_only: Property<bool>,
    invalid: Property<bool>,
    max_length: Option<usize>,
    clearable: bool,
    password_toggle: bool,
    password_ime: bool,
    mask_char: Option<char>,
    purpose: TextInputPurpose,
    submit_action: Option<TextInputAction>,
    auto_focus: bool,
    focus_handle: Option<FocusHandle>,
    on_change: Option<ChangeCallback>,
    on_submit: Option<SubmitCallback>,
    on_focus: Option<PressCallback>,
    on_blur: Option<PressCallback>,
    icons: WidgetIcons,
    leading: Vec<InputAdornment>,
    trailing: Vec<InputAdornment>,
    full_width: bool,
    variant: Option<String>,
    size: Option<ControlSize>,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    transition_duration: Duration,
}

/// Customizable multiline text editor with optional drag-resize handle (`"textarea"` recipe).
pub struct TextArea {
    state: Signal<TextInputState>,
    rows: usize,
    resize: TextAreaResize,
    resize_limits: ResizeLimits,
    placeholder: Property<SharedString>,
    accessible_label: Option<Property<SharedString>>,
    disabled: Property<bool>,
    read_only: Property<bool>,
    invalid: Property<bool>,
    max_length: Option<usize>,
    clearable: bool,
    purpose: TextInputPurpose,
    submit_action: Option<TextInputAction>,
    auto_focus: bool,
    focus_handle: Option<FocusHandle>,
    on_change: Option<ChangeCallback>,
    on_submit: Option<SubmitCallback>,
    on_focus: Option<PressCallback>,
    on_blur: Option<PressCallback>,
    icons: WidgetIcons,
    leading: Vec<InputAdornment>,
    trailing: Vec<InputAdornment>,
    scrollbar_auto_hide: bool,
    full_width: bool,
    variant: Option<String>,
    size: Option<ControlSize>,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    transition_duration: Duration,
}

macro_rules! impl_common_input_methods {
    ($ty:ty) => {
        impl $ty {
            /// Sets placeholder text displayed when the field is empty and not composing.
            pub fn placeholder(mut self, text: impl Into<Property<SharedString>>) -> Self {
                self.placeholder = text.into();
                self
            }

            /// Sets the semantic accessible label announced by assistive technology.
            pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
                self.accessible_label = Some(label.into());
                self
            }

            /// Controls whether the input ignores user editing, focus, and pointer actions.
            pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
                self.disabled = disabled.into();
                self
            }

            /// Controls whether the input allows focus, selection, and copy while blocking edits.
            pub fn read_only(mut self, read_only: impl Into<Property<bool>>) -> Self {
                self.read_only = read_only.into();
                self
            }

            /// Toggles the `"invalid"` recipe variant reactively.
            pub fn invalid(mut self, invalid: impl Into<Property<bool>>) -> Self {
                self.invalid = invalid.into();
                self
            }

            /// Limits accepted text length in Unicode scalar characters.
            pub fn max_length(mut self, limit: usize) -> Self {
                self.max_length = Some(limit);
                self
            }

            /// Shows a trailing clear button when the field is non-empty and editable.
            pub fn clearable(mut self, clearable: bool) -> Self {
                self.clearable = clearable;
                self
            }

            /// Sets the software keyboard / platform input purpose hint.
            pub fn purpose(mut self, purpose: TextInputPurpose) -> Self {
                self.purpose = purpose;
                self
            }

            /// Associates a platform software-keyboard action (e.g. `Search`, `Send`, `Done`).
            pub fn submit_action(mut self, action: TextInputAction) -> Self {
                self.submit_action = Some(action);
                self
            }

            /// Requests initial focus when its enclosing view or modal overlay mounts.
            pub fn auto_focus(mut self, enabled: bool) -> Self {
                self.auto_focus = enabled;
                self
            }

            /// Reuses an application-managed [`FocusHandle`].
            pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
                self.focus_handle = Some(handle);
                self
            }

            /// Registers a callback invoked whenever user interaction mutates the buffer text.
            pub fn on_change(
                mut self,
                handler: impl Fn(&str, &mut Context<'_>) -> Result<()> + 'static,
            ) -> Self {
                self.on_change = Some(Rc::new(handler));
                self
            }

            /// Registers a callback on `Enter` ([`TextInput`]) or `Ctrl/Cmd+Enter` ([`TextArea`]).
            pub fn on_submit(
                mut self,
                handler: impl Fn(&str, &mut Context<'_>) -> Result<()> + 'static,
            ) -> Self {
                self.on_submit = Some(Rc::new(handler));
                self
            }

            /// Registers a callback invoked when the editable field receives keyboard focus.
            pub fn on_focus(
                mut self,
                handler: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
            ) -> Self {
                self.on_focus = Some(Rc::new(handler));
                self
            }

            /// Registers a callback invoked when the editable field loses keyboard focus.
            pub fn on_blur(
                mut self,
                handler: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
            ) -> Self {
                self.on_blur = Some(Rc::new(handler));
                self
            }

            /// Merges widget-level [`WidgetIcons`] overrides onto this field.
            pub fn icons(mut self, icons: WidgetIcons) -> Self {
                self.icons = self.icons.merge(&icons);
                self
            }

            /// Overrides the built-in clear button icon for this field.
            pub fn clear_icon(mut self, icon: impl Into<IconSource>) -> Self {
                self.icons.set(BuiltinIcon::Clear, icon);
                self
            }

            /// Inserts a configurable prefix icon before the editable region.
            pub fn prefix_icon(mut self, icon: impl Into<IconSource>) -> Self {
                self.leading.push(InputAdornment::Icon {
                    icon: icon.into(),
                    size: None,
                });
                self
            }

            /// Inserts a configurable suffix icon after the editable region.
            pub fn suffix_icon(mut self, icon: impl Into<IconSource>) -> Self {
                self.trailing.push(InputAdornment::Icon {
                    icon: icon.into(),
                    size: None,
                });
                self
            }

            /// Inserts a clickable prefix icon button before the editable region.
            pub fn prefix_action(
                mut self,
                icon: impl Into<IconSource>,
                label: impl Into<Property<SharedString>>,
                on_click: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
            ) -> Self {
                self.leading.push(InputAdornment::Action {
                    icon: icon.into(),
                    label: label.into(),
                    on_click: Rc::new(on_click),
                });
                self
            }

            /// Inserts a clickable suffix icon button after the editable region.
            pub fn suffix_action(
                mut self,
                icon: impl Into<IconSource>,
                label: impl Into<Property<SharedString>>,
                on_click: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
            ) -> Self {
                self.trailing.push(InputAdornment::Action {
                    icon: icon.into(),
                    label: label.into(),
                    on_click: Rc::new(on_click),
                });
                self
            }

            /// Appends a custom leading element before the editable region.
            pub fn leading(
                mut self,
                slot: impl Fn(&mut Context<'_>) -> AnyElement + 'static,
            ) -> Self {
                self.leading.push(InputAdornment::Slot(Rc::new(slot)));
                self
            }

            /// Appends a custom trailing element after the editable region.
            pub fn trailing(
                mut self,
                slot: impl Fn(&mut Context<'_>) -> AnyElement + 'static,
            ) -> Self {
                self.trailing.push(InputAdornment::Slot(Rc::new(slot)));
                self
            }

            /// Expands the input width to fill its parent container (`100%`).
            pub fn full_width(mut self, full_width: bool) -> Self {
                self.full_width = full_width;
                self
            }

            /// Selects a named recipe variant (for example `"invalid"`).
            pub fn variant(mut self, variant: impl Into<String>) -> Self {
                self.variant = Some(variant.into());
                self
            }

            /// Applies a [`ControlSize`] density layer (`Sm`, `Md`, or `Lg`).
            pub fn size(mut self, size: ControlSize) -> Self {
                self.size = Some(size);
                self
            }

            /// Sets the property transition duration (`Duration::ZERO` disables transitions).
            pub fn transition_duration(mut self, duration: Duration) -> Self {
                self.transition_duration = duration;
                self
            }

            /// Pushes an instance-level [`ThemeScope`] override (repeatable; later scopes take precedence).
            pub fn scope(mut self, scope: ThemeScope) -> Self {
                self.scopes.push(scope);
                self
            }

            /// Overrides the [`ThemeRuntime`] instead of reading the nearest ancestor [`crate::provide_theme`].
            pub fn theme(mut self, runtime: ThemeRuntime) -> Self {
                self.theme = Some(runtime);
                self
            }

            /// Attaches a live reactive [`StylePatch`] signal layered above static instance overrides.
            pub fn dynamic_style(mut self, patch: Signal<StylePatch>) -> Self {
                self.dynamic_style = Some(patch);
                self
            }
        }

        impl WidgetStyled for $ty {
            type Part = InputPart;

            fn style_mut(&mut self) -> &mut StylePatch {
                &mut self.style
            }
        }
    };
}

impl_common_input_methods!(TextInput);
impl_common_input_methods!(TextArea);

impl TextInput {
    /// Creates a single-line plain text input bound to `state`.
    pub fn new(state: Signal<TextInputState>) -> Self {
        Self {
            state,
            recipe: "input",
            mode: TextInputMode::Text,
            floating_label: None,
            placeholder: Property::from(SharedString::from_static("")),
            accessible_label: None,
            disabled: Property::from(false),
            read_only: Property::from(false),
            invalid: Property::from(false),
            max_length: None,
            clearable: false,
            password_toggle: false,
            password_ime: false,
            mask_char: None,
            purpose: TextInputPurpose::Text,
            submit_action: None,
            auto_focus: false,
            focus_handle: None,
            on_change: None,
            on_submit: None,
            on_focus: None,
            on_blur: None,
            icons: WidgetIcons::default(),
            leading: Vec::new(),
            trailing: Vec::new(),
            full_width: false,
            variant: None,
            size: None,
            style: StylePatch::default(),
            dynamic_style: None,
            scopes: Vec::new(),
            theme: None,
            transition_duration: Duration::from_millis(140),
        }
    }

    /// Sets an optional floating label that rests inside the field and floats upward on focus or input.
    pub fn label(mut self, text: impl Into<Property<SharedString>>) -> Self {
        self.floating_label = Some(text.into());
        self
    }

    /// Creates a masked single-line password input with reveal toggle enabled by default.
    pub fn password(state: Signal<TextInputState>) -> Self {
        Self::new(state)
            .mode(TextInputMode::Password)
            .password_toggle(true)
    }

    /// Switches between [`TextInputMode::Text`] and [`TextInputMode::Password`].
    pub fn mode(mut self, mode: TextInputMode) -> Self {
        self.mode = mode;
        self
    }

    /// Controls whether [`TextInputMode::Password`] renders the visibility toggle button.
    pub fn password_toggle(mut self, enabled: bool) -> Self {
        self.password_toggle = enabled;
        self
    }

    /// Allows IME composition even while a password field is masked (disabled by default).
    pub fn password_ime(mut self, enabled: bool) -> Self {
        self.password_ime = enabled;
        self
    }

    /// Sets the custom character displayed per grapheme when masked (default `'•'`).
    pub fn mask_char(mut self, ch: char) -> Self {
        self.mask_char = Some(ch);
        self
    }

    /// Overrides the icon shown when password text is masked (click to show).
    pub fn show_password_icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icons.set(BuiltinIcon::Eye, icon);
        self
    }

    /// Overrides the icon shown when password text is revealed (click to hide).
    pub fn hide_password_icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icons.set(BuiltinIcon::EyeOff, icon);
        self
    }

    /// Overrides both password reveal/hide icons for this field.
    pub fn password_icons(
        mut self,
        show: impl Into<IconSource>,
        hide: impl Into<IconSource>,
    ) -> Self {
        self.icons.set(BuiltinIcon::Eye, show);
        self.icons.set(BuiltinIcon::EyeOff, hide);
        self
    }

    /// Inserts a prefix icon before the editable region (alias for [`Self::prefix_icon`]).
    pub fn icon(self, icon: impl Into<IconSource>) -> Self {
        self.prefix_icon(icon)
    }

    /// Inserts the configured search icon (`WidgetIcons::search` or built-in default) in the prefix slot.
    pub fn search_icon(mut self) -> Self {
        self.leading.push(InputAdornment::SearchIcon { size: None });
        self
    }

    /// Inserts the configured search icon at an explicit size in the prefix slot.
    pub(crate) fn search_icon_sized(mut self, size: Pixels) -> Self {
        self.leading
            .push(InputAdornment::SearchIcon { size: Some(size) });
        self
    }

    /// Resolves visuals from `recipe` instead of `"input"`.
    ///
    /// The recipe must only declare parts supported by single-line inputs.
    pub(crate) fn recipe(mut self, recipe: &'static str) -> Self {
        self.recipe = recipe;
        self
    }

    /// Validates this input's scopes, instance style patch, and optional variant against `context`.
    pub fn validate(
        &self,
        context: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> Result<(), StyleError> {
        let mut scoped = context.clone();
        for scope in &self.scopes {
            scoped = scoped.scoped(scope)?;
        }
        self.style.validate(
            &scoped,
            &[
                "placeholder",
                "caret",
                "selection",
                "action_button",
                "indicator",
            ],
        )?;
        if let Some(variant) = self.variant.as_deref() {
            let recipe = styles.recipe(self.recipe)?;
            if !recipe.variants.contains_key(variant) {
                return Err(StyleError::new(
                    format!("variants.{variant}"),
                    "unknown variant",
                ));
            }
        }
        Ok(())
    }
}

impl TextArea {
    /// Creates a multiline text editor with `rows = 4` and vertical drag resizing enabled.
    pub fn new(state: Signal<TextInputState>) -> Self {
        Self {
            state,
            rows: 4,
            resize: TextAreaResize::Vertical,
            resize_limits: ResizeLimits::default(),
            placeholder: Property::from(SharedString::from_static("")),
            accessible_label: None,
            disabled: Property::from(false),
            read_only: Property::from(false),
            invalid: Property::from(false),
            max_length: None,
            clearable: false,
            purpose: TextInputPurpose::Text,
            submit_action: None,
            auto_focus: false,
            focus_handle: None,
            on_change: None,
            on_submit: None,
            on_focus: None,
            on_blur: None,
            icons: WidgetIcons::default(),
            leading: Vec::new(),
            trailing: Vec::new(),
            scrollbar_auto_hide: false,
            full_width: false,
            variant: None,
            size: None,
            style: StylePatch::default(),
            dynamic_style: None,
            scopes: Vec::new(),
            theme: None,
            transition_duration: Duration::from_millis(140),
        }
    }

    /// Sets the initial visible row count (clamped to at least 1).
    pub fn rows(mut self, rows: usize) -> Self {
        self.rows = rows.max(1);
        self
    }

    /// Sets the allowed drag-resize axes for the bottom-right handle.
    pub fn resize(mut self, resize: TextAreaResize) -> Self {
        self.resize = resize;
        self
    }

    /// Convenience toggle enabling [`TextAreaResize::Vertical`] (`true`) or [`TextAreaResize::Disabled`] (`false`).
    pub fn resizable(self, resizable: bool) -> Self {
        self.resize(if resizable {
            TextAreaResize::Vertical
        } else {
            TextAreaResize::Disabled
        })
    }

    /// Sets minimum and maximum outer dimensions enforced during drag resizing.
    pub fn resize_limits(mut self, min: Size, max: Size) -> Self {
        self.resize_limits = ResizeLimits::new(min, max);
        self
    }

    /// Overrides the bottom-right drag resize handle icon for this text area.
    pub fn resize_handle_icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icons.set(BuiltinIcon::ResizeGrip, icon);
        self
    }

    /// Controls whether the vertical scrollbar hides automatically until hovered or dragged.
    pub fn scrollbar_auto_hide(mut self, auto_hide: bool) -> Self {
        self.scrollbar_auto_hide = auto_hide;
        self
    }

    /// Validates this text area's scopes, instance style patch, and optional variant against `context`.
    pub fn validate(
        &self,
        context: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> Result<(), StyleError> {
        let mut scoped = context.clone();
        for scope in &self.scopes {
            scoped = scoped.scoped(scope)?;
        }
        self.style.validate(
            &scoped,
            &[
                "placeholder",
                "caret",
                "selection",
                "action_button",
                "resize_handle",
                "scrollbar",
                "indicator",
            ],
        )?;
        if let Some(variant) = self.variant.as_deref() {
            let recipe = styles.recipe("textarea")?;
            if !recipe.variants.contains_key(variant) {
                return Err(StyleError::new(
                    format!("variants.{variant}"),
                    "unknown variant",
                ));
            }
        }
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
fn action_button_element(
    visual: Signal<InputVisual>,
    label: Property<SharedString>,
    disabled_prop: Property<bool>,
    on_press: PressCallback,
    cx: &mut Context<'_>,
    render_icon: impl FnOnce(&IconContext, &mut Context<'_>) -> AnyElement,
) -> AnyElement {
    let hovered = cx.signal(false);
    let btn_bg = cx
        .derived(move |r| {
            let v = r.read(visual)?;
            let is_hovered = *r.read(hovered)?;
            Ok(if is_hovered {
                v.action_hover_bg
            } else {
                Rgba::new(0, 0, 0, 0)
            })
        })
        .expect("action bg");
    let btn_fg = cx
        .derived(move |r| {
            let v = r.read(visual)?;
            let is_hovered = *r.read(hovered)?;
            Ok(if is_hovered {
                v.action_hover_fg
            } else {
                v.action_fg
            })
        })
        .expect("action fg");
    let icon_cx = IconContext {
        size: Property::from(Length::from(px(13.0))),
        color: btn_fg,
    };
    let icon_element = render_icon(&icon_cx, cx);

    div()
        .flex()
        .flex_shrink(0.0)
        .items_center()
        .justify_center()
        .w(px(22.0))
        .h(px(22.0))
        .rounded(Property::from_signal(visual, |v| {
            AbsoluteLength::from(v.action_radius)
        }))
        .bg(Property::from_signal(btn_bg, |c| {
            Background::Fixed(Fill::Solid(*c))
        }))
        .cursor_pointer()
        .role(Role::Button)
        .label(label)
        .disabled(disabled_prop.clone())
        .tab_stop(disabled_prop.map(|d| !d))
        .pressable(Pressable::new(move |cx| on_press(cx)))
        .on_hover(move |entered, cx| cx.set(hovered, entered))
        .child(icon_element)
        .into_element()
}

fn render_input_adornment(
    adornment: InputAdornment,
    visual: Signal<InputVisual>,
    adornment_fg: Signal<Rgba>,
    disabled_prop: &Property<bool>,
    resolved_icons: &WidgetIcons,
    cx: &mut Context<'_>,
) -> AnyElement {
    match adornment {
        InputAdornment::Slot(slot) => slot(cx),
        InputAdornment::Icon { icon, size } => {
            let icon_cx = IconContext {
                size: Property::from(Length::from(size.unwrap_or(px(14.0)))),
                color: adornment_fg,
            };
            icon.render(&icon_cx, cx)
        }
        InputAdornment::SearchIcon { size } => {
            let icon_cx = IconContext {
                size: Property::from(Length::from(size.unwrap_or(px(14.0)))),
                color: adornment_fg,
            };
            resolved_icons
                .resolve(BuiltinIcon::Search)
                .render(&icon_cx, cx)
        }
        InputAdornment::Action {
            icon,
            label,
            on_click,
        } => action_button_element(
            visual,
            label,
            disabled_prop.clone(),
            on_click,
            cx,
            |icon_cx, cx| icon.render(icon_cx, cx),
        ),
    }
}

impl Render for TextInput {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let hovered = cx.signal(false);
        let focused = cx.signal(false);
        let focus_visible = cx.signal(false);
        let revealed = cx.signal(false);
        let preferred_x = Rc::new(Cell::new(None));
        let focus_handle = self.focus_handle.unwrap_or_default();

        let is_password = self.mode == TextInputMode::Password;
        let mask_char = self.mask_char;
        let _ = cx.update_in_place(self.state, |s| {
            s.set_history_enabled(true);
            if is_password && let Some(ch) = mask_char {
                s.set_mask_char(Some(ch));
            }
            s.set_masked(is_password);
        });

        let spec = VisualSpec {
            recipe_name: self.recipe,
            multiline: false,
            rows: 1,
            ancestor_scopes,
            instance_scopes: self.scopes,
            variant: self.variant,
            size: self.size,
            instance_patch: self.style,
            validation_cache: PatchValidationCache::default(),
            dynamic_patch: self.dynamic_style,
            disabled_prop: self.disabled.clone(),
            invalid_prop: self.invalid.clone(),
            hovered,
            focused,
            focus_visible,
            full_width: self.full_width,
            transition_duration: self.transition_duration,
        };

        let visual = cx
            .derived(move |r| compute_input_visual(r, runtime, &spec))
            .expect("input visual signal");

        let state_sig = self.state;
        let has_label = self.floating_label.is_some();
        let label_floated = cx
            .derived(move |r| {
                let s = r.read(state_sig)?;
                Ok(*r.read(focused)? || !s.text().is_empty() || s.preedit().is_some())
            })
            .expect("floating label state signal");
        let show_placeholder = cx
            .derived(move |r| {
                let s = r.read(state_sig)?;
                let empty = s.text().is_empty() && s.preedit().is_none();
                if has_label && r.read(visual)?.label_placement == LabelPlacement::Floating {
                    Ok(empty && *r.read(label_floated)?)
                } else {
                    Ok(empty)
                }
            })
            .expect("placeholder visibility signal");

        let disabled_for_clear = self.disabled.clone();
        let read_only_for_clear = self.read_only.clone();
        let show_clear = cx
            .derived(move |r| {
                let s = r.read(state_sig)?;
                let disabled = r.read_prop(&disabled_for_clear)?;
                let read_only = r.read_prop(&read_only_for_clear)?;
                Ok(self.clearable && !disabled && !read_only && !s.text().is_empty())
            })
            .expect("clear button visibility signal");

        let edit_blocked = cx
            .derived({
                let disabled_prop = self.disabled.clone();
                let read_only_prop = self.read_only.clone();
                move |r| Ok(r.read_prop(&disabled_prop)? || r.read_prop(&read_only_prop)?)
            })
            .expect("edit_blocked");

        let key_cfg = KeyHandlerConfig {
            state: state_sig,
            multiline: false,
            disabled_prop: self.disabled.clone(),
            read_only_prop: self.read_only.clone(),
            edit_blocked,
            max_length: self.max_length,
            preferred_x: Rc::clone(&preferred_x),
            on_change: self.on_change.clone(),
            on_submit: self.on_submit.clone(),
        };

        let initial_visual = cx.read(visual).expect("input visual").clone();
        let timing = if initial_visual.animations_enabled {
            Transition::new(self.transition_duration).ease_out()
        } else {
            Transition::new(Duration::ZERO)
        };

        let password_ime = self.password_ime;
        let ime_enabled = cx
            .derived(move |r| {
                Ok(!*r.read(edit_blocked)?
                    && (!is_password || password_ime || *r.read(revealed)?))
            })
            .expect("input ime_enabled");

        let mut editable_base = div()
            .relative()
            .flex()
            .flex_row()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .items_center()
            .overflow_hidden()
            .cursor(
                self.disabled
                    .clone()
                    .map(|d| if d { Cursor::NotAllowed } else { Cursor::Text }),
            )
            .role(if is_password {
                Role::PasswordInput
            } else {
                Role::TextInput
            })
            .read_only(self.read_only.clone())
            .disabled(self.disabled.clone())
            .tab_stop(self.disabled.clone().map(|d| !d))
            .track_focus(focus_handle);
        if has_label {
            editable_base = editable_base
                .pt(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(
                        if v.label_placement == LabelPlacement::Floating && !v.is_outlined {
                            px(14.0)
                        } else {
                            px(0.0)
                        },
                    )
                }))
                .pb(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(
                        if v.label_placement == LabelPlacement::Floating && !v.is_outlined {
                            px(2.0)
                        } else {
                            px(0.0)
                        },
                    )
                }));
        }

        let mut editable_bound = if is_password {
            editable_base.password_text_input(state_sig)
        } else {
            editable_base.text_input_with_purpose(state_sig, self.purpose)
        };
        if self.auto_focus {
            editable_bound = editable_bound.auto_focus();
        }

        let on_focus_cb = self.on_focus;
        let on_blur_cb = self.on_blur;
        let mut editable = editable_bound
            .key_context(key_context::TEXT_INPUT)
            .text_input_ime(ime_enabled)
            .on_focus(move |cx| {
                cx.set(focused, true)?;
                if let Some(cb) = &on_focus_cb {
                    cb(cx)?;
                }
                Ok(())
            })
            .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
            .on_blur(move |cx| {
                let _ = cx.set(focused, false);
                cx.set(focus_visible, false)?;
                if let Some(cb) = &on_blur_cb {
                    cb(cx)?;
                }
                Ok(())
            })
            .on_key_down(move |event, cx| handle_key_down(event, cx, &key_cfg))
            .child(
                text(state_sig)
                    .w_full()
                    .white_space(WhiteSpace::Pre)
                    .text_color(Property::from_signal(visual, |v| v.fg))
                    .text_size(Property::from_signal(visual, |v| {
                        AbsoluteLength::from(v.font_size)
                    }))
                    .font_weight(Property::from_signal(visual, |v| v.font_weight))
                    .selection_color(Property::from_signal(visual, |v| v.selection_bg))
                    .caret_color(Property::from_signal(visual, |v| v.caret_fg))
                    .caret_width(Property::from_signal(visual, |v| {
                        AbsoluteLength::from(v.caret_width)
                    })),
            )
            .child_when(show_placeholder, {
                let placeholder = self.placeholder;
                move || {
                    let mut ph = div()
                        .absolute()
                        .inset(px(0.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .overflow_hidden()
                        .pointer_events(PointerEvents::None);
                    if has_label {
                        ph = ph
                            .pt(Property::from_signal(visual, |v| {
                                AbsoluteLength::from(
                                    if v.label_placement == LabelPlacement::Floating
                                        && !v.is_outlined
                                    {
                                        px(14.0)
                                    } else {
                                        px(0.0)
                                    },
                                )
                            }))
                            .pb(Property::from_signal(visual, |v| {
                                AbsoluteLength::from(
                                    if v.label_placement == LabelPlacement::Floating
                                        && !v.is_outlined
                                    {
                                        px(2.0)
                                    } else {
                                        px(0.0)
                                    },
                                )
                            }));
                    }
                    ph.child(
                        text(placeholder.clone())
                            .whitespace_nowrap()
                            .text_color(Property::from_signal(visual, |v| v.placeholder_fg))
                            .text_size(Property::from_signal(visual, |v| {
                                AbsoluteLength::from(v.font_size)
                            }))
                            .font_weight(Property::from_signal(visual, |v| v.font_weight)),
                    )
                }
            });

        if let Some(a11y) = self.accessible_label {
            editable = editable.label(a11y);
        } else if let Some(ref lbl) = self.floating_label {
            editable = editable.label(lbl.clone());
        }
        if let Some(action) = self.submit_action {
            let on_submit = self.on_submit.clone();
            editable = editable.on_text_input_action(action, move |cx| {
                if let Some(cb) = &on_submit {
                    let current = cx.read(state_sig)?.text().to_owned();
                    cb(&current, cx)?;
                }
                Ok(())
            });
        }

        let mut frame = div()
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .when(!self.full_width, |d| d.flex_shrink(0.0))
            .w(Property::from_signal(visual, |v| v.width))
            .h(Property::from_signal(visual, |v| v.height))
            .min_w(Property::from_signal(visual, |v| v.min_width))
            .min_h(Property::from_signal(visual, |v| v.min_height))
            .pt(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.padding_top)
            }))
            .pr(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.padding_right)
            }))
            .pb(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.padding_bottom)
            }))
            .pl(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.padding_left)
            }))
            .gap(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.gap)
            }))
            .rounded_tl(Property::from_signal(visual, |v| v.radius))
            .rounded_tr(Property::from_signal(visual, |v| v.radius))
            .rounded_bl(Property::from_signal(visual, |v| v.bottom_radius))
            .rounded_br(Property::from_signal(visual, |v| v.bottom_radius))
            .bg(Property::from_signal(visual, |v| {
                Background::Fixed(v.bg.clone())
            }))
            .border(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.border_width)
            }))
            .border_style(Property::from_signal(visual, |v| v.border_style))
            .border_fill(Property::from_signal(visual, |v| v.border_fill.clone()))
            .opacity(Property::from_signal(visual, |v| v.opacity))
            .outline_style(Property::from_signal(visual, |v| v.outline_style))
            .outline_width(Property::from_signal(visual, |v| v.outline_width))
            .outline_offset(Property::from_signal(visual, |v| v.outline_offset))
            .outline_color(Property::from_signal(visual, |v| v.outline_color))
            .transition(
                [
                    TransitionProperty::BackgroundColor,
                    TransitionProperty::BorderColor,
                    TransitionProperty::BorderWidth,
                    TransitionProperty::Opacity,
                    TransitionProperty::OutlineColor,
                ],
                timing,
            )
            .on_hover(move |entered, cx| cx.set(hovered, entered))
            .on_pointer_down({
                let disabled_prop = self.disabled.clone();
                let preferred_x = Rc::clone(&preferred_x);
                move |_, cx| {
                    preferred_x.set(None);
                    if !disabled_prop.read_in(cx)? {
                        cx.focus(focus_handle)?;
                    }
                    Ok(())
                }
            });

        let resolved_icons = resolve_icons(cx, &self.icons);
        let adornment_fg = (!self.leading.is_empty() || !self.trailing.is_empty()).then(|| {
            cx.derived(move |r| Ok(r.read(visual)?.action_fg))
                .expect("adornment fg")
        });

        if let Some(fg) = adornment_fg {
            for item in self.leading {
                frame = frame.child(render_input_adornment(
                    item,
                    visual,
                    fg,
                    &self.disabled,
                    &resolved_icons,
                    cx,
                ));
            }
        }
        frame = frame.child(editable);

        let clear_icon = resolved_icons.resolve(BuiltinIcon::Clear);
        let clear_btn: Rc<dyn Fn(&mut Context<'_>) -> AnyElement> = {
            let disabled_prop = self.disabled.clone();
            let preferred_x = Rc::clone(&preferred_x);
            let on_change = self.on_change.clone();
            Rc::new(move |cx: &mut Context<'_>| {
                let preferred_x = Rc::clone(&preferred_x);
                let on_change = on_change.clone();
                let clear_icon = clear_icon.clone();
                action_button_element(
                    visual,
                    Property::from(SharedString::from_static("Clear input")),
                    disabled_prop.clone(),
                    Rc::new(move |cx| {
                        clear_input_state(cx, state_sig, &preferred_x, &on_change, focus_handle)
                    }),
                    cx,
                    move |icon_cx, cx| clear_icon.render(icon_cx, cx),
                )
            })
        };

        frame = frame.child_when(show_clear, move || {
            let clear_btn = Rc::clone(&clear_btn);
            div()
                .flex()
                .items_center()
                .child(solor::component(move |cx| clear_btn(cx)))
        });

        if is_password && self.password_toggle {
            let label_prop = Property::from_signal(revealed, |rev| {
                if *rev {
                    SharedString::from_static("Hide password")
                } else {
                    SharedString::from_static("Show password")
                }
            });
            let disabled_prop = self.disabled.clone();
            let show_icon = resolved_icons.resolve(BuiltinIcon::Eye);
            let hide_icon = resolved_icons.resolve(BuiltinIcon::EyeOff);
            let hidden_when = cx
                .derived(move |r| Ok(!*r.read(revealed)?))
                .expect("password hidden signal");
            frame = frame.child(action_button_element(
                visual,
                label_prop,
                disabled_prop,
                Rc::new(move |cx| {
                    let next = !*cx.read(revealed)?;
                    cx.set(revealed, next)?;
                    cx.update_in_place(state_sig, |s| {
                        if !next && !password_ime {
                            s.cancel_preedit();
                        }
                        s.set_masked(!next);
                    })?;
                    cx.focus(focus_handle)
                }),
                cx,
                move |icon_cx, _| {
                    let show_cx = icon_cx.clone();
                    let hide_cx = icon_cx.clone();
                    div()
                        .w(px(13.0))
                        .h(px(13.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child_when(hidden_when, move || {
                            let show_icon = show_icon.clone();
                            let show_cx = show_cx.clone();
                            solor::component(move |cx| show_icon.render(&show_cx, cx))
                        })
                        .child_when(revealed, move || {
                            let hide_icon = hide_icon.clone();
                            let hide_cx = hide_cx.clone();
                            solor::component(move |cx| hide_icon.render(&hide_cx, cx))
                        })
                        .into_element()
                },
            ));
        }

        if let Some(fg) = adornment_fg {
            for item in self.trailing {
                frame = frame.child(render_input_adornment(
                    item,
                    visual,
                    fg,
                    &self.disabled,
                    &resolved_icons,
                    cx,
                ));
            }
        }

        if let Ok(has_indicator) =
            cx.derived(move |r| Ok(r.read(visual)?.indicator_height.get() > 0.0))
        {
            frame = frame.child_when(has_indicator, move || {
                div()
                    .absolute()
                    .left(px(0.0))
                    .right(px(0.0))
                    .bottom(px(0.0))
                    .h(Property::from_signal(visual, |v| {
                        Length::from(v.indicator_height)
                    }))
                    .bg(Property::from_signal(visual, |v| {
                        Background::Fixed(Fill::Solid(v.indicator_bg))
                    }))
                    .pointer_events(PointerEvents::None)
                    .transition(
                        [
                            TransitionProperty::BackgroundColor,
                            TransitionProperty::Height,
                        ],
                        timing,
                    )
            });
        }

        if let Some(field_label) = self.floating_label {
            let show_floating = cx
                .derived(move |r| Ok(r.read(visual)?.label_placement == LabelPlacement::Floating))
                .expect("show floating label");
            let show_outside = cx
                .derived(move |r| Ok(r.read(visual)?.label_placement == LabelPlacement::Outside))
                .expect("show outside label");
            let label_layout = cx
                .derived(move |r| {
                    let v = r.read(visual)?;
                    let floated = *r.read(label_floated)?;
                    let box_h = v.box_height.get();
                    let top_margin = if !floated {
                        ((box_h - v.line_height.get()) * 0.5).max(2.0)
                    } else if v.is_outlined {
                        -8.0
                    } else {
                        6.0
                    };
                    let left_offset = if floated && v.is_outlined {
                        (v.padding_left.get() - 4.0).max(4.0)
                    } else {
                        v.padding_left.get()
                    };
                    let pad_x = if floated && v.is_outlined { 4.0 } else { 0.0 };
                    let notch_bg = if floated && v.is_outlined {
                        v.label_notch_bg
                    } else {
                        Rgba::new(0, 0, 0, 0)
                    };
                    let font_size = if floated { px(12.0) } else { v.font_size };
                    let fg = if floated {
                        v.label_fg
                    } else {
                        v.placeholder_fg
                    };
                    Ok((
                        px(left_offset),
                        px(top_margin),
                        px(pad_x),
                        notch_bg,
                        font_size,
                        fg,
                    ))
                })
                .expect("floating label layout signal");

            let floating_text = field_label.clone();
            frame = frame.w_full().child_when(show_floating, move || {
                let floating_text = floating_text.clone();
                div()
                    .absolute()
                    .top(px(0.0))
                    .left(Property::from_signal(label_layout, |l| Length::from(l.0)))
                    .mt(Property::from_signal(label_layout, |l| {
                        AbsoluteLength::from(l.1)
                    }))
                    .px(Property::from_signal(label_layout, |l| {
                        AbsoluteLength::from(l.2)
                    }))
                    .bg(Property::from_signal(label_layout, |l| {
                        Background::Fixed(Fill::Solid(l.3))
                    }))
                    .rounded(px(2.0))
                    .pointer_events(PointerEvents::None)
                    .transition(
                        [
                            TransitionProperty::Margin,
                            TransitionProperty::Padding,
                            TransitionProperty::BackgroundColor,
                        ],
                        timing,
                    )
                    .child(
                        text(floating_text)
                            .whitespace_nowrap()
                            .text_size(Property::from_signal(label_layout, |l| {
                                AbsoluteLength::from(l.4)
                            }))
                            .text_color(Property::from_signal(label_layout, |l| l.5))
                            .transition([TransitionProperty::TextColor], timing),
                    )
            });

            return div()
                .flex()
                .flex_col()
                .items_stretch()
                .gap(px(5.0))
                .when(!self.full_width, |d| d.flex_shrink(0.0))
                .w(Property::from_signal(visual, |v| v.width))
                .min_w(Property::from_signal(visual, |v| v.min_width))
                .child_when(show_outside, move || {
                    text(field_label.clone())
                        .whitespace_nowrap()
                        .text_size(Property::from_signal(visual, |v| {
                            AbsoluteLength::from(v.label_font_size)
                        }))
                        .font_weight(Property::from_signal(visual, |v| v.label_font_weight))
                        .text_color(Property::from_signal(visual, |v| v.label_fg))
                })
                .child(frame);
        }

        frame
    }
}

impl Render for TextArea {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let hovered = cx.signal(false);
        let focused = cx.signal(false);
        let focus_visible = cx.signal(false);
        let resize_hovered = cx.signal(false);
        let resize_dragging = cx.signal(false);
        let preferred_x = Rc::new(Cell::new(None));
        let focus_handle = self.focus_handle.unwrap_or_default();

        let _ = cx.update_in_place(self.state, |s| {
            s.set_history_enabled(true);
            s.set_masked(false);
        });

        let spec = VisualSpec {
            recipe_name: "textarea",
            multiline: true,
            rows: self.rows,
            ancestor_scopes,
            instance_scopes: self.scopes,
            variant: self.variant,
            size: self.size,
            instance_patch: self.style,
            validation_cache: PatchValidationCache::default(),
            dynamic_patch: self.dynamic_style,
            disabled_prop: self.disabled.clone(),
            invalid_prop: self.invalid.clone(),
            hovered,
            focused,
            focus_visible,
            full_width: self.full_width,
            transition_duration: self.transition_duration,
        };

        let visual = cx
            .derived(move |r| compute_input_visual(r, runtime, &spec))
            .expect("textarea visual signal");

        let initial_visual = cx.read(visual).expect("textarea visual").clone();
        let initial_height = match initial_visual.height {
            Length::Absolute(AbsoluteLength::Pixels(h)) => h,
            _ => px(self.rows.max(1) as f32 * 22.0 + 18.0),
        };
        let mut initial_tracker = ResizeTracker::new(self.resize, self.resize_limits);
        initial_tracker.measured = Size {
            width: initial_visual.default_outer_width,
            height: initial_height,
        };
        let tracker = Rc::new(RefCell::new(initial_tracker));
        let resized_dims = cx.signal(ResizedSize::default());

        let state_sig = self.state;
        let show_placeholder = cx
            .derived(move |r| {
                let s = r.read(state_sig)?;
                Ok(s.text().is_empty() && s.preedit().is_none())
            })
            .expect("textarea placeholder visibility");

        let disabled_for_clear = self.disabled.clone();
        let read_only_for_clear = self.read_only.clone();
        let show_clear = cx
            .derived(move |r| {
                let s = r.read(state_sig)?;
                let disabled = r.read_prop(&disabled_for_clear)?;
                let read_only = r.read_prop(&read_only_for_clear)?;
                Ok(self.clearable && !disabled && !read_only && !s.text().is_empty())
            })
            .expect("textarea clear visibility");

        let resize_axes = self.resize;
        let disabled_for_resize = self.disabled.clone();
        let show_resize_handle = cx
            .derived(move |r| {
                let disabled = r.read_prop(&disabled_for_resize)?;
                Ok(resize_axes.is_enabled() && !disabled)
            })
            .expect("resize handle visibility");

        let effective_width = cx
            .derived(move |r| {
                let dims = *r.read(resized_dims)?;
                if let Some(w) = dims.width {
                    Ok(Length::from(w))
                } else {
                    Ok(r.read(visual)?.width)
                }
            })
            .expect("textarea width");

        let effective_height = cx
            .derived(move |r| {
                let dims = *r.read(resized_dims)?;
                if let Some(h) = dims.height {
                    Ok(Length::from(h))
                } else {
                    Ok(r.read(visual)?.height)
                }
            })
            .expect("textarea height");

        let edit_blocked = cx
            .derived({
                let disabled_prop = self.disabled.clone();
                let read_only_prop = self.read_only.clone();
                move |r| Ok(r.read_prop(&disabled_prop)? || r.read_prop(&read_only_prop)?)
            })
            .expect("edit_blocked");

        let key_cfg = KeyHandlerConfig {
            state: state_sig,
            multiline: true,
            disabled_prop: self.disabled.clone(),
            read_only_prop: self.read_only.clone(),
            edit_blocked,
            max_length: self.max_length,
            preferred_x: Rc::clone(&preferred_x),
            on_change: self.on_change.clone(),
            on_submit: self.on_submit.clone(),
        };

        let timing = if initial_visual.animations_enabled {
            Transition::new(self.transition_duration).ease_out()
        } else {
            Transition::new(Duration::ZERO)
        };

        let mut editable = div()
            .w_full()
            .min_h(percent(100.0))
            .cursor(
                self.disabled
                    .clone()
                    .map(|d| if d { Cursor::NotAllowed } else { Cursor::Text }),
            )
            .role(Role::TextInput)
            .read_only(self.read_only.clone())
            .disabled(self.disabled.clone())
            .tab_stop(self.disabled.clone().map(|d| !d))
            .track_focus(focus_handle);
        if self.auto_focus {
            editable = editable.auto_focus();
        }
        let on_focus_cb = self.on_focus;
        let on_blur_cb = self.on_blur;
        let mut editable = editable
            .key_context(key_context::TEXT_AREA)
            .multiline_text_input(state_sig)
            .text_input_ime(Property::from_signal(edit_blocked, |blocked| !*blocked))
            .on_focus(move |cx| {
                cx.set(focused, true)?;
                if let Some(cb) = &on_focus_cb {
                    cb(cx)?;
                }
                Ok(())
            })
            .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
            .on_blur(move |cx| {
                let _ = cx.set(focused, false);
                cx.set(focus_visible, false)?;
                if let Some(cb) = &on_blur_cb {
                    cb(cx)?;
                }
                Ok(())
            })
            .on_key_down(move |event, cx| handle_key_down(event, cx, &key_cfg))
            .child(
                text(state_sig)
                    .w_full()
                    .text_color(Property::from_signal(visual, |v| v.fg))
                    .text_size(Property::from_signal(visual, |v| {
                        AbsoluteLength::from(v.font_size)
                    }))
                    .line_height(Property::from_signal(visual, |v| {
                        Length::from(v.line_height)
                    }))
                    .font_weight(Property::from_signal(visual, |v| v.font_weight))
                    .selection_color(Property::from_signal(visual, |v| v.selection_bg))
                    .caret_color(Property::from_signal(visual, |v| v.caret_fg))
                    .caret_width(Property::from_signal(visual, |v| {
                        AbsoluteLength::from(v.caret_width)
                    })),
            );

        if let Some(a11y) = self.accessible_label {
            editable = editable.label(a11y);
        }
        if let Some(action) = self.submit_action {
            let on_submit = self.on_submit.clone();
            editable = editable.on_text_input_action(action, move |cx| {
                if let Some(cb) = &on_submit {
                    let current = cx.read(state_sig)?.text().to_owned();
                    cb(&current, cx)?;
                }
                Ok(())
            });
        }

        let resolved_icons = resolve_icons(cx, &self.icons);
        let adornment_fg = (!self.leading.is_empty() || !self.trailing.is_empty()).then(|| {
            cx.derived(move |r| Ok(r.read(visual)?.action_fg))
                .expect("adornment fg")
        });
        let scroll_handle = ScrollHandle::new();

        let viewport = div()
            .relative()
            .flex_1()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .overflow_y_scroll()
            .track_scroll(&scroll_handle)
            .child(editable)
            .child_when(show_placeholder, {
                let placeholder = self.placeholder;
                move || {
                    div()
                        .absolute()
                        .top(px(0.0))
                        .left(px(0.0))
                        .right(px(0.0))
                        .pointer_events(PointerEvents::None)
                        .child(
                            text(placeholder.clone())
                                .w_full()
                                .text_color(Property::from_signal(visual, |v| v.placeholder_fg))
                                .text_size(Property::from_signal(visual, |v| {
                                    AbsoluteLength::from(v.font_size)
                                }))
                                .line_height(Property::from_signal(visual, |v| {
                                    Length::from(v.line_height)
                                }))
                                .font_weight(Property::from_signal(visual, |v| v.font_weight)),
                        )
                }
            });

        let has_resize = self.resize != TextAreaResize::Disabled;
        let fallback_sb_thumb = initial_visual.scrollbar_thumb;
        let fallback_sb_hover = initial_visual.scrollbar_thumb_hover;
        let fallback_sb_drag = initial_visual.scrollbar_thumb_drag;
        let fallback_sb_track = initial_visual.scrollbar_track_hover;
        let scrollbar_el = scrollbar(&scroll_handle)
            .w(px(10.0))
            .auto_hide(self.scrollbar_auto_hide)
            .paint_with(move |paint_cx, state| {
                let (thumb_rest, thumb_hover, thumb_drag, track_hover) = match paint_cx.read(visual)
                {
                    Ok(v) => (
                        v.scrollbar_thumb,
                        v.scrollbar_thumb_hover,
                        v.scrollbar_thumb_drag,
                        v.scrollbar_track_hover,
                    ),
                    Err(_) => (
                        fallback_sb_thumb,
                        fallback_sb_hover,
                        fallback_sb_drag,
                        fallback_sb_track,
                    ),
                };
                let active = state.hovered || state.dragging;
                if active {
                    paint_cx.fill_rounded_rect(
                        Origin::default(),
                        paint_cx.size,
                        px(5.0),
                        track_hover,
                    )?;
                }
                let thickness = if active { px(6.0) } else { px(4.0) }.min(paint_cx.size.width);
                let fill = if state.dragging {
                    thumb_drag
                } else if active {
                    thumb_hover
                } else {
                    thumb_rest
                };
                let x = (paint_cx.size.width - thickness - px(1.0)).max(px(0.0));
                paint_cx.fill_rounded_rect(
                    Origin {
                        x,
                        y: state.thumb_start,
                    },
                    Size {
                        width: thickness,
                        height: state.thumb_length,
                    },
                    thickness * 0.5,
                    fill,
                )
            });

        let mut body_row = div()
            .flex()
            .flex_row()
            .items_stretch()
            .flex_1()
            .min_w(px(0.0))
            .pt(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.padding_top)
            }))
            .pr(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.padding_right)
            }))
            .pb(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.padding_bottom)
            }))
            .pl(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.padding_left)
            }))
            .min_h(px(0.0))
            .gap(px(4.0));
        if let Some(fg) = adornment_fg
            && !self.leading.is_empty()
        {
            let mut row = div()
                .flex()
                .flex_row()
                .flex_shrink(0.0)
                .items_start()
                .gap(px(4.0))
                .pt(px(2.0));
            for item in self.leading {
                row = row.child(render_input_adornment(
                    item,
                    visual,
                    fg,
                    &self.disabled,
                    &resolved_icons,
                    cx,
                ));
            }
            body_row = body_row.child(row);
        }
        body_row = body_row.child(viewport);
        if let Some(fg) = adornment_fg
            && !self.trailing.is_empty()
        {
            let mut row = div()
                .flex()
                .flex_row()
                .flex_shrink(0.0)
                .items_start()
                .gap(px(4.0))
                .pt(px(2.0));
            for item in self.trailing {
                row = row.child(render_input_adornment(
                    item,
                    visual,
                    fg,
                    &self.disabled,
                    &resolved_icons,
                    cx,
                ));
            }
            body_row = body_row.child(row);
        }

        let handle_color = cx
            .derived(move |r| {
                let v = r.read(visual)?;
                let active = *r.read(resize_hovered)? || *r.read(resize_dragging)?;
                Ok(if active {
                    v.resize_active_fg
                } else {
                    v.resize_fg
                })
            })
            .expect("resize handle color");

        let tracker_for_paint = Rc::clone(&tracker);
        let mut frame = div()
            .relative()
            .flex()
            .flex_row()
            .items_stretch()
            .when(!self.full_width, |d| d.flex_shrink(0.0))
            .w(Property::from_signal(effective_width, Clone::clone))
            .h(Property::from_signal(effective_height, Clone::clone))
            .min_w(Property::from_signal(visual, |v| v.min_width))
            .min_h(Property::from_signal(visual, |v| v.min_height))
            .rounded_tl(Property::from_signal(visual, |v| v.radius))
            .rounded_tr(Property::from_signal(visual, |v| v.radius))
            .rounded_bl(Property::from_signal(visual, |v| v.bottom_radius))
            .rounded_br(Property::from_signal(visual, |v| v.bottom_radius))
            .bg(Property::from_signal(visual, |v| {
                Background::Fixed(v.bg.clone())
            }))
            .border(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.border_width)
            }))
            .border_style(Property::from_signal(visual, |v| v.border_style))
            .border_fill(Property::from_signal(visual, |v| v.border_fill.clone()))
            .opacity(Property::from_signal(visual, |v| v.opacity))
            .outline_style(Property::from_signal(visual, |v| v.outline_style))
            .outline_width(Property::from_signal(visual, |v| v.outline_width))
            .outline_offset(Property::from_signal(visual, |v| v.outline_offset))
            .outline_color(Property::from_signal(visual, |v| v.outline_color))
            .transition(
                [
                    TransitionProperty::BackgroundColor,
                    TransitionProperty::BorderColor,
                    TransitionProperty::BorderWidth,
                    TransitionProperty::Opacity,
                    TransitionProperty::OutlineColor,
                ],
                timing,
            )
            .paint(move |paint_cx| {
                if let Ok(v) = paint_cx.read(visual) {
                    tracker_for_paint.borrow_mut().measured = Size {
                        width: paint_cx.size.width + v.border_width * 2.0,
                        height: paint_cx.size.height + v.border_width * 2.0,
                    };
                }
                Ok(())
            })
            .on_hover(move |entered, cx| cx.set(hovered, entered))
            .on_pointer_down({
                let disabled_prop = self.disabled.clone();
                let preferred_x = Rc::clone(&preferred_x);
                move |_, cx| {
                    preferred_x.set(None);
                    if !disabled_prop.read_in(cx)? {
                        cx.focus(focus_handle)?;
                    }
                    Ok(())
                }
            })
            .child(body_row)
            .child(
                div()
                    .flex_col()
                    .items_stretch()
                    .w(px(10.0))
                    .flex_shrink(0.0)
                    .pt(px(4.0))
                    .pb(px(if has_resize { 18.0 } else { 4.0 }))
                    .mr(px(1.0))
                    .child(scrollbar_el.flex_1()),
            );

        let clear_icon = resolved_icons.resolve(BuiltinIcon::Clear);
        let clear_btn: Rc<dyn Fn(&mut Context<'_>) -> AnyElement> = {
            let disabled_prop = self.disabled.clone();
            let preferred_x = Rc::clone(&preferred_x);
            let on_change = self.on_change.clone();
            Rc::new(move |cx: &mut Context<'_>| {
                let preferred_x = Rc::clone(&preferred_x);
                let on_change = on_change.clone();
                let clear_icon = clear_icon.clone();
                action_button_element(
                    visual,
                    Property::from(SharedString::from_static("Clear text area")),
                    disabled_prop.clone(),
                    Rc::new(move |cx| {
                        clear_input_state(cx, state_sig, &preferred_x, &on_change, focus_handle)
                    }),
                    cx,
                    move |icon_cx, cx| clear_icon.render(icon_cx, cx),
                )
            })
        };

        frame = frame.child_when(show_clear, move || {
            let clear_btn = Rc::clone(&clear_btn);
            div()
                .absolute()
                .top(px(6.0))
                .right(px(16.0))
                .child(solor::component(move |cx| clear_btn(cx)))
        });

        let grip_icon = resolved_icons.resolve(BuiltinIcon::ResizeGrip);
        let grip_cx = IconContext {
            size: Property::from(Length::from(px(16.0))),
            color: handle_color,
        };
        frame = frame.child_when(show_resize_handle, move || {
            let tracker_down = Rc::clone(&tracker);
            let tracker_move = Rc::clone(&tracker);
            let tracker_up = Rc::clone(&tracker);
            let tracker_cancel = Rc::clone(&tracker);
            let grip_icon = grip_icon.clone();
            let grip_cx = grip_cx.clone();
            div()
                .absolute()
                .right(px(2.0))
                .bottom(px(2.0))
                .w(px(16.0))
                .h(px(16.0))
                .flex()
                .items_center()
                .justify_center()
                .cursor(resize_axes.cursor())
                .on_hover(move |entered, cx| cx.set(resize_hovered, entered))
                .on_pointer_down(move |event, cx| {
                    if !event.is_primary_action() {
                        return Ok(());
                    }
                    cx.capture_pointer();
                    tracker_down.borrow_mut().begin(event.sample.position);
                    cx.set(resize_dragging, true)
                })
                .on_pointer_move(move |event, cx| {
                    let current = *cx.read(resized_dims)?;
                    if let Some(next) = tracker_move.borrow().update(event.sample.position, current)
                    {
                        cx.set(resized_dims, next)?;
                    }
                    Ok(())
                })
                .on_pointer_up(move |_, cx| {
                    tracker_up.borrow_mut().end();
                    cx.set(resize_dragging, false)
                })
                .on_pointer_cancel(move |_, cx| {
                    tracker_cancel.borrow_mut().end();
                    cx.set(resize_dragging, false)
                })
                .child(
                    div()
                        .pointer_events(PointerEvents::None)
                        .child(solor::component(move |cx| grip_icon.render(&grip_cx, cx))),
                )
        });

        if let Ok(has_indicator) =
            cx.derived(move |r| Ok(r.read(visual)?.indicator_height.get() > 0.0))
        {
            frame = frame.child_when(has_indicator, move || {
                div()
                    .absolute()
                    .left(px(0.0))
                    .right(px(0.0))
                    .bottom(px(0.0))
                    .h(Property::from_signal(visual, |v| {
                        Length::from(v.indicator_height)
                    }))
                    .bg(Property::from_signal(visual, |v| {
                        Background::Fixed(Fill::Solid(v.indicator_bg))
                    }))
                    .pointer_events(PointerEvents::None)
                    .transition(
                        [
                            TransitionProperty::BackgroundColor,
                            TransitionProperty::Height,
                        ],
                        timing,
                    )
            });
        }

        frame
    }
}

//! Precision numeric spin-button input ([`NumberInput`]) combining editable text entry,
//! stacked or split stepper buttons, horizontal prefix scrubbing, and customizable key bindings.
pub mod model;

use std::{cell::RefCell, rc::Rc, time::Duration};

use crate::{Interactive, Pressable};
use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Div, Fill, FocusHandle, IntoElement, Length, ReadContext,
    Render, Rgba, SharedString, Signal, StyleRefinement, Styled, Transition, TransitionProperty,
    div,
    keyboard::Shortcut,
    percent,
    pointer::PointerId,
    px,
    semantics::{Role, SemanticAction, SemanticActionKind},
    style::{Background, BorderStyle, Corners, Cursor, PointerEvents, Property, Visibility},
    text,
    text::{CaretMove, TextInputPurpose, TextInputState},
};

use super::{
    InputValidation, TextInput,
    shared::{IntoValueBinding, ValueBinding, key_context},
};
use crate::{
    appearance::{
        FocusRingStyle, NumberInputSpec, NumberInputState, NumberInputStyle, UnstyledTheme,
        WidgetTheme, WidgetThemeRuntime, resolve_widget_theme,
    },
    icon::{BuiltinIcon, IconContext, WidgetIcons, resolve_icons},
    style::{ControlSize, FieldChrome},
};

pub use model::{NumberInputAction, NumberStepperStyle};
use model::{NumberSpec, default_number_input_bindings};

type NumericCallback = Rc<dyn Fn(f64, &mut Context<'_>) -> Result<()>>;
type VoidCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;
type ReadCurrentValueFn = Rc<dyn Fn(&Context<'_>) -> Result<f64>>;
type ApplyValueFn = Rc<dyn Fn(&mut Context<'_>, f64, bool) -> Result<()>>;
type NumberInputStyleHook =
    Rc<dyn Fn(&mut NumberInputStyle, NumberInputState, &ReadContext<'_>) -> Result<()>>;
type NumberInputDecorator = Box<dyn FnOnce(Div, &mut Context<'_>) -> Result<AnyElement>>;

#[derive(Clone, Copy, Debug)]
struct ScrubDrag {
    pointer_id: PointerId,
    start_x: f32,
    start_value: f64,
    moved: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct NumberInputVisual {
    style: NumberInputStyle,
    animations_enabled: bool,
}

#[allow(clippy::too_many_arguments)]
fn compute_number_input_visual(
    r: &ReadContext<'_>,
    runtime: Option<WidgetThemeRuntime>,
    variant: Option<&str>,
    size: ControlSize,
    full_width: bool,
    style_hook: Option<&NumberInputStyleHook>,
    disabled_sig: Signal<bool>,
    invalid_sig: Signal<bool>,
    hovered: Signal<bool>,
    focused: Signal<bool>,
    focus_visible: Signal<bool>,
    prefix_hovered: Signal<bool>,
    prefix_scrubbing: Signal<bool>,
    inc_hovered: Signal<bool>,
    inc_pressed: Signal<bool>,
    inc_enabled: Signal<bool>,
    dec_hovered: Signal<bool>,
    dec_pressed: Signal<bool>,
    dec_enabled: Signal<bool>,
) -> Result<NumberInputVisual> {
    let disabled = *r.read(disabled_sig)?;
    let invalid = *r.read(invalid_sig)?;
    let state = NumberInputState {
        focused: !disabled && *r.read(focused)?,
        focus_visible: !disabled && *r.read(focus_visible)?,
        hovered: !disabled && *r.read(hovered)?,
        disabled,
        invalid,
        prefix_hovered: !disabled && *r.read(prefix_hovered)?,
        prefix_scrubbing: !disabled && *r.read(prefix_scrubbing)?,
        inc_hovered: *r.read(inc_hovered)?,
        inc_pressed: *r.read(inc_pressed)?,
        can_inc: *r.read(inc_enabled)?,
        dec_hovered: *r.read(dec_hovered)?,
        dec_pressed: *r.read(dec_pressed)?,
        can_dec: *r.read(dec_enabled)?,
    };
    let spec = NumberInputSpec {
        variant,
        size,
        full_width,
    };
    let (mut style, animations_enabled) = match runtime {
        Some(rt) => {
            let theme_state = r.read(rt.state_signal())?;
            (
                theme_state.theme.number_input_style(spec, state),
                !theme_state.reduced_motion,
            )
        }
        None => (UnstyledTheme.number_input_style(spec, state), true),
    };
    if let Some(hook) = style_hook {
        hook(&mut style, state, r)?;
    }
    Ok(NumberInputVisual {
        style,
        animations_enabled,
    })
}

fn set_input_text(cx: &mut Context<'_>, state: Signal<TextInputState>, text: &str) -> Result<()> {
    if cx.read(state)?.text() == text {
        return Ok(());
    }
    cx.update_in_place(state, |s| {
        s.select_all();
        s.commit(text);
        s.move_caret(CaretMove::End);
    })
}

#[derive(Clone, Copy)]
struct NumberInputBinding {
    focus_handle: FocusHandle,
    input_state: Signal<TextInputState>,
    is_editing: Signal<bool>,
    formatted_value: Signal<SharedString>,
}

/// Imperative handle for focusing or selecting all text in a mounted [`NumberInput`].
#[derive(Clone, Default)]
pub struct NumberInputHandle {
    focus_handle: FocusHandle,
    binding: Rc<RefCell<Option<NumberInputBinding>>>,
}

impl NumberInputHandle {
    /// Creates a detached handle bound when passed to [`NumberInput::handle`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the [`FocusHandle`] associated with this input.
    pub fn focus_handle(&self) -> FocusHandle {
        self.binding
            .borrow()
            .as_ref()
            .map_or(self.focus_handle, |binding| binding.focus_handle)
    }

    /// Requests keyboard focus on the bound [`NumberInput`].
    pub fn focus(&self, cx: &mut Context<'_>) -> Result<()> {
        cx.focus(self.focus_handle())
    }

    /// Selects the entire current text of the bound [`NumberInput`].
    ///
    /// Returns `Ok(true)` if the input is currently mounted and its selection was updated,
    /// or `Ok(false)` if the handle is detached or the input has unmounted.
    pub fn select_all(&self, cx: &mut Context<'_>) -> Result<bool> {
        let Some(binding) = *self.binding.borrow() else {
            return Ok(false);
        };
        if cx.read(binding.input_state).is_err() {
            *self.binding.borrow_mut() = None;
            return Ok(false);
        }
        if !*cx.read(binding.is_editing)? {
            let formatted = cx.read(binding.formatted_value)?.clone();
            set_input_text(cx, binding.input_state, formatted.as_str())?;
        }
        cx.update_in_place(binding.input_state, TextInputState::select_all)?;
        Ok(true)
    }

    /// Focuses the bound [`NumberInput`] and selects its entire current text.
    ///
    /// Returns `Ok(true)` if the input is mounted and its text was selected.
    pub fn focus_and_select_all(&self, cx: &mut Context<'_>) -> Result<bool> {
        self.focus(cx)?;
        self.select_all(cx)
    }
}

/// Editable numeric input with bounds, steppers, pointer scrubbing, and `Role::SpinButton` semantics.
pub struct NumberInput {
    value: Option<ValueBinding<f64>>,
    default_value: f64,
    spec: NumberSpec,
    placeholder: Property<SharedString>,
    accessible_label: Option<Property<SharedString>>,
    prefix: Option<Property<SharedString>>,
    suffix: Option<Property<SharedString>>,
    scrubbable: Option<bool>,
    scrub_sensitivity: f32,
    stepper: NumberStepperStyle,
    wheel: bool,
    disabled: Property<bool>,
    read_only: Property<bool>,
    invalid: Property<bool>,
    full_width: bool,
    auto_focus: bool,
    select_on_focus: bool,
    focus_handle: Option<FocusHandle>,
    handle: Option<NumberInputHandle>,
    on_change: Option<NumericCallback>,
    on_commit: Option<NumericCallback>,
    on_cancel: Option<NumericCallback>,
    on_focus: Option<VoidCallback>,
    on_blur: Option<VoidCallback>,
    key_bindings: Vec<(Shortcut, NumberInputAction)>,
    size: ControlSize,
    variant: Option<String>,
    icons: WidgetIcons,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_hook: Option<NumberInputStyleHook>,
    decorator: Option<NumberInputDecorator>,
}

impl Default for NumberInput {
    fn default() -> Self {
        Self::new()
    }
}

impl NumberInput {
    /// Creates an uncontrolled numeric input defaulting to `0.0` with `step = 1.0` and stacked steppers.
    pub fn new() -> Self {
        Self {
            value: None,
            default_value: 0.0,
            spec: NumberSpec::default(),
            placeholder: Property::from(SharedString::from_static("")),
            accessible_label: None,
            prefix: None,
            suffix: None,
            scrubbable: None,
            scrub_sensitivity: 4.0,
            stepper: NumberStepperStyle::Stacked,
            wheel: false,
            disabled: Property::from(false),
            read_only: Property::from(false),
            invalid: Property::from(false),
            full_width: false,
            auto_focus: false,
            select_on_focus: false,
            focus_handle: None,
            handle: None,
            on_change: None,
            on_commit: None,
            on_cancel: None,
            on_focus: None,
            on_blur: None,
            key_bindings: default_number_input_bindings(),
            size: ControlSize::Md,
            variant: None,
            icons: WidgetIcons::default(),
            theme: None,
            user_style: StyleRefinement::default(),
            style_hook: None,
            decorator: None,
        }
    }

    /// Binds a numeric `Signal<f64>` (two-way) or `Property<f64>` (read-only).
    pub fn value(mut self, value: impl IntoValueBinding<f64>) -> Self {
        self.value = Some(value.into_value_binding());
        self
    }

    /// Sets the initial value when uncontrolled (`0.0` by default).
    pub fn default_value(mut self, value: f64) -> Self {
        self.default_value = value;
        self
    }

    /// Sets the inclusive lower bound.
    pub fn min(mut self, min: f64) -> Self {
        self.spec.min = Some(min);
        self
    }

    /// Sets the inclusive upper bound.
    pub fn max(mut self, max: f64) -> Self {
        self.spec.max = Some(max);
        self
    }

    /// Sets both inclusive lower and upper bounds.
    pub fn range(mut self, min: f64, max: f64) -> Self {
        self.spec.min = Some(min);
        self.spec.max = Some(max);
        self
    }

    /// Sets the primary step increment (`1.0` by default).
    pub fn step(mut self, step: f64) -> Self {
        self.spec.step = step;
        self
    }

    /// Sets the large step used by `Shift+ArrowUp/Down`, `PageUp/PageDown`, and `Shift` scrubbing.
    pub fn large_step(mut self, step: f64) -> Self {
        self.spec.large_step = Some(step);
        self
    }

    /// Sets the fine step used by `Alt` scrubbing (defaults to `0.1 * step`).
    pub fn fine_step(mut self, step: f64) -> Self {
        self.spec.fine_step = Some(step);
        self
    }

    /// Sets fixed decimal places for rounding and display, up to the 1,074 fractional
    /// digits of an exact `f64`. By default, values use their shortest decimal representation.
    pub fn precision(mut self, decimals: usize) -> Self {
        self.spec.precision = Some(decimals);
        self
    }

    /// Wraps stepping around finite [`Self::min`] and [`Self::max`] bounds instead of clamping.
    pub fn wrap(mut self, wrap: bool) -> Self {
        self.spec.wrap = wrap;
        self
    }

    /// Clamps out-of-range manual text entries on blur (`true` by default).
    pub fn clamp_on_blur(mut self, clamp: bool) -> Self {
        self.spec.clamp_on_blur = clamp;
        self
    }

    /// Sets placeholder text rendered when the field is cleared during editing.
    pub fn placeholder(mut self, placeholder: impl Into<Property<SharedString>>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// Sets the accessible label on the spin button and embedded text input.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Attaches a leading prefix label (such as `"X"` or `"$"`), scrubbable by default.
    pub fn prefix(mut self, prefix: impl Into<Property<SharedString>>) -> Self {
        self.prefix = Some(prefix.into());
        self
    }

    /// Attaches a trailing unit/suffix label (such as `"px"` or `"%"`).
    pub fn suffix(mut self, suffix: impl Into<Property<SharedString>>) -> Self {
        self.suffix = Some(suffix.into());
        self
    }

    /// Explicitly enables or disables horizontal drag-to-scrub on the [`Self::prefix`] label.
    pub fn scrubbable(mut self, scrubbable: bool) -> Self {
        self.scrubbable = Some(scrubbable);
        self
    }

    /// Sets logical pixels of horizontal drag required per step (`4.0` px by default).
    pub fn scrub_sensitivity(mut self, px_per_step: f32) -> Self {
        self.scrub_sensitivity = px_per_step.max(1.0);
        self
    }

    /// Chooses the stepper layout (`Stacked`, `Split`, or `Hidden`).
    pub fn stepper(mut self, style: NumberStepperStyle) -> Self {
        self.stepper = style;
        self
    }

    /// Convenience toggle switching between [`NumberStepperStyle::Stacked`] (`true`) and [`NumberStepperStyle::Hidden`] (`false`).
    pub fn stepper_buttons(mut self, enabled: bool) -> Self {
        self.stepper = if enabled {
            NumberStepperStyle::Stacked
        } else {
            NumberStepperStyle::Hidden
        };
        self
    }

    /// Enables adjusting the value with vertical scroll-wheel input while focused (`false` by default).
    pub fn wheel(mut self, enabled: bool) -> Self {
        self.wheel = enabled;
        self
    }

    /// Disables editing, stepping, and scrubbing.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Prevents value mutation while allowing focus and text selection.
    pub fn read_only(mut self, read_only: impl Into<Property<bool>>) -> Self {
        self.read_only = read_only.into();
        self
    }

    /// Activates the `"invalid"` validation recipe variant.
    pub fn invalid(mut self, invalid: impl Into<Property<bool>>) -> Self {
        self.invalid = invalid.into();
        self
    }

    /// Applies an [`InputValidation`] flag (setting `invalid`).
    pub fn validation(mut self, validation: InputValidation) -> Self {
        self.invalid = Property::from(validation.invalid);
        self
    }

    /// Stretches the input width to `100%` of its parent container.
    pub fn full_width(mut self, full_width: bool) -> Self {
        self.full_width = full_width;
        self
    }

    /// Requests keyboard focus when mounted.
    pub fn auto_focus(mut self, auto_focus: bool) -> Self {
        self.auto_focus = auto_focus;
        self
    }

    /// Selects the entire current text whenever the input receives focus (including [`Self::auto_focus`]).
    pub fn select_on_focus(mut self, select_on_focus: bool) -> Self {
        self.select_on_focus = select_on_focus;
        self
    }

    /// Reuses an application-managed [`FocusHandle`].
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    /// Attaches an imperative [`NumberInputHandle`] for focusing or selecting all text.
    pub fn handle(mut self, handle: NumberInputHandle) -> Self {
        self.handle = Some(handle);
        self
    }

    /// Registers a callback fired whenever stepping, scrubbing, semantic changes, or committed text modifies the value.
    pub fn on_change(
        mut self,
        callback: impl Fn(f64, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(callback));
        self
    }

    /// Registers a callback fired on `Enter` commit, blur commit, or the end of a scrub drag.
    pub fn on_commit(
        mut self,
        callback: impl Fn(f64, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_commit = Some(Rc::new(callback));
        self
    }

    /// Registers a callback fired when an active scrub drag is cancelled (via pointer
    /// cancel or [`NumberInputAction::Revert`] / `Escape`), receiving the pre-drag value
    /// so applications can restore document state or discard an uncommitted transaction.
    pub fn on_cancel(
        mut self,
        callback: impl Fn(f64, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_cancel = Some(Rc::new(callback));
        self
    }

    /// Registers a callback invoked when the input gains focus.
    pub fn on_focus(mut self, callback: impl Fn(&mut Context<'_>) -> Result<()> + 'static) -> Self {
        self.on_focus = Some(Rc::new(callback));
        self
    }

    /// Registers a callback invoked when the input loses focus.
    pub fn on_blur(mut self, callback: impl Fn(&mut Context<'_>) -> Result<()> + 'static) -> Self {
        self.on_blur = Some(Rc::new(callback));
        self
    }

    /// Appends or overrides a keyboard shortcut binding (later bindings take precedence).
    pub fn key_binding(mut self, shortcut: impl Into<Shortcut>, action: NumberInputAction) -> Self {
        self.key_bindings.push((shortcut.into(), action));
        self
    }

    /// Removes all default and previously registered keyboard bindings.
    pub fn clear_key_bindings(mut self) -> Self {
        self.key_bindings.clear();
        self
    }

    /// Selects a preset control size (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Selects a named variant (`"default"`, `"invalid"`, or `"filled"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Overrides the [`WidgetIcons`] set for stepper glyphs.
    pub fn icons(mut self, icons: WidgetIcons) -> Self {
        self.icons = icons;
        self
    }

    /// Overrides the [`WidgetThemeRuntime`] instead of inheriting from [`crate::provide_widget_theme`].
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Customizes the resolved [`NumberInputStyle`] before rendering.
    pub fn style_with(
        mut self,
        f: impl Fn(&mut NumberInputStyle, NumberInputState) + 'static,
    ) -> Self {
        self.style_hook = Some(Rc::new(move |style, state, _| {
            f(style, state);
            Ok(())
        }));
        self
    }

    /// Customizes the resolved [`NumberInputStyle`] with reactive [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut NumberInputStyle, NumberInputState, &ReadContext<'_>) -> Result<()> + 'static,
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

impl Styled for NumberInput {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for NumberInput {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let explicit_theme = self.theme;
        let runtime = resolve_widget_theme(cx, explicit_theme);
        let resolved_icons = resolve_icons(cx, &self.icons);
        let focus_handle = self
            .focus_handle
            .or_else(|| self.handle.as_ref().map(NumberInputHandle::focus_handle))
            .unwrap_or_default();
        let select_on_focus = self.select_on_focus;

        let hovered = cx.signal(false);
        let focused = cx.signal(false);
        let focus_visible = cx.signal(false);
        let prefix_hovered = cx.signal(false);
        let prefix_scrubbing = cx.signal(false);
        let inc_hovered = cx.signal(false);
        let inc_pressed = cx.signal(false);
        let dec_hovered = cx.signal(false);
        let dec_pressed = cx.signal(false);
        let is_editing = cx.signal(false);

        let spec = self.spec;
        let (controlled_prop, value_writer) = match self.value {
            Some(binding) => {
                let (prop, writer) = binding.into_parts();
                (Some(prop), writer)
            }
            None => (None, None),
        };
        let is_controlled = controlled_prop.is_some();
        let initial_value = match &controlled_prop {
            Some(prop) => spec.normalize(prop.read_in(cx).unwrap_or(0.0), false),
            None => spec.normalize(self.default_value, true),
        };
        let internal_value = cx.signal(initial_value);
        let read_current_value: ReadCurrentValueFn = {
            let controlled_prop = controlled_prop.clone();
            Rc::new(move |cx| {
                let raw = match &controlled_prop {
                    Some(prop) => prop.read_in(cx)?,
                    None => *cx.read(internal_value)?,
                };
                Ok(spec.normalize(raw, false))
            })
        };
        let effective_value = cx
            .derived({
                let controlled = controlled_prop.clone();
                move |r| {
                    let raw = match &controlled {
                        Some(prop) => r.read_prop(prop)?,
                        None => *r.read(internal_value)?,
                    };
                    Ok(spec.normalize(raw, false))
                }
            })
            .expect("number_input effective value");
        let formatted_value = cx
            .derived(move |r| {
                let v = *r.read(effective_value)?;
                Ok(SharedString::from(spec.format(v)))
            })
            .expect("number_input formatted value");

        let initial_text = cx
            .read(formatted_value)
            .cloned()
            .unwrap_or_else(|_| SharedString::from("0"));
        let mut initial_input = TextInputState::new(initial_text.as_str());
        if self.auto_focus && select_on_focus {
            initial_input.select_all();
        }
        let input_state = cx.signal(initial_input);
        if let Some(handle) = &self.handle {
            *handle.binding.borrow_mut() = Some(NumberInputBinding {
                focus_handle,
                input_state,
                is_editing,
                formatted_value,
            });
        }

        let needs_text_sync = cx
            .derived(move |r| {
                if *r.read(is_editing)? || r.read(input_state)?.preedit().is_some() {
                    return Ok(false);
                }
                let target = r.read(formatted_value)?;
                Ok(r.read(input_state)?.text() != target.as_str())
            })
            .expect("number_input text sync signal");

        let disabled_prop = self.disabled;
        let read_only_prop = self.read_only;
        let invalid_prop = self.invalid;

        let is_disabled = cx
            .derived({
                let disabled_prop = disabled_prop.clone();
                move |r| Ok(r.read_prop(&disabled_prop)?)
            })
            .expect("number_input disabled");
        let is_read_only = cx
            .derived({
                let read_only_prop = read_only_prop.clone();
                move |r| Ok(r.read_prop(&read_only_prop)?)
            })
            .expect("number_input read_only");
        let edit_blocked = cx
            .derived(move |r| Ok(*r.read(is_disabled)? || *r.read(is_read_only)?))
            .expect("number_input edit_blocked");
        let is_invalid = cx
            .derived({
                let invalid_prop = invalid_prop.clone();
                move |r| Ok(r.read_prop(&invalid_prop)?)
            })
            .expect("number_input invalid");

        let inc_enabled = cx
            .derived(move |r| {
                if *r.read(edit_blocked)? {
                    return Ok(false);
                }
                Ok(spec.can_increment(*r.read(effective_value)?))
            })
            .expect("number_input inc_enabled");
        let dec_enabled = cx
            .derived(move |r| {
                if *r.read(edit_blocked)? {
                    return Ok(false);
                }
                Ok(spec.can_decrement(*r.read(effective_value)?))
            })
            .expect("number_input dec_enabled");

        let variant = self.variant;
        let size = self.size;
        let full_width = self.full_width;
        let style_hook = self.style_hook;

        let visual = cx
            .derived(move |r| {
                compute_number_input_visual(
                    r,
                    runtime,
                    variant.as_deref(),
                    size,
                    full_width,
                    style_hook.as_ref(),
                    is_disabled,
                    is_invalid,
                    hovered,
                    focused,
                    focus_visible,
                    prefix_hovered,
                    prefix_scrubbing,
                    inc_hovered,
                    inc_pressed,
                    inc_enabled,
                    dec_hovered,
                    dec_pressed,
                    dec_enabled,
                )
            })
            .expect("number_input visual");

        let transparent = Rgba::new(0, 0, 0, 0);

        let prefix_prop = self.prefix;
        let suffix_prop = self.suffix;
        let on_change = self.on_change;
        let on_commit = self.on_commit;
        let on_cancel = self.on_cancel;
        let scrub_drag: Rc<RefCell<Option<ScrubDrag>>> = Rc::new(RefCell::new(None));

        let apply_value: ApplyValueFn = {
            let on_change = on_change.clone();
            let on_commit = on_commit.clone();
            let read_current_value = Rc::clone(&read_current_value);
            Rc::new(move |cx, target, fire_commit| {
                if *cx.read(edit_blocked)? {
                    return Ok(());
                }
                let prev = read_current_value(cx)?;
                let next = spec.normalize(target, true);
                let formatted = spec.format(next);
                cx.set(is_editing, false)?;
                if !is_controlled {
                    cx.set(internal_value, next)?;
                } else if let Some(sig) = value_writer {
                    let _ = cx.set(sig, next);
                }
                set_input_text(cx, input_state, &formatted)?;
                if next != prev
                    && let Some(cb) = &on_change
                {
                    cb(next, cx)?;
                }
                if fire_commit && let Some(cb) = &on_commit {
                    cb(next, cx)?;
                }
                Ok(())
            })
        };

        let read_prefix_suffix = {
            let prefix_prop = prefix_prop.clone();
            let suffix_prop = suffix_prop.clone();
            Rc::new(
                move |cx: &Context<'_>| -> (Option<String>, Option<String>) {
                    let p = prefix_prop
                        .as_ref()
                        .and_then(|prop| prop.read_in(cx).ok())
                        .map(|s| s.to_string());
                    let s = suffix_prop
                        .as_ref()
                        .and_then(|prop| prop.read_in(cx).ok())
                        .map(|s| s.to_string());
                    (p, s)
                },
            )
        };

        let commit_draft = {
            let apply_value = Rc::clone(&apply_value);
            let read_prefix_suffix = Rc::clone(&read_prefix_suffix);
            let read_current_value = Rc::clone(&read_current_value);
            Rc::new(
                move |cx: &mut Context<'_>, clamp: bool, fire_commit: bool| -> Result<()> {
                    if *cx.read(edit_blocked)? {
                        cx.set(is_editing, false)?;
                        return Ok(());
                    }
                    let raw = cx.read(input_state)?.text().to_owned();
                    let (p, s) = read_prefix_suffix(cx);
                    match NumberSpec::parse(&raw, p.as_deref(), s.as_deref()) {
                        Some(parsed) => {
                            let target = spec.normalize(parsed, clamp);
                            apply_value(cx, target, fire_commit)
                        }
                        None => {
                            cx.set(is_editing, false)?;
                            let formatted = spec.format(read_current_value(cx)?);
                            set_input_text(cx, input_state, &formatted)
                        }
                    }
                },
            )
        };

        let step_action = {
            let apply_value = Rc::clone(&apply_value);
            let read_prefix_suffix = Rc::clone(&read_prefix_suffix);
            let read_current_value = Rc::clone(&read_current_value);
            Rc::new(move |cx: &mut Context<'_>, delta: f64| -> Result<()> {
                if *cx.read(edit_blocked)? {
                    return Ok(());
                }
                let base = if *cx.read(is_editing)? {
                    let raw = cx.read(input_state)?.text().to_owned();
                    let (p, s) = read_prefix_suffix(cx);
                    NumberSpec::parse(&raw, p.as_deref(), s.as_deref())
                        .map(|v| spec.normalize(v, true))
                        .unwrap_or(read_current_value(cx)?)
                } else {
                    read_current_value(cx)?
                };
                let next = spec.step_by(base, delta);
                apply_value(cx, next, false)
            })
        };

        let cancel_scrub = {
            let on_change = on_change.clone();
            let on_cancel = on_cancel.clone();
            let read_current_value = Rc::clone(&read_current_value);
            Rc::new(move |cx: &mut Context<'_>, drag: ScrubDrag| -> Result<()> {
                cx.set(prefix_scrubbing, false)?;
                if !drag.moved {
                    return Ok(());
                }
                let prev = read_current_value(cx)?;
                let restored = spec.normalize(drag.start_value, true);
                let formatted = spec.format(restored);
                cx.set(is_editing, false)?;
                if !is_controlled {
                    cx.set(internal_value, restored)?;
                } else if let Some(sig) = value_writer {
                    let _ = cx.set(sig, restored);
                }
                set_input_text(cx, input_state, &formatted)?;
                if let Some(cb) = &on_cancel {
                    cb(restored, cx)?;
                } else if restored != prev
                    && let Some(cb) = &on_change
                {
                    cb(restored, cx)?;
                }
                Ok(())
            })
        };

        let revert_action = {
            let scrub_drag = Rc::clone(&scrub_drag);
            let cancel_scrub = Rc::clone(&cancel_scrub);
            let read_current_value = Rc::clone(&read_current_value);
            Rc::new(move |cx: &mut Context<'_>| -> Result<()> {
                let active_drag = scrub_drag.borrow_mut().take();
                if let Some(drag) = active_drag {
                    return cancel_scrub(cx, drag);
                }
                cx.set(is_editing, false)?;
                let formatted = spec.format(read_current_value(cx)?);
                set_input_text(cx, input_state, &formatted)
            })
        };

        let accessible_label = self
            .accessible_label
            .or_else(|| prefix_prop.clone())
            .unwrap_or_else(|| Property::from(SharedString::from_static("Number input")));

        let on_focus_cb = self.on_focus;
        let on_blur_cb = self.on_blur;
        let mut text_input = TextInput::new(input_state)
            .placeholder(self.placeholder)
            .accessible_label(accessible_label.clone())
            .disabled(disabled_prop.clone())
            .read_only(read_only_prop)
            .purpose(TextInputPurpose::Number {
                decimal: spec.allows_decimal(),
                signed: spec.allows_negative(),
            })
            .focus_handle(focus_handle)
            .full_width(true)
            .auto_focus(self.auto_focus)
            .style_with_cx(move |s, _, r| {
                let v = &r.read(visual)?.style;
                s.height = percent(100.0);
                s.min_width = px(0.0).into();
                s.padding.top = px(0.0);
                s.padding.bottom = px(0.0);
                s.padding.left = v.input_padding_x;
                s.padding.right = v.input_padding_x;
                s.radius = Corners::all(px(0.0));
                s.border_width = px(0.0);
                s.border_fill = Fill::Solid(transparent);
                s.bg = Fill::Solid(transparent);
                s.shadows = Rc::from([]);
                s.opacity = 1.0;
                s.focus_ring = FocusRingStyle::NONE;
                s.chrome = FieldChrome::Outlined;
                s.indicator_height = px(0.0);
                s.indicator_color = transparent;
                s.text_color = v.input_fg;
                s.font_size = v.input_font_size;
                s.font_weight = v.input_font_weight;
                s.placeholder_color = v.placeholder_fg;
                s.caret_color = v.caret_fg;
                s.caret_width = v.caret_width;
                s.selection_bg = v.selection_bg;
                Ok(())
            })
            .on_change(move |_, cx| cx.set(is_editing, true))
            .on_focus({
                let read_current_value = Rc::clone(&read_current_value);
                move |cx| {
                    cx.set(focused, true)?;
                    if !*cx.read(is_editing)? {
                        let formatted = spec.format(read_current_value(cx)?);
                        set_input_text(cx, input_state, &formatted)?;
                    }
                    if select_on_focus {
                        cx.update_in_place(input_state, TextInputState::select_all)?;
                    }
                    if let Some(cb) = &on_focus_cb {
                        cb(cx)?;
                    }
                    Ok(())
                }
            })
            .on_blur({
                let commit_draft = Rc::clone(&commit_draft);
                move |cx| {
                    cx.set(focused, false)?;
                    cx.set(focus_visible, false)?;
                    if *cx.read(is_editing)? {
                        commit_draft(cx, spec.clamp_on_blur, true)?;
                    }
                    if let Some(cb) = &on_blur_cb {
                        cb(cx)?;
                    }
                    Ok(())
                }
            });
        if let Some(rt) = explicit_theme {
            text_input = text_input.theme(rt);
        }

        let input_area = div()
            .relative()
            .flex()
            .flex_row()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .items_center()
            .child(
                div()
                    .w_full()
                    .h_full()
                    .flex()
                    .items_center()
                    .opacity(Property::from_signal(needs_text_sync, |&syncing| {
                        if syncing { 0.0 } else { 1.0 }
                    }))
                    .child(text_input),
            )
            .child(
                div()
                    .absolute()
                    .inset(px(0.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .px(Property::from_signal(visual, |v| {
                        AbsoluteLength::from(v.style.input_padding_x)
                    }))
                    .pointer_events(PointerEvents::None)
                    .visibility(Visibility::When(needs_text_sync))
                    .child(
                        text(Property::from_signal(formatted_value, Clone::clone))
                            .w_full()
                            .whitespace_nowrap()
                            .text_color(Property::from_signal(visual, |v| v.style.input_fg))
                            .text_size(Property::from_signal(visual, |v| {
                                AbsoluteLength::from(v.style.input_font_size)
                            }))
                            .font_weight(Property::from_signal(visual, |v| {
                                v.style.input_font_weight
                            })),
                    ),
            );

        let prefix_el: Option<AnyElement> = prefix_prop.map(|prefix_text| {
            let can_scrub = self.scrubbable.unwrap_or(true);
            let scrub_drag = Rc::clone(&scrub_drag);
            let cancel_scrub = Rc::clone(&cancel_scrub);
            let sensitivity = self.scrub_sensitivity;
            let apply_scrub = Rc::clone(&apply_value);
            let read_prefix_suffix_drag = Rc::clone(&read_prefix_suffix);

            let mut el = div()
                .flex()
                .flex_shrink(0.0)
                .h_full()
                .items_center()
                .pl(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.style.prefix_padding_left)
                }))
                .pr(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.style.prefix_padding_right)
                }))
                .cursor(Property::from_signal(edit_blocked, move |&blocked| {
                    if blocked {
                        Cursor::NotAllowed
                    } else if can_scrub {
                        Cursor::EwResize
                    } else {
                        Cursor::Default
                    }
                }))
                .on_hover(move |entered, cx| cx.set(prefix_hovered, entered))
                .child(
                    text(prefix_text)
                        .whitespace_nowrap()
                        .text_color(Property::from_signal(visual, |v| v.style.prefix_fg))
                        .text_size(Property::from_signal(visual, |v| {
                            AbsoluteLength::from(v.style.prefix_font_size)
                        }))
                        .font_weight(Property::from_signal(visual, |v| {
                            v.style.prefix_font_weight
                        })),
                );

            if can_scrub {
                el = el
                    .on_pointer_down({
                        let scrub_drag = Rc::clone(&scrub_drag);
                        let read_prefix_suffix = read_prefix_suffix_drag;
                        let read_current_value = Rc::clone(&read_current_value);
                        move |event, cx| {
                            if !event.is_primary_action() || *cx.read(edit_blocked)? {
                                return Ok(());
                            }
                            let start_value = if *cx.read(is_editing)? {
                                let raw = cx.read(input_state)?.text().to_owned();
                                let (p, s) = read_prefix_suffix(cx);
                                NumberSpec::parse(&raw, p.as_deref(), s.as_deref())
                                    .map(|v| spec.normalize(v, true))
                                    .unwrap_or(read_current_value(cx)?)
                            } else {
                                read_current_value(cx)?
                            };
                            cx.focus(focus_handle)?;
                            cx.capture_pointer();
                            cx.set(prefix_scrubbing, true)?;
                            *scrub_drag.borrow_mut() = Some(ScrubDrag {
                                pointer_id: event.pointer_id(),
                                start_x: event.sample.position.x.get(),
                                start_value,
                                moved: false,
                            });
                            Ok(())
                        }
                    })
                    .on_pointer_move({
                        let scrub_drag = Rc::clone(&scrub_drag);
                        let apply_scrub = Rc::clone(&apply_scrub);
                        move |event, cx| {
                            let Some(mut drag) = *scrub_drag.borrow() else {
                                return Ok(());
                            };
                            if drag.pointer_id != event.pointer_id() || *cx.read(edit_blocked)? {
                                return Ok(());
                            }
                            let dx = event.sample.position.x.get() - drag.start_x;
                            if !drag.moved && dx.abs() < 2.0 {
                                return Ok(());
                            }
                            drag.moved = true;
                            *scrub_drag.borrow_mut() = Some(drag);

                            let active_step = if event.sample.modifiers.shift {
                                spec.effective_large_step()
                            } else if event.sample.modifiers.alt {
                                spec.effective_fine_step()
                            } else {
                                spec.effective_step()
                            };
                            let steps = (f64::from(dx) / f64::from(sensitivity)).trunc();
                            let delta = model::clean_float(
                                steps * active_step,
                                model::implied_decimals(active_step),
                            );
                            let next = spec.step_by(drag.start_value, delta);
                            apply_scrub(cx, next, false)
                        }
                    })
                    .on_pointer_up({
                        let scrub_drag = Rc::clone(&scrub_drag);
                        let on_commit = on_commit.clone();
                        let read_current_value = Rc::clone(&read_current_value);
                        move |event, cx| {
                            if !event.is_primary_action() {
                                return Ok(());
                            }
                            let finished = {
                                let mut guard = scrub_drag.borrow_mut();
                                if guard
                                    .as_ref()
                                    .is_some_and(|d| d.pointer_id == event.pointer_id())
                                {
                                    guard.take()
                                } else {
                                    None
                                }
                            };
                            if let Some(drag) = finished {
                                cx.set(prefix_scrubbing, false)?;
                                if drag.moved {
                                    if let Some(cb) = &on_commit {
                                        cb(read_current_value(cx)?, cx)?;
                                    }
                                } else if !*cx.read(is_disabled)? {
                                    cx.focus(focus_handle)?;
                                    if select_on_focus {
                                        cx.update_in_place(
                                            input_state,
                                            TextInputState::select_all,
                                        )?;
                                    }
                                }
                            }
                            Ok(())
                        }
                    })
                    .on_pointer_cancel({
                        let scrub_drag = Rc::clone(&scrub_drag);
                        let cancel_scrub = Rc::clone(&cancel_scrub);
                        move |pointer_id, cx| {
                            let cancelled = {
                                let mut guard = scrub_drag.borrow_mut();
                                if guard.as_ref().is_some_and(|d| d.pointer_id == pointer_id) {
                                    guard.take()
                                } else {
                                    None
                                }
                            };
                            if let Some(drag) = cancelled {
                                cancel_scrub(cx, drag)?;
                            }
                            Ok(())
                        }
                    });
            } else {
                el = el.on_pointer_down(move |event, cx| {
                    if event.is_primary_action() && !*cx.read(is_disabled)? {
                        cx.focus(focus_handle)?;
                    }
                    Ok(())
                });
            }

            el.into_element()
        });

        let suffix_el: Option<AnyElement> = suffix_prop.map(|suffix_text| {
            div()
                .flex()
                .flex_shrink(0.0)
                .h_full()
                .items_center()
                .pl(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.style.suffix_padding_left)
                }))
                .pr(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.style.suffix_padding_right)
                }))
                .on_pointer_down(move |event, cx| {
                    if event.is_primary_action() && !*cx.read(is_disabled)? {
                        cx.focus(focus_handle)?;
                    }
                    Ok(())
                })
                .child(
                    text(suffix_text)
                        .whitespace_nowrap()
                        .text_color(Property::from_signal(visual, |v| v.style.suffix_fg))
                        .text_size(Property::from_signal(visual, |v| {
                            AbsoluteLength::from(v.style.suffix_font_size)
                        }))
                        .font_weight(Property::from_signal(visual, |v| {
                            v.style.suffix_font_weight
                        })),
                )
                .into_element()
        });

        let mut make_stepper_btn = |is_inc: bool,
                                    icon: crate::icon::IconSource,
                                    icon_size_px: f32,
                                    label: &'static str,
                                    hovered_sig: Signal<bool>,
                                    pressed_sig: Signal<bool>,
                                    enabled_sig: Signal<bool>| {
            let fg_sig = cx
                .derived(move |r| {
                    let v = &r.read(visual)?.style;
                    Ok(if is_inc { v.inc_fg } else { v.dec_fg })
                })
                .expect("stepper icon fg");
            let glyph = icon.render(
                &IconContext {
                    size: Property::from(Length::from(px(icon_size_px))),
                    color: fg_sig,
                },
                cx,
            );
            let step_action_btn = Rc::clone(&step_action);
            let step_delta = if is_inc {
                spec.effective_step()
            } else {
                -spec.effective_step()
            };
            let press = Pressable::new(move |cx| {
                if !*cx.read(enabled_sig)? {
                    return Ok(());
                }
                cx.focus(focus_handle)?;
                step_action_btn(cx, step_delta)
            })
            .focusable(false)
            .activate_on_enter(false)
            .activate_on_space(false)
            .pressed_signal(pressed_sig);

            div()
                .flex()
                .items_center()
                .justify_center()
                .bg(Property::from_signal(visual, move |v| {
                    Background::Fixed(if is_inc {
                        v.style.inc_bg.clone()
                    } else {
                        v.style.dec_bg.clone()
                    })
                }))
                .opacity(Property::from_signal(visual, move |v| {
                    if is_inc {
                        v.style.inc_opacity
                    } else {
                        v.style.dec_opacity
                    }
                }))
                .cursor(Property::from_signal(enabled_sig, |&ok| {
                    if ok {
                        Cursor::Pointer
                    } else {
                        Cursor::NotAllowed
                    }
                }))
                .role(Role::Button)
                .label(label)
                .disabled(Property::from_signal(enabled_sig, |&ok| !ok))
                .tab_stop(false)
                .on_hover(move |entered, cx| cx.set(hovered_sig, entered))
                .pressable(press)
                .child(glyph)
        };

        let mut inner = div()
            .w_full()
            .h_full()
            .flex()
            .flex_row()
            .items_center()
            .overflow_hidden()
            .rounded(Property::from_signal(visual, |v| {
                AbsoluteLength::from((v.style.radius - v.style.border_width).max(px(0.0)))
            }));

        if self.stepper == NumberStepperStyle::Split {
            let dec_btn = make_stepper_btn(
                false,
                resolved_icons.resolve(BuiltinIcon::Minus),
                12.0,
                "Decrement",
                dec_hovered,
                dec_pressed,
                dec_enabled,
            )
            .w(Property::from_signal(visual, |v| {
                Length::from(v.style.stepper_width)
            }))
            .h_full()
            .flex_shrink(0.0)
            .border_r(px(1.0))
            .border_style(BorderStyle::Solid)
            .border_right_color(Property::from_signal(visual, |v| {
                v.style.stepper_border_color
            }));
            inner = inner.child(dec_btn);
        }

        if let Some(prefix) = prefix_el {
            inner = inner.child(prefix);
        }
        inner = inner.child(input_area);
        if let Some(suffix) = suffix_el {
            inner = inner.child(suffix);
        }

        match self.stepper {
            NumberStepperStyle::Stacked => {
                let up_btn = make_stepper_btn(
                    true,
                    resolved_icons.resolve(BuiltinIcon::ChevronUp),
                    10.0,
                    "Increment",
                    inc_hovered,
                    inc_pressed,
                    inc_enabled,
                )
                .w_full()
                .flex_1()
                .min_h(px(0.0))
                .border_b(px(1.0))
                .border_style(BorderStyle::Solid)
                .border_bottom_color(Property::from_signal(visual, |v| {
                    v.style.stepper_border_color
                }));

                let down_btn = make_stepper_btn(
                    false,
                    resolved_icons.resolve(BuiltinIcon::ChevronDown),
                    10.0,
                    "Decrement",
                    dec_hovered,
                    dec_pressed,
                    dec_enabled,
                )
                .w_full()
                .flex_1()
                .min_h(px(0.0));

                let stepper_col = div()
                    .flex()
                    .flex_col()
                    .flex_shrink(0.0)
                    .h_full()
                    .w(Property::from_signal(visual, |v| {
                        Length::from(v.style.stepper_width)
                    }))
                    .bg(Property::from_signal(visual, |v| {
                        Background::Fixed(v.style.stepper_bg.clone())
                    }))
                    .border_l(px(1.0))
                    .border_style(BorderStyle::Solid)
                    .border_left_color(Property::from_signal(visual, |v| {
                        v.style.stepper_border_color
                    }))
                    .child(up_btn)
                    .child(down_btn);
                inner = inner.child(stepper_col);
            }
            NumberStepperStyle::Split => {
                let inc_btn = make_stepper_btn(
                    true,
                    resolved_icons.resolve(BuiltinIcon::Plus),
                    12.0,
                    "Increment",
                    inc_hovered,
                    inc_pressed,
                    inc_enabled,
                )
                .w(Property::from_signal(visual, |v| {
                    Length::from(v.style.stepper_width)
                }))
                .h_full()
                .flex_shrink(0.0)
                .border_l(px(1.0))
                .border_style(BorderStyle::Solid)
                .border_left_color(Property::from_signal(visual, |v| {
                    v.style.stepper_border_color
                }));
                inner = inner.child(inc_btn);
            }
            NumberStepperStyle::Hidden => {}
        }

        let anim_duration = cx
            .read(visual)
            .map(|v| {
                if v.animations_enabled {
                    v.style.transition_duration
                } else {
                    Duration::ZERO
                }
            })
            .unwrap_or(Duration::ZERO);
        let timing = Transition::new(anim_duration).ease_out();

        let key_bindings: Rc<[(Shortcut, NumberInputAction)]> = Rc::from(self.key_bindings);
        let wheel_enabled = self.wheel;
        let (bound_min, bound_max) = spec.canonicalize_bounds();

        let mut root = div()
            .flex()
            .flex_row()
            .items_center()
            .when(!self.full_width, |d| d.flex_shrink(0.0))
            .bind_base_style(visual, true, |v, s| {
                let st = &v.style;
                s.w(st.width)
                    .min_w(st.min_width)
                    .h(st.height)
                    .rounded(st.radius)
                    .bg(Background::Fixed(st.bg.clone()))
                    .border(st.border_width)
                    .border_style(if st.border_width.get() > 0.0 {
                        st.border_style
                    } else {
                        BorderStyle::None
                    })
                    .border_color(st.border_color)
                    .opacity(st.opacity)
                    .outline_style(st.focus_ring.style)
                    .outline_width(st.focus_ring.width)
                    .outline_offset(st.focus_ring.offset)
                    .outline_color(st.focus_ring.color)
            })
            .transition(
                [
                    TransitionProperty::BackgroundColor,
                    TransitionProperty::BorderColor,
                    TransitionProperty::Opacity,
                    TransitionProperty::OutlineColor,
                ],
                timing,
            )
            .role(Role::SpinButton)
            .label(accessible_label)
            .disabled(disabled_prop)
            .numeric_value(Property::from_signal(effective_value, |&v| v))
            .value_step(spec.effective_step())
            .semantic_actions([
                SemanticActionKind::Increment,
                SemanticActionKind::Decrement,
                SemanticActionKind::SetNumericValue,
            ])
            .key_context(key_context::NUMBER_INPUT)
            .on_hover(move |entered, cx| cx.set(hovered, entered))
            .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
            .on_frame_when(needs_text_sync, move |_, cx| {
                if *cx.read(is_editing)? || cx.read(input_state)?.preedit().is_some() {
                    return Ok(());
                }
                let target = cx.read(formatted_value)?.clone();
                set_input_text(cx, input_state, target.as_str())
            })
            .on_semantic_action({
                let step_action = Rc::clone(&step_action);
                let apply_value = Rc::clone(&apply_value);
                move |action, cx| match action {
                    SemanticAction::Increment => {
                        step_action(cx, spec.effective_step())?;
                        Ok(true)
                    }
                    SemanticAction::Decrement => {
                        step_action(cx, -spec.effective_step())?;
                        Ok(true)
                    }
                    SemanticAction::SetNumericValue(val) => {
                        apply_value(cx, *val, true)?;
                        Ok(true)
                    }
                    _ => Ok(false),
                }
            })
            .on_key_down({
                let step_action = Rc::clone(&step_action);
                let commit_draft = Rc::clone(&commit_draft);
                let revert_action = Rc::clone(&revert_action);
                move |event, cx| {
                    if *cx.read(is_disabled)? || cx.read(input_state)?.preedit().is_some() {
                        return Ok(());
                    }
                    let Some((_, action)) =
                        key_bindings.iter().rev().find(|(s, _)| s.matches(event))
                    else {
                        return Ok(());
                    };
                    match action {
                        NumberInputAction::Increment => {
                            if !*cx.read(is_read_only)? {
                                step_action(cx, spec.effective_step())?;
                                cx.prevent_default();
                            }
                        }
                        NumberInputAction::Decrement => {
                            if !*cx.read(is_read_only)? {
                                step_action(cx, -spec.effective_step())?;
                                cx.prevent_default();
                            }
                        }
                        NumberInputAction::IncrementLarge => {
                            if !*cx.read(is_read_only)? {
                                step_action(cx, spec.effective_large_step())?;
                                cx.prevent_default();
                            }
                        }
                        NumberInputAction::DecrementLarge => {
                            if !*cx.read(is_read_only)? {
                                step_action(cx, -spec.effective_large_step())?;
                                cx.prevent_default();
                            }
                        }
                        NumberInputAction::Commit => {
                            if !*cx.read(is_read_only)? {
                                commit_draft(cx, true, true)?;
                                cx.prevent_default();
                            }
                        }
                        NumberInputAction::Revert => {
                            revert_action(cx)?;
                            cx.prevent_default();
                        }
                    }
                    Ok(())
                }
            })
            .on_scroll({
                let step_action = Rc::clone(&step_action);
                move |event, cx| {
                    if !wheel_enabled || !*cx.read(focused)? || *cx.read(edit_blocked)? {
                        cx.propagate();
                        return Ok(());
                    }
                    let dy = event.delta.y.get();
                    if dy.abs() <= f32::EPSILON {
                        cx.propagate();
                        return Ok(());
                    }
                    let step = if event.pointer.sample.modifiers.shift {
                        spec.effective_large_step()
                    } else {
                        spec.effective_step()
                    };
                    let delta = if dy < 0.0 { step } else { -step };
                    step_action(cx, delta)
                }
            })
            .child(inner);

        if let (Some(lo), Some(hi)) = (bound_min, bound_max) {
            root = root.value_range(lo, hi);
        }

        root.style().refine(&self.user_style);
        if let Some(decorator) = self.decorator {
            return decorator(root, cx).unwrap_or_else(|_| div().into_element());
        }
        root.into_element()
    }
}

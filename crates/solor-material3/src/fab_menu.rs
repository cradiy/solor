//! Expandable [`FabMenu`] widget styled through the `"fab_menu"` recipe.
//!
//! Uses damped spring physics to morph the trigger corner radius, rotate `+` 45 degrees into `×`,
//! and cascade staggered action items upward above the trigger without shifting surrounding layout.
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use anyhow::Result;
use solor::{
    AbsoluteLength, Context, Fill, IntoElement, Length, ReadContext, Render, Rgba, SharedString,
    Signal, Styled, div, px, rgb,
    semantics::Role,
    style::{Background, BorderStyle, BoxShadow, Cursor, PointerEvents, Property, Transform},
    text,
};

use solor_widgets::{
    FeedbackLayer, FeedbackSpec, IconContext, IconSource, Interactive, Pressable, Resolved, State,
    StateSelector, StyleValue, ThemeRuntime, ThemeScope, Token, resolve_runtime,
    resolve_scope_stack,
};

type ActionCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;

const TRIGGER_STIFFNESS: f32 = 420.0;
const TRIGGER_DAMPING_RATIO: f32 = 0.72;
const ITEM_STIFFNESS: f32 = 460.0;
const ITEM_DAMPING_RATIO: f32 = 0.78;
const OPEN_STAGGER_SECS: f32 = 0.032;
const CLOSE_STAGGER_SECS: f32 = 0.020;

#[derive(Clone, Copy, Debug, Default)]
struct SpringState {
    pos: f32,
    vel: f32,
}

impl SpringState {
    fn step(&mut self, target: f32, dt: f32, stiffness: f32, damping_ratio: f32) -> bool {
        let damping = 2.0 * damping_ratio * stiffness.sqrt();
        let substeps = ((dt / 0.008).ceil() as usize).clamp(1, 8);
        let h = dt / substeps as f32;
        for _ in 0..substeps {
            let accel = -stiffness * (self.pos - target) - damping * self.vel;
            self.vel += accel * h;
            self.pos += self.vel * h;
        }
        if (self.pos - target).abs() < 0.0015 && self.vel.abs() < 0.004 {
            self.pos = target;
            self.vel = 0.0;
            false
        } else {
            true
        }
    }
}

struct FabMotionState {
    last_open: bool,
    last_time: Option<Duration>,
    toggle_time: Option<Duration>,
    trigger: SpringState,
    items: Vec<SpringState>,
}

/// A single action rendered above the trigger when [`FabMenu`] is expanded.
#[derive(Clone)]
pub struct FabMenuItem {
    label: SharedString,
    icon: Option<IconSource>,
    on_press: Option<ActionCallback>,
}

impl FabMenuItem {
    /// Creates a FAB menu item with its visible `label`.
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            icon: None,
            on_press: None,
        }
    }

    /// Adds a leading monochrome icon to this menu item.
    pub fn icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Registers a callback invoked when this menu item is activated.
    pub fn on_press(mut self, f: impl Fn(&mut Context<'_>) -> Result<()> + 'static) -> Self {
        self.on_press = Some(Rc::new(f));
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
struct FabTriggerVisual {
    size: f32,
    radius: f32,
    angle: f32,
    bg: Rgba,
    fg: Rgba,
    shadows: Rc<[BoxShadow]>,
    outline_style: BorderStyle,
    outline_width: AbsoluteLength,
    outline_offset: AbsoluteLength,
    outline_color: Rgba,
    feedback: FeedbackSpec,
    animations_enabled: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct FabItemVisual {
    height: f32,
    pad_x: f32,
    gap: f32,
    radius: f32,
    bg: Rgba,
    border_width: f32,
    border_color: Rgba,
    fg: Rgba,
    font_size: f32,
    font_weight: u16,
    shadows: Rc<[BoxShadow]>,
    feedback: FeedbackSpec,
}

#[allow(clippy::too_many_arguments)]
fn compute_trigger_visual(
    r: &ReadContext<'_>,
    runtime: ThemeRuntime,
    scopes: &[ThemeScope],
    is_open: bool,
    progress: f32,
    hovered: bool,
    pressed: bool,
    focus_visible: bool,
) -> Result<FabTriggerVisual> {
    let state = r.read(runtime.state_signal())?;
    let animations_enabled = !state.reduced_motion;
    let p = if animations_enabled {
        progress
    } else if is_open {
        1.0
    } else {
        0.0
    };
    let ctx = state.resolve_context(scopes, &[]).ok();
    let tok = |name: &str, def: Rgba| -> Rgba {
        ctx.as_ref()
            .and_then(|c| c.resolve(&StyleValue::from(Token::<Rgba>::new(name))).ok())
            .unwrap_or(def)
    };
    let fallback_bg = if pressed {
        tok("primary_pressed", rgb(0x1b4f9c))
    } else if hovered {
        tok("primary_hover", rgb(0x2158ad))
    } else {
        tok("primary", rgb(0x2866c7))
    };
    let fallback_fg = tok("on_primary", rgb(0xffffff));
    let (fb_style, fb_width, fb_offset, fb_color) = if focus_visible {
        (
            BorderStyle::Solid,
            px(2.0).into(),
            px(2.0).into(),
            tok("focus", rgb(0x2866c7)),
        )
    } else {
        (
            BorderStyle::None,
            px(0.0).into(),
            px(0.0).into(),
            Rgba::new(0, 0, 0, 0),
        )
    };
    let fallback = FabTriggerVisual {
        size: 48.0,
        radius: 12.0 + 2.0 * p.clamp(0.0, 1.0),
        angle: 45.0 * p,
        bg: fallback_bg,
        fg: fallback_fg,
        shadows: Rc::from([]),
        outline_style: fb_style,
        outline_width: fb_width,
        outline_offset: fb_offset,
        outline_color: fb_color,
        feedback: FeedbackSpec::default(),
        animations_enabled,
    };
    let (Ok(recipe), Some(ctx)) = (state.styles.recipe("fab_menu"), ctx.as_ref()) else {
        return Ok(fallback);
    };
    let mut open_sel = StateSelector::default();
    open_sel.0.insert(State::Selected);
    let mut active_sel = StateSelector::default();
    if is_open {
        active_sel.0.insert(State::Selected);
    }
    if hovered {
        active_sel.0.insert(State::Hovered);
    }
    if pressed {
        active_sel.0.insert(State::Pressed);
    }
    if focus_visible {
        active_sel.0.insert(State::FocusVisible);
    }
    let (Ok(rest), Ok(opened), Ok(active)) = (
        recipe.resolve_layers(None, &[], ctx, &StateSelector::default(), Some("trigger")),
        recipe.resolve_layers(None, &[], ctx, &open_sel, Some("trigger")),
        recipe.resolve_layers(None, &[], ctx, &active_sel, Some("trigger")),
    ) else {
        return Ok(fallback);
    };
    let size = rest.width.px_or(56.0).get();
    let rest_r = rest.radius.px_or(12.0).get();
    let open_r = opened.radius.px_or(rest_r).get();
    let base_r = rest_r + (open_r - rest_r) * p.clamp(0.0, 1.15);
    let radius = if pressed && !is_open {
        active.radius.px_or(rest_r).get()
    } else {
        base_r.clamp(8.0, size * 0.5)
    };
    let shadows = match &active.shadows {
        Resolved::Value(s) => Rc::clone(s),
        Resolved::Clear | Resolved::Unset => Rc::from([]),
    };
    let (outline_style, outline_width, outline_offset, outline_color) =
        active.focus_ring(focus_visible, false);
    let state_opacity = match active.state_layer_opacity {
        Resolved::Value(o) => o,
        Resolved::Clear | Resolved::Unset => 0.0,
    };
    let feedback = FeedbackSpec {
        color: active.state_layer_color.color_or(Rgba::new(0, 0, 0, 0)),
        state_opacity,
        ripple: active.ripple,
        radius: px(radius).into(),
        animations_enabled,
    };
    Ok(FabTriggerVisual {
        size,
        radius,
        angle: 45.0 * p,
        bg: active.background.color_or(fallback_bg),
        fg: active.foreground.color_or(fallback_fg),
        shadows,
        outline_style,
        outline_width,
        outline_offset,
        outline_color,
        feedback,
        animations_enabled,
    })
}

fn compute_item_visual(
    r: &ReadContext<'_>,
    runtime: ThemeRuntime,
    scopes: &[ThemeScope],
    hovered: bool,
    pressed: bool,
) -> Result<FabItemVisual> {
    let state = r.read(runtime.state_signal())?;
    let ctx = state.resolve_context(scopes, &[]).ok();
    let tok = |name: &str, def: Rgba| -> Rgba {
        ctx.as_ref()
            .and_then(|c| c.resolve(&StyleValue::from(Token::<Rgba>::new(name))).ok())
            .unwrap_or(def)
    };
    let fallback_bg = if pressed {
        tok("fill_pressed", rgb(0xe5e7eb))
    } else if hovered {
        tok("fill_hover", rgb(0xf3f4f6))
    } else {
        tok("surface_raised", rgb(0xffffff))
    };
    let fallback_border = tok("edge", rgb(0xdadce0));
    let fallback_fg = tok("foreground", rgb(0x1f2328));
    let fallback = FabItemVisual {
        height: 38.0,
        pad_x: 14.0,
        gap: 8.0,
        radius: 8.0,
        bg: fallback_bg,
        border_width: 1.0,
        border_color: fallback_border,
        fg: fallback_fg,
        font_size: 14.0,
        font_weight: 500,
        shadows: Rc::from([]),
        feedback: FeedbackSpec::default(),
    };
    let (Ok(recipe), Some(ctx)) = (state.styles.recipe("fab_menu"), ctx.as_ref()) else {
        return Ok(fallback);
    };
    let mut sel = StateSelector::default();
    if hovered {
        sel.0.insert(State::Hovered);
    }
    if pressed {
        sel.0.insert(State::Pressed);
    }
    let Ok(item) = recipe.resolve_layers(None, &[], ctx, &sel, Some("item")) else {
        return Ok(fallback);
    };
    let radius = item.radius.px_or(8.0).get();
    let shadows = match &item.shadows {
        Resolved::Value(s) => Rc::clone(s),
        Resolved::Clear | Resolved::Unset => Rc::from([]),
    };
    let state_opacity = match item.state_layer_opacity {
        Resolved::Value(o) => o,
        Resolved::Clear | Resolved::Unset => 0.0,
    };
    let feedback = FeedbackSpec {
        color: item.state_layer_color.color_or(Rgba::new(0, 0, 0, 0)),
        state_opacity,
        ripple: item.ripple,
        radius: px(radius).into(),
        animations_enabled: !state.reduced_motion,
    };
    Ok(FabItemVisual {
        height: item.height.px_or(38.0).get(),
        pad_x: item.padding_left.px_or(14.0).get(),
        gap: item.gap.px_or(8.0).get(),
        radius,
        bg: item.background.color_or(fallback_bg),
        border_width: item.border_width.px_or(0.0).get(),
        border_color: item.border_color.color_or(Rgba::new(0, 0, 0, 0)),
        fg: item.foreground.color_or(fallback_fg),
        font_size: item.font_size.px_or(14.0).get(),
        font_weight: item.font_weight.unwrap_or(500),
        shadows,
        feedback,
    })
}

/// Expandable Floating Action Button menu adapting to the active design pack (`"fab_menu"` recipe).
pub struct FabMenu {
    open: Signal<bool>,
    trigger_label: SharedString,
    items: Vec<FabMenuItem>,
    theme: Option<ThemeRuntime>,
}

impl FabMenu {
    /// Creates an expandable FAB menu controlled by `open`.
    pub fn new(open: Signal<bool>, items: impl IntoIterator<Item = FabMenuItem>) -> Self {
        Self {
            open,
            trigger_label: SharedString::from_static("+"),
            items: items.into_iter().collect(),
            theme: None,
        }
    }

    /// Sets the glyph shown on the FAB trigger (defaults to `"+"`, which rotates 45° into `×`).
    pub fn trigger_label(mut self, label: impl Into<SharedString>) -> Self {
        self.trigger_label = label.into();
        self
    }

    /// Binds this FAB menu to an explicit [`ThemeRuntime`].
    pub fn theme(mut self, theme: ThemeRuntime) -> Self {
        self.theme = Some(theme);
        self
    }
}

impl Render for FabMenu {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let open_sig = self.open;
        let initial_open = *cx.read(open_sig).unwrap_or(&false);
        let initial_p = if initial_open { 1.0_f32 } else { 0.0_f32 };
        let item_count = self.items.len();

        let trigger_progress = cx.signal(initial_p);
        let item_progresses: Vec<Signal<f32>> =
            (0..item_count).map(|_| cx.signal(initial_p)).collect();
        let settled_open = cx.signal(initial_open);

        let fab_hovered = cx.signal(false);
        let fab_pressed = cx.signal(false);
        let fab_focus = cx.signal(false);
        let scopes_trig = Rc::clone(&ancestor_scopes);
        let trigger_visual = cx
            .derived(move |r| {
                compute_trigger_visual(
                    r,
                    runtime,
                    &scopes_trig,
                    *r.read(open_sig)?,
                    *r.read(trigger_progress)?,
                    *r.read(fab_hovered)?,
                    *r.read(fab_pressed)?,
                    *r.read(fab_focus)?,
                )
            })
            .expect("fab trigger visual");
        let initial_trig = cx.read(trigger_visual).expect("trigger visual").clone();

        let anim_active = cx
            .derived(move |r| {
                let want_open = *r.read(open_sig)?;
                if !r.read(trigger_visual)?.animations_enabled {
                    return Ok(false);
                }
                let target = if want_open { 1.0_f32 } else { 0.0_f32 };
                if *r.read(settled_open)? != want_open {
                    return Ok(true);
                }
                Ok((*r.read(trigger_progress)? - target).abs() > 0.001)
            })
            .expect("fab menu anim active");

        let motion = Rc::new(RefCell::new(FabMotionState {
            last_open: initial_open,
            last_time: None,
            toggle_time: None,
            trigger: SpringState {
                pos: initial_p,
                vel: 0.0,
            },
            items: vec![
                SpringState {
                    pos: initial_p,
                    vel: 0.0,
                };
                item_count
            ],
        }));
        let last_reduced_open = Rc::new(Cell::new(initial_open));

        let fab_fb_spec = cx
            .derived(move |r| Ok(r.read(trigger_visual)?.feedback))
            .ok();
        let fab_feedback =
            fab_fb_spec.and_then(|spec| FeedbackLayer::mount(cx, spec, fab_pressed).ok());

        let trigger_press = Pressable::new(move |cx| {
            let next = !*cx.read(open_sig)?;
            cx.set(open_sig, next)
        })
        .pressed_signal(fab_pressed);

        let mut trigger = div()
            .relative()
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center()
            .w(Property::from_signal(trigger_visual, |v| {
                Length::from(px(v.size))
            }))
            .h(Property::from_signal(trigger_visual, |v| {
                Length::from(px(v.size))
            }))
            .rounded(Property::from_signal(trigger_visual, |v| {
                AbsoluteLength::from(px(v.radius))
            }))
            .bg(Property::from_signal(trigger_visual, |v| {
                Background::Fixed(Fill::Solid(v.bg))
            }))
            .shadow(Property::from_signal(trigger_visual, |v| {
                Rc::clone(&v.shadows)
            }))
            .outline_style(Property::from_signal(trigger_visual, |v| v.outline_style))
            .outline_width(Property::from_signal(trigger_visual, |v| v.outline_width))
            .outline_offset(Property::from_signal(trigger_visual, |v| v.outline_offset))
            .outline_color(Property::from_signal(trigger_visual, |v| v.outline_color))
            .cursor(Cursor::Pointer)
            .role(Role::Button)
            .label(Property::from_signal(open_sig, |o| {
                if *o {
                    SharedString::from_static("Close menu")
                } else {
                    SharedString::from_static("Open actions")
                }
            }))
            .tab_stop(true)
            .on_hover(move |entered, cx| cx.set(fab_hovered, entered))
            .on_focus_visible(move |visible, cx| cx.set(fab_focus, visible))
            .pressable(trigger_press);

        if let Some(layer) = fab_feedback {
            trigger = layer.attach_pointer(trigger);
            trigger = layer.attach_layers(trigger, initial_trig.animations_enabled);
        }

        trigger = trigger.child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .transform(Property::from_signal(trigger_visual, |v| {
                    Rc::from([Transform::RotateDegrees(v.angle)])
                }))
                .child(
                    text(self.trigger_label)
                        .whitespace_nowrap()
                        .text_size(px(22.0))
                        .font_weight(500)
                        .text_color(Property::from_signal(trigger_visual, |v| v.fg)),
                ),
        );

        let mut stack = div()
            .absolute()
            .bottom(Property::from_signal(trigger_visual, |v| {
                Length::from(px(v.size + 10.0))
            }))
            .right(px(0.0))
            .w(px(220.0))
            .flex()
            .flex_col()
            .items_end()
            .gap(px(8.0))
            .pointer_events(Property::from_signal(open_sig, |o| {
                if *o {
                    PointerEvents::Auto
                } else {
                    PointerEvents::None
                }
            }));

        let anim_enabled = initial_trig.animations_enabled;
        for (idx, item) in self.items.into_iter().enumerate() {
            let p_sig = item_progresses[idx];
            let hovered = cx.signal(false);
            let pressed = cx.signal(false);
            let scopes_item = Rc::clone(&ancestor_scopes);
            let item_visual = cx
                .derived(move |r| {
                    compute_item_visual(
                        r,
                        runtime,
                        &scopes_item,
                        *r.read(hovered)?,
                        *r.read(pressed)?,
                    )
                })
                .expect("fab item visual");
            let item_motion = cx
                .derived(move |r| {
                    let enabled = r.read(trigger_visual)?.animations_enabled;
                    let is_open = *r.read(open_sig)?;
                    let p = if enabled {
                        *r.read(p_sig)?
                    } else if is_open {
                        1.0
                    } else {
                        0.0
                    };
                    let opacity = p.clamp(0.0, 1.0);
                    let ty = (1.0 - p) * 22.0;
                    let scale = (0.84 + 0.16 * p).max(0.01);
                    let interactive = is_open && opacity > 0.25;
                    let transforms: Rc<[Transform]> = Rc::from([
                        Transform::Translate(Length::from(px(0.0)), Length::from(px(ty))),
                        Transform::Scale(scale, scale),
                    ]);
                    Ok((opacity, transforms, interactive))
                })
                .expect("fab item motion");

            let fb_spec = cx.derived(move |r| Ok(r.read(item_visual)?.feedback)).ok();
            let fb = fb_spec.and_then(|s| FeedbackLayer::mount(cx, s, pressed).ok());

            let on_press = item.on_press;
            let press = Pressable::new(move |cx| {
                if !*cx.read(open_sig)? {
                    return Ok(());
                }
                cx.set(open_sig, false)?;
                if let Some(cb) = &on_press {
                    cb(cx)?;
                }
                Ok(())
            })
            .pressed_signal(pressed);

            let label = item.label.clone();
            let mut pill = div()
                .relative()
                .overflow_hidden()
                .flex()
                .flex_row()
                .flex_shrink(0.0)
                .items_center()
                .h(Property::from_signal(item_visual, |v| {
                    Length::from(px(v.height))
                }))
                .px(Property::from_signal(item_visual, |v| {
                    AbsoluteLength::from(px(v.pad_x))
                }))
                .gap(Property::from_signal(item_visual, |v| {
                    AbsoluteLength::from(px(v.gap))
                }))
                .rounded(Property::from_signal(item_visual, |v| {
                    AbsoluteLength::from(px(v.radius))
                }))
                .bg(Property::from_signal(item_visual, |v| {
                    Background::Fixed(Fill::Solid(v.bg))
                }))
                .border(Property::from_signal(item_visual, |v| {
                    AbsoluteLength::from(px(v.border_width))
                }))
                .border_style(BorderStyle::Solid)
                .border_color(Property::from_signal(item_visual, |v| v.border_color))
                .shadow(Property::from_signal(item_visual, |v| {
                    Rc::clone(&v.shadows)
                }))
                .opacity(Property::from_signal(item_motion, |m| m.0))
                .transform(Property::from_signal(item_motion, |m| Rc::clone(&m.1)))
                .pointer_events(Property::from_signal(item_motion, |m| {
                    if m.2 {
                        PointerEvents::Auto
                    } else {
                        PointerEvents::None
                    }
                }))
                .cursor(Cursor::Pointer)
                .role(Role::Button)
                .label(label.clone())
                .tab_stop(Property::from_signal(open_sig, |o| *o))
                .on_hover(move |entered, cx| cx.set(hovered, entered))
                .pressable(press);

            if let Some(layer) = fb {
                pill = layer.attach_pointer(pill);
                pill = layer.attach_layers(pill, anim_enabled);
            }

            if let Some(icon) = item.icon {
                let icon_fg = cx
                    .derived(move |r| Ok(r.read(item_visual)?.fg))
                    .expect("fab item icon fg");
                let icon_ctx = IconContext {
                    size: Property::from(Length::from(px(18.0))),
                    color: icon_fg,
                };
                pill = pill.child(icon.render(&icon_ctx, cx));
            }

            pill = pill.child(
                text(label)
                    .whitespace_nowrap()
                    .text_size(Property::from_signal(item_visual, |v| {
                        AbsoluteLength::from(px(v.font_size))
                    }))
                    .font_weight(Property::from_signal(item_visual, |v| v.font_weight))
                    .text_color(Property::from_signal(item_visual, |v| v.fg)),
            );
            stack = stack.child(pill);
        }

        div()
            .relative()
            .w(Property::from_signal(trigger_visual, |v| {
                Length::from(px(v.size))
            }))
            .h(Property::from_signal(trigger_visual, |v| {
                Length::from(px(v.size))
            }))
            .child(stack)
            .child(trigger)
            .on_frame_when(anim_active, move |now, cx| {
                let want_open = *cx.read(open_sig)?;
                let target = if want_open { 1.0_f32 } else { 0.0_f32 };
                let mut m = motion.borrow_mut();

                if m.last_open != want_open {
                    m.last_open = want_open;
                    m.toggle_time = Some(now);
                    m.last_time = Some(now);
                    last_reduced_open.set(want_open);
                }

                let dt = m
                    .last_time
                    .map(|prev| now.saturating_sub(prev).as_secs_f32().clamp(0.001, 0.05))
                    .unwrap_or(1.0 / 60.0);
                m.last_time = Some(now);
                let since_toggle = m
                    .toggle_time
                    .map(|t| now.saturating_sub(t).as_secs_f32())
                    .unwrap_or(0.0);

                let mut any_moving =
                    m.trigger
                        .step(target, dt, TRIGGER_STIFFNESS, TRIGGER_DAMPING_RATIO);
                cx.set(trigger_progress, m.trigger.pos)?;

                let n = m.items.len();
                for i in 0..n {
                    let delay = if want_open {
                        (n.saturating_sub(1).saturating_sub(i)) as f32 * OPEN_STAGGER_SECS
                    } else {
                        i as f32 * CLOSE_STAGGER_SECS
                    };
                    if since_toggle >= delay {
                        if m.items[i].step(target, dt, ITEM_STIFFNESS, ITEM_DAMPING_RATIO) {
                            any_moving = true;
                        }
                    } else {
                        any_moving = true;
                    }
                    cx.set(item_progresses[i], m.items[i].pos)?;
                }

                if !any_moving {
                    m.last_time = None;
                    cx.set(settled_open, want_open)?;
                }
                Ok(())
            })
    }
}

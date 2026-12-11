//! Expandable [`FabMenu`] widget styled for Material 3 Expressive.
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
    Context, Fill, IntoElement, Length, Render, Rgba, SharedString, Signal, Styled, div, px,
    semantics::Role,
    style::{
        Background, BorderStyle, BoxShadow, Cursor, PointerEvents, Property, StyleRefinement,
        Transform,
    },
    text,
};
use solor_widgets::{
    FeedbackSpec, FocusRingStyle, IconContext, IconSource, Interactive, LazyFeedback, Pressable,
    RippleMode, ThemePalette, WidgetThemeRuntime, color_mix, color_with_alpha,
    resolve_widget_theme,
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
    focus_ring: FocusRingStyle,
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

fn fab_shadows(shadow: Rgba, high: bool) -> Rc<[BoxShadow]> {
    if high {
        Rc::from([
            BoxShadow {
                x: px(0.0).into(),
                y: px(4.0).into(),
                blur: px(8.0).into(),
                spread: px(3.0).into(),
                color: color_with_alpha(shadow, 0.15),
                inset: false,
            },
            BoxShadow {
                x: px(0.0).into(),
                y: px(1.0).into(),
                blur: px(3.0).into(),
                spread: px(0.0).into(),
                color: color_with_alpha(shadow, 0.30),
                inset: false,
            },
        ])
    } else {
        Rc::from([
            BoxShadow {
                x: px(0.0).into(),
                y: px(2.0).into(),
                blur: px(6.0).into(),
                spread: px(2.0).into(),
                color: color_with_alpha(shadow, 0.14),
                inset: false,
            },
            BoxShadow {
                x: px(0.0).into(),
                y: px(1.0).into(),
                blur: px(2.0).into(),
                spread: px(0.0).into(),
                color: color_with_alpha(shadow, 0.28),
                inset: false,
            },
        ])
    }
}

/// Expandable Floating Action Button menu styled for Material 3 Expressive.
pub struct FabMenu {
    open: Signal<bool>,
    trigger_label: SharedString,
    items: Vec<FabMenuItem>,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
}

impl FabMenu {
    /// Creates an expandable FAB menu controlled by `open`.
    pub fn new(open: Signal<bool>, items: impl IntoIterator<Item = FabMenuItem>) -> Self {
        Self {
            open,
            trigger_label: SharedString::from_static("+"),
            items: items.into_iter().collect(),
            theme: None,
            user_style: StyleRefinement::default(),
        }
    }

    /// Sets the glyph shown on the FAB trigger (defaults to `"+"`, which rotates 45° into `×`).
    pub fn trigger_label(mut self, label: impl Into<SharedString>) -> Self {
        self.trigger_label = label.into();
        self
    }

    /// Binds this FAB menu to an explicit [`WidgetThemeRuntime`].
    pub fn theme(mut self, theme: WidgetThemeRuntime) -> Self {
        self.theme = Some(theme);
        self
    }
}

impl Styled for FabMenu {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for FabMenu {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_runtime = resolve_widget_theme(cx, self.theme);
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

        let trigger_visual = cx
            .derived(move |r| {
                let (palette, reduced_motion) = match theme_runtime {
                    Some(rt) => {
                        let st = r.read(rt.state_signal())?;
                        (st.theme.palette(), st.reduced_motion)
                    }
                    None => (ThemePalette::default(), false),
                };
                let animations_enabled = !reduced_motion;
                let is_open = *r.read(open_sig)?;
                let progress = *r.read(trigger_progress)?;
                let hovered = *r.read(fab_hovered)?;
                let pressed = *r.read(fab_pressed)?;
                let focused = *r.read(fab_focus)?;
                let p = if animations_enabled {
                    progress
                } else if is_open {
                    1.0
                } else {
                    0.0
                };
                let size = 56.0_f32;
                let rest_r = 16.0_f32;
                let open_r = 28.0_f32;
                let base_r = rest_r + (open_r - rest_r) * p.clamp(0.0, 1.15);
                let radius = if pressed && !is_open {
                    12.0
                } else {
                    base_r.clamp(8.0, size * 0.5)
                };
                let bg = palette.primary;
                let fg = palette.on_primary;
                let state_opacity = if pressed {
                    0.10
                } else if hovered {
                    0.08
                } else {
                    0.0
                };
                Ok(FabTriggerVisual {
                    size,
                    radius,
                    angle: 45.0 * p,
                    bg,
                    fg,
                    shadows: fab_shadows(palette.shadow, true),
                    focus_ring: if focused {
                        FocusRingStyle::solid(palette.focus_ring, px(3.0), px(2.0))
                    } else {
                        FocusRingStyle::NONE
                    },
                    feedback: FeedbackSpec {
                        color: fg,
                        state_opacity,
                        ripple: Some(RippleMode::Bounded),
                        radius: px(radius).into(),
                        animations_enabled,
                    },
                    animations_enabled,
                })
            })
            .expect("fab trigger visual");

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

        let fab_feedback = LazyFeedback::new(cx);
        let fab_feedback_down = fab_feedback.clone();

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
            .bind_base_style(trigger_visual, true, |v, s| {
                s.w(px(v.size))
                    .h(px(v.size))
                    .rounded(px(v.radius))
                    .bg(Background::Fixed(Fill::Solid(v.bg)))
                    .shadow(Rc::clone(&v.shadows))
                    .outline_style(v.focus_ring.style)
                    .outline_width(v.focus_ring.width)
                    .outline_offset(v.focus_ring.offset)
                    .outline_color(v.focus_ring.color)
            })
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
            .on_pointer_down(move |event, cx| {
                if event.is_primary_action() {
                    let spec = cx.read(trigger_visual)?.feedback;
                    fab_feedback_down.begin(spec, Some(event.local_position()), cx)?;
                }
                Ok(())
            })
            .pressable(trigger_press);

        trigger = fab_feedback.attach(
            trigger,
            trigger_visual,
            |v| v.feedback,
            move |cx| Ok(*cx.read(fab_pressed)?),
            cx,
        );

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
                        .bind_base_style(trigger_visual, false, |v, s| s.text_color(v.fg)),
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

        for (idx, item) in self.items.into_iter().enumerate() {
            let p_sig = item_progresses[idx];
            let hovered = cx.signal(false);
            let pressed = cx.signal(false);
            let item_visual = cx
                .derived(move |r| {
                    let (palette, reduced_motion) = match theme_runtime {
                        Some(rt) => {
                            let st = r.read(rt.state_signal())?;
                            (st.theme.palette(), st.reduced_motion)
                        }
                        None => (ThemePalette::default(), false),
                    };
                    let hov = *r.read(hovered)?;
                    let prs = *r.read(pressed)?;
                    let base_bg = palette.primary_subtle;
                    let fg = palette.foreground;
                    let bg = if prs {
                        color_mix(base_bg, fg, 0.10)
                    } else if hov {
                        color_mix(base_bg, fg, 0.06)
                    } else {
                        base_bg
                    };
                    let radius = 999.0_f32;
                    Ok(FabItemVisual {
                        height: 44.0,
                        pad_x: 18.0,
                        gap: 10.0,
                        radius,
                        bg,
                        border_width: 0.0,
                        border_color: Rgba::new(0, 0, 0, 0),
                        fg,
                        font_size: 14.0,
                        font_weight: 500,
                        shadows: fab_shadows(palette.shadow, false),
                        feedback: FeedbackSpec {
                            color: fg,
                            state_opacity: if prs {
                                0.10
                            } else if hov {
                                0.08
                            } else {
                                0.0
                            },
                            ripple: Some(RippleMode::Bounded),
                            radius: px(radius).into(),
                            animations_enabled: !reduced_motion,
                        },
                    })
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

            let fb = LazyFeedback::new(cx);
            let fb_down = fb.clone();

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
                .bind_base_style(item_visual, true, |v, s| {
                    s.h(px(v.height))
                        .px(px(v.pad_x))
                        .gap(px(v.gap))
                        .rounded(px(v.radius))
                        .bg(Background::Fixed(Fill::Solid(v.bg)))
                        .border(px(v.border_width))
                        .border_style(if v.border_width > 0.0 {
                            BorderStyle::Solid
                        } else {
                            BorderStyle::None
                        })
                        .border_color(v.border_color)
                        .shadow(Rc::clone(&v.shadows))
                })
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
                .on_pointer_down(move |event, cx| {
                    if event.is_primary_action() {
                        let spec = cx.read(item_visual)?.feedback;
                        fb_down.begin(spec, Some(event.local_position()), cx)?;
                    }
                    Ok(())
                })
                .pressable(press);

            pill = fb.attach(
                pill,
                item_visual,
                |v| v.feedback,
                move |cx| Ok(*cx.read(pressed)?),
                cx,
            );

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

            pill = pill.child(text(label).whitespace_nowrap().bind_base_style(
                item_visual,
                true,
                |v, s| {
                    s.text_size(px(v.font_size))
                        .font_weight(v.font_weight)
                        .text_color(v.fg)
                },
            ));
            stack = stack.child(pill);
        }

        let mut root = div()
            .relative()
            .bind_base_style(trigger_visual, true, |v, s| s.w(px(v.size)).h(px(v.size)))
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
            });

        root.style().refine(&self.user_style);
        root
    }
}

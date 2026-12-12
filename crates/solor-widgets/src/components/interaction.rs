//! Shared interactive feedback layers: state layer overlay and multi-wave ink ripple.
use std::{cell::RefCell, rc::Rc, time::Duration};

use anyhow::Result;
use smallvec::SmallVec;
use solor::{
    AbsoluteLength, Context, Div, Fill, PaintContext, Rgba, Signal, Styled, Transition,
    TransitionProperty, div,
    layout::Origin,
    px,
    style::{Background, PointerEvents, Property},
};

use crate::style::RippleMode;

const EXPAND_DURATION: Duration = Duration::from_millis(240);
const MIN_VISIBLE_DURATION: Duration = Duration::from_millis(120);
const FADE_OUT_DURATION: Duration = Duration::from_millis(150);
const MAX_WAVES: usize = 4;
const RIPPLE_PEAK_ALPHA: f32 = 0.12;
const UNBOUNDED_HALO_DIAMETER: f32 = 40.0;

/// Declarative feedback parameters resolved from a widget's computed style.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FeedbackSpec {
    /// Ink color for both the state layer and ripple waves (typically the `on_*` role).
    pub color: Rgba,
    /// Target opacity of the steady state layer (`0.0` at rest, `0.08` hover, `0.10` focus/press).
    pub state_opacity: f32,
    /// Ripple mode (`None` disables ripple waves).
    pub ripple: Option<RippleMode>,
    /// Corner radius used to clip bounded state layers and ripples.
    pub radius: AbsoluteLength,
    /// Whether motion is enabled (false under reduced motion).
    pub animations_enabled: bool,
}

impl Default for FeedbackSpec {
    fn default() -> Self {
        Self {
            color: Rgba::new(0, 0, 0, 0),
            state_opacity: 0.0,
            ripple: None,
            radius: px(0.0).into(),
            animations_enabled: false,
        }
    }
}

impl FeedbackSpec {
    fn state_fill(self) -> Fill {
        let mut color = self.color;
        color.alpha = (f32::from(color.alpha) * self.state_opacity.clamp(0.0, 1.0)).round() as u8;
        Fill::Solid(color)
    }

    pub(crate) fn has_state_layer(self) -> bool {
        self.color.alpha > 0 && self.state_opacity > 0.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Wave {
    center: Option<Origin>,
    started: Option<Duration>,
    released: Option<Duration>,
    held: bool,
    radius: f32,
    opacity: f32,
}

type Waves = SmallVec<[Wave; MAX_WAVES]>;

/// Cloneable trigger handle that starts a new ripple wave on pointer press or key activation.
#[derive(Clone, Copy)]
pub struct RippleTrigger {
    waves: Signal<Waves>,
    spec: Signal<FeedbackSpec>,
}

impl RippleTrigger {
    /// Starts a new ripple wave centered at `center` (`None` centers on the element).
    pub fn begin(self, center: Option<Origin>, cx: &mut Context<'_>) -> Result<()> {
        let spec = *cx.read(self.spec)?;
        if spec.ripple.is_none() || !spec.animations_enabled || spec.color.alpha == 0 {
            return Ok(());
        }
        let mut waves = cx.read(self.waves)?.clone();
        for wave in &mut waves {
            wave.held = false;
        }
        if waves.len() >= MAX_WAVES {
            waves.remove(0);
        }
        waves.push(Wave {
            center,
            started: None,
            released: None,
            held: true,
            radius: 0.0,
            opacity: 1.0,
        });
        cx.set(self.waves, waves)
    }
}

/// Mounted state-layer and multi-wave ripple controller attached to an interactive control.
pub struct FeedbackLayer {
    /// Trigger handle for starting waves from pointer or keyboard handlers.
    pub trigger: RippleTrigger,
    spec: Signal<FeedbackSpec>,
    waves: Signal<Waves>,
    pressed: Signal<bool>,
    has_waves: Signal<bool>,
    running: Signal<bool>,
    has_state_surface: Signal<bool>,
}

impl FeedbackLayer {
    /// Mounts reactive signals for the state layer and multi-wave ripple.
    pub fn mount(
        cx: &mut Context<'_>,
        spec: Signal<FeedbackSpec>,
        pressed: Signal<bool>,
    ) -> Result<Self> {
        let waves = cx.signal(Waves::new());
        let has_waves = cx.derived(move |r| Ok(!r.read(waves)?.is_empty()))?;
        let running = cx.derived(move |r| {
            let active = r.read(waves)?;
            if active.is_empty() {
                return Ok(false);
            }
            let current = *r.read(spec)?;
            if current.ripple.is_none() || !current.animations_enabled {
                return Ok(true);
            }
            let is_pressed = *r.read(pressed)?;
            // Keep ticking while any wave is still expanding, not yet released, or fading out.
            Ok(active
                .iter()
                .any(|w| w.radius < 1.0 || !w.held || !is_pressed))
        })?;
        let has_state_surface = cx.derived(move |r| Ok(r.read(spec)?.color.alpha > 0))?;
        Ok(Self {
            trigger: RippleTrigger { waves, spec },
            spec,
            waves,
            pressed,
            has_waves,
            running,
            has_state_surface,
        })
    }

    /// Attaches the primary pointer-down listener that anchors the ripple to the press point.
    pub fn attach_pointer(&self, node: Div) -> Div {
        let trigger = self.trigger;
        node.on_pointer_down(move |event, cx| {
            if event.is_primary_action() {
                trigger.begin(Some(event.local_position()), cx)?;
            }
            Ok(())
        })
    }

    /// Attaches the state-layer and ripple overlays as non-interactive background children.
    ///
    /// Call this before appending foreground children so labels and icons stay sharp above ink.
    pub fn attach_layers(self, node: Div, animated: bool) -> Div {
        let spec = self.spec;
        let waves = self.waves;
        let pressed = self.pressed;
        let running = self.running;
        let state_timing = if animated {
            Transition::spring(3800.0, 1.0)
        } else {
            Transition::new(Duration::ZERO)
        };
        node.relative()
            .child_when(self.has_state_surface, move || {
                solor::component(move |cx| {
                    let unbounded = cx
                        .read(spec)
                        .is_ok_and(|s| s.ripple == Some(RippleMode::Unbounded));
                    if unbounded {
                        div()
                            .absolute()
                            .inset(px(0.0))
                            .pointer_events(PointerEvents::None)
                            .paint(move |paint| {
                                let current = *paint.read(spec)?;
                                if !current.has_state_layer() {
                                    return Ok(());
                                }
                                let Fill::Solid(color) = current.state_fill() else {
                                    return Ok(());
                                };
                                let diameter = paint
                                    .size
                                    .width
                                    .get()
                                    .max(paint.size.height.get())
                                    .max(UNBOUNDED_HALO_DIAMETER);
                                paint.fill_circle(
                                    Origin {
                                        x: paint.size.width * 0.5,
                                        y: paint.size.height * 0.5,
                                    },
                                    px(diameter * 0.5),
                                    color,
                                )
                            })
                    } else {
                        div()
                            .absolute()
                            .inset(px(0.0))
                            .rounded(Property::from_signal(spec, |s| s.radius))
                            .pointer_events(PointerEvents::None)
                            .bg(Property::from_signal(spec, |s| {
                                if s.has_state_layer() {
                                    Background::Fixed(s.state_fill())
                                } else {
                                    let mut c = s.color;
                                    c.alpha = 0;
                                    Background::Fixed(Fill::Solid(c))
                                }
                            }))
                            .transition(TransitionProperty::BackgroundColor, state_timing)
                    }
                })
            })
            .child_when(self.has_waves, move || {
                solor::component(move |cx| {
                    let ink = div().absolute().inset(px(0.0)).paint(move |paint| {
                        let active = paint.read(waves)?;
                        if active.is_empty() {
                            return Ok(());
                        }
                        let current = *paint.read(spec)?;
                        let Some(mode) = current.ripple else {
                            return Ok(());
                        };
                        if !current.animations_enabled || current.color.alpha == 0 {
                            return Ok(());
                        }
                        let size = paint.size;
                        for wave in active.iter() {
                            let mut color = current.color;
                            color.alpha = (f32::from(color.alpha)
                                * RIPPLE_PEAK_ALPHA
                                * wave.opacity.clamp(0.0, 1.0))
                            .round() as u8;
                            if color.alpha == 0 {
                                continue;
                            }
                            let (cx, cy, max_radius) = match mode {
                                RippleMode::Bounded => {
                                    let origin = wave.center.unwrap_or(Origin {
                                        x: size.width * 0.5,
                                        y: size.height * 0.5,
                                    });
                                    let x = origin.x.get().clamp(0.0, size.width.get());
                                    let y = origin.y.get().clamp(0.0, size.height.get());
                                    let r = x
                                        .max(size.width.get() - x)
                                        .hypot(y.max(size.height.get() - y));
                                    (x, y, r)
                                }
                                RippleMode::Unbounded => {
                                    let x = size.width.get() * 0.5;
                                    let y = size.height.get() * 0.5;
                                    let r = size
                                        .width
                                        .get()
                                        .max(size.height.get())
                                        .max(UNBOUNDED_HALO_DIAMETER)
                                        * 0.5;
                                    (x, y, r)
                                }
                                RippleMode::None => continue,
                            };
                            paint.fill_circle(
                                Origin {
                                    x: px(cx),
                                    y: px(cy),
                                },
                                px(max_radius * wave.radius),
                                color,
                            )?;
                        }
                        Ok(())
                    });
                    let bounded = cx
                        .read(spec)
                        .map(|s| s.ripple != Some(RippleMode::Unbounded))
                        .unwrap_or(true);
                    let host = div()
                        .absolute()
                        .inset(px(0.0))
                        .rounded(Property::from_signal(spec, |s| s.radius))
                        .when(bounded, |d| d.overflow_hidden())
                        .pointer_events(PointerEvents::None)
                        .child(ink);
                    host.on_frame_when(running, move |now, cx| {
                        let current = *cx.read(spec)?;
                        if current.ripple.is_none() || !current.animations_enabled {
                            return cx.set(waves, Waves::new());
                        }
                        let is_pressed = *cx.read(pressed)?;
                        let mut active = cx.read(waves)?.clone();
                        step_waves(&mut active, now, is_pressed);
                        cx.set(waves, active)
                    })
                })
            })
    }
}

fn step_waves(active: &mut Waves, now: Duration, is_pressed: bool) {
    let expand_secs = EXPAND_DURATION.as_secs_f32();
    let fade_secs = FADE_OUT_DURATION.as_secs_f32();
    active.retain_mut(|wave| {
        let started = *wave.started.get_or_insert(now);
        let age = now.saturating_sub(started);
        let t = (age.as_secs_f32() / expand_secs).min(1.0);
        wave.radius = 1.0 - (1.0 - t).powi(3);
        if !is_pressed {
            wave.held = false;
        }
        if !wave.held && age >= MIN_VISIBLE_DURATION {
            let released = *wave.released.get_or_insert(now);
            let fade = (now.saturating_sub(released).as_secs_f32() / fade_secs).min(1.0);
            wave.opacity = 1.0 - fade;
        }
        wave.opacity > 0.0
    });
}

fn paint_waves(paint: &mut PaintContext<'_>, current: FeedbackSpec, active: &[Wave]) -> Result<()> {
    let Some(mode) = current.ripple else {
        return Ok(());
    };
    if !current.animations_enabled || current.color.alpha == 0 {
        return Ok(());
    }
    let size = paint.size;
    for wave in active {
        let mut color = current.color;
        color.alpha = (f32::from(color.alpha) * RIPPLE_PEAK_ALPHA * wave.opacity.clamp(0.0, 1.0))
            .round() as u8;
        if color.alpha == 0 {
            continue;
        }
        let (cx, cy, max_radius) = match mode {
            RippleMode::Bounded => {
                let origin = wave.center.unwrap_or(Origin {
                    x: size.width * 0.5,
                    y: size.height * 0.5,
                });
                let x = origin.x.get().clamp(0.0, size.width.get());
                let y = origin.y.get().clamp(0.0, size.height.get());
                let r = x
                    .max(size.width.get() - x)
                    .hypot(y.max(size.height.get() - y));
                (x, y, r)
            }
            RippleMode::Unbounded => {
                let x = size.width.get() * 0.5;
                let y = size.height.get() * 0.5;
                let r = size
                    .width
                    .get()
                    .max(size.height.get())
                    .max(UNBOUNDED_HALO_DIAMETER)
                    * 0.5;
                (x, y, r)
            }
            RippleMode::None => continue,
        };
        paint.fill_circle(
            Origin {
                x: px(cx),
                y: px(cy),
            },
            px(max_radius * wave.radius),
            color,
        )?;
    }
    Ok(())
}

/// Lazily mounted state-layer and ink-ripple overlay with zero resting nodes and zero wave
/// allocation unless a ripple actually fires.
#[derive(Clone)]
pub struct LazyFeedback {
    waves: Rc<RefCell<Option<Box<Waves>>>>,
    waves_active: Signal<bool>,
}

impl LazyFeedback {
    /// Allocates the minimal idle state for a lazily mounted feedback overlay.
    pub fn new(cx: &mut Context<'_>) -> Self {
        Self {
            waves: Rc::new(RefCell::new(None)),
            waves_active: cx.signal(false),
        }
    }

    /// Starts a new ripple wave when `spec` enables animated ripples.
    pub fn begin(
        &self,
        spec: FeedbackSpec,
        center: Option<Origin>,
        cx: &mut Context<'_>,
    ) -> Result<()> {
        if spec.ripple.is_none() || !spec.animations_enabled || spec.color.alpha == 0 {
            return Ok(());
        }
        let mut guard = self.waves.borrow_mut();
        let waves = guard.get_or_insert_with(|| Box::new(Waves::new()));
        for wave in waves.iter_mut() {
            wave.held = false;
        }
        if waves.len() >= MAX_WAVES {
            waves.remove(0);
        }
        waves.push(Wave {
            center,
            started: None,
            released: None,
            held: true,
            radius: 0.0,
            opacity: 1.0,
        });
        drop(guard);
        cx.set(self.waves_active, true)?;
        Ok(())
    }

    /// Attaches a lazily mounted single-node overlay child onto `node` before foreground content.
    pub fn attach<S: 'static>(
        &self,
        node: Div,
        style_sig: Signal<S>,
        get_spec: fn(&S) -> FeedbackSpec,
        is_pressed: impl Fn(&mut Context<'_>) -> Result<bool> + 'static,
        cx: &mut Context<'_>,
    ) -> Div {
        let waves_active = self.waves_active;
        let show = cx
            .derived(move |r| {
                if *r.read(waves_active)? {
                    return Ok(true);
                }
                Ok(get_spec(r.read(style_sig)?).has_state_layer())
            })
            .expect("lazy feedback visibility");
        let waves = Rc::clone(&self.waves);
        let is_pressed = Rc::new(is_pressed);
        node.relative().child_when(show, move || {
            let waves = Rc::clone(&waves);
            let is_pressed = Rc::clone(&is_pressed);
            solor::component(move |cx| {
                let tick = cx.signal(0u32);
                let waves_paint = Rc::clone(&waves);
                let waves_step = Rc::clone(&waves);
                let bounded = cx
                    .read(style_sig)
                    .map(|s| get_spec(s).ripple != Some(RippleMode::Unbounded))
                    .unwrap_or(true);
                div()
                    .absolute()
                    .inset(px(0.0))
                    .pointer_events(PointerEvents::None)
                    .when(bounded, |d| {
                        d.overflow_hidden()
                            .rounded(Property::from_signal(style_sig, move |s| {
                                get_spec(s).radius
                            }))
                    })
                    .paint(move |paint| {
                        let _ = *paint.read(tick)?;
                        let current = get_spec(paint.read(style_sig)?);
                        if current.has_state_layer() {
                            if current.ripple == Some(RippleMode::Unbounded) {
                                if let Fill::Solid(color) = current.state_fill() {
                                    let diameter = paint
                                        .size
                                        .width
                                        .get()
                                        .max(paint.size.height.get())
                                        .max(UNBOUNDED_HALO_DIAMETER);
                                    paint.fill_circle(
                                        Origin {
                                            x: paint.size.width * 0.5,
                                            y: paint.size.height * 0.5,
                                        },
                                        px(diameter * 0.5),
                                        color,
                                    )?;
                                }
                            } else {
                                paint.fill_rect(
                                    Origin::default(),
                                    paint.size,
                                    current.state_fill(),
                                )?;
                            }
                        }
                        if let Some(active) = waves_paint.borrow().as_deref()
                            && !active.is_empty()
                        {
                            paint_waves(paint, current, active)?;
                        }
                        Ok(())
                    })
                    .on_frame_when(waves_active, move |now, cx| {
                        let current = get_spec(cx.read(style_sig)?);
                        let pressed = is_pressed(cx)?;
                        let empty = {
                            let mut guard = waves_step.borrow_mut();
                            if let Some(active) = guard.as_deref_mut() {
                                if current.ripple.is_none() || !current.animations_enabled {
                                    active.clear();
                                } else {
                                    step_waves(active, now, pressed);
                                }
                                let done = active.is_empty();
                                if done {
                                    *guard = None;
                                }
                                done
                            } else {
                                true
                            }
                        };
                        if empty {
                            cx.set(waves_active, false)?;
                        } else {
                            cx.update(tick, |n| *n = n.wrapping_add(1))?;
                        }
                        Ok(())
                    })
            })
        })
    }
}

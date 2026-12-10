//! Shape-morphing [`LoadingIndicator`] widget styled through the `"loading_indicator"` recipe.
//!
//! Renders an organic foreground shape that continuously rotates and morphs between expressive
//! polar silhouettes (scalloped cookie, 4-leaf clover, soft oval, and 6-petal flower), optionally
//! inside a soft circular container. Respects system reduced motion and supports reactive pausing
//! via [`LoadingIndicator::animated`] with zero idle animation frames when paused.
use std::{
    cell::Cell,
    f32::consts::{PI, TAU},
    rc::Rc,
    time::Duration,
};

use anyhow::Result;
use solor::{
    Context, IntoElement, Length, ReadContext, Render, Rgba, SharedString, Styled, div,
    layout::Origin, px, rgb, semantics::Role, style::Property,
};

use solor_widgets::{
    ControlSize, StateSelector, StyleValue, ThemeRuntime, ThemeScope, Token, resolve_runtime,
    resolve_scope_stack,
};

#[derive(Clone, Copy, Debug)]
struct ShapeKeyframe {
    lobes: f32,
    amp: f32,
    scale: f32,
}

const KEYFRAMES: [ShapeKeyframe; 4] = [
    ShapeKeyframe {
        lobes: 10.0,
        amp: 0.08,
        scale: 0.94,
    },
    ShapeKeyframe {
        lobes: 4.0,
        amp: 0.16,
        scale: 0.88,
    },
    ShapeKeyframe {
        lobes: 2.0,
        amp: 0.18,
        scale: 0.86,
    },
    ShapeKeyframe {
        lobes: 6.0,
        amp: 0.12,
        scale: 0.90,
    },
];

const POLYGON_SAMPLES: usize = 48;
const CYCLE_SECONDS: f32 = 3.2;

#[derive(Clone, Copy, Debug, PartialEq)]
struct LoadingVisual {
    diameter: f32,
    shape_color: Rgba,
    container_color: Rgba,
    animations_enabled: bool,
}

fn compute_loading_visual(
    r: &ReadContext<'_>,
    runtime: ThemeRuntime,
    scopes: &[ThemeScope],
    size: Option<ControlSize>,
    animated: &Property<bool>,
) -> Result<LoadingVisual> {
    let state = r.read(runtime.state_signal())?;
    let is_animated = r.read_prop(animated)?;
    let ctx = state.resolve_context(scopes, &[]).ok();
    let default_shape = ctx
        .as_ref()
        .and_then(|c| {
            c.resolve(&StyleValue::from(Token::<Rgba>::new("primary")))
                .ok()
        })
        .unwrap_or_else(|| rgb(0x2866c7));
    let default_container = ctx
        .as_ref()
        .and_then(|c| {
            c.resolve(&StyleValue::from(Token::<Rgba>::new("primary_subtle")))
                .ok()
        })
        .unwrap_or_else(|| rgb(0xe8f0fe));
    let fallback = LoadingVisual {
        diameter: match size {
            Some(ControlSize::Sm) => 36.0,
            Some(ControlSize::Lg) => 64.0,
            _ => 48.0,
        },
        shape_color: default_shape,
        container_color: default_container,
        animations_enabled: !state.reduced_motion && is_animated,
    };
    let (Ok(recipe), Some(ctx)) = (state.styles.recipe("loading_indicator"), ctx.as_ref()) else {
        return Ok(fallback);
    };
    let size_layer = recipe.size(size);
    let extra = size_layer.as_slice();
    let Ok(root) = recipe.resolve_layers(None, extra, ctx, &StateSelector::default(), None) else {
        return Ok(fallback);
    };
    let diameter = match size {
        Some(ControlSize::Sm) => 36.0,
        Some(ControlSize::Lg) => 64.0,
        _ => root.width.px_or(48.0).get(),
    };
    Ok(LoadingVisual {
        diameter,
        shape_color: root.foreground.color_or(default_shape),
        container_color: root.background.color_or(default_container),
        animations_enabled: !state.reduced_motion && is_animated,
    })
}

fn sample_morphed_polygon(cx: f32, cy: f32, radius: f32, phase: f32) -> Vec<Origin> {
    let count = KEYFRAMES.len();
    let scaled = phase.rem_euclid(1.0) * count as f32;
    let idx = (scaled.floor() as usize) % count;
    let next = (idx + 1) % count;
    let local_t = scaled - scaled.floor();
    let blend = local_t * local_t * (3.0 - 2.0 * local_t);
    let a = KEYFRAMES[idx];
    let b = KEYFRAMES[next];
    let rotation = phase * TAU * 1.5;

    (0..POLYGON_SAMPLES)
        .map(|i| {
            let theta = (i as f32 / POLYGON_SAMPLES as f32) * TAU;
            let ra = a.scale * (1.0 + a.amp * (a.lobes * theta).cos());
            let rb = b.scale * (1.0 + b.amp * (b.lobes * theta + PI * 0.25).cos());
            let r = radius * (ra + (rb - ra) * blend);
            let angle = theta + rotation;
            Origin {
                x: px(cx + r * angle.cos()),
                y: px(cy + r * angle.sin()),
            }
        })
        .collect()
}

/// Shape-morphing loading indicator adapting to the active design pack (`"loading_indicator"` recipe).
pub struct LoadingIndicator {
    contained: bool,
    size: Option<ControlSize>,
    animated: Property<bool>,
    accessible_label: Property<SharedString>,
    theme: Option<ThemeRuntime>,
}

impl Default for LoadingIndicator {
    fn default() -> Self {
        Self::new()
    }
}

impl LoadingIndicator {
    /// Creates a new shape-morphing loading indicator (`48dp` default, contained circular backdrop).
    pub fn new() -> Self {
        Self {
            contained: true,
            size: None,
            animated: true.into(),
            accessible_label: Property::from(SharedString::from_static("Loading")),
            theme: None,
        }
    }

    /// Controls whether a soft circular container wraps the morphing shape.
    pub fn contained(mut self, contained: bool) -> Self {
        self.contained = contained;
        self
    }

    /// Sets the indicator size preset (`Sm` 36dp, `Md` 48dp, `Lg` 64dp).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = Some(size);
        self
    }

    /// Controls whether the indicator animates reactively (`false` pauses with zero animation frames).
    pub fn animated(mut self, animated: impl Into<Property<bool>>) -> Self {
        self.animated = animated.into();
        self
    }

    /// Sets the accessible label announced for the loading indicator.
    pub fn label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = label.into();
        self
    }

    /// Binds this loading indicator to an explicit [`ThemeRuntime`].
    pub fn theme(mut self, theme: ThemeRuntime) -> Self {
        self.theme = Some(theme);
        self
    }
}

impl Render for LoadingIndicator {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let size = self.size;
        let animated = self.animated;
        let contained = self.contained;

        let visual = cx
            .derived(move |r| compute_loading_visual(r, runtime, &ancestor_scopes, size, &animated))
            .expect("loading indicator visual");
        let active = cx
            .derived(move |r| Ok(r.read(visual)?.animations_enabled))
            .expect("loading indicator active");
        let phase = cx.signal(0.0_f32);
        let anim_start = Rc::new(Cell::new(None::<Duration>));

        div()
            .flex_shrink(0.0)
            .w(Property::from_signal(visual, |v| {
                Length::from(px(v.diameter))
            }))
            .h(Property::from_signal(visual, |v| {
                Length::from(px(v.diameter))
            }))
            .role(Role::ProgressBar)
            .label(self.accessible_label)
            .paint(move |paint_cx| {
                let v = *paint_cx.read(visual)?;
                let cur_phase = if v.animations_enabled {
                    *paint_cx.read(phase)?
                } else {
                    0.0
                };
                let w = paint_cx.size.width.get();
                let h = paint_cx.size.height.get();
                let dim = w.min(h);
                if dim <= 0.0 {
                    return Ok(());
                }
                let center = Origin {
                    x: px(w * 0.5),
                    y: px(h * 0.5),
                };
                if contained {
                    paint_cx.fill_circle(center, px(dim * 0.5), v.container_color)?;
                }
                let shape_radius = if contained { dim * 0.34 } else { dim * 0.44 };
                let pts = sample_morphed_polygon(w * 0.5, h * 0.5, shape_radius, cur_phase);
                paint_cx.fill_polygon(pts, v.shape_color)?;
                Ok(())
            })
            .on_frame_when(active, move |now, cx| {
                let origin = match anim_start.get() {
                    Some(t) => t,
                    None => {
                        anim_start.set(Some(now));
                        now
                    }
                };
                let elapsed = now.saturating_sub(origin).as_secs_f32();
                cx.set(phase, (elapsed / CYCLE_SECONDS).rem_euclid(1.0))
            })
    }
}

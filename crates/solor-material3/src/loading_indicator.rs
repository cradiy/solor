//! Shape-morphing [`LoadingIndicator`] widget styled for Material 3 Expressive.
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

use solor::{
    Context, IntoElement, Render, Rgba, SharedString, Styled, div,
    layout::Origin,
    px,
    semantics::Role,
    style::{Property, StyleRefinement},
};
use solor_widgets::{ControlSize, ThemePalette, WidgetThemeRuntime, resolve_widget_theme};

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

/// Shape-morphing loading indicator adapting to the active [`WidgetThemeRuntime`].
pub struct LoadingIndicator {
    contained: bool,
    size: ControlSize,
    animated: Property<bool>,
    accessible_label: Property<SharedString>,
    shape_color: Option<Rgba>,
    container_color: Option<Rgba>,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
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
            size: ControlSize::Md,
            animated: true.into(),
            accessible_label: Property::from(SharedString::from_static("Loading")),
            shape_color: None,
            container_color: None,
            theme: None,
            user_style: StyleRefinement::default(),
        }
    }

    /// Controls whether a soft circular container wraps the morphing shape.
    pub fn contained(mut self, contained: bool) -> Self {
        self.contained = contained;
        self
    }

    /// Sets the indicator size preset (`Sm` 36dp, `Md` 48dp, `Lg` 64dp).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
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

    /// Overrides the morphing foreground shape color.
    pub fn shape_color(mut self, color: Rgba) -> Self {
        self.shape_color = Some(color);
        self
    }

    /// Overrides the circular container backdrop color when [`Self::contained`] is enabled.
    pub fn container_color(mut self, color: Rgba) -> Self {
        self.container_color = Some(color);
        self
    }

    /// Binds this loading indicator to an explicit [`WidgetThemeRuntime`].
    pub fn theme(mut self, theme: WidgetThemeRuntime) -> Self {
        self.theme = Some(theme);
        self
    }
}

impl Styled for LoadingIndicator {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for LoadingIndicator {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_runtime = resolve_widget_theme(cx, self.theme);
        let size = self.size;
        let animated = self.animated;
        let contained = self.contained;
        let custom_shape_color = self.shape_color;
        let custom_container_color = self.container_color;

        let diameter = match size {
            ControlSize::Sm => 36.0,
            ControlSize::Md => 48.0,
            ControlSize::Lg => 64.0,
        };

        let visual = cx
            .derived(move |r| {
                let is_animated = r.read_prop(&animated)?;
                let (palette, reduced_motion) = match theme_runtime {
                    Some(rt) => {
                        let st = r.read(rt.state_signal())?;
                        (st.theme.palette(), st.reduced_motion)
                    }
                    None => (ThemePalette::default(), false),
                };
                let default_shape = if contained {
                    palette.on_selection
                } else {
                    palette.primary
                };
                Ok(LoadingVisual {
                    diameter,
                    shape_color: custom_shape_color.unwrap_or(default_shape),
                    container_color: custom_container_color.unwrap_or(palette.selection),
                    animations_enabled: !reduced_motion && is_animated,
                })
            })
            .expect("loading indicator visual");
        let active = cx
            .derived(move |r| Ok(r.read(visual)?.animations_enabled))
            .expect("loading indicator active");
        let phase = cx.signal(0.0_f32);
        let anim_start = Rc::new(Cell::new(None::<Duration>));

        let mut node = div()
            .flex_shrink(0.0)
            .bind_base_style(visual, true, |v, s| s.w(px(v.diameter)).h(px(v.diameter)))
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
            });

        node.style().refine(&self.user_style);
        node
    }
}

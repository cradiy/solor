//! Placeholder loading [`Skeleton`] blocks, circular avatars, multi-line text stacks,
//! and conditional content wrappers with shimmer or pulse motion.
use std::{cell::Cell, f32::consts::PI, rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, ColorStop, Context, Div, Fill, IntoElement, Length, Pixels,
    ReadContext, Render, Rgba, Signal, StyleRefinement, Styled, div,
    layout::{Origin, Size},
    linear_gradient, percent, px,
    semantics::Role,
    style::{Corners, Display, Property},
};

use crate::{
    appearance::{
        SkeletonSpec, SkeletonStyle, UnstyledTheme, WidgetTheme, WidgetThemeRuntime,
        resolve_widget_theme,
    },
    style::ControlSize,
};

type SkeletonStyleHook = Rc<dyn Fn(&mut SkeletonStyle, &ReadContext<'_>) -> Result<()>>;
type SkeletonDecorator = Box<dyn FnOnce(Div, &mut Context<'_>) -> Result<AnyElement>>;

/// Geometry preset rendered by [`Skeleton`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SkeletonShape {
    /// Rounded rectangular block.
    #[default]
    Rect,
    /// Equal width/height circular placeholder.
    Circle,
    /// Full-capsule pill bar (`radius = 999px`).
    Pill,
    /// Vertical stack of horizontal text line placeholders.
    Text,
}

/// Loading animation style painted across [`Skeleton`] surfaces.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SkeletonAnimation {
    /// Sweeping horizontal highlight gradient across the placeholder surface.
    #[default]
    Shimmer,
    /// Gentle whole-surface breathing opacity/luminance pulse.
    Pulse,
    /// Static placeholder surface with no frame animation.
    None,
}

fn lerp_rgba(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| -> u8 {
        ((f32::from(x) + (f32::from(y) - f32::from(x)) * t).round()).clamp(0.0, 255.0) as u8
    };
    Rgba::new(
        mix(a.red, b.red),
        mix(a.green, b.green),
        mix(a.blue, b.blue),
        mix(a.alpha, b.alpha),
    )
}

pub(crate) fn shimmer_stops(phase: f32, base: Rgba, highlight: Rgba) -> [ColorStop; 5] {
    let p = if phase.is_finite() {
        phase.rem_euclid(1.0)
    } else {
        0.0
    };
    let half = 0.32_f32;
    let center = -half + p * (1.0 + 2.0 * half);
    let bump = |x: f32| -> f32 {
        let dist = (x - center).abs();
        if dist >= half {
            0.0
        } else {
            0.5 * (1.0 + (dist / half * PI).cos())
        }
    };

    let left = (center - half).clamp(0.0, 1.0);
    let mid = center.clamp(0.0, 1.0);
    let right = (center + half).clamp(0.0, 1.0);

    [
        ColorStop::new(0.0, lerp_rgba(base, highlight, bump(0.0))),
        ColorStop::new(left, lerp_rgba(base, highlight, bump(left))),
        ColorStop::new(mid, lerp_rgba(base, highlight, bump(mid))),
        ColorStop::new(right, lerp_rgba(base, highlight, bump(right))),
        ColorStop::new(1.0, lerp_rgba(base, highlight, bump(1.0))),
    ]
}

pub(crate) fn compute_line_widths(lines: usize, last_line_width: f32) -> Vec<f32> {
    let count = lines.max(1);
    let tail = last_line_width.clamp(0.2, 1.0);
    (0..count)
        .map(|idx| {
            if count > 1 && idx + 1 == count {
                tail
            } else {
                1.0
            }
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
struct SkeletonResolved {
    style: SkeletonStyle,
    block_radius: Pixels,
    animate_motion: bool,
}

/// Non-interactive loading placeholder block, circle, or text stack with optional child swap.
pub struct Skeleton {
    shape: SkeletonShape,
    explicit_width: Option<Length>,
    explicit_height: Option<Length>,
    lines: usize,
    last_line_width: f32,
    animation: SkeletonAnimation,
    loading: Property<bool>,
    child: Option<AnyElement>,
    size: ControlSize,
    variant: Option<String>,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_hook: Option<SkeletonStyleHook>,
    decorator: Option<SkeletonDecorator>,
}

impl Skeleton {
    /// Creates a rectangular [`Skeleton`] block defaulting to full container width and `72px` height.
    pub fn new() -> Self {
        Self {
            shape: SkeletonShape::Rect,
            explicit_width: None,
            explicit_height: None,
            lines: 3,
            last_line_width: 0.65,
            animation: SkeletonAnimation::Shimmer,
            loading: Property::from(true),
            child: None,
            size: ControlSize::Md,
            variant: None,
            theme: None,
            user_style: StyleRefinement::default(),
            style_hook: None,
            decorator: None,
        }
    }

    /// Creates a fixed-size rectangular placeholder block (`width` × `height`).
    pub fn rect(width: Pixels, height: Pixels) -> Self {
        let mut s = Self::new();
        s.explicit_width = Some(Length::from(width));
        s.explicit_height = Some(Length::from(height));
        s
    }

    /// Creates a circular placeholder (`diameter` × `diameter`), useful for avatar placeholders.
    pub fn circle(diameter: Pixels) -> Self {
        let mut s = Self::new().shape(SkeletonShape::Circle);
        s.explicit_width = Some(Length::from(diameter));
        s.explicit_height = Some(Length::from(diameter));
        s
    }

    /// Creates a stacked multi-line text placeholder with `lines` bars (`>= 1`).
    pub fn text(lines: usize) -> Self {
        Self::new().shape(SkeletonShape::Text).lines(lines)
    }

    /// Sets the placeholder [`SkeletonShape`].
    pub fn shape(mut self, shape: SkeletonShape) -> Self {
        self.shape = shape;
        self
    }

    /// Sets the number of horizontal bars rendered when `shape` is [`SkeletonShape::Text`].
    pub fn lines(mut self, lines: usize) -> Self {
        self.lines = lines.max(1);
        self
    }

    /// Sets the normalized width fraction (`0.2..=1.0`, default `0.65`) of the final text line
    /// when `lines > 1`.
    pub fn last_line_width(mut self, fraction: f32) -> Self {
        self.last_line_width = if fraction.is_finite() {
            fraction.clamp(0.2, 1.0)
        } else {
            0.65
        };
        self
    }

    /// Selects the placeholder [`SkeletonAnimation`] mode (`Shimmer`, `Pulse`, or `None`).
    pub fn animation(mut self, animation: SkeletonAnimation) -> Self {
        self.animation = animation;
        self
    }

    /// Enables shimmer animation when `true`, or disables motion (`SkeletonAnimation::None`) when `false`.
    pub fn animated(mut self, animated: bool) -> Self {
        self.animation = if animated {
            SkeletonAnimation::Shimmer
        } else {
            SkeletonAnimation::None
        };
        self
    }

    /// Controls whether the skeleton (`true`) or wrapped [`Skeleton::child`] (`false`) is displayed.
    pub fn loading(mut self, loading: impl Into<Property<bool>>) -> Self {
        self.loading = loading.into();
        self
    }

    /// Wraps loaded content revealed once [`Skeleton::loading`] turns `false`.
    pub fn child(mut self, child: impl IntoElement + 'static) -> Self {
        self.child = Some(child.into_element());
        self
    }

    /// Applies a [`ControlSize`] density layer (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Selects a named variant (`"default"` or `"subtle"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Overrides the [`WidgetThemeRuntime`] used by this widget.
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Customizes the resolved [`SkeletonStyle`] for this instance (Layer 3).
    pub fn style_with(mut self, f: impl Fn(&mut SkeletonStyle) + 'static) -> Self {
        self.style_hook = Some(Rc::new(move |style, _| {
            f(style);
            Ok(())
        }));
        self
    }

    /// Customizes the resolved [`SkeletonStyle`] with reactive signal access (Layer 3).
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut SkeletonStyle, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_hook = Some(Rc::new(f));
        self
    }

    /// Wraps or transforms the root skeleton container after styling (Layer 4).
    pub fn decorate(
        mut self,
        decorator: impl FnOnce(Div, &mut Context<'_>) -> Result<AnyElement> + 'static,
    ) -> Self {
        self.decorator = Some(Box::new(decorator));
        self
    }
}

impl Default for Skeleton {
    fn default() -> Self {
        Self::new()
    }
}

impl Styled for Skeleton {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

fn build_skeleton_fill(
    animation: SkeletonAnimation,
    animate_motion: bool,
    phase: f32,
    base: Rgba,
    highlight: Rgba,
) -> Fill {
    if !animate_motion {
        return Fill::Solid(base);
    }
    match animation {
        SkeletonAnimation::None => Fill::Solid(base),
        SkeletonAnimation::Pulse => {
            let weight = 0.5 * (1.0 - (phase * 2.0 * PI).cos()) * 0.72;
            Fill::Solid(lerp_rgba(base, highlight, weight))
        }
        SkeletonAnimation::Shimmer => {
            let stops = shimmer_stops(phase, base, highlight);
            linear_gradient(90.0, stops)
                .map(Fill::Gradient)
                .unwrap_or(Fill::Solid(base))
        }
    }
}

fn paint_skeleton_bar(
    resolved: Signal<SkeletonResolved>,
    phase: Signal<f32>,
    animation: SkeletonAnimation,
    is_line: bool,
) -> Div {
    div().paint(move |paint_cx| {
        let v = paint_cx.read(resolved)?.clone();
        let w = paint_cx.size.width.get();
        let h = paint_cx.size.height.get();
        if w <= 0.0 || h <= 0.0 {
            return Ok(());
        }
        let radius = if is_line {
            v.style.line_radius.get()
        } else {
            v.block_radius.get()
        };
        let corner = px(radius.min(w * 0.5).min(h * 0.5));
        let cur_phase = if v.animate_motion {
            *paint_cx.read(phase)?
        } else {
            0.0
        };
        let fill = build_skeleton_fill(
            animation,
            v.animate_motion,
            cur_phase,
            v.style.base_color,
            v.style.highlight_color,
        );
        paint_cx.fill_rounded_rect(
            Origin {
                x: px(0.0),
                y: px(0.0),
            },
            Size {
                width: px(w),
                height: px(h),
            },
            Corners::all(corner),
            fill,
        )
    })
}

impl Render for Skeleton {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_rt = resolve_widget_theme(cx, self.theme);

        let shape = self.shape;
        let animation = self.animation;
        let variant = self.variant;
        let size = self.size;
        let style_hook = self.style_hook;

        let loading_prop = self.loading;
        let is_loading = cx
            .derived(move |r| Ok(r.read_prop(&loading_prop)?))
            .expect("skeleton loading signal");

        let resolved = cx
            .derived(move |r| {
                let spec = SkeletonSpec {
                    variant: variant.as_deref(),
                    size,
                };
                let (mut style, reduced_motion) = match theme_rt {
                    Some(rt) => {
                        let snap = r.read(rt.state_signal())?;
                        (snap.theme.skeleton_style(spec), snap.reduced_motion)
                    }
                    None => (UnstyledTheme.skeleton_style(spec), false),
                };
                if let Some(hook) = &style_hook {
                    hook(&mut style, r)?;
                }
                let block_radius = match shape {
                    SkeletonShape::Circle | SkeletonShape::Pill => px(999.0),
                    _ => style.block_radius,
                };
                Ok(SkeletonResolved {
                    style,
                    block_radius,
                    animate_motion: animation != SkeletonAnimation::None && !reduced_motion,
                })
            })
            .expect("skeleton resolved");

        let default_width = self.explicit_width.unwrap_or(match shape {
            SkeletonShape::Circle => Length::from(px(40.0)),
            SkeletonShape::Rect | SkeletonShape::Pill | SkeletonShape::Text => percent(100.0),
        });
        let default_height = self.explicit_height.unwrap_or(match shape {
            SkeletonShape::Circle => default_width,
            SkeletonShape::Pill => Length::from(px(28.0)),
            SkeletonShape::Rect => Length::from(px(72.0)),
            SkeletonShape::Text => Length::Auto,
        });

        let phase = cx.signal(0.0_f32);
        let phase_active = cx
            .derived(move |r| Ok(*r.read(is_loading)? && r.read(resolved)?.animate_motion))
            .expect("skeleton phase active");
        let anim_start = Rc::new(Cell::new(None::<Duration>));

        let placeholder_body: AnyElement = match shape {
            SkeletonShape::Text => {
                let widths = compute_line_widths(self.lines, self.last_line_width);
                let mut col = div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(Property::from_signal(resolved, |v| {
                        AbsoluteLength::from(v.style.gap)
                    }))
                    .opacity(Property::from_signal(resolved, |v| v.style.opacity));

                for frac in widths {
                    let bar = paint_skeleton_bar(resolved, phase, animation, true)
                        .w(percent(frac * 100.0))
                        .h(Property::from_signal(resolved, |v| {
                            Length::from(v.style.line_height)
                        }));
                    col = col.child(bar);
                }
                col.into_element()
            }
            SkeletonShape::Rect | SkeletonShape::Circle | SkeletonShape::Pill => {
                paint_skeleton_bar(resolved, phase, animation, false)
                    .w_full()
                    .h(default_height)
                    .flex_shrink(0.0)
                    .opacity(Property::from_signal(resolved, |v| v.style.opacity))
                    .into_element()
            }
        };

        let skeleton_wrapper = div()
            .w(default_width)
            .display(Property::from_signal(is_loading, |&loading| {
                if loading {
                    Display::Flex
                } else {
                    Display::None
                }
            }))
            .flex_col()
            .role(Role::ProgressBar)
            .label("Loading placeholder")
            .on_frame_when(phase_active, move |now, cx| {
                let origin = match anim_start.get() {
                    Some(t) => t,
                    None => {
                        anim_start.set(Some(now));
                        now
                    }
                };
                let elapsed = now.saturating_sub(origin).as_secs_f32();
                cx.set(phase, (elapsed / 1.45).rem_euclid(1.0))
            })
            .child(placeholder_body);

        let mut root = if let Some(child_el) = self.child {
            let content_wrapper = div()
                .w_full()
                .display(Property::from_signal(is_loading, |&loading| {
                    if loading {
                        Display::None
                    } else {
                        Display::Flex
                    }
                }))
                .flex_col()
                .child(child_el);

            div()
                .w(default_width)
                .flex()
                .flex_col()
                .child(skeleton_wrapper)
                .child(content_wrapper)
        } else {
            skeleton_wrapper
        };

        root.style().refine(&self.user_style);
        if let Some(decorator) = self.decorator {
            match decorator(root, cx) {
                Ok(el) => el,
                Err(_) => div().into_element(),
            }
        } else {
            root.into_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use solor::rgb;

    use super::{compute_line_widths, shimmer_stops};

    #[test]
    fn shimmer_stops_remain_ordered_and_bounded_across_phases() {
        let base = rgb(0xe7e9ee);
        let highlight = rgb(0xffffff);
        for step in 0..=10 {
            let phase = step as f32 / 10.0;
            let stops = shimmer_stops(phase, base, highlight);
            assert_eq!(stops.len(), 5);
            assert!(stops[0].offset == 0.0 && stops[4].offset == 1.0);
            for pair in stops.windows(2) {
                assert!(pair[0].offset <= pair[1].offset);
                assert!((0.0..=1.0).contains(&pair[0].offset));
            }
        }
    }

    #[test]
    fn compute_line_widths_clamps_tail_and_handles_single_line() {
        assert_eq!(compute_line_widths(1, 0.5), vec![1.0]);
        assert_eq!(compute_line_widths(3, 0.65), vec![1.0, 1.0, 0.65]);
        assert_eq!(compute_line_widths(2, 0.05), vec![1.0, 0.2]);
        assert_eq!(compute_line_widths(2, 2.5), vec![1.0, 1.0]);
    }
}

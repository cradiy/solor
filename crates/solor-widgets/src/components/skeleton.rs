//! Placeholder loading [`Skeleton`] blocks, circular avatars, multi-line text stacks,
//! and conditional content wrappers with shimmer or pulse motion.
use std::{cell::Cell, f32::consts::PI, rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, ColorStop, Context, Fill, IntoElement, Length, Pixels, ReadContext,
    Render, Rgba, Signal, Styled, div,
    layout::{Origin, Size},
    linear_gradient, percent, px, rgb,
    semantics::Role,
    style::{Corners, Display, Property},
};

use super::shared::{
    PatchValidationCache, build_resolve_context, build_state_selector, read_dynamic_style,
    resolve_material_mode, resolve_with_layers, resolved_color, resolved_opacity, resolved_px,
    validate_component_style,
};
use crate::{
    style::{MaterialMode, Part, PartName, Resolved, StylePatch, WidgetStyled},
    theme::{
        ControlSize, MaterialPreference, ResolveContext, StyleError, ThemeRuntime, ThemeScope,
        resolve_runtime, resolve_scope_stack,
    },
};

const SKELETON_PARTS: &[&str] = &["block", "line"];

/// Sub-part selectors exposed by [`Skeleton`] through [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SkeletonPart {
    /// Block container used by [`SkeletonShape::Rect`], [`SkeletonShape::Circle`], and [`SkeletonShape::Pill`].
    Block,
    /// Individual line bar used by [`SkeletonShape::Text`].
    Line,
}

impl Part for SkeletonPart {
    fn name(&self) -> &str {
        match self {
            Self::Block => "block",
            Self::Line => "line",
        }
    }
}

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

fn skeleton_size_patch(size: ControlSize) -> Option<StylePatch> {
    match size {
        ControlSize::Sm => Some(
            StylePatch::default()
                .gap(px(6.0))
                .part(PartName("line".into()), |s| s.h(px(10.0)).rounded(px(5.0))),
        ),
        ControlSize::Md => None,
        ControlSize::Lg => Some(
            StylePatch::default()
                .gap(px(10.0))
                .part(PartName("line".into()), |s| s.h(px(16.0)).rounded(px(7.0))),
        ),
    }
}

#[derive(Clone, Debug, PartialEq)]
struct SkeletonVisual {
    width: Length,
    height: Length,
    gap: Pixels,
    block_radius: Pixels,
    line_height: Pixels,
    line_radius: Pixels,
    base_color: Rgba,
    highlight_color: Rgba,
    opacity: f32,
    animate_motion: bool,
}

impl SkeletonVisual {
    fn error_fallback() -> Self {
        Self {
            width: Length::Auto,
            height: Length::Auto,
            gap: px(8.0),
            block_radius: px(8.0),
            line_height: px(13.0),
            line_radius: px(6.0),
            base_color: rgb(0xe7e9ee),
            highlight_color: rgb(0xf6f7f9),
            opacity: 1.0,
            animate_motion: false,
        }
    }
}

#[derive(Clone)]
struct SkeletonConfig {
    runtime: ThemeRuntime,
    ancestor_scopes: Rc<[ThemeScope]>,
    instance_scopes: Vec<ThemeScope>,
    variant: Option<String>,
    size_layer: Option<StylePatch>,
    instance_patch: StylePatch,
    validation_cache: PatchValidationCache,
    dynamic_patch: Option<Signal<StylePatch>>,
    material_pref: MaterialPreference,
}

impl SkeletonConfig {
    fn compute_visual(
        &self,
        r: &ReadContext<'_>,
        shape: SkeletonShape,
        animation: SkeletonAnimation,
    ) -> Result<SkeletonVisual> {
        let state = r.read(self.runtime.state_signal())?;
        let material_mode = resolve_material_mode(r, self.runtime, self.material_pref)?;
        let dynamic_style = read_dynamic_style(r, self.dynamic_patch)?;

        let build = || -> std::result::Result<SkeletonVisual, StyleError> {
            let recipe = state.styles.recipe("skeleton")?;
            if recipe
                .parts
                .iter()
                .any(|part| !SKELETON_PARTS.contains(&part.as_str()))
            {
                return Err(StyleError::new(
                    "skeleton.parts",
                    "unsupported skeleton part",
                ));
            }
            let context =
                build_resolve_context(state, &self.ancestor_scopes, &self.instance_scopes)?;
            self.validation_cache.validate(
                state.revision,
                &self.instance_patch,
                &context,
                SKELETON_PARTS,
            )?;
            if let Some(dynamic) = dynamic_style {
                dynamic.validate(&context, SKELETON_PARTS)?;
            }

            let states = build_state_selector(false, false, false, false, false, false);
            let resolve = |part: Option<&str>| {
                resolve_with_layers(
                    recipe,
                    self.variant.as_deref(),
                    material_mode,
                    self.size_layer.as_ref(),
                    &self.instance_patch,
                    dynamic_style,
                    &context,
                    &states,
                    part,
                )
            };

            let root = resolve(None)?;
            let block = resolve(Some("block"))?;
            let line = resolve(Some("line"))?;

            let surface_part = if shape == SkeletonShape::Text {
                &line
            } else {
                &block
            };
            let base_color = resolved_color(&surface_part.background, rgb(0xe7e9ee));
            let highlight_color = resolved_color(&surface_part.foreground, rgb(0xf8fafc));

            let width = match root.width {
                Resolved::Value(w) => Length::from(w),
                _ => match shape {
                    SkeletonShape::Circle => Length::from(px(40.0)),
                    SkeletonShape::Rect | SkeletonShape::Pill | SkeletonShape::Text => {
                        percent(100.0)
                    }
                },
            };
            let height = match root.height {
                Resolved::Value(h) => Length::from(h),
                _ => match shape {
                    SkeletonShape::Circle => width,
                    SkeletonShape::Pill => Length::from(px(28.0)),
                    SkeletonShape::Rect => Length::from(px(72.0)),
                    SkeletonShape::Text => Length::Auto,
                },
            };

            Ok(SkeletonVisual {
                width,
                height,
                gap: resolved_px(&root.gap, 8.0),
                block_radius: match shape {
                    SkeletonShape::Circle | SkeletonShape::Pill => px(999.0),
                    _ => resolved_px(&block.radius, 8.0),
                },
                line_height: resolved_px(&line.height, 13.0),
                line_radius: resolved_px(&line.radius, 6.0),
                base_color,
                highlight_color,
                opacity: resolved_opacity(&root.opacity, 1.0),
                animate_motion: animation != SkeletonAnimation::None && !state.reduced_motion,
            })
        };

        Ok(build().unwrap_or_else(|_| SkeletonVisual::error_fallback()))
    }
}

/// Non-interactive loading placeholder block, circle, or text stack with optional child swap.
pub struct Skeleton {
    shape: SkeletonShape,
    lines: usize,
    last_line_width: f32,
    animation: SkeletonAnimation,
    loading: Property<bool>,
    child: Option<AnyElement>,
    size: Option<ControlSize>,
    variant: Option<String>,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    material: MaterialPreference,
}

impl Skeleton {
    /// Creates a rectangular [`Skeleton`] block defaulting to full container width and `72px` height.
    pub fn new() -> Self {
        Self {
            shape: SkeletonShape::Rect,
            lines: 3,
            last_line_width: 0.65,
            animation: SkeletonAnimation::Shimmer,
            loading: Property::from(true),
            child: None,
            size: None,
            variant: None,
            style: StylePatch::default(),
            dynamic_style: None,
            scopes: Vec::new(),
            theme: None,
            material: MaterialPreference::Follow,
        }
    }

    /// Creates a fixed-size rectangular placeholder block (`width` × `height`).
    pub fn rect(width: Pixels, height: Pixels) -> Self {
        Self::new().w(width).h(height)
    }

    /// Creates a circular placeholder (`diameter` × `diameter`), useful for avatar placeholders.
    pub fn circle(diameter: Pixels) -> Self {
        Self::new()
            .shape(SkeletonShape::Circle)
            .w(diameter)
            .h(diameter)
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
        self.size = Some(size);
        self
    }

    /// Selects a named `"skeleton"` recipe variant (`"default"` or `"subtle"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Sets how this widget resolves theme surfaces and materials.
    pub fn material_mode(mut self, mode: MaterialMode) -> Self {
        self.material = MaterialPreference::Fixed(mode);
        self
    }

    /// Binds material resolution dynamically to a reactive signal.
    pub fn material_mode_signal(mut self, mode: Signal<Option<MaterialMode>>) -> Self {
        self.material = MaterialPreference::Dynamic(mode);
        self
    }

    /// Appends a theme scope layer applied when resolving this component's recipe.
    pub fn scope(mut self, scope: impl Into<ThemeScope>) -> Self {
        self.scopes.push(scope.into());
        self
    }

    /// Overrides the theme runtime used by this widget.
    pub fn theme(mut self, runtime: ThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Binds a reactive [`StylePatch`] layered on top of static overrides.
    pub fn dynamic_style(mut self, patch: Signal<StylePatch>) -> Self {
        self.dynamic_style = Some(patch);
        self
    }

    /// Validates the recipe, parts, variant, and instance patches against `context` and `styles`.
    pub fn validate(
        &self,
        context: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> std::result::Result<(), StyleError> {
        validate_component_style(
            context,
            styles,
            "skeleton",
            SKELETON_PARTS,
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl Default for Skeleton {
    fn default() -> Self {
        Self::new()
    }
}

impl WidgetStyled for Skeleton {
    type Part = SkeletonPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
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
    visual: Signal<SkeletonVisual>,
    phase: Signal<f32>,
    animation: SkeletonAnimation,
    is_line: bool,
) -> impl Styled + IntoElement {
    div().paint(move |paint_cx| {
        let v = paint_cx.read(visual)?.clone();
        let w = paint_cx.size.width.get();
        let h = paint_cx.size.height.get();
        if w <= 0.0 || h <= 0.0 {
            return Ok(());
        }
        let radius = if is_line {
            v.line_radius.get()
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
            v.base_color,
            v.highlight_color,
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
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));

        let cfg = SkeletonConfig {
            runtime,
            ancestor_scopes,
            instance_scopes: self.scopes,
            variant: self.variant,
            size_layer: self.size.and_then(skeleton_size_patch),
            instance_patch: self.style,
            validation_cache: PatchValidationCache::default(),
            dynamic_patch: self.dynamic_style,
            material_pref: self.material,
        };

        let shape = self.shape;
        let animation = self.animation;
        let loading_prop = self.loading;
        let is_loading = cx
            .derived(move |r| Ok(r.read_prop(&loading_prop)?))
            .expect("skeleton loading signal");

        let visual = cx
            .derived({
                let cfg = cfg.clone();
                move |r| cfg.compute_visual(r, shape, animation)
            })
            .expect("skeleton visual");

        let phase = cx.signal(0.0_f32);
        let phase_active = cx
            .derived(move |r| Ok(*r.read(is_loading)? && r.read(visual)?.animate_motion))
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
                    .gap(Property::from_signal(visual, |v| {
                        AbsoluteLength::from(v.gap)
                    }))
                    .opacity(Property::from_signal(visual, |v| v.opacity));

                for frac in widths {
                    let bar = paint_skeleton_bar(visual, phase, animation, true)
                        .w(percent(frac * 100.0))
                        .h(Property::from_signal(visual, |v| {
                            Length::from(v.line_height)
                        }));
                    col = col.child(bar);
                }
                col.into_element()
            }
            SkeletonShape::Rect | SkeletonShape::Circle | SkeletonShape::Pill => {
                paint_skeleton_bar(visual, phase, animation, false)
                    .w_full()
                    .h(Property::from_signal(visual, |v| v.height))
                    .flex_shrink(0.0)
                    .opacity(Property::from_signal(visual, |v| v.opacity))
                    .into_element()
            }
        };

        let skeleton_wrapper = div()
            .w(Property::from_signal(visual, |v| v.width))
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

        if let Some(child_el) = self.child {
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
                .w(Property::from_signal(visual, |v| v.width))
                .flex()
                .flex_col()
                .child(skeleton_wrapper)
                .child(content_wrapper)
                .into_element()
        } else {
            skeleton_wrapper.into_element()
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

//! Host-paced transitions for retained element styles.
use smallvec::SmallVec;
use std::{collections::HashMap, hash::Hash, time::Duration};

use crate::{
    Edges, NodeId, Pixels, Rgba,
    layout::{ComputedLength, Dimension, FlexFactor},
    px,
    style::{BoxShadow, Corners},
};

/// Element style properties with interpolated display values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum TransitionProperty {
    /// Preferred width. Changes to or from automatic sizing apply immediately.
    Width,
    /// Preferred height. Changes to or from automatic sizing apply immediately.
    Height,
    /// Lower bound on the element's width.
    MinWidth,
    /// Upper bound on the element's width.
    MaxWidth,
    /// Lower bound on the element's height.
    MinHeight,
    /// Upper bound on the element's height.
    MaxHeight,
    /// Initial size on the flex main axis, before free space is distributed.
    FlexBasis,
    /// Relative share of surplus space on the flex main axis.
    FlexGrow,
    /// Flex shrink factor, weighted by the item's inner base size when space is scarce.
    FlexShrink,
    /// Spacing between adjacent children along a flex container's main axis.
    Gap,
    /// Space between each border edge and the element content.
    Padding,
    /// Outer spacing on the four edges. Changes to or from an automatic edge apply immediately.
    Margin,
    /// Thickness of the four borders, including their space in layout.
    BorderWidth,
    /// The four radii of the border box.
    BorderRadius,
    /// Transforms in declaration order. Missing trailing operations animate from or to
    /// identity. Different operation kinds at the same position apply immediately.
    Transform,
    /// Opacity of the composited subtree.
    Opacity,
    /// Solid background color or position along a background color palette.
    BackgroundColor,
    /// Sampling radius of the blur behind the element.
    BackdropBlur,
    /// Inherited foreground color. Solid colors interpolate and gradient inks apply immediately.
    TextColor,
    /// Color of the outline surrounding the element.
    OutlineColor,
    /// Thickness of the outline stroke.
    OutlineWidth,
    /// Distance from the border box to the outline's inner edge.
    OutlineOffset,
    /// Solid border colors on all four sides.
    BorderColor,
    /// Solid color of the top border.
    BorderTopColor,
    /// Solid color of the right border.
    BorderRightColor,
    /// Solid color of the bottom border.
    BorderBottomColor,
    /// Solid color of the left border.
    BorderLeftColor,
    /// Box shadow layers.
    BoxShadow,
}

impl TransitionProperty {
    pub(crate) const OUTLINE_LENGTHS: [Self; 2] = [Self::OutlineWidth, Self::OutlineOffset];

    pub(crate) const PAINT_LENGTHS: [Self; 3] =
        [Self::OutlineWidth, Self::OutlineOffset, Self::BackdropBlur];

    const BORDER_EDGES: [Self; 4] = [
        Self::BorderTopColor,
        Self::BorderRightColor,
        Self::BorderBottomColor,
        Self::BorderLeftColor,
    ];

    pub(crate) const COLORS: [Self; 7] = {
        let [top, right, bottom, left] = Self::BORDER_EDGES;
        [
            Self::BackgroundColor,
            Self::TextColor,
            Self::OutlineColor,
            top,
            right,
            bottom,
            left,
        ]
    };

    pub(crate) fn border_edge(self) -> Option<usize> {
        Self::BORDER_EDGES.iter().position(|edge| *edge == self)
    }

    pub(crate) fn declare(self, rules: &mut crate::style::TransitionRules, timing: Transition) {
        if self == Self::BorderColor {
            for edge in Self::BORDER_EDGES {
                rules.remove(&edge);
            }
        }
        rules.insert(self, timing);
    }

    pub(crate) fn timing(self, rules: &crate::style::TransitionRules) -> Option<Transition> {
        rules
            .get(&self)
            .or_else(|| {
                self.border_edge()
                    .and_then(|_| rules.get(&Self::BorderColor))
            })
            .copied()
    }
}

impl AsRef<[TransitionProperty]> for TransitionProperty {
    fn as_ref(&self) -> &[Self] {
        std::slice::from_ref(self)
    }
}

/// Timing applied when the target value of an element property changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transition {
    curve: Curve,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Curve {
    Timed { duration: Duration, easing: Easing },
    Spring { stiffness: f32, damping_ratio: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Easing {
    Linear,
    EaseOut,
    CubicBezier { x1: f32, y1: f32, x2: f32, y2: f32 },
}

/// Settled threshold for analytical spring tracks (normalized displacement and velocity).
const SPRING_POSITION_EPSILON: f64 = 1e-4;
const SPRING_VELOCITY_EPSILON: f64 = 1e-3;
const SPRING_MAX_SECONDS: f64 = 10.0;
const VELOCITY_TRANSFER_LIMIT: f64 = 50.0;

impl Transition {
    /// Creates a linear transition. A zero duration applies the target immediately.
    pub fn new(duration: Duration) -> Self {
        Self {
            curve: Curve::Timed {
                duration,
                easing: Easing::Linear,
            },
        }
    }

    /// Starts quickly and decelerates quadratically towards the target.
    pub fn ease_out(mut self) -> Self {
        if let Curve::Timed { easing, .. } = &mut self.curve {
            *easing = Easing::EaseOut;
        }
        self
    }

    /// Creates a transition shaped by a cubic Bezier curve from `(0, 0)` to `(1, 1)`.
    ///
    /// Horizontal control points `x1` and `x2` are clamped to `0.0..=1.0`. Non-finite
    /// parameters fall back to a linear curve.
    pub fn cubic_bezier(duration: Duration, x1: f32, y1: f32, x2: f32, y2: f32) -> Self {
        let easing = if x1.is_finite() && y1.is_finite() && x2.is_finite() && y2.is_finite() {
            Easing::CubicBezier {
                x1: x1.clamp(0.0, 1.0),
                y1,
                x2: x2.clamp(0.0, 1.0),
                y2,
            }
        } else {
            Easing::Linear
        };
        Self {
            curve: Curve::Timed { duration, easing },
        }
    }

    /// Creates a damped harmonic spring transition (unit mass).
    ///
    /// `damping_ratio < 1.0` produces an underdamped bounce, `1.0` is critically damped,
    /// and `> 1.0` is overdamped. Non-positive or non-finite parameters apply immediately.
    pub fn spring(stiffness: f32, damping_ratio: f32) -> Self {
        if !stiffness.is_finite()
            || stiffness <= 0.0
            || !damping_ratio.is_finite()
            || damping_ratio <= 0.0
        {
            return Self::new(Duration::ZERO);
        }
        Self {
            curve: Curve::Spring {
                stiffness,
                damping_ratio,
            },
        }
    }

    /// Returns `true` when this transition applies the target immediately without animation.
    pub fn is_immediate(self) -> bool {
        matches!(self.curve, Curve::Timed { duration, .. } if duration.is_zero())
    }

    /// Evaluates normalized progress at `elapsed` from rest, returning `(progress, finished)`.
    pub fn sample(self, elapsed: Duration) -> (f32, bool) {
        let (progress, _, finished) = self.evaluate(elapsed, 0.0);
        (progress as f32, finished)
    }

    fn evaluate(self, elapsed: Duration, initial_velocity: f64) -> (f64, f64, bool) {
        match self.curve {
            Curve::Timed { duration, easing } => {
                if duration.is_zero() || elapsed >= duration {
                    return (1.0, 0.0, true);
                }
                if elapsed.is_zero() {
                    return (0.0, 0.0, false);
                }
                let secs = duration.as_secs_f64();
                let t = elapsed.as_secs_f64() / secs;
                let (p, dp_dt) = match easing {
                    Easing::Linear => (t, 1.0),
                    Easing::EaseOut => (t * (2.0 - t), 2.0 - 2.0 * t),
                    Easing::CubicBezier { x1, y1, x2, y2 } => {
                        cubic_bezier_eval(t, x1 as f64, y1 as f64, x2 as f64, y2 as f64)
                    }
                };
                (p, dp_dt / secs, false)
            }
            Curve::Spring {
                stiffness,
                damping_ratio,
            } => {
                let t = elapsed.as_secs_f64();
                if t <= 0.0 {
                    return (0.0, initial_velocity, false);
                }
                let (x, v) = spring_eval(
                    t,
                    f64::from(stiffness),
                    f64::from(damping_ratio),
                    initial_velocity,
                );
                let finished = t >= SPRING_MAX_SECONDS
                    || (x.abs() < SPRING_POSITION_EPSILON && v.abs() < SPRING_VELOCITY_EPSILON);
                if finished {
                    (1.0, 0.0, true)
                } else {
                    (1.0 + x, v, false)
                }
            }
        }
    }
}

fn cubic_bezier_eval(t: f64, x1: f64, y1: f64, x2: f64, y2: f64) -> (f64, f64) {
    let cx = 3.0 * x1;
    let bx = 3.0 * (x2 - x1) - cx;
    let ax = 1.0 - cx - bx;

    let cy = 3.0 * y1;
    let by = 3.0 * (y2 - y1) - cy;
    let ay = 1.0 - cy - by;

    let sample_x = |u: f64| ((ax * u + bx) * u + cx) * u;
    let sample_dx = |u: f64| (3.0 * ax * u + 2.0 * bx) * u + cx;
    let sample_y = |u: f64| ((ay * u + by) * u + cy) * u;
    let sample_dy = |u: f64| (3.0 * ay * u + 2.0 * by) * u + cy;

    let mut lo = 0.0;
    let mut hi = 1.0;
    let mut u = t;
    for _ in 0..8 {
        let err = sample_x(u) - t;
        if err.abs() < 1e-7 {
            break;
        }
        if err < 0.0 {
            lo = u;
        } else {
            hi = u;
        }
        let dx = sample_dx(u);
        if dx.abs() < 1e-6 {
            u = 0.5 * (lo + hi);
        } else {
            let next = u - err / dx;
            u = if next > lo && next < hi {
                next
            } else {
                0.5 * (lo + hi)
            };
        }
    }
    // Refine with bisection if Newton did not reach tolerance on a steep segment.
    for _ in 0..24 {
        let err = sample_x(u) - t;
        if err.abs() < 1e-7 {
            break;
        }
        if err < 0.0 {
            lo = u;
        } else {
            hi = u;
        }
        u = 0.5 * (lo + hi);
    }
    let dx = sample_dx(u);
    let dy_dt = if dx.abs() > 1e-6 {
        sample_dy(u) / dx
    } else {
        0.0
    };
    (sample_y(u), dy_dt)
}

/// Evaluates displacement `x(t)` (from `-1.0` toward `0.0`) and velocity `x'(t)` of a unit-mass spring.
fn spring_eval(t: f64, stiffness: f64, zeta: f64, v0: f64) -> (f64, f64) {
    let omega = stiffness.sqrt();
    let x0 = -1.0;
    if (zeta - 1.0).abs() < 1e-4 {
        let a = x0;
        let b = v0 + omega * x0;
        let decay = (-omega * t).exp();
        let x = decay * (a + b * t);
        let v = decay * (b - omega * (a + b * t));
        (x, v)
    } else if zeta < 1.0 {
        let omega_d = omega * (1.0 - zeta * zeta).sqrt();
        let a = x0;
        let b = (v0 + zeta * omega * x0) / omega_d;
        let decay = (-zeta * omega * t).exp();
        let (sin, cos) = (omega_d * t).sin_cos();
        let x = decay * (a * cos + b * sin);
        let v = decay
            * ((b * omega_d - a * zeta * omega) * cos - (a * omega_d + b * zeta * omega) * sin);
        (x, v)
    } else {
        let s = omega * (zeta * zeta - 1.0).sqrt();
        let r1 = -zeta * omega + s;
        let r2 = -zeta * omega - s;
        let c1 = (v0 - r2 * x0) / (r1 - r2);
        let c2 = x0 - c1;
        let e1 = (r1 * t).exp();
        let e2 = (r2 * t).exp();
        let x = c1 * e1 + c2 * e2;
        let v = c1 * r1 * e1 + c2 * r2 * e2;
        (x, v)
    }
}

struct Track<T, D> {
    data: D,
    timing: Transition,
    start: Option<Duration>,
    from: T,
    target: T,
    initial_velocity: f64,
    last_velocity: f64,
}

#[derive(Default)]
pub(crate) struct Transitions {
    pub(crate) opacity: Tracks<f32>,
    pub(crate) transforms: Tracks<crate::transform::Operations>,
    pub(crate) dimensions: Tracks<ComputedLength, (NodeId, Dimension)>,
    pub(crate) flex_factors: Tracks<f32, (NodeId, FlexFactor)>,
    pub(crate) gaps: Tracks<Pixels>,
    pub(crate) margins:
        Tracks<crate::styled_body::MarginLengths, NodeId, crate::styled_body::ApplyMargin>,
    pub(crate) box_edges:
        Tracks<Edges, (NodeId, crate::styled_body::BoxEdges), crate::styled_body::ApplyBoxEdges>,
    pub(crate) radii: Tracks<Corners<Pixels>, NodeId, Corners<Pixels>>,
    pub(crate) shadows: Tracks<ShadowLayers>,
    pub(crate) lengths: Tracks<Pixels, (NodeId, TransitionProperty)>,
    pub(crate) colors: Tracks<Rgba, (NodeId, TransitionProperty)>,
    pub(crate) foregrounds: Tracks<Rgba, NodeId, crate::Signal<crate::Ink>>,
    pub(crate) palette_position: Tracks<f32>,
}

impl Transitions {
    pub(crate) fn is_active(&self) -> bool {
        !self.opacity.active.is_empty()
            || !self.transforms.active.is_empty()
            || !self.dimensions.active.is_empty()
            || !self.flex_factors.active.is_empty()
            || !self.gaps.active.is_empty()
            || !self.box_edges.active.is_empty()
            || !self.margins.active.is_empty()
            || !self.radii.active.is_empty()
            || !self.shadows.active.is_empty()
            || !self.lengths.active.is_empty()
            || !self.colors.active.is_empty()
            || !self.foregrounds.active.is_empty()
            || !self.palette_position.active.is_empty()
    }

    pub(crate) fn remove(&mut self, id: NodeId) {
        self.opacity.remove(id);
        self.transforms.remove(id);
        self.gaps.remove(id);
        for kind in crate::styled_body::BoxEdges::ALL {
            self.box_edges.remove_with_data((id, kind));
        }
        self.margins.remove_with_data(id);
        for factor in FlexFactor::ALL {
            self.flex_factors.remove((id, factor));
        }
        self.radii.remove_with_data(id);
        self.shadows.remove(id);
        for dimension in Dimension::ALL {
            self.dimensions.remove((id, dimension));
        }
        for property in TransitionProperty::COLORS {
            self.colors.remove((id, property));
        }
        for property in TransitionProperty::PAINT_LENGTHS {
            self.lengths.remove((id, property));
        }
        self.foregrounds.remove_with_data(id);
        self.palette_position.remove(id);
    }
}

pub(crate) struct Tracks<T, K = NodeId, D = ()> {
    active: HashMap<K, Track<T, D>>,
    last_frame: Duration,
}

impl<T, K, D> Default for Tracks<T, K, D> {
    fn default() -> Self {
        Self {
            active: HashMap::new(),
            last_frame: Duration::ZERO,
        }
    }
}

pub(crate) type ShadowLayers = SmallVec<[BoxShadow<Pixels>; 2]>;

pub(crate) trait Interpolate: Clone + PartialEq {
    fn interpolate(&self, target: &Self, progress: f32) -> Self;

    /// Projects the old segment onto the new segment so a retargeted spring keeps velocity.
    fn velocity_transfer(
        old_from: &Self,
        old_target: &Self,
        current: &Self,
        new_target: &Self,
    ) -> f64 {
        let _ = (old_from, old_target, current, new_target);
        0.0
    }
}

fn scalar_transfer(old_delta: f64, new_delta: f64) -> f64 {
    if new_delta.abs() > 1e-6 {
        (old_delta / new_delta).clamp(-VELOCITY_TRANSFER_LIMIT, VELOCITY_TRANSFER_LIMIT)
    } else {
        0.0
    }
}

fn vector_transfer<const N: usize>(old_delta: [f64; N], new_delta: [f64; N]) -> f64 {
    let denom: f64 = new_delta.iter().map(|d| d * d).sum();
    if denom > 1e-9 {
        let numer: f64 = old_delta.iter().zip(new_delta).map(|(a, b)| a * b).sum();
        (numer / denom).clamp(-VELOCITY_TRANSFER_LIMIT, VELOCITY_TRANSFER_LIMIT)
    } else {
        0.0
    }
}

impl Interpolate for f32 {
    fn interpolate(&self, target: &Self, t: f32) -> Self {
        *self + (*target - *self) * t
    }

    fn velocity_transfer(
        old_from: &Self,
        old_target: &Self,
        current: &Self,
        new_target: &Self,
    ) -> f64 {
        scalar_transfer(
            f64::from(*old_target) - f64::from(*old_from),
            f64::from(*new_target) - f64::from(*current),
        )
    }
}

impl Interpolate for Pixels {
    fn interpolate(&self, target: &Self, t: f32) -> Self {
        let start = f64::from(*self);
        px((start + (f64::from(*target) - start) * f64::from(t)) as f32)
    }

    fn velocity_transfer(
        old_from: &Self,
        old_target: &Self,
        current: &Self,
        new_target: &Self,
    ) -> f64 {
        scalar_transfer(
            f64::from(*old_target) - f64::from(*old_from),
            f64::from(*new_target) - f64::from(*current),
        )
    }
}

impl TransitionProperty {
    pub(crate) fn flex_factor(self) -> Option<FlexFactor> {
        match self {
            Self::FlexGrow => Some(FlexFactor::Grow),
            Self::FlexShrink => Some(FlexFactor::Shrink),
            _ => None,
        }
    }

    pub(crate) fn dimension(self) -> Option<Dimension> {
        Some(match self {
            Self::FlexBasis => Dimension::FlexBasis,
            Self::Width => Dimension::Width,
            Self::Height => Dimension::Height,
            Self::MinWidth => Dimension::MinWidth,
            Self::MaxWidth => Dimension::MaxWidth,
            Self::MinHeight => Dimension::MinHeight,
            Self::MaxHeight => Dimension::MaxHeight,
            _ => return None,
        })
    }
}

impl Interpolate for ComputedLength {
    fn interpolate(&self, target: &Self, t: f32) -> Self {
        match (*self, *target) {
            (Self::Pixels(a), Self::Pixels(b)) => Self::Pixels(a.interpolate(&b, t)),
            (Self::Fraction(a), Self::Fraction(b)) => Self::Fraction(a.interpolate(&b, t)),
            _ => {
                let (a, x) = self.components();
                let (b, y) = target.components();
                Self::Mixed(a.interpolate(&b, t), x.interpolate(&y, t))
            }
        }
    }

    fn velocity_transfer(
        old_from: &Self,
        old_target: &Self,
        current: &Self,
        new_target: &Self,
    ) -> f64 {
        let (a0, f0) = old_from.components();
        let (a1, f1) = old_target.components();
        let (c0, cf0) = current.components();
        let (c1, cf1) = new_target.components();
        vector_transfer(
            [f64::from(a1) - f64::from(a0), f64::from(f1) - f64::from(f0)],
            [
                f64::from(c1) - f64::from(c0),
                f64::from(cf1) - f64::from(cf0),
            ],
        )
    }
}

impl Interpolate for Option<ComputedLength> {
    fn interpolate(&self, target: &Self, t: f32) -> Self {
        match (self, target) {
            (Some(a), Some(b)) => Some(a.interpolate(b, t)),
            _ => *target,
        }
    }

    fn velocity_transfer(
        old_from: &Self,
        old_target: &Self,
        current: &Self,
        new_target: &Self,
    ) -> f64 {
        match (old_from, old_target, current, new_target) {
            (Some(a), Some(b), Some(c), Some(d)) => ComputedLength::velocity_transfer(a, b, c, d),
            _ => 0.0,
        }
    }
}

impl<T> Edges<T> {
    pub(crate) fn zip_map(self, target: Self, mut f: impl FnMut(T, T) -> T) -> Self {
        Self {
            top: f(self.top, target.top),
            right: f(self.right, target.right),
            bottom: f(self.bottom, target.bottom),
            left: f(self.left, target.left),
        }
    }
}

impl<T: Interpolate> Interpolate for Edges<T> {
    fn interpolate(&self, target: &Self, t: f32) -> Self {
        Self {
            top: self.top.interpolate(&target.top, t),
            right: self.right.interpolate(&target.right, t),
            bottom: self.bottom.interpolate(&target.bottom, t),
            left: self.left.interpolate(&target.left, t),
        }
    }

    fn velocity_transfer(
        old_from: &Self,
        old_target: &Self,
        current: &Self,
        new_target: &Self,
    ) -> f64 {
        let parts = [
            T::velocity_transfer(
                &old_from.top,
                &old_target.top,
                &current.top,
                &new_target.top,
            ),
            T::velocity_transfer(
                &old_from.right,
                &old_target.right,
                &current.right,
                &new_target.right,
            ),
            T::velocity_transfer(
                &old_from.bottom,
                &old_target.bottom,
                &current.bottom,
                &new_target.bottom,
            ),
            T::velocity_transfer(
                &old_from.left,
                &old_target.left,
                &current.left,
                &new_target.left,
            ),
        ];
        let mut sum = 0.0;
        let mut count = 0.0;
        for part in parts {
            if part != 0.0 {
                sum += part;
                count += 1.0;
            }
        }
        if count > 0.0 { sum / count } else { 0.0 }
    }
}

impl Interpolate for Corners<Pixels> {
    fn interpolate(&self, target: &Self, t: f32) -> Self {
        Self {
            top_left: self.top_left.interpolate(&target.top_left, t),
            top_right: self.top_right.interpolate(&target.top_right, t),
            bottom_right: self.bottom_right.interpolate(&target.bottom_right, t),
            bottom_left: self.bottom_left.interpolate(&target.bottom_left, t),
        }
    }

    fn velocity_transfer(
        old_from: &Self,
        old_target: &Self,
        current: &Self,
        new_target: &Self,
    ) -> f64 {
        vector_transfer(
            [
                f64::from(old_target.top_left) - f64::from(old_from.top_left),
                f64::from(old_target.top_right) - f64::from(old_from.top_right),
                f64::from(old_target.bottom_right) - f64::from(old_from.bottom_right),
                f64::from(old_target.bottom_left) - f64::from(old_from.bottom_left),
            ],
            [
                f64::from(new_target.top_left) - f64::from(current.top_left),
                f64::from(new_target.top_right) - f64::from(current.top_right),
                f64::from(new_target.bottom_right) - f64::from(current.bottom_right),
                f64::from(new_target.bottom_left) - f64::from(current.bottom_left),
            ],
        )
    }
}

impl Interpolate for Rgba {
    fn interpolate(&self, target: &Self, t: f32) -> Self {
        let color =
            |c: Rgba| color::AlphaColor::<color::Srgb>::from_rgba8(c.red, c.green, c.blue, c.alpha);
        let mixed = color(*self)
            .lerp_rect(color(*target), t.clamp(0.0, 1.0))
            .to_rgba8();
        Rgba::new(mixed.r, mixed.g, mixed.b, mixed.a)
    }

    fn velocity_transfer(
        old_from: &Self,
        old_target: &Self,
        current: &Self,
        new_target: &Self,
    ) -> f64 {
        vector_transfer(
            [
                f64::from(old_target.red) - f64::from(old_from.red),
                f64::from(old_target.green) - f64::from(old_from.green),
                f64::from(old_target.blue) - f64::from(old_from.blue),
                f64::from(old_target.alpha) - f64::from(old_from.alpha),
            ],
            [
                f64::from(new_target.red) - f64::from(current.red),
                f64::from(new_target.green) - f64::from(current.green),
                f64::from(new_target.blue) - f64::from(current.blue),
                f64::from(new_target.alpha) - f64::from(current.alpha),
            ],
        )
    }
}

fn transparent_shadow(like: BoxShadow<Pixels>) -> BoxShadow<Pixels> {
    BoxShadow {
        x: px(0.0),
        y: px(0.0),
        blur: px(0.0),
        spread: px(0.0),
        color: Rgba::new(like.color.red, like.color.green, like.color.blue, 0),
        inset: like.inset,
    }
}

fn interpolate_shadow(a: BoxShadow<Pixels>, b: BoxShadow<Pixels>, t: f32) -> BoxShadow<Pixels> {
    if a.inset != b.inset {
        return if t < 0.5 { a } else { b };
    }
    BoxShadow {
        x: a.x.interpolate(&b.x, t),
        y: a.y.interpolate(&b.y, t),
        blur: a.blur.interpolate(&b.blur, t).max(px(0.0)),
        spread: a.spread.interpolate(&b.spread, t),
        color: a.color.interpolate(&b.color, t),
        inset: a.inset,
    }
}

impl Interpolate for ShadowLayers {
    fn interpolate(&self, target: &Self, t: f32) -> Self {
        let count = self.len().max(target.len());
        let mut out = SmallVec::with_capacity(count);
        for i in 0..count {
            let layer = match (self.get(i).copied(), target.get(i).copied()) {
                (Some(a), Some(b)) => interpolate_shadow(a, b, t),
                (Some(a), None) => interpolate_shadow(a, transparent_shadow(a), t),
                (None, Some(b)) => interpolate_shadow(transparent_shadow(b), b, t),
                (None, None) => unreachable!(),
            };
            out.push(layer);
        }
        out
    }

    fn velocity_transfer(
        old_from: &Self,
        old_target: &Self,
        current: &Self,
        new_target: &Self,
    ) -> f64 {
        let count = old_from
            .len()
            .max(old_target.len())
            .max(current.len())
            .max(new_target.len());
        let mut numer = 0.0;
        let mut denom = 0.0;
        for i in 0..count {
            let pair = |a: Option<BoxShadow<Pixels>>, b: Option<BoxShadow<Pixels>>| match (a, b) {
                (Some(a), Some(b)) => (a, b),
                (Some(a), None) => (a, transparent_shadow(a)),
                (None, Some(b)) => (transparent_shadow(b), b),
                (None, None) => (
                    BoxShadow {
                        x: px(0.0),
                        y: px(0.0),
                        blur: px(0.0),
                        spread: px(0.0),
                        color: Rgba::new(0, 0, 0, 0),
                        inset: false,
                    },
                    BoxShadow {
                        x: px(0.0),
                        y: px(0.0),
                        blur: px(0.0),
                        spread: px(0.0),
                        color: Rgba::new(0, 0, 0, 0),
                        inset: false,
                    },
                ),
            };
            let (of, ot) = pair(old_from.get(i).copied(), old_target.get(i).copied());
            let (cf, ct) = pair(current.get(i).copied(), new_target.get(i).copied());
            let old_d = [
                f64::from(ot.x) - f64::from(of.x),
                f64::from(ot.y) - f64::from(of.y),
                f64::from(ot.blur) - f64::from(of.blur),
                f64::from(ot.spread) - f64::from(of.spread),
                f64::from(ot.color.alpha) - f64::from(of.color.alpha),
            ];
            let new_d = [
                f64::from(ct.x) - f64::from(cf.x),
                f64::from(ct.y) - f64::from(cf.y),
                f64::from(ct.blur) - f64::from(cf.blur),
                f64::from(ct.spread) - f64::from(cf.spread),
                f64::from(ct.color.alpha) - f64::from(cf.color.alpha),
            ];
            for (a, b) in old_d.into_iter().zip(new_d) {
                numer += a * b;
                denom += b * b;
            }
        }
        if denom > 1e-9 {
            (numer / denom).clamp(-VELOCITY_TRANSFER_LIMIT, VELOCITY_TRANSFER_LIMIT)
        } else {
            0.0
        }
    }
}

impl<T: Interpolate, K: Copy + Eq + Hash> Tracks<T, K> {
    pub(crate) fn remove(&mut self, key: K) -> Option<T> {
        self.remove_with_data(key).map(|(target, ())| target)
    }

    pub(crate) fn retarget(
        &mut self,
        key: K,
        current: T,
        target: T,
        timing: Option<Transition>,
    ) -> T {
        self.retarget_with_data(key, current, target, timing, ())
    }

    pub(crate) fn advance(
        &mut self,
        now: Duration,
        mut apply: impl FnMut(K, T) -> crate::Result<()>,
    ) -> crate::Result<()> {
        self.advance_with_data(now, |key, value, ()| apply(key, value))
    }
}

impl<T: Interpolate, K: Copy + Eq + Hash, D: Copy> Tracks<T, K, D> {
    pub(crate) fn remove_with_data(&mut self, key: K) -> Option<(T, D)> {
        self.active
            .remove(&key)
            .map(|track| (track.target, track.data))
    }

    pub(crate) fn retarget_with_data(
        &mut self,
        key: K,
        current: T,
        target: T,
        timing: Option<Transition>,
        data: D,
    ) -> T {
        let Some(timing) = timing.filter(|t| !t.is_immediate() && current != target) else {
            self.remove_with_data(key);
            return target;
        };
        let previous = self.active.get(&key);
        if previous.is_some_and(|track| track.target == target && track.timing == timing) {
            return current;
        }
        // A retargeted track starts at the time of the value currently on screen and carries
        // the previous velocity into spring tracks for continuous reversal.
        let (start, initial_velocity) = match previous {
            Some(track) => {
                let start = track.start.map(|_| self.last_frame);
                let velocity = match timing.curve {
                    Curve::Spring { .. } => {
                        track.last_velocity
                            * T::velocity_transfer(&track.from, &track.target, &current, &target)
                    }
                    Curve::Timed { .. } => 0.0,
                };
                (start, velocity)
            }
            None => (None, 0.0),
        };
        self.active.insert(
            key,
            Track {
                data,
                timing,
                start,
                from: current.clone(),
                target,
                initial_velocity,
                last_velocity: initial_velocity,
            },
        );
        current
    }

    pub(crate) fn advance_with_data(
        &mut self,
        now: Duration,
        mut apply: impl FnMut(K, T, D) -> crate::Result<()>,
    ) -> crate::Result<()> {
        self.advance_with_completion(now, |key, value, data, _| apply(key, value, data))
    }

    pub(crate) fn advance_with_completion(
        &mut self,
        now: Duration,
        mut apply: impl FnMut(K, T, D, bool) -> crate::Result<()>,
    ) -> crate::Result<()> {
        self.last_frame = now;
        let mut result = Ok(());
        self.active.retain(|&key, track| {
            if result.is_err() {
                return true;
            }
            let elapsed = now.saturating_sub(*track.start.get_or_insert(now));
            let (progress, velocity, finished) =
                track.timing.evaluate(elapsed, track.initial_velocity);
            track.last_velocity = velocity;
            let value = if finished {
                track.target.clone()
            } else if elapsed.is_zero() {
                track.from.clone()
            } else {
                track.from.interpolate(&track.target, progress as f32)
            };
            result = apply(key, value, track.data, finished);
            !finished || result.is_err()
        });
        result
    }
}

//! Realistic cylindrical page-curl transition (Apple Books style) with GPU WGSL and CPU parity,
//! supporting both single-page and two-page spread layouts, translucent or solid paper backs,
//! programmatic turns, and live 2D corner-grab scrubbing with zero-jump commit/rebound.
use std::{cell::RefCell, f32::consts::PI, rc::Rc, sync::OnceLock, time::Duration};

use solor::{
    CpuLayerPair, FilterRegion, LayerShader, Rgba, SnapshotTransitionSpec, ease_out_cubic, rgb,
};

const PAGE_CURL_WGSL: &str = include_str!("page_curl.wgsl");

/// Default warm paper tint used for the back face of a curled single page.
const DEFAULT_PAPER_TINT: Rgba = rgb(0xf4f1ea);
/// Default curl cylinder radius expressed as a fraction of the active leaf width.
const DEFAULT_RADIUS_FRACTION: f32 = 0.115;
/// Maximum fold-line tilt angle (radians) enforced so extreme vertical drags stay well-behaved.
const MAX_TILT_ANGLE: f32 = 0.72; // ~41 degrees

/// Page binding layout for [`PageCurl`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PageCurlLayout {
    /// Full-viewport single page bound on the left edge (LTR).
    ///
    /// Forward turns curl the current page off to the left; backward turns unroll the previous
    /// page back in from the left edge.
    #[default]
    Single,
    /// Two-page book spread bound along the vertical center spine (`x = width / 2`).
    ///
    /// Forward turns lift the right half of the current spread across the center spine; the back
    /// of the curling leaf displays the left half of the next spread so it lands seamlessly.
    /// Backward turns mirror the motion from the left half across the spine.
    Spread,
}

/// Direction of a [`PageCurl`] page turn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PageCurlDirection {
    /// Advances to the next page (right-to-left curl).
    #[default]
    Next,
    /// Returns to the previous page (left-to-right curl).
    Previous,
}

/// Appearance of the back side of a curled page in [`PageCurlLayout::Single`] mode.
///
/// In [`PageCurlLayout::Spread`] mode, the back of the curling leaf always renders the opposite
/// page from the target spread (`second`) so the turn completes seamlessly.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PageCurlBack {
    /// Semi-transparent paper tint blended with the mirrored front content (Apple Books style).
    ///
    /// `bleed` is in `0.0..=1.0`, where `0.0` is opaque paper and `0.28` is a subtle ink
    /// bleed-through.
    Translucent {
        /// Paper base tint RGB color.
        tint: Rgba,
        /// Amount of mirrored front content visible through the paper (`0.0..=1.0`).
        bleed: f32,
    },
    /// Opaque matte paper back colored with the provided RGB tint.
    Solid(Rgba),
}

impl Default for PageCurlBack {
    fn default() -> Self {
        Self::Translucent {
            tint: DEFAULT_PAPER_TINT,
            bleed: 0.28,
        }
    }
}

/// Resolved 2D cylinder-curl parameters passed to both GPU WGSL and CPU compositors.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageCurlPose {
    /// Fold-line unit normal angle in radians (`n = (cos(angle), sin(angle))`), pointing toward
    /// the lifted corner / revealed side.
    pub angle: f32,
    /// Fold-line offset `A · n` normalized by the viewport width.
    pub fold_pos: f32,
    /// Cylinder radius normalized by the viewport width (`>= 0.0`).
    pub radius: f32,
    /// Packed integer mode, shadow strength, bleed, and back-face RGB tint.
    pub packed_flags: f32,
}

impl PageCurlPose {
    /// Packs the pose into the `[f32; 4]` uniform array consumed by [`PageCurl::shader`].
    pub fn to_params(self) -> [f32; 4] {
        [self.angle, self.fold_pos, self.radius, self.packed_flags]
    }
}

/// Configurable cylindrical page-curl transition.
///
/// Works both as a standalone timed [`SnapshotTransitionSpec`] (via [`Self::into_spec`]) and as
/// a live 2D corner-grab interactive transition (via [`Self::into_interactive_spec`]).
#[derive(Clone, Copy, Debug)]
pub struct PageCurl {
    layout: PageCurlLayout,
    direction: PageCurlDirection,
    back: PageCurlBack,
    duration: Duration,
    easing: fn(f32) -> f32,
    radius_fraction: f32,
    shadow_strength: f32,
    /// Normalized vertical anchor (`0.0` = top corner, `0.5` = middle edge, `1.0` = bottom corner)
    /// used for programmatic (timed) page turns.
    anchor_y: f32,
    /// Subtle tilt factor for programmatic turns (`0.0` = strictly vertical fold, `0.18` = gentle
    /// natural corner lift).
    auto_tilt: f32,
}

impl Default for PageCurl {
    fn default() -> Self {
        Self::next()
    }
}

impl PageCurl {
    /// Creates a forward (`Next`) single-page curl with default paper styling.
    pub fn next() -> Self {
        Self {
            layout: PageCurlLayout::Single,
            direction: PageCurlDirection::Next,
            back: PageCurlBack::default(),
            duration: Duration::from_millis(520),
            easing: ease_out_cubic,
            radius_fraction: DEFAULT_RADIUS_FRACTION,
            shadow_strength: 0.85,
            anchor_y: 0.82,
            auto_tilt: 0.16,
        }
    }

    /// Creates a backward (`Previous`) single-page curl with default paper styling.
    pub fn previous() -> Self {
        Self::next().direction(PageCurlDirection::Previous)
    }

    /// Selects single-page or two-page spread binding.
    pub fn layout(mut self, layout: PageCurlLayout) -> Self {
        self.layout = layout;
        self
    }

    /// Selects forward (`Next`) or backward (`Previous`) turn direction.
    pub fn direction(mut self, direction: PageCurlDirection) -> Self {
        self.direction = direction;
        self
    }

    /// Configures the back-face paper tint and translucency for [`PageCurlLayout::Single`].
    pub fn back(mut self, back: PageCurlBack) -> Self {
        self.back = back;
        self
    }

    /// Sets the timed animation duration (`520ms` by default).
    pub fn duration(mut self, duration: Duration) -> Self {
        self.duration = duration;
        self
    }

    /// Sets the easing curve for timed playback.
    pub fn easing(mut self, easing: fn(f32) -> f32) -> Self {
        self.easing = easing;
        self
    }

    /// Sets the cylinder radius as a fraction of the active leaf width (`0.04..=0.25`).
    pub fn curl_radius(mut self, fraction: f32) -> Self {
        self.radius_fraction = fraction.clamp(0.04, 0.25);
        self
    }

    /// Sets shadow intensity (`0.0` = no shadows, `1.0` = full depth shadows).
    pub fn shadow_strength(mut self, strength: f32) -> Self {
        self.shadow_strength = strength.clamp(0.0, 1.0);
        self
    }

    /// Sets the normalized vertical corner anchor (`0.0` = top, `1.0` = bottom) for timed turns.
    pub fn anchor_y(mut self, y: f32) -> Self {
        self.anchor_y = y.clamp(0.0, 1.0);
        self
    }

    /// Sets the natural corner-lift tilt for timed turns (`0.0..=0.4`).
    pub fn tilt(mut self, tilt: f32) -> Self {
        self.auto_tilt = tilt.clamp(0.0, 0.4);
        self
    }

    /// Returns the shared WGSL [`LayerShader`] for GPU rendering and [`solor::SnapshotTransition::prewarm`].
    pub fn shader() -> LayerShader {
        static SHADER: OnceLock<LayerShader> = OnceLock::new();
        SHADER
            .get_or_init(|| LayerShader::new(PAGE_CURL_WGSL))
            .clone()
    }

    fn mode_bits(self) -> u32 {
        match (self.layout, self.direction) {
            (PageCurlLayout::Single, PageCurlDirection::Next) => 0,
            (PageCurlLayout::Single, PageCurlDirection::Previous) => 1,
            (PageCurlLayout::Spread, PageCurlDirection::Next) => 2,
            (PageCurlLayout::Spread, PageCurlDirection::Previous) => 3,
        }
    }

    fn packed_flags(self) -> f32 {
        let mode = self.mode_bits() & 3;
        let shadow = (self.shadow_strength.clamp(0.0, 1.0) * 15.0).round() as u32 & 15;
        let (tint, bleed) = match self.back {
            PageCurlBack::Translucent { tint, bleed } => (tint, bleed.clamp(0.0, 1.0)),
            PageCurlBack::Solid(tint) => (tint, 0.0),
        };
        let bleed_q = (bleed * 15.0).round() as u32 & 15;
        let tr = ((f32::from(tint.red) / 255.0) * 15.0).round() as u32 & 15;
        let tg = ((f32::from(tint.green) / 255.0) * 15.0).round() as u32 & 15;
        let tb = ((f32::from(tint.blue) / 255.0) * 15.0).round() as u32 & 15;
        let packed = mode | (shadow << 2) | (bleed_q << 6) | (tr << 10) | (tg << 14) | (tb << 18);
        packed as f32
    }

    /// Evaluates the pose for a programmatic (timed) page turn at eased progress `p` (`0.0..=1.0`).
    pub fn pose_at(self, progress: f32) -> PageCurlPose {
        let p = progress.clamp(0.0, 1.0);
        let packed_flags = self.packed_flags();
        // Smooth bell-shaped curl radius that starts flat (0), swells in the middle, and flattens at 1.
        let r_envelope = (p * PI).sin().powf(0.65);
        let leaf_w_norm = match self.layout {
            PageCurlLayout::Single => 1.0,
            PageCurlLayout::Spread => 0.5,
        };
        let r = self.radius_fraction * leaf_w_norm * r_envelope;

        // Gentle natural tilt strongest in the first half and straightening cleanly as the page lands.
        // Pulling a bottom corner up-left produces `vy = anchor_y - finger_y > 0` (`angle > 0`);
        // pulling a top corner down-left produces `vy < 0` (`angle < 0`).
        let corner_sign = if self.anchor_y >= 0.5 { 1.0 } else { -1.0 };
        let tilt = self.auto_tilt * corner_sign * (p * PI).sin() * (1.0 - 0.35 * p);

        match (self.layout, self.direction) {
            (PageCurlLayout::Single, PageCurlDirection::Next) => {
                if p <= 0.0005 {
                    return PageCurlPose {
                        angle: 0.0,
                        fold_pos: 1.05,
                        radius: 0.0,
                        packed_flags,
                    };
                }
                if p >= 0.9995 {
                    return PageCurlPose {
                        angle: 0.0,
                        fold_pos: -0.05,
                        radius: 0.0,
                        packed_flags,
                    };
                }
                let angle = tilt;
                let (nx, ny) = (angle.cos(), angle.sin());
                // Sweep fold line smoothly from outside right edge (+1.02) to past left edge (-PI*r - margin).
                let anchor_proj = nx * 1.0 + ny * self.anchor_y;
                let end_proj = -PI * r - ny.abs() * 0.55 - 0.02;
                let fold_pos = anchor_proj + (end_proj - anchor_proj) * p;
                PageCurlPose {
                    angle,
                    fold_pos,
                    radius: r,
                    packed_flags,
                }
            }
            (PageCurlLayout::Single, PageCurlDirection::Previous) => {
                if p <= 0.0005 {
                    return PageCurlPose {
                        angle: 0.0,
                        fold_pos: -0.05,
                        radius: 0.0,
                        packed_flags,
                    };
                }
                if p >= 0.9995 {
                    return PageCurlPose {
                        angle: 0.0,
                        fold_pos: 1.05,
                        radius: 0.0,
                        packed_flags,
                    };
                }
                let angle = tilt;
                let (nx, ny) = (angle.cos(), angle.sin());
                let start_proj = -r - ny.abs() * 0.45 - 0.02;
                let end_proj = nx * 1.0 + ny.max(0.0) + 0.02;
                let fold_pos = start_proj + (end_proj - start_proj) * p;
                PageCurlPose {
                    angle,
                    fold_pos,
                    radius: r,
                    packed_flags,
                }
            }
            (PageCurlLayout::Spread, PageCurlDirection::Next) => {
                if p <= 0.0005 {
                    return PageCurlPose {
                        angle: 0.0,
                        fold_pos: 1.05,
                        radius: 0.0,
                        packed_flags,
                    };
                }
                if p >= 0.9995 {
                    return PageCurlPose {
                        angle: 0.0,
                        fold_pos: 0.5,
                        radius: 0.0,
                        packed_flags,
                    };
                }
                // Solve from synthetic finger gliding smoothly from right edge (1.0) to left edge (0.0).
                let fx = 1.0 - p;
                let fy = (self.anchor_y - tilt * 0.35).clamp(0.0, 1.0);
                solve_interactive_pose(self, [1.0, self.anchor_y], [fx, fy], 1.0, Some(p))
            }
            (PageCurlLayout::Spread, PageCurlDirection::Previous) => {
                if p <= 0.0005 {
                    return PageCurlPose {
                        angle: PI,
                        fold_pos: 0.05,
                        radius: 0.0,
                        packed_flags,
                    };
                }
                if p >= 0.9995 {
                    return PageCurlPose {
                        angle: PI,
                        fold_pos: -0.5,
                        radius: 0.0,
                        packed_flags,
                    };
                }
                let fx = p;
                let fy = (self.anchor_y - tilt * 0.35).clamp(0.0, 1.0);
                solve_interactive_pose(self, [0.0, self.anchor_y], [fx, fy], 1.0, Some(p))
            }
        }
    }

    /// Converts this effect into a timed [`SnapshotTransitionSpec`] ready for
    /// [`solor::SnapshotTransition::start`].
    pub fn into_spec(self) -> SnapshotTransitionSpec {
        SnapshotTransitionSpec::new(Self::shader(), self.duration)
            .with_cpu(CpuLayerPair::new(cpu_page_curl))
            .easing(self.easing)
            .with_params_fn(move |_, eased| self.pose_at(eased).to_params())
    }

    /// Converts this effect into an interactive [`SnapshotTransitionSpec`] paired with a
    /// [`PageCurlHandle`] that updates the live 2D corner-grab pose during dragging and blends
    /// seamlessly from the exact release angle during [`solor::SnapshotTransition::finish`] or
    /// [`solor::SnapshotTransition::revert`].
    ///
    /// `anchor` is the normalized `(x, y)` grab origin on the page (`0.0..=1.0`), and `aspect` is
    /// `height / width` of the page surface (used for physically accurate circular spine binding).
    pub fn into_interactive_spec(
        self,
        anchor: [f32; 2],
        aspect: f32,
    ) -> (SnapshotTransitionSpec, PageCurlHandle) {
        let state = Rc::new(RefCell::new(InteractiveCurlState {
            config: self,
            anchor: [anchor[0].clamp(0.0, 1.0), anchor[1].clamp(0.0, 1.0)],
            finger: [anchor[0].clamp(0.0, 1.0), anchor[1].clamp(0.0, 1.0)],
            aspect: aspect.clamp(0.2, 5.0),
            settle: None,
        }));
        let state_for_eval = Rc::clone(&state);
        let spec = SnapshotTransitionSpec::new(Self::shader(), self.duration)
            .with_cpu(CpuLayerPair::new(cpu_page_curl))
            .easing(self.easing)
            .with_params_fn(move |_, eased| state_for_eval.borrow().eval(eased).to_params());
        (spec, PageCurlHandle { state })
    }
}

impl From<PageCurl> for SnapshotTransitionSpec {
    fn from(effect: PageCurl) -> Self {
        effect.into_spec()
    }
}

#[derive(Clone, Copy, Debug)]
enum SettlePhase {
    /// Completing from `(from_progress, from_finger)` smoothly to `progress = 1.0`.
    Commit {
        from_progress: f32,
        from_finger: [f32; 2],
    },
    /// Rebounding from `(from_progress, from_finger)` smoothly back to `progress = 0.0`.
    Revert {
        from_progress: f32,
        from_finger: [f32; 2],
    },
}

#[derive(Clone, Copy, Debug)]
struct InteractiveCurlState {
    config: PageCurl,
    anchor: [f32; 2],
    finger: [f32; 2],
    aspect: f32,
    settle: Option<SettlePhase>,
}

impl InteractiveCurlState {
    fn eval(&self, eased: f32) -> PageCurlPose {
        match self.settle {
            None => {
                solve_interactive_pose(self.config, self.anchor, self.finger, self.aspect, None)
            }
            Some(SettlePhase::Commit {
                from_progress,
                from_finger,
            }) => {
                let span = (1.0 - from_progress).max(1e-4);
                let t = ((eased - from_progress) / span).clamp(0.0, 1.0);
                let target_finger = commit_target_finger(self.config, self.anchor);
                let fx = from_finger[0] + (target_finger[0] - from_finger[0]) * t;
                let fy = from_finger[1] + (target_finger[1] - from_finger[1]) * t;
                let progress_hint = from_progress + (1.0 - from_progress) * t;
                if t >= 0.999 {
                    return self.config.pose_at(1.0);
                }
                solve_interactive_pose(
                    self.config,
                    self.anchor,
                    [fx, fy],
                    self.aspect,
                    Some(progress_hint),
                )
            }
            Some(SettlePhase::Revert {
                from_progress,
                from_finger,
            }) => {
                let span = from_progress.max(1e-4);
                // `t` starts at 1.0 on release and unwinds to 0.0 at rest.
                let t = (eased / span).clamp(0.0, 1.0);
                let target_finger = revert_target_finger(self.config, self.anchor);
                let fx = target_finger[0] + (from_finger[0] - target_finger[0]) * t;
                let fy = target_finger[1] + (from_finger[1] - target_finger[1]) * t;
                if t <= 0.001 {
                    return self.config.pose_at(0.0);
                }
                solve_interactive_pose(
                    self.config,
                    self.anchor,
                    [fx, fy],
                    self.aspect,
                    Some(eased.clamp(0.0, 1.0)),
                )
            }
        }
    }
}

/// Live interactive handle returned by [`PageCurl::into_interactive_spec`].
///
/// Feed pointer/touch/trackpad coordinates via [`Self::set_finger`] while scrubbing, then call
/// [`Self::begin_commit`] right before [`solor::SnapshotTransition::finish`] or
/// [`Self::begin_revert`] right before [`solor::SnapshotTransition::revert`] so the transition
/// completes or rebounds smoothly from the exact release fold line with zero visual jump.
#[derive(Clone)]
pub struct PageCurlHandle {
    state: Rc<RefCell<InteractiveCurlState>>,
}

impl PageCurlHandle {
    /// Updates the live normalized finger position `(x, y)` (in `0.0..=1.0`, though values may
    /// extend slightly past page bounds during drags) and returns the scalar turn progress
    /// (`0.0..=1.0`) suitable for [`solor::SnapshotTransition::set_progress`].
    pub fn set_finger(&self, finger: [f32; 2], aspect: f32) -> f32 {
        let mut st = self.state.borrow_mut();
        st.settle = None;
        st.finger = finger;
        st.aspect = aspect.clamp(0.2, 5.0);
        finger_progress(st.config, finger)
    }

    /// Locks the current finger pose as the starting point for a zero-jump completion animation
    /// driven by [`solor::SnapshotTransition::finish`].
    pub fn begin_commit(&self, current_progress: f32) {
        let mut st = self.state.borrow_mut();
        st.settle = Some(SettlePhase::Commit {
            from_progress: current_progress.clamp(0.0, 0.999),
            from_finger: st.finger,
        });
    }

    /// Locks the current finger pose as the starting point for a zero-jump rebound animation
    /// driven by [`solor::SnapshotTransition::revert`].
    pub fn begin_revert(&self, current_progress: f32) {
        let mut st = self.state.borrow_mut();
        st.settle = Some(SettlePhase::Revert {
            from_progress: current_progress.clamp(0.001, 1.0),
            from_finger: st.finger,
        });
    }

    /// Evaluates the current resolved [`PageCurlPose`] at `progress` (useful for testing).
    pub fn pose(&self, progress: f32) -> PageCurlPose {
        self.state.borrow().eval(progress)
    }
}

fn finger_progress(config: PageCurl, finger: [f32; 2]) -> f32 {
    match config.direction {
        PageCurlDirection::Next => (1.0 - finger[0]).clamp(0.0, 1.0),
        PageCurlDirection::Previous => finger[0].clamp(0.0, 1.0),
    }
}

fn commit_target_finger(config: PageCurl, anchor: [f32; 2]) -> [f32; 2] {
    match (config.layout, config.direction) {
        // Pull virtual finger past the left edge so the single page clears completely.
        (PageCurlLayout::Single, PageCurlDirection::Next) => [-1.35, anchor[1]],
        (PageCurlLayout::Single, PageCurlDirection::Previous) => [1.05, anchor[1]],
        // Spread leaf lands flat when the corner arrives at the opposite edge.
        (PageCurlLayout::Spread, PageCurlDirection::Next) => [0.0, anchor[1]],
        (PageCurlLayout::Spread, PageCurlDirection::Previous) => [1.0, anchor[1]],
    }
}

fn revert_target_finger(config: PageCurl, anchor: [f32; 2]) -> [f32; 2] {
    match config.direction {
        PageCurlDirection::Next => [1.0, anchor[1]],
        PageCurlDirection::Previous => [0.0, anchor[1]],
    }
}

/// Constrains `finger` (in aspect-scaled pixel-equivalent coordinates where `x ∈ [0, 1]`,
/// `y ∈ [0, aspect]`) so the grabbed edge point cannot stretch away from the bound spine segment
/// `(spine_x, 0) .. (spine_x, aspect)`.
fn clamp_to_spine(finger: [f32; 2], anchor: [f32; 2], spine_x: f32, aspect: f32) -> [f32; 2] {
    let mut fx = finger[0];
    let mut fy = finger[1];
    let r_top = (anchor[0] - spine_x).hypot(anchor[1]);
    let r_bot = (anchor[0] - spine_x).hypot(aspect - anchor[1]);
    for _ in 0..2 {
        // Top spine hinge at (spine_x, 0).
        let dx_t = fx - spine_x;
        let dy_t = fy;
        let d_t = dx_t.hypot(dy_t);
        if d_t > r_top && d_t > 1e-5 {
            let s = r_top / d_t;
            fx = spine_x + dx_t * s;
            fy = dy_t * s;
        }
        // Bottom spine hinge at (spine_x, aspect).
        let dx_b = fx - spine_x;
        let dy_b = fy - aspect;
        let d_b = dx_b.hypot(dy_b);
        if d_b > r_bot && d_b > 1e-5 {
            let s = r_bot / d_b;
            fx = spine_x + dx_b * s;
            fy = aspect + dy_b * s;
        }
    }
    [fx, fy]
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Solves a physically constrained cylindrical curl pose from `(anchor, finger)` in normalized
/// `[0..1]` page coordinates with `aspect = height / width`.
pub(crate) fn solve_interactive_pose(
    config: PageCurl,
    anchor: [f32; 2],
    finger: [f32; 2],
    aspect: f32,
    progress_hint: Option<f32>,
) -> PageCurlPose {
    let packed_flags = config.packed_flags();
    let aspect = aspect.clamp(0.2, 5.0);

    match (config.layout, config.direction) {
        (PageCurlLayout::Single, PageCurlDirection::Next) => {
            let ay = anchor[1].clamp(0.0, 1.0) * aspect;
            let anchor_p = [1.0_f32, ay];
            let raw_fx = finger[0].min(1.0);
            let raw_fy = finger[1] * aspect;
            // Apply spine constraint while dragging inside the viewport; during commit glide past
            // x < 0 let the page sweep smoothly off the left edge.
            let f_p = if raw_fx >= 0.0 {
                clamp_to_spine([raw_fx, raw_fy], anchor_p, 0.0, aspect)
            } else {
                // Smoothly straighten vertical offset as the page glides off-screen.
                let off = (-raw_fx / 1.35).clamp(0.0, 1.0);
                let edge_clamped = clamp_to_spine([0.0, raw_fy], anchor_p, 0.0, aspect);
                [raw_fx, edge_clamped[1] + (ay - edge_clamped[1]) * off]
            };

            let vx = anchor_p[0] - f_p[0];
            let vy = anchor_p[1] - f_p[1];
            let dist = vx.hypot(vy);
            if dist < 1e-4 {
                return PageCurlPose {
                    angle: 0.0,
                    fold_pos: 1.05,
                    radius: 0.0,
                    packed_flags,
                };
            }
            let angle = vy
                .atan2(vx.max(1e-4))
                .clamp(-MAX_TILT_ANGLE, MAX_TILT_ANGLE);
            let (nx, ny) = (angle.cos(), angle.sin());
            let pull = (anchor_p[0] - f_p[0]) * nx + (anchor_p[1] - f_p[1]) * ny;
            let r_max = config.radius_fraction;
            let r_in = smoothstep(0.0, r_max * 2.2, pull);
            let r_out = 1.0 - smoothstep(1.55, 2.25, pull);
            let r = (r_max * r_in * r_out).max(0.0);
            let fold_pos = (anchor_p[0] * nx + anchor_p[1] * ny) - 0.5 * (pull + PI * r);
            PageCurlPose {
                angle,
                fold_pos,
                radius: r,
                packed_flags,
            }
        }
        (PageCurlLayout::Single, PageCurlDirection::Previous) => {
            // Unroll `second` in from the left edge so its curling ridge sits right under `finger`.
            let fx = finger[0].clamp(0.0, 1.05);
            if fx <= 0.0005 {
                return PageCurlPose {
                    angle: 0.0,
                    fold_pos: -0.05,
                    radius: 0.0,
                    packed_flags,
                };
            }
            if fx >= 0.9995 {
                return PageCurlPose {
                    angle: 0.0,
                    fold_pos: 1.05,
                    radius: 0.0,
                    packed_flags,
                };
            }
            let ay = anchor[1].clamp(0.0, 1.0) * aspect;
            let fy = finger[1].clamp(-0.2, 1.2) * aspect;
            // Subtle natural tilt following vertical finger drift, straightening near completion.
            let end_straighten = 1.0 - smoothstep(0.7, 1.0, fx);
            let angle = (((ay - fy) * 0.45).atan2(1.0) * end_straighten)
                .clamp(-MAX_TILT_ANGLE * 0.7, MAX_TILT_ANGLE * 0.7);
            let (nx, ny) = (angle.cos(), angle.sin());
            let r_max = config.radius_fraction;
            let r = r_max * smoothstep(0.0, 0.16, fx) * (1.0 - smoothstep(0.76, 1.0, fx));
            // Place cylinder outer ridge (`d == r`) directly through `(fx, fy)`!
            let fold_pos = fx * nx + fy * ny - r;
            PageCurlPose {
                angle,
                fold_pos,
                radius: r,
                packed_flags,
            }
        }
        (PageCurlLayout::Spread, PageCurlDirection::Next) => {
            // Right leaf `[0.5, 1.0]` bound to center spine `x = 0.5`.
            let ay = anchor[1].clamp(0.0, 1.0) * aspect;
            let anchor_p = [1.0_f32, ay];
            let clamped = clamp_to_spine(
                [finger[0].clamp(0.0, 1.0), finger[1] * aspect],
                anchor_p,
                0.5,
                aspect,
            );
            // Smoothly flatten tilt as the page approaches the opposite edge (`progress -> 1`).
            let p_est = progress_hint.unwrap_or_else(|| (1.0 - clamped[0]).clamp(0.0, 1.0));
            let flatten = smoothstep(0.82, 1.0, p_est);
            let f_p = [clamped[0], clamped[1] + (ay - clamped[1]) * flatten];

            let vx = anchor_p[0] - f_p[0];
            let vy = anchor_p[1] - f_p[1];
            let dist = vx.hypot(vy);
            if dist < 1e-4 {
                return PageCurlPose {
                    angle: 0.0,
                    fold_pos: 1.05,
                    radius: 0.0,
                    packed_flags,
                };
            }
            let angle = vy
                .atan2(vx.max(1e-4))
                .clamp(-MAX_TILT_ANGLE, MAX_TILT_ANGLE);
            let (nx, ny) = (angle.cos(), angle.sin());
            let pull = (anchor_p[0] - f_p[0]) * nx + (anchor_p[1] - f_p[1]) * ny;
            let r_max = config.radius_fraction * 0.5;
            let r_in = smoothstep(0.0, r_max * 2.4, pull);
            let r_out = 1.0 - smoothstep(0.76, 1.0, p_est);
            let r = (r_max * r_in * r_out).max(0.0);
            let raw_fold = (anchor_p[0] * nx + anchor_p[1] * ny) - 0.5 * (pull + PI * r);
            // Never push the fold line past the center spine `x = 0.5`.
            let spine_min = 0.5 * nx + ay * ny;
            let fold_pos = raw_fold.max(spine_min);
            PageCurlPose {
                angle,
                fold_pos,
                radius: r,
                packed_flags,
            }
        }
        (PageCurlLayout::Spread, PageCurlDirection::Previous) => {
            // Exact horizontal mirror of Spread Next!
            let mirrored_anchor = [1.0 - anchor[0], anchor[1]];
            let mirrored_finger = [1.0 - finger[0], finger[1]];
            let mirrored = solve_interactive_pose(
                config.direction(PageCurlDirection::Next),
                mirrored_anchor,
                mirrored_finger,
                aspect,
                progress_hint,
            );
            // Mirror normal `(nx, ny) -> (-nx, ny)` and fold line `x' = 1 - x`:
            // `(-nx) * x + ny * y = (-nx) * (1 - x') + ny * y = -nx + (nx * x' + ny * y) = fold_pos - nx`.
            let nx = mirrored.angle.cos();
            let ny = mirrored.angle.sin();
            let angle = ny.atan2(-nx);
            let fold_pos = mirrored.fold_pos - nx;
            PageCurlPose {
                angle,
                fold_pos,
                radius: mirrored.radius,
                packed_flags,
            }
        }
    }
}

#[inline]
fn cpu_sample_linear(src: &[[u8; 4]], width: usize, height: usize, px: f32, py: f32) -> [f32; 4] {
    if width == 0 || height == 0 {
        return [0.0; 4];
    }
    let sx = (px - 0.5).clamp(0.0, (width - 1) as f32);
    let sy = (py - 0.5).clamp(0.0, (height - 1) as f32);
    let x0 = sx.floor() as usize;
    let y0 = sy.floor() as usize;
    let x1 = (x0 + 1).min(width - 1);
    let y1 = (y0 + 1).min(height - 1);
    let fx = sx - x0 as f32;
    let fy = sy - y0 as f32;

    let c00 = src[y0 * width + x0];
    let c10 = src[y0 * width + x1];
    let c01 = src[y1 * width + x0];
    let c11 = src[y1 * width + x1];

    let w00 = (1.0 - fx) * (1.0 - fy);
    let w10 = fx * (1.0 - fy);
    let w01 = (1.0 - fx) * fy;
    let w11 = fx * fy;

    const INV255: f32 = 1.0 / 255.0;
    [
        (f32::from(c00[0]) * w00
            + f32::from(c10[0]) * w10
            + f32::from(c01[0]) * w01
            + f32::from(c11[0]) * w11)
            * INV255,
        (f32::from(c00[1]) * w00
            + f32::from(c10[1]) * w10
            + f32::from(c01[1]) * w01
            + f32::from(c11[1]) * w11)
            * INV255,
        (f32::from(c00[2]) * w00
            + f32::from(c10[2]) * w10
            + f32::from(c01[2]) * w01
            + f32::from(c11[2]) * w11)
            * INV255,
        (f32::from(c00[3]) * w00
            + f32::from(c10[3]) * w10
            + f32::from(c01[3]) * w01
            + f32::from(c11[3]) * w11)
            * INV255,
    ]
}

#[inline]
fn cpu_shade(c: [f32; 4], shade: f32, spec: f32) -> [f32; 4] {
    let a = c[3];
    [
        (c[0] * shade + spec * a).min(a),
        (c[1] * shade + spec * a).min(a),
        (c[2] * shade + spec * a).min(a),
        a,
    ]
}

#[inline]
fn cpu_over(top: [f32; 4], cov: f32, bottom: [f32; 4]) -> [f32; 4] {
    let k = cov.clamp(0.0, 1.0);
    let ta = top[3] * k;
    let inv = 1.0 - ta;
    [
        top[0] * k + bottom[0] * inv,
        top[1] * k + bottom[1] * inv,
        top[2] * k + bottom[2] * inv,
        ta + bottom[3] * inv,
    ]
}

#[inline]
fn cpu_rect_coverage(qx: f32, qy: f32, min_x: f32, max_x: f32, h: f32) -> f32 {
    let dx = (qx - min_x).min(max_x - qx);
    let dy = qy.min(h - qy);
    smoothstep(-0.6, 0.6, dx.min(dy))
}

#[inline]
fn cpu_rect_outside_dist(qx: f32, qy: f32, min_x: f32, max_x: f32, h: f32) -> f32 {
    let ox = (min_x - qx).max((qx - max_x).max(0.0));
    let oy = (-qy).max((qy - h).max(0.0));
    ox.hypot(oy)
}

#[inline]
fn to_rgba8(c: [f32; 4]) -> [u8; 4] {
    [
        (c[0].clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
        (c[1].clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
        (c[2].clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
        (c[3].clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
    ]
}

/// CPU compositor matching [`PAGE_CURL_WGSL`] for software-rendered views and parity tests.
fn cpu_page_curl(
    first: &[[u8; 4]],
    second: &[[u8; 4]],
    out: &mut [[u8; 4]],
    region: FilterRegion,
    params: [f32; 4],
) {
    let ew = region.extent.width as usize;
    let eh = region.extent.height as usize;
    if ew == 0 || eh == 0 {
        return;
    }

    let w = region.size.width.get().max(1.0);
    let h = region.size.height.get().max(1.0);
    let scale = region.scale.0 as f32;
    let inv_scale = 1.0 / scale;
    let off_x = region.offset[0] as f32;
    let off_y = region.offset[1] as f32;

    let packed = (params[3].max(0.0) + 0.5) as u32;
    let mode = packed & 3;
    let shadow_strength = ((packed >> 2) & 15) as f32 / 15.0;
    let back_bleed = ((packed >> 6) & 15) as f32 / 15.0;
    let back_tint = [
        ((packed >> 10) & 15) as f32 / 15.0,
        ((packed >> 14) & 15) as f32 / 15.0,
        ((packed >> 18) & 15) as f32 / 15.0,
    ];

    let angle = params[0];
    let (nx, ny) = (angle.cos(), angle.sin());
    let fold_c = params[1] * w;
    let r = (params[2] * w).max(0.0);

    let is_spread = mode >= 2;
    let half_w = w * 0.5;
    let leaf_min_x = if mode == 2 { half_w } else { 0.0 };
    let leaf_max_x = if mode == 3 { half_w } else { w };
    let flap_min_x = if mode == 2 {
        leaf_min_x - 0.75
    } else {
        leaf_min_x
    };
    let flap_max_x = if mode == 3 {
        leaf_max_x + 0.75
    } else {
        leaf_max_x
    };

    let lift_factor = (r / (w * 0.025).max(4.0)).clamp(0.0, 1.0);
    let gutter_w = (w * 0.03).max(10.0);
    let shadow_span = (r * 1.45).max(10.0);
    let y_fade_span = (r * 1.2).max(12.0);
    let flap_shadow_span = (r * 0.95).max(8.0);
    let crease_span = (r * 0.9).max(6.0);

    let sample_at = |is_second: bool, lx: f32, ly: f32| -> [f32; 4] {
        let sx = lx.clamp(0.0, w) * scale - off_x;
        let sy = ly.clamp(0.0, h) * scale - off_y;
        let src = if is_second { second } else { first };
        cpu_sample_linear(src, ew, eh, sx, sy)
    };

    let sample_back = |qx: f32, qy: f32| -> [f32; 4] {
        if is_spread {
            return sample_at(true, w - qx, qy);
        }
        let src = sample_at(mode == 1, qx, qy);
        let a = src[3];
        let inv = 1.0 - back_bleed;
        [
            back_tint[0] * a * inv + src[0] * back_bleed,
            back_tint[1] * a * inv + src[1] * back_bleed,
            back_tint[2] * a * inv + src[2] * back_bleed,
            a,
        ]
    };

    for y in 0..eh {
        let py = (off_y + y as f32 + 0.5) * inv_scale;
        let row = y * ew;
        for x in 0..ew {
            let px = (off_x + x as f32 + 0.5) * inv_scale;
            let d = px * nx + py * ny - fold_c;

            let under_is_second = match mode {
                0 => true,
                1 => false,
                2 => px >= half_w,
                _ => px < half_w,
            };
            let idx = row + x;
            let under_base = {
                let raw = if under_is_second {
                    second[idx]
                } else {
                    first[idx]
                };
                [
                    f32::from(raw[0]) / 255.0,
                    f32::from(raw[1]) / 255.0,
                    f32::from(raw[2]) / 255.0,
                    f32::from(raw[3]) / 255.0,
                ]
            };

            let spine_shade = if is_spread && lift_factor > 0.0 {
                let g = (1.0 - (px - half_w).abs() / gutter_w).clamp(0.0, 1.0);
                1.0 - 0.14 * shadow_strength * lift_factor * g * g
            } else {
                1.0
            };

            let ridge_y = py - ny * d;
            let out_y = (-ridge_y).max((ridge_y - h).max(0.0));
            let y_fade = (1.0 - out_y / y_fade_span).clamp(0.0, 1.0);

            let color = if d >= r {
                let past = d - r;
                let s = (1.0 - past / shadow_span).clamp(0.0, 1.0);
                let under_shade =
                    (1.0 - 0.42 * shadow_strength * lift_factor * s * s * y_fade) * spine_shade;
                cpu_shade(under_base, under_shade, 0.0)
            } else if d >= 0.0 && r > 0.05 {
                let u = (d / r).clamp(0.0, 1.0);
                let theta = u.asin();
                let cos_t = (1.0 - u * u).max(0.0).sqrt();

                let contact = (0.46 + (0.42 - 0.46) * u) * y_fade;
                let under_shade = (1.0 - contact * shadow_strength * lift_factor) * spine_shade;
                let mut acc = cpu_shade(under_base, under_shade, 0.0);

                let edge_aa = smoothstep(0.0, 1.0, r - d);

                let qf_x = px + nx * (r * theta - d);
                let qf_y = py + ny * (r * theta - d);
                let qb_x = px + nx * (r * (PI - theta) - d);
                let qb_y = py + ny * (r * (PI - theta) - d);
                let front_raw_cov = cpu_rect_coverage(qf_x, qf_y, leaf_min_x, leaf_max_x, h);
                let back_raw_cov = cpu_rect_coverage(qb_x, qb_y, flap_min_x, flap_max_x, h);

                let mut cyl_col = [0.0_f32; 4];
                let mut cyl_cov = 0.0_f32;
                if front_raw_cov > 0.001 {
                    let front_col = sample_at(mode == 1, qf_x, qf_y);
                    let back_out = cpu_rect_outside_dist(qb_x, qb_y, leaf_min_x, leaf_max_x, h);
                    let bs = (1.0 - back_out / flap_shadow_span).clamp(0.0, 1.0);
                    let front_flap_shade = 1.0 - 0.34 * shadow_strength * lift_factor * bs * bs;
                    let front_shade = (0.82 + 0.18 * cos_t) * front_flap_shade * spine_shade;
                    let lit = cpu_shade(front_col, front_shade, 0.0);
                    cyl_col = [
                        lit[0] * front_raw_cov,
                        lit[1] * front_raw_cov,
                        lit[2] * front_raw_cov,
                        lit[3] * front_raw_cov,
                    ];
                    cyl_cov = front_raw_cov;
                }
                if back_raw_cov > 0.001 {
                    let back_col = sample_back(qb_x, qb_y);
                    let ridge_shade = 0.78 + 0.22 * (u * PI).sin();
                    let spec_t = (1.0 - (u - 0.56).abs() * 2.2).max(0.0);
                    let ridge_spec = 0.09 * lift_factor * spec_t * spec_t;
                    let lit_back = cpu_shade(back_col, ridge_shade, ridge_spec);
                    cyl_col = cpu_over(lit_back, back_raw_cov, cyl_col);
                    cyl_cov = cyl_cov.max(back_raw_cov);
                }
                if cyl_cov > 0.001 {
                    let ta = cyl_col[3] * edge_aa;
                    let inv = 1.0 - ta;
                    acc = [
                        cyl_col[0] * edge_aa + acc[0] * inv,
                        cyl_col[1] * edge_aa + acc[1] * inv,
                        cyl_col[2] * edge_aa + acc[2] * inv,
                        ta + acc[3] * inv,
                    ];
                }

                acc
            } else {
                let raw = if mode == 1 { second[idx] } else { first[idx] };
                let flat_base = [
                    f32::from(raw[0]) / 255.0,
                    f32::from(raw[1]) / 255.0,
                    f32::from(raw[2]) / 255.0,
                    f32::from(raw[3]) / 255.0,
                ];
                let qx = px + nx * (PI * r - 2.0 * d);
                let qy = py + ny * (PI * r - 2.0 * d);
                let flap_cov = cpu_rect_coverage(qx, qy, flap_min_x, flap_max_x, h);

                let flap_out = cpu_rect_outside_dist(qx, qy, leaf_min_x, leaf_max_x, h);
                let fs = (1.0 - flap_out / flap_shadow_span).clamp(0.0, 1.0);
                let flat_shade =
                    (1.0 - 0.34 * shadow_strength * lift_factor * fs * fs) * spine_shade;
                let mut acc = cpu_shade(flat_base, flat_shade, 0.0);

                if flap_cov > 0.001 {
                    let back_col = sample_back(qx, qy);
                    let crease_t = ((-d) / crease_span).clamp(0.0, 1.0);
                    let flap_shade = (0.78 + 0.20 * crease_t) * (1.0 + (spine_shade - 1.0) * 0.5);
                    let final_shade = 1.0 + (flap_shade - 1.0) * lift_factor;
                    acc = cpu_over(cpu_shade(back_col, final_shade, 0.0), flap_cov, acc);
                }

                acc
            };

            out[idx] = to_rgba8(color);
        }
    }
}

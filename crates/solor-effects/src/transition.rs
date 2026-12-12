//! Built-in GPU WGSL and CPU-parity effects for [`solor::SnapshotTransition`].
//!
//! Each effect produces a [`SnapshotTransitionSpec`] carrying both a WGSL [`LayerShader`]
//! (compatible with `solor-render-gpu`) and a matching [`CpuLayerPair`] pixel compositor
//! (compatible with `solor-render-cpu`).
use std::{sync::OnceLock, time::Duration};

use solor::{CpuLayerPair, FilterRegion, LayerShader, SnapshotTransitionSpec, ease_out_cubic};

const CIRCULAR_REVEAL_WGSL: &str = r#"
fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    let progress = clamp(params.x, 0.0, 1.0);
    if progress <= 0.0 { return sample_first(uv); }
    if progress >= 1.0 { return sample_second(uv); }
    let origin = vec2f(params.y, params.z) * size;
    let feather = max(params.w, 1.0);
    let max_delta = max(origin, size - origin);
    let max_r = length(max_delta);
    let radius = progress * (max_r + feather) - feather * 0.5;
    let dist = length(uv * size - origin);
    let mask = 1.0 - smoothstep(radius - feather * 0.5, radius + feather * 0.5, dist);
    return mix(sample_first(uv), sample_second(uv), mask);
}
"#;

const WAVE_REVEAL_WGSL: &str = r#"
fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    let progress = clamp(params.x, 0.0, 1.0);
    if progress <= 0.0 { return sample_first(uv); }
    if progress >= 1.0 { return sample_second(uv); }
    let origin = vec2f(params.y, params.z) * size;
    let amp = max(params.w, 0.0) * sin(progress * 3.14159265);
    let feather = 28.0;
    let max_delta = max(origin, size - origin);
    let max_r = length(max_delta) + amp;
    let radius = progress * (max_r + feather) - feather * 0.5;
    let delta = uv * size - origin;
    let dist = length(delta);
    let theta = atan2(delta.y, delta.x);
    let wave = sin(theta * 9.0 + progress * 6.2831853) * amp;
    let mask = 1.0 - smoothstep(radius + wave - feather * 0.5, radius + wave + feather * 0.5, dist);
    return mix(sample_first(uv), sample_second(uv), mask);
}
"#;

const DIRECTIONAL_WIPE_WGSL: &str = r#"
fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    let progress = clamp(params.x, 0.0, 1.0);
    if progress <= 0.0 { return sample_first(uv); }
    if progress >= 1.0 { return sample_second(uv); }
    let angle = params.y;
    let feather = max(params.z, 0.002);
    let dir = vec2f(cos(angle), sin(angle));
    let span = abs(dir.x) + abs(dir.y);
    let proj = dot(uv - vec2f(0.5, 0.5), dir) / max(span, 0.001) + 0.5;
    let edge = progress * (1.0 + feather) - feather * 0.5;
    let mask = 1.0 - smoothstep(edge - feather * 0.5, edge + feather * 0.5, proj);
    let _unused = size.x;
    return mix(sample_first(uv), sample_second(uv), mask);
}
"#;

const CROSSFADE_WGSL: &str = r#"
fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f {
    let progress = clamp(params.x, 0.0, 1.0);
    let _unused = size.x;
    return mix(sample_first(uv), sample_second(uv), progress);
}
"#;

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn mix_premul(a: [u8; 4], b: [u8; 4], t: f32) -> [u8; 4] {
    if t <= 0.0 {
        return a;
    }
    if t >= 1.0 {
        return b;
    }
    let inv = 1.0 - t;
    [
        (f32::from(a[0]) * inv + f32::from(b[0]) * t + 0.5) as u8,
        (f32::from(a[1]) * inv + f32::from(b[1]) * t + 0.5) as u8,
        (f32::from(a[2]) * inv + f32::from(b[2]) * t + 0.5) as u8,
        (f32::from(a[3]) * inv + f32::from(b[3]) * t + 0.5) as u8,
    ]
}

fn cpu_circular_reveal(
    first: &[[u8; 4]],
    second: &[[u8; 4]],
    out: &mut [[u8; 4]],
    region: FilterRegion,
    params: [f32; 4],
) {
    let progress = params[0].clamp(0.0, 1.0);
    if progress <= 0.0 {
        out.copy_from_slice(first);
        return;
    }
    if progress >= 1.0 {
        out.copy_from_slice(second);
        return;
    }
    let w = region.size.width.get().max(1.0);
    let h = region.size.height.get().max(1.0);
    let ox = params[1] * w;
    let oy = params[2] * h;
    let feather = params[3].max(1.0);
    let max_dx = ox.max(w - ox);
    let max_dy = oy.max(h - oy);
    let max_r = max_dx.hypot(max_dy);
    let radius = progress * (max_r + feather) - feather * 0.5;
    let edge0 = radius - feather * 0.5;
    let edge1 = radius + feather * 0.5;

    let inv_scale = 1.0 / region.scale.0 as f32;
    let off_x = region.offset[0] as f32;
    let off_y = region.offset[1] as f32;
    let ew = region.extent.width as usize;
    let eh = region.extent.height as usize;

    for y in 0..eh {
        let dy = (off_y + y as f32 + 0.5) * inv_scale - oy;
        let dy2 = dy * dy;
        let row = y * ew;
        for x in 0..ew {
            let dx = (off_x + x as f32 + 0.5) * inv_scale - ox;
            let dist = (dx * dx + dy2).sqrt();
            let mask = 1.0 - smoothstep(edge0, edge1, dist);
            let idx = row + x;
            out[idx] = mix_premul(first[idx], second[idx], mask);
        }
    }
}

fn cpu_wave_reveal(
    first: &[[u8; 4]],
    second: &[[u8; 4]],
    out: &mut [[u8; 4]],
    region: FilterRegion,
    params: [f32; 4],
) {
    let progress = params[0].clamp(0.0, 1.0);
    if progress <= 0.0 {
        out.copy_from_slice(first);
        return;
    }
    if progress >= 1.0 {
        out.copy_from_slice(second);
        return;
    }
    let w = region.size.width.get().max(1.0);
    let h = region.size.height.get().max(1.0);
    let ox = params[1] * w;
    let oy = params[2] * h;
    let amp = params[3].max(0.0) * (progress * std::f32::consts::PI).sin();
    let feather = 28.0_f32;
    let max_dx = ox.max(w - ox);
    let max_dy = oy.max(h - oy);
    let max_r = max_dx.hypot(max_dy) + amp;
    let radius = progress * (max_r + feather) - feather * 0.5;
    let phase = progress * std::f32::consts::TAU;

    let inv_scale = 1.0 / region.scale.0 as f32;
    let off_x = region.offset[0] as f32;
    let off_y = region.offset[1] as f32;
    let ew = region.extent.width as usize;
    let eh = region.extent.height as usize;

    for y in 0..eh {
        let dy = (off_y + y as f32 + 0.5) * inv_scale - oy;
        let dy2 = dy * dy;
        let row = y * ew;
        for x in 0..ew {
            let dx = (off_x + x as f32 + 0.5) * inv_scale - ox;
            let dist = (dx * dx + dy2).sqrt();
            let theta = dy.atan2(dx);
            let wave = (theta * 9.0 + phase).sin() * amp;
            let r = radius + wave;
            let mask = 1.0 - smoothstep(r - feather * 0.5, r + feather * 0.5, dist);
            let idx = row + x;
            out[idx] = mix_premul(first[idx], second[idx], mask);
        }
    }
}

fn cpu_directional_wipe(
    first: &[[u8; 4]],
    second: &[[u8; 4]],
    out: &mut [[u8; 4]],
    region: FilterRegion,
    params: [f32; 4],
) {
    let progress = params[0].clamp(0.0, 1.0);
    if progress <= 0.0 {
        out.copy_from_slice(first);
        return;
    }
    if progress >= 1.0 {
        out.copy_from_slice(second);
        return;
    }
    let angle = params[1];
    let feather = params[2].max(0.002);
    let (sin_a, cos_a) = angle.sin_cos();
    let span = (cos_a.abs() + sin_a.abs()).max(0.001);
    let edge = progress * (1.0 + feather) - feather * 0.5;
    let edge0 = edge - feather * 0.5;
    let edge1 = edge + feather * 0.5;

    let w = region.size.width.get().max(1.0);
    let h = region.size.height.get().max(1.0);
    let inv_scale = 1.0 / region.scale.0 as f32;
    let off_x = region.offset[0] as f32;
    let off_y = region.offset[1] as f32;
    let ew = region.extent.width as usize;
    let eh = region.extent.height as usize;

    for y in 0..eh {
        let v = ((off_y + y as f32 + 0.5) * inv_scale / h) - 0.5;
        let vy = v * sin_a;
        let row = y * ew;
        for x in 0..ew {
            let u = ((off_x + x as f32 + 0.5) * inv_scale / w) - 0.5;
            let proj = (u * cos_a + vy) / span + 0.5;
            let mask = 1.0 - smoothstep(edge0, edge1, proj);
            let idx = row + x;
            out[idx] = mix_premul(first[idx], second[idx], mask);
        }
    }
}

fn cpu_crossfade(
    first: &[[u8; 4]],
    second: &[[u8; 4]],
    out: &mut [[u8; 4]],
    _region: FilterRegion,
    params: [f32; 4],
) {
    let t = params[0].clamp(0.0, 1.0);
    if t <= 0.0 {
        out.copy_from_slice(first);
        return;
    }
    if t >= 1.0 {
        out.copy_from_slice(second);
        return;
    }
    for ((&a, &b), dst) in first.iter().zip(second.iter()).zip(out.iter_mut()) {
        *dst = mix_premul(a, b, t);
    }
}

/// Telegram-style circular reveal expanding from a normalized trigger point `(origin_x, origin_y)`.
#[derive(Clone, Copy, Debug)]
pub struct CircularReveal {
    /// Total animation duration (default `420ms`).
    pub duration: Duration,
    /// Normalized trigger origin `(x, y)` in `0.0..=1.0` (default `[0.5, 0.5]`).
    pub origin: [f32; 2],
    /// Soft feathered edge width in logical pixels (default `36.0`).
    pub feather: f32,
    /// Progress easing curve (default [`ease_out_cubic`]).
    pub easing: fn(f32) -> f32,
}

impl Default for CircularReveal {
    fn default() -> Self {
        Self {
            duration: Duration::from_millis(420),
            origin: [0.5, 0.5],
            feather: 36.0,
            easing: ease_out_cubic,
        }
    }
}

impl CircularReveal {
    /// Creates a circular reveal with default timing and centered origin.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the animation duration.
    pub fn duration(mut self, duration: Duration) -> Self {
        self.duration = duration;
        self
    }

    /// Sets the normalized reveal origin `(x, y)` in `0.0..=1.0`.
    pub fn origin(mut self, x: f32, y: f32) -> Self {
        self.origin = [x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)];
        self
    }

    /// Sets the feathered edge width in logical pixels.
    pub fn feather(mut self, feather_px: f32) -> Self {
        self.feather = feather_px.max(1.0);
        self
    }

    /// Sets the progress easing function.
    pub fn easing(mut self, easing: fn(f32) -> f32) -> Self {
        self.easing = easing;
        self
    }

    /// Returns the shared WGSL [`LayerShader`] for circular reveal.
    pub fn shader() -> LayerShader {
        static SHADER: OnceLock<LayerShader> = OnceLock::new();
        SHADER
            .get_or_init(|| LayerShader::new(CIRCULAR_REVEAL_WGSL))
            .clone()
    }

    /// Converts this effect into a [`SnapshotTransitionSpec`] ready for [`solor::SnapshotTransition::start`].
    pub fn into_spec(self) -> SnapshotTransitionSpec {
        SnapshotTransitionSpec::new(Self::shader(), self.duration)
            .with_cpu(CpuLayerPair::new(cpu_circular_reveal))
            .easing(self.easing)
            .params([self.origin[0], self.origin[1], self.feather])
    }
}

impl From<CircularReveal> for SnapshotTransitionSpec {
    fn from(effect: CircularReveal) -> Self {
        effect.into_spec()
    }
}

/// Circular reveal with an organic sinusoidal liquid-wave frontier.
#[derive(Clone, Copy, Debug)]
pub struct WaveReveal {
    /// Total animation duration (default `480ms`).
    pub duration: Duration,
    /// Normalized trigger origin `(x, y)` in `0.0..=1.0` (default `[0.5, 0.5]`).
    pub origin: [f32; 2],
    /// Peak radial ripple amplitude in logical pixels (default `18.0`).
    pub amplitude: f32,
    /// Progress easing curve (default [`ease_out_cubic`]).
    pub easing: fn(f32) -> f32,
}

impl Default for WaveReveal {
    fn default() -> Self {
        Self {
            duration: Duration::from_millis(480),
            origin: [0.5, 0.5],
            amplitude: 18.0,
            easing: ease_out_cubic,
        }
    }
}

impl WaveReveal {
    /// Creates a wave reveal with default timing and centered origin.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the animation duration.
    pub fn duration(mut self, duration: Duration) -> Self {
        self.duration = duration;
        self
    }

    /// Sets the normalized reveal origin `(x, y)` in `0.0..=1.0`.
    pub fn origin(mut self, x: f32, y: f32) -> Self {
        self.origin = [x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)];
        self
    }

    /// Sets the peak ripple amplitude in logical pixels.
    pub fn amplitude(mut self, amplitude_px: f32) -> Self {
        self.amplitude = amplitude_px.max(0.0);
        self
    }

    /// Sets the progress easing function.
    pub fn easing(mut self, easing: fn(f32) -> f32) -> Self {
        self.easing = easing;
        self
    }

    /// Returns the shared WGSL [`LayerShader`] for wave reveal.
    pub fn shader() -> LayerShader {
        static SHADER: OnceLock<LayerShader> = OnceLock::new();
        SHADER
            .get_or_init(|| LayerShader::new(WAVE_REVEAL_WGSL))
            .clone()
    }

    /// Converts this effect into a [`SnapshotTransitionSpec`].
    pub fn into_spec(self) -> SnapshotTransitionSpec {
        SnapshotTransitionSpec::new(Self::shader(), self.duration)
            .with_cpu(CpuLayerPair::new(cpu_wave_reveal))
            .easing(self.easing)
            .params([self.origin[0], self.origin[1], self.amplitude])
    }
}

impl From<WaveReveal> for SnapshotTransitionSpec {
    fn from(effect: WaveReveal) -> Self {
        effect.into_spec()
    }
}

/// Angled linear wipe across the subtree with a soft feathered edge.
#[derive(Clone, Copy, Debug)]
pub struct DirectionalWipe {
    /// Total animation duration (default `380ms`).
    pub duration: Duration,
    /// Sweep angle in radians (`0.0` = left-to-right, default `0.52` ~ 30 degrees).
    pub angle: f32,
    /// Normalized soft edge width as a fraction of the diagonal (default `0.16`).
    pub feather: f32,
    /// Progress easing curve (default [`ease_out_cubic`]).
    pub easing: fn(f32) -> f32,
}

impl Default for DirectionalWipe {
    fn default() -> Self {
        Self {
            duration: Duration::from_millis(380),
            angle: 0.52,
            feather: 0.16,
            easing: ease_out_cubic,
        }
    }
}

impl DirectionalWipe {
    /// Creates a diagonal directional wipe with default angle and duration.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the animation duration.
    pub fn duration(mut self, duration: Duration) -> Self {
        self.duration = duration;
        self
    }

    /// Sets the sweep angle in radians (`0.0` = left-to-right, `FRAC_PI_2` = top-to-bottom).
    pub fn angle(mut self, radians: f32) -> Self {
        self.angle = radians;
        self
    }

    /// Sets the normalized soft edge width (`0.002..=1.0`).
    pub fn feather(mut self, fraction: f32) -> Self {
        self.feather = fraction.clamp(0.002, 1.0);
        self
    }

    /// Sets the progress easing function.
    pub fn easing(mut self, easing: fn(f32) -> f32) -> Self {
        self.easing = easing;
        self
    }

    /// Returns the shared WGSL [`LayerShader`] for directional wipe.
    pub fn shader() -> LayerShader {
        static SHADER: OnceLock<LayerShader> = OnceLock::new();
        SHADER
            .get_or_init(|| LayerShader::new(DIRECTIONAL_WIPE_WGSL))
            .clone()
    }

    /// Converts this effect into a [`SnapshotTransitionSpec`].
    pub fn into_spec(self) -> SnapshotTransitionSpec {
        SnapshotTransitionSpec::new(Self::shader(), self.duration)
            .with_cpu(CpuLayerPair::new(cpu_directional_wipe))
            .easing(self.easing)
            .params([self.angle, self.feather, 0.0])
    }
}

impl From<DirectionalWipe> for SnapshotTransitionSpec {
    fn from(effect: DirectionalWipe) -> Self {
        effect.into_spec()
    }
}

/// Synchronized full-subtree cross-fade dissolve.
#[derive(Clone, Copy, Debug)]
pub struct CrossFade {
    /// Total animation duration (default `280ms`).
    pub duration: Duration,
    /// Progress easing curve (default [`ease_out_cubic`]).
    pub easing: fn(f32) -> f32,
}

impl Default for CrossFade {
    fn default() -> Self {
        Self {
            duration: Duration::from_millis(280),
            easing: ease_out_cubic,
        }
    }
}

impl CrossFade {
    /// Creates a synchronized cross-fade with default duration.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the animation duration.
    pub fn duration(mut self, duration: Duration) -> Self {
        self.duration = duration;
        self
    }

    /// Sets the progress easing function.
    pub fn easing(mut self, easing: fn(f32) -> f32) -> Self {
        self.easing = easing;
        self
    }

    /// Returns the shared WGSL [`LayerShader`] for cross-fade.
    pub fn shader() -> LayerShader {
        static SHADER: OnceLock<LayerShader> = OnceLock::new();
        SHADER
            .get_or_init(|| LayerShader::new(CROSSFADE_WGSL))
            .clone()
    }

    /// Converts this effect into a [`SnapshotTransitionSpec`].
    pub fn into_spec(self) -> SnapshotTransitionSpec {
        SnapshotTransitionSpec::new(Self::shader(), self.duration)
            .with_cpu(CpuLayerPair::new(cpu_crossfade))
            .easing(self.easing)
            .params([0.0, 0.0, 0.0])
    }
}

impl From<CrossFade> for SnapshotTransitionSpec {
    fn from(effect: CrossFade) -> Self {
        effect.into_spec()
    }
}

/// Named presets for building a [`SnapshotTransitionSpec`] from an interactive selector.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TransitionPreset {
    /// Expanding circular reveal from the trigger origin.
    #[default]
    CircularReveal,
    /// Expanding liquid-wave circular reveal from the trigger origin.
    WaveReveal,
    /// Diagonal feathered wipe across the view.
    DirectionalWipe,
    /// Synchronized full-frame cross-fade.
    CrossFade,
    /// Immediate cut without snapshot animation.
    Instant,
}

impl TransitionPreset {
    /// Builds a [`SnapshotTransitionSpec`] for this preset anchored at `origin` (`0.0..=1.0`).
    pub fn into_spec(self, origin: [f32; 2]) -> SnapshotTransitionSpec {
        match self {
            Self::CircularReveal => CircularReveal::new()
                .origin(origin[0], origin[1])
                .into_spec(),
            Self::WaveReveal => WaveReveal::new().origin(origin[0], origin[1]).into_spec(),
            Self::DirectionalWipe => DirectionalWipe::new().into_spec(),
            Self::CrossFade => CrossFade::new().into_spec(),
            Self::Instant => CrossFade::new().duration(Duration::ZERO).into_spec(),
        }
    }
}

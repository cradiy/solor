use solor::{
    FilterRegion, IntoElement, LayerShader, Pixels, style::Property, subtree_filter_with_params,
};

/// Displaces subtree pixels along two perpendicular sine waves.
#[derive(Debug, Clone, Copy)]
pub struct Wave {
    /// Maximum displacement along either axis in logical pixels.
    pub amplitude: Pixels,
    /// Logical distance over one cycle, with a minimum of one pixel.
    pub wavelength: Pixels,
}

impl Wave {
    /// Applies the distortion at a phase in radians. Bind the phase to a signal to animate.
    pub fn apply(
        self,
        content: impl IntoElement,
        phase: impl Into<Property<f32>>,
    ) -> impl IntoElement {
        let params = phase.into().map(move |phase| {
            [
                self.amplitude.get().max(0.),
                self.wavelength.get().max(1.),
                phase,
                0.,
            ]
        });
        subtree_filter_with_params(
            content,
            LayerShader::new(include_str!("wave/distort.wgsl")),
            params,
            distort,
        )
    }
}

fn distort(
    pixels: &mut [[u8; 4]],
    region: FilterRegion,
    [amplitude, wavelength, phase, _]: [f32; 4],
) {
    if amplitude == 0. {
        return;
    }
    let width = region.extent.width as usize;
    let height = region.extent.height as usize;
    let frequency = std::f64::consts::TAU / (f64::from(wavelength) * region.scale.0);
    let amplitude = f64::from(amplitude) * region.scale.0;
    let displacement = |i: usize, offset: f64, size: Pixels, phase: f32| {
        let position = offset + i as f64 + 0.5 - f64::from(size) * region.scale.0 * 0.5;
        (amplitude * (position * frequency + f64::from(phase)).sin()) as f32
    };
    let dy: Vec<_> = (0..width)
        .map(|x| displacement(x, region.offset[0], region.size.width, phase * 0.83))
        .collect();
    let source = pixels.to_vec();
    let at = |x: i64, y: i64| {
        if (0..width as i64).contains(&x) && (0..height as i64).contains(&y) {
            source[y as usize * width + x as usize]
        } else {
            [0; 4]
        }
    };
    for (y, row) in pixels.chunks_exact_mut(width).enumerate() {
        let dx = displacement(y, region.offset[1], region.size.height, -phase);
        for (x, out) in row.iter_mut().enumerate() {
            let sx = x as f32 + dx;
            let sy = y as f32 + dy[x];
            if !(sx > -1. && sy > -1. && sx < width as f32 && sy < height as f32) {
                *out = [0; 4];
                continue;
            }
            let (left, top) = (sx.floor() as i64, sy.floor() as i64);
            let (fx, fy) = (sx - left as f32, sy - top as f32);
            let [a, b, c, d] = [
                at(left, top),
                at(left + 1, top),
                at(left, top + 1),
                at(left + 1, top + 1),
            ];
            *out = std::array::from_fn(|i| {
                let upper = f32::from(a[i]) * (1. - fx) + f32::from(b[i]) * fx;
                let lower = f32::from(c[i]) * (1. - fx) + f32::from(d[i]) * fx;
                (upper * (1. - fy) + lower * fy).round() as u8
            });
        }
    }
}

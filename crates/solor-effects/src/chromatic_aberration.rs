use solor::{
    FilterRegion, IntoElement, LayerShader, Pixels, style::Property, subtree_filter_with_params,
};

/// Separates the red and blue channels of a subtree while preserving its alpha.
#[derive(Clone, Copy, Debug)]
pub enum ChromaticAberration {
    /// Displacement increases quadratically from the center towards the corners.
    Radial,
    /// Displacement follows a fixed angle clockwise from the horizontal.
    Directional {
        /// Direction of the red sample in degrees. Blue samples in the opposite direction.
        degrees: f32,
    },
}

impl ChromaticAberration {
    /// Applies a constant or signal-driven channel offset measured in logical pixels.
    pub fn apply(
        self,
        content: impl IntoElement,
        amount: impl Into<Property<Pixels>>,
    ) -> impl IntoElement {
        let (x, y, radial) = match self {
            Self::Radial => (0., 0., 1.),
            Self::Directional { degrees } => {
                let (sin, cos) = degrees.to_radians().sin_cos();
                (cos, sin, 0.)
            }
        };
        let params = amount.into().map(move |amount| {
            let amount = amount.get();
            if amount.is_finite() && x.is_finite() && y.is_finite() {
                [amount.max(0.), x, y, radial]
            } else {
                [0.; 4]
            }
        });
        subtree_filter_with_params(
            content,
            LayerShader::new(include_str!("chromatic_aberration.wgsl")),
            params,
            separate,
        )
    }
}

fn separate(pixels: &mut [[u8; 4]], region: FilterRegion, [amount, dx, dy, radial]: [f32; 4]) {
    if amount == 0. {
        return;
    }
    let width = region.extent.width as usize;
    let height = region.extent.height as usize;
    let source = pixels.to_vec();
    let scale = region.scale.0 as f32;
    let half = [
        region.size.width.get() * scale * 0.5,
        region.size.height.get() * scale * 0.5,
    ];
    let radius_sq = half[0] * half[0] + half[1] * half[1];
    let amount = amount * scale;
    for (y, row) in pixels.chunks_exact_mut(width).enumerate() {
        for (x, p) in row.iter_mut().enumerate() {
            if p[3] == 0 {
                continue;
            }
            let (ox, oy) = if radial != 0. {
                let cx = x as f32 + 0.5 + region.offset[0] as f32 - half[0];
                let cy = y as f32 + 0.5 + region.offset[1] as f32 - half[1];
                let factor = (cx * cx + cy * cy).sqrt() / radius_sq * amount;
                (cx * factor, cy * factor)
            } else {
                (dx * amount, dy * amount)
            };
            let alpha = f32::from(p[3]);
            for (i, sign) in [(0, 1.), (2, -1.)] {
                let tap = crate::sampling::linear(
                    &source,
                    width,
                    height,
                    x as f32 + ox * sign,
                    y as f32 + oy * sign,
                );
                if tap[3] > 0. {
                    let overlap = alpha.min(tap[3]);
                    p[i] = (f32::from(p[i]) * (1. - overlap / alpha) + tap[i] * (overlap / tap[3]))
                        .round() as u8;
                }
            }
        }
    }
}

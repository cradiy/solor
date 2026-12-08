use solor::{PointGradient, Rgba, layout::Size};

pub(super) struct PointBrush {
    centers: [[f32; 2]; 4],
    inverse_radii: [f32; 4],
    colors: [[f32; 4]; 4],
}

impl PointBrush {
    pub fn new(gradient: &PointGradient, size: Size) -> Self {
        let [w, h] = [size.width.get(), size.height.get()];
        let points = gradient.points();
        Self {
            centers: points.map(|p| [p.position[0] * w, p.position[1] * h]),
            inverse_radii: points.map(|p| (1. / p.radius) / w.min(h)),
            colors: points.map(|p| {
                let c = p.color;
                let a = f32::from(c.alpha) / 255.;
                [
                    f32::from(c.red) * a,
                    f32::from(c.green) * a,
                    f32::from(c.blue) * a,
                    a,
                ]
            }),
        }
    }
    pub fn sample(&self, x: f32, y: f32) -> Rgba {
        let distances: [f32; 4] = std::array::from_fn(|i| {
            let dx = (x - self.centers[i][0]) * self.inverse_radii[i];
            let dy = (y - self.centers[i][1]) * self.inverse_radii[i];
            2. * (dx * dx + dy * dy)
        });
        let nearest = distances.into_iter().fold(f32::INFINITY, f32::min);
        let mut total = 0.;
        let mut sum = [0.; 4];
        for (d, color) in distances.into_iter().zip(self.colors.iter()) {
            let weight = (nearest - d).exp();
            total += weight;
            for (out, channel) in sum.iter_mut().zip(color) {
                *out += weight * channel;
            }
        }
        if sum[3] == 0. {
            return Rgba::new(0, 0, 0, 0);
        }
        let byte = |i: usize| (sum[i] / sum[3]).round() as u8;
        Rgba::new(
            byte(0),
            byte(1),
            byte(2),
            (255. * sum[3] / total).round() as u8,
        )
    }
}

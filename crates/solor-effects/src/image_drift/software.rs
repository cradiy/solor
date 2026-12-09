use super::{BLUR_OFFSETS, ImageDrift, SIDE};
use solor::{ImageAsset, ImageRegion, ImageRenderer, raster::DeviceSize};

type Color = [f32; 4];

pub(super) struct Field {
    pub style: ImageDrift,
    pub time: f32,
    pub blend: f32,
    pub logical: [f32; 2],
    pub current: ImageAsset,
    pub previous: Option<ImageAsset>,
}

fn mix(a: Color, b: Color, t: f32) -> Color {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

#[derive(Clone, Copy)]
struct Tap(usize, usize, f32);

impl Tap {
    fn new(at: f32, len: usize) -> Self {
        let pos = at.clamp(0., (len - 1) as f32);
        Self(pos as usize, (pos as usize + 1).min(len - 1), pos.fract())
    }

    fn sample(self, row: &[Color]) -> Color {
        mix(row[self.0], row[self.1], self.2)
    }
}

fn sample(pixels: &[Color], width: usize, x: Tap, y: Tap) -> Color {
    mix(
        x.sample(&pixels[y.0 * width..]),
        x.sample(&pixels[y.1 * width..]),
        y.2,
    )
}

fn rotate([x, y]: [f32; 2], (sin, cos): (f32, f32)) -> [f32; 2] {
    [cos * x - sin * y, sin * x + cos * y]
}

impl Field {
    fn compose(&self, width: usize, height: usize) -> Vec<Color> {
        let mut thumbnail = Vec::with_capacity(SIDE * SIDE);
        for (i, current) in self.current.pixels().iter().enumerate() {
            let normalized = |p: [u8; 4]| p.map(|v| f32::from(v) / 255.);
            let color = normalized(*current);
            thumbnail.push(match &self.previous {
                Some(previous) => mix(normalized(previous.pixels()[i]), color, self.blend),
                None => color,
            });
        }

        let [w, h] = self.logical;
        let poses = [0.09, -0.24, 0.18, -0.12].map(|speed| self.time * speed);
        let centers = [
            [0., 0.],
            [-0.1, -0.1 * if self.style.adaptive { 1. } else { h / w }],
            rotate([0.25, 0.], (-0.75 * poses[2]).sin_cos()),
            rotate([0.25, 0.], (-0.75 * poses[3]).sin_cos()).map(|v| v + 0.05),
        ];
        let rotation = poses.map(|p| (-p).sin_cos());
        let mut output = Vec::with_capacity(width * height);
        for y in 0..height {
            for x in 0..width {
                let p = [
                    (x as f32 + 0.5) / width as f32 - 0.5,
                    (y as f32 + 0.5) / height as f32 - 0.5,
                ];
                let pixel = [p[0] * w, p[1] * h];
                let r = (1. - (pixel[0] * pixel[0] + pixel[1] * pixel[1]).sqrt() / 900.).max(0.);
                let twist = (-3.25 * r * r).sin_cos();
                let field = if self.style.adaptive {
                    rotate(p, twist)
                } else {
                    let v = rotate(pixel, twist);
                    std::array::from_fn(|i| {
                        let limit = (self.logical[i] * 0.5 - 0.5).max(0.);
                        v[i].clamp(-limit, limit) / w
                    })
                };
                let mut color = [0.; 4];
                for (i, extent) in [1.25, 0.8, 0.5, 0.25].into_iter().enumerate() {
                    let mut uv = rotate(
                        [field[0] - centers[i][0], field[1] - centers[i][1]],
                        rotation[i],
                    )
                    .map(|v| v / extent + 0.5);
                    let mut alpha = 1.;
                    if self.style.adaptive && i == 0 {
                        uv = uv.map(|v| 1. - (v.rem_euclid(2.) - 1.).abs());
                    } else {
                        let edge = (uv[0] * 2. - 1.).abs().max((uv[1] * 2. - 1.).abs());
                        if edge > 1. {
                            continue;
                        }
                        if self.style.adaptive {
                            let t = ((edge - 0.7) / 0.3).clamp(0., 1.);
                            alpha -= t * t * (3. - 2. * t);
                        }
                    }
                    let [x, y] = uv.map(|v| Tap::new(v * SIDE as f32 - 0.5, SIDE));
                    let layer = sample(&thumbnail, SIDE, x, y);
                    color = std::array::from_fn(|c| {
                        layer[c] * alpha + color[c] * (1. - layer[3] * alpha)
                    });
                }
                output.push(color);
            }
        }
        output
    }
}

fn blur_axis(src: &[Color], dst: &mut [Color], width: usize, offset: f32, horizontal: bool) {
    let height = src.len() / width;
    let len = if horizontal { width } else { height };
    let taps: Vec<_> = (0..len)
        .map(|i| {
            [
                Tap::new(i as f32 - offset, len),
                Tap::new(i as f32 + offset, len),
            ]
        })
        .collect();
    for (y, row) in dst.chunks_exact_mut(width).enumerate() {
        if horizontal {
            let source = &src[y * width..];
            for (out, [l, r]) in row.iter_mut().zip(&taps) {
                *out = mix(l.sample(source), r.sample(source), 0.5);
            }
        } else {
            let [a, b] = taps[y];
            for (x, out) in row.iter_mut().enumerate() {
                let read = |t: Tap| mix(src[t.0 * width + x], src[t.1 * width + x], t.2);
                *out = mix(read(a), read(b), 0.5);
            }
        }
    }
}

impl ImageRenderer for Field {
    fn dimensions(&self) -> DeviceSize {
        DeviceSize {
            width: 1,
            height: 1,
        }
    }

    fn render(&self, region: ImageRegion) -> anyhow::Result<ImageAsset> {
        let device = region.source_step.map(|step| (1. / step) as f32);
        // The field is a blurred 40-texel source. Bound intermediate work for large surfaces.
        let divisor =
            (self.style.downsample.clamp(1, 8) as f32).max(device[0].max(device[1]) / 256.);
        let [width, height] = device.map(|len| (len / divisor).ceil().max(1.) as usize);
        let mut field = self.compose(width, height);
        let mut scratch = vec![[0.; 4]; field.len()];
        for offset in BLUR_OFFSETS {
            blur_axis(
                &field,
                &mut scratch,
                width,
                offset * width as f32 / self.logical[0],
                true,
            );
            blur_axis(
                &scratch,
                &mut field,
                width,
                offset * height as f32 / self.logical[1],
                false,
            );
        }
        let coord = |i: u32, axis: usize| {
            ((i as f64 + 0.5) * region.source_step[axis] + region.source_origin[axis]) as f32
        };
        let xs: Vec<_> = (0..region.output.width)
            .map(|x| Tap::new(coord(x, 0) * width as f32 - 0.5, width))
            .collect();
        let mut bytes =
            Vec::with_capacity(region.output.width as usize * region.output.height as usize * 4);
        let contrast = self.style.contrast.max(0.);
        let saturation = self.style.saturation.max(0.);
        let brightness = self.style.brightness.clamp(0., 1.);
        let dither = self.style.dither.clamp(0., 2.);
        // Grading is affine in premultiplied color up to the final clamp.
        for p in &mut field {
            let gray = p[0] * 0.2125 + p[1] * 0.7154 + p[2] * 0.0721;
            let half_alpha = p[3] * 0.5;
            for c in &mut p[..3] {
                *c = ((gray + (*c - gray) * saturation - half_alpha) * contrast + half_alpha)
                    * brightness;
            }
        }
        let first = [0, 1].map(|axis| (coord(0, axis) * device[axis]).floor());
        let mut row = vec![[0.; 4]; width];
        for y in 0..region.output.height {
            let ty = Tap::new(coord(y, 1) * height as f32 - 0.5, height);
            for (i, p) in row.iter_mut().enumerate() {
                *p = mix(field[ty.0 * width + i], field[ty.1 * width + i], ty.2);
            }
            let noise_y = (first[1] + y as f32) * 0.00583715;
            for (x, tx) in xs.iter().enumerate() {
                let p = tx.sample(&row);
                let noise = ((52.982918
                    * ((first[0] + x as f32) * 0.06711056 + noise_y).rem_euclid(1.))
                .fract()
                    - 0.5)
                    * dither;
                let encode = |v: f32| {
                    let base = (v.clamp(0., 1.) + 1. - p[3]).min(1.);
                    (base * (0.475 * 255.) + (0.05 * 255. + 0.5) + noise) as u8
                };
                bytes.extend([encode(p[0]), encode(p[1]), encode(p[2]), 255]);
            }
        }
        ImageAsset::from_rgba8(region.output.width, region.output.height, bytes)
    }
}

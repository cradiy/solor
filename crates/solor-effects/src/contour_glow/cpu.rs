use super::ContourGlow;
use solor::raster::{DeviceSize, RasterScale};

pub(super) fn apply(
    effect: ContourGlow,
    pixels: &mut [[u8; 4]],
    size: DeviceSize,
    scale: RasterScale,
) {
    let width = size.width as usize;
    if pixels.is_empty() {
        return;
    }
    let (light, tint) = match effect {
        ContourGlow::Blended {
            spread,
            intensity,
            tint,
        } => {
            if !(spread.get() > 0. && intensity > 0.) || tint.alpha == 0 {
                return;
            }
            (
                diffuse(pixels, width, f64::from(spread) * scale.0, intensity),
                tint,
            )
        }
        ContourGlow::Compact { radius, tint } => {
            if !(radius.get() > 0. && radius.get().is_finite()) || tint.alpha == 0 {
                return;
            }
            (compact(pixels, width, radius.get() * scale.0 as f32), tint)
        }
        ContourGlow::Wide {
            radius_device_pixels,
            threshold,
            tint,
        } => {
            if radius_device_pixels == 0 || tint.alpha == 0 {
                return;
            }
            (
                wide(
                    pixels,
                    width,
                    radius_device_pixels.min(64),
                    threshold.clamp(0., 1.),
                ),
                tint,
            )
        }
    };
    for (pixel, light) in pixels.iter_mut().zip(light) {
        let alpha = light * (f32::from(tint.alpha) / 255.) * (1. - f32::from(pixel[3]) / 255.);
        for (channel, color) in pixel.iter_mut().zip([tint.red, tint.green, tint.blue, 255]) {
            *channel = channel.saturating_add((f32::from(color) * alpha).round() as u8);
        }
    }
}

fn diffuse(pixels: &[[u8; 4]], width: usize, sigma: f64, intensity: f32) -> Vec<f32> {
    let height = pixels.len() / width;
    let limit = (3. * sigma).ceil() as usize;
    let reach = limit.min(width.max(height) - 1);
    let weight = |d: usize| (-0.5 * (d as f64 / sigma).powi(2)).exp();
    // Samples beyond the image contribute zero, but their weights still normalize the kernel.
    let norm = if limit > reach && limit > 4096 {
        // Integral over three standard deviations, with the endpoint correction.
        sigma * 2.499860889 + (1. + 2. * (limit as f64 - 3. * sigma)) * weight(limit)
    } else {
        1. + 2. * (1..=limit).map(weight).sum::<f64>()
    };
    let weights: Vec<_> = (0..=reach).map(|d| (weight(d) / norm) as f32).collect();
    let mut horizontal = vec![0u8; pixels.len()];
    for (row, out) in pixels
        .chunks_exact(width)
        .zip(horizontal.chunks_exact_mut(width))
    {
        for (x, value) in out.iter_mut().enumerate() {
            let start = x.saturating_sub(reach);
            let end = x.saturating_add(reach).min(width - 1);
            *value = row[start..=end]
                .iter()
                .enumerate()
                .map(|(i, p)| f32::from(p[3]) * weights[(start + i).abs_diff(x)])
                .sum::<f32>()
                .round() as u8;
        }
    }
    let mut light = vec![0.; pixels.len()];
    for (y, row) in light.chunks_exact_mut(width).enumerate() {
        for sy in y.saturating_sub(reach)..=y.saturating_add(reach).min(height - 1) {
            let w = weights[sy.abs_diff(y)];
            for (sum, alpha) in row
                .iter_mut()
                .zip(&horizontal[sy * width..(sy + 1) * width])
            {
                *sum += f32::from(*alpha) * w;
            }
        }
        for v in row {
            *v = ((1. - (-intensity * *v / 255.).exp()) * 255.).round() / 255.;
        }
    }
    light
}

fn falloff(distance: f32, radius: f32) -> f32 {
    (1. - distance / radius).max(0.).powi(2)
}

fn compact(pixels: &[[u8; 4]], width: usize, radius: f32) -> Vec<f32> {
    let height = pixels.len() / width;
    let mut proximity = vec![0u8; pixels.len()];
    for (row, out) in pixels
        .chunks_exact(width)
        .zip(proximity.chunks_exact_mut(width))
    {
        let mut distance = radius;
        for (p, value) in row.iter().zip(out.iter_mut()) {
            distance = if p[3] >= 128 { 0. } else { distance + 1. };
            *value = ((1. - distance / radius).max(0.) * 255.).round() as u8;
        }
        distance = radius;
        for (p, value) in row.iter().zip(out.iter_mut()).rev() {
            distance = if p[3] >= 128 { 0. } else { distance + 1. };
            *value = (*value).max(((1. - distance / radius).max(0.) * 255.).round() as u8);
        }
    }
    let reach = (radius.ceil() as usize).saturating_sub(1).min(height - 1);
    let mut light = vec![0.; pixels.len()];
    for (y, row) in light.chunks_exact_mut(width).enumerate() {
        row.fill(radius * radius);
        for sy in y.saturating_sub(reach)..=(y + reach).min(height - 1) {
            let dy2 = (y.abs_diff(sy) as f32).powi(2);
            for (best, &p) in row.iter_mut().zip(&proximity[sy * width..(sy + 1) * width]) {
                let dx = (1. - f32::from(p) / 255.) * radius;
                *best = best.min(dx * dx + dy2);
            }
        }
        for value in row {
            *value = falloff(value.sqrt(), radius);
        }
    }
    light
}

// Offsets use sixteenths of a device pixel, matching the GPU seed texture.
fn wide(pixels: &[[u8; 4]], width: usize, radius: u8, threshold: f32) -> Vec<f32> {
    let width = width as i64;
    let height = pixels.len() as i64 / width;
    let index = |x: i64, y: i64| {
        ((0..width).contains(&x) && (0..height).contains(&y)).then(|| (y * width + x) as usize)
    };
    let missing = [i16::MAX; 2];
    let mut seeds = vec![missing; pixels.len()];
    for (i, seed) in seeds.iter_mut().enumerate() {
        let (x, y) = (i as i64 % width, i as i64 / width);
        let a = f32::from(pixels[i][3]) / 255.;
        let mut nearest = 2.;
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let b = index(x + dx, y + dy).map_or(0., |j| f32::from(pixels[j][3]) / 255.);
            if (a >= threshold) != (b >= threshold) {
                let t = (threshold - a) / (b - a);
                if t < nearest {
                    nearest = t;
                    *seed = [dx, dy].map(|d| (16. * t * d as f32).round_ties_even() as i16);
                }
            }
        }
    }
    let mut scratch = vec![missing; pixels.len()];
    let mut stride = i64::from(radius.next_power_of_two());
    while stride > 0 {
        for (i, out) in scratch.iter_mut().enumerate() {
            let (x, y) = (i as i64 % width, i as i64 / width);
            let mut nearest = i32::MAX;
            *out = missing;
            for dy in [-stride, 0, stride] {
                for dx in [-stride, 0, stride] {
                    let Some(j) = index(x + dx, y + dy) else {
                        continue;
                    };
                    let seed = seeds[j];
                    if seed == missing {
                        continue;
                    }
                    let vx = seed[0] + (16 * dx) as i16;
                    let vy = seed[1] + (16 * dy) as i16;
                    let squared = i32::from(vx).pow(2) + i32::from(vy).pow(2);
                    if squared < nearest {
                        nearest = squared;
                        *out = [vx, vy];
                    }
                }
            }
        }
        std::mem::swap(&mut seeds, &mut scratch);
        stride /= 2;
    }
    seeds
        .into_iter()
        .map(|s| {
            if s == missing {
                0.
            } else {
                falloff(
                    f32::from(s[0]).hypot(f32::from(s[1])) / 16.,
                    f32::from(radius),
                )
            }
        })
        .collect()
}

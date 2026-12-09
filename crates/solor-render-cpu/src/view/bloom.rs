use super::*;
use crate::pixels::blend_premultiplied;
use solor::Bloom;

fn reduced(size: DeviceSize, divisor: u32) -> DeviceSize {
    DeviceSize {
        width: size.width.div_ceil(divisor),
        height: size.height.div_ceil(divisor),
    }
}

fn texel(surface: &Surface, x: i64, y: i64) -> [u8; 3] {
    if !(0..i64::from(surface.size.width)).contains(&x)
        || !(0..i64::from(surface.size.height)).contains(&y)
    {
        return [0; 3];
    }
    let i = (y as usize * surface.size.width as usize + x as usize) * 4;
    [surface.rgba[i], surface.rgba[i + 1], surface.rgba[i + 2]]
}

fn linear(surface: &Surface, x: f32, y: f32) -> [f32; 3] {
    if !(-1.0..surface.size.width as f32).contains(&x)
        || !(-1.0..surface.size.height as f32).contains(&y)
    {
        return [0.; 3];
    }
    let (left, top) = (x.floor(), y.floor());
    let (fx, fy) = (x - left, y - top);
    let (left, top) = (left as i64, top as i64);
    let a = texel(surface, left, top);
    let b = texel(surface, left + 1, top);
    let c = texel(surface, left, top + 1);
    let d = texel(surface, left + 1, top + 1);
    std::array::from_fn(|i| {
        let upper = f32::from(a[i]) * (1. - fx) + f32::from(b[i]) * fx;
        let lower = f32::from(c[i]) * (1. - fx) + f32::from(d[i]) * fx;
        upper * (1. - fy) + lower * fy
    })
}

fn four_taps(
    target: &mut Surface,
    step: [f32; 2],
    offset: [f32; 2],
    sample: impl Fn(f32, f32) -> [f32; 3],
) {
    let [dx, dy] = offset;
    for (y, row) in target
        .rgba
        .chunks_exact_mut(target.size.width as usize * 4)
        .enumerate()
    {
        let cy = (y as f32 + 0.5) * step[1];
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let cx = (x as f32 + 0.5) * step[0];
            let a = sample(cx - dx, cy - dy);
            let b = sample(cx + dx, cy - dy);
            let c = sample(cx - dx, cy + dy);
            let d = sample(cx + dx, cy + dy);
            for i in 0..3 {
                pixel[i] = ((a[i] + b[i] + c[i] + d[i]) * 0.25).round() as u8;
            }
        }
    }
}

impl Surface {
    pub(super) fn draw_bloom(
        &mut self,
        content: &[Draw],
        settings: Bloom,
        domain: Clip,
        output: Clip,
        scale: RasterScale,
        replay: &mut Replay<'_>,
    ) -> Result<()> {
        let source = Self::capture_region(content, domain, scale, replay)?;
        let size = source.size;
        let allocate = |size| Self::cleared(size, scale, 0, replay.pixel_budget);
        let threshold = settings.threshold.clamp(0., 1.);
        let softness = settings.softness.clamp(0., 1.);
        let weights: [f32; 256] = std::array::from_fn(|i| {
            let peak = i as f32 / 255.;
            if softness == 0. {
                return f32::from(peak >= threshold);
            }
            let t = ((peak - threshold) / softness).clamp(0., 1.);
            t * t * (3. - 2. * t)
        });
        let mut light = allocate(reduced(size, 2))?;
        let ratios = |input: DeviceSize, output: DeviceSize| {
            [
                input.width as f32 / output.width as f32,
                input.height as f32 / output.height as f32,
            ]
        };
        let step = ratios(size, light.size);
        four_taps(&mut light, step, step.map(|s| s * 0.25), |x, y| {
            let rgb = texel(&source, x.floor() as i64, y.floor() as i64);
            let weight = weights[rgb[0].max(rgb[1]).max(rgb[2]) as usize];
            rgb.map(|v| f32::from(v) * weight)
        });
        let radius = settings.radius.get() * scale.0 as f32 / 24.;
        for divisor in [4, 8, 4, 2] {
            let mut target = allocate(reduced(size, divisor))?;
            let step = ratios(light.size, target.size);
            four_taps(
                &mut target,
                step,
                step.map(|s| s.max(1.) * radius),
                |x, y| linear(&light, x - 0.5, y - 0.5),
            );
            light = target;
        }
        let sx = light.size.width as f32 / size.width as f32;
        let sy = light.size.height as f32 / size.height as f32;
        for y in output.top..output.bottom {
            for x in output.left..output.right {
                let (lx, ly) = (x - domain.left, y - domain.top);
                let glow = linear(
                    &light,
                    (lx as f32 + 0.5) * sx - 0.5,
                    (ly as f32 + 0.5) * sy - 0.5,
                )
                .map(|v| (v * settings.intensity / 255.).clamp(0., 1.));
                let values = [glow[0], glow[1], glow[2], glow[0].max(glow[1]).max(glow[2])];
                let i = (ly as usize * size.width as usize + lx as usize) * 4;
                let result = std::array::from_fn(|c| {
                    let base = f32::from(source.rgba[i + c]);
                    (base + (255. - base) * values[c]).round() as u8
                });
                blend_premultiplied(
                    &mut self.rgba.as_chunks_mut::<4>().0
                        [y as usize * self.size.width as usize + x as usize],
                    result,
                );
            }
        }
        Ok(())
    }
}

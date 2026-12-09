use std::{cell::RefCell, time::Duration};

use solor::{
    Div, ImageAsset, LayerShader, Signal, Styled, div,
    layout::Origin,
    style::{ObjectFit, Property},
};

mod software;

const BLUR_OFFSETS: [f32; 8] = [5.5, 10.5, 20.5, 10.5, 40.5, 20.5, 80.5, 40.5];

/// An image field built from four drifting, twisted layers and eight blur passes.
#[derive(Debug, Clone, Copy)]
pub struct ImageDrift {
    /// Brightness before the final dark overlay (0 to 1).
    pub brightness: f32,
    /// Chroma multiplier around luminance.
    pub saturation: f32,
    /// Contrast around middle gray.
    pub contrast: f32,
    /// Rotation and orbit speed. Zero holds the poses during image transitions.
    pub motion: f32,
    /// Strength of static dithering in 8-bit color steps (0 to 2).
    pub dither: f32,
    /// Fits motion to both axes and mirrors the base layer across its edges.
    pub adaptive: bool,
    /// Resolution divisor of the intermediate passes, from 1 to 8.
    /// The software renderer limits the longest intermediate edge to 256 pixels.
    pub downsample: u32,
}

impl Default for ImageDrift {
    fn default() -> Self {
        Self {
            brightness: 0.7,
            saturation: 2.75,
            contrast: 1.9,
            motion: 1.,
            dither: 1.,
            adaptive: false,
            downsample: 1,
        }
    }
}

const SIDE: usize = 40;

fn thumbnail(f: impl Fn(usize, usize) -> [f32; 4]) -> anyhow::Result<ImageAsset> {
    let mut bytes = Vec::with_capacity(SIDE * SIDE * 4);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let [r, g, b, a] = f(x, y);
            let straight = if a > 0. { 255. / a } else { 0. };
            bytes.extend([r * straight, g * straight, b * straight, a].map(|c| c.round() as u8));
        }
    }
    ImageAsset::from_rgba8(SIDE as u32, SIDE as u32, bytes)
}

fn prepare(source: &ImageAsset) -> anyhow::Result<ImageAsset> {
    let size = source.dimensions();
    let pixels = source.pixels();
    thumbnail(|x, y| {
        let axis = |n: usize, size: u32| {
            let value = n as f64 * f64::from(size - 1) / (SIDE - 1) as f64;
            (
                value as usize,
                (value as usize + 1).min(size as usize - 1),
                value.fract() as f32,
            )
        };
        let (l, r, fx) = axis(x, size.width);
        let (t, b, fy) = axis(y, size.height);
        let at = |x: usize, y: usize| pixels[y * size.width as usize + x];
        std::array::from_fn(|i| {
            let row = |y| f32::from(at(l, y)[i]) * (1. - fx) + f32::from(at(r, y)[i]) * fx;
            row(t) * (1. - fy) + row(b) * fy
        })
    })
}

struct Images {
    source: ImageAsset,
    current: ImageAsset,
    previous: Option<ImageAsset>,
    changed: Duration,
}

impl Images {
    fn blend(&self, now: Duration) -> f32 {
        if self.previous.is_none() {
            return 1.;
        }
        (now.saturating_sub(self.changed).as_secs_f32() * 0.6).min(1.)
    }

    fn replace(&mut self, source: ImageAsset, now: Duration) -> anyhow::Result<()> {
        let current = prepare(&source)?;
        let blend = self.blend(now);
        let previous = if let Some(old) = &self.previous
            && blend < 1.
        {
            thumbnail(|x, y| {
                let i = y * SIDE + x;
                std::array::from_fn(|c| {
                    f32::from(old.pixels()[i][c]) * (1. - blend)
                        + f32::from(self.current.pixels()[i][c]) * blend
                })
            })?
        } else {
            self.current.clone()
        };
        *self = Self {
            source,
            current,
            previous: Some(previous),
            changed: now,
        };
        Ok(())
    }
}

impl ImageDrift {
    /// Fills the available bounds. A new image crossfades over 5/3 seconds on
    /// the supplied monotonic clock. Holding the clock pauses the effect.
    pub fn element(self, image: impl Into<Property<ImageAsset>>, elapsed: Signal<Duration>) -> Div {
        let image = image.into();
        let mut shader = LayerShader::new(include_str!("image_drift/compose.wgsl"));
        let blur: std::sync::Arc<str> = include_str!("image_drift/blur.wgsl").into();
        for offset in BLUR_OFFSETS {
            shader =
                shader.then_with_params(blur.clone(), [offset, self.dither.clamp(0., 1.), 0., 0.]);
        }
        let shader = shader
            .then_with_params(
                include_str!("image_drift/color.wgsl"),
                [
                    self.brightness.clamp(0., 1.),
                    self.saturation.max(0.),
                    self.contrast.max(0.),
                    self.dither.clamp(0., 2.),
                ],
            )
            .downsampled(self.downsample.clamp(1, 8));
        let images = RefCell::new(None::<Images>);
        div().w_full().h_full().paint(move |cx| {
            let now = *cx.read(elapsed)?;
            let source = cx.read_property(&image)?;
            let mut state = images.borrow_mut();
            let images = match state.as_mut() {
                Some(images) => {
                    if images.source != source {
                        images.replace(source, now)?;
                    }
                    images
                }
                None => {
                    let current = prepare(&source)?;
                    state.insert(Images {
                        source,
                        current,
                        previous: None,
                        changed: now,
                    })
                }
            };
            let blend = images.blend(now);
            if blend >= 1. {
                images.previous = None;
            }
            if cx.size.width.get() <= 0. || cx.size.height.get() <= 0. {
                return Ok(());
            }
            let time = now.as_secs_f32() * self.motion;
            let software = software::Field {
                style: self,
                time,
                blend,
                logical: [cx.size.width.get(), cx.size.height.get()],
                current: images.current.clone(),
                previous: images.previous.clone(),
            };
            cx.with_layer_pair_or_image(
                shader.clone(),
                [time, blend, f32::from(self.adaptive), 0.],
                solor::CustomImage::new(software)?,
                |cx| {
                    cx.paint_image(
                        Origin::default(),
                        cx.size,
                        images.current.clone(),
                        ObjectFit::Fill,
                    )
                },
                |cx| {
                    if let Some(old) = &images.previous {
                        cx.paint_image(Origin::default(), cx.size, old.clone(), ObjectFit::Fill)?;
                    }
                    Ok(())
                },
            )
        })
    }
}

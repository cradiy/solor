//! Sampling in the fitted image viewport, independent of the current damage rectangle.
use solor::{
    ImageAsset, ImageFill, ImageSampling, Pixels,
    layout::Size,
    raster::{Clip, DeviceSize, RasterScale},
};
use std::{
    borrow::Cow,
    io::{Error, Result},
};

struct Axis {
    start: f64,
    end: f64,
    target: f64,
    texels: usize,
    density: f64,
}

impl Axis {
    fn new(start: Pixels, fitted: Pixels, target: Pixels, texels: u32) -> Self {
        Self {
            start: start.into(),
            end: f64::from(start) + f64::from(fitted),
            target: target.into(),
            texels: texels as usize,
            density: if fitted.get() > 0.0 {
                f64::from(texels) / f64::from(fitted)
            } else {
                0.0
            },
        }
    }

    fn covers_target(&self) -> bool {
        self.start <= 0.0 && self.end >= self.target
    }

    // The caller already applies coverage at the outside edge of the box.
    fn coverage(&self, center: f64, half_pixel: f64) -> f64 {
        if self.covers_target() {
            return 1.0;
        }
        let lo = (center - half_pixel).max(0.0);
        let hi = (center + half_pixel).min(self.target);
        if hi <= lo {
            return 0.0;
        }
        ((hi.min(self.end) - lo.max(self.start)) / (hi - lo)).clamp(0.0, 1.0)
    }

    fn coordinate(&self, center: f64, sampling: ImageSampling) -> (usize, usize, u32) {
        let source = (center - self.start) * self.density;
        if sampling == ImageSampling::Nearest {
            let i = (source as usize).min(self.texels - 1);
            return (i, i, 0);
        }
        linear_coordinate(source, self.texels)
    }
}

fn linear_coordinate(source: f64, texels: usize) -> (usize, usize, u32) {
    let v = (source - 0.5).clamp(0.0, (texels - 1) as f64);
    let i = v as usize;
    (
        i,
        (i + 1).min(texels - 1),
        ((v - i as f64) * 256.0).round() as u32,
    )
}

struct Column {
    left: usize,
    right: usize,
    weight: u32,
    coverage: f64,
}

#[derive(Default)]
struct HorizontalRow<const N: usize = 4> {
    source: Option<usize>,
    samples: Vec<[u16; N]>,
    opaque: bool,
}

impl<const N: usize> HorizontalRow<N> {
    fn prepare(&mut self, y: usize, source: &[[u8; N]], columns: &[Column]) {
        if self.source == Some(y) {
            return;
        }
        self.source = Some(y);
        self.samples.clear();
        self.opaque = true;
        self.samples.extend(columns.iter().map(|col| {
            let a = source[col.left];
            let b = source[col.right];
            let t = col.weight as u16;
            let sample = if N == 4 {
                // Keep channel order here so the vertical pass can filter a contiguous row.
                let lanes = |v: [u8; N]| {
                    let word = u64::from(u32::from_le_bytes([v[0], v[1], v[2], v[3]]));
                    let pair = (word | (word << 16)) & 0x0000_ffff_0000_ffff;
                    (pair | (pair << 8)) & 0x00ff_00ff_00ff_00ff
                };
                let t = u64::from(t);
                let mixed = lanes(a) * (256 - t) + lanes(b) * t;
                std::array::from_fn(|i| (mixed >> (16 * i)) as u16)
            } else {
                std::array::from_fn(|i| u16::from(a[i]) * (256 - t) + u16::from(b[i]) * t)
            };
            self.opaque &= sample[N - 1] == 255 * 256;
            sample
        }));
    }
}

#[inline]
fn vertical(a: u16, b: u16, wy: u32) -> u8 {
    let a = i32::from(a);
    ((a * 256 + (i32::from(b) - a) * wy as i32 + 32768) >> 16) as u8
}

fn filter_row(dst: &mut [u8], top: &[u16], bottom: &[u16], wy: u32) {
    // Keep both factors narrow for Wasm's widening multiplies and SSE2's
    // low/high products. Only round after combining the two contributions.
    let sse2 = cfg!(all(target_feature = "sse2", not(target_feature = "avx2")));
    if cfg!(target_feature = "simd128") || (sse2 && dst.len() >= 128) {
        let w = wy as u16;
        for ((d, &a), &b) in dst.iter_mut().zip(top).zip(bottom) {
            let x = u32::from(a) * u32::from(256 - w);
            let y = u32::from(b) * u32::from(w);
            if cfg!(target_feature = "simd128") {
                *d = ((x + y + 32768) >> 16) as u8;
            } else {
                let (lo, carry) = (x as u16).overflowing_add(y as u16);
                *d = ((x >> 16) as u16 + (y >> 16) as u16 + u16::from(carry) + (lo >> 15)) as u8;
            }
        }
        return;
    }
    for ((d, &a), &b) in dst.iter_mut().zip(top).zip(bottom) {
        *d = vertical(a, b, wy);
    }
}

pub(super) fn empty_row(bytes: &[u8]) -> bool {
    let (blocks, tail) = bytes.as_chunks::<128>();
    blocks.iter().all(|chunk| chunk == &[0; 128]) && tail.iter().all(|&b| b == 0)
}

pub(super) fn scaled_rows<const N: usize>(
    pixels: &[u8],
    size: DeviceSize,
    origin: [f64; 2],
    density: [f64; 2],
    bounds: Clip,
    mut paint: impl FnMut(i64, &[u8], bool) -> Result<()>,
) -> Result<()> {
    let width = size.width as usize;
    let src = pixels.as_chunks::<N>().0;
    let columns: Vec<_> = (bounds.left..bounds.right)
        .map(|x| {
            let (left, right, weight) =
                linear_coordinate((x as f64 + 0.5 - origin[0]) * density[0], width);
            Column {
                left,
                right,
                weight,
                coverage: 1.,
            }
        })
        .collect();
    let mut rows = [HorizontalRow::default(), HorizontalRow::default()];
    let mut line = vec![0; columns.len() * N];
    let (Some(first), Some(last)) = (columns.first(), columns.last()) else {
        return Ok(());
    };
    let span = |row: usize| &src[row * width + first.left..=row * width + last.right];
    let mut solid = None;
    for y in bounds.top..bounds.bottom {
        let (top, bottom, wy) = linear_coordinate(
            (y as f64 + 0.5 - origin[1]) * density[1],
            size.height as usize,
        );
        // At high zoom both input rows often lie inside one solid shape.
        let band = span(top);
        if band[1..].as_flattened() == band[..band.len() - 1].as_flattened()
            && (wy == 0 || top == bottom || band.as_flattened() == span(bottom).as_flattened())
        {
            let color = band[0];
            if color != [0; N] {
                if solid != Some(color) {
                    line.as_chunks_mut::<N>().0.fill(color);
                    solid = Some(color);
                }
                paint(y, &line, color[N - 1] == 255)?;
            }
            continue;
        }
        solid = None;
        for i in [top, bottom] {
            rows[i % 2].prepare(i, &src[i * width..][..width], &columns);
        }
        let a = &rows[top % 2];
        let b = &rows[bottom % 2];
        filter_row(
            &mut line,
            a.samples.as_flattened(),
            b.samples.as_flattened(),
            wy,
        );
        paint(y, &line, a.opaque && b.opaque)?;
    }
    Ok(())
}

enum RowSampling {
    Scalar,
    Native(Clip),
    Vertical(i64),
    Nearest {
        first: i64,
        columns: Vec<usize>,
        source: Option<usize>,
        samples: Vec<[u8; 4]>,
        opaque: bool,
    },
    Filtered {
        first: i64,
        columns: Vec<Column>,
        all_covered: bool,
        translated: bool,
    },
}

pub(super) struct ImageSampler<'a> {
    rows: RowSampling,
    upscale: Option<Box<[HorizontalRow; 2]>>,
    sampling: ImageSampling,
    image: Cow<'a, ImageAsset>,
    first: usize,
    stride: usize,
    x: Axis,
    y: Axis,
    half_pixel: f64,
}

#[inline]
pub(super) fn blend_image_row(dst: &mut [[u8; 4]], src: &[[u8; 4]], opaque: bool) {
    if opaque {
        dst.copy_from_slice(src);
        return;
    }
    for (pixel, &texel) in dst.iter_mut().zip(src) {
        if cfg!(target_feature = "simd128") {
            *pixel = crate::pixels::source_over(*pixel, u32::from_le_bytes(texel));
        } else if texel[3] == 255 {
            *pixel = texel;
        } else {
            crate::pixels::blend_premultiplied(pixel, texel);
        }
    }
}

fn blend_filtered_row(
    dst: &mut [[u8; 4]],
    upper: &HorizontalRow,
    lower: &HorizontalRow,
    offset: usize,
    wy: u32,
) {
    let a = &upper.samples[offset..];
    let b = &lower.samples[offset..];
    if upper.opaque && lower.opaque {
        filter_row(
            dst.as_flattened_mut(),
            a.as_flattened(),
            b.as_flattened(),
            wy,
        );
    } else if cfg!(target_feature = "simd128") {
        // Separate filtering and blending so both loops vectorize, even with varying alpha.
        const BLOCK: usize = 256;
        let mut scratch = [[0; 4]; BLOCK];
        for ((dst, a), b) in dst
            .chunks_mut(BLOCK)
            .zip(a.chunks(BLOCK))
            .zip(b.chunks(BLOCK))
        {
            let pixels = &mut scratch[..dst.len()];
            filter_row(
                pixels.as_flattened_mut(),
                a.as_flattened(),
                b.as_flattened(),
                wy,
            );
            blend_image_row(dst, pixels, false);
        }
    } else {
        for (dst, (a, b)) in dst.iter_mut().zip(a.iter().zip(b)) {
            let src = std::array::from_fn(|i| vertical(a[i], b[i], wy));
            crate::pixels::blend_premultiplied(dst, src);
        }
    }
}

fn interpolate_rows(dst: &mut [[u8; 4]], a: &[[u8; 4]], b: &[[u8; 4]], weight: u32, opaque: bool) {
    if weight == 0 || weight == 256 {
        return blend_image_row(dst, if weight == 0 { a } else { b }, opaque);
    }
    let w = weight as u16;
    let mix = |a, b| ((u16::from(a) * (256 - w) + u16::from(b) * w + 128) >> 8) as u8;
    if opaque {
        for ((d, &a), &b) in dst
            .as_flattened_mut()
            .iter_mut()
            .zip(a.as_flattened())
            .zip(b.as_flattened())
        {
            *d = mix(a, b);
        }
    } else {
        for ((d, a), b) in dst.iter_mut().zip(a).zip(b) {
            crate::pixels::blend_premultiplied(d, std::array::from_fn(|i| mix(a[i], b[i])));
        }
    }
}

impl<'a> ImageSampler<'a> {
    pub(super) fn new(fill: &'a ImageFill, target: Size, scale: RasterScale) -> Result<Self> {
        let (offset, size) = fill.bounds(target).map_err(Error::other)?;
        let source = fill.source_bounds();
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        let (image, source) = sample_image(fill, source, size, scale)?;
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        let image = Cow::Borrowed(fill.asset().readback().map_err(Error::other)?);
        let stride = image.dimensions().width as usize;
        let first = source.top as usize * stride + source.left as usize;
        Ok(Self {
            rows: RowSampling::Scalar,
            upscale: None,
            sampling: fill.sampling(),
            image,
            first,
            stride,
            x: Axis::new(
                offset.x,
                size.width,
                target.width,
                (source.right - source.left) as u32,
            ),
            y: Axis::new(
                offset.y,
                size.height,
                target.height,
                (source.bottom - source.top) as u32,
            ),
            half_pixel: 0.5 / scale.0,
        })
    }

    /// Device bounds when a whole source texel lands exactly on each output pixel.
    fn native_bounds(&self, origin: [f64; 2], scale: RasterScale) -> Option<Clip> {
        if self.x.density != scale.0 || self.y.density != scale.0 {
            return None;
        }
        let x = origin[0] + self.x.start * scale.0;
        let y = origin[1] + self.y.start * scale.0;
        if x.fract() != 0.0 || y.fract() != 0.0 {
            return None;
        }
        let left = x as i64;
        let top = y as i64;
        Some(Clip {
            left,
            top,
            right: left.saturating_add(self.x.texels as i64),
            bottom: top.saturating_add(self.y.texels as i64),
        })
    }

    pub(super) fn prepare_rows(&mut self, origin: [f64; 2], scale: RasterScale, clip: Clip) {
        if let Some(rect) = self.native_bounds(origin, scale) {
            self.rows = RowSampling::Native(rect);
            return;
        }
        let left = origin[0] + self.x.start * scale.0;
        if self.x.density == scale.0
            && left.fract() == 0.
            && clip.left as f64 >= left
            && clip.right as f64 <= left + self.x.texels as f64
            && self.y.covers_target()
        {
            self.rows = RowSampling::Vertical(left as i64);
            return;
        }
        // Amortize a column table across rows of this repair, with bounded scratch
        // even for an extremely wide, shallow surface.
        if clip.bottom - clip.top < 2 || clip.right - clip.left > 8192 {
            return;
        }
        if self.sampling == ImageSampling::Nearest
            && self.y.density < scale.0
            && self.x.covers_target()
            && self.y.covers_target()
        {
            let columns = (clip.left..clip.right)
                .map(|x| {
                    let center = (x as f64 + 0.5 - origin[0]) / scale.0;
                    self.x.coordinate(center, ImageSampling::Nearest).0
                })
                .collect();
            self.rows = RowSampling::Nearest {
                first: clip.left,
                columns,
                source: None,
                samples: Vec::new(),
                opaque: false,
            };
            return;
        }
        let columns: Vec<_> = (clip.left..clip.right)
            .map(|x| {
                let center = (x as f64 + 0.5 - origin[0]) / scale.0;
                let (left, right, weight) = self.x.coordinate(center, self.sampling);
                Column {
                    left,
                    right,
                    weight,
                    coverage: self.x.coverage(center, self.half_pixel),
                }
            })
            .collect();
        let all_covered = columns.iter().all(|c| c.coverage == 1.);
        // Clamping to the sprite can change the first and last sample.
        let translated = self.x.density == scale.0
            && columns.len() >= 3
            && columns[1..columns.len() - 1]
                .iter()
                .enumerate()
                .all(|(i, c)| {
                    c.left == columns[1].left + i
                        && c.right == c.left + 1
                        && c.weight == columns[1].weight
                });
        if self.sampling == ImageSampling::Linear && self.y.density < scale.0 && all_covered {
            self.upscale = Some(Box::default());
        }
        self.rows = RowSampling::Filtered {
            first: clip.left,
            columns,
            all_covered,
            translated,
        };
    }

    pub(super) fn blend_span(
        &mut self,
        dst: &mut [[u8; 4]],
        x: i64,
        y: i64,
        origin: [f64; 2],
        scale: RasterScale,
    ) {
        let center_y = (y as f64 - origin[1] + 0.5) / scale.0;
        let source_row = |index: usize| {
            let start = self.first + index * self.stride;
            &self.image.pixels()[start..start + self.x.texels]
        };
        match &mut self.rows {
            RowSampling::Vertical(left) => {
                let (top, bottom, wy) = self.y.coordinate(center_y, self.sampling);
                let start = (x - *left) as usize;
                let range = start..start + dst.len();
                interpolate_rows(
                    dst,
                    &source_row(top)[range.clone()],
                    &source_row(bottom)[range],
                    wy,
                    self.image.is_opaque(),
                );
            }
            RowSampling::Nearest {
                first,
                columns,
                source,
                samples,
                opaque,
            } => {
                let row = self.y.coordinate(center_y, ImageSampling::Nearest).0;
                if *source != Some(row) {
                    let src = source_row(row);
                    samples.clear();
                    *opaque = true;
                    samples.extend(columns.iter().map(|&i| {
                        let texel = src[i];
                        *opaque &= texel[3] == 255;
                        texel
                    }));
                    *source = Some(row);
                }
                let offset = (x - *first) as usize;
                let src = &samples[offset..offset + dst.len()];
                blend_image_row(dst, src, *opaque);
            }
            RowSampling::Native(rect) => {
                let rect = *rect;
                self.blend_native_span(dst, x, y, rect)
            }
            RowSampling::Scalar => {
                for (column, pixel) in (x..).zip(dst) {
                    self.blend(
                        pixel,
                        (column as f64 + 0.5 - origin[0]) / scale.0,
                        center_y,
                        255,
                    );
                }
            }
            RowSampling::Filtered {
                first,
                columns,
                all_covered,
                translated,
            } => {
                let y_coverage = self.y.coverage(center_y, self.half_pixel);
                if y_coverage == 0.0 {
                    return;
                }
                let (top, bottom, wy) = self.y.coordinate(center_y, self.sampling);
                if y_coverage == 1.
                    && let Some(rows) = &mut self.upscale
                {
                    for index in [top, bottom] {
                        rows[index % 2].prepare(index, source_row(index), columns);
                    }
                    return blend_filtered_row(
                        dst,
                        &rows[top % 2],
                        &rows[bottom % 2],
                        (x - *first) as usize,
                        wy,
                    );
                }
                let (upper, lower) = (source_row(top), source_row(bottom));
                if y_coverage == 1.0 && *all_covered {
                    let cols = &columns[(x - *first) as usize..][..dst.len()];
                    if *translated && dst.len() >= 3 {
                        let end = dst.len() - 1;
                        for i in [0, end] {
                            let c = &cols[i];
                            let texel = bilinear(upper, lower, c.left, c.right, c.weight, wy);
                            crate::pixels::blend_premultiplied(&mut dst[i], texel);
                        }
                        let start = cols[1].left;
                        let range = start..start + end;
                        translate_row(
                            &mut dst[1..end],
                            &upper[range.clone()],
                            &lower[range],
                            cols[1].weight,
                            wy,
                            self.image.is_opaque(),
                        );
                        return;
                    }
                    for (pixel, column) in dst.iter_mut().zip(cols) {
                        let src =
                            bilinear(upper, lower, column.left, column.right, column.weight, wy);
                        if src[3] == 255 {
                            *pixel = src;
                        } else {
                            crate::pixels::blend_premultiplied(pixel, src);
                        }
                    }
                    return;
                }
                for (pixel, column) in dst.iter_mut().zip(&columns[(x - *first) as usize..]) {
                    let coverage = (255.0 * column.coverage * y_coverage).round() as u8;
                    if coverage != 0 {
                        let src =
                            bilinear(upper, lower, column.left, column.right, column.weight, wy);
                        blend_sample(pixel, src, coverage);
                    }
                }
            }
        }
    }

    fn source_rows(&self, top: usize, bottom: usize) -> (&[[u8; 4]], &[[u8; 4]]) {
        let width = self.x.texels;
        let top = self.first + top * self.stride;
        let bottom = self.first + bottom * self.stride;
        let pixels = self.image.pixels();
        (&pixels[top..top + width], &pixels[bottom..bottom + width])
    }

    /// Composites the visible part of a fully covered row without filtering.
    fn blend_native_span(&self, dst: &mut [[u8; 4]], x: i64, y: i64, image: Clip) {
        let left = x.max(image.left);
        let right = (x + dst.len() as i64).min(image.right);
        if left >= right || !(image.top..image.bottom).contains(&y) {
            return;
        }
        let source =
            self.first + (y - image.top) as usize * self.stride + (left - image.left) as usize;
        let count = (right - left) as usize;
        let output = &mut dst[(left - x) as usize..(right - x) as usize];
        blend_image_row(
            output,
            &self.image.pixels()[source..source + count],
            self.image.is_opaque(),
        );
    }

    #[inline]
    pub(super) fn blend(&self, dst: &mut [u8; 4], x: f64, y: f64, coverage: u8) {
        let coverage = (f64::from(coverage)
            * self.x.coverage(x, self.half_pixel)
            * self.y.coverage(y, self.half_pixel))
        .round() as u8;
        if coverage == 0 {
            return;
        }
        let (left, right, wx) = self.x.coordinate(x, self.sampling);
        let (top, bottom, wy) = self.y.coordinate(y, self.sampling);
        let (upper, lower) = self.source_rows(top, bottom);
        let src = bilinear(upper, lower, left, right, wx, wy);
        blend_sample(dst, src, coverage);
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn sample_image(
    fill: &ImageFill,
    source: Clip,
    fitted: Size,
    scale: RasterScale,
) -> Result<(Cow<'_, ImageAsset>, Clip)> {
    let full = fill.asset().dimensions();
    if let solor::DisplayImage::Surface(surface) = fill.asset()
        && source.left == 0
        && source.top == 0
        && source.right == i64::from(full.width)
        && source.bottom == i64::from(full.height)
        && fill.sampling() == ImageSampling::Linear
    {
        let extent = |size: Pixels, maximum: u32| {
            (f64::from(size) * scale.0)
                .ceil()
                .clamp(1.0, f64::from(maximum)) as u32
        };
        let preferred = DeviceSize {
            width: extent(fitted.width, full.width),
            height: extent(fitted.height, full.height),
        };
        if preferred != full
            && let Some(image) = surface
                .readback_thumbnail(preferred)
                .map_err(Error::other)?
        {
            let size = image.dimensions();
            if size != preferred {
                return Err(Error::other("surface returned incorrect sample dimensions"));
            }
            let source = Clip {
                left: 0,
                top: 0,
                right: i64::from(size.width),
                bottom: i64::from(size.height),
            };
            return Ok((Cow::Owned(image), source));
        }
    }
    Ok((
        Cow::Borrowed(fill.asset().readback().map_err(Error::other)?),
        source,
    ))
}

fn translate_row(
    dst: &mut [[u8; 4]],
    top: &[[u8; 4]],
    bottom: &[[u8; 4]],
    wx: u32,
    wy: u32,
    opaque: bool,
) {
    if wy == 0 || wy == 256 {
        let row = if wy == 0 { top } else { bottom };
        return interpolate_rows(dst, &row[..dst.len()], &row[1..], wx, opaque);
    }
    if opaque {
        let mix = |a, b| u32::from(a) * (256 - wx) + u32::from(b) * wx;
        let top = top.as_flattened();
        let bottom = bottom.as_flattened();
        let dst = dst.as_flattened_mut();
        let n = dst.len().min(top.len() - 4).min(bottom.len() - 4);
        for i in 0..n {
            let a = mix(top[i], top[i + 4]);
            let b = mix(bottom[i], bottom[i + 4]);
            dst[i] = ((a * (256 - wy) + b * wy + 32768) >> 16) as u8;
        }
    } else {
        for (i, dst) in dst.iter_mut().enumerate() {
            crate::pixels::blend_premultiplied(dst, bilinear(top, bottom, i, i + 1, wx, wy));
        }
    }
}

#[inline]
fn bilinear(
    upper_row: &[[u8; 4]],
    lower_row: &[[u8; 4]],
    left: usize,
    right: usize,
    wx: u32,
    wy: u32,
) -> [u8; 4] {
    let a = upper_row[left];
    if wx == 0 && wy == 0 {
        a
    } else {
        let b = upper_row[right];
        let c = lower_row[left];
        let d = lower_row[right];
        // Horizontal products fit four 16-bit lanes. Widen to pairs of 32-bit
        // lanes before the second interpolation to round only once.
        let pack = |pixel| {
            let word = u64::from(u32::from_le_bytes(pixel));
            (word & 0x00ff_00ff) | ((word & 0xff00_ff00) << 24)
        };
        let wx = u64::from(wx);
        let upper = pack(a) * (256 - wx) + pack(b) * wx;
        let lower = pack(c) * (256 - wx) + pack(d) * wx;
        let wy = u64::from(wy);
        let mix = |u: u64, l: u64| {
            const MASK: u64 = 0x0000_ffff_0000_ffff;
            ((u & MASK) * (256 - wy) + (l & MASK) * wy + 0x8000_0000_8000) >> 16
        };
        let rg = mix(upper, lower);
        let ba = mix(upper >> 16, lower >> 16);
        [rg as u8, (rg >> 32) as u8, ba as u8, (ba >> 32) as u8]
    }
}

#[inline]
pub(super) fn blend_sample(dst: &mut [u8; 4], src: [u8; 4], coverage: u8) {
    let src = if coverage == 255 {
        src
    } else {
        src.map(|v| ((u16::from(v) * u16::from(coverage) + 127) / 255) as u8)
    };
    crate::pixels::blend_premultiplied(dst, src);
}

/// A rasterized region aligned to the destination pixel grid. Repairs use the same
/// source transform as a full redraw, independent of their offsets and extents.
pub(super) struct RegionSampler {
    pixels: solor::ImageAsset,
    bounds: solor::raster::Clip,
    x: Axis,
    y: Axis,
    left: f64,
    top: f64,
}

/// Project source pixel edges using the fitted device-space rectangle used for sampling.
pub(super) fn region_projection(
    image: &solor::CustomImage,
    target: Size,
    origin: solor::layout::Origin,
    scale: RasterScale,
) -> Result<impl Fn(solor::raster::Clip) -> solor::raster::Clip> {
    let (offset, fitted) = image.bounds(target).map_err(Error::other)?;
    let intrinsic = image.dimensions();
    let left = f64::from(origin.x) * scale.0 + f64::from(offset.x) * scale.0;
    let top = f64::from(origin.y) * scale.0 + f64::from(offset.y) * scale.0;
    let dx = f64::from(fitted.width) * scale.0 / f64::from(intrinsic.width);
    let dy = f64::from(fitted.height) * scale.0 / f64::from(intrinsic.height);
    Ok(move |region: solor::raster::Clip| solor::raster::Clip {
        left: (left + region.left as f64 * dx).floor() as i64,
        right: (left + region.right as f64 * dx).ceil() as i64,
        top: (top + region.top as f64 * dy).floor() as i64,
        bottom: (top + region.bottom as f64 * dy).ceil() as i64,
    })
}

impl RegionSampler {
    pub(super) fn new(
        image: &solor::CustomImage,
        origin: [f64; 2],
        target: Size,
        scale: RasterScale,
        clip: solor::raster::Clip,
    ) -> Result<Option<Self>> {
        Self::sample(
            origin,
            target,
            scale,
            clip,
            image.bounds(target).map_err(Error::other)?,
            image.dimensions(),
            |region| image.render(region),
        )
    }

    #[cfg(feature = "shader")]
    pub(super) fn shader(
        fill: &solor::ShaderFill,
        origin: [f64; 2],
        target: Size,
        scale: RasterScale,
        clip: Clip,
    ) -> Result<Option<Self>> {
        Self::sample(
            origin,
            target,
            scale,
            clip,
            (solor::layout::Origin::default(), target),
            DeviceSize {
                width: 1,
                height: 1,
            },
            |region| crate::shader::render(fill, target, region),
        )
    }

    fn sample(
        origin: [f64; 2],
        target: Size,
        scale: RasterScale,
        clip: Clip,
        placement: (solor::layout::Origin, Size),
        intrinsic: DeviceSize,
        render: impl FnOnce(solor::ImageRegion) -> anyhow::Result<solor::ImageAsset>,
    ) -> Result<Option<Self>> {
        let (offset, fitted) = placement;
        let width = f64::from(fitted.width) * scale.0;
        let height = f64::from(fitted.height) * scale.0;
        if width <= 0.0 || height <= 0.0 {
            return Ok(None);
        }
        let [left, top] = origin;
        let x = f64::from(offset.x) * scale.0;
        let y = f64::from(offset.y) * scale.0;
        let bounds = clip.intersect(solor::raster::Clip {
            left: (left + x).floor() as i64,
            top: (top + y).floor() as i64,
            right: (left + x + width).ceil() as i64,
            bottom: (top + y + height).ceil() as i64,
        });
        if bounds.empty() {
            return Ok(None);
        }
        let step = [
            f64::from(intrinsic.width) / width,
            f64::from(intrinsic.height) / height,
        ];
        let region = solor::ImageRegion {
            output: solor::raster::DeviceSize {
                width: (bounds.right - bounds.left) as u32,
                height: (bounds.bottom - bounds.top) as u32,
            },
            source_origin: [
                (bounds.left as f64 - left - x) * step[0],
                (bounds.top as f64 - top - y) * step[1],
            ],
            source_step: step,
        };
        Ok(Some(Self {
            pixels: render(region).map_err(Error::other)?,
            bounds,
            left,
            top,
            x: Axis::new(offset.x, fitted.width, target.width, intrinsic.width),
            y: Axis::new(offset.y, fitted.height, target.height, intrinsic.height),
        }))
    }

    // A shader that varies along only one axis stores one row or one column.
    fn sample_row(&self, y: i64) -> &[[u8; 4]] {
        let size = self.pixels.dimensions();
        let row = ((y - self.bounds.top) as usize).min(size.height as usize - 1);
        let width = size.width as usize;
        &self.pixels.pixels()[row * width..(row + 1) * width]
    }

    fn row_span(&self, x: i64, y: i64, len: usize) -> Option<(std::ops::Range<usize>, &[[u8; 4]])> {
        let left = x.max(self.bounds.left);
        let right = (x + len as i64).min(self.bounds.right);
        if left >= right || !(self.bounds.top..self.bounds.bottom).contains(&y) {
            return None;
        }
        let row = self.sample_row(y);
        let span = (left - x) as usize..(right - x) as usize;
        let src = if row.len() == 1 {
            row
        } else {
            let first = (left - self.bounds.left) as usize;
            &row[first..first + span.len()]
        };
        Some((span, src))
    }

    #[cfg(feature = "shader")]
    pub(super) fn blend_shader_mask(&self, dst: &mut [[u8; 4]], mask: &[u8], x: i64, y: i64) {
        let Some((span, src)) = self.row_span(x, y, dst.len().min(mask.len())) else {
            return;
        };
        let masked = dst[span.clone()].iter_mut().zip(&mask[span]);
        for (i, (pixel, &coverage)) in masked.enumerate() {
            if coverage != 0 {
                let color = src[i.min(src.len() - 1)];
                if color[3] != 0 {
                    blend_sample(pixel, color, coverage);
                }
            }
        }
    }

    pub(super) fn blend_span(&self, dst: &mut [[u8; 4]], x: i64, y: i64, scale: RasterScale) {
        if self.x.start > 0.0
            || self.x.end < self.x.target
            || self.y.start > 0.0
            || self.y.end < self.y.target
        {
            for (x, pixel) in (x..).zip(dst) {
                self.blend(pixel, x, y, scale, 255);
            }
            return;
        }
        let Some((span, src)) = self.row_span(x, y, dst.len()) else {
            return;
        };
        let dst = &mut dst[span];
        if let &[color] = src {
            if color[3] == 255 {
                dst.fill(color);
            } else {
                for pixel in dst {
                    crate::pixels::blend_premultiplied(pixel, color);
                }
            }
            return;
        }
        if src.iter().fold(255, |alpha, p| alpha & p[3]) == 255 {
            dst.copy_from_slice(src);
        } else {
            for (pixel, &color) in dst.iter_mut().zip(src) {
                crate::pixels::blend_premultiplied(pixel, color);
            }
        }
    }

    pub(super) fn blend(
        &self,
        dst: &mut [u8; 4],
        x: i64,
        y: i64,
        scale: RasterScale,
        coverage: u8,
    ) {
        if x < self.bounds.left
            || x >= self.bounds.right
            || y < self.bounds.top
            || y >= self.bounds.bottom
        {
            return;
        }
        let half = 0.5 / scale.0;
        let coverage = (f64::from(coverage)
            * self
                .x
                .coverage((x as f64 + 0.5 - self.left) / scale.0, half)
            * self.y.coverage((y as f64 + 0.5 - self.top) / scale.0, half))
        .round() as u8;
        let row = self.sample_row(y);
        let src = row[((x - self.bounds.left) as usize).min(row.len() - 1)];
        blend_sample(dst, src, coverage);
    }
}

use super::{ImageAsset, Placement};
use crate::{Fill, ImageSource, raster::DeviceSize, style::ObjectFit};
use anyhow::{Context as _, Result, ensure};
use image::{DynamicImage, ImageDecoder, ImageReader, metadata::Orientation};
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Cursor, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::Arc,
};

pub(super) const ENCODED_LIMIT: u64 = 64 * 1024 * 1024;
const DECODE_BUDGET: u64 = 128 * 1024 * 1024;
const METADATA_BUDGET: usize = 64 * 1024 * 1024;

// Formats such as TIFF can seek to metadata anywhere in the file.
// Charge only bytes actually read, including reads after a seek.
struct ProbeFile(io::Take<File>);

impl Read for ProbeFile {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.0.limit() == 0 && !buf.is_empty() {
            return Err(io::Error::other("image metadata read budget exhausted"));
        }
        self.0.read(buf)
    }
}

impl Seek for ProbeFile {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.0.get_mut().seek(pos)
    }
}

fn image_reader<R: Read + Seek>(
    source: R,
    allocation_budget: u64,
) -> Result<ImageReader<BufReader<R>>> {
    let mut reader = ImageReader::new(BufReader::new(source)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(allocation_budget);
    reader.limits(limits);
    Ok(reader)
}

/// A filesystem path shared by bitmap elements and backgrounds. Construction performs no I/O.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageFile {
    pub(super) path: Arc<Path>,
    pub(crate) placement: Placement,
}

impl ImageFile {
    /// Refers to a local image. The path must be absolute when the image is used.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: Arc::from(path.into().into_boxed_path()),
            placement: Placement::centered(ObjectFit::Cover),
        }
    }

    fn pixel_reader(&self) -> Result<ImageReader<BufReader<File>>> {
        let (file, meta) = crate::assets::open_image_file(&self.path)?;
        ensure!(meta.len() <= ENCODED_LIMIT, "encoded image exceeds 64 MiB");
        image_reader(file, DECODE_BUDGET)
    }

    pub(crate) fn info(&self) -> Result<(DeviceSize, bool)> {
        let probe = || {
            let (size, may_animate) = self.probe()?;
            ensure!(size.width > 0 && size.height > 0, "empty image dimensions");
            Ok((size, may_animate))
        };
        probe().with_context(|| format!("reading image dimensions from {}", self.path.display()))
    }

    fn probe(&self) -> Result<(DeviceSize, bool)> {
        let (file, _) = crate::assets::open_image_file(&self.path)?;
        let reader = image_reader(
            ProbeFile(file.take(METADATA_BUDGET as u64)),
            METADATA_BUDGET as u64,
        )?;
        // The general JPEG adapter buffers the encoded stream. Probe the JPEG headers directly.
        #[cfg(feature = "jpeg")]
        if reader.format() == Some(image::ImageFormat::Jpeg) {
            let mut jpeg = zune_jpeg::JpegDecoder::new(reader.into_inner());
            jpeg.decode_headers().map_err(|e| anyhow::anyhow!("{e}"))?;
            let (w, h) = jpeg.dimensions().context("missing JPEG dimensions")?;
            let orientation = jpeg
                .exif()
                .and_then(|exif| Orientation::from_exif_chunk(exif));
            return Ok((
                oriented(
                    w as u32,
                    h as u32,
                    orientation.unwrap_or(Orientation::NoTransforms),
                ),
                false,
            ));
        }
        #[cfg(feature = "webp")]
        if reader.format() == Some(image::ImageFormat::WebP) {
            let mut decoder = image_webp::WebPDecoder::new(reader.into_inner())?;
            decoder.set_memory_limit(METADATA_BUDGET);
            let (w, h) = decoder.dimensions();
            let orientation = decoder
                .exif_metadata()?
                .as_deref()
                .and_then(Orientation::from_exif_chunk)
                .unwrap_or(Orientation::NoTransforms);
            return Ok((oriented(w, h, orientation), decoder.is_animated()));
        }
        let may_animate = reader.format() == Some(image::ImageFormat::Gif);
        let mut decoder = reader.into_decoder()?;
        let (w, h) = decoder.dimensions();
        Ok((oriented(w, h, decoder.orientation()?), may_animate))
    }

    #[cfg(any(feature = "gif", feature = "webp"))]
    pub(crate) fn decode_for_playback(&self) -> Result<ImageAsset> {
        ImageAsset::decode_reader(self.pixel_reader()?, DECODE_BUDGET)
            .with_context(|| format!("decoding image from {}", self.path.display()))
    }

    pub(super) fn decode(&self) -> Result<ImageAsset> {
        let decode = || {
            let decoder = self.pixel_reader()?.into_decoder()?;
            ImageAsset::decode(decoder, DECODE_BUDGET)
        };
        decode().with_context(|| format!("decoding image from {}", self.path.display()))
    }
}

fn oriented(w: u32, h: u32, orientation: Orientation) -> DeviceSize {
    match orientation {
        Orientation::Rotate90
        | Orientation::Rotate270
        | Orientation::Rotate90FlipH
        | Orientation::Rotate270FlipH => DeviceSize {
            width: h,
            height: w,
        },
        _ => DeviceSize {
            width: w,
            height: h,
        },
    }
}

impl From<ImageFile> for ImageSource {
    fn from(file: ImageFile) -> Self {
        Self::File(file)
    }
}

crate::assets::source_inputs!(ImageSource, |path| Self::File(ImageFile::new(path)));

impl From<ImageFile> for Fill {
    fn from(file: ImageFile) -> Self {
        Self::ImageFile(file)
    }
}

impl ImageAsset {
    #[cfg(feature = "network")]
    pub(super) fn from_download(bytes: &[u8]) -> Result<Self> {
        let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(DECODE_BUDGET);
        reader.limits(limits);
        Self::decode_reader(reader, DECODE_BUDGET)
    }

    /// Decodes caller-supplied bytes immediately and applies the encoded orientation.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
        Self::decode_reader(
            reader,
            image::Limits::default().max_alloc.unwrap_or(u64::MAX),
        )
    }

    fn decode_reader<R: BufRead + Seek>(reader: ImageReader<R>, budget: u64) -> Result<Self> {
        #[cfg(feature = "gif")]
        if reader.format() == Some(image::ImageFormat::Gif) {
            let mut input = reader.into_inner();
            // GIF counts repeats after the first play. An absent loop extension plays once.
            let plays = match gif::Decoder::new(&mut input)?.repeat() {
                gif::Repeat::Finite(n) => Some(u32::from(n) + 1),
                gif::Repeat::Infinite => None,
            };
            input.rewind()?;
            let decoder = image::codecs::gif::GifDecoder::new(input)?;
            return Self::decode_animation(decoder, plays, budget.min(DECODE_BUDGET));
        }
        #[cfg(feature = "webp")]
        if reader.format() == Some(image::ImageFormat::WebP) {
            use image::{AnimationDecoder as _, metadata::LoopCount};
            let decoder = image::codecs::webp::WebPDecoder::new(reader.into_inner())?;
            if decoder.has_animation() {
                let plays = match decoder.loop_count() {
                    LoopCount::Finite(n) => Some(n.get()),
                    LoopCount::Infinite => None,
                };
                return Self::decode_animation(decoder, plays, budget.min(DECODE_BUDGET));
            }
            return Self::decode(decoder, budget);
        }
        Self::decode(reader.into_decoder()?, budget)
    }

    fn decode(mut decoder: impl ImageDecoder, budget: u64) -> Result<Self> {
        let (w, h) = decoder.dimensions();
        let rgba = (u64::from(w) * u64::from(h)).saturating_mul(4);
        let native = decoder.total_bytes();
        let orientation = decoder.orientation()?;
        let rotate = matches!(
            orientation,
            Orientation::Rotate90
                | Orientation::Rotate270
                | Orientation::Rotate90FlipH
                | Orientation::Rotate270FlipH
        );
        let conversion = if decoder.color_type() == image::ColorType::Rgba8 {
            0
        } else {
            rgba
        };
        let working = native.saturating_add(conversion.max(if rotate { native } else { 0 }));
        ensure!(working <= budget, "image pixels exceed the decode budget");
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(budget - working);
        decoder.set_limits(limits)?;
        let mut decoded = DynamicImage::from_decoder(decoder)?;
        decoded.apply_orientation(orientation);
        let rgba = decoded.into_rgba8();
        Self::from_rgba8(rgba.width(), rgba.height(), rgba.into_raw())
    }
}

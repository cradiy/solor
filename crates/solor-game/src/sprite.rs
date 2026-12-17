use anyhow::{Result, ensure};
use solor::{
    ImageAsset, ImageFill, ImageSampling,
    layout::{Origin, Size},
    raster::Clip,
    style::ObjectFit,
};
use std::{borrow::Cow, sync::Arc};

use crate::DrawContext;

/// Equally sized cells in a shared bitmap, numbered left to right, then top to bottom.
#[derive(Clone, Debug)]
pub struct SpriteAtlas {
    image: ImageAsset,
    columns: u32,
    rows: u32,
    sampling: ImageSampling,
}

impl SpriteAtlas {
    /// Divides an image into whole cells. Both counts must divide their axis exactly.
    pub fn grid(image: ImageAsset, columns: u32, rows: u32) -> Result<Self> {
        let size = image.dimensions();
        ensure!(
            columns > 0
                && rows > 0
                && size.width.is_multiple_of(columns)
                && size.height.is_multiple_of(rows),
            "cannot divide {}×{} image into a {columns}×{rows} sprite grid",
            size.width,
            size.height
        );
        Ok(Self {
            image,
            columns,
            rows,
            sampling: ImageSampling::default(),
        })
    }

    /// Selects the filter for frames taken from this atlas. Use nearest for pixel art.
    pub fn with_sampling(mut self, sampling: ImageSampling) -> Self {
        self.sampling = sampling;
        self
    }

    /// Number of addressable cells.
    pub fn frame_count(&self) -> usize {
        self.columns as usize * self.rows as usize
    }

    /// Selects a zero-based cell without copying its pixels.
    pub fn frame(&self, index: usize) -> Result<ImageFill> {
        ensure!(
            index < self.frame_count(),
            "sprite index {index} outside {}-frame atlas",
            self.frame_count()
        );
        let size = self.image.dimensions();
        let width = i64::from(size.width / self.columns);
        let height = i64::from(size.height / self.rows);
        let left = (index % self.columns as usize) as i64 * width;
        let top = (index / self.columns as usize) as i64 * height;
        Ok(self
            .image
            .region(Clip {
                left,
                top,
                right: left + width,
                bottom: top + height,
            })?
            .with_sampling(self.sampling))
    }

    /// Plays cells in the supplied order, including repeated or reversed indices.
    pub fn animation(
        &self,
        indices: impl IntoIterator<Item = usize>,
        fps: u32,
    ) -> Result<SpriteAnimation> {
        let frames = indices
            .into_iter()
            .map(|i| self.frame(i))
            .collect::<Result<Vec<_>>>()?;
        SpriteAnimation::new(frames, fps)
    }
}

/// A frame sequence with an independent playhead. Clones share frames and bitmap data.
#[derive(Clone, Debug)]
pub struct SpriteAnimation {
    frames: Arc<[ImageFill]>,
    fps: u32,
    position: f64,
    looping: bool,
}

impl SpriteAnimation {
    /// Loops through image regions at a fixed frame rate. Regions may have different sizes.
    pub fn new(frames: impl Into<Arc<[ImageFill]>>, fps: u32) -> Result<Self> {
        let frames = frames.into();
        ensure!(
            !frames.is_empty(),
            "a sprite animation needs at least one frame"
        );
        ensure!(fps > 0, "sprite frame rate must be positive");
        Ok(Self {
            frames,
            fps,
            position: 0.,
            looping: true,
        })
    }

    /// Stops on the last frame after one play.
    pub fn once(mut self) -> Self {
        self.looping = false;
        self
    }

    /// Advances by simulation seconds, skipping whole cycles in constant time.
    pub fn advance(&mut self, delta_seconds: f32) {
        if !delta_seconds.is_finite() || delta_seconds <= 0. {
            return;
        }
        let end = self.frames.len() as f64;
        let mut next = self.position + f64::from(delta_seconds) * f64::from(self.fps);
        // A rounded-down f32 step can leave a complete frame just short of its boundary.
        if next.ceil() - next <= f64::from(f32::EPSILON) {
            next = next.ceil();
        }
        self.position = if next < end {
            next
        } else if self.looping {
            next % end
        } else {
            end
        };
    }

    /// Returns the current region, retaining the final one after playback ends.
    pub fn frame(&self) -> &ImageFill {
        &self.frames[(self.position as usize).min(self.frames.len() - 1)]
    }

    /// True after the last frame of a single play has lasted its full interval.
    pub fn is_finished(&self) -> bool {
        self.position >= self.frames.len() as f64
    }

    /// Returns to the start of the sequence.
    pub fn restart(&mut self) {
        self.position = 0.;
    }
}

impl DrawContext<'_, '_> {
    /// Draws a whole sprite stretched to a content-local rectangle in logical pixels.
    pub fn sprite<'a>(
        &mut self,
        offset: Origin,
        size: Size,
        frame: impl Into<Cow<'a, ImageFill>>,
    ) -> Result<()> {
        self.paint_image(offset, size, frame, ObjectFit::Fill)
    }
}

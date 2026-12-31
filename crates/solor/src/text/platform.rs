use super::{FontFamily, FontRun, Line, TextStyle};
use crate::{
    Pixels,
    layout::{Origin, Result},
    raster::{Clip, RasterScale},
    style::{FontFeature, FontStyle, TextAlign, TextOverflow, WhiteSpace, WordBreak},
};
use std::{
    fmt,
    hash::{Hash, Hasher},
    io,
    num::NonZeroUsize,
    rc::Rc,
};

/// Text and layout constraints sent to a host that can use its own fonts.
pub struct PlatformTextRequest<'a> {
    /// Previous layout for a fixed-grid edit at a compatible width and style.
    /// Its source offsets refer to the previous text.
    pub previous: Option<&'a super::Paragraph>,
    /// Display text with collapsible whitespace already normalized.
    pub text: &'a str,
    /// Font size and logical line height.
    pub style: TextStyle,
    /// Available logical width, or an unconstrained measurement.
    pub width: Option<Pixels>,
    /// Requested family, with the platform default used when absent.
    pub family: Option<&'a FontFamily>,
    /// Additional families in matching order.
    pub fallbacks: &'a [FontFamily],
    /// CSS-style weight.
    pub weight: u16,
    /// Font style.
    pub slant: FontStyle,
    /// Requested OpenType features.
    pub features: &'a [FontFeature],
    /// Logical letter spacing.
    pub letter_spacing: Pixels,
    /// Line alignment.
    pub alignment: TextAlign,
    /// Maximum number of visible lines.
    pub line_clamp: Option<NonZeroUsize>,
    /// Whitespace and wrap behavior.
    pub white_space: WhiteSpace,
    /// Word breaking preference when wrapping is enabled.
    pub word_break: WordBreak,
    /// Overflow presentation.
    pub overflow: TextOverflow,
    /// Whether interactive text geometry is needed at each grapheme boundary.
    pub editable: bool,
    /// Ordered, disjoint inline font overrides in UTF-8 byte offsets of [`Self::text`].
    pub runs: &'a [FontRun],
}

/// Measures text with host-managed fonts and supplies matching rasterization.
pub trait PlatformText {
    /// Fixed character cell dimensions for grid displays. These hosts measure all
    /// text on the grid, including registered and isolated font families.
    fn cell_size(&self) -> Option<crate::layout::Size> {
        None
    }

    /// Produces the layout and its raster source from the same font settings.
    fn layout(&self, request: PlatformTextRequest<'_>) -> Result<PlatformTextLayout>;
}

/// Host layout with source byte ranges relative to the supplied display text.
pub struct PlatformTextLayout {
    /// Visible lines in reading order.
    pub lines: Vec<Line>,
    /// Source for coverage masks at presentation time.
    pub raster: PlatformTextRaster,
}

/// Sink for a tightly packed, row-major alpha mask and its device-pixel bounds.
pub type TextMaskSink<'a> = dyn FnMut(Clip, &[u8]) -> io::Result<()> + 'a;

/// Rasterizes a host-shaped paragraph into device-pixel coverage masks.
pub trait TextMaskSource {
    /// Emits masks in paint order within the device clip.
    fn rasterize(
        &self,
        origin: Origin,
        scale: RasterScale,
        clip: Clip,
        sink: &mut TextMaskSink<'_>,
    ) -> io::Result<()>;
}

/// A retained platform raster source compared by layout identity.
#[derive(Clone)]
pub struct PlatformTextRaster(Rc<dyn TextMaskSource>);

impl PlatformTextRaster {
    /// Retains a source matched to this layout.
    pub fn new(source: impl TextMaskSource + 'static) -> Self {
        Self(Rc::new(source))
    }

    /// Emits device-pixel masks for this paragraph within the clip.
    pub fn rasterize(
        &self,
        origin: Origin,
        scale: RasterScale,
        clip: Clip,
        sink: &mut TextMaskSink<'_>,
    ) -> io::Result<()> {
        self.0.rasterize(origin, scale, clip, sink)
    }
}

impl fmt::Debug for PlatformTextRaster {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PlatformTextRaster").finish_non_exhaustive()
    }
}

impl PartialEq for PlatformTextRaster {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for PlatformTextRaster {}

impl Hash for PlatformTextRaster {
    fn hash<H: Hasher>(&self, state: &mut H) {
        Rc::as_ptr(&self.0).cast::<()>().hash(state);
    }
}

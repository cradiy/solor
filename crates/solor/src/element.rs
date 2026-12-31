//! Composition, conversion at attachment, and retained element behavior.
mod bloom;
mod navigation;
pub use navigation::{NavigationAction, NavigationStack, PageDrag};
mod pixelate;
mod progressive_blur;
pub use pixelate::{Pixelate, pixelate};
pub use progressive_blur::{BlurEdge, ProgressiveBlur, progressive_blur};
pub(crate) mod image;
pub use bloom::{Bloom, bloom};
mod outline;
mod shadow;
mod stroke;
pub use stroke::{LineCap, LineJoin, Stroke, StrokeDash, StrokeSide};
mod style_binding;
pub(crate) mod svg;

use crate::{
    ContentClip,
    clip::{ClipBox, NodeClips, OverflowClip},
};
use anyhow::Context as _;
use std::{
    cell::{Cell, RefCell},
    num::NonZeroU32,
    rc::Rc,
    sync::Arc,
};

use crate::layout::{LayoutNode, Origin, Query, Scene, Size};
use crate::state::{Runtime, Signal, SignalId};
use crate::tree::NodeId;

use super::{Attachment, Context, Repaints, Result, SharedString, ViewId};
use crate::layout::{FlexDirection, FlexLayout};
use crate::length::UnitResolver;
use crate::pointer::Handlers;
use crate::style::{
    Align, Background, BorderPaint, Corners, Display, Foreground, TextStyleRefinement,
};
use crate::style::{PointerEvents, Visibility};
use crate::text::{Line, Paragraph, Text, TextStyle};
use crate::{Fill, Pixels, Style, StyleRefinement, Styled, StyledBody, px};

/// Builds an element declaration when a component is attached.
pub trait Render {
    /// Consumes the component and declares its retained element tree.
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement;
}

/// Converts a component, primitive or text value into a single-use declaration.
/// Strings become text leaves. A `Signal<SharedString>` updates the same leaf on flush.
pub trait IntoElement {
    /// Erases the declaration's concrete type for heterogeneous composition.
    fn into_element(self) -> AnyElement;
}

impl<R: Render + 'static> IntoElement for R {
    fn into_element(self) -> AnyElement {
        AnyElement(Box::new(move |target, cx, units| {
            let item = self.render(cx).into_element();
            (item.0)(target, cx, units)
        }))
    }
}

/// Layout and local drawing behavior of a retained primitive.
pub trait Element: LayoutNode {
    /// Intrinsic defaults used before inherited typography and local refinements.
    fn base_style(&self) -> Style {
        Style::default()
    }

    /// Content-specific inputs such as font metrics. The framework handles the box and paint.
    fn prepare_content(&mut self, _style: &Style) -> Result<()> {
        Ok(())
    }

    /// Records this body's content after its background.
    fn paint(&self, _cx: &mut PaintContext) -> Result<()> {
        Ok(())
    }

    /// Reports whether this element contributes custom semantic metadata or synthetic children.
    fn has_semantics(&self) -> bool {
        false
    }

    /// Appends signals read by [`LayoutNode::measure`] or [`LayoutNode::layout`] so updates invalidate layout.
    fn layout_sources(&self, _sources: &mut Vec<SignalId>) {}

    /// Appends signals read by [`Element::semantics`] so updates invalidate the semantic tree.
    fn semantic_sources(&self, _sources: &mut Vec<SignalId>) {}

    /// Populates custom semantic metadata or synthetic child nodes for this element.
    fn semantics(&self, _cx: &mut crate::semantics::SemanticContext<'_>) -> Result<()> {
        Ok(())
    }
}

fn collect_element_semantics<E: Element>(
    scene: &Scene,
    id: NodeId,
    cx: &mut crate::semantics::SemanticContext<'_>,
) -> Result<()> {
    let body = scene.body::<StyledBody<E>>(id)?;
    cx.set_content_insets(body.bounds.content_insets());
    body.content.semantics(cx)
}

impl Element for FlexLayout {
    fn base_style(&self) -> Style {
        let (row_gap, column_gap) = match self.direction {
            FlexDirection::Row | FlexDirection::RowReverse => (self.cross_gap, self.gap),
            FlexDirection::Column | FlexDirection::ColumnReverse => (self.gap, self.cross_gap),
        };
        Style {
            row_gap,
            column_gap,
            ..Style::default()
        }
    }

    fn prepare_content(&mut self, style: &Style) -> Result<()> {
        if let Some(layout) = &style.layout {
            let default_direction = match layout.display {
                Some(Display::Flex) => FlexDirection::Row,
                Some(Display::Block) => FlexDirection::Column,
                _ => self.direction,
            };
            self.direction = layout.flex_direction.unwrap_or(default_direction);
            self.wrap = layout.flex_wrap.unwrap_or(crate::style::FlexWrap::NoWrap);
            self.justify_content = layout.justify_content.unwrap_or(self.justify_content);
            self.align_items = layout.align_items.unwrap_or(self.align_items);
        }
        (self.gap, self.cross_gap) = match self.direction {
            FlexDirection::Row | FlexDirection::RowReverse => (style.column_gap, style.row_gap),
            FlexDirection::Column | FlexDirection::ColumnReverse => {
                (style.row_gap, style.column_gap)
            }
        };
        Ok(())
    }
}

impl Element for Text {
    fn base_style(&self) -> Style {
        let mut style = Style::default();
        style.text.size = self.style().size;
        style.text.line_height = self.style().line_height;
        style
    }
    fn prepare_content(&mut self, style: &Style) -> Result<()> {
        self.set_style(TextStyle {
            size: style.text.size,
            line_height: style.text.line_height,
        })?;
        self.set_paragraph_style(style.text.attributes.as_deref(), style.text.letter_spacing);
        if let Some(input) = &mut self.input {
            let attrs = style.text.attributes.as_ref();
            input.selection_color = attrs.and_then(|a| a.selection_color);
            input.caret_color = attrs.and_then(|a| a.caret_color);
            input.caret_width = input
                .cell_width
                .or(style.text.caret_width)
                .unwrap_or(crate::px(1.))
                .max(crate::px(0.5));
        }
        if let Some(sel) = &mut self.selection {
            sel.selection_color = style
                .text
                .attributes
                .as_ref()
                .and_then(|a| a.selection_color);
        }
        self.set_decorations(&style.text)?;
        Ok(())
    }
    fn paint(&self, cx: &mut PaintContext) -> Result<()> {
        let paragraph = self.resolve(Query::Exact(cx.size.width))?;
        if let Some(input) = &self.input {
            let position = cx.state.read(input.source)?.reveal_offset();
            if let Some(scroll) = self.scroll_for_caret(&paragraph, cx.size.width, position) {
                return cx.with_clip(Origin::default(), cx.size, |cx| {
                    cx.origin.x = cx.origin.x - scroll.offset;
                    cx.size.width += scroll.offset;
                    self.paint_paragraph(cx, paragraph)
                });
            }
        }
        self.paint_paragraph(cx, paragraph)
    }
    fn has_semantics(&self) -> bool {
        self.input.is_some()
    }
    fn semantic_sources(&self, sources: &mut Vec<SignalId>) {
        if let Some(input) = &self.input {
            sources.push(input.source.id());
        }
    }
    fn semantics(&self, cx: &mut crate::semantics::SemanticContext<'_>) -> Result<()> {
        if cx.is_redacted() || !cx.layout_ready() {
            return Ok(());
        }
        let Some(input) = &self.input else {
            return Ok(());
        };
        let Some(content_size) = cx.content_size() else {
            return Ok(());
        };
        let paragraph = self.resolve(Query::Exact(content_size.width))?;
        let input_state = cx.read(input.source)?;
        let h_scroll = self
            .scroll_for_caret(&paragraph, content_size.width, input_state.reveal_offset())
            .map_or(px(0.0), |s| s.offset);
        let content_origin = cx.content_origin();
        for (line_index, line) in paragraph.lines.iter().enumerate() {
            let (line_text, run) = paragraph.text_run_for_line(line);
            let bounds = crate::platform::SurfaceRect {
                origin: Origin {
                    x: content_origin.x - h_scroll,
                    y: content_origin.y + px(line.top),
                },
                size: Size {
                    width: px(line.width),
                    height: px(line.height),
                },
            };
            cx.push_child(
                crate::semantics::SyntheticNode::new(
                    line_index as u64,
                    crate::semantics::Role::TextRun,
                )
                .value(line_text)
                .bounds(bounds)
                .text_run(run),
            );
        }
        Ok(())
    }
}

impl Text {
    fn paint_paragraph(
        &self,
        cx: &mut PaintContext,
        paragraph: Rc<crate::text::Paragraph>,
    ) -> Result<()> {
        let color = cx.text_color()?;
        let decorations = self.decorations.as_deref();
        if let Some(background) = decorations.and_then(|d| d.background.as_ref()) {
            cx.text_line_fills(&paragraph, background, |line| {
                (line.top, line.top + line.height)
            })?;
        }
        let runs = self.runs.as_deref();
        if let Some(runs) = runs {
            cx.highlight_text_ranges(&paragraph, cx.size, &runs.backgrounds)?;
        }
        if paragraph.platform_raster.is_some()
            && let Some(style) = self.cell_style()
        {
            cx.commands.push(Draw::Text {
                clip: cx.clip.clone(),
                origin: cx.origin,
                size: cx.size,
                paragraph,
                span: None,
                color,
                cell_style: Some(style),
            });
            return Ok(());
        }
        if let Some((stroke, kind)) = decorations.and_then(|d| d.underline.as_ref()) {
            if *kind == crate::style::UnderlineStyle::Wavy {
                cx.wavy_underline(&paragraph, stroke, &color)?;
            } else {
                cx.text_stroke(&paragraph, stroke, &color)?;
            }
        }
        cx.draw_styled_glyphs(paragraph.clone(), cx.size, color.clone(), runs)?;
        if let Some(stroke) = decorations.and_then(|d| d.strike.as_ref()) {
            cx.text_stroke(&paragraph, stroke, &color)?;
        }
        Ok(())
    }
}

/// Determines which regions of a closed contour are filled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FillRule {
    /// A point is inside when a ray from it crosses the contour an odd number of times.
    #[default]
    EvenOdd,
    /// A point is inside when the net winding around it is nonzero.
    NonZero,
}

/// How a composited layer combines with the pixels behind it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BlendMode {
    /// Draw the layer over its backdrop using source alpha.
    #[default]
    Normal,
    /// Lighten the backdrop by multiplying the complementary colors.
    Screen,
    /// Multiply overlapping colors, preserving the contributions from uncovered areas.
    Multiply,
    /// Multiply dark backdrop channels and screen light backdrop channels.
    Overlay,
    /// Keep the darker color in each overlapping channel.
    Darken,
    /// Keep the lighter color in each overlapping channel.
    Lighten,
    /// Erase the backdrop in proportion to the composited layer's alpha.
    DestinationOut,
    /// Paint over the backdrop in proportion to its alpha, preserving that alpha.
    SourceAtop,
}

#[derive(Clone, Debug, PartialEq)]
struct LayerPass {
    source: Arc<str>,
    params: Option<[f32; 4]>,
    downsample: Option<NonZeroU32>,
}

/// Geometry of the visible portion of a subtree captured for software filtering.
#[derive(Clone, Copy, Debug)]
pub struct FilterRegion {
    /// Extent of the tightly packed capture in device pixels.
    pub extent: crate::raster::DeviceSize,
    /// Number of device pixels per logical pixel.
    pub scale: crate::raster::RasterScale,
    /// Logical size of the entire element before clipping.
    pub size: Size,
    /// Position of the capture's upper-left edge relative to the element, in device pixels.
    pub offset: [f64; 2],
}

type RasterFilter = dyn Fn(&mut [[u8; 4]], FilterRegion, [f32; 4]);
type RasterPair = dyn Fn(&[[u8; 4]], &[[u8; 4]], &mut [[u8; 4]], FilterRegion, [f32; 4]);

/// Software representation of a composed layer.
#[derive(Clone, Debug, PartialEq)]
pub enum CpuLayerEffect {
    /// Filters the captured first input in place.
    Filter(CpuSubtreeFilter),
    /// Composites two captured inputs (`first`, `second`) into an output buffer.
    Pair(CpuLayerPair),
    /// Renders the composition directly in the layer's normalized domain.
    Image(crate::CustomImage),
}

/// CPU implementation of a captured subtree effect.
#[derive(Clone)]
pub struct CpuSubtreeFilter(Rc<RasterFilter>);

impl CpuSubtreeFilter {
    /// Wraps a software filter callback matching a GPU backdrop or subtree pass.
    pub fn new(filter: impl Fn(&mut [[u8; 4]], FilterRegion, [f32; 4]) + 'static) -> Self {
        Self(Rc::new(filter))
    }

    /// Transforms tightly packed premultiplied RGBA8 pixels in place.
    pub fn rasterize(&self, pixels: &mut [[u8; 4]], region: FilterRegion, params: [f32; 4]) {
        (self.0)(pixels, region, params)
    }
}

impl PartialEq for CpuSubtreeFilter {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl std::fmt::Debug for CpuSubtreeFilter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CpuSubtreeFilter")
    }
}

/// CPU implementation of a two-input layer composition (matching a GPU [`LayerShader`]).
#[derive(Clone)]
pub struct CpuLayerPair(Rc<RasterPair>);

impl CpuLayerPair {
    /// Wraps a premultiplied RGBA8 two-input pixel compositor.
    ///
    /// `first`, `second`, and `output` are tightly packed row-major slices of length
    /// `region.extent.width * region.extent.height`. The callback must write premultiplied
    /// RGBA8 pixels into `output`.
    pub fn new(
        f: impl Fn(&[[u8; 4]], &[[u8; 4]], &mut [[u8; 4]], FilterRegion, [f32; 4]) + 'static,
    ) -> Self {
        Self(Rc::new(f))
    }

    /// Composites `first` and `second` into `output`.
    pub fn composite(
        &self,
        first: &[[u8; 4]],
        second: &[[u8; 4]],
        output: &mut [[u8; 4]],
        region: FilterRegion,
        params: [f32; 4],
    ) {
        (self.0)(first, second, output, region, params)
    }
}

impl PartialEq for CpuLayerPair {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl std::fmt::Debug for CpuLayerPair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CpuLayerPair")
    }
}

/// An ordered GPU composition over the same element bounds.
#[derive(Clone, Debug, PartialEq)]
pub struct LayerShader {
    /// Shader that samples the two captured layers.
    pub first: Arc<str>,
    following: Option<Arc<Vec<LayerPass>>>,
    downsample: u32,
    first_downsample: Option<NonZeroU32>,
}

impl LayerShader {
    /// Starts a composition with a shader that samples the two input layers.
    pub fn new(source: impl Into<Arc<str>>) -> Self {
        Self {
            first: source.into(),
            following: None,
            downsample: 1,
            first_downsample: None,
        }
    }

    /// Divides the width and height of intermediate render targets by this factor.
    /// The final pass always uses the destination resolution. Zero is treated as one.
    pub fn downsampled(mut self, factor: u32) -> Self {
        self.downsample = factor.max(1);
        self
    }

    /// Returns the chain's default intermediate resolution divisor.
    pub fn downsample(&self) -> u32 {
        self.downsample
    }

    /// Sets the output resolution divisor for the most recently added pass.
    /// Overrides the chain default when another pass follows. The final output is full size.
    pub fn at_downsample(mut self, factor: u32) -> Self {
        let divisor = NonZeroU32::new(factor.max(1));
        if let Some(passes) = &mut self.following {
            Arc::make_mut(passes).last_mut().unwrap().downsample = divisor;
        } else {
            self.first_downsample = divisor;
        }
        self
    }

    /// Appends a pass. Its first input is the original first layer and its
    /// second input is the preceding pass's result.
    pub fn then(self, source: impl Into<Arc<str>>) -> Self {
        self.append(source.into(), None)
    }

    /// Appends a pass with its own parameters. Other passes still use the draw parameters.
    pub fn then_with_params(self, source: impl Into<Arc<str>>, params: [f32; 4]) -> Self {
        self.append(source.into(), Some(params))
    }

    fn append(mut self, source: Arc<str>, params: Option<[f32; 4]>) -> Self {
        Arc::make_mut(self.following.get_or_insert_with(Default::default)).push(LayerPass {
            source,
            params,
            downsample: None,
        });
        self
    }

    /// Returns subsequent shaders with their effective parameters, in paint order.
    pub fn following(&self, params: [f32; 4]) -> impl Iterator<Item = (&Arc<str>, [f32; 4])> {
        self.passes(params)
            .skip(1)
            .map(|(source, values, _)| (source, values))
    }

    /// Iterates shader sources, draw parameters and requested resolution divisors in paint order.
    pub fn passes(&self, params: [f32; 4]) -> impl Iterator<Item = (&Arc<str>, [f32; 4], u32)> {
        std::iter::once((
            &self.first,
            params,
            self.first_downsample
                .map_or(self.downsample, NonZeroU32::get),
        ))
        .chain(
            self.following
                .as_deref()
                .into_iter()
                .flatten()
                .map(move |pass| {
                    (
                        &pass.source,
                        pass.params.unwrap_or(params),
                        pass.downsample.map_or(self.downsample, NonZeroU32::get),
                    )
                }),
        )
    }
}

impl<T: Into<Arc<str>>> From<T> for LayerShader {
    fn from(source: T) -> Self {
        Self::new(source)
    }
}

trait Primitive: std::any::Any {
    fn same(&self, other: &dyn std::any::Any) -> bool;
}

impl<T: PartialEq + 'static> Primitive for T {
    fn same(&self, other: &dyn std::any::Any) -> bool {
        other.downcast_ref::<T>() == Some(self)
    }
}

/// Immutable drawing data interpreted by the host that owns the view.
#[derive(Clone)]
pub struct HostPrimitive(Rc<dyn Primitive>);

impl HostPrimitive {
    /// Borrows the payload when it matches the renderer's primitive type.
    pub fn downcast_ref<T: 'static>(&self) -> Option<&T> {
        (self.0.as_ref() as &dyn std::any::Any).downcast_ref()
    }
}

impl PartialEq for HostPrimitive {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0) || self.0.same(other.0.as_ref())
    }
}

impl std::fmt::Debug for HostPrimitive {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HostPrimitive")
    }
}

/// A recorded drawing operation. Origins are local to the recording target.
#[derive(Clone, Debug, PartialEq)]
pub enum Draw {
    /// A bounded primitive for a dedicated presentation host.
    Host {
        /// Ancestor clip in the recording coordinate space.
        clip: Option<Arc<ContentClip>>,
        /// Upper-left corner of the primitive.
        origin: Origin,
        /// Logical extent of the primitive.
        size: Size,
        /// Retained data in the host's own format.
        primitive: HostPrimitive,
    },
    /// Composites the enclosed commands as a single layer over the destination.
    Group {
        /// Ancestor clip applied after compositing this group into its parent space.
        clip: Option<Arc<ContentClip>>,
        /// Optional 2D affine transform applied when compositing this group into its parent space.
        transform: Option<crate::Transform2D>,
        /// Optional luminance mapping applied before group opacity.
        gradient_map: Option<crate::GradientMap>,
        /// Blend operation used when drawing the group onto its backdrop.
        blend_mode: BlendMode,
        /// Group opacity, with 255 representing full coverage.
        alpha: u8,
        /// Commands in paint order, in the group's pre-transform coordinate space.
        draws: Vec<Draw>,
    },
    /// Diffuses the highlights of an isolated subtree over its original pixels.
    Bloom {
        /// Ancestor clip applied to the output.
        clip: Option<Arc<ContentClip>>,
        /// Top-left corner of the effect bounds.
        origin: Origin,
        /// Logical extent of the effect.
        size: Size,
        /// Highlight extraction and diffusion parameters.
        settings: Bloom,
        /// Subtree commands in paint order.
        content: Vec<Draw>,
    },
    /// Blurs a subtree inward from one edge.
    ProgressiveBlur {
        /// Ancestor clip applied to the output.
        clip: Option<Arc<ContentClip>>,
        /// Top-left corner of the effect bounds.
        origin: Origin,
        /// Logical extent of the effect.
        size: Size,
        /// Blur edge, extent and radius.
        settings: ProgressiveBlur,
        /// Subtree commands in paint order.
        content: Vec<Draw>,
    },
    /// Mixes an isolated subtree with its cell-center samples.
    Pixelate {
        /// Ancestor clip applied to the output.
        clip: Option<Arc<ContentClip>>,
        /// Top-left corner of the effect bounds.
        origin: Origin,
        /// Logical extent of the effect.
        size: Size,
        /// Cell size and mix strength.
        settings: Pixelate,
        /// Subtree commands in paint order.
        content: Vec<Draw>,
    },
    /// Samples two independent paint layers with a GPU fragment effect.
    LayerPair {
        /// Ancestor clip on the output.
        clip: Option<Arc<ContentClip>>,
        /// Top-left corner of the common UV domain.
        origin: Origin,
        /// Logical size of the common UV domain and output.
        size: Size,
        /// Shader passes applied to the captured inputs.
        shader: LayerShader,
        /// Per-draw shader parameters.
        params: [f32; 4],
        /// Equivalent composition for software rendering.
        cpu: Option<CpuLayerEffect>,
        /// Optional stable identity for caching the frozen first input across frames.
        snapshot_key: Option<u64>,
        /// Independent inputs in sampling order.
        inputs: [Rc<Vec<Draw>>; 2],
    },
    /// Filters previously painted pixels in the current render target.
    BackdropEffect {
        /// Ancestor clip applied to the output.
        clip: Option<Arc<ContentClip>>,
        /// Upper-left corner of the sampling domain.
        origin: Origin,
        /// Logical size of the sampling domain and output.
        size: Size,
        /// Passes that filter the captured background.
        shader: LayerShader,
        /// Per-draw shader parameters.
        params: [f32; 4],
        /// Equivalent backdrop filter for software rendering.
        cpu: Option<CpuSubtreeFilter>,
    },
    /// Composites content through the alpha of an independently painted mask.
    Masked {
        /// Ancestor clip applied to the result.
        clip: Option<Arc<ContentClip>>,
        /// Commands defining mask coverage.
        mask: Vec<Draw>,
        /// Commands supplying premultiplied color and alpha.
        content: Vec<Draw>,
    },
    /// Draws one sinusoidal underline across a shaped line.
    WavyUnderline {
        /// Effective clip, including the label's content box.
        clip: Option<Arc<ContentClip>>,
        /// Upper-left corner and horizontal phase origin of the wave.
        origin: Origin,
        /// Line width and wave band height. The stroke is one third of the band height.
        size: Size,
        /// Foreground paint across the wave.
        color: crate::Ink,
    },
    /// Filters previously painted pixels under a rounded box in the current layer.
    BackdropBlur {
        /// Ancestor clip on the filter output.
        clip: Option<Arc<ContentClip>>,
        /// Upper-left corner of the box.
        origin: Origin,
        /// Size of the filtered region.
        size: Size,
        /// Sampling radius in logical pixels.
        radius: Pixels,
        /// Fitted radii of the output mask.
        corner_radii: Corners<Pixels>,
        /// Profile applied to the fitted radii.
        corner_curve: crate::CornerCurve,
    },
    /// Consecutive stretched regions of one shared bitmap in paint order.
    ImageBatch {
        /// Effective clip shared by the regions.
        clip: Option<Arc<ContentClip>>,
        /// Translation from batch coordinates into the recording target.
        origin: Origin,
        /// Image and ordered instances shared by retained frames.
        batch: Rc<crate::ImageBatch>,
    },
    /// Fills a rounded rectangle.
    Fill {
        /// Effective clip in the same coordinates as the origin.
        clip: Option<Arc<ContentClip>>,
        /// Upper-left corner of the fill.
        origin: Origin,
        /// Extent of the rectangle.
        size: Size,
        /// Color or gradient covering the rectangle.
        fill: Fill,
        /// Corner radii in logical pixels, fitted to the fill bounds.
        corner_radii: Corners<Pixels>,
        /// Profile applied to the fitted radii.
        corner_curve: crate::CornerCurve,
    },
    /// Paints a single inner or outer shadow of a rounded border box.
    Shadow {
        /// Ancestor clip in the recording coordinate space.
        clip: Option<Arc<ContentClip>>,
        /// Upper-left corner of the unshifted box.
        origin: Origin,
        /// Extent of the unshifted box.
        size: Size,
        /// Fitted corner radii of the unshifted box.
        corner_radii: Corners<Pixels>,
        /// Profile applied to the fitted radii.
        corner_curve: crate::CornerCurve,
        /// Layer parameters in logical pixels.
        shadow: crate::style::BoxShadow<Pixels>,
    },
    /// Paints the ring between a box and its inner border edges.
    Border {
        /// Effective clip in view coordinates.
        clip: Option<Arc<ContentClip>>,
        /// Upper-left corner of the border box.
        origin: Origin,
        /// Border-box extent.
        size: Size,
        /// Per-edge widths and fills, with outer radii fitted at draw time.
        paint: Rc<crate::style::BorderPaint>,
    },
    /// Fills closed contours as one shape.
    Polygon {
        /// Effective clip in view coordinates.
        clip: Option<Arc<ContentClip>>,
        /// Content origin for the local vertices.
        origin: Origin,
        /// Local vertices grouped into independently closed contours.
        contours: smallvec::SmallVec<[Rc<[Origin]>; 1]>,
        /// Rule used to determine the interior.
        rule: FillRule,
        /// Paint mapped to the complete polygon bounds.
        fill: Fill,
    },
    /// Strokes connected segments with round joins and round ends.
    Polyline {
        /// Effective clip in view coordinates.
        clip: Option<Arc<ContentClip>>,
        /// Content origin for the local points.
        origin: Origin,
        /// Ordered vertices of each contour in local logical pixels.
        contours: smallvec::SmallVec<[Rc<[Origin]>; 1]>,
        /// Whether each contour connects its last vertex to its first.
        closed: bool,
        /// Full stroke width in logical pixels.
        width: Pixels,
        /// Foreground mapped to the full stroke bounds, including caps.
        ink: crate::Ink,
    },
    /// Draws a fitted SVG viewport.
    Svg {
        /// Content box intersected with the ancestor clip.
        clip: Option<Arc<ContentClip>>,
        /// Rounded content boundary before positioning and fitting the artwork.
        rounded_clip: Option<Rc<crate::RoundedClip>>,
        /// Upper-left corner of the fitted viewport.
        origin: Origin,
        /// Fitted viewport in logical pixels.
        size: Size,
        /// Parsed artwork retained through submission.
        asset: crate::SvgAsset,
        /// Foreground applied to the alpha mask, or source colors when absent.
        tint: Option<crate::Ink>,
    },
    /// Draws a shaped paragraph.
    Text {
        /// Effective clip in the same coordinates as the origin.
        clip: Option<Arc<ContentClip>>,
        /// Upper-left corner of the paragraph.
        origin: Origin,
        /// Assigned content box used to clip glyphs.
        size: Size,
        /// Shaped text retained for this command.
        paragraph: Rc<Paragraph>,
        /// Visual glyph span to paint, or the whole paragraph.
        span: Option<crate::text::GlyphSpan>,
        /// Foreground applied to the glyphs.
        color: crate::Ink,
        /// Character-grid typography, including decorations painted by the host.
        cell_style: Option<Rc<crate::text::CellTextStyle>>,
    },
}

impl Draw {
    /// Effective overflow clip for this primitive. Group children carry their own clips.
    pub fn content_clip(&self) -> Option<&ContentClip> {
        match self {
            Self::ProgressiveBlur { clip, .. }
            | Self::Pixelate { clip, .. }
            | Self::Bloom { clip, .. }
            | Self::LayerPair { clip, .. }
            | Self::Group { clip, .. }
            | Self::Masked { clip, .. } => clip.as_deref(),
            Self::Host { clip, .. }
            | Self::BackdropEffect { clip, .. }
            | Self::WavyUnderline { clip, .. }
            | Self::BackdropBlur { clip, .. }
            | Self::Shadow { clip, .. }
            | Self::Border { clip, .. }
            | Self::ImageBatch { clip, .. }
            | Self::Fill { clip, .. }
            | Self::Polygon { clip, .. }
            | Self::Polyline { clip, .. }
            | Self::Svg { clip, .. }
            | Self::Text { clip, .. } => clip.as_deref(),
        }
    }
}

/// Local content bounds, inherited color and state access during recording.
pub struct PaintContext<'a> {
    #[cfg(any(feature = "gif", feature = "webp", feature = "svg-raster"))]
    image_owner: (&'a crate::Instance, crate::NodeId),
    origin: Origin,
    // Position of this node's border box in the clip coordinate system.
    frame_offset: Origin,
    units: UnitResolver,
    /// Assigned content area after removing padding.
    pub size: Size,
    corner_radii: Corners<Pixels>,
    corner_curve: crate::CornerCurve,
    text_color: &'a Foreground,
    commands: &'a mut Vec<Draw>,
    // Only extend the last image recorded in this scope. A nested scope may roll back.
    image_run_end: usize,
    clip: Option<Arc<ContentClip>>,
    next_frame: bool,
    state: &'a Runtime<()>,
    reads: &'a RefCell<Vec<SignalId>>,
    mouse_position: Signal<Option<Origin>>,
    engine: &'a crate::TextSystem,
}

fn collect_contours(
    contours: impl IntoIterator<Item = impl Into<Rc<[Origin]>>>,
    minimum: usize,
) -> Result<smallvec::SmallVec<[Rc<[Origin]>; 1]>> {
    let mut rings = smallvec::SmallVec::new();
    for contour in contours {
        let points = contour.into();
        validate_points(&points)?;
        if points.len() >= minimum {
            rings.push(points);
        }
    }
    Ok(rings)
}

fn normalized_opacity(value: f32) -> Result<f32> {
    anyhow::ensure!(value.is_finite(), "opacity must be finite");
    Ok(value.clamp(0.0, 1.0))
}

fn opacity_alpha(value: f32) -> u8 {
    (value * 255.0).round() as u8
}

fn validate_points(points: &[Origin]) -> Result<()> {
    anyhow::ensure!(
        points
            .iter()
            .all(|p| p.x.get().is_finite() && p.y.get().is_finite()),
        "invalid path point"
    );
    Ok(())
}

impl<'paint> PaintContext<'paint> {
    /// Records immutable data for a matching host renderer. Equal values must
    /// produce the same output within the specified bounds.
    pub fn draw_host(
        &mut self,
        offset: Origin,
        size: Size,
        primitive: impl PartialEq + 'static,
    ) -> Result<()> {
        let origin = self
            .origin
            .checked_add(offset)
            .context("invalid paint offset")?;
        anyhow::ensure!(
            size.width.is_extent() && size.height.is_extent(),
            "invalid host primitive size"
        );
        self.commands.push(Draw::Host {
            clip: self.clip.clone(),
            origin,
            size,
            primitive: HostPrimitive(Rc::new(primitive)),
        });
        Ok(())
    }

    /// Returns a cloneable shaper sharing this UI's fonts and bounded shaping cache.
    pub fn text_shaper(&self) -> crate::TextShaper {
        crate::TextShaper::from_system(self.engine.clone())
    }

    /// Shapes text using this UI's fonts and shared paragraph cache.
    pub fn shape_text(
        &self,
        content: impl Into<SharedString>,
        typography: &crate::style::Typography,
        query: Query,
    ) -> Result<Rc<Paragraph>> {
        self.engine.shape_text_runs(content, typography, &[], query)
    }

    /// Shapes ordered font ranges together using this UI's fonts and shared paragraph cache.
    pub fn shape_text_runs(
        &self,
        content: impl Into<SharedString>,
        typography: &crate::style::Typography,
        runs: &[crate::text::FontRun],
        query: Query,
    ) -> Result<Rc<Paragraph>> {
        self.engine
            .shape_text_runs(content, typography, runs, query)
    }

    /// Shapes a [`crate::text::StyledText`] snapshot into a [`crate::text::StyledParagraph`]
    /// using this UI's fonts and shared paragraph cache.
    pub fn shape_styled_text(
        &self,
        content: &crate::text::StyledText,
        typography: &crate::style::Typography,
        query: Query,
    ) -> Result<crate::text::StyledParagraph> {
        content.layout_with(&self.text_shaper(), typography, query)
    }

    /// Draws shaped glyphs at the local origin. The size bounds the ink and clips the glyphs.
    pub fn draw_paragraph(
        &mut self,
        paragraph: Rc<Paragraph>,
        size: Size,
        color: impl Into<crate::Ink>,
    ) {
        self.commands.push(Draw::Text {
            cell_style: None,
            clip: self.clip.clone(),
            origin: self.origin,
            size,
            paragraph,
            span: None,
            color: color.into(),
        });
    }

    /// Paints consecutive visual glyphs from a locally shaped line, retaining paragraph coordinates.
    pub fn draw_glyph_span(
        &mut self,
        paragraph: Rc<Paragraph>,
        span: crate::text::GlyphSpan,
        color: impl Into<crate::Ink>,
    ) -> Result<()> {
        anyhow::ensure!(
            paragraph.platform_raster.is_none(),
            "glyph spans require local shaping"
        );
        anyhow::ensure!(
            paragraph
                .lines
                .get(span.line)
                .and_then(|line| line.glyphs.get(span.glyphs.clone()))
                .is_some(),
            "invalid visual glyph span"
        );
        self.commands.push(Draw::Text {
            cell_style: None,
            clip: self.clip.clone(),
            origin: self.origin,
            size: paragraph.content,
            paragraph,
            span: Some(span),
            color: color.into(),
        });
        Ok(())
    }

    /// Paints range backgrounds using the paragraph's caret geometry. Call before drawing the glyphs.
    /// Ranges are ordered and disjoint. Each visible rectangle has its own gradient coordinates.
    pub fn highlight_text_ranges(
        &mut self,
        paragraph: &Paragraph,
        size: Size,
        runs: &[crate::text::InkRun],
    ) -> Result<()> {
        self.paint_range_bands(paragraph, size, runs, crate::text::RangeBand::Line)
    }

    pub(crate) fn draw_styled_glyphs(
        &mut self,
        paragraph: Rc<Paragraph>,
        size: Size,
        default: impl Into<crate::Ink>,
        runs: Option<&crate::text::TextRuns>,
    ) -> Result<()> {
        let Some(runs) = runs else {
            self.draw_paragraph(paragraph, size, default);
            return Ok(());
        };
        self.paint_range_bands(
            &paragraph,
            size,
            &runs.underlines,
            crate::text::RangeBand::Underline,
        )?;
        self.draw_paragraph_runs(paragraph.clone(), size, default, &runs.foregrounds)?;
        self.paint_range_bands(
            &paragraph,
            size,
            &runs.strikethroughs,
            crate::text::RangeBand::Strikethrough,
        )
    }

    fn paint_range_bands(
        &mut self,
        paragraph: &Paragraph,
        size: Size,
        runs: &[crate::text::InkRun],
        band: crate::text::RangeBand,
    ) -> Result<()> {
        if runs.is_empty() {
            return Ok(());
        }
        size.validate()?;
        crate::text::InkRun::validate(runs, &paragraph.text)?;
        paragraph.visit_ranges(
            runs,
            size,
            band,
            |run| &run.range,
            |run, at, extent| {
                let origin = Origin {
                    x: self.origin.x + at.x,
                    y: self.origin.y + at.y,
                };
                self.record_fill(origin, extent, run.ink.clone().into(), Corners::default());
            },
        );
        Ok(())
    }

    /// Paints a locally shaped paragraph with foreground overrides in source order.
    /// Gaps use the default ink. Each glyph cluster takes the ink at its first source byte.
    pub fn draw_paragraph_runs(
        &mut self,
        paragraph: Rc<Paragraph>,
        size: Size,
        default: impl Into<crate::Ink>,
        runs: &[crate::text::InkRun],
    ) -> Result<()> {
        let default = default.into();
        if runs.is_empty() {
            self.draw_paragraph(paragraph, size, default);
            return Ok(());
        }
        crate::text::InkRun::validate(runs, &paragraph.text)?;
        if paragraph.platform_raster.is_some()
            && !paragraph.text.is_empty()
            && paragraph.lines.iter().all(|line| line.glyphs.is_empty())
        {
            self.draw_paragraph(paragraph, size, default);
            return Ok(());
        }
        let gradients = crate::text::RunGradient::collect(&paragraph, runs);
        for (line_index, line) in paragraph.lines.iter().enumerate() {
            let ink_at = |glyph: &crate::text::Glyph| {
                let byte = line.source_start + glyph.start;
                let index = runs.partition_point(|run| run.range.end <= byte);
                runs.get(index)
                    .filter(|run| run.range.start <= byte)
                    .map(|_| index)
            };
            let mut start = 0;
            while start < line.glyphs.len() {
                let ink = ink_at(&line.glyphs[start]);
                let len = 1 + line.glyphs[start + 1..]
                    .iter()
                    .take_while(|g| ink_at(g) == ink)
                    .count();
                let end = start + len;
                self.commands.push(Draw::Text {
                    cell_style: None,
                    clip: self.clip.clone(),
                    origin: self.origin,
                    size,
                    span: Some(crate::text::GlyphSpan {
                        line: line_index,
                        glyphs: start..end,
                        gradient_bounds: ink.and_then(|i| {
                            let run = &runs[i];
                            if !matches!(run.ink, crate::Ink::Gradient(_)) {
                                return None;
                            }
                            gradients[gradients.partition_point(|g| g.range.end <= run.range.start)]
                                .bounds()
                        }),
                    }),
                    paragraph: paragraph.clone(),
                    color: ink.map_or(&default, |i| &runs[i].ink).clone(),
                });
                start = end;
            }
        }
        Ok(())
    }

    /// The element's current corner radii fitted to the local drawing size.
    pub fn corner_radii(&self) -> Corners<Pixels> {
        self.corner_radii.fit_to(self.size)
    }

    /// Profile used by the styled element's background and border.
    pub fn corner_curve(&self) -> crate::CornerCurve {
        self.corner_curve
    }

    /// Returns this element's content box in view-local logical pixels.
    pub fn view_bounds(&self) -> crate::platform::SurfaceRect {
        crate::platform::SurfaceRect {
            origin: Origin {
                x: self.frame_offset.x + self.origin.x,
                y: self.frame_offset.y + self.origin.y,
            },
            size: self.size,
        }
    }

    /// Returns the active mouse position in view-local logical pixels, if a mouse is present
    /// in this view, and subscribes this element to repaint when it moves or leaves.
    pub fn mouse_position(&self) -> Result<Option<Origin>> {
        Ok(*self.read(self.mouse_position)?)
    }

    /// Reads the inherited foreground and tracks a bound color for repaint.
    pub fn text_color(&self) -> Result<crate::Ink> {
        match self.text_color {
            Foreground::Fixed(ink) => Ok(ink.clone()),
            Foreground::Bound(color) => Ok(self.read_property(color)?.into()),
            Foreground::Gradient(signal) => Ok(self.read(*signal)?.clone().into()),
            Foreground::Ink(signal) => Ok(self.read(*signal)?.clone()),
            #[cfg(feature = "shader")]
            Foreground::ScalarShader(fill) => fill.sample(self),
            #[cfg(feature = "shader")]
            Foreground::VectorShader(fill) => fill.sample(self),
        }
    }

    /// Samples a signal and subscribes this element to changes after successful paint.
    /// The value can stay borrowed while recording drawing commands.
    pub fn read<T: 'static>(&self, signal: Signal<T>) -> Result<&'paint T> {
        let value = self.state.read(signal)?;
        self.track_read(signal.id());
        Ok(value)
    }

    /// Reads a constant or signal-backed property and tracks it for repaint.
    pub fn read_property<T: Clone + 'static>(
        &self,
        property: &crate::style::Property<T>,
    ) -> Result<T> {
        let value = property.read(self.state)?;
        if let Some(id) = property.source_id() {
            self.track_read(id);
        }
        Ok(value)
    }

    fn track_read(&self, id: SignalId) {
        let mut reads = self.reads.borrow_mut();
        if !reads.contains(&id) {
            reads.push(id);
        }
    }

    /// Requests another host-paced frame after this view frame is submitted.
    /// Call on each paint while animation is active. Requests from siblings coalesce.
    pub fn request_animation_frame(&mut self) {
        self.next_frame = true;
    }

    /// Draws against transparent pixels and composites the result over the parent.
    /// Blend modes inside the callback see only earlier drawing in this layer.
    pub fn with_layer<R>(
        &mut self,
        draw: impl FnOnce(&mut PaintContext<'_>) -> Result<R>,
    ) -> Result<R> {
        let start = self.commands.len();
        let value = self.scoped(self.origin, self.clip.clone(), draw)?;
        if start < self.commands.len() {
            let draws = self.commands.split_off(start);
            self.commands.push(Draw::Group {
                clip: None,
                transform: None,
                gradient_map: None,
                blend_mode: BlendMode::Normal,
                alpha: 255,
                draws,
            });
        }
        Ok(value)
    }

    /// Composites two independently painted inputs over the current element's bounds on the GPU.
    /// Define WGSL `fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f`.
    /// Both `sample_first(uv)` and `sample_second(uv)` read the nearest texel in the
    /// same normalized domain, with transparent black outside. Samples and results
    /// use premultiplied sRGB. `sample_first_linear(uv)` and `sample_second_linear(uv)`
    /// interpolate the four surrounding texels with a transparent border, while
    /// `sample_first_clamped(uv)` and `sample_second_clamped(uv)` clamp to the captured
    /// region's edge texels instead.
    /// Size is expressed in logical pixels.
    /// `layer_texel_size()` gives the UV offset for one device pixel on each axis.
    /// After downsampling, use `previous_texel_size()` to step across the preceding
    /// output and `sample_previous_linear(uv)` or `sample_previous_clamped(uv)` to
    /// interpolate it at the destination.
    pub fn with_layer_pair(
        &mut self,
        shader: impl Into<LayerShader>,
        params: [f32; 4],
        first: impl FnOnce(&mut PaintContext<'_>) -> Result<()>,
        second: impl FnOnce(&mut PaintContext<'_>) -> Result<()>,
    ) -> Result<()> {
        self.record_layer_pair(shader.into(), params, None, first, second)
    }

    /// Composes the two inputs on the GPU and samples the supplied image on software
    /// renderers. The image covers the same bounds as the shader output.
    pub fn with_layer_pair_or_image(
        &mut self,
        shader: impl Into<LayerShader>,
        params: [f32; 4],
        image: crate::CustomImage,
        first: impl FnOnce(&mut PaintContext<'_>) -> Result<()>,
        second: impl FnOnce(&mut PaintContext<'_>) -> Result<()>,
    ) -> Result<()> {
        self.record_layer_pair(
            shader.into(),
            params,
            Some(CpuLayerEffect::Image(image)),
            first,
            second,
        )
    }

    fn record_layer_pair(
        &mut self,
        shader: LayerShader,
        params: [f32; 4],
        cpu: Option<CpuLayerEffect>,
        first: impl FnOnce(&mut PaintContext<'_>) -> Result<()>,
        second: impl FnOnce(&mut PaintContext<'_>) -> Result<()>,
    ) -> Result<()> {
        let clip = self.clip.clone();
        self.scoped(self.origin, None, |cx| {
            let start = cx.commands.len();
            cx.with_clip(Origin::default(), cx.size, first)?;
            let first = cx.commands.split_off(start);
            cx.with_clip(Origin::default(), cx.size, second)?;
            let second = cx.commands.split_off(start);
            cx.commands.push(Draw::LayerPair {
                clip,
                origin: cx.origin,
                size: cx.size,
                shader,
                params,
                cpu,
                snapshot_key: None,
                inputs: [Rc::new(first), Rc::new(second)],
            });
            Ok(())
        })
    }

    pub(crate) fn push_snapshot_pair(
        &mut self,
        shader: LayerShader,
        params: [f32; 4],
        cpu: Option<CpuLayerEffect>,
        snapshot_key: u64,
    ) {
        self.commands.push(Draw::LayerPair {
            clip: self.clip.clone(),
            origin: self.origin,
            size: self.size,
            shader,
            params,
            cpu,
            snapshot_key: Some(snapshot_key),
            inputs: Default::default(),
        });
    }

    /// Filters the already painted background within the current content box on the GPU.
    /// Define WGSL `fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f`.
    /// `sample_backdrop(uv)` reads the nearest pixel of the box before this call, with
    /// transparent black outside. `sample_backdrop_linear(uv)` interpolates that original
    /// background across all passes, and `sample_backdrop_clamped(uv)` clamps to edge texels.
    /// Return premultiplied sRGB to replace the clipped output.
    /// In a chain, `sample_previous(uv)` reads the last pass, or the original background
    /// in the first pass. `sample_previous_linear(uv)` interpolates premultiplied texels
    /// with a transparent border, while `sample_previous_clamped(uv)` clamps to the captured
    /// region's edge texels. `previous_texel_size()` and `output_texel_size()` give the
    /// normalized UV spacing of the input and output texels for the current pass.
    pub fn backdrop_effect(&mut self, shader: impl Into<LayerShader>, params: [f32; 4]) {
        self.record_backdrop_effect(self.origin, self.size, shader.into(), params, None);
    }

    /// Applies a backdrop shader paired with a software fallback filter over the current element.
    pub fn backdrop_effect_with_cpu(
        &mut self,
        shader: impl Into<LayerShader>,
        params: [f32; 4],
        cpu: CpuSubtreeFilter,
    ) {
        self.record_backdrop_effect(self.origin, self.size, shader.into(), params, Some(cpu));
    }

    /// Applies a backdrop shader within a content-local rectangle. Shader UVs span this
    /// rectangle. Include any margin needed by the filter in its size. The current clip
    /// restricts the final output while leaving the sampling rectangle intact.
    pub fn backdrop_effect_in(
        &mut self,
        offset: Origin,
        size: Size,
        shader: impl Into<LayerShader>,
        params: [f32; 4],
    ) -> Result<()> {
        self.record_backdrop_effect_in(offset, size, shader.into(), params, None)
    }

    /// Applies a backdrop shader and matching software fallback filter within a content-local rectangle.
    pub fn backdrop_effect_in_with_cpu(
        &mut self,
        offset: Origin,
        size: Size,
        shader: impl Into<LayerShader>,
        params: [f32; 4],
        cpu: CpuSubtreeFilter,
    ) -> Result<()> {
        self.record_backdrop_effect_in(offset, size, shader.into(), params, Some(cpu))
    }

    fn record_backdrop_effect_in(
        &mut self,
        offset: Origin,
        size: Size,
        shader: LayerShader,
        params: [f32; 4],
        cpu: Option<CpuSubtreeFilter>,
    ) -> Result<()> {
        size.validate()?;
        let origin = self
            .origin
            .checked_add(offset)
            .context("invalid backdrop origin")?;
        self.record_backdrop_effect(origin, size, shader, params, cpu);
        Ok(())
    }

    fn record_backdrop_effect(
        &mut self,
        origin: Origin,
        size: Size,
        shader: LayerShader,
        params: [f32; 4],
        cpu: Option<CpuSubtreeFilter>,
    ) {
        self.commands.push(Draw::BackdropEffect {
            clip: self.clip.clone(),
            origin,
            size,
            shader,
            params,
            cpu,
        });
    }

    /// Paints content through the alpha of a separate mask in the same local coordinates.
    /// Both callbacks draw on transparent backgrounds. The mask's color is ignored.
    pub fn with_alpha_mask<R>(
        &mut self,
        mask: impl FnOnce(&mut PaintContext<'_>) -> Result<()>,
        content: impl FnOnce(&mut PaintContext<'_>) -> Result<R>,
    ) -> Result<R> {
        let clip = self.clip.clone();
        self.scoped(self.origin, None, |cx| {
            let start = cx.commands.len();
            mask(cx)?;
            let mask = cx.commands.split_off(start);
            let value = content(cx)?;
            if mask.is_empty() {
                cx.commands.truncate(start);
            } else if cx.commands.len() > start {
                let content = cx.commands.split_off(start);
                cx.commands.push(Draw::Masked {
                    clip,
                    mask,
                    content,
                });
            }
            Ok(value)
        })
    }

    /// Composites the callback's drawing as one layer at the given opacity.
    /// Finite values are clamped to 0–1. Opacity zero still runs the callback.
    pub fn with_opacity<R>(
        &mut self,
        opacity: f32,
        draw: impl FnOnce(&mut PaintContext<'_>) -> Result<R>,
    ) -> Result<R> {
        self.with_group(
            opacity_alpha(normalized_opacity(opacity)?),
            None,
            BlendMode::Normal,
            draw,
        )
    }

    /// Recolors the callback's composited pixels by sampling the map at their luminance.
    pub fn with_gradient_map<R>(
        &mut self,
        map: &crate::GradientMap,
        draw: impl FnOnce(&mut PaintContext<'_>) -> Result<R>,
    ) -> Result<R> {
        self.with_group(
            255,
            (map.strength() > 0.).then_some(map),
            BlendMode::Normal,
            draw,
        )
    }

    /// Composites the callback's drawing onto its backdrop with the selected blend mode.
    pub fn with_blend_mode<R>(
        &mut self,
        mode: BlendMode,
        draw: impl FnOnce(&mut PaintContext<'_>) -> Result<R>,
    ) -> Result<R> {
        self.with_group(255, None, mode, draw)
    }

    fn with_group<R>(
        &mut self,
        alpha: u8,
        map: Option<&crate::GradientMap>,
        mode: BlendMode,
        draw: impl FnOnce(&mut PaintContext<'_>) -> Result<R>,
    ) -> Result<R> {
        let start = self.commands.len();
        let value = self.scoped(self.origin, self.clip.clone(), draw)?;
        crate::frame::wrap_group(self.commands, start, alpha, map, mode, None, None);
        Ok(value)
    }

    /// Draws relative to a translated origin. Nested offsets add together.
    /// Existing clips stay in place and clips created inside use the translated coordinates.
    pub fn with_offset<R>(
        &mut self,
        offset: Origin,
        draw: impl FnOnce(&mut PaintContext<'_>) -> Result<R>,
    ) -> Result<R> {
        let origin = self
            .origin
            .checked_add(offset)
            .context("invalid paint offset")?;
        self.scoped(origin, self.clip.clone(), draw)
    }

    /// Clips drawing inside the callback to a rectangle in content-local coordinates.
    /// Nested clips intersect. The drawing origin and content size stay the same.
    /// An error discards the callback's commands and frame request.
    pub fn with_clip<R>(
        &mut self,
        offset: Origin,
        size: Size,
        draw: impl FnOnce(&mut PaintContext<'_>) -> Result<R>,
    ) -> Result<R> {
        let origin = self
            .origin
            .checked_add(offset)
            .and_then(|local| self.frame_offset.checked_add(local))
            .context("invalid clip origin")?;
        let clip = self
            .clip
            .as_deref()
            .cloned()
            .unwrap_or_default()
            .intersect_rect(origin, size)?;
        self.scoped(self.origin, Some(Arc::new(clip)), draw)
    }

    fn scoped<R>(
        &mut self,
        origin: Origin,
        clip: Option<Arc<ContentClip>>,
        draw: impl FnOnce(&mut PaintContext<'_>) -> Result<R>,
    ) -> Result<R> {
        let start = self.commands.len();
        let mut scoped = PaintContext {
            commands: self.commands,
            image_run_end: 0,
            origin,
            clip,
            next_frame: false,
            ..*self
        };
        match draw(&mut scoped) {
            Ok(value) => {
                self.next_frame |= scoped.next_frame;
                Ok(value)
            }
            Err(error) => {
                self.commands.truncate(start);
                Err(error)
            }
        }
    }

    fn text_stroke(
        &mut self,
        paragraph: &Paragraph,
        stroke: &crate::text::Stroke,
        foreground: &crate::Ink,
    ) -> Result<()> {
        let color = stroke.color.as_ref().unwrap_or(foreground);
        let height = stroke.thickness.get();
        self.text_line_fills(paragraph, color, |line| {
            let center = line.baseline - stroke.position.get();
            (center - height * 0.5, center + height * 0.5)
        })
    }

    fn wavy_underline(
        &mut self,
        paragraph: &Paragraph,
        stroke: &crate::text::Stroke,
        foreground: &crate::Ink,
    ) -> Result<()> {
        let color = stroke.color.as_ref().unwrap_or(foreground);
        if color.is_clear_solid() {
            return Ok(());
        }
        let height = stroke.thickness * 3.0;
        anyhow::ensure!(height.is_extent(), "invalid underline extent");
        self.with_clip(Origin::default(), self.size, |cx| {
            for line in &paragraph.lines {
                let (left, right) = line.advance_bounds();
                let center = px(line.baseline) - stroke.position;
                let top = center - height * 0.5;
                if right > left
                    && right > 0.
                    && left < cx.size.width.get()
                    && top < cx.size.height
                    && center + height * 0.5 > px(0.)
                {
                    cx.commands.push(Draw::WavyUnderline {
                        origin: Origin {
                            x: cx.origin.x + px(left),
                            y: cx.origin.y + top,
                        },
                        size: Size {
                            width: px(right - left),
                            height,
                        },
                        color: color.clone(),
                        clip: cx.clip.clone(),
                    });
                }
            }
            Ok(())
        })
    }

    fn text_line_fills(
        &mut self,
        paragraph: &Paragraph,
        color: &crate::Ink,
        vertical_bounds: impl Fn(&Line) -> (f32, f32),
    ) -> Result<()> {
        if color.is_clear_solid() {
            return Ok(());
        }
        let fill = Fill::from(color.clone());
        let spatial = !matches!(color, crate::Ink::Solid(_));
        for line in &paragraph.lines {
            let (left, right) = line.advance_bounds();
            let (top, bottom) = vertical_bounds(line);
            let (x0, x1) = (left.max(0.), right.min(self.size.width.get()));
            let (y0, y1) = (top.max(0.), bottom.min(self.size.height.get()));
            if x1 <= x0 || y1 <= y0 {
                continue;
            }
            let needs_clip = spatial && (left, right, top, bottom) != (x0, x1, y0, y1);
            let (left, right, top, bottom) = if needs_clip {
                (left, right, top, bottom)
            } else {
                (x0, x1, y0, y1)
            };
            let record = |cx: &mut PaintContext<'_>| {
                cx.record_fill(
                    Origin {
                        x: cx.origin.x + px(left),
                        y: cx.origin.y + px(top),
                    },
                    Size {
                        width: px(right - left),
                        height: px(bottom - top),
                    },
                    fill.clone(),
                    Corners::default(),
                );
                Ok(())
            };
            if needs_clip {
                // Sample across the full line when only part of its ink is visible.
                self.with_clip(Origin::default(), self.size, record)?;
            } else {
                record(self)?;
            }
        }
        Ok(())
    }

    /// Fills a polygon in local logical pixels, implicitly closing the contour.
    /// The even-odd rule determines the interior, including at self-intersections.
    /// Gradients use the polygon's unclipped bounding box.
    pub fn fill_polygon(
        &mut self,
        points: impl Into<Rc<[Origin]>>,
        fill: impl Into<Fill>,
    ) -> Result<()> {
        self.fill_polygon_with_rule(points, fill, FillRule::EvenOdd)
    }

    /// Fills a closed polygon in local logical pixels using the given winding rule.
    pub fn fill_polygon_with_rule(
        &mut self,
        points: impl Into<Rc<[Origin]>>,
        fill: impl Into<Fill>,
        rule: FillRule,
    ) -> Result<()> {
        self.fill_contours([points], fill, rule)
    }

    /// Fills straight-sided contours as one shape using a shared paint box.
    /// Each contour closes independently. Contours with fewer than three vertices are skipped.
    pub fn fill_contours(
        &mut self,
        contours: impl IntoIterator<Item = impl Into<Rc<[Origin]>>>,
        fill: impl Into<Fill>,
        rule: FillRule,
    ) -> Result<()> {
        let rings = collect_contours(contours, 3)?;
        if !rings.is_empty() {
            self.commands.push(Draw::Polygon {
                origin: self.origin,
                clip: self.clip.clone(),
                contours: rings,
                rule,
                fill: fill.into(),
            });
        }
        Ok(())
    }

    /// Strokes consecutive local points with the specified stroke. A width alone uses round caps and joins.
    /// Gradients span the unclipped bounds of the stroke, including its width.
    /// Fewer than two points or a zero-width stroke produces no drawing.
    pub fn stroke_polyline(
        &mut self,
        points: impl Into<Rc<[Origin]>>,
        stroke: impl Into<Stroke>,
        ink: impl Into<crate::Ink>,
    ) -> Result<()> {
        self.record_stroke([points], stroke.into(), ink.into(), false)
    }

    /// Strokes a polygon with the specified joins, connecting the final vertex to the first.
    /// At least three vertices are required to draw the outline.
    pub fn stroke_polygon(
        &mut self,
        points: impl Into<Rc<[Origin]>>,
        stroke: impl Into<Stroke>,
        ink: impl Into<crate::Ink>,
    ) -> Result<()> {
        self.stroke_contours([points], stroke, ink)
    }

    /// Strokes independently closed contours with one shared ink.
    /// Overlapping outlines composite once. Each contour needs at least three vertices.
    pub fn stroke_contours(
        &mut self,
        contours: impl IntoIterator<Item = impl Into<Rc<[Origin]>>>,
        stroke: impl Into<Stroke>,
        ink: impl Into<crate::Ink>,
    ) -> Result<()> {
        self.record_stroke(contours, stroke.into(), ink.into(), true)
    }

    /// Strokes the inside or outside of a filled region, including its hole boundaries.
    pub fn stroke_aligned_contours(
        &mut self,
        contours: impl IntoIterator<Item = impl Into<Rc<[Origin]>>>,
        stroke: impl Into<Stroke>,
        side: StrokeSide,
        rule: FillRule,
        ink: impl Into<crate::Ink>,
    ) -> Result<()> {
        let stroke = stroke.into();
        stroke.validate()?;
        let contours = collect_contours(contours, 3)?;
        let ink = ink.into();
        if contours.is_empty() || stroke.width == px(0.) || ink.is_clear_solid() {
            return Ok(());
        }
        self.fill_contours(
            stroke.aligned_outlines(&contours, side, rule)?,
            ink,
            FillRule::NonZero,
        )
    }

    fn record_stroke(
        &mut self,
        contours: impl IntoIterator<Item = impl Into<Rc<[Origin]>>>,
        stroke: Stroke,
        ink: crate::Ink,
        closed: bool,
    ) -> Result<()> {
        stroke.validate()?;
        let width = stroke.width;
        let contours = collect_contours(contours, if closed { 3 } else { 2 })?;
        if !contours.is_empty() && width.get() > 0.0 && !ink.is_clear_solid() {
            if stroke.dash.is_some()
                || stroke.join != LineJoin::Round
                || (!closed && stroke.cap != LineCap::Round)
            {
                return self.fill_contours(
                    stroke.outlines(&contours, closed),
                    ink,
                    FillRule::NonZero,
                );
            }
            self.commands.push(Draw::Polyline {
                origin: self.origin,
                clip: self.clip.clone(),
                contours,
                closed,
                width,
                ink,
            });
        }
        Ok(())
    }

    /// Fills a rectangle at an offset from the content origin in logical pixels.
    pub fn fill_rect(&mut self, offset: Origin, size: Size, fill: impl Into<Fill>) -> Result<()> {
        self.fill_rounded_rect(offset, size, px(0.0), fill)
    }

    /// Draws a border inside a content-local rectangle, leaving its interior untouched.
    pub fn stroke_rect(
        &mut self,
        offset: Origin,
        size: Size,
        border: impl Into<Rc<BorderPaint>>,
    ) -> Result<()> {
        size.validate()?;
        let origin = self
            .origin
            .checked_add(offset)
            .context("invalid border origin")?;
        let paint = border.into();
        let w = paint.widths;
        anyhow::ensure!(
            [w.top, w.right, w.bottom, w.left]
                .into_iter()
                .all(Pixels::is_extent),
            "invalid border width"
        );
        anyhow::ensure!(paint.radii.valid_radii(), "invalid corner radius");
        if size.width > px(0.)
            && size.height > px(0.)
            && paint.visible_fills().iter().any(Option::is_some)
        {
            self.commands.push(Draw::Border {
                origin,
                size,
                clip: self.clip.clone(),
                paint,
            });
        }
        Ok(())
    }

    /// Fills a content-local rectangle with a shared radius or individual corner radii.
    /// Oversized radii shrink proportionally to fit the edges.
    pub fn fill_rounded_rect(
        &mut self,
        offset: Origin,
        size: Size,
        radii: impl Into<Corners<Pixels>>,
        fill: impl Into<Fill>,
    ) -> Result<()> {
        let radii = radii.into();
        anyhow::ensure!(radii.valid_radii(), "invalid corner radius");
        anyhow::ensure!(
            size.width.is_extent() && size.height.is_extent(),
            "invalid fill extent"
        );
        let origin = self
            .origin
            .checked_add(offset)
            .context("invalid fill origin")?;
        self.record_fill(origin, size, fill.into(), radii.fit_to(size));
        Ok(())
    }

    /// Fills a circle in content-local logical pixels, mapping the fill to its diameter.
    /// A zero radius records no drawing.
    pub fn fill_circle(
        &mut self,
        center: Origin,
        radius: Pixels,
        fill: impl Into<Fill>,
    ) -> Result<()> {
        anyhow::ensure!(radius.is_extent(), "invalid circle radius");
        let diameter = radius
            .checked_add(radius)
            .context("circle diameter outside layout range")?;
        let offset = Origin {
            x: center.x - radius,
            y: center.y - radius,
        };
        let origin = self
            .origin
            .checked_add(offset)
            .context("invalid circle origin")?;
        if radius.get() > 0.0 {
            self.record_fill(
                origin,
                Size {
                    width: diameter,
                    height: diameter,
                },
                fill.into(),
                Corners::all(radius),
            );
        }
        Ok(())
    }

    /// Records a rectangle at the content origin.
    pub fn fill(&mut self, size: Size, fill: impl Into<Fill>) {
        self.record_fill(self.origin, size, fill.into(), Corners::default());
    }

    fn record_image_fill(&mut self, fill: Fill) {
        self.commands.push(Draw::Fill {
            clip: self.clip.clone(),
            origin: self.origin,
            size: self.size,
            fill,
            corner_radii: self.corner_radii(),
            corner_curve: self.corner_curve,
        });
    }

    fn record_fill(
        &mut self,
        origin: Origin,
        size: Size,
        fill: Fill,
        corner_radii: Corners<Pixels>,
    ) {
        self.commands.push(Draw::Fill {
            clip: self.clip.clone(),
            origin,
            size,
            fill,
            corner_radii,
            corner_curve: crate::CornerCurve::Circular,
        });
    }
}

pub(super) type EventHandler = Box<dyn Fn(&mut Context<'_>) -> Result<()>>;

// The paint subscription and the retained box share only the sampled color.
pub(super) struct BoundColor {
    source: crate::style::Property<crate::Rgba>,
    value: Cell<ColorValue>,
}

#[derive(Clone, Copy)]
enum ColorValue {
    Ready(crate::Rgba),
    Dirty,
    Retired,
}

impl BoundColor {
    fn paint(&self, cx: &PaintContext<'_>, retained: bool) -> Result<crate::Rgba> {
        if retained
            && let ColorValue::Ready(value) = self.value.get()
            && let Some(source) = self.source.source_id()
        {
            cx.track_read(source);
            return Ok(value);
        }
        let value = cx.read_property(&self.source)?;
        self.value.set(ColorValue::Ready(value));
        Ok(value)
    }

    pub(super) fn sample(&self, state: &Runtime<()>) -> Option<crate::Rgba> {
        match self.value.get() {
            ColorValue::Ready(value) => Some(value),
            ColorValue::Retired => None,
            ColorValue::Dirty => match self.source.read(state) {
                Ok(value) => {
                    self.value.set(ColorValue::Ready(value));
                    Some(value)
                }
                Err(error) => {
                    self.value.set(ColorValue::Retired);
                    log::warn!("sampling background color: {error:#}");
                    None
                }
            },
        }
    }
}

#[derive(Clone)]
struct MountedBackground {
    color: Option<Rc<BoundColor>>,
    placement: crate::bitmap::Placement,
    source: Background,
}

#[derive(Clone)]
pub(crate) struct SavedBackground {
    background: Option<Box<MountedBackground>>,
    frame_paint: FramePaint,
}

impl MountedBackground {
    fn resolve(style: &Style, units: UnitResolver) -> Result<Option<Box<Self>>> {
        let Some(source) = &style.background else {
            return Ok(None);
        };
        if let Background::GradientColor(color) = source
            && !(0.0..=1.0).contains(&color.position)
        {
            return Err(crate::GradientError::InvalidOffset.into());
        }
        use crate::{bitmap::Placement, style::ObjectFit};
        let placement = match source {
            #[cfg(feature = "image")]
            Background::Fixed(Fill::ImageFile(_)) => {
                Placement::resolve(style, units, ObjectFit::Cover)?
            }
            Background::Fixed(Fill::Image(_) | Fill::CustomImage(_))
            | Background::Bound(_)
            | Background::Image(_)
            | Background::ImageRegion(_)
            | Background::CustomImage(_) => Placement::resolve(style, units, ObjectFit::Cover)?,
            _ => Placement::centered(ObjectFit::Cover),
        };
        Ok(Some(Box::new(Self {
            source: source.clone(),
            color: None,
            placement,
        })))
    }
}
/// When an element records new drawing commands.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RefreshMode {
    /// Reuse commands until a paint dependency or layout changes.
    #[default]
    OnDemand,
    /// Sample on every host frame, including frames with identical inputs.
    Continuous,
}

/// A fixed refresh mode or a runtime-selected mode.
pub enum RefreshPolicy {
    /// Use this mode throughout the element's attachment.
    Fixed(RefreshMode),
    /// Follow the current value of the signal.
    Bound(Signal<RefreshMode>),
}

impl From<RefreshMode> for RefreshPolicy {
    fn from(mode: RefreshMode) -> Self {
        Self::Fixed(mode)
    }
}

impl From<Signal<RefreshMode>> for RefreshPolicy {
    fn from(mode: Signal<RefreshMode>) -> Self {
        Self::Bound(mode)
    }
}

#[derive(Clone, Default)]
pub(super) struct InheritedText {
    animated_color: bool,
    fixed: TextStyleRefinement,
    bindings: crate::style::Bindings,
}

type Record = Box<dyn Fn(&Scene, NodeId, &mut PaintContext) -> Result<()>>;

type IndicatorPaint = Box<dyn Fn(&mut PaintContext<'_>) -> Result<()>>;

pub(crate) struct FocusIndicator {
    paint: IndicatorPaint,
    pub(crate) visible: bool,
}

fn record_content<E: Element>(scene: &Scene, id: NodeId, cx: &mut PaintContext) -> Result<()> {
    let body = scene.body::<StyledBody<E>>(id)?;
    cx.size = body.content_size(cx.size);
    cx.origin = body.origin();
    body.content.paint(cx)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FramePaint {
    Empty,
    FixedBackground,
    FixedLabel,
    Recorded,
}

impl FramePaint {
    pub(super) fn is_fixed_draw(self) -> bool {
        matches!(self, Self::FixedBackground | Self::FixedLabel)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct TransformSpec {
    pub ops: crate::transform::Operations,
    pub origin_x: crate::Length,
    pub origin_y: crate::Length,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum LayerPairRole {
    Ordinary,
    Owner,
    SecondInput,
}

pub(super) struct MountedNode {
    pub(super) layer_pair_role: LayerPairRole,
    pub(crate) snapshot_host: Option<crate::snapshot_transition::SnapshotHost>,
    pub(super) id: NodeId,
    pub(super) offset: usize,
    pub(super) frame_paint: FramePaint,
    // Content reflow can move or resize this box independently of fixed draw commands.
    pub(super) reflow_box: bool,
    pub(super) visible: bool,
    pub(super) local_visible: bool,
    pub(super) local_disabled: bool,
    pub(crate) disabled: bool,
    pub(super) local_inert: bool,
    pub(crate) inert: bool,
    pub(super) local_back_inert: bool,
    pub(crate) back_inert: bool,
    pub(super) focus_trap: bool,
    pub(super) restore_focus: bool,
    pub(super) saved_focus: Option<NodeId>,
    pub(crate) semantics: Option<Box<crate::semantics::NodeSemantics>>,
    pub(crate) semantic_hook: Option<crate::semantics::ElementSemanticHook>,
    pub(super) focusable: bool,
    pub(crate) selection_scope: bool,
    pub(super) auto_focus: bool,
    paint_mode: RefreshPolicy,
    pub(super) text_style: InheritedText,
    text_color: Foreground,
    pub(crate) corner_radii: Corners<Pixels>,
    pub(crate) corner_curve: crate::CornerCurve,
    backdrop_blur: Pixels,
    background: Option<Box<MountedBackground>>,
    border: Option<Rc<crate::style::BorderPaint>>,
    outline: Option<Box<outline::MountedOutline>>,
    shadows: Option<Box<shadow::Shadows>>,
    pub(super) binding_target: Option<NodeId>,
    record: Option<Record>,
    pub(super) owned: crate::Owned,
    pub(crate) handlers: Option<Box<Handlers>>,
    pub(super) opacity: f32,
    pub(super) blend_mode: BlendMode,
    pub(super) gradient_map: Option<crate::GradientMap>,
    pub(super) transform: Option<Box<TransformSpec>>,
    pub(super) z_index: i32,
    pub(crate) cursor: Option<crate::style::Cursor>,
    pub(crate) hit_testable: bool,
    pub(crate) inspector_ignored: bool,
    pub(crate) overflow_clip: OverflowClip,
    pub(crate) scroll_axes: crate::pointer::ScrollAxes,
}

impl MountedNode {
    pub(crate) fn is_hit_enabled(&self) -> bool {
        self.hit_testable
            && !self.inert
            && self
                .handlers
                .as_deref()
                .and_then(|h| h.hit_predicate.as_deref())
                .is_none_or(|pred| pred())
    }

    pub(crate) fn border_widths(&self) -> crate::Edges {
        self.border
            .as_deref()
            .map_or(crate::Edges::default(), |border| border.widths)
    }

    pub(super) fn set_border_widths(&mut self, widths: crate::Edges) {
        if let Some(border) = &mut self.border
            && border.widths != widths
        {
            Rc::make_mut(border).widths = widths;
        }
    }

    pub(super) fn set_corner_radii(&mut self, radii: Corners<Pixels>) -> bool {
        if self.corner_radii == radii {
            return false;
        }
        self.corner_radii = radii;
        if let Some(border) = &mut self.border {
            Rc::make_mut(border).radii = radii;
        }
        if let Some(outline) = &mut self.outline {
            outline.set_radii(radii);
        }
        true
    }

    pub(crate) fn set_shadows(&mut self, layers: crate::transition::ShadowLayers) -> bool {
        let next = shadow::Shadows::from_layers(layers);
        if self.shadows == next {
            return false;
        }
        self.shadows = next;
        true
    }

    fn transition_color(&self, property: crate::TransitionProperty) -> Option<crate::Rgba> {
        match property {
            crate::TransitionProperty::BackgroundColor => match &self.background.as_ref()?.source {
                Background::Fixed(Fill::Solid(color)) => Some(*color),
                _ => None,
            },
            crate::TransitionProperty::TextColor => match self.text_color {
                Foreground::Fixed(crate::Ink::Solid(color)) => Some(color),
                _ => None,
            },
            crate::TransitionProperty::OutlineColor => self.outline.as_ref()?.color(),
            edge => self.border.as_ref()?.solid_color(edge.border_edge()?),
        }
    }

    pub(super) fn set_transition_color(
        &mut self,
        property: crate::TransitionProperty,
        color: crate::Rgba,
    ) -> bool {
        match property {
            crate::TransitionProperty::BackgroundColor => {
                let Some(Background::Fixed(Fill::Solid(current))) =
                    self.background.as_mut().map(|bg| &mut bg.source)
                else {
                    return false;
                };
                if *current == color {
                    return false;
                }
                *current = color;
            }
            crate::TransitionProperty::TextColor => {
                let Foreground::Fixed(crate::Ink::Solid(current)) = &mut self.text_color else {
                    return false;
                };
                if *current == color {
                    return false;
                }
                *current = color;
            }
            crate::TransitionProperty::OutlineColor => {
                let Some(outline) = &mut self.outline else {
                    return false;
                };
                if outline.color() == Some(color) {
                    return false;
                }
                outline.set_color(color);
            }
            edge => {
                let Some(side) = edge.border_edge() else {
                    return false;
                };
                let Some(border) = &mut self.border else {
                    return false;
                };
                if border
                    .solid_color(side)
                    .is_none_or(|current| current == color)
                {
                    return false;
                }
                let fills = &mut Rc::make_mut(border).fills;
                *[
                    &mut fills.top,
                    &mut fills.right,
                    &mut fills.bottom,
                    &mut fills.left,
                ][side] = Some(Fill::Solid(color));
            }
        }
        true
    }

    pub(super) fn set_transition_length(
        &mut self,
        property: crate::TransitionProperty,
        value: Pixels,
    ) -> bool {
        if property == crate::TransitionProperty::BackdropBlur {
            return std::mem::replace(&mut self.backdrop_blur, value) != value;
        }
        self.outline
            .as_deref_mut()
            .is_some_and(|outline| outline.set_length(property, value))
    }

    pub(super) fn set_palette_position(&mut self, value: f32) -> bool {
        if let Some(paint) = &mut self.background
            && let Background::GradientColor(color) = &mut paint.source
            && color.position != value
        {
            color.position = value;
            return true;
        }
        false
    }

    pub(super) fn bound_color(&self) -> Option<&Rc<BoundColor>> {
        self.background.as_ref()?.color.as_ref()
    }

    pub(super) fn alpha(&self) -> u8 {
        opacity_alpha(self.opacity)
    }

    pub(super) fn is_group(&self) -> bool {
        self.layer_pair_role == LayerPairRole::Owner
            || self.alpha() < 255
            || self.blend_mode != BlendMode::Normal
            || self.gradient_map.is_some()
            || self.transform.is_some()
    }

    pub(crate) fn resolve_transform(
        &self,
        area: crate::platform::SurfaceRect,
        units: UnitResolver,
    ) -> Result<Option<crate::Transform2D>> {
        let Some(spec) = self.transform.as_deref() else {
            return Ok(None);
        };
        crate::Transform2D::from_style(
            &spec.ops,
            spec.origin_x,
            spec.origin_y,
            area.origin,
            area.size,
            units,
        )
    }

    pub(crate) fn can_focus(&self) -> bool {
        self.visible && self.focusable && !self.disabled && !self.inert
    }

    pub(crate) fn is_active_focus_trap(&self) -> bool {
        self.focus_trap && self.visible && !self.inert
    }

    pub(crate) fn inspect_save_background(&self) -> SavedBackground {
        SavedBackground {
            background: self.background.clone(),
            frame_paint: self.frame_paint,
        }
    }

    pub(crate) fn inspect_set_solid_background(&mut self, color: crate::Rgba) {
        self.background = Some(Box::new(MountedBackground {
            color: None,
            placement: crate::bitmap::Placement::centered(crate::style::ObjectFit::Cover),
            source: Background::Fixed(Fill::Solid(color)),
        }));
        self.frame_paint = FramePaint::Recorded;
    }

    pub(crate) fn inspect_clear_background(&mut self) {
        self.background = None;
        self.frame_paint = FramePaint::Recorded;
    }

    pub(crate) fn inspect_restore_background(&mut self, saved: SavedBackground) {
        self.background = saved.background;
        self.frame_paint = saved.frame_paint;
    }

    pub(crate) fn inspect_save_border(&self) -> Option<Rc<crate::style::BorderPaint>> {
        self.border.clone()
    }

    pub(crate) fn inspect_set_border(&mut self, paint: Option<Rc<crate::style::BorderPaint>>) {
        self.border = paint;
    }

    pub(crate) fn inspect_appearance(
        &self,
        state: &Runtime<()>,
    ) -> crate::inspect::MountedInspectAppearance {
        let (background, background_color) = match self.background.as_deref().map(|b| &b.source) {
            Some(Background::Fixed(fill)) => {
                let (label, color) = crate::inspect::format_fill(fill);
                (Some(label), color)
            }
            Some(Background::Color(prop)) => match prop.read(state) {
                Ok(color) => (
                    Some(SharedString::from(crate::inspect::format_rgba(color))),
                    Some(color),
                ),
                Err(_) => (Some(SharedString::from_static("color(bound)")), None),
            },
            Some(Background::GradientColor(gc)) => match gc.palette.sample(gc.position) {
                Ok(color) => (
                    Some(SharedString::from(crate::inspect::format_rgba(color))),
                    Some(color),
                ),
                Err(_) => (Some(SharedString::from_static("gradient-color")), None),
            },
            Some(Background::Bound(sig)) => match state.read(*sig) {
                Ok(fill) => {
                    let (label, color) = crate::inspect::format_fill(fill);
                    (Some(label), color)
                }
                Err(_) => (Some(SharedString::from_static("fill(bound)")), None),
            },
            Some(Background::Gradient(_)) => (
                Some(SharedString::from_static("linear-gradient(...)")),
                None,
            ),
            Some(Background::PointGradient(_)) => {
                (Some(SharedString::from_static("point-gradient(...)")), None)
            }
            Some(Background::Checkerboard(_)) => {
                (Some(SharedString::from_static("checkerboard(...)")), None)
            }
            Some(Background::DiagonalStripes(_)) => (
                Some(SharedString::from_static("diagonal-stripes(...)")),
                None,
            ),
            Some(
                Background::Image(_) | Background::ImageRegion(_) | Background::CustomImage(_),
            ) => (Some(SharedString::from_static("image(...)")), None),
            None => (None, None),
        };
        let border_color = self
            .border
            .as_deref()
            .and_then(|b| (0..4).find_map(|side| b.solid_color(side)));
        let text_color = match &self.text_color {
            Foreground::Fixed(crate::Ink::Solid(color)) => Some(*color),
            Foreground::Bound(prop) => prop.read(state).ok(),
            Foreground::Ink(sig) => state.read(*sig).ok().and_then(|ink| match ink {
                crate::Ink::Solid(color) => Some(*color),
                _ => None,
            }),
            _ => None,
        };
        crate::inspect::MountedInspectAppearance {
            background,
            background_color,
            border_color,
            shadow_count: self.shadows.as_deref().map_or(0, |s| s.layers().len()),
            backdrop_blur: self.backdrop_blur,
            text_color,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn new(
        id: NodeId,
        layer_pair_role: LayerPairRole,
        snapshot_host: Option<Rc<crate::snapshot_transition::SnapshotInner>>,
        handlers: Option<Box<Handlers>>,
        focusable: bool,
        selection_scope: bool,
        auto_focus: bool,
        local_disabled: bool,
        local_inert: bool,
        local_back_inert: bool,
        focus_trap: bool,
        restore_focus: bool,
        semantics: Option<Box<crate::semantics::NodeSemantics>>,
        semantic_hook: Option<crate::semantics::ElementSemanticHook>,
        mut mounted: style_binding::PreparedStyle,
        fixed_label: bool,
        paint_mode: RefreshPolicy,
        record: Option<Record>,
        inspector_ignored: bool,
    ) -> Self {
        let style = mounted.style;
        let frame_paint = if handlers
            .as_deref()
            .is_some_and(|h| h.focus_indicator.is_some())
            || mounted.backdrop_blur > px(0.)
            || mounted.border.is_some()
            || mounted.outline.is_some()
            || mounted.shadows.is_some()
            || !mounted.fixed
            || !matches!(paint_mode, RefreshPolicy::Fixed(RefreshMode::OnDemand))
        {
            FramePaint::Recorded
        } else if record.is_none() {
            match &style.background {
                None => FramePaint::Empty,
                Some(Background::Fixed(_) | Background::GradientColor(_)) => {
                    FramePaint::FixedBackground
                }
                Some(Background::Color(source)) => {
                    if let Some(paint) = mounted.background.as_mut() {
                        paint.color = Some(Rc::new(BoundColor {
                            source: source.clone(),
                            value: Cell::new(ColorValue::Dirty),
                        }));
                    }
                    FramePaint::Recorded
                }
                Some(_) => FramePaint::Recorded,
            }
        } else if fixed_label
            && style.background.is_none()
            && !style.text.attributes.as_deref().is_some_and(|a| {
                a.underline
                    .is_some_and(|s| s != crate::style::UnderlineStyle::None)
                    || a.strikethrough == Some(true)
                    || a.text_background
                        .as_ref()
                        .is_some_and(|ink| !ink.is_clear_solid())
            })
            && matches!(style.text.color, Foreground::Fixed(_))
        {
            FramePaint::FixedLabel
        } else {
            FramePaint::Recorded
        };
        Self {
            layer_pair_role,
            snapshot_host: snapshot_host
                .map(|inner| crate::snapshot_transition::SnapshotHost { inner }),
            id,
            offset: 0,
            local_visible: mounted.visible,
            local_disabled,
            disabled: local_disabled,
            local_inert,
            inert: local_inert,
            local_back_inert,
            back_inert: local_back_inert,
            focus_trap,
            restore_focus,
            saved_focus: None,
            semantics,
            semantic_hook,
            focusable,
            selection_scope,
            auto_focus,
            visible: mounted.visible,
            frame_paint,
            reflow_box: false,
            paint_mode,
            binding_target: None,
            handlers,
            opacity: mounted.opacity,
            blend_mode: style
                .appearance
                .as_deref()
                .and_then(|a| a.blend_mode)
                .unwrap_or_default(),
            gradient_map: style_binding::gradient_map(&style),
            transform: mounted.transform,
            z_index: style
                .appearance
                .as_deref()
                .and_then(|a| a.z_index)
                .unwrap_or_default(),
            overflow_clip: OverflowClip::from_layout(
                style.layout.as_deref(),
                mounted.scroll_axes.gutter,
            ),
            scroll_axes: mounted.scroll_axes,
            cursor: style.appearance.as_deref().and_then(|a| a.cursor),
            hit_testable: style.appearance.as_deref().and_then(|a| a.pointer_events)
                != Some(PointerEvents::None),
            inspector_ignored,
            text_style: mounted.text,
            text_color: style.text.color,
            corner_radii: style.corner_radii,
            corner_curve: style.corner_curve,
            backdrop_blur: mounted.backdrop_blur,
            background: mounted.background,
            border: mounted.border,
            outline: mounted.outline,
            shadows: mounted.shadows,
            owned: Default::default(),
            record,
        }
    }

    pub(super) fn host_root(id: NodeId) -> Self {
        Self::portal_node(id, 0, false, false, None, None)
    }

    pub(super) fn overlay_slot(
        id: NodeId,
        focus_trap: bool,
        restore_focus: bool,
        saved_focus: Option<NodeId>,
        context_scope: Option<Rc<crate::ContextScope>>,
    ) -> Self {
        Self::portal_node(
            id,
            i32::MAX,
            focus_trap,
            restore_focus,
            saved_focus,
            context_scope,
        )
    }

    fn portal_node(
        id: NodeId,
        z_index: i32,
        focus_trap: bool,
        restore_focus: bool,
        saved_focus: Option<NodeId>,
        context_scope: Option<Rc<crate::ContextScope>>,
    ) -> Self {
        Self {
            layer_pair_role: LayerPairRole::Ordinary,
            snapshot_host: None,
            id,
            offset: 0,
            local_visible: true,
            local_disabled: false,
            disabled: false,
            local_inert: false,
            inert: false,
            local_back_inert: false,
            back_inert: false,
            focus_trap,
            restore_focus,
            saved_focus,
            semantics: None,
            semantic_hook: None,
            focusable: false,
            selection_scope: false,
            auto_focus: false,
            visible: true,
            frame_paint: FramePaint::Empty,
            reflow_box: false,
            paint_mode: RefreshMode::OnDemand.into(),
            binding_target: None,
            handlers: None,
            opacity: 1.0,
            blend_mode: BlendMode::Normal,
            gradient_map: None,
            transform: None,
            z_index,
            overflow_clip: OverflowClip::default(),
            scroll_axes: crate::pointer::ScrollAxes::default(),
            cursor: None,
            hit_testable: false,
            inspector_ignored: false,
            text_style: InheritedText::default(),
            text_color: Foreground::Fixed(crate::Rgba::new(0, 0, 0, 0).into()),
            corner_radii: Corners::default(),
            corner_curve: Default::default(),
            backdrop_blur: px(0.0),
            background: None,
            border: None,
            outline: None,
            shadows: None,
            owned: crate::Owned {
                context_scope,
                ..Default::default()
            },
            record: None,
        }
    }

    pub(super) fn paint(
        &self,
        instance: &crate::Instance,
        state: &Runtime<()>,
        frame_clips: Option<(&NodeClips, Origin)>,
        commands: &mut Vec<Draw>,
    ) -> Result<bool> {
        let scene = &instance.scene;
        if scene.is_pending() {
            anyhow::bail!("layout pending");
        }
        instance.paint_reads.borrow_mut().clear();
        if !self.visible {
            return Ok(false);
        }
        let geometry = scene.geometry(self.id).context("missing layout geometry")?;
        let start = commands.len();
        let size = geometry.metrics.size;
        let local_clips;
        let (clips, frame_offset) = match frame_clips {
            Some(frame) => frame,
            None => {
                local_clips = self.overflow_clip.resolve(
                    None,
                    ClipBox {
                        origin: Origin::default(),
                        viewport: self.scroll_axes.viewport(size),
                        size,
                        border: self.border_widths(),
                        radii: self.corner_radii,
                        corner_curve: self.corner_curve,
                    },
                )?;
                (&local_clips, Origin::default())
            }
        };
        let mut cx = PaintContext {
            #[cfg(any(feature = "gif", feature = "webp", feature = "svg-raster"))]
            image_owner: (instance, self.id),
            clip: clips.content.clone(),
            frame_offset,
            units: instance.units,
            origin: Origin::default(),
            size,
            text_color: &self.text_color,
            corner_radii: self.corner_radii,
            corner_curve: self.corner_curve,
            commands,
            image_run_end: 0,
            next_frame: false,
            state,
            reads: &instance.paint_reads,
            mouse_position: instance.mouse_position,
            engine: &instance.engine,
        };
        let mode = match self.paint_mode {
            RefreshPolicy::Fixed(mode) => mode,
            RefreshPolicy::Bound(source) => *cx.read(source)?,
        };
        cx.next_frame = mode == RefreshMode::Continuous;
        if self.backdrop_blur > px(0.) {
            cx.commands.push(Draw::BackdropBlur {
                clip: clips.inherited.clone(),
                origin: Origin::default(),
                size,
                radius: self.backdrop_blur,
                corner_radii: self.corner_radii.fit_to(size),
                corner_curve: self.corner_curve,
            });
        }
        if let Some(shadows) = &self.shadows {
            shadows.record(
                false,
                self.corner_radii,
                self.corner_curve,
                size,
                &clips.inherited,
                cx.commands,
            );
        }
        if let Some(paint) = &self.background {
            let mut fill = if let Some(color) = &paint.color {
                Fill::Solid(color.paint(&cx, frame_clips.is_some())?)
            } else {
                paint.source.sample(&cx)?
            };
            if let Fill::Image(image) = &mut fill {
                image.placement = paint.placement;
            }
            if let Fill::CustomImage(image) = &mut fill {
                image.placement = paint.placement;
            }
            #[cfg(feature = "image")]
            if let Fill::ImageFile(file) = &mut fill {
                file.placement = paint.placement;
            }
            cx.commands.push(Draw::Fill {
                clip: clips.inherited.clone(),
                origin: Origin::default(),
                size,
                fill,
                corner_radii: self.corner_radii.fit_to(size),
                corner_curve: self.corner_curve,
            });
        }
        if let Some(shadows) = &self.shadows {
            shadows.record(
                true,
                self.corner_radii,
                self.corner_curve,
                size,
                &clips.inherited,
                cx.commands,
            );
        }
        if let Some(paint) = &self.border
            && paint.visible_fills().iter().any(Option::is_some)
        {
            cx.commands.push(Draw::Border {
                clip: clips.inherited.clone(),
                origin: Origin::default(),
                size,
                paint: Rc::clone(paint),
            });
        }
        if let Some(indicator) = self
            .handlers
            .as_deref()
            .and_then(|h| h.focus_indicator.as_ref())
            && indicator.visible
        {
            if let Err(error) = (indicator.paint)(&mut cx) {
                commands.truncate(start);
                return Err(error);
            }
            // A painter can customize its own bounds without changing the content pass.
            cx.size = size;
        }
        if let Some(record) = &self.record
            && let Err(error) = record(scene, self.id, &mut cx)
        {
            commands.truncate(start);
            return Err(error);
        }
        if let Some(outline) = &self.outline
            && let Some(draw) = outline.draw(size, &clips.inherited)?
        {
            cx.commands.push(draw);
        }
        Ok(cx.next_frame)
    }
}

type FrameCallback = Box<dyn FnMut(std::time::Duration, &mut Context<'_>) -> Result<()>>;

enum FrameTiming {
    Window,
    While(crate::style::Property<bool>),
    Active(Rc<ActiveFrames>),
}

struct ActiveFrames {
    enabled: crate::style::Property<bool>,
    last: Cell<Option<std::time::Duration>>,
    reset: Box<dyn Fn()>,
}

impl ActiveFrames {
    fn reset(&self) {
        self.last.set(None);
        (self.reset)();
    }
}

pub(super) struct FrameHandler {
    timing: FrameTiming,
    pub callback: FrameCallback,
}

impl FrameHandler {
    pub fn is_enabled(&self, state: &Runtime<()>, focused: bool) -> Result<bool> {
        match &self.timing {
            FrameTiming::Window => Ok(true),
            FrameTiming::While(enabled) => enabled.read(state),
            FrameTiming::Active(active) => {
                let enabled = focused && active.enabled.read(state)?;
                if !enabled {
                    active.last.set(None);
                }
                Ok(enabled)
            }
        }
    }

    pub fn suspend(&self) -> bool {
        if let FrameTiming::Active(active) = &self.timing {
            active.reset();
            return true;
        }
        false
    }

    fn watch(&self) -> Option<Watch> {
        match &self.timing {
            FrameTiming::While(enabled) => {
                let source = enabled.source_id()?;
                Some(Box::new(move |cx, target, _, _, _| {
                    // Wake an idle host. Frame scheduling reads the live gate directly.
                    cx.state.observe(source, target, || {})?;
                    Ok(())
                }))
            }
            FrameTiming::Active(active) if active.enabled.source_id().is_some() => {
                let active = active.clone();
                Some(Box::new(move |cx, target, _, _, _| {
                    active
                        .enabled
                        .clone()
                        .observe_value(cx.state, target, move |running| {
                            if !running {
                                active.reset();
                            }
                        })
                }))
            }
            _ => None,
        }
    }
}

pub(super) struct Installation {
    pub scroll_handle: Option<crate::ScrollHandle>,
    pub on_frame: Option<FrameHandler>,
    pub debug_name: Option<SharedString>,
    #[cfg(debug_assertions)]
    pub call_site: Option<&'static std::panic::Location<'static>>,
    pub inspector: Option<crate::inspect::InspectorBinding>,
    pub node: MountedNode,
    pub children: Vec<Child>,
    pub watches: Vec<Watch>,
}

pub(super) struct PaintSubscription {
    color: Option<Rc<BoundColor>>,
    repaints: Repaints,
    node: NodeId,
}

impl PaintSubscription {
    pub(super) fn observe(
        state: &mut Runtime<()>,
        source: SignalId,
        target: NodeId,
        node: &MountedNode,
        repaints: &Repaints,
    ) -> Result<crate::state::BindingId> {
        let subscription = Self {
            repaints: repaints.clone(),
            node: node.id,
            color: node.bound_color().cloned(),
        };
        Ok(state.observe(source, target, move || subscription.invalidate())?)
    }

    fn invalidate(&self) {
        if let Some(color) = &self.color {
            color.value.set(ColorValue::Dirty);
        }
        self.repaints.borrow_mut().invalidate(self.node);
    }
}

impl Drop for PaintSubscription {
    fn drop(&mut self) {
        if let Some(color) = &self.color {
            color.value.set(ColorValue::Retired);
        }
        // A retired source can no longer invalidate commands through its binding.
        self.repaints.borrow_mut().commands.remove(&self.node);
    }
}

pub(super) type Watch =
    Box<dyn FnOnce(&mut Attachment<'_>, NodeId, NodeId, &[usize], Option<&Repaints>) -> Result<()>>;
type MountResources<'a> = (UnitResolver, &'a crate::assets::Resources);
type Install =
    Box<dyn FnOnce(Target<'_>, &mut Context<'_>, MountResources<'_>) -> Result<Installation>>;

enum Target<'a> {
    RootContent {
        scene: &'a mut Scene,
        host: NodeId,
    },
    Child {
        scene: &'a mut Scene,
        parent: NodeId,
        index: usize,
        inherited: InheritedText,
    },
}

/// Opaque, single-use declaration. Only the host can attach it.
pub struct AnyElement(Install);

impl AnyElement {
    pub(crate) fn with_mount_hook(self, before: impl FnOnce(&mut Context<'_>) + 'static) -> Self {
        Self(Box::new(move |target, cx, resources| {
            before(cx);
            (self.0)(target, cx, resources)
        }))
    }

    fn new<E: Element>(
        fixed_label: bool,
        make: impl FnOnce(&mut Context<'_>, MountResources<'_>) -> Result<Node<E>> + 'static,
    ) -> Self {
        Self(Box::new(move |target, cx, resources| {
            let (units, _) = resources;
            let mut node = make(cx, resources)?;
            if let Some(input_state) = node
                .handlers
                .as_deref()
                .and_then(|h| h.text_input.as_ref())
                .map(|input| input.state)
            {
                cx.read(input_state)?;
                node.watches.push(Box::new(move |cx, target, id, _, _| {
                    let updates = Rc::clone(cx.semantic_updates);
                    let view = ViewId(cx.scope);
                    cx.state.observe(input_state.id(), target, move || {
                        updates.borrow_mut().insert((view, id));
                    })?;
                    Ok(())
                }));
            }
            let semantic_hook = node
                .body
                .has_semantics()
                .then_some(collect_element_semantics::<E> as crate::semantics::ElementSemanticHook);
            let mut semantic_sources = if let Some(semantics) = node.semantics.as_deref() {
                semantics.validate_and_sources(cx.state)?
            } else {
                Vec::new()
            };
            let mut extra_semantic_sources = Vec::new();
            node.body.semantic_sources(&mut extra_semantic_sources);
            for source in extra_semantic_sources {
                if !semantic_sources.contains(&source) {
                    semantic_sources.push(source);
                }
            }
            if !semantic_sources.is_empty() {
                node.watches.push(Box::new(move |cx, target, id, _, _| {
                    for source in semantic_sources {
                        let updates = Rc::clone(cx.semantic_updates);
                        let view = ViewId(cx.scope);
                        cx.state.observe(source, target, move || {
                            updates.borrow_mut().insert((view, id));
                        })?;
                    }
                    Ok(())
                }));
            }
            if let Some(watch) = node.on_frame.as_ref().and_then(FrameHandler::watch) {
                node.watches.push(watch);
            }
            let local_disabled = match node.disabled.take() {
                Some(prop) => {
                    let initial = prop.read(cx.state)?;
                    if prop.is_signal() {
                        node.watches.push(Box::new(move |cx, target, id, path, _| {
                            let updates = Rc::clone(cx.disabled_updates);
                            let view = ViewId(cx.scope);
                            let path: Rc<[usize]> = path.into();
                            prop.observe_value(cx.state, target, move |disabled| {
                                updates
                                    .borrow_mut()
                                    .entry(view)
                                    .or_default()
                                    .insert(Rc::clone(&path), (id, disabled));
                            })
                        }));
                    }
                    initial
                }
                None => false,
            };
            let custom_back_inert = node.back_inert.take();
            let separate_back_policy = custom_back_inert.is_some();
            let local_inert = match node.inert.take() {
                Some(prop) => {
                    let initial = prop.read(cx.state)?;
                    if prop.is_signal() {
                        node.watches.push(Box::new(move |cx, target, id, path, _| {
                            let updates = Rc::clone(cx.inert_updates);
                            let view = ViewId(cx.scope);
                            let path: Rc<[usize]> = path.into();
                            prop.observe_value(cx.state, target, move |inert| {
                                let mut map = updates.borrow_mut();
                                let entry = map
                                    .entry(view)
                                    .or_default()
                                    .entry(Rc::clone(&path))
                                    .or_insert((id, crate::InertDelta::default()));
                                entry.0 = id;
                                entry.1.inert = Some(inert);
                                if !separate_back_policy {
                                    entry.1.back_inert = Some(inert);
                                }
                            })
                        }));
                    }
                    initial
                }
                None => false,
            };
            let local_back_inert = match custom_back_inert {
                Some(prop) => {
                    let initial = prop.read(cx.state)?;
                    if prop.is_signal() {
                        node.watches.push(Box::new(move |cx, target, id, path, _| {
                            let updates = Rc::clone(cx.inert_updates);
                            let view = ViewId(cx.scope);
                            let path: Rc<[usize]> = path.into();
                            prop.observe_value(cx.state, target, move |back_inert| {
                                let mut map = updates.borrow_mut();
                                let entry = map
                                    .entry(view)
                                    .or_default()
                                    .entry(Rc::clone(&path))
                                    .or_insert((id, crate::InertDelta::default()));
                                entry.0 = id;
                                entry.1.back_inert = Some(back_inert);
                            })
                        }));
                    }
                    initial
                }
                None => local_inert,
            };
            let focus_trap = match node.focus_trap.take() {
                Some(prop) => {
                    let initial = prop.read(cx.state)?;
                    if prop.is_signal() {
                        node.watches.push(Box::new(move |cx, target, id, _, _| {
                            let updates = Rc::clone(cx.focus_trap_updates);
                            let view = ViewId(cx.scope);
                            prop.observe_value(cx.state, target, move |enabled| {
                                updates.borrow_mut().insert((view, id), enabled);
                            })
                        }));
                    }
                    initial
                }
                None => false,
            };
            let inherited = match &target {
                Target::RootContent { .. } => &InheritedText::default(),
                Target::Child { inherited, .. } => inherited,
            };
            let mounted = style_binding::prepare(&mut node, inherited, cx, units)?;
            let style = &mounted.style;
            let item = style_binding::item_style::<E>(style, mounted.scroll_axes.gutter, units)?;
            node.body.prepare_content(style)?;
            let body = StyledBody::new(node.body, style, units, mounted.scroll_axes.gutter)?;
            let mut item_sizing = body.bounds.item_sizing(style, units, false)?;
            if let Some(handlers) = node.handlers.as_mut() {
                if let Some(fling) = handlers.touch_fling.as_ref() {
                    fling.validate(cx.state)?;
                }
                handlers.padding = body.bounds.content_insets();
            }
            let id = match target {
                Target::RootContent { scene, host } => {
                    if let Some(sizing) = &mut item_sizing {
                        sizing.position = crate::layout::Positioning::Flow;
                    }
                    let content_visible = !item.display_none;
                    scene.edit_layout::<crate::overlay::ViewportHost>(host, |viewport| {
                        viewport.content_visible = content_visible;
                    })?;
                    scene.mount_entry(host, Some(0), body, item, item_sizing)?
                }
                Target::Child {
                    scene,
                    parent,
                    index,
                    ..
                } => scene.mount_entry(parent, Some(index), body, item, item_sizing)?,
            };
            Ok(Installation {
                scroll_handle: node.scroll_handle,
                on_frame: node.on_frame,
                debug_name: node.debug_name,
                #[cfg(debug_assertions)]
                call_site: node.call_site,
                inspector: node.inspector,
                node: MountedNode::new(
                    id,
                    node.layer_pair_role,
                    node.snapshot_host,
                    node.handlers,
                    node.focusable,
                    node.selection_scope,
                    node.auto_focus,
                    local_disabled,
                    local_inert,
                    local_back_inert,
                    focus_trap,
                    node.restore_focus,
                    node.semantics,
                    semantic_hook,
                    mounted,
                    fixed_label,
                    node.paint_mode,
                    node.record,
                    node.inspector_ignored,
                ),
                children: node.children.0,
                watches: node.watches,
            })
        }))
    }

    pub(super) fn attach_root(
        self,
        scene: &mut Scene,
        host: NodeId,
        cx: &mut Context<'_>,
        resources: MountResources<'_>,
    ) -> Result<Installation> {
        (self.0)(Target::RootContent { scene, host }, cx, resources)
    }

    pub(super) fn attach(
        self,
        scene: &mut Scene,
        parent: NodeId,
        index: usize,
        inherited: InheritedText,
        resources: MountResources<'_>,
        cx: &mut Context<'_>,
    ) -> Result<Installation> {
        (self.0)(
            Target::Child {
                scene,
                parent,
                index,
                inherited,
            },
            cx,
            resources,
        )
    }
}

impl IntoElement for AnyElement {
    fn into_element(self) -> Self {
        self
    }
}

pub(super) type Factory = Box<dyn Fn() -> AnyElement>;
pub(super) type MatchEvaluator = Box<dyn FnMut(&Runtime<()>, bool) -> Result<MatchStep>>;

pub(super) enum MatchStep {
    Unchanged,
    Unmount,
    Replace(AnyElement),
}

pub(super) struct MatchBranch {
    pub(super) source: Option<SignalId>,
    pub(super) eval: MatchEvaluator,
}

/// Reactive or fixed value source accepted by [`ParentElement::child_match`] and
/// [`ParentElement::child_when_some`].
pub struct ChildSource<T>(ChildSourceKind<T>);

enum ChildSourceKind<T> {
    Signal(Signal<T>),
    Property(crate::style::Property<T>),
}

impl<T: 'static> From<Signal<T>> for ChildSource<T> {
    fn from(signal: Signal<T>) -> Self {
        Self(ChildSourceKind::Signal(signal))
    }
}

impl<T: 'static> From<crate::style::Property<T>> for ChildSource<T> {
    fn from(property: crate::style::Property<T>) -> Self {
        Self(ChildSourceKind::Property(property))
    }
}

impl<T: Clone + PartialEq + 'static> ChildSource<T> {
    fn into_match_branch<E: IntoElement>(
        self,
        make: impl Fn(&T) -> Option<E> + 'static,
    ) -> MatchBranch {
        let source = match &self.0 {
            ChildSourceKind::Signal(signal) => Some(signal.id()),
            ChildSourceKind::Property(property) => property.source_id(),
        };
        let mut mounted_key: Option<T> = None;
        let mut mounted_some = false;
        let eval = Box::new(
            move |state: &Runtime<()>, is_mounted: bool| -> Result<MatchStep> {
                match &self.0 {
                    ChildSourceKind::Signal(signal) => {
                        let current = state.read(*signal)?;
                        if mounted_key.as_ref() == Some(current) && mounted_some == is_mounted {
                            return Ok(MatchStep::Unchanged);
                        }
                        let next = make(current).map(IntoElement::into_element);
                        mounted_key = Some(current.clone());
                        mounted_some = next.is_some();
                        Ok(match next {
                            Some(element) => MatchStep::Replace(element),
                            None if is_mounted => MatchStep::Unmount,
                            None => MatchStep::Unchanged,
                        })
                    }
                    ChildSourceKind::Property(property) => {
                        let current = property.read(state)?;
                        if mounted_key.as_ref() == Some(&current) && mounted_some == is_mounted {
                            return Ok(MatchStep::Unchanged);
                        }
                        let next = make(&current).map(IntoElement::into_element);
                        mounted_key = Some(current);
                        mounted_some = next.is_some();
                        Ok(match next {
                            Some(element) => MatchStep::Replace(element),
                            None if is_mounted => MatchStep::Unmount,
                            None => MatchStep::Unchanged,
                        })
                    }
                }
            },
        );
        MatchBranch { source, eval }
    }
}

pub(super) enum Child {
    List(crate::uniform_list::UpdateList),
    Fixed(AnyElement),
    When(crate::style::Property<bool>, Factory),
    Match(MatchBranch),
    Overlay(crate::overlay::Overlay),
}

/// Ordered child declarations owned by a component until it places them in a container.
#[derive(Default)]
pub struct Children(pub(super) Vec<Child>);

impl<I: IntoIterator<Item: IntoElement>> From<I> for Children {
    fn from(elements: I) -> Self {
        Self(
            elements
                .into_iter()
                .map(|element| Child::Fixed(element.into_element()))
                .collect(),
        )
    }
}

/// A builder that accepts child declarations in order.
pub trait ParentElement: Sized {
    /// Returns the slot that receives this component's children.
    fn children_mut(&mut self) -> &mut Children;

    /// Appends a fixed child.
    fn child(mut self, child: impl IntoElement) -> Self {
        self.children_mut()
            .0
            .push(Child::Fixed(child.into_element()));
        self
    }

    /// Appends elements from an iterator or a component's child slot in declaration order.
    fn children(mut self, children: impl Into<Children>) -> Self {
        let children = children.into();
        let slot = self.children_mut();
        if slot.0.is_empty() {
            *slot = children;
        } else {
            slot.0.extend(children.0);
        }
        self
    }

    /// Mounts a fresh child each time `open` becomes true.
    fn child_when<T: IntoElement>(
        mut self,
        open: impl Into<crate::style::Property<bool>>,
        make: impl Fn() -> T + 'static,
    ) -> Self {
        self.children_mut().0.push(Child::When(
            open.into(),
            Box::new(move || make().into_element()),
        ));
        self
    }

    /// Reconciles a single child slot from a reactive value.
    ///
    /// Rebuilds only when the resolved value changes under `PartialEq`. Returning `None`
    /// unmounts the current child; retaining an equal value across flushes preserves the
    /// mounted subtree and its component state.
    fn child_match<T, E>(
        mut self,
        value: impl Into<ChildSource<T>>,
        make: impl Fn(&T) -> Option<E> + 'static,
    ) -> Self
    where
        T: Clone + PartialEq + 'static,
        E: IntoElement,
    {
        self.children_mut()
            .0
            .push(Child::Match(value.into().into_match_branch(make)));
        self
    }

    /// Mounts a child whenever `value` is `Some`, rebuilding only when the inner value changes
    /// and unmounting when it becomes `None`.
    fn child_when_some<T, E>(
        self,
        value: impl Into<ChildSource<Option<T>>>,
        make: impl Fn(&T) -> E + 'static,
    ) -> Self
    where
        T: Clone + PartialEq + 'static,
        E: IntoElement,
    {
        self.child_match(value, move |opt| opt.as_ref().map(&make))
    }

    /// Declares a viewport-level overlay portal anchored to the view above this container.
    fn overlay(mut self, overlay: crate::overlay::Overlay) -> Self {
        self.children_mut().0.push(Child::Overlay(overlay));
        self
    }
}

/// A primitive and the children, handlers and styles to attach with it.
pub struct Node<E> {
    pub(crate) layer_pair_role: LayerPairRole,
    pub(crate) snapshot_host: Option<Rc<crate::snapshot_transition::SnapshotInner>>,
    focusable: bool,
    selection_scope: bool,
    auto_focus: bool,
    disabled: Option<crate::style::Property<bool>>,
    inert: Option<crate::style::Property<bool>>,
    back_inert: Option<crate::style::Property<bool>>,
    focus_trap: Option<crate::style::Property<bool>>,
    restore_focus: bool,
    inspector_ignored: bool,
    debug_name: Option<SharedString>,
    #[cfg(debug_assertions)]
    call_site: Option<&'static std::panic::Location<'static>>,
    inspector: Option<crate::inspect::InspectorBinding>,
    pub(crate) semantics: Option<Box<crate::semantics::NodeSemantics>>,
    scroll_handle: Option<crate::ScrollHandle>,
    record: Option<Record>,
    on_frame: Option<FrameHandler>,
    paint_mode: RefreshPolicy,
    style: StyleRefinement,
    pub(super) watches: Vec<Watch>,
    body: E,
    pub(super) children: Children,
    pub(crate) handlers: Option<Box<Handlers>>,
}

/// Wraps a custom layout body in the common element builder.
#[track_caller]
pub fn element<E: Element>(body: E) -> Node<E> {
    node(body, Some(Box::new(record_content::<E>)))
}

#[track_caller]
fn node<E>(body: E, record: Option<Record>) -> Node<E> {
    Node {
        layer_pair_role: LayerPairRole::Ordinary,
        snapshot_host: None,
        focusable: false,
        selection_scope: false,
        auto_focus: false,
        disabled: None,
        inert: None,
        back_inert: None,
        focus_trap: None,
        restore_focus: false,
        inspector_ignored: false,
        debug_name: None,
        #[cfg(debug_assertions)]
        call_site: Some(std::panic::Location::caller()),
        inspector: None,
        semantics: None,
        scroll_handle: None,
        record,
        on_frame: None,
        paint_mode: RefreshMode::OnDemand.into(),
        style: StyleRefinement::default(),
        watches: Vec::new(),
        body,
        children: Children::default(),
        handlers: None,
    }
}

impl<E> Styled for Node<E> {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl<E: Element> IntoElement for Node<E> {
    fn into_element(self) -> AnyElement {
        AnyElement::new(false, move |_, _| Ok(self))
    }
}

impl<E: Element> ParentElement for Node<E> {
    fn children_mut(&mut self) -> &mut Children {
        &mut self.children
    }
}

impl<E: Element> Node<E> {
    /// Allows focus by primary press or through `Ui::focus`. Tab navigation is enabled by default.
    pub fn focusable(mut self) -> Self {
        self.focusable = true;
        self
    }

    /// Coordinates cross-node read-only text selection across descendant selectable labels.
    ///
    /// Dragging, double/triple-clicking, Shift-clicking, `Ctrl/Cmd+A`, and `Ctrl/Cmd+C`
    /// span all participating selectable labels in document order without interfering with
    /// nested interactive controls such as buttons, checkboxes, or text inputs.
    pub fn selection_scope(mut self, enabled: bool) -> Self {
        self.selection_scope = enabled;
        if enabled {
            self.focusable = true;
        }
        self
    }

    /// Focuses this element when it attaches to a view that has no current focus.
    pub fn auto_focus(mut self) -> Self {
        self.auto_focus = true;
        self.focusable()
    }

    /// Disables pointer activation, keyboard focus, and semantic actions on this subtree.
    pub fn disabled(mut self, disabled: impl Into<crate::style::Property<bool>>) -> Self {
        self.disabled = Some(disabled.into());
        self
    }

    /// Excludes this subtree from hit testing, focus, and semantics without hiding its visuals.
    pub fn inert(mut self, inert: impl Into<crate::style::Property<bool>>) -> Self {
        self.inert = Some(inert.into());
        self.back_inert = None;
        self
    }

    pub(crate) fn inert_with_back_policy(
        mut self,
        inert: impl Into<crate::style::Property<bool>>,
        back_inert: impl Into<crate::style::Property<bool>>,
    ) -> Self {
        self.inert = Some(inert.into());
        self.back_inert = Some(back_inert.into());
        self
    }

    /// Traps sequential Tab navigation within this subtree while enabled, visible, and non-inert.
    pub fn focus_trap(mut self, enabled: impl Into<crate::style::Property<bool>>) -> Self {
        self.focus_trap = Some(enabled.into());
        self
    }

    /// Captures prior focus when shown or mounted and restores it when hidden, inert, or removed.
    pub fn restore_focus(mut self, enabled: bool) -> Self {
        self.restore_focus = enabled;
        self
    }

    /// Assigns an optional developer-facing name displayed in [`crate::inspect::InspectorSnapshot`].
    pub fn debug_name(mut self, name: impl Into<SharedString>) -> Self {
        self.debug_name = Some(name.into());
        self
    }

    /// Excludes this node and its descendants from [`crate::inspect::InspectorSnapshot`] and
    /// inspector hit-test picking (used by developer-tool overlays and docked panels).
    pub fn inspector_ignored(mut self) -> Self {
        self.inspector_ignored = true;
        self
    }

    /// Attaches an in-view [`crate::inspect::InspectorBinding`] to the host view for this node's
    /// lifetime.
    pub fn attach_inspector(mut self, binding: crate::inspect::InspectorBinding) -> Self {
        self.inspector = Some(binding);
        self
    }

    /// Registers an `AnchorHandle` so anchored overlays track this element's viewport bounds.
    pub fn track_anchor(mut self, handle: crate::AnchorHandle) -> Self {
        self.handlers
            .get_or_insert_with(Default::default)
            .anchor_handle = Some(handle);
        self
    }

    /// Expands the hit-testing bounds outward per edge for touch contacts (`PointerKind::Touch`).
    pub fn touch_hit_slop(mut self, slop: crate::Edges) -> Self {
        self.handlers
            .get_or_insert_with(Default::default)
            .touch_hit_slop = slop;
        self
    }

    /// Guarantees a minimum touch hit-testing extent by symmetrically expanding smaller boxes.
    pub fn touch_min_size(mut self, min_size: crate::layout::Size) -> Self {
        self.handlers
            .get_or_insert_with(Default::default)
            .touch_min_size = Some(min_size);
        self
    }

    /// Makes this element focusable and exposes its editing state to the host while focused.
    /// The first visible label bound to the same state supplies the insertion point.
    pub fn text_input(self, state: crate::Signal<crate::text::TextInputState>) -> Self {
        self.text_input_with_purpose(state, crate::text::TextInputPurpose::Text)
    }

    /// Binds a focused editor and requests a keyboard layout for its purpose.
    pub fn text_input_with_purpose(
        self,
        state: crate::Signal<crate::text::TextInputState>,
        purpose: crate::text::TextInputPurpose,
    ) -> Self {
        self.bind_text_input(
            state,
            purpose,
            crate::text::TextInputMode::SingleLine,
            crate::style::Property::from(true),
        )
    }

    /// Binds a multiline editor and allows Enter to insert a line break.
    pub fn multiline_text_input(self, state: crate::Signal<crate::text::TextInputState>) -> Self {
        self.bind_text_input(
            state,
            crate::text::TextInputPurpose::Text,
            crate::text::TextInputMode::Multiline,
            crate::style::Property::from(true),
        )
    }

    /// Binds a password editor with IME composition disabled and surrounding text withheld.
    pub fn password_text_input(self, state: crate::Signal<crate::text::TextInputState>) -> Self {
        self.bind_text_input(
            state,
            crate::text::TextInputPurpose::Text,
            crate::text::TextInputMode::Password,
            crate::style::Property::from(false),
        )
    }

    /// Controls whether an attached text input on this element accepts IME composition.
    pub fn text_input_ime(mut self, enabled: impl Into<crate::style::Property<bool>>) -> Self {
        if let Some(handlers) = self.handlers.as_mut()
            && let Some(binding) = handlers.text_input.as_mut()
        {
            binding.ime_enabled = enabled.into();
        }
        self
    }

    fn bind_text_input(
        mut self,
        state: crate::Signal<crate::text::TextInputState>,
        purpose: crate::text::TextInputPurpose,
        mode: crate::text::TextInputMode,
        ime_enabled: crate::style::Property<bool>,
    ) -> Self {
        self.handlers
            .get_or_insert_with(Default::default)
            .text_input = Some(crate::text::TextInputBinding {
            state,
            purpose,
            mode,
            ime_enabled,
        });
        self.focusable()
    }

    /// Intercepts host [`crate::text::TextInputEvent`] edits delivered to this element's
    /// bound text input before the default [`crate::text::TextInputState`] mutation runs.
    ///
    /// Return `Ok(true)` if the callback handled the event, or `Ok(false)` to fall through
    /// to Solor's default commit, delete-surrounding, or preedit handling.
    pub fn on_text_input(
        mut self,
        callback: impl Fn(&crate::text::TextInputEvent, &mut Context<'_>) -> Result<bool> + 'static,
    ) -> Self {
        self.handlers
            .get_or_insert_with(Default::default)
            .text_input_handler = Some(Box::new(callback));
        self
    }

    /// Offers a software keyboard action for this text input and handles its activation.
    pub fn on_text_input_action(
        mut self,
        action: crate::text::TextInputAction,
        callback: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.handlers
            .get_or_insert_with(Default::default)
            .text_input_action = Some(crate::text::TextInputActionHandler {
            action,
            callback: Box::new(callback),
        });
        self
    }

    /// Makes this element focusable and controls whether Tab and Shift+Tab can land on it.
    /// A signal is sampled on navigation. Changing it preserves the current focus.
    pub fn tab_stop(mut self, enabled: impl Into<crate::style::Property<bool>>) -> Self {
        self.handlers.get_or_insert_with(Default::default).tab_stop = Some(enabled.into());
        self.focusable()
    }

    /// Makes this element focusable and orders it within its Tab group or view.
    /// Lower indices come first. The default is zero, with ties in tree order.
    pub fn tab_index(mut self, index: impl Into<crate::style::Property<i32>>) -> Self {
        self.handlers.get_or_insert_with(Default::default).tab_index = Some(index.into());
        self.focusable()
    }

    /// Keeps this subtree together at `index` in the enclosing Tab sequence.
    /// A focusable group container uses its own Tab index inside the group.
    pub fn tab_group(mut self, index: impl Into<crate::style::Property<i32>>) -> Self {
        self.handlers.get_or_insert_with(Default::default).tab_group = Some(index.into());
        self
    }

    /// Dynamically enables or disables pointer hit-testing on this element without
    /// rebuilding the tree.
    pub fn hit_when(mut self, predicate: impl Fn() -> bool + 'static) -> Self {
        self.handlers
            .get_or_insert_with(Default::default)
            .hit_predicate = Some(Box::new(predicate));
        self
    }

    /// Makes this element focusable and paints its keyboard focus indicator over the
    /// background, before its content. The painter receives border-box coordinates.
    pub fn focus_indicator(
        mut self,
        paint: impl Fn(&mut PaintContext) -> Result<()> + 'static,
    ) -> Self {
        let handlers = self.handlers.get_or_insert_with(Default::default);
        handlers.focus_indicator = Some(FocusIndicator {
            paint: Box::new(paint),
            visible: false,
        });
        self.focusable()
    }

    /// Appends a child in declaration order.
    pub fn child(self, child: impl IntoElement) -> Self {
        ParentElement::child(self, child)
    }

    /// Appends elements from an iterator or a component's child slot in declaration order.
    pub fn children(self, children: impl Into<Children>) -> Self {
        ParentElement::children(self, children)
    }

    /// Registers a handler invoked on a direct click. Multiple calls run in registration order.
    pub fn on_click(mut self, click: impl Fn(&mut Context<'_>) -> Result<()> + 'static) -> Self {
        let slot = &mut self.handlers.get_or_insert_with(Default::default).click;
        *slot = match slot.take() {
            Some(prev) => Some(Box::new(move |cx| {
                prev(cx)?;
                click(cx)
            })),
            None => Some(Box::new(click)),
        };
        self
    }

    /// Requests successive host frame opportunities while this node is visible.
    /// The timestamp is the window’s monotonic animation time. Signal writes apply before the next layout.
    pub fn on_frame(
        mut self,
        handler: impl FnMut(std::time::Duration, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_frame = Some(FrameHandler {
            timing: FrameTiming::Window,
            callback: Box::new(handler),
        });
        self
    }

    /// Requests host frames while this node is visible and `enabled` is true.
    /// Disabling the condition skips pending callbacks and retains the handler's state.
    pub fn on_frame_when(
        mut self,
        enabled: impl Into<crate::style::Property<bool>>,
        handler: impl FnMut(std::time::Duration, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_frame = Some(FrameHandler {
            timing: FrameTiming::While(enabled.into()),
            callback: Box::new(handler),
        });
        self
    }

    /// Delivers elapsed time while visible, enabled and the window has keyboard focus.
    /// The first callback after each interruption receives zero. Moving focus between
    /// elements in the same window keeps time running.
    pub fn on_active_frame(
        self,
        enabled: impl Into<crate::style::Property<bool>>,
        handler: impl FnMut(std::time::Duration, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_active_frame_with_reset(enabled, || {}, handler)
    }

    /// Like [`Self::on_active_frame`], with a callback to discard pending input
    /// when disabled, hidden, or when the window loses or regains keyboard focus.
    /// The callback can run multiple times between frames.
    pub fn on_active_frame_with_reset(
        mut self,
        enabled: impl Into<crate::style::Property<bool>>,
        reset: impl Fn() + 'static,
        mut handler: impl FnMut(std::time::Duration, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        let active = Rc::new(ActiveFrames {
            enabled: enabled.into(),
            last: Cell::new(None),
            reset: Box::new(reset),
        });
        self.on_frame = Some(FrameHandler {
            timing: FrameTiming::Active(active.clone()),
            callback: Box::new(move |now, cx| {
                let previous = active.last.replace(Some(now)).unwrap_or(now);
                handler(now.saturating_sub(previous), cx)
            }),
        });
        self
    }

    /// Selects a fixed or signal-driven refresh mode. The default is on demand.
    pub fn refresh_mode(mut self, mode: impl Into<RefreshPolicy>) -> Self {
        self.paint_mode = mode.into();
        self
    }

    /// Mounts the generated child while its boolean condition is true.
    pub fn child_when<T: IntoElement>(
        self,
        open: impl Into<crate::style::Property<bool>>,
        make: impl Fn() -> T + 'static,
    ) -> Self {
        ParentElement::child_when(self, open, make)
    }

    /// Reconciles a single child slot from a reactive value, rebuilding only when it changes.
    pub fn child_match<T, C>(
        self,
        value: impl Into<ChildSource<T>>,
        make: impl Fn(&T) -> Option<C> + 'static,
    ) -> Self
    where
        T: Clone + PartialEq + 'static,
        C: IntoElement,
    {
        ParentElement::child_match(self, value, make)
    }

    /// Mounts a child whenever `value` is `Some`, rebuilding only when the inner value changes.
    pub fn child_when_some<T, C>(
        self,
        value: impl Into<ChildSource<Option<T>>>,
        make: impl Fn(&T) -> C + 'static,
    ) -> Self
    where
        T: Clone + PartialEq + 'static,
        C: IntoElement,
    {
        ParentElement::child_when_some(self, value, make)
    }
}

/// A fixed label or a retained label bound to application state.
pub enum TextContent {
    /// Text supplied at attachment.
    Fixed(SharedString),
    /// Text updated from the signal at flush.
    Bound(Signal<SharedString>),
    /// Text updated from a fixed or derived property at flush.
    Property(crate::style::Property<SharedString>),
    /// Text and style ranges supplied together at attachment.
    Styled(crate::text::StyledText),
    /// Text and style ranges updated together at flush.
    BoundStyled(Signal<crate::text::StyledText>),
    /// Displays the editing buffer including the current preedit.
    Input(Signal<crate::text::TextInputState>),
}

impl From<crate::text::StyledText> for TextContent {
    fn from(value: crate::text::StyledText) -> Self {
        Self::Styled(value)
    }
}

impl From<Signal<crate::text::StyledText>> for TextContent {
    fn from(value: Signal<crate::text::StyledText>) -> Self {
        Self::BoundStyled(value)
    }
}

impl From<Signal<crate::text::TextInputState>> for TextContent {
    fn from(input: Signal<crate::text::TextInputState>) -> Self {
        Self::Input(input)
    }
}

impl<T: Into<SharedString>> From<T> for TextContent {
    fn from(value: T) -> Self {
        Self::Fixed(value.into())
    }
}

impl From<Signal<SharedString>> for TextContent {
    fn from(value: Signal<SharedString>) -> Self {
        Self::Bound(value)
    }
}

impl From<crate::style::Property<SharedString>> for TextContent {
    fn from(value: crate::style::Property<SharedString>) -> Self {
        Self::Property(value)
    }
}

impl From<crate::style::Property<&'static str>> for TextContent {
    fn from(value: crate::style::Property<&'static str>) -> Self {
        Self::Property(value.into())
    }
}

impl From<crate::style::Property<String>> for TextContent {
    fn from(value: crate::style::Property<String>) -> Self {
        Self::Property(value.into())
    }
}

/// Retained text element builder returned by [`text`].
pub struct Label {
    content: TextContent,
    style: StyleRefinement,
    selectable: bool,
    selection_handle: Option<crate::text::TextSelectionHandle>,
    range_click: Option<crate::text::TextRangeClick>,
    #[cfg(debug_assertions)]
    call_site: Option<&'static std::panic::Location<'static>>,
}

impl Label {
    /// Enables or disables read-only text selection and clipboard copy on this text element.
    pub fn selectable(mut self, selectable: bool) -> Self {
        self.selectable = selectable;
        self
    }

    /// Attaches a read-only [`crate::text::TextSelectionHandle`] exposing selection snapshots
    /// and displayed range geometry. Range geometry remains available even when selection is disabled.
    pub fn selection_handle(mut self, handle: &crate::text::TextSelectionHandle) -> Self {
        self.selection_handle = Some(handle.clone());
        self
    }

    /// Registers clickable UTF-8 byte ranges within the displayed text.
    ///
    /// Hovering a registered range shows a pointing cursor; clicking without dragging invokes
    /// `handler` with the index of the clicked range.
    pub fn on_range_click(
        mut self,
        ranges: impl Into<Vec<std::ops::Range<usize>>>,
        handler: impl Fn(usize, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.range_click = Some(crate::text::TextRangeClick {
            ranges: ranges.into(),
            callback: Box::new(handler),
        });
        self
    }
}

impl Styled for Label {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

/// Declares a text leaf that uses the view's font engine.
#[track_caller]
pub fn text(content: impl Into<TextContent>) -> Label {
    Label {
        content: content.into(),
        style: StyleRefinement::default(),
        selectable: false,
        selection_handle: None,
        range_click: None,
        #[cfg(debug_assertions)]
        call_site: Some(std::panic::Location::caller()),
    }
}

macro_rules! text_elements {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl IntoElement for $ty {
                fn into_element(self) -> AnyElement {
                    text(self).into_element()
                }
            }
        )+
    };
}

text_elements!(
    &str,
    String,
    &String,
    SharedString,
    &SharedString,
    Signal<SharedString>,
    crate::text::StyledText,
    Signal<crate::text::StyledText>,
    crate::style::Property<SharedString>,
    TextContent
);

fn content_watch<T: 'static>(signal: Signal<T>, update: crate::ContentUpdate) -> Watch {
    Box::new(move |cx, target, id, _, repaints| {
        let pending = Rc::clone(cx.content_updates);
        let view = ViewId(cx.scope);
        cx.state.bind(signal, target, move |_, _| {
            pending.borrow_mut().insert((view, id), update.clone());
        })?;
        if let Some(repaints) = repaints {
            repaints.borrow_mut().invalidate(id);
        }
        Ok(())
    })
}

pub(super) fn property_content_watch(
    source: crate::state::SignalId,
    update: crate::ContentUpdate,
) -> Watch {
    Box::new(move |cx, target, id, _, repaints| {
        let pending = Rc::clone(cx.content_updates);
        let view = ViewId(cx.scope);
        cx.state.observe(source, target, move || {
            pending.borrow_mut().insert((view, id), update.clone());
        })?;
        if let Some(repaints) = repaints {
            repaints.borrow_mut().invalidate(id);
        }
        Ok(())
    })
}

impl IntoElement for Label {
    fn into_element(self) -> AnyElement {
        let has_selection_feature =
            self.selectable || self.selection_handle.is_some() || self.range_click.is_some();
        let fixed = !has_selection_feature
            && (matches!(self.content, TextContent::Fixed(_))
                || matches!(&self.content, TextContent::Property(prop) if !prop.is_signal()));
        let selectable = self.selectable;
        let selection_handle = self.selection_handle;
        let range_click = self.range_click;
        #[cfg(debug_assertions)]
        let call_site = self.call_site;
        AnyElement::new(fixed, move |cx, _| {
            let input = match &self.content {
                TextContent::Input(s) => Some(*s),
                _ => None,
            };
            let mut runs = None;
            let (initial, watch) = match self.content {
                TextContent::Fixed(value) => (value, None),
                TextContent::Styled(value) => {
                    runs = value.runs;
                    (value.text, None)
                }
                TextContent::BoundStyled(signal) => {
                    let value = cx.read(signal)?;
                    runs = value.runs.clone();
                    (
                        value.text.clone(),
                        Some(content_watch(
                            signal,
                            crate::ContentUpdate::StyledText(signal),
                        )),
                    )
                }
                TextContent::Bound(signal) => (
                    cx.read(signal)?.clone(),
                    Some(content_watch(signal, crate::ContentUpdate::Text(signal))),
                ),
                TextContent::Property(prop) => {
                    let initial = prop.read_in(cx)?;
                    let watch = prop.source_id().map(|source| {
                        property_content_watch(source, crate::ContentUpdate::PropertyText(prop))
                    });
                    (initial, watch)
                }
                TextContent::Input(signal) => (
                    SharedString::from(cx.read(signal)?.label_content().as_ref()),
                    Some(content_watch(
                        signal,
                        crate::ContentUpdate::InputText(signal),
                    )),
                ),
            };
            let initial_for_selection = initial.clone();
            let mut leaf = Text::new(cx.engine.engine(), initial, TextStyle::default(), true)?;
            leaf.runs = runs;
            if let Some(input) = input {
                leaf.bind_input(
                    input,
                    cx.read(input)?.display_runs(),
                    cx.text_cell_size().map(|cell| cell.width),
                    cx.host_draws_caret(),
                );
            } else if has_selection_feature {
                leaf.selection = Some(Box::new(crate::text::SelectableLabel::new(
                    initial_for_selection,
                    selectable,
                    selection_handle,
                    range_click,
                )));
            }
            let mut node = element(leaf);
            #[cfg(debug_assertions)]
            {
                node.call_site = call_site;
            }
            node.style = self.style;
            if selectable && input.is_none() {
                node.focusable = true;
                let has_explicit_cursor = node
                    .style
                    .appearance
                    .as_ref()
                    .and_then(|a| a.cursor.as_ref())
                    .is_some();
                if !has_explicit_cursor {
                    node = node.cursor_text();
                }
            }
            if let Some(watch) = watch {
                node.watches.push(watch);
            }
            Ok(node)
        })
    }
}

/// A general-purpose container with children, styles and event handlers.
pub type Div = Node<FlexLayout>;

impl Div {
    /// Tracks this container's overflow and connects it to a scrollbar.
    /// Enable scrolling with an overflow style such as `.overflow_y_scroll()`.
    pub fn track_scroll(mut self, handle: &crate::ScrollHandle) -> Self {
        self.scroll_handle = Some(handle.clone());
        self
    }

    /// Sets the drawing callback for this container's content box.
    /// It runs after the background and before the children. Signal reads track repaint.
    pub fn paint(mut self, draw: impl Fn(&mut PaintContext) -> Result<()> + 'static) -> Self {
        self.record = Some(Box::new(move |scene, id, cx| {
            record_content::<FlexLayout>(scene, id, cx)?;
            draw(cx)
        }));
        self
    }

    /// Mounts and reconciles a dynamic sequence of keyed children inside this container.
    ///
    /// Surviving keys retain their mounted subtrees and state across insertions,
    /// removals, and reorders. Calling this method replaces any prior keyed child
    /// sequence attached to the same container.
    pub fn keyed_children<K, E>(
        mut self,
        items: impl Into<crate::ListItems<K>>,
        build: impl Fn(K) -> E + 'static,
    ) -> Self
    where
        K: Clone + Eq + std::hash::Hash + 'static,
        E: IntoElement + 'static,
    {
        self.children.0.retain(|c| !matches!(c, Child::List(_)));
        let list_offset = self.children.0.len();
        let (watch, update) =
            crate::uniform_list::keyed_children_update(items.into(), list_offset, build);
        self.children.0.push(Child::List(update));
        self.watches.push(watch);
        self
    }
}

/// Overlays two mounted element trees and composites them with a GPU shader.
/// The pair fills its parent. Both inputs share its bounds and retain their own state.
/// See [`PaintContext::with_layer_pair`] for the shader signature and sampling rules.
pub fn layer_pair(
    shader: impl Into<LayerShader>,
    params: impl Into<crate::style::Property<[f32; 4]>>,
    first: impl IntoElement,
    second: impl IntoElement,
) -> impl IntoElement {
    let shader = shader.into();
    let params = params.into();
    paired_subtrees(first, second, false, move |cx| {
        let params = cx.read_property(&params)?;
        cx.commands.push(Draw::LayerPair {
            clip: cx.clip.clone(),
            origin: cx.origin,
            size: cx.size,
            shader: shader.clone(),
            params,
            cpu: None,
            snapshot_key: None,
            inputs: Default::default(),
        });
        Ok(())
    })
}

/// Filters a mounted subtree with a GPU pass chain or its equivalent native CPU filter.
/// The CPU callback receives the visible capture in row-major device pixels. It must
/// preserve premultiplied alpha and produce its result solely from its input and settings.
pub fn subtree_filter(
    content: impl IntoElement,
    shader: LayerShader,
    params: [f32; 4],
    cpu: impl Fn(&mut [[u8; 4]], crate::raster::DeviceSize, crate::raster::RasterScale) + 'static,
) -> impl IntoElement {
    subtree_filter_with_params(content, shader, params, move |pixels, region, _| {
        cpu(pixels, region.extent, region.scale);
    })
}

/// Filters a subtree using the same paint-time parameters on both backends.
/// The native callback receives the captured pixels and their position within the element.
pub fn subtree_filter_with_params(
    content: impl IntoElement,
    shader: LayerShader,
    params: impl Into<crate::style::Property<[f32; 4]>>,
    cpu: impl Fn(&mut [[u8; 4]], FilterRegion, [f32; 4]) + 'static,
) -> impl IntoElement {
    let params = params.into();
    let cpu = CpuSubtreeFilter(Rc::new(cpu));
    filtered_subtree(content, move |cx| {
        cx.commands.push(Draw::LayerPair {
            clip: cx.clip.clone(),
            origin: cx.origin,
            size: cx.size,
            shader: shader.clone(),
            params: cx.read_property(&params)?,
            cpu: Some(CpuLayerEffect::Filter(cpu.clone())),
            snapshot_key: None,
            inputs: Default::default(),
        });
        Ok(())
    })
}

/// Displays the content subtree through the alpha of the mask subtree.
/// Both inputs fill the same bounds. The mask is inert, and its pixels only
/// affect painting. Content retains its usual pointer hit geometry.
pub fn alpha_mask(mask: impl IntoElement, content: impl IntoElement) -> impl IntoElement {
    paired_subtrees(mask, content, true, |cx| {
        cx.commands.push(Draw::Masked {
            clip: cx.clip.clone(),
            mask: Vec::new(),
            content: Vec::new(),
        });
        Ok(())
    })
}

fn filtered_subtree(
    content: impl IntoElement,
    paint: impl Fn(&mut PaintContext) -> Result<()> + 'static,
) -> impl IntoElement {
    let mut owner = div()
        .relative()
        .w_full()
        .h_full()
        .overflow_hidden()
        .items_stretch()
        .paint(paint)
        .child(content);
    owner.layer_pair_role = LayerPairRole::Owner;
    owner
}

fn paired_subtrees(
    first: impl IntoElement,
    second: impl IntoElement,
    inert_first: bool,
    paint: impl Fn(&mut PaintContext<'_>) -> Result<()> + 'static,
) -> impl IntoElement {
    let input = || div().absolute().inset(px(0.)).items_stretch();
    let mut second = input().child(second);
    second.layer_pair_role = LayerPairRole::SecondInput;
    let mut owner = div()
        .relative()
        .w_full()
        .h_full()
        .overflow_hidden()
        .paint(paint)
        .child(input().inert(inert_first).child(first))
        .child(second);
    owner.layer_pair_role = LayerPairRole::Owner;
    owner
}

/// Creates a container that stacks children vertically by default, or horizontally when
/// [`Display::Flex`] (`.flex()`) is set without an explicit flex direction.
#[track_caller]
pub fn div() -> Div {
    node(
        FlexLayout {
            direction: FlexDirection::Column,
            justify_content: crate::style::Distribution::Start,
            align_items: Align::Start,
            gap: px(0.0),
            cross_gap: px(0.0),
            wrap: crate::style::FlexWrap::NoWrap,
        },
        None,
    )
}

use super::{AnyElement, Element, IntoElement, PaintContext, element};
use crate::{
    DisplayImage, Draw, Fill, ImageAsset, ImageFill, ImageSampling, Style, StyleRefinement, Styled,
    SvgAsset,
    bitmap::Placement,
    layout::{
        self, LayoutContext, LayoutNode, LayoutOutput, MeasureContext, Metrics, Origin, Query, Size,
    },
    length::UnitResolver,
    px,
    raster::{Clip, RasterScale},
    style::{Corners, ObjectFit},
};
use anyhow::{Context as _, Result};
use std::{borrow::Cow, rc::Rc};

/// A sequence of bitmap regions with a common texture and sampling mode.
#[derive(Debug, PartialEq)]
pub struct ImageBatch {
    image: ImageAsset,
    sampling: ImageSampling,
    snap_edges: bool,
    items: Vec<ImageItem>,
}

#[derive(Debug, PartialEq)]
struct ImageItem {
    origin: Origin,
    size: Size,
    source: [u32; 4],
}

impl ImageItem {
    fn new(origin: Origin, size: Size, image: &ImageFill) -> Self {
        let r = image.source_bounds();
        Self {
            origin,
            size,
            source: [r.left as u32, r.top as u32, r.right as u32, r.bottom as u32],
        }
    }
}

impl ImageBatch {
    /// Shared pixels for all source rectangles.
    pub fn image(&self) -> &ImageAsset {
        &self.image
    }

    /// Filter applied independently within each source rectangle.
    pub fn sampling(&self) -> ImageSampling {
        self.sampling
    }

    /// Logical destinations and source pixel bounds in paint order. Tile edges
    /// align to the device grid after translation at the target raster scale.
    pub fn instances(
        &self,
        offset: Origin,
        scale: RasterScale,
    ) -> impl ExactSizeIterator<Item = (Origin, Size, Clip)> + DoubleEndedIterator + Clone + '_
    {
        self.items.iter().map(move |item| {
            let [left, top, right, bottom] = item.source.map(i64::from);
            let origin = Origin {
                x: offset.x + item.origin.x,
                y: offset.y + item.origin.y,
            };
            let (origin, size) = if self.snap_edges {
                let snap = |v| px((scale.edge(f64::from(v)) as f64 / scale.0) as f32);
                let x = snap(origin.x);
                let y = snap(origin.y);
                let width = snap(offset.x + (item.origin.x + item.size.width)) - x;
                let height = snap(offset.y + (item.origin.y + item.size.height)) - y;
                (Origin { x, y }, Size { width, height })
            } else {
                (origin, item.size)
            };
            (
                origin,
                size,
                Clip {
                    left,
                    top,
                    right,
                    bottom,
                },
            )
        })
    }

    /// Resolves a source rectangle as a stretched fill for individual sampling.
    pub fn region(&self, source: Clip) -> Result<ImageFill> {
        let mut fill = self.image.region(source)?.with_sampling(self.sampling);
        fill.placement = Placement::centered(ObjectFit::Fill);
        Ok(fill)
    }
}

impl PaintContext<'_> {
    /// Draws a decoded bitmap or source region centered in a content-local rectangle using the given fit.
    /// The bitmap is clipped to the rectangle. Uncovered areas keep their previous pixels.
    pub fn paint_image<'a>(
        &mut self,
        offset: Origin,
        size: Size,
        image: impl Into<Cow<'a, ImageFill>>,
        fit: ObjectFit,
    ) -> Result<()> {
        let image = image.into();
        if fit == ObjectFit::Fill
            && self.clip.as_ref().is_none_or(|c| c.rounded.is_none())
            && let Some(bitmap) = image.batch_bitmap()
        {
            return self.record_bitmap(offset, size, bitmap, &image, false);
        }
        let mut image = image.into_owned();
        image.placement = Placement::centered(fit);
        self.fill_rect(offset, size, image)
    }

    /// Stretches a bitmap region between device-aligned edges so adjacent
    /// tiles share a pixel boundary even under fractional scaling.
    pub fn paint_tile(&mut self, offset: Origin, size: Size, image: &ImageFill) -> Result<()> {
        let DisplayImage::Bitmap(bitmap) = image.asset() else {
            anyhow::bail!("tiles require a bitmap");
        };
        self.record_bitmap(offset, size, bitmap, image, true)
    }

    #[inline]
    fn record_bitmap(
        &mut self,
        offset: Origin,
        size: Size,
        bitmap: &ImageAsset,
        image: &ImageFill,
        snap_edges: bool,
    ) -> Result<()> {
        crate::layout::validate_size(size)?;
        let origin = self
            .origin
            .checked_add(offset)
            .context("invalid image origin")?;
        if size.width == px(0.) || size.height == px(0.) {
            return Ok(());
        }
        // Tiles keep local edges until replay so a shared boundary receives
        // the same translation before snapping on both sides.
        let item = || ImageItem::new(if snap_edges { offset } else { origin }, size, image);
        let make_batch = |origin, items| Draw::ImageBatch {
            origin,
            clip: self.clip.clone(),
            batch: Rc::new(ImageBatch {
                image: bitmap.clone(),
                sampling: image.sampling(),
                snap_edges,
                items,
            }),
        };
        if self.image_run_end == self.commands.len()
            && let Some(last) = self.commands.last_mut()
        {
            match last {
                Draw::ImageBatch { batch, .. }
                    if batch.snap_edges == snap_edges
                        && batch.image == *bitmap
                        && batch.sampling == image.sampling() =>
                {
                    if let Some(batch) = Rc::get_mut(batch) {
                        batch.items.push(item());
                        return Ok(());
                    }
                }
                Draw::Fill {
                    origin: at,
                    size: extent,
                    fill: Fill::Image(first),
                    ..
                } if !snap_edges
                    && first.asset() == image.asset()
                    && first.sampling() == image.sampling() =>
                {
                    *last = make_batch(
                        Origin::default(),
                        vec![ImageItem::new(*at, *extent, first), item()],
                    );
                    return Ok(());
                }
                _ => {}
            }
        }
        if snap_edges {
            self.commands.push(make_batch(self.origin, vec![item()]));
        } else {
            let mut image = image.clone();
            image.placement = Placement::centered(ObjectFit::Fill);
            self.record_fill(origin, size, image.into(), Corners::default());
        }
        self.image_run_end = self.commands.len();
        Ok(())
    }
}

/// Draws a bitmap at its intrinsic size unless constrained by layout.
///
/// An unavailable or invalid local image leaves its styled box empty.
pub fn image(asset: impl Into<ImageSource>) -> impl Styled + IntoElement {
    Image {
        asset: asset.into(),
        style: StyleRefinement::default(),
    }
}

/// Bitmap content supplied directly or by a reactive source.
pub enum ImageSource {
    /// Draw the same decoded image throughout the attachment.
    Fixed(ImageAsset),
    /// Draw a selected region of a shared bitmap.
    Region(ImageFill),
    /// Render visible pixels using the application source.
    Custom(crate::CustomImage),
    /// Download an HTTP or HTTPS image when the element mounts.
    #[cfg(feature = "network")]
    Url(crate::Url),
    /// Look up a bitmap by name in the registered resource pack.
    Name(crate::SharedString),
    /// Decode these bytes at attachment.
    #[cfg(feature = "image")]
    Bytes(std::borrow::Cow<'static, [u8]>),
    /// Read intrinsic dimensions at attachment and decode when visible.
    #[cfg(feature = "image")]
    File(crate::ImageFile),
    /// Update the painted pixels and remeasure if the intrinsic dimensions change.
    Bound(crate::Signal<ImageAsset>),
    /// Follow the selected bitmap region throughout the attachment.
    BoundRegion(crate::Signal<ImageFill>),
    /// Replace the rendered snapshot when its signal changes.
    BoundCustom(crate::Signal<crate::CustomImage>),
}
crate::assets::name_inputs!(ImageSource);

#[cfg(feature = "network")]
impl From<crate::Url> for ImageSource {
    fn from(url: crate::Url) -> Self {
        Self::Url(url)
    }
}

impl From<ImageAsset> for ImageSource {
    fn from(value: ImageAsset) -> Self {
        Self::Fixed(value)
    }
}
impl From<crate::Signal<ImageAsset>> for ImageSource {
    fn from(value: crate::Signal<ImageAsset>) -> Self {
        Self::Bound(value)
    }
}

impl From<ImageFill> for ImageSource {
    fn from(region: ImageFill) -> Self {
        Self::Region(region)
    }
}

impl From<crate::Signal<ImageFill>> for ImageSource {
    fn from(signal: crate::Signal<ImageFill>) -> Self {
        Self::BoundRegion(signal)
    }
}

struct Image {
    asset: ImageSource,
    style: StyleRefinement,
}
impl Styled for Image {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}
impl IntoElement for Image {
    fn into_element(self) -> AnyElement {
        AnyElement::new(false, move |cx, (units, assets)| {
            let (image, watch) = match self.asset {
                ImageSource::Custom(image) => (ImageContent::Custom(image), None),
                ImageSource::Fixed(asset) => (ImageContent::bitmap(asset), None),
                ImageSource::Region(region) => (ImageContent::Bitmap(region), None),
                #[cfg(feature = "image")]
                ImageSource::File(file) => (ImageContent::file(file), None),
                #[cfg(feature = "image")]
                ImageSource::Bytes(bytes) => (ImageContent::bytes(&bytes), None),
                #[cfg(feature = "network")]
                ImageSource::Url(url) => {
                    return ImageBody::from_url(url, self.style, cx, (units, assets));
                }
                ImageSource::Name(name) => {
                    let image = match assets.image(&name)? {
                        #[cfg(feature = "network")]
                        crate::ImageResource::Url(url) => {
                            return ImageBody::from_url(url, self.style, cx, (units, assets))
                                .with_context(|| format!("opening image {name}"));
                        }
                        crate::ImageResource::Custom(image) => ImageContent::Custom(image),
                        #[cfg(not(feature = "image"))]
                        crate::ImageResource::Path(_) | crate::ImageResource::Bytes(_) => {
                            anyhow::bail!(
                                "opening image {name}: encoded image support is disabled"
                            );
                        }
                        #[cfg(feature = "image")]
                        crate::ImageResource::Path(path) => {
                            ImageContent::file(crate::ImageFile::new(path.into_owned()))
                        }
                        #[cfg(feature = "image")]
                        crate::ImageResource::Bytes(bytes) => ImageContent::bytes(&bytes),
                    };
                    (image, None)
                }
                ImageSource::Bound(signal) => (
                    ImageContent::bitmap(cx.read(signal)?),
                    Some(super::content_watch(
                        signal,
                        crate::ContentUpdate::Image(signal),
                    )),
                ),
                ImageSource::BoundRegion(signal) => (
                    ImageContent::Bitmap(cx.read(signal)?.clone()),
                    Some(super::content_watch(
                        signal,
                        crate::ContentUpdate::ImageRegion(signal),
                    )),
                ),
                ImageSource::BoundCustom(signal) => (
                    ImageContent::Custom(cx.read(signal)?.clone()),
                    Some(super::content_watch(
                        signal,
                        crate::ContentUpdate::CustomImage(signal),
                    )),
                ),
            };
            let mut node = ImageBody::node(image, self.style, units);
            if let Some(watch) = watch {
                node.watches.push(watch);
            }
            Ok(node)
        })
    }
}

pub(super) fn load_image_for_view<T>(result: Result<T>) -> Option<T> {
    match result {
        Ok(value) => Some(value),
        Err(error) => {
            log::warn!("{error:#}");
            None
        }
    }
}

#[derive(PartialEq)]
pub(super) enum ImageContent {
    Empty,
    Bitmap(ImageFill),
    Custom(crate::CustomImage),
    Svg(SvgAsset, bool),
    #[cfg(feature = "image")]
    File(crate::ImageFile, Size),
    #[cfg(any(feature = "gif", feature = "webp"))]
    PlaybackFile(
        crate::ImageFile,
        Size,
        std::cell::OnceCell<Option<ImageFill>>,
    ),
}
impl ImageContent {
    fn bitmap(asset: impl Into<ImageFill>) -> Self {
        Self::Bitmap(asset.into())
    }

    #[cfg(feature = "image")]
    fn file(file: crate::ImageFile) -> Self {
        let Some((dimensions, _may_animate)) = load_image_for_view(file.info()) else {
            return Self::Empty;
        };
        let size = dimensions.at_unit_scale();
        #[cfg(any(feature = "gif", feature = "webp"))]
        if _may_animate {
            return Self::PlaybackFile(file, size, Default::default());
        }
        Self::File(file, size)
    }

    #[cfg(feature = "image")]
    fn bytes(bytes: &[u8]) -> Self {
        load_image_for_view(ImageAsset::from_bytes(bytes).context("decoding image bytes"))
            .map_or(Self::Empty, Self::bitmap)
    }

    fn size(&self) -> Size {
        match self {
            Self::Empty => Size::default(),
            Self::Custom(image) => image.dimensions().at_unit_scale(),
            Self::Bitmap(image) => image.intrinsic_size(),
            Self::Svg(asset, _) => asset.size(),
            #[cfg(feature = "image")]
            Self::File(_, size) => *size,
            #[cfg(any(feature = "gif", feature = "webp"))]
            Self::PlaybackFile(_, size, _) => *size,
        }
    }
}
pub(super) struct ImageBody {
    #[cfg(any(feature = "gif", feature = "webp"))]
    started: std::cell::Cell<Option<crate::Instant>>,
    #[cfg(feature = "network")]
    remote: Option<Box<crate::bitmap::remote::Subscription>>,
    image: ImageContent,
    units: UnitResolver,
    placement: Placement,
}
impl ImageBody {
    #[cfg(any(feature = "gif", feature = "webp"))]
    fn image_visible(cx: &PaintContext) -> Result<bool> {
        let origin = cx
            .frame_offset
            .checked_add(cx.origin)
            .context("invalid image origin")?;
        let scene = &cx.image_owner.0.scene;
        let viewport = scene
            .geometry(scene.root())
            .context("missing root geometry")?
            .metrics
            .size;
        Ok(origin.x < viewport.width
            && origin.y < viewport.height
            && origin.x + cx.size.width > px(0.)
            && origin.y + cx.size.height > px(0.)
            && cx
                .clip
                .as_ref()
                .is_none_or(|clip| clip.intersects(origin, cx.size)))
    }

    fn paint_bitmap(&self, cx: &mut PaintContext, image: &ImageFill) -> Result<()> {
        let mut image = image.clone();
        #[cfg(any(feature = "gif", feature = "webp"))]
        if matches!(image.asset(), crate::DisplayImage::Bitmap(asset) if asset.is_animated()) {
            if !Self::image_visible(cx)? {
                return Ok(());
            }
            let now = crate::Instant::now();
            let start = self.started.get().unwrap_or(now);
            self.started.set(Some(start));
            if let Some(next) = image.sample_animation(now - start) {
                let (instance, id) = cx.image_owner;
                instance
                    .repaints
                    .borrow_mut()
                    .image_deadlines
                    .insert(id, start + next);
            }
        }
        image.placement = self.placement;
        cx.record_image_fill(image.into());
        Ok(())
    }

    #[cfg(feature = "network")]
    fn from_url(
        url: crate::Url,
        style: StyleRefinement,
        cx: &mut crate::Context<'_>,
        (units, assets): super::MountResources<'_>,
    ) -> Result<super::Node<Self>> {
        let subscription = assets.remote.subscribe(url, cx)?;
        let signal = subscription.signal;
        let content = cx
            .read(signal)?
            .clone()
            .map_or(ImageContent::Empty, ImageContent::bitmap);
        let mut node = Self::node(content, style, units);
        node.body.remote = Some(Box::new(subscription));
        node.watches.push(super::content_watch(
            signal,
            crate::ContentUpdate::RemoteImage(signal),
        ));
        Ok(node)
    }

    pub(super) fn node(
        image: ImageContent,
        style: StyleRefinement,
        units: UnitResolver,
    ) -> super::Node<Self> {
        let mut node = element(Self {
            #[cfg(any(feature = "gif", feature = "webp"))]
            started: Default::default(),
            #[cfg(feature = "network")]
            remote: None,
            image,
            units,
            placement: Placement::centered(ObjectFit::Contain),
        });
        node.style = style;
        node
    }
}

impl crate::Instance {
    pub(crate) fn update_image(
        &mut self,
        id: crate::NodeId,
        image: impl Into<ImageFill>,
    ) -> Result<()> {
        self.replace_image_content(id, ImageContent::bitmap(image))
    }

    pub(crate) fn update_svg(
        &mut self,
        id: crate::NodeId,
        asset: &SvgAsset,
        preserve_colors: bool,
    ) -> Result<()> {
        self.replace_image_content(id, ImageContent::Svg(asset.clone(), preserve_colors))
    }

    pub(crate) fn update_optional_svg(
        &mut self,
        id: crate::NodeId,
        asset: Option<SvgAsset>,
        preserve_colors: bool,
    ) -> Result<()> {
        let content = asset.map_or(ImageContent::Empty, |asset| {
            ImageContent::Svg(asset, preserve_colors)
        });
        self.replace_image_content(id, content)
    }

    pub(crate) fn update_custom_image(
        &mut self,
        id: crate::NodeId,
        image: &crate::CustomImage,
    ) -> Result<()> {
        self.replace_image_content(id, ImageContent::Custom(image.clone()))
    }

    fn replace_image_content(&mut self, id: crate::NodeId, image: ImageContent) -> Result<()> {
        type Body = crate::StyledBody<ImageBody>;
        let current = &self.scene.body::<Body>(id)?.content.image;
        if current == &image {
            return Ok(());
        }
        let same_size = current.size() == image.size();
        let replace = |body: &mut Body| {
            body.content.image = image;
            #[cfg(any(feature = "gif", feature = "webp"))]
            body.content.started.set(None);
        };
        if same_size {
            replace(self.scene.body_mut::<Body>(id)?);
        } else {
            self.scene.edit_layout::<Body>(id, replace)?;
        }
        if self.bodies[&id].visible {
            self.repaints.borrow_mut().invalidate(id);
        }
        Ok(())
    }
}
impl LayoutNode for ImageBody {
    fn measure(
        &mut self,
        cx: &mut MeasureContext<'_, '_>,
        query: Query,
    ) -> layout::Result<Metrics> {
        let intrinsic = self.image.size();
        if matches!(self.image, ImageContent::Empty) {
            return Ok(Metrics {
                size: Size {
                    width: query.resolve(px(0.)),
                    height: px(0.),
                },
                baseline: None,
            });
        }
        let ratio = f64::from(intrinsic.width) / f64::from(intrinsic.height);
        let preferred = cx
            .definite_content_height()
            .map_or(intrinsic.width, |height| {
                px((f64::from(height) * ratio) as f32)
            });
        let width = query.resolve(preferred);
        Ok(Metrics {
            size: Size {
                width,
                height: px((f64::from(width) / ratio) as f32),
            },
            baseline: None,
        })
    }

    fn layout(
        &mut self,
        _: &mut LayoutContext<'_, '_>,
        assigned: Size,
    ) -> layout::Result<LayoutOutput> {
        Ok(LayoutOutput {
            content: assigned,
            baseline: None,
        })
    }

    fn inspect(
        &self,
        _inline_width: Option<crate::Pixels>,
    ) -> Option<crate::inspect::LayoutInspectInfo> {
        Some(crate::inspect::LayoutInspectInfo {
            kind: crate::inspect::InspectorNodeKind::Image,
            ..Default::default()
        })
    }
}

impl Element for ImageBody {
    fn prepare_content(&mut self, style: &Style) -> Result<()> {
        self.placement = Placement::resolve(style, self.units, ObjectFit::Contain)?;
        Ok(())
    }
    fn paint(&self, cx: &mut PaintContext) -> Result<()> {
        if cx.size.width.get() == 0.0 || cx.size.height.get() == 0.0 {
            return Ok(());
        }
        match &self.image {
            ImageContent::Empty => Ok(()),
            ImageContent::Custom(image) => {
                let mut image = image.clone();
                image.placement = self.placement;
                cx.record_image_fill(image.into());
                Ok(())
            }
            ImageContent::Bitmap(image) => self.paint_bitmap(cx, image),
            #[cfg(any(feature = "gif", feature = "webp"))]
            ImageContent::PlaybackFile(file, _, decoded) => {
                if !Self::image_visible(cx)? {
                    return Ok(());
                }
                let decoded = decoded.get_or_init(|| {
                    load_image_for_view(file.decode_for_playback()).map(ImageFill::from)
                });
                match decoded {
                    Some(image) => self.paint_bitmap(cx, image),
                    None => Ok(()),
                }
            }
            #[cfg(feature = "image")]
            ImageContent::File(file, _) => {
                let mut file = file.clone();
                file.placement = self.placement;
                cx.record_image_fill(file.into());
                Ok(())
            }
            ImageContent::Svg(asset, preserve_colors) => {
                let (offset, size) = self.placement.bounds(asset.size(), cx.size)?;
                cx.with_clip(Origin::default(), cx.size, |cx| {
                    let rounded_clip = if cx.corner_radii != Corners::default() {
                        Some(std::rc::Rc::new(crate::RoundedClip {
                            origin: cx
                                .frame_offset
                                .checked_add(cx.origin)
                                .context("invalid SVG clip origin")?,
                            size: cx.size,
                            radii: cx.corner_radii(),
                            corner_curve: cx.corner_curve(),
                        }))
                    } else {
                        None
                    };
                    let tint = if *preserve_colors {
                        None
                    } else {
                        Some(cx.text_color()?)
                    };
                    cx.record_svg(offset, size, asset, tint, rounded_clip)
                })
            }
        }
    }
}

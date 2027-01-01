//! Retained vector artwork.
use super::{
    AnyElement, Draw, IntoElement, PaintContext,
    image::{ImageBody, ImageContent, load_image_for_view},
};
use crate::{
    Ink, RoundedClip, StyleRefinement, Styled,
    bitmap::Placement,
    layout::{Origin, Size},
    px,
    style::ObjectFit,
};
use anyhow::{Context as _, Result};
use std::{io::Read as _, path::PathBuf, rc::Rc, sync::Arc};

#[cfg(not(all(feature = "svg-raster", target_arch = "wasm32", target_os = "unknown")))]
pub(crate) type SvgDocument = usvg::Tree;

// The Web worker has a separate Wasm heap and needs the original document once.
#[cfg(all(feature = "svg-raster", target_arch = "wasm32", target_os = "unknown"))]
#[derive(Debug)]
pub(crate) struct SvgDocument {
    tree: Arc<usvg::Tree>,
    pub(crate) source: Box<[u8]>,
}

/// A parsed SVG document shared by elements and recorded frames.
#[derive(Clone, Debug)]
pub struct SvgAsset {
    pub(crate) document: Arc<SvgDocument>,
    pub(crate) zoom_preview: bool,
}

impl SvgAsset {
    /// Reads and parses a self-contained SVG from a local file.
    pub fn from_path(path: impl AsRef<std::path::Path>) -> Result<Self> {
        let path = path.as_ref();
        let (mut file, _) = crate::assets::open_image_file(path)
            .with_context(|| format!("opening SVG {}", path.display()))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)
            .with_context(|| format!("reading SVG {}", path.display()))?;
        Self::from_bytes(&bytes).with_context(|| format!("parsing SVG from {}", path.display()))
    }

    /// Parses self-contained SVG bytes. External resources are not loaded.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let tree = Self::parse(bytes)?;
        #[cfg(all(feature = "svg-raster", target_arch = "wasm32", target_os = "unknown"))]
        let tree = SvgDocument {
            tree: Arc::new(tree),
            source: bytes.into(),
        };
        Ok(Self::from_document(Arc::new(tree)))
    }

    pub(crate) fn parse(bytes: &[u8]) -> Result<usvg::Tree> {
        let mut options = usvg::Options::default();
        options.image_href_resolver.resolve_string = Box::new(|_, _| None);
        usvg::Tree::from_data(bytes, &options).context("invalid SVG asset")
    }

    pub(crate) fn from_document(document: Arc<SvgDocument>) -> Self {
        Self {
            document,
            zoom_preview: false,
        }
    }

    /// Allows direct GPU paths or lower-resolution raster reuse during interactive zoom.
    /// Disable this at gesture end. With a task waker and a background worker,
    /// the window keeps the preview visible until the exact crop is ready.
    /// Explicit `rasterize` calls always use the requested dimensions.
    pub fn with_zoom_preview(mut self, enabled: bool) -> Self {
        self.zoom_preview = enabled;
        self
    }

    /// Shared vector tree used by rendering backends.
    pub fn tree(&self) -> &Arc<usvg::Tree> {
        #[cfg(all(feature = "svg-raster", target_arch = "wasm32", target_os = "unknown"))]
        {
            &self.document.tree
        }
        #[cfg(not(all(feature = "svg-raster", target_arch = "wasm32", target_os = "unknown")))]
        {
            &self.document
        }
    }

    /// Intrinsic viewport in logical pixels.
    pub fn size(&self) -> Size {
        let size = self.tree().size();
        Size {
            width: px(size.width()),
            height: px(size.height()),
        }
    }

    /// Rasterizes the full SVG into a premultiplied RGBA8 [`crate::ImageAsset`] at `width × height`.
    ///
    /// Note that `solor` builds `usvg` without its embedded text-shaping feature; on Web, use
    /// `solor_web::rasterize_svg` (or `solor_platform::rasterize_svg`) to render SVG `<text>`
    /// through the browser's native SVG engine.
    #[cfg(feature = "svg-raster")]
    pub fn rasterize(&self, width: u32, height: u32) -> Result<crate::ImageAsset> {
        anyhow::ensure!(
            width > 0 && height > 0,
            "SVG raster dimensions must be positive"
        );
        let bounds = crate::raster::Clip {
            left: 0,
            top: 0,
            right: i64::from(width),
            bottom: i64::from(height),
        };
        let rgba = crate::raster::svg::SvgRaster::new(self, bounds, bounds)?.rgba()?;
        crate::ImageAsset::from_premultiplied_rgba8(width, height, rgba)
    }
}

impl PartialEq for SvgAsset {
    fn eq(&self, other: &Self) -> bool {
        self.zoom_preview == other.zoom_preview && Arc::ptr_eq(&self.document, &other.document)
    }
}

impl PaintContext<'_> {
    /// Centers the SVG's silhouette in a content-local box, preserving its aspect
    /// ratio. The ink can be a solid color or a gradient.
    pub fn paint_svg(
        &mut self,
        offset: Origin,
        size: Size,
        asset: &SvgAsset,
        ink: impl Into<Ink>,
    ) -> Result<()> {
        self.paint_contained_svg(offset, size, asset, Some(ink.into()))
    }

    /// Centers the SVG in a content-local box, preserving its aspect ratio and source colors.
    pub fn paint_color_svg(&mut self, offset: Origin, size: Size, asset: &SvgAsset) -> Result<()> {
        self.paint_contained_svg(offset, size, asset, None)
    }

    fn paint_contained_svg(
        &mut self,
        offset: Origin,
        size: Size,
        asset: &SvgAsset,
        tint: Option<Ink>,
    ) -> Result<()> {
        let (inset, fitted) = Placement::centered(ObjectFit::Contain).bounds(asset.size(), size)?;
        let position = offset.checked_add(inset).context("invalid SVG position")?;
        self.record_svg(position, fitted, asset, tint, None)
    }

    pub(super) fn record_svg(
        &mut self,
        offset: Origin,
        size: Size,
        asset: &SvgAsset,
        tint: Option<Ink>,
        rounded_clip: Option<Rc<RoundedClip>>,
    ) -> Result<()> {
        let origin = self
            .origin
            .checked_add(offset)
            .context("invalid SVG position")?;
        if size.width > px(0.) && size.height > px(0.) {
            #[cfg(feature = "svg-raster")]
            if asset.zoom_preview {
                self.image_owner
                    .0
                    .repaints
                    .borrow_mut()
                    .painted_zoom_preview = true;
            }
            self.commands.push(Draw::Svg {
                origin,
                size,
                clip: self.clip.clone(),
                rounded_clip,
                asset: asset.clone(),
                tint,
            });
        }
        Ok(())
    }
}

/// Vector artwork supplied by a parsed asset, signal, resource name, bytes or file.
#[derive(Clone)]
pub enum SvgSource {
    /// Reuse this parsed SVG.
    Asset(SvgAsset),
    /// Follow the current parsed artwork throughout the attachment.
    Bound(crate::Signal<SvgAsset>),
    /// Look up a registered SVG by name.
    Name(crate::SharedString),
    /// Follow a reactive registered SVG resource name throughout the attachment.
    BoundName(crate::style::Property<crate::SharedString>),
    /// Parse encoded SVG content at attachment.
    Bytes(std::borrow::Cow<'static, [u8]>),
    /// Read this local file when the element is attached.
    Path(PathBuf),
}

impl From<SvgAsset> for SvgSource {
    fn from(asset: SvgAsset) -> Self {
        Self::Asset(asset)
    }
}

impl From<crate::EmbeddedSvg> for SvgSource {
    fn from(asset: crate::EmbeddedSvg) -> Self {
        Self::Bytes(std::borrow::Cow::Borrowed(asset.bytes()))
    }
}

impl From<crate::Signal<SvgAsset>> for SvgSource {
    fn from(signal: crate::Signal<SvgAsset>) -> Self {
        Self::Bound(signal)
    }
}

impl From<crate::style::Property<crate::SharedString>> for SvgSource {
    fn from(name: crate::style::Property<crate::SharedString>) -> Self {
        Self::BoundName(name)
    }
}

impl From<crate::style::Property<&'static str>> for SvgSource {
    fn from(name: crate::style::Property<&'static str>) -> Self {
        Self::BoundName(name.into())
    }
}

impl From<crate::style::Property<String>> for SvgSource {
    fn from(name: crate::style::Property<String>) -> Self {
        Self::BoundName(name.into())
    }
}

impl From<crate::Signal<crate::SharedString>> for SvgSource {
    fn from(name: crate::Signal<crate::SharedString>) -> Self {
        Self::BoundName(name.into())
    }
}

impl From<crate::Signal<&'static str>> for SvgSource {
    fn from(name: crate::Signal<&'static str>) -> Self {
        Self::BoundName(name.into())
    }
}

impl From<crate::Signal<String>> for SvgSource {
    fn from(name: crate::Signal<String>) -> Self {
        Self::BoundName(name.into())
    }
}

pub(crate) fn resolve_dynamic_svg_name(
    assets: &crate::assets::Resources,
    name: &crate::SharedString,
) -> Option<SvgAsset> {
    if name.is_empty() {
        None
    } else {
        load_image_for_view(assets.svg(name))
    }
}

crate::assets::name_inputs!(SvgSource);
crate::assets::source_inputs!(SvgSource, Self::Path);

/// A styled SVG leaf.
pub struct Svg {
    asset: SvgSource,
    style: StyleRefinement,
    preserve_colors: bool,
}

/// Draws the asset's silhouette in the inherited foreground color.
///
/// An unavailable or invalid local file leaves its styled box empty.
pub fn svg(asset: impl Into<SvgSource>) -> Svg {
    Svg {
        asset: asset.into(),
        style: StyleRefinement::default(),
        preserve_colors: false,
    }
}

impl Svg {
    /// Uses the fills, strokes and gradients from the SVG document.
    pub fn preserve_colors(mut self) -> Self {
        self.preserve_colors = true;
        self
    }
}

impl Styled for Svg {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl IntoElement for Svg {
    fn into_element(self) -> AnyElement {
        AnyElement::new(false, move |cx, (units, assets)| {
            let mut watch = None;
            let asset = match self.asset {
                SvgSource::Asset(asset) => Some(asset),
                SvgSource::Bound(signal) => {
                    watch = Some(super::content_watch(
                        signal,
                        crate::ContentUpdate::Svg(signal, self.preserve_colors),
                    ));
                    Some(cx.read(signal)?.clone())
                }
                SvgSource::Name(name) => Some(assets.svg(&name)?),
                SvgSource::BoundName(name) => {
                    let initial = name.read_in(cx)?;
                    if let Some(source) = name.source_id() {
                        watch = Some(super::property_content_watch(
                            source,
                            crate::ContentUpdate::SvgName(name, self.preserve_colors),
                        ));
                    }
                    resolve_dynamic_svg_name(assets, &initial)
                }
                SvgSource::Bytes(std::borrow::Cow::Borrowed(bytes)) => {
                    load_image_for_view(assets.embedded_svg(bytes))
                }
                SvgSource::Bytes(std::borrow::Cow::Owned(bytes)) => {
                    load_image_for_view(SvgAsset::from_bytes(&bytes))
                }
                SvgSource::Path(path) => load_image_for_view(SvgAsset::from_path(path)),
            };
            let content = asset.map_or(ImageContent::Empty, |asset| {
                ImageContent::Svg(asset, self.preserve_colors)
            });
            let mut node = ImageBody::node(content, self.style, units);
            if let Some(watch) = watch {
                node.watches.push(watch);
            }
            Ok(node)
        })
    }
}

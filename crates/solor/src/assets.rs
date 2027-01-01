//! Named resources supplied by applications and reusable component libraries.
use crate::{SharedString, SvgAsset, Ui, element::svg::SvgDocument};
use anyhow::{Context as _, Result, ensure};
use std::{
    borrow::Cow,
    cell::{OnceCell, RefCell},
    collections::HashMap,
    fs::{File, Metadata},
    path::Path,
    rc::Rc,
    sync::{Arc, Weak},
};

pub(crate) fn open_image_file(path: &Path) -> Result<(File, Metadata)> {
    ensure!(path.is_absolute(), "expected an absolute image path");
    Ok(solor_io::open_regular_file(path)?)
}

/// A self-contained SVG embedded in the program. Creating the handle does not parse it.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct EmbeddedSvg {
    name: &'static str,
    bytes: &'static [u8],
}

impl EmbeddedSvg {
    /// Gives the embedded data a logical name, independent of its filesystem location.
    pub const fn new(name: &'static str, bytes: &'static [u8]) -> Self {
        Self { name, bytes }
    }

    /// The name assigned by the icon library or application.
    pub const fn name(self) -> &'static str {
        self.name
    }

    /// The original encoded SVG, suitable for a custom renderer or resource pack.
    pub const fn bytes(self) -> &'static [u8] {
        self.bytes
    }
}

impl std::fmt::Debug for EmbeddedSvg {
    fn fmt(&self, fmt: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        fmt.debug_tuple("EmbeddedSvg").field(&self.name).finish()
    }
}

/// A named bitmap returned by a resource pack.
pub enum ImageResource<'a> {
    /// An absolute filesystem path. Pixels are decoded on visible paint.
    Path(Cow<'a, Path>),
    /// Encoded bitmap data borrowed from the pack or produced for this lookup.
    Bytes(Cow<'a, [u8]>),
    /// An HTTP or HTTPS image fetched when the element mounts.
    #[cfg(feature = "network")]
    Url(crate::Url),
    /// Application-owned image snapshot rendered by visible region.
    Custom(crate::CustomImage),
}

/// Supplies SVG and bitmap resources by name. Return `Ok(None)` for a missing name.
/// Tuples search their members from left to right, stopping on a match or an error.
pub trait AssetSource {
    /// Looks up the encoded bytes of a self-contained SVG.
    fn svg(&self, _name: &str) -> Result<Option<Cow<'_, [u8]>>> {
        Ok(None)
    }

    /// Looks up a named bitmap.
    fn image(&self, _name: &str) -> Result<Option<ImageResource<'_>>> {
        Ok(None)
    }
}

macro_rules! compose {
    ($($pack:ident $index:tt),+) => {
        impl<$($pack: AssetSource),+> AssetSource for ($($pack,)+) {
            fn svg(&self, name: &str) -> Result<Option<Cow<'_, [u8]>>> {
                $(if let Some(value) = self.$index.svg(name)? { return Ok(Some(value)); })+
                Ok(None)
            }
            fn image(&self, name: &str) -> Result<Option<ImageResource<'_>>> {
                $(if let Some(value) = self.$index.image(name)? { return Ok(Some(value)); })+
                Ok(None)
            }
        }
    };
}
compose!(A 0, B 1);
compose!(A 0, B 1, C 2);
compose!(A 0, B 1, C 2, D 3);

/// A registered resource pack and its shared, live SVG trees. Clones share both.
#[derive(Clone, Default)]
pub struct Assets(Rc<Registry>);

#[derive(Default)]
struct Registry {
    source: Option<Box<dyn AssetSource>>,
    trees: RefCell<HashMap<SvgKey, Weak<SvgDocument>>>,
}

#[derive(PartialEq, Eq, Hash)]
enum SvgKey {
    Name(SharedString),
    Borrowed(*const u8, usize),
}

impl<T: AssetSource + 'static> From<T> for Assets {
    fn from(source: T) -> Self {
        Self(Rc::new(Registry {
            source: Some(Box::new(source)),
            trees: Default::default(),
        }))
    }
}

impl Registry {
    fn cached(&self, key: SvgKey, load: impl FnOnce() -> Result<SvgAsset>) -> Result<SvgAsset> {
        if let Some(tree) = self.trees.borrow().get(&key).and_then(Weak::upgrade) {
            return Ok(SvgAsset::from_document(tree));
        }
        let asset = load()?;
        let mut trees = self.trees.borrow_mut();
        if trees.len() == trees.capacity() {
            trees.retain(|_, t| t.strong_count() > 0);
        }
        trees.insert(key, Arc::downgrade(&asset.document));
        Ok(asset)
    }

    fn borrowed_svg(&self, bytes: &[u8]) -> Result<SvgAsset> {
        // Only static data and slices borrowed from this registry's source have stable
        // addresses. Never key the cache by the address of a temporary owned buffer.
        self.cached(SvgKey::Borrowed(bytes.as_ptr(), bytes.len()), || {
            SvgAsset::from_bytes(bytes)
        })
    }
}

#[derive(Default)]
pub(crate) struct Resources {
    pack: OnceCell<Assets>,
    #[cfg(feature = "network")]
    pub(crate) remote: crate::bitmap::remote::RemoteImages,
}

impl Resources {
    fn registry(&self) -> &Registry {
        &self.pack.get_or_init(Assets::default).0
    }

    pub(crate) fn embedded_svg(&self, bytes: &'static [u8]) -> Result<SvgAsset> {
        self.registry().borrowed_svg(bytes)
    }

    pub(crate) fn svg(&self, name: &SharedString) -> Result<SvgAsset> {
        let registry = self.registry();
        registry.cached(SvgKey::Name(name.clone()), || {
            let bytes = registry
                .source
                .as_ref()
                .with_context(|| format!("unknown SVG {name}"))?
                .svg(name)
                .with_context(|| format!("loading SVG {name}"))?
                .with_context(|| format!("unknown SVG {name}"))?;
            match bytes {
                Cow::Borrowed(bytes) => registry.borrowed_svg(bytes),
                Cow::Owned(bytes) => SvgAsset::from_bytes(&bytes),
            }
            .with_context(|| format!("parsing SVG {name}"))
        })
    }

    pub(crate) fn image(&self, name: &str) -> Result<ImageResource<'_>> {
        self.registry()
            .source
            .as_ref()
            .with_context(|| format!("unknown image {name}"))?
            .image(name)
            .with_context(|| format!("loading image {name}"))?
            .with_context(|| format!("unknown image {name}"))
    }
}

impl Ui {
    /// Registers a resource pack for this UI. Its contents are requested on first use.
    pub fn with_assets(mut self, source: impl Into<Assets>) -> Self {
        self.assets.pack = OnceCell::from(source.into());
        self
    }
}

macro_rules! name_inputs {
    ($ty:ident) => {
        impl From<&str> for $ty {
            fn from(name: &str) -> Self {
                Self::Name(name.into())
            }
        }
        impl From<String> for $ty {
            fn from(name: String) -> Self {
                Self::Name(name.into())
            }
        }
        impl From<crate::SharedString> for $ty {
            fn from(name: crate::SharedString) -> Self {
                Self::Name(name)
            }
        }
    };
}
pub(crate) use name_inputs;

macro_rules! source_inputs {
    ($ty:ident, $path:expr) => {
        impl From<std::path::PathBuf> for $ty {
            fn from(path: std::path::PathBuf) -> Self {
                ($path)(path)
            }
        }
        impl From<&std::path::Path> for $ty {
            fn from(path: &std::path::Path) -> Self {
                path.to_owned().into()
            }
        }
        impl From<Vec<u8>> for $ty {
            fn from(bytes: Vec<u8>) -> Self {
                Self::Bytes(bytes.into())
            }
        }
        impl From<std::borrow::Cow<'static, [u8]>> for $ty {
            fn from(bytes: std::borrow::Cow<'static, [u8]>) -> Self {
                Self::Bytes(bytes)
            }
        }
        impl From<&[u8]> for $ty {
            fn from(bytes: &[u8]) -> Self {
                Self::Bytes(bytes.to_vec().into())
            }
        }
        impl<const N: usize> From<&'static [u8; N]> for $ty {
            fn from(bytes: &'static [u8; N]) -> Self {
                Self::Bytes(std::borrow::Cow::Borrowed(bytes))
            }
        }
    };
}
pub(crate) use source_inputs;

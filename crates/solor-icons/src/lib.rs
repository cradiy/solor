//! Use an icon directly with `svg(lucide::SEARCH)` or a widget's `.icon(...)`.
//! Enable the `lucide` feature for Lucide artwork. Application sets can also use
//! local SVGs without enabling a collection.

use std::borrow::Cow;

pub use solor::EmbeddedSvg;

/// Lucide SVGs named after their source files, e.g. `arrow-left.svg` is `ARROW_LEFT`.
#[cfg(feature = "lucide")]
pub mod lucide {
    /// The Lucide and Feather notices for applications distributing this artwork.
    pub const LICENSE: &str = include_str!("../assets/lucide/LICENSE");

    include!(concat!(env!("OUT_DIR"), "/lucide.rs"));
}

/// Embeds an SVG relative to the source file that invokes the macro.
#[macro_export]
macro_rules! svg {
    ($path:literal) => {
        $crate::EmbeddedSvg::new($path, include_bytes!($path))
    };
}

/// An application-selected set of icons for named lookups via [`solor::Ui::with_assets`].
#[derive(Clone, Copy)]
pub struct IconSet(&'static [&'static EmbeddedSvg]);

impl IconSet {
    /// Registers the given icons under their existing [names](EmbeddedSvg::name).
    pub const fn new(icons: &'static [&'static EmbeddedSvg]) -> Self {
        Self(icons)
    }

    /// Returns the first icon matching the full name, ignoring ASCII case.
    pub fn get(&self, name: &str) -> Option<EmbeddedSvg> {
        self.0
            .iter()
            .find(|icon| icon.name().eq_ignore_ascii_case(name))
            .map(|icon| **icon)
    }
}

impl solor::AssetSource for IconSet {
    fn svg(&self, name: &str) -> anyhow::Result<Option<Cow<'_, [u8]>>> {
        Ok(self.get(name).map(|icon| Cow::Borrowed(icon.bytes())))
    }
}

/// Declares shared handles named `module/ALIAS`. Use them directly, or register
/// the module's `ASSETS` to resolve all declared names at runtime.
///
/// ```
/// # #[cfg(feature = "lucide")]
/// # mod example {
/// use solor_icons::lucide;
///
/// solor_icons::icon_set! {
///     pub mod icons {
///         SEARCH = lucide::SEARCH,
///         CLOSE = lucide::X,
///     }
/// }
///
/// # fn build() {
/// let close = solor::svg(icons::CLOSE);
/// let ui = solor::Ui::new().with_assets(icons::ASSETS);
/// let search = solor::svg("icons/search");
/// # }
/// # }
/// ```
#[macro_export]
macro_rules! icon_set {
    ($vis:vis mod $module:ident { $($name:ident = $icon:expr),+ $(,)? }) => {
        #[doc = concat!("Application icons in the `", stringify!($module), "/` namespace.")]
        $vis mod $module {
            #[allow(unused_imports)]
            use super::*;
            #[allow(unused_imports)]
            use $crate::svg;
            $(
                #[doc = concat!("The `", stringify!($name), "` icon.")]
                pub static $name: $crate::EmbeddedSvg = $crate::EmbeddedSvg::new(
                    concat!(stringify!($module), "/", stringify!($name)),
                    ($icon).bytes(),
                );
            )+

            /// Register this set to resolve the declared aliases by name.
            pub const ASSETS: $crate::IconSet = {
                const ENTRIES: &[&$crate::EmbeddedSvg] = &[$(&self::$name),+];
                $crate::IconSet::new(ENTRIES)
            };
        }
    };
}

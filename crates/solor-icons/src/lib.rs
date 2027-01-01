//! Use [`icon()`] or a widget's `.icon(...)` with a [`BuiltinIcon`] or an SVG.
//! Built-ins and their character-grid symbols require no collection features.
//! Enable `lucide`, `tabler`, `fluent`, or `material-symbols` independently.
//! Application sets can also use local SVGs without enabling a collection.
//! Names starting with a number use a leading underscore, e.g. `tabler::_2FA`.

mod builtin;
mod icon;
mod source;

use std::borrow::Cow;

pub use builtin::BuiltinIcon;
pub use icon::{Icon, icon};
pub use solor::EmbeddedSvg;
pub use source::{CustomIconBuilder, IconContext, IconSource};

/// Lucide SVGs named after their source files, e.g. `arrow-left.svg` is `ARROW_LEFT`.
#[cfg(feature = "lucide")]
pub mod lucide {
    /// The Lucide and Feather notices for applications distributing this artwork.
    pub const LICENSE: &str = include_str!("../assets/lucide/LICENSE");

    include!(concat!(env!("OUT_DIR"), "/lucide.rs"));
}

/// [Tabler](https://tabler.io/icons) outlines such as `tabler::FOLDER` and
/// filled variants such as `tabler::filled::FOLDER`. Use `outline::LICENSE` for the license glyph.
#[cfg(feature = "tabler")]
pub mod tabler {
    /// The Tabler Icons license notice.
    pub const LICENSE: &str = include_str!("../assets/tabler/LICENSE");

    include!(concat!(env!("OUT_DIR"), "/tabler.rs"));
    pub use outline::*;
}

/// [Fluent UI System Icons](https://github.com/microsoft/fluentui-system-icons).
/// `regular::SETTINGS` selects the drawing closest to 24px. Pick an exact optical
/// size with `regular::SETTINGS_16` or localized artwork with `regular::zh::TEXT_PARAGRAPH`.
/// Use `solor::svg(fluent::color::HOME).preserve_colors()` for the original palette.
#[cfg(feature = "fluent")]
pub mod fluent {
    /// The Fluent UI System Icons license notice.
    pub const LICENSE: &str = include_str!("../assets/fluent/LICENSE");

    include!(concat!(env!("OUT_DIR"), "/fluent.rs"));
}

/// [Material Symbols](https://fonts.google.com/icons) at weight 400 in
/// `outlined`, `rounded` and `sharp` styles, e.g. `rounded::HOME` and `rounded::filled::HOME`.
#[cfg(feature = "material-symbols")]
pub mod material_symbols {
    /// The Material Symbols license notice.
    pub const LICENSE: &str = include_str!("../assets/material-symbols/LICENSE");

    include!(concat!(env!("OUT_DIR"), "/material-symbols.rs"));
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
/// # #[cfg(all(feature = "lucide", feature = "tabler", feature = "fluent", feature = "material-symbols"))]
/// # mod example {
/// use solor_icons::{fluent, lucide, material_symbols, tabler};
///
/// solor_icons::icon_set! {
///     pub mod icons {
///         SEARCH = lucide::SEARCH,
///         FILES = tabler::FOLDER,
///         SETTINGS = fluent::regular::SETTINGS,
///         HOME = material_symbols::rounded::HOME,
///         HOME_ACTIVE = material_symbols::rounded::filled::HOME,
///     }
/// }
///
/// # fn build() {
/// let home = solor::svg(icons::HOME);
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

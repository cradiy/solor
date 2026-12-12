//! Material 3 Expressive theme pack, dynamic HCT color engine, foundation tokens,
//! exclusive widgets ([`LoadingIndicator`], [`FabMenu`]), and typed variant extensions.
mod color;
pub mod ext;
pub mod fab_menu;
pub mod loading_indicator;
pub mod theme;
mod tokens;

pub use color::{ColorSpec, M3ColorRoles, SchemeOptions, SchemeVariant, resolve_color_roles};
pub use ext::{M3ButtonExt, M3CardExt, M3InputExt, M3TagExt};
pub use fab_menu::{FabMenu, FabMenuItem};
pub use loading_indicator::LoadingIndicator;
pub use theme::Material3Theme;
pub use tokens::{
    DurationToken, EasingToken, Elevation, MotionScheme, ShapeScale, SpringToken, TypeRole,
    TypeStyle,
};

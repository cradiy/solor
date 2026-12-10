//! Symbolic style values, patches, state rules, gradients, materials, and recipes.

mod components;
mod computed;
mod default_sizes;
mod defaults;
mod gradient;
mod material;
mod patch;
mod shadow;
mod size;
mod state;
mod value;

pub use components::ComponentStyles;
pub use computed::{
    ComputedStyle, Declarations, Resolved, RippleMode, ShadowOverride, StyleChanges, StyleProperty,
};
pub use defaults::default_styles;
pub use gradient::{BorderMotion, GradientStop, ResolvedGradient, StyleGradient};
pub use material::{Material, MaterialMode};
pub use patch::{Part, PartName, Recipe, StateRule, StylePatch, WidgetStyled, resolve_style};
pub use shadow::{IntoStyleShadows, StyleShadow};
pub use size::ControlSize;
pub use state::{State, StateSelector};
pub use value::{ColorTransform, NumericTransform, StyleType, StyleValue, Token};

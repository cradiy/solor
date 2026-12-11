//! Symbolic style values, patches, state rules, gradients, and recipes.

mod components;
mod computed;
mod default_sizes;
mod defaults;
mod gradient;
mod patch;
mod shadow;
mod size;
mod state;
mod value;

pub use components::{CORE_RECIPE_CONTRACTS, ComponentStyles, RecipeContract};
pub use computed::{
    ComputedStyle, Declarations, FieldChrome, LabelPlacement, Resolved, RippleMode, ShadowOverride,
    StyleChanges, StyleProperty,
};
pub use defaults::default_styles;
pub use gradient::{BorderMotion, GradientStop, ResolvedGradient, StyleGradient};
pub use patch::{Part, PartName, Recipe, StateRule, StylePatch, WidgetStyled, resolve_style};
pub use shadow::{IntoStyleShadows, StyleShadow};
pub use size::ControlSize;
pub use state::{State, StateSelector};
pub use value::{ColorTransform, NumericTransform, StyleType, StyleValue, Token};

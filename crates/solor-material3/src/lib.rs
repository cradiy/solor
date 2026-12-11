//! Material 3 Expressive design pack, dynamic HCT color engine, foundation tokens,
//! exclusive widgets ([`LoadingIndicator`], [`FabMenu`]), and typed variant extensions.
mod color;
pub mod ext;
pub mod fab_menu;
pub mod loading_indicator;
mod recipes;
mod surfaces;
pub mod theme;
mod tokens;

use std::collections::{BTreeMap, BTreeSet};

use solor::{Rgba, px};
use solor_widgets::{
    ComponentStyles, DesignPack, ModeValues, RecipeContract, StyleSet, StyleValue, Theme, Token,
    TokenDefinition,
};

pub use color::{ColorSpec, M3ColorRoles, SchemeOptions, SchemeVariant, resolve_color_roles};
pub use ext::{M3ButtonExt, M3CardExt, M3InputExt, M3TagExt, Material3DesignPackExt};
pub use fab_menu::{FabMenu, FabMenuItem};
pub use loading_indicator::LoadingIndicator;
pub use theme::Material3Theme;
pub use tokens::{
    DurationToken, EasingToken, Elevation, MotionScheme, ShapeScale, SpringToken, TypeRole,
    TypeStyle,
};

/// Recipe contracts registered by [`styles`] on top of [`solor_widgets::CORE_RECIPE_CONTRACTS`].
pub const MATERIAL3_RECIPE_CONTRACTS: &[RecipeContract] = &[
    RecipeContract {
        name: "fab_menu",
        allowed_parts: &["trigger", "item"],
    },
    RecipeContract {
        name: "loading_indicator",
        allowed_parts: &[],
    },
];

/// Name of the style set holding the Material 3 tokens.
pub const STYLE_SET: &str = "material3";

/// Prefix of the Material 3 color role tokens (for example `m3_surface_container_high`).
pub const ROLE_PREFIX: &str = "m3_";

/// State layer opacities from the Material 3 interaction states.
const HOVER: f32 = 0.08;
const PRESSED: f32 = 0.10;
const DISABLED_CONTAINER: f32 = 0.12;
const DISABLED_CONTENT: f32 = 0.38;

fn role(name: &str) -> Token<Rgba> {
    Token::new(format!("{ROLE_PREFIX}{name}"))
}

fn mix(base: &str, layer: &str, weight: f32) -> StyleValue<Rgba> {
    StyleValue::from(role(base)).mix(role(layer), weight)
}

fn color(value: impl Into<StyleValue<Rgba>>) -> TokenDefinition {
    TokenDefinition::Color(ModeValues::constant(value))
}

/// Material 3 color roles in light and dark mode, plus harmonized status color groups.
pub fn color_tokens(options: &SchemeOptions) -> BTreeMap<String, TokenDefinition> {
    let light = color::roles(options, false);
    let dark = color::roles(options, true);
    light
        .colors
        .into_iter()
        .zip(dark.colors)
        .map(|((name, light), (_, dark))| {
            (
                format!("{ROLE_PREFIX}{name}"),
                TokenDefinition::Color(ModeValues::constant(light).mode("dark", dark)),
            )
        })
        .collect()
}

/// Expresses the neutral widget tokens through Material 3 roles.
///
/// Recipes written against the neutral token names render with the Material 3 scheme.
/// Hover and press fills apply the Material state layer opacities to their container.
fn neutral_aliases() -> BTreeMap<String, TokenDefinition> {
    let mut tokens = BTreeMap::new();
    let mut put = |name: &str, value: TokenDefinition| {
        tokens.insert(name.to_owned(), value);
    };

    for (name, source) in [
        ("canvas", "surface"),
        ("surface", "surface_container_low"),
        ("surface_raised", "surface_container"),
        ("muted_surface", "surface_container_high"),
        ("surface_sunken", "surface_container_highest"),
        ("surface_inverse", "inverse_surface"),
        ("surface_contrast", "surface_bright"),
        ("edge_contrast", "outline_variant"),
        ("foreground", "on_surface"),
        ("foreground_secondary", "on_surface_variant"),
        ("foreground_inverse", "inverse_on_surface"),
        ("edge", "outline_variant"),
        ("edge_strong", "outline"),
        ("divider", "outline_variant"),
        ("placeholder", "on_surface_variant"),
        ("link", "primary"),
        ("selection", "secondary_container"),
        ("on_selection", "on_secondary_container"),
        ("selection_edge", "secondary"),
        ("focus", "secondary"),
    ] {
        put(name, color(role(source)));
    }
    put(
        "fill_hover",
        color(mix("surface_container_low", "on_surface", HOVER)),
    );
    put(
        "fill_pressed",
        color(mix("surface_container_low", "on_surface", PRESSED)),
    );
    put(
        "surface_disabled",
        color(StyleValue::from(role("on_surface")).opacity(DISABLED_CONTAINER)),
    );
    put(
        "fill_disabled",
        color(StyleValue::from(role("on_surface")).opacity(DISABLED_CONTENT)),
    );
    put(
        "foreground_disabled",
        color(StyleValue::from(role("on_surface")).opacity(DISABLED_CONTENT)),
    );
    put(
        "foreground_muted",
        color(mix("on_surface_variant", "surface", 0.2)),
    );
    put("edge_subtle", color(mix("outline_variant", "surface", 0.5)));
    put("link_hover", color(mix("primary", "on_surface", HOVER)));
    put("link_pressed", color(mix("primary", "on_surface", PRESSED)));

    // Accent families: neutral name, filled role, container role.
    for (family, filled, container) in [
        ("primary", "primary", "secondary_container"),
        ("accent", "tertiary", "tertiary_container"),
        ("success", "success", "success_container"),
        ("warning", "warning", "warning_container"),
        ("error", "error", "error_container"),
        ("info", "info", "info_container"),
    ] {
        let on_filled = format!("on_{filled}");
        let on_container = format!("on_{container}");
        put(family, color(role(filled)));
        put(
            &format!("{family}_hover"),
            color(mix(filled, &on_filled, HOVER)),
        );
        put(
            &format!("{family}_pressed"),
            color(mix(filled, &on_filled, PRESSED)),
        );
        put(&format!("{family}_subtle"), color(role(container)));
        put(&format!("{family}_foreground"), color(role(&on_container)));
        put(&format!("{family}_edge"), color(role(filled)));
        put(&format!("on_{family}"), color(role(&on_filled)));
    }
    // Primary-tinted text reads as the primary role rather than its container text.
    put("primary_foreground", color(role("primary")));

    put(
        "scrim",
        color(StyleValue::from(role("scrim")).opacity(0.32)),
    );
    put(
        "shadow",
        TokenDefinition::Color(
            ModeValues::constant(StyleValue::from(role("shadow")).opacity(0.15))
                .mode("dark", StyleValue::from(role("shadow")).opacity(0.45)),
        ),
    );

    for (name, value) in [
        ("control_height", 40.0),
        ("font_body", 14.0),
        ("radius_control", 20.0),
        ("spacing_inline", 24.0),
        ("spacing_compact", 8.0),
    ] {
        put(
            name,
            TokenDefinition::Length(ModeValues::constant(px(value))),
        );
    }
    tokens
}

/// Theme with the Material 3 roles, foundation tokens, and neutral aliases in `"light"` and `"dark"` modes.
pub fn theme(options: &SchemeOptions) -> Theme {
    let mut tokens = color_tokens(options);
    tokens.extend(tokens::foundation_tokens());
    tokens.extend(neutral_aliases());
    Theme {
        modes: BTreeSet::from(["light".into(), "dark".into()]),
        style_sets: BTreeMap::from([(
            STYLE_SET.into(),
            StyleSet {
                extends: None,
                tokens,
            },
        )]),
    }
}

/// Complete component recipe registry for the Material 3 Expressive design pack.
pub fn styles() -> ComponentStyles {
    recipes::styles()
}

/// Material 3 Expressive design pack whose color scheme is generated from `options`.
pub fn design_pack(options: SchemeOptions) -> DesignPack {
    DesignPack {
        name: "material3".into(),
        theme: theme(&options),
        styles: recipes::styles(),
        style_set: STYLE_SET.into(),
    }
}

/// Convenient imports for Material 3 Expressive themes, widgets, and typed variant extensions.
pub mod prelude {
    pub use crate::{
        ColorSpec, DurationToken, EasingToken, Elevation, FabMenu, FabMenuItem, LoadingIndicator,
        M3ButtonExt, M3CardExt, M3InputExt, M3TagExt, Material3DesignPackExt, MotionScheme,
        SchemeOptions, SchemeVariant, ShapeScale, SpringToken, TypeRole, TypeStyle, design_pack,
    };
}

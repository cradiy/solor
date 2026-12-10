//! Material 3 dynamic color: HCT schemes, color roles, and harmonized status colors.
use material_colors::{
    color::Rgb,
    dynamic_color::{DynamicScheme, Platform, SpecVersion, Variant},
    hct::Hct,
    theme::{CustomColor, CustomColorGroup},
};
use solor::Rgba;

/// Strategy for deriving the tonal palettes of a scheme from its seed color.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SchemeVariant {
    /// Calm, low-chroma palettes around the seed hue (the Material default).
    #[default]
    TonalSpot,
    /// Near-grayscale palettes with a hint of the seed hue.
    Neutral,
    /// Pure grayscale.
    Monochrome,
    /// High-chroma palettes for playful, saturated interfaces.
    Vibrant,
    /// Palettes whose hues deliberately diverge from the seed.
    Expressive,
    /// Primary container matches the seed color closely.
    Fidelity,
    /// Like `Fidelity`, tuned for colors extracted from content.
    Content,
    /// Grayscale surfaces with chromatic accents.
    Rainbow,
    /// Accent hues rotated away from the seed.
    FruitSalad,
}

impl SchemeVariant {
    /// Every variant, in declaration order.
    pub const ALL: [Self; 9] = [
        Self::TonalSpot,
        Self::Neutral,
        Self::Monochrome,
        Self::Vibrant,
        Self::Expressive,
        Self::Fidelity,
        Self::Content,
        Self::Rainbow,
        Self::FruitSalad,
    ];

    fn variant(self) -> Variant {
        match self {
            Self::TonalSpot => Variant::TonalSpot,
            Self::Neutral => Variant::Neutral,
            Self::Monochrome => Variant::Monochrome,
            Self::Vibrant => Variant::Vibrant,
            Self::Expressive => Variant::Expressive,
            Self::Fidelity => Variant::Fidelity,
            Self::Content => Variant::Content,
            Self::Rainbow => Variant::Rainbow,
            Self::FruitSalad => Variant::FruitSalad,
        }
    }
}

/// Revision of the Material color specification used to resolve roles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ColorSpec {
    /// Original Material 3 (Material You) color roles.
    Spec2021,
    /// Material 3 Expressive color roles.
    #[default]
    Spec2025,
}

/// Inputs of a Material 3 color scheme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SchemeOptions {
    /// Source color from which every palette is derived. Alpha is ignored.
    pub seed: Rgba,
    /// Palette derivation strategy.
    pub variant: SchemeVariant,
    /// Contrast level from `-1.0` (reduced) through `0.0` (standard) to `1.0` (high).
    pub contrast: f32,
    /// Color specification revision.
    pub spec: ColorSpec,
}

impl Default for SchemeOptions {
    fn default() -> Self {
        Self {
            seed: Rgba::new(0x67, 0x50, 0xa4, 0xff),
            variant: SchemeVariant::default(),
            contrast: 0.0,
            spec: ColorSpec::default(),
        }
    }
}

/// Status colors that Material 3 leaves to applications, harmonized toward the seed.
pub(super) const STATUS_COLORS: [(&str, u32); 3] = [
    ("success", 0x2e7d32),
    ("warning", 0xf9a825),
    ("info", 0x0277bd),
];

/// Resolved roles of one scheme in one mode, keyed by their snake_case role name.
pub(super) struct Roles {
    pub(super) colors: Vec<(&'static str, Rgba)>,
}

macro_rules! scheme_roles {
    ($scheme:expr, [$($role:ident),* $(,)?]) => {
        vec![$((stringify!($role), rgba($scheme.$role()))),*]
    };
}

fn rgba(color: Rgb) -> Rgba {
    Rgba::new(color.red, color.green, color.blue, 0xff)
}

fn seed(options: &SchemeOptions) -> Rgb {
    Rgb::new(options.seed.red, options.seed.green, options.seed.blue)
}

/// Builds the color roles of the scheme described by `options` in light or dark mode.
pub(super) fn roles(options: &SchemeOptions, dark: bool) -> Roles {
    let spec = match options.spec {
        ColorSpec::Spec2021 => SpecVersion::Spec2021,
        ColorSpec::Spec2025 => SpecVersion::Spec2025,
    };
    let source = seed(options);
    let scheme = DynamicScheme::from_spec(
        <Hct as From<Rgb>>::from(source),
        options.variant.variant(),
        dark,
        Some(f64::from(options.contrast.clamp(-1.0, 1.0))),
        Platform::Phone,
        spec,
    );
    let mut colors = scheme_roles!(
        scheme,
        [
            primary,
            on_primary,
            primary_container,
            on_primary_container,
            inverse_primary,
            primary_fixed,
            primary_fixed_dim,
            on_primary_fixed,
            on_primary_fixed_variant,
            secondary,
            on_secondary,
            secondary_container,
            on_secondary_container,
            secondary_fixed,
            secondary_fixed_dim,
            on_secondary_fixed,
            on_secondary_fixed_variant,
            tertiary,
            on_tertiary,
            tertiary_container,
            on_tertiary_container,
            tertiary_fixed,
            tertiary_fixed_dim,
            on_tertiary_fixed,
            on_tertiary_fixed_variant,
            error,
            on_error,
            error_container,
            on_error_container,
            background,
            on_background,
            surface,
            surface_dim,
            surface_bright,
            surface_container_lowest,
            surface_container_low,
            surface_container,
            surface_container_high,
            surface_container_highest,
            on_surface,
            surface_variant,
            on_surface_variant,
            inverse_surface,
            inverse_on_surface,
            outline,
            outline_variant,
            shadow,
            scrim,
            surface_tint,
        ]
    );
    for (name, value) in STATUS_COLORS {
        let group = CustomColorGroup::new(
            source,
            CustomColor {
                value: Rgb::from_u32(value),
                blend: true,
            },
        );
        let tones = if dark { group.dark } else { group.light };
        let names: [&'static str; 4] = match name {
            "success" => [
                "success",
                "on_success",
                "success_container",
                "on_success_container",
            ],
            "warning" => [
                "warning",
                "on_warning",
                "warning_container",
                "on_warning_container",
            ],
            _ => ["info", "on_info", "info_container", "on_info_container"],
        };
        colors.extend(names.into_iter().zip([
            rgba(tones.color),
            rgba(tones.on_color),
            rgba(tones.color_container),
            rgba(tones.on_color_container),
        ]));
    }
    Roles { colors }
}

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

/// Flat, allocation-free Material 3 color roles resolved for one scheme and one brightness mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct M3ColorRoles {
    /// Primary accent fill.
    pub primary: Rgba,
    /// Foreground content on [`Self::primary`].
    pub on_primary: Rgba,
    /// Tonal primary container fill.
    pub primary_container: Rgba,
    /// Foreground content on [`Self::primary_container`].
    pub on_primary_container: Rgba,
    /// Primary accent on inverse surfaces.
    pub inverse_primary: Rgba,
    /// Fixed primary tone across light/dark modes.
    pub primary_fixed: Rgba,
    /// Dimmed fixed primary tone.
    pub primary_fixed_dim: Rgba,
    /// Foreground content on fixed primary tones.
    pub on_primary_fixed: Rgba,
    /// Secondary foreground content on fixed primary tones.
    pub on_primary_fixed_variant: Rgba,
    /// Secondary accent fill.
    pub secondary: Rgba,
    /// Foreground content on [`Self::secondary`].
    pub on_secondary: Rgba,
    /// Tonal secondary container fill (selected indicators, tonal buttons).
    pub secondary_container: Rgba,
    /// Foreground content on [`Self::secondary_container`].
    pub on_secondary_container: Rgba,
    /// Fixed secondary tone.
    pub secondary_fixed: Rgba,
    /// Dimmed fixed secondary tone.
    pub secondary_fixed_dim: Rgba,
    /// Foreground content on fixed secondary tones.
    pub on_secondary_fixed: Rgba,
    /// Secondary foreground content on fixed secondary tones.
    pub on_secondary_fixed_variant: Rgba,
    /// Tertiary accent fill.
    pub tertiary: Rgba,
    /// Foreground content on [`Self::tertiary`].
    pub on_tertiary: Rgba,
    /// Tonal tertiary container fill.
    pub tertiary_container: Rgba,
    /// Foreground content on [`Self::tertiary_container`].
    pub on_tertiary_container: Rgba,
    /// Fixed tertiary tone.
    pub tertiary_fixed: Rgba,
    /// Dimmed fixed tertiary tone.
    pub tertiary_fixed_dim: Rgba,
    /// Foreground content on fixed tertiary tones.
    pub on_tertiary_fixed: Rgba,
    /// Secondary foreground content on fixed tertiary tones.
    pub on_tertiary_fixed_variant: Rgba,
    /// Error / destructive accent fill.
    pub error: Rgba,
    /// Foreground content on [`Self::error`].
    pub on_error: Rgba,
    /// Tonal error container fill.
    pub error_container: Rgba,
    /// Foreground content on [`Self::error_container`].
    pub on_error_container: Rgba,
    /// Legacy background role.
    pub background: Rgba,
    /// Foreground content on [`Self::background`].
    pub on_background: Rgba,
    /// Default application canvas surface.
    pub surface: Rgba,
    /// Dimmed surface container.
    pub surface_dim: Rgba,
    /// Brightest surface role.
    pub surface_bright: Rgba,
    /// Lowest-emphasis surface container.
    pub surface_container_lowest: Rgba,
    /// Low-emphasis surface container (elevated cards and buttons).
    pub surface_container_low: Rgba,
    /// Standard surface container (menus, navigation bars).
    pub surface_container: Rgba,
    /// High-emphasis surface container (dialogs, search bars).
    pub surface_container_high: Rgba,
    /// Highest-emphasis surface container (filled text fields, switch tracks, filled cards).
    pub surface_container_highest: Rgba,
    /// Primary foreground text/icons on surfaces.
    pub on_surface: Rgba,
    /// Legacy surface variant role.
    pub surface_variant: Rgba,
    /// Secondary/muted foreground text/icons on surfaces.
    pub on_surface_variant: Rgba,
    /// High-contrast inverse surface (snackbars, tooltips).
    pub inverse_surface: Rgba,
    /// Foreground content on [`Self::inverse_surface`].
    pub inverse_on_surface: Rgba,
    /// Prominent border/stroke color.
    pub outline: Rgba,
    /// Subtle divider/border color.
    pub outline_variant: Rgba,
    /// Base shadow tint.
    pub shadow: Rgba,
    /// Modal scrim color.
    pub scrim: Rgba,
    /// Surface tint accent.
    pub surface_tint: Rgba,
    /// Harmonized success accent.
    pub success: Rgba,
    /// Foreground content on [`Self::success`].
    pub on_success: Rgba,
    /// Tonal success container.
    pub success_container: Rgba,
    /// Foreground content on [`Self::success_container`].
    pub on_success_container: Rgba,
    /// Harmonized warning accent.
    pub warning: Rgba,
    /// Foreground content on [`Self::warning`].
    pub on_warning: Rgba,
    /// Tonal warning container.
    pub warning_container: Rgba,
    /// Foreground content on [`Self::warning_container`].
    pub on_warning_container: Rgba,
    /// Harmonized informational accent.
    pub info: Rgba,
    /// Foreground content on [`Self::info`].
    pub on_info: Rgba,
    /// Tonal informational container.
    pub info_container: Rgba,
    /// Foreground content on [`Self::info_container`].
    pub on_info_container: Rgba,
}

/// Resolves all Material 3 and harmonized status color roles into a flat `Copy` struct.
pub fn resolve_color_roles(options: &SchemeOptions, dark: bool) -> M3ColorRoles {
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
    let status = |value: u32| {
        let group = CustomColorGroup::new(
            source,
            CustomColor {
                value: Rgb::from_u32(value),
                blend: true,
            },
        );
        let tones = if dark { group.dark } else { group.light };
        (
            rgba(tones.color),
            rgba(tones.on_color),
            rgba(tones.color_container),
            rgba(tones.on_color_container),
        )
    };
    let (success, on_success, success_container, on_success_container) = status(0x2e7d32);
    let (warning, on_warning, warning_container, on_warning_container) = status(0xf9a825);
    let (info, on_info, info_container, on_info_container) = status(0x0277bd);

    M3ColorRoles {
        primary: rgba(scheme.primary()),
        on_primary: rgba(scheme.on_primary()),
        primary_container: rgba(scheme.primary_container()),
        on_primary_container: rgba(scheme.on_primary_container()),
        inverse_primary: rgba(scheme.inverse_primary()),
        primary_fixed: rgba(scheme.primary_fixed()),
        primary_fixed_dim: rgba(scheme.primary_fixed_dim()),
        on_primary_fixed: rgba(scheme.on_primary_fixed()),
        on_primary_fixed_variant: rgba(scheme.on_primary_fixed_variant()),
        secondary: rgba(scheme.secondary()),
        on_secondary: rgba(scheme.on_secondary()),
        secondary_container: rgba(scheme.secondary_container()),
        on_secondary_container: rgba(scheme.on_secondary_container()),
        secondary_fixed: rgba(scheme.secondary_fixed()),
        secondary_fixed_dim: rgba(scheme.secondary_fixed_dim()),
        on_secondary_fixed: rgba(scheme.on_secondary_fixed()),
        on_secondary_fixed_variant: rgba(scheme.on_secondary_fixed_variant()),
        tertiary: rgba(scheme.tertiary()),
        on_tertiary: rgba(scheme.on_tertiary()),
        tertiary_container: rgba(scheme.tertiary_container()),
        on_tertiary_container: rgba(scheme.on_tertiary_container()),
        tertiary_fixed: rgba(scheme.tertiary_fixed()),
        tertiary_fixed_dim: rgba(scheme.tertiary_fixed_dim()),
        on_tertiary_fixed: rgba(scheme.on_tertiary_fixed()),
        on_tertiary_fixed_variant: rgba(scheme.on_tertiary_fixed_variant()),
        error: rgba(scheme.error()),
        on_error: rgba(scheme.on_error()),
        error_container: rgba(scheme.error_container()),
        on_error_container: rgba(scheme.on_error_container()),
        background: rgba(scheme.background()),
        on_background: rgba(scheme.on_background()),
        surface: rgba(scheme.surface()),
        surface_dim: rgba(scheme.surface_dim()),
        surface_bright: rgba(scheme.surface_bright()),
        surface_container_lowest: rgba(scheme.surface_container_lowest()),
        surface_container_low: rgba(scheme.surface_container_low()),
        surface_container: rgba(scheme.surface_container()),
        surface_container_high: rgba(scheme.surface_container_high()),
        surface_container_highest: rgba(scheme.surface_container_highest()),
        on_surface: rgba(scheme.on_surface()),
        surface_variant: rgba(scheme.surface_variant()),
        on_surface_variant: rgba(scheme.on_surface_variant()),
        inverse_surface: rgba(scheme.inverse_surface()),
        inverse_on_surface: rgba(scheme.inverse_on_surface()),
        outline: rgba(scheme.outline()),
        outline_variant: rgba(scheme.outline_variant()),
        shadow: rgba(scheme.shadow()),
        scrim: rgba(scheme.scrim()),
        surface_tint: rgba(scheme.surface_tint()),
        success,
        on_success,
        success_container,
        on_success_container,
        warning,
        on_warning,
        warning_container,
        on_warning_container,
        info,
        on_info,
        info_container,
        on_info_container,
    }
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

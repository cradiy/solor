//! Material 3 Expressive foundation tokens: typography, shape, elevation, and motion.
use std::{collections::BTreeMap, time::Duration};

use solor::{Pixels, Rgba, Transition, px};

use crate::{
    style::{StyleShadow, Token},
    theme::{ModeValues, TokenDefinition},
};

/// Resolved metrics of one Material 3 typography role.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TypeStyle {
    /// Font size in logical pixels (dp).
    pub size: Pixels,
    /// Line height in logical pixels (dp).
    pub line_height: Pixels,
    /// CSS/OpenType numeric font weight (`100..=900`).
    pub weight: u16,
    /// Letter spacing (tracking) in logical pixels.
    pub tracking: Pixels,
}

impl TypeStyle {
    /// Returns the Material 3 Expressive emphasized variant of this type style.
    pub const fn emphasized(mut self) -> Self {
        self.weight = match self.weight {
            ..=400 => 500,
            401..=500 => 600,
            _ => 700,
        };
        self
    }
}

/// The 15 Material 3 typography scale roles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TypeRole {
    /// Display Large (57/64, weight 400, tracking -0.25).
    DisplayLarge,
    /// Display Medium (45/52, weight 400, tracking 0).
    DisplayMedium,
    /// Display Small (36/44, weight 400, tracking 0).
    DisplaySmall,
    /// Headline Large (32/40, weight 400, tracking 0).
    HeadlineLarge,
    /// Headline Medium (28/36, weight 400, tracking 0).
    HeadlineMedium,
    /// Headline Small (24/32, weight 400, tracking 0).
    HeadlineSmall,
    /// Title Large (22/28, weight 400, tracking 0).
    TitleLarge,
    /// Title Medium (16/24, weight 500, tracking 0.15).
    TitleMedium,
    /// Title Small (14/20, weight 500, tracking 0.1).
    TitleSmall,
    /// Body Large (16/24, weight 400, tracking 0.5).
    BodyLarge,
    /// Body Medium (14/20, weight 400, tracking 0.25).
    BodyMedium,
    /// Body Small (12/16, weight 400, tracking 0.4).
    BodySmall,
    /// Label Large (14/20, weight 500, tracking 0.1).
    LabelLarge,
    /// Label Medium (12/16, weight 500, tracking 0.5).
    LabelMedium,
    /// Label Small (11/16, weight 500, tracking 0.5).
    LabelSmall,
}

impl TypeRole {
    /// Every Material 3 typography role from largest to smallest.
    pub const ALL: [Self; 15] = [
        Self::DisplayLarge,
        Self::DisplayMedium,
        Self::DisplaySmall,
        Self::HeadlineLarge,
        Self::HeadlineMedium,
        Self::HeadlineSmall,
        Self::TitleLarge,
        Self::TitleMedium,
        Self::TitleSmall,
        Self::BodyLarge,
        Self::BodyMedium,
        Self::BodySmall,
        Self::LabelLarge,
        Self::LabelMedium,
        Self::LabelSmall,
    ];

    /// Human-readable role name.
    pub const fn label(self) -> &'static str {
        match self {
            Self::DisplayLarge => "Display Large",
            Self::DisplayMedium => "Display Medium",
            Self::DisplaySmall => "Display Small",
            Self::HeadlineLarge => "Headline Large",
            Self::HeadlineMedium => "Headline Medium",
            Self::HeadlineSmall => "Headline Small",
            Self::TitleLarge => "Title Large",
            Self::TitleMedium => "Title Medium",
            Self::TitleSmall => "Title Small",
            Self::BodyLarge => "Body Large",
            Self::BodyMedium => "Body Medium",
            Self::BodySmall => "Body Small",
            Self::LabelLarge => "Label Large",
            Self::LabelMedium => "Label Medium",
            Self::LabelSmall => "Label Small",
        }
    }

    /// Baseline Material 3 metrics for this role.
    pub const fn style(self) -> TypeStyle {
        let (size, line_height, weight, tracking) = match self {
            Self::DisplayLarge => (57.0, 64.0, 400, -0.25),
            Self::DisplayMedium => (45.0, 52.0, 400, 0.0),
            Self::DisplaySmall => (36.0, 44.0, 400, 0.0),
            Self::HeadlineLarge => (32.0, 40.0, 400, 0.0),
            Self::HeadlineMedium => (28.0, 36.0, 400, 0.0),
            Self::HeadlineSmall => (24.0, 32.0, 400, 0.0),
            Self::TitleLarge => (22.0, 28.0, 400, 0.0),
            Self::TitleMedium => (16.0, 24.0, 500, 0.15),
            Self::TitleSmall => (14.0, 20.0, 500, 0.1),
            Self::BodyLarge => (16.0, 24.0, 400, 0.5),
            Self::BodyMedium => (14.0, 20.0, 400, 0.25),
            Self::BodySmall => (12.0, 16.0, 400, 0.4),
            Self::LabelLarge => (14.0, 20.0, 500, 0.1),
            Self::LabelMedium => (12.0, 16.0, 500, 0.5),
            Self::LabelSmall => (11.0, 16.0, 500, 0.5),
        };
        TypeStyle {
            size: px(size),
            line_height: px(line_height),
            weight,
            tracking: px(tracking),
        }
    }
}

/// Material 3 Expressive corner radius scale.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShapeScale {
    /// Sharp corners (`0dp`).
    None,
    /// Extra small (`4dp`).
    ExtraSmall,
    /// Small (`8dp`).
    Small,
    /// Medium (`12dp`).
    Medium,
    /// Large (`16dp`).
    Large,
    /// Large increased (`20dp`, Material 3 Expressive).
    LargeIncreased,
    /// Extra large (`28dp`).
    ExtraLarge,
    /// Extra large increased (`32dp`, Material 3 Expressive).
    ExtraLargeIncreased,
    /// Extra extra large (`48dp`, Material 3 Expressive).
    ExtraExtraLarge,
    /// Full pill or circle (fitted to half of the shorter side).
    Full,
}

impl ShapeScale {
    /// Every shape step in ascending order.
    pub const ALL: [Self; 10] = [
        Self::None,
        Self::ExtraSmall,
        Self::Small,
        Self::Medium,
        Self::Large,
        Self::LargeIncreased,
        Self::ExtraLarge,
        Self::ExtraLargeIncreased,
        Self::ExtraExtraLarge,
        Self::Full,
    ];

    /// Theme length token name for this shape step.
    pub const fn token_name(self) -> &'static str {
        match self {
            Self::None => "m3_shape_none",
            Self::ExtraSmall => "m3_shape_extra_small",
            Self::Small => "m3_shape_small",
            Self::Medium => "m3_shape_medium",
            Self::Large => "m3_shape_large",
            Self::LargeIncreased => "m3_shape_large_increased",
            Self::ExtraLarge => "m3_shape_extra_large",
            Self::ExtraLargeIncreased => "m3_shape_extra_large_increased",
            Self::ExtraExtraLarge => "m3_shape_extra_extra_large",
            Self::Full => "m3_shape_full",
        }
    }

    /// Short display label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::ExtraSmall => "XS",
            Self::Small => "S",
            Self::Medium => "M",
            Self::Large => "L",
            Self::LargeIncreased => "L+",
            Self::ExtraLarge => "XL",
            Self::ExtraLargeIncreased => "XL+",
            Self::ExtraExtraLarge => "XXL",
            Self::Full => "Full",
        }
    }

    /// Corner radius in logical pixels (`Full` uses `9999px` so Solor fits it to a pill).
    pub const fn radius(self) -> Pixels {
        px(match self {
            Self::None => 0.0,
            Self::ExtraSmall => 4.0,
            Self::Small => 8.0,
            Self::Medium => 12.0,
            Self::Large => 16.0,
            Self::LargeIncreased => 20.0,
            Self::ExtraLarge => 28.0,
            Self::ExtraLargeIncreased => 32.0,
            Self::ExtraExtraLarge => 48.0,
            Self::Full => 9999.0,
        })
    }
}

/// Material 3 elevation levels (`0` through `5`), pairing surface tone and key/ambient shadows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Elevation {
    /// Level 0 (`0dp`): flat surface, no shadow.
    #[default]
    Level0,
    /// Level 1 (`1dp`): cards, elevated buttons, sheets.
    Level1,
    /// Level 2 (`3dp`): menus, hovered elevated buttons.
    Level2,
    /// Level 3 (`6dp`): dialogs, FABs, search bar.
    Level3,
    /// Level 4 (`8dp`): hovered FABs, dragged surfaces.
    Level4,
    /// Level 5 (`12dp`): prominent floating surfaces.
    Level5,
}

impl Elevation {
    /// All six elevation levels in ascending order.
    pub const ALL: [Self; 6] = [
        Self::Level0,
        Self::Level1,
        Self::Level2,
        Self::Level3,
        Self::Level4,
        Self::Level5,
    ];

    /// Elevation height in logical pixels (dp).
    pub const fn dp(self) -> Pixels {
        px(match self {
            Self::Level0 => 0.0,
            Self::Level1 => 1.0,
            Self::Level2 => 3.0,
            Self::Level3 => 6.0,
            Self::Level4 => 8.0,
            Self::Level5 => 12.0,
        })
    }

    /// Recommended Material 3 surface container token for this elevation level.
    pub const fn surface_token(self) -> &'static str {
        match self {
            Self::Level0 => "m3_surface",
            Self::Level1 => "m3_surface_container_low",
            Self::Level2 => "m3_surface_container",
            Self::Level3 => "m3_surface_container_high",
            Self::Level4 | Self::Level5 => "m3_surface_container_highest",
        }
    }

    /// Symbolic key + ambient shadow pair bound to the `m3_shadow` token.
    pub fn shadows(self) -> Vec<StyleShadow> {
        let shadow = || Token::<Rgba>::new("m3_shadow");
        match self {
            Self::Level0 => Vec::new(),
            Self::Level1 => vec![
                StyleShadow::new(px(0.0), px(1.0), shadow().opacity(0.30)).blur(px(2.0)),
                StyleShadow::new(px(0.0), px(1.0), shadow().opacity(0.15))
                    .blur(px(3.0))
                    .spread(px(1.0)),
            ],
            Self::Level2 => vec![
                StyleShadow::new(px(0.0), px(1.0), shadow().opacity(0.30)).blur(px(2.0)),
                StyleShadow::new(px(0.0), px(2.0), shadow().opacity(0.15))
                    .blur(px(6.0))
                    .spread(px(2.0)),
            ],
            Self::Level3 => vec![
                StyleShadow::new(px(0.0), px(1.0), shadow().opacity(0.30)).blur(px(3.0)),
                StyleShadow::new(px(0.0), px(4.0), shadow().opacity(0.15))
                    .blur(px(8.0))
                    .spread(px(3.0)),
            ],
            Self::Level4 => vec![
                StyleShadow::new(px(0.0), px(2.0), shadow().opacity(0.30)).blur(px(3.0)),
                StyleShadow::new(px(0.0), px(6.0), shadow().opacity(0.15))
                    .blur(px(10.0))
                    .spread(px(4.0)),
            ],
            Self::Level5 => vec![
                StyleShadow::new(px(0.0), px(4.0), shadow().opacity(0.30)).blur(px(4.0)),
                StyleShadow::new(px(0.0), px(8.0), shadow().opacity(0.15))
                    .blur(px(12.0))
                    .spread(px(6.0)),
            ],
        }
    }
}

/// Material 3 spring motion scheme.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MotionScheme {
    /// Material 3 Expressive springs with subtle spatial bounce.
    #[default]
    Expressive,
    /// Material 3 Standard springs with minimal spatial overshoot.
    Standard,
}

/// Material 3 spring roles: spatial (position, size, shape) vs effects (color, opacity).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SpringToken {
    /// Small, quick spatial motion (switches, checkboxes, icon buttons).
    FastSpatial,
    /// Everyday spatial motion (buttons, cards, dialogs).
    DefaultSpatial,
    /// Large, expansive spatial motion (sheets, drawers, page transitions).
    SlowSpatial,
    /// Quick color, opacity, and elevation transitions.
    FastEffects,
    /// Default color, opacity, and elevation transitions.
    DefaultEffects,
    /// Slow color and opacity transitions.
    SlowEffects,
}

impl SpringToken {
    /// Returns `(stiffness, damping_ratio)` for this spring under `scheme`.
    pub const fn params(self, scheme: MotionScheme) -> (f32, f32) {
        match (scheme, self) {
            (MotionScheme::Expressive, Self::FastSpatial) => (800.0, 0.6),
            (MotionScheme::Expressive, Self::DefaultSpatial) => (380.0, 0.8),
            (MotionScheme::Expressive, Self::SlowSpatial) => (200.0, 0.8),
            (MotionScheme::Standard, Self::FastSpatial) => (1400.0, 0.9),
            (MotionScheme::Standard, Self::DefaultSpatial) => (700.0, 0.9),
            (MotionScheme::Standard, Self::SlowSpatial) => (300.0, 0.9),
            (_, Self::FastEffects) => (3800.0, 1.0),
            (_, Self::DefaultEffects) => (1600.0, 1.0),
            (_, Self::SlowEffects) => (800.0, 1.0),
        }
    }

    /// Builds a [`solor::Transition`] for this spring under `scheme`.
    pub fn transition(self, scheme: MotionScheme) -> Transition {
        let (stiffness, damping_ratio) = self.params(scheme);
        Transition::spring(stiffness, damping_ratio)
    }
}

/// Material 3 cubic Bezier easing tokens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EasingToken {
    /// Standard easing `(0.2, 0.0, 0.0, 1.0)`.
    Standard,
    /// Standard decelerate `(0.0, 0.0, 0.0, 1.0)` for entering elements.
    StandardDecelerate,
    /// Standard accelerate `(0.3, 0.0, 1.0, 1.0)` for exiting elements.
    StandardAccelerate,
    /// Emphasized decelerate `(0.05, 0.7, 0.1, 1.0)` for expressive entrances.
    EmphasizedDecelerate,
    /// Emphasized accelerate `(0.3, 0.0, 0.8, 0.15)` for expressive exits.
    EmphasizedAccelerate,
}

impl EasingToken {
    /// Builds a [`solor::Transition`] using this curve and `duration`.
    pub fn transition(self, duration: Duration) -> Transition {
        let (x1, y1, x2, y2) = match self {
            Self::Standard => (0.2, 0.0, 0.0, 1.0),
            Self::StandardDecelerate => (0.0, 0.0, 0.0, 1.0),
            Self::StandardAccelerate => (0.3, 0.0, 1.0, 1.0),
            Self::EmphasizedDecelerate => (0.05, 0.7, 0.1, 1.0),
            Self::EmphasizedAccelerate => (0.3, 0.0, 0.8, 0.15),
        };
        Transition::cubic_bezier(duration, x1, y1, x2, y2)
    }
}

/// Material 3 duration scale tokens (`50ms` through `1000ms`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DurationToken {
    /// `50ms`.
    Short1,
    /// `100ms`.
    Short2,
    /// `150ms`.
    Short3,
    /// `200ms`.
    Short4,
    /// `250ms`.
    Medium1,
    /// `300ms`.
    Medium2,
    /// `350ms`.
    Medium3,
    /// `400ms`.
    Medium4,
    /// `450ms`.
    Long1,
    /// `500ms`.
    Long2,
    /// `550ms`.
    Long3,
    /// `600ms`.
    Long4,
    /// `700ms`.
    ExtraLong1,
    /// `800ms`.
    ExtraLong2,
    /// `900ms`.
    ExtraLong3,
    /// `1000ms`.
    ExtraLong4,
}

impl DurationToken {
    /// Concrete [`Duration`] of this token.
    pub const fn duration(self) -> Duration {
        Duration::from_millis(match self {
            Self::Short1 => 50,
            Self::Short2 => 100,
            Self::Short3 => 150,
            Self::Short4 => 200,
            Self::Medium1 => 250,
            Self::Medium2 => 300,
            Self::Medium3 => 350,
            Self::Medium4 => 400,
            Self::Long1 => 450,
            Self::Long2 => 500,
            Self::Long3 => 550,
            Self::Long4 => 600,
            Self::ExtraLong1 => 700,
            Self::ExtraLong2 => 800,
            Self::ExtraLong3 => 900,
            Self::ExtraLong4 => 1000,
        })
    }
}

/// Shape and state-layer metric tokens inserted into the Material 3 theme.
pub(super) fn foundation_tokens() -> BTreeMap<String, TokenDefinition> {
    let mut tokens = BTreeMap::new();
    for shape in ShapeScale::ALL {
        tokens.insert(
            shape.token_name().to_owned(),
            TokenDefinition::Length(ModeValues::constant(shape.radius())),
        );
    }
    for (name, opacity) in [
        ("m3_state_hover", 0.08_f32),
        ("m3_state_focus", 0.10),
        ("m3_state_pressed", 0.10),
        ("m3_state_dragged", 0.16),
        ("m3_state_disabled_container", 0.12),
        ("m3_state_disabled_content", 0.38),
    ] {
        tokens.insert(
            name.to_owned(),
            TokenDefinition::Number(ModeValues::constant(opacity)),
        );
    }
    tokens
}

//! Allocation-free typed [`WidgetTheme`] implementation for Material 3 Expressive.
use std::rc::Rc;

use solor::{
    Edges, Fill, Length, Rgba, Transition, px,
    style::{BorderStyle, BoxShadow, Corners, Cursor},
};
use solor_widgets::{
    ButtonSpec, ButtonState, ButtonStyle, CardSpec, CardState, CardStyle, CheckboxSpec,
    CheckboxState, CheckboxStyle, Checked, ControlSize, FeedbackSpec, FieldChrome, FocusRingStyle,
    InputSpec, InputState, InputStyle, LabelPlacement, ListItemSpec, ListItemState, ListItemStyle,
    RippleMode, SwitchSpec, SwitchState, SwitchStyle, ThemeMode, ThemePalette, WidgetTheme,
    color_mix, color_with_alpha,
};

use crate::{
    Elevation, M3ColorRoles, MotionScheme, SchemeOptions, ShapeScale, TypeRole,
    color::resolve_color_roles,
};

const TRANSPARENT: Rgba = Rgba::new(0, 0, 0, 0);
const STATE_HOVER: f32 = 0.08;
const STATE_FOCUS: f32 = 0.10;
const STATE_PRESSED: f32 = 0.10;
const DISABLED_CONTAINER: f32 = 0.12;
const DISABLED_CONTENT: f32 = 0.38;

/// Pre-resolved Material 3 Expressive theme implementing [`WidgetTheme`].
///
/// Holds a flat `Copy` [`M3ColorRoles`] table and pre-allocated elevation shadow slices so widget
/// style resolution allocates zero heap memory and runs in direct Rust without token lookups.
#[derive(Clone, Debug)]
pub struct Material3Theme {
    options: SchemeOptions,
    mode: ThemeMode,
    motion: MotionScheme,
    roles: M3ColorRoles,
    empty_shadows: Rc<[BoxShadow]>,
    level1: Rc<[BoxShadow]>,
    level2: Rc<[BoxShadow]>,
    level3: Rc<[BoxShadow]>,
    level4: Rc<[BoxShadow]>,
}

impl Material3Theme {
    /// Creates a Material 3 Expressive theme for `options` and `mode`.
    pub fn new(options: SchemeOptions, mode: ThemeMode) -> Self {
        let dark = matches!(mode, ThemeMode::Dark);
        let roles = resolve_color_roles(&options, dark);
        let s = roles.shadow;
        Self {
            options,
            mode,
            motion: MotionScheme::Expressive,
            roles,
            empty_shadows: Rc::from([]),
            level1: elevation_shadows(Elevation::Level1, s),
            level2: elevation_shadows(Elevation::Level2, s),
            level3: elevation_shadows(Elevation::Level3, s),
            level4: elevation_shadows(Elevation::Level4, s),
        }
    }

    /// Default light Material 3 Expressive theme (purple baseline seed, `TonalSpot`, `Spec2025`).
    pub fn light() -> Self {
        Self::new(SchemeOptions::default(), ThemeMode::Light)
    }

    /// Default dark Material 3 Expressive theme (purple baseline seed, `TonalSpot`, `Spec2025`).
    pub fn dark() -> Self {
        Self::new(SchemeOptions::default(), ThemeMode::Dark)
    }

    /// Configures the spring [`MotionScheme`] (`Expressive` or `Standard`).
    pub fn with_motion(mut self, motion: MotionScheme) -> Self {
        self.motion = motion;
        self
    }

    /// Returns the [`SchemeOptions`] that generated this theme's dynamic color roles.
    pub const fn options(&self) -> SchemeOptions {
        self.options
    }

    /// Returns the active [`MotionScheme`].
    pub const fn motion(&self) -> MotionScheme {
        self.motion
    }

    /// Returns the resolved flat [`M3ColorRoles`] for direct use in custom widgets or `.style_with`.
    pub const fn roles(&self) -> &M3ColorRoles {
        &self.roles
    }

    fn shadows(&self, level: Elevation) -> Rc<[BoxShadow]> {
        match level {
            Elevation::Level0 => Rc::clone(&self.empty_shadows),
            Elevation::Level1 => Rc::clone(&self.level1),
            Elevation::Level2 => Rc::clone(&self.level2),
            Elevation::Level3 => Rc::clone(&self.level3),
            Elevation::Level4 | Elevation::Level5 => Rc::clone(&self.level4),
        }
    }

    fn focus_ring(&self, active: bool, invalid: bool) -> FocusRingStyle {
        if active {
            FocusRingStyle::solid(
                if invalid {
                    self.roles.error
                } else {
                    self.roles.secondary
                },
                px(3.0),
                px(2.0),
            )
        } else {
            FocusRingStyle::NONE
        }
    }
}

fn elevation_shadows(level: Elevation, shadow: Rgba) -> Rc<[BoxShadow]> {
    let s30 = color_with_alpha(shadow, 0.30);
    let s15 = color_with_alpha(shadow, 0.15);
    match level {
        Elevation::Level0 => Rc::from([]),
        Elevation::Level1 => Rc::from([
            BoxShadow::new(px(0.0), px(1.0), s30).blur(px(2.0)),
            BoxShadow::new(px(0.0), px(1.0), s15)
                .blur(px(3.0))
                .spread(px(1.0)),
        ]),
        Elevation::Level2 => Rc::from([
            BoxShadow::new(px(0.0), px(1.0), s30).blur(px(2.0)),
            BoxShadow::new(px(0.0), px(2.0), s15)
                .blur(px(6.0))
                .spread(px(2.0)),
        ]),
        Elevation::Level3 => Rc::from([
            BoxShadow::new(px(0.0), px(1.0), s30).blur(px(3.0)),
            BoxShadow::new(px(0.0), px(4.0), s15)
                .blur(px(8.0))
                .spread(px(3.0)),
        ]),
        Elevation::Level4 => Rc::from([
            BoxShadow::new(px(0.0), px(2.0), s30).blur(px(3.0)),
            BoxShadow::new(px(0.0), px(6.0), s15)
                .blur(px(10.0))
                .spread(px(4.0)),
        ]),
        Elevation::Level5 => Rc::from([
            BoxShadow::new(px(0.0), px(4.0), s30).blur(px(4.0)),
            BoxShadow::new(px(0.0), px(8.0), s15)
                .blur(px(12.0))
                .spread(px(6.0)),
        ]),
    }
}

fn state_layer_opacity(hovered: bool, focused: bool, pressed: bool) -> f32 {
    if pressed {
        STATE_PRESSED
    } else if focused {
        STATE_FOCUS
    } else if hovered {
        STATE_HOVER
    } else {
        0.0
    }
}

impl WidgetTheme for Material3Theme {
    fn name(&self) -> &'static str {
        "material3"
    }

    fn mode(&self) -> ThemeMode {
        self.mode
    }

    fn palette(&self) -> ThemePalette {
        let r = &self.roles;
        ThemePalette {
            canvas: r.surface,
            surface: r.surface_container_low,
            surface_raised: r.surface_container,
            surface_sunken: r.surface_container_highest,
            foreground: r.on_surface,
            foreground_secondary: r.on_surface_variant,
            foreground_muted: color_mix(r.on_surface_variant, r.surface, 0.2),
            foreground_disabled: color_with_alpha(r.on_surface, DISABLED_CONTENT),
            border: r.outline_variant,
            border_strong: r.outline,
            divider: r.outline_variant,
            primary: r.primary,
            on_primary: r.on_primary,
            primary_subtle: r.secondary_container,
            accent: r.tertiary,
            on_accent: r.on_tertiary,
            success: r.success,
            warning: r.warning,
            error: r.error,
            on_error: r.on_error,
            focus_ring: r.secondary,
            selection: r.secondary_container,
            on_selection: r.on_secondary_container,
            scrim: color_with_alpha(r.scrim, 0.32),
            shadow: r.shadow,
        }
    }

    fn button_style(&self, spec: ButtonSpec<'_>, state: ButtonState) -> ButtonStyle {
        let r = &self.roles;
        let variant = spec.variant.unwrap_or("filled");
        let disabled_container = color_with_alpha(r.on_surface, DISABLED_CONTAINER);
        let disabled_content = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let label_large = TypeRole::LabelLarge.style();

        let (mut height, mut pad_x, mut gap, mut font_size) = match spec.size {
            ControlSize::Sm => (px(32.0), px(12.0), px(4.0), px(14.0)),
            ControlSize::Md => (px(40.0), px(24.0), px(8.0), label_large.size),
            ControlSize::Lg => (px(56.0), px(24.0), px(8.0), px(16.0)),
        };
        let mut width = if spec.full_width {
            solor::percent(100.0)
        } else {
            Length::Auto
        };
        let mut min_width = Length::Auto;
        let mut icon_size = px(18.0);
        let mut border_width = px(0.0);
        let mut border_style = BorderStyle::Solid;
        let mut border_color = TRANSPARENT;
        let mut ripple_mode = RippleMode::Bounded;

        let (mut bg, mut fg, mut layer_color, mut shadows) = match variant {
            "tonal" => (
                r.secondary_container,
                r.on_secondary_container,
                r.on_secondary_container,
                if state.hovered && !state.pressed && !state.disabled {
                    self.shadows(Elevation::Level1)
                } else {
                    self.shadows(Elevation::Level0)
                },
            ),
            "elevated" => (
                r.surface_container_low,
                r.primary,
                r.primary,
                if state.disabled {
                    self.shadows(Elevation::Level0)
                } else if state.hovered && !state.pressed {
                    self.shadows(Elevation::Level2)
                } else {
                    self.shadows(Elevation::Level1)
                },
            ),
            "outlined" | "secondary" => {
                border_width = px(1.0);
                border_color = r.outline_variant;
                (
                    TRANSPARENT,
                    r.primary,
                    r.primary,
                    self.shadows(Elevation::Level0),
                )
            }
            "dashed" => {
                border_width = px(1.0);
                border_style = BorderStyle::Dashed;
                border_color = r.outline;
                (
                    TRANSPARENT,
                    r.primary,
                    r.primary,
                    self.shadows(Elevation::Level0),
                )
            }
            "text" | "link" => {
                if spec.size == ControlSize::Md {
                    pad_x = px(12.0);
                }
                (
                    TRANSPARENT,
                    r.primary,
                    r.primary,
                    self.shadows(Elevation::Level0),
                )
            }
            "destructive" => (
                r.error,
                r.on_error,
                r.on_error,
                if state.hovered && !state.pressed && !state.disabled {
                    self.shadows(Elevation::Level1)
                } else {
                    self.shadows(Elevation::Level0)
                },
            ),
            "fab" => {
                height = px(56.0);
                min_width = px(56.0).into();
                pad_x = px(16.0);
                icon_size = px(24.0);
                (
                    r.primary_container,
                    r.on_primary_container,
                    r.on_primary_container,
                    if state.disabled {
                        self.shadows(Elevation::Level0)
                    } else if state.hovered && !state.pressed {
                        self.shadows(Elevation::Level4)
                    } else {
                        self.shadows(Elevation::Level3)
                    },
                )
            }
            "icon" => {
                width = px(40.0).into();
                height = px(40.0);
                pad_x = px(0.0);
                gap = px(0.0);
                font_size = label_large.size;
                ripple_mode = RippleMode::Unbounded;
                (
                    TRANSPARENT,
                    r.on_surface_variant,
                    r.on_surface_variant,
                    self.shadows(Elevation::Level0),
                )
            }
            _ => (
                r.primary,
                r.on_primary,
                r.on_primary,
                if state.hovered && !state.pressed && !state.disabled {
                    self.shadows(Elevation::Level1)
                } else {
                    self.shadows(Elevation::Level0)
                },
            ),
        };

        // Selected toggle override (M3 Expressive).
        if state.selected && !state.disabled {
            bg = r.secondary_container;
            fg = r.on_secondary_container;
            layer_color = r.on_secondary_container;
        }

        // Disabled overrides.
        if state.disabled {
            let transparent_disabled = matches!(
                variant,
                "outlined" | "secondary" | "dashed" | "text" | "link" | "icon"
            );
            bg = if transparent_disabled {
                TRANSPARENT
            } else {
                disabled_container
            };
            fg = disabled_content;
            if border_width.get() > 0.0 {
                border_color = disabled_container;
            }
            shadows = self.shadows(Elevation::Level0);
        }

        let radius = if variant == "fab" {
            if state.pressed && !state.disabled {
                ShapeScale::Medium.radius()
            } else {
                ShapeScale::Large.radius()
            }
        } else if state.pressed && !state.disabled {
            ShapeScale::Small.radius()
        } else if state.selected && !state.disabled {
            ShapeScale::Medium.radius()
        } else {
            ShapeScale::Full.radius()
        };

        let feedback = if state.disabled {
            FeedbackSpec::default()
        } else {
            FeedbackSpec {
                color: layer_color,
                state_opacity: state_layer_opacity(state.hovered, state.focused, state.pressed),
                ripple: Some(ripple_mode),
                radius: radius.into(),
                animations_enabled: true,
            }
        };

        let shape_transition = Some(match self.motion {
            MotionScheme::Expressive => Transition::spring(800.0, 0.7),
            MotionScheme::Standard => Transition::spring(1400.0, 0.9),
        });

        ButtonStyle {
            width,
            height: height.into(),
            min_width,
            min_height: Length::Auto,
            padding: Edges {
                top: px(0.0),
                right: pad_x,
                bottom: px(0.0),
                left: pad_x,
            },
            gap,
            radius: Corners::all(radius),
            bg: Fill::Solid(bg),
            border_width,
            border_style,
            border_fill: Fill::Solid(border_color),
            shadows,
            opacity: 1.0,
            transform: Rc::from([]),
            focus_ring: self.focus_ring(state.focused && !state.disabled, false),
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            label_color: fg,
            label_size: font_size,
            label_weight: label_large.weight,
            icon_color: fg,
            icon_size,
            feedback,
            shape_transition,
        }
    }

    fn card_style(&self, spec: CardSpec<'_>, state: CardState) -> CardStyle {
        let r = &self.roles;
        let title = TypeRole::TitleMedium.style();
        let body = TypeRole::BodyMedium.style();
        let variant = spec.variant.unwrap_or("outlined");

        let (bg, border_width, border_color, shadows) = match variant {
            "elevated" => (
                r.surface_container_low,
                px(0.0),
                TRANSPARENT,
                if spec.interactive && state.hovered {
                    self.shadows(Elevation::Level2)
                } else {
                    self.shadows(Elevation::Level1)
                },
            ),
            "filled" => (
                r.surface_container_highest,
                px(0.0),
                TRANSPARENT,
                self.shadows(Elevation::Level0),
            ),
            _ => (
                r.surface,
                px(1.0),
                r.outline_variant,
                self.shadows(Elevation::Level0),
            ),
        };

        let radius = ShapeScale::Medium.radius();
        let feedback = if spec.interactive {
            FeedbackSpec {
                color: r.on_surface,
                state_opacity: if state.pressed {
                    STATE_PRESSED
                } else if state.hovered || state.focused {
                    STATE_HOVER
                } else {
                    0.0
                },
                ripple: Some(RippleMode::Bounded),
                radius: radius.into(),
                animations_enabled: true,
            }
        } else {
            FeedbackSpec::default()
        };

        CardStyle {
            padding: Edges::all(px(16.0)),
            gap: px(10.0),
            radius: Corners::all(radius),
            bg: Fill::Solid(bg),
            fg: r.on_surface,
            border_width,
            border_style: BorderStyle::Solid,
            border_fill: Fill::Solid(border_color),
            shadows,
            opacity: if state.disabled {
                DISABLED_CONTENT
            } else {
                1.0
            },
            focus_ring: self.focus_ring(spec.interactive && state.focused, false),
            cursor: if spec.interactive {
                Cursor::Pointer
            } else {
                Cursor::Default
            },
            title_color: r.on_surface,
            title_size: title.size,
            title_weight: title.weight,
            subtitle_color: r.on_surface_variant,
            subtitle_size: body.size,
            subtitle_weight: body.weight,
            feedback,
        }
    }

    fn list_item_style(&self, spec: ListItemSpec<'_>, state: ListItemState) -> ListItemStyle {
        let r = &self.roles;
        let overline = TypeRole::LabelSmall.style();
        let headline = TypeRole::BodyLarge.style();
        let supporting = TypeRole::BodyMedium.style();

        let (bg, fg, layer_color) = if state.selected {
            (
                r.secondary_container,
                r.on_secondary_container,
                r.on_secondary_container,
            )
        } else {
            (TRANSPARENT, r.on_surface, r.on_surface)
        };

        let radius = ShapeScale::Medium.radius();
        let feedback = if spec.interactive && !state.disabled {
            FeedbackSpec {
                color: layer_color,
                state_opacity: if state.pressed {
                    STATE_PRESSED
                } else if state.hovered || state.focused {
                    STATE_HOVER
                } else {
                    0.0
                },
                ripple: Some(RippleMode::Bounded),
                radius: radius.into(),
                animations_enabled: true,
            }
        } else {
            FeedbackSpec::default()
        };

        ListItemStyle {
            min_height: px(56.0),
            padding: Edges {
                top: px(8.0),
                right: px(16.0),
                bottom: px(8.0),
                left: px(16.0),
            },
            gap: px(16.0),
            radius: Corners::all(ShapeScale::Medium.radius()),
            bg: Fill::Solid(bg),
            fg,
            opacity: if state.disabled {
                DISABLED_CONTENT
            } else {
                1.0
            },
            focus_ring: self
                .focus_ring(spec.interactive && state.focused && !state.disabled, false),
            cursor: if !spec.interactive {
                Cursor::Default
            } else if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            overline_color: r.on_surface_variant,
            overline_size: overline.size,
            overline_weight: overline.weight,
            headline_color: fg,
            headline_size: headline.size,
            headline_weight: headline.weight,
            supporting_color: r.on_surface_variant,
            supporting_size: supporting.size,
            supporting_weight: supporting.weight,
            feedback,
        }
    }

    fn checkbox_style(&self, spec: CheckboxSpec<'_>, state: CheckboxState) -> CheckboxStyle {
        let r = &self.roles;
        let body = TypeRole::BodyMedium.style();
        let disabled_ink = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let active = !matches!(state.checked, Checked::Unchecked);
        let accent = if state.invalid { r.error } else { r.primary };

        let (box_size, mark_size) = match spec.size {
            ControlSize::Sm => (px(16.0), px(10.0)),
            ControlSize::Md => (px(18.0), px(12.0)),
            ControlSize::Lg => (px(22.0), px(14.0)),
        };

        let (indicator_bg, indicator_border, mark_color, layer_color) = if state.disabled {
            if active {
                (disabled_ink, TRANSPARENT, r.surface, TRANSPARENT)
            } else {
                (TRANSPARENT, disabled_ink, r.surface, TRANSPARENT)
            }
        } else if active {
            let mark = if state.invalid {
                r.on_error
            } else {
                r.on_primary
            };
            (accent, accent, mark, accent)
        } else {
            let border = if state.invalid {
                r.error
            } else if state.hovered {
                r.on_surface
            } else {
                r.on_surface_variant
            };
            let layer = if state.invalid { r.error } else { r.on_surface };
            (TRANSPARENT, border, r.on_primary, layer)
        };

        let feedback = if state.disabled {
            FeedbackSpec::default()
        } else {
            FeedbackSpec {
                color: layer_color,
                state_opacity: state_layer_opacity(state.hovered, state.focused, state.pressed),
                ripple: Some(RippleMode::Unbounded),
                radius: ShapeScale::Full.radius().into(),
                animations_enabled: true,
            }
        };

        CheckboxStyle {
            gap: px(12.0),
            padding_y: px(4.0),
            opacity: 1.0,
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            indicator_width: box_size,
            indicator_height: box_size,
            indicator_radius: px(2.0),
            indicator_bg: Fill::Solid(indicator_bg),
            indicator_border_width: px(2.0),
            indicator_border_style: BorderStyle::Solid,
            indicator_border_color: indicator_border,
            indicator_shadows: self.shadows(Elevation::Level0),
            focus_ring: self.focus_ring(state.focused && !state.disabled, state.invalid),
            mark_size,
            mark_color,
            label_color: if state.disabled {
                disabled_ink
            } else {
                r.on_surface
            },
            label_size: body.size,
            label_weight: body.weight,
            feedback,
        }
    }

    fn switch_style(&self, spec: SwitchSpec<'_>, state: SwitchState) -> SwitchStyle {
        let r = &self.roles;
        let body = TypeRole::BodyMedium.style();
        let disabled_track = color_with_alpha(r.surface_container_highest, DISABLED_CONTAINER);
        let disabled_on_surface_12 = color_with_alpha(r.on_surface, DISABLED_CONTAINER);
        let disabled_ink = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let accent = if state.invalid { r.error } else { r.primary };

        let (track_w, track_h) = match spec.size {
            ControlSize::Sm => (px(44.0), px(28.0)),
            ControlSize::Md => (px(52.0), px(32.0)),
            ControlSize::Lg => (px(60.0), px(36.0)),
        };

        let (track_bg, track_border_w, track_border_color, track_px) = if state.disabled {
            if state.checked {
                (disabled_on_surface_12, px(0.0), TRANSPARENT, px(4.0))
            } else {
                (disabled_track, px(2.0), disabled_on_surface_12, px(6.0))
            }
        } else if state.checked {
            (
                accent,
                px(0.0),
                TRANSPARENT,
                if state.pressed { px(2.0) } else { px(4.0) },
            )
        } else {
            (
                r.surface_container_highest,
                px(2.0),
                if state.invalid { r.error } else { r.outline },
                if state.pressed { px(0.0) } else { px(6.0) },
            )
        };

        // M3 Expressive switch thumb morph: 16dp (off) -> 24dp (on) -> 28dp (pressed).
        let thumb_extent = if !state.disabled && state.pressed {
            px(28.0)
        } else if state.checked {
            px(24.0)
        } else {
            px(16.0)
        };

        let (thumb_bg, thumb_fg) = if state.disabled {
            if state.checked {
                (r.surface, disabled_ink)
            } else {
                (disabled_ink, r.surface_container_highest)
            }
        } else if state.checked {
            let bg = if state.pressed || state.hovered {
                r.primary_container
            } else {
                r.on_primary
            };
            (bg, r.on_primary_container)
        } else {
            let bg = if state.pressed || state.hovered {
                r.on_surface_variant
            } else {
                r.outline
            };
            (bg, r.surface_container_highest)
        };

        SwitchStyle {
            gap: px(12.0),
            opacity: 1.0,
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            track_width: track_w,
            track_height: track_h,
            track_padding_x: track_px,
            track_padding_y: px(4.0),
            track_radius: ShapeScale::Full.radius(),
            track_bg: Fill::Solid(track_bg),
            track_border_width: track_border_w,
            track_border_style: BorderStyle::Solid,
            track_border_color,
            track_shadows: self.shadows(Elevation::Level0),
            focus_ring: self.focus_ring(state.focused && !state.disabled, state.invalid),
            thumb_width: Some(thumb_extent),
            thumb_height: Some(thumb_extent),
            thumb_bg: Fill::Solid(thumb_bg),
            thumb_border_width: px(0.0),
            thumb_border_style: BorderStyle::None,
            thumb_border_color: TRANSPARENT,
            thumb_shadows: self.shadows(Elevation::Level0),
            thumb_fg,
            thumb_font_size: px(11.0),
            thumb_font_weight: 600,
            label_color: if state.disabled {
                disabled_ink
            } else {
                r.on_surface
            },
            label_size: body.size,
            label_weight: body.weight,
            thumb_transition: Some(Transition::spring(1400.0, 0.85)),
        }
    }

    fn input_style(&self, spec: InputSpec<'_>, state: InputState) -> InputStyle {
        let r = &self.roles;
        let body = TypeRole::BodyLarge.style();
        let disabled_bg = color_with_alpha(r.on_surface, 0.04);
        let disabled_ink = color_with_alpha(r.on_surface, DISABLED_CONTENT);
        let disabled_border = color_with_alpha(r.on_surface, DISABLED_CONTAINER);
        let active_focus = !state.disabled && (state.focused || state.focus_visible);
        let variant = spec.variant.unwrap_or("filled");

        let width = if spec.full_width {
            solor::percent(100.0)
        } else if spec.multiline {
            px(320.0).into()
        } else {
            px(240.0).into()
        };

        let common_caret = if state.invalid { r.error } else { r.primary };
        let common_selection = color_with_alpha(r.primary, 0.24);
        let common_action_hover_bg = color_with_alpha(r.on_surface_variant, STATE_HOVER);

        if variant == "search_bar" {
            let bg = if state.hovered && !state.disabled {
                color_mix(r.surface_container_high, r.on_surface, 0.06)
            } else {
                r.surface_container_high
            };
            return InputStyle {
                width,
                height: px(56.0).into(),
                min_width: px(120.0).into(),
                min_height: Length::Auto,
                padding: Edges {
                    top: px(0.0),
                    right: px(16.0),
                    bottom: px(0.0),
                    left: px(16.0),
                },
                gap: px(12.0),
                radius: Corners::all(ShapeScale::Full.radius()),
                bg: Fill::Solid(bg),
                border_width: px(0.0),
                border_style: BorderStyle::Solid,
                border_fill: Fill::Solid(TRANSPARENT),
                shadows: self.shadows(Elevation::Level0),
                opacity: if state.disabled {
                    DISABLED_CONTENT
                } else {
                    1.0
                },
                focus_ring: self.focus_ring(active_focus, state.invalid),
                text_color: r.on_surface,
                font_size: body.size,
                line_height: body.line_height,
                font_weight: body.weight,
                placeholder_color: r.on_surface_variant,
                selection_bg: common_selection,
                caret_color: common_caret,
                caret_width: px(2.0),
                action_fg: r.on_surface_variant,
                action_hover_fg: r.on_surface,
                action_hover_bg: common_action_hover_bg,
                action_radius: ShapeScale::Full.radius(),
                resize_fg: r.on_surface_variant,
                resize_active_fg: r.primary,
                scrollbar_thumb: color_with_alpha(r.on_surface_variant, 0.45),
                scrollbar_thumb_hover: color_with_alpha(r.on_surface_variant, 0.75),
                scrollbar_thumb_drag: r.primary,
                scrollbar_track_hover: color_with_alpha(r.on_surface, STATE_HOVER),
                chrome: FieldChrome::Outlined,
                label_placement: LabelPlacement::Outside,
                label_color: r.on_surface_variant,
                label_size: px(12.0),
                label_weight: 500,
                label_bg: r.surface,
                indicator_height: px(0.0),
                indicator_color: TRANSPARENT,
            };
        }

        let (single_h, pad_x, font_size) = match spec.size {
            ControlSize::Sm => (px(40.0), px(12.0), px(14.0)),
            ControlSize::Md => (px(56.0), px(16.0), body.size),
            ControlSize::Lg => (px(64.0), px(16.0), body.size),
        };
        let line_height = px((font_size.get() * 1.5).round());
        let height = if spec.multiline {
            Length::Auto
        } else {
            single_h.into()
        };
        let pad_y = if spec.multiline { px(12.0) } else { px(0.0) };

        let label_color = if state.disabled {
            disabled_ink
        } else if state.invalid {
            r.error
        } else if active_focus {
            r.primary
        } else {
            r.on_surface_variant
        };

        let (
            chrome,
            bg,
            border_width,
            border_color,
            radius,
            label_bg,
            indicator_height,
            indicator_color,
        ) = match variant {
            "outlined" => {
                let (bw, bc) = if state.disabled {
                    (px(1.0), disabled_border)
                } else if state.invalid {
                    (if active_focus { px(2.0) } else { px(1.0) }, r.error)
                } else if active_focus {
                    (px(2.0), r.primary)
                } else if state.hovered {
                    (px(1.0), r.on_surface)
                } else {
                    (px(1.0), r.outline)
                };
                (
                    FieldChrome::Outlined,
                    TRANSPARENT,
                    bw,
                    bc,
                    Corners::all(ShapeScale::ExtraSmall.radius()),
                    r.surface,
                    px(0.0),
                    TRANSPARENT,
                )
            }
            "subtle" => {
                let bg = if state.disabled {
                    TRANSPARENT
                } else if state.hovered {
                    color_with_alpha(r.on_surface, STATE_HOVER)
                } else {
                    TRANSPARENT
                };
                (
                    FieldChrome::Outlined,
                    bg,
                    px(0.0),
                    TRANSPARENT,
                    Corners::all(ShapeScale::ExtraSmall.radius()),
                    r.surface,
                    px(0.0),
                    TRANSPARENT,
                )
            }
            _ => {
                let bg = if state.disabled {
                    disabled_bg
                } else if state.hovered {
                    color_mix(r.surface_container_highest, r.on_surface, STATE_HOVER)
                } else {
                    r.surface_container_highest
                };
                let (ind_h, ind_c) = if state.disabled {
                    (px(1.0), disabled_ink)
                } else if state.invalid {
                    (if active_focus { px(2.0) } else { px(1.0) }, r.error)
                } else if active_focus {
                    (px(2.0), r.primary)
                } else if state.hovered {
                    (px(1.0), r.on_surface)
                } else {
                    (px(1.0), r.on_surface_variant)
                };
                let top = ShapeScale::ExtraSmall.radius();
                (
                    FieldChrome::Filled,
                    bg,
                    px(0.0),
                    TRANSPARENT,
                    Corners {
                        top_left: top,
                        top_right: top,
                        bottom_right: px(0.0),
                        bottom_left: px(0.0),
                    },
                    TRANSPARENT,
                    ind_h,
                    ind_c,
                )
            }
        };

        InputStyle {
            width,
            height,
            min_width: px(120.0).into(),
            min_height: Length::Auto,
            padding: Edges {
                top: pad_y,
                right: pad_x,
                bottom: pad_y,
                left: pad_x,
            },
            gap: px(12.0),
            radius,
            bg: Fill::Solid(bg),
            border_width,
            border_style: BorderStyle::Solid,
            border_fill: Fill::Solid(border_color),
            shadows: self.shadows(Elevation::Level0),
            opacity: 1.0,
            focus_ring: FocusRingStyle::NONE,
            text_color: if state.disabled {
                disabled_ink
            } else {
                r.on_surface
            },
            font_size,
            line_height,
            font_weight: body.weight,
            placeholder_color: if state.disabled {
                disabled_ink
            } else {
                r.on_surface_variant
            },
            selection_bg: common_selection,
            caret_color: common_caret,
            caret_width: px(2.0),
            action_fg: r.on_surface_variant,
            action_hover_fg: r.on_surface,
            action_hover_bg: common_action_hover_bg,
            action_radius: ShapeScale::Full.radius(),
            resize_fg: r.on_surface_variant,
            resize_active_fg: r.primary,
            scrollbar_thumb: color_with_alpha(r.on_surface_variant, 0.45),
            scrollbar_thumb_hover: color_with_alpha(r.on_surface_variant, 0.75),
            scrollbar_thumb_drag: r.primary,
            scrollbar_track_hover: color_with_alpha(r.on_surface, STATE_HOVER),
            chrome,
            label_placement: LabelPlacement::Floating,
            label_color,
            label_size: px(12.0),
            label_weight: 500,
            label_bg,
            indicator_height,
            indicator_color,
        }
    }
}

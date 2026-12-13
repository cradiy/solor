//! Typed visual appearance specs, states, and styles for display, navigation, and structural
//! layout widgets (`Avatar`/`AvatarGroup`, `Skeleton`, `EmptyState`, `Breadcrumb`,
//! `Disclosure`/`Accordion`, `Pagination`, `ScrollArea`/`ThemedScrollbar`, `SplitPane`,
//! `TitleBar`, `ZoomView`).
use std::{rc::Rc, time::Duration};

use solor::{
    Edges, Fill, Pixels, Rgba, px,
    style::{BorderStyle, BoxShadow, Cursor},
};

use super::{
    FocusRingStyle, SurfaceBackdrop, ThemeMode, ThemePalette, color_mix, color_with_alpha,
};
use crate::{AvatarShape, ControlSize, TitleBarPlatform};

const TRANSPARENT: Rgba = Rgba::new(0, 0, 0, 0);

// ============================================================================
// Avatar & AvatarGroup
// ============================================================================

/// Immutable configuration passed to [`super::WidgetTheme::avatar_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AvatarSpec<'a> {
    /// Optional named variant (`"default"`, `"subtle"`, `"primary"`, `"accent"`, `"bordered"`).
    pub variant: Option<&'a str>,
    /// Control size tier.
    pub size: ControlSize,
    /// Visual silhouette (`Circle` or `Rounded`).
    pub shape: AvatarShape,
}

/// Resolved visual style for [`crate::Avatar`] and [`crate::AvatarGroup`] badges.
#[derive(Clone, Debug, PartialEq)]
pub struct AvatarStyle {
    /// Outer diameter / side length.
    pub size: Pixels,
    /// Corner radius.
    pub radius: Pixels,
    /// Background fill behind initials or fallback icon.
    pub bg: Fill,
    /// Outer border thickness.
    pub border_width: Pixels,
    /// Outer border style.
    pub border_style: BorderStyle,
    /// Outer border color.
    pub border_color: Rgba,
    /// Overall avatar opacity.
    pub opacity: f32,
    /// Initials / icon foreground color.
    pub fallback_fg: Rgba,
    /// Initials font size.
    pub fallback_font_size: Pixels,
    /// Initials font weight.
    pub fallback_font_weight: u16,
    /// Fallback icon size.
    pub icon_size: Pixels,
    /// Image layer opacity.
    pub image_opacity: f32,
    /// Status indicator dot diameter.
    pub status_size: Pixels,
    /// Ring thickness around the status dot.
    pub status_ring_width: Pixels,
    /// Ring color separating the status dot from the avatar.
    pub status_ring_color: Rgba,
    /// Color for [`crate::AvatarStatus::Online`].
    pub status_online: Rgba,
    /// Color for [`crate::AvatarStatus::Busy`].
    pub status_busy: Rgba,
    /// Color for [`crate::AvatarStatus::Away`].
    pub status_away: Rgba,
    /// Color for [`crate::AvatarStatus::Offline`].
    pub status_offline: Rgba,
    /// Background fill for the `+N` overflow badge in [`crate::AvatarGroup`].
    pub overflow_bg: Fill,
    /// Foreground ink for the `+N` overflow badge.
    pub overflow_fg: Rgba,
    /// Font size for the `+N` overflow badge.
    pub overflow_font_size: Pixels,
    /// Font weight for the `+N` overflow badge.
    pub overflow_font_weight: u16,
    /// Separator ring width around overlapping group members.
    pub group_ring_width: Pixels,
    /// Separator ring color around overlapping group members.
    pub group_ring_color: Rgba,
}

impl AvatarStyle {
    /// Derives default [`AvatarStyle`] from `palette`.
    pub fn from_palette(palette: ThemePalette, _mode: ThemeMode, spec: AvatarSpec<'_>) -> Self {
        let (side, fallback_font_size, status_size, overflow_font_size) = match spec.size {
            ControlSize::Sm => (px(26.0), px(10.5), px(8.0), px(10.0)),
            ControlSize::Md => (px(34.0), px(13.0), px(10.0), px(12.0)),
            ControlSize::Lg => (px(44.0), px(16.0), px(12.0), px(13.5)),
        };
        let radius = match spec.shape {
            AvatarShape::Circle => px(999.0),
            AvatarShape::Rounded => px((side.get() * 0.24).clamp(6.0, 14.0)),
        };
        let icon_size = px((side.get() * 0.48).clamp(12.0, 24.0));

        let default_bg = color_mix(palette.surface, palette.foreground, 0.08);
        let (bg, border_width, border_color, fallback_fg) = match spec.variant {
            Some("subtle") => (
                palette.surface_sunken,
                px(1.0),
                palette.divider,
                palette.foreground_secondary,
            ),
            Some("primary") => (
                palette.primary_subtle,
                px(1.0),
                color_with_alpha(palette.primary, 0.35),
                palette.primary,
            ),
            Some("accent") => (
                color_with_alpha(palette.accent, 0.16),
                px(1.0),
                color_with_alpha(palette.accent, 0.35),
                palette.accent,
            ),
            Some("bordered") => (
                palette.surface,
                px(1.5),
                palette.border_strong,
                palette.foreground,
            ),
            _ => (
                default_bg,
                px(1.0),
                TRANSPARENT,
                palette.foreground_secondary,
            ),
        };

        Self {
            size: side,
            radius,
            bg: Fill::Solid(bg),
            border_width,
            border_style: if border_width.get() > 0.0 && border_color.alpha > 0 {
                BorderStyle::Solid
            } else {
                BorderStyle::None
            },
            border_color,
            opacity: 1.0,
            fallback_fg,
            fallback_font_size,
            fallback_font_weight: 600,
            icon_size,
            image_opacity: 1.0,
            status_size,
            status_ring_width: px(2.0),
            status_ring_color: palette.surface,
            status_online: palette.success,
            status_busy: palette.error,
            status_away: palette.warning,
            status_offline: palette.foreground_muted,
            overflow_bg: Fill::Solid(palette.surface_sunken),
            overflow_fg: palette.foreground_secondary,
            overflow_font_size,
            overflow_font_weight: 600,
            group_ring_width: px(2.0),
            group_ring_color: palette.surface,
        }
    }
}

// ============================================================================
// Skeleton
// ============================================================================

/// Immutable configuration passed to [`super::WidgetTheme::skeleton_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SkeletonSpec<'a> {
    /// Optional named variant (`"default"`, `"subtle"`).
    pub variant: Option<&'a str>,
    /// Control size tier.
    pub size: ControlSize,
}

/// Resolved visual style for a [`crate::Skeleton`] placeholder.
#[derive(Clone, Debug, PartialEq)]
pub struct SkeletonStyle {
    /// Vertical gap between stacked text lines.
    pub gap: Pixels,
    /// Corner radius for rectangular blocks.
    pub block_radius: Pixels,
    /// Height of each text placeholder line.
    pub line_height: Pixels,
    /// Corner radius of each text placeholder line.
    pub line_radius: Pixels,
    /// Resting fill color of the skeleton body.
    pub base_color: Rgba,
    /// Shimmer/pulse highlight color.
    pub highlight_color: Rgba,
    /// Overall opacity.
    pub opacity: f32,
}

impl SkeletonStyle {
    /// Derives default [`SkeletonStyle`] from `palette`.
    pub fn from_palette(palette: ThemePalette, _mode: ThemeMode, spec: SkeletonSpec<'_>) -> Self {
        let (gap, line_height, line_radius) = match spec.size {
            ControlSize::Sm => (px(6.0), px(10.0), px(5.0)),
            ControlSize::Md => (px(8.0), px(13.0), px(6.0)),
            ControlSize::Lg => (px(10.0), px(16.0), px(7.0)),
        };
        let hover_fill = color_mix(palette.surface, palette.foreground, 0.08);
        let (base_color, highlight_color) = match spec.variant {
            Some("subtle") => (palette.surface_sunken, hover_fill),
            _ => (hover_fill, palette.surface),
        };
        Self {
            gap,
            block_radius: px(8.0),
            line_height,
            line_radius,
            base_color,
            highlight_color,
            opacity: 1.0,
        }
    }
}

// ============================================================================
// EmptyState
// ============================================================================

/// Immutable configuration passed to [`super::WidgetTheme::empty_state_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EmptyStateSpec<'a> {
    /// Optional named variant (`"default"`, `"card"`, `"dashed"`).
    pub variant: Option<&'a str>,
    /// Control size tier.
    pub size: ControlSize,
}

/// Resolved visual style for an [`crate::EmptyState`] block.
#[derive(Clone, Debug, PartialEq)]
pub struct EmptyStateStyle {
    /// Outer container padding.
    pub padding: Edges<Pixels>,
    /// Vertical gap between icon, text stack, and actions row.
    pub gap: Pixels,
    /// Outer corner radius.
    pub radius: Pixels,
    /// Outer background fill.
    pub bg: Fill,
    /// Outer border thickness.
    pub border_width: Pixels,
    /// Outer border stroke style.
    pub border_style: BorderStyle,
    /// Outer border color.
    pub border_color: Rgba,
    /// Overall opacity.
    pub opacity: f32,
    /// Icon badge box width and height.
    pub icon_box_size: Pixels,
    /// Icon badge corner radius.
    pub icon_radius: Pixels,
    /// Icon badge background fill.
    pub icon_bg: Fill,
    /// Icon badge border thickness.
    pub icon_border_width: Pixels,
    /// Icon badge border color.
    pub icon_border_color: Rgba,
    /// Icon glyph color.
    pub icon_fg: Rgba,
    /// Icon glyph size.
    pub icon_glyph_size: Pixels,
    /// Title text color.
    pub title_fg: Rgba,
    /// Title font size.
    pub title_font_size: Pixels,
    /// Title font weight.
    pub title_font_weight: u16,
    /// Description text color.
    pub description_fg: Rgba,
    /// Description font size.
    pub description_font_size: Pixels,
    /// Description font weight.
    pub description_font_weight: u16,
    /// Gap between action buttons.
    pub actions_gap: Pixels,
}

impl EmptyStateStyle {
    /// Derives default [`EmptyStateStyle`] from `palette`.
    pub fn from_palette(palette: ThemePalette, _mode: ThemeMode, spec: EmptyStateSpec<'_>) -> Self {
        let (pad_x, pad_y, gap, icon_box, title_size, desc_size) = match spec.size {
            ControlSize::Sm => (px(18.0), px(20.0), px(10.0), px(36.0), px(14.0), px(12.0)),
            ControlSize::Md => (px(28.0), px(32.0), px(14.0), px(48.0), px(15.0), px(13.0)),
            ControlSize::Lg => (px(36.0), px(42.0), px(16.0), px(58.0), px(16.5), px(13.5)),
        };
        let (bg, border_width, border_style, border_color) = match spec.variant {
            Some("card") => (palette.surface, px(1.0), BorderStyle::Solid, palette.border),
            Some("dashed") => (
                palette.surface_sunken,
                px(1.0),
                BorderStyle::Dashed,
                palette.border_strong,
            ),
            _ => (TRANSPARENT, px(0.0), BorderStyle::None, TRANSPARENT),
        };
        Self {
            padding: Edges {
                top: pad_y,
                right: pad_x,
                bottom: pad_y,
                left: pad_x,
            },
            gap,
            radius: px(12.0),
            bg: Fill::Solid(bg),
            border_width,
            border_style,
            border_color,
            opacity: 1.0,
            icon_box_size: icon_box,
            icon_radius: px(icon_box.get() * 0.5),
            icon_bg: Fill::Solid(palette.surface_sunken),
            icon_border_width: px(1.0),
            icon_border_color: palette.divider,
            icon_fg: palette.foreground_secondary,
            icon_glyph_size: px((icon_box.get() * 0.45).clamp(16.0, 28.0)),
            title_fg: palette.foreground,
            title_font_size: title_size,
            title_font_weight: 600,
            description_fg: palette.foreground_secondary,
            description_font_size: desc_size,
            description_font_weight: 400,
            actions_gap: px(8.0),
        }
    }
}

// ============================================================================
// Breadcrumb
// ============================================================================

/// Immutable configuration passed to [`super::WidgetTheme::breadcrumb_style`] and
/// [`super::WidgetTheme::breadcrumb_item_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BreadcrumbSpec<'a> {
    /// Optional named variant (`"default"`, `"subtle"`).
    pub variant: Option<&'a str>,
    /// Control size tier.
    pub size: ControlSize,
}

/// Interactive state for a single [`crate::Breadcrumb`] segment or overflow trigger.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BreadcrumbItemState {
    /// Whether this segment represents the current (terminal) page.
    pub current: bool,
    /// Whether this segment is the collapsed overflow ellipsis trigger.
    pub ellipsis: bool,
    /// Whether the pointer is hovering over the segment.
    pub hovered: bool,
    /// Whether the segment is actively pressed or its overflow menu is open.
    pub pressed: bool,
    /// Whether keyboard focus-visible is active on the segment.
    pub focused: bool,
    /// Whether the segment or breadcrumb bar is disabled.
    pub disabled: bool,
}

/// Resolved container chrome style for a [`crate::Breadcrumb`] trail.
#[derive(Clone, Debug, PartialEq)]
pub struct BreadcrumbStyle {
    /// Horizontal gap between breadcrumb segments and separators.
    pub gap: Pixels,
    /// Overall trail opacity.
    pub opacity: f32,
    /// Separator glyph / text size.
    pub separator_size: Pixels,
    /// Separator foreground color.
    pub separator_fg: Rgba,
    /// Leading item icon size.
    pub icon_size: Pixels,
    /// Hover/press transition duration.
    pub transition_duration: Duration,
}

impl BreadcrumbStyle {
    /// Derives default [`BreadcrumbStyle`] from `palette`.
    pub fn from_palette(palette: ThemePalette, _mode: ThemeMode, spec: BreadcrumbSpec<'_>) -> Self {
        let (gap, separator_size, icon_size) = match spec.size {
            ControlSize::Sm => (px(2.0), px(11.0), px(12.0)),
            ControlSize::Md => (px(4.0), px(12.0), px(14.0)),
            ControlSize::Lg => (px(6.0), px(13.5), px(16.0)),
        };
        Self {
            gap,
            opacity: 1.0,
            separator_size,
            separator_fg: palette.foreground_muted,
            icon_size,
            transition_duration: Duration::from_millis(120),
        }
    }
}

/// Resolved visual style for an individual [`crate::Breadcrumb`] item, current label, or ellipsis.
#[derive(Clone, Debug, PartialEq)]
pub struct BreadcrumbItemStyle {
    /// Segment height.
    pub height: Pixels,
    /// Optional minimum width (used by the ellipsis button).
    pub min_width: Option<Pixels>,
    /// Horizontal inner padding.
    pub padding_x: Pixels,
    /// Gap between icon and label.
    pub gap: Pixels,
    /// Corner radius.
    pub radius: Pixels,
    /// Segment background fill.
    pub bg: Fill,
    /// Segment text & icon color.
    pub fg: Rgba,
    /// Label font size.
    pub font_size: Pixels,
    /// Label font weight.
    pub font_weight: u16,
    /// Segment opacity.
    pub opacity: f32,
    /// Keyboard focus ring.
    pub focus_ring: FocusRingStyle,
}

impl BreadcrumbItemStyle {
    /// Derives default [`BreadcrumbItemStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        _mode: ThemeMode,
        spec: BreadcrumbSpec<'_>,
        state: BreadcrumbItemState,
    ) -> Self {
        let (height, padding_x, font_size, ellipsis_font) = match spec.size {
            ControlSize::Sm => (px(22.0), px(5.0), px(12.0), px(12.0)),
            ControlSize::Md => (px(26.0), px(6.0), px(13.5), px(13.0)),
            ControlSize::Lg => (px(30.0), px(8.0), px(14.5), px(14.0)),
        };
        let hover_bg = color_mix(palette.surface, palette.foreground, 0.06);
        let pressed_bg = color_mix(palette.surface, palette.foreground, 0.11);

        let subtle = spec.variant == Some("subtle");
        let (bg, fg, font_weight, opacity) = if state.current {
            (TRANSPARENT, palette.foreground, 600, 1.0)
        } else if state.disabled {
            (TRANSPARENT, palette.foreground_disabled, 400, 0.6)
        } else if state.pressed {
            (
                pressed_bg,
                palette.foreground,
                if state.ellipsis { 500 } else { 400 },
                1.0,
            )
        } else if state.hovered {
            (
                hover_bg,
                palette.foreground,
                if state.ellipsis { 500 } else { 400 },
                1.0,
            )
        } else {
            let rest_fg = if subtle && !state.ellipsis {
                palette.foreground_muted
            } else {
                palette.foreground_secondary
            };
            (
                TRANSPARENT,
                rest_fg,
                if state.ellipsis { 500 } else { 400 },
                1.0,
            )
        };

        Self {
            height,
            min_width: state.ellipsis.then_some(height),
            padding_x,
            gap: px(5.0),
            radius: px(6.0),
            bg: Fill::Solid(bg),
            fg,
            font_size: if state.ellipsis {
                ellipsis_font
            } else {
                font_size
            },
            font_weight,
            opacity,
            focus_ring: if state.focused && !state.disabled {
                FocusRingStyle::solid(palette.focus_ring, px(2.0), px(2.0))
            } else {
                FocusRingStyle::NONE
            },
        }
    }
}

// ============================================================================
// Disclosure & Accordion
// ============================================================================

/// Immutable configuration passed to [`super::WidgetTheme::disclosure_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisclosureSpec<'a> {
    /// Optional named variant (`"default"`, `"ghost"`, `"card"`).
    pub variant: Option<&'a str>,
    /// Control size tier.
    pub size: ControlSize,
}

/// Interactive state for a [`crate::Disclosure`] or [`crate::Accordion`] item trigger.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DisclosureState {
    /// Whether the panel is expanded.
    pub open: bool,
    /// Whether the pointer is hovering over the trigger.
    pub hovered: bool,
    /// Whether the trigger is actively pressed.
    pub pressed: bool,
    /// Whether keyboard focus-visible is active on the trigger.
    pub focused: bool,
    /// Whether the item is disabled.
    pub disabled: bool,
}

/// Resolved visual style for a [`crate::Disclosure`] widget.
#[derive(Clone, Debug, PartialEq)]
pub struct DisclosureStyle {
    /// Outer container corner radius.
    pub root_radius: Pixels,
    /// Outer container background fill.
    pub root_bg: Fill,
    /// Optional GPU/CPU optical backdrop effect painted behind the disclosure container.
    pub root_backdrop: Option<SurfaceBackdrop>,
    /// Outer container border thickness.
    pub root_border_width: Pixels,
    /// Outer container border style.
    pub root_border_style: BorderStyle,
    /// Outer container border color.
    pub root_border_color: Rgba,
    /// Outer container vertical gap.
    pub root_gap: Pixels,
    /// Outer container shadows.
    pub root_shadows: Rc<[BoxShadow]>,
    /// Trigger height.
    pub trigger_height: Pixels,
    /// Trigger horizontal padding.
    pub trigger_padding_x: Pixels,
    /// Gap between chevron, icon, title, and extra slot.
    pub trigger_gap: Pixels,
    /// Trigger corner radius.
    pub trigger_radius: Pixels,
    /// Whether expanding flattens bottom trigger corners (`0px`) to join the content panel cleanly.
    pub flatten_trigger_bottom_when_open: bool,
    /// Trigger background fill.
    pub trigger_bg: Fill,
    /// Trigger opacity.
    pub trigger_opacity: f32,
    /// Trigger cursor.
    pub trigger_cursor: Cursor,
    /// Keyboard focus ring on the trigger.
    pub focus_ring: FocusRingStyle,
    /// Chevron indicator size.
    pub chevron_size: Pixels,
    /// Chevron indicator color.
    pub chevron_fg: Rgba,
    /// Leading icon size.
    pub icon_size: Pixels,
    /// Leading icon color.
    pub icon_fg: Rgba,
    /// Title text color.
    pub title_fg: Rgba,
    /// Title font size.
    pub title_font_size: Pixels,
    /// Title font weight.
    pub title_font_weight: u16,
    /// Content area horizontal padding.
    pub content_padding_x: Pixels,
    /// Content area vertical padding.
    pub content_padding_y: Pixels,
    /// Content area background fill.
    pub content_bg: Fill,
    /// Top divider color between trigger and content (transparent to hide).
    pub content_divider_color: Rgba,
    /// Content inherited text color.
    pub content_fg: Rgba,
    /// Content font size.
    pub content_font_size: Pixels,
}

impl DisclosureStyle {
    /// Derives default [`DisclosureStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        _mode: ThemeMode,
        spec: DisclosureSpec<'_>,
        state: DisclosureState,
    ) -> Self {
        let (trigger_h, trigger_px, trigger_gap, icon_sz, title_sz, content_p) = match spec.size {
            ControlSize::Sm => (px(32.0), px(10.0), px(6.0), px(14.0), px(13.0), px(10.0)),
            ControlSize::Md => (px(40.0), px(12.0), px(8.0), px(16.0), px(14.0), px(12.0)),
            ControlSize::Lg => (px(50.0), px(18.0), px(10.0), px(18.0), px(15.0), px(16.0)),
        };

        let (root_bg, root_bw, root_bc, divider_color) = match spec.variant {
            Some("ghost") => (TRANSPARENT, px(0.0), TRANSPARENT, TRANSPARENT),
            Some("card") => (
                palette.surface_raised,
                px(1.0),
                palette.border,
                palette.divider,
            ),
            _ => (palette.surface, px(1.0), palette.border, palette.divider),
        };

        let hover_bg = color_mix(palette.surface, palette.foreground, 0.05);
        let pressed_bg = color_mix(palette.surface, palette.foreground, 0.10);
        let trigger_bg = if state.disabled {
            TRANSPARENT
        } else if state.pressed {
            pressed_bg
        } else if state.hovered {
            hover_bg
        } else {
            TRANSPARENT
        };

        let chevron_fg = if !state.disabled && (state.hovered || state.open) {
            palette.foreground
        } else {
            palette.foreground_muted
        };

        Self {
            root_radius: px(8.0),
            root_bg: Fill::Solid(root_bg),
            root_backdrop: None,
            root_border_width: root_bw,
            root_border_style: if root_bw.get() > 0.0 {
                BorderStyle::Solid
            } else {
                BorderStyle::None
            },
            root_border_color: root_bc,
            root_gap: px(0.0),
            root_shadows: Rc::from([]),
            trigger_height: trigger_h,
            trigger_padding_x: trigger_px,
            trigger_gap,
            trigger_radius: px(8.0),
            flatten_trigger_bottom_when_open: spec.variant != Some("ghost"),
            trigger_bg: Fill::Solid(trigger_bg),
            trigger_opacity: if state.disabled { 0.45 } else { 1.0 },
            trigger_cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            focus_ring: if state.focused && !state.disabled {
                FocusRingStyle::solid(palette.focus_ring, px(2.0), px(2.0))
            } else {
                FocusRingStyle::NONE
            },
            chevron_size: icon_sz,
            chevron_fg,
            icon_size: icon_sz,
            icon_fg: palette.foreground_secondary,
            title_fg: palette.foreground,
            title_font_size: title_sz,
            title_font_weight: 500,
            content_padding_x: content_p,
            content_padding_y: content_p,
            content_bg: Fill::Solid(TRANSPARENT),
            content_divider_color: divider_color,
            content_fg: palette.foreground_secondary,
            content_font_size: title_sz,
        }
    }
}

/// Immutable configuration passed to [`super::WidgetTheme::accordion_style`] and
/// [`super::WidgetTheme::accordion_item_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AccordionSpec<'a> {
    /// Optional named variant (`"default"`, `"bordered"`, `"card"`, `"ghost"`).
    pub variant: Option<&'a str>,
    /// Control size tier.
    pub size: ControlSize,
}

/// Resolved container chrome style for an [`crate::Accordion`].
#[derive(Clone, Debug, PartialEq)]
pub struct AccordionStyle {
    /// Gap between accordion items.
    pub gap: Pixels,
    /// Outer container corner radius.
    pub radius: Pixels,
    /// Outer container background fill.
    pub bg: Fill,
    /// Optional GPU/CPU optical backdrop effect painted behind the accordion container.
    pub backdrop: Option<SurfaceBackdrop>,
    /// Outer container border thickness.
    pub border_width: Pixels,
    /// Outer container border style.
    pub border_style: BorderStyle,
    /// Outer container border color.
    pub border_color: Rgba,
    /// Whether the final item hides its bottom separator divider (e.g. inside an outer bordered frame).
    pub hide_last_divider: bool,
}

impl AccordionStyle {
    /// Derives default [`AccordionStyle`] from `palette`.
    pub fn from_palette(palette: ThemePalette, _mode: ThemeMode, spec: AccordionSpec<'_>) -> Self {
        match spec.variant {
            Some("bordered") => Self {
                gap: px(0.0),
                radius: px(8.0),
                bg: Fill::Solid(palette.surface),
                backdrop: None,
                border_width: px(1.0),
                border_style: BorderStyle::Solid,
                border_color: palette.border,
                hide_last_divider: true,
            },
            Some("card") => Self {
                gap: px(8.0),
                radius: px(0.0),
                bg: Fill::Solid(TRANSPARENT),
                backdrop: None,
                border_width: px(0.0),
                border_style: BorderStyle::None,
                border_color: TRANSPARENT,
                hide_last_divider: false,
            },
            Some("ghost") => Self {
                gap: px(2.0),
                radius: px(0.0),
                bg: Fill::Solid(TRANSPARENT),
                backdrop: None,
                border_width: px(0.0),
                border_style: BorderStyle::None,
                border_color: TRANSPARENT,
                hide_last_divider: false,
            },
            _ => Self {
                gap: px(0.0),
                radius: px(0.0),
                bg: Fill::Solid(TRANSPARENT),
                backdrop: None,
                border_width: px(0.0),
                border_style: BorderStyle::None,
                border_color: TRANSPARENT,
                hide_last_divider: false,
            },
        }
    }
}

/// Resolved visual style for a single [`crate::AccordionItem`].
#[derive(Clone, Debug, PartialEq)]
pub struct AccordionItemStyle {
    /// Item corner radius.
    pub item_radius: Pixels,
    /// Item background fill.
    pub item_bg: Fill,
    /// Optional GPU/CPU optical backdrop effect painted behind each accordion item.
    pub item_backdrop: Option<SurfaceBackdrop>,
    /// Full item border thickness (used by `"card"`).
    pub item_border_width: Pixels,
    /// Full item border style.
    pub item_border_style: BorderStyle,
    /// Border / bottom divider color.
    pub item_border_color: Rgba,
    /// Bottom separator thickness when `item_border_width == 0`.
    pub item_divider_width: Pixels,
    /// Item elevation shadows.
    pub item_shadows: Rc<[BoxShadow]>,
    /// Trigger height.
    pub trigger_height: Pixels,
    /// Trigger horizontal padding.
    pub trigger_padding_x: Pixels,
    /// Gap inside the trigger row.
    pub trigger_gap: Pixels,
    /// Trigger corner radius.
    pub trigger_radius: Pixels,
    /// Whether expanding flattens bottom trigger corners (`0px`) to join the content panel cleanly.
    pub flatten_trigger_bottom_when_open: bool,
    /// Trigger background fill.
    pub trigger_bg: Fill,
    /// Trigger opacity.
    pub trigger_opacity: f32,
    /// Trigger cursor.
    pub trigger_cursor: Cursor,
    /// Keyboard focus ring on the trigger.
    pub focus_ring: FocusRingStyle,
    /// Chevron indicator size.
    pub chevron_size: Pixels,
    /// Chevron indicator color.
    pub chevron_fg: Rgba,
    /// Leading icon size.
    pub icon_size: Pixels,
    /// Leading icon color.
    pub icon_fg: Rgba,
    /// Title text color.
    pub title_fg: Rgba,
    /// Title font size.
    pub title_font_size: Pixels,
    /// Title font weight.
    pub title_font_weight: u16,
    /// Content area horizontal padding.
    pub content_padding_x: Pixels,
    /// Content area vertical padding.
    pub content_padding_y: Pixels,
    /// Content area background fill.
    pub content_bg: Fill,
    /// Content & subtitle text color.
    pub content_fg: Rgba,
    /// Content & subtitle font size.
    pub content_font_size: Pixels,
}

impl AccordionItemStyle {
    /// Derives default [`AccordionItemStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        _mode: ThemeMode,
        spec: AccordionSpec<'_>,
        state: DisclosureState,
    ) -> Self {
        let (trigger_h, trigger_px, trigger_gap, icon_sz, title_sz, content_px, content_py) =
            match spec.size {
                ControlSize::Sm => (
                    px(34.0),
                    px(12.0),
                    px(8.0),
                    px(14.0),
                    px(13.0),
                    px(12.0),
                    px(8.0),
                ),
                ControlSize::Md => (
                    px(44.0),
                    px(16.0),
                    px(10.0),
                    px(16.0),
                    px(14.0),
                    px(16.0),
                    px(12.0),
                ),
                ControlSize::Lg => (
                    px(52.0),
                    px(20.0),
                    px(12.0),
                    px(18.0),
                    px(15.0),
                    px(20.0),
                    px(14.0),
                ),
            };

        let (item_radius, item_bg, item_bw, item_bc, item_divider_w, trigger_radius) =
            match spec.variant {
                Some("card") => (
                    px(8.0),
                    palette.surface_raised,
                    px(1.0),
                    palette.border,
                    px(0.0),
                    px(8.0),
                ),
                Some("ghost") => (px(8.0), TRANSPARENT, px(0.0), TRANSPARENT, px(0.0), px(8.0)),
                _ => (
                    px(0.0),
                    TRANSPARENT,
                    px(0.0),
                    palette.divider,
                    px(1.0),
                    px(0.0),
                ),
            };

        let hover_bg = color_mix(palette.surface, palette.foreground, 0.05);
        let pressed_bg = color_mix(palette.surface, palette.foreground, 0.10);
        let trigger_bg = if state.disabled {
            TRANSPARENT
        } else if state.pressed {
            pressed_bg
        } else if state.hovered {
            hover_bg
        } else {
            TRANSPARENT
        };

        let chevron_fg = if !state.disabled && (state.hovered || state.open) {
            palette.foreground
        } else {
            palette.foreground_muted
        };

        Self {
            item_radius,
            item_bg: Fill::Solid(item_bg),
            item_backdrop: None,
            item_border_width: item_bw,
            item_border_style: if item_bw.get() > 0.0 {
                BorderStyle::Solid
            } else {
                BorderStyle::None
            },
            item_border_color: item_bc,
            item_divider_width: item_divider_w,
            item_shadows: Rc::from([]),
            trigger_height: trigger_h,
            trigger_padding_x: trigger_px,
            trigger_gap,
            trigger_radius,
            flatten_trigger_bottom_when_open: spec.variant == Some("card"),
            trigger_bg: Fill::Solid(trigger_bg),
            trigger_opacity: if state.disabled { 0.45 } else { 1.0 },
            trigger_cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            focus_ring: if state.focused && !state.disabled {
                FocusRingStyle::solid(palette.focus_ring, px(2.0), px(2.0))
            } else {
                FocusRingStyle::NONE
            },
            chevron_size: icon_sz,
            chevron_fg,
            icon_size: icon_sz,
            icon_fg: palette.foreground_secondary,
            title_fg: palette.foreground,
            title_font_size: title_sz,
            title_font_weight: 500,
            content_padding_x: content_px,
            content_padding_y: content_py,
            content_bg: Fill::Solid(TRANSPARENT),
            content_fg: palette.foreground_secondary,
            content_font_size: title_sz,
        }
    }
}

// ============================================================================
// Pagination
// ============================================================================

/// Immutable configuration passed to [`super::WidgetTheme::pagination_style`] and
/// [`super::WidgetTheme::pagination_item_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaginationSpec<'a> {
    /// Optional named variant (`"default"`, `"outlined"`, `"ghost"`, `"pill"`).
    pub variant: Option<&'a str>,
    /// Control size tier.
    pub size: ControlSize,
}

/// Logical slot kind for a [`crate::Pagination`] item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaginationItemKind {
    /// Inactive numbered page button.
    Page,
    /// Currently selected page button.
    ActivePage,
    /// First / previous / next / last navigation icon button.
    NavButton,
    /// Collapsed jump ellipsis button (`...`).
    Ellipsis,
}

/// Interactive state for a single [`crate::Pagination`] button or ellipsis.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaginationItemState {
    /// Whether the pointer is hovering over the item.
    pub hovered: bool,
    /// Whether the item is actively pressed.
    pub pressed: bool,
    /// Whether keyboard focus-visible is active on the item.
    pub focused: bool,
    /// Whether the item or pagination bar is disabled.
    pub disabled: bool,
}

/// Resolved container chrome style for [`crate::Pagination`].
#[derive(Clone, Debug, PartialEq)]
pub struct PaginationStyle {
    /// Gap between pagination controls.
    pub gap: Pixels,
    /// Navigation chevron icon size.
    pub icon_size: Pixels,
    /// Summary / total range text color.
    pub summary_fg: Rgba,
    /// Disabled summary text color.
    pub summary_disabled_fg: Rgba,
    /// Summary text font size.
    pub summary_font_size: Pixels,
    /// Control height applied to embedded page-size `Select` and quick-jumper `NumberInput`.
    pub control_height: Pixels,
    /// Overall bar opacity.
    pub opacity: f32,
    /// Transition duration for nav/item hover & focus.
    pub transition_duration: Duration,
}

impl PaginationStyle {
    /// Derives default [`PaginationStyle`] from `palette`.
    pub fn from_palette(palette: ThemePalette, _mode: ThemeMode, spec: PaginationSpec<'_>) -> Self {
        let (gap, control_height, summary_font_size, icon_size) = match spec.size {
            ControlSize::Sm => (px(4.0), px(24.0), px(12.0), px(13.0)),
            ControlSize::Md => (px(6.0), px(30.0), px(12.5), px(14.0)),
            ControlSize::Lg => (px(8.0), px(36.0), px(13.5), px(15.0)),
        };
        Self {
            gap,
            icon_size,
            summary_fg: palette.foreground_secondary,
            summary_disabled_fg: palette.foreground_disabled,
            summary_font_size,
            control_height,
            opacity: 1.0,
            transition_duration: Duration::from_millis(120),
        }
    }
}

/// Resolved visual style for an individual [`crate::Pagination`] button or ellipsis.
#[derive(Clone, Debug, PartialEq)]
pub struct PaginationItemStyle {
    /// Optional fixed width (set for nav icon buttons).
    pub width: Option<Pixels>,
    /// Minimum button width.
    pub min_width: Pixels,
    /// Button height.
    pub height: Pixels,
    /// Horizontal padding.
    pub padding_x: Pixels,
    /// Corner radius.
    pub radius: Pixels,
    /// Border thickness.
    pub border_width: Pixels,
    /// Border stroke style.
    pub border_style: BorderStyle,
    /// Border color.
    pub border_color: Rgba,
    /// Background fill.
    pub bg: Fill,
    /// Foreground text / icon color.
    pub fg: Rgba,
    /// Font size.
    pub font_size: Pixels,
    /// Font weight.
    pub font_weight: u16,
    /// Item opacity.
    pub opacity: f32,
    /// Keyboard focus ring.
    pub focus_ring: FocusRingStyle,
}

impl PaginationItemStyle {
    /// Derives default [`PaginationItemStyle`] from `palette`.
    pub fn from_palette(
        palette: ThemePalette,
        _mode: ThemeMode,
        spec: PaginationSpec<'_>,
        kind: PaginationItemKind,
        state: PaginationItemState,
    ) -> Self {
        let (dim, pad_x, font_size, ellipsis_min_w) = match spec.size {
            ControlSize::Sm => (px(24.0), px(6.0), px(12.0), px(22.0)),
            ControlSize::Md => (px(30.0), px(8.0), px(13.0), px(28.0)),
            ControlSize::Lg => (px(36.0), px(10.0), px(14.0), px(32.0)),
        };
        let radius = if spec.variant == Some("pill") {
            px(999.0)
        } else {
            px(6.0)
        };
        let hover_bg = color_mix(palette.surface, palette.foreground, 0.06);
        let pressed_bg = color_mix(palette.surface, palette.foreground, 0.11);
        let primary_hover = color_mix(palette.primary, palette.foreground, 0.12);

        let is_outlined = spec.variant == Some("outlined");
        let is_ghost = spec.variant == Some("ghost");

        let (bg, fg, border_color, font_weight, opacity) = match kind {
            PaginationItemKind::ActivePage => {
                let (base_bg, base_fg, base_bc, hov_bg, hov_bc) = if is_outlined {
                    (
                        palette.primary_subtle,
                        palette.primary,
                        palette.primary,
                        palette.primary_subtle,
                        primary_hover,
                    )
                } else if is_ghost {
                    (
                        palette.primary_subtle,
                        palette.primary,
                        TRANSPARENT,
                        palette.primary_subtle,
                        TRANSPARENT,
                    )
                } else {
                    (
                        palette.primary,
                        palette.on_primary,
                        palette.primary,
                        primary_hover,
                        primary_hover,
                    )
                };
                if state.disabled {
                    (base_bg, base_fg, base_bc, 600, 0.6)
                } else if state.hovered || state.pressed {
                    (hov_bg, base_fg, hov_bc, 600, 1.0)
                } else {
                    (base_bg, base_fg, base_bc, 600, 1.0)
                }
            }
            PaginationItemKind::NavButton => {
                let rest_bg = if is_outlined {
                    palette.surface
                } else {
                    TRANSPARENT
                };
                let rest_bc = if is_ghost {
                    TRANSPARENT
                } else if is_outlined {
                    palette.border
                } else {
                    palette.divider
                };
                if state.disabled {
                    (rest_bg, palette.foreground_disabled, rest_bc, 500, 0.45)
                } else if state.pressed {
                    (pressed_bg, palette.foreground, palette.border, 500, 1.0)
                } else if state.hovered {
                    (
                        hover_bg,
                        palette.foreground,
                        if is_ghost {
                            TRANSPARENT
                        } else {
                            palette.border
                        },
                        500,
                        1.0,
                    )
                } else {
                    (rest_bg, palette.foreground_secondary, rest_bc, 500, 1.0)
                }
            }
            PaginationItemKind::Ellipsis => {
                if state.disabled {
                    (
                        TRANSPARENT,
                        palette.foreground_disabled,
                        TRANSPARENT,
                        500,
                        0.5,
                    )
                } else if state.pressed {
                    (pressed_bg, palette.foreground, TRANSPARENT, 500, 1.0)
                } else if state.hovered {
                    (hover_bg, palette.foreground, TRANSPARENT, 500, 1.0)
                } else {
                    (TRANSPARENT, palette.foreground_muted, TRANSPARENT, 500, 1.0)
                }
            }
            PaginationItemKind::Page => {
                let rest_bg = if is_outlined {
                    palette.surface
                } else {
                    TRANSPARENT
                };
                let rest_bc = if is_outlined {
                    palette.border
                } else {
                    TRANSPARENT
                };
                if state.disabled {
                    (rest_bg, palette.foreground_disabled, rest_bc, 500, 0.55)
                } else if state.pressed {
                    (pressed_bg, palette.foreground, rest_bc, 500, 1.0)
                } else if state.hovered {
                    (hover_bg, palette.foreground, rest_bc, 500, 1.0)
                } else {
                    (rest_bg, palette.foreground_secondary, rest_bc, 500, 1.0)
                }
            }
        };

        let is_ellipsis = kind == PaginationItemKind::Ellipsis;
        let is_nav = kind == PaginationItemKind::NavButton;
        let border_width = if is_ellipsis { px(0.0) } else { px(1.0) };

        Self {
            width: is_nav.then_some(dim),
            min_width: if is_ellipsis { ellipsis_min_w } else { dim },
            height: dim,
            padding_x: if is_nav {
                px(0.0)
            } else if is_ellipsis {
                px(4.0)
            } else {
                pad_x
            },
            radius,
            border_width,
            border_style: if border_width.get() > 0.0 && border_color.alpha > 0 {
                BorderStyle::Solid
            } else {
                BorderStyle::None
            },
            border_color,
            bg: Fill::Solid(bg),
            fg,
            font_size,
            font_weight,
            opacity,
            focus_ring: if state.focused && !state.disabled {
                FocusRingStyle::solid(palette.focus_ring, px(2.0), px(2.0))
            } else {
                FocusRingStyle::NONE
            },
        }
    }
}

// ============================================================================
// ScrollArea & ThemedScrollbar
// ============================================================================

/// Immutable configuration passed to [`super::WidgetTheme::scroll_area_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScrollAreaSpec<'a> {
    /// Optional named variant (`"default"`, `"thin"`, `"classic"`).
    pub variant: Option<&'a str>,
    /// Control size tier.
    pub size: ControlSize,
}

/// Resolved visual style for [`crate::ScrollArea`] and [`crate::ThemedScrollbar`].
#[derive(Clone, Debug, PartialEq)]
pub struct ScrollAreaStyle {
    /// Outer shell background fill.
    pub shell_bg: Fill,
    /// Outer shell border thickness.
    pub shell_border_width: Pixels,
    /// Outer shell border style.
    pub shell_border_style: BorderStyle,
    /// Outer shell border color.
    pub shell_border_color: Rgba,
    /// Outer shell corner radius.
    pub shell_radius: Pixels,
    /// Inner viewport padding.
    pub viewport_padding: Edges<Pixels>,
    /// Scrollbar track thickness (gutter width / height).
    pub track_size: Pixels,
    /// Track cross-axis inset padding.
    pub track_padding: Pixels,
    /// Track corner radius.
    pub track_radius: Pixels,
    /// Resting track background color.
    pub track_bg: Rgba,
    /// Hovered/active track background color.
    pub track_hover_bg: Rgba,
    /// Resting thumb thickness.
    pub thumb_width_rest: Pixels,
    /// Hovered/dragging thumb thickness.
    pub thumb_width_active: Pixels,
    /// Minimum thumb length along the scroll axis.
    pub thumb_min_length: Pixels,
    /// Maximum thumb corner radius.
    pub thumb_radius: Pixels,
    /// Resting thumb color.
    pub thumb_bg_rest: Rgba,
    /// Hovered thumb color.
    pub thumb_bg_hover: Rgba,
    /// Dragged thumb color.
    pub thumb_bg_drag: Rgba,
    /// Corner square fill when both scrollbars are visible in gutter mode.
    pub corner_bg: Rgba,
}

impl ScrollAreaStyle {
    /// Derives default [`ScrollAreaStyle`] from `palette`.
    pub fn from_palette(palette: ThemePalette, _mode: ThemeMode, spec: ScrollAreaSpec<'_>) -> Self {
        let hover_fill = color_mix(palette.surface, palette.foreground, 0.08);
        let mut style = Self {
            shell_bg: Fill::Solid(TRANSPARENT),
            shell_border_width: px(0.0),
            shell_border_style: BorderStyle::None,
            shell_border_color: TRANSPARENT,
            shell_radius: px(0.0),
            viewport_padding: Edges::all(px(0.0)),
            track_size: px(10.0),
            track_padding: px(2.0),
            track_radius: px(5.0),
            track_bg: TRANSPARENT,
            track_hover_bg: color_with_alpha(hover_fill, 0.55),
            thumb_width_rest: px(4.0),
            thumb_width_active: px(6.0),
            thumb_min_length: px(24.0),
            thumb_radius: px(4.0),
            thumb_bg_rest: color_with_alpha(palette.foreground_muted, 0.42),
            thumb_bg_hover: color_with_alpha(palette.foreground_muted, 0.72),
            thumb_bg_drag: color_with_alpha(palette.primary, 0.85),
            corner_bg: TRANSPARENT,
        };

        match spec.size {
            ControlSize::Sm => {
                style.track_size = px(8.0);
                style.track_padding = px(1.5);
                style.track_radius = px(4.0);
                style.thumb_width_rest = px(3.0);
                style.thumb_width_active = px(5.0);
                style.thumb_min_length = px(20.0);
                style.thumb_radius = px(3.0);
            }
            ControlSize::Md => {}
            ControlSize::Lg => {
                style.track_size = px(12.0);
                style.track_padding = px(2.0);
                style.track_radius = px(6.0);
                style.thumb_width_rest = px(5.0);
                style.thumb_width_active = px(8.0);
                style.thumb_min_length = px(28.0);
                style.thumb_radius = px(5.0);
            }
        }

        match spec.variant {
            Some("thin") => {
                style.track_size = px(8.0);
                style.track_padding = px(1.5);
                style.track_radius = px(4.0);
                style.thumb_width_rest = px(3.0);
                style.thumb_width_active = px(5.0);
                style.thumb_min_length = px(20.0);
                style.thumb_radius = px(3.0);
            }
            Some("classic") => {
                style.track_size = px(12.0);
                style.track_padding = px(2.0);
                style.track_radius = px(6.0);
                style.track_bg = color_with_alpha(hover_fill, 0.45);
                style.track_hover_bg = color_with_alpha(hover_fill, 0.85);
                style.thumb_width_rest = px(6.0);
                style.thumb_width_active = px(8.0);
                style.thumb_min_length = px(28.0);
            }
            _ => {}
        }

        style
    }
}

// ============================================================================
// SplitPane
// ============================================================================

/// Immutable configuration passed to [`super::WidgetTheme::split_pane_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SplitPaneSpec<'a> {
    /// Optional named variant (`"default"`, `"ghost"`, `"grip"`).
    pub variant: Option<&'a str>,
}

/// Resolved visual style for a [`crate::SplitPane`] container and resize sash.
#[derive(Clone, Debug, PartialEq)]
pub struct SplitPaneStyle {
    /// Root container background fill.
    pub root_bg: Fill,
    /// First pane background fill.
    pub first_bg: Fill,
    /// Second pane background fill.
    pub second_bg: Fill,
    /// Resting handle layout thickness (1px default).
    pub handle_thickness: Pixels,
    /// Hovered/active handle visual bar thickness.
    pub handle_active_thickness: Pixels,
    /// Resting handle bar color.
    pub handle_rest_bg: Rgba,
    /// Hovered handle bar color.
    pub handle_hover_bg: Rgba,
    /// Dragged/pressed handle bar color.
    pub handle_pressed_bg: Rgba,
    /// Focused handle bar color.
    pub handle_focus_bg: Rgba,
    /// Keyboard focus outline color on the sash.
    pub handle_focus_ring: Rgba,
    /// Disabled sash opacity.
    pub handle_disabled_opacity: f32,
    /// Whether the center grip pill is drawn on the resize sash.
    pub show_grip: bool,
    /// Grip pill thickness.
    pub grip_thickness: Pixels,
    /// Grip pill length along the split axis.
    pub grip_length: Pixels,
    /// Grip pill corner radius.
    pub grip_radius: Pixels,
    /// Resting grip pill color.
    pub grip_rest_bg: Rgba,
    /// Hovered grip pill color.
    pub grip_hover_bg: Rgba,
    /// Dragged/pressed grip pill color.
    pub grip_pressed_bg: Rgba,
}

impl SplitPaneStyle {
    /// Derives default [`SplitPaneStyle`] from `palette`.
    pub fn from_palette(palette: ThemePalette, _mode: ThemeMode, spec: SplitPaneSpec<'_>) -> Self {
        let hover_bg = color_mix(palette.surface, palette.foreground, 0.06);
        let pressed_bg = color_mix(palette.surface, palette.foreground, 0.11);

        let mut style = Self {
            root_bg: Fill::Solid(TRANSPARENT),
            first_bg: Fill::Solid(TRANSPARENT),
            second_bg: Fill::Solid(TRANSPARENT),
            handle_thickness: px(1.0),
            handle_active_thickness: px(3.0),
            handle_rest_bg: palette.border,
            handle_hover_bg: palette.primary,
            handle_pressed_bg: palette.primary,
            handle_focus_bg: palette.focus_ring,
            handle_focus_ring: palette.focus_ring,
            handle_disabled_opacity: 0.45,
            show_grip: false,
            grip_thickness: px(4.0),
            grip_length: px(28.0),
            grip_radius: px(2.0),
            grip_rest_bg: palette.border_strong,
            grip_hover_bg: palette.primary,
            grip_pressed_bg: palette.primary,
        };

        match spec.variant {
            Some("ghost") => {
                style.handle_rest_bg = TRANSPARENT;
            }
            Some("grip") => {
                style.show_grip = true;
                style.handle_thickness = px(6.0);
                style.handle_active_thickness = px(6.0);
                style.handle_rest_bg = palette.canvas;
                style.handle_hover_bg = hover_bg;
                style.handle_pressed_bg = pressed_bg;
            }
            _ => {}
        }

        style
    }
}

// ============================================================================
// TitleBar
// ============================================================================

/// Immutable configuration passed to [`super::WidgetTheme::title_bar_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TitleBarSpec<'a> {
    /// Optional named variant (`"default"`, `"transparent"`, `"compact"`).
    pub variant: Option<&'a str>,
    /// Control size tier.
    pub size: ControlSize,
    /// Effective target platform governing caption button geometry.
    pub platform: TitleBarPlatform,
}

/// Resolved visual style for a single window caption button inside [`crate::TitleBar`].
#[derive(Clone, Debug, PartialEq)]
pub struct TitleBarButtonStyle {
    /// Button width.
    pub width: Pixels,
    /// Button height.
    pub height: Pixels,
    /// Button corner radius.
    pub radius: Pixels,
    /// Resting background fill.
    pub bg_rest: Fill,
    /// Resting icon foreground color.
    pub fg_rest: Rgba,
    /// Hovered background fill.
    pub bg_hover: Fill,
    /// Hovered icon foreground color.
    pub fg_hover: Rgba,
    /// Pressed background fill.
    pub bg_pressed: Fill,
    /// Pressed icon foreground color.
    pub fg_pressed: Rgba,
}

/// Resolved visual style for a [`crate::TitleBar`] strip.
#[derive(Clone, Debug, PartialEq)]
pub struct TitleBarStyle {
    /// Total title bar height.
    pub height: Pixels,
    /// Title bar background fill.
    pub bg: Fill,
    /// Bottom hairline border thickness.
    pub border_width: Pixels,
    /// Bottom border style.
    pub border_style: BorderStyle,
    /// Bottom border color.
    pub border_color: Rgba,
    /// Left inner padding.
    pub padding_left: Pixels,
    /// Right inner padding (automatically collapsed to `0px` on Windows when controls are visible).
    pub padding_right: Pixels,
    /// Gap between top-level leading, center, trailing, and controls slots.
    pub gap: Pixels,
    /// Leading slot horizontal padding.
    pub leading_padding_x: Pixels,
    /// Leading slot inner gap.
    pub leading_gap: Pixels,
    /// Center slot horizontal padding.
    pub center_padding_x: Pixels,
    /// Center slot inner gap.
    pub center_gap: Pixels,
    /// Active window title text color.
    pub title_fg: Rgba,
    /// Inactive window title text color.
    pub title_muted_fg: Rgba,
    /// Title font size.
    pub title_font_size: Pixels,
    /// Title font weight.
    pub title_font_weight: u16,
    /// Trailing slot horizontal padding.
    pub trailing_padding_x: Pixels,
    /// Trailing slot inner gap.
    pub trailing_gap: Pixels,
    /// Window controls cluster horizontal padding.
    pub controls_padding_x: Pixels,
    /// Gap between caption buttons.
    pub controls_gap: Pixels,
    /// Minimize / maximize / restore caption button style.
    pub control_button: TitleBarButtonStyle,
    /// Close caption button style.
    pub close_button: TitleBarButtonStyle,
}

impl TitleBarStyle {
    /// Derives default [`TitleBarStyle`] from `palette`.
    pub fn from_palette(palette: ThemePalette, _mode: ThemeMode, spec: TitleBarSpec<'_>) -> Self {
        let is_compact = spec.variant == Some("compact") || spec.size == ControlSize::Sm;
        let is_lg = spec.size == ControlSize::Lg && spec.variant != Some("compact");
        let is_transparent = spec.variant == Some("transparent");
        let is_windows = spec.platform == TitleBarPlatform::Windows;

        let (height, pad_x, gap, title_size, btn_dim) = if is_compact {
            (px(34.0), px(6.0), px(6.0), px(12.0), px(24.0))
        } else if is_lg {
            (px(48.0), px(12.0), px(10.0), px(14.0), px(32.0))
        } else {
            (px(40.0), px(8.0), px(8.0), px(13.0), px(28.0))
        };

        let (bg, border_width, border_style, border_color) = if is_transparent {
            (TRANSPARENT, px(0.0), BorderStyle::None, TRANSPARENT)
        } else {
            (
                palette.surface,
                px(1.0),
                BorderStyle::Solid,
                palette.divider,
            )
        };

        let hover_bg = color_mix(palette.surface, palette.foreground, 0.06);
        let pressed_bg = color_mix(palette.surface, palette.foreground, 0.12);
        let error_pressed = color_mix(palette.error, palette.foreground, 0.14);

        let (btn_w, btn_h, btn_r, controls_px, controls_gap) = if is_windows {
            (
                px(46.0),
                px((height.get() - border_width.get()).max(0.0)),
                px(0.0),
                px(0.0),
                px(0.0),
            )
        } else {
            (btn_dim, btn_dim, px(6.0), px(4.0), px(4.0))
        };

        Self {
            height,
            bg: Fill::Solid(bg),
            border_width,
            border_style,
            border_color,
            padding_left: pad_x,
            padding_right: pad_x,
            gap,
            leading_padding_x: px(2.0),
            leading_gap: px(6.0),
            center_padding_x: px(4.0),
            center_gap: px(6.0),
            title_fg: palette.foreground,
            title_muted_fg: palette.foreground_muted,
            title_font_size: title_size,
            title_font_weight: 600,
            trailing_padding_x: px(2.0),
            trailing_gap: px(6.0),
            controls_padding_x: controls_px,
            controls_gap,
            control_button: TitleBarButtonStyle {
                width: btn_w,
                height: btn_h,
                radius: btn_r,
                bg_rest: Fill::Solid(TRANSPARENT),
                fg_rest: palette.foreground,
                bg_hover: Fill::Solid(hover_bg),
                fg_hover: palette.foreground,
                bg_pressed: Fill::Solid(pressed_bg),
                fg_pressed: palette.foreground,
            },
            close_button: TitleBarButtonStyle {
                width: btn_w,
                height: btn_h,
                radius: btn_r,
                bg_rest: Fill::Solid(TRANSPARENT),
                fg_rest: palette.foreground,
                bg_hover: Fill::Solid(palette.error),
                fg_hover: palette.on_primary,
                bg_pressed: Fill::Solid(error_pressed),
                fg_pressed: palette.on_primary,
            },
        }
    }
}

// ============================================================================
// ZoomView
// ============================================================================

/// Immutable configuration passed to [`super::WidgetTheme::zoom_view_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZoomViewSpec<'a> {
    /// Optional named variant (`"default"`, `"plain"`).
    pub variant: Option<&'a str>,
}

/// Resolved visual style for a [`crate::ZoomView`] viewport container.
#[derive(Clone, Debug, PartialEq)]
pub struct ZoomViewStyle {
    /// Viewport corner radius.
    pub radius: Pixels,
    /// Viewport background fill.
    pub bg: Fill,
    /// Viewport border thickness (`1px` default, `0px` for `"plain"`).
    pub border_width: Pixels,
    /// Viewport border stroke style.
    pub border_style: BorderStyle,
    /// Viewport border color.
    pub border_color: Rgba,
    /// Overall viewport opacity.
    pub opacity: f32,
    /// Keyboard focus ring style.
    pub focus_ring: FocusRingStyle,
}

impl ZoomViewStyle {
    /// Derives default [`ZoomViewStyle`] from `palette`.
    pub fn from_palette(palette: ThemePalette, _mode: ThemeMode, spec: ZoomViewSpec<'_>) -> Self {
        let mut style = Self {
            radius: px(12.0),
            bg: Fill::Solid(palette.surface_sunken),
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_color: palette.border,
            opacity: 1.0,
            focus_ring: FocusRingStyle::solid(palette.focus_ring, px(2.0), px(2.0)),
        };

        if spec.variant == Some("plain") {
            style.radius = px(0.0);
            style.bg = Fill::Solid(TRANSPARENT);
            style.border_width = px(0.0);
            style.border_style = BorderStyle::None;
            style.border_color = TRANSPARENT;
        }

        style
    }
}

//! Typed widget state, specification, and resolved style structs for Route C theming and
//! per-instance customization.
use std::{rc::Rc, time::Duration};

use solor::{
    AbsoluteLength, Checked, Edges, Fill, Length, Pixels, Rgba, StyleRefinement, Styled,
    Transition, px, rgb,
    style::{Background, BorderStyle, BoxShadow, Corners, Cursor, Transform},
};

use super::SurfaceBackdrop;
use crate::{
    components::interaction::FeedbackSpec,
    style::{ControlSize, FieldChrome, LabelPlacement},
};

const TRANSPARENT: Rgba = Rgba::new(0, 0, 0, 0);

/// Default monochrome ink used by minimal unstyled fallbacks when no [`super::WidgetTheme`] is provided.
const UNSTYLED_FG: Rgba = rgb(0x1f2328);
const UNSTYLED_MUTED: Rgba = rgb(0x656d76);
const UNSTYLED_BORDER: Rgba = rgb(0xcfd7de);
const UNSTYLED_BG: Rgba = rgb(0xffffff);
const UNSTYLED_HOVER_BG: Rgba = rgb(0xf3f4f6);
const UNSTYLED_PRESS_BG: Rgba = rgb(0xe5e7eb);
const UNSTYLED_ACCENT: Rgba = rgb(0x2563eb);
const UNSTYLED_ERROR: Rgba = rgb(0xdc2626);

/// Reusable focus ring styling applied via CSS-style `outline`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FocusRingStyle {
    /// Outline stroke style (`BorderStyle::None` hides the ring).
    pub style: BorderStyle,
    /// Outline thickness in logical pixels.
    pub width: Pixels,
    /// Gap between element border box and focus ring.
    pub offset: Pixels,
    /// Focus ring stroke color.
    pub color: Rgba,
}

impl FocusRingStyle {
    /// No visible focus ring.
    pub const NONE: Self = Self {
        style: BorderStyle::None,
        width: px(0.0),
        offset: px(0.0),
        color: TRANSPARENT,
    };

    /// Solid focus ring with the given color, width, and offset.
    pub const fn solid(color: Rgba, width: Pixels, offset: Pixels) -> Self {
        Self {
            style: BorderStyle::Solid,
            width,
            offset,
            color,
        }
    }
}

impl Default for FocusRingStyle {
    fn default() -> Self {
        Self::NONE
    }
}

// ============================================================================
// Button
// ============================================================================

/// Immutable structural specification passed to [`super::WidgetTheme::button_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ButtonSpec<'a> {
    /// Optional semantic or design-system variant name (for example `"primary"`, `"tonal"`, `"fab"`).
    pub variant: Option<&'a str>,
    /// Control size preset.
    pub size: ControlSize,
    /// Whether the button stretches to fill its container width.
    pub full_width: bool,
    /// Whether the button is marked as the default action.
    pub default_action: bool,
    /// Whether the button has a visible text label (false for icon-only buttons).
    pub has_label: bool,
    /// Whether the button has a leading or trailing icon.
    pub has_icon: bool,
}

/// Live interaction state of a [`crate::Button`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ButtonState {
    /// Pointer is hovering the button.
    pub hovered: bool,
    /// Primary pointer button or Space key is currently held down.
    pub pressed: bool,
    /// Button currently displays a keyboard focus-visible indicator.
    pub focused: bool,
    /// Button is currently in a toggled/selected state.
    pub selected: bool,
    /// Button is disabled and ignores user interaction.
    pub disabled: bool,
}

/// Complete resolved visual style for a [`crate::Button`] and its label/icon slots.
#[derive(Clone, Debug, PartialEq)]
pub struct ButtonStyle {
    /// Preferred width (`Length::Auto` sizes to content unless `full_width`).
    pub width: Length,
    /// Preferred height.
    pub height: Length,
    /// Minimum width constraint.
    pub min_width: Length,
    /// Minimum height constraint.
    pub min_height: Length,
    /// Inner content padding.
    pub padding: Edges<Pixels>,
    /// Spacing between icon, label, and leading/trailing slots.
    pub gap: Pixels,
    /// Corner radii (supports asymmetric or spring-morphed corners).
    pub radius: Corners<Pixels>,
    /// Container fill (solid color or gradient).
    pub bg: Fill,
    /// Optional GPU/CPU optical backdrop effect (e.g. Liquid Glass) painted behind content.
    pub backdrop: Option<SurfaceBackdrop>,
    /// Border thickness.
    pub border_width: Pixels,
    /// Border stroke style.
    pub border_style: BorderStyle,
    /// Border fill (solid color or gradient).
    pub border_fill: Fill,
    /// Elevation shadows.
    pub shadows: Rc<[BoxShadow]>,
    /// Whole-button opacity.
    pub opacity: f32,
    /// Optional 2D transforms (e.g. subtle press scale).
    pub transform: Rc<[Transform]>,
    /// Focus-visible outline ring.
    pub focus_ring: FocusRingStyle,
    /// Pointer cursor.
    pub cursor: Cursor,
    /// Label text color.
    pub label_color: Rgba,
    /// Label font size.
    pub label_size: Pixels,
    /// Label font weight (100..=900).
    pub label_weight: u16,
    /// Monochrome icon tint color.
    pub icon_color: Rgba,
    /// Monochrome icon extent.
    pub icon_size: Pixels,
    /// Optional interactive state-layer / ink-ripple specification (default inactive).
    pub feedback: FeedbackSpec,
    /// Optional custom corner-radius transition (e.g. Material 3 Expressive spring morph).
    pub shape_transition: Option<Transition>,
}

impl ButtonStyle {
    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(spec: ButtonSpec<'_>, state: ButtonState) -> Self {
        let (height, pad_x, font_size) = match spec.size {
            ControlSize::Sm => (px(28.0), px(10.0), px(12.5)),
            ControlSize::Md => (px(34.0), px(14.0), px(14.0)),
            ControlSize::Lg => (px(42.0), px(18.0), px(15.5)),
        };
        let is_primary = spec.variant == Some("primary") || spec.variant == Some("filled");
        let is_destructive = spec.variant == Some("destructive");
        let is_text = spec.variant == Some("text") || spec.variant == Some("link");

        let (bg, fg, border_color) = if is_primary {
            (UNSTYLED_ACCENT, UNSTYLED_BG, TRANSPARENT)
        } else if is_destructive {
            (UNSTYLED_ERROR, UNSTYLED_BG, TRANSPARENT)
        } else if is_text {
            let bg = if state.pressed {
                UNSTYLED_PRESS_BG
            } else if state.hovered {
                UNSTYLED_HOVER_BG
            } else {
                TRANSPARENT
            };
            (bg, UNSTYLED_FG, TRANSPARENT)
        } else {
            let bg = if state.disabled {
                UNSTYLED_HOVER_BG
            } else if state.pressed {
                UNSTYLED_PRESS_BG
            } else if state.hovered || state.selected {
                UNSTYLED_HOVER_BG
            } else {
                UNSTYLED_BG
            };
            (bg, UNSTYLED_FG, UNSTYLED_BORDER)
        };

        Self {
            width: if spec.full_width {
                solor::percent(100.0)
            } else {
                Length::Auto
            },
            height: height.into(),
            min_width: Length::Auto,
            min_height: Length::Auto,
            padding: Edges {
                top: px(0.0),
                right: pad_x,
                bottom: px(0.0),
                left: pad_x,
            },
            gap: px(8.0),
            radius: Corners::all(px(6.0)),
            bg: Fill::Solid(bg),
            backdrop: None,
            border_width: if border_color.alpha > 0 {
                px(1.0)
            } else {
                px(0.0)
            },
            border_style: if spec.variant == Some("dashed") {
                BorderStyle::Dashed
            } else {
                BorderStyle::Solid
            },
            border_fill: Fill::Solid(border_color),
            shadows: Rc::from([]),
            opacity: if state.disabled { 0.45 } else { 1.0 },
            transform: Rc::from([]),
            focus_ring: if state.focused && !state.disabled {
                FocusRingStyle::solid(UNSTYLED_ACCENT, px(2.0), px(2.0))
            } else {
                FocusRingStyle::NONE
            },
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            label_color: fg,
            label_size: font_size,
            label_weight: 500,
            icon_color: fg,
            icon_size: px(16.0),
            feedback: FeedbackSpec::default(),
            shape_transition: None,
        }
    }

    /// Applies root container box, border, paint, shadow, focus ring, and cursor styles in one batch.
    pub fn apply_root(&self, style: StyleRefinement, full_width: bool) -> StyleRefinement {
        let mut s = style
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .w(self.width)
            .h(self.height)
            .min_w(self.min_width)
            .min_h(self.min_height)
            .pt(self.padding.top)
            .pr(self.padding.right)
            .pb(self.padding.bottom)
            .pl(self.padding.left)
            .gap(self.gap)
            .rounded_tl(self.radius.top_left)
            .rounded_tr(self.radius.top_right)
            .rounded_br(self.radius.bottom_right)
            .rounded_bl(self.radius.bottom_left)
            .bg(Background::Fixed(self.bg.clone()))
            .text_color(self.label_color)
            .text_size(self.label_size)
            .font_weight(self.label_weight)
            .border(self.border_width)
            .border_style(self.border_style)
            .border_fill(self.border_fill.clone())
            .shadow(self.shadows.clone())
            .opacity(self.opacity)
            .outline_style(self.focus_ring.style)
            .outline_width(self.focus_ring.width)
            .outline_offset(self.focus_ring.offset)
            .outline_color(self.focus_ring.color)
            .cursor(self.cursor);
        // Never wrap a live backdrop effect in a Draw::Group transform; scale foreground children instead.
        if self.backdrop.is_none() {
            s = s.transform(self.transform.clone());
        }
        if !full_width {
            s = s.flex_shrink(0.0);
        }
        s
    }

    /// Transform applied to foreground content when a backdrop effect avoids root `Draw::Group`.
    pub(crate) fn foreground_transform(&self) -> Rc<[Transform]> {
        let Some(backdrop) = &self.backdrop else {
            return Rc::from([]);
        };
        if (backdrop.scale - 1.0).abs() >= 1e-4 && backdrop.scale.is_finite() {
            Rc::from([Transform::Scale(backdrop.scale, backdrop.scale)])
        } else {
            self.transform.clone()
        }
    }

    /// Applies typography declarations for the label text node.
    pub fn apply_label(&self, style: StyleRefinement) -> StyleRefinement {
        let mut s = style
            .text_color(self.label_color)
            .text_size(self.label_size)
            .font_weight(self.label_weight);
        if self.backdrop.is_some() {
            s = s.transform(self.foreground_transform());
        }
        s
    }
}

// ============================================================================
// Card
// ============================================================================

/// Immutable specification passed to [`super::WidgetTheme::card_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CardSpec<'a> {
    /// Optional card variant (`"outlined"`, `"elevated"`, `"filled"`, or custom).
    pub variant: Option<&'a str>,
    /// Whether the card has an `on_press` interaction handler.
    pub interactive: bool,
}

/// Live interaction state of a [`crate::Card`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CardState {
    /// Whether the card is interactive (`on_press` attached).
    pub interactive: bool,
    /// Pointer is hovering the card.
    pub hovered: bool,
    /// Primary press is active on the card.
    pub pressed: bool,
    /// Keyboard focus-visible indicator is active.
    pub focused: bool,
    /// Card interaction is disabled.
    pub disabled: bool,
}

/// Complete resolved visual style for a [`crate::Card`] and its title/subtitle slots.
#[derive(Clone, Debug, PartialEq)]
pub struct CardStyle {
    /// Uniform or per-edge inner padding.
    pub padding: Edges<Pixels>,
    /// Vertical gap between header and body children.
    pub gap: Pixels,
    /// Corner radii.
    pub radius: Corners<Pixels>,
    /// Card surface background.
    pub bg: Fill,
    /// Optional GPU/CPU optical backdrop effect painted behind card content.
    pub backdrop: Option<SurfaceBackdrop>,
    /// Default body foreground color.
    pub fg: Rgba,
    /// Border thickness.
    pub border_width: Pixels,
    /// Border stroke style.
    pub border_style: BorderStyle,
    /// Border color/fill.
    pub border_fill: Fill,
    /// Elevation shadows.
    pub shadows: Rc<[BoxShadow]>,
    /// Card opacity.
    pub opacity: f32,
    /// Focus-visible outline ring.
    pub focus_ring: FocusRingStyle,
    /// Pointer cursor.
    pub cursor: Cursor,
    /// Title text color.
    pub title_color: Rgba,
    /// Title font size.
    pub title_size: Pixels,
    /// Title font weight.
    pub title_weight: u16,
    /// Subtitle text color.
    pub subtitle_color: Rgba,
    /// Subtitle font size.
    pub subtitle_size: Pixels,
    /// Subtitle font weight.
    pub subtitle_weight: u16,
    /// Optional state-layer / ink-ripple specification.
    pub feedback: FeedbackSpec,
}

impl CardStyle {
    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(spec: CardSpec<'_>, state: CardState) -> Self {
        let filled = spec.variant == Some("filled");
        let bg = if state.interactive && !state.disabled && state.pressed {
            UNSTYLED_PRESS_BG
        } else if filled {
            UNSTYLED_HOVER_BG
        } else {
            UNSTYLED_BG
        };
        let border_width = if filled { px(0.0) } else { px(1.0) };
        Self {
            padding: Edges::all(px(16.0)),
            gap: px(10.0),
            radius: Corners::all(px(10.0)),
            bg: Fill::Solid(bg),
            backdrop: None,
            fg: UNSTYLED_FG,
            border_width,
            border_style: BorderStyle::Solid,
            border_fill: Fill::Solid(if filled { TRANSPARENT } else { UNSTYLED_BORDER }),
            shadows: Rc::from([]),
            opacity: if state.disabled { 0.5 } else { 1.0 },
            focus_ring: if state.interactive && state.focused && !state.disabled {
                FocusRingStyle::solid(UNSTYLED_ACCENT, px(2.0), px(2.0))
            } else {
                FocusRingStyle::NONE
            },
            cursor: if !state.interactive {
                Cursor::Default
            } else if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            title_color: UNSTYLED_FG,
            title_size: px(15.0),
            title_weight: 600,
            subtitle_color: UNSTYLED_MUTED,
            subtitle_size: px(13.0),
            subtitle_weight: 400,
            feedback: FeedbackSpec::default(),
        }
    }

    /// Applies root card container styles in one batch.
    pub fn apply_root(&self, style: StyleRefinement) -> StyleRefinement {
        style
            .flex()
            .flex_col()
            .items_stretch()
            .overflow_hidden()
            .pt(self.padding.top)
            .pr(self.padding.right)
            .pb(self.padding.bottom)
            .pl(self.padding.left)
            .gap(self.gap)
            .rounded_tl(self.radius.top_left)
            .rounded_tr(self.radius.top_right)
            .rounded_br(self.radius.bottom_right)
            .rounded_bl(self.radius.bottom_left)
            .bg(Background::Fixed(self.bg.clone()))
            .text_color(self.fg)
            .border(self.border_width)
            .border_style(self.border_style)
            .border_fill(self.border_fill.clone())
            .shadow(self.shadows.clone())
            .opacity(self.opacity)
            .outline_style(self.focus_ring.style)
            .outline_width(self.focus_ring.width)
            .outline_offset(self.focus_ring.offset)
            .outline_color(self.focus_ring.color)
            .cursor(self.cursor)
    }

    /// Applies title typography in one batch.
    pub fn apply_title(&self, style: StyleRefinement) -> StyleRefinement {
        style
            .text_color(self.title_color)
            .text_size(self.title_size)
            .font_weight(self.title_weight)
    }

    /// Applies subtitle typography in one batch.
    pub fn apply_subtitle(&self, style: StyleRefinement) -> StyleRefinement {
        style
            .text_color(self.subtitle_color)
            .text_size(self.subtitle_size)
            .font_weight(self.subtitle_weight)
    }
}

// ============================================================================
// ListItem
// ============================================================================

/// Immutable specification passed to [`super::WidgetTheme::list_item_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListItemSpec<'a> {
    /// Optional custom variant name.
    pub variant: Option<&'a str>,
    /// Whether the item has an `on_press` handler.
    pub interactive: bool,
}

/// Live interaction state of a [`crate::ListItem`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ListItemState {
    /// Whether the row is interactive.
    pub interactive: bool,
    /// Row is currently selected.
    pub selected: bool,
    /// Pointer is hovering the row.
    pub hovered: bool,
    /// Primary press is active on the row.
    pub pressed: bool,
    /// Keyboard focus-visible indicator is active.
    pub focused: bool,
    /// Row is disabled.
    pub disabled: bool,
}

/// Complete resolved visual style for a [`crate::ListItem`] and its text lines.
#[derive(Clone, Debug, PartialEq)]
pub struct ListItemStyle {
    /// Minimum row height.
    pub min_height: Pixels,
    /// Inner row padding.
    pub padding: Edges<Pixels>,
    /// Gap between leading slot, text column, and trailing slot.
    pub gap: Pixels,
    /// Corner radii.
    pub radius: Corners<Pixels>,
    /// Row background fill.
    pub bg: Fill,
    /// Inherited foreground color.
    pub fg: Rgba,
    /// Whole-row opacity.
    pub opacity: f32,
    /// Focus-visible outline ring.
    pub focus_ring: FocusRingStyle,
    /// Pointer cursor.
    pub cursor: Cursor,
    /// Overline text color.
    pub overline_color: Rgba,
    /// Overline font size.
    pub overline_size: Pixels,
    /// Overline font weight.
    pub overline_weight: u16,
    /// Headline text color.
    pub headline_color: Rgba,
    /// Headline font size.
    pub headline_size: Pixels,
    /// Headline font weight.
    pub headline_weight: u16,
    /// Supporting text color.
    pub supporting_color: Rgba,
    /// Supporting font size.
    pub supporting_size: Pixels,
    /// Supporting font weight.
    pub supporting_weight: u16,
    /// Optional state-layer / ink-ripple specification.
    pub feedback: FeedbackSpec,
}

impl ListItemStyle {
    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(_spec: ListItemSpec<'_>, state: ListItemState) -> Self {
        let bg = if state.disabled {
            TRANSPARENT
        } else if state.selected {
            rgb(0xeaf3ff)
        } else if state.interactive && state.pressed {
            UNSTYLED_PRESS_BG
        } else if state.interactive && state.hovered {
            UNSTYLED_HOVER_BG
        } else {
            TRANSPARENT
        };
        let headline_color = if state.selected {
            UNSTYLED_ACCENT
        } else {
            UNSTYLED_FG
        };
        Self {
            min_height: px(44.0),
            padding: Edges {
                top: px(8.0),
                right: px(12.0),
                bottom: px(8.0),
                left: px(12.0),
            },
            gap: px(12.0),
            radius: Corners::all(px(8.0)),
            bg: Fill::Solid(bg),
            fg: headline_color,
            opacity: if state.disabled { 0.45 } else { 1.0 },
            focus_ring: if state.interactive && state.focused && !state.disabled {
                FocusRingStyle::solid(UNSTYLED_ACCENT, px(2.0), px(2.0))
            } else {
                FocusRingStyle::NONE
            },
            cursor: if !state.interactive {
                Cursor::Default
            } else if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            overline_color: UNSTYLED_MUTED,
            overline_size: px(11.0),
            overline_weight: 500,
            headline_color,
            headline_size: px(14.0),
            headline_weight: 500,
            supporting_color: UNSTYLED_MUTED,
            supporting_size: px(12.0),
            supporting_weight: 400,
            feedback: FeedbackSpec::default(),
        }
    }

    /// Applies root row container styles in one batch.
    pub fn apply_root(&self, style: StyleRefinement) -> StyleRefinement {
        style
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .min_h(self.min_height)
            .pt(self.padding.top)
            .pr(self.padding.right)
            .pb(self.padding.bottom)
            .pl(self.padding.left)
            .gap(self.gap)
            .rounded_tl(self.radius.top_left)
            .rounded_tr(self.radius.top_right)
            .rounded_br(self.radius.bottom_right)
            .rounded_bl(self.radius.bottom_left)
            .bg(Background::Fixed(self.bg.clone()))
            .text_color(self.fg)
            .opacity(self.opacity)
            .outline_style(self.focus_ring.style)
            .outline_width(self.focus_ring.width)
            .outline_offset(self.focus_ring.offset)
            .outline_color(self.focus_ring.color)
            .cursor(self.cursor)
    }

    /// Applies overline text style.
    pub fn apply_overline(&self, style: StyleRefinement) -> StyleRefinement {
        style
            .text_color(self.overline_color)
            .text_size(self.overline_size)
            .font_weight(self.overline_weight)
    }

    /// Applies headline text style.
    pub fn apply_headline(&self, style: StyleRefinement) -> StyleRefinement {
        style
            .text_color(self.headline_color)
            .text_size(self.headline_size)
            .font_weight(self.headline_weight)
    }

    /// Applies supporting text style.
    pub fn apply_supporting(&self, style: StyleRefinement) -> StyleRefinement {
        style
            .text_color(self.supporting_color)
            .text_size(self.supporting_size)
            .font_weight(self.supporting_weight)
    }
}

// ============================================================================
// Checkbox
// ============================================================================

/// Immutable specification passed to [`super::WidgetTheme::checkbox_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CheckboxSpec<'a> {
    /// Optional variant name (for example `"invalid"` or custom).
    pub variant: Option<&'a str>,
    /// Control size preset.
    pub size: ControlSize,
}

/// Live interaction state of a [`crate::Checkbox`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CheckboxState {
    /// Current checked/unchecked/mixed value.
    pub checked: Checked,
    /// Pointer is hovering the checkbox.
    pub hovered: bool,
    /// Primary press is active.
    pub pressed: bool,
    /// Keyboard focus-visible indicator is active.
    pub focused: bool,
    /// Validation error state.
    pub invalid: bool,
    /// Checkbox is disabled.
    pub disabled: bool,
}

impl Default for CheckboxState {
    fn default() -> Self {
        Self {
            checked: Checked::Unchecked,
            hovered: false,
            pressed: false,
            focused: false,
            invalid: false,
            disabled: false,
        }
    }
}

/// Complete resolved visual style for a [`crate::Checkbox`], its indicator box, mark, and label.
#[derive(Clone, Debug, PartialEq)]
pub struct CheckboxStyle {
    /// Gap between indicator box and label.
    pub gap: Pixels,
    /// Vertical padding around the checkbox row.
    pub padding_y: Pixels,
    /// Whole-control opacity.
    pub opacity: f32,
    /// Pointer cursor.
    pub cursor: Cursor,
    /// Indicator box width.
    pub indicator_width: Pixels,
    /// Indicator box height.
    pub indicator_height: Pixels,
    /// Indicator corner radius.
    pub indicator_radius: Pixels,
    /// Indicator fill.
    pub indicator_bg: Fill,
    /// Optional clear overhanging optical backdrop cap painted above the box and checkmark.
    pub cap_backdrop: Option<SurfaceBackdrop>,
    /// Indicator border width.
    pub indicator_border_width: Pixels,
    /// Indicator border style.
    pub indicator_border_style: BorderStyle,
    /// Indicator border color.
    pub indicator_border_color: Rgba,
    /// Indicator shadows.
    pub indicator_shadows: Rc<[BoxShadow]>,
    /// Focus-visible outline ring drawn around the indicator.
    pub focus_ring: FocusRingStyle,
    /// Check / indeterminate mark icon extent.
    pub mark_size: Pixels,
    /// Check / indeterminate mark icon tint.
    pub mark_color: Rgba,
    /// Label text color.
    pub label_color: Rgba,
    /// Label font size.
    pub label_size: Pixels,
    /// Label font weight.
    pub label_weight: u16,
    /// Optional state-layer / ink-ripple specification attached to the indicator.
    pub feedback: FeedbackSpec,
}

impl CheckboxStyle {
    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(spec: CheckboxSpec<'_>, state: CheckboxState) -> Self {
        let (box_size, mark_size, font_size, radius) = match spec.size {
            ControlSize::Sm => (px(16.0), px(10.0), px(12.5), px(3.0)),
            ControlSize::Md => (px(18.0), px(12.0), px(14.0), px(4.0)),
            ControlSize::Lg => (px(22.0), px(14.0), px(15.5), px(5.0)),
        };
        let active = !matches!(state.checked, Checked::Unchecked);
        let accent = if state.invalid {
            UNSTYLED_ERROR
        } else {
            UNSTYLED_ACCENT
        };
        let (bg, border) = if state.disabled {
            (
                if active {
                    UNSTYLED_BORDER
                } else {
                    UNSTYLED_HOVER_BG
                },
                UNSTYLED_BORDER,
            )
        } else if active {
            (accent, accent)
        } else {
            (
                UNSTYLED_BG,
                if state.invalid {
                    UNSTYLED_ERROR
                } else if state.hovered {
                    UNSTYLED_FG
                } else {
                    UNSTYLED_BORDER
                },
            )
        };
        Self {
            gap: px(8.0),
            padding_y: px(2.0),
            opacity: if state.disabled { 0.55 } else { 1.0 },
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            indicator_width: box_size,
            indicator_height: box_size,
            indicator_radius: radius,
            indicator_bg: Fill::Solid(bg),
            cap_backdrop: None,
            indicator_border_width: px(1.5),
            indicator_border_style: BorderStyle::Solid,
            indicator_border_color: border,
            indicator_shadows: Rc::from([]),
            focus_ring: if state.focused && !state.disabled {
                FocusRingStyle::solid(accent, px(2.0), px(2.0))
            } else {
                FocusRingStyle::NONE
            },
            mark_size,
            mark_color: UNSTYLED_BG,
            label_color: if state.disabled {
                UNSTYLED_MUTED
            } else {
                UNSTYLED_FG
            },
            label_size: font_size,
            label_weight: 400,
            feedback: FeedbackSpec::default(),
        }
    }

    /// Applies outer row styles in one batch.
    pub fn apply_root(&self, style: StyleRefinement) -> StyleRefinement {
        style
            .flex()
            .flex_row()
            .flex_shrink(0.0)
            .items_center()
            .gap(self.gap)
            .py(self.padding_y)
            .opacity(self.opacity)
            .cursor(self.cursor)
    }

    /// Applies indicator box styles in one batch.
    pub fn apply_indicator(&self, style: StyleRefinement) -> StyleRefinement {
        style
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink(0.0)
            .w(self.indicator_width)
            .h(self.indicator_height)
            .rounded(self.indicator_radius)
            .bg(Background::Fixed(self.indicator_bg.clone()))
            .border(self.indicator_border_width)
            .border_style(self.indicator_border_style)
            .border_color(self.indicator_border_color)
            .shadow(self.indicator_shadows.clone())
            .outline_style(self.focus_ring.style)
            .outline_width(self.focus_ring.width)
            .outline_offset(self.focus_ring.offset)
            .outline_color(self.focus_ring.color)
    }

    /// Applies label typography in one batch.
    pub fn apply_label(&self, style: StyleRefinement) -> StyleRefinement {
        style
            .text_color(self.label_color)
            .text_size(self.label_size)
            .font_weight(self.label_weight)
    }
}

// ============================================================================
// Switch
// ============================================================================

/// Immutable specification passed to [`super::WidgetTheme::switch_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SwitchSpec<'a> {
    /// Optional variant name (for example `"invalid"` or custom).
    pub variant: Option<&'a str>,
    /// Control size preset.
    pub size: ControlSize,
}

/// Live interaction state of a [`crate::Switch`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SwitchState {
    /// Logical checked/on state (reflects drag midpoint while dragging).
    pub checked: bool,
    /// Continuous normalized thumb position in `0.0..=1.0`.
    pub position: f32,
    /// Pointer is actively dragging the thumb.
    pub dragging: bool,
    /// Pointer is hovering the switch.
    pub hovered: bool,
    /// Primary press or Space key is held down.
    pub pressed: bool,
    /// Keyboard focus-visible indicator is active.
    pub focused: bool,
    /// Validation error state.
    pub invalid: bool,
    /// Switch is disabled.
    pub disabled: bool,
}

/// Complete resolved visual style for a [`crate::Switch`], its track, thumb, and label.
#[derive(Clone, Debug, PartialEq)]
pub struct SwitchStyle {
    /// Gap between track and label.
    pub gap: Pixels,
    /// Whole-control opacity.
    pub opacity: f32,
    /// Pointer cursor.
    pub cursor: Cursor,
    /// Track outer width.
    pub track_width: Pixels,
    /// Track outer height.
    pub track_height: Pixels,
    /// Horizontal padding inside the track.
    pub track_padding_x: Pixels,
    /// Vertical padding inside the track.
    pub track_padding_y: Pixels,
    /// Track corner radius.
    pub track_radius: Pixels,
    /// Track fill.
    pub track_bg: Fill,
    /// Optional GPU/CPU optical backdrop effect painted behind the track.
    pub track_backdrop: Option<SurfaceBackdrop>,
    /// Track border width.
    pub track_border_width: Pixels,
    /// Track border style.
    pub track_border_style: BorderStyle,
    /// Track border color.
    pub track_border_color: Rgba,
    /// Track shadows.
    pub track_shadows: Rc<[BoxShadow]>,
    /// Focus-visible outline ring drawn around the track.
    pub focus_ring: FocusRingStyle,
    /// Optional explicit thumb width (`None` auto-sizes to track inner height).
    pub thumb_width: Option<Pixels>,
    /// Optional explicit thumb height (`None` auto-sizes to track inner height).
    pub thumb_height: Option<Pixels>,
    /// Thumb fill.
    pub thumb_bg: Fill,
    /// Optional GPU/CPU optical backdrop effect painted inside the thumb.
    pub thumb_backdrop: Option<SurfaceBackdrop>,
    /// Optional spring-animated clear glass lens painted while pressing, dragging, or toggling.
    pub thumb_lens_backdrop: Option<SurfaceBackdrop>,
    /// Thumb border width.
    pub thumb_border_width: Pixels,
    /// Thumb border style.
    pub thumb_border_style: BorderStyle,
    /// Thumb border color.
    pub thumb_border_color: Rgba,
    /// Thumb shadows.
    pub thumb_shadows: Rc<[BoxShadow]>,
    /// Foreground color of optional inner thumb icon or text.
    pub thumb_fg: Rgba,
    /// Font size of optional inner thumb text.
    pub thumb_font_size: Pixels,
    /// Font weight of optional inner thumb text.
    pub thumb_font_weight: u16,
    /// Label text color.
    pub label_color: Rgba,
    /// Label font size.
    pub label_size: Pixels,
    /// Label font weight.
    pub label_weight: u16,
    /// Optional thumb resize spring transition.
    pub thumb_transition: Option<Transition>,
}

impl SwitchStyle {
    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(spec: SwitchSpec<'_>, state: SwitchState) -> Self {
        let (track_w, track_h, font_size) = match spec.size {
            ControlSize::Sm => (px(36.0), px(20.0), px(12.5)),
            ControlSize::Md => (px(44.0), px(24.0), px(14.0)),
            ControlSize::Lg => (px(52.0), px(28.0), px(15.5)),
        };
        let accent = if state.invalid {
            UNSTYLED_ERROR
        } else {
            UNSTYLED_ACCENT
        };
        let track_bg = if state.checked {
            accent
        } else if state.hovered && !state.disabled {
            UNSTYLED_MUTED
        } else {
            UNSTYLED_BORDER
        };
        Self {
            gap: px(8.0),
            opacity: if state.disabled { 0.45 } else { 1.0 },
            cursor: if state.disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            track_width: track_w,
            track_height: track_h,
            track_padding_x: px(2.0),
            track_padding_y: px(2.0),
            track_radius: px(999.0),
            track_bg: Fill::Solid(track_bg),
            track_backdrop: None,
            track_border_width: px(1.0),
            track_border_style: BorderStyle::Solid,
            track_border_color: if state.invalid {
                UNSTYLED_ERROR
            } else {
                TRANSPARENT
            },
            track_shadows: Rc::from([]),
            focus_ring: if state.focused && !state.disabled {
                FocusRingStyle::solid(accent, px(2.0), px(2.0))
            } else {
                FocusRingStyle::NONE
            },
            thumb_width: None,
            thumb_height: None,
            thumb_bg: Fill::Solid(UNSTYLED_BG),
            thumb_backdrop: None,
            thumb_lens_backdrop: None,
            thumb_border_width: px(0.0),
            thumb_border_style: BorderStyle::None,
            thumb_border_color: TRANSPARENT,
            thumb_shadows: Rc::from([]),
            thumb_fg: if state.checked {
                accent
            } else {
                UNSTYLED_MUTED
            },
            thumb_font_size: px(11.0),
            thumb_font_weight: 600,
            label_color: if state.disabled {
                UNSTYLED_MUTED
            } else {
                UNSTYLED_FG
            },
            label_size: font_size,
            label_weight: 400,
            thumb_transition: None,
        }
    }

    /// Computes resolved thumb width, height, left offset, and icon extent for `position`.
    pub fn resolved_thumb_metrics(&self, position: f32) -> (Pixels, Pixels, Pixels, Pixels) {
        let track_w = self.track_width.get();
        let track_h = self.track_height.get();
        let border = self.track_border_width.get();
        let pad_x = self.track_padding_x.get();
        let pad_y = self.track_padding_y.get();
        let inner_w = (track_w - 2.0 * (border + pad_x)).max(0.0);
        let inner_h = (track_h - 2.0 * (border + pad_y)).max(0.0);
        let fallback_thumb = inner_h.min(inner_w).max(8.0);
        let thumb_w = self
            .thumb_width
            .map_or(fallback_thumb, |w| w.get())
            .min(inner_w)
            .max(8.0);
        let thumb_h = self
            .thumb_height
            .map_or(fallback_thumb, |h| h.get())
            .min(track_h - 2.0 * border)
            .max(8.0);
        let travel = (inner_w - thumb_w).max(0.0);
        let thumb_left = px(travel * position.clamp(0.0, 1.0));
        let icon_size = px((thumb_w.min(thumb_h) * 0.62).max(8.0));
        (px(thumb_w), px(thumb_h), thumb_left, icon_size)
    }

    /// Applies outer row styles in one batch.
    pub fn apply_root(&self, style: StyleRefinement) -> StyleRefinement {
        style
            .flex()
            .flex_row()
            .flex_shrink(0.0)
            .items_center()
            .gap(self.gap)
            .opacity(self.opacity)
            .cursor(self.cursor)
    }

    /// Applies track box styles in one batch.
    pub fn apply_track(&self, style: StyleRefinement) -> StyleRefinement {
        style
            .flex()
            .flex_row()
            .items_center()
            .flex_shrink(0.0)
            .w(self.track_width)
            .h(self.track_height)
            .py(self.track_padding_y)
            .px(self.track_padding_x)
            .rounded(self.track_radius)
            .bg(Background::Fixed(self.track_bg.clone()))
            .border(self.track_border_width)
            .border_style(self.track_border_style)
            .border_color(self.track_border_color)
            .shadow(self.track_shadows.clone())
            .outline_style(self.focus_ring.style)
            .outline_width(self.focus_ring.width)
            .outline_offset(self.focus_ring.offset)
            .outline_color(self.focus_ring.color)
    }

    /// Applies thumb styles in one batch using continuous `position`.
    pub fn apply_thumb(&self, style: StyleRefinement, position: f32) -> StyleRefinement {
        let (thumb_w, thumb_h, thumb_left, _) = self.resolved_thumb_metrics(position);
        style
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink(0.0)
            .w(thumb_w)
            .h(thumb_h)
            .ml(thumb_left)
            .rounded(px(999.0))
            .bg(Background::Fixed(self.thumb_bg.clone()))
            .border(self.thumb_border_width)
            .border_style(self.thumb_border_style)
            .border_color(self.thumb_border_color)
            .shadow(self.thumb_shadows.clone())
            .text_color(self.thumb_fg)
            .text_size(self.thumb_font_size)
            .font_weight(self.thumb_font_weight)
    }

    /// Applies label typography in one batch.
    pub fn apply_label(&self, style: StyleRefinement) -> StyleRefinement {
        style
            .text_color(self.label_color)
            .text_size(self.label_size)
            .font_weight(self.label_weight)
    }
}

// ============================================================================
// TextInput / TextArea
// ============================================================================

/// Immutable specification passed to [`super::WidgetTheme::input_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputSpec<'a> {
    /// Optional variant name (for example `"outlined"`, `"filled"`, `"subtle"`, `"invalid"`, `"search_bar"`).
    pub variant: Option<&'a str>,
    /// Control size preset.
    pub size: ControlSize,
    /// Whether this field is a multiline [`crate::TextArea`].
    pub multiline: bool,
    /// Whether the field stretches to fill its container width.
    pub full_width: bool,
}

/// Live interaction state of a [`crate::TextInput`] or [`crate::TextArea`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InputState {
    /// Pointer is hovering the input frame.
    pub hovered: bool,
    /// Editable field currently holds keyboard focus.
    pub focused: bool,
    /// Keyboard focus-visible indicator is active.
    pub focus_visible: bool,
    /// Validation error state.
    pub invalid: bool,
    /// Field is disabled.
    pub disabled: bool,
    /// Field is read-only.
    pub read_only: bool,
}

/// Complete resolved visual style for [`crate::TextInput`] and [`crate::TextArea`].
#[derive(Clone, Debug, PartialEq)]
pub struct InputStyle {
    /// Preferred frame width.
    pub width: Length,
    /// Preferred frame height (`Length::Auto` for multiline `TextArea`).
    pub height: Length,
    /// Minimum width constraint.
    pub min_width: Length,
    /// Minimum height constraint.
    pub min_height: Length,
    /// Inner frame padding.
    pub padding: Edges<Pixels>,
    /// Horizontal gap between leading adornments, editable area, and trailing adornments.
    pub gap: Pixels,
    /// Corner radii (top corners vs bottom corners can differ, e.g. M3 Filled fields).
    pub radius: Corners<Pixels>,
    /// Frame fill.
    pub bg: Fill,
    /// Optional GPU/CPU optical backdrop effect painted behind input content.
    pub backdrop: Option<SurfaceBackdrop>,
    /// Border thickness.
    pub border_width: Pixels,
    /// Border stroke style.
    pub border_style: BorderStyle,
    /// Border fill.
    pub border_fill: Fill,
    /// Frame shadows.
    pub shadows: Rc<[BoxShadow]>,
    /// Whole-frame opacity.
    pub opacity: f32,
    /// Focus-visible outline ring.
    pub focus_ring: FocusRingStyle,
    /// Primary editable text color.
    pub text_color: Rgba,
    /// Primary editable font size.
    pub font_size: Pixels,
    /// Primary editable line height.
    pub line_height: Pixels,
    /// Primary editable font weight.
    pub font_weight: u16,
    /// Placeholder text color.
    pub placeholder_color: Rgba,
    /// Text selection highlight fill.
    pub selection_bg: Rgba,
    /// Caret color.
    pub caret_color: Rgba,
    /// Caret stroke width.
    pub caret_width: Pixels,
    /// Resting color of inline prefix/suffix/clear/password action buttons.
    pub action_fg: Rgba,
    /// Hovered color of inline action buttons.
    pub action_hover_fg: Rgba,
    /// Hovered background of inline action buttons.
    pub action_hover_bg: Rgba,
    /// Corner radius of inline action buttons.
    pub action_radius: Pixels,
    /// Multiline resize-grip resting color.
    pub resize_fg: Rgba,
    /// Multiline resize-grip hovered/active color.
    pub resize_active_fg: Rgba,
    /// Multiline scrollbar resting thumb color.
    pub scrollbar_thumb: Rgba,
    /// Multiline scrollbar hovered thumb color.
    pub scrollbar_thumb_hover: Rgba,
    /// Multiline scrollbar dragging thumb color.
    pub scrollbar_thumb_drag: Rgba,
    /// Multiline scrollbar hovered track fill.
    pub scrollbar_track_hover: Rgba,
    /// Structural container chrome (`Outlined` box vs `Filled` bottom indicator).
    pub chrome: FieldChrome,
    /// Label positioning (`Outside` header vs `Floating` inside/notched label).
    pub label_placement: LabelPlacement,
    /// Label text color.
    pub label_color: Rgba,
    /// Label font size when resting outside or floated.
    pub label_size: Pixels,
    /// Label font weight.
    pub label_weight: u16,
    /// Background color masking the top border behind an outlined floating label notch.
    pub label_bg: Rgba,
    /// Height of the bottom active indicator bar (e.g. `1px`/`2px` for M3 Filled, `0px` for Outlined).
    pub indicator_height: Pixels,
    /// Fill color of the bottom active indicator bar.
    pub indicator_color: Rgba,
}

impl InputStyle {
    /// Minimal unstyled fallback used when no [`super::WidgetTheme`] is provided.
    pub fn unstyled(spec: InputSpec<'_>, state: InputState) -> Self {
        let (height, pad_x, font_size, radius) = match spec.size {
            ControlSize::Sm => (px(28.0), px(10.0), px(12.5), px(6.0)),
            ControlSize::Md => (px(34.0), px(12.0), px(14.0), px(6.0)),
            ControlSize::Lg => (px(42.0), px(16.0), px(15.5), px(8.0)),
        };
        let is_search = spec.variant == Some("search_bar");
        let is_subtle = spec.variant == Some("subtle");
        let is_filled = spec.variant == Some("filled");
        let accent = if state.invalid {
            UNSTYLED_ERROR
        } else {
            UNSTYLED_ACCENT
        };
        let active_focus = !state.disabled && (state.focused || state.focus_visible);
        let border_color = if state.disabled {
            UNSTYLED_BORDER
        } else if state.invalid {
            UNSTYLED_ERROR
        } else if active_focus {
            UNSTYLED_ACCENT
        } else if is_subtle {
            TRANSPARENT
        } else if state.hovered {
            UNSTYLED_MUTED
        } else {
            UNSTYLED_BORDER
        };
        let bg = if state.disabled {
            UNSTYLED_HOVER_BG
        } else if is_subtle {
            if state.hovered {
                UNSTYLED_HOVER_BG
            } else {
                TRANSPARENT
            }
        } else if is_filled {
            UNSTYLED_HOVER_BG
        } else {
            UNSTYLED_BG
        };
        let width = if spec.full_width {
            solor::percent(100.0)
        } else if spec.multiline {
            px(320.0).into()
        } else {
            px(240.0).into()
        };
        let frame_h = if spec.multiline {
            Length::Auto
        } else if is_search {
            px(40.0).into()
        } else {
            height.into()
        };
        let pad_y = if spec.multiline { px(8.0) } else { px(0.0) };
        let line_height = px((font_size.get() * 1.45).round());

        Self {
            width,
            height: frame_h,
            min_width: px(120.0).into(),
            min_height: Length::Auto,
            padding: Edges {
                top: pad_y,
                right: pad_x,
                bottom: pad_y,
                left: pad_x,
            },
            gap: px(8.0),
            radius: Corners::all(radius),
            bg: Fill::Solid(bg),
            backdrop: None,
            border_width: if is_subtle && !state.invalid && !active_focus {
                px(0.0)
            } else {
                px(1.0)
            },
            border_style: BorderStyle::Solid,
            border_fill: Fill::Solid(border_color),
            shadows: Rc::from([]),
            opacity: if state.disabled { 0.65 } else { 1.0 },
            focus_ring: if active_focus {
                FocusRingStyle::solid(accent, px(2.0), px(1.0))
            } else {
                FocusRingStyle::NONE
            },
            text_color: if state.disabled {
                UNSTYLED_MUTED
            } else {
                UNSTYLED_FG
            },
            font_size,
            line_height,
            font_weight: 400,
            placeholder_color: UNSTYLED_MUTED,
            selection_bg: Rgba::new(37, 99, 235, 56),
            caret_color: accent,
            caret_width: px(1.5),
            action_fg: UNSTYLED_MUTED,
            action_hover_fg: UNSTYLED_FG,
            action_hover_bg: UNSTYLED_HOVER_BG,
            action_radius: px(4.0),
            resize_fg: UNSTYLED_MUTED,
            resize_active_fg: UNSTYLED_ACCENT,
            scrollbar_thumb: Rgba::new(101, 109, 118, 115),
            scrollbar_thumb_hover: Rgba::new(101, 109, 118, 185),
            scrollbar_thumb_drag: UNSTYLED_ACCENT,
            scrollbar_track_hover: Rgba::new(101, 109, 118, 36),
            chrome: FieldChrome::Outlined,
            label_placement: LabelPlacement::Outside,
            label_color: if state.disabled {
                UNSTYLED_MUTED
            } else if state.invalid {
                UNSTYLED_ERROR
            } else {
                UNSTYLED_MUTED
            },
            label_size: px(12.5),
            label_weight: 500,
            label_bg: UNSTYLED_BG,
            indicator_height: px(0.0),
            indicator_color: TRANSPARENT,
        }
    }

    /// Applies single-line input frame box/paint styles in one batch.
    pub fn apply_single_line_frame(
        &self,
        style: StyleRefinement,
        full_width: bool,
    ) -> StyleRefinement {
        let mut s = style
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .w(self.width)
            .h(self.height)
            .min_w(self.min_width)
            .min_h(self.min_height)
            .pt(self.padding.top)
            .pr(self.padding.right)
            .pb(self.padding.bottom)
            .pl(self.padding.left)
            .gap(self.gap)
            .rounded_tl(self.radius.top_left)
            .rounded_tr(self.radius.top_right)
            .rounded_br(self.radius.bottom_right)
            .rounded_bl(self.radius.bottom_left)
            .bg(Background::Fixed(self.bg.clone()))
            .border(self.border_width)
            .border_style(self.border_style)
            .border_fill(self.border_fill.clone())
            .shadow(self.shadows.clone())
            .opacity(self.opacity)
            .outline_style(self.focus_ring.style)
            .outline_width(self.focus_ring.width)
            .outline_offset(self.focus_ring.offset)
            .outline_color(self.focus_ring.color);
        if !full_width {
            s = s.flex_shrink(0.0);
        }
        s
    }

    /// Applies multiline `TextArea` frame paint/border styles in one batch (dimensions are applied
    /// alongside resize overrides).
    pub fn apply_multiline_frame(
        &self,
        style: StyleRefinement,
        full_width: bool,
        rows: usize,
    ) -> StyleRefinement {
        let default_h = match self.height {
            Length::Auto => {
                let rows = rows.max(1) as f32;
                let total = self.line_height * rows
                    + self.padding.top
                    + self.padding.bottom
                    + self.border_width * 2.0;
                Length::from(total)
            }
            explicit => explicit,
        };
        let mut s = style
            .relative()
            .flex()
            .flex_row()
            .items_stretch()
            .w(self.width)
            .h(default_h)
            .min_w(self.min_width)
            .min_h(self.min_height)
            .rounded_tl(self.radius.top_left)
            .rounded_tr(self.radius.top_right)
            .rounded_br(self.radius.bottom_right)
            .rounded_bl(self.radius.bottom_left)
            .bg(Background::Fixed(self.bg.clone()))
            .border(self.border_width)
            .border_style(self.border_style)
            .border_fill(self.border_fill.clone())
            .shadow(self.shadows.clone())
            .opacity(self.opacity)
            .outline_style(self.focus_ring.style)
            .outline_width(self.focus_ring.width)
            .outline_offset(self.focus_ring.offset)
            .outline_color(self.focus_ring.color);
        if !full_width {
            s = s.flex_shrink(0.0);
        }
        s
    }

    /// Applies editable text typography, selection, and caret styles in one batch.
    pub fn apply_editable_text(&self, style: StyleRefinement, multiline: bool) -> StyleRefinement {
        let mut s = style
            .w_full()
            .text_color(self.text_color)
            .text_size(AbsoluteLength::from(self.font_size))
            .font_weight(self.font_weight)
            .selection_color(self.selection_bg)
            .caret_color(self.caret_color)
            .caret_width(AbsoluteLength::from(self.caret_width));
        if multiline {
            s = s.line_height(Length::from(self.line_height));
        }
        s
    }

    /// Applies placeholder text typography in one batch.
    pub fn apply_placeholder(&self, style: StyleRefinement, multiline: bool) -> StyleRefinement {
        let mut s = style
            .text_color(self.placeholder_color)
            .text_size(AbsoluteLength::from(self.font_size))
            .font_weight(self.font_weight);
        if multiline {
            s = s.w_full().line_height(Length::from(self.line_height));
        } else {
            s = s.whitespace_nowrap();
        }
        s
    }
}

/// Default transition timing used by widgets unless overridden or reduced motion is active.
pub const DEFAULT_TRANSITION_DURATION: Duration = Duration::from_millis(140);

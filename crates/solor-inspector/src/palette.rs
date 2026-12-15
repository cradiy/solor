//! Configurable DevTools chrome palettes and box-model highlight colors.
use solor::{Rgba, rgb, rgba};

/// Visual palette used by [`crate::InspectorHost`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InspectorPalette {
    /// Main panel surface background.
    pub surface: Rgba,
    /// Toolbar, breadcrumb, and footer bar background.
    pub chrome: Rgba,
    /// Elevated subtle fill (input boxes, section headers, pills).
    pub surface_elevated: Rgba,
    /// Hairline separator and border color.
    pub border: Rgba,
    /// Primary text foreground.
    pub text: Rgba,
    /// Secondary muted text (dimensions, IDs, labels).
    pub muted: Rgba,
    /// Accent color for active toggles, focus, and selected rows.
    pub accent: Rgba,
    /// Foreground text painted on top of [`Self::accent`].
    pub on_accent: Rgba,
    /// Selected row background in the Elements tree.
    pub selected_row: Rgba,
    /// Hovered row background in the Elements tree.
    pub hovered_row: Rgba,
    /// Search match highlight tint in the Elements tree.
    pub match_row: Rgba,
    /// Syntax color for element tag names (`<div`, `<text`).
    pub tag_color: Rgba,
    /// Syntax color for semantic roles (`[Button]`, `[Slider]`).
    pub role_color: Rgba,
    /// Syntax color for developer debug names (`name="..."`).
    pub name_color: Rgba,
    /// Syntax color for inline text previews (`"Play"`).
    pub string_color: Rgba,
    /// Highlight overlay fill for the outer margin area (Chrome DevTools orange).
    pub box_margin: Rgba,
    /// Highlight overlay fill for the border area (Chrome DevTools yellow).
    pub box_border: Rgba,
    /// Highlight overlay fill for the padding area (Chrome DevTools green).
    pub box_padding: Rgba,
    /// Highlight overlay fill for the inner content area (Chrome DevTools blue).
    pub box_content: Rgba,
    /// Border stroke around the highlighted element's border box.
    pub box_outline: Rgba,
    /// Background of the floating dimension badge on the highlight overlay.
    pub badge_bg: Rgba,
    /// Foreground text of the floating dimension badge.
    pub badge_fg: Rgba,
    /// Border highlight color for Layout Flash overlay.
    pub flash_layout: Rgba,
    /// Border highlight color for Paint Flash overlay.
    pub flash_paint: Rgba,
    /// Translucent interior tint for Paint Flash overlay.
    pub flash_paint_fill: Rgba,
}

impl InspectorPalette {
    /// Neutral dark DevTools palette (default).
    pub const fn dark() -> Self {
        Self {
            surface: rgb(0x181a1f),
            chrome: rgb(0x1f2229),
            surface_elevated: rgb(0x272b34),
            border: rgb(0x323642),
            text: rgb(0xe5e7eb),
            muted: rgb(0x8b92a2),
            accent: rgb(0x60a5fa),
            on_accent: rgb(0x0b1120),
            selected_row: rgba(0x3b82f636),
            hovered_row: rgba(0xffffff0d),
            match_row: rgba(0xf59e0b2e),
            tag_color: rgb(0x7cc4ff),
            role_color: rgb(0xc4a7ff),
            name_color: rgb(0xfbbf24),
            string_color: rgb(0x86efac),
            box_margin: rgba(0xf6b26b73),
            box_border: rgba(0xffe5998c),
            box_padding: rgba(0x93c47d73),
            box_content: rgba(0x6fa8dc80),
            box_outline: rgba(0x3b82f6d9),
            badge_bg: rgba(0x14161ce8),
            badge_fg: rgb(0xf8fafc),
            flash_layout: rgba(0x22d3eecc),
            flash_paint: rgba(0x4ade80cc),
            flash_paint_fill: rgba(0x22c55e1c),
        }
    }

    /// Neutral light DevTools palette.
    pub const fn light() -> Self {
        Self {
            surface: rgb(0xffffff),
            chrome: rgb(0xf4f5f7),
            surface_elevated: rgb(0xe9ecf1),
            border: rgb(0xd4d8e1),
            text: rgb(0x111827),
            muted: rgb(0x6b7280),
            accent: rgb(0x2563eb),
            on_accent: rgb(0xffffff),
            selected_row: rgba(0x2563eb22),
            hovered_row: rgba(0x0000000a),
            match_row: rgba(0xf59e0b2c),
            tag_color: rgb(0x1d4ed8),
            role_color: rgb(0x7c3aed),
            name_color: rgb(0xb45309),
            string_color: rgb(0x15803d),
            box_margin: rgba(0xf6b26b80),
            box_border: rgba(0xfde04799),
            box_padding: rgba(0x86efac80),
            box_content: rgba(0x60a5fa80),
            box_outline: rgba(0x2563ebe0),
            badge_bg: rgba(0x111827eb),
            badge_fg: rgb(0xf9fafb),
            flash_layout: rgba(0x0891b2d9),
            flash_paint: rgba(0x16a34ad9),
            flash_paint_fill: rgba(0x16a34a1c),
        }
    }

    /// Translucent accent tint used for subtle active pills and segmented toggles.
    pub const fn accent_soft(self) -> Rgba {
        Rgba::new(self.accent.red, self.accent.green, self.accent.blue, 40)
    }

    /// Subtle accent hairline border for active pills and focused inputs.
    pub const fn accent_border(self) -> Rgba {
        Rgba::new(self.accent.red, self.accent.green, self.accent.blue, 145)
    }

    /// Subtle translucent hairline for row dividers and tree indent guides.
    pub const fn border_subtle(self) -> Rgba {
        Rgba::new(self.border.red, self.border.green, self.border.blue, 120)
    }

    /// Subtle translucent scrollbar thumb color at rest.
    pub const fn scrollbar_thumb(self) -> Rgba {
        Rgba::new(self.muted.red, self.muted.green, self.muted.blue, 72)
    }

    /// Subtle translucent scrollbar thumb color while hovered.
    pub const fn scrollbar_thumb_hover(self) -> Rgba {
        Rgba::new(self.muted.red, self.muted.green, self.muted.blue, 136)
    }

    /// Subtle translucent scrollbar thumb color while dragged.
    pub const fn scrollbar_thumb_drag(self) -> Rgba {
        Rgba::new(self.muted.red, self.muted.green, self.muted.blue, 190)
    }
}

impl Default for InspectorPalette {
    fn default() -> Self {
        Self::dark()
    }
}

//! Compile-time typed Material 3 variant extension traits for [`solor_widgets`] controls.
use solor_widgets::{Button, Card, Combobox, DesignPack, Select, Tag, TextArea, TextInput};

use crate::{SchemeOptions, design_pack};

/// Extension constructor adding [`DesignPack::material3`] to [`solor_widgets::DesignPack`].
pub trait Material3DesignPackExt {
    /// Builds a Material 3 Expressive design pack whose color scheme is generated from `options`.
    fn material3(options: SchemeOptions) -> DesignPack;
}

impl Material3DesignPackExt for DesignPack {
    fn material3(options: SchemeOptions) -> DesignPack {
        design_pack(options)
    }
}

/// Typed Material 3 Expressive button emphasis variants on [`Button`].
pub trait M3ButtonExt: Sized {
    /// High-emphasis filled pill button (`primary` container, pressed corner morph).
    fn m3_filled(self) -> Self;
    /// Medium-emphasis tonal button (`secondary_container` fill).
    fn m3_tonal(self) -> Self;
    /// Elevated surface button (`surface_container_low` fill + Level 1 shadow).
    fn m3_elevated(self) -> Self;
    /// Medium-emphasis outlined button (`1dp` `outline_variant` border).
    fn m3_outlined(self) -> Self;
    /// Low-emphasis text button with bounded state layer and ink ripple.
    fn m3_text(self) -> Self;
    /// Floating Action Button variant (`56dp` Large rounded square with Level 3 shadow).
    fn m3_fab(self) -> Self;
    /// Standard `40dp` circular icon button with unbounded ink ripple.
    fn m3_icon(self) -> Self;
}

impl M3ButtonExt for Button {
    fn m3_filled(self) -> Self {
        self.variant("filled")
    }

    fn m3_tonal(self) -> Self {
        self.variant("tonal")
    }

    fn m3_elevated(self) -> Self {
        self.variant("elevated")
    }

    fn m3_outlined(self) -> Self {
        self.variant("outlined")
    }

    fn m3_text(self) -> Self {
        self.variant("text")
    }

    fn m3_fab(self) -> Self {
        self.variant("fab")
    }

    fn m3_icon(self) -> Self {
        self.variant("icon")
    }
}

/// Typed Material 3 card container variants on [`Card`].
pub trait M3CardExt: Sized {
    /// Elevated card (`surface_container_low` + Level 1 shadow lifting to Level 2 on hover).
    fn m3_elevated(self) -> Self;
    /// Filled card (`surface_container_highest` tonal fill without border).
    fn m3_filled(self) -> Self;
    /// Outlined card (`surface` fill + `1dp` `outline_variant` border).
    fn m3_outlined(self) -> Self;
}

impl M3CardExt for Card {
    fn m3_elevated(self) -> Self {
        self.variant("elevated")
    }

    fn m3_filled(self) -> Self {
        self.variant("filled")
    }

    fn m3_outlined(self) -> Self {
        self.variant("outlined")
    }
}

/// Typed Material 3 text-field container variants on [`TextInput`], [`TextArea`], [`Combobox`], and [`Select`].
pub trait M3InputExt: Sized {
    /// Filled text field (`surface_container_highest` top-rounded box with active bottom indicator).
    fn m3_filled(self) -> Self;
    /// Outlined text field (`1dp` `outline` box with floating-label border notch cutout).
    fn m3_outlined(self) -> Self;
}

impl M3InputExt for TextInput {
    fn m3_filled(self) -> Self {
        self.variant("filled")
    }

    fn m3_outlined(self) -> Self {
        self.variant("outlined")
    }
}

impl M3InputExt for TextArea {
    fn m3_filled(self) -> Self {
        self.variant("filled")
    }

    fn m3_outlined(self) -> Self {
        self.variant("outlined")
    }
}

impl M3InputExt for Combobox {
    fn m3_filled(self) -> Self {
        self.variant("filled")
    }

    fn m3_outlined(self) -> Self {
        self.variant("outlined")
    }
}

impl M3InputExt for Select {
    fn m3_filled(self) -> Self {
        self.variant("filled")
    }

    fn m3_outlined(self) -> Self {
        self.variant("outline")
    }
}

/// Typed Material 3 chip variants on [`Tag`].
pub trait M3TagExt: Sized {
    /// Outlined assist chip (`32dp`, `8dp` corners, `outline_variant` border).
    fn m3_assist(self) -> Self;
    /// Tonal filter chip (`secondary_container` fill).
    fn m3_filter(self) -> Self;
    /// Input chip representing a user-entered entity or token.
    fn m3_input(self) -> Self;
    /// Suggestion chip offering contextual actions or completions.
    fn m3_suggestion(self) -> Self;
    /// Elevated chip (`surface_container_low` fill + Level 1 shadow).
    fn m3_elevated(self) -> Self;
}

impl M3TagExt for Tag {
    fn m3_assist(self) -> Self {
        self.variant("assist")
    }

    fn m3_filter(self) -> Self {
        self.variant("filter")
    }

    fn m3_input(self) -> Self {
        self.variant("input")
    }

    fn m3_suggestion(self) -> Self {
        self.variant("suggestion")
    }

    fn m3_elevated(self) -> Self {
        self.variant("elevated")
    }
}

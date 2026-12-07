//! Shared reactive state and preview/commit events for [`super::ColorPicker`],
//! [`super::AlphaSlider`], and [`super::ColorPickerTrigger`].
use anyhow::Result;
use solor::{Context, Rgba, Signal};

use super::Hsva;

/// Two-phase color interaction event emitted by [`super::ColorPicker`] and [`super::AlphaSlider`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorPickerEvent {
    /// Emitted continuously while dragging a pointer across a color track.
    Preview(Rgba),
    /// Emitted when releasing a drag or adjusting via keyboard.
    Commit(Rgba),
}

/// Reactive HSVA color state shared across [`super::ColorPicker`], [`super::AlphaSlider`],
/// and [`super::ColorPickerTrigger`].
#[derive(Clone, Copy, Debug)]
pub struct ColorPickerState {
    hsva: Signal<Hsva>,
}

impl ColorPickerState {
    /// Creates shared state initialized from an 8-bit `Rgba` color.
    pub fn new(cx: &mut Context<'_>, initial: Rgba) -> Self {
        Self::from_hsva(cx, Hsva::from(initial))
    }

    /// Creates shared state initialized directly from an [`Hsva`] value.
    pub fn from_hsva(cx: &mut Context<'_>, initial: Hsva) -> Self {
        Self {
            hsva: cx.signal(Hsva::new(initial.h, initial.s, initial.v, initial.a)),
        }
    }

    /// Returns the underlying reactive [`Signal<Hsva>`] for derived UI bindings.
    pub fn hsva_signal(&self) -> Signal<Hsva> {
        self.hsva
    }

    /// Reads the current [`Hsva`] color value.
    pub fn hsva(&self, cx: &Context<'_>) -> Result<Hsva> {
        Ok(*cx.read(self.hsva)?)
    }

    /// Reads the current converted 8-bit `Rgba` color value.
    pub fn value(&self, cx: &Context<'_>) -> Result<Rgba> {
        Ok(self.hsva(cx)?.to_rgba())
    }

    /// Updates the color from `Rgba` while preserving the active hue on grays/black/white.
    pub fn set_value(&self, cx: &mut Context<'_>, color: Rgba) -> Result<()> {
        let current_hue = cx.read(self.hsva)?.h;
        let next = Hsva::from_rgba_preserving_hue(color, current_hue);
        cx.set(self.hsva, next)
    }

    /// Replaces the current [`Hsva`] value directly (clamped to `0.0..=1.0`).
    pub fn set_hsva(&self, cx: &mut Context<'_>, hsva: Hsva) -> Result<()> {
        cx.set(self.hsva, Hsva::new(hsva.h, hsva.s, hsva.v, hsva.a))
    }

    pub(crate) fn update_sv(
        &self,
        saturation: f32,
        value: f32,
        commit: bool,
        cx: &mut Context<'_>,
    ) -> Result<Option<Rgba>> {
        let saturation = saturation.clamp(0.0, 1.0);
        let value = value.clamp(0.0, 1.0);
        let mut next = *cx.read(self.hsva)?;
        if !commit && next.s == saturation && next.v == value {
            return Ok(None);
        }
        next.s = saturation;
        next.v = value;
        cx.set(self.hsva, next)?;
        Ok(Some(next.to_rgba()))
    }

    pub(crate) fn update_hue(
        &self,
        hue: f32,
        commit: bool,
        cx: &mut Context<'_>,
    ) -> Result<Option<Rgba>> {
        let hue = hue.clamp(0.0, 1.0);
        let mut next = *cx.read(self.hsva)?;
        if !commit && next.h == hue {
            return Ok(None);
        }
        next.h = hue;
        cx.set(self.hsva, next)?;
        Ok(Some(next.to_rgba()))
    }

    pub(crate) fn update_alpha(
        &self,
        alpha: f32,
        commit: bool,
        cx: &mut Context<'_>,
    ) -> Result<Option<Rgba>> {
        let alpha = alpha.clamp(0.0, 1.0);
        let mut next = *cx.read(self.hsva)?;
        if !commit && next.a == alpha {
            return Ok(None);
        }
        next.a = alpha;
        cx.set(self.hsva, next)?;
        Ok(Some(next.to_rgba()))
    }
}

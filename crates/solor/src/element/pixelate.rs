use super::{Draw, IntoElement, filtered_subtree};
use crate::{Pixels, px, style::Property};

/// Square-cell sampling of a mounted subtree.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pixelate {
    /// Cell width and height in logical pixels. At one or below the original content is drawn.
    pub cell_size: Pixels,
    /// Mix from original content at zero to cell-center samples at one.
    pub strength: f32,
}

impl Default for Pixelate {
    fn default() -> Self {
        Self {
            cell_size: px(16.),
            strength: 1.,
        }
    }
}

/// Pixelates a subtree within the available bounds. Settings accept a value or a signal.
pub fn pixelate(
    content: impl IntoElement,
    settings: impl Into<Property<Pixelate>>,
) -> impl IntoElement {
    let settings = settings.into();
    filtered_subtree(content, move |cx| {
        let mut settings = cx.read_property(&settings)?;
        let cell = settings.cell_size.get();
        if cell.is_finite() && cell > 1. && settings.strength.is_finite() && settings.strength > 0.
        {
            settings.strength = settings.strength.min(1.);
            cx.commands.push(Draw::Pixelate {
                clip: cx.clip.clone(),
                origin: cx.origin,
                size: cx.size,
                settings,
                content: Vec::new(),
            });
        }
        Ok(())
    })
}

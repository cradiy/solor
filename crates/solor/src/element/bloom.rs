use super::{Draw, IntoElement, LayerPairRole, div};
use crate::{Pixels, Styled, px, style::Property};

/// Highlight extraction and diffusion for a rendered subtree.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bloom {
    /// Maximum-channel brightness at which highlights begin to bloom, from zero to one.
    pub threshold: f32,
    /// Brightness interval above the threshold over which extraction reaches full strength.
    pub softness: f32,
    /// Brightness multiplier for the diffused light. Zero draws the content directly.
    pub intensity: f32,
    /// Logical sampling radius of the diffusion filter across its four stages.
    pub radius: Pixels,
}

impl Default for Bloom {
    fn default() -> Self {
        Self {
            threshold: 0.45,
            softness: 0.4,
            intensity: 1.,
            radius: px(18.),
        }
    }
}

/// Applies bloom to one mounted subtree within the available bounds. Leave room around
/// highlights inside the element for the glow. Settings accept a value or a signal.
pub fn bloom(content: impl IntoElement, settings: impl Into<Property<Bloom>>) -> impl IntoElement {
    let settings = settings.into();
    let mut owner = div()
        .relative()
        .w_full()
        .h_full()
        .overflow_hidden()
        .items_stretch()
        .paint(move |cx| {
            let settings = cx.read_property(&settings)?;
            if settings.intensity > 0. && settings.radius.get() > 0. {
                cx.commands.push(Draw::Bloom {
                    clip: cx.clip.clone(),
                    origin: cx.origin,
                    size: cx.size,
                    settings,
                    content: Vec::new(),
                });
            }
            Ok(())
        })
        .child(content);
    owner.layer_pair_role = LayerPairRole::Owner;
    owner
}

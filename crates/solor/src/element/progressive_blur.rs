use super::{Draw, IntoElement, filtered_subtree};
use crate::{Pixels, px, style::Property};

/// Edge at which a progressive blur reaches its maximum radius.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BlurEdge {
    /// Upper edge.
    #[default]
    Top,
    /// Lower edge.
    Bottom,
    /// Left edge.
    Left,
    /// Right edge.
    Right,
}

/// A blur whose radius falls smoothly to zero with distance from an edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProgressiveBlur {
    /// Edge from which to measure distance.
    pub edge: BlurEdge,
    /// Distance over which the blur fades to zero.
    pub extent: Pixels,
    /// Maximum sampling radius at the edge.
    pub radius: Pixels,
}

impl Default for ProgressiveBlur {
    fn default() -> Self {
        Self {
            edge: BlurEdge::Top,
            extent: px(64.),
            radius: px(12.),
        }
    }
}

/// Blurs a mounted subtree inward from one edge.
/// A zero extent or radius displays the subtree directly.
pub fn progressive_blur(
    content: impl IntoElement,
    settings: impl Into<Property<ProgressiveBlur>>,
) -> impl IntoElement {
    let settings = settings.into();
    filtered_subtree(content, move |cx| {
        let settings = cx.read_property(&settings)?;
        let extent = settings.extent.get();
        let radius = settings.radius.get();
        if extent.is_finite() && extent > 0. && radius.is_finite() && radius > 0. {
            cx.commands.push(Draw::ProgressiveBlur {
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

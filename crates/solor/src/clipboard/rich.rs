use crate::{
    ColorSpace, ColorStop, Gradient, GradientKind,
    text::{StyledText, TextRuns},
};
use anyhow::{Result, ensure};
use serde::Deserialize;

/// Native clipboard format for Solor text and its portable style ranges.
pub const STYLED_TEXT_MIME: &str = "application/vnd.solor.styled-text+json";

#[derive(Deserialize)]
pub(crate) struct GradientData {
    kind: GradientKind,
    angle: f32,
    space: ColorSpace,
    phase: Option<f32>,
    seam_width: f32,
    opacity: f32,
    stops: Vec<ColorStop>,
    midpoints: Option<Vec<f32>>,
}

impl TryFrom<GradientData> for Gradient {
    type Error = anyhow::Error;

    fn try_from(data: GradientData) -> Result<Self> {
        let mut gradient = Gradient::new(data.kind, data.angle, data.stops)?
            .color_space(data.space)
            .opacity(data.opacity)?
            .angular_seam_width(data.seam_width)?;
        if let Some(p) = data.phase {
            gradient = gradient.phase(p)?;
        }
        if let Some(points) = data.midpoints {
            ensure!(
                points.len() == gradient.stops().len() - 1,
                "invalid gradient midpoints"
            );
            for (i, point) in points.into_iter().enumerate() {
                gradient = gradient.gradient_midpoint(i, point)?;
            }
        }
        Ok(gradient)
    }
}

impl StyledText {
    /// Encodes the committed fragment for a native clipboard offer.
    /// Process-local shader inks are omitted.
    pub fn encode_clipboard(&self) -> Result<String> {
        #[cfg(feature = "shader")]
        let portable = self.runs().cloned().map(|mut r| {
            for layer in [
                &mut r.foregrounds,
                &mut r.backgrounds,
                &mut r.underlines,
                &mut r.strikethroughs,
            ] {
                layer.retain(|r| !matches!(r.ink, crate::Ink::Shader(_)));
            }
            r
        });
        #[cfg(feature = "shader")]
        let runs = portable.as_ref();
        #[cfg(not(feature = "shader"))]
        let runs = self.runs();
        Ok(serde_json::to_string(&(self.text(), runs))?)
    }

    /// Decodes a Solor clipboard fragment and validates its UTF-8 ranges and typography.
    pub fn decode_clipboard(encoded: &str) -> Result<Self> {
        let (text, runs): (String, Option<TextRuns>) = serde_json::from_str(encoded)?;
        Self::new(text, runs.unwrap_or_default())
    }
}

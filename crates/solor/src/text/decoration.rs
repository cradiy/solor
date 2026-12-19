use crate::{
    Ink, Pixels,
    layout::{LayoutError, Result},
    style::{Typography, UnderlineStyle},
};

use super::Text;

pub(crate) struct Stroke {
    pub position: Pixels,
    pub thickness: Pixels,
    pub color: Option<Ink>,
}

impl Stroke {
    pub(super) fn em_metrics(
        metrics: Option<ttf_parser::LineMetrics>,
        units: f32,
        fallback: f32,
    ) -> (f32, f32) {
        (
            metrics.map_or(fallback, |m| f32::from(m.position) / units),
            metrics
                .filter(|m| m.thickness > 0)
                .map_or(1. / 16., |m| f32::from(m.thickness) / units),
        )
    }

    fn from_metrics(
        metrics: Option<ttf_parser::LineMetrics>,
        units_per_em: f32,
        font_size: Pixels,
        fallback_position: f32,
        thickness: Option<Pixels>,
        color: Option<Ink>,
    ) -> Self {
        let (position, weight) = Self::em_metrics(metrics, units_per_em, fallback_position);
        Self {
            position: font_size * position,
            thickness: thickness.unwrap_or(font_size * weight),
            color,
        }
    }
}

pub(crate) struct Decorations {
    pub background: Option<Ink>,
    pub underline: Option<(Stroke, UnderlineStyle)>,
    pub strike: Option<Stroke>,
}

/// Typography retained for hosts that paint a character grid.
#[derive(Clone, Debug, PartialEq)]
pub struct CellTextStyle {
    /// Default font weight before inline overrides.
    pub weight: u16,
    /// Default font slant before inline overrides.
    pub slant: crate::style::FontStyle,
    /// Underline applied to the whole label.
    pub underline: Option<(UnderlineStyle, Option<Ink>)>,
    /// Strike through the whole label.
    pub strikethrough: bool,
    /// Inline overrides in source byte coordinates.
    pub runs: Option<std::sync::Arc<super::TextRuns>>,
}

impl Text {
    pub(crate) fn cell_style(&self) -> Option<std::rc::Rc<CellTextStyle>> {
        let decorations = self.decorations.as_deref();
        if self.runs.is_none()
            && self.paragraph.weight.0 == 400
            && self.paragraph.slant == cosmic_text::fontdb::Style::Normal
            && decorations.is_none_or(|d| d.underline.is_none() && d.strike.is_none())
        {
            return None;
        }
        self.engine.borrow().platform.as_ref()?.cell_size()?;
        let visible = |stroke: &Stroke| !stroke.color.as_ref().is_some_and(Ink::is_clear_solid);
        Some(std::rc::Rc::new(CellTextStyle {
            weight: self.paragraph.weight.0,
            slant: self.paragraph.font_style(),
            underline: decorations
                .and_then(|d| d.underline.as_ref())
                .filter(|(stroke, _)| visible(stroke))
                .map(|(stroke, kind)| (*kind, stroke.color.clone())),
            strikethrough: decorations
                .and_then(|d| d.strike.as_ref())
                .is_some_and(visible),
            runs: self.runs.clone(),
        }))
    }

    pub(crate) fn set_decorations(&mut self, text: &Typography) -> Result<()> {
        if [text.underline_thickness, text.strikethrough_thickness]
            .into_iter()
            .flatten()
            .any(|v| !v.is_extent())
        {
            return Err(LayoutError::InvalidSize);
        }
        self.decorations = text.attributes.as_deref().and_then(|attrs| {
            let background = attrs
                .text_background
                .as_ref()
                .filter(|ink| !ink.is_clear_solid())
                .cloned();
            let visible = |width: Option<Pixels>| width.is_none_or(|v| v.get() > 0.0);
            let underline = attrs
                .underline
                .filter(|s| visible(text.underline_thickness) && *s != UnderlineStyle::None);
            let strike = visible(text.strikethrough_thickness) && attrs.strikethrough == Some(true);
            if underline.is_none() && !strike {
                return background.map(|ink| {
                    Box::new(Decorations {
                        background: Some(ink),
                        underline: None,
                        strike: None,
                    })
                });
            }
            let engine = self.engine.borrow();
            let metrics = if engine.host_text(self.paragraph.family.as_ref()).is_some() {
                Some((1.0, None, None))
            } else {
                let db = engine.fonts.db();
                let family = engine.preferences.resolve(self.paragraph.family.as_ref());
                let query = cosmic_text::fontdb::Query {
                    families: &[family],
                    weight: self.paragraph.weight,
                    style: self.paragraph.slant,
                    ..Default::default()
                };
                db.query(&query)
                    .or_else(|| db.query(&super::sans_query()))
                    .and_then(|id| {
                        db.with_face_data(id, |bytes, index| {
                            let face = ttf_parser::Face::parse(bytes, index).ok()?;
                            Some((
                                f32::from(face.units_per_em()),
                                face.underline_metrics(),
                                face.strikeout_metrics(),
                            ))
                        })?
                    })
            };
            Some(Box::new(Decorations {
                background,
                underline: underline.zip(metrics).map(|(kind, (em, line, _))| {
                    (
                        Stroke::from_metrics(
                            line,
                            em,
                            text.size,
                            -0.1,
                            text.underline_thickness,
                            attrs.underline_color.clone(),
                        ),
                        kind,
                    )
                }),
                strike: metrics.filter(|_| strike).map(|(em, _, line)| {
                    Stroke::from_metrics(
                        line,
                        em,
                        text.size,
                        0.3,
                        text.strikethrough_thickness,
                        attrs.strikethrough_color.clone(),
                    )
                }),
            }))
        });
        Ok(())
    }
}

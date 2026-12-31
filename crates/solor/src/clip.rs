//! Logical clip bounds shared by frame recording and pointer routing.
use std::{ops::Range, sync::Arc};

pub(crate) use crate::layout::OverflowClip;
use crate::{
    Edges, Pixels, Result,
    layout::{Origin, Size},
    style::{Corners, LayoutProperties, Overflow},
};
use anyhow::Context as _;

/// Effective overflow bounds and rounded ancestors in drawing coordinates.
/// Each specified range includes its start and excludes its end.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ContentClip {
    /// Horizontal interval, or unrestricted when absent.
    pub x: Option<Range<Pixels>>,
    /// Vertical interval, or unrestricted when absent.
    pub y: Option<Range<Pixels>>,
    /// Rounded viewports intersected with the axis bounds.
    pub rounded: Option<Arc<RoundedClips>>,
}

/// A rounded clipping box in the drawing coordinate system.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoundedClip {
    /// Upper-left corner of the clip.
    pub origin: Origin,
    /// Dimensions before intersecting ancestor clips.
    pub size: Size,
    /// Outer radii fitted to the box.
    pub radii: crate::style::Corners<Pixels>,
    /// Corner profile used for drawing and hit testing.
    pub corner_curve: crate::CornerCurve,
}

/// One rounded viewport and its shared ancestor clips.
#[derive(Debug, PartialEq)]
pub struct RoundedClips {
    shape: RoundedClip,
    parent: Option<Arc<Self>>,
}

impl RoundedClips {
    /// Iterates from the innermost rounded viewport to the outermost.
    pub fn iter(&self) -> impl Iterator<Item = &RoundedClip> {
        std::iter::successors(Some(self), |node| node.parent.as_deref()).map(|node| &node.shape)
    }

    fn translate(&self, offset: Origin) -> Result<Arc<Self>> {
        let origin = offset
            .checked_add(self.shape.origin)
            .context("rounded clip origin outside layout range")?;
        let parent = self
            .parent
            .as_ref()
            .map(|parent| parent.translate(offset))
            .transpose()?;
        Ok(Arc::new(Self {
            shape: RoundedClip {
                origin,
                ..self.shape
            },
            parent,
        }))
    }
}

impl RoundedClip {
    fn contains(self, point: Origin) -> bool {
        let x = f64::from(point.x) - f64::from(self.origin.x);
        let y = f64::from(point.y) - f64::from(self.origin.y);
        let w = f64::from(self.size.width);
        let h = f64::from(self.size.height);
        if x < 0. || y < 0. || x >= w || y >= h {
            return false;
        }
        let r = self.radii;
        [
            (x, y, r.top_left),
            (w - x, y, r.top_right),
            (w - x, h - y, r.bottom_right),
            (x, h - y, r.bottom_left),
        ]
        .into_iter()
        .all(|(dx, dy, radius)| {
            let r = f64::from(radius);
            self.corner_curve.contains(dx, dy, r)
        })
    }
}

impl ContentClip {
    pub(crate) fn intersect_rect(mut self, origin: Origin, size: Size) -> Result<Self> {
        anyhow::ensure!(
            size.width.is_extent() && size.height.is_extent(),
            "invalid clip extent"
        );
        intersect_axis(&mut self.x, origin.x, size.width)?;
        intersect_axis(&mut self.y, origin.y, size.height)?;
        Ok(self)
    }

    pub(crate) fn intersects(&self, origin: Origin, size: Size) -> bool {
        fn overlaps(range: Option<&Range<Pixels>>, start: Pixels, length: Pixels) -> bool {
            length.get() > 0.0
                && range.is_none_or(|r| {
                    r.start < r.end
                        && start < r.end
                        && f64::from(r.start) - f64::from(start) < f64::from(length)
                })
        }
        overlaps(self.x.as_ref(), origin.x, size.width)
            && overlaps(self.y.as_ref(), origin.y, size.height)
    }

    /// Returns a copy of this clip shifted by `offset` in logical pixels.
    pub fn translate(&self, offset: Origin) -> Result<Self> {
        let shift_axis =
            |axis: &Option<Range<Pixels>>, delta: Pixels| -> Result<Option<Range<Pixels>>> {
                axis.as_ref()
                    .map(|r| {
                        let start = r
                            .start
                            .checked_add(delta)
                            .context("clip start outside layout range")?;
                        let end = r
                            .end
                            .checked_add(delta)
                            .context("clip end outside layout range")?;
                        Ok(start..end)
                    })
                    .transpose()
            };
        Ok(Self {
            x: shift_axis(&self.x, offset.x)?,
            y: shift_axis(&self.y, offset.y)?,
            rounded: self
                .rounded
                .as_ref()
                .map(|rounded| rounded.translate(offset))
                .transpose()?,
        })
    }
}

pub(crate) struct ClipBox {
    pub(crate) origin: Origin,
    pub(crate) viewport: Size,
    pub(crate) size: Size,
    pub(crate) border: Edges,
    pub(crate) radii: Corners<Pixels>,
    pub(crate) corner_curve: crate::CornerCurve,
}

impl OverflowClip {
    pub(crate) fn from_layout(layout: Option<&LayoutProperties>, gutter: Size) -> Self {
        let clips = |policy| {
            matches!(
                policy,
                Some(Overflow::Hidden | Overflow::Scroll | Overflow::Auto)
            )
        };
        Self {
            x: clips(layout.and_then(|v| v.overflow_x)) || gutter.width > crate::px(0.),
            y: clips(layout.and_then(|v| v.overflow_y)) || gutter.height > crate::px(0.),
        }
    }

    pub(crate) fn resolve(
        &self,
        inherited: Option<Arc<ContentClip>>,
        box_area: ClipBox,
    ) -> Result<NodeClips> {
        let ClipBox {
            origin,
            viewport,
            size,
            border,
            radii,
            corner_curve,
        } = box_area;
        let fitted_outer = radii.fit_to(size);
        let hit_rounded =
            (self.x && self.y && fitted_outer != Default::default()).then_some(RoundedClip {
                origin,
                size,
                radii: fitted_outer,
                corner_curve,
            });
        let content = if self.x || self.y {
            let mut clip = inherited.as_deref().cloned().unwrap_or_default();
            let pad_origin = Origin {
                x: origin
                    .x
                    .checked_add(border.left)
                    .context("clip padding origin x outside layout range")?,
                y: origin
                    .y
                    .checked_add(border.top)
                    .context("clip padding origin y outside layout range")?,
            };
            let border_h = border
                .left
                .checked_add(border.right)
                .context("horizontal border width outside layout range")?;
            let border_v = border
                .top
                .checked_add(border.bottom)
                .context("vertical border width outside layout range")?;
            let pad_viewport = Size {
                width: viewport.width.saturating_sub(border_h),
                height: viewport.height.saturating_sub(border_v),
            };
            let pad_size = Size {
                width: size.width.saturating_sub(border_h),
                height: size.height.saturating_sub(border_v),
            };
            if self.x {
                intersect_axis(&mut clip.x, pad_origin.x, pad_viewport.width)?;
            }
            if self.y {
                intersect_axis(&mut clip.y, pad_origin.y, pad_viewport.height)?;
            }
            if self.x && self.y && fitted_outer != Default::default() {
                let inner_corner = |outer: Pixels, bx: Pixels, by: Pixels| {
                    if outer <= bx || outer <= by {
                        crate::px(0.0)
                    } else {
                        outer.saturating_sub(bx.min(by))
                    }
                };
                let inner_radii = Corners {
                    top_left: inner_corner(fitted_outer.top_left, border.left, border.top),
                    top_right: inner_corner(fitted_outer.top_right, border.right, border.top),
                    bottom_right: inner_corner(
                        fitted_outer.bottom_right,
                        border.right,
                        border.bottom,
                    ),
                    bottom_left: inner_corner(fitted_outer.bottom_left, border.left, border.bottom),
                }
                .fit_to(pad_size);
                if inner_radii != Default::default() {
                    clip.rounded = Some(Arc::new(RoundedClips {
                        shape: RoundedClip {
                            origin: pad_origin,
                            size: pad_size,
                            radii: inner_radii,
                            corner_curve,
                        },
                        parent: clip.rounded,
                    }));
                }
            }
            Some(Arc::new(clip))
        } else {
            inherited.clone()
        };
        Ok(NodeClips {
            inherited,
            content,
            hit_rounded,
        })
    }
}

fn intersect_axis(axis: &mut Option<Range<Pixels>>, start: Pixels, length: Pixels) -> Result<()> {
    let end = start
        .checked_add(length)
        .context("clip edge outside layout range")?;
    *axis = Some(match axis.as_ref() {
        Some(old) => old.start.max(start)..old.end.min(end),
        None => start..end,
    });
    Ok(())
}

#[derive(Clone, Default, PartialEq)]
pub(crate) struct NodeClips {
    pub(crate) inherited: Option<Arc<ContentClip>>,
    pub(crate) content: Option<Arc<ContentClip>>,
    pub(crate) hit_rounded: Option<RoundedClip>,
}

impl NodeClips {
    pub(crate) fn contains(&self, point: Origin) -> bool {
        let within_parent = self.inherited.as_ref().is_none_or(|clip| {
            clip.x.as_ref().is_none_or(|x| x.contains(&point.x))
                && clip.y.as_ref().is_none_or(|y| y.contains(&point.y))
                && clip
                    .rounded
                    .as_deref()
                    .is_none_or(|shapes| shapes.iter().all(|shape| shape.contains(point)))
        });
        within_parent && self.hit_rounded.is_none_or(|shape| shape.contains(point))
    }
}

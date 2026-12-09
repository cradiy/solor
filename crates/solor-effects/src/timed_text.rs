use anyhow::{Result, ensure};
use solor::{
    Context, Div, Gradient, Ink, PaintContext, Pixels, Rgba, SharedString, Signal, Styled,
    color_stop, div,
    layout::{Origin, Query, Size},
    linear_gradient,
    platform::SurfaceRect,
    px, rgb, rgba,
    style::Typography,
    text::{GlyphSpan, Paragraph},
};
use std::{collections::HashMap, ops::Range, rc::Rc, time::Duration};

/// A timed UTF-8 byte range in the original line. Grouped units lift together.
#[derive(Clone, Debug)]
pub struct TimedTextUnit {
    /// Source range on glyph cluster boundaries.
    pub range: Range<usize>,
    /// Interval on the application's playback clock.
    pub time: Range<Duration>,
    /// Emphasis group, initially unique to the unit's start byte.
    pub group: usize,
}

impl TimedTextUnit {
    /// Times a word or character independently.
    pub fn new(range: Range<usize>, time: Range<Duration>) -> Self {
        Self {
            group: range.start,
            range,
            time,
        }
    }

    /// Shares the lift interval with other units in this group.
    pub fn group(mut self, group: usize) -> Self {
        self.group = group;
        self
    }
}

/// Appearance of the inactive line and its moving highlight.
#[derive(Clone, Copy, Debug)]
pub struct TimedTextStyle {
    /// Highlight color.
    pub active: Rgba,
    /// Text color before playback reaches a unit.
    pub inactive: Rgba,
    /// Vertical distance traveled during a group's playback interval.
    pub lift: Pixels,
    /// Width of the soft reveal edge. Zero gives a sharp edge.
    pub feather: Pixels,
}

impl Default for TimedTextStyle {
    fn default() -> Self {
        Self {
            active: rgb(0xffffff),
            inactive: rgba(0xffffff60),
            lift: px(3.),
            feather: px(19.),
        }
    }
}

struct Run {
    glyphs: Range<usize>,
    unit: Option<usize>,
    left: f32,
    right: f32,
    rtl: bool,
}

/// A single locally shaped lyric or caption line driven by an external playback position.
pub struct TimedText {
    paragraph: Rc<Paragraph>,
    runs: Vec<Run>,
    units: Vec<TimedTextUnit>,
    groups: HashMap<usize, Range<Duration>>,
    style: TimedTextStyle,
    wave: [Gradient; 2],
}

fn progress(time: &Range<Duration>, at: Duration) -> f32 {
    (at.saturating_sub(time.start).as_secs_f64() / (time.end - time.start).as_secs_f64()).min(1.)
        as f32
}

impl TimedText {
    /// Shapes the full line once. Supply disjoint text ranges and playback intervals in order.
    /// Unassigned glyphs retain the inactive color.
    pub fn new(
        cx: &Context<'_>,
        text: impl Into<SharedString>,
        units: Vec<TimedTextUnit>,
        typography: &Typography,
        style: TimedTextStyle,
    ) -> Result<Self> {
        let text = text.into();
        let mut groups: HashMap<usize, Range<Duration>> = HashMap::new();
        let mut last_byte = 0;
        let mut last_time = Duration::ZERO;
        for u in &units {
            ensure!(
                u.range.start >= last_byte
                    && !u.range.is_empty()
                    && text.get(u.range.clone()).is_some(),
                "invalid timed text range {:?}",
                u.range
            );
            ensure!(
                u.time.start >= last_time && !u.time.is_empty(),
                "invalid playback interval for {:?}",
                u.range
            );
            groups
                .entry(u.group)
                .and_modify(|g| g.end = u.time.end)
                .or_insert_with(|| u.time.clone());
            last_byte = u.range.end;
            last_time = u.time.end;
        }
        ensure!(
            [style.lift, style.feather]
                .iter()
                .all(|v| v.get().is_finite() && v.get() >= 0.),
            "invalid timed text dimensions"
        );
        let paragraph = cx.shape_text(text, typography, Query::Natural)?;
        ensure!(
            paragraph.platform_raster.is_none() && paragraph.lines.len() == 1,
            "timed text requires one locally shaped line"
        );
        let mut runs: Vec<Run> = Vec::new();
        for (i, g) in paragraph.lines[0].glyphs.iter().enumerate() {
            let index = units.partition_point(|u| u.range.end <= g.start);
            let unit = units.get(index).filter(|u| u.range.start < g.end);
            if let Some(u) = unit {
                ensure!(
                    u.range.start <= g.start && g.end <= u.range.end,
                    "timed range splits a shaped glyph cluster"
                );
            }
            let unit = unit.map(|_| index);
            if let Some(run) = runs.last_mut()
                && run.unit == unit
                && run.rtl == g.rtl
            {
                run.glyphs.end = i + 1;
                run.left = run.left.min(g.x);
                run.right = run.right.max(g.x + g.width);
            } else {
                runs.push(Run {
                    glyphs: i..i + 1,
                    unit,
                    left: g.x,
                    right: g.x + g.width,
                    rtl: g.rtl,
                });
            }
        }
        let wave = |angle| {
            linear_gradient(
                angle,
                [
                    color_stop(style.active, 0.),
                    color_stop(
                        Rgba {
                            alpha: (f32::from(style.active.alpha) * 0.18).round() as u8,
                            ..style.active
                        },
                        0.64,
                    ),
                    color_stop(
                        Rgba {
                            alpha: 0,
                            ..style.active
                        },
                        1.,
                    ),
                ],
            )
        };
        Ok(Self {
            paragraph,
            runs,
            units,
            groups,
            style,
            wave: [wave(90.)?, wave(270.)?],
        })
    }

    /// Paints the line at an absolute position, including backward seeks and pauses.
    pub fn paint(&self, cx: &mut PaintContext<'_>, at: Duration) -> Result<()> {
        for run in &self.runs {
            let mut span = GlyphSpan {
                line: 0,
                glyphs: run.glyphs.clone(),
                gradient_bounds: None,
            };
            let unit = run.unit.map(|i| &self.units[i]);
            let t = unit.map_or(0., |u| progress(&self.groups[&u.group], at));
            let lift = t * t * t * (t * (t * 6. - 15.) + 10.);
            cx.with_offset(
                Origin {
                    x: px(0.),
                    y: self.style.lift * (1. - lift),
                },
                |cx| {
                    cx.draw_glyph_span(self.paragraph.clone(), span.clone(), self.style.inactive)?;
                    let Some(unit) = unit else { return Ok(()) };
                    let t = progress(&unit.time, at);
                    if t <= 0. {
                        return Ok(());
                    }
                    let ink: Ink = if t >= 1. {
                        self.style.active.into()
                    } else {
                        let width = self.style.feather.get();
                        let advance = run.right - run.left;
                        let edge = if run.rtl {
                            run.right - t * (advance + width)
                        } else {
                            run.left - width + t * (advance + width)
                        };
                        if width == 0. {
                            let x = if run.rtl { edge } else { run.left };
                            return cx.with_clip(
                                Origin {
                                    x: px(x),
                                    y: px(0.),
                                },
                                Size {
                                    width: px(advance * t),
                                    height: self.paragraph.content.height,
                                },
                                |cx| {
                                    cx.draw_glyph_span(
                                        self.paragraph.clone(),
                                        span,
                                        self.style.active,
                                    )
                                },
                            );
                        }
                        span.gradient_bounds = Some(SurfaceRect {
                            origin: Origin {
                                x: px(edge),
                                y: px(0.),
                            },
                            size: Size {
                                width: px(width),
                                height: self.paragraph.content.height,
                            },
                        });
                        self.wave[usize::from(run.rtl)].clone().into()
                    };
                    cx.draw_glyph_span(self.paragraph.clone(), span, ink)
                },
            )?;
        }
        Ok(())
    }

    /// Builds an element at the line's natural size and repaints when the playback signal changes.
    pub fn element(self, position: Signal<Duration>) -> Div {
        div()
            .w(self.paragraph.content.width)
            .h(self.paragraph.content.height + self.style.lift)
            .paint(move |cx| self.paint(cx, *cx.read(position)?))
    }
}

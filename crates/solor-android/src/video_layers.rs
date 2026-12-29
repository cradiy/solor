use crate::bridge::WakeHost;
use anyhow::Result;
use jni::objects::{JLongArray, JValue};
use solor::{
    DisplayImage, Draw, Fill, ImageSampling, ViewFrame,
    layout::{Origin, Size},
    px,
    raster::{Clip, RasterScale},
};
use solor_media_core::AndroidVideoFrame;
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    sync::Arc,
};

pub(super) enum CutoutMode {
    CpuUnderlay,
    #[cfg(feature = "gpu")]
    GpuDestinationOut,
    #[cfg(feature = "gpu")]
    ReadbackOnly,
}

pub(super) struct VideoLayerSync {
    host: Arc<WakeHost>,
    has_video: bool,
}

impl VideoLayerSync {
    pub(super) fn new(host: Arc<WakeHost>) -> Self {
        Self {
            host,
            has_video: false,
        }
    }

    fn sync(&self, layers: &[i64], readback: &[i64]) -> Result<Vec<i64>> {
        self.host
            .with_view("updating Android video surfaces", |env, view| {
                let rectangles = env.new_long_array(i32::try_from(layers.len())?)?;
                env.set_long_array_region(&rectangles, 0, layers)?;
                let fallback = env.new_long_array(i32::try_from(readback.len())?)?;
                env.set_long_array_region(&fallback, 0, readback)?;
                let ready = JLongArray::from(
                    env.call_method(
                        view,
                        "syncVideoLayers",
                        "([J[J)[J",
                        &[JValue::Object(&rectangles), JValue::Object(&fallback)],
                    )?
                    .l()?,
                );
                let mut ids = vec![0; env.get_array_length(&ready)? as usize];
                env.get_long_array_region(&ready, 0, &mut ids)?;
                Ok(ids)
            })
    }

    pub(super) fn prepare(
        &mut self,
        frame: &mut ViewFrame,
        size: Size,
        scale: RasterScale,
        mode: CutoutMode,
    ) -> Result<()> {
        let viewport = Clip::canvas(scale.buffer_size(size)?);
        let mut sessions = BTreeMap::new();
        let mut has_empty_images = false;
        visit_videos(frame.draws(), &mut |frame| {
            *sessions.entry(frame.session).or_default() += 1;
            has_empty_images |= frame.rgba.is_none();
        });
        if self.has_video || !sessions.is_empty() {
            let allow_underlay = match mode {
                CutoutMode::CpuUnderlay => true,
                #[cfg(feature = "gpu")]
                CutoutMode::GpuDestinationOut => true,
                #[cfg(feature = "gpu")]
                CutoutMode::ReadbackOnly => false,
            };
            let candidates = if allow_underlay {
                placements(frame.draws(), viewport, scale, &sessions)
            } else {
                Vec::new()
            };
            let direct: BTreeSet<_> = candidates.iter().map(|entry| entry.session).collect();
            let rectangles: Vec<_> = candidates
                .iter()
                .flat_map(|entry| {
                    let rect = entry.rect;
                    [
                        entry.session,
                        rect.left,
                        rect.top,
                        rect.right - rect.left,
                        rect.bottom - rect.top,
                    ]
                })
                .collect();
            let readback: Vec<_> = sessions
                .keys()
                .copied()
                .filter(|id| !direct.contains(id))
                .collect();
            let ready = match self.sync(&rectangles, &readback) {
                Ok(ready) => ready,
                Err(error) => {
                    log::warn!("Could not update Android video surfaces: {error:#}");
                    Vec::new()
                }
            };
            self.has_video = !sessions.is_empty();
            for entry in candidates {
                if entry.live && ready.contains(&entry.session) {
                    frame.draws_mut()[entry.index] = match mode {
                        CutoutMode::CpuUnderlay => cutout(entry.rect, scale),
                        #[cfg(feature = "gpu")]
                        CutoutMode::GpuDestinationOut => gpu_cutout(entry.rect, scale),
                        #[cfg(feature = "gpu")]
                        CutoutMode::ReadbackOnly => unreachable!(),
                    };
                }
            }
            if has_empty_images {
                remove_empty_images(frame.draws_mut());
            }
        }
        Ok(())
    }
}

fn video(fill: &Fill) -> Option<&AndroidVideoFrame> {
    let Fill::Image(image) = fill else {
        return None;
    };
    let DisplayImage::Surface(surface) = image.asset() else {
        return None;
    };
    surface.backing()?.downcast_ref()
}

fn visit_videos(draws: &[Draw], visit: &mut impl FnMut(&AndroidVideoFrame)) {
    for draw in draws {
        match draw {
            Draw::Masked { mask, content, .. } => {
                visit_videos(mask, visit);
                visit_videos(content, visit);
            }
            Draw::LayerPair { inputs, .. } => {
                for input in inputs {
                    visit_videos(input, visit);
                }
            }
            Draw::ProgressiveBlur { content: draws, .. }
            | Draw::Pixelate { content: draws, .. }
            | Draw::Bloom { content: draws, .. }
            | Draw::Group { draws, .. } => visit_videos(draws, visit),
            Draw::Fill { fill, .. } | Draw::Polygon { fill, .. } => {
                if let Some(frame) = video(fill) {
                    visit(frame);
                }
            }
            _ => {}
        }
    }
}

struct Placement {
    index: usize,
    rect: Clip,
    session: i64,
    live: bool,
}

fn placements(
    draws: &[Draw],
    viewport: Clip,
    scale: RasterScale,
    sessions: &BTreeMap<i64, usize>,
) -> Vec<Placement> {
    let mut candidates = Vec::new();
    for (index, draw) in draws.iter().enumerate() {
        if !candidates.is_empty() && reads_backdrop(draw) {
            candidates.clear();
        }
        let Draw::Fill {
            fill: fill @ Fill::Image(image),
            clip,
            origin,
            size,
            corner_radii,
            ..
        } = draw
        else {
            continue;
        };
        let Some(frame) = video(fill) else { continue };
        if sessions[&frame.session] != 1
            || !image.allows_live_presentation()
            || image.sampling() != ImageSampling::Linear
            || *corner_radii != Default::default()
            || clip.as_ref().is_some_and(|clip| clip.rounded.is_some())
            || image.source_bounds() != Clip::canvas(image.asset().dimensions())
        {
            continue;
        }
        let Ok((offset, fitted)) = image.bounds(*size) else {
            continue;
        };
        let x = f64::from(origin.x) + f64::from(offset.x);
        let y = f64::from(origin.y) + f64::from(offset.y);
        let rect = Clip {
            left: scale.edge(x),
            top: scale.edge(y),
            right: scale.edge(x + f64::from(fitted.width)),
            bottom: scale.edge(y + f64::from(fitted.height)),
        };
        let mut visible = rect
            .intersect(viewport)
            .intersect(scale.bounds(*origin, *size));
        if let Some(clip) = clip {
            if let Some(x) = &clip.x {
                visible.left = visible.left.max(scale.edge(f64::from(x.start)));
                visible.right = visible.right.min(scale.edge(f64::from(x.end)));
            }
            if let Some(y) = &clip.y {
                visible.top = visible.top.max(scale.edge(f64::from(y.start)));
                visible.bottom = visible.bottom.min(scale.edge(f64::from(y.end)));
            }
        }
        if visible == rect && !rect.empty() {
            candidates.push(Placement {
                index,
                rect,
                session: frame.session,
                live: frame.live,
            });
        }
    }
    let overlapping = candidates.iter().any(|entry| {
        candidates
            .iter()
            .any(|other| entry.index != other.index && !entry.rect.intersect(other.rect).empty())
    });
    if overlapping { Vec::new() } else { candidates }
}

fn cutout(rect: Clip, scale: RasterScale) -> Draw {
    let logical = |value: i64| px((value as f64 / scale.0) as f32);
    Draw::Fill {
        clip: None,
        origin: Origin {
            x: logical(rect.left),
            y: logical(rect.top),
        },
        size: Size {
            width: logical(rect.right - rect.left),
            height: logical(rect.bottom - rect.top),
        },
        corner_curve: Default::default(),
        corner_radii: Default::default(),
        fill: solor_render_cpu::underlay::fill(),
    }
}

#[cfg(feature = "gpu")]
fn gpu_cutout(rect: Clip, scale: RasterScale) -> Draw {
    let logical = |value: i64| px((value as f64 / scale.0) as f32);
    Draw::Group {
        clip: None,
        transform: None,
        gradient_map: None,
        blend_mode: solor::BlendMode::DestinationOut,
        alpha: 255,
        draws: vec![Draw::Fill {
            clip: None,
            origin: Origin {
                x: logical(rect.left),
                y: logical(rect.top),
            },
            size: Size {
                width: logical(rect.right - rect.left),
                height: logical(rect.bottom - rect.top),
            },
            corner_curve: Default::default(),
            corner_radii: Default::default(),
            fill: solor::Rgba::new(255, 255, 255, 255).into(),
        }],
    }
}

fn reads_backdrop(draw: &Draw) -> bool {
    match draw {
        Draw::BackdropBlur { .. } | Draw::BackdropEffect { .. } => true,
        Draw::Group {
            blend_mode, draws, ..
        } => *blend_mode != solor::BlendMode::Normal || draws.iter().any(reads_backdrop),
        _ => false,
    }
}

fn remove_empty_images(draws: &mut [Draw]) {
    for draw in draws {
        match draw {
            Draw::Masked { mask, content, .. } => {
                remove_empty_images(mask);
                remove_empty_images(content);
            }
            Draw::LayerPair { inputs, .. } => {
                for input in inputs {
                    let mut empty = false;
                    visit_videos(input, &mut |frame| empty |= frame.rgba.is_none());
                    if empty {
                        remove_empty_images(Rc::make_mut(input).as_mut_slice());
                    }
                }
            }
            Draw::ProgressiveBlur { content: draws, .. }
            | Draw::Pixelate { content: draws, .. }
            | Draw::Bloom { content: draws, .. }
            | Draw::Group { draws, .. } => remove_empty_images(draws),
            Draw::Fill { fill, .. } | Draw::Polygon { fill, .. }
                if video(fill).is_some_and(|frame| frame.rgba.is_none()) =>
            {
                *fill = solor::rgba(0).into();
            }
            _ => {}
        }
    }
}

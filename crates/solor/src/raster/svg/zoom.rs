use super::{PreparedSvg, Ready, SvgRaster, SvgRasterLimits, SvgRegion, Tree};
use crate::{
    Draw, ViewFrame,
    raster::{Clip, DeviceSize, RasterScale, clip_to_content},
};
use rustc_hash::FxHashMap;
use std::{
    cell::Cell,
    future::Future,
    io,
    pin::Pin,
    rc::Rc,
    sync::Arc,
    task::{Context, Poll, Waker},
};

#[derive(Clone, PartialEq)]
struct Request {
    raster: SvgRaster,
    mask: bool,
}

impl Request {
    fn rasterize(self) -> io::Result<Vec<u8>> {
        if self.mask {
            self.raster.mask()
        } else {
            self.raster.rgba()
        }
    }
}

type RasterTask = Pin<Box<dyn Future<Output = io::Result<Vec<u8>>>>>;

// Each window has at most one running raster and one replaceable destination.
// Recheck the destination on both completion and presentation.
#[derive(Default)]
pub(crate) struct Zoom {
    previews: FxHashMap<usize, Tree>,
    limits: Rc<Cell<SvgRasterLimits>>,
    running: Option<(Request, RasterTask)>,
    wanted: Option<Request>,
    ready: Option<io::Result<Vec<u8>>>,
}

impl Zoom {
    pub(crate) fn ready(&self) -> bool {
        self.ready.is_some()
    }

    pub(crate) fn idle(&self) -> bool {
        self.previews.is_empty() && self.running.is_none()
    }

    pub(crate) fn poll(&mut self, waker: &Waker) {
        while self.ready.is_none() {
            if let Some((request, task)) = &mut self.running {
                let Poll::Ready(result) = task.as_mut().poll(&mut Context::from_waker(waker))
                else {
                    return;
                };
                if self.wanted.as_ref() == Some(request) {
                    self.ready = Some(result);
                }
                self.running = None;
                continue;
            }
            let Some(request) = self.wanted.clone() else {
                break;
            };
            let job = request.clone();
            let task =
                async move { solor_io::run_blocking_when_ready(move || job.rasterize()).await? };
            self.running = Some((request, Box::pin(task)));
        }
    }

    pub(crate) fn prepare(
        &mut self,
        frame: &mut ViewFrame,
        size: DeviceSize,
        scale: RasterScale,
        waker: Option<&Waker>,
    ) {
        let limits = self.limits.get();
        frame.zoom.limits = Some(self.limits.clone());
        let mut next = None;
        let mut finished = None;
        let mut count = 0;
        for draw in frame.draws_mut() {
            let Draw::Svg {
                asset,
                origin,
                size: extent,
                clip,
                tint,
                ..
            } = draw
            else {
                continue;
            };
            // Count SVGs only, so unrelated labels and decorations can come and go.
            let slot = count;
            count += 1;
            let bounds = (*origin, *extent);
            if asset.zoom_preview {
                if SvgRegion::preview_bounds(asset, bounds, scale).is_some() {
                    self.previews
                        .insert(slot, Tree(Arc::downgrade(asset.tree())));
                } else {
                    self.previews.remove(&slot);
                }
                continue;
            }
            let Some(tree) = self.previews.get(&slot) else {
                continue;
            };
            if waker.is_none() || tree.0.as_ptr() != Arc::as_ptr(asset.tree()) {
                self.previews.remove(&slot);
                continue;
            }
            let visible = clip_to_content(scale.bounds(*origin, *extent), clip.as_deref(), scale)
                .intersect(Clip::canvas(size));
            if visible.empty() {
                self.previews.remove(&slot);
                continue;
            }
            let Ok(region) = SvgRegion::select(
                asset,
                bounds,
                scale,
                visible,
                size,
                if tint.is_some() {
                    limits.mask
                } else {
                    limits.color
                },
                limits.dimension,
            ) else {
                self.previews.remove(&slot);
                continue;
            };
            let request = Request {
                raster: region.raster,
                mask: tint.is_some(),
            };
            if self.wanted.as_ref() == Some(&request) && self.ready.is_some() {
                finished = Some(request);
                self.previews.remove(&slot);
                continue;
            }
            if next.is_none() || self.wanted.as_ref() == Some(&request) {
                next = Some(request);
            }
            asset.zoom_preview = true;
        }
        self.previews.retain(|slot, _| *slot < count);
        if let (Some(Request { raster, mask }), Some(result)) = (finished, self.ready.take()) {
            match result {
                Ok(pixels) => frame.zoom.pixels.set(PreparedSvg(Some(Box::new(Ready {
                    raster,
                    mask,
                    pixels: Rc::new(pixels),
                })))),
                Err(error) => log::warn!("refining SVG after zoom: {error}"),
            }
        }
        self.wanted = next;
        if let Some(waker) = waker {
            self.poll(waker);
        }
    }
}

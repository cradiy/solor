use super::{Feedback, PreparedSvg, Ready, Request, SvgRaster, SvgRegion, Tree};
use crate::{
    Draw, Instant, SvgAsset, ViewFrame,
    raster::{Clip, DeviceSize, RasterScale, clip_to_content},
};
use rustc_hash::FxHashMap;
use std::{
    future::Future,
    io,
    pin::Pin,
    rc::Rc,
    sync::Arc,
    task::{Context, Poll, Waker},
};

struct Preview {
    tree: Tree,
    bounds: [f64; 4],
    sampled: Instant,
}

enum Prediction {
    Matched,
    Upcoming(Request),
}

struct Sampling<'a> {
    asset: &'a SvgAsset,
    clip: Clip,
    size: DeviceSize,
    pixels: u64,
    dimension: u32,
    mask: bool,
}

impl Sampling<'_> {
    fn preview(&self, bounds: [f64; 4], previous: &SvgRaster) -> Option<Request> {
        let [x, y, w, h] = bounds;
        let visible = self.clip.intersect(Clip {
            left: x.round() as i64,
            top: y.round() as i64,
            right: (x + w).round() as i64,
            bottom: (y + h).round() as i64,
        });
        if visible.empty() {
            return None;
        }
        let mut region = SvgRegion::preview(
            self.asset,
            bounds,
            visible,
            self.size,
            self.pixels,
            self.dimension,
        )?;
        region.reuse_preview(previous, visible);
        Some(Request {
            raster: region.raster,
            mask: self.mask,
        })
    }

    fn upcoming(
        &self,
        old: [f64; 4],
        mut now: [f64; 4],
        current: &Request,
    ) -> Option<(Request, u32)> {
        if now == old {
            return None;
        }
        // Extrapolate anchored scaling and panning for a few input samples.
        // Only the first different crop is worth preparing.
        let ratio = now[2].max(now[3]) / old[2].max(old[3]);
        let mut step: [f64; 4] = std::array::from_fn(|i| now[i] - old[i]);
        for advance in 1..=4 {
            for (value, delta) in now.iter_mut().zip(&mut step) {
                *delta *= ratio;
                *value += *delta;
            }
            let next = self.preview(now, &current.raster)?;
            if &next != current {
                return Some((next, advance));
            }
        }
        None
    }
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
impl Request {
    async fn run(self) -> io::Result<Vec<u8>> {
        solor_io::run_blocking_when_ready(move || self.raster.rasterize(self.mask)).await?
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
type RasterPixels = js_sys::Uint8Array;
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
type RasterPixels = Vec<u8>;

type RasterTask = Pin<Box<dyn Future<Output = io::Result<RasterPixels>>>>;

// Each window has at most one running raster and one replaceable destination.
// Recheck the destination on both completion and presentation.
#[derive(Default)]
pub(crate) struct Zoom {
    previews: FxHashMap<usize, Preview>,
    feedback: Rc<Feedback>,
    preloading: bool,
    running: Option<(Request, RasterTask)>,
    wanted: Option<Request>,
    ready: Option<io::Result<Vec<u8>>>,
}

impl Zoom {
    pub(crate) fn ready(&self) -> bool {
        !self.preloading && self.ready.is_some()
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
                    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
                    let result = result.map(|pixels| pixels.to_vec());
                    self.ready = Some(result);
                }
                self.running = None;
                continue;
            }
            let Some(request) = self.wanted.clone() else {
                break;
            };
            let task = request.clone().run();
            self.running = Some((request, Box::pin(task)));
        }
    }

    pub(crate) fn trim_idle(&mut self) {
        if self.preloading {
            self.ready = None;
            self.wanted = None;
            self.preloading = false;
        }
    }

    fn predict(
        &self,
        sampling: &Sampling<'_>,
        previous: Preview,
        bounds: [f64; 4],
        now: Instant,
    ) -> Option<Prediction> {
        if previous.tree.0.as_ptr() != Arc::as_ptr(&sampling.asset.document) {
            return None;
        }
        // Direct GPU paths never request a raster. Only speculate on a crop
        // that actually went through the renderer's raster cache.
        let last = self.feedback.last.borrow();
        let (last, finished_at) = last.as_ref()?;
        if last.raster.tree != previous.tree {
            return None;
        }
        let current = sampling.preview(bounds, &last.raster)?;
        if self.preloading && self.wanted.as_ref() == Some(&current) && self.ready.is_some() {
            return Some(Prediction::Matched);
        }
        if last != &current {
            return None;
        }
        let (upcoming, steps) = sampling.upcoming(previous.bounds, bounds, &current)?;
        // A synchronous miss stretches that frame. Don't mistake its raster
        // time for spare time before the next sample.
        let gap = now.saturating_duration_since(previous.sampled.max(*finished_at));
        if self.wanted.as_ref() != Some(&upcoming) && self.feedback.cost.get() > gap * steps {
            return None;
        }
        Some(Prediction::Upcoming(upcoming))
    }

    pub(crate) fn prepare(
        &mut self,
        frame: &mut ViewFrame,
        size: DeviceSize,
        scale: RasterScale,
        waker: Option<&Waker>,
    ) {
        let now = Instant::now();
        let limits = self.feedback.limits.get();
        let mut preload = None;
        let mut next = None;
        let mut finished = false;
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
            let mask = tint.is_some();
            let pixels = if mask { limits.mask } else { limits.color };
            let clip = clip_to_content(Clip::canvas(size), clip.as_deref(), scale);
            if asset.zoom_preview {
                let Some(rect) = SvgRegion::preview_bounds(asset, bounds, scale) else {
                    self.previews.remove(&slot);
                    continue;
                };
                let prev = self.previews.insert(
                    slot,
                    Preview {
                        tree: Tree(Arc::downgrade(&asset.document)),
                        bounds: rect,
                        sampled: now,
                    },
                );
                if let Some(prev) = prev
                    && waker.is_some()
                {
                    let sampling = Sampling {
                        asset,
                        clip,
                        size,
                        pixels,
                        dimension: limits.dimension,
                        mask,
                    };
                    match self.predict(&sampling, prev, rect, now) {
                        Some(Prediction::Matched) => finished = true,
                        Some(Prediction::Upcoming(request)) => preload = Some(request),
                        None => {}
                    }
                }
                continue;
            }
            let Some(prev) = self.previews.get(&slot) else {
                continue;
            };
            if waker.is_none() || prev.tree.0.as_ptr() != Arc::as_ptr(&asset.document) {
                self.previews.remove(&slot);
                continue;
            }
            let visible = scale.bounds(*origin, *extent).intersect(clip);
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
                pixels,
                limits.dimension,
            ) else {
                self.previews.remove(&slot);
                continue;
            };
            let request = Request {
                raster: region.raster,
                mask,
            };
            if self.wanted.as_ref() == Some(&request) && self.ready.is_some() {
                finished = true;
                self.previews.remove(&slot);
                continue;
            }
            if next.is_none() || self.wanted.as_ref() == Some(&request) {
                next = Some(request);
            }
            asset.zoom_preview = true;
        }
        self.previews.retain(|slot, _| *slot < count);
        let mut prepared = PreparedSvg {
            feedback: Some(Rc::clone(&self.feedback)),
            ready: None,
        };
        if finished
            && let Some(request) = self.wanted.take()
            && let Some(result) = self.ready.take()
        {
            match result {
                Ok(pixels) => {
                    prepared.ready = Some(Box::new(Ready {
                        request,
                        pixels: Rc::new(pixels),
                    }))
                }
                Err(error) => log::warn!("refining SVG after zoom: {error}"),
            }
        }
        frame.zoom.set(prepared);
        // Dropping a Web task stops its worker. Only interrupt it for an
        // exact crop, not for every change in the predicted zoom direction.
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        if let Some(exact) = &next
            && self
                .running
                .as_ref()
                .is_some_and(|(running, _)| running != exact)
        {
            self.running = None;
        }
        self.preloading = next.is_none() && preload.is_some();
        let next = next.or(preload);
        if next != self.wanted {
            self.ready = None;
        }
        self.wanted = next;
        if let Some(waker) = waker {
            self.poll(waker);
        }
    }
}

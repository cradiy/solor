use solor::{
    DisplayImage, Draw, Fill, ImageSampling, ViewFrame,
    layout::{Origin, Size},
    px,
    raster::{Clip, RasterScale},
};
use solor_media_core::BrowserVideoFrame;
use wasm_bindgen::{JsValue, prelude::wasm_bindgen};
use web_sys::{HtmlCanvasElement, HtmlVideoElement};

#[wasm_bindgen(module = "/src/presentation/video.js")]
extern "C" {
    fn create_video_layers(canvas: &HtmlCanvasElement) -> JsValue;
    fn sync_video_layers(owner: &JsValue, layers: &js_sys::Array) -> bool;
    fn clear_video_layers(owner: &JsValue);
}

#[derive(Default)]
pub(super) struct Layers {
    owner: Option<JsValue>,
}

impl Drop for Layers {
    fn drop(&mut self) {
        self.clear();
    }
}

impl Layers {
    pub(super) fn clear(&self) {
        if let Some(owner) = &self.owner {
            clear_video_layers(owner);
        }
    }

    pub(super) fn apply(
        &mut self,
        canvas: &HtmlCanvasElement,
        frame: &mut ViewFrame,
        size: Size,
        scale: RasterScale,
    ) -> bool {
        let videos = candidates(frame, size, scale);
        if videos.is_empty() {
            self.clear();
            return false;
        }

        let owner = self
            .owner
            .get_or_insert_with(|| create_video_layers(canvas));
        let layers = js_sys::Array::new();
        for video in &videos {
            let values = js_sys::Array::new();
            values.push(video.element.as_ref());
            let logical = |edge| edge as f64 / scale.0;
            let left = logical(video.visible.left);
            let top = logical(video.visible.top);
            let fitted_left = logical(video.fitted.left);
            let fitted_top = logical(video.fitted.top);
            // The browser snaps the video and its clip in separate compositor layers.
            let bleed = logical(1);
            for value in [
                left,
                top,
                logical(video.visible.right) - left,
                logical(video.visible.bottom) - top,
                fitted_left - left - bleed,
                fitted_top - top - bleed,
                logical(video.fitted.right) - fitted_left + 2.0 * bleed,
                logical(video.fitted.bottom) - fitted_top + 2.0 * bleed,
            ] {
                values.push(&value.into());
            }
            layers.push(&values);
        }
        if !sync_video_layers(owner, &layers) {
            return false;
        }
        let cutout = solor_render_cpu::underlay::fill();
        let px = |edge: i64| px((edge as f64 / scale.0) as f32);
        let draws = frame.draws_mut();
        for video in videos {
            let clip = video.visible;
            draws[video.index] = Draw::Fill {
                clip: None,
                origin: Origin {
                    x: px(clip.left),
                    y: px(clip.top),
                },
                size: Size {
                    width: px(clip.right - clip.left),
                    height: px(clip.bottom - clip.top),
                },
                corner_curve: Default::default(),
                corner_radii: Default::default(),
                fill: cutout.clone(),
            };
        }
        true
    }
}

struct Candidate {
    index: usize,
    element: HtmlVideoElement,
    fitted: Clip,
    visible: Clip,
}

fn candidates(frame: &ViewFrame, size: Size, scale: RasterScale) -> Vec<Candidate> {
    let Ok(physical) = scale.buffer_size(size) else {
        return Vec::new();
    };
    let viewport = Clip::canvas(physical);
    let mut videos = Vec::<Candidate>::new();
    for (index, draw) in frame.draws().iter().enumerate() {
        if !videos.is_empty() && reads_backdrop(draw) {
            return Vec::new();
        }
        let Draw::Fill {
            clip,
            origin,
            size,
            fill: Fill::Image(image),
            corner_radii,
            ..
        } = draw
        else {
            continue;
        };
        let DisplayImage::Surface(surface) = image.asset() else {
            continue;
        };
        let Some(browser) = surface
            .backing()
            .and_then(|b| b.downcast_ref::<BrowserVideoFrame>())
        else {
            continue;
        };
        if !image.allows_live_presentation()
            || *corner_radii != Default::default()
            || clip.as_ref().is_some_and(|clip| clip.rounded.is_some())
            || image.sampling() != ImageSampling::Linear
            || image.source_bounds() != Clip::canvas(surface.dimensions())
        {
            continue;
        }
        let Some(element) = browser.opaque_element() else {
            continue;
        };
        let Ok((offset, fitted_size)) = image.bounds(*size) else {
            continue;
        };
        let x = f64::from(origin.x) + f64::from(offset.x);
        let y = f64::from(origin.y) + f64::from(offset.y);
        let fitted = Clip {
            left: scale.edge(x),
            top: scale.edge(y),
            right: scale.edge(x + f64::from(fitted_size.width)),
            bottom: scale.edge(y + f64::from(fitted_size.height)),
        };
        let mut visible = fitted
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
        if visible.empty() {
            continue;
        }
        if videos.iter().any(|v| v.element == element) {
            return Vec::new();
        }
        videos.push(Candidate {
            index,
            element,
            fitted,
            visible,
        });
    }
    videos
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

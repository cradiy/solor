//! Draws Solor frames into a GPU texture.
mod adapter;
pub use adapter::{GpuAdapter, GpuRequirements};
mod backdrop;
mod bloom;
mod border;
mod brush;
mod cache;
pub use cache::{GpuCacheBudget, GpuCacheStats, GpuTextureStats};
mod canvas;
pub use canvas::{GpuCanvasFrame, GpuPaintExt, cached_gpu_canvas, gpu_canvas};
#[cfg(target_os = "linux")]
pub mod dma_buf;
mod effect;
mod hooks;
mod images;
pub use hooks::{
    GpuDeviceWatch, GpuFrame, GpuRenderHooks, GpuStage, GpuWindowExt, PresentedFrame,
    WindowGpuContext,
};
pub use images::{ImageSampler, ImageTexture, SampledImage};
mod layers;
mod masks;
mod pair;
mod path;
mod pipelines;
pub use pipelines::SharedPipelines;
mod readback;
mod shadow;
mod texture;
mod timing;
pub use texture::GpuTextureSurface;
pub use timing::GpuTiming;
pub mod video;
mod viewport;
use anyhow::{Context as _, Result, ensure};
use images::{FrameImages, Images, TextureSource};
use solor::{
    ColorSpace, Draw, EffectShader, Fill, GradientKind, Rgba, Transform2D, ViewFrame,
    layout::{Origin, Size},
    px,
    raster::{Clip, DeviceSize, RasterScale, glyphs::GlyphRasterizer, shift_draws, svg::SvgRegion},
};
use std::ops::Range;
pub use viewport::GpuViewport;
use wgpu::{BufferUsages, TextureFormat};

/// Pipelines and upload buffers for one device and SDR render-target format.
pub struct Renderer {
    timer: Option<Box<timing::Timer>>,
    cache_budget: GpuCacheBudget,
    #[cfg(not(target_arch = "wasm32"))]
    window_previews: bool,
    layer_activity: cache::Activity,
    canvas_activity: cache::Activity,
    snapshot_allocations: u64,
    device: wgpu::Device,
    queue: wgpu::Queue,
    format: TextureFormat,
    pipelines: SharedPipelines,
    capture_blit: std::cell::OnceCell<wgpu::util::TextureBlitter>,
    backdrop_snapshot: Option<layers::Layer>,
    backdrop: Option<backdrop::Filter>,
    layers: Vec<layers::Layer>,
    canvas_targets: Vec<canvas::Target>,
    images: Images,
    masks: masks::Atlas,
    rasterizer: GlyphRasterizer,
    files: solor::ImageCache,
    effects: Vec<effect::Pipeline>,
    pairs: Vec<pair::Pipeline>,
    pair_frame: u64,
    buffers: Option<Buffers>,
    outputs: viewport::Outputs,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Material {
    Brush,
    Composite(layers::Composite),
    Pair {
        pipeline: usize,
        first_offset: isize,
        second_offset: isize,
    },
    BackdropEffect {
        pipeline: usize,
        previous_offset: Option<isize>,
    },
    Blur,
    Border {
        patterned: bool,
    },
    Shadow,
    Path,
    Underline,
    Effect(usize),
    Image(usize),
    Canvas(usize),
    ImagePath(usize),
    Mask {
        page: usize,
        effect: Option<usize>,
    },
    ColorMask {
        page: usize,
    },
}

struct Batch {
    material: Material,
    clip: u32,
    instances: Range<u32>,
}

#[derive(Default)]
struct ClipTable<'a> {
    last: Option<(&'a solor::RoundedClips, u32)>,
}

impl<'a> ClipTable<'a> {
    fn index(
        &mut self,
        clip: Option<&'a solor::ContentClip>,
        scale: RasterScale,
        data: &mut Vec<[[f32; 4]; 2]>,
    ) -> u32 {
        let Some(shapes) = clip.and_then(|c| c.rounded.as_deref()) else {
            return 0;
        };
        if let Some((last, index)) = self.last
            && std::ptr::eq(last, shapes)
        {
            return index;
        }
        let index = data.len();
        data.push([[0.; 4]; 2]);
        let physical = |v: solor::Pixels| (f64::from(v) * scale.0) as f32;
        for shape in shapes.iter() {
            let r = shape.radii;
            data.push([
                [
                    shape.origin.x,
                    shape.origin.y,
                    shape.size.width,
                    shape.size.height,
                ]
                .map(physical),
                pack_radii(
                    [r.top_left, r.top_right, r.bottom_right, r.bottom_left].map(physical),
                    shape.corner_curve,
                ),
            ]);
        }
        data[index][0][0] = f32::from_bits((index + 1) as u32);
        data[index][0][1] = f32::from_bits(data.len() as u32);
        self.last = Some((shapes, index as u32));
        index as u32
    }
}

struct FrameData {
    quads: Vec<[[f32; 4]; 6]>,
    stops: Vec<[[f32; 4]; 2]>,
    images: FrameImages,
    canvases: Vec<canvas::Request>,
    passes: Vec<layers::Pass>,
}

type ScenePass<'a> = dyn FnMut(&mut wgpu::CommandEncoder, &wgpu::TextureView) -> Result<()> + 'a;

enum Recording<'a> {
    Window(&'a mut wgpu::CommandEncoder, &'a mut ScenePass<'a>),
    Immediate(&'a mut wgpu::CommandEncoder),
    External(&'a mut wgpu::CommandEncoder),
}

struct Buffers {
    quads: wgpu::Buffer,
    stops: wgpu::Buffer,
    group: wgpu::BindGroup,
}

// The sign carries the curve in existing quad and clip records. A zero radius
// has the same silhouette for both profiles.
fn pack_radii(radii: [f32; 4], curve: solor::CornerCurve) -> [f32; 4] {
    match curve {
        solor::CornerCurve::Circular => radii,
        solor::CornerCurve::G2 => radii.map(|r| -r),
    }
}

fn rgba(color: Rgba) -> [f32; 4] {
    [color.red, color.green, color.blue, color.alpha].map(|c| f32::from(c) / 255.)
}

struct GradientBrush {
    params: [f32; 4],
    ramp: [f32; 4],
    oklab: f32,
}

impl GradientBrush {
    fn points(g: &solor::PointGradient, stops: &mut Vec<[[f32; 4]; 2]>) -> Self {
        let first = stops.len();
        for p in g.points() {
            let [r, g, b, a] = rgba(p.color);
            stops.push([
                [r * a, g * a, b * a, a],
                [p.position[0], p.position[1], 1. / p.radius, 0.],
            ]);
        }
        Self {
            params: [0., 0., 1., 4.],
            ramp: [first as f32, 4., 0., 0.],
            oklab: 0.,
        }
    }

    fn prepare(
        g: &solor::Gradient,
        size: solor::layout::Size,
        stops: &mut Vec<[[f32; 4]; 2]>,
    ) -> Self {
        let (w, h) = (size.width.get(), size.height.get());
        let space = g.interpolation_space();
        let oklab = f32::from(space == ColorSpace::Oklab);
        let ramp = Self::prepare_ramp(g, stops);
        let angle = (g.angle_degrees() - 90.).to_radians();
        let (sin, cos) = angle.sin_cos();
        let opacity = g.alpha_multiplier();
        let params = match g.kind() {
            GradientKind::Linear => {
                let (dx, dy) = (cos * w / w.max(h), sin * h / w.max(h));
                let length = dx.hypot(dy) * if dx.abs() > dy.abs() { w } else { h };
                [dx / length, dy / length, opacity, 0.]
            }
            GradientKind::Radial => [0., 0., opacity, 1.],
            GradientKind::Angular => [angle, 0., opacity, 2.],
            GradientKind::Diamond => [cos, sin, opacity, 3.],
        };
        Self {
            params,
            ramp,
            oklab,
        }
    }

    fn prepare_ramp(g: &solor::Gradient, stops: &mut Vec<[[f32; 4]; 2]>) -> [f32; 4] {
        let mut ramp = [0.; 4];
        ramp[0] = stops.len() as f32;
        ramp[1] = g.stops().len() as f32;
        for (index, s) in g.stops().iter().enumerate() {
            let color = color::AlphaColor::<color::Srgb>::new(rgba(s.color));
            let components = match g.interpolation_space() {
                ColorSpace::Srgb => color.premultiply().components,
                ColorSpace::Oklab => color.convert::<color::Oklab>().premultiply().components,
            };
            let midpoint = g.gradient_midpoint_at(index).unwrap_or(0.5);
            stops.push([components, [s.offset, 0.5f32.ln() / midpoint.ln(), 0., 0.]]);
        }
        ramp[2] = g.repeat_phase().unwrap_or(-1.);
        ramp[3] = g.seam_width();
        ramp
    }
}

const BRUSH: &str = concat!(include_str!("gradient.wgsl"), include_str!("brush.wgsl"));

impl Renderer {
    /// Creates a renderer for an RGBA8 or BGRA8 unorm target using encoded sRGB colors.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: TextureFormat) -> Result<Self> {
        let pipelines = SharedPipelines::new(device, format)?;
        Ok(Self::with_pipelines(device, queue, pipelines))
    }

    /// Creates a renderer reusing immutable pipelines and layouts compiled for the same
    /// device and render-target format.
    pub fn with_pipelines(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pipelines: SharedPipelines,
    ) -> Self {
        let format = pipelines.format();
        let (image_bindings, image_sampler) = pipelines.image_parts();
        let images = Images::with_parts(device, queue, image_bindings, image_sampler);
        Self {
            backdrop: None,
            capture_blit: Default::default(),
            backdrop_snapshot: None,
            layers: Vec::new(),
            canvas_targets: Vec::new(),
            masks: Default::default(),
            timer: None,
            cache_budget: Default::default(),
            #[cfg(not(target_arch = "wasm32"))]
            window_previews: false,
            layer_activity: Default::default(),
            canvas_activity: Default::default(),
            snapshot_allocations: 0,
            rasterizer: Default::default(),
            images,
            files: Default::default(),
            device: device.clone(),
            queue: queue.clone(),
            format,
            pipelines,
            effects: Vec::new(),
            pairs: Vec::new(),
            pair_frame: 0,
            buffers: None,
            outputs: Default::default(),
        }
    }

    /// Returns the shared immutable pipeline handle used by this renderer.
    pub fn shared_pipelines(&self) -> SharedPipelines {
        self.pipelines.clone()
    }

    /// Align vertical text origins to half device pixels at 2x density and above
    /// to reduce glyph atlas churn during scrolling.
    pub fn with_half_pixel_text(mut self) -> Self {
        self.rasterizer = self.rasterizer.with_half_pixel_text();
        self
    }

    /// Clears the target and draws the frame in paint order.
    pub fn draw(
        &mut self,
        frame: &ViewFrame,
        target: &wgpu::TextureView,
        size: DeviceSize,
        scale: RasterScale,
        clear: wgpu::Color,
    ) -> Result<()> {
        self.draw_with_load(frame, target, size, scale, wgpu::LoadOp::Clear(clear))
    }

    /// Blends the frame over an initialized render target. Backdrop effects sample
    /// earlier draws in this frame. Include the scene as an image to sample it too.
    pub fn draw_over(
        &mut self,
        frame: &ViewFrame,
        target: &wgpu::TextureView,
        size: DeviceSize,
        scale: RasterScale,
    ) -> Result<()> {
        self.draw_with_load(frame, target, size, scale, wgpu::LoadOp::Load)
    }

    fn draw_with_load(
        &mut self,
        frame: &ViewFrame,
        target: &wgpu::TextureView,
        size: DeviceSize,
        scale: RasterScale,
        load: wgpu::LoadOp<wgpu::Color>,
    ) -> Result<()> {
        let timer = frame.submission_timer();
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let sample = self.begin_timing(&mut encoder, frame);
        self.record(
            Recording::Immediate(&mut encoder),
            frame,
            target,
            size,
            scale,
            load,
        )?;
        self.submit(encoder, timer, sample);
        Ok(())
    }

    fn submit(
        &self,
        mut encoder: wgpu::CommandEncoder,
        timer: solor::platform::SubmissionTimer<'_>,
        sample: Option<timing::Sample>,
    ) -> wgpu::SubmissionIndex {
        #[cfg(not(target_arch = "wasm32"))]
        let timed = sample.is_some();
        self.finish_timing(&mut encoder, sample);
        let commands = encoder.finish();
        let index = timer.submit(|| self.queue.submit([commands]));
        #[cfg(not(target_arch = "wasm32"))]
        if timed {
            let device = self.device.clone();
            let submission_index = Some(index.clone());
            solor_io::IoExecutor::default().dispatch(move || {
                if let Err(error) = device.poll(wgpu::PollType::Wait {
                    submission_index,
                    timeout: None,
                }) {
                    log::warn!("polling GPU timestamps: {error}");
                }
            });
        }
        index
    }

    /// Records UI into a caller-owned encoder. Submit it on this renderer's queue.
    /// Use `Load` to overlay an initialized target. Backdrop reads see only UI draws.
    /// Multiple calls may share an encoder. Submit recordings in order before
    /// using this renderer for an immediate draw or capture.
    pub fn encode(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        frame: &ViewFrame,
        target: &wgpu::TextureView,
        size: DeviceSize,
        scale: RasterScale,
        load: wgpu::LoadOp<wgpu::Color>,
    ) -> Result<()> {
        self.record(
            Recording::External(encoder),
            frame,
            target,
            size,
            scale,
            load,
        )
    }

    fn clear_captures(&mut self) {
        for target in &mut self.canvas_targets {
            target.invalidate();
        }
        self.clear_layer_captures();
    }

    fn clear_layer_captures(&mut self) {
        for layer in &mut self.layers {
            layer.capture = None;
        }
    }

    fn record(
        &mut self,
        recording: Recording<'_>,
        frame: &ViewFrame,
        target: &wgpu::TextureView,
        size: DeviceSize,
        scale: RasterScale,
        load: wgpu::LoadOp<wgpu::Color>,
    ) -> Result<()> {
        // An external encoder can be discarded without executing its layer passes.
        let external = matches!(recording, Recording::External(_));
        if external {
            self.clear_captures();
        }
        self.pair_frame = self.pair_frame.wrapping_add(1);
        self.images.prepared = frame.take_prepared_svg(|| solor::raster::svg::SvgRasterLimits {
            color: self.svg_cache_pixels(false),
            mask: self.svg_cache_pixels(true),
            dimension: self.device.limits().max_texture_dimension_2d,
        });
        let result = self.encode_frame(recording, frame, target, size, scale, load);
        self.images.prepared = Default::default();
        let reused_cached_layer = result.as_ref().copied().unwrap_or(false);
        if external || result.is_err() {
            self.clear_captures();
        }
        self.enforce_cache_budget();
        self.trim_pair_pipelines();
        if !reused_cached_layer {
            self.effects.retain_mut(|p| std::mem::take(&mut p.used));
        }
        result.map(|_| ())
    }

    fn effect_pipeline(&mut self, shader: &EffectShader, target: effect::Target) -> Result<usize> {
        if let Some(index) = self
            .effects
            .iter()
            .position(|p| p.shader == *shader && p.target == target)
        {
            self.effects[index].used = true;
            return Ok(index);
        }
        let layout = match target {
            effect::Target::Fill | effect::Target::Underline | effect::Target::Path => {
                self.pipelines.layout()
            }
            effect::Target::Mask => self.pipelines.texture_layout(),
        };
        let pipeline = effect::pipeline(
            &self.device,
            layout,
            self.format,
            solor::raster::shader_program(shader),
            target,
        )?;
        let index = self.effects.len();
        self.effects.push(effect::Pipeline {
            shader: shader.clone(),
            target,
            pipeline,
            used: true,
        });
        Ok(index)
    }

    fn capture_layer(
        &mut self,
        draws: &[Draw],
        size: DeviceSize,
        scale: RasterScale,
        depth: usize,
        frame: &mut FrameData,
    ) -> Option<Clip> {
        let start = frame.passes.len();
        let first = frame.quads.len();
        frame.passes.push(layers::Pass::new(
            depth,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        ));
        self.record_draws(draws, size, scale, depth, frame);
        let passes = &mut frame.passes[start..];
        let batches = passes
            .iter()
            .filter(|p| p.depth == depth)
            .flat_map(|p| &p.batches);
        let quads = batches
            .flat_map(|b| &frame.quads[b.instances.start as usize..b.instances.end as usize]);
        let samples = passes.iter().filter(|p| p.depth == depth).flat_map(|p| {
            p.blur
                .as_ref()
                .map(|blur| blur.sample_bounds)
                .into_iter()
                .chain(p.snapshot_bounds)
        });
        let Some(region) = layers::paint_bounds(quads, size)
            .into_iter()
            .chain(samples)
            .reduce(Clip::union)
        else {
            frame.passes.truncate(start);
            frame.quads.truncate(first);
            return None;
        };
        if region != Clip::canvas(size) {
            for pass in passes.iter_mut().filter(|p| p.depth == depth) {
                pass.region = Some(region);
                if let Some(blur) = &pass.blur {
                    blur.set_source_region(&mut frame.quads, region);
                }
            }
        }
        Some(region)
    }

    fn record_draws(
        &mut self,
        draws: &[Draw],
        size: DeviceSize,
        scale: RasterScale,
        depth: usize,
        frame: &mut FrameData,
    ) {
        let mut clips = ClipTable::default();
        for (index, cmd) in draws.iter().enumerate() {
            let clip_id = clips.index(cmd.content_clip(), scale, &mut frame.stops);
            if matches!(
                cmd,
                Draw::ProgressiveBlur { .. }
                    | Draw::Pixelate { .. }
                    | Draw::Bloom { .. }
                    | Draw::LayerPair { .. }
                    | Draw::BackdropEffect { .. }
            ) {
                if let Err(error) = self.record_composition(cmd, size, scale, depth, clip_id, frame)
                {
                    log::warn!(
                        "GPU draw #{} (Draw::{}): {error:#}",
                        index + 1,
                        draw_name(cmd)
                    );
                }
                continue;
            }
            if let Draw::Masked {
                mask,
                content,
                clip,
            } = cmd
            {
                let start = frame.passes.len();
                let first = frame.quads.len();
                let Some(color) = self.capture_layer(content, size, scale, depth + 1, frame) else {
                    continue;
                };
                let mask_start = frame.passes.len();
                let coverage = self.capture_layer(mask, size, scale, depth + 2, frame);
                let Some((coverage, output)) = coverage
                    .map(|m| (m, m.intersect(color)))
                    .filter(|(_, r)| !r.empty())
                else {
                    frame.passes.truncate(start);
                    frame.quads.truncate(first);
                    continue;
                };
                let unit = scale.0 as f32;
                let bounds = [
                    output.left as f32 / unit,
                    output.top as f32 / unit,
                    output.right as f32 / unit,
                    output.bottom as f32 / unit,
                ];
                let clip_rect = clip_to_logical(
                    clip.as_deref(),
                    size.width as f32 / unit,
                    size.height as f32 / unit,
                );
                let visible = [
                    bounds[0].max(clip_rect[0]),
                    bounds[1].max(clip_rect[1]),
                    bounds[2].min(clip_rect[2]),
                    bounds[3].min(clip_rect[3]),
                ];
                let clipped = output.intersect(Clip {
                    left: scale.edge(f64::from(visible[0])),
                    top: scale.edge(f64::from(visible[1])),
                    right: scale.edge(f64::from(visible[2])),
                    bottom: scale.edge(f64::from(visible[3])),
                });
                if clipped.empty() {
                    frame.passes.truncate(start);
                    frame.quads.truncate(first);
                    continue;
                }
                let color = layers::restrict_capture(
                    &mut frame.passes[start..mask_start],
                    depth + 1,
                    color,
                    clipped,
                );
                let coverage = layers::restrict_capture(
                    &mut frame.passes[mask_start..],
                    depth + 2,
                    coverage,
                    clipped,
                );
                let rect = [
                    clipped.left as f32 / unit,
                    clipped.top as f32 / unit,
                    (clipped.right - clipped.left) as f32 / unit,
                    (clipped.bottom - clipped.top) as f32 / unit,
                ];
                for (op, target, source, target_region, limits, clip_index) in [
                    (
                        layers::Composite::Mask,
                        depth + 1,
                        coverage,
                        Some(color),
                        bounds,
                        0,
                    ),
                    (
                        layers::Composite::Normal,
                        depth,
                        color,
                        None,
                        visible,
                        clip_id,
                    ),
                ] {
                    let index = frame.quads.len() as u32;
                    let mut quad = layers::composite_quad(
                        size,
                        scale,
                        rect,
                        limits,
                        None,
                        Origin::default(),
                        255,
                        None,
                        &mut frame.stops,
                    );
                    quad[1][2..].copy_from_slice(&[source.left as f32, source.top as f32]);
                    frame.quads.push(quad);
                    let mut pass = layers::Pass::new(target, wgpu::LoadOp::Load);
                    pass.region = target_region;
                    batch(
                        &mut pass.batches,
                        Material::Composite(op),
                        clip_index,
                        index..index + 1,
                    );
                    frame.passes.push(pass);
                }
                continue;
            }
            if let Draw::Group {
                clip,
                transform,
                alpha,
                gradient_map,
                blend_mode,
                draws,
            } = cmd
            {
                if transform.is_some_and(|t| !t.is_invertible()) {
                    continue;
                }
                if *blend_mode == solor::BlendMode::Normal
                    && *alpha == 255
                    && gradient_map.is_none()
                    && clip.is_none()
                    && let Some(m) = *transform
                    && is_pure_translation(m)
                {
                    let mut shifted = draws.clone();
                    if shift_draws(
                        &mut shifted,
                        Origin {
                            x: px(m.tx),
                            y: px(m.ty),
                        },
                    )
                    .is_ok()
                    {
                        self.record_draws(&shifted, size, scale, depth, frame);
                        continue;
                    }
                }
                let vw = size.width as f32 / scale.0 as f32;
                let vh = size.height as f32 / scale.0 as f32;
                let clip_rect = clip_to_logical(clip.as_deref(), vw, vh);
                if clip_rect[0] >= clip_rect[2] || clip_rect[1] >= clip_rect[3] {
                    continue;
                }
                let (shift, dest_rect, shifted_buf) = if let Some(m) = transform {
                    let Some((local_origin, local_size)) = logical_draw_bounds(draws, scale) else {
                        continue;
                    };
                    let (dst_origin, dst_size) = m.map_rect(local_origin, local_size);
                    let d0x = (dst_origin.x.get() - 1.0).max(clip_rect[0]);
                    let d0y = (dst_origin.y.get() - 1.0).max(clip_rect[1]);
                    let d1x = (dst_origin.x.get() + dst_size.width.get() + 1.0).min(clip_rect[2]);
                    let d1y = (dst_origin.y.get() + dst_size.height.get() + 1.0).min(clip_rect[3]);
                    if d0x >= d1x || d0y >= d1y {
                        continue;
                    }
                    let min_x = local_origin.x.get();
                    let min_y = local_origin.y.get();
                    let max_x = min_x + local_size.width.get();
                    let max_y = min_y + local_size.height.get();
                    let sx = if min_x < 1.0 {
                        1.0 - min_x
                    } else if max_x > vw - 1.0 {
                        (vw - 1.0 - max_x).max(-min_x)
                    } else {
                        0.0
                    };
                    let sy = if min_y < 1.0 {
                        1.0 - min_y
                    } else if max_y > vh - 1.0 {
                        (vh - 1.0 - max_y).max(-min_y)
                    } else {
                        0.0
                    };
                    let shift = Origin {
                        x: px(sx),
                        y: px(sy),
                    };
                    let shifted = if sx != 0.0 || sy != 0.0 {
                        let mut copy = draws.clone();
                        if shift_draws(&mut copy, shift).is_err() {
                            continue;
                        }
                        Some(copy)
                    } else {
                        None
                    };
                    (shift, [d0x, d0y, d1x - d0x, d1y - d0y], shifted)
                } else {
                    (
                        Origin::default(),
                        [
                            clip_rect[0],
                            clip_rect[1],
                            clip_rect[2] - clip_rect[0],
                            clip_rect[3] - clip_rect[1],
                        ],
                        None,
                    )
                };

                let child_draws = shifted_buf.as_deref().unwrap_or(draws);
                let Some(region) = self.capture_layer(child_draws, size, scale, depth + 1, frame)
                else {
                    continue;
                };
                let mut source_origin = [0.; 2];
                let mut dest_rect = dest_rect;
                if region != Clip::canvas(size) {
                    source_origin = [region.left as f32, region.top as f32];
                    if transform.is_none() {
                        let scale = scale.0 as f32;
                        dest_rect = [
                            source_origin[0] / scale,
                            source_origin[1] / scale,
                            (region.right - region.left) as f32 / scale,
                            (region.bottom - region.top) as f32 / scale,
                        ];
                    }
                }
                let index = frame.quads.len() as u32;
                let mut composite = layers::composite_quad(
                    size,
                    scale,
                    dest_rect,
                    clip_rect,
                    *transform,
                    shift,
                    *alpha,
                    gradient_map.as_ref(),
                    &mut frame.stops,
                );
                composite[1][2..].copy_from_slice(&source_origin);
                frame.quads.push(composite);
                let mut parent = layers::Pass::new(depth, wgpu::LoadOp::Load);
                if matches!(
                    blend_mode,
                    solor::BlendMode::Overlay
                        | solor::BlendMode::Darken
                        | solor::BlendMode::Lighten
                ) {
                    parent.snapshot_bounds =
                        layers::paint_bounds(std::iter::once(&composite), size);
                    if parent.snapshot_bounds.is_none() {
                        continue;
                    }
                }
                for &op in layers::Composite::operations(*blend_mode) {
                    batch(
                        &mut parent.batches,
                        Material::Composite(op),
                        clip_id,
                        index..index + 1,
                    );
                }
                frame.passes.push(parent);
                continue;
            }
            if matches!(cmd, Draw::BackdropBlur { .. }) {
                backdrop::Blur::record(cmd, size, scale, depth, clip_id, frame);
                continue;
            }
            let FrameData {
                quads,
                stops,
                images: frame_images,
                canvases,
                passes,
            } = frame;
            let active_pass = passes.last_mut().expect("active paint pass");
            let batches = &mut active_pass.batches;
            let quad_start = quads.len();
            let stop_start = stops.len();
            let batch_start = batches.len();
            let last_batch_end = batches.last().map(|batch| batch.instances.end);
            let result = (|| -> Result<()> {
                if let Draw::ImageBatch {
                    origin,
                    clip,
                    batch: images,
                } = cmd
                {
                    images::append_instances(quads, images, *origin, clip.as_deref(), size, scale);
                    if quads.len() > quad_start {
                        let image = frame_images
                            .index(TextureSource::Bitmap(images.image().clone().into()));
                        batch(
                            batches,
                            Material::Image(image),
                            clip_id,
                            quad_start as u32..quads.len() as u32,
                        );
                    }
                    return Ok(());
                }
                if let Draw::Shadow {
                    origin,
                    size: extent,
                    corner_radii,
                    corner_curve,
                    shadow,
                    clip,
                } = cmd
                {
                    let geometry = solor::raster::BoxShadowGeometry::new(
                        *origin,
                        *extent,
                        *corner_radii,
                        *shadow,
                        scale,
                    )
                    .with_curve(*corner_curve);
                    if let Some(quad) = shadow::quad(&geometry, clip.as_deref(), size, scale, stops)
                    {
                        let index = quads.len() as u32;
                        quads.push(quad);
                        batch(batches, Material::Shadow, clip_id, index..index + 1);
                    }
                    return Ok(());
                }
                let resolved_fill;
                let path = match cmd {
                    Draw::Polygon {
                        origin,
                        contours,
                        clip,
                        fill,
                        rule,
                    } => {
                        let Some(fill) = self.files.resolve_for_paint(fill) else {
                            return Ok(());
                        };
                        resolved_fill = fill;
                        Some(path::Path::polygon(
                            *origin,
                            contours,
                            clip.as_deref(),
                            &resolved_fill,
                            *rule,
                        )?)
                    }
                    Draw::Polyline {
                        origin,
                        contours,
                        clip,
                        ink,
                        width,
                        closed,
                    } => Some(path::Path::stroke(
                        *origin,
                        contours,
                        clip.as_deref(),
                        ink,
                        width.get(),
                        *closed,
                    )?),
                    _ => None,
                };
                if let Some(path) = path {
                    let first = quads.len();
                    path.record(size, scale, quads, stops)?;
                    if quads.len() > first {
                        let material = path.material(self, frame_images)?;
                        batch(batches, material, clip_id, first as u32..quads.len() as u32);
                    }
                    return Ok(());
                }
                let raster = match cmd {
                    Draw::Text {
                        clip,
                        origin,
                        size,
                        color,
                        ..
                    } => Some((clip, origin, size, Some(color))),
                    Draw::Svg {
                        clip,
                        origin,
                        size,
                        tint,
                        ..
                    } => Some((clip, origin, size, tint.as_ref())),
                    _ => None,
                };
                if let Some((clip, origin, extent, ink)) = raster {
                    let viewport = scale.bounds(*origin, *extent);
                    let bounds = clipped_pixels(viewport, clip.as_deref(), size, scale);
                    if bounds.empty() {
                        return Ok(());
                    }
                    let clip_edges = [
                        bounds.left as f32,
                        bounds.top as f32,
                        bounds.right as f32,
                        bounds.bottom as f32,
                    ];
                    let svg = if let Draw::Svg {
                        asset,
                        rounded_clip,
                        ..
                    } = cmd
                    {
                        let first = quads.len();
                        if rounded_clip.is_none()
                            && let Some(rect) =
                                SvgRegion::preview_bounds(asset, (*origin, *extent), scale)
                            && self.record_svg(asset, ink, rect, (bounds, size), quads, stops)
                        {
                            if quads.len() > first {
                                batch(
                                    batches,
                                    Material::Path,
                                    clip_id,
                                    first as u32..quads.len() as u32,
                                );
                            }
                            return Ok(());
                        }
                        let mut region = SvgRegion::select(
                            asset,
                            (*origin, *extent),
                            scale,
                            bounds,
                            size,
                            self.svg_cache_pixels(ink.is_some()),
                            self.device.limits().max_texture_dimension_2d,
                        )?;
                        let preview = region.density != [1.; 2];
                        let region_size = region.raster.size();
                        let width = region_size.width as f32;
                        let height = region_size.height as f32;
                        let rect = [
                            clip_edges[0],
                            clip_edges[1],
                            clip_edges[2] - clip_edges[0],
                            clip_edges[3] - clip_edges[1],
                        ];
                        let (rect, radii) = rounded_clip.as_ref().map_or((rect, [0.; 4]), |clip| {
                            let device = |v: solor::Pixels| (f64::from(v) * scale.0) as f32;
                            let r = clip.radii;
                            (
                                [
                                    device(clip.origin.x),
                                    device(clip.origin.y),
                                    device(clip.size.width),
                                    device(clip.size.height),
                                ],
                                pack_radii(
                                    [r.top_left, r.top_right, r.bottom_right, r.bottom_left]
                                        .map(device),
                                    clip.corner_curve,
                                ),
                            )
                        });
                        if ink.is_none() {
                            if preview && !region.raster.reusable() {
                                self.images.reuse_preview(&mut region, bounds);
                                frame_images.preview_crop = Some(region.raster.clone());
                            }
                            let image = frame_images.index(TextureSource::Svg(region.raster));
                            let [dx, dy] = region.density.map(|d| d as f32);
                            let sampling = if preview { -1. } else { 1. };
                            let index = quads.len() as u32;
                            quads.push([
                                rect,
                                radii,
                                clip_edges,
                                [
                                    region.origin[0] as f32 - rect[0],
                                    region.origin[1] as f32 - rect[1],
                                    width / dx,
                                    height / dy,
                                ],
                                [size.width as f32, size.height as f32, 1., sampling],
                                [0., 0., width, height],
                            ]);
                            batch(batches, Material::Image(image), clip_id, index..index + 1);
                            return Ok(());
                        }
                        if preview && !region.raster.reusable() {
                            self.masks.reuse_preview(&mut region, bounds);
                        }
                        Some((region, rect, radii))
                    } else {
                        None
                    };
                    let (paint_origin, paint_size) = match cmd {
                        Draw::Text {
                            span: Some(span), ..
                        } => span.gradient_box(*origin),
                        _ => None,
                    }
                    .map_or((*origin, *extent), |b| (b.origin, b.size));
                    let mut effect = None;
                    let (params, ramp, oklab) = match ink {
                        Some(solor::Ink::Solid(color)) if color.alpha == 0 => return Ok(()),
                        Some(solor::Ink::Solid(color)) => (rgba(*color), None, 0.),
                        Some(solor::Ink::Gradient(g)) => {
                            let brush = GradientBrush::prepare(g, paint_size, stops);
                            (brush.params, Some(brush.ramp), brush.oklab)
                        }
                        Some(solor::Ink::Shader(fill)) => {
                            effect =
                                Some(self.effect_pipeline(&fill.shader, effect::Target::Mask)?);
                            (fill.params, Some([0.; 4]), 0.)
                        }
                        _ => return Err(anyhow::anyhow!("unsupported mask ink")),
                    };
                    let paint_box = ramp.map_or(0., |ramp| {
                        let index = stops.len();
                        stops.push([
                            [
                                paint_origin.x.get(),
                                paint_origin.y.get(),
                                paint_size.width.get(),
                                paint_size.height.get(),
                            ],
                            ramp,
                        ]);
                        index as f32
                    });
                    let color_opacity = match ink {
                        Some(solor::Ink::Solid(color)) => f32::from(color.alpha) / 255.,
                        _ => 1.,
                    };
                    let filtered = svg.as_ref().is_some_and(|(r, ..)| r.density != [1.; 2]);
                    let mask_scale = if filtered { -scale.0 } else { scale.0 } as f32;
                    let mut emit = |page, color, rect: [f32; 4], radii, uv: [f32; 2]| {
                        let index = quads.len() as u32;
                        if color {
                            quads.push([
                                rect,
                                radii,
                                clip_edges,
                                [1., 1., 1., color_opacity],
                                [size.width as f32, size.height as f32, 1., 0.],
                                [uv[0], uv[1], 0., 0.],
                            ]);
                            batch(
                                batches,
                                Material::ColorMask { page },
                                clip_id,
                                index..index + 1,
                            );
                        } else {
                            quads.push([
                                rect,
                                radii,
                                clip_edges,
                                params,
                                [size.width as f32, size.height as f32, 1., oklab],
                                [uv[0], uv[1], paint_box, mask_scale],
                            ]);
                            batch(
                                batches,
                                Material::Mask { page, effect },
                                clip_id,
                                index..index + 1,
                            );
                        }
                    };
                    if let Some((region, rect, radii)) = svg {
                        let tile = self.masks.svg(
                            &self.device,
                            &self.queue,
                            &self.images,
                            region.raster,
                        )?;
                        let [u, v] = tile.uv.map(|p| p as f32);
                        let [dx, dy] = region.density.map(|d| d as f32);
                        let x = u + (rect[0] - region.origin[0] as f32) * dx;
                        let y = v + (rect[1] - region.origin[1] as f32) * dy;
                        let uv = if filtered {
                            let index = stops.len();
                            let [w, h] = tile.size.map(|p| p as f32);
                            stops.push([
                                [x, y, dx, dy],
                                [u + 0.5, v + 0.5, u + w - 0.5, v + h - 0.5],
                            ]);
                            [index as f32, 0.]
                        } else {
                            [x, y]
                        };
                        emit(tile.page, false, rect, radii, uv);
                    } else if let Draw::Text {
                        paragraph, span, ..
                    } = cmd
                    {
                        if let Some(raster) = &paragraph.platform_raster {
                            let span_bounds = span.as_ref().map_or(bounds, |s| {
                                paragraph.platform_span_clip(s, *origin, scale, bounds)
                            });
                            if span_bounds.empty() {
                                return Ok(());
                            }
                            let masks = self.masks.platform_text(
                                &self.device,
                                &self.queue,
                                &self.images,
                                raster,
                                (*origin, scale, span_bounds),
                            )?;
                            for (extent, tile) in masks {
                                emit(
                                    tile.page,
                                    false,
                                    [
                                        extent.left as f32,
                                        extent.top as f32,
                                        tile.size[0] as f32,
                                        tile.size[1] as f32,
                                    ],
                                    [0.; 4],
                                    tile.uv.map(|v| v as f32),
                                );
                            }
                            return Ok(());
                        }
                        #[derive(Clone, Copy, Default)]
                        struct GlyphQuad {
                            page: usize,
                            color: bool,
                            rect: [f32; 4],
                            uv: [f32; 2],
                        }
                        let mut pending = [GlyphQuad::default(); 32];
                        let mut len = 0;
                        let mut right = i64::MIN;
                        let mut flush = |glyphs: &mut [GlyphQuad]| {
                            glyphs.sort_unstable_by_key(|g| (g.color, g.page));
                            for g in glyphs {
                                emit(g.page, g.color, g.rect, [0.; 4], g.uv);
                            }
                        };
                        self.rasterizer.visit(
                            paragraph,
                            span.as_ref(),
                            *origin,
                            scale,
                            bounds,
                            |key, [x, y], rasterize| {
                                let Some(tile) = self.masks.resolve(
                                    &self.device,
                                    &self.queue,
                                    &self.images,
                                    key,
                                    rasterize,
                                )?
                                else {
                                    return Ok(());
                                };
                                let left = x.saturating_add(i64::from(tile.offset[0]));
                                let top = y.saturating_add(i64::from(tile.offset[1]));
                                if (Clip {
                                    left,
                                    top,
                                    right: left.saturating_add(tile.size[0].into()),
                                    bottom: top.saturating_add(tile.size[1].into()),
                                })
                                .intersect(bounds)
                                .empty()
                                {
                                    return Ok(());
                                }
                                // Only group disjoint masks. Overhangs, combining marks and
                                // line breaks can move left and must retain paint order.
                                if left < right || len == pending.len() {
                                    flush(&mut pending[..len]);
                                    len = 0;
                                }
                                right = left.saturating_add(i64::from(tile.size[0]));
                                pending[len] = GlyphQuad {
                                    page: tile.page,
                                    color: tile.color,
                                    rect: [
                                        left as f32,
                                        top as f32,
                                        tile.size[0] as f32,
                                        tile.size[1] as f32,
                                    ],
                                    uv: tile.uv.map(|v| v as f32),
                                };
                                len += 1;
                                Ok(())
                            },
                        )?;
                        flush(&mut pending[..len]);
                    }
                    return Ok(());
                }
                if let Draw::Border {
                    origin,
                    size: extent,
                    paint,
                    clip,
                } = cmd
                {
                    let Some(bounds) =
                        visible_bounds(*origin, *extent, clip.as_deref(), size, scale)
                    else {
                        return Ok(());
                    };
                    let (quad, material) = border::quad(
                        *origin,
                        *extent,
                        paint,
                        bounds,
                        (size, scale),
                        stops,
                        &mut self.files,
                    )
                    .map_err(anyhow::Error::msg)?;
                    let index = quads.len() as u32;
                    quads.push(quad);
                    batch(batches, material, clip_id, index..index + 1);
                    return Ok(());
                }
                if let Draw::Host {
                    origin,
                    size: extent,
                    clip,
                    primitive,
                } = cmd
                {
                    let Some(bounds) =
                        visible_bounds(*origin, *extent, clip.as_deref(), size, scale)
                    else {
                        return Ok(());
                    };
                    let (request, radii) =
                        canvas::Request::record(primitive, *extent, scale, &self.device)?;
                    let [w, h] = [extent.width.get(), extent.height.get()];
                    let index = quads.len() as u32;
                    quads.push([
                        [origin.x.get(), origin.y.get(), w, h],
                        radii,
                        bounds,
                        [0., 0., w, h],
                        [size.width as f32, size.height as f32, scale.0 as f32, 0.],
                        request.source(),
                    ]);
                    batch(
                        batches,
                        Material::Canvas(canvases.len()),
                        clip_id,
                        index..index + 1,
                    );
                    canvases.push(request);
                    return Ok(());
                }
                let underline_fill;
                let (origin, extent, clip, radii, fill, mut material) = match cmd {
                    Draw::Fill {
                        origin,
                        size,
                        clip,
                        corner_radii: r,
                        corner_curve,
                        fill,
                    } => (
                        origin,
                        size,
                        clip,
                        pack_radii(
                            [r.top_left, r.top_right, r.bottom_right, r.bottom_left]
                                .map(solor::Pixels::get),
                            *corner_curve,
                        ),
                        fill,
                        Material::Brush,
                    ),
                    Draw::WavyUnderline {
                        origin,
                        size,
                        clip,
                        color,
                    } => {
                        underline_fill = color.clone().into();
                        (
                            origin,
                            size,
                            clip,
                            [0.; 4],
                            &underline_fill,
                            Material::Underline,
                        )
                    }
                    _ => return Err(anyhow::anyhow!("command not implemented")),
                };
                let [w, h] = [extent.width.get(), extent.height.get()];
                if w == 0. || h == 0. {
                    return Ok(());
                }
                let Some(bounds) = visible_bounds(*origin, *extent, clip.as_deref(), size, scale)
                else {
                    return Ok(());
                };
                let Some(fill) = self.files.resolve_for_paint(fill) else {
                    return Ok(());
                };
                let (params, ramp, material_option) = match fill.as_ref() {
                    Fill::Solid(color) => (rgba(*color), [0.; 4], 0.),
                    Fill::Shader(f) => {
                        let target = if material == Material::Underline {
                            effect::Target::Underline
                        } else {
                            effect::Target::Fill
                        };
                        material = Material::Effect(self.effect_pipeline(&f.shader, target)?);
                        (f.params, [0.; 4], 0.)
                    }
                    Fill::Image(image) => {
                        let Some(params) = images::ImageParams::new(image, *extent)? else {
                            return Ok(());
                        };
                        let params = params.for_quad(*origin, *extent);
                        material = Material::Image(
                            frame_images.index(TextureSource::Bitmap(image.asset().clone())),
                        );
                        (params.fit, params.source, params.sampling)
                    }
                    other => {
                        let brush = brush::Brush::from_fill(other)
                            .ok_or_else(|| anyhow::anyhow!("unsupported fill"))?;
                        brush.parameters(*extent, scale, stops)
                    }
                };
                let index = quads.len() as u32;
                quads.push([
                    [origin.x.get(), origin.y.get(), w, h],
                    radii,
                    bounds,
                    params,
                    [
                        size.width as f32,
                        size.height as f32,
                        scale.0 as f32,
                        material_option,
                    ],
                    ramp,
                ]);
                batch(batches, material, clip_id, index..index + 1);
                Ok(())
            })()
            .with_context(|| format!("GPU draw #{} (Draw::{})", index + 1, draw_name(cmd)));
            if let Err(error) = result {
                active_pass.incomplete = true;
                quads.truncate(quad_start);
                stops.truncate(stop_start);
                batches.truncate(batch_start);
                if let Some(end) = last_batch_end {
                    batches[batch_start - 1].instances.end = end;
                }
                log::warn!("{error:#}");
            }
        }
    }

    fn root_needs_backdrop(draws: &[Draw], size: DeviceSize, scale: RasterScale) -> bool {
        let canvas = Clip::canvas(size);
        draws.iter().any(|draw| match draw {
            Draw::BackdropEffect {
                clip, origin, size: extent, ..
            } => {
                let domain = scale.bounds(*origin, *extent).intersect(canvas);
                !clipped_pixels(domain, clip.as_deref(), size, scale).empty()
            }
            Draw::BackdropBlur {
                clip, origin, size: extent, ..
            } => {
                let physical = |v: solor::Pixels| f64::from(v) * scale.0;
                let (x, y) = (physical(origin.x), physical(origin.y));
                let bounds = Clip {
                    left: x.floor() as i64,
                    top: y.floor() as i64,
                    right: (x + physical(extent.width)).ceil() as i64,
                    bottom: (y + physical(extent.height)).ceil() as i64,
                };
                !clipped_pixels(bounds, clip.as_deref(), size, scale).empty()
            }
            Draw::Group {
                blend_mode:
                    solor::BlendMode::Overlay | solor::BlendMode::Darken | solor::BlendMode::Lighten,
                alpha,
                draws: children,
                ..
            } => *alpha > 0 && !children.is_empty(),
            _ => false,
        })
    }

    fn build_frame_data(
        &mut self,
        draws: &[Draw],
        size: DeviceSize,
        scale: RasterScale,
        load: wgpu::LoadOp<wgpu::Color>,
        window_recording: bool,
        backdrop: bool,
    ) -> FrameData {
        let base_depth = usize::from(backdrop);
        let (base_load, present_load) =
            if backdrop && load == wgpu::LoadOp::Load && !window_recording {
                (
                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    wgpu::LoadOp::Load,
                )
            } else {
                (load, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT))
            };
        let mut frame_data = FrameData {
            quads: Vec::new(),
            stops: vec![[[0.; 4]; 2]],
            images: FrameImages::default(),
            canvases: Vec::new(),
            passes: vec![layers::Pass::new(base_depth, base_load)],
        };
        self.record_draws(draws, size, scale, base_depth, &mut frame_data);
        self.masks.flush(&self.queue);
        if backdrop {
            let vw = size.width as f32 / scale.0 as f32;
            let vh = size.height as f32 / scale.0 as f32;
            let index = frame_data.quads.len() as u32;
            frame_data.quads.push(layers::composite_quad(
                size,
                scale,
                [0., 0., vw, vh],
                [0., 0., vw, vh],
                None,
                Origin::default(),
                255,
                None,
                &mut frame_data.stops,
            ));
            let mut present = layers::Pass::new(0, present_load);
            batch(
                &mut present.batches,
                Material::Composite(layers::Composite::Normal),
                0,
                index..index + 1,
            );
            frame_data.passes.push(present);
        }
        frame_data
    }

    fn encode_frame(
        &mut self,
        mut recording: Recording<'_>,
        frame: &ViewFrame,
        target: &wgpu::TextureView,
        size: DeviceSize,
        scale: RasterScale,
        load: wgpu::LoadOp<wgpu::Color>,
    ) -> Result<bool> {
        for shader in frame.warm_layer_shaders() {
            for (source, _, _) in shader.passes([0.0; 4]) {
                if let Err(error) = self.composition_pipeline(source, false) {
                    log::warn!("failed to prewarm layer shader: {error:#}");
                }
            }
        }
        // Skip top-level draws completely occluded by a later opaque full-canvas cover.
        let visible_start =
            solor::raster::visible_draw_start(frame.draws(), scale, Clip::canvas(size));
        let visible_draws = &frame.draws()[visible_start..];
        // Presentation views may be render-only. Backdrop reads need an intermediate target.
        let backdrop = Self::root_needs_backdrop(visible_draws, size, scale);
        let window_recording = matches!(recording, Recording::Window(..));
        let mut frame_data =
            self.build_frame_data(visible_draws, size, scale, load, window_recording, backdrop);
        let compute_sizes = |passes: &[layers::Pass]| -> Vec<DeviceSize> {
            let mut sizes: Vec<DeviceSize> = Vec::new();
            for pass in passes.iter().filter(|pass| pass.depth > 0) {
                let extent = pass.size(size);
                sizes.resize(
                    sizes.len().max(pass.depth),
                    DeviceSize {
                        width: 0,
                        height: 0,
                    },
                );
                let slot = &mut sizes[pass.depth - 1];
                slot.width = slot.width.max(extent.width);
                slot.height = slot.height.max(extent.height);
            }
            sizes
        };
        let mut sizes = compute_sizes(&frame_data.passes);
        // Guard against a rare same-depth later pass growing an attachment that an earlier pass
        // in this frame assumed it could reuse from cache.
        let reallocated_reused_layer = frame_data.passes.iter().enumerate().any(|(idx, pass)| {
            pass.pair_input
                .as_ref()
                .is_some_and(|tag| tag.group_start == idx && pass.batches.is_empty())
                && pass.depth.checked_sub(1).is_some_and(|index| {
                    let required = sizes[index];
                    self.layers.get(index).is_none_or(|layer| {
                        layer.size.width < required.width
                            || layer.size.height < required.height
                            || layer.size.width > size.width
                            || layer.size.height > size.height
                    })
                })
        });
        if reallocated_reused_layer {
            self.clear_layer_captures();
            frame_data =
                self.build_frame_data(visible_draws, size, scale, load, window_recording, backdrop);
            sizes = compute_sizes(&frame_data.passes);
        }
        let FrameData {
            quads,
            mut stops,
            images: frame_images,
            mut canvases,
            mut passes,
        } = frame_data;
        for pass in &mut passes {
            pass.prepare_region(&mut stops);
        }
        let mut snapshot_size = DeviceSize {
            width: 0,
            height: 0,
        };
        for pass in &mut passes {
            if let Some(bounds) = &mut pass.snapshot_bounds {
                *bounds = bounds.intersect(pass.region.unwrap_or(Clip::canvas(size)));
                if !bounds.empty() {
                    snapshot_size.width =
                        snapshot_size.width.max((bounds.right - bounds.left) as u32);
                    snapshot_size.height = snapshot_size
                        .height
                        .max((bounds.bottom - bounds.top) as u32);
                }
            }
        }
        if snapshot_size.width == 0 {
            if let Some(bs) = &mut self.backdrop_snapshot {
                bs.unused_frames += 1;
                if bs.unused_frames >= layers::LAYER_RETENTION_FRAMES
                    || bs.size.width > size.width
                    || bs.size.height > size.height
                {
                    self.backdrop_snapshot = None;
                }
            }
        } else {
            let previous = self.backdrop_snapshot.as_ref().map(|layer| layer.size);
            let mut oversized = self
                .backdrop_snapshot
                .as_ref()
                .map_or(0, |layer| layer.oversized_frames);
            let extent =
                layers::retained_extent(snapshot_size, size, previous, false, &mut oversized);
            if previous != Some(extent) {
                self.snapshot_allocations += 1;
                self.backdrop_snapshot = Some(layers::Layer::new(
                    &self.device,
                    &self.images,
                    extent,
                    self.format,
                ));
            } else if let Some(bs) = &mut self.backdrop_snapshot {
                bs.unused_frames = 0;
                bs.oversized_frames = oversized;
            }
        }
        for layer in self.layers.iter_mut().skip(sizes.len()) {
            layer.capture = None;
            layer.unused_frames += 1;
        }
        while self.layers.len() > sizes.len()
            && self.layers.last().is_some_and(|layer| {
                layer.unused_frames >= layers::LAYER_RETENTION_FRAMES
                    || layer.size.width > size.width
                    || layer.size.height > size.height
            })
        {
            self.layers.pop();
        }
        for (index, extent) in sizes.into_iter().enumerate() {
            let (previous, keep_oversized, mut oversized) = match self.layers.get(index) {
                Some(layer) => (
                    Some(layer.size),
                    layer.capture.is_some(),
                    layer.oversized_frames,
                ),
                None => (None, false, 0),
            };
            let extent =
                layers::retained_extent(extent, size, previous, keep_oversized, &mut oversized);
            if previous == Some(extent) {
                let layer = &mut self.layers[index];
                layer.unused_frames = 0;
                layer.oversized_frames = oversized;
                continue;
            }
            self.layer_activity.allocations += 1;
            let layer = layers::Layer::new(&self.device, &self.images, extent, self.format);
            if index == self.layers.len() {
                self.layers.push(layer);
            } else {
                self.layers[index] = layer;
            }
        }
        if passes.iter().any(|p| p.blur.is_some()) {
            self.backdrop.get_or_insert_with(|| {
                backdrop::Filter::from_pipelines(self.pipelines.backdrop(&self.device))
            });
        }
        if let Some(filter) = &mut self.backdrop {
            filter.prepare(&self.device, &passes, size);
        }
        let reused_cached_layer = passes.iter().enumerate().any(|(idx, pass)| {
            pass.pair_input
                .as_ref()
                .is_some_and(|tag| tag.group_start == idx && pass.batches.is_empty())
        });
        let image_groups = self.images.prepare(
            frame_images,
            size,
            self.cache_budget.image_bytes,
            match &recording {
                Recording::External(encoder) => Some(encoder),
                _ => None,
            },
            reused_cached_layer,
        );
        if image_groups.iter().any(Option::is_none) {
            let has_missing_image: Vec<bool> = passes
                .iter()
                .map(|pass| {
                    pass.batches.iter().any(|batch| {
                        matches!(
                            batch.material,
                            Material::Image(i) | Material::ImagePath(i)
                                if image_groups[i].is_none()
                        )
                    })
                })
                .collect();
            for (idx, pass) in passes.iter_mut().enumerate() {
                if let Some(tag) = &pass.pair_input
                    && has_missing_image[tag.group_start..=idx].iter().any(|&m| m)
                {
                    pass.pair_input = None;
                }
            }
        }
        let quad_bytes = bytemuck::cast_slice(&quads);
        let stop_bytes = bytemuck::cast_slice(&stops);
        let q_len = (quad_bytes.len() as u64).max(96);
        let s_len = stop_bytes.len() as u64;
        let limit = self.device.limits().max_storage_buffer_binding_size;
        ensure!(
            q_len.max(s_len) <= limit,
            "GPU fill data exceeds storage buffer limits"
        );
        if self
            .buffers
            .as_ref()
            .is_none_or(|b| b.quads.size() < q_len || b.stops.size() < s_len)
        {
            let buffer = |size: u64| {
                self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("Solor fill data"),
                    size: size.next_power_of_two().min(limit),
                    usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                })
            };
            let quads = buffer(q_len);
            let stops = buffer(s_len);
            let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: self.pipelines.bindings(),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: quads.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: stops.as_entire_binding(),
                    },
                ],
            });
            self.buffers = Some(Buffers {
                quads,
                stops,
                group,
            });
        }
        if let Recording::Window(encoder, before) = &mut recording {
            // Render the scene straight into the readable root when UI effects need it.
            before(
                encoder,
                if backdrop {
                    &self.layers[0].view
                } else {
                    target
                },
            )?;
        }
        if !canvases.is_empty() || !self.canvas_targets.is_empty() {
            let encoder = match &mut recording {
                Recording::Immediate(encoder)
                | Recording::Window(encoder, _)
                | Recording::External(encoder) => encoder,
            };
            self.encode_canvases(encoder, scale, &passes, &mut canvases, reused_cached_layer);
        }
        let buffers = self.buffers.as_ref().unwrap();
        let encoder = match recording {
            Recording::Immediate(encoder) | Recording::Window(encoder, _) => {
                self.queue.write_buffer(&buffers.quads, 0, quad_bytes);
                self.queue.write_buffer(&buffers.stops, 0, stop_bytes);
                encoder
            }
            Recording::External(encoder) => {
                // Queue writes precede every pass in the submission. Place each
                // upload directly before its consumers when several draws share it.
                use wgpu::util::DeviceExt;
                for (target, contents) in
                    [(&buffers.quads, quad_bytes), (&buffers.stops, stop_bytes)]
                {
                    if contents.is_empty() {
                        continue;
                    }
                    let upload =
                        self.device
                            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                                label: Some("Solor frame upload"),
                                contents,
                                usage: BufferUsages::COPY_SRC,
                            });
                    encoder.copy_buffer_to_buffer(&upload, 0, target, 0, contents.len() as u64);
                }
                encoder
            }
        };
        for mut layer_pass in passes {
            if let Some(index) = layer_pass.depth.checked_sub(1) {
                let layer = &mut self.layers[index];
                let capture = layer_pass.pair_input.take().map(|tag| pair::Capture {
                    source: tag.source,
                    canvas: size,
                    scale,
                    domain: tag.domain,
                    region: layer_pass.region,
                });
                if capture.is_some() {
                    if capture == layer.capture {
                        self.layer_activity.hits += 1;
                        continue;
                    }
                    self.layer_activity.misses += 1;
                }
                layer.capture = capture;
            }
            if let Some(bounds) = layer_pass.snapshot_bounds
                && !bounds.empty()
            {
                let region = layer_pass.region.unwrap_or(Clip::canvas(size));
                let source = &self.layers[layer_pass.depth - 1].texture;
                let mut from = source.as_image_copy();
                from.origin.x = (bounds.left - region.left) as u32;
                from.origin.y = (bounds.top - region.top) as u32;
                encoder.copy_texture_to_texture(
                    from,
                    self.backdrop_snapshot
                        .as_ref()
                        .unwrap()
                        .texture
                        .as_image_copy(),
                    wgpu::Extent3d {
                        width: (bounds.right - bounds.left) as u32,
                        height: (bounds.bottom - bounds.top) as u32,
                        depth_or_array_layers: 1,
                    },
                );
            }
            if layer_pass.snapshot_bounds.is_some()
                && layer_pass.batches.is_empty()
                && layer_pass.blur.is_none()
                && layer_pass.load == wgpu::LoadOp::Load
            {
                continue;
            }
            if let Some(blur) = &layer_pass.blur {
                self.backdrop
                    .as_ref()
                    .expect("prepared backdrop filter")
                    .filter_rows(
                        encoder,
                        &buffers.group,
                        &self.layers[layer_pass.depth - 1].binding,
                        blur,
                    );
            }
            let view = match layer_pass.depth.checked_sub(1) {
                Some(index) => &self.layers[index].view,
                None => target,
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: layer_pass.load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            if layer_pass.region.is_some() {
                let extent = layer_pass.size(size);
                pass.set_viewport(0., 0., extent.width as f32, extent.height as f32, 0., 1.);
            }
            pass.set_bind_group(0, &buffers.group, &[]);
            for batch in layer_pass.batches {
                match batch.material {
                    Material::Brush => pass.set_pipeline(self.pipelines.brush()),
                    Material::Blur => {
                        let filter = self.backdrop.as_ref().expect("prepared backdrop filter");
                        pass.set_pipeline(filter.vertical_pipeline());
                        pass.set_bind_group(1, filter.rows(), &[]);
                    }
                    Material::BackdropEffect {
                        pipeline: index,
                        previous_offset,
                    } => {
                        if layer_pass.snapshot_bounds.is_some_and(|b| b.empty()) {
                            continue;
                        }
                        pass.set_pipeline(&self.pairs[index].pipeline);
                        let original = &self.backdrop_snapshot.as_ref().unwrap().binding;
                        pass.set_bind_group(1, original, &[]);
                        let previous = previous_offset.map_or(original, |offset| {
                            &self.layers[layer_pass.depth.wrapping_add_signed(offset) - 1].binding
                        });
                        pass.set_bind_group(2, previous, &[]);
                    }
                    Material::Pair {
                        pipeline: index,
                        first_offset,
                        second_offset,
                    } => {
                        pass.set_pipeline(&self.pairs[index].pipeline);
                        let source = |offset| {
                            &self.layers[layer_pass.depth.wrapping_add_signed(offset) - 1].binding
                        };
                        pass.set_bind_group(1, source(first_offset), &[]);
                        pass.set_bind_group(2, source(second_offset), &[]);
                    }
                    Material::Composite(op) => {
                        if op.samples_backdrop()
                            && layer_pass.snapshot_bounds.is_some_and(|b| b.empty())
                        {
                            continue;
                        }
                        pass.set_pipeline(self.pipelines.composite(&self.device, op));
                        if op.samples_backdrop() {
                            pass.set_bind_group(
                                2,
                                &self.backdrop_snapshot.as_ref().unwrap().binding,
                                &[],
                            );
                        }
                        pass.set_bind_group(1, &self.layers[layer_pass.depth].binding, &[]);
                    }
                    Material::Path => {
                        pass.set_pipeline(self.pipelines.path(&self.device));
                    }
                    Material::Shadow => {
                        pass.set_pipeline(self.pipelines.shadow(&self.device));
                    }
                    Material::Border { patterned } => {
                        pass.set_pipeline(self.pipelines.border(&self.device, patterned));
                    }
                    Material::Underline => {
                        pass.set_pipeline(self.pipelines.underline(&self.device));
                    }
                    Material::Effect(i) => pass.set_pipeline(&self.effects[i].pipeline),
                    Material::Mask { page, effect } => {
                        pass.set_pipeline(effect.map_or(self.pipelines.mask_pipeline(), |i| {
                            &self.effects[i].pipeline
                        }));
                        pass.set_bind_group(1, self.masks.group(page), &[]);
                    }
                    Material::ColorMask { page } => {
                        pass.set_pipeline(self.pipelines.color_mask(&self.device));
                        pass.set_bind_group(1, self.masks.color_group(page), &[]);
                    }
                    Material::ImagePath(i) => {
                        let Some(group) = &image_groups[i] else {
                            continue;
                        };
                        pass.set_pipeline(self.pipelines.image_path(&self.device));
                        pass.set_bind_group(1, group, &[]);
                    }
                    Material::Canvas(i) => {
                        let Some(group) = canvases[i].binding(&self.canvas_targets) else {
                            continue;
                        };
                        pass.set_pipeline(self.pipelines.image_pipeline());
                        pass.set_bind_group(1, group, &[]);
                    }
                    Material::Image(i) => {
                        let Some(group) = &image_groups[i] else {
                            continue;
                        };
                        pass.set_pipeline(self.pipelines.image_pipeline());
                        pass.set_bind_group(1, group, &[]);
                    }
                }
                // Each clip selects six procedural vertices. Instance indices stay contiguous across batches.
                let vertex = batch.clip * 6;
                pass.draw(vertex..vertex + 6, batch.instances);
            }
        }
        Ok(reused_cached_layer)
    }
}

fn clip_to_logical(clip: Option<&solor::ContentClip>, vw: f32, vh: f32) -> [f32; 4] {
    let mut bounds = [0., 0., vw, vh];
    if let Some(c) = clip {
        if let Some(x) = &c.x {
            bounds[0] = bounds[0].max(x.start.get());
            bounds[2] = bounds[2].min(x.end.get());
        }
        if let Some(y) = &c.y {
            bounds[1] = bounds[1].max(y.start.get());
            bounds[3] = bounds[3].min(y.end.get());
        }
    }
    bounds
}

fn logical_draw_bounds(draws: &[Draw], scale: RasterScale) -> Option<(Origin, Size)> {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut include =
        |clip: Option<&solor::ContentClip>, mut x0: f32, mut y0: f32, mut x1: f32, mut y1: f32| {
            if let Some(c) = clip {
                if let Some(x) = &c.x {
                    x0 = x0.max(x.start.get());
                    x1 = x1.min(x.end.get());
                }
                if let Some(y) = &c.y {
                    y0 = y0.max(y.start.get());
                    y1 = y1.min(y.end.get());
                }
            }
            if x1 > x0 && y1 > y0 {
                min_x = min_x.min(x0);
                min_y = min_y.min(y0);
                max_x = max_x.max(x1);
                max_y = max_y.max(y1);
            }
        };
    for draw in draws {
        match draw {
            Draw::ProgressiveBlur {
                clip, origin, size, ..
            }
            | Draw::Pixelate {
                clip, origin, size, ..
            }
            | Draw::Bloom {
                clip, origin, size, ..
            }
            | Draw::LayerPair {
                clip, origin, size, ..
            }
            | Draw::BackdropEffect {
                clip, origin, size, ..
            } => include(
                clip.as_deref(),
                origin.x.get(),
                origin.y.get(),
                (origin.x + size.width).get(),
                (origin.y + size.height).get(),
            ),
            Draw::Masked {
                clip,
                mask,
                content,
                ..
            } => {
                if let (Some((m, ms)), Some((c, cs))) = (
                    logical_draw_bounds(mask, scale),
                    logical_draw_bounds(content, scale),
                ) {
                    include(
                        clip.as_deref(),
                        m.x.max(c.x).get(),
                        m.y.max(c.y).get(),
                        (m.x + ms.width).min(c.x + cs.width).get(),
                        (m.y + ms.height).min(c.y + cs.height).get(),
                    );
                }
            }
            Draw::Group {
                clip,
                transform,
                draws,
                ..
            } => {
                if transform.is_some_and(|t| !t.is_invertible()) {
                    continue;
                }
                let Some((o, s)) = logical_draw_bounds(draws, scale) else {
                    continue;
                };
                let (o, s) = match transform {
                    Some(t) => t.map_rect(o, s),
                    None => (o, s),
                };
                let x0 = o.x.get();
                let y0 = o.y.get();
                include(
                    clip.as_deref(),
                    x0,
                    y0,
                    x0 + s.width.get(),
                    y0 + s.height.get(),
                );
            }
            Draw::ImageBatch {
                clip,
                origin,
                batch,
                ..
            } => {
                for (at, extent, _) in batch.instances(*origin, scale) {
                    include(
                        clip.as_deref(),
                        at.x.get(),
                        at.y.get(),
                        (at.x + extent.width).get(),
                        (at.y + extent.height).get(),
                    );
                }
            }
            Draw::Fill {
                clip, origin, size, ..
            }
            | Draw::Border {
                clip, origin, size, ..
            }
            | Draw::BackdropBlur {
                clip, origin, size, ..
            }
            | Draw::WavyUnderline {
                clip, origin, size, ..
            }
            | Draw::Svg {
                clip, origin, size, ..
            }
            | Draw::Host {
                clip, origin, size, ..
            }
            | Draw::Text {
                clip, origin, size, ..
            } => {
                let x0 = origin.x.get();
                let y0 = origin.y.get();
                include(
                    clip.as_deref(),
                    x0,
                    y0,
                    x0 + size.width.get(),
                    y0 + size.height.get(),
                );
            }
            Draw::Shadow {
                clip,
                origin,
                size,
                corner_radii,
                shadow,
                ..
            } => {
                let b = solor::raster::BoxShadowGeometry::new(
                    *origin,
                    *size,
                    *corner_radii,
                    *shadow,
                    scale,
                )
                .bounds();
                let s = scale.0 as f32;
                include(
                    clip.as_deref(),
                    b.left as f32 / s,
                    b.top as f32 / s,
                    b.right as f32 / s,
                    b.bottom as f32 / s,
                );
            }
            Draw::Polygon {
                clip,
                origin,
                contours,
                ..
            } => {
                let mut px0 = f32::INFINITY;
                let mut py0 = f32::INFINITY;
                let mut px1 = f32::NEG_INFINITY;
                let mut py1 = f32::NEG_INFINITY;
                for contour in contours.iter() {
                    for p in contour.iter() {
                        let x = origin.x.get() + p.x.get();
                        let y = origin.y.get() + p.y.get();
                        px0 = px0.min(x);
                        py0 = py0.min(y);
                        px1 = px1.max(x + 1.0);
                        py1 = py1.max(y + 1.0);
                    }
                }
                include(clip.as_deref(), px0, py0, px1, py1);
            }
            Draw::Polyline {
                clip,
                origin,
                contours,
                width,
                ..
            } => {
                let pad = width.get().max(0.0) * 0.5;
                let mut px0 = f32::INFINITY;
                let mut py0 = f32::INFINITY;
                let mut px1 = f32::NEG_INFINITY;
                let mut py1 = f32::NEG_INFINITY;
                for contour in contours.iter() {
                    for p in contour.iter() {
                        let x = origin.x.get() + p.x.get();
                        let y = origin.y.get() + p.y.get();
                        px0 = px0.min(x - pad);
                        py0 = py0.min(y - pad);
                        px1 = px1.max(x + pad);
                        py1 = py1.max(y + pad);
                    }
                }
                include(clip.as_deref(), px0, py0, px1, py1);
            }
        }
    }
    if min_x < max_x && min_y < max_y {
        Some((
            Origin {
                x: px(min_x),
                y: px(min_y),
            },
            Size {
                width: px(max_x - min_x),
                height: px(max_y - min_y),
            },
        ))
    } else {
        None
    }
}

fn draw_name(draw: &Draw) -> &'static str {
    match draw {
        Draw::Host { .. } => "Host",
        Draw::ImageBatch { .. } => "ImageBatch",
        Draw::Fill { .. } => "Fill",
        Draw::WavyUnderline { .. } => "WavyUnderline",
        Draw::Text { .. } => "Text",
        Draw::Svg { .. } => "Svg",
        Draw::Shadow { .. } => "Shadow",
        Draw::Border { .. } => "Border",
        Draw::Group { .. } => "Group",
        Draw::ProgressiveBlur { .. } => "ProgressiveBlur",
        Draw::Pixelate { .. } => "Pixelate",
        Draw::Bloom { .. } => "Bloom",
        Draw::LayerPair { .. } => "LayerPair",
        Draw::BackdropEffect { .. } => "BackdropEffect",
        Draw::Masked { .. } => "Masked",
        Draw::BackdropBlur { .. } => "BackdropBlur",
        Draw::Polygon { .. } => "Polygon",
        Draw::Polyline { .. } => "Polyline",
    }
}

fn clipped_pixels(
    bounds: Clip,
    clip: Option<&solor::ContentClip>,
    size: DeviceSize,
    scale: RasterScale,
) -> Clip {
    solor::raster::clip_to_content(bounds.intersect(Clip::canvas(size)), clip, scale)
}

fn visible_bounds(
    origin: solor::layout::Origin,
    extent: solor::layout::Size,
    clip: Option<&solor::ContentClip>,
    size: DeviceSize,
    scale: RasterScale,
) -> Option<[f32; 4]> {
    let bounds = clip_to_logical(
        clip,
        size.width as f32 / scale.0 as f32,
        size.height as f32 / scale.0 as f32,
    );
    intersects_bounds(origin, extent, bounds).then_some(bounds)
}

fn intersects_bounds(origin: Origin, extent: Size, bounds: [f32; 4]) -> bool {
    let [x, y] = [origin.x.get(), origin.y.get()];
    bounds[0].max(x) < bounds[2].min(x + extent.width.get())
        && bounds[1].max(y) < bounds[3].min(y + extent.height.get())
}

fn is_pure_translation(t: Transform2D) -> bool {
    (t.a - 1.0).abs() < 1e-6
        && t.b.abs() < 1e-6
        && t.c.abs() < 1e-6
        && (t.d - 1.0).abs() < 1e-6
        && t.tx.is_finite()
        && t.ty.is_finite()
}

fn batch(batches: &mut Vec<Batch>, material: Material, clip: u32, instances: Range<u32>) {
    if let Some(last) = batches.last_mut()
        && last.material == material
        && last.clip == clip
        && last.instances.end == instances.start
    {
        last.instances.end = instances.end;
    } else {
        batches.push(Batch {
            material,
            clip,
            instances,
        });
    }
}

fn pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    format: TextureFormat,
    body: &str,
    target: effect::Target,
) -> wgpu::RenderPipeline {
    module_pipeline(
        device,
        layout,
        format,
        target.module(body),
        "solor_",
        wgpu::BlendState::ALPHA_BLENDING,
    )
}

fn module_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    format: TextureFormat,
    source: String,
    prefix: &str,
    blend: impl Into<Option<wgpu::BlendState>>,
) -> wgpu::RenderPipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Solor quad"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Solor fills"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some(&format!("{prefix}vertex")),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some(&format!("{prefix}fragment")),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: blend.into(),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

#[cfg(test)]
mod tests {
    use super::logical_draw_bounds;
    use solor::{
        ContentClip, Draw, Fill, Rgba,
        layout::{Origin, Size},
        px,
        raster::RasterScale,
        style::CornerCurve,
    };
    use std::sync::Arc;

    #[test]
    fn logical_draw_bounds_respects_primitive_clips() {
        let clip = Arc::new(ContentClip {
            x: Some(px(16.0)..px(304.0)),
            y: Some(px(16.0)..px(56.0)),
            rounded: None,
        });
        let draws = vec![
            Draw::Fill {
                origin: Origin {
                    x: px(-600.0),
                    y: px(20.0),
                },
                size: Size {
                    width: px(900.0),
                    height: px(24.0),
                },
                corner_radii: Default::default(),
                corner_curve: CornerCurve::default(),
                fill: Fill::Solid(Rgba::new(255, 255, 255, 255)),
                clip: Some(clip),
            },
            Draw::Fill {
                origin: Origin {
                    x: px(16.0),
                    y: px(70.0),
                },
                size: Size {
                    width: px(288.0),
                    height: px(44.0),
                },
                corner_radii: Default::default(),
                corner_curve: CornerCurve::default(),
                fill: Fill::Solid(Rgba::new(255, 193, 7, 255)),
                clip: None,
            },
        ];

        let (origin, size) = logical_draw_bounds(&draws, RasterScale(1.0))
            .expect("clipped draws should produce non-empty bounds");
        assert!((origin.x.get() - 16.0).abs() < 1e-3, "origin={origin:?}");
        assert!((origin.y.get() - 20.0).abs() < 1e-3, "origin={origin:?}");
        assert!((size.width.get() - 288.0).abs() < 1e-3, "size={size:?}");
        assert!((size.height.get() - 94.0).abs() < 1e-3, "size={size:?}");
    }
}

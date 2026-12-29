use super::*;
use std::{rc::Rc, sync::Arc};

pub(super) enum CaptureSource {
    Shared(Rc<Vec<Draw>>),
    Draws(Rc<[Draw]>),
    Snapshot(u64),
}

impl PartialEq for CaptureSource {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Shared(a), Self::Shared(b)) => Rc::ptr_eq(a, b) || **a == **b,
            (Self::Draws(a), Self::Draws(b)) => Rc::ptr_eq(a, b) || a == b,
            (Self::Snapshot(a), Self::Snapshot(b)) => a == b,
            _ => false,
        }
    }
}

enum LayerInput<'a> {
    Shared(&'a Rc<Vec<Draw>>),
    Borrowed(&'a [Draw]),
}

impl<'a> LayerInput<'a> {
    fn as_slice(&self) -> &'a [Draw] {
        match self {
            Self::Shared(draws) => draws.as_slice(),
            Self::Borrowed(draws) => draws,
        }
    }
}

#[derive(PartialEq)]
pub(super) struct Capture {
    pub source: CaptureSource,
    pub canvas: DeviceSize,
    pub scale: RasterScale,
    pub domain: Clip,
    pub region: Option<Clip>,
}

pub(super) struct CaptureTag {
    pub source: CaptureSource,
    pub domain: Clip,
    /// First pass index in `FrameData::passes` belonging to this capture group
    /// (equal to the pass's own index for a cached reuse pass).
    pub group_start: usize,
}

fn reusable_ink(ink: &solor::Ink) -> bool {
    matches!(
        ink,
        solor::Ink::Solid(_) | solor::Ink::Gradient(_) | solor::Ink::Shader(_)
    )
}

fn reusable_fill(fill: &Fill) -> bool {
    match fill {
        Fill::Solid(_)
        | Fill::Gradient(_)
        | Fill::PointGradient(_)
        | Fill::Checkerboard(_)
        | Fill::DiagonalStripes(_)
        | Fill::Shader(_) => true,
        Fill::Image(image) => matches!(image.asset(), solor::DisplayImage::Bitmap(_)),
        _ => false,
    }
}

fn reusable_input(draw: &Draw) -> bool {
    match draw {
        Draw::Shadow { .. }
        | Draw::ImageBatch { .. }
        | Draw::BackdropBlur { .. }
        | Draw::BackdropEffect { .. } => true,
        Draw::WavyUnderline { color, .. } => reusable_ink(color),
        Draw::Border { paint, .. } => paint
            .visible_fills()
            .into_iter()
            .flatten()
            .all(reusable_fill),
        Draw::Polyline { ink, .. } => reusable_ink(ink),
        Draw::Svg { tint, .. } => tint.as_ref().is_none_or(reusable_ink),
        Draw::Text { color, .. } => reusable_ink(color),
        Draw::Fill { fill, .. } | Draw::Polygon { fill, .. } => reusable_fill(fill),
        Draw::Group { draws, .. } => draws.iter().all(reusable_input),
        Draw::Bloom { content, .. }
        | Draw::ProgressiveBlur { content, .. }
        | Draw::Pixelate { content, .. } => content.iter().all(reusable_input),
        Draw::Masked { mask, content, .. } => {
            mask.iter().all(reusable_input) && content.iter().all(reusable_input)
        }
        Draw::LayerPair { inputs, .. } => {
            inputs[0].iter().all(reusable_input) && inputs[1].iter().all(reusable_input)
        }
        Draw::Host { primitive, .. } => super::canvas::is_reusable(primitive),
    }
}

pub(super) struct Pipeline {
    source: Arc<str>,
    backdrop: bool,
    pub pipeline: wgpu::RenderPipeline,
    pub last_used: u64,
}

pub(super) fn validate_composition_source(source: &str, backdrop: bool) -> Result<String> {
    let code = [
        include_str!("vertex.wgsl"),
        include_str!("coverage.wgsl"),
        include_str!("composition_sampling.wgsl"),
        if backdrop {
            include_str!("backdrop_effect.wgsl")
        } else {
            include_str!("pair.wgsl")
        },
        source,
    ]
    .join("\n");
    let module = naga::front::wgsl::parse_str(&code)
        .map_err(|e| anyhow::anyhow!(e.emit_to_string(&code)))?;
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .map_err(|e| anyhow::anyhow!(e.emit_to_string(&code)))?;
    ensure!(
        module.entry_points.len() == 2
            && module.overrides.is_empty()
            && module
                .global_variables
                .iter()
                .filter(|(_, g)| g.binding.is_some())
                .count()
                == 5,
        "composition shader must use the provided texture and parameter bindings"
    );
    Ok(code)
}

const MAX_CACHED_PAIR_PIPELINES: usize = 16;

impl Renderer {
    pub(super) fn trim_pair_pipelines(&mut self) {
        while self.pairs.len() > MAX_CACHED_PAIR_PIPELINES {
            let Some((oldest, _)) = self
                .pairs
                .iter()
                .enumerate()
                .min_by_key(|(_, p)| p.last_used)
            else {
                break;
            };
            self.pairs.swap_remove(oldest);
        }
    }

    pub(super) fn composition_pipeline(
        &mut self,
        source: &Arc<str>,
        backdrop: bool,
    ) -> Result<usize> {
        if let Some(i) = self.pairs.iter().position(|p| {
            p.backdrop == backdrop && (Arc::ptr_eq(&p.source, source) || p.source == *source)
        }) {
            self.pairs[i].last_used = self.pair_frame;
            return Ok(i);
        }
        let code = validate_composition_source(source, backdrop)?;
        let layouts = [
            Some(&self.bindings),
            Some(self.images.layout()),
            Some(self.images.layout()),
        ];
        let layout = self
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                bind_group_layouts: &layouts,
                ..Default::default()
            });
        let pipeline = super::module_pipeline(
            &self.device,
            &layout,
            self.format,
            code,
            "solor_",
            if backdrop {
                wgpu::BlendState::REPLACE
            } else {
                wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING
            },
        );
        let i = self.pairs.len();
        self.pairs.push(Pipeline {
            source: source.clone(),
            backdrop,
            pipeline,
            last_used: self.pair_frame,
        });
        Ok(i)
    }

    pub(super) fn record_composition(
        &mut self,
        draw: &Draw,
        canvas: DeviceSize,
        scale: RasterScale,
        depth: usize,
        clip_id: u32,
        frame: &mut FrameData,
    ) -> Result<()> {
        let (clip, origin, size, shader, params, inputs, snapshot_key) = match draw {
            Draw::ProgressiveBlur {
                clip,
                origin,
                size,
                content,
                settings,
            } => {
                static SHADER: std::sync::OnceLock<solor::LayerShader> = std::sync::OnceLock::new();
                let shader = SHADER.get_or_init(|| {
                let kernel = include_str!("progressive_blur.wgsl");
                let pass = |sample: &str, parallel: bool| format!(
                    "fn read_color(uv: vec2f) -> vec4f {{ return {sample}(uv); }}\nconst parallel = {parallel};\n{kernel}"
                );
                solor::LayerShader::new(pass("sample_first", true)).then(pass("sample_previous", false))
            });
                (
                    clip,
                    origin,
                    size,
                    shader,
                    [
                        settings.extent.get(),
                        settings.radius.get(),
                        settings.edge as u8 as f32,
                        0.,
                    ],
                    Some([
                        LayerInput::Borrowed(content.as_slice()),
                        LayerInput::Borrowed(&[][..]),
                    ]),
                    None,
                )
            }
            Draw::Pixelate {
                clip,
                origin,
                size,
                content,
                settings,
            } => {
                static SHADER: std::sync::OnceLock<solor::LayerShader> = std::sync::OnceLock::new();
                let shader =
                    SHADER.get_or_init(|| solor::LayerShader::new(include_str!("pixelate.wgsl")));
                (
                    clip,
                    origin,
                    size,
                    shader,
                    [settings.cell_size.get(), settings.strength, 0., 0.],
                    Some([
                        LayerInput::Borrowed(content.as_slice()),
                        LayerInput::Borrowed(&[][..]),
                    ]),
                    None,
                )
            }
            Draw::Bloom {
                clip,
                origin,
                size,
                content,
                settings,
            } => (
                clip,
                origin,
                size,
                super::bloom::shader(),
                [
                    settings.intensity,
                    settings.threshold.clamp(0., 1.),
                    settings.softness.clamp(0., 1.),
                    settings.radius.get(),
                ],
                Some([
                    LayerInput::Borrowed(content.as_slice()),
                    LayerInput::Borrowed(&[][..]),
                ]),
                None,
            ),
            Draw::LayerPair {
                clip,
                origin,
                size,
                shader,
                params,
                snapshot_key,
                inputs,
                ..
            } => (
                clip,
                origin,
                size,
                shader,
                *params,
                Some([
                    LayerInput::Shared(&inputs[0]),
                    LayerInput::Shared(&inputs[1]),
                ]),
                *snapshot_key,
            ),
            Draw::BackdropEffect {
                clip,
                origin,
                size,
                params,
                shader,
                ..
            } => (clip, origin, size, shader, *params, None, None),
            _ => unreachable!(),
        };
        let domain = scale.bounds(*origin, *size).intersect(Clip::canvas(canvas));
        if clipped_pixels(domain, clip.as_deref(), canvas, scale).empty() {
            return Ok(());
        }
        let mut pipelines = shader.passes(params).map(|(source, values, divisor)| {
            Ok((
                self.composition_pipeline(source, inputs.is_none())?,
                values,
                divisor,
            ))
        });
        // Validate every pipeline before recording captures. A single pass needs no list allocation.
        let first_pipeline = pipelines.next().expect("a layer shader has a first pass")?;
        let following = pipelines.collect::<Result<Vec<_>>>()?;
        let mut regions = [[0.; 4]; 2];
        for (i, input_ref) in inputs.as_ref().into_iter().flatten().enumerate() {
            let input = input_ref.as_slice();
            if i == 1 && input.is_empty() {
                continue;
            }
            let target = depth + i + 1;
            if !frame.passes.iter().any(|p| p.depth == target)
                && let Some(cached) = self
                    .layers
                    .get(target - 1)
                    .and_then(|layer| layer.capture.as_ref())
                && cached.canvas == canvas
                && cached.scale == scale
                && cached.domain == domain
            {
                let reused_source = match (&cached.source, i == 0, snapshot_key, input_ref) {
                    (CaptureSource::Snapshot(cached_key), true, Some(key), _)
                        if *cached_key == key =>
                    {
                        Some(CaptureSource::Snapshot(key))
                    }
                    (CaptureSource::Shared(cached_draws), _, _, LayerInput::Shared(input_rc))
                        if Rc::ptr_eq(cached_draws, input_rc)
                            || cached_draws.as_slice() == input =>
                    {
                        Some(CaptureSource::Shared(Rc::clone(cached_draws)))
                    }
                    (CaptureSource::Draws(cached_draws), _, _, _)
                        if cached_draws.as_ref() == input =>
                    {
                        Some(CaptureSource::Draws(Rc::clone(cached_draws)))
                    }
                    _ => None,
                };
                if let Some(source) = reused_source {
                    let region = cached.region.unwrap_or(Clip::canvas(canvas));
                    let group_start = frame.passes.len();
                    let mut reuse = layers::Pass::new(target, wgpu::LoadOp::Load);
                    reuse.region = cached.region;
                    reuse.pair_input = Some(CaptureTag {
                        source,
                        domain,
                        group_start,
                    });
                    frame.passes.push(reuse);
                    regions[i] =
                        [region.left, region.top, region.right, region.bottom].map(|x| x as f32);
                    continue;
                }
            }
            let start = frame.passes.len();
            let first = frame.quads.len();
            if let Some(bounds) = self.capture_layer(input, canvas, scale, target, frame) {
                let visible = bounds.intersect(domain);
                if !visible.empty() {
                    let region = layers::restrict_capture(
                        &mut frame.passes[start..],
                        target,
                        bounds,
                        visible,
                    );
                    let group_complete = !frame.passes[start..].iter().any(|p| p.incomplete);
                    if group_complete
                        && let Some(last_target) = frame.passes[start..]
                            .iter_mut()
                            .rev()
                            .find(|p| p.depth == target)
                    {
                        let source = if i == 0
                            && let Some(key) = snapshot_key
                        {
                            Some(CaptureSource::Snapshot(key))
                        } else if input.iter().all(reusable_input) {
                            Some(match input_ref {
                                LayerInput::Shared(rc) => CaptureSource::Shared(Rc::clone(rc)),
                                LayerInput::Borrowed(_) => CaptureSource::Draws(Rc::from(input)),
                            })
                        } else {
                            None
                        };
                        if let Some(source) = source {
                            last_target.pair_input = Some(CaptureTag {
                                source,
                                domain,
                                group_start: start,
                            });
                        }
                    }
                    regions[i] =
                        [region.left, region.top, region.right, region.bottom].map(|x| x as f32);
                    continue;
                }
            }
            frame.passes.truncate(start);
            frame.quads.truncate(first);
            let mut empty =
                layers::Pass::new(target, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT));
            empty.region = Some(Clip {
                left: 0,
                top: 0,
                right: 1,
                bottom: 1,
            });
            frame.passes.push(empty);
        }
        let domain_region =
            [domain.left, domain.top, domain.right, domain.bottom].map(|v| v as f32);
        let chain = !following.is_empty();
        if inputs.is_none() {
            regions = [domain_region; 2];
            if chain {
                let mut snapshot = layers::Pass::new(depth, wgpu::LoadOp::Load);
                snapshot.snapshot_bounds = Some(domain);
                frame.passes.push(snapshot);
            }
        }
        let mut previous_scale = [1.; 2];
        let mut first = true;
        let scratch = depth + if inputs.is_some() { 2 } else { 1 };
        // The zero sampling region makes an absent second input transparent.
        let mut second_depth = match &inputs {
            Some([_, second]) if second.as_slice().is_empty() => depth + 1,
            Some(_) => scratch,
            None => scratch + 1,
        };
        let mut pipelines = std::iter::once(first_pipeline).chain(following).peekable();
        while let Some((pipeline, values, divisor)) = pipelines.next() {
            let intermediate = pipelines.peek().is_some();
            let output_clip = if intermediate { None } else { clip.as_deref() };
            let index = frame.quads.len() as u32;
            let unit = scale.0 as f32;
            let output_scale = if intermediate && divisor > 1 {
                [
                    (domain.right - domain.left) as u32,
                    (domain.bottom - domain.top) as u32,
                ]
                .map(|n| n.div_ceil(divisor) as f32 / n as f32)
            } else {
                [1.; 2]
            };
            let mapping = if output_scale != [1.; 2] || previous_scale != [1.; 2] {
                let index = frame.stops.len() as u32;
                frame.stops.push([
                    [
                        output_scale[0],
                        output_scale[1],
                        previous_scale[0],
                        previous_scale[1],
                    ],
                    [0.; 4],
                ]);
                index
            } else {
                0
            };
            frame.quads.push([
                [
                    origin.x.get(),
                    origin.y.get(),
                    size.width.get(),
                    size.height.get(),
                ],
                regions[0],
                clip_to_logical(
                    output_clip,
                    canvas.width as f32 / unit,
                    canvas.height as f32 / unit,
                ),
                values,
                [
                    canvas.width as f32,
                    canvas.height as f32,
                    unit,
                    mapping as f32,
                ],
                regions[1],
            ]);
            let target = if intermediate {
                scratch + usize::from(second_depth == scratch)
            } else {
                depth
            };
            let mut parent = if intermediate {
                let mut pass =
                    layers::Pass::new(target, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT));
                pass.region = Some(domain);
                pass.downsample = divisor;
                pass
            } else {
                layers::Pass::new(target, wgpu::LoadOp::Load)
            };
            let material = if inputs.is_some() {
                Material::Pair {
                    pipeline,
                    first_offset: (depth + 1) as isize - target as isize,
                    second_offset: second_depth as isize - target as isize,
                }
            } else {
                if !chain {
                    parent.snapshot_bounds = Some(domain);
                }
                Material::BackdropEffect {
                    pipeline,
                    previous_offset: (!first).then_some(second_depth as isize - target as isize),
                }
            };
            batch(
                &mut parent.batches,
                material,
                if intermediate { 0 } else { clip_id },
                index..index + 1,
            );
            frame.passes.push(parent);
            previous_scale = output_scale;
            first = false;
            second_depth = target;
            regions[1] = domain_region;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "../tests/unit/pair.rs"]
mod tests;

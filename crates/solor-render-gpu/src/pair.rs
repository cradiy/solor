use super::*;
use std::sync::Arc;

#[derive(PartialEq)]
pub(super) struct Capture {
    pub input: Box<[Draw]>,
    pub canvas: DeviceSize,
    pub scale: RasterScale,
    pub region: Option<Clip>,
}

fn reusable_ink(ink: &solor::Ink) -> bool {
    matches!(ink, solor::Ink::Solid(_) | solor::Ink::Gradient(_))
}

fn reusable_input(draw: &Draw) -> bool {
    match draw {
        Draw::Shadow { .. } => true,
        Draw::Border { paint, .. } => paint.visible_fills().into_iter().flatten().all(|fill| {
            matches!(
                fill,
                Fill::Solid(_) | Fill::Gradient(_) | Fill::PointGradient(_)
            )
        }),
        Draw::Polyline { ink, .. } => reusable_ink(ink),
        Draw::Svg { tint, .. } => tint.as_ref().is_none_or(reusable_ink),
        Draw::Text {
            paragraph, color, ..
        } => paragraph.platform_raster.is_none() && reusable_ink(color),
        Draw::Fill { fill, .. } | Draw::Polygon { fill, .. } => match fill {
            Fill::Solid(_)
            | Fill::Gradient(_)
            | Fill::PointGradient(_)
            | Fill::Checkerboard(_)
            | Fill::DiagonalStripes(_) => true,
            Fill::Image(image) => matches!(image.asset(), solor::DisplayImage::Bitmap(_)),
            _ => false,
        },
        _ => false,
    }
}

pub(super) struct Pipeline {
    source: Arc<str>,
    backdrop: bool,
    pub pipeline: wgpu::RenderPipeline,
    pub used: bool,
}

impl Renderer {
    fn composition_pipeline(&mut self, source: &Arc<str>, backdrop: bool) -> Result<usize> {
        if let Some(i) = self.pairs.iter().position(|p| {
            p.backdrop == backdrop && (Arc::ptr_eq(&p.source, source) || p.source == *source)
        }) {
            self.pairs[i].used = true;
            return Ok(i);
        }
        let code = [
            include_str!("vertex.wgsl"),
            include_str!("coverage.wgsl"),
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
                    == if backdrop { 4 } else { 5 },
            "composition shader must use the provided texture and parameter bindings"
        );
        let layouts = [
            Some(&self.bindings),
            Some(self.images.layout()),
            Some(self.images.layout()),
        ];
        let layout = self
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                bind_group_layouts: if backdrop { &layouts[..2] } else { &layouts },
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
            used: true,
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
        let (clip, origin, size, source, following, params, inputs) = match draw {
            Draw::LayerPair {
                clip,
                origin,
                size,
                shader,
                params,
                inputs,
            } => (
                clip,
                origin,
                size,
                &shader.first,
                Some(shader),
                params,
                Some(inputs),
            ),
            Draw::BackdropEffect {
                clip,
                origin,
                size,
                params,
                shader,
            } => (clip, origin, size, shader, None, params, None),
            _ => unreachable!(),
        };
        let domain = scale.bounds(*origin, *size).intersect(Clip::canvas(canvas));
        if clipped_pixels(domain, clip.as_deref(), canvas, scale).empty() {
            return Ok(());
        }
        let first_pipeline = self.composition_pipeline(source, inputs.is_none())?;
        let following = following
            .into_iter()
            .flat_map(|shader| shader.following(*params))
            .map(|(source, values)| Ok((self.composition_pipeline(source, false)?, values)))
            .collect::<Result<Vec<_>>>()?;
        let mut regions = [[0.; 4]; 2];
        for (i, input) in inputs.into_iter().flatten().enumerate() {
            let target = depth + i + 1;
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
                    if let [pass] = &mut frame.passes[start..]
                        && !pass.incomplete
                        && input.iter().all(reusable_input)
                    {
                        pass.pair_input = Some(input.clone().into_boxed_slice());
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
        if inputs.is_none() {
            regions[0] = domain_region;
        }
        let mut second_depth = depth + 2;
        let mut pipelines = std::iter::once((first_pipeline, *params))
            .chain(following)
            .peekable();
        while let Some((pipeline, values)) = pipelines.next() {
            let intermediate = pipelines.peek().is_some();
            let output_clip = if intermediate { None } else { clip.as_deref() };
            let index = frame.quads.len() as u32;
            let unit = scale.0 as f32;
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
                [canvas.width as f32, canvas.height as f32, unit, 1.],
                regions[1],
            ]);
            let target = if intermediate {
                if second_depth == depth + 2 {
                    depth + 3
                } else {
                    depth + 2
                }
            } else {
                depth
            };
            let mut parent = if intermediate {
                let mut pass =
                    layers::Pass::new(target, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT));
                pass.region = Some(domain);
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
                parent.snapshot_bounds = Some(domain);
                Material::BackdropEffect(pipeline)
            };
            batch(
                &mut parent.batches,
                material,
                if intermediate { 0 } else { clip_id },
                index..index + 1,
            );
            frame.passes.push(parent);
            second_depth = target;
            regions[1] = domain_region;
        }
        Ok(())
    }
}

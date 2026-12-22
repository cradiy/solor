use super::{Batch, GradientBrush, Images};
use solor::{
    ColorSpace, GradientKind, GradientMap, Transform2D,
    layout::Origin,
    raster::{Clip, DeviceSize, RasterScale},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Composite {
    Normal,
    Screen,
    MultiplyOverlap,
    MultiplyUncovered,
    Mask,
    SourceAtop,
    Overlay,
    Darken,
    Lighten,
    DestinationOut,
}

impl Composite {
    pub fn operations(mode: solor::BlendMode) -> &'static [Self] {
        match mode {
            solor::BlendMode::SourceAtop => &[Self::SourceAtop],
            solor::BlendMode::Overlay => &[Self::Overlay],
            solor::BlendMode::Darken => &[Self::Darken],
            solor::BlendMode::Lighten => &[Self::Lighten],
            solor::BlendMode::Normal => &[Self::Normal],
            solor::BlendMode::DestinationOut => &[Self::DestinationOut],
            solor::BlendMode::Screen => &[Self::Screen],
            solor::BlendMode::Multiply => &[Self::MultiplyOverlap, Self::MultiplyUncovered],
        }
    }

    pub fn samples_backdrop(self) -> bool {
        matches!(self, Self::Overlay | Self::Darken | Self::Lighten)
    }

    pub fn pipeline(
        self,
        device: &wgpu::Device,
        bindings: &wgpu::BindGroupLayout,
        texture_layout: &wgpu::PipelineLayout,
        image_layout: &wgpu::BindGroupLayout,
        format: wgpu::TextureFormat,
    ) -> wgpu::RenderPipeline {
        let mut source = concat!(
            include_str!("vertex.wgsl"),
            include_str!("coverage.wgsl"),
            "\n",
            include_str!("gradient.wgsl"),
            "\n",
            include_str!("layer.wgsl")
        )
        .to_owned();
        let blend_layout = self.samples_backdrop().then(|| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                bind_group_layouts: &[Some(bindings), Some(image_layout), Some(image_layout)],
                ..Default::default()
            })
        });
        if blend_layout.is_some() {
            source.push_str(match self {
                Self::Darken => "const mode = darken;",
                Self::Lighten => "const mode = lighten;",
                _ => "const mode = overlay;",
            });
            source.push_str(include_str!("blend_layer.wgsl"));
        } else {
            source.push_str("@fragment fn solor_fragment(v: solor_Vertex) -> @location(0) vec4f { return layer_pixel(v); }");
        }
        super::module_pipeline(
            device,
            blend_layout.as_ref().unwrap_or(texture_layout),
            format,
            source,
            "solor_",
            self.blend(),
        )
    }

    pub fn blend(self) -> wgpu::BlendState {
        use wgpu::BlendFactor::{Dst, DstAlpha, One, OneMinusDstAlpha, OneMinusSrc, Zero};
        let mut state = wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING;
        match self {
            Self::Overlay | Self::Darken | Self::Lighten => return wgpu::BlendState::REPLACE,
            Self::Normal => {}
            Self::Mask => {
                state.color.src_factor = Zero;
                state.color.dst_factor = wgpu::BlendFactor::SrcAlpha;
                state.alpha = state.color;
            }
            Self::SourceAtop => {
                state.color.src_factor = DstAlpha;
                state.alpha.src_factor = Zero;
                state.alpha.dst_factor = One;
            }
            Self::DestinationOut => {
                state.color.src_factor = Zero;
                state.alpha.src_factor = Zero;
            }
            Self::Screen => state.color.dst_factor = OneMinusSrc,
            Self::MultiplyOverlap => {
                // D * S + D * (1 - Sa). Preserve Da for the second draw.
                state.color.src_factor = Dst;
                state.alpha.src_factor = Zero;
                state.alpha.dst_factor = One;
            }
            Self::MultiplyUncovered => {
                // Add S * (1 - Da) and finish with source-over alpha.
                state.color.src_factor = OneMinusDstAlpha;
                state.color.dst_factor = One;
            }
        }
        state
    }
}

pub(super) struct Pass {
    pub incomplete: bool,
    pub pair_input: Option<super::pair::CaptureTag>,
    pub depth: usize,
    pub downsample: u32,
    pub region: Option<Clip>,
    pub load: wgpu::LoadOp<wgpu::Color>,
    pub snapshot_bounds: Option<Clip>,
    pub blur: Option<super::backdrop::Blur>,
    pub batches: Vec<Batch>,
}

impl Pass {
    pub fn new(depth: usize, load: wgpu::LoadOp<wgpu::Color>) -> Self {
        Self {
            depth,
            downsample: 1,
            incomplete: false,
            pair_input: None,
            region: None,
            load,
            blur: None,
            snapshot_bounds: None,
            batches: Vec::new(),
        }
    }

    pub fn size(&self, canvas: DeviceSize) -> DeviceSize {
        self.region.map_or(canvas, |r| DeviceSize {
            width: ((r.right - r.left) as u32).div_ceil(self.downsample),
            height: ((r.bottom - r.top) as u32).div_ceil(self.downsample),
        })
    }

    pub fn prepare_region(&mut self, stops: &mut Vec<[[f32; 4]; 2]>) {
        let Some(r) = self.region else { return };
        let target = [
            r.left as f32,
            r.top as f32,
            (r.right - r.left) as f32,
            (r.bottom - r.top) as f32,
        ];
        let mut last = None;
        for batch in &mut self.batches {
            let clip = batch.clip;
            let index = match last {
                Some((previous, index)) if previous == clip => index,
                _ => {
                    let index = stops.len() as u32;
                    stops.push([stops[clip as usize][0], target]);
                    last = Some((clip, index));
                    index
                }
            };
            batch.clip = index;
        }
    }
}

/// Keep backdrop filter inputs intact when narrowing a capture to the mask intersection.
pub(super) fn restrict_capture(
    passes: &mut [Pass],
    depth: usize,
    original: Clip,
    output: Clip,
) -> Clip {
    if passes.iter().any(|p| {
        p.depth == depth
            && (p.blur.is_some()
                || (p.snapshot_bounds.is_some()
                    && (p.batches.is_empty()
                        || p.batches.iter().any(|b| {
                            matches!(b.material, super::Material::BackdropEffect { .. })
                        }))))
    }) {
        return original;
    }
    for pass in passes.iter_mut().filter(|p| p.depth == depth) {
        pass.region = Some(output);
    }
    output
}

/// Device-pixel footprint of the expanded rectangles emitted by the vertex shader.
pub(super) fn paint_bounds<'a>(
    quads: impl Iterator<Item = &'a [[f32; 4]; 6]>,
    size: DeviceSize,
) -> Option<Clip> {
    let canvas = Clip::canvas(size);
    quads
        .map(|q| {
            let [x, y, w, h] = q[0];
            let scale = q[4][2];
            let left = x * scale - 1.;
            let top = y * scale - 1.;
            Clip {
                left: left.floor() as i64,
                top: top.floor() as i64,
                right: (left + (w * scale + 2.)).ceil() as i64,
                bottom: (top + (h * scale + 2.)).ceil() as i64,
            }
            .intersect(canvas)
        })
        .filter(|r| !r.empty())
        .reduce(Clip::union)
}

/// Number of consecutive frames an unused or oversized offscreen layer is kept in the pool
/// before being shrunk or released, avoiding GPU texture thrash across repeated transitions.
pub(super) const LAYER_RETENTION_FRAMES: u32 = 120;

// Leave room for small movements in either direction, but release the
// larger attachment when the capture or canvas substantially shrinks.
pub(super) fn attachment_axis(required: u32, canvas: u32, previous: Option<u32>) -> u32 {
    if required < 32 {
        return required;
    }
    if let Some(capacity) = previous
        && (required..=required.saturating_add(16).min(canvas)).contains(&capacity)
    {
        return capacity;
    }
    required.saturating_add(8).min(canvas)
}

/// Chooses the attachment extent for an offscreen layer with bounded shrink hysteresis.
/// Shrinks immediately when `canvas` shrinks below `previous`, never shrinks while
/// `keep_oversized` is set (e.g. a live cached capture), and otherwise keeps an oversized
/// attachment for up to [`LAYER_RETENTION_FRAMES`] frames.
pub(super) fn retained_extent(
    required: DeviceSize,
    canvas: DeviceSize,
    previous: Option<DeviceSize>,
    keep_oversized: bool,
    oversized_frames: &mut u32,
) -> DeviceSize {
    let target = DeviceSize {
        width: attachment_axis(required.width, canvas.width, previous.map(|s| s.width)),
        height: attachment_axis(required.height, canvas.height, previous.map(|s| s.height)),
    };
    if let Some(prev) = previous
        && prev.width >= required.width
        && prev.height >= required.height
        && prev.width <= canvas.width
        && prev.height <= canvas.height
    {
        if prev == target || keep_oversized {
            *oversized_frames = 0;
            return prev;
        }
        if *oversized_frames < LAYER_RETENTION_FRAMES {
            *oversized_frames += 1;
            return prev;
        }
    }
    *oversized_frames = 0;
    target
}

pub(super) struct Layer {
    pub capture: Option<super::pair::Capture>,
    pub size: DeviceSize,
    pub unused_frames: u32,
    pub oversized_frames: u32,
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub binding: wgpu::BindGroup,
}

impl Layer {
    pub fn new(
        device: &wgpu::Device,
        images: &Images,
        size: DeviceSize,
        format: wgpu::TextureFormat,
    ) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Solor subtree"),
            size: wgpu::Extent3d {
                width: size.width,
                height: size.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        Self {
            size,
            capture: None,
            unused_frames: 0,
            oversized_frames: 0,
            view: texture.create_view(&Default::default()),
            binding: images.bind(&texture),
            texture,
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn composite_quad(
    size: DeviceSize,
    scale: RasterScale,
    rect: [f32; 4],
    clip: [f32; 4],
    transform: Option<Transform2D>,
    shift: Origin,
    alpha: u8,
    map: Option<&GradientMap>,
    stops: &mut Vec<[[f32; 4]; 2]>,
) -> [[f32; 4]; 6] {
    let (w, h) = (size.width as f32, size.height as f32);
    let scale_f32 = scale.0 as f32;
    let mut quad = [[0.; 4]; 6];
    quad[0] = rect;
    quad[2] = clip;
    if let Some(inv) = transform.and_then(|t| t.inverse()) {
        let stop_index = stops.len() as u32;
        stops.push([
            [inv.a, inv.c, (inv.tx + shift.x.get()) * scale_f32, 0.0],
            [inv.b, inv.d, (inv.ty + shift.y.get()) * scale_f32, 0.0],
        ]);
        quad[1] = [1.0, f32::from_bits(stop_index), 0.0, 0.0];
    }
    quad[4] = [w, h, scale_f32, f32::from(alpha) / 255.];
    if let Some(map) = map {
        let palette = map.palette();
        quad[3] = [
            map.strength(),
            f32::from(palette.interpolation_space() == ColorSpace::Oklab),
            palette.alpha_multiplier(),
            f32::from(palette.kind() == GradientKind::Angular),
        ];
        quad[5] = GradientBrush::prepare_ramp(palette, stops);
    }
    quad
}

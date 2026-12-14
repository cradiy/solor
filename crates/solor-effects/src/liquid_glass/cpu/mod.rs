mod blur;
mod raster;
mod sample;

use solor::FilterRegion;

use super::unpack_params;
use blur::{bw_bh_len, prepare_blur, with_scratch};
use raster::{GlassRasterParams, render_rows};

pub(super) fn apply(pixels: &mut [[u8; 4]], region: FilterRegion, params: [f32; 4]) {
    let width = region.extent.width as usize;
    let height = region.extent.height as usize;
    if width == 0 || height == 0 || pixels.len() != width * height {
        return;
    }

    let cfg = unpack_params(params);
    let scale = region.scale.0 as f32;

    with_scratch(|scratch| {
        scratch.source.resize(pixels.len(), [0; 4]);
        scratch.source.copy_from_slice(pixels);

        let (blur_meta, src_opaque) = prepare_blur(scratch, width, height, scale, cfg.frost);
        let source = &scratch.source;
        let blurred = blur_meta.map(|_| &scratch.blur_a[..bw_bh_len(blur_meta)]);
        let raster_params =
            GlassRasterParams::new(cfg, region, width, height, scale, blur_meta, src_opaque);

        #[cfg(not(target_arch = "wasm32"))]
        let workers = if width * height >= 49_152 && height >= 32 {
            std::thread::available_parallelism()
                .map_or(1, usize::from)
                .clamp(1, 8)
                .min(height / 16)
                .max(1)
        } else {
            1
        };
        #[cfg(target_arch = "wasm32")]
        let workers = 1;

        if workers > 1 {
            // Bevel rows cost more than interior rows. Claim short strips and
            // release the iterator lock before shading the disjoint pixels.
            let rows_per = height.div_ceil(workers * 8);
            let strips = std::sync::Mutex::new(pixels.chunks_mut(rows_per * width).enumerate());
            let render = || loop {
                let next = strips.lock().unwrap_or_else(|e| e.into_inner()).next();
                let Some((i, band)) = next else { break };
                render_rows(&raster_params, source, blurred, band, i * rows_per);
            };
            std::thread::scope(|scope| {
                for _ in 1..workers {
                    scope.spawn(render);
                }
                render();
            });
        } else {
            render_rows(&raster_params, source, blurred, pixels, 0);
        }

        scratch.shrink_if_oversized();
    });
}

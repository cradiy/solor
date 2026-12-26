use solor::{
    BackEdge, CpuLayerPair, FilterRegion, LayerShader, NavigationAction, Pixels,
    SnapshotTransitionSpec, px,
};
use std::{ops::Range, sync::OnceLock, time::Duration};

/// Slides pages horizontally, with a centered scale and fade for interactive
/// right-edge Back. Pass this directly to
/// `cx.navigation_stack_with_transition(root, page_slide)`.
pub fn page_slide(action: NavigationAction) -> SnapshotTransitionSpec {
    page_slide_with_radius(action, px(36.))
}

/// Sets the G2 corner radius of the dragged page. Use zero for square corners.
pub fn page_slide_with_radius(action: NavigationAction, radius: Pixels) -> SnapshotTransitionSpec {
    let radius = radius.get().max(0.);
    // A negative radius marks a push. Only free drags supply a direction.
    let (radius, millis) = match action {
        NavigationAction::Pop {
            edge: Some(BackEdge::Right),
            interactive: true,
        } => return centered_back(radius),
        NavigationAction::Pop {
            interactive: true, ..
        } => (radius, 280),
        NavigationAction::Pop { edge: Some(_), .. } => (0., 170),
        NavigationAction::Pop { .. } => (0., 280),
        NavigationAction::Push | NavigationAction::Replace => (-1., 280),
    };
    static SHADER: OnceLock<LayerShader> = OnceLock::new();
    let shader = SHADER.get_or_init(|| {
        LayerShader::new(concat!(
            include_str!("page_corner.wgsl"),
            include_str!("page_slide.wgsl")
        ))
    });
    SnapshotTransitionSpec::new(shader.clone(), Duration::from_millis(millis))
        .params([0., radius, 0.])
        .with_motion_params_fn(move |_, p, drag| {
            let [x, y] = drag.unwrap_or_default();
            [p, x, radius, y]
        })
        .with_cpu(CpuLayerPair::new(slide))
}

fn corner_coverage(x: f32, y: f32, radius: f32) -> f32 {
    if x >= radius || y >= radius {
        return 1.;
    }
    let d = (radius - x).powi(4) + (radius - y).powi(4);
    (radius + 0.5 - d.sqrt().sqrt()).clamp(0., 1.)
}

fn centered_back(radius: f32) -> SnapshotTransitionSpec {
    static SHADER: OnceLock<LayerShader> = OnceLock::new();
    let shader = SHADER.get_or_init(|| {
        LayerShader::new(concat!(
            include_str!("page_corner.wgsl"),
            include_str!("centered_back.wgsl")
        ))
    });
    const PREVIEW: f32 = 0.5;
    SnapshotTransitionSpec::new(shader.clone(), Duration::from_millis(320))
        .back_preview_limit(PREVIEW)
        .params([PREVIEW, 0.9, radius])
        .easing(|t| {
            let u = t - 1.;
            1. + u * u * (2. * u + 1.)
        })
        .with_cpu(CpuLayerPair::new(scale_and_fade))
}

fn scale_and_fade(
    first: &[[u8; 4]],
    second: &[[u8; 4]],
    out: &mut [[u8; 4]],
    region: FilterRegion,
    [progress, limit, min_scale, radius]: [f32; 4],
) {
    if progress == 0. || out.is_empty() {
        out.copy_from_slice(first);
        return;
    }
    if progress >= 1. {
        out.copy_from_slice(second);
        return;
    }
    let preview = (progress / limit).min(1.);
    let opacity = ((1. - progress) / (1. - limit)).min(1.);
    let scale = 1. - preview * (1. - min_scale);
    let density = region.scale.0 as f32;
    let width = region.extent.width as usize;
    let height = region.extent.height as usize;
    let half_w = region.size.width.get() * 0.5;
    let half_h = region.size.height.get() * 0.5;
    let cx = half_w * density - region.offset[0] as f32;
    let cy = half_h * density - region.offset[1] as f32;
    let radius = (radius * preview.max(0.)).min(half_w.min(half_h) * scale) * density;
    let shade = 1. - 0.25 * opacity;
    for (y, row) in out.chunks_exact_mut(width).enumerate() {
        let dy = y as f32 + 0.5 - cy;
        let sy = cy + dy / scale - 0.5;
        let ry = half_h * scale * density - dy.abs();
        for (x, dst) in row.iter_mut().enumerate() {
            let dx = x as f32 + 0.5 - cx;
            let sx = cx + dx / scale - 0.5;
            let rx = half_w * scale * density - dx.abs();
            let coverage = corner_coverage(rx, ry, radius);
            let top = crate::sampling::linear(first, width, height, sx, sy);
            let base = second[y * width + x];
            let alpha = coverage * opacity;
            let behind = 1. - top[3] * alpha / 255.;
            *dst = std::array::from_fn(|i| {
                let weight = if i == 3 { behind } else { behind * shade };
                (top[i] * alpha + f32::from(base[i]) * weight + 0.5) as u8
            });
        }
    }
}

fn slide(
    first: &[[u8; 4]],
    second: &[[u8; 4]],
    out: &mut [[u8; 4]],
    region: FilterRegion,
    [progress, horizontal, radius, vertical]: [f32; 4],
) {
    let p = progress.clamp(0., 1.);
    let (front, behind, travel) = if radius >= 0. {
        (first, second, p)
    } else {
        (second, first, 1. - p)
    };
    if travel == 0. || out.is_empty() {
        out.copy_from_slice(front);
        return;
    }
    if travel == 1. {
        out.copy_from_slice(behind);
        return;
    }
    let width = region.extent.width as usize;
    let scale = region.scale.0 as f32;
    let full = region.size.width.get() * scale;
    let height = region.extent.height as usize;
    let full_height = region.size.height.get() * scale;
    let radius = (radius.max(0.) * (travel * 5.).min(1.) * scale).min(full.min(full_height) * 0.5);
    let free = horizontal != 0. || vertical != 0.;
    let direction = if free { horizontal } else { 1. };
    let dy = vertical * travel * full_height;
    let dx = direction * travel * full;
    // Keep the revealed page steady while a free drag changes direction.
    let shift = if free {
        0.
    } else {
        direction * (1. - travel) * 0.25 * full
    };
    let brightness = 1. - 0.15 * (1. - travel);

    // Resolve the shared boundary once in the unclipped page's coordinates.
    let edge = if direction > 0. { dx } else { full + dx };
    let split = ((edge - region.offset[0] as f32 - 0.5).ceil() as usize).min(width);
    let (front_span, back_span) = if direction > 0. {
        (split..width, 0..split)
    } else {
        (0..split, split..width)
    };
    let project = |span: Range<usize>, offset: f32| {
        let delta = ((offset + 0.5).floor() as isize).clamp(-(width as isize), width as isize);
        let start = span
            .start
            .max(0usize.saturating_add_signed(-delta))
            .min(span.end);
        let end = span.end.min(width.saturating_add_signed(-delta)).max(start);
        let src = start.saturating_add_signed(delta).min(width);
        (start..end, src..src + (end - start))
    };
    let (fg, fg_src) = project(front_span, -dx);
    let (bg, bg_src) = project(back_span, shift);
    let left = dx - region.offset[0] as f32;
    let top_edge = dy - region.offset[1] as f32;
    let corner_ranges = [
        fg.start..fg.end.min((left + radius).ceil() as usize),
        fg.start.max((left + full - radius).floor() as usize)..fg.end,
    ];
    let base_offset = (shift + 0.5).floor() as usize;
    // The trailing corners can reveal pixels beyond the parallax-shifted page.
    let last_column = ((full - region.offset[0] as f32).round() as usize).saturating_sub(1);
    let row_delta = (0.5 - dy).floor() as isize;
    for (y, (row, base)) in out
        .chunks_exact_mut(width)
        .zip(behind.chunks_exact(width))
        .enumerate()
    {
        let Some(src_y) = y.checked_add_signed(row_delta).filter(|y| *y < height) else {
            dim(row, base, brightness);
            continue;
        };
        let top = &front[src_y * width..][..width];
        if fg.len() + bg.len() < width {
            row.fill([0; 4]);
        }
        row[fg.clone()].copy_from_slice(&top[fg_src.clone()]);
        dim(&mut row[bg.clone()], &base[bg_src.clone()], brightness);
        let local_y = y as f32 + 0.5 - top_edge;
        let inset_y = local_y.min(full_height - local_y);
        if radius > 0. && inset_y < radius {
            for x in corner_ranges[0].clone().chain(corner_ranges[1].clone()) {
                let local_x = x as f32 + 0.5 - left;
                let coverage = corner_coverage(local_x.min(full - local_x), inset_y, radius);
                if coverage < 1. {
                    let mut behind = base
                        .get((x + base_offset).min(last_column))
                        .copied()
                        .unwrap_or_default();
                    for c in &mut behind[..3] {
                        *c = (f32::from(*c) * brightness + 0.5) as u8;
                    }
                    row[x] = super::mix_premul(behind, row[x], coverage);
                }
            }
        }
    }
}

fn dim(out: &mut [[u8; 4]], source: &[[u8; 4]], brightness: f32) {
    for (dst, color) in out.iter_mut().zip(source) {
        *dst = *color;
        for c in &mut dst[..3] {
            *c = (f32::from(*c) * brightness + 0.5) as u8;
        }
    }
}

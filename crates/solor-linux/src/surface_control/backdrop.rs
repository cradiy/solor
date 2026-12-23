use solor::platform::{BackdropRegion, SurfaceRect};
use std::io;

pub(crate) const MAX_REGIONS: usize = 32;

#[derive(Debug, PartialEq)]
pub(crate) enum BackdropRequest {
    Blur(Vec<[i32; 4]>),
    Optical(Vec<BackdropRegion>),
}

impl BackdropRequest {
    pub(crate) fn blur(rects: &[SurfaceRect]) -> io::Result<Self> {
        super::region_rectangles(rects).map(Self::Blur)
    }

    pub(crate) fn optical(regions: &[BackdropRegion]) -> io::Result<Self> {
        if regions.len() > MAX_REGIONS {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "too many optical backdrop regions (maximum 32)",
            ));
        }
        for region in regions {
            validate(region)?;
        }
        Ok(Self::Optical(regions.to_vec()))
    }

    pub(crate) fn is_empty(&self) -> bool {
        match self {
            Self::Blur(rects) => rects.is_empty(),
            Self::Optical(regions) => regions.is_empty(),
        }
    }
}

fn validate(region: &BackdropRegion) -> io::Result<()> {
    // The Wayland encoder truncates to signed 24.8 fixed point.
    let fixed = |x: f32| (-8388608.0..8388608.0).contains(&x);
    let positive = |x: f32| x >= 1.0 / 256.0 && fixed(x);
    let unit = |x: f32| (0.0..=1.0).contains(&x);
    let invalid = |message| io::Error::new(io::ErrorKind::InvalidInput, message);
    let bounds = region.bounds;
    if !fixed(bounds.origin.x.get())
        || !fixed(bounds.origin.y.get())
        || !positive(bounds.size.width.get())
        || !positive(bounds.size.height.get())
    {
        return Err(invalid(
            "invalid backdrop rectangle for Wayland fixed point",
        ));
    }
    let r = region.radii;
    if ![r.top_left, r.top_right, r.bottom_right, r.bottom_left]
        .iter()
        .all(|v| v.is_extent() && fixed(v.get()))
        || !fixed(region.corner_exponent)
        || region.corner_exponent < 2.0
    {
        return Err(invalid("invalid backdrop corner radius or exponent"));
    }
    let m = region.material;
    if ![m.blur_radius, m.bevel_width, m.dispersion, m.rim_width]
        .iter()
        .all(|v| v.is_extent() && fixed(v.get()))
        || !fixed(m.refraction.get())
        || !positive(m.bevel_power)
        || !unit(m.frost)
        || !unit(m.edge_frost)
    {
        return Err(invalid("invalid backdrop blur or refraction"));
    }
    if ![m.contrast, m.saturation]
        .iter()
        .all(|&v| v >= 0.0 && fixed(v))
        || !(-1.0..=1.0).contains(&m.brightness)
        || !unit(m.sheen)
        || !unit(m.caustic)
        || !fixed(m.light_angle)
        || !(0.0..=0.25).contains(&m.noise)
    {
        return Err(invalid("invalid backdrop color or lighting"));
    }
    Ok(())
}

use super::{DeviceSize, RasterScale, Size, ToplevelSizing, WindowOptions, px};

fn logical(w: f32, h: f32) -> Size {
    Size {
        width: px(w),
        height: px(h),
    }
}

#[test]
fn content_refits_from_its_original_pixels_as_output_bounds_and_scale_change() {
    let options = WindowOptions::new("Player")
        .size(px(1280.), px(720.))
        .fixed_content_size(DeviceSize {
            width: 1920,
            height: 1080,
        });
    let mut sizing = ToplevelSizing::new(&options).unwrap();
    assert_eq!(sizing.initial, logical(1280., 720.));
    let fit = sizing.fit.as_mut().unwrap();
    fit.pending_bounds = Some(logical(1800., 900.));
    assert_eq!(fit.fitted(RasterScale::ONE), sizing.initial);
    fit.configure();
    assert_eq!(fit.fitted(RasterScale::ONE), logical(1600., 900.));
    assert_eq!(fit.fitted(RasterScale(1.25)), logical(1536., 864.));
    assert_eq!(fit.fitted(RasterScale(2.)), logical(960., 540.));
    fit.pending_bounds = None;
    fit.configure();
    assert_eq!(fit.fitted(RasterScale::ONE), sizing.initial);
}

#[test]
fn four_k_content_fits_the_window_cpu_budget_on_a_large_output() {
    let options = WindowOptions::new("Player").fixed_content_size(DeviceSize {
        width: 3840,
        height: 2160,
    });
    let mut fit = ToplevelSizing::new(&options).unwrap().fit.unwrap();
    fit.pending_bounds = Some(logical(3840., 2160.));
    fit.configure();
    let fitted = |budget| {
        fit.renderable_size(RasterScale(1.5), |size| {
            super::super::budgeted_buffer_size(180, size, budget).is_ok_and(|s| s.is_some())
        })
    };
    assert_eq!(fitted(options.cpu_pixel_budget), logical(2560., 1440.));
    let size = fitted(Some(4 * 1024 * 1024));
    assert!(size.width > px(1700.) && size.width < px(2560.));
    assert!((size.height.get() - size.width.get() * 9. / 16.).abs() <= 1.);
}

#[test]
fn fractional_bounds_constrain_the_initial_allocation_before_fixing_the_size() {
    let options = WindowOptions::new("Player")
        .size(px(120.25), px(800.5))
        .min_size(px(320.25), px(180.0))
        .max_size(px(640.0), px(360.75));
    let sizing = ToplevelSizing::new(&options).unwrap();
    assert_eq!(sizing.min, Some((321, 180)));
    assert_eq!(sizing.max, Some((640, 360)));
    assert_eq!(
        (sizing.initial.width, sizing.initial.height),
        (px(321.0), px(360.0))
    );
    let fixed = ToplevelSizing::new(&options.resizable(false)).unwrap();
    assert_eq!(fixed.min, Some((321, 360)));
    assert_eq!(fixed.max, fixed.min);
    assert!(!fixed.resizable);
}

#[test]
fn unusable_bounds_fail_before_creating_a_native_window() {
    let options = WindowOptions::new("Player");
    for invalid in [
        options
            .min_size(px(1.25), px(1.0))
            .max_size(px(1.75), px(5.0)),
        options.max_size(px(0.5), px(50.0)),
        options.min_size(px(-0.5), px(50.0)),
        options.min_size(px(f32::NAN), px(50.0)),
        options.max_size(px(i32::MAX as f32), px(50.0)),
    ] {
        assert!(ToplevelSizing::new(&invalid).is_err());
    }
}

//! Validate device selection and required GPU capabilities.
#![cfg(not(target_arch = "wasm32"))]

use solor_render_gpu::{GpuAdapter, GpuRequirements};

#[test]
fn required_gpu_capabilities_are_checked_before_device_creation() {
    let mut requirements = GpuRequirements {
        features: wgpu::Features::TIMESTAMP_QUERY,
        ..Default::default()
    };
    let limits = wgpu::Limits::default();
    assert!(
        requirements
            .check(wgpu::Features::empty(), &limits)
            .is_err()
    );
    requirements.check(requirements.features, &limits).unwrap();
    requirements.limits.max_texture_dimension_3d *= 2;
    assert!(requirements.check(requirements.features, &limits).is_err());
}

#[test]
#[ignore = "requires a GPU adapter"]
fn explicit_selection_matches_the_device_and_rejects_unknown_ids() -> anyhow::Result<()> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let mut requirements = GpuRequirements::default();
    let info =
        pollster::block_on(requirements.request_adapter(&instance, wgpu::Backends::all(), None))?
            .get_info();
    let backend = info.backend.into();
    requirements.adapter = GpuAdapter::Device {
        vendor: info.vendor,
        device: info.device,
    };
    let selected =
        pollster::block_on(requirements.request_adapter(&instance, backend, None))?.get_info();
    assert_eq!(
        (selected.vendor, selected.device),
        (info.vendor, info.device)
    );
    requirements.adapter = GpuAdapter::Device {
        vendor: u32::MAX,
        device: u32::MAX,
    };
    assert!(pollster::block_on(requirements.request_adapter(&instance, backend, None)).is_err());
    Ok(())
}

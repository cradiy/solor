use super::*;
use wgpu::{Backends, DeviceType};

#[test]
fn default_probe_order_tries_vulkan_then_gl() {
    assert_eq!(
        probe_order(None).as_slice(),
        &[Backends::VULKAN, Backends::GL]
    );
    assert_eq!(
        probe_order(Some(Backends::empty())).as_slice(),
        &[Backends::VULKAN, Backends::GL]
    );
}

#[test]
fn env_override_restricts_probe_order_to_requested_backends() {
    assert_eq!(probe_order(Some(Backends::GL)).as_slice(), &[Backends::GL]);
    assert_eq!(
        probe_order(Some(Backends::VULKAN)).as_slice(),
        &[Backends::VULKAN]
    );
}

#[test]
fn vulkan_hardware_adapter_short_circuits_without_probing_gl() {
    let mut probed = Vec::new();
    let (chosen, name) = select_backend(&[Backends::VULKAN, Backends::GL], |backends| {
        probed.push(backends);
        match backends {
            Backends::VULKAN => Ok::<_, &str>(("vk-hw", DeviceType::DiscreteGpu)),
            Backends::GL => panic!("GL must not be probed when Vulkan hardware is available"),
            _ => unreachable!(),
        }
    })
    .expect("vulkan hardware");

    assert_eq!(chosen, Backends::VULKAN);
    assert_eq!(name, "vk-hw");
    assert_eq!(probed, vec![Backends::VULKAN]);
}

#[test]
fn falls_back_to_gl_when_vulkan_unavailable() {
    let mut probed = Vec::new();
    let (chosen, name) = select_backend(&[Backends::VULKAN, Backends::GL], |backends| {
        probed.push(backends);
        match backends {
            Backends::VULKAN => Err("no vulkan"),
            Backends::GL => Ok(("gl-hw", DeviceType::IntegratedGpu)),
            _ => unreachable!(),
        }
    })
    .expect("gl fallback");

    assert_eq!(chosen, Backends::GL);
    assert_eq!(name, "gl-hw");
    assert_eq!(probed, vec![Backends::VULKAN, Backends::GL]);
}

#[test]
fn prefers_gl_hardware_over_vulkan_cpu_software_adapter() {
    let mut probed = Vec::new();
    let (chosen, name) = select_backend(&[Backends::VULKAN, Backends::GL], |backends| {
        probed.push(backends);
        match backends {
            Backends::VULKAN => Ok::<_, &str>(("lavapipe", DeviceType::Cpu)),
            Backends::GL => Ok(("gl-hw", DeviceType::IntegratedGpu)),
            _ => unreachable!(),
        }
    })
    .expect("gl hardware beats vulkan cpu");

    assert_eq!(chosen, Backends::GL);
    assert_eq!(name, "gl-hw");
    assert_eq!(probed, vec![Backends::VULKAN, Backends::GL]);
}

#[test]
fn keeps_vulkan_software_adapter_when_no_hardware_adapter_exists() {
    let mut probed = Vec::new();
    let (chosen, name) = select_backend(&[Backends::VULKAN, Backends::GL], |backends| {
        probed.push(backends);
        match backends {
            Backends::VULKAN => Ok::<_, &str>(("lavapipe", DeviceType::Cpu)),
            Backends::GL => Err("no gl"),
            _ => unreachable!(),
        }
    })
    .expect("software fallback");

    assert_eq!(chosen, Backends::VULKAN);
    assert_eq!(name, "lavapipe");
    assert_eq!(probed, vec![Backends::VULKAN, Backends::GL]);
}

#[test]
fn returns_error_when_all_backends_fail() {
    let result: std::result::Result<(Backends, &str), &str> = select_backend(
        &[Backends::VULKAN, Backends::GL],
        |backends| match backends {
            Backends::VULKAN => Err("vk failed"),
            Backends::GL => Err("gl failed"),
            _ => unreachable!(),
        },
    );

    assert_eq!(result, Err("gl failed"));
}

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

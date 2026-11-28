//! Linux video buffer negotiation and import for a Vulkan rendering adapter.

mod frame;
pub use solor_media_core::frame::{DmaBufPlane, Nv12DmaBuf};

use anyhow::{Result, anyhow};
use ash::vk;

/// A DRM layout supported for sampling an imported NV12 image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Nv12Modifier {
    /// DRM format modifier used by the producer.
    pub modifier: u64,
    /// Number of memory-plane layouts required by this modifier.
    pub plane_count: u32,
}

/// Queries the adapter before negotiating a decoder output format. An empty list
/// means the adapter cannot import NV12 DMA-BUF images with separate Y and UV views.
/// Importing a particular allocation also requires compatible memory on that device.
#[allow(unsafe_code)]
pub fn nv12_modifiers(adapter: &wgpu::Adapter) -> Result<Vec<Nv12Modifier>> {
    let required =
        wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF | wgpu::Features::TEXTURE_FORMAT_NV12;
    if !adapter.features().contains(required) {
        return Ok(Vec::new());
    }
    // SAFETY: All calls below query the physical device through its owning instance
    // while the HAL borrow is live. No handles or pointers escape the query.
    let Some(adapter) = (unsafe { adapter.as_hal::<wgpu::hal::api::Vulkan>() }) else {
        return Ok(Vec::new());
    };
    let caps = adapter.physical_device_capabilities();
    if !caps.supports_extension(ash::ext::queue_family_foreign::NAME) {
        return Ok(Vec::new());
    }
    if caps.properties().api_version < vk::API_VERSION_1_2
        && !caps.supports_extension(ash::khr::image_format_list::NAME)
    {
        return Ok(Vec::new());
    }
    let instance = adapter.shared_instance().raw_instance();
    let device = adapter.raw_physical_device();
    let format = vk::Format::G8_B8R8_2PLANE_420_UNORM;
    let mut list = vk::DrmFormatModifierPropertiesListEXT::default();
    unsafe {
        instance.get_physical_device_format_properties2(
            device,
            format,
            &mut vk::FormatProperties2::default().push_next(&mut list),
        );
    }
    let mut entries = vec![
        vk::DrmFormatModifierPropertiesEXT::default();
        list.drm_format_modifier_count as usize
    ];
    if entries.is_empty() {
        return Ok(Vec::new());
    }
    let mut list = vk::DrmFormatModifierPropertiesListEXT::default()
        .drm_format_modifier_properties(&mut entries);
    unsafe {
        instance.get_physical_device_format_properties2(
            device,
            format,
            &mut vk::FormatProperties2::default().push_next(&mut list),
        );
    }
    let count = list.drm_format_modifier_count as usize;
    let handle = vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT;
    let views = [format, vk::Format::R8_UNORM, vk::Format::R8G8_UNORM];
    let mut supported = Vec::new();
    for entry in entries.into_iter().take(count) {
        if !entry
            .drm_format_modifier_tiling_features
            .contains(vk::FormatFeatureFlags::SAMPLED_IMAGE)
        {
            continue;
        }
        let mut modifier = vk::PhysicalDeviceImageDrmFormatModifierInfoEXT::default()
            .drm_format_modifier(entry.drm_format_modifier)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        let mut external = vk::PhysicalDeviceExternalImageFormatInfo::default().handle_type(handle);
        let mut view_formats = vk::ImageFormatListCreateInfo::default().view_formats(&views);
        let query = vk::PhysicalDeviceImageFormatInfo2::default()
            .format(format)
            .ty(vk::ImageType::TYPE_2D)
            .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
            .usage(vk::ImageUsageFlags::SAMPLED)
            .flags(vk::ImageCreateFlags::MUTABLE_FORMAT | vk::ImageCreateFlags::EXTENDED_USAGE)
            .push_next(&mut modifier)
            .push_next(&mut external)
            .push_next(&mut view_formats);
        let mut properties = vk::ExternalImageFormatProperties::default();
        let mut output = vk::ImageFormatProperties2::default().push_next(&mut properties);
        match unsafe {
            instance.get_physical_device_image_format_properties2(device, &query, &mut output)
        } {
            Ok(()) => {}
            Err(vk::Result::ERROR_FORMAT_NOT_SUPPORTED) => continue,
            Err(error) => {
                return Err(anyhow!(
                    "failed to query NV12 DMA-BUF modifier {:#x}: {error}",
                    entry.drm_format_modifier
                ));
            }
        }
        let memory = properties.external_memory_properties;
        if memory.compatible_handle_types.contains(handle)
            && memory
                .external_memory_features
                .contains(vk::ExternalMemoryFeatureFlags::IMPORTABLE)
        {
            supported.push(Nv12Modifier {
                modifier: entry.drm_format_modifier,
                plane_count: entry.drm_format_modifier_plane_count,
            });
        }
    }
    Ok(supported)
}

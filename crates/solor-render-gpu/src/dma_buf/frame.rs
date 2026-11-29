//! Vulkan import and queue ownership for a single-object video frame.
use crate::video::{Nv12Converter, VideoOrientation};
use anyhow::{Context, Result, ensure};
use ash::vk;
use rustix::event::{PollFd, PollFlags, poll};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, IntoRawFd};
use std::sync::Arc;
use wgpu::hal::api::Vulkan;

use super::Nv12DmaBuf;

impl Nv12Converter {
    /// Imports an implicitly synchronized decoder frame and submits its RGBA conversion.
    /// A pending producer fence returns an I/O error of kind `WouldBlock`. The destination
    /// can be sampled by subsequent submissions on the same queue. Call from a worker:
    /// importing waits for the ownership transition into Vulkan's sampling layout.
    ///
    /// # Safety
    ///
    /// The lease must export the described NV12 allocation with a two-plane modifier
    /// negotiated for this adapter. It must grant exclusive access from the foreign
    /// queue family in GENERAL layout, with producer writes covered by the DMA-BUF
    /// fence, and prevent producer reuse until dropped. The queue and destination
    /// must belong to the converter's device.
    #[allow(unsafe_code)]
    pub unsafe fn submit_dma_buf<B: AsFd + Send + 'static>(
        &self,
        queue: &wgpu::Queue,
        frame: Nv12DmaBuf<B>,
        destination: &wgpu::Texture,
        orientation: VideoOrientation,
    ) -> Result<wgpu::SubmissionIndex> {
        let device = &self.device;
        let [width, height] = frame.size;
        ensure!(
            width > 0
                && height > 0
                && width.is_multiple_of(2)
                && height.is_multiple_of(2)
                && orientation.display_size(frame.size)
                    == [destination.width(), destination.height()],
            "expected matching even NV12 dimensions"
        );
        ensure!(
            device.features().contains(
                wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF
                    | wgpu::Features::TEXTURE_FORMAT_NV12
            ),
            "device lacks NV12 DMA-BUF import"
        );
        let fd = frame.buffer.as_fd();
        let mut fds = [PollFd::new(&fd, PollFlags::IN)];
        if poll(&mut fds, Some(&Default::default()))? == 0 {
            return Err(std::io::Error::from(std::io::ErrorKind::WouldBlock).into());
        }
        ensure!(
            fds[0].revents() == PollFlags::IN,
            "DMA-BUF producer fence failed"
        );

        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let desc = wgpu::TextureDescriptor {
            label: Some("Decoded NV12"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::NV12,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        };
        // SAFETY: The device owns the HAL handles. The imported image is used only
        // between the paired ownership barriers below and never escapes this submission.
        let hal = unsafe { device.as_hal::<Vulkan>() }.context("expected a Vulkan device")?;
        ensure!(
            hal.enabled_device_extensions()
                .contains(&ash::ext::queue_family_foreign::NAME),
            "device lacks foreign queue ownership transfers"
        );
        let raw = hal.raw_device().clone();
        let family = hal.queue_family_index();
        let allocation = Arc::new(unsafe { import(&hal, fd, &frame)? });
        let image = allocation.image;
        let native = allocation.clone();
        let uses = wgpu::wgt::TextureUses::RESOURCE;
        let imported = unsafe {
            hal.texture_from_raw(
                image,
                &wgpu::hal::TextureDescriptor {
                    label: desc.label,
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: desc.dimension,
                    format: desc.format,
                    usage: uses,
                    memory_flags: wgpu::hal::MemoryFlags::empty(),
                    view_formats: vec![],
                },
                Some(Box::new(move || drop(native))),
                wgpu::hal::vulkan::TextureMemory::External,
            )
        };
        drop(hal);
        let acquire = unsafe { ownership_barrier(device, &raw, family, image, true)? };
        let release = unsafe { ownership_barrier(device, &raw, family, image, false)? };
        release.on_submitted_work_done(move || drop((allocation, frame.buffer)));
        let index = queue.submit([acquire]);
        // create_texture_from_hal requires the declared layout at the moment of wrap.
        if let Err(error) = device.poll(wgpu::PollType::Wait {
            submission_index: Some(index),
            timeout: None,
        }) {
            if matches!(error, wgpu::PollError::Timeout) {
                queue.submit([release]);
            }
            return Err(error.into());
        }
        let source = unsafe { device.create_texture_from_hal::<Vulkan>(imported, &desc, uses) };
        let mut encoder = device.create_command_encoder(&Default::default());
        if let Err(error) = self.encode(&mut encoder, &source, destination, orientation) {
            queue.submit([release]);
            return Err(error);
        }
        Ok(queue.submit([encoder.finish(), release]))
    }
}

// wgpu requires separate command encoders for HAL and tracked commands.
#[allow(unsafe_code)]
unsafe fn ownership_barrier(
    device: &wgpu::Device,
    raw: &ash::Device,
    family: u32,
    image: vk::Image,
    acquire: bool,
) -> Result<wgpu::CommandBuffer> {
    let (foreign, local) = (vk::QUEUE_FAMILY_FOREIGN_EXT, family);
    let (general, sampled) = (
        vk::ImageLayout::GENERAL,
        vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
    );
    let (none, read) = (vk::AccessFlags::empty(), vk::AccessFlags::SHADER_READ);
    let (src, dst, old, new, before, after) = if acquire {
        (foreign, local, general, sampled, none, read)
    } else {
        (local, foreign, sampled, general, read, none)
    };
    let barrier = vk::ImageMemoryBarrier::default()
        .src_queue_family_index(src)
        .dst_queue_family_index(dst)
        .src_access_mask(before)
        .dst_access_mask(after)
        .old_layout(old)
        .new_layout(new)
        .image(image)
        .subresource_range(
            vk::ImageSubresourceRange::default()
                .aspect_mask(vk::ImageAspectFlags::COLOR)
                .level_count(1)
                .layer_count(1),
        );
    let mut encoder = device.create_command_encoder(&Default::default());
    unsafe {
        encoder.as_hal_mut::<Vulkan, _, _>(|hal| -> Result<()> {
            let command = hal
                .context("could not record DMA-BUF barrier")?
                .raw_handle();
            raw.cmd_pipeline_barrier(
                command,
                vk::PipelineStageFlags::ALL_COMMANDS,
                vk::PipelineStageFlags::ALL_COMMANDS,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[barrier],
            );
            Ok(())
        })?
    };
    Ok(encoder.finish())
}

struct Allocation {
    device: ash::Device,
    image: vk::Image,
    memory: vk::DeviceMemory,
}

impl Drop for Allocation {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // Both the texture and the release submission retain the imported allocation.
        unsafe {
            self.device.destroy_image(self.image, None);
            self.device.free_memory(self.memory, None);
        }
    }
}

#[allow(unsafe_code)]
unsafe fn import<B>(
    device: &wgpu::hal::vulkan::Device,
    fd: BorrowedFd<'_>,
    frame: &Nv12DmaBuf<B>,
) -> Result<Allocation> {
    let allocation_size = u64::try_from(rustix::fs::fstat(fd)?.st_size)?;
    let fd = fd.try_clone_to_owned()?;
    let format = vk::Format::G8_B8R8_2PLANE_420_UNORM;
    let formats = [format, vk::Format::R8_UNORM, vk::Format::R8G8_UNORM];
    let mut views = vk::ImageFormatListCreateInfo::default().view_formats(&formats);
    let layouts = frame.planes.map(|p| {
        vk::SubresourceLayout::default()
            .offset(p.offset)
            .row_pitch(p.stride.into())
    });
    ensure!(
        layouts
            .iter()
            .all(|p| p.offset < allocation_size && p.row_pitch > 0),
        "invalid DMA-BUF plane layout"
    );
    let mut modifier = vk::ImageDrmFormatModifierExplicitCreateInfoEXT::default()
        .drm_format_modifier(frame.modifier)
        .plane_layouts(&layouts);
    let handle = vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT;
    let mut external = vk::ExternalMemoryImageCreateInfo::default().handle_types(handle);
    let info = vk::ImageCreateInfo::default()
        .flags(vk::ImageCreateFlags::MUTABLE_FORMAT | vk::ImageCreateFlags::EXTENDED_USAGE)
        .image_type(vk::ImageType::TYPE_2D)
        .format(format)
        .extent(vk::Extent3D {
            width: frame.size[0],
            height: frame.size[1],
            depth: 1,
        })
        .mip_levels(1)
        .array_layers(1)
        .samples(vk::SampleCountFlags::TYPE_1)
        .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
        .usage(vk::ImageUsageFlags::SAMPLED)
        .sharing_mode(vk::SharingMode::EXCLUSIVE)
        .push_next(&mut views)
        .push_next(&mut modifier)
        .push_next(&mut external);
    let raw = device.raw_device();
    let extension =
        ash::khr::external_memory_fd::Device::new(device.shared_instance().raw_instance(), raw);
    let mut properties = vk::MemoryFdPropertiesKHR::default();
    // SAFETY: fd is a live duplicate of the negotiated exporter handle. Vulkan
    // consumes it only on successful allocation. All create-info borrows are local.
    unsafe { extension.get_memory_fd_properties(handle, fd.as_raw_fd(), &mut properties)? };
    let image = unsafe { raw.create_image(&info, None)? };
    let allocate = || -> Result<_> {
        let requirements = unsafe { raw.get_image_memory_requirements(image) };
        let types = properties.memory_type_bits & requirements.memory_type_bits;
        ensure!(
            types != 0 && requirements.size <= allocation_size,
            "incompatible DMA-BUF allocation"
        );
        let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(image);
        let mut import = vk::ImportMemoryFdInfoKHR::default()
            .handle_type(handle)
            .fd(fd.as_raw_fd());
        let info = vk::MemoryAllocateInfo::default()
            .allocation_size(allocation_size)
            .memory_type_index(types.trailing_zeros())
            .push_next(&mut dedicated)
            .push_next(&mut import);
        let memory = unsafe { raw.allocate_memory(&info, None)? };
        let _ = fd.into_raw_fd();
        if let Err(error) = unsafe { raw.bind_image_memory(image, memory, 0) } {
            unsafe { raw.free_memory(memory, None) };
            return Err(error.into());
        }
        Ok(memory)
    };
    match allocate() {
        Ok(memory) => Ok(Allocation {
            device: raw.clone(),
            image,
            memory,
        }),
        Err(error) => {
            unsafe { raw.destroy_image(image, None) };
            Err(error)
        }
    }
}

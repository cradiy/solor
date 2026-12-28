#![allow(unsafe_code)]

use anyhow::{Context, Result, ensure};
use solor::{DisplayImage, platform::VideoOutput};
use solor_media_core::frame::{Dx12VideoDevice, Dx12VideoFrame};
use std::{
    ffi::c_void,
    sync::{Arc, OnceLock},
};
use wgpu::hal::api::Dx12;
use windows::{
    Win32::Graphics::Direct3D12::{ID3D12CommandQueue, ID3D12Device, ID3D12Resource},
    core::Interface,
};

/// Shares a DX12 render queue with a video producer.
pub struct WindowVideoOutput {
    watch: Option<crate::GpuDeviceWatch>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    native: ID3D12Device,
    direct: ID3D12CommandQueue,
    thumbnail: Arc<OnceLock<wgpu::ComputePipeline>>,
}

impl crate::GpuRenderHooks {
    /// Returns the current DX12 device for video playback, if available.
    pub fn video_output(&self) -> Option<Arc<dyn VideoOutput>> {
        let context = self.current()?;
        let mut output = WindowVideoOutput::new(context.device, context.queue)?;
        output.watch = self.device_watch();
        Some(Arc::new(output))
    }
}

impl WindowVideoOutput {
    /// Returns `None` for non-DX12 devices or a queue from another device.
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Option<Self> {
        let (native, direct) = {
            // SAFETY: Clone the COM references without modifying wgpu's objects.
            let hal = unsafe { device.as_hal::<Dx12>() }?;
            (hal.raw_device().clone(), hal.raw_queue().clone())
        };
        // SAFETY: Only compare identities while the HAL queue is borrowed.
        if unsafe { queue.as_hal::<Dx12>() }?.as_raw() != &direct {
            return None;
        }
        Some(Self {
            watch: None,
            device,
            queue,
            native,
            direct,
            thumbnail: Arc::default(),
        })
    }
}

// SAFETY: The HAL's direct queue is shared by presentation and rendering.
// Both COM references and their owning wgpu device are retained here.
unsafe impl Dx12VideoDevice for WindowVideoOutput {
    fn device_ptr(&self) -> *mut c_void {
        self.native.as_raw()
    }
    fn queue_ptr(&self) -> *mut c_void {
        self.direct.as_raw()
    }
}

impl VideoOutput for WindowVideoOutput {
    fn import(&self, frame: &dyn Dx12VideoFrame) -> Result<DisplayImage> {
        ensure!(
            frame.device().device_ptr() == self.device_ptr()
                && frame.device().queue_ptr() == self.queue_ptr(),
            "video frame belongs to a different DX12 queue"
        );
        ensure!(
            !self
                .watch
                .as_ref()
                .is_some_and(crate::GpuDeviceWatch::is_lost),
            "DX12 video device lost"
        );
        let ptr = frame.resource_ptr();
        // SAFETY: The frame lends a live resource. Take a COM reference for wgpu.
        let resource = unsafe { ID3D12Resource::from_raw_borrowed(&ptr) }
            .context("missing DX12 video texture")?
            .clone();
        // SAFETY: The owned COM reference remains live through the query.
        let desc = unsafe { resource.GetDesc() };
        let size = wgpu::Extent3d {
            width: desc.Width.try_into()?,
            height: desc.Height,
            depth_or_array_layers: 1,
        };
        ensure!(
            size.width.max(size.height) <= self.device.limits().max_texture_dimension_2d,
            "video exceeds the device texture limit"
        );
        let descriptor = wgpu::TextureDescriptor {
            label: Some("DX12 video frame"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        };
        // SAFETY: Dx12VideoFrame guarantees the layout, state and immutability.
        // Sampling is ordered after the producer's flush on this same queue.
        let texture = unsafe {
            let raw = wgpu::hal::dx12::Device::texture_from_raw(
                resource,
                descriptor.format,
                descriptor.dimension,
                size,
                1,
                1,
            );
            self.device.create_texture_from_hal::<Dx12>(
                raw,
                &descriptor,
                wgpu::TextureUses::RESOURCE,
            )
        };
        let mut surface = crate::GpuTextureSurface::with_pipeline(
            &self.device,
            &self.queue,
            texture,
            self.thumbnail.clone(),
        );
        surface.video_watch = self.watch.clone();
        surface.video_lease = Some(frame.lease().clone());
        Ok(surface.into())
    }
}

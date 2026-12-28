use anyhow::{Context, Result};
use solor_media_core::frame::{Dx12Presenter, Dx12VideoDevice, Dx12VideoFrame};
use std::{ffi::c_void, sync::Arc, time::Duration};
use windows::{
    Win32::{
        Foundation::RECT,
        Graphics::{
            Direct3D11::*,
            Direct3D11on12::*,
            Direct3D12::*,
            Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC},
        },
        Media::MediaFoundation::*,
    },
    core::Interface,
};

pub(super) struct Transfer {
    output: Arc<dyn Dx12VideoDevice>,
    present: Dx12Presenter,
    device: ID3D12Device,
    bridge: ID3D11On12Device,
    context: ID3D11DeviceContext,
}

struct Frame<'a> {
    output: &'a dyn Dx12VideoDevice,
    texture: ID3D12Resource,
}

// SAFETY: Transfer publishes each committed texture once, after flushing its
// shader-resource transition. The frame owns the texture throughout the callback.
unsafe impl Dx12VideoFrame for Frame<'_> {
    fn device(&self) -> &dyn Dx12VideoDevice {
        self.output
    }
    fn resource_ptr(&self) -> *mut c_void {
        self.texture.as_raw()
    }
}

impl Transfer {
    pub(super) fn new(
        output: Arc<dyn Dx12VideoDevice>,
        present: Dx12Presenter,
        attributes: &IMFAttributes,
    ) -> Result<Self> {
        // SAFETY: The output keeps both COM interfaces alive and guarantees a
        // direct queue from this device. The engine retains the DXGI manager.
        unsafe {
            let device = ID3D12Device::from_raw_borrowed(&output.device_ptr())
                .context("missing DX12 device")?
                .clone();
            let queue = ID3D12CommandQueue::from_raw_borrowed(&output.queue_ptr())
                .context("missing DX12 queue")?
                .cast()?;
            let (mut d3d, mut context) = (None, None);
            D3D11On12CreateDevice(
                &device,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT.0,
                None,
                Some(&[Some(queue)]),
                0,
                Some(&mut d3d),
                Some(&mut context),
                None,
            )
            .context("create Direct3D 11-on-12 video device")?;
            let d3d = d3d.context("missing D3D11 device")?;
            let context = context.context("missing D3D11 context")?;
            let _ = context
                .cast::<ID3D11Multithread>()?
                .SetMultithreadProtected(true);
            let (mut token, mut manager) = (0, None);
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager = manager.context("missing DXGI device manager")?;
            manager.ResetDevice(&d3d, token)?;
            attributes.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &manager)?;
            Ok(Self {
                output,
                present,
                device,
                bridge: d3d.cast()?,
                context,
            })
        }
    }

    pub(super) fn submit(
        &self,
        media: &IMFMediaEngine,
        dst: &RECT,
        timestamp: Option<Duration>,
    ) -> Result<()> {
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: dst.right as u64,
            Height: dst.bottom as u32,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            ..Default::default()
        };
        let heap = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_DEFAULT,
            CreationNodeMask: 1,
            VisibleNodeMask: 1,
            ..Default::default()
        };
        let flags = D3D11_RESOURCE_FLAGS {
            BindFlags: (D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).0 as u32,
            ..Default::default()
        };
        // SAFETY: A new wrapped texture starts acquired. Release it even on a
        // failed blit and submit the transition before wgpu can sample it.
        let texture = unsafe {
            let mut resource: Option<ID3D12Resource> = None;
            self.device.CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_NONE,
                &desc,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
                None,
                &mut resource,
            )?;
            let texture = resource.context("missing DX12 video texture")?;
            let mut wrapped: Option<ID3D11Resource> = None;
            self.bridge.CreateWrappedResource(
                &texture,
                &flags,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
                D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE
                    | D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                &mut wrapped,
            )?;
            let surface = wrapped.context("missing D3D11 video surface")?;
            let transfer = media.TransferVideoFrame(&surface, None, dst, None);
            self.bridge.ReleaseWrappedResources(&[Some(surface)]);
            self.context.Flush();
            transfer.context("transfer video to DX12")?;
            texture
        };
        (self.present)(
            &Frame {
                output: self.output.as_ref(),
                texture,
            },
            timestamp,
        )
    }
}

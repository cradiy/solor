use anyhow::Result;

/// Desktop GPU selection. Explicit choices require a matching adapter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GpuAdapter {
    /// Use the system preference when it meets the device requirements.
    #[default]
    Auto,
    /// Require a discrete GPU.
    Discrete,
    /// Require an integrated GPU.
    Integrated,
    /// Match the identifiers reported by [`wgpu::AdapterInfo`].
    Device {
        /// Vendor identifier.
        vendor: u32,
        /// Device model identifier.
        device: u32,
    },
}

/// Requirements shared by all GPU windows in one event loop.
#[derive(Clone, Debug, Default)]
pub struct GpuRequirements {
    /// Restricts the choice of adapter before requesting a device.
    pub adapter: GpuAdapter,
    /// Device features that must be available before the first window opens.
    pub features: wgpu::Features,
    /// Requested device limits. Start from `wgpu::Limits::default()` for UI rendering.
    pub limits: wgpu::Limits,
}

impl GpuRequirements {
    /// Selects a compatible adapter, preferring the system choice in automatic mode.
    /// Supply the presentation surface for a window or `None` for offscreen rendering.
    pub async fn request_adapter(
        &self,
        instance: &wgpu::Instance,
        backends: wgpu::Backends,
        surface: Option<&wgpu::Surface<'_>>,
    ) -> Result<wgpu::Adapter> {
        let mut failure = None;
        if self.adapter == GpuAdapter::Auto {
            let adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    compatible_surface: surface,
                    ..Default::default()
                })
                .await?;
            if backends.contains(adapter.get_info().backend.into()) {
                match self.check(adapter.features(), &adapter.limits()) {
                    Ok(()) => return Ok(adapter),
                    Err(error) => failure = Some(error),
                }
            }
        }

        for adapter in instance.enumerate_adapters(backends).await {
            let info = adapter.get_info();
            let matches = match self.adapter {
                GpuAdapter::Auto => true,
                GpuAdapter::Discrete => info.device_type == wgpu::DeviceType::DiscreteGpu,
                GpuAdapter::Integrated => info.device_type == wgpu::DeviceType::IntegratedGpu,
                GpuAdapter::Device { vendor, device } => {
                    (info.vendor, info.device) == (vendor, device)
                }
            };
            if !matches || surface.is_some_and(|target| !adapter.is_surface_supported(target)) {
                continue;
            }
            match self.check(adapter.features(), &adapter.limits()) {
                Ok(()) => return Ok(adapter),
                Err(error) => failure = Some(error.context(info.name)),
            }
        }
        Err(failure.unwrap_or_else(|| {
            anyhow::anyhow!("no compatible {:?} adapter for {backends:?}", self.adapter)
        }))
    }

    /// Checks the required features and limits against the advertised capabilities.
    pub fn check(&self, features: wgpu::Features, limits: &wgpu::Limits) -> Result<()> {
        let missing = self.features - features;
        anyhow::ensure!(missing.is_empty(), "missing GPU features: {missing:?}");
        anyhow::ensure!(
            (self.features & wgpu::Features::all_experimental_mask()).is_empty(),
            "experimental GPU features require an explicit safety contract"
        );
        let mut failure = None;
        self.limits
            .check_limits_with_fail_fn(limits, true, |name, requested, supported| {
                failure = Some(anyhow::anyhow!(
                    "GPU limit {name}: requested {requested}, supported {supported}"
                ));
            });
        failure.map_or(Ok(()), Err)
    }
}

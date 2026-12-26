use anyhow::Result;

/// Desktop GPU selection. Android and Web validate the host-selected adapter.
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

impl GpuAdapter {
    fn matches(self, info: &wgpu::AdapterInfo) -> bool {
        match self {
            Self::Auto => true,
            Self::Discrete => info.device_type == wgpu::DeviceType::DiscreteGpu,
            Self::Integrated => info.device_type == wgpu::DeviceType::IntegratedGpu,
            Self::Device { vendor, device } => (info.vendor, info.device) == (vendor, device),
        }
    }
}

/// Device capabilities requested at startup and after device loss.
#[derive(Clone, Debug, Default)]
pub struct GpuRequirements {
    /// Restricts the choice of adapter before requesting a device.
    pub adapter: GpuAdapter,
    /// Device features that must be available before the first window opens.
    pub features: wgpu::Features,
    /// Additional features to enable when supported by the selected adapter.
    /// Inspect the resulting device's features to determine availability.
    pub optional_features: wgpu::Features,
    /// Preferred limits, applied as a group if supported and at least as capable as `limits`.
    pub preferred_limits: Option<wgpu::Limits>,
    /// Requested device limits. Start from `wgpu::Limits::default()` for UI rendering.
    pub limits: wgpu::Limits,
}

impl GpuRequirements {
    /// Selects a compatible adapter, preferring the system choice in automatic mode.
    /// Supply the presentation surface for a window or `None` for offscreen rendering.
    #[cfg(not(target_arch = "wasm32"))]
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
            if !self.adapter.matches(&info)
                || surface.is_some_and(|target| !adapter.is_surface_supported(target))
            {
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

    /// Resolves device capabilities without requesting unsupported optional features.
    pub fn device_descriptor(
        &self,
        adapter: &wgpu::Adapter,
    ) -> Result<wgpu::DeviceDescriptor<'static>> {
        anyhow::ensure!(
            self.adapter.matches(&adapter.get_info()),
            "selected GPU does not match {:?}",
            self.adapter
        );
        let features = adapter.features();
        let limits = &adapter.limits();
        self.check(features, limits)?;
        let optional =
            self.optional_features & (features - wgpu::Features::all_experimental_mask());
        let preferred = self.preferred_limits.as_ref().filter(|preferred| {
            self.limits.check_limits(preferred) && preferred.check_limits(limits)
        });
        Ok(wgpu::DeviceDescriptor {
            required_features: self.features | optional,
            required_limits: preferred.unwrap_or(&self.limits).clone(),
            ..Default::default()
        })
    }

    /// Whether initialization failure would violate an explicit device requirement.
    pub fn requires_gpu(&self) -> bool {
        self.adapter != GpuAdapter::Auto
            || !self.features.is_empty()
            || self.limits != wgpu::Limits::default()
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

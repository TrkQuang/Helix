//! GPU adapter discovery, capability inspection, and pure scoring-based selection.

use crate::sync::block_on;

/// Adapter selection policy balancing power efficiency, performance, and software fallback.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum AdapterPreference {
    /// Prefers a capable integrated GPU for efficiency, then discrete, virtual, other, CPU.
    #[default]
    Auto,
    /// Prefers a discrete GPU for peak rasterization throughput.
    HighPerformance,
    /// Strictly minimizes power (integrated GPU preferred; CPU preferred over discrete).
    LowPower,
    /// Selects a software/CPU WebGPU adapter only.
    SoftwareFallback,
}

impl AdapterPreference {
    /// Parses a CLI adapter preference string (`auto`, `high-power`, `low-power`, `software`).
    pub fn parse_name(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "high-power" | "high" | "discrete" => Some(Self::HighPerformance),
            "low-power" | "low" | "integrated" => Some(Self::LowPower),
            "software" | "cpu" => Some(Self::SoftwareFallback),
            _ => None,
        }
    }
}

/// Graphics API backend filter used during adapter enumeration.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum BackendPreference {
    /// Enumerate all backends compiled into `wgpu` on the current OS.
    #[default]
    All,
    /// Restrict to Vulkan.
    Vulkan,
    /// Restrict to Direct3D 12 (Windows).
    Dx12,
    /// Restrict to Metal (macOS/iOS).
    Metal,
    /// Restrict to OpenGL / GLES.
    Gl,
}

impl BackendPreference {
    /// Converts to `wgpu::Backends`.
    pub(crate) fn to_wgpu(self) -> wgpu::Backends {
        match self {
            Self::All => wgpu::Backends::all(),
            Self::Vulkan => wgpu::Backends::VULKAN,
            Self::Dx12 => wgpu::Backends::DX12,
            Self::Metal => wgpu::Backends::METAL,
            Self::Gl => wgpu::Backends::GL,
        }
    }
}

/// Hardware classification reported for an adapter.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum GpuDeviceType {
    /// Integrated GPU sharing system memory.
    IntegratedGpu,
    /// Discrete GPU with dedicated VRAM.
    DiscreteGpu,
    /// Software CPU rasterizer adapter (e.g. WARP, `SwiftShader`, llvmpipe).
    Cpu,
    /// Virtualized GPU.
    VirtualGpu,
    /// Unclassified adapter.
    Other,
}

/// Underlying graphics API backend of an adapter.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum GpuBackendKind {
    /// Vulkan API.
    Vulkan,
    /// Direct3D 12 API.
    Dx12,
    /// Apple Metal API.
    Metal,
    /// OpenGL / GLES API.
    Gl,
    /// Browser WebGPU API.
    BrowserWebGpu,
    /// No-op test backend.
    Noop,
}

/// Key rendering and resource limits advertised by an adapter.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct AdapterCapabilities {
    /// Maximum supported 2D texture width/height.
    pub max_texture_dimension_2d: u32,
    /// Maximum supported buffer size in bytes.
    pub max_buffer_size: u64,
    /// Maximum number of bind groups per pipeline layout.
    pub max_bind_groups: u32,
    /// Maximum uniform buffer binding size in bytes.
    pub max_uniform_buffer_binding_size: u64,
    /// Maximum storage buffer binding size in bytes.
    pub max_storage_buffer_binding_size: u64,
    /// Whether `TIMESTAMP_QUERY` is advertised.
    pub timestamp_queries: bool,
    /// Whether `Rgba8Unorm` supports render-attachment + texture-binding + copy-src usages.
    pub rgba8_unorm_renderable: bool,
}

/// Owned summary of a discovered GPU adapter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdapterInfoSummary {
    /// Driver-reported adapter name.
    pub name: String,
    /// PCI vendor ID.
    pub vendor: u32,
    /// PCI device ID.
    pub device_id: u32,
    /// Device classification.
    pub device_type: GpuDeviceType,
    /// Active backend API.
    pub backend: GpuBackendKind,
    /// Driver name string.
    pub driver: String,
    /// Driver version/info string.
    pub driver_info: String,
    /// Advertised capability snapshot.
    pub capabilities: AdapterCapabilities,
}

impl AdapterInfoSummary {
    /// Constructs a summary directly from a live `wgpu::Adapter`.
    pub(crate) fn from_wgpu(adapter: &wgpu::Adapter) -> Self {
        let info = adapter.get_info();
        let limits = adapter.limits();
        let features = adapter.features();
        let fmt_features = adapter.get_texture_format_features(wgpu::TextureFormat::Rgba8Unorm);
        let required_usages = wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC;
        Self {
            name: info.name,
            vendor: info.vendor,
            device_id: info.device,
            device_type: match info.device_type {
                wgpu::DeviceType::IntegratedGpu => GpuDeviceType::IntegratedGpu,
                wgpu::DeviceType::DiscreteGpu => GpuDeviceType::DiscreteGpu,
                wgpu::DeviceType::Cpu => GpuDeviceType::Cpu,
                wgpu::DeviceType::VirtualGpu => GpuDeviceType::VirtualGpu,
                wgpu::DeviceType::Other => GpuDeviceType::Other,
            },
            backend: match info.backend {
                wgpu::Backend::Vulkan => GpuBackendKind::Vulkan,
                wgpu::Backend::Dx12 => GpuBackendKind::Dx12,
                wgpu::Backend::Metal => GpuBackendKind::Metal,
                wgpu::Backend::Gl => GpuBackendKind::Gl,
                wgpu::Backend::BrowserWebGpu => GpuBackendKind::BrowserWebGpu,
                wgpu::Backend::Noop => GpuBackendKind::Noop,
            },
            driver: info.driver,
            driver_info: info.driver_info,
            capabilities: AdapterCapabilities {
                max_texture_dimension_2d: limits.max_texture_dimension_2d,
                max_buffer_size: limits.max_buffer_size,
                max_bind_groups: limits.max_bind_groups,
                max_uniform_buffer_binding_size: limits.max_uniform_buffer_binding_size,
                max_storage_buffer_binding_size: limits.max_storage_buffer_binding_size,
                timestamp_queries: features.contains(wgpu::Features::TIMESTAMP_QUERY),
                rgba8_unorm_renderable: fmt_features.allowed_usages.contains(required_usages),
            },
        }
    }
}

/// Pure, hardware-independent adapter scoring function selecting the best index for `pref`.
///
/// Adapters that do not advertise `rgba8_unorm_renderable` are excluded.
pub fn select_adapter_index(
    adapters: &[AdapterInfoSummary],
    pref: AdapterPreference,
) -> Option<usize> {
    let mut best: Option<(usize, i32)> = None;
    for (idx, ad) in adapters.iter().enumerate() {
        if !ad.capabilities.rgba8_unorm_renderable {
            continue;
        }
        let type_score = match (pref, ad.device_type) {
            (
                AdapterPreference::Auto | AdapterPreference::LowPower,
                GpuDeviceType::IntegratedGpu,
            )
            | (AdapterPreference::HighPerformance, GpuDeviceType::DiscreteGpu)
            | (AdapterPreference::SoftwareFallback, GpuDeviceType::Cpu) => 400,
            (AdapterPreference::Auto, GpuDeviceType::DiscreteGpu)
            | (AdapterPreference::HighPerformance, GpuDeviceType::IntegratedGpu) => 300,
            (AdapterPreference::LowPower, GpuDeviceType::Cpu) => 250,
            (
                AdapterPreference::Auto
                | AdapterPreference::HighPerformance
                | AdapterPreference::LowPower,
                GpuDeviceType::VirtualGpu,
            ) => 200,
            (
                AdapterPreference::Auto
                | AdapterPreference::HighPerformance
                | AdapterPreference::LowPower,
                GpuDeviceType::Other,
            ) => 100,
            (AdapterPreference::Auto | AdapterPreference::HighPerformance, GpuDeviceType::Cpu)
            | (AdapterPreference::LowPower, GpuDeviceType::DiscreteGpu) => 50,
            (AdapterPreference::SoftwareFallback, _) => continue,
        };
        let backend_score = match ad.backend {
            GpuBackendKind::Dx12 | GpuBackendKind::Metal => 20,
            GpuBackendKind::Vulkan => 15,
            GpuBackendKind::BrowserWebGpu => 10,
            GpuBackendKind::Gl => 5,
            GpuBackendKind::Noop => -100,
        };
        let total = type_score + backend_score;
        if best.is_none_or(|(_, s)| total > s) {
            best = Some((idx, total));
        }
    }
    best.map(|(i, _)| i)
}

/// Discovers all adapters available for `backends` on the current host.
pub fn enumerate_adapters(backends: BackendPreference) -> Vec<AdapterInfoSummary> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapters = block_on(instance.enumerate_adapters(backends.to_wgpu()));
    adapters.iter().map(AdapterInfoSummary::from_wgpu).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(
        name: &str,
        device_type: GpuDeviceType,
        backend: GpuBackendKind,
        renderable: bool,
    ) -> AdapterInfoSummary {
        AdapterInfoSummary {
            name: name.to_owned(),
            vendor: 0,
            device_id: 0,
            device_type,
            backend,
            driver: String::new(),
            driver_info: String::new(),
            capabilities: AdapterCapabilities {
                max_texture_dimension_2d: 8192,
                max_buffer_size: 256 * 1024 * 1024,
                max_bind_groups: 4,
                max_uniform_buffer_binding_size: 65536,
                max_storage_buffer_binding_size: 128 * 1024 * 1024,
                timestamp_queries: false,
                rgba8_unorm_renderable: renderable,
            },
        }
    }

    #[test]
    fn selection_respects_all_preferences_and_filters_unrenderable() {
        let list = [
            mk(
                "Discrete",
                GpuDeviceType::DiscreteGpu,
                GpuBackendKind::Dx12,
                true,
            ),
            mk(
                "Integrated-VK",
                GpuDeviceType::IntegratedGpu,
                GpuBackendKind::Vulkan,
                true,
            ),
            mk(
                "Integrated-DX12",
                GpuDeviceType::IntegratedGpu,
                GpuBackendKind::Dx12,
                true,
            ),
            mk("WARP", GpuDeviceType::Cpu, GpuBackendKind::Dx12, true),
            mk(
                "Broken-iGPU",
                GpuDeviceType::IntegratedGpu,
                GpuBackendKind::Metal,
                false,
            ),
        ];
        assert_eq!(
            select_adapter_index(&list, AdapterPreference::Auto),
            Some(2)
        );
        assert_eq!(
            select_adapter_index(&list, AdapterPreference::HighPerformance),
            Some(0)
        );
        assert_eq!(
            select_adapter_index(&list, AdapterPreference::LowPower),
            Some(2)
        );
        assert_eq!(
            select_adapter_index(&list, AdapterPreference::SoftwareFallback),
            Some(3)
        );

        let no_cpu = &list[..3];
        assert_eq!(
            select_adapter_index(no_cpu, AdapterPreference::SoftwareFallback),
            None
        );
        assert_eq!(select_adapter_index(&[], AdapterPreference::Auto), None);
    }

    #[test]
    fn low_power_prefers_cpu_over_discrete_when_no_igpu() {
        let list = [
            mk(
                "dGPU",
                GpuDeviceType::DiscreteGpu,
                GpuBackendKind::Dx12,
                true,
            ),
            mk("CPU", GpuDeviceType::Cpu, GpuBackendKind::Dx12, true),
        ];
        assert_eq!(
            select_adapter_index(&list, AdapterPreference::LowPower),
            Some(1)
        );
        assert_eq!(
            select_adapter_index(&list, AdapterPreference::Auto),
            Some(0)
        );
    }

    #[test]
    fn adapter_preference_cli_parsing() {
        assert_eq!(
            AdapterPreference::parse_name("auto"),
            Some(AdapterPreference::Auto)
        );
        assert_eq!(
            AdapterPreference::parse_name("high-power"),
            Some(AdapterPreference::HighPerformance)
        );
        assert_eq!(
            AdapterPreference::parse_name("low-power"),
            Some(AdapterPreference::LowPower)
        );
        assert_eq!(
            AdapterPreference::parse_name("software"),
            Some(AdapterPreference::SoftwareFallback)
        );
        assert_eq!(AdapterPreference::parse_name("unknown"), None);
    }
}

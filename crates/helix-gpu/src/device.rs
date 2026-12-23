//! Logical GPU device, queue lifecycle, error hooks, and device-loss recovery.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::adapter::{
    select_adapter_index, AdapterInfoSummary, AdapterPreference, BackendPreference,
};
use crate::diagnostics::GpuDiagnostics;
use crate::error::GpuError;
use crate::limits::GpuLimits;
use crate::sync::block_on;

/// Configuration controlling GPU context initialization.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct GpuContextConfig {
    /// Adapter selection preference.
    pub adapter_preference: AdapterPreference,
    /// Backend API filter.
    pub backend_preference: BackendPreference,
    /// Defensive GPU resource limits.
    pub limits: GpuLimits,
    /// Request `TIMESTAMP_QUERY` when advertised by the adapter.
    pub enable_timestamps: bool,
}

impl Default for GpuContextConfig {
    fn default() -> Self {
        Self {
            adapter_preference: AdapterPreference::Auto,
            backend_preference: BackendPreference::All,
            limits: GpuLimits::default(),
            enable_timestamps: true,
        }
    }
}

/// Active `wgpu` instance, adapter, logical device, queue, and health tracking.
pub struct GpuContext {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    adapter_info: AdapterInfoSummary,
    config: GpuContextConfig,
    device_lost: Arc<AtomicBool>,
    lost_reason: Arc<Mutex<Option<String>>>,
    last_error: Arc<Mutex<Option<String>>>,
    timestamp_period_ns: Option<f32>,
    diagnostics: GpuDiagnostics,
}

impl GpuContext {
    /// Discovers a suitable adapter, creates a logical device and queue, and attaches
    /// non-panicking error/device-loss handlers.
    ///
    /// # Errors
    /// Returns [`GpuError::NoSuitableAdapter`] or [`GpuError::DeviceRequestFailed`] if
    /// initialization fails.
    pub fn new(config: GpuContextConfig) -> Result<Self, GpuError> {
        let mut diagnostics = GpuDiagnostics::default();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let (adapter, adapter_info) = pick_adapter(&instance, config, None, &mut diagnostics)?;
        let (device, queue, device_lost, lost_reason, last_error, timestamp_period_ns) =
            create_device(&adapter, &adapter_info, config, &mut diagnostics)?;

        Ok(Self {
            instance,
            adapter,
            device,
            queue,
            adapter_info,
            config,
            device_lost,
            lost_reason,
            last_error,
            timestamp_period_ns,
            diagnostics,
        })
    }

    /// Initializes a GPU context from an existing `instance`, filtering adapters to those
    /// supporting presentation onto `surface`.
    ///
    /// # Errors
    /// Returns [`GpuError::NoSuitableAdapter`] or [`GpuError::DeviceRequestFailed`] if no
    /// surface-compatible adapter can initialize a logical device.
    pub fn from_instance_for_surface(
        instance: wgpu::Instance,
        config: GpuContextConfig,
        surface: &wgpu::Surface<'_>,
    ) -> Result<Self, GpuError> {
        let mut diagnostics = GpuDiagnostics::default();
        let (adapter, adapter_info) =
            pick_adapter(&instance, config, Some(surface), &mut diagnostics)?;
        let (device, queue, device_lost, lost_reason, last_error, timestamp_period_ns) =
            create_device(&adapter, &adapter_info, config, &mut diagnostics)?;

        Ok(Self {
            instance,
            adapter,
            device,
            queue,
            adapter_info,
            config,
            device_lost,
            lost_reason,
            last_error,
            timestamp_period_ns,
            diagnostics,
        })
    }

    /// Returns a reference to the underlying `wgpu::Instance`.
    pub fn instance(&self) -> &wgpu::Instance {
        &self.instance
    }

    /// Returns a reference to the active `wgpu::Adapter`.
    pub fn adapter(&self) -> &wgpu::Adapter {
        &self.adapter
    }

    /// Returns a reference to the logical `wgpu::Device`.
    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    /// Returns a reference to the command `wgpu::Queue`.
    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    /// Returns metadata and capabilities for the selected adapter.
    pub fn adapter_info(&self) -> &AdapterInfoSummary {
        &self.adapter_info
    }

    /// Returns the configuration used to create this context.
    pub const fn config(&self) -> GpuContextConfig {
        self.config
    }

    /// Returns effective `GpuLimits` clamped to the active device's max texture dimension.
    pub fn effective_limits(&self) -> GpuLimits {
        self.config
            .limits
            .clamped_to_device(self.adapter_info.capabilities.max_texture_dimension_2d)
    }

    /// Returns timestamp tick period in nanoseconds if `TIMESTAMP_QUERY` is enabled.
    pub const fn timestamp_period_ns(&self) -> Option<f32> {
        self.timestamp_period_ns
    }

    /// Returns `true` if the device-lost callback has fired.
    pub fn is_device_lost(&self) -> bool {
        self.device_lost.load(Ordering::Acquire)
    }

    /// Returns the recorded device-loss message, if any.
    pub fn lost_reason(&self) -> Option<String> {
        self.lost_reason.lock().ok().and_then(|g| g.clone())
    }

    /// Takes the most recent uncaptured GPU error message, if any.
    pub fn take_last_error(&self) -> Option<String> {
        self.last_error.lock().ok().and_then(|mut g| g.take())
    }

    /// Returns collected GPU initialization/runtime diagnostics.
    pub fn diagnostics(&self) -> &GpuDiagnostics {
        &self.diagnostics
    }

    /// Mutable access to diagnostics collector.
    pub fn diagnostics_mut(&mut self) -> &mut GpuDiagnostics {
        &mut self.diagnostics
    }

    /// Re-creates the adapter, logical device, and queue after a device-loss event.
    ///
    /// # Errors
    /// Returns [`GpuError`] if no suitable adapter can be re-acquired or device creation fails.
    pub fn recover(&mut self) -> Result<(), GpuError> {
        self.recover_for_surface(None)
    }

    /// Re-creates the adapter, logical device, and queue, optionally requiring compatibility
    /// with `surface`.
    ///
    /// # Errors
    /// Returns [`GpuError`] if no suitable adapter can be re-acquired or device creation fails.
    pub fn recover_for_surface(
        &mut self,
        surface: Option<&wgpu::Surface<'_>>,
    ) -> Result<(), GpuError> {
        self.diagnostics
            .warn("gpu.recover", "attempting GPU device recovery");
        let (adapter, adapter_info) =
            pick_adapter(&self.instance, self.config, surface, &mut self.diagnostics)?;
        let (device, queue, device_lost, lost_reason, last_error, timestamp_period_ns) =
            create_device(&adapter, &adapter_info, self.config, &mut self.diagnostics)?;
        self.adapter = adapter;
        self.adapter_info = adapter_info;
        self.device = device;
        self.queue = queue;
        self.device_lost = device_lost;
        self.lost_reason = lost_reason;
        self.last_error = last_error;
        self.timestamp_period_ns = timestamp_period_ns;
        self.diagnostics
            .info("gpu.recover.ok", "GPU device recovery succeeded");
        Ok(())
    }
}

fn pick_adapter(
    instance: &wgpu::Instance,
    config: GpuContextConfig,
    surface: Option<&wgpu::Surface<'_>>,
    diagnostics: &mut GpuDiagnostics,
) -> Result<(wgpu::Adapter, AdapterInfoSummary), GpuError> {
    let raw_adapters: Vec<wgpu::Adapter> =
        block_on(instance.enumerate_adapters(config.backend_preference.to_wgpu()))
            .into_iter()
            .filter(|a| surface.is_none_or(|s| a.is_surface_supported(s)))
            .collect();
    if raw_adapters.is_empty() {
        return Err(GpuError::NoSuitableAdapter {
            preference: config.adapter_preference,
            detail: format!(
                "no GPU adapters discovered for backend {:?}{}",
                config.backend_preference,
                if surface.is_some() {
                    " supporting window surface"
                } else {
                    ""
                }
            ),
        });
    }
    let summaries: Vec<AdapterInfoSummary> = raw_adapters
        .iter()
        .map(AdapterInfoSummary::from_wgpu)
        .collect();
    let Some(idx) = select_adapter_index(&summaries, config.adapter_preference) else {
        return Err(GpuError::NoSuitableAdapter {
            preference: config.adapter_preference,
            detail: format!(
                "none of {} discovered adapter(s) matched preference and RGBA8 renderability",
                summaries.len()
            ),
        });
    };
    let chosen_summary = summaries[idx].clone();
    let chosen_adapter = raw_adapters
        .into_iter()
        .nth(idx)
        .expect("selected adapter index in bounds");
    diagnostics.info(
        "gpu.adapter.selected",
        format!(
            "selected '{}' ({:?}, {:?}, max_tex={})",
            chosen_summary.name,
            chosen_summary.device_type,
            chosen_summary.backend,
            chosen_summary.capabilities.max_texture_dimension_2d
        ),
    );
    Ok((chosen_adapter, chosen_summary))
}

type CreatedDevice = (
    wgpu::Device,
    wgpu::Queue,
    Arc<AtomicBool>,
    Arc<Mutex<Option<String>>>,
    Arc<Mutex<Option<String>>>,
    Option<f32>,
);

fn create_device(
    adapter: &wgpu::Adapter,
    summary: &AdapterInfoSummary,
    config: GpuContextConfig,
    diagnostics: &mut GpuDiagnostics,
) -> Result<CreatedDevice, GpuError> {
    let want_ts = config.enable_timestamps && summary.capabilities.timestamp_queries;
    let first_attempt = request_device_with_features(
        adapter,
        if want_ts {
            wgpu::Features::TIMESTAMP_QUERY
        } else {
            wgpu::Features::empty()
        },
    );
    let (device, queue, has_ts) = match first_attempt {
        Ok((d, q)) => (d, q, want_ts),
        Err(err) if want_ts => {
            diagnostics.warn(
                "gpu.timestamp.fallback",
                format!("retrying device creation without TIMESTAMP_QUERY: {err}"),
            );
            let (d, q) = request_device_with_features(adapter, wgpu::Features::empty())
                .map_err(|e| GpuError::DeviceRequestFailed(e.to_string()))?;
            (d, q, false)
        }
        Err(err) => return Err(GpuError::DeviceRequestFailed(err.to_string())),
    };

    let device_lost = Arc::new(AtomicBool::new(false));
    let lost_reason = Arc::new(Mutex::new(None));
    let last_error = Arc::new(Mutex::new(None));

    let lost_flag = Arc::clone(&device_lost);
    let lost_msg = Arc::clone(&lost_reason);
    device.set_device_lost_callback(move |reason, message| {
        lost_flag.store(true, Ordering::Release);
        if let Ok(mut guard) = lost_msg.lock() {
            *guard = Some(format!("{reason:?}: {message}"));
        }
    });

    let err_slot = Arc::clone(&last_error);
    device.on_uncaptured_error(Arc::new(move |err| {
        if let Ok(mut guard) = err_slot.lock() {
            *guard = Some(err.to_string());
        }
    }));

    let period = has_ts.then(|| queue.get_timestamp_period());
    Ok((device, queue, device_lost, lost_reason, last_error, period))
}

fn request_device_with_features(
    adapter: &wgpu::Adapter,
    required_features: wgpu::Features,
) -> Result<(wgpu::Device, wgpu::Queue), wgpu::RequestDeviceError> {
    let desc = wgpu::DeviceDescriptor {
        label: Some("helix-gpu-device"),
        required_features,
        required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
        memory_hints: wgpu::MemoryHints::MemoryUsage,
        default_queue: wgpu::QueueDescriptor {
            label: Some("helix-gpu-queue"),
        },
        experimental_features: wgpu::ExperimentalFeatures::disabled(),
        trace: wgpu::Trace::Off,
    };
    block_on(adapter.request_device(&desc))
}

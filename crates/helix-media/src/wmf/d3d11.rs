//! D3D11 video-capable device, `IMFDXGIDeviceManager`, and DXGI VRAM telemetry.

use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D10::ID3D10Multithread;
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
    D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIAdapter3, IDXGIDevice, DXGI_MEMORY_SEGMENT_GROUP_LOCAL,
    DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO,
};
use windows::Win32::Media::MediaFoundation::{IMFDXGIDeviceManager, MFCreateDXGIDeviceManager};
use windows_core::Interface;

use crate::error::MediaError;

/// GPU video memory usage snapshot from DXGI `QueryVideoMemoryInfo`.
#[derive(Clone, Copy, Debug, Default)]
pub struct DxgiMemoryUsage {
    /// Dedicated local VRAM used by this process (bytes).
    pub dedicated_bytes: u64,
    /// Shared system-memory GPU allocation used by this process (bytes).
    pub shared_bytes: u64,
}

/// Optional D3D11 + DXVA device manager enabling hardware-accelerated WMF MFT video decoding.
pub struct D3d11VideoContext {
    _device: ID3D11Device,
    _context: ID3D11DeviceContext,
    manager: IMFDXGIDeviceManager,
    adapter3: Option<IDXGIAdapter3>,
}

impl D3d11VideoContext {
    /// Attempts to initialize a hardware D3D11 video device and `IMFDXGIDeviceManager`.
    ///
    /// Returns `Err` cleanly if hardware video support is unavailable (e.g., restricted session).
    pub fn try_create() -> Result<Self, MediaError> {
        let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        // SAFETY: Valid output pointers; standard D3D11 hardware device creation.
        #[allow(unsafe_code)]
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                windows::Win32::Foundation::HMODULE::default(),
                flags,
                None,
                D3D11_SDK_VERSION,
                Some(&raw mut device),
                None,
                Some(&raw mut context),
            )
        }
        .map_err(|e| MediaError::Decoder(format!("D3D11CreateDevice failed: {e}")))?;

        let device =
            device.ok_or_else(|| MediaError::Decoder(String::from("null ID3D11Device")))?;
        let context =
            context.ok_or_else(|| MediaError::Decoder(String::from("null ID3D11DeviceContext")))?;

        // Enable multithread protection as required by IMFDXGIDeviceManager.
        if let Ok(mt) = device.cast::<ID3D10Multithread>() {
            // SAFETY: Valid COM interface queried from the owned ID3D11Device.
            #[allow(unsafe_code)]
            let _ = unsafe { mt.SetMultithreadProtected(true) };
        }

        let mut reset_token: u32 = 0;
        let mut manager: Option<IMFDXGIDeviceManager> = None;
        // SAFETY: Valid output pointers for reset token and COM interface.
        #[allow(unsafe_code)]
        unsafe { MFCreateDXGIDeviceManager(&raw mut reset_token, &raw mut manager) }
            .map_err(|e| MediaError::Decoder(format!("MFCreateDXGIDeviceManager failed: {e}")))?;
        let manager = manager
            .ok_or_else(|| MediaError::Decoder(String::from("null IMFDXGIDeviceManager")))?;

        // SAFETY: `device` is alive and multithread-protected; token matches creation above.
        #[allow(unsafe_code)]
        unsafe { manager.ResetDevice(&device, reset_token) }
            .map_err(|e| MediaError::Decoder(format!("ResetDevice failed: {e}")))?;

        let adapter3 = device.cast::<IDXGIDevice>().ok().and_then(|dxgi_dev| {
            // SAFETY: Querying parent adapter from owned IDXGIDevice.
            #[allow(unsafe_code)]
            unsafe { dxgi_dev.GetAdapter().ok() }.and_then(|a| a.cast::<IDXGIAdapter3>().ok())
        });

        Ok(Self {
            _device: device,
            _context: context,
            manager,
            adapter3,
        })
    }

    /// Borrowed `IMFDXGIDeviceManager` reference for `MF_SOURCE_READER_D3D_MANAGER`.
    pub fn manager(&self) -> &IMFDXGIDeviceManager {
        &self.manager
    }

    /// Queries process-local dedicated and shared GPU memory usage via DXGI 1.4.
    pub fn query_memory_usage(&self) -> DxgiMemoryUsage {
        let Some(ref adapter) = self.adapter3 else {
            return DxgiMemoryUsage::default();
        };
        let mut local = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        let mut non_local = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        // SAFETY: Valid stack output structs for DXGI memory query.
        #[allow(unsafe_code)]
        let ok_local = unsafe {
            adapter
                .QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &raw mut local)
                .is_ok()
        };
        // SAFETY: Valid stack output structs for DXGI memory query.
        #[allow(unsafe_code)]
        let ok_non_local = unsafe {
            adapter
                .QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL, &raw mut non_local)
                .is_ok()
        };
        DxgiMemoryUsage {
            dedicated_bytes: if ok_local { local.CurrentUsage } else { 0 },
            shared_bytes: if ok_non_local {
                non_local.CurrentUsage
            } else {
                0
            },
        }
    }
}

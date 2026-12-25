//! D3D11 video-capable device, multi-adapter DXGI LUID enumeration,
//! `IMFDXGIDeviceManager`, device-removed checks, and DXGI VRAM telemetry.

use windows::Win32::Foundation::LUID;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D10::ID3D10Multithread;
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
    D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter1, IDXGIAdapter3, IDXGIDevice, IDXGIFactory4,
    DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_MEMORY_SEGMENT_GROUP_LOCAL,
    DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO,
};
use windows::Win32::Media::MediaFoundation::{IMFDXGIDeviceManager, MFCreateDXGIDeviceManager};
use windows_core::Interface;

use crate::error::MediaError;

/// Thông tin định danh của một GPU adapter DXGI trên hệ thống.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DxgiAdapterInfo {
    /// Chỉ số adapter trả về bởi `EnumAdapters1`.
    pub index: u32,
    /// Tên adapter từ driver.
    pub description: String,
    /// Định danh duy nhất cục bộ (LUID) đóng gói thành `i64`.
    pub luid: i64,
    /// Dung lượng VRAM chuyên dụng (bytes).
    pub dedicated_vram_bytes: u64,
    /// True nếu đây là adapter phần mềm (WARP / Basic Render Driver).
    pub is_software: bool,
}

/// GPU video memory usage snapshot from DXGI `QueryVideoMemoryInfo`.
#[derive(Clone, Copy, Debug, Default)]
pub struct DxgiMemoryUsage {
    /// Dedicated local VRAM used by this process (bytes).
    pub dedicated_bytes: u64,
    /// Shared system-memory GPU allocation used by this process (bytes).
    pub shared_bytes: u64,
}

/// Đóng gói `LUID` của Windows thành `i64` để kiểm tra tương thích adapter qua IPC.
pub const fn luid_to_i64(luid: LUID) -> i64 {
    ((luid.HighPart as i64) << 32) | (luid.LowPart as u64 as i64)
}

/// Liệt kê toàn bộ DXGI adapter có sẵn trên máy (NVIDIA, Intel UHD, WARP...).
pub fn enumerate_dxgi_adapters() -> Vec<DxgiAdapterInfo> {
    let mut out = Vec::new();
    // SAFETY: Tạo IDXGIFactory4 chỉ đọc để liệt kê danh sách GPU adapter của hệ thống.
    #[allow(unsafe_code)]
    let Ok(factory): Result<IDXGIFactory4, _> = (unsafe { CreateDXGIFactory1() }) else {
        return out;
    };
    for idx in 0..16_u32 {
        // SAFETY: `EnumAdapters1` trả Err khi hết adapter; dừng vòng lặp sạch.
        #[allow(unsafe_code)]
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(idx) }) else {
            break;
        };
        // SAFETY: Lấy struct `DXGI_ADAPTER_DESC1` hợp lệ do driver điền.
        #[allow(unsafe_code)]
        if let Ok(desc) = unsafe { adapter.GetDesc1() } {
            let end = desc
                .Description
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(desc.Description.len());
            let name = String::from_utf16_lossy(&desc.Description[..end]);
            let is_sw = (desc.Flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32)) != 0;
            out.push(DxgiAdapterInfo {
                index: idx,
                description: name,
                luid: luid_to_i64(desc.AdapterLuid),
                dedicated_vram_bytes: desc.DedicatedVideoMemory as u64,
                is_software: is_sw,
            });
        }
    }
    out
}

/// Optional D3D11 + DXVA device manager enabling hardware-accelerated WMF MFT video decoding
/// and `DXGI SHARED_NTHANDLE` texture sharing.
pub struct D3d11VideoContext {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    manager: IMFDXGIDeviceManager,
    adapter3: Option<IDXGIAdapter3>,
    adapter_luid: i64,
    adapter_desc: String,
}

// SAFETY:
// 1. Invariant: `try_create_for_luid` luôn bật `ID3D10Multithread::SetMultithreadProtected(true)`
//    trên `ID3D11Device` và tất cả luồng worker đều dùng COM MTA (`COINIT_MULTITHREADED`).
// 2. Ownership: `D3d11VideoContext` chỉ chia sẻ qua `Arc<D3d11VideoContext>` (reference count atomic).
// 3. Lifetime: mọi COM pointer hợp lệ suốt thời gian sống của `Arc`.
// 4. Thread safety: `IMFDXGIDeviceManager` được Microsoft tài liệu hóa là free-threaded/MTA,
//    `ID3D11Device` thread-safe và `ID3D11DeviceContext` đã bật multithread protection.
// 5. Pointer validity: không phơi bày con trỏ thô ra ngoài module.
// 6. Không thể dùng safe Rust vì crate `windows` không auto-impl `Send`/`Sync` cho COM interface.
#[allow(unsafe_code)]
unsafe impl Send for D3d11VideoContext {}
#[allow(unsafe_code)]
unsafe impl Sync for D3d11VideoContext {}

impl D3d11VideoContext {
    /// Tạo hardware D3D11 video device trên adapter mặc định.
    pub fn try_create() -> Result<Self, MediaError> {
        Self::try_create_for_luid(None)
    }

    /// Tạo hardware D3D11 video device trên đúng adapter có `target_luid` (nếu truyền vào),
    /// nhằm bảo đảm producer và consumer chia sẻ chung một GPU adapter vật lý.
    pub fn try_create_for_luid(target_luid: Option<i64>) -> Result<Self, MediaError> {
        let mut chosen_adapter: Option<IDXGIAdapter1> = None;
        let mut adapter_luid = 0_i64;
        let mut adapter_desc = String::from("default");

        if let Some(wanted) = target_luid {
            // SAFETY: Tạo IDXGIFactory4 tìm đúng adapter khớp LUID.
            #[allow(unsafe_code)]
            let factory: IDXGIFactory4 = unsafe { CreateDXGIFactory1() }
                .map_err(|e| MediaError::Decoder(format!("CreateDXGIFactory1: {e}")))?;
            for idx in 0..16_u32 {
                // SAFETY: Dừng khi hết adapter.
                #[allow(unsafe_code)]
                let Ok(cand) = (unsafe { factory.EnumAdapters1(idx) }) else {
                    break;
                };
                // SAFETY: Đọc descriptor để so LUID.
                #[allow(unsafe_code)]
                if let Ok(desc) = unsafe { cand.GetDesc1() } {
                    let cand_luid = luid_to_i64(desc.AdapterLuid);
                    if cand_luid == wanted {
                        let end = desc
                            .Description
                            .iter()
                            .position(|&c| c == 0)
                            .unwrap_or(desc.Description.len());
                        adapter_desc = String::from_utf16_lossy(&desc.Description[..end]);
                        adapter_luid = cand_luid;
                        chosen_adapter = Some(cand);
                        break;
                    }
                }
            }
            if chosen_adapter.is_none() {
                return Err(MediaError::Decoder(format!(
                    "requested DXGI adapter LUID 0x{wanted:x} not found"
                )));
            }
        }

        let driver_type = if chosen_adapter.is_some() {
            windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN
        } else {
            D3D_DRIVER_TYPE_HARDWARE
        };
        let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;

        let adapter_base: Option<windows::Win32::Graphics::Dxgi::IDXGIAdapter> =
            chosen_adapter.as_ref().and_then(|a| a.cast().ok());

        // SAFETY: Valid output pointers; standard D3D11 hardware device creation.
        #[allow(unsafe_code)]
        unsafe {
            D3D11CreateDevice(
                adapter_base.as_ref(),
                driver_type,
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
            unsafe { dxgi_dev.GetAdapter().ok() }.and_then(|a| {
                if target_luid.is_none() {
                    if let Ok(a1) = a.cast::<IDXGIAdapter1>() {
                        // SAFETY: Đọc descriptor thực tế của adapter mặc định.
                        #[allow(unsafe_code)]
                        if let Ok(desc) = unsafe { a1.GetDesc1() } {
                            adapter_luid = luid_to_i64(desc.AdapterLuid);
                            let end = desc
                                .Description
                                .iter()
                                .position(|&c| c == 0)
                                .unwrap_or(desc.Description.len());
                            adapter_desc = String::from_utf16_lossy(&desc.Description[..end]);
                        }
                    }
                }
                a.cast::<IDXGIAdapter3>().ok()
            })
        });

        Ok(Self {
            device,
            context,
            manager,
            adapter3,
            adapter_luid,
            adapter_desc,
        })
    }

    /// Tiếp nhận quyền sở hữu của một `ID3D11Device*` đã được `AddRef` sẵn
    /// (ví dụ từ `surfman::wgl::Device::native_device()`), tránh rò rỉ COM reference count.
    pub fn from_owned_raw_device_ptr(raw_device_ptr: usize) -> Result<Self, MediaError> {
        if raw_device_ptr == 0 {
            return Err(MediaError::Decoder(String::from(
                "from_owned_raw_device_ptr received null ID3D11Device",
            )));
        }
        // SAFETY: Caller chuyển quyền sở hữu 1 strong COM ref do `native_device()` đã `AddRef`.
        #[allow(unsafe_code)]
        let device: ID3D11Device =
            unsafe { ID3D11Device::from_raw(raw_device_ptr as *mut std::ffi::c_void) };
        let res = Self::from_raw_device_ptr(device.as_raw() as usize);
        drop(device);
        res
    }

    /// Bọc một `ID3D11Device*` đã tồn tại (tăng thêm 1 strong COM ref).
    ///
    /// Tự động tăng COM reference count (`from_raw_borrowed`), bật `SetMultithreadProtected(true)`,
    /// truy vấn `adapter_luid`/`adapter_desc` và tạo `IMFDXGIDeviceManager` tương ứng.
    ///
    /// # Safety Contract
    /// Con trỏ `raw_device_ptr` phải trỏ tới một đối tượng COM `ID3D11Device` hợp lệ còn sống trong
    /// suốt lời gọi này.
    pub fn from_raw_device_ptr(raw_device_ptr: usize) -> Result<Self, MediaError> {
        if raw_device_ptr == 0 {
            return Err(MediaError::Decoder(String::from(
                "from_raw_device_ptr received null ID3D11Device",
            )));
        }
        // SAFETY:
        // 1. Invariant: `raw_device_ptr` là con trỏ `ID3D11Device*` hợp lệ do `surfman::wgl::Device` giữ.
        // 2. Ownership: `Interface::from_raw_borrowed` chỉ mượn; `.clone()` tăng `AddRef` sở hữu độc lập.
        // 3. Lifetime: bản clone sống trọn vẹn cùng `D3d11VideoContext`.
        // 4. Thread safety: ngay sau đó gọi `SetMultithreadProtected(true)`.
        // 5. Pointer validity: đã kiểm tra khác 0 ở trên.
        // 6. Không thể dùng safe Rust vì `surfman::wgl::NativeDevice` phơi bày raw COM pointer.
        #[allow(unsafe_code)]
        let device: ID3D11Device = unsafe {
            let raw_ptr = raw_device_ptr as *mut std::ffi::c_void;
            let borrowed = ID3D11Device::from_raw_borrowed(&raw_ptr)
                .ok_or_else(|| MediaError::Decoder(String::from("invalid ID3D11Device ptr")))?;
            borrowed.clone()
        };

        // SAFETY: `device` là COM interface hợp lệ vừa tăng refcount.
        #[allow(unsafe_code)]
        let context = unsafe { device.GetImmediateContext() }
            .map_err(|e| MediaError::Decoder(format!("GetImmediateContext failed: {e}")))?;

        if let Ok(mt) = device.cast::<ID3D10Multithread>() {
            // SAFETY: Bật bảo vệ đa luồng cho immediate context.
            #[allow(unsafe_code)]
            let _ = unsafe { mt.SetMultithreadProtected(true) };
        }

        let mut reset_token: u32 = 0;
        let mut manager: Option<IMFDXGIDeviceManager> = None;
        // SAFETY: Con trỏ đầu ra hợp lệ cho `MFCreateDXGIDeviceManager`.
        #[allow(unsafe_code)]
        unsafe { MFCreateDXGIDeviceManager(&raw mut reset_token, &raw mut manager) }
            .map_err(|e| MediaError::Decoder(format!("MFCreateDXGIDeviceManager failed: {e}")))?;
        let manager = manager
            .ok_or_else(|| MediaError::Decoder(String::from("null IMFDXGIDeviceManager")))?;
        // SAFETY: `device` sống và đã bật multithread protection.
        #[allow(unsafe_code)]
        unsafe { manager.ResetDevice(&device, reset_token) }
            .map_err(|e| MediaError::Decoder(format!("ResetDevice failed: {e}")))?;

        let mut adapter_luid = 0_i64;
        let mut adapter_desc = String::from("surfman-wgl");
        let adapter3 = device.cast::<IDXGIDevice>().ok().and_then(|dxgi_dev| {
            // SAFETY: Truy vấn adapter cha từ `IDXGIDevice` hợp lệ.
            #[allow(unsafe_code)]
            unsafe { dxgi_dev.GetAdapter().ok() }.and_then(|a| {
                if let Ok(a1) = a.cast::<IDXGIAdapter1>() {
                    // SAFETY: Đọc `DXGI_ADAPTER_DESC1` để lấy LUID thực tế của `surfman`.
                    #[allow(unsafe_code)]
                    if let Ok(desc) = unsafe { a1.GetDesc1() } {
                        adapter_luid = luid_to_i64(desc.AdapterLuid);
                        let end = desc
                            .Description
                            .iter()
                            .position(|&c| c == 0)
                            .unwrap_or(desc.Description.len());
                        adapter_desc = String::from_utf16_lossy(&desc.Description[..end]);
                    }
                }
                a.cast::<IDXGIAdapter3>().ok()
            })
        });

        Ok(Self {
            device,
            context,
            manager,
            adapter3,
            adapter_luid,
            adapter_desc,
        })
    }

    /// Kiểm tra và tái tạo `D3d11VideoContext` nếu thiết bị bị removed/reset.
    pub fn recreate_if_removed(&mut self) -> Result<bool, MediaError> {
        if self.check_device_removed().is_ok() {
            return Ok(false);
        }
        let target = if self.adapter_luid != 0 {
            Some(self.adapter_luid)
        } else {
            None
        };
        let fresh = Self::try_create_for_luid(target)?;
        *self = fresh;
        Ok(true)
    }

    /// Borrowed `ID3D11Device` reference.
    pub fn device(&self) -> &ID3D11Device {
        &self.device
    }

    /// Borrowed `ID3D11DeviceContext` reference.
    pub fn context(&self) -> &ID3D11DeviceContext {
        &self.context
    }

    /// Borrowed `IMFDXGIDeviceManager` reference for `MF_SOURCE_READER_D3D_MANAGER`.
    pub fn manager(&self) -> &IMFDXGIDeviceManager {
        &self.manager
    }

    /// LUID của adapter DXGI gắn với device này.
    pub const fn adapter_luid(&self) -> i64 {
        self.adapter_luid
    }

    /// Tên GPU adapter gắn với device này.
    pub fn adapter_description(&self) -> &str {
        &self.adapter_desc
    }

    /// Kiểm tra xem GPU device còn hoạt động hay đã bị reset/remove (`DXGI_ERROR_DEVICE_REMOVED`).
    pub fn check_device_removed(&self) -> Result<(), MediaError> {
        // SAFETY: `self.device` hợp lệ và thuộc sở hữu của `self`.
        #[allow(unsafe_code)]
        match unsafe { self.device.GetDeviceRemovedReason() } {
            Ok(()) => Ok(()),
            Err(e) => Err(MediaError::Decoder(format!(
                "D3D11 device removed/reset: {e}"
            ))),
        }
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

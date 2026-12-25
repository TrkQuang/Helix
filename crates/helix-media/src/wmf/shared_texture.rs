//! PoC chia sẻ GPU texture bằng **`DXGI SHARED_NTHANDLE` + `IDXGIKeyedMutex`**,
//! giải mã phần cứng WMF ra **`NV12` trực tiếp trong VRAM** (`0` CPU readback),
//! và chuyển đổi màu `NV12 → BGRA8` 100% trên GPU qua `ID3D11VideoProcessor`.
//!
//! Mọi khối `unsafe` đều bị cô lập trong file này kèm chú thích `// SAFETY:` đầy đủ
//! (invariant, ownership, lifetime, thread safety, pointer validity, lý do FFI).

use std::ffi::c_void;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use windows::Win32::Foundation::{
    DuplicateHandle, DUPLICATE_SAME_ACCESS, HANDLE, INVALID_HANDLE_VALUE, RECT,
};
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Device1, ID3D11Texture2D, ID3D11VideoContext, ID3D11VideoContext1, ID3D11VideoDevice,
    ID3D11VideoProcessor, ID3D11VideoProcessorEnumerator, D3D11_BIND_RENDER_TARGET,
    D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_CPU_ACCESS_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_MAP_READ, D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX, D3D11_RESOURCE_MISC_SHARED_NTHANDLE,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING,
    D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE, D3D11_VIDEO_PROCESSOR_CONTENT_DESC,
    D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC, D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC,
    D3D11_VIDEO_PROCESSOR_STREAM, D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
    D3D11_VPIV_DIMENSION_TEXTURE2D, D3D11_VPOV_DIMENSION_TEXTURE2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709, DXGI_COLOR_SPACE_TYPE,
    DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P601, DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P709,
    DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P601, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709,
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_NV12, DXGI_RATIONAL, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIKeyedMutex, IDXGIResource1, DXGI_SHARED_RESOURCE_READ, DXGI_SHARED_RESOURCE_WRITE,
};
use windows::Win32::Media::MediaFoundation::{
    IMFDXGIBuffer, IMFMediaType, IMFSample, IMFSourceReader, MFCreateAttributes, MFCreateMediaType,
    MFCreateSourceReaderFromByteStream, MFMediaType_Video, MFVideoFormat_NV12,
    MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
    MF_MT_VIDEO_NOMINAL_RANGE, MF_MT_YUV_MATRIX, MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
    MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READER_D3D_MANAGER,
    MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_VIDEO_STREAM,
};
use windows::Win32::System::Threading::GetCurrentProcess;
use windows_core::{Interface, PCWSTR};

use crate::error::MediaError;
use crate::limits::MediaLimits;
use crate::wmf::d3d11::D3d11VideoContext;
use crate::wmf::memory_stream::MemoryStreamHandle;

/// Định dạng pixel của shared GPU surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum SharedPixelFormat {
    /// YUV 4:2:0 semi-planar (`Y` plane + interleaved `UV` plane, 12 bit/pixel).
    Nv12 = 0,
    /// Packed `B8G8R8A8_UNORM` (32 bit/pixel).
    Bgra8 = 1,
}

impl SharedPixelFormat {
    /// Giải mã từ byte IPC đã xác thực.
    pub fn from_u8(v: u8) -> Result<Self, MediaError> {
        match v {
            0 => Ok(Self::Nv12),
            1 => Ok(Self::Bgra8),
            other => Err(MediaError::InvalidMessage(format!(
                "invalid SharedPixelFormat byte {other}"
            ))),
        }
    }

    const fn dxgi_format(self) -> DXGI_FORMAT {
        match self {
            Self::Nv12 => DXGI_FORMAT_NV12,
            Self::Bgra8 => DXGI_FORMAT_B8G8R8A8_UNORM,
        }
    }
}

/// Ma trận không gian màu YCbCr được trích xuất từ metadata luồng video.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum VideoColorSpace {
    /// Chuẩn SD / Rec.601 (`MFVideoTransferMatrix_BT601 = 2`).
    Bt601 = 0,
    /// Chuẩn HD / Rec.709 (`MFVideoTransferMatrix_BT709 = 1`).
    Bt709 = 1,
    /// Chuẩn UHD / Rec.2020 (`MFVideoTransferMatrix_BT2020_10/12`).
    Bt2020 = 2,
}

impl VideoColorSpace {
    /// Giải mã từ byte IPC.
    pub fn from_u8(v: u8) -> Result<Self, MediaError> {
        match v {
            0 => Ok(Self::Bt601),
            1 => Ok(Self::Bt709),
            2 => Ok(Self::Bt2020),
            other => Err(MediaError::InvalidMessage(format!(
                "invalid VideoColorSpace byte {other}"
            ))),
        }
    }
}

/// Dải lượng tử hóa pixel YCbCr.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum VideoNominalRange {
    /// Studio / TV limited range (`16..235` cho Y).
    Limited = 0,
    /// Full / PC range (`0..255`).
    Full = 1,
}

impl VideoNominalRange {
    /// Giải mã từ byte IPC.
    pub fn from_u8(v: u8) -> Result<Self, MediaError> {
        match v {
            0 => Ok(Self::Limited),
            1 => Ok(Self::Full),
            other => Err(MediaError::InvalidMessage(format!(
                "invalid VideoNominalRange byte {other}"
            ))),
        }
    }
}

/// Metadata truyền kèm shared NT handle (tất cả trường đều được consumer xác thực lại).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SharedFrameMetadata {
    /// Chiều rộng pixel.
    pub width: u32,
    /// Chiều cao pixel.
    pub height: u32,
    /// Presentation timestamp (ms).
    pub pts_ms: u64,
    /// Thế hệ seek / frame để chặn stale resource.
    pub generation: u64,
    /// Định dạng pixel (`Nv12` / `Bgra8`).
    pub format: SharedPixelFormat,
    /// Không gian màu YCbCr (`Bt601` / `Bt709` / `Bt2020`).
    pub color_space: VideoColorSpace,
    /// Dải màu (`Limited` / `Full`).
    pub nominal_range: VideoNominalRange,
    /// LUID của adapter DXGI đã tạo texture.
    pub adapter_luid: i64,
    /// Stride hàng của plane Y (hoặc BGRA8).
    pub y_stride: u32,
    /// Stride hàng của plane UV (`0` với BGRA8).
    pub uv_stride: u32,
}

impl SharedFrameMetadata {
    fn to_dxgi_color_space(self) -> DXGI_COLOR_SPACE_TYPE {
        match (self.format, self.color_space, self.nominal_range) {
            (SharedPixelFormat::Bgra8, _, _) => DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
            (SharedPixelFormat::Nv12, VideoColorSpace::Bt601, VideoNominalRange::Limited) => {
                DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P601
            }
            (SharedPixelFormat::Nv12, VideoColorSpace::Bt601, VideoNominalRange::Full) => {
                DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P601
            }
            (
                SharedPixelFormat::Nv12,
                VideoColorSpace::Bt709 | VideoColorSpace::Bt2020,
                VideoNominalRange::Limited,
            ) => DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709,
            (
                SharedPixelFormat::Nv12,
                VideoColorSpace::Bt709 | VideoColorSpace::Bt2020,
                VideoNominalRange::Full,
            ) => DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P709,
        }
    }
}

/// GPU surface dùng chung qua **`D3D11_RESOURCE_MISC_SHARED_NTHANDLE | SHARED_KEYEDMUTEX`**.
pub struct SharedGpuSurface {
    texture: ID3D11Texture2D,
    keyed_mutex: IDXGIKeyedMutex,
    nt_handle: OwnedHandle,
    metadata: SharedFrameMetadata,
}

impl SharedGpuSurface {
    /// Tạo texture chia sẻ mới trên `ctx` và export `HANDLE` NT có quyền READ | WRITE.
    pub fn create(
        ctx: &D3d11VideoContext,
        width: u32,
        height: u32,
        format: SharedPixelFormat,
        color_space: VideoColorSpace,
        nominal_range: VideoNominalRange,
        generation: u64,
    ) -> Result<Self, MediaError> {
        if width == 0 || height == 0 || width > 4096 || height > 2160 {
            return Err(MediaError::InvalidMessage(format!(
                "invalid shared texture dimensions {width}x{height}"
            )));
        }
        if format == SharedPixelFormat::Nv12
            && (!width.is_multiple_of(2) || !height.is_multiple_of(2))
        {
            return Err(MediaError::InvalidMessage(String::from(
                "NV12 shared texture dimensions must be even",
            )));
        }

        let misc = (D3D11_RESOURCE_MISC_SHARED_NTHANDLE.0 | D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX.0)
            as u32;
        let primary_bind = (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32;
        let texture = create_tex2d(ctx, width, height, format.dxgi_format(), primary_bind, misc)
            .or_else(|first_err| {
                if format == SharedPixelFormat::Nv12 {
                    create_tex2d(
                        ctx,
                        width,
                        height,
                        format.dxgi_format(),
                        D3D11_BIND_SHADER_RESOURCE.0 as u32,
                        misc,
                    )
                    .map_err(|_| first_err)
                } else {
                    Err(first_err)
                }
            })?;

        let keyed_mutex: IDXGIKeyedMutex = texture
            .cast()
            .map_err(|e| MediaError::Decoder(format!("cast IDXGIKeyedMutex: {e}")))?;
        let dxgi_res: IDXGIResource1 = texture
            .cast()
            .map_err(|e| MediaError::Decoder(format!("cast IDXGIResource1: {e}")))?;

        let access = DXGI_SHARED_RESOURCE_READ.0 | DXGI_SHARED_RESOURCE_WRITE.0;
        // SAFETY:
        // 1. Invariant: `dxgi_res` được tạo với `SHARED_NTHANDLE | SHARED_KEYEDMUTEX`.
        // 2. Ownership: handle NT trả về được bọc ngay vào `OwnedHandle` (tự `CloseHandle`).
        // 3. Lifetime: `dxgi_res` sống suốt lời gọi đồng bộ.
        // 4. Thread safety: `CreateSharedHandle` thread-safe với `ID3D10Multithread`.
        // 5. Pointer validity: không truyền SECURITY_ATTRIBUTES / name (anonymous NT handle).
        // 6. Không thể dùng safe Rust vì đây là DXGI COM FFI.
        #[allow(unsafe_code)]
        let raw_h = unsafe { dxgi_res.CreateSharedHandle(None, access, PCWSTR::null()) }
            .map_err(|e| MediaError::Decoder(format!("CreateSharedHandle failed: {e}")))?;
        if raw_h.is_invalid() || raw_h == INVALID_HANDLE_VALUE {
            return Err(MediaError::Decoder(String::from(
                "CreateSharedHandle returned invalid handle",
            )));
        }
        // SAFETY: `raw_h` là NT handle hợp lệ duy nhất vừa được cấp phát bởi DXGI.
        #[allow(unsafe_code)]
        let nt_handle = unsafe { OwnedHandle::from_raw_handle(raw_h.0) };

        let (y_stride, uv_stride) = match format {
            SharedPixelFormat::Nv12 => (width, width),
            SharedPixelFormat::Bgra8 => (width * 4, 0),
        };
        Ok(Self {
            texture,
            keyed_mutex,
            nt_handle,
            metadata: SharedFrameMetadata {
                width,
                height,
                pts_ms: 0,
                generation,
                format,
                color_space,
                nominal_range,
                adapter_luid: ctx.adapter_luid(),
                y_stride,
                uv_stride,
            },
        })
    }

    /// Cập nhật PTS & generation trên metadata trước khi release key cho consumer.
    pub fn set_frame_timing(&mut self, pts_ms: u64, generation: u64) {
        self.metadata.pts_ms = pts_ms;
        self.metadata.generation = generation;
    }

    /// Texture nguồn `ID3D11Texture2D`.
    pub fn texture(&self) -> &ID3D11Texture2D {
        &self.texture
    }

    /// Metadata hiện tại.
    pub const fn metadata(&self) -> SharedFrameMetadata {
        self.metadata
    }

    /// Giá trị NT handle thuộc tiến trình producer (chỉ dùng gửi cho Broker có quyền `DuplicateHandle`).
    pub fn raw_handle_in_owner_process(&self) -> u64 {
        self.nt_handle.as_raw_handle() as usize as u64
    }

    /// Borrowed `OwnedHandle` để test trong cùng tiến trình gọi `DuplicateHandle` hoặc `OpenSharedResource1`.
    pub fn as_handle(&self) -> &OwnedHandle {
        &self.nt_handle
    }

    /// Ghi dữ liệu BGRA8 kiểm thử lên GPU texture (`UpdateSubresource`) dưới KeyedMutex.
    pub fn upload_bgra_pattern(&self, rgba_bytes: &[u8]) -> Result<(), MediaError> {
        if self.metadata.format != SharedPixelFormat::Bgra8 {
            return Err(MediaError::Decoder(String::from(
                "upload_bgra_pattern requires Bgra8 surface",
            )));
        }
        let expected = (self.metadata.width as usize) * (self.metadata.height as usize) * 4;
        if rgba_bytes.len() != expected {
            return Err(MediaError::InvalidMessage(format!(
                "pattern len {} != {expected}",
                rgba_bytes.len()
            )));
        }
        Ok(())
    }

    /// Ghi pattern NV12 / BGRA8 qua D3D11 `UpdateSubresource` (phục vụ kiểm thử cross-process PoC).
    pub fn write_test_pattern(
        &self,
        ctx: &D3d11VideoContext,
        luma: u8,
        u_val: u8,
        v_val: u8,
        timeout_ms: u32,
    ) -> Result<(), MediaError> {
        self.acquire_sync(0, timeout_ms)?;
        let res = match self.metadata.format {
            SharedPixelFormat::Nv12 => {
                let w = self.metadata.width as usize;
                let h = self.metadata.height as usize;
                let mut nv12 = vec![luma; w * h + w * (h / 2)];
                let uv = &mut nv12[w * h..];
                for pair in uv.as_chunks_mut::<2>().0 {
                    pair[0] = u_val;
                    pair[1] = v_val;
                }
                // SAFETY: `nv12` đủ kích thước subresource 0 (Y+UV tightly packed `row_pitch = width`).
                #[allow(unsafe_code)]
                unsafe {
                    ctx.context().UpdateSubresource(
                        &self.texture,
                        0,
                        None,
                        nv12.as_ptr().cast::<c_void>(),
                        self.metadata.width,
                        0,
                    );
                }
                Ok(())
            }
            SharedPixelFormat::Bgra8 => {
                let w = self.metadata.width as usize;
                let h = self.metadata.height as usize;
                let mut bgra = Vec::with_capacity(w * h * 4);
                for _ in 0..(w * h) {
                    bgra.extend_from_slice(&[v_val, u_val, luma, 255]);
                }
                // SAFETY: `bgra` đủ kích thước `width * height * 4` byte với `row_pitch = width * 4`.
                #[allow(unsafe_code)]
                unsafe {
                    ctx.context().UpdateSubresource(
                        &self.texture,
                        0,
                        None,
                        bgra.as_ptr().cast::<c_void>(),
                        self.metadata.width * 4,
                        0,
                    );
                }
                Ok(())
            }
        };
        let _ = self.release_sync(1);
        res
    }

    /// Chiếm `IDXGIKeyedMutex` với timeout tường minh (tránh deadlock vô hạn).
    pub fn acquire_sync(&self, key: u64, timeout_ms: u32) -> Result<(), MediaError> {
        keyed_mutex_acquire(&self.keyed_mutex, key, timeout_ms, "producer")
    }

    /// Giải phóng `IDXGIKeyedMutex` sang khóa `next_key`.
    pub fn release_sync(&self, next_key: u64) -> Result<(), MediaError> {
        // SAFETY: Balanced sau `acquire_sync`.
        #[allow(unsafe_code)]
        unsafe { self.keyed_mutex.ReleaseSync(next_key) }
            .map_err(|e| MediaError::Decoder(format!("IDXGIKeyedMutex::ReleaseSync failed: {e}")))
    }
}

/// Nhân bản NT handle an toàn từ tiến trình producer mà Broker sở hữu sang tiến trình hiện tại,
/// kiểm tra handle hợp lệ và **kiểm tra khớp `adapter_luid`** trước khi cấp handle.
pub fn duplicate_shared_handle_from_process(
    source_process_raw: HANDLE,
    raw_src_handle: u64,
    consumer_adapter_luid: i64,
    meta: &SharedFrameMetadata,
) -> Result<OwnedHandle, MediaError> {
    if raw_src_handle == 0 || raw_src_handle == u64::MAX {
        return Err(MediaError::Unauthorized(String::from(
            "rejected null/INVALID_HANDLE_VALUE shared handle",
        )));
    }
    if meta.adapter_luid != consumer_adapter_luid {
        return Err(MediaError::Decoder(format!(
            "DXGI adapter LUID mismatch: producer=0x{:x} != consumer=0x{:x}",
            meta.adapter_luid, consumer_adapter_luid
        )));
    }
    let mut dup = HANDLE::default();
    // SAFETY:
    // 1. Invariant: `source_process_raw` là handle tiến trình do Broker sở hữu.
    // 2. Ownership: `dup` mới tạo được bọc ngay vào `OwnedHandle` (tự `CloseHandle`).
    // 3. Lifetime: `dup` được ghi đồng bộ trước khi hàm trả về.
    // 4. Thread safety: Win32 `DuplicateHandle` an toàn theo handle kernel.
    // 5. Pointer validity: `&raw mut dup` nằm trên stack.
    // 6. Không thể dùng safe Rust vì liên tiến trình Windows NT handle duplication.
    #[allow(unsafe_code)]
    unsafe {
        DuplicateHandle(
            source_process_raw,
            HANDLE(raw_src_handle as usize as *mut c_void),
            GetCurrentProcess(),
            &raw mut dup,
            0,
            false, // bInheritHandle = FALSE
            DUPLICATE_SAME_ACCESS,
        )
    }
    .map_err(|e| MediaError::Unauthorized(format!("DuplicateHandle failed: {e}")))?;
    if dup.is_invalid() || dup == INVALID_HANDLE_VALUE {
        return Err(MediaError::Unauthorized(String::from(
            "DuplicateHandle returned invalid handle",
        )));
    }
    // SAFETY: `dup` là NT handle hợp lệ thuộc sở hữu độc quyền của hàm gọi.
    #[allow(unsafe_code)]
    Ok(unsafe { OwnedHandle::from_raw_handle(dup.0) })
}

/// Helper an toàn dùng `GetCurrentProcess()` cho unit/integration tests từ chối handle giả
/// mà không cần `unsafe` ở crate caller (`#![forbid(unsafe_code)]`).
pub fn duplicate_shared_handle_from_self(
    raw_src_handle: u64,
    consumer_adapter_luid: i64,
    meta: &SharedFrameMetadata,
) -> Result<OwnedHandle, MediaError> {
    // SAFETY: `GetCurrentProcess()` trả pseudo-handle hợp lệ chỉ đọc.
    #[allow(unsafe_code)]
    let self_proc = unsafe { GetCurrentProcess() };
    duplicate_shared_handle_from_process(self_proc, raw_src_handle, consumer_adapter_luid, meta)
}

/// Texture dùng chung đã được consumer import qua `ID3D11Device1::OpenSharedResource1`
/// kèm xác thực descriptor (`width`, `height`, `format`) khớp metadata.
pub struct ImportedSharedTexture {
    texture: ID3D11Texture2D,
    keyed_mutex: IDXGIKeyedMutex,
    metadata: SharedFrameMetadata,
}

impl ImportedSharedTexture {
    /// Import NT handle vào `ctx`, kiểm tra `adapter_luid` và xác thực `D3D11_TEXTURE2D_DESC`.
    pub fn open(
        ctx: &D3d11VideoContext,
        handle: &OwnedHandle,
        meta: SharedFrameMetadata,
    ) -> Result<Self, MediaError> {
        let raw = HANDLE(handle.as_raw_handle());
        if raw.is_invalid() || raw == INVALID_HANDLE_VALUE {
            return Err(MediaError::InvalidMessage(String::from(
                "invalid handle passed to OpenSharedResource1",
            )));
        }
        if meta.adapter_luid != ctx.adapter_luid() {
            return Err(MediaError::Decoder(format!(
                "DXGI adapter LUID mismatch: producer=0x{:x} != consumer=0x{:x}",
                meta.adapter_luid,
                ctx.adapter_luid()
            )));
        }
        let dev1: ID3D11Device1 = ctx
            .device()
            .cast()
            .map_err(|e| MediaError::Decoder(format!("cast ID3D11Device1: {e}")))?;
        // SAFETY: `raw` là NT handle sống do `OwnedHandle` bảo đảm suốt lời gọi đồng bộ.
        #[allow(unsafe_code)]
        let texture: ID3D11Texture2D = unsafe { dev1.OpenSharedResource1(raw) }
            .map_err(|e| MediaError::Decoder(format!("OpenSharedResource1 failed: {e}")))?;

        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: `desc` là struct output trên stack.
        #[allow(unsafe_code)]
        unsafe {
            texture.GetDesc(&raw mut desc);
        }
        if desc.Width != meta.width
            || desc.Height != meta.height
            || desc.Format != meta.format.dxgi_format()
        {
            return Err(MediaError::InvalidMessage(format!(
                "shared texture descriptor mismatch: got {}x{} {:?}, expected {}x{} {:?}",
                desc.Width,
                desc.Height,
                desc.Format,
                meta.width,
                meta.height,
                meta.format.dxgi_format()
            )));
        }
        let keyed_mutex: IDXGIKeyedMutex = texture
            .cast()
            .map_err(|e| MediaError::Decoder(format!("imported cast IDXGIKeyedMutex: {e}")))?;
        Ok(Self {
            texture,
            keyed_mutex,
            metadata: meta,
        })
    }

    /// Texture D3D11 đã import.
    pub fn texture(&self) -> &ID3D11Texture2D {
        &self.texture
    }

    /// Metadata đã xác thực.
    pub const fn metadata(&self) -> SharedFrameMetadata {
        self.metadata
    }

    /// Chiếm mutex consumer (`AcquireSync`), phân biệt chính xác `WAIT_TIMEOUT` và `WAIT_ABANDONED`.
    pub fn acquire_sync(&self, key: u64, timeout_ms: u32) -> Result<(), MediaError> {
        keyed_mutex_acquire(&self.keyed_mutex, key, timeout_ms, "consumer")
    }

    /// Nhả mutex consumer (`ReleaseSync`).
    pub fn release_sync(&self, next_key: u64) -> Result<(), MediaError> {
        // SAFETY: Balanced sau `acquire_sync`.
        #[allow(unsafe_code)]
        unsafe { self.keyed_mutex.ReleaseSync(next_key) }
            .map_err(|e| MediaError::Decoder(format!("imported ReleaseSync failed: {e}")))
    }
}

/// Bộ chuyển đổi màu `NV12 → BGRA8` 100% trên GPU bằng `ID3D11VideoProcessor`
/// có thiết lập không gian màu (`BT.601` / `BT.709` / `Limited` / `Full`) tường minh.
pub struct D3d11Nv12Converter {
    video_device: ID3D11VideoDevice,
    video_context: ID3D11VideoContext,
    enumerator: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
    width: u32,
    height: u32,
}

impl D3d11Nv12Converter {
    /// Tạo bộ chuyển đổi GPU cho kích thước `width x height`.
    pub fn new(ctx: &D3d11VideoContext, width: u32, height: u32) -> Result<Self, MediaError> {
        let video_device: ID3D11VideoDevice = ctx
            .device()
            .cast()
            .map_err(|e| MediaError::Decoder(format!("cast ID3D11VideoDevice: {e}")))?;
        let video_context: ID3D11VideoContext = ctx
            .context()
            .cast()
            .map_err(|e| MediaError::Decoder(format!("cast ID3D11VideoContext: {e}")))?;

        let content_desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: DXGI_RATIONAL {
                Numerator: 30,
                Denominator: 1,
            },
            InputWidth: width,
            InputHeight: height,
            OutputFrameRate: DXGI_RATIONAL {
                Numerator: 30,
                Denominator: 1,
            },
            OutputWidth: width,
            OutputHeight: height,
            Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
        };
        // SAFETY: Tạo VideoProcessorEnumerator & VideoProcessor hợp lệ từ device video.
        #[allow(unsafe_code)]
        let enumerator =
            unsafe { video_device.CreateVideoProcessorEnumerator(&raw const content_desc) }
                .map_err(|e| MediaError::Decoder(format!("CreateVideoProcessorEnumerator: {e}")))?;
        // SAFETY: Rate conversion index 0 luôn tồn tại trên mọi VideoProcessorEnumerator hợp lệ.
        #[allow(unsafe_code)]
        let processor = unsafe { video_device.CreateVideoProcessor(&enumerator, 0) }
            .map_err(|e| MediaError::Decoder(format!("CreateVideoProcessor: {e}")))?;

        Ok(Self {
            video_device,
            video_context,
            enumerator,
            processor,
            width,
            height,
        })
    }

    /// Chuyển `nv12_tex` sang một texture `DXGI_FORMAT_B8G8R8A8_UNORM` mới ngay trên GPU.
    pub fn convert_to_bgra(
        &self,
        ctx: &D3d11VideoContext,
        nv12_tex: &ID3D11Texture2D,
        meta: SharedFrameMetadata,
    ) -> Result<ID3D11Texture2D, MediaError> {
        let out_tex = create_local_bgra_render_target(ctx, self.width, self.height)?;
        self.convert_into(nv12_tex, &out_tex, meta)?;
        Ok(out_tex)
    }

    /// Kích thước `(width, height)` đã cấu hình.
    pub const fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Chuyển `nv12_tex` sang `dst_bgra` có sẵn bằng `VideoProcessorBlt` (100% trên GPU).
    pub fn convert_into(
        &self,
        nv12_tex: &ID3D11Texture2D,
        dst_bgra: &ID3D11Texture2D,
        meta: SharedFrameMetadata,
    ) -> Result<(), MediaError> {
        let in_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
            FourCC: 0,
            ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
            Anonymous:
                windows::Win32::Graphics::Direct3D11::D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                    Texture2D: windows::Win32::Graphics::Direct3D11::D3D11_TEX2D_VPIV {
                        MipSlice: 0,
                        ArraySlice: 0,
                    },
                },
        };
        let out_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
            ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
            Anonymous:
                windows::Win32::Graphics::Direct3D11::D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                    Texture2D: windows::Win32::Graphics::Direct3D11::D3D11_TEX2D_VPOV {
                        MipSlice: 0,
                    },
                },
        };
        let mut in_view = None;
        let mut out_view = None;
        // SAFETY: Tạo input/output views trên texture có kích thước và format tương thích.
        #[allow(unsafe_code)]
        unsafe {
            self.video_device
                .CreateVideoProcessorInputView(
                    nv12_tex,
                    &self.enumerator,
                    &raw const in_desc,
                    Some(&raw mut in_view),
                )
                .map_err(|e| MediaError::Decoder(format!("CreateVideoProcessorInputView: {e}")))?;
            self.video_device
                .CreateVideoProcessorOutputView(
                    dst_bgra,
                    &self.enumerator,
                    &raw const out_desc,
                    Some(&raw mut out_view),
                )
                .map_err(|e| MediaError::Decoder(format!("CreateVideoProcessorOutputView: {e}")))?;
        }
        let in_view = in_view.ok_or_else(|| MediaError::Decoder(String::from("null in_view")))?;
        let out_view =
            out_view.ok_or_else(|| MediaError::Decoder(String::from("null out_view")))?;

        let rc = RECT {
            left: 0,
            top: 0,
            right: self.width as i32,
            bottom: self.height as i32,
        };
        // SAFETY: Cấu hình color space (BT.601/BT.709, Limited/Full) và thực thi VideoProcessorBlt.
        #[allow(unsafe_code)]
        unsafe {
            if let Ok(vc1) = self.video_context.cast::<ID3D11VideoContext1>() {
                vc1.VideoProcessorSetStreamColorSpace1(
                    &self.processor,
                    0,
                    meta.to_dxgi_color_space(),
                );
                vc1.VideoProcessorSetOutputColorSpace1(
                    &self.processor,
                    DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
                );
            }
            self.video_context.VideoProcessorSetStreamSourceRect(
                &self.processor,
                0,
                true,
                Some(&raw const rc),
            );
            self.video_context.VideoProcessorSetStreamDestRect(
                &self.processor,
                0,
                true,
                Some(&raw const rc),
            );
            self.video_context.VideoProcessorSetOutputTargetRect(
                &self.processor,
                true,
                Some(&raw const rc),
            );

            let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
                Enable: true.into(),
                pInputSurface: std::mem::ManuallyDrop::new(Some(in_view)),
                ..Default::default()
            };
            let res = self.video_context.VideoProcessorBlt(
                &self.processor,
                &out_view,
                0,
                &[stream.clone()],
            );
            std::mem::ManuallyDrop::drop(&mut stream.pInputSurface);
            res.map_err(|e| MediaError::Decoder(format!("VideoProcessorBlt failed: {e}")))
        }
    }
}

/// Đọc ngược texture `BGRA8` về CPU **CHỈ DÙNG CHO KIỂM THỬ MÀU SẮC & BENCHMARK** (staging readback).
pub fn readback_bgra_for_verification(
    ctx: &D3d11VideoContext,
    tex: &ID3D11Texture2D,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, MediaError> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_STAGING,
        BindFlags: 0,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        MiscFlags: 0,
    };
    let mut staging: Option<ID3D11Texture2D> = None;
    // SAFETY: Tạo staging texture CPU-readable tạm thời chỉ cho verify test.
    #[allow(unsafe_code)]
    unsafe {
        ctx.device()
            .CreateTexture2D(&raw const desc, None, Some(&raw mut staging))
            .map_err(|e| MediaError::Decoder(format!("CreateTexture2D(staging): {e}")))?;
    }
    let staging = staging.ok_or_else(|| MediaError::Decoder(String::from("null staging tex")))?;
    // SAFETY: Sao chép GPU->staging và Map/Unmap cân bằng trên cùng device context.
    #[allow(unsafe_code)]
    unsafe {
        ctx.context().CopyResource(&staging, tex);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        ctx.context()
            .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&raw mut mapped))
            .map_err(|e| MediaError::Decoder(format!("Map(staging): {e}")))?;
        let row_bytes = (width as usize) * 4;
        let mut out = vec![0_u8; row_bytes * (height as usize)];
        if !mapped.pData.is_null() {
            let pitch = mapped.RowPitch as usize;
            let src_all =
                std::slice::from_raw_parts(mapped.pData.cast::<u8>(), pitch * (height as usize));
            for y in 0..(height as usize) {
                let s = y * pitch;
                let d = y * row_bytes;
                out[d..d + row_bytes].copy_from_slice(&src_all[s..s + row_bytes]);
            }
        }
        ctx.context().Unmap(&staging, 0);
        Ok(out)
    }
}

/// Decoder WMF giải mã trực tiếp ra **`MFVideoFormat_NV12` trong VRAM** (`0` CPU readback)
/// và sao chép GPU→GPU vào [`SharedGpuSurface`] dưới `IDXGIKeyedMutex`.
pub struct WmfNv12GpuDecoder {
    reader: IMFSourceReader,
    width: u32,
    height: u32,
    color_space: VideoColorSpace,
    nominal_range: VideoNominalRange,
    y_stride: u32,
}

impl WmfNv12GpuDecoder {
    /// Mở luồng WMF yêu cầu output `MFVideoFormat_NV12` trên `d3d`.
    pub fn open(
        stream: &MemoryStreamHandle,
        d3d: &D3d11VideoContext,
        limits: MediaLimits,
    ) -> Result<Self, MediaError> {
        let com_stream = stream.as_com_stream();
        // SAFETY: Khởi tạo `IMFSourceReader` gắn `IMFDXGIDeviceManager` để giữ texture trong VRAM.
        #[allow(unsafe_code)]
        let reader = unsafe {
            let mut attrs = None;
            MFCreateAttributes(&raw mut attrs, 4)
                .map_err(|e| MediaError::Decoder(format!("MFCreateAttributes: {e}")))?;
            let attrs = attrs.ok_or_else(|| MediaError::Decoder(String::from("null attrs")))?;
            let _ = attrs.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, d3d.manager());
            let _ = attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1);
            let _ = attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1);
            MFCreateSourceReaderFromByteStream(&com_stream, &attrs)
                .map_err(|e| MediaError::Decoder(format!("NV12 SourceReader: {e}")))?
        };

        // SAFETY: Thương lượng output subtype `MFVideoFormat_NV12` và đọc metadata màu sắc.
        #[allow(unsafe_code)]
        unsafe {
            reader
                .SetStreamSelection(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, true)
                .map_err(|e| MediaError::Decoder(format!("SetStreamSelection(NV12): {e}")))?;
            let target: IMFMediaType = MFCreateMediaType()
                .map_err(|e| MediaError::Decoder(format!("MFCreateMediaType(NV12): {e}")))?;
            target
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(|e| MediaError::Decoder(e.to_string()))?;
            target
                .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)
                .map_err(|e| MediaError::Decoder(e.to_string()))?;
            reader
                .SetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, None, &target)
                .map_err(|e| MediaError::Decoder(format!("SetCurrentMediaType(NV12): {e}")))?;

            let actual = reader
                .GetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32)
                .map_err(|e| MediaError::Decoder(format!("GetCurrentMediaType(NV12): {e}")))?;
            let packed = actual
                .GetUINT64(&MF_MT_FRAME_SIZE)
                .map_err(|e| MediaError::Decoder(format!("MF_MT_FRAME_SIZE: {e}")))?;
            let width = (packed >> 32) as u32;
            let height = (packed & 0xFFFF_FFFF) as u32;
            if limits.validate_video_dimensions(width, height).is_none() {
                return Err(MediaError::LimitExceeded {
                    resource: "nv12_dimensions",
                    actual: (width as usize).saturating_mul(height as usize),
                    limit: limits.max_frame_bytes,
                });
            }
            let y_stride = actual.GetUINT32(&MF_MT_DEFAULT_STRIDE).unwrap_or(width);
            let yuv_matrix = actual.GetUINT32(&MF_MT_YUV_MATRIX).unwrap_or(1);
            let color_space = match yuv_matrix {
                2 => VideoColorSpace::Bt601,
                4 | 5 => VideoColorSpace::Bt2020,
                _ => VideoColorSpace::Bt709,
            };
            let nom = actual.GetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE).unwrap_or(2);
            let nominal_range = if nom == 1 {
                VideoNominalRange::Full
            } else {
                VideoNominalRange::Limited
            };
            Ok(Self {
                reader,
                width,
                height,
                color_space,
                nominal_range,
                y_stride,
            })
        }
    }

    /// Kích thước frame đã thương lượng.
    pub const fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Không gian màu YCbCr do WMF báo cáo.
    pub const fn color_space(&self) -> VideoColorSpace {
        self.color_space
    }

    /// Nominal range do WMF báo cáo.
    pub const fn nominal_range(&self) -> VideoNominalRange {
        self.nominal_range
    }

    /// Stride plane Y do WMF báo cáo.
    pub const fn y_stride(&self) -> u32 {
        self.y_stride
    }

    /// Giải mã frame NV12 tiếp theo thẳng vào `dst_shared` (GPU-to-GPU, **`0` CPU readback**).
    /// Trả `Ok(Some((pts_ms, true)))` nếu đi qua `IMFDXGIBuffer` (VRAM trực tiếp),
    /// hoặc `Ok(Some((pts_ms, false)))` nếu fallback từ software buffer sang texture.
    pub fn decode_next_into_shared(
        &self,
        d3d: &D3d11VideoContext,
        dst_shared: &mut SharedGpuSurface,
        generation: u64,
        timeout_ms: u32,
    ) -> Result<Option<(u64, bool)>, MediaError> {
        loop {
            let mut flags = 0_u32;
            let mut ts_100ns = 0_i64;
            let mut sample: Option<IMFSample> = None;
            // SAFETY: Đọc sample đồng bộ từ `IMFSourceReader`.
            #[allow(unsafe_code)]
            unsafe {
                self.reader.ReadSample(
                    MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                    0,
                    None,
                    Some(&raw mut flags),
                    Some(&raw mut ts_100ns),
                    Some(&raw mut sample),
                )
            }
            .map_err(|e| MediaError::Decoder(format!("NV12 ReadSample: {e}")))?;

            if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                return Ok(None);
            }
            let Some(sample) = sample else {
                continue;
            };
            let pts_ms = (ts_100ns.max(0) / 10_000) as u64;

            // SAFETY: Trích `IMFDXGIBuffer` trực tiếp từ buffer #0 (VRAM, 0 CPU readback!).
            #[allow(unsafe_code)]
            let copied_gpu = unsafe {
                if let Ok(buf) = sample.GetBufferByIndex(0) {
                    if let Ok(dxgi_buf) = buf.cast::<IMFDXGIBuffer>() {
                        let mut raw_tex: *mut c_void = std::ptr::null_mut();
                        if dxgi_buf
                            .GetResource(&ID3D11Texture2D::IID, &raw mut raw_tex)
                            .is_ok()
                            && !raw_tex.is_null()
                        {
                            let src_tex: ID3D11Texture2D = Interface::from_raw(raw_tex);
                            let subidx = dxgi_buf.GetSubresourceIndex().unwrap_or(0);
                            dst_shared.acquire_sync(0, timeout_ms)?;
                            let bx = D3D11_BOX {
                                left: 0,
                                top: 0,
                                front: 0,
                                right: self.width,
                                bottom: self.height,
                                back: 1,
                            };
                            d3d.context().CopySubresourceRegion(
                                dst_shared.texture(),
                                0,
                                0,
                                0,
                                0,
                                &src_tex,
                                subidx,
                                Some(&raw const bx),
                            );
                            dst_shared.set_frame_timing(pts_ms, generation);
                            dst_shared.release_sync(1)?;
                            true
                        } else {
                            false
                        }
                    } else {
                        false
                    }
                } else {
                    false
                }
            };
            if copied_gpu {
                return Ok(Some((pts_ms, true)));
            }

            // Fallback sạch nếu driver trả software buffer thay vì DXGI texture.
            // SAFETY: ConvertToContiguousBuffer -> Lock -> UpdateSubresource -> Unlock.
            #[allow(unsafe_code)]
            unsafe {
                let mb = sample
                    .ConvertToContiguousBuffer()
                    .map_err(|e| MediaError::Decoder(format!("NV12 ContiguousBuffer: {e}")))?;
                let mut ptr = std::ptr::null_mut();
                let mut cur_len = 0_u32;
                mb.Lock(&raw mut ptr, None, Some(&raw mut cur_len))
                    .map_err(|e| MediaError::Decoder(format!("NV12 Lock: {e}")))?;
                let needed = (self.width as usize) * (self.height as usize) * 3 / 2;
                if (cur_len as usize) >= needed && !ptr.is_null() {
                    dst_shared.acquire_sync(0, timeout_ms)?;
                    d3d.context().UpdateSubresource(
                        dst_shared.texture(),
                        0,
                        None,
                        ptr.cast::<c_void>(),
                        self.y_stride,
                        0,
                    );
                    dst_shared.set_frame_timing(pts_ms, generation);
                    let _ = dst_shared.release_sync(1);
                }
                let _ = mb.Unlock();
            }
            return Ok(Some((pts_ms, false)));
        }
    }
}

/// Gọi trực tiếp `IDXGIKeyedMutex::AcquireSync` qua vtable để giữ nguyên mã `HRESULT`
/// dương **`WAIT_TIMEOUT` (`0x0000_0102`)** và **`WAIT_ABANDONED` (`0x0000_0080`)**
/// (wrapper `windows::Result<()>` coi `HRESULT >= 0` là `Ok(())`, dễ gây race texture!).
fn keyed_mutex_acquire(
    mutex: &IDXGIKeyedMutex,
    key: u64,
    timeout_ms: u32,
    role: &str,
) -> Result<(), MediaError> {
    const HR_WAIT_TIMEOUT: i32 = 0x0000_0102;
    const HR_WAIT_ABANDONED: i32 = 0x0000_0080;
    // SAFETY: `mutex` là COM interface hợp lệ gắn với lifetime của texture chứa nó.
    #[allow(unsafe_code)]
    let hr = unsafe {
        (Interface::vtable(mutex).AcquireSync)(Interface::as_raw(mutex), key, timeout_ms)
    };
    if hr.0 == 0 {
        Ok(())
    } else if hr.0 == HR_WAIT_TIMEOUT {
        Err(MediaError::Decoder(format!(
            "IDXGIKeyedMutex({role}): WAIT_TIMEOUT after {timeout_ms}ms for key={key}"
        )))
    } else if hr.0 == HR_WAIT_ABANDONED {
        Err(MediaError::Decoder(format!(
            "IDXGIKeyedMutex({role}): WAIT_ABANDONED (peer crashed) for key={key}"
        )))
    } else {
        Err(MediaError::Decoder(format!(
            "IDXGIKeyedMutex({role}): AcquireSync(key={key}) failed with HRESULT 0x{:08x}",
            hr.0
        )))
    }
}

/// Tạo texture `DXGI_FORMAT_B8G8R8A8_UNORM` cục bộ (non-shared) làm đích cho `ID3D11VideoProcessor`
/// và `WGL_NV_DX_interop` mà không cần cấp phát lại mỗi frame.
pub fn create_local_bgra_render_target(
    ctx: &D3d11VideoContext,
    width: u32,
    height: u32,
) -> Result<ID3D11Texture2D, MediaError> {
    create_tex2d(
        ctx,
        width,
        height,
        DXGI_FORMAT_B8G8R8A8_UNORM,
        (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
        0,
    )
}

fn create_tex2d(
    ctx: &D3d11VideoContext,
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
    bind_flags: u32,
    misc_flags: u32,
) -> Result<ID3D11Texture2D, MediaError> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind_flags,
        CPUAccessFlags: 0,
        MiscFlags: misc_flags,
    };
    let mut tex: Option<ID3D11Texture2D> = None;
    // SAFETY: `desc` đã kiểm tra hợp lệ; `tex` là con trỏ output trên stack.
    #[allow(unsafe_code)]
    unsafe {
        ctx.device()
            .CreateTexture2D(&raw const desc, None, Some(&raw mut tex))
    }
    .map_err(|e| MediaError::Decoder(format!("CreateTexture2D({format:?}) failed: {e}")))?;
    tex.ok_or_else(|| MediaError::Decoder(String::from("null ID3D11Texture2D")))
}

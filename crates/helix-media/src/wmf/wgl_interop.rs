//! Safe Rust wrapper around the `WGL_NV_DX_interop` C shim (`wgl_dx_interop_shim.c`).
//!
//! Zero `std::mem::transmute` in Rust. Keeps WGL/D3D11 interop isolated inside `helix-media`
//! so `helix-servo-shell` remains `#![forbid(unsafe_code)]`.

use std::ffi::c_void;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows_core::Interface;

use crate::error::MediaError;

/// `GL_TEXTURE_2D` constant.
pub const GL_TEXTURE_2D: u32 = 0x0DE1;
/// `WGL_ACCESS_READ_ONLY_NV` constant.
pub const WGL_ACCESS_READ_ONLY_NV: u32 = 0x0000;
/// `WGL_ACCESS_READ_WRITE_NV` constant.
pub const WGL_ACCESS_READ_WRITE_NV: u32 = 0x0001;

#[cfg(all(target_os = "windows", target_env = "msvc"))]
extern "C" {
    fn helix_wgl_dx_interop_available() -> i32;
    fn helix_wgl_dx_open_device(d3d11_device: *mut c_void) -> *mut c_void;
    fn helix_wgl_dx_close_device(interop_dev: *mut c_void) -> i32;
    fn helix_wgl_dx_set_resource_share_handle(
        d3d11_tex: *mut c_void,
        share_handle: *mut c_void,
    ) -> i32;
    fn helix_wgl_dx_register_object(
        interop_dev: *mut c_void,
        d3d11_tex: *mut c_void,
        gl_name: u32,
        gl_target: u32,
        access: u32,
    ) -> *mut c_void;
    fn helix_wgl_dx_unregister_object(interop_dev: *mut c_void, interop_obj: *mut c_void) -> i32;
    fn helix_wgl_dx_lock_object(interop_dev: *mut c_void, interop_obj: *mut c_void) -> i32;
    fn helix_wgl_dx_unlock_object(interop_dev: *mut c_void, interop_obj: *mut c_void) -> i32;
}

/// Kiểm tra runtime xem GL context hiện hành trên luồng gọi có hỗ trợ `WGL_NV_DX_interop` hay không.
pub fn is_wgl_dx_interop_available() -> bool {
    #[cfg(all(target_os = "windows", target_env = "msvc"))]
    {
        // SAFETY:
        // 1. Invariant: Gọi hàm C thuần chỉ kiểm tra `wglGetCurrentContext()` và `wglGetProcAddress`.
        // 2. Ownership: Không cấp phát hoặc nhận quyền sở hữu con trỏ nào.
        // 3. Lifetime: Không giữ con trỏ sau khi hàm trả về.
        // 4. Thread safety: Đọc ngữ cảnh OpenGL thread-local của chính luồng gọi.
        // 5. Pointer validity: Không có tham số con trỏ.
        // 6. Không thể dùng safe Rust vì đây là lời gọi C shim `WGL_NV_DX_interop`.
        #[allow(unsafe_code)]
        return unsafe { helix_wgl_dx_interop_available() } != 0;
    }
    #[cfg(not(all(target_os = "windows", target_env = "msvc")))]
    {
        false
    }
}

/// Mở một `gl_dx_interop_device` mới gắn với con trỏ `ID3D11Device` (chỉ dùng khi không sẵn `surfman`).
pub fn open_interop_device(d3d11_device_raw: usize) -> Result<usize, MediaError> {
    if d3d11_device_raw == 0 {
        return Err(MediaError::Decoder(String::from("null d3d11_device_raw")));
    }
    #[cfg(all(target_os = "windows", target_env = "msvc"))]
    {
        // SAFETY:
        // 1. Invariant: `d3d11_device_raw` là con trỏ `ID3D11Device*` sống khác NULL do caller giữ.
        // 2. Ownership: Trả về `HANDLE` interop mới; caller phải gọi `close_interop_device` khi hủy.
        // 3. Lifetime: Con trỏ device phải sống suốt vòng đời interop device.
        // 4. Thread safety: Phải gọi trên luồng có WGL context current.
        // 5. Pointer validity: Đã kiểm tra `!= 0`.
        // 6. Không thể dùng safe Rust vì đây là FFI WGL/DX interop.
        #[allow(unsafe_code)]
        let h = unsafe { helix_wgl_dx_open_device(d3d11_device_raw as *mut c_void) };
        if h.is_null() {
            return Err(MediaError::Decoder(String::from(
                "wglDXOpenDeviceNV returned null",
            )));
        }
        return Ok(h as usize);
    }
    #[cfg(not(all(target_os = "windows", target_env = "msvc")))]
    {
        Err(MediaError::Decoder(String::from(
            "WGL_NV_DX_interop unavailable on non-MSVC target",
        )))
    }
}

/// Đóng `gl_dx_interop_device` đã mở bằng [`open_interop_device`].
pub fn close_interop_device(interop_dev_raw: usize) {
    if interop_dev_raw == 0 {
        return;
    }
    #[cfg(all(target_os = "windows", target_env = "msvc"))]
    {
        // SAFETY: Đóng handle interop hợp lệ duy nhất; null đã được chặn ở đầu hàm.
        #[allow(unsafe_code)]
        let _ = unsafe { helix_wgl_dx_close_device(interop_dev_raw as *mut c_void) };
    }
}

/// Gắn `share_handle` legacy cho texture D3D11 (nếu driver yêu cầu).
pub fn set_resource_share_handle(tex: &ID3D11Texture2D, share_handle: HANDLE) -> bool {
    if share_handle.is_invalid() {
        return false;
    }
    #[cfg(all(target_os = "windows", target_env = "msvc"))]
    {
        // SAFETY: `tex.as_raw()` hợp lệ suốt lời gọi; `share_handle` đã kiểm tra khác invalid.
        #[allow(unsafe_code)]
        return unsafe {
            helix_wgl_dx_set_resource_share_handle(tex.as_raw(), share_handle.0)
        } != 0;
    }
    #[cfg(not(all(target_os = "windows", target_env = "msvc")))]
    {
        let _ = tex;
        false
    }
}

/// Đăng ký một `ID3D11Texture2D` vào tên texture OpenGL qua `WGL_NV_DX_interop`.
///
/// Tự động giải phóng qua `wglDXUnlockObjectsNV` (nếu đang lock) và `wglDXUnregisterObjectNV` khi Drop.
pub struct WglInteropTexture {
    interop_dev: usize,
    interop_obj: usize,
    gl_texture_id: u32,
    locked: bool,
    // Giữ tham chiếu COM để đảm bảo ID3D11Texture2D sống lâu hơn `interop_obj`.
    _d3d_texture: ID3D11Texture2D,
}

impl WglInteropTexture {
    /// Đăng ký `d3d_texture` (phải thuộc **cùng** `ID3D11Device` với `interop_dev_raw`) vào `gl_texture_id`.
    pub fn register_read_only(
        interop_dev_raw: usize,
        d3d_texture: ID3D11Texture2D,
        gl_texture_id: u32,
    ) -> Result<Self, MediaError> {
        if interop_dev_raw == 0 || gl_texture_id == 0 {
            return Err(MediaError::Decoder(String::from(
                "invalid interop device or GL texture id",
            )));
        }
        #[cfg(all(target_os = "windows", target_env = "msvc"))]
        {
            // SAFETY:
            // 1. Invariant: `interop_dev_raw` do `surfman::wgl::Device` (hoặc `open_interop_device`) sở hữu và còn sống.
            // 2. Ownership: `_d3d_texture` giữ strong COM ref để texture không bị giải phóng trước unregister.
            // 3. Lifetime: `WglInteropTexture` tự unlock và unregister trong `Drop`.
            // 4. Thread safety: Chỉ sử dụng trên luồng sở hữu WGL context current.
            // 5. Pointer validity: Cả `interop_dev_raw` và `d3d_texture.as_raw()` đều khác null.
            // 6. Không thể dùng safe Rust vì đây là `WGL_NV_DX_interop` FFI.
            #[allow(unsafe_code)]
            let obj = unsafe {
                helix_wgl_dx_register_object(
                    interop_dev_raw as *mut c_void,
                    d3d_texture.as_raw(),
                    gl_texture_id,
                    GL_TEXTURE_2D,
                    WGL_ACCESS_READ_ONLY_NV,
                )
            };
            if obj.is_null() {
                return Err(MediaError::Decoder(String::from(
                    "wglDXRegisterObjectNV failed (returned null)",
                )));
            }
            return Ok(Self {
                interop_dev: interop_dev_raw,
                interop_obj: obj as usize,
                gl_texture_id,
                locked: false,
                _d3d_texture: d3d_texture,
            });
        }
        #[cfg(not(all(target_os = "windows", target_env = "msvc")))]
        {
            let _ = d3d_texture;
            Err(MediaError::Decoder(String::from(
                "WGL_NV_DX_interop unavailable",
            )))
        }
    }

    /// Khóa đối tượng để OpenGL/WebRender đọc an toàn (`wglDXLockObjectsNV`).
    pub fn lock(&mut self) -> Result<(), MediaError> {
        if self.locked {
            return Ok(());
        }
        #[cfg(all(target_os = "windows", target_env = "msvc"))]
        {
            // SAFETY: `interop_dev` và `interop_obj` hợp lệ trên luồng WGL context current.
            #[allow(unsafe_code)]
            let ok = unsafe {
                helix_wgl_dx_lock_object(
                    self.interop_dev as *mut c_void,
                    self.interop_obj as *mut c_void,
                )
            };
            if ok == 0 {
                return Err(MediaError::Decoder(String::from(
                    "wglDXLockObjectsNV failed",
                )));
            }
            self.locked = true;
            return Ok(());
        }
        #[cfg(not(all(target_os = "windows", target_env = "msvc")))]
        {
            Err(MediaError::Decoder(String::from("unavailable")))
        }
    }

    /// Mở khóa đối tượng sau khi WebRender hoàn tất lấy mẫu (`wglDXUnlockObjectsNV`).
    pub fn unlock(&mut self) {
        if !self.locked {
            return;
        }
        #[cfg(all(target_os = "windows", target_env = "msvc"))]
        {
            // SAFETY: Cân bằng đúng với lần `lock()` thành công trước đó.
            #[allow(unsafe_code)]
            let _ = unsafe {
                helix_wgl_dx_unlock_object(
                    self.interop_dev as *mut c_void,
                    self.interop_obj as *mut c_void,
                )
            };
        }
        self.locked = false;
    }

    /// GL texture ID đã đăng ký.
    pub const fn gl_texture_id(&self) -> u32 {
        self.gl_texture_id
    }

    /// True nếu đối tượng đang ở trạng thái locked cho OpenGL.
    pub const fn is_locked(&self) -> bool {
        self.locked
    }

    /// Giải phóng chủ động khi WGL context đang current (tránh gọi trên context đã destroy).
    pub fn unregister(&mut self) {
        self.unlock();
        if self.interop_obj != 0 {
            #[cfg(all(target_os = "windows", target_env = "msvc"))]
            {
                // SAFETY: Giải phóng đúng một lần `interop_obj` đã đăng ký.
                #[allow(unsafe_code)]
                let _ = unsafe {
                    helix_wgl_dx_unregister_object(
                        self.interop_dev as *mut c_void,
                        self.interop_obj as *mut c_void,
                    )
                };
            }
            self.interop_obj = 0;
        }
    }
}

impl Drop for WglInteropTexture {
    fn drop(&mut self) {
        self.unregister();
    }
}

/// Presenter D3D11 -> `WGL_NV_DX_interop` dùng chung một `ID3D11VideoProcessor` và một
/// render target `BGRA8` cục bộ cho mỗi video player (0 cấp phát texture mỗi frame,
/// 0 CPU readback). Toàn bộ COM/Win32 unsafe được cô lập trong `helix-media`.
pub struct WglD3d11VideoPresenter {
    d3d: crate::wmf::d3d11::D3d11VideoContext,
    interop_dev: usize,
    imported_cache: std::collections::HashMap<
        (u64, u8, u64),
        crate::wmf::shared_texture::ImportedSharedTexture,
    >,
    converter: Option<crate::wmf::shared_texture::D3d11Nv12Converter>,
    local_bgra: Option<ID3D11Texture2D>,
    wgl_tex: Option<WglInteropTexture>,
    current_key: (u32, u32, u32), // (width, height, gl_texture_id)
    last_converted: Option<(u64, u8, u64, u64)>, // (player_id, slot_index, generation, pts_ms)
}

impl WglD3d11VideoPresenter {
    /// Tạo presenter gắn vào cặp `(d3d11_device_raw, gl_dx_interop_device_raw)` lấy từ `surfman::wgl`.
    pub fn from_surfman_native(
        d3d11_device_raw: usize,
        gl_dx_interop_device_raw: usize,
    ) -> Result<Self, MediaError> {
        if gl_dx_interop_device_raw == 0 {
            return Err(MediaError::Decoder(String::from(
                "null gl_dx_interop_device_raw from surfman",
            )));
        }
        let d3d = crate::wmf::d3d11::D3d11VideoContext::from_owned_raw_device_ptr(d3d11_device_raw)?;
        Ok(Self {
            d3d,
            interop_dev: gl_dx_interop_device_raw,
            imported_cache: std::collections::HashMap::new(),
            converter: None,
            local_bgra: None,
            wgl_tex: None,
            current_key: (0, 0, 0),
            last_converted: None,
        })
    }

    /// Adapter LUID thực tế của presenter (`surfman::wgl`).
    pub const fn adapter_luid(&self) -> i64 {
        self.d3d.adapter_luid()
    }

    /// Chuyển frame `NV12` chia sẻ sang `local_bgra` bằng GPU `ID3D11VideoProcessor`, nhả
    /// `IDXGIKeyedMutex` ngay lập tức, rồi gọi `wglDXLockObjectsNV` cho OpenGL/WebRender lấy mẫu.
    pub fn update_and_lock(
        &mut self,
        frame: &crate::broker::GpuReadyFrame,
        gl_texture_id: u32,
        timeout_ms: u32,
    ) -> Result<(u32, u32), MediaError> {
        self.d3d.check_device_removed()?;
        if frame.metadata.adapter_luid != self.d3d.adapter_luid() {
            return Err(MediaError::Decoder(format!(
                "adapter LUID mismatch in presenter: frame=0x{:x} presenter=0x{:x}",
                frame.metadata.adapter_luid,
                self.d3d.adapter_luid()
            )));
        }

        let cache_key = (frame.player_id, frame.slot_index, frame.generation);
        if !self.imported_cache.contains_key(&cache_key) {
            // Bound cache size per presenter so old generations never leak VRAM.
            if self.imported_cache.len() >= 4 {
                self.imported_cache.clear();
            }
            let imp = crate::wmf::shared_texture::ImportedSharedTexture::open(
                &self.d3d,
                frame.handle.as_ref(),
                frame.metadata,
            )?;
            self.imported_cache.insert(cache_key, imp);
        }

        let target_key = (frame.width, frame.height, gl_texture_id);
        if self.current_key != target_key || self.wgl_tex.is_none() {
            if let Some(mut old) = self.wgl_tex.take() {
                old.unregister();
            }
            let local_tex = crate::wmf::shared_texture::create_local_bgra_render_target(
                &self.d3d,
                frame.width,
                frame.height,
            )?;
            let conv = crate::wmf::shared_texture::D3d11Nv12Converter::new(
                &self.d3d,
                frame.width,
                frame.height,
            )?;
            let wgl = WglInteropTexture::register_read_only(
                self.interop_dev,
                local_tex.clone(),
                gl_texture_id,
            )?;
            self.converter = Some(conv);
            self.local_bgra = Some(local_tex);
            self.wgl_tex = Some(wgl);
            self.current_key = target_key;
            // Render target vừa cấp phát lại nên bắt buộc blit lại khung hình hiện tại.
            self.last_converted = None;
        }

        // Release any previous GL lock before writing new frame into local_bgra on D3D11.
        if let Some(ref mut wgl) = self.wgl_tex {
            wgl.unlock();
        }

        // Skip redundant KeyedMutex acquire/VideoProcessorBlt when WebRender repaints the
        // exact same frame (e.g. during window resize or chrome hover).
        let frame_sig = (
            frame.player_id,
            frame.slot_index,
            frame.generation,
            frame.pts_ms,
        );
        if self.last_converted == Some(frame_sig) {
            if let Some(ref mut wgl) = self.wgl_tex {
                wgl.lock()?;
            }
            return Ok((frame.width, frame.height));
        }

        let (Some(imp), Some(conv), Some(local_tex)) = (
            self.imported_cache.get(&cache_key),
            self.converter.as_ref(),
            self.local_bgra.as_ref(),
        ) else {
            return Err(MediaError::Decoder(String::from(
                "presenter internal state missing",
            )));
        };

        imp.acquire_sync(1, timeout_ms)?;
        let conv_res = conv.convert_into(imp.texture(), local_tex, frame.metadata);
        let rel_res = imp.release_sync(0);
        conv_res?;
        rel_res?;
        self.last_converted = Some(frame_sig);

        if let Some(ref mut wgl) = self.wgl_tex {
            wgl.lock()?;
        }
        Ok((frame.width, frame.height))
    }

    /// Nhả lại key `1 -> 0` (non-blocking) cho các slot bị bỏ qua theo mô hình mailbox.
    pub fn release_superseded_slot(&mut self, frame: &crate::broker::GpuReadyFrame) {
        let cache_key = (frame.player_id, frame.slot_index, frame.generation);
        if !self.imported_cache.contains_key(&cache_key) {
            if self.imported_cache.len() >= 4 {
                self.imported_cache.clear();
            }
            if let Ok(imp) = crate::wmf::shared_texture::ImportedSharedTexture::open(
                &self.d3d,
                frame.handle.as_ref(),
                frame.metadata,
            ) {
                self.imported_cache.insert(cache_key, imp);
            }
        }
        if let Some(imp) = self.imported_cache.get(&cache_key) {
            if imp.acquire_sync(1, 0).is_ok() {
                let _ = imp.release_sync(0);
            }
        }
    }

    /// Mở khóa texture sau khi WebRender kết thúc lấy mẫu.
    pub fn unlock(&mut self) {
        if let Some(ref mut wgl) = self.wgl_tex {
            wgl.unlock();
        }
    }

    /// Giải phóng toàn bộ tài nguyên interop khi WGL context đang current.
    pub fn release(&mut self) {
        if let Some(mut wgl) = self.wgl_tex.take() {
            wgl.unregister();
        }
        self.local_bgra = None;
        self.converter = None;
        self.imported_cache.clear();
        self.current_key = (0, 0, 0);
        self.last_converted = None;
    }
}

impl Drop for WglD3d11VideoPresenter {
    fn drop(&mut self) {
        self.release();
    }
}

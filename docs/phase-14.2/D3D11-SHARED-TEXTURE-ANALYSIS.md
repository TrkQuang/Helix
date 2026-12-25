# Báo cáo Phân tích & PoC `D3D11 Shared Texture` (`SHARED_NTHANDLE`) — Phase 14.2

- **Ngày kiểm chứng:** 2026-12-25
- **Nhánh:** `feature/phase-14.2-zero-copy-media`
- **Tệp triển khai:** `crates/helix-media/src/wmf/{d3d11.rs, shared_texture.rs}`
- **Bộ kiểm thử:** `crates/helix-servo-shell/tests/media_d3d11_shared_texture.rs` (**9 / 9 PASS**)

---

## 1. Kiến trúc PoC Đã Kiểm chứng
```text
WMF IMFSourceReader (MFVideoFormat_NV12 + IMFDXGIDeviceManager)
  └─> IMFDXGIBuffer::GetResource::<ID3D11Texture2D>() [trong VRAM, 0 CPU readback]
        └─> CopySubresourceRegion (GPU -> GPU) vào SharedGpuSurface
              [D3D11_RESOURCE_MISC_SHARED_NTHANDLE | D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX]
              └─> IDXGIResource1::CreateSharedHandle(None, READ|WRITE, None)
                    └─> Browser Broker DuplicateHandle (kiểm tra handle + adapter_luid)
                          └─> ID3D11Device1::OpenSharedResource1()
                                └─> IDXGIKeyedMutex::AcquireSync(1) [check raw HRESULT!]
                                      └─> ID3D11VideoProcessor (NV12 -> BGRA8 trên GPU)
```

---

## 2. Kết quả Thực nghiệm (`9 / 9 PASS` trên RTX 3050 Laptop `luid=0x10040`)

| Phép thử | Kết quả thực tế |
|---|---|
| `shared_texture_create_and_import_bgra8_and_nv12` | **PASS** — cả `BGRA8` lẫn `NV12` (`320×180`, `pts_ms=33`) |
| `wmf_nv12_real_decode_to_shared_texture_and_gpu_color_conversion` | **PASS** — `480p`/`720p`/`1080p`: **`via_dxgi_vram=5/5`** (`0` CPU readback!) |
| `cross_process_low_il_utility_to_browser_shared_nt_handle_transfer` | **PASS** — `util_pid=884 il=0x1000 luid=0x10040 gen=7 pixel_rgb=(191,191,191)` |
| `nv12_bt601_vs_bt709_and_limited_vs_full_color_matrix` | **PASS** — `bt601_limited=(245,97,1)`, `bt709_limited=(255,106,0)`, `bt709_full=(241,106,9)` |
| `invalid_handle_rejection` | **PASS** — từ chối `0`, `u64::MAX`, `0xDEAD_BEEF` |
| `adapter_mismatch_and_multi_adapter_rtx3050_intel_uhd` | **PASS** — chặn `RTX 3050 (0x10040) != Intel UHD (0x11298)` |
| `device_removed_check_and_keyed_mutex_timeout` | **PASS** — bắt chính xác `WAIT_TIMEOUT (0x0000_0102)` sau 30 ms |
| `producer_consumer_stress_and_texture_lifecycle_1000` | **PASS** — 1.000 chu kỳ, `vram_delta=-6.37 MB` |
| `resource_release_after_utility_crash` | **PASS** — dọn handle/resource an toàn sau khi kill `pid=6120` |

---

## 3. Phát hiện Kỹ thuật Quan trọng: `WAIT_TIMEOUT` Trong `windows 0.62.2`
Wrapper `IDXGIKeyedMutex::AcquireSync` trong crate `windows 0.62.2` chuyển `HRESULT` thành `Result<()>` qua `.ok()`. Vì **`WAIT_TIMEOUT (0x0000_0102)`** và **`WAIT_ABANDONED (0x0000_0080)`** là `HRESULT` **dương**, `.ok()` trả nhầm `Ok(())`! Đã khắc phục bằng hàm `keyed_mutex_acquire()` gọi trực tiếp qua vtable để kiểm tra `hr.0 == 0`.

# Báo cáo đồng bộ GPU (`GPU Synchronization Report`) — Helix Phase 14.3

**Nhánh:** `feature/phase-14.3-native-gpu-presentation`  
**Cổng chất lượng:** `GATE E / G6` — **PASS**  
**Ngày kiểm chứng:** 2026-12-25  

## 1. Mô hình đồng bộ hai khóa (`IDXGIKeyedMutex` Key `0` / `1`)

Để loại bỏ hoàn toàn `CPU readback` (đọc ngược pixel từ GPU về RAM) mà vẫn đảm bảo không xảy ra **data race** (tranh chấp dữ liệu) hay **tearing** (xé hình) giữa tiến trình giải mã và tiến trình kết xuất:

- **`key = 0` (quyền sở hữu Producer — Media Utility Process):**
  - `SharedGpuSurface::acquire_sync(0, timeout_ms)` trước khi giải mã khung hình `NV12` trực tiếp vào VRAM qua `IMFDXGIBuffer` / `CopySubresourceRegion`.
  - Sau khi hoàn tất ghi khung hình và cập nhật `pts_ms` + `generation`, gọi `release_sync(1)` để bàn giao sang Browser Process.
- **`key = 1` (quyền sở hữu Consumer — Browser Process / WebRender):**
  - Khi WebRender khóa ảnh ngoài qua `HelixMediaExternalImages::lock()`, `WglD3d11VideoPresenter` gọi `acquire_sync(1, 50)`, thực hiện chuyển đổi `NV12 -> BGRA8` 100% trên GPU qua `D3d11Nv12Converter` vào render target cục bộ được gắn với `WGL_NV_DX_interop`, rồi gọi `release_sync(0)`.
  - Quy ước **mailbox non-blocking**: nếu Producer ghi đè khung mới lên slot mới trước khi WebRender đọc slot cũ, `GpuFrameRegistry::drain_superseded_by_token()` đẩy slot cũ sang `superseded` để trả khóa `1 -> 0` ngay lập tức (`acquire_sync(1, 0) -> release_sync(0)`).

## 2. Xử lý lỗi `HRESULT` thô & chống deadlock

1. **Không nuốt lỗi `WAIT_TIMEOUT` (`0x0000_0102`):** `acquire_sync()` kiểm tra giá trị `HRESULT` thực tế từ DXGI; nếu `WAIT_TIMEOUT` hoặc `WAIT_ABANDONED`, trả về `Err(MediaError::Decoder(...))` thay vì coi là `Ok(())`.
2. **Bảo toàn vòng lặp Producer:** Khi gặp `WAIT_TIMEOUT` trên slot hiện tại, `utility.rs` xoay `cursor = (cursor + 1) % ring.len()` và ngủ `8 ms` trước khi thử slot kế tiếp thay vì ngắt luồng phát video.
3. **Chống kẹt slot khi rớt khung (`DropLate` / `DropStaleGeneration`):** Bản vá Stage E trong `crates/helix-media/src/utility.rs` thu hồi ngay `key=1 -> key=0` cho mọi slot bị A/V sync bỏ qua để tránh làm cạn pool 3 slot.
4. **Giới hạn chờ phía Consumer:** `HelixMediaExternalImages::lock()` dùng `try_recv_timeout(50 ms)` trên `GLPlayerMsg::Lock` và gửi `GLPlayerMsg::Unlock` ngay sau khi cập nhật texture để không chặn luồng compositing của Servo/WebRender.
5. **Thứ tự khóa an toàn:** Không bao giờ giữ mutex của `GpuFrameRegistry` trong lúc gọi `IDXGIKeyedMutex::AcquireSync` hoặc thao tác WGL/D3D11, ngăn deadlock chéo giữa luồng sự kiện IPC và luồng render.

## 3. Kết quả kiểm thử đồng bộ thực tế

| Bài kiểm thử | Mục tiêu xác minh | Kết quả | Số liệu thực tế |
|---|---|---|---|
| `gpu_keyed_mutex_raw_hresult_timeout_and_stale_generation` | Bắt chính xác `WAIT_TIMEOUT` + thu hồi thế hệ cũ | **PASS** | `acquire_sync(1, 25)` trả `Err` chứa `"WAIT_TIMEOUT"`; `ring.busy_count() == 0` sau `release_retired`. |
| `gpu_handoffs_1000_and_resize_50_cycles` | Hiệu năng & an toàn 1.000 lượt handoff Producer↔Consumer | **PASS** | **`81.3 ms` / 1.000 handoffs** (~`0.081 ms`/lượt trong cùng tiến trình), `gpu_frames_presented=1000`, `in_use_slots=0`. |
| `gpu_device_recreation_10_and_adapter_mismatch` | Chặn ghép nối sai `adapter_luid` & tái tạo context | **PASS** | 10/10 chu kỳ tạo lại trên `luid=0xfee3`; từ chối `luid ^ 0x55AA_55AA`. |
| `gpu_utility_crash_recovery_20_and_bridge_isolation` | Đồng bộ khi tiến trình Producer bị kill đột ngột | **PASS** | 20/20 chu kỳ `crash_count` tăng đúng, `active_pool_count() == 0`, respawn không lỗi `os error 232`. |

## 4. Nhận xét & bước tiếp theo

- Tốc độ đồng bộ `~81.3 µs` cho mỗi lượt `acquire/release` + cập nhật registry ở chế độ Debug cho thấy `IDXGIKeyedMutex` hoàn toàn đáp ứng thoải mái khung hình `60 fps` (`16.67 ms`/frame).
- Lỗi `DropLate` được vá trong Stage E cũng là ứng viên chính cần kiểm tra lại trong Stage I với bản Release `thin-LTO` (kỳ vọng số frame trình diễn GUI trên clip 5–10s tăng vượt xa mức `4–5` frame của Stage D).
- Giai đoạn tiếp theo: **Stage F** — chuyển pipe SDDL sang `LogonSid`, thử loại bỏ `TokenUser` khỏi `RestrictedSids` và bổ sung probe chặn đọc `%USERPROFILE%`.

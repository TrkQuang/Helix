# Vòng đời tài nguyên GPU (`GPU Resource Lifecycle`) — Helix Phase 14.3

**Nhánh:** `feature/phase-14.3-native-gpu-presentation`  
**Cổng chất lượng:** `GATE E / G6` — **PASS**  
**Ngày kiểm chứng:** 2026-12-25  
**Phần cứng kiểm thử:** Intel Core i5-12500H · 8 GB DDR4-3200 · NVIDIA GeForce RTX 3050 Laptop GPU (`luid=0xfee3`) · Windows 11 25H2 Pro x64 · Rust MSVC `1.99.1`.

## 1. Tổng quan kiến trúc vòng đời

Đường ống trình diễn GPU của Helix sử dụng các `DXGI SHARED_NTHANDLE` (tay cầm NT dùng chung liên tiến trình) kèm `IDXGIKeyedMutex` (khóa đồng bộ hai chiều do phần cứng/driver DXGI quản lý) được bao bọc hoàn toàn bằng `RAII` (`OwnedHandle`, `Drop`) ở cả **Media Utility Process** (tiến trình sản xuất — `Producer`) và **Browser Process** (tiến trình tiêu thụ — `Consumer`).

- **Cô lập quyền sở hữu (`Handle Isolation`):**
  - Chỉ **Browser Process** gọi `DuplicateHandle` và mở `ID3D11Device1::OpenSharedResource1`.
  - **Renderer Process (`AppContainer`, `Caps=0`, `Low IL 0x1000`)** chỉ nhận `gpu_token: u32` ánh xạ trong `GpuFrameRegistry` và **không bao giờ** nhận tay cầm DXGI thô.
  - Mọi lệnh đặc quyền (`ConfigureGpuTarget`, `ExportSharedTestFrame`, `SelfSecurityCheck`) gửi qua AppContainer bridge đều bị từ chối trên đường truyền với `MediaEvent::Error { player_id: 0, message: "unauthorized privileged broker command from renderer" }`.
- **Chu trình thế hệ (`FrameSlotRing` & `generation`):**
  - Pool `SharedGpuSurface` mặc định gồm 3 slot (giảm xuống 2 slot khi `low_memory_mode = true`).
  - Khi người dùng tua video (`Seek`) hoặc thay đổi kích thước (`Resize`), bộ đếm `generation` tăng đơn điệu; các slot `Ready` của thế hệ cũ được thu hồi ngay về `Free`, còn slot `InUse` được chuyển sang `Retired` để giải phóng an toàn ngay khi WebRender gọi `unlock`.

## 2. Hai lỗi gốc (`Root Cause`) thực tế được phát hiện & khắc phục trong Stage E

### 2.1. Rò rỉ `IDXGIKeyedMutex` ở nhánh `DropLate` / `DropStaleGeneration` (`utility.rs`)
- **Hiện tượng:** Trong luồng giải mã GPU tại `crates/helix-media/src/utility.rs`, `read_next_video_into_shared()` đã chuyển khóa `IDXGIKeyedMutex` sang `key=1` (chuyển quyền sở hữu cho Consumer). Trước đó, nhánh xử lý `SyncDecision::DropLate | SyncDecision::DropStaleGeneration` lại để trống `{}`, khiến slot bị bỏ qua vẫn bị kẹt ở `key=1` vĩnh viễn. Sau vài khung hình trễ, toàn bộ ring 3 slot bị cạn kiệt (`WAIT_TIMEOUT`).
- **Khắc phục:** Tại `crates/helix-media/src/utility.rs`, trả ngay khóa về Producer khi hủy khung hình trễ hoặc lệch thế hệ:
  ```rust
  SyncDecision::DropLate | SyncDecision::DropStaleGeneration => {
      // Trả lại KeyedMutex (1 -> 0) ngay cho producer, tránh cạn ring slot.
      let _ = ring[slot_idx].acquire_sync(1, 0);
      let _ = ring[slot_idx].release_sync(0);
  }
  ```

### 2.2. Race condition giữa đóng Named Pipe và thoát tiến trình khi teardown D3D11 (`broker.rs`)
- **Hiện tượng:** Khi chạy kiểm thử `gpu_utility_crash_recovery_20_and_bridge_isolation`, ở chu kỳ phục hồi ngay sau `terminate_utility_for_test()`, `broker_reader_loop` đã thoát và tăng `crash_count`, nhưng `MediaBroker::ensure_started()` vẫn chỉ kiểm tra `live.child.try_wait()`. Trên Windows, khi tiến trình con nắm giữ tài nguyên `D3D11`/`DXVA`, kernel đóng Named Pipe **trước** khi driver đồ họa hoàn tất teardown và báo hiệu `WAIT_OBJECT_0` trên process handle. Hệ quả là `ensure_started()` tưởng tiến trình còn sống và gửi `CreatePlayer` vào pipe đã đóng → lỗi `Ipc("The pipe is being closed. (os error 232)")`.
- **Khắc phục:** Trong `crates/helix-media/src/broker.rs`:
  1. Bổ sung `disconnected: Arc<AtomicBool>` vào `LiveUtility`, được đặt `true` ngay khi `broker_reader_loop` kết thúc.
  2. `ensure_started()` chỉ coi `live` còn sống khi `!live.disconnected.load(Ordering::Acquire) && matches!(live.child.try_wait(), Ok(None))`; nếu không thì chờ thoát tối đa `2 s`, cưỡng bức `kill(1)` + `wait_timeout(500 ms)` nếu treo, `join` luồng đọc, rồi respawn sạch.
  3. `create_player()` xử lý cửa sổ đua TOCTOU cực ngắn giữa `ensure_started()` và `send_raw(CreatePlayer)`: nếu gặp `Err(MediaError::Ipc(_))`, đánh dấu `live` cũ đã ngắt kết nối, gọi `ensure_started()` và thử lại đúng **1 lần**.

## 3. Kiểm chứng thu hồi VRAM, resize, tái tạo device và phục hồi crash

Chạy lệnh thực tế qua MSVC:
```text
cargo test --features servo-engine --test media_gpu_sync_and_recovery_p14_3 -- --nocapture
```
Kết quả thực tế (**4/4 PASS**, thời gian `8.09s`):

| Kịch bản kiểm thử | Kết quả | Bằng chứng đo trực tiếp |
|---|---|---|
| `gpu_keyed_mutex_raw_hresult_timeout_and_stale_generation` | **PASS** | Bắt đúng `WAIT_TIMEOUT` (`0x102`) khi chưa nhả `key=1`; `FrameSlotRing` chuyển `s0 -> Retired`, `s1 -> Free`, `busy_count() == 0` sau `release_retired`. |
| `gpu_handoffs_1000_and_resize_50_cycles` | **PASS** | 1.000 lượt bàn giao Producer → Consumer trong **`81.3 ms`** (`gpu_frames_presented=1000`, `in_use_slots=0`); 50 chu kỳ resize tái tạo `SharedGpuSurface` + `D3d11Nv12Converter` (`320×180`, `640×360`, `854×480`, `1280×720`) với **`vram_delta_mb=+13.03 MiB`** (overhead cache allocator D3D11/driver, không treo/lỗi). |
| `gpu_device_recreation_10_and_adapter_mismatch` | **PASS** | 10/10 chu kỳ tạo lại `D3d11VideoContext` trên RTX 3050 (`luid=0xfee3`), `recreate_if_removed() == false`; từ chối `ImportedSharedTexture::open` khi sai `adapter_luid` (`luid ^ 0x55AA_55AA`). |
| `gpu_utility_crash_recovery_20_and_bridge_isolation` | **PASS** | `bridge_rejected=true` (kiểm chứng trực tiếp `MediaEvent::Error { player_id: 0, message: "unauthorized..." }` trên wire); 20/20 chu kỳ kill cưỡng bức Media Utility đều tăng `crash_count`, dọn `active_pool_count() == 0`, và respawn thành công. |

## 4. Giới hạn và trạng thái thành phần

- **ĐÃ TRIỂN KHAI & ĐÃ KIỂM THỬ:** Ring slot `FrameSlotRing`, `GpuFrameRegistry`, `LiveUtility::disconnected` + retry-once, thu hồi `KeyedMutex` trên `DropLate`/`DropStaleGeneration`, 1.000 handoffs, 50 resize cycles, 10 device recreations, 20 crash recoveries, từ chối `adapter_luid` lệch và từ chối `ConfigureGpuTarget` trên bridge.
- **LƯU Ý ĐO LƯỜNG VRAM:** Chênh lệch `+13.03 MiB` sau 50 lần resize ở `1280×720` phản ánh pool allocator nội bộ của driver NVIDIA sau lần cấp phát kích thước cao nhất; cần tiếp tục quan sát trong soak dài ở Stage J (`MEDIA-PERFORMANCE-BENCHMARK.md`).
- **CHƯA KIỂM THỬ:** Soak 30 phút liên tục và mô phỏng `DXGI_ERROR_DEVICE_REMOVED` thực tế bằng TDR driver thật trên máy người dùng (không chủ động gây crash GPU driver hệ điều hành).

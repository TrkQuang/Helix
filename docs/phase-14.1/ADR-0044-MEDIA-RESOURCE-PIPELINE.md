# ADR-0044 — Quản lý Tài nguyên, Bộ nhớ và Lộ trình Pipeline Video (Phase 14.1)

- **Trạng thái:** ĐÃ CHẤP NHẬN (Phase 14.1)
- **Ngày:** 2026-12-25
- **Nhánh:** `feature/phase-14.1-media-hardening`
- **Tài liệu liên quan:** `MEDIA-ZERO-COPY-READINESS.md`, `MEDIA-LIFECYCLE-STRESS-REPORT.md`, `MEDIA-AV-SYNC-REPORT.md`

---

## 1. Bối cảnh
Máy mục tiêu của Helix là laptop phổ thông **8 GB RAM đơn kênh** (i5-12500H, RTX 3050 Laptop 4 GB / Intel UHD). Pipeline media không được phép chiếm RAM khi không mở video/audio, phải có trần cứng ngăn tấn công DoS bộ nhớ từ container độc hại, và phải có cơ chế tái sử dụng buffer để giảm áp lực cấp phát `Vec<u8>`.

---

## 2. Quyết định kiến trúc
1. **Khởi tạo lười (*Lazy Spawn*):** `MediaBroker::new()` không spawn bất kỳ tiến trình nào. Tài nguyên Media Utility Process khi duyệt web bình thường = **0 MB Private Bytes**.
2. **Trần cứng hệ điều hành & giao thức:**
   - `WindowsJobObject` giới hạn `PROCESS_MEMORY_LIMIT = 512 MiB` và `ACTIVE_PROCESS_LIMIT = 1`.
   - `MAX_CONCURRENT_PLAYERS = 8` trên 1 tiến trình Media Utility.
   - `MAX_PENDING_READS = 64` trong `MemoryByteStream` (xóa sạch khi `Close()`).
   - `MAX_DRIFT_SAMPLES = 2048` trong `AvSyncClock` (thu hồi bộ nhớ thống kê cố định).
   - `FrameBufferPool` giữ số lượng slot giới hạn (`max_frame_pool_slots`) và xóa sạch khi `pause`/`stop`.
3. **Chính sách Đồng bộ A/V & Thu hồi Buffer:**
   - Đồng hồ chủ là âm thanh WASAPI (nếu có); không tạo bản sao frame vô hạn trên channel (queue hữu hạn `PLAYER_EVENT_QUEUE_BOUND = 16`).
   - Ghi nhận trung thực `avg`, `median`, `p95`, `max`, và `drift_slope_ms_per_s`.
4. **Chưa bật Zero-Copy ở Phase 14.1:**
   - Tiếp tục dùng CPU BGRA8 qua `Named Pipe` đã hardened trong Phase 14.1 để đảm bảo an toàn sandbox và ổn định với `Servo 0.9.0`.
   - Chuyển sang `DXGI SHARED_NTHANDLE` + `NV12` ở Phase 14.2 sau khi có thiết kế `DuplicateHandle` an toàn và external image hook cho WebRender.

---

## 3. Hạn chế được ghi nhận
- `IMFDXGIDeviceManager` và driver D3D11/MFT có thể giữ lại pool đệm nội bộ sau nhiều lần khởi tạo/hủy `IMFSourceReader` (đã quan sát dao động `+50.24 MB` qua 100 chu kỳ Debug). Cần theo dõi thêm bằng soak 5 phút Release và cân nhắc tái sử dụng hoặc recycle utility process định kỳ khi rảnh (`idle TTL`) ở Phase 14.2.

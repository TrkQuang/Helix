# ADR-0046 — Vòng đời Frame (`FrameSlotRing`), Tối ưu Pool & Shared `D3d11VideoContext`

- **Trạng thái:** ĐÃ CHẤP NHẬN (Phase 14.2)
- **Ngày:** 2026-12-25
- **Nhánh:** `feature/phase-14.2-zero-copy-media`
- **Tệp triển khai:** `crates/helix-media/src/{limits.rs, protocol.rs, utility.rs, wmf/decoder.rs}`

---

## 1. Bối cảnh
Ở Phase 14.1, workload **`5 mixed` (`1×1080p + 2×720p + 2×480p`)** chạm trần cứng **`512 MiB` Job Object** (`peak_priv = 511.75 MiB`) dẫn đến OOM bên trong Media Utility Process. Ba nguyên nhân gốc được phát hiện ở Stage A:
1. `WmfSourceDecoder::open()` tạo **1 `ID3D11Device` riêng cho mỗi player** (5 player = 5 driver heap D3D11/DXVA độc lập).
2. `utility.rs` chỉ tái sử dụng `frame.bgra` ở nhánh `DropLate`, bỏ qua nhánh `PresentNow`/`Wait` → liên tục cấp phát và hủy `3–8 MiB / frame`.
3. `MAX_FRAME_POOL_SLOTS = 4` giữ dư bộ nhớ đệm khi nhiều luồng chạy đồng thời.

## 2. Quyết định Thiết kế
1. **Giữ nguyên trần cứng `MEDIA_UTILITY_MEMORY_LIMIT_BYTES = 512 MiB`:** tuyệt đối không nâng lên `1 GiB` để che giấu vấn đề.
2. **Một `Arc<D3d11VideoContext>` dùng chung toàn tiến trình utility:**
   - Tạo lười khi có player đầu tiên; kiểm tra `check_device_removed()` trước khi cấp cho player mới (tự tái tạo nếu mất device).
   - Xóa sạch `shared_d3d = None` khi player cuối cùng đóng → giữ nguyên `0 MB` khi rảnh.
   - Bổ sung `unsafe impl Send + Sync for D3d11VideoContext` có chú thích `// SAFETY:` 6 điểm (đã bật `ID3D10Multithread::SetMultithreadProtected(true)` và toàn bộ luồng worker dùng COM MTA).
3. **Tái sử dụng buffer tức thì (`write_video_frame_borrowed`):**
   - Ghi trực tiếp `&[u8]` sang Named Pipe và gọi `decoder.recycle_frame_buffer(frame.bgra)` ngay sau đó trên cả `frame #0`, `seek_while_paused`, `Wait` và `PresentNow`.
4. **Hạ `MAX_FRAME_POOL_SLOTS` từ `4 → 2` (và `trim_pool_to(1)` khi `active_players > 2`).**
5. **Bổ sung máy trạng thái vòng đời `FrameSlotRing`:**
   - 6 trạng thái rõ ràng: `Free → Decoding → Ready → InUse → Presented → Free`, kèm `Retired` khi `advance_generation()` xảy ra lúc slot đang `InUse`.
   - Không ghi đè slot đang `InUse` và không hủy sớm tài nguyên đang đọc.

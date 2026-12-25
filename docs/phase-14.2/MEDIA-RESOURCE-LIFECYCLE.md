# Báo cáo Vòng đời Tài nguyên Media & Backpressure (Phase 14.2)

- **Ngày kiểm chứng:** 2026-12-25
- **Nhánh:** `feature/phase-14.2-zero-copy-media`
- **Tệp triển khai:** `crates/helix-media/src/limits.rs` (`FrameLifecycleState`, `FrameLifecycleSlot`, `FrameSlotRing`, `FrameBufferPool`)

---

## 1. Máy Trạng thái Vòng đời Slot Khung hình (`FrameSlotRing`)

```text
  [Free] ──acquire_for_decode()──> [Decoding] ──mark_ready()──> [Ready]
    ▲                                  │                           │
    │                     advance_generation()          mark_in_use()
    │                                  ▼                           ▼
    ├──────────────────────────── [Free] (stale)                [InUse]
    │                                                              │
    ├─────────────────── finish_present() ◄── [Presented] ◄────────┤
    │                                                              │
    └──── release_retired() ◄── [Retired] ◄── advance_generation()─┘
```

### Bảo đảm Chính sách
1. **Không tạo frame vô hạn:** số slot cứng `[1..=8]`, mặc định `MAX_FRAME_POOL_SLOTS = 2` (và `1` khi `active_players > 2`).
2. **Backpressure tường minh:** khi toàn bộ slot đều khác `Free`, `acquire_for_decode()` trả `None` và tăng bộ đếm `dropped_backpressure`.
3. **Bảo vệ slot đang đọc:** khi `Seek` gọi `advance_generation(new_gen)`, slot `Decoding`/`Ready` cũ thu hồi ngay (`dropped_stale++`), còn slot đang **`InUse`** chuyển sang **`Retired`** để không bị ghi đè hoặc hủy sớm trước khi consumer gọi `release_retired()`.
4. **Thu hồi khi tạm dừng / đóng tab:**
   - `Pause`: gọi `decoder.reclaim_idle_buffers()`.
   - `DestroyPlayer`: đóng `MemoryStreamHandle`, dừng thread `helix-media-p<id>`, join thread `helix-wasapi`, và nếu `players.is_empty()` thì hủy `shared_d3d = None`.
   - `Shutdown`: drain toàn bộ player, gửi `ShutdownAck`, đóng sạch utility process (`LEFTOVER=0`).

## 2. Bằng chứng Kiểm thử
- `media_memory_and_security_p14_2::frame_slot_ring_lifecycle_backpressure_and_generation_retire`: xác minh đủ chuyển trạng thái `Decoding → Ready → InUse → Retired → Free`, backpressure drop, stale drop và `busy_count == 0`.
- `media_d3d11_shared_texture::producer_consumer_stress_and_texture_lifecycle_1000`: 1.000 chu kỳ create/acquire/release/import/drop **`vram_delta = -6.37 MB`** (không rò rỉ VRAM/handle).

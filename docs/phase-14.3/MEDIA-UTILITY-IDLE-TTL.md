# Cơ chế thu hồi Media Utility rảnh theo `idle_ttl` — Helix Phase 14.3

**Nhánh:** `feature/phase-14.3-native-gpu-presentation`  
**Cổng chất lượng:** `GATE H / G9` — **PASS**  
**Ngày kiểm chứng:** 2026-12-25  

## 1. Mục tiêu thiết kế

Trên máy tính `8 GB RAM` (mục tiêu phần cứng của Helix), giữ tiến trình **Media Utility Process** sống vô thời hạn sau khi người dùng đã đóng toàn bộ tab video gây lãng phí `~100–130 MiB` Private Bytes và driver heap D3D11/DXVA. Ngược lại, tắt quá sớm hoặc khi còn frame/handle đang sử dụng sẽ gây giật hình hoặc race condition.

## 2. Cơ chế hoạt động (`crates/helix-media/src/broker.rs`)

- **Ngưỡng mặc định:** `DEFAULT_IDLE_TTL = 15 s` (có thể cấu hình qua `MediaBroker::set_idle_ttl()`).
- **Khởi tạo lười (`Lazy Watchdog`):** Luồng nền `helix-media-idle-wd` **chỉ** được sinh ra khi `live` chuyển từ `None -> Some` và tự thoát ngay khi `live` về `None`. Khi mới mở trình duyệt ở trạng thái nghỉ (0 video), hệ thống tạo **0 tiến trình Media Utility** và **0 luồng watchdog**.
- **5 bất biến hoạt động (`all_idle_invariants_hold`):** Quá trình thu hồi **chỉ** xảy ra khi cả 5 điều kiện đồng thời đúng liên tục trong suốt `>= idle_ttl`:
  1. `players.is_empty()` — không còn player nào đang mở.
  2. `pending_commands == 0` — không còn lệnh IPC nào đang ghi dở (bảo vệ bằng RAII `PendingGuard`).
  3. `gpu_registry.active_pool_count() == 0` — không còn pool `DXGI SHARED_NTHANDLE` sống.
  4. `gpu_registry.in_use_slot_count() == 0` — không còn slot nào WebRender đang giữ (`InUse`).
  5. `caps_waiters`, `self_sec_waiters` và `shared_frame_waiters` đều rỗng.
- **Thu hồi nguyên tử & không deadlock:**
  - Khi đủ `>= idle_ttl`, watchdog khóa `inner`, **kiểm tra lại cả 5 bất biến lần hai**, lấy quyền sở hữu `live.take()`, dọn `gpu_registry.clear_all()`, xóa `utility_proc_handle`, tăng `recycle_count`, rồi **nhả khóa** trước khi gửi `MediaCommand::Shutdown`.
  - Chờ thoát êm tối đa `1.500 ms`; nếu treo mới cưỡng bức `kill(1)` + `wait_timeout(500 ms)` và `join` `reader_thread`.

## 3. Kết quả kiểm thử (`media_idle_ttl_p14_3`)

Chạy thực tế trên MSVC Debug (`1.70s`): **4/4 PASS**:

| Bài kiểm thử | Kết quả | Bằng chứng thực tế |
|---|---|---|
| `idle_startup_zero_spawn_and_zero_bytes` | **PASS** | `idle_ttl = 15s`, `running=false`, `spawn_count=0`, `recycle_count=0`, `utility_private_bytes=0`. |
| `recycle_after_close_and_immediate_reopen` | **PASS** | `STAGE_H_RECYCLE_REOPEN_OK pid1=8728 pid2=10776 recycles=1`; sau recycle `utility_private_bytes == 0`, mở lại spawn `pid2` thành công (`spawn_count=2`). |
| `active_player_never_interrupted_past_ttl` | **PASS** | Player giữ mở `1.100 ms` (> `3.6×` TTL `300 ms`) giữ nguyên `pid=16540`, `recycle_count=0`, vẫn giải mã frame; sau khi đóng tự thu hồi (`recycles=1`). |
| `crash_during_ttl_recovers_cleanly` | **PASS** | `STAGE_H_CRASH_DURING_TTL_OK`; crash trước/trong TTL tăng `crash_count`, mở lại player mới thành công và `shutdown()` sạch. |

## 4. Ghi chú & giới hạn

- **ĐÃ TRIỂN KHAI & ĐÃ KIỂM THỬ:** Toàn bộ 5 bất biến, lazy watchdog, RAII `PendingGuard`, kiểm chứng 4/4 tình huống lifecycle.
- **Lưu ý thực thi kiểm thử:** Ở lần chạy đầu, hai test song song (`recycle_after_close_and_immediate_reopen` và `active_player_never_interrupted_past_ttl`) cùng ghi vào một file tạm `tiny.mp4` gây lỗi `0x80070020` từ `MFCreateSinkWriterFromURL`; đã tách thư mục tạm theo `tag + pid` để đảm bảo cách ly hoàn toàn.

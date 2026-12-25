# Báo cáo Bảo mật IPC & Fuzz Testing (Phase 14.1)

- **Ngày xác minh:** 2026-12-25
- **Nhánh:** `feature/phase-14.1-media-hardening` @ `7e16f37`
- **Tệp liên quan:** `crates/helix-media/src/pipe.rs`, `protocol.rs`, `utility.rs`, `broker.rs`, `wmf/memory_stream.rs`, `tests/media_hardening_security.rs`, `tests/media_poc_integration.rs`

---

## 1. Kiến trúc Kênh IPC Hai Pipe Một Chiều
Để tránh deadlock đọc/ghi đồng thời trên pipe đồng bộ (đã khắc phục ở Phase 14.0), mỗi phiên sử dụng **2 Named Pipe một chiều tách biệt**:
- `{base}-cmd`: Browser/Client ghi, Server đọc (`PIPE_ACCESS_INBOUND`).
- `{base}-evt`: Server ghi, Browser/Client đọc (`PIPE_ACCESS_OUTBOUND`).

| Tầng bảo vệ | Triển khai Phase 14.1 |
|---|---|
| **SDDL Utility Pipe** | `D:(A;;GA;;;OW)(A;;GA;;;SY)S:(ML;;NW;;;LW)` (owner + SYSTEM + nhãn Low Mandatory Label để tiến trình Low IL kết nối được) |
| **SDDL AppContainer Bridge** | `D:(A;;GA;;;OW)(A;;GA;;;SY)(A;;GRGW;;;<exact-AC-SID>)S:(ML;;NW;;;LW)` (chỉ đúng 1 SID `AppContainer`) |
| **Xác thực ngang hàng** | Token CSPRNG 32 byte (`BCryptGenRandom`), so sánh thời gian hằng số (`constant_time_eq_token`) |
| **Chống *pipe squatting*** | `connect_dual_pipe_verified` gọi **`GetNamedPipeServerProcessId`** trên **cả 2 pipe** (`-cmd` và `-evt`), bắt buộc khớp đúng `utility_pid` vừa tạo trước khi gửi `AuthHello` |
| **Chống *replay* `AuthHello`** | Nhận `AuthHello` lần 2 sau khi đã xác thực sẽ trả lỗi và **đóng session ngay** (exit code khác 0) |
| **Ràng buộc payload** | Kiểm tra header length trước khi cấp phát (`<= MAX_FRAME_MSG_BYTES`), kiểm tra `player_id != 0` trên mọi lệnh player, từ chối duplicate live `CreatePlayer`, kiểm tra `is_finite()` cho float, kiểm tra kích thước video `0 < w,h <= giới hạn 4K` |
| **Giới hạn `pending_reads`** | `MemoryByteStream` giới hạn `MAX_PENDING_READS = 64` và xóa sạch khi `Close()` (khắc phục `F-05`) |
| **Định dạng đóng gói** | `[u32 LE payload_len][u8 tag][payload_bytes...]`, kiểm tra `cur.finish()` từ chối trailing garbage bytes |

---

## 2. Kết quả Kiểm thử Phủ định (Security Negative Tests)

| Kịch bản tấn công / đầu vào xấu | Kết quả mong đợi | Kết quả thực tế | Trạng thái |
|---|---|---|---|
| Sai token `AuthHello` (flip byte đầu) | `AuthAck(ok=false)` + thoát khác 0 | Đúng (`unauthorized media IPC peer`) | **PASS** |
| **Replay `AuthHello` lần 2** | Báo lỗi + ngắt kết nối + thoát khác 0 | `Ok(Error { player_id: 0, message: "duplicate AuthHello rejected; closing session" })`, exit non-zero | **PASS** |
| **Header frame vượt giới hạn (`16,781,312 > 1,048,608`)** | Từ chối trước khi cấp phát | Đúng (`media limit exceeded for ipc_frame_bytes`) | **PASS** |
| **Raw opcode không hợp lệ (`0xFE` / `0xFF`)** | Từ chối an toàn | Đúng (`unknown command tag 0xfe`) | **PASS** |
| **`player_id == 0`** (`Play`, `PushData`, `DestroyPlayer`) | `decode_command` trả `Err` | Từ chối 100% | **PASS** |
| **Duplicate live `CreatePlayer` cùng `player_id`** | Trả `MediaEvent::Error`, không crash utility | `duplicate player_id 1 already exists`, PID giữ nguyên | **PASS** |
| **`Seek(NaN)` và `SetVolume(+Inf)`** | `decode_command` trả `Err` | Từ chối 100% | **PASS** |
| **`VideoFrame` `0×0` và `8192×4320`** | `decode_event` trả `Err` | Từ chối 100% | **PASS** |
| **Vượt `MAX_CONCURRENT_PLAYERS` (8)** | Trả lỗi `limit exceeded`, không OOM | Đúng | **PASS** |
| **Payload cắt cụt (`truncated Play`) / rỗng** | `decode_command` trả `Err` | Từ chối 100% | **PASS** |

---

## 3. Fuzz Testing Xác định (Deterministic Protocol Fuzzing)
- **Bộ kiểm thử:** `media_hardening_security::deterministic_ipc_protocol_fuzz_2500_inputs_zero_panics`
- **Nguồn sinh:** PRNG `Xorshift64(0x1410_CAFE_BABE_1337)` — **2.500 input** kết hợp byte ngẫu nhiên (0..512 B), bit-flip 1–4 bit trên lệnh/event hợp lệ, và cắt cụt ngẫu nhiên.
- **Kết quả thực tế:** `FUZZ_2500_OK: cmd_accepted=267 evt_accepted=200` — **0 panic, 0 UB, 0 OOM, 0 treo**.

---

## 4. Hạn chế còn tồn tại
- Chưa chạy fuzzing dài hạn ngoài tiến trình bằng `cargo-fuzz` / `libFuzzer` (hiện là deterministic fuzzing 2.500 input tích hợp sẵn trong `cargo test`).
- Vẫn dùng `Named Pipe` sao chép pixel qua user-mode (chưa hỗ trợ truyền DXGI shared handle — xem `MEDIA-ZERO-COPY-READINESS.md`).

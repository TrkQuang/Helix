# Stage A — Báo cáo Audit Bảo mật & Kiến trúc Media (Phase 14.0 → 14.1)

- **Ngày audit:** 2026-12-25
- **Nhánh:** `feature/phase-14.1-media-hardening`
- **Baseline xuất phát:** `feature/phase-14.0-media-foundation` @ `3db8e9e` (`b24da4c → b0b3b73 → 3db8e9e`)
- **Working tree lúc audit:** Sạch (`nothing to commit, working tree clean`)
- **Lưu ý về `main`:** `main` (`91a7a5e`) đã merge `3db8e9e` ở cuối phiên trước nhưng **không** bị sửa đổi trong Phase 14.1. Nhánh `feature/phase-14.1-media-hardening` tách trực tiếp từ `3db8e9e`.

---

## 1. Tóm tắt kiến trúc hiện tại (Trước khi harden)

- **Browser Process (`helix-servo.exe`):** Sở hữu `MediaBroker` (khởi tạo lười — *lazy spawn*, 0 MB RAM khi không mở media), quản lý renderer `AppContainer` (`Caps=0`, `Low 0x1000`, `InJob=True`, `StrictHandle=True`, `NoChildProc=True`).
- **Renderer Process (`--content-process`):** Chạy `Servo 0.9.0` trong zero-capability `AppContainer`, giao tiếp media qua ống pipe đặt tên (*Named Pipe*) 2 chiều riêng biệt một chiều (`-cmd` / `-evt`) `\\.\pipe\helix-media-ac-*` có SDDL `D:(A;;GA;;;OW)(A;;GA;;;SY)(A;;GRGW;;;<exact-AC-SID>)S:(ML;;NW;;;LW)` + token ngẫu nhiên mật mã 32 byte (`BCryptGenRandom`).
- **Media Utility Process (`--media-process`):** Chạy `IMFSourceReader` (Windows Media Foundation), `D3d11VideoContext` (`IMFDXGIDeviceManager`, DXVA `hw=true`), và `WasapiAudioOutput` trên thread `helix-wasapi` riêng biệt. Dữ liệu media đi hoàn toàn qua `MemoryByteStream` trong RAM (không ghi/đọc file media từ đĩa).

---

## 2. Kiểm kê `unsafe` Rust (`crates/helix-media` & `crates/helix-servo-shell`)

| Crate / File | Số khối `unsafe { ... }` | Phạm vi | Đánh giá |
|---|---:|---|---|
| `crates/helix-servo-shell/src/**` | **0** | `#![forbid(unsafe_code)]` | **An toàn (giữ nguyên)** |
| `crates/helix-media/src/{broker,clock,codec,error,limits,protocol,utility,lib}.rs` | **0** | Logic IPC, giới hạn, clock, broker | **An toàn** |
| `crates/helix-media/src/pipe.rs` | 9 | `BCryptGenRandom`, `ConvertStringSecurityDescriptorToSecurityDescriptorW`, `CreateNamedPipeW`, `LocalFree`, `ConnectNamedPipe`, `GetNamedPipeClientProcessId`, `CreateFileW`, `OwnedHandle` | Cần thêm `GetNamedPipeServerProcessId` |
| `crates/helix-media/src/wasapi.rs` | 12 | COM MTA `CoInitializeEx`/`CoUninitialize`, `IMMDeviceEnumerator`, `IAudioClient`, `IAudioRenderClient`, `IAudioClock`, `CoTaskMemFree` | Tuân thủ `GetBuffer`/`ReleaseBuffer` cân bằng; `Drop` dừng client trước khi `CoUninitialize` |
| `crates/helix-media/src/wmf/mod.rs` | 5 | `CoInitializeEx`, `MFStartup(MFSTARTUP_NOSOCKET)`, `MFShutdown`, `CoUninitialize` | Đúng thứ tự RAII |
| `crates/helix-media/src/wmf/d3d11.rs` | 7 | `D3D11CreateDevice`, `SetMultithreadProtected`, `MFCreateDXGIDeviceManager`, `ResetDevice`, `GetAdapter`, `QueryVideoMemoryInfo` | An toàn vòng đời |
| `crates/helix-media/src/wmf/decoder.rs` | 9 | `IMFSourceReader`, `SetCurrentPosition`, `ReadSample`, `IMFMediaBuffer::Lock`/`Unlock`, `IMFMediaType` | Cân bằng `Lock`/`Unlock`; ép alpha=`0xFF` |
| `crates/helix-media/src/wmf/memory_stream.rs` | 6 | `#[implement(IMFByteStream)]`, `copy_nonoverlapping`, `MFCreateAsyncResult`, `MFInvokeCallback`, `SetStatus`/`GetStatus` | Có rủi ro nhỏ khóa map bằng `as_raw()` (F-05) |
| `crates/helix-media/src/wmf/probe.rs` | 2 | `MFTEnumEx`, `CoTaskMemFree` | Giải phóng đúng từng COM ptr rồi `CoTaskMemFree` |
| `crates/helix-media/src/wmf/synth.rs` | 6 | `IMFSinkWriter`, `MFCreateMemoryBuffer`, `WriteSample` | Chỉ dùng tạo fixture test hợp pháp |
| **Tổng cộng** | **56** | **0 `transmute`, 0 runtime `.unwrap()`** | Chỉ 4 `.expect()` sau `self.take(n)?` trong `protocol.rs` |

---

## 3. Các phát hiện bảo mật & độ tin cậy cần khắc phục (Stage B & C)

| Mã | Mức độ | Khu vực | Mô tả phát hiện | Trạng thái ở 14.0 | Kế hoạch xử lý ở 14.1 |
|---|---|---|---|---|---|
| **F-01** | **CAO** | `broker.rs:289` | Media Utility Process đang chạy bằng token **Medium IL** mặc định của người dùng (mặc dù có Job Object + `StrictHandle` + `NoChildProc` + `MFSTARTUP_NOSOCKET`). | **CHƯA XỬ LÝ** | Tạo `crates/helix-media/src/sandbox.rs`: sinh **Restricted Token (`DISABLE_MAX_PRIVILEGE`) + Low Integrity Level (`S-1-16-4096`)** bằng `CreateProcessAsUserW` theo nguyên tắc **fail-closed** (nếu không tạo được sandbox thì từ chối chạy, không fallback Medium IL). |
| **F-02** | **TRUNG BÌNH** | `pipe.rs:143` | Ống pipe giữa Browser ↔ Media Utility chưa gắn nhãn **Low Mandatory Label `S:(ML;;NW;;;LW)`**, nên tiến trình Low-IL sẽ không mở được pipe do *Mandatory Integrity Control* chặn. | **CHƯA XỬ LÝ** | Thêm `S:(ML;;NW;;;LW)` vào SDDL của utility pipe (`D:(A;;GA;;;OW)(A;;GA;;;SY)S:(ML;;NW;;;LW)`), giữ nguyên `OW`/`SY`. |
| **F-03** | **TRUNG BÌNH** | `broker.rs:300` | `MediaBroker` chưa xác minh **`GetNamedPipeServerProcessId`** sau khi `connect_dual_pipe` khớp đúng `utility_pid` vừa spawn (nguy cơ *pipe squatting* cục bộ). | **CHƯA XỬ LÝ** | Kiểm tra `server_pid == utility_pid` ở **cả** `-cmd` và `-evt` pipe trước khi gửi `AuthHello`; sai PID thì kill ngay và báo lỗi `Unauthorized`. |
| **F-04** | **TRUNG BÌNH** | `utility.rs:175` | Khi nhận `AuthHello` trùng lặp (dấu hiệu replay) hoặc lỗi opcode sau khi xác thực, `utility.rs` gửi `Error` nhưng tiếp tục giữ vòng lặp (đối với `AuthHello` trùng lặp). Ngoài ra `protocol.rs` chưa từ chối `player_id == 0` trên lệnh player. | **CHƯA XỬ LÝ** | Đóng kết nối ngay khi gặp `AuthHello` trùng lặp; từ chối `player_id == 0` trên mọi lệnh player; trả lỗi rõ ràng khi tạo `CreatePlayer` trùng ID đang tồn tại; bổ sung `DestroyAck` để chờ dọn dẹp đồng bộ. |
| **F-05** | **THẤP** | `memory_stream.rs:215` | `pending_reads` trong `MemoryByteStream` khóa theo `async_res.as_raw() as usize`. Nếu caller hủy không gọi `EndRead`, entry có thể tích tụ nhẹ. | **CHƯA XỬ LÝ** | Giới hạn kích thước `pending_reads` (ví dụ `MAX_PENDING_READS = 64`) và xóa sạch khi `Close()`/`abort()`. |
| **F-06** | **THẤP** | `clock.rs` / `utility.rs` | `AvSyncClock` chỉ lưu `sum_abs_drift_ms` và `max_abs_drift_ms`, chưa lưu mẫu thực để tính **Median** / **P95** / **drift slope**, và chưa xả frame cũ tồn đọng trong channel khi `Seek`. | **CHƯA XỬ LÝ** | Bổ sung bộ thu mẫu có giới hạn (tối đa `2048` mẫu) để tính Median/P95/Max chính xác; xả frame cũ trên `SeekDone` ở client/backend; kiểm chứng audio dừng hẳn ngay sau `Stop`/`DestroyPlayer`. |
| **F-07** | **THÔNG TIN** | `broker.rs` | `Command::spawn()` trên Windows mặc định có thể kế thừa handle từ cha nếu không dùng `STARTUPINFOEXW` + `bInheritHandles = FALSE`. | **CHƯA XỬ LÝ** | `spawn_restricted_media_process()` đặt tường minh `bInheritHandles = FALSE` và truyền environment tối thiểu (`SystemRoot`, `WINDIR`, `LOCALAPPDATA`, `TEMP`, `TMP`). |
| **F-08** | **THÔNG TIN** | `crates/helix-media` | Unit tests nội bộ trong `crates/helix-media/src/` chưa chạy qua `cargo test -p helix-media` vì Cargo không cho workspace member nằm ngoài cây thư mục `crates/helix-servo-shell`. | **CHƯA XỬ LÝ** | Bổ sung test fuzz/protocol/limits/clock đầy đủ trong `crates/helix-servo-shell/tests/media_hardening_security.rs` (gọi API public của `helix_media`) để thực thi 100% trong CI. |

---

## 4. Kết luận Stage A
- Đã hoàn tất kiểm tra baseline Git, inventory `unsafe`, audit IPC, audit vòng đời process và xác định rõ **8 phát hiện** (`F-01`–`F-08`), trong đó `F-01` (Media Utility sandbox Low-IL Restricted Token) và `F-02`/`F-03`/`F-04` (IPC hardening) là ưu tiên cao nhất ở Stage B & C.
- Đã kiểm tra công cụ trên host: **Brave Stable `159.1.101.68`** có sẵn tại `C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe`; `python.exe` (`3.13.17`) có sẵn; `ffmpeg`/`ffprobe` **không** cài trên host.

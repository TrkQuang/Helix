# Stage A & J — Báo cáo Audit Bảo mật, `unsafe` Rust & Khắc phục (Phase 14.0 → 14.1)

- **Ngày cập nhật sau hardening:** 2026-12-25
- **Nhánh:** `feature/phase-14.1-media-hardening`
- **Baseline xuất phát:** `feature/phase-14.0-media-foundation` @ `3db8e9e` (`b24da4c → b0b3b73 → 3db8e9e`)
- **Commit triển khai hardening:** `9e16d75` (sandbox + IPC), `7e16f37` (codec validation + security/fuzz + 100-cycle stress)
- **Lưu ý về `main`:** `main` (`91a7a5e`) và các nhánh phase trước **không** bị sửa đổi trong Phase 14.1.

---

## 1. Kiến trúc Media Sau Hardening (Phase 14.1)

- **Browser Process (`helix-servo.exe`):** Sở hữu `MediaBroker` (khởi tạo lười — *lazy spawn*, 0 MB RAM khi không phát media), quản lý Renderer `AppContainer` (`Caps=0`, `Low 0x1000`, `InJob=True`, `StrictHandle=True`, `NoChildProc=True`).
- **Renderer Process (`--content-process`):** Chạy `Servo 0.9.0` trong zero-capability `AppContainer`, giao tiếp media qua cặp pipe một chiều (`-cmd` / `-evt`) `\\.\pipe\helix-media-ac-*` với SDDL `D:(A;;GA;;;OW)(A;;GA;;;SY)(A;;GRGW;;;<exact-AC-SID>)S:(ML;;NW;;;LW)` + token 32 byte (`BCryptGenRandom`).
- **Media Utility Process (`--media-process`):** Chạy dưới **Restricted Token (`DISABLE_MAX_PRIVILEGE | LUA_TOKEN`, `RestrictedSids = [S-1-5-12, S-1-1-0, S-1-5-32-545, TokenUser]`, `TokenIsRestricted=true`) + Low Integrity Level (`S-1-16-4096`) + `WindowsJobObject` (`KILL_ON_JOB_CLOSE | ACTIVE_PROCESS_LIMIT=1 | 512 MiB | UI restrictions`) + `bInheritHandles=FALSE` + minimal env**. Kiểm chứng kernel **fail-closed** trước lệnh đầu tiên. Dữ liệu media đi qua `MemoryByteStream` trong RAM (`MAX_PENDING_READS=64`).

---

## 2. Kiểm kê `unsafe` Rust Sau Hardening (Stage J)

Kết quả quét thực tế trực tiếp trên mã nguồn (`Select-String`):

| Crate / File | Số khối `unsafe` trước 14.1 | Số khối `unsafe` sau 14.1 | Phạm vi | Đánh giá |
|---|---:|---:|---|---|
| `crates/helix-servo-shell/src/**` | **0** | **0** | `#![forbid(unsafe_code)]` | **An toàn (giữ nguyên)** |
| 18 crate gốc trong root workspace | **0** *(không sửa đổi)* | **0** | Untouched từ `3db8e9e` | **An toàn (giữ nguyên)** |
| `crates/helix-media/src/{broker,clock,codec,error,limits,protocol,utility,lib}.rs` | **0** | **0** | Logic IPC, limits, clock, broker | **An toàn** |
| `crates/helix-media/src/pipe.rs` | 9 | **10** | +1 cho `GetNamedPipeServerProcessId` | Đã kiểm chứng |
| `crates/helix-media/src/sandbox.rs` *(mới)* | — | **26** | `CreateRestrictedToken`, `GetTokenInformation(TokenUser)`, `SetTokenInformation(Low IL)`, `CreateProcessAsUserW`, `CreateJobObjectW`, `AssignProcessToJobObject`, `GetProcessMemoryInfo`, `GetProcessTimes`, `OpenProcess` probe, `OwnedSid` (`LocalFree`) | Đã bọc RAII (`OwnedHandle`, `OwnedSid`), `Vec<u64>` căn chỉnh 8 byte |
| `crates/helix-media/src/wasapi.rs` | 12 | **12** | COM MTA `IAudioClient` / `IAudioRenderClient` / `IAudioClock` | Cân bằng `GetBuffer`/`ReleaseBuffer` |
| `crates/helix-media/src/wmf/mod.rs` | 5 | **5** | `CoInitializeEx`, `MFStartup(MFSTARTUP_NOSOCKET)` | Đúng thứ tự RAII |
| `crates/helix-media/src/wmf/d3d11.rs` | 7 | **7** | `D3D11CreateDevice`, `IMFDXGIDeviceManager`, `QueryVideoMemoryInfo` | An toàn vòng đời |
| `crates/helix-media/src/wmf/decoder.rs` | 9 | **9** | `IMFSourceReader`, `Lock`/`Unlock`, `SetCurrentPosition` | Cân bằng `Lock`/`Unlock` |
| `crates/helix-media/src/wmf/memory_stream.rs` | 6 | **6** | `#[implement(IMFByteStream)]`, `MFCreateAsyncResult`, `MFInvokeCallback` | Đã chặn `pending_reads <= 64` |
| `crates/helix-media/src/wmf/probe.rs` | 2 | **2** | `MFTEnumEx`, `CoTaskMemFree` | Giải phóng đúng từng COM ptr |
| `crates/helix-media/src/wmf/synth.rs` | 6 | **6** | `IMFSinkWriter` (chỉ tạo fixture test hợp pháp) | Cô lập |
| **Tổng `crates/helix-media`** | **56** | **83** | **0 `transmute`, 0 runtime `.unwrap()`** | Tất cả cô lập trong 9 file FFI |

---

## 3. Trạng thái Khắc phục 8 Phát hiện (`F-01`–`F-08`)

| Mã | Mức độ | Khu vực | Trạng thái 14.1 | Bằng chứng kiểm chứng |
|---|---|---|---|---|
| **F-01** | **CAO** | `sandbox.rs` / `broker.rs` | **ĐÃ KHẮC PHỤC & KIỂM THỬ** | `il=0x1000`, `restricted=true`, `in_job=true`, `enabled_privs=["SeChangeNotifyPrivilege"]` (`media_hardening_security`) |
| **F-02** | **TRUNG BÌNH** | `pipe.rs` | **ĐÃ KHẮC PHỤC & KIỂM THỬ** | SDDL utility pipe gắn `S:(ML;;NW;;;LW)`; kết nối Low-IL thành công cả Debug & test |
| **F-03** | **TRUNG BÌNH** | `pipe.rs` / `broker.rs` | **ĐÃ KHẮC PHỤC & KIỂM THỬ** | `connect_dual_pipe_verified` kiểm `GetNamedPipeServerProcessId` trên cả `-cmd` và `-evt` khớp `utility_pid` |
| **F-04** | **TRUNG BÌNH** | `protocol.rs` / `utility.rs` | **ĐÃ KHẮC PHỤC & KIỂM THỬ** | Replay `AuthHello` bị ngắt & exit khác 0; `player_id==0` bị từ chối; duplicate `CreatePlayer` bị từ chối; bổ sung `PlayerDestroyed` |
| **F-05** | **THẤP** | `wmf/memory_stream.rs` | **ĐÃ KHẮC PHỤC** | Giới hạn `MAX_PENDING_READS = 64` và xóa sạch trong `Close()` |
| **F-06** | **THẤP** | `clock.rs` / `utility.rs` | **ĐÃ KHẮC PHỤC & KIỂM THỬ** | Bộ mẫu giới hạn `MAX_DRIFT_SAMPLES = 2048` tính Median, P95, Max và drift slope (ms/s) |
| **F-07** | **THÔNG TIN** | `sandbox.rs` | **ĐÃ KHẮC PHỤC & KIỂM THỬ** | `CreateProcessAsUserW` đặt tường minh `bInheritHandles = FALSE` + minimal env (`SystemRoot`, `WINDIR`, `LOCALAPPDATA`, `TEMP`, `TMP`) |
| **F-08** | **THÔNG TIN** | `tests/media_hardening_security.rs` | **ĐÃ KHẮC PHỤC & KIỂM THỬ** | Fuzz 2.500 input, test limits/clock/pool/protocol đều chạy trực tiếp qua MSVC `cargo test --features servo-engine` |

---

## 4. Rủi ro còn lại (Honest Disclosure)
- `RestrictedSids` của Media Utility chứa `TokenUser` (nhằm tương thích pipe owner-only và D3D11/DXVA/WASAPI); do đó quyền **đọc** một số file do chính user sở hữu chưa bị cô lập mạnh bằng `AppContainer`. Quyền **ghi** lên Medium/High IL, **mở handle cha**, và **tạo process con** đều đã xác nhận bị chặn.
- Đường video frame vẫn sao chép CPU BGRA8 qua pipe (chưa zero-copy — xem `MEDIA-ZERO-COPY-READINESS.md`).

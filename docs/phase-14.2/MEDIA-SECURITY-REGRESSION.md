# Stage J & N — Báo cáo Hồi quy Bảo mật, Audit `TokenUser` & Audit `unsafe` Rust (Phase 14.2)

- **Ngày kiểm toán:** 2026-12-25
- **Nhánh:** `feature/phase-14.2-zero-copy-media`

---

## 1. Bảo toàn Toàn bộ Ranh giới Bảo mật Phase 13.2–14.1
- **Renderer Process:** Zero-capability **`AppContainer`** (`Caps=0`, `Low IL 0x1000`, `InJob=True`, `StrictHandle=True`, `NoChildProc=True`).
- **Media Utility Process:** **Restricted Token (`DISABLE_MAX_PRIVILEGE | LUA_TOKEN`, `TokenIsRestricted=true`) + Low IL (`0x1000`) + Job Object (`512 MiB`, `ACTIVE_PROCESS_LIMIT=1`) + `bInheritHandles=FALSE`**.
- **IPC:** Dual unidirectional Named Pipes, `S:(ML;;NW;;;LW)`, `GetNamedPipeServerProcessId`, CSPRNG 32 byte, chặn replay `AuthHello`, chặn `player_id==0`, chặn duplicate `CreatePlayer`, chặn `ExportSharedTestFrame`/`SelfSecurityCheck` từ Renderer bridge.

---

## 2. Phân tích Chuyên sâu 8 Điểm Về `TokenUser` Trong `RestrictedSids`

1. **Vì sao cần thiết?** `CreateRestrictedToken` chỉ đặt `TokenIsRestricted = TRUE` khi `RestrictedSids` không rỗng. Đồng thời pipe utility đặt DACL `D:(A;;GA;;;OW)(A;;GA;;;SY)` (chỉ Owner/SYSTEM), và D3D11/COM/DXVA/WASAPI trên Windows 11 cần tra cứu khóa user-class / shader cache.
2. **Quyền nào được tạo ra?** Windows thực hiện 2 lượt kiểm tra ACL (primary SIDs và `RestrictedSids`). Có `TokenUser` khiến lượt 2 vẫn khớp ACE cấp quyền **đọc** của chính user.
3. **Có bị ghi trái phép không?** **KHÔNG.** Mandatory Integrity Control (Low IL `S-1-16-4096`) cưỡng chế `NO_WRITE_UP`, đã chứng minh bằng `SelfSecurityProbe`: ghi `C:\Windows\Temp`, ghi `%USERPROFILE%`, `OpenProcess(PROCESS_ALL_ACCESS, browser_pid)`, và `cmd.exe` đều **bị chặn 100%**.
4. **Có thể dùng brokered access thay thế không?** Có ở Phase 14.3+ bằng cách chuyển sang `LogonSid` duy nhất (`S-1-5-5-X-Y`) cho Named Pipe + tách riêng audio/GPU broker.
5. **Ảnh hưởng tới D3D11 Shared Resource?** Chỉ cho phép `CreateSharedHandle` / `OpenSharedResource1` khi Broker đã nhân bản NT handle qua `DuplicateHandle` và xác minh `adapter_luid`.
6. **Ảnh hưởng tới WASAPI?** WASAPI hoạt động ổn định trong `TokenUser + Low IL` (`Stop()+Reset()` + `IAudioClock`).
7. **Ảnh hưởng tới Named Pipe?** Nếu loại bỏ `TokenUser`, bắt buộc thay `OW` trên SDDL pipe bằng exact `LogonSid`.
8. **Có làm tăng quyền không cần thiết?** **Thừa nhận trung thực:** Quyền **đọc** file cá nhân của user không bị cô lập chặt bằng `AppContainer`. Phase 14.3 nên thử nghiệm loại `TokenUser` sau khi kiểm chứng DXVA/WASAPI với `LogonSid` + `S-1-5-12` + `S-1-5-32-545`.

---

## 3. Kiểm kê `unsafe` Rust Sau Phase 14.2 (Stage N)

Quét thực tế trực tiếp trên mã nguồn (`Select-String`):

| Crate / File | Số khối `unsafe` | Ghi chú `// SAFETY:` & Phạm vi |
|---|---:|---|
| `crates/helix-servo-shell/src/**` | **0** | `#![forbid(unsafe_code)]` |
| 18 crate gốc trong root workspace | **0** *(không sửa đổi)* | Untouched từ `3db8e9e` |
| `crates/helix-media/src/pipe.rs` | `10` | `BCryptGenRandom`, Named Pipe SDDL, `GetNamedPipeServerProcessId` |
| `crates/helix-media/src/sandbox.rs` | `26` | `CreateRestrictedToken`, Low IL, `CreateProcessAsUserW`, Job Object, `OwnedSid` |
| `crates/helix-media/src/wasapi.rs` | `13` | COM MTA, `IAudioClient::Stop()+Reset()`, `IAudioClock::GetPosition` |
| `crates/helix-media/src/wmf/d3d11.rs` | `17` | `CreateDXGIFactory1`, `D3D11CreateDevice`, `IMFDXGIDeviceManager`, `unsafe impl Send + Sync` (bật `SetMultithreadProtected(true)`) |
| `crates/helix-media/src/wmf/shared_texture.rs` | `24` | `CreateSharedHandle`, `DuplicateHandle`, `OpenSharedResource1`, `keyed_mutex_acquire` vtable HRESULT, `ID3D11VideoProcessor`, `IMFDXGIBuffer`, `ManuallyDrop::drop` |
| `crates/helix-media/src/wmf/decoder.rs` | `9` | `IMFSourceReader`, cân bằng `Lock`/`Unlock` |
| `crates/helix-media/src/wmf/memory_stream.rs` | `6` | `#[implement(IMFByteStream)]`, `MAX_PENDING_READS=64` |
| `crates/helix-media/src/wmf/mod.rs` | `5` | `CoInitializeEx`, `MFStartup(MFSTARTUP_NOSOCKET)` |
| `crates/helix-media/src/wmf/probe.rs` | `2` | `MFTEnumEx`, `CoTaskMemFree` |
| `crates/helix-media/src/wmf/synth.rs` | `6` | `IMFSinkWriter` (chỉ sinh fixture hợp pháp) |
| **Tổng `crates/helix-media`** | **`118`** | **`0 transmute`, `0` runtime `.unwrap()`, cô lập 100% trong 10 file FFI** |

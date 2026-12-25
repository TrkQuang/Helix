# Báo cáo Bảo mật Handle DXGI Liên Tiến trình (Phase 14.2)

- **Ngày kiểm chứng:** 2026-12-25
- **Nhánh:** `feature/phase-14.2-zero-copy-media`
- **Tệp liên quan:** `crates/helix-media/src/wmf/shared_texture.rs`, `broker.rs`, `sandbox.rs`, `tests/media_d3d11_shared_texture.rs`

---

## 1. Mô hình Đe dọa & Quy tắc Kiểm soát Handle

| Rủi ro | Biện pháp phòng thủ đã triển khai |
|---|---|
| Truyền raw `HANDLE` không có kiểm soát | `raw_handle_in_owner_process()` chỉ được gửi từ Low-IL Media Utility → **Browser Broker** (kênh pipe xác thực owner-only + `GetNamedPipeServerProcessId`). |
| Renderer `AppContainer` gửi handle giả mạo / đòi mở resource | `broker.rs::run_renderer_bridge_session` **từ chối tuyệt đối** `MediaCommand::ExportSharedTestFrame` và `SelfSecurityCheck` từ bridge (`unauthorized privileged broker command from renderer`). |
| Legacy shared handle đoán được (global handle) | Bắt buộc dùng **`D3D11_RESOURCE_MISC_SHARED_NTHANDLE`** với **`lpname = None`** (anonymous NT handle). |
| `null` / `INVALID_HANDLE_VALUE` / handle giả | `duplicate_shared_handle_from_process` từ chối ngay `0`, `u64::MAX`, và bắt lỗi OS `DuplicateHandle` cho `0xDEAD_BEEF` (`INVALID_HANDLE_REJECTION_OK`). |
| Metadata giả mạo kích thước / format | `ImportedSharedTexture::open` gọi `texture.GetDesc(&mut desc)` và **từ chối ngay** nếu `Width`, `Height`, hoặc `Format` khác `SharedFrameMetadata` (`forged width metadata must be rejected` PASS). |
| Sai lệch GPU adapter (RTX 3050 ↔ Intel UHD) | Kiểm tra `meta.adapter_luid == consumer_adapter_luid` **trước** cả `DuplicateHandle` lẫn `OpenSharedResource1`. |
| Kế thừa handle sang tiến trình con | `DuplicateHandle(..., bInheritHandle = false, ...)` và `CreateProcessAsUserW(..., bInheritHandles = false, ...)`. |
| Deadlock hoặc đọc texture đang ghi khi peer crash | `keyed_mutex_acquire()` đọc trực tiếp raw `HRESULT` để bắt `WAIT_TIMEOUT (0x0000_0102)` và `WAIT_ABANDONED (0x0000_0080)`. |
| Rò rỉ handle sau crash utility | Mọi NT handle được bọc trong `OwnedHandle` (RAII `CloseHandle`). `resource_release_after_utility_crash` xác nhận giải phóng an toàn sau khi kill `pid=5604`. |

---

## 2. Kết quả Thực nghiệm Cross-Process (`Low IL 0x1000` → Browser)
- Producer: Media Utility Process (`il=0x1000`, `TokenIsRestricted=true`, `in_job_object=true`).
- Consumer: Browser Process (`D3d11VideoContext`).
- Kết quả thực tế: `CROSS_PROC_LOW_IL_SHARED_OK util_pid=20252 il=0x1000 luid=0x10040 gen=7 pixel_rgb=(191,191,191)` — xác minh **không cần** hạ Low IL, **không cần** tắt Job Object và **không cần** cấp thêm capability `AppContainer`.

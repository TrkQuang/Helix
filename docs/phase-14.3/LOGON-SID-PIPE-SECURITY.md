# Bảo mật Named Pipe theo `LogonSid` (`LogonSid Pipe Security`) — Helix Phase 14.3

**Nhánh:** `feature/phase-14.3-native-gpu-presentation`  
**Cổng chất lượng:** `GATE F / G7` — **PASS**  
**Ngày kiểm chứng:** 2026-12-25  

## 1. Động cơ thay thế `OW` (`Owner Rights`) bằng `LogonSid`

Ở Phase 14.0–14.2, SDDL của Named Pipe Media Utility sử dụng:
```text
D:(A;;GA;;;OW)(A;;GA;;;SY)S:(ML;;NW;;;LW)
```
Dùng `OW` (`Owner Rights`) phụ thuộc vào **User SID** (`TokenUser`) sở hữu tiến trình — điều này có hai nhược điểm:
1. Gắn chặt quyền truy cập pipe vào `TokenUser`, cản trở việc loại bỏ `TokenUser` khỏi `RestrictedSids`.
2. Cho phép tiến trình khác chạy dưới cùng tài khoản người dùng ở một **logon session** (phiên đăng nhập) khác có khả năng nhắm tới đối tượng pipe nếu biết tên.

## 2. Triển khai `query_current_logon_sid_string()` & SDDL mới

Tại `crates/helix-media/src/sandbox.rs`, hàm `pub fn query_current_logon_sid_string() -> Result<String, MediaError>` truy vấn `TokenLogonSid` (`S-1-5-5-X-Y`) bằng:
- `OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, ...)` (bọc ngay bằng `OwnedHandle`).
- `GetTokenInformation(token, TokenLogonSid, ...)` vào buffer căn chỉnh 8 byte `Vec<u64>`.
- `ConvertSidToStringSidW` và giải phóng bộ nhớ Win32 chính xác 1 lần qua `LocalFree`.
- **0** `std::mem::transmute`, đầy đủ chú thích `// SAFETY:`.

Tại `crates/helix-media/src/pipe.rs`, hàm `create_one_pipe()` áp dụng SDDL theo `LogonSid`:
- **Media Utility pipe (`appcontainer_sid == None`):**
  ```text
  D:(A;;GA;;;{logon_sid})(A;;GA;;;SY)S:(ML;;NW;;;LW)
  ```
- **AppContainer bridge pipe (`appcontainer_sid == Some(sid)`):**
  ```text
  D:(A;;GA;;;{logon_sid})(A;;GA;;;SY)(A;;GRGW;;;{sid})S:(ML;;NW;;;LW)
  ```

## 3. Các lớp phòng thủ song song giữ nguyên

1. **Hai pipe một chiều độc lập (`{base}-cmd` và `{base}-evt`):** triệt tiêu deadlock `ReadFile`/`WriteFile` đồng bộ trên Windows.
2. **`PIPE_REJECT_REMOTE_CLIENTS`:** chặn hoàn toàn kết nối qua SMB/mạng từ máy khác.
3. **Xác minh PID kép (`connect_dual_pipe_verified`):** kiểm tra `GetNamedPipeServerProcessId` trên **cả 2** pipe khớp chính xác `pid` tiến trình con do Broker vừa tạo, chống *pipe squatting*.
4. **Bắt tay CSPRNG `AuthHello` 32 byte:** tạo bằng `BCryptGenRandom`, so sánh hằng thời gian (`constant_time_eq_token`), chặn replay `AuthHello` lần 2 (đã xác minh ở `media_hardening_security`).

## 4. Kết quả kiểm chứng

| Kiểm thử | Kết quả | Bằng chứng |
|---|---|---|
| `logon_sid_format_and_pipe_roundtrip` | **PASS** | `STAGE_F_LOGON_SID=S-1-5-5-0-806029`; `STAGE_F_LOGONSID_PIPE_OK pid=6756`. |
| `cross_process_low_il_utility_to_browser_shared_nt_handle_transfer` | **PASS** | `CROSS_PROC_LOW_IL_SHARED_OK util_pid=5408 il=0x1000 luid=0xfee3 gen=7 pixel_rgb=(191,191,191)`. |
| `ipc_replay_duplicate_player_and_invalid_field_rejection` | **PASS** | Từ chối replay `AuthHello` (exit non-zero) & từ chối trùng `player_id`. |
| `unauthorized_handle_command_rejected_from_renderer_bridge` (được kiểm trong Stage E & Stage I) | **PASS** | `ConfigureGpuTarget` qua bridge trả `MediaEvent::Error { player_id: 0, message: "unauthorized..." }`. |

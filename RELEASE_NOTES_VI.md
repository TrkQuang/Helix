# Ghi chú phát hành — Helix Browser `0.17.0-beta` (Windows x64)

Helix Browser `0.17.0-beta` là bản **Public Beta** đầu tiên có trình cài đặt user-scope native bằng Rust (`HelixSetup-x64.exe`), bản Portable ZIP, tích hợp Windows OS hoàn chỉnh, SBOM CycloneDX 1.5 và báo cáo phát hành trung thực. Helix sử dụng động cơ **`servo = "=0.9.0"`** (không Chromium / WebView2 / CEF / Electron / FFmpeg / GStreamer), giao diện **Helix Purple UI** thuần Rust (`winit` + `surfman` WGL/D3D11), và bảo vệ đa tiến trình bằng Windows **AppContainer** (`Caps=0`, Low IL, Job Object `512 MiB`, ACL exact-SID).

> **Lưu ý trung thực về chữ ký số (Unsigned Build):** Bản Beta này **chưa được ký số** (`Authenticode: NotSigned`). Windows SmartScreen có thể hiển thị cảnh báo khi mở lần đầu. Vui lòng đối chiếu mã băm SHA-256 trong `dist/SHA256SUMS.txt` trước khi chạy.

---

## 1. Yêu cầu hệ thống

- **Hệ điều hành:** Windows 10 (64-bit, 1809+) hoặc Windows 11 (64-bit).
- **CPU:** x86_64 (`AMD64`).
- **RAM:** Khuyến nghị tối thiểu **8 GB RAM** (đã kiểm thử soak thực tế 30 phút và kích hoạt Memory Saver tự động thu hồi bộ nhớ tab nền).
- **Đồ họa / Media:** GPU hỗ trợ Direct3D 11 / WGL (hoặc fallback phần mềm `--cpu-render`); Windows Media Foundation (WMF) có sẵn trên Windows.
- **Quyền cài đặt:** **Không yêu cầu Administrator** (cài đặt hoàn toàn ở phạm vi người dùng hiện tại `asInvoker` / `HKCU`).

---

## 2. Cách cài đặt & gỡ cài đặt

### Cách A — Trình cài đặt `HelixSetup-x64.exe` (Khuyến nghị)
1. Tải `dist/HelixSetup-x64.exe` và kiểm tra SHA-256 khớp với `dist/SHA256SUMS.txt`.
2. Chạy `HelixSetup-x64.exe` (hoặc cài im lặng: `.\HelixSetup-x64.exe --silent`).
   - Trình cài đặt **kiểm tra SHA-256 toàn bộ payload `HELIXSFX` trước khi giải nén bất kỳ byte nào**.
   - Cài mặc định vào `%LOCALAPPDATA%\Programs\Helix Browser\`.
   - Tạo `HelixUninstall.exe`, shortcut Start Menu (`Helix Browser.lnk`), đăng ký **Apps & Features** (`HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\HelixBrowser`), và đăng ký tùy chọn **Default Browser** ở phạm vi `HKCU`.
3. **Các cờ dòng lệnh hữu ích:** `--install-dir <path>`, `--shortcut-dir <dir>`, `--desktop-shortcut`, `--no-desktop-shortcut`, `--no-default-browser`, `--silent`.
4. **Gỡ cài đặt:** Mở **Settings → Apps → Installed apps → Helix Browser → Uninstall**, hoặc chạy:
   ```powershell
   & "$env:LOCALAPPDATA\Programs\Helix Browser\HelixUninstall.exe" --uninstall --silent
   ```

### Cách B — Bản Portable ZIP
1. Giải nén `dist/helix-browser-0.17.0-beta-win64-portable.zip` vào thư mục bất kỳ.
2. Chạy `.\helix-servo.exe` (hỗ trợ `--user-data-dir <dir>`, `--private`, `--guest`, `--profile <id>`, `--new-window`, `--new-tab [url]`, `--disable-shields`).
3. Để gỡ bỏ: chỉ cần xóa thư mục đã giải nén (và thư mục hồ sơ nếu có).

---

## 3. Tính năng đã kiểm chứng (Phase 16.3 → 17)

- **Kiến trúc an toàn & Không Chromium:** `helix-servo-shell`, `helix-adblock`, `helix-installer` và `helix-media/src/fmp4.rs` đều bật `#![forbid(unsafe_code)]`; các khối `unsafe` Win32 FFI (`AppContainer`, `DPAPI`, `UIA`, `Single-Instance IPC`, `HKCU Registry`) đều cô lập và kiểm toán trong `crates/helix-sandbox/`. `FORBIDDEN_DLL_HITS = 0`.
- **Trải nghiệm Việt Nam & Tương thích Web (Phase 16.4):**
  - Chuẩn hóa `Accept-Language: vi-VN,vi;q=0.9,en-US;q=0.8,en;q=0.7` và `navigator.language = "vi-VN"` (`23/23` trang có probe trong ma trận 25 site).
  - Multi-label Public Suffix List cho cookie/referrer bên thứ ba (`.com.vn`, `.org.vn`, `.gov.vn`, `.edu.vn`, `.net.vn`, `.co.uk`, `.co.jp`, ...).
  - **Helix Native Shields** (`adblock-rust` `0.14.0`, EasyList, EasyPrivacy, **ABPVN Việt Nam**, StevenBlack Hosts); fuzz 2.500 luật đối kháng **0 panic**.
- **Đa hồ sơ & Kho mật khẩu mã hóa DPAPI (Phase 16.5):**
  - `ProfileRegistry` cô lập theo từng `profiles/<id>/`, `--profile <id>`, chế độ `--private` (0 ghi đĩa) và `--guest` (xóa đệ quy 100% khi đóng).
  - Password Vault opt-in (mặc định tắt), mã hóa Win32 **DPAPI** (`CryptProtectData`, 0 plaintext trên đĩa/Debug), ràng buộc exact-origin `https://`, hộp thoại Save As + cảnh báo khi xuất CSV.
- **Hiển thị DPI, Accessibility & Độ bền 8 GB RAM (Phase 16.5):**
  - Scaling DPI `100%–200%` (0.0 px drift hitbox), focus ring Dark/Light (`112/112` cặp màu đạt WCAG AA), `HelixA11yTree` + `NotifyWinEvent`.
  - **Endurance Soak 30 phút (1.800s):** Memory Saver thu hồi **`-718.11 MiB`** (`7 → 2` PID), sau đó ổn định phẳng **`347.5 → 349.5 MiB` (`+2.0 MiB` / 25 phút)**, **`idle_cpu% = 0.06%–0.09%`**, handles `1415 → 1413`, GDI `19 → 19`, USER `47 → 47`, `LEFTOVER_PROCESSES = 0`, `CONHOST = 0`.
  - **Mute Tab thật qua WASAPI** theo PID/session, **DOM `requestFullscreen()`**, hạ tầng parse **fMP4** thuần Rust an toàn, **D3D11 NV12 shared** đạt `281.2 FPS` trên GTX 1650 (benchmark nội bộ).
- **Tích hợp Windows OS & Phát hành (Phase 17):**
  - Biểu tượng `helix.ico` đủ **7 kích thước** (`16, 24, 32, 48, 64, 128, 256 px`), `VERSIONINFO` `0.17.0.0`, manifest `asInvoker` + `PerMonitorV2` + `UTF-8`.
  - **Single-Instance Named Pipe IPC** bảo vệ bằng ACL exact-SID (`D:P(A;;GA;;;<USER_SID>)`), chuyển tiếp URL từ tiến trình thứ 2 sang cửa sổ hiện có và chặn scheme nguy hiểm (`javascript:`, `vbscript:`, `ms-msdt:`, `data:`).
  - Trình cài đặt tự giải nén `HelixSetup-x64.exe` kiểm tra SHA-256 (`HELIXSFX`), SBOM **CycloneDX 1.5** (`dist/SBOM-phase17.json`), `dist/SHA256SUMS.txt`.

---

## 4. Giới hạn còn lại (Công bố trung thực)

1. **Giới hạn upstream Servo `0.9.0` (chưa hỗ trợ):**
   - **MSE (MediaSource Extensions) & EME/DRM (Widevine):** Video streaming thích ứng như YouTube Watch chưa phát được; các dịch vụ DRM (Netflix, Spotify Web) chưa hỗ trợ.
   - **CSS hiện đại còn thiếu:** `mask-image`, selector `:has()`, CSS **Subgrid**, và **`@container`** (đang tắt do upstream `todo!()` để tránh panic).
   - **Web API còn thiếu:** Native `<video controls>` widget, Web Animations native đầy đủ, Cache API đầy đủ, một số phần WebCrypto/IndexedDB (ví dụ Zalo Web chưa hoạt động).
2. **Kiểm thử thủ công chờ người dùng:**
   - Gõ tiếng Việt tương tác thực tế bằng **UniKey / EVKey** (vui lòng kiểm tra theo `docs/phase-16.5/data/ime_harness/UNIKEY_EVKEY_CHECKLIST.md`; benchmark `M` tự động sử dụng `SYNTHETIC_WM_CHAR_UNICODE`).
3. **Các hạng mục Beta đang tiếp tục cải thiện:**
   - Chưa có chữ ký số EV/OV Authenticode (`NotSigned`).
   - RAM active khi mở đồng thời 5–10 tab JS nặng trước khi Memory Saver kích hoạt vẫn cao hơn Brave; tối ưu chi phí CPU/GPU khi mở bảng DevTools (`F12`).
   - Tự động bắt sự kiện submit form đăng nhập web vào Password Vault (`notify_form_submitted`) chưa nối tự động từ DOM; hiện người dùng thêm/nhập thủ công trong Settings/CSV.
   - Kiểm thử tương tác đọc màn hình sâu (Narrator/NVDA qua COM `IRawElementProviderSimple`) sẽ tiếp tục ở các bản sau.
   - Chưa có cơ chế tự cập nhật ngầm có chữ ký số.

---

## 5. Kiểm tra toàn vẹn bản phát hành

```powershell
Get-Content .\dist\SHA256SUMS.txt
Get-FileHash .\dist\HelixSetup-x64.exe -Algorithm SHA256
Get-FileHash .\dist\helix-browser-0.17.0-beta-win64-portable.zip -Algorithm SHA256
.\dist\HelixSetup-x64.exe --verify .\dist\HelixSetup-x64.exe
```

Xem chi tiết bản quyền mã nguồn mở trong [`THIRD-PARTY-LICENSES.md`](THIRD-PARTY-LICENSES.md).

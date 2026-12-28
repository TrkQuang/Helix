# Kiến trúc Phase 16 & Đánh giá Nâng cấp Động cơ Servo (`PHASE-16-ARCHITECTURE`) — Helix Browser

## Bổ sung UI/UX trên nền `88f7506`

`chrome.rs` giữ trạng thái giao diện và hợp đồng `ChromeHitTarget` / `ChromeAction`. Các mô-đun trong [chrome/](../../crates/helix-servo-shell/src/chrome/) dùng chung hình học logic cho vẽ và nhấp. `window_ui.rs` chuyển lệnh sang `ServoShell`, `TabRegistry`, `UserProfileStore` và dịch vụ Shields. Các lệnh menu ngữ cảnh dùng ID tab ổn định. Thứ tự tab và ranh giới nhóm ghim do registry quản lý. Trạng thái ghim có hiệu lực trong phiên.

- `design.rs` dùng phông Windows qua `skrifa` và mặt nạ khử răng cưa qua `tiny-skia`. Cả hai phiên bản đã có trong lockfile. Thao tác clipboard trên Windows dùng `clipboard-win` và `error-code`.
- `surface.rs` vẽ dải giao diện cao 82 px logic khi không có thanh tùy chọn. Phần nội dung bắt đầu ở cùng tọa độ làm tròn với bộ định tuyến chuột. Bảng nổi dùng cùng một kết cấu GL với thanh điều hướng. Nhánh CPU chép lại vùng bảng sau khi ghép nội dung. Tab mới xử lý hoàn toàn bởi Helix.
- Khi thay đổi kích thước, presenter chỉ đổi bề mặt cửa sổ. `ServoShell::resize_content` gọi `WebView::resize` trên một view dùng chung ngữ cảnh. [Painter](../../crates/helix-servo-shell/patches/servo-paint-0.9.0/painter.rs) cập nhật mọi viewport gắn vào ngữ cảnh, gửi thông báo và yêu cầu vẽ lại. Đổi kích thước bề mặt trước sẽ làm phép so sánh kích thước trong Painter trả về sớm. Khi chưa có view, shell tự cập nhật bề mặt.
- Ô địa chỉ chỉ dùng dữ liệu cục bộ trước Enter. Chức năng tìm trong trang gửi truy vấn đã mã hóa tới [find.js](../../crates/helix-servo-shell/src/find.js) theo thao tác người dùng, dùng Selection và Range, không chèn kiểu hay nút DOM. Kết quả bất đồng bộ thay thế yêu cầu cũ.
- Cửa sổ thường thứ hai chạy trong tiến trình con với hồ sơ riêng để tránh ghi đè phiên. Cửa sổ riêng tư khởi tạo cấu hình riêng trong bộ nhớ. Menu tải xuống hiển thị bản ghi hiện có. Backend tải tệp của Servo vẫn chưa được nối.

Xem [hệ thống thiết kế](PHASE-16-DESIGN-SYSTEM.md) và [kiểm thử ứng dụng](PHASE-16-UI-UX-REPORT.md). Nội dung kiến trúc bên dưới giữ lại mốc Phase 16 trước gói UI.


- **Gói công việc:** WP A (`servo-research`) — Phase 16
- **Nhánh:** `feature/phase-16-compatibility-release` (gốc `279c9b2`)
- **Ngày đánh giá:** `2026-12-26`
- **Phạm vi file sở hữu:** chỉ tài liệu này ([PHASE-16-ARCHITECTURE.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-ARCHITECTURE.md)); **read-only** trên toàn bộ `Cargo.toml`, `Cargo.lock`, `crates/`, `bottles/` và lịch sử git.
- **Tài liệu liên quan:** [ADR-0047](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-14.3/ADR-0047-GPU-PRESENTATION-ARCHITECTURE.md), [ADR-0048](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-15/NATIVE-UI-ARCHITECTURE-DECISION.md), [PHASE-15-REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-15/PHASE-15-REPORT.md), [WEB-COMPATIBILITY-REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-15/WEB-COMPATIBILITY-REPORT.md), [RELEASE-DEPENDENCY-AUDIT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-15/RELEASE-DEPENDENCY-AUDIT.md).

> **Nguyên tắc trung thực:** Mọi phiên bản crate, commit hash, ngày phát hành, dung lượng binary và dòng mã nguồn trong tài liệu này đều được kiểm chứng trực tiếp từ registry cục bộ, kho mã nguồn, API chính thức `crates.io` và `api.github.com` ngày `2026-12-26`. Không giả định benchmark hay kết quả build cho các phiên bản chưa được biên dịch trên máy chủ Windows 11 `8 GB RAM` này.

---

## 1. Tổng quan trạng thái (`IMPLEMENTED / TESTED / NOT_TESTED / BLOCKED / KNOWN LIMITATIONS`)

| Hạng mục | Trạng thái | Bằng chứng |
|---|---|---|
| Kiểm toán `servo = "=0.9.0"` + 4 local patches (`patches/`) | **TESTED** *(đọc trực tiếp)* | Đã kiểm tra [Cargo.toml](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/Cargo.toml), 4 file `.diff`, mã nguồn `patches/`, và registry `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/`. |
| Kiểm tra phát hành mới hơn trên `crates.io` & GitHub `servo/servo` | **TESTED** *(API trực tiếp)* | `crates.io` `max_version = 0.9.0` (`2026-12-10T16:54:17Z`); GitHub tag mới nhất `v0.9.0` (`2026-12-11T09:38:23Z`). **Chưa có `0.9.1`, `0.10.0` hay bản phát hành mới hơn.** |
| Truy vết nguyên nhân gốc thư mục `bottles/` ở gốc repo | **TESTED** *(đọc trực tiếp)* | Đã xác định chuỗi gọi chính xác tại `servo-storage-0.9.0/client_storage.rs:70-78, 459-465, 708-711` (`SqliteEngine::memory()` dùng `base_dir: PathBuf::new()`). |
| Truy vết nguyên nhân thiếu `crypto.subtle` (`UNSUPPORTED:no-crypto-subtle`) | **TESTED** *(đọc trực tiếp)* | `servo-0.9.0` **đã có** `servo-script-webcrypto-0.9.0` và mặc định `dom_crypto_subtle_enabled: true`; nguyên nhân là `Cargo.toml` chưa bật feature `"subtlecrypto"`. |
| Biên dịch thử `servo/servo` nhánh `main` trên Windows MSVC `8 GB RAM` | **NOT_TESTED** | Không chạy build `main` trong WP A (read-only); `main` có breaking API (`Opts::config_dir` bị thay thế) và chưa phát hành. |
| Bật thử feature `subtlecrypto` trên `servo = "=0.9.0"` | **NOT_TESTED** | WP A chỉ đọc; cần WP B/Coordinator đo kích thước binary và thời gian link MSVC trên máy `8 GB RAM` trước khi chốt. |
| Hỗ trợ `MSE` (`MediaSource`/`SourceBuffer`) & `EME` (`MediaKeys`) | **BLOCKED** *(upstream)* | Không tồn tại WebIDL trong `servo-script-bindings-0.9.0` và **`0` PR merged** trên `servo/servo` sau `2026-12-10`. |
| Sandbox Windows mặc định của Servo (`gaol`) | **BLOCKED** *(upstream)* | `gaol = "0.2.1"` không thay đổi trên `main`; `components/constellation/sandboxing.rs` vẫn chưa hỗ trợ `AppContainer`. |
| Độ lệch file `servo-paint-0.9.0.diff` so với mã nguồn trong `patches/` | **KNOWN LIMITATIONS** | File `.diff` (`130` dòng) còn ở mốc Phase 13.5, chưa phản ánh hook `HelixTopDownMediaWrapper` / `custom_media` (Phase 14.3) đang nằm trực tiếp trong `patches/servo-paint-0.9.0/painter.rs`. |

---

## 2. Kiến trúc hiện tại (`base 279c9b2`, nền Phase 15)

### 2.1. Sơ đồ kiến trúc đa tiến trình & đường trình diễn GPU

```mermaid
flowchart LR
    subgraph Browser["Browser Process (helix-servo.exe, #![forbid(unsafe_code)])"]
        Winit["winit 0.30.13\nEvent Loop & Window"]
        Chrome["chrome.rs\nRGBA-to-GL Texture Blit"]
        Surfman["surfman 0.14.0\nWGL + ID3D11Device (ADR-0047)"]
        Servo["servo = 0.9.0\nServoBuilder + Constellation\n(4 local patches)"]
        Broker["MediaBroker\nNamed Pipe ACL (LogonSid/Exact SID)"]
        Profile["UserProfileStore\n(user_data.rs)"]
        Winit --> Chrome
        Winit --> Surfman
        Servo --> Surfman
        Servo --> Broker
        Winit --> Profile
    end

    subgraph Renderer["Renderer Process (AppContainer Caps=0, Low IL 0x1000)"]
        Content["servo::run_content_process\nSpiderMonkey + Stylo 0.25 + Layout"]
        MediaBridge["HelixServoMediaBackend\n(media_backend.rs)"]
        Content --> MediaBridge
    end

    subgraph MediaUtil["Media Utility Process (Sandboxed, Job 512 MiB)"]
        WMF["helix-media (WMF)\nH.264 / AAC / MP3 / PCM / VP8 / VP9"]
        WASAPI["WASAPI Audio Output"]
        D3D11["D3D11 SHARED_NTHANDLE\n(WGL_NV_DX_interop)"]
        WMF --> WASAPI
        WMF --> D3D11
    end

    Servo -- "ipc-channel 0.23.2 (patched)\n\\\\.\\pipe\\LOCAL\\rust-ipc-*" --> Content
    MediaBridge -- "\\\\.\\pipe\\LOCAL\\helix-media-ac-*\n64-hex CSPRNG token" --> Broker
    Broker --> WMF
    D3D11 -- "zero-copy ExternalImageSource::NativeTexture\n(patches/servo-paint-0.9.0)" --> Surfman
```

### 2.2. Các thành phần lõi hiện hành

- **Động cơ Web (`servo = "=0.9.0"`):** Được ghim chính xác trong [crates/helix-servo-shell/Cargo.toml](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/Cargo.toml#L40) với `default-features = false` và tập feature: `["aws-lc-rs", "bundled", "js_jit", "harfrust", "multiprocess"]`. Crate `helix-servo-shell` nằm **ngoài** workspace gốc (`exclude = ["crates/helix-servo-shell"]` trong [Cargo.toml](file:///c:/Users/shuut/Documents/HelixEngine/Cargo.toml#L24)) để tránh xung đột `icu_normalizer` (`2.1.1` vs `^2.4.0`).
- **Tầng UI & Trình chiếu (`winit 0.30.13` + `surfman 0.14.0`):** Theo [ADR-0047](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-14.3/ADR-0047-GPU-PRESENTATION-ARCHITECTURE.md) và [ADR-0048](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-15/NATIVE-UI-ARCHITECTURE-DECISION.md), Helix **giữ nguyên** `WindowRenderingContext` (`surfman::wgl` + `WGL_NV_DX_interop`) cho GUI mặc định (`0` CPU fallback / `0` CPU readback trên `1080p` ở Phase 15) và `SoftwareRenderingContext` cho `--headless`, `--cpu-render`, và fallback tự động. Không sử dụng `no-wgl` / `mozangle` / WebView2 / Chromium.
- **Đường Media ngoài tiến trình (`helix-media` + `WMF`):** [media_backend.rs](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/src/media_backend.rs) cài đặt `HelixServoMediaBackend` vào `OnceLock` của `ServoMedia` **trước** `ServoBuilder::build()` và `servo::run_content_process()`, hoàn toàn không cần vá `servo-media-0.9.0`.
- **Sandbox Windows (`AppContainer` + `Low IL` + `Job Object`):** Vì `gaol` của Servo `0.9.0` panic trên Windows ([engine.rs](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/src/engine.rs#L694-L699)), Helix đặt `Opts::sandbox = false` và tự thực thi `AppContainer` (`Caps=0`), `Low IL (0x1000)`, `Job Object (512 MiB)` thông qua `HelixAppContainerSpawner` + `apply_renderer_self_hardening()`.
- **4 Local Patches bắt buộc (`[patch.crates-io]`):**
  1. `patches/ipc-channel-0.23.2` (diff `35,862 B`, `792` dòng): thêm namespace `\\.\pipe\LOCAL\` cho `AppContainer`, `set_windows_pipe_appcontainer_sid` (chặn wildcard `S-1-15-2-1`), SDDL `D:(A;;GA;;;OW)(A;;GRGW;;;{sid})S:(ML;;NW;;;LW)`, xác thực PID qua `GetNamedPipeClientProcessId` và `LocalFreeSd`.
  2. `patches/servo-constellation-0.9.0` (diff `60,438 B`, `696` dòng): bổ sung `ContentProcessSpawner` / `SandboxedProcessHandle` trong `sandboxing.rs` & `process_manager.rs`; bổ sung `ProcessSiteKey` (tách `scheme`, `eTLD+1`, `port`) và tái sử dụng `EventLoop` cùng site (`SAME_SITE_PROCESS_REUSE`) khi vẫn giữ cách ly `public` vs `private` và `AppContainer`.
  3. `patches/servo-net-0.9.0` (diff `2,932 B`, `23` dòng): khôi phục RFC 8305 Happy Eyeballs (`set_happy_eyeballs_timeout(Some(300ms))`) trong `connector.rs` (upstream vẫn để `None`). Ghi chú: tạo `7` cảnh báo biên dịch (`2` deprecated `rustls` + `4` biến không dùng + `1` `dead_code`).
  4. `patches/servo-paint-0.9.0` (diff `11,978 B`, `130` dòng — **cũ**): trong `.diff` chứa bản vá Phase 13.5 (`has_unrendered_scene`, `flush_unrendered_scene_for_screenshot` trong `painter.rs`/`screenshot.rs`), còn trong thư mục `patches/servo-paint-0.9.0/` thực tế chứa thêm hook Phase 14.3 (`set_custom_media_external_image_handler_factory`, `HelixTopDownMediaWrapper` gắn vào `WebRenderImageHandlerType::Media`).

- **Môi trường & kích thước Release nền (Phase 15):**
  - Host: Windows 11 25H2 Pro x64, Core i5-12500H, `8 GB DDR4-3200`, RTX 3050 Laptop `4 GB` (`luid=0xfee3`).
  - Toolchain hiện có trên máy: `rustc 1.100.1 (20ddd0171 2026-11-25)`, `cargo 1.100.1 (3acc79c0c 2026-11-05)`.
  - Kích thước Release (`thin-LTO`, `FORBIDDEN_DLL_HITS=0`): `helix-servo.exe = 115,445,248 B` (`110.10 MiB`, `41` DLL), `media_benchmark.exe = 695,808 B`, `memory_benchmark.exe = 33,012,224 B`.

---

## 3. Nguyên nhân gốc rò rỉ thư mục `bottles/` ở gốc repo

Thư mục [bottles/](file:///c:/Users/shuut/Documents/HelixEngine/bottles) hiện chứa **`7` file `indexeddb.sqlite`** tổng cộng **`413,696 B`**, tất cả đều có timestamp `2026-12-25T23:39:50` (trong phiên chạy kiểm thử/benchmark Phase 15). **Không sửa/xóa** thư mục này theo ràng buộc nhiệm vụ.

**Chuỗi nguyên nhân gốc đã xác minh trong `servo 0.9.0`:**
1. Tại [engine.rs](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/src/engine.rs#L696-L699), Helix khởi tạo `servo::Opts` mà **không** gán `config_dir` hay `temporary_storage` (`config_dir: None`, `temporary_storage: false`).
2. `servo-0.9.0/servo.rs:1095-1099` truyền cả hai giá trị đó vào `new_storage_threads(mem_profiler_chan, opts.config_dir.clone(), opts.temporary_storage)` cho cả nhóm `"private"` lẫn `"public"`.
3. `ClientStorageThreadHandle::new(None, false)` (`servo-storage-0.9.0/client_storage.rs:673-711`) cố tạo `SqliteEngine::new(storage_dir)` trong `tempfile::tempdir()/clientstorage/default_v1`.
4. **Lỗi upstream của `servo-storage 0.9.0` (`client_storage.rs:70-78, 708-711`):** khi `SqliteEngine::new(storage_dir)` trả lỗi, code fallback sang `SqliteEngine::memory()`, vốn khởi tạo **`base_dir: PathBuf::new()`** (chuỗi rỗng!).
5. Khi trang web mở `IndexedDB`, `get_or_create_database_dir()` (`client_storage.rs:461-465`) thực thi `self.base_dir.join("bottles").join(cluster).join(dir)` → trở thành đường dẫn tương đối **`bottles/<cluster>/<uuid>/indexeddb.sqlite`** ngay trong `CWD` của tiến trình (chính là gốc repo!).

**Ghi chú đối chiếu với `servo/servo` `main` (chưa phát hành):** Upstream đã sửa đúng lỗ hổng này bằng cách bổ sung `components/storage/data_directory.rs` (`DataDirectory::{Persistent, Temporary}`) và đổi chữ ký thành `SqliteEngine::memory(storage_directory)` — xem thêm Mục 4.

---

## 4. Thay đổi kiến trúc dự kiến trong Phase 16 (trên nền `servo = "=0.9.0"`)

| Gói công việc | Thay đổi kiến trúc | Mục tiêu |
|---|---|---|
| **WP B (`compat-media`)** | Nối `config.user_data_dir` & `config.private_browsing` vào `Opts::config_dir` / `Opts::temporary_storage` trong `engine.rs` (chế độ thường dùng `<user_data_dir>/servo-profile`, chế độ private dùng thư mục tạm ephemeral xóa khi shutdown). | Kiểm soát dữ liệu lưu trữ theo hồ sơ và ngăn ghi bừa vào `CWD` (ghi nhận rõ giới hạn nếu nhánh fallback `SqliteEngine::memory()` vẫn kích hoạt). |
| **WP B (`compat-media`)** | Rà soát `build_servo_preferences()` (đặc biệt lưu ý `crypto.subtle` cần kiểm tra **Cargo feature `subtlecrypto`**, không phải chỉ pref!). | Tăng tương thích web trung thực, không viết JS shim giả. |
| **WP C (`compat-media`)** | Kiểm tra `media_backend.rs`, `gpu_media.rs`, `crates/helix-media/` cho `1080p` soak `180s`, dọn tài nguyên GPU và phân biệt rõ `MSE`/`EME`/`DRM`. | Đo và khóa ổn định đường phát video thực non-DRM. |
| **WP F (`browser-runtime`)** | Bổ sung `user_data_dir: Option<PathBuf>`, `new_window: bool` vào `ServoShellConfig`; mở rộng CLI (`--user-data-dir`, `--new-window`, `--new-tab`, `--version`, `--help`) và nối `UserProfileStore` vào `window.rs`. | Đa hồ sơ cô lập, `--private` tuyệt đối 0 ghi đĩa, sửa điều tra mã thoát `exit=-3` với `--screenshot`. |
| **WP D+E (`memory-perf`)** | Chuẩn hóa attribution đa tiến trình (Private vs WS tách riêng), thêm `--soak-res 1080p`, chạy công bằng Brave `A–J` và **3 soak `180s`**. | Số liệu định lượng đáng tin cậy trên máy `8 GB RAM`. |
| **WP G (`security-audit`)** | Kiểm thử hồi quy `AppContainer`, `Low IL`, `Job Object`, `SDDL`/`LogonSid`, `SOP`, `file://`, `download sanitization`, `IPC bounds`. | Đảm bảo không suy giảm bất kỳ ranh giới bảo mật nào. |

---

## 5. Ma trận so sánh: `servo = "=0.9.0"` (hiện tại) vs bản mới hơn trên Internet

Dữ liệu trực tuyến lấy trực tiếp từ:
- `https://crates.io/api/v1/crates/servo` (ngày `2026-12-26`)
- `https://github.com/servo/servo/releases` & `https://api.github.com/repos/servo/servo/compare/v0.9.0...main`
- `https://raw.githubusercontent.com/servo/servo/{v0.9.0,main}/Cargo.toml` & `rust-toolchain.toml`

> **Xác nhận quan trọng:** Tại thời điểm `2026-12-26`, **không tồn tại** bản phát hành `servo` nào mới hơn `0.9.0` trên `crates.io` (`0.9.1`, `0.10.0`, `0.11.0`, `0.12.0` đều **chưa tồn tại**). Các bản gần nhất trước `0.9.0` gồm `0.8.0` (`2026-11-07`), `0.7.0` (`2026-10-05`), `0.1.4` (`2026-10-02`, `rust-version 1.86.0`), `0.6.0` (`2026-09-25`). Do đó, phương án duy nhất "mới hơn `0.9.0`" là nhánh phát triển chưa phát hành **`servo/servo` `main` (`498` commits sau `v0.9.0`)**.

| Tiêu chí | **`servo = "=0.9.0"`** (Pinned hiện tại + 4 patches) | **`servo = "=0.9.0"` + cân nhắc bật feature `subtlecrypto`** | **`servo/servo` `main` (git, chưa phát hành)** |
|---|---|---|---|
| **Nguồn & URL** | crates.io `servo 0.9.0` (`2026-12-10`, `crate_size = 176,673 B`, `yanked = false`) · GitHub tag [`v0.9.0`](https://github.com/servo/servo/releases/tag/v0.9.0) (`2026-12-11`) | Tương tự cột trái (không đổi version crate) | GitHub [`servo/servo@main`](https://github.com/servo/servo) (`compare v0.9.0...main`: `ahead_by = 498`, `behind_by = 1`, `HEAD = 18dbaf64`, `2026-12-26`) |
| **Version khai báo trong `Cargo.toml`** | `0.9.0` | `0.9.0` | Vẫn là `0.9.0` (chưa bump `0.10.0`) |
| **Rust MSRV / Edition / Toolchain** | `rust-version = "1.88.0"`, `edition = "2024"` (host có `rustc 1.100.1`) | Không đổi | **`rust-version = "1.89.0"`** (tránh `1.90` lỗi rustc `#147265`), `edition = "2024"`, `rust-toolchain.toml = 1.99.1` |
| **Phụ thuộc lõi (`stylo`, `windows-sys`, `webrender`, `surfman`, `ipc-channel`, `winit`, `gaol`, `harfrust`)** | `stylo = 0.25.0` (crates.io), `windows-sys = 0.61`, `webrender = 0.70.1`, `surfman = 0.14.0`, `ipc-channel = 0.23.2`, `winit = 0.30.13`, `gaol = 0.2.1`, `harfrust = 0.15`, `aws-lc-rs = 1.17`, `rustls = 0.23` | Không đổi các crate lõi; thêm nhóm ~20+ crate crypto thuần Rust (`aes`, `aes-gcm`, `aes-kw`, `argon2`, `cbc`, `chacha20poly1305`, `crypto-bigint`, `ecdsa`, `ed25519-dalek`, `ed448-goldilocks`, `elliptic-curve`, ...) | **`stylo`/`stylo_traits` chuyển sang git rev `231ee85f...`** (khó tái lập), **`windows-sys = 0.101`** (nhảy major từ `0.61`!), các crate `webrender`/`surfman`/`ipc-channel`/`winit`/`gaol`/`harfrust`/`aws-lc-rs`/`rustls` giữ nguyên nhánh version |
| **Thay đổi API nhúng (`ServoBuilder`, `Opts`, `WebView`, `RenderingContext`)** | Ổn định với `engine.rs`: `ServoBuilder::{opts, preferences, event_loop_waker}`, `Opts::{config_dir, temporary_storage}`, `WebView`, `WebViewDelegate`, `RenderingContext` | Giữ nguyên 100% API | **BREAKING:** `Opts::config_dir` và `Opts::temporary_storage` **bị gỡ khỏi `opts.rs`**, thay bằng `Opts::cache_directory: Option<PathBuf>` và `storage::DataDirectory::{Persistent, Temporary}`; `ServoBuilder` thêm `image_decoder(Arc<dyn ImageCodec>)` (`#49663`, `2026-12-17`) |
| **Sửa lỗi `bottles/` ở `CWD`** | **CHƯA** (`SqliteEngine::memory()` dùng `base_dir: PathBuf::new()`) | **CHƯA** (giải quyết ở tầng Helix bằng `Opts::config_dir` hoặc vá nhỏ nếu cần) | **ĐÃ SỬA** (`SqliteEngine::memory(storage_directory)` + `data_directory.rs`) |
| **`crypto.subtle` (`WebCrypto`)** | `UNSUPPORTED:no-crypto-subtle` do **chưa bật Cargo feature `subtlecrypto`** (`dom_crypto_subtle_enabled` đã mặc định `true`) | **Có sẵn trong upstream `0.9.0`** (`SubtleCrypto.webidl` `12,616 B`, `servo-script-webcrypto-0.9.0`); **chưa build/test** (`NOT_TESTED`) | Tương tự (vẫn là feature `subtlecrypto`) |
| **CSS `@container`** | `UNSUPPORTED:color=rgb(220, 38, 38)` dù `engine.rs` đã bật `layout_css_container_queries_enabled: true` | Không đổi | Không thấy PR nào mở/sửa xong `@container` trong `v0.9.0...main` (`0` kết quả trực tiếp) |
| **CSS `:has()`** | `UNSUPPORTED:SyntaxError` | Không đổi | Có PR nâng cấp `Stylo` (`#50545`, `2026-12-14`), nhưng **chưa có bằng chứng** `:has()` hoạt động (`NOT_TESTED`) |
| **`MSE` / `EME` (YouTube)** | **KHÔNG CÓ** (0 WebIDL) | **KHÔNG CÓ** | **KHÔNG CÓ** (`0` PR merged khớp `MediaSource|MSE|EME` sau `2026-12-10`) |
| **Cải tiến web khác** | Nền `0.9.0`: `popover`, `:user-valid`/`:user-invalid`, HarfRust, `39/43 PASS` nội bộ | Thêm `crypto.subtle` (nếu bật & test đạt) | Service Worker `install` (`#50990`) & `updatefound` (`#50963`), lazy load `<img>` (`#50809`) & `<iframe>` (`#50842`), partial `RTCPeerConnection` offer/answer (`#50817`, `#50848`), screenshot borrow fix (`#50856`), IME forwarding (`#50824`), `vedro` SQLite (`#50878`) |
| **Build Windows MSVC & Asset** | **TESTED:** build Release thành công (`8m 06s`, `115.45 MB`). Asset upstream `servo-x86_64-windows-msvc.exe = 115,344,137 B` | **NOT_TESTED** (cần đo thời gian compile & tăng dung lượng từ crate crypto) | **NOT_TESTED**; rủi ro tăng dung lượng/OOM khi link MSVC trên `8 GB RAM` do kéo thêm `stylo` git rev và `windows-sys 0.101` |
| **WebRender & `WGL_NV_DX_interop`** | **TESTED:** `0` CPU fallback / `0` CPU readback trên `1080p` GUI | Không đổi pipeline GPU | Giữ `webrender 0.70.1` & `surfman 0.14.0`, nhưng phải **rebase lại `patches/servo-paint-0.9.0`** (`HelixTopDownMediaWrapper`) |
| **Bảo mật (`AppContainer`, `gaol`, `ipc-channel`)** | **TESTED:** `AppContainer Caps=0`, `Low IL 0x1000`, `Job 512 MiB`, exact-SID pipe ACL (`ipc-channel-0.23.2` patched) | Cần audit thêm bề mặt phụ thuộc của crate crypto khi bật `subtlecrypto` | **KHÔNG ĐỔI `gaol 0.2.1`**; vẫn thiếu sandbox Windows gốc; phải port lại toàn bộ 2 bản vá bảo mật lớn (`ipc-channel` + `servo-constellation`, ~`1,488` dòng diff) |
| **Happy Eyeballs (`servo-net`)** | Đã vá `300ms` (`patches/servo-net-0.9.0`) | Giữ nguyên | Upstream `components/net/connector.rs` **vẫn để `None`** → vẫn phải duy trì patch |
| **Chi phí & rủi ro di trú** | **Thấp (0 ngày di trú)** | **Thấp–Trung bình** (chỉ 1 feature flag + kiểm thử size/build) | **Rất cao** (breaking `Opts::config_dir`, git dependency `stylo`, nhảy `windows-sys 0.61 -> 0.101`, rebase 4 patch, kiểm định lại toàn bộ `106+` test & soak trên máy `8 GB RAM`) |

---

## 6. Đánh giá bộ nhớ, kích thước binary & bảo mật trên Windows 11 (`8 GB RAM`)

1. **Kích thước binary:** Bản upstream `v0.9.0` Windows MSVC (`115,344,137 B`) và `helix-servo.exe` Release (`115,445,248 B`) gần như bằng nhau (`+101 KB` cho toàn bộ lớp Helix shell/UI/WMF/AppContainer!). Bất kỳ bước chuyển sang `main` nào đều không giảm kích thước binary, thậm chí có thể phình thêm khi `vedro`/WebRTC/crate mới tiếp tục được đưa vào. Riêng việc bật feature `subtlecrypto` trên `0.9.0` có khả năng tăng dung lượng binary nhẹ–trung bình do nhóm crate mật mã thuần Rust (**`NOT_TESTED`**, phải đo bằng `dumpbin` nếu WP B/Coordinator bật thử).
2. **Bộ nhớ RAM (`8 GB` host):** `servo 0.9.0` đã được tinh chỉnh GC/thread pool trong [engine.rs](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/src/engine.rs#L545-L584) (`layout_threads: 2`, `thread_pool_workers_max: 2`, `js_mem_gc_high_frequency_high_limit_mb: 128`, `js_mem_gc_compacting_enabled: false` theo upstream `#47577`). `main` chưa có bản phát hành đóng dấu chứng minh giảm thêm bộ nhớ so với `0.9.0` trên workload Windows thực tế, trong khi biên dịch `main` từ git đòi hỏi RAM cao hơn để build/link trên máy `8 GB`.
3. **Bảo mật & khả năng duy trì patch:**
   - Giữ `0.9.0` giữ nguyên tính **bất biến và kiểm toán được** của 4 patch đã qua `106/106` bài test ở Phase 15 (`ipc-channel-0.23.2` chặn `S-1-15-2-1`, `servo-constellation-0.9.0` tách `ProcessSiteKey` + `AppContainer`).
   - Lưu ý kỹ thuật cần dọn ở một đợt bảo trì sau: đồng bộ lại file `patches/servo-paint-0.9.0.diff` với mã nguồn thực tế trong `patches/servo-paint-0.9.0/{lib.rs, painter.rs}` (hiện `.diff` đang thiếu hook Phase 14.3 `HelixTopDownMediaWrapper`).
   - Rủi ro `main` chuyển `stylo` sang git rev và `windows-sys` lên `0.101` làm giảm độ tái lập CI và tăng xác suất lệch API/ABI không cần thiết khi **không** có bản vá bảo mật CVE nào bắt buộc phải lên `main`.

---

## 7. Quyết định Kiến trúc (`ADR-0049`)

- **Mã quyết định:** **`ADR-0049`**
- **Tiêu đề:** Giữ nguyên (`KEEP`) `servo = "=0.9.0"` trong Phase 16 — không nâng cấp (`DO NOT UPGRADE`) lên nhánh git `main` chưa phát hành
- **Trạng thái:** **ĐỀ XUẤT ĐÃ CÓ BẰNG CHỨNG (`KEEP`)** — áp dụng cho Phase 16
- **Ngày:** `2026-12-26`

### Quyết định

**`KEEP` `servo = "=0.9.0"`** (pin hiện tại trên `crates.io` + 4 local patches hiện hành) cho toàn bộ Phase 16. **Không nâng cấp** lên `servo/servo` nhánh `main`.

### Cơ sở bằng chứng cốt lõi

1. **Không tồn tại bản phát hành ổn định mới hơn `0.9.0`:** Cả `crates.io` (`max_version = 0.9.0`, `2026-12-10`) lẫn GitHub Releases (`v0.9.0`, `2026-12-11`) đều dừng ở `0.9.0`.
2. **Nâng cấp lên `main` không giải quyết các blocker web lớn nhất của Phase 16:** Không có `MSE`/`EME` (`0` PR merged), không có bằng chứng đóng `@container` hay `:has()`, và `gaol = 0.2.1` vẫn chưa hỗ trợ `AppContainer` Windows.
3. **Chi phí phá vỡ và rủi ro tái lập quá cao:** `main` thay đổi breaking `Opts::config_dir` / `Opts::temporary_storage` → `DataDirectory` + `Opts::cache_directory`, chuyển `stylo` sang git rev `231ee85f...`, nhảy `windows-sys` từ `0.61` lên `0.101`, nâng MSRV lên `1.89.0`, và buộc phải port lại cả 4 patch (gồm `ipc-channel`, `servo-constellation`, `servo-net` Happy Eyeballs, và `servo-paint` `HelixTopDownMediaWrapper`).
4. **Hai vấn đề cấp bách (`crypto.subtle` và `bottles/`) giải quyết được ngay trên `0.9.0`:**
   - `crypto.subtle` **đã có sẵn** trong `servo-script-webcrypto-0.9.0` — chỉ cần WP B/Coordinator đánh giá bật Cargo feature `"subtlecrypto"` (kèm kiểm tra dung lượng binary/build trên `8 GB RAM`).
   - `bottles/` do `Opts::config_dir = None` kết hợp fallback `SqliteEngine::memory()` dùng `PathBuf::new()` — cần nối `Opts::config_dir` / `Opts::temporary_storage` trong `engine.rs` (và ghi nhận rõ giới hạn nếu cần vá thêm `servo-storage-0.9.0`).

### Điều kiện xem xét lại (`Revisit Triggers`)

Chỉ mở lại `ADR-0049` khi **đồng thời** thỏa mãn:
1. **`servo >= 0.10.0`** được phát hành chính thức trên `crates.io` **và** GitHub Releases (không phụ thuộc git rev `stylo`).
2. Release notes xác nhận chứa bản sửa `SqliteEngine::memory(storage_directory)` **và** ít nhất một nâng cấp tương thích web trọng yếu mà Helix đang thiếu (`@container`, `:has()`, hoặc `MSE`).
3. Hoàn tất nhánh thử nghiệm cô lập (PoC) trên Windows 11 `8 GB RAM` chứng minh:
   - Chuyển đổi sạch sang `DataDirectory` / `Opts::cache_directory`.
   - Rebase sạch cả 4 patch (kể cả `servo-paint` `HelixTopDownMediaWrapper` và `ipc-channel` exact-SID ACL).
   - Xác minh `AppContainer Caps=0`, `Low IL 0x1000`, `WGL_NV_DX_interop` (`0` CPU fallback trên `1080p`), và không tăng mạnh bộ nhớ Private/binary size hay làm OOM bước link MSVC.
   - Đạt lại `FORBIDDEN_DLL_HITS=0` và toàn bộ kiểm thử hồi quy Phase 16.

---

## 8. Bổ sung Kiến trúc Late-Stage: Helix Native Shields (`f300243..edaf1ba`)

> Tài liệu chi tiết đầy đủ: [PHASE-16-SHIELDS-REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-SHIELDS-REPORT.md) *(kiểm toán độc lập `shields-auditor`: **`CONDITIONAL PASS`**)*.

- **Crate độc lập `crates/helix-adblock/`** (`[workspace]` riêng, `MIT OR Apache-2.0`, `#![forbid(unsafe_code)]`): bọc Brave **`adblock-rust =0.14.0`** (`MPL-2.0`, `default-features = false`, `features = ["embedded-domain-resolver", "full-regex-handling"]`; tắt `single-thread` để `Send + Sync`, tắt `css-validation`/`content-blocking` để tránh xung đột `cssparser`/`selectors` với Servo).
- **Dual `Engine` (`CompiledEngines`):** tách riêng `ad_engine` (`easylist-core` + `hosts-core` + ad local lists) và `tracking_engine` (`easyprivacy-core` + privacy local lists) để bật/tắt độc lập `adblock_enabled` và `tracking_protection_enabled`; `cosmetic_filtering_enabled` độc lập.
- **Điểm chặn pre-dispatch trên `servo = "=0.9.0"`:** `WebViewDelegate::load_web_resource` ([engine.rs](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/src/engine.rs#L332-L352), được gọi từ `patches/servo-net-0.9.0/fetch/methods.rs:558`) gọi `load.intercept(WebResourceResponse::new(url)).cancel()` khi bị chặn. Không bao giờ chặn navigation top-level (`Destination::Document`).
- **Bản vá 1 dòng `patches/servo-net-0.9.0/request_interceptor.rs:35` (`44f3a70`):** đổi `url: request.url()` → **`url: request.current_url()`** để bịt lỗ hổng bypass redirect (`301`/`307`) khiến request đích lọt qua filter hook ở upstream Servo `0.9.0`.
- **Cosmetic CSS thuần (`cosmetic.rs`):** inject idempotent `<style id="helix-shields-cosmetic" data-helix-shields="1">` tại `LoadStatus::HeadParsed` và `LoadStatus::Complete`; sanitize chặt selector (`MAX_SELECTOR_LEN = 512`, chặn `{ } < > ; \0 \r \n url( @import expression(`) và giới hạn tối đa `MAX_COSMETIC_SELECTORS = 512`. Scriptlet (`##+js(...)`) và procedural cosmetic rules bị bỏ qua an toàn (`unsupported_scriptlet_skipped = true`).
- **Cập nhật & lưu trữ an toàn:** `atomic_write_file()` cho `shields_config.cfg` (`0` ghi đĩa trong `--private`); `apply_validated_list_update()` theo cơ chế validate-before-swap (chặn rỗng, > `32 MiB`, NUL, non-UTF-8, 0 rule hợp lệ, non-`https://`); transport HTTP cắm ngoài qua `ListFetcher` (chưa gắn fetcher mặc định để không thêm TLS stack xung đột `aws-lc-rs`/`ring`).
- **Native Shields UI (`d85c258`):** `src/{chrome,input,tabs,window}.rs` bổ sung nút Shield + badge `#E85D3F` (`ACCENT_SHIELD`), popover panel tối (`SHIELDS FOR THIS SITE`, `AD BLOCK`, `TRACKING`, `COSMETIC`, danh sách bộ lọc + `REFRESH` + `last_error`), phím tắt **`Alt+S`** (`BrowserShortcut::ToggleShieldsPanel`), và bộ đếm theo tab `TabRegistry::blocked_counts`.

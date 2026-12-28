# Báo cáo Tổng kết Phase 16 (`PHASE-16-REPORT`) — Helix Browser

## Gói bổ sung giao diện Helix Purple

Bản Release Windows mới dùng phông Segoe, biểu tượng vector và menu điều khiển trực tiếp trên Winit/Surfman. Thay đổi nằm trong Phase 16 trên nền `88f7506`. [Báo cáo UI/UX](PHASE-16-UI-UX-REPORT.md) ghi kết quả từng tiêu chí, phạm vi đo và các phần còn thiếu. [Hệ thống thiết kế](PHASE-16-DESIGN-SYSTEM.md) mô tả thành phần và bảng màu. Có thể mở [bộ ảnh so sánh cục bộ](screenshots/ui/index.html) trong trình duyệt hoặc xem trực tiếp [trước](screenshots/ui/before_empty.png) và [sau](screenshots/ui/empty.png).

**CONDITIONAL PASS** với 11 tiêu chí đạt và 5 tiêu chí đạt có điều kiện. [84 bài hồi quy đã đạt](PHASE-16-TEST-RESULTS.md). Rà soát độc lập xác nhận 15 trạng thái bắt buộc trên Windows 125%. [Ba lượt đo 180 giây](PHASE-16-MEMORY-BENCHMARK.md) kết thúc sạch, chất lượng phát 1080p còn hạn chế.

Các bảng Wave 1 và Shields bên dưới phản ánh những bản dựng trước khi thiết kế lại. Gói UI không thay đổi quyết định giữ Servo 0.9.0 hay kết luận chưa phát hành Beta/GA.


- **Nhánh làm việc:** `feature/phase-16-compatibility-release` (gốc `279c9b2`; `main @ 36a9fd0` & 19 crate gốc giữ nguyên)
- **Các commit cục bộ Wave 1:** `997c3bf`, `e588da9`, `02c3f6e`, `e1ef184`, `364143f` *(chưa push/merge/tạo PR)*
- **Ngày tổng hợp:** `2026-12-26`
- **Thư mục dữ liệu gốc:** `docs/phase-16/data/` · **Ảnh chụp kiểm chứng:** `docs/phase-16/screenshots/`
- **Bảo toàn hiện trạng:** `bottles/` giữ nguyên `7` tệp (không xóa/sửa); **`BOTTLES_LEAKED_SITES=0`** trong toàn bộ lần chạy Phase 16.

---

## 1. Bộ tài liệu Phase 16 (10/10)

1. [PHASE-16-ARCHITECTURE.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-ARCHITECTURE.md) — Kiến trúc & quyết định `ADR-0049` (`KEEP servo = "=0.9.0"`)
2. [PHASE-16-COMPATIBILITY-MATRIX.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-COMPATIBILITY-MATRIX.md) — Ma trận 36 khóa API + 14 site thực tế (raw & trực quan)
3. [PHASE-16-MEMORY-BENCHMARK.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-MEMORY-BENCHMARK.md) — Attribution `A–L` & so sánh công bằng Brave `159.1.101.68` `A–J`
4. [PHASE-16-MEDIA-REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-MEDIA-REPORT.md) — Codec WMF, sửa `duration_ms`, GPU zero-copy & nút thắt `1080p` seek-loop
5. [PHASE-16-SECURITY-AUDIT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-SECURITY-AUDIT.md) — Gia cố đã sửa, ranh giới đã kiểm chứng & rủi ro mở
6. [PHASE-16-STABILITY-REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-STABILITY-REPORT.md) — 3 bài soak `180s` (gồm pháp y Run 1)
7. [PHASE-16-RELEASE-READINESS.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-RELEASE-READINESS.md) — Đóng gói Portable ZIP, SHA-256, CI YAML & điều kiện GA
8. [PHASE-16-TEST-RESULTS.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-TEST-RESULTS.md) — 29/29 targets (`135/135 PASS`), `fmt`/`clippy`/build/`helix-media-lib`
9. [PHASE-16-DEPENDENCY-AUDIT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-DEPENDENCY-AUDIT.md) — `dumpbin /dependents` (`41` DLL, `FORBIDDEN_DLL_HITS=0`)
10. `PHASE-16-REPORT.md` — Tài liệu tổng hợp này
11. [PHASE-16-SHIELDS-REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-SHIELDS-REPORT.md) — **Helix Native Shields** (`helix-adblock` / Brave `adblock-rust 0.14.0`, `request.current_url()`, A–I benchmark, 11 site ON/OFF, 2×180s soak) *(kiểm toán độc lập `shields-auditor`: **`CONDITIONAL PASS`**)*

---

## 2. Bảng Cổng Nghiệm thu Phase 16 (`G1`–`G12`, sau kiểm toán độc lập `code-auditor-p16`)

| Cổng | Hạng mục | Trạng thái | Bằng chứng cốt lõi |
|---|---|---|---|
| **G1** | Đánh giá kiến trúc & nâng cấp Servo (`ADR-0049`) | **`PASS`** | `crates.io` max `0.9.0`; quyết định `KEEP servo = "=0.9.0"`, truy vết gốc lỗi `bottles/` và `subtlecrypto`. |
| **G2** | Sửa rò rỉ `bottles/` & quản lý profile | **`PASS`** | Nối `Opts::config_dir` / `temporary_storage=false` (`e1ef184`); `BOTTLES_LEAKED_SITES=0`; `bottles/` giữ nguyên `7` tệp. |
| **G3** | Hoàn thiện CLI & UX đa hồ sơ (`--version`, `--user-data-dir`, `--private`, `--new-window`, `--new-tab`) | **`PASS`** | `phase16_cli_profile` `11/11 PASS`; sửa session restore & lỗi `exit=-3` PowerShell 5.1 (`14/14 exit=0`). |
| **G4** | Tương thích Web API & 14 website thực tế | **`PARTIAL`** | API: `27 PASS/true`, `2 FAIL` (`webAnimations`, `cacheApi`), `1 PENDING` (`serviceWorker`), `6 UNSUPPORTED`. 14 site trực quan: `4 PASS / 6 PARTIAL / 1 BLOCKED_BY_UPSTREAM (YouTube) / 3 BLOCKED_BY_AUTH / 0 FAIL`. |
| **G5** | Đường Media WMF, Zero-copy GPU & Codec trung thực | **`PASS` *(non-DRM)*** | `phase16_media_mse` `4/4 PASS`; sửa `duration_ms`; GUI `1080p` & `10+1` `cpu_fallback=0, cpu_readback=0`; `AV1`/`MSE`/`EME` báo trung thực `Unsupported`/`BLOCKED`. |
| **G6** | Benchmark bộ nhớ `A–L` & so sánh công bằng Brave `A–J` | **`PASS` *(có ghi chú)*** | `HELIX_A_REVERIFY`: `236.70 MB Priv / 146.01 MB WS`; `C_10_BLANK`: Helix thấp hơn Brave `−39.02 MB Priv / −290.82 MB WS`; `1080p`: Helix cao hơn Brave `+117.21 MB Priv` (Media Utility `163.4 MB`); `BRAVE_J` `after_close_delta=N/A`. |
| **G7** | 3 bài soak độ bền `180s` (Idle / Media / Mixed) | **`PARTIAL` *(đủ bằng chứng 180s)*** | Idle Run 2 sạch: **`-37.51 MB` (`358.85→321.34 MB`), `EXIT_CODE=0`**. Media `1080p`: `Priv` phẳng (`223.73 MB`), `underruns=8` phẳng, `errors=0`, **nhưng `dropped=3369/5250` (CPU readback + seek 5s)**. Mixed: `418.7→539.8 MB` (nhiễm `session.cfg` từ Run 1). **>180s: `NOT_TESTED`**. |
| **G8** | Gia cố & hồi quy bảo mật | **`CONDITIONAL PASS`** | `phase16_security_regression` `8/8 PASS`; gia cố `security.rs`, `pipe.rs:209`, `broker.rs` (`MAX_RENDERER_BRIDGE_PLAYERS=16`), `tabs.rs:31` (`MAX_DESTROYED_TAB_TOMBSTONES=1024`). **Còn 2 mục `MEDIUM` mở** (bắt buộc sửa trước Beta/GA): `broker.rs:1324-1363` (va chạm `player_id` liên phiên) và `patches/ipc-channel-0.23.2.diff`. |
| **G9** | Biên dịch Release, `fmt`, `clippy` & Test suite | **`PASS` *(lưu ý `helix-media-lib`)*** | `FMT_EXIT=0`, `CLIPPY_EXIT=0`, `RELEASE_BUILD_EXIT=0`, `115,422,208 B` (`-23,040 B` vs Phase 15), **`135/135 PASS`** (`29/29` targets). `helix-media-lib` `EXIT=101` (lỗi cấu hình workspace). |
| **G10** | Đóng gói Portable ZIP & Kiểm tra DLL cấm | **`PASS` *(unsigned)*** | `OVERALL_STATUS=PASS`, ZIP `42,683,101 B` (`SHA256: 42ab3053...`), `--version`/`--help` `exit=0`, `FORBIDDEN_DLL_HITS=0`, `AUTHENTICODE_STATUS=NotSigned`. |
| **G11** | Quy trình CI/CD GitHub Actions | **`LOCAL_PASS` / Cloud `NOT_TESTED`** | `.github/workflows/helix-phase16-ci.yml` (`YAML_SAFE_LOAD=OK`, `0` tabs, soak thủ công `180s`); chưa chạy trên GitHub cloud. |
| **G12** | **Kiểm toán mã nguồn độc lập (`code-auditor-p16`)** | **`CONDITIONAL PASS`** | **Không có tuyên bố sai lệch (`0 fabricated claims`)**, `0` `unsafe`/dep mới, `main`/`19` crate gốc/`bottles/` nguyên vẹn. **Phát hiện 1 mục `MEDIUM` mới:** `crates/helix-media/src/broker.rs:1324-1363` (`CreatePlayer` chưa kiểm tra va chạm `player_id` toàn cục trong `st.players` & thiếu rollback khi `send_raw` lỗi). |

### Kết luận phát hành cuối cùng (`code-auditor-p16`)
- **`CONDITIONAL GO`** cho bản **portable preview nội bộ / nghiên cứu** (Windows x64, không ký số).
- **`NO-GO`** cho bản **public Beta / GA** cho tới khi đóng 2 mục `MEDIUM` bảo mật (`broker.rs:1324-1363`, `patches/ipc-channel-0.23.2.diff`), thêm test hồi quy bridge ownership/cap, ký số Authenticode, test máy Windows sạch & soak dài hạn >180s.

---

## 3. Tóm tắt trung thực các phát hiện nổi bật & giới hạn còn lại

- **Thành tựu chính:**
  - Sửa dứt điểm lỗi rò rỉ `bottles/` do `TempDir` drop sớm trong `servo-storage-0.9.0` thông qua `Opts::config_dir`.
  - Hoàn thiện bộ CLI Phase 16, sửa `session restore`, sửa lỗi `exit=-3` của trình chạy PowerShell 5.1 (`14/14` website thực tế `exit=0`).
  - Xác nhận **`135/135 PASS`** (29/29 test targets `helix-servo-shell`), **`FORBIDDEN_DLL_HITS=0`**, giảm kích thước `helix-servo.exe` **`23,040 B`**, đóng gói portable `40.71 MiB` chạy sạch từ `%TEMP%`.
  - Giữ đường trình diễn video GPU GUI zero-copy (`cpu_fallback=0, cpu_readback=0` trên `1080p` và `10 tabs + video`).
  - Idle soak `180s` sạch (`--private`) thu hồi **`-37.51 MB Priv`**, **`-98.68 MB WS`**, **`WS Priv` còn `13.04 MB`**.
- **Giới hạn đã biết / Chưa kiểm thử:**
  - **Độ ổn định dài hạn (>180 giây): `NOT_TESTED`** (chỉ chạy đúng `180s` theo chính sách Phase 16).
  - **Ký số, MSI/NSIS, auto-updater, máy Windows sạch không có MSVC/VC++ Redist: `NOT_TESTED`** (`AUTHENTICODE_STATUS=NotSigned`).
  - **GitHub Actions cloud CI: `NOT_TESTED`** (chưa push nhánh).
  - **Media `1080p` seek-loop qua `media_benchmark` (CPU readback):** rớt `3,369/5,250` khung (`64.2%`), `p95_drift=956.1ms` dưới vòng seek dồn dập `5s`.
  - **Tính năng Web upstream:** thiếu `MSE`/`EME`/DRM (YouTube adaptive), `WebCrypto` (`subtlecrypto`), `WebGL`, `requestIdleCallback`, CSS `:has()`, CSS `@container`; `cacheApi` (`cache.put is not a function`) & `webAnimations` `FAIL`; `serviceWorker` `PENDING`.
  - **Open risks bảo mật:** `patches/ipc-channel-0.23.2.diff` (`MEDIUM`) và các mục `LOW` ghi rõ trong [PHASE-16-SECURITY-AUDIT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-SECURITY-AUDIT.md).
  - **Vệ sinh repo:** `dist/` chưa nằm trong `.gitignore`; `soak_mixed_180s` nên chạy lại với `--private --user-data-dir <temp>` sạch; `crates/helix-media/Cargo.toml` cần cấu hình `[workspace]` để chạy test đơn lẻ không trả `EXIT=101`.

---

## 4. Tích hợp Late-Stage: Helix Native Shields (`f300243..edaf1ba`)

> **Trạng thái kiểm toán độc lập `shields-auditor`:** **`CONDITIONAL PASS`** (Internal Preview / Research Portable: **`CONDITIONAL GO`**; Public Beta / GA: **`NO-GO`**). Chi tiết đầy đủ tại [PHASE-16-SHIELDS-REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-SHIELDS-REPORT.md#L270).

- **4 commit cục bộ trên nền `d5a809e`:**
  - `f300243` — `crates/helix-adblock` độc lập bọc Brave `adblock-rust =0.14.0` (`MPL-2.0`, dual `Engine`, `#![forbid(unsafe_code)]`, `14/14 PASS`).
  - `44f3a70` — Chặn pre-dispatch tại `WebViewDelegate::load_web_resource`, **sửa lỗi redirect bypass Servo 0.9.0** (`request_interceptor.rs:35`: `request.url() -> request.current_url()`), cosmetic CSS thuần (capped `512`), CLI flags & `SHIELDS_STATS` (`4/4 PASS`).
  - `d85c258` — Giao diện Native Shields UI (nút Shield & badge `#E85D3F`, popover panel tối, `Alt+S`, đếm chặn theo tab trong `TabRegistry`, `6/6 PASS`).
  - `edaf1ba` — Harness đánh giá A/B (`A–I`), 11 site `ON` vs `OFF` + allowlist check và `2×180s` soak (`tools/phase16_shields_eval.ps1`).
- **Tóm tắt bằng chứng đã xác minh:**
  - Regression: **`72/72 PASS`** trên `15/15` test suites (`shields_regression_tests.txt`), `helix-adblock` **`14/14 PASS`**.
  - Kích thước Release (`thin-LTO`): `helix-servo.exe = 118,417,408 B` (**`+2,995,200 B` / `+2.86 MiB`** vs `115,422,208 B` trước Shields), `FORBIDDEN_DLL_HITS=0`.
  - Portable ZIP cập nhật: `43,552,749 B` (`41.54 MiB`), `ZIP_SHA256=9c6dea7d2da266a8cd51a6a050a98af81380cf1a66c523b980ae8a718e0ec346`, `AUTHENTICODE_STATUS=NotSigned` *(lưu ý `packaging_verify.txt` ghi `GIT_HEAD=d5a809e` vì chạy ngay trước khi commit 4 commit Shields)*.
  - A/B `A–I`: nạp `112` rule mất `0–2 ms` (`2,681` rule mất `3–7 ms`), chặn trước mạng (`pagead=0, adserver=0`), `BOTTLES_LEAKED_SCENARIOS=0`.
  - 11 site `ON` vs `OFF`: `ALLOWLIST_CHECK=PASS`, `BOTTLES_LEAKED_RUNS=0`; **lưu ý `youtube_on` bị timeout kill `exit=-1` sau khi đạt `status=complete`** (và YouTube adaptive playback vẫn `BLOCKED_BY_UPSTREAM` do thiếu `MSE`/`EME`).
  - `2×180s` soak với Shields (`--private`): Idle **`-61.97 MB`** (`322.9→260.93 MB`), Mixed **`-32.89 MB`** (`407.25→374.36 MB`, `cpu_fallback=0, cpu_readback=0`); cả hai `EXIT_CODE=0`, `BOTTLES_LEAKED=False`. **`>180s`: `NOT_TESTED`.**
  - **3 mục `MEDIUM` Shields mới từ `shields-auditor` (bắt buộc đóng trước Public Beta/GA):** (1) thiếu `THIRD-PARTY-LICENSES.md` (`MPL-2.0` / filter-list attributions) & hướng dẫn cờ CLI Shields trong gói `dist/`; (2) race lost-update/split-state trong `apply_validated_list_update` (`engine.rs:742-795`, `lists.rs:340-353`); (3) `youtube_on` timeout kill `exit=-1` sau `status=complete` ở bộ 11 site.
  - **Không tuyên bố ngang bằng đầy đủ với Brave Shields hay uBlock Origin** (scriptlets/procedural rules `UNSUPPORTED`/skipped; chưa gắn live HTTPS fetcher mặc định).

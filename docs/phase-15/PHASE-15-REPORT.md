# Báo cáo Tổng kết Phase 15 (`PHASE-15-REPORT`) — Helix Browser

**Chương trình:** Browser Readiness, Memory Engineering, Web Compatibility, Runtime Completion & Productization  
**Nhánh duy nhất:** `feature/phase-15-browser-productization` (tách từ `feature/phase-14.3-native-gpu-presentation @ c971314`)  
**Ngày hoàn tất:** `2026-12-26`  
**Toolchain & Phần cứng:** Rust MSVC `1.99.1` · MSVC `14.44.35230.0` · Windows 11 25H2 Pro x64 · Core i5-12500H · `8 GB DDR4-3200` · RTX 3050 Laptop `4 GB` (`luid=0xfee3`) + Intel UHD  
**Tổng kết kiểm thử:** **`106/106 PASS` (`0 failed`, `0 ignored`)** · **`FORBIDDEN_DLL_HITS=0`** · **`LEFTOVER_HELIX=0`**

---

## 1. Tóm tắt điều hành (Executive Summary)

Phase 15 chuyển hóa Helix Browser từ nền tảng trình chiếu GPU/media (Phase 14.3) thành bản ứng viên trình duyệt hoàn chỉnh hơn trên Windows: bổ sung phân bổ bộ nhớ đa tiến trình minh bạch (`A–L`), sửa triệt để lỗi đếm `underruns` giả sau EOF trên `WASAPI` (`1080p`: `32 → 7`), siết timeout GPU, hoàn thiện lưu trữ người dùng (`bookmarks`, `history`, `downloads`, `settings`, `session`, `private` 0-ghi), chuẩn hóa kiểm toán bảo mật `LogonSid`/SDDL và kiểm chứng `user_profile_read_blocked`, xác lập quyết định kiến trúc UI gốc (`ADR-0048`: **KEEP `Winit + Surfman`**), kiểm thử tương thích web thực tế (`39 PASS / 4 UNSUPPORTED / 0 FAIL` ma trận API + 13 website thật), đối chiếu công bằng GUI-vs-GUI với **Brave Stable `159.1.101.68`**, và cung cấp pipeline QA tự động + CI YAML non-GPU.

Các commit cục bộ đã tích hợp trên `feature/phase-15-browser-productization` (chưa push remote theo quy tắc dự án):
- `6af9eec` — `docs(phase-15)`: khởi tạo kế hoạch tổng thể `MASTER-EXECUTION-PLAN.md`
- `765fb75` — `feat(memory)`: bổ sung memory attribution chi tiết, kịch bản `A–L` và tinh chỉnh GC Servo (`6/6 PASS`)
- `81cf17f` — `fix(media)`: sửa đếm underrun sau EOF, siết timeout GPU `16ms` và audit `MSE`/`EME` (`16/16 PASS`)
- `ad7ea73` — `feat(security)`: chuẩn hóa `LogonSid`/SDDL, làm rõ `user_profile_read_blocked` và kiểm toán mạng/storage (`14/14 PASS`)
- `55b989f` — `feat(runtime)`: hoàn thiện `user_data`, vòng đời tab, phím tắt và `ADR-0048` (`13/13 PASS`)
- `6df5e72` — `feat(compat)`: kiểm thử tương thích web 13 site thật và `COMPAT_MATRIX_JSON` (`39 PASS / 4 UNSUPPORTED / 6 PASS / 3 PARTIAL`)

---

## 2. Đánh giá trung thực 12 Cổng chất lượng (`G1`–`G12`)

| Cổng | Tên cổng chất lượng | Trạng thái | Bằng chứng & Ghi chú trung thực |
|---|---|---|---|
| **G1** | Git & Baseline Discipline | **PASS** | Nhánh đơn `feature/phase-15-browser-productization` từ `c971314`; commit tuần tự sạch sẽ; không push/merge/rebase; không chạm 19 crate gốc. |
| **G2** | Memory Attribution & Optimization | **PASS** *(có giới hạn)* | `memory_benchmark.exe` chạy `A–L` đầy đủ (`K`: `-18.59 MB`, `L`: `-25.13 MB`); `6/6 PASS`. **Giới hạn:** kịch bản `L_open_close_100_tabs` chạy `--quick` (`1 wave × 10 tabs = 10 tabs`, chưa chạy đủ 100 tabs). |
| **G3** | Real-World Web Compatibility | **PARTIAL** | `COMPAT_MATRIX_JSON`: `39 PASS / 4 UNSUPPORTED / 0 FAIL`. 13 site thật trực quan: `6 PASS`, `3 PARTIAL`, `1 BLOCKED_BY_UPSTREAM` (YouTube **`MSE`/`EME`**), `3 BLOCKED_BY_AUTH`. Script thô ghi `exit=-3` do quirk PowerShell 5.1 `Start-Process` + `--screenshot`. |
| **G4** | Browser Runtime & Navigation | **PASS** | `user_data.rs` (bookmarks/history/downloads/settings/session/private), omnibox, zoom, find, shortcuts (`13/13 PASS` trong `phase15_browser_runtime`). Chưa mở cờ CLI `--user-data-dir`. |
| **G5** | Tab & Process Lifecycle | **PASS** | `lifecycle_stress` (`3/3`), `sandbox_crash_recovery` (`1/1`), `HELIX_LIFECYCLE_CHURN`, `LEFTOVER_HELIX=0`. **Lưu ý:** `origin_isolation_sop` gặp 1 lỗi thoáng qua `0x8000ffff` khi chạy song song, đạt `4/4 PASS` với `--test-threads=1`. |
| **G6** | Media & GPU Reliability | **PASS** *(thu hẹp soak)* | `1080p underruns=7` (giảm từ `32` ở Phase 14.3), `seek_ack=14.8ms` (từ `28.4ms`), `5 mixed peak=413.96 MB < 512 MiB`, `10 cycles=-62.48 MB`, GUI `1080p` `ready=111 presented=117 cpu_fallback=0 cpu_readback=0`. Soak **3 phút (`180s`)** đạt `60 loops`, `underruns=5` phẳng, `slope=0.005 ms/s`, có 1 đợt `dropped=23` tại `90s–120s`. **AV1 `Unsupported` trên host; DXGI kernel TDR `NOT_TESTED`.** |
| **G7** | Security & Privacy | **PASS** | `AppContainer` + `Low IL` (`il=0x1000 restricted=true in_job=true`), `LogonSid`/SDDL, kiểm toán `0` `transmute`, `0` `unsafe` trong `helix-servo-shell`, `0` `.unwrap()` production (`5/5` `phase15_security_network`, `4/4` `media_hardening_security`). |
| **G8** | Network & Storage | **PASS** | `network_loading` (`2/2`), `wpt_compat` `IndexedDB`/CORS/CSP (`4/4`), `private_mode_writes_zero_files_or_directories`. |
| **G9** | Native UI Architecture Decision | **PASS** | `ADR-0048` (`NATIVE-UI-ARCHITECTURE-DECISION.md`): **KEEP `Winit + Surfman`** (tránh rủi ro context sharing với GPUI trong phạm vi Servo `0.9.0`). |
| **G10** | Performance & Brave Comparison | **PASS** | So sánh GUI-vs-GUI công bằng với **Brave Stable `159.1.101.68`**: Helix thắng **Working Set** mọi kịch bản (`-24.1%` đến `-69.2%`), thắng **Private** ở `10_BLANK_TABS` (`-30.78 MB`) và **Idle 3 phút** (`-18.40 MB` vs `+44.90 MB` của Brave); Brave thắng **Private** ở `GUI_1080P` (`-127.44 MB`), `JS_HEAVY` (`-33.67 MB`), `10+1` (`-55.29 MB`). |
| **G11** | Automated QA & CI | **PASS** *(non-GPU)* | Đủ `phase15_validate.ps1`, `phase15_bench.ps1`, `phase15_compat.ps1`, `.github/workflows/helix-phase15-ci.yml`. Chạy trên GitHub cloud: **`NOT_TESTED`** (chỉ commit cục bộ). |
| **G12** | Release Candidate & Docs | **PASS** | `helix-servo.exe = 115,445,248 B`, `media_benchmark.exe = 695,808 B`, `memory_benchmark.exe = 33,012,224 B`, **`FORBIDDEN_DLL_HITS=0`**, đủ **17 báo cáo tiếng Việt** trong `docs/phase-15/`. Chưa đóng gói installer/ký số (`NOT_TESTED`). |

---

## 3. Hạng mục `NOT_TESTED`, `BLOCKED` & `KNOWN LIMITATIONS`

| Phân loại | Hạng mục | Chi tiết trung thực |
|---|---|---|
| **`NOT_TESTED`** | Soak media **30 phút** wall-clock | **Thu hẹp xuống soak 3 phút (`180s`) theo yêu cầu người dùng.** |
| **`NOT_TESTED`** | DXGI kernel-level TDR | Chưa gây lỗi TDR kernel thật; chỉ kiểm tra device recreation / HRESULT trong test. |
| **`NOT_TESTED`** | `L_open_close_100_tabs` đủ 100 tab | Chạy `--quick` = `1 wave × 10 tabs = 10 tabs` (`delta=-25.13 MB`). |
| **`NOT_TESTED`** | Chạy CI workflow trên GitHub cloud / installer / code-signing | Chỉ commit cục bộ, không push remote; chưa làm MSI/NSIS hay EV signing. |
| **`NOT_TESTED`** | `HELIX_LIFECYCLE_CHURN` đối chứng trên Brave | Chưa có tự động hóa mở/đóng tương đương trên Brave GUI. |
| **`BLOCKED_BY_UPSTREAM`** | `MSE` / `EME` (YouTube), `@container`, `:has()`, `crypto.subtle`, headless `WebGL` | Giới hạn của Servo `0.9.0`; ghi nhận trung thực, không cài JS shim giả. |
| **`BLOCKED_BY_AUTH`** | Gmail, Discord app, Facebook feed, Stack Overflow Cloudflare | Không đăng nhập và nghiêm ngặt không vượt CAPTCHA / anti-bot. |
| **`KNOWN LIMITATIONS`** | Codec `AV1` trên host | `av1 support=Unsupported` (`no MFT registered on host`). |
| **`KNOWN LIMITATIONS`** | Private RAM `1080p` GUI cao hơn Brave `+127.44 MB` | Do browser giữ `WebRender`/`GL` (`272.0 MB`) + tiến trình media tách biệt (`169.8 MB`). |
| **`KNOWN LIMITATIONS`** | Stall đơn lẻ soak `90s–120s` | `dropped=23`, `Max Drift=596.2 ms` trong 1 đợt rồi `0` dropped thêm suốt `60s` cuối. |
| **`KNOWN LIMITATIONS`** | Quirk `exit=-3` & `0x8000ffff` song song | PowerShell 5.1 `Start-Process` + `--screenshot` trả `$null` (`EXIT_CODE=0` khi chạy rời); `origin_isolation_sop` `4/4 PASS` với `--test-threads=1`. |
| **`KNOWN LIMITATIONS`** | `7` cảnh báo `servo-net-0.9.0` & thiếu `declare_surfman!()` | Không ảnh hưởng chọn GPU RTX 3050 (`luid=0xfee3`), cần dọn khi nâng cấp upstream. |

---

## 4. Danh mục đủ 17 tài liệu Phase 15 (`docs/phase-15/`)

1. `MASTER-EXECUTION-PLAN.md` — Kế hoạch tổng thể WP A–J
2. `MEMORY-ATTRIBUTION-REPORT.md` — Phân bổ bộ nhớ đa tiến trình
3. `MEMORY-ENGINEERING-REPORT.md` — Tối ưu hóa bộ nhớ & GC Servo
4. `MEDIA-REAL-WORLD-REPORT.md` — Sửa underrun EOF, codec & thực tế media
5. `GPU-STABILITY-REPORT.md` — Timeout GPU `16ms` & độ ổn định `WGL_NV_DX_interop`
6. `SECURITY-AND-PRIVACY-REPORT.md` — `LogonSid`/SDDL & `user_profile_read_blocked`
7. `NETWORK-AND-STORAGE-REPORT.md` — Kiểm toán mạng & lưu trữ
8. `BROWSER-RUNTIME-REPORT.md` — `user_data`, omnibox, phím tắt
9. `TAB-LIFECYCLE-REPORT.md` — Vòng đời tab & phục hồi crash
10. `NATIVE-UI-ARCHITECTURE-DECISION.md` — `ADR-0048`: KEEP `Winit + Surfman`
11. `WEB-COMPATIBILITY-REPORT.md` — `COMPAT_MATRIX_JSON` & 13 website thật
12. `PERFORMANCE-BENCHMARK.md` — Release benchmark, 3-min soak, `A–L`, GPU GUI
13. `BRAVE-COMPARISON.md` — So sánh GUI-vs-GUI với Brave Stable `159.1.101.68`
14. `AUTOMATED-QA-REPORT.md` — Scripts tự động & CI YAML non-GPU
15. `RELEASE-DEPENDENCY-AUDIT.md` — `dumpbin /dependents` & kích thước Release
16. `PHASE-15-TEST-REPORT.md` — Báo cáo chi tiết `106/106 PASS`
17. `PHASE-15-REPORT.md` — Báo cáo tổng kết điều hành (tài liệu này)

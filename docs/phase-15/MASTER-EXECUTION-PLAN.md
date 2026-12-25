# Kế hoạch thực thi tổng thể Phase 15 (`MASTER-EXECUTION-PLAN`) — Helix Browser

**Chương trình:** Browser Readiness, Memory Engineering, Web Compatibility, Runtime Completion & Productization  
**Nhánh duy nhất:** `feature/phase-15-browser-productization` (tách trực tiếp từ `feature/phase-14.3-native-gpu-presentation @ c9713141ed5df3b569c240d8026f0445703b789b`)  
**Ngày khởi tạo:** 2026-12-25  
**Giới hạn phần cứng:** Intel Core i5-12500H · `8 GB DDR4-3200` single-channel · RTX 3050 Laptop `4 GB` + Intel UHD · NVMe SSD · Windows 11 25H2 Pro x64 · Rust MSVC `1.99.1` · `CARGO_BUILD_JOBS=2`.

> **Quy tắc bất biến về bộ nhớ build:** Không chạy song song nhiều tiến trình `cargo build` / `cargo test` trên máy 8 GB RAM. Mọi worker sử dụng `workspace: "inherit"` với quyền sở hữu tệp **hoàn toàn tách biệt (disjoint file ownership)** và điều phối lượt biên dịch qua Coordinator / `qa-release`.

## 1. Phạm vi Work Packages (WP A – WP J)

| WP | Tên gói công việc | Agent phụ trách | Đợt (Wave) | Mức độ phức tạp | Báo cáo đầu ra (`docs/phase-15/`) |
|---|---|---|---|---|---|
| **WP A** | Browser Memory Attribution & Engineering | `memory-eng` | Wave 1 | Cao | `MEMORY-ATTRIBUTION-REPORT.md`, `MEMORY-ENGINEERING-REPORT.md` |
| **WP B** | Real-World Web Compatibility & WPT | `web-compat` | Wave 2 | Cao | `WEB-COMPATIBILITY-REPORT.md` |
| **WP C** | Media & GPU Reliability (EOF underrun, 37 drop, codecs) | `media-gpu` | Wave 1 | Cao | `MEDIA-REAL-WORLD-REPORT.md`, `GPU-STABILITY-REPORT.md` |
| **WP D** | Browser Runtime & Tab Lifecycle Completion | `browser-ux` | Wave 1 | Cao | `BROWSER-RUNTIME-REPORT.md`, `TAB-LIFECYCLE-REPORT.md` |
| **WP E** | Security, Privacy & `user_r`/`child_spawn` Proof | `security-net` | Wave 1 | Trung bình | `SECURITY-AND-PRIVACY-REPORT.md` |
| **WP F** | Native UI Architecture Evaluation (GPUI vs Winit+Surfman) | `browser-ux` | Wave 1 | Trung bình | `NATIVE-UI-ARCHITECTURE-DECISION.md` |
| **WP G** | Network & Storage Audit/Verification | `security-net` | Wave 1 | Trung bình | `NETWORK-AND-STORAGE-REPORT.md` |
| **WP H** | Fair GUI-vs-GUI Brave Benchmark & Soaks (3m + 30m) | `qa-release` | Wave 2 | Cao | `PERFORMANCE-BENCHMARK.md`, `BRAVE-COMPARISON.md` |
| **WP I** | Automated QA Harness & CI Workflow | `qa-release` | Wave 2 | Trung bình | `AUTOMATED-QA-REPORT.md`, `PHASE-15-TEST-REPORT.md` |
| **WP J** | Release Candidate, `dumpbin` & Productization Report | `qa-release` | Wave 2 | Trung bình | `RELEASE-DEPENDENCY-AUDIT.md`, `PHASE-15-REPORT.md` |

## 2. Sơ đồ phụ thuộc (Dependency Graph)

```mermaid
flowchart LR
    Base["Baseline 14.3 (c971314)"] --> Plan["MASTER-EXECUTION-PLAN.md"]
    Plan --> WPA["WP A: memory-eng"]
    Plan --> WPC["WP C: media-gpu"]
    Plan --> WPD["WP D+F: browser-ux"]
    Plan --> WPE["WP E+G: security-net"]
    WPA --> Int["Coordinator Integration & Serialized MSVC Build/Test"]
    WPC --> Int
    WPD --> Int
    WPE --> Int
    Int --> WPB["WP B: web-compat"]
    Int --> WPH["WP H+I+J: qa-release (Release, Brave, 30m Soak, CI)"]
    WPB --> Final["Final Hygiene Audit & 17 Vietnamese Docs"]
    WPH --> Final
```

## 3. Phân quyền sở hữu tệp (Disjoint File Ownership)

| Agent | Tệp được phép sửa / tạo mới | Tệp **tuyệt đối không chạm** |
|---|---|---|
| `memory-eng` | `crates/helix-servo-shell/src/memory_profiler.rs`, `src/bin/memory_benchmark.rs`, `tests/phase15_memory_attribution.rs`, `docs/phase-15/MEMORY-*.md` | `engine.rs` (gửi đề xuất prefs qua board cho Coordinator), `window.rs`, `chrome.rs`, `helix-media/*` |
| `media-gpu` | `crates/helix-media/src/{wasapi.rs, utility.rs, clock.rs, codec.rs}`, `crates/helix-media/src/wmf/*.rs`, `crates/helix-servo-shell/src/gpu_media.rs`, `tests/phase15_media_stability.rs`, `docs/phase-15/{MEDIA-REAL-WORLD-REPORT.md, GPU-STABILITY-REPORT.md}` | `sandbox.rs`, `pipe.rs`, `broker.rs`, `chrome.rs`, `tabs.rs`, `window.rs`, `engine.rs` |
| `security-net` | `crates/helix-media/src/{sandbox.rs, pipe.rs}`, `crates/helix-servo-shell/src/security.rs`, `tests/phase15_security_network.rs`, `docs/phase-15/{SECURITY-AND-PRIVACY-REPORT.md, NETWORK-AND-STORAGE-REPORT.md}` | `wasapi.rs`, `utility.rs`, `clock.rs`, `chrome.rs`, `window.rs`, `engine.rs` |
| `browser-ux` | `crates/helix-servo-shell/src/{chrome.rs, tabs.rs, input.rs, window.rs, types.rs, user_data.rs}`, `tests/phase15_browser_runtime.rs`, `docs/phase-15/{BROWSER-RUNTIME-REPORT.md, TAB-LIFECYCLE-REPORT.md, NATIVE-UI-ARCHITECTURE-DECISION.md}` | `engine.rs`, `lib.rs` (Coordinator nối `mod user_data;`), `helix-media/*`, `memory_profiler.rs` |
| `web-compat` (Wave 2) | `tools/phase15_compat.ps1`, `tests/phase15_web_compat.rs`, `docs/phase-15/WEB-COMPATIBILITY-REPORT.md` | Mọi mã nguồn sản xuất |
| `qa-release` (Wave 2) | `tools/phase15_validate.ps1`, `tools/phase15_bench.ps1`, `.github/workflows/helix-phase15-ci.yml`, 6 báo cáo còn lại | Mọi mã nguồn sản xuất |
| `coordinator` | `crates/helix-servo-shell/src/{engine.rs, lib.rs, main.rs}`, tích hợp & commit tuần tự | Nhánh cũ `main`, `14.0`–`14.3`, 19 crate gốc |

## 4. Hợp đồng kỹ thuật & Quy tắc bắt buộc

1. **An toàn Rust:** Giữ nguyên `#![forbid(unsafe_code)]`, `0` `std::mem::transmute`, `0` `.unwrap()` runtime trong mã production, mọi khối `unsafe` có chú thích `// SAFETY:`.
2. **Bảo mật:** Không nới lỏng `AppContainer` (`Caps=0`), giữ `LogonSid` + loại bỏ `TokenUser`, giữ giới hạn cứng `Job Object = 512 MiB`, không dùng Chromium/CEF/WebView2/Wry/GStreamer/FFmpeg/OpenSSL `1.1.x`.
3. **Git:** Chỉ commit cục bộ trên `feature/phase-15-browser-productization`. Tuyệt đối không push, merge, tạo PR, rebase, force reset hay tạo nhánh `phase-15.x`.
4. **Trung thực:** Mọi báo cáo tiếng Việt phải phân biệt rõ `IMPLEMENTED / TESTED / BLOCKED / NOT_TESTED / KNOWN LIMITATIONS`. Không giả mạo kết quả hay bỏ qua rào cản xác thực/anti-bot.

## 5. Đường găng (Critical Path) & Quản trị rủi ro

- **Critical Path:** Wave 1 implementation → Coordinator integration (`engine.rs`/`lib.rs`) → Serialized MSVC `fmt`/`clippy`/`test` → Release `thin-LTO` build + `dumpbin` → Wave 2 (`web-compat` + `qa-release` Brave bench & 30-min media soak) → 17 docs audit → Final local commit.
- **Rủi ro chính:**
  - *OOM khi build trên máy 8 GB RAM:* Giảm thiểu bằng `CARGO_BUILD_JOBS=2` và tuần tự hóa mọi lệnh Cargo qua Coordinator.
  - *Giới hạn upstream Servo `0.9.0` (MSE/EME, Container Queries, WebGPU, GPUI context sharing):* Ghi nhận `BLOCKED_BY_UPSTREAM` trung thực kèm dẫn chứng mã nguồn thực, không tự nâng cấp Servo mù quáng.
  - *Lỗi trình duyệt thật với anti-bot / auth (Gmail, Discord, Facebook):* Chạy profile tạm mới, ghi nhận `BLOCKED_BY_AUTH` / `PARTIAL` đúng thực tế, không bao giờ vượt CAPTCHA.

## 6. Tiêu chí hoàn thành & Cổng chất lượng (`G1`–`G12`)

`G1` Git/Baseline · `G2` Memory Attribution & Optimization · `G3` Real-World Web Compat · `G4` Browser Runtime & Navigation · `G5` Tab & Process Lifecycle · `G6` Media & GPU Reliability · `G7` Security & Privacy · `G8` Network & Storage · `G9` Native UI Architecture Decision · `G10` Performance & Brave Comparison · `G11` Automated QA & CI · `G12` Release Candidate & Distribution (`dumpbin` sạch, đủ 17 tài liệu tiếng Việt).

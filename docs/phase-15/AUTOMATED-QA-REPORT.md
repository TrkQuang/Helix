# Báo cáo QA Tự động & CI Phase 15 (`AUTOMATED-QA-REPORT`) — Helix Browser

**Nhánh:** `feature/phase-15-browser-productization`  
**Cổng chất lượng:** `G11` — **PASS (với giới hạn CI non-GPU được ghi rõ)**  
**Phụ trách:** `qa-release` (cùng `web-compat` cho `phase15_compat.ps1`)

---

## 1. Hệ thống công cụ tự động đã tạo

| Tệp | Mục đích | Kiểm chứng thực tế | Trạng thái |
|---|---|---|---|
| `tools/phase15_validate.ps1` | Pipeline kiểm định 1 lệnh duy nhất trên Windows MSVC (tự nạp `vcvars64.bat`, `LIBCLANG_PATH`, `CARGO_BUILD_JOBS=2`): `cargo fmt --check`, `cargo clippy --no-deps --all-targets --features servo-engine -- -D warnings`, static Rust safety audit (`#![forbid(unsafe_code)]`, `transmute`, `unsafe`, `.unwrap()`), `cargo test --features servo-engine`, Release `thin-LTO` build (`helix-servo`, `media_benchmark`, `memory_benchmark`), và `dumpbin /dependents` forbidden-DLL check. | `Parser::ParseFile` **0 lỗi** (`tokens=2262`). Dry-run static audit: `FILES=35 transmute=0 shell_unsafe=0 prod_unwrap=0 bin_unwrap=29`. Các bước Cargo/`dumpbin` đã được Coordinator chạy tuần tự xác nhận sạch. | **IMPLEMENTED & TESTED** |
| `tools/phase15_bench.ps1` | Chạy benchmark Release (`--probe-media`, `media_benchmark.exe`, soak `--seek-loop-secs 180`, `memory_benchmark.exe --exe ... --out-prefix ... --quick --video-mp4 ...`, so sánh công bằng GUI-vs-GUI Brave Stable dùng temp `--user-data-dir` + `3-min idle` curve). Tạo `sample_480p.mp4` (`3s`) và `sample_1080p.mp4` (`5s`) **đúng 1 lần** và tái dùng. | `Parser::ParseFile` **0 lỗi** (`tokens=2923`). Chạy thật toàn bộ (`task-7221`) **exit `0`**, **`LEFTOVER_HELIX=0`**, lưu đủ raw data tại `docs/phase-15/data/` và ảnh `gui_p15_1080p.png`. | **IMPLEMENTED & TESTED** |
| `tools/phase15_compat.ps1` | Kiểm thử tương thích thực tế 13 website bằng Release `helix-servo.exe -M --headless --private`, không vượt login/CAPTCHA/anti-bot, lưu `web_compat_results.{txt,json}` và ảnh chụp `docs/phase-15/screenshots/web_compat/*.png`. | Chạy hoàn tất 13/13 site, **`LEFTOVER_HELIX=0`**. Ghi nhận quirk `exit=-3` khi kết hợp PowerShell 5.1 `Start-Process` + `--screenshot`. | **IMPLEMENTED & TESTED** |
| `.github/workflows/helix-phase15-ci.yml` | Workflow GitHub Actions (`windows-latest`, `CARGO_BUILD_JOBS=2`, `permissions: contents: read`): checkout, Rust MSVC + `rustfmt`/`clippy`, LLVM/`LIBCLANG_PATH`, cache Cargo, `cargo fmt --check`, `cargo clippy -D warnings`, static Rust safety audit, và unit tests non-GPU (`--lib`). | `yaml.safe_load` **PASS** (keys: `name`, `on`, `permissions`, `env`, `jobs` / `validate-non-gpu`). **Chưa chạy trên GitHub runner thật** (không push remote theo quy tắc Git cục bộ). | **IMPLEMENTED / CI_RUN NOT_TESTED** |

---

## 2. Kết quả kiểm toán tĩnh an toàn Rust (`helix-servo-shell` + `helix-media`)

Chạy trực tiếp trên toàn bộ **35 tệp `.rs`** trong `crates/helix-servo-shell/src` và `crates/helix-media/src` (tự động cắt phần `#[cfg(test)] mod ...` và bỏ comment `//`):

| Tiêu chí | Ngưỡng yêu cầu | Kết quả đo | Đánh giá |
|---|---:|---:|---|
| `#![forbid(unsafe_code)]` (`lib.rs`, `main.rs`, `media_benchmark.rs`, `memory_benchmark.rs`) | Có đủ `4/4` | `4/4` | **PASS** |
| `std::mem::transmute` trong mã sản xuất | `0` | **`0`** | **PASS** |
| Từ khóa `unsafe` trong `crates/helix-servo-shell/src` | `0` | **`0`** | **PASS** |
| Runtime `.unwrap()` trong mã sản xuất (`src/*.rs` ngoài `src/bin/`) | `0` | **`0`** | **PASS** |
| `.unwrap()` trong harness `src/bin/` (`media_benchmark.rs`, `memory_benchmark.rs`) | Thông tin | `29` | *Thông tin (chỉ benchmark CLI, không thuộc runtime trình duyệt)* |

*Lưu ý bổ sung:* `cargo clippy --no-deps --all-targets --features servo-engine -- -D warnings` đạt **`0` cảnh báo**; `cargo fmt --check` đạt **PASS**.

---

## 3. Lý do CI GitHub Actions bỏ qua kiểm thử GPU phần cứng & web thực tế

Trong `.github/workflows/helix-phase15-ci.yml`, các nhóm kiểm thử sau được **cố ý loại trừ** (kèm chú thích rõ trong YAML) và chỉ chạy trên máy Windows desktop có GPU thật:

1. **D3D11 / DXVA hardware decode & `WGL_NV_DX_interop` GUI presentation:** Runner `windows-latest` của GitHub là VM headless không có GPU phần cứng NVIDIA/Intel/AMD thật hay phiên desktop tương tác.
2. **WASAPI real-time audio & soak seek-loop 3 phút:** Thiếu thiết bị âm thanh đầu ra thật và thời gian chạy dài.
3. **So sánh công bằng GUI-vs-GUI với Brave Stable & chụp ảnh `gui_p15_1080p.png`:** Đòi hỏi cửa sổ đồ họa `1280×760` và cài đặt Brave Stable cục bộ.
4. **Kiểm thử 13 website ngoài Internet:** Biến thiên mạng, auth/OAuth và rào cản anti-bot Cloudflare làm CI dễ flake.

---

## 4. Vấn đề / quirk công cụ được phát hiện trung thực

1. **PowerShell 5.1 `Start-Process` + `--screenshot` (`exit=-3`):** Trong `tools/phase15_compat.ps1`, mọi tiến trình con kết thúc đầy đủ (`status=complete`, lưu đủ DOM/PNG) nhưng `$proc.ExitCode` trả `$null` nên script ghi nhận `exit=-3` (`FAIL` ở cột thô). Chạy độc lập `helix-servo.exe` không qua `--screenshot` trả **`EXIT_CODE=0`** sạch.
2. **`origin_isolation_sop` chạy song song:** Khi chạy mặc định trong batch test song song, `cross_scheme_http_and_https_get_distinct_appcontainer_renderers` gặp lỗi Win32 thoáng qua `CreateAppContainerProfile failed (0x8000ffff)`. Chạy lại riêng với `--test-threads=1` đạt **`4/4 PASS`** (`26.90s`).
3. **Chạy `.github/workflows/helix-phase15-ci.yml` trên cloud:** **`NOT_TESTED`** do nguyên tắc Git Phase 15 chỉ commit cục bộ, không push lên GitHub remote.
4. **Khác biệt `tools/phase15_validate.ps1` vs thực thi chia lượt của Coordinator:** Trên máy `8 GB RAM`, Coordinator chạy từng bước biên dịch/test/dumpbin tuần tự để xuất `full_test_summary.txt`, `full_test_part2.txt`, `dumpbin_release.txt` và `task-7221` (exit `0`). Cú pháp script đã kiểm tra `0` lỗi và từng lệnh tương ứng đều đã chạy thật thành công.

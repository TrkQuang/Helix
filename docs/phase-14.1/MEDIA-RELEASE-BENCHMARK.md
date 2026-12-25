# Báo cáo Benchmark Release (`thin-LTO`) & PE Dependencies — Phase 14.1

- **Ngày thực thi:** 2026-12-25
- **Nhánh:** `feature/phase-14.1-media-hardening`
- **Phần cứng:** Intel Core i5-12500H · 8 GB DDR4-3200 (single-channel) · NVIDIA RTX 3050 Laptop 4 GB / Intel UHD Graphics · NVMe SSD · Windows 11 25H2 Pro x64
- **Cấu hình Release:** `opt-level = 3`, `debug = false`, `strip = "symbols"`, `lto = "thin"`, `codegen-units = 4`, `panic = "unwind"`, Rust MSVC `1.99.1-x86_64-pc-windows-msvc`
- **Nguồn dữ liệu thô:** `docs/phase-14.1/data/media_benchmark_release.txt`, `media_soak_300s_release.txt`, `helix_vs_brave_tree.txt`

---

## 1. Thông tin Build Release & Phụ thuộc PE DLL

| Hạng mục | Giá trị thực tế |
|---|---|
| Thời gian build Release (`thin-LTO`, `CARGO_BUILD_JOBS=2`) | **`794.7 s` (`13m 11s`)**, `exit=0` |
| Kích thước `helix-servo.exe` (stripped) | **`115,057,152 B` (`109.73 MiB`)** |
| Kích thước `media_benchmark.exe` (stripped) | **`473,088 B` (`0.45 MiB`)** |
| DLL GStreamer / FFmpeg / OpenSSL 1.1.x (`dumpbin /dependents`) | **0 (KHÔNG CÓ)** |
| DLL multimedia & bảo mật chính | `mfplat.dll`, `mfreadwrite.dll`, `d3d11.dll`, `bcrypt.dll`, `combase.dll`, `crypt32.dll`, `opengl32.dll`, `dwmapi.dll`, `userenv.dll`, `MSVCP140.dll`, `VCRUNTIME140*.dll` |

---

## 2. Kết quả Phát Video/Audio Release (`thin-LTO`, Low-IL `0x1000`, `hw=true`)

Kiểm chứng token trong phiên benchmark: `BENCH_SANDBOX_TOKEN pid=21480 il=0x1000 restricted=true in_job=true enabled_privs=["SeChangeNotifyPrivilege"]`.

| Độ phân giải | Size (KB) | Init (ms) | 1st Frame (ms) | Audio (ms) | Decoded | Dropped | Underruns | Avg (ms) | Med (ms) | P95 (ms) | Max (ms) | Slope (ms/s) | CPU % | HW | Util Priv (MB) | Util WS (MB) | GPU Ded (MB) | GPU Shr (MB) | Clean (ms) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---:|---:|---:|---:|
| **`480p` (3 s)** | `85` | `667.0` | `1316.7` | `351.8` | `90` | **`0`** | `9` | `25.1` | **`24.8`** | `30.7` | `46.6` | `-1.190` | **`15.6`** | `true` | **`106.63`** | `85.83` | `19.79` | `26.31` | `151.1` |
| **`720p` (3 s)** | `118` | `215.8` | `602.2` | `188.3` | `90` | **`0`** | `1` | `22.2` | **`22.0`** | `29.3` | `32.0` | `-1.814` | **`21.8`** | `true` | **`138.18`** | `96.28` | `33.94` | `36.11` | `150.3` |
| **`1080p` (3 s)** | `152` | `219.6` | `596.5` | `202.1` | `90` | **`0`** | `1` | `15.8` | **`16.2`** | `25.5` | `27.0` | `-1.116` | **`36.6`** | `true` | **`201.34`** | `121.76` | `64.54` | `61.40` | `150.7` |

### Tách biệt trung thực Debug vs Release
- **Debug (`media_poc_integration`, 480p):** `init=792.4 ms`, `first_frame=1976.6 ms`, `decoded=50`, `dropped=14`, `avg_drift=82.6 ms`.
- **Release `thin-LTO` (`media_benchmark`, 480p):** `init=667.0 ms`, `first_frame=1316.7 ms`, `decoded=90`, **`dropped=0`**, **`avg_drift=25.1 ms`**, `CPU=15.6%`. *(Chênh lệch lớn do bỏ overhead unoptimized + debug symbols.)*

---

## 3. Ma trận 14 Kịch bản Stage F

| # | Kịch bản | Kết quả đo thực tế (Release `thin-LTO`) | Ghi chú |
|---:|---|---|---|
| 1 | Idle (không media) | `3 procs`, `190.52 MB Priv`, `152.17 MB WS`, **Media Utility = `0 MB`** | Lazy spawn xác nhận |
| 2 | `480p` MP4 | `106.63 MB Priv` (utility), `15.6% CPU`, `0` drop, `hw=true` | **PASS** |
| 3 | `720p` MP4 | `138.18 MB Priv` (utility), `21.8% CPU`, `0` drop, `hw=true` | **PASS** |
| 4 | `1080p` MP4 | `201.34 MB Priv` (utility), `36.6% CPU`, `0` drop, `hw=true` | **PASS** |
| 5 | `3×480p` đồng thời | `peak_priv=261.64 MB`, `peak_ws=201.24 MB`, `after_close_priv=183.42 MB`, `cpu=45.0%` | **PASS** |
| 6 | `5 mixed` (`1×1080p+2×720p+2×480p`) | **`peak_priv=511.75 MB` → chạm trần cứng Job Object `512 MiB`**, lỗi `memory allocation of 1639680 bytes failed` | **BỊ CHẶN ĐÚNG TRẦN `512 MiB`** |
| 7 | `10 tab` không media | `12 procs`, `308.62 MB Priv`, `460.79 MB WS`, **Media Utility = `0 MB`** | **PASS** |
| 8 | `1 tab 480p` HTTP | `4 procs`, `297.54 MB Priv`, `266.89 MB WS`, `media=102.2 MB` | **PASS** |
| 9 | `10 tab idle + 1 tab 480p` HTTP | `14 procs`, `431.29 MB Priv`, `609.69 MB WS`, `media=102.8 MB` | **PASS** |
| 10 | `pause / resume / seek` | `pause_cmd=0.03 ms`, `seek_ack=3.2 ms` | **PASS** |
| 11 | Đóng tab / dọn dẹp player | `Clean = 150.3–151.1 ms` | **PASS** |
| 12 | Đóng trình duyệt | `BENCH_CLEAN_SHUTDOWN running=false`, `LEFTOVER_HELIX_SERVO=0` | **PASS** |
| 13 | Lặp lại `10` chu kỳ (sau `5 mixed` OOM) | Tự respawn sạch dưới Low IL: `before_priv=508.80 MB → after_priv=83.68 MB` | **PASS (crash recovery)** |
| 14 | **Soak liên tục `5 phút` (`300 s`)** | `123.80 → 126.08 MB Priv` (**`+2.28 MB`**), `CPU 6.8–9.2%`, `31 loops`, `pid=15804` không đổi; **nhưng phát hiện `BUG-14.1-SYNC-01`** khi loop bằng `Seek(0.0)` | RAM **PASS**, Sync **`CONDITIONAL`** |

---

## 4. Lưu ý kỹ thuật
- Script đầu tiên `task-5990` có bug PowerShell hashtable (`UInt32` vs `Int32` khi so `ParentProcessId`) làm `Get-TreeStats` chỉ đếm tiến trình gốc; đã sửa và đo lại đầy đủ cây tiến trình trong `helix_vs_brave_tree.txt` (`task-6025`). Mọi số liệu bảng Mục 3 đều lấy từ file đã sửa.
- Chênh lệch `480p`/`720p`/`1080p` trên bản Release so với **Debug** Phase 14.0 cho thấy đường giải mã thực sự rất nhẹ cho CPU (15–37%) và GPU Ded VRAM (`20–65 MB`).

# Báo cáo Benchmark Release (`thin-LTO`) & So sánh 5 Pipeline D3D11 — Phase 14.2

- **Ngày thực thi:** 2026-12-25
- **Nhánh:** `feature/phase-14.2-zero-copy-media`
- **Phần cứng:** Intel Core i5-12500H · 8 GB DDR4-3200 (single-channel) · NVIDIA GeForce RTX 3050 Laptop GPU (`luid=0x10040`, `3962 MB`) + Intel(R) UHD Graphics (`luid=0x11298`, `128 MB`) · NVMe SSD · Windows 11 25H2 Pro x64
- **Cấu hình Release:** `opt-level = 3`, `debug = false`, `strip = "symbols"`, `lto = "thin"`, `codegen-units = 4`, Rust MSVC `1.99.1-x86_64-pc-windows-msvc`
- **Nguồn dữ liệu thô:**
  - `docs/phase-14.2/data/media_benchmark_release.txt`
  - `docs/phase-14.2/data/d3d11_zero_copy_bench.txt`
  - `docs/phase-14.2/data/seek_loop_30s_release.txt`
  - `docs/phase-14.2/data/seek_loop_300s_release.txt`

---

## 1. Thông tin Build Release & Phụ thuộc PE DLL (`dumpbin /dependents`)

| Hạng mục | Phase 14.1 | Phase 14.2 | Chênh lệch |
|---|---:|---:|---|
| Thời gian build incremental Release (`thin-LTO`, `CARGO_BUILD_JOBS=2`) | `794.7 s` *(clean)* | **`491.6 s`** (`8m 09s` cargo) | — |
| Kích thước `helix-servo.exe` (stripped) | `115,057,152 B` (`109.73 MiB`) | **`115,098,112 B` (`109.77 MiB`)** | `+40.0 KiB` (`+0.036%`) |
| Kích thước `media_benchmark.exe` (stripped) | `473,088 B` (`0.45 MiB`) | **`602,624 B` (`0.57 MiB`)** | `+126.5 KiB` |
| DLL GStreamer / FFmpeg / OpenSSL 1.1.x | **`0`** | **`0`** | **Không có** |
| DLL multimedia & bảo mật chính | `mfplat.dll`, `mfreadwrite.dll`, `d3d11.dll`, `bcrypt.dll`, `combase.dll`, `crypt32.dll`, `opengl32.dll`, `dwmapi.dll`, `userenv.dll` | Giống 14.1 + **`dxgi.dll`**, `propsys.dll`, `psapi.dll` | Thuần Windows gốc |

---

## 2. Kết quả Phát Video/Audio End-to-End Release (`thin-LTO`, Low-IL `0x1000`, `hw=true`)

Kiểm chứng token thực tế ngay trong phiên benchmark:
`BENCH_SANDBOX_TOKEN pid=16656 il=0x1000 restricted=true in_job=true enabled_privs=["SeChangeNotifyPrivilege"]`

| Res | Size (KB) | Init (ms) | 1st Frame (ms) | Audio (ms) | Decoded | Dropped | Underruns | Avg (ms) | Med (ms) | P95 (ms) | Max (ms) | Slope (ms/s) | CPU (%) | HW | Util Priv (MB) | Util WS (MB) | GPU Ded (MB) | GPU Shr (MB) | Clean (ms) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---:|---:|---:|---:|
| **`480p`** | `85` | **`118.0`** | **`621.9`** | `386.3` | `90` | **`0`** | `9` | `26.6` | `27.5` | `33.0` | `40.6` | `-0.578` | `17.6` | `true` | `108.11` | `92.21` | `19.79` | `26.29` | `150.2` |
| **`720p`** | `118` | **`46.5`** | **`319.1`** | `209.6` | `90` | **`0`** | `24` | `24.7` | `25.0` | `31.5` | `34.5` | `-0.949` | `21.8` | `true` | `135.27` | `100.88` | `33.94` | `32.07` | `150.6` |
| **`1080p`** | `152` | **`50.3`** | **`414.6`** | `188.3` | `90` | **`0`** | `25` | `18.9` | `17.9` | `27.5` | `39.0` | `-2.445` | **`25.3`** | `true` | `200.84` | `132.06` | `64.54` | `58.39` | `150.5` |

### Tiến bộ Đáng chú ý So với Phase 14.1 (Release vs Release)

| Kịch bản | Phase 14.1 | Phase 14.2 | Cải thiện |
|---|---:|---:|---|
| **`480p` Init / 1st Frame** | `667.0 ms` / `1316.7 ms` | **`118.0 ms` / `621.9 ms`** | **`-82.3%` init / `-52.8%` 1st frame** |
| **`1080p` CPU %** | `36.6%` | **`25.3%`** | **`-11.3 điểm % (-30.9%)`** |
| **`3×480p` Peak Priv / CPU** | `261.64 MB` / `45.0%` | **`207.67 MB` / `29.5%`** | **`-53.97 MB (-20.6%)` / `-15.5 điểm %`** |
| **`5 mixed` (`1×1080p+2×720p+2×480p`)** | **`511.75 MB` → OOM** | **`405.72 MB` (`450/450` frames, `0` crash!)** | **`-106.03 MB (-20.7%)`, GIỮ NGUYÊN trần `512 MiB`!** |
| **`10 cycles` (sau `5 mixed`)** | `508.80 → 83.68 MB` *(respawn sau OOM)* | `309.90 → 202.36 MB` *(**`-107.54 MB`**, cùng PID `16656`)* | Không OOM, giải phóng RAM thật |
| **`pause / seek` ack** | `0.03 ms` / `3.2 ms` | `0.01 ms` / `27.4 ms` | Synchronous `Stop()+Reset()` + pre-roll |
| **`seek_loop 300s` Slope / Max / Drop** | `-986.639 ms/s` / `287,461.4 ms` / `147,105` | **`+0.001 ms/s` / `52.5 ms` / `0` drop** | **Sửa triệt để `BUG-14.1-SYNC-01`** |
| **`seek_loop 300s` Util Priv** | `123.80 → 126.08 MB (+2.28 MB)` | **`123.52 → 123.78 MB (+0.26 MB)`** | **Phẳng tuyệt đối** |

> Ghi chú trung thực: `1080p` có `Underruns = 25` (so với `1` ở 14.1) và `seek_ack = 27.4 ms` (so với `3.2 ms` ở 14.1) do cơ chế reset WASAPI đồng bộ (`Condvar` đợi audio thread `Stop()+Reset()`) ưu tiên **tính chính xác đồng bộ tuyệt đối** (`0` drop, `slope = +0.001 ms/s`). Có thể tinh chỉnh pre-roll ở Phase 14.3.

---

## 3. So sánh 5 Pipeline `D3D11` (Release `thin-LTO`, RTX 3050 Laptop `luid=0x10040`)

Adapter hệ thống phát hiện được:
- `[0] "NVIDIA GeForce RTX 3050 Laptop GPU"` (`luid=0x10040`, `3962 MB`, `sw=false`)
- `[1] "Intel(R) UHD Graphics"` (`luid=0x11298`, `128 MB`, `sw=false`)
- `[2] "Microsoft Basic Render Driver"` (`luid=0x11242`, `0 MB`, `sw=true`)

| Res | Pipeline | Frames | Med (ms) | P95 (ms) | Min (ms) | Max (ms) | FPS | Copy BW (MiB/s)* | GPU Ded (MB)** | GPU Shr (MB)** |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| **`480p`** | A: BGRA8 CPU (HW) | `30` | `8.58` | `11.46` | `2.96` | `12.63` | `112.6` | `46.9` | `34.26` | `27.33` |
| **`480p`** | E: Software CPU | `30` | `5.60` | `7.60` | `4.70` | `7.89` | `173.0` | `46.9` | `12.78` | `1.45` |
| **`480p`** | **B: NV12 Shared (`vram=30/30`)** | `30` | **`0.44`** | **`0.82`** | `0.20` | `0.88` | **`889.9`** | `17.6` *(VRAM)* | `29.87` | `28.56` |
| **`480p`** | **C: NV12+GPU VP (shared)** | `30` | **`0.53`** | **`1.39`** | `0.43` | `31.29` | **`604.1`** | **`0.0`** *(CPU)* | `40.57` | `44.57` |
| **`480p`** | D: BGRA8 Shared sync | `30` | `0.12` | `0.16` | `0.04` | `1.20` | `6672.9` | `46.9` | `32.98` | `20.01` |
| **`720p`** | A: BGRA8 CPU (HW) | `30` | `8.99` | `12.35` | `4.55` | `14.32` | `114.4` | `105.5` | `70.67` | `55.60` |
| **`720p`** | E: Software CPU | `30` | `11.98` | `14.98` | `10.28` | `15.71` | `81.7` | `105.5` | `32.98` | `20.01` |
| **`720p`** | **B: NV12 Shared (`vram=30/30`)** | `30` | **`1.00`** | **`3.57`** | `0.32` | `12.83` | **`514.2`** | `39.6` *(VRAM)* | `66.38` | `45.32` |
| **`720p`** | **C: NV12+GPU VP (shared)** | `30` | **`1.45`** | **`4.79`** | `0.64` | `16.24` | **`488.6`** | **`0.0`** *(CPU)* | `87.51` | `51.88` |
| **`720p`** | D: BGRA8 Shared sync | `30` | `0.10` | `0.79` | `0.04` | `2.12` | `4096.3` | `105.5` | `75.42` | `27.32` |
| **`1080p`** | A: BGRA8 CPU (HW) | `30` | `17.33` | `23.11` | `12.51` | `47.65` | `55.3` | `237.3` | `148.39` | `84.60` |
| **`1080p`** | E: Software CPU | `30` | `28.25` | `33.20` | `24.82` | `36.31` | `34.9` | `237.3` | `75.42` | `27.32` |
| **`1080p`** | **B: NV12 Shared (`vram=30/30`)** | `30` | **`1.08`** | **`1.92`** | `0.35` | `2.78` | **`676.7`** | `89.0` *(VRAM)* | `143.51` | `97.98` |
| **`1080p`** | **C: NV12+GPU VP (shared)** | `30` | **`1.15`** | **`2.03`** | `0.59` | `18.16` | **`602.2`** | **`0.0`** *(CPU)* | `187.49` | `126.13` |
| **`1080p`** | D: BGRA8 Shared sync | `30` | `0.15` | `0.47` | `0.11` | `1.52` | `4757.7` | `237.3` | `168.23` | `98.57` |

- `(*) Copy BW MiB/s`: với A/E/D là lượng dữ liệu 30 frame tương đương truyền qua CPU/RAM (`237.3 MiB/s` @ `1080p 30fps`); với B là băng thông **VRAM→VRAM** (`89.0 MiB/s`, giảm **`-62.5%`**); với C là **`0.0 MiB/s` CPU copy bytes**.
- `(**) GPU Ded/Shr MB`: `media_benchmark --d3d11-bench` giữ cả 2 `ID3D11Device` (`prod` và `cons`) sống song song trong cùng tiến trình để đo chuyển giao chéo thiết bị, nên số liệu `GPU Ded` phản ánh tổng cộng của cả hai phía (và tích lũy cache của driver sau các bước liên tiếp).
- **Lỗi thực đã phát hiện & sửa trong Stage K:** Lần chạy đầu của Pipeline C panic `VideoProcessorBlt failed: E_INVALIDARG (0x80070057)` do `dst_bgra` là `SharedGpuSurface` (có `SHARED_KEYEDMUTEX`) chưa được gọi `acquire_sync(0, 500)` trước khi vẽ. Sau khi thêm `acquire_sync(0)`/`release_sync(0)` trong `media_benchmark.rs`, **Pipeline C chạy PASS 100% trên cả `480p`/`720p`/`1080p` trực tiếp vào shared destination texture không cần fallback!**

### Tăng tốc Thực tế Tại `1080p` (Latency Trung vị)
- **Pipeline B (`NV12 Shared VRAM`):** **`1.08 ms`** vs A (`17.33 ms`, **`16.0×` nhanh hơn**) và E (`28.25 ms`, **`26.2×` nhanh hơn**).
- **Pipeline C (`NV12 Shared + GPU VideoProcessor`):** **`1.15 ms`** vs A (`17.33 ms`, **`15.1×` nhanh hơn**) và E (`28.25 ms`, **`24.6×` nhanh hơn**), **`0` CPU readback!**

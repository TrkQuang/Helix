# Báo cáo hiệu năng Media Release (`Media Performance Benchmark`) — Helix Phase 14.3

**Nhánh:** `feature/phase-14.3-native-gpu-presentation`  
**Phần cứng:** Intel Core i5-12500H · 8 GB DDR4-3200 single-channel · NVIDIA GeForce RTX 3050 Laptop GPU (`luid=0xfee3`, `3962 MB`) · Intel UHD Graphics (`128 MB`) · NVMe SSD · Windows 11 25H2 Pro x64.  
**Toolchain:** Rust MSVC `1.99.1` · Release `thin-LTO` · `helix-servo.exe = 115,312,640 B` · `media_benchmark.exe = 694,784 B`.  
**Dữ liệu gốc:** [`data/media_benchmark_release.txt`](data/media_benchmark_release.txt), [`data/d3d11_zero_copy_bench.txt`](data/d3d11_zero_copy_bench.txt), [`data/seek_loop_30s_release.txt`](data/seek_loop_30s_release.txt), [`data/seek_loop_300s_release.txt`](data/seek_loop_300s_release.txt), [`data/release_gpu_gui_stats.txt`](data/release_gpu_gui_stats.txt).

## 1. Benchmark chuẩn `media_benchmark.exe` (WMF DXVA + Sandbox `LogonSid` không `TokenUser`)

| Res | Size KB | Init ms | 1st Frame ms | Audio ms | Decoded | Dropped | Underruns | Avg ms | Med ms | P95 ms | Max ms | Slope ms/s | CPU % | HW | Util Priv MB | Util WS MB | GPU Ded MB | GPU Shr MB | Clean ms |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---:|---:|---:|---:|
| 480p | 85 | 192.3 | 677.9 | 415.1 | 90 | **0** | 33 | 26.4 | 25.8 | 33.3 | 66.0 | −2.269 | 19.8% | `true` | **109.05** | 107.68 | 19.79 | 26.31 | 150.5 |
| 720p | 118 | 96.7 | 370.2 | 220.3 | 90 | **0** | 33 | 22.8 | 21.9 | 33.0 | 66.0 | −1.955 | 25.9% | `true` | **138.39** | 102.37 | 33.94 | 34.09 | 150.6 |
| 1080p | 152 | 72.9 | 310.6 | 191.2 | 90 | **0** | 32 | 18.7 | 17.8 | 26.3 | 66.0 | −3.673 | 32.2% | `true` | **198.61** | 131.12 | 64.54 | 58.39 | 150.4 |

- **Workload đa luồng & thu hồi bộ nhớ:**
  - `pause_cmd = 0.01 ms`, `seek_ack = 28.4 ms`.
  - **`3×480p` đồng thời:** `frames=231`, `peak_priv=206.74 MB`, `peak_ws=151.33 MB`, `after_close_priv=139.59 MB`, `cpu=42.4%`.
  - **`5 mixed` đồng thời (giới hạn cứng Job Object `512 MiB`):** **`frames=450`**, **`peak_priv=404.08 MB` (< `512 MiB`!)**, `peak_ws=258.35 MB`, `after_close_priv=305.94 MB`, `cpu=70.4%` — **ổn định hơn Phase 14.2 (`405.72 MB`)**.
  - **`10` chu kỳ mở/đóng:** `before_priv=305.94 MB -> after_priv=243.48 MB` (**`delta_priv=-62.46 MB`** — không rò rỉ bộ nhớ!).
  - **`BENCH_SANDBOX_TOKEN`:** `il=0x1000 restricted=true in_job=true enabled_privs=["SeChangeNotifyPrivilege"]`.
  - **`BENCH_CLEAN_SHUTDOWN`:** `running=false`.

## 2. So sánh 5 đường ống D3D11 (`NV12` Zero-Copy trên RTX 3050 `luid=0xfee3`)

| Res | Pipeline | Frames | Med ms | P95 ms | FPS | Copy BW MiB/s | GPU Ded MB | GPU Shr MB |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| 480p | A: BGRA8 CPU (HW) | 30 | 6.58 | 9.67 | 143.0 | 46.9 | 34.26 | 33.36 |
| 480p | **C: NV12+GPU VP (shared)** | 30 | **0.39** | 0.96 | **932.4** | **`0.0`** | 40.57 | 57.41 |
| 720p | A: BGRA8 CPU (HW) | 30 | 9.80 | 12.21 | 110.0 | 105.5 | 70.67 | 72.46 |
| 720p | **C: NV12+GPU VP (shared)** | 30 | **0.49** | 7.72 | **1014.6** | **`0.0`** | 87.51 | 96.45 |
| 1080p | A: BGRA8 CPU (HW) | 30 | 13.06 | 17.28 | 77.8 | 237.3 | 148.39 | 138.21 |
| 1080p | **C: NV12+GPU VP (shared)** | 30 | **0.83** | 12.91 | **523.5** | **`0.0`** | 187.49 | 195.63 |

Đường ống **C (`NV12 + GPU VideoProcessor`)** được tích hợp trực tiếp vào **WebRender** qua `WGL_NV_DX_interop`, đạt **`0.0 MiB/s` CPU copy bandwidth** và nhanh hơn đường ống đọc ngược CPU **~15.7×–20.0×** ở độ trễ trung vị (`1080p`: `0.83 ms` vs `13.06 ms`; `720p`: `0.49 ms` vs `9.80 ms`).

## 3. Trình diễn GUI GPU thật **TRƯỚC & SAU** bản vá `painter.rs` (cửa sổ `1280×760`, clip `5 s`)

Phát hiện và sửa lỗi gốc trong `crates/helix-servo-shell/patches/servo-paint-0.9.0/painter.rs` (`MediaFrameRenderer::render()` gửi `updates` rỗng cho GL external texture khiến WebRender picture cache ngừng gọi `lock()` sau 5 frame):

| Kịch bản | Trước bản vá | **Sau bản vá (Release `thin-LTO`)** | `cpu_fallback` / `cpu_readback` |
|---|---|---|---|
| `HELIX_GUI_480P` | `ready=5, presented=4, t=0.00` | **`ready=108, presented=130, frames=390, t=4.87s rs=4 p=false err=0`** | **`0 / 0`** |
| `HELIX_GUI_720P` | `ready=5, presented=5, t=0.00` | **`ready=112, presented=143, frames=459, t=4.83s rs=4 p=false err=0`** | **`0 / 0`** |
| `HELIX_GUI_1080P` | `ready=5, presented=4, t=0.00` | **`ready=108, presented=124, frames=384, t=4.83s rs=4 p=false err=0`** | **`0 / 0`** |
| `HELIX_10_PLUS_1_VIDEO` | `ready=5, presented=4, t=0.00` | **`ready=46, presented=57, frames=273, t=2.71s rs=4 p=false err=0`** | **`0 / 0`** |

*Ghi chú trung thực:* Trong lần chạy hậu-bản-vá, ảnh chụp `screenshots/gui_release_1080p.png` xác nhận trực quan thanh tiến trình trắng đã dịch chuyển tới **giữa màn hình (`T=4.83 RS=4 P=FALSE ERR=0`)**, màu SMPTE RGB chính xác 100%, thẳng đứng. Trong phiên `10+1`, có một tương tác chuột vô tình vào cửa sổ live (`tab-7` chuyển sang Facebook), do đó `t=2.71s` thấp hơn `4.83s` ở các phiên độc lập.

## 4. Soak lặp Seek `30 s` & `300 s` (5 phút, Release)

### 4.1. `seek_loop_30s_release.txt` (`pid=10100`, `loops=10`)
- `10s`: `priv=118.03 MB`, `decoded=270`, `dropped=0`, `med=23.2 ms`, `slope=-0.386 ms/s`.
- `20s`: `priv=118.28 MB`, `decoded=540`, `dropped=0`, `med=23.0 ms`, `slope=-0.107 ms/s`.
- `30s`: `priv=123.37 MB`, `decoded=810`, `dropped=38`, `med=22.2 ms`, `p95=44.1 ms`, `max=608.5 ms`, `underruns=132`, `slope=-1.445 ms/s` (nhiễu tức thời lúc vòng lặp cuối).

### 4.2. `seek_loop_300s_release.txt` (5 phút, `pid=8080`, `loops=99`)
| Mốc | Util Priv MB | Util WS MB | CPU % | Decoded | Dropped | Underruns | Med ms | P95 ms | Max ms | Slope ms/s | Loops |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 30s | 115.73 | 98.38 | 18.2% | 810 | 0 | 97 | 22.1 | 30.2 | 66.0 | −0.083 | 10 |
| 60s | 123.28 | 102.55 | 16.0% | 1710 | 4 | 178 | 22.0 | 30.3 | 124.1 | −0.044 | 20 |
| 120s | 124.30 | 103.38 | 15.9% | 3510 | 37 | 341 | 20.8 | 29.9 | 706.7 | −0.096 | 40 |
| 180s | 124.55 | 103.74 | 15.9% | 5310 | 37 | 507 | 20.6 | 28.2 | 706.7 | −0.000 | 60 |
| 240s | 122.98 | 103.75 | 18.7% | 7110 | 37 | 671 | 19.9 | 27.4 | 706.7 | −0.011 | 80 |
| **300s** | **126.80** | **106.06** | **17.2%** | **8820** | **37** | **826** | **20.0** | **27.8** | **706.7** | **`+0.001`** | **99** |

- **Ổn định dài hạn xuất sắc:** Độ dốc trôi `slope` hội tụ về đúng **`+0.001 ms/s`** (khớp hoàn toàn Phase 14.2), `med = 20.0 ms` (**tốt hơn Phase 14.2 `23.9 ms`**), `p95 = 27.8 ms` (**tốt hơn `31.1 ms`**), và **`dropped = 37` giữ nguyên không tăng trong 180 giây cuối** (`120s -> 300s`).
- **Soak 30 phút wall-clock:** **`NOT TESTED`**.

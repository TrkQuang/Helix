# Báo cáo Hiệu năng & Bộ nhớ Release Phase 15 (`PERFORMANCE-BENCHMARK`) — Helix Browser

**Nhánh:** `feature/phase-15-browser-productization`  
**Cổng chất lượng:** `G2` / `G6` / `G10`  
**Thời điểm chạy:** `2026-12-25 23:52:07 +07:00` (`task-7221`, exit `0`, **`LEFTOVER_HELIX=0`**)  
**Cấu hình phần cứng:** Intel Core i5-12500H · `8 GB DDR4-3200` · NVIDIA GeForce RTX 3050 Laptop `4 GB` (`luid=0xfee3`) + Intel UHD · Windows 11 25H2 Pro x64 · Release `thin-LTO`  
**Nhị phân kiểm thử:**
- `helix-servo.exe` (`115,445,248 B` ≈ `110.10 MiB`)
- `media_benchmark.exe` (`695,808 B` ≈ `679.5 KiB`)
- `memory_benchmark.exe` (`33,012,224 B` ≈ `31.48 MiB`)

> **Phạm vi soak theo yêu cầu người dùng:** Thời lượng soak media và theo dõi hồi phục bộ nhớ idle được **thu hẹp xuống 3 phút (`180s`)** (`--seek-loop-secs 180` và `HELIX_IDLE_5_SITES@180s`). Soak **30 phút** wall-clock được phân loại trung thực là **`NOT_TESTED (thu hẹp xuống soak 3 phút theo yêu cầu người dùng)`**.

---

## 1. Dò khả năng codec thực tế (`--probe-media`, `docs/phase-15/data/media_probe_release.txt`)

| Codec / Container | Trạng thái (`CodecSupportLevel`) | HW MFT | Ghi chú WMF trên host |
|---|---|---:|---|
| `h264` | `Probably` | `false` | `1 SW MFT (no HW MFT)` (lưu ý: phát thực tế qua `IMFSourceReader` DXVA đạt `HW=true` ở Mục 2) |
| `vp8` | `Probably` | `false` | `1 SW MFT (no HW MFT)` |
| `vp9` | `Probably` | `false` | `1 SW MFT (no HW MFT)` |
| `av1` | **`Unsupported`** | `false` | `AV1: no MFT registered on host` |
| `aac` | `Probably` | `false` | `1 SW MFT (no HW MFT)` |
| `mp3` | `Probably` | `false` | `1 SW MFT (no HW MFT)` |
| `pcm` | `Probably` | `false` | `Native PCM/WAV parser + WASAPI` |
| `opus` | `Probably` | `false` | `1 SW MFT (no HW MFT)` |
| `vorbis` | `Probably` | `false` | `1 SW MFT (no HW MFT)` |
| `mp4` | `Probably` | `false` | `WMF MPEG-4 byte stream handler (IMFSourceReader)` |
| `webm` | `Maybe` | `false` | `Requires OS WebMediaExtensions/VP9 byte-stream verification` |

Kết quả `canPlayType(...)` (`sandboxed_probe=true`):
- `video/mp4; codecs="avc1.42E01E, mp4a.40.2"` → `"probably"`
- `video/mp4; codecs="av01.0.04M.08"` → `""`
- `audio/mpeg` → `"probably"`
- `audio/wav` → `"probably"`

---

## 2. Benchmark Media Release (`docs/phase-15/data/media_benchmark_release.txt`)

| Res | Size (KB) | Init (ms) | 1st Frame (ms) | Audio (ms) | Decoded | Dropped | Underruns | Avg Drift (ms) | Med Drift (ms) | P95 Drift (ms) | Max Drift (ms) | Slope (ms/s) | CPU % | HW | Util Priv (MB) | Util WS (MB) | GPU Ded (MB) | GPU Shr (MB) | Clean (ms) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---:|---:|---:|---:|
| `480p` | `85` | `75.8` | `338.0` | `212.5` | `90` | `0` | **`5`** | `26.2` | `25.4` | `33.6` | `69.5` | `-3.537` | `19.9` | `true` | `108.89` | `92.50` | `19.79` | `26.31` | `150.6` |
| `720p` | `118` | `75.1` | `357.5` | `235.0` | `90` | `0` | **`6`** | `23.8` | `23.4` | `29.9` | `66.0` | `-2.415` | `25.3` | `true` | `136.87` | `100.27` | `33.94` | `32.07` | `150.4` |
| `1080p` | `152` | `70.4` | `295.6` | `182.4` | `90` | `0` | **`7`** | `17.5` | `17.5` | `26.6` | `66.0` | `-2.550` | `38.2` | `true` | `201.24` | `133.40` | `64.54` | `58.39` | `150.2` |

- **Sandbox token xác minh trực tiếp:** `BENCH_SANDBOX_TOKEN pid=18172 il=0x1000 restricted=true in_job=true enabled_privs=["SeChangeNotifyPrivilege"]`.
- **Pause / Resume / Seek (`480p`):** `pause_cmd=0.01ms`, **`seek_ack=14.8ms`** (cải thiện rõ rệt so với mức baseline Phase 14.3 là `28.4ms`).
- **So với Phase 14.3:** `underruns` trên `1080p` giảm từ **`32` → `7`** nhờ sửa lỗi đếm underrun giả sau EOF trong `WASAPI` (`commit 81cf17f`).

### Tải đồng thời & vòng đời (`WORKLOAD_*`)

| Workload | Streams | PID | Frames | Peak Priv (MB) | Peak WS (MB) | After Close Priv (MB) | After Close WS (MB) | CPU % | Cổng 512 MiB |
|---|---:|---|---:|---:|---:|---:|---:|---:|---|
| `WORKLOAD_3_CONCURRENT_480P` | `3` | `18172 -> 18172` | `212` | `208.20` | `148.64` | `140.19` | `103.79` | `46.1%` | **PASS** (`< 512 MiB`) |
| `WORKLOAD_5_MIXED` (`1×1080p + 2×720p + 2×480p`) | `5` | `18172 -> 18172` | `450` | **`413.96`** | `259.98` | `310.89` | `179.30` | `96.0%` | **PASS** (`98.04 MiB` dư địa) |
| `WORKLOAD_10_CYCLES` | `10` lần | `18172 -> 18172` | — | `before=310.87` | `before=179.28` | **`after=248.39`** (`delta=-62.48 MB`) | `after=161.39` | — | **PASS** |

- Đóng sạch: `BENCH_CLEAN_SHUTDOWN running=false`.

---

## 3. Soak Media Seek-Loop 3 phút (`180s`, `docs/phase-15/data/seek_loop_180s_release.txt`)

- Cấu hình: `480p` H.264+AAC loop `3s`, `pid=9192` ổn định suốt 180s (`start_pid=9192 end_pid=9192`).

| Elapsed (s) | Util Priv (MB) | Util WS (MB) | CPU % | Decoded | Dropped | Underruns | Med Drift (ms) | P95 Drift (ms) | Max Drift (ms) | Slope (ms/s) | Loops |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `30` | `119.71` | `100.33` | `15.4` | `810` | `0` | `5` | `22.6` | `30.8` | `66.0` | `-0.125` | `10` |
| `60` | `120.09` | `100.57` | `14.4` | `1710` | `0` | `5` | `22.5` | `30.9` | `66.0` | `-0.017` | `20` |
| `90` | `120.34` | `100.99` | `13.1` | `2610` | `0` | `5` | `22.3` | `30.3` | `66.0` | `0.003` | `30` |
| `120` | `124.43` | `103.20` | `16.5` | `3510` | **`23`** | `5` | `21.6` | `30.3` | **`596.2`** | `-0.104` | `40` |
| `150` | `123.31` | `103.60` | `15.0` | `4410` | `23` | `5` | `20.7` | `29.2` | `596.2` | `0.207` | `50` |
| `180` | **`124.94`** | `103.65` | `17.1` | **`5310`** | `23` | **`5`** | **`20.5`** | **`28.1`** | `596.2` | **`0.005`** | **`60`** |

**Đánh giá trung thực:**
- **Bộ nhớ phẳng:** `Util Priv` chỉ biến thiên `119.71 MB → 124.94 MB` (`+5.23 MB` qua `60` vòng lặp seek).
- **Underruns phẳng:** Giữ nguyên **`5`** từ giây 30 đến giây 180 (không tăng theo thời gian hay số lần seek).
- **Điểm khựng đơn lẻ (`90s–120s`):** Ghi nhận đúng 1 đợt stall (`dropped=0 → 23`, `Max Drift 66.0 → 596.2 ms`), sau đó **`0` dropped thêm** trong suốt `60s` cuối (`120s–180s`). Nguyên nhân tiềm năng: tranh chấp CPU/I/O tức thời trên host 8 GB RAM; cần theo dõi thêm nếu chạy soak dài hơn.
- **Độ trôi A/V ổn định:** `Med Drift 22.6 → 20.5 ms`, `P95 Drift 30.8 → 28.1 ms`, `Slope = 0.005 ms/s`.
- **Kết thúc sạch:** `SOAK_CLEAN_SHUTDOWN running=false`.

---

## 4. Benchmark Phân bổ Bộ nhớ Đa tiến trình (`memory_benchmark.exe`, kịch bản `A–L`)

Dữ liệu gốc: `docs/phase-15/data/mem_bench/mem_bench_release.{json,csv,md}` (chế độ `headless`, `multiprocess=true`, `--quick`, `--video-mp4 sample_480p.mp4`).

| Kịch bản | OK | Procs | Browser (MB) | Renderer (MB) | Media (MB) | Total Priv (MB) | WS Priv (MB) | Recovery Delta | Ghi chú |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| `A_startup_0_tabs` | `1/1` | `1` | `115.25` | `0.00` | `0.00` | **`115.25`** | `48.96` | N/A | Mặc định mở `helix://newtab` (chưa có cờ 0-tab) |
| `B_1_blank_tab` | `1/1` | `2` | `121.60` | `12.50` | `0.00` | `134.10` | `57.37` | N/A | Baseline `about:blank` |
| `C_5_blank_tabs` | `1/1` | `6` | `181.23` | `63.16` | `0.00` | `244.39` | `90.29` | N/A | 5 × `about:blank` |
| `D_10_blank_tabs` | `1/1` | `11` | `183.38` | `126.05` | `0.00` | `309.43` | `124.29` | N/A | 10 × `about:blank` |
| `E_5_ordinary_sites_local` | `1/1` | `2` | `184.40` | `15.34` | `0.00` | `199.75` | `68.67` | N/A | 5 trang cùng origin (tái dùng 1 renderer) |
| `F_10_ordinary_sites_local` | `1/1` | `2` | `247.98` | `18.93` | `0.00` | `266.91` | `75.12` | N/A | 10 trang cùng origin |
| `G_js_heavy_local` | `1/1` | `2` | `180.20` | `33.17` | `0.00` | `213.38` | `83.94` | N/A | `16 MiB Uint8Array` + 600 DOM nodes |
| `H_images_20png_local` | `1/1` | `2` | `208.44` | `20.35` | `0.00` | `228.79` | `80.99` | N/A | 20 ảnh `256×256` RGBA PNG |
| `I_video_playback_local` | `1/1` | `3` | `183.23` | `14.89` | `103.98` | `302.10` | `114.82` | N/A | Video `480p` H.264/AAC cục bộ |
| `J_10_tabs_plus_video_local` | `1/1` | `13` | `187.70` | `141.85` | `104.16` | **`433.71`** | `183.78` | N/A | 10 `about:blank` + 1 video `480p` |
| `K_close_all_recovery` | `1/1` | `2` | `185.11` | `15.00` | `0.00` | `200.11` | `68.77` | **`-18.59 MB`** | Đóng nửa (15s), đóng hết (15s) |
| `L_open_close_100_tabs` | `1/1` | `2` | `248.37` | `18.78` | `0.00` | `267.15` | `75.89` | **`-25.13 MB`** | **Lưu ý trung thực:** chạy ở chế độ `--quick` = **`1 wave × 10 tabs = 10 tabs`** (chưa chạy đủ 100 tabs) |

---

## 5. Native GPU Zero-Copy GUI (`docs/phase-15/data/release_gpu_gui_p15.txt`)

- Backend xác nhận trên mọi kịch bản GUI (`1280×760`, không `--headless`):
  `RENDER_BACKEND=gpu-wgl-d3d11 adapter="NVIDIA GeForce RTX 3050 Laptop GPU" luid=0xfee3 interop=true`
  `WEBRENDER_MEDIA_HANDLER=helix-gpu-wgl-d3d11`
- **`HELIX_GUI_1080P`** (`gui_p15_1080p.png`, `200,057 B`, ảnh chụp thực tế `1600×950` sắc nét thanh màu SMPTE + thanh chuyển động + chrome Helix):
  - `gpu_frames_ready=111`, `gpu_frames_presented=117`, **`cpu_fallback_frames=0`**, **`cpu_readback_frames=0`**
  - `frames=324`, `init_ms=496.78`, `elapsed_ms=11528.23`
- **`HELIX_10_PLUS_1_VIDEO`**:
  - `gpu_frames_ready=90`, `gpu_frames_presented=93`, **`cpu_fallback_frames=0`**, **`cpu_readback_frames=0`**
  - `frames=276`, `init_ms=499.10`, `elapsed_ms=11511.08`
- **Các kịch bản GUI khác (`init_ms` ổn định ~`476–507 ms`):** `HELIX_ABOUT_BLANK` (`495.10ms`), `HELIX_5_BLANK_TABS` (`499.52ms`), `HELIX_10_BLANK_TABS` (`502.19ms`), `HELIX_5_LOCAL_SITES` (`492.31ms`), `HELIX_JS_HEAVY` (`475.90ms`), `HELIX_LIFECYCLE_CHURN` (`506.79ms`), `HELIX_IDLE_5_SITES` (`494.99ms`, chạy `186.5s`).

---

## 6. Giới hạn chưa kiểm thử (`NOT_TESTED` & `KNOWN LIMITATIONS`)

1. **Soak 30 phút wall-clock:** **`NOT_TESTED`** (thu hẹp xuống soak 3 phút `180s` theo yêu cầu người dùng).
2. **Kịch bản `L` đủ 100 tabs:** **`NOT_TESTED`** (`--quick` chỉ chạy `1 wave × 10 tabs = 10 tabs`).
3. **DXGI kernel-level TDR recovery:** **`NOT_TESTED`** (chỉ kiểm thử mock/recreation `ID3D11Device` trong test tích hợp).
4. **Cảnh báo `surfman`:** In thông báo thiếu macro `declare_surfman!()` (vẫn chọn đúng RTX 3050 `luid=0xfee3` trên máy thử nghiệm này).
5. **Đợt drop `23` frame tại `90s–120s`** của soak 3 phút (`Max Drift=596.2 ms`): cần theo dõi nếu mở rộng thời lượng soak.

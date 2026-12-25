# Phase 14.0 — Stage 7 & 8: Media Performance, Memory & GPU Report

- **Date:** 2026-12-25
- **Hardware:** Intel Core i5-12500H, 8 GB DDR4-3200 (single-channel), NVIDIA GeForce RTX 3050 Laptop 4 GB + Intel UHD Graphics, NVMe SSD, Windows 11 25H2 Pro x64
- **Binary Profile:** **Unoptimized Debug (`dev`) build** (`crates\helix-servo-shell\target\debug\helix-servo.exe` + `media_benchmark.exe`)
  - *Note:* Release (`thin-LTO`) numbers were **NOT MEASURED** in Phase 14.0; release numbers are expected to show materially lower init latency and CPU overhead.

## 1. Lazy Startup Overhead Guarantee
- Opening non-media tabs spawns **zero** `--media-process` child processes (`broker.stats().running == false`, **0 MB** RAM overhead).
- `--media-process` is spawned lazily on the first `canPlayType()` capability query or `<video>`/`<audio>` playback request.

## 2. Measured Resolution Scaling (`480p` / `720p` / `1080p` H.264+AAC MP4, 30 fps, 2.0 s)

Command: `media_benchmark.exe .\crates\helix-servo-shell\target\debug\helix-servo.exe` (`BENCH_EXIT=0`, `LEFTOVER=0`)

| Resolution | Fixture KB | Init ms | 1st Frame ms | Audio Start ms | Decoded | Dropped | Underruns | Avg Drift ms | Max Drift ms | DXVA HW | Util Private MB | Util WS MB | GPU Dedicated MB | GPU Shared MB | Cleanup ms |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---:|---:|---:|---:|
| **480p (`854×480`)** | 59 | 583.7 | 951.1 | 157.4 | 60 | **0** | 8 | 24.4 | 38.9 | `true` | 107.30 | 88.03 | 19.79 | 26.31 | 120.5 |
| **720p (`1280×720`)** | 81 | 216.4 | 589.4 | 126.1 | 60 | **0** | 1 | 19.6 | 33.3 | `true` | 134.07 | 105.66 | 33.94 | 32.07 | 120.4 |
| **1080p (`1920×1080`)** | 110 | 213.6 | 612.6 | 132.7 | 60 | **0** | 1 | **10.2** | **23.0** | `true` | **207.39** | **144.34** | **64.54** | **58.39** | 120.5 |

*Note on `480p` higher init/first-frame/underruns:* `480p` ran first on a cold process, absorbing one-time WMF MFT, D3D11 device, and WASAPI endpoint warm-up.

## 3. Measured Multi-Player & Lifecycle Workloads

| Workload | Result |
|---|---|
| **3 concurrent `480p` players (single utility process)** | Peak: `279.66 MB` Private / `226.82 MB` WS → After close: **`211.09 MB` Private / `173.15 MB` WS** |
| **5 repeated start/stop cycles (`480p`)** | Before: `211.09 MB` Private / `173.15 MB` WS → After: **`146.63 MB` Private / `141.99 MB` WS** (zero leak; `-64.46 MB` reclaimed) |
| **Single live Servo `-M --headless` `<video>` (`854×480` MP4)** | Browser+renderer+utility total: `209.56 MB` Private / `134.11 MB` WS, `servo_take_screenshot` in `8 ms` (`ELAPSED=7.22s`) |
| **Standalone PoC (`480p` MP4 + pause/resume/seek + WAV)** | `init=800.6 ms`, `first_frame=1351.6 ms`, `audio_start=414.7 ms`, `decoded=50`, `dropped=14`, **`underruns=0`**, `avg_drift=75.0 ms`, `hw=true` |

## 4. Unmeasured Items (Honest Accounting)
| Metric / Workload | Status | Reason |
|---|---|---|
| Average / peak CPU % & GPU utilization % | **NOT MEASURED** | Not sampled inside `media_benchmark.rs` |
| Release (`thin-LTO`) media benchmark numbers | **NOT MEASURED** | Only debug (`dev`) binary benchmarked in Phase 14.0 |
| 5 mixed-content tabs & 10 ordinary + 1 media tab browser workloads | **NOT MEASURED** | Deferred to Phase 14.1 full multi-tab browser harness |
| Long-running media playback soak (30+ min) | **NOT MEASURED** | Deferred to Phase 14.1 |
| Brave Stable comparison under identical local MP4 server | **NOT MEASURED** | Not run in Phase 14.0 |

## 5. Frame Transport & Zero-Copy Optimization Status
- **Implemented:** DXVA/D3D11 hardware decode (`IMFDXGIDeviceManager`, `hw=true`), native `MFVideoFormat_RGB32` → WebRender `ImageFormat::BGRA8` (zero color-channel swizzle), bounded `FrameBufferPool` (`4` slots/player), bounded IPC event queue (`16` slots/player), immediate buffer clearing on `Pause`/`Stop`/`Drop`.
- **Not yet implemented (Zero-Copy Path):** Because `helix-servo-shell` currently renders via `SoftwareRenderingContext` + `softbuffer` (CPU readback), decoded video frames cross IPC as bounded CPU `BGRA8` buffers (`~8.29 MB` per 1080p frame) rather than `ID3D11Texture2D` shared handles (`D3D11_RESOURCE_MISC_SHARED_NTHANDLE`). True zero-copy GPU texture sharing requires transitioning `helix-servo-shell` to a hardware D3D11/ANGLE/WebGPU compositor.

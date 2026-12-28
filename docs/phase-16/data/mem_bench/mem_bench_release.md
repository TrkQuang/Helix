# Báo cáo Benchmark Bộ nhớ Helix (`phase16-release`)

- Chế độ: `headless` · Multiprocess: `true` · Actual churn tabs (L): `10` (requested `10`)

| Scenario | Status | OK | Procs | Browser MB | Renderer MB | Media MB | Total Priv MB (med/p95) | WS Total MB (med) | WS Priv MB (med) | GPU Ded MB | Threads | Handles | Growth MB/min | Recovery Delta | Note |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|
| `A_startup_0_tabs` | DONE | 1/1 | 1 | 113.30 | 0.00 | 0.00 | 113.30 / 113.30 | 93.64 | 50.29 | N/A | 44 | 714 | N/A | N/A | helix-servo defaults to helix://newtab when no --tab is provided (no 0-tab flag yet) |
| `B_1_blank_tab` | DONE | 1/1 | 2 | 121.41 | 12.61 | 0.00 | 134.02 / 134.02 | 132.28 | 59.11 | N/A | 69 | 1056 | N/A | N/A | Single about:blank tab baseline |
| `C_5_blank_tabs` | DONE | 1/1 | 6 | 179.94 | 63.42 | 0.00 | 243.36 / 243.36 | 275.31 | 91.79 | N/A | 149 | 2302 | N/A | N/A | 5 idle about:blank tabs |
| `D_10_blank_tabs` | DONE | 1/1 | 11 | 182.91 | 126.38 | 0.00 | 309.29 / 309.29 | 444.66 | 124.91 | N/A | 249 | 3849 | N/A | N/A | 10 idle about:blank tabs |
| `E_5_ordinary_sites_local` | DONE | 1/1 | 2 | 242.88 | 14.82 | 0.00 | 257.71 / 257.71 | 155.36 | 73.64 | N/A | 71 | 1176 | N/A | N/A | 5 distinct local HTTP HTML/CSS article pages |
| `F_10_ordinary_sites_local` | DONE | 1/1 | 2 | 246.88 | 19.06 | 0.00 | 265.95 / 265.95 | 158.89 | 77.38 | N/A | 71 | 1272 | N/A | N/A | 10 distinct local HTTP HTML/CSS article pages |
| `G_js_heavy_local` | DONE | 1/1 | 2 | 180.28 | 33.17 | 0.00 | 213.45 / 213.45 | 167.53 | 85.47 | N/A | 71 | 1091 | +0.00 | N/A | 16 MiB Uint8Array + 600 DOM nodes |
| `H_images_20png_local` | DONE | 1/1 | 2 | 207.12 | 20.29 | 0.00 | 227.41 / 227.41 | 163.17 | 81.71 | N/A | 71 | 1089 | +0.00 | N/A | 20 deterministic 256x256 RGBA PNG images |
| `I_video_playback_local` | DONE | 1/1 | 3 | 181.58 | 15.39 | 111.38 | 308.35 / 308.35 | 260.90 | 122.78 | N/A | 109 | 2083 | N/A | N/A | Local H.264/AAC MP4 playback |
| `J_10_tabs_plus_video_local` | DONE | 1/1 | 13 | 187.20 | 142.04 | 107.95 | 437.19 / 437.19 | 601.65 | 186.85 | N/A | 309 | 5195 | N/A | N/A | 10 about:blank tabs + 1 local MP4 video tab |
| `K_close_all_recovery` | DONE | 1/1 | 2 | 183.00 | 15.17 | 0.00 | 198.16 / 198.16 | 150.10 | 69.92 | N/A | 71 | 1172 | N/A | -17.68 MB | Open 5 sites, close half (15s), close all (15s), measure recovery delta |
| `L_open_close_10_tabs` | DONE | 1/1 | 2 | 248.63 | 18.89 | 0.00 | 267.52 / 267.52 | 159.16 | 77.44 | N/A | 71 | 1267 | N/A | -26.95 MB | Repeated open/close churn: 1 wave(s) x 10 tabs = 10 actual tabs |

# Báo cáo Benchmark Bộ nhớ Helix (`phase15-release`)

- Chế độ: `headless` · Multiprocess: `true` · Cycles(L): `10`

| Scenario | Status | OK | Procs | Browser MB | Renderer MB | Media MB | Total Priv MB (med/p95) | WS Priv MB (med) | Recovery Delta | Note |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| `A_startup_0_tabs` | DONE | 1/1 | 1 | 115.25 | 0.00 | 0.00 | 115.25 / 115.25 | 48.96 | N/A | helix-servo defaults to helix://newtab when no --tab is provided (no 0-tab flag yet) |
| `B_1_blank_tab` | DONE | 1/1 | 2 | 121.60 | 12.50 | 0.00 | 134.10 / 134.10 | 57.37 | N/A | Single about:blank tab baseline |
| `C_5_blank_tabs` | DONE | 1/1 | 6 | 181.23 | 63.16 | 0.00 | 244.39 / 244.39 | 90.29 | N/A | 5 idle about:blank tabs |
| `D_10_blank_tabs` | DONE | 1/1 | 11 | 183.38 | 126.05 | 0.00 | 309.43 / 309.43 | 124.29 | N/A | 10 idle about:blank tabs |
| `E_5_ordinary_sites_local` | DONE | 1/1 | 2 | 184.40 | 15.34 | 0.00 | 199.75 / 199.75 | 68.67 | N/A | 5 distinct local HTTP HTML/CSS article pages |
| `F_10_ordinary_sites_local` | DONE | 1/1 | 2 | 247.98 | 18.93 | 0.00 | 266.91 / 266.91 | 75.12 | N/A | 10 distinct local HTTP HTML/CSS article pages |
| `G_js_heavy_local` | DONE | 1/1 | 2 | 180.20 | 33.17 | 0.00 | 213.38 / 213.38 | 83.94 | N/A | 16 MiB Uint8Array + 600 DOM nodes |
| `H_images_20png_local` | DONE | 1/1 | 2 | 208.44 | 20.35 | 0.00 | 228.79 / 228.79 | 80.99 | N/A | 20 deterministic 256x256 RGBA PNG images |
| `I_video_playback_local` | DONE | 1/1 | 3 | 183.23 | 14.89 | 103.98 | 302.10 / 302.10 | 114.82 | N/A | Local H.264/AAC MP4 playback |
| `J_10_tabs_plus_video_local` | DONE | 1/1 | 13 | 187.70 | 141.85 | 104.16 | 433.71 / 433.71 | 183.78 | N/A | 10 about:blank tabs + 1 local MP4 video tab |
| `K_close_all_recovery` | DONE | 1/1 | 2 | 185.11 | 15.00 | 0.00 | 200.11 / 200.11 | 68.77 | -18.59 MB | Open 5 sites, close half (15s), close all (15s), measure recovery delta |
| `L_open_close_100_tabs` | DONE | 1/1 | 2 | 248.37 | 18.78 | 0.00 | 267.15 / 267.15 | 75.89 | -25.13 MB | Repeated open/close churn: 1 wave(s) x 10 tabs = 10 tabs |

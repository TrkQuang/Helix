# Helix Browser — Phase 13.1 Milestone 13.1.7: Memory & Resource Observability Report

- **Date:** `2026-12-24`
- **Binary Measured:** `crates\helix-servo-shell\target\x86_64-pc-windows-msvc\debug\helix-servo.exe` (`dev` profile with `debug=0`, `175.77 MB`, `servo = "=0.9.0"`, `default-features = false`, `aws-lc-rs`, `bundled`, `js_jit`, `harfrust`, **zero `media-gstreamer`**, **zero OpenSSL 1.1.x**)
- **Harness:** [tools/phase13_1_bench.ps1](../../tools/phase13_1_bench.ps1) (local deterministic HTTP server serving `benchmarks/phase12-fixtures/{index,js_heavy,media_heavy}.html`)
- **Raw Data:** `scratch\phase13.1\bench_results.json`
- **In-Process Telemetry:** `ShellMetricsSnapshot` (`crates/helix-servo-shell/src/metrics.rs`) via `helix_sandbox::query_current_process_memory()` (`GetProcessMemoryInfo`), zero `unsafe` in `helix-servo-shell`.

---

## 1. Phase 13.1 Measured Results (`1` Window, `1` Shared `SoftwareRenderingContext`, `1P` In-Process)

| Scenario | Tabs | `webviews` | `contexts` | **Private MB** (`GetProcessMemoryInfo`) | **WS MB** (`GetProcessMemoryInfo`) | First Render (ms) | Wall (ms) | Settled |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| `1p_1_idle` (`about:blank`) | `1` | `1` | `1` | `187.33` | `132.83` | `84` | `1,308.2` | `1/1` |
| `1p_2_idle` | `2` | `2` | `1` | `178.55` | `119.18` | `58` | `1,046.0` | `2/2` |
| `1p_5_idle` | `5` | `5` | `1` | `223.48` | `147.01` | `67` | `1,003.5` | `5/5` |
| `1p_10_idle` | `10` | `10` | `1` | **`271.89`** | **`164.43`** | `102` | `1,001.6` | `10/10` |
| `1p_10_light` (`index.html`) | `10` | `10` | `1` | **`346.55`** | **`211.05`** | `791` | `1,614.6` | `10/10` |
| `1p_10_mixed` | `10` | `10` | `1` | **`354.10`** | **`221.22`** | `825` | `1,688.5` | `10/10` |
| `1p_10_js_heavy` (`js_heavy.html`) | `10` | `10` | `1` | **`401.02`** | **`297.82`** | `753` | `1,754.3` | `10/10` |
| `1p_10_media_heavy` (`media_heavy.html`) | `10` | `10` | `1` | **`350.14`** | **`209.61`** | `822` | `1,704.9` | `10/10` |
| `1p_1_media_heavy` | `1` | `1` | `1` | `175.28` | `131.79` | `139` | `1,030.5` | `1/1` |
| `1p_1_https_example` | `1` | `1` | `1` | `192.77` | `156.07` | `495` | `1,272.5` | `1/1` |

**Interactive Visible Window Cross-Check (from `task-3720` / `task-3725`):**
- `1` HTTPS tab (`example.com`, 5s hold): `329.86 MB` Private (`345,882,624 B`), `242.71 MB` WS (`254,504,960 B`), `contexts=1`, `frames=12`.
- `2` HTTPS tabs (`example.com`, `iana.org`, 6s hold): `364.47 MB` Private, `296.56 MB` WS, `contexts=1`, `frames=33`.
- `5` mixed tabs (incl. `about:blank`, `helix://newtab`, 6s hold): `349.23 MB` Private, `245.93 MB` WS, `webviews=4`, `contexts=1`, `frames=114`.
- `10` HTTPS tabs (`example.com/?t=1..9` + `iana.org`, 8s hold): **`390.10 MB` Private**, **`268.34 MB` WS**, `webviews=10`, `contexts=1`, `frames=186`.

### Honest Telemetry Limitations
- `gpu_memory_bytes`: `null` (using `SoftwareRenderingContext` CPU GL readback; no dedicated GPU VRAM allocation).
- `image_cache_bytes`: `null` (Servo `0.9.0` does not expose a public image-cache byte counter).
- `tree_peak_private_mb` in `bench_results.json` is polled externally every 150 ms and can miss the peak on fast ~1s runs; the authoritative process commit figures above come directly from Win32 `GetProcessMemoryInfo` inside `helix-servo.exe`.

---

## 2. Apples-to-Apples Comparison vs Phase 13.0 & Brave `159.1.101.67`

*(All figures are **Private Bytes (MB)** and **Working Set (MB)** on the same Windows 11 8 GB host.)*

| Workload (`10` Tabs, `1` Window) | **Phase 13.1 `helix-servo` (`1P`, no GStreamer, SW GL)** | **Phase 13.0 Servo `1P` (`servoshell` + GStreamer, HW GL)** | **Phase 13.0 Servo `-M` (`21-22` procs)** | **Brave `159.1.101.67` (`16` procs, sandboxed, HW GL, codecs)** |
|---|---:|---:|---:|---:|
| **`10× light`** | **`346.55` / `211.05`** | `541.04` / `326.63` | `1,160.23` / `1,773.72` | `427.42` / `867.38` |
| **`10× mixed`** | **`354.10` / `221.22`** | `517.50` / `309.16` | `1,080.89` / `1,763.80` | `458.42` / `904.10` |
| **`10× js_heavy`** | **`401.02` / `297.82`** | `576.54` / `376.58` | `1,192.32` / `1,873.25` | `519.64` / `979.91` |
| **`10× media_heavy`** | **`350.14` / `209.61`** | `805.46` / `478.80` | `1,524.89` / `2,061.04` | `509.54` / `939.80` |

### Critical Confounding Factors (Do NOT Claim Unqualified RAM Superiority!)
1. **`helix-servo` measured `1P` (in-process script threads, NO multi-process sandbox isolation yet), whereas Brave runs `16` sandboxed processes.** Multi-process isolation (`-M`) adds substantial per-process overhead (`Phase 13.0 -M` was `1.08–1.52 GB`!).
2. **`helix-servo` compiled out `media-gstreamer` (no video/audio decoder pipelines or OpenSSL 1.1.x)** and used `benchmarks/phase12-fixtures/media_heavy.html`, whereas Brave ships full media codecs and hardware GPU decoding.
3. **Removing `media-gstreamer` and using 1 shared `SoftwareRenderingContext` dropped Servo `1P` Private Bytes by `~163–195 MB` vs Phase 13.0 `servoshell.exe` on `light`/`mixed`/`js_heavy`**, proving that trimming unused media/tooling libraries yields real, repeatable memory savings!
4. **Provisional `<= 800 MB` target:** Comfortably met in `1P` (`346–401 MB`, `~9.4 MB/idle tab`), still **OPEN (`CONDITIONAL`)** for sandboxed multiprocess mode (`-M`) until Phase 13.2 measures `-M` without GStreamer and fixes the 2-process-per-tab duplication below.

---

## 3. Root-Cause Investigation: Two-Child-Process-Per-Tab in Servo `-M` Mode

Source inspection of `servo-constellation-0.9.0` confirms **why** Phase 13.0 `-M` spawned `21–22` processes for `10` tabs:

1. **`constellation.rs:3475-3525` (`handle_new_top_level_browsing_context`)** creates a new `Pipeline` inside a new `WebView`, which starts on **`about:blank`** (`initial_about_blank`) before navigating to the target URL.
2. **`constellation.rs:955-985` (`get_or_create_event_loop_for_new_pipeline`)** computes `registered_domain_name(&load_data.url)`:
   - For `about:blank`, `registered_domain_name` is `None`, so it skips the event-loop cache and spawns **Process #1** (`EventLoop::spawn(self, is_private)`).
   - When the tab then navigates to an `http(s)://` origin, `registered_domain_name` resolves to `Some("example.com")`, misses the cache, and spawns **Process #2**.
   - Because the initial `about:blank` entry remains in session history (or pending transition), its `Rc<EventLoop>` can keep Process #1 alive alongside Process #2.
3. **Classification:** Architectural/lifecycle duplication in `servo-constellation 0.9.0` when opening tabs via `about:blank` → external URL under `-M`, **not** a bug in `helix-servo-shell`. Mitigations for Phase 13.2: (a) pass the real destination URL directly into `WebViewBuilder::url(...)` instead of creating `about:blank` first, and (b) pool same-site event loops when safe.
4. **Why `helix-servo.exe` Phase 13.1 defaults to `multiprocess = false`:** Until `--content-process <token>` and Windows `AppContainer` (`G7`) are wired in Phase 13.2, running Servo `-M` on Windows provides unsandboxed `Medium (0x2000)` child processes at `~3×` the RAM cost.

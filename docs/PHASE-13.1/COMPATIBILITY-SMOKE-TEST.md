# Helix Browser — Phase 13.1 Milestone 13.1.10: Compatibility Smoke Test Report

- **Date:** `2026-12-24`
- **Engine Binary:** `crates\helix-servo-shell\target\x86_64-pc-windows-msvc\debug\helix-servo.exe` (`servo = "=0.9.0"`, `default-features = false`, `aws-lc-rs`, `bundled`, `js_jit`, `harfrust`, **zero `media-gstreamer`**, **zero OpenSSL 1.1.x**, `1P` mode)
- **Methodology:** Each site loaded with `--headless --timeout-ms 15000 --width 1280 --height 760 --screenshot` plus interactive window cross-check for `example.com`. **Every screenshot was visually inspected via image viewer — no site is marked `PASS` from its title or `LoadStatus` alone.** No CAPTCHA or login walls were bypassed.

---

## 1. Seven-Site Classification Matrix

| Site | Final URL / Title | Status | Private / WS (MB) | Load Time | Visual Inspection & Console Findings | Verdict |
|---|---|---|---:|---:|---|---|
| **example.com** | `https://example.com/` / `"Example Domain"` | `complete` | `192.38` / `156.74` (hl), `329.86` / `242.71` (win) | `1.02s` (hl) | **Window mode (`example_window.png`):** crisp Helix Chrome + SVG icon + English, Arabic RTL, CJK, French, Cyrillic, Spanish. **Headless single-shot (`compat_example.png`):** blank white because `run_headless` painted on `Complete` before waiting for `notify_new_frame_ready`. | **`PASS`** *(interactive window; headless capture race noted)* |
| **Google Search** | `https://www.google.com/` / `"Google"` | `complete` | `335.76` / `272.28` | `2.44s` | Clean Vietnamese UI (`Đăng nhập`, `Chế độ AI`, `Tạo hình ảnh`, emoji), rounded search input with shadow, footer. Google wordmark missing in single-frame capture; live search submission not interactively tested. | **`PARTIAL`** |
| **GitHub** | `https://github.com/` / `"GitHub · Change is constant..."` | `head_parsed` *(15s timeout)* | `475.11` / `417.31` | `15.71s` | Header nav (`Products`, `Developers`, `Businesses`, `Resources`, `Pricing`, search box, `Sign in`, `Sign up`) and rainbow divider rendered cleanly. **Main hero area blank.** Console: **`IntersectionObserver is not defined`** (3×). | **`PARTIAL`** |
| **YouTube** | `https://www.youtube.com/` / `"YouTube"` | `complete` | `428.69` / `342.42` | `5.34s` | **Skeleton placeholder boxes only** — no thumbnails, no text, no icons, no video player. Console: `LegacyDataMixin` info + JS error in `ytmainappweb`. `media-gstreamer` also disabled (`G6`). | **`FAIL`** |
| **Facebook** | `https://www.facebook.com/` / `"Facebook – log in or sign up"` | `complete` | `685.13` / `443.32` | `9.42s` | Public login UI renders cleanly: background photograph, crisp Meta logo, focused email input, password field, blue `Log in` button, `Create new account`. QR-code box blank white; console logged `ErrorUtils caught an error`. Highest single-tab RAM (`685 MB`). | **`PARTIAL`** |
| **Discord** | `https://discord.com/` / `"Discord - Group Chat That’s All Fun & Games"` | `complete` | `388.74` / `272.69` | `3.45s` | Top nav bar, bold headline, readable body copy, and floating robot asset rendered cleanly on deep indigo background. Lower hero visuals/buttons clipped/incomplete at initial viewport capture. | **`PARTIAL`** |
| **Gmail** | `https://accounts.google.com/v3/signin/...` / `"Gmail"` | `complete` | `360.05` / `281.25` | `4.76s` | Redirected properly to Google Sign-In. Rounded card, Google `G` logo, `Sign in / to continue to Gmail`, focused `Email or phone` input with caret, `Forgot email?`, `Create account`, `Next`, language selector, footer all sharp. Console: Self-XSS warning (normal). Authenticated inbox **not tested**. | **`PARTIAL`** |

---

## 2. Key Compatibility Insights

1. **Modern CSS/Layout/Typography/HTTPS works well in Servo `0.9.0`:** Gmail Sign-In, Facebook Login, Google Search UI, Discord marketing, and `example.com` (including RTL Arabic & CJK) all rendered recognizable, clean layouts.
2. **Primary Real-World JS/WebAPI Blocker — `IntersectionObserver`:** GitHub's landing page fails to render its hero section specifically because `IntersectionObserver` is missing in Servo `0.9.0`.
3. **Media / Heavy Polymer SPA Gap — YouTube:** YouTube stalls on skeleton placeholders and lacks video codecs (`media-gstreamer` omitted to eliminate OpenSSL 1.1.x & 162 MB DLL bloat).
4. **Memory Outlier — Facebook (`685 MB` Private for 1 Tab):** Single complex SPAs can consume `~400–700 MB` Private Bytes even without GStreamer (and `823 MB` was observed for GitHub in Phase 13.0), confirming Phase 13.2/13.3 needs image-cache caps and tab suspension.
5. **Minor Shell Bug Discovered by Visual Inspection:** `run_headless` in `window.rs` can capture a blank white frame on fast pages (`example.com`) if `LoadStatus::Complete` fires before `notify_new_frame_ready`. Fix in Phase 13.2: wait for at least one `FrameReady` event after `Complete` before taking `--screenshot`.

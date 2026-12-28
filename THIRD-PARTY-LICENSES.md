# Third-Party Licenses & Attribution — Helix Browser (`0.17.0-beta`)

Helix Browser's own workspace crates (`helix-core`, `helix-sandbox`, `helix-security`, `helix-network`, `helix-adblock`, `helix-media`, `helix-servo-shell`, `helix-installer`, and sibling crates) are dual-licensed under **MIT OR Apache-2.0**.

This document consolidates third-party license notices for the Windows x64 `0.17.0-beta` release, generated alongside the machine-readable CycloneDX 1.5 SBOM (`dist/SBOM-phase17.json`). Exact resolved dependency versions are recorded in `Cargo.lock` (375 packages) and `crates/helix-servo-shell/Cargo.lock` (842 packages).

---

## 1. Web Engine & JavaScript Runtime

| Component | Version | License | Upstream |
|---|---|---|---|
| **Servo** (`servo` + `servo-*` crates) | `0.9.0` | **MPL-2.0** | <https://github.com/servo/servo> |
| **SpiderMonkey / `mozjs`** (`mozjs`) | `0.28.0` | **MPL-2.0** | <https://github.com/servo/mozjs/> |
| **`ipc-channel`** (local Windows patch) | `0.23.2` | **MIT OR Apache-2.0** | <https://github.com/servo/ipc-channel> |
| **`url`** | `2.5.9` | **MIT OR Apache-2.0** | <https://github.com/servo/rust-url> |

### MPL-2.0 Obligations
- `servo`, `mozjs`, and `adblock` are licensed under the **Mozilla Public License Version 2.0 (MPL-2.0)**.
- Combining MPL-2.0 files with MIT/Apache-2.0 Helix source files in the same executable ("Larger Work") is permitted.
- Local Helix patches under `crates/helix-servo-shell/patches/` (`servo-constellation-0.9.0`, `servo-net-0.9.0`, `servo-paint-0.9.0`, `ipc-channel-0.23.2`, `winit-0.30.13`) preserve original file headers and license terms. Any modified MPL-2.0 source files remain under MPL-2.0.
- Full MPL-2.0 text: <https://www.mozilla.org/en-US/MPL/2.0/>

---

## 2. Windowing, Graphics, Fonts & Text Shaping

| Component | Version | License | Upstream |
|---|---|---|---|
| **`winit`** (local Windows patch) | `0.30.13` | **Apache-2.0** | <https://github.com/rust-windowing/winit> |
| **`surfman`** | `0.14.0` | **MIT OR Apache-2.0 OR MPL-2.0** | <https://github.com/servo/surfman> |
| **`softbuffer`** | `0.4.8` | **MIT OR Apache-2.0** | <https://github.com/rust-windowing/softbuffer> |
| **`tiny-skia`** | `0.11.4` / `0.12.0` | **BSD-3-Clause** | <https://github.com/linebender/tiny-skia> |
| **`png`** | `0.17.16` / `0.18.1` | **MIT OR Apache-2.0** | <https://github.com/image-rs/image-png> |
| **`skrifa`** | `0.44.0` / `0.49.0` / `0.50.0` | **MIT OR Apache-2.0** | <https://github.com/googlefonts/fontations> |
| **`harfrust`** | `0.15.0` | **MIT** | <https://github.com/harfbuzz/harfrust> |
| **`parley`** (root workspace) | `0.14.0` | **Apache-2.0 OR MIT** | <https://github.com/linebender/parley> |
| **`swash`** (root workspace) | `0.2.11` | **Apache-2.0 OR MIT** | <https://github.com/dfrg/swash> |

---

## 3. Cryptography, TLS & Platform Bindings

| Component | Version | License | Upstream |
|---|---|---|---|
| **`rustls`** | `0.23.49` | **Apache-2.0 OR ISC OR MIT** | <https://github.com/rustls/rustls> |
| **`aws-lc-rs`** | `1.20.0` | **ISC AND (Apache-2.0 OR ISC)** | <https://github.com/aws/aws-lc-rs> |
| **`ring`** | `0.17.14` | **Apache-2.0 AND ISC** | <https://github.com/briansmith/ring> |
| **`webpki-roots`** | `1.0.12` | **CDLA-Permissive-2.0** | <https://github.com/rustls/webpki-roots> |
| **`rustls-pki-types`** | `1.16.0` | **MIT OR Apache-2.0** | <https://github.com/rustls/pki-types> |
| **`windows-sys`** | `0.52.0` / `0.59.0` / `0.61.2` / `0.101.0` | **MIT OR Apache-2.0** | <https://github.com/microsoft/windows-rs> |
| **`clipboard-win`** | `5.5.1` | **BSL-1.0** | <https://github.com/DoumanAsh/clipboard-win> |
| **`error-code`** | `3.4.0` | **BSL-1.0** | <https://github.com/DoumanAsh/error-code> |

*(Note: `helix-installer` links only `helix-sandbox` and `ring` — zero Servo dependencies.)*

---

## 4. Native Adblock / Shields (`crates/helix-adblock/THIRD-PARTY-LICENSES.md`)

- **`adblock` (`adblock-rust`) `0.14.0`** — **MPL-2.0** (<https://github.com/brave/adblock-rust/>)
  - Built with `default-features = false, features = ["embedded-domain-resolver", "full-regex-handling"]`.
  - Key transitive dependencies include `addr` (`0.15`), `arrayvec` (`0.7`), `base64` (`0.23`), `bitflags` (`2.x`), `flatbuffers` (`25.x`), `idna` (`1.x`), `itertools` (`0.14`), `memchr` (`2.x`), `percent-encoding` (`2.x`), `regex` (`1.x`), `rustc-hash` (`2.x`), `seahash` (`4.x`), `serde`/`serde_json` (`1.x`), and `thiserror` (`1.x`).
- **EasyList Core (`easylist-core`)** — **CC BY-SA 3.0 / GPLv3+** (<https://easylist.to/easylist/easylist.txt>).
- **EasyPrivacy Core (`easyprivacy-core`)** — **CC BY-SA 3.0 / GPLv3+** (<https://easylist.to/easylist/easyprivacy.txt>).
- **ABPVN Vietnamese List (`abpvn-core`)** — **MIT / CC BY-SA 3.0** (<https://abpvn.com/filter/abpvn-Iad9I.txt>).
- **Hosts Core (`hosts-core`)** — **MIT** (<https://github.com/StevenBlack/hosts>).

See [`crates/helix-adblock/THIRD-PARTY-LICENSES.md`](crates/helix-adblock/THIRD-PARTY-LICENSES.md) for full `helix-adblock` attribution details.

---

## 5. Excluded Proprietary / Forbidden Engines

Helix Browser `0.17.0-beta` does **not** bundle, link, or redistribute Chromium, Blink, V8, WebView2, CEF, Electron, Wry, FFmpeg (`avcodec`/`avformat`), GStreamer, OpenSSL 1.1, or ANGLE (`libEGL`/`libGLESv2`). Media playback uses Windows Media Foundation (`WMF`) and Direct3D 11 provided by the operating system.

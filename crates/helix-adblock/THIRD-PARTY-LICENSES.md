# Third-Party Licenses & Attribution — `helix-adblock`

The `helix-adblock` wrapper crate itself is dual-licensed under **MIT OR Apache-2.0**, matching the rest of Helix Engine.

## 1. Brave `adblock-rust` (`adblock` crate `0.14.0`)

- **Repository:** <https://github.com/brave/adblock-rust/>
- **License:** **Mozilla Public License Version 2.0 (MPL-2.0)**
- **Features enabled:** `default-features = false, features = ["embedded-domain-resolver", "full-regex-handling"]`
  - `single-thread` is disabled so `adblock::Engine` is `Send + Sync`.
  - `css-validation` and `content-blocking` are disabled to avoid pulling `cssparser`/`selectors` versions that conflict with Servo.
- **MPL-2.0 Obligations:**
  - `adblock-rust` is used unmodified as a library dependency via crates.io.
  - Because MPL-2.0 is a file-level copyleft license, combining it with MIT/Apache-2.0 Helix source files in the same binary ("Larger Work") is permitted.
  - If any MPL-2.0 source files from `adblock-rust` are modified or redistributed in Source Code Form, those MPL-2.0 files must remain under MPL-2.0 with copyright notices intact and instructions on where to obtain their corresponding source code (e.g., <https://github.com/brave/adblock-rust/> or the matching crates.io release tarball).
  - Full MPL-2.0 text: <https://www.mozilla.org/en-US/MPL/2.0/>

## 2. Filter Lists

### EasyList Core (`easylist-core`)
- **Upstream reference:** <https://easylist.to/easylist/easylist.txt>
- **Upstream license:** Dual-licensed under **Creative Commons Attribution-ShareAlike 3.0 Unported (CC BY-SA 3.0)** and **GNU General Public License v3.0 or later (GPLv3+)**.
- **Helix note:** The bundled `EASYLIST_CORE_RULES` constant is a compact starter ruleset using standard Adblock Plus / uBlock Origin filter syntax. When full upstream EasyList rules are loaded or fetched at runtime, the upstream CC BY-SA 3.0 / GPLv3+ attribution and share-alike obligations apply to those list files.

### EasyPrivacy Core (`easyprivacy-core`)
- **Upstream reference:** <https://easylist.to/easylist/easyprivacy.txt>
- **Upstream license:** Dual-licensed under **CC BY-SA 3.0** and **GPLv3+**.
- **Helix note:** The bundled `EASYPRIVACY_CORE_RULES` constant is a compact starter ruleset covering common analytics/tracking domains while preserving YouTube playback, authentication, and fonts.

### Hosts Core (`hosts-core`)
- **Upstream reference:** <https://github.com/StevenBlack/hosts>
- **Upstream license:** **MIT License** (for StevenBlack/hosts).
- **Helix note:** The bundled `HOSTS_CORE_RULES` constant is a compact hosts-format starter list parsed via `adblock::lists::FilterFormat::Hosts`.

### ABPVN Vietnamese List (`abpvn-core`, Phase 16.3)
- **Upstream reference:** <https://abpvn.com/filter/abpvn-Iad9I.txt> (community-maintained Vietnamese filter list)
- **Upstream license:** **MIT / CC BY-SA 3.0** (attribution required when redistributing upstream rules).
- **Helix note:** Bundled `ABPVN_CORE_RULES` is a compact starter Vietnamese ad/annoyance ruleset; optional live HTTPS updates download from upstream only when explicitly refreshed by the user.

## 3. Additional Shell Third-Party Notices

- **`clipboard-win` (`5.5.1`)**: **BSL-1.0** (Boost Software License 1.0) — Windows clipboard synchronization for Address Bar, Chrome inputs, and Servo `ClipboardDelegate`.
- **`error-code` (`3.x`)**: **BSL-1.0** (Boost Software License 1.0) — transitive dependency of `clipboard-win`.
- **`tiny-skia` (`0.12.x`) / `skrifa` (`0.49.x`) / `png` (`0.17.x`)**: **BSD-3-Clause / Apache-2.0 / MIT**.

## 3. Live HTTPS Filter List Updates

To avoid introducing duplicate or conflicting TLS/HTTP stacks alongside Servo (`aws-lc-rs`) and `helix-network` (`ring`), `helix-adblock` does not link an HTTP client crate directly. Instead, `HelixShieldsService::trigger_background_update()` validates `https://` URLs, enforces a `15s` timeout and `32 MiB` payload limit, and invokes an optional caller-supplied `ListFetcher` registered via `HelixShieldsService::set_fetcher(...)`. When no fetcher is attached, the service honestly reports `"Update fetcher not configured (bundled/local rules active)"` and never fabricates a successful remote download.

## 4. Transitive Dependencies of `adblock 0.14.0`

Key non-dev runtime dependencies pulled by `adblock = { version = "0.14.0", default-features = false, features = ["embedded-domain-resolver", "full-regex-handling"] }`:
- `addr` (`0.15`, `psl` feature — MIT / Apache-2.0)
- `arrayvec` (`0.7` — MIT / Apache-2.0)
- `base64` (`0.23` — MIT / Apache-2.0)
- `bitflags` (`2.x` — MIT / Apache-2.0)
- `flatbuffers` (`25.x` — Apache-2.0)
- `idna` (`1.x` — MIT / Apache-2.0)
- `itertools` (`0.14` — MIT / Apache-2.0)
- `memchr` (`2.x` — Unlicense / MIT)
- `percent-encoding` (`2.x` — MIT / Apache-2.0)
- `regex` (`1.x` — MIT / Apache-2.0)
- `rustc-hash` (`2.x` — Apache-2.0 / MIT)
- `seahash` (`4.x` — MIT)
- `serde` / `serde_json` (`1.x` — MIT / Apache-2.0)
- `thiserror` (`1.x` — MIT / Apache-2.0)

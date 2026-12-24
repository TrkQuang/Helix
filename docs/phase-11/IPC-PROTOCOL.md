# Helix IPC Protocol Specification (`helix-ipc`, `HLXI` v1)

- **Date:** `2026-12-24`
- **Crate:** `crates/helix-ipc` (`#![forbid(unsafe_code)]`, zero `serde`, zero third-party runtime serialization crates)

## 1. Wire Frame Format (Little-Endian)

```text
+-------------------+------------------+-------------------+------------------------+
| Magic (4 bytes)   | Version (2 bytes)| Length (4 bytes)  | Payload (Length bytes) |
| b"HLXI"           | u16 LE = 1       | u32 LE <= max     | Tag (u8) + fields...   |
+-------------------+------------------+-------------------+------------------------+
```

- **Pre-allocation validation:** `decode_frame` checks `magic`, `version`, and `length <= limits.max_message_bytes` **before** allocating any buffer. Malicious `u32::MAX` length headers are rejected immediately with zero OOM risk.
- **Exact consumption:** Decoders verify the cursor ends exactly at `payload.len()`; any truncated field or trailing garbage byte yields `IpcError::Truncated` / `IpcError::TrailingBytes`.
- **Checked arithmetic:** Every length and count check uses checked math and enforces `IpcLimits` (`max_message_bytes = 8 MiB`, `max_string_bytes = 2 MiB`, `max_headers = 128`, `max_body_bytes = 4 MiB`, `max_in_flight = 64`, `request_timeout = 5s`).

## 2. Message Types

### `BrowserToRenderer`
| Tag | Variant | Payload |
|---:|---|---|
| `1` | `Ping { corr_id }` | `u64` |
| `2` | `InitDocument { corr_id, nav_id, url, origin_serialized, html, csp_headers, csp_report_only_headers }` | typed strings & bounded lists |
| `3` | `EvalJs { corr_id, nav_id, source, label }` | typed strings |
| `4` | `NetworkFetchResponse { corr_id, fetch_id, ok, status, status_text, headers, body, error }` | bounded headers & body |
| `5` | `Shutdown { corr_id }` | `u64` |

### `RendererToBrowser`
| Tag | Variant | Payload |
|---:|---|---|
| `1` | `Ready { pid, sandbox_level }` | `u32`, `String` |
| `2` | `Pong { corr_id }` | `u64` |
| `3` | `DocumentParsed { corr_id, nav_id, title, node_count, csp_violations }` | typed metadata |
| `4` | `EvalResult { corr_id, nav_id, ok, value_text, error_text }` | typed strings |
| `5` | `RequestNetworkFetch { corr_id, nav_id, fetch_id, method, url, headers, body }` | validated by `BrokerCapabilityGate` |
| `6` | `CspViolationReport { nav_id, directive, blocked_uri, report_only }` | typed strings + bool |
| `7` | `Error { corr_id, message }` | typed string |

## 3. Capability Gate & Correlation
- `CorrelationTracker` enforces `max_in_flight`, maps `corr_id` to `(deadline, cancelled)`, and rejects unexpected or expired replies.
- `BrokerCapabilityGate` validates every `RequestNetworkFetch` from a renderer against the renderer's `RendererCapabilities`, matching `nav_id`, permitted URL scheme (blocking `file://` when `allow_filesystem == false`), and active document `CspPolicySet`.
